use std::{
    borrow::Cow,
    fs::File,
    io,
    mem::DropGuard,
    path::{Path, PathBuf},
    time::Duration,
};

use futures_util::{StreamExt, TryStreamExt, stream};
use ring::digest::{Context as RingContext, SHA256};
use sha1::{Digest, Sha1};
use tokio::io::AsyncWriteExt;

use crate::{
    error::{Error, Result},
    event::{Event, EventSender},
};

const CONCURRENT_DOWNLOADS: usize = 16;
const MAX_ATTEMPTS: u32 = 4;
const INITIAL_BACKOFF: Duration = Duration::from_millis(500);
const TOO_MANY_REQUESTS: u16 = 429;
const HASH_BUFFER_SIZE: usize = 64 * 1024;

#[derive(Clone, Debug)]
pub struct Download<'a> {
    pub url: Cow<'a, str>,
    pub path: PathBuf,
    pub sha1: Option<&'a str>,
    pub size: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checksum<'a> {
    Sha1(&'a str),
    Sha256(&'a str),
}

impl Checksum<'_> {
    fn into_owned(self) -> OwnedChecksum {
        match self {
            Self::Sha1(expected) => OwnedChecksum::Sha1(expected.to_owned()),
            Self::Sha256(expected) => OwnedChecksum::Sha256(expected.to_owned()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum OwnedChecksum {
    Sha1(String),
    Sha256(String),
}

impl OwnedChecksum {
    fn as_checksum(&self) -> Checksum<'_> {
        match self {
            Self::Sha1(expected) => Checksum::Sha1(expected),
            Self::Sha256(expected) => Checksum::Sha256(expected),
        }
    }
}

enum Hasher {
    Sha1(Sha1),
    Sha256(RingContext),
}

impl Hasher {
    fn for_checksum(checksum: Checksum<'_>) -> Self {
        match checksum {
            Checksum::Sha1(_) => Self::Sha1(Sha1::new()),
            Checksum::Sha256(_) => Self::Sha256(RingContext::new(&SHA256)),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha1(hasher) => hasher.update(bytes),
            Self::Sha256(hasher) => hasher.update(bytes),
        }
    }

    fn matches(self, expected: &str) -> bool {
        let actual = match self {
            Self::Sha1(hasher) => hex::encode(hasher.finalize()),
            Self::Sha256(hasher) => hex::encode(hasher.finish().as_ref()),
        };
        actual.eq_ignore_ascii_case(expected)
    }
}

#[derive(Clone, Debug)]
pub struct CheckedDownload<'a> {
    pub url: Cow<'a, str>,
    pub path: PathBuf,
    pub checksum: Option<Checksum<'a>>,
    pub size: Option<u64>,
}

impl<'a> Download<'a> {
    fn as_checked(&self) -> CheckedDownload<'a> {
        CheckedDownload {
            url: self.url.clone(),
            path: self.path.clone(),
            checksum: self.sha1.map(Checksum::Sha1),
            size: self.size,
        }
    }
}

struct Transfer<'a> {
    client: &'a reqwest::Client,
    url: &'a str,
    path: &'a Path,
    checksum: Option<Checksum<'a>>,
    size: Option<u64>,
    events: &'a EventSender,
}

pub async fn download_all(
    client: &reqwest::Client,
    downloads: &[Download<'_>],
    events: &EventSender,
) -> Result<()> {
    let _ = events.send(Event::DownloadsPlanned {
        files: downloads.len(),
        total_size: downloads
            .iter()
            .map(|download| download.size.unwrap_or(0))
            .sum(),
    });

    stream::iter(downloads)
        .map(|download| download_file(client, download, events))
        .buffer_unordered(CONCURRENT_DOWNLOADS)
        .try_collect()
        .await
}

pub async fn verify_all(downloads: &[Download<'_>], events: &EventSender) -> Result<()> {
    let checked: Vec<CheckedDownload<'_>> = downloads.iter().map(Download::as_checked).collect();
    verify_checked_all(&checked, events).await
}

pub async fn verify_checked_all(
    downloads: &[CheckedDownload<'_>],
    events: &EventSender,
) -> Result<()> {
    let _ = events.send(Event::DownloadsPlanned {
        files: downloads.len(),
        total_size: downloads
            .iter()
            .map(|download| download.size.unwrap_or(0))
            .sum(),
    });

    stream::iter(downloads)
        .map(|download| verify_file(download, events))
        .buffer_unordered(CONCURRENT_DOWNLOADS)
        .try_collect()
        .await
}

async fn verify_file(download: &CheckedDownload<'_>, events: &EventSender) -> Result<()> {
    let path = download.path.clone();
    let checksum = download.checksum.map(Checksum::into_owned);
    let size = download.size;
    tokio::task::spawn_blocking(move || {
        verify_on_disk(
            &path,
            checksum.as_ref().map(OwnedChecksum::as_checksum),
            size,
        )
    })
    .await??;
    let _ = events.send(Event::FileSkipped {
        size: download.size.unwrap_or(0),
    });
    Ok(())
}

pub async fn download_file(
    client: &reqwest::Client,
    download: &Download<'_>,
    events: &EventSender,
) -> Result<()> {
    download_file_checked(client, &download.as_checked(), events).await
}

pub async fn download_file_checked(
    client: &reqwest::Client,
    download: &CheckedDownload<'_>,
    events: &EventSender,
) -> Result<()> {
    if is_present(download).await {
        let _ = events.send(Event::FileSkipped {
            size: download.size.unwrap_or(0),
        });
        return Ok(());
    }

    Transfer {
        client,
        url: &download.url,
        path: &download.path,
        checksum: download.checksum,
        size: download.size,
        events,
    }
    .run()
    .await
}

pub async fn read_or_download(
    client: &reqwest::Client,
    url: &str,
    sha1: &str,
    path: &Path,
    events: &EventSender,
) -> Result<Vec<u8>> {
    if let Ok(bytes) = tokio::fs::read(path).await
        && digest_matches(Sha1::new_with_prefix(&bytes), sha1)
    {
        return Ok(bytes);
    }

    Transfer {
        client,
        url,
        path,
        checksum: Some(Checksum::Sha1(sha1)),
        size: None,
        events,
    }
    .run()
    .await?;
    tokio::fs::read(path)
        .await
        .map_err(|source| Error::io(path, source))
}

impl Transfer<'_> {
    async fn run(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|source| Error::io(parent, source))?;
        }

        let mut attempt = 1;
        let mut backoff = INITIAL_BACKOFF;
        loop {
            match self.attempt().await {
                Err(error) if attempt < MAX_ATTEMPTS && is_transient(&error) => {
                    tracing::warn!(%error, attempt, "retrying download");
                    tokio::time::sleep(backoff).await;
                    attempt += 1;
                    backoff *= 2;
                }
                result => break result,
            }
        }
    }

    async fn attempt(&self) -> Result<()> {
        let part = DropGuard::new(kiri_fs::temp_path(self.path, "part"), |part| {
            let _ = std::fs::remove_file(part);
        });

        let mut received = 0;
        let streamed = self.stream_to(&part, &mut received).await;
        if streamed.is_err() {
            let _ = self.events.send(Event::BytesDiscarded { bytes: received });
            return streamed;
        }

        tokio::fs::rename(&*part, self.path)
            .await
            .map_err(|source| Error::io(self.path, source))?;
        DropGuard::dismiss(part);
        #[cfg(unix)]
        {
            let parent = match self.path.parent() {
                Some(dir) if !dir.as_os_str().is_empty() => dir,
                _ => Path::new("."),
            };
            if let Ok(dir) = tokio::fs::File::open(parent).await {
                let _ = dir.sync_all().await;
            }
        }

        let _ = self.events.send(Event::FileDownloaded);
        Ok(())
    }

    async fn stream_to(&self, part: &Path, received: &mut u64) -> Result<()> {
        let http_error = |source| Error::http(self.url, source);
        let mut response = self
            .client
            .get(self.url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(http_error)?;

        let io_error = |source| Error::io(part, source);
        let mut out = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(part)
            .await
            .map_err(io_error)?;
        let mut hasher = self.checksum.map(Hasher::for_checksum);
        while let Some(chunk) = response.chunk().await.map_err(http_error)? {
            if let Some(hasher) = &mut hasher {
                hasher.update(&chunk);
            }

            out.write_all(&chunk).await.map_err(io_error)?;
            *received += chunk.len() as u64;
            let _ = self.events.send(Event::BytesDownloaded {
                bytes: chunk.len() as u64,
            });
        }

        out.sync_all().await.map_err(io_error)?;

        let valid = match (self.checksum, hasher, self.size) {
            (Some(Checksum::Sha1(expected) | Checksum::Sha256(expected)), Some(hasher), _) => {
                hasher.matches(expected)
            }
            (None, _, Some(expected)) => *received == expected,
            (None, _, None) => true,
            _ => unreachable!("hasher is initialized whenever checksum is Some"),
        };
        if valid {
            Ok(())
        } else {
            Err(Error::HashMismatch {
                path: self.path.to_path_buf(),
            })
        }
    }
}

async fn is_present(download: &CheckedDownload<'_>) -> bool {
    let path = download.path.clone();
    let checksum = download.checksum.map(Checksum::into_owned);
    let size = download.size;
    tokio::task::spawn_blocking(move || {
        matches_on_disk(
            &path,
            checksum.as_ref().map(OwnedChecksum::as_checksum),
            size,
        )
    })
    .await
    .unwrap_or(false)
}

fn matches_on_disk(path: &Path, checksum: Option<Checksum<'_>>, size: Option<u64>) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let Ok(metadata) = file.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }

    if let Some(expected_size) = size
        && metadata.len() != expected_size
    {
        return false;
    }

    match checksum {
        Some(expected) => hash_matches(&mut file, expected).unwrap_or(false),
        None => size.is_some() || metadata.len() > 0,
    }
}

fn verify_on_disk(path: &Path, checksum: Option<Checksum<'_>>, size: Option<u64>) -> Result<()> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            return Err(Error::MissingFile {
                path: path.to_path_buf(),
            });
        }
        Err(source) => return Err(Error::io(path, source)),
    };
    let metadata = file.metadata().map_err(|source| Error::io(path, source))?;
    if !metadata.is_file() {
        return Err(Error::HashMismatch {
            path: path.to_path_buf(),
        });
    }

    if let Some(expected_size) = size
        && metadata.len() != expected_size
    {
        return Err(Error::HashMismatch {
            path: path.to_path_buf(),
        });
    }

    let valid = match checksum {
        Some(expected) => hash_matches(&mut file, expected).unwrap_or(false),
        None => size.is_some() || metadata.len() > 0,
    };
    if valid {
        Ok(())
    } else {
        Err(Error::HashMismatch {
            path: path.to_path_buf(),
        })
    }
}

fn hash_matches(file: &mut File, checksum: Checksum<'_>) -> io::Result<bool> {
    let mut hasher = Hasher::for_checksum(checksum);
    let mut buffer = vec![0_u8; HASH_BUFFER_SIZE];
    loop {
        let read = io::Read::read(file, &mut buffer)?;
        if read == 0 {
            break;
        }

        hasher.update(&buffer[..read]);
    }

    let expected = match checksum {
        Checksum::Sha1(expected) | Checksum::Sha256(expected) => expected,
    };
    Ok(hasher.matches(expected))
}

pub fn file_matches_sha1(path: &Path, expected_sha1: &str) -> bool {
    matches_on_disk(path, Some(Checksum::Sha1(expected_sha1)), None)
}

pub fn file_matches_sha256(path: &Path, expected_sha256: &str) -> bool {
    matches_on_disk(path, Some(Checksum::Sha256(expected_sha256)), None)
}

pub fn bytes_match_sha1(bytes: &[u8], expected_sha1: &str) -> bool {
    digest_matches(Sha1::new_with_prefix(bytes), expected_sha1)
}

fn digest_matches(hasher: Sha1, expected: &str) -> bool {
    hex::encode(hasher.finalize()).eq_ignore_ascii_case(expected)
}

fn is_transient(error: &Error) -> bool {
    match error {
        Error::Http { source, .. } => source
            .status()
            .is_none_or(|status| !status.is_client_error() || status.as_u16() == TOO_MANY_REQUESTS),
        Error::HashMismatch { .. } => true,
        _ => false,
    }
}

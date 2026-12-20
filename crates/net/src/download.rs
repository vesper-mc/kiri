use std::{
    borrow::Cow,
    fs::File,
    io,
    mem::DropGuard,
    path::{Path, PathBuf},
    time::Duration,
};

use futures_util::{StreamExt, TryStreamExt, stream};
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

#[derive(Clone, Debug)]
pub struct Download<'a> {
    pub url: Cow<'a, str>,
    pub path: PathBuf,
    pub sha1: Option<&'a str>,
    pub size: Option<u64>,
}

struct Transfer<'a> {
    client: &'a reqwest::Client,
    url: &'a str,
    path: &'a Path,
    sha1: Option<&'a str>,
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

async fn verify_file(download: &Download<'_>, events: &EventSender) -> Result<()> {
    let path = download.path.clone();
    let sha1 = download.sha1.map(str::to_owned);
    let size = download.size;
    tokio::task::spawn_blocking(move || verify_on_disk(&path, sha1.as_deref(), size)).await??;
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
        sha1: download.sha1,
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
        sha1: Some(sha1),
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
        let mut hasher = Sha1::new();
        while let Some(chunk) = response.chunk().await.map_err(http_error)? {
            hasher.update(&chunk);
            out.write_all(&chunk).await.map_err(io_error)?;
            *received += chunk.len() as u64;
            let _ = self.events.send(Event::BytesDownloaded {
                bytes: chunk.len() as u64,
            });
        }

        out.sync_all().await.map_err(io_error)?;

        let valid = match (self.sha1, self.size) {
            (Some(expected), _) => digest_matches(hasher, expected),
            (None, Some(expected)) => *received == expected,
            (None, None) => true,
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

async fn is_present(download: &Download<'_>) -> bool {
    let path = download.path.clone();
    let sha1 = download.sha1.map(str::to_owned);
    let size = download.size;
    tokio::task::spawn_blocking(move || matches_on_disk(&path, sha1.as_deref(), size))
        .await
        .unwrap_or(false)
}

fn matches_on_disk(path: &Path, sha1: Option<&str>, size: Option<u64>) -> bool {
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

    match sha1 {
        Some(expected) => {
            let mut hasher = Sha1::new();
            io::copy(&mut file, &mut hasher).is_ok() && digest_matches(hasher, expected)
        }
        None => size.is_some() || metadata.len() > 0,
    }
}

fn verify_on_disk(path: &Path, sha1: Option<&str>, size: Option<u64>) -> Result<()> {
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

    let valid = match sha1 {
        Some(expected) => {
            let mut hasher = Sha1::new();
            io::copy(&mut file, &mut hasher).is_ok() && digest_matches(hasher, expected)
        }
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

pub fn file_matches_sha1(path: &Path, expected_sha1: &str) -> bool {
    matches_on_disk(path, Some(expected_sha1), None)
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

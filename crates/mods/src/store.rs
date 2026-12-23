use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use kiri_fs::FileLock;
use ring::digest::{Context as RingContext, SHA512};
use sha1::{Digest, Sha1};

use crate::error::{Error, Result};

const HASH_BUFFER_SIZE: usize = 64 * 1024;
const SHA1_HEX_LENGTH: usize = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreCleanup {
    pub files: usize,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn path(&self, sha1: &str) -> Result<PathBuf> {
        if sha1.len() != SHA1_HEX_LENGTH || !sha1.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Error::InvalidHash {
                hash: sha1.to_owned(),
            });
        }

        let sha1 = sha1.to_ascii_lowercase();
        Ok(self.root.join(&sha1[..2]).join(sha1))
    }

    /// Files without an entry in a manifest are safe from `remove_unused` only while this is held.
    pub(crate) fn hold(&self) -> Result<FileLock> {
        self.lock(FileLock::shared)
    }

    pub(crate) fn insert(&self, file: &Path, sha1: &str) -> Result<PathBuf> {
        let path = self.path(sha1)?;
        if !hash_file(&path).is_ok_and(|stored| stored.sha1.eq_ignore_ascii_case(sha1)) {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
            }

            let mut input = File::open(file).map_err(|source| Error::io(file, source))?;
            kiri_fs::write_reader(&path, &mut input).map_err(|source| Error::io(&path, source))?;
        }

        Ok(path)
    }

    pub fn remove_unused(&self, used: &HashSet<String>) -> Result<StoreCleanup> {
        if !self.root.is_dir() {
            return Ok(StoreCleanup::default());
        }

        let _lock = self.lock(FileLock::exclusive)?;
        let mut cleanup = StoreCleanup::default();
        for directory in list(&self.root)?.into_iter().filter(|path| path.is_dir()) {
            for file in list(&directory)? {
                let is_used = file
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| used.contains(name));
                let metadata = fs::metadata(&file).map_err(|source| Error::io(&file, source))?;
                if is_used || is_linked_elsewhere(&metadata) {
                    continue;
                }

                fs::remove_file(&file).map_err(|source| Error::io(&file, source))?;
                cleanup.files += 1;
                cleanup.size += metadata.len();
            }

            let _ = fs::remove_dir(&directory);
        }

        Ok(cleanup)
    }

    fn lock(&self, lock: fn(PathBuf) -> io::Result<FileLock>) -> Result<FileLock> {
        fs::create_dir_all(&self.root).map_err(|source| Error::io(&self.root, source))?;
        let path = self.root.join(".lock");
        lock(path.clone()).map_err(|source| Error::io(path, source))
    }
}

pub(crate) struct FileHash {
    pub(crate) sha1: String,
    pub(crate) sha512: String,
    pub(crate) size: u64,
}

pub(crate) fn hash_file(path: &Path) -> Result<FileHash> {
    let mut file = File::open(path).map_err(|source| Error::io(path, source))?;
    let mut sha1 = Sha1::new();
    let mut sha512 = RingContext::new(&SHA512);
    let mut buffer = vec![0_u8; HASH_BUFFER_SIZE];
    let mut size = 0_u64;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|source| Error::io(path, source))?;
        if read == 0 {
            break;
        }

        let chunk = &buffer[..read];
        sha1.update(chunk);
        sha512.update(chunk);
        size += read as u64;
    }

    Ok(FileHash {
        sha1: hex::encode(sha1.finalize()),
        sha512: hex::encode(sha512.finish().as_ref()),
        size,
    })
}

fn list(directory: &Path) -> Result<Vec<PathBuf>> {
    fs::read_dir(directory)
        .and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect()
        })
        .map_err(|source| Error::io(directory, source))
}

#[cfg(unix)]
fn is_linked_elsewhere(metadata: &fs::Metadata) -> bool {
    std::os::unix::fs::MetadataExt::nlink(metadata) > 1
}

#[cfg(not(unix))]
fn is_linked_elsewhere(_: &fs::Metadata) -> bool {
    false
}

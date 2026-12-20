use std::{io, path::PathBuf};

use kiri_fs::UnsafePath;
use kiri_meta::{libraries::LibraryError, maven::InvalidMavenCoordinate};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Net(#[from] kiri_net::Error),

    #[error(transparent)]
    Auth(#[from] kiri_auth::Error),

    #[error(transparent)]
    Loader(#[from] kiri_loader::Error),

    #[error(transparent)]
    UnsafePath(#[from] UnsafePath),

    #[error(transparent)]
    InvalidMavenCoordinate(#[from] InvalidMavenCoordinate),

    #[error("io error at {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },

    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("cannot read zip {}: {source}", path.display())]
    Zip {
        path: PathBuf,
        source: zip::result::ZipError,
    },

    #[error("invalid instance archive {}: {reason}", path.display())]
    InvalidArchive { path: PathBuf, reason: String },

    #[error("background task failed: {0}")]
    Task(#[from] tokio::task::JoinError),

    #[error("invalid asset hash: {hash}")]
    InvalidAssetHash { hash: String },

    #[error("{what} not found: {name}")]
    NotFound { what: &'static str, name: String },

    #[error("{what} is not installed locally: {name}")]
    NotInstalled { what: &'static str, name: String },

    #[error(
        "invalid instance name: {name:?} (use letters, digits, `-`, `_` and `.`, not starting with `.`)"
    )]
    InvalidInstanceName { name: String },

    #[error(
        "invalid backup name: {name:?} (use letters, digits, `-`, `_` and `.`, not starting with `.`)"
    )]
    InvalidBackupName { name: String },

    #[error("{what} already exists: {name}")]
    AlreadyExists { what: &'static str, name: String },

    #[error("no working Java found; install one or set JAVA_HOME")]
    JavaNotFound,

    #[error("no Java runtime {component} for {os} {arch}")]
    RuntimeUnavailable {
        component: String,
        os: &'static str,
        arch: &'static str,
    },

    #[error("unsafe path in Java runtime manifest: {path}")]
    InvalidRuntimePath { path: String },

    #[error("could not determine the data directory")]
    NoDataDir,
}

impl Error {
    pub fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

impl From<LibraryError> for Error {
    fn from(error: LibraryError) -> Self {
        match error {
            LibraryError::UnsafePath(error) => Self::UnsafePath(error),
            LibraryError::InvalidMavenCoordinate(error) => Self::InvalidMavenCoordinate(error),
        }
    }
}

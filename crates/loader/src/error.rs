use std::{io, path::PathBuf};

use kiri_fs::UnsafePath;
use kiri_meta::{libraries::LibraryError, maven::InvalidMavenCoordinate};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Net(#[from] kiri_net::Error),

    #[error("io error at {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },

    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("cannot read zip {}: {source}", path.display())]
    Zip {
        path: PathBuf,
        source: zip::result::ZipError,
    },

    #[error("background task failed: {0}")]
    Task(#[from] tokio::task::JoinError),

    #[error(transparent)]
    UnsafePath(#[from] UnsafePath),

    #[error(transparent)]
    InvalidMavenCoordinate(#[from] InvalidMavenCoordinate),

    #[error("{what} not found: {name}")]
    NotFound { what: &'static str, name: String },

    #[error("{loader} {loader_version} for Minecraft {game_version} is not installed locally")]
    NotInstalled {
        loader: &'static str,
        game_version: String,
        loader_version: String,
    },

    #[error("no {loader} versions available for Minecraft {game_version}")]
    LoaderUnavailable {
        loader: &'static str,
        game_version: String,
    },

    #[error("invalid {loader} installer: {detail}")]
    Installer {
        loader: &'static str,
        detail: String,
    },

    #[error("{loader} processor {processor} failed: {detail}")]
    Processor {
        loader: &'static str,
        processor: String,
        detail: String,
    },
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

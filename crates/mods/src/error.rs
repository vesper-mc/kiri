use std::{io, path::PathBuf};

use kiri_fs::UnsafePath;
use kiri_meta::loader::LoaderKind;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Net(#[from] kiri_net::Error),

    #[error(transparent)]
    UnsafePath(#[from] UnsafePath),

    #[error("io error at {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },

    #[error("archive error at {}: {source}", path.display())]
    Zip {
        path: PathBuf,
        source: zip::result::ZipError,
    },

    #[error("request to {url} failed: {source}")]
    Http { url: String, source: reqwest::Error },

    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("{what} not found: {name}")]
    NotFound { what: &'static str, name: String },

    #[error("{slug} is a {kind}, not a mod")]
    NotAMod { slug: String, kind: String },

    #[error("{slug} is a {kind}, not a modpack")]
    NotAModpack { slug: String, kind: String },

    #[error("invalid modpack: {reason}")]
    InvalidModpack { reason: String },

    #[error("no downloadable version found for modpack {slug}")]
    NoModpackVersion { slug: String },

    #[error("instance {instance} is vanilla and has no mod loader")]
    VanillaInstance { instance: String },

    #[error("no version of {slug} matches Minecraft {game_version} ({loader})")]
    NoCompatibleVersion {
        slug: String,
        game_version: String,
        loader: LoaderKind,
    },

    #[error("version {version} of {slug} has no downloadable file")]
    NoVersionFile { slug: String, version: String },
}

impl Error {
    pub fn io(path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    pub fn http(url: impl Into<String>, source: reqwest::Error) -> Self {
        Self::Http {
            url: url.into(),
            source,
        }
    }

    pub fn invalid_modpack(reason: impl Into<String>) -> Self {
        Self::InvalidModpack {
            reason: reason.into(),
        }
    }
}

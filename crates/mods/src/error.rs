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

    #[error("{slug} is a {kind}, not a {expected}")]
    WrongProjectType {
        slug: String,
        kind: String,
        expected: &'static str,
    },

    #[error("{} is not a {expected} file (*{extension})", path.display())]
    WrongFileType {
        path: PathBuf,
        expected: &'static str,
        extension: &'static str,
    },

    #[error("{name} was added from a local file, so there is nothing to update it from")]
    LocalFile { name: String },

    #[error("{} already exists with different contents", path.display())]
    FileExists { path: PathBuf },

    #[error("invalid sha1 hash: {hash:?}")]
    InvalidHash { hash: String },

    #[error("{slug} is a {kind}, not a modpack")]
    NotAModpack { slug: String, kind: String },

    #[error("invalid modpack: {reason}")]
    InvalidModpack { reason: String },

    #[error("no downloadable version found for modpack {slug}")]
    NoModpackVersion { slug: String },

    #[error("instance {instance} is vanilla and has no mod loader")]
    VanillaInstance { instance: String },

    #[error("instance {instance} runs {loader} and uses plugins, not mods")]
    ModsUnsupported {
        instance: String,
        loader: LoaderKind,
    },

    #[error("instance {instance} does not run a plugin server{}", loader_suffix(*loader))]
    PluginsUnsupported {
        instance: String,
        loader: Option<LoaderKind>,
    },

    #[error("no version of {slug} matches Minecraft {game_version}{}", loader_suffix(*loader))]
    NoCompatibleVersion {
        slug: String,
        game_version: String,
        loader: Option<LoaderKind>,
    },

    #[error("version {version} of {slug} has no downloadable file")]
    NoVersionFile { slug: String, version: String },

    #[error("duplicate {kind} entry in manifest: {name}")]
    DuplicateEntry { kind: &'static str, name: String },

    #[error("{name} is not available locally; run without --offline to download it")]
    OfflineUnavailable { name: String },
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

fn loader_suffix(loader: Option<LoaderKind>) -> String {
    loader.map_or_else(String::new, |loader| format!(" ({loader})"))
}

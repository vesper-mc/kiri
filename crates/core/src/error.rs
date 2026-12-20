use std::{io, path::PathBuf};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io error at {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },

    #[error("request to {url} failed: {source}")]
    Http { url: String, source: reqwest::Error },

    #[error("cannot build the HTTP client: {0}")]
    HttpClient(#[source] reqwest::Error),

    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("hash mismatch for {}", path.display())]
    HashMismatch { path: PathBuf },

    #[error("cannot read zip {}: {source}", path.display())]
    Zip {
        path: PathBuf,
        source: zip::result::ZipError,
    },

    #[error("background task failed: {0}")]
    Task(#[from] tokio::task::JoinError),

    #[error("invalid asset hash: {hash}")]
    InvalidAssetHash { hash: String },

    #[error("{what} not found: {name}")]
    NotFound { what: &'static str, name: String },

    #[error(
        "invalid instance name: {name:?} (use letters, digits, `-`, `_` and `.`, not starting with `.`)"
    )]
    InvalidInstanceName { name: String },

    #[error("{what} already exists: {name}")]
    AlreadyExists { what: &'static str, name: String },

    #[error("invalid account name: {name:?} (use 1 to 16 letters, digits or `_`)")]
    InvalidAccountName { name: String },

    #[error("cannot open the accounts file {}: it is damaged or was saved on another machine", path.display())]
    AccountsUnreadable { path: PathBuf },

    #[error("{name} is an offline account and has nothing to refresh")]
    NotMicrosoftAccount { name: String },

    #[error("Microsoft sign-in failed at {step}: {detail}")]
    SignIn { step: &'static str, detail: String },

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

    #[error("unsafe path in metadata: {path}")]
    UnsafePath { path: String },

    #[error("invalid Maven coordinate: {coordinate}")]
    InvalidMavenCoordinate { coordinate: String },

    #[error("no {loader} versions available for Minecraft {game_version}")]
    LoaderUnavailable {
        loader: &'static str,
        game_version: String,
    },

    #[error("invalid Forge installer: {detail}")]
    ForgeInstaller { detail: String },

    #[error("Forge processor {processor} failed: {detail}")]
    ForgeProcessor { processor: String, detail: String },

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

    pub fn http(url: impl Into<String>, source: reqwest::Error) -> Self {
        Self::Http {
            url: url.into(),
            source,
        }
    }
}

use std::{io, path::PathBuf};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io error at {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },

    #[error("request to {url} failed: {source}")]
    Http { url: String, source: reqwest::Error },

    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("{what} not found: {name}")]
    NotFound { what: &'static str, name: String },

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

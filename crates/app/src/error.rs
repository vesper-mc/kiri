use kiri_meta::loader::LoaderKind;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Core(#[from] kiri_core::Error),

    #[error(transparent)]
    Mods(#[from] kiri_mods::Error),

    #[error(
        "cannot resolve latest {kind} version for Minecraft {game_version} in offline mode; pin a version in kiri.toml or run without --offline"
    )]
    LoaderVersionNotCached {
        kind: LoaderKind,
        game_version: String,
    },
}

impl From<kiri_auth::Error> for Error {
    fn from(error: kiri_auth::Error) -> Self {
        Self::Core(error.into())
    }
}

impl From<kiri_loader::Error> for Error {
    fn from(error: kiri_loader::Error) -> Self {
        Self::Core(error.into())
    }
}

impl From<kiri_net::Error> for Error {
    fn from(error: kiri_net::Error) -> Self {
        Self::Core(error.into())
    }
}

impl From<tokio::task::JoinError> for Error {
    fn from(error: tokio::task::JoinError) -> Self {
        Self::Core(error.into())
    }
}

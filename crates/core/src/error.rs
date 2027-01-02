use std::{io, path::PathBuf};

use kiri_fs::UnsafePath;
use kiri_meta::{
    libraries::LibraryError, loader::LoaderKind, maven::InvalidMavenCoordinate, nbt::NbtError,
};

use crate::launch::LaunchCommand;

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

    #[error("invalid TOML: {0}")]
    Toml(#[from] toml::de::Error),

    #[error("cannot serialize TOML: {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    #[error("invalid manifest: {reason}")]
    InvalidManifest { reason: String },

    #[error(
        "instance {name} is a {existing} instance, but manifest declares a {declared} instance"
    )]
    ManifestSideMismatch {
        name: String,
        existing: &'static str,
        declared: &'static str,
    },

    #[error("cannot read zip {}: {source}", path.display())]
    Zip {
        path: PathBuf,
        source: zip::result::ZipError,
    },

    #[error("invalid instance archive {}: {reason}", path.display())]
    InvalidArchive { path: PathBuf, reason: String },

    #[error("no Minecraft world (level.dat) in {}", path.display())]
    NotAWorld { path: PathBuf },

    #[error("{} contains more than one world", path.display())]
    SeveralWorlds { path: PathBuf },

    #[error("several worlds are called {name}; use the directory name instead")]
    AmbiguousWorld { name: String },

    #[error("cannot read {}: {source}", path.display())]
    Nbt { path: PathBuf, source: NbtError },

    #[error("options must be single lines, and their names cannot contain a colon: {key}")]
    InvalidOption { key: String },

    #[error(
        "invalid server property: {key:?} (names consist of letters, digits, dots, dashes and underscores)"
    )]
    InvalidProperty { key: String },

    #[error("background task failed: {0}")]
    Task(#[from] tokio::task::JoinError),

    #[error("invalid asset hash: {hash}")]
    InvalidAssetHash { hash: String },

    #[error("{what} not found: {name}")]
    NotFound { what: &'static str, name: String },

    #[error("{what} is not installed locally: {name}")]
    NotInstalled { what: &'static str, name: String },

    #[error(
        "invalid instance name: {name:?} (it must not be empty, start or end with a space, or contain control characters)"
    )]
    InvalidInstanceName { name: String },

    #[error("invalid backup name: {name:?} (it must work as a file name on every system)")]
    InvalidBackupName { name: String },

    #[error("{what} already exists: {name}")]
    AlreadyExists { what: &'static str, name: String },

    #[error("instance {name} is running; close the game first")]
    InstanceRunning { name: String },

    #[error("instance {name} is being changed by another command; try again when it is done")]
    InstanceBusy { name: String },

    #[error("instance {name} could not be stopped; it is still running (pid {pid})")]
    StillRunning { name: String, pid: u32 },

    #[error("client {client} of instance {name} is already running")]
    ClientRunning { name: String, client: String },

    #[error("there is no server for Minecraft {version}")]
    ServerUnavailable { version: String },

    #[error("{loader} only runs as a server; create one with `instance add-server`")]
    ServerOnlyLoader { loader: LoaderKind },

    #[error("no working Java found; install one or set JAVA_HOME")]
    JavaNotFound,

    #[error(
        "Minecraft {version} cannot run headless; only versions that use SDL can (26.3 and newer)"
    )]
    HeadlessUnsupported { version: String },

    #[error("no Java runtime {component} for {os} {arch}")]
    RuntimeUnavailable {
        component: String,
        os: &'static str,
        arch: &'static str,
    },

    #[error("Java runtime {component} is in use by a running instance; close the game first")]
    RuntimeInUse { component: String },

    #[error("a game is being launched or Java is being installed; try again when it is done")]
    RuntimesBusy,

    #[error("unsafe path in Java runtime manifest: {path}")]
    InvalidRuntimePath { path: String },

    #[error("cannot start {}", executable.display())]
    CannotStart {
        executable: PathBuf,
        source: io::Error,
    },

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

    pub(crate) fn cannot_start(command: &LaunchCommand, source: io::Error) -> Self {
        Self::CannotStart {
            executable: command.executable.clone(),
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

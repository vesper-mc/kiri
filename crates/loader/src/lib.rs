pub mod error;
pub mod fabric;
pub mod forge;
pub mod neoforge;
pub mod paper;
pub mod paths;
pub mod quilt;
pub mod version;

use std::{
    borrow::Cow,
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

use kiri_meta::{
    libraries,
    loader::LoaderKind,
    profile::{ServerLaunchSpec, ServerProfile, VersionProfile},
    rules::Environment,
    side::Side,
    version::Library,
};
use kiri_net::{
    download::{CheckedDownload, Checksum, Download, download_all, verify_all, verify_checked_all},
    event::EventSender,
};

pub use error::{Error, Result};
pub use paths::LoaderPaths;

pub async fn load_installed(
    paths: &LoaderPaths,
    events: &EventSender,
    side: Side,
    kind: LoaderKind,
    game_version: &str,
    loader_version: &str,
) -> Result<VersionProfile> {
    let profile_path = paths.side_profile(side, kind, game_version, loader_version)?;
    let bytes = match tokio::fs::read(&profile_path).await {
        Ok(bytes) => bytes,
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            return Err(Error::NotInstalled {
                loader: loader_name(kind),
                game_version: game_version.to_owned(),
                loader_version: loader_version.to_owned(),
            });
        }
        Err(source) => return Err(Error::io(profile_path, source)),
    };
    let profile: VersionProfile = serde_json::from_slice(&bytes)?;
    verify_libraries(paths, events, &Environment::host(), &profile.libraries).await?;
    Ok(profile)
}

pub async fn load_installed_server(
    paths: &LoaderPaths,
    events: &EventSender,
    kind: LoaderKind,
    game_version: &str,
    loader_version: &str,
) -> Result<ServerProfile> {
    let profile_path = paths.server_profile(kind, game_version, loader_version)?;
    let bytes = match tokio::fs::read(&profile_path).await {
        Ok(bytes) => bytes,
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            return Err(Error::NotInstalled {
                loader: loader_name(kind),
                game_version: game_version.to_owned(),
                loader_version: loader_version.to_owned(),
            });
        }
        Err(source) => return Err(Error::io(profile_path, source)),
    };
    let profile: ServerProfile = serde_json::from_slice(&bytes)?;
    verify_server_files(paths, events, &Environment::host(), &profile).await?;
    Ok(profile)
}

async fn verify_server_files(
    paths: &LoaderPaths,
    events: &EventSender,
    environment: &Environment<'_>,
    profile: &ServerProfile,
) -> Result<()> {
    let mut checks = Vec::new();
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();

    for file in &profile.files {
        let path = kiri_fs::safe_join(paths.root(), &file.path)?;
        if seen.insert(path.clone()) {
            let checksum = file
                .sha256
                .as_deref()
                .map(Checksum::Sha256)
                .or_else(|| file.sha1.as_deref().map(Checksum::Sha1));
            checks.push(CheckedDownload {
                url: Cow::Borrowed(""),
                path,
                checksum,
                size: file.size,
            });
        }
    }

    let mut require_path = |path: PathBuf| {
        if seen.insert(path.clone()) {
            checks.push(CheckedDownload {
                url: Cow::Borrowed(""),
                path,
                checksum: None,
                size: None,
            });
        }
    };

    match &profile.launch {
        ServerLaunchSpec::BundledJar { jar, .. } => {
            require_path(kiri_fs::safe_join(paths.root(), jar)?);
        }
        ServerLaunchSpec::ShimJar { library } => {
            require_path(paths.safe_library(library)?);
        }
        ServerLaunchSpec::ArgsFile { unix, windows } => {
            let args_file = if environment.os == "windows" {
                windows.as_deref()
            } else {
                unix.as_deref()
            }
            .ok_or_else(|| Error::Installer {
                loader: "server",
                detail: format!("missing argument file for {}", environment.os),
            })?;
            require_path(paths.safe_library(args_file)?);
        }
        ServerLaunchSpec::Classpath { libraries, .. } => {
            for library in libraries {
                require_path(paths.safe_library(library)?);
            }
        }
    }

    Ok(verify_checked_all(&checks, events).await?)
}

pub(crate) async fn install_libraries(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    events: &EventSender,
    environment: &Environment<'_>,
    libraries: &[Library],
) -> Result<()> {
    install_libraries_for_side(client, paths, events, environment, libraries, Side::Client).await
}

pub(crate) async fn install_libraries_for_side(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    events: &EventSender,
    environment: &Environment<'_>,
    libraries: &[Library],
    side: Side,
) -> Result<()> {
    let mut downloads: Vec<Download<'_>> =
        libraries::resolve_downloads_for_side(libraries, environment, &paths.libraries(), side)?
            .into_iter()
            .map(|download| Download {
                url: download.url,
                path: download.path,
                sha1: download.sha1,
                size: download.size,
            })
            .collect();
    downloads.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    downloads.dedup_by(|left, right| left.path == right.path);
    Ok(download_all(client, &downloads, events).await?)
}

async fn verify_libraries(
    paths: &LoaderPaths,
    events: &EventSender,
    environment: &Environment<'_>,
    libraries: &[Library],
) -> Result<()> {
    let mut downloads: Vec<Download<'_>> =
        libraries::resolve_downloads(libraries, environment, &paths.libraries())?
            .into_iter()
            .map(|download| Download {
                url: download.url,
                path: download.path,
                sha1: download.sha1,
                size: download.size,
            })
            .collect();
    for library in libraries
        .iter()
        .filter(|library| libraries::is_applicable(library, environment))
    {
        if let Some(artifact) = libraries::main_artifact(library)
            && artifact.download.url.is_empty()
        {
            downloads.push(Download {
                url: Cow::Borrowed(""),
                path: paths.safe_library(&artifact.path)?,
                sha1: (!artifact.download.sha1.is_empty())
                    .then_some(artifact.download.sha1.as_str()),
                size: (artifact.download.size > 0).then_some(artifact.download.size),
            });
        }
    }

    downloads.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    downloads.dedup_by(|left, right| left.path == right.path);
    Ok(verify_all(&downloads, events).await?)
}

pub(crate) fn relative_path(root: &Path, path: &Path) -> Result<String> {
    let relative = path.strip_prefix(root).map_err(|_| Error::Installer {
        loader: "server",
        detail: format!("path {} is outside {}", path.display(), root.display()),
    })?;
    let parts: Vec<String> = relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect();
    Ok(parts.join("/"))
}

fn loader_name(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Fabric => "fabric",
        LoaderKind::Forge => "forge",
        LoaderKind::Quilt => "quilt",
        LoaderKind::NeoForge => "neoforge",
        LoaderKind::Paper => "paper",
    }
}

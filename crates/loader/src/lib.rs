pub mod error;
pub mod fabric;
pub mod forge;
pub mod neoforge;
pub mod paths;
pub mod quilt;

use std::{borrow::Cow, io};

use kiri_meta::{
    libraries, loader::LoaderKind, profile::VersionProfile, rules::Environment, side::Side,
    version::Library,
};
use kiri_net::{
    download::{Download, download_all, verify_all},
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

pub(crate) async fn install_libraries(
    client: &reqwest::Client,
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

fn loader_name(kind: LoaderKind) -> &'static str {
    match kind {
        LoaderKind::Fabric => "fabric",
        LoaderKind::Forge => "forge",
        LoaderKind::Quilt => "quilt",
        LoaderKind::NeoForge => "neoforge",
    }
}

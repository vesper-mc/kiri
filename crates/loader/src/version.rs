use kiri_meta::loader::LoaderKind;

use crate::{LoaderPaths, Result, fabric, forge, neoforge, paper, quilt};

pub async fn resolve(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    kind: LoaderKind,
    requested: Option<&str>,
    game_version: &str,
) -> Result<String> {
    match kind {
        LoaderKind::Fabric => {
            let versions = fabric::fetch_versions(client, paths, game_version).await?;
            fabric::resolve_version(&versions, requested, game_version)
                .map(|found| found.version.clone())
        }
        LoaderKind::Forge => {
            let versions = forge::fetch_versions(client, paths, game_version).await?;
            forge::resolve_version(&versions, requested, game_version)
                .map(|found| found.version.clone())
        }
        LoaderKind::Quilt => {
            let versions = quilt::fetch_versions(client, paths, game_version).await?;
            quilt::resolve_version(&versions, requested, game_version)
                .map(|found| found.version.clone())
        }
        LoaderKind::NeoForge => {
            let versions = neoforge::fetch_versions(client, paths, game_version).await?;
            neoforge::resolve_version(&versions, requested, game_version)
                .map(|found| found.version.clone())
        }
        LoaderKind::Paper => {
            let versions = paper::fetch_versions(client, paths, game_version).await?;
            paper::resolve_version(&versions, requested, game_version)
                .map(|found| found.version.clone())
        }
    }
}

pub fn latest_cached(paths: &LoaderPaths, kind: LoaderKind, game_version: &str) -> Result<String> {
    match kind {
        LoaderKind::Fabric => {
            let versions = fabric::cached_versions(paths, game_version);
            fabric::resolve_version(&versions, None, game_version)
                .map(|found| found.version.clone())
        }
        LoaderKind::Forge => {
            let versions = forge::cached_versions(paths, game_version);
            forge::resolve_version(&versions, None, game_version).map(|found| found.version.clone())
        }
        LoaderKind::Quilt => {
            let versions = quilt::cached_versions(paths, game_version);
            quilt::resolve_version(&versions, None, game_version).map(|found| found.version.clone())
        }
        LoaderKind::NeoForge => {
            let versions = neoforge::cached_versions(paths, game_version);
            neoforge::resolve_version(&versions, None, game_version)
                .map(|found| found.version.clone())
        }
        LoaderKind::Paper => {
            let versions = paper::cached_versions(paths, game_version);
            paper::resolve_version(&versions, None, game_version).map(|found| found.version.clone())
        }
    }
}

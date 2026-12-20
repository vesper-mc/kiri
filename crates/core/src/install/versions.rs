use std::time::Duration;

use kiri_meta::manifest::{VersionEntry, VersionManifest};
use kiri_net::cache;

use crate::{
    error::{Error, Result},
    paths::Paths,
};

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const MANIFEST_FILE: &str = "version_manifest_v2.json";
const MANIFEST_MAX_AGE: Duration = Duration::from_secs(10 * 60);

pub async fn fetch_manifest(client: &reqwest::Client, paths: &Paths) -> Result<VersionManifest> {
    fetch_manifest_from(client, paths, MANIFEST_URL).await
}

pub async fn fetch_manifest_from(
    client: &reqwest::Client,
    paths: &Paths,
    url: &str,
) -> Result<VersionManifest> {
    Ok(cache::load_or_fetch(
        client,
        url,
        &paths.cache().join(MANIFEST_FILE),
        MANIFEST_MAX_AGE,
    )
    .await?)
}

/// Whatever the cache holds, however old; `None` when there is no readable cache.
pub fn cached_manifest(paths: &Paths) -> Option<VersionManifest> {
    let contents = std::fs::read(paths.cache().join(MANIFEST_FILE)).ok()?;
    serde_json::from_slice(&contents).ok()
}

pub fn find_entry<'a>(manifest: &'a VersionManifest, id: &str) -> Result<&'a VersionEntry> {
    manifest
        .versions
        .iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| Error::NotFound {
            what: "version",
            name: id.to_owned(),
        })
}

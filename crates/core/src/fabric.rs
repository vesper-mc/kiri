use std::{fs, path::PathBuf, time::Duration};

use kiri_meta::{fabric::LoaderEntry, profile::VersionProfile};

use crate::{
    cache,
    error::{Error, Result},
    event::EventSender,
    file, install,
    loader::LoaderKind,
    paths::{self, Paths},
    rules::Environment,
};

const META_URL: &str = "https://meta.fabricmc.net";
const CACHE_MAX_AGE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FabricVersion {
    pub version: String,
    pub stable: bool,
}

pub async fn fetch_versions(
    client: &reqwest::Client,
    paths: &Paths,
    game_version: &str,
) -> Result<Vec<FabricVersion>> {
    fetch_versions_from(client, paths, META_URL, game_version).await
}

pub async fn fetch_versions_from(
    client: &reqwest::Client,
    paths: &Paths,
    meta_url: &str,
    game_version: &str,
) -> Result<Vec<FabricVersion>> {
    let safe_version = paths::safe_segment(game_version)?;
    let url = format!(
        "{}/v2/versions/loader/{safe_version}",
        meta_url.trim_end_matches('/')
    );
    let entries: Vec<LoaderEntry> = cache::load_or_fetch(
        client,
        &url,
        &loaders_cache_file(paths, safe_version),
        CACHE_MAX_AGE,
    )
    .await?;
    Ok(fabric_versions(entries))
}

pub fn cached_versions(paths: &Paths, game_version: &str) -> Vec<FabricVersion> {
    paths::safe_segment(game_version)
        .ok()
        .and_then(|safe_version| fs::read(loaders_cache_file(paths, safe_version)).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .map(fabric_versions)
        .unwrap_or_default()
}

fn loaders_cache_file(paths: &Paths, safe_version: &str) -> PathBuf {
    paths
        .cache()
        .join(format!("fabric_loaders_{safe_version}.json"))
}

fn fabric_versions(entries: Vec<LoaderEntry>) -> Vec<FabricVersion> {
    entries
        .into_iter()
        .map(|entry| FabricVersion {
            version: entry.loader.version,
            stable: entry.loader.stable,
        })
        .collect()
}

pub fn resolve_version<'a>(
    versions: &'a [FabricVersion],
    requested: Option<&str>,
    game_version: &str,
) -> Result<&'a FabricVersion> {
    if versions.is_empty() {
        return Err(Error::LoaderUnavailable {
            loader: "fabric",
            game_version: game_version.to_owned(),
        });
    }

    match requested {
        Some(wanted) => versions
            .iter()
            .find(|entry| entry.version == wanted)
            .ok_or_else(|| Error::NotFound {
                what: "fabric loader",
                name: wanted.to_owned(),
            }),
        None => versions
            .iter()
            .find(|entry| entry.stable)
            .or_else(|| versions.first())
            .ok_or_else(|| Error::LoaderUnavailable {
                loader: "fabric",
                game_version: game_version.to_owned(),
            }),
    }
}

pub struct FabricInstaller<'a> {
    client: &'a reqwest::Client,
    paths: &'a Paths,
    events: &'a EventSender,
    environment: Environment,
    meta_url: &'a str,
}

impl<'a> FabricInstaller<'a> {
    pub fn new(client: &'a reqwest::Client, paths: &'a Paths, events: &'a EventSender) -> Self {
        Self {
            client,
            paths,
            events,
            environment: Environment::host(),
            meta_url: META_URL,
        }
    }

    pub fn with_meta_url(self, meta_url: &'a str) -> Self {
        Self { meta_url, ..self }
    }

    pub async fn install(
        &self,
        game_version: &str,
        loader_version: &str,
    ) -> Result<VersionProfile> {
        let profile = self
            .fetch_or_load_profile(game_version, loader_version)
            .await?;
        install::install_libraries(
            self.client,
            self.paths,
            self.events,
            &self.environment,
            &profile.libraries,
        )
        .await?;
        Ok(profile)
    }

    async fn fetch_or_load_profile(
        &self,
        game_version: &str,
        loader_version: &str,
    ) -> Result<VersionProfile> {
        let profile_path =
            self.paths
                .loader_profile(LoaderKind::Fabric, game_version, loader_version)?;
        if let Ok(bytes) = tokio::fs::read(&profile_path).await
            && let Ok(profile) = serde_json::from_slice::<VersionProfile>(&bytes)
        {
            return Ok(profile);
        }

        let url = format!(
            "{}/v2/versions/loader/{game_version}/{loader_version}/profile/json",
            self.meta_url.trim_end_matches('/')
        );
        let bytes = async {
            self.client
                .get(&url)
                .send()
                .await?
                .error_for_status()?
                .bytes()
                .await
        }
        .await
        .map_err(|source| Error::http(&url, source))?;
        let profile: VersionProfile = serde_json::from_slice(&bytes)?;
        if let Some(parent) = profile_path.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }

        file::write(&profile_path, &bytes).map_err(|source| Error::io(&profile_path, source))?;
        Ok(profile)
    }
}

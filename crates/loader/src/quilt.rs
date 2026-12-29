use std::{fs, path::PathBuf, time::Duration};

use kiri_meta::{
    loader::LoaderKind, profile::VersionProfile, quilt::LoaderEntry, rules::Environment, side::Side,
};
use kiri_net::{cache, event::EventSender};

use crate::{
    error::{Error, Result},
    install_libraries,
    paths::LoaderPaths,
};

const META_URL: &str = "https://meta.quiltmc.org";
const CACHE_MAX_AGE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuiltVersion {
    pub version: String,
    pub stable: bool,
}

pub async fn fetch_versions(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    game_version: &str,
) -> Result<Vec<QuiltVersion>> {
    fetch_versions_from(client, paths, META_URL, game_version).await
}

pub async fn fetch_versions_from(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    meta_url: &str,
    game_version: &str,
) -> Result<Vec<QuiltVersion>> {
    let safe_version = kiri_fs::safe_segment(game_version)?;
    let url = format!(
        "{}/v3/versions/loader/{safe_version}",
        meta_url.trim_end_matches('/')
    );
    let entries: Vec<LoaderEntry> = cache::load_or_fetch(
        client,
        &url,
        &loaders_cache_file(paths, safe_version),
        CACHE_MAX_AGE,
    )
    .await?;
    Ok(quilt_versions(entries))
}

pub fn cached_versions(paths: &LoaderPaths, game_version: &str) -> Vec<QuiltVersion> {
    kiri_fs::safe_segment(game_version)
        .ok()
        .and_then(|safe_version| fs::read(loaders_cache_file(paths, safe_version)).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .map(quilt_versions)
        .unwrap_or_default()
}

fn loaders_cache_file(paths: &LoaderPaths, safe_version: &str) -> PathBuf {
    paths
        .cache()
        .join(format!("quilt_loaders_{safe_version}.json"))
}

fn quilt_versions(entries: Vec<LoaderEntry>) -> Vec<QuiltVersion> {
    entries
        .into_iter()
        .map(|entry| {
            let version = entry.loader.version;
            let stable = !version.contains('-');
            QuiltVersion { version, stable }
        })
        .collect()
}

pub fn resolve_version<'a>(
    versions: &'a [QuiltVersion],
    requested: Option<&str>,
    game_version: &str,
) -> Result<&'a QuiltVersion> {
    if versions.is_empty() {
        return Err(Error::LoaderUnavailable {
            loader: "quilt",
            game_version: game_version.to_owned(),
        });
    }

    match requested {
        Some(wanted) => versions
            .iter()
            .find(|entry| entry.version == wanted)
            .ok_or_else(|| Error::NotFound {
                what: "quilt loader",
                name: wanted.to_owned(),
            }),
        None => versions
            .iter()
            .find(|entry| entry.stable)
            .or_else(|| versions.first())
            .ok_or_else(|| Error::LoaderUnavailable {
                loader: "quilt",
                game_version: game_version.to_owned(),
            }),
    }
}

pub struct QuiltInstaller<'a> {
    client: &'a reqwest::Client,
    paths: &'a LoaderPaths,
    events: &'a EventSender,
    environment: Environment<'static>,
    meta_url: &'a str,
    side: Side,
}

impl<'a> QuiltInstaller<'a> {
    pub fn new(
        client: &'a reqwest::Client,
        paths: &'a LoaderPaths,
        events: &'a EventSender,
    ) -> Self {
        Self {
            client,
            paths,
            events,
            environment: Environment::host(),
            meta_url: META_URL,
            side: Side::Client,
        }
    }

    pub fn with_meta_url(self, meta_url: &'a str) -> Self {
        Self { meta_url, ..self }
    }

    pub fn with_side(self, side: Side) -> Self {
        Self { side, ..self }
    }

    pub async fn install(
        &self,
        game_version: &str,
        loader_version: &str,
    ) -> Result<VersionProfile> {
        let profile = self
            .fetch_or_load_profile(game_version, loader_version)
            .await?;
        install_libraries(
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
                .side_profile(self.side, LoaderKind::Quilt, game_version, loader_version)?;
        if let Ok(bytes) = tokio::fs::read(&profile_path).await
            && let Ok(profile) = serde_json::from_slice::<VersionProfile>(&bytes)
        {
            return Ok(profile);
        }

        let profile_name = match self.side {
            Side::Client => "profile",
            Side::Server => "server",
        };
        let url = format!(
            "{}/v3/versions/loader/{game_version}/{loader_version}/{profile_name}/json",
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
        .map_err(|source| kiri_net::Error::http(&url, source))?;
        let profile: VersionProfile = serde_json::from_slice(&bytes)?;
        tokio::task::spawn_blocking(move || {
            if let Some(parent) = profile_path.parent() {
                fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
            }

            kiri_fs::write(&profile_path, &bytes).map_err(|source| Error::io(&profile_path, source))
        })
        .await??;
        Ok(profile)
    }
}

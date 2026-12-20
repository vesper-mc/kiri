use std::path::PathBuf;

use kiri_meta::{
    assets::AssetIndex,
    manifest::VersionEntry,
    version::{Library, Version},
};

use crate::{
    assets,
    download::{Download, download_all, read_or_download},
    error::Result,
    event::EventSender,
    libraries, natives,
    paths::Paths,
    rules::Environment,
};

const RESOURCES_URL: &str = "https://resources.download.minecraft.net";

pub struct Installer<'a> {
    client: &'a reqwest::Client,
    paths: &'a Paths,
    events: &'a EventSender,
    environment: Environment,
    resources_url: &'a str,
}

struct NativeJar {
    jar: PathBuf,
    excluded_prefixes: Vec<String>,
}

impl<'a> Installer<'a> {
    pub fn new(client: &'a reqwest::Client, paths: &'a Paths, events: &'a EventSender) -> Self {
        Self {
            client,
            paths,
            events,
            environment: Environment::host(),
            resources_url: RESOURCES_URL,
        }
    }

    pub fn with_resources_url(self, resources_url: &'a str) -> Self {
        Self {
            resources_url,
            ..self
        }
    }

    /// Idempotent: files that are already present and valid are not downloaded again.
    pub async fn install(&self, entry: &VersionEntry) -> Result<Version> {
        let version: Version = serde_json::from_slice(
            &read_or_download(
                self.client,
                &entry.url,
                &entry.sha1,
                &self.paths.version_json(&entry.id),
                self.events,
            )
            .await?,
        )?;
        let index_ref = &version.asset_index;
        let index: AssetIndex = serde_json::from_slice(
            &read_or_download(
                self.client,
                &index_ref.download.url,
                &index_ref.download.sha1,
                &self.paths.asset_index(&index_ref.id),
                self.events,
            )
            .await?,
        )?;

        let mut downloads = self.version_downloads(&version)?;
        downloads.extend(assets::downloads(&index, self.paths, self.resources_url)?);
        downloads.sort_unstable_by(|left, right| left.path.cmp(&right.path));
        downloads.dedup_by(|left, right| left.path == right.path);
        tracing::debug!(
            files = downloads.len(),
            libraries = version.libraries.len(),
            assets = index.objects.len(),
            "installing Minecraft {}",
            version.id,
        );
        download_all(self.client, &downloads, self.events).await?;

        self.extract_natives(&version).await?;
        if index.is_virtual {
            let paths = self.paths.clone();
            let directory = paths.legacy_assets(&index_ref.id);
            tokio::task::spawn_blocking(move || {
                assets::lay_out_by_name(&index, &paths, &directory)
            })
            .await??;
        }

        Ok(version)
    }

    fn version_downloads<'v>(&self, version: &'v Version) -> Result<Vec<Download<'v>>> {
        let client = &version.downloads.client;
        let mut downloads = vec![Download {
            url: (&client.url).into(),
            path: self.paths.version_jar(&version.id),
            sha1: Some(&client.sha1),
            size: Some(client.size),
        }];
        downloads.extend(libraries::resolve_downloads(
            &version.libraries,
            &self.environment,
            self.paths,
        )?);
        Ok(downloads)
    }

    async fn extract_natives(&self, version: &Version) -> Result<()> {
        let jars: Vec<NativeJar> = libraries::applicable(version, &self.environment)
            .filter_map(|library| {
                let artifact = libraries::native_artifact(library, &self.environment)?;
                let excluded_prefixes = library
                    .extract
                    .as_ref()
                    .map(|extract| extract.exclude.clone())
                    .unwrap_or_default();
                Some(
                    self.paths
                        .safe_library(&artifact.path)
                        .map(|jar| NativeJar {
                            jar,
                            excluded_prefixes,
                        }),
                )
            })
            .collect::<Result<_>>()?;
        let destination = self.paths.natives(&version.id);

        tokio::task::spawn_blocking(move || {
            jars.iter().try_for_each(|native| {
                natives::extract(&native.jar, &destination, &native.excluded_prefixes)
            })
        })
        .await?
    }
}

pub async fn install_libraries(
    client: &reqwest::Client,
    paths: &Paths,
    events: &EventSender,
    environment: &Environment,
    libraries: &[Library],
) -> Result<()> {
    let mut downloads = libraries::resolve_downloads(libraries, environment, paths)?;
    downloads.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    downloads.dedup_by(|left, right| left.path == right.path);
    download_all(client, &downloads, events).await
}

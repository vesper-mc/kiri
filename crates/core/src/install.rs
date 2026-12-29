pub mod assets;
pub mod natives;
pub mod runtime;
pub mod versions;

use std::{
    io,
    mem::DropGuard,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use kiri_meta::{
    assets::AssetIndex, libraries, manifest::VersionEntry, rules::Environment, side::Side,
    version::Version,
};
use kiri_net::{
    download::{Download, bytes_match_sha1, download_all, read_or_download, verify_all},
    event::EventSender,
};

use crate::{
    error::{Error, Result},
    paths::Paths,
};

const RESOURCES_URL: &str = "https://resources.download.minecraft.net";

pub struct Installer<'a> {
    client: &'a reqwest::Client,
    paths: &'a Paths,
    events: &'a EventSender,
    environment: Environment<'static>,
    resources_url: &'a str,
    side: Side,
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
            side: Side::Client,
        }
    }

    pub fn with_side(self, side: Side) -> Self {
        Self { side, ..self }
    }

    pub fn with_resources_url(self, resources_url: &'a str) -> Self {
        Self {
            resources_url,
            ..self
        }
    }

    pub async fn install(&self, entry: &VersionEntry) -> Result<Version> {
        kiri_fs::safe_segment(&entry.id)?;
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
        if self.side.is_server() {
            let jar = self.server_download(&version)?;
            download_all(self.client, &[jar], self.events).await?;
            return Ok(version);
        }

        let index_ref = &version.asset_index;
        kiri_fs::safe_segment(&index_ref.id)?;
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

        let downloads = self.collect_downloads(&version, &index)?;
        tracing::debug!(
            files = downloads.len(),
            libraries = version.libraries.len(),
            assets = index.objects.len(),
            "installing Minecraft {}",
            version.id,
        );
        download_all(self.client, &downloads, self.events).await?;

        self.finish_install(&version, &index).await?;
        Ok(version)
    }

    pub async fn verify_installed(&self, version_id: &str) -> Result<Version> {
        kiri_fs::safe_segment(version_id)?;
        let version_path = self.paths.version_json(version_id);
        let version_bytes = match tokio::fs::read(&version_path).await {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Err(Error::NotInstalled {
                    what: "version",
                    name: version_id.to_owned(),
                });
            }
            Err(source) => return Err(Error::io(version_path, source)),
        };
        let version: Version = serde_json::from_slice(&version_bytes)?;
        if self.side.is_server() {
            let jar = self.server_download(&version)?;
            verify_all(&[jar], self.events).await?;
            return Ok(version);
        }

        let index_ref = &version.asset_index;
        kiri_fs::safe_segment(&index_ref.id)?;
        let index_path = self.paths.asset_index(&index_ref.id);
        let index_bytes = match tokio::fs::read(&index_path).await {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Err(kiri_net::Error::MissingFile { path: index_path }.into());
            }
            Err(source) => return Err(Error::io(index_path, source)),
        };
        if !bytes_match_sha1(&index_bytes, &index_ref.download.sha1) {
            return Err(kiri_net::Error::HashMismatch { path: index_path }.into());
        }

        let index: AssetIndex = serde_json::from_slice(&index_bytes)?;
        let downloads = self.collect_downloads(&version, &index)?;
        tracing::debug!(
            files = downloads.len(),
            libraries = version.libraries.len(),
            assets = index.objects.len(),
            "verifying local Minecraft {}",
            version.id,
        );
        verify_all(&downloads, self.events).await?;

        self.finish_install(&version, &index).await?;
        Ok(version)
    }

    fn server_download<'v>(&self, version: &'v Version) -> Result<Download<'v>> {
        let server = version
            .downloads
            .server
            .as_ref()
            .ok_or_else(|| Error::ServerUnavailable {
                version: version.id.clone(),
            })?;
        Ok(Download {
            url: (&server.url).into(),
            path: self.paths.server_jar(&version.id),
            sha1: Some(&server.sha1),
            size: Some(server.size),
        })
    }

    fn collect_downloads<'v>(
        &self,
        version: &'v Version,
        index: &'v AssetIndex,
    ) -> Result<Vec<Download<'v>>> {
        let mut downloads = self.version_downloads(version)?;
        downloads.extend(assets::downloads(index, self.paths, self.resources_url)?);
        downloads.sort_unstable_by(|left, right| left.path.cmp(&right.path));
        downloads.dedup_by(|left, right| left.path == right.path);
        Ok(downloads)
    }

    async fn finish_install(&self, version: &Version, index: &AssetIndex) -> Result<()> {
        self.extract_natives(version).await?;
        if index.is_virtual {
            let paths = self.paths.clone();
            let directory = paths.legacy_assets(&version.asset_index.id);
            let index = index.clone();
            let cancelled = Arc::new(AtomicBool::new(false));
            let guard = DropGuard::new(Arc::clone(&cancelled), |flag| {
                flag.store(true, Ordering::Relaxed);
            });
            tokio::task::spawn_blocking(move || {
                assets::lay_out_by_name_until(&index, &paths, &directory, &cancelled)
            })
            .await??;
            DropGuard::dismiss(guard);
        }

        Ok(())
    }

    fn version_downloads<'v>(&self, version: &'v Version) -> Result<Vec<Download<'v>>> {
        let client = &version.downloads.client;
        let mut downloads = vec![Download {
            url: (&client.url).into(),
            path: self.paths.version_jar(&version.id),
            sha1: Some(&client.sha1),
            size: Some(client.size),
        }];
        downloads.extend(
            libraries::resolve_downloads(
                &version.libraries,
                &self.environment,
                &self.paths.libraries(),
            )?
            .into_iter()
            .map(|download| Download {
                url: download.url,
                path: download.path,
                sha1: download.sha1,
                size: download.size,
            }),
        );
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
        let cancelled = Arc::new(AtomicBool::new(false));
        let guard = DropGuard::new(Arc::clone(&cancelled), |flag| {
            flag.store(true, Ordering::Relaxed);
        });
        tokio::task::spawn_blocking(move || {
            jars.iter().try_for_each(|native| {
                natives::extract_until(
                    &native.jar,
                    &destination,
                    &native.excluded_prefixes,
                    &cancelled,
                )
            })
        })
        .await??;
        DropGuard::dismiss(guard);
        Ok(())
    }
}

use std::{
    borrow::Cow,
    fs,
    mem::DropGuard,
    path::{Path, PathBuf},
};

use kiri_core::{
    Error as CoreError,
    instance::Instance,
    manifest::LoaderSpec,
    registry::instance::{InstanceRegistry, validate_name},
};
use kiri_meta::{modrinth::select_version, side::Side};
use kiri_mods::{
    Error as ModError,
    client::ModrinthClient,
    modpack::{self, ImportOutcome},
    store::Store,
};
use kiri_net::download::{Download, download_file};
use kiri_registry::PersistedRegistry;

use crate::{App, error::Result, instance::NewInstance};

#[derive(Clone, Debug)]
pub struct ImportedModpack {
    pub instance: Instance,
    pub outcome: ImportOutcome,
}

/// Deletes the archive when dropped.
pub struct DownloadedModpack {
    archive: DropGuard<PathBuf, fn(PathBuf)>,
}

impl DownloadedModpack {
    pub fn path(&self) -> &Path {
        &self.archive
    }
}

impl App<'_> {
    /// `name` replaces the name that the modpack gives itself.
    pub async fn import_modpack(
        &self,
        registry: &mut InstanceRegistry,
        archive: &Path,
        name: Option<String>,
    ) -> Result<ImportedModpack> {
        let inspected = archive.to_path_buf();
        let info = tokio::task::spawn_blocking(move || modpack::inspect(&inspected)).await??;
        let name = name.unwrap_or_else(|| info.index.name.trim().to_owned());
        validate_name(&name)?;
        if registry.entries().get(&name).is_some() {
            return Err(CoreError::AlreadyExists {
                what: "instance",
                name,
            }
            .into());
        }

        let new = NewInstance {
            name,
            version: info.mc_version,
            loader: info
                .loader
                .as_ref()
                .map(|loader| LoaderSpec::from_loader(loader, true)),
            side: Side::Client,
        };
        let instance = self.create_instance(registry, &new).await?;
        let game_dir = self.paths.instance_game_dir(&instance.id);
        let store = Store::new(self.paths.store());
        let imported = self
            .download(async |events| {
                Ok(modpack::import(self.client, archive, &game_dir, &store, events).await?)
            })
            .await;
        match imported {
            Ok(outcome) => Ok(ImportedModpack { instance, outcome }),
            Err(error) => {
                let _ = registry.remove(&instance.name);
                Err(error)
            }
        }
    }

    pub async fn download_modpack(&self, slug_or_id: &str) -> Result<DownloadedModpack> {
        let client = ModrinthClient::new(self.client);
        let project = client.project(slug_or_id).await?;
        if project.project_type != "modpack" {
            return Err(ModError::NotAModpack {
                slug: project.slug,
                kind: project.project_type,
            }
            .into());
        }

        let versions = client.all_project_versions(&project.id).await?;
        let version =
            select_version(&versions, None).ok_or_else(|| ModError::NoModpackVersion {
                slug: project.slug.clone(),
            })?;
        let file = version
            .primary_file()
            .ok_or_else(|| ModError::NoVersionFile {
                slug: project.slug.clone(),
                version: version.version_number.clone(),
            })?;
        let archive = kiri_fs::temp_path(&self.paths.cache().join("modpack.mrpack"), "mrpack");
        let remove_file: fn(PathBuf) = |path| {
            let _ = fs::remove_file(path);
        };
        let downloaded = DownloadedModpack {
            archive: DropGuard::new(archive, remove_file),
        };
        let download = Download {
            url: Cow::Borrowed(&file.url),
            path: downloaded.path().to_path_buf(),
            sha1: Some(&file.hashes.sha1),
            size: Some(file.size),
        };
        self.download(async |events| {
            download_file(self.client, &download, events).await?;
            Ok(())
        })
        .await?;
        Ok(downloaded)
    }
}

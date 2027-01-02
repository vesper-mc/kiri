mod planner;

use std::{fs, path::PathBuf};

use kiri_meta::loader::LoaderKind;

use crate::{
    error::{Error, Result},
    manager::{
        ManagedMod, ModManager, PlannedInstall, UnmanagedMod, disabled_filename, remove_if_present,
    },
    manifest::{InstalledMod, ModManifest},
};

use planner::SyncPlanner;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesiredContent {
    pub key: String,
    pub source: DesiredSource,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesiredSource {
    Modrinth { version: Option<String> },
    LocalFile(PathBuf),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncOptions {
    pub upgrade: bool,
    pub keep_extra: bool,
    pub offline: bool,
    pub platform_changed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedSyncInstall {
    pub entry: InstalledMod,
    pub enabled: bool,
    pub local_source: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedSyncUpdate {
    pub current: InstalledMod,
    pub target: InstalledMod,
    pub enabled: bool,
    pub local_source: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedSyncToggle {
    pub slug: String,
    pub filename: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedSyncMetadata {
    pub slug: String,
    pub dependency: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContentSyncPlan {
    pub installs: Vec<PlannedSyncInstall>,
    pub updates: Vec<PlannedSyncUpdate>,
    pub repairs: Vec<PlannedSyncInstall>,
    pub new_dependencies: Vec<InstalledMod>,
    pub toggles: Vec<PlannedSyncToggle>,
    pub metadata_updates: Vec<PlannedSyncMetadata>,
    pub removals: Vec<ManagedMod>,
    pub orphaned_dependencies: Vec<ManagedMod>,
    pub unchanged: Vec<InstalledMod>,
    pub unmanaged: Vec<UnmanagedMod>,
}

impl ContentSyncPlan {
    pub fn has_changes(&self) -> bool {
        !self.installs.is_empty()
            || !self.updates.is_empty()
            || !self.repairs.is_empty()
            || !self.new_dependencies.is_empty()
            || !self.toggles.is_empty()
            || !self.metadata_updates.is_empty()
            || !self.removals.is_empty()
            || !self.orphaned_dependencies.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        !self.has_changes() && self.unchanged.is_empty() && self.unmanaged.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContentSyncOutcome {
    pub installed: usize,
    pub updated: usize,
    pub repaired: usize,
    pub new_dependencies: usize,
    pub toggled: usize,
    pub removed: usize,
    pub orphaned_removed: usize,
    pub unchanged: usize,
    pub unmanaged: usize,
}

impl ModManager<'_> {
    pub async fn plan_sync(
        &self,
        desired: &[DesiredContent],
        game_version: &str,
        loader: Option<LoaderKind>,
        options: SyncOptions,
    ) -> Result<ContentSyncPlan> {
        let manifest = ModManifest::load(&self.files.manifest)?;
        SyncPlanner::new(self, &manifest, game_version, loader, options)
            .plan(desired)
            .await
    }

    pub async fn apply_sync(&self, plan: &ContentSyncPlan) -> Result<ContentSyncOutcome> {
        let mut remote_downloads: Vec<PlannedInstall> = Vec::new();
        let mut store_only_links: Vec<PlannedInstall> = Vec::new();
        let mut local_copies: Vec<(PathBuf, PlannedInstall)> = Vec::new();

        for item in &plan.installs {
            let planned = PlannedInstall {
                entry: item.entry.clone(),
                preserve_disabled: !item.enabled,
            };
            match &item.local_source {
                Some(path) => local_copies.push((path.clone(), planned)),
                None => remote_downloads.push(planned),
            }
        }

        for item in &plan.updates {
            let planned = PlannedInstall {
                entry: item.target.clone(),
                preserve_disabled: !item.enabled,
            };
            match &item.local_source {
                Some(path) => local_copies.push((path.clone(), planned)),
                None => remote_downloads.push(planned),
            }
        }

        for item in &plan.repairs {
            let planned = PlannedInstall {
                entry: item.entry.clone(),
                preserve_disabled: !item.enabled,
            };
            match &item.local_source {
                Some(path) => local_copies.push((path.clone(), planned)),
                None if self.is_in_store(&item.entry)? => store_only_links.push(planned),
                None => remote_downloads.push(planned),
            }
        }

        for dependency in &plan.new_dependencies {
            remote_downloads.push(PlannedInstall {
                entry: dependency.clone(),
                preserve_disabled: false,
            });
        }

        if !remote_downloads.is_empty() {
            self.download_planned(&remote_downloads).await?;
        }

        if !store_only_links.is_empty() || !local_copies.is_empty() {
            let _held = self.files.store.hold()?;
            for item in &store_only_links {
                self.link(&item.entry)?;
            }

            for (source_path, item) in &local_copies {
                self.files.store.insert(source_path, &item.entry.sha1)?;
                self.link(&item.entry)?;
            }
        }

        let mut manifest = ModManifest::load(&self.files.manifest)?;
        let mut to_commit = Vec::with_capacity(
            remote_downloads.len() + store_only_links.len() + local_copies.len(),
        );
        to_commit.extend(remote_downloads);
        to_commit.extend(store_only_links);
        to_commit.extend(local_copies.into_iter().map(|(_, item)| item));
        if !to_commit.is_empty() {
            let _ = self.commit_planned(&mut manifest, to_commit)?;
        }

        for toggle in &plan.toggles {
            let filename = kiri_fs::safe_segment(&toggle.filename)?;
            let enabled_path = self.files.directory.join(filename);
            let disabled_path = self.files.directory.join(disabled_filename(filename));
            if toggle.enabled {
                if disabled_path.is_file() {
                    fs::rename(&disabled_path, &enabled_path)
                        .map_err(|source| Error::io(&disabled_path, source))?;
                }
            } else if enabled_path.is_file() {
                fs::rename(&enabled_path, &disabled_path)
                    .map_err(|source| Error::io(&enabled_path, source))?;
            }
        }

        let mut manifest_dirty = false;
        for meta in &plan.metadata_updates {
            if let Some(existing) = manifest.get(&meta.slug).cloned()
                && existing.dependency != meta.dependency
            {
                let updated = InstalledMod {
                    dependency: meta.dependency,
                    ..existing
                };
                manifest.upsert(updated);
                manifest_dirty = true;
            }
        }

        for removed in plan.removals.iter().chain(&plan.orphaned_dependencies) {
            manifest.remove(&removed.entry.slug);
            manifest_dirty = true;
            let filename = kiri_fs::safe_segment(&removed.entry.filename)?;
            if manifest.get_by_filename(filename).is_none() {
                remove_if_present(&self.files.directory.join(filename))?;
                remove_if_present(&self.files.directory.join(disabled_filename(filename)))?;
            }
        }

        if manifest_dirty {
            manifest.save(&self.files.manifest)?;
        }

        Ok(ContentSyncOutcome {
            installed: plan.installs.len(),
            updated: plan.updates.len(),
            repaired: plan.repairs.len(),
            new_dependencies: plan.new_dependencies.len(),
            toggled: plan.toggles.len(),
            removed: plan.removals.len(),
            orphaned_removed: plan.orphaned_dependencies.len(),
            unchanged: plan.unchanged.len(),
            unmanaged: plan.unmanaged.len(),
        })
    }
}

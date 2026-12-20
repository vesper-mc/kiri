use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs, io,
};

use futures_util::stream::{self, StreamExt};
use kiri_meta::{
    loader::LoaderKind,
    modrinth::{Dependency, DependencyType, select_version},
};

use crate::{
    error::{Error, Result},
    manager::{
        ManagedMod, ModManager, PlannedInstall, UnmanagedMod, disabled_filename, installed_entry,
        remove_if_present, require_file,
    },
    manifest::{InstalledMod, ModManifest},
};

const QUERY_CONCURRENCY: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IncompatibleAction {
    #[default]
    Disable,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModUpgrade {
    pub current: InstalledMod,
    pub target: InstalledMod,
    pub url: String,
    pub preserve_disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDependency {
    pub entry: InstalledMod,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncompatibleMod {
    pub entry: InstalledMod,
    pub enabled: bool,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationPlan {
    pub upgrades: Vec<ModUpgrade>,
    pub unchanged: Vec<InstalledMod>,
    pub new_dependencies: Vec<NewDependency>,
    pub incompatible: Vec<IncompatibleMod>,
    pub orphaned_dependencies: Vec<ManagedMod>,
    pub unmanaged: Vec<UnmanagedMod>,
}

impl MigrationPlan {
    pub fn is_empty(&self) -> bool {
        self.upgrades.is_empty()
            && self.unchanged.is_empty()
            && self.new_dependencies.is_empty()
            && self.incompatible.is_empty()
            && self.orphaned_dependencies.is_empty()
            && self.unmanaged.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationOutcome {
    pub upgraded: usize,
    pub unchanged: usize,
    pub new_dependencies: usize,
    pub disabled: usize,
    pub removed: usize,
    pub orphaned_removed: usize,
    pub unmanaged: usize,
}

impl ModManager<'_> {
    pub async fn plan_migration(
        &self,
        game_version: &str,
        loader: Option<LoaderKind>,
    ) -> Result<MigrationPlan> {
        let listed = self.list()?;
        let mut plan = MigrationPlan {
            unmanaged: listed.unmanaged,
            ..MigrationPlan::default()
        };

        let Some(loader_kind) = loader else {
            for item in listed.managed {
                if item.entry.dependency {
                    plan.orphaned_dependencies.push(item);
                } else {
                    plan.incompatible.push(IncompatibleMod {
                        entry: item.entry,
                        enabled: item.enabled,
                        reason: "target instance is vanilla".to_owned(),
                    });
                }
            }

            return Ok(plan);
        };

        let mut top_level = Vec::new();
        let mut dependencies = Vec::new();
        for item in &listed.managed {
            if item.entry.dependency {
                dependencies.push(item);
            } else {
                top_level.push(item);
            }
        }

        let api = &self.api;
        let query_results = stream::iter(top_level)
            .map(|item| async move {
                let result = api
                    .project_versions(&item.entry.project_id, game_version, loader_kind)
                    .await;
                (item, result)
            })
            .buffered(QUERY_CONCURRENCY)
            .collect::<Vec<_>>()
            .await;

        let mut needed_project_ids = HashSet::new();
        let mut queue = VecDeque::new();
        for (item, result) in query_results {
            let versions = match result {
                Ok(versions) => versions,
                Err(Error::NotFound { .. }) => {
                    plan.incompatible.push(IncompatibleMod {
                        entry: item.entry.clone(),
                        enabled: item.enabled,
                        reason: "project not found on Modrinth".to_owned(),
                    });
                    continue;
                }
                Err(error) => return Err(error),
            };
            let Some(latest) = select_version(&versions, None) else {
                plan.incompatible.push(IncompatibleMod {
                    entry: item.entry.clone(),
                    enabled: item.enabled,
                    reason: format!("no version for Minecraft {game_version} ({loader_kind})"),
                });
                continue;
            };

            needed_project_ids.insert(item.entry.project_id.clone());
            queue.extend(
                latest
                    .dependencies
                    .iter()
                    .filter(|dependency| dependency.dependency_type == DependencyType::Required)
                    .cloned(),
            );
            if latest.id == item.entry.version_id {
                plan.unchanged.push(item.entry.clone());
            } else {
                let file = require_file(&item.entry.slug, latest)?;
                kiri_fs::safe_segment(&file.filename)?;
                let target = InstalledMod {
                    project_id: item.entry.project_id.clone(),
                    slug: item.entry.slug.clone(),
                    title: item.entry.title.clone(),
                    version_id: latest.id.clone(),
                    version_number: latest.version_number.clone(),
                    filename: file.filename.clone(),
                    sha1: file.hashes.sha1.clone(),
                    size: file.size,
                    url: Some(file.url.clone()),
                    sha512: file.hashes.sha512.clone(),
                    dependency: false,
                };
                plan.upgrades.push(ModUpgrade {
                    current: item.entry.clone(),
                    target,
                    url: file.url.clone(),
                    preserve_disabled: !item.enabled,
                });
            }
        }

        let existing_by_id: HashMap<&str, &ManagedMod> = listed
            .managed
            .iter()
            .map(|item| (item.entry.project_id.as_str(), item))
            .collect();
        self.resolve_migration_dependencies(
            &existing_by_id,
            &mut needed_project_ids,
            &mut queue,
            &mut plan,
            game_version,
            loader_kind,
        )
        .await?;

        for item in dependencies {
            if !needed_project_ids.contains(&item.entry.project_id) {
                plan.orphaned_dependencies.push(item.clone());
            }
        }

        Ok(plan)
    }

    async fn resolve_migration_dependencies(
        &self,
        existing_by_id: &HashMap<&str, &ManagedMod>,
        needed_project_ids: &mut HashSet<String>,
        queue: &mut VecDeque<Dependency>,
        plan: &mut MigrationPlan,
        game_version: &str,
        loader: LoaderKind,
    ) -> Result<()> {
        while let Some(dependency) = queue.pop_front() {
            let (project, version) = match (dependency.version_id, dependency.project_id) {
                (Some(version_id), maybe_project_id) => {
                    if let Some(project_id) = &maybe_project_id
                        && needed_project_ids.contains(project_id)
                    {
                        continue;
                    }

                    let version = self.api.version(&version_id).await?;
                    if needed_project_ids.contains(&version.project_id) {
                        continue;
                    }

                    let project = self.api.project(&version.project_id).await?;
                    (project, version)
                }
                (None, Some(project_id)) => {
                    if needed_project_ids.contains(&project_id) {
                        continue;
                    }

                    let project = self.api.project(&project_id).await?;
                    let versions = self
                        .api
                        .project_versions(&project.id, game_version, loader)
                        .await?;
                    let version = select_version(&versions, None).cloned().ok_or_else(|| {
                        Error::NoCompatibleVersion {
                            slug: project.slug.clone(),
                            game_version: game_version.to_owned(),
                            loader,
                        }
                    })?;
                    (project, version)
                }
                (None, None) => continue,
            };

            needed_project_ids.insert(project.id.clone());
            plan.incompatible
                .retain(|item| item.entry.project_id != project.id);
            queue.extend(
                version
                    .dependencies
                    .iter()
                    .filter(|next| next.dependency_type == DependencyType::Required)
                    .cloned(),
            );
            let file = require_file(&project.slug, &version)?;
            kiri_fs::safe_segment(&file.filename)?;
            if let Some(existing) = existing_by_id.get(project.id.as_str()) {
                if existing.entry.version_id == version.id {
                    plan.unchanged.push(existing.entry.clone());
                } else {
                    let target = InstalledMod {
                        project_id: existing.entry.project_id.clone(),
                        slug: existing.entry.slug.clone(),
                        title: existing.entry.title.clone(),
                        version_id: version.id.clone(),
                        version_number: version.version_number.clone(),
                        filename: file.filename.clone(),
                        sha1: file.hashes.sha1.clone(),
                        size: file.size,
                        url: Some(file.url.clone()),
                        sha512: file.hashes.sha512.clone(),
                        dependency: existing.entry.dependency,
                    };
                    plan.upgrades.push(ModUpgrade {
                        current: existing.entry.clone(),
                        target,
                        url: file.url.clone(),
                        preserve_disabled: !existing.enabled,
                    });
                }
            } else {
                let entry = installed_entry(&project, &version, file, true)?;
                plan.new_dependencies.push(NewDependency {
                    entry,
                    url: file.url.clone(),
                });
            }
        }

        Ok(())
    }

    pub async fn apply_migration(
        &self,
        plan: &MigrationPlan,
        incompatible_action: IncompatibleAction,
    ) -> Result<MigrationOutcome> {
        let mut planned = Vec::with_capacity(plan.upgrades.len() + plan.new_dependencies.len());
        for upgrade in &plan.upgrades {
            planned.push(PlannedInstall {
                entry: upgrade.target.clone(),
                url: upgrade.url.clone(),
                preserve_disabled: upgrade.preserve_disabled,
            });
        }

        for dependency in &plan.new_dependencies {
            planned.push(PlannedInstall {
                entry: dependency.entry.clone(),
                url: dependency.url.clone(),
                preserve_disabled: false,
            });
        }

        if !planned.is_empty() {
            self.download_planned(&planned).await?;
        }

        let mut manifest = ModManifest::load(&self.manifest_path)?;
        if !planned.is_empty() {
            let _ = self.commit_planned(&mut manifest, planned)?;
        }

        let mut outcome = MigrationOutcome {
            upgraded: plan.upgrades.len(),
            unchanged: plan.unchanged.len(),
            new_dependencies: plan.new_dependencies.len(),
            unmanaged: plan.unmanaged.len(),
            ..MigrationOutcome::default()
        };

        match incompatible_action {
            IncompatibleAction::Disable => {
                for item in &plan.incompatible {
                    let filename = kiri_fs::safe_segment(&item.entry.filename)?;
                    let enabled_path = self.mods_dir.join(filename);
                    let disabled_path = self.mods_dir.join(disabled_filename(filename));
                    if enabled_path.is_file() && disabled_path.is_file() {
                        return Err(Error::io(
                            disabled_path,
                            io::Error::new(
                                io::ErrorKind::AlreadyExists,
                                "both enabled and disabled mod files exist",
                            ),
                        ));
                    }

                    if enabled_path.is_file() {
                        fs::rename(&enabled_path, &disabled_path)
                            .map_err(|source| Error::io(&enabled_path, source))?;
                        outcome.disabled += 1;
                    }
                }
            }
            IncompatibleAction::Remove => {
                for item in &plan.incompatible {
                    let filename = kiri_fs::safe_segment(&item.entry.filename)?;
                    remove_if_present(&self.mods_dir.join(filename))?;
                    remove_if_present(&self.mods_dir.join(disabled_filename(filename)))?;
                    manifest.remove(&item.entry.project_id);
                    outcome.removed += 1;
                }
            }
        }

        for orphan in &plan.orphaned_dependencies {
            let filename = kiri_fs::safe_segment(&orphan.entry.filename)?;
            remove_if_present(&self.mods_dir.join(filename))?;
            remove_if_present(&self.mods_dir.join(disabled_filename(filename)))?;
            manifest.remove(&orphan.entry.project_id);
            outcome.orphaned_removed += 1;
        }

        let removed_entries = incompatible_action == IncompatibleAction::Remove
            && !plan.incompatible.is_empty()
            || !plan.orphaned_dependencies.is_empty();
        if removed_entries {
            manifest.save(&self.manifest_path)?;
        }

        Ok(outcome)
    }
}

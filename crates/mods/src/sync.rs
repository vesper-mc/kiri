use std::{
    collections::{HashSet, VecDeque},
    fs, io,
    path::{Path, PathBuf},
};

use kiri_meta::{
    loader::LoaderKind,
    modrinth::{Dependency, DependencyType, select_version},
};

use crate::{
    content::ContentKind,
    error::{Error, Result},
    manager::{
        ManagedMod, ModManager, PlannedInstall, UnmanagedMod, disabled_filename, installed_entry,
        remove_if_present, require_file,
    },
    manifest::{InstalledMod, ModManifest},
    store::hash_file,
};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiskState {
    Enabled,
    Disabled,
    Missing,
}

struct PendingDependency {
    parent_project_id: String,
    dependency: Dependency,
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
        let listed = self.list()?;
        let mut plan = ContentSyncPlan {
            unmanaged: listed.unmanaged,
            ..ContentSyncPlan::default()
        };

        let mut claimed_slugs: HashSet<String> = HashSet::new();
        let mut claimed_project_ids: HashSet<String> = HashSet::new();
        let mut claimed_filenames: HashSet<String> = HashSet::new();
        let mut needed_project_ids: HashSet<String> = HashSet::new();
        let mut pending_deps: VecDeque<PendingDependency> = VecDeque::new();
        let mut kept_modrinth: Vec<InstalledMod> = Vec::new();
        let wants_deps = matches!(self.files.kind, ContentKind::Mod | ContentKind::Plugin);

        for wanted in desired {
            match &wanted.source {
                DesiredSource::LocalFile(path) => {
                    self.plan_local_entry(
                        &manifest,
                        wanted,
                        path,
                        &mut claimed_slugs,
                        &mut claimed_filenames,
                        &mut plan,
                    )?;
                }
                DesiredSource::Modrinth { version: pinned } => {
                    self.plan_modrinth_entry(
                        &manifest,
                        wanted,
                        pinned.as_deref(),
                        game_version,
                        loader,
                        options,
                        &mut claimed_slugs,
                        &mut claimed_project_ids,
                        &mut claimed_filenames,
                        &mut needed_project_ids,
                        &mut pending_deps,
                        &mut kept_modrinth,
                        &mut plan,
                    )
                    .await?;
                }
            }
        }

        let mut has_unknown_legacy_deps = false;
        if wants_deps {
            let has_installed_deps = listed.managed.iter().any(|item| item.entry.dependency);
            let mut dep_walk_queue: VecDeque<InstalledMod> = kept_modrinth.into_iter().collect();
            let mut walked_projects: HashSet<String> = HashSet::new();

            while let Some(current) = dep_walk_queue.pop_front() {
                let Some(source) = &current.modrinth else {
                    continue;
                };
                if !walked_projects.insert(source.project_id.clone()) {
                    continue;
                }

                let dep_ids: Option<Vec<String>> = match &source.dependencies {
                    Some(ids) => Some(ids.clone()),
                    None if has_installed_deps && !options.offline => {
                        match self.api.version(&source.version_id).await {
                            Ok(version) => {
                                let mut ids = Vec::new();
                                for dep in self.required_dependencies(&version) {
                                    if let Some(project_id) = &dep.project_id {
                                        ids.push(project_id.clone());
                                    } else if let Some(version_id) = &dep.version_id {
                                        let dep_version = self.api.version(version_id).await?;
                                        ids.push(dep_version.project_id);
                                    }
                                }
                                Some(ids)
                            }
                            Err(_) => {
                                has_unknown_legacy_deps = true;
                                None
                            }
                        }
                    }
                    None if has_installed_deps => {
                        has_unknown_legacy_deps = true;
                        None
                    }
                    None => Some(Vec::new()),
                };

                let Some(dep_ids) = dep_ids else {
                    continue;
                };
                for dep_id in dep_ids {
                    if claimed_project_ids.contains(&dep_id) || needed_project_ids.contains(&dep_id)
                    {
                        continue;
                    }

                    if let Some(existing) = manifest.get_by_project_id(&dep_id) {
                        needed_project_ids.insert(dep_id.clone());
                        claimed_filenames.insert(existing.filename.to_ascii_lowercase());
                        if !existing.dependency {
                            plan.metadata_updates.push(PlannedSyncMetadata {
                                slug: existing.slug.clone(),
                                dependency: true,
                            });
                        }
                        self.plan_dependency_repair_if_missing(existing, options, &mut plan)?;
                        dep_walk_queue.push_back(existing.clone());
                    } else if options.offline {
                        return Err(Error::OfflineUnavailable { name: dep_id });
                    } else {
                        pending_deps.push_back(PendingDependency {
                            parent_project_id: source.project_id.clone(),
                            dependency: Dependency {
                                version_id: None,
                                project_id: Some(dep_id),
                                dependency_type: DependencyType::Required,
                            },
                        });
                    }
                }
            }

            self.resolve_sync_dependencies(
                &manifest,
                &claimed_project_ids,
                &mut needed_project_ids,
                &mut claimed_filenames,
                &mut pending_deps,
                &mut plan,
                game_version,
                loader,
                options,
            )
            .await?;
        }

        if !options.keep_extra {
            for item in listed.managed {
                if claimed_slugs.contains(&item.entry.slug) {
                    continue;
                }
                if item
                    .entry
                    .project_id()
                    .is_some_and(|project_id| needed_project_ids.contains(project_id))
                {
                    continue;
                }

                if item.entry.dependency {
                    if !has_unknown_legacy_deps {
                        plan.orphaned_dependencies.push(item);
                    }
                } else {
                    plan.removals.push(item);
                }
            }
        }

        Ok(plan)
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

        // Download all remote files and insert all local files into the store before mutating mods.json.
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
            let filename = kiri_fs::safe_segment(&removed.entry.filename)?;
            remove_if_present(&self.files.directory.join(filename))?;
            remove_if_present(&self.files.directory.join(disabled_filename(filename)))?;
            manifest.remove(&removed.entry.slug);
            manifest_dirty = true;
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

    fn plan_local_entry(
        &self,
        manifest: &ModManifest,
        wanted: &DesiredContent,
        path: &Path,
        claimed_slugs: &mut HashSet<String>,
        claimed_filenames: &mut HashSet<String>,
        plan: &mut ContentSyncPlan,
    ) -> Result<()> {
        let kind = self.files.kind;
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| {
                name.strip_suffix(kind.extension())
                    .is_some_and(|stem| !stem.is_empty())
            })
            .ok_or_else(|| Error::WrongFileType {
                path: path.to_path_buf(),
                expected: kind.name(),
                extension: kind.extension(),
            })?;
        let filename = kiri_fs::safe_segment(filename)?.to_owned();
        if !claimed_filenames.insert(filename.to_ascii_lowercase()) {
            return Err(Error::DuplicateEntry {
                kind: kind.name(),
                name: filename,
            });
        }

        let hash = hash_file(path)?;
        let existing = manifest.get(&wanted.key).or_else(|| {
            manifest
                .entries()
                .iter()
                .find(|entry| entry.filename.eq_ignore_ascii_case(&filename))
        });

        // Guard against clobbering an unrelated unmanaged file with different bytes.
        if existing.is_none() {
            for candidate in [
                self.files.directory.join(&filename),
                self.files.directory.join(disabled_filename(&filename)),
            ] {
                if candidate.is_file()
                    && !hash_file(&candidate)?.sha1.eq_ignore_ascii_case(&hash.sha1)
                {
                    return Err(Error::FileExists { path: candidate });
                }
            }
        }

        let target_entry = InstalledMod {
            slug: wanted.key.clone(),
            title: wanted.key.clone(),
            filename: filename.clone(),
            sha1: hash.sha1.clone(),
            size: hash.size,
            dependency: false,
            modrinth: None,
        };

        if let Some(existing) = existing {
            claimed_slugs.insert(existing.slug.clone());
            let same_content = existing.modrinth.is_none()
                && existing.slug.eq_ignore_ascii_case(&wanted.key)
                && existing.filename == filename
                && existing.sha1.eq_ignore_ascii_case(&hash.sha1);
            if same_content {
                match self.disk_state(&existing.filename)? {
                    DiskState::Missing => {
                        plan.repairs.push(PlannedSyncInstall {
                            entry: target_entry,
                            enabled: wanted.enabled,
                            local_source: Some(path.to_path_buf()),
                        });
                    }
                    DiskState::Enabled => {
                        if existing.dependency {
                            plan.metadata_updates.push(PlannedSyncMetadata {
                                slug: existing.slug.clone(),
                                dependency: false,
                            });
                        }
                        if wanted.enabled {
                            plan.unchanged.push(existing.clone());
                        } else {
                            plan.toggles.push(PlannedSyncToggle {
                                slug: existing.slug.clone(),
                                filename: existing.filename.clone(),
                                enabled: false,
                            });
                        }
                    }
                    DiskState::Disabled => {
                        if existing.dependency {
                            plan.metadata_updates.push(PlannedSyncMetadata {
                                slug: existing.slug.clone(),
                                dependency: false,
                            });
                        }
                        if wanted.enabled {
                            plan.toggles.push(PlannedSyncToggle {
                                slug: existing.slug.clone(),
                                filename: existing.filename.clone(),
                                enabled: true,
                            });
                        } else {
                            plan.unchanged.push(existing.clone());
                        }
                    }
                }
            } else {
                plan.updates.push(PlannedSyncUpdate {
                    current: existing.clone(),
                    target: target_entry,
                    enabled: wanted.enabled,
                    local_source: Some(path.to_path_buf()),
                });
            }
        } else {
            plan.installs.push(PlannedSyncInstall {
                entry: target_entry,
                enabled: wanted.enabled,
                local_source: Some(path.to_path_buf()),
            });
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn plan_modrinth_entry(
        &self,
        manifest: &ModManifest,
        wanted: &DesiredContent,
        pinned: Option<&str>,
        game_version: &str,
        loader: Option<LoaderKind>,
        options: SyncOptions,
        claimed_slugs: &mut HashSet<String>,
        claimed_project_ids: &mut HashSet<String>,
        claimed_filenames: &mut HashSet<String>,
        needed_project_ids: &mut HashSet<String>,
        pending_deps: &mut VecDeque<PendingDependency>,
        kept_modrinth: &mut Vec<InstalledMod>,
        plan: &mut ContentSyncPlan,
    ) -> Result<()> {
        let existing_by_key = manifest
            .get(&wanted.key)
            .or_else(|| manifest.get_by_project_id(&wanted.key));

        if let Some(existing) = existing_by_key
            && let Some(source) = &existing.modrinth
            && !options.platform_changed
        {
            let version_matches = match pinned {
                Some(req) => source.version_number == req || source.version_id == req,
                None => !options.upgrade,
            };
            if version_matches {
                let disk = self.disk_state(&existing.filename)?;
                let can_keep_without_api = disk != DiskState::Missing
                    || self.is_in_store(existing)?
                    || source.url.is_some();
                if can_keep_without_api {
                    if !claimed_project_ids.insert(source.project_id.clone()) {
                        return Err(Error::DuplicateEntry {
                            kind: self.files.kind.name(),
                            name: existing.slug.clone(),
                        });
                    }
                    if !claimed_filenames.insert(existing.filename.to_ascii_lowercase()) {
                        return Err(Error::DuplicateEntry {
                            kind: self.files.kind.name(),
                            name: existing.filename.clone(),
                        });
                    }
                    claimed_slugs.insert(existing.slug.clone());
                    needed_project_ids.insert(source.project_id.clone());
                    kept_modrinth.push(existing.clone());
                    self.record_existing_state(existing, disk, wanted.enabled, options, plan)?;
                    return Ok(());
                }
            }
        }

        if options.offline {
            return Err(Error::OfflineUnavailable {
                name: wanted.key.clone(),
            });
        }

        let project = self.api.project(&wanted.key).await?;
        if !self.files.kind.accepts_project_type(&project.project_type) {
            return Err(Error::WrongProjectType {
                slug: project.slug,
                kind: project.project_type,
                expected: self.files.kind.name(),
            });
        }
        if !claimed_project_ids.insert(project.id.clone()) {
            return Err(Error::DuplicateEntry {
                kind: self.files.kind.name(),
                name: project.slug,
            });
        }

        let existing = existing_by_key.or_else(|| manifest.get_by_project_id(&project.id));
        if let Some(existing) = existing {
            claimed_slugs.insert(existing.slug.clone());
        }

        let versions = self
            .api
            .project_versions(
                &project.id,
                game_version,
                self.files.kind.loader_filters(loader),
            )
            .await?;
        let selected =
            select_version(&versions, pinned).ok_or_else(|| Error::NoCompatibleVersion {
                slug: project.slug.clone(),
                game_version: game_version.to_owned(),
                loader,
            })?;
        let file = require_file(&project.slug, selected)?;
        let entry = installed_entry(&project, selected, file, false)?;

        if !claimed_filenames.insert(entry.filename.to_ascii_lowercase()) {
            return Err(Error::DuplicateEntry {
                kind: self.files.kind.name(),
                name: entry.filename,
            });
        }
        needed_project_ids.insert(project.id.clone());

        let same_installed_version = existing.is_some_and(|existing| {
            existing
                .modrinth
                .as_ref()
                .is_some_and(|source| source.version_id == selected.id)
                && existing.filename == entry.filename
                && existing.sha1.eq_ignore_ascii_case(&entry.sha1)
        });
        if same_installed_version && let Some(existing) = existing {
            let disk = self.disk_state(&existing.filename)?;
            let repaired_entry = InstalledMod {
                dependency: false,
                ..entry
            };
            if disk == DiskState::Missing {
                plan.repairs.push(PlannedSyncInstall {
                    entry: repaired_entry,
                    enabled: wanted.enabled,
                    local_source: None,
                });
            } else {
                if existing.dependency {
                    plan.metadata_updates.push(PlannedSyncMetadata {
                        slug: existing.slug.clone(),
                        dependency: false,
                    });
                }
                let currently_enabled = disk == DiskState::Enabled;
                if currently_enabled != wanted.enabled {
                    plan.toggles.push(PlannedSyncToggle {
                        slug: existing.slug.clone(),
                        filename: existing.filename.clone(),
                        enabled: wanted.enabled,
                    });
                } else {
                    plan.unchanged.push(existing.clone());
                }
            }
            for dependency in self.required_dependencies(selected) {
                pending_deps.push_back(PendingDependency {
                    parent_project_id: project.id.clone(),
                    dependency: dependency.clone(),
                });
            }
            return Ok(());
        }

        for dependency in self.required_dependencies(selected) {
            pending_deps.push_back(PendingDependency {
                parent_project_id: project.id.clone(),
                dependency: dependency.clone(),
            });
        }

        match existing {
            Some(existing) => plan.updates.push(PlannedSyncUpdate {
                current: existing.clone(),
                target: entry,
                enabled: wanted.enabled,
                local_source: None,
            }),
            None => plan.installs.push(PlannedSyncInstall {
                entry,
                enabled: wanted.enabled,
                local_source: None,
            }),
        }

        Ok(())
    }

    fn record_existing_state(
        &self,
        existing: &InstalledMod,
        disk: DiskState,
        wanted_enabled: bool,
        options: SyncOptions,
        plan: &mut ContentSyncPlan,
    ) -> Result<()> {
        match disk {
            DiskState::Missing => {
                if !self.is_in_store(existing)? && options.offline {
                    return Err(Error::OfflineUnavailable {
                        name: existing.slug.clone(),
                    });
                }
                plan.repairs.push(PlannedSyncInstall {
                    entry: InstalledMod {
                        dependency: false,
                        ..existing.clone()
                    },
                    enabled: wanted_enabled,
                    local_source: None,
                });
            }
            DiskState::Enabled | DiskState::Disabled => {
                if existing.dependency {
                    plan.metadata_updates.push(PlannedSyncMetadata {
                        slug: existing.slug.clone(),
                        dependency: false,
                    });
                }
                let currently_enabled = disk == DiskState::Enabled;
                if currently_enabled != wanted_enabled {
                    plan.toggles.push(PlannedSyncToggle {
                        slug: existing.slug.clone(),
                        filename: existing.filename.clone(),
                        enabled: wanted_enabled,
                    });
                } else {
                    plan.unchanged.push(existing.clone());
                }
            }
        }
        Ok(())
    }

    fn plan_dependency_repair_if_missing(
        &self,
        existing: &InstalledMod,
        options: SyncOptions,
        plan: &mut ContentSyncPlan,
    ) -> Result<()> {
        let disk = self.disk_state(&existing.filename)?;
        if disk != DiskState::Missing {
            return Ok(());
        }
        if !self.is_in_store(existing)? {
            if options.offline {
                return Err(Error::OfflineUnavailable {
                    name: existing.slug.clone(),
                });
            }
            if existing
                .modrinth
                .as_ref()
                .and_then(|source| source.url.as_ref())
                .is_none()
            {
                return Err(Error::OfflineUnavailable {
                    name: existing.slug.clone(),
                });
            }
        }
        plan.repairs.push(PlannedSyncInstall {
            entry: existing.clone(),
            enabled: true,
            local_source: None,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn resolve_sync_dependencies(
        &self,
        manifest: &ModManifest,
        claimed_project_ids: &HashSet<String>,
        needed_project_ids: &mut HashSet<String>,
        claimed_filenames: &mut HashSet<String>,
        queue: &mut VecDeque<PendingDependency>,
        plan: &mut ContentSyncPlan,
        game_version: &str,
        loader: Option<LoaderKind>,
        options: SyncOptions,
    ) -> Result<()> {
        while let Some(pending) = queue.pop_front() {
            let dependency = pending.dependency;
            let (project, version) = match (dependency.version_id, dependency.project_id) {
                (Some(version_id), maybe_project_id) => {
                    if let Some(project_id) = &maybe_project_id {
                        record_parent_dependency(plan, &pending.parent_project_id, project_id);
                        if claimed_project_ids.contains(project_id)
                            || needed_project_ids.contains(project_id)
                        {
                            continue;
                        }
                    }

                    let version = self.api.version(&version_id).await?;
                    record_parent_dependency(plan, &pending.parent_project_id, &version.project_id);
                    if claimed_project_ids.contains(&version.project_id)
                        || needed_project_ids.contains(&version.project_id)
                    {
                        continue;
                    }

                    let project = self.api.project(&version.project_id).await?;
                    (project, version)
                }
                (None, Some(project_id)) => {
                    record_parent_dependency(plan, &pending.parent_project_id, &project_id);
                    if claimed_project_ids.contains(&project_id)
                        || needed_project_ids.contains(&project_id)
                    {
                        continue;
                    }

                    if let Some(existing) = manifest.get_by_project_id(&project_id)
                        && !options.platform_changed
                        && !options.upgrade
                    {
                        needed_project_ids.insert(project_id.clone());
                        claimed_filenames.insert(existing.filename.to_ascii_lowercase());
                        if !existing.dependency {
                            plan.metadata_updates.push(PlannedSyncMetadata {
                                slug: existing.slug.clone(),
                                dependency: true,
                            });
                        }
                        self.plan_dependency_repair_if_missing(existing, options, plan)?;
                        if let Some(source) = &existing.modrinth
                            && let Some(nested) = &source.dependencies
                        {
                            for nested_id in nested {
                                queue.push_back(PendingDependency {
                                    parent_project_id: project_id.clone(),
                                    dependency: Dependency {
                                        version_id: None,
                                        project_id: Some(nested_id.clone()),
                                        dependency_type: DependencyType::Required,
                                    },
                                });
                            }
                        }
                        continue;
                    }

                    let project = self.api.project(&project_id).await?;
                    let versions = self
                        .api
                        .project_versions(
                            &project.id,
                            game_version,
                            self.files.kind.loader_filters(loader),
                        )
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
            let file = require_file(&project.slug, &version)?;
            let entry = installed_entry(&project, &version, file, true)?;
            for next in self.required_dependencies(&version) {
                queue.push_back(PendingDependency {
                    parent_project_id: project.id.clone(),
                    dependency: next.clone(),
                });
            }

            if let Some(existing) = manifest.get_by_project_id(&project.id) {
                let same_version = existing
                    .modrinth
                    .as_ref()
                    .is_some_and(|source| source.version_id == version.id)
                    && existing.filename == entry.filename;
                if same_version {
                    if !existing.dependency {
                        plan.metadata_updates.push(PlannedSyncMetadata {
                            slug: existing.slug.clone(),
                            dependency: true,
                        });
                    }
                    self.plan_dependency_repair_if_missing(existing, options, plan)?;
                } else {
                    if !claimed_filenames.insert(entry.filename.to_ascii_lowercase()) {
                        return Err(Error::DuplicateEntry {
                            kind: self.files.kind.name(),
                            name: entry.filename,
                        });
                    }
                    let currently_enabled =
                        self.disk_state(&existing.filename)? != DiskState::Disabled;
                    plan.updates.push(PlannedSyncUpdate {
                        current: existing.clone(),
                        target: entry,
                        enabled: currently_enabled,
                        local_source: None,
                    });
                }
            } else {
                if !claimed_filenames.insert(entry.filename.to_ascii_lowercase()) {
                    return Err(Error::DuplicateEntry {
                        kind: self.files.kind.name(),
                        name: entry.filename,
                    });
                }
                plan.new_dependencies.push(entry);
            }
        }

        Ok(())
    }

    fn disk_state(&self, filename: &str) -> Result<DiskState> {
        let safe = kiri_fs::safe_segment(filename)?;
        let enabled_path = self.files.directory.join(safe);
        let disabled_path = self.files.directory.join(disabled_filename(safe));
        let enabled_exists = enabled_path.is_file();
        let disabled_exists = disabled_path.is_file();
        if enabled_exists && disabled_exists {
            return Err(Error::io(
                enabled_path,
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "both enabled and disabled mod files exist",
                ),
            ));
        }

        Ok(match (enabled_exists, disabled_exists) {
            (true, false) => DiskState::Enabled,
            (false, true) => DiskState::Disabled,
            (false, false) => DiskState::Missing,
            (true, true) => unreachable!(),
        })
    }

    fn is_in_store(&self, entry: &InstalledMod) -> Result<bool> {
        let Ok(path) = self.files.store.path(&entry.sha1) else {
            return Ok(false);
        };
        if !path.is_file() {
            return Ok(false);
        }
        Ok(hash_file(&path)?.sha1.eq_ignore_ascii_case(&entry.sha1))
    }
}

fn record_parent_dependency(plan: &mut ContentSyncPlan, parent_project_id: &str, dep_id: &str) {
    let entries = plan
        .installs
        .iter_mut()
        .map(|item| &mut item.entry)
        .chain(plan.updates.iter_mut().map(|item| &mut item.target))
        .chain(plan.new_dependencies.iter_mut());
    for entry in entries {
        if let Some(source) = &mut entry.modrinth
            && source.project_id == parent_project_id
        {
            source.record_dependency(dep_id);
        }
    }
}

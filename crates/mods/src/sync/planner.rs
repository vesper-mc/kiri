use std::{
    collections::{HashSet, VecDeque},
    io,
    path::Path,
};

use kiri_meta::{
    loader::LoaderKind,
    modrinth::{Dependency, DependencyType, Project, ProjectVersion, select_version},
};

use super::{
    ContentSyncPlan, DesiredContent, DesiredSource, PlannedSyncInstall, PlannedSyncMetadata,
    PlannedSyncToggle, PlannedSyncUpdate, SyncOptions,
};
use crate::{
    content::ContentKind,
    error::{Error, Result},
    manager::{ManagedMod, ModManager, disabled_filename, installed_entry, require_file},
    manifest::{InstalledMod, ModManifest, ModrinthSource},
    store::hash_file,
};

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

pub(super) struct SyncPlanner<'a> {
    manager: &'a ModManager<'a>,
    manifest: &'a ModManifest,
    game_version: &'a str,
    loader: Option<LoaderKind>,
    options: SyncOptions,
    claimed_slugs: HashSet<String>,
    claimed_project_ids: HashSet<String>,
    claimed_filenames: HashSet<String>,
    needed_project_ids: HashSet<String>,
    pending_dependencies: VecDeque<PendingDependency>,
    kept_projects: VecDeque<InstalledMod>,
    has_unknown_dependencies: bool,
    plan: ContentSyncPlan,
}

impl<'a> SyncPlanner<'a> {
    pub(super) fn new(
        manager: &'a ModManager<'a>,
        manifest: &'a ModManifest,
        game_version: &'a str,
        loader: Option<LoaderKind>,
        options: SyncOptions,
    ) -> Self {
        Self {
            manager,
            manifest,
            game_version,
            loader,
            options,
            claimed_slugs: HashSet::new(),
            claimed_project_ids: HashSet::new(),
            claimed_filenames: HashSet::new(),
            needed_project_ids: HashSet::new(),
            pending_dependencies: VecDeque::new(),
            kept_projects: VecDeque::new(),
            has_unknown_dependencies: false,
            plan: ContentSyncPlan::default(),
        }
    }

    pub(super) async fn plan(mut self, desired: &[DesiredContent]) -> Result<ContentSyncPlan> {
        let listed = self.manager.list()?;
        self.plan.unmanaged = listed.unmanaged;
        for wanted in desired {
            match &wanted.source {
                DesiredSource::LocalFile(path) => self.plan_local_entry(wanted, path)?,
                DesiredSource::Modrinth { version } => {
                    self.plan_modrinth_entry(wanted, version.as_deref()).await?;
                }
            }
        }

        if matches!(self.kind(), ContentKind::Mod | ContentKind::Plugin) {
            let has_installed_dependencies =
                listed.managed.iter().any(|item| item.entry.dependency);
            self.walk_kept_projects(has_installed_dependencies).await?;
            self.resolve_pending_dependencies().await?;
        }

        if !self.options.keep_extra {
            self.plan_removals(listed.managed);
        }

        Ok(self.plan)
    }

    fn plan_local_entry(&mut self, wanted: &DesiredContent, path: &Path) -> Result<()> {
        let kind = self.kind();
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
        let filename = kiri_fs::safe_segment(filename)?;
        self.claim_filename(filename)?;

        let hash = hash_file(path)?;
        self.require_no_foreign_file(filename, &hash.sha1)?;
        let target = InstalledMod {
            slug: wanted.key.clone(),
            title: wanted.key.clone(),
            filename: filename.to_owned(),
            sha1: hash.sha1,
            size: hash.size,
            dependency: false,
            modrinth: None,
        };
        let manifest = self.manifest;
        let existing = manifest.get(&wanted.key).or_else(|| {
            manifest
                .entries()
                .iter()
                .find(|entry| entry.filename.eq_ignore_ascii_case(filename))
        });
        let Some(existing) = existing else {
            self.plan.installs.push(PlannedSyncInstall {
                entry: target,
                enabled: wanted.enabled,
                local_source: Some(path.to_path_buf()),
            });
            return Ok(());
        };

        self.claimed_slugs.insert(existing.slug.clone());
        let is_same_file = existing.modrinth.is_none()
            && existing.slug.eq_ignore_ascii_case(&wanted.key)
            && existing.filename == target.filename
            && existing.sha1.eq_ignore_ascii_case(&target.sha1);
        if !is_same_file {
            self.plan.updates.push(PlannedSyncUpdate {
                current: existing.clone(),
                target,
                enabled: wanted.enabled,
                local_source: Some(path.to_path_buf()),
            });
            return Ok(());
        }

        match self.disk_state(&existing.filename)? {
            DiskState::Missing => self.plan.repairs.push(PlannedSyncInstall {
                entry: target,
                enabled: wanted.enabled,
                local_source: Some(path.to_path_buf()),
            }),
            disk => self.plan_present_entry(existing, disk, wanted.enabled),
        }

        Ok(())
    }

    async fn plan_modrinth_entry(
        &mut self,
        wanted: &DesiredContent,
        pinned: Option<&str>,
    ) -> Result<()> {
        let existing = self
            .manifest
            .get(&wanted.key)
            .or_else(|| self.manifest.get_by_project_id(&wanted.key));
        if let Some(existing) = existing
            && self.keep_installed_version(existing, wanted.enabled, pinned)?
        {
            return Ok(());
        }

        if self.options.offline {
            return Err(Error::OfflineUnavailable {
                name: wanted.key.clone(),
            });
        }

        let project = self.manager.api.project(&wanted.key).await?;
        if !self.kind().accepts_project_type(&project.project_type) {
            return Err(Error::WrongProjectType {
                slug: project.slug,
                kind: project.project_type,
                expected: self.kind().name(),
            });
        }

        self.claim_project(&project.id, &project.slug)?;
        let existing = existing.or_else(|| self.manifest.get_by_project_id(&project.id));
        if let Some(existing) = existing {
            self.claimed_slugs.insert(existing.slug.clone());
        }

        let selected = self.compatible_version(&project, pinned).await?;
        let file = require_file(&project.slug, &selected)?;
        let entry = installed_entry(&project, &selected, file, false)?;
        self.claim_filename(&entry.filename)?;
        self.needed_project_ids.insert(project.id.clone());
        self.queue_dependencies(&project.id, &selected);

        let Some(existing) = existing else {
            self.require_no_foreign_file(&entry.filename, &entry.sha1)?;
            self.plan.installs.push(PlannedSyncInstall {
                entry,
                enabled: wanted.enabled,
                local_source: None,
            });
            return Ok(());
        };

        let is_same_file = installed_version_id(existing) == Some(selected.id.as_str())
            && existing.filename == entry.filename
            && existing.sha1.eq_ignore_ascii_case(&entry.sha1);
        if !is_same_file {
            self.require_no_foreign_file(&entry.filename, &entry.sha1)?;
            self.plan.updates.push(PlannedSyncUpdate {
                current: existing.clone(),
                target: entry,
                enabled: wanted.enabled,
                local_source: None,
            });
            return Ok(());
        }

        match self.disk_state(&existing.filename)? {
            DiskState::Missing => self.plan.repairs.push(PlannedSyncInstall {
                entry,
                enabled: wanted.enabled,
                local_source: None,
            }),
            disk => self.plan_present_entry(existing, disk, wanted.enabled),
        }

        Ok(())
    }

    fn keep_installed_version(
        &mut self,
        existing: &InstalledMod,
        enabled: bool,
        pinned: Option<&str>,
    ) -> Result<bool> {
        let Some(source) = &existing.modrinth else {
            return Ok(false);
        };
        let is_wanted_version = match pinned {
            Some(version) => source.version_number == version || source.version_id == version,
            None => !self.options.upgrade,
        };
        if self.options.platform_changed || !is_wanted_version {
            return Ok(false);
        }

        let disk = self.disk_state(&existing.filename)?;
        let is_missing = disk == DiskState::Missing;
        let is_stored = is_missing && self.is_in_store(existing)?;
        if is_missing && !is_stored && source.url.is_none() {
            return Ok(false);
        }

        self.claim_project(&source.project_id, &existing.slug)?;
        self.claim_filename(&existing.filename)?;
        self.claimed_slugs.insert(existing.slug.clone());
        self.needed_project_ids.insert(source.project_id.clone());
        self.kept_projects.push_back(existing.clone());
        if !is_missing {
            self.plan_present_entry(existing, disk, enabled);
            return Ok(true);
        }

        if !is_stored && self.options.offline {
            return Err(Error::OfflineUnavailable {
                name: existing.slug.clone(),
            });
        }

        self.plan.repairs.push(PlannedSyncInstall {
            entry: InstalledMod {
                dependency: false,
                ..existing.clone()
            },
            enabled,
            local_source: None,
        });
        Ok(true)
    }

    fn plan_present_entry(&mut self, existing: &InstalledMod, disk: DiskState, enabled: bool) {
        if existing.dependency {
            self.plan_dependency_flag(existing, false);
        }

        if (disk == DiskState::Enabled) == enabled {
            self.plan.unchanged.push(existing.clone());
        } else {
            self.plan.toggles.push(PlannedSyncToggle {
                slug: existing.slug.clone(),
                filename: existing.filename.clone(),
                enabled,
            });
        }
    }

    fn plan_dependency_flag(&mut self, existing: &InstalledMod, dependency: bool) {
        self.plan.metadata_updates.push(PlannedSyncMetadata {
            slug: existing.slug.clone(),
            dependency,
        });
    }

    async fn walk_kept_projects(&mut self, has_installed_dependencies: bool) -> Result<()> {
        let mut walked_project_ids = HashSet::new();
        while let Some(current) = self.kept_projects.pop_front() {
            let Some(source) = &current.modrinth else {
                continue;
            };
            if !walked_project_ids.insert(source.project_id.clone()) {
                continue;
            }

            let dependency_ids = match &source.dependencies {
                Some(ids) => ids.clone(),
                None if !has_installed_dependencies => continue,
                None => match self.fetch_dependency_ids(source).await? {
                    Some(ids) => ids,
                    None => {
                        self.has_unknown_dependencies = true;
                        continue;
                    }
                },
            };
            for dependency_id in dependency_ids {
                if self.is_planned_project(&dependency_id) {
                    continue;
                }

                if let Some(existing) = self.manifest.get_by_project_id(&dependency_id) {
                    self.keep_dependency(existing, &dependency_id)?;
                    self.kept_projects.push_back(existing.clone());
                } else if self.options.offline {
                    return Err(Error::OfflineUnavailable {
                        name: dependency_id,
                    });
                } else {
                    self.queue_project(&source.project_id, dependency_id);
                }
            }
        }

        Ok(())
    }

    async fn fetch_dependency_ids(&self, source: &ModrinthSource) -> Result<Option<Vec<String>>> {
        if self.options.offline {
            return Ok(None);
        }

        let Ok(version) = self.manager.api.version(&source.version_id).await else {
            return Ok(None);
        };
        let mut ids = Vec::new();
        for dependency in self.manager.required_dependencies(&version) {
            if let Some(project_id) = &dependency.project_id {
                ids.push(project_id.clone());
            } else if let Some(version_id) = &dependency.version_id {
                ids.push(self.manager.api.version(version_id).await?.project_id);
            }
        }

        Ok(Some(ids))
    }

    async fn resolve_pending_dependencies(&mut self) -> Result<()> {
        while let Some(pending) = self.pending_dependencies.pop_front() {
            if let Some((project, version)) = self.find_dependency(pending).await? {
                self.plan_dependency(&project, &version)?;
            }
        }

        Ok(())
    }

    async fn find_dependency(
        &mut self,
        pending: PendingDependency,
    ) -> Result<Option<(Project, ProjectVersion)>> {
        let parent = pending.parent_project_id;
        if let Some(project_id) = &pending.dependency.project_id {
            self.record_parent_dependency(&parent, project_id);
            if self.is_planned_project(project_id) {
                return Ok(None);
            }
        }

        match (pending.dependency.version_id, pending.dependency.project_id) {
            (Some(version_id), _) => {
                let version = self.manager.api.version(&version_id).await?;
                self.record_parent_dependency(&parent, &version.project_id);
                if self.is_planned_project(&version.project_id) {
                    return Ok(None);
                }

                let project = self.manager.api.project(&version.project_id).await?;
                Ok(Some((project, version)))
            }
            (None, Some(project_id)) => {
                if let Some(existing) = self.manifest.get_by_project_id(&project_id)
                    && !self.options.platform_changed
                    && !self.options.upgrade
                {
                    self.keep_dependency(existing, &project_id)?;
                    let nested = existing
                        .modrinth
                        .iter()
                        .filter_map(|source| source.dependencies.as_ref())
                        .flatten();
                    for nested_id in nested {
                        self.queue_project(&project_id, nested_id.clone());
                    }

                    return Ok(None);
                }

                let project = self.manager.api.project(&project_id).await?;
                let version = self.compatible_version(&project, None).await?;
                Ok(Some((project, version)))
            }
            (None, None) => Ok(None),
        }
    }

    fn plan_dependency(&mut self, project: &Project, version: &ProjectVersion) -> Result<()> {
        self.needed_project_ids.insert(project.id.clone());
        let file = require_file(&project.slug, version)?;
        let entry = installed_entry(project, version, file, true)?;
        self.queue_dependencies(&project.id, version);

        let Some(existing) = self.manifest.get_by_project_id(&project.id) else {
            self.claim_filename(&entry.filename)?;
            self.require_no_foreign_file(&entry.filename, &entry.sha1)?;
            self.plan.new_dependencies.push(entry);
            return Ok(());
        };

        if installed_version_id(existing) == Some(version.id.as_str())
            && existing.filename == entry.filename
        {
            return self.keep_dependency(existing, &project.id);
        }

        self.claim_filename(&entry.filename)?;
        self.require_no_foreign_file(&entry.filename, &entry.sha1)?;
        let enabled = self.disk_state(&existing.filename)? != DiskState::Disabled;
        self.plan.updates.push(PlannedSyncUpdate {
            current: existing.clone(),
            target: entry,
            enabled,
            local_source: None,
        });
        Ok(())
    }

    fn keep_dependency(&mut self, existing: &InstalledMod, project_id: &str) -> Result<()> {
        self.needed_project_ids.insert(project_id.to_owned());
        self.claimed_filenames
            .insert(existing.filename.to_ascii_lowercase());
        if !existing.dependency {
            self.plan_dependency_flag(existing, true);
        }

        if self.disk_state(&existing.filename)? != DiskState::Missing {
            return Ok(());
        }

        let can_download = !self.options.offline
            && existing
                .modrinth
                .as_ref()
                .is_some_and(|source| source.url.is_some());
        if !can_download && !self.is_in_store(existing)? {
            return Err(Error::OfflineUnavailable {
                name: existing.slug.clone(),
            });
        }

        self.plan.repairs.push(PlannedSyncInstall {
            entry: existing.clone(),
            enabled: true,
            local_source: None,
        });
        Ok(())
    }

    fn plan_removals(&mut self, managed: Vec<ManagedMod>) {
        for item in managed {
            let is_needed = item
                .entry
                .project_id()
                .is_some_and(|project_id| self.needed_project_ids.contains(project_id));
            if is_needed || self.claimed_slugs.contains(&item.entry.slug) {
                continue;
            }

            if !item.entry.dependency {
                self.plan.removals.push(item);
            } else if !self.has_unknown_dependencies {
                self.plan.orphaned_dependencies.push(item);
            }
        }
    }

    async fn compatible_version(
        &self,
        project: &Project,
        pinned: Option<&str>,
    ) -> Result<ProjectVersion> {
        let versions = self
            .manager
            .api
            .project_versions(
                &project.id,
                self.game_version,
                self.kind().loader_filters(self.loader),
            )
            .await?;
        select_version(&versions, pinned)
            .cloned()
            .ok_or_else(|| Error::NoCompatibleVersion {
                slug: project.slug.clone(),
                game_version: self.game_version.to_owned(),
                loader: self.loader,
            })
    }

    fn queue_dependencies(&mut self, parent_project_id: &str, version: &ProjectVersion) {
        let manager = self.manager;
        self.pending_dependencies
            .extend(
                manager
                    .required_dependencies(version)
                    .map(|dependency| PendingDependency {
                        parent_project_id: parent_project_id.to_owned(),
                        dependency: dependency.clone(),
                    }),
            );
    }

    fn queue_project(&mut self, parent_project_id: &str, project_id: String) {
        self.pending_dependencies.push_back(PendingDependency {
            parent_project_id: parent_project_id.to_owned(),
            dependency: Dependency {
                version_id: None,
                project_id: Some(project_id),
                dependency_type: DependencyType::Required,
            },
        });
    }

    fn record_parent_dependency(&mut self, parent_project_id: &str, dependency_id: &str) {
        let installs = self.plan.installs.iter_mut().map(|item| &mut item.entry);
        let updates = self.plan.updates.iter_mut().map(|item| &mut item.target);
        for entry in installs
            .chain(updates)
            .chain(&mut self.plan.new_dependencies)
        {
            if let Some(source) = &mut entry.modrinth
                && source.project_id == parent_project_id
            {
                source.record_dependency(dependency_id);
            }
        }
    }

    fn claim_project(&mut self, project_id: &str, slug: &str) -> Result<()> {
        if self.claimed_project_ids.insert(project_id.to_owned()) {
            Ok(())
        } else {
            Err(self.duplicate(slug))
        }
    }

    fn claim_filename(&mut self, filename: &str) -> Result<()> {
        if self.claimed_filenames.insert(filename.to_ascii_lowercase()) {
            Ok(())
        } else {
            Err(self.duplicate(filename))
        }
    }

    fn duplicate(&self, name: &str) -> Error {
        Error::DuplicateEntry {
            kind: self.kind().name(),
            name: name.to_owned(),
        }
    }

    fn require_no_foreign_file(&self, filename: &str, sha1: &str) -> Result<()> {
        let is_managed = self
            .manifest
            .entries()
            .iter()
            .any(|entry| entry.filename.eq_ignore_ascii_case(filename));
        if is_managed {
            return Ok(());
        }

        let directory = &self.manager.files.directory;
        for path in [
            directory.join(filename),
            directory.join(disabled_filename(filename)),
        ] {
            if path.is_file() && !hash_file(&path)?.sha1.eq_ignore_ascii_case(sha1) {
                return Err(Error::FileExists { path });
            }
        }

        Ok(())
    }

    fn disk_state(&self, filename: &str) -> Result<DiskState> {
        let filename = kiri_fs::safe_segment(filename)?;
        let directory = &self.manager.files.directory;
        let enabled_path = directory.join(filename);
        let is_disabled = directory.join(disabled_filename(filename)).is_file();
        match (enabled_path.is_file(), is_disabled) {
            (true, true) => Err(Error::io(
                enabled_path,
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "both enabled and disabled mod files exist",
                ),
            )),
            (true, false) => Ok(DiskState::Enabled),
            (false, true) => Ok(DiskState::Disabled),
            (false, false) => Ok(DiskState::Missing),
        }
    }

    fn is_in_store(&self, entry: &InstalledMod) -> Result<bool> {
        self.manager.is_in_store(entry)
    }

    fn is_planned_project(&self, project_id: &str) -> bool {
        self.claimed_project_ids.contains(project_id)
            || self.needed_project_ids.contains(project_id)
    }

    fn kind(&self) -> ContentKind {
        self.manager.files.kind
    }
}

fn installed_version_id(entry: &InstalledMod) -> Option<&str> {
    entry
        .modrinth
        .as_ref()
        .map(|source| source.version_id.as_str())
}

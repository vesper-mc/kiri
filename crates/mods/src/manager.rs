use std::{
    borrow::Cow,
    collections::{BTreeSet, HashSet, VecDeque},
    fs, io,
    path::{Path, PathBuf},
};

use kiri_meta::{
    loader::LoaderKind,
    modrinth::{Dependency, DependencyType, Project, ProjectVersion, VersionFile, select_version},
};
use kiri_net::{
    download::{Download, download_all},
    event::EventSender,
};
use reqwest::Client;

use crate::{
    client::ModrinthClient,
    content::{ContentFiles, ContentKind},
    error::{Error, Result},
    manifest::{InstalledMod, ModManifest, ModrinthSource},
    store::hash_file,
};

const DISABLED_SUFFIX: &str = ".disabled";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedMod {
    pub entry: InstalledMod,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnmanagedMod {
    pub filename: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModList {
    pub managed: Vec<ManagedMod>,
    pub unmanaged: Vec<UnmanagedMod>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModToggle {
    pub name: String,
    pub filename: String,
    pub enabled: bool,
    pub changed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModRemoval {
    pub name: String,
    pub filename: String,
    pub managed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallOutcome {
    pub installed: Vec<InstalledMod>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModUpdate {
    pub slug: String,
    pub from_version: String,
    pub to_version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateOutcome {
    pub updated: Vec<ModUpdate>,
    pub up_to_date: usize,
    pub skipped: Vec<(String, String)>,
}

pub(crate) struct PlannedInstall {
    pub(crate) entry: InstalledMod,
    pub(crate) preserve_disabled: bool,
}

pub fn list_mods(files: &ContentFiles) -> Result<ModList> {
    let mods_dir = files.directory.as_path();
    let extension = files.kind.extension();
    let manifest = ModManifest::load(&files.manifest)?;
    let mut managed = Vec::new();
    let mut managed_files = HashSet::new();
    for entry in manifest.entries().iter().cloned() {
        let enabled = !is_disabled(mods_dir, &entry.filename);
        managed_files.insert(disabled_filename(&entry.filename));
        managed_files.insert(entry.filename.clone());
        managed.push(ManagedMod { entry, enabled });
    }

    let mut unmanaged = Vec::new();
    match fs::read_dir(mods_dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry.map_err(|source| Error::io(mods_dir, source))?;
                let name = entry.file_name();
                let Some(filename) = name.to_str() else {
                    continue;
                };
                if managed_files.contains(filename) {
                    continue;
                }

                if filename.ends_with(extension) {
                    unmanaged.push(UnmanagedMod {
                        filename: filename.to_owned(),
                        enabled: true,
                    });
                } else if let Some(base) = filename.strip_suffix(DISABLED_SUFFIX)
                    && base.ends_with(extension)
                {
                    unmanaged.push(UnmanagedMod {
                        filename: base.to_owned(),
                        enabled: false,
                    });
                }
            }
        }
        Err(source) if source.kind() == io::ErrorKind::NotFound => {}
        Err(source) => return Err(Error::io(mods_dir, source)),
    }

    unmanaged.sort_by(|left, right| {
        left.filename
            .cmp(&right.filename)
            .then_with(|| right.enabled.cmp(&left.enabled))
    });
    Ok(ModList { managed, unmanaged })
}

pub struct ModManager<'a> {
    pub(crate) http: &'a Client,
    pub(crate) api: ModrinthClient<'a>,
    pub(crate) files: ContentFiles,
    pub(crate) events: &'a EventSender,
}

impl<'a> ModManager<'a> {
    pub fn new(http: &'a Client, files: ContentFiles, events: &'a EventSender) -> Self {
        Self {
            http,
            api: ModrinthClient::new(http),
            files,
            events,
        }
    }

    pub fn with_base_url(mut self, url: impl Into<Cow<'a, str>>) -> Self {
        self.api = self.api.with_base_url(url);
        self
    }

    pub fn list(&self) -> Result<ModList> {
        list_mods(&self.files)
    }

    pub fn enable(&self, target: &str) -> Result<ModToggle> {
        self.set_enabled(target, true)
    }

    pub fn disable(&self, target: &str) -> Result<ModToggle> {
        self.set_enabled(target, false)
    }

    fn set_enabled(&self, target: &str, enabled: bool) -> Result<ModToggle> {
        let manifest = ModManifest::load(&self.files.manifest)?;
        let resolved = resolve_target(self.files.kind, &manifest, target)?;
        let (name, filename, is_managed) = (resolved.name, resolved.filename, resolved.managed);

        let enabled_path = self.files.directory.join(&filename);
        let disabled_path = self.files.directory.join(disabled_filename(&filename));
        let enabled_exists = enabled_path.is_file();
        let disabled_exists = disabled_path.is_file();
        if enabled_exists && disabled_exists {
            let conflict_path = if enabled {
                &enabled_path
            } else {
                &disabled_path
            };
            return Err(Error::io(
                conflict_path,
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "both enabled and disabled mod files exist",
                ),
            ));
        }

        if !enabled_exists && !disabled_exists {
            let (what, missing_name) = if is_managed {
                ("mod file", filename)
            } else {
                (self.files.kind.name(), target.to_owned())
            };
            return Err(Error::NotFound {
                what,
                name: missing_name,
            });
        }

        if enabled {
            if enabled_exists {
                return Ok(ModToggle {
                    name,
                    filename,
                    enabled: true,
                    changed: false,
                });
            }

            fs::rename(&disabled_path, &enabled_path)
                .map_err(|source| Error::io(&disabled_path, source))?;
            Ok(ModToggle {
                name,
                filename,
                enabled: true,
                changed: true,
            })
        } else {
            if disabled_exists {
                return Ok(ModToggle {
                    name,
                    filename,
                    enabled: false,
                    changed: false,
                });
            }

            fs::rename(&enabled_path, &disabled_path)
                .map_err(|source| Error::io(&enabled_path, source))?;
            Ok(ModToggle {
                name,
                filename,
                enabled: false,
                changed: true,
            })
        }
    }

    pub async fn install(
        &self,
        slug_or_id: &str,
        version_filter: Option<&str>,
        game_version: &str,
        loader: Option<LoaderKind>,
    ) -> Result<InstallOutcome> {
        let mut manifest = ModManifest::load(&self.files.manifest)?;
        let project = self.api.project(slug_or_id).await?;
        if !self.files.kind.accepts_project_type(&project.project_type) {
            return Err(Error::WrongProjectType {
                slug: project.slug,
                kind: project.project_type,
                expected: self.files.kind.name(),
            });
        }

        let versions = self
            .api
            .project_versions(
                &project.id,
                game_version,
                self.files.kind.loader_filters(loader),
            )
            .await?;
        let selected = select_version(&versions, version_filter).ok_or_else(|| {
            Error::NoCompatibleVersion {
                slug: project.slug.clone(),
                game_version: game_version.to_owned(),
                loader,
            }
        })?;

        let mut planned = Vec::new();
        let mut visited = HashSet::new();
        visited.insert(project.id.clone());
        let root_file = require_file(&project.slug, selected)?;
        let root_entry = installed_entry(&project, selected, root_file, false)?;
        let mut queue: VecDeque<Dependency> =
            self.required_dependencies(selected).cloned().collect();
        planned.push(PlannedInstall {
            entry: root_entry,
            preserve_disabled: false,
        });

        self.resolve_dependencies(
            &manifest,
            &mut visited,
            &mut queue,
            &mut planned,
            game_version,
            loader,
        )
        .await?;

        self.download_planned(&planned).await?;

        let installed = self.commit_planned(&mut manifest, planned)?;
        Ok(InstallOutcome { installed })
    }

    pub async fn update(
        &self,
        target: Option<&str>,
        game_version: &str,
        loader: Option<LoaderKind>,
    ) -> Result<UpdateOutcome> {
        let mut manifest = ModManifest::load(&self.files.manifest)?;
        let candidates: Vec<InstalledMod> = match target {
            Some(slug) => vec![
                manifest
                    .get(slug)
                    .or_else(|| manifest.get_by_project_id(slug))
                    .cloned()
                    .ok_or_else(|| Error::NotFound {
                        what: self.files.kind.name(),
                        name: slug.to_owned(),
                    })?,
            ],
            None => manifest.entries().iter().cloned().collect(),
        };

        let mut planned = Vec::new();
        let mut updated = Vec::new();
        let mut skipped = Vec::new();
        let mut up_to_date = 0;
        let mut visited: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<Dependency> = VecDeque::new();

        for current in candidates {
            let Some(source) = &current.modrinth else {
                if target.is_some() {
                    return Err(Error::LocalFile { name: current.slug });
                }

                skipped.push((current.slug, "added from a local file".to_owned()));
                continue;
            };
            let versions = self
                .api
                .project_versions(
                    &source.project_id,
                    game_version,
                    self.files.kind.loader_filters(loader),
                )
                .await?;
            let Some(latest) = select_version(&versions, None) else {
                if target.is_some() {
                    return Err(Error::NoCompatibleVersion {
                        slug: current.slug,
                        game_version: game_version.to_owned(),
                        loader,
                    });
                }

                skipped.push((current.slug, no_version_reason(game_version, loader)));
                continue;
            };

            if latest.id == source.version_id {
                up_to_date += 1;
                continue;
            }

            let file = require_file(&current.slug, latest)?;
            kiri_fs::safe_segment(&file.filename)?;
            visited.insert(source.project_id.clone());
            updated.push(ModUpdate {
                slug: current.slug.clone(),
                from_version: source.version_number.clone(),
                to_version: latest.version_number.clone(),
            });
            queue.extend(self.required_dependencies(latest).cloned());
            let preserve_disabled = is_disabled(&self.files.directory, &current.filename);
            planned.push(PlannedInstall {
                entry: current.with_version(latest, file),
                preserve_disabled,
            });
        }

        if planned.is_empty() {
            return Ok(UpdateOutcome {
                updated,
                up_to_date,
                skipped,
            });
        }

        self.resolve_dependencies(
            &manifest,
            &mut visited,
            &mut queue,
            &mut planned,
            game_version,
            loader,
        )
        .await?;

        self.download_planned(&planned).await?;
        let _ = self.commit_planned(&mut manifest, planned)?;

        Ok(UpdateOutcome {
            updated,
            up_to_date,
            skipped,
        })
    }

    pub fn remove(&self, target: &str) -> Result<ModRemoval> {
        let mut manifest = ModManifest::load(&self.files.manifest)?;
        let resolved = resolve_target(self.files.kind, &manifest, target)?;
        let enabled_path = self.files.directory.join(&resolved.filename);
        let disabled_path = self
            .files
            .directory
            .join(disabled_filename(&resolved.filename));
        if resolved.managed {
            remove_if_present(&enabled_path)?;
            remove_if_present(&disabled_path)?;
            manifest.remove(&resolved.name);
            manifest.save(&self.files.manifest)?;
            return Ok(ModRemoval {
                name: resolved.name,
                filename: resolved.filename,
                managed: true,
            });
        }

        if target.ends_with(DISABLED_SUFFIX) {
            if !disabled_path.is_file() {
                return Err(Error::NotFound {
                    what: self.files.kind.name(),
                    name: target.to_owned(),
                });
            }

            remove_if_present(&disabled_path)?;
        } else {
            if !enabled_path.is_file() && !disabled_path.is_file() {
                return Err(Error::NotFound {
                    what: self.files.kind.name(),
                    name: target.to_owned(),
                });
            }

            remove_if_present(&enabled_path)?;
            remove_if_present(&disabled_path)?;
        }

        Ok(ModRemoval {
            name: resolved.name,
            filename: resolved.filename,
            managed: false,
        })
    }

    async fn resolve_dependencies(
        &self,
        manifest: &ModManifest,
        visited: &mut HashSet<String>,
        queue: &mut VecDeque<Dependency>,
        planned: &mut Vec<PlannedInstall>,
        game_version: &str,
        loader: Option<LoaderKind>,
    ) -> Result<()> {
        while let Some(dependency) = queue.pop_front() {
            let (project, version) = match (dependency.version_id, dependency.project_id) {
                (Some(version_id), maybe_project_id) => {
                    if let Some(project_id) = &maybe_project_id
                        && (visited.contains(project_id)
                            || manifest.get_by_project_id(project_id).is_some())
                    {
                        continue;
                    }

                    let version = self.api.version(&version_id).await?;
                    if visited.contains(&version.project_id)
                        || manifest.get_by_project_id(&version.project_id).is_some()
                    {
                        continue;
                    }

                    let project = self.api.project(&version.project_id).await?;
                    (project, version)
                }
                (None, Some(project_id)) => {
                    if visited.contains(&project_id)
                        || manifest.get_by_project_id(&project_id).is_some()
                    {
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

            visited.insert(project.id.clone());
            let file = require_file(&project.slug, &version)?;
            let entry = installed_entry(&project, &version, file, true)?;
            queue.extend(self.required_dependencies(&version).cloned());
            planned.push(PlannedInstall {
                entry,
                preserve_disabled: false,
            });
        }

        Ok(())
    }

    pub(crate) fn required_dependencies<'v>(
        &self,
        version: &'v ProjectVersion,
    ) -> impl Iterator<Item = &'v Dependency> + use<'v> {
        let wants_deps = matches!(self.files.kind, ContentKind::Mod | ContentKind::Plugin);
        version.dependencies.iter().filter(move |dependency| {
            wants_deps && dependency.dependency_type == DependencyType::Required
        })
    }

    pub async fn add_files(&self, files: &[PathBuf]) -> Result<InstallOutcome> {
        let mut manifest = ModManifest::load(&self.files.manifest)?;
        let mut planned = Vec::with_capacity(files.len());
        for file in files {
            let entry = self.identify(file).await?;
            let target = self.files.directory.join(&entry.filename);
            let is_known = manifest
                .entries()
                .iter()
                .any(|existing| existing.filename == entry.filename);
            if !is_known && target.exists() && hash_file(&target)?.sha1 != entry.sha1 {
                return Err(Error::FileExists { path: target });
            }

            planned.push((file, entry));
        }

        let _held = self.files.store.hold()?;
        for (file, entry) in &planned {
            self.files.store.insert(file, &entry.sha1)?;
            self.link(entry)?;
        }

        let planned = planned
            .into_iter()
            .map(|(_, entry)| PlannedInstall {
                entry,
                preserve_disabled: false,
            })
            .collect();
        let installed = self.commit_planned(&mut manifest, planned)?;
        Ok(InstallOutcome { installed })
    }

    async fn identify(&self, path: &Path) -> Result<InstalledMod> {
        let kind = self.files.kind;
        let (filename, stem) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| Some((name, name.strip_suffix(kind.extension())?)))
            .filter(|(_, stem)| !stem.is_empty())
            .ok_or_else(|| Error::WrongFileType {
                path: path.to_path_buf(),
                expected: kind.name(),
                extension: kind.extension(),
            })?;
        let filename = kiri_fs::safe_segment(filename)?;
        let hash = hash_file(path)?;
        let known = match self.find_by_hash(&hash.sha1).await {
            Ok(known) => known,
            Err(error) => {
                tracing::warn!(%error, "could not ask Modrinth about {filename}, adding it as a local file");
                None
            }
        };
        let (slug, title, modrinth) = known.map_or_else(
            || (stem.to_owned(), stem.to_owned(), None),
            |(project, source)| (project.slug, project.title, Some(source)),
        );
        Ok(InstalledMod {
            slug,
            title,
            filename: filename.to_owned(),
            sha1: hash.sha1,
            size: hash.size,
            dependency: false,
            modrinth,
        })
    }

    async fn find_by_hash(&self, sha1: &str) -> Result<Option<(Project, ModrinthSource)>> {
        let Some(version) = self.api.version_by_hash(sha1).await? else {
            return Ok(None);
        };
        let Some(source) = source_with_hash(&version, sha1) else {
            return Ok(None);
        };

        let project = self.api.project(&version.project_id).await?;
        Ok(Some((project, source)))
    }

    /// Files Modrinth does not know stay unmanaged.
    pub async fn adopt_unmanaged(&self) -> Result<Vec<InstalledMod>> {
        let mut hashed = Vec::new();
        for item in self.list()?.unmanaged {
            if kiri_fs::safe_segment(&item.filename).is_err() {
                continue;
            }

            let path = self.files.directory.join(if item.enabled {
                item.filename.clone()
            } else {
                disabled_filename(&item.filename)
            });
            hashed.push((item.filename, hash_file(&path)?));
        }

        if hashed.is_empty() {
            return Ok(Vec::new());
        }

        let hashes: Vec<&str> = hashed.iter().map(|(_, hash)| hash.sha1.as_str()).collect();
        let versions = self.api.versions_by_hash(&hashes).await?;
        let project_ids: BTreeSet<&str> = versions
            .values()
            .map(|version| version.project_id.as_str())
            .collect();
        let projects = self
            .api
            .projects(&project_ids.into_iter().collect::<Vec<_>>())
            .await?;

        let mut manifest = ModManifest::load(&self.files.manifest)?;
        let mut adopted = Vec::new();
        for (filename, hash) in hashed {
            let known = versions.get(&hash.sha1).and_then(|version| {
                let source = source_with_hash(version, &hash.sha1)?;
                let project = projects
                    .iter()
                    .find(|project| project.id == version.project_id)?;
                Some((project, source))
            });
            let Some((project, source)) = known else {
                continue;
            };
            let is_managed = manifest.get(&project.slug).is_some()
                || manifest.get_by_project_id(&project.id).is_some();
            if is_managed {
                continue;
            }

            let entry = InstalledMod {
                slug: project.slug.clone(),
                title: project.title.clone(),
                filename,
                sha1: hash.sha1,
                size: hash.size,
                dependency: false,
                modrinth: Some(source),
            };
            manifest.upsert(entry.clone());
            adopted.push(entry);
        }

        if !adopted.is_empty() {
            manifest.save(&self.files.manifest)?;
        }

        Ok(adopted)
    }

    pub(crate) async fn download_planned(&self, planned: &[PlannedInstall]) -> Result<()> {
        let downloads = planned
            .iter()
            .map(|item| {
                let url = item
                    .entry
                    .modrinth
                    .as_ref()
                    .and_then(|source| source.url.as_deref())
                    .ok_or_else(|| Error::LocalFile {
                        name: item.entry.slug.clone(),
                    })?;
                Ok(Download {
                    url: Cow::Borrowed(url),
                    path: self.files.store.path(&item.entry.sha1)?,
                    sha1: Some(&item.entry.sha1),
                    size: Some(item.entry.size),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let _held = self.files.store.hold()?;
        download_all(self.http, &downloads, self.events).await?;
        planned.iter().try_for_each(|item| self.link(&item.entry))
    }

    pub(crate) fn link(&self, entry: &InstalledMod) -> Result<()> {
        let directory = &self.files.directory;
        fs::create_dir_all(directory).map_err(|source| Error::io(directory, source))?;
        let target = directory.join(&entry.filename);
        kiri_fs::link_or_copy(self.files.store.path(&entry.sha1)?, &target)
            .map_err(|source| Error::io(target, source))
    }

    pub(crate) fn is_in_store(&self, entry: &InstalledMod) -> Result<bool> {
        let Ok(path) = self.files.store.path(&entry.sha1) else {
            return Ok(false);
        };
        Ok(path.is_file() && hash_file(&path)?.sha1.eq_ignore_ascii_case(&entry.sha1))
    }

    pub(crate) fn commit_planned(
        &self,
        manifest: &mut ModManifest,
        planned: Vec<PlannedInstall>,
    ) -> Result<Vec<InstalledMod>> {
        let mut installed = Vec::with_capacity(planned.len());
        for item in planned {
            let new_filename = kiri_fs::safe_segment(&item.entry.filename)?.to_owned();
            let disabled_path = self.files.directory.join(disabled_filename(&new_filename));
            if item.preserve_disabled {
                let enabled_path = self.files.directory.join(&new_filename);
                #[cfg(windows)]
                let _ = remove_if_present(&disabled_path);
                fs::rename(&enabled_path, &disabled_path)
                    .map_err(|source| Error::io(&enabled_path, source))?;
            } else if manifest.get_by_filename(&new_filename).is_some()
                || hash_file(&disabled_path).is_ok_and(|hash| hash.sha1 == item.entry.sha1)
            {
                remove_replaced(&disabled_path);
            }

            if let Some(previous) = manifest.upsert(item.entry.clone()) {
                let previous_filename = kiri_fs::safe_segment(&previous.filename)?;
                if previous_filename != new_filename {
                    let directory = &self.files.directory;
                    remove_replaced(&directory.join(previous_filename));
                    remove_replaced(&directory.join(disabled_filename(previous_filename)));
                }
            }

            installed.push(item.entry);
        }

        manifest.save(&self.files.manifest)?;
        Ok(installed)
    }
}

struct ResolvedTarget {
    name: String,
    filename: String,
    managed: bool,
}

fn resolve_target(
    kind: ContentKind,
    manifest: &ModManifest,
    target: &str,
) -> Result<ResolvedTarget> {
    let stripped = target.strip_suffix(DISABLED_SUFFIX).unwrap_or(target);
    let managed_match = manifest
        .get(target)
        .or_else(|| manifest.get_by_project_id(target))
        .or_else(|| {
            manifest
                .entries()
                .iter()
                .find(|entry| entry.filename.eq_ignore_ascii_case(stripped))
        });
    match managed_match {
        Some(entry) => Ok(ResolvedTarget {
            name: entry.slug.clone(),
            filename: kiri_fs::safe_segment(&entry.filename)?.to_owned(),
            managed: true,
        }),
        None => {
            kiri_fs::safe_segment(stripped)?;
            if !stripped.ends_with(kind.extension()) {
                return Err(Error::NotFound {
                    what: kind.name(),
                    name: target.to_owned(),
                });
            }

            Ok(ResolvedTarget {
                name: stripped.to_owned(),
                filename: stripped.to_owned(),
                managed: false,
            })
        }
    }
}

pub(crate) fn disabled_filename(filename: &str) -> String {
    format!("{filename}{DISABLED_SUFFIX}")
}

pub(crate) fn is_disabled(mods_dir: &Path, filename: &str) -> bool {
    mods_dir.join(disabled_filename(filename)).is_file() && !mods_dir.join(filename).is_file()
}

pub(crate) fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(Error::io(path, source)),
    }
}

fn remove_replaced(path: &Path) {
    if let Err(error) = remove_if_present(path) {
        tracing::warn!(path = %path.display(), %error, "could not remove replaced file");
    }
}

pub(crate) fn require_file<'a>(slug: &str, version: &'a ProjectVersion) -> Result<&'a VersionFile> {
    version.primary_file().ok_or_else(|| Error::NoVersionFile {
        slug: slug.to_owned(),
        version: version.version_number.clone(),
    })
}

pub(crate) fn no_version_reason(game_version: &str, loader: Option<LoaderKind>) -> String {
    match loader {
        Some(loader) => format!("no version for Minecraft {game_version} ({loader})"),
        None => format!("no version for Minecraft {game_version}"),
    }
}

fn source_with_hash(version: &ProjectVersion, sha1: &str) -> Option<ModrinthSource> {
    version
        .files
        .iter()
        .find(|file| file.hashes.sha1.eq_ignore_ascii_case(sha1))
        .map(|file| ModrinthSource::new(version, file))
}

pub(crate) fn installed_entry(
    project: &Project,
    version: &ProjectVersion,
    file: &VersionFile,
    dependency: bool,
) -> Result<InstalledMod> {
    kiri_fs::safe_segment(&file.filename)?;
    Ok(InstalledMod {
        slug: project.slug.clone(),
        title: project.title.clone(),
        filename: file.filename.clone(),
        sha1: file.hashes.sha1.clone(),
        size: file.size,
        dependency,
        modrinth: Some(ModrinthSource::new(version, file)),
    })
}

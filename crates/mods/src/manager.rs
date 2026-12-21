use std::{
    borrow::Cow,
    collections::{HashSet, VecDeque},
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
    error::{Error, Result},
    manifest::{InstalledMod, ModManifest},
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
    pub(crate) url: String,
    pub(crate) preserve_disabled: bool,
}

pub fn list_mods(mods_dir: &Path, manifest_path: &Path) -> Result<ModList> {
    let manifest = ModManifest::load(manifest_path)?;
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

                if filename.ends_with(".jar") {
                    unmanaged.push(UnmanagedMod {
                        filename: filename.to_owned(),
                        enabled: true,
                    });
                } else if let Some(base) = filename.strip_suffix(DISABLED_SUFFIX)
                    && base.ends_with(".jar")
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
    pub(crate) mods_dir: PathBuf,
    pub(crate) manifest_path: PathBuf,
    pub(crate) events: &'a EventSender,
}

impl<'a> ModManager<'a> {
    pub fn new(
        http: &'a Client,
        mods_dir: PathBuf,
        manifest_path: PathBuf,
        events: &'a EventSender,
    ) -> Self {
        Self {
            http,
            api: ModrinthClient::new(http),
            mods_dir,
            manifest_path,
            events,
        }
    }

    pub fn with_base_url(mut self, url: impl Into<Cow<'a, str>>) -> Self {
        self.api = self.api.with_base_url(url);
        self
    }

    pub fn list(&self) -> Result<ModList> {
        list_mods(&self.mods_dir, &self.manifest_path)
    }

    pub fn enable(&self, target: &str) -> Result<ModToggle> {
        self.set_enabled(target, true)
    }

    pub fn disable(&self, target: &str) -> Result<ModToggle> {
        self.set_enabled(target, false)
    }

    fn set_enabled(&self, target: &str, enabled: bool) -> Result<ModToggle> {
        let manifest = ModManifest::load(&self.manifest_path)?;
        let resolved = resolve_target(&manifest, target)?;
        let (name, filename, is_managed) = (resolved.name, resolved.filename, resolved.managed);

        let enabled_path = self.mods_dir.join(&filename);
        let disabled_path = self.mods_dir.join(disabled_filename(&filename));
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
                ("mod", target.to_owned())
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
        loader: LoaderKind,
    ) -> Result<InstallOutcome> {
        let mut manifest = ModManifest::load(&self.manifest_path)?;
        let project = self.api.project(slug_or_id).await?;
        if project.project_type != "mod" {
            return Err(Error::NotAMod {
                slug: project.slug,
                kind: project.project_type,
            });
        }

        let versions = self
            .api
            .project_versions(&project.id, game_version, loader)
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
        let mut queue: VecDeque<Dependency> = selected
            .dependencies
            .iter()
            .filter(|dependency| dependency.dependency_type == DependencyType::Required)
            .cloned()
            .collect();
        planned.push(PlannedInstall {
            entry: root_entry,
            url: root_file.url.clone(),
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
        loader: LoaderKind,
    ) -> Result<UpdateOutcome> {
        let mut manifest = ModManifest::load(&self.manifest_path)?;
        let candidates: Vec<InstalledMod> = match target {
            Some(slug) => vec![
                manifest
                    .get(slug)
                    .or_else(|| manifest.get_by_project_id(slug))
                    .cloned()
                    .ok_or_else(|| Error::NotFound {
                        what: "mod",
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
            let versions = self
                .api
                .project_versions(&current.project_id, game_version, loader)
                .await?;
            let Some(latest) = select_version(&versions, None) else {
                if target.is_some() {
                    return Err(Error::NoCompatibleVersion {
                        slug: current.slug,
                        game_version: game_version.to_owned(),
                        loader,
                    });
                }

                skipped.push((
                    current.slug,
                    format!("no version for Minecraft {game_version} ({loader})"),
                ));
                continue;
            };

            if latest.id == current.version_id {
                up_to_date += 1;
                continue;
            }

            let file = require_file(&current.slug, latest)?;
            kiri_fs::safe_segment(&file.filename)?;
            visited.insert(current.project_id.clone());
            updated.push(ModUpdate {
                slug: current.slug.clone(),
                from_version: current.version_number.clone(),
                to_version: latest.version_number.clone(),
            });
            queue.extend(
                latest
                    .dependencies
                    .iter()
                    .filter(|dependency| dependency.dependency_type == DependencyType::Required)
                    .cloned(),
            );
            let preserve_disabled = is_disabled(&self.mods_dir, &current.filename);
            planned.push(PlannedInstall {
                entry: InstalledMod {
                    project_id: current.project_id,
                    slug: current.slug,
                    title: current.title,
                    version_id: latest.id.clone(),
                    version_number: latest.version_number.clone(),
                    filename: file.filename.clone(),
                    sha1: file.hashes.sha1.clone(),
                    size: file.size,
                    url: Some(file.url.clone()),
                    sha512: file.hashes.sha512.clone(),
                    dependency: current.dependency,
                },
                url: file.url.clone(),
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
        let mut manifest = ModManifest::load(&self.manifest_path)?;
        let resolved = resolve_target(&manifest, target)?;
        let enabled_path = self.mods_dir.join(&resolved.filename);
        let disabled_path = self.mods_dir.join(disabled_filename(&resolved.filename));
        if resolved.managed {
            remove_if_present(&enabled_path)?;
            remove_if_present(&disabled_path)?;
            manifest.remove(&resolved.name);
            manifest.save(&self.manifest_path)?;
            return Ok(ModRemoval {
                name: resolved.name,
                filename: resolved.filename,
                managed: true,
            });
        }

        if target.ends_with(DISABLED_SUFFIX) {
            if !disabled_path.is_file() {
                return Err(Error::NotFound {
                    what: "mod",
                    name: target.to_owned(),
                });
            }

            remove_if_present(&disabled_path)?;
        } else {
            if !enabled_path.is_file() && !disabled_path.is_file() {
                return Err(Error::NotFound {
                    what: "mod",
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
        loader: LoaderKind,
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

            visited.insert(project.id.clone());
            let file = require_file(&project.slug, &version)?;
            let entry = installed_entry(&project, &version, file, true)?;
            queue.extend(
                version
                    .dependencies
                    .iter()
                    .filter(|next| next.dependency_type == DependencyType::Required)
                    .cloned(),
            );
            planned.push(PlannedInstall {
                entry,
                url: file.url.clone(),
                preserve_disabled: false,
            });
        }

        Ok(())
    }

    pub(crate) async fn download_planned(&self, planned: &[PlannedInstall]) -> Result<()> {
        let downloads: Vec<Download<'_>> = planned
            .iter()
            .map(|item| Download {
                url: Cow::Borrowed(&item.url),
                path: self.mods_dir.join(&item.entry.filename),
                sha1: Some(&item.entry.sha1),
                size: Some(item.entry.size),
            })
            .collect();
        download_all(self.http, &downloads, self.events).await?;
        Ok(())
    }

    pub(crate) fn commit_planned(
        &self,
        manifest: &mut ModManifest,
        planned: Vec<PlannedInstall>,
    ) -> Result<Vec<InstalledMod>> {
        let mut installed = Vec::with_capacity(planned.len());
        for item in planned {
            let new_filename = kiri_fs::safe_segment(&item.entry.filename)?.to_owned();
            if item.preserve_disabled {
                let enabled_path = self.mods_dir.join(&new_filename);
                let disabled_path = self.mods_dir.join(disabled_filename(&new_filename));
                fs::rename(&enabled_path, &disabled_path)
                    .map_err(|source| Error::io(&enabled_path, source))?;
            }

            if let Some(previous) = manifest.upsert(item.entry.clone()) {
                let prev_filename = kiri_fs::safe_segment(&previous.filename)?;
                if prev_filename != new_filename {
                    let old_file = self.mods_dir.join(prev_filename);
                    if let Err(error) = remove_if_present(&old_file) {
                        tracing::warn!(path = %old_file.display(), %error, "could not remove replaced mod jar");
                    }
                }

                if prev_filename != new_filename || !item.preserve_disabled {
                    let old_disabled = self.mods_dir.join(disabled_filename(prev_filename));
                    if let Err(error) = remove_if_present(&old_disabled) {
                        tracing::warn!(path = %old_disabled.display(), %error, "could not remove replaced disabled mod jar");
                    }
                }
            }

            installed.push(item.entry);
        }

        manifest.save(&self.manifest_path)?;
        Ok(installed)
    }
}

struct ResolvedTarget {
    name: String,
    filename: String,
    managed: bool,
}

fn resolve_target(manifest: &ModManifest, target: &str) -> Result<ResolvedTarget> {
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
            if !stripped.ends_with(".jar") {
                return Err(Error::NotFound {
                    what: "mod",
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

pub(crate) fn require_file<'a>(slug: &str, version: &'a ProjectVersion) -> Result<&'a VersionFile> {
    version.primary_file().ok_or_else(|| Error::NoVersionFile {
        slug: slug.to_owned(),
        version: version.version_number.clone(),
    })
}

pub(crate) fn installed_entry(
    project: &Project,
    version: &ProjectVersion,
    file: &VersionFile,
    dependency: bool,
) -> Result<InstalledMod> {
    kiri_fs::safe_segment(&file.filename)?;
    Ok(InstalledMod {
        project_id: project.id.clone(),
        slug: project.slug.clone(),
        title: project.title.clone(),
        version_id: version.id.clone(),
        version_number: version.version_number.clone(),
        filename: file.filename.clone(),
        sha1: file.hashes.sha1.clone(),
        size: file.size,
        url: Some(file.url.clone()),
        sha512: file.hashes.sha512.clone(),
        dependency,
    })
}

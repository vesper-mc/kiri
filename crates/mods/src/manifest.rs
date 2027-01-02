use std::{fs, io, path::Path};

use kiri_meta::modrinth::{DependencyType, ProjectVersion, VersionFile};
use kiri_registry::{Registry, nameable::Nameable};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModrinthSource {
    pub project_id: String,
    pub version_id: String,
    pub version_number: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha512: Option<String>,
    /// Required dependency project IDs recorded at install time (`None` for legacy entries).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<Vec<String>>,
}

impl ModrinthSource {
    pub(crate) fn new(version: &ProjectVersion, file: &VersionFile) -> Self {
        let mut dependencies: Vec<String> = version
            .dependencies
            .iter()
            .filter(|dep| dep.dependency_type == DependencyType::Required)
            .filter_map(|dep| dep.project_id.clone())
            .collect();
        dependencies.sort_unstable();
        dependencies.dedup();
        Self {
            project_id: version.project_id.clone(),
            version_id: version.id.clone(),
            version_number: version.version_number.clone(),
            url: Some(file.url.clone()),
            sha512: file.hashes.sha512.clone(),
            dependencies: Some(dependencies),
        }
    }

    pub(crate) fn record_dependency(&mut self, project_id: &str) {
        let deps = self.dependencies.get_or_insert_with(Vec::new);
        if !deps.iter().any(|existing| existing == project_id) {
            deps.push(project_id.to_owned());
            deps.sort_unstable();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMod {
    pub slug: String,
    pub title: String,
    pub filename: String,
    pub sha1: String,
    pub size: u64,
    #[serde(default)]
    pub dependency: bool,
    /// Absent for files added from disk that Modrinth does not know.
    #[serde(flatten)]
    pub modrinth: Option<ModrinthSource>,
}

impl InstalledMod {
    pub fn version(&self) -> &str {
        self.modrinth
            .as_ref()
            .map_or("local", |source| &source.version_number)
    }

    pub(crate) fn project_id(&self) -> Option<&str> {
        self.modrinth
            .as_ref()
            .map(|source| source.project_id.as_str())
    }

    pub(crate) fn with_version(&self, version: &ProjectVersion, file: &VersionFile) -> Self {
        Self {
            slug: self.slug.clone(),
            title: self.title.clone(),
            filename: file.filename.clone(),
            sha1: file.hashes.sha1.clone(),
            size: file.size,
            dependency: self.dependency,
            modrinth: Some(ModrinthSource::new(version, file)),
        }
    }
}

impl Nameable for InstalledMod {
    fn name(&self) -> &str {
        &self.slug
    }
}

#[derive(Debug, Default)]
pub struct ModManifest {
    entries: Registry<InstalledMod>,
}

impl ModManifest {
    pub fn load(path: &Path) -> Result<Self> {
        let content = match fs::read_to_string(path) {
            Ok(content) => content,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(source) => return Err(Error::io(path, source)),
        };
        let list: Vec<InstalledMod> = serde_json::from_str(&content)?;
        let mut entries = Registry::default();
        for item in list {
            let _ = entries.register(item);
        }

        Ok(Self { entries })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }

        let list: Vec<&InstalledMod> = self.entries.iter().collect();
        let bytes = serde_json::to_vec_pretty(&list)?;
        kiri_fs::write(path, bytes).map_err(|source| Error::io(path, source))
    }

    pub fn entries(&self) -> &Registry<InstalledMod> {
        &self.entries
    }

    pub fn get(&self, slug: &str) -> Option<&InstalledMod> {
        self.entries.get(slug)
    }

    pub fn get_by_project_id(&self, project_id: &str) -> Option<&InstalledMod> {
        self.entries
            .iter()
            .find(|entry| entry.project_id() == Some(project_id))
    }

    pub(crate) fn get_by_filename(&self, filename: &str) -> Option<&InstalledMod> {
        self.entries.iter().find(|entry| entry.filename == filename)
    }

    pub fn upsert(&mut self, entry: InstalledMod) -> Option<InstalledMod> {
        let same_slug = self.entries.unregister(&entry.slug);
        let same_project = entry
            .project_id()
            .and_then(|project_id| self.remove_by_project_id(project_id));
        let same_file = self.remove_by_filename(&entry.filename);
        let _ = self.entries.register(entry);
        same_slug.or(same_project).or(same_file)
    }

    pub fn remove(&mut self, slug_or_id: &str) -> Option<InstalledMod> {
        self.entries
            .unregister(slug_or_id)
            .or_else(|| self.remove_by_project_id(slug_or_id))
    }

    fn remove_by_filename(&mut self, filename: &str) -> Option<InstalledMod> {
        let slug = self.get_by_filename(filename)?.slug.clone();
        self.entries.unregister(&slug)
    }

    fn remove_by_project_id(&mut self, project_id: &str) -> Option<InstalledMod> {
        let slug = self.get_by_project_id(project_id)?.slug.clone();
        self.entries.unregister(&slug)
    }
}

use std::{fs, io, path::Path};

use kiri_registry::{Registry, nameable::Nameable};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMod {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub version_id: String,
    pub version_number: String,
    pub filename: String,
    pub sha1: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha512: Option<String>,
    #[serde(default)]
    pub dependency: bool,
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
            .find(|entry| entry.project_id == project_id)
    }

    pub fn upsert(&mut self, entry: InstalledMod) -> Option<InstalledMod> {
        let previous = self
            .entries
            .unregister(&entry.slug)
            .or_else(|| self.remove_by_project_id(&entry.project_id));
        if let Some(existing_by_id) = self.remove_by_project_id(&entry.project_id) {
            let _ = self.entries.register(entry);
            return previous.or(Some(existing_by_id));
        }

        let _ = self.entries.register(entry);
        previous
    }

    pub fn remove(&mut self, slug_or_id: &str) -> Option<InstalledMod> {
        self.entries
            .unregister(slug_or_id)
            .or_else(|| self.remove_by_project_id(slug_or_id))
    }

    fn remove_by_project_id(&mut self, project_id: &str) -> Option<InstalledMod> {
        let slug = self
            .entries
            .iter()
            .find(|entry| entry.project_id == project_id)
            .map(|entry| entry.slug.clone())?;
        self.entries.unregister(&slug)
    }
}

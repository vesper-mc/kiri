use std::path::{Component, Path, PathBuf};

use directories::ProjectDirs;

use crate::{
    error::{Error, Result},
    file::FileManager,
    loader::LoaderKind,
};

pub fn safe_join(root: &Path, relative: &str) -> Result<PathBuf> {
    let safe = !relative.is_empty()
        && !relative.contains('\\')
        && Path::new(relative)
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
    if safe {
        Ok(root.join(relative))
    } else {
        Err(Error::UnsafePath {
            path: relative.to_owned(),
        })
    }
}

pub fn safe_segment(segment: &str) -> Result<&str> {
    let safe = !segment.is_empty()
        && !segment.starts_with('.')
        && !segment.contains(['/', '\\', '\0'])
        && !segment.contains("..");
    if safe {
        Ok(segment)
    } else {
        Err(Error::UnsafePath {
            path: segment.to_owned(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    root: FileManager,
}

impl Paths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: FileManager::new(root),
        }
    }

    pub fn default_location() -> Result<Self> {
        let dirs = ProjectDirs::from("", "", "kiri").ok_or(Error::NoDataDir)?;
        Ok(Self::new(dirs.data_dir()))
    }

    pub fn root(&self) -> &Path {
        self.root.root()
    }

    pub fn versions(&self) -> PathBuf {
        self.root.get(["versions"])
    }

    pub fn version_dir(&self, id: &str) -> PathBuf {
        self.root.get(["versions", id])
    }

    pub fn version_json(&self, id: &str) -> PathBuf {
        self.root.get(["versions", id, &format!("{id}.json")])
    }

    pub fn version_jar(&self, id: &str) -> PathBuf {
        self.root.get(["versions", id, &format!("{id}.jar")])
    }

    pub fn natives(&self, id: &str) -> PathBuf {
        self.root.get(["versions", id, "natives"])
    }

    pub fn library(&self, maven_path: &str) -> PathBuf {
        self.root.get(["libraries", maven_path])
    }

    pub fn safe_library(&self, maven_path: &str) -> Result<PathBuf> {
        safe_join(&self.libraries(), maven_path)
    }

    pub fn loader_profile(
        &self,
        kind: LoaderKind,
        game_version: &str,
        loader_version: &str,
    ) -> Result<PathBuf> {
        let game = safe_segment(game_version)?;
        let loader = safe_segment(loader_version)?;
        Ok(match kind {
            LoaderKind::Fabric => {
                self.root
                    .get(["loaders", "fabric", game, &format!("{loader}.json")])
            }
            LoaderKind::Forge => self
                .root
                .get(["loaders", "forge", game, loader, "version.json"]),
        })
    }

    pub fn forge_dir(&self, game_version: &str, forge_version: &str) -> Result<PathBuf> {
        Ok(self.root.get([
            "loaders",
            "forge",
            safe_segment(game_version)?,
            safe_segment(forge_version)?,
        ]))
    }

    pub fn forge_installer(&self, game_version: &str, forge_version: &str) -> Result<PathBuf> {
        Ok(self
            .forge_dir(game_version, forge_version)?
            .join("installer.jar"))
    }

    pub fn forge_data_dir(&self, game_version: &str, forge_version: &str) -> Result<PathBuf> {
        Ok(self.forge_dir(game_version, forge_version)?.join("data"))
    }

    pub fn forge_marker(&self, game_version: &str, forge_version: &str) -> Result<PathBuf> {
        Ok(self
            .forge_dir(game_version, forge_version)?
            .join(".installed"))
    }

    pub fn asset_index(&self, id: &str) -> PathBuf {
        self.root.get(["assets", "indexes", &format!("{id}.json")])
    }

    pub fn asset_object(&self, prefix: &str, hash: &str) -> PathBuf {
        self.root.get(["assets", "objects", prefix, hash])
    }

    pub fn legacy_assets(&self, index_id: &str) -> PathBuf {
        self.root.get(["assets", "virtual", index_id])
    }

    pub fn assets(&self) -> PathBuf {
        self.root.get(["assets"])
    }

    pub fn libraries(&self) -> PathBuf {
        self.root.get(["libraries"])
    }

    pub fn runtimes(&self) -> PathBuf {
        self.root.get(["runtimes"])
    }

    pub fn runtime(&self, component: &str) -> PathBuf {
        self.root.get(["runtimes", component])
    }

    pub fn runtime_manifest(&self, component: &str) -> PathBuf {
        self.root
            .get(["cache", &format!("runtime_{component}.json")])
    }

    pub fn instances(&self) -> PathBuf {
        self.root.get(["instances"])
    }

    pub fn instance_dir(&self, name: &str) -> PathBuf {
        self.root.get(["instances", name])
    }

    pub fn instance_json(&self, name: &str) -> PathBuf {
        self.root.get(["instances", name, "instance.json"])
    }

    pub fn instance_game_dir(&self, name: &str) -> PathBuf {
        self.root.get(["instances", name, ".minecraft"])
    }

    pub fn instance_resources(&self, name: &str) -> PathBuf {
        self.root
            .get(["instances", name, ".minecraft", "resources"])
    }

    pub fn shell_history(&self) -> PathBuf {
        self.root.get(["history"])
    }

    pub fn accounts_file(&self) -> PathBuf {
        self.root.get([".accounts"])
    }

    pub fn login_file(&self) -> PathBuf {
        self.root.get(["login.json"])
    }

    pub fn themes(&self) -> PathBuf {
        self.root.get(["themes"])
    }

    pub fn theme_file(&self) -> PathBuf {
        self.root.get(["theme.json"])
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.get(["config.json"])
    }

    pub fn cache(&self) -> PathBuf {
        self.root.get(["cache"])
    }
}

use std::path::{Path, PathBuf};

use kiri_fs::{FileManager, safe_join, safe_segment};
use kiri_meta::{loader::LoaderKind, side::Side};

use crate::error::Result;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoaderPaths {
    root: FileManager,
}

impl LoaderPaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: FileManager::new(root),
        }
    }

    pub fn root(&self) -> &Path {
        self.root.root()
    }

    pub fn cache(&self) -> PathBuf {
        self.root.get(["cache"])
    }

    pub fn libraries(&self) -> PathBuf {
        self.root.get(["libraries"])
    }

    pub fn safe_library(&self, maven_path: &str) -> Result<PathBuf> {
        Ok(safe_join(&self.libraries(), maven_path)?)
    }

    pub fn version_jar(&self, id: &str) -> PathBuf {
        self.root.get(["versions", id, &format!("{id}.jar")])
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
            LoaderKind::Quilt => {
                self.root
                    .get(["loaders", "quilt", game, &format!("{loader}.json")])
            }
            LoaderKind::NeoForge => {
                self.root
                    .get(["loaders", "neoforge", game, loader, "version.json"])
            }
        })
    }

    pub fn side_profile(
        &self,
        side: Side,
        kind: LoaderKind,
        game_version: &str,
        loader_version: &str,
    ) -> Result<PathBuf> {
        let client = self.loader_profile(kind, game_version, loader_version)?;
        Ok(match side {
            Side::Client => client,
            Side::Server => client.with_file_name(format!("{loader_version}-server.json")),
        })
    }

    pub fn forge_dir(&self, game_version: &str, forge_version: &str) -> Result<PathBuf> {
        self.loader_dir("forge", game_version, forge_version)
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

    pub fn neoforge_dir(&self, game_version: &str, neoforge_version: &str) -> Result<PathBuf> {
        self.loader_dir("neoforge", game_version, neoforge_version)
    }

    pub fn neoforge_installer(
        &self,
        game_version: &str,
        neoforge_version: &str,
    ) -> Result<PathBuf> {
        Ok(self
            .neoforge_dir(game_version, neoforge_version)?
            .join("installer.jar"))
    }

    pub fn neoforge_data_dir(&self, game_version: &str, neoforge_version: &str) -> Result<PathBuf> {
        Ok(self
            .neoforge_dir(game_version, neoforge_version)?
            .join("data"))
    }

    pub fn neoforge_marker(&self, game_version: &str, neoforge_version: &str) -> Result<PathBuf> {
        Ok(self
            .neoforge_dir(game_version, neoforge_version)?
            .join(".installed"))
    }

    fn loader_dir(&self, kind: &str, game_version: &str, loader_version: &str) -> Result<PathBuf> {
        Ok(self.root.get([
            "loaders",
            kind,
            safe_segment(game_version)?,
            safe_segment(loader_version)?,
        ]))
    }
}

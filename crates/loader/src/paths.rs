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

    pub fn server_jar(&self, id: &str) -> PathBuf {
        self.root.get(["versions", id, &format!("{id}-server.jar")])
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
            LoaderKind::Paper => self
                .root
                .get(["loaders", "paper", game, loader, "server.json"]),
        })
    }

    pub fn server_profile(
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
                    .get(["loaders", "fabric", game, &format!("{loader}-server.json")])
            }
            LoaderKind::Quilt => {
                self.root
                    .get(["loaders", "quilt", game, &format!("{loader}-server.json")])
            }
            LoaderKind::Forge => self
                .root
                .get(["loaders", "forge", game, loader, "server.json"]),
            LoaderKind::NeoForge => {
                self.root
                    .get(["loaders", "neoforge", game, loader, "server.json"])
            }
            LoaderKind::Paper => self
                .root
                .get(["loaders", "paper", game, loader, "server.json"]),
        })
    }

    pub fn side_profile(
        &self,
        side: Side,
        kind: LoaderKind,
        game_version: &str,
        loader_version: &str,
    ) -> Result<PathBuf> {
        match side {
            Side::Client => self.loader_profile(kind, game_version, loader_version),
            Side::Server => self.server_profile(kind, game_version, loader_version),
        }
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

    pub fn forge_server_marker(&self, game_version: &str, forge_version: &str) -> Result<PathBuf> {
        Ok(self
            .forge_dir(game_version, forge_version)?
            .join(".installed-server"))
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

    pub fn neoforge_server_marker(
        &self,
        game_version: &str,
        neoforge_version: &str,
    ) -> Result<PathBuf> {
        Ok(self
            .neoforge_dir(game_version, neoforge_version)?
            .join(".installed-server"))
    }

    pub fn paper_dir(&self, game_version: &str, build_version: &str) -> Result<PathBuf> {
        self.loader_dir("paper", game_version, build_version)
    }

    pub fn paper_jar(&self, game_version: &str, build_version: &str) -> Result<PathBuf> {
        Ok(self
            .paper_dir(game_version, build_version)?
            .join("paper.jar"))
    }

    pub fn paper_bundle(&self, game_version: &str, build_version: &str) -> Result<PathBuf> {
        Ok(self.paper_dir(game_version, build_version)?.join("bundle"))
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

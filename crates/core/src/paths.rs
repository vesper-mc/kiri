use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use kiri_fs::FileManager;
use kiri_loader::LoaderPaths;
use kiri_meta::{loader::LoaderKind, side::Side};

use crate::{
    error::{Error, Result},
    instance::InstanceId,
    running::RunId,
};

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
        if let Some(dir) = std::env::var_os("KIRI_DATA_DIR").filter(|dir| !dir.is_empty()) {
            return Ok(Self::new(dir));
        }

        let dirs = ProjectDirs::from("", "", "kiri").ok_or(Error::NoDataDir)?;
        Ok(Self::new(dirs.data_dir()))
    }

    pub fn root(&self) -> &Path {
        self.root.root()
    }

    pub fn loader(&self) -> LoaderPaths {
        LoaderPaths::new(self.root())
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

    pub fn server_jar(&self, id: &str) -> PathBuf {
        self.root.get(["versions", id, &format!("{id}-server.jar")])
    }

    pub fn server_bundle(&self, id: &str) -> PathBuf {
        self.root.get(["versions", id, "server"])
    }

    pub fn natives(&self, id: &str) -> PathBuf {
        self.root.get(["versions", id, "natives"])
    }

    pub fn library(&self, maven_path: &str) -> PathBuf {
        self.root.get(["libraries", maven_path])
    }

    pub fn safe_library(&self, maven_path: &str) -> Result<PathBuf> {
        Ok(kiri_fs::safe_join(&self.libraries(), maven_path)?)
    }

    pub fn loader_profile(
        &self,
        kind: LoaderKind,
        game_version: &str,
        loader_version: &str,
    ) -> Result<PathBuf> {
        Ok(self
            .loader()
            .loader_profile(kind, game_version, loader_version)?)
    }

    pub fn forge_dir(&self, game_version: &str, forge_version: &str) -> Result<PathBuf> {
        Ok(self.loader().forge_dir(game_version, forge_version)?)
    }

    pub fn forge_installer(&self, game_version: &str, forge_version: &str) -> Result<PathBuf> {
        Ok(self.loader().forge_installer(game_version, forge_version)?)
    }

    pub fn forge_data_dir(&self, game_version: &str, forge_version: &str) -> Result<PathBuf> {
        Ok(self.loader().forge_data_dir(game_version, forge_version)?)
    }

    pub fn forge_marker(&self, game_version: &str, forge_version: &str) -> Result<PathBuf> {
        Ok(self.loader().forge_marker(game_version, forge_version)?)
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

    pub fn runtime_lock(&self, component: &str) -> PathBuf {
        self.root
            .get(["runtimes", &format!(".running.{component}")])
    }

    pub fn runtime_index_cache(&self) -> PathBuf {
        self.root.get(["cache", "java_runtime_index.json"])
    }

    pub fn runtime_manifest(&self, component: &str) -> PathBuf {
        self.root
            .get(["cache", &format!("runtime_{component}.json")])
    }

    pub fn instances(&self) -> PathBuf {
        self.root.get(["instances"])
    }

    pub fn instance_dir(&self, id: &InstanceId) -> PathBuf {
        self.root.get(["instances", id.as_str()])
    }

    pub fn instance_running_lock(&self, id: &InstanceId) -> PathBuf {
        self.root.get(["instances", &format!(".running.{id}")])
    }

    pub fn instance_json(&self, id: &InstanceId) -> PathBuf {
        self.root.get(["instances", id.as_str(), "instance.json"])
    }

    pub fn instance_game_dir(&self, id: &InstanceId) -> PathBuf {
        self.root.get(["instances", id.as_str(), ".minecraft"])
    }

    pub fn instance_clients_dir(&self, id: &InstanceId) -> PathBuf {
        self.root.get(["instances", id.as_str(), "clients"])
    }

    pub fn instance_client_dir(&self, id: &InstanceId, client: &str) -> Result<PathBuf> {
        let client = kiri_fs::safe_segment(client)?;
        Ok(self.root.get(["instances", id.as_str(), "clients", client]))
    }

    pub fn instance_client_lock(&self, id: &InstanceId, client: &str) -> Result<PathBuf> {
        let directory = self.instance_client_dir(id, client)?;
        Ok(kiri_fs::with_suffix(&directory, ".lock"))
    }

    pub fn instance_mods_dir(&self, id: &InstanceId) -> PathBuf {
        self.root
            .get(["instances", id.as_str(), ".minecraft", "mods"])
    }

    pub fn instance_mods_json(&self, id: &InstanceId) -> PathBuf {
        self.root.get(["instances", id.as_str(), "mods.json"])
    }

    pub fn instance_plugins_dir(&self, id: &InstanceId) -> PathBuf {
        self.root
            .get(["instances", id.as_str(), ".minecraft", "plugins"])
    }

    pub fn instance_plugins_json(&self, id: &InstanceId) -> PathBuf {
        self.root.get(["instances", id.as_str(), "plugins.json"])
    }

    pub fn instance_saves_dir(&self, id: &InstanceId) -> PathBuf {
        self.root
            .get(["instances", id.as_str(), ".minecraft", "saves"])
    }

    pub fn instance_worlds_dir(&self, id: &InstanceId, side: Side) -> PathBuf {
        match side {
            Side::Client => self.instance_saves_dir(id),
            Side::Server => self.instance_game_dir(id),
        }
    }

    pub fn default_options(&self) -> PathBuf {
        self.root.get(["options.txt"])
    }

    pub fn instance_options(&self, id: &InstanceId) -> PathBuf {
        self.instance_game_dir(id).join("options.txt")
    }

    pub fn instance_servers(&self, id: &InstanceId) -> PathBuf {
        self.instance_game_dir(id).join("servers.dat")
    }

    pub fn instance_server_properties(&self, id: &InstanceId) -> PathBuf {
        self.instance_game_dir(id).join("server.properties")
    }

    pub fn store(&self) -> PathBuf {
        self.root.get(["store"])
    }

    pub fn backups(&self) -> PathBuf {
        self.root.get(["backups"])
    }

    pub fn world_backups_root(&self) -> PathBuf {
        self.root.get(["backups", "worlds"])
    }

    pub fn removed_instance_json(&self, id: &InstanceId) -> PathBuf {
        self.root
            .get(["backups", "worlds", id.as_str(), "removed.json"])
    }

    pub fn instance_world_backups_dir(&self, id: &InstanceId) -> PathBuf {
        self.root.get(["backups", "worlds", id.as_str()])
    }

    pub fn world_backups_dir(&self, id: &InstanceId, world: &str) -> Result<PathBuf> {
        let world = kiri_fs::safe_segment(world)?;
        Ok(self.root.get(["backups", "worlds", id.as_str(), world]))
    }

    pub fn config_backups_dir(&self) -> PathBuf {
        self.root.get(["backups", "configs"])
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

    pub fn headless_agent(&self) -> PathBuf {
        self.root.get(["headless.jar"])
    }

    pub fn cache(&self) -> PathBuf {
        self.root.get(["cache"])
    }

    pub fn runs(&self) -> PathBuf {
        self.root.get(["runs"])
    }

    pub fn run_json(&self, id: &RunId) -> PathBuf {
        self.root.get(["runs", &format!("{id}.json")])
    }

    pub fn run_lock(&self, id: &RunId) -> PathBuf {
        self.root.get(["runs", &format!("{id}.lock")])
    }

    pub fn run_log(&self, id: &RunId) -> PathBuf {
        self.root.get(["runs", &format!("{id}.log")])
    }

    pub fn last_run_logs_dir(&self, instance_id: &InstanceId) -> PathBuf {
        self.root.get(["runs", "last", instance_id.as_str()])
    }

    pub fn last_run_log(&self, instance_id: &InstanceId, client: Option<&str>) -> Result<PathBuf> {
        let dir = self.last_run_logs_dir(instance_id);
        match client {
            None => Ok(dir.join("output.log")),
            Some(client) => {
                let client = kiri_fs::safe_segment(client)?;
                Ok(dir.join("clients").join(format!("{client}.log")))
            }
        }
    }
}

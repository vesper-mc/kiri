use std::{env, ffi::OsString, fs, path::PathBuf};

use kiri_meta::{assets::AssetIndex, version::Version};

use crate::{
    account::Session,
    assets,
    error::{Error, Result},
    event::EventSender,
    fabric::FabricInstaller,
    forge::{self, ForgeInstaller},
    install::Installer,
    instance::Instance,
    java,
    launch::{Launch, LaunchCommand},
    loader::{Loader, LoaderKind},
    paths::Paths,
    profile,
    rules::Environment,
    runtime::RuntimeInstaller,
    time::{StopWatch, truncate_to_millis},
    versions,
};

const LEGACY_RUNTIME_COMPONENT: &str = "jre-legacy";
const LEGACY_JAVA_MAJOR_VERSION: u32 = 8;

pub struct Launcher<'a> {
    client: &'a reqwest::Client,
    paths: &'a Paths,
    events: &'a EventSender,
    java_home: Option<OsString>,
    path: Option<OsString>,
    runtime_index_url: Option<&'a str>,
    fabric_meta_url: Option<&'a str>,
    forge_endpoints: Option<forge::Endpoints>,
}

impl<'a> Launcher<'a> {
    pub fn new(client: &'a reqwest::Client, paths: &'a Paths, events: &'a EventSender) -> Self {
        Self {
            client,
            paths,
            events,
            java_home: env::var_os("JAVA_HOME"),
            path: env::var_os("PATH"),
            runtime_index_url: None,
            fabric_meta_url: None,
            forge_endpoints: None,
        }
    }

    pub fn with_java_search(self, java_home: Option<OsString>, path: Option<OsString>) -> Self {
        Self {
            java_home,
            path,
            ..self
        }
    }

    pub fn with_runtime_index_url(self, runtime_index_url: &'a str) -> Self {
        Self {
            runtime_index_url: Some(runtime_index_url),
            ..self
        }
    }

    pub fn with_fabric_meta_url(self, fabric_meta_url: &'a str) -> Self {
        Self {
            fabric_meta_url: Some(fabric_meta_url),
            ..self
        }
    }

    pub fn with_forge_endpoints(self, forge_endpoints: forge::Endpoints) -> Self {
        Self {
            forge_endpoints: Some(forge_endpoints),
            ..self
        }
    }

    /// Installs everything the instance needs that is missing, then returns the command that starts it.
    /// Without a Java path on the instance, the Mojang runtime is used, or the system Java where Mojang has none.
    pub async fn prepare(&self, instance: &Instance, session: &Session) -> Result<LaunchCommand> {
        let mut stage = StopWatch::new();
        tracing::debug!(
            version = %instance.version,
            loader = %instance.loader.as_ref().map_or_else(|| "none".to_owned(), ToString::to_string),
            "preparing instance {}",
            instance.name,
        );
        let manifest = versions::fetch_manifest(self.client, self.paths).await?;
        let entry = versions::find_entry(&manifest, &instance.version)?;
        let base = Installer::new(self.client, self.paths, self.events)
            .install(entry)
            .await?;
        tracing::debug!(elapsed = ?truncate_to_millis(stage.elapsed()), "installed Minecraft {}", base.id);
        stage.reset();
        let mut java_executable = self.java_executable(instance, &base).await?;
        tracing::debug!(elapsed = ?truncate_to_millis(stage.elapsed()), "using Java at {}", java_executable.display());
        stage.reset();
        let version = match &instance.loader {
            None => base.clone(),
            Some(Loader {
                kind: LoaderKind::Fabric,
                version: loader_version,
            }) => {
                let mut installer = FabricInstaller::new(self.client, self.paths, self.events);
                if let Some(meta_url) = self.fabric_meta_url {
                    installer = installer.with_meta_url(meta_url);
                }

                let loader_profile = installer.install(&base.id, loader_version).await?;
                profile::merge(&base, &loader_profile)
            }
            Some(Loader {
                kind: LoaderKind::Forge,
                version: loader_version,
            }) => {
                let mut installer = ForgeInstaller::new(self.client, self.paths, self.events);
                if let Some(endpoints) = self.forge_endpoints.clone() {
                    installer = installer.with_endpoints(endpoints);
                }

                let loader_profile = installer
                    .install(&base.id, loader_version, &java_executable)
                    .await?;
                profile::merge(&base, &loader_profile)
            }
        };
        tracing::debug!(elapsed = ?truncate_to_millis(stage.elapsed()), "resolved version {}", version.id);
        if version.java_version != base.java_version {
            java_executable = self.java_executable(instance, &version).await?;
            tracing::debug!(
                "loader needs another Java, using {}",
                java_executable.display()
            );
        }
        stage.reset();

        let asset_index = self.ready_asset_index(instance, &version).await?;
        let natives = self.paths.natives(&version.id);
        fs::create_dir_all(&natives).map_err(|source| Error::io(natives, source))?;
        tracing::debug!(elapsed = ?truncate_to_millis(stage.elapsed()), "prepared assets and natives");

        Ok(Launch {
            version: &version,
            asset_index: &asset_index,
            instance,
            session,
            paths: self.paths,
            environment: &Environment::host(),
            java_executable: &java_executable,
        }
        .command())
    }

    async fn ready_asset_index(
        &self,
        instance: &Instance,
        version: &Version,
    ) -> Result<AssetIndex> {
        let file = self.paths.asset_index(&version.asset_index.id);
        let contents = tokio::fs::read(&file)
            .await
            .map_err(|source| Error::io(file, source))?;
        let index: AssetIndex = serde_json::from_slice(&contents)?;
        if !index.map_to_resources {
            return Ok(index);
        }

        let paths = self.paths.clone();
        let directory = paths.instance_resources(&instance.name);
        tokio::task::spawn_blocking(move || {
            assets::lay_out_by_name(&index, &paths, &directory)?;
            Ok(index)
        })
        .await?
    }

    async fn java_executable(&self, instance: &Instance, version: &Version) -> Result<PathBuf> {
        if let Some(java_path) = &instance.java_path {
            return Ok(java_path.clone());
        }

        let (component, major_version) = version.java_version.as_ref().map_or(
            (LEGACY_RUNTIME_COMPONENT, LEGACY_JAVA_MAJOR_VERSION),
            |java| (java.component.as_str(), java.major_version),
        );
        let mut runtime = RuntimeInstaller::new(self.client, self.paths, self.events);
        if let Some(url) = self.runtime_index_url {
            runtime = runtime.with_index_url(url);
        }

        let installed = runtime.install(component).await;
        match installed {
            Err(Error::RuntimeUnavailable { .. }) => java::find(
                self.java_home.as_deref(),
                self.path.as_deref(),
                major_version,
            )
            .await
            .map(|java| java.executable),
            installed => installed,
        }
    }
}

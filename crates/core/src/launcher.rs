use std::{env, ffi::OsString, fs, path::PathBuf};

use kiri_auth::account::Session;
use kiri_loader::{
    fabric::FabricInstaller,
    forge::{self, ForgeInstaller},
    neoforge::{self, NeoForgeInstaller},
    paper::{self, PaperInstaller},
    quilt::QuiltInstaller,
};
use kiri_meta::{
    assets::AssetIndex,
    loader::{Loader, LoaderKind},
    profile::{ServerProfile, VersionProfile},
    rules::Environment,
    side::Side,
    version::Version,
};
use kiri_net::event::EventSender;

use crate::{
    dedicated_server::{self, ServerLaunch, ServerTarget},
    error::{Error, Result},
    install::{
        Installer, assets,
        runtime::{LEGACY_JAVA_MAJOR_VERSION, LEGACY_RUNTIME_COMPONENT, RuntimeInstaller},
        versions,
    },
    instance::Instance,
    launch::{Launch, LaunchCommand, LaunchOptions, headless, java, profile},
    paths::Paths,
    time::{StopWatch, truncate_to_millis},
};

pub struct Launcher<'a> {
    client: &'a reqwest::Client,
    paths: &'a Paths,
    events: &'a EventSender,
    java_home: Option<OsString>,
    path: Option<OsString>,
    java_search_roots: Vec<PathBuf>,
    offline: bool,
    manifest_url: Option<&'a str>,
    runtime_index_url: Option<&'a str>,
    fabric_meta_url: Option<&'a str>,
    forge_endpoints: Option<forge::Endpoints>,
    quilt_meta_url: Option<&'a str>,
    neoforge_endpoints: Option<neoforge::Endpoints>,
    paper_api_url: Option<&'a str>,
}

impl<'a> Launcher<'a> {
    pub fn new(client: &'a reqwest::Client, paths: &'a Paths, events: &'a EventSender) -> Self {
        Self {
            client,
            paths,
            events,
            java_home: env::var_os("JAVA_HOME"),
            path: env::var_os("PATH"),
            java_search_roots: java::system_jvm_roots(),
            offline: false,
            manifest_url: None,
            runtime_index_url: None,
            fabric_meta_url: None,
            forge_endpoints: None,
            quilt_meta_url: None,
            neoforge_endpoints: None,
            paper_api_url: None,
        }
    }

    pub fn with_offline(self, offline: bool) -> Self {
        Self { offline, ..self }
    }

    pub fn with_manifest_url(self, manifest_url: &'a str) -> Self {
        Self {
            manifest_url: Some(manifest_url),
            ..self
        }
    }

    pub fn with_java_search(self, java_home: Option<OsString>, path: Option<OsString>) -> Self {
        Self {
            java_home,
            path,
            java_search_roots: Vec::new(),
            ..self
        }
    }

    pub fn with_java_search_roots(self, java_search_roots: Vec<PathBuf>) -> Self {
        Self {
            java_search_roots,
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

    pub fn with_quilt_meta_url(self, quilt_meta_url: &'a str) -> Self {
        Self {
            quilt_meta_url: Some(quilt_meta_url),
            ..self
        }
    }

    pub fn with_neoforge_endpoints(self, neoforge_endpoints: neoforge::Endpoints) -> Self {
        Self {
            neoforge_endpoints: Some(neoforge_endpoints),
            ..self
        }
    }

    pub fn with_paper_api_url(self, paper_api_url: &'a str) -> Self {
        Self {
            paper_api_url: Some(paper_api_url),
            ..self
        }
    }

    pub async fn prepare(
        &self,
        instance: &Instance,
        session: &Session,
        options: &LaunchOptions,
    ) -> Result<LaunchCommand> {
        if let Some(loader) = &instance.loader {
            dedicated_server::ensure_side_supported(loader.kind, Side::Client)?;
        }

        let mut stage = StopWatch::new();
        tracing::debug!(
            version = %instance.version,
            loader = %instance.loader.as_ref().map_or_else(|| "none".to_owned(), ToString::to_string),
            "preparing instance {}",
            instance.name,
        );
        let (base, offline) = self.prepare_base(&instance.version, Side::Client).await?;
        tracing::debug!(
            elapsed = ?truncate_to_millis(stage.elapsed()),
            offline,
            "prepared Minecraft {}",
            base.id,
        );
        if options.headless.is_some() {
            headless::ensure_supported(&base)?;
            headless::install_agent(&self.paths.headless_agent())?;
        }

        stage.reset();
        let mut java_executable = self.java_executable(instance, &base, offline).await?;
        tracing::debug!(elapsed = ?truncate_to_millis(stage.elapsed()), "using Java at {}", java_executable.display());
        stage.reset();
        let version = self
            .prepare_loader(&base, instance.loader.as_ref(), &java_executable, offline)
            .await?;
        tracing::debug!(elapsed = ?truncate_to_millis(stage.elapsed()), "resolved version {}", version.id);
        if version.java_version != base.java_version {
            java_executable = self.java_executable(instance, &version, offline).await?;
            tracing::debug!(
                "loader needs another Java, using {}",
                java_executable.display()
            );
        }

        stage.reset();

        let asset_index = self
            .ready_asset_index(&version, options.resources(instance, self.paths))
            .await?;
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
            options,
        }
        .command())
    }

    pub async fn prepare_server(
        &self,
        instance: &Instance,
        options: &LaunchOptions,
    ) -> Result<LaunchCommand> {
        if let Some(loader) = &instance.loader {
            dedicated_server::ensure_side_supported(loader.kind, Side::Server)?;
        }

        let (version, offline) = self.prepare_base(&instance.version, Side::Server).await?;
        let mut java_executable = self.java_executable(instance, &version, offline).await?;
        let environment = Environment::host();
        match &instance.loader {
            None => ServerLaunch {
                version: &version,
                target: ServerTarget::Vanilla,
                instance,
                paths: self.paths,
                environment: &environment,
                java_executable: &java_executable,
                options,
            }
            .command(),
            Some(loader) if matches!(loader.kind, LoaderKind::Fabric | LoaderKind::Quilt) => {
                let profile = self
                    .loader_profile(&version.id, loader, Side::Server, &java_executable, offline)
                    .await?;
                ServerLaunch {
                    version: &version,
                    target: ServerTarget::Loader(&profile),
                    instance,
                    paths: self.paths,
                    environment: &environment,
                    java_executable: &java_executable,
                    options,
                }
                .command()
            }
            Some(loader) => {
                let profile = self
                    .server_profile(&version.id, loader, &java_executable, offline)
                    .await?;
                if profile.java_version.is_some() && profile.java_version != version.java_version {
                    let target_version = Version {
                        java_version: profile.java_version.clone(),
                        ..version.clone()
                    };
                    java_executable = self
                        .java_executable(instance, &target_version, offline)
                        .await?;
                }

                ServerLaunch {
                    version: &version,
                    target: ServerTarget::Profile(&profile),
                    instance,
                    paths: self.paths,
                    environment: &environment,
                    java_executable: &java_executable,
                    options,
                }
                .command()
            }
        }
    }

    async fn ready_asset_index(&self, version: &Version, resources: PathBuf) -> Result<AssetIndex> {
        let file = self.paths.asset_index(&version.asset_index.id);
        let contents = tokio::fs::read(&file)
            .await
            .map_err(|source| Error::io(file, source))?;
        let index: AssetIndex = serde_json::from_slice(&contents)?;
        if !index.map_to_resources {
            return Ok(index);
        }

        let paths = self.paths.clone();
        tokio::task::spawn_blocking(move || {
            assets::lay_out_by_name(&index, &paths, &resources)?;
            Ok(index)
        })
        .await?
    }

    async fn prepare_base(&self, version_id: &str, side: Side) -> Result<(Version, bool)> {
        let installer = Installer::new(self.client, self.paths, self.events).with_side(side);
        if self.offline {
            let base = installer.verify_installed(version_id).await?;
            return Ok((base, true));
        }

        let manifest = match self.manifest_url {
            Some(url) => versions::fetch_manifest_from(self.client, self.paths, url).await,
            None => versions::fetch_manifest(self.client, self.paths).await,
        };
        match manifest {
            Ok(manifest) => {
                let entry = versions::find_entry(&manifest, version_id)?;
                let base = installer.install(entry).await?;
                Ok((base, false))
            }
            Err(error @ Error::Net(kiri_net::Error::Http { .. }))
                if self.paths.version_json(version_id).is_file() =>
            {
                tracing::warn!(
                    %error,
                    "could not fetch version manifest; launching {version_id} from local files"
                );
                let base = installer.verify_installed(version_id).await?;
                Ok((base, true))
            }
            Err(error) => Err(error),
        }
    }

    async fn prepare_loader(
        &self,
        base: &Version,
        loader: Option<&Loader>,
        java_executable: &std::path::Path,
        offline: bool,
    ) -> Result<Version> {
        let Some(loader) = loader else {
            return Ok(base.clone());
        };
        let loader_profile = self
            .loader_profile(&base.id, loader, Side::Client, java_executable, offline)
            .await?;
        Ok(profile::merge(base, &loader_profile))
    }

    async fn loader_profile(
        &self,
        game_version: &str,
        loader: &Loader,
        side: Side,
        java_executable: &std::path::Path,
        offline: bool,
    ) -> Result<VersionProfile> {
        let loader_paths = self.paths.loader();
        let load_installed = || {
            kiri_loader::load_installed(
                &loader_paths,
                self.events,
                side,
                loader.kind,
                game_version,
                &loader.version,
            )
        };
        if offline {
            return Ok(load_installed().await?);
        }

        let result = match loader.kind {
            LoaderKind::Fabric => {
                let mut installer =
                    FabricInstaller::new(self.client, &loader_paths, self.events).with_side(side);
                if let Some(meta_url) = self.fabric_meta_url {
                    installer = installer.with_meta_url(meta_url);
                }

                installer
                    .install(game_version, &loader.version)
                    .await
                    .map_err(Error::from)
            }
            LoaderKind::Forge => {
                let mut installer = ForgeInstaller::new(self.client, &loader_paths, self.events);
                if let Some(endpoints) = self.forge_endpoints.clone() {
                    installer = installer.with_endpoints(endpoints);
                }

                installer
                    .install(game_version, &loader.version, java_executable)
                    .await
                    .map_err(Error::from)
            }
            LoaderKind::Quilt => {
                let mut installer =
                    QuiltInstaller::new(self.client, &loader_paths, self.events).with_side(side);
                if let Some(meta_url) = self.quilt_meta_url {
                    installer = installer.with_meta_url(meta_url);
                }

                installer
                    .install(game_version, &loader.version)
                    .await
                    .map_err(Error::from)
            }
            LoaderKind::NeoForge => {
                let mut installer = NeoForgeInstaller::new(self.client, &loader_paths, self.events);
                if let Some(endpoints) = self.neoforge_endpoints.clone() {
                    installer = installer.with_endpoints(endpoints);
                }

                installer
                    .install(game_version, &loader.version, java_executable)
                    .await
                    .map_err(Error::from)
            }
            LoaderKind::Paper => Err(Error::ServerOnlyLoader {
                loader: LoaderKind::Paper,
            }),
        };
        match result {
            Err(error @ Error::Loader(kiri_loader::Error::Net(kiri_net::Error::Http { .. })))
                if matches!(loader.kind, LoaderKind::Forge | LoaderKind::NeoForge)
                    && loader_paths
                        .loader_profile(loader.kind, game_version, &loader.version)?
                        .is_file() =>
            {
                tracing::warn!(
                    %error,
                    "could not reach {} server; launching from local profile",
                    loader.kind,
                );
                Ok(load_installed().await?)
            }
            result => result,
        }
    }

    async fn server_profile(
        &self,
        game_version: &str,
        loader: &Loader,
        java_executable: &std::path::Path,
        offline: bool,
    ) -> Result<ServerProfile> {
        let loader_paths = self.paths.loader();
        let load_installed = || async {
            let profile = kiri_loader::load_installed_server(
                &loader_paths,
                self.events,
                loader.kind,
                game_version,
                &loader.version,
            )
            .await?;
            if loader.kind == LoaderKind::Paper {
                let jar = loader_paths.paper_jar(game_version, &loader.version)?;
                let bundle = loader_paths.paper_bundle(game_version, &loader.version)?;
                let game = game_version.to_owned();
                let paths = loader_paths.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    paper::seed_vanilla_cache(&paths, &game, &jar, &bundle);
                })
                .await;
            }

            Ok::<_, Error>(profile)
        };
        if offline {
            return load_installed().await;
        }

        let result = match loader.kind {
            LoaderKind::Forge => {
                let mut installer = ForgeInstaller::new(self.client, &loader_paths, self.events);
                if let Some(endpoints) = self.forge_endpoints.clone() {
                    installer = installer.with_endpoints(endpoints);
                }

                installer
                    .install_server(game_version, &loader.version, java_executable)
                    .await
                    .map_err(Error::from)
            }
            LoaderKind::NeoForge => {
                let mut installer = NeoForgeInstaller::new(self.client, &loader_paths, self.events);
                if let Some(endpoints) = self.neoforge_endpoints.clone() {
                    installer = installer.with_endpoints(endpoints);
                }

                installer
                    .install_server(game_version, &loader.version, java_executable)
                    .await
                    .map_err(Error::from)
            }
            LoaderKind::Paper => {
                let mut installer = PaperInstaller::new(self.client, &loader_paths, self.events);
                if let Some(api_url) = self.paper_api_url {
                    installer = installer.with_api_url(api_url);
                }

                installer
                    .install(game_version, &loader.version)
                    .await
                    .map_err(Error::from)
            }
            LoaderKind::Fabric | LoaderKind::Quilt => {
                unreachable!("fabric and quilt servers use VersionProfile")
            }
        };
        match result {
            Err(error @ Error::Loader(kiri_loader::Error::Net(kiri_net::Error::Http { .. })))
                if loader_paths
                    .server_profile(loader.kind, game_version, &loader.version)?
                    .is_file() =>
            {
                tracing::warn!(
                    %error,
                    "could not reach {} server; launching from local profile",
                    loader.kind,
                );
                load_installed().await
            }
            result => result,
        }
    }

    async fn java_executable(
        &self,
        instance: &Instance,
        version: &Version,
        offline: bool,
    ) -> Result<PathBuf> {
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

        if offline {
            if let Some(java) = runtime.find_installed(component)? {
                return Ok(java);
            }

            return java::find_in(
                self.java_home.as_deref(),
                self.path.as_deref(),
                &self.java_search_roots,
                major_version,
            )
            .await
            .map(|java| java.executable);
        }

        let installed = runtime.install(component).await;
        match installed {
            Err(Error::RuntimeUnavailable { .. }) => java::find_in(
                self.java_home.as_deref(),
                self.path.as_deref(),
                &self.java_search_roots,
                major_version,
            )
            .await
            .map(|java| java.executable),
            Err(error @ Error::Net(kiri_net::Error::Http { .. })) => {
                tracing::warn!(
                    %error,
                    "could not fetch Java runtime {component}; looking for a local Java"
                );
                if let Some(java) = runtime.find_installed(component)? {
                    return Ok(java);
                }

                java::find_in(
                    self.java_home.as_deref(),
                    self.path.as_deref(),
                    &self.java_search_roots,
                    major_version,
                )
                .await
                .map(|java| java.executable)
            }
            installed => installed,
        }
    }
}

pub fn java_executable_of(instance: &Instance, command: &LaunchCommand) -> PathBuf {
    if instance.wrapper_command.is_empty() {
        return command.executable.clone();
    }

    command
        .arguments
        .get(instance.wrapper_command.len() - 1)
        .map_or_else(|| command.executable.clone(), PathBuf::from)
}

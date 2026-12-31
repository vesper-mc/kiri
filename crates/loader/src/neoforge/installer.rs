use std::{borrow::Cow, fs, path::Path};

use kiri_meta::{
    forge::InstallProfile,
    loader::LoaderKind,
    profile::{ServerProfile, VersionProfile},
    rules::Environment,
};
use kiri_net::{
    download::{Download, download_file},
    event::EventSender,
};

use crate::{
    error::{Error, Result},
    forge::installer::{
        ModernInstallTarget, ModernServerInstallTarget, has_valid_zip, install_modern,
        install_modern_server, read_install_profile,
    },
    paths::LoaderPaths,
};

use super::versions::{Endpoints, fetch_versions_from, resolve_version};

pub struct NeoForgeInstaller<'a> {
    client: &'a reqwest::Client,
    paths: &'a LoaderPaths,
    events: &'a EventSender,
    environment: Environment<'static>,
    endpoints: Endpoints,
}

impl<'a> NeoForgeInstaller<'a> {
    pub fn new(
        client: &'a reqwest::Client,
        paths: &'a LoaderPaths,
        events: &'a EventSender,
    ) -> Self {
        Self {
            client,
            paths,
            events,
            environment: Environment::host(),
            endpoints: Endpoints::production(),
        }
    }

    pub fn with_endpoints(self, endpoints: Endpoints) -> Self {
        Self { endpoints, ..self }
    }

    pub async fn install(
        &self,
        game_version: &str,
        neoforge_version: &str,
        java_executable: &Path,
    ) -> Result<VersionProfile> {
        let installer_path = self
            .paths
            .neoforge_installer(game_version, neoforge_version)?;
        let profile_path =
            self.paths
                .loader_profile(LoaderKind::NeoForge, game_version, neoforge_version)?;
        self.ensure_installer_jar(game_version, neoforge_version, &installer_path)
            .await?;

        let installer_bytes = installer_path.clone();
        let install_profile =
            tokio::task::spawn_blocking(move || read_install_profile(&installer_bytes, "NeoForge"))
                .await??;
        match install_profile {
            InstallProfile::Legacy(_) => Err(Error::Installer {
                loader: "NeoForge",
                detail: "legacy install profiles are not supported".to_owned(),
            }),
            InstallProfile::Modern(modern) => {
                let data_dir = self
                    .paths
                    .neoforge_data_dir(game_version, neoforge_version)?;
                let marker_path = self.paths.neoforge_marker(game_version, neoforge_version)?;
                install_modern(
                    self.client,
                    self.paths,
                    self.events,
                    &self.environment,
                    &modern,
                    ModernInstallTarget {
                        loader: "NeoForge",
                        game_version,
                        installer_path: &installer_path,
                        profile_path: &profile_path,
                        data_dir: &data_dir,
                        marker_path: &marker_path,
                        java_executable,
                    },
                )
                .await
            }
        }
    }

    pub async fn install_server(
        &self,
        game_version: &str,
        neoforge_version: &str,
        java_executable: &Path,
    ) -> Result<ServerProfile> {
        let installer_path = self
            .paths
            .neoforge_installer(game_version, neoforge_version)?;
        let profile_path =
            self.paths
                .server_profile(LoaderKind::NeoForge, game_version, neoforge_version)?;
        self.ensure_installer_jar(game_version, neoforge_version, &installer_path)
            .await?;

        let installer_bytes = installer_path.clone();
        let install_profile =
            tokio::task::spawn_blocking(move || read_install_profile(&installer_bytes, "NeoForge"))
                .await??;
        match install_profile {
            InstallProfile::Legacy(_) => Err(Error::Installer {
                loader: "NeoForge",
                detail: "legacy install profiles are not supported".to_owned(),
            }),
            InstallProfile::Modern(modern) => {
                let data_dir = self
                    .paths
                    .neoforge_data_dir(game_version, neoforge_version)?;
                let marker_path = self
                    .paths
                    .neoforge_server_marker(game_version, neoforge_version)?;
                install_modern_server(
                    self.client,
                    self.paths,
                    self.events,
                    &self.environment,
                    &modern,
                    ModernServerInstallTarget {
                        loader: "NeoForge",
                        game_version,
                        default_server_dir: Some(format!(
                            "net/neoforged/neoforge/{neoforge_version}"
                        )),
                        installer_path: &installer_path,
                        profile_path: &profile_path,
                        data_dir: &data_dir,
                        marker_path: &marker_path,
                        java_executable,
                    },
                )
                .await
            }
        }
    }

    async fn ensure_installer_jar(
        &self,
        game_version: &str,
        neoforge_version: &str,
        installer_path: &Path,
    ) -> Result<()> {
        if has_valid_zip(installer_path).await {
            return Ok(());
        }

        let _ = fs::remove_file(installer_path);

        let versions =
            fetch_versions_from(self.client, self.paths, &self.endpoints, game_version).await?;
        let resolved = resolve_version(&versions, Some(neoforge_version), game_version)?;
        let version = &resolved.version;
        let url = format!(
            "{}/net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar",
            self.endpoints.maven_base.trim_end_matches('/')
        );
        download_file(
            self.client,
            &Download {
                url: Cow::Owned(url),
                path: installer_path.to_path_buf(),
                sha1: None,
                size: None,
            },
            self.events,
        )
        .await?;
        Ok(())
    }
}

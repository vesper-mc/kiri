use std::{
    env,
    path::{Path, PathBuf},
};

use kiri_core::{
    Error as CoreError, dedicated_server,
    game_lock::hold_runtimes,
    install::{Installer, runtime::RuntimeInstaller, versions},
    java::{LEGACY_JAVA_MAJOR_VERSION, LEGACY_RUNTIME_COMPONENT},
    launch::java,
    manifest::LoaderSpec,
};
use kiri_fs::FileLock;
use kiri_loader::{
    fabric::FabricInstaller, forge::ForgeInstaller, neoforge::NeoForgeInstaller,
    paper::PaperInstaller, quilt::QuiltInstaller, version,
};
use kiri_meta::{
    loader::{Loader, LoaderKind},
    side::Side,
    version::Version,
};

use crate::{App, error::Result, progress::Progress};

#[derive(Clone, Copy, Debug)]
pub struct Platform<'a> {
    pub game: &'a Version,
    pub side: Side,
    pub java_path: Option<&'a Path>,
}

impl App<'_> {
    pub async fn verify_version(&self, version: &str) -> Result<()> {
        let manifest = versions::fetch_manifest(self.client, self.paths).await?;
        versions::find_entry(&manifest, version)?;
        Ok(())
    }

    pub async fn install_version(&self, version: &str, side: Side) -> Result<Version> {
        let manifest = versions::fetch_manifest(self.client, self.paths).await?;
        let entry = versions::find_entry(&manifest, version)?;
        let installed = self
            .download(async |events| {
                Ok(Installer::new(self.client, self.paths, events)
                    .with_side(side)
                    .install(entry)
                    .await?)
            })
            .await?;
        self.report(Progress::Installed {
            name: version.to_owned(),
        });
        Ok(installed)
    }

    pub async fn install_loader(
        &self,
        wanted: &LoaderSpec,
        platform: Platform<'_>,
    ) -> Result<Loader> {
        let Platform { game, side, .. } = platform;
        let game_version = game.id.as_str();
        let kind = wanted.kind;
        dedicated_server::ensure_side_supported(kind, side)?;
        let paths = self.paths.loader();
        let requested = wanted.version.as_deref();
        let version = version::resolve(self.client, &paths, kind, requested, game_version).await?;
        match kind {
            LoaderKind::Fabric => {
                self.download(async |events| {
                    FabricInstaller::new(self.client, &paths, events)
                        .with_side(side)
                        .install(game_version, &version)
                        .await?;
                    Ok(())
                })
                .await?;
            }
            LoaderKind::Quilt => {
                self.download(async |events| {
                    QuiltInstaller::new(self.client, &paths, events)
                        .with_side(side)
                        .install(game_version, &version)
                        .await?;
                    Ok(())
                })
                .await?;
            }
            LoaderKind::Forge => {
                let _runtimes = self.hold_runtimes().await?;
                let java = self.find_java(platform).await?;
                self.download(async |events| {
                    let installer = ForgeInstaller::new(self.client, &paths, events);
                    if side.is_server() {
                        installer
                            .install_server(game_version, &version, &java)
                            .await?;
                    } else {
                        installer.install(game_version, &version, &java).await?;
                    }

                    Ok(())
                })
                .await?;
            }
            LoaderKind::NeoForge => {
                let _runtimes = self.hold_runtimes().await?;
                let java = self.find_java(platform).await?;
                self.download(async |events| {
                    let installer = NeoForgeInstaller::new(self.client, &paths, events);
                    if side.is_server() {
                        installer
                            .install_server(game_version, &version, &java)
                            .await?;
                    } else {
                        installer.install(game_version, &version, &java).await?;
                    }

                    Ok(())
                })
                .await?;
            }
            LoaderKind::Paper => {
                self.download(async |events| {
                    PaperInstaller::new(self.client, &paths, events)
                        .install(game_version, &version)
                        .await?;
                    Ok(())
                })
                .await?;
            }
        }

        let loader = Loader { kind, version };
        self.report(Progress::Installed {
            name: format!("{loader} for {game_version}"),
        });
        Ok(loader)
    }

    async fn hold_runtimes(&self) -> Result<FileLock> {
        let paths = self.paths.clone();
        Ok(tokio::task::spawn_blocking(move || hold_runtimes(&paths)).await??)
    }

    async fn find_java(&self, platform: Platform<'_>) -> Result<PathBuf> {
        if let Some(path) = platform.java_path {
            return Ok(path.to_path_buf());
        }

        let (component, major_version) = platform.game.java_version.as_ref().map_or(
            (LEGACY_RUNTIME_COMPONENT, LEGACY_JAVA_MAJOR_VERSION),
            |java| (java.component.as_str(), java.major_version),
        );
        let installed = self
            .download(async |events| {
                Ok(RuntimeInstaller::new(self.client, self.paths, events)
                    .install(component)
                    .await)
            })
            .await?;
        match installed {
            Err(CoreError::RuntimeUnavailable { .. }) => {
                let found = java::find_in(
                    env::var_os("JAVA_HOME").as_deref(),
                    env::var_os("PATH").as_deref(),
                    &java::system_jvm_roots(),
                    major_version,
                )
                .await?;
                Ok(found.executable)
            }
            installed => Ok(installed?),
        }
    }
}

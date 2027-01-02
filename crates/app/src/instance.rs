use kiri_core::{
    Error as CoreError, dedicated_server,
    install::versions,
    instance::Instance,
    manifest::LoaderSpec,
    other_launcher::ForeignInstance,
    registry::instance::{InstanceRegistry, validate_name},
};
use kiri_meta::side::Side;
use kiri_registry::PersistedRegistry;

use crate::{App, error::Result, install::Platform};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewInstance {
    pub name: String,
    pub version: String,
    pub loader: Option<LoaderSpec>,
    pub side: Side,
}

impl App<'_> {
    /// Installs first so failures leave no instance behind.
    pub async fn create_instance(
        &self,
        registry: &mut InstanceRegistry,
        new: &NewInstance,
    ) -> Result<Instance> {
        let game = self.install_version(&new.version, new.side).await?;
        let platform = Platform {
            game: &game,
            side: new.side,
            java_path: None,
        };
        let loader = match &new.loader {
            Some(wanted) => Some(self.install_loader(wanted, platform).await?),
            None => None,
        };
        let instance = Instance {
            loader,
            side: new.side,
            ..Instance::new(&new.name, &new.version)
        };
        registry.add(instance.clone())?;
        Ok(instance)
    }

    pub async fn change_version(
        &self,
        registry: &mut InstanceRegistry,
        name: &str,
        version: &str,
    ) -> Result<()> {
        let existing = find(registry, name)?.clone();
        let game = self.install_version(version, existing.side).await?;
        let platform = Platform {
            game: &game,
            side: existing.side,
            java_path: existing.java_path.as_deref(),
        };
        let loader = match &existing.loader {
            Some(current) => {
                let wanted = LoaderSpec::unpinned(current.kind);
                Some(self.install_loader(&wanted, platform).await?)
            }
            None => None,
        };
        Ok(registry.update(&existing.name, |instance| {
            version.clone_into(&mut instance.version);
            instance.loader = loader;
        })?)
    }

    pub async fn change_loader(
        &self,
        registry: &mut InstanceRegistry,
        name: &str,
        wanted: Option<&LoaderSpec>,
    ) -> Result<()> {
        let existing = find(registry, name)?.clone();
        let loader = match wanted {
            Some(wanted) => {
                dedicated_server::ensure_side_supported(wanted.kind, existing.side)?;
                let game = self
                    .install_version(&existing.version, existing.side)
                    .await?;
                let platform = Platform {
                    game: &game,
                    side: existing.side,
                    java_path: existing.java_path.as_deref(),
                };
                Some(self.install_loader(wanted, platform).await?)
            }
            None => None,
        };
        Ok(registry.update(&existing.name, |instance| instance.loader = loader)?)
    }

    /// Copies the game directory and leaves the other launcher unchanged.
    pub async fn import_foreign(
        &self,
        mut registry: InstanceRegistry,
        foreign: ForeignInstance,
        name: String,
    ) -> Result<Instance> {
        validate_name(&name)?;
        let manifest = versions::fetch_manifest(self.client, self.paths).await?;
        let version = match foreign.version.as_str() {
            "latest-release" => manifest.latest.release,
            "latest-snapshot" => manifest.latest.snapshot,
            version => versions::find_entry(&manifest, version)?.id.clone(),
        };
        let instance = Instance {
            loader: foreign.loader,
            jvm_args: foreign.jvm_args,
            max_memory_mib: foreign.max_memory_mib,
            ..Instance::new(name, version)
        };
        let imported = tokio::task::spawn_blocking(move || {
            registry.add_with_game_dir(instance, &foreign.game_dir)
        })
        .await??;
        Ok(imported)
    }
}

pub(crate) fn find<'r>(registry: &'r InstanceRegistry, name: &str) -> Result<&'r Instance> {
    registry.entries().get(name).ok_or_else(|| {
        CoreError::NotFound {
            what: "instance",
            name: name.to_owned(),
        }
        .into()
    })
}

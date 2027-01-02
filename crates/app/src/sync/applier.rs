use kiri_core::{
    install::Installer,
    instance::Instance,
    manifest::{
        LoaderSpec,
        reconcile::{apply_files, apply_options, apply_servers, apply_settings, new_instance},
    },
    registry::instance::InstanceRegistry,
};
use kiri_registry::PersistedRegistry;
use tokio::sync::mpsc::unbounded_channel;

use crate::{
    App, content::content_files, error::Result, install::Platform, instance::find,
    sync::InstanceSync,
};

impl App<'_> {
    pub(super) async fn apply_instance_sync(
        &self,
        registry: &mut InstanceRegistry,
        planned: &InstanceSync,
        offline: bool,
    ) -> Result<()> {
        if !offline {
            self.ensure_platform_installed(planned).await?;
        }

        let instance = match &planned.existing {
            None => {
                let created = new_instance(&planned.declared, planned.loader.clone());
                registry.add(created.clone())?;
                created
            }
            Some(existing) => {
                if planned.instance_plan.has_changes() {
                    registry.update(&existing.name, |instance| {
                        apply_settings(instance, &planned.declared, planned.loader.clone());
                    })?;
                }

                find(registry, &existing.name)?.clone()
            }
        };
        let applied = self.apply_contents(&instance, planned).await;
        if applied.is_err() && planned.existing.is_none() {
            let _ = registry.remove(&instance.name);
        }

        applied
    }

    async fn apply_contents(&self, instance: &Instance, planned: &InstanceSync) -> Result<()> {
        let InstanceSync {
            declared,
            files_plan,
            content_plans,
            ..
        } = planned;
        let paths = self.paths;
        if files_plan.has_changes() {
            apply_files(&paths.instance_game_dir(&instance.id), files_plan)?;
        }

        if !declared.options.is_empty() {
            apply_options(paths, &instance.id, instance.side, &declared.options)?;
        }

        if !declared.servers.is_empty() {
            apply_servers(paths, &instance.id, &declared.servers)?;
        }

        for content in content_plans {
            if !content.plan.has_changes() {
                continue;
            }

            let files = content_files(paths, &instance.id, instance.side, &content.place)?;
            self.download(async |events| {
                self.mod_manager(files, events)
                    .apply_sync(&content.plan)
                    .await?;
                Ok(())
            })
            .await?;
        }

        Ok(())
    }

    async fn ensure_platform_installed(&self, planned: &InstanceSync) -> Result<()> {
        let InstanceSync {
            declared, existing, ..
        } = planned;
        let (events, _receiver) = unbounded_channel();
        let version_changed = existing
            .as_ref()
            .is_none_or(|instance| instance.version != declared.version);
        let installed = Installer::new(self.client, self.paths, &events)
            .with_side(declared.side)
            .verify_installed(&declared.version)
            .await;
        let game = match installed {
            Ok(game) if !version_changed => game,
            _ => {
                self.install_version(&declared.version, declared.side)
                    .await?
            }
        };
        let Some(loader) = &planned.loader else {
            return Ok(());
        };
        let loader_changed = existing
            .as_ref()
            .is_none_or(|instance| instance.loader.as_ref() != Some(loader));
        if version_changed
            || loader_changed
            || self
                .verify_loader(declared.side, &declared.version, loader)
                .await
                .is_err()
        {
            let platform = Platform {
                game: &game,
                side: declared.side,
                java_path: declared.java.as_deref(),
            };
            self.install_loader(&LoaderSpec::from_loader(loader, true), platform)
                .await?;
        }

        Ok(())
    }
}

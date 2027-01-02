use kiri_core::{
    Error as CoreError, dedicated_server,
    game_lock::require_stopped,
    instance::Instance,
    manifest::LoaderSpec,
    registry::instance::{InstanceRegistry, validate_name},
};
use kiri_mods::{
    content::ContentKind,
    migrate::{IncompatibleAction, MigrationOutcome, MigrationPlan},
};
use kiri_registry::PersistedRegistry;
use tokio::sync::mpsc::unbounded_channel;

use crate::{
    App,
    content::{ContentPlace, content_files, content_places},
    error::Result,
    install::Platform,
    instance::find,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationTarget {
    pub version: String,
    pub loader: Option<LoaderSpec>,
    /// `None` changes the instance itself.
    pub copy_name: Option<String>,
    pub remove_incompatible: bool,
}

#[derive(Clone, Debug)]
pub struct InstanceMigration {
    pub source: Instance,
    pub target: MigrationTarget,
    pub content: Vec<ContentMigration>,
}

#[derive(Clone, Debug)]
pub struct ContentMigration {
    pub place: ContentPlace,
    pub plan: MigrationPlan,
    pub incompatible_action: IncompatibleAction,
}

#[derive(Clone, Debug)]
pub struct MigratedInstance {
    pub instance: Instance,
    /// In the order of `InstanceMigration::content`.
    pub outcomes: Vec<MigrationOutcome>,
}

impl App<'_> {
    pub async fn plan_migration(
        &self,
        registry: &InstanceRegistry,
        name: &str,
        target: MigrationTarget,
    ) -> Result<InstanceMigration> {
        let source = find(registry, name)?.clone();
        if let Some(copy_name) = &target.copy_name {
            validate_name(copy_name)?;
            if registry.entries().get(copy_name).is_some() {
                return Err(CoreError::AlreadyExists {
                    what: "instance",
                    name: copy_name.clone(),
                }
                .into());
            }
        }

        if let Some(loader) = &target.loader {
            dedicated_server::ensure_side_supported(loader.kind, source.side)?;
        }

        self.verify_version(&target.version).await?;
        let content = self.plan_content_migrations(&source, &target).await?;
        Ok(InstanceMigration {
            source,
            target,
            content,
        })
    }

    pub async fn apply_migration(
        &self,
        mut registry: InstanceRegistry,
        migration: &InstanceMigration,
    ) -> Result<MigratedInstance> {
        let InstanceMigration {
            source,
            target,
            content,
        } = migration;
        let stopped = require_stopped(self.paths, source)?;
        let _stopped = target.copy_name.is_none().then_some(stopped);
        let game = self.install_version(&target.version, source.side).await?;
        let platform = Platform {
            game: &game,
            side: source.side,
            java_path: source.java_path.as_deref(),
        };
        let loader = match &target.loader {
            Some(wanted) => Some(self.install_loader(wanted, platform).await?),
            None => None,
        };
        let mut migrated = source.clone();
        if let Some(copy_name) = target.copy_name.clone() {
            let source_name = source.name.clone();
            (registry, migrated) = tokio::task::spawn_blocking(move || {
                let copy = registry.duplicate(&source_name, &copy_name)?;
                Ok::<_, CoreError>((registry, copy))
            })
            .await??;
        }

        let changed = async {
            let outcomes = self.migrate_contents(&migrated, content).await?;
            registry.update(&migrated.name, |instance| {
                target.version.clone_into(&mut instance.version);
                instance.loader.clone_from(&loader);
            })?;
            Ok(outcomes)
        }
        .await;
        match changed {
            Ok(outcomes) => Ok(MigratedInstance {
                instance: find(&registry, &migrated.name)?.clone(),
                outcomes,
            }),
            Err(error) => {
                if target.copy_name.is_some() {
                    let _ = registry.remove(&migrated.name);
                }

                Err(error)
            }
        }
    }

    async fn plan_content_migrations(
        &self,
        source: &Instance,
        target: &MigrationTarget,
    ) -> Result<Vec<ContentMigration>> {
        let loader = target.loader.as_ref().map(|loader| loader.kind);
        let (events, _receiver) = unbounded_channel();
        let mut migrations = Vec::new();
        for place in content_places(self.paths, &source.id, source.side)? {
            let files = content_files(self.paths, &source.id, source.side, &place)?;
            let plan = self
                .mod_manager(files, &events)
                .plan_migration(&target.version, loader)
                .await?;
            if plan.is_empty() {
                continue;
            }

            let incompatible_action = match place.kind {
                ContentKind::Mod | ContentKind::Plugin if target.remove_incompatible => {
                    IncompatibleAction::Remove
                }
                ContentKind::Mod | ContentKind::Plugin => IncompatibleAction::Disable,
                _ => IncompatibleAction::Keep,
            };
            migrations.push(ContentMigration {
                place,
                plan,
                incompatible_action,
            });
        }

        Ok(migrations)
    }

    async fn migrate_contents(
        &self,
        instance: &Instance,
        content: &[ContentMigration],
    ) -> Result<Vec<MigrationOutcome>> {
        let mut outcomes = Vec::with_capacity(content.len());
        for migration in content {
            let files = content_files(self.paths, &instance.id, instance.side, &migration.place)?;
            let outcome = self
                .download(async |events| {
                    Ok(self
                        .mod_manager(files, events)
                        .apply_migration(&migration.plan, migration.incompatible_action)
                        .await?)
                })
                .await?;
            outcomes.push(outcome);
        }

        Ok(outcomes)
    }
}

use std::{collections::BTreeMap, path::Path};

use kiri_core::{
    Error as CoreError,
    install::Installer,
    instance::{Instance, InstanceId},
    manifest::{
        ContentSource, ContentSpec, InstanceManifest,
        reconcile::{FilesSyncPlan, plan_files, plan_instance, plan_options, plan_servers},
        resolve_relative,
    },
    paths::Paths,
    world,
};
use kiri_loader::{load_installed, load_installed_server, version};
use kiri_meta::{
    loader::{Loader, LoaderKind},
    side::Side,
};
use kiri_mods::{
    content::{ContentFiles, ContentKind},
    manifest::ModManifest,
    store::Store,
    sync::{DesiredContent, DesiredSource, SyncOptions},
};
use tokio::sync::mpsc::unbounded_channel;

use crate::{
    App,
    content::{ContentPlace, content_files},
    error::{Error, Result},
    sync::{ContentSync, InstanceSync, SyncRequest},
};

struct ContentTarget<'a> {
    base_dir: &'a Path,
    declared: &'a InstanceManifest,
    existing: Option<&'a Instance>,
    loader: Option<LoaderKind>,
    files_plan: &'a FilesSyncPlan,
    options: SyncOptions,
}

impl ContentTarget<'_> {
    fn creates_world(&self, world: &str) -> bool {
        self.files_plan.creates_world(self.declared.side, world)
    }
}

impl App<'_> {
    pub(super) async fn plan_instance_sync(
        &self,
        request: &SyncRequest<'_>,
        declared: &InstanceManifest,
        existing: Option<Instance>,
    ) -> Result<InstanceSync> {
        let paths = self.paths;
        let loader = self
            .resolve_target_loader(request, declared, existing.as_ref())
            .await?;
        if request.offline {
            self.verify_offline_platform(declared.side, &declared.version, loader.as_ref())
                .await?;
        } else if !paths.version_json(&declared.version).is_file() {
            self.verify_version(&declared.version).await?;
        }

        let instance_plan = plan_instance(existing.as_ref(), declared, loader.as_ref())?;
        let existing_id = existing.as_ref().map(|instance| &instance.id);
        let existing_game_dir = existing_id.map(|id| paths.instance_game_dir(id));
        let options_plan = plan_options(paths, existing_id, declared.side, &declared.options)?;
        let servers_plan = plan_servers(paths, existing_id, &declared.servers)?;
        let files_plan = plan_files(
            request.base_dir,
            existing_game_dir.as_deref(),
            declared.overrides.as_deref(),
            &declared.files,
        )?;
        let loader_kind = loader.as_ref().map(|loader| loader.kind);
        let platform_changed = existing.as_ref().is_some_and(|instance| {
            instance.version != declared.version
                || instance.loader.as_ref().map(|loader| loader.kind) != loader_kind
        });
        let content_plans = self
            .plan_all_content(&ContentTarget {
                base_dir: request.base_dir,
                declared,
                existing: existing.as_ref(),
                loader: loader_kind,
                files_plan: &files_plan,
                options: SyncOptions {
                    upgrade: request.upgrade,
                    keep_extra: request.keep_extra,
                    offline: request.offline,
                    platform_changed,
                },
            })
            .await?;
        Ok(InstanceSync {
            declared: declared.clone(),
            existing,
            loader,
            instance_plan,
            options_plan,
            servers_plan,
            files_plan,
            content_plans,
        })
    }

    async fn plan_all_content(&self, target: &ContentTarget<'_>) -> Result<Vec<ContentSync>> {
        let ContentTarget {
            declared, existing, ..
        } = target;
        let paths = self.paths;
        let virtual_id = InstanceId::generate();
        let mut plans = Vec::new();
        let shared: [(ContentKind, &BTreeMap<String, ContentSpec>, bool); 4] = [
            (ContentKind::Mod, &declared.mods, true),
            (ContentKind::Plugin, &declared.plugins, true),
            (
                ContentKind::ResourcePack,
                &declared.resourcepacks,
                declared.side.is_client(),
            ),
            (
                ContentKind::ShaderPack,
                &declared.shaderpacks,
                declared.side.is_client(),
            ),
        ];
        for (kind, wanted, applicable) in shared {
            let place = ContentPlace { kind, world: None };
            let files = match existing {
                Some(instance) => content_files(paths, &instance.id, instance.side, &place)?,
                None => empty_content_files(paths, &virtual_id, kind),
            };
            let has_managed = existing.is_some()
                && ModManifest::load(&files.manifest)?
                    .entries()
                    .iter()
                    .next()
                    .is_some();
            if has_managed || (applicable && !wanted.is_empty()) {
                plans.extend(self.plan_content(target, place, files, wanted).await?);
            }
        }

        for (world_name, wanted) in &declared.datapacks {
            let found = match existing {
                Some(instance) => world::find(paths, &instance.id, instance.side, world_name),
                None => Err(CoreError::NotFound {
                    what: "world",
                    name: world_name.clone(),
                }),
            };
            let (directory, is_new) = match found {
                Ok(found) => (found.directory, false),
                Err(CoreError::NotFound { what: "world", .. })
                    if target.creates_world(world_name) =>
                {
                    (world_name.clone(), true)
                }
                Err(error) => return Err(error.into()),
            };
            let place = ContentPlace {
                kind: ContentKind::DataPack,
                world: Some(directory),
            };
            let files = match existing {
                Some(instance) if !is_new => {
                    content_files(paths, &instance.id, instance.side, &place)?
                }
                _ => empty_content_files(paths, &virtual_id, ContentKind::DataPack),
            };
            plans.extend(self.plan_content(target, place, files, wanted).await?);
        }

        Ok(plans)
    }

    async fn plan_content(
        &self,
        target: &ContentTarget<'_>,
        place: ContentPlace,
        files: ContentFiles,
        wanted: &BTreeMap<String, ContentSpec>,
    ) -> Result<Option<ContentSync>> {
        let (events, _receiver) = unbounded_channel();
        let desired = to_desired_content(target.base_dir, wanted);
        let plan = self
            .mod_manager(files, &events)
            .plan_sync(
                &desired,
                &target.declared.version,
                target.loader,
                target.options,
            )
            .await?;
        Ok((!plan.is_empty()).then_some(ContentSync { place, plan }))
    }

    async fn verify_offline_platform(
        &self,
        side: Side,
        version: &str,
        loader: Option<&Loader>,
    ) -> Result<()> {
        let (events, _receiver) = unbounded_channel();
        Installer::new(self.client, self.paths, &events)
            .with_side(side)
            .verify_installed(version)
            .await?;
        if let Some(loader) = loader {
            self.verify_loader(side, version, loader).await?;
        }

        Ok(())
    }

    pub(super) async fn verify_loader(
        &self,
        side: Side,
        game_version: &str,
        loader: &Loader,
    ) -> Result<()> {
        let (events, _receiver) = unbounded_channel();
        let paths = self.paths.loader();
        let (kind, version) = (loader.kind, loader.version.as_str());
        match (side, kind) {
            (Side::Server, LoaderKind::Forge | LoaderKind::NeoForge | LoaderKind::Paper) => {
                load_installed_server(&paths, &events, kind, game_version, version).await?;
            }
            _ => {
                load_installed(&paths, &events, side, kind, game_version, version).await?;
            }
        }

        Ok(())
    }

    async fn resolve_target_loader(
        &self,
        request: &SyncRequest<'_>,
        declared: &InstanceManifest,
        existing: Option<&Instance>,
    ) -> Result<Option<Loader>> {
        let Some(wanted) = &declared.loader else {
            return Ok(None);
        };
        let kind = wanted.kind;
        if let Some(version) = &wanted.version {
            return Ok(Some(Loader {
                kind,
                version: version.clone(),
            }));
        }

        if !request.upgrade
            && let Some(instance) = existing
            && instance.version == declared.version
            && let Some(current) = &instance.loader
            && current.kind == kind
        {
            return Ok(Some(current.clone()));
        }

        let paths = self.paths.loader();
        let version = if request.offline {
            version::latest_cached(&paths, kind, &declared.version).map_err(|_| {
                Error::LoaderVersionNotCached {
                    kind,
                    game_version: declared.version.clone(),
                }
            })?
        } else {
            version::resolve(self.client, &paths, kind, None, &declared.version).await?
        };
        Ok(Some(Loader { kind, version }))
    }
}

fn to_desired_content(base_dir: &Path, map: &BTreeMap<String, ContentSpec>) -> Vec<DesiredContent> {
    map.iter()
        .map(|(key, spec)| DesiredContent {
            key: key.clone(),
            source: match &spec.source {
                ContentSource::Modrinth { version } => DesiredSource::Modrinth {
                    version: version.clone(),
                },
                ContentSource::File(path) => {
                    DesiredSource::LocalFile(resolve_relative(base_dir, path))
                }
            },
            enabled: spec.enabled,
        })
        .collect()
}

fn empty_content_files(paths: &Paths, virtual_id: &InstanceId, kind: ContentKind) -> ContentFiles {
    let base = paths.cache().join(format!(".sync-plan-{virtual_id}"));
    ContentFiles {
        kind,
        directory: base.join(kind.id()),
        manifest: base.join(format!("{}.json", kind.id())),
        store: Store::new(paths.store()),
    }
}

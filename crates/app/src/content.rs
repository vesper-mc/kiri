use kiri_core::{
    game_lock::require_stopped,
    instance::{Instance, InstanceId},
    paths::Paths,
    world,
};
use kiri_fs::FileLock;
use kiri_meta::{loader::LoaderKind, side::Side};
use kiri_mods::{
    Error as ModError,
    content::{ContentFiles, ContentKind},
    store::Store,
};
use tokio::sync::mpsc::unbounded_channel;

use crate::{App, error::Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentPlace {
    pub kind: ContentKind,
    pub world: Option<String>,
}

impl ContentPlace {
    pub fn label(&self) -> String {
        match &self.world {
            Some(world) => format!("{}s of {world}", self.kind.name()),
            None => format!("{}s", self.kind.name()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdoptedContent {
    pub place: ContentPlace,
    pub count: usize,
}

impl App<'_> {
    /// Only warns when Modrinth cannot be asked, because the files work without it.
    pub async fn adopt_unmanaged(
        &self,
        id: &InstanceId,
        side: Side,
    ) -> Result<Vec<AdoptedContent>> {
        let (events, _receiver) = unbounded_channel();
        let mut results = Vec::new();
        for place in content_places(self.paths, id, side)? {
            let files = content_files(self.paths, id, side, &place)?;
            match self.mod_manager(files, &events).adopt_unmanaged().await {
                Ok(adopted) if adopted.is_empty() => {}
                Ok(adopted) => results.push(AdoptedContent {
                    place,
                    count: adopted.len(),
                }),
                Err(error) => {
                    tracing::warn!(%error, "could not look up the imported files, they will not get updates");
                    return Ok(results);
                }
            }
        }

        Ok(results)
    }
}

pub fn content_files(
    paths: &Paths,
    id: &InstanceId,
    side: Side,
    place: &ContentPlace,
) -> kiri_core::Result<ContentFiles> {
    let (directory, manifest) = match (place.kind, &place.world) {
        (ContentKind::Mod, _) => (paths.instance_mods_dir(id), paths.instance_mods_json(id)),
        (ContentKind::Plugin, _) => (
            paths.instance_plugins_dir(id),
            paths.instance_plugins_json(id),
        ),
        (ContentKind::ResourcePack, _) => (
            paths.instance_game_dir(id).join("resourcepacks"),
            paths.instance_dir(id).join("resourcepacks.json"),
        ),
        (ContentKind::ShaderPack, _) => (
            paths.instance_game_dir(id).join("shaderpacks"),
            paths.instance_dir(id).join("shaderpacks.json"),
        ),
        (ContentKind::DataPack, world) => {
            let world = world::find(paths, id, side, world.as_deref().unwrap_or_default())?;
            let directory = paths.instance_worlds_dir(id, side).join(world.directory);
            (
                directory.join("datapacks"),
                directory.join("kiri-datapacks.json"),
            )
        }
    };
    Ok(ContentFiles {
        kind: place.kind,
        directory,
        manifest,
        store: Store::new(paths.store()),
    })
}

pub fn content_places(
    paths: &Paths,
    id: &InstanceId,
    side: Side,
) -> kiri_core::Result<Vec<ContentPlace>> {
    let shared = [
        ContentKind::Mod,
        ContentKind::Plugin,
        ContentKind::ResourcePack,
        ContentKind::ShaderPack,
    ]
    .map(|kind| ContentPlace { kind, world: None });
    let datapacks = world::list(paths, id, side)?
        .into_iter()
        .map(|world| ContentPlace {
            kind: ContentKind::DataPack,
            world: Some(world.directory),
        });
    Ok(shared.into_iter().chain(datapacks).collect())
}

/// The game can pick up new packs while it runs, but not new mods.
pub fn require_stopped_for_mods(
    paths: &Paths,
    kind: ContentKind,
    instance: &Instance,
) -> kiri_core::Result<Option<FileLock>> {
    matches!(kind, ContentKind::Mod | ContentKind::Plugin)
        .then(|| require_stopped(paths, instance))
        .transpose()
}

pub fn mod_loader(kind: ContentKind, instance: &Instance) -> kiri_mods::Result<Option<LoaderKind>> {
    let loader = instance.loader.as_ref().map(|loader| loader.kind);
    match kind {
        ContentKind::Mod => match loader {
            None => Err(ModError::VanillaInstance {
                instance: instance.name.clone(),
            }),
            Some(kind) if kind.is_plugin_loader() => Err(ModError::ModsUnsupported {
                instance: instance.name.clone(),
                loader: kind,
            }),
            Some(kind) => Ok(Some(kind)),
        },
        ContentKind::Plugin => match loader {
            Some(kind) if kind.is_plugin_loader() => Ok(Some(kind)),
            other => Err(ModError::PluginsUnsupported {
                instance: instance.name.clone(),
                loader: other,
            }),
        },
        _ => Ok(loader),
    }
}

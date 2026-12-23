use std::{collections::HashSet, path::PathBuf};

use anyhow::Result;
use kiri_command::Command;
use kiri_core::{instance::InstanceId, paths::Paths, registry::instance::InstanceRegistry, world};
use kiri_mods::{content::ContentKind, manifest::ModManifest, store::Store};
use kiri_registry::PersistedRegistry;

use crate::{
    command::{
        Node,
        action::{Action, ContentPlace},
        content::content_files,
    },
    context::Context,
    theme::Style,
    ui::format::file_size,
};

pub fn execute(context: &Context) -> Result<()> {
    let paths = context.paths();
    let registry = InstanceRegistry::load(paths)?;
    let ids = registry
        .entries()
        .iter()
        .map(|instance| &instance.id)
        .chain(registry.unreadable().iter().map(|broken| &broken.id));
    let mut used = HashSet::new();
    for id in ids {
        for manifest in manifests(paths, id)? {
            let manifest = ModManifest::load(&manifest)?;
            used.extend(
                manifest
                    .entries()
                    .iter()
                    .map(|entry| entry.sha1.to_ascii_lowercase()),
            );
        }
    }

    let cleanup = Store::new(paths.store()).remove_unused(&used)?;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {}",
        style.info(&format!("removed {} unused file(s)", cleanup.files)),
        style.muted(&format!("({})", file_size(cleanup.size))),
    );
    Ok(())
}

fn manifests(paths: &Paths, id: &InstanceId) -> kiri_core::Result<Vec<PathBuf>> {
    let shared = [
        ContentKind::Mod,
        ContentKind::ResourcePack,
        ContentKind::ShaderPack,
    ]
    .map(|kind| ContentPlace { kind, world: None });
    let datapacks = world::list(paths, id)?
        .into_iter()
        .map(|world| ContentPlace {
            kind: ContentKind::DataPack,
            world: Some(world.directory),
        });
    shared
        .into_iter()
        .chain(datapacks)
        .map(|place| content_files(paths, id, &place).map(|files| files.manifest))
        .collect()
}

pub(crate) fn command() -> Node {
    Command::literal("clean")
        .help("Delete downloaded mod and pack files that no instance uses")
        .executes(|_| Ok(Action::Clean))
}

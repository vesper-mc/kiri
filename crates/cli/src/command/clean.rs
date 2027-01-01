use std::{collections::HashSet, path::PathBuf};

use anyhow::Result;
use kiri_command::Command;
use kiri_core::{instance::InstanceId, paths::Paths, registry::instance::InstanceRegistry};
use kiri_meta::side::Side;
use kiri_mods::{manifest::ModManifest, store::Store};
use kiri_registry::PersistedRegistry;
use serde::Serialize;

use crate::{
    command::{
        Node,
        action::Action,
        content::{content_files, content_places},
    },
    context::Context,
    theme::Style,
    ui::{format::file_size, json},
};

#[derive(Serialize)]
struct CleanJson {
    files: usize,
    size: u64,
}

pub fn execute(context: &Context) -> Result<()> {
    let paths = context.paths();
    let registry = InstanceRegistry::load(paths)?;
    let targets = registry
        .entries()
        .iter()
        .map(|instance| (&instance.id, instance.side))
        .chain(
            registry
                .unreadable()
                .iter()
                .flat_map(|broken| [(&broken.id, Side::Client), (&broken.id, Side::Server)]),
        );
    let mut used = HashSet::new();
    for (id, side) in targets {
        for manifest in manifests(paths, id, side)? {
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
    if context.is_json() {
        return json::print(&CleanJson {
            files: cleanup.files,
            size: cleanup.size,
        });
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {}",
        style.info(&format!("removed {} unused file(s)", cleanup.files)),
        style.muted(&format!("({})", file_size(cleanup.size))),
    );
    Ok(())
}

fn manifests(paths: &Paths, id: &InstanceId, side: Side) -> kiri_core::Result<Vec<PathBuf>> {
    content_places(paths, id, side)?
        .iter()
        .map(|place| content_files(paths, id, side, place).map(|files| files.manifest))
        .collect()
}

pub(crate) fn command() -> Node {
    Command::literal("clean")
        .help("Delete downloaded mod and pack files that no instance uses")
        .executes(|_| Ok(Action::Clean))
}

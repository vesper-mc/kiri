use std::{collections::HashSet, path::PathBuf};

use anyhow::Result;
use kiri_command::Command;
use kiri_core::{instance::InstanceId, paths::Paths, registry::instance::InstanceRegistry};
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

fn manifests(paths: &Paths, id: &InstanceId) -> kiri_core::Result<Vec<PathBuf>> {
    content_places(paths, id)?
        .iter()
        .map(|place| content_files(paths, id, place).map(|files| files.manifest))
        .collect()
}

pub(crate) fn command() -> Node {
    Command::literal("clean")
        .help("Delete downloaded mod and pack files that no instance uses")
        .executes(|_| Ok(Action::Clean))
}

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use kiri_command::{Command, Suggestion, Word};
use kiri_core::{registry::instance::InstanceRegistry, world};
use serde::Serialize;

use crate::{
    command::{
        Ctx, FilePath, Node, Words,
        action::{Action, WorldAction},
        confirm::confirm,
        instance_argument, instance_names, print_listing,
        registry::{find, yes_flag},
        string,
    },
    context::Context,
    theme::Style,
    ui::json::{self, path_string},
};

#[derive(Serialize)]
struct WorldJson {
    directory: String,
    name: String,
}

#[derive(Serialize)]
struct WorldInInstanceJson<'a> {
    instance: &'a str,
    directory: String,
    name: String,
}

#[derive(Serialize)]
struct WorldExportJson<'a> {
    instance: &'a str,
    directory: String,
    name: String,
    path: String,
    files: usize,
}

#[derive(Serialize)]
struct WorldCopyJson<'a> {
    source: &'a str,
    target: &'a str,
    directory: String,
    name: String,
}

#[derive(Serialize)]
struct WorldRenameJson<'a> {
    instance: &'a str,
    directory: String,
    from: String,
    to: &'a str,
}

pub async fn execute(context: &Context, action: WorldAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let paths = context.paths().clone();
    let is_json = context.is_json();
    match action {
        WorldAction::List { instance } => {
            let stored = find(&instances, &instance)?;
            let worlds = world::list(&paths, &stored.id, stored.side)?;
            if is_json {
                let items: Vec<WorldJson> = worlds
                    .into_iter()
                    .map(|world| WorldJson {
                        directory: world.directory,
                        name: world.name,
                    })
                    .collect();
                return json::print(&items);
            }

            let rows: Vec<Vec<String>> = worlds
                .into_iter()
                .map(|world| vec![world.directory, world.name])
                .collect();
            print_listing(&rows, "no worlds", &theme)?;
        }
        WorldAction::Import {
            instance,
            source,
            name,
        } => {
            let stored = find(&instances, &instance)?.clone();
            let target = stored.name.clone();
            let imported = tokio::task::spawn_blocking(move || {
                world::import(&paths, &stored, &source, name.as_deref())
            })
            .await??;
            if is_json {
                return json::print(&WorldInInstanceJson {
                    instance: &target,
                    directory: imported.directory,
                    name: imported.name,
                });
            }

            println!(
                "{} {} {} {}",
                style.info("imported world"),
                style.accent(&imported.name),
                style.muted("to"),
                style.accent(&target),
            );
        }
        WorldAction::Export {
            instance,
            world,
            output,
        } => {
            let stored = find(&instances, &instance)?.clone();
            let instance_name = stored.name.clone();
            let found = world::find(&paths, &stored.id, stored.side, &world)?;
            let output = output.unwrap_or_else(|| {
                PathBuf::from(format!("{}.zip", kiri_fs::to_file_name(&found.name)))
            });
            if output.exists() {
                bail!("{} already exists", output.display());
            }

            let directory = found.directory.clone();
            let name = found.name.clone();
            let archive = output.clone();
            let files = tokio::task::spawn_blocking(move || {
                world::export(&paths, &stored, &found, &archive)
            })
            .await??;
            if is_json {
                return json::print(&WorldExportJson {
                    instance: &instance_name,
                    directory,
                    name,
                    path: path_string(&output),
                    files,
                });
            }

            println!(
                "{} {} {} {} {}",
                style.info("exported world"),
                style.accent(&name),
                style.muted("to"),
                style.accent(&display(&output)),
                style.muted(&format!("({files} files)")),
            );
        }
        WorldAction::Copy {
            instance,
            world,
            target,
            name,
        } => {
            let source = find(&instances, &instance)?.clone();
            let target = find(&instances, &target)?.clone();
            let found = world::find(&paths, &source.id, source.side, &world)?;
            let source_name = source.name.clone();
            let target_name = target.name.clone();
            let copied = tokio::task::spawn_blocking(move || {
                world::copy(&paths, &source, &found, &target, name.as_deref())
            })
            .await??;
            if is_json {
                return json::print(&WorldCopyJson {
                    source: &source_name,
                    target: &target_name,
                    directory: copied.directory,
                    name: copied.name,
                });
            }

            println!(
                "{} {} {} {}",
                style.info("copied world"),
                style.accent(&copied.name),
                style.muted("to"),
                style.accent(&target_name),
            );
        }
        WorldAction::Rename {
            instance,
            world,
            name,
        } => {
            let stored = find(&instances, &instance)?;
            let found = world::find(&paths, &stored.id, stored.side, &world)?;
            world::rename(&paths, stored, &found, &name)?;
            if is_json {
                return json::print(&WorldRenameJson {
                    instance: &stored.name,
                    directory: found.directory,
                    from: found.name,
                    to: &name,
                });
            }

            println!(
                "{} {} {} {}",
                style.info("renamed world"),
                style.accent(&found.name),
                style.muted("to"),
                style.accent(&name),
            );
        }
        WorldAction::Remove {
            instance,
            world,
            yes,
        } => {
            let stored = find(&instances, &instance)?;
            let found = world::find(&paths, &stored.id, stored.side, &world)?;
            let question = format!(
                "Delete world {} from {}? Its backups are kept.",
                found.name, stored.name
            );
            if !yes && !confirm(&question, &theme)? {
                bail!("not removed");
            }

            world::remove(&paths, stored, &found)?;
            if is_json {
                return json::print(&WorldInInstanceJson {
                    instance: &stored.name,
                    directory: found.directory,
                    name: found.name,
                });
            }

            println!(
                "{} {}",
                style.warning("removed world"),
                style.accent(&found.name),
            );
        }
    }

    Ok(())
}

fn display(path: &Path) -> String {
    path.display().to_string()
}

pub(crate) fn world_names() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        ctx.source
            .instance(ctx.get::<String>("instance"))
            .and_then(|instance| world::list(&ctx.source.paths, &instance.id, instance.side).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|world| Suggestion::described(world.directory, world.name))
            .collect()
    })
}

fn world_argument() -> Node {
    Command::arg("world", world_names()).help("World name or directory name")
}

pub(crate) fn command() -> Node {
    Command::literal("world")
        .alias("worlds")
        .help("Manage the worlds of an instance")
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List the worlds of an instance")
                .then(instance_argument().executes(|ctx| {
                    Ok(Action::World(WorldAction::List {
                        instance: string(ctx, "instance"),
                    }))
                })),
        )
        .then(import_command())
        .then(export_command())
        .then(copy_command())
        .then(
            Command::literal("rename")
                .help("Change the name a world has in the game")
                .then(
                    instance_argument().then(
                        world_argument().then(
                            Command::arg("name", Word::new())
                                .help("New name")
                                .executes(|ctx| {
                                    Ok(Action::World(WorldAction::Rename {
                                        instance: string(ctx, "instance"),
                                        world: string(ctx, "world"),
                                        name: string(ctx, "name"),
                                    }))
                                }),
                        ),
                    ),
                ),
        )
        .then(remove_command())
}

fn import_command() -> Node {
    let importing = |ctx: Ctx, name| {
        Action::World(WorldAction::Import {
            instance: string(ctx, "instance"),
            source: PathBuf::from(string(ctx, "source")),
            name,
        })
    };
    Command::literal("import")
        .help("Add a world from a zip file or a directory")
        .then(
            instance_argument().then(
                Command::arg("source", FilePath)
                    .help("Zip file or world directory")
                    .executes(move |ctx| Ok(importing(ctx, None)))
                    .then(
                        Command::arg("name", Word::new())
                            .help("Optional new name")
                            .executes(move |ctx| Ok(importing(ctx, Some(string(ctx, "name"))))),
                    ),
            ),
        )
}

fn export_command() -> Node {
    let exporting = |ctx: Ctx, output| {
        Action::World(WorldAction::Export {
            instance: string(ctx, "instance"),
            world: string(ctx, "world"),
            output,
        })
    };
    Command::literal("export")
        .help("Save a world as a zip file")
        .then(
            instance_argument().then(
                world_argument()
                    .executes(move |ctx| Ok(exporting(ctx, None)))
                    .then(
                        Command::arg("output", FilePath)
                            .help("Optional path of the zip file")
                            .executes(move |ctx| {
                                Ok(exporting(ctx, Some(PathBuf::from(string(ctx, "output")))))
                            }),
                    ),
            ),
        )
}

fn copy_command() -> Node {
    let copying = |ctx: Ctx, name| {
        Action::World(WorldAction::Copy {
            instance: string(ctx, "instance"),
            world: string(ctx, "world"),
            target: string(ctx, "target"),
            name,
        })
    };
    Command::literal("copy")
        .alias("cp")
        .help("Copy a world to another or the same instance")
        .then(
            instance_argument().then(
                world_argument().then(
                    Command::arg("target", instance_names())
                        .help("Instance that gets the copy")
                        .executes(move |ctx| Ok(copying(ctx, None)))
                        .then(
                            Command::arg("name", Word::new())
                                .help("Optional new name")
                                .executes(move |ctx| Ok(copying(ctx, Some(string(ctx, "name"))))),
                        ),
                ),
            ),
        )
}

fn remove_command() -> Node {
    let removing = |ctx: Ctx, yes| {
        Action::World(WorldAction::Remove {
            instance: string(ctx, "instance"),
            world: string(ctx, "world"),
            yes,
        })
    };
    Command::literal("remove")
        .alias("rm")
        .alias("del")
        .help("Delete a world; its backups are kept")
        .then(
            instance_argument().then(
                world_argument()
                    .executes(move |ctx| Ok(removing(ctx, false)))
                    .then(yes_flag(move |ctx| removing(ctx, true))),
            ),
        )
}

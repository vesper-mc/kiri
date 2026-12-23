use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use kiri_command::{Command, Suggestion, Word};
use kiri_core::{registry::instance::InstanceRegistry, world};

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
};

pub async fn execute(context: &Context, action: WorldAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let paths = context.paths().clone();
    match action {
        WorldAction::List { instance } => {
            let stored = find(&instances, &instance)?;
            let rows: Vec<Vec<String>> = world::list(&paths, &stored.id)?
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
            let found = world::find(&paths, &stored.id, &world)?;
            let output = output.unwrap_or_else(|| {
                PathBuf::from(format!("{}.zip", kiri_fs::to_file_name(&found.name)))
            });
            if output.exists() {
                bail!("{} already exists", output.display());
            }

            let name = found.name.clone();
            let archive = output.clone();
            let files = tokio::task::spawn_blocking(move || {
                world::export(&paths, &stored, &found, &archive)
            })
            .await??;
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
            let found = world::find(&paths, &source.id, &world)?;
            let target_name = target.name.clone();
            let copied = tokio::task::spawn_blocking(move || {
                world::copy(&paths, &source, &found, &target, name.as_deref())
            })
            .await??;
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
            let found = world::find(&paths, &stored.id, &world)?;
            world::rename(&paths, stored, &found, &name)?;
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
            let found = world::find(&paths, &stored.id, &world)?;
            let question = format!(
                "Delete world {} from {}? Its backups are kept.",
                found.name, stored.name
            );
            if !yes && !confirm(&question, &theme)? {
                bail!("not removed");
            }

            world::remove(&paths, stored, &found)?;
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
            .and_then(|instance| world::list(&ctx.source.paths, &instance.id).ok())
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

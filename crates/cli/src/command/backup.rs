use std::{
    collections::BTreeSet,
    io::{self, IsTerminal, Write},
};

use anyhow::{Result, bail};
use kiri_command::{Command, Suggestion, Word};
use kiri_core::{backup, registry::instance::InstanceRegistry, world};
use kiri_registry::nameable::compare_names;
use serde::Serialize;

use crate::{
    command::{
        Ctx, Node, Words,
        action::{Action, BackupAction, ConfigBackupAction, WorldBackupAction},
        confirm::confirm,
        instance_names, print_listing,
        registry::{self, find},
        string,
        world::world_names,
    },
    context::Context,
    theme::Style,
    ui::{
        format,
        json::{self, path_string},
    },
};

#[derive(Serialize)]
struct WorldBackupCreateJson<'a> {
    instance: &'a str,
    world: &'a str,
    name: String,
    path: String,
    files: usize,
    size: u64,
}

#[derive(Serialize)]
struct WorldBackupJson {
    world: String,
    name: String,
    path: String,
    size: u64,
}

#[derive(Serialize)]
struct RemovedWorldBackupJson {
    instance: String,
    world: String,
    name: String,
    path: String,
    size: u64,
}

#[derive(Serialize)]
struct WorldBackupAdoptJson<'a> {
    from: &'a str,
    instance: &'a str,
    adopted: usize,
}

#[derive(Serialize)]
struct WorldBackupRestoreJson<'a> {
    instance: &'a str,
    world: &'a str,
    backup: &'a str,
    files: usize,
}

#[derive(Serialize)]
struct WorldBackupRemoveJson<'a> {
    instance: &'a str,
    world: &'a str,
    removed: &'a str,
}

#[derive(Serialize)]
struct ConfigBackupCreateJson<'a> {
    instance: &'a str,
    name: String,
    path: String,
    files: usize,
    size: u64,
}

#[derive(Serialize)]
struct ConfigBackupJson {
    name: String,
    path: String,
    size: u64,
}

#[derive(Serialize)]
struct ConfigBackupRestoreJson<'a> {
    backup: &'a str,
    instance: &'a str,
    files: usize,
}

#[derive(Serialize)]
struct ConfigBackupRemoveJson<'a> {
    removed: &'a str,
}

pub async fn execute(context: &Context, action: BackupAction) -> Result<()> {
    match action {
        BackupAction::World(action) => execute_world(context, action).await,
        BackupAction::Config(action) => execute_config(context, action).await,
    }
}

async fn execute_world(context: &Context, action: WorldBackupAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    let is_json = context.is_json();
    match action {
        WorldBackupAction::Create {
            instance,
            world,
            name,
        } => {
            let stored = find(&instances, &instance)?.clone();
            let instance_name = stored.name.clone();
            let world = world::find(context.paths(), &stored.id, stored.side, &world)?.directory;
            let paths = context.paths().clone();
            let world_name = world.clone();
            let result = tokio::task::spawn_blocking(move || {
                backup::backup_world(&paths, &stored, &world_name, name.as_deref())
            })
            .await??;
            if is_json {
                return json::print(&WorldBackupCreateJson {
                    instance: &instance_name,
                    world: &world,
                    name: result.name,
                    path: path_string(&result.path),
                    files: result.files,
                    size: result.size,
                });
            }

            let style = Style::stdout(&theme);
            let detail = format!(
                "({} files, {})",
                result.files,
                format::file_size(result.size)
            );
            println!(
                "{} {} {} {} {}",
                style.info("backed up world"),
                style.accent(&world),
                style.muted("as"),
                style.accent(&result.name),
                style.muted(&detail),
            );
            Ok(())
        }
        WorldBackupAction::List { instance, world } => {
            let stored = find(&instances, &instance)?;
            let entries =
                backup::list_world_backups(context.paths(), &stored.id, world.as_deref())?;
            if is_json {
                let items: Vec<WorldBackupJson> = entries
                    .into_iter()
                    .map(|entry| WorldBackupJson {
                        world: entry.world,
                        name: entry.name,
                        path: path_string(&entry.path),
                        size: entry.size,
                    })
                    .collect();
                return json::print(&items);
            }

            if entries.is_empty() {
                let style = Style::stdout(&theme);
                println!("{}", style.muted("no world backups found"));
                return Ok(());
            }

            let rows: Vec<Vec<String>> = entries
                .into_iter()
                .map(|entry| vec![entry.world, entry.name, format::file_size(entry.size)])
                .collect();
            let rendered = format::table(&rows, &theme, io::stdout().is_terminal());
            let mut out = io::stdout().lock();
            out.write_all(rendered.as_bytes())?;
            Ok(out.flush()?)
        }
        WorldBackupAction::Removed => {
            let removed = backup::list_removed_instances(context.paths())?;
            if is_json {
                let items: Vec<RemovedWorldBackupJson> = removed
                    .into_iter()
                    .flat_map(|removed| {
                        removed
                            .backups
                            .into_iter()
                            .map(move |entry| RemovedWorldBackupJson {
                                instance: removed.name.clone(),
                                world: entry.world,
                                name: entry.name,
                                path: path_string(&entry.path),
                                size: entry.size,
                            })
                    })
                    .collect();
                return json::print(&items);
            }

            let rows: Vec<Vec<String>> = removed
                .into_iter()
                .flat_map(|removed| {
                    removed.backups.into_iter().map(move |entry| {
                        vec![
                            removed.name.clone(),
                            entry.world,
                            entry.name,
                            format::file_size(entry.size),
                        ]
                    })
                })
                .collect();
            print_listing(&rows, "no backups of removed instances", &theme)?;
            Ok(())
        }
        WorldBackupAction::Adopt { removed, instance } => {
            let stored = find(&instances, &instance)?;
            let matching: Vec<_> = backup::list_removed_instances(context.paths())?
                .into_iter()
                .filter(|entry| compare_names(&entry.name, &removed).is_eq())
                .collect();
            if matching.is_empty() {
                bail!("no removed instance named {removed} has world backups");
            }

            let mut adopted = 0;
            for entry in &matching {
                adopted += backup::adopt_world_backups(context.paths(), entry, stored)?;
            }

            if is_json {
                return json::print(&WorldBackupAdoptJson {
                    from: &removed,
                    instance: &stored.name,
                    adopted,
                });
            }

            let style = Style::stdout(&theme);
            println!(
                "{} {} {}",
                style.info(&format!("moved {adopted} world backup(s) to")),
                style.accent(&stored.name),
                style.muted(&format!("(from removed instance {removed})")),
            );
            Ok(())
        }
        WorldBackupAction::Restore {
            instance,
            world,
            backup: backup_name,
            yes,
        } => {
            let stored = find(&instances, &instance)?.clone();
            let instance_name = stored.name.clone();
            let existing = world::find(context.paths(), &stored.id, stored.side, &world).ok();
            let will_replace = existing.is_some();
            let world = existing.map_or(world, |found| found.directory);
            if will_replace && !yes {
                let question = format!(
                    "Replace world {world} in {} with {backup_name}?",
                    stored.name
                );
                if !confirm(&question, &theme)? {
                    bail!("not restored");
                }
            }

            let paths = context.paths().clone();
            let world_name = world.clone();
            let backup_clone = backup_name.clone();
            let result = tokio::task::spawn_blocking(move || {
                backup::restore_world(&paths, &stored, &world_name, &backup_clone)
            })
            .await??;
            if is_json {
                return json::print(&WorldBackupRestoreJson {
                    instance: &instance_name,
                    world: &world,
                    backup: &backup_name,
                    files: result.files,
                });
            }

            let style = Style::stdout(&theme);
            let detail = format!("({} files)", result.files);
            println!(
                "{} {} {} {} {}",
                style.info("restored world"),
                style.accent(&world),
                style.muted("from"),
                style.accent(&backup_name),
                style.muted(&detail),
            );
            Ok(())
        }
        WorldBackupAction::Remove {
            instance,
            world,
            backup: backup_name,
            yes,
        } => {
            let stored = find(&instances, &instance)?;
            if !yes {
                let question = format!("Remove world backup {backup_name} for {world}?");
                if !confirm(&question, &theme)? {
                    bail!("not removed");
                }
            }

            backup::remove_world_backup(context.paths(), &stored.id, &world, &backup_name)?;
            if is_json {
                return json::print(&WorldBackupRemoveJson {
                    instance: &stored.name,
                    world: &world,
                    removed: &backup_name,
                });
            }

            let style = Style::stdout(&theme);
            println!(
                "{} {}",
                style.warning("removed world backup"),
                style.accent(&backup_name),
            );
            Ok(())
        }
    }
}

async fn execute_config(context: &Context, action: ConfigBackupAction) -> Result<()> {
    let theme = context.theme().current();
    let is_json = context.is_json();
    match action {
        ConfigBackupAction::Create { instance, name } => {
            let instances = InstanceRegistry::load(context.paths())?;
            let stored = find(&instances, &instance)?.clone();
            let instance_name = stored.name.clone();
            let paths = context.paths().clone();
            let source = stored.clone();
            let result = tokio::task::spawn_blocking(move || {
                backup::backup_config(&paths, &source, name.as_deref())
            })
            .await??;
            if is_json {
                return json::print(&ConfigBackupCreateJson {
                    instance: &instance_name,
                    name: result.name,
                    path: path_string(&result.path),
                    files: result.files,
                    size: result.size,
                });
            }

            let style = Style::stdout(&theme);
            let detail = format!(
                "({} files, {})",
                result.files,
                format::file_size(result.size)
            );
            println!(
                "{} {} {} {} {}",
                style.info("backed up config of"),
                style.accent(&stored.name),
                style.muted("as"),
                style.accent(&result.name),
                style.muted(&detail),
            );
            Ok(())
        }
        ConfigBackupAction::List => {
            let entries = backup::list_config_backups(context.paths())?;
            if is_json {
                let items: Vec<ConfigBackupJson> = entries
                    .into_iter()
                    .map(|entry| ConfigBackupJson {
                        name: entry.name,
                        path: path_string(&entry.path),
                        size: entry.size,
                    })
                    .collect();
                return json::print(&items);
            }

            if entries.is_empty() {
                let style = Style::stdout(&theme);
                println!("{}", style.muted("no config backups found"));
                return Ok(());
            }

            let rows: Vec<Vec<String>> = entries
                .into_iter()
                .map(|entry| vec![entry.name, format::file_size(entry.size)])
                .collect();
            let rendered = format::table(&rows, &theme, io::stdout().is_terminal());
            let mut out = io::stdout().lock();
            out.write_all(rendered.as_bytes())?;
            Ok(out.flush()?)
        }
        ConfigBackupAction::Restore {
            backup: backup_name,
            instance,
            yes,
        } => {
            let instances = InstanceRegistry::load(context.paths())?;
            let stored = find(&instances, &instance)?.clone();
            let instance_name = stored.name.clone();
            let conflicts =
                backup::config_restore_conflicts(context.paths(), &backup_name, &stored)?;
            if !conflicts.is_empty() && !yes {
                let question = format!(
                    "Overwrite {} existing config file(s) in {} from {backup_name}?",
                    conflicts.len(),
                    stored.name
                );
                if !confirm(&question, &theme)? {
                    bail!("not restored");
                }
            }

            let paths = context.paths().clone();
            let backup_clone = backup_name.clone();
            let target = stored.clone();
            let result = tokio::task::spawn_blocking(move || {
                backup::restore_config(&paths, &backup_clone, &target)
            })
            .await??;
            if is_json {
                return json::print(&ConfigBackupRestoreJson {
                    backup: &backup_name,
                    instance: &instance_name,
                    files: result.files,
                });
            }

            let style = Style::stdout(&theme);
            let detail = format!("({} files)", result.files);
            println!(
                "{} {} {} {} {}",
                style.info("restored config"),
                style.accent(&backup_name),
                style.muted("to"),
                style.accent(&stored.name),
                style.muted(&detail),
            );
            Ok(())
        }
        ConfigBackupAction::Remove {
            backup: backup_name,
            yes,
        } => {
            if !yes {
                let question = format!("Remove config backup {backup_name}?");
                if !confirm(&question, &theme)? {
                    bail!("not removed");
                }
            }

            backup::remove_config_backup(context.paths(), &backup_name)?;
            if is_json {
                return json::print(&ConfigBackupRemoveJson {
                    removed: &backup_name,
                });
            }

            let style = Style::stdout(&theme);
            println!(
                "{} {}",
                style.warning("removed config backup"),
                style.accent(&backup_name),
            );
            Ok(())
        }
    }
}

fn worlds_and_backed_up_worlds() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        let mut names = BTreeSet::new();
        let Some(instance) = ctx.source.instance(ctx.get::<String>("instance")) else {
            return Vec::new();
        };
        if let Ok(worlds) = world::list(&ctx.source.paths, &instance.id, instance.side) {
            names.extend(worlds.into_iter().map(|world| world.directory));
        }

        if let Ok(backups) = backup::list_world_backups(&ctx.source.paths, &instance.id, None) {
            names.extend(backups.into_iter().map(|entry| entry.world));
        }

        names.into_iter().map(Suggestion::new).collect()
    })
}

fn world_backup_names() -> Words {
    Words::new()
        .suggests(|ctx: Ctx| {
            let Some(instance) = ctx.source.instance(ctx.get::<String>("instance")) else {
                return Vec::new();
            };
            let world = ctx.get::<String>("world");
            backup::list_world_backups(&ctx.source.paths, &instance.id, Some(world))
                .map(|entries| {
                    entries
                        .into_iter()
                        .map(|entry| {
                            Suggestion::described(&entry.name, format::file_size(entry.size))
                        })
                        .collect()
                })
                .unwrap_or_default()
        })
        .preserve_order()
}

fn config_backup_names() -> Words {
    Words::new()
        .suggests(|ctx: Ctx| {
            backup::list_config_backups(&ctx.source.paths)
                .map(|entries| {
                    entries
                        .into_iter()
                        .map(|entry| {
                            Suggestion::described(&entry.name, format::file_size(entry.size))
                        })
                        .collect()
                })
                .unwrap_or_default()
        })
        .preserve_order()
}

pub(crate) fn command() -> Node {
    Command::literal("backup")
        .alias("bak")
        .help("Create, list, restore, and remove world and config backups")
        .then(world_command())
        .then(config_command())
}

fn removed_instance_names() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        backup::list_removed_instances(&ctx.source.paths)
            .map(|removed| {
                removed
                    .into_iter()
                    .map(|entry| {
                        let detail = format!("{} backup(s)", entry.backups.len());
                        Suggestion::described(entry.name, detail)
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn world_command() -> Node {
    Command::literal("world")
        .alias("w")
        .help("Manage world backups")
        .then(
            Command::literal("removed")
                .help("List world backups left behind by removed instances")
                .executes(|_| {
                    Ok(Action::Backup(BackupAction::World(
                        WorldBackupAction::Removed,
                    )))
                }),
        )
        .then(
            Command::literal("adopt")
                .help("Move the world backups of a removed instance to another instance")
                .then(
                    Command::arg("removed", removed_instance_names())
                        .help("Name the removed instance had")
                        .then(
                            Command::arg("instance", instance_names())
                                .help("Instance that gets the backups")
                                .executes(|ctx| {
                                    Ok(Action::Backup(BackupAction::World(
                                        WorldBackupAction::Adopt {
                                            removed: string(ctx, "removed"),
                                            instance: string(ctx, "instance"),
                                        },
                                    )))
                                }),
                        ),
                ),
        )
        .then(
            Command::literal("create")
                .alias("new")
                .alias("add")
                .help("Back up a world save from an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .then(
                            Command::arg("world", world_names())
                                .help("World directory name")
                                .executes(|ctx| {
                                    Ok(Action::Backup(BackupAction::World(
                                        WorldBackupAction::Create {
                                            instance: string(ctx, "instance"),
                                            world: string(ctx, "world"),
                                            name: None,
                                        },
                                    )))
                                })
                                .then(
                                    Command::arg("name", Word::new())
                                        .help("Optional backup name")
                                        .executes(|ctx| {
                                            Ok(Action::Backup(BackupAction::World(
                                                WorldBackupAction::Create {
                                                    instance: string(ctx, "instance"),
                                                    world: string(ctx, "world"),
                                                    name: Some(string(ctx, "name")),
                                                },
                                            )))
                                        }),
                                ),
                        ),
                ),
        )
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List world backups for an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .executes(|ctx| {
                            Ok(Action::Backup(BackupAction::World(
                                WorldBackupAction::List {
                                    instance: string(ctx, "instance"),
                                    world: None,
                                },
                            )))
                        })
                        .then(
                            Command::arg("world", worlds_and_backed_up_worlds())
                                .help("World directory name")
                                .executes(|ctx| {
                                    Ok(Action::Backup(BackupAction::World(
                                        WorldBackupAction::List {
                                            instance: string(ctx, "instance"),
                                            world: Some(string(ctx, "world")),
                                        },
                                    )))
                                }),
                        ),
                ),
        )
        .then(
            Command::literal("restore")
                .help("Restore a world backup into an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .then(
                            Command::arg("world", worlds_and_backed_up_worlds())
                                .help("World directory name")
                                .then(
                                    Command::arg("backup", world_backup_names())
                                        .help("Backup name")
                                        .executes(|ctx| {
                                            Ok(Action::Backup(BackupAction::World(
                                                WorldBackupAction::Restore {
                                                    instance: string(ctx, "instance"),
                                                    world: string(ctx, "world"),
                                                    backup: string(ctx, "backup"),
                                                    yes: false,
                                                },
                                            )))
                                        })
                                        .then(registry::yes_flag(|ctx| {
                                            Action::Backup(BackupAction::World(
                                                WorldBackupAction::Restore {
                                                    instance: string(ctx, "instance"),
                                                    world: string(ctx, "world"),
                                                    backup: string(ctx, "backup"),
                                                    yes: true,
                                                },
                                            ))
                                        })),
                                ),
                        ),
                ),
        )
        .then(
            Command::literal("remove")
                .alias("rm")
                .alias("del")
                .help("Remove a world backup")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .then(
                            Command::arg("world", worlds_and_backed_up_worlds())
                                .help("World directory name")
                                .then(
                                    Command::arg("backup", world_backup_names())
                                        .help("Backup name")
                                        .executes(|ctx| {
                                            Ok(Action::Backup(BackupAction::World(
                                                WorldBackupAction::Remove {
                                                    instance: string(ctx, "instance"),
                                                    world: string(ctx, "world"),
                                                    backup: string(ctx, "backup"),
                                                    yes: false,
                                                },
                                            )))
                                        })
                                        .then(registry::yes_flag(|ctx| {
                                            Action::Backup(BackupAction::World(
                                                WorldBackupAction::Remove {
                                                    instance: string(ctx, "instance"),
                                                    world: string(ctx, "world"),
                                                    backup: string(ctx, "backup"),
                                                    yes: true,
                                                },
                                            ))
                                        })),
                                ),
                        ),
                ),
        )
}

fn config_command() -> Node {
    Command::literal("config")
        .alias("cfg")
        .alias("c")
        .help("Manage shared Minecraft config backups")
        .executes(|_| {
            Ok(Action::Backup(BackupAction::Config(
                ConfigBackupAction::List,
            )))
        })
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List config backups")
                .executes(|_| {
                    Ok(Action::Backup(BackupAction::Config(
                        ConfigBackupAction::List,
                    )))
                }),
        )
        .then(
            Command::literal("create")
                .alias("new")
                .alias("add")
                .help("Back up options and mod configs from an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .executes(|ctx| {
                            Ok(Action::Backup(BackupAction::Config(
                                ConfigBackupAction::Create {
                                    instance: string(ctx, "instance"),
                                    name: None,
                                },
                            )))
                        })
                        .then(
                            Command::arg("name", Word::new())
                                .help("Optional backup name")
                                .executes(|ctx| {
                                    Ok(Action::Backup(BackupAction::Config(
                                        ConfigBackupAction::Create {
                                            instance: string(ctx, "instance"),
                                            name: Some(string(ctx, "name")),
                                        },
                                    )))
                                }),
                        ),
                ),
        )
        .then(
            Command::literal("restore")
                .help("Restore a config backup into an instance")
                .then(
                    Command::arg("backup", config_backup_names())
                        .help("Backup name")
                        .then(
                            Command::arg("instance", instance_names())
                                .help("Target instance name")
                                .executes(|ctx| {
                                    Ok(Action::Backup(BackupAction::Config(
                                        ConfigBackupAction::Restore {
                                            backup: string(ctx, "backup"),
                                            instance: string(ctx, "instance"),
                                            yes: false,
                                        },
                                    )))
                                })
                                .then(registry::yes_flag(|ctx| {
                                    Action::Backup(BackupAction::Config(
                                        ConfigBackupAction::Restore {
                                            backup: string(ctx, "backup"),
                                            instance: string(ctx, "instance"),
                                            yes: true,
                                        },
                                    ))
                                })),
                        ),
                ),
        )
        .then(
            Command::literal("remove")
                .alias("rm")
                .alias("del")
                .help("Remove a config backup")
                .then(
                    Command::arg("backup", config_backup_names())
                        .help("Backup name")
                        .executes(|ctx| {
                            Ok(Action::Backup(BackupAction::Config(
                                ConfigBackupAction::Remove {
                                    backup: string(ctx, "backup"),
                                    yes: false,
                                },
                            )))
                        })
                        .then(registry::yes_flag(|ctx| {
                            Action::Backup(BackupAction::Config(ConfigBackupAction::Remove {
                                backup: string(ctx, "backup"),
                                yes: true,
                            }))
                        })),
                ),
        )
}

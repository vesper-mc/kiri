use std::{
    collections::BTreeSet,
    io::{self, IsTerminal, Write},
};

use anyhow::{Result, bail};
use kiri_command::{Command, Suggestion, Word};
use kiri_core::{backup, registry::instance::InstanceRegistry};

use crate::{
    command::{
        Ctx, Node, Words,
        action::{Action, BackupAction, ConfigBackupAction, WorldBackupAction},
        confirm::confirm,
        instance_names,
        registry::{self, find},
        string,
    },
    context::Context,
    theme::Style,
    ui::format,
};

pub async fn execute(context: &Context, action: BackupAction) -> Result<()> {
    match action {
        BackupAction::World(action) => execute_world(context, action).await,
        BackupAction::Config(action) => execute_config(context, action).await,
    }
}

async fn execute_world(context: &Context, action: WorldBackupAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    match action {
        WorldBackupAction::Create {
            instance,
            world,
            name,
        } => {
            let stored = find(&instances, &instance)?.name.clone();
            let paths = context.paths().clone();
            let world_name = world.clone();
            let instance_name = stored.clone();
            let result = tokio::task::spawn_blocking(move || {
                backup::backup_world(&paths, &instance_name, &world_name, name.as_deref())
            })
            .await??;
            let style = Style::stdout(&theme);
            let detail = format!("({} files, {})", result.files, format_size(result.size));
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
            let stored = find(&instances, &instance)?.name.clone();
            let entries = backup::list_world_backups(context.paths(), &stored, world.as_deref())?;
            if entries.is_empty() {
                let style = Style::stdout(&theme);
                println!("{}", style.muted("no world backups found"));
                return Ok(());
            }

            let rows: Vec<Vec<String>> = entries
                .into_iter()
                .map(|entry| vec![entry.world, entry.name, format_size(entry.size)])
                .collect();
            let rendered = format::table(&rows, &theme, io::stdout().is_terminal());
            let mut out = io::stdout().lock();
            out.write_all(rendered.as_bytes())?;
            Ok(out.flush()?)
        }
        WorldBackupAction::Restore {
            instance,
            world,
            backup: backup_name,
            yes,
        } => {
            let stored = find(&instances, &instance)?.name.clone();
            if backup::world_exists(context.paths(), &stored, &world)? && !yes {
                let question = format!("Replace world {world} in {stored} with {backup_name}?");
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
            let stored = find(&instances, &instance)?.name.clone();
            if !yes {
                let question = format!("Remove world backup {backup_name} for {world}?");
                if !confirm(&question, &theme)? {
                    bail!("not removed");
                }
            }

            backup::remove_world_backup(context.paths(), &stored, &world, &backup_name)?;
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
    match action {
        ConfigBackupAction::Create { instance, name } => {
            let instances = InstanceRegistry::load(context.paths())?;
            let stored = find(&instances, &instance)?.name.clone();
            let paths = context.paths().clone();
            let instance_name = stored.clone();
            let result = tokio::task::spawn_blocking(move || {
                backup::backup_config(&paths, &instance_name, name.as_deref())
            })
            .await??;
            let style = Style::stdout(&theme);
            let detail = format!("({} files, {})", result.files, format_size(result.size));
            println!(
                "{} {} {} {} {}",
                style.info("backed up config of"),
                style.accent(&stored),
                style.muted("as"),
                style.accent(&result.name),
                style.muted(&detail),
            );
            Ok(())
        }
        ConfigBackupAction::List => {
            let entries = backup::list_config_backups(context.paths())?;
            if entries.is_empty() {
                let style = Style::stdout(&theme);
                println!("{}", style.muted("no config backups found"));
                return Ok(());
            }

            let rows: Vec<Vec<String>> = entries
                .into_iter()
                .map(|entry| vec![entry.name, format_size(entry.size)])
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
            let stored = find(&instances, &instance)?.name.clone();
            let conflicts =
                backup::config_restore_conflicts(context.paths(), &backup_name, &stored)?;
            if !conflicts.is_empty() && !yes {
                let question = format!(
                    "Overwrite {} existing config file(s) in {stored} from {backup_name}?",
                    conflicts.len()
                );
                if !confirm(&question, &theme)? {
                    bail!("not restored");
                }
            }

            let paths = context.paths().clone();
            let backup_clone = backup_name.clone();
            let instance_name = stored.clone();
            let result = tokio::task::spawn_blocking(move || {
                backup::restore_config(&paths, &backup_clone, &instance_name)
            })
            .await??;
            let style = Style::stdout(&theme);
            let detail = format!("({} files)", result.files);
            println!(
                "{} {} {} {} {}",
                style.info("restored config"),
                style.accent(&backup_name),
                style.muted("to"),
                style.accent(&stored),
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

fn format_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    let bytes_f = bytes as f64;
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes_f / MIB)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes_f / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn world_names(include_backups: bool) -> Words {
    Words::new().suggests(move |ctx: Ctx| {
        let instance = ctx.get::<String>("instance");
        let mut names = BTreeSet::new();
        if let Ok(worlds) = backup::list_worlds(&ctx.source.paths, instance) {
            names.extend(worlds);
        }

        if include_backups
            && let Ok(backups) = backup::list_world_backups(&ctx.source.paths, instance, None)
        {
            names.extend(backups.into_iter().map(|entry| entry.world));
        }

        names.into_iter().map(Suggestion::new).collect()
    })
}

fn world_backup_names() -> Words {
    Words::new()
        .suggests(|ctx: Ctx| {
            let instance = ctx.get::<String>("instance");
            let world = ctx.get::<String>("world");
            backup::list_world_backups(&ctx.source.paths, instance, Some(world))
                .map(|entries| {
                    entries
                        .into_iter()
                        .map(|entry| Suggestion::described(&entry.name, format_size(entry.size)))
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
                        .map(|entry| Suggestion::described(&entry.name, format_size(entry.size)))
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

fn world_command() -> Node {
    Command::literal("world")
        .alias("w")
        .help("Manage world backups")
        .then(
            Command::literal("create")
                .alias("new")
                .alias("add")
                .help("Back up a world save from an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .then(
                            Command::arg("world", world_names(false))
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
                            Command::arg("world", world_names(true))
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
                            Command::arg("world", world_names(true))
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
                            Command::arg("world", world_names(true))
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

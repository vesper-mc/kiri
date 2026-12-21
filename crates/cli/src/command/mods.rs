use std::io::{self, IsTerminal, Write};

use anyhow::Result;
use kiri_command::{Command, Many, Suggestion, Word};
use kiri_core::registry::instance::InstanceRegistry;
use kiri_mods::{
    Error as ModError,
    client::ModrinthClient,
    manager::{ModManager, list_mods},
    manifest::ModManifest,
};
use tokio::sync::mpsc::unbounded_channel;

use crate::{
    command::{
        Ctx, Node, Words,
        action::{Action, ModAction},
        install::spawn_summary,
        instance_names,
        registry::find,
        string,
    },
    context::Context,
    theme::{Style, Theme},
    ui::format,
};

const SEARCH_LIMIT: u32 = 20;
const DESCRIPTION_MAX_CHARS: usize = 60;

pub async fn execute(context: &Context, action: ModAction) -> Result<()> {
    match action {
        ModAction::Search { query } => search(context, &query).await,
        ModAction::List { instance } => list(context, &instance),
        ModAction::Install {
            instance,
            project,
            version,
        } => install(context, &instance, &project, version.as_deref()).await,
        ModAction::Update { instance, project } => {
            update(context, &instance, project.as_deref()).await
        }
        ModAction::Enable { instance, target } => toggle(context, &instance, &target, true),
        ModAction::Disable { instance, target } => toggle(context, &instance, &target, false),
        ModAction::Remove { instance, project } => remove(context, &instance, &project),
    }
}

async fn search(context: &Context, query: &str) -> Result<()> {
    let client = ModrinthClient::new(context.client()?);
    let response = client.search(query, None, None, SEARCH_LIMIT).await?;
    let theme = context.theme().current();
    if response.hits.is_empty() {
        let style = Style::stdout(&theme);
        println!("{}", style.muted("no mods found"));
        return Ok(());
    }

    let rows: Vec<Vec<String>> = response
        .hits
        .into_iter()
        .map(|hit| {
            vec![
                hit.slug,
                hit.title,
                hit.downloads.to_string(),
                truncate(&hit.description, DESCRIPTION_MAX_CHARS),
            ]
        })
        .collect();
    let rendered = format::table(&rows, &theme, io::stdout().is_terminal());
    let mut out = io::stdout().lock();
    out.write_all(rendered.as_bytes())?;
    Ok(out.flush()?)
}

fn list(context: &Context, instance_name: &str) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let listed = list_mods(
        &context.paths().instance_mods_dir(&instance.name),
        &context.paths().instance_mods_json(&instance.name),
    )?;
    let theme = context.theme().current();
    if listed.managed.is_empty() && listed.unmanaged.is_empty() {
        let style = Style::stdout(&theme);
        println!("{}", style.muted("no mods installed"));
        return Ok(());
    }

    let mut rows: Vec<Vec<String>> = listed
        .managed
        .into_iter()
        .map(|item| {
            let entry = item.entry;
            let mut row = vec![entry.slug, entry.version_number, entry.filename];
            if entry.dependency {
                row.push("dependency".to_owned());
            }

            if !item.enabled {
                row.push("disabled".to_owned());
            }

            row
        })
        .collect();
    for item in listed.unmanaged {
        let mut row = vec![item.filename, "unmanaged".to_owned()];
        if !item.enabled {
            row.push("disabled".to_owned());
        }

        rows.push(row);
    }

    let rendered = format::table(&rows, &theme, io::stdout().is_terminal());
    let mut out = io::stdout().lock();
    out.write_all(rendered.as_bytes())?;
    Ok(out.flush()?)
}

async fn install(
    context: &Context,
    instance_name: &str,
    project: &str,
    version: Option<&str>,
) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let loader = instance
        .loader
        .as_ref()
        .ok_or_else(|| ModError::VanillaInstance {
            instance: instance.name.clone(),
        })?;
    let theme = context.theme().current();
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let result = ModManager::new(
        context.client()?,
        context.paths().instance_mods_dir(&instance.name),
        context.paths().instance_mods_json(&instance.name),
        &events,
    )
    .install(project, version, &instance.version, loader.kind)
    .await;
    drop(events);
    let outcome = result?;
    let _ = summary.await?;

    let style = Style::stdout(&theme);
    for entry in outcome.installed {
        let label = if entry.dependency {
            "installed dependency"
        } else {
            "installed mod"
        };
        println!(
            "{} {} {}",
            style.info(label),
            style.accent(&entry.slug),
            style.muted(&entry.version_number),
        );
    }

    Ok(())
}

async fn update(context: &Context, instance_name: &str, project: Option<&str>) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let loader = instance
        .loader
        .as_ref()
        .ok_or_else(|| ModError::VanillaInstance {
            instance: instance.name.clone(),
        })?;
    let theme = context.theme().current();
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let result = ModManager::new(
        context.client()?,
        context.paths().instance_mods_dir(&instance.name),
        context.paths().instance_mods_json(&instance.name),
        &events,
    )
    .update(project, &instance.version, loader.kind)
    .await;
    drop(events);
    let outcome = result?;
    let _ = summary.await?;

    let style = Style::stdout(&theme);
    for updated in &outcome.updated {
        println!(
            "{} {} {}",
            style.info("updated"),
            style.accent(&updated.slug),
            style.muted(&format!(
                "{} -> {}",
                updated.from_version, updated.to_version
            )),
        );
    }

    for (slug, reason) in &outcome.skipped {
        println!(
            "{} {} {}",
            style.warning("skipped"),
            style.accent(slug),
            style.muted(reason),
        );
    }

    if outcome.updated.is_empty() && outcome.skipped.is_empty() {
        println!("{}", style.muted("all mods are up to date"));
    }

    Ok(())
}

pub fn toggle_message(
    name: &str,
    enabled: bool,
    changed: bool,
    theme: &Theme,
    colored: bool,
) -> String {
    let style = theme.style(colored);
    if !changed {
        let status = if enabled {
            "is already enabled"
        } else {
            "is already disabled"
        };
        return format!("{} {}", style.accent(name), style.muted(status));
    }

    if enabled {
        format!("{} {}", style.accent(name), style.info("enabled"))
    } else {
        format!("{} {}", style.accent(name), style.error("disabled"))
    }
}

fn toggle(context: &Context, instance_name: &str, target: &str, enabled: bool) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(
        context.client()?,
        context.paths().instance_mods_dir(&instance.name),
        context.paths().instance_mods_json(&instance.name),
        &events,
    );
    let outcome = if enabled {
        manager.enable(target)?
    } else {
        manager.disable(target)?
    };
    let theme = context.theme().current();
    println!(
        "{}",
        toggle_message(
            &outcome.name,
            enabled,
            outcome.changed,
            &theme,
            io::stdout().is_terminal(),
        )
    );
    Ok(())
}

fn remove(context: &Context, instance_name: &str, project: &str) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let (events, _receiver) = unbounded_channel();
    let removed = ModManager::new(
        context.client()?,
        context.paths().instance_mods_dir(&instance.name),
        context.paths().instance_mods_json(&instance.name),
        &events,
    )
    .remove(project)?;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {}",
        style.warning("removed mod"),
        style.accent(&removed.name),
    );
    Ok(())
}

fn installed_mods() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        let instance = ctx.get::<String>("instance");
        let path = ctx.source.paths.instance_mods_json(instance);
        ModManifest::load(&path)
            .map(|manifest| {
                manifest
                    .entries()
                    .iter()
                    .map(|entry| Suggestion::described(&entry.slug, &entry.version_number))
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn removable_mods() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        let instance = ctx.get::<String>("instance");
        let mods_dir = ctx.source.paths.instance_mods_dir(instance);
        let mods_json = ctx.source.paths.instance_mods_json(instance);
        list_mods(&mods_dir, &mods_json)
            .map(|listed| {
                let managed = listed.managed.into_iter().map(|item| {
                    let description = if item.enabled {
                        item.entry.version_number
                    } else {
                        format!("{} · disabled", item.entry.version_number)
                    };
                    Suggestion::described(item.entry.slug, description)
                });
                let unmanaged = listed.unmanaged.into_iter().map(|item| {
                    let description = if item.enabled {
                        "unmanaged"
                    } else {
                        "unmanaged · disabled"
                    };
                    Suggestion::described(item.filename, description)
                });
                managed.chain(unmanaged).collect()
            })
            .unwrap_or_default()
    })
}

fn toggleable_mods(only_enabled: bool) -> Words {
    Words::new().suggests(move |ctx: Ctx| {
        let instance = ctx.get::<String>("instance");
        let mods_dir = ctx.source.paths.instance_mods_dir(instance);
        let mods_json = ctx.source.paths.instance_mods_json(instance);
        list_mods(&mods_dir, &mods_json)
            .map(|listed| {
                let managed = listed
                    .managed
                    .into_iter()
                    .filter(|item| item.enabled == only_enabled)
                    .map(|item| {
                        Suggestion::described(&item.entry.slug, &item.entry.version_number)
                    });
                let unmanaged = listed
                    .unmanaged
                    .into_iter()
                    .filter(|item| item.enabled == only_enabled)
                    .map(|item| Suggestion::described(&item.filename, "unmanaged"));
                managed.chain(unmanaged).collect()
            })
            .unwrap_or_default()
    })
}

fn truncate(text: &str, max_chars: usize) -> String {
    let single_line = text.replace(['\r', '\n'], " ");
    let mut chars = single_line.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...", prefix.trim_end())
    } else {
        prefix
    }
}

pub(crate) fn command() -> Node {
    Command::literal("mod")
        .alias("mods")
        .alias("m")
        .help("Search, install, update, enable, disable, and remove mods")
        .then(
            Command::literal("search")
                .alias("s")
                .alias("find")
                .help("Search mods on Modrinth")
                .then(
                    Command::arg("query", Many::new(Word::new()))
                        .help("Search query")
                        .executes(|ctx| {
                            let query = ctx.get::<Vec<String>>("query").join(" ");
                            Ok(Action::Mod(ModAction::Search { query }))
                        }),
                ),
        )
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List mods installed in an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .executes(|ctx| {
                            Ok(Action::Mod(ModAction::List {
                                instance: string(ctx, "instance"),
                            }))
                        }),
                ),
        )
        .then(
            Command::literal("install")
                .alias("i")
                .alias("add")
                .help("Install a mod from Modrinth into an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .then(
                            Command::arg("mod", Word::new())
                                .help("Modrinth project slug or id")
                                .executes(|ctx| {
                                    Ok(Action::Mod(ModAction::Install {
                                        instance: string(ctx, "instance"),
                                        project: string(ctx, "mod"),
                                        version: None,
                                    }))
                                })
                                .then(
                                    Command::arg("version", Word::new())
                                        .help("Optional version id or version number")
                                        .executes(|ctx| {
                                            Ok(Action::Mod(ModAction::Install {
                                                instance: string(ctx, "instance"),
                                                project: string(ctx, "mod"),
                                                version: Some(string(ctx, "version")),
                                            }))
                                        }),
                                ),
                        ),
                ),
        )
        .then(
            Command::literal("update")
                .alias("up")
                .alias("upgrade")
                .help("Update installed mods in an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .executes(|ctx| {
                            Ok(Action::Mod(ModAction::Update {
                                instance: string(ctx, "instance"),
                                project: None,
                            }))
                        })
                        .then(
                            Command::arg("mod", installed_mods())
                                .help("Installed mod slug or id")
                                .executes(|ctx| {
                                    Ok(Action::Mod(ModAction::Update {
                                        instance: string(ctx, "instance"),
                                        project: Some(string(ctx, "mod")),
                                    }))
                                }),
                        ),
                ),
        )
        .then(
            Command::literal("enable")
                .alias("en")
                .alias("on")
                .help("Enable a disabled mod in an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .then(
                            Command::arg("mod", toggleable_mods(false))
                                .help("Mod slug, project id, or jar filename")
                                .executes(|ctx| {
                                    Ok(Action::Mod(ModAction::Enable {
                                        instance: string(ctx, "instance"),
                                        target: string(ctx, "mod"),
                                    }))
                                }),
                        ),
                ),
        )
        .then(
            Command::literal("disable")
                .alias("dis")
                .alias("off")
                .help("Disable an enabled mod in an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .then(
                            Command::arg("mod", toggleable_mods(true))
                                .help("Mod slug, project id, or jar filename")
                                .executes(|ctx| {
                                    Ok(Action::Mod(ModAction::Disable {
                                        instance: string(ctx, "instance"),
                                        target: string(ctx, "mod"),
                                    }))
                                }),
                        ),
                ),
        )
        .then(
            Command::literal("remove")
                .alias("rm")
                .alias("del")
                .alias("uninstall")
                .help("Remove an installed mod from an instance")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .then(
                            Command::arg("mod", removable_mods())
                                .help("Mod slug, project id, or jar filename")
                                .executes(|ctx| {
                                    Ok(Action::Mod(ModAction::Remove {
                                        instance: string(ctx, "instance"),
                                        project: string(ctx, "mod"),
                                    }))
                                }),
                        ),
                ),
        )
}

use std::{collections::BTreeMap, fs, io};

use anyhow::{Context as _, Result, bail};
use kiri_command::{Command, Suggestion, Word};
use kiri_core::{
    dedicated_server::properties::Properties, game_lock::require_stopped, instance::Instance,
    options::Options, paths::Paths, registry::instance::InstanceRegistry,
};
use kiri_meta::side::Side;
use serde::Serialize;

use crate::{
    command::{
        Ctx, Node, Words,
        action::{Action, OptionsAction},
        instance_argument, print_listing,
        registry::find,
        string,
    },
    context::Context,
    theme::Style,
    ui::json::{self, path_string},
};

#[derive(Serialize)]
struct OptionSetJson<'a> {
    instance: &'a str,
    key: &'a str,
    value: &'a str,
}

#[derive(Serialize)]
struct DefaultSavedJson<'a> {
    instance: &'a str,
    path: String,
}

#[derive(Serialize)]
struct DefaultClearedJson {
    cleared: bool,
}

pub fn execute(context: &Context, action: OptionsAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let paths = context.paths();
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let is_json = context.is_json();
    match action {
        OptionsAction::List { instance, key } => {
            let entries: Vec<(String, String)> = load(paths, find(&instances, &instance)?)?
                .into_iter()
                .filter(|(existing, _)| key.as_ref().is_none_or(|key| key == existing))
                .collect();
            if is_json {
                let map: BTreeMap<String, String> = entries.into_iter().collect();
                return json::print(&map);
            }

            let rows: Vec<Vec<String>> = entries
                .into_iter()
                .map(|(key, value)| vec![key, value])
                .collect();
            print_listing(&rows, "not set", &theme)?;
        }
        OptionsAction::Set {
            instance,
            key,
            value,
        } => {
            let stored = find(&instances, &instance)?;
            let _stopped = require_stopped(paths, stored)?;
            change(paths, stored, &key, &value)?;
            if is_json {
                return json::print(&OptionSetJson {
                    instance: &stored.name,
                    key: &key,
                    value: &value,
                });
            }

            println!(
                "{} {} {} {}",
                style.info("set"),
                style.accent(&key),
                style.muted("to"),
                style.accent(&value),
            );
        }
        OptionsAction::SaveDefault { instance } => {
            let stored = find(&instances, &instance)?;
            if stored.side.is_server() {
                bail!(
                    "{} is a server; only game options can be defaults",
                    stored.name
                );
            }

            let file = paths.instance_options(&stored.id);
            if !file.is_file() {
                bail!("{} has no options yet; launch it once first", stored.name);
            }

            let defaults = paths.default_options();
            Options::load(&file)?.save(&defaults)?;
            if is_json {
                return json::print(&DefaultSavedJson {
                    instance: &stored.name,
                    path: path_string(&defaults),
                });
            }

            println!(
                "{} {}",
                style.info("new instances now start with the options of"),
                style.accent(&stored.name),
            );
        }
        OptionsAction::ClearDefault => {
            let defaults = paths.default_options();
            match fs::remove_file(&defaults) {
                Ok(()) => {}
                Err(source) if source.kind() == io::ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(source)
                        .with_context(|| format!("cannot remove {}", defaults.display()));
                }
            }

            if is_json {
                return json::print(&DefaultClearedJson { cleared: true });
            }

            println!(
                "{}",
                style.info("new instances now start with the options of the game")
            );
        }
    }

    Ok(())
}

fn load(paths: &Paths, instance: &Instance) -> kiri_core::Result<Vec<(String, String)>> {
    match instance.side {
        Side::Client => Options::load(&paths.instance_options(&instance.id)).map(|options| {
            options
                .iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect()
        }),
        Side::Server => {
            Properties::load(&paths.instance_server_properties(&instance.id)).map(|properties| {
                properties
                    .iter()
                    .map(|(key, value)| (key.to_owned(), value))
                    .collect()
            })
        }
    }
}

fn change(paths: &Paths, instance: &Instance, key: &str, value: &str) -> kiri_core::Result<()> {
    match instance.side {
        Side::Client => {
            let file = paths.instance_options(&instance.id);
            let mut options = Options::load(&file)?;
            options.set(key, value)?;
            options.save(&file)
        }
        Side::Server => {
            let file = paths.instance_server_properties(&instance.id);
            let mut properties = Properties::load(&file)?;
            properties.set(key, value)?;
            properties.save(&file)
        }
    }
}

fn option_names() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        ctx.source
            .instance(ctx.get::<String>("instance"))
            .and_then(|instance| load(&ctx.source.paths, instance).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|(key, value)| Suggestion::described(key, value))
            .collect()
    })
}

pub(crate) fn command() -> Node {
    let listing = |ctx: Ctx, key| {
        Action::Options(OptionsAction::List {
            instance: string(ctx, "instance"),
            key,
        })
    };
    Command::literal("options")
        .alias("option")
        .alias("opt")
        .help("Read and change the game options of an instance, or the properties of a server")
        .then(
            Command::literal("list")
                .alias("ls")
                .alias("get")
                .help("Show every option, or one")
                .then(
                    instance_argument()
                        .executes(move |ctx| Ok(listing(ctx, None)))
                        .then(
                            Command::arg("key", option_names())
                                .help("Option name")
                                .executes(move |ctx| Ok(listing(ctx, Some(string(ctx, "key"))))),
                        ),
                ),
        )
        .then(
            Command::literal("set").help("Change an option").then(
                instance_argument().then(
                    Command::arg("key", option_names())
                        .help("Option name")
                        .then(
                            Command::arg("value", Word::new())
                                .help("New value")
                                .executes(|ctx| {
                                    Ok(Action::Options(OptionsAction::Set {
                                        instance: string(ctx, "instance"),
                                        key: string(ctx, "key"),
                                        value: string(ctx, "value"),
                                    }))
                                }),
                        ),
                ),
            ),
        )
        .then(
            Command::literal("save-default")
                .help("Start new instances with the options of this one")
                .then(instance_argument().executes(|ctx| {
                    Ok(Action::Options(OptionsAction::SaveDefault {
                        instance: string(ctx, "instance"),
                    }))
                })),
        )
        .then(
            Command::literal("clear-default")
                .help("Start new instances with the options of the game")
                .executes(|_| Ok(Action::Options(OptionsAction::ClearDefault))),
        )
}

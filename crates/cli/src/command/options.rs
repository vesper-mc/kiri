use std::{fs, io};

use anyhow::{Context as _, Result, bail};
use kiri_command::{Command, Suggestion, Word};
use kiri_core::{
    game_lock::require_stopped, options::Options, registry::instance::InstanceRegistry,
};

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
};

pub fn execute(context: &Context, action: OptionsAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let paths = context.paths();
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    match action {
        OptionsAction::List { instance, key } => {
            let options = Options::load(&paths.instance_options(&find(&instances, &instance)?.id))?;
            let rows: Vec<Vec<String>> = options
                .iter()
                .filter(|(existing, _)| key.as_ref().is_none_or(|key| key == existing))
                .map(|(key, value)| vec![key.to_owned(), value.to_owned()])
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
            let file = paths.instance_options(&stored.id);
            let mut options = Options::load(&file)?;
            options.set(&key, &value)?;
            options.save(&file)?;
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
            let file = paths.instance_options(&stored.id);
            if !file.is_file() {
                bail!("{} has no options yet; launch it once first", stored.name);
            }

            let defaults = paths.default_options();
            Options::load(&file)?.save(&defaults)?;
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

            println!(
                "{}",
                style.info("new instances now start with the options of the game")
            );
        }
    }

    Ok(())
}

fn option_names() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        ctx.source
            .instance(ctx.get::<String>("instance"))
            .and_then(|instance| {
                Options::load(&ctx.source.paths.instance_options(&instance.id)).ok()
            })
            .unwrap_or_default()
            .iter()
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
        .help("Read and change the game options of an instance")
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

use std::io::{self, IsTerminal, Write};

use anyhow::{Result, anyhow, bail};
use kiri_command::Command;
use kiri_core::Error;
use kiri_registry::{PersistedRegistry, nameable::Nameable};
use serde::Serialize;

use crate::{
    command::{
        Ctx, Node, Words,
        action::{Action, RegistryAction},
        confirm::confirm,
        listed::Listed,
        string,
    },
    shell::suggestion,
    theme::{Style, Theme},
    ui::{format, json},
};

#[derive(Serialize)]
struct RemovedNameJson<'a> {
    removed: &'a str,
}

#[derive(Serialize)]
struct RemovedCountJson {
    removed: usize,
}

pub async fn execute<R, Add, J>(
    registry: &mut R,
    action: RegistryAction<Add>,
    removal_needs_confirmation: bool,
    json: bool,
    theme: &Theme,
    to_json: impl Fn(&R::Entry) -> J,
    add: impl AsyncFnOnce(&mut R, Add) -> Result<()>,
) -> Result<()>
where
    R: PersistedRegistry,
    R::Entry: Listed,
    R::Error: Into<Error>,
    J: Serialize,
{
    let style = Style::stdout(theme);
    match action {
        RegistryAction::Add(arguments) => add(registry, arguments).await,
        RegistryAction::Remove { name, yes } => {
            let question = format!("Remove {} {name}?", R::Entry::WHAT);
            if removal_needs_confirmation && !yes && !confirm(&question, theme)? {
                bail!("not removed");
            }

            let removed = registry
                .remove(&name)
                .map_err(|error| with_hint(registry, error, &name))?;
            if json {
                return json::print(&RemovedNameJson {
                    removed: removed.name(),
                });
            }

            println!(
                "{} {}",
                style.warning(&format!("removed {}", R::Entry::WHAT)),
                style.accent(removed.name()),
            );
            Ok(())
        }
        RegistryAction::List => {
            if json {
                let items: Vec<J> = registry.entries().iter().map(to_json).collect();
                return json::print(&items);
            }

            let rows: Vec<Vec<String>> = registry.entries().iter().map(Listed::columns).collect();
            let rendered = format::table(&rows, theme, io::stdout().is_terminal());
            let mut out = io::stdout().lock();
            out.write_all(rendered.as_bytes())?;
            Ok(out.flush()?)
        }
        RegistryAction::Clear { yes } => {
            let question = format!("Remove every {}?", R::Entry::WHAT);
            if !yes && !confirm(&question, theme)? {
                bail!("nothing removed");
            }

            let count = registry.clear().map_err(Into::into)?;
            if json {
                return json::print(&RemovedCountJson { removed: count });
            }

            println!(
                "{}{}{}",
                style.warning("removed "),
                style.accent(&count.to_string()),
                style.warning(&format!(" {}(s)", R::Entry::WHAT)),
            );
            Ok(())
        }
    }
}

pub fn find<'a, R>(registry: &'a R, name: &str) -> Result<&'a R::Entry>
where
    R: PersistedRegistry,
    R::Entry: Listed,
{
    registry.entries().get(name).ok_or_else(|| {
        with_hint(
            registry,
            Error::NotFound {
                what: R::Entry::WHAT,
                name: name.to_owned(),
            },
            name,
        )
    })
}

pub fn with_hint<R>(registry: &R, error: impl Into<Error>, name: &str) -> anyhow::Error
where
    R: PersistedRegistry,
    R::Entry: Listed,
{
    let error = error.into();
    match error {
        Error::NotFound { .. }
        | Error::Auth(kiri_auth::Error::NotFound { .. })
        | Error::Loader(kiri_loader::Error::NotFound { .. }) => anyhow!(
            "{error}\n\n{}",
            suggestion::unknown_entry(registry.entries(), name)
        ),
        other => other.into(),
    }
}

pub(crate) type Wrap<Add> = fn(RegistryAction<Add>) -> Action;

pub(crate) fn yes_flag(executes: impl Fn(Ctx) -> Action + 'static) -> Node {
    Command::literal("--yes")
        .alias("-y")
        .help("Do not ask for confirmation")
        .executes(move |ctx| Ok(executes(ctx)))
}

pub(crate) fn list<Add: 'static>(help: &str, wrap: Wrap<Add>) -> Node {
    Command::literal("list")
        .alias("ls")
        .help(help)
        .executes(move |_| Ok(wrap(RegistryAction::List)))
}

pub(crate) fn remove<Add: 'static>(argument: &'static str, names: Words, wrap: Wrap<Add>) -> Node {
    let removing = move |ctx: Ctx, yes| {
        wrap(RegistryAction::Remove {
            name: string(ctx, argument),
            yes,
        })
    };
    Command::literal("remove")
        .alias("rm")
        .alias("del")
        .help("Remove one")
        .then(
            Command::arg(argument, names)
                .executes(move |ctx| Ok(removing(ctx, false)))
                .then(yes_flag(move |ctx| removing(ctx, true))),
        )
}

pub(crate) fn clear<Add: 'static>(help: &str, wrap: Wrap<Add>) -> Node {
    Command::literal("clear")
        .help(help)
        .executes(move |_| Ok(wrap(RegistryAction::Clear { yes: false })))
        .then(yes_flag(move |_| wrap(RegistryAction::Clear { yes: true })))
}

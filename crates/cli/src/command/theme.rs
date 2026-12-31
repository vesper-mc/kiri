use std::io::{self, IsTerminal, Write};

use anyhow::{Context as _, Result, bail};
use kiri_command::Command;
use serde::Serialize;

use crate::{
    command::{
        Node,
        action::{Action, ThemeAction},
        string, theme_names,
    },
    context::Context,
    shell::suggestion,
    theme::{self, Style, Theme, ThemeEntry, ThemeError},
    ui::json,
};

#[derive(Serialize)]
struct ThemeShowJson<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<&'static str>,
}

#[derive(Serialize)]
struct ThemeListItemJson {
    name: String,
    source: &'static str,
    active: bool,
}

#[derive(Serialize)]
struct ThemeSetJson<'a> {
    name: &'a str,
    source: &'static str,
}

pub fn execute(context: &Context, action: ThemeAction) -> Result<()> {
    match action {
        ThemeAction::Show => show(context),
        ThemeAction::List => list(context, io::stdout().lock(), io::stdout().is_terminal()),
        ThemeAction::Set(name) => set(context, &name),
    }
}

fn show(context: &Context) -> Result<()> {
    let current = context.theme().current();
    let source = theme::load(context.paths(), &current.name)
        .ok()
        .map(|(_, source)| source);
    if context.is_json() {
        return json::print(&ThemeShowJson {
            name: &current.name,
            source: source.map(theme::ThemeSource::as_str),
        });
    }

    let style = Style::stdout(&current);
    match source {
        Some(source) => println!(
            "{} {}",
            style.accent(&current.name),
            style.muted(&format!("({})", source.as_str())),
        ),
        None => println!("{}", style.accent(&current.name)),
    }

    Ok(())
}

pub fn list(context: &Context, mut out: impl Write, colored: bool) -> Result<()> {
    let current = context.theme().current();
    let active = &current.name;
    let entries = theme::list(context.paths());
    if context.is_json() {
        let items: Vec<ThemeListItemJson> = entries
            .into_iter()
            .map(|entry| ThemeListItemJson {
                active: entry.name.eq_ignore_ascii_case(active),
                name: entry.name,
                source: entry.source.as_str(),
            })
            .collect();
        return json::print(&items);
    }

    let style = current.style(colored);
    let name_width = entries
        .iter()
        .map(|entry| entry.name.len())
        .max()
        .unwrap_or(0);
    for entry in entries {
        let is_active = entry.name.eq_ignore_ascii_case(active);
        let marker = if is_active {
            style.prompt("*")
        } else {
            " ".to_owned()
        };
        let padded_name = format!("{:<name_width$}", entry.name);
        let name = if is_active {
            style.accent(&padded_name)
        } else {
            style.text(&padded_name)
        };
        let preview = if colored {
            theme::load(context.paths(), &entry.name)
                .map(|(loaded, _)| format!("  {}", swatches(&loaded)))
                .unwrap_or_default()
        } else {
            String::new()
        };
        writeln!(
            out,
            "{marker} {name}  {}{preview}",
            style.muted(entry.source.as_str()),
        )?;
    }

    Ok(out.flush()?)
}

fn swatches(theme: &Theme) -> String {
    [
        theme.prompt.wrap("●"),
        theme.accent.wrap("●"),
        theme.service.wrap("●"),
        theme.info.wrap("●"),
        theme.warning.wrap("●"),
        theme.error.wrap("●"),
    ]
    .join("")
}

fn set(context: &Context, name: &str) -> Result<()> {
    let (loaded, source) = match theme::load(context.paths(), name) {
        Ok(found) => found,
        Err(error @ ThemeError::NotFound(_)) => {
            let entries = theme::list(context.paths());
            let similar = suggestion::similar(&entries, name, entry_name);
            if !similar.is_empty() {
                let names: Vec<_> = similar
                    .into_iter()
                    .map(|entry| entry.name.as_str())
                    .collect();
                bail!(
                    "{error}\nsimilar themes: {}\nrun `theme list` to see all themes, or add JSON files in {}",
                    names.join(", "),
                    context.paths().themes().display(),
                );
            }

            bail!(
                "{error}\nrun `theme list` to see all themes, or add JSON files in {}",
                context.paths().themes().display(),
            );
        }
        Err(error) => bail!("{error}"),
    };

    theme::save_active(context.paths(), &loaded.name)
        .with_context(|| format!("could not save {}", context.paths().theme_file().display()))?;
    let name = loaded.name.clone();
    if context.is_json() {
        context.theme().set(loaded);
        return json::print(&ThemeSetJson {
            name: &name,
            source: source.as_str(),
        });
    }

    let style = Style::stdout(&loaded);
    let message = format!("{} {}", style.info("theme set to"), style.accent(&name));
    context.theme().set(loaded);
    println!("{message}");
    Ok(())
}

fn entry_name(entry: &ThemeEntry) -> &str {
    &entry.name
}

pub(crate) fn command() -> Node {
    Command::literal("theme")
        .help("Show, list, or switch the CLI color theme")
        .executes(|_| Ok(Action::Theme(ThemeAction::Show)))
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List available bundled and custom themes")
                .executes(|_| Ok(Action::Theme(ThemeAction::List))),
        )
        .then(
            Command::arg("name", theme_names())
                .help("Theme name")
                .executes(|ctx| Ok(Action::Theme(ThemeAction::Set(string(ctx, "name"))))),
        )
}

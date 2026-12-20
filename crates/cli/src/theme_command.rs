use std::io::{self, IsTerminal, Write};

use anyhow::{Context as _, Result, bail};

use crate::{
    action::ThemeAction,
    context::Context,
    suggestion,
    theme::{self, Style, Theme, ThemeEntry},
};

pub fn execute(context: &Context, action: ThemeAction) -> Result<()> {
    match action {
        ThemeAction::Show => show(context),
        ThemeAction::List => list(context, io::stdout().lock(), io::stdout().is_terminal()),
        ThemeAction::Set(name) => set(context, &name),
    }
}

fn show(context: &Context) -> Result<()> {
    let current = context.theme().current();
    let style = Style::stdout(&current);
    match theme::load(context.paths(), &current.name) {
        Ok((_, source)) => println!(
            "{} {}",
            style.accent(&current.name),
            style.muted(&format!("({})", source.as_str())),
        ),
        Err(_) => println!("{}", style.accent(&current.name)),
    }

    Ok(())
}

pub fn list(context: &Context, mut out: impl Write, colored: bool) -> Result<()> {
    let current = context.theme().current();
    let style = current.style(colored);
    let active = &current.name;
    let entries = theme::list(context.paths());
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
    let (loaded, _) = match theme::load(context.paths(), name) {
        Ok(found) => found,
        Err(error) => {
            if error.starts_with("theme not found:") {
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

            bail!("{error}");
        }
    };

    theme::save_active(context.paths(), &loaded.name)
        .with_context(|| format!("could not save {}", context.paths().theme_file().display()))?;
    let name = loaded.name.clone();
    let style = Style::stdout(&loaded);
    let message = format!("{} {}", style.info("theme set to"), style.accent(&name));
    context.theme().set(loaded);
    println!("{message}");
    Ok(())
}

fn entry_name(entry: &ThemeEntry) -> &str {
    &entry.name
}

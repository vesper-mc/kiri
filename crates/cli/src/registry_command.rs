use std::io::{self, IsTerminal, Write};

use anyhow::{Result, anyhow, bail};
use kiri_core::{Error, nameable::Nameable, registry::PersistedRegistry};

use crate::{
    action::RegistryAction,
    confirm::confirm,
    format,
    listed::Listed,
    suggestion,
    theme::{Style, Theme},
};

/// The same four commands for every registry; only `add` differs, so the caller supplies it.
pub async fn execute<R, Add>(
    registry: &mut R,
    action: RegistryAction<Add>,
    removal_needs_confirmation: bool,
    theme: &Theme,
    add: impl AsyncFnOnce(&mut R, Add) -> Result<()>,
) -> Result<()>
where
    R: PersistedRegistry,
    R::Entry: Listed,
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
            println!(
                "{} {}",
                style.warning(&format!("removed {}", R::Entry::WHAT)),
                style.accent(removed.name()),
            );
            Ok(())
        }
        RegistryAction::List => {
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

            let count = registry.clear()?;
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

/// A not-found error gets the names that are similar or exist.
pub fn with_hint<R>(registry: &R, error: Error, name: &str) -> anyhow::Error
where
    R: PersistedRegistry,
    R::Entry: Listed,
{
    match error {
        Error::NotFound { .. } => anyhow!(
            "{error}\n\n{}",
            suggestion::unknown_entry(registry.entries(), name)
        ),
        other => other.into(),
    }
}

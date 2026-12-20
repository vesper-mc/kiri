use std::io::{self, IsTerminal, Write};

use anyhow::{Result, bail};

use crate::theme::{Style, Theme};

pub fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Asks on the terminal; without one the answer has to come from `--yes`.
pub fn confirm(question: &str, theme: &Theme) -> Result<bool> {
    if !io::stdin().is_terminal() {
        bail!("{question} Pass --yes to confirm without a terminal.");
    }

    let style = Style::stderr(theme);
    eprint!("{} {} ", style.warning(question), style.muted("[y/N]"));
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(is_yes(&answer))
}

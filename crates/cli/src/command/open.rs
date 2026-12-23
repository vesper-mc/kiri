use std::{
    ffi::OsStr,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context as _, Result, bail};

const OPENER: &str = if cfg!(windows) {
    "explorer"
} else if cfg!(target_os = "macos") {
    "open"
} else {
    "xdg-open"
};
const FALLBACK_EDITOR: &str = if cfg!(windows) { "notepad" } else { "vi" };

pub fn open(path: &Path) -> Result<()> {
    Command::new(OPENER)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .with_context(|| format!("cannot open {} with {OPENER}", path.display()))
}

pub async fn edit(path: &Path) -> Result<()> {
    let editor = ["VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(|variable| std::env::var(variable).ok())
        .find(|editor| !editor.trim().is_empty())
        .unwrap_or_else(|| FALLBACK_EDITOR.to_owned());
    let (program, arguments) = editor_command(&editor);
    let status = tokio::process::Command::new(program)
        .args(arguments)
        .arg(path)
        .status()
        .await
        .with_context(|| format!("cannot start the editor {program}; set EDITOR to another one"))?;
    if !status.success() {
        bail!("the editor {program} ended with {status}");
    }

    Ok(())
}

pub fn editor_command(editor: &str) -> (&str, impl Iterator<Item = impl AsRef<OsStr>>) {
    let mut words = editor.split_whitespace();
    (words.next().unwrap_or(FALLBACK_EDITOR), words)
}

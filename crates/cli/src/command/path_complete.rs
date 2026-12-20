use std::{
    fs,
    path::{Path, PathBuf},
};

use kiri_command::Suggestion;

pub fn suggest_paths(typed: &str) -> Vec<Suggestion> {
    let raw = typed.strip_prefix(['"', '\'']).unwrap_or(typed);
    let (display_prefix, file_prefix) = split_typed(raw);
    let dir_to_read = expand_home(if display_prefix.is_empty() {
        "."
    } else {
        display_prefix
    });
    let Ok(entries) = fs::read_dir(dir_to_read) else {
        return Vec::new();
    };

    let show_hidden = file_prefix.starts_with('.');
    let file_prefix_lower = file_prefix.to_ascii_lowercase();
    let mut matches: Vec<(bool, Suggestion)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if (!show_hidden && name.starts_with('.'))
                || !name.to_ascii_lowercase().starts_with(&file_prefix_lower)
            {
                return None;
            }

            let is_dir = entry.file_type().ok().is_some_and(|kind| kind.is_dir());
            let suggestion = if is_dir {
                Suggestion::described(format!("{display_prefix}{name}/"), "dir")
            } else {
                Suggestion::new(format!("{display_prefix}{name}"))
            };
            Some((is_dir, suggestion))
        })
        .collect();
    matches.sort_by(|(a_dir, a), (b_dir, b)| {
        b_dir.cmp(a_dir).then_with(|| {
            a.text
                .to_ascii_lowercase()
                .cmp(&b.text.to_ascii_lowercase())
        })
    });
    matches
        .into_iter()
        .map(|(_, suggestion)| suggestion)
        .collect()
}

fn split_typed(raw: &str) -> (&str, &str) {
    if raw.is_empty() {
        return ("", "");
    }

    if raw.ends_with('/') || raw.ends_with(std::path::MAIN_SEPARATOR) {
        return (raw, "");
    }

    match raw.rfind(['/', std::path::MAIN_SEPARATOR]) {
        Some(index) => (&raw[..=index], &raw[index + 1..]),
        None => ("", raw),
    }
}

#[cfg(unix)]
fn expand_home(directory: &str) -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        if directory == "~" || directory == "~/" {
            return PathBuf::from(home);
        }

        if let Some(rest) = directory.strip_prefix("~/") {
            return Path::new(&home).join(rest);
        }
    }

    PathBuf::from(directory)
}

#[cfg(not(unix))]
fn expand_home(directory: &str) -> PathBuf {
    PathBuf::from(directory)
}

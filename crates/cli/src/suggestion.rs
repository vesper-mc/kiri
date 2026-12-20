use std::{fmt::Write, iter};

use kiri_core::registry::Registry;
use kiri_meta::manifest::{VersionEntry, VersionKind, VersionManifest};

use crate::{listed::Listed, version_row::VersionRow};

const MAX_SUGGESTIONS: usize = 10;

pub fn starting_with<'a, T>(items: &'a [T], query: &str, name: impl Fn(&T) -> &str) -> Vec<&'a T> {
    let query = query.as_bytes();
    items
        .iter()
        .filter(|item| {
            name(item)
                .as_bytes()
                .get(..query.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(query))
        })
        .take(MAX_SUGGESTIONS)
        .collect()
}

/// Case-insensitive: entries whose name starts with `query`, or else those that contain it.
pub fn similar<'a, T>(items: &'a [T], query: &str, name: impl Fn(&T) -> &str) -> Vec<&'a T> {
    let prefixed = starting_with(items, query, &name);
    if !prefixed.is_empty() {
        return prefixed;
    }

    let query = query.as_bytes();
    items
        .iter()
        .filter(|item| {
            !query.is_empty()
                && name(item)
                    .as_bytes()
                    .windows(query.len())
                    .any(|window| window.eq_ignore_ascii_case(query))
        })
        .take(MAX_SUGGESTIONS)
        .collect()
}

fn version_id(entry: &VersionEntry) -> &str {
    &entry.id
}

fn without_last_component(version: &str) -> Option<&str> {
    version.rsplit_once('.').map(|(head, _)| head)
}

pub fn unknown_version(manifest: &VersionManifest, query: &str) -> String {
    let mut similar_entries = similar(&manifest.versions, query, version_id);
    if similar_entries.is_empty() {
        similar_entries = iter::successors(without_last_component(query), |head| {
            without_last_component(head)
        })
        .map(|head| starting_with(&manifest.versions, head, version_id))
        .find(|found| !found.is_empty())
        .unwrap_or_default();
    }

    if similar_entries.is_empty() {
        return format!("{}\nsee `versions all` for every version", latest(manifest));
    }

    let mut hint = String::from("similar versions:\n");
    similar_entries.into_iter().for_each(|entry| {
        let _ = writeln!(hint, "  {}", VersionRow(entry));
    });
    hint
}

pub fn choose_version(manifest: &VersionManifest) -> String {
    format!("no version given\n\n{}", latest(manifest))
}

pub fn unknown_entry<T: Listed>(entries: &Registry<T>, query: &str) -> String {
    let all: Vec<&T> = entries.iter().collect();
    let similar_entries = similar(&all, query, name_of::<T>);
    let (heading, shown): (String, Vec<&T>) = if !similar_entries.is_empty() {
        (
            format!("similar {}s:", T::WHAT),
            similar_entries.into_iter().copied().collect(),
        )
    } else if all.is_empty() {
        return format!(
            "there are no {what}s yet; add one with `{what} add`",
            what = T::WHAT
        );
    } else {
        (
            format!("existing {}s:", T::WHAT),
            all.iter().copied().take(MAX_SUGGESTIONS).collect(),
        )
    };

    let mut hint = format!("{heading}\n");
    shown.into_iter().for_each(|entry| {
        let _ = writeln!(hint, "  {}", entry.columns().join("  "));
    });
    hint
}

fn name_of<'a, T: Listed>(entry: &'a &T) -> &'a str {
    entry.name()
}

fn latest(manifest: &VersionManifest) -> String {
    let mut listing = format!(
        "latest release {}, latest snapshot {}\nrecent releases:\n",
        manifest.latest.release, manifest.latest.snapshot
    );
    manifest
        .versions
        .iter()
        .filter(|entry| entry.kind == VersionKind::Release)
        .take(MAX_SUGGESTIONS)
        .for_each(|entry| {
            let _ = writeln!(listing, "  {}", VersionRow(entry));
        });
    listing
}

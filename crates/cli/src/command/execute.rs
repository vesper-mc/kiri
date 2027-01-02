use std::{
    fmt::Display,
    io::{self, BufWriter, IsTerminal, Write},
};

use anyhow::Result;
use kiri_command::{HelpEntry, HelpPage};
use kiri_core::install::versions;
use kiri_loader::{fabric, forge, neoforge, paper, quilt};
use kiri_meta::manifest::VersionKind;
use serde::Serialize;

use crate::{
    command::account,
    command::action::{Action, KindFilter, LoaderKindArg},
    command::backup,
    command::clean,
    command::client,
    command::config_file,
    command::content,
    command::game_file,
    command::install::require_version,
    command::instance,
    command::java,
    command::launch::{launch, run},
    command::loader_tag::{fabric_tag, forge_tags, neoforge_tag, paper_tag, quilt_tag},
    command::login,
    command::manifest,
    command::modpack,
    command::options,
    command::process,
    command::server,
    command::sync,
    command::theme,
    command::version_row::VersionRow,
    command::world,
    context::Context,
    theme::Style,
    ui::{format, json},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VersionJson<'a> {
    id: &'a str,
    #[serde(rename = "type")]
    kind: VersionKind,
    release_time: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LoaderVersionJson<'a> {
    version: &'a str,
    stable: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ForgeVersionJson<'a> {
    version: &'a str,
    maven_version: &'a str,
    recommended: bool,
    latest: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HelpEntryJson<'a> {
    name: &'a str,
    aliases: &'a [String],
    description: Option<&'a str>,
}

impl<'a> From<&'a HelpEntry> for HelpEntryJson<'a> {
    fn from(entry: &'a HelpEntry) -> Self {
        Self {
            name: &entry.name,
            aliases: &entry.aliases,
            description: entry.description.as_deref(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HelpPageJson<'a> {
    path: &'a str,
    aliases: &'a [String],
    description: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unknown: Option<&'a str>,
    usages: &'a [String],
    commands: Vec<HelpEntryJson<'a>>,
    arguments: Vec<HelpEntryJson<'a>>,
    examples: &'a [String],
}

impl<'a> From<&'a HelpPage> for HelpPageJson<'a> {
    fn from(page: &'a HelpPage) -> Self {
        Self {
            path: &page.path,
            aliases: &page.aliases,
            description: page.description.as_deref(),
            unknown: page.unknown.as_deref(),
            usages: &page.usages,
            commands: page.commands.iter().map(HelpEntryJson::from).collect(),
            arguments: page.arguments.iter().map(HelpEntryJson::from).collect(),
            examples: &page.examples,
        }
    }
}

/// Returns the game's exit code for launch/run (`INTERRUPTED` after Ctrl-C, `TIME_LIMIT_REACHED` after `--time-limit`), else 0.
pub async fn execute(context: &Context, action: Action) -> Result<i32> {
    match action {
        Action::Versions(kind) => list_versions(context, kind).await.map(|()| 0),
        Action::Loaders { kind, version } => list_loaders(context, kind, version).await.map(|()| 0),
        Action::Instance(action) => instance::execute(context, action).await.map(|()| 0),
        Action::Backup(action) => backup::execute(context, action).await.map(|()| 0),
        Action::Content(place, action) => {
            content::execute(context, &place, action).await.map(|()| 0)
        }
        Action::World(action) => world::execute(context, action).await.map(|()| 0),
        Action::Client(action) => client::execute(context, action).map(|()| 0),
        Action::Server(action) => server::execute(context, action).map(|()| 0),
        Action::Options(action) => options::execute(context, action).map(|()| 0),
        Action::ConfigFile(action) => config_file::execute(context, action).await.map(|()| 0),
        Action::GameFile(kind, action) => game_file::execute(context, kind, action).map(|()| 0),
        Action::Java(action) => java::execute(context, action).await.map(|()| 0),
        Action::Clean => clean::execute(context).map(|()| 0),
        Action::Modpack(action) => modpack::execute(context, action).await.map(|()| 0),
        Action::Sync(action) => sync::execute(context, action).await.map(|()| 0),
        Action::Manifest(action) => manifest::execute(context, action).map(|()| 0),
        Action::Account(action) => account::execute(context, action).await.map(|()| 0),
        Action::Login(action) => login::execute(context, action).map(|()| 0),
        Action::Theme(action) => theme::execute(context, action).map(|()| 0),
        Action::Launch { instance, flags } => launch(context, &instance, &flags).await,
        Action::Run { version, flags } => run(context, version, &flags).await,
        Action::Ps { instance } => process::execute_ps(context, instance).map(|()| 0),
        Action::Stop(action) => process::execute_stop(context, action).await.map(|()| 0),
        Action::LogTail(action) => game_file::execute_log_tail(context, action)
            .await
            .map(|()| 0),
        Action::Help(page) => {
            if context.is_json() {
                json::print(&HelpPageJson::from(&page))?;
            } else {
                let theme = context.theme().current();
                println!(
                    "{}",
                    format::help(&page, &theme, io::stdout().is_terminal())
                );
            }

            Ok(0)
        }
        Action::Clear | Action::Exit => Ok(0),
    }
}

async fn list_versions(context: &Context, filter: KindFilter) -> Result<()> {
    let manifest = versions::fetch_manifest(context.client()?, context.paths()).await?;
    if context.is_json() {
        let entries: Vec<VersionJson<'_>> = manifest
            .versions
            .iter()
            .filter(|entry| filter.allows(entry.kind))
            .map(|entry| VersionJson {
                id: &entry.id,
                kind: entry.kind,
                release_time: &entry.release_time,
            })
            .collect();
        return json::print(&entries);
    }

    let theme = context.theme().current();
    let colored = io::stdout().is_terminal();
    let mut out = BufWriter::new(io::stdout().lock());
    manifest
        .versions
        .iter()
        .filter(|entry| filter.allows(entry.kind))
        .try_for_each(|entry| writeln!(out, "{}", VersionRow(entry).styled(&theme, colored)))?;
    Ok(out.flush()?)
}

async fn list_loaders(
    context: &Context,
    kind: LoaderKindArg,
    version: Option<String>,
) -> Result<()> {
    let mc_version = require_version(context, version).await?;
    if context.is_json() {
        return match kind {
            LoaderKindArg::Fabric => {
                let versions = fabric::fetch_versions(
                    context.client()?,
                    &context.paths().loader(),
                    &mc_version,
                )
                .await?;
                let entries: Vec<LoaderVersionJson<'_>> = versions
                    .iter()
                    .map(|entry| LoaderVersionJson {
                        version: &entry.version,
                        stable: entry.stable,
                    })
                    .collect();
                json::print(&entries)
            }
            LoaderKindArg::Forge => {
                let versions = forge::fetch_versions(
                    context.client()?,
                    &context.paths().loader(),
                    &mc_version,
                )
                .await?;
                let entries: Vec<ForgeVersionJson<'_>> = versions
                    .iter()
                    .map(|entry| ForgeVersionJson {
                        version: &entry.version,
                        maven_version: &entry.maven_version,
                        recommended: entry.recommended,
                        latest: entry.latest,
                    })
                    .collect();
                json::print(&entries)
            }
            LoaderKindArg::Quilt => {
                let versions = quilt::fetch_versions(
                    context.client()?,
                    &context.paths().loader(),
                    &mc_version,
                )
                .await?;
                let entries: Vec<LoaderVersionJson<'_>> = versions
                    .iter()
                    .map(|entry| LoaderVersionJson {
                        version: &entry.version,
                        stable: entry.stable,
                    })
                    .collect();
                json::print(&entries)
            }
            LoaderKindArg::NeoForge => {
                let versions = neoforge::fetch_versions(
                    context.client()?,
                    &context.paths().loader(),
                    &mc_version,
                )
                .await?;
                let entries: Vec<LoaderVersionJson<'_>> = versions
                    .iter()
                    .map(|entry| LoaderVersionJson {
                        version: &entry.version,
                        stable: entry.stable,
                    })
                    .collect();
                json::print(&entries)
            }
            LoaderKindArg::Paper => {
                let versions = paper::fetch_versions(
                    context.client()?,
                    &context.paths().loader(),
                    &mc_version,
                )
                .await?;
                let entries: Vec<LoaderVersionJson<'_>> = versions
                    .iter()
                    .map(|entry| LoaderVersionJson {
                        version: &entry.version,
                        stable: entry.stable,
                    })
                    .collect();
                json::print(&entries)
            }
        };
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let mut out = BufWriter::new(io::stdout().lock());
    match kind {
        LoaderKindArg::Fabric => {
            let versions =
                fabric::fetch_versions(context.client()?, &context.paths().loader(), &mc_version)
                    .await?;
            for entry in versions {
                write_tagged(&mut out, &entry.version, fabric_tag(&entry), &style)?;
            }
        }
        LoaderKindArg::Forge => {
            let versions =
                forge::fetch_versions(context.client()?, &context.paths().loader(), &mc_version)
                    .await?;
            for entry in versions {
                write_tagged(&mut out, &entry.version, forge_tags(&entry), &style)?;
            }
        }
        LoaderKindArg::Quilt => {
            let versions =
                quilt::fetch_versions(context.client()?, &context.paths().loader(), &mc_version)
                    .await?;
            for entry in versions {
                write_tagged(&mut out, &entry.version, quilt_tag(&entry), &style)?;
            }
        }
        LoaderKindArg::NeoForge => {
            let versions =
                neoforge::fetch_versions(context.client()?, &context.paths().loader(), &mc_version)
                    .await?;
            for entry in versions {
                write_tagged(&mut out, &entry.version, neoforge_tag(&entry), &style)?;
            }
        }
        LoaderKindArg::Paper => {
            let versions =
                paper::fetch_versions(context.client()?, &context.paths().loader(), &mc_version)
                    .await?;
            for entry in versions {
                write_tagged(&mut out, &entry.version, paper_tag(&entry), &style)?;
            }
        }
    }

    Ok(out.flush()?)
}

fn write_tagged(
    out: &mut impl Write,
    version: &str,
    tags: Option<impl Display>,
    style: &Style<'_>,
) -> io::Result<()> {
    match tags {
        Some(tags) => writeln!(
            out,
            "{}  {}",
            style.accent(version),
            style.service(&tags.to_string())
        ),
        None => writeln!(out, "{}", style.accent(version)),
    }
}

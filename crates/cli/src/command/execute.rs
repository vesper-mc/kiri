use std::{
    fmt::Display,
    io::{self, BufWriter, IsTerminal, Write},
};

use anyhow::Result;
use kiri_core::install::versions;
use kiri_loader::{fabric, forge, neoforge, paper, quilt};

use crate::{
    command::account,
    command::action::{Action, KindFilter, LoaderKindArg},
    command::backup,
    command::clean,
    command::config_file,
    command::content,
    command::game_file,
    command::install::require_version,
    command::instance,
    command::launch::{launch, run},
    command::loader_tag::{fabric_tag, forge_tags, neoforge_tag, paper_tag, quilt_tag},
    command::login,
    command::modpack,
    command::options,
    command::server,
    command::theme,
    command::version_row::VersionRow,
    command::world,
    context::Context,
    theme::Style,
    ui::format,
};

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
        Action::Server(action) => server::execute(context, action).map(|()| 0),
        Action::Options(action) => options::execute(context, action).map(|()| 0),
        Action::ConfigFile(action) => config_file::execute(context, action).await.map(|()| 0),
        Action::GameFile(kind, action) => game_file::execute(context, kind, action).map(|()| 0),
        Action::Clean => clean::execute(context).map(|()| 0),
        Action::Modpack(action) => modpack::execute(context, action).await.map(|()| 0),
        Action::Account(action) => account::execute(context, action).await.map(|()| 0),
        Action::Login(action) => login::execute(context, action).map(|()| 0),
        Action::Theme(action) => theme::execute(context, action).map(|()| 0),
        Action::Launch { instance, flags } => launch(context, &instance, &flags).await,
        Action::Run { version, flags } => run(context, version, &flags).await,
        Action::Help(page) => {
            let theme = context.theme().current();
            println!(
                "{}",
                format::help(&page, &theme, io::stdout().is_terminal())
            );
            Ok(0)
        }
        Action::Clear | Action::Exit => Ok(0),
    }
}

async fn list_versions(context: &Context, filter: KindFilter) -> Result<()> {
    let manifest = versions::fetch_manifest(context.client()?, context.paths()).await?;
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

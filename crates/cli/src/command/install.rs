use std::{env, path::Path};

use anyhow::{Result, anyhow};
use kiri_core::{
    Error, install::Installer, install::runtime::RuntimeInstaller, install::versions, launch::java,
    time::StopWatch,
};
use kiri_loader::{
    fabric::{self, FabricInstaller},
    forge::{self, ForgeInstaller},
};
use kiri_meta::{
    loader::Loader,
    manifest::{VersionEntry, VersionManifest},
    version::Version,
};
use kiri_net::event::Event;
use tokio::{
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
    task::JoinHandle,
};

use crate::{
    command::action::LoaderChoice,
    context::Context,
    shell::suggestion,
    theme::{Style, Theme},
    ui::progress::Bar,
    ui::summary::{DownloadSummary, summarize, summarize_with_bar},
};

const LEGACY_RUNTIME_COMPONENT: &str = "jre-legacy";
const LEGACY_JAVA_MAJOR_VERSION: u32 = 8;

pub async fn require_version(context: &Context, version: Option<String>) -> Result<String> {
    match version {
        Some(version) => Ok(version),
        None => {
            let manifest = versions::fetch_manifest(context.client()?, context.paths()).await?;
            Err(anyhow!(suggestion::choose_version(&manifest)))
        }
    }
}

pub async fn install(context: &Context, version: &str) -> Result<Version> {
    let stopwatch = StopWatch::new();
    let client = context.client()?;
    let manifest = versions::fetch_manifest(client, context.paths()).await?;
    let entry = find_version(&manifest, version)?;

    let theme = context.theme().current();
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let installed = Installer::new(client, context.paths(), &events)
        .install(entry)
        .await;
    drop(events);
    let installed = installed?;

    let summary = summary.await?;
    print_installed(version, stopwatch.elapsed().as_secs_f64(), &summary, &theme);
    Ok(installed)
}

pub async fn install_loader(
    context: &Context,
    mc_version: &str,
    choice: &LoaderChoice,
    vanilla: Option<&Version>,
    java_path: Option<&Path>,
) -> Result<Option<Loader>> {
    let stopwatch = StopWatch::new();
    let client = context.client()?;
    let theme = context.theme().current();
    match choice {
        LoaderChoice::Vanilla => Ok(None),
        LoaderChoice::Fabric(requested_version) => {
            let loader_paths = context.paths().loader();
            let versions = fabric::fetch_versions(client, &loader_paths, mc_version).await?;
            let resolved =
                fabric::resolve_version(&versions, requested_version.as_deref(), mc_version)?;
            let (events, receiver) = unbounded_channel();
            let summary = spawn_summary(receiver, theme.clone());
            let installed = FabricInstaller::new(client, &loader_paths, &events)
                .install(mc_version, &resolved.version)
                .await;
            drop(events);
            installed?;

            let summary = summary.await?;
            print_installed(
                &format!("fabric {} for {mc_version}", resolved.version),
                stopwatch.elapsed().as_secs_f64(),
                &summary,
                &theme,
            );
            Ok(Some(Loader::fabric(resolved.version.clone())))
        }
        LoaderChoice::Forge(requested_version) => {
            let java_executable = match java_path {
                Some(path) => path.to_path_buf(),
                None => {
                    let (component, major_version) = vanilla
                        .and_then(|version| version.java_version.as_ref())
                        .map_or(
                            (LEGACY_RUNTIME_COMPONENT, LEGACY_JAVA_MAJOR_VERSION),
                            |java| (java.component.as_str(), java.major_version),
                        );
                    let (events, receiver) = unbounded_channel();
                    let summary = spawn_summary(receiver, theme.clone());
                    let installed = RuntimeInstaller::new(client, context.paths(), &events)
                        .install(component)
                        .await;
                    drop(events);
                    let _ = summary.await?;
                    match installed {
                        Err(Error::RuntimeUnavailable { .. }) => java::find(
                            env::var_os("JAVA_HOME").as_deref(),
                            env::var_os("PATH").as_deref(),
                            major_version,
                        )
                        .await
                        .map(|found| found.executable)?,
                        installed => installed?,
                    }
                }
            };
            let loader_paths = context.paths().loader();
            let versions = forge::fetch_versions(client, &loader_paths, mc_version).await?;
            let resolved =
                forge::resolve_version(&versions, requested_version.as_deref(), mc_version)?;
            let (events, receiver) = unbounded_channel();
            let summary = spawn_summary(receiver, theme.clone());
            let installed = ForgeInstaller::new(client, &loader_paths, &events)
                .install(mc_version, &resolved.version, &java_executable)
                .await;
            drop(events);
            installed?;

            let summary = summary.await?;
            print_installed(
                &format!("forge {} for {mc_version}", resolved.version),
                stopwatch.elapsed().as_secs_f64(),
                &summary,
                &theme,
            );
            Ok(Some(Loader::forge(resolved.version.clone())))
        }
    }
}

fn print_installed(what: &str, seconds: f64, summary: &DownloadSummary, theme: &Theme) {
    let style = Style::stdout(theme);
    let stats = format!(
        " in {seconds:.1} s: {} files downloaded ({:.1} MiB), {} up to date",
        summary.downloaded_files,
        summary.downloaded_mib(),
        summary.skipped_files,
    );
    println!(
        "{} {}{}",
        style.info("installed"),
        style.accent(what),
        style.muted(&stats),
    );
}

pub fn spawn_summary(
    receiver: UnboundedReceiver<Event>,
    theme: Theme,
) -> JoinHandle<DownloadSummary> {
    match Bar::on_terminal(theme) {
        Some(bar) => tokio::spawn(summarize_with_bar(receiver, bar)),
        None => tokio::spawn(summarize(receiver)),
    }
}

fn find_version<'a>(manifest: &'a VersionManifest, id: &str) -> Result<&'a VersionEntry> {
    versions::find_entry(manifest, id)
        .map_err(|error| anyhow!("{error}\n\n{}", suggestion::unknown_version(manifest, id)))
}

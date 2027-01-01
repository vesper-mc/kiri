use std::{
    env,
    path::{Path, PathBuf},
};

use anyhow::{Result, anyhow};
use kiri_core::{
    Error, dedicated_server,
    install::{Installer, runtime::RuntimeInstaller, versions},
    java::{LEGACY_JAVA_MAJOR_VERSION, LEGACY_RUNTIME_COMPONENT},
    launch::java,
    time::StopWatch,
};
use kiri_loader::{
    fabric::{self, FabricInstaller},
    forge::{self, ForgeInstaller},
    neoforge::{self, NeoForgeInstaller},
    paper::{self, PaperInstaller},
    quilt::{self, QuiltInstaller},
};
use kiri_meta::{
    loader::Loader,
    manifest::{VersionEntry, VersionManifest},
    side::Side,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusOutput {
    Stdout,
    Stderr,
}

impl StatusOutput {
    pub fn style(self, theme: &Theme) -> Style<'_> {
        match self {
            Self::Stdout => Style::stdout(theme),
            Self::Stderr => Style::stderr(theme),
        }
    }

    pub fn print(self, line: &str) {
        match self {
            Self::Stdout => println!("{line}"),
            Self::Stderr => eprintln!("{line}"),
        }
    }
}

pub async fn require_version(context: &Context, version: Option<String>) -> Result<String> {
    match version {
        Some(version) => Ok(version),
        None => {
            let manifest = versions::fetch_manifest(context.client()?, context.paths()).await?;
            Err(anyhow!(suggestion::choose_version(&manifest)))
        }
    }
}

pub async fn verify_version(context: &Context, version: &str) -> Result<()> {
    let manifest = versions::fetch_manifest(context.client()?, context.paths()).await?;
    let _ = find_version(&manifest, version)?;
    Ok(())
}

pub async fn install(
    context: &Context,
    version: &str,
    side: Side,
    status: StatusOutput,
) -> Result<Version> {
    let stopwatch = StopWatch::new();
    let client = context.client()?;
    let manifest = versions::fetch_manifest(client, context.paths()).await?;
    let entry = find_version(&manifest, version)?;

    let theme = context.theme().current();
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let installed = Installer::new(client, context.paths(), &events)
        .with_side(side)
        .install(entry)
        .await;
    drop(events);
    let installed = installed?;

    let summary = summary.await?;
    print_installed(
        version,
        stopwatch.elapsed().as_secs_f64(),
        &summary,
        &theme,
        status,
    );
    Ok(installed)
}

pub async fn install_loader(
    context: &Context,
    mc_version: &str,
    side: Side,
    choice: &LoaderChoice,
    vanilla: Option<&Version>,
    java_path: Option<&Path>,
    status: StatusOutput,
) -> Result<Option<Loader>> {
    if let Some(kind) = choice.kind() {
        dedicated_server::ensure_side_supported(kind, side)?;
    }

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
                .with_side(side)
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
                status,
            );
            Ok(Some(Loader::fabric(resolved.version.clone())))
        }
        LoaderChoice::Forge(requested_version) => {
            let java_executable =
                resolve_java_executable(context, vanilla, java_path, &theme).await?;
            let loader_paths = context.paths().loader();
            let versions = forge::fetch_versions(client, &loader_paths, mc_version).await?;
            let resolved =
                forge::resolve_version(&versions, requested_version.as_deref(), mc_version)?;
            let (events, receiver) = unbounded_channel();
            let summary = spawn_summary(receiver, theme.clone());
            let installer = ForgeInstaller::new(client, &loader_paths, &events);
            let installed = if side.is_server() {
                installer
                    .install_server(mc_version, &resolved.version, &java_executable)
                    .await
                    .map(|_| ())
            } else {
                installer
                    .install(mc_version, &resolved.version, &java_executable)
                    .await
                    .map(|_| ())
            };
            drop(events);
            installed?;

            let summary = summary.await?;
            print_installed(
                &format!("forge {} for {mc_version}", resolved.version),
                stopwatch.elapsed().as_secs_f64(),
                &summary,
                &theme,
                status,
            );
            Ok(Some(Loader::forge(resolved.version.clone())))
        }
        LoaderChoice::Quilt(requested_version) => {
            let loader_paths = context.paths().loader();
            let versions = quilt::fetch_versions(client, &loader_paths, mc_version).await?;
            let resolved =
                quilt::resolve_version(&versions, requested_version.as_deref(), mc_version)?;
            let (events, receiver) = unbounded_channel();
            let summary = spawn_summary(receiver, theme.clone());
            let installed = QuiltInstaller::new(client, &loader_paths, &events)
                .with_side(side)
                .install(mc_version, &resolved.version)
                .await;
            drop(events);
            installed?;

            let summary = summary.await?;
            print_installed(
                &format!("quilt {} for {mc_version}", resolved.version),
                stopwatch.elapsed().as_secs_f64(),
                &summary,
                &theme,
                status,
            );
            Ok(Some(Loader::quilt(resolved.version.clone())))
        }
        LoaderChoice::NeoForge(requested_version) => {
            let java_executable =
                resolve_java_executable(context, vanilla, java_path, &theme).await?;
            let loader_paths = context.paths().loader();
            let versions = neoforge::fetch_versions(client, &loader_paths, mc_version).await?;
            let resolved =
                neoforge::resolve_version(&versions, requested_version.as_deref(), mc_version)?;
            let (events, receiver) = unbounded_channel();
            let summary = spawn_summary(receiver, theme.clone());
            let installer = NeoForgeInstaller::new(client, &loader_paths, &events);
            let installed = if side.is_server() {
                installer
                    .install_server(mc_version, &resolved.version, &java_executable)
                    .await
                    .map(|_| ())
            } else {
                installer
                    .install(mc_version, &resolved.version, &java_executable)
                    .await
                    .map(|_| ())
            };
            drop(events);
            installed?;

            let summary = summary.await?;
            print_installed(
                &format!("neoforge {} for {mc_version}", resolved.version),
                stopwatch.elapsed().as_secs_f64(),
                &summary,
                &theme,
                status,
            );
            Ok(Some(Loader::neoforge(resolved.version.clone())))
        }
        LoaderChoice::Paper(requested_version) => {
            let loader_paths = context.paths().loader();
            let versions = paper::fetch_versions(client, &loader_paths, mc_version).await?;
            let resolved =
                paper::resolve_version(&versions, requested_version.as_deref(), mc_version)?;
            let (events, receiver) = unbounded_channel();
            let summary = spawn_summary(receiver, theme.clone());
            let installed = PaperInstaller::new(client, &loader_paths, &events)
                .install(mc_version, &resolved.version)
                .await;
            drop(events);
            installed?;

            let summary = summary.await?;
            print_installed(
                &format!("paper {} for {mc_version}", resolved.version),
                stopwatch.elapsed().as_secs_f64(),
                &summary,
                &theme,
                status,
            );
            Ok(Some(Loader::paper(resolved.version.clone())))
        }
    }
}

async fn resolve_java_executable(
    context: &Context,
    vanilla: Option<&Version>,
    java_path: Option<&Path>,
    theme: &Theme,
) -> Result<PathBuf> {
    if let Some(path) = java_path {
        return Ok(path.to_path_buf());
    }

    let (component, major_version) = vanilla
        .and_then(|version| version.java_version.as_ref())
        .map_or(
            (LEGACY_RUNTIME_COMPONENT, LEGACY_JAVA_MAJOR_VERSION),
            |java| (java.component.as_str(), java.major_version),
        );
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let installed = RuntimeInstaller::new(context.client()?, context.paths(), &events)
        .install(component)
        .await;
    drop(events);
    let _ = summary.await?;
    match installed {
        Err(Error::RuntimeUnavailable { .. }) => java::find_in(
            env::var_os("JAVA_HOME").as_deref(),
            env::var_os("PATH").as_deref(),
            &java::system_jvm_roots(),
            major_version,
        )
        .await
        .map(|found| found.executable)
        .map_err(Into::into),
        installed => installed.map_err(Into::into),
    }
}

fn print_installed(
    what: &str,
    seconds: f64,
    summary: &DownloadSummary,
    theme: &Theme,
    status: StatusOutput,
) {
    let style = status.style(theme);
    let stats = format!(
        " in {seconds:.1} s: {} files downloaded ({:.1} MiB), {} up to date",
        summary.downloaded_files,
        summary.downloaded_mib(),
        summary.skipped_files,
    );
    status.print(&format!(
        "{} {}{}",
        style.info("installed"),
        style.accent(what),
        style.muted(&stats),
    ));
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

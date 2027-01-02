use anyhow::{Result, anyhow};
use kiri_app::{App, Error, progress::Progress};
use kiri_core::{Error as CoreError, install::versions, time::StopWatch};
use tokio::{
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
    time::interval,
};

use crate::{
    command::install::StatusOutput,
    context::Context,
    shell::suggestion,
    theme::Theme,
    ui::{
        progress::{Bar, REDRAW_INTERVAL},
        summary::DownloadSummary,
    },
};

/// The summary only covers the last downloads that `work` started.
pub async fn run_with_summary<T>(
    context: &Context,
    status: StatusOutput,
    work: impl AsyncFnOnce(App<'_>) -> kiri_app::Result<T>,
) -> Result<(T, DownloadSummary)> {
    let client = context.client()?;
    let (progress, receiver) = unbounded_channel();
    let shown = tokio::spawn(show_progress(receiver, context.theme().current(), status));
    let result = work(App::new(client, context.paths(), &progress)).await;
    drop(progress);
    let summary = shown.await?;
    match result {
        Ok(value) => Ok((value, summary)),
        Err(error) => Err(explain(context, error).await),
    }
}

pub async fn run<T>(
    context: &Context,
    status: StatusOutput,
    work: impl AsyncFnOnce(App<'_>) -> kiri_app::Result<T>,
) -> Result<T> {
    let (value, _) = run_with_summary(context, status, work).await?;
    Ok(value)
}

async fn show_progress(
    mut received: UnboundedReceiver<Progress>,
    theme: Theme,
    status: StatusOutput,
) -> DownloadSummary {
    let mut summary = DownloadSummary::default();
    let mut bar = None;
    let mut stopwatch = StopWatch::new();
    let mut redraws = interval(REDRAW_INTERVAL);
    loop {
        tokio::select! {
            progress = received.recv() => match progress {
                Some(Progress::DownloadsStarted) => {
                    summary = DownloadSummary::default();
                    bar = Bar::on_terminal(theme.clone());
                }
                Some(Progress::Download(event)) => summary.apply(&event),
                Some(Progress::Installed { name }) => {
                    bar = None;
                    let seconds = stopwatch.elapsed().as_secs_f64();
                    print_installed(&name, seconds, &summary, &theme, status);
                    stopwatch = StopWatch::new();
                }
                None => return summary,
            },
            _ = redraws.tick() => {
                if let Some(bar) = &mut bar {
                    bar.draw(&summary);
                }
            }
        }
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

async fn explain(context: &Context, error: Error) -> anyhow::Error {
    match error {
        Error::Core(CoreError::NotFound {
            what: "version",
            name,
        }) => explain_unknown_version(context, &name)
            .await
            .unwrap_or_else(|error| error),
        error => unwrap_layer(error),
    }
}

async fn explain_unknown_version(context: &Context, version: &str) -> Result<anyhow::Error> {
    let manifest = versions::fetch_manifest(context.client()?, context.paths()).await?;
    Ok(anyhow!(
        "version not found: {version}\n\n{}",
        suggestion::unknown_version(&manifest, version)
    ))
}

/// `describe` looks for the errors of the lower crates.
pub fn unwrap_layer(error: Error) -> anyhow::Error {
    match error {
        Error::Core(error) => error.into(),
        Error::Mods(error) => error.into(),
        error @ Error::LoaderVersionNotCached { .. } => error.into(),
    }
}

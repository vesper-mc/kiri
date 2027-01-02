use anyhow::{Result, anyhow};
use kiri_core::install::versions;
use kiri_net::event::Event;
use tokio::{sync::mpsc::UnboundedReceiver, task::JoinHandle};

use crate::{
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

pub fn spawn_summary(
    receiver: UnboundedReceiver<Event>,
    theme: Theme,
) -> JoinHandle<DownloadSummary> {
    match Bar::on_terminal(theme) {
        Some(bar) => tokio::spawn(summarize_with_bar(receiver, bar)),
        None => tokio::spawn(summarize(receiver)),
    }
}

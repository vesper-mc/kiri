use kiri_core::event::Event;
use tokio::{sync::mpsc::UnboundedReceiver, time::interval};

use crate::progress::{Bar, REDRAW_INTERVAL};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct DownloadSummary {
    pub planned_files: usize,
    pub planned_bytes: u64,
    pub downloaded_files: usize,
    pub downloaded_bytes: u64,
    pub skipped_files: usize,
    pub skipped_bytes: u64,
}

impl DownloadSummary {
    pub fn apply(&mut self, event: &Event) {
        match event {
            Event::DownloadsPlanned { files, total_size } => {
                self.planned_files += files;
                self.planned_bytes += total_size;
            }
            Event::BytesDownloaded { bytes } => self.downloaded_bytes += bytes,
            Event::BytesDiscarded { bytes } => self.downloaded_bytes -= bytes,
            Event::FileDownloaded => self.downloaded_files += 1,
            Event::FileSkipped { size } => {
                self.skipped_files += 1;
                self.skipped_bytes += size;
            }
        }
    }

    pub fn finished_files(&self) -> usize {
        self.downloaded_files + self.skipped_files
    }

    pub fn finished_bytes(&self) -> u64 {
        self.downloaded_bytes + self.skipped_bytes
    }

    pub fn downloaded_mib(&self) -> f64 {
        mib(self.downloaded_bytes)
    }
}

pub fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// Returns when the sending side is dropped.
pub async fn summarize(mut events: UnboundedReceiver<Event>) -> DownloadSummary {
    let mut summary = DownloadSummary::default();
    while let Some(event) = events.recv().await {
        summary.apply(&event);
    }

    summary
}

/// Like `summarize`, and redraws the bar while events come in. The bar clears itself when dropped.
pub async fn summarize_with_bar<W: std::io::Write>(
    mut events: UnboundedReceiver<Event>,
    mut bar: Bar<W>,
) -> DownloadSummary {
    let mut summary = DownloadSummary::default();
    let mut redraws = interval(REDRAW_INTERVAL);
    loop {
        tokio::select! {
            received = events.recv() => match received {
                Some(event) => summary.apply(&event),
                None => return summary,
            },
            _ = redraws.tick() => bar.draw(&summary),
        }
    }
}

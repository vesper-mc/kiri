use kiri_cli::{
    ui::progress::Bar,
    ui::summary::{DownloadSummary, summarize, summarize_with_bar},
};
use kiri_net::event::Event;
use std::time::Duration;

use tokio::sync::mpsc::unbounded_channel;

async fn summary_of(events: impl IntoIterator<Item = Event>) -> DownloadSummary {
    let (sender, receiver) = unbounded_channel();
    events
        .into_iter()
        .for_each(|event| sender.send(event).unwrap());
    drop(sender);
    summarize(receiver).await
}

#[tokio::test]
async fn no_events_make_an_empty_summary() {
    assert_eq!(summary_of([]).await, DownloadSummary::default());
}

#[tokio::test]
async fn counts_files_and_bytes() {
    let summary = summary_of([
        Event::DownloadsPlanned {
            files: 3,
            total_size: 300,
        },
        Event::BytesDownloaded { bytes: 100 },
        Event::BytesDownloaded { bytes: 50 },
        Event::FileDownloaded,
        Event::FileDownloaded,
        Event::FileSkipped { size: 1000 },
    ])
    .await;

    assert_eq!(
        summary,
        DownloadSummary {
            planned_files: 3,
            planned_bytes: 300,
            downloaded_files: 2,
            downloaded_bytes: 150,
            skipped_files: 1,
            skipped_bytes: 1000,
        }
    );
}

#[tokio::test]
async fn bytes_of_a_failed_attempt_are_taken_back() {
    let summary = summary_of([
        Event::BytesDownloaded { bytes: 100 },
        Event::BytesDiscarded { bytes: 40 },
        Event::BytesDownloaded { bytes: 100 },
        Event::FileDownloaded,
    ])
    .await;

    assert_eq!(summary.downloaded_bytes, 160);
}

#[test]
fn downloaded_mib_converts_from_bytes() {
    let summary = DownloadSummary {
        downloaded_bytes: 3 * 1024 * 1024 / 2,
        ..DownloadSummary::default()
    };

    assert_eq!(summary.downloaded_mib(), 1.5);
}

#[test]
fn finished_counts_include_skipped_files() {
    let summary = DownloadSummary {
        downloaded_files: 2,
        downloaded_bytes: 150,
        skipped_files: 1,
        skipped_bytes: 1000,
        ..DownloadSummary::default()
    };

    assert_eq!(summary.finished_files(), 3);
    assert_eq!(summary.finished_bytes(), 1150);
}

#[test]
fn applying_an_event_updates_the_summary() {
    let mut summary = DownloadSummary::default();
    summary.apply(&Event::BytesDownloaded { bytes: 7 });

    assert_eq!(summary.downloaded_bytes, 7);
}

#[tokio::test]
async fn summarizing_with_a_bar_gives_the_same_summary() {
    let events = [
        Event::DownloadsPlanned {
            files: 2,
            total_size: 300,
        },
        Event::BytesDownloaded { bytes: 100 },
        Event::FileDownloaded,
        Event::FileSkipped { size: 200 },
    ];
    let (sender, receiver) = unbounded_channel();
    events
        .iter()
        .cloned()
        .for_each(|event| sender.send(event).unwrap());
    drop(sender);
    let mut screen = Vec::new();
    let bar = Bar::new(&mut screen, 80, Duration::ZERO);

    let summary = summarize_with_bar(receiver, bar).await;

    assert_eq!(summary, summary_of(events).await);
    assert!(screen.is_empty() || screen.ends_with(b"\r\x1b[2K"));
}

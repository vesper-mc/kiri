mod common;

use std::{fs, path::Path};

use common::{Server, drain, fresh_dir};
use kiri_net::{
    Error,
    download::{
        CheckedDownload, Checksum, Download, bytes_match_sha1, download_all, download_file,
        download_file_checked, file_matches_sha256, read_or_download, verify_all,
        verify_checked_all,
    },
    event::Event,
    http,
};
use ring::digest::{SHA256, digest};
use sha1::{Digest, Sha1};
use tokio::sync::mpsc::unbounded_channel;

const BODY: &str = "minecraft";
const WRONG_BODY: &str = "minecrafT";

fn sha1_hex(contents: &str) -> String {
    hex::encode(Sha1::digest(contents))
}

fn download<'a>(server: &'a Server, path: &Path, sha1: &'a str) -> Download<'a> {
    Download {
        url: server.url.as_str().into(),
        path: path.to_path_buf(),
        sha1: Some(sha1),
        size: Some(BODY.len() as u64),
    }
}

fn part_file_exists(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let prefix = format!("{file_name}.part");
    fs::read_dir(parent)
        .map(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with(&prefix))
            })
        })
        .unwrap_or(false)
}

#[tokio::test]
async fn downloads_into_missing_directories_and_reports_events() {
    let dir = fresh_dir("download-new");
    let path = dir.join("libraries").join("client.jar");
    let server = Server::start(200, BODY).await;
    let sha1 = sha1_hex(BODY);
    let (events, mut receiver) = unbounded_channel();

    download_file(
        &http::client().unwrap(),
        &download(&server, &path, &sha1),
        &events,
    )
    .await
    .unwrap();

    assert_eq!(fs::read_to_string(&path).unwrap(), BODY);
    assert!(!part_file_exists(&path));
    assert_eq!(
        drain(&mut receiver),
        [
            Event::BytesDownloaded {
                bytes: BODY.len() as u64
            },
            Event::FileDownloaded
        ]
    );
}

#[tokio::test]
async fn skips_a_file_that_is_already_present_and_valid() {
    let dir = fresh_dir("download-skip");
    let path = dir.join("client.jar");
    fs::write(&path, BODY).unwrap();
    let server = Server::start(200, WRONG_BODY).await;
    let sha1 = sha1_hex(BODY);
    let (events, mut receiver) = unbounded_channel();

    download_file(
        &http::client().unwrap(),
        &download(&server, &path, &sha1),
        &events,
    )
    .await
    .unwrap();

    assert!(server.requests().is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), BODY);
    assert_eq!(
        drain(&mut receiver),
        [Event::FileSkipped {
            size: BODY.len() as u64
        }]
    );
}

#[tokio::test]
async fn replaces_a_present_file_whose_content_differs_at_the_same_size() {
    let dir = fresh_dir("download-replace");
    let path = dir.join("client.jar");
    fs::write(&path, WRONG_BODY).unwrap();
    let server = Server::start(200, BODY).await;
    let sha1 = sha1_hex(BODY);
    let (events, _receiver) = unbounded_channel();

    download_file(
        &http::client().unwrap(),
        &download(&server, &path, &sha1),
        &events,
    )
    .await
    .unwrap();

    assert_eq!(fs::read_to_string(&path).unwrap(), BODY);
}

#[tokio::test(start_paused = true)]
async fn retries_a_server_error_and_then_succeeds() {
    let dir = fresh_dir("download-retry-server-error");
    let path = dir.join("client.jar");
    let server = Server::sequence(&[(500, ""), (200, BODY)]).await;
    let sha1 = sha1_hex(BODY);
    let (events, _receiver) = unbounded_channel();

    download_file(
        &http::client().unwrap(),
        &download(&server, &path, &sha1),
        &events,
    )
    .await
    .unwrap();

    assert_eq!(server.requests().len(), 2);
    assert_eq!(fs::read_to_string(&path).unwrap(), BODY);
}

#[tokio::test(start_paused = true)]
async fn discards_the_bytes_of_a_corrupt_attempt_before_retrying() {
    let dir = fresh_dir("download-retry-corrupt");
    let path = dir.join("client.jar");
    let server = Server::sequence(&[(200, WRONG_BODY), (200, BODY)]).await;
    let sha1 = sha1_hex(BODY);
    let (events, mut receiver) = unbounded_channel();

    download_file(
        &http::client().unwrap(),
        &download(&server, &path, &sha1),
        &events,
    )
    .await
    .unwrap();

    let bytes = BODY.len() as u64;
    assert_eq!(
        drain(&mut receiver),
        [
            Event::BytesDownloaded { bytes },
            Event::BytesDiscarded { bytes },
            Event::BytesDownloaded { bytes },
            Event::FileDownloaded
        ]
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), BODY);
}

#[tokio::test(start_paused = true)]
async fn gives_up_on_a_persistent_hash_mismatch_and_leaves_nothing_behind() {
    let dir = fresh_dir("download-mismatch");
    let path = dir.join("client.jar");
    let server = Server::start(200, WRONG_BODY).await;
    let sha1 = sha1_hex(BODY);
    let (events, _receiver) = unbounded_channel();

    let error = download_file(
        &http::client().unwrap(),
        &download(&server, &path, &sha1),
        &events,
    )
    .await
    .unwrap_err();

    assert!(matches!(error, Error::HashMismatch { .. }));
    assert!(server.requests().len() > 1);
    assert!(!path.exists());
    assert!(!part_file_exists(&path));
}

#[tokio::test(start_paused = true)]
async fn does_not_retry_a_missing_file() {
    let dir = fresh_dir("download-not-found");
    let path = dir.join("client.jar");
    let server = Server::start(404, "").await;
    let sha1 = sha1_hex(BODY);
    let (events, _receiver) = unbounded_channel();

    let error = download_file(
        &http::client().unwrap(),
        &download(&server, &path, &sha1),
        &events,
    )
    .await
    .unwrap_err();

    assert!(matches!(error, Error::Http { .. }));
    assert_eq!(server.requests().len(), 1);
    assert!(!path.exists());
}

#[tokio::test]
async fn download_all_fetches_every_file_and_announces_the_totals() {
    let dir = fresh_dir("download-all");
    let server = Server::start(200, BODY).await;
    let sha1 = sha1_hex(BODY);
    let paths: Vec<_> = (0..40)
        .map(|index| dir.join(format!("objects/{index}")))
        .collect();
    let downloads: Vec<_> = paths
        .iter()
        .map(|path| download(&server, path, &sha1))
        .collect();
    let (events, mut receiver) = unbounded_channel();

    download_all(&http::client().unwrap(), &downloads, &events)
        .await
        .unwrap();

    assert!(
        paths
            .iter()
            .all(|path| fs::read_to_string(path).unwrap() == BODY)
    );
    let events = drain(&mut receiver);
    assert_eq!(
        events[0],
        Event::DownloadsPlanned {
            files: 40,
            total_size: 40 * BODY.len() as u64
        }
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| **event == Event::FileDownloaded)
            .count(),
        40
    );
}

#[tokio::test(start_paused = true)]
async fn download_all_fails_when_one_file_cannot_be_downloaded() {
    let dir = fresh_dir("download-all-failure");
    let server = Server::start(404, "").await;
    let sha1 = sha1_hex(BODY);
    let path = dir.join("client.jar");
    let downloads = [download(&server, &path, &sha1)];
    let (events, _receiver) = unbounded_channel();

    let result = download_all(&http::client().unwrap(), &downloads, &events).await;

    assert!(matches!(result, Err(Error::Http { .. })));
}

#[tokio::test]
async fn read_or_download_returns_a_valid_file_without_a_request() {
    let dir = fresh_dir("read-or-download-present");
    let path = dir.join("index.json");
    fs::write(&path, BODY).unwrap();
    let server = Server::start(200, WRONG_BODY).await;
    let (events, _receiver) = unbounded_channel();
    let bytes = read_or_download(
        &http::client().unwrap(),
        &server.url,
        &sha1_hex(BODY),
        &path,
        &events,
    )
    .await
    .unwrap();

    assert_eq!(bytes, BODY.as_bytes());
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn read_or_download_fetches_a_missing_file_and_stores_it() {
    let dir = fresh_dir("read-or-download-missing");
    let path = dir.join("nested").join("index.json");
    let server = Server::start(200, BODY).await;
    let (events, _receiver) = unbounded_channel();
    let bytes = read_or_download(
        &http::client().unwrap(),
        &server.url,
        &sha1_hex(BODY),
        &path,
        &events,
    )
    .await
    .unwrap();

    assert_eq!(bytes, BODY.as_bytes());
    assert_eq!(fs::read_to_string(&path).unwrap(), BODY);
}

#[tokio::test]
async fn read_or_download_replaces_a_corrupt_file() {
    let dir = fresh_dir("read-or-download-corrupt");
    let path = dir.join("index.json");
    fs::write(&path, WRONG_BODY).unwrap();
    let server = Server::start(200, BODY).await;
    let (events, _receiver) = unbounded_channel();
    let bytes = read_or_download(
        &http::client().unwrap(),
        &server.url,
        &sha1_hex(BODY),
        &path,
        &events,
    )
    .await
    .unwrap();

    assert_eq!(bytes, BODY.as_bytes());
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn download_without_hash_or_size_skips_non_empty_file_and_fetches_missing() {
    let dir = fresh_dir("download-no-hash");
    let path = dir.join("installer.jar");
    let server = Server::start(200, BODY).await;
    let (events, _receiver) = unbounded_channel();
    let entry = Download {
        url: server.url.as_str().into(),
        path: path.clone(),
        sha1: None,
        size: None,
    };

    download_file(&http::client().unwrap(), &entry, &events)
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), BODY);
    assert_eq!(server.requests().len(), 1);

    download_file(&http::client().unwrap(), &entry, &events)
        .await
        .unwrap();
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn download_without_hash_or_size_replaces_an_empty_file() {
    let dir = fresh_dir("download-no-hash-empty");
    let path = dir.join("installer.jar");
    fs::write(&path, "").unwrap();
    let server = Server::start(200, BODY).await;
    let (events, _receiver) = unbounded_channel();
    let entry = Download {
        url: server.url.as_str().into(),
        path: path.clone(),
        sha1: None,
        size: None,
    };

    download_file(&http::client().unwrap(), &entry, &events)
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), BODY);
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn download_with_hash_and_no_size_verifies_the_hash() {
    let dir = fresh_dir("download-hash-only");
    let path = dir.join("lib.jar");
    let server = Server::start(200, BODY).await;
    let sha1 = sha1_hex(BODY);
    let (events, _receiver) = unbounded_channel();
    let entry = Download {
        url: server.url.as_str().into(),
        path: path.clone(),
        sha1: Some(&sha1),
        size: None,
    };

    download_file(&http::client().unwrap(), &entry, &events)
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), BODY);

    download_file(&http::client().unwrap(), &entry, &events)
        .await
        .unwrap();
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn concurrent_downloads_to_the_same_path_succeed_without_leaving_part_files() {
    let dir = fresh_dir("download-concurrent-same-path");
    let path = dir.join("shared.jar");
    let server = Server::start(200, BODY).await;
    let sha1 = sha1_hex(BODY);
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let first_entry = download(&server, &path, &sha1);
    let second_entry = download(&server, &path, &sha1);

    let (first, second) = tokio::join!(
        download_file(&client, &first_entry, &events),
        download_file(&client, &second_entry, &events),
    );

    first.unwrap();
    second.unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), BODY);
    assert!(!part_file_exists(&path));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[tokio::test]
async fn verify_all_succeeds_and_emits_skipped_events_when_files_match() {
    let dir = fresh_dir("verify-all-ok");
    let first = dir.join("first.jar");
    let second = dir.join("second.jar");
    fs::write(&first, BODY).unwrap();
    fs::write(&second, BODY).unwrap();
    let sha1 = sha1_hex(BODY);
    let downloads = [
        Download {
            url: "http://unused.invalid/first".into(),
            path: first,
            sha1: Some(&sha1),
            size: Some(BODY.len() as u64),
        },
        Download {
            url: "http://unused.invalid/second".into(),
            path: second,
            sha1: Some(&sha1),
            size: Some(BODY.len() as u64),
        },
    ];
    let (events, mut receiver) = unbounded_channel();

    verify_all(&downloads, &events).await.unwrap();

    let events = drain(&mut receiver);
    assert_eq!(
        events[0],
        Event::DownloadsPlanned {
            files: 2,
            total_size: 2 * BODY.len() as u64,
        }
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| **event
                == Event::FileSkipped {
                    size: BODY.len() as u64
                })
            .count(),
        2
    );
}

#[tokio::test]
async fn verify_all_reports_missing_file() {
    let dir = fresh_dir("verify-all-missing");
    let missing = dir.join("missing.jar");
    let sha1 = sha1_hex(BODY);
    let downloads = [Download {
        url: "http://unused.invalid/missing".into(),
        path: missing.clone(),
        sha1: Some(&sha1),
        size: Some(BODY.len() as u64),
    }];
    let (events, _receiver) = unbounded_channel();

    let error = verify_all(&downloads, &events).await.unwrap_err();

    assert!(matches!(error, Error::MissingFile { path } if path == missing));
}

#[tokio::test]
async fn verify_all_reports_hash_and_size_mismatch() {
    let dir = fresh_dir("verify-all-mismatch");
    let wrong_content = dir.join("wrong.jar");
    let wrong_size = dir.join("short.jar");
    fs::write(&wrong_content, WRONG_BODY).unwrap();
    fs::write(&wrong_size, "short").unwrap();
    let sha1 = sha1_hex(BODY);
    let (events, _receiver) = unbounded_channel();

    let content_error = verify_all(
        &[Download {
            url: "http://unused.invalid/wrong".into(),
            path: wrong_content.clone(),
            sha1: Some(&sha1),
            size: Some(BODY.len() as u64),
        }],
        &events,
    )
    .await
    .unwrap_err();
    let size_error = verify_all(
        &[Download {
            url: "http://unused.invalid/short".into(),
            path: wrong_size.clone(),
            sha1: Some(&sha1),
            size: Some(BODY.len() as u64),
        }],
        &events,
    )
    .await
    .unwrap_err();

    assert!(matches!(content_error, Error::HashMismatch { path } if path == wrong_content));
    assert!(matches!(size_error, Error::HashMismatch { path } if path == wrong_size));
}

#[test]
fn bytes_match_sha1_accepts_matching_digest_case_insensitively() {
    let sha1 = sha1_hex(BODY);
    assert!(bytes_match_sha1(BODY.as_bytes(), &sha1));
    assert!(bytes_match_sha1(BODY.as_bytes(), &sha1.to_uppercase()));
    assert!(!bytes_match_sha1(WRONG_BODY.as_bytes(), &sha1));
}

fn sha256_hex(contents: &str) -> String {
    hex::encode(digest(&SHA256, contents.as_bytes()).as_ref())
}

#[tokio::test]
async fn downloads_verifies_and_skips_sha256_checked_files() {
    let dir = fresh_dir("download-sha256");
    let path = dir.join("paper.jar");
    let sha256 = sha256_hex(BODY);
    let server = Server::start(200, BODY).await;
    let (events, mut receiver) = unbounded_channel();
    let download = CheckedDownload {
        url: server.url.as_str().into(),
        path: path.clone(),
        checksum: Some(Checksum::Sha256(&sha256)),
        size: Some(BODY.len() as u64),
    };

    download_file_checked(&http::client().unwrap(), &download, &events)
        .await
        .unwrap();
    assert!(file_matches_sha256(&path, &sha256));
    assert!(file_matches_sha256(&path, &sha256.to_uppercase()));
    assert!(!file_matches_sha256(&path, &sha256_hex(WRONG_BODY)));
    assert_eq!(server.requests().len(), 1);

    download_file_checked(&http::client().unwrap(), &download, &events)
        .await
        .unwrap();
    assert_eq!(server.requests().len(), 1);

    verify_checked_all(&[download], &events).await.unwrap();
    let seen = drain(&mut receiver);
    assert!(seen.contains(&Event::FileDownloaded));
    assert!(seen.contains(&Event::FileSkipped {
        size: BODY.len() as u64
    }));
}

#[tokio::test]
async fn sha256_mismatch_is_rejected_and_leaves_no_file() {
    let dir = fresh_dir("download-sha256-mismatch");
    let path = dir.join("paper.jar");
    let server = Server::start(200, WRONG_BODY).await;
    let sha256 = sha256_hex(BODY);
    let (events, _receiver) = unbounded_channel();
    let download = CheckedDownload {
        url: server.url.as_str().into(),
        path: path.clone(),
        checksum: Some(Checksum::Sha256(&sha256)),
        size: Some(BODY.len() as u64),
    };

    let error = download_file_checked(&http::client().unwrap(), &download, &events)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::HashMismatch { path: err_path } if err_path == path));
    assert!(!path.exists());
    assert!(!part_file_exists(&path));
}

#[tokio::test]
async fn verify_checked_all_reports_sha256_mismatch() {
    let dir = fresh_dir("verify-sha256-mismatch");
    let path = dir.join("paper.jar");
    fs::write(&path, WRONG_BODY).unwrap();
    let sha256 = sha256_hex(BODY);
    let (events, _receiver) = unbounded_channel();
    let download = CheckedDownload {
        url: "http://unused.invalid/paper.jar".into(),
        path: path.clone(),
        checksum: Some(Checksum::Sha256(&sha256)),
        size: Some(BODY.len() as u64),
    };

    let error = verify_checked_all(&[download], &events).await.unwrap_err();
    assert!(matches!(error, Error::HashMismatch { path: err_path } if err_path == path));
}

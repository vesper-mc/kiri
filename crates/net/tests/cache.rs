mod common;

use std::{
    fs::{self, File},
    path::Path,
    time::{Duration, SystemTime},
};

use common::{Server, fresh_dir};
use kiri_net::{Error, cache::load_or_fetch, cache::load_or_fetch_with, http};
use serde::Deserialize;

const MAX_AGE: Duration = Duration::from_secs(600);

#[derive(Debug, Deserialize, PartialEq)]
struct Doc {
    n: u32,
}

fn write_aged(file: &Path, contents: &str, age: Duration) {
    fs::write(file, contents).unwrap();
    File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
}

async fn load(server: &Server, cache_file: &Path) -> Result<Doc, Error> {
    load_or_fetch(&http::client().unwrap(), &server.url, cache_file, MAX_AGE).await
}

#[tokio::test]
async fn fresh_cache_is_returned_without_a_request() {
    let dir = fresh_dir("cache-fresh");
    let cache_file = dir.join("doc.json");
    write_aged(&cache_file, r#"{"n":1}"#, Duration::from_secs(5));
    let server = Server::start(200, r#"{"n":2}"#).await;

    assert_eq!(load(&server, &cache_file).await.unwrap(), Doc { n: 1 });
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn missing_cache_is_fetched_and_stored() {
    let dir = fresh_dir("cache-missing");
    let cache_file = dir.join("nested").join("doc.json");
    let server = Server::start(200, r#"{"n":2}"#).await;

    assert_eq!(load(&server, &cache_file).await.unwrap(), Doc { n: 2 });
    assert_eq!(fs::read_to_string(&cache_file).unwrap(), r#"{"n":2}"#);
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn stale_cache_is_refreshed() {
    let dir = fresh_dir("cache-stale");
    let cache_file = dir.join("doc.json");
    write_aged(&cache_file, r#"{"n":1}"#, Duration::from_secs(3600));
    let server = Server::start(200, r#"{"n":2}"#).await;

    assert_eq!(load(&server, &cache_file).await.unwrap(), Doc { n: 2 });
    assert_eq!(fs::read_to_string(&cache_file).unwrap(), r#"{"n":2}"#);
}

#[tokio::test]
async fn stale_cache_is_used_when_the_fetch_fails() {
    let dir = fresh_dir("cache-fallback");
    let cache_file = dir.join("doc.json");
    write_aged(&cache_file, r#"{"n":1}"#, Duration::from_secs(3600));
    let server = Server::start(500, "").await;

    assert_eq!(load(&server, &cache_file).await.unwrap(), Doc { n: 1 });
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn failed_fetch_without_a_cache_is_an_error() {
    let dir = fresh_dir("cache-no-fallback");
    let server = Server::start(500, "").await;
    let error = load(&server, &dir.join("doc.json")).await.unwrap_err();
    assert!(matches!(error, Error::Http { url, .. } if url == server.url));
}

#[tokio::test]
async fn corrupt_cache_is_moved_aside_and_refetched() {
    let dir = fresh_dir("cache-corrupt");
    let cache_file = dir.join("doc.json");
    write_aged(&cache_file, "not json", Duration::from_secs(5));
    let server = Server::start(200, r#"{"n":2}"#).await;

    assert_eq!(load(&server, &cache_file).await.unwrap(), Doc { n: 2 });
    assert_eq!(fs::read_to_string(&cache_file).unwrap(), r#"{"n":2}"#);

    let broken = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("doc.json.broken-"))
        .count();
    assert_eq!(broken, 1);
}

#[tokio::test]
async fn invalid_response_is_an_error_and_not_cached() {
    let dir = fresh_dir("cache-invalid");
    let cache_file = dir.join("doc.json");
    let server = Server::start(200, "garbage").await;
    let error = load(&server, &cache_file).await.unwrap_err();
    assert!(matches!(error, Error::Json(_)));
    assert!(!cache_file.exists());
}

#[tokio::test]
async fn unwritable_cache_location_does_not_fail_the_load() {
    let dir = fresh_dir("cache-unwritable");
    let blocker = dir.join("blocker");
    fs::write(&blocker, "a file where a directory is needed").unwrap();
    let server = Server::start(200, r#"{"n":2}"#).await;
    let doc = load(&server, &blocker.join("doc.json")).await.unwrap();
    assert_eq!(doc, Doc { n: 2 });
}

#[tokio::test]
async fn load_or_fetch_with_supports_non_json_documents() {
    let dir = fresh_dir("cache-custom-parser");
    let cache_file = dir.join("metadata.xml");
    let server = Server::start(200, "<version>1.20.1</version>").await;

    let text = load_or_fetch_with(
        &http::client().unwrap(),
        &server.url,
        &cache_file,
        MAX_AGE,
        |bytes| Ok(String::from_utf8(bytes.to_vec()).unwrap()),
    )
    .await
    .unwrap();

    assert_eq!(text, "<version>1.20.1</version>");
    assert_eq!(
        fs::read_to_string(&cache_file).unwrap(),
        "<version>1.20.1</version>"
    );
}

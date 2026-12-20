use std::fs;

use crate::common::fresh_dir;
use kiri_core::{
    install::versions::{cached_manifest, fetch_manifest},
    paths::Paths,
};
use kiri_net::http;

#[tokio::test]
async fn fresh_cached_manifest_is_used_without_the_network() {
    let paths = Paths::new(fresh_dir("versions-cached"));
    fs::create_dir_all(paths.cache()).unwrap();
    fs::write(
        paths.cache().join("version_manifest_v2.json"),
        r#"{
            "latest": { "release": "1.20.1", "snapshot": "24w14a" },
            "versions": [{
                "id": "1.20.1",
                "type": "release",
                "url": "https://example.invalid/1.20.1.json",
                "sha1": "0000000000000000000000000000000000000000",
                "releaseTime": "2023-06-12T13:25:51+00:00"
            }]
        }"#,
    )
    .unwrap();

    let manifest = fetch_manifest(&http::client().unwrap(), &paths)
        .await
        .unwrap();

    assert_eq!(manifest.latest.snapshot, "24w14a");
    assert_eq!(manifest.versions.len(), 1);
    assert_eq!(manifest.versions[0].id, "1.20.1");
}

#[test]
fn find_entry_returns_the_entry_with_that_id() {
    let manifest: kiri_meta::manifest::VersionManifest = serde_json::from_str(
        r#"{
            "latest": { "release": "1.20.1", "snapshot": "1.20.1" },
            "versions": [{
                "id": "1.20.1",
                "type": "release",
                "url": "https://example.invalid/1.20.1.json",
                "sha1": "0000000000000000000000000000000000000000",
                "releaseTime": "2023-06-12T13:25:51+00:00"
            }]
        }"#,
    )
    .unwrap();

    assert_eq!(
        kiri_core::install::versions::find_entry(&manifest, "1.20.1")
            .unwrap()
            .url,
        "https://example.invalid/1.20.1.json"
    );
    assert!(matches!(
        kiri_core::install::versions::find_entry(&manifest, "9.9"),
        Err(kiri_core::Error::NotFound {
            what: "version",
            ..
        })
    ));
}

#[test]
fn cached_manifest_is_none_without_a_cache() {
    assert!(cached_manifest(&Paths::new(fresh_dir("versions-no-cache"))).is_none());
}

#[test]
fn cached_manifest_is_none_for_an_unparsable_cache() {
    let paths = Paths::new(fresh_dir("versions-bad-cache"));
    fs::create_dir_all(paths.cache()).unwrap();
    fs::write(paths.cache().join("version_manifest_v2.json"), "{ nope").unwrap();

    assert!(cached_manifest(&paths).is_none());
}

#[test]
fn cached_manifest_returns_the_cache_however_old() {
    let paths = Paths::new(fresh_dir("versions-old-cache"));
    fs::create_dir_all(paths.cache()).unwrap();
    let file = paths.cache().join("version_manifest_v2.json");
    fs::write(
        &file,
        r#"{"latest": {"release": "1.0", "snapshot": "1.0"}, "versions": [{
            "id": "1.0", "type": "release", "url": "https://example.invalid/1.0.json",
            "sha1": "0000000000000000000000000000000000000000",
            "releaseTime": "2020-01-01T00:00:00+00:00"}]}"#,
    )
    .unwrap();
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();

    assert_eq!(cached_manifest(&paths).unwrap().versions[0].id, "1.0");
}

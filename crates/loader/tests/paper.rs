mod common;

use std::{
    fs,
    io::{Cursor, Write},
};

use common::{Server, fresh_dir};
use kiri_loader::{
    Error, LoaderPaths,
    paper::{self, PaperInstaller, PaperVersion},
};
use kiri_meta::{
    loader::LoaderKind,
    profile::{ServerLaunchSpec, ServerProfile},
};
use kiri_net::http;
use ring::digest::{SHA256, digest};
use tokio::sync::mpsc::unbounded_channel;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn sha256_hex(contents: &[u8]) -> String {
    hex::encode(digest(&SHA256, contents).as_ref())
}

fn zip_binary(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, contents) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(contents).unwrap();
    }

    writer.finish().unwrap().into_inner()
}

#[test]
fn resolve_version_prefers_stable_then_first() {
    let versions = vec![
        PaperVersion {
            version: "120".to_owned(),
            build: 120,
            stable: false,
            url: "https://example.invalid/120.jar".to_owned(),
            sha256: None,
            size: None,
        },
        PaperVersion {
            version: "119".to_owned(),
            build: 119,
            stable: true,
            url: "https://example.invalid/119.jar".to_owned(),
            sha256: None,
            size: None,
        },
    ];

    assert_eq!(
        paper::resolve_version(&versions, None, "1.21.4")
            .unwrap()
            .version,
        "119"
    );
    assert_eq!(
        paper::resolve_version(&versions, Some("120"), "1.21.4")
            .unwrap()
            .build,
        120
    );
    assert!(matches!(
        paper::resolve_version(&versions, Some("999"), "1.21.4"),
        Err(Error::NotFound {
            what: "paper build",
            ..
        })
    ));
    assert!(matches!(
        paper::resolve_version(&[], None, "1.21.4"),
        Err(Error::LoaderUnavailable {
            loader: "paper",
            ..
        })
    ));
}

#[tokio::test]
async fn fetch_versions_parses_fill_v3_and_caches_newest_first() {
    let server = Server::routes(|url| {
        let body = serde_json::json!([
            {
                "id": 50,
                "channel": "ALPHA",
                "downloads": {
                    "server:default": {
                        "name": "paper-1.21.4-50.jar",
                        "size": 100,
                        "url": format!("{url}/paper-50.jar"),
                        "checksums": { "sha256": "aaaa" }
                    }
                }
            },
            {
                "id": 52,
                "channel": "STABLE",
                "downloads": {
                    "server:default": {
                        "name": "paper-1.21.4-52.jar",
                        "size": 200,
                        "url": format!("{url}/paper-52.jar"),
                        "checksums": { "sha256": "bbbb" }
                    }
                }
            },
            {
                "id": 53,
                "channel": "RECOMMENDED",
                "downloads": {
                    "server:default": {
                        "name": "paper-1.21.4-53.jar",
                        "size": 201,
                        "url": format!("{url}/paper-53.jar"),
                        "checksums": { "sha256": "cccc" }
                    }
                }
            },
            {
                "id": 54,
                "channel": "STABLE",
                "downloads": {}
            }
        ])
        .to_string();
        vec![(
            "/v3/projects/paper/versions/1.21.4/builds".to_owned(),
            body.into_bytes(),
        )]
    })
    .await;
    let paths = LoaderPaths::new(fresh_dir("paper-versions"));
    let client = http::client().unwrap();

    let versions = paper::fetch_versions_from(&client, &paths, &server.url, "1.21.4")
        .await
        .unwrap();
    let summary: Vec<(&str, bool, Option<u64>)> = versions
        .iter()
        .map(|entry| (entry.version.as_str(), entry.stable, entry.size))
        .collect();
    assert_eq!(
        summary,
        [
            ("53", true, Some(201)),
            ("52", true, Some(200)),
            ("50", false, Some(100))
        ]
    );
    assert_eq!(paper::cached_versions(&paths, "1.21.4"), versions);
}

#[tokio::test]
async fn fetch_versions_maps_404_to_empty_list() {
    let server = Server::routes(|_| Vec::new()).await;
    let paths = LoaderPaths::new(fresh_dir("paper-404"));
    let client = http::client().unwrap();

    let versions = paper::fetch_versions_from(&client, &paths, &server.url, "1.0")
        .await
        .unwrap();
    assert!(versions.is_empty());
    assert!(matches!(
        paper::resolve_version(&versions, None, "1.0"),
        Err(Error::LoaderUnavailable {
            loader: "paper",
            ..
        })
    ));
}

#[tokio::test]
async fn installs_paper_with_sha256_and_seeds_vanilla_cache() {
    let vanilla = b"vanilla-server-jar-bytes";
    let vanilla_sha256 = sha256_hex(vanilla);
    let context =
        format!("{vanilla_sha256}\thttps://piston-data.mojang.com/server.jar\tmojang_1.21.4.jar\n");
    let paper_jar = zip_binary(&[("META-INF/download-context", context.as_bytes())]);
    let paper_sha256 = sha256_hex(&paper_jar);
    let paper_len = paper_jar.len() as u64;

    let server = Server::routes(move |url| {
        let builds = serde_json::json!([{
            "id": 123,
            "channel": "STABLE",
            "downloads": {
                "server:default": {
                    "name": "paper-1.21.4-123.jar",
                    "size": paper_len,
                    "url": format!("{url}/paper-1.21.4-123.jar"),
                    "checksums": { "sha256": paper_sha256 }
                }
            }
        }])
        .to_string();
        vec![
            (
                "/v3/projects/paper/versions/1.21.4/builds".to_owned(),
                builds.into_bytes(),
            ),
            ("/paper-1.21.4-123.jar".to_owned(), paper_jar),
        ]
    })
    .await;

    let paths = LoaderPaths::new(fresh_dir("paper-install"));
    let server_jar = paths.server_jar("1.21.4");
    fs::create_dir_all(server_jar.parent().unwrap()).unwrap();
    fs::write(&server_jar, vanilla).unwrap();

    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let profile = PaperInstaller::new(&client, &paths, &events)
        .with_api_url(&server.url)
        .install("1.21.4", "123")
        .await
        .unwrap();

    assert_eq!(profile.id, "paper-1.21.4-123");
    assert_eq!(
        profile.launch,
        ServerLaunchSpec::BundledJar {
            jar: "loaders/paper/1.21.4/123/paper.jar".to_owned(),
            bundle_dir: "loaders/paper/1.21.4/123/bundle".to_owned(),
        }
    );
    let stored_profile: ServerProfile = serde_json::from_slice(
        &fs::read(
            paths
                .server_profile(LoaderKind::Paper, "1.21.4", "123")
                .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(stored_profile, profile);
    assert_eq!(
        fs::read(
            paths
                .paper_bundle("1.21.4", "123")
                .unwrap()
                .join("cache/mojang_1.21.4.jar")
        )
        .unwrap(),
        vanilla
    );
}

#[tokio::test]
async fn paper_install_rejects_sha256_mismatch() {
    let expected = sha256_hex(b"good-paper-jar");
    let server = Server::routes(move |url| {
        let builds = serde_json::json!([{
            "id": 123,
            "channel": "STABLE",
            "downloads": {
                "server:default": {
                    "name": "paper-1.21.4-123.jar",
                    "size": 14,
                    "url": format!("{url}/paper.jar"),
                    "checksums": { "sha256": expected }
                }
            }
        }])
        .to_string();
        vec![
            (
                "/v3/projects/paper/versions/1.21.4/builds".to_owned(),
                builds.into_bytes(),
            ),
            ("/paper.jar".to_owned(), b"evil-paper-jar".to_vec()),
        ]
    })
    .await;

    let paths = LoaderPaths::new(fresh_dir("paper-mismatch"));
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let error = PaperInstaller::new(&client, &paths, &events)
        .with_api_url(&server.url)
        .install("1.21.4", "123")
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        Error::Net(kiri_net::Error::HashMismatch { .. })
    ));
}

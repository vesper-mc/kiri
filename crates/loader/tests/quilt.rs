mod common;

use std::fs;

use common::{Server, fresh_dir};
use kiri_loader::{
    Error, LoaderPaths,
    quilt::{self, QuiltInstaller, QuiltVersion},
};
use kiri_meta::{loader::LoaderKind, side::Side};
use kiri_net::http;
use sha1::{Digest, Sha1};
use tokio::sync::mpsc::unbounded_channel;

const LIB_BODY: &str = "quilt-loader-jar-contents";

fn sha1_hex(contents: impl AsRef<[u8]>) -> String {
    hex::encode(Sha1::digest(contents))
}

#[test]
fn resolve_version_prefers_stable_then_first() {
    let versions = vec![
        QuiltVersion {
            version: "0.28.0-beta.1".to_owned(),
            stable: false,
        },
        QuiltVersion {
            version: "0.27.1".to_owned(),
            stable: true,
        },
    ];
    assert_eq!(
        quilt::resolve_version(&versions, None, "1.21.1")
            .unwrap()
            .version,
        "0.27.1"
    );
    assert_eq!(
        quilt::resolve_version(&versions, Some("0.28.0-beta.1"), "1.21.1")
            .unwrap()
            .version,
        "0.28.0-beta.1"
    );
    assert!(matches!(
        quilt::resolve_version(&versions, Some("0.1.0"), "1.21.1"),
        Err(Error::NotFound {
            what: "quilt loader",
            ..
        })
    ));
    assert!(matches!(
        quilt::resolve_version(&[], None, "1.21.1"),
        Err(Error::LoaderUnavailable {
            loader: "quilt",
            ..
        })
    ));

    let beta_only = vec![QuiltVersion {
        version: "0.28.0-beta.1".to_owned(),
        stable: false,
    }];
    assert_eq!(
        quilt::resolve_version(&beta_only, None, "1.21.1")
            .unwrap()
            .version,
        "0.28.0-beta.1"
    );
}

#[tokio::test]
async fn fetch_and_install_quilt_downloads_profile_and_libraries_idempotently() {
    let sha1 = sha1_hex(LIB_BODY);
    let server = Server::routes(|url| {
        let loaders = serde_json::json!([
            {
                "loader": {
                    "separator": ".",
                    "build": 2,
                    "maven": "org.quiltmc:quilt-loader:0.28.0-beta.1",
                    "version": "0.28.0-beta.1"
                }
            },
            {
                "loader": {
                    "separator": ".",
                    "build": 1,
                    "maven": "org.quiltmc:quilt-loader:0.27.1",
                    "version": "0.27.1"
                }
            }
        ])
        .to_string();
        let profile = serde_json::json!({
            "id": "quilt-loader-0.27.1-1.21.1",
            "inheritsFrom": "1.21.1",
            "mainClass": "org.quiltmc.loader.impl.launch.knot.KnotClient",
            "libraries": [
                {
                    "name": "org.quiltmc:quilt-loader:0.27.1",
                    "url": format!("{url}/maven/"),
                    "sha1": sha1,
                    "size": LIB_BODY.len()
                }
            ]
        })
        .to_string();
        vec![
            (
                "/v3/versions/loader/1.21.1".to_owned(),
                loaders.into_bytes(),
            ),
            (
                "/v3/versions/loader/1.21.1/0.27.1/profile/json".to_owned(),
                profile.into_bytes(),
            ),
            (
                "/maven/org/quiltmc/quilt-loader/0.27.1/quilt-loader-0.27.1.jar".to_owned(),
                LIB_BODY.as_bytes().to_vec(),
            ),
        ]
    })
    .await;
    let paths = LoaderPaths::new(fresh_dir("quilt-install"));
    let client = http::client().unwrap();
    let versions = quilt::fetch_versions_from(&client, &paths, &server.url, "1.21.1")
        .await
        .unwrap();
    assert_eq!(versions.len(), 2);
    assert!(!versions[0].stable);
    assert!(versions[1].stable);

    let cached = quilt::cached_versions(&paths, "1.21.1");
    assert_eq!(cached, versions);

    let (events, _receiver) = unbounded_channel();
    let installer = QuiltInstaller::new(&client, &paths, &events).with_meta_url(&server.url);
    let profile = installer.install("1.21.1", "0.27.1").await.unwrap();
    assert_eq!(
        profile.main_class.as_deref(),
        Some("org.quiltmc.loader.impl.launch.knot.KnotClient")
    );
    assert!(
        paths
            .loader_profile(LoaderKind::Quilt, "1.21.1", "0.27.1")
            .unwrap()
            .is_file()
    );
    assert_eq!(
        fs::read_to_string(
            paths
                .safe_library("org/quiltmc/quilt-loader/0.27.1/quilt-loader-0.27.1.jar")
                .unwrap()
        )
        .unwrap(),
        LIB_BODY
    );

    let dead_server = Server::routes(|_| Vec::new()).await;
    let offline_installer =
        QuiltInstaller::new(&client, &paths, &events).with_meta_url(&dead_server.url);
    let second = offline_installer.install("1.21.1", "0.27.1").await.unwrap();
    assert_eq!(second.id, "quilt-loader-0.27.1-1.21.1");
}

#[test]
fn cached_versions_is_empty_without_cache_or_unsafe_version() {
    let paths = LoaderPaths::new(fresh_dir("quilt-empty-cache"));
    assert!(quilt::cached_versions(&paths, "1.21.1").is_empty());
    assert!(quilt::cached_versions(&paths, "../bad").is_empty());
}

#[tokio::test]
async fn the_server_side_uses_the_server_profile() {
    let server = Server::routes(|_| {
        vec![(
            "/v3/versions/loader/1.21.1/0.27.1/server/json".to_owned(),
            br#"{"id": "server", "mainClass": "KnotServer", "libraries": []}"#.to_vec(),
        )]
    })
    .await;
    let paths = LoaderPaths::new(fresh_dir("quilt-server-side"));
    let (events, _receiver) = unbounded_channel();

    let profile = QuiltInstaller::new(&http::client().unwrap(), &paths, &events)
        .with_meta_url(&server.url)
        .with_side(Side::Server)
        .install("1.21.1", "0.27.1")
        .await
        .unwrap();

    assert_eq!(profile.main_class.as_deref(), Some("KnotServer"));
    assert!(
        paths
            .side_profile(Side::Server, LoaderKind::Quilt, "1.21.1", "0.27.1")
            .unwrap()
            .is_file()
    );
}

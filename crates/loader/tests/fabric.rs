mod common;

use std::fs;

use common::{Server, fresh_dir};
use kiri_loader::{
    Error, LoaderPaths,
    fabric::{self, FabricInstaller, FabricVersion},
};
use kiri_meta::{loader::LoaderKind, side::Side};
use kiri_net::http;
use sha1::{Digest, Sha1};
use tokio::sync::mpsc::unbounded_channel;

const LIB_BODY: &str = "asm-jar-contents";

fn sha1_hex(contents: impl AsRef<[u8]>) -> String {
    hex::encode(Sha1::digest(contents))
}

#[test]
fn resolve_version_prefers_stable_then_first() {
    let versions = vec![
        FabricVersion {
            version: "0.17.0-beta.1".to_owned(),
            stable: false,
        },
        FabricVersion {
            version: "0.16.9".to_owned(),
            stable: true,
        },
    ];
    assert_eq!(
        fabric::resolve_version(&versions, None, "1.20.1")
            .unwrap()
            .version,
        "0.16.9"
    );
    assert_eq!(
        fabric::resolve_version(&versions, Some("0.17.0-beta.1"), "1.20.1")
            .unwrap()
            .version,
        "0.17.0-beta.1"
    );
    assert!(matches!(
        fabric::resolve_version(&versions, Some("0.1.0"), "1.20.1"),
        Err(Error::NotFound {
            what: "fabric loader",
            ..
        })
    ));
    assert!(matches!(
        fabric::resolve_version(&[], None, "1.20.1"),
        Err(Error::LoaderUnavailable {
            loader: "fabric",
            ..
        })
    ));

    let unstable_only = vec![FabricVersion {
        version: "0.17.0-beta.1".to_owned(),
        stable: false,
    }];
    assert_eq!(
        fabric::resolve_version(&unstable_only, None, "1.20.1")
            .unwrap()
            .version,
        "0.17.0-beta.1"
    );
}

#[tokio::test]
async fn fetch_and_install_fabric_downloads_profile_and_libraries_idempotently() {
    let sha1 = sha1_hex(LIB_BODY);
    let server = Server::routes(|url| {
        let loaders = serde_json::json!([
            { "loader": { "version": "0.16.9", "stable": true } }
        ])
        .to_string();
        let profile = serde_json::json!({
            "id": "fabric-loader-0.16.9-1.20.1",
            "inheritsFrom": "1.20.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": [
                {
                    "name": "org.ow2.asm:asm:9.7.1",
                    "url": format!("{url}/maven/"),
                    "sha1": sha1,
                    "size": LIB_BODY.len()
                }
            ]
        })
        .to_string();
        vec![
            (
                "/v2/versions/loader/1.20.1".to_owned(),
                loaders.into_bytes(),
            ),
            (
                "/v2/versions/loader/1.20.1/0.16.9/profile/json".to_owned(),
                profile.into_bytes(),
            ),
            (
                "/maven/org/ow2/asm/asm/9.7.1/asm-9.7.1.jar".to_owned(),
                LIB_BODY.as_bytes().to_vec(),
            ),
        ]
    })
    .await;
    let paths = LoaderPaths::new(fresh_dir("fabric-install"));
    let client = http::client().unwrap();
    let versions = fabric::fetch_versions_from(&client, &paths, &server.url, "1.20.1")
        .await
        .unwrap();
    assert_eq!(versions.len(), 1);
    assert!(versions[0].stable);

    let (events, _receiver) = unbounded_channel();
    let installer = FabricInstaller::new(&client, &paths, &events).with_meta_url(&server.url);
    let profile = installer.install("1.20.1", "0.16.9").await.unwrap();
    assert_eq!(
        profile.main_class.as_deref(),
        Some("net.fabricmc.loader.impl.launch.knot.KnotClient")
    );
    assert!(
        paths
            .loader_profile(LoaderKind::Fabric, "1.20.1", "0.16.9")
            .unwrap()
            .is_file()
    );
    assert_eq!(
        fs::read_to_string(
            paths
                .libraries()
                .join("org/ow2/asm/asm/9.7.1/asm-9.7.1.jar")
        )
        .unwrap(),
        LIB_BODY
    );
    let request_count = server.requests().len();

    installer.install("1.20.1", "0.16.9").await.unwrap();
    assert_eq!(server.requests().len(), request_count);
}

#[tokio::test]
async fn fabric_installer_rejects_unsafe_library_coordinate() {
    let server = Server::routes(|_| {
        let profile = serde_json::json!({
            "id": "bad",
            "libraries": [
                { "name": "org.ow2:../asm:1.0", "url": "https://example.invalid/" }
            ]
        })
        .to_string();
        vec![(
            "/v2/versions/loader/1.20.1/0.16.9/profile/json".to_owned(),
            profile.into_bytes(),
        )]
    })
    .await;
    let paths = LoaderPaths::new(fresh_dir("fabric-unsafe-lib"));
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();

    let error = FabricInstaller::new(&client, &paths, &events)
        .with_meta_url(&server.url)
        .install("1.20.1", "0.16.9")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::InvalidMavenCoordinate(_)));
}

fn write_loader_cache(paths: &LoaderPaths, game_version: &str, body: &str) {
    fs::create_dir_all(paths.cache()).unwrap();
    fs::write(
        paths
            .cache()
            .join(format!("fabric_loaders_{game_version}.json")),
        body,
    )
    .unwrap();
}

#[test]
fn cached_versions_reads_the_loader_cache_without_network() {
    let paths = LoaderPaths::new(fresh_dir("fabric-cached-versions"));
    write_loader_cache(
        &paths,
        "1.20.1",
        r#"[{"loader":{"version":"0.17.0-beta.1","stable":false}},{"loader":{"version":"0.16.9","stable":true}}]"#,
    );
    assert_eq!(
        fabric::cached_versions(&paths, "1.20.1"),
        [
            FabricVersion {
                version: "0.17.0-beta.1".to_owned(),
                stable: false,
            },
            FabricVersion {
                version: "0.16.9".to_owned(),
                stable: true,
            },
        ]
    );
}

#[test]
fn cached_versions_is_empty_without_a_cache() {
    let paths = LoaderPaths::new(fresh_dir("fabric-cached-versions-missing"));
    assert!(fabric::cached_versions(&paths, "1.20.1").is_empty());
}

#[test]
fn cached_versions_is_empty_for_an_invalid_cache() {
    let paths = LoaderPaths::new(fresh_dir("fabric-cached-versions-invalid"));
    write_loader_cache(&paths, "1.20.1", "not json");
    assert!(fabric::cached_versions(&paths, "1.20.1").is_empty());
}

#[test]
fn cached_versions_is_empty_for_an_unsafe_game_version() {
    let paths = LoaderPaths::new(fresh_dir("fabric-cached-versions-unsafe"));
    assert!(fabric::cached_versions(&paths, "../evil").is_empty());
}

#[tokio::test]
async fn the_server_side_uses_the_server_profile() {
    let server = Server::routes(|_| {
        vec![(
            "/v2/versions/loader/1.20.1/0.16.9/server/json".to_owned(),
            br#"{"id": "server", "mainClass": "KnotServer", "libraries": []}"#.to_vec(),
        )]
    })
    .await;
    let paths = LoaderPaths::new(fresh_dir("fabric-server-side"));
    let (events, _receiver) = unbounded_channel();

    let profile = FabricInstaller::new(&http::client().unwrap(), &paths, &events)
        .with_meta_url(&server.url)
        .with_side(Side::Server)
        .install("1.20.1", "0.16.9")
        .await
        .unwrap();

    assert_eq!(profile.main_class.as_deref(), Some("KnotServer"));
    assert!(
        paths
            .side_profile(Side::Server, LoaderKind::Fabric, "1.20.1", "0.16.9")
            .unwrap()
            .is_file()
    );
}

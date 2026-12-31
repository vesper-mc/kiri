mod common;

use std::fs;

use common::fresh_dir;
use kiri_loader::{Error, LoaderPaths, load_installed, load_installed_server};
use kiri_meta::{
    loader::LoaderKind,
    profile::{ServerLaunchSpec, ServerProfile, VerifiedFile},
    side::Side,
};
use ring::digest::{SHA256, digest};
use sha1::{Digest, Sha1};
use tokio::sync::mpsc::unbounded_channel;

fn sha1_hex(contents: impl AsRef<[u8]>) -> String {
    hex::encode(Sha1::digest(contents))
}

#[tokio::test]
async fn load_installed_verifies_cached_profile_and_libraries_including_local_jars() {
    let dir = fresh_dir("loader-load-installed-ok");
    let paths = LoaderPaths::new(&dir);
    let remote_lib = b"fabric-loader-jar";
    let local_lib = b"patched-client-jar";
    let remote_path = paths
        .libraries()
        .join("net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar");
    let local_path = paths
        .libraries()
        .join("net/neoforged/neoforge/21.1.72/neoforge-21.1.72-client.jar");
    fs::create_dir_all(remote_path.parent().unwrap()).unwrap();
    fs::create_dir_all(local_path.parent().unwrap()).unwrap();
    fs::write(&remote_path, remote_lib).unwrap();
    fs::write(&local_path, local_lib).unwrap();

    let profile_path = paths
        .loader_profile(LoaderKind::Fabric, "1.20.1", "0.16.9")
        .unwrap();
    fs::create_dir_all(profile_path.parent().unwrap()).unwrap();
    let profile_json = serde_json::json!({
        "id": "fabric-loader-0.16.9-1.20.1",
        "inheritsFrom": "1.20.1",
        "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
        "libraries": [
            {
                "name": "net.fabricmc:fabric-loader:0.16.9",
                "url": "http://unused.invalid/maven/",
                "sha1": sha1_hex(remote_lib),
                "size": remote_lib.len()
            },
            {
                "name": "net.neoforged:neoforge:21.1.72:client",
                "downloads": {
                    "artifact": {
                        "path": "net/neoforged/neoforge/21.1.72/neoforge-21.1.72-client.jar",
                        "url": "",
                        "sha1": sha1_hex(local_lib),
                        "size": local_lib.len()
                    }
                }
            }
        ]
    });
    fs::write(
        &profile_path,
        serde_json::to_vec_pretty(&profile_json).unwrap(),
    )
    .unwrap();
    let (events, _receiver) = unbounded_channel();

    let profile = load_installed(
        &paths,
        &events,
        Side::Client,
        LoaderKind::Fabric,
        "1.20.1",
        "0.16.9",
    )
    .await
    .unwrap();

    assert_eq!(profile.id, "fabric-loader-0.16.9-1.20.1");
}

#[tokio::test]
async fn load_installed_reports_not_installed_when_profile_is_missing() {
    let dir = fresh_dir("loader-load-installed-no-profile");
    let paths = LoaderPaths::new(&dir);
    let (events, _receiver) = unbounded_channel();

    let error = load_installed(
        &paths,
        &events,
        Side::Client,
        LoaderKind::Fabric,
        "1.20.1",
        "0.16.9",
    )
    .await
    .unwrap_err();

    assert!(matches!(
        error,
        Error::NotInstalled {
            loader: "fabric",
            game_version,
            loader_version,
        } if game_version == "1.20.1" && loader_version == "0.16.9"
    ));
}

#[tokio::test]
async fn load_installed_reports_missing_library_jar() {
    let dir = fresh_dir("loader-load-installed-missing-lib");
    let paths = LoaderPaths::new(&dir);
    let profile_path = paths
        .loader_profile(LoaderKind::Quilt, "1.21.1", "0.27.1")
        .unwrap();
    fs::create_dir_all(profile_path.parent().unwrap()).unwrap();
    let profile_json = serde_json::json!({
        "id": "quilt-loader-0.27.1-1.21.1",
        "inheritsFrom": "1.21.1",
        "mainClass": "org.quiltmc.loader.impl.launch.knot.KnotClient",
        "libraries": [{
            "name": "org.quiltmc:quilt-loader:0.27.1",
            "url": "http://unused.invalid/maven/",
            "sha1": sha1_hex(b"missing"),
            "size": 7
        }]
    });
    fs::write(
        &profile_path,
        serde_json::to_vec_pretty(&profile_json).unwrap(),
    )
    .unwrap();
    let (events, _receiver) = unbounded_channel();

    let error = load_installed(
        &paths,
        &events,
        Side::Client,
        LoaderKind::Quilt,
        "1.21.1",
        "0.27.1",
    )
    .await
    .unwrap_err();

    assert!(matches!(
        error,
        Error::Net(kiri_net::Error::MissingFile { .. })
    ));
}

#[tokio::test]
async fn load_installed_server_verifies_sha256_and_launch_files() {
    let dir = fresh_dir("loader-load-installed-server");
    let paths = LoaderPaths::new(&dir);
    let jar_path = paths.paper_jar("1.21.4", "123").unwrap();
    fs::create_dir_all(jar_path.parent().unwrap()).unwrap();
    let jar_bytes = b"paper-jar";
    let sha256 = hex::encode(digest(&SHA256, jar_bytes).as_ref());
    fs::write(&jar_path, jar_bytes).unwrap();

    let profile = ServerProfile {
        id: "paper-1.21.4-123".to_owned(),
        java_version: None,
        launch: ServerLaunchSpec::BundledJar {
            jar: "loaders/paper/1.21.4/123/paper.jar".to_owned(),
            bundle_dir: "loaders/paper/1.21.4/123/bundle".to_owned(),
        },
        files: vec![VerifiedFile {
            path: "loaders/paper/1.21.4/123/paper.jar".to_owned(),
            sha1: None,
            sha256: Some(sha256),
            size: Some(jar_bytes.len() as u64),
        }],
    };
    let profile_path = paths
        .server_profile(LoaderKind::Paper, "1.21.4", "123")
        .unwrap();
    fs::write(&profile_path, serde_json::to_vec(&profile).unwrap()).unwrap();
    let (events, _receiver) = unbounded_channel();

    let loaded = load_installed_server(&paths, &events, LoaderKind::Paper, "1.21.4", "123")
        .await
        .unwrap();
    assert_eq!(loaded, profile);

    let missing = load_installed_server(&paths, &events, LoaderKind::Paper, "1.21.4", "999")
        .await
        .unwrap_err();
    assert!(matches!(
        missing,
        Error::NotInstalled {
            loader: "paper",
            ..
        }
    ));

    fs::write(&jar_path, b"corrupted").unwrap();
    let bad = load_installed_server(&paths, &events, LoaderKind::Paper, "1.21.4", "123")
        .await
        .unwrap_err();
    assert!(matches!(
        bad,
        Error::Net(kiri_net::Error::HashMismatch { .. })
    ));

    fs::remove_file(&jar_path).unwrap();
    let gone = load_installed_server(&paths, &events, LoaderKind::Paper, "1.21.4", "123")
        .await
        .unwrap_err();
    assert!(matches!(
        gone,
        Error::Net(kiri_net::Error::MissingFile { .. })
    ));
}

mod common;

use std::fs;

use common::fresh_dir;
use kiri_loader::{Error, LoaderPaths, load_installed};
use kiri_meta::{loader::LoaderKind, side::Side};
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

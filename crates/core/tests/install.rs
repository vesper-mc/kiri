mod common;

#[path = "install/assets.rs"]
mod assets;
#[path = "install/natives.rs"]
mod natives;
#[path = "install/runtime.rs"]
mod runtime;
#[path = "install/versions.rs"]
mod versions;

use std::fs;

use common::{Server, fresh_dir, zip_bytes};
use kiri_core::{Error, install::Installer, paths::Paths};
use kiri_meta::{
    manifest::{VersionEntry, VersionKind},
    side::Side,
};
use kiri_net::http;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::sync::mpsc::unbounded_channel;

const CLIENT: &str = "client jar";
const LIBRARY: &str = "library jar";
const LOG_CONFIG: &str = "<log4j/>";
const ICON: &str = "icon";
const SOUND: &str = "sound";

fn sha1_hex(contents: impl AsRef<[u8]>) -> String {
    hex::encode(Sha1::digest(contents))
}

fn download(url: &str, path: &str, body: impl AsRef<[u8]>) -> Value {
    json!({
        "path": path,
        "url": format!("{url}/{path}"),
        "sha1": sha1_hex(&body),
        "size": body.as_ref().len(),
    })
}

fn object_path(body: &str) -> String {
    let hash = sha1_hex(body);
    format!("{}/{hash}", &hash[..2])
}

fn route(path: &str, body: impl AsRef<[u8]>) -> (String, Vec<u8>) {
    (format!("/{path}"), body.as_ref().to_vec())
}

struct Fixture {
    server: Server,
    entry: VersionEntry,
}

impl Fixture {
    async fn new(virtual_assets: bool) -> Self {
        let natives_jar = zip_bytes(&[("META-INF/MANIFEST.MF", "m"), ("liblwjgl.so", "native")]);
        let mut entry = None;
        let server = Server::routes(|url| {
            let icon_hash = sha1_hex(ICON);
            let sound_hash = sha1_hex(SOUND);
            let asset_index = json!({
                "virtual": virtual_assets,
                "objects": {
                    "icons/icon.png": { "hash": icon_hash, "size": ICON.len() },
                    "icons/copy.png": { "hash": icon_hash, "size": ICON.len() },
                    "sounds/click.ogg": { "hash": sound_hash, "size": SOUND.len() },
                },
            })
            .to_string();
            let native_artifact = download(url, "natives.jar", &natives_jar);
            let version = json!({
                "id": "1.0",
                "type": "release",
                "mainClass": "Main",
                "assets": "legacy",
                "assetIndex": {
                    "id": "legacy",
                    "totalSize": 1,
                    "sha1": sha1_hex(&asset_index),
                    "size": asset_index.len(),
                    "url": format!("{url}/legacy.json"),
                },
                "downloads": { "client": download(url, "client.jar", CLIENT) },
                "logging": { "client": {
                    "argument": "-Dlog4j.configurationFile=${path}",
                    "file": { "id": "client.xml", "sha1": sha1_hex(LOG_CONFIG), "size": LOG_CONFIG.len(), "url": format!("{url}/client.xml") },
                }},
                "libraries": [
                    { "name": "a:plain:1", "downloads": { "artifact": download(url, "plain.jar", LIBRARY) } },
                    { "name": "a:other-os:1", "rules": [{ "action": "allow", "os": { "name": "no-such-os" } }],
                      "downloads": { "artifact": download(url, "other-os.jar", LIBRARY) } },
                    { "name": "a:natives:1",
                      "downloads": { "classifiers": {
                          "natives-linux": native_artifact,
                          "natives-windows": native_artifact,
                          "natives-osx": native_artifact,
                      }},
                      "natives": { "linux": "natives-linux", "windows": "natives-windows", "osx": "natives-osx" },
                      "extract": { "exclude": ["META-INF/"] } },
                ],
            })
            .to_string();
            entry = Some(VersionEntry {
                id: "1.0".into(),
                kind: VersionKind::Release,
                url: format!("{url}/1.0.json"),
                sha1: sha1_hex(&version),
                release_time: "2024-01-01T00:00:00+00:00".into(),
            });

            vec![
                route("1.0.json", &version),
                route("legacy.json", &asset_index),
                route("client.jar", CLIENT),
                route("client.xml", LOG_CONFIG),
                route("plain.jar", LIBRARY),
                route("natives.jar", &natives_jar),
                route(&object_path(ICON), ICON),
                route(&object_path(SOUND), SOUND),
            ]
        })
        .await;

        Self {
            server,
            entry: entry.unwrap(),
        }
    }

    async fn install(&self, paths: &Paths) -> kiri_core::Result<kiri_meta::version::Version> {
        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();
        Installer::new(&client, paths, &events)
            .with_resources_url(&self.server.url)
            .install(&self.entry)
            .await
    }
}

#[tokio::test]
async fn installs_the_client_libraries_and_assets() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("install-all"));
    let version = fixture.install(&paths).await.unwrap();

    assert_eq!(version.id, "1.0");
    assert!(paths.version_json("1.0").exists());
    assert_eq!(
        fs::read_to_string(paths.version_jar("1.0")).unwrap(),
        CLIENT
    );
    assert_eq!(
        fs::read_to_string(paths.library("plain.jar")).unwrap(),
        LIBRARY
    );
    assert!(!paths.assets().join("log_configs").exists());
    assert!(paths.asset_index("legacy").exists());
    assert_eq!(
        fs::read_to_string(paths.asset_object(&sha1_hex(ICON)[..2], &sha1_hex(ICON))).unwrap(),
        ICON
    );
    assert_eq!(
        fs::read_to_string(paths.asset_object(&sha1_hex(SOUND)[..2], &sha1_hex(SOUND))).unwrap(),
        SOUND
    );
}

#[tokio::test]
async fn skips_libraries_whose_rules_do_not_allow_this_host() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("install-rules"));

    fixture.install(&paths).await.unwrap();

    assert!(!paths.library("other-os.jar").exists());
    assert!(
        !fixture
            .server
            .requested_paths()
            .contains(&"/other-os.jar".to_owned())
    );
}

#[tokio::test]
async fn downloads_an_asset_shared_by_several_names_once() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("install-shared-asset"));

    fixture.install(&paths).await.unwrap();

    let icon_path = format!("/{}", object_path(ICON));
    let icon_requests = fixture
        .server
        .requested_paths()
        .iter()
        .filter(|path| **path == icon_path)
        .count();
    assert_eq!(icon_requests, 1);
}

#[tokio::test]
async fn extracts_natives_without_the_excluded_entries() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("install-natives"));

    fixture.install(&paths).await.unwrap();

    assert_eq!(
        fs::read_to_string(paths.natives("1.0").join("liblwjgl.so")).unwrap(),
        "native"
    );
    assert!(!paths.natives("1.0").join("META-INF").exists());
}

#[tokio::test]
async fn a_second_install_downloads_nothing() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("install-idempotent"));
    fixture.install(&paths).await.unwrap();
    let requests_after_first = fixture.server.requests().len();

    fixture.install(&paths).await.unwrap();

    assert_eq!(fixture.server.requests().len(), requests_after_first);
}

#[tokio::test]
async fn repairs_a_corrupt_library_on_reinstall() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("install-repair"));
    fixture.install(&paths).await.unwrap();
    fs::write(paths.library("plain.jar"), "corrupt!!!!").unwrap();

    fixture.install(&paths).await.unwrap();

    assert_eq!(
        fs::read_to_string(paths.library("plain.jar")).unwrap(),
        LIBRARY
    );
}

#[tokio::test]
async fn lays_out_assets_by_name_for_virtual_indexes() {
    let fixture = Fixture::new(true).await;
    let paths = Paths::new(fresh_dir("install-virtual"));

    fixture.install(&paths).await.unwrap();

    assert_eq!(
        fs::read_to_string(paths.legacy_assets("legacy").join("icons/copy.png")).unwrap(),
        ICON
    );
    assert_eq!(
        fs::read_to_string(paths.legacy_assets("legacy").join("sounds/click.ogg")).unwrap(),
        SOUND
    );
}

#[tokio::test]
async fn does_not_lay_out_assets_by_name_for_regular_indexes() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("install-not-virtual"));

    fixture.install(&paths).await.unwrap();

    assert!(
        !paths
            .legacy_assets("legacy")
            .join("icons/icon.png")
            .exists()
    );
}

#[tokio::test(start_paused = true)]
async fn fails_when_a_file_cannot_be_downloaded() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("install-missing-file"));
    let mut entry = fixture.entry.clone();
    entry.url = format!("{}/absent.json", fixture.server.url);

    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let error = Installer::new(&client, &paths, &events)
        .install(&entry)
        .await
        .unwrap_err();

    assert!(matches!(error, Error::Net(kiri_net::Error::Http { .. })));
}

#[tokio::test]
async fn verify_installed_succeeds_without_network_when_files_match() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("verify-installed-ok"));
    fixture.install(&paths).await.unwrap();
    let requests_before = fixture.server.requests().len();

    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let version = Installer::new(&client, &paths, &events)
        .verify_installed("1.0")
        .await
        .unwrap();

    assert_eq!(version.id, "1.0");
    assert_eq!(fixture.server.requests().len(), requests_before);
}

#[tokio::test]
async fn verify_installed_reports_not_installed_when_version_json_is_missing() {
    let paths = Paths::new(fresh_dir("verify-installed-missing-version"));
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();

    let error = Installer::new(&client, &paths, &events)
        .verify_installed("1.20.1")
        .await
        .unwrap_err();

    assert!(matches!(
        error,
        Error::NotInstalled {
            what: "version",
            name,
        } if name == "1.20.1"
    ));
}

#[tokio::test]
async fn verify_installed_reports_missing_client_jar_and_corrupt_asset_index() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("verify-installed-damaged"));
    fixture.install(&paths).await.unwrap();
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();

    fs::remove_file(paths.version_jar("1.0")).unwrap();
    let jar_error = Installer::new(&client, &paths, &events)
        .verify_installed("1.0")
        .await
        .unwrap_err();
    assert!(matches!(
        jar_error,
        Error::Net(kiri_net::Error::MissingFile { .. })
    ));

    fs::write(paths.asset_index("legacy"), "corrupt-index").unwrap();
    let index_error = Installer::new(&client, &paths, &events)
        .verify_installed("1.0")
        .await
        .unwrap_err();
    assert!(matches!(
        index_error,
        Error::Net(kiri_net::Error::HashMismatch { .. })
    ));
}

#[tokio::test]
async fn a_version_without_a_server_cannot_be_installed_as_one() {
    let fixture = Fixture::new(false).await;
    let paths = Paths::new(fresh_dir("install-no-server"));
    let (events, _receiver) = unbounded_channel();

    let error = Installer::new(&http::client().unwrap(), &paths, &events)
        .with_side(Side::Server)
        .install(&fixture.entry)
        .await
        .unwrap_err();

    assert!(matches!(error, Error::ServerUnavailable { .. }));
}

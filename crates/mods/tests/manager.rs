mod common;

use std::{
    fs,
    sync::{Arc, Mutex},
};

use kiri_meta::loader::LoaderKind;
use kiri_mods::{Error, manager::ModManager, manifest::ModManifest};
use tokio::sync::mpsc::unbounded_channel;

fn version_entry(
    id: &str,
    project_id: &str,
    number: &str,
    filename: &str,
    url: &str,
    bytes: &[u8],
    dependencies: &str,
) -> String {
    format!(
        r#"{{
            "id": "{id}",
            "project_id": "{project_id}",
            "name": "{project_id} {number}",
            "version_number": "{number}",
            "game_versions": ["1.20.1"],
            "loaders": ["fabric"],
            "version_type": "release",
            "date_published": "2024-01-01T00:00:00Z",
            "files": [{{
                "hashes": {{ "sha1": "{sha1}" }},
                "url": "{url}",
                "filename": "{filename}",
                "primary": true,
                "size": {size}
            }}],
            "dependencies": {dependencies}
        }}"#,
        sha1 = common::sha1_hex(bytes),
        size = bytes.len(),
    )
}

#[tokio::test]
async fn install_downloads_mod_and_required_dependency_with_cycle_protection() {
    let dir = common::fresh_dir("mods_install_deps");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let root_bytes = b"root-jar-content";
    let dep_bytes = b"dep-jar-content";

    let base_url = Arc::new(Mutex::new(String::new()));
    let server = {
        let base_url = Arc::clone(&base_url);
        common::Server::serve(move |path| {
            let base = base_url.lock().unwrap().clone();
            let path = path.split('?').next().unwrap_or(path);
            match path {
                "/project/sodium" | "/project/p-root" => (
                    200,
                    br#"{"id":"p-root","slug":"sodium","title":"Sodium","description":"d","project_type":"mod"}"#.to_vec(),
                ),
                "/project/p-dep" => (
                    200,
                    br#"{"id":"p-dep","slug":"fabric-api","title":"Fabric API","description":"d","project_type":"mod"}"#.to_vec(),
                ),
                "/project/p-root/version" => {
                    let body = format!(
                        "[{}]",
                        version_entry(
                            "v-root-1",
                            "p-root",
                            "1.0.0",
                            "sodium-1.0.0.jar",
                            &format!("{base}/files/sodium-1.0.0.jar"),
                            root_bytes,
                            r#"[{"project_id":"p-dep","dependency_type":"required"}]"#,
                        )
                    );
                    (200, body.into_bytes())
                }
                "/project/p-dep/version" => {
                    let body = format!(
                        "[{}]",
                        version_entry(
                            "v-dep-1",
                            "p-dep",
                            "0.90.0",
                            "fabric-api-0.90.0.jar",
                            &format!("{base}/files/fabric-api-0.90.0.jar"),
                            dep_bytes,
                            r#"[{"project_id":"p-root","dependency_type":"required"}]"#,
                        )
                    );
                    (200, body.into_bytes())
                }
                "/files/sodium-1.0.0.jar" => (200, root_bytes.to_vec()),
                "/files/fabric-api-0.90.0.jar" => (200, dep_bytes.to_vec()),
                _ => (404, b"missing".to_vec()),
            }
        })
        .await
    };
    *base_url.lock().unwrap() = server.url.clone();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(&http, mods_dir.clone(), manifest_path.clone(), &events)
        .with_base_url(&server.url);

    let outcome = manager
        .install("sodium", None, "1.20.1", LoaderKind::Fabric)
        .await
        .unwrap();
    assert_eq!(outcome.installed.len(), 2);
    assert!(!outcome.installed[0].dependency);
    assert!(outcome.installed[1].dependency);
    assert_eq!(
        fs::read(mods_dir.join("sodium-1.0.0.jar")).unwrap(),
        root_bytes
    );
    assert_eq!(
        fs::read(mods_dir.join("fabric-api-0.90.0.jar")).unwrap(),
        dep_bytes
    );

    let manifest = ModManifest::load(&manifest_path).unwrap();
    assert_eq!(manifest.entries().iter().count(), 2);
}

#[tokio::test]
async fn install_rejects_non_mod_and_unsafe_filenames() {
    let dir = common::fresh_dir("mods_reject_invalid");
    let base_url = Arc::new(Mutex::new(String::new()));
    let server = {
        let base_url = Arc::clone(&base_url);
        common::Server::serve(move |path| {
            let base = base_url.lock().unwrap().clone();
            let path = path.split('?').next().unwrap_or(path);
            match path {
                "/project/pack" => (
                    200,
                    br#"{"id":"p-pack","slug":"pack","title":"Pack","description":"d","project_type":"modpack"}"#.to_vec(),
                ),
                "/project/evil" => (
                    200,
                    br#"{"id":"p-evil","slug":"evil","title":"Evil","description":"d","project_type":"mod"}"#.to_vec(),
                ),
                "/project/p-evil/version" => {
                    let body = format!(
                        "[{}]",
                        version_entry(
                            "v-evil",
                            "p-evil",
                            "1.0.0",
                            "../escape.jar",
                            &format!("{base}/files/evil.jar"),
                            b"x",
                            "[]",
                        )
                    );
                    (200, body.into_bytes())
                }
                _ => (404, b"missing".to_vec()),
            }
        })
        .await
    };
    *base_url.lock().unwrap() = server.url.clone();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(&http, dir.join("mods"), dir.join("mods.json"), &events)
        .with_base_url(&server.url);

    let non_mod = manager
        .install("pack", None, "1.20.1", LoaderKind::Fabric)
        .await
        .unwrap_err();
    assert!(matches!(non_mod, Error::NotAMod { .. }));

    let unsafe_path = manager
        .install("evil", None, "1.20.1", LoaderKind::Fabric)
        .await
        .unwrap_err();
    assert!(matches!(unsafe_path, Error::UnsafePath(_)));
}

#[tokio::test]
async fn list_update_and_remove_manage_jars_and_manifest() {
    let dir = common::fresh_dir("mods_lifecycle");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let jar_v1 = b"sodium-v1";
    let jar_v2 = b"sodium-v2";
    let old_only = b"old-only";
    let latest_version = Arc::new(Mutex::new(1_u8));
    let base_url = Arc::new(Mutex::new(String::new()));

    let server = {
        let latest_version = Arc::clone(&latest_version);
        let base_url = Arc::clone(&base_url);
        common::Server::serve(move |path| {
            let base = base_url.lock().unwrap().clone();
            let path = path.split('?').next().unwrap_or(path);
            let current = *latest_version.lock().unwrap();
            match path {
                "/project/sodium" => (
                    200,
                    br#"{"id":"p-sod","slug":"sodium","title":"Sodium","description":"d","project_type":"mod"}"#.to_vec(),
                ),
                "/project/legacy" => (
                    200,
                    br#"{"id":"p-leg","slug":"legacy","title":"Legacy","description":"d","project_type":"mod"}"#.to_vec(),
                ),
                "/project/p-sod/version" => {
                    let body = if current == 1 {
                        format!(
                            "[{}]",
                            version_entry(
                                "v1",
                                "p-sod",
                                "1.0.0",
                                "sodium-1.0.0.jar",
                                &format!("{base}/files/sodium-1.0.0.jar"),
                                jar_v1,
                                "[]",
                            )
                        )
                    } else {
                        format!(
                            "[{}]",
                            version_entry(
                                "v2",
                                "p-sod",
                                "2.0.0",
                                "sodium-2.0.0.jar",
                                &format!("{base}/files/sodium-2.0.0.jar"),
                                jar_v2,
                                "[]",
                            )
                        )
                    };
                    (200, body.into_bytes())
                }
                "/project/p-leg/version" => {
                    if current == 1 {
                        let body = format!(
                            "[{}]",
                            version_entry(
                                "l1",
                                "p-leg",
                                "0.1.0",
                                "legacy-0.1.0.jar",
                                &format!("{base}/files/legacy-0.1.0.jar"),
                                old_only,
                                "[]",
                            )
                        );
                        (200, body.into_bytes())
                    } else {
                        (200, b"[]".to_vec())
                    }
                }
                "/files/sodium-1.0.0.jar" => (200, jar_v1.to_vec()),
                "/files/sodium-2.0.0.jar" => (200, jar_v2.to_vec()),
                "/files/legacy-0.1.0.jar" => (200, old_only.to_vec()),
                _ => (404, b"missing".to_vec()),
            }
        })
        .await
    };
    *base_url.lock().unwrap() = server.url.clone();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(&http, mods_dir.clone(), manifest_path.clone(), &events)
        .with_base_url(&server.url);

    manager
        .install("sodium", None, "1.20.1", LoaderKind::Fabric)
        .await
        .unwrap();
    manager
        .install("legacy", None, "1.20.1", LoaderKind::Fabric)
        .await
        .unwrap();
    fs::write(mods_dir.join("manual.jar"), b"manual").unwrap();

    let listed = manager.list().unwrap();
    assert_eq!(listed.managed.len(), 2);
    assert_eq!(listed.unmanaged, vec!["manual.jar"]);

    *latest_version.lock().unwrap() = 2;
    let update = manager
        .update(None, "1.20.1", LoaderKind::Fabric)
        .await
        .unwrap();
    assert_eq!(update.updated.len(), 1);
    assert_eq!(update.updated[0].slug, "sodium");
    assert_eq!(update.updated[0].from_version, "1.0.0");
    assert_eq!(update.updated[0].to_version, "2.0.0");
    assert_eq!(update.skipped.len(), 1);
    assert_eq!(update.skipped[0].0, "legacy");
    assert!(!mods_dir.join("sodium-1.0.0.jar").exists());
    assert!(mods_dir.join("sodium-2.0.0.jar").exists());

    let single_error = manager
        .update(Some("legacy"), "1.20.1", LoaderKind::Fabric)
        .await
        .unwrap_err();
    assert!(matches!(single_error, Error::NoCompatibleVersion { .. }));

    fs::remove_file(mods_dir.join("legacy-0.1.0.jar")).unwrap();
    let removed = manager.remove("legacy").unwrap();
    assert_eq!(removed.slug, "legacy");
    let removed_sodium = manager.remove("sodium").unwrap();
    assert_eq!(removed_sodium.filename, "sodium-2.0.0.jar");
    assert!(!mods_dir.join("sodium-2.0.0.jar").exists());
}

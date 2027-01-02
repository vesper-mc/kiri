mod common;

use std::{
    fs, io,
    sync::{Arc, Mutex},
};

use kiri_meta::loader::LoaderKind;
use kiri_mods::{
    Error,
    content::{ContentFiles, ContentKind},
    manager::{ModManager, UnmanagedMod},
    manifest::{InstalledMod, ModManifest, ModrinthSource},
};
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
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path.clone()),
        &events,
    )
    .with_base_url(&server.url);

    let outcome = manager
        .install("sodium", None, "1.20.1", Some(LoaderKind::Fabric))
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
    let manager = ModManager::new(
        &http,
        common::mod_files(dir.join("mods"), dir.join("mods.json")),
        &events,
    )
    .with_base_url(&server.url);

    let non_mod = manager
        .install("pack", None, "1.20.1", Some(LoaderKind::Fabric))
        .await
        .unwrap_err();
    assert!(matches!(non_mod, Error::WrongProjectType { .. }));

    let unsafe_path = manager
        .install("evil", None, "1.20.1", Some(LoaderKind::Fabric))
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
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path.clone()),
        &events,
    )
    .with_base_url(&server.url);

    manager
        .install("sodium", None, "1.20.1", Some(LoaderKind::Fabric))
        .await
        .unwrap();
    manager
        .install("legacy", None, "1.20.1", Some(LoaderKind::Fabric))
        .await
        .unwrap();
    fs::write(mods_dir.join("manual.jar"), b"manual").unwrap();

    let listed = manager.list().unwrap();
    assert_eq!(listed.managed.len(), 2);
    assert!(listed.managed.iter().all(|item| item.enabled));
    assert_eq!(
        listed.unmanaged,
        vec![UnmanagedMod {
            filename: "manual.jar".to_owned(),
            enabled: true,
        }]
    );

    *latest_version.lock().unwrap() = 2;
    let update = manager
        .update(None, "1.20.1", Some(LoaderKind::Fabric))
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
        .update(Some("legacy"), "1.20.1", Some(LoaderKind::Fabric))
        .await
        .unwrap_err();
    assert!(matches!(single_error, Error::NoCompatibleVersion { .. }));

    fs::remove_file(mods_dir.join("legacy-0.1.0.jar")).unwrap();
    let removed = manager.remove("legacy").unwrap();
    assert_eq!(removed.name, "legacy");
    assert!(removed.managed);
    let removed_sodium = manager.remove("sodium").unwrap();
    assert_eq!(removed_sodium.filename, "sodium-2.0.0.jar");
    assert!(removed_sodium.managed);
    assert!(!mods_dir.join("sodium-2.0.0.jar").exists());
}

fn sample_installed_mod(project_id: &str, slug: &str, filename: &str) -> InstalledMod {
    InstalledMod {
        slug: slug.to_owned(),
        title: slug.to_owned(),
        filename: filename.to_owned(),
        sha1: "0000000000000000000000000000000000000001".to_owned(),
        size: 3,
        dependency: false,
        modrinth: Some(ModrinthSource {
            project_id: project_id.to_owned(),
            version_id: "v1".to_owned(),
            version_number: "1.0.0".to_owned(),
            url: None,
            sha512: None,
            dependencies: None,
        }),
    }
}

#[test]
fn enable_and_disable_toggle_managed_and_unmanaged_mods() {
    let dir = common::fresh_dir("mods_enable_disable");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("sodium-1.0.0.jar"), b"sod").unwrap();
    fs::write(mods_dir.join("manual.jar"), b"man").unwrap();

    let mut manifest = ModManifest::default();
    manifest.upsert(sample_installed_mod("p-sod", "sodium", "sodium-1.0.0.jar"));
    manifest.save(&manifest_path).unwrap();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path),
        &events,
    );

    let disabled = manager.disable("sodium").unwrap();
    assert_eq!(disabled.name, "sodium");
    assert!(!disabled.enabled);
    assert!(disabled.changed);
    assert!(!mods_dir.join("sodium-1.0.0.jar").exists());
    assert!(mods_dir.join("sodium-1.0.0.jar.disabled").is_file());

    let repeat_disable = manager.disable("p-sod").unwrap();
    assert!(!repeat_disable.changed);
    assert!(!repeat_disable.enabled);

    let unmanaged_disabled = manager.disable("manual.jar").unwrap();
    assert_eq!(unmanaged_disabled.name, "manual.jar");
    assert!(unmanaged_disabled.changed);
    assert!(mods_dir.join("manual.jar.disabled").is_file());

    let listed = manager.list().unwrap();
    assert_eq!(listed.managed.len(), 1);
    assert!(!listed.managed[0].enabled);
    assert_eq!(
        listed.unmanaged,
        vec![UnmanagedMod {
            filename: "manual.jar".to_owned(),
            enabled: false,
        }]
    );

    let enabled = manager.enable("p-sod").unwrap();
    assert!(enabled.enabled);
    assert!(enabled.changed);
    assert!(mods_dir.join("sodium-1.0.0.jar").is_file());

    let repeat_enable = manager.enable("sodium").unwrap();
    assert!(!repeat_enable.changed);
    assert!(repeat_enable.enabled);

    let unmanaged_enabled = manager.enable("manual.jar.disabled").unwrap();
    assert_eq!(unmanaged_enabled.filename, "manual.jar");
    assert!(unmanaged_enabled.changed);
    assert!(mods_dir.join("manual.jar").is_file());
}

#[test]
fn remove_deletes_disabled_managed_jar() {
    let dir = common::fresh_dir("mods_remove_disabled");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("sodium-1.0.0.jar.disabled"), b"sod").unwrap();

    let mut manifest = ModManifest::default();
    manifest.upsert(sample_installed_mod("p-sod", "sodium", "sodium-1.0.0.jar"));
    manifest.save(&manifest_path).unwrap();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path),
        &events,
    );

    let removed = manager.remove("sodium").unwrap();
    assert_eq!(removed.name, "sodium");
    assert!(removed.managed);
    assert!(!mods_dir.join("sodium-1.0.0.jar.disabled").exists());
}

#[tokio::test]
async fn update_preserves_disabled_state_and_removes_old_disabled_jar() {
    let dir = common::fresh_dir("mods_update_disabled");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let jar_v2 = b"sodium-v2";
    let base_url = Arc::new(Mutex::new(String::new()));

    let server = {
        let base_url = Arc::clone(&base_url);
        common::Server::serve(move |path| {
            let base = base_url.lock().unwrap().clone();
            let path = path.split('?').next().unwrap_or(path);
            match path {
                "/project/p-sod/version" => {
                    let body = format!(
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
                    );
                    (200, body.into_bytes())
                }
                "/files/sodium-2.0.0.jar" => (200, jar_v2.to_vec()),
                _ => (404, b"missing".to_vec()),
            }
        })
        .await
    };
    *base_url.lock().unwrap() = server.url.clone();

    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("sodium-1.0.0.jar.disabled"), b"sodium-v1").unwrap();
    let mut manifest = ModManifest::default();
    manifest.upsert(sample_installed_mod("p-sod", "sodium", "sodium-1.0.0.jar"));
    manifest.save(&manifest_path).unwrap();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path),
        &events,
    )
    .with_base_url(&server.url);

    let outcome = manager
        .update(Some("sodium"), "1.20.1", Some(LoaderKind::Fabric))
        .await
        .unwrap();
    assert_eq!(outcome.updated.len(), 1);
    assert!(!mods_dir.join("sodium-1.0.0.jar.disabled").exists());
    assert!(!mods_dir.join("sodium-2.0.0.jar").exists());
    assert!(mods_dir.join("sodium-2.0.0.jar.disabled").is_file());
    assert!(!manager.list().unwrap().managed[0].enabled);
}

#[test]
fn enable_and_disable_report_not_found_unsafe_and_conflict() {
    let dir = common::fresh_dir("mods_toggle_errors");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    fs::create_dir_all(&mods_dir).unwrap();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path),
        &events,
    );

    let missing = manager.disable("unknown").unwrap_err();
    assert!(matches!(missing, Error::NotFound { .. }));

    let unsafe_path = manager.disable("../evil.jar").unwrap_err();
    assert!(matches!(unsafe_path, Error::UnsafePath(_)));

    fs::write(mods_dir.join("dup.jar"), b"enabled").unwrap();
    fs::write(mods_dir.join("dup.jar.disabled"), b"disabled").unwrap();
    let conflict = manager.enable("dup.jar").unwrap_err();
    assert!(matches!(
        conflict,
        Error::Io { source, .. } if source.kind() == io::ErrorKind::AlreadyExists
    ));
}

#[test]
fn remove_handles_managed_by_filename_and_unmanaged_enabled_or_disabled() {
    let dir = common::fresh_dir("mods_remove_variants");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("sodium-1.0.0.jar.disabled"), b"sod").unwrap();
    fs::write(mods_dir.join("lithium-1.0.0.jar.disabled"), b"lit").unwrap();
    fs::write(mods_dir.join("manual-on.jar"), b"on").unwrap();
    fs::write(mods_dir.join("manual-off-a.jar.disabled"), b"a").unwrap();
    fs::write(mods_dir.join("manual-off-b.jar.disabled"), b"b").unwrap();
    fs::write(mods_dir.join("dup.jar"), b"enabled").unwrap();
    fs::write(mods_dir.join("dup.jar.disabled"), b"disabled").unwrap();

    let mut manifest = ModManifest::default();
    manifest.upsert(sample_installed_mod("p-sod", "sodium", "sodium-1.0.0.jar"));
    manifest.upsert(sample_installed_mod(
        "p-lit",
        "lithium",
        "lithium-1.0.0.jar",
    ));
    manifest.save(&manifest_path).unwrap();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path.clone()),
        &events,
    );

    let removed_sod = manager.remove("sodium-1.0.0.jar").unwrap();
    assert_eq!(removed_sod.name, "sodium");
    assert!(removed_sod.managed);
    assert!(!mods_dir.join("sodium-1.0.0.jar.disabled").exists());

    let removed_lit = manager.remove("lithium-1.0.0.jar.disabled").unwrap();
    assert_eq!(removed_lit.name, "lithium");
    assert!(removed_lit.managed);
    assert!(!mods_dir.join("lithium-1.0.0.jar.disabled").exists());
    assert_eq!(
        ModManifest::load(&manifest_path)
            .unwrap()
            .entries()
            .iter()
            .count(),
        0
    );

    let removed_on = manager.remove("manual-on.jar").unwrap();
    assert_eq!(removed_on.name, "manual-on.jar");
    assert!(!removed_on.managed);
    assert!(!mods_dir.join("manual-on.jar").exists());

    let removed_off_a = manager.remove("manual-off-a.jar").unwrap();
    assert_eq!(removed_off_a.name, "manual-off-a.jar");
    assert!(!removed_off_a.managed);
    assert!(!mods_dir.join("manual-off-a.jar.disabled").exists());

    let removed_off_b = manager.remove("manual-off-b.jar.disabled").unwrap();
    assert_eq!(removed_off_b.name, "manual-off-b.jar");
    assert!(!removed_off_b.managed);
    assert!(!mods_dir.join("manual-off-b.jar.disabled").exists());

    let removed_dup = manager.remove("dup.jar.disabled").unwrap();
    assert_eq!(removed_dup.name, "dup.jar");
    assert!(!removed_dup.managed);
    assert!(!mods_dir.join("dup.jar.disabled").exists());
    assert!(mods_dir.join("dup.jar").is_file());

    let missing = manager.remove("missing.jar").unwrap_err();
    assert!(matches!(missing, Error::NotFound { .. }));
    let missing_disabled = manager.remove("dup.jar.disabled").unwrap_err();
    assert!(matches!(missing_disabled, Error::NotFound { .. }));
    let unsafe_path = manager.remove("../evil.jar").unwrap_err();
    assert!(matches!(unsafe_path, Error::UnsafePath(_)));
}

async fn server_knowing_sodium(jar: &'static [u8]) -> common::Server {
    common::Server::serve(move |path| {
        let hash_path = format!("/version_file/{}?", common::sha1_hex(jar));
        if path.starts_with(&hash_path) {
            let version = version_entry(
                "v1",
                "p-sod",
                "1.0.0",
                "sodium-1.0.0.jar",
                "http://unused/sodium.jar",
                jar,
                "[]",
            );
            (200, version.into_bytes())
        } else if path == "/project/p-sod" {
            (
                200,
                br#"{"id":"p-sod","slug":"sodium","title":"Sodium","description":"d","project_type":"mod"}"#.to_vec(),
            )
        } else {
            (404, b"missing".to_vec())
        }
    })
    .await
}

#[tokio::test]
async fn add_files_recognises_modrinth_files_and_keeps_others_as_local() {
    let dir = common::fresh_dir("mods_add_files");
    let files = common::mod_files(dir.join("mods"), dir.join("mods.json"));
    let known = dir.join("renamed.jar");
    let custom = dir.join("My Mod.jar");
    fs::write(&known, b"sodium").unwrap();
    fs::write(&custom, b"custom").unwrap();
    let server = server_knowing_sodium(b"sodium").await;
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(&http, files.clone(), &events).with_base_url(&server.url);

    let outcome = manager.add_files(&[known, custom.clone()]).await.unwrap();

    let added: Vec<_> = outcome
        .installed
        .iter()
        .map(|entry| (entry.slug.as_str(), entry.version()))
        .collect();
    assert_eq!(added, [("sodium", "1.0.0"), ("My Mod", "local")]);
    assert_eq!(fs::read(dir.join("mods/My Mod.jar")).unwrap(), b"custom");
    assert!(
        files
            .store
            .path(&common::sha1_hex(b"custom"))
            .unwrap()
            .is_file()
    );
    assert!(custom.is_file());

    let error = manager
        .update(Some("My Mod"), "1.20.1", Some(LoaderKind::Fabric))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::LocalFile { name } if name == "My Mod"));
}

#[tokio::test]
async fn add_files_works_offline_and_replaces_the_mod_with_the_same_file() {
    let dir = common::fresh_dir("mods_add_offline");
    let files = common::mod_files(dir.join("mods"), dir.join("mods.json"));
    fs::create_dir_all(&files.directory).unwrap();
    fs::write(files.directory.join("sodium-1.0.0.jar"), b"old").unwrap();
    let mut manifest = ModManifest::default();
    manifest.upsert(sample_installed_mod("p-sod", "sodium", "sodium-1.0.0.jar"));
    manifest.save(&files.manifest).unwrap();
    let patched = dir.join("sodium-1.0.0.jar");
    fs::write(&patched, b"patched").unwrap();
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager =
        ModManager::new(&http, files.clone(), &events).with_base_url("http://127.0.0.1:1");

    manager.add_files(&[patched]).await.unwrap();

    let listed = manager.list().unwrap();
    assert_eq!(listed.managed.len(), 1);
    assert_eq!(listed.managed[0].entry.slug, "sodium-1.0.0");
    assert!(listed.unmanaged.is_empty());
    assert_eq!(
        fs::read(files.directory.join("sodium-1.0.0.jar")).unwrap(),
        b"patched"
    );
}

#[tokio::test]
async fn add_files_changes_nothing_when_one_file_is_refused() {
    let dir = common::fresh_dir("mods_add_refused");
    let files = common::mod_files(dir.join("mods"), dir.join("mods.json"));
    fs::create_dir_all(&files.directory).unwrap();
    fs::write(files.directory.join("manual.jar"), b"by hand").unwrap();
    let good = dir.join("good.jar");
    let clash = dir.join("manual.jar");
    let text = dir.join("notes.txt");
    let nameless = dir.join(".jar");
    [&good, &clash, &text, &nameless]
        .iter()
        .for_each(|path| fs::write(path, b"new").unwrap());
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager =
        ModManager::new(&http, files.clone(), &events).with_base_url("http://127.0.0.1:1");

    let exists = manager.add_files(&[good.clone(), clash]).await;
    let wrong_type = manager.add_files(&[good.clone(), text]).await;
    let without_name = manager.add_files(&[good, nameless]).await;

    assert!(matches!(exists, Err(Error::FileExists { .. })));
    assert!(matches!(wrong_type, Err(Error::WrongFileType { .. })));
    assert!(matches!(without_name, Err(Error::WrongFileType { .. })));
    assert!(!files.directory.join("good.jar").exists());
    assert_eq!(
        fs::read(files.directory.join("manual.jar")).unwrap(),
        b"by hand"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn instances_with_the_same_mod_share_one_file() {
    use std::os::unix::fs::MetadataExt;

    use kiri_mods::store::Store;

    let dir = common::fresh_dir("mods_shared_store");
    let jar = dir.join("shared.jar");
    fs::write(&jar, b"shared").unwrap();
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    for instance in ["a", "b"] {
        fs::create_dir_all(dir.join(instance)).unwrap();
        let files = ContentFiles {
            store: Store::new(dir.join("store")),
            ..common::mod_files(
                dir.join(instance).join("mods"),
                dir.join(instance).join("mods.json"),
            )
        };
        ModManager::new(&http, files, &events)
            .with_base_url("http://127.0.0.1:1")
            .add_files(std::slice::from_ref(&jar))
            .await
            .unwrap();
    }

    let inode = |path: &str| fs::metadata(dir.join(path)).unwrap().ino();
    assert_eq!(inode("a/mods/shared.jar"), inode("b/mods/shared.jar"));
    assert_ne!(inode("a/mods/shared.jar"), inode("shared.jar"));
}

#[tokio::test]
async fn datapacks_install_from_mod_projects_without_their_dependencies() {
    let dir = common::fresh_dir("mods_datapack");
    let zip = b"terralith";
    let base_url = Arc::new(Mutex::new(String::new()));
    let server = {
        let base_url = Arc::clone(&base_url);
        common::Server::serve(move |path| {
            let base = base_url.lock().unwrap().clone();
            match path.split('?').next().unwrap_or(path) {
                "/project/terralith" => (
                    200,
                    br#"{"id":"p-ter","slug":"terralith","title":"Terralith","description":"d","project_type":"mod"}"#.to_vec(),
                ),
                "/project/p-ter/version" => {
                    let version = version_entry(
                        "v1",
                        "p-ter",
                        "2.5.8",
                        "Terralith.zip",
                        &format!("{base}/Terralith.zip"),
                        zip,
                        r#"[{"project_id":"p-missing","dependency_type":"required"}]"#,
                    );
                    (200, format!("[{version}]").into_bytes())
                }
                "/Terralith.zip" => (200, zip.to_vec()),
                _ => (404, b"missing".to_vec()),
            }
        })
        .await
    };
    *base_url.lock().unwrap() = server.url.clone();
    let files = ContentFiles {
        kind: ContentKind::DataPack,
        ..common::mod_files(dir.join("datapacks"), dir.join("kiri-datapacks.json"))
    };
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(&http, files, &events).with_base_url(&server.url);

    let outcome = manager
        .install("terralith", None, "1.21.1", None)
        .await
        .unwrap();

    assert_eq!(outcome.installed.len(), 1);
    assert_eq!(fs::read(dir.join("datapacks/Terralith.zip")).unwrap(), zip);
    assert!(
        server
            .requests()
            .iter()
            .any(|request| request.contains("loaders=%5B%22datapack%22%5D"))
    );
}

#[tokio::test]
async fn adopting_manages_known_files_and_leaves_the_others_alone() {
    let dir = common::fresh_dir("mods_adopt");
    let files = common::mod_files(dir.join("mods"), dir.join("mods.json"));
    fs::create_dir_all(&files.directory).unwrap();
    fs::write(files.directory.join("renamed.jar.disabled"), b"sodium").unwrap();
    fs::write(files.directory.join("sodium-copy.jar"), b"sodium").unwrap();
    fs::write(files.directory.join("custom.jar"), b"custom").unwrap();
    let server = common::Server::serve(|path| {
        if path == "/version_files" {
            let version = version_entry(
                "v1",
                "p-sod",
                "1.0.0",
                "sodium-1.0.0.jar",
                "http://unused/sodium.jar",
                b"sodium",
                "[]",
            );
            let body = format!(r#"{{"{}": {version}}}"#, common::sha1_hex(b"sodium"));
            (200, body.into_bytes())
        } else if path.starts_with("/projects?") {
            (
                200,
                br#"[{"id":"p-sod","slug":"sodium","title":"Sodium","description":"d","project_type":"mod"}]"#.to_vec(),
            )
        } else {
            (404, b"missing".to_vec())
        }
    })
    .await;
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(&http, files, &events).with_base_url(&server.url);

    let adopted = manager.adopt_unmanaged().await.unwrap();

    assert_eq!(adopted.len(), 1);
    let listed = manager.list().unwrap();
    assert_eq!(listed.managed.len(), 1);
    assert_eq!(listed.managed[0].entry.filename, "renamed.jar");
    assert_eq!(listed.managed[0].entry.version(), "1.0.0");
    assert!(!listed.managed[0].enabled);
    let unmanaged: Vec<_> = listed
        .unmanaged
        .iter()
        .map(|item| item.filename.as_str())
        .collect();
    assert_eq!(unmanaged, ["custom.jar", "sodium-copy.jar"]);
}

#[tokio::test]
async fn adopting_without_unmanaged_files_asks_nobody() {
    let dir = common::fresh_dir("mods_adopt_nothing");
    let files = common::mod_files(dir.join("mods"), dir.join("mods.json"));
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(&http, files, &events).with_base_url("http://127.0.0.1:1");

    assert!(manager.adopt_unmanaged().await.unwrap().is_empty());
}

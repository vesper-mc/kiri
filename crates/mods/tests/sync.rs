mod common;

use std::{
    fs,
    sync::{Arc, Mutex},
};

use kiri_meta::loader::LoaderKind;
use kiri_mods::{
    Error,
    manager::ModManager,
    manifest::ModManifest,
    sync::{DesiredContent, DesiredSource, SyncOptions},
};
use tokio::sync::mpsc::unbounded_channel;

#[derive(Clone, Copy)]
struct VersionSpec<'a> {
    id: &'a str,
    project_id: &'a str,
    number: &'a str,
    filename: &'a str,
    url: &'a str,
    bytes: &'a [u8],
    dependencies: &'a str,
}

fn version_entry(spec: VersionSpec<'_>) -> String {
    format!(
        r#"{{
            "id": "{id}",
            "project_id": "{project_id}",
            "name": "{project_id} {number}",
            "version_number": "{number}",
            "game_versions": ["1.21.4"],
            "loaders": ["fabric"],
            "version_type": "release",
            "date_published": "2025-01-01T00:00:00Z",
            "files": [{{
                "hashes": {{ "sha1": "{sha1}" }},
                "url": "{url}",
                "filename": "{filename}",
                "primary": true,
                "size": {size}
            }}],
            "dependencies": {dependencies}
        }}"#,
        id = spec.id,
        project_id = spec.project_id,
        number = spec.number,
        filename = spec.filename,
        url = spec.url,
        dependencies = spec.dependencies,
        sha1 = common::sha1_hex(spec.bytes),
        size = spec.bytes.len(),
    )
}

fn project_json(id: &str, slug: &str, title: &str) -> Vec<u8> {
    format!(
        r#"{{"id":"{id}","slug":"{slug}","title":"{title}","description":"","project_type":"mod"}}"#
    )
    .into_bytes()
}

#[tokio::test]
async fn installs_resolves_deps_toggles_and_is_idempotent_with_zero_requests() {
    let dir = common::fresh_dir("mods_sync_install_idempotent");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");

    let base_url = Arc::new(Mutex::new(String::new()));
    let base_for_server = Arc::clone(&base_url);
    let server = common::Server::serve(move |path| {
        let url = base_for_server.lock().unwrap().clone();
        match path {
            "/project/sodium" | "/project/p-sodium" => {
                (200, project_json("p-sodium", "sodium", "Sodium"))
            }
            "/project/lithium" | "/project/p-lithium" => {
                (200, project_json("p-lithium", "lithium", "Lithium"))
            }
            "/project/fabric-api" | "/project/p-fapi" => {
                (200, project_json("p-fapi", "fabric-api", "Fabric API"))
            }
            p if p.starts_with("/project/p-sodium/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-sod-1",
                        project_id: "p-sodium",
                        number: "0.6.5",
                        filename: "sodium-0.6.5.jar",
                        url: &format!("{url}/files/sodium-0.6.5.jar"),
                        bytes: b"sodium-0.6.5",
                        dependencies: r#"[{"project_id":"p-fapi","dependency_type":"required"}]"#,
                    })
                )
                .into_bytes(),
            ),
            p if p.starts_with("/project/p-lithium/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-lit-1",
                        project_id: "p-lithium",
                        number: "0.14.0",
                        filename: "lithium-0.14.0.jar",
                        url: &format!("{url}/files/lithium-0.14.0.jar"),
                        bytes: b"lithium-0.14.0",
                        dependencies: "[]",
                    })
                )
                .into_bytes(),
            ),
            p if p.starts_with("/project/p-fapi/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-fapi-1",
                        project_id: "p-fapi",
                        number: "0.110.0",
                        filename: "fabric-api-0.110.0.jar",
                        url: &format!("{url}/files/fabric-api-0.110.0.jar"),
                        bytes: b"fapi-0.110.0",
                        dependencies: "[]",
                    })
                )
                .into_bytes(),
            ),
            "/files/sodium-0.6.5.jar" => (200, b"sodium-0.6.5".to_vec()),
            "/files/lithium-0.14.0.jar" => (200, b"lithium-0.14.0".to_vec()),
            "/files/fabric-api-0.110.0.jar" => (200, b"fapi-0.110.0".to_vec()),
            _ => (404, Vec::new()),
        }
    })
    .await;
    *base_url.lock().unwrap() = server.url.clone();

    let http = reqwest::Client::new();
    let (events, _rx) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path.clone()),
        &events,
    )
    .with_base_url(&server.url);

    let desired = vec![
        DesiredContent {
            key: "sodium".to_owned(),
            source: DesiredSource::Modrinth {
                version: Some("0.6.5".to_owned()),
            },
            enabled: true,
        },
        DesiredContent {
            key: "lithium".to_owned(),
            source: DesiredSource::Modrinth { version: None },
            enabled: false,
        },
    ];

    let plan = manager
        .plan_sync(
            &desired,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(plan.installs.len(), 2);
    assert_eq!(plan.new_dependencies.len(), 1);
    assert_eq!(plan.new_dependencies[0].slug, "fabric-api");

    let outcome = manager.apply_sync(&plan).await.unwrap();
    assert_eq!(outcome.installed, 2);
    assert_eq!(outcome.new_dependencies, 1);
    assert!(mods_dir.join("sodium-0.6.5.jar").is_file());
    assert!(mods_dir.join("lithium-0.14.0.jar.disabled").is_file());
    assert!(mods_dir.join("fabric-api-0.110.0.jar").is_file());

    let count_before = server.requests().len();
    let second = manager
        .plan_sync(
            &desired,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions::default(),
        )
        .await
        .unwrap();
    assert!(!second.has_changes());
    assert_eq!(second.unchanged.len(), 2);
    assert_eq!(server.requests().len(), count_before);

    let offline = manager
        .plan_sync(
            &desired,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions {
                offline: true,
                ..SyncOptions::default()
            },
        )
        .await
        .unwrap();
    assert!(!offline.has_changes());
    assert!(offline.orphaned_dependencies.is_empty());

    let mut toggled_desired = desired.clone();
    toggled_desired[1].enabled = true;
    let toggle_plan = manager
        .plan_sync(
            &toggled_desired,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(toggle_plan.toggles.len(), 1);
    assert!(toggle_plan.toggles[0].enabled);
    assert_eq!(server.requests().len(), count_before);
    let toggle_out = manager.apply_sync(&toggle_plan).await.unwrap();
    assert_eq!(toggle_out.toggled, 1);
    assert!(mods_dir.join("lithium-0.14.0.jar").is_file());
    assert!(!mods_dir.join("lithium-0.14.0.jar.disabled").exists());

    fs::remove_file(mods_dir.join("sodium-0.6.5.jar")).unwrap();
    let repair_plan = manager
        .plan_sync(
            &toggled_desired,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions {
                offline: true,
                ..SyncOptions::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(repair_plan.repairs.len(), 1);
    let repair_out = manager.apply_sync(&repair_plan).await.unwrap();
    assert_eq!(repair_out.repaired, 1);
    assert!(mods_dir.join("sodium-0.6.5.jar").is_file());
}

#[tokio::test]
async fn prunes_extras_and_orphans_respects_keep_extra_and_demotes_shared_deps() {
    let dir = common::fresh_dir("mods_sync_prune_deps");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");

    let base_url = Arc::new(Mutex::new(String::new()));
    let base_for_server = Arc::clone(&base_url);
    let server = common::Server::serve(move |path| {
        let url = base_for_server.lock().unwrap().clone();
        match path {
            "/project/sodium" | "/project/p-sodium" => {
                (200, project_json("p-sodium", "sodium", "Sodium"))
            }
            "/project/fabric-api" | "/project/p-fapi" => {
                (200, project_json("p-fapi", "fabric-api", "Fabric API"))
            }
            "/project/extra" | "/project/p-extra" => {
                (200, project_json("p-extra", "extra", "Extra"))
            }
            p if p.starts_with("/project/p-sodium/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-sod-1",
                        project_id: "p-sodium",
                        number: "0.6.5",
                        filename: "sodium-0.6.5.jar",
                        url: &format!("{url}/files/sodium.jar"),
                        bytes: b"sod",
                        dependencies: r#"[{"project_id":"p-fapi","dependency_type":"required"}]"#,
                    })
                )
                .into_bytes(),
            ),
            p if p.starts_with("/project/p-fapi/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-fapi-1",
                        project_id: "p-fapi",
                        number: "0.110.0",
                        filename: "fapi.jar",
                        url: &format!("{url}/files/fapi.jar"),
                        bytes: b"fapi",
                        dependencies: "[]",
                    })
                )
                .into_bytes(),
            ),
            p if p.starts_with("/project/p-extra/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-extra-1",
                        project_id: "p-extra",
                        number: "1.0.0",
                        filename: "extra.jar",
                        url: &format!("{url}/files/extra.jar"),
                        bytes: b"extra",
                        dependencies: "[]",
                    })
                )
                .into_bytes(),
            ),
            "/files/sodium.jar" => (200, b"sod".to_vec()),
            "/files/fapi.jar" => (200, b"fapi".to_vec()),
            "/files/extra.jar" => (200, b"extra".to_vec()),
            _ => (404, Vec::new()),
        }
    })
    .await;
    *base_url.lock().unwrap() = server.url.clone();

    let http = reqwest::Client::new();
    let (events, _rx) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path.clone()),
        &events,
    )
    .with_base_url(&server.url);

    let initial = vec![
        DesiredContent {
            key: "sodium".to_owned(),
            source: DesiredSource::Modrinth { version: None },
            enabled: true,
        },
        DesiredContent {
            key: "fabric-api".to_owned(),
            source: DesiredSource::Modrinth { version: None },
            enabled: true,
        },
        DesiredContent {
            key: "extra".to_owned(),
            source: DesiredSource::Modrinth { version: None },
            enabled: true,
        },
    ];
    let p1 = manager
        .plan_sync(
            &initial,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions::default(),
        )
        .await
        .unwrap();
    manager.apply_sync(&p1).await.unwrap();
    fs::write(mods_dir.join("manual.jar"), b"unmanaged").unwrap();

    let only_sodium = vec![initial[0].clone()];
    let keep_plan = manager
        .plan_sync(
            &only_sodium,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions {
                keep_extra: true,
                ..SyncOptions::default()
            },
        )
        .await
        .unwrap();
    assert!(keep_plan.removals.is_empty());
    assert!(keep_plan.orphaned_dependencies.is_empty());
    assert_eq!(keep_plan.unmanaged.len(), 1);

    let prune_plan = manager
        .plan_sync(
            &only_sodium,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(prune_plan.removals.len(), 1);
    assert_eq!(prune_plan.removals[0].entry.slug, "extra");
    assert!(prune_plan.orphaned_dependencies.is_empty());
    assert_eq!(prune_plan.metadata_updates.len(), 1);
    assert_eq!(prune_plan.metadata_updates[0].slug, "fabric-api");
    assert!(prune_plan.metadata_updates[0].dependency);

    manager.apply_sync(&prune_plan).await.unwrap();
    assert!(!mods_dir.join("extra.jar").exists());
    assert!(mods_dir.join("fapi.jar").is_file());
    assert!(mods_dir.join("manual.jar").is_file());
    assert!(
        ModManifest::load(&manifest_path)
            .unwrap()
            .get("fabric-api")
            .unwrap()
            .dependency
    );

    let empty_plan = manager
        .plan_sync(
            &[],
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions {
                offline: true,
                ..SyncOptions::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(empty_plan.removals.len(), 1);
    assert_eq!(empty_plan.removals[0].entry.slug, "sodium");
    assert_eq!(empty_plan.orphaned_dependencies.len(), 1);
    assert_eq!(empty_plan.orphaned_dependencies[0].entry.slug, "fabric-api");

    manager.apply_sync(&empty_plan).await.unwrap();
    assert!(!mods_dir.join("sodium-0.6.5.jar").exists());
    assert!(!mods_dir.join("fapi.jar").exists());
    assert!(mods_dir.join("manual.jar").is_file());
}

#[tokio::test]
async fn upgrade_and_platform_change_and_transitive_dep_preservation() {
    let dir = common::fresh_dir("mods_sync_upgrade_transitive");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");

    let latest_lit = Arc::new(Mutex::new((
        "v-lit-1",
        "0.14.0",
        "lithium-0.14.0.jar",
        b"lit1".as_slice(),
    )));
    let latest_lit_server = Arc::clone(&latest_lit);
    let base_url = Arc::new(Mutex::new(String::new()));
    let base_for_server = Arc::clone(&base_url);
    let server = common::Server::serve(move |path| {
        let url = base_for_server.lock().unwrap().clone();
        match path {
            "/project/lithium" | "/project/p-lit" => {
                (200, project_json("p-lit", "lithium", "Lithium"))
            }
            "/project/mod-a" | "/project/p-a" => (200, project_json("p-a", "mod-a", "Mod A")),
            "/project/lib-b" | "/project/p-b" => (200, project_json("p-b", "lib-b", "Lib B")),
            "/project/lib-c" | "/project/p-c" => (200, project_json("p-c", "lib-c", "Lib C")),
            p if p.starts_with("/project/p-lit/version") => {
                let (id, num, fname, bytes) = *latest_lit_server.lock().unwrap();
                (
                    200,
                    format!(
                        "[{}]",
                        version_entry(VersionSpec {
                            id,
                            project_id: "p-lit",
                            number: num,
                            filename: fname,
                            url: &format!("{url}/files/{fname}"),
                            bytes,
                            dependencies: "[]",
                        })
                    )
                    .into_bytes(),
                )
            }
            p if p.starts_with("/project/p-a/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-a-1",
                        project_id: "p-a",
                        number: "1.0.0",
                        filename: "mod-a.jar",
                        url: &format!("{url}/files/mod-a.jar"),
                        bytes: b"mod-a",
                        dependencies: r#"[{"project_id":"p-b","dependency_type":"required"}]"#,
                    })
                )
                .into_bytes(),
            ),
            p if p.starts_with("/project/p-b/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-b-1",
                        project_id: "p-b",
                        number: "1.0.0",
                        filename: "lib-b.jar",
                        url: &format!("{url}/files/lib-b.jar"),
                        bytes: b"lib-b",
                        dependencies: r#"[{"project_id":"p-c","dependency_type":"required"}]"#,
                    })
                )
                .into_bytes(),
            ),
            p if p.starts_with("/project/p-c/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-c-1",
                        project_id: "p-c",
                        number: "1.0.0",
                        filename: "lib-c.jar",
                        url: &format!("{url}/files/lib-c.jar"),
                        bytes: b"lib-c",
                        dependencies: "[]",
                    })
                )
                .into_bytes(),
            ),
            "/files/lithium-0.14.0.jar" => (200, b"lit1".to_vec()),
            "/files/lithium-0.15.0.jar" => (200, b"lit2".to_vec()),
            "/files/mod-a.jar" => (200, b"mod-a".to_vec()),
            "/files/lib-b.jar" => (200, b"lib-b".to_vec()),
            "/files/lib-c.jar" => (200, b"lib-c".to_vec()),
            _ => (404, Vec::new()),
        }
    })
    .await;
    *base_url.lock().unwrap() = server.url.clone();

    let http = reqwest::Client::new();
    let (events, _rx) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path.clone()),
        &events,
    )
    .with_base_url(&server.url);

    let initial = vec![
        DesiredContent {
            key: "lithium".to_owned(),
            source: DesiredSource::Modrinth { version: None },
            enabled: true,
        },
        DesiredContent {
            key: "lib-b".to_owned(),
            source: DesiredSource::Modrinth { version: None },
            enabled: true,
        },
    ];
    let p1 = manager
        .plan_sync(
            &initial,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions::default(),
        )
        .await
        .unwrap();
    manager.apply_sync(&p1).await.unwrap();
    assert!(mods_dir.join("lib-b.jar").is_file());
    assert!(mods_dir.join("lib-c.jar").is_file());

    *latest_lit.lock().unwrap() = ("v-lit-2", "0.15.0", "lithium-0.15.0.jar", b"lit2");

    let next = vec![
        DesiredContent {
            key: "lithium".to_owned(),
            source: DesiredSource::Modrinth { version: None },
            enabled: true,
        },
        DesiredContent {
            key: "mod-a".to_owned(),
            source: DesiredSource::Modrinth { version: None },
            enabled: true,
        },
    ];
    let p2 = manager
        .plan_sync(
            &next,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions::default(),
        )
        .await
        .unwrap();
    assert!(p2.updates.is_empty());
    assert!(p2.removals.is_empty());
    assert!(p2.orphaned_dependencies.is_empty());
    assert_eq!(p2.installs.len(), 1);
    assert_eq!(p2.installs[0].entry.slug, "mod-a");
    manager.apply_sync(&p2).await.unwrap();
    assert!(mods_dir.join("lithium-0.14.0.jar").is_file());
    assert!(mods_dir.join("lib-b.jar").is_file());
    assert!(mods_dir.join("lib-c.jar").is_file());

    let p3 = manager
        .plan_sync(
            &next,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions {
                upgrade: true,
                ..SyncOptions::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(p3.updates.len(), 1);
    assert_eq!(p3.updates[0].target.version(), "0.15.0");
    manager.apply_sync(&p3).await.unwrap();
    assert!(!mods_dir.join("lithium-0.14.0.jar").exists());
    assert!(mods_dir.join("lithium-0.15.0.jar").is_file());

    manager.remove("lib-c").unwrap();
    assert!(!mods_dir.join("lib-c.jar").exists());
    let p4 = manager
        .plan_sync(
            &next,
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(p4.new_dependencies.len(), 1);
    assert_eq!(p4.new_dependencies[0].slug, "lib-c");
    manager.apply_sync(&p4).await.unwrap();
    assert!(mods_dir.join("lib-c.jar").is_file());

    *latest_lit.lock().unwrap() = ("v-lit-3", "0.16.0", "lithium-0.16.0.jar", b"lit3");
    let p5 = manager
        .plan_sync(
            &next,
            "1.21.5",
            Some(LoaderKind::Fabric),
            SyncOptions {
                platform_changed: true,
                ..SyncOptions::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(p5.updates.len(), 1);
    assert_eq!(p5.updates[0].target.version(), "0.16.0");
}

#[tokio::test]
async fn local_files_sync_update_toggle_and_guard_unmanaged_conflicts() {
    let dir = common::fresh_dir("mods_sync_local_files");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let src_dir = dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();
    let local_jar = src_dir.join("custom.jar");
    fs::write(&local_jar, b"v1-bytes").unwrap();

    let http = reqwest::Client::new();
    let (events, _rx) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path.clone()),
        &events,
    );

    let desired = vec![DesiredContent {
        key: "custom".to_owned(),
        source: DesiredSource::LocalFile(local_jar.clone()),
        enabled: true,
    }];

    let offline_opts = SyncOptions {
        offline: true,
        ..SyncOptions::default()
    };
    let p1 = manager
        .plan_sync(&desired, "1.21.4", Some(LoaderKind::Fabric), offline_opts)
        .await
        .unwrap();
    assert_eq!(p1.installs.len(), 1);
    manager.apply_sync(&p1).await.unwrap();
    assert_eq!(fs::read(mods_dir.join("custom.jar")).unwrap(), b"v1-bytes");

    let p2 = manager
        .plan_sync(&desired, "1.21.4", Some(LoaderKind::Fabric), offline_opts)
        .await
        .unwrap();
    assert!(!p2.has_changes());
    assert_eq!(p2.unchanged.len(), 1);

    fs::write(&local_jar, b"v2-bytes").unwrap();
    let p3 = manager
        .plan_sync(&desired, "1.21.4", Some(LoaderKind::Fabric), offline_opts)
        .await
        .unwrap();
    assert_eq!(p3.updates.len(), 1);
    manager.apply_sync(&p3).await.unwrap();
    assert_eq!(fs::read(mods_dir.join("custom.jar")).unwrap(), b"v2-bytes");

    fs::write(mods_dir.join("other.jar"), b"unmanaged-bytes").unwrap();
    let other_src = src_dir.join("other.jar");
    fs::write(&other_src, b"different-bytes").unwrap();
    let conflict = manager
        .plan_sync(
            &[DesiredContent {
                key: "other".to_owned(),
                source: DesiredSource::LocalFile(other_src),
                enabled: true,
            }],
            "1.21.4",
            Some(LoaderKind::Fabric),
            offline_opts,
        )
        .await;
    assert!(
        matches!(conflict, Err(Error::FileExists { .. })),
        "got {conflict:?}"
    );
}

#[tokio::test]
async fn rejects_duplicate_modrinth_project_and_offline_missing_mod() {
    let dir = common::fresh_dir("mods_sync_errors");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");

    let base_url = Arc::new(Mutex::new(String::new()));
    let base_for_server = Arc::clone(&base_url);
    let server = common::Server::serve(move |path| {
        let url = base_for_server.lock().unwrap().clone();
        match path {
            "/project/sodium" | "/project/p-sodium" => {
                (200, project_json("p-sodium", "sodium", "Sodium"))
            }
            p if p.starts_with("/project/p-sodium/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-sod-1",
                        project_id: "p-sodium",
                        number: "0.6.5",
                        filename: "sodium.jar",
                        url: &format!("{url}/files/sodium.jar"),
                        bytes: b"sod",
                        dependencies: "[]",
                    })
                )
                .into_bytes(),
            ),
            _ => (404, Vec::new()),
        }
    })
    .await;
    *base_url.lock().unwrap() = server.url.clone();

    let http = reqwest::Client::new();
    let (events, _rx) = unbounded_channel();
    let manager = ModManager::new(&http, common::mod_files(mods_dir, manifest_path), &events)
        .with_base_url(&server.url);

    let offline_err = manager
        .plan_sync(
            &[DesiredContent {
                key: "sodium".to_owned(),
                source: DesiredSource::Modrinth { version: None },
                enabled: true,
            }],
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions {
                offline: true,
                ..SyncOptions::default()
            },
        )
        .await;
    assert!(matches!(offline_err, Err(Error::OfflineUnavailable { .. })));

    let dup_err = manager
        .plan_sync(
            &[
                DesiredContent {
                    key: "sodium".to_owned(),
                    source: DesiredSource::Modrinth { version: None },
                    enabled: true,
                },
                DesiredContent {
                    key: "p-sodium".to_owned(),
                    source: DesiredSource::Modrinth { version: None },
                    enabled: true,
                },
            ],
            "1.21.4",
            Some(LoaderKind::Fabric),
            SyncOptions::default(),
        )
        .await;
    assert!(matches!(dup_err, Err(Error::DuplicateEntry { .. })));
}

async fn serve_single_mod() -> common::Server {
    let base_url = Arc::new(Mutex::new(String::new()));
    let base_for_server = Arc::clone(&base_url);
    let server = common::Server::serve(move |path| {
        let url = base_for_server.lock().unwrap().clone();
        match path {
            "/project/sodium" | "/project/p-sodium" => {
                (200, project_json("p-sodium", "sodium", "Sodium"))
            }
            p if p.starts_with("/project/p-sodium/version") => (
                200,
                format!(
                    "[{}]",
                    version_entry(VersionSpec {
                        id: "v-sod-1",
                        project_id: "p-sodium",
                        number: "0.6.5",
                        filename: "sodium.jar",
                        url: &format!("{url}/files/sodium.jar"),
                        bytes: b"sod",
                        dependencies: "[]",
                    })
                )
                .into_bytes(),
            ),
            "/files/sodium.jar" => (200, b"sod".to_vec()),
            _ => (404, Vec::new()),
        }
    })
    .await;
    *base_url.lock().unwrap() = server.url.clone();
    server
}

fn sodium_from_modrinth() -> Vec<DesiredContent> {
    vec![DesiredContent {
        key: "sodium".to_owned(),
        source: DesiredSource::Modrinth { version: None },
        enabled: true,
    }]
}

#[tokio::test]
async fn replacing_a_local_file_by_a_project_with_the_same_filename_keeps_the_new_file() {
    let dir = common::fresh_dir("mods_sync_same_filename");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let local_jar = dir.join("sodium.jar");
    fs::write(&local_jar, b"local build").unwrap();
    let server = serve_single_mod().await;
    let http = reqwest::Client::new();
    let (events, _rx) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path.clone()),
        &events,
    )
    .with_base_url(&server.url);
    let sync = async |desired: &[DesiredContent]| {
        let plan = manager
            .plan_sync(
                desired,
                "1.21.4",
                Some(LoaderKind::Fabric),
                SyncOptions::default(),
            )
            .await
            .unwrap();
        manager.apply_sync(&plan).await.unwrap()
    };
    sync(&[DesiredContent {
        key: "my-sodium".to_owned(),
        source: DesiredSource::LocalFile(local_jar),
        enabled: true,
    }])
    .await;

    let outcome = sync(&sodium_from_modrinth()).await;

    assert_eq!((outcome.installed, outcome.removed), (1, 1));
    assert_eq!(fs::read(mods_dir.join("sodium.jar")).unwrap(), b"sod");
    let manifest = ModManifest::load(&manifest_path).unwrap();
    assert!(manifest.get("sodium").is_some());
    assert!(manifest.get("my-sodium").is_none());
}

#[tokio::test]
async fn installing_over_an_unmanaged_disabled_copy_leaves_one_file() {
    let dir = common::fresh_dir("mods_sync_disabled_copy");
    let mods_dir = dir.join("mods");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("sodium.jar.disabled"), b"sod").unwrap();
    let server = serve_single_mod().await;
    let http = reqwest::Client::new();
    let (events, _rx) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), dir.join("mods.json")),
        &events,
    )
    .with_base_url(&server.url);
    let plan = async || {
        manager
            .plan_sync(
                &sodium_from_modrinth(),
                "1.21.4",
                Some(LoaderKind::Fabric),
                SyncOptions::default(),
            )
            .await
    };

    manager.apply_sync(&plan().await.unwrap()).await.unwrap();

    assert!(mods_dir.join("sodium.jar").is_file());
    assert!(!mods_dir.join("sodium.jar.disabled").exists());
    assert!(!plan().await.unwrap().has_changes());
}

#[tokio::test]
async fn a_project_does_not_overwrite_a_different_unmanaged_file() {
    for existing in ["sodium.jar", "sodium.jar.disabled"] {
        let dir = common::fresh_dir("mods_sync_unmanaged_guard");
        let mods_dir = dir.join("mods");
        fs::create_dir_all(&mods_dir).unwrap();
        fs::write(mods_dir.join(existing), b"my own build").unwrap();
        let server = serve_single_mod().await;
        let http = reqwest::Client::new();
        let (events, _rx) = unbounded_channel();
        let manager = ModManager::new(
            &http,
            common::mod_files(mods_dir.clone(), dir.join("mods.json")),
            &events,
        )
        .with_base_url(&server.url);

        let planned = manager
            .plan_sync(
                &sodium_from_modrinth(),
                "1.21.4",
                Some(LoaderKind::Fabric),
                SyncOptions::default(),
            )
            .await;

        assert!(
            matches!(planned, Err(Error::FileExists { .. })),
            "{existing}: {planned:?}"
        );
    }
}

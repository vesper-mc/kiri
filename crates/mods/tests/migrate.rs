mod common;

use std::{
    fs,
    sync::{Arc, Mutex},
};

use kiri_meta::loader::LoaderKind;
use kiri_mods::{
    content::{ContentFiles, ContentKind},
    manager::{ModManager, UnmanagedMod},
    manifest::{InstalledMod, ModManifest, ModrinthSource},
    migrate::IncompatibleAction,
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
            "game_versions": ["1.21.1"],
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

#[derive(Clone, Copy)]
struct SeedMod<'a> {
    project_id: &'a str,
    slug: &'a str,
    version_id: &'a str,
    version_number: &'a str,
    filename: &'a str,
    bytes: &'a [u8],
    dependency: bool,
    enabled: bool,
}

fn seed_mod(mods_dir: &std::path::Path, manifest: &mut ModManifest, item: SeedMod<'_>) {
    fs::create_dir_all(mods_dir).unwrap();
    let disk_name = if item.enabled {
        item.filename.to_owned()
    } else {
        format!("{}.disabled", item.filename)
    };
    fs::write(mods_dir.join(disk_name), item.bytes).unwrap();
    manifest.upsert(InstalledMod {
        slug: item.slug.to_owned(),
        title: item.slug.to_owned(),
        filename: item.filename.to_owned(),
        sha1: common::sha1_hex(item.bytes),
        size: item.bytes.len() as u64,
        dependency: item.dependency,
        modrinth: Some(ModrinthSource {
            project_id: item.project_id.to_owned(),
            version_id: item.version_id.to_owned(),
            version_number: item.version_number.to_owned(),
            url: None,
            sha512: None,
            dependencies: None,
        }),
    });
}

#[tokio::test]
async fn plan_and_apply_upgrades_compatible_mods_resolves_new_deps_and_cleans_orphans() {
    let dir = common::fresh_dir("mods_migrate_upgrade");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let mut manifest = ModManifest::default();
    seed_mod(
        &mods_dir,
        &mut manifest,
        SeedMod {
            project_id: "p-sodium",
            slug: "sodium",
            version_id: "v-sodium-old",
            version_number: "0.5.0",
            filename: "sodium-0.5.0.jar",
            bytes: b"sodium-old",
            dependency: false,
            enabled: true,
        },
    );
    seed_mod(
        &mods_dir,
        &mut manifest,
        SeedMod {
            project_id: "p-old-dep",
            slug: "old-dep",
            version_id: "v-old-dep",
            version_number: "1.0.0",
            filename: "old-dep-1.0.0.jar",
            bytes: b"old-dep",
            dependency: true,
            enabled: true,
        },
    );
    manifest.save(&manifest_path).unwrap();

    let sodium_new = b"sodium-new";
    let new_dep = b"new-dep";
    let base_url = Arc::new(Mutex::new(String::new()));
    let server = {
        let base_url = Arc::clone(&base_url);
        common::Server::serve(move |path| {
            let base = base_url.lock().unwrap().clone();
            let path = path.split('?').next().unwrap_or(path);
            match path {
                "/project/p-sodium/version" => {
                    let body = format!(
                        "[{}]",
                        version_entry(VersionSpec {
                            id: "v-sodium-new",
                            project_id: "p-sodium",
                            number: "0.6.0",
                            filename: "sodium-0.6.0.jar",
                            url: &format!("{base}/files/sodium-0.6.0.jar"),
                            bytes: sodium_new,
                            dependencies:
                                r#"[{"project_id":"p-new-dep","dependency_type":"required"}]"#,
                        })
                    );
                    (200, body.into_bytes())
                }
                "/project/p-new-dep" => (
                    200,
                    br#"{"id":"p-new-dep","slug":"new-dep","title":"New Dep","description":"d","project_type":"mod"}"#.to_vec(),
                ),
                "/project/p-new-dep/version" => {
                    let body = format!(
                        "[{}]",
                        version_entry(VersionSpec {
                            id: "v-new-dep",
                            project_id: "p-new-dep",
                            number: "2.0.0",
                            filename: "new-dep-2.0.0.jar",
                            url: &format!("{base}/files/new-dep-2.0.0.jar"),
                            bytes: new_dep,
                            dependencies: "[]",
                        })
                    );
                    (200, body.into_bytes())
                }
                "/files/sodium-0.6.0.jar" => (200, sodium_new.to_vec()),
                "/files/new-dep-2.0.0.jar" => (200, new_dep.to_vec()),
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

    let plan = manager
        .plan_migration("1.21.1", Some(LoaderKind::Fabric))
        .await
        .unwrap();
    assert_eq!(plan.upgrades.len(), 1);
    assert_eq!(plan.new_dependencies.len(), 1);
    assert_eq!(plan.orphaned_dependencies.len(), 1);
    assert_eq!(plan.orphaned_dependencies[0].entry.slug, "old-dep");
    assert!(mods_dir.join("sodium-0.5.0.jar").is_file());
    assert!(mods_dir.join("old-dep-1.0.0.jar").is_file());

    let outcome = manager
        .apply_migration(&plan, IncompatibleAction::Disable)
        .await
        .unwrap();
    assert_eq!(outcome.upgraded, 1);
    assert_eq!(outcome.new_dependencies, 1);
    assert_eq!(outcome.orphaned_removed, 1);
    assert!(mods_dir.join("sodium-0.6.0.jar").is_file());
    assert!(!mods_dir.join("sodium-0.5.0.jar").exists());
    assert!(mods_dir.join("new-dep-2.0.0.jar").is_file());
    assert!(!mods_dir.join("old-dep-1.0.0.jar").exists());

    let updated_manifest = ModManifest::load(&manifest_path).unwrap();
    assert_eq!(updated_manifest.get("sodium").unwrap().version(), "0.6.0");
    assert!(updated_manifest.get("new-dep").unwrap().dependency);
    assert!(updated_manifest.get("old-dep").is_none());
}

#[tokio::test]
async fn incompatible_mods_are_disabled_by_default_and_removed_with_remove_action() {
    let dir = common::fresh_dir("mods_migrate_incompatible");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let mut manifest = ModManifest::default();
    seed_mod(
        &mods_dir,
        &mut manifest,
        SeedMod {
            project_id: "p-oldmod",
            slug: "oldmod",
            version_id: "v-1",
            version_number: "1.0.0",
            filename: "oldmod-1.0.0.jar",
            bytes: b"oldmod",
            dependency: false,
            enabled: true,
        },
    );
    manifest.save(&manifest_path).unwrap();

    let server = common::Server::serve(|_| (200, b"[]".to_vec())).await;
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path.clone()),
        &events,
    )
    .with_base_url(&server.url);

    let plan = manager
        .plan_migration("1.21.1", Some(LoaderKind::Fabric))
        .await
        .unwrap();
    assert_eq!(plan.incompatible.len(), 1);

    let outcome = manager
        .apply_migration(&plan, IncompatibleAction::Disable)
        .await
        .unwrap();
    assert_eq!(outcome.disabled, 1);
    assert_eq!(outcome.removed, 0);
    assert!(!mods_dir.join("oldmod-1.0.0.jar").exists());
    assert!(mods_dir.join("oldmod-1.0.0.jar.disabled").is_file());
    assert!(
        ModManifest::load(&manifest_path)
            .unwrap()
            .get("oldmod")
            .is_some()
    );

    let outcome = manager
        .apply_migration(&plan, IncompatibleAction::Remove)
        .await
        .unwrap();
    assert_eq!(outcome.removed, 1);
    assert!(!mods_dir.join("oldmod-1.0.0.jar.disabled").exists());
    assert!(
        ModManifest::load(&manifest_path)
            .unwrap()
            .get("oldmod")
            .is_none()
    );
}

#[tokio::test]
async fn migrating_to_vanilla_marks_all_mods_incompatible_and_orphans_dependencies_without_network()
{
    let dir = common::fresh_dir("mods_migrate_vanilla");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let mut manifest = ModManifest::default();
    seed_mod(
        &mods_dir,
        &mut manifest,
        SeedMod {
            project_id: "p-root",
            slug: "root",
            version_id: "v-1",
            version_number: "1.0.0",
            filename: "root.jar",
            bytes: b"root",
            dependency: false,
            enabled: true,
        },
    );
    seed_mod(
        &mods_dir,
        &mut manifest,
        SeedMod {
            project_id: "p-dep",
            slug: "dep",
            version_id: "v-2",
            version_number: "1.0.0",
            filename: "dep.jar",
            bytes: b"dep",
            dependency: true,
            enabled: true,
        },
    );
    manifest.save(&manifest_path).unwrap();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(&http, common::mod_files(mods_dir, manifest_path), &events)
        .with_base_url("http://127.0.0.1:1");

    let plan = manager.plan_migration("1.21.1", None).await.unwrap();
    assert_eq!(plan.incompatible.len(), 1);
    assert_eq!(plan.incompatible[0].entry.slug, "root");
    assert_eq!(plan.incompatible[0].reason, "target instance is vanilla");
    assert_eq!(plan.orphaned_dependencies.len(), 1);
    assert_eq!(plan.orphaned_dependencies[0].entry.slug, "dep");
}

#[tokio::test]
async fn unmanaged_jars_are_reported_and_left_untouched() {
    let dir = common::fresh_dir("mods_migrate_unmanaged");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("manual.jar"), b"manual").unwrap();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path),
        &events,
    )
    .with_base_url("http://127.0.0.1:1");

    let plan = manager
        .plan_migration("1.21.1", Some(LoaderKind::Fabric))
        .await
        .unwrap();
    assert_eq!(
        plan.unmanaged,
        vec![UnmanagedMod {
            filename: "manual.jar".to_owned(),
            enabled: true,
        }]
    );

    let outcome = manager
        .apply_migration(&plan, IncompatibleAction::Remove)
        .await
        .unwrap();
    assert_eq!(outcome.unmanaged, 1);
    assert!(mods_dir.join("manual.jar").is_file());
}

#[tokio::test]
async fn disabled_compatible_mod_stays_disabled_after_upgrade() {
    let dir = common::fresh_dir("mods_migrate_preserve_disabled");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let mut manifest = ModManifest::default();
    seed_mod(
        &mods_dir,
        &mut manifest,
        SeedMod {
            project_id: "p-mod",
            slug: "optmod",
            version_id: "v-old",
            version_number: "1.0.0",
            filename: "optmod-1.0.0.jar",
            bytes: b"old",
            dependency: false,
            enabled: false,
        },
    );
    manifest.save(&manifest_path).unwrap();

    let new_bytes = b"new";
    let base_url = Arc::new(Mutex::new(String::new()));
    let server = {
        let base_url = Arc::clone(&base_url);
        common::Server::serve(move |path| {
            let base = base_url.lock().unwrap().clone();
            let path = path.split('?').next().unwrap_or(path);
            match path {
                "/project/p-mod/version" => {
                    let body = format!(
                        "[{}]",
                        version_entry(VersionSpec {
                            id: "v-new",
                            project_id: "p-mod",
                            number: "2.0.0",
                            filename: "optmod-2.0.0.jar",
                            url: &format!("{base}/files/optmod-2.0.0.jar"),
                            bytes: new_bytes,
                            dependencies: "[]",
                        })
                    );
                    (200, body.into_bytes())
                }
                "/files/optmod-2.0.0.jar" => (200, new_bytes.to_vec()),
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
        common::mod_files(mods_dir.clone(), manifest_path),
        &events,
    )
    .with_base_url(&server.url);

    let plan = manager
        .plan_migration("1.21.1", Some(LoaderKind::Fabric))
        .await
        .unwrap();
    assert!(plan.upgrades[0].preserve_disabled);

    manager
        .apply_migration(&plan, IncompatibleAction::Disable)
        .await
        .unwrap();
    assert!(!mods_dir.join("optmod-2.0.0.jar").exists());
    assert!(mods_dir.join("optmod-2.0.0.jar.disabled").is_file());
    assert!(!mods_dir.join("optmod-1.0.0.jar.disabled").exists());
}

#[tokio::test]
async fn missing_project_on_modrinth_is_marked_incompatible() {
    let dir = common::fresh_dir("mods_migrate_missing_project");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let mut manifest = ModManifest::default();
    seed_mod(
        &mods_dir,
        &mut manifest,
        SeedMod {
            project_id: "p-deleted",
            slug: "deleted-mod",
            version_id: "v-1",
            version_number: "1.0.0",
            filename: "deleted-1.0.0.jar",
            bytes: b"deleted",
            dependency: false,
            enabled: true,
        },
    );
    manifest.save(&manifest_path).unwrap();

    let server = common::Server::serve(|_| (404, b"not found".to_vec())).await;
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(&http, common::mod_files(mods_dir, manifest_path), &events)
        .with_base_url(&server.url);

    let plan = manager
        .plan_migration("1.21.1", Some(LoaderKind::Fabric))
        .await
        .unwrap();
    assert_eq!(plan.incompatible.len(), 1);
    assert_eq!(plan.incompatible[0].entry.slug, "deleted-mod");
    assert_eq!(plan.incompatible[0].reason, "project not found on Modrinth");
}

#[tokio::test]
async fn dry_run_plan_does_not_modify_disk() {
    let dir = common::fresh_dir("mods_migrate_dry_run");
    let mods_dir = dir.join("mods");
    let manifest_path = dir.join("mods.json");
    let mut manifest = ModManifest::default();
    seed_mod(
        &mods_dir,
        &mut manifest,
        SeedMod {
            project_id: "p-only",
            slug: "only-mod",
            version_id: "v-1",
            version_number: "1.0.0",
            filename: "only-1.0.0.jar",
            bytes: b"original",
            dependency: false,
            enabled: true,
        },
    );
    manifest.save(&manifest_path).unwrap();
    let manifest_before = fs::read_to_string(&manifest_path).unwrap();

    let server = common::Server::serve(|_| (200, b"[]".to_vec())).await;
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(
        &http,
        common::mod_files(mods_dir.clone(), manifest_path.clone()),
        &events,
    )
    .with_base_url(&server.url);

    let plan = manager
        .plan_migration("1.21.1", Some(LoaderKind::Fabric))
        .await
        .unwrap();
    assert_eq!(plan.incompatible.len(), 1);
    assert!(mods_dir.join("only-1.0.0.jar").is_file());
    assert!(!mods_dir.join("only-1.0.0.jar.disabled").exists());
    assert_eq!(fs::read_to_string(&manifest_path).unwrap(), manifest_before);
}

#[tokio::test]
async fn packs_migrate_without_a_loader_and_incompatible_ones_can_be_kept() {
    let dir = common::fresh_dir("packs_migrate");
    let packs_dir = dir.join("resourcepacks");
    let manifest_path = dir.join("resourcepacks.json");
    let mut manifest = ModManifest::default();
    let pack = SeedMod {
        project_id: "p-faithful",
        slug: "faithful",
        version_id: "v-old",
        version_number: "1.0.0",
        filename: "faithful-1.zip",
        bytes: b"old",
        dependency: false,
        enabled: true,
    };
    seed_mod(&packs_dir, &mut manifest, pack);
    seed_mod(
        &packs_dir,
        &mut manifest,
        SeedMod {
            project_id: "p-abandoned",
            slug: "abandoned",
            filename: "abandoned.zip",
            ..pack
        },
    );
    manifest.save(&manifest_path).unwrap();

    let base_url = Arc::new(Mutex::new(String::new()));
    let server = {
        let base_url = Arc::clone(&base_url);
        common::Server::serve(move |path| {
            let base = base_url.lock().unwrap().clone();
            match path.split('?').next().unwrap_or(path) {
                "/project/p-faithful/version" => {
                    let version = version_entry(VersionSpec {
                        id: "v-new",
                        project_id: "p-faithful",
                        number: "2.0.0",
                        filename: "faithful-2.zip",
                        url: &format!("{base}/faithful-2.zip"),
                        bytes: b"new",
                        dependencies: r#"[{"project_id":"p-mod","dependency_type":"required"}]"#,
                    });
                    (200, format!("[{version}]").into_bytes())
                }
                "/project/p-abandoned/version" => (200, b"[]".to_vec()),
                "/faithful-2.zip" => (200, b"new".to_vec()),
                _ => (404, b"missing".to_vec()),
            }
        })
        .await
    };
    *base_url.lock().unwrap() = server.url.clone();
    let files = ContentFiles {
        kind: ContentKind::ResourcePack,
        ..common::mod_files(packs_dir.clone(), manifest_path.clone())
    };
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(&http, files, &events).with_base_url(&server.url);

    let plan = manager.plan_migration("1.21.1", None).await.unwrap();
    let outcome = manager
        .apply_migration(&plan, IncompatibleAction::Keep)
        .await
        .unwrap();

    assert_eq!(
        plan.incompatible[0].reason,
        "no version for Minecraft 1.21.1"
    );
    assert!(plan.new_dependencies.is_empty());
    assert_eq!((outcome.upgraded, outcome.kept), (1, 1));
    assert_eq!((outcome.disabled, outcome.removed), (0, 0));
    assert!(packs_dir.join("faithful-2.zip").is_file());
    assert!(!packs_dir.join("faithful-1.zip").exists());
    assert!(packs_dir.join("abandoned.zip").is_file());
    let migrated = ModManifest::load(&manifest_path).unwrap();
    assert_eq!(migrated.get("faithful").unwrap().version(), "2.0.0");
    assert!(migrated.get("abandoned").is_some());
}

#[tokio::test]
async fn migrating_between_mod_and_plugin_loaders_marks_items_incompatible() {
    let dir = common::fresh_dir("migrate-mod-plugin-mismatch");
    let mods_dir = dir.join("mods");
    let mods_manifest = dir.join("mods.json");
    let mut manifest = ModManifest::default();
    seed_mod(
        &mods_dir,
        &mut manifest,
        SeedMod {
            project_id: "p-lithium",
            slug: "lithium",
            version_id: "v1",
            version_number: "1.0.0",
            filename: "lithium.jar",
            bytes: b"mod",
            dependency: false,
            enabled: true,
        },
    );
    manifest.save(&mods_manifest).unwrap();

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let mod_manager = ModManager::new(&http, common::mod_files(mods_dir, mods_manifest), &events);
    let mod_plan = mod_manager
        .plan_migration("1.21.4", Some(LoaderKind::Paper))
        .await
        .unwrap();
    assert_eq!(mod_plan.incompatible.len(), 1);
    assert_eq!(
        mod_plan.incompatible[0].reason,
        "target server uses plugins, not mods"
    );

    let plugins_dir = dir.join("plugins");
    let plugins_manifest = dir.join("plugins.json");
    let mut plugin_manifest = ModManifest::default();
    seed_mod(
        &plugins_dir,
        &mut plugin_manifest,
        SeedMod {
            project_id: "p-luckperms",
            slug: "luckperms",
            version_id: "v1",
            version_number: "5.4",
            filename: "luckperms.jar",
            bytes: b"plugin",
            dependency: false,
            enabled: true,
        },
    );
    plugin_manifest.save(&plugins_manifest).unwrap();

    let plugin_files = ContentFiles {
        kind: ContentKind::Plugin,
        ..common::mod_files(plugins_dir, plugins_manifest)
    };
    let plugin_manager = ModManager::new(&http, plugin_files, &events);
    let fabric_plan = plugin_manager
        .plan_migration("1.21.4", Some(LoaderKind::Fabric))
        .await
        .unwrap();
    assert_eq!(fabric_plan.incompatible.len(), 1);
    assert_eq!(
        fabric_plan.incompatible[0].reason,
        "target instance uses mods, not plugins"
    );
    let vanilla_plan = plugin_manager.plan_migration("1.21.4", None).await.unwrap();
    assert_eq!(
        vanilla_plan.incompatible[0].reason,
        "target instance is vanilla"
    );
}

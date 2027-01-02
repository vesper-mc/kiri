mod common;

use std::fs;

use kiri_app::{App, migrate::MigrationTarget};
use kiri_core::{instance::Instance, paths::Paths, registry::instance::InstanceRegistry};
use kiri_mods::manifest::{InstalledMod, ModManifest, ModrinthSource};
use kiri_net::http;
use kiri_registry::PersistedRegistry;
use tokio::sync::mpsc::unbounded_channel;

const OLD_PACK: &str = "old pack";
const NEW_PACK: &str = "new pack";

fn add_instance_with_pack(paths: &Paths) {
    let instance = Instance::new("main", "1.0");
    let packs = paths.instance_game_dir(&instance.id).join("resourcepacks");
    InstanceRegistry::load(paths)
        .unwrap()
        .add(instance.clone())
        .unwrap();
    fs::create_dir_all(&packs).unwrap();
    fs::write(packs.join("old.zip"), OLD_PACK).unwrap();
    let mut manifest = ModManifest::default();
    manifest.upsert(InstalledMod {
        slug: "faithful".to_owned(),
        title: "Faithful".to_owned(),
        filename: "old.zip".to_owned(),
        sha1: common::sha1_hex(OLD_PACK),
        size: OLD_PACK.len() as u64,
        dependency: false,
        modrinth: Some(ModrinthSource {
            project_id: "faithful-id".to_owned(),
            version_id: "old-id".to_owned(),
            version_number: "1".to_owned(),
            url: None,
            sha512: None,
            dependencies: None,
        }),
    });
    manifest
        .save(&paths.instance_dir(&instance.id).join("resourcepacks.json"))
        .unwrap();
}

async fn modrinth(new_pack_is_available: bool) -> String {
    common::serve(|url| {
        let versions = format!(
            r#"[{{"id": "new-id", "project_id": "faithful-id", "name": "Faithful 2",
                "version_number": "2", "game_versions": ["2.0"], "loaders": ["minecraft"],
                "version_type": "release", "date_published": "2025-01-01T00:00:00Z",
                "files": [{{"hashes": {{"sha1": "{}"}}, "url": "{url}/new.zip",
                    "filename": "new.zip", "primary": true, "size": {}}}],
                "dependencies": []}}]"#,
            common::sha1_hex(NEW_PACK),
            NEW_PACK.len()
        );
        let mut routes = vec![("/project/faithful-id/version".to_owned(), versions)];
        if new_pack_is_available {
            routes.push(("/new.zip".to_owned(), NEW_PACK.to_owned()));
        }

        routes
    })
    .await
}

fn copy_to(name: &str) -> MigrationTarget {
    MigrationTarget {
        version: "2.0".to_owned(),
        loader: None,
        copy_name: Some(name.to_owned()),
        remove_incompatible: false,
    }
}

#[tokio::test]
async fn migrating_to_a_copy_upgrades_the_copy_and_leaves_the_source_alone() {
    let paths = common::paths_with_installable_versions("app-migrate-copy").await;
    add_instance_with_pack(&paths);
    let modrinth = modrinth(true).await;
    let client = http::client().unwrap();
    let (progress, _received) = unbounded_channel();
    let app = App::new(&client, &paths, &progress).with_modrinth_url(&modrinth);
    let registry = InstanceRegistry::load(&paths).unwrap();

    let migration = app
        .plan_migration(&registry, "main", copy_to("copy"))
        .await
        .unwrap();
    let migrated = app.apply_migration(registry, &migration).await.unwrap();

    assert_eq!(migrated.instance.name, "copy");
    assert_eq!(migrated.instance.version, "2.0");
    assert_eq!(migrated.outcomes.len(), 1);
    assert_eq!(migrated.outcomes[0].upgraded, 1);
    let copied_packs = paths
        .instance_game_dir(&migrated.instance.id)
        .join("resourcepacks");
    assert_eq!(
        fs::read_to_string(copied_packs.join("new.zip")).unwrap(),
        NEW_PACK
    );
    let registry = InstanceRegistry::load(&paths).unwrap();
    let source = registry.entries().get("main").unwrap();
    assert_eq!(source.version, "1.0");
    let source_packs = paths.instance_game_dir(&source.id).join("resourcepacks");
    assert_eq!(
        fs::read_to_string(source_packs.join("old.zip")).unwrap(),
        OLD_PACK
    );
}

#[tokio::test]
async fn a_failed_migration_to_a_copy_leaves_no_copy_behind() {
    let paths = common::paths_with_installable_versions("app-migrate-failed-copy").await;
    add_instance_with_pack(&paths);
    let modrinth = modrinth(false).await;
    let client = http::client().unwrap();
    let (progress, _received) = unbounded_channel();
    let app = App::new(&client, &paths, &progress).with_modrinth_url(&modrinth);
    let registry = InstanceRegistry::load(&paths).unwrap();

    let migration = app
        .plan_migration(&registry, "main", copy_to("copy"))
        .await
        .unwrap();
    app.apply_migration(registry, &migration).await.unwrap_err();

    let registry = InstanceRegistry::load(&paths).unwrap();
    assert!(registry.entries().get("copy").is_none());
    assert_eq!(registry.entries().get("main").unwrap().version, "1.0");
}

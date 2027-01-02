mod common;

use kiri_mods::manifest::{InstalledMod, ModManifest, ModrinthSource};

fn sample_mod(project_id: &str, slug: &str, filename: &str) -> InstalledMod {
    InstalledMod {
        slug: slug.to_owned(),
        title: slug.to_owned(),
        filename: filename.to_owned(),
        sha1: "0000000000000000000000000000000000000001".to_owned(),
        size: 12,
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
fn load_missing_returns_empty_manifest() {
    let dir = common::fresh_dir("manifest_missing");
    let manifest = ModManifest::load(&dir.join("mods.json")).unwrap();
    assert_eq!(manifest.entries().iter().count(), 0);
}

#[test]
fn save_and_load_round_trip() {
    let dir = common::fresh_dir("manifest_round_trip");
    let path = dir.join("mods.json");
    let mut manifest = ModManifest::default();
    manifest.upsert(sample_mod("p1", "sodium", "sodium.jar"));
    manifest.upsert(sample_mod("p2", "lithium", "lithium.jar"));
    manifest.save(&path).unwrap();

    let loaded = ModManifest::load(&path).unwrap();
    assert_eq!(loaded.entries().iter().count(), 2);
    assert_eq!(
        loaded
            .get("SODIUM")
            .unwrap()
            .modrinth
            .as_ref()
            .unwrap()
            .project_id,
        "p1"
    );
    assert_eq!(loaded.get_by_project_id("p2").unwrap().slug, "lithium");
}

#[test]
fn upsert_replaces_existing_by_slug_or_project_id() {
    let mut manifest = ModManifest::default();
    assert!(
        manifest
            .upsert(sample_mod("p1", "sodium", "sodium-1.jar"))
            .is_none()
    );
    let previous = manifest
        .upsert(sample_mod("p1", "sodium-reborn", "sodium-2.jar"))
        .unwrap();
    assert_eq!(previous.filename, "sodium-1.jar");
    assert_eq!(manifest.entries().iter().count(), 1);
    assert_eq!(
        manifest
            .get("sodium-reborn")
            .unwrap()
            .modrinth
            .as_ref()
            .unwrap()
            .project_id,
        "p1"
    );
}

#[test]
fn remove_accepts_slug_or_project_id() {
    let mut manifest = ModManifest::default();
    manifest.upsert(sample_mod("p1", "sodium", "sodium.jar"));
    manifest.upsert(sample_mod("p2", "lithium", "lithium.jar"));

    let removed_slug = manifest.remove("SODIUM").unwrap();
    assert_eq!(removed_slug.modrinth.as_ref().unwrap().project_id, "p1");
    let removed_id = manifest.remove("p2").unwrap();
    assert_eq!(removed_id.slug, "lithium");
    assert!(manifest.remove("missing").is_none());
}

#[test]
fn entries_without_a_modrinth_source_are_local() {
    let dir = common::fresh_dir("manifest_local");
    let path = dir.join("mods.json");
    let local = InstalledMod {
        modrinth: None,
        ..sample_mod("unused", "custom", "custom.jar")
    };
    let mut manifest = ModManifest::default();
    manifest.upsert(local.clone());
    manifest.save(&path).unwrap();

    let loaded = ModManifest::load(&path).unwrap();

    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains("projectId")
    );
    assert_eq!(loaded.get("custom"), Some(&local));
    assert_eq!(local.version(), "local");
    assert_eq!(sample_mod("p1", "sodium", "sodium.jar").version(), "1.0.0");
}

#[test]
fn manifests_written_before_local_files_existed_still_load() {
    let dir = common::fresh_dir("manifest_flat");
    let path = dir.join("mods.json");
    std::fs::write(
        &path,
        r#"[{"projectId":"p1","slug":"sodium","title":"Sodium","versionId":"v1","versionNumber":"0.5.8","filename":"sodium.jar","sha1":"01","size":6,"dependency":true}]"#,
    )
    .unwrap();

    let manifest = ModManifest::load(&path).unwrap();

    let sodium = manifest.get_by_project_id("p1").unwrap();
    assert_eq!(sodium.version(), "0.5.8");
    assert!(sodium.dependency);
}

#[test]
fn upsert_replaces_the_entry_that_owns_the_same_file() {
    let mut manifest = ModManifest::default();
    manifest.upsert(sample_mod("p1", "sodium", "sodium.jar"));

    let previous = manifest.upsert(InstalledMod {
        modrinth: None,
        ..sample_mod("unused", "my-sodium", "sodium.jar")
    });

    assert_eq!(previous.unwrap().slug, "sodium");
    assert_eq!(manifest.entries().iter().count(), 1);
}

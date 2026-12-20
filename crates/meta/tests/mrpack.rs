use std::collections::BTreeMap;

use kiri_meta::{
    loader::Loader,
    mrpack::{
        EnvSupport, FORMAT_VERSION, GAME_MINECRAFT, MrpackDependencyError, MrpackEnv, MrpackFile,
        MrpackHashes, MrpackIndex, sanitize_instance_name,
    },
};

fn base_index(dependencies: BTreeMap<String, String>) -> MrpackIndex {
    MrpackIndex {
        format_version: FORMAT_VERSION,
        game: GAME_MINECRAFT.to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "Test Pack".to_owned(),
        summary: Some("A sample modpack".to_owned()),
        files: vec![MrpackFile {
            path: "mods/sodium.jar".to_owned(),
            hashes: MrpackHashes {
                sha1: "abc".to_owned(),
                sha512: Some("def".to_owned()),
            },
            env: Some(MrpackEnv {
                client: EnvSupport::Required,
                server: EnvSupport::Unsupported,
            }),
            downloads: vec!["https://example.com/sodium.jar".to_owned()],
            file_size: 42,
        }],
        dependencies,
    }
}

#[test]
fn index_serde_round_trip() {
    let dependencies = MrpackIndex::dependencies_for("1.20.1", Some(&Loader::fabric("0.16.9")));
    let index = base_index(dependencies);
    let json = serde_json::to_string(&index).unwrap();
    let parsed: MrpackIndex = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, index);
    assert!(json.contains("\"formatVersion\":1"));
    assert!(json.contains("\"versionId\":\"1.0.0\""));
    assert!(json.contains("\"fileSize\":42"));
}

#[test]
fn client_inclusion_respects_env() {
    let file_with_env = |client: Option<EnvSupport>| MrpackFile {
        path: "mods/a.jar".to_owned(),
        hashes: MrpackHashes {
            sha1: "0".to_owned(),
            sha512: None,
        },
        env: client.map(|client| MrpackEnv {
            client,
            server: EnvSupport::Required,
        }),
        downloads: Vec::new(),
        file_size: 0,
    };

    assert!(file_with_env(None).is_client_included());
    assert!(file_with_env(Some(EnvSupport::Required)).is_client_included());
    assert!(file_with_env(Some(EnvSupport::Optional)).is_client_included());
    assert!(!file_with_env(Some(EnvSupport::Unsupported)).is_client_included());
}

#[test]
fn dependencies_resolve_vanilla_and_each_loader() {
    let vanilla = base_index(MrpackIndex::dependencies_for("1.20.1", None));
    assert_eq!(vanilla.minecraft_version(), Some("1.20.1"));
    assert_eq!(vanilla.loader(), Ok(None));

    let loaders = [
        Loader::fabric("0.16.9"),
        Loader::forge("47.2.0"),
        Loader::quilt("0.26.4"),
        Loader::neoforge("21.1.72"),
    ];
    for loader in loaders {
        let index = base_index(MrpackIndex::dependencies_for("1.20.1", Some(&loader)));
        assert_eq!(index.minecraft_version(), Some("1.20.1"));
        assert_eq!(index.loader(), Ok(Some(loader)));
    }
}

#[test]
fn multiple_loaders_in_dependencies_is_error() {
    let mut dependencies = MrpackIndex::dependencies_for("1.20.1", Some(&Loader::fabric("0.16.9")));
    dependencies.insert("forge".to_owned(), "47.2.0".to_owned());
    let index = base_index(dependencies);
    assert_eq!(index.loader(), Err(MrpackDependencyError::MultipleLoaders));
}

#[test]
fn sanitize_instance_name_handles_special_chars() {
    assert_eq!(
        sanitize_instance_name("Fabulously Optimized 6.2"),
        "Fabulously-Optimized-6.2"
    );
    assert_eq!(
        sanitize_instance_name("...My Pack!!! (v1)---"),
        "My-Pack-v1"
    );
    assert_eq!(sanitize_instance_name("   "), "modpack");
    assert_eq!(sanitize_instance_name("日本語"), "modpack");
    assert_eq!(sanitize_instance_name("pack_one.2"), "pack_one.2");
}

use kiri_meta::{
    manifest::VersionKind,
    version::{Argument, Downloads, Rule, RuleAction, Version},
};

fn fixture(id: &str) -> Version {
    let path = format!("{}/tests/fixtures/{id}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn rule(json: &str) -> Rule {
    serde_json::from_str(json).unwrap()
}

fn assert_parses(id: &str, assets: &str, java_major: u32, libraries: usize, client_size: u64) {
    let version = fixture(id);
    assert_eq!(version.id, id);
    assert_eq!(version.kind, VersionKind::Release);
    assert_eq!(version.main_class, "net.minecraft.client.main.Main");
    assert_eq!(version.assets, assets);
    assert_eq!(version.asset_index.id, assets);
    assert_eq!(version.java_version.unwrap().major_version, java_major);
    assert_eq!(version.libraries.len(), libraries);
    assert_eq!(version.downloads.client.size, client_size);
    assert!(version.logging.unwrap().client.is_some());
}

#[test]
fn parses_every_fixture() {
    assert_parses("1.7.10", "1.7.10", 8, 33, 5_256_245);
    assert_parses("1.12.2", "1.12", 8, 39, 10_180_113);
    assert_parses("1.16.5", "1.16", 8, 57, 17_547_153);
    assert_parses("1.20.1", "5", 17, 88, 23_028_853);
    assert_parses("26.4.1", "36", 25, 115, 42_629_497);
}

#[test]
fn legacy_versions_use_a_single_argument_string() {
    ["1.7.10", "1.12.2"].into_iter().for_each(|id| {
        let version = fixture(id);
        assert!(version.arguments.is_none());
        assert!(
            version
                .minecraft_arguments
                .unwrap()
                .contains("${auth_player_name}")
        );
    });
}

#[test]
fn modern_versions_use_argument_lists() {
    ["1.16.5", "1.20.1", "26.4.1"].into_iter().for_each(|id| {
        let version = fixture(id);
        let arguments = version.arguments.unwrap();
        assert!(version.minecraft_arguments.is_none());
        assert!(
            arguments
                .game
                .contains(&Argument::Plain("--username".into()))
        );
        assert!(!arguments.jvm.is_empty());
    });
}

#[test]
fn conditional_arguments_keep_rules_and_values() {
    let arguments = fixture("1.20.1").arguments.unwrap();
    let demo = Argument::Conditional {
        rules: vec![rule(
            r#"{"action":"allow","features":{"is_demo_user":true}}"#,
        )],
        value: vec!["--demo".into()],
    };
    let macos = Argument::Conditional {
        rules: vec![rule(r#"{"action":"allow","os":{"name":"osx"}}"#)],
        value: vec!["-XstartOnFirstThread".into()],
    };

    assert!(arguments.game.contains(&demo));
    assert!(arguments.jvm.contains(&macos));
}

#[test]
fn argument_value_is_a_string_or_a_list() {
    let single: Argument = serde_json::from_str(r#"{"rules":[],"value":"--demo"}"#).unwrap();
    let many: Argument =
        serde_json::from_str(r#"{"rules":[],"value":["--width","${resolution_width}"]}"#).unwrap();

    assert_eq!(
        single,
        Argument::Conditional {
            rules: vec![],
            value: vec!["--demo".into()],
        }
    );
    assert_eq!(
        many,
        Argument::Conditional {
            rules: vec![],
            value: vec!["--width".into(), "${resolution_width}".into()],
        }
    );
}

#[test]
fn argument_value_rejects_other_types() {
    assert!(serde_json::from_str::<Argument>(r#"{"rules":[],"value":7}"#).is_err());
}

#[test]
fn old_native_libraries_carry_classifiers_and_extract_rules() {
    let version = fixture("1.7.10");
    let lwjgl = version
        .libraries
        .iter()
        .find(|library| library.name == "org.lwjgl.lwjgl:lwjgl-platform:2.9.1")
        .unwrap();

    assert_eq!(lwjgl.natives["linux"], "natives-linux");
    assert_eq!(lwjgl.extract.as_ref().unwrap().exclude, ["META-INF/"]);
    assert!(
        lwjgl
            .downloads
            .as_ref()
            .unwrap()
            .classifiers
            .contains_key("natives-linux")
    );
}

#[test]
fn library_rules_are_parsed() {
    let version = fixture("1.20.1");
    let ruled = version
        .libraries
        .iter()
        .filter(|library| !library.rules.is_empty())
        .count();

    assert!(ruled > 0);
    assert!(version.libraries.iter().all(|library| {
        library
            .downloads
            .as_ref()
            .is_some_and(|downloads| downloads.artifact.is_some())
    }));
}

#[test]
fn rule_without_os_or_features_allows_everything() {
    let parsed = rule(r#"{"action":"disallow"}"#);
    assert_eq!(parsed.action, RuleAction::Disallow);
    assert!(parsed.os.is_none());
    assert!(parsed.features.is_empty());
}

#[test]
fn rule_os_fields_are_optional() {
    let os = rule(r#"{"action":"allow","os":{"name":"windows","version":"^10\\."}}"#)
        .os
        .unwrap();

    assert_eq!(os.name.as_deref(), Some("windows"));
    assert_eq!(os.version.as_deref(), Some("^10\\."));
    assert!(os.arch.is_none());
}

#[test]
fn logging_config_points_at_a_file() {
    let config = fixture("1.20.1").logging.unwrap().client.unwrap();
    assert_eq!(config.argument, "-Dlog4j.configurationFile=${path}");
    assert_eq!(config.file.id, "client-1.12.xml");
    assert_eq!(config.file.download.size, 888);
}

#[test]
fn rejects_a_version_without_a_main_class() {
    assert!(serde_json::from_str::<Version>(r#"{"id":"x","type":"release"}"#).is_err());
}

#[test]
fn the_server_download_is_optional() {
    let version = fixture("1.20.1");
    let server = version.downloads.server.unwrap();
    assert!(server.url.ends_with("/server.jar"));

    let downloads: Downloads =
        serde_json::from_str(r#"{"client": {"sha1": "a", "size": 1, "url": "u"}}"#).unwrap();
    assert_eq!(downloads.server, None);
}

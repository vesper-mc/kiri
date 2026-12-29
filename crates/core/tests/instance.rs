use std::{collections::BTreeMap, path::PathBuf};

use kiri_core::instance::{Instance, InstanceId, QuickPlay, Resolution};
use kiri_meta::side::Side;

#[test]
fn defaults_are_omitted_from_json() {
    let instance = Instance::new("main", "1.20.1");

    let json = serde_json::to_value(&instance).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "name": "main", "version": "1.20.1" })
    );
}

#[test]
fn old_instance_json_deserializes_with_default_launch_settings() {
    let instance: Instance = serde_json::from_str(r#"{"version":"1.20.1"}"#).unwrap();

    assert_eq!(instance.version, "1.20.1");
    assert_eq!(instance.resolution, None);
    assert!(!instance.demo);
    assert_eq!(instance.quick_play, None);
    assert_eq!(instance.quick_play_path, None);
    assert!(instance.wrapper_command.is_empty());
    assert!(instance.env.is_empty());
}

#[test]
fn wrapper_command_and_env_round_trip_through_json() {
    let env = BTreeMap::from([
        ("DRI_PRIME".to_owned(), "1".to_owned()),
        ("MANGOHUD_CONFIG".to_owned(), "fps_limit=60".to_owned()),
    ]);
    let instance = Instance {
        wrapper_command: vec!["gamemoderun".to_owned(), "mangohud".to_owned()],
        env: env.clone(),
        ..Instance::new("main", "1.20.1")
    };

    let value = serde_json::to_value(&instance).unwrap();
    assert_eq!(
        value["wrapperCommand"],
        serde_json::json!(["gamemoderun", "mangohud"])
    );
    assert_eq!(
        value["env"],
        serde_json::json!({
            "DRI_PRIME": "1",
            "MANGOHUD_CONFIG": "fps_limit=60",
        })
    );

    let parsed: Instance = serde_json::from_value(value).unwrap();
    assert_eq!(parsed.wrapper_command, ["gamemoderun", "mangohud"]);
    assert_eq!(parsed.env, env);
}

#[test]
fn launch_settings_round_trip_through_json() {
    for quick_play in [
        QuickPlay::Singleplayer("My World".to_owned()),
        QuickPlay::Multiplayer("play.example.com:25565".to_owned()),
        QuickPlay::Realms("realm-42".to_owned()),
    ] {
        let instance = Instance {
            resolution: Some(Resolution {
                width: 1280,
                height: 720,
            }),
            demo: true,
            quick_play: Some(quick_play.clone()),
            quick_play_path: Some(PathBuf::from("/tmp/quickplay.json")),
            ..Instance::new("main", "1.20.1")
        };

        let json = serde_json::to_string(&instance).unwrap();
        let parsed: Instance = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.resolution, instance.resolution);
        assert!(parsed.demo);
        assert_eq!(parsed.quick_play, Some(quick_play));
        assert_eq!(parsed.quick_play_path, instance.quick_play_path);
    }
}

#[test]
fn generated_ids_differ_and_parse_again() {
    let first = InstanceId::generate();
    let second = InstanceId::generate();

    assert_ne!(first, second);
    assert_eq!(first.as_str().len(), 16);
    assert_eq!(InstanceId::parse(first.as_str()), Some(first));
}

#[test]
fn ids_are_plain_directory_names() {
    ["main", "1.20.1", "Skyblock_2-final"]
        .iter()
        .for_each(|text| assert_eq!(InstanceId::parse(text).unwrap().to_string(), *text));
    ["", ".", "..", "../x", "a/b", ".hidden", "a b", "a\\b", "ü"]
        .iter()
        .for_each(|text| assert_eq!(InstanceId::parse(text), None, "{text:?}"));
}

#[test]
fn only_servers_store_their_side() {
    let client = Instance::new("main", "1.20.1");
    let server = Instance {
        side: Side::Server,
        ..client.clone()
    };

    assert!(!serde_json::to_string(&client).unwrap().contains("side"));
    let stored = serde_json::to_string(&server).unwrap();
    assert!(stored.contains(r#""side":"server""#));
    assert!(
        serde_json::from_str::<Instance>(&stored)
            .unwrap()
            .side
            .is_server()
    );
}

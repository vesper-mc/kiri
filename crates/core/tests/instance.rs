use std::{collections::BTreeMap, path::PathBuf};

use kiri_core::instance::{Instance, QuickPlay, Resolution};

#[test]
fn defaults_are_omitted_from_json() {
    let instance = Instance {
        name: "main".to_owned(),
        version: "1.20.1".to_owned(),
        ..Instance::default()
    };

    let json = serde_json::to_value(&instance).unwrap();
    assert_eq!(json, serde_json::json!({ "version": "1.20.1" }));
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
        name: "main".to_owned(),
        version: "1.20.1".to_owned(),
        wrapper_command: vec!["gamemoderun".to_owned(), "mangohud".to_owned()],
        env: env.clone(),
        ..Instance::default()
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
            name: "main".to_owned(),
            version: "1.20.1".to_owned(),
            resolution: Some(Resolution {
                width: 1280,
                height: 720,
            }),
            demo: true,
            quick_play: Some(quick_play.clone()),
            quick_play_path: Some(PathBuf::from("/tmp/quickplay.json")),
            ..Instance::default()
        };

        let json = serde_json::to_string(&instance).unwrap();
        let parsed: Instance = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.resolution, instance.resolution);
        assert!(parsed.demo);
        assert_eq!(parsed.quick_play, Some(quick_play));
        assert_eq!(parsed.quick_play_path, instance.quick_play_path);
    }
}

mod common;

use std::{fs, path::Path};

use kiri_core::other_launcher::{ForeignInstance, OtherLauncher};
use kiri_meta::loader::Loader;

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

#[test]
fn official_profiles_are_read_with_their_loader_and_memory() {
    let location = common::fresh_dir("other_official");
    let profiles = serde_json::json!({ "profiles": {
        "1": { "name": "", "lastVersionId": "latest-release", "type": "latest-release" },
        "2": {
            "name": "Modded",
            "lastVersionId": "fabric-loader-0.16.9-1.20.1",
            "gameDir": "/games/modded",
            "javaArgs": "-Xmx4G -XX:+UseZGC"
        },
        "3": { "name": "Forge", "lastVersionId": "1.20.1-forge-47.2.0" },
        "4": { "name": "NeoForge", "lastVersionId": "neoforge-21.1.77" },
        "5": { "name": "Quilt", "lastVersionId": "quilt-loader-0.26.0-1.20.1" },
        "6": { "name": "Unknown", "lastVersionId": "1.20.1-OptiFine" }
    }});
    write(
        &location.join("launcher_profiles.json"),
        &profiles.to_string(),
    );
    [
        ("fabric-loader-0.16.9-1.20.1", "1.20.1"),
        ("1.20.1-forge-47.2.0", "1.20.1"),
        ("neoforge-21.1.77", "1.21.1"),
        ("quilt-loader-0.26.0-1.20.1", "1.20.1"),
        ("1.20.1-OptiFine", "1.20.1"),
    ]
    .iter()
    .for_each(|(id, base)| {
        write(
            &location.join(format!("versions/{id}/{id}.json")),
            &format!(r#"{{"id":"{id}","inheritsFrom":"{base}"}}"#),
        );
    });

    let instances = OtherLauncher::Official.instances(&location).unwrap();

    let summaries: Vec<_> = instances
        .iter()
        .map(|instance| {
            (
                instance.name.as_str(),
                instance.version.as_str(),
                instance.loader.clone(),
            )
        })
        .collect();
    assert_eq!(
        summaries,
        [
            ("latest-release", "latest-release", None),
            ("Modded", "1.20.1", Some(Loader::fabric("0.16.9"))),
            ("Forge", "1.20.1", Some(Loader::forge("47.2.0"))),
            ("NeoForge", "1.21.1", Some(Loader::neoforge("21.1.77"))),
            ("Quilt", "1.20.1", Some(Loader::quilt("0.26.0"))),
            ("Unknown", "1.20.1-OptiFine", None),
        ]
    );
    assert_eq!(instances[0].game_dir, location);
    assert_eq!(instances[1].game_dir, Path::new("/games/modded"));
    assert_eq!(instances[1].max_memory_mib, Some(4096));
    assert_eq!(instances[1].jvm_args, ["-XX:+UseZGC"]);
}

#[test]
fn prism_instances_are_read_with_overridden_settings_only() {
    let location = common::fresh_dir("other_prism");
    write(
        &location.join("prismlauncher.cfg"),
        "[General]\nInstanceDir=games\n",
    );
    write(
        &location.join("games/a/mmc-pack.json"),
        r#"{"components":[
            {"uid":"org.lwjgl3","version":"3.3.1"},
            {"uid":"net.minecraft","version":"1.20.1"},
            {"uid":"net.fabricmc.intermediary"},
            {"uid":"net.fabricmc.fabric-loader","version":"0.16.9"}
        ]}"#,
    );
    write(
        &location.join("games/a/instance.cfg"),
        "[General]\nname=Mein Pack\nOverrideMemory=true\nMaxMemAlloc=6144\nOverrideJavaArgs=false\nJvmArgs=-Dunused\n",
    );
    fs::create_dir_all(location.join("games/a/minecraft")).unwrap();
    write(
        &location.join("games/plain/mmc-pack.json"),
        r#"{"components":[{"uid":"net.minecraft","version":"1.7.10"}]}"#,
    );
    fs::create_dir_all(location.join("games/_LAUNCHER_TEMP")).unwrap();

    let instances = OtherLauncher::Prism.instances(&location).unwrap();

    assert_eq!(
        instances,
        [
            ForeignInstance {
                name: "Mein Pack".to_owned(),
                version: "1.20.1".to_owned(),
                loader: Some(Loader::fabric("0.16.9")),
                game_dir: location.join("games/a/minecraft"),
                jvm_args: Vec::new(),
                max_memory_mib: Some(6144),
            },
            ForeignInstance {
                name: "plain".to_owned(),
                version: "1.7.10".to_owned(),
                loader: None,
                game_dir: location.join("games/plain/.minecraft"),
                jvm_args: Vec::new(),
                max_memory_mib: None,
            },
        ]
    );
}

#[test]
fn a_launcher_that_is_not_installed_has_no_instances() {
    let location = common::fresh_dir("other_missing").join("nothing");

    [OtherLauncher::Official, OtherLauncher::Prism]
        .iter()
        .for_each(|launcher| {
            assert!(launcher.instances(&location).unwrap().is_empty());
            assert!(!launcher.default_locations().is_empty());
        });
}

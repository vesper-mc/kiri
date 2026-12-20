use std::fs;

use kiri_core::launch::profile;
use kiri_meta::{
    profile::VersionProfile,
    version::{Argument, Version},
};

fn fixture(id: &str) -> Version {
    let file = format!(
        "{}/../meta/tests/fixtures/{id}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap()
}

#[test]
fn merges_modern_profile_keeping_base_id_and_putting_loader_libraries_first() {
    let base = fixture("1.20.1");
    let loader: VersionProfile = serde_json::from_str(
        r#"{
            "id": "fabric-loader-0.16.9-1.20.1",
            "inheritsFrom": "1.20.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": {
                "game": ["--fabricFlag"],
                "jvm": ["-DFabricMcEmu= net.minecraft.client.main.Main "]
            },
            "libraries": [
                { "name": "org.ow2.asm:asm:9.7.1", "url": "https://maven.fabricmc.net/" }
            ]
        }"#,
    )
    .unwrap();

    let merged = profile::merge(&base, &loader);

    assert_eq!(merged.id, "1.20.1");
    assert_eq!(
        merged.main_class,
        "net.fabricmc.loader.impl.launch.knot.KnotClient"
    );
    assert_eq!(merged.libraries[0].name, "org.ow2.asm:asm:9.7.1");
    assert_eq!(merged.libraries.len(), base.libraries.len() + 1);
    let arguments = merged.arguments.unwrap();
    assert_eq!(
        arguments.jvm.last(),
        Some(&Argument::Plain(
            "-DFabricMcEmu= net.minecraft.client.main.Main ".to_owned()
        ))
    );
    assert_eq!(
        arguments.game.last(),
        Some(&Argument::Plain("--fabricFlag".to_owned()))
    );
}

#[test]
fn merges_legacy_base_with_modern_profile_arguments() {
    let base = fixture("1.12.2");
    let loader: VersionProfile = serde_json::from_str(
        r#"{
            "id": "fabric-loader-0.16.9-1.12.2",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": {
                "game": [],
                "jvm": ["-DFabricMcEmu= net.minecraft.client.main.Main "]
            },
            "libraries": []
        }"#,
    )
    .unwrap();

    let merged = profile::merge(&base, &loader);

    assert!(merged.minecraft_arguments.is_none());
    let arguments = merged.arguments.unwrap();
    assert!(arguments.jvm.contains(&Argument::Plain("-cp".to_owned())));
    assert!(arguments.jvm.contains(&Argument::Plain(
        "-DFabricMcEmu= net.minecraft.client.main.Main ".to_owned()
    )));
    assert!(
        arguments
            .game
            .contains(&Argument::Plain("--username".to_owned()))
    );
}

#[test]
fn merges_legacy_base_with_legacy_minecraft_arguments() {
    let base = fixture("1.12.2");
    let loader: VersionProfile = serde_json::from_str(
        r#"{
            "id": "1.12.2-forge1.12.2-14.23.5.2847",
            "mainClass": "net.minecraft.launchwrapper.Launch",
            "minecraftArguments": "--username ${auth_player_name} --tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker",
            "libraries": []
        }"#,
    )
    .unwrap();

    let merged = profile::merge(&base, &loader);

    assert!(merged.arguments.is_none());
    assert!(merged.minecraft_arguments.unwrap().contains("FMLTweaker"));
}

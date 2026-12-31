use kiri_meta::{
    profile::{ServerLaunchSpec, ServerProfile, VerifiedFile, VersionProfile},
    version::{Argument, JavaVersion},
};

#[test]
fn parses_fabric_style_profile() {
    let profile: VersionProfile = serde_json::from_str(
        r#"{
            "id": "fabric-loader-0.16.9-1.20.1",
            "inheritsFrom": "1.20.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": {
                "game": [],
                "jvm": ["-DFabricMcEmu= net.minecraft.client.main.Main "]
            },
            "libraries": [
                {
                    "name": "org.ow2.asm:asm:9.7.1",
                    "url": "https://maven.fabricmc.net/",
                    "sha1": "f0ed132a49244b042cd0e15702ab9f2ce3cc8436",
                    "size": 126093
                }
            ]
        }"#,
    )
    .unwrap();

    assert_eq!(profile.id, "fabric-loader-0.16.9-1.20.1");
    assert_eq!(profile.inherits_from.as_deref(), Some("1.20.1"));
    assert_eq!(
        profile.main_class.as_deref(),
        Some("net.fabricmc.loader.impl.launch.knot.KnotClient")
    );
    assert_eq!(
        profile.arguments.unwrap().jvm,
        [Argument::Plain(
            "-DFabricMcEmu= net.minecraft.client.main.Main ".to_owned()
        )]
    );
    let library = &profile.libraries[0];
    assert_eq!(library.url.as_deref(), Some("https://maven.fabricmc.net/"));
    assert_eq!(
        library.sha1.as_deref(),
        Some("f0ed132a49244b042cd0e15702ab9f2ce3cc8436")
    );
    assert_eq!(library.size, Some(126093));
}

#[test]
fn parses_modern_forge_style_profile_with_empty_download_url() {
    let profile: VersionProfile = serde_json::from_str(
        r#"{
            "id": "1.20.1-forge-47.3.0",
            "inheritsFrom": "1.20.1",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "libraries": [
                {
                    "name": "net.minecraftforge:forge:1.20.1-47.3.0:client",
                    "downloads": {
                        "artifact": {
                            "path": "net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-client.jar",
                            "url": "",
                            "sha1": "0123456789abcdef0123456789abcdef01234567",
                            "size": 12345
                        }
                    }
                }
            ]
        }"#,
    )
    .unwrap();

    let artifact = profile.libraries[0]
        .downloads
        .as_ref()
        .unwrap()
        .artifact
        .as_ref()
        .unwrap();
    assert_eq!(artifact.download.url, "");
    assert_eq!(artifact.download.size, 12345);
}

#[test]
fn parses_legacy_forge_version_info() {
    let profile: VersionProfile = serde_json::from_str(
        r#"{
            "id": "1.12.2-forge1.12.2-14.23.5.2847",
            "inheritsFrom": "1.12.2",
            "mainClass": "net.minecraft.launchwrapper.Launch",
            "minecraftArguments": "--username ${auth_player_name} --tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker",
            "libraries": [
                {
                    "name": "org.scala-lang:scala-compiler:2.11.1",
                    "url": "https://maven.minecraftforge.net/",
                    "clientreq": false
                }
            ]
        }"#,
    )
    .unwrap();

    assert!(profile.arguments.is_none());
    assert!(profile.minecraft_arguments.unwrap().contains("FMLTweaker"));
    assert_eq!(profile.libraries[0].clientreq, Some(false));
    assert!(profile.libraries[0].sha1.is_none());
}

#[test]
fn server_profile_round_trips_all_launch_specs() {
    let specs = [
        ServerLaunchSpec::BundledJar {
            jar: "loaders/paper/1.21.4/123/paper.jar".to_owned(),
            bundle_dir: "loaders/paper/1.21.4/123/bundle".to_owned(),
        },
        ServerLaunchSpec::ShimJar {
            library: "net/minecraftforge/forge/1.21.1-52.0.1/forge-1.21.1-52.0.1-shim.jar"
                .to_owned(),
        },
        ServerLaunchSpec::ArgsFile {
            unix: Some("net/neoforged/neoforge/21.1.72/unix_args.txt".to_owned()),
            windows: Some("net/neoforged/neoforge/21.1.72/win_args.txt".to_owned()),
        },
        ServerLaunchSpec::Classpath {
            main_class: "net.minecraft.launchwrapper.Launch".to_owned(),
            libraries: vec!["net/minecraftforge/forge/1.12.2/forge.jar".to_owned()],
            include_server_jar: true,
        },
    ];
    for launch in specs {
        let profile = ServerProfile {
            id: "test-server".to_owned(),
            java_version: Some(JavaVersion {
                component: "java-runtime-delta".to_owned(),
                major_version: 21,
            }),
            launch,
            files: vec![VerifiedFile {
                path: "loaders/paper/1.21.4/123/paper.jar".to_owned(),
                sha1: None,
                sha256: Some("abcd".to_owned()),
                size: Some(42),
            }],
        };
        let encoded = serde_json::to_value(&profile).unwrap();
        let decoded: ServerProfile = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, profile);
    }
}

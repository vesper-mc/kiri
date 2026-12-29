mod common;

#[cfg(unix)]
#[path = "launch/console.rs"]
mod console;
#[path = "launch/headless.rs"]
mod headless;
#[path = "launch/java.rs"]
mod java;
#[path = "launch/profile.rs"]
mod profile;
#[path = "launch/template.rs"]
mod template;

#[cfg(unix)]
mod unix {

    use std::{collections::BTreeMap, fs, path::PathBuf};

    use kiri_auth::account::{self, Account, Session};
    use kiri_core::{
        instance::{Instance, InstanceId, QuickPlay, Resolution},
        launch::{
            Launch, LaunchCommand, LaunchOptions, ResolutionOverride, headless::HeadlessMode,
        },
        paths::Paths,
    };
    use kiri_meta::{assets::AssetIndex, rules::Environment, version::Version};
    use serde_json::{Value, json};

    const LINUX: Environment = Environment {
        os: "linux",
        arch: "x86_64",
        features: &[],
    };
    const MAC: Environment = Environment {
        os: "osx",
        arch: "arm64",
        features: &[],
    };
    const WINDOWS: Environment = Environment {
        os: "windows",
        arch: "x86_64",
        features: &[],
    };

    fn fixture(id: &str) -> Version {
        let file = format!(
            "{}/../meta/tests/fixtures/{id}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap()
    }

    fn asset_index(flags: &Value) -> AssetIndex {
        let mut index = json!({ "objects": {} });
        index
            .as_object_mut()
            .unwrap()
            .extend(flags.as_object().unwrap().clone());
        serde_json::from_value(index).unwrap()
    }

    fn steve() -> Instance {
        Instance {
            id: InstanceId::parse("main").unwrap(),
            ..Instance::new("Steve's world", "1.20.1")
        }
    }

    fn steve_session() -> Session {
        Account::offline("Steve").unwrap().session()
    }

    fn build(version: &Version, instance: &Instance, environment: &Environment) -> LaunchCommand {
        build_with_index(version, &asset_index(&json!({})), instance, environment)
    }

    fn build_for(version: &Version, session: &Session) -> LaunchCommand {
        launch_command(version, &asset_index(&json!({})), &steve(), session, &LINUX)
    }

    fn build_with_index(
        version: &Version,
        index: &AssetIndex,
        instance: &Instance,
        environment: &Environment,
    ) -> LaunchCommand {
        launch_command(version, index, instance, &steve_session(), environment)
    }

    fn launch_command(
        version: &Version,
        index: &AssetIndex,
        instance: &Instance,
        session: &Session,
        environment: &Environment,
    ) -> LaunchCommand {
        launch_command_with_options(
            version,
            index,
            instance,
            session,
            environment,
            &LaunchOptions::default(),
        )
    }

    fn launch_command_with_options(
        version: &Version,
        index: &AssetIndex,
        instance: &Instance,
        session: &Session,
        environment: &Environment,
        options: &LaunchOptions,
    ) -> LaunchCommand {
        Launch {
            version,
            asset_index: index,
            instance,
            session,
            paths: &Paths::new("/data/kiri"),
            environment,
            java_executable: &PathBuf::from("/java/bin/java"),
            options,
        }
        .command()
    }

    fn value_after<'a>(arguments: &'a [String], flag: &str) -> &'a str {
        let position = arguments
            .iter()
            .position(|argument| argument == flag)
            .unwrap();
        &arguments[position + 1]
    }

    fn position_of(arguments: &[String], wanted: &str) -> usize {
        arguments
            .iter()
            .position(|argument| argument == wanted)
            .unwrap()
    }

    #[test]
    fn runs_the_given_java_in_the_instance_game_directory() {
        let command = build(&fixture("1.20.1"), &steve(), &LINUX);

        assert_eq!(command.executable, PathBuf::from("/java/bin/java"));
        assert_eq!(
            command.working_directory,
            PathBuf::from("/data/kiri/instances/main/.minecraft")
        );
    }

    #[test]
    fn windows_rules_select_windows_jvm_arguments_and_libraries() {
        let version = fixture("1.20.1");
        let windows = build(&version, &steve(), &WINDOWS);
        let linux = build(&version, &steve(), &LINUX);
        let mac = build(&version, &steve(), &MAC);
        let heap_dump =
        "-XX:HeapDumpPath=MojangTricksIntelDriversForPerformance_javaw.exe_minecraft.exe.heapdump"
            .to_owned();
        let start_on_first = "-XstartOnFirstThread".to_owned();

        assert!(windows.arguments.contains(&heap_dump));
        assert!(!linux.arguments.contains(&heap_dump));
        assert!(!mac.arguments.contains(&heap_dump));

        assert!(mac.arguments.contains(&start_on_first));
        assert!(!windows.arguments.contains(&start_on_first));
        assert!(!linux.arguments.contains(&start_on_first));

        let windows_cp = value_after(&windows.arguments, "-cp");
        assert!(windows_cp.contains("natives-windows"), "{windows_cp}");
        assert!(!windows_cp.contains("natives-linux"), "{windows_cp}");
        assert!(!windows_cp.contains("natives-macos"), "{windows_cp}");
    }

    #[test]
    fn no_argument_keeps_an_unresolved_placeholder() {
        ["1.7.10", "1.12.2", "1.16.5", "1.20.1", "26.4.1"]
            .iter()
            .for_each(|id| {
                let command = build(&fixture(id), &steve(), &LINUX);

                command
                    .arguments
                    .iter()
                    .for_each(|argument| assert!(!argument.contains("${"), "{id}: {argument}"));
            });
    }

    #[test]
    fn modern_arguments_put_the_main_class_between_jvm_and_game_arguments() {
        let arguments = build(&fixture("1.20.1"), &steve(), &LINUX).arguments;

        let main_class = position_of(&arguments, "net.minecraft.client.main.Main");
        assert!(position_of(&arguments, "-cp") < main_class);
        assert!(main_class < position_of(&arguments, "--username"));
    }

    #[test]
    fn game_arguments_carry_the_offline_account_and_instance_paths() {
        let arguments = build(&fixture("1.20.1"), &steve(), &LINUX).arguments;

        assert_eq!(value_after(&arguments, "--username"), "Steve");
        assert_eq!(
            value_after(&arguments, "--uuid"),
            account::offline_uuid("Steve")
        );
        assert_eq!(value_after(&arguments, "--accessToken"), "0");
        assert_eq!(value_after(&arguments, "--userType"), "legacy");
        assert_eq!(value_after(&arguments, "--version"), "1.20.1");
        assert_eq!(value_after(&arguments, "--versionType"), "release");
        assert_eq!(value_after(&arguments, "--assetIndex"), "5");
        assert_eq!(value_after(&arguments, "--assetsDir"), "/data/kiri/assets");
        assert_eq!(
            value_after(&arguments, "--gameDir"),
            "/data/kiri/instances/main/.minecraft"
        );
    }

    #[test]
    fn account_fields_without_an_offline_value_are_passed_empty() {
        let arguments = build(&fixture("1.20.1"), &steve(), &LINUX).arguments;

        assert_eq!(value_after(&arguments, "--clientId"), "");
        assert_eq!(value_after(&arguments, "--xuid"), "");
    }

    #[test]
    fn features_nobody_enabled_add_no_arguments() {
        let arguments = build(&fixture("1.20.1"), &steve(), &LINUX).arguments;

        ["--demo", "--width", "--height", "--quickPlayPath"]
            .iter()
            .for_each(|flag| assert!(!arguments.iter().any(|argument| argument == flag), "{flag}"));
    }

    #[test]
    fn jvm_arguments_point_at_the_natives_of_the_version() {
        let arguments = build(&fixture("1.20.1"), &steve(), &LINUX).arguments;

        assert!(
            arguments
                .contains(&"-Djava.library.path=/data/kiri/versions/1.20.1/natives".to_owned())
        );
        assert!(arguments.contains(&"-Dminecraft.launcher.brand=kiri".to_owned()));
        assert!(arguments.contains(&format!(
            "-Dminecraft.launcher.version={}",
            kiri_core::version()
        )));
    }

    #[test]
    fn newer_versions_keep_their_native_subdirectories() {
        let arguments = build(&fixture("26.4.1"), &steve(), &LINUX).arguments;

        assert!(
            arguments.contains(
                &"-Djava.library.path=/data/kiri/versions/26.4.1/natives/java".to_owned()
            )
        );
    }

    #[test]
    fn os_rules_choose_the_jvm_arguments() {
        let on_linux = build(&fixture("1.20.1"), &steve(), &LINUX).arguments;
        let on_mac = build(&fixture("1.20.1"), &steve(), &MAC).arguments;

        assert!(!on_linux.contains(&"-XstartOnFirstThread".to_owned()));
        assert!(on_mac.contains(&"-XstartOnFirstThread".to_owned()));
    }

    #[test]
    fn classpath_lists_the_libraries_then_the_client_jar() {
        let version = fixture("1.20.1");
        let arguments = build(&version, &steve(), &LINUX).arguments;

        let classpath = value_after(&arguments, "-cp");
        let entries: Vec<_> = classpath.split(':').collect();
        assert_eq!(
            entries.last(),
            Some(&"/data/kiri/versions/1.20.1/1.20.1.jar")
        );
        assert!(entries.len() > 2);
        assert!(entries.iter().all(|entry| entry.starts_with("/data/kiri/")));
        assert!(
            entries
                .contains(&"/data/kiri/libraries/com/mojang/brigadier/1.1.8/brigadier-1.1.8.jar")
        );
    }

    #[test]
    fn classpath_only_has_libraries_that_apply_to_the_os() {
        let on_linux = build(&fixture("1.20.1"), &steve(), &LINUX).arguments;
        let on_mac = build(&fixture("1.20.1"), &steve(), &MAC).arguments;

        let linux_natives = "lwjgl-3.3.1-natives-linux.jar";
        assert!(value_after(&on_linux, "-cp").contains(linux_natives));
        assert!(!value_after(&on_mac, "-cp").contains(linux_natives));
    }

    #[test]
    fn classpath_leaves_out_native_classifier_jars_of_old_libraries() {
        let arguments = build(&fixture("1.12.2"), &steve(), &LINUX).arguments;

        let classpath = value_after(&arguments, "-cp");
        assert!(classpath.contains("lwjgl-platform"));
        assert!(!classpath.contains("natives"));
    }

    #[test]
    fn legacy_versions_get_the_default_jvm_arguments_and_split_game_arguments() {
        let arguments = build(&fixture("1.7.10"), &steve(), &LINUX).arguments;

        assert_eq!(
            value_after(
                &arguments,
                "-Djava.library.path=/data/kiri/versions/1.7.10/natives"
            ),
            "-Dminecraft.launcher.brand=kiri"
        );
        assert!(
            position_of(&arguments, "-cp")
                < position_of(&arguments, "net.minecraft.client.main.Main")
        );
        assert_eq!(value_after(&arguments, "--username"), "Steve");
        assert_eq!(value_after(&arguments, "--userProperties"), "{}");
    }

    #[test]
    fn no_log4j_configuration_is_passed_so_the_game_prints_readable_lines() {
        let arguments = build(&fixture("1.20.1"), &steve(), &LINUX).arguments;

        assert!(
            !arguments
                .iter()
                .any(|argument| argument.starts_with("-Dlog4j.configurationFile"))
        );
    }

    #[test]
    fn instance_memory_and_jvm_arguments_come_first_and_stay_literal() {
        let instance = Instance {
            max_memory_mib: Some(4096),
            jvm_args: vec!["-Dkept=${as_is}".to_owned(), "-XX:+UseZGC".to_owned()],
            ..steve()
        };

        let arguments = build(&fixture("1.20.1"), &instance, &LINUX).arguments;

        assert_eq!(
            arguments[..3],
            ["-Xmx4096M", "-Dkept=${as_is}", "-XX:+UseZGC"]
        );
    }

    #[test]
    fn without_instance_settings_the_first_argument_is_the_versions_own() {
        let arguments = build(&fixture("1.20.1"), &steve(), &LINUX).arguments;

        assert!(
            !arguments
                .iter()
                .any(|argument| argument.starts_with("-Xmx"))
        );
        assert_eq!(
            arguments[0],
            "-Djava.library.path=/data/kiri/versions/1.20.1/natives"
        );
    }

    fn game_assets_for(flags: &Value) -> String {
        let mut version = fixture("1.7.10");
        version.minecraft_arguments = Some("${game_assets}".to_owned());
        version.asset_index.id = "legacy".to_owned();
        let command = build_with_index(&version, &asset_index(flags), &steve(), &LINUX);
        command.arguments.last().unwrap().clone()
    }

    #[test]
    fn game_assets_is_the_shared_asset_store_for_normal_indexes() {
        assert_eq!(game_assets_for(&json!({})), "/data/kiri/assets");
    }

    #[test]
    fn game_assets_is_the_by_name_directory_for_virtual_indexes() {
        assert_eq!(
            game_assets_for(&json!({ "virtual": true })),
            "/data/kiri/assets/virtual/legacy"
        );
    }

    #[test]
    fn another_game_directory_moves_the_working_directory_and_resources() {
        let options = LaunchOptions {
            game_directory: Some(PathBuf::from("/clients/Alice")),
            ..LaunchOptions::default()
        };
        let modern = launch_command_with_options(
            &fixture("1.20.1"),
            &asset_index(&json!({})),
            &steve(),
            &steve_session(),
            &LINUX,
            &options,
        );

        assert_eq!(modern.working_directory, PathBuf::from("/clients/Alice"));
        assert_eq!(
            value_after(&modern.arguments, "--gameDir"),
            "/clients/Alice"
        );
        assert_eq!(
            options.resources(&steve(), &Paths::new("/data/kiri")),
            PathBuf::from("/clients/Alice/resources")
        );
    }

    #[test]
    fn game_assets_is_the_instance_resources_for_map_to_resources_indexes() {
        assert_eq!(
            game_assets_for(&json!({ "virtual": true, "map_to_resources": true })),
            "/data/kiri/instances/main/.minecraft/resources"
        );
    }

    #[test]
    fn the_session_placeholder_has_the_legacy_token_format() {
        let mut version = fixture("1.7.10");
        version.minecraft_arguments = Some("${auth_session}".to_owned());

        let command = build(&version, &steve(), &LINUX);

        assert_eq!(
            command.arguments.last().unwrap(),
            &format!("token:0:{}", account::offline_uuid("Steve"))
        );
    }

    #[test]
    fn a_microsoft_session_hands_its_token_and_type_to_the_game() {
        let mut version = fixture("1.20.1");
        version.arguments = None;
        version.minecraft_arguments =
        Some("--username ${auth_player_name} --accessToken ${auth_access_token} --userType ${user_type} --uuid ${auth_uuid}".to_owned());
        let session = Session {
            name: "Alex".to_owned(),
            uuid: "0123456789abcdef0123456789abcdef".to_owned(),
            access_token: "secret-token".to_owned(),
            user_type: "msa",
        };

        let command = build_for(&version, &session);

        assert_eq!(value_after(&command.arguments, "--username"), "Alex");
        assert_eq!(
            value_after(&command.arguments, "--accessToken"),
            "secret-token"
        );
        assert_eq!(value_after(&command.arguments, "--userType"), "msa");
        assert_eq!(
            value_after(&command.arguments, "--uuid"),
            "0123456789abcdef0123456789abcdef"
        );
    }

    #[test]
    fn a_version_without_any_game_arguments_ends_with_the_main_class() {
        let mut version = fixture("1.7.10");
        version.minecraft_arguments = None;

        let command = build(&version, &steve(), &LINUX);

        assert_eq!(
            command.arguments.last().unwrap(),
            "net.minecraft.client.main.Main"
        );
    }

    #[test]
    fn merged_fabric_profile_uses_knot_client_and_deduplicates_asm() {
        let base = fixture("1.20.1");
        let loader: kiri_meta::profile::VersionProfile = serde_json::from_str(
        r#"{
            "id": "fabric-loader-0.16.9-1.20.1",
            "inheritsFrom": "1.20.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": {
                "game": [],
                "jvm": ["-DFabricMcEmu= net.minecraft.client.main.Main "]
            },
            "libraries": [
                { "name": "org.ow2.asm:asm:9.7.1", "url": "https://maven.fabricmc.net/" },
                { "name": "net.fabricmc:fabric-loader:0.16.9", "url": "https://maven.fabricmc.net/" }
            ]
        }"#,
    )
    .unwrap();
        let merged = kiri_core::launch::profile::merge(&base, &loader);

        let command = build(&merged, &steve(), &LINUX);
        let classpath = value_after(&command.arguments, "-cp");
        assert!(
            command
                .arguments
                .contains(&"net.fabricmc.loader.impl.launch.knot.KnotClient".to_owned())
        );
        assert!(classpath.contains("org/ow2/asm/asm/9.7.1/asm-9.7.1.jar"));
        assert!(!classpath.contains("org/ow2/asm/asm/9.3/asm-9.3.jar"));
        assert!(classpath.contains("net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar"));
    }

    #[test]
    fn merged_modern_forge_profile_expands_ignore_list_and_keeps_local_client_jar() {
        let base = fixture("1.20.1");
        let loader: kiri_meta::profile::VersionProfile = serde_json::from_str(
        r#"{
            "id": "1.20.1-forge-47.3.0",
            "inheritsFrom": "1.20.1",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "arguments": {
                "game": ["--launchTarget", "forgeclient"],
                "jvm": [
                    "-DignoreList=bootstraplauncher,${version_name}.jar",
                    "-DlibraryDirectory=${library_directory}"
                ]
            },
            "libraries": [
                {
                    "name": "net.minecraftforge:forge:1.20.1-47.3.0:client",
                    "downloads": {
                        "artifact": {
                            "path": "net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-client.jar",
                            "url": "",
                            "sha1": "0",
                            "size": 1
                        }
                    }
                },
                {
                    "name": "net.minecraftforge:forge:1.20.1-47.3.0:universal",
                    "url": "https://maven.minecraftforge.net/"
                }
            ]
        }"#,
    )
    .unwrap();
        let merged = kiri_core::launch::profile::merge(&base, &loader);

        let command = build(&merged, &steve(), &LINUX);
        assert!(
            command
                .arguments
                .contains(&"-DignoreList=bootstraplauncher,1.20.1.jar".to_owned())
        );
        assert!(
            command
                .arguments
                .contains(&"-DlibraryDirectory=/data/kiri/libraries".to_owned())
        );
        let classpath = value_after(&command.arguments, "-cp");
        assert!(classpath.contains("forge-1.20.1-47.3.0-client.jar"));
        assert!(classpath.contains("forge-1.20.1-47.3.0-universal.jar"));
        assert!(classpath.ends_with("/data/kiri/versions/1.20.1/1.20.1.jar"));
    }

    #[test]
    fn merged_legacy_forge_profile_replaces_minecraft_arguments_and_drops_clientreq_false() {
        let base = fixture("1.12.2");
        let loader: kiri_meta::profile::VersionProfile = serde_json::from_str(
        r#"{
            "id": "1.12.2-forge1.12.2-14.23.5.2847",
            "inheritsFrom": "1.12.2",
            "mainClass": "net.minecraft.launchwrapper.Launch",
            "minecraftArguments": "--username ${auth_player_name} --tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker",
            "libraries": [
                { "name": "org.scala-lang:scala-compiler:2.11.1", "clientreq": false },
                { "name": "net.minecraft:launchwrapper:1.12", "url": "https://libraries.minecraft.net/" }
            ]
        }"#,
    )
    .unwrap();
        let merged = kiri_core::launch::profile::merge(&base, &loader);

        let command = build(&merged, &steve(), &LINUX);
        assert_eq!(
            value_after(&command.arguments, "--tweakClass"),
            "net.minecraftforge.fml.common.launcher.FMLTweaker"
        );
        let classpath = value_after(&command.arguments, "-cp");
        assert!(classpath.contains("launchwrapper-1.12.jar"));
        assert!(!classpath.contains("scala-compiler"));
    }

    #[test]
    fn modern_version_enables_demo_resolution_and_quick_play_with_no_unresolved_placeholders() {
        let index = asset_index(&json!({}));
        for id in ["1.20.1", "26.4.1"] {
            let version = fixture(id);
            for (quick_play, flag, target) in [
                (
                    QuickPlay::Singleplayer("MyWorld".to_owned()),
                    "--quickPlaySingleplayer",
                    "MyWorld",
                ),
                (
                    QuickPlay::Multiplayer("play.example.com:25565".to_owned()),
                    "--quickPlayMultiplayer",
                    "play.example.com:25565",
                ),
                (
                    QuickPlay::Realms("realm-1".to_owned()),
                    "--quickPlayRealms",
                    "realm-1",
                ),
            ] {
                let instance = Instance {
                    resolution: Some(Resolution {
                        width: 1280,
                        height: 720,
                    }),
                    demo: true,
                    quick_play: Some(quick_play),
                    quick_play_path: Some(PathBuf::from("/tmp/quickplay.json")),
                    ..steve()
                };
                let command = launch_command_with_options(
                    &version,
                    &index,
                    &instance,
                    &steve_session(),
                    &LINUX,
                    &LaunchOptions::default(),
                );

                assert!(command.arguments.contains(&"--demo".to_owned()));
                assert_eq!(value_after(&command.arguments, "--width"), "1280");
                assert_eq!(value_after(&command.arguments, "--height"), "720");
                assert_eq!(
                    value_after(&command.arguments, "--quickPlayPath"),
                    "/tmp/quickplay.json"
                );
                assert_eq!(value_after(&command.arguments, flag), target);
                assert!(
                    !command
                        .arguments
                        .iter()
                        .any(|argument| argument.contains("${"))
                );
            }
        }
    }

    #[test]
    fn launch_options_override_instance_resolution_with_auto_and_disable_demo() {
        let index = asset_index(&json!({}));
        let version = fixture("1.16.5");
        let instance = Instance {
            resolution: Some(Resolution {
                width: 1920,
                height: 1080,
            }),
            demo: true,
            ..steve()
        };
        let options = LaunchOptions {
            resolution: Some(ResolutionOverride::Auto),
            demo: Some(false),
            ..LaunchOptions::default()
        };

        let command = launch_command_with_options(
            &version,
            &index,
            &instance,
            &steve_session(),
            &LINUX,
            &options,
        );

        assert!(!command.arguments.contains(&"--demo".to_owned()));
        assert!(!command.arguments.contains(&"--width".to_owned()));
        assert!(!command.arguments.contains(&"--height".to_owned()));
    }

    #[test]
    fn launch_options_add_to_the_jvm_arguments_and_environment_of_the_instance() {
        let version = fixture("1.20.1");
        let instance = Instance {
            max_memory_mib: Some(2048),
            jvm_args: vec!["-Dinstance=1".to_owned()],
            env: BTreeMap::from([
                ("KEPT".to_owned(), "instance".to_owned()),
                ("CHANGED".to_owned(), "instance".to_owned()),
            ]),
            ..steve()
        };
        let options = LaunchOptions {
            jvm_args: vec!["-Xmx1G".to_owned()],
            env: BTreeMap::from([
                ("CHANGED".to_owned(), "launch".to_owned()),
                ("NEW".to_owned(), "launch".to_owned()),
            ]),
            ..LaunchOptions::default()
        };

        let command = launch_command_with_options(
            &version,
            &asset_index(&json!({})),
            &instance,
            &steve_session(),
            &LINUX,
            &options,
        );

        assert_eq!(
            command.arguments[..3],
            ["-Xmx2048M", "-Dinstance=1", "-Xmx1G"]
        );
        assert_eq!(
            command.env,
            BTreeMap::from([
                ("CHANGED".to_owned(), "launch".to_owned()),
                ("KEPT".to_owned(), "instance".to_owned()),
                ("NEW".to_owned(), "launch".to_owned()),
            ])
        );
    }

    #[test]
    fn legacy_version_appends_demo_resolution_and_server_arguments() {
        let index = asset_index(&json!({}));
        for id in ["1.7.10", "1.12.2"] {
            let version = fixture(id);
            let instance = Instance {
                resolution: Some(Resolution {
                    width: 854,
                    height: 480,
                }),
                demo: true,
                quick_play: Some(QuickPlay::Multiplayer("[::1]:25565".to_owned())),
                ..steve()
            };

            let command = launch_command_with_options(
                &version,
                &index,
                &instance,
                &steve_session(),
                &LINUX,
                &LaunchOptions::default(),
            );

            assert!(command.arguments.contains(&"--demo".to_owned()));
            assert_eq!(value_after(&command.arguments, "--width"), "854");
            assert_eq!(value_after(&command.arguments, "--height"), "480");
            assert_eq!(value_after(&command.arguments, "--server"), "::1");
            assert_eq!(value_after(&command.arguments, "--port"), "25565");
        }
    }

    #[test]
    fn legacy_multiplayer_without_port_omits_port_flag() {
        let index = asset_index(&json!({}));
        let version = fixture("1.12.2");
        let instance = Instance {
            quick_play: Some(QuickPlay::Multiplayer("mc.example.com".to_owned())),
            ..steve()
        };

        let command = launch_command_with_options(
            &version,
            &index,
            &instance,
            &steve_session(),
            &LINUX,
            &LaunchOptions::default(),
        );

        assert_eq!(
            value_after(&command.arguments, "--server"),
            "mc.example.com"
        );
        assert!(!command.arguments.contains(&"--port".to_owned()));
    }

    #[test]
    fn single_word_wrapper_prepends_java_executable_before_arguments() {
        let version = fixture("1.20.1");
        let base = build(&version, &steve(), &LINUX);
        let wrapped_instance = Instance {
            wrapper_command: vec!["gamemoderun".to_owned()],
            ..steve()
        };

        let wrapped = build(&version, &wrapped_instance, &LINUX);

        assert_eq!(wrapped.executable, std::path::Path::new("gamemoderun"));
        assert_eq!(wrapped.arguments[0], base.executable.to_string_lossy());
        assert_eq!(&wrapped.arguments[1..], base.arguments.as_slice());
        assert_eq!(wrapped.working_directory, base.working_directory);
    }

    #[test]
    fn multi_word_wrapper_keeps_wrapper_arguments_before_java() {
        let version = fixture("1.20.1");
        let base = build(&version, &steve(), &LINUX);
        let wrapped_instance = Instance {
            wrapper_command: vec![
                "gamescope".to_owned(),
                "-W".to_owned(),
                "1920".to_owned(),
                "-H".to_owned(),
                "1080".to_owned(),
                "--".to_owned(),
            ],
            ..steve()
        };

        let wrapped = build(&version, &wrapped_instance, &LINUX);

        assert_eq!(wrapped.executable, std::path::Path::new("gamescope"));
        assert_eq!(
            &wrapped.arguments[..6],
            [
                "-W",
                "1920",
                "-H",
                "1080",
                "--",
                &base.executable.to_string_lossy()
            ]
        );
        assert_eq!(&wrapped.arguments[6..], base.arguments.as_slice());
    }

    fn headless_jvm_arguments(
        mode: HeadlessMode,
        instance_args: &[&str],
        launch_args: &[&str],
    ) -> Vec<String> {
        let owned = |arguments: &[&str]| arguments.iter().copied().map(str::to_owned).collect();
        let instance = Instance {
            max_memory_mib: Some(2048),
            jvm_args: owned(instance_args),
            ..steve()
        };
        let options = LaunchOptions {
            headless: Some(mode),
            jvm_args: owned(launch_args),
            ..LaunchOptions::default()
        };
        let arguments = launch_command_with_options(
            &fixture("1.20.1"),
            &asset_index(&json!({})),
            &instance,
            &steve_session(),
            &LINUX,
            &options,
        )
        .arguments;
        let own_arguments = arguments
            .iter()
            .position(|argument| argument.starts_with("-Djava.library.path"))
            .unwrap();
        arguments[..own_arguments].to_vec()
    }

    #[test]
    fn headless_puts_the_agent_and_light_jvm_options_before_all_others() {
        assert_eq!(
            headless_jvm_arguments(
                HeadlessMode::WithoutRendering,
                &["-javaagent:other.jar"],
                &["-XX:TieredStopAtLevel=4"]
            ),
            [
                "-javaagent:/data/kiri/headless.jar=without-rendering",
                "-XX:TieredStopAtLevel=1",
                "-XX:+UseCompactObjectHeaders",
                "-XX:+UseSerialGC",
                "-Xmx2048M",
                "-javaagent:other.jar",
                "-XX:TieredStopAtLevel=4"
            ]
        );
    }

    #[test]
    fn headless_keeps_the_garbage_collector_of_the_instance_or_the_launch() {
        let collector = "-XX:+UseShenandoahGC";
        let has_serial_collector = |instance_args: &[&str], launch_args: &[&str]| {
            headless_jvm_arguments(HeadlessMode::WithoutRendering, instance_args, launch_args)
                .contains(&"-XX:+UseSerialGC".to_owned())
        };

        assert!(!has_serial_collector(&[collector], &[]));
        assert!(!has_serial_collector(&[], &[collector]));
        assert!(has_serial_collector(&["-XX:+UseStringDeduplication"], &[]));
    }

    #[test]
    fn offscreen_leaves_the_jvm_tuned_for_rendering() {
        assert_eq!(
            headless_jvm_arguments(HeadlessMode::Offscreen, &[], &[]),
            ["-javaagent:/data/kiri/headless.jar=offscreen", "-Xmx2048M"]
        );
    }

    #[test]
    fn full_rate_uses_the_light_jvm_options_too() {
        assert_eq!(
            headless_jvm_arguments(HeadlessMode::FullRate, &[], &[])[..2],
            [
                "-javaagent:/data/kiri/headless.jar=full-rate",
                "-XX:TieredStopAtLevel=1"
            ]
        );
    }

    #[test]
    fn headless_environment_wins_over_the_instance_and_loses_to_the_launch() {
        let instance = Instance {
            env: BTreeMap::from([("SDL_VIDEO_DRIVER".to_owned(), "wayland".to_owned())]),
            ..steve()
        };
        let options = LaunchOptions {
            env: BTreeMap::from([("ALSOFT_DRIVERS".to_owned(), "pulse".to_owned())]),
            headless: Some(HeadlessMode::WithoutRendering),
            ..LaunchOptions::default()
        };

        let command = launch_command_with_options(
            &fixture("1.20.1"),
            &asset_index(&json!({})),
            &instance,
            &steve_session(),
            &LINUX,
            &options,
        );

        assert_eq!(
            command.env,
            BTreeMap::from([
                ("ALSOFT_DRIVERS".to_owned(), "pulse".to_owned()),
                ("SDL_VIDEO_DRIVER".to_owned(), "offscreen".to_owned()),
            ])
        );
    }

    #[test]
    fn wrapper_and_env_are_passed_through_without_placeholder_expansion() {
        let version = fixture("1.20.1");
        let env = std::collections::BTreeMap::from([
            ("DRI_PRIME".to_owned(), "1".to_owned()),
            ("RAW".to_owned(), "${auth_player_name}".to_owned()),
        ]);
        let instance = Instance {
            wrapper_command: vec!["env-wrapper".to_owned(), "${version_name}".to_owned()],
            env: env.clone(),
            ..steve()
        };

        let command = build(&version, &instance, &LINUX);

        assert_eq!(command.executable, std::path::Path::new("env-wrapper"));
        assert_eq!(command.arguments[0], "${version_name}");
        assert_eq!(command.env, env);
    }
}

mod common;

mod lifecycle {
    use std::{
        fs,
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    use sha1::{Digest, Sha1};

    use super::common::*;

    const CLIENT_JAR: &[u8] = b"fixture-client-jar";
    const HELPER_JAR: &[u8] = b"fixture-helper-jar";
    const MOD_A_JAR: &[u8] = b"fixture-mod-a-jar";
    const FABRIC_LOADER_JAR: &[u8] = b"fixture-fabric-loader-jar";
    const ASSET_INDEX: &str = r#"{"objects":{}}"#;

    fn sha1_hex(contents: impl AsRef<[u8]>) -> String {
        hex::encode(Sha1::digest(contents))
    }

    fn start_fixture_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let version = serde_json::json!({
            "id": "1.20.1",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assets": "5",
            "assetIndex": {
                "id": "5",
                "totalSize": 0,
                "sha1": sha1_hex(ASSET_INDEX),
                "size": ASSET_INDEX.len(),
                "url": format!("{url}/index.json")
            },
            "downloads": {
                "client": {
                    "sha1": sha1_hex(CLIENT_JAR),
                    "size": CLIENT_JAR.len(),
                    "url": format!("{url}/client.jar")
                }
            },
            "libraries": [{
                "name": "com.example:helper:1.0",
                "downloads": {
                    "artifact": {
                        "path": "com/example/helper/1.0/helper-1.0.jar",
                        "sha1": sha1_hex(HELPER_JAR),
                        "size": HELPER_JAR.len(),
                        "url": format!("{url}/helper.jar")
                    }
                }
            }],
            "arguments": {
                "jvm": ["-cp", "${classpath}"],
                "game": [
                    "--username", "${auth_player_name}",
                    "--gameDir", "${game_directory}",
                    "--assetsDir", "${game_assets}"
                ]
            }
        })
        .to_string();
        let server_url = url;
        let routes = [
            ("/1.20.1.json", version.into_bytes()),
            ("/index.json", ASSET_INDEX.as_bytes().to_vec()),
            ("/client.jar", CLIENT_JAR.to_vec()),
            ("/helper.jar", HELPER_JAR.to_vec()),
            ("/mod-a.jar", MOD_A_JAR.to_vec()),
        ];

        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    break;
                };
                let mut buffer = [0u8; 4096];
                let Ok(read) = stream.read(&mut buffer) else {
                    continue;
                };
                let request = String::from_utf8_lossy(&buffer[..read]);
                let path = request.split_whitespace().nth(1).unwrap_or_default();
                let (status, body) = routes
                    .iter()
                    .find(|(route, _)| *route == path)
                    .map_or((404, b"".as_slice()), |(_, body)| (200, body.as_slice()));
                let head = format!(
                    "HTTP/1.1 {status} Test\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            }
        });

        server_url
    }

    fn seed_manifest(data_home: &std::path::Path, base_url: &str) {
        let version_bytes = std::io::read_to_string(
            std::net::TcpStream::connect(base_url.strip_prefix("http://").unwrap())
                .and_then(|mut stream| {
                    stream.write_all(
                        b"GET /1.20.1.json HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n",
                    )?;
                    Ok(stream)
                })
                .unwrap(),
        )
        .unwrap();
        let (_, version_body) = version_bytes.split_once("\r\n\r\n").unwrap();
        let manifest = serde_json::json!({
            "latest": { "release": "1.20.1", "snapshot": "1.20.1" },
            "versions": [{
                "id": "1.20.1",
                "type": "release",
                "url": format!("{base_url}/1.20.1.json"),
                "sha1": sha1_hex(version_body),
                "releaseTime": "2023-06-12T00:00:00+00:00"
            }]
        })
        .to_string();
        let cache = data_home.join("kiri/cache");
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join("version_manifest_v2.json"), manifest).unwrap();
    }

    #[test]
    fn downloads_fixture_version_edits_and_launches_end_to_end() {
        let data_home =
            std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-integration-lifecycle");
        let _ = fs::remove_dir_all(&data_home);
        fs::create_dir_all(&data_home).unwrap();
        let base_url = start_fixture_server();
        seed_manifest(&data_home, &base_url);
        let java = write_echo_args_java(&data_home, "java");

        let added = kiri_in(&data_home, &["instance", "add", "play", "1.20.1"]);
        assert!(added.status.success(), "{}", stderr(&added));
        assert!(stdout(&added).contains("installed 1.20.1 in "));
        assert!(stdout(&added).contains("created instance play (1.20.1)"));
        assert!(data_home.join("kiri/versions/1.20.1/1.20.1.json").is_file());
        assert!(data_home.join("kiri/versions/1.20.1/1.20.1.jar").is_file());
        assert!(data_home.join("kiri/assets/indexes/5.json").is_file());
        assert!(
            data_home
                .join("kiri/libraries/com/example/helper/1.0/helper-1.0.jar")
                .is_file()
        );

        let listed = kiri_in(&data_home, &["instance", "list"]);
        assert!(listed.status.success(), "{}", stderr(&listed));
        assert_eq!(stdout(&listed), "play  1.20.1  vanilla\n");

        let memory = kiri_in(&data_home, &["instance", "edit", "play", "memory", "1024"]);
        assert!(memory.status.success(), "{}", stderr(&memory));

        let edit_java = kiri_in(
            &data_home,
            &["instance", "edit", "play", "java", java.to_str().unwrap()],
        );
        assert!(edit_java.status.success(), "{}", stderr(&edit_java));

        let launched = kiri_in(&data_home, &["launch", "play"]);
        assert!(launched.status.success(), "{}", stderr(&launched));
        let game_out = stdout(&launched);
        assert!(game_out.contains("-Xmx1024M"), "{game_out}");
        assert!(game_out.contains("helper-1.0.jar"), "{game_out}");
        assert!(game_out.contains("1.20.1.jar"), "{game_out}");
        assert!(
            game_out.contains("net.minecraft.client.main.Main --username Player"),
            "{game_out}"
        );
        let launcher_err = stderr(&launched);
        assert!(
            launcher_err.contains("playing offline as Player"),
            "{launcher_err}"
        );
        assert!(launcher_err.contains("launched play in "), "{launcher_err}");

        let wrapper = write_wrapper_script(&data_home, "fake-wrapper");

        let edit_wrapper = kiri_in(
            &data_home,
            &[
                "instance",
                "edit",
                "play",
                "wrapper",
                wrapper.to_str().unwrap(),
                "--",
            ],
        );
        assert!(edit_wrapper.status.success(), "{}", stderr(&edit_wrapper));

        let edit_env = kiri_in(
            &data_home,
            &[
                "instance",
                "edit",
                "play",
                "env",
                "DRI_PRIME=1",
                "GREETING=hello world",
            ],
        );
        assert!(edit_env.status.success(), "{}", stderr(&edit_env));

        let dry = kiri_in(&data_home, &["launch", "play", "--dry-run"]);
        assert!(dry.status.success(), "{}", stderr(&dry));
        let dry_out = stdout(&dry);
        let expected_prefix = format!(
            "DRI_PRIME=1 GREETING='hello world' {} -- {}",
            shell_quote(&wrapper.display().to_string()),
            shell_quote(&java.display().to_string()),
        );
        assert!(dry_out.starts_with(&expected_prefix), "{dry_out}");

        let wrapped = kiri_in(&data_home, &["launch", "play"]);
        assert!(wrapped.status.success(), "{}", stderr(&wrapped));
        let wrapped_out = stdout(&wrapped);
        assert!(
            wrapped_out.contains(&format!("wrapper:-- {} -Xmx1024M", java.display())),
            "{wrapped_out}"
        );
        assert!(wrapped_out.contains("dri:1\n"), "{wrapped_out}");
        assert!(
            wrapped_out.contains("greeting:hello world\n"),
            "{wrapped_out}"
        );

        let _ = fs::remove_dir_all(data_home.join("kiri/cache"));
        let offline = kiri_in(&data_home, &["launch", "play", "--offline"]);
        assert!(offline.status.success(), "{}", stderr(&offline));
        let offline_out = stdout(&offline);
        assert!(
            offline_out.contains(&format!("wrapper:-- {} -Xmx1024M", java.display())),
            "{offline_out}"
        );
    }

    #[test]
    fn instance_migrate_dry_run_and_to_with_backup() {
        let data_home =
            std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-integration-migrate");
        let _ = fs::remove_dir_all(&data_home);
        fs::create_dir_all(&data_home).unwrap();
        let url = start_fixture_server();
        let version_bytes = std::io::read_to_string(
            std::net::TcpStream::connect(url.strip_prefix("http://").unwrap())
                .and_then(|mut stream| {
                    stream.write_all(
                        b"GET /1.20.1.json HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n",
                    )?;
                    Ok(stream)
                })
                .unwrap(),
        )
        .unwrap();
        let (_, version_body) = version_bytes.split_once("\r\n\r\n").unwrap();
        let version_sha1 = sha1_hex(version_body);
        let manifest = serde_json::json!({
            "latest": { "release": "1.20.1", "snapshot": "1.20.1" },
            "versions": [
                {
                    "id": "1.20.1",
                    "type": "release",
                    "url": format!("{url}/1.20.1.json"),
                    "sha1": version_sha1,
                    "releaseTime": "2023-06-12T00:00:00+00:00"
                },
                {
                    "id": "1.21.1",
                    "type": "release",
                    "url": format!("{url}/1.20.1.json"),
                    "sha1": version_sha1,
                    "releaseTime": "2024-08-08T00:00:00+00:00"
                }
            ]
        });
        let kiri_dir = data_home.join("kiri");
        fs::create_dir_all(kiri_dir.join("cache")).unwrap();
        fs::write(
            kiri_dir.join("cache/version_manifest_v2.json"),
            manifest.to_string(),
        )
        .unwrap();

        let source_dir = kiri_dir.join("instances/source");
        let world_dir = source_dir.join(".minecraft/saves/myworld");
        fs::create_dir_all(&world_dir).unwrap();
        fs::write(world_dir.join("level.dat"), b"world-bytes").unwrap();
        fs::create_dir_all(world_dir.join("datapacks")).unwrap();
        fs::write(world_dir.join("datapacks/loot.zip"), b"loot").unwrap();
        fs::create_dir_all(source_dir.join(".minecraft/resourcepacks")).unwrap();
        fs::write(source_dir.join(".minecraft/resourcepacks/own.zip"), b"pack").unwrap();
        fs::write(
            source_dir.join(".minecraft/options.txt"),
            b"renderDistance:12\n",
        )
        .unwrap();
        fs::write(source_dir.join("instance.json"), r#"{"version":"1.20.1"}"#).unwrap();

        let dry = kiri_in(
            &data_home,
            &["instance", "migrate", "source", "1.21.1", "--dry-run"],
        );
        assert!(dry.status.success(), "{}", stderr(&dry));
        let dry_out = stdout(&dry);
        assert!(dry_out.contains("dry run: no changes made"), "{dry_out}");
        assert!(
            dry_out.contains("resource packs:\nunmanaged (left untouched):\n  own.zip\n"),
            "{dry_out}"
        );
        assert!(
            dry_out.contains("datapacks of myworld:\nunmanaged (left untouched):\n  loot.zip\n"),
            "{dry_out}"
        );
        assert!(
            fs::read_to_string(source_dir.join("instance.json"))
                .unwrap()
                .contains("1.20.1")
        );

        let migrated = kiri_in(
            &data_home,
            &[
                "instance", "migrate", "source", "1.21.1", "--to", "target", "--backup",
            ],
        );
        assert!(migrated.status.success(), "{}", stderr(&migrated));
        let migrated_out = stdout(&migrated);
        assert!(migrated_out.contains("backed up world"), "{migrated_out}");
        assert!(migrated_out.contains("backed up config"), "{migrated_out}");
        assert!(
            migrated_out.contains("migrated instance target"),
            "{migrated_out}"
        );

        assert!(
            fs::read_to_string(source_dir.join("instance.json"))
                .unwrap()
                .contains("1.20.1")
        );
        assert!(
            fs::read_to_string(instance_dir(&data_home, "target").join("instance.json"))
                .unwrap()
                .contains("1.21.1")
        );
        assert_eq!(
            fs::read(instance_dir(&data_home, "target").join(".minecraft/saves/myworld/level.dat"))
                .unwrap(),
            b"world-bytes"
        );
        assert!(
            fs::read_dir(kiri_dir.join("backups/worlds/source/myworld"))
                .unwrap()
                .next()
                .is_some()
        );
        assert!(
            fs::read_dir(kiri_dir.join("backups/configs"))
                .unwrap()
                .next()
                .is_some()
        );
    }

    fn fresh_data_home_with_server(test: &str) -> (std::path::PathBuf, String) {
        let data_home = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
        let _ = fs::remove_dir_all(&data_home);
        fs::create_dir_all(&data_home).unwrap();
        let base_url = start_fixture_server();
        seed_manifest(&data_home, &base_url);
        (data_home, base_url)
    }

    #[test]
    fn instance_duplicate_export_and_import_preserve_state() {
        let (data_home, _) = fresh_data_home_with_server("cli-integration-dup-archive");
        let added = kiri_in(&data_home, &["instance", "add", "origin", "1.20.1"]);
        assert!(added.status.success(), "{}", stderr(&added));

        let origin = instance_dir(&data_home, "origin");
        let world = origin.join(".minecraft/saves/world1");
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("level.dat"), b"original-world").unwrap();
        fs::write(origin.join(".minecraft/options.txt"), b"fov:0.5\n").unwrap();
        let mods_dir = origin.join(".minecraft/mods");
        fs::create_dir_all(&mods_dir).unwrap();
        fs::write(mods_dir.join("mod-a.jar"), MOD_A_JAR).unwrap();
        fs::write(origin.join("mods.json"), b"[]").unwrap();

        let dup = kiri_in(&data_home, &["instance", "duplicate", "origin", "copy"]);
        assert!(dup.status.success(), "{}", stderr(&dup));
        let copy = instance_dir(&data_home, "copy");
        assert_eq!(
            fs::read(copy.join(".minecraft/saves/world1/level.dat")).unwrap(),
            b"original-world"
        );
        fs::write(
            copy.join(".minecraft/saves/world1/level.dat"),
            b"copy-world",
        )
        .unwrap();
        assert_eq!(
            fs::read(origin.join(".minecraft/saves/world1/level.dat")).unwrap(),
            b"original-world"
        );

        let archive = data_home.join("copy.zip");
        let exported = kiri_in(
            &data_home,
            &["instance", "export", "copy", archive.to_str().unwrap()],
        );
        assert!(exported.status.success(), "{}", stderr(&exported));
        assert!(archive.is_file());

        let removed = kiri_in(&data_home, &["instance", "remove", "copy", "--yes"]);
        assert!(removed.status.success(), "{}", stderr(&removed));
        assert!(!copy.exists());

        let imported = kiri_in(
            &data_home,
            &["instance", "import", archive.to_str().unwrap(), "restored"],
        );
        assert!(imported.status.success(), "{}", stderr(&imported));
        let restored = instance_dir(&data_home, "restored");
        assert_eq!(
            fs::read(restored.join(".minecraft/saves/world1/level.dat")).unwrap(),
            b"copy-world"
        );
        assert_eq!(
            fs::read(restored.join(".minecraft/options.txt")).unwrap(),
            b"fov:0.5\n"
        );
        assert_eq!(
            fs::read(restored.join(".minecraft/mods/mod-a.jar")).unwrap(),
            MOD_A_JAR
        );
        assert!(restored.join("mods.json").is_file());

        let listed = kiri_in(&data_home, &["instance", "list"]);
        assert!(listed.status.success(), "{}", stderr(&listed));
        let listing = stdout(&listed);
        assert!(listing.contains("origin"), "{listing}");
        assert!(listing.contains("restored"), "{listing}");
        assert!(!listing.contains("copy"), "{listing}");
    }

    #[test]
    fn world_and_config_backups_round_trip_with_confirmation() {
        let (data_home, _) = fresh_data_home_with_server("cli-integration-backups");
        assert!(
            kiri_in(&data_home, &["instance", "add", "play", "1.20.1"])
                .status
                .success()
        );
        assert!(
            kiri_in(&data_home, &["instance", "add", "other", "1.20.1"])
                .status
                .success()
        );

        let play_mc = instance_dir(&data_home, "play").join(".minecraft");
        let world_file = play_mc.join("saves/survival/level.dat");
        fs::create_dir_all(world_file.parent().unwrap()).unwrap();
        fs::write(&world_file, b"initial-save").unwrap();
        let config_file = play_mc.join("config/mod.toml");
        fs::create_dir_all(config_file.parent().unwrap()).unwrap();
        fs::write(&config_file, b"enabled = true\n").unwrap();
        fs::write(play_mc.join("options.txt"), b"lang:en_us\n").unwrap();

        let created_world = kiri_in(
            &data_home,
            &["backup", "world", "create", "play", "survival", "snap1"],
        );
        assert!(created_world.status.success(), "{}", stderr(&created_world));
        let listed_world = kiri_in(&data_home, &["backup", "world", "list", "play"]);
        assert!(listed_world.status.success(), "{}", stderr(&listed_world));
        let world_listing = stdout(&listed_world);
        assert!(
            world_listing.contains("survival") && world_listing.contains("snap1"),
            "{world_listing}"
        );

        fs::write(&world_file, b"corrupted-save").unwrap();
        let restore_refused = kiri_in(
            &data_home,
            &["backup", "world", "restore", "play", "survival", "snap1"],
        );
        assert!(!restore_refused.status.success());
        assert!(stderr(&restore_refused).contains("Pass --yes"));
        assert_eq!(fs::read(&world_file).unwrap(), b"corrupted-save");

        let restored_world = kiri_in(
            &data_home,
            &[
                "backup", "world", "restore", "play", "survival", "snap1", "--yes",
            ],
        );
        assert!(
            restored_world.status.success(),
            "{}",
            stderr(&restored_world)
        );
        assert_eq!(fs::read(&world_file).unwrap(), b"initial-save");

        let remove_refused = kiri_in(
            &data_home,
            &["backup", "world", "remove", "play", "survival", "snap1"],
        );
        assert!(!remove_refused.status.success());
        let removed_world = kiri_in(
            &data_home,
            &[
                "backup", "world", "remove", "play", "survival", "snap1", "--yes",
            ],
        );
        assert!(removed_world.status.success(), "{}", stderr(&removed_world));
        assert!(
            stdout(&kiri_in(&data_home, &["backup", "world", "list", "play"]))
                .contains("no world backups found")
        );

        let created_config = kiri_in(&data_home, &["backup", "config", "create", "play", "cfg1"]);
        assert!(
            created_config.status.success(),
            "{}",
            stderr(&created_config)
        );
        let listed_config = kiri_in(&data_home, &["backup", "config", "list"]);
        assert!(stdout(&listed_config).contains("cfg1"));

        let clean_restore = kiri_in(
            &data_home,
            &["backup", "config", "restore", "cfg1", "other"],
        );
        assert!(clean_restore.status.success(), "{}", stderr(&clean_restore));
        let other_mc = instance_dir(&data_home, "other").join(".minecraft");
        assert_eq!(
            fs::read(other_mc.join("options.txt")).unwrap(),
            b"lang:en_us\n"
        );
        assert_eq!(
            fs::read(other_mc.join("config/mod.toml")).unwrap(),
            b"enabled = true\n"
        );

        fs::write(other_mc.join("options.txt"), b"lang:de_de\n").unwrap();
        let conflict_refused = kiri_in(
            &data_home,
            &["backup", "config", "restore", "cfg1", "other"],
        );
        assert!(!conflict_refused.status.success());
        assert!(stderr(&conflict_refused).contains("Pass --yes"));
        assert_eq!(
            fs::read(other_mc.join("options.txt")).unwrap(),
            b"lang:de_de\n"
        );

        let forced_restore = kiri_in(
            &data_home,
            &["backup", "config", "restore", "cfg1", "other", "--yes"],
        );
        assert!(
            forced_restore.status.success(),
            "{}",
            stderr(&forced_restore)
        );
        assert_eq!(
            fs::read(other_mc.join("options.txt")).unwrap(),
            b"lang:en_us\n"
        );

        let removed_config = kiri_in(&data_home, &["backup", "config", "remove", "cfg1", "--yes"]);
        assert!(
            removed_config.status.success(),
            "{}",
            stderr(&removed_config)
        );
        assert!(
            stdout(&kiri_in(&data_home, &["backup", "config", "list"]))
                .contains("no config backups found")
        );
    }

    #[test]
    fn modpack_export_and_import_downloads_remote_mods_and_overrides() {
        let (data_home, base_url) = fresh_data_home_with_server("cli-integration-modpack");
        assert!(
            kiri_in(&data_home, &["instance", "add", "packsrc", "1.20.1"])
                .status
                .success()
        );

        let packsrc = instance_dir(&data_home, "packsrc");
        let packsrc_mc = packsrc.join(".minecraft");
        fs::create_dir_all(packsrc_mc.join("mods")).unwrap();
        fs::create_dir_all(packsrc_mc.join("config")).unwrap();
        fs::write(packsrc_mc.join("mods/mod-a.jar"), MOD_A_JAR).unwrap();
        fs::write(packsrc_mc.join("options.txt"), b"gamma:1.0\n").unwrap();
        fs::write(packsrc_mc.join("config/tweaks.toml"), b"fast = true\n").unwrap();
        fs::write(
            packsrc.join("mods.json"),
            serde_json::json!([{
                "projectId": "proj-a",
                "slug": "mod-a",
                "title": "Mod A",
                "versionId": "ver-1",
                "versionNumber": "1.0.0",
                "filename": "mod-a.jar",
                "sha1": sha1_hex(MOD_A_JAR),
                "size": MOD_A_JAR.len(),
                "url": format!("{base_url}/mod-a.jar"),
                "dependency": false
            }])
            .to_string(),
        )
        .unwrap();

        let mrpack = data_home.join("pack.mrpack");
        let exported = kiri_in(
            &data_home,
            &["modpack", "export", "packsrc", mrpack.to_str().unwrap()],
        );
        assert!(exported.status.success(), "{}", stderr(&exported));
        assert!(
            stdout(&exported).contains("1 remote files"),
            "{}",
            stdout(&exported)
        );
        assert!(mrpack.is_file());

        let imported = kiri_in(
            &data_home,
            &["modpack", "import", mrpack.to_str().unwrap(), "packdst"],
        );
        assert!(imported.status.success(), "{}", stderr(&imported));
        assert!(
            stdout(&imported).contains("imported modpack packdst"),
            "{}",
            stdout(&imported)
        );

        let packdst_mc = instance_dir(&data_home, "packdst").join(".minecraft");
        assert_eq!(
            fs::read(packdst_mc.join("mods/mod-a.jar")).unwrap(),
            MOD_A_JAR
        );
        assert_eq!(
            fs::read(packdst_mc.join("options.txt")).unwrap(),
            b"gamma:1.0\n"
        );
        assert_eq!(
            fs::read(packdst_mc.join("config/tweaks.toml")).unwrap(),
            b"fast = true\n"
        );
    }

    #[test]
    fn offline_launch_merges_precached_fabric_loader_profile() {
        let (data_home, _) = fresh_data_home_with_server("cli-integration-fabric-offline");
        let java = write_echo_args_java(&data_home, "java");
        assert!(
            kiri_in(&data_home, &["instance", "add", "modded", "1.20.1"])
                .status
                .success()
        );
        assert!(
            kiri_in(
                &data_home,
                &["instance", "edit", "modded", "java", java.to_str().unwrap()]
            )
            .status
            .success()
        );

        let kiri_dir = data_home.join("kiri");
        let fabric_jar =
            kiri_dir.join("libraries/net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar");
        fs::create_dir_all(fabric_jar.parent().unwrap()).unwrap();
        fs::write(&fabric_jar, FABRIC_LOADER_JAR).unwrap();

        let profile_path = kiri_dir.join("loaders/fabric/1.20.1/0.16.9.json");
        fs::create_dir_all(profile_path.parent().unwrap()).unwrap();
        fs::write(
            &profile_path,
            serde_json::json!({
                "id": "fabric-loader-0.16.9-1.20.1",
                "inheritsFrom": "1.20.1",
                "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
                "libraries": [{
                    "name": "net.fabricmc:fabric-loader:0.16.9",
                    "url": "https://maven.fabricmc.net/"
                }]
            })
            .to_string(),
        )
        .unwrap();

        fs::write(
            instance_dir(&data_home, "modded").join("instance.json"),
            serde_json::json!({
                "name": "modded",
                "version": "1.20.1",
                "loader": { "kind": "fabric", "version": "0.16.9" },
                "javaPath": java
            })
            .to_string(),
        )
        .unwrap();

        let _ = fs::remove_dir_all(kiri_dir.join("cache"));
        let launched = kiri_in(&data_home, &["launch", "modded", "--offline"]);
        assert!(launched.status.success(), "{}", stderr(&launched));
        let game_out = stdout(&launched);
        let fabric_pos = game_out
            .find("fabric-loader-0.16.9.jar")
            .unwrap_or_else(|| panic!("missing fabric jar: {game_out}"));
        let helper_pos = game_out
            .find("helper-1.0.jar")
            .unwrap_or_else(|| panic!("missing helper jar: {game_out}"));
        assert!(fabric_pos < helper_pos, "{game_out}");
        assert!(
            game_out.contains("net.fabricmc.loader.impl.launch.knot.KnotClient --username Player"),
            "{game_out}"
        );
    }

    #[test]
    fn declarative_manifest_sync_from_cwd_export_and_offline_launch() {
        let (data_home, _) = fresh_data_home_with_server("cli-integration-declarative-sync");
        let java = write_echo_args_java(&data_home, "java");

        let project_dir = data_home.join("project");
        fs::create_dir_all(project_dir.join("overrides/config")).unwrap();
        fs::write(
            project_dir.join("overrides/config/pack.toml"),
            "difficulty = \"hard\"\n",
        )
        .unwrap();
        fs::write(
            project_dir.join("kiri.toml"),
            format!(
                r#"
name = "declared"
description = "Managed by kiri.toml"
version = "1.20.1"
memory = 2048
java = {:?}
jvm_args = ["-Dpack=declared"]
overrides = "overrides"

[env]
PACK_MODE = "sync"

[options]
fov = 0.75

[files]
"config/inline.toml" = {{ content = "ready = true\n" }}

[[servers]]
name = "Local"
address = "127.0.0.1:25565"
"#,
                java.display().to_string()
            ),
        )
        .unwrap();

        let run_in_project = |args: &[&str]| {
            std::process::Command::new(env!("CARGO_BIN_EXE_kiri"))
                .args(args)
                .current_dir(&project_dir)
                .env("KIRI_DATA_DIR", data_home.join("kiri"))
                .env("HTTPS_PROXY", "http://127.0.0.1:1")
                .output()
                .unwrap()
        };

        // Bare `kiri manifest check` and `kiri sync` pick up ./kiri.toml from cwd!
        let checked = run_in_project(&["manifest", "check"]);
        assert!(checked.status.success(), "{}", stderr(&checked));
        assert!(
            stdout(&checked).contains("valid manifest"),
            "{}",
            stdout(&checked)
        );

        let dry = run_in_project(&["sync", "--dry-run"]);
        assert!(dry.status.success(), "{}", stderr(&dry));
        assert!(
            stdout(&dry).contains("would create instance declared"),
            "{}",
            stdout(&dry)
        );
        assert!(!is_instance(&data_home, "declared"));

        let synced = run_in_project(&["sync"]);
        assert!(synced.status.success(), "{}", stderr(&synced));
        assert!(
            stdout(&synced).contains("created instance declared"),
            "{}",
            stdout(&synced)
        );
        assert!(is_instance(&data_home, "declared"));

        let game_dir = instance_dir(&data_home, "declared").join(".minecraft");
        assert_eq!(
            fs::read_to_string(game_dir.join("config/pack.toml")).unwrap(),
            "difficulty = \"hard\"\n"
        );
        assert_eq!(
            fs::read_to_string(game_dir.join("config/inline.toml")).unwrap(),
            "ready = true\n"
        );

        // Re-sync offline after clearing cache -> completely up to date!
        let _ = fs::remove_dir_all(data_home.join("kiri/cache"));
        let resync = run_in_project(&["sync", "--offline"]);
        assert!(resync.status.success(), "{}", stderr(&resync));
        assert!(
            stdout(&resync).contains("up to date declared"),
            "{}",
            stdout(&resync)
        );

        // Launch the synced instance offline and verify JVM args & memory applied!
        let launched = kiri_in(&data_home, &["launch", "declared", "--offline"]);
        assert!(launched.status.success(), "{}", stderr(&launched));
        let out = stdout(&launched);
        assert!(out.contains("-Xmx2048M"), "{out}");
        assert!(out.contains("-Dpack=declared"), "{out}");

        // Export back to a fresh manifest and verify `manifest check` passes on the exported file.
        let exported = data_home.join("exported.toml");
        let exp = kiri_in(
            &data_home,
            &[
                "manifest",
                "export",
                "declared",
                exported.to_str().unwrap(),
                "--include-options",
            ],
        );
        assert!(exp.status.success(), "{}", stderr(&exp));
        let check_exp = kiri_in(
            &data_home,
            &["manifest", "check", exported.to_str().unwrap()],
        );
        assert!(check_exp.status.success(), "{}", stderr(&check_exp));
    }
}

mod common;

#[cfg(target_os = "linux")]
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
        let java = write_script(&data_home, "java", "echo \"$@\"");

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

        let wrapper = data_home.join("fake-wrapper");
        fs::write(
            &wrapper,
            "#!/bin/sh\nprintf 'wrapper:%s\\n' \"$*\"\nprintf 'dri:%s\\n' \"$DRI_PRIME\"\nprintf 'greeting:%s\\n' \"$GREETING\"\n",
        )
        .unwrap();
        let mut permissions = fs::metadata(&wrapper).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o755);
        fs::set_permissions(&wrapper, permissions).unwrap();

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
            wrapper.display(),
            java.display()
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
            fs::read_to_string(kiri_dir.join("instances/target/instance.json"))
                .unwrap()
                .contains("1.21.1")
        );
        assert_eq!(
            fs::read(kiri_dir.join("instances/target/.minecraft/saves/myworld/level.dat")).unwrap(),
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
}

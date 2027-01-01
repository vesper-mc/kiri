mod common;

use std::{
    fs,
    io::{Cursor, Write},
    path::PathBuf,
};

use common::{Server, drain, fresh_dir};
use kiri_auth::account::Account;
use kiri_core::{
    Error,
    instance::Instance,
    launch::{LaunchOptions, headless::HeadlessMode},
    launcher::Launcher,
    paths::Paths,
};
use kiri_loader::forge::Endpoints;
use kiri_meta::{loader::Loader, side::Side};
use kiri_net::{event::Event, http};
use sha1::{Digest, Sha1};
use tokio::sync::mpsc::unbounded_channel;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const CLIENT: &str = "client-jar";
const SERVER: &str = "server-jar";
const INDEX: &str = r#"{"objects": {}}"#;
const ASSET: &str = "sound-data";

fn sha1_hex(contents: impl AsRef<[u8]>) -> String {
    hex::encode(Sha1::digest(contents))
}

fn zip_binary(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, contents) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(contents).unwrap();
    }

    writer.finish().unwrap().into_inner()
}

fn version_json(url: &str, id: &str, index_id: &str) -> String {
    serde_json::json!({
        "id": id,
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "assets": index_id,
        "assetIndex": {
            "id": index_id,
            "totalSize": 0,
            "sha1": sha1_hex(INDEX),
            "size": INDEX.len(),
            "url": format!("{url}/index.json")
        },
        "downloads": {
            "client": {
                "sha1": sha1_hex(CLIENT),
                "size": CLIENT.len(),
                "url": format!("{url}/client.jar")
            },
            "server": {
                "sha1": sha1_hex(SERVER),
                "size": SERVER.len(),
                "url": format!("{url}/server.jar")
            }
        },
        "libraries": [],
        "arguments": {
            "game": ["--username", "${auth_player_name}", "--gameDir", "${game_directory}", "--assetsDir", "${game_assets}"],
            "jvm": ["-cp", "${classpath}"]
        }
    })
    .to_string()
}

fn write_manifest(paths: &Paths, url: &str, id: &str, version_body: &str) {
    fs::create_dir_all(paths.cache()).unwrap();
    let manifest_body = serde_json::json!({
        "latest": { "release": id, "snapshot": id },
        "versions": [{
            "id": id,
            "type": "release",
            "url": format!("{url}/{id}.json"),
            "sha1": sha1_hex(version_body),
            "releaseTime": "2023-06-12T00:00:00+00:00"
        }]
    })
    .to_string();
    fs::write(
        paths.cache().join("version_manifest_v2.json"),
        manifest_body,
    )
    .unwrap();
}

async fn vanilla_server(id: &'static str, index_body: String) -> Server {
    Server::routes(move |url| {
        let version_body = serde_json::json!({
            "id": id,
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assets": "5",
            "assetIndex": {
                "id": "5",
                "totalSize": 0,
                "sha1": sha1_hex(&index_body),
                "size": index_body.len(),
                "url": format!("{url}/index.json")
            },
            "downloads": {
                "client": {
                    "sha1": sha1_hex(CLIENT),
                    "size": CLIENT.len(),
                    "url": format!("{url}/client.jar")
                }
            },
            "libraries": [],
            "arguments": {
                "game": ["--username", "${auth_player_name}", "--gameDir", "${game_directory}", "--assetsDir", "${game_assets}"],
                "jvm": ["-cp", "${classpath}"]
            }
        })
        .to_string();
        vec![
            (format!("/{id}.json"), version_body.into_bytes()),
            ("/index.json".to_owned(), index_body.into_bytes()),
            ("/client.jar".to_owned(), CLIENT.as_bytes().to_vec()),
        ]
    })
    .await
}

fn seed_manifest_for_index(paths: &Paths, url: &str, id: &str, index_body: &str) {
    let version_body = serde_json::json!({
        "id": id,
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "assets": "5",
        "assetIndex": {
            "id": "5",
            "totalSize": 0,
            "sha1": sha1_hex(index_body),
            "size": index_body.len(),
            "url": format!("{url}/index.json")
        },
        "downloads": {
            "client": {
                "sha1": sha1_hex(CLIENT),
                "size": CLIENT.len(),
                "url": format!("{url}/client.jar")
            }
        },
        "libraries": [],
        "arguments": {
            "game": ["--username", "${auth_player_name}", "--gameDir", "${game_directory}", "--assetsDir", "${game_assets}"],
            "jvm": ["-cp", "${classpath}"]
        }
    })
    .to_string();
    write_manifest(paths, url, id, &version_body);
}

#[tokio::test]
async fn an_unknown_version_is_not_found() {
    let dir = fresh_dir("launcher-unknown-version");
    let paths = Paths::new(dir.join("kiri"));
    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance {
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("main", "9.9")
    };
    let (events, _receiver) = unbounded_channel();

    let error = Launcher::new(&http::client().unwrap(), &paths, &events)
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap_err();

    assert!(matches!(
        error,
        Error::NotFound {
            what: "version",
            ..
        }
    ));
}

#[tokio::test]
async fn installs_the_version_and_builds_the_command_with_the_instances_java() {
    let dir = fresh_dir("launcher-vanilla");
    let paths = Paths::new(dir.join("kiri"));
    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance {
        java_path: Some("/opt/java/bin/java".into()),
        ..Instance::new("main", "1.20.1")
    };
    let (events, _receiver) = unbounded_channel();

    let command = Launcher::new(&http::client().unwrap(), &paths, &events)
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert_eq!(command.executable, PathBuf::from("/opt/java/bin/java"));
    assert!(
        command
            .arguments
            .contains(&"net.minecraft.client.main.Main".to_owned())
    );
    assert!(paths.version_jar("1.20.1").is_file());
}

#[tokio::test]
async fn refuses_to_run_a_version_without_sdl_headless() {
    let dir = fresh_dir("launcher-headless-unsupported");
    let paths = Paths::new(dir.join("kiri"));
    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance {
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("main", "1.20.1")
    };
    let options = LaunchOptions {
        headless: Some(HeadlessMode::WithoutRendering),
        ..LaunchOptions::default()
    };
    let (events, _receiver) = unbounded_channel();

    let error = Launcher::new(&http::client().unwrap(), &paths, &events)
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &options,
        )
        .await
        .unwrap_err();

    assert!(matches!(error, Error::HeadlessUnsupported { .. }));
    assert!(!paths.headless_agent().exists());
}

#[tokio::test]
async fn creates_the_natives_directory_even_when_the_version_has_no_native_jars() {
    let dir = fresh_dir("launcher-natives");
    let paths = Paths::new(dir.join("kiri"));
    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance {
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("main", "1.20.1")
    };
    let (events, _receiver) = unbounded_channel();

    Launcher::new(&http::client().unwrap(), &paths, &events)
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert!(paths.natives("1.20.1").is_dir());
}

#[tokio::test]
async fn preparing_twice_downloads_nothing_new() {
    let dir = fresh_dir("launcher-idempotent");
    let paths = Paths::new(dir.join("kiri"));
    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance {
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("main", "1.20.1")
    };
    let client = http::client().unwrap();
    let session = Account::offline("Steve").unwrap().session();
    let (events, mut receiver) = unbounded_channel();
    let launcher = Launcher::new(&client, &paths, &events);

    launcher
        .prepare(&instance, &session, &LaunchOptions::default())
        .await
        .unwrap();
    let _ = drain(&mut receiver);
    launcher
        .prepare(&instance, &session, &LaunchOptions::default())
        .await
        .unwrap();
    let second = drain(&mut receiver);

    assert!(
        !second
            .iter()
            .any(|event| matches!(event, Event::FileDownloaded))
    );
}

#[tokio::test]
async fn other_indexes_leave_the_instance_resources_alone() {
    let dir = fresh_dir("launcher-no-resources");
    let paths = Paths::new(dir.join("kiri"));
    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance {
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("main", "1.20.1")
    };
    let (events, _receiver) = unbounded_channel();

    Launcher::new(&http::client().unwrap(), &paths, &events)
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert!(
        !paths
            .instance_game_dir(&instance.id)
            .join("resources")
            .exists()
    );
}

#[tokio::test]
async fn map_to_resources_indexes_are_laid_out_in_the_instance_resources() {
    let asset_hash = sha1_hex(ASSET);
    let index_body = serde_json::json!({
        "map_to_resources": true,
        "objects": {
            "sound/click.ogg": { "hash": asset_hash, "size": ASSET.len() }
        }
    })
    .to_string();
    let dir = fresh_dir("launcher-map-to-resources");
    let paths = Paths::new(dir.join("kiri"));
    let server = vanilla_server("1.5.2", index_body.clone()).await;
    seed_manifest_for_index(&paths, &server.url, "1.5.2", &index_body);
    let object = paths.asset_object(&asset_hash[..2], &asset_hash);
    fs::create_dir_all(object.parent().unwrap()).unwrap();
    fs::write(&object, ASSET).unwrap();
    let instance = Instance {
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("main", "1.5.2")
    };
    let (events, _receiver) = unbounded_channel();

    let command = Launcher::new(&http::client().unwrap(), &paths, &events)
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert_eq!(
        fs::read_to_string(
            paths
                .instance_game_dir(&instance.id)
                .join("resources")
                .join("sound/click.ogg")
        )
        .unwrap(),
        ASSET
    );
    assert!(
        command.arguments.contains(
            &paths
                .instance_game_dir(&instance.id)
                .join("resources")
                .to_string_lossy()
                .into_owned()
        )
    );
}

#[tokio::test]
async fn reports_missing_java_when_neither_a_runtime_nor_a_system_java_exists() {
    let dir = fresh_dir("launcher-no-java");
    let paths = Paths::new(dir.join("kiri"));
    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    let runtime = Server::start(200, "{}").await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance::new("main", "1.20.1");
    let (events, _receiver) = unbounded_channel();

    let error = Launcher::new(&http::client().unwrap(), &paths, &events)
        .with_runtime_index_url(&runtime.url)
        .with_java_search(None, Some("".into()))
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap_err();

    assert!(matches!(error, Error::JavaNotFound));
}

#[cfg(unix)]
#[tokio::test]
async fn uses_the_system_java_where_mojang_has_no_runtime() {
    use std::os::unix::fs::PermissionsExt;

    let dir = fresh_dir("launcher-system-java");
    let paths = Paths::new(dir.join("kiri"));
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let java = bin.join("java");
    fs::write(&java, "#!/bin/sh\necho 'openjdk version \"17.0.10\"' >&2\n").unwrap();
    fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();
    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    let runtime = Server::start(200, "{}").await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance::new("main", "1.20.1");
    let (events, _receiver) = unbounded_channel();

    let command = Launcher::new(&http::client().unwrap(), &paths, &events)
        .with_runtime_index_url(&runtime.url)
        .with_java_search(None, Some(bin.into_os_string()))
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert_eq!(command.executable, java);
}

#[tokio::test]
async fn prepares_fabric_launch_command_with_merged_profile() {
    const LIB: &str = "fabric-loader-jar";
    let dir = fresh_dir("launcher-fabric");
    let paths = Paths::new(dir.join("kiri"));
    let server = Server::routes(|url| {
        let version_body = version_json(url, "1.20.1", "5");
        let profile = serde_json::json!({
            "id": "fabric-loader-0.16.9-1.20.1",
            "inheritsFrom": "1.20.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": [{
                "name": "net.fabricmc:fabric-loader:0.16.9",
                "url": format!("{url}/maven/"),
                "sha1": sha1_hex(LIB),
                "size": LIB.len()
            }]
        })
        .to_string();
        vec![
            ("/1.20.1.json".to_owned(), version_body.into_bytes()),
            ("/index.json".to_owned(), INDEX.as_bytes().to_vec()),
            ("/client.jar".to_owned(), CLIENT.as_bytes().to_vec()),
            (
                "/v2/versions/loader/1.20.1/0.16.9/profile/json".to_owned(),
                profile.into_bytes(),
            ),
            (
                "/maven/net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar".to_owned(),
                LIB.as_bytes().to_vec(),
            ),
        ]
    })
    .await;
    write_manifest(
        &paths,
        &server.url,
        "1.20.1",
        &version_json(&server.url, "1.20.1", "5"),
    );

    let instance = Instance {
        loader: Some(Loader::fabric("0.16.9")),
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("modded", "1.20.1")
    };
    let (events, _receiver) = unbounded_channel();

    let command = Launcher::new(&http::client().unwrap(), &paths, &events)
        .with_fabric_meta_url(&server.url)
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert!(
        command
            .arguments
            .contains(&"net.fabricmc.loader.impl.launch.knot.KnotClient".to_owned())
    );
    let cp_index = command
        .arguments
        .iter()
        .position(|arg| arg == "-cp")
        .unwrap();
    let classpath = &command.arguments[cp_index + 1];
    assert!(classpath.contains("fabric-loader-0.16.9.jar"));
    assert!(classpath.contains(&paths.version_jar("1.20.1").display().to_string()));
}

#[tokio::test]
async fn prepares_forge_launch_command_with_merged_profile() {
    let dir = fresh_dir("launcher-forge");
    let paths = Paths::new(dir.join("kiri"));
    let server = Server::routes(|url| {
        let version_body = version_json(url, "1.12.2", "5");
        let metadata = "<metadata><versioning><versions><version>1.12.2-14.23.5.2847</version></versions></versioning></metadata>";
        let promos = r#"{"promos":{"1.12.2-recommended":"14.23.5.2847"}}"#;
        let install_profile = serde_json::json!({
            "install": {
                "path": "net.minecraftforge:forge:1.12.2-14.23.5.2847",
                "filePath": "forge-1.12.2-14.23.5.2847-universal.jar",
                "minecraft": "1.12.2"
            },
            "versionInfo": {
                "id": "1.12.2-forge1.12.2-14.23.5.2847",
                "inheritsFrom": "1.12.2",
                "mainClass": "net.minecraft.launchwrapper.Launch",
                "arguments": {
                    "game": ["--tweakClass", "net.minecraftforge.fml.common.launcher.FMLTweaker"],
                    "jvm": []
                },
                "libraries": [
                    { "name": "net.minecraftforge:forge:1.12.2-14.23.5.2847", "url": format!("{url}/") }
                ]
            }
        })
        .to_string();
        let installer_jar = zip_binary(&[
            ("install_profile.json", install_profile.as_bytes()),
            ("forge-1.12.2-14.23.5.2847-universal.jar", b"forge-universal"),
        ]);
        vec![
            ("/1.12.2.json".to_owned(), version_body.into_bytes()),
            ("/index.json".to_owned(), INDEX.as_bytes().to_vec()),
            ("/client.jar".to_owned(), CLIENT.as_bytes().to_vec()),
            ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
            ("/promotions_slim.json".to_owned(), promos.as_bytes().to_vec()),
            (
                "/net/minecraftforge/forge/1.12.2-14.23.5.2847/forge-1.12.2-14.23.5.2847-installer.jar".to_owned(),
                installer_jar,
            ),
        ]
    })
    .await;
    write_manifest(
        &paths,
        &server.url,
        "1.12.2",
        &version_json(&server.url, "1.12.2", "5"),
    );

    let instance = Instance {
        loader: Some(Loader::forge("14.23.5.2847")),
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("forge-modded", "1.12.2")
    };
    let (events, _receiver) = unbounded_channel();

    let command = Launcher::new(&http::client().unwrap(), &paths, &events)
        .with_forge_endpoints(Endpoints::under(&server.url))
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert!(
        command
            .arguments
            .contains(&"net.minecraft.launchwrapper.Launch".to_owned())
    );
    assert!(
        command
            .arguments
            .contains(&"net.minecraftforge.fml.common.launcher.FMLTweaker".to_owned())
    );
    let cp_index = command
        .arguments
        .iter()
        .position(|arg| arg == "-cp")
        .unwrap();
    let classpath = &command.arguments[cp_index + 1];
    assert!(classpath.contains("forge-1.12.2-14.23.5.2847.jar"));
    assert!(classpath.contains(&paths.version_jar("1.12.2").display().to_string()));
}

#[tokio::test]
async fn prepares_quilt_instance_with_merged_profile_and_classpath() {
    let paths = Paths::new(fresh_dir("launcher-quilt"));
    let lib_body = "quilt-loader-jar";
    let vanilla_lib_body = "vanilla-lib-jar";
    let build_version_body = |url: &str| {
        serde_json::json!({
            "id": "1.21.1",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assets": "5",
            "assetIndex": {
                "id": "5",
                "totalSize": 0,
                "sha1": sha1_hex(INDEX),
                "size": INDEX.len(),
                "url": format!("{url}/index.json")
            },
            "downloads": {
                "client": {
                    "sha1": sha1_hex(CLIENT),
                    "size": CLIENT.len(),
                    "url": format!("{url}/client.jar")
                }
            },
            "libraries": [{
                "name": "com.mojang:vanilla-lib:1.0",
                "downloads": {
                    "artifact": {
                        "path": "com/mojang/vanilla-lib/1.0/vanilla-lib-1.0.jar",
                        "sha1": sha1_hex(vanilla_lib_body),
                        "size": vanilla_lib_body.len(),
                        "url": format!("{url}/vanilla-lib.jar")
                    }
                }
            }],
            "arguments": {
                "game": ["--username", "${auth_player_name}", "--gameDir", "${game_directory}", "--assetsDir", "${game_assets}"],
                "jvm": ["-cp", "${classpath}"]
            }
        })
        .to_string()
    };
    let server = Server::routes(move |url| {
        let version_body = build_version_body(url);
        let profile = serde_json::json!({
            "id": "quilt-loader-0.27.1-1.21.1",
            "inheritsFrom": "1.21.1",
            "mainClass": "org.quiltmc.loader.impl.launch.knot.KnotClient",
            "libraries": [{
                "name": "org.quiltmc:quilt-loader:0.27.1",
                "url": format!("{url}/maven/"),
                "sha1": sha1_hex(lib_body),
                "size": lib_body.len()
            }]
        })
        .to_string();
        vec![
            ("/1.21.1.json".to_owned(), version_body.into_bytes()),
            ("/index.json".to_owned(), INDEX.as_bytes().to_vec()),
            ("/client.jar".to_owned(), CLIENT.as_bytes().to_vec()),
            (
                "/vanilla-lib.jar".to_owned(),
                vanilla_lib_body.as_bytes().to_vec(),
            ),
            (
                "/v3/versions/loader/1.21.1/0.27.1/profile/json".to_owned(),
                profile.into_bytes(),
            ),
            (
                "/maven/org/quiltmc/quilt-loader/0.27.1/quilt-loader-0.27.1.jar".to_owned(),
                lib_body.as_bytes().to_vec(),
            ),
        ]
    })
    .await;
    let version_body = build_version_body(&server.url);
    write_manifest(&paths, &server.url, "1.21.1", &version_body);

    let instance = Instance {
        loader: Some(Loader::quilt("0.27.1")),
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("quilt-modded", "1.21.1")
    };
    let (events, _receiver) = unbounded_channel();

    let command = Launcher::new(&http::client().unwrap(), &paths, &events)
        .with_quilt_meta_url(&server.url)
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert!(
        command
            .arguments
            .contains(&"org.quiltmc.loader.impl.launch.knot.KnotClient".to_owned())
    );
    let cp_index = command
        .arguments
        .iter()
        .position(|arg| arg == "-cp")
        .unwrap();
    let classpath = &command.arguments[cp_index + 1];
    let quilt_pos = classpath.find("quilt-loader-0.27.1.jar").unwrap();
    let vanilla_pos = classpath.find("vanilla-lib-1.0.jar").unwrap();
    assert!(quilt_pos < vanilla_pos);
    assert!(classpath.contains(&paths.version_jar("1.21.1").display().to_string()));
}

#[cfg(unix)]
#[tokio::test]
async fn prepares_neoforge_instance_with_merged_profile_and_processor() {
    use std::os::unix::fs::PermissionsExt;

    let dir = fresh_dir("launcher-neoforge");
    let paths = Paths::new(dir.join("kiri"));
    let fake_java = dir.join("fake-java.sh");
    fs::write(
        &fake_java,
        "#!/bin/sh\nout=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--out\" ]; then out=\"$2\"; shift 2; else shift; fi\ndone\nmkdir -p \"$(dirname \"$out\")\"\nprintf 'patched-client' > \"$out\"\n",
    )
    .unwrap();
    let mut perms = fs::metadata(&fake_java).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&fake_java, perms).unwrap();

    let tool_jar = zip_binary(&[(
        "META-INF/MANIFEST.MF",
        b"Manifest-Version: 1.0\r\nMain-Class: net.neoforged.tool.Main\r\n",
    )]);
    let server = Server::routes(move |url| {
        let version_body = version_json(url, "1.21.1", "5");
        let metadata = "<metadata><versioning><versions><version>21.1.72</version></versions></versioning></metadata>";
        let install_profile = serde_json::json!({
            "spec": 1,
            "version": "neoforge-21.1.72",
            "minecraft": "1.21.1",
            "json": "/version.json",
            "data": {
                "PATCHED": {
                    "client": "[net.neoforged:neoforge:21.1.72:client]",
                    "server": "[net.neoforged:neoforge:21.1.72:server]"
                }
            },
            "processors": [{
                "sides": ["client"],
                "jar": "net.neoforged:tool:1.0",
                "classpath": [],
                "args": ["--out", "{PATCHED}"],
                "outputs": {
                    "{PATCHED}": sha1_hex(b"patched-client")
                }
            }],
            "libraries": []
        })
        .to_string();
        let loader_version = serde_json::json!({
            "id": "neoforge-21.1.72",
            "inheritsFrom": "1.21.1",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "arguments": {
                "game": ["--fml.neoForgeVersion", "21.1.72"],
                "jvm": []
            },
            "libraries": []
        })
        .to_string();
        let installer_jar = zip_binary(&[
            ("install_profile.json", install_profile.as_bytes()),
            ("version.json", loader_version.as_bytes()),
            (
                "maven/net/neoforged/tool/1.0/tool-1.0.jar",
                tool_jar.as_slice(),
            ),
        ]);
        vec![
            ("/1.21.1.json".to_owned(), version_body.into_bytes()),
            ("/index.json".to_owned(), INDEX.as_bytes().to_vec()),
            ("/client.jar".to_owned(), CLIENT.as_bytes().to_vec()),
            ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
            (
                "/net/neoforged/neoforge/21.1.72/neoforge-21.1.72-installer.jar".to_owned(),
                installer_jar,
            ),
        ]
    })
    .await;
    write_manifest(
        &paths,
        &server.url,
        "1.21.1",
        &version_json(&server.url, "1.21.1", "5"),
    );

    let instance = Instance {
        loader: Some(Loader::neoforge("21.1.72")),
        java_path: Some(fake_java),
        ..Instance::new("neoforge-modded", "1.21.1")
    };
    let (events, _receiver) = unbounded_channel();

    let command = Launcher::new(&http::client().unwrap(), &paths, &events)
        .with_neoforge_endpoints(kiri_loader::neoforge::Endpoints::under(&server.url))
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert!(
        command
            .arguments
            .contains(&"cpw.mods.bootstraplauncher.BootstrapLauncher".to_owned())
    );
    assert!(
        command
            .arguments
            .contains(&"--fml.neoForgeVersion".to_owned())
    );
    assert!(command.arguments.contains(&"21.1.72".to_owned()));
    assert!(
        paths
            .loader_profile(kiri_meta::loader::LoaderKind::NeoForge, "1.21.1", "21.1.72")
            .unwrap()
            .is_file()
    );
}

#[tokio::test]
async fn offline_launch_uses_local_files_without_manifest_cache_or_server() {
    let dir = fresh_dir("launcher-offline-vanilla");
    let paths = Paths::new(dir.join("kiri"));
    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance {
        java_path: Some("/opt/java/bin/java".into()),
        ..Instance::new("main", "1.20.1")
    };
    let client = http::client().unwrap();
    let session = Account::offline("Steve").unwrap().session();
    let (events, _receiver) = unbounded_channel();

    Launcher::new(&client, &paths, &events)
        .prepare(&instance, &session, &LaunchOptions::default())
        .await
        .unwrap();
    drop(server);
    fs::remove_file(paths.cache().join("version_manifest_v2.json")).unwrap();

    let command = Launcher::new(&client, &paths, &events)
        .with_offline(true)
        .prepare(&instance, &session, &LaunchOptions::default())
        .await
        .unwrap();

    assert_eq!(command.executable, PathBuf::from("/opt/java/bin/java"));
    assert!(
        command
            .arguments
            .contains(&"net.minecraft.client.main.Main".to_owned())
    );
}

#[cfg(unix)]
#[tokio::test]
async fn automatic_offline_fallback_launches_when_manifest_and_runtime_are_unreachable() {
    use std::os::unix::fs::PermissionsExt;

    let dir = fresh_dir("launcher-auto-offline");
    let paths = Paths::new(dir.join("kiri"));
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let java = bin.join("java");
    fs::write(&java, "#!/bin/sh\necho 'openjdk version \"17.0.10\"' >&2\n").unwrap();
    fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();

    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance::new("main", "1.20.1");
    let client = http::client().unwrap();
    let session = Account::offline("Steve").unwrap().session();
    let (events, _receiver) = unbounded_channel();
    let runtime = Server::start(200, "{}").await;

    Launcher::new(&client, &paths, &events)
        .with_runtime_index_url(&runtime.url)
        .with_java_search(None, Some(bin.clone().into_os_string()))
        .prepare(&instance, &session, &LaunchOptions::default())
        .await
        .unwrap();
    let dead_url = format!("{}/unreachable", server.url);
    drop(server);
    drop(runtime);
    fs::remove_file(paths.cache().join("version_manifest_v2.json")).unwrap();
    let _ = fs::remove_file(paths.cache().join("java_runtime_index.json"));

    let command = Launcher::new(&client, &paths, &events)
        .with_manifest_url(&dead_url)
        .with_runtime_index_url(&dead_url)
        .with_java_search(None, Some(bin.into_os_string()))
        .prepare(&instance, &session, &LaunchOptions::default())
        .await
        .unwrap();

    assert_eq!(command.executable, java);
    assert!(
        command
            .arguments
            .contains(&"net.minecraft.client.main.Main".to_owned())
    );
}

#[tokio::test]
async fn offline_launch_loads_installed_fabric_instance_without_network() {
    const LIB: &str = "fabric-loader-jar";
    let dir = fresh_dir("launcher-offline-fabric");
    let paths = Paths::new(dir.join("kiri"));
    let server = Server::routes(|url| {
        let version_body = version_json(url, "1.20.1", "5");
        let profile = serde_json::json!({
            "id": "fabric-loader-0.16.9-1.20.1",
            "inheritsFrom": "1.20.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": [{
                "name": "net.fabricmc:fabric-loader:0.16.9",
                "url": format!("{url}/maven/"),
                "sha1": sha1_hex(LIB),
                "size": LIB.len()
            }]
        })
        .to_string();
        vec![
            ("/1.20.1.json".to_owned(), version_body.into_bytes()),
            ("/index.json".to_owned(), INDEX.as_bytes().to_vec()),
            ("/client.jar".to_owned(), CLIENT.as_bytes().to_vec()),
            (
                "/v2/versions/loader/1.20.1/0.16.9/profile/json".to_owned(),
                profile.into_bytes(),
            ),
            (
                "/maven/net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar".to_owned(),
                LIB.as_bytes().to_vec(),
            ),
        ]
    })
    .await;
    write_manifest(
        &paths,
        &server.url,
        "1.20.1",
        &version_json(&server.url, "1.20.1", "5"),
    );

    let instance = Instance {
        loader: Some(Loader::fabric("0.16.9")),
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("modded", "1.20.1")
    };
    let client = http::client().unwrap();
    let session = Account::offline("Steve").unwrap().session();
    let (events, _receiver) = unbounded_channel();

    Launcher::new(&client, &paths, &events)
        .with_fabric_meta_url(&server.url)
        .prepare(&instance, &session, &LaunchOptions::default())
        .await
        .unwrap();
    drop(server);
    fs::remove_file(paths.cache().join("version_manifest_v2.json")).unwrap();

    let command = Launcher::new(&client, &paths, &events)
        .with_offline(true)
        .prepare(&instance, &session, &LaunchOptions::default())
        .await
        .unwrap();

    assert!(
        command
            .arguments
            .contains(&"net.fabricmc.loader.impl.launch.knot.KnotClient".to_owned())
    );
}

#[tokio::test]
async fn offline_launch_reports_not_installed_when_version_is_missing() {
    let dir = fresh_dir("launcher-offline-missing");
    let paths = Paths::new(dir.join("kiri"));
    let instance = Instance {
        java_path: Some("/usr/bin/java".into()),
        ..Instance::new("main", "1.20.1")
    };
    let (events, _receiver) = unbounded_channel();

    let error = Launcher::new(&http::client().unwrap(), &paths, &events)
        .with_offline(true)
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap_err();

    assert!(matches!(
        error,
        Error::NotInstalled {
            what: "version",
            name,
        } if name == "1.20.1"
    ));
}

async fn server_launcher_fixture(test: &str, routes: Vec<(String, Vec<u8>)>) -> (Paths, Server) {
    let paths = Paths::new(fresh_dir(test).join("kiri"));
    let server = Server::routes(|url| {
        let mut all = routes;
        all.push((
            "/1.20.1.json".to_owned(),
            version_json(url, "1.20.1", "5").into_bytes(),
        ));
        all.push(("/server.jar".to_owned(), SERVER.as_bytes().to_vec()));
        all
    })
    .await;
    write_manifest(
        &paths,
        &server.url,
        "1.20.1",
        &version_json(&server.url, "1.20.1", "5"),
    );
    (paths, server)
}

fn local_server(loader: Option<Loader>) -> Instance {
    Instance {
        java_path: Some("/opt/java/bin/java".into()),
        side: Side::Server,
        loader,
        ..Instance::new("server", "1.20.1")
    }
}

#[tokio::test]
async fn a_server_needs_only_its_own_jar_and_starts_offline_afterwards() {
    let (paths, server) = server_launcher_fixture("launcher-server", Vec::new()).await;
    let instance = local_server(None);
    let client = http::client().unwrap();
    let options = LaunchOptions::default();
    let (events, _receiver) = unbounded_channel();

    let command = Launcher::new(&client, &paths, &events)
        .prepare_server(&instance, &options)
        .await
        .unwrap();
    let offline = Launcher::new(&client, &paths, &events)
        .with_offline(true)
        .prepare_server(&instance, &options)
        .await
        .unwrap();

    assert_eq!(server.requested_paths(), ["/1.20.1.json", "/server.jar"]);
    assert_eq!(
        fs::read_to_string(paths.server_jar("1.20.1")).unwrap(),
        SERVER
    );
    assert_eq!(command, offline);
    assert_eq!(command.arguments.last().unwrap(), "nogui");
}

#[tokio::test]
async fn a_fabric_server_starts_through_the_server_profile() {
    let profile = serde_json::json!({
        "id": "fabric-loader-0.16.9-1.20.1",
        "mainClass": "KnotServer",
        "libraries": []
    });
    let (paths, server) = server_launcher_fixture(
        "launcher-fabric-server",
        vec![(
            "/v2/versions/loader/1.20.1/0.16.9/server/json".to_owned(),
            profile.to_string().into_bytes(),
        )],
    )
    .await;
    let (events, _receiver) = unbounded_channel();

    let command = Launcher::new(&http::client().unwrap(), &paths, &events)
        .with_fabric_meta_url(&server.url)
        .prepare_server(
            &local_server(Some(Loader::fabric("0.16.9"))),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert!(
        command
            .arguments
            .ends_with(&["KnotServer".to_owned(), "nogui".to_owned()])
    );
}

#[tokio::test]
async fn a_paper_client_is_refused_before_anything_is_downloaded() {
    let (paths, server) = server_launcher_fixture("launcher-paper-client", Vec::new()).await;
    let (events, _receiver) = unbounded_channel();
    let instance = Instance {
        loader: Some(Loader::paper("123")),
        java_path: Some("/opt/java/bin/java".into()),
        ..Instance::new("client", "1.20.1")
    };

    let error = Launcher::new(&http::client().unwrap(), &paths, &events)
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap_err();

    assert!(matches!(
        error,
        Error::ServerOnlyLoader {
            loader: kiri_meta::loader::LoaderKind::Paper
        }
    ));
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn a_paper_server_prepares_online_and_offline() {
    use ring::digest::{SHA256, digest};

    let vanilla_sha256 = hex::encode(digest(&SHA256, SERVER.as_bytes()).as_ref());
    let context =
        format!("{vanilla_sha256}\thttps://unused.invalid/server.jar\tmojang_1.20.1.jar\n");
    let paper_jar = zip_binary(&[("META-INF/download-context", context.as_bytes())]);
    let paper_sha256 = hex::encode(digest(&SHA256, &paper_jar).as_ref());
    let paper_len = paper_jar.len() as u64;
    let (paths, server) = server_launcher_fixture("launcher-paper-server", Vec::new()).await;
    let paper_server = Server::routes(move |url| {
        let builds = serde_json::json!([{
            "id": 123,
            "channel": "STABLE",
            "downloads": {
                "server:default": {
                    "name": "paper-1.20.1-123.jar",
                    "size": paper_len,
                    "url": format!("{url}/paper-1.20.1-123.jar"),
                    "checksums": { "sha256": paper_sha256 }
                }
            }
        }])
        .to_string();
        vec![
            (
                "/v3/projects/paper/versions/1.20.1/builds".to_owned(),
                builds.into_bytes(),
            ),
            ("/paper-1.20.1-123.jar".to_owned(), paper_jar),
        ]
    })
    .await;
    let instance = local_server(Some(Loader::paper("123")));
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();

    let online = Launcher::new(&client, &paths, &events)
        .with_paper_api_url(&paper_server.url)
        .prepare_server(&instance, &LaunchOptions::default())
        .await
        .unwrap();
    let offline = Launcher::new(&client, &paths, &events)
        .with_offline(true)
        .prepare_server(&instance, &LaunchOptions::default())
        .await
        .unwrap();

    assert_eq!(online, offline);
    assert_eq!(
        online.arguments,
        [
            format!(
                "-DbundlerRepoDir={}",
                paths
                    .loader()
                    .paper_bundle("1.20.1", "123")
                    .unwrap()
                    .display()
            ),
            "-jar".to_owned(),
            paths
                .loader()
                .paper_jar("1.20.1", "123")
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            "nogui".to_owned(),
        ]
    );
    assert_eq!(server.requested_paths(), ["/1.20.1.json", "/server.jar"]);
}

#[cfg(unix)]
#[tokio::test]
async fn forge_and_neoforge_servers_prepare_online_and_offline() {
    let forge_server = Server::routes(|_| {
        let metadata = "<metadata><versioning><versions><version>1.20.1-47.3.0</version></versions></versioning></metadata>";
        let promos = r#"{"promos":{"1.20.1-recommended":"47.3.0"}}"#;
        let version_json = serde_json::json!({
            "id": "1.20.1-forge-47.3.0",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "libraries": []
        })
        .to_string();
        let install_profile = serde_json::json!({
            "spec": 1,
            "version": "1.20.1-forge-47.3.0",
            "minecraft": "1.20.1",
            "path": "net.minecraftforge:forge:1.20.1-47.3.0:shim",
            "json": "/version.json",
            "data": {},
            "processors": [],
            "libraries": []
        })
        .to_string();
        let installer_jar = zip_binary(&[
            ("install_profile.json", install_profile.as_bytes()),
            ("version.json", version_json.as_bytes()),
            (
                "maven/net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-shim.jar",
                b"forge-shim",
            ),
        ]);
        vec![
            ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
            ("/promotions_slim.json".to_owned(), promos.as_bytes().to_vec()),
            (
                "/net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-installer.jar".to_owned(),
                installer_jar,
            ),
        ]
    })
    .await;
    let neo_server = Server::routes(|_| {
        let metadata = "<metadata><versioning><versions><version>20.1.72</version></versions></versioning></metadata>";
        let version_json = serde_json::json!({
            "id": "neoforge-20.1.72",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "libraries": []
        })
        .to_string();
        let install_profile = serde_json::json!({
            "spec": 1,
            "version": "neoforge-20.1.72",
            "minecraft": "1.20.1",
            "json": "/version.json",
            "data": {},
            "processors": [],
            "libraries": []
        })
        .to_string();
        let installer_jar = zip_binary(&[
            ("install_profile.json", install_profile.as_bytes()),
            ("version.json", version_json.as_bytes()),
            (
                "maven/net/neoforged/neoforge/20.1.72/unix_args.txt",
                b"-DlibraryDirectory=libraries\n--launchTarget forgeserver\n",
            ),
        ]);
        vec![
            ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
            (
                "/net/neoforged/neoforge/20.1.72/neoforge-20.1.72-installer.jar".to_owned(),
                installer_jar,
            ),
        ]
    })
    .await;

    let (paths, _) = server_launcher_fixture("launcher-forge-neo-servers", Vec::new()).await;
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();

    let forge_instance = local_server(Some(Loader::forge("47.3.0")));
    let forge_online = Launcher::new(&client, &paths, &events)
        .with_forge_endpoints(Endpoints::under(&forge_server.url))
        .prepare_server(&forge_instance, &LaunchOptions::default())
        .await
        .unwrap();
    let forge_offline = Launcher::new(&client, &paths, &events)
        .with_offline(true)
        .prepare_server(&forge_instance, &LaunchOptions::default())
        .await
        .unwrap();
    assert_eq!(forge_online, forge_offline);
    assert!(
        forge_online
            .arguments
            .iter()
            .any(|arg| arg.ends_with("-shim.jar"))
    );

    let neo_instance = local_server(Some(Loader::neoforge("20.1.72")));
    let neo_online = Launcher::new(&client, &paths, &events)
        .with_neoforge_endpoints(kiri_loader::neoforge::Endpoints::under(&neo_server.url))
        .prepare_server(&neo_instance, &LaunchOptions::default())
        .await
        .unwrap();
    let neo_offline = Launcher::new(&client, &paths, &events)
        .with_offline(true)
        .prepare_server(&neo_instance, &LaunchOptions::default())
        .await
        .unwrap();
    assert_eq!(neo_online, neo_offline);
    assert_eq!(
        neo_online.arguments,
        [
            format!("-DlibraryDirectory={}", paths.libraries().display()),
            "--launchTarget".to_owned(),
            "forgeserver".to_owned(),
            "nogui".to_owned(),
        ]
    );
}

#[cfg(unix)]
#[tokio::test]
async fn falls_back_to_system_jvm_roots_when_mojang_has_no_runtime_and_path_is_empty() {
    use std::os::unix::fs::PermissionsExt;

    let dir = fresh_dir("launcher-system-jvm-roots");
    let paths = Paths::new(dir.join("kiri"));
    let jvm_root = dir.join("jvm");
    let jdk_bin = jvm_root.join("jdk-17/bin");
    fs::create_dir_all(&jdk_bin).unwrap();
    let java = jdk_bin.join("java");
    fs::write(&java, "#!/bin/sh\necho 'openjdk version \"17.0.10\"' >&2\n").unwrap();
    fs::set_permissions(&java, fs::Permissions::from_mode(0o755)).unwrap();
    let server = vanilla_server("1.20.1", INDEX.to_owned()).await;
    let runtime = Server::start(200, "{}").await;
    seed_manifest_for_index(&paths, &server.url, "1.20.1", INDEX);
    let instance = Instance::new("main", "1.20.1");
    let (events, _receiver) = unbounded_channel();

    let command = Launcher::new(&http::client().unwrap(), &paths, &events)
        .with_runtime_index_url(&runtime.url)
        .with_java_search(None, Some("".into()))
        .with_java_search_roots(vec![jvm_root])
        .prepare(
            &instance,
            &Account::offline("Steve").unwrap().session(),
            &LaunchOptions::default(),
        )
        .await
        .unwrap();

    assert_eq!(command.executable, java);
    assert_eq!(
        kiri_core::launcher::java_executable_of(&instance, &command),
        java
    );
}

mod common;

use std::{
    fs,
    io::{Cursor, Write},
};

use common::{Server, fresh_dir};
use kiri_loader::{
    Error, LoaderPaths,
    forge::{self, Endpoints, ForgeInstaller, ForgeVersion},
};
use kiri_meta::loader::LoaderKind;
use kiri_net::http;
use tokio::sync::mpsc::unbounded_channel;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn zip_binary(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, contents) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(contents).unwrap();
    }

    writer.finish().unwrap().into_inner()
}

#[test]
fn parses_maven_metadata_for_modern_and_legacy_versions_newest_first() {
    let xml = r#"
        <metadata><versioning><versions>
            <version>1.7.10-10.13.4.1558-1.7.10</version>
            <version>1.7.10-10.13.4.1614-1.7.10</version>
            <version>1.12.2-14.23.5.2847</version>
            <version>1.20.1-47.2.0</version>
            <version>1.20.1-47.3.12</version>
            <version>1.20.1-47.3.2</version>
        </versions></versioning></metadata>
    "#;

    assert_eq!(
        forge::parse_maven_metadata(xml, "1.20.1"),
        vec![
            ("47.3.12".to_owned(), "1.20.1-47.3.12".to_owned()),
            ("47.3.2".to_owned(), "1.20.1-47.3.2".to_owned()),
            ("47.2.0".to_owned(), "1.20.1-47.2.0".to_owned()),
        ]
    );
    assert_eq!(
        forge::parse_maven_metadata(xml, "1.7.10"),
        vec![
            (
                "10.13.4.1614".to_owned(),
                "1.7.10-10.13.4.1614-1.7.10".to_owned()
            ),
            (
                "10.13.4.1558".to_owned(),
                "1.7.10-10.13.4.1558-1.7.10".to_owned()
            ),
        ]
    );
}

#[test]
fn resolve_version_prefers_recommended_then_latest_then_first() {
    let versions = vec![
        ForgeVersion {
            version: "47.3.12".to_owned(),
            maven_version: "1.20.1-47.3.12".to_owned(),
            recommended: false,
            latest: true,
        },
        ForgeVersion {
            version: "47.3.0".to_owned(),
            maven_version: "1.20.1-47.3.0".to_owned(),
            recommended: true,
            latest: false,
        },
    ];
    assert_eq!(
        forge::resolve_version(&versions, None, "1.20.1")
            .unwrap()
            .version,
        "47.3.0"
    );
    assert_eq!(
        forge::resolve_version(&versions, Some("1.20.1-47.3.12"), "1.20.1")
            .unwrap()
            .version,
        "47.3.12"
    );
    assert!(matches!(
        forge::resolve_version(&versions, Some("99.0.0"), "1.20.1"),
        Err(Error::NotFound {
            what: "forge version",
            ..
        })
    ));
    assert!(matches!(
        forge::resolve_version(&[], None, "1.20.1"),
        Err(Error::LoaderUnavailable {
            loader: "forge",
            ..
        })
    ));
}

#[tokio::test]
async fn installs_legacy_forge_installer_and_skips_clientreq_false() {
    let server = Server::routes(|url| {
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
                "minecraftArguments": "--tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker",
                "libraries": [
                    { "name": "net.minecraft:launchwrapper:1.12", "url": format!("{url}/") },
                    { "name": "org.scala-lang:scala-compiler:2.11.1", "url": format!("{url}/"), "clientreq": false }
                ]
            }
        })
        .to_string();
        let installer_jar = zip_binary(&[
            ("install_profile.json", install_profile.as_bytes()),
            ("forge-1.12.2-14.23.5.2847-universal.jar", b"universal-jar"),
        ]);
        vec![
            ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
            ("/promotions_slim.json".to_owned(), promos.as_bytes().to_vec()),
            (
                "/net/minecraftforge/forge/1.12.2-14.23.5.2847/forge-1.12.2-14.23.5.2847-installer.jar".to_owned(),
                installer_jar,
            ),
            (
                "/net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar".to_owned(),
                b"launchwrapper".to_vec(),
            ),
        ]
    })
    .await;

    let paths = LoaderPaths::new(fresh_dir("forge-legacy"));
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let profile = ForgeInstaller::new(&client, &paths, &events)
        .with_endpoints(Endpoints::under(&server.url))
        .install("1.12.2", "14.23.5.2847", std::path::Path::new("/bin/false"))
        .await
        .unwrap();

    assert_eq!(
        profile.main_class.as_deref(),
        Some("net.minecraft.launchwrapper.Launch")
    );
    assert_eq!(
        fs::read(
            paths
                .libraries()
                .join("net/minecraftforge/forge/1.12.2-14.23.5.2847/forge-1.12.2-14.23.5.2847.jar")
        )
        .unwrap(),
        b"universal-jar"
    );
    assert_eq!(
        fs::read(
            paths
                .libraries()
                .join("net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar")
        )
        .unwrap(),
        b"launchwrapper"
    );
    assert!(
        !paths
            .libraries()
            .join("org/scala-lang/scala-compiler/2.11.1/scala-compiler-2.11.1.jar")
            .exists()
    );
    assert!(
        paths
            .loader_profile(LoaderKind::Forge, "1.12.2", "14.23.5.2847")
            .unwrap()
            .is_file()
    );
}

#[cfg(unix)]
mod modern_unix {
    use std::os::unix::fs::PermissionsExt;

    use sha1::{Digest, Sha1};

    use super::*;

    fn sha1_hex(contents: impl AsRef<[u8]>) -> String {
        hex::encode(Sha1::digest(contents))
    }

    fn write_fake_java(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
        let script = dir.join("fake-java");
        fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[tokio::test]
    async fn installs_modern_forge_runs_client_processors_and_skips_when_up_to_date() {
        let expected_out = b"patched-client-jar";
        let expected_sha = sha1_hex(expected_out);
        let dir = fresh_dir("forge-modern");
        let paths = LoaderPaths::new(dir.join("kiri"));
        let log_file = dir.join("invocations.log");
        let tool_jar = zip_binary(&[(
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMain-Class: com.example.very.long.package.name.that.wraps.across.lines\r\n .ToolMain\r\n",
        )]);
        let tool_sha = sha1_hex(&tool_jar);
        let server = Server::routes(|url| {
            let metadata = "<metadata><versioning><versions><version>1.20.1-47.3.0</version></versions></versioning></metadata>";
            let promos = r#"{"promos":{"1.20.1-recommended":"47.3.0"}}"#;
            let version_json = serde_json::json!({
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
                                "sha1": expected_sha,
                                "size": expected_out.len()
                            }
                        }
                    }
                ]
            })
            .to_string();
            let install_profile = serde_json::json!({
                "spec": 1,
                "version": "1.20.1-forge-47.3.0",
                "minecraft": "1.20.1",
                "json": "/version.json",
                "data": {
                    "OUT": {
                        "client": "[net.minecraftforge:forge:1.20.1-47.3.0:client]",
                        "server": "[net.minecraftforge:forge:1.20.1-47.3.0:server]"
                    },
                    "OUT_SHA": {
                        "client": format!("'{expected_sha}'"),
                        "server": "''"
                    },
                    "PATCH": {
                        "client": "/data/client.lzma",
                        "server": "/data/server.lzma"
                    }
                },
                "processors": [
                    {
                        "sides": ["server"],
                        "jar": "net.minecraftforge:serveronly:1.0",
                        "args": []
                    },
                    {
                        "sides": ["client"],
                        "jar": "net.minecraftforge:tool:1.0",
                        "classpath": [],
                        "args": ["--out", "{OUT}", "--patch", "{PATCH}"],
                        "outputs": { "{OUT}": "{OUT_SHA}" }
                    }
                ],
                "libraries": [
                    {
                        "name": "net.minecraftforge:tool:1.0",
                        "downloads": {
                            "artifact": {
                                "path": "net/minecraftforge/tool/1.0/tool-1.0.jar",
                                "url": format!("{url}/tool.jar"),
                                "sha1": tool_sha,
                                "size": tool_jar.len()
                            }
                        }
                    }
                ]
            })
            .to_string();
            let installer_jar = zip_binary(&[
                ("install_profile.json", install_profile.as_bytes()),
                ("version.json", version_json.as_bytes()),
                ("data/client.lzma", b"patch-bytes"),
                ("maven/net/minecraftforge/bundled/1.0/bundled-1.0.jar", b"bundled"),
            ]);
            vec![
                ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
                ("/promotions_slim.json".to_owned(), promos.as_bytes().to_vec()),
                (
                    "/net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-installer.jar".to_owned(),
                    installer_jar,
                ),
                ("/tool.jar".to_owned(), tool_jar),
            ]
        })
        .await;

        let fake_java = write_fake_java(
            &dir,
            &format!(
                "echo \"$@\" >> '{}'\nprintf 'patched-client-jar' > \"$5\"",
                log_file.display()
            ),
        );
        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();
        let installer = ForgeInstaller::new(&client, &paths, &events)
            .with_endpoints(Endpoints::under(&server.url));

        let profile = installer
            .install("1.20.1", "47.3.0", &fake_java)
            .await
            .unwrap();
        assert_eq!(
            profile.main_class.as_deref(),
            Some("cpw.mods.bootstraplauncher.BootstrapLauncher")
        );
        let invocation = fs::read_to_string(&log_file).unwrap();
        assert!(
            invocation
                .contains("com.example.very.long.package.name.that.wraps.across.lines.ToolMain"),
            "{invocation}"
        );
        assert!(
            fs::read(
                paths
                    .libraries()
                    .join("net/minecraftforge/bundled/1.0/bundled-1.0.jar")
            )
            .unwrap()
                == b"bundled"
        );
        assert!(
            fs::read(
                paths
                    .forge_data_dir("1.20.1", "47.3.0")
                    .unwrap()
                    .join("data/client.lzma")
            )
            .unwrap()
                == b"patch-bytes"
        );

        installer
            .install("1.20.1", "47.3.0", &fake_java)
            .await
            .unwrap();
        assert_eq!(fs::read_to_string(&log_file).unwrap().lines().count(), 1);

        let output_jar = paths
            .libraries()
            .join("net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-client.jar");
        fs::write(&output_jar, b"corrupted").unwrap();
        installer
            .install("1.20.1", "47.3.0", &fake_java)
            .await
            .unwrap();
        assert_eq!(fs::read_to_string(&log_file).unwrap().lines().count(), 2);
        assert_eq!(fs::read(&output_jar).unwrap(), expected_out);
    }

    async fn serve_single_processor(expected_sha: String, output_key: &'static str) -> Server {
        let tool_jar = zip_binary(&[(
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMain-Class: com.example.Tool\r\n",
        )]);
        let tool_sha = sha1_hex(&tool_jar);
        Server::routes(move |url| {
            let metadata = "<metadata><versioning><versions><version>1.20.1-47.3.0</version></versions></versioning></metadata>";
            let promos = r#"{"promos":{"1.20.1-recommended":"47.3.0"}}"#;
            let version_json = serde_json::json!({
                "id": "1.20.1-forge-47.3.0",
                "inheritsFrom": "1.20.1",
                "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
                "libraries": []
            })
            .to_string();
            let install_profile = serde_json::json!({
                "spec": 1,
                "version": "1.20.1-forge-47.3.0",
                "minecraft": "1.20.1",
                "json": "/version.json",
                "data": {
                    "OUT": {
                        "client": "[net.minecraftforge:forge:1.20.1-47.3.0:client]",
                        "server": ""
                    },
                    "OUT_SHA": {
                        "client": format!("'{expected_sha}'"),
                        "server": "''"
                    }
                },
                "processors": [{
                    "sides": ["client"],
                    "jar": "net.minecraftforge:tool:1.0",
                    "classpath": [],
                    "args": ["--out", "{OUT}"],
                    "outputs": { output_key: "{OUT_SHA}" }
                }],
                "libraries": [{
                    "name": "net.minecraftforge:tool:1.0",
                    "downloads": {
                        "artifact": {
                            "path": "net/minecraftforge/tool/1.0/tool-1.0.jar",
                            "url": format!("{url}/tool.jar"),
                            "sha1": tool_sha,
                            "size": tool_jar.len()
                        }
                    }
                }]
            })
            .to_string();
            let installer_jar = zip_binary(&[
                ("install_profile.json", install_profile.as_bytes()),
                ("version.json", version_json.as_bytes()),
            ]);
            vec![
                ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
                ("/promotions_slim.json".to_owned(), promos.as_bytes().to_vec()),
                (
                    "/net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-installer.jar".to_owned(),
                    installer_jar,
                ),
                ("/tool.jar".to_owned(), tool_jar),
            ]
        })
        .await
    }

    #[tokio::test]
    async fn processor_failure_returns_forge_processor_error_with_stderr() {
        let dir = fresh_dir("forge-modern-fail");
        let paths = LoaderPaths::new(dir.join("kiri"));
        let server = serve_single_processor(sha1_hex(b"ok"), "{OUT}").await;
        let fake_java = write_fake_java(&dir, "echo 'boom details' >&2\nexit 7");
        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();

        let error = ForgeInstaller::new(&client, &paths, &events)
            .with_endpoints(Endpoints::under(&server.url))
            .install("1.20.1", "47.3.0", &fake_java)
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            Error::Processor {
                loader: "Forge",
                processor,
                detail,
            } if processor == "net.minecraftforge:tool:1.0" && detail.contains("boom details")
        ));
    }

    #[tokio::test]
    async fn processor_output_hash_mismatch_and_maven_output_key_work() {
        let dir = fresh_dir("forge-modern-mismatch");
        let paths = LoaderPaths::new(dir.join("kiri"));
        let server = serve_single_processor(
            sha1_hex(b"expected"),
            "[net.minecraftforge:forge:1.20.1-47.3.0:client]",
        )
        .await;
        let fake_java = write_fake_java(&dir, "printf 'wrong' > \"$5\"");
        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();

        let error = ForgeInstaller::new(&client, &paths, &events)
            .with_endpoints(Endpoints::under(&server.url))
            .install("1.20.1", "47.3.0", &fake_java)
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            Error::Net(kiri_net::Error::HashMismatch { .. })
        ));
    }
}

fn write_forge_cache(paths: &LoaderPaths, file: &str, body: &str) {
    fs::create_dir_all(paths.cache()).unwrap();
    fs::write(paths.cache().join(file), body).unwrap();
}

const CACHED_METADATA: &str = "<metadata><versioning><versions>\
    <version>1.20.1-47.2.0</version><version>1.20.1-47.3.12</version>\
    <version>1.12.2-14.23.5.2847</version></versions></versioning></metadata>";

#[test]
fn cached_versions_marks_promotions_from_the_cache() {
    let paths = LoaderPaths::new(fresh_dir("forge-cached-versions"));
    write_forge_cache(&paths, "forge_maven_metadata.xml", CACHED_METADATA);
    write_forge_cache(
        &paths,
        "forge_promotions.json",
        r#"{"promos":{"1.20.1-recommended":"47.2.0","1.20.1-latest":"47.3.12"}}"#,
    );
    let versions = forge::cached_versions(&paths, "1.20.1");
    let summary: Vec<(&str, bool, bool)> = versions
        .iter()
        .map(|forge| (forge.version.as_str(), forge.recommended, forge.latest))
        .collect();
    assert_eq!(summary, [("47.3.12", false, true), ("47.2.0", true, false)]);
}

#[test]
fn cached_versions_works_without_promotions() {
    let paths = LoaderPaths::new(fresh_dir("forge-cached-versions-no-promos"));
    write_forge_cache(&paths, "forge_maven_metadata.xml", CACHED_METADATA);
    let versions = forge::cached_versions(&paths, "1.12.2");
    assert_eq!(versions.len(), 1);
    assert!(!versions[0].recommended && !versions[0].latest);
}

#[test]
fn cached_versions_is_empty_without_a_metadata_cache() {
    let paths = LoaderPaths::new(fresh_dir("forge-cached-versions-missing"));
    assert!(forge::cached_versions(&paths, "1.20.1").is_empty());
}

#[tokio::test]
async fn corrupt_cached_installer_jar_is_redownloaded() {
    let dir = fresh_dir("forge-corrupt-installer");
    let paths = LoaderPaths::new(dir.join("kiri"));
    let installer_path = paths.forge_installer("1.12.2", "14.23.5.2860").unwrap();
    fs::create_dir_all(installer_path.parent().unwrap()).unwrap();
    fs::write(&installer_path, b"not a zip archive").unwrap();
    let server = Server::routes(|_| {
        let metadata = "<metadata><versioning><versions><version>1.12.2-14.23.5.2860</version></versions></versioning></metadata>";
        let promos = r#"{"promos":{"1.12.2-recommended":"14.23.5.2860"}}"#;
        let bundled = b"forge-jar-bytes";
        let install_profile = serde_json::json!({
            "install": {
                "path": "net.minecraftforge:forge:1.12.2-14.23.5.2860",
                "filePath": "forge.jar",
                "minecraft": "1.12.2"
            },
            "versionInfo": {
                "id": "1.12.2-forge-14.23.5.2860",
                "inheritsFrom": "1.12.2",
                "mainClass": "net.minecraft.launchwrapper.Launch",
                "libraries": []
            }
        })
        .to_string();
        let installer_jar = zip_binary(&[
            ("install_profile.json", install_profile.as_bytes()),
            ("forge.jar", bundled),
        ]);
        vec![
            ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
            ("/promotions_slim.json".to_owned(), promos.as_bytes().to_vec()),
            (
                "/net/minecraftforge/forge/1.12.2-14.23.5.2860/forge-1.12.2-14.23.5.2860-installer.jar".to_owned(),
                installer_jar,
            ),
        ]
    })
    .await;
    let client = reqwest::Client::new();
    let (events, _receiver) = tokio::sync::mpsc::unbounded_channel();
    let installer =
        ForgeInstaller::new(&client, &paths, &events).with_endpoints(Endpoints::under(&server.url));

    let profile = installer
        .install("1.12.2", "14.23.5.2860", std::path::Path::new("java"))
        .await
        .unwrap();

    assert_eq!(profile.id, "1.12.2-forge-14.23.5.2860");
    assert_eq!(
        fs::read(
            paths
                .libraries()
                .join("net/minecraftforge/forge/1.12.2-14.23.5.2860/forge-1.12.2-14.23.5.2860.jar")
        )
        .unwrap(),
        b"forge-jar-bytes"
    );
}

#[tokio::test]
async fn installs_legacy_forge_server_honors_serverreq_and_reads_manifest() {
    let server = Server::routes(|url| {
        let metadata = "<metadata><versioning><versions><version>1.12.2-14.23.5.2847</version></versions></versioning></metadata>";
        let promos = r#"{"promos":{"1.12.2-recommended":"14.23.5.2847"}}"#;
        let universal_jar = zip_binary(&[(
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMain-Class: net.minecraft.launchwrapper.Launch\r\nClass-Path: libraries/com/google/guava/guava/21.0/guava-21.0.jar minecraft_server.1.12.2.jar\r\n",
        )]);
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
                "libraries": [
                    { "name": "net.minecraft:launchwrapper:1.12", "url": format!("{url}/") },
                    { "name": "org.scala-lang:scala-compiler:2.11.1", "url": format!("{url}/"), "clientreq": false, "serverreq": true },
                    { "name": "org.lwjgl:lwjgl:2.9.4", "url": format!("{url}/"), "serverreq": false }
                ]
            }
        })
        .to_string();
        let installer_jar = zip_binary(&[
            ("install_profile.json", install_profile.as_bytes()),
            ("forge-1.12.2-14.23.5.2847-universal.jar", &universal_jar),
        ]);
        vec![
            ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
            ("/promotions_slim.json".to_owned(), promos.as_bytes().to_vec()),
            (
                "/net/minecraftforge/forge/1.12.2-14.23.5.2847/forge-1.12.2-14.23.5.2847-installer.jar".to_owned(),
                installer_jar,
            ),
            (
                "/net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar".to_owned(),
                b"launchwrapper".to_vec(),
            ),
            (
                "/org/scala-lang/scala-compiler/2.11.1/scala-compiler-2.11.1.jar".to_owned(),
                b"scala".to_vec(),
            ),
        ]
    })
    .await;

    let paths = LoaderPaths::new(fresh_dir("forge-legacy-server"));
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let profile = ForgeInstaller::new(&client, &paths, &events)
        .with_endpoints(Endpoints::under(&server.url))
        .install_server("1.12.2", "14.23.5.2847", std::path::Path::new("/bin/false"))
        .await
        .unwrap();

    assert_eq!(
        profile.launch,
        kiri_meta::profile::ServerLaunchSpec::Classpath {
            main_class: "net.minecraft.launchwrapper.Launch".to_owned(),
            libraries: vec![
                "net/minecraftforge/forge/1.12.2-14.23.5.2847/forge-1.12.2-14.23.5.2847.jar"
                    .to_owned(),
                "com/google/guava/guava/21.0/guava-21.0.jar".to_owned(),
                "net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar".to_owned(),
                "org/scala-lang/scala-compiler/2.11.1/scala-compiler-2.11.1.jar".to_owned(),
            ],
            include_server_jar: true,
        }
    );
    assert!(
        !paths
            .libraries()
            .join("org/lwjgl/lwjgl/2.9.4/lwjgl-2.9.4.jar")
            .exists()
    );
    assert!(
        paths
            .server_profile(LoaderKind::Forge, "1.12.2", "14.23.5.2847")
            .unwrap()
            .is_file()
    );
    assert!(
        !paths
            .loader_profile(LoaderKind::Forge, "1.12.2", "14.23.5.2847")
            .unwrap()
            .exists()
    );
}

#[cfg(unix)]
mod server_modern_unix {
    use std::os::unix::fs::PermissionsExt;

    use kiri_meta::profile::ServerLaunchSpec;
    use sha1::{Digest, Sha1};

    use super::*;

    fn sha1_hex(contents: impl AsRef<[u8]>) -> String {
        hex::encode(Sha1::digest(contents))
    }

    fn write_fake_java(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
        let script = dir.join("fake-java");
        fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[tokio::test]
    async fn installs_forge_1_16_classpath_server_without_writing_client_profile() {
        let dir = fresh_dir("forge-1-16-server");
        let paths = LoaderPaths::new(dir.join("kiri"));
        let universal = zip_binary(&[(
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMain-Class: net.minecraftforge.server.ServerMain\r\nClass-Path: libraries/cpw/mods/modlauncher/8.1.3/modlauncher-8.1.3.jar minecraft_server.1.16.5.jar\r\n",
        )]);
        let server = Server::routes(move |_| {
            let metadata = "<metadata><versioning><versions><version>1.16.5-36.2.34</version></versions></versioning></metadata>";
            let promos = r#"{"promos":{"1.16.5-recommended":"36.2.34"}}"#;
            let version_json = serde_json::json!({
                "id": "1.16.5-forge-36.2.34",
                "mainClass": "cpw.mods.modlauncher.Launcher",
                "libraries": []
            })
            .to_string();
            let install_profile = serde_json::json!({
                "spec": 1,
                "version": "1.16.5-forge-36.2.34",
                "minecraft": "1.16.5",
                "path": "net.minecraftforge:forge:1.16.5-36.2.34",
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
                    "maven/net/minecraftforge/forge/1.16.5-36.2.34/forge-1.16.5-36.2.34.jar",
                    &universal,
                ),
            ]);
            vec![
                ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
                ("/promotions_slim.json".to_owned(), promos.as_bytes().to_vec()),
                (
                    "/net/minecraftforge/forge/1.16.5-36.2.34/forge-1.16.5-36.2.34-installer.jar".to_owned(),
                    installer_jar,
                ),
            ]
        })
        .await;

        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();
        let profile = ForgeInstaller::new(&client, &paths, &events)
            .with_endpoints(Endpoints::under(&server.url))
            .install_server("1.16.5", "36.2.34", std::path::Path::new("/bin/false"))
            .await
            .unwrap();

        assert_eq!(
            profile.launch,
            ServerLaunchSpec::Classpath {
                main_class: "net.minecraftforge.server.ServerMain".to_owned(),
                libraries: vec![
                    "net/minecraftforge/forge/1.16.5-36.2.34/forge-1.16.5-36.2.34.jar".to_owned(),
                    "cpw/mods/modlauncher/8.1.3/modlauncher-8.1.3.jar".to_owned(),
                ],
                include_server_jar: true,
            }
        );
        assert!(
            !paths
                .loader_profile(LoaderKind::Forge, "1.16.5", "36.2.34")
                .unwrap()
                .exists()
        );
    }

    #[tokio::test]
    async fn installs_modern_forge_args_file_server_and_is_idempotent() {
        let dir = fresh_dir("forge-args-server");
        let paths = LoaderPaths::new(dir.join("kiri"));
        let server_jar = paths.server_jar("1.20.1");
        fs::create_dir_all(server_jar.parent().unwrap()).unwrap();
        fs::write(&server_jar, b"vanilla-server").unwrap();

        let log_file = dir.join("server-processors.log");
        let expected_out = b"patched-server-jar";
        let expected_sha = sha1_hex(expected_out);
        let tool_jar = zip_binary(&[(
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMain-Class: com.example.ServerTool\r\n",
        )]);
        let server = Server::routes(move |_| {
            let metadata = "<metadata><versioning><versions><version>1.20.1-47.3.0</version></versions></versioning></metadata>";
            let promos = r#"{"promos":{"1.20.1-recommended":"47.3.0"}}"#;
            let version_json = serde_json::json!({
                "id": "1.20.1-forge-47.3.0",
                "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
                "libraries": [{
                    "name": "net.minecraftforge:forge:1.20.1-47.3.0:client",
                    "downloads": {
                        "artifact": {
                            "path": "net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-client.jar",
                            "url": "",
                            "sha1": "0000000000000000000000000000000000000000",
                            "size": 10
                        }
                    }
                }]
            })
            .to_string();
            let install_profile = serde_json::json!({
                "spec": 1,
                "version": "1.20.1-forge-47.3.0",
                "minecraft": "1.20.1",
                "serverJarPath": "{LIBRARY_DIR}/net/minecraft/server/{MINECRAFT_VERSION}/server-{MINECRAFT_VERSION}.jar",
                "json": "/version.json",
                "data": {
                    "OUT": {
                        "client": "",
                        "server": "[net.minecraftforge:forge:1.20.1-47.3.0:server]"
                    },
                    "OUT_SHA": {
                        "client": "",
                        "server": format!("'{expected_sha}'")
                    }
                },
                "processors": [
                    {
                        "sides": ["client"],
                        "jar": "net.minecraftforge:clientonly:1.0",
                        "args": []
                    },
                    {
                        "sides": ["server"],
                        "jar": "net.minecraftforge:tool:1.0",
                        "args": ["--in", "{MINECRAFT_JAR}", "--out", "{OUT}"],
                        "outputs": { "{OUT}": "{OUT_SHA}" }
                    }
                ],
                "libraries": []
            })
            .to_string();
            let installer_jar = zip_binary(&[
                ("install_profile.json", install_profile.as_bytes()),
                ("version.json", version_json.as_bytes()),
                (
                    "maven/net/minecraftforge/tool/1.0/tool-1.0.jar",
                    tool_jar.as_slice(),
                ),
                (
                    "maven/net/minecraftforge/forge/1.20.1-47.3.0/unix_args.txt",
                    b"-DlibraryDirectory=libraries\n",
                ),
                (
                    "maven/net/minecraftforge/forge/1.20.1-47.3.0/win_args.txt",
                    b"-DlibraryDirectory=libraries\r\n",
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

        let fake_java = write_fake_java(
            &dir,
            &format!(
                "echo \"$@\" >> '{}'\nmkdir -p \"$(dirname \"$7\")\"\nprintf 'patched-server-jar' > \"$7\"",
                log_file.display()
            ),
        );
        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();
        let installer = ForgeInstaller::new(&client, &paths, &events)
            .with_endpoints(Endpoints::under(&server.url));

        let profile = installer
            .install_server("1.20.1", "47.3.0", &fake_java)
            .await
            .unwrap();
        assert_eq!(
            profile.launch,
            ServerLaunchSpec::ArgsFile {
                unix: Some("net/minecraftforge/forge/1.20.1-47.3.0/unix_args.txt".to_owned()),
                windows: Some("net/minecraftforge/forge/1.20.1-47.3.0/win_args.txt".to_owned()),
            }
        );
        assert!(
            !paths
                .loader_profile(LoaderKind::Forge, "1.20.1", "47.3.0")
                .unwrap()
                .exists()
        );
        assert_eq!(
            fs::read(
                paths
                    .libraries()
                    .join("net/minecraft/server/1.20.1/server-1.20.1.jar")
            )
            .unwrap(),
            b"vanilla-server"
        );
        assert!(
            paths
                .forge_server_marker("1.20.1", "47.3.0")
                .unwrap()
                .is_file()
        );
        assert!(
            !profile
                .files
                .iter()
                .any(|file| file.path.ends_with("-client.jar"))
        );

        installer
            .install_server("1.20.1", "47.3.0", &fake_java)
            .await
            .unwrap();
        assert_eq!(fs::read_to_string(&log_file).unwrap().lines().count(), 1);
    }

    #[tokio::test]
    async fn installs_modern_forge_shim_jar_server() {
        let dir = fresh_dir("forge-shim-server");
        let paths = LoaderPaths::new(dir.join("kiri"));
        let server = Server::routes(|_| {
            let metadata = "<metadata><versioning><versions><version>1.21.1-52.0.1</version></versions></versioning></metadata>";
            let promos = r#"{"promos":{"1.21.1-recommended":"52.0.1"}}"#;
            let version_json = serde_json::json!({
                "id": "1.21.1-forge-52.0.1",
                "mainClass": "net.minecraftforge.bootstrap.ForgeBootstrap",
                "libraries": []
            })
            .to_string();
            let install_profile = serde_json::json!({
                "spec": 1,
                "version": "1.21.1-forge-52.0.1",
                "minecraft": "1.21.1",
                "path": "net.minecraftforge:forge:1.21.1-52.0.1:shim",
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
                    "maven/net/minecraftforge/forge/1.21.1-52.0.1/forge-1.21.1-52.0.1-shim.jar",
                    b"shim-jar",
                ),
            ]);
            vec![
                ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
                ("/promotions_slim.json".to_owned(), promos.as_bytes().to_vec()),
                (
                    "/net/minecraftforge/forge/1.21.1-52.0.1/forge-1.21.1-52.0.1-installer.jar".to_owned(),
                    installer_jar,
                ),
            ]
        })
        .await;

        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();
        let profile = ForgeInstaller::new(&client, &paths, &events)
            .with_endpoints(Endpoints::under(&server.url))
            .install_server("1.21.1", "52.0.1", std::path::Path::new("/bin/false"))
            .await
            .unwrap();

        assert_eq!(
            profile.launch,
            ServerLaunchSpec::ShimJar {
                library: "net/minecraftforge/forge/1.21.1-52.0.1/forge-1.21.1-52.0.1-shim.jar"
                    .to_owned(),
            }
        );
    }
}

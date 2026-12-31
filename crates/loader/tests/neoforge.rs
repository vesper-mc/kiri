mod common;

use std::io::{Cursor, Write};

use common::{Server, fresh_dir};
use kiri_loader::{
    Error, LoaderPaths,
    neoforge::{self, Endpoints, NeoForgeInstaller, NeoForgeVersion},
};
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
fn parses_maven_metadata_for_legacy_and_calver_versions_newest_first() {
    let xml = r#"
        <metadata><versioning><versions>
            <version>20.4.190-beta</version>
            <version>20.4.237</version>
            <version>20.4.80</version>
            <version>21.0.143</version>
            <version>21.0.144-beta</version>
            <version>21.1.72</version>
            <version>21.1.9</version>
            <version>21.1.72-beta</version>
            <version>26.1.0.5-beta</version>
            <version>26.1.0.12</version>
            <version>26.1.2.11-beta</version>
        </versions></versioning></metadata>
    "#;

    assert_eq!(
        neoforge::parse_maven_metadata(xml, "1.20.4"),
        vec!["20.4.237", "20.4.190-beta", "20.4.80"]
    );
    assert_eq!(
        neoforge::parse_maven_metadata(xml, "1.21"),
        vec!["21.0.144-beta", "21.0.143"]
    );
    assert_eq!(
        neoforge::parse_maven_metadata(xml, "1.21.1"),
        vec!["21.1.72", "21.1.72-beta", "21.1.9"]
    );
    assert_eq!(
        neoforge::parse_maven_metadata(xml, "26.1"),
        vec!["26.1.0.12", "26.1.0.5-beta"]
    );
    assert_eq!(
        neoforge::parse_maven_metadata(xml, "26.1.2"),
        vec!["26.1.2.11-beta"]
    );
    assert!(neoforge::parse_maven_metadata(xml, "24w14a").is_empty());
    assert!(neoforge::parse_maven_metadata(xml, "1.21-pre1").is_empty());
}

#[test]
fn resolve_version_prefers_stable_then_first() {
    let versions = vec![
        NeoForgeVersion {
            version: "21.1.73-beta".to_owned(),
            stable: false,
        },
        NeoForgeVersion {
            version: "21.1.72".to_owned(),
            stable: true,
        },
    ];
    assert_eq!(
        neoforge::resolve_version(&versions, None, "1.21.1")
            .unwrap()
            .version,
        "21.1.72"
    );
    assert_eq!(
        neoforge::resolve_version(&versions, Some("21.1.73-beta"), "1.21.1")
            .unwrap()
            .version,
        "21.1.73-beta"
    );
    assert!(matches!(
        neoforge::resolve_version(&versions, Some("99.0.0"), "1.21.1"),
        Err(Error::NotFound {
            what: "neoforge version",
            ..
        })
    ));
    assert!(matches!(
        neoforge::resolve_version(&[], None, "1.21.1"),
        Err(Error::LoaderUnavailable {
            loader: "neoforge",
            ..
        })
    ));

    let beta_only = vec![NeoForgeVersion {
        version: "26.1.2.11-beta".to_owned(),
        stable: false,
    }];
    assert_eq!(
        neoforge::resolve_version(&beta_only, None, "26.1.2")
            .unwrap()
            .version,
        "26.1.2.11-beta"
    );
}

#[tokio::test]
async fn fetch_and_cache_versions_reads_maven_metadata() {
    let server = Server::routes(|_| {
        let metadata = "<metadata><versioning><versions>\
            <version>21.1.73-beta</version>\
            <version>21.1.72</version>\
            </versions></versioning></metadata>";
        vec![(
            "/maven-metadata.xml".to_owned(),
            metadata.as_bytes().to_vec(),
        )]
    })
    .await;
    let paths = LoaderPaths::new(fresh_dir("neoforge-versions"));
    let client = http::client().unwrap();
    let versions =
        neoforge::fetch_versions_from(&client, &paths, &Endpoints::under(&server.url), "1.21.1")
            .await
            .unwrap();
    assert_eq!(
        versions,
        vec![
            NeoForgeVersion {
                version: "21.1.73-beta".to_owned(),
                stable: false,
            },
            NeoForgeVersion {
                version: "21.1.72".to_owned(),
                stable: true,
            },
        ]
    );
    assert_eq!(neoforge::cached_versions(&paths, "1.21.1"), versions);
}

#[tokio::test]
async fn rejects_legacy_install_profile_for_neoforge() {
    let install_profile = serde_json::json!({
        "install": {
            "path": "net.neoforged:neoforge:21.1.72",
            "filePath": "neoforge-21.1.72-universal.jar",
            "minecraft": "1.21.1"
        },
        "versionInfo": {
            "id": "neoforge-21.1.72",
            "mainClass": "net.minecraft.launchwrapper.Launch",
            "libraries": []
        }
    })
    .to_string();
    let installer_jar = zip_binary(&[("install_profile.json", install_profile.as_bytes())]);
    let server = Server::routes(move |_| {
        let metadata = "<metadata><versioning><versions><version>21.1.72</version></versions></versioning></metadata>";
        vec![
            ("/maven-metadata.xml".to_owned(), metadata.as_bytes().to_vec()),
            (
                "/net/neoforged/neoforge/21.1.72/neoforge-21.1.72-installer.jar".to_owned(),
                installer_jar,
            ),
        ]
    })
    .await;
    let paths = LoaderPaths::new(fresh_dir("neoforge-legacy-reject"));
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let error = NeoForgeInstaller::new(&client, &paths, &events)
        .with_endpoints(Endpoints::under(&server.url))
        .install("1.21.1", "21.1.72", std::path::Path::new("java"))
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        Error::Installer {
            loader: "NeoForge",
            ..
        }
    ));
}

#[cfg(unix)]
mod modern {
    use super::*;
    use kiri_meta::loader::LoaderKind;
    use sha1::{Digest, Sha1};
    use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

    fn sha1_hex(contents: impl AsRef<[u8]>) -> String {
        hex::encode(Sha1::digest(contents))
    }

    fn write_script(path: &std::path::Path, body: &str) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).unwrap();
        path.to_path_buf()
    }

    async fn serve_single_processor(expected_sha1: String, output_key: &str) -> Server {
        let tool_jar = zip_binary(&[(
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMain-Class: net.neoforged.tool.Main\r\n",
        )]);
        let install_profile = serde_json::json!({
            "spec": 1,
            "version": "neoforge-21.1.72",
            "minecraft": "1.21.1",
            "json": "/version.json",
            "data": {
                "PATCHED": {
                    "client": "[net.neoforged:neoforge:21.1.72:client]",
                    "server": "[net.neoforged:neoforge:21.1.72:server]"
                },
                "MAPPINGS": {
                    "client": "/data/client.tsrg",
                    "server": "/data/server.tsrg"
                },
                "TAG": {
                    "client": "'CLIENT_OK'",
                    "server": "'SERVER_OK'"
                }
            },
            "processors": [
                {
                    "sides": ["server"],
                    "jar": "net.neoforged:server-only:1.0",
                    "classpath": [],
                    "args": []
                },
                {
                    "sides": ["client"],
                    "jar": "net.neoforged:tool:1.0",
                    "classpath": [],
                    "args": ["--out", "{PATCHED}", "--mappings", "{MAPPINGS}", "--tag", "{TAG}"],
                    "outputs": {
                        output_key: expected_sha1
                    }
                }
            ],
            "libraries": []
        })
        .to_string();
        let version_json = serde_json::json!({
            "id": "neoforge-21.1.72",
            "inheritsFrom": "1.21.1",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "libraries": []
        })
        .to_string();
        let installer_jar = zip_binary(&[
            ("install_profile.json", install_profile.as_bytes()),
            ("version.json", version_json.as_bytes()),
            ("data/client.tsrg", b"tsrg-data"),
            (
                "maven/net/neoforged/tool/1.0/tool-1.0.jar",
                tool_jar.as_slice(),
            ),
        ]);
        Server::routes(move |_| {
            let metadata = "<metadata><versioning><versions><version>21.1.72</version></versions></versioning></metadata>";
            vec![
                (
                    "/maven-metadata.xml".to_owned(),
                    metadata.as_bytes().to_vec(),
                ),
                (
                    "/net/neoforged/neoforge/21.1.72/neoforge-21.1.72-installer.jar".to_owned(),
                    installer_jar,
                ),
            ]
        })
        .await
    }

    #[tokio::test]
    async fn installs_modern_neoforge_runs_client_processor_and_is_idempotent() {
        let dir = fresh_dir("neoforge-modern");
        let paths = LoaderPaths::new(dir.join("kiri"));
        let log_file = dir.join("invocations.log");
        let output_content = b"patched-client-bytes";
        let server = serve_single_processor(sha1_hex(output_content), "{PATCHED}").await;
        let fake_java = write_script(
            &dir.join("fake-java.sh"),
            &format!(
                "#!/bin/sh\necho \"$@\" >> '{}'\nout=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--out\" ]; then out=\"$2\"; shift 2; else shift; fi\ndone\nmkdir -p \"$(dirname \"$out\")\"\nprintf 'patched-client-bytes' > \"$out\"\n",
                log_file.display()
            ),
        );
        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();
        let installer = NeoForgeInstaller::new(&client, &paths, &events)
            .with_endpoints(Endpoints::under(&server.url));

        let profile = installer
            .install("1.21.1", "21.1.72", &fake_java)
            .await
            .unwrap();
        assert_eq!(
            profile.main_class.as_deref(),
            Some("cpw.mods.bootstraplauncher.BootstrapLauncher")
        );
        assert!(
            paths
                .loader_profile(LoaderKind::NeoForge, "1.21.1", "21.1.72")
                .unwrap()
                .is_file()
        );
        assert!(
            paths
                .safe_library("net/neoforged/tool/1.0/tool-1.0.jar")
                .unwrap()
                .is_file()
        );
        assert!(
            paths
                .neoforge_marker("1.21.1", "21.1.72")
                .unwrap()
                .is_file()
        );
        assert_eq!(
            fs::read(
                paths
                    .safe_library("net/neoforged/neoforge/21.1.72/neoforge-21.1.72-client.jar")
                    .unwrap()
            )
            .unwrap(),
            output_content
        );
        let log = fs::read_to_string(&log_file).unwrap();
        assert_eq!(log.lines().count(), 1);
        assert!(log.contains("CLIENT_OK"));

        installer
            .install("1.21.1", "21.1.72", &fake_java)
            .await
            .unwrap();
        assert_eq!(fs::read_to_string(&log_file).unwrap().lines().count(), 1);
    }

    #[tokio::test]
    async fn processor_failure_returns_neoforge_error_variant() {
        let dir = fresh_dir("neoforge-modern-fail");
        let paths = LoaderPaths::new(dir.join("kiri"));
        let server = serve_single_processor(sha1_hex(b"ignored"), "{PATCHED}").await;
        let fake_java = write_script(
            &dir.join("fail-java.sh"),
            "#!/bin/sh\necho 'neoforge boom' >&2\nexit 1\n",
        );
        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();
        let error = NeoForgeInstaller::new(&client, &paths, &events)
            .with_endpoints(Endpoints::under(&server.url))
            .install("1.21.1", "21.1.72", &fake_java)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            Error::Processor {
                loader: "NeoForge",
                processor,
                detail,
            } if processor == "net.neoforged:tool:1.0" && detail.contains("neoforge boom")
        ));
    }

    #[tokio::test]
    async fn corrupt_installer_jar_is_replaced_and_reinstalled() {
        let dir = fresh_dir("neoforge-corrupt-jar");
        let paths = LoaderPaths::new(dir.join("kiri"));
        let installer_path = paths.neoforge_installer("1.21.1", "21.1.72").unwrap();
        fs::create_dir_all(installer_path.parent().unwrap()).unwrap();
        fs::write(&installer_path, b"not-a-zip").unwrap();
        let server = serve_single_processor(sha1_hex(b"patched"), "{PATCHED}").await;
        let fake_java = write_script(
            &dir.join("ok-java.sh"),
            "#!/bin/sh\nout=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--out\" ]; then out=\"$2\"; shift 2; else shift; fi\ndone\nmkdir -p \"$(dirname \"$out\")\"\nprintf 'patched' > \"$out\"\n",
        );
        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();
        NeoForgeInstaller::new(&client, &paths, &events)
            .with_endpoints(Endpoints::under(&server.url))
            .install("1.21.1", "21.1.72", &fake_java)
            .await
            .unwrap();
        assert_eq!(
            fs::read(
                paths
                    .safe_library("net/neoforged/neoforge/21.1.72/neoforge-21.1.72-client.jar")
                    .unwrap()
            )
            .unwrap(),
            b"patched"
        );
    }

    #[tokio::test]
    async fn installs_modern_neoforge_server_and_is_idempotent() {
        let dir = fresh_dir("neoforge-server");
        let paths = LoaderPaths::new(dir.join("kiri"));
        let server_jar = paths.server_jar("1.21.1");
        fs::create_dir_all(server_jar.parent().unwrap()).unwrap();
        fs::write(&server_jar, b"vanilla-1.21.1-server").unwrap();

        let log_file = dir.join("neoforge-server.log");
        let expected_out = b"neoforge-server-jar";
        let expected_sha = sha1_hex(expected_out);
        let tool_jar = zip_binary(&[(
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\r\nMain-Class: net.neoforged.tool.ServerMain\r\n",
        )]);
        let server = Server::routes(move |_| {
            let metadata = "<metadata><versioning><versions><version>21.1.72</version></versions></versioning></metadata>";
            let version_json = serde_json::json!({
                "id": "neoforge-21.1.72",
                "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
                "libraries": []
            })
            .to_string();
            let install_profile = serde_json::json!({
                "spec": 1,
                "version": "neoforge-21.1.72",
                "minecraft": "1.21.1",
                "serverJarPath": "{LIBRARY_DIR}/net/minecraft/server/{MINECRAFT_VERSION}/server-{MINECRAFT_VERSION}.jar",
                "json": "/version.json",
                "data": {
                    "OUT": {
                        "client": "",
                        "server": "[net.neoforged:neoforge:21.1.72:server]"
                    }
                },
                "processors": [{
                    "sides": ["server"],
                    "jar": "net.neoforged:tool:1.0",
                    "args": ["--out", "{OUT}"],
                    "outputs": { "{OUT}": expected_sha }
                }],
                "libraries": []
            })
            .to_string();
            let installer_jar = zip_binary(&[
                ("install_profile.json", install_profile.as_bytes()),
                ("version.json", version_json.as_bytes()),
                (
                    "maven/net/neoforged/tool/1.0/tool-1.0.jar",
                    tool_jar.as_slice(),
                ),
                (
                    "maven/net/neoforged/neoforge/21.1.72/unix_args.txt",
                    b"-p libraries/net/neoforged/neoforge/21.1.72/neoforge.jar\n",
                ),
                (
                    "maven/net/neoforged/neoforge/21.1.72/win_args.txt",
                    b"-p libraries/net/neoforged/neoforge/21.1.72/neoforge.jar\r\n",
                ),
            ]);
            vec![
                (
                    "/maven-metadata.xml".to_owned(),
                    metadata.as_bytes().to_vec(),
                ),
                (
                    "/net/neoforged/neoforge/21.1.72/neoforge-21.1.72-installer.jar".to_owned(),
                    installer_jar,
                ),
            ]
        })
        .await;

        let fake_java = write_script(
            &dir.join("fake-java.sh"),
            &format!(
                "#!/bin/sh\necho \"$@\" >> '{}'\nmkdir -p \"$(dirname \"$5\")\"\nprintf 'neoforge-server-jar' > \"$5\"\n",
                log_file.display()
            ),
        );
        let client = http::client().unwrap();
        let (events, _receiver) = unbounded_channel();
        let installer = NeoForgeInstaller::new(&client, &paths, &events)
            .with_endpoints(Endpoints::under(&server.url));

        let profile = installer
            .install_server("1.21.1", "21.1.72", &fake_java)
            .await
            .unwrap();
        assert_eq!(
            profile.launch,
            kiri_meta::profile::ServerLaunchSpec::ArgsFile {
                unix: Some("net/neoforged/neoforge/21.1.72/unix_args.txt".to_owned()),
                windows: Some("net/neoforged/neoforge/21.1.72/win_args.txt".to_owned()),
            }
        );
        assert!(
            paths
                .neoforge_server_marker("1.21.1", "21.1.72")
                .unwrap()
                .is_file()
        );
        assert!(
            !paths
                .loader_profile(LoaderKind::NeoForge, "1.21.1", "21.1.72")
                .unwrap()
                .exists()
        );

        installer
            .install_server("1.21.1", "21.1.72", &fake_java)
            .await
            .unwrap();
        assert_eq!(fs::read_to_string(&log_file).unwrap().lines().count(), 1);
    }
}

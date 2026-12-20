use std::{fs, path::PathBuf};

use crate::common::{Server, drain, fresh_dir};
use kiri_core::{Error, install::runtime::RuntimeInstaller, paths::Paths};
use kiri_meta::rules::Environment;
use kiri_net::{event::Event, http};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use tokio::sync::mpsc::unbounded_channel;

const COMPONENT: &str = "java-runtime-delta";
const JAVA: &str = "java binary";
const MODULES: &str = "modules image";

const LINUX: Environment = environment("linux", "x86_64");
const MAC_ARM: Environment = environment("osx", "arm64");
const WINDOWS: Environment = environment("windows", "x86_64");

const fn environment(os: &'static str, arch: &'static str) -> Environment<'static> {
    Environment {
        os,
        arch,
        features: &[],
    }
}

fn sha1_hex(contents: impl AsRef<[u8]>) -> String {
    hex::encode(Sha1::digest(contents))
}

fn file_entry(url: &str, body: &str, executable: bool) -> Value {
    json!({
        "type": "file",
        "executable": executable,
        "downloads": {
            "raw": { "sha1": sha1_hex(body), "size": body.len(), "url": format!("{url}/objects/{}", sha1_hex(body)) },
        },
    })
}

fn object_route(body: &str) -> (String, Vec<u8>) {
    (
        format!("/objects/{}", sha1_hex(body)),
        body.as_bytes().to_vec(),
    )
}

struct Fixture {
    server: Server,
}

impl Fixture {
    async fn new(platform: &str, files: impl FnOnce(&str) -> Value) -> Self {
        let server = Server::routes(|url| {
            let manifest = json!({ "files": files(url) }).to_string();
            let index = json!({
                platform: {
                    COMPONENT: [{ "manifest": {
                        "sha1": sha1_hex(&manifest),
                        "size": manifest.len(),
                        "url": format!("{url}/manifest.json"),
                    }}],
                    "minecraft-java-exe": [],
                },
            })
            .to_string();

            vec![
                ("/index.json".to_owned(), index.into_bytes()),
                ("/manifest.json".to_owned(), manifest.into_bytes()),
                object_route(JAVA),
                object_route(MODULES),
            ]
        })
        .await;

        Self { server }
    }

    async fn linux(files: impl FnOnce(&str) -> Value) -> Self {
        Self::new("linux", files).await
    }

    async fn install(
        &self,
        paths: &Paths,
        environment: Environment<'static>,
        component: &str,
    ) -> kiri_core::Result<PathBuf> {
        let (events, _receiver) = unbounded_channel();
        self.install_reporting(paths, environment, component, &events)
            .await
    }

    async fn install_reporting(
        &self,
        paths: &Paths,
        environment: Environment<'static>,
        component: &str,
        events: &kiri_net::event::EventSender,
    ) -> kiri_core::Result<PathBuf> {
        let client = http::client().unwrap();
        let index_url = format!("{}/index.json", self.server.url);
        RuntimeInstaller::new(&client, paths, events)
            .with_index_url(&index_url)
            .with_environment(environment)
            .install(component)
            .await
    }
}

fn standard_files(url: &str) -> Value {
    json!({
        "bin": { "type": "directory" },
        "bin/java": file_entry(url, JAVA, true),
        "lib": { "type": "directory" },
        "lib/modules": file_entry(url, MODULES, false),
    })
}

#[tokio::test]
async fn downloads_the_files_and_returns_the_java_executable() {
    let fixture = Fixture::linux(standard_files).await;
    let paths = Paths::new(fresh_dir("runtime-install"));

    let java = fixture.install(&paths, LINUX, COMPONENT).await.unwrap();

    assert_eq!(java, paths.runtime(COMPONENT).join("bin/java"));
    assert_eq!(fs::read_to_string(&java).unwrap(), JAVA);
    assert_eq!(
        fs::read_to_string(paths.runtime(COMPONENT).join("lib/modules")).unwrap(),
        MODULES
    );
}

#[tokio::test]
async fn creates_empty_directories() {
    let fixture = Fixture::linux(|url| {
        let mut files = standard_files(url);
        files["lib/empty"] = json!({ "type": "directory" });
        files
    })
    .await;
    let paths = Paths::new(fresh_dir("runtime-empty-directory"));

    fixture.install(&paths, LINUX, COMPONENT).await.unwrap();

    assert!(paths.runtime(COMPONENT).join("lib/empty").is_dir());
}

#[tokio::test]
async fn a_second_install_downloads_nothing() {
    let fixture = Fixture::linux(standard_files).await;
    let paths = Paths::new(fresh_dir("runtime-idempotent"));
    let (events, mut receiver) = unbounded_channel();
    fixture
        .install_reporting(&paths, LINUX, COMPONENT, &events)
        .await
        .unwrap();
    let first_run = drain(&mut receiver);

    fixture
        .install_reporting(&paths, LINUX, COMPONENT, &events)
        .await
        .unwrap();
    let second_run = drain(&mut receiver);

    assert!(
        first_run
            .iter()
            .any(|event| matches!(event, Event::FileDownloaded))
    );
    assert!(
        !second_run
            .iter()
            .any(|event| matches!(event, Event::FileDownloaded))
    );
    assert_eq!(
        second_run
            .iter()
            .filter(|event| matches!(event, Event::FileSkipped { .. }))
            .count(),
        2
    );
}

#[tokio::test]
async fn repairs_a_corrupted_file() {
    let fixture = Fixture::linux(standard_files).await;
    let paths = Paths::new(fresh_dir("runtime-repair"));
    fixture.install(&paths, LINUX, COMPONENT).await.unwrap();
    let modules = paths.runtime(COMPONENT).join("lib/modules");
    fs::write(&modules, "corrupted!!!").unwrap();

    fixture.install(&paths, LINUX, COMPONENT).await.unwrap();

    assert_eq!(fs::read_to_string(&modules).unwrap(), MODULES);
}

#[tokio::test]
async fn finds_the_java_inside_a_mac_bundle() {
    let fixture = Fixture::new("mac-os-arm64", |url| {
        json!({
            "jre.bundle/Contents/Home/bin/java": file_entry(url, JAVA, true),
            "jre.bundle/Contents/Home/lib/modules": file_entry(url, MODULES, false),
        })
    })
    .await;
    let paths = Paths::new(fresh_dir("runtime-mac"));

    let java = fixture.install(&paths, MAC_ARM, COMPONENT).await.unwrap();

    assert_eq!(
        java,
        paths
            .runtime(COMPONENT)
            .join("jre.bundle/Contents/Home/bin/java")
    );
    assert!(java.exists());
}

#[tokio::test]
async fn finds_java_exe_on_windows() {
    let fixture = Fixture::new("windows-x64", |url| {
        json!({
            "bin/java.exe": file_entry(url, JAVA, true),
            "bin/javaw.exe": file_entry(url, MODULES, true),
        })
    })
    .await;
    let paths = Paths::new(fresh_dir("runtime-windows"));

    let java = fixture.install(&paths, WINDOWS, COMPONENT).await;

    assert_eq!(java.unwrap(), paths.runtime(COMPONENT).join("bin/java.exe"));
}

#[tokio::test]
async fn a_platform_without_runtimes_is_unavailable() {
    let fixture = Fixture::linux(standard_files).await;
    let paths = Paths::new(fresh_dir("runtime-unsupported-platform"));

    let error = fixture
        .install(&paths, environment("linux", "arm64"), COMPONENT)
        .await
        .unwrap_err();

    assert!(matches!(
        &error,
        Error::RuntimeUnavailable { component, os: "linux", arch: "arm64" } if component == COMPONENT
    ));
    assert_eq!(
        error.to_string(),
        "no Java runtime java-runtime-delta for linux arm64"
    );
}

#[tokio::test]
async fn a_component_the_platform_lacks_is_unavailable() {
    let fixture = Fixture::linux(standard_files).await;
    let paths = Paths::new(fresh_dir("runtime-unknown-component"));

    let missing = fixture.install(&paths, LINUX, "jre-legacy").await;
    let without_releases = fixture.install(&paths, LINUX, "minecraft-java-exe").await;

    assert!(matches!(missing, Err(Error::RuntimeUnavailable { .. })));
    assert!(matches!(
        without_releases,
        Err(Error::RuntimeUnavailable { .. })
    ));
}

#[tokio::test]
async fn a_manifest_without_java_is_not_found() {
    let fixture =
        Fixture::linux(|url| json!({ "lib/modules": file_entry(url, MODULES, false) })).await;
    let paths = Paths::new(fresh_dir("runtime-no-java"));

    let error = fixture.install(&paths, LINUX, COMPONENT).await.unwrap_err();

    assert!(matches!(
        error,
        Error::NotFound {
            what: "java executable",
            ..
        }
    ));
    assert!(!paths.runtime(COMPONENT).join("lib/modules").exists());
}

#[tokio::test]
async fn a_path_that_escapes_the_runtime_directory_is_rejected() {
    let fixture = Fixture::linux(|url| {
        json!({
            "bin/java": file_entry(url, JAVA, true),
            "../escaped": file_entry(url, MODULES, false),
        })
    })
    .await;
    let paths = Paths::new(fresh_dir("runtime-escape"));

    let error = fixture.install(&paths, LINUX, COMPONENT).await.unwrap_err();

    assert!(matches!(&error, Error::InvalidRuntimePath { path } if path == "../escaped"));
    assert!(
        !paths
            .runtime(COMPONENT)
            .parent()
            .unwrap()
            .join("escaped")
            .exists()
    );
}

#[tokio::test]
async fn an_empty_or_backslash_path_in_the_runtime_manifest_is_rejected() {
    for bad in ["", "lib\\modules"] {
        let bad_path = bad.to_owned();
        let fixture = Fixture::linux(|url| {
            let mut files = standard_files(url);
            files[bad_path.as_str()] = file_entry(url, MODULES, false);
            files
        })
        .await;
        let paths = Paths::new(fresh_dir(if bad.is_empty() {
            "runtime-empty-path"
        } else {
            "runtime-backslash-path"
        }));

        let error = fixture.install(&paths, LINUX, COMPONENT).await.unwrap_err();

        assert!(matches!(&error, Error::InvalidRuntimePath { path } if path == bad));
    }
}

#[cfg(unix)]
mod unix {
    use std::{fs, os::unix::fs::PermissionsExt, path::Path};

    use super::*;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[tokio::test]
    async fn marks_executable_files_only() {
        let fixture = Fixture::linux(standard_files).await;
        let paths = Paths::new(fresh_dir("runtime-executable"));

        fixture.install(&paths, LINUX, COMPONENT).await.unwrap();

        let root = paths.runtime(COMPONENT);
        assert_eq!(mode(&root.join("bin/java")) & 0o111, 0o111);
        assert_eq!(mode(&root.join("lib/modules")) & 0o111, 0);
    }

    #[tokio::test]
    async fn executable_files_stay_executable_after_a_repair() {
        let fixture = Fixture::linux(standard_files).await;
        let paths = Paths::new(fresh_dir("runtime-executable-repair"));
        fixture.install(&paths, LINUX, COMPONENT).await.unwrap();
        let java = paths.runtime(COMPONENT).join("bin/java");
        fs::write(&java, "corrupted").unwrap();

        fixture.install(&paths, LINUX, COMPONENT).await.unwrap();

        assert_eq!(fs::read_to_string(&java).unwrap(), JAVA);
        assert_eq!(mode(&java) & 0o111, 0o111);
    }

    fn files_with_link(url: &str, target: &str) -> Value {
        let mut files = standard_files(url);
        files["lib/modules.link"] = json!({ "type": "link", "target": target });
        files
    }

    #[tokio::test]
    async fn creates_relative_symlinks() {
        let fixture = Fixture::linux(|url| files_with_link(url, "modules")).await;
        let paths = Paths::new(fresh_dir("runtime-link"));

        fixture.install(&paths, LINUX, COMPONENT).await.unwrap();

        let link = paths.runtime(COMPONENT).join("lib/modules.link");
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("modules"));
        assert_eq!(fs::read_to_string(&link).unwrap(), MODULES);
    }

    #[tokio::test]
    async fn keeps_a_correct_symlink_and_replaces_a_wrong_one() {
        let fixture = Fixture::linux(|url| files_with_link(url, "modules")).await;
        let paths = Paths::new(fresh_dir("runtime-link-replace"));
        fixture.install(&paths, LINUX, COMPONENT).await.unwrap();
        let link = paths.runtime(COMPONENT).join("lib/modules.link");
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("elsewhere", &link).unwrap();

        fixture.install(&paths, LINUX, COMPONENT).await.unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("modules"));

        fixture.install(&paths, LINUX, COMPONENT).await.unwrap();
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("modules"));
    }

    #[tokio::test]
    async fn rejects_symlinks_that_escape_the_runtime_directory() {
        for bad_target in ["../../etc/passwd", "/etc/passwd"] {
            let fixture = Fixture::linux(|url| files_with_link(url, bad_target)).await;
            let paths = Paths::new(fresh_dir(if bad_target.starts_with('/') {
                "runtime-link-absolute"
            } else {
                "runtime-link-escape"
            }));

            let error = fixture.install(&paths, LINUX, COMPONENT).await.unwrap_err();

            assert!(matches!(&error, Error::InvalidRuntimePath { path } if path == bad_target));
            assert!(!paths.runtime(COMPONENT).join("lib/modules.link").exists());
        }
    }

    #[tokio::test]
    async fn allows_relative_symlinks_with_parent_segments_inside_the_runtime_directory() {
        let fixture = Fixture::linux(|url| {
            let mut files = standard_files(url);
            files["lib/sub/modules.link"] = json!({ "type": "link", "target": "../modules" });
            files
        })
        .await;
        let paths = Paths::new(fresh_dir("runtime-link-inside"));

        fixture.install(&paths, LINUX, COMPONENT).await.unwrap();

        let link = paths.runtime(COMPONENT).join("lib/sub/modules.link");
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("../modules"));
        assert_eq!(fs::read_to_string(&link).unwrap(), MODULES);
    }
}

#[tokio::test]
async fn find_installed_uses_cached_manifest_when_available() {
    let fixture = Fixture::linux(standard_files).await;
    let paths = Paths::new(fresh_dir("runtime-find-manifest"));
    let installed = fixture.install(&paths, LINUX, COMPONENT).await.unwrap();
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();

    let found = RuntimeInstaller::new(&client, &paths, &events)
        .with_environment(LINUX)
        .find_installed(COMPONENT)
        .unwrap();

    assert_eq!(found, Some(installed));
}

#[test]
fn find_installed_falls_back_to_conventional_paths_without_manifest_cache() {
    let paths = Paths::new(fresh_dir("runtime-find-fallback"));
    let linux_java = paths.runtime(COMPONENT).join("bin/java");
    fs::create_dir_all(linux_java.parent().unwrap()).unwrap();
    fs::write(&linux_java, JAVA).unwrap();
    let mac_java = paths
        .runtime("mac-component")
        .join("jre.bundle/Contents/Home/bin/java");
    fs::create_dir_all(mac_java.parent().unwrap()).unwrap();
    fs::write(&mac_java, JAVA).unwrap();
    let client = http::client().unwrap();
    let (events, _receiver) = unbounded_channel();

    let found_linux = RuntimeInstaller::new(&client, &paths, &events)
        .with_environment(LINUX)
        .find_installed(COMPONENT)
        .unwrap();
    let found_mac = RuntimeInstaller::new(&client, &paths, &events)
        .with_environment(MAC_ARM)
        .find_installed("mac-component")
        .unwrap();
    let missing = RuntimeInstaller::new(&client, &paths, &events)
        .with_environment(LINUX)
        .find_installed("absent-component")
        .unwrap();

    assert_eq!(found_linux, Some(linux_java));
    assert_eq!(found_mac, Some(mac_java));
    assert_eq!(missing, None);
}

use std::path::Path;

use kiri_meta::{
    libraries,
    rules::Environment,
    side::Side,
    version::{Library, Version},
};
use serde_json::{Value, json};

const LINUX: Environment = Environment {
    os: "linux",
    arch: "x86_64",
    features: &[],
};

fn artifact(path: &str) -> Value {
    json!({ "path": path, "sha1": "0", "size": 1, "url": format!("https://example.invalid/{path}") })
}

fn library(value: Value) -> Library {
    serde_json::from_value(value).unwrap()
}

fn version(libraries: &[Value]) -> Version {
    serde_json::from_value(json!({
        "id": "test",
        "type": "release",
        "mainClass": "Main",
        "assetIndex": { "id": "1", "sha1": "0", "size": 1, "url": "u", "totalSize": 1 },
        "assets": "1",
        "downloads": { "client": { "sha1": "0", "size": 1, "url": "u" } },
        "libraries": libraries,
    }))
    .unwrap()
}

fn native_library(classifier: &str) -> Library {
    library(json!({
        "name": "org.lwjgl:lwjgl-platform:1",
        "downloads": { "classifiers": {
            "natives-linux": artifact("linux.jar"),
            "natives-windows-64": artifact("windows-64.jar"),
            "natives-windows-32": artifact("windows-32.jar"),
        }},
        "natives": { "linux": "natives-linux", "windows": classifier },
    }))
}

#[test]
fn applicable_drops_libraries_whose_rules_do_not_allow_this_environment() {
    let version = version(&[
        json!({ "name": "a:always:1" }),
        json!({ "name": "b:linux-only:1", "rules": [{ "action": "allow", "os": { "name": "linux" } }] }),
        json!({ "name": "c:mac-only:1", "rules": [{ "action": "allow", "os": { "name": "osx" } }] }),
    ]);

    let names: Vec<_> = libraries::applicable(&version, &LINUX)
        .map(|library| library.name.as_str())
        .collect();

    assert_eq!(names, ["a:always:1", "b:linux-only:1"]);
}

#[test]
fn native_artifact_is_the_classifier_for_this_os() {
    let library = native_library("natives-windows-${arch}");
    let artifact = libraries::native_artifact(&library, &LINUX).unwrap();

    assert_eq!(artifact.path, "linux.jar");
}

#[test]
fn native_artifact_fills_in_the_address_width() {
    let library = native_library("natives-windows-${arch}");
    let windows = Environment {
        os: "windows",
        ..LINUX
    };
    let windows_32_bit = Environment {
        arch: "x86",
        ..windows
    };

    assert_eq!(
        libraries::native_artifact(&library, &windows).unwrap().path,
        "windows-64.jar"
    );
    assert_eq!(
        libraries::native_artifact(&library, &windows_32_bit)
            .unwrap()
            .path,
        "windows-32.jar"
    );
}

#[test]
fn native_artifact_is_missing_for_an_os_without_natives() {
    let library = native_library("natives-windows-${arch}");
    let mac = Environment { os: "osx", ..LINUX };

    assert!(libraries::native_artifact(&library, &mac).is_none());
}

#[test]
fn native_artifact_is_missing_without_downloads() {
    let library = library(json!({ "name": "a:b:1", "natives": { "linux": "natives-linux" } }));

    assert!(libraries::native_artifact(&library, &LINUX).is_none());
}

#[test]
fn artifacts_are_the_main_jar_followed_by_the_native_jar() {
    let library = library(json!({
        "name": "a:b:1",
        "downloads": {
            "artifact": artifact("main.jar"),
            "classifiers": { "natives-linux": artifact("linux.jar") },
        },
        "natives": { "linux": "natives-linux" },
    }));

    let paths: Vec<_> = libraries::artifacts(&library, &LINUX)
        .map(|artifact| artifact.path.as_str())
        .collect();

    assert_eq!(paths, ["main.jar", "linux.jar"]);
}

#[test]
fn artifacts_of_a_library_without_downloads_are_empty() {
    let library = library(json!({ "name": "a:b:1" }));

    assert_eq!(libraries::artifacts(&library, &LINUX).count(), 0);
}

#[test]
fn main_artifact_ignores_the_native_classifiers() {
    let library = library(json!({
        "name": "a:b:1",
        "downloads": {
            "artifact": artifact("main.jar"),
            "classifiers": { "natives-linux": artifact("linux.jar") },
        },
        "natives": { "linux": "natives-linux" },
    }));

    assert_eq!(libraries::main_artifact(&library).unwrap().path, "main.jar");
}

#[test]
fn main_artifact_is_missing_for_a_natives_only_library() {
    assert!(libraries::main_artifact(&native_library("natives-windows-${arch}")).is_none());
    assert!(libraries::main_artifact(&library(json!({ "name": "a:b:1" }))).is_none());
}

#[test]
fn applicable_skips_clientreq_false() {
    let version = version(&[
        json!({ "name": "a:server-only:1", "clientreq": false }),
        json!({ "name": "b:client:1", "clientreq": true }),
        json!({ "name": "c:default:1" }),
    ]);

    let names: Vec<_> = libraries::applicable(&version, &LINUX)
        .map(|library| library.name.as_str())
        .collect();

    assert_eq!(names, ["b:client:1", "c:default:1"]);
}

#[test]
fn resolve_main_handles_url_only_and_local_only_libraries() {
    let libraries_dir = Path::new("/data/kiri/libraries");
    let fabric_lib = library(json!({
        "name": "org.ow2.asm:asm:9.7.1",
        "url": "http://files.minecraftforge.net/maven/",
        "sha1": "abc",
        "size": 10
    }));
    let resolved = libraries::resolve_main(&fabric_lib, libraries_dir)
        .unwrap()
        .unwrap();
    assert_eq!(
        resolved.path,
        libraries_dir.join("org/ow2/asm/asm/9.7.1/asm-9.7.1.jar")
    );
    let download = resolved.download.unwrap();
    assert_eq!(
        download.url,
        "https://maven.minecraftforge.net/org/ow2/asm/asm/9.7.1/asm-9.7.1.jar"
    );
    assert_eq!(download.sha1, Some("abc"));
    assert_eq!(download.size, Some(10));

    let local_only = library(json!({
        "name": "net.minecraftforge:forge:1.20.1-47.3.0:client",
        "downloads": {
            "artifact": {
                "path": "net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-client.jar",
                "url": "",
                "sha1": "abc",
                "size": 10
            }
        }
    }));
    let resolved = libraries::resolve_main(&local_only, libraries_dir)
        .unwrap()
        .unwrap();
    assert!(resolved.download.is_none());
    assert_eq!(
        resolved.path,
        libraries_dir.join("net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-client.jar")
    );
}

#[test]
fn classpath_deduplicates_by_group_artifact_classifier_keeping_first() {
    let libraries_dir = Path::new("/data/kiri/libraries");
    let version = version(&[
        json!({ "name": "org.ow2.asm:asm:9.7.1", "url": "https://maven.fabricmc.net/" }),
        json!({ "name": "org.ow2.asm:asm:9.3", "downloads": { "artifact": artifact("org/ow2/asm/asm/9.3/asm-9.3.jar") } }),
        json!({ "name": "net.minecraftforge:forge:1.20.1-47.3.0:universal", "url": "https://maven.minecraftforge.net/" }),
        json!({ "name": "net.minecraftforge:forge:1.20.1-47.3.0:client", "url": "https://maven.minecraftforge.net/" }),
    ]);

    let entries = libraries::classpath(&version.libraries, &LINUX, libraries_dir);
    assert_eq!(
        entries,
        [
            libraries_dir.join("org/ow2/asm/asm/9.7.1/asm-9.7.1.jar"),
            libraries_dir
                .join("net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-universal.jar"),
            libraries_dir
                .join("net/minecraftforge/forge/1.20.1-47.3.0/forge-1.20.1-47.3.0-client.jar"),
        ]
    );
}

#[test]
fn server_side_filters_serverreq_and_skips_natives() {
    let libraries_dir = Path::new("/data/kiri/libraries");
    let version = version(&[
        json!({ "name": "a:client-only:1", "serverreq": false }),
        json!({ "name": "b:server-only:1", "clientreq": false, "serverreq": true }),
        json!({
            "name": "c:with-native:1",
            "downloads": {
                "artifact": artifact("main.jar"),
                "classifiers": { "natives-linux": artifact("linux.jar") },
            },
            "natives": { "linux": "natives-linux" },
        }),
    ]);

    let downloads = libraries::resolve_downloads_for_side(
        &version.libraries,
        &LINUX,
        libraries_dir,
        Side::Server,
    )
    .unwrap();
    let paths: Vec<_> = downloads
        .into_iter()
        .map(|download| download.path)
        .collect();
    assert_eq!(
        paths,
        [
            libraries_dir.join("b/server-only/1/server-only-1.jar"),
            libraries_dir.join("main.jar"),
        ]
    );

    let classpath =
        libraries::classpath_for_side(&version.libraries, &LINUX, libraries_dir, Side::Server);
    assert_eq!(
        classpath,
        [
            libraries_dir.join("b/server-only/1/server-only-1.jar"),
            libraries_dir.join("main.jar"),
        ]
    );
}

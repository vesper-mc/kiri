mod common;

#[path = "dedicated_server/eula.rs"]
mod eula;
#[path = "dedicated_server/log.rs"]
mod log;
#[path = "dedicated_server/properties.rs"]
mod properties;

use std::{collections::BTreeMap, path::PathBuf};

use kiri_core::{
    dedicated_server::{ServerLaunch, ensure_loader_supported},
    instance::{Instance, InstanceId},
    launch::{LaunchCommand, LaunchOptions},
    paths::Paths,
};
use kiri_meta::{
    loader::LoaderKind, profile::VersionProfile, rules::Environment, side::Side, version::Version,
};
use serde_json::json;

const LINUX: Environment = Environment {
    os: "linux",
    arch: "x86_64",
    features: &[],
};

fn version() -> Version {
    let file = format!(
        "{}/../meta/tests/fixtures/1.20.1.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
}

fn server() -> Instance {
    Instance {
        id: InstanceId::parse("server").unwrap(),
        side: Side::Server,
        ..Instance::new("server", "1.20.1")
    }
}

fn command(
    instance: &Instance,
    loader_profile: Option<&VersionProfile>,
    options: &LaunchOptions,
) -> LaunchCommand {
    ServerLaunch {
        version: &version(),
        loader_profile,
        instance,
        paths: &Paths::new("/data"),
        environment: &LINUX,
        java_executable: &PathBuf::from("/java"),
        options,
    }
    .command()
}

#[cfg(unix)]
#[test]
fn a_vanilla_server_runs_its_jar_without_a_window() {
    let command = command(&server(), None, &LaunchOptions::default());

    assert_eq!(command.executable, PathBuf::from("/java"));
    assert_eq!(
        command.arguments,
        [
            "-DbundlerRepoDir=/data/versions/1.20.1/server",
            "-jar",
            "/data/versions/1.20.1/1.20.1-server.jar",
            "nogui",
        ]
    );
    assert_eq!(
        command.working_directory,
        PathBuf::from("/data/instances/server/.minecraft")
    );
}

#[cfg(unix)]
#[test]
fn a_modded_server_runs_the_main_class_of_its_loader() {
    let profile: VersionProfile = serde_json::from_value(json!({
        "id": "fabric",
        "mainClass": "KnotServer",
        "arguments": { "jvm": ["-XX:-Loader"] },
        "libraries": [
            { "name": "org.ow2.asm:asm:9.7", "url": "https://maven.fabricmc.net/" },
            { "name": "net.fabricmc:loader:0.16.9", "url": "https://maven.fabricmc.net/" }
        ]
    }))
    .unwrap();

    let command = command(&server(), Some(&profile), &LaunchOptions::default());

    assert_eq!(
        command.arguments,
        [
            "-DbundlerRepoDir=/data/versions/1.20.1/server",
            "-XX:-Loader",
            "-Dfabric.gameJarPath=/data/versions/1.20.1/1.20.1-server.jar",
            "-Dloader.gameJarPath=/data/versions/1.20.1/1.20.1-server.jar",
            "-cp",
            "/data/libraries/org/ow2/asm/asm/9.7/asm-9.7.jar:/data/libraries/net/fabricmc/loader/0.16.9/loader-0.16.9.jar",
            "KnotServer",
            "nogui",
        ]
    );
}

#[test]
fn settings_of_the_instance_come_before_those_of_the_launch() {
    let instance = Instance {
        max_memory_mib: Some(2048),
        jvm_args: vec!["-Da=1".to_owned()],
        env: BTreeMap::from([("A".to_owned(), "1".to_owned())]),
        wrapper_command: vec!["nice".to_owned()],
        ..server()
    };
    let options = LaunchOptions {
        jvm_args: vec!["-Da=2".to_owned()],
        env: BTreeMap::from([("A".to_owned(), "2".to_owned())]),
        ..LaunchOptions::default()
    };

    let command = command(&instance, None, &options);

    assert_eq!(command.executable, PathBuf::from("nice"));
    assert_eq!(
        command.arguments[..4],
        ["/java", "-Xmx2048M", "-Da=1", "-Da=2"]
    );
    assert_eq!(command.env["A"], "2");
}

#[test]
fn only_fabric_and_quilt_servers_are_supported() {
    assert!(ensure_loader_supported(LoaderKind::Fabric).is_ok());
    assert!(ensure_loader_supported(LoaderKind::Quilt).is_ok());
    assert!(ensure_loader_supported(LoaderKind::Forge).is_err());
    assert!(ensure_loader_supported(LoaderKind::NeoForge).is_err());
}

mod common;

#[path = "dedicated_server/eula.rs"]
mod eula;
#[path = "dedicated_server/log.rs"]
mod log;
#[path = "dedicated_server/properties.rs"]
mod properties;

use std::{collections::BTreeMap, fs, path::PathBuf};

use common::fresh_dir;
use kiri_core::{
    dedicated_server::{ServerLaunch, ServerTarget, ensure_side_supported, parse_argfile},
    instance::{Instance, InstanceId},
    launch::{LaunchCommand, LaunchOptions},
    paths::Paths,
};
use kiri_meta::{
    loader::LoaderKind,
    profile::{ServerLaunchSpec, ServerProfile, VersionProfile},
    rules::Environment,
    side::Side,
    version::Version,
};
use serde_json::json;

const LINUX: Environment = Environment {
    os: "linux",
    arch: "x86_64",
    features: &[],
};

const WINDOWS: Environment = Environment {
    os: "windows",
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
    target: ServerTarget<'_>,
    options: &LaunchOptions,
) -> LaunchCommand {
    command_with(instance, target, &Paths::new("/data"), &LINUX, options)
}

fn command_with(
    instance: &Instance,
    target: ServerTarget<'_>,
    paths: &Paths,
    environment: &Environment<'_>,
    options: &LaunchOptions,
) -> LaunchCommand {
    ServerLaunch {
        version: &version(),
        target,
        instance,
        paths,
        environment,
        java_executable: &PathBuf::from("/java"),
        options,
    }
    .command()
    .unwrap()
}

#[cfg(unix)]
#[test]
fn a_vanilla_server_runs_its_jar_without_a_window() {
    let command = command(&server(), ServerTarget::Vanilla, &LaunchOptions::default());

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

    let command = command(
        &server(),
        ServerTarget::Loader(&profile),
        &LaunchOptions::default(),
    );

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
fn a_bundled_jar_server_sets_bundler_repo_dir_and_runs_jar() {
    let profile = ServerProfile {
        id: "paper-1.20.1-100".to_owned(),
        java_version: None,
        launch: ServerLaunchSpec::BundledJar {
            jar: "loaders/paper/1.20.1/100/paper.jar".to_owned(),
            bundle_dir: "loaders/paper/1.20.1/100/bundle".to_owned(),
        },
        files: Vec::new(),
    };

    let command = command(
        &server(),
        ServerTarget::Profile(&profile),
        &LaunchOptions::default(),
    );

    assert_eq!(
        command.arguments,
        [
            "-DbundlerRepoDir=/data/loaders/paper/1.20.1/100/bundle",
            "-jar",
            "/data/loaders/paper/1.20.1/100/paper.jar",
            "nogui",
        ]
    );
}

#[test]
fn a_shim_jar_server_sets_library_directory_and_runs_shim() {
    let profile = ServerProfile {
        id: "1.20.1-forge-49.0.1".to_owned(),
        java_version: None,
        launch: ServerLaunchSpec::ShimJar {
            library: "net/minecraftforge/forge/1.20.1-49.0.1/forge-1.20.1-49.0.1-shim.jar"
                .to_owned(),
        },
        files: Vec::new(),
    };

    let command = command(
        &server(),
        ServerTarget::Profile(&profile),
        &LaunchOptions::default(),
    );

    assert_eq!(
        command.arguments,
        [
            "-DlibraryDirectory=/data/libraries",
            "-jar",
            "/data/libraries/net/minecraftforge/forge/1.20.1-49.0.1/forge-1.20.1-49.0.1-shim.jar",
            "nogui",
        ]
    );
}

#[test]
fn parse_argfile_handles_comments_quotes_and_windows_backslashes() {
    let parsed = parse_argfile(
        "# comment line\n-DlibraryDirectory=libraries\n-p 'libraries\\\\a\\\\b.jar;libraries\\\\c\\\\d.jar'\n\"-Dprop=with spaces\"\nC:\\unquoted\\path.jar\n",
    );
    assert_eq!(
        parsed,
        [
            "-DlibraryDirectory=libraries",
            "-p",
            "libraries\\a\\b.jar;libraries\\c\\d.jar",
            "-Dprop=with spaces",
            "C:\\unquoted\\path.jar",
        ]
    );
}

#[test]
fn an_args_file_server_rewrites_unix_and_windows_library_paths() {
    let dir = fresh_dir("dedicated-server-argfile");
    let paths = Paths::new(&dir);
    let unix_rel = "net/neoforged/neoforge/21.1.72/unix_args.txt";
    let win_rel = "net/neoforged/neoforge/21.1.72/win_args.txt";
    let unix_file = paths.libraries().join(unix_rel);
    let win_file = paths.libraries().join(win_rel);
    fs::create_dir_all(unix_file.parent().unwrap()).unwrap();
    fs::write(
        &unix_file,
        "# unix args\n-DlibraryDirectory=libraries\n-DlegacyClassPath=libraries/a.jar:libraries/b.jar\n-p\nlibraries/c.jar:/abs/d.jar\n-cp\nlibraries\ncpw.mods.bootstraplauncher.BootstrapLauncher\n--launchTarget\nforgeserver\n",
    )
    .unwrap();
    fs::write(
        &win_file,
        "# win args\r\n-DlibraryDirectory=libraries\r\n-DlegacyClassPath=libraries\\a.jar;C:\\abs\\b.jar\r\n-p libraries\\c.jar;libraries\\d.jar\r\n",
    )
    .unwrap();

    let profile = ServerProfile {
        id: "neoforge-21.1.72".to_owned(),
        java_version: None,
        launch: ServerLaunchSpec::ArgsFile {
            unix: Some(unix_rel.to_owned()),
            windows: Some(win_rel.to_owned()),
        },
        files: Vec::new(),
    };
    let libs = paths.libraries().to_string_lossy().into_owned();

    let unix_cmd = command_with(
        &server(),
        ServerTarget::Profile(&profile),
        &paths,
        &LINUX,
        &LaunchOptions::default(),
    );
    assert_eq!(
        unix_cmd.arguments,
        [
            format!("-DlibraryDirectory={libs}"),
            format!("-DlegacyClassPath={libs}/a.jar:{libs}/b.jar"),
            "-p".to_owned(),
            format!("{libs}/c.jar:/abs/d.jar"),
            "-cp".to_owned(),
            libs.clone(),
            "cpw.mods.bootstraplauncher.BootstrapLauncher".to_owned(),
            "--launchTarget".to_owned(),
            "forgeserver".to_owned(),
            "nogui".to_owned(),
        ]
    );

    let win_cmd = command_with(
        &server(),
        ServerTarget::Profile(&profile),
        &paths,
        &WINDOWS,
        &LaunchOptions::default(),
    );
    let win_libs = libs.trim_end_matches(['/', '\\']);
    assert_eq!(
        win_cmd.arguments,
        [
            format!("-DlibraryDirectory={libs}"),
            format!("-DlegacyClassPath={win_libs}\\a.jar;C:\\abs\\b.jar"),
            "-p".to_owned(),
            format!("{win_libs}\\c.jar;{win_libs}\\d.jar"),
            "nogui".to_owned(),
        ]
    );
}

#[test]
fn a_classpath_server_joins_libraries_and_optional_server_jar() {
    let profile = ServerProfile {
        id: "1.12.2-forge-14.23.5.2847".to_owned(),
        java_version: None,
        launch: ServerLaunchSpec::Classpath {
            main_class: "net.minecraft.launchwrapper.Launch".to_owned(),
            libraries: vec![
                "net/minecraftforge/forge/1.12.2/forge.jar".to_owned(),
                "net/minecraftforge/forge/1.12.2/forge.jar".to_owned(),
                "com/google/guava/guava/21.0/guava-21.0.jar".to_owned(),
            ],
            include_server_jar: true,
        },
        files: Vec::new(),
    };

    let command = command(
        &server(),
        ServerTarget::Profile(&profile),
        &LaunchOptions::default(),
    );

    assert_eq!(
        command.arguments,
        [
            "-cp",
            "/data/libraries/net/minecraftforge/forge/1.12.2/forge.jar:/data/libraries/com/google/guava/guava/21.0/guava-21.0.jar:/data/versions/1.20.1/1.20.1-server.jar",
            "net.minecraft.launchwrapper.Launch",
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

    let command = command(&instance, ServerTarget::Vanilla, &options);

    assert_eq!(command.executable, PathBuf::from("nice"));
    assert_eq!(
        command.arguments[..4],
        ["/java", "-Xmx2048M", "-Da=1", "-Da=2"]
    );
    assert_eq!(command.env["A"], "2");
}

#[test]
fn ensure_side_supported_allows_all_server_loaders_and_rejects_paper_client() {
    for kind in [
        LoaderKind::Fabric,
        LoaderKind::Forge,
        LoaderKind::Quilt,
        LoaderKind::NeoForge,
    ] {
        assert!(ensure_side_supported(kind, Side::Client).is_ok());
        assert!(ensure_side_supported(kind, Side::Server).is_ok());
    }

    assert!(ensure_side_supported(LoaderKind::Paper, Side::Server).is_ok());
    assert!(ensure_side_supported(LoaderKind::Paper, Side::Client).is_err());
}

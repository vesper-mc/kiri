use std::path::PathBuf;

mod common;

use common::id;
use kiri_core::{Error, paths::Paths};
use kiri_meta::{loader::LoaderKind, side::Side};

#[test]
fn layout() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.version_dir("1.20.1"),
        PathBuf::from("/data/kiri/versions/1.20.1")
    );
    assert_eq!(
        paths.instance_dir(&id("main")),
        PathBuf::from("/data/kiri/instances/main")
    );
}

#[test]
fn options_and_servers_live_in_the_game_directory() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.instance_options(&id("main")),
        PathBuf::from("/data/kiri/instances/main/.minecraft/options.txt")
    );
    assert_eq!(
        paths.instance_servers(&id("main")),
        PathBuf::from("/data/kiri/instances/main/.minecraft/servers.dat")
    );
    assert_eq!(
        paths.default_options(),
        PathBuf::from("/data/kiri/options.txt")
    );
}

#[test]
fn mod_files_are_stored_once_for_every_instance() {
    assert_eq!(
        Paths::new("/data/kiri").store(),
        PathBuf::from("/data/kiri/store")
    );
}

#[test]
fn the_name_of_a_removed_instance_is_kept_beside_its_world_backups() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.removed_instance_json(&id("main")),
        PathBuf::from("/data/kiri/backups/worlds/main/removed.json")
    );
}

#[test]
fn version_files_live_in_the_version_directory() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.version_json("1.20.1"),
        PathBuf::from("/data/kiri/versions/1.20.1/1.20.1.json")
    );
    assert_eq!(
        paths.version_jar("1.20.1"),
        PathBuf::from("/data/kiri/versions/1.20.1/1.20.1.jar")
    );
    assert_eq!(
        paths.natives("1.20.1"),
        PathBuf::from("/data/kiri/versions/1.20.1/natives")
    );
}

#[test]
fn libraries_live_in_one_directory_keeping_the_maven_path() {
    assert_eq!(
        Paths::new("/data/kiri").libraries(),
        PathBuf::from("/data/kiri/libraries")
    );
}

#[test]
fn library_keeps_the_maven_path() {
    assert_eq!(
        Paths::new("/data/kiri").library("com/mojang/brigadier/1.1.8/brigadier-1.1.8.jar"),
        PathBuf::from("/data/kiri/libraries/com/mojang/brigadier/1.1.8/brigadier-1.1.8.jar")
    );
}

#[test]
fn runtime_files_live_in_runtimes_and_cache() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.runtime("java-runtime-delta"),
        PathBuf::from("/data/kiri/runtimes/java-runtime-delta")
    );
    assert_eq!(
        paths.runtime_lock("java-runtime-delta"),
        PathBuf::from("/data/kiri/runtimes/.running.java-runtime-delta")
    );
    assert_eq!(
        paths.runtime_index_cache(),
        PathBuf::from("/data/kiri/cache/java_runtime_index.json")
    );
    assert_eq!(
        paths.runtime_manifest("java-runtime-delta"),
        PathBuf::from("/data/kiri/cache/runtime_java-runtime-delta.json")
    );
}

#[test]
fn asset_files_live_below_assets() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.asset_index("5"),
        PathBuf::from("/data/kiri/assets/indexes/5.json")
    );
    assert_eq!(
        paths.asset_object("bd", "bdf48ef6b5d0d23bbb02e17d04865216179f510a"),
        PathBuf::from("/data/kiri/assets/objects/bd/bdf48ef6b5d0d23bbb02e17d04865216179f510a")
    );
    assert_eq!(
        paths.legacy_assets("legacy"),
        PathBuf::from("/data/kiri/assets/virtual/legacy")
    );
    assert_eq!(paths.assets(), PathBuf::from("/data/kiri/assets"));
}

#[test]
fn shell_history_is_a_file_in_the_data_directory() {
    assert_eq!(
        Paths::new("/data/kiri").shell_history(),
        PathBuf::from("/data/kiri/history")
    );
}

#[test]
fn instance_files_live_in_the_instance_directory() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.instance_running_lock(&id("main")),
        PathBuf::from("/data/kiri/instances/.running.main")
    );
    assert_eq!(
        paths.instance_json(&id("main")),
        PathBuf::from("/data/kiri/instances/main/instance.json")
    );
    assert_eq!(
        paths.instance_game_dir(&id("main")),
        PathBuf::from("/data/kiri/instances/main/.minecraft")
    );
}

#[test]
fn clients_have_a_directory_and_a_lock_beside_the_game_directory() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.instance_clients_dir(&id("main")),
        PathBuf::from("/data/kiri/instances/main/clients")
    );
    assert_eq!(
        paths.instance_client_dir(&id("main"), "Alice").unwrap(),
        PathBuf::from("/data/kiri/instances/main/clients/Alice")
    );
    assert_eq!(
        paths.instance_client_lock(&id("main"), "Alice").unwrap(),
        PathBuf::from("/data/kiri/instances/main/clients/Alice.lock")
    );
    assert!(paths.instance_client_dir(&id("main"), "../Alice").is_err());
}

#[test]
fn server_files_live_in_the_version_and_game_directories() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.server_jar("1.20.1"),
        PathBuf::from("/data/kiri/versions/1.20.1/1.20.1-server.jar")
    );
    assert_eq!(
        paths.server_bundle("1.20.1"),
        PathBuf::from("/data/kiri/versions/1.20.1/server")
    );
    assert_eq!(
        paths.instance_server_properties(&id("main")),
        PathBuf::from("/data/kiri/instances/main/.minecraft/server.properties")
    );
}

#[test]
fn account_and_login_files_live_in_the_data_directory() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(paths.accounts_file(), PathBuf::from("/data/kiri/.accounts"));
    assert_eq!(paths.login_file(), PathBuf::from("/data/kiri/login.json"));
}

#[test]
fn theme_paths_live_in_the_data_directory() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(paths.themes(), PathBuf::from("/data/kiri/themes"));
    assert_eq!(paths.theme_file(), PathBuf::from("/data/kiri/theme.json"));
    assert_eq!(paths.config_file(), PathBuf::from("/data/kiri/config.json"));
}

#[test]
fn the_headless_agent_lives_in_the_data_directory() {
    assert_eq!(
        Paths::new("/data/kiri").headless_agent(),
        PathBuf::from("/data/kiri/headless.jar")
    );
}

#[test]
fn run_files_and_last_logs_live_under_runs() {
    let paths = Paths::new("/data/kiri");
    let run_id = kiri_core::running::RunId::parse("run-1").unwrap();
    assert_eq!(paths.runs(), PathBuf::from("/data/kiri/runs"));
    assert_eq!(
        paths.run_json(&run_id),
        PathBuf::from("/data/kiri/runs/run-1.json")
    );
    assert_eq!(
        paths.run_lock(&run_id),
        PathBuf::from("/data/kiri/runs/run-1.lock")
    );
    assert_eq!(
        paths.run_log(&run_id),
        PathBuf::from("/data/kiri/runs/run-1.log")
    );
    assert_eq!(
        paths.last_run_logs_dir(&id("main")),
        PathBuf::from("/data/kiri/runs/last/main")
    );
    assert_eq!(
        paths.last_run_log(&id("main"), None).unwrap(),
        PathBuf::from("/data/kiri/runs/last/main/output.log")
    );
    assert_eq!(
        paths.last_run_log(&id("main"), Some("Alice")).unwrap(),
        PathBuf::from("/data/kiri/runs/last/main/clients/Alice.log")
    );
    assert!(matches!(
        paths.last_run_log(&id("main"), Some("../Alice")),
        Err(Error::UnsafePath(_))
    ));
}

#[test]
fn loader_and_forge_paths_delegate_to_loader_paths() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(paths.root(), PathBuf::from("/data/kiri"));
    assert_eq!(
        paths
            .loader_profile(LoaderKind::Fabric, "1.20.1", "0.16.9")
            .unwrap(),
        PathBuf::from("/data/kiri/loaders/fabric/1.20.1/0.16.9.json")
    );
    assert_eq!(
        paths
            .loader_profile(LoaderKind::Forge, "1.20.1", "47.3.0")
            .unwrap(),
        PathBuf::from("/data/kiri/loaders/forge/1.20.1/47.3.0/version.json")
    );
    assert_eq!(
        paths.forge_installer("1.20.1", "47.3.0").unwrap(),
        PathBuf::from("/data/kiri/loaders/forge/1.20.1/47.3.0/installer.jar")
    );
    assert_eq!(
        paths.forge_data_dir("1.20.1", "47.3.0").unwrap(),
        PathBuf::from("/data/kiri/loaders/forge/1.20.1/47.3.0/data")
    );
    assert_eq!(
        paths.forge_marker("1.20.1", "47.3.0").unwrap(),
        PathBuf::from("/data/kiri/loaders/forge/1.20.1/47.3.0/.installed")
    );
}

#[test]
fn safe_library_rejects_escapes() {
    let paths = Paths::new("/data/kiri");
    assert!(matches!(
        paths.safe_library("../escape.jar"),
        Err(Error::UnsafePath(_))
    ));
}

#[test]
fn instance_mods_paths_live_in_instance_directory() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.instance_mods_dir(&id("main")),
        PathBuf::from("/data/kiri/instances/main/.minecraft/mods")
    );
    assert_eq!(
        paths.instance_mods_json(&id("main")),
        PathBuf::from("/data/kiri/instances/main/mods.json")
    );
}

#[test]
fn backup_and_saves_paths_follow_layout_and_validate_world_segment() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.instance_saves_dir(&id("main")),
        PathBuf::from("/data/kiri/instances/main/.minecraft/saves")
    );
    assert_eq!(
        paths.instance_worlds_dir(&id("main"), Side::Client),
        PathBuf::from("/data/kiri/instances/main/.minecraft/saves")
    );
    assert_eq!(
        paths.instance_worlds_dir(&id("main"), Side::Server),
        PathBuf::from("/data/kiri/instances/main/.minecraft")
    );
    assert_eq!(paths.backups(), PathBuf::from("/data/kiri/backups"));
    assert_eq!(
        paths.world_backups_root(),
        PathBuf::from("/data/kiri/backups/worlds")
    );
    assert_eq!(
        paths.instance_world_backups_dir(&id("main")),
        PathBuf::from("/data/kiri/backups/worlds/main")
    );
    assert_eq!(
        paths.world_backups_dir(&id("main"), "New World").unwrap(),
        PathBuf::from("/data/kiri/backups/worlds/main/New World")
    );
    assert_eq!(
        paths.config_backups_dir(),
        PathBuf::from("/data/kiri/backups/configs")
    );
    assert!(matches!(
        paths.world_backups_dir(&id("main"), "../escape"),
        Err(Error::UnsafePath(_))
    ));
}

#[test]
fn default_location_uses_kiri_data_dir_and_ignores_empty_value() {
    if std::env::var_os("KIRI_TEST_DEFAULT_LOCATION").is_some() {
        let paths = Paths::default_location().unwrap();
        println!("KIRI_DEFAULT_LOCATION={}", paths.root().display());
        return;
    }

    let probe = |value: Option<&str>| {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "default_location_uses_kiri_data_dir_and_ignores_empty_value",
                "--nocapture",
            ])
            .env("KIRI_TEST_DEFAULT_LOCATION", "1");
        match value {
            Some(dir) => command.env("KIRI_DATA_DIR", dir),
            None => command.env_remove("KIRI_DATA_DIR"),
        };

        let output = command.output().unwrap();
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        stdout
            .lines()
            .find_map(|line| line.strip_prefix("KIRI_DEFAULT_LOCATION="))
            .unwrap()
            .to_owned()
    };

    let custom = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("custom-kiri-dir");
    let custom_text = custom.to_str().unwrap();
    assert_eq!(probe(Some(custom_text)), custom_text);

    let unset = probe(None);
    assert!(!unset.is_empty());
    assert_eq!(probe(Some("")), unset);
}

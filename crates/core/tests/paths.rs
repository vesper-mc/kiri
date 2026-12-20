use std::path::PathBuf;

use kiri_core::{
    Error,
    loader::LoaderKind,
    paths::{self, Paths},
};

#[test]
fn layout() {
    let paths = Paths::new("/data/kiri");
    assert_eq!(
        paths.version_dir("1.20.1"),
        PathBuf::from("/data/kiri/versions/1.20.1")
    );
    assert_eq!(
        paths.instance_dir("main"),
        PathBuf::from("/data/kiri/instances/main")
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
        paths.instance_json("main"),
        PathBuf::from("/data/kiri/instances/main/instance.json")
    );
    assert_eq!(
        paths.instance_game_dir("main"),
        PathBuf::from("/data/kiri/instances/main/.minecraft")
    );
    assert_eq!(
        paths.instance_resources("main"),
        PathBuf::from("/data/kiri/instances/main/.minecraft/resources")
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
fn loader_and_forge_paths_live_under_loaders() {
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
fn safe_join_and_safe_paths_reject_escapes() {
    let paths = Paths::new("/data/kiri");
    for bad in ["", "../x", "a/../b", "/abs", "a\\b"] {
        assert!(matches!(
            paths::safe_join(paths.root(), bad),
            Err(Error::UnsafePath { .. })
        ));
    }

    assert!(matches!(
        paths.safe_library("../escape.jar"),
        Err(Error::UnsafePath { .. })
    ));
    assert!(matches!(
        paths.loader_profile(LoaderKind::Fabric, "../1.20.1", "0.16.9"),
        Err(Error::UnsafePath { .. })
    ));
    assert!(matches!(
        paths.loader_profile(LoaderKind::Forge, "1.20.1", ".hidden"),
        Err(Error::UnsafePath { .. })
    ));
}

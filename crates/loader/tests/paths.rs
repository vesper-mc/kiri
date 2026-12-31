use std::path::PathBuf;

use kiri_loader::{Error, LoaderPaths};
use kiri_meta::{loader::LoaderKind, side::Side};

#[test]
fn loader_and_forge_paths_live_under_loaders() {
    let paths = LoaderPaths::new("/data/kiri");
    assert_eq!(paths.root(), PathBuf::from("/data/kiri"));
    assert_eq!(paths.cache(), PathBuf::from("/data/kiri/cache"));
    assert_eq!(paths.libraries(), PathBuf::from("/data/kiri/libraries"));
    assert_eq!(
        paths.version_jar("1.20.1"),
        PathBuf::from("/data/kiri/versions/1.20.1/1.20.1.jar")
    );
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
        paths
            .loader_profile(LoaderKind::Quilt, "1.21.1", "0.27.1")
            .unwrap(),
        PathBuf::from("/data/kiri/loaders/quilt/1.21.1/0.27.1.json")
    );
    assert_eq!(
        paths
            .loader_profile(LoaderKind::NeoForge, "1.21.1", "21.1.72")
            .unwrap(),
        PathBuf::from("/data/kiri/loaders/neoforge/1.21.1/21.1.72/version.json")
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
    assert_eq!(
        paths.neoforge_installer("1.21.1", "21.1.72").unwrap(),
        PathBuf::from("/data/kiri/loaders/neoforge/1.21.1/21.1.72/installer.jar")
    );
    assert_eq!(
        paths.neoforge_data_dir("1.21.1", "21.1.72").unwrap(),
        PathBuf::from("/data/kiri/loaders/neoforge/1.21.1/21.1.72/data")
    );
    assert_eq!(
        paths.neoforge_marker("1.21.1", "21.1.72").unwrap(),
        PathBuf::from("/data/kiri/loaders/neoforge/1.21.1/21.1.72/.installed")
    );
}

#[test]
fn safe_paths_reject_escapes() {
    let paths = LoaderPaths::new("/data/kiri");
    assert!(matches!(
        paths.safe_library("../escape.jar"),
        Err(Error::UnsafePath(_))
    ));
    assert!(matches!(
        paths.loader_profile(LoaderKind::Fabric, "../1.20.1", "0.16.9"),
        Err(Error::UnsafePath(_))
    ));
    assert!(matches!(
        paths.loader_profile(LoaderKind::Forge, "1.20.1", ".hidden"),
        Err(Error::UnsafePath(_))
    ));
    assert!(matches!(
        paths.loader_profile(LoaderKind::Quilt, "../1.21.1", "0.27.1"),
        Err(Error::UnsafePath(_))
    ));
    assert!(matches!(
        paths.loader_profile(LoaderKind::NeoForge, "1.21.1", ".hidden"),
        Err(Error::UnsafePath(_))
    ));
}

#[test]
fn the_server_profile_lies_beside_the_client_profile() {
    let paths = LoaderPaths::new("/data/kiri");
    let profile = |side| {
        paths
            .side_profile(side, LoaderKind::Fabric, "1.20.1", "0.16.9")
            .unwrap()
    };

    assert_eq!(
        profile(Side::Client),
        paths
            .loader_profile(LoaderKind::Fabric, "1.20.1", "0.16.9")
            .unwrap()
    );
    assert_eq!(
        profile(Side::Server),
        PathBuf::from("/data/kiri/loaders/fabric/1.20.1/0.16.9-server.json")
    );
    assert_eq!(
        paths
            .server_profile(LoaderKind::Forge, "1.20.1", "47.3.0")
            .unwrap(),
        PathBuf::from("/data/kiri/loaders/forge/1.20.1/47.3.0/server.json")
    );
    assert_eq!(
        paths
            .server_profile(LoaderKind::NeoForge, "1.21.1", "21.1.72")
            .unwrap(),
        PathBuf::from("/data/kiri/loaders/neoforge/1.21.1/21.1.72/server.json")
    );
    assert_eq!(
        paths
            .server_profile(LoaderKind::Paper, "1.21.4", "123")
            .unwrap(),
        PathBuf::from("/data/kiri/loaders/paper/1.21.4/123/server.json")
    );
    assert_eq!(
        paths.server_jar("1.21.4"),
        PathBuf::from("/data/kiri/versions/1.21.4/1.21.4-server.jar")
    );
    assert_eq!(
        paths.forge_server_marker("1.20.1", "47.3.0").unwrap(),
        PathBuf::from("/data/kiri/loaders/forge/1.20.1/47.3.0/.installed-server")
    );
    assert_eq!(
        paths.neoforge_server_marker("1.21.1", "21.1.72").unwrap(),
        PathBuf::from("/data/kiri/loaders/neoforge/1.21.1/21.1.72/.installed-server")
    );
    assert_eq!(
        paths.paper_jar("1.21.4", "123").unwrap(),
        PathBuf::from("/data/kiri/loaders/paper/1.21.4/123/paper.jar")
    );
    assert_eq!(
        paths.paper_bundle("1.21.4", "123").unwrap(),
        PathBuf::from("/data/kiri/loaders/paper/1.21.4/123/bundle")
    );
}

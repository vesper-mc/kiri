use std::{io, path::Path};

use kiri_meta::loader::LoaderKind;
use kiri_mods::Error;

#[test]
fn formats_error_messages() {
    let io_error = Error::io(
        Path::new("/tmp/mods.json"),
        io::Error::from(io::ErrorKind::PermissionDenied),
    );
    assert!(io_error.to_string().contains("/tmp/mods.json"));

    let vanilla = Error::VanillaInstance {
        instance: "main".to_owned(),
    };
    assert!(vanilla.to_string().contains("main"));

    let incompatible = Error::NoCompatibleVersion {
        slug: "sodium".to_owned(),
        game_version: "1.20.1".to_owned(),
        loader: LoaderKind::Forge,
    };
    assert!(incompatible.to_string().contains("sodium"));
    assert!(incompatible.to_string().contains("1.20.1"));
    assert!(incompatible.to_string().contains("forge"));
}

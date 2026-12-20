use std::io;

use kiri_loader::Error;

#[test]
fn io_keeps_the_path_and_source() {
    let error = Error::io("a/b", io::Error::from(io::ErrorKind::NotFound));
    assert!(error.to_string().contains("a/b"));
}

#[test]
fn installer_and_processor_errors_name_loader() {
    let installer = Error::Installer {
        loader: "NeoForge",
        detail: "missing version.json".to_owned(),
    };
    assert_eq!(
        installer.to_string(),
        "invalid NeoForge installer: missing version.json"
    );

    let processor = Error::Processor {
        loader: "Forge",
        processor: "net.minecraftforge:tool:1.0".to_owned(),
        detail: "exit 1".to_owned(),
    };
    assert_eq!(
        processor.to_string(),
        "Forge processor net.minecraftforge:tool:1.0 failed: exit 1"
    );
}

use std::fs;

use kiri_core::{
    Error,
    launch::headless::{ensure_supported, install_agent},
};
use kiri_meta::version::Version;

use crate::common::fresh_dir;

fn version_with_library(name: &str) -> Version {
    serde_json::from_value(serde_json::json!({
        "id": "26.3",
        "type": "release",
        "mainClass": "net.minecraft.client.main.Main",
        "assets": "5",
        "assetIndex": { "id": "5", "totalSize": 0, "sha1": "", "size": 0, "url": "" },
        "downloads": { "client": { "sha1": "", "size": 0, "url": "" } },
        "libraries": [{ "name": name }]
    }))
    .unwrap()
}

#[test]
fn versions_that_use_sdl_are_supported() {
    assert!(ensure_supported(&version_with_library("org.lwjgl:lwjgl-sdl:3.4.3")).is_ok());
}

#[test]
fn versions_that_use_glfw_are_not_supported() {
    let error = ensure_supported(&version_with_library("org.lwjgl:lwjgl-glfw:3.3.3")).unwrap_err();

    assert!(matches!(&error, Error::HeadlessUnsupported { version } if version == "26.3"));
}

#[test]
fn installs_the_agent_as_a_jar_and_replaces_an_outdated_one() {
    let file = fresh_dir("headless-agent").join("headless.jar");

    install_agent(&file).unwrap();
    let installed = fs::read(&file).unwrap();
    fs::write(&file, "outdated").unwrap();
    install_agent(&file).unwrap();

    assert!(installed.starts_with(b"PK"));
    assert_eq!(fs::read(&file).unwrap(), installed);
}

#[test]
fn leaves_an_up_to_date_agent_untouched() {
    let file = fresh_dir("headless-agent-current").join("headless.jar");
    install_agent(&file).unwrap();
    let modified = fs::metadata(&file).unwrap().modified().unwrap();

    install_agent(&file).unwrap();

    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), modified);
}

use std::fs;

use crate::common::fresh_dir;
use kiri_core::{Error, install::assets, paths::Paths};
use kiri_meta::assets::AssetIndex;

const HASH: &str = "bdf48ef6b5d0d23bbb02e17d04865216179f510a";

fn index(json: &str) -> AssetIndex {
    serde_json::from_str(json).unwrap()
}

#[test]
fn downloads_point_at_the_resources_server_and_the_object_store() {
    let paths = Paths::new("/data/kiri");
    let index = index(&format!(
        r#"{{"objects": {{"icons/icon.png": {{"hash": "{HASH}", "size": 3665}}}}}}"#
    ));

    let downloads = assets::downloads(&index, &paths, "https://resources.example").unwrap();

    assert_eq!(downloads.len(), 1);
    assert_eq!(
        downloads[0].url,
        format!("https://resources.example/bd/{HASH}")
    );
    assert_eq!(downloads[0].path, paths.asset_object("bd", HASH));
    assert_eq!(downloads[0].sha1, Some(HASH));
    assert_eq!(downloads[0].size, Some(3665));
}

#[test]
fn a_hash_too_short_for_a_prefix_is_an_error() {
    let index = index(r#"{"objects": {"a": {"hash": "b", "size": 1}}}"#);
    let error = assets::downloads(&index, &Paths::new("/data/kiri"), "https://x").unwrap_err();

    assert!(matches!(error, Error::InvalidAssetHash { hash } if hash == "b"));
}

#[test]
fn a_non_hex_asset_hash_is_an_error() {
    let index = index(r#"{"objects": {"a": {"hash": "../../evil", "size": 1}}}"#);
    let error = assets::downloads(&index, &Paths::new("/data/kiri"), "https://x").unwrap_err();

    assert!(matches!(error, Error::InvalidAssetHash { hash } if hash == "../../evil"));
}

#[test]
fn lay_out_by_name_makes_each_object_readable_under_its_name() {
    let paths = Paths::new(fresh_dir("assets-by-name"));
    let object = paths.asset_object("bd", HASH);
    fs::create_dir_all(object.parent().unwrap()).unwrap();
    fs::write(&object, "icon").unwrap();
    let index = index(&format!(
        r#"{{"objects": {{"icons/icon.png": {{"hash": "{HASH}", "size": 4}}}}, "virtual": true}}"#
    ));

    assets::lay_out_by_name(&index, &paths, &paths.legacy_assets("legacy")).unwrap();
    assets::lay_out_by_name(&index, &paths, &paths.legacy_assets("legacy")).unwrap();

    assert_eq!(
        fs::read_to_string(paths.legacy_assets("legacy").join("icons/icon.png")).unwrap(),
        "icon"
    );
}

#[test]
fn lay_out_by_name_fails_when_an_object_is_missing() {
    let paths = Paths::new(fresh_dir("assets-by-name-missing"));
    let index = index(&format!(
        r#"{{"objects": {{"icon.png": {{"hash": "{HASH}", "size": 4}}}}}}"#
    ));

    let error =
        assets::lay_out_by_name(&index, &paths, &paths.legacy_assets("legacy")).unwrap_err();

    assert!(matches!(error, Error::Io { .. }));
}

#[test]
fn lay_out_by_name_rejects_path_traversal_in_asset_name() {
    let paths = Paths::new(fresh_dir("assets-by-name-traversal"));
    let index = index(&format!(
        r#"{{"objects": {{"../escape.png": {{"hash": "{HASH}", "size": 4}}}}}}"#
    ));

    let error =
        assets::lay_out_by_name(&index, &paths, &paths.legacy_assets("legacy")).unwrap_err();

    assert!(matches!(error, Error::UnsafePath { .. }));
}

#[test]
fn lay_out_by_name_replaces_an_existing_file_of_a_different_size() {
    let paths = Paths::new(fresh_dir("assets-by-name-replace"));
    let object = paths.asset_object("bd", HASH);
    fs::create_dir_all(object.parent().unwrap()).unwrap();
    fs::write(&object, "icon").unwrap();
    let target_dir = paths.legacy_assets("legacy");
    let target = target_dir.join("icons/icon.png");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "stale-content").unwrap();
    let index = index(&format!(
        r#"{{"objects": {{"icons/icon.png": {{"hash": "{HASH}", "size": 4}}}}, "virtual": true}}"#
    ));

    assets::lay_out_by_name(&index, &paths, &target_dir).unwrap();

    assert_eq!(fs::read_to_string(&target).unwrap(), "icon");
}

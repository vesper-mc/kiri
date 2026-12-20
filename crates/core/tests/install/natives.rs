use std::fs;

use crate::common::{fresh_dir, zip_bytes};
use kiri_core::{Error, install::natives};

#[test]
fn extracts_files_into_the_destination() {
    let dir = fresh_dir("natives-extract");
    let jar = dir.join("natives.jar");
    fs::write(
        &jar,
        zip_bytes(&[("liblwjgl.so", "native"), ("linux/x64/libopenal.so", "al")]),
    )
    .unwrap();

    natives::extract(&jar, &dir.join("out"), &[]).unwrap();

    assert_eq!(
        fs::read_to_string(dir.join("out/liblwjgl.so")).unwrap(),
        "native"
    );
    assert_eq!(
        fs::read_to_string(dir.join("out/linux/x64/libopenal.so")).unwrap(),
        "al"
    );
}

#[test]
fn skips_entries_below_an_excluded_prefix() {
    let dir = fresh_dir("natives-exclude");
    let jar = dir.join("natives.jar");
    fs::write(
        &jar,
        zip_bytes(&[
            ("META-INF/MANIFEST.MF", "manifest"),
            ("liblwjgl.so", "native"),
        ]),
    )
    .unwrap();

    natives::extract(&jar, &dir.join("out"), &["META-INF/".to_owned()]).unwrap();

    assert!(!dir.join("out/META-INF").exists());
    assert!(dir.join("out/liblwjgl.so").exists());
}

#[test]
fn ignores_entries_that_escape_the_destination() {
    let dir = fresh_dir("natives-escape");
    let jar = dir.join("natives.jar");
    fs::write(
        &jar,
        zip_bytes(&[("../escaped.so", "evil"), ("ok.so", "fine")]),
    )
    .unwrap();

    natives::extract(&jar, &dir.join("out"), &[]).unwrap();

    assert!(!dir.join("escaped.so").exists());
    assert!(dir.join("out/ok.so").exists());
}

#[test]
fn keeps_an_already_extracted_file_of_the_same_size() {
    let dir = fresh_dir("natives-existing");
    let jar = dir.join("natives.jar");
    fs::write(&jar, zip_bytes(&[("liblwjgl.so", "new!")])).unwrap();
    fs::create_dir_all(dir.join("out")).unwrap();
    fs::write(dir.join("out/liblwjgl.so"), "old!").unwrap();

    natives::extract(&jar, &dir.join("out"), &[]).unwrap();

    assert_eq!(
        fs::read_to_string(dir.join("out/liblwjgl.so")).unwrap(),
        "old!"
    );
}

#[test]
fn replaces_a_file_of_a_different_size() {
    let dir = fresh_dir("natives-replace");
    let jar = dir.join("natives.jar");
    fs::write(&jar, zip_bytes(&[("liblwjgl.so", "new")])).unwrap();
    fs::create_dir_all(dir.join("out")).unwrap();
    fs::write(dir.join("out/liblwjgl.so"), "much older").unwrap();

    natives::extract(&jar, &dir.join("out"), &[]).unwrap();

    assert_eq!(
        fs::read_to_string(dir.join("out/liblwjgl.so")).unwrap(),
        "new"
    );
}

#[test]
fn a_file_that_is_not_a_zip_is_a_zip_error() {
    let dir = fresh_dir("natives-not-zip");
    let jar = dir.join("natives.jar");
    fs::write(&jar, "not a zip").unwrap();

    let error = natives::extract(&jar, &dir.join("out"), &[]).unwrap_err();

    assert!(matches!(error, Error::Zip { .. }));
}

#[test]
fn a_missing_jar_is_an_io_error() {
    let dir = fresh_dir("natives-missing");
    let error = natives::extract(&dir.join("absent.jar"), &dir.join("out"), &[]).unwrap_err();

    assert!(matches!(error, Error::Io { .. }));
}

mod common;

use std::fs;

use kiri_core::{Error, options::Options};

#[test]
fn changing_one_option_keeps_every_other_line() {
    let file = common::fresh_dir("options_set").join("options.txt");
    fs::write(
        &file,
        "version:3465\nfov:0.5\nbroken line\nlastServer:a:25565\n",
    )
    .unwrap();

    let mut options = Options::load(&file).unwrap();
    options.set("fov", "1.0").unwrap();
    options.set("guiScale", "2").unwrap();
    options.save(&file).unwrap();

    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "version:3465\nfov:1.0\nbroken line\nlastServer:a:25565\nguiScale:2\n"
    );
    assert_eq!(
        options.iter().find(|(key, _)| *key == "lastServer"),
        Some(("lastServer", "a:25565"))
    );
}

#[test]
fn missing_options_are_empty() {
    let file = common::fresh_dir("options_missing").join("options.txt");

    assert_eq!(Options::load(&file).unwrap(), Options::default());
}

#[test]
fn options_that_would_break_the_file_are_rejected() {
    let mut options = Options::default();

    [("", "1"), ("a:b", "1"), ("a\nb", "1"), ("a", "1\nb:2")]
        .iter()
        .for_each(|(key, value)| {
            assert!(matches!(
                options.set(key, value),
                Err(Error::InvalidOption { .. })
            ));
        });
    assert_eq!(options, Options::default());
}

use std::fs;

use kiri_core::{Error, dedicated_server::properties::Properties};

use crate::common::fresh_dir;

fn entries(properties: &Properties) -> Vec<(String, String)> {
    properties
        .iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

#[test]
fn comments_are_kept_and_not_listed() {
    let file = fresh_dir("properties-comments").join("server.properties");
    fs::write(
        &file,
        "#Minecraft server properties\n#a=b\nmotd=Hello\nserver-ip=\n",
    )
    .unwrap();

    let mut properties = Properties::load(&file).unwrap();
    properties.set("motd", "Bye").unwrap();
    properties.set("server-port", "25566").unwrap();
    properties.save(&file).unwrap();

    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "#Minecraft server properties\n#a=b\nmotd=Bye\nserver-ip=\nserver-port=25566\n"
    );
    assert_eq!(
        entries(&properties),
        [("motd", "Bye"), ("server-ip", ""), ("server-port", "25566")]
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
    );
}

#[test]
fn escapes_of_the_game_are_read() {
    let file = fresh_dir("properties-escapes").join("server.properties");
    fs::write(
        &file,
        r"level-type=minecraft\:normal
motd=\u00A7aGreen \uD83D\uDE00
broken=\u12",
    )
    .unwrap();

    let values: Vec<String> = Properties::load(&file)
        .unwrap()
        .iter()
        .map(|(_, value)| value)
        .collect();

    assert_eq!(values, ["minecraft:normal", "§aGreen 😀", "u12"]);
}

#[test]
fn every_value_is_read_back_as_it_was_set() {
    let file = fresh_dir("properties-round-trip").join("server.properties");
    for value in [
        "",
        " spaced ",
        r"C:\new",
        "§aGrün 😀",
        "a=b:c#d",
        "two\nlines",
    ] {
        let mut properties = Properties::default();
        properties.set("motd", value).unwrap();
        properties.save(&file).unwrap();

        assert!(fs::read_to_string(&file).unwrap().is_ascii());
        assert_eq!(
            entries(&Properties::load(&file).unwrap()),
            [("motd".to_owned(), value.to_owned())]
        );
    }
}

#[test]
fn a_missing_file_has_no_properties() {
    let file = fresh_dir("properties-missing").join("server.properties");

    assert_eq!(Properties::load(&file).unwrap(), Properties::default());
}

#[test]
fn get_returns_unescaped_values_and_ignores_comments_or_missing_keys() {
    let file = fresh_dir("properties-get").join("server.properties");
    fs::write(
        &file,
        "#level-name=commented\nlevel-name=my\\:world\nempty=\n",
    )
    .unwrap();

    let properties = Properties::load(&file).unwrap();

    assert_eq!(properties.get("level-name").as_deref(), Some("my:world"));
    assert_eq!(properties.get("empty").as_deref(), Some(""));
    assert_eq!(properties.get("missing"), None);
}

#[test]
fn a_name_that_would_break_the_file_is_refused() {
    for key in ["", "a=b", "a b", "#a", "a\nb"] {
        assert!(matches!(
            Properties::default().set(key, "x"),
            Err(Error::InvalidProperty { .. })
        ));
    }
}

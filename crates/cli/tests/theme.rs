#[path = "theme/paint.rs"]
mod paint;
#[path = "theme/palettes.rs"]
mod palettes;

use std::{fs, path::PathBuf};

use kiri_cli::theme::{self, Color, EXAMPLE_FILE_NAME, Theme, ThemeError, ThemeSource};
use kiri_core::paths::Paths;

fn fresh_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn parses_hex_with_or_without_hash_ignoring_case() {
    assert_eq!(
        Color::parse_hex("#cba6f7"),
        Ok(Color::Rgb(0xcb, 0xa6, 0xf7))
    );
    assert_eq!(Color::parse_hex("CBA6F7"), Ok(Color::Rgb(0xcb, 0xa6, 0xf7)));
    assert_eq!(
        Color::Rgb(0xcb, 0xa6, 0xf7).to_hex(),
        Some("#cba6f7".to_owned())
    );
}

#[test]
fn rejects_invalid_hex_colors() {
    for bad in ["", "#fff", "#1234567", "#zzzzzz", "not-a-color"] {
        assert!(Color::parse_hex(bad).is_err(), "expected error for {bad}");
    }
}

#[test]
fn default_theme_uses_yellow_warning_and_red_error() {
    let default = Theme::default();
    assert_eq!(default.name, "default");
    assert_eq!(default.prompt, Color::Default);
    assert_eq!(default.accent, Color::Default);
    assert_eq!(default.text, Color::Default);
    assert_eq!(default.service, Color::Default);
    assert_eq!(default.info, Color::Default);
    assert_eq!(default.warning, Color::Ansi(33));
    assert_eq!(default.muted, Color::Ansi(2));
    assert_eq!(default.error, Color::Ansi(31));
    assert_eq!(default.selection_style(), "\x1b[7m");
}

#[test]
fn color_paint_only_wraps_when_colored() {
    let red = Color::Rgb(0xff, 0x00, 0x00);

    assert_eq!(red.paint("boom", false), "boom");
    assert_eq!(red.paint("boom", true), "\x1b[38;2;255;0;0mboom\x1b[0m");
    assert_eq!(Color::Default.paint("plain", true), "plain");
}

#[test]
fn style_delegates_semantic_colors_and_respects_colored_flag() {
    let theme = Theme {
        prompt: Color::Rgb(1, 2, 3),
        accent: Color::Rgb(4, 5, 6),
        text: Color::Rgb(7, 8, 9),
        muted: Color::Rgb(10, 11, 12),
        service: Color::Rgb(13, 14, 15),
        info: Color::Rgb(16, 17, 18),
        warning: Color::Rgb(19, 20, 21),
        error: Color::Rgb(22, 23, 24),
        ..Theme::default()
    };

    let plain = theme.style(false);
    assert!(!plain.is_colored());
    assert_eq!(plain.prompt("p"), "p");
    assert_eq!(plain.accent("a"), "a");
    assert_eq!(plain.text("t"), "t");
    assert_eq!(plain.muted("m"), "m");
    assert_eq!(plain.service("s"), "s");
    assert_eq!(plain.info("i"), "i");
    assert_eq!(plain.warning("w"), "w");
    assert_eq!(plain.error("e"), "e");

    let colored = theme.style(true);
    assert!(colored.is_colored());
    assert_eq!(colored.prompt("p"), theme.prompt.wrap("p"));
    assert_eq!(colored.accent("a"), theme.accent.wrap("a"));
    assert_eq!(colored.text("t"), theme.text.wrap("t"));
    assert_eq!(colored.muted("m"), theme.muted.wrap("m"));
    assert_eq!(colored.service("s"), theme.service.wrap("s"));
    assert_eq!(colored.info("i"), theme.info.wrap("i"));
    assert_eq!(colored.warning("w"), theme.warning.wrap("w"));
    assert_eq!(colored.error("e"), theme.error.wrap("e"));
}

#[test]
fn from_json_overlays_only_present_fields() {
    let json = br##"{
        "prompt": "#ff0000",
        "service": "#00ff88"
    }"##;
    let parsed = Theme::from_json("custom", json).unwrap();

    assert_eq!(parsed.name, "custom");
    assert_eq!(parsed.prompt, Color::Rgb(0xff, 0x00, 0x00));
    assert_eq!(parsed.service, Color::Rgb(0x00, 0xff, 0x88));
    assert_eq!(parsed.accent, Color::Default);
    assert_eq!(parsed.error, Color::Ansi(31));
}

#[test]
fn from_json_reports_invalid_field_hex() {
    let json = br##"{ "service": "bad" }"##;
    let error = Theme::from_json("broken", json).unwrap_err();

    assert!(error.contains("service"), "{error}");
}

#[test]
fn ensure_example_theme_creates_once_and_does_not_overwrite() {
    let paths = Paths::new(fresh_dir("theme-example"));
    theme::ensure_example_theme(&paths).unwrap();
    let example_path = paths.themes().join(EXAMPLE_FILE_NAME);
    assert!(example_path.is_file());

    let parsed = Theme::from_json("example", &fs::read(&example_path).unwrap()).unwrap();
    assert!(matches!(parsed.prompt, Color::Rgb(_, _, _)));

    fs::write(&example_path, "keep-me").unwrap();
    theme::ensure_example_theme(&paths).unwrap();
    assert_eq!(fs::read_to_string(&example_path).unwrap(), "keep-me");
}

#[test]
fn custom_theme_discovery_ignores_example_and_dotfiles() {
    let paths = Paths::new(fresh_dir("theme-discovery"));
    fs::create_dir_all(paths.themes()).unwrap();
    fs::write(
        paths.themes().join("_example.json"),
        r##"{"prompt":"#112233"}"##,
    )
    .unwrap();
    fs::write(
        paths.themes().join(".hidden.json"),
        r##"{"prompt":"#112233"}"##,
    )
    .unwrap();
    fs::write(paths.themes().join("notes.txt"), "not a theme").unwrap();
    fs::write(
        paths.themes().join("ocean.json"),
        r##"{"prompt":"#00aaff"}"##,
    )
    .unwrap();

    let entries = theme::list(&paths);
    let names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert!(!names.contains(&"_example"));
    assert!(!names.contains(&".hidden"));
    assert!(names.contains(&"ocean"));
    assert_eq!(
        entries
            .iter()
            .find(|entry| entry.name == "ocean")
            .unwrap()
            .source,
        ThemeSource::Custom
    );
}

#[test]
fn custom_theme_overrides_bundled_theme_with_same_name() {
    let paths = Paths::new(fresh_dir("theme-override"));
    fs::create_dir_all(paths.themes()).unwrap();
    fs::write(
        paths.themes().join("nord.json"),
        r##"{"prompt":"#123456"}"##,
    )
    .unwrap();

    let (loaded, source) = theme::load(&paths, "nord").unwrap();
    assert_eq!(source, ThemeSource::Custom);
    assert_eq!(loaded.prompt, Color::Rgb(0x12, 0x34, 0x56));
    assert_eq!(
        theme::list(&paths)
            .iter()
            .filter(|entry| entry.name.eq_ignore_ascii_case("nord"))
            .count(),
        1
    );
}

#[test]
fn save_and_load_active_round_trip_and_fallback_gracefully() {
    let paths = Paths::new(fresh_dir("theme-active"));
    let (initial, warning) = theme::load_active(&paths);
    assert_eq!(initial, Theme::default());
    assert!(warning.is_none());

    theme::save_active(&paths, "tokyo-night").unwrap();
    let (loaded, warning) = theme::load_active(&paths);
    assert_eq!(loaded.name, "tokyo-night");
    assert!(warning.is_none());

    theme::save_active(&paths, "does-not-exist").unwrap();
    let (fallback, warning) = theme::load_active(&paths);
    assert_eq!(fallback, Theme::default());
    assert!(warning.is_some());

    fs::write(paths.theme_file(), "{broken").unwrap();
    let (fallback, warning) = theme::load_active(&paths);
    assert_eq!(fallback, Theme::default());
    assert!(warning.is_some());
}

#[test]
fn load_reports_not_found_for_unknown_theme() {
    let paths = Paths::new(fresh_dir("theme-load-not-found"));

    let error = theme::load(&paths, "nonexistent").unwrap_err();

    assert_eq!(error, ThemeError::NotFound("nonexistent".to_owned()));
}

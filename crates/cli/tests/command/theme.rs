use std::{fs, path::PathBuf};

use kiri_cli::{
    command::{action::ThemeAction, theme as theme_command},
    context::Context,
    theme::{self, Color},
};
use kiri_core::paths::Paths;

fn fresh_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn switching_to_a_bundled_theme_updates_context_and_persists() {
    let paths = Paths::new(fresh_dir("theme-cmd-bundled"));
    let context = Context::new(paths.clone());

    theme_command::execute(&context, ThemeAction::Set("dracula".to_owned())).unwrap();

    assert_eq!(context.theme().current().name, "dracula");
    assert_eq!(theme::load_active(&paths).0.name, "dracula");
}

#[test]
fn switching_to_a_custom_theme_applies_its_colors() {
    let paths = Paths::new(fresh_dir("theme-cmd-custom"));
    fs::create_dir_all(paths.themes()).unwrap();
    fs::write(
        paths.themes().join("mint.json"),
        r##"{"prompt":"#00ff99"}"##,
    )
    .unwrap();
    let context = Context::new(paths);

    theme_command::execute(&context, ThemeAction::Set("mint".to_owned())).unwrap();

    assert_eq!(context.theme().current().name, "mint");
    assert_eq!(
        context.theme().current().prompt,
        Color::Rgb(0x00, 0xff, 0x99)
    );
}

#[test]
fn switching_to_an_unknown_theme_fails_with_similar_suggestions() {
    let paths = Paths::new(fresh_dir("theme-cmd-unknown"));
    let context = Context::new(paths);

    let error = theme_command::execute(&context, ThemeAction::Set("catp".to_owned())).unwrap_err();
    let message = format!("{error:#}");

    assert!(message.contains("theme not found: catp"), "{message}");
    assert!(message.contains("catppuccin-mocha"), "{message}");
}

#[test]
fn list_marks_the_active_theme_and_can_include_color_swatches() {
    let paths = Paths::new(fresh_dir("theme-cmd-list"));
    let context = Context::new(paths);
    theme_command::execute(&context, ThemeAction::Set("nord".to_owned())).unwrap();

    let mut plain = Vec::new();
    theme_command::list(&context, &mut plain, false).unwrap();
    let plain = String::from_utf8(plain).unwrap();
    assert!(plain.contains("* nord"), "{plain}");
    assert!(!plain.contains("\x1b["), "{plain}");

    let mut colored = Vec::new();
    theme_command::list(&context, &mut colored, true).unwrap();
    let colored = String::from_utf8(colored).unwrap();
    let nord = kiri_cli::theme::palettes::find("nord").unwrap();
    assert!(colored.contains(&nord.prompt.wrap("*")), "{colored:?}");
    assert!(colored.contains(&nord.accent.fg()), "{colored:?}");
    assert!(colored.contains(&nord.muted.wrap("bundled")), "{colored:?}");
    assert!(colored.contains("\x1b[38;2;"), "{colored:?}");
}

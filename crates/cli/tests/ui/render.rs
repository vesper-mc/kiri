use std::{collections::BTreeMap, path::PathBuf};

use kiri_cli::{
    theme::palettes,
    ui::render::{render, render_redacted, render_styled},
};
use kiri_core::launch::LaunchCommand;

fn command(executable: &str, arguments: &[&str]) -> LaunchCommand {
    LaunchCommand {
        executable: PathBuf::from(executable),
        arguments: arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
        working_directory: PathBuf::from("/game"),
        env: BTreeMap::new(),
    }
}

#[test]
fn plain_words_are_joined_by_spaces() {
    assert_eq!(
        render(&command(
            "/usr/bin/java",
            &["-Xmx2048M", "-cp", "a.jar:b.jar", "Main"]
        )),
        "/usr/bin/java -Xmx2048M -cp a.jar:b.jar Main"
    );
}

#[test]
fn a_command_without_arguments_is_just_the_executable() {
    assert_eq!(render(&command("java", &[])), "java");
}

#[test]
fn words_with_spaces_are_quoted() {
    assert_eq!(
        render(&command(
            "/opt/my java/bin/java",
            &["--name", "Steve Smith"]
        )),
        "'/opt/my java/bin/java' --name 'Steve Smith'"
    );
}

#[test]
fn an_empty_argument_is_visible() {
    assert_eq!(render(&command("java", &["--xuid", ""])), "java --xuid ''");
}

#[test]
fn a_single_quote_inside_is_escaped() {
    assert_eq!(
        render(&command("java", &["-Dgreeting=it's"])),
        r"java '-Dgreeting=it'\''s'"
    );
}

#[test]
fn shell_metacharacters_are_quoted() {
    assert_eq!(
        render(&command("java", &["$HOME", "a;b", "{}", "*"])),
        "java '$HOME' 'a;b' '{}' '*'"
    );
}

#[test]
fn render_redacted_hides_exact_and_embedded_tokens() {
    let launch = command(
        "java",
        &[
            "--accessToken",
            "super-secret-token",
            "--session",
            "token:super-secret-token:1234",
        ],
    );

    assert_eq!(
        render_redacted(&launch, Some("super-secret-token")),
        "java --accessToken '<hidden>' --session 'token:<hidden>:1234'"
    );
    assert_eq!(render_redacted(&launch, None), render(&launch));
    assert_eq!(render_redacted(&launch, Some("")), render(&launch));
}

#[test]
fn render_prefixes_quoted_env_vars_and_redacts_secrets_in_env() {
    let mut launch = command("gamemoderun", &["java", "-Xmx2G"]);
    launch.env = BTreeMap::from([
        ("DRI_PRIME".to_owned(), "1".to_owned()),
        ("EMPTY".to_owned(), String::new()),
        ("GREETING".to_owned(), "hello world".to_owned()),
        ("SECRET".to_owned(), "token:super-secret".to_owned()),
    ]);

    assert_eq!(
        render(&launch),
        "DRI_PRIME=1 EMPTY='' GREETING='hello world' SECRET=token:super-secret gamemoderun java -Xmx2G"
    );
    assert_eq!(
        render_redacted(&launch, Some("super-secret")),
        "DRI_PRIME=1 EMPTY='' GREETING='hello world' SECRET='token:<hidden>' gamemoderun java -Xmx2G"
    );
}

#[test]
fn render_styled_colors_env_executable_and_arguments() {
    let theme = palettes::find("catppuccin-mocha").unwrap();
    let mut launch = command("gamemoderun", &["java", "-Xmx2G"]);
    launch.env = BTreeMap::from([("DRI_PRIME".to_owned(), "1".to_owned())]);

    assert_eq!(render_styled(&launch, &theme, false), render(&launch));
    let colored = render_styled(&launch, &theme, true);
    assert_eq!(
        colored,
        format!(
            "{} {} {} {}",
            theme.service.wrap("DRI_PRIME=1"),
            theme.accent.wrap("gamemoderun"),
            theme.text.wrap("java"),
            theme.text.wrap("-Xmx2G"),
        )
    );
}

use std::path::PathBuf;

use kiri_cli::ui::render::{render, render_redacted};
use kiri_core::launch::LaunchCommand;

fn command(executable: &str, arguments: &[&str]) -> LaunchCommand {
    LaunchCommand {
        executable: PathBuf::from(executable),
        arguments: arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect(),
        working_directory: PathBuf::from("/game"),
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

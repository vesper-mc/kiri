use std::fs;

use kiri_cli::{
    console::commands::{ConsoleAction, ConsoleCommands, GameFiles},
    shell::completer::Completer,
};
use kiri_core::{
    instance::Instance,
    paths::Paths,
    server::{self, Server},
};

use crate::game_directory;

fn commands(paths: &Paths, instance: &Instance) -> ConsoleCommands {
    ConsoleCommands::new(GameFiles::new(&paths.instance_game_dir(&instance.id)))
}

fn new_instance() -> ConsoleCommands {
    commands(&Paths::new("/nowhere"), &Instance::new("main", "26.4"))
}

fn played_instance(test: &str) -> ConsoleCommands {
    let paths = Paths::new(game_directory(test));
    let instance = Instance::new("main", "26.4");
    let options = paths.instance_options(&instance.id);
    fs::create_dir_all(options.parent().unwrap()).unwrap();
    fs::write(
        options,
        "fov:0.0\nkey_key.attack:key.mouse.left\nkey_key.hotbar.1:key.keyboard.1\n\
         key_zoom.toggle:key.keyboard.z\nkey_key.friends:key.keyboard.unknown\n",
    )
    .unwrap();
    let home = Server {
        name: "Home".to_owned(),
        address: "localhost:25566".to_owned(),
    };
    server::add(&paths.instance_servers(&instance.id), &home).unwrap();
    commands(&paths, &instance)
}

fn suggested(commands: &ConsoleCommands, text: &str) -> Vec<String> {
    commands
        .suggest(text, text.len())
        .items
        .into_iter()
        .map(|item| item.text)
        .collect()
}

#[test]
fn commands_for_the_game_are_sent_even_when_they_look_wrong() {
    let commands = new_instance();

    for line in ["state", "tap jump; state", "tap", "fly", "chat help"] {
        assert_eq!(commands.parse(line), Ok(ConsoleAction::Send), "{line}");
    }
}

#[test]
fn help_and_clear_are_answered_by_kiri() {
    let commands = new_instance();
    let help_path = |line| match commands.parse(line) {
        Ok(ConsoleAction::Help(page)) => page.path,
        other => panic!("not help: {other:?}"),
    };

    assert_eq!(help_path("help"), "");
    assert_eq!(help_path("--help"), "");
    assert_eq!(help_path("help tap"), "tap");
    assert_eq!(help_path("tap --help"), "tap");
    assert_eq!(commands.parse("clear"), Ok(ConsoleAction::Clear));
    assert!(commands.parse("help fly").is_err());
}

#[test]
fn a_message_that_ends_like_a_help_flag_is_still_sent() {
    let commands = new_instance();

    assert_eq!(commands.parse("chat use --help"), Ok(ConsoleAction::Send));
    assert_eq!(
        commands.parse("state; command x -h"),
        Ok(ConsoleAction::Send)
    );
}

#[test]
fn bound_keys_come_from_the_options_of_the_game() {
    let commands = played_instance("cli-console-keys");

    assert_eq!(
        suggested(&commands, "tap "),
        ["attack", "hotbar.1", "zoom.toggle"]
    );
    assert_eq!(suggested(&commands, "press h"), ["hotbar.1"]);
}

#[test]
fn addresses_come_from_the_server_list() {
    let commands = played_instance("cli-console-servers");

    assert_eq!(suggested(&commands, "connect "), ["localhost:25566"]);
}

#[test]
fn an_instance_that_was_never_started_has_no_keys_to_suggest() {
    let completion = new_instance().suggest("tap ", 4);

    assert!(completion.items.is_empty());
    assert_eq!(completion.expected[0].label, "<key>");
}

#[test]
fn wait_suggests_the_events() {
    let commands = new_instance();

    assert_eq!(suggested(&commands, "wait j"), ["joined"]);
    assert_eq!(suggested(&commands, "wait ").len(), 6);
}

#[test]
fn the_last_command_of_a_line_is_completed() {
    let line = "state; wait j";
    let completion = new_instance().suggest(line, line.len());

    assert_eq!(completion.items[0].text, "joined");
    assert_eq!(completion.start, line.len() - 1);
}

#[test]
fn free_text_keeps_its_semicolons() {
    let commands = new_instance();
    let line = "chat a; st";

    assert!(suggested(&commands, line).is_empty());
    assert_eq!(commands.matched(line), line.len());
    assert_eq!(
        commands.parse("type use --help; clear"),
        Ok(ConsoleAction::Send)
    );
}

#[test]
fn a_wrong_word_ends_the_matched_part() {
    let commands = new_instance();

    assert_eq!(commands.matched("state; wait joined 20"), 21);
    assert_eq!(commands.matched("state; wait lunch"), 11);
    assert_eq!(commands.matched("state;"), 6);
}

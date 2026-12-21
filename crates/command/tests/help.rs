mod common;

use common::{manager, source};

fn help(target: &str) -> String {
    manager().help(&source(), target).unwrap()
}

#[test]
fn overview_lists_every_command_with_aligned_descriptions() {
    let overview = manager().overview();
    assert!(overview.starts_with("Commands:\n"));
    assert!(overview.contains("\n  add       Adds two numbers\n"));
    assert!(overview.contains("\n  greet     Greets someone\n"));
    assert!(overview.contains("\n  versions\n"));
    assert!(overview.ends_with("Run \"<command> --help\" for more about a command."));
}

#[test]
fn help_shows_description_usage_and_examples() {
    assert_eq!(
        help("greet"),
        "greet - Greets someone\nUsage:\n  greet\n  greet <name>\nArguments:\n  <name>  Who to greet\nExamples:\n  greet Alpha"
    );
}

#[test]
fn help_lists_subcommands_and_points_to_their_help() {
    assert_eq!(
        help("mode"),
        "mode - Picks a mode\nUsage:\n  mode fast\n  mode slow\nCommands:\n  fast  Runs fast\n  slow  Runs slow\n\nRun \"mode <command> --help\" for more about a command."
    );
}

#[test]
fn help_of_a_nested_node_shows_the_whole_path() {
    assert!(help("mode fast").starts_with("mode fast - Runs fast\nUsage:\n  mode fast"));
}

#[test]
fn help_chains_arguments_into_one_usage() {
    assert_eq!(
        help("add"),
        "add - Adds two numbers\nUsage:\n  add <left> <right>\nArguments:\n  <left>"
    );
}

#[test]
fn optional_children_are_bracketed() {
    assert!(help("tag").contains("\n  tag <kind> [--force]"));
}

#[test]
fn an_unknown_trailing_word_is_reported_before_the_help() {
    assert!(
        help("mode nope")
            .starts_with("Unknown \"nope\", showing the help of mode.\nmode - Picks a mode")
    );
}

#[test]
fn help_of_an_unknown_command_is_an_error() {
    assert_eq!(
        manager().help(&source(), "nope").unwrap_err(),
        "Unknown command at position 0: <--[HERE]"
    );
}

#[test]
fn overview_page_exposes_entries_and_formats_identically() {
    let page = manager().overview_page();

    assert!(page.path.is_empty());
    assert!(page.unknown.is_none());
    assert!(page.usages.is_empty());
    assert!(page.arguments.is_empty());
    assert!(page.commands.iter().any(|entry| {
        entry.name == "add" && entry.description.as_deref() == Some("Adds two numbers")
    }));
    assert_eq!(
        page.footer.as_deref(),
        Some("Run \"<command> --help\" for more about a command.")
    );
    assert_eq!(page.to_string(), manager().overview());
}

#[test]
fn help_page_exposes_structured_fields_and_formats_identically() {
    let page = manager().help_page(&source(), "mode nope").unwrap();

    assert_eq!(page.path, "mode");
    assert_eq!(page.description.as_deref(), Some("Picks a mode"));
    assert_eq!(page.unknown.as_deref(), Some("nope"));
    assert_eq!(page.usages, ["mode fast", "mode slow"]);
    assert_eq!(page.commands.len(), 2);
    assert_eq!(
        page.footer.as_deref(),
        Some("Run \"mode <command> --help\" for more about a command.")
    );
    assert_eq!(page.to_string(), help("mode nope"));
}

#[test]
fn help_and_overview_display_aliases_and_resolve_alias_targets() {
    let manager: kiri_command::CommandManager<(), String> =
        kiri_command::CommandManager::new(vec![
            kiri_command::Command::literal("instance")
                .alias("inst")
                .alias("i")
                .help("Manage instances")
                .then(
                    kiri_command::Command::literal("remove")
                        .alias("rm")
                        .alias("del")
                        .help("Remove one")
                        .executes(|_| Ok(String::new())),
                )
                .then(
                    kiri_command::Command::literal("list")
                        .alias("ls")
                        .help("List all")
                        .executes(|_| Ok(String::new())),
                ),
        ]);

    let overview = manager.overview();
    assert!(overview.contains("  instance, inst, i  Manage instances"));

    let page = manager.help_page(&(), "i").unwrap();
    assert_eq!(page.path, "instance");
    assert_eq!(page.aliases, ["inst", "i"]);
    assert_eq!(page.commands[0].aliases, ["rm", "del"]);
    let rendered = page.to_string();
    assert_eq!(
        rendered,
        "instance - Manage instances\nAliases:\n  inst, i\nUsage:\n  instance remove\n  instance list\nCommands:\n  remove, rm, del  Remove one\n  list, ls         List all\n\nRun \"instance <command> --help\" for more about a command."
    );
}

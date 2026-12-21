mod common;

use common::{manager, source};
use kiri_command::{Command, CommandManager, Suggestion, help_target};

fn run(input: &str) -> Result<String, String> {
    manager().execute(&source(), input)
}

fn texts(input: &str) -> Vec<String> {
    manager()
        .suggest(&source(), input, input.len())
        .items
        .into_iter()
        .map(|item| item.text)
        .collect()
}

#[test]
fn executes_a_literal_with_a_handler() {
    assert_eq!(run("greet").unwrap(), "hello");
}

#[test]
fn executes_with_an_argument() {
    assert_eq!(run("greet Alpha").unwrap(), "hi Alpha");
}

#[test]
fn literals_match_ignoring_case() {
    assert_eq!(run("GREET x").unwrap(), "hi x");
}

#[test]
fn arguments_are_passed_by_name_with_their_type() {
    assert_eq!(run("add 2 40").unwrap(), "42");
}

#[test]
fn surrounding_whitespace_is_ignored() {
    assert_eq!(run("  greet   Alpha  ").unwrap(), "hi Alpha");
}

#[test]
fn an_unknown_command_points_at_the_start() {
    assert_eq!(
        run("nope").unwrap_err(),
        "Unknown command at position 0: <--[HERE]"
    );
}

#[test]
fn empty_input_is_an_unknown_command() {
    assert_eq!(
        run("").unwrap_err(),
        "Unknown command at position 0: <--[HERE]"
    );
}

#[test]
fn a_node_without_handler_is_incomplete() {
    assert_eq!(
        run("add 1").unwrap_err(),
        "Incomplete command at position 5: add 1<--[HERE]"
    );
}

#[test]
fn a_bad_argument_reports_its_own_message() {
    assert_eq!(
        run("add x 1").unwrap_err(),
        "Expected a number, found 'x' at position 5: add x<--[HERE]"
    );
}

#[test]
fn extra_input_is_an_incorrect_argument() {
    assert_eq!(
        run("add 1 2 3").unwrap_err(),
        "Incorrect argument for command at position 8: add 1 2 <--[HERE]"
    );
}

#[test]
fn long_errors_are_cut_with_an_ellipsis() {
    let error = run("greet aaaaaaaaaaaaaaaa b").unwrap_err();
    assert_eq!(
        error,
        "Incorrect argument for command at position 23: ...aaaaaaaaa <--[HERE]"
    );
}

#[test]
fn a_trailing_flag_literal_after_an_argument_runs_its_own_handler() {
    assert_eq!(run("tag a").unwrap(), "a");
    assert_eq!(run("tag a --force").unwrap(), "forced a");
}

#[test]
fn an_exact_literal_wins_over_arguments() {
    assert_eq!(run("mode fast").unwrap(), "fast");
}

#[test]
fn the_context_gives_access_to_the_manager() {
    let help = run("help greet").unwrap();
    assert!(help.starts_with("greet - Greets someone"));
}

#[test]
fn matched_covers_the_parsed_prefix() {
    let manager = manager();
    assert_eq!(manager.matched(&source(), "greet Alpha"), 11);
    assert_eq!(manager.matched(&source(), "greet "), 5);
    assert_eq!(manager.matched(&source(), "add 1 x"), 5);
    assert_eq!(manager.matched(&source(), "nope"), 0);
    assert_eq!(manager.matched(&source(), ""), 0);
}

#[test]
fn matched_counts_bytes_of_multibyte_input() {
    assert_eq!(manager().matched(&source(), "greet ü"), "greet ü".len());
}

#[test]
fn suggests_top_level_literals_sorted() {
    assert_eq!(
        texts(""),
        ["add", "echo", "greet", "help", "mode", "tag", "versions"]
    );
}

#[test]
fn suggestions_are_filtered_by_the_typed_prefix_ignoring_case() {
    assert_eq!(texts("G"), ["greet"]);
    assert_eq!(texts("he"), ["help"]);
}

#[test]
fn literal_suggestions_carry_their_description() {
    let completion = manager().suggest(&source(), "mo", 2);
    assert_eq!(
        completion.items,
        [Suggestion::described("mode", "Picks a mode")]
    );
}

#[test]
fn suggests_children_after_a_complete_literal() {
    assert_eq!(texts("mode "), ["fast", "slow"]);
    assert_eq!(texts("mode s"), ["slow"]);
}

#[test]
fn argument_suggestions_come_from_the_source() {
    assert_eq!(texts("greet "), ["Alpha", "alpine", "beta"]);
    assert_eq!(texts("greet al"), ["Alpha", "alpine"]);
}

#[test]
fn suggestions_are_deduplicated() {
    assert_eq!(texts("tag "), ["a", "b"]);
}

#[test]
fn suggests_next_literals_once_an_argument_is_complete() {
    assert_eq!(texts("tag a "), ["--force"]);
}

#[test]
fn suggests_nothing_after_a_failed_argument() {
    assert!(texts("add x ").is_empty());
}

#[test]
fn the_completion_starts_at_the_word_under_the_cursor() {
    let completion = manager().suggest(&source(), "greet al", 8);
    assert_eq!(completion.start, 6);
    assert_eq!(manager().suggest(&source(), "greet ", 6).start, 6);
    assert_eq!(manager().suggest(&source(), "gr", 2).start, 0);
}

#[test]
fn only_the_input_before_the_cursor_counts() {
    let completion = manager().suggest(&source(), "greet al later", 8);
    assert_eq!(completion.items.len(), 2);
}

#[test]
fn an_open_quote_moves_the_start_to_the_quote() {
    let completion = manager().suggest(&source(), "greet 'al", 9);
    assert_eq!(completion.start, 6);
    assert_eq!(completion.items.len(), 2);
}

#[test]
fn expected_hints_name_arguments_without_items() {
    let completion = manager().suggest(&source(), "add ", 4);
    assert!(completion.items.is_empty());
    assert_eq!(completion.expected.len(), 1);
    assert_eq!(completion.expected[0].label, "<left>");
    assert_eq!(completion.expected[0].description, None);
}

#[test]
fn expected_hints_carry_the_argument_help() {
    let completion = manager().suggest(&source(), "greet zz", 8);
    assert!(completion.items.is_empty());
    assert_eq!(completion.expected[0].label, "<name>");
    assert_eq!(
        completion.expected[0].description.as_deref(),
        Some("Who to greet")
    );
}

#[test]
fn no_expected_hint_when_the_argument_has_matching_items() {
    assert!(
        manager()
            .suggest(&source(), "greet ", 6)
            .expected
            .is_empty()
    );
}

#[test]
fn flags_suggest_the_help_flags() {
    assert_eq!(texts("mode -"), ["--help", "-h"]);
    assert_eq!(texts("tag a --f"), ["--force"]);
}

#[test]
fn greedy_arguments_keep_suggesting_for_the_last_word() {
    assert_eq!(
        manager()
            .suggest(&source(), "help greet ", 11)
            .expected
            .len(),
        1
    );
}

#[test]
fn help_target_finds_the_command_before_a_flag() {
    assert_eq!(help_target("--help"), Some(""));
    assert_eq!(help_target("-h"), Some(""));
    assert_eq!(help_target("instance add --help"), Some("instance add"));
    assert_eq!(help_target("instance -h "), Some("instance"));
}

#[test]
fn help_target_ignores_other_input() {
    assert_eq!(help_target("instance add"), None);
    assert_eq!(help_target("add--help"), None);
    assert_eq!(help_target("a -hx"), None);
}

fn aliased_manager() -> CommandManager<(), String> {
    CommandManager::new(vec![
        Command::literal("instance")
            .alias("inst")
            .alias("i")
            .help("Manage instances")
            .then(
                Command::literal("remove")
                    .alias("rm")
                    .help("Remove one")
                    .executes(|_| Ok("removed".to_owned())),
            )
            .then(
                Command::literal("list")
                    .alias("ls")
                    .help("List all")
                    .executes(|_| Ok("listed".to_owned())),
            ),
    ])
}

#[test]
fn executes_commands_through_aliases_ignoring_case() {
    let manager = aliased_manager();
    assert_eq!(manager.execute(&(), "inst rm").unwrap(), "removed");
    assert_eq!(manager.execute(&(), "I LS").unwrap(), "listed");
}

#[test]
fn matched_counts_typed_aliases() {
    let manager = aliased_manager();
    assert_eq!(manager.matched(&(), "i rm"), 4);
    assert_eq!(manager.matched(&(), "inst "), 4);
}

#[test]
fn suggests_aliases_only_when_typed_prefix_does_not_match_canonical() {
    let manager = aliased_manager();
    let texts = |input: &str| -> Vec<String> {
        manager
            .suggest(&(), input, input.len())
            .items
            .into_iter()
            .map(|item| item.text)
            .collect()
    };

    assert_eq!(texts(""), ["instance"]);
    assert_eq!(texts("in"), ["instance"]);
    assert_eq!(texts("i"), ["instance"]);
    assert_eq!(texts("i "), ["list", "remove"]);
    assert_eq!(texts("i r"), ["remove"]);
    assert_eq!(texts("i rm"), ["rm"]);
    assert_eq!(texts("i l"), ["list"]);
    assert_eq!(texts("i ls"), ["ls"]);

    let completion = manager.suggest(&(), "i rm", 4);
    assert_eq!(
        completion.items,
        [Suggestion::described("rm", "Remove one")]
    );
}

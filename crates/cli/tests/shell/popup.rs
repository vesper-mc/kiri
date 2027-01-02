use kiri_cli::{shell::cells, shell::popup::live_lines, theme::Theme, theme::palettes};
use kiri_command::{Completion, ExpectedArg, Suggestion};

fn completion(items: Vec<Suggestion>) -> Completion {
    Completion {
        start: 0,
        items,
        expected: Vec::new(),
    }
}

fn plain(line: &str) -> String {
    let mut plain = String::new();
    let mut escape = false;
    for character in line.chars() {
        match (escape, character) {
            (_, '\x1b') => escape = true,
            (true, 'm') => escape = false,
            (false, _) => plain.push(character),
            _ => {}
        }
    }

    plain
}

#[test]
fn the_typed_start_of_an_item_gets_the_accent_color() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let lines = live_lines(
        &completion(vec![Suggestion::new("versions")]),
        "Ver",
        40,
        6,
        &mocha,
    );

    assert_eq!(
        lines,
        [format!(
            "{}{}",
            mocha.accent.wrap("ver"),
            mocha.text.wrap("sions")
        )]
    );
}

#[test]
fn default_theme_keeps_item_text_plain() {
    let default = Theme::default();
    let lines = live_lines(
        &completion(vec![Suggestion::new("versions")]),
        "Ver",
        40,
        6,
        &default,
    );

    assert_eq!(lines, ["versions"]);
}

#[test]
fn an_opening_quote_is_not_part_of_the_typed_text() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let lines = live_lines(
        &completion(vec![Suggestion::new("main")]),
        "\"ma",
        40,
        6,
        &mocha,
    );

    assert_eq!(
        lines,
        [format!(
            "{}{}",
            mocha.accent.wrap("ma"),
            mocha.text.wrap("in")
        )]
    );
}

#[test]
fn descriptions_line_up_in_a_muted_column() {
    let default = Theme::default();
    let items = vec![
        Suggestion::described("run", "Start a version"),
        Suggestion::described("versions", "List versions"),
    ];

    let lines = live_lines(&completion(items), "", 40, 6, &default);

    assert_eq!(plain(&lines[0]), "run        Start a version");
    assert_eq!(plain(&lines[1]), "versions   List versions");
    assert!(lines[0].contains(&default.muted.wrap("Start a version")));
}

#[test]
fn a_description_without_room_is_left_out() {
    let default = Theme::default();
    let items = vec![Suggestion::described("versions", "List versions")];

    let lines = live_lines(&completion(items), "", 14, 6, &default);

    assert_eq!(plain(&lines[0]), "versions");
}

#[test]
fn a_long_description_is_cut_with_an_ellipsis_to_stay_narrower_than_the_width() {
    let default = Theme::default();
    let items = vec![Suggestion::described("run", "Start a version of the game")];

    let lines = live_lines(&completion(items), "", 20, 6, &default);

    assert_eq!(cells::width(&plain(&lines[0])), 19);
    assert!(plain(&lines[0]).ends_with('…'));
}

#[test]
fn rows_beyond_the_limit_become_a_count() {
    let default = Theme::default();
    let items = (1..=9)
        .map(|number| Suggestion::new(format!("v{number}")))
        .collect();

    let lines = live_lines(&completion(items), "", 40, 4, &default);

    assert_eq!(lines.len(), 4);
    assert_eq!(plain(&lines[2]), "v3");
    assert_eq!(plain(&lines[3]), "+6 more");
}

#[test]
fn items_that_fit_have_no_count() {
    let default = Theme::default();
    let items = (1..=4)
        .map(|number| Suggestion::new(format!("v{number}")))
        .collect();

    assert_eq!(live_lines(&completion(items), "", 40, 4, &default).len(), 4);
}

#[test]
fn without_items_the_expected_arguments_are_shown() {
    let default = Theme::default();
    let completion = Completion {
        start: 0,
        items: Vec::new(),
        expected: vec![
            ExpectedArg {
                label: "<name>".to_owned(),
                description: Some("Name for the new instance".to_owned()),
            },
            ExpectedArg {
                label: "<mib>".to_owned(),
                description: None,
            },
        ],
    };

    let lines = live_lines(&completion, "", 60, 6, &default);

    assert_eq!(plain(&lines[0]), "<name>   Name for the new instance");
    assert_eq!(plain(&lines[1]), "<mib>");
}

#[test]
fn nothing_to_show_gives_no_lines() {
    let default = Theme::default();
    assert!(live_lines(&completion(Vec::new()), "x", 40, 6, &default).is_empty());
}

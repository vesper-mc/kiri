use kiri_cli::{shell::menu::Menu, theme::Theme, theme::palettes};
use kiri_command::{Completion, Suggestion};

fn menu(items: Vec<Suggestion>) -> Menu {
    Menu::new(Completion {
        start: 4,
        items,
        expected: Vec::new(),
    })
}

fn versions(count: usize) -> Menu {
    menu(
        (0..count)
            .map(|number| Suggestion::new(format!("1.{number}")))
            .collect(),
    )
}

fn plain(line: &str) -> String {
    line.replace("\x1b[7m", "[")
        .replace("\x1b[0m", "]")
        .replace("\x1b[2m", "")
}

#[test]
fn the_first_item_is_selected_at_first() {
    let menu = menu(vec![Suggestion::new("fabric"), Suggestion::new("forge")]);

    assert_eq!(menu.selected_text(), "fabric");
    assert_eq!(menu.start(), 4);
}

#[test]
fn next_and_previous_wrap_around() {
    let mut menu = versions(3);

    menu.previous();
    assert_eq!(menu.selected_text(), "1.2");
    menu.next();
    assert_eq!(menu.selected_text(), "1.0");
}

#[test]
fn the_common_prefix_ignores_case() {
    let menu = menu(vec![
        Suggestion::new("Fabric"),
        Suggestion::new("fabulous"),
        Suggestion::new("fable"),
    ]);

    assert_eq!(menu.common_prefix(), "Fab");
}

#[test]
fn the_common_prefix_of_unrelated_items_is_empty() {
    assert_eq!(
        menu(vec![Suggestion::new("a"), Suggestion::new("b")]).common_prefix(),
        ""
    );
}

#[test]
fn items_without_descriptions_form_a_grid_of_up_to_four_columns() {
    let mut menu = versions(9);

    let default = Theme::default();
    let lines = menu.lines(100, 8, &default);

    assert_eq!(lines.len(), 3);
    assert_eq!(
        plain(&lines[0]),
        format!("[{:<20}]{:<20}{:<20}{:<20}", "1.0", "1.1", "1.2", "1.3")
    );
    assert_eq!(lines[2].matches("1.").count(), 1);
}

#[test]
fn a_narrow_terminal_gets_fewer_columns() {
    let mut menu = versions(6);

    let default = Theme::default();
    assert_eq!(menu.lines(45, 8, &default).len(), 3);
}

#[test]
fn descriptions_switch_to_one_column() {
    let mut menu = menu(vec![
        Suggestion::described("fabric", "stable"),
        Suggestion::described("forge", "latest"),
    ]);

    let default = Theme::default();
    let lines = menu.lines(60, 8, &default);

    assert_eq!(lines.len(), 2);
    assert!(plain(&lines[0]).starts_with("[fabric  stable"));
    assert!(plain(&lines[1]).starts_with("forge   "));
    assert!(plain(&lines[1]).contains("latest"));
}

#[test]
fn down_moves_by_a_row_and_wraps_to_the_top_of_the_column() {
    let mut menu = versions(6);
    let default = Theme::default();
    menu.lines(100, 8, &default);

    menu.down();
    assert_eq!(menu.selected_text(), "1.4");
    menu.down();
    assert_eq!(menu.selected_text(), "1.0");
}

#[test]
fn up_from_the_first_row_goes_to_the_last_row_of_that_column() {
    let mut menu = versions(6);
    let default = Theme::default();
    menu.lines(100, 8, &default);
    menu.next();
    menu.next();

    menu.up();
    assert_eq!(menu.selected_text(), "1.2");
    menu.previous();
    menu.up();
    assert_eq!(menu.selected_text(), "1.5");
}

#[test]
fn the_window_scrolls_to_keep_the_selected_row_visible() {
    let mut menu = versions(40);
    let default = Theme::default();
    menu.lines(100, 3, &default);

    for _ in 0..4 {
        menu.down();
    }

    let lines = menu.lines(100, 3, &default);

    assert_eq!(lines.len(), 3);
    assert!(plain(&lines[2]).starts_with("[1.16"));
    assert!(plain(&lines[0]).starts_with("1.8"));
}

#[test]
fn lines_stay_narrower_than_the_width() {
    let mut menu = menu(vec![Suggestion::described(
        "a-very-long-instance-name",
        "1.20.1 · fabric",
    )]);

    let default = Theme::default();
    let lines = menu.lines(20, 8, &default);

    assert!(
        plain(&lines[0])
            .trim_start_matches('[')
            .trim_end_matches(']')
            .chars()
            .count()
            <= 19
    );
}

#[test]
fn a_colored_theme_styles_the_selected_row_with_rgb_colors() {
    let mut menu = menu(vec![Suggestion::new("fabric"), Suggestion::new("forge")]);
    let mocha = palettes::find("catppuccin-mocha").unwrap();

    let lines = menu.lines(60, 8, &mocha);

    assert!(lines[0].contains(&mocha.selection_style()));
    assert!(lines[0].contains(&format!("{}forge", mocha.text.fg())));
}

use kiri_cli::{theme::palettes, ui::format};
use kiri_command::{HelpEntry, HelpPage};

fn sample_page() -> HelpPage {
    HelpPage {
        path: "instance".to_owned(),
        aliases: vec!["inst".to_owned(), "i".to_owned()],
        description: Some("Manage instances".to_owned()),
        unknown: Some("nope".to_owned()),
        usages: vec!["instance add <name> [<version>]".to_owned()],
        commands: vec![
            HelpEntry {
                name: "list".to_owned(),
                aliases: vec!["ls".to_owned()],
                description: Some("List the instances".to_owned()),
            },
            HelpEntry {
                name: "add".to_owned(),
                aliases: Vec::new(),
                description: Some("Create an instance".to_owned()),
            },
        ],
        arguments: vec![HelpEntry {
            name: "<name>".to_owned(),
            aliases: Vec::new(),
            description: None,
        }],
        examples: vec!["instance add main 1.20.1".to_owned()],
        footer: Some("Run \"instance <command> --help\" for more about a command.".to_owned()),
    }
}

#[test]
fn plain_help_matches_display_output() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let page = sample_page();

    assert_eq!(format::help(&page, &mocha, false), page.to_string());
}

#[test]
fn colored_help_styles_sections_tokens_and_footer() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let page = sample_page();
    let rendered = format::help(&page, &mocha, true);

    assert!(
        rendered.contains(
            &mocha
                .warning
                .wrap("Unknown \"nope\", showing the help of instance.")
        ),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.prompt.wrap("instance")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.prompt.wrap("Aliases:")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.accent.wrap("inst, i")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.prompt.wrap("Usage:")),
        "{rendered:?}"
    );
    assert!(rendered.contains(&mocha.accent.wrap("add")), "{rendered:?}");
    assert!(
        rendered.contains(&mocha.muted.wrap("<name>")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.accent.wrap("list")),
        "{rendered:?}"
    );
    assert!(rendered.contains(&mocha.muted.wrap(", ls")), "{rendered:?}");
    assert!(
        rendered.contains(&mocha.muted.wrap("List the instances")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&format!(
            "{}{}{}",
            mocha.accent.wrap("add"),
            "       ",
            mocha.muted.wrap("Create an instance")
        )),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(
            &mocha
                .muted
                .wrap("Run \"instance <command> --help\" for more about a command.")
        ),
        "{rendered:?}"
    );
}

#[test]
fn error_line_plain_and_colored_brigadier_format() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let raw = "Incorrect argument for command at position 9: versions <--[HERE]";

    assert_eq!(
        format::error_line(raw, &mocha, false),
        format!("error: {raw}")
    );

    let rendered = format::error_line(raw, &mocha, true);
    assert!(
        rendered.contains(&mocha.error.wrap("error: ")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.error.wrap("Incorrect argument for command")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.muted.wrap(" at position 9: ")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.text.wrap("versions ")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.error.wrap("<--[HERE]")),
        "{rendered:?}"
    );
}

#[test]
fn error_line_styles_multiline_suggestions() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let raw = "version not found: 1.20.2\n\nsimilar versions:\n  1.20.1  release  2023-06-12\nsee `versions all` for every version";

    let rendered = format::error_line(raw, &mocha, true);
    assert!(
        rendered.contains(&mocha.error.wrap("version not found: 1.20.2")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.prompt.wrap("similar versions:")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.accent.wrap("1.20.1")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.muted.wrap("  release  2023-06-12")),
        "{rendered:?}"
    );
    assert!(
        rendered.contains(&mocha.muted.wrap("see `versions all` for every version")),
        "{rendered:?}"
    );
}

#[test]
fn table_pads_before_coloring_and_styles_columns() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let rows = vec![
        vec![
            "alpha".to_owned(),
            "1.20.1".to_owned(),
            "fabric 0.16.9".to_owned(),
        ],
        vec!["b".to_owned(), "1.19.4".to_owned(), "vanilla".to_owned()],
        vec![
            "Steve".to_owned(),
            "microsoft".to_owned(),
            "0123456789abcdef0123456789abcdef".to_owned(),
        ],
    ];

    let plain = format::table(&rows, &mocha, false);
    assert_eq!(
        plain,
        "alpha  1.20.1     fabric 0.16.9\nb      1.19.4     vanilla\nSteve  microsoft  0123456789abcdef0123456789abcdef\n"
    );

    let colored = format::table(&rows, &mocha, true);
    assert!(colored.contains(&mocha.accent.wrap("b    ")), "{colored:?}");
    assert!(
        colored.contains(&mocha.service.wrap("fabric 0.16.9")),
        "{colored:?}"
    );
    assert!(
        colored.contains(&mocha.muted.wrap("vanilla")),
        "{colored:?}"
    );
    assert!(
        colored.contains(&mocha.service.wrap("microsoft")),
        "{colored:?}"
    );
    assert!(
        colored.contains(&mocha.muted.wrap("0123456789abcdef0123456789abcdef")),
        "{colored:?}"
    );
}

#[test]
fn table_styles_enabled_and_disabled_cells() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let rows = vec![
        vec![
            "sodium".to_owned(),
            "0.5.8".to_owned(),
            "sodium.jar".to_owned(),
            "enabled".to_owned(),
        ],
        vec![
            "fabric-api".to_owned(),
            "0.100.0".to_owned(),
            "fabric-api.jar".to_owned(),
            "dependency".to_owned(),
            "disabled".to_owned(),
        ],
        vec![
            "manual.jar".to_owned(),
            "unmanaged".to_owned(),
            "disabled".to_owned(),
        ],
    ];

    let plain = format::table(&rows, &mocha, false);
    assert!(plain.contains("enabled"));
    assert!(plain.contains("dependency  disabled"));
    assert!(!plain.contains('\x1b'));

    let colored = format::table(&rows, &mocha, true);
    assert!(colored.contains(&mocha.info.wrap("enabled")), "{colored:?}");
    assert!(
        colored.contains(&mocha.muted.wrap("dependency")),
        "{colored:?}"
    );
    assert!(
        colored.contains(&mocha.error.wrap("disabled")),
        "{colored:?}"
    );
}

#[test]
fn table_styles_java_statuses() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let rows = vec![
        vec!["a".to_owned(), "21".to_owned(), "installed".to_owned()],
        vec!["b".to_owned(), "17".to_owned(), "ok".to_owned()],
        vec!["c".to_owned(), "17".to_owned(), "not installed".to_owned()],
        vec!["d".to_owned(), "17".to_owned(), "mismatch".to_owned()],
        vec!["e".to_owned(), "8".to_owned(), "broken".to_owned()],
        vec!["f".to_owned(), "8".to_owned(), "missing".to_owned()],
    ];

    let colored = format::table(&rows, &mocha, true);
    assert!(
        colored.contains(&mocha.info.wrap("installed")),
        "{colored:?}"
    );
    assert!(colored.contains(&mocha.info.wrap("ok")), "{colored:?}");
    assert!(
        colored.contains(&mocha.warning.wrap("not installed")),
        "{colored:?}"
    );
    assert!(
        colored.contains(&mocha.warning.wrap("mismatch")),
        "{colored:?}"
    );
    assert!(colored.contains(&mocha.error.wrap("broken")), "{colored:?}");
    assert!(
        colored.contains(&mocha.error.wrap("missing")),
        "{colored:?}"
    );
}

#[test]
fn file_sizes_use_the_largest_fitting_unit() {
    assert_eq!(kiri_cli::ui::format::file_size(0), "0 B");
    assert_eq!(kiri_cli::ui::format::file_size(1023), "1023 B");
    assert_eq!(kiri_cli::ui::format::file_size(1536), "1.5 KiB");
    assert_eq!(kiri_cli::ui::format::file_size(5 << 20), "5.0 MiB");
    assert_eq!(kiri_cli::ui::format::file_size(3 << 30), "3.0 GiB");
}

#[test]
fn durations_format_compactly() {
    assert_eq!(format::duration(0), "0s");
    assert_eq!(format::duration(45), "45s");
    assert_eq!(format::duration(60), "1m");
    assert_eq!(format::duration(125), "2m 5s");
    assert_eq!(format::duration(3_600), "1h");
    assert_eq!(format::duration(3_720), "1h 2m");
    assert_eq!(format::duration(86_400), "1d");
    assert_eq!(format::duration(90_000), "1d 1h");
}

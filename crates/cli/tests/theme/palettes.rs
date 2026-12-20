use std::collections::HashSet;

use kiri_cli::{theme::Color, theme::palettes};

#[test]
fn bundled_contains_all_expected_families_and_variants() {
    let expected = [
        "catppuccin-latte",
        "catppuccin-frappe",
        "catppuccin-macchiato",
        "catppuccin-mocha",
        "vesper",
        "nord",
        "everforest-dark-hard",
        "everforest-dark-medium",
        "everforest-dark-soft",
        "everforest-light-hard",
        "everforest-light-medium",
        "everforest-light-soft",
        "dracula",
        "gruvbox-dark-hard",
        "gruvbox-dark-medium",
        "gruvbox-dark-soft",
        "gruvbox-light-hard",
        "gruvbox-light-medium",
        "gruvbox-light-soft",
        "rose-pine",
        "rose-pine-moon",
        "rose-pine-dawn",
        "tokyo-night",
        "tokyo-night-storm",
        "tokyo-night-moon",
        "tokyo-night-day",
    ];
    for name in expected {
        assert!(palettes::find(name).is_some(), "missing palette {name}");
    }

    assert_eq!(palettes::BUNDLED.len(), expected.len());
}

#[test]
fn bundled_names_are_unique() {
    let mut seen = HashSet::new();
    for name in palettes::names() {
        assert!(seen.insert(name.to_lowercase()), "duplicate palette {name}");
    }
}

#[test]
fn find_ignores_case() {
    let theme = palettes::find("Catppuccin-MOCHA").unwrap();
    assert_eq!(theme.name, "catppuccin-mocha");
}

#[test]
fn every_bundled_palette_uses_rgb_colors_for_all_slots() {
    for spec in palettes::BUNDLED {
        let theme = spec.to_theme();
        for color in [
            theme.prompt,
            theme.accent,
            theme.text,
            theme.muted,
            theme.selection_fg,
            theme.selection_bg,
            theme.service,
            theme.info,
            theme.warning,
            theme.error,
        ] {
            assert!(
                matches!(color, Color::Rgb(_, _, _)),
                "non-RGB color in {}",
                spec.name
            );
        }
    }
}

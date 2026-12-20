use kiri_cli::{theme::Theme, theme::palettes, ui::game_log::GameLogFormatter};

#[test]
fn colors_minecraft_info_warn_error_and_debug_lines() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let mut formatter = GameLogFormatter::new(&mocha, true, false);

    let info = formatter.format_line("[14:39:09] [main/INFO]: SpongePowered MIXIN Subsystem\n");
    assert!(info.contains(&mocha.muted.wrap("[14:39:09]")), "{info:?}");
    assert!(info.contains(&mocha.service.wrap("main")), "{info:?}");
    assert!(info.contains(&mocha.info.wrap("INFO")), "{info:?}");
    assert!(
        info.contains(&mocha.text.wrap("SpongePowered MIXIN Subsystem")),
        "{info:?}"
    );
    assert!(info.ends_with('\n'), "{info:?}");

    let warn = formatter.format_line("[14:39:10] [main/WARN]: Sodium has applied workarounds\n");
    assert!(warn.contains(&mocha.warning.wrap("WARN")), "{warn:?}");
    assert!(
        warn.contains(&mocha.warning.wrap("Sodium has applied workarounds")),
        "{warn:?}"
    );

    let error = formatter.format_line("[14:39:10] [Render thread/ERROR]: Failed to load\n");
    assert!(
        error.contains(&mocha.service.wrap("Render thread")),
        "{error:?}"
    );
    assert!(error.contains(&mocha.error.wrap("ERROR")), "{error:?}");
    assert!(
        error.contains(&mocha.error.wrap("Failed to load")),
        "{error:?}"
    );

    let debug = formatter.format_line("[14:39:10] [main/DEBUG]: trace detail\n");
    assert!(debug.contains(&mocha.muted.wrap("DEBUG")), "{debug:?}");
    assert!(
        debug.contains(&mocha.muted.wrap("trace detail")),
        "{debug:?}"
    );
}

#[test]
fn handles_thread_names_with_spaces_and_hashes() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let mut formatter = GameLogFormatter::new(&mocha, true, false);

    let line = formatter
        .format_line("[14:39:13] [Datafixer Bootstrap #0/INFO]: 312 Datafixer optimizations\n");

    assert!(
        line.contains(&mocha.service.wrap("Datafixer Bootstrap #0")),
        "{line:?}"
    );
    assert!(line.contains(&mocha.info.wrap("INFO")), "{line:?}");
    assert!(
        line.contains(&mocha.text.wrap("312 Datafixer optimizations")),
        "{line:?}"
    );
}

#[test]
fn handles_forge_bracket_and_fabric_paren_source_tags() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let mut formatter = GameLogFormatter::new(&mocha, true, false);

    let forge = formatter
        .format_line("[14:39:09] [main/INFO] [cp.mo.mo.Launcher/MODLAUNCHER]: ModLauncher\n");
    assert!(
        forge.contains(&mocha.service.wrap("cp.mo.mo.Launcher/MODLAUNCHER")),
        "{forge:?}"
    );
    assert!(forge.contains(&mocha.text.wrap("ModLauncher")), "{forge:?}");

    let fabric =
        formatter.format_line("[14:39:09] [main/INFO] (FabricLoader/GameProvider) Loading\n");
    assert!(
        fabric.contains(&mocha.service.wrap("FabricLoader/GameProvider")),
        "{fabric:?}"
    );
    assert!(fabric.contains(&mocha.text.wrap("Loading")), "{fabric:?}");
}

#[test]
fn continuation_lines_inherit_previous_level_color() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let mut formatter = GameLogFormatter::new(&mocha, true, false);

    let _ = formatter.format_line("[14:39:10] [main/WARN]: Multi-line warning\n");
    let warn_cont = formatter.format_line("  details about warning\n");
    assert_eq!(
        warn_cont,
        format!("{}\n", mocha.warning.wrap("  details about warning"))
    );

    let _ = formatter.format_line("[14:39:11] [main/ERROR]: Crash\n");
    let error_cont = formatter.format_line("\tat net.minecraft.Main.main(Main.java:10)\r\n");
    assert_eq!(
        error_cont,
        format!(
            "{}\r\n",
            mocha
                .error
                .wrap("\tat net.minecraft.Main.main(Main.java:10)")
        )
    );
}

#[test]
fn default_theme_distinguishes_warn_and_error() {
    let default = Theme::default();
    let mut formatter = GameLogFormatter::new(&default, true, false);

    let warn = formatter.format_line("[14:39:10] [main/WARN]: caution\n");
    let error = formatter.format_line("[14:39:10] [main/ERROR]: failure\n");

    assert!(warn.contains("\x1b[33mWARN\x1b[0m"), "{warn:?}");
    assert!(warn.contains("\x1b[33mcaution\x1b[0m"), "{warn:?}");
    assert!(error.contains("\x1b[31mERROR\x1b[0m"), "{error:?}");
    assert!(error.contains("\x1b[31mfailure\x1b[0m"), "{error:?}");
}

#[test]
fn uncolored_and_already_ansi_lines_pass_through_unchanged() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let mut plain = GameLogFormatter::new(&mocha, false, false);
    let raw = "[14:39:10] [main/WARN]: keep me\n";
    assert_eq!(plain.format_line(raw), raw);

    let mut colored = GameLogFormatter::new(&mocha, true, false);
    let pre_colored = "\x1b[32mcustom mod line\x1b[0m\n";
    assert_eq!(colored.format_line(pre_colored), pre_colored);
}

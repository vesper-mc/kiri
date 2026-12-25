mod common;

#[path = "shell/cells.rs"]
mod cells;
#[path = "shell/completer.rs"]
mod completer;
#[path = "shell/editor.rs"]
mod editor;
#[path = "shell/history.rs"]
mod history;
#[path = "shell/line_reader.rs"]
mod line_reader;
#[path = "shell/menu.rs"]
mod menu;
#[path = "shell/popup.rs"]
mod popup;
#[path = "shell/suggestion.rs"]
mod suggestion;
#[path = "shell/terminal.rs"]
mod terminal;

mod session {
    use std::fs;

    use super::common::*;

    fn listing_lines(output: &std::process::Output) -> usize {
        stdout(output)
            .lines()
            .filter(|line| line.contains("release"))
            .count()
    }

    #[test]
    fn runs_the_commands_it_is_given_until_exit() {
        let data_home = data_home_with_manifest("cli-shell-until-exit");

        let output = kiri_with_input(&data_home, "versions\nexit\nversions\n");

        assert!(output.status.success(), "{}", stderr(&output));
        assert_eq!(listing_lines(&output), 1);
    }

    #[test]
    fn ends_at_the_end_of_input() {
        let data_home = data_home_with_manifest("cli-shell-eof");

        let output = kiri_with_input(&data_home, "versions\nversions");

        assert!(output.status.success());
        assert_eq!(listing_lines(&output), 2);
    }

    #[test]
    fn ignores_blank_lines() {
        let data_home = data_home_with_manifest("cli-shell-blank");

        let output = kiri_with_input(&data_home, "\n   \nversions\n");

        assert!(output.status.success());
        assert_eq!(stderr(&output), "");
        assert_eq!(listing_lines(&output), 1);
    }

    #[test]
    fn a_failing_command_is_reported_and_the_shell_goes_on() {
        let data_home = data_home_with_manifest("cli-shell-failure");

        let output = kiri_with_input(&data_home, "run 9.9\nversions\n");

        assert!(output.status.success());
        assert!(stderr(&output).contains("error: version not found: 9.9"));
        assert_eq!(listing_lines(&output), 1);
    }

    #[test]
    fn a_line_the_parser_rejects_is_reported_and_the_shell_goes_on() {
        let data_home = data_home_with_manifest("cli-shell-parse-error");

        let output = kiri_with_input(&data_home, "bogus\nversions nightly\nversions\n");

        assert!(output.status.success());
        assert!(stderr(&output).contains("error: Unknown command at position 0: <--[HERE]"));
        assert!(stderr(&output).contains("versions <--[HERE]"));
        assert_eq!(listing_lines(&output), 1);
    }

    #[test]
    fn an_unterminated_quote_is_reported_and_the_shell_goes_on() {
        let data_home = data_home_with_manifest("cli-shell-quote");

        let output = kiri_with_input(&data_home, "run \"1.20\nversions\n");

        assert!(output.status.success());
        assert!(stderr(&output).contains("error: unterminated quote"));
        assert_eq!(listing_lines(&output), 1);
    }

    #[test]
    fn help_is_printed_without_leaving_the_shell() {
        let data_home = data_home_with_manifest("cli-shell-help");

        let output = kiri_with_input(&data_home, "help launch\n--help\nversions\n");

        assert!(output.status.success());
        assert!(stdout(&output).contains("Launch an instance"));
        assert!(stdout(&output).contains("Usage:"));
        assert_eq!(listing_lines(&output), 1);
    }

    #[test]
    fn state_changes_are_visible_to_the_next_line() {
        let data_home = data_home_with_installable_version("cli-shell-create-list");

        let output = kiri_with_input(
            &data_home,
            "instance add main 1.0\ninstance list\ninstance remove main --yes\ninstance list\n",
        );

        assert!(output.status.success(), "{}", stderr(&output));
        let printed = stdout(&output);
        assert!(printed.contains("created instance main (1.0)"));
        assert!(printed.contains("main  1.0  vanilla\n"));
        assert!(printed.ends_with("removed instance main\n"));
    }

    #[test]
    fn clear_keeps_the_shell_going() {
        let data_home = data_home_with_manifest("cli-shell-clear");

        let output = kiri_with_input(&data_home, "versions\nclear\nversions\n");

        assert!(output.status.success(), "{}", stderr(&output));
        assert_eq!(listing_lines(&output), 2);
        assert_eq!(stderr(&output), "");
    }

    #[test]
    fn removing_without_a_terminal_needs_yes() {
        let data_home = data_home_with_installable_version("cli-shell-needs-yes");

        let output = kiri_with_input(
            &data_home,
            "instance add main 1.0\ninstance remove main\ninstance list\n",
        );

        assert!(stderr(&output).contains("Pass --yes"));
        assert!(stdout(&output).contains("main  1.0"));
    }

    #[test]
    fn quoted_arguments_stay_together() {
        let data_home = data_home_with_installable_version("cli-shell-quoted");

        kiri_with_input(
            &data_home,
            "instance add main 1.0\ninstance edit main jvm-args \"-Dgreeting=hello world\" \"-Dq=it's\"\n",
        );

        let stored =
            fs::read_to_string(instance_dir(&data_home, "main").join("instance.json")).unwrap();
        let stored: serde_json::Value = serde_json::from_str(&stored).unwrap();
        assert_eq!(
            stored["jvmArgs"],
            serde_json::json!(["-Dgreeting=hello world", "-Dq=it's"])
        );
    }

    #[test]
    fn a_game_that_fails_is_reported_without_ending_the_shell() {
        let data_home = data_home_with_installable_version("cli-shell-game-exit");
        let java = write_exit_java(&data_home, "java", 3);
        create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);

        let output = kiri_with_input(&data_home, "launch main\ninstance list\n");

        assert!(output.status.success());
        assert!(stderr(&output).contains("exited with code 3"));
        assert!(stdout(&output).contains("main  1.0"));
    }
}

#[cfg(target_os = "linux")]
mod pty {
    use super::common::*;

    #[test]
    fn interactive_editing_tab_completion_and_ctrl_d_exit() {
        let data_home = data_home_with_manifest("cli-pty-edit-tab");
        let (code, output) = run_pty(
            &data_home,
            &[],
            r#"
pos = wait_for("kiri> ")
send(b"ver\t\r")
pos = wait_for("1.20.1", pos)
pos = wait_for("kiri> ", pos)
send(b"\x04")
"#,
        );

        assert_eq!(code, 0, "{output}");
        assert!(output.contains("kiri "), "{output}");
        assert!(output.contains("1.20.1"), "{output}");
    }

    #[test]
    fn tab_menu_opens_and_accepts_selection() {
        let data_home = data_home_with_manifest("cli-pty-tab-menu");
        let (code, output) = run_pty(
            &data_home,
            &[],
            r#"
pos = wait_for("kiri> ")
send(b"versions \t")
wait_for("release", pos)
wait_for("snapshot", pos)
send(b"\r\r")
pos = wait_for("-0", pos)
pos = wait_for("kiri> ", pos)
send(b"\x04")
"#,
        );

        assert_eq!(code, 0, "{output}");
        assert!(
            output.contains("1.20.1") || output.contains("24w14a"),
            "{output}"
        );
    }

    #[test]
    fn history_ghost_hint_is_accepted_with_right_arrow() {
        let data_home = data_home_with_manifest("cli-pty-history-hint");
        let (code, output) = run_pty(
            &data_home,
            &[],
            r#"
pos = wait_for("kiri> ")
send(b"versions snapshot\r")
pos = wait_for("24w14a", pos)
pos = wait_for("kiri> ", pos)
send(b"versions")
wait_for("snapshot", pos)
send(b"\x1b[C\r")
pos = wait_for("24w14a", pos)
pos = wait_for("kiri> ", pos)
send(b"\x04")
"#,
        );

        assert_eq!(code, 0, "{output}");
        assert!(output.matches("24w14a").count() >= 2, "{output}");
    }

    #[test]
    fn ctrl_c_cancels_a_running_command_and_returns_to_prompt() {
        let data_home = data_home_with_installable_version("cli-pty-ctrl-c");
        let java = write_script(&data_home, "java", "echo started\nexec sleep 30");
        create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
        let (code, output) = run_pty(
            &data_home,
            &[],
            r#"
pos = wait_for("kiri> ")
send(b"launch main\r")
pos = wait_for("started", pos)
send(b"\x03")
pos = wait_for("cancelled", pos)
pos = wait_for("kiri> ", pos)
send(b"exit\r")
"#,
        );

        assert_eq!(code, 0, "{output}");
        assert!(output.contains("cancelled"), "{output}");
    }

    #[test]
    fn ctrl_c_lets_the_game_finish_saving() {
        let data_home = data_home_with_installable_version("cli-pty-ctrl-c-saves");
        let java = write_script(
            &data_home,
            "java",
            "trap 'sleep 0.3; echo saved; exit 0' INT TERM\necho started\nwhile :; do sleep 0.05; done",
        );
        create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
        let (code, output) = run_pty(
            &data_home,
            &[],
            r#"
pos = wait_for("kiri> ")
send(b"launch main\r")
pos = wait_for("started", pos)
send(b"\x03")
pos = wait_for("stopping the game", pos)
pos = wait_for("saved", pos)
pos = wait_for("cancelled", pos)
pos = wait_for("kiri> ", pos)
send(b"exit\r")
"#,
        );

        assert_eq!(code, 0, "{output}");
        assert!(output.contains("saved"), "{output}");
    }
}

mod common;

#[path = "shell/cells.rs"]
mod cells;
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
    use std::{path::Path, process::Command};

    use super::common::*;

    const HARNESS: &str = r#"
import errno
import fcntl
import os
import pty
import select
import struct
import sys
import termios
import time

binary, data_home, script = sys.argv[1], sys.argv[2], sys.argv[3]
pid, master_fd = pty.fork()
if pid == 0:
    os.environ["KIRI_DATA_DIR"] = os.path.join(data_home, "kiri")
    os.environ["TERM"] = "xterm-256color"
    os.execv(binary, [binary])

fcntl.ioctl(master_fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
buf = bytearray()

def read_available(timeout=0.05):
    ready, _, _ = select.select([master_fd], [], [], timeout)
    if not ready:
        return False
    try:
        chunk = os.read(master_fd, 4096)
    except OSError as error:
        if error.errno == errno.EIO:
            return False
        raise
    if not chunk:
        return False
    buf.extend(chunk)
    return True

def wait_for(needle, start=0, timeout=5.0):
    target = needle.encode("utf-8") if isinstance(needle, str) else needle
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        pos = buf.find(target, start)
        if pos != -1:
            return pos + len(target)
        read_available(0.05)
    raise AssertionError(f"timed out waiting for {needle!r} in:\n{buf[start:].decode('utf-8', 'replace')}")

def send(data):
    os.write(master_fd, data)

exec(script, {"wait_for": wait_for, "send": send, "buf": buf})

deadline = time.monotonic() + 5.0
while time.monotonic() < deadline:
    finished_pid, status = os.waitpid(pid, os.WNOHANG)
    if finished_pid == pid:
        break
    read_available(0.05)
else:
    os.kill(pid, 9)
    _, status = os.waitpid(pid, 0)

os.close(master_fd)
sys.stdout.buffer.write(buf)
sys.exit(os.waitstatus_to_exitcode(status))
"#;

    fn run_pty(data_home: &Path, script: &str) -> (i32, String) {
        let output = Command::new("python3")
            .args([
                "-c",
                HARNESS,
                env!("CARGO_BIN_EXE_kiri"),
                data_home.to_str().unwrap(),
                script,
            ])
            .output()
            .expect("python3 is required for PTY tests");
        let code = output.status.code().unwrap_or(-1);
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert_eq!(
            code,
            0,
            "PTY harness failed (code {code})\nstdout:\n{text}\nstderr:\n{}",
            stderr(&output)
        );
        (code, text)
    }

    #[test]
    fn interactive_editing_tab_completion_and_ctrl_d_exit() {
        let data_home = data_home_with_manifest("cli-pty-edit-tab");
        let (_, output) = run_pty(
            &data_home,
            r#"
pos = wait_for("kiri> ")
send(b"ver\t\r")
pos = wait_for("1.20.1", pos)
pos = wait_for("kiri> ", pos)
send(b"\x04")
"#,
        );

        assert!(output.contains("kiri "), "{output}");
        assert!(output.contains("1.20.1"), "{output}");
    }

    #[test]
    fn tab_menu_opens_and_accepts_selection() {
        let data_home = data_home_with_manifest("cli-pty-tab-menu");
        let (_, output) = run_pty(
            &data_home,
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

        assert!(
            output.contains("1.20.1") || output.contains("24w14a"),
            "{output}"
        );
    }

    #[test]
    fn history_ghost_hint_is_accepted_with_right_arrow() {
        let data_home = data_home_with_manifest("cli-pty-history-hint");
        let (_, output) = run_pty(
            &data_home,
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

        assert!(output.matches("24w14a").count() >= 2, "{output}");
    }

    #[test]
    fn ctrl_c_cancels_a_running_command_and_returns_to_prompt() {
        let data_home = data_home_with_installable_version("cli-pty-ctrl-c");
        let java = write_script(&data_home, "java", "echo started\nexec sleep 30");
        create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
        let (_, output) = run_pty(
            &data_home,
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
        let (_, output) = run_pty(
            &data_home,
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

        assert!(output.contains("saved"), "{output}");
    }
}

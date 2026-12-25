use std::path::Path;

use crate::common::*;

const FAKE_GAME: &str = r#"exec python3 -u -c '
import json, os, signal, socket, sys, time

def stop(*_):
    print("saved", flush=True)
    os._exit(0)

signal.signal(signal.SIGTERM, stop)
game = socket.socket(socket.AF_UNIX)
game.connect(os.environ["KIRI_CONSOLE_SOCKET"])
print("game started")
for line in game.makefile():
    line = line.strip()
    print("received " + line)
    if line == "quit":
        break
    if line == "hang":
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
    if line == "noise":
        for number in range(300):
            print("noise", number)
    answer = {"id": 1, "ok": line != "fly", "tick": 1}
    if line == "fly":
        answer["error"] = "no command named fly"
    if line == "state":
        answer |= {"screen": "TitleScreen", "inWorld": False}
    game.sendall((json.dumps(answer) + "\n").encode())
sys.exit(3)
'"#;

fn data_home_with_fake_game(test: &str) -> std::path::PathBuf {
    let data_home = data_home_with_installable_version(test);
    let java = write_script(&data_home, "java", FAKE_GAME);
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
    data_home
}

fn play_in_shell(data_home: &Path, script: &str) -> String {
    let script = format!(
        r#"
pos = wait_for("kiri> ")
send(b"launch main --headless\r")
pos = wait_for("game started", pos)
pos = wait_for("main> ", pos)
{script}
pos = wait_for("kiri> ", pos)
send(b"versions\r")
pos = wait_for("1.0", pos)
pos = wait_for("kiri> ", pos)
send(b"\x04")
"#
    );
    let (code, output) = run_pty(data_home, &[], &script);
    assert_eq!(code, 0, "{output}");
    output
}

#[test]
fn the_shell_prompt_returns_after_controlling_a_game() {
    let data_home = data_home_with_fake_game("cli-prompt-shell");

    let output = play_in_shell(
        &data_home,
        r#"
send(b"sta\t\r")
pos = max(wait_for("received state", pos), wait_for("TitleScreen", pos))
send(b"fly\r")
pos = wait_for("no command named fly", pos)
send(b"quit\r")
pos = wait_for("exited with code 3", pos)
"#,
    );

    assert!(!output.contains(r#""ok""#), "{output}");
}

#[test]
fn a_line_that_is_being_typed_survives_the_log() {
    let data_home = data_home_with_fake_game("cli-prompt-typing");

    play_in_shell(
        &data_home,
        r#"
send(b"noise\rchat half")
pos = wait_for("noise 299", pos)
send(b" done\r")
pos = wait_for("received chat half done", pos)
send(b"\x04")
pos = wait_for("exited with code 3", pos)
"#,
    );
}

#[test]
fn ctrl_c_clears_the_line_first_and_then_stops_the_game() {
    let data_home = data_home_with_fake_game("cli-prompt-ctrl-c");

    let output = play_in_shell(
        &data_home,
        r#"
send(b"typo\x03")
send(b"state\r")
pos = wait_for("received state", pos)
send(b"\x03")
pos = wait_for("stopping the game", pos)
pos = wait_for("saved", pos)
pos = wait_for("cancelled", pos)
"#,
    );

    assert!(!output.contains("received typo"), "{output}");
}

#[test]
fn a_second_ctrl_c_kills_a_game_that_hangs() {
    let data_home = data_home_with_fake_game("cli-prompt-kill");

    let output = play_in_shell(
        &data_home,
        r#"
send(b"hang\r")
pos = wait_for("received hang", pos)
send(b"\x03")
pos = wait_for("stopping the game", pos)
send(b"\x03")
pos = wait_for("cancelled", pos)
"#,
    );

    assert!(!output.contains("saved"), "{output}");
}

#[test]
fn a_launch_from_a_terminal_has_the_prompt_and_restores_the_terminal() {
    let data_home = data_home_with_fake_game("cli-prompt-direct");

    let (code, output) = run_pty(
        &data_home,
        &["launch", "main", "--headless"],
        r#"
before = termios.tcgetattr(master_fd)
pos = wait_for("game started")
pos = wait_for("main> ", pos)
assert termios.tcgetattr(master_fd)[3] != before[3]
send(b"state\r")
pos = wait_for("TitleScreen", pos)
send(b"quit\r")
pos = wait_for("received quit", pos)
restored = lambda: termios.tcgetattr(master_fd)[3] == before[3]
deadline = time.monotonic() + 5
while not restored() and time.monotonic() < deadline:
    read_available()
assert restored()
"#,
    );

    assert_eq!(code, 3, "{output}");
}

#[test]
fn json_keeps_the_raw_answers_in_a_terminal() {
    let data_home = data_home_with_fake_game("cli-prompt-json");

    let (code, output) = run_pty(
        &data_home,
        &["launch", "main", "--headless", "--json"],
        r#"
pos = wait_for("game started")
send(b"state\n")
pos = wait_for('"inWorld": false', pos)
send(b"quit\n")
"#,
    );

    assert_eq!(code, 3, "{output}");
    assert!(!output.contains("main> "), "{output}");
}

#[test]
fn the_shell_refuses_json_for_a_headless_game() {
    let data_home = data_home_with_fake_game("cli-prompt-shell-json");

    run_pty(
        &data_home,
        &[],
        r#"
pos = wait_for("kiri> ")
send(b"launch main --headless --json\r")
pos = wait_for("outside the shell", pos)
pos = wait_for("kiri> ", pos)
send(b"\x04")
"#,
    );
}

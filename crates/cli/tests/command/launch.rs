use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
};

use serde_json::{Value, json};

use crate::common::*;

const FAKE_SERVER: &str = r#"
echo '[main/INFO]: Starting Minecraft server on 127.0.0.1:25570'
echo '[Server thread/INFO]: Done (1.0s)! For help, type "help"'
while read -r line; do
    echo "got $line"
    test "$line" = stop && exit 0
done"#;

fn start(data_home: &Path, args: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_kiri"))
        .args(args)
        .env("KIRI_DATA_DIR", data_home.join("kiri"))
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn data_home_with_game(test: &str, java: &str) -> std::path::PathBuf {
    let data_home = data_home_with_installable_version(test);
    let java = write_script(&data_home, "java", java);
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
    data_home
}

fn data_home_with_server(test: &str) -> std::path::PathBuf {
    let data_home = data_home_with_installable_version(test);
    let java = write_script(&data_home, "java", FAKE_SERVER);
    create_server_with_java(&data_home, java.to_str().unwrap());
    data_home
}

#[test]
fn a_game_is_stopped_at_its_time_limit() {
    let data_home = data_home_with_game(
        "cli-time-limit",
        "trap 'echo saved > saved; exit 0' TERM; while :; do sleep 0.05; done",
    );

    let output = kiri_in(&data_home, &["launch", "main", "--time-limit", "1s"]);

    assert_eq!(output.status.code(), Some(124), "{}", stderr(&output));
    assert!(stderr(&output).contains("time limit reached"));
    assert!(
        instance_dir(&data_home, "main")
            .join(".minecraft/saved")
            .is_file()
    );
}

#[test]
fn a_game_that_ends_before_its_time_limit_keeps_its_exit_code() {
    let data_home = data_home_with_game("cli-time-limit-unused", "exit 3");

    let output = kiri_in(&data_home, &["launch", "main", "--time-limit", "1h"]);

    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn clients_of_one_instance_run_beside_each_other_in_their_own_directories() {
    let data_home = data_home_with_game(
        "cli-clients",
        "echo \"$@\" > arguments; echo ready; read -r _",
    );
    let clients = data_home_clients(&data_home);
    let launch = |name| start(&data_home, &["launch", "main", "--client", name, "--json"]);
    let mut running = ["Alice", "Bob"].map(launch);

    let infos = running.each_mut().map(|kiri| {
        let mut line = String::new();
        let mut output = BufReader::new(kiri.stdout.as_mut().unwrap());
        output.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    });
    let again = kiri_in(&data_home, &["launch", "main", "--client", "Alice"]);
    for mut kiri in running {
        kiri.stdin.take().unwrap().write_all(b"\n").unwrap();
        assert!(kiri.wait().unwrap().success());
    }

    for (info, name) in infos.iter().zip(["Alice", "Bob"]) {
        assert_eq!(info["gameDirectory"], json!(clients.join(name)));
        assert_eq!(
            info["logFile"],
            json!(clients.join(name).join("logs/latest.log"))
        );
        let arguments = fs::read_to_string(clients.join(name).join("arguments")).unwrap();
        assert!(arguments.contains(&format!("--username {name} ")));
    }

    assert!(stderr(&again).contains("client Alice of instance main is already running"));
}

fn data_home_clients(data_home: &Path) -> std::path::PathBuf {
    instance_dir(data_home, "main").join("clients")
}

#[test]
fn a_dry_run_of_a_client_creates_nothing() {
    let data_home = data_home_with_game("cli-client-dry-run", "true");

    let output = kiri_in(
        &data_home,
        &["launch", "main", "--client", "Alice", "--dry-run"],
    );

    assert!(stdout(&output).contains("--username Alice "));
    assert!(!data_home_clients(&data_home).exists());
}

#[test]
fn a_client_name_has_to_be_a_player_name() {
    let data_home = data_home_with_game("cli-client-name", "true");

    let output = kiri_in(&data_home, &["launch", "main", "--client", "../Alice"]);

    assert!(!output.status.success());
    assert!(!data_home_clients(&data_home).exists());
}

#[test]
fn a_server_reports_when_players_can_join_and_reads_commands() {
    let data_home = data_home_with_server("cli-server-ready");
    accept_eula(&data_home, "server");
    let mut kiri = start(&data_home, &["launch", "server", "--json"]);
    let mut lines = BufReader::new(kiri.stdout.take().unwrap()).lines();
    let mut next = || serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap();

    assert_eq!(next()["instance"], "server");
    assert_eq!(next(), json!({"event": "ready", "port": 25570}));
    kiri.stdin
        .take()
        .unwrap()
        .write_all(b"say hi\nstop\n")
        .unwrap();
    let output = kiri.wait_with_output().unwrap();

    assert!(output.status.success());
    assert!(stderr(&output).contains("got say hi"));
    assert!(lines.next().is_none());
}

#[test]
fn a_server_without_an_accepted_eula_does_not_start() {
    let data_home = data_home_with_server("cli-server-eula");

    let output = kiri_in(&data_home, &["launch", "server"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("https://aka.ms/MinecraftEULA"));
    assert!(!stdout(&output).contains("Starting Minecraft server"));
}

#[cfg(target_os = "linux")]
#[test]
fn the_eula_is_asked_for_once_in_a_terminal() {
    let data_home = data_home_with_server("cli-server-eula-terminal");
    let launch = ["launch", "server"];

    let (declined, _) = run_pty(
        &data_home,
        &launch,
        "wait_for('Do you accept'); send(b'n\\n')",
    );
    let (accepted, _) = run_pty(
        &data_home,
        &launch,
        "wait_for('Do you accept'); send(b'y\\n'); wait_for('Done ('); send(b'stop\\n')",
    );
    let (later, text) = run_pty(&data_home, &launch, "wait_for('Done ('); send(b'stop\\n')");

    assert_eq!([declined, accepted, later], [1, 0, 0]);
    assert!(!text.contains("Do you accept"));
}

#[test]
fn a_server_takes_no_flags_of_a_client() {
    let data_home = data_home_with_server("cli-server-flags");

    let output = kiri_in(&data_home, &["launch", "server", "--headless"]);

    assert!(stderr(&output).contains("--headless cannot be used with a server"));
}

#[test]
fn a_shell_without_a_terminal_refuses_a_server() {
    let data_home = data_home_with_server("cli-server-piped-shell");
    accept_eula(&data_home, "server");

    let output = kiri_with_input(&data_home, "launch server\ninstance list\n");

    assert!(stderr(&output).contains("outside the shell"));
    assert!(stdout(&output).contains("vanilla server"));
}

#[test]
fn the_options_of_a_server_are_its_properties() {
    let data_home = data_home_with_server("cli-server-properties");

    let set = kiri_in(
        &data_home,
        &["options", "set", "server", "server-port", "25571"],
    );
    let list = kiri_in(&data_home, &["options", "list", "server"]);
    let default = kiri_in(&data_home, &["options", "save-default", "server"]);

    assert!(set.status.success(), "{}", stderr(&set));
    let rows: Vec<Vec<String>> = stdout(&list)
        .lines()
        .map(|line| line.split_whitespace().map(str::to_owned).collect())
        .collect();
    assert_eq!(
        rows,
        [
            ["server-ip", "127.0.0.1"],
            ["online-mode", "false"],
            ["white-list", "false"],
            ["server-port", "25571"]
        ]
    );
    assert!(stderr(&default).contains("server is a server"));
}

#[test]
fn a_migration_does_not_pretend_to_back_up_the_world_of_a_server() {
    let data_home = data_home_with_server("cli-server-migrate-backup");

    let output = kiri_in(
        &data_home,
        &["instance", "migrate", "server", "1.0", "--backup"],
    );

    assert!(!output.status.success());
    assert!(stderr(&output).contains("does not cover the world of a server"));
}

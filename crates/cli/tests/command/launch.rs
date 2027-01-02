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

const LEVEL_DAT: &[u8] = &[
    31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 227, 98, 96, 224, 98, 96, 113, 73, 44, 73, 228, 96, 224,
    244, 73, 45, 75, 205, 241, 75, 204, 77, 101, 224, 40, 46, 45, 42, 203, 44, 75, 204, 97, 96, 0,
    0, 22, 87, 195, 53, 34, 0, 0, 0,
];

#[test]
fn a_server_migration_backs_up_its_world_and_properties() {
    let data_home = data_home_with_server("cli-server-migrate-backup");
    let world_dir = instance_dir(&data_home, "server").join(".minecraft/world");
    fs::create_dir_all(&world_dir).unwrap();
    fs::write(world_dir.join("level.dat"), LEVEL_DAT).unwrap();

    let output = kiri_in(
        &data_home,
        &["instance", "migrate", "server", "1.0", "--backup"],
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(out.contains("backed up world"));
    assert!(out.contains("backed up config"));
}

#[test]
fn a_running_instance_blocks_backups_exports_and_copies() {
    let data_home = data_home_with_game("cli-running-safeguards", "echo ready; read -r _");
    let world_dir = instance_dir(&data_home, "main").join(".minecraft/saves/world");
    fs::create_dir_all(&world_dir).unwrap();
    fs::write(world_dir.join("level.dat"), LEVEL_DAT).unwrap();
    fs::write(
        instance_dir(&data_home, "main").join(".minecraft/options.txt"),
        "fov:1.0\n",
    )
    .unwrap();
    let mut running = start(&data_home, &["launch", "main", "--json"]);
    let mut info = String::new();
    BufReader::new(running.stdout.as_mut().unwrap())
        .read_line(&mut info)
        .unwrap();

    let world_zip = data_home.join("world.zip");
    let inst_zip = data_home.join("inst.zip");
    let pack = data_home.join("pack.mrpack");
    let checks = [
        vec!["backup", "world", "create", "main", "world"],
        vec!["backup", "config", "create", "main"],
        vec![
            "world",
            "export",
            "main",
            "world",
            world_zip.to_str().unwrap(),
        ],
        vec!["world", "copy", "main", "world", "main", "copy"],
        vec!["instance", "duplicate", "main", "dup"],
        vec!["instance", "export", "main", inst_zip.to_str().unwrap()],
        vec!["modpack", "export", "main", pack.to_str().unwrap()],
    ];
    for args in checks {
        let output = kiri_in(&data_home, &args);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains("is running"),
            "{args:?}: {}",
            stderr(&output)
        );
    }

    running.stdin.take().unwrap().write_all(b"\n").unwrap();
    assert!(running.wait().unwrap().success());
}

#[test]
fn client_lifecycle_lists_reads_game_files_and_protects_running_clients() {
    let data_home = data_home_with_game("cli-client-lifecycle", "echo ready; read -r _");
    let mut running = start(
        &data_home,
        &["launch", "main", "--client", "Alice", "--json"],
    );
    let mut line = String::new();
    BufReader::new(running.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();

    let alice_dir = data_home_clients(&data_home).join("Alice");
    for (dir, file, body) in [
        ("logs", "latest.log", "alice log\n"),
        ("crash-reports", "crash-1.txt", "alice crash\n"),
        ("screenshots", "shot.png", "png"),
    ] {
        fs::create_dir_all(alice_dir.join(dir)).unwrap();
        fs::write(alice_dir.join(dir).join(file), body).unwrap();
    }

    let listed = kiri_in(&data_home, &["client", "list", "main"]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    assert_eq!(stdout(&listed).trim(), "Alice");

    let log_view = kiri_in(&data_home, &["log", "view", "main", "--client", "Alice"]);
    assert!(log_view.status.success(), "{}", stderr(&log_view));
    assert_eq!(stdout(&log_view), "alice log\n");

    let crash_view = kiri_in(&data_home, &["crash", "view", "main", "--client", "Alice"]);
    assert!(crash_view.status.success(), "{}", stderr(&crash_view));
    assert_eq!(stdout(&crash_view), "alice crash\n");

    let shot_out = data_home.join("shot.png");
    let shot_export = kiri_in(
        &data_home,
        &[
            "screenshot",
            "export",
            "main",
            "shot.png",
            shot_out.to_str().unwrap(),
            "--client",
            "Alice",
        ],
    );
    assert!(shot_export.status.success(), "{}", stderr(&shot_export));
    assert_eq!(fs::read_to_string(shot_out).unwrap(), "png");

    let blocked = kiri_in(&data_home, &["client", "remove", "main", "Alice", "--yes"]);
    assert!(!blocked.status.success());
    assert!(stderr(&blocked).contains("already running"));

    running.stdin.take().unwrap().write_all(b"\n").unwrap();
    assert!(running.wait().unwrap().success());

    let removed = kiri_in(&data_home, &["client", "remove", "main", "Alice", "--yes"]);
    assert!(removed.status.success(), "{}", stderr(&removed));
    let empty = kiri_in(&data_home, &["client", "list", "main"]);
    assert!(stdout(&empty).contains("no clients"));
}

#[test]
fn server_worlds_backups_and_datapacks_work_end_to_end() {
    let data_home = data_home_with_server("cli-server-world-e2e");
    let source = data_home.join("source-map");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("level.dat"), LEVEL_DAT).unwrap();

    let imported = kiri_in(
        &data_home,
        &["world", "import", "server", source.to_str().unwrap()],
    );
    assert!(imported.status.success(), "{}", stderr(&imported));

    let world_dir = instance_dir(&data_home, "server").join(".minecraft/world");
    assert!(world_dir.join("level.dat").is_file());

    let listed = kiri_in(&data_home, &["world", "list", "server"]);
    assert!(stdout(&listed).contains("world"));
    assert!(stdout(&listed).contains("survival"));

    let exported = data_home.join("srv-world.zip");
    let export_out = kiri_in(
        &data_home,
        &[
            "world",
            "export",
            "server",
            "world",
            exported.to_str().unwrap(),
        ],
    );
    assert!(export_out.status.success(), "{}", stderr(&export_out));
    assert!(exported.is_file());

    let copy_out = kiri_in(
        &data_home,
        &["world", "copy", "server", "world", "server", "alt"],
    );
    assert!(copy_out.status.success(), "{}", stderr(&copy_out));
    let rename_out = kiri_in(
        &data_home,
        &["world", "rename", "server", "alt", "BackupCopy"],
    );
    assert!(rename_out.status.success(), "{}", stderr(&rename_out));

    let dp = data_home.join("pack.zip");
    fs::write(&dp, "dp").unwrap();
    let dp_add = kiri_in(
        &data_home,
        &["datapack", "add", "server", "world", dp.to_str().unwrap()],
    );
    assert!(dp_add.status.success(), "{}", stderr(&dp_add));
    let dp_list = kiri_in(&data_home, &["datapack", "list", "server", "world"]);
    assert!(stdout(&dp_list).contains("pack"));

    let bak = kiri_in(
        &data_home,
        &["backup", "world", "create", "server", "world", "snap"],
    );
    assert!(bak.status.success(), "{}", stderr(&bak));
    let bak_list = kiri_in(&data_home, &["backup", "world", "list", "server"]);
    assert!(stdout(&bak_list).contains("snap"));

    let rm = kiri_in(&data_home, &["world", "remove", "server", "world", "--yes"]);
    assert!(rm.status.success(), "{}", stderr(&rm));
    assert!(!world_dir.exists());

    let restore = kiri_in(
        &data_home,
        &[
            "backup", "world", "restore", "server", "world", "snap", "--yes",
        ],
    );
    assert!(restore.status.success(), "{}", stderr(&restore));
    assert!(world_dir.join("level.dat").is_file());
}

#[cfg(unix)]
mod background {
    use std::{
        fs,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    };

    use serde_json::Value;

    use super::*;

    struct StopAllGuard(PathBuf);

    impl Drop for StopAllGuard {
        fn drop(&mut self) {
            let _ = kiri_in(&self.0, &["stop", "--all", "--force"]);
        }
    }

    fn wait_for_file(path: &Path) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !path.is_file() {
            assert!(Instant::now() < deadline, "timed out waiting for {path:?}");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    fn wait_for_log_containing(data_home: &Path, instance: &str, needle: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let output = kiri_in(data_home, &["logs", instance]);
            let text = stdout(&output);
            if output.status.success() && text.contains(needle) {
                return text;
            }

            assert!(
                Instant::now() < deadline,
                "timed out waiting for {needle:?} in logs: stdout={text:?} stderr={:?}",
                stderr(&output)
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[test]
    fn background_server_lifecycle_supports_ps_logs_safeguards_and_stop() {
        let data_home = data_home_with_installable_version("cli-bg-server-lifecycle");
        let java = write_script(
            &data_home,
            "java",
            "trap 'echo shutting-down; echo x > saved; exit 0' TERM\n\
             echo '[Server thread/INFO]: server-out'\n\
             echo 'server-err' >&2\n\
             echo ok > ready\n\
             sleep 30",
        );
        create_server_with_java(&data_home, java.to_str().unwrap());
        accept_eula(&data_home, "server");
        let _guard = StopAllGuard(data_home.clone());

        let launched = kiri_in(&data_home, &["launch", "server", "--background"]);
        assert!(launched.status.success(), "{}", stderr(&launched));
        assert!(
            stdout(&launched).contains("launched server"),
            "{}",
            stdout(&launched)
        );
        assert!(stdout(&launched).contains("pid "), "{}", stdout(&launched));

        let game_dir = instance_dir(&data_home, "server").join(".minecraft");
        wait_for_file(&game_dir.join("ready"));

        let ps = kiri_in(&data_home, &["ps"]);
        assert!(ps.status.success(), "{}", stderr(&ps));
        let ps_out = stdout(&ps);
        assert!(ps_out.contains("server"), "{ps_out}");
        assert!(ps_out.contains("background"), "{ps_out}");

        let rm_blocked = kiri_in(&data_home, &["instance", "remove", "server", "--yes"]);
        assert!(!rm_blocked.status.success());
        assert!(stderr(&rm_blocked).contains("is running"));

        let logs = wait_for_log_containing(&data_home, "server", "server-err");
        assert!(logs.contains("server-out"), "{logs}");
        assert!(logs.contains("server-err"), "{logs}");

        let stopped = kiri_in(&data_home, &["stop", "server"]);
        assert!(stopped.status.success(), "{}", stderr(&stopped));
        assert!(
            stdout(&stopped).contains("stopped server"),
            "{}",
            stdout(&stopped)
        );
        assert!(game_dir.join("saved").is_file());

        let empty_ps = kiri_in(&data_home, &["ps"]);
        assert!(stdout(&empty_ps).contains("no running instances"));

        let after_logs = kiri_in(&data_home, &["logs", "server"]);
        assert!(after_logs.status.success(), "{}", stderr(&after_logs));
        assert!(
            stdout(&after_logs).contains("shutting-down"),
            "{}",
            stdout(&after_logs)
        );

        let removed = kiri_in(&data_home, &["instance", "remove", "server", "--yes"]);
        assert!(removed.status.success(), "{}", stderr(&removed));
    }

    #[test]
    fn multiple_background_clients_disambiguate_stop_and_support_stop_all_force() {
        let data_home = data_home_with_game(
            "cli-bg-clients-stop",
            "echo \"hello $1\"; echo ok > ready; sleep 30",
        );
        let _guard = StopAllGuard(data_home.clone());

        assert!(
            kiri_in(
                &data_home,
                &["launch", "main", "--client", "Alice", "--background"]
            )
            .status
            .success()
        );
        assert!(
            kiri_in(
                &data_home,
                &["launch", "main", "--client", "Bob", "--background"]
            )
            .status
            .success()
        );
        wait_for_file(&data_home_clients(&data_home).join("Alice/ready"));
        wait_for_file(&data_home_clients(&data_home).join("Bob/ready"));

        let ps = kiri_in(&data_home, &["ps", "main"]);
        let ps_out = stdout(&ps);
        assert!(ps_out.contains("client Alice"), "{ps_out}");
        assert!(ps_out.contains("client Bob"), "{ps_out}");

        let ambiguous = kiri_in(&data_home, &["stop", "main"]);
        assert!(!ambiguous.status.success());
        assert!(stderr(&ambiguous).contains("pass --client <name> or --all"));

        let stop_alice = kiri_in(
            &data_home,
            &["stop", "main", "--client", "Alice", "--force"],
        );
        assert!(stop_alice.status.success(), "{}", stderr(&stop_alice));
        assert!(stdout(&stop_alice).contains("killed main (client Alice)"));

        let stop_bob = kiri_in(&data_home, &["stop", "main"]);
        assert!(stop_bob.status.success(), "{}", stderr(&stop_bob));
        assert!(stdout(&stop_bob).contains("stopped main (client Bob)"));

        let stuck_home = data_home_with_game(
            "cli-bg-stop-all-force",
            "trap '' TERM; echo ok > ready; sleep 30",
        );
        let _stuck_guard = StopAllGuard(stuck_home.clone());
        assert!(
            kiri_in(&stuck_home, &["launch", "main", "--background"])
                .status
                .success()
        );
        wait_for_file(&instance_dir(&stuck_home, "main").join(".minecraft/ready"));

        let stop_all = kiri_in(&stuck_home, &["stop", "--all", "--force"]);
        assert!(stop_all.status.success(), "{}", stderr(&stop_all));
        assert!(
            stdout(&stop_all).contains("killed main"),
            "{}",
            stdout(&stop_all)
        );
        assert!(stdout(&kiri_in(&stuck_home, &["ps"])).contains("no running instances"));
    }

    #[test]
    fn logs_follow_streams_lines_and_exits_when_process_ends() {
        let data_home = data_home_with_game(
            "cli-bg-logs-follow",
            "echo first; echo second; while [ ! -e release ]; do sleep 0.05; done; echo third",
        );
        let _guard = StopAllGuard(data_home.clone());

        let launched = kiri_in(&data_home, &["launch", "main", "--background"]);
        assert!(launched.status.success(), "{}", stderr(&launched));

        wait_for_log_containing(&data_home, "main", "second");
        let mut follow = start(&data_home, &["log", "follow", "main", "--lines", "1"]);
        let mut lines = BufReader::new(follow.stdout.take().unwrap()).lines();
        let existing = lines.next().unwrap().unwrap();
        assert!(existing.contains("second"), "{existing}");

        fs::write(
            instance_dir(&data_home, "main").join(".minecraft/release"),
            "",
        )
        .unwrap();

        let streamed: Vec<String> = lines.map(Result::unwrap).collect();
        assert!(
            matches!(streamed.as_slice(), [line] if line.contains("third")),
            "{streamed:?}"
        );
        assert!(follow.wait().unwrap().success());
    }

    #[test]
    fn piped_shell_allows_background_server_and_foreground_shows_in_ps() {
        let data_home = data_home_with_server("cli-bg-shell-and-fg");
        accept_eula(&data_home, "server");
        let java = write_script(&data_home, "java", "echo ok > ready; sleep 30");
        assert!(
            kiri_in(
                &data_home,
                &["instance", "edit", "server", "java", java.to_str().unwrap()]
            )
            .status
            .success()
        );
        let _guard = StopAllGuard(data_home.clone());

        let shell_out = kiri_with_input(&data_home, "launch server --background\nps\n");
        assert!(shell_out.status.success(), "{}", stderr(&shell_out));
        assert!(
            stdout(&shell_out).contains("launched server"),
            "{}",
            stdout(&shell_out)
        );
        assert!(
            stdout(&shell_out).contains("background"),
            "{}",
            stdout(&shell_out)
        );

        let stopped = kiri_in(&data_home, &["stop", "server", "--force"]);
        assert!(stopped.status.success(), "{}", stderr(&stopped));

        let fg_home = data_home_with_game("cli-fg-ps-stop", "echo ok > ready; sleep 30");
        let _fg_guard = StopAllGuard(fg_home.clone());
        let mut fg = start(&fg_home, &["launch", "main", "--json"]);
        let mut info = String::new();
        BufReader::new(fg.stdout.as_mut().unwrap())
            .read_line(&mut info)
            .unwrap();
        assert!(info.contains("\"instance\":\"main\""), "{info}");
        wait_for_file(&instance_dir(&fg_home, "main").join(".minecraft/ready"));

        let ps = kiri_in(&fg_home, &["ps", "--json"]);
        assert!(ps.status.success(), "{}", stderr(&ps));
        let items: Value = serde_json::from_str(&stdout(&ps)).unwrap();
        assert_eq!(items.as_array().unwrap().len(), 1);
        assert_eq!(items[0]["background"], false);

        let stopped = kiri_in(&fg_home, &["stop", "main"]);
        assert!(stopped.status.success(), "{}", stderr(&stopped));
        let _ = fg.wait_with_output().unwrap();
        let _ = fs::remove_file(instance_dir(&fg_home, "main").join(".minecraft/ready"));
    }

    #[test]
    fn running_instance_blocks_removal_of_its_managed_java_runtime() {
        let data_home = data_home_with_game("cli-runtime-in-use", "echo ok > ready; sleep 30");
        let runtime_java = data_home.join("kiri/runtimes/java-runtime-delta/bin/java");
        fs::create_dir_all(runtime_java.parent().unwrap()).unwrap();
        let orig_java = data_home.join("java");
        fs::copy(&orig_java, &runtime_java).unwrap();
        assert!(
            kiri_in(
                &data_home,
                &[
                    "instance",
                    "edit",
                    "main",
                    "java",
                    runtime_java.to_str().unwrap()
                ]
            )
            .status
            .success()
        );
        let _guard = StopAllGuard(data_home.clone());

        let launched = kiri_in(&data_home, &["launch", "main", "--offline", "--background"]);
        assert!(launched.status.success(), "{}", stderr(&launched));
        wait_for_file(&instance_dir(&data_home, "main").join(".minecraft/ready"));

        let blocked = kiri_in(
            &data_home,
            &["java", "remove", "java-runtime-delta", "--yes"],
        );
        assert!(!blocked.status.success());
        assert!(
            stderr(&blocked).contains("in use by a running instance"),
            "{}",
            stderr(&blocked)
        );
        assert!(data_home.join("kiri/runtimes/java-runtime-delta").is_dir());

        let stopped = kiri_in(&data_home, &["stop", "main", "--force"]);
        assert!(stopped.status.success(), "{}", stderr(&stopped));

        let removed = kiri_in(
            &data_home,
            &["java", "remove", "java-runtime-delta", "--yes"],
        );
        assert!(removed.status.success(), "{}", stderr(&removed));
        assert!(!data_home.join("kiri/runtimes/java-runtime-delta").exists());
    }
}

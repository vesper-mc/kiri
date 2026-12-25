mod common;

use std::fs;

use common::*;

#[test]
fn versions_lists_releases_by_default() {
    let output = kiri_with_fresh_manifest_cache("cli-versions-default", &["versions"]);

    assert!(output.status.success());
    let listing = stdout(&output);
    assert_eq!(listing.lines().count(), 1);
    assert!(listing.starts_with("1.20.1 "));
    assert!(listing.contains("release"));
    assert!(listing.trim_end().ends_with("2023-06-12"));
}

#[test]
fn versions_can_list_snapshots() {
    let output = kiri_with_fresh_manifest_cache("cli-versions-snapshot", &["versions", "snapshot"]);

    assert!(output.status.success());
    assert!(stdout(&output).starts_with("24w14a "));
    assert_eq!(stdout(&output).lines().count(), 1);
}

#[test]
fn versions_can_list_everything_newest_first() {
    let output = kiri_with_fresh_manifest_cache("cli-versions-all", &["versions", "all"]);

    assert!(output.status.success());
    let ids: Vec<_> = stdout(&output)
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect();
    assert_eq!(ids, ["24w14a", "1.20.1", "b1.7.3"]);
}

#[test]
fn rejects_an_unknown_version_filter() {
    let output = kiri(&["versions", "nightly"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("Incorrect argument for command at position 9"));
}

#[test]
fn version_flag_prints_the_version_wherever_it_is() {
    let output = kiri(&["versions", "-V"]);

    assert!(output.status.success());
    assert!(stdout(&output).starts_with("kiri "));
}

#[test]
fn verbosity_flags_may_come_before_or_after_the_command() {
    let before = kiri(&["-v", "help"]);
    let after = kiri(&["help", "-vv"]);

    assert!(before.status.success());
    assert!(after.status.success());
    assert!(stdout(&before).contains("List available Minecraft versions"));
    assert!(stdout(&after).contains("List available Minecraft versions"));
}

#[test]
fn help_lists_the_commands() {
    let output = kiri(&["--help"]);
    let help = stdout(&output);

    assert!(output.status.success());
    [
        "versions", "loaders", "instance", "account", "login", "launch", "run",
    ]
    .iter()
    .for_each(|command| assert!(help.contains(command), "missing {command}"));
}

#[test]
fn instance_add_suggests_similar_versions_for_an_unknown_one() {
    let output = kiri_with_fresh_manifest_cache(
        "cli-create-similar",
        &["instance", "add", "main", "1.20.2"],
    );

    assert!(!output.status.success());
    assert!(stderr(&output).contains("version not found: 1.20.2"));
    assert!(stderr(&output).contains("similar versions:\n  1.20.1"));
}

#[test]
fn instance_add_lists_the_latest_releases_when_nothing_is_similar() {
    let output =
        kiri_with_fresh_manifest_cache("cli-create-latest", &["instance", "add", "main", "9.9"]);

    assert!(stderr(&output).contains("latest release 1.20.1, latest snapshot 24w14a"));
}

#[test]
fn instance_add_without_a_version_lists_the_latest_ones() {
    let output = kiri_with_fresh_manifest_cache("cli-create-none", &["instance", "add", "main"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("no version given"));
    assert!(stderr(&output).contains("recent releases:\n  1.20.1"));
}

#[test]
fn run_without_a_version_lists_the_latest_ones() {
    let output = kiri_with_fresh_manifest_cache("cli-run-none", &["run"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("no version given"));
    assert!(stderr(&output).contains("recent releases:\n  1.20.1"));
}

#[test]
fn run_reports_an_unknown_version_and_creates_no_instance() {
    let data_home = data_home_with_installable_version("cli-run-unknown");

    let output = kiri_in(&data_home, &["run", "9.9"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("version not found: 9.9"));
    assert!(!is_instance(&data_home, "9.9"));
}

#[test]
fn run_launches_the_instance_named_after_the_version() {
    let data_home = data_home_with_installable_version("cli-run-existing");
    let java = write_pwd_java(&data_home, "java");
    let java = java.to_str().unwrap();
    create_named_instance_with_java(&data_home, "1.0", java, &[]);

    let output = kiri_in(&data_home, &["run", "1.0"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let directory = instance_dir(&data_home, "1.0").join(".minecraft");
    assert!(stdout(&output).ends_with(&format!("{}\n", directory.display())));
}

#[test]
fn run_refuses_an_instance_of_that_name_with_another_version() {
    let data_home = data_home_with_installable_version("cli-run-other-version");
    let java = write_pwd_java(&data_home, "java");
    create_named_instance_with_java(&data_home, "1.0", java.to_str().unwrap(), &[]);
    let file = instance_dir(&data_home, "1.0").join("instance.json");
    fs::write(
        &file,
        fs::read_to_string(&file)
            .unwrap()
            .replace(r#""version": "1.0""#, r#""version": "2.0""#),
    )
    .unwrap();

    let output = kiri_in(&data_home, &["run", "1.0"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("instance 1.0 already exists with version 2.0"));
}

#[test]
fn instance_add_installs_the_version_and_writes_the_instance() {
    let data_home = data_home_with_installable_version("cli-instance-create");

    let output = kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("installed 1.0 in "));
    assert!(stdout(&output).ends_with("created instance main (1.0)\n"));
    assert!(data_home.join("kiri/versions/1.0/1.0.jar").is_file());
    assert!(instance_dir(&data_home, "main").join(".minecraft").is_dir());
    assert!(
        instance_dir(&data_home, "main")
            .join("instance.json")
            .is_file()
    );
}

#[test]
fn instance_add_refuses_an_existing_name() {
    let data_home = data_home_with_installable_version("cli-instance-create-twice");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    let output = kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("instance already exists: main"));
}

#[test]
fn instance_add_rejects_an_unknown_version_before_creating_anything() {
    let data_home = data_home_with_installable_version("cli-instance-create-unknown");

    let output = kiri_in(&data_home, &["instance", "add", "main", "9.9"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("version not found: 9.9"));
    assert!(!data_home.join("kiri/instances").exists());
}

#[test]
fn an_instance_with_an_unusual_name_can_be_added_renamed_and_launched() {
    let data_home = data_home_with_installable_version("cli-instance-any-name");
    let java = write_pwd_java(&data_home, "java");
    create_named_instance_with_java(&data_home, "../escape 🌲", java.to_str().unwrap(), &[]);
    let directory = instance_dir(&data_home, "../escape 🌲");

    let renamed = kiri_in(
        &data_home,
        &["instance", "edit", "../ESCAPE 🌲", "name", "Mein Wald"],
    );
    let launched = kiri_in(&data_home, &["launch", "mein wald"]);

    assert_eq!(
        stdout(&renamed),
        "renamed instance ../escape 🌲 to Mein Wald\n"
    );
    assert_eq!(instance_dir(&data_home, "Mein Wald"), directory);
    assert!(launched.status.success(), "{}", stderr(&launched));
    let id = directory.file_name().unwrap().to_str().unwrap();
    assert!(
        forward_slashes(&stdout(&launched)).ends_with(&format!("kiri/instances/{id}/.minecraft\n"))
    );
}

#[test]
fn a_broken_instance_is_reported_and_the_others_still_work() {
    let data_home = data_home_with_installable_version("cli-instance-broken");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);
    let broken = data_home.join("kiri/instances/broken");
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join("instance.json"), "{ nope").unwrap();

    let output = kiri_in(&data_home, &["instance", "list"]);

    assert!(output.status.success());
    assert_eq!(stdout(&output), "main  1.0  vanilla\n");
    assert!(stderr(&output).contains("cannot read instance broken"));
}

#[test]
fn world_backups_survive_their_instance_and_can_be_adopted() {
    let data_home = data_home_with_installable_version("cli-backup-adopt");
    kiri_in(&data_home, &["instance", "add", "old", "1.0"]);
    kiri_in(&data_home, &["instance", "add", "new", "1.0"]);
    let world = instance_dir(&data_home, "old").join(".minecraft/saves/survival");
    fs::create_dir_all(&world).unwrap();
    fs::write(world.join("level.dat"), "level").unwrap();
    kiri_in(
        &data_home,
        &["backup", "world", "create", "old", "survival", "snap"],
    );
    kiri_in(&data_home, &["instance", "remove", "old", "--yes"]);

    let removed = kiri_in(&data_home, &["backup", "world", "removed"]);
    let adopted = kiri_in(&data_home, &["backup", "world", "adopt", "old", "new"]);
    let restored = kiri_in(
        &data_home,
        &["backup", "world", "restore", "new", "survival", "snap"],
    );

    assert!(stdout(&removed).starts_with("old  survival  snap  "));
    assert_eq!(
        stdout(&adopted),
        "moved 1 world backup(s) to new (from removed instance old)\n"
    );
    assert!(restored.status.success(), "{}", stderr(&restored));
    assert!(
        instance_dir(&data_home, "new")
            .join(".minecraft/saves/survival/level.dat")
            .is_file()
    );
}

#[test]
fn instance_list_prints_nothing_without_instances() {
    let data_home = data_home_with_installable_version("cli-instance-list-empty");

    let output = kiri_in(&data_home, &["instance", "list"]);

    assert!(output.status.success());
    assert_eq!(stdout(&output), "");
}

#[test]
fn instance_list_prints_aligned_columns_in_alphabetical_order() {
    let data_home = data_home_with_installable_version("cli-instance-list");
    kiri_in(&data_home, &["instance", "add", "zeta", "1.0"]);
    kiri_in(&data_home, &["instance", "add", "Alpha-long", "1.0"]);

    let output = kiri_in(&data_home, &["instance", "list"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "Alpha-long  1.0  vanilla\nzeta        1.0  vanilla\n"
    );
}

#[test]
fn instance_clear_removes_every_instance_but_keeps_the_versions() {
    let data_home = data_home_with_installable_version("cli-instance-clear");
    kiri_in(&data_home, &["instance", "add", "a", "1.0"]);
    kiri_in(&data_home, &["instance", "add", "b", "1.0"]);

    let output = kiri_in(&data_home, &["instance", "clear", "--yes"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "removed 2 instance(s)\n");
    assert!(!is_instance(&data_home, "a"));
    assert!(data_home.join("kiri/versions/1.0/1.0.jar").is_file());
}

#[test]
fn removing_without_yes_and_without_a_terminal_changes_nothing() {
    let data_home = data_home_with_installable_version("cli-instance-remove-no-yes");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    let removed = kiri_in(&data_home, &["instance", "remove", "main"]);
    let cleared = kiri_in(&data_home, &["instance", "clear"]);

    assert!(!removed.status.success());
    assert!(stderr(&removed).contains("Pass --yes"));
    assert!(!cleared.status.success());
    assert!(instance_dir(&data_home, "main").is_dir());
}

#[test]
fn instance_remove_deletes_the_instance() {
    let data_home = data_home_with_installable_version("cli-instance-delete");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    let output = kiri_in(&data_home, &["instance", "remove", "main", "--yes"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "removed instance main\n");
    assert!(!is_instance(&data_home, "main"));
    assert!(data_home.join("kiri/versions/1.0/1.0.jar").is_file());
}

#[test]
fn instance_remove_reports_a_missing_instance() {
    let data_home = data_home_with_installable_version("cli-instance-delete-missing");

    let output = kiri_in(&data_home, &["instance", "remove", "ghost", "--yes"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("instance not found: ghost"));
}

#[test]
fn instance_add_stores_the_launch_settings() {
    let data_home = data_home_with_installable_version("cli-instance-create-settings");

    create_instance_with_java(
        &data_home,
        "/opt/java/bin/java",
        &[
            &["memory", "2048"],
            &["jvm-args", "-Dfoo=bar", "-XX:+UseZGC"],
        ],
    );

    let stored: serde_json::Value = serde_json::from_slice(
        &fs::read(instance_dir(&data_home, "main").join("instance.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        stored,
        serde_json::json!({
            "name": "main",
            "version": "1.0",
            "jvmArgs": ["-Dfoo=bar", "-XX:+UseZGC"],
            "maxMemoryMib": 2048,
            "javaPath": "/opt/java/bin/java",
        })
    );
}

#[test]
fn launch_reports_a_missing_instance() {
    let data_home = data_home_with_installable_version("cli-launch-missing");

    let output = kiri_in(&data_home, &["launch", "ghost"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("instance not found: ghost"));
    assert!(stderr(&output).contains("there are no instances yet"));
}

#[test]
fn launch_suggests_the_instance_with_a_similar_name() {
    let data_home = data_home_with_installable_version("cli-launch-similar");
    create_instance_with_java(&data_home, "/bin/true", &[]);

    let output = kiri_in(&data_home, &["launch", "mai"]);

    assert!(stderr(&output).contains("similar instances:\n  main  1.0  vanilla"));
}

#[test]
fn launch_dry_run_prints_the_command_without_running_it() {
    let data_home = data_home_with_installable_version("cli-launch-dry-run");
    let marker = data_home.join("ran");
    let java = write_marker_java(&data_home, "java", &marker);
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[&["memory", "512"]]);

    let output = kiri_in(&data_home, &["launch", "main", "--dry-run"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let line = stdout(&output);
    assert_eq!(line.lines().count(), 1);
    assert!(line.starts_with(&format!(
        "{} -Xmx512M ",
        shell_quote(&java.display().to_string())
    )));
    assert!(line.contains(" -cp "));
    assert!(forward_slashes(&line).contains("kiri/versions/1.0/1.0.jar"));
    assert!(line.contains(" Main --username Player "));
    assert!(!marker.exists());
}

#[test]
fn launch_dry_run_quotes_what_a_shell_would_split() {
    let data_home = data_home_with_installable_version("cli-launch-quoting");
    let java = write_noop_java(&data_home, "my java");
    create_instance_with_java(
        &data_home,
        java.to_str().unwrap(),
        &[&["jvm-args", "-Dgreeting=it's here", ""]],
    );

    let output = kiri_in(&data_home, &["launch", "main", "--dry-run"]);

    let line = stdout(&output);
    assert!(
        line.starts_with(&format!("{} ", shell_quote(&java.display().to_string()))),
        "{line}"
    );
    assert!(line.contains(r#" '-Dgreeting=it'\''s here' '' "#), "{line}");
}

#[test]
fn launch_runs_java_in_the_game_directory_and_passes_its_output_through() {
    let data_home = data_home_with_installable_version("cli-launch-run");
    let java = write_pwd_and_echo_args_java(&data_home, "java");
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);

    let output = kiri_in(&data_home, &["launch", "main"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let lines: Vec<_> = stdout(&output).lines().map(str::to_owned).collect();
    assert_eq!(
        lines[0],
        instance_dir(&data_home, "main")
            .join(".minecraft")
            .display()
            .to_string()
    );
    assert!(lines[1].contains(" Main --username Player "), "{lines:?}");
}

#[test]
fn launch_exits_with_the_exit_code_of_the_game() {
    let data_home = data_home_with_installable_version("cli-launch-exit-code");
    let java = write_exit_java(&data_home, "java", 3);
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);

    let output = kiri_in(&data_home, &["launch", "main"]);

    assert_eq!(output.status.code(), Some(3));
}

#[cfg(unix)]
#[test]
fn launch_with_json_prints_only_the_process_to_stdout() {
    let data_home = data_home_with_installable_version("cli-launch-json");
    let java = write_script(&data_home, "java", "echo $$ > pid; echo from the game");
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);

    let output = kiri_in(&data_home, &["launch", "main", "--json"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let game_dir = instance_dir(&data_home, "main").join(".minecraft");
    let pid: u32 = fs::read_to_string(game_dir.join("pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(stdout(&output).lines().count(), 1);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&stdout(&output)).unwrap(),
        serde_json::json!({
            "instance": "main",
            "pid": pid,
            "process": "java",
            "gameDirectory": game_dir,
            "logFile": game_dir.join("logs/latest.log"),
        })
    );
    assert!(stderr(&output).contains("from the game"));
}

#[test]
fn run_with_json_keeps_the_installation_messages_off_stdout() {
    let data_home = data_home_with_installable_version("cli-run-json");

    let output = kiri_in(
        &data_home,
        &["run", "1.0", "--json", "--player", "not a name"],
    );

    assert!(!output.status.success());
    assert_eq!(stdout(&output), "");
    assert!(stderr(&output).contains("installed 1.0 in "));
    assert!(stderr(&output).contains("created instance 1.0"));
}

#[test]
fn launch_with_a_player_name_leaves_the_login_alone() {
    let data_home = data_home_with_installable_version("cli-launch-player");
    let java = write_echo_args_java(&data_home, "java");
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
    add_microsoft_account(&data_home, "Alexandra", "the-access-token");
    kiri_in(&data_home, &["login", "Alexandra"]);

    let output = kiri_in(&data_home, &["launch", "main", "--player", "Guest"]);
    let login = kiri_in(&data_home, &["login"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("--username Guest "));
    assert!(!stdout(&output).contains("the-access-token"));
    assert_eq!(stdout(&login), "logged in as Alexandra (microsoft)\n");
}

#[cfg(unix)]
#[test]
fn settings_for_a_single_launch_are_not_saved() {
    let data_home = data_home_with_installable_version("cli-launch-once");
    let java = write_script(&data_home, "java", "echo \"$GREETING $1\"");
    create_instance_with_java(
        &data_home,
        java.to_str().unwrap(),
        &[&["jvm-args", "-Da=1"]],
    );

    let once = kiri_in(
        &data_home,
        &[
            "launch",
            "main",
            "--env",
            "GREETING=hello there",
            "--jvm-arg",
            "-Db=2",
        ],
    );
    let later = kiri_in(&data_home, &["launch", "main"]);
    let shown = kiri_in(&data_home, &["instance", "edit", "main"]);

    assert_eq!(stdout(&once), "hello there -Da=1\n");
    assert_eq!(stdout(&later), " -Da=1\n");
    assert!(!stdout(&shown).contains("GREETING"));
    assert!(!stdout(&shown).contains("-Db=2"));
}

#[cfg(unix)]
#[test]
fn launch_reports_the_signal_that_killed_the_game() {
    let data_home = data_home_with_installable_version("cli-launch-killed-game");
    let java = write_script(&data_home, "java", "kill -KILL $$");
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);

    let output = kiri_in(&data_home, &["launch", "main"]);

    assert_eq!(output.status.code(), Some(137));
}

#[test]
fn launch_reports_a_java_that_cannot_be_started() {
    let data_home = data_home_with_installable_version("cli-launch-no-java");
    create_instance_with_java(&data_home, "/no/such/java", &[]);

    let output = kiri_in(&data_home, &["launch", "main"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("cannot start /no/such/java"));
}

#[test]
fn launch_prints_timing_and_trace_logs_command_without_dry_run_timing() {
    let data_home = data_home_with_installable_version("cli-launch-timing");
    let java = write_noop_java(&data_home, "java");
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);

    let dry_run = kiri_in(&data_home, &["launch", "main", "--dry-run"]);
    assert!(dry_run.status.success(), "{}", stderr(&dry_run));
    assert!(!stderr(&dry_run).contains("launched main in "));
    assert!(!stderr(&dry_run).contains("playing offline as "));

    let output = kiri_in(&data_home, &["-vv", "launch", "main"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("playing offline as Player"),
        "{}",
        stderr(&output)
    );
    assert!(
        stderr(&output).contains("launched main in "),
        "{}",
        stderr(&output)
    );
    assert!(
        stderr(&output).contains("launch command"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn config_applies_default_username_memory_and_data_dir() {
    let data_home = data_home_with_installable_version("cli-config");
    let java = write_noop_java(&data_home, "java");
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
    fs::write(
        data_home.join("kiri/config.json"),
        r#"{"defaultUsername":"Alex","defaultMemoryMib":3072}"#,
    )
    .unwrap();

    let dry_run = kiri_in(&data_home, &["launch", "main", "--dry-run"]);
    assert!(dry_run.status.success(), "{}", stderr(&dry_run));
    let line = stdout(&dry_run);
    assert!(line.contains("-Xmx3072M"), "{line}");
    assert!(line.contains("--username Alex"), "{line}");

    let redirected = data_home.join("redirected");
    fs::create_dir_all(&redirected).unwrap();
    fs::write(
        data_home.join("kiri/config.json"),
        serde_json::json!({ "dataDir": redirected }).to_string(),
    )
    .unwrap();
    let listed = kiri_in(&data_home, &["instance", "list"]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    assert_eq!(stdout(&listed), "");
}

#[test]
fn theme_generates_example_switches_bundled_and_loads_custom_theme() {
    let data_home = data_home_with_manifest("cli-themes");

    let initial = kiri_in(&data_home, &["theme"]);
    assert!(initial.status.success(), "{}", stderr(&initial));
    assert_eq!(stdout(&initial), "default (bundled)\n");
    assert!(data_home.join("kiri/themes/_example.json").is_file());

    let set_bundled = kiri_in(&data_home, &["theme", "catppuccin-mocha"]);
    assert!(set_bundled.status.success(), "{}", stderr(&set_bundled));
    assert_eq!(stdout(&set_bundled), "theme set to catppuccin-mocha\n");

    let shown = kiri_in(&data_home, &["theme"]);
    assert_eq!(stdout(&shown), "catppuccin-mocha (bundled)\n");

    fs::write(
        data_home.join("kiri/themes/ocean.json"),
        r##"{"prompt":"#00aaff","error":"#ff4444"}"##,
    )
    .unwrap();
    let set_custom = kiri_in(&data_home, &["theme", "ocean"]);
    assert!(set_custom.status.success(), "{}", stderr(&set_custom));
    assert_eq!(stdout(&set_custom), "theme set to ocean\n");

    let shown_custom = kiri_in(&data_home, &["theme"]);
    assert_eq!(stdout(&shown_custom), "ocean (custom)\n");

    let listed = kiri_in(&data_home, &["theme", "list"]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    assert!(stdout(&listed).contains("* ocean"));
    assert!(!stdout(&listed).contains("_example"));
}

#[test]
fn corrupt_config_fails_fast_and_names_config_file() {
    let data_home = data_home_with_manifest("cli-corrupt-config");
    let config_file = data_home.join("kiri/config.json");
    fs::write(&config_file, "{ invalid json").unwrap();

    let output = kiri_in(&data_home, &["versions"]);

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("config.json"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn mod_disable_list_and_enable_toggle_jars_in_place() {
    let data_home = data_home_with_installable_version("cli-mod-toggle");
    let add = kiri_in(&data_home, &["instance", "add", "main", "1.0"]);
    assert!(add.status.success(), "{}", stderr(&add));

    let instance = instance_dir(&data_home, "main");
    let mods_dir = instance.join(".minecraft/mods");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("sodium-0.5.8.jar"), b"sodium").unwrap();
    fs::write(mods_dir.join("manual.jar"), b"manual").unwrap();
    fs::write(
        instance.join("mods.json"),
        r#"[{"projectId":"p1","slug":"sodium","title":"Sodium","versionId":"v1","versionNumber":"0.5.8","filename":"sodium-0.5.8.jar","sha1":"0000000000000000000000000000000000000001","size":6,"dependency":false}]"#,
    )
    .unwrap();

    let disable_managed = kiri_in(&data_home, &["mod", "disable", "main", "sodium"]);
    assert!(
        disable_managed.status.success(),
        "{}",
        stderr(&disable_managed)
    );
    assert!(stdout(&disable_managed).contains("sodium disabled"));
    assert!(mods_dir.join("sodium-0.5.8.jar.disabled").is_file());

    let disable_unmanaged = kiri_in(&data_home, &["mod", "disable", "main", "manual.jar"]);
    assert!(
        disable_unmanaged.status.success(),
        "{}",
        stderr(&disable_unmanaged)
    );
    assert!(mods_dir.join("manual.jar.disabled").is_file());

    let listed = kiri_in(&data_home, &["mod", "list", "main"]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    let listing = stdout(&listed);
    assert!(
        listing.contains("sodium") && listing.contains("disabled"),
        "{listing}"
    );
    assert!(
        listing.contains("manual.jar") && listing.contains("unmanaged"),
        "{listing}"
    );

    let enable_managed = kiri_in(&data_home, &["mod", "enable", "main", "sodium"]);
    assert!(
        enable_managed.status.success(),
        "{}",
        stderr(&enable_managed)
    );
    assert!(stdout(&enable_managed).contains("sodium enabled"));
    assert!(mods_dir.join("sodium-0.5.8.jar").is_file());
    assert!(!mods_dir.join("sodium-0.5.8.jar.disabled").exists());

    let enable_again = kiri_in(&data_home, &["mod", "enable", "main", "sodium"]);
    assert!(enable_again.status.success(), "{}", stderr(&enable_again));
    assert!(stdout(&enable_again).contains("already enabled"));

    let remove_unmanaged = kiri_in(
        &data_home,
        &["mod", "remove", "main", "manual.jar.disabled"],
    );
    assert!(
        remove_unmanaged.status.success(),
        "{}",
        stderr(&remove_unmanaged)
    );
    assert!(stdout(&remove_unmanaged).contains("manual.jar"));
    assert!(!mods_dir.join("manual.jar.disabled").exists());
}

#[test]
fn clean_deletes_stored_files_once_no_instance_lists_them() {
    let data_home = data_home_with_installable_version("cli-clean");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);
    let pack = data_home.join("My Pack.zip");
    fs::write(&pack, "pack").unwrap();

    let added = kiri_in(
        &data_home,
        &["resourcepack", "add", "main", pack.to_str().unwrap()],
    );
    let listed = kiri_in(&data_home, &["resourcepack", "list", "main"]);
    let kept = kiri_in(&data_home, &["clean"]);
    let installed = instance_dir(&data_home, "main").join(".minecraft/resourcepacks/My Pack.zip");
    assert_eq!(stdout(&added), "installed resource pack My Pack local\n");
    assert_eq!(stdout(&listed), "My Pack  local  My Pack.zip\n");
    assert_eq!(stdout(&kept), "removed 0 unused file(s) (0 B)\n");
    assert!(installed.is_file());

    kiri_in(&data_home, &["resourcepack", "remove", "main", "My Pack"]);
    let cleaned = kiri_in(&data_home, &["clean"]);

    assert_eq!(stdout(&cleaned), "removed 1 unused file(s) (4 B)\n");
    assert!(!installed.exists());
    assert!(pack.is_file());
}

#[test]
fn worlds_can_be_exported_imported_copied_and_removed() {
    let data_home = data_home_with_installable_version("cli-world");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);
    let world = instance_dir(&data_home, "main").join(".minecraft/saves/w");
    fs::create_dir_all(&world).unwrap();
    fs::write(world.join("level.dat"), "unreadable, but still a world").unwrap();
    let archive = data_home.join("w.zip");
    let archive = archive.to_str().unwrap();

    let exported = kiri_in(&data_home, &["world", "export", "main", "w", archive]);
    let again = kiri_in(&data_home, &["world", "export", "main", "w", archive]);
    let asked = kiri_in(&data_home, &["world", "remove", "main", "w"]);
    let removed = kiri_in(&data_home, &["world", "remove", "main", "w", "--yes"]);
    let none = kiri_in(&data_home, &["world", "list", "main"]);
    let imported = kiri_in(&data_home, &["world", "import", "main", archive]);
    let listed = kiri_in(&data_home, &["world", "list", "main"]);

    assert!(stdout(&exported).starts_with("exported world w to "));
    assert!(stderr(&again).contains("already exists"));
    assert!(stderr(&asked).contains("Pass --yes"));
    assert_eq!(stdout(&removed), "removed world w\n");
    assert_eq!(stdout(&none), "no worlds\n");
    assert_eq!(stdout(&imported), "imported world w to main\n");
    assert_eq!(stdout(&listed), "w  w\n");
}

#[test]
fn servers_and_options_can_be_changed() {
    let data_home = data_home_with_installable_version("cli-server-options");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    kiri_in(
        &data_home,
        &["server", "add", "main", "My Server", "example.org"],
    );
    let servers = kiri_in(&data_home, &["server", "list", "main"]);
    kiri_in(&data_home, &["options", "set", "main", "fov", "1.0"]);
    kiri_in(&data_home, &["options", "save-default", "main"]);
    kiri_in(&data_home, &["instance", "add", "next", "1.0"]);
    let inherited = kiri_in(&data_home, &["options", "get", "next", "fov"]);
    kiri_in(&data_home, &["options", "clear-default"]);
    kiri_in(&data_home, &["instance", "add", "plain", "1.0"]);
    let plain = kiri_in(&data_home, &["options", "list", "plain"]);

    assert_eq!(stdout(&servers), "My Server  example.org\n");
    assert_eq!(stdout(&inherited), "fov  1.0\n");
    assert_eq!(stdout(&plain), "not set\n");
}

#[test]
fn logs_can_be_listed_viewed_and_exported() {
    let data_home = data_home_with_installable_version("cli-logs");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);
    let logs = instance_dir(&data_home, "main").join(".minecraft/logs");
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("latest.log"), "started\n").unwrap();

    let listed = kiri_in(&data_home, &["log", "list", "main"]);
    let viewed = kiri_in(&data_home, &["log", "view", "main"]);
    let exported = kiri_in(
        &data_home,
        &[
            "log",
            "export",
            "main",
            "latest.log",
            data_home.to_str().unwrap(),
        ],
    );
    let crash = kiri_in(&data_home, &["crash", "view", "main"]);

    assert!(stdout(&listed).starts_with("latest.log  "));
    assert_eq!(stdout(&viewed), "started\n");
    assert!(exported.status.success(), "{}", stderr(&exported));
    assert!(data_home.join("latest.log").is_file());
    assert!(stderr(&crash).contains("crash report not found"));
}

#[cfg(target_os = "linux")]
#[test]
fn configs_open_in_the_editor_and_instances_in_the_file_manager() {
    use std::process::Command;

    let data_home = data_home_with_installable_version("cli-open");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);
    let game_dir = instance_dir(&data_home, "main").join(".minecraft");
    fs::create_dir_all(game_dir.join("config")).unwrap();
    fs::write(game_dir.join("config/a.toml"), "").unwrap();
    let editor = write_script(&data_home, "editor", "echo \"$1\" > \"$2\"");
    let opened = data_home.join("opened");
    write_script(
        &data_home,
        "xdg-open",
        &format!(
            "echo \"$1\" > '{0}.tmp'; mv '{0}.tmp' '{0}'",
            opened.display()
        ),
    );
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_kiri"))
            .args(args)
            .env("KIRI_DATA_DIR", data_home.join("kiri"))
            .env("VISUAL", format!("{} edited", editor.display()))
            .env("PATH", format!("{}:/usr/bin:/bin", data_home.display()))
            .output()
            .unwrap()
    };

    let edited = run(&["config", "edit", "main", "a.toml"]);
    let escaping = run(&["config", "edit", "main", "../options.txt"]);
    let shown = run(&["instance", "open", "main"]);

    assert!(edited.status.success(), "{}", stderr(&edited));
    assert_eq!(
        fs::read_to_string(game_dir.join("config/a.toml")).unwrap(),
        "edited\n"
    );
    assert!(!escaping.status.success());
    assert_eq!(stdout(&shown), format!("{}\n", game_dir.display()));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !opened.is_file() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    assert_eq!(
        fs::read_to_string(&opened).unwrap(),
        format!("{}\n", game_dir.display())
    );
}

#[cfg(target_os = "linux")]
#[test]
fn instances_can_be_copied_from_prism() {
    use std::process::Command;

    let data_home = data_home_with_installable_version("cli-import-prism");
    let foreign = data_home.join("share/PrismLauncher/instances/abc");
    fs::create_dir_all(foreign.join(".minecraft/saves/w")).unwrap();
    fs::write(
        foreign.join("mmc-pack.json"),
        r#"{"components":[{"uid":"net.minecraft","version":"1.0"}]}"#,
    )
    .unwrap();
    fs::write(foreign.join("instance.cfg"), "name=Old Pack\n").unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_kiri"))
            .args(args)
            .env("KIRI_DATA_DIR", data_home.join("kiri"))
            .env("HTTPS_PROXY", "http://127.0.0.1:1")
            .env("HOME", &data_home)
            .env("XDG_DATA_HOME", data_home.join("share"))
            .output()
            .unwrap()
    };

    let listed = run(&["instance", "import-from", "prism"]);
    let imported = run(&["instance", "import-from", "prism", "old pack"]);
    let missing = run(&["instance", "import-from", "official", "x"]);

    assert_eq!(stdout(&listed), "Old Pack  1.0  vanilla\n");
    assert_eq!(
        stdout(&imported),
        "imported instance Old Pack (1.0, vanilla)\n",
        "{}",
        stderr(&imported)
    );
    assert!(
        instance_dir(&data_home, "Old Pack")
            .join(".minecraft/saves/w")
            .is_dir()
    );
    assert!(stderr(&missing).contains("instance not found in the other launcher"));
}

#[cfg(unix)]
#[test]
fn a_running_game_keeps_its_files_from_being_changed() {
    use std::{
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    let data_home = data_home_with_installable_version("cli-running-game");
    let started = data_home.join("started");
    let finish = data_home.join("finish");
    let java = write_script(
        &data_home,
        "java",
        &format!(
            "touch '{}'\ntries=0\nwhile [ ! -e '{}' ] && [ $tries -lt 600 ]; do sleep 0.05; tries=$((tries + 1)); done",
            started.display(),
            finish.display(),
        ),
    );
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
    let jar = data_home.join("a.jar");
    let pack = data_home.join("a.zip");
    fs::write(&jar, "jar").unwrap();
    fs::write(&pack, "zip").unwrap();
    let mut game = Command::new(env!("CARGO_BIN_EXE_kiri"))
        .args(["launch", "main"])
        .env("KIRI_DATA_DIR", data_home.join("kiri"))
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !started.is_file() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }

    let refused = [
        &["instance", "remove", "main", "--yes"][..],
        &["options", "set", "main", "fov", "1"],
        &["server", "add", "main", "Home", "localhost"],
        &["mod", "add", "main", jar.to_str().unwrap()],
        &["instance", "migrate", "main", "1.0"],
    ]
    .map(|args| kiri_in(&data_home, args));
    let allowed = [
        &["resourcepack", "add", "main", pack.to_str().unwrap()][..],
        &["instance", "edit", "main", "memory", "2048"],
        &["options", "list", "main"],
    ]
    .map(|args| kiri_in(&data_home, args));
    fs::write(&finish, "").unwrap();
    let game = game.wait().unwrap();
    let after = kiri_in(&data_home, &["options", "set", "main", "fov", "1"]);

    assert!(started.is_file());
    for output in &refused {
        assert!(!output.status.success());
        assert!(
            stderr(output).contains("instance main is running; close the game first"),
            "{}",
            stderr(output)
        );
    }

    for output in &allowed {
        assert!(output.status.success(), "{}", stderr(output));
    }

    assert!(game.success());
    assert!(after.status.success(), "{}", stderr(&after));
}

mod common;

#[cfg(target_os = "linux")]
use std::fs;

use common::*;

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
#[test]
fn versions_can_list_snapshots() {
    let output = kiri_with_fresh_manifest_cache("cli-versions-snapshot", &["versions", "snapshot"]);

    assert!(output.status.success());
    assert!(stdout(&output).starts_with("24w14a "));
    assert_eq!(stdout(&output).lines().count(), 1);
}

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
#[test]
fn instance_add_lists_the_latest_releases_when_nothing_is_similar() {
    let output =
        kiri_with_fresh_manifest_cache("cli-create-latest", &["instance", "add", "main", "9.9"]);

    assert!(stderr(&output).contains("latest release 1.20.1, latest snapshot 24w14a"));
}

#[cfg(target_os = "linux")]
#[test]
fn instance_add_without_a_version_lists_the_latest_ones() {
    let output = kiri_with_fresh_manifest_cache("cli-create-none", &["instance", "add", "main"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("no version given"));
    assert!(stderr(&output).contains("recent releases:\n  1.20.1"));
}

#[cfg(target_os = "linux")]
#[test]
fn run_without_a_version_lists_the_latest_ones() {
    let output = kiri_with_fresh_manifest_cache("cli-run-none", &["run"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("no version given"));
    assert!(stderr(&output).contains("recent releases:\n  1.20.1"));
}

#[cfg(target_os = "linux")]
#[test]
fn run_reports_an_unknown_version_and_creates_no_instance() {
    let data_home = data_home_with_installable_version("cli-run-unknown");

    let output = kiri_in(&data_home, &["run", "9.9"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("version not found: 9.9"));
    assert!(!data_home.join("kiri/instances/9.9").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn run_launches_the_instance_named_after_the_version() {
    let data_home = data_home_with_installable_version("cli-run-existing");
    let java = write_script(&data_home, "java", "pwd");
    let java = java.to_str().unwrap();
    create_named_instance_with_java(&data_home, "1.0", java, &[]);

    let output = kiri_in(&data_home, &["run", "1.0"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).ends_with("kiri/instances/1.0/.minecraft\n"));
}

#[cfg(target_os = "linux")]
#[test]
fn run_refuses_an_instance_of_that_name_with_another_version() {
    let data_home = data_home_with_installable_version("cli-run-other-version");
    let java = write_script(&data_home, "java", "pwd");
    create_named_instance_with_java(&data_home, "1.0", java.to_str().unwrap(), &[]);
    let file = data_home.join("kiri/instances/1.0/instance.json");
    fs::write(
        &file,
        fs::read_to_string(&file).unwrap().replace("1.0", "2.0"),
    )
    .unwrap();

    let output = kiri_in(&data_home, &["run", "1.0"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("instance 1.0 already exists with version 2.0"));
}

#[cfg(target_os = "linux")]
#[test]
fn instance_add_installs_the_version_and_writes_the_instance() {
    let data_home = data_home_with_installable_version("cli-instance-create");

    let output = kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("installed 1.0 in "));
    assert!(stdout(&output).ends_with("created instance main (1.0)\n"));
    assert!(data_home.join("kiri/versions/1.0/1.0.jar").is_file());
    assert!(data_home.join("kiri/instances/main/.minecraft").is_dir());
    assert!(
        data_home
            .join("kiri/instances/main/instance.json")
            .is_file()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn instance_add_refuses_an_existing_name() {
    let data_home = data_home_with_installable_version("cli-instance-create-twice");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    let output = kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("instance already exists: main"));
}

#[cfg(target_os = "linux")]
#[test]
fn instance_add_rejects_an_unknown_version_before_creating_anything() {
    let data_home = data_home_with_installable_version("cli-instance-create-unknown");

    let output = kiri_in(&data_home, &["instance", "add", "main", "9.9"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("version not found: 9.9"));
    assert!(!data_home.join("kiri/instances").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn instance_add_rejects_a_path_like_name() {
    let data_home = data_home_with_installable_version("cli-instance-create-bad-name");

    let output = kiri_in(&data_home, &["instance", "add", "../escape", "1.0"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("invalid instance name"));
    assert!(!data_home.join("kiri/escape").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn instance_list_prints_nothing_without_instances() {
    let data_home = data_home_with_installable_version("cli-instance-list-empty");

    let output = kiri_in(&data_home, &["instance", "list"]);

    assert!(output.status.success());
    assert_eq!(stdout(&output), "");
}

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
#[test]
fn instance_clear_removes_every_instance_but_keeps_the_versions() {
    let data_home = data_home_with_installable_version("cli-instance-clear");
    kiri_in(&data_home, &["instance", "add", "a", "1.0"]);
    kiri_in(&data_home, &["instance", "add", "b", "1.0"]);

    let output = kiri_in(&data_home, &["instance", "clear", "--yes"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "removed 2 instance(s)\n");
    assert!(!data_home.join("kiri/instances/a").exists());
    assert!(data_home.join("kiri/versions/1.0/1.0.jar").is_file());
}

#[cfg(target_os = "linux")]
#[test]
fn removing_without_yes_and_without_a_terminal_changes_nothing() {
    let data_home = data_home_with_installable_version("cli-instance-remove-no-yes");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    let removed = kiri_in(&data_home, &["instance", "remove", "main"]);
    let cleared = kiri_in(&data_home, &["instance", "clear"]);

    assert!(!removed.status.success());
    assert!(stderr(&removed).contains("Pass --yes"));
    assert!(!cleared.status.success());
    assert!(data_home.join("kiri/instances/main").is_dir());
}

#[cfg(target_os = "linux")]
#[test]
fn instance_remove_deletes_the_instance() {
    let data_home = data_home_with_installable_version("cli-instance-delete");
    kiri_in(&data_home, &["instance", "add", "main", "1.0"]);

    let output = kiri_in(&data_home, &["instance", "remove", "main", "--yes"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "removed instance main\n");
    assert!(!data_home.join("kiri/instances/main").exists());
    assert!(data_home.join("kiri/versions/1.0/1.0.jar").is_file());
}

#[cfg(target_os = "linux")]
#[test]
fn instance_remove_reports_a_missing_instance() {
    let data_home = data_home_with_installable_version("cli-instance-delete-missing");

    let output = kiri_in(&data_home, &["instance", "remove", "ghost", "--yes"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("instance not found: ghost"));
}

#[cfg(target_os = "linux")]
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
        &fs::read(data_home.join("kiri/instances/main/instance.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        stored,
        serde_json::json!({
            "version": "1.0",
            "jvmArgs": ["-Dfoo=bar", "-XX:+UseZGC"],
            "maxMemoryMib": 2048,
            "javaPath": "/opt/java/bin/java",
        })
    );
}

#[cfg(target_os = "linux")]
#[test]
fn launch_reports_a_missing_instance() {
    let data_home = data_home_with_installable_version("cli-launch-missing");

    let output = kiri_in(&data_home, &["launch", "ghost"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("instance not found: ghost"));
    assert!(stderr(&output).contains("there are no instances yet"));
}

#[cfg(target_os = "linux")]
#[test]
fn launch_suggests_the_instance_with_a_similar_name() {
    let data_home = data_home_with_installable_version("cli-launch-similar");
    create_instance_with_java(&data_home, "/bin/true", &[]);

    let output = kiri_in(&data_home, &["launch", "mai"]);

    assert!(stderr(&output).contains("similar instances:\n  main  1.0  vanilla"));
}

#[cfg(target_os = "linux")]
#[test]
fn launch_dry_run_prints_the_command_without_running_it() {
    let data_home = data_home_with_installable_version("cli-launch-dry-run");
    let marker = data_home.join("ran");
    let java = write_script(&data_home, "java", &format!("touch {}", marker.display()));
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[&["memory", "512"]]);

    let output = kiri_in(&data_home, &["launch", "main", "--dry-run"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let line = stdout(&output);
    assert_eq!(line.lines().count(), 1);
    assert!(line.starts_with(&format!("{} -Xmx512M ", java.display())));
    assert!(line.contains(" -cp "));
    assert!(line.contains("kiri/versions/1.0/1.0.jar"));
    assert!(line.contains(" Main --username Player "));
    assert!(!marker.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn launch_dry_run_quotes_what_a_shell_would_split() {
    let data_home = data_home_with_installable_version("cli-launch-quoting");
    let java = write_script(&data_home, "my java", "true");
    create_instance_with_java(
        &data_home,
        java.to_str().unwrap(),
        &[&["jvm-args", "-Dgreeting=it's here", ""]],
    );

    let output = kiri_in(&data_home, &["launch", "main", "--dry-run"]);

    let line = stdout(&output);
    assert!(
        line.starts_with(&format!("'{}' ", java.display())),
        "{line}"
    );
    assert!(line.contains(r#" '-Dgreeting=it'\''s here' '' "#), "{line}");
}

#[cfg(target_os = "linux")]
#[test]
fn launch_runs_java_in_the_game_directory_and_passes_its_output_through() {
    let data_home = data_home_with_installable_version("cli-launch-run");
    let java = write_script(&data_home, "java", "pwd\necho \"$@\"");
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);

    let output = kiri_in(&data_home, &["launch", "main"]);

    assert!(output.status.success(), "{}", stderr(&output));
    let lines: Vec<_> = stdout(&output).lines().map(str::to_owned).collect();
    assert!(
        lines[0].ends_with("kiri/instances/main/.minecraft"),
        "{lines:?}"
    );
    assert!(lines[1].contains(" Main --username Player "), "{lines:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn launch_exits_with_the_exit_code_of_the_game() {
    let data_home = data_home_with_installable_version("cli-launch-exit-code");
    let java = write_script(&data_home, "java", "exit 3");
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);

    let output = kiri_in(&data_home, &["launch", "main"]);

    assert_eq!(output.status.code(), Some(3));
}

#[cfg(target_os = "linux")]
#[test]
fn launch_reports_a_java_that_cannot_be_started() {
    let data_home = data_home_with_installable_version("cli-launch-no-java");
    create_instance_with_java(&data_home, "/no/such/java", &[]);

    let output = kiri_in(&data_home, &["launch", "main"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("cannot start /no/such/java"));
}

#[cfg(target_os = "linux")]
#[test]
fn launch_prints_timing_and_trace_logs_command_without_dry_run_timing() {
    let data_home = data_home_with_installable_version("cli-launch-timing");
    let java = write_script(&data_home, "java", "true");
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

#[cfg(target_os = "linux")]
#[test]
fn config_applies_default_username_memory_and_data_dir() {
    let data_home = data_home_with_installable_version("cli-config");
    let java = write_script(&data_home, "java", "true");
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

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
#[test]
fn mod_disable_list_and_enable_toggle_jars_in_place() {
    let data_home = data_home_with_installable_version("cli-mod-toggle");
    let add = kiri_in(&data_home, &["instance", "add", "main", "1.0"]);
    assert!(add.status.success(), "{}", stderr(&add));

    let instance_dir = data_home.join("kiri/instances/main");
    let mods_dir = instance_dir.join(".minecraft/mods");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("sodium-0.5.8.jar"), b"sodium").unwrap();
    fs::write(mods_dir.join("manual.jar"), b"manual").unwrap();
    fs::write(
        instance_dir.join("mods.json"),
        r#"[{"projectId":"p1","slug":"sodium","title":"Sodium","versionId":"v1","versionNumber":"0.5.8","filename":"sodium-0.5.8.jar","sha1":"0000000000000000000000000000000000000001","size":6,"dependency":false}]"#,
    )
    .unwrap();

    let disable_managed = kiri_in(&data_home, &["mod", "disable", "main", "sodium"]);
    assert!(
        disable_managed.status.success(),
        "{}",
        stderr(&disable_managed)
    );
    assert!(stdout(&disable_managed).contains("disabled mod sodium"));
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
    assert!(stdout(&enable_managed).contains("enabled mod sodium"));
    assert!(mods_dir.join("sodium-0.5.8.jar").is_file());
    assert!(!mods_dir.join("sodium-0.5.8.jar.disabled").exists());

    let enable_again = kiri_in(&data_home, &["mod", "enable", "main", "sodium"]);
    assert!(enable_again.status.success(), "{}", stderr(&enable_again));
    assert!(stdout(&enable_again).contains("already enabled"));
}

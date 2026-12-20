use std::fs;

use crate::common::*;

fn data_home_with_instance(test: &str) -> std::path::PathBuf {
    let data_home = data_home_with_installable_version(test);
    let java = write_echo_args_java(&data_home, "java");
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
    data_home
}

#[test]
fn login_without_arguments_reports_offline_default() {
    let data_home = data_home_with_installable_version("cli-login-status-offline");

    let output = kiri_in(&data_home, &["login"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "not logged in (playing offline as Player)\n"
    );
}

#[test]
fn login_selects_an_account_case_insensitively_and_saves_it() {
    let data_home = data_home_with_installable_version("cli-login-select");
    add_offline_account(&data_home, "Steve");

    let selected = kiri_in(&data_home, &["login", "steve"]);
    let status = kiri_in(&data_home, &["login"]);

    assert!(selected.status.success(), "{}", stderr(&selected));
    assert_eq!(stdout(&selected), "logged in as Steve\n");
    assert_eq!(stdout(&status), "logged in as Steve (offline)\n");
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(data_home.join("kiri/login.json")).unwrap()).unwrap();
    assert_eq!(json, serde_json::json!({ "account": "Steve" }));
}

#[test]
fn login_reports_microsoft_account_kind() {
    let data_home = data_home_with_installable_version("cli-login-microsoft-status");
    add_microsoft_account(&data_home, "Alexandra", "the-access-token");

    kiri_in(&data_home, &["login", "alexandra"]);
    let status = kiri_in(&data_home, &["login"]);

    assert!(status.status.success(), "{}", stderr(&status));
    assert_eq!(stdout(&status), "logged in as Alexandra (microsoft)\n");
}

#[test]
fn login_with_an_unknown_account_suggests_similar_ones_and_keeps_the_previous() {
    let data_home = data_home_with_installable_version("cli-login-unknown");
    add_offline_account(&data_home, "Steve");
    kiri_in(&data_home, &["login", "Steve"]);

    let output = kiri_in(&data_home, &["login", "Stev"]);

    assert!(!output.status.success());
    assert!(stderr(&output).contains("account not found: Stev"));
    assert!(stderr(&output).contains("similar accounts:\n  Steve  offline"));
    assert_eq!(
        stdout(&kiri_in(&data_home, &["login"])),
        "logged in as Steve (offline)\n"
    );
}

#[test]
fn login_offline_logs_out_and_removes_the_login_file() {
    let data_home = data_home_with_installable_version("cli-login-offline");
    add_offline_account(&data_home, "Steve");
    kiri_in(&data_home, &["login", "Steve"]);

    let output = kiri_in(&data_home, &["login", "offline"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "logged out; playing offline as Player\n");
    assert!(!data_home.join("kiri/login.json").exists());
    assert_eq!(
        stdout(&kiri_in(&data_home, &["login"])),
        "not logged in (playing offline as Player)\n"
    );
}

#[test]
fn launch_without_a_login_plays_offline_as_player() {
    let data_home = data_home_with_instance("cli-login-launch-default");

    let output = kiri_in(&data_home, &["launch", "main"]);

    let line = stdout(&output);
    assert!(
        line.contains("--username Player --uuid a01e3843e5213998958af459800e4d11 --accessToken 0 --userType legacy"),
        "{line}"
    );
}

#[test]
fn switching_login_applies_to_every_instance_and_run() {
    let data_home = data_home_with_installable_version("cli-login-switch-instances");
    let java = write_echo_args_java(&data_home, "java");
    let java = java.to_str().unwrap();
    create_instance_with_java(&data_home, java, &[]);
    create_named_instance_with_java(&data_home, "1.0", java, &[]);
    add_offline_account(&data_home, "Steve");
    add_offline_account(&data_home, "Alex");

    kiri_in(&data_home, &["login", "steve"]);
    let main_steve = kiri_in(&data_home, &["launch", "main"]);
    let run_steve = kiri_in(&data_home, &["run", "1.0"]);
    kiri_in(&data_home, &["login", "alex"]);
    let main_alex = kiri_in(&data_home, &["launch", "main"]);
    let run_alex = kiri_in(&data_home, &["run", "1.0"]);

    assert!(
        stdout(&main_steve).contains("--username Steve --uuid 5627dd98e6be3c21b8a8e92344183641 ")
    );
    assert!(stdout(&run_steve).contains("--username Steve "));
    assert!(stdout(&main_alex).contains("--username Alex "));
    assert!(stdout(&run_alex).contains("--username Alex "));
}

#[test]
fn a_microsoft_login_hands_its_token_to_the_game() {
    let data_home = data_home_with_instance("cli-login-launch-microsoft");
    add_microsoft_account(&data_home, "Alexandra", "the-access-token");
    kiri_in(&data_home, &["login", "alexandra"]);

    let output = kiri_in(&data_home, &["launch", "main"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains(
        "--username Alexandra --uuid 0123456789abcdef0123456789abcdef --accessToken the-access-token --userType msa"
    ));
}

#[test]
fn a_dry_run_never_shows_the_access_token() {
    let data_home = data_home_with_installable_version("cli-login-dry-run");
    let java = write_noop_java(&data_home, "java");
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
    add_microsoft_account(&data_home, "Alexandra", "the-access-token");
    kiri_in(&data_home, &["login", "Alexandra"]);

    let output = kiri_in(&data_home, &["launch", "main", "--dry-run"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!stdout(&output).contains("the-access-token"));
    assert!(stdout(&output).contains("--accessToken '<hidden>'"));
    assert!(stdout(&output).contains("--username Alexandra"));
}

#[test]
fn removing_the_active_account_clears_the_login_but_removing_another_keeps_it() {
    let data_home = data_home_with_installable_version("cli-login-remove-sync");
    add_offline_account(&data_home, "Steve");
    add_offline_account(&data_home, "Alex");
    kiri_in(&data_home, &["login", "Steve"]);

    kiri_in(&data_home, &["account", "remove", "Alex"]);
    assert_eq!(
        stdout(&kiri_in(&data_home, &["login"])),
        "logged in as Steve (offline)\n"
    );

    kiri_in(&data_home, &["account", "remove", "steve"]);
    assert!(!data_home.join("kiri/login.json").exists());
    assert_eq!(
        stdout(&kiri_in(&data_home, &["login"])),
        "not logged in (playing offline as Player)\n"
    );
}

#[test]
fn clearing_accounts_clears_the_login() {
    let data_home = data_home_with_installable_version("cli-login-clear-sync");
    add_offline_account(&data_home, "Steve");
    kiri_in(&data_home, &["login", "Steve"]);

    let cleared = kiri_in(&data_home, &["account", "clear", "--yes"]);

    assert!(cleared.status.success(), "{}", stderr(&cleared));
    assert!(!data_home.join("kiri/login.json").exists());
    assert_eq!(
        stdout(&kiri_in(&data_home, &["login"])),
        "not logged in (playing offline as Player)\n"
    );
}

#[test]
fn switching_login_works_inside_the_shell() {
    let data_home = data_home_with_instance("cli-login-shell");
    add_offline_account(&data_home, "Steve");

    let output = kiri_with_input(
        &data_home,
        "login Steve\nlaunch main\nlogin offline\nlaunch main\n",
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let printed = stdout(&output);
    assert!(printed.contains("logged in as Steve\n"));
    assert!(printed.contains("--username Steve "));
    assert!(printed.contains("logged out; playing offline as Player\n"));
    assert!(printed.contains("--username Player "));
}

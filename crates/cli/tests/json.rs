mod common;

use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

use common::*;
use serde_json::{Value, json};

fn json_line(data_home: &Path, args: &[&str]) -> Value {
    let output = kiri_in(data_home, args);
    assert!(
        output.status.success(),
        "args={args:?}\nstdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
    let out = stdout(&output);
    assert_eq!(
        out.lines().count(),
        1,
        "expected 1 JSON line for {args:?}, got:\n{out}"
    );
    serde_json::from_str(&out)
        .unwrap_or_else(|error| panic!("invalid JSON for {args:?}: {error}\nstdout:\n{out}"))
}

fn kiri_json_shell(data_home: &Path, args: &[&str], input: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kiri"))
        .args(args)
        .env("KIRI_DATA_DIR", data_home.join("kiri"))
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

// Gzip-compressed NBT document: {"Data": {"LevelName": "survival"}}
const LEVEL_DAT: &[u8] = &[
    31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 227, 98, 96, 224, 98, 96, 113, 73, 44, 73, 228, 96, 224,
    244, 73, 45, 75, 205, 241, 75, 204, 77, 101, 224, 40, 46, 45, 42, 203, 44, 75, 204, 97, 96, 0,
    0, 22, 87, 195, 53, 34, 0, 0, 0,
];

fn write_world(data_home: &Path, instance: &str, directory: &str) {
    let world_dir = instance_dir(data_home, instance)
        .join(".minecraft/saves")
        .join(directory);
    fs::create_dir_all(&world_dir).unwrap();
    fs::write(world_dir.join("level.dat"), LEVEL_DAT).unwrap();
}

#[test]
fn version_and_help_emit_single_line_json() {
    let data_home = data_home_with_manifest("cli-json-meta");

    let version = json_line(&data_home, &["--version", "--json"]);
    assert_eq!(version["name"], "kiri");
    assert_eq!(version["version"], kiri_core::version());

    let overview = json_line(&data_home, &["--help", "--json"]);
    assert_eq!(overview["path"], "");
    assert!(overview["commands"].as_array().unwrap().len() >= 10);

    let instance_help = json_line(&data_home, &["help", "instance", "--json"]);
    assert_eq!(instance_help["path"], "instance");
    assert!(instance_help["commands"].is_array());
    assert!(instance_help.get("unknown").is_none());

    let sub_help = json_line(&data_home, &["instance", "--help", "--json"]);
    assert_eq!(sub_help["path"], "instance");
}

#[test]
fn versions_and_loaders_emit_structured_arrays() {
    let data_home = data_home_with_manifest("cli-json-versions-loaders");
    let cache = data_home.join("kiri/cache");
    fs::write(
        cache.join("fabric_loaders_1.20.1.json"),
        r#"[{"loader":{"version":"0.16.9","stable":true}}]"#,
    )
    .unwrap();
    fs::write(
        cache.join("quilt_loaders_1.20.1.json"),
        r#"[{"loader":{"version":"0.26.4-beta.1","stable":false}}]"#,
    )
    .unwrap();
    fs::write(
        cache.join("forge_maven_metadata.xml"),
        "<metadata><versioning><versions><version>1.20.1-47.3.0</version></versions></versioning></metadata>",
    )
    .unwrap();
    fs::write(
        cache.join("forge_promotions.json"),
        r#"{"promos":{"1.20.1-recommended":"47.3.0","1.20.1-latest":"47.3.0"}}"#,
    )
    .unwrap();
    fs::write(
        cache.join("neoforge_maven_metadata.xml"),
        "<metadata><versioning><versions><version>21.1.72</version><version>21.1.73-beta</version></versions></versioning></metadata>",
    )
    .unwrap();
    fs::write(
        cache.join("paper_builds_1.21.4.json"),
        r#"[{"id":123,"channel":"STABLE","downloads":{"server:default":{"name":"paper.jar","url":"https://example.invalid/paper.jar"}}}]"#,
    )
    .unwrap();

    let rel = json_line(&data_home, &["--json", "versions"]);
    assert_eq!(
        rel,
        json!([{"id": "1.20.1", "type": "release", "releaseTime": "2023-06-12T13:25:51+00:00"}])
    );
    let snap = json_line(&data_home, &["versions", "snapshot", "--json"]);
    assert_eq!(snap.as_array().unwrap().len(), 1);
    assert_eq!(snap[0]["id"], "24w14a");
    assert_eq!(snap[0]["type"], "snapshot");

    let all = json_line(&data_home, &["versions", "all", "--json"]);
    assert_eq!(all.as_array().unwrap().len(), 3);

    assert_eq!(
        json_line(&data_home, &["loaders", "fabric", "1.20.1", "--json"]),
        json!([{"version": "0.16.9", "stable": true}])
    );
    assert_eq!(
        json_line(&data_home, &["loaders", "quilt", "1.20.1", "--json"]),
        json!([{"version": "0.26.4-beta.1", "stable": false}])
    );
    assert_eq!(
        json_line(&data_home, &["loaders", "forge", "1.20.1", "--json"]),
        json!([{"version": "47.3.0", "mavenVersion": "1.20.1-47.3.0", "recommended": true, "latest": true}])
    );
    assert_eq!(
        json_line(&data_home, &["loaders", "neoforge", "1.21.1", "--json"]),
        json!([
            {"version": "21.1.73-beta", "stable": false},
            {"version": "21.1.72", "stable": true}
        ])
    );
    assert_eq!(
        json_line(&data_home, &["loaders", "paper", "1.21.4", "--json"]),
        json!([{"version": "123", "stable": true}])
    );
}

#[test]
fn launch_and_run_dry_run_emit_json_command_objects() {
    let data_home = data_home_with_installable_version("cli-json-dry-run");
    let java = write_noop_java(&data_home, "java");

    let run_out = kiri_in(&data_home, &["run", "1.0", "--dry-run", "--json"]);
    assert!(run_out.status.success(), "{}", stderr(&run_out));
    assert_eq!(stdout(&run_out).lines().count(), 1);
    let run_json: Value = serde_json::from_str(&stdout(&run_out)).unwrap();
    assert_eq!(run_json["instance"], "1.0");
    assert!(run_json["executable"].is_string());
    assert!(run_json["arguments"].is_array());
    assert!(run_json["workingDirectory"].is_string());
    assert!(run_json["env"].is_object());
    assert!(stderr(&run_out).contains("installed 1.0 in "));

    json_line(
        &data_home,
        &[
            "instance",
            "edit",
            "1.0",
            "java",
            java.to_str().unwrap(),
            "--json",
        ],
    );
    let launch_json = json_line(
        &data_home,
        &[
            "launch",
            "1.0",
            "--dry-run",
            "--env",
            "KIRI_TEST=1",
            "--json",
        ],
    );
    assert_eq!(launch_json["instance"], "1.0");
    assert_eq!(launch_json["executable"], java.to_string_lossy().as_ref());
    assert_eq!(launch_json["env"]["KIRI_TEST"], "1");
}

#[test]
fn instance_lifecycle_and_migrate_emit_json() {
    let data_home = data_home_with_installable_version("cli-json-instance");

    assert_eq!(
        json_line(&data_home, &["instance", "list", "--json"]),
        json!([])
    );

    let added_out = kiri_in(&data_home, &["instance", "add", "main", "1.0", "--json"]);
    assert!(added_out.status.success(), "{}", stderr(&added_out));
    assert_eq!(stdout(&added_out).lines().count(), 1);
    assert!(stderr(&added_out).contains("installed 1.0 in "));
    let added: Value = serde_json::from_str(&stdout(&added_out)).unwrap();
    assert_eq!(added["name"], "main");
    assert_eq!(added["version"], "1.0");
    assert_eq!(added["side"], "client");
    assert!(added["loader"].is_null());
    assert!(added["gameDirectory"].is_string());

    let server = json_line(
        &data_home,
        &["instance", "add-server", "srv", "1.0", "--json"],
    );
    assert_eq!(server["name"], "srv");
    assert_eq!(server["side"], "server");

    let listed = json_line(&data_home, &["--json", "instance", "list"]);
    assert_eq!(listed.as_array().unwrap().len(), 2);

    let shown = json_line(&data_home, &["instance", "edit", "main", "--json"]);
    assert_eq!(shown["name"], "main");

    let edited = json_line(
        &data_home,
        &["instance", "edit", "main", "memory", "2048", "--json"],
    );
    assert_eq!(edited["maxMemoryMib"], 2048);

    let renamed = json_line(
        &data_home,
        &["instance", "edit", "main", "name", "primary", "--json"],
    );
    assert_eq!(renamed["name"], "primary");

    let duplicated = json_line(
        &data_home,
        &["instance", "duplicate", "primary", "copy", "--json"],
    );
    assert_eq!(duplicated["name"], "copy");

    let archive = data_home.join("copy.zip");
    let exported = json_line(
        &data_home,
        &[
            "instance",
            "export",
            "copy",
            archive.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(exported["instance"], "copy");
    assert_eq!(exported["path"], archive.to_string_lossy().as_ref());
    assert!(exported["files"].as_u64().is_some());

    let imported = json_line(
        &data_home,
        &[
            "instance",
            "import",
            archive.to_str().unwrap(),
            "restored",
            "--json",
        ],
    );
    assert_eq!(imported["name"], "restored");

    let dry_migrate = json_line(
        &data_home,
        &[
            "instance",
            "migrate",
            "primary",
            "1.0",
            "--dry-run",
            "--json",
        ],
    );
    assert_eq!(dry_migrate["source"], "primary");
    assert_eq!(dry_migrate["target"], "primary");
    assert_eq!(dry_migrate["dryRun"], true);
    assert_eq!(dry_migrate["from"]["version"], "1.0");
    assert_eq!(dry_migrate["to"]["version"], "1.0");
    assert!(dry_migrate.get("backups").is_none());
    assert_eq!(dry_migrate["content"], json!([]));

    write_world(&data_home, "primary", "survival");
    let migrated = json_line(
        &data_home,
        &[
            "instance", "migrate", "primary", "1.0", "--backup", "--to", "migrated", "--json",
        ],
    );
    assert_eq!(migrated["source"], "primary");
    assert_eq!(migrated["target"], "migrated");
    assert_eq!(migrated["dryRun"], false);
    assert_eq!(migrated["backups"]["worlds"].as_array().unwrap().len(), 1);
    assert_eq!(migrated["backups"]["worlds"][0]["world"], "survival");

    let removed = json_line(
        &data_home,
        &["instance", "remove", "copy", "--yes", "--json"],
    );
    assert_eq!(removed, json!({"removed": "copy"}));

    let cleared = json_line(&data_home, &["instance", "clear", "--yes", "--json"]);
    assert_eq!(cleared["removed"], 4);

    let import_from = json_line(&data_home, &["instance", "import-from", "prism", "--json"]);
    assert!(import_from.is_array());
}

#[test]
fn worlds_and_backups_emit_json() {
    let data_home = data_home_with_installable_version("cli-json-world-backup");
    json_line(&data_home, &["instance", "add", "old", "1.0", "--json"]);
    json_line(&data_home, &["instance", "add", "new", "1.0", "--json"]);

    assert_eq!(
        json_line(&data_home, &["world", "list", "old", "--json"]),
        json!([])
    );
    assert_eq!(
        json_line(&data_home, &["backup", "world", "list", "old", "--json"]),
        json!([])
    );
    assert_eq!(
        json_line(&data_home, &["backup", "config", "list", "--json"]),
        json!([])
    );

    write_world(&data_home, "old", "survival");
    let worlds = json_line(&data_home, &["world", "list", "old", "--json"]);
    assert_eq!(
        worlds,
        json!([{"directory": "survival", "name": "survival"}])
    );

    let world_zip = data_home.join("world.zip");
    let exported = json_line(
        &data_home,
        &[
            "world",
            "export",
            "old",
            "survival",
            world_zip.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(exported["instance"], "old");
    assert_eq!(exported["directory"], "survival");
    assert_eq!(exported["files"], 1);

    let imported = json_line(
        &data_home,
        &[
            "world",
            "import",
            "new",
            world_zip.to_str().unwrap(),
            "imported",
            "--json",
        ],
    );
    assert_eq!(imported["instance"], "new");
    assert_eq!(imported["directory"], "imported");

    let copied = json_line(
        &data_home,
        &["world", "copy", "old", "survival", "new", "clone", "--json"],
    );
    assert_eq!(copied["source"], "old");
    assert_eq!(copied["target"], "new");
    assert_eq!(copied["directory"], "clone");

    let renamed = json_line(
        &data_home,
        &["world", "rename", "new", "clone", "renamed", "--json"],
    );
    assert_eq!(renamed["instance"], "new");
    assert_eq!(renamed["to"], "renamed");

    let removed_world = json_line(
        &data_home,
        &["world", "remove", "new", "renamed", "--yes", "--json"],
    );
    assert_eq!(removed_world["instance"], "new");
    assert_eq!(removed_world["directory"], "clone");
    assert_eq!(removed_world["name"], "renamed");

    let created_world_bak = json_line(
        &data_home,
        &[
            "backup", "world", "create", "old", "survival", "snap", "--json",
        ],
    );
    assert_eq!(created_world_bak["instance"], "old");
    assert_eq!(created_world_bak["world"], "survival");
    assert_eq!(created_world_bak["name"], "snap");
    assert_eq!(created_world_bak["files"], 1);
    assert!(created_world_bak["size"].as_u64().unwrap() > 0);

    let world_baks = json_line(&data_home, &["backup", "world", "list", "old", "--json"]);
    assert_eq!(world_baks.as_array().unwrap().len(), 1);
    assert_eq!(world_baks[0]["name"], "snap");

    json_line(
        &data_home,
        &["instance", "remove", "old", "--yes", "--json"],
    );
    let orphaned = json_line(&data_home, &["backup", "world", "removed", "--json"]);
    assert_eq!(orphaned.as_array().unwrap().len(), 1);
    assert_eq!(orphaned[0]["instance"], "old");

    let adopted = json_line(
        &data_home,
        &["backup", "world", "adopt", "old", "new", "--json"],
    );
    assert_eq!(
        adopted,
        json!({"from": "old", "instance": "new", "adopted": 1})
    );

    let restored = json_line(
        &data_home,
        &[
            "backup", "world", "restore", "new", "survival", "snap", "--yes", "--json",
        ],
    );
    assert_eq!(restored["instance"], "new");
    assert_eq!(restored["world"], "survival");
    assert_eq!(restored["backup"], "snap");
    assert_eq!(restored["files"], 1);

    let removed_bak = json_line(
        &data_home,
        &[
            "backup", "world", "remove", "new", "survival", "snap", "--yes", "--json",
        ],
    );
    assert_eq!(
        removed_bak,
        json!({"instance": "new", "world": "survival", "removed": "snap"})
    );

    let cfg_dir = instance_dir(&data_home, "new").join(".minecraft/config");
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(cfg_dir.join("test.toml"), "a = 1\n").unwrap();

    let cfg_created = json_line(
        &data_home,
        &["backup", "config", "create", "new", "cfg1", "--json"],
    );
    assert_eq!(cfg_created["instance"], "new");
    assert_eq!(cfg_created["name"], "cfg1");
    assert_eq!(cfg_created["files"], 1);

    let cfg_list = json_line(&data_home, &["backup", "config", "list", "--json"]);
    assert_eq!(cfg_list.as_array().unwrap().len(), 1);
    assert_eq!(cfg_list[0]["name"], "cfg1");

    let cfg_restored = json_line(
        &data_home,
        &[
            "backup", "config", "restore", "cfg1", "new", "--yes", "--json",
        ],
    );
    assert_eq!(
        cfg_restored,
        json!({"backup": "cfg1", "instance": "new", "files": 1})
    );

    let cfg_removed = json_line(
        &data_home,
        &["backup", "config", "remove", "cfg1", "--yes", "--json"],
    );
    assert_eq!(cfg_removed, json!({"removed": "cfg1"}));
}

#[test]
fn content_clean_and_modpack_emit_json() {
    let data_home = data_home_with_installable_version("cli-json-content");
    json_line(&data_home, &["instance", "add", "main", "1.0", "--json"]);

    assert_eq!(
        json_line(&data_home, &["resourcepack", "list", "main", "--json"]),
        json!([])
    );

    let pack = data_home.join("My Pack.zip");
    fs::write(&pack, "pack").unwrap();
    let added = json_line(
        &data_home,
        &[
            "resourcepack",
            "add",
            "main",
            pack.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(added.as_array().unwrap().len(), 1);
    assert_eq!(added[0]["slug"], "My Pack");
    assert_eq!(added[0]["version"], "local");
    assert_eq!(added[0]["size"], 4);
    assert!(added[0].get("projectId").is_none());

    let mods_dir = instance_dir(&data_home, "main").join(".minecraft/mods");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("manual.jar"), b"manual").unwrap();
    let disabled = json_line(
        &data_home,
        &["mod", "disable", "main", "manual.jar", "--json"],
    );
    assert_eq!(
        disabled,
        json!({"name": "manual.jar", "filename": "manual.jar", "enabled": false, "changed": true})
    );
    let enabled = json_line(
        &data_home,
        &["mod", "enable", "main", "manual.jar", "--json"],
    );
    assert_eq!(enabled["enabled"], true);
    assert_eq!(enabled["changed"], true);
    let enabled_again = json_line(
        &data_home,
        &["mod", "enable", "main", "manual.jar", "--json"],
    );
    assert_eq!(enabled_again["changed"], false);

    let mod_list = json_line(&data_home, &["mod", "list", "main", "--json"]);
    assert_eq!(
        mod_list,
        json!([{"managed": false, "filename": "manual.jar", "enabled": true}])
    );

    let removed = json_line(
        &data_home,
        &["mod", "remove", "main", "manual.jar", "--json"],
    );
    assert_eq!(
        removed,
        json!({"name": "manual.jar", "filename": "manual.jar", "managed": false})
    );

    json_line(
        &data_home,
        &["resourcepack", "remove", "main", "My Pack", "--json"],
    );
    let clean_empty_before = json_line(&data_home, &["clean", "--json"]);
    assert_eq!(clean_empty_before, json!({"files": 1, "size": 4}));
    assert_eq!(
        json_line(&data_home, &["clean", "--json"]),
        json!({"files": 0, "size": 0})
    );

    let cfg_dir = instance_dir(&data_home, "main").join(".minecraft/config");
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(cfg_dir.join("sample.cfg"), b"hello").unwrap();
    let mrpack = data_home.join("pack.mrpack");
    let exported = json_line(
        &data_home,
        &[
            "modpack",
            "export",
            "main",
            mrpack.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(exported["instance"], "main");
    assert_eq!(exported["path"], mrpack.to_string_lossy().as_ref());
    assert_eq!(exported["overrideFiles"], 1);

    let import_out = kiri_in(
        &data_home,
        &[
            "modpack",
            "import",
            mrpack.to_str().unwrap(),
            "frompack",
            "--json",
        ],
    );
    assert!(import_out.status.success(), "{}", stderr(&import_out));
    assert_eq!(stdout(&import_out).lines().count(), 1);
    assert!(stderr(&import_out).contains("installed 1.0 in "));
    let imported: Value = serde_json::from_str(&stdout(&import_out)).unwrap();
    assert_eq!(imported["instance"]["name"], "frompack");
    assert_eq!(imported["overrideFiles"], 1);
    assert_eq!(imported["adopted"], json!([]));
}

#[test]
fn server_options_config_and_game_files_emit_json() {
    let data_home = data_home_with_installable_version("cli-json-files");
    json_line(&data_home, &["instance", "add", "main", "1.0", "--json"]);
    json_line(
        &data_home,
        &["instance", "add-server", "srv", "1.0", "--json"],
    );

    assert_eq!(
        json_line(&data_home, &["server", "list", "main", "--json"]),
        json!([])
    );
    assert_eq!(
        json_line(
            &data_home,
            &[
                "server",
                "add",
                "main",
                "Local",
                "127.0.0.1:25565",
                "--json"
            ]
        ),
        json!({"instance": "main", "name": "Local", "address": "127.0.0.1:25565"})
    );
    assert_eq!(
        json_line(&data_home, &["server", "list", "main", "--json"]),
        json!([{"name": "Local", "address": "127.0.0.1:25565"}])
    );
    assert_eq!(
        json_line(&data_home, &["server", "remove", "main", "Local", "--json"]),
        json!({"instance": "main", "removed": "Local"})
    );

    assert_eq!(
        json_line(&data_home, &["options", "list", "main", "--json"]),
        json!({})
    );
    assert_eq!(
        json_line(
            &data_home,
            &["options", "set", "main", "fov", "90", "--json"]
        ),
        json!({"instance": "main", "key": "fov", "value": "90"})
    );
    assert_eq!(
        json_line(&data_home, &["options", "list", "main", "fov", "--json"]),
        json!({"fov": "90"})
    );
    assert_eq!(
        json_line(
            &data_home,
            &["options", "list", "main", "missing", "--json"]
        ),
        json!({})
    );
    let saved_default = json_line(&data_home, &["options", "save-default", "main", "--json"]);
    assert_eq!(saved_default["instance"], "main");
    assert!(saved_default["path"].is_string());
    assert_eq!(
        json_line(&data_home, &["options", "clear-default", "--json"]),
        json!({"cleared": true})
    );
    assert_eq!(
        json_line(
            &data_home,
            &["options", "set", "srv", "server-port", "25571", "--json"]
        ),
        json!({"instance": "srv", "key": "server-port", "value": "25571"})
    );
    assert_eq!(
        json_line(
            &data_home,
            &["options", "list", "srv", "server-port", "--json"]
        ),
        json!({"server-port": "25571"})
    );

    assert_eq!(
        json_line(&data_home, &["config", "list", "main", "--json"]),
        json!([])
    );
    let cfg_dir = instance_dir(&data_home, "main").join(".minecraft/config");
    fs::create_dir_all(&cfg_dir).unwrap();
    let cfg_file = cfg_dir.join("a.toml");
    fs::write(&cfg_file, "x = 1\n").unwrap();
    assert_eq!(
        json_line(&data_home, &["config", "list", "main", "--json"]),
        json!(["a.toml"])
    );
    #[cfg(unix)]
    {
        let out = Command::new(env!("CARGO_BIN_EXE_kiri"))
            .args(["config", "edit", "main", "a.toml", "--json"])
            .env("KIRI_DATA_DIR", data_home.join("kiri"))
            .env("EDITOR", "true")
            .env_remove("VISUAL")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stderr(&out));
        let edited: Value = serde_json::from_str(&stdout(&out)).unwrap();
        assert_eq!(edited["instance"], "main");
        assert_eq!(edited["file"], "a.toml");
        assert_eq!(edited["path"], cfg_file.to_string_lossy().as_ref());
    }

    let game_dir = instance_dir(&data_home, "main").join(".minecraft");
    for (kind, dir, filename, body) in [
        ("log", "logs", "latest.log", "hello log\n"),
        ("crash", "crash-reports", "crash-1.txt", "boom\n"),
        ("screenshot", "screenshots", "shot.png", "png"),
    ] {
        assert_eq!(
            json_line(&data_home, &[kind, "list", "main", "--json"]),
            json!([])
        );
        let folder = game_dir.join(dir);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(filename), body).unwrap();
        let listed = json_line(&data_home, &[kind, "list", "main", "--json"]);
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["name"], filename);
        assert_eq!(listed[0]["size"], body.len());
        let modified = listed[0]["modified"].as_str().unwrap();
        assert!(
            modified.ends_with('Z') && modified.contains('T'),
            "{modified}"
        );

        if kind != "screenshot" {
            let viewed = json_line(&data_home, &[kind, "view", "main", filename, "--json"]);
            assert_eq!(viewed["name"], filename);
            assert_eq!(viewed["content"], body);
        }

        let target = data_home.join(format!("exported-{filename}"));
        let exported = json_line(
            &data_home,
            &[
                kind,
                "export",
                "main",
                filename,
                target.to_str().unwrap(),
                "--json",
            ],
        );
        assert_eq!(exported["instance"], "main");
        assert_eq!(exported["file"], filename);
        assert_eq!(exported["path"], target.to_string_lossy().as_ref());
    }
}

#[cfg(unix)]
#[test]
fn background_ps_logs_and_stop_emit_json() {
    use std::time::{Duration, Instant};

    struct StopAllGuard(std::path::PathBuf);
    impl Drop for StopAllGuard {
        fn drop(&mut self) {
            let _ = kiri_in(&self.0, &["stop", "--all", "--force"]);
        }
    }

    let data_home = data_home_with_installable_version("cli-json-background");
    let java = write_script(
        &data_home,
        "java",
        "echo line-one; echo line-two; echo ok > ready; sleep 30",
    );
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
    let _guard = StopAllGuard(data_home.clone());

    assert_eq!(json_line(&data_home, &["ps", "--json"]), json!([]));

    let launched = json_line(&data_home, &["launch", "main", "--background", "--json"]);
    assert_eq!(launched["instance"], "main");
    assert_eq!(launched["background"], true);
    assert_eq!(launched["process"], "java");
    assert!(launched["id"].is_string());
    assert!(launched["pid"].as_u64().is_some());
    assert!(launched["outputLog"].is_string());

    let ready = instance_dir(&data_home, "main").join(".minecraft/ready");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready.is_file() {
        assert!(Instant::now() < deadline, "timed out waiting for ready");
        std::thread::sleep(Duration::from_millis(25));
    }

    let ps = json_line(&data_home, &["ps", "--json"]);
    assert_eq!(ps.as_array().unwrap().len(), 1);
    assert_eq!(ps[0]["id"], launched["id"]);
    assert_eq!(ps[0]["instance"], "main");
    assert_eq!(ps[0]["background"], true);
    assert!(ps[0]["uptimeSeconds"].as_u64().is_some());
    assert!(ps[0]["startedAt"].as_str().unwrap().ends_with('Z'));

    let logs = json_line(&data_home, &["logs", "main", "--lines", "1", "--json"]);
    assert_eq!(logs["instance"], "main");
    assert_eq!(logs["running"], true);
    assert_eq!(logs["pid"], launched["pid"]);
    assert_eq!(logs["content"], "line-two\n");

    let stopped = json_line(&data_home, &["stop", "main", "--json"]);
    assert_eq!(stopped["stopped"].as_array().unwrap().len(), 1);
    assert_eq!(stopped["stopped"][0]["id"], launched["id"]);
    assert_eq!(stopped["stopped"][0]["forced"], false);

    assert_eq!(
        json_line(&data_home, &["stop", "--all", "--json"]),
        json!({"stopped": []})
    );

    // Follow in JSON mode emits NDJSON lines and exits cleanly once finished.
    let short_java = write_script(&data_home, "java-short", "echo alpha; echo beta");
    json_line(
        &data_home,
        &[
            "instance",
            "edit",
            "main",
            "java",
            short_java.to_str().unwrap(),
            "--json",
        ],
    );
    let _ = json_line(&data_home, &["launch", "main", "--background", "--json"]);
    let followed = kiri_in(&data_home, &["logs", "main", "--follow", "--json"]);
    assert!(followed.status.success(), "{}", stderr(&followed));
    let lines: Vec<Value> = stdout(&followed)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        lines,
        vec![json!({"line": "alpha"}), json!({"line": "beta"})]
    );
}

#[test]
fn accounts_login_and_theme_emit_json_without_secrets() {
    let data_home = data_home_with_manifest("cli-json-account-theme");

    assert_eq!(
        json_line(&data_home, &["account", "list", "--json"]),
        json!([])
    );
    assert_eq!(
        json_line(&data_home, &["account", "refresh", "--json"]),
        json!({"refreshed": []})
    );
    assert_eq!(
        json_line(&data_home, &["login", "--json"]),
        json!({"loggedIn": false, "name": "Player", "kind": "offline"})
    );

    add_microsoft_account(&data_home, "Alexandra", "super-secret-access-token");
    add_offline_account(&data_home, "Steve");

    let list_raw = stdout(&kiri_in(&data_home, &["account", "list", "--json"]));
    assert!(!list_raw.contains("super-secret-access-token"));
    assert!(!list_raw.contains("refresh-token-value"));
    let list: Value = serde_json::from_str(&list_raw).unwrap();
    assert_eq!(list.as_array().unwrap().len(), 2);

    let logged_in = json_line(&data_home, &["login", "Alexandra", "--json"]);
    assert_eq!(
        logged_in,
        json!({
            "loggedIn": true,
            "name": "Alexandra",
            "kind": "microsoft",
            "uuid": "0123456789abcdef0123456789abcdef"
        })
    );
    assert_eq!(json_line(&data_home, &["login", "--json"]), logged_in);
    assert_eq!(
        json_line(&data_home, &["login", "offline", "--json"]),
        json!({"loggedIn": false, "name": "Player", "kind": "offline"})
    );

    assert_eq!(
        json_line(&data_home, &["account", "remove", "Steve", "--json"]),
        json!({"removed": "Steve"})
    );
    assert_eq!(
        json_line(&data_home, &["account", "clear", "--yes", "--json"]),
        json!({"removed": 1})
    );

    assert_eq!(
        json_line(&data_home, &["theme", "--json"]),
        json!({"name": "default", "source": "bundled"})
    );
    let set = json_line(&data_home, &["theme", "nord", "--json"]);
    assert_eq!(set, json!({"name": "nord", "source": "bundled"}));
    let themes = json_line(&data_home, &["theme", "list", "--json"]);
    let nord = themes
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "nord")
        .unwrap();
    assert_eq!(nord["active"], true);
    assert_eq!(nord["source"], "bundled");
}

#[test]
fn shell_mode_and_errors_respect_json_contract() {
    let data_home = data_home_with_manifest("cli-json-shell-errors");

    let failing = kiri_in(
        &data_home,
        &["instance", "remove", "ghost", "--yes", "--json"],
    );
    assert!(!failing.status.success());
    assert_eq!(stdout(&failing), "");
    assert!(stderr(&failing).contains("instance not found: ghost"));

    let global_shell = kiri_json_shell(&data_home, &["--json"], "versions\ntheme\n");
    assert!(global_shell.status.success(), "{}", stderr(&global_shell));
    let lines: Vec<Value> = stdout(&global_shell)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0][0]["id"], "1.20.1");
    assert_eq!(lines[1]["name"], "default");

    let mixed_shell = kiri_json_shell(&data_home, &[], "theme --json\ntheme\n");
    assert!(mixed_shell.status.success(), "{}", stderr(&mixed_shell));
    let mixed_stdout = stdout(&mixed_shell);
    let mixed: Vec<&str> = mixed_stdout.lines().collect();
    assert_eq!(mixed.len(), 2);
    assert_eq!(
        serde_json::from_str::<Value>(mixed[0]).unwrap(),
        json!({"name": "default", "source": "bundled"})
    );
    assert_eq!(mixed[1], "default (bundled)");
}

#[test]
fn clients_and_client_game_files_emit_json() {
    let data_home = data_home_with_installable_version("cli-json-clients");
    json_line(&data_home, &["instance", "add", "main", "1.0", "--json"]);
    assert_eq!(
        json_line(&data_home, &["client", "list", "main", "--json"]),
        json!([])
    );

    let paths = kiri_core::paths::Paths::new(data_home.join("kiri"));
    let instance = stored(&paths, "main");
    let alice_dir = kiri_core::client::prepare_directory(&paths, &instance, "Alice").unwrap();
    let clients = json_line(&data_home, &["client", "list", "main", "--json"]);
    assert_eq!(
        clients,
        json!([{"name": "Alice", "gameDirectory": alice_dir}])
    );

    for (kind, dir, filename, body) in [
        ("log", "logs", "latest.log", "alice log\n"),
        ("crash", "crash-reports", "crash-1.txt", "alice crash\n"),
        ("screenshot", "screenshots", "shot.png", "png"),
    ] {
        let folder = alice_dir.join(dir);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(filename), body).unwrap();
        let listed = json_line(
            &data_home,
            &[kind, "list", "main", "--client", "Alice", "--json"],
        );
        assert_eq!(listed[0]["name"], filename);
        if kind != "screenshot" {
            let viewed = json_line(
                &data_home,
                &[kind, "view", "main", "--client", "Alice", "--json"],
            );
            assert_eq!(viewed["content"], body);
        }

        let target = data_home.join(format!("client-{filename}"));
        let exported = json_line(
            &data_home,
            &[
                kind,
                "export",
                "main",
                filename,
                target.to_str().unwrap(),
                "--client",
                "Alice",
                "--json",
            ],
        );
        assert_eq!(exported["instance"], "main");
        assert_eq!(exported["client"], "Alice");
        assert_eq!(exported["file"], filename);
        assert_eq!(exported["path"], target.to_string_lossy().as_ref());
    }

    assert_eq!(
        json_line(
            &data_home,
            &["client", "remove", "main", "Alice", "--yes", "--json"]
        ),
        json!({"instance": "main", "removed": "Alice"})
    );
}

#[test]
fn server_worlds_backups_and_datapacks_emit_json() {
    let data_home = data_home_with_installable_version("cli-json-server-worlds");
    json_line(
        &data_home,
        &["instance", "add-server", "srv", "1.0", "--json"],
    );
    let world_dir = instance_dir(&data_home, "srv").join(".minecraft/world");
    fs::create_dir_all(&world_dir).unwrap();
    fs::write(world_dir.join("level.dat"), LEVEL_DAT).unwrap();

    assert_eq!(
        json_line(&data_home, &["world", "list", "srv", "--json"]),
        json!([{"directory": "world", "name": "survival"}])
    );

    let dp = data_home.join("dp.zip");
    fs::write(&dp, "dp").unwrap();
    let added = json_line(
        &data_home,
        &[
            "datapack",
            "add",
            "srv",
            "world",
            dp.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(added[0]["slug"], "dp");
    let listed = json_line(&data_home, &["datapack", "list", "srv", "world", "--json"]);
    assert_eq!(listed.as_array().unwrap().len(), 1);

    let created = json_line(
        &data_home,
        &[
            "backup", "world", "create", "srv", "world", "snap", "--json",
        ],
    );
    assert_eq!(created["instance"], "srv");
    assert_eq!(created["world"], "world");
    assert_eq!(created["name"], "snap");
}

#[cfg(unix)]
#[test]
fn java_commands_emit_json() {
    use kiri_core::install::runtime::platform_name;
    use kiri_meta::rules::Environment;

    let Some(platform) = platform_name(&Environment::host()) else {
        return;
    };
    let data_home = data_home_with_installable_version("cli-json-java");
    const JAVA_BIN: &str = "#!/bin/sh\necho 'openjdk version \"21.0.13\"' >&2\necho 'OpenJDK Runtime Environment Microsoft-1' >&2\n";
    let exe_rel = if cfg!(target_os = "macos") {
        "jre.bundle/Contents/Home/bin/java"
    } else {
        "bin/java"
    };
    let java_sha = sha1_hex(JAVA_BIN);
    let url = serve_in_background(move |url| {
        let manifest = json!({
            "files": {
                exe_rel: {
                    "type": "file",
                    "executable": true,
                    "downloads": {
                        "raw": {
                            "sha1": java_sha,
                            "size": JAVA_BIN.len(),
                            "url": format!("{url}/java-bin")
                        }
                    }
                }
            }
        })
        .to_string();
        vec![
            ("/manifest.json".to_owned(), manifest),
            ("/java-bin".to_owned(), JAVA_BIN.to_owned()),
        ]
    });
    let manifest_text = json!({
        "files": {
            exe_rel: {
                "type": "file",
                "executable": true,
                "downloads": {
                    "raw": {
                        "sha1": sha1_hex(JAVA_BIN),
                        "size": JAVA_BIN.len(),
                        "url": format!("{url}/java-bin")
                    }
                }
            }
        }
    })
    .to_string();
    let index = json!({
        platform: {
            "java-runtime-delta": [{
                "manifest": {
                    "sha1": sha1_hex(&manifest_text),
                    "size": manifest_text.len(),
                    "url": format!("{url}/manifest.json")
                },
                "version": { "name": "21.0.13", "released": "2026-11-30T00:00:00+00:00" }
            }]
        }
    });
    fs::write(
        data_home.join("kiri/cache/java_runtime_index.json"),
        index.to_string(),
    )
    .unwrap();

    let available = json_line(&data_home, &["java", "available", "--json"]);
    assert_eq!(available[0]["component"], "java-runtime-delta");
    assert_eq!(available[0]["majorVersion"], 21);
    assert_eq!(available[0]["installed"], false);

    let installed = json_line(&data_home, &["java", "install", "21", "--json"]);
    assert_eq!(installed["component"], "java-runtime-delta");
    assert_eq!(installed["version"], "21.0.13");
    assert_eq!(installed["majorVersion"], 21);
    assert_eq!(installed["vendor"], "Microsoft");

    let listed = json_line(&data_home, &["java", "list", "--json"]);
    assert_eq!(listed["managed"][0]["component"], "java-runtime-delta");
    assert_eq!(listed["managed"][0]["healthy"], true);
    assert!(listed["system"].is_array());

    json_line(&data_home, &["instance", "add", "main", "1.0", "--json"]);
    let ver_json = data_home.join("kiri/versions/1.0/1.0.json");
    fs::create_dir_all(ver_json.parent().unwrap()).unwrap();
    fs::write(
        &ver_json,
        json!({
            "id": "1.0",
            "javaVersion": { "component": "java-runtime-delta", "majorVersion": 21 }
        })
        .to_string(),
    )
    .unwrap();

    let checked_all = json_line(&data_home, &["java", "check", "--json"]);
    assert_eq!(checked_all.as_array().unwrap().len(), 1);
    assert_eq!(checked_all[0]["status"], "ok");

    let checked_one = json_line(&data_home, &["java", "check", "main", "--json"]);
    assert_eq!(checked_one["instance"], "main");
    assert_eq!(checked_one["source"]["kind"], "managed");
    assert_eq!(checked_one["source"]["component"], "java-runtime-delta");

    let pruned_empty = json_line(&data_home, &["java", "prune", "--yes", "--json"]);
    assert_eq!(pruned_empty, json!({"removed": [], "size": 0}));

    let removed = json_line(
        &data_home,
        &["java", "remove", "java-runtime-delta", "--yes", "--json"],
    );
    assert_eq!(removed["removed"], "java-runtime-delta");
    assert!(removed["size"].as_u64().unwrap() > 0);

    // Prune removes an unused runtime
    json_line(
        &data_home,
        &["java", "install", "java-runtime-delta", "--json"],
    );
    fs::remove_file(&ver_json).unwrap();
    let pruned = json_line(&data_home, &["java", "prune", "--yes", "--json"]);
    assert_eq!(pruned["removed"][0]["component"], "java-runtime-delta");
    assert!(pruned["size"].as_u64().unwrap() > 0);
}

#[test]
fn sync_and_manifest_commands_emit_single_line_json() {
    let data_home = data_home_with_installable_version("cli-json-sync-manifest");
    let pack_dir = data_home.join("pack");
    fs::create_dir_all(&pack_dir).unwrap();
    let manifest_file = pack_dir.join("kiri.toml");
    fs::write(
        &manifest_file,
        r#"
name = "survival"
version = "1.0"
memory = 2048

[options]
fov = 0.5

[files]
"config/test.toml" = { content = "a = 1\n" }

[[servers]]
name = "Local"
address = "127.0.0.1:25565"
"#,
    )
    .unwrap();

    let checked = json_line(
        &data_home,
        &[
            "manifest",
            "check",
            manifest_file.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(checked["valid"], true);
    assert_eq!(checked["layout"], "single");
    assert_eq!(checked["instances"][0]["name"], "survival");
    assert_eq!(checked["instances"][0]["options"], 1);
    assert_eq!(checked["instances"][0]["servers"], 1);
    assert_eq!(checked["instances"][0]["files"], 1);

    let dry = json_line(
        &data_home,
        &[
            "sync",
            manifest_file.to_str().unwrap(),
            "--dry-run",
            "--json",
        ],
    );
    assert_eq!(dry["dryRun"], true);
    assert_eq!(dry["instances"][0]["name"], "survival");
    assert_eq!(dry["instances"][0]["action"], "created");
    assert_eq!(
        dry["instances"][0]["files"]["created"],
        json!(["config/test.toml"])
    );
    assert!(!is_instance(&data_home, "survival"));

    let created = json_line(
        &data_home,
        &["sync", manifest_file.to_str().unwrap(), "--json"],
    );
    assert_eq!(created["dryRun"], false);
    assert_eq!(created["instances"][0]["action"], "created");
    assert!(is_instance(&data_home, "survival"));

    let unchanged = json_line(
        &data_home,
        &["sync", manifest_file.to_str().unwrap(), "--json"],
    );
    assert_eq!(unchanged["instances"][0]["action"], "unchanged");
    assert_eq!(unchanged["instances"][0]["options"]["unchanged"], 1);
    assert_eq!(unchanged["instances"][0]["servers"]["unchanged"], 1);
    assert_eq!(unchanged["instances"][0]["files"]["unchanged"], 1);

    let exported_one = data_home.join("out-single.toml");
    let game_dir = instance_dir(&data_home, "survival").join(".minecraft");
    fs::create_dir_all(game_dir.join("resourcepacks")).unwrap();
    fs::write(game_dir.join("resourcepacks/manual.zip"), b"manual").unwrap();
    let exp = json_line(
        &data_home,
        &[
            "manifest",
            "export",
            "survival",
            exported_one.to_str().unwrap(),
            "--include-options",
            "--json",
        ],
    );
    assert_eq!(exp["layout"], "single");
    assert_eq!(exp["instances"], json!(["survival"]));
    assert_eq!(exp["skipped"][0]["kind"], "resourcepack");
    assert_eq!(exp["skipped"][0]["name"], "manual.zip");
    assert_eq!(exp["skipped"][0]["reason"], "unmanaged file");
    assert!(exported_one.is_file());

    let exported_all = data_home.join("out-multi.toml");
    let exp_all = json_line(
        &data_home,
        &[
            "manifest",
            "export",
            "--all",
            exported_all.to_str().unwrap(),
            "--unpinned",
            "--json",
        ],
    );
    assert_eq!(exp_all["layout"], "multi");
    assert_eq!(exp_all["instances"], json!(["survival"]));
    assert!(exported_all.is_file());
}

mod common;

use std::{collections::BTreeMap, fs, path::PathBuf};

use kiri_core::{
    Error,
    dedicated_server::properties::Properties,
    instance::{QuickPlay, Resolution},
    manifest::{
        ContentSpec, DEFAULT_MANIFEST_FILE, FileSpec, InstanceManifest, LoaderSpec, Manifest,
        ManifestLayout,
        reconcile::{
            FileSyncAction, FilesSyncOutcome, InstancePlanKind, ServersSyncOutcome, apply_files,
            apply_options, apply_servers, apply_settings, ensure_matching_side, export_instance,
            new_instance, plan_files, plan_instance, plan_options, plan_servers,
        },
        resolve_manifest_path,
    },
    options::Options,
    paths::Paths,
    registry::instance::InstanceRegistry,
    server::{self, Server},
};
use kiri_meta::{
    loader::{Loader, LoaderKind},
    side::Side,
};
use kiri_registry::PersistedRegistry;

#[test]
fn parses_single_instance_with_all_fields_and_round_trips() {
    let input = r#"
name = "survival"
description = "Modded survival pack"
version = "1.21.4"
memory = 4096
java = "/opt/jdk-21/bin/java"
jvm_args = ["-XX:+UseG1GC", "-Dfoo=bar"]
resolution = "1920x1080"
demo = true
quick_play_path = "qp.json"
wrapper = ["gamemoderun"]
overrides = "overrides"

[loader]
kind = "fabric"
version = "0.16.10"

[quick_play]
multiplayer = "127.0.0.1:25565"

[env]
DRI_PRIME = "1"

[mods]
aaa-disabled = { version = "1.0.0", enabled = false }
local-mod = { file = "local/extra.jar", enabled = false }
lithium = "*"
sodium = "0.6.5"
zzz-unpinned-disabled = { enabled = false }

[resourcepacks]
faithful = "latest"

[shaderpacks]
iris-shaders = { file = "shaders/pack.zip" }

[datapacks."My World"]
terralith = "2.5.4"
disabled-pack = { version = "*", enabled = false }

[options]
fov = 0.5
fullscreen = false
renderDistance = 16
lang = "en_us"

[files]
"config/a-inline.toml" = { content = "enabled = true\n" }
"config/z-source.json" = "files/z-source.json"

[[servers]]
name = "Local"
address = "127.0.0.1:25565"
"#;

    let manifest = Manifest::parse(input).unwrap();
    assert_eq!(manifest.layout, ManifestLayout::Single);
    assert_eq!(manifest.instances.len(), 1);
    let inst = &manifest.instances[0];
    assert_eq!(inst.name, "survival");
    assert_eq!(inst.description.as_deref(), Some("Modded survival pack"));
    assert_eq!(inst.version, "1.21.4");
    assert_eq!(inst.side, Side::Client);
    assert_eq!(
        inst.loader,
        Some(LoaderSpec::pinned(LoaderKind::Fabric, "0.16.10"))
    );
    assert_eq!(inst.memory, Some(4096));
    assert_eq!(inst.java, Some(PathBuf::from("/opt/jdk-21/bin/java")));
    assert_eq!(inst.jvm_args, ["-XX:+UseG1GC", "-Dfoo=bar"]);
    assert_eq!(
        inst.resolution,
        Some(Resolution {
            width: 1920,
            height: 1080
        })
    );
    assert!(inst.demo);
    assert_eq!(
        inst.quick_play,
        Some(QuickPlay::Multiplayer("127.0.0.1:25565".to_owned()))
    );
    assert_eq!(inst.quick_play_path, Some(PathBuf::from("qp.json")));
    assert_eq!(inst.wrapper, ["gamemoderun"]);
    assert_eq!(inst.env.get("DRI_PRIME").map(String::as_str), Some("1"));
    assert_eq!(
        inst.mods.get("sodium"),
        Some(&ContentSpec::modrinth(Some("0.6.5".to_owned()), true))
    );
    assert_eq!(
        inst.mods.get("lithium"),
        Some(&ContentSpec::modrinth(None, true))
    );
    assert_eq!(
        inst.mods.get("aaa-disabled"),
        Some(&ContentSpec::modrinth(Some("1.0.0".to_owned()), false))
    );
    assert_eq!(
        inst.mods.get("zzz-unpinned-disabled"),
        Some(&ContentSpec::modrinth(None, false))
    );
    assert_eq!(
        inst.mods.get("local-mod"),
        Some(&ContentSpec::file("local/extra.jar", false))
    );
    assert_eq!(
        inst.resourcepacks.get("faithful"),
        Some(&ContentSpec::modrinth(None, true))
    );
    assert_eq!(
        inst.shaderpacks.get("iris-shaders"),
        Some(&ContentSpec::file("shaders/pack.zip", true))
    );
    assert_eq!(inst.options.get("fov").map(String::as_str), Some("0.5"));
    assert_eq!(
        inst.options.get("fullscreen").map(String::as_str),
        Some("false")
    );
    assert_eq!(
        inst.options.get("renderDistance").map(String::as_str),
        Some("16")
    );
    assert_eq!(
        inst.files.get("config/a-inline.toml"),
        Some(&FileSpec::Content("enabled = true\n".to_owned()))
    );
    assert_eq!(
        inst.files.get("config/z-source.json"),
        Some(&FileSpec::Source(PathBuf::from("files/z-source.json")))
    );
    assert_eq!(
        inst.servers,
        vec![Server {
            name: "Local".to_owned(),
            address: "127.0.0.1:25565".to_owned(),
        }]
    );

    // Round-trip through to_toml (specifically exercises mixed compact & table entries without ValueAfterTable).
    let encoded = manifest.to_toml().unwrap();
    let reparsed = Manifest::parse(&encoded).unwrap();
    assert_eq!(reparsed, manifest);
}

#[test]
fn parses_multi_instance_and_shorthand_forms_and_round_trips() {
    let input = r#"
[instances.local-server]
version = "1.21.4"
side = "server"
loader = "paper 123"
memory = 2048

[instances.local-server.plugins]
luckperms = "5.4.145"
custom = { file = "plugins/custom.jar" }

[instances.local-server.options]
server-port = 25566
online-mode = false

[instances.client]
version = "1.21.4"
loader = "neo"
resolution = { width = 1280, height = 720 }
quick_play = { singleplayer = "TestWorld" }

[instances.client.mods]
jei = "*"
"#;

    let manifest = Manifest::parse(input).unwrap();
    assert_eq!(manifest.layout, ManifestLayout::Multi);
    assert_eq!(manifest.instances.len(), 2);

    let client = manifest.select(&["CLIENT".to_owned()]).unwrap();
    assert_eq!(client.len(), 1);
    assert_eq!(client[0].name, "client");
    assert_eq!(
        client[0].loader,
        Some(LoaderSpec::unpinned(LoaderKind::NeoForge))
    );
    assert_eq!(
        client[0].resolution,
        Some(Resolution {
            width: 1280,
            height: 720
        })
    );
    assert_eq!(
        client[0].quick_play,
        Some(QuickPlay::Singleplayer("TestWorld".to_owned()))
    );

    let server = manifest.select(&["local-server".to_owned()]).unwrap();
    assert_eq!(server[0].side, Side::Server);
    assert_eq!(
        server[0].loader,
        Some(LoaderSpec::pinned(LoaderKind::Paper, "123"))
    );

    let encoded = manifest.to_toml().unwrap();
    let reparsed = Manifest::parse(&encoded).unwrap();
    assert_eq!(reparsed, manifest);
}

#[test]
fn accepts_vanilla_and_unpinned_loader_syntaxes() {
    for loader_toml in ["", "loader = \"vanilla\"", "[loader]\nkind = \"vanilla\""] {
        let input = format!("name = \"a\"\nversion = \"1.21.4\"\n{loader_toml}\n");
        let parsed = Manifest::parse(&input).unwrap();
        assert_eq!(parsed.instances[0].loader, None, "input={input}");
    }

    for loader_toml in [
        "loader = \"fabric\"",
        "loader = \"fabric *\"",
        "loader = \"fabric latest\"",
        "[loader]\nkind = \"fabric\"",
        "[loader]\nkind = \"fabric\"\nversion = \"*\"",
    ] {
        let input = format!("name = \"a\"\nversion = \"1.21.4\"\n{loader_toml}\n");
        let parsed = Manifest::parse(&input).unwrap();
        assert_eq!(
            parsed.instances[0].loader,
            Some(LoaderSpec::unpinned(LoaderKind::Fabric)),
            "input={input}"
        );
    }
}

#[test]
fn rejects_invalid_manifests_with_clear_errors() {
    let cases = [
        ("", "empty"),
        ("version = \"1.21.4\"", "missing required field 'name'"),
        (
            "name = \"a\"\nversion = \"1.21.4\"\n[instances.b]\nversion = \"1.21.4\"",
            "cannot mix",
        ),
        ("[instances]", "no instances"),
        (
            "[instances.Main]\nversion = \"1.21.4\"\n[instances.main]\nversion = \"1.21.4\"",
            "duplicate instance name",
        ),
        (
            "[instances.a]\nname = \"b\"\nversion = \"1.21.4\"",
            "conflicting name",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\nunknown_key = 1",
            "unknown field",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\nloader = \"paper\"",
            "only runs as a server",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\nloader = \"vanilla 1.0\"",
            "does not take a version",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\nmemory = 0",
            "memory must be greater than zero",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\nresolution = \"0x720\"",
            "greater than zero",
        ),
        (
            "name = \"s\"\nversion = \"1.21.4\"\nside = \"server\"\ndemo = true",
            "only valid for client",
        ),
        (
            "name = \"s\"\nversion = \"1.21.4\"\nside = \"server\"\n[[servers]]\nname = \"A\"\naddress = \"localhost\"",
            "only valid for client",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\n[mods]\nsodium = \"*\"",
            "requires a mod loader",
        ),
        (
            "name = \"s\"\nversion = \"1.21.4\"\nside = \"server\"\nloader = \"paper\"\n[mods]\nsodium = \"*\"",
            "use [plugins], not [mods]",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\nloader = \"fabric\"\n[plugins]\nluckperms = \"*\"",
            "requires a paper server",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\nloader = \"fabric\"\n[mods]\nsodium = { version = \"1.0\", file = \"a.jar\" }",
            "both 'version' and 'file'",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\nloader = \"fabric\"\n[mods]\nsodium = { file = \"not-a-jar.zip\" }",
            "must be a *.jar file",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\nloader = \"fabric\"\n[mods]\nSodium = \"*\"\nsodium = \"*\"",
            "duplicate entry",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\n[files]\n\"../escape.txt\" = { content = \"bad\" }",
            "unsafe path",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\n[files]\n\"config/a.toml\" = { source = \"a\", content = \"b\" }",
            "both 'source' and 'content'",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\n[files]\n\"config/a.toml\" = {}",
            "either 'source' or 'content'",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\n[[servers]]\nname = \"Dup\"\naddress = \"a\"\n[[servers]]\nname = \"Dup\"\naddress = \"b\"",
            "duplicate server",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\nside = \"server\"\n[options]\n\"bad key\" = \"1\"",
            "invalid server property",
        ),
        (
            "name = \"a\"\nversion = \"1.21.4\"\n[options]\n\"bad:key\" = \"1\"",
            "colon",
        ),
    ];

    for (input, expected) in cases {
        let err = Manifest::parse(input)
            .expect_err(&format!("expected error for:\n{input}"))
            .to_string();
        assert!(
            err.to_lowercase().contains(&expected.to_lowercase()),
            "expected {expected:?} in error {err:?} for:\n{input}"
        );
    }
}

#[test]
fn select_reports_missing_instance_and_deduplicates_case_insensitively() {
    let manifest = Manifest::parse(
        r#"
[instances.one]
version = "1.21.4"
[instances.two]
version = "1.21.4"
"#,
    )
    .unwrap();

    let picked = manifest
        .select(&["ONE".to_owned(), "one".to_owned()])
        .unwrap();
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].name, "one");

    assert!(matches!(
        manifest.select(&["missing".to_owned()]),
        Err(Error::NotFound {
            what: "manifest instance",
            ..
        })
    ));
}

#[test]
fn resolves_manifest_path_for_default_file_and_directory() {
    let dir = common::fresh_dir("manifest_resolve_path");
    assert_eq!(
        resolve_manifest_path(None),
        PathBuf::from(DEFAULT_MANIFEST_FILE)
    );
    assert_eq!(
        resolve_manifest_path(Some(&dir)),
        dir.join(DEFAULT_MANIFEST_FILE)
    );
    let custom = dir.join("pack.toml");
    assert_eq!(resolve_manifest_path(Some(&custom)), custom);
}

#[test]
fn plans_and_applies_settings_options_servers_and_files_idempotently() {
    let dir = common::fresh_dir("manifest_reconcile");
    let paths = Paths::new(dir.join("data"));
    let manifest_dir = dir.join("pack");
    fs::create_dir_all(manifest_dir.join("overrides/config")).unwrap();
    fs::write(manifest_dir.join("overrides/config/base.toml"), "a = 1\n").unwrap();
    fs::write(
        manifest_dir.join("overrides/config/shared.toml"),
        "from_overrides\n",
    )
    .unwrap();
    fs::write(manifest_dir.join("extra.txt"), "extra-bytes").unwrap();

    let mut declared = InstanceManifest::new("survival", "1.21.4");
    declared.description = Some("Test".to_owned());
    declared.loader = Some(LoaderSpec::pinned(LoaderKind::Fabric, "0.16.10"));
    declared.memory = Some(4096);
    declared.options.insert("fov".to_owned(), "0.5".to_owned());
    declared
        .options
        .insert("renderDistance".to_owned(), "16".to_owned());
    declared.servers.push(Server {
        name: "Home".to_owned(),
        address: "127.0.0.1:25565".to_owned(),
    });
    declared.overrides = Some(PathBuf::from("overrides"));
    declared.files.insert(
        "config/shared.toml".to_owned(),
        FileSpec::Content("from_files\n".to_owned()),
    );
    declared.files.insert(
        "config/extra.txt".to_owned(),
        FileSpec::Source(PathBuf::from("extra.txt")),
    );

    let resolved_loader = Some(Loader::fabric("0.16.10"));
    assert_eq!(
        plan_instance(None, &declared, resolved_loader.as_ref()).unwrap(),
        InstancePlanKind::Create
    );
    assert_eq!(
        plan_options(&paths, None, Side::Client, &declared.options)
            .unwrap()
            .changes
            .len(),
        2
    );
    assert_eq!(
        plan_servers(&paths, None, &declared.servers)
            .unwrap()
            .added
            .len(),
        1
    );
    let initial_files = plan_files(
        &manifest_dir,
        None,
        declared.overrides.as_deref(),
        &declared.files,
    )
    .unwrap();
    assert_eq!(initial_files.created().count(), 3);

    // Create instance and apply all changes.
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    let created = new_instance(&declared, resolved_loader.clone());
    registry.add(created.clone()).unwrap();
    let game_dir = paths.instance_game_dir(&created.id);

    assert_eq!(
        apply_options(&paths, &created.id, Side::Client, &declared.options).unwrap(),
        2
    );
    assert_eq!(
        apply_servers(&paths, &created.id, &declared.servers).unwrap(),
        ServersSyncOutcome {
            added: 1,
            updated: 0,
            unchanged: 0,
        }
    );
    let files_plan = plan_files(
        &manifest_dir,
        Some(&game_dir),
        declared.overrides.as_deref(),
        &declared.files,
    )
    .unwrap();
    assert_eq!(
        apply_files(&game_dir, &files_plan).unwrap(),
        FilesSyncOutcome {
            created: 3,
            updated: 0,
            unchanged: 0,
        }
    );

    // Verify [files] took precedence over overrides for shared.toml.
    assert_eq!(
        fs::read_to_string(game_dir.join("config/shared.toml")).unwrap(),
        "from_files\n"
    );
    assert_eq!(
        fs::read_to_string(game_dir.join("config/base.toml")).unwrap(),
        "a = 1\n"
    );
    assert_eq!(
        fs::read_to_string(game_dir.join("config/extra.txt")).unwrap(),
        "extra-bytes"
    );

    // Second pass is completely unchanged (idempotent).
    let stored = registry.entries().get("survival").unwrap().clone();
    assert_eq!(
        plan_instance(Some(&stored), &declared, resolved_loader.as_ref()).unwrap(),
        InstancePlanKind::Unchanged
    );
    assert!(
        plan_options(&paths, Some(&stored.id), Side::Client, &declared.options)
            .unwrap()
            .is_empty()
    );
    assert!(
        plan_servers(&paths, Some(&stored.id), &declared.servers)
            .unwrap()
            .is_empty()
    );
    let second_files = plan_files(
        &manifest_dir,
        Some(&game_dir),
        declared.overrides.as_deref(),
        &declared.files,
    )
    .unwrap();
    assert!(!second_files.has_changes());
    assert_eq!(second_files.unchanged_count(), 3);

    // Mutate manifest and verify diff + update works cleanly.
    declared.memory = Some(6144);
    declared.options.insert("fov".to_owned(), "0.75".to_owned());
    declared.servers[0].address = "127.0.0.1:25566".to_owned();
    declared.files.insert(
        "config/shared.toml".to_owned(),
        FileSpec::Content("updated\n".to_owned()),
    );

    match plan_instance(Some(&stored), &declared, resolved_loader.as_ref()).unwrap() {
        InstancePlanKind::Update(changes) => {
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0].field, "memory");
        }
        other => panic!("expected update, got {other:?}"),
    }
    let mut updated_instance = stored.clone();
    apply_settings(&mut updated_instance, &declared, resolved_loader);
    assert_eq!(updated_instance.max_memory_mib, Some(6144));

    assert_eq!(
        apply_options(&paths, &stored.id, Side::Client, &declared.options).unwrap(),
        1
    );
    assert_eq!(
        Options::load(&paths.instance_options(&stored.id))
            .unwrap()
            .iter()
            .collect::<BTreeMap<_, _>>()
            .get("fov"),
        Some(&"0.75")
    );
    assert_eq!(
        apply_servers(&paths, &stored.id, &declared.servers).unwrap(),
        ServersSyncOutcome {
            added: 0,
            updated: 1,
            unchanged: 0,
        }
    );
    assert_eq!(
        server::list(&paths.instance_servers(&stored.id)).unwrap()[0].address,
        "127.0.0.1:25566"
    );
    let update_files = plan_files(
        &manifest_dir,
        Some(&game_dir),
        declared.overrides.as_deref(),
        &declared.files,
    )
    .unwrap();
    assert_eq!(update_files.updated().count(), 1);
    assert_eq!(update_files.unchanged_count(), 2);
    assert_eq!(
        apply_files(&game_dir, &update_files).unwrap(),
        FilesSyncOutcome {
            created: 0,
            updated: 1,
            unchanged: 2,
        }
    );
}

#[test]
fn server_options_and_side_mismatch_and_export_work() {
    let dir = common::fresh_dir("manifest_server_reconcile");
    let paths = Paths::new(dir.join("data"));
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    let mut srv_spec = InstanceManifest::new("local", "1.21.4");
    srv_spec.side = Side::Server;
    srv_spec.loader = Some(LoaderSpec::pinned(LoaderKind::Paper, "123"));
    srv_spec
        .options
        .insert("server-port".to_owned(), "25570".to_owned());
    srv_spec
        .options
        .insert("online-mode".to_owned(), "false".to_owned());

    // Local server defaults already include online-mode=false, so only server-port is a change on create!
    let opt_plan = plan_options(&paths, None, Side::Server, &srv_spec.options).unwrap();
    assert_eq!(opt_plan.changes.len(), 1);
    assert_eq!(opt_plan.changes[0].key, "server-port");
    assert_eq!(opt_plan.unchanged, 1);

    let created = new_instance(&srv_spec, Some(Loader::paper("123")));
    registry.add(created.clone()).unwrap();
    assert_eq!(
        apply_options(&paths, &created.id, Side::Server, &srv_spec.options).unwrap(),
        1
    );
    let props = Properties::load(&paths.instance_server_properties(&created.id)).unwrap();
    assert_eq!(props.get("server-port").as_deref(), Some("25570"));
    assert_eq!(props.get("server-ip").as_deref(), Some("127.0.0.1"));

    // Side mismatch is rejected cleanly.
    let client_spec = InstanceManifest::new("local", "1.21.4");
    assert!(matches!(
        ensure_matching_side(&created, &client_spec),
        Err(Error::ManifestSideMismatch {
            existing: "server",
            declared: "client",
            ..
        })
    ));

    // Export with and without options & pinning.
    let exported_pinned = export_instance(&paths, &created, true, true).unwrap();
    assert_eq!(exported_pinned.side, Side::Server);
    assert_eq!(
        exported_pinned.loader,
        Some(LoaderSpec::pinned(LoaderKind::Paper, "123"))
    );
    assert_eq!(
        exported_pinned
            .options
            .get("server-port")
            .map(String::as_str),
        Some("25570")
    );

    let exported_unpinned = export_instance(&paths, &created, false, false).unwrap();
    assert_eq!(
        exported_unpinned.loader,
        Some(LoaderSpec::unpinned(LoaderKind::Paper))
    );
    assert!(exported_unpinned.options.is_empty());
}

#[cfg(unix)]
#[test]
fn rejects_symlink_escape_when_syncing_files() {
    use std::os::unix::fs::symlink;

    let dir = common::fresh_dir("manifest_symlink_safety");
    let game_dir = dir.join("game");
    let outside = dir.join("outside");
    fs::create_dir_all(&game_dir).unwrap();
    fs::create_dir_all(&outside).unwrap();
    symlink(&outside, game_dir.join("config")).unwrap();

    let mut files = BTreeMap::new();
    files.insert(
        "config/evil.toml".to_owned(),
        FileSpec::Content("pwned = true\n".to_owned()),
    );
    let err = plan_files(&dir, Some(&game_dir), None, &files).unwrap_err();
    assert!(matches!(err, Error::UnsafePath(_)), "got {err:?}");
    assert!(!outside.join("evil.toml").exists());
}

#[test]
fn files_plan_detects_missing_sources_and_world_creation() {
    let dir = common::fresh_dir("manifest_files_checks");
    let mut missing = BTreeMap::new();
    missing.insert(
        "config/a.toml".to_owned(),
        FileSpec::Source(PathBuf::from("nope.toml")),
    );
    assert!(matches!(
        plan_files(&dir, None, None, &missing),
        Err(Error::NotFound {
            what: "manifest file",
            ..
        })
    ));

    let mut world_files = BTreeMap::new();
    world_files.insert(
        "saves/survival/level.dat".to_owned(),
        FileSpec::Content("dummy".to_owned()),
    );
    let plan = plan_files(&dir, None, None, &world_files).unwrap();
    assert!(plan.creates_world(Side::Client, "survival"));
    assert!(!plan.creates_world(Side::Client, "other"));
    assert!(!plan.creates_world(Side::Server, "survival"));

    let mut srv_world = BTreeMap::new();
    srv_world.insert(
        "world/level.dat".to_owned(),
        FileSpec::Content("dummy".to_owned()),
    );
    let srv_plan = plan_files(&dir, None, None, &srv_world).unwrap();
    assert!(srv_plan.creates_world(Side::Server, "world"));
    assert!(!srv_plan.creates_world(Side::Server, "other"));
}

#[test]
fn detects_file_sync_action_for_existing_and_new_files() {
    let dir = common::fresh_dir("manifest_file_actions");
    let game_dir = dir.join("game");
    fs::create_dir_all(game_dir.join("config")).unwrap();
    fs::write(game_dir.join("config/same.toml"), "same").unwrap();
    fs::write(game_dir.join("config/diff.toml"), "old").unwrap();

    let mut files = BTreeMap::new();
    files.insert(
        "config/same.toml".to_owned(),
        FileSpec::Content("same".to_owned()),
    );
    files.insert(
        "config/diff.toml".to_owned(),
        FileSpec::Content("new".to_owned()),
    );
    files.insert(
        "config/add.toml".to_owned(),
        FileSpec::Content("add".to_owned()),
    );

    let plan = plan_files(&dir, Some(&game_dir), None, &files).unwrap();
    let actions: BTreeMap<_, _> = plan
        .entries
        .iter()
        .map(|entry| (entry.target.as_str(), entry.action))
        .collect();
    assert_eq!(actions["config/same.toml"], FileSyncAction::Unchanged);
    assert_eq!(actions["config/diff.toml"], FileSyncAction::Update);
    assert_eq!(actions["config/add.toml"], FileSyncAction::Create);
}

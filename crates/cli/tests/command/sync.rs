use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use kiri_cli::{
    command::{
        action::{Action, ManifestAction, SyncAction},
        build, manifest,
        sync::{SyncEndpoints, execute_with_endpoints},
    },
    context::Context,
};
use kiri_core::{
    Error as CoreError,
    dedicated_server::properties::Properties,
    game_lock::hold_while_running,
    manifest::{ContentSpec, Manifest, ManifestLayout},
    options::Options,
    paths::Paths,
    registry::instance::InstanceRegistry,
    server::{self, Server},
};
use kiri_meta::{loader::Loader, side::Side};
use kiri_mods::manifest::ModManifest;
use kiri_registry::PersistedRegistry;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

use crate::{
    action,
    common::{data_home_with_installable_version, sha1_hex, stored},
    error, suggested,
};

// Gzip-compressed NBT document: {"Data": {"LevelName": "survival"}}
const LEVEL_DAT: &[u8] = &[
    31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 227, 98, 96, 224, 98, 96, 113, 73, 44, 73, 228, 96, 224,
    244, 73, 45, 75, 205, 241, 75, 204, 77, 101, 224, 40, 46, 45, 42, 203, 44, 75, 204, 97, 96, 0,
    0, 22, 87, 195, 53, 34, 0, 0, 0,
];

struct MockServer {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl MockServer {
    async fn start(mut handler: impl FnMut(&str) -> (u16, Vec<u8>) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reqs = Arc::clone(&requests);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let mut received = Vec::new();
                let mut buf = [0u8; 4096];
                while let Ok(read) = socket.read(&mut buf).await {
                    if read == 0 {
                        break;
                    }
                    received.extend_from_slice(&buf[..read]);
                    if received.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&received);
                let path = text
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();
                reqs.lock().unwrap().push(path.clone());
                let (status, body) = handler(&path);
                let head = format!(
                    "HTTP/1.1 {status} Test\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            }
        });
        Self { url, requests }
    }

    fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

fn seed_fabric_profile(paths: &Paths, game_version: &str, loader_version: &str) {
    let fabric_jar = paths.root().join(format!(
        "libraries/net/fabricmc/fabric-loader/{loader_version}/fabric-loader-{loader_version}.jar"
    ));
    fs::create_dir_all(fabric_jar.parent().unwrap()).unwrap();
    fs::write(&fabric_jar, b"fabric-loader-jar").unwrap();

    let profile = paths
        .loader_profile(
            kiri_meta::loader::LoaderKind::Fabric,
            game_version,
            loader_version,
        )
        .unwrap();
    fs::create_dir_all(profile.parent().unwrap()).unwrap();
    fs::write(
        &profile,
        serde_json::json!({
            "id": format!("fabric-loader-{loader_version}-{game_version}"),
            "inheritsFrom": game_version,
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries": [{
                "name": format!("net.fabricmc:fabric-loader:{loader_version}"),
                "url": "https://maven.fabricmc.net/"
            }]
        })
        .to_string(),
    )
    .unwrap();

    let cache = paths.cache();
    fs::create_dir_all(&cache).unwrap();
    fs::write(
        cache.join(format!("fabric_loaders_{game_version}.json")),
        serde_json::json!([
            { "loader": { "version": loader_version, "stable": true } }
        ])
        .to_string(),
    )
    .unwrap();
}

fn modrinth_version_json(
    id: &str,
    project_id: &str,
    number: &str,
    filename: &str,
    url: &str,
    bytes: &[u8],
    dependencies: &str,
) -> String {
    format!(
        r#"{{
            "id": "{id}",
            "project_id": "{project_id}",
            "name": "{project_id} {number}",
            "version_number": "{number}",
            "game_versions": ["1.0"],
            "loaders": ["fabric"],
            "version_type": "release",
            "date_published": "2025-01-01T00:00:00Z",
            "files": [{{
                "hashes": {{ "sha1": "{sha1}" }},
                "url": "{url}",
                "filename": "{filename}",
                "primary": true,
                "size": {size}
            }}],
            "dependencies": {dependencies}
        }}"#,
        sha1 = sha1_hex(std::str::from_utf8(bytes).unwrap()),
        size = bytes.len(),
    )
}

fn project_json(id: &str, slug: &str, project_type: &str) -> Vec<u8> {
    format!(
        r#"{{"id":"{id}","slug":"{slug}","title":"{slug}","description":"","project_type":"{project_type}"}}"#
    )
    .into_bytes()
}

#[test]
fn sync_and_manifest_commands_parse_and_validate_flags() {
    assert_eq!(action("sync"), Action::Sync(SyncAction::default()));
    assert_eq!(
        action("sync pack.toml --dry-run --keep-extra --upgrade --instance a --instance b"),
        Action::Sync(SyncAction {
            path: Some(PathBuf::from("pack.toml")),
            instances: vec!["a".to_owned(), "b".to_owned()],
            dry_run: true,
            keep_extra: true,
            upgrade: true,
            offline: false,
        })
    );
    assert_eq!(
        action("sync --offline --dry-run ./dir/kiri.toml"),
        Action::Sync(SyncAction {
            path: Some(PathBuf::from("./dir/kiri.toml")),
            instances: Vec::new(),
            dry_run: true,
            keep_extra: false,
            upgrade: false,
            offline: true,
        })
    );

    assert!(error("sync --dry-run --dry-run").contains("duplicate flag"));
    assert!(error("sync --upgrade --offline").contains("cannot be used together"));
    assert!(error("sync --instance").contains("expected a value"));
    assert!(error("sync --instance \"\"").contains("cannot be empty"));
    assert!(error("sync a.toml b.toml").contains("only one manifest path"));
    assert!(error("sync --bogus").contains("unknown sync flag"));

    assert_eq!(
        action("manifest check"),
        Action::Manifest(ManifestAction::Check { path: None })
    );
    assert_eq!(
        action("manifest validate pack.toml"),
        Action::Manifest(ManifestAction::Check {
            path: Some(PathBuf::from("pack.toml"))
        })
    );
    assert_eq!(
        action("manifest export main"),
        Action::Manifest(ManifestAction::Export {
            instance: Some("main".to_owned()),
            all: false,
            output: None,
            unpinned: false,
            include_options: false,
        })
    );
    assert_eq!(
        action("manifest export main out.toml --unpinned --include-options"),
        Action::Manifest(ManifestAction::Export {
            instance: Some("main".to_owned()),
            all: false,
            output: Some(PathBuf::from("out.toml")),
            unpinned: true,
            include_options: true,
        })
    );
    assert_eq!(
        action("manifest export --all --include-options all.toml"),
        Action::Manifest(ManifestAction::Export {
            instance: None,
            all: true,
            output: Some(PathBuf::from("all.toml")),
            unpinned: false,
            include_options: true,
        })
    );

    assert!(error("manifest export main --unpinned --unpinned").contains("duplicate flag"));
    assert!(error("manifest export main --bogus").contains("unknown export flag"));
    assert!(error("manifest export main a.toml b.toml").contains("only one output path"));
}

#[test]
fn sync_and_manifest_suggestions_and_help_work() {
    let top = suggested("");
    assert!(top.contains(&"sync".to_owned()));
    assert!(top.contains(&"manifest".to_owned()));

    let sync_flags = suggested("sync ");
    for flag in [
        "--dry-run",
        "--keep-extra",
        "--upgrade",
        "--offline",
        "--instance",
    ] {
        assert!(sync_flags.contains(&flag.to_owned()), "missing {flag}");
    }

    let after_upgrade = suggested("sync --upgrade ");
    assert!(!after_upgrade.contains(&"--upgrade".to_owned()));
    assert!(!after_upgrade.contains(&"--offline".to_owned()));
    assert!(after_upgrade.contains(&"--dry-run".to_owned()));

    let after_offline = suggested("sync --offline ");
    assert!(!after_offline.contains(&"--offline".to_owned()));
    assert!(!after_offline.contains(&"--upgrade".to_owned()));

    assert_eq!(suggested("manifest "), vec!["check", "export"]);
    assert_eq!(suggested("manifest export "), vec!["--all", "main", "play"]);
    let after_unpinned = suggested("manifest export main --unpinned ");
    assert!(!after_unpinned.contains(&"--unpinned".to_owned()));
    assert!(after_unpinned.contains(&"--include-options".to_owned()));

    let commands = build();
    let cand = crate::candidates();
    for topic in ["sync", "manifest", "manifest check", "manifest export"] {
        assert!(commands.help_page(&cand, topic).is_ok(), "help {topic}");
    }
}

#[tokio::test]
async fn full_fabric_modded_sync_upgrade_prune_export_offline_and_lock_safeguard() {
    let data_home = data_home_with_installable_version("cli_sync_full_fabric");
    let paths = Paths::new(data_home.join("kiri"));
    seed_fabric_profile(&paths, "1.0", "0.16.10");

    let lithium_state = Arc::new(Mutex::new((
        "v-lit-1",
        "0.14.0",
        "lithium-0.14.0.jar",
        b"lithium-v1".as_slice(),
    )));
    let lithium_for_server = Arc::clone(&lithium_state);
    let server_url = Arc::new(Mutex::new(String::new()));
    let url_for_server = Arc::clone(&server_url);

    let modrinth = MockServer::start(move |path| {
        let base = url_for_server.lock().unwrap().clone();
        match path {
            "/project/sodium" | "/project/p-sod" => (200, project_json("p-sod", "sodium", "mod")),
            "/project/lithium" | "/project/p-lit" => (200, project_json("p-lit", "lithium", "mod")),
            "/project/fabric-api" | "/project/p-fapi" => {
                (200, project_json("p-fapi", "fabric-api", "mod"))
            }
            "/project/extra" | "/project/p-extra" => (200, project_json("p-extra", "extra", "mod")),
            "/project/faithful" | "/project/p-rp" => {
                (200, project_json("p-rp", "faithful", "resourcepack"))
            }
            "/project/terralith" | "/project/p-dp" => {
                (200, project_json("p-dp", "terralith", "mod"))
            }
            p if p.starts_with("/project/p-sod/version") => (
                200,
                format!(
                    "[{}]",
                    modrinth_version_json(
                        "v-sod-1",
                        "p-sod",
                        "0.6.5",
                        "sodium-0.6.5.jar",
                        &format!("{base}/files/sodium.jar"),
                        b"sodium-v1",
                        r#"[{"project_id":"p-fapi","dependency_type":"required"}]"#,
                    )
                )
                .into_bytes(),
            ),
            p if p.starts_with("/project/p-lit/version") => {
                let (id, num, fname, bytes) = *lithium_for_server.lock().unwrap();
                (
                    200,
                    format!(
                        "[{}]",
                        modrinth_version_json(
                            id,
                            "p-lit",
                            num,
                            fname,
                            &format!("{base}/files/{fname}"),
                            bytes,
                            "[]",
                        )
                    )
                    .into_bytes(),
                )
            }
            p if p.starts_with("/project/p-fapi/version") => (
                200,
                format!(
                    "[{}]",
                    modrinth_version_json(
                        "v-fapi-1",
                        "p-fapi",
                        "0.110.0",
                        "fapi-0.110.0.jar",
                        &format!("{base}/files/fapi.jar"),
                        b"fapi-v1",
                        "[]",
                    )
                )
                .into_bytes(),
            ),
            p if p.starts_with("/project/p-extra/version") => (
                200,
                format!(
                    "[{}]",
                    modrinth_version_json(
                        "v-extra-1",
                        "p-extra",
                        "1.0.0",
                        "extra-1.0.0.jar",
                        &format!("{base}/files/extra.jar"),
                        b"extra-v1",
                        "[]",
                    )
                )
                .into_bytes(),
            ),
            p if p.starts_with("/project/p-rp/version") => (
                200,
                format!(
                    "[{}]",
                    modrinth_version_json(
                        "v-rp-1",
                        "p-rp",
                        "1.2",
                        "faithful.zip",
                        &format!("{base}/files/faithful.zip"),
                        b"faithful-zip",
                        "[]",
                    )
                )
                .into_bytes(),
            ),
            p if p.starts_with("/project/p-dp/version") => (
                200,
                format!(
                    "[{}]",
                    modrinth_version_json(
                        "v-dp-1",
                        "p-dp",
                        "2.5.0",
                        "terralith.zip",
                        &format!("{base}/files/terralith.zip"),
                        b"terralith-zip",
                        "[]",
                    )
                )
                .into_bytes(),
            ),
            "/files/sodium.jar" => (200, b"sodium-v1".to_vec()),
            "/files/lithium-0.14.0.jar" => (200, b"lithium-v1".to_vec()),
            "/files/lithium-0.15.0.jar" => (200, b"lithium-v2".to_vec()),
            "/files/fapi.jar" => (200, b"fapi-v1".to_vec()),
            "/files/extra.jar" => (200, b"extra-v1".to_vec()),
            "/files/faithful.zip" => (200, b"faithful-zip".to_vec()),
            "/files/terralith.zip" => (200, b"terralith-zip".to_vec()),
            _ => (404, Vec::new()),
        }
    })
    .await;
    *server_url.lock().unwrap() = modrinth.url.clone();

    let pack_dir = data_home.join("pack");
    fs::create_dir_all(pack_dir.join("overrides/config")).unwrap();
    fs::create_dir_all(pack_dir.join("overrides/saves/survival")).unwrap();
    fs::create_dir_all(pack_dir.join("local")).unwrap();
    fs::write(pack_dir.join("overrides/config/base.toml"), "ok = true\n").unwrap();
    fs::write(
        pack_dir.join("overrides/saves/survival/level.dat"),
        LEVEL_DAT,
    )
    .unwrap();
    fs::write(pack_dir.join("local/custom.jar"), b"custom-mod-bytes").unwrap();

    let manifest_path = pack_dir.join("kiri.toml");
    fs::write(
        &manifest_path,
        r#"
name = "survival"
description = "Fabric survival"
version = "1.0"
loader = "fabric 0.16.10"
memory = 4096
overrides = "overrides"

[mods]
sodium = "0.6.5"
lithium = { version = "*", enabled = false }
extra = "1.0.0"

[resourcepacks]
faithful = "1.2"

[datapacks.survival]
terralith = "2.5.0"

[options]
fov = 0.5
renderDistance = 16

[files]
"config/inline.toml" = { content = "inline = true\n" }

[[servers]]
name = "Local"
address = "127.0.0.1:25565"
"#,
    )
    .unwrap();

    let context = Context::new(paths.clone());
    let endpoints = SyncEndpoints {
        modrinth_url: Some(modrinth.url.clone()),
    };

    // 1. Dry-run makes zero mutations on disk.
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            dry_run: true,
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();
    assert!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("survival")
            .is_none()
    );

    // 2. Real sync creates the instance and installs everything.
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();

    let inst = stored(&paths, "survival");
    assert_eq!(inst.version, "1.0");
    assert_eq!(inst.loader, Some(Loader::fabric("0.16.10")));
    assert_eq!(inst.max_memory_mib, Some(4096));
    assert_eq!(inst.description.as_deref(), Some("Fabric survival"));
    let game_dir = paths.instance_game_dir(&inst.id);
    assert!(game_dir.join("mods/sodium-0.6.5.jar").is_file());
    assert!(game_dir.join("mods/lithium-0.14.0.jar.disabled").is_file());
    assert!(game_dir.join("mods/fapi-0.110.0.jar").is_file());
    assert!(game_dir.join("mods/extra-1.0.0.jar").is_file());
    assert!(game_dir.join("resourcepacks/faithful.zip").is_file());
    assert!(
        game_dir
            .join("saves/survival/datapacks/terralith.zip")
            .is_file()
    );
    assert_eq!(
        fs::read_to_string(game_dir.join("config/base.toml")).unwrap(),
        "ok = true\n"
    );
    assert_eq!(
        fs::read_to_string(game_dir.join("config/inline.toml")).unwrap(),
        "inline = true\n"
    );
    assert_eq!(
        server::list(&paths.instance_servers(&inst.id)).unwrap(),
        vec![Server {
            name: "Local".to_owned(),
            address: "127.0.0.1:25565".to_owned(),
        }]
    );
    let opts: std::collections::BTreeMap<_, _> = Options::load(&paths.instance_options(&inst.id))
        .unwrap()
        .iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    assert_eq!(opts.get("fov").map(String::as_str), Some("0.5"));
    assert_eq!(opts.get("renderDistance").map(String::as_str), Some("16"));

    // 3. Second sync is idempotent and makes ZERO Modrinth requests.
    let reqs_after_first = modrinth.request_count();
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();
    assert_eq!(modrinth.request_count(), reqs_after_first);

    // 4. Export manifest and verify pinned versions, disabled flag, dep exclusion, servers & datapacks.
    // Drop an unmanaged jar too to verify export skips it cleanly and sync leaves it untouched.
    fs::write(game_dir.join("mods/manual.jar"), b"unmanaged").unwrap();
    let exported_path = data_home.join("exported.toml");
    manifest::execute(
        &context,
        ManifestAction::Export {
            instance: Some("survival".to_owned()),
            all: false,
            output: Some(exported_path.clone()),
            unpinned: false,
            include_options: true,
        },
    )
    .unwrap();
    let exported = Manifest::load(&exported_path).unwrap().manifest;
    assert_eq!(exported.layout, ManifestLayout::Single);
    let exp_inst = &exported.instances[0];
    assert_eq!(
        exp_inst.mods.get("sodium"),
        Some(&ContentSpec::modrinth(Some("0.6.5".to_owned()), true))
    );
    assert_eq!(
        exp_inst.mods.get("lithium"),
        Some(&ContentSpec::modrinth(Some("0.14.0".to_owned()), false))
    );
    assert!(!exp_inst.mods.contains_key("fabric-api")); // auto-dependency excluded
    assert_eq!(
        exp_inst.resourcepacks.get("faithful"),
        Some(&ContentSpec::modrinth(Some("1.2".to_owned()), true))
    );
    assert!(
        exp_inst
            .datapacks
            .get("survival")
            .unwrap()
            .contains_key("terralith")
    );
    assert_eq!(exp_inst.options.get("fov").map(String::as_str), Some("0.5"));

    // 5. Update manifest: remove `extra`, enable `lithium`, add local mod, bump memory.
    fs::write(
        &manifest_path,
        r#"
name = "survival"
version = "1.0"
loader = "fabric 0.16.10"
memory = 6144
overrides = "overrides"

[mods]
sodium = "0.6.5"
lithium = "*"
custom = { file = "local/custom.jar" }

[resourcepacks]
faithful = "1.2"

[datapacks.survival]
terralith = "2.5.0"
"#,
    )
    .unwrap();

    // First with --keep-extra: `extra` is NOT removed!
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            keep_extra: true,
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();
    assert!(game_dir.join("mods/extra-1.0.0.jar").is_file());
    assert!(game_dir.join("mods/lithium-0.14.0.jar").is_file());
    assert!(game_dir.join("mods/custom.jar").is_file());
    assert!(game_dir.join("mods/manual.jar").is_file());
    assert_eq!(stored(&paths, "survival").max_memory_mib, Some(6144));

    // Now without --keep-extra: `extra` IS pruned, while `fabric-api` (dep of sodium) & `manual.jar` stay!
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();
    assert!(!game_dir.join("mods/extra-1.0.0.jar").exists());
    assert!(game_dir.join("mods/fapi-0.110.0.jar").is_file());
    assert!(game_dir.join("mods/manual.jar").is_file());

    // 6. Publish lithium 0.15.0 -> normal sync keeps 0.14.0, --upgrade upgrades to 0.15.0!
    *lithium_state.lock().unwrap() = ("v-lit-2", "0.15.0", "lithium-0.15.0.jar", b"lithium-v2");
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();
    assert!(game_dir.join("mods/lithium-0.14.0.jar").is_file());

    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            upgrade: true,
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();
    assert!(!game_dir.join("mods/lithium-0.14.0.jar").exists());
    assert!(game_dir.join("mods/lithium-0.15.0.jar").is_file());

    // 7. Offline self-repair: delete sodium.jar and run sync --offline!
    fs::remove_file(game_dir.join("mods/sodium-0.6.5.jar")).unwrap();
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            offline: true,
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();
    assert!(game_dir.join("mods/sodium-0.6.5.jar").is_file());

    // 8. Running-instance safeguard: real sync blocked, dry-run still allowed!
    let live_lock = hold_while_running(&paths, &stored(&paths, "survival")).unwrap();
    let running_err = execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(
            running_err.downcast_ref::<CoreError>(),
            Some(CoreError::InstanceRunning { .. })
        ),
        "got {running_err:#}"
    );
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            dry_run: true,
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();
    drop(live_lock);

    // Verify mods.json contains expected slugs cleanly.
    let final_manifest = ModManifest::load(&paths.instance_mods_json(&inst.id)).unwrap();
    assert!(final_manifest.get("sodium").is_some());
    assert!(final_manifest.get("lithium").is_some());
    assert!(final_manifest.get("fabric-api").is_some());
    assert!(final_manifest.get("custom").is_some());
    assert!(final_manifest.get("extra").is_none());

    // 9. Switching Fabric -> Vanilla in kiri.toml prunes all managed mods & orphaned deps, leaving manual.jar untouched!
    fs::write(
        &manifest_path,
        r#"
name = "survival"
version = "1.0"
"#,
    )
    .unwrap();
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path),
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();
    assert_eq!(stored(&paths, "survival").loader, None);
    assert!(!game_dir.join("mods/sodium-0.6.5.jar").exists());
    assert!(!game_dir.join("mods/lithium-0.15.0.jar").exists());
    assert!(!game_dir.join("mods/fapi-0.110.0.jar").exists());
    assert!(!game_dir.join("mods/custom.jar").exists());
    assert!(game_dir.join("mods/manual.jar").is_file());
}

#[tokio::test]
async fn fresh_instance_creation_rolls_back_when_mod_download_fails() {
    let data_home = data_home_with_installable_version("cli_sync_rollback");
    let paths = Paths::new(data_home.join("kiri"));
    seed_fabric_profile(&paths, "1.0", "0.16.10");

    let server_url = Arc::new(Mutex::new(String::new()));
    let url_for_server = Arc::clone(&server_url);
    let modrinth = MockServer::start(move |path| {
        let base = url_for_server.lock().unwrap().clone();
        match path {
            "/project/broken" | "/project/p-brk" => (200, project_json("p-brk", "broken", "mod")),
            p if p.starts_with("/project/p-brk/version") => (
                200,
                format!(
                    "[{}]",
                    modrinth_version_json(
                        "v-brk-1",
                        "p-brk",
                        "1.0.0",
                        "broken.jar",
                        &format!("{base}/files/broken.jar"),
                        b"expected-bytes",
                        "[]",
                    )
                )
                .into_bytes(),
            ),
            // Download returns HTTP 500 during Phase 2!
            "/files/broken.jar" => (500, Vec::new()),
            _ => (404, Vec::new()),
        }
    })
    .await;
    *server_url.lock().unwrap() = modrinth.url.clone();

    let manifest_path = data_home.join("kiri.toml");
    fs::write(
        &manifest_path,
        r#"
name = "broken-pack"
version = "1.0"
loader = "fabric 0.16.10"

[mods]
broken = "1.0.0"
"#,
    )
    .unwrap();

    let context = Context::new(paths.clone());
    let endpoints = SyncEndpoints {
        modrinth_url: Some(modrinth.url.clone()),
    };
    let err = execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path),
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("500") || err.to_string().contains("broken"),
        "{err:#}"
    );
    assert!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("broken-pack")
            .is_none(),
        "failed fresh sync must not leave behind a half-created instance"
    );
}

#[tokio::test]
async fn multi_instance_sync_filtering_side_mismatch_and_export_all() {
    let data_home = data_home_with_installable_version("cli_sync_multi");
    let paths = Paths::new(data_home.join("kiri"));

    let manifest_path = data_home.join("kiri.toml");
    fs::write(
        &manifest_path,
        r#"
[instances.local-server]
version = "1.0"
side = "server"
memory = 2048

[instances.local-server.options]
server-port = 25570
motd = "Kiri Test Server"

[instances.player]
version = "1.0"
memory = 3072

[[instances.player.servers]]
name = "Local"
address = "127.0.0.1:25570"
"#,
    )
    .unwrap();

    let context = Context::new(paths.clone());
    let endpoints = SyncEndpoints::default();

    // Sync only --instance local-server.
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            instances: vec!["local-server".to_owned()],
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();

    let reg = InstanceRegistry::load(&paths).unwrap();
    let srv = reg.entries().get("local-server").unwrap();
    assert_eq!(srv.side, Side::Server);
    assert!(reg.entries().get("player").is_none());
    let props = Properties::load(&paths.instance_server_properties(&srv.id)).unwrap();
    assert_eq!(props.get("server-port").as_deref(), Some("25570"));
    assert_eq!(props.get("motd").as_deref(), Some("Kiri Test Server"));
    assert_eq!(props.get("server-ip").as_deref(), Some("127.0.0.1"));

    // Sync all -> creates `player` too.
    execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path.clone()),
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap();
    assert!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("player")
            .is_some()
    );

    // Export --all into a multi-instance kiri.toml and validate it with `manifest check`.
    let exported_all = data_home.join("all.toml");
    manifest::execute(
        &context,
        ManifestAction::Export {
            instance: None,
            all: true,
            output: Some(exported_all.clone()),
            unpinned: true,
            include_options: true,
        },
    )
    .unwrap();
    manifest::execute(
        &context,
        ManifestAction::Check {
            path: Some(exported_all.clone()),
        },
    )
    .unwrap();
    let loaded = Manifest::load(&exported_all).unwrap().manifest;
    assert_eq!(loaded.layout, ManifestLayout::Multi);
    assert_eq!(loaded.instances.len(), 2);

    // Side mismatch on existing instance fails cleanly.
    let mismatch_path = data_home.join("mismatch.toml");
    fs::write(
        &mismatch_path,
        "name = \"local-server\"\nversion = \"1.0\"\nside = \"client\"\n",
    )
    .unwrap();
    let err = execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(mismatch_path),
            ..SyncAction::default()
        },
        &endpoints,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<CoreError>(),
        Some(CoreError::ManifestSideMismatch { .. })
    ));
}

#[test]
fn manifest_check_reports_missing_referenced_local_files() {
    let data_home = data_home_with_installable_version("cli_manifest_check_files");
    let paths = Paths::new(data_home.join("kiri"));
    let context = Context::new(paths);

    let bad = data_home.join("missing-ref.toml");
    fs::write(
        &bad,
        r#"
name = "a"
version = "1.0"
[files]
"config/a.toml" = "does-not-exist.toml"
"#,
    )
    .unwrap();
    let err = manifest::execute(&context, ManifestAction::Check { path: Some(bad) }).unwrap_err();
    assert!(
        err.to_string().contains("not found") && err.to_string().contains("does-not-exist.toml"),
        "{err:#}"
    );

    let good_dir = data_home.join("good-pack");
    fs::create_dir_all(&good_dir).unwrap();
    fs::write(good_dir.join("a.toml"), "ok = true\n").unwrap();
    fs::write(
        good_dir.join("kiri.toml"),
        r#"
name = "a"
version = "1.0"
[files]
"config/a.toml" = "a.toml"
"#,
    )
    .unwrap();
    // Directory path resolves `<dir>/kiri.toml`!
    manifest::execute(
        &context,
        ManifestAction::Check {
            path: Some(Path::new(&good_dir).to_path_buf()),
        },
    )
    .unwrap();

    // `sync <path> --instance ` suggests instances directly from the manifest!
    let multi = data_home.join("suggest-multi.toml");
    fs::write(
        &multi,
        "[instances.alpha]\nversion = \"1.0\"\n[instances.beta]\nversion = \"1.0\"\n",
    )
    .unwrap();
    let input = format!("sync {} --instance ", multi.display());
    assert_eq!(suggested(&input), vec!["alpha", "beta"]);
}

#[tokio::test]
async fn multi_instance_preflight_failure_creates_no_partial_instances() {
    let data_home = data_home_with_installable_version("cli_sync_multi_preflight");
    let paths = Paths::new(data_home.join("kiri"));
    let manifest_path = data_home.join("kiri.toml");
    fs::write(
        &manifest_path,
        r#"
[instances.first]
version = "1.0"

[instances.second]
version = "9.99.99-does-not-exist"
"#,
    )
    .unwrap();

    let context = Context::new(paths.clone());
    let err = execute_with_endpoints(
        &context,
        SyncAction {
            path: Some(manifest_path),
            ..SyncAction::default()
        },
        &SyncEndpoints::default(),
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("9.99.99-does-not-exist"),
        "{err:#}"
    );
    assert!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .iter()
            .next()
            .is_none(),
        "Phase 1 pre-flight failure must leave registry untouched"
    );
}

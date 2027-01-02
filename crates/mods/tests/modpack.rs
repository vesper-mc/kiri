mod common;

use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

use kiri_meta::{
    loader::Loader,
    mrpack::{
        EnvSupport, FORMAT_VERSION, GAME_MINECRAFT, INDEX_FILENAME, MrpackEnv, MrpackFile,
        MrpackHashes, MrpackIndex,
    },
};
use kiri_mods::{
    Error,
    manifest::{InstalledMod, ModManifest, ModrinthSource},
    modpack::{ExportOptions, export, import, inspect},
    store::Store,
};
use sha1::{Digest, Sha1};
use tokio::sync::mpsc::unbounded_channel;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

fn sha1_hex(bytes: &[u8]) -> String {
    hex::encode(Sha1::new_with_prefix(bytes).finalize())
}

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).unwrap();
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, content) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(content).unwrap();
    }

    writer.finish().unwrap();
}

fn valid_index(loader: Option<&Loader>, files: Vec<MrpackFile>) -> MrpackIndex {
    MrpackIndex {
        format_version: FORMAT_VERSION,
        game: GAME_MINECRAFT.to_owned(),
        version_id: "1.0.0".to_owned(),
        name: "Sample Pack".to_owned(),
        summary: None,
        files,
        dependencies: MrpackIndex::dependencies_for("1.20.1", loader),
    }
}

#[test]
fn inspect_parses_vanilla_and_all_loaders() {
    let dir = common::fresh_dir("modpack_inspect_loaders");
    let cases = [
        None,
        Some(Loader::fabric("0.16.9")),
        Some(Loader::forge("47.2.0")),
        Some(Loader::quilt("0.26.4")),
        Some(Loader::neoforge("21.1.72")),
    ];
    for (idx, loader) in cases.iter().enumerate() {
        let archive = dir.join(format!("pack_{idx}.mrpack"));
        let json = serde_json::to_vec(&valid_index(loader.as_ref(), Vec::new())).unwrap();
        write_zip(&archive, &[(INDEX_FILENAME, &json)]);

        let info = inspect(&archive).unwrap();
        assert_eq!(info.mc_version, "1.20.1");
        assert_eq!(info.loader.as_ref(), loader.as_ref());
    }
}

#[test]
fn inspect_rejects_invalid_archives() {
    let dir = common::fresh_dir("modpack_inspect_invalid");

    let missing_index = dir.join("missing.mrpack");
    write_zip(&missing_index, &[("other.txt", b"hi")]);
    assert!(matches!(
        inspect(&missing_index),
        Err(Error::InvalidModpack { .. })
    ));

    let wrong_version = dir.join("wrong_version.mrpack");
    let mut index = valid_index(None, Vec::new());
    index.format_version = 2;
    let json = serde_json::to_vec(&index).unwrap();
    write_zip(&wrong_version, &[(INDEX_FILENAME, &json)]);
    assert!(matches!(
        inspect(&wrong_version),
        Err(Error::InvalidModpack { .. })
    ));

    let wrong_game = dir.join("wrong_game.mrpack");
    let mut index = valid_index(None, Vec::new());
    index.game = "other".to_owned();
    let json = serde_json::to_vec(&index).unwrap();
    write_zip(&wrong_game, &[(INDEX_FILENAME, &json)]);
    assert!(matches!(
        inspect(&wrong_game),
        Err(Error::InvalidModpack { .. })
    ));

    let missing_mc = dir.join("missing_mc.mrpack");
    let mut index = valid_index(None, Vec::new());
    index.dependencies.clear();
    let json = serde_json::to_vec(&index).unwrap();
    write_zip(&missing_mc, &[(INDEX_FILENAME, &json)]);
    assert!(matches!(
        inspect(&missing_mc),
        Err(Error::InvalidModpack { .. })
    ));

    let multi_loader = dir.join("multi_loader.mrpack");
    let mut index = valid_index(Some(&Loader::fabric("0.16.9")), Vec::new());
    index
        .dependencies
        .insert("forge".to_owned(), "47.2.0".to_owned());
    let json = serde_json::to_vec(&index).unwrap();
    write_zip(&multi_loader, &[(INDEX_FILENAME, &json)]);
    assert!(matches!(
        inspect(&multi_loader),
        Err(Error::InvalidModpack { .. })
    ));
}

#[tokio::test]
async fn import_downloads_with_fallback_and_applies_client_overrides() {
    let mod_bytes = b"sodium-jar-contents".to_vec();
    let mod_sha1 = sha1_hex(&mod_bytes);
    let mod_size = mod_bytes.len() as u64;
    let payload = mod_bytes.clone();
    let server = common::Server::serve(move |path| {
        if path.starts_with("/bad/") {
            (500, b"mirror down".to_vec())
        } else {
            (200, payload.clone())
        }
    })
    .await;

    let dir = common::fresh_dir("modpack_import");
    let archive = dir.join("pack.mrpack");
    let game_dir = dir.join(".minecraft");
    let index = valid_index(
        Some(&Loader::fabric("0.16.9")),
        vec![
            MrpackFile {
                path: "mods/sodium.jar".to_owned(),
                hashes: MrpackHashes {
                    sha1: mod_sha1,
                    sha512: None,
                },
                env: None,
                downloads: vec![
                    format!("{}/bad/sodium.jar", server.url),
                    format!("{}/good/sodium.jar", server.url),
                ],
                file_size: mod_size,
            },
            MrpackFile {
                path: "mods/server-only.jar".to_owned(),
                hashes: MrpackHashes {
                    sha1: "0000000000000000000000000000000000000000".to_owned(),
                    sha512: None,
                },
                env: Some(MrpackEnv {
                    client: EnvSupport::Unsupported,
                    server: EnvSupport::Required,
                }),
                downloads: vec![format!("{}/good/server-only.jar", server.url)],
                file_size: 1,
            },
        ],
    );
    let json = serde_json::to_vec(&index).unwrap();
    write_zip(
        &archive,
        &[
            (INDEX_FILENAME, &json),
            ("overrides/options.txt", b"base-options"),
            ("overrides/config/pack.toml", b"enabled = true"),
            ("client-overrides/options.txt", b"client-options"),
            ("server-overrides/server.properties", b"motd=hi"),
        ],
    );

    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let outcome = import(
        &http,
        &archive,
        &game_dir,
        &Store::new(dir.join("store")),
        &events,
    )
    .await
    .unwrap();

    assert_eq!(outcome.downloaded_files, 1);
    assert_eq!(outcome.override_files, 2);
    assert_eq!(
        fs::read(game_dir.join("mods/sodium.jar")).unwrap(),
        mod_bytes
    );
    assert_eq!(
        fs::read(
            Store::new(dir.join("store"))
                .path(&sha1_hex(&mod_bytes))
                .unwrap()
        )
        .unwrap(),
        mod_bytes
    );
    assert!(!game_dir.join("mods/server-only.jar").exists());
    assert_eq!(
        fs::read_to_string(game_dir.join("options.txt")).unwrap(),
        "client-options"
    );
    assert_eq!(
        fs::read_to_string(game_dir.join("config/pack.toml")).unwrap(),
        "enabled = true"
    );
    assert!(!game_dir.join("server.properties").exists());
}

#[tokio::test]
async fn import_rejects_path_traversal_in_files_and_overrides() {
    let dir = common::fresh_dir("modpack_traversal");
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();

    let bad_file_archive = dir.join("bad_file.mrpack");
    let index = valid_index(
        None,
        vec![MrpackFile {
            path: "../escape.jar".to_owned(),
            hashes: MrpackHashes {
                sha1: "0000000000000000000000000000000000000000".to_owned(),
                sha512: None,
            },
            env: None,
            downloads: vec!["https://example.com/escape.jar".to_owned()],
            file_size: 1,
        }],
    );
    let json = serde_json::to_vec(&index).unwrap();
    write_zip(&bad_file_archive, &[(INDEX_FILENAME, &json)]);
    assert!(matches!(
        import(
            &http,
            &bad_file_archive,
            &dir.join("game1"),
            &Store::new(dir.join("store")),
            &events
        )
        .await,
        Err(Error::UnsafePath(_))
    ));

    let bad_override_archive = dir.join("bad_override.mrpack");
    let index = valid_index(None, Vec::new());
    let json = serde_json::to_vec(&index).unwrap();
    write_zip(
        &bad_override_archive,
        &[
            (INDEX_FILENAME, &json),
            ("overrides/../escape.txt", b"nope"),
        ],
    );
    assert!(matches!(
        import(
            &http,
            &bad_override_archive,
            &dir.join("game2"),
            &Store::new(dir.join("store")),
            &events
        )
        .await,
        Err(Error::UnsafePath(_))
    ));
}

#[tokio::test]
async fn export_round_trip_separates_remote_mods_overrides_and_exclusions() {
    let dir = common::fresh_dir("modpack_export");
    let game_dir = dir.join("source/.minecraft");
    let mods_dir = game_dir.join("mods");
    let manifest_path = dir.join("source/mods.json");
    let output = dir.join("out.mrpack");

    fs::create_dir_all(&mods_dir).unwrap();
    fs::create_dir_all(game_dir.join("config")).unwrap();
    fs::create_dir_all(game_dir.join("saves/world1")).unwrap();
    fs::create_dir_all(game_dir.join("logs")).unwrap();
    fs::create_dir_all(game_dir.join("crash-reports")).unwrap();

    let managed_bytes = b"managed-sodium-jar".to_vec();
    let managed_sha1 = sha1_hex(&managed_bytes);
    let server = common::Server::serve({
        let payload = managed_bytes.clone();
        move |_| (200, payload.clone())
    })
    .await;
    let managed_url = format!("{}/sodium.jar", server.url);
    fs::write(mods_dir.join("sodium.jar"), &managed_bytes).unwrap();
    fs::write(mods_dir.join("custom.jar"), b"local-jar").unwrap();
    fs::write(game_dir.join("config/test.toml"), b"key = 1").unwrap();
    fs::write(game_dir.join("saves/world1/level.dat"), b"world").unwrap();
    fs::write(game_dir.join("logs/latest.log"), b"log").unwrap();
    fs::write(game_dir.join("crash-reports/crash.txt"), b"crash").unwrap();
    fs::write(game_dir.join("config/.DS_Store"), b"ds").unwrap();
    fs::write(game_dir.join("config/debug.log"), b"dbg").unwrap();

    let mut manifest = ModManifest::default();
    manifest.upsert(InstalledMod {
        slug: "sodium".to_owned(),
        title: "Sodium".to_owned(),
        filename: "sodium.jar".to_owned(),
        sha1: managed_sha1.clone(),
        size: managed_bytes.len() as u64,
        dependency: false,
        modrinth: Some(ModrinthSource {
            project_id: "p1".to_owned(),
            version_id: "v1".to_owned(),
            version_number: "0.5.8".to_owned(),
            url: Some(managed_url.clone()),
            sha512: None,
            dependencies: None,
        }),
    });
    manifest.save(&manifest_path).unwrap();

    let loader = Loader::fabric("0.16.9");
    let outcome = export(&ExportOptions {
        name: "Exported Pack",
        version_id: "1.0.0",
        summary: Some("Pack summary"),
        game_version: "1.20.1",
        loader: Some(&loader),
        game_dir: &game_dir,
        manifest_path: &manifest_path,
        output: &output,
    })
    .unwrap();
    assert_eq!(outcome.remote_files, 1);
    assert_eq!(outcome.override_files, 2);

    let info = inspect(&output).unwrap();
    assert_eq!(info.mc_version, "1.20.1");
    assert_eq!(info.loader, Some(loader));
    assert_eq!(info.index.files.len(), 1);
    assert_eq!(info.index.files[0].path, "mods/sodium.jar");
    assert_eq!(info.index.files[0].hashes.sha1, managed_sha1);
    assert!(info.index.files[0].hashes.sha512.is_some());
    assert_eq!(info.index.files[0].downloads, vec![managed_url]);

    let mut archive = ZipArchive::new(File::open(&output).unwrap()).unwrap();
    let names: Vec<String> = (0..archive.len())
        .map(|index| {
            archive
                .by_index(index)
                .unwrap()
                .name()
                .unwrap()
                .into_owned()
        })
        .collect();
    assert!(names.contains(&"overrides/mods/custom.jar".to_owned()));
    assert!(names.contains(&"overrides/config/test.toml".to_owned()));
    assert!(!names.contains(&"overrides/mods/sodium.jar".to_owned()));
    assert!(!names.iter().any(|name| name.contains("saves/")));
    assert!(!names.iter().any(|name| name.contains("logs/")));
    assert!(!names.iter().any(|name| name.contains("crash-reports/")));
    assert!(!names.iter().any(|name| name.contains(".DS_Store")));
    assert!(!names.iter().any(|name| name.ends_with(".log")));

    let target_game_dir = dir.join("imported/.minecraft");
    let http = kiri_net::http::client().unwrap();
    let (events, _receiver) = unbounded_channel();
    let imported = import(
        &http,
        &output,
        &target_game_dir,
        &Store::new(dir.join("store")),
        &events,
    )
    .await
    .unwrap();
    assert_eq!(imported.downloaded_files, 1);
    assert_eq!(imported.override_files, 2);
    assert_eq!(
        fs::read(target_game_dir.join("mods/sodium.jar")).unwrap(),
        managed_bytes
    );
    assert_eq!(
        fs::read(target_game_dir.join("mods/custom.jar")).unwrap(),
        b"local-jar"
    );
    assert_eq!(
        fs::read(target_game_dir.join("config/test.toml")).unwrap(),
        b"key = 1"
    );
}

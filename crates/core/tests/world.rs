mod common;

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use kiri_core::{
    Error, backup,
    game_lock::hold_while_running,
    instance::Instance,
    paths::Paths,
    registry::instance::InstanceRegistry,
    world::{self, World},
};
use kiri_meta::{
    nbt::{Compound, Document, Tag, Text},
    side::Side,
};
use kiri_registry::PersistedRegistry;
use zip::{ZipWriter, write::SimpleFileOptions};

fn paths_with_instances(test: &str, names: &[&str]) -> Paths {
    let paths = Paths::new(common::fresh_dir(test));
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    names
        .iter()
        .for_each(|name| registry.add(Instance::new(*name, "1.20.1")).unwrap());
    paths
}

fn level(name: &str) -> Vec<u8> {
    let mut data = Compound::default();
    data.insert("LevelName", Tag::String(Text::from(name)));
    data.insert("DayTime", Tag::Long(42));
    let mut root = Compound::default();
    root.insert("Data", Tag::Compound(data));
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder
        .write_all(&Document::new(root).to_bytes().unwrap())
        .unwrap();
    encoder.finish().unwrap()
}

fn write_world(directory: &Path, name: &str) {
    fs::create_dir_all(directory.join("region")).unwrap();
    fs::write(directory.join("level.dat"), level(name)).unwrap();
    fs::write(directory.join("region/r.0.0.mca"), "chunks").unwrap();
}

fn zip_file(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = ZipWriter::new(File::create(path).unwrap());
    for (name, contents) in entries {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(contents).unwrap();
    }

    writer.finish().unwrap();
}

fn world(directory: &str, name: &str) -> World {
    World {
        directory: directory.to_owned(),
        name: name.to_owned(),
    }
}

fn paths_with_server(test: &str, name: &str) -> Paths {
    let paths = Paths::new(common::fresh_dir(test));
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    registry
        .add(Instance {
            side: Side::Server,
            ..Instance::new(name, "1.20.1")
        })
        .unwrap();
    paths
}

#[test]
fn list_shows_directories_with_the_name_from_the_game() {
    let paths = paths_with_instances("world_list", &["main"]);
    let id = common::stored(&paths, "main").id;
    assert!(world::list(&paths, &id, Side::Client).unwrap().is_empty());
    let saves = paths.instance_saves_dir(&id);
    write_world(&saves.join("b"), "Mein Wald");
    fs::create_dir_all(saves.join("a")).unwrap();
    fs::create_dir_all(saves.join(".tmp.staging")).unwrap();
    fs::write(saves.join("readme.txt"), "ignored").unwrap();

    assert_eq!(
        world::list(&paths, &id, Side::Client).unwrap(),
        [world("a", "a"), world("b", "Mein Wald")]
    );
}

#[test]
fn find_accepts_the_directory_or_an_unambiguous_name() {
    let paths = paths_with_instances("world_find", &["main"]);
    let id = common::stored(&paths, "main").id;
    let saves = paths.instance_saves_dir(&id);
    write_world(&saves.join("a"), "Wald");
    write_world(&saves.join("b"), "Twin");
    write_world(&saves.join("c"), "Twin");

    assert_eq!(
        world::find(&paths, &id, Side::Client, "b").unwrap(),
        world("b", "Twin")
    );
    assert_eq!(
        world::find(&paths, &id, Side::Client, "wald")
            .unwrap()
            .directory,
        "a"
    );
    assert!(matches!(
        world::find(&paths, &id, Side::Client, "twin"),
        Err(Error::AmbiguousWorld { .. })
    ));
    ["missing", "../saves", ""].iter().for_each(|name| {
        assert!(matches!(
            world::find(&paths, &id, Side::Client, name),
            Err(Error::NotFound { what: "world", .. })
        ));
    });
}

#[test]
fn rename_changes_only_the_name_and_keeps_backups_attached() {
    let paths = paths_with_instances("world_rename", &["main"]);
    let instance = common::stored(&paths, "main");
    let saves = paths.instance_saves_dir(&instance.id);
    write_world(&saves.join("w"), "Old");
    backup::backup_world(&paths, &instance, "w", Some("snap")).unwrap();

    world::rename(&paths, &instance, &world("w", "Old"), "Neu/🌲").unwrap();

    assert_eq!(
        world::list(&paths, &instance.id, Side::Client).unwrap(),
        [world("w", "Neu/🌲")]
    );
    let mut bytes = Vec::new();
    GzDecoder::new(File::open(saves.join("w/level.dat")).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    let stored = Document::from_bytes(&bytes).unwrap();
    assert_eq!(
        stored.root.compound("Data").unwrap().get("DayTime"),
        Some(&Tag::Long(42))
    );
    assert_eq!(
        backup::list_world_backups(&paths, &instance.id, Some("w"))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_damaged_level_file_is_left_alone() {
    let paths = paths_with_instances("world_damaged", &["main"]);
    let instance = common::stored(&paths, "main");
    let saves = paths.instance_saves_dir(&instance.id);
    fs::create_dir_all(saves.join("w")).unwrap();
    fs::write(saves.join("w/level.dat"), "damaged").unwrap();

    assert!(world::rename(&paths, &instance, &world("w", "w"), "new").is_err());

    assert_eq!(
        fs::read_to_string(saves.join("w/level.dat")).unwrap(),
        "damaged"
    );
}

#[test]
fn import_finds_the_world_inside_an_archive() {
    let paths = paths_with_instances("world_import_zip", &["main"]);
    let instance = common::stored(&paths, "main");
    let archive = paths.root().join("download-v2.zip");
    zip_file(
        &archive,
        &[
            ("readme.txt", b"hi"),
            ("maps/Castle/level.dat", &level("The Castle")),
            ("maps/Castle/region/r.0.0.mca", b"chunks"),
            ("maps/Castle/old/level.dat", &level("nested")),
        ],
    );

    let first = world::import(&paths, &instance, &archive, None).unwrap();
    let second = world::import(&paths, &instance, &archive, Some("My: Castle")).unwrap();

    assert_eq!(first, world("Castle", "The Castle"));
    assert_eq!(second, world("My- Castle", "My: Castle"));
    let saves = paths.instance_saves_dir(&instance.id);
    assert_eq!(
        fs::read_to_string(saves.join("Castle/region/r.0.0.mca")).unwrap(),
        "chunks"
    );
    assert!(!saves.join("Castle/readme.txt").exists());
    assert!(matches!(
        world::import(&paths, &instance, &archive, None),
        Err(Error::AlreadyExists { what: "world", .. })
    ));
}

#[test]
fn import_uses_the_file_name_when_the_world_is_not_in_a_directory() {
    let paths = paths_with_instances("world_import_flat", &["main"]);
    let instance = common::stored(&paths, "main");
    let archive = paths.root().join("Flat Map.zip");
    zip_file(&archive, &[("level.dat", &level("Flat"))]);

    assert_eq!(
        world::import(&paths, &instance, &archive, None).unwrap(),
        world("Flat Map", "Flat")
    );
}

#[test]
fn import_copies_a_directory() {
    let paths = paths_with_instances("world_import_dir", &["main"]);
    let instance = common::stored(&paths, "main");
    let source = paths.root().join("elsewhere");
    write_world(&source, "Elsewhere");

    world::import(&paths, &instance, &source, None).unwrap();

    assert!(source.join("level.dat").is_file());
    assert!(
        paths
            .instance_saves_dir(&instance.id)
            .join("elsewhere/region/r.0.0.mca")
            .is_file()
    );
}

#[test]
fn import_refuses_what_is_not_exactly_one_safe_world() {
    let paths = paths_with_instances("world_import_refused", &["main"]);
    let instance = common::stored(&paths, "main");
    let empty = paths.root().join("empty");
    fs::create_dir_all(&empty).unwrap();
    let without_world = paths.root().join("none.zip");
    zip_file(&without_world, &[("notlevel.dat", b"x")]);
    let several = paths.root().join("several.zip");
    zip_file(
        &several,
        &[("a/level.dat", &level("a")), ("b/level.dat", &level("b"))],
    );
    let escaping = paths.root().join("escaping.zip");
    zip_file(
        &escaping,
        &[("level.dat", &level("x")), ("../../evil.txt", b"x")],
    );
    let import = |source: &Path| world::import(&paths, &instance, source, None);

    assert!(matches!(import(&empty), Err(Error::NotAWorld { .. })));
    assert!(matches!(
        import(&without_world),
        Err(Error::NotAWorld { .. })
    ));
    assert!(matches!(import(&several), Err(Error::SeveralWorlds { .. })));
    assert!(matches!(import(&escaping), Err(Error::UnsafePath(_))));
    assert!(matches!(
        import(&paths.root().join("missing.zip")),
        Err(Error::NotFound { .. })
    ));
    assert_eq!(
        fs::read_dir(paths.instance_saves_dir(&instance.id))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn an_exported_world_can_be_imported_again() {
    let paths = paths_with_instances("world_export", &["main", "other"]);
    let instance = common::stored(&paths, "main");
    write_world(
        &paths.instance_saves_dir(&instance.id).join("w"),
        "Mein Wald",
    );
    let archive = paths.root().join("out/w.zip");

    let files = world::export(&paths, &instance, &world("w", "Mein Wald"), &archive).unwrap();
    let imported = world::import(&paths, &common::stored(&paths, "other"), &archive, None).unwrap();

    assert_eq!(files, 2);
    assert_eq!(imported, world("w", "Mein Wald"));
}

#[test]
fn copy_leaves_the_original_and_can_rename_the_copy() {
    let paths = paths_with_instances("world_copy", &["main", "other"]);
    let main = common::stored(&paths, "main");
    let other = common::stored(&paths, "other");
    write_world(&paths.instance_saves_dir(&main.id).join("w"), "Wald");
    let source = world("w", "Wald");

    let across = world::copy(&paths, &main, &source, &other, None).unwrap();
    let beside = world::copy(&paths, &main, &source, &main, Some("Test")).unwrap();

    assert_eq!(across, source);
    assert_eq!(beside, world("Test", "Test"));
    assert!(matches!(
        world::copy(&paths, &main, &source, &main, None),
        Err(Error::AlreadyExists { .. })
    ));
    assert_eq!(
        world::find(&paths, &main.id, Side::Client, "w").unwrap(),
        source
    );
}

#[test]
fn remove_deletes_the_world_but_not_its_backups() {
    let paths = paths_with_instances("world_remove", &["main"]);
    let instance = common::stored(&paths, "main");
    let saves = paths.instance_saves_dir(&instance.id);
    write_world(&saves.join("w"), "Wald");
    backup::backup_world(&paths, &instance, "w", Some("snap")).unwrap();

    world::remove(&paths, &instance, &world("w", "Wald")).unwrap();

    assert_eq!(fs::read_dir(&saves).unwrap().count(), 0);
    backup::restore_world(&paths, &instance, "w", "snap").unwrap();
    assert_eq!(
        world::find(&paths, &instance.id, Side::Client, "Wald")
            .unwrap()
            .directory,
        "w"
    );
}

#[test]
fn worlds_of_a_running_instance_can_be_added_but_not_changed_or_read() {
    let paths = paths_with_instances("world_running", &["main"]);
    let instance = common::stored(&paths, "main");
    let saves = paths.instance_saves_dir(&instance.id);
    write_world(&saves.join("base"), "Base");
    let extra = paths.root().join("extra");
    write_world(&extra, "Extra");
    let found = world::find(&paths, &instance.id, Side::Client, "base").unwrap();
    let backup = backup::backup_world(&paths, &instance, "base", None).unwrap();
    let archive = paths.root().join("base.zip");
    let _running = hold_while_running(&paths, &instance).unwrap();

    let renamed = world::rename(&paths, &instance, &found, "New");
    let removed = world::remove(&paths, &instance, &found);
    let exported = world::export(&paths, &instance, &found, &archive);
    let copied = world::copy(&paths, &instance, &found, &instance, Some("copy"));
    let backed_up = backup::backup_world(&paths, &instance, "base", Some("live"));
    let restored = backup::restore_world(&paths, &instance, "base", &backup.name);
    let imported = world::import(&paths, &instance, &extra, None);

    assert!(matches!(renamed, Err(Error::InstanceRunning { .. })));
    assert!(matches!(removed, Err(Error::InstanceRunning { .. })));
    assert!(matches!(exported, Err(Error::InstanceRunning { .. })));
    assert!(matches!(copied, Err(Error::InstanceRunning { .. })));
    assert!(matches!(backed_up, Err(Error::InstanceRunning { .. })));
    assert!(matches!(restored, Err(Error::InstanceRunning { .. })));
    assert!(imported.is_ok());
    assert!(!archive.exists());
    assert_eq!(
        world::find(&paths, &instance.id, Side::Client, "base").unwrap(),
        found
    );
}

#[test]
fn server_worlds_live_in_the_game_dir_and_ignore_non_world_directories() {
    let paths = paths_with_server("world_server_list", "srv");
    let server = common::stored(&paths, "srv");
    let game_dir = paths.instance_game_dir(&server.id);
    write_world(&game_dir.join("world"), "Overworld");
    write_world(&game_dir.join("world_nether"), "Nether");
    for ignored in ["mods", "plugins", "logs", "config", ".tmp.staging"] {
        fs::create_dir_all(game_dir.join(ignored)).unwrap();
    }

    assert_eq!(
        world::list(&paths, &server.id, Side::Server).unwrap(),
        [world("world", "Overworld"), world("world_nether", "Nether")]
    );
    assert_eq!(
        world::find(&paths, &server.id, Side::Server, "overworld").unwrap(),
        world("world", "Overworld")
    );
    for non_world in ["mods", "plugins", "logs", "config"] {
        assert!(matches!(
            world::find(&paths, &server.id, Side::Server, non_world),
            Err(Error::NotFound { what: "world", .. })
        ));
        assert!(matches!(
            world::export(
                &paths,
                &server,
                &world(non_world, non_world),
                &paths.root().join("bad.zip")
            ),
            Err(Error::NotFound { what: "world", .. })
        ));
        assert!(matches!(
            world::remove(&paths, &server, &world(non_world, non_world)),
            Err(Error::NotFound { what: "world", .. })
        ));
        assert!(game_dir.join(non_world).is_dir());
    }
}

#[test]
fn server_import_and_copy_follow_level_name_or_explicit_name() {
    let paths = paths_with_server("world_server_import_copy", "srv");
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    registry.add(Instance::new("client", "1.20.1")).unwrap();
    registry
        .add(Instance {
            side: Side::Server,
            ..Instance::new("other-srv", "1.20.1")
        })
        .unwrap();
    let server = common::stored(&paths, "srv");
    let other_server = common::stored(&paths, "other-srv");
    let client = common::stored(&paths, "client");
    let source = paths.root().join("map-dir");
    write_world(&source, "Adventure");
    let archive = paths.root().join("map.zip");
    zip_file(
        &archive,
        &[("CustomFolder/level.dat", &level("Archive World"))],
    );

    let default_imported = world::import(&paths, &server, &source, None).unwrap();
    assert_eq!(default_imported, world("world", "Adventure"));
    assert!(
        paths
            .instance_game_dir(&server.id)
            .join("world/level.dat")
            .is_file()
    );

    fs::write(
        paths.instance_server_properties(&server.id),
        "level-name=realm\n",
    )
    .unwrap();
    let property_imported = world::import(&paths, &server, &archive, None).unwrap();
    assert_eq!(property_imported, world("realm", "Archive World"));

    let explicit_imported = world::import(&paths, &server, &source, Some("sandbox")).unwrap();
    assert_eq!(explicit_imported, world("sandbox", "sandbox"));

    let to_client = world::copy(&paths, &server, &default_imported, &client, None).unwrap();
    assert_eq!(to_client, world("world", "Adventure"));
    assert!(
        paths
            .instance_saves_dir(&client.id)
            .join("world/level.dat")
            .is_file()
    );

    let from_client = world::copy(&paths, &client, &to_client, &other_server, None).unwrap();
    assert_eq!(from_client, world("world", "Adventure"));
    let exported_zip = paths.root().join("server-world.zip");
    assert_eq!(
        world::export(&paths, &server, &default_imported, &exported_zip).unwrap(),
        2
    );
    world::rename(&paths, &server, &default_imported, "Renamed Server").unwrap();
    assert_eq!(
        world::find(&paths, &server.id, Side::Server, "world").unwrap(),
        world("world", "Renamed Server")
    );
    let copied_explicit = world::copy(
        &paths,
        &server,
        &default_imported,
        &other_server,
        Some("alt"),
    )
    .unwrap();
    assert_eq!(copied_explicit, world("alt", "alt"));
    world::remove(&paths, &server, &explicit_imported).unwrap();
    assert!(!paths.instance_game_dir(&server.id).join("sandbox").exists());
}

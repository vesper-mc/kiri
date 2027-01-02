use std::fs;

use kiri_cli::{
    command::{
        action::{Action, ContentAction, ContentPlace},
        build,
        candidates::Candidates,
        content::{content_places, toggle_message},
        parse,
    },
    theme::palettes,
};
use kiri_core::{instance::InstanceId, paths::Paths};
use kiri_meta::side::Side;
use kiri_mods::{
    content::ContentKind,
    manifest::{InstalledMod, ModManifest, ModrinthSource},
};

use crate::{action, candidates, common::data_home_with_manifest};

fn on_mods(action: ContentAction) -> Action {
    let place = ContentPlace {
        kind: ContentKind::Mod,
        world: None,
    };
    Action::Content(place, action)
}

#[test]
fn an_instance_has_a_place_for_each_kind_and_one_for_datapacks_per_world() {
    let paths = Paths::new(data_home_with_manifest("cli-content-places").join("kiri"));
    let id = InstanceId::parse("main").unwrap();
    ["a", "b"]
        .iter()
        .for_each(|world| fs::create_dir_all(paths.instance_saves_dir(&id).join(world)).unwrap());

    let places: Vec<_> = content_places(&paths, &id, Side::Client)
        .unwrap()
        .into_iter()
        .map(|place| (place.kind, place.world))
        .collect();

    assert_eq!(
        places,
        [
            (ContentKind::Mod, None),
            (ContentKind::Plugin, None),
            (ContentKind::ResourcePack, None),
            (ContentKind::ShaderPack, None),
            (ContentKind::DataPack, Some("a".to_owned())),
            (ContentKind::DataPack, Some("b".to_owned())),
        ]
    );
}

#[test]
fn server_content_places_include_only_real_world_datapacks() {
    let paths = Paths::new(data_home_with_manifest("cli-content-places-server").join("kiri"));
    let id = InstanceId::parse("srv").unwrap();
    let game_dir = paths.instance_game_dir(&id);
    fs::create_dir_all(game_dir.join("world")).unwrap();
    fs::write(game_dir.join("world/level.dat"), "level").unwrap();
    fs::create_dir_all(game_dir.join("mods")).unwrap();

    let places: Vec<_> = content_places(&paths, &id, Side::Server)
        .unwrap()
        .into_iter()
        .map(|place| (place.kind, place.world))
        .collect();

    assert_eq!(
        places,
        [
            (ContentKind::Mod, None),
            (ContentKind::Plugin, None),
            (ContentKind::ResourcePack, None),
            (ContentKind::ShaderPack, None),
            (ContentKind::DataPack, Some("world".to_owned())),
        ]
    );
}

#[test]
fn local_files_are_added_by_path() {
    assert_eq!(
        action("mod add main a.jar \"my mods/b.jar\""),
        on_mods(ContentAction::Add {
            instance: "main".to_owned(),
            files: vec!["a.jar".into(), "my mods/b.jar".into()],
        })
    );
}

#[test]
fn packs_have_the_same_commands_as_mods() {
    let install = ContentAction::Install {
        instance: "main".to_owned(),
        project: "faithful".to_owned(),
        version: None,
    };
    [
        ("resourcepack", ContentKind::ResourcePack),
        ("rp", ContentKind::ResourcePack),
        ("shader", ContentKind::ShaderPack),
        ("plugin", ContentKind::Plugin),
        ("plugins", ContentKind::Plugin),
        ("pl", ContentKind::Plugin),
    ]
    .into_iter()
    .for_each(|(name, kind)| {
        assert_eq!(
            action(&format!("{name} install main faithful")),
            Action::Content(ContentPlace { kind, world: None }, install.clone())
        );
    });
}

#[test]
fn datapacks_belong_to_a_world() {
    let place = ContentPlace {
        kind: ContentKind::DataPack,
        world: Some("survival".to_owned()),
    };
    assert_eq!(
        action("datapack install main survival terralith"),
        Action::Content(
            place.clone(),
            ContentAction::Install {
                instance: "main".to_owned(),
                project: "terralith".to_owned(),
                version: None,
            }
        )
    );
    assert_eq!(
        action("dp list main survival"),
        Action::Content(
            place,
            ContentAction::List {
                instance: "main".to_owned(),
            }
        )
    );
}

#[test]
fn clean_parses() {
    assert_eq!(action("clean"), Action::Clean);
}

#[test]
fn mod_search_joins_words() {
    assert_eq!(
        action("mod search sodium extra"),
        on_mods(ContentAction::Search {
            query: "sodium extra".to_owned(),
        })
    );
}

#[test]
fn mod_list_install_update_and_remove_parse() {
    assert_eq!(
        action("mod list main"),
        on_mods(ContentAction::List {
            instance: "main".to_owned(),
        })
    );
    assert_eq!(
        action("mod install main sodium"),
        on_mods(ContentAction::Install {
            instance: "main".to_owned(),
            project: "sodium".to_owned(),
            version: None,
        })
    );
    assert_eq!(
        action("mod install main sodium 0.5.8"),
        on_mods(ContentAction::Install {
            instance: "main".to_owned(),
            project: "sodium".to_owned(),
            version: Some("0.5.8".to_owned()),
        })
    );
    assert_eq!(
        action("mod update main"),
        on_mods(ContentAction::Update {
            instance: "main".to_owned(),
            project: None,
        })
    );
    assert_eq!(
        action("mod update main sodium"),
        on_mods(ContentAction::Update {
            instance: "main".to_owned(),
            project: Some("sodium".to_owned()),
        })
    );
    assert_eq!(
        action("mod enable main sodium"),
        on_mods(ContentAction::Enable {
            instance: "main".to_owned(),
            target: "sodium".to_owned(),
        })
    );
    assert_eq!(
        action("mod disable main sodium"),
        on_mods(ContentAction::Disable {
            instance: "main".to_owned(),
            target: "sodium".to_owned(),
        })
    );
    assert_eq!(
        action("mod remove main sodium"),
        on_mods(ContentAction::Remove {
            instance: "main".to_owned(),
            project: "sodium".to_owned(),
        })
    );
}

#[test]
fn mod_update_and_remove_suggest_installed_slugs() {
    let dir = data_home_with_manifest("cli_mod_suggestions");
    let paths = Paths::new(&dir);
    let mut candidates = candidates();
    let mods_json = paths.instance_mods_json(&candidates.instances[0].id);
    fs::create_dir_all(mods_json.parent().unwrap()).unwrap();
    let mut manifest = ModManifest::default();
    manifest.upsert(InstalledMod {
        slug: "sodium".to_owned(),
        title: "Sodium".to_owned(),
        filename: "sodium.jar".to_owned(),
        sha1: "0000000000000000000000000000000000000001".to_owned(),
        size: 10,
        dependency: false,
        modrinth: Some(ModrinthSource {
            project_id: "p1".to_owned(),
            version_id: "v1".to_owned(),
            version_number: "0.5.8".to_owned(),
            url: None,
            sha512: None,
            dependencies: None,
        }),
    });
    manifest.save(&mods_json).unwrap();

    candidates.paths = paths;
    let commands = build();
    let update = commands.suggest(&candidates, "mod update main ", 16);
    let remove = commands.suggest(&candidates, "mod remove main ", 16);
    assert_eq!(update.items.len(), 1);
    assert_eq!(update.items[0].text, "sodium");
    assert_eq!(update.items[0].description.as_deref(), Some("0.5.8"));
    assert_eq!(remove.items.len(), 1);
    assert_eq!(remove.items[0].text, "sodium");

    let empty = Candidates::empty(Paths::new("/nowhere"));
    assert!(parse(&commands, &empty, "mod search").is_err());
}

#[test]
fn mod_enable_and_disable_suggest_matching_state_mods() {
    let dir = data_home_with_manifest("cli_mod_toggle_suggestions");
    let paths = Paths::new(&dir);
    let mut candidates = candidates();
    let mods_dir = paths.instance_mods_dir(&candidates.instances[0].id);
    let mods_json = paths.instance_mods_json(&candidates.instances[0].id);
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("sodium.jar"), b"s").unwrap();
    fs::write(mods_dir.join("lithium.jar.disabled"), b"l").unwrap();
    fs::write(mods_dir.join("manual-on.jar"), b"a").unwrap();
    fs::write(mods_dir.join("manual-off.jar.disabled"), b"b").unwrap();

    let mut manifest = ModManifest::default();
    manifest.upsert(InstalledMod {
        slug: "sodium".to_owned(),
        title: "Sodium".to_owned(),
        filename: "sodium.jar".to_owned(),
        sha1: "0000000000000000000000000000000000000001".to_owned(),
        size: 1,
        dependency: false,
        modrinth: Some(ModrinthSource {
            project_id: "p1".to_owned(),
            version_id: "v1".to_owned(),
            version_number: "0.5.8".to_owned(),
            url: None,
            sha512: None,
            dependencies: None,
        }),
    });
    manifest.upsert(InstalledMod {
        slug: "lithium".to_owned(),
        title: "Lithium".to_owned(),
        filename: "lithium.jar".to_owned(),
        sha1: "0000000000000000000000000000000000000002".to_owned(),
        size: 1,
        dependency: false,
        modrinth: Some(ModrinthSource {
            project_id: "p2".to_owned(),
            version_id: "v1".to_owned(),
            version_number: "0.11.2".to_owned(),
            url: None,
            sha512: None,
            dependencies: None,
        }),
    });
    manifest.save(&mods_json).unwrap();

    candidates.paths = paths;
    let commands = build();

    let disable_texts: Vec<_> = commands
        .suggest(&candidates, "mod disable main ", 17)
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();
    assert_eq!(disable_texts, vec!["manual-on.jar", "sodium"]);

    let enable_texts: Vec<_> = commands
        .suggest(&candidates, "mod enable main ", 16)
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();
    assert_eq!(enable_texts, vec!["lithium", "manual-off.jar"]);

    let remove_items: Vec<_> = commands
        .suggest(&candidates, "mod remove main ", 16)
        .items
        .into_iter()
        .map(|item| (item.text, item.description))
        .collect();
    assert_eq!(
        remove_items,
        vec![
            ("lithium".to_owned(), Some("0.11.2 · disabled".to_owned())),
            (
                "manual-off.jar".to_owned(),
                Some("unmanaged · disabled".to_owned()),
            ),
            ("manual-on.jar".to_owned(), Some("unmanaged".to_owned())),
            ("sodium".to_owned(), Some("0.5.8".to_owned())),
        ]
    );
}

#[test]
fn toggle_message_styles_enabled_disabled_and_unchanged() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();

    assert_eq!(
        toggle_message("sodium", true, true, &mocha, false),
        "sodium enabled"
    );
    assert_eq!(
        toggle_message("sodium", false, true, &mocha, false),
        "sodium disabled"
    );
    assert_eq!(
        toggle_message("sodium", true, false, &mocha, false),
        "sodium is already enabled"
    );
    assert_eq!(
        toggle_message("sodium", false, false, &mocha, false),
        "sodium is already disabled"
    );

    assert_eq!(
        toggle_message("sodium", true, true, &mocha, true),
        format!(
            "{} {}",
            mocha.accent.wrap("sodium"),
            mocha.info.wrap("enabled")
        )
    );
    assert_eq!(
        toggle_message("sodium", false, true, &mocha, true),
        format!(
            "{} {}",
            mocha.accent.wrap("sodium"),
            mocha.error.wrap("disabled")
        )
    );
    assert_eq!(
        toggle_message("sodium", true, false, &mocha, true),
        format!(
            "{} {}",
            mocha.accent.wrap("sodium"),
            mocha.muted.wrap("is already enabled")
        )
    );
    assert_eq!(
        toggle_message("sodium", false, false, &mocha, true),
        format!(
            "{} {}",
            mocha.accent.wrap("sodium"),
            mocha.muted.wrap("is already disabled")
        )
    );
}

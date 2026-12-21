use std::fs;

use kiri_cli::{
    command::{
        action::{Action, ModAction},
        build,
        candidates::Candidates,
        mods::toggle_message,
        parse,
    },
    theme::palettes,
};
use kiri_core::paths::Paths;
use kiri_mods::manifest::{InstalledMod, ModManifest};

use crate::{action, candidates, common::data_home_with_manifest};

#[test]
fn mod_search_joins_words() {
    assert_eq!(
        action("mod search sodium extra"),
        Action::Mod(ModAction::Search {
            query: "sodium extra".to_owned(),
        })
    );
}

#[test]
fn mod_list_install_update_and_remove_parse() {
    assert_eq!(
        action("mod list main"),
        Action::Mod(ModAction::List {
            instance: "main".to_owned(),
        })
    );
    assert_eq!(
        action("mod install main sodium"),
        Action::Mod(ModAction::Install {
            instance: "main".to_owned(),
            project: "sodium".to_owned(),
            version: None,
        })
    );
    assert_eq!(
        action("mod install main sodium 0.5.8"),
        Action::Mod(ModAction::Install {
            instance: "main".to_owned(),
            project: "sodium".to_owned(),
            version: Some("0.5.8".to_owned()),
        })
    );
    assert_eq!(
        action("mod update main"),
        Action::Mod(ModAction::Update {
            instance: "main".to_owned(),
            project: None,
        })
    );
    assert_eq!(
        action("mod update main sodium"),
        Action::Mod(ModAction::Update {
            instance: "main".to_owned(),
            project: Some("sodium".to_owned()),
        })
    );
    assert_eq!(
        action("mod enable main sodium"),
        Action::Mod(ModAction::Enable {
            instance: "main".to_owned(),
            target: "sodium".to_owned(),
        })
    );
    assert_eq!(
        action("mod disable main sodium"),
        Action::Mod(ModAction::Disable {
            instance: "main".to_owned(),
            target: "sodium".to_owned(),
        })
    );
    assert_eq!(
        action("mod remove main sodium"),
        Action::Mod(ModAction::Remove {
            instance: "main".to_owned(),
            project: "sodium".to_owned(),
        })
    );
}

#[test]
fn mod_update_and_remove_suggest_installed_slugs() {
    let dir = data_home_with_manifest("cli_mod_suggestions");
    let paths = Paths::new(&dir);
    let mods_json = paths.instance_mods_json("main");
    fs::create_dir_all(mods_json.parent().unwrap()).unwrap();
    let mut manifest = ModManifest::default();
    manifest.upsert(InstalledMod {
        project_id: "p1".to_owned(),
        slug: "sodium".to_owned(),
        title: "Sodium".to_owned(),
        version_id: "v1".to_owned(),
        version_number: "0.5.8".to_owned(),
        filename: "sodium.jar".to_owned(),
        sha1: "0000000000000000000000000000000000000001".to_owned(),
        size: 10,
        url: None,
        sha512: None,
        dependency: false,
    });
    manifest.save(&mods_json).unwrap();

    let mut candidates = candidates();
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
    let mods_dir = paths.instance_mods_dir("main");
    let mods_json = paths.instance_mods_json("main");
    fs::create_dir_all(&mods_dir).unwrap();
    fs::write(mods_dir.join("sodium.jar"), b"s").unwrap();
    fs::write(mods_dir.join("lithium.jar.disabled"), b"l").unwrap();
    fs::write(mods_dir.join("manual-on.jar"), b"a").unwrap();
    fs::write(mods_dir.join("manual-off.jar.disabled"), b"b").unwrap();

    let mut manifest = ModManifest::default();
    manifest.upsert(InstalledMod {
        project_id: "p1".to_owned(),
        slug: "sodium".to_owned(),
        title: "Sodium".to_owned(),
        version_id: "v1".to_owned(),
        version_number: "0.5.8".to_owned(),
        filename: "sodium.jar".to_owned(),
        sha1: "0000000000000000000000000000000000000001".to_owned(),
        size: 1,
        url: None,
        sha512: None,
        dependency: false,
    });
    manifest.upsert(InstalledMod {
        project_id: "p2".to_owned(),
        slug: "lithium".to_owned(),
        title: "Lithium".to_owned(),
        version_id: "v1".to_owned(),
        version_number: "0.11.2".to_owned(),
        filename: "lithium.jar".to_owned(),
        sha1: "0000000000000000000000000000000000000002".to_owned(),
        size: 1,
        url: None,
        sha512: None,
        dependency: false,
    });
    manifest.save(&mods_json).unwrap();

    let mut candidates = candidates();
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

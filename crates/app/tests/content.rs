mod common;

use std::fs;

use kiri_app::content::content_places;
use kiri_core::{instance::InstanceId, paths::Paths};
use kiri_meta::side::Side;
use kiri_mods::content::ContentKind;

#[test]
fn an_instance_has_a_place_for_each_kind_and_one_for_datapacks_per_world() {
    let paths = Paths::new(common::fresh_dir("app-content-places").join("kiri"));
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
    let paths = Paths::new(common::fresh_dir("app-content-places-server").join("kiri"));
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

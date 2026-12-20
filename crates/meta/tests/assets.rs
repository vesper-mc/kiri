use kiri_meta::assets::{AssetIndex, AssetObject};

fn parse(json: &str) -> AssetIndex {
    serde_json::from_str(json).unwrap()
}

#[test]
fn parses_objects_by_name() {
    let index = parse(
        r#"{"objects": {
            "icons/icon_16x16.png": {"hash": "bdf48ef6b5d0d23bbb02e17d04865216179f510a", "size": 3665}
        }}"#,
    );

    assert_eq!(
        index.objects["icons/icon_16x16.png"],
        AssetObject {
            hash: "bdf48ef6b5d0d23bbb02e17d04865216179f510a".into(),
            size: 3665
        }
    );
}

#[test]
fn layout_flags_default_to_false() {
    let index = parse(r#"{"objects": {}}"#);

    assert!(!index.is_virtual);
    assert!(!index.map_to_resources);
}

#[test]
fn reads_the_virtual_and_map_to_resources_flags() {
    let index = parse(r#"{"objects": {}, "virtual": true, "map_to_resources": true}"#);

    assert!(index.is_virtual);
    assert!(index.map_to_resources);
}

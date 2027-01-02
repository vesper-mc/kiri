use kiri_meta::{
    loader::{Loader, LoaderKind},
    side::Side,
};

#[test]
fn formats_kind_and_loader() {
    assert_eq!(LoaderKind::Fabric.to_string(), "fabric");
    assert_eq!(LoaderKind::Forge.to_string(), "forge");
    assert_eq!(LoaderKind::Quilt.to_string(), "quilt");
    assert_eq!(LoaderKind::NeoForge.to_string(), "neoforge");
    assert_eq!(LoaderKind::Paper.to_string(), "paper");
    assert_eq!(Loader::fabric("0.16.9").to_string(), "fabric 0.16.9");
    assert_eq!(Loader::forge("47.3.0").to_string(), "forge 47.3.0");
    assert_eq!(Loader::quilt("0.27.1").to_string(), "quilt 0.27.1");
    assert_eq!(Loader::neoforge("21.1.72").to_string(), "neoforge 21.1.72");
    assert_eq!(Loader::paper("123").to_string(), "paper 123");
}

#[test]
fn supports_side_and_plugin_loader_classification() {
    for kind in [
        LoaderKind::Fabric,
        LoaderKind::Forge,
        LoaderKind::Quilt,
        LoaderKind::NeoForge,
    ] {
        assert!(kind.supports(Side::Client));
        assert!(kind.supports(Side::Server));
        assert!(!kind.is_plugin_loader());
    }

    assert!(!LoaderKind::Paper.supports(Side::Client));
    assert!(LoaderKind::Paper.supports(Side::Server));
    assert!(LoaderKind::Paper.is_plugin_loader());
}

#[test]
fn serializes_and_deserializes_in_lowercase() {
    for (loader, expected_kind, expected_version) in [
        (Loader::forge("47.3.0"), "forge", "47.3.0"),
        (Loader::quilt("0.27.1"), "quilt", "0.27.1"),
        (Loader::neoforge("21.1.72"), "neoforge", "21.1.72"),
        (Loader::paper("123"), "paper", "123"),
    ] {
        let json = serde_json::to_value(&loader).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "kind": expected_kind, "version": expected_version })
        );
        assert_eq!(serde_json::from_value::<Loader>(json).unwrap(), loader);
    }
}

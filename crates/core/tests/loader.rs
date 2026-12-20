use kiri_core::loader::{Loader, LoaderKind};

#[test]
fn formats_kind_and_loader() {
    assert_eq!(LoaderKind::Fabric.to_string(), "fabric");
    assert_eq!(LoaderKind::Forge.to_string(), "forge");
    assert_eq!(Loader::fabric("0.16.9").to_string(), "fabric 0.16.9");
    assert_eq!(Loader::forge("47.3.0").to_string(), "forge 47.3.0");
}

#[test]
fn serializes_and_deserializes_in_lowercase() {
    let loader = Loader::forge("47.3.0");
    let json = serde_json::to_value(&loader).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "kind": "forge", "version": "47.3.0" })
    );
    assert_eq!(serde_json::from_value::<Loader>(json).unwrap(), loader);
}

use kiri_meta::quilt::LoaderEntry;

#[test]
fn deserializes_quilt_loader_entries_ignoring_extra_fields() {
    let body = serde_json::json!([
        {
            "loader": {
                "separator": ".",
                "build": 1,
                "maven": "org.quiltmc:quilt-loader:0.27.1",
                "version": "0.27.1"
            },
            "hashed": {
                "maven": "org.quiltmc:hashed:1.21.1",
                "version": "1.21.1"
            },
            "intermediary": {
                "maven": "net.fabricmc:intermediary:1.21.1",
                "version": "1.21.1"
            }
        },
        {
            "loader": {
                "separator": ".",
                "build": 2,
                "maven": "org.quiltmc:quilt-loader:0.28.0-beta.1",
                "version": "0.28.0-beta.1"
            }
        }
    ]);

    let entries: Vec<LoaderEntry> = serde_json::from_value(body).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].loader.version, "0.27.1");
    assert_eq!(entries[1].loader.version, "0.28.0-beta.1");
}

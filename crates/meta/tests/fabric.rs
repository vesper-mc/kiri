use kiri_meta::fabric::LoaderEntry;

#[test]
fn parses_loader_entries() {
    let entries: Vec<LoaderEntry> = serde_json::from_str(
        r#"[
            {
                "loader": {
                    "separator": ".",
                    "build": 9,
                    "maven": "net.fabricmc:fabric-loader:0.16.9",
                    "version": "0.16.9",
                    "stable": true
                }
            },
            {
                "loader": {
                    "separator": ".",
                    "build": 10,
                    "maven": "net.fabricmc:fabric-loader:0.17.0-beta.1",
                    "version": "0.17.0-beta.1",
                    "stable": false
                }
            }
        ]"#,
    )
    .unwrap();

    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].loader.version, "0.16.9");
    assert!(entries[0].loader.stable);
    assert_eq!(entries[1].loader.version, "0.17.0-beta.1");
    assert!(!entries[1].loader.stable);
}

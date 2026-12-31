use kiri_meta::paper::Build;

#[test]
fn deserializes_paper_fill_v3_build() {
    let payload = r#"{
        "id": 60,
        "channel": "STABLE",
        "time": "2025-09-06T21:03:20.324Z",
        "downloads": {
            "server:default": {
                "name": "paper-1.21.8-60.jar",
                "size": 52811717,
                "url": "https://fill-data.papermc.io/v1/objects/abc/paper-1.21.8-60.jar",
                "checksums": {
                    "sha256": "8de7c52c3b02403503d16fac58003f1efef7dd7a0256786843927fa92ee57f1e"
                }
            }
        }
    }"#;

    let build: Build = serde_json::from_str(payload).unwrap();
    assert_eq!(build.id, 60);
    assert_eq!(build.channel, "STABLE");
    let download = &build.downloads["server:default"];
    assert_eq!(download.name, "paper-1.21.8-60.jar");
    assert_eq!(download.size, Some(52_811_717));
    assert_eq!(
        download.checksums.sha256.as_deref(),
        Some("8de7c52c3b02403503d16fac58003f1efef7dd7a0256786843927fa92ee57f1e")
    );
}

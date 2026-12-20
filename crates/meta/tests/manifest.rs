use kiri_meta::manifest::{VersionKind, VersionManifest};

fn fixture() -> VersionManifest {
    serde_json::from_str(include_str!("fixtures/version_manifest_v2.json")).unwrap()
}

#[test]
fn parses_latest() {
    let latest = fixture().latest;
    assert_eq!(latest.release, "26.4.1");
    assert_eq!(latest.snapshot, "26.4.1");
}

#[test]
fn parses_every_kind_in_order() {
    let kinds: Vec<_> = fixture()
        .versions
        .into_iter()
        .map(|entry| (entry.id, entry.kind))
        .collect();

    assert_eq!(
        kinds,
        [
            ("26.4.1".into(), VersionKind::Release),
            ("24w14a".into(), VersionKind::Snapshot),
            ("1.20.1".into(), VersionKind::Release),
            ("1.7.10".into(), VersionKind::Release),
            ("b1.7.3".into(), VersionKind::OldBeta),
            ("rd-132211".into(), VersionKind::OldAlpha),
        ]
    );
}

#[test]
fn parses_entry_fields() {
    let manifest = fixture();
    let entry = manifest
        .versions
        .iter()
        .find(|entry| entry.id == "1.20.1")
        .unwrap();

    assert_eq!(entry.sha1.len(), 40);
    assert!(entry.url.ends_with("/1.20.1.json"));
    assert_eq!(entry.release_time, "2023-06-12T13:25:51+00:00");
}

#[test]
fn display_matches_the_manifest_spelling() {
    [
        VersionKind::Release,
        VersionKind::Snapshot,
        VersionKind::OldBeta,
        VersionKind::OldAlpha,
    ]
    .into_iter()
    .for_each(|kind| {
        let parsed: VersionKind = serde_json::from_str(&format!("\"{kind}\"")).unwrap();
        assert_eq!(parsed, kind);
    });
}

#[test]
fn display_honors_width() {
    assert_eq!(format!("{:<9}|", VersionKind::Release), "release  |");
    assert_eq!(format!("{:>9}|", VersionKind::Snapshot), " snapshot|");
}

#[test]
fn rejects_unknown_kind() {
    assert!(serde_json::from_str::<VersionKind>("\"nightly\"").is_err());
}

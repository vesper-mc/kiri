use kiri_cli::command::action::KindFilter;
use kiri_meta::manifest::VersionKind;

#[test]
fn release_allows_only_releases() {
    assert!(KindFilter::Release.allows(VersionKind::Release));
    assert!(!KindFilter::Release.allows(VersionKind::Snapshot));
    assert!(!KindFilter::Release.allows(VersionKind::OldBeta));
}

#[test]
fn snapshot_allows_only_snapshots() {
    assert!(KindFilter::Snapshot.allows(VersionKind::Snapshot));
    assert!(!KindFilter::Snapshot.allows(VersionKind::Release));
}

#[test]
fn all_allows_every_kind() {
    assert!(KindFilter::All.allows(VersionKind::OldBeta));
    assert!(KindFilter::All.allows(VersionKind::Snapshot));
    assert!(KindFilter::All.allows(VersionKind::Release));
}

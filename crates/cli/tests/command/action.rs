use kiri_cli::command::action::{KindFilter, LoaderChoice};
use kiri_meta::{loader::LoaderKind, manifest::VersionKind};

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

#[test]
fn a_loader_choice_names_its_loader_unless_it_is_vanilla() {
    assert_eq!(LoaderChoice::Vanilla.kind(), None);
    assert_eq!(LoaderChoice::Quilt(None).kind(), Some(LoaderKind::Quilt));
    assert_eq!(LoaderChoice::Paper(None).kind(), Some(LoaderKind::Paper));
}

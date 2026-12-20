use kiri_cli::{command::version_row::VersionRow, theme::palettes};
use kiri_meta::manifest::{VersionEntry, VersionKind};

fn entry(id: &str, kind: VersionKind) -> VersionEntry {
    VersionEntry {
        id: id.to_owned(),
        kind,
        url: String::new(),
        sha1: String::new(),
        release_time: "2023-06-12T13:25:51+00:00".to_owned(),
    }
}

#[test]
fn shows_id_kind_and_release_date_in_columns() {
    let entry = entry("1.20.1", VersionKind::Release);

    assert_eq!(
        VersionRow(&entry).to_string(),
        format!("{:<24} {:<10} 2023-06-12", "1.20.1", "release")
    );
}

#[test]
fn styled_matches_plain_when_uncolored_and_colors_by_kind() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let release = entry("1.20.1", VersionKind::Release);
    let snapshot = entry("24w14a", VersionKind::Snapshot);
    let beta = entry("b1.7.3", VersionKind::OldBeta);

    assert_eq!(
        VersionRow(&release).styled(&mocha, false),
        VersionRow(&release).to_string()
    );

    let colored_release = VersionRow(&release).styled(&mocha, true);
    assert!(colored_release.contains(&mocha.accent.wrap(&format!("{:<24}", "1.20.1"))));
    assert!(colored_release.contains(&mocha.info.wrap(&format!("{:<10}", "release"))));
    assert!(colored_release.contains(&mocha.muted.wrap("2023-06-12")));

    let colored_snapshot = VersionRow(&snapshot).styled(&mocha, true);
    assert!(colored_snapshot.contains(&mocha.warning.wrap(&format!("{:<10}", "snapshot"))));

    let colored_beta = VersionRow(&beta).styled(&mocha, true);
    assert!(colored_beta.contains(&mocha.muted.wrap(&format!("{:<10}", "old_beta"))));
}

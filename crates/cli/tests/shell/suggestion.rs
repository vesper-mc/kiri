use kiri_auth::account::Account;
use kiri_cli::shell::suggestion::{choose_version, similar, unknown_entry, unknown_version};
use kiri_core::instance::Instance;
use kiri_meta::manifest::VersionManifest;
use kiri_registry::Registry;

fn manifest() -> VersionManifest {
    let entry = |id: &str, kind: &str| {
        format!(
            r#"{{"id": "{id}", "type": "{kind}", "url": "", "sha1": "", "releaseTime": "2024-01-01T00:00:00+00:00"}}"#
        )
    };
    let versions = [
        entry("24w14a", "snapshot"),
        entry("1.20.1", "release"),
        entry("1.20", "release"),
        entry("1.19.4", "release"),
        entry("b1.7.3", "old_beta"),
    ]
    .join(",");
    serde_json::from_str(&format!(
        r#"{{"latest": {{"release": "1.20.1", "snapshot": "24w14a"}}, "versions": [{versions}]}}"#
    ))
    .unwrap()
}

fn instance(name: &str, version: &str) -> Instance {
    Instance {
        name: name.to_owned(),
        version: version.to_owned(),
        loader: None,
        jvm_args: Vec::new(),
        max_memory_mib: None,
        java_path: None,
    }
}

fn instances(entries: &[Instance]) -> Registry<Instance> {
    let mut registry = Registry::default();
    entries
        .iter()
        .for_each(|entry| registry.register(entry.clone()).unwrap());
    registry
}

fn names<'a>(found: &[&'a String]) -> Vec<&'a str> {
    found.iter().map(|name| name.as_str()).collect()
}

fn words() -> Vec<String> {
    ["alpha", "Beta", "gamma-beta", "delta"]
        .map(str::to_owned)
        .to_vec()
}

#[test]
fn prefix_matches_win_over_substring_matches() {
    let words = words();

    assert_eq!(names(&similar(&words, "b", |word| word)), ["Beta"]);
}

#[test]
fn falls_back_to_substring_matches() {
    let words = words();

    assert_eq!(names(&similar(&words, "bet", |word| word)), ["Beta"]);
    assert_eq!(names(&similar(&words, "ma-b", |word| word)), ["gamma-beta"]);
}

#[test]
fn matching_ignores_case() {
    let words = words();

    assert_eq!(names(&similar(&words, "ALP", |word| word)), ["alpha"]);
}

#[test]
fn unrelated_queries_match_nothing() {
    assert!(similar(&words(), "zzz", |word| word).is_empty());
}

#[test]
fn an_empty_query_matches_everything_up_to_the_limit() {
    let many: Vec<String> = (0..30).map(|number| number.to_string()).collect();

    assert_eq!(similar(&many, "", |word| word).len(), 10);
}

#[test]
fn an_unknown_version_lists_the_similar_ones() {
    let hint = unknown_version(&manifest(), "1.20.");

    assert!(hint.starts_with("similar versions:\n"));
    assert!(hint.contains("  1.20.1 "));
    assert!(!hint.contains("1.19.4"));
}

#[test]
fn an_unknown_patch_version_lists_the_versions_of_its_minor() {
    let hint = unknown_version(&manifest(), "1.20.9");

    assert!(hint.starts_with("similar versions:\n  1.20.1 "));
    assert!(hint.contains("  1.20 "));
    assert!(!hint.contains("1.19.4"));
}

#[test]
fn an_unknown_version_without_similar_ones_lists_the_latest_releases() {
    let hint = unknown_version(&manifest(), "9.9");

    assert!(hint.starts_with("latest release 1.20.1, latest snapshot 24w14a\nrecent releases:\n"));
    assert!(hint.contains("  1.19.4 "));
    assert!(!hint.contains("b1.7.3"));
    assert!(!hint.contains("  24w14a "));
}

#[test]
fn choosing_a_version_lists_the_latest_releases() {
    let hint = choose_version(&manifest());

    assert!(hint.starts_with("no version given\n\nlatest release 1.20.1"));
    assert!(hint.contains("  1.20 "));
}

#[test]
fn an_unknown_instance_lists_the_similar_ones() {
    let registry = instances(&[
        instance("survival", "1.20.1"),
        instance("creative", "1.19.4"),
    ]);

    assert_eq!(
        unknown_entry(&registry, "surv"),
        "similar instances:\n  survival  1.20.1  vanilla\n"
    );
}

#[test]
fn an_unknown_instance_without_similar_ones_lists_all() {
    let registry = instances(&[
        instance("survival", "1.20.1"),
        instance("creative", "1.19.4"),
    ]);

    assert_eq!(
        unknown_entry(&registry, "ghost"),
        "existing instances:\n  creative  1.19.4  vanilla\n  survival  1.20.1  vanilla\n"
    );
}

#[test]
fn an_unknown_instance_without_any_instances_says_how_to_add_one() {
    assert_eq!(
        unknown_entry(&Registry::<Instance>::default(), "ghost"),
        "there are no instances yet; add one with `instance add`"
    );
}

#[test]
fn an_unknown_account_lists_the_similar_ones_with_their_kind() {
    let mut registry = Registry::default();
    registry
        .register(Account::offline("Steve").unwrap())
        .unwrap();
    registry
        .register(Account::offline("Alex").unwrap())
        .unwrap();

    let hint = unknown_entry(&registry, "ste");

    assert!(hint.starts_with("similar accounts:\n  Steve  offline  "));
    assert!(!hint.contains("Alex"));
}

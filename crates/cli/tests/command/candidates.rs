use crate::common::*;
use kiri_auth::{account::Account, registry::AccountRegistry};
use kiri_cli::command::candidates::Candidates;
use kiri_core::{instance::Instance, paths::Paths, registry::instance::InstanceRegistry};
use kiri_registry::PersistedRegistry;

fn instance(name: &str) -> Instance {
    Instance {
        name: name.to_owned(),
        version: "1.20.1".to_owned(),
        ..Instance::default()
    }
}

#[test]
fn versions_list_releases_before_the_rest_each_newest_first() {
    let data_home = data_home_with_manifest("cli-candidates-versions");

    let candidates = Candidates::load(Paths::new(data_home.join("kiri")));

    assert_eq!(candidates.versions, ["1.20.1", "24w14a", "b1.7.3"]);
}

#[test]
fn instances_and_accounts_are_listed_by_name() {
    let data_home = data_home_with_manifest("cli-candidates-registries");
    let paths = Paths::new(data_home.join("kiri"));
    let mut instances = InstanceRegistry::load(&paths).unwrap();
    ["zeta", "alpha"]
        .iter()
        .for_each(|name| instances.add(instance(name)).unwrap());
    let mut accounts = AccountRegistry::load(paths.accounts_file()).unwrap();
    ["Steve", "Alex"]
        .iter()
        .for_each(|name| accounts.add(Account::offline(name).unwrap()).unwrap());

    let candidates = Candidates::load(paths);

    let instance_names: Vec<_> = candidates
        .instances
        .iter()
        .map(|i| i.name.as_str())
        .collect();
    let account_kinds: Vec<_> = candidates
        .accounts
        .iter()
        .map(|account| (account.name.as_str(), account.kind))
        .collect();
    assert_eq!(instance_names, ["alpha", "zeta"]);
    assert_eq!(account_kinds, [("Alex", "offline"), ("Steve", "offline")]);
}

#[test]
fn everything_is_empty_on_a_fresh_data_directory() {
    let data_home = data_home_with_manifest("cli-candidates-fresh");

    let candidates = Candidates::load(Paths::new(data_home.join("nothing")));

    assert!(candidates.versions.is_empty());
    assert!(candidates.instances.is_empty());
    assert!(candidates.accounts.is_empty());
    assert!(
        candidates
            .themes
            .iter()
            .any(|entry| entry.name == "default")
    );
    assert!(
        candidates
            .themes
            .iter()
            .any(|entry| entry.name == "catppuccin-mocha")
    );
}

#[test]
fn empty_candidates_read_nothing() {
    let data_home = data_home_with_manifest("cli-candidates-empty");

    let candidates = Candidates::empty(Paths::new(data_home.join("kiri")));

    assert!(candidates.versions.is_empty());
}

#[test]
fn an_instance_is_found_ignoring_case() {
    let mut candidates = Candidates::empty(Paths::new("/nowhere"));
    candidates.instances.push(instance("Main"));

    assert_eq!(candidates.instance("main").unwrap().name, "Main");
    assert!(candidates.instance("other").is_none());
}

use kiri_core::{nameable::Nameable, registry::Registry};

#[derive(Debug, PartialEq, Eq)]
struct Entry(&'static str);

impl Nameable for Entry {
    fn name(&self) -> &str {
        self.0
    }
}

fn registry_of(names: &[&'static str]) -> Registry<Entry> {
    let mut registry = Registry::default();
    names
        .iter()
        .for_each(|name| registry.register(Entry(name)).unwrap());
    registry
}

fn names(registry: &Registry<Entry>) -> Vec<&str> {
    registry.iter().map(Nameable::name).collect()
}

#[test]
fn an_empty_registry_finds_nothing() {
    assert_eq!(Registry::<Entry>::default().get("alpha"), None);
}

#[test]
fn lookup_ignores_case() {
    let registry = registry_of(&["Alpha"]);

    assert_eq!(registry.get("alpha"), Some(&Entry("Alpha")));
    assert_eq!(registry.get("ALPHA"), Some(&Entry("Alpha")));
    assert_eq!(registry.get("beta"), None);
}

#[test]
fn entries_stay_sorted_by_name_whatever_the_order_of_registration() {
    let registry = registry_of(&["delta", "Alpha", "charlie", "Bravo"]);

    assert_eq!(names(&registry), ["Alpha", "Bravo", "charlie", "delta"]);
}

#[test]
fn a_taken_name_gives_the_rejected_entry_back_ignoring_case() {
    let mut registry = registry_of(&["Alpha"]);

    assert_eq!(registry.register(Entry("alpha")), Err(Entry("alpha")));
    assert_eq!(names(&registry), ["Alpha"]);
}

#[test]
fn unregister_returns_the_entry_and_frees_the_name() {
    let mut registry = registry_of(&["Alpha", "Bravo"]);

    assert_eq!(registry.unregister("ALPHA"), Some(Entry("Alpha")));

    assert_eq!(registry.unregister("alpha"), None);
    assert_eq!(names(&registry), ["Bravo"]);
    assert!(registry.register(Entry("Alpha")).is_ok());
}

#[test]
fn clear_removes_everything() {
    let mut registry = registry_of(&["a", "b"]);

    registry.clear();

    assert!(names(&registry).is_empty());
}

#[test]
fn a_reference_iterates_like_iter() {
    let registry = registry_of(&["a", "b"]);

    let collected: Vec<_> = (&registry).into_iter().map(Nameable::name).collect();

    assert_eq!(collected, ["a", "b"]);
}

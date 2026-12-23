use std::cmp::Ordering;

use kiri_registry::nameable::compare_names;

#[test]
fn orders_by_letter() {
    assert_eq!(compare_names("alpha", "beta"), Ordering::Less);
    assert_eq!(compare_names("beta", "alpha"), Ordering::Greater);
}

#[test]
fn ignores_case() {
    assert_eq!(compare_names("Alpha", "alpha"), Ordering::Equal);
    assert_eq!(compare_names("apple", "Banana"), Ordering::Less);
}

#[test]
fn ignores_case_beyond_ascii() {
    assert_eq!(compare_names("Ärger", "ärger"), Ordering::Equal);
    assert_eq!(compare_names("ЗИМА", "зима"), Ordering::Equal);
}

#[test]
fn a_prefix_sorts_first() {
    assert_eq!(compare_names("main", "main-2"), Ordering::Less);
}

#[test]
fn sorts_a_list() {
    let mut names = ["zeta", "Alpha", "beta"];
    names.sort_by(|a, b| compare_names(a, b));

    assert_eq!(names, ["Alpha", "beta", "zeta"]);
}

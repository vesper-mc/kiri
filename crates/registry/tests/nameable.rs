use std::cmp::Ordering;

use kiri_registry::nameable::{Nameable, compare_alphabetically, compare_names};

struct Named(&'static str);

impl Nameable for Named {
    fn name(&self) -> &str {
        self.0
    }
}

#[test]
fn orders_by_letter() {
    assert_eq!(
        compare_alphabetically(&Named("alpha"), &Named("beta")),
        Ordering::Less
    );
    assert_eq!(
        compare_alphabetically(&Named("beta"), &Named("alpha")),
        Ordering::Greater
    );
}

#[test]
fn ignores_case() {
    assert_eq!(
        compare_alphabetically(&Named("Alpha"), &Named("alpha")),
        Ordering::Equal
    );
    assert_eq!(
        compare_alphabetically(&Named("apple"), &Named("Banana")),
        Ordering::Less
    );
}

#[test]
fn a_prefix_sorts_first() {
    assert_eq!(
        compare_alphabetically(&Named("main"), &Named("main-2")),
        Ordering::Less
    );
}

#[test]
fn sorts_a_list() {
    let mut instances = [Named("zeta"), Named("Alpha"), Named("beta")];
    instances.sort_by(compare_alphabetically);

    let names: Vec<_> = instances.iter().map(Nameable::name).collect();
    assert_eq!(names, ["Alpha", "beta", "zeta"]);
}

#[test]
fn names_compare_without_wrapping_them() {
    assert_eq!(compare_names("Alpha", "alpha"), Ordering::Equal);
    assert_eq!(compare_names("alpha", "alphabet"), Ordering::Less);
    assert_eq!(compare_names("b", "A"), Ordering::Greater);
}

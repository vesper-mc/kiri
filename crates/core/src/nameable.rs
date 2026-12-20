use std::cmp::Ordering;

pub trait Nameable {
    fn name(&self) -> &str;
}

pub fn compare_names(a: &str, b: &str) -> Ordering {
    let b = b.bytes().map(|c| c.to_ascii_lowercase());
    a.bytes().map(|c| c.to_ascii_lowercase()).cmp(b)
}

pub fn compare_alphabetically(a: &impl Nameable, b: &impl Nameable) -> Ordering {
    compare_names(a.name(), b.name())
}

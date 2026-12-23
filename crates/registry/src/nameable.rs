use std::cmp::Ordering;

pub trait Nameable {
    fn name(&self) -> &str;
}

pub fn compare_names(a: &str, b: &str) -> Ordering {
    let b = b.chars().flat_map(char::to_lowercase);
    a.chars().flat_map(char::to_lowercase).cmp(b)
}

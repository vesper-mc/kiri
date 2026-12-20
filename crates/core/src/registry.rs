use crate::{
    error::Result,
    nameable::{Nameable, compare_names},
};

/// Entries sorted by name, looked up ignoring case.
#[derive(Debug)]
pub struct Registry<T> {
    entries: Vec<T>,
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<T: Nameable> Registry<T> {
    pub fn get(&self, name: &str) -> Option<&T> {
        self.search(name).ok().map(|index| &self.entries[index])
    }

    /// Gives the entry back when the name is taken.
    pub fn register(&mut self, entry: T) -> Result<(), T> {
        match self.search(entry.name()) {
            Ok(_) => Err(entry),
            Err(index) => {
                self.entries.insert(index, entry);
                Ok(())
            }
        }
    }

    pub fn unregister(&mut self, name: &str) -> Option<T> {
        self.search(name)
            .ok()
            .map(|index| self.entries.remove(index))
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.entries.iter()
    }

    fn search(&self, name: &str) -> std::result::Result<usize, usize> {
        self.entries
            .binary_search_by(|entry| compare_names(entry.name(), name))
    }
}

impl<'a, T> IntoIterator for &'a Registry<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter()
    }
}

/// A registry whose changes reach the disk before they are visible in `entries`.
pub trait PersistedRegistry {
    type Entry: Nameable;

    fn entries(&self) -> &Registry<Self::Entry>;

    fn add(&mut self, entry: Self::Entry) -> Result<()>;

    fn remove(&mut self, name: &str) -> Result<Self::Entry>;

    /// Returns how many entries were removed.
    fn clear(&mut self) -> Result<usize>;
}

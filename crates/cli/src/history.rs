use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

pub const MAX_ENTRIES: usize = 1000;
const LEGACY_HEADER: &str = "#V2";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Older,
    Newer,
}

#[derive(Default)]
pub struct History {
    entries: Vec<String>,
    position: usize,
    typed: String,
    prefix_search: bool,
    traversing: bool,
    browsed_revision: Option<u32>,
}

impl History {
    pub fn from_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut history = Self::default();
        lines
            .into_iter()
            .filter(|line| *line != LEGACY_HEADER)
            .for_each(|line| {
                history.add(line);
            });
        history
    }

    /// Empty lines, lines starting with a space and repeats of the newest entry are not recorded.
    pub fn add(&mut self, line: &str) -> bool {
        self.reset();
        let recorded = !line.trim().is_empty()
            && !line.starts_with(' ')
            && self.entries.last().is_none_or(|last| last != line);
        if recorded {
            self.entries.push(line.to_owned());
            if self.entries.len() > MAX_ENTRIES {
                self.entries.remove(0);
            }
        }

        self.position = self.entries.len();
        recorded
    }

    pub fn reset(&mut self) {
        self.position = self.entries.len();
        self.traversing = false;
    }

    /// Starts from the newest entry after an edit. With text and the cursor at its end only entries starting with
    /// that text are found. Going newer past the newest entry returns the typed text and ends the search.
    /// Call [`History::browsed`] after showing the result.
    pub fn search(
        &mut self,
        direction: Direction,
        text: &str,
        cursor: usize,
        revision: u32,
    ) -> Option<String> {
        if !self.is_traversing(revision) {
            self.position = self.entries.len();
            self.typed = text.to_owned();
            self.prefix_search = !text.is_empty() && cursor == text.len();
            self.traversing = true;
        }

        let shown = self.entries.get(self.position).map(String::as_str);
        match direction {
            Direction::Older => {
                let found = (0..self.position)
                    .rev()
                    .find(|&index| self.matches(&self.entries[index], shown));
                self.position = found?;
                Some(self.entries[self.position].clone())
            }
            Direction::Newer => {
                if shown.is_none() {
                    self.traversing = false;
                    return None;
                }

                let found = (self.position + 1..self.entries.len())
                    .find(|&index| self.matches(&self.entries[index], shown));
                self.position = found.unwrap_or(self.entries.len());
                match found {
                    Some(index) => Some(self.entries[index].clone()),
                    None => {
                        self.traversing = false;
                        Some(self.typed.clone())
                    }
                }
            }
        }
    }

    pub fn browsed(&mut self, revision: u32) {
        self.browsed_revision = Some(revision);
    }

    /// The rest of the newest entry that starts with `text`.
    pub fn hint(&self, text: &str, revision: u32) -> Option<&str> {
        if text.is_empty() || self.is_traversing(revision) {
            return None;
        }

        self.entries
            .iter()
            .rev()
            .find(|entry| entry.len() > text.len() && entry.starts_with(text))
            .map(|entry| &entry[text.len()..])
    }

    fn is_traversing(&self, revision: u32) -> bool {
        self.traversing && self.browsed_revision == Some(revision)
    }

    fn matches(&self, entry: &str, shown: Option<&str>) -> bool {
        (!self.prefix_search || entry.starts_with(&self.typed)) && Some(entry) != shown
    }
}

/// The leading whitespace of `hint` and the word after it.
pub fn first_word(hint: &str) -> &str {
    let word = hint.trim_start();
    let word_length = word.find(char::is_whitespace).unwrap_or(word.len());
    &hint[..hint.len() - word.len() + word_length]
}

pub fn load(file: &Path) -> History {
    fs::read_to_string(file)
        .map(|contents| History::from_lines(contents.lines()))
        .unwrap_or_default()
}

pub fn append(file: &Path, line: &str) -> io::Result<()> {
    if let Some(directory) = file.parent() {
        fs::create_dir_all(directory)?;
    }

    let mut file = OpenOptions::new().create(true).append(true).open(file)?;
    writeln!(file, "{line}")
}

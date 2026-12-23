use std::{fs, io, path::Path};

use crate::error::{Error, Result};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    lines: Vec<String>,
}

impl Options {
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(contents) => Ok(Self {
                lines: String::from_utf8_lossy(&contents)
                    .lines()
                    .map(str::to_owned)
                    .collect(),
            }),
            Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(Error::io(path, source)),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut contents = self.lines.join("\n");
        contents.push('\n');
        kiri_fs::write(path, contents).map_err(|source| Error::io(path, source))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.lines.iter().filter_map(|line| line.split_once(':'))
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<()> {
        if key.is_empty() || key.contains([':', '\n', '\r']) || value.contains(['\n', '\r']) {
            return Err(Error::InvalidOption {
                key: key.to_owned(),
            });
        }

        let line = format!("{key}:{value}");
        let existing = self.lines.iter_mut().find(|line| {
            line.split_once(':')
                .is_some_and(|(existing, _)| existing == key)
        });
        match existing {
            Some(existing) => *existing = line,
            None => self.lines.push(line),
        }

        Ok(())
    }
}

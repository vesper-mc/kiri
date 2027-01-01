use std::{fmt::Write, fs, io, path::Path};

use crate::error::{Error, Result};

const SEPARATOR: char = '=';
const COMMENTS: [char; 2] = ['#', '!'];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Properties {
    lines: Vec<String>,
}

impl Properties {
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

    pub fn get(&self, key: &str) -> Option<String> {
        self.iter()
            .find(|(existing, _)| *existing == key)
            .map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, String)> {
        self.lines
            .iter()
            .filter_map(|line| split(line))
            .map(|(key, value)| (key, unescape(value)))
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<()> {
        let is_name = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
        if key.is_empty() || !key.bytes().all(is_name) {
            return Err(Error::InvalidProperty {
                key: key.to_owned(),
            });
        }

        let line = format!("{key}{SEPARATOR}{}", escape(value));
        let existing = self
            .lines
            .iter_mut()
            .find(|line| split(line).is_some_and(|(existing, _)| existing == key));
        match existing {
            Some(existing) => *existing = line,
            None => self.lines.push(line),
        }

        Ok(())
    }
}

fn split(line: &str) -> Option<(&str, &str)> {
    if line.trim_start().starts_with(COMMENTS) {
        return None;
    }

    let (key, value) = line.split_once(SEPARATOR)?;
    Some((key.trim(), value.trim_start()))
}

fn unescape(value: &str) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(value.len());
    let mut rest = value.chars();
    while let Some(character) = rest.next() {
        let unescaped = match character {
            '\\' => match rest.next() {
                Some('u') => {
                    let code = rest.as_str().get(..4).unwrap_or_default();
                    if let Ok(unit) = u16::from_str_radix(code, 16) {
                        units.push(unit);
                        rest = rest.as_str()[code.len()..].chars();
                        continue;
                    }

                    'u'
                }
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some(escaped) => escaped,
                None => break,
            },
            plain => plain,
        };
        units.extend(unescaped.encode_utf16(&mut [0; 2]).iter());
    }

    String::from_utf16_lossy(&units)
}

/// Old servers read the file as Latin-1, so everything else is written as an escape.
fn escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for (index, unit) in value.encode_utf16().enumerate() {
        match u8::try_from(unit).map(char::from) {
            Ok('\\') => escaped.push_str("\\\\"),
            Ok(' ') if index == 0 => escaped.push_str("\\ "),
            Ok(plain @ ' '..='~') => escaped.push(plain),
            _ => {
                let _ = write!(escaped, "\\u{unit:04X}");
            }
        }
    }

    escaped
}

use std::{borrow::Cow, fmt};

const END: u8 = 0;
const COMPOUND: u8 = 10;
const MAX_DEPTH: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NbtError {
    UnexpectedEnd,
    UnknownTag(u8),
    TooDeep,
    RootIsNotACompound,
    TooLong,
}

impl fmt::Display for NbtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEnd => f.write_str("the data ends too early"),
            Self::UnknownTag(tag) => write!(f, "unknown tag type {tag}"),
            Self::TooDeep => f.write_str("the data is nested too deeply"),
            Self::RootIsNotACompound => f.write_str("the data does not start with a compound"),
            Self::TooLong => f.write_str("a text or list is too long to be stored"),
        }
    }
}

impl std::error::Error for NbtError {}

/// Java's modified UTF-8, kept as stored so that unknown text survives a rewrite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text(Vec<u8>);

impl Text {
    pub fn to_str(&self) -> Cow<'_, str> {
        match str::from_utf8(&self.0) {
            Ok(text) => Cow::Borrowed(text),
            Err(_) => Cow::Owned(String::from_utf16_lossy(&utf16_units(&self.0))),
        }
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        let mut bytes = Vec::with_capacity(text.len());
        for character in text.chars() {
            match character {
                '\0' => bytes.extend([0xC0, 0x80]),
                '\u{10000}'.. => character
                    .encode_utf16(&mut [0; 2])
                    .iter()
                    .for_each(|unit| bytes.extend(three_bytes(*unit))),
                _ => bytes.extend(character.encode_utf8(&mut [0; 4]).as_bytes()),
            }
        }

        Self(bytes)
    }
}

fn three_bytes(unit: u16) -> [u8; 3] {
    let [high, low] = unit.to_be_bytes();
    [
        0xE0 | (high >> 4),
        0x80 | ((high & 0x0F) << 2) | (low >> 6),
        0x80 | (low & 0x3F),
    ]
}

fn utf16_units(bytes: &[u8]) -> Vec<u16> {
    let mut units = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some((&first, _)) = rest.split_first() {
        let continuation = |index: usize| {
            rest.get(index)
                .filter(|byte| **byte & 0xC0 == 0x80)
                .map(|byte| u16::from(byte & 0x3F))
        };
        let (unit, length) = match first {
            0x00..=0x7F => (u16::from(first), 1),
            0xC0..=0xDF => match continuation(1) {
                Some(low) => (u16::from(first & 0x1F) << 6 | low, 2),
                None => (0xFFFD, 1),
            },
            0xE0..=0xEF => match (continuation(1), continuation(2)) {
                (Some(middle), Some(low)) => (u16::from(first & 0x0F) << 12 | middle << 6 | low, 3),
                _ => (0xFFFD, 1),
            },
            _ => (0xFFFD, 1),
        };
        units.push(unit);
        rest = &rest[length..];
    }

    units
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(Text),
    List(List),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    fn kind(&self) -> u8 {
        match self {
            Self::Byte(_) => 1,
            Self::Short(_) => 2,
            Self::Int(_) => 3,
            Self::Long(_) => 4,
            Self::Float(_) => 5,
            Self::Double(_) => 6,
            Self::ByteArray(_) => 7,
            Self::String(_) => 8,
            Self::List(_) => 9,
            Self::Compound(_) => COMPOUND,
            Self::IntArray(_) => 11,
            Self::LongArray(_) => 12,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct List {
    kind: u8,
    items: Vec<Tag>,
}

impl List {
    pub fn of_compounds(compounds: impl IntoIterator<Item = Compound>) -> Self {
        Self {
            kind: COMPOUND,
            items: compounds.into_iter().map(Tag::Compound).collect(),
        }
    }

    pub fn compounds(&self) -> impl Iterator<Item = &Compound> {
        self.items.iter().filter_map(|item| match item {
            Tag::Compound(compound) => Some(compound),
            _ => None,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compound(Vec<(Text, Tag)>);

impl Compound {
    pub fn get(&self, name: &str) -> Option<&Tag> {
        self.0
            .iter()
            .find(|(key, _)| key.to_str() == name)
            .map(|(_, tag)| tag)
    }

    pub fn compound(&self, name: &str) -> Option<&Self> {
        match self.get(name)? {
            Tag::Compound(compound) => Some(compound),
            _ => None,
        }
    }

    pub fn compound_mut(&mut self, name: &str) -> Option<&mut Self> {
        self.0
            .iter_mut()
            .find(|(key, _)| key.to_str() == name)
            .and_then(|(_, tag)| match tag {
                Tag::Compound(compound) => Some(compound),
                _ => None,
            })
    }

    pub fn string(&self, name: &str) -> Option<Cow<'_, str>> {
        match self.get(name)? {
            Tag::String(text) => Some(text.to_str()),
            _ => None,
        }
    }

    pub fn insert(&mut self, name: &str, tag: Tag) {
        match self.0.iter_mut().find(|(key, _)| key.to_str() == name) {
            Some((_, existing)) => *existing = tag,
            None => self.0.push((Text::from(name), tag)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    name: Text,
    pub root: Compound,
}

impl Document {
    pub fn new(root: Compound) -> Self {
        Self {
            name: Text::from(""),
            root,
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, NbtError> {
        let mut reader = Reader { rest: bytes };
        if reader.byte()? != COMPOUND {
            return Err(NbtError::RootIsNotACompound);
        }

        Ok(Self {
            name: reader.text()?,
            root: reader.compound(0)?,
        })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, NbtError> {
        let mut out = vec![COMPOUND];
        write_text(&mut out, &self.name)?;
        write_compound(&mut out, &self.root)?;
        Ok(out)
    }
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], NbtError> {
        let (taken, rest) = self
            .rest
            .split_at_checked(length)
            .ok_or(NbtError::UnexpectedEnd)?;
        self.rest = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], NbtError> {
        let (taken, rest) = self
            .rest
            .split_first_chunk()
            .ok_or(NbtError::UnexpectedEnd)?;
        self.rest = rest;
        Ok(*taken)
    }

    fn byte(&mut self) -> Result<u8, NbtError> {
        self.array().map(|[byte]| byte)
    }

    fn length(&mut self) -> Result<usize, NbtError> {
        let length = i32::from_be_bytes(self.array()?);
        Ok(usize::try_from(length).unwrap_or(0))
    }

    fn text(&mut self) -> Result<Text, NbtError> {
        let length = u16::from_be_bytes(self.array()?);
        self.take(usize::from(length))
            .map(|bytes| Text(bytes.to_vec()))
    }

    fn numbers<const N: usize, T>(&mut self, parse: fn([u8; N]) -> T) -> Result<Vec<T>, NbtError> {
        let size = self
            .length()?
            .checked_mul(N)
            .ok_or(NbtError::UnexpectedEnd)?;
        let (chunks, _) = self.take(size)?.as_chunks();
        Ok(chunks.iter().map(|chunk| parse(*chunk)).collect())
    }

    fn compound(&mut self, depth: usize) -> Result<Compound, NbtError> {
        let mut entries = Vec::new();
        loop {
            let kind = self.byte()?;
            if kind == END {
                return Ok(Compound(entries));
            }

            let name = self.text()?;
            entries.push((name, self.tag(kind, depth + 1)?));
        }
    }

    fn list(&mut self, depth: usize) -> Result<List, NbtError> {
        let kind = self.byte()?;
        let length = self.length()?;
        if kind == END {
            return Ok(List {
                kind,
                items: Vec::new(),
            });
        }

        let items = (0..length)
            .map(|_| self.tag(kind, depth + 1))
            .collect::<Result<_, _>>()?;
        Ok(List { kind, items })
    }

    fn tag(&mut self, kind: u8, depth: usize) -> Result<Tag, NbtError> {
        if depth > MAX_DEPTH {
            return Err(NbtError::TooDeep);
        }

        Ok(match kind {
            1 => Tag::Byte(i8::from_be_bytes(self.array()?)),
            2 => Tag::Short(i16::from_be_bytes(self.array()?)),
            3 => Tag::Int(i32::from_be_bytes(self.array()?)),
            4 => Tag::Long(i64::from_be_bytes(self.array()?)),
            5 => Tag::Float(f32::from_be_bytes(self.array()?)),
            6 => Tag::Double(f64::from_be_bytes(self.array()?)),
            7 => {
                let length = self.length()?;
                Tag::ByteArray(self.take(length)?.to_vec())
            }
            8 => Tag::String(self.text()?),
            9 => Tag::List(self.list(depth)?),
            COMPOUND => Tag::Compound(self.compound(depth)?),
            11 => Tag::IntArray(self.numbers(i32::from_be_bytes)?),
            12 => Tag::LongArray(self.numbers(i64::from_be_bytes)?),
            unknown => return Err(NbtError::UnknownTag(unknown)),
        })
    }
}

fn write_length(out: &mut Vec<u8>, length: usize) -> Result<(), NbtError> {
    let length = i32::try_from(length).map_err(|_| NbtError::TooLong)?;
    out.extend(length.to_be_bytes());
    Ok(())
}

fn write_text(out: &mut Vec<u8>, text: &Text) -> Result<(), NbtError> {
    let length = u16::try_from(text.0.len()).map_err(|_| NbtError::TooLong)?;
    out.extend(length.to_be_bytes());
    out.extend(&text.0);
    Ok(())
}

fn write_compound(out: &mut Vec<u8>, compound: &Compound) -> Result<(), NbtError> {
    for (name, tag) in &compound.0 {
        out.push(tag.kind());
        write_text(out, name)?;
        write_tag(out, tag)?;
    }

    out.push(END);
    Ok(())
}

fn write_tag(out: &mut Vec<u8>, tag: &Tag) -> Result<(), NbtError> {
    match tag {
        Tag::Byte(value) => out.extend(value.to_be_bytes()),
        Tag::Short(value) => out.extend(value.to_be_bytes()),
        Tag::Int(value) => out.extend(value.to_be_bytes()),
        Tag::Long(value) => out.extend(value.to_be_bytes()),
        Tag::Float(value) => out.extend(value.to_be_bytes()),
        Tag::Double(value) => out.extend(value.to_be_bytes()),
        Tag::ByteArray(bytes) => {
            write_length(out, bytes.len())?;
            out.extend(bytes);
        }
        Tag::String(text) => write_text(out, text)?,
        Tag::List(list) => {
            out.push(list.kind);
            write_length(out, list.items.len())?;
            list.items
                .iter()
                .try_for_each(|item| write_tag(out, item))?;
        }
        Tag::Compound(compound) => write_compound(out, compound)?,
        Tag::IntArray(values) => {
            write_length(out, values.len())?;
            out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
        }
        Tag::LongArray(values) => {
            write_length(out, values.len())?;
            out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
        }
    }

    Ok(())
}

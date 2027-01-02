use std::{fs, io, path::Path};

use kiri_meta::nbt::{Compound, Document, List, Tag, Text};

use crate::error::{Error, Result};

const SERVERS: &str = "servers";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub address: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpsertOutcome {
    Added,
    Updated { previous_address: String },
    Unchanged,
}

pub fn list(path: &Path) -> Result<Vec<Server>> {
    let document = read(path)?;
    let servers = entries(&document)
        .filter(|entry| entry.get("hidden") != Some(&Tag::Byte(1)))
        .map(describe)
        .collect();
    Ok(servers)
}

pub fn add(path: &Path, server: &Server) -> Result<()> {
    let mut document = read(path)?;
    if entries(&document).any(|entry| describe(entry).name == server.name) {
        return Err(Error::AlreadyExists {
            what: "server",
            name: server.name.clone(),
        });
    }

    let mut added = Compound::default();
    added.insert("name", Tag::String(Text::from(server.name.as_str())));
    added.insert("ip", Tag::String(Text::from(server.address.as_str())));
    let servers = List::of_compounds(entries(&document).cloned().chain([added]));
    write(path, &mut document, servers)
}

pub fn upsert(path: &Path, server: &Server) -> Result<UpsertOutcome> {
    let mut document = read(path)?;
    let mut items: Vec<Compound> = entries(&document).cloned().collect();
    let outcome = upsert_in_list(&mut items, server);
    if outcome != UpsertOutcome::Unchanged {
        write(path, &mut document, List::of_compounds(items))?;
    }

    Ok(outcome)
}

pub fn upsert_many(path: &Path, servers: &[Server]) -> Result<Vec<UpsertOutcome>> {
    if servers.is_empty() {
        return Ok(Vec::new());
    }

    let mut document = read(path)?;
    let mut items: Vec<Compound> = entries(&document).cloned().collect();
    let mut outcomes = Vec::with_capacity(servers.len());
    let mut changed = false;
    for server in servers {
        let outcome = upsert_in_list(&mut items, server);
        changed |= outcome != UpsertOutcome::Unchanged;
        outcomes.push(outcome);
    }

    if changed {
        write(path, &mut document, List::of_compounds(items))?;
    }

    Ok(outcomes)
}

fn upsert_in_list(items: &mut Vec<Compound>, server: &Server) -> UpsertOutcome {
    for entry in items.iter_mut() {
        if entry.get("hidden") == Some(&Tag::Byte(1)) {
            continue;
        }

        let current = describe(entry);
        if current.name == server.name {
            if current.address == server.address {
                return UpsertOutcome::Unchanged;
            }

            entry.insert("ip", Tag::String(Text::from(server.address.as_str())));
            return UpsertOutcome::Updated {
                previous_address: current.address,
            };
        }
    }

    let mut added = Compound::default();
    added.insert("name", Tag::String(Text::from(server.name.as_str())));
    added.insert("ip", Tag::String(Text::from(server.address.as_str())));
    items.push(added);
    UpsertOutcome::Added
}

pub fn remove(path: &Path, name: &str) -> Result<()> {
    let mut document = read(path)?;
    let count = entries(&document).count();
    let kept: Vec<Compound> = entries(&document)
        .filter(|entry| describe(entry).name != name)
        .cloned()
        .collect();
    if kept.len() == count {
        return Err(Error::NotFound {
            what: "server",
            name: name.to_owned(),
        });
    }

    write(path, &mut document, List::of_compounds(kept))
}

fn read(path: &Path) -> Result<Document> {
    match fs::read(path) {
        Ok(bytes) => Document::from_bytes(&bytes).map_err(|source| Error::Nbt {
            path: path.to_path_buf(),
            source,
        }),
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            Ok(Document::new(Compound::default()))
        }
        Err(source) => Err(Error::io(path, source)),
    }
}

fn write(path: &Path, document: &mut Document, servers: List) -> Result<()> {
    document.root.insert(SERVERS, Tag::List(servers));
    let bytes = document.to_bytes().map_err(|source| Error::Nbt {
        path: path.to_path_buf(),
        source,
    })?;
    kiri_fs::write(path, bytes).map_err(|source| Error::io(path, source))
}

fn entries(document: &Document) -> impl Iterator<Item = &Compound> {
    match document.root.get(SERVERS) {
        Some(Tag::List(servers)) => Some(servers.compounds()),
        _ => None,
    }
    .into_iter()
    .flatten()
}

fn describe(entry: &Compound) -> Server {
    let text = |key| {
        entry
            .string(key)
            .map(|text| text.into_owned())
            .unwrap_or_default()
    };
    Server {
        name: text("name"),
        address: text("ip"),
    }
}

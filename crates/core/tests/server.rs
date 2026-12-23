mod common;

use std::fs;

use kiri_core::{
    Error,
    server::{self, Server},
};
use kiri_meta::nbt::{Compound, Document, List, Tag, Text};

fn server(name: &str, address: &str) -> Server {
    Server {
        name: name.to_owned(),
        address: address.to_owned(),
    }
}

#[test]
fn servers_can_be_added_listed_and_removed() {
    let file = common::fresh_dir("server_edit").join("servers.dat");
    assert!(server::list(&file).unwrap().is_empty());

    server::add(&file, &server("Home", "localhost:25565")).unwrap();
    server::add(&file, &server("Away 🌲", "example.org")).unwrap();
    let taken = server::add(&file, &server("Home", "other"));
    server::remove(&file, "Home").unwrap();

    assert!(matches!(
        taken,
        Err(Error::AlreadyExists { what: "server", .. })
    ));
    assert_eq!(
        server::list(&file).unwrap(),
        [server("Away 🌲", "example.org")]
    );
    assert!(matches!(
        server::remove(&file, "Home"),
        Err(Error::NotFound { what: "server", .. })
    ));
}

#[test]
fn what_the_game_stores_about_a_server_is_kept_and_hidden_ones_are_not_listed() {
    let file = common::fresh_dir("server_keep").join("servers.dat");
    let mut known = Compound::default();
    known.insert("name", Tag::String(Text::from("Known")));
    known.insert("ip", Tag::String(Text::from("known.org")));
    known.insert("icon", Tag::String(Text::from("picture")));
    let mut hidden = Compound::default();
    hidden.insert("name", Tag::String(Text::from("Direct")));
    hidden.insert("hidden", Tag::Byte(1));
    let mut root = Compound::default();
    root.insert("servers", Tag::List(List::of_compounds([known, hidden])));
    fs::write(&file, Document::new(root).to_bytes().unwrap()).unwrap();

    server::add(&file, &server("New", "new.org")).unwrap();

    assert_eq!(
        server::list(&file).unwrap(),
        [server("Known", "known.org"), server("New", "new.org")]
    );
    let stored = Document::from_bytes(&fs::read(&file).unwrap()).unwrap();
    let Some(Tag::List(servers)) = stored.root.get("servers") else {
        panic!("no server list");
    };
    let first = servers.compounds().next().unwrap();
    assert_eq!(first.string("icon").unwrap(), "picture");
    assert_eq!(servers.compounds().count(), 3);
}

#[test]
fn a_damaged_list_is_reported_and_left_alone() {
    let file = common::fresh_dir("server_damaged").join("servers.dat");
    fs::write(&file, "damaged").unwrap();

    assert!(matches!(
        server::add(&file, &server("New", "new.org")),
        Err(Error::Nbt { .. })
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), "damaged");
}

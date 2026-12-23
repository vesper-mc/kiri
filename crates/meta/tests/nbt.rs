use kiri_meta::nbt::{Compound, Document, List, NbtError, Tag, Text};

fn named(kind: u8, name: &str, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![kind];
    bytes.extend((name.len() as u16).to_be_bytes());
    bytes.extend(name.as_bytes());
    bytes.extend(payload);
    bytes
}

fn every_tag() -> Vec<u8> {
    let content = [
        named(1, "byte", &[0xFF]),
        named(2, "short", &[1, 2]),
        named(3, "int", &[1, 2, 3, 4]),
        named(4, "long", &[1, 2, 3, 4, 5, 6, 7, 8]),
        named(5, "float", &1.5_f32.to_be_bytes()),
        named(6, "double", &2.5_f64.to_be_bytes()),
        named(7, "bytes", &[0, 0, 0, 2, 7, 8]),
        named(8, "text", &[0, 2, b'h', b'i']),
        named(9, "list", &[2, 0, 0, 0, 2, 0, 1, 0, 2]),
        named(9, "empty", &[0, 0, 0, 0, 0]),
        named(10, "inner", &[0]),
        named(11, "ints", &[0, 0, 0, 1, 0, 0, 0, 9]),
        named(12, "longs", &[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 9]),
        vec![0],
    ]
    .concat();
    named(10, "root", &content)
}

#[test]
fn every_tag_survives_a_round_trip_unchanged() {
    let bytes = every_tag();

    let document = Document::from_bytes(&bytes).unwrap();

    assert_eq!(document.root.get("byte"), Some(&Tag::Byte(-1)));
    assert_eq!(document.root.get("ints"), Some(&Tag::IntArray(vec![9])));
    assert_eq!(document.root.string("text").unwrap(), "hi");
    assert_eq!(document.to_bytes().unwrap(), bytes);
}

#[test]
fn data_cut_at_any_point_is_an_error() {
    let bytes = every_tag();

    (0..bytes.len()).for_each(|length| {
        assert!(Document::from_bytes(&bytes[..length]).is_err(), "{length}");
    });
}

#[test]
fn malformed_data_is_rejected() {
    assert_eq!(
        Document::from_bytes(&[8, 0, 0]),
        Err(NbtError::RootIsNotACompound)
    );
    assert_eq!(
        Document::from_bytes(&named(10, "", &named(99, "x", &[]))),
        Err(NbtError::UnknownTag(99))
    );
    let huge_list = named(9, "x", &[1, 0x7F, 0xFF, 0xFF, 0xFF]);
    assert_eq!(
        Document::from_bytes(&named(10, "", &huge_list)),
        Err(NbtError::UnexpectedEnd)
    );
    let nested = named(10, "x", &[]).repeat(600);
    assert_eq!(
        Document::from_bytes(&named(10, "", &nested)),
        Err(NbtError::TooDeep)
    );
}

#[test]
fn insert_replaces_in_place_or_appends() {
    let mut document = Document::from_bytes(&every_tag()).unwrap();

    document
        .root
        .insert("text", Tag::String(Text::from("changed")));
    document
        .root
        .compound_mut("inner")
        .unwrap()
        .insert("new", Tag::Int(1));

    let reread = Document::from_bytes(&document.to_bytes().unwrap()).unwrap();
    assert_eq!(reread.root.string("text").unwrap(), "changed");
    assert_eq!(
        reread.root.compound("inner").unwrap().get("new"),
        Some(&Tag::Int(1))
    );
    assert!(reread.root.compound("text").is_none());
    assert!(reread.root.string("byte").is_none());
}

#[test]
fn text_uses_the_encoding_java_writes() {
    let mut root = Compound::default();
    root.insert("name", Tag::String(Text::from("Wald 🌲\0ü")));
    let bytes = Document::new(root).to_bytes().unwrap();

    let tree = [0xED, 0xA0, 0xBC, 0xED, 0xBC, 0xB2, 0xC0, 0x80];
    assert!(bytes.windows(tree.len()).any(|window| window == tree));
    let reread = Document::from_bytes(&bytes).unwrap();
    assert_eq!(reread.root.string("name").unwrap(), "Wald 🌲\0ü");
}

#[test]
fn text_with_broken_bytes_is_readable_and_kept() {
    let bytes = named(
        10,
        "",
        &[named(8, "x", &[0, 3, b'a', 0xE1, b'b']), vec![0]].concat(),
    );

    let document = Document::from_bytes(&bytes).unwrap();

    assert_eq!(document.root.string("x").unwrap(), "a\u{FFFD}b");
    assert_eq!(document.to_bytes().unwrap(), bytes);
}

#[test]
fn text_that_does_not_fit_is_an_error() {
    let mut root = Compound::default();
    root.insert("x", Tag::String(Text::from("a".repeat(70_000).as_str())));

    assert_eq!(Document::new(root).to_bytes(), Err(NbtError::TooLong));
}

#[test]
fn lists_of_compounds_can_be_built_and_read() {
    let mut entry = Compound::default();
    entry.insert("ip", Tag::String(Text::from("localhost")));

    let list = List::of_compounds([entry.clone(), entry]);

    assert_eq!(list.compounds().count(), 2);
}

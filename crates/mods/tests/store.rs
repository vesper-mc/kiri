mod common;

use std::{collections::HashSet, fs, path::Path};

use kiri_mods::{
    Error,
    store::{Store, StoreCleanup},
};

fn stored(store: &Store, bytes: &[u8]) -> String {
    let sha1 = common::sha1_hex(bytes);
    let path = store.path(&sha1).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    sha1
}

#[test]
fn files_are_grouped_by_the_start_of_their_hash() {
    let store = Store::new("/store");

    assert_eq!(
        store
            .path("ABCDEF0123456789abcdef0123456789abcdef01")
            .unwrap(),
        Path::new("/store/ab/abcdef0123456789abcdef0123456789abcdef01")
    );
}

#[test]
fn hashes_that_could_leave_the_store_are_rejected() {
    let store = Store::new("/store");

    ["", "abc", "../../../../../../../../../../etc/passwd"]
        .iter()
        .for_each(|hash| {
            assert!(matches!(store.path(hash), Err(Error::InvalidHash { .. })));
        });
}

#[test]
fn remove_unused_keeps_what_is_listed() {
    let store = Store::new(common::fresh_dir("store_unused").join("store"));
    let used = stored(&store, b"used");
    let unused = stored(&store, b"unused");

    let cleanup = store.remove_unused(&HashSet::from([used.clone()])).unwrap();

    assert_eq!(cleanup, StoreCleanup { files: 1, size: 6 });
    assert!(store.path(&used).unwrap().is_file());
    assert!(!store.path(&unused).unwrap().exists());
}

#[cfg(unix)]
#[test]
fn remove_unused_keeps_files_that_are_linked_from_elsewhere() {
    let dir = common::fresh_dir("store_linked");
    let store = Store::new(dir.join("store"));
    let linked = store.path(&stored(&store, b"linked")).unwrap();
    fs::hard_link(&linked, dir.join("copy.jar")).unwrap();

    assert_eq!(
        store.remove_unused(&HashSet::new()).unwrap(),
        StoreCleanup::default()
    );
    assert!(linked.is_file());
}

#[test]
fn a_store_that_was_never_used_has_nothing_to_remove() {
    let root = common::fresh_dir("store_missing").join("store");

    assert_eq!(
        Store::new(&root).remove_unused(&HashSet::new()).unwrap(),
        StoreCleanup::default()
    );
    assert!(!root.exists());
}

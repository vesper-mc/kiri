use kiri_auth::machine;

#[test]
fn the_id_is_trimmed_and_not_empty_when_there_is_one() {
    if let Some(id) = machine::id() {
        assert!(!id.is_empty());
        assert_eq!(id.trim_ascii(), id.as_slice());
    }
}

#[test]
fn the_id_is_the_same_every_time() {
    assert_eq!(machine::id(), machine::id());
}

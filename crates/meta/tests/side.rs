use kiri_meta::side::Side;

#[test]
fn the_client_is_the_default_side() {
    assert!(Side::default().is_client());
    assert!(!Side::default().is_server());
    assert!(Side::Server.is_server());
}

#[test]
fn a_side_is_stored_as_a_lowercase_word() {
    assert_eq!(serde_json::to_string(&Side::Server).unwrap(), r#""server""#);
    assert_eq!(
        serde_json::from_str::<Side>(r#""client""#).unwrap(),
        Side::Client
    );
}

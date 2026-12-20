use kiri_auth::secret::Secret;

#[test]
fn what_is_sealed_opens_with_the_same_material_and_binding() {
    let secret = Secret::new(b"machine");

    let sealed = secret.seal(b"refresh-token", b"header");

    assert_eq!(
        secret.open(&sealed, b"header").as_deref(),
        Some(&b"refresh-token"[..])
    );
}

#[test]
fn the_sealed_bytes_do_not_contain_the_plain_text() {
    let sealed = Secret::new(b"machine").seal(b"refresh-token-refresh-token", b"");

    assert!(!sealed.windows(13).any(|window| window == b"refresh-token"));
}

#[test]
fn other_material_does_not_open() {
    let sealed = Secret::new(b"machine").seal(b"plain", b"");

    assert_eq!(Secret::new(b"other machine").open(&sealed, b""), None);
}

#[test]
fn another_binding_does_not_open() {
    let secret = Secret::new(b"machine");
    let sealed = secret.seal(b"plain", b"header one");

    assert_eq!(secret.open(&sealed, b"header two"), None);
}

#[test]
fn a_changed_byte_does_not_open() {
    let secret = Secret::new(b"machine");
    let mut sealed = secret.seal(b"plain", b"");
    let last = sealed.len() - 1;
    sealed[last] ^= 1;

    assert_eq!(secret.open(&sealed, b""), None);
}

#[test]
fn input_shorter_than_a_nonce_and_tag_does_not_open() {
    let secret = Secret::new(b"machine");

    assert_eq!(secret.open(&[], b""), None);
    assert_eq!(secret.open(&[0; 20], b""), None);
}

#[test]
fn sealing_twice_gives_different_bytes() {
    let secret = Secret::new(b"machine");

    assert_ne!(secret.seal(b"plain", b""), secret.seal(b"plain", b""));
}

#[test]
fn an_empty_plain_text_round_trips() {
    let secret = Secret::new(b"machine");

    assert_eq!(
        secret.open(&secret.seal(b"", b""), b"").as_deref(),
        Some(&b""[..])
    );
}

#[test]
fn the_machine_secret_opens_what_it_sealed() {
    let sealed = Secret::for_this_machine().seal(b"plain", b"");

    assert_eq!(
        Secret::for_this_machine().open(&sealed, b"").as_deref(),
        Some(&b"plain"[..])
    );
}

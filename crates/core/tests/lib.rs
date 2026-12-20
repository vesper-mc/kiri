#[test]
fn version_is_the_crate_version() {
    let version = kiri_core::version();

    assert_eq!(version, env!("CARGO_PKG_VERSION"));
    assert_eq!(version.split('.').count(), 3);
}

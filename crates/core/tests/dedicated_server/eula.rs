use std::fs;

use kiri_core::dedicated_server::eula;

use crate::common::fresh_dir;

#[test]
fn the_eula_is_not_accepted_until_someone_accepts_it() {
    let dir = fresh_dir("eula-accept");
    assert!(!eula::is_accepted(&dir).unwrap());

    fs::write(eula::file(&dir), "#By changing the setting\neula=false\n").unwrap();
    assert!(!eula::is_accepted(&dir).unwrap());

    eula::accept(&dir).unwrap();
    assert!(eula::is_accepted(&dir).unwrap());
    assert_eq!(
        fs::read_to_string(eula::file(&dir)).unwrap(),
        "#By changing the setting\neula=true\n"
    );
}

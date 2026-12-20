use std::time::Duration;

use kiri_core::time::{StopWatch, truncate_to_millis};

#[test]
fn reset_restarts_the_watch() {
    let mut watch = StopWatch::new();
    std::thread::sleep(Duration::from_millis(5));
    assert!(watch.passed(Duration::from_millis(5)));
    watch.reset();
    assert!(!watch.passed(Duration::from_millis(5)));
}

#[test]
fn unix_seconds_is_after_the_year_2020_and_does_not_go_back() {
    let first = kiri_core::time::unix_seconds();

    assert!(first > 1_577_836_800);
    assert!(kiri_core::time::unix_seconds() >= first);
}

#[test]
fn truncate_to_millis_drops_the_finer_digits() {
    assert_eq!(
        truncate_to_millis(Duration::new(6, 713_337_677)),
        Duration::from_millis(6713)
    );
    assert_eq!(
        truncate_to_millis(Duration::from_micros(480)),
        Duration::ZERO
    );
}

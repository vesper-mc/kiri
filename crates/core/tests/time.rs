use std::time::Duration;

use kiri_core::time::{StopWatch, iso8601_utc, truncate_to_millis, utc_timestamp};

#[test]
fn reset_restarts_the_watch() {
    let mut watch = StopWatch::new();
    std::thread::sleep(Duration::from_millis(5));
    assert!(watch.passed(Duration::from_millis(5)));
    let before_reset = watch;
    watch.reset();
    let since_reset = watch.elapsed();
    assert!(since_reset < before_reset.elapsed());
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

#[test]
fn utc_timestamp_formats_epoch_leap_days_and_recent_dates() {
    assert_eq!(utc_timestamp(0), "1970-01-01_00-00-00");
    assert_eq!(utc_timestamp(1_709_251_199), "2024-02-29_23-59-59");
    assert_eq!(utc_timestamp(1_677_628_800), "2023-03-01_00-00-00");
    assert_eq!(utc_timestamp(1_797_798_600), "2026-12-20_20-30-00");
}

#[test]
fn iso8601_utc_formats_epoch_leap_days_and_recent_dates() {
    assert_eq!(iso8601_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(iso8601_utc(1_709_251_199), "2024-02-29T23:59:59Z");
    assert_eq!(iso8601_utc(1_677_628_800), "2023-03-01T00:00:00Z");
    assert_eq!(iso8601_utc(1_797_798_600), "2026-12-20T20:30:00Z");
}

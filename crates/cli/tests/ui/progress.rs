use std::time::Duration;

use kiri_cli::{
    theme::palettes,
    ui::progress::{Bar, format_eta, render, render_styled},
    ui::summary::DownloadSummary,
};

const MIB: u64 = 1024 * 1024;

fn half_done() -> DownloadSummary {
    DownloadSummary {
        planned_files: 4,
        planned_bytes: 8 * MIB,
        downloaded_files: 1,
        downloaded_bytes: 4 * MIB,
        ..DownloadSummary::default()
    }
}

#[test]
fn renders_percent_sizes_files_and_speed() {
    let line = render(&half_done(), Duration::from_secs(2), 80);

    assert!(
        line.ends_with(" 50%  4.0/8.0 MiB  1/4 files  2.0 MiB/s  eta 2s"),
        "{line}"
    );
}

#[test]
fn the_bar_is_filled_in_proportion() {
    let line = render(&half_done(), Duration::from_secs(2), 100);
    let bar = &line[1..line.find(']').unwrap()];

    assert_eq!(bar.len(), 40);
    assert_eq!(bar.trim_end(), format!("{}>", "=".repeat(20)));
}

#[test]
fn a_complete_bar_has_no_head() {
    let summary = DownloadSummary {
        downloaded_files: 4,
        downloaded_bytes: 8 * MIB,
        ..half_done()
    };
    let line = render(&summary, Duration::from_secs(1), 100);

    assert!(line.starts_with(&format!("[{}]", "=".repeat(40))), "{line}");
    assert!(line.contains("100%"));
}

#[test]
fn skipped_files_count_as_progress() {
    let summary = DownloadSummary {
        downloaded_bytes: 0,
        skipped_files: 2,
        skipped_bytes: 6 * MIB,
        ..half_done()
    };
    let line = render(&summary, Duration::from_secs(1), 80);

    assert!(
        line.contains(" 75%  6.0/8.0 MiB  3/4 files  0.0 MiB/s"),
        "{line}"
    );
}

#[test]
fn the_line_fits_the_terminal_width() {
    assert_eq!(
        render(&half_done(), Duration::from_secs(2), 80).len(),
        80 - 1
    );
}

#[test]
fn a_narrow_terminal_shrinks_the_bar_to_its_minimum() {
    let line = render(&half_done(), Duration::from_secs(1), 20);

    assert_eq!(line.find(']'), Some(11));
}

#[test]
fn no_elapsed_time_gives_zero_speed() {
    let line = render(&half_done(), Duration::ZERO, 80);

    assert!(line.ends_with("0.0 MiB/s"), "{line}");
}

#[test]
fn nothing_is_drawn_before_the_delay_has_passed() {
    let mut screen = Vec::new();
    let mut bar = Bar::new(&mut screen, 80, Duration::from_secs(3600));
    bar.draw(&half_done());
    drop(bar);

    assert!(screen.is_empty());
}

#[test]
fn nothing_is_drawn_without_planned_downloads() {
    let mut screen = Vec::new();
    let mut bar = Bar::new(&mut screen, 80, Duration::ZERO);
    bar.draw(&DownloadSummary::default());
    drop(bar);

    assert!(screen.is_empty());
}

#[test]
fn drawing_replaces_the_line_and_dropping_clears_it() {
    let mut screen = Vec::new();
    let mut bar = Bar::new(&mut screen, 80, Duration::ZERO);
    bar.draw(&half_done());
    drop(bar);
    let screen = String::from_utf8(screen).unwrap();

    assert!(screen.starts_with("\r\x1b[2K["));
    assert!(screen.contains("MiB/s  eta "));
    assert!(screen.ends_with("\r\x1b[2K"));
}

#[test]
fn documents_outside_the_plan_do_not_exceed_the_planned_files() {
    let summary = DownloadSummary {
        downloaded_files: 5,
        ..half_done()
    };
    let line = render(&summary, Duration::from_secs(1), 80);

    assert!(line.contains("4/4 files"), "{line}");
}

#[test]
fn render_styled_applies_theme_colors() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let plain = render_styled(&half_done(), Duration::from_secs(2), 80, &mocha, false);
    let colored = render_styled(&half_done(), Duration::from_secs(2), 80, &mocha, true);

    assert_eq!(plain, render(&half_done(), Duration::from_secs(2), 80));
    assert!(colored.contains(&mocha.muted.wrap("[")), "{colored:?}");
    assert!(colored.contains(&mocha.muted.wrap("]")), "{colored:?}");
    assert!(colored.contains(&mocha.prompt.wrap(" 50%")), "{colored:?}");
    assert!(
        colored.contains(
            &mocha
                .muted
                .wrap("4.0/8.0 MiB  1/4 files  2.0 MiB/s  eta 2s")
        ),
        "{colored:?}"
    );
    assert!(colored.contains(&mocha.accent.fg()), "{colored:?}");
}

#[test]
fn format_eta_uses_seconds_minutes_and_hours() {
    assert_eq!(format_eta(0), "0s");
    assert_eq!(format_eta(42), "42s");
    assert_eq!(format_eta(65), "1m05s");
    assert_eq!(format_eta(3661), "1h01m");
}

#[test]
fn eta_is_omitted_when_complete_or_speed_is_zero() {
    let complete = DownloadSummary {
        downloaded_files: 4,
        downloaded_bytes: 8 * MIB,
        ..half_done()
    };
    let stalled = DownloadSummary {
        downloaded_bytes: 0,
        ..half_done()
    };

    assert!(!render(&complete, Duration::from_secs(2), 80).contains("eta"));
    assert!(!render(&stalled, Duration::from_secs(2), 80).contains("eta"));
    assert!(!render(&half_done(), Duration::ZERO, 80).contains("eta"));
}

use std::{
    fmt, io,
    sync::{Arc, Mutex},
};

use kiri_cli::{
    theme::SharedTheme,
    theme::palettes,
    ui::log_format::{LogFormat, logger_name},
};
use tracing_subscriber::fmt::{format::Writer, time::FormatTime};

struct FixedTime;

impl FormatTime for FixedTime {
    fn format_time(&self, writer: &mut Writer<'_>) -> fmt::Result {
        write!(writer, "  1.500s")
    }
}

#[derive(Clone, Default)]
struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl io::Write for SharedBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn capture(ansi: bool, theme: SharedTheme, log: impl FnOnce()) -> String {
    let buffer = SharedBuffer::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(ansi)
        .event_format(LogFormat::with_theme(FixedTime, theme))
        .finish();
    tracing::subscriber::with_default(subscriber, log);
    String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap()
}

#[test]
fn logger_name_is_the_last_target_segment() {
    assert_eq!(logger_name("kiri_core::net::cache"), "cache");
    assert_eq!(logger_name("hyper_util::client::legacy::pool"), "pool");
    assert_eq!(logger_name("kiri"), "kiri");
}

#[test]
fn line_has_time_level_logger_and_message() {
    let line = capture(
        false,
        SharedTheme::default(),
        || tracing::warn!(target: "kiri_core::net::cache", "using stale cache"),
    );

    assert_eq!(line, "[  1.500s] [WARN ] [cache]: using stale cache\n");
}

#[test]
fn fields_follow_the_message() {
    let line = capture(
        false,
        SharedTheme::default(),
        || tracing::warn!(target: "kiri_core::net::download", attempt = 2, "retrying download"),
    );

    assert_eq!(
        line,
        "[  1.500s] [WARN ] [download]: retrying download attempt=2\n"
    );
}

#[test]
fn error_level_and_message_are_red_when_ansi_is_enabled() {
    let line = capture(
        true,
        SharedTheme::default(),
        || tracing::error!(target: "kiri_core::launch::java", "boom"),
    );

    assert!(line.contains("\x1b[31m[ERROR]\x1b[0m"), "{line:?}");
    assert!(line.contains("\x1b[31mboom\x1b[0m"), "{line:?}");
}

#[test]
fn warn_level_and_message_are_yellow_when_ansi_is_enabled() {
    let line = capture(
        true,
        SharedTheme::default(),
        || tracing::warn!(target: "kiri_core::net::cache", "using stale cache"),
    );

    assert!(line.contains("\x1b[33m[WARN ]\x1b[0m"), "{line:?}");
    assert!(
        line.contains("\x1b[33musing stale cache\x1b[0m"),
        "{line:?}"
    );
}

#[test]
fn themed_logs_color_every_level_and_field_without_clobbering_colors() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let shared = SharedTheme::new(mocha.clone());

    let error_line = capture(
        true,
        shared.clone(),
        || tracing::error!(target: "kiri_core::launch::java", "boom"),
    );
    assert!(
        error_line.contains(&mocha.muted.wrap("[  1.500s]")),
        "{error_line:?}"
    );
    assert!(
        error_line.contains(&mocha.service.wrap("java")),
        "{error_line:?}"
    );
    assert!(
        error_line.contains(&mocha.error.wrap("[ERROR]")),
        "{error_line:?}"
    );
    assert!(
        error_line.contains(&mocha.error.wrap("boom")),
        "{error_line:?}"
    );

    let warn_line = capture(
        true,
        shared.clone(),
        || tracing::warn!(target: "kiri_core::net::download", attempt = 2, "retrying"),
    );
    assert!(
        warn_line.contains(&mocha.warning.wrap("[WARN ]")),
        "{warn_line:?}"
    );
    assert!(
        warn_line.contains(&mocha.warning.wrap("retrying")),
        "{warn_line:?}"
    );
    assert!(
        warn_line.contains(&mocha.muted.wrap("attempt=")),
        "{warn_line:?}"
    );
    assert!(
        warn_line.contains(&mocha.warning.wrap("2")),
        "{warn_line:?}"
    );
    assert!(!warn_line.contains("\x1b[2m"), "{warn_line:?}");
    assert!(!warn_line.contains("\x1b[3m"), "{warn_line:?}");

    let info_line = capture(
        true,
        shared.clone(),
        || tracing::info!(target: "kiri_core::launch", "started"),
    );
    assert!(
        info_line.contains(&mocha.info.wrap("[INFO ]")),
        "{info_line:?}"
    );
    assert!(
        info_line.contains(&mocha.text.wrap("started")),
        "{info_line:?}"
    );

    let debug_line = capture(
        true,
        shared,
        || tracing::debug!(target: "kiri_core::launch", "detail"),
    );
    assert!(
        debug_line.contains(&mocha.muted.wrap("[DEBUG]")),
        "{debug_line:?}"
    );
    assert!(
        debug_line.contains(&mocha.muted.wrap("detail")),
        "{debug_line:?}"
    );
}

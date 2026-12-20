use std::{fmt, time::Instant};

use tracing::{
    Event, Level, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{
    fmt::{FmtContext, FormatEvent, FormatFields, format::Writer, time::FormatTime},
    registry::LookupSpan,
};

use crate::theme::{Color, SharedTheme};

pub struct LogFormat<Timer> {
    timer: Timer,
    theme: SharedTheme,
}

impl<Timer: FormatTime> LogFormat<Timer> {
    pub fn new(timer: Timer) -> Self {
        Self::with_theme(timer, SharedTheme::default())
    }

    pub fn with_theme(timer: Timer, theme: SharedTheme) -> Self {
        Self { timer, theme }
    }
}

pub struct SinceStart {
    start: Instant,
}

impl SinceStart {
    pub fn now() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl FormatTime for SinceStart {
    fn format_time(&self, writer: &mut Writer<'_>) -> fmt::Result {
        write!(writer, "{:>7.3}s", self.start.elapsed().as_secs_f64())
    }
}

pub fn logger_name(target: &str) -> &str {
    target.rsplit("::").next().unwrap_or(target)
}

#[derive(Default)]
struct FieldVisitor {
    message: Option<String>,
    fields: Vec<(&'static str, String)>,
}

impl FieldVisitor {
    fn record_value(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = Some(value);
        } else {
            self.fields.push((field.name(), value));
        }
    }
}

impl Visit for FieldVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.record_value(field, format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.record_value(field, value.to_owned());
    }
}

fn level_color(level: Level, theme: &crate::theme::Theme) -> Color {
    match level {
        Level::ERROR => theme.error,
        Level::WARN => theme.warning,
        Level::INFO => theme.info,
        Level::DEBUG | Level::TRACE => theme.muted,
    }
}

fn message_color(level: Level, theme: &crate::theme::Theme) -> Color {
    match level {
        Level::ERROR => theme.error,
        Level::WARN => theme.warning,
        Level::INFO => theme.text,
        Level::DEBUG | Level::TRACE => theme.muted,
    }
}

fn value_color(level: Level, theme: &crate::theme::Theme) -> Color {
    match level {
        Level::ERROR => theme.error,
        Level::WARN => theme.warning,
        Level::INFO | Level::DEBUG | Level::TRACE => theme.accent,
    }
}

impl<Timer, Sub, Fields> FormatEvent<Sub, Fields> for LogFormat<Timer>
where
    Timer: FormatTime,
    Sub: Subscriber + for<'span> LookupSpan<'span>,
    Fields: for<'writer> FormatFields<'writer> + 'static,
{
    fn format_event(
        &self,
        _context: &FmtContext<'_, Sub, Fields>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let colored = writer.has_ansi_escapes();
        let theme = self.theme.current();
        let style = theme.style(colored);
        let level = *event.metadata().level();
        let mut time_buffer = String::new();
        self.timer.format_time(&mut Writer::new(&mut time_buffer))?;

        let timestamp = format!("[{time_buffer}]");
        let level_tag = format!("[{level:<5}]");
        let service = logger_name(event.metadata().target());
        write!(
            writer,
            "{} {} {}{}{} ",
            style.muted(&timestamp),
            level_color(level, &theme).paint(&level_tag, colored),
            style.muted("["),
            style.service(service),
            style.muted("]:"),
        )?;

        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);
        let mut has_output = false;
        if let Some(message) = &visitor.message {
            write!(
                writer,
                "{}",
                message_color(level, &theme).paint(message, colored)
            )?;
            has_output = true;
        }

        let val_color = value_color(level, &theme);
        for (name, value) in &visitor.fields {
            if has_output {
                write!(writer, " ")?;
            }

            let key = format!("{name}=");
            write!(
                writer,
                "{}{}",
                style.muted(&key),
                val_color.paint(value, colored)
            )?;
            has_output = true;
        }

        writeln!(writer)
    }
}

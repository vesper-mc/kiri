use std::{
    env,
    io::{self, IsTerminal, Stderr, Write},
    time::Duration,
};

use crossterm::{
    queue,
    terminal::{self, Clear, ClearType},
};
use kiri_core::time::StopWatch;

use crate::{
    summary::{DownloadSummary, mib},
    theme::Theme,
};

pub const REDRAW_INTERVAL: Duration = Duration::from_millis(100);
const SHOW_AFTER: Duration = Duration::from_millis(300);
const DEFAULT_COLUMNS: usize = 80;
const MIN_BAR_WIDTH: usize = 10;
const MAX_BAR_WIDTH: usize = 40;

/// Draws nothing until `show_after` has passed, so installs that find everything on disk stay silent.
pub struct Bar<W: Write> {
    out: W,
    columns: Option<usize>,
    show_after: Duration,
    stopwatch: StopWatch,
    drawn: bool,
    theme: Theme,
    colored: bool,
}

impl Bar<Stderr> {
    /// `None` unless stderr is a terminal.
    pub fn on_terminal(theme: Theme) -> Option<Self> {
        io::stderr().is_terminal().then(|| Self {
            out: io::stderr(),
            columns: None,
            show_after: SHOW_AFTER,
            stopwatch: StopWatch::new(),
            drawn: false,
            theme,
            colored: true,
        })
    }
}

impl<W: Write> Bar<W> {
    pub fn new(out: W, columns: usize, show_after: Duration) -> Self {
        Self {
            out,
            columns: Some(columns),
            show_after,
            stopwatch: StopWatch::new(),
            drawn: false,
            theme: Theme::default(),
            colored: false,
        }
    }

    pub fn draw(&mut self, summary: &DownloadSummary) {
        if summary.planned_bytes == 0 || !self.stopwatch.passed(self.show_after) {
            return;
        }

        let columns = self.columns.unwrap_or_else(terminal_columns);
        let line = render_styled(
            summary,
            self.stopwatch.elapsed(),
            columns,
            &self.theme,
            self.colored,
        );
        let _ = clear_line(&mut self.out);
        let _ = self.out.write_all(line.as_bytes());
        let _ = self.out.flush();
        self.drawn = true;
    }
}

impl<W: Write> Drop for Bar<W> {
    fn drop(&mut self) {
        if self.drawn {
            let _ = clear_line(&mut self.out);
            let _ = self.out.flush();
        }
    }
}

fn terminal_columns() -> usize {
    terminal::size()
        .ok()
        .map(|(columns, _)| usize::from(columns))
        .filter(|&columns| columns > 0)
        .or_else(|| {
            env::var("COLUMNS")
                .ok()
                .and_then(|columns| columns.parse().ok())
        })
        .unwrap_or(DEFAULT_COLUMNS)
}

fn clear_line(out: &mut impl Write) -> io::Result<()> {
    out.write_all(b"\r")?;
    queue!(out, Clear(ClearType::CurrentLine))
}

pub fn format_eta(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m{:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h{:02}m", seconds / 3600, (seconds % 3600) / 60)
    }
}

/// `[=====>    ]  42%  1.2/3.4 MiB  120/300 files  4.2 MiB/s`, at most `columns` wide.
pub fn render(summary: &DownloadSummary, elapsed: Duration, columns: usize) -> String {
    render_styled(summary, elapsed, columns, &Theme::default(), false)
}

pub fn render_styled(
    summary: &DownloadSummary,
    elapsed: Duration,
    columns: usize,
    theme: &Theme,
    colored: bool,
) -> String {
    let planned = summary.planned_bytes.max(1);
    let finished = summary.finished_bytes().min(planned);
    let percent = finished * 100 / planned;
    let seconds = elapsed.as_secs_f64();
    let speed = if seconds > 0.0 {
        mib(summary.downloaded_bytes) / seconds
    } else {
        0.0
    };
    let remaining = planned.saturating_sub(finished);
    let eta = if remaining > 0 && summary.downloaded_bytes > 0 && seconds > 0.0 {
        let bytes_per_second = summary.downloaded_bytes as f64 / seconds;
        let eta_seconds = (remaining as f64 / bytes_per_second).ceil() as u64;
        format!("  eta {}", format_eta(eta_seconds))
    } else {
        String::new()
    };
    let percent_text = format!("{percent:>3}%");
    let detail = format!(
        "  {:.1}/{:.1} MiB  {}/{} files  {speed:.1} MiB/s{eta}",
        mib(finished),
        mib(planned),
        summary.finished_files().min(summary.planned_files),
        summary.planned_files,
    );
    let stats_len = percent_text.len() + detail.len();
    let bar_width = columns
        .saturating_sub(stats_len + 4)
        .clamp(MIN_BAR_WIDTH, MAX_BAR_WIDTH);
    let filled = (finished * bar_width as u64 / planned) as usize;
    let head = usize::from(filled < bar_width);
    let padding = bar_width - filled - head;
    let bar_fill = format!("{}{}", "=".repeat(filled), ">".repeat(head));
    let bar_pad = " ".repeat(padding);
    if !colored {
        return format!("[{bar_fill}{bar_pad}] {percent_text}{detail}");
    }

    let style = theme.style(true);
    format!(
        "{}{}{}{} {} {}",
        style.muted("["),
        style.accent(&bar_fill),
        bar_pad,
        style.muted("]"),
        style.prompt(&percent_text),
        style.muted(detail.trim_start()),
    )
}

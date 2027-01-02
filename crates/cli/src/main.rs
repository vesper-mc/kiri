use std::{
    env,
    io::{self, IsTerminal},
};

use anyhow::{Result, anyhow};
use kiri_cli::{
    command,
    command::candidates::Candidates,
    command::execute::execute,
    context::Context,
    global_flags::GlobalFlags,
    shell,
    stop_request::{INTERRUPTED, exit_when_terminated_without_game, interrupted_without_game},
    theme::{self, SharedTheme, Style, Theme},
    ui::error_message,
    ui::format,
    ui::json,
    ui::log_format::{LogFormat, SinceStart},
};
use kiri_command::quote_argv;
use kiri_core::{config::Config, paths::Paths, time::StopWatch};
use tracing_subscriber::EnvFilter;

fn init_tracing(verbose: u8, theme: SharedTheme) {
    let default = match verbose {
        0 => "warn",
        1 => "kiri=debug,kiri_cli=debug,kiri_core=debug,warn",
        _ => "trace",
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .with_ansi(io::stderr().is_terminal())
        .event_format(LogFormat::with_theme(SinceStart::now(), theme))
        .init();
}

async fn run(
    paths: Paths,
    theme: SharedTheme,
    config: Config,
    arguments: &[String],
    warnings: Vec<String>,
    stopwatch: StopWatch,
    output_json: bool,
) -> Result<i32> {
    for warning in warnings {
        tracing::warn!("{warning}");
    }

    tracing::debug!("started in {:?}", stopwatch.elapsed());

    exit_when_terminated_without_game()?;
    let context = Context::with_theme(paths.clone(), theme)
        .with_config(config)
        .with_json(output_json);
    if arguments.is_empty() {
        shell::run(&context).await?;
        return Ok(0);
    }

    let action = command::parse(
        &command::build(),
        &Candidates::load(paths),
        &quote_argv(arguments),
    )
    .map_err(|message| anyhow!(message))?;
    let code = tokio::select! {
        biased;
        () = interrupted_without_game() => INTERRUPTED,
        result = execute(&context, action) => result?,
    };
    if code == INTERRUPTED {
        eprintln!(
            "{}",
            context
                .theme()
                .current()
                .warning
                .paint("cancelled", io::stderr().is_terminal())
        );
    }

    Ok(code)
}

#[tokio::main]
async fn main() {
    let stopwatch = StopWatch::new();
    let (flags, arguments) = GlobalFlags::extract(env::args().skip(1));
    if flags.show_version {
        if flags.json {
            #[derive(serde::Serialize)]
            struct VersionInfo<'a> {
                name: &'static str,
                version: &'a str,
            }

            if let Err(error) = json::print(&VersionInfo {
                name: "kiri",
                version: kiri_core::version(),
            }) {
                eprintln!(
                    "{}",
                    format::error_line(
                        &error_message::describe(&error),
                        &Theme::default(),
                        io::stderr().is_terminal()
                    )
                );
                std::process::exit(1);
            }

            return;
        }

        let active = Paths::default_location()
            .ok()
            .map(|paths| theme::load_active(&paths).0)
            .unwrap_or_default();
        let style = Style::stdout(&active);
        println!(
            "{} {}",
            style.prompt("kiri"),
            style.accent(kiri_core::version())
        );
        return;
    }

    let base_paths = match Paths::default_location() {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!(
                "{}",
                format::error_line(
                    &error.to_string(),
                    &Theme::default(),
                    io::stderr().is_terminal()
                )
            );
            std::process::exit(1);
        }
    };
    let mut warnings = Vec::new();
    let config = match Config::load(&base_paths) {
        Ok(config) => config,
        Err(error) => {
            eprintln!(
                "{}",
                format::error_line(
                    &format!(
                        "could not load {}: {error}",
                        base_paths.config_file().display()
                    ),
                    &Theme::default(),
                    io::stderr().is_terminal()
                )
            );
            std::process::exit(1);
        }
    };
    let paths = config
        .data_dir
        .clone()
        .map(Paths::new)
        .unwrap_or(base_paths);
    if let Err(error) = theme::ensure_example_theme(&paths) {
        warnings.push(format!("could not generate example theme: {error}"));
    }

    let (active_theme, theme_warning) = theme::load_active(&paths);
    if let Some(warning) = theme_warning {
        warnings.push(warning);
    }

    let shared_theme = SharedTheme::new(active_theme);

    init_tracing(flags.verbose, shared_theme.clone());
    match run(
        paths,
        shared_theme.clone(),
        config,
        &arguments,
        warnings,
        stopwatch,
        flags.json,
    )
    .await
    {
        Ok(0) => {}
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!(
                "{}",
                format::error_line(
                    &error_message::describe(&error),
                    &shared_theme.current(),
                    io::stderr().is_terminal()
                )
            );
            std::process::exit(1);
        }
    }
}

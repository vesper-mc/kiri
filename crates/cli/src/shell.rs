pub mod cells;
pub mod completer;
pub mod editor;
pub mod history;
pub mod line_reader;
pub mod menu;
pub mod popup;
pub mod suggestion;
pub mod terminal;

use std::io::{self, BufRead, IsTerminal, Write};

use anyhow::Result;

use crate::{
    command::action::Action,
    command::candidates::Candidates,
    command::execute::execute,
    command::{self, Commands},
    context::Context,
    shell::completer::{Completer, ShellCompleter},
    shell::history::History,
    shell::line_reader::{LineReader, Outcome},
    shell::terminal::RawGuard,
    stop_request::{INTERRUPTED, interrupted_without_game},
    theme::ansi::CLEAR_SCREEN,
    theme::{Color, Theme},
    ui::error_message,
    ui::format,
};

pub const PROMPT: &str = "kiri> ";

enum Flow {
    Continue,
    Exit,
}

pub async fn run(context: &Context) -> Result<()> {
    let commands = command::build();
    if io::stdin().is_terminal() && io::stdout().is_terminal() {
        run_interactive(context, &commands).await
    } else {
        run_piped(context, &commands).await
    }
}

async fn run_piped(context: &Context, commands: &Commands) -> Result<()> {
    let mut candidates = Candidates::load(context.paths().clone());
    for line in io::stdin().lock().lines() {
        let line = line?;
        let input = line.trim();
        if input.is_empty() {
            continue;
        }

        if let Flow::Exit = run_line(context, commands, &mut candidates, input, false).await {
            break;
        }
    }

    Ok(())
}

async fn run_interactive(context: &Context, commands: &Commands) -> Result<()> {
    let initial = context.theme().current();
    println!(
        "{} {}",
        initial
            .prompt
            .wrap(&format!("kiri {}", kiri_core::version())),
        initial.muted.wrap(
            "- `help` lists the commands, `clear` clears the screen, `exit` or Ctrl-D leaves"
        ),
    );
    let history_file = context.paths().shell_history();
    let mut history = history::load(&history_file);
    let mut candidates = Candidates::load(context.paths().clone());
    loop {
        let theme = context.theme().current();
        let Some(line) = read_line(commands, &candidates, &mut history, &theme)? else {
            return Ok(());
        };

        let line = line.trim_end();
        if history.add(line)
            && let Err(error) = history::append(&history_file, line)
        {
            tracing::warn!("could not save the shell history: {error}");
        }

        let input = line.trim();
        if input.is_empty() {
            continue;
        }

        if let Flow::Exit = run_line(context, commands, &mut candidates, input, true).await {
            return Ok(());
        }
    }
}

fn read_line(
    commands: &Commands,
    candidates: &Candidates,
    history: &mut History,
    theme: &Theme,
) -> Result<Option<String>> {
    let _raw = RawGuard::enter()?;
    let mut reader = LineReader::new(
        ShellCompleter::new(commands, candidates),
        PROMPT,
        history,
        theme,
    );
    let mut stdout = io::stdout();
    loop {
        stdout.write_all(reader.paint(terminal::size()).as_bytes())?;
        stdout.flush()?;
        match reader.handle(terminal::read_input()?) {
            Outcome::Pending => {}
            Outcome::ClearScreen => {
                stdout.write_all(CLEAR_SCREEN.as_bytes())?;
                reader.forget_painted();
            }
            Outcome::Submitted(line) => {
                settle(&mut reader, &mut stdout)?;
                return Ok(Some(line));
            }
            Outcome::Interrupted => {
                settle(&mut reader, &mut stdout)?;
                reader.start_over();
            }
            Outcome::EndOfInput => {
                settle(&mut reader, &mut stdout)?;
                return Ok(None);
            }
        }
    }
}

fn settle(reader: &mut LineReader<impl Completer>, stdout: &mut io::Stdout) -> io::Result<()> {
    stdout.write_all(reader.settle(terminal::size().0).as_bytes())?;
    stdout.flush()
}

fn print_styled_stderr(color: Color, message: &str) {
    if io::stderr().is_terminal() {
        eprintln!("{}", color.wrap(message));
    } else {
        eprintln!("{message}");
    }
}

fn print_error(context: &Context, message: &str) {
    eprintln!(
        "{}",
        format::error_line(
            message,
            &context.theme().current(),
            io::stderr().is_terminal()
        )
    );
}

async fn run_line(
    context: &Context,
    commands: &Commands,
    candidates: &mut Candidates,
    input: &str,
    interactive: bool,
) -> Flow {
    match command::parse_line(commands, candidates, input) {
        Ok((Action::Exit, _)) => return Flow::Exit,
        Ok((Action::Clear, _)) if interactive => print!("{CLEAR_SCREEN}"),
        Ok((
            Action::Launch {
                instance: name,
                flags,
            }
            | Action::Run {
                version: Some(name),
                flags,
            },
            _,
        )) if !interactive
            && !flags.background
            && candidates
                .instance(&name)
                .is_some_and(|instance| instance.side.is_server()) =>
        {
            print_error(
                context,
                "this server would need stdin for its commands; start it outside the shell with `kiri launch`",
            );
        }

        Ok((Action::Launch { flags, .. } | Action::Run { flags, .. }, line_json))
            if flags.has_console() && (context.is_json() || line_json || !interactive) =>
        {
            print_error(
                context,
                "this headless game would need stdin for its commands; start it outside the shell with `kiri launch`",
            );
        }
        Ok((action, line_json)) => {
            let effective_json = context.is_json() || line_json;
            run_action(&context.for_json(effective_json), action).await;
            *candidates = Candidates::load(context.paths().clone());
        }
        Err(message) => {
            print_error(context, &message);
        }
    }

    Flow::Continue
}

async fn run_action(context: &Context, action: Action) {
    let result = tokio::select! {
        biased;
        () = interrupted_without_game() => Ok(INTERRUPTED),
        result = execute(context, action) => result,
    };
    match result {
        Ok(0) => {}
        Ok(INTERRUPTED) => {
            print_styled_stderr(context.theme().current().warning, "cancelled");
        }
        Ok(code) => {
            print_styled_stderr(
                context.theme().current().warning,
                &format!("exited with code {code}"),
            );
        }
        Err(error) => {
            print_error(context, &error_message::describe(&error));
        }
    }
}

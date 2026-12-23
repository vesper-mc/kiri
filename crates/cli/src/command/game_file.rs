use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
    time::UNIX_EPOCH,
};

use anyhow::{Context as _, Result, bail};
use kiri_command::{Command, Suggestion};
use kiri_core::{
    game_file::{self, GameFile, GameFileKind},
    registry::instance::InstanceRegistry,
    time::utc_timestamp,
};

use crate::{
    command::{
        Ctx, FilePath, Node, Words,
        action::{Action, GameFileAction},
        instance_argument, open, print_listing,
        registry::find,
        string,
    },
    context::Context,
    theme::Style,
    ui::format,
};

pub fn execute(context: &Context, kind: GameFileKind, action: GameFileAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    let game_dir = |instance: &str| {
        find(&instances, instance).map(|stored| context.paths().instance_game_dir(&stored.id))
    };
    match action {
        GameFileAction::List { instance } => {
            let rows: Vec<Vec<String>> = game_file::list(&game_dir(&instance)?, kind)?
                .into_iter()
                .map(|file| {
                    let written = written_at(&file);
                    vec![file.name, written, format::file_size(file.size)]
                })
                .collect();
            print_listing(&rows, &format!("no {}s", kind.name()), &theme)?;
        }
        GameFileAction::View { instance, file } => {
            let found = game_file::find(&game_dir(&instance)?, kind, file.as_deref())?;
            if kind == GameFileKind::Screenshot {
                open::open(&found.path)?;
            } else {
                let mut out = io::stdout().lock();
                out.write_all(game_file::read_text(&found)?.as_bytes())?;
                out.flush()?;
            }
        }
        GameFileAction::Export {
            instance,
            file,
            output,
        } => {
            let found = game_file::find(&game_dir(&instance)?, kind, Some(&file))?;
            let output = match output {
                Some(directory) if directory.is_dir() => directory.join(&found.name),
                Some(output) => output,
                None => PathBuf::from(&found.name),
            };
            if output.exists() {
                bail!("{} already exists", output.display());
            }

            fs::copy(&found.path, &output)
                .with_context(|| format!("cannot write {}", output.display()))?;
            let style = Style::stdout(&theme);
            println!(
                "{} {} {} {}",
                style.info(&format!("exported {}", kind.name())),
                style.accent(&found.name),
                style.muted("to"),
                style.accent(&output.display().to_string()),
            );
        }
    }

    Ok(())
}

fn written_at(file: &GameFile) -> String {
    let seconds = file
        .modified
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    utc_timestamp(seconds)
}

fn file_names(kind: GameFileKind) -> Words {
    Words::new()
        .suggests(move |ctx: Ctx| {
            ctx.source
                .instance(ctx.get::<String>("instance"))
                .map(|instance| ctx.source.paths.instance_game_dir(&instance.id))
                .and_then(|game_dir| game_file::list(&game_dir, kind).ok())
                .unwrap_or_default()
                .into_iter()
                .map(|file| {
                    let written = written_at(&file);
                    Suggestion::described(file.name, written)
                })
                .collect()
        })
        .preserve_order()
}

pub(crate) fn log_command() -> Node {
    command(
        "log",
        GameFileKind::Log,
        "Read the game logs of an instance",
    )
    .alias("logs")
}

pub(crate) fn crash_command() -> Node {
    command(
        "crash",
        GameFileKind::CrashReport,
        "Read the crash reports of an instance",
    )
    .alias("crashes")
}

pub(crate) fn screenshot_command() -> Node {
    command(
        "screenshot",
        GameFileKind::Screenshot,
        "View and export the screenshots of an instance",
    )
    .alias("screenshots")
}

fn command(name: &str, kind: GameFileKind, help: &str) -> Node {
    let viewing = move |ctx: Ctx, file| {
        let instance = string(ctx, "instance");
        Action::GameFile(kind, GameFileAction::View { instance, file })
    };
    let exporting = move |ctx: Ctx, output| {
        let instance = string(ctx, "instance");
        let file = string(ctx, "file");
        Action::GameFile(
            kind,
            GameFileAction::Export {
                instance,
                file,
                output,
            },
        )
    };
    Command::literal(name)
        .help(help)
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List them, newest first")
                .then(instance_argument().executes(move |ctx| {
                    let instance = string(ctx, "instance");
                    Ok(Action::GameFile(kind, GameFileAction::List { instance }))
                })),
        )
        .then(
            Command::literal("view")
                .alias("show")
                .help("Show the newest, or the given one")
                .then(
                    instance_argument()
                        .executes(move |ctx| Ok(viewing(ctx, None)))
                        .then(
                            Command::arg("file", file_names(kind))
                                .help("File name")
                                .executes(move |ctx| Ok(viewing(ctx, Some(string(ctx, "file"))))),
                        ),
                ),
        )
        .then(
            Command::literal("export")
                .help("Copy one out of the instance")
                .then(
                    instance_argument().then(
                        Command::arg("file", file_names(kind))
                            .help("File name")
                            .executes(move |ctx| Ok(exporting(ctx, None)))
                            .then(
                                Command::arg("output", FilePath)
                                    .help("Optional file or directory to write to")
                                    .executes(move |ctx| {
                                        let output = PathBuf::from(string(ctx, "output"));
                                        Ok(exporting(ctx, Some(output)))
                                    }),
                            ),
                    ),
                ),
        )
}

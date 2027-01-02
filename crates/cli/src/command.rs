pub mod account;
pub mod action;
pub mod backup;
pub mod candidates;
pub mod clean;
pub mod client;
pub mod config_file;
pub mod confirm;
pub mod content;
pub mod execute;
pub mod game_file;
pub mod install;
pub mod instance;
pub mod java;
pub mod launch;
pub mod launch_flags;
pub mod launch_info;
pub mod listed;
pub mod loader_tag;
pub mod login;
pub mod manifest;
pub mod migrate_flags;
pub mod modpack;
pub mod open;
pub mod options;
pub mod other_launcher;
pub mod path_complete;
pub mod process;
pub mod registry;
pub mod server;
pub mod sync;
pub mod theme;
pub mod version_row;
pub mod world;

use std::io::{self, IsTerminal, Write};

use kiri_command::{
    Argument, Command, CommandManager, Context, Reader, Suggestion, UnterminatedQuote, Word,
    help_target,
};

use self::{
    action::{Action, KindFilter, LoaderKindArg},
    candidates::Candidates,
    launch_flags::{LaunchFlags, LaunchFlagsArg},
    listed::platform_name,
};
use crate::{theme::Theme, ui::format};

pub type Commands = CommandManager<Candidates, Action>;

pub(crate) type Node = Command<Candidates, Action>;
pub(crate) type Ctx<'a, 'b> = &'a Context<'b, Candidates, Action>;
pub(crate) type Words = Word<Candidates, Action>;

pub fn build() -> Commands {
    CommandManager::new(vec![
        versions(),
        loaders(),
        run(),
        launch(),
        process::ps_command(),
        process::stop_command(),
        instance::command(),
        world::command(),
        client::command(),
        backup::command(),
        content::mod_command(),
        content::plugin_command(),
        content::resource_pack_command(),
        content::shader_pack_command(),
        content::data_pack_command(),
        modpack::command(),
        sync::command(),
        manifest::command(),
        server::command(),
        options::command(),
        config_file::command(),
        game_file::log_command(),
        game_file::crash_command(),
        game_file::screenshot_command(),
        java::command(),
        clean::command(),
        account::command(),
        login::command(),
        theme::command(),
        help(),
        Command::literal("clear")
            .alias("cls")
            .help("Clear the screen")
            .executes(|_| Ok(Action::Clear)),
        Command::literal("exit")
            .alias("quit")
            .alias("q")
            .help("Leave the shell")
            .executes(|_| Ok(Action::Exit)),
    ])
}

pub const JSON_FLAG: &str = "--json";

pub fn mask_json_flags(input: &str) -> (bool, String) {
    let mut reader = Reader::new(input);
    let mut found = false;
    let mut masked = input.to_owned();
    loop {
        reader.skip_whitespace();
        if reader.is_at_end() {
            break;
        }

        let start = reader.cursor();
        if reader.read_token().is_err() {
            break;
        }

        let end = reader.cursor();
        if &input[start..end] == JSON_FLAG {
            masked.replace_range(start..end, "      ");
            found = true;
        }
    }

    (found, masked)
}

pub fn parse_line(
    commands: &Commands,
    candidates: &Candidates,
    input: &str,
) -> Result<(Action, bool), String> {
    let (json, masked) = mask_json_flags(input);
    let trimmed = masked.trim();
    let action = match help_target(trimmed) {
        Some("") => Ok(Action::Help(commands.overview_page())),
        Some(target) => commands.help_page(candidates, target).map(Action::Help),
        None => commands.execute(candidates, trimmed),
    }?;
    Ok((action, json))
}

pub fn parse(commands: &Commands, candidates: &Candidates, input: &str) -> Result<Action, String> {
    parse_line(commands, candidates, input).map(|(action, _)| action)
}

pub(crate) struct CommandInput;

impl<S: 'static, O: 'static> Argument<S, O> for CommandInput {
    type Value = String;
    type Error = std::convert::Infallible;

    fn parse(&self, reader: &mut Reader, _: &Context<'_, S, O>) -> Result<String, Self::Error> {
        Ok(reader.read_rest().to_string())
    }

    fn suggest(&self, typed: &str, ctx: &Context<'_, S, O>, out: &mut Vec<Suggestion>) {
        out.extend(ctx.commands().suggest(ctx.source, typed, typed.len()).items);
    }

    fn is_greedy(&self) -> bool {
        true
    }
}

pub(crate) struct FilePath;

impl Argument<Candidates, Action> for FilePath {
    type Value = String;
    type Error = UnterminatedQuote;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> Result<String, Self::Error> {
        reader.read_token()
    }

    fn suggest(&self, typed: &str, _: Ctx, out: &mut Vec<Suggestion>) {
        out.extend(path_complete::suggest_paths(typed));
    }

    fn preserve_order(&self) -> bool {
        true
    }
}

pub(crate) fn print_listing(rows: &[Vec<String>], empty: &str, theme: &Theme) -> io::Result<()> {
    let colored = io::stdout().is_terminal();
    let rendered = if rows.is_empty() {
        format!("{}\n", theme.style(colored).muted(empty))
    } else {
        format::table(rows, theme, colored)
    };
    let mut out = io::stdout().lock();
    out.write_all(rendered.as_bytes())?;
    out.flush()
}

pub(crate) fn instance_argument() -> Node {
    Command::arg("instance", instance_names()).help("Instance name")
}

pub(crate) fn string(ctx: Ctx, name: &str) -> String {
    ctx.get::<String>(name).clone()
}

pub(crate) fn game_versions() -> Words {
    Words::new()
        .suggests(|ctx| ctx.source.versions.iter().map(Suggestion::new).collect())
        .preserve_order()
}

pub(crate) fn instance_names() -> Words {
    Words::new().suggests(|ctx| {
        ctx.source
            .instances
            .iter()
            .map(|instance| {
                Suggestion::described(
                    &instance.name,
                    format!("{} · {}", instance.version, platform_name(instance)),
                )
            })
            .collect()
    })
}

pub(crate) fn account_names() -> Words {
    Words::new().suggests(|ctx| {
        ctx.source
            .accounts
            .iter()
            .map(|account| Suggestion::described(&account.name, account.kind))
            .collect()
    })
}

pub(crate) fn theme_names() -> Words {
    Words::new()
        .suggests(|ctx| {
            ctx.source
                .themes
                .iter()
                .map(|entry| Suggestion::described(&entry.name, entry.source.as_str()))
                .collect()
        })
        .preserve_order()
}

fn versions() -> Node {
    let filter = |name: &str, alias: &str, help: &str, kind: KindFilter| {
        Command::literal(name)
            .alias(alias)
            .help(help)
            .executes(move |_| Ok(Action::Versions(kind)))
    };
    Command::literal("versions")
        .alias("ver")
        .help("List available Minecraft versions")
        .executes(|_| Ok(Action::Versions(KindFilter::Release)))
        .then(filter(
            "release",
            "rel",
            "Only releases",
            KindFilter::Release,
        ))
        .then(filter(
            "snapshot",
            "snap",
            "Only snapshots",
            KindFilter::Snapshot,
        ))
        .then(
            Command::literal("all")
                .help("Every version")
                .executes(|_| Ok(Action::Versions(KindFilter::All))),
        )
}

fn loaders() -> Node {
    let kind = |name: &str, kind: LoaderKindArg| {
        Command::literal(name)
            .executes(move |_| {
                Ok(Action::Loaders {
                    kind,
                    version: None,
                })
            })
            .then(
                Command::arg("version", game_versions())
                    .help("Minecraft version")
                    .executes(move |ctx| {
                        Ok(Action::Loaders {
                            kind,
                            version: Some(string(ctx, "version")),
                        })
                    }),
            )
    };
    Command::literal("loaders")
        .help("List available mod loader versions for a Minecraft version")
        .then(kind("fabric", LoaderKindArg::Fabric))
        .then(kind("forge", LoaderKindArg::Forge))
        .then(kind("quilt", LoaderKindArg::Quilt))
        .then(kind("neoforge", LoaderKindArg::NeoForge).alias("neo"))
        .then(kind("paper", LoaderKindArg::Paper))
}

fn run() -> Node {
    let running = |ctx: Ctx, flags: LaunchFlags| {
        Ok(Action::Run {
            version: Some(string(ctx, "version")),
            flags,
        })
    };
    Command::literal("run")
        .alias("r")
        .help("Launch a version, creating an instance named after it if there is none")
        .executes(|_| {
            Ok(Action::Run {
                version: None,
                flags: LaunchFlags::default(),
            })
        })
        .then(
            Command::arg("version", game_versions())
                .help("Minecraft version")
                .executes(move |ctx| running(ctx, LaunchFlags::default()))
                .then(
                    Command::arg("flags", LaunchFlagsArg)
                        .help("Launch flags (--client, --headless, --time-limit, ...)")
                        .executes(move |ctx| running(ctx, ctx.get::<LaunchFlags>("flags").clone())),
                ),
        )
}

fn launch() -> Node {
    let launching = |ctx: Ctx, flags: LaunchFlags| {
        Ok(Action::Launch {
            instance: string(ctx, "instance"),
            flags,
        })
    };
    Command::literal("launch")
        .alias("play")
        .help("Launch an instance")
        .then(
            Command::arg("instance", instance_names())
                .help("Instance to launch")
                .executes(move |ctx| launching(ctx, LaunchFlags::default()))
                .then(
                    Command::arg("flags", LaunchFlagsArg)
                        .help("Launch flags (--client, --headless, --time-limit, ...)")
                        .executes(move |ctx| {
                            launching(ctx, ctx.get::<LaunchFlags>("flags").clone())
                        }),
                ),
        )
}

fn help() -> Node {
    Command::literal("help")
        .alias("?")
        .help("Show the help of a command")
        .executes(|ctx| Ok(Action::Help(ctx.commands().overview_page())))
        .then(
            Command::arg("command", CommandInput)
                .help("Command to explain")
                .executes(|ctx| {
                    ctx.commands()
                        .help_page(ctx.source, ctx.get::<String>("command"))
                        .map(Action::Help)
                }),
        )
}

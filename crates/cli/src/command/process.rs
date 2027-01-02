use anyhow::{Result, bail};
use kiri_command::{Argument, Command, Reader, Suggestion};
use kiri_core::{
    game_file::GameFileKind,
    registry::instance::InstanceRegistry,
    running::{self, RunningInstance, StartedProcess, StopOutcome},
    time::{iso8601_utc, unix_seconds},
};
use kiri_meta::side::Side;
use kiri_registry::nameable::compare_names;
use serde::Serialize;
use tokio::task::JoinSet;

use crate::{
    command::{
        Ctx, Node, Words,
        action::{Action, StopAction},
        candidates::Candidates,
        instance_argument,
        launch::EXIT_PATIENCE,
        print_listing,
        registry::find,
        string,
    },
    context::Context,
    theme::Style,
    ui::{
        error_message::describe,
        format,
        json::{self, path_string},
    },
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct StopFlags {
    client: Option<String>,
    all: bool,
    force: bool,
}

struct StopFlagsArg;

const STOP_FLAGS: [(&str, &str); 3] = [
    ("--client", "Stop only this isolated client"),
    ("--all", "Stop every running process of the instance"),
    (
        "--force",
        "Kill immediately without waiting for a clean exit",
    ),
];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RunningJson<'a> {
    id: &'a str,
    instance: &'a str,
    side: Side,
    #[serde(skip_serializing_if = "Option::is_none")]
    client: Option<&'a str>,
    pid: u32,
    process: StartedProcess,
    background: bool,
    started_at: String,
    uptime_seconds: u64,
    game_directory: String,
    log_file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_log: Option<String>,
}

#[derive(Serialize)]
struct StoppedJson<'a> {
    id: &'a str,
    instance: &'a str,
    side: Side,
    #[serde(skip_serializing_if = "Option::is_none")]
    client: Option<&'a str>,
    pid: u32,
    forced: bool,
}

#[derive(Serialize)]
struct StopResultJson<'a> {
    stopped: Vec<StoppedJson<'a>>,
}

pub fn execute_ps(context: &Context, instance: Option<String>) -> Result<()> {
    let paths = context.paths();
    let mut runs = running::list(paths)?;
    if let Some(name) = instance {
        let instances = InstanceRegistry::load(paths)?;
        let stored = find(&instances, &name)?;
        runs.retain(|run| run.instance_id == stored.id);
    }

    let now = unix_seconds();
    if context.is_json() {
        let items: Vec<RunningJson<'_>> = runs
            .iter()
            .map(|run| RunningJson {
                id: run.id.as_str(),
                instance: &run.instance,
                side: run.side,
                client: run.client.as_deref(),
                pid: run.pid,
                process: run.process,
                background: run.background,
                started_at: iso8601_utc(run.started_at),
                uptime_seconds: now.saturating_sub(run.started_at),
                game_directory: path_string(&run.game_directory),
                log_file: path_string(
                    &run.game_directory
                        .join(GameFileKind::Log.directory())
                        .join("latest.log"),
                ),
                output_log: run.output_log.as_deref().map(path_string),
            })
            .collect();
        return json::print(&items);
    }

    let theme = context.theme().current();
    let rows: Vec<Vec<String>> = runs
        .iter()
        .map(|run| {
            let mode = if run.background {
                "background"
            } else {
                "foreground"
            };
            let uptime = now.saturating_sub(run.started_at);
            vec![
                run.instance.clone(),
                kind_label(run),
                format!("pid {}", run.pid),
                mode.to_owned(),
                format::duration(uptime),
            ]
        })
        .collect();
    print_listing(&rows, "no running instances", &theme)?;
    Ok(())
}

pub async fn execute_stop(context: &Context, action: StopAction) -> Result<()> {
    let paths = context.paths();
    let runs = running::list(paths)?;
    let theme = context.theme().current();
    let targets = resolve_targets(paths, runs, &action)?;
    if targets.is_empty() {
        if context.is_json() {
            return json::print(&StopResultJson {
                stopped: Vec::new(),
            });
        }

        let style = Style::stdout(&theme);
        println!("{}", style.muted("no running instances"));
        return Ok(());
    }

    let mut stopping: JoinSet<(usize, kiri_core::Result<StopOutcome>)> = JoinSet::new();
    for (index, run) in targets.into_iter().enumerate() {
        let paths = paths.clone();
        let force = action.force;
        stopping.spawn(async move {
            let stopped = running::stop(&paths, &run, force, EXIT_PATIENCE).await;
            (index, stopped)
        });
    }

    let mut results = stopping.join_all().await;
    results.sort_unstable_by_key(|(index, _)| *index);
    let mut outcomes = Vec::with_capacity(results.len());
    let mut failures = Vec::new();
    for (_, stopped) in results {
        match stopped {
            Ok(outcome) => outcomes.push(outcome),
            Err(error) => failures.push(describe(&error.into())),
        }
    }

    print_stopped(context, &outcomes)?;
    if !failures.is_empty() {
        bail!(failures.join("\n"));
    }

    Ok(())
}

fn print_stopped(context: &Context, outcomes: &[StopOutcome]) -> Result<()> {
    if context.is_json() {
        let stopped: Vec<StoppedJson<'_>> = outcomes
            .iter()
            .map(|outcome| StoppedJson {
                id: outcome.run.id.as_str(),
                instance: &outcome.run.instance,
                side: outcome.run.side,
                client: outcome.run.client.as_deref(),
                pid: outcome.run.pid,
                forced: outcome.forced,
            })
            .collect();
        return json::print(&StopResultJson { stopped });
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    for outcome in outcomes {
        let verb = if outcome.forced {
            style.warning("killed")
        } else {
            style.info("stopped")
        };
        let target = match &outcome.run.client {
            Some(client) => format!(
                "{} {}",
                style.accent(&outcome.run.instance),
                style.muted(&format!("(client {client})"))
            ),
            None => style.accent(&outcome.run.instance),
        };
        println!(
            "{verb} {target} {}",
            style.muted(&format!("(pid {})", outcome.run.pid)),
        );
    }

    Ok(())
}

fn resolve_targets(
    paths: &kiri_core::paths::Paths,
    runs: Vec<RunningInstance>,
    action: &StopAction,
) -> Result<Vec<RunningInstance>> {
    let Some(name) = &action.instance else {
        return Ok(runs);
    };

    let instances = InstanceRegistry::load(paths)?;
    let stored = find(&instances, name)?;
    let mut matching: Vec<RunningInstance> = runs
        .into_iter()
        .filter(|run| run.instance_id == stored.id)
        .collect();

    if let Some(client) = &action.client {
        matching.retain(|run| run.client.as_deref() == Some(client.as_str()));
        if matching.is_empty() {
            bail!("client {client} of instance {} is not running", stored.name);
        }

        return Ok(matching);
    }

    if action.all {
        if matching.is_empty() {
            bail!("instance {} is not running", stored.name);
        }

        return Ok(matching);
    }

    match matching.len() {
        0 => bail!("instance {} is not running", stored.name),
        1 => Ok(matching),
        count => bail!(
            "instance {} has {count} running processes ({}); pass --client <name> or --all",
            stored.name,
            describe_matches(&matching)
        ),
    }
}

fn describe_matches(runs: &[RunningInstance]) -> String {
    runs.iter()
        .map(|run| match &run.client {
            Some(client) => format!("client {client} (pid {})", run.pid),
            None => format!("pid {}", run.pid),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn kind_label(run: &RunningInstance) -> String {
    if run.side.is_server() {
        "server".to_owned()
    } else if let Some(client) = &run.client {
        format!("client {client}")
    } else {
        "client".to_owned()
    }
}

fn running_instance_names() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        running::list(&ctx.source.paths)
            .unwrap_or_default()
            .into_iter()
            .map(|run| {
                let description = format!("{} · pid {}", kind_label(&run), run.pid);
                Suggestion::described(run.instance, description)
            })
            .collect()
    })
}

pub(crate) fn ps_command() -> Node {
    Command::literal("ps")
        .alias("running")
        .help("List running instances")
        .executes(|_| Ok(Action::Ps { instance: None }))
        .then(instance_argument().executes(|ctx| {
            Ok(Action::Ps {
                instance: Some(string(ctx, "instance")),
            })
        }))
}

pub(crate) fn stop_command() -> Node {
    Command::literal("stop")
        .help("Stop a running instance")
        .then(
            Command::literal("--all")
                .help("Stop every running instance")
                .executes(|_| {
                    Ok(Action::Stop(StopAction {
                        instance: None,
                        client: None,
                        all: true,
                        force: false,
                    }))
                })
                .then(
                    Command::literal("--force")
                        .help("Kill immediately without waiting for a clean exit")
                        .executes(|_| {
                            Ok(Action::Stop(StopAction {
                                instance: None,
                                client: None,
                                all: true,
                                force: true,
                            }))
                        }),
                ),
        )
        .then(
            Command::literal("--force")
                .help("Kill immediately without waiting for a clean exit")
                .then(
                    Command::literal("--all")
                        .help("Stop every running instance")
                        .executes(|_| {
                            Ok(Action::Stop(StopAction {
                                instance: None,
                                client: None,
                                all: true,
                                force: true,
                            }))
                        }),
                ),
        )
        .then(
            Command::arg("instance", running_instance_names())
                .help("Instance name")
                .executes(|ctx| {
                    Ok(Action::Stop(StopAction {
                        instance: Some(string(ctx, "instance")),
                        client: None,
                        all: false,
                        force: false,
                    }))
                })
                .then(
                    Command::arg("flags", StopFlagsArg)
                        .help("Stop flags (--client, --all, --force)")
                        .executes(|ctx| {
                            let flags = ctx.get::<StopFlags>("flags");
                            Ok(Action::Stop(StopAction {
                                instance: Some(string(ctx, "instance")),
                                client: flags.client.clone(),
                                all: flags.all,
                                force: flags.force,
                            }))
                        }),
                ),
        )
}

impl Argument<Candidates, Action> for StopFlagsArg {
    type Value = StopFlags;
    type Error = String;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> Result<Self::Value, Self::Error> {
        let mut parsed = StopFlags::default();
        while {
            reader.skip_whitespace();
            !reader.is_at_end()
        } {
            let flag = reader.read_token().map_err(|error| error.to_string())?;
            match flag.as_str() {
                "--client" => {
                    if parsed.client.is_some() {
                        return Err("duplicate flag --client".to_owned());
                    }

                    reader.skip_whitespace();
                    if reader.is_at_end() {
                        return Err("expected a value for --client".to_owned());
                    }

                    let value = reader.read_token().map_err(|error| error.to_string())?;
                    if value.trim().is_empty() {
                        return Err("--client cannot be empty".to_owned());
                    }

                    parsed.client = Some(value);
                }
                "--all" => {
                    if parsed.all {
                        return Err("duplicate flag --all".to_owned());
                    }

                    parsed.all = true;
                }
                "--force" => {
                    if parsed.force {
                        return Err("duplicate flag --force".to_owned());
                    }

                    parsed.force = true;
                }
                other => return Err(format!("unknown stop flag: {other}")),
            }
        }

        if parsed.client.is_some() && parsed.all {
            return Err("--client and --all cannot be used together".to_owned());
        }

        Ok(parsed)
    }

    fn suggest(&self, typed: &str, ctx: Ctx, out: &mut Vec<Suggestion>) {
        let state = scan_stop_flags(typed);
        if state.expecting_client {
            let name = ctx.try_get::<String>("instance");
            let instance_id = name
                .and_then(|name| ctx.source.instance(name))
                .map(|instance| &instance.id);
            let clients = running::list(&ctx.source.paths)
                .unwrap_or_default()
                .into_iter()
                .filter(|run| match (instance_id, name) {
                    (Some(id), _) => run.instance_id == *id,
                    (None, Some(name)) => compare_names(&run.instance, name).is_eq(),
                    (None, None) => false,
                })
                .filter_map(|run| {
                    let client = run.client?;
                    Some(Suggestion::described(client, format!("pid {}", run.pid)))
                });
            out.extend(clients);
            return;
        }

        for (flag, description) in STOP_FLAGS {
            let allowed = match flag {
                "--client" => !state.client && !state.all,
                "--all" => !state.all && !state.client,
                "--force" => !state.force,
                _ => false,
            };
            if allowed {
                out.push(Suggestion::described(flag, description));
            }
        }
    }

    fn is_greedy(&self) -> bool {
        true
    }
}

struct StopScanState {
    expecting_client: bool,
    client: bool,
    all: bool,
    force: bool,
}

fn scan_stop_flags(typed: &str) -> StopScanState {
    let trailing_space = typed.ends_with(|ch: char| ch.is_whitespace());
    let mut reader = Reader::at(typed, 0);
    let mut tokens = Vec::new();
    while {
        reader.skip_whitespace();
        !reader.is_at_end()
    } {
        let token = match reader.read_token() {
            Ok(token) => token,
            Err(_) => reader.read_rest().to_owned(),
        };
        tokens.push(token);
    }

    let complete = if trailing_space || tokens.is_empty() {
        tokens.as_slice()
    } else {
        &tokens[..tokens.len() - 1]
    };

    let mut state = StopScanState {
        expecting_client: false,
        client: false,
        all: false,
        force: false,
    };
    let mut index = 0;
    while index < complete.len() {
        match complete[index].as_str() {
            "--client" => {
                state.client = true;
                if index + 1 >= complete.len() {
                    state.expecting_client = true;
                    return state;
                }

                index += 2;
            }
            "--all" => {
                state.all = true;
                index += 1;
            }
            "--force" => {
                state.force = true;
                index += 1;
            }
            _ => {
                index += 1;
            }
        }
    }

    state
}

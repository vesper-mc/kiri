use std::{path::PathBuf, time::Duration};

use kiri_command::{Argument, Reader, Suggestion};
use kiri_core::{
    client,
    instance::{QuickPlay, Resolution},
    launch::{LaunchOptions, ResolutionOverride, headless::HeadlessMode},
};

use crate::command::{
    Ctx, action::Action, candidates::Candidates, instance::parse_env_entry, path_complete,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchFlags {
    pub dry_run: bool,
    pub offline: bool,
    pub background: bool,
    pub player: Option<String>,
    pub client: Option<String>,
    pub time_limit: Option<Duration>,
    pub options: LaunchOptions,
}

pub struct LaunchFlagsArg;

impl LaunchFlags {
    pub fn reserves_stdout(&self, json: bool) -> bool {
        json || self.has_console()
    }

    pub fn has_console(&self) -> bool {
        cfg!(unix) && self.options.headless.is_some() && !self.dry_run && !self.background
    }

    pub fn for_clients_only(&self) -> Option<&'static str> {
        let options = &self.options;
        [
            ("--player", self.player.is_some()),
            ("--client", self.client.is_some()),
            ("--headless", options.headless.is_some()),
            ("--demo", options.demo.is_some()),
            ("--resolution", options.resolution.is_some()),
            (
                "--singleplayer, --multiplayer or --realms",
                options.quick_play.is_some(),
            ),
            ("--quick-play-path", options.quick_play_path.is_some()),
        ]
        .into_iter()
        .find_map(|(flag, is_used)| is_used.then_some(flag))
    }
}

const HEADLESS_MODES: [(&str, HeadlessMode, &str); 2] = [
    (
        "full-rate",
        HeadlessMode::FullRate,
        "Run frames between ticks like a visible game does, without drawing them",
    ),
    (
        "offscreen",
        HeadlessMode::Offscreen,
        "Render without a window, for screenshots and mods that need it",
    ),
];
const FLAGS: [(&str, &str); 16] = [
    ("--dry-run", "Print the full command instead of running it"),
    (
        "--offline",
        "Launch using local files without network access",
    ),
    (
        "--background",
        "Run in the background without attaching to the terminal",
    ),
    (
        "--headless",
        "Run without a window, sound or rendering, controlled by commands (26.3 and newer)",
    ),
    ("--player", "Play offline under this name"),
    (
        "--client",
        "Play offline under this name, with a game directory and log of its own",
    ),
    (
        "--time-limit",
        "Stop the game after a time such as 90s, 10m or 1h (exit code 124)",
    ),
    ("--jvm-arg", "Add a JVM argument (repeatable)"),
    (
        "--env",
        "Set an environment variable, KEY=VALUE (repeatable)",
    ),
    ("--demo", "Launch in demo mode"),
    ("--no-demo", "Disable demo mode"),
    ("--resolution", "Window size (<width> <height> or auto)"),
    ("--singleplayer", "Open a singleplayer world"),
    ("--multiplayer", "Connect to a multiplayer server"),
    ("--realms", "Join a Realm by ID"),
    ("--quick-play-path", "Path for the Quick Play history JSON"),
];

impl Argument<Candidates, Action> for LaunchFlagsArg {
    type Value = LaunchFlags;
    type Error = String;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> Result<Self::Value, Self::Error> {
        let mut parsed = LaunchFlags::default();
        while {
            reader.skip_whitespace();
            !reader.is_at_end()
        } {
            let flag = reader.read_token().map_err(|error| error.to_string())?;
            match flag.as_str() {
                "--dry-run" => {
                    if parsed.dry_run {
                        return Err("duplicate flag --dry-run".to_owned());
                    }

                    parsed.dry_run = true;
                }
                "--offline" => {
                    if parsed.offline {
                        return Err("duplicate flag --offline".to_owned());
                    }

                    parsed.offline = true;
                }
                "--background" => {
                    if parsed.background {
                        return Err("duplicate flag --background".to_owned());
                    }

                    parsed.background = true;
                }
                "--headless" => {
                    if parsed.options.headless.is_some() {
                        return Err("duplicate flag --headless".to_owned());
                    }

                    parsed.options.headless = Some(read_headless_mode(reader));
                }
                "--player" => {
                    if parsed.player.is_some() {
                        return Err("duplicate flag --player".to_owned());
                    }

                    parsed.player = Some(read_non_empty(reader, "--player")?);
                }
                "--client" => {
                    if parsed.client.is_some() {
                        return Err("duplicate flag --client".to_owned());
                    }

                    parsed.client = Some(read_non_empty(reader, "--client")?);
                }
                "--time-limit" => {
                    if parsed.time_limit.is_some() {
                        return Err("duplicate flag --time-limit".to_owned());
                    }

                    let limit = read_value(reader, "--time-limit")?;
                    parsed.time_limit = Some(parse_time_limit(&limit)?);
                }
                "--jvm-arg" => {
                    let argument = read_non_empty(reader, "--jvm-arg")?;
                    parsed.options.jvm_args.push(argument);
                }
                "--env" => {
                    let (key, value) = parse_env_entry(&read_value(reader, "--env")?)?;
                    parsed.options.env.insert(key, value);
                }
                "--demo" => {
                    set_demo(&mut parsed.options, true)?;
                }
                "--no-demo" => {
                    set_demo(&mut parsed.options, false)?;
                }
                "--resolution" => {
                    if parsed.options.resolution.is_some() {
                        return Err("duplicate flag --resolution".to_owned());
                    }

                    let first = read_value(reader, "--resolution")?;
                    if first.eq_ignore_ascii_case("auto") {
                        parsed.options.resolution = Some(ResolutionOverride::Auto);
                    } else {
                        let width = parse_dimension(&first, "width")?;
                        let second = read_value(reader, "--resolution height")?;
                        let height = parse_dimension(&second, "height")?;
                        parsed.options.resolution =
                            Some(ResolutionOverride::Custom(Resolution { width, height }));
                    }
                }
                "--singleplayer" => {
                    let target = read_non_empty(reader, "--singleplayer")?;
                    set_quick_play(&mut parsed.options, QuickPlay::Singleplayer(target))?;
                }
                "--multiplayer" => {
                    let target = read_non_empty(reader, "--multiplayer")?;
                    set_quick_play(&mut parsed.options, QuickPlay::Multiplayer(target))?;
                }
                "--realms" => {
                    let target = read_non_empty(reader, "--realms")?;
                    set_quick_play(&mut parsed.options, QuickPlay::Realms(target))?;
                }
                "--quick-play-path" => {
                    if parsed.options.quick_play_path.is_some() {
                        return Err("duplicate flag --quick-play-path".to_owned());
                    }

                    let path = read_non_empty(reader, "--quick-play-path")?;
                    parsed.options.quick_play_path = Some(PathBuf::from(path));
                }
                other => return Err(format!("unknown launch flag: {other}")),
            }
        }

        if parsed.client.is_some() && parsed.player.is_some() {
            return Err("--client and --player cannot be used together".to_owned());
        }

        if parsed.background && parsed.time_limit.is_some() {
            return Err("--background and --time-limit cannot be used together".to_owned());
        }

        Ok(parsed)
    }

    fn suggest(&self, typed: &str, ctx: Ctx, out: &mut Vec<Suggestion>) {
        let state = scan_state(typed);
        match state.expecting {
            Expecting::Flag => suggest_flags(&state, out),
            Expecting::Client => {
                let clients = ctx
                    .try_get::<String>("instance")
                    .and_then(|name| ctx.source.instance(name))
                    .and_then(|instance| client::list(&ctx.source.paths, &instance.id).ok())
                    .unwrap_or_default();
                out.extend(clients.into_iter().map(Suggestion::new));
            }
            Expecting::HeadlessMode => {
                out.extend(
                    HEADLESS_MODES
                        .into_iter()
                        .map(|(name, _, description)| Suggestion::described(name, description)),
                );
                suggest_flags(&state, out);
            }
            Expecting::ResolutionFirst => {
                out.push(Suggestion::described(
                    "auto",
                    "Use Minecraft's default window size",
                ));
            }
            Expecting::QuickPlayPath => {
                out.extend(path_complete::suggest_paths(state.current_token));
            }
            Expecting::Value => {}
        }
    }

    fn is_greedy(&self) -> bool {
        true
    }
}

fn suggest_flags(state: &ScanState<'_>, out: &mut Vec<Suggestion>) {
    out.extend(
        FLAGS
            .into_iter()
            .filter(|(name, _)| state.can_suggest(name))
            .map(|(name, description)| Suggestion::described(name, description)),
    );
}

fn read_headless_mode(reader: &mut Reader) -> HeadlessMode {
    let start = reader.cursor();
    reader.skip_whitespace();
    headless_mode(reader.read_word()).unwrap_or_else(|| {
        reader.set_cursor(start);
        HeadlessMode::WithoutRendering
    })
}

fn headless_mode(word: &str) -> Option<HeadlessMode> {
    HEADLESS_MODES
        .into_iter()
        .find(|(name, ..)| *name == word)
        .map(|(_, mode, _)| mode)
}

fn set_demo(options: &mut LaunchOptions, demo: bool) -> Result<(), String> {
    if let Some(existing) = options.demo {
        return Err(if existing == demo {
            format!(
                "duplicate flag {}",
                if demo { "--demo" } else { "--no-demo" }
            )
        } else {
            "--demo and --no-demo cannot be used together".to_owned()
        });
    }

    options.demo = Some(demo);
    Ok(())
}

fn set_quick_play(options: &mut LaunchOptions, target: QuickPlay) -> Result<(), String> {
    if options.quick_play.is_some() {
        return Err(
            "--singleplayer, --multiplayer, and --realms cannot be used together".to_owned(),
        );
    }

    options.quick_play = Some(target);
    Ok(())
}

fn read_value(reader: &mut Reader, label: &str) -> Result<String, String> {
    reader.skip_whitespace();
    if reader.is_at_end() {
        return Err(format!("expected a value for {label}"));
    }

    reader.read_token().map_err(|error| error.to_string())
}

fn read_non_empty(reader: &mut Reader, label: &str) -> Result<String, String> {
    let value = read_value(reader, label)?;
    if value.trim().is_empty() {
        return Err(format!("{label} cannot be empty"));
    }

    Ok(value)
}

fn parse_dimension(raw: &str, name: &str) -> Result<u32, String> {
    let value: u32 = raw
        .parse()
        .map_err(|_| format!("invalid {name} '{raw}': expected a positive integer"))?;
    if value == 0 {
        return Err(format!("invalid {name} '0': must be greater than zero"));
    }

    Ok(value)
}

fn parse_time_limit(raw: &str) -> Result<Duration, String> {
    let seconds_per_unit = match raw.chars().last() {
        Some('s') => Some(1),
        Some('m') => Some(60),
        Some('h') => Some(60 * 60),
        _ => None,
    };
    seconds_per_unit
        .and_then(|unit| {
            raw[..raw.len() - 1]
                .parse::<u64>()
                .ok()?
                .checked_mul(unit)
                .filter(|seconds| *seconds > 0)
        })
        .map(Duration::from_secs)
        .ok_or_else(|| {
            format!("invalid time limit '{raw}': expected a time such as 90s, 10m or 1h")
        })
}

#[derive(Clone, Copy)]
enum Expecting {
    Flag,
    Client,
    HeadlessMode,
    ResolutionFirst,
    QuickPlayPath,
    Value,
}

struct ScanState<'a> {
    expecting: Expecting,
    current_token: &'a str,
    dry_run: bool,
    offline: bool,
    background: bool,
    headless: bool,
    player: bool,
    time_limit: bool,
    demo: bool,
    resolution: bool,
    quick_play: bool,
    quick_play_path: bool,
}

impl ScanState<'_> {
    fn can_suggest(&self, flag: &str) -> bool {
        match flag {
            "--dry-run" => !self.dry_run,
            "--offline" => !self.offline,
            "--background" => !self.background && !self.time_limit,
            "--headless" => !self.headless,
            "--player" | "--client" => !self.player,
            "--time-limit" => !self.time_limit && !self.background,
            "--jvm-arg" | "--env" => true,
            "--demo" | "--no-demo" => !self.demo,
            "--resolution" => !self.resolution,
            "--singleplayer" | "--multiplayer" | "--realms" => !self.quick_play,
            "--quick-play-path" => !self.quick_play_path,
            _ => false,
        }
    }
}

fn scan_state(typed: &str) -> ScanState<'_> {
    let trailing_space = typed.ends_with(|ch: char| ch.is_whitespace());
    let mut reader = Reader::at(typed, 0);
    let mut tokens = Vec::new();
    while {
        reader.skip_whitespace();
        !reader.is_at_end()
    } {
        let start = reader.cursor();
        let text = match reader.read_token() {
            Ok(token) => token,
            Err(_) => reader.read_rest().to_owned(),
        };
        tokens.push((text, &typed[start..reader.cursor()]));
    }

    let (complete, current_token) = if trailing_space || tokens.is_empty() {
        (tokens.as_slice(), "")
    } else {
        let last = tokens.last().map_or("", |(_, raw)| *raw);
        (&tokens[..tokens.len() - 1], last)
    };

    let mut state = ScanState {
        expecting: Expecting::Flag,
        current_token,
        dry_run: false,
        offline: false,
        background: false,
        headless: false,
        player: false,
        time_limit: false,
        demo: false,
        resolution: false,
        quick_play: false,
        quick_play_path: false,
    };

    let mut index = 0;
    while index < complete.len() {
        match complete[index].0.as_str() {
            "--dry-run" => {
                state.dry_run = true;
                index += 1;
            }
            "--offline" => {
                state.offline = true;
                index += 1;
            }
            "--background" => {
                state.background = true;
                index += 1;
            }
            "--headless" => {
                state.headless = true;
                if index + 1 >= complete.len() {
                    state.expecting = Expecting::HeadlessMode;
                    return state;
                }

                index += if headless_mode(&complete[index + 1].0).is_some() {
                    2
                } else {
                    1
                };
            }
            "--player" | "--client" | "--time-limit" | "--jvm-arg" | "--env" => {
                state.player |= matches!(complete[index].0.as_str(), "--player" | "--client");
                state.time_limit |= complete[index].0 == "--time-limit";
                if index + 1 >= complete.len() {
                    state.expecting = if complete[index].0 == "--client" {
                        Expecting::Client
                    } else {
                        Expecting::Value
                    };
                    return state;
                }

                index += 2;
            }
            "--demo" | "--no-demo" => {
                state.demo = true;
                index += 1;
            }
            "--resolution" => {
                state.resolution = true;
                if index + 1 >= complete.len() {
                    state.expecting = Expecting::ResolutionFirst;
                    return state;
                }

                if complete[index + 1].0.eq_ignore_ascii_case("auto") {
                    index += 2;
                } else if index + 2 >= complete.len() {
                    state.expecting = Expecting::Value;
                    return state;
                } else {
                    index += 3;
                }
            }
            "--singleplayer" | "--multiplayer" | "--realms" => {
                state.quick_play = true;
                if index + 1 >= complete.len() {
                    state.expecting = Expecting::Value;
                    return state;
                }

                index += 2;
            }
            "--quick-play-path" => {
                state.quick_play_path = true;
                if index + 1 >= complete.len() {
                    state.expecting = Expecting::QuickPlayPath;
                    return state;
                }

                index += 2;
            }
            _ => {
                index += 1;
            }
        }
    }

    state
}

use std::path::PathBuf;

use kiri_command::{Argument, Reader, Suggestion};
use kiri_core::{
    instance::{QuickPlay, Resolution},
    launch::{LaunchOptions, ResolutionOverride},
};

use crate::command::{Ctx, action::Action, candidates::Candidates, path_complete};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedLaunchFlags {
    pub dry_run: bool,
    pub offline: bool,
    pub options: LaunchOptions,
}

pub struct LaunchFlagsArg;

const FLAGS: [(&str, &str); 9] = [
    ("--dry-run", "Print the full command instead of running it"),
    (
        "--offline",
        "Launch using local files without network access",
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
    type Value = ParsedLaunchFlags;
    type Error = String;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> Result<Self::Value, Self::Error> {
        let mut parsed = ParsedLaunchFlags::default();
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
        Ok(parsed)
    }

    fn suggest(&self, typed: &str, _: Ctx, out: &mut Vec<Suggestion>) {
        let state = scan_state(typed);
        match state.expecting {
            Expecting::Flag => {
                for (name, description) in FLAGS {
                    if state.can_suggest(name) {
                        out.push(Suggestion::described(name, description));
                    }
                }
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

#[derive(Clone, Copy)]
enum Expecting {
    Flag,
    ResolutionFirst,
    QuickPlayPath,
    Value,
}

struct ScanState<'a> {
    expecting: Expecting,
    current_token: &'a str,
    dry_run: bool,
    offline: bool,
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

use kiri_command::{Argument, Reader, Suggestion};

use crate::command::{Ctx, action::Action, candidates::Candidates};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedMigrateFlags {
    pub to: Option<String>,
    pub dry_run: bool,
    pub backup: bool,
    pub remove_incompatible: bool,
}

pub struct MigrateFlagsArg;

const FLAGS: [(&str, &str); 4] = [
    ("--to", "Duplicate and migrate into a new instance"),
    (
        "--dry-run",
        "Show the compatibility report without making changes",
    ),
    ("--backup", "Back up worlds and config before migrating"),
    (
        "--remove-incompatible",
        "Remove incompatible mods instead of disabling them",
    ),
];

impl Argument<Candidates, Action> for MigrateFlagsArg {
    type Value = ParsedMigrateFlags;
    type Error = String;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> Result<Self::Value, Self::Error> {
        let mut parsed = ParsedMigrateFlags::default();
        while {
            reader.skip_whitespace();
            !reader.is_at_end()
        } {
            let flag = reader.read_token().map_err(|error| error.to_string())?;
            match flag.as_str() {
                "--to" => {
                    if parsed.to.is_some() {
                        return Err("duplicate flag --to".to_owned());
                    }

                    parsed.to = Some(read_non_empty(reader, "--to")?);
                }
                "--dry-run" => {
                    if parsed.dry_run {
                        return Err("duplicate flag --dry-run".to_owned());
                    }

                    parsed.dry_run = true;
                }
                "--backup" => {
                    if parsed.backup {
                        return Err("duplicate flag --backup".to_owned());
                    }

                    parsed.backup = true;
                }
                "--remove-incompatible" => {
                    if parsed.remove_incompatible {
                        return Err("duplicate flag --remove-incompatible".to_owned());
                    }

                    parsed.remove_incompatible = true;
                }
                other => return Err(format!("unknown migrate flag: {other}")),
            }
        }

        Ok(parsed)
    }

    fn suggest(&self, typed: &str, _: Ctx, out: &mut Vec<Suggestion>) {
        let state = scan_state(typed);
        if state.expecting_value {
            return;
        }

        for (name, description) in FLAGS {
            if state.can_suggest(name) {
                out.push(Suggestion::described(name, description));
            }
        }
    }

    fn is_greedy(&self) -> bool {
        true
    }
}

fn read_non_empty(reader: &mut Reader, label: &str) -> Result<String, String> {
    reader.skip_whitespace();
    if reader.is_at_end() {
        return Err(format!("expected a value for {label}"));
    }

    let value = reader.read_token().map_err(|error| error.to_string())?;
    if value.trim().is_empty() {
        return Err(format!("{label} cannot be empty"));
    }

    Ok(value)
}

struct ScanState {
    expecting_value: bool,
    to: bool,
    dry_run: bool,
    backup: bool,
    remove_incompatible: bool,
}

impl ScanState {
    fn can_suggest(&self, flag: &str) -> bool {
        match flag {
            "--to" => !self.to,
            "--dry-run" => !self.dry_run,
            "--backup" => !self.backup,
            "--remove-incompatible" => !self.remove_incompatible,
            _ => false,
        }
    }
}

fn scan_state(typed: &str) -> ScanState {
    let trailing_space = typed.ends_with(|ch: char| ch.is_whitespace());
    let mut reader = Reader::at(typed, 0);
    let mut tokens = Vec::new();
    while {
        reader.skip_whitespace();
        !reader.is_at_end()
    } {
        let text = match reader.read_token() {
            Ok(token) => token,
            Err(_) => reader.read_rest().to_owned(),
        };
        tokens.push(text);
    }

    let complete = if trailing_space || tokens.is_empty() {
        tokens.as_slice()
    } else {
        &tokens[..tokens.len() - 1]
    };

    let mut state = ScanState {
        expecting_value: false,
        to: false,
        dry_run: false,
        backup: false,
        remove_incompatible: false,
    };

    let mut index = 0;
    while index < complete.len() {
        match complete[index].as_str() {
            "--to" => {
                state.to = true;
                if index + 1 >= complete.len() {
                    state.expecting_value = true;
                    return state;
                }

                index += 2;
            }
            "--dry-run" => {
                state.dry_run = true;
                index += 1;
            }
            "--backup" => {
                state.backup = true;
                index += 1;
            }
            "--remove-incompatible" => {
                state.remove_incompatible = true;
                index += 1;
            }
            _ => {
                index += 1;
            }
        }
    }

    state
}

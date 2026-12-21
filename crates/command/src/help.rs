use std::fmt::{self, Write};

use crate::Command;
use crate::command::NodeType;

const INDENT: &str = "  ";
const GAP: &str = "  ";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpEntry {
    pub name: String,
    pub aliases: Vec<String>,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpPage {
    pub path: String,
    pub aliases: Vec<String>,
    pub description: Option<String>,
    pub unknown: Option<String>,
    pub usages: Vec<String>,
    pub commands: Vec<HelpEntry>,
    pub arguments: Vec<HelpEntry>,
    pub examples: Vec<String>,
    pub footer: Option<String>,
}

impl fmt::Display for HelpPage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut help = String::new();
        if let Some(unknown) = &self.unknown {
            let _ = writeln!(
                help,
                "Unknown \"{unknown}\", showing the help of {}.",
                self.path
            );
        }

        if !self.path.is_empty() {
            help.push_str(&self.path);
            if let Some(description) = &self.description {
                let _ = write!(help, " - {description}");
            }
        }

        if !self.aliases.is_empty() {
            let joined = self.aliases.join(", ");
            list(&mut help, "Aliases:", std::iter::once(joined.as_str()));
        }

        list(&mut help, "Usage:", self.usages.iter().map(String::as_str));
        list_entries(&mut help, "Commands:", &self.commands);
        list_entries(&mut help, "Arguments:", &self.arguments);
        list(
            &mut help,
            "Examples:",
            self.examples.iter().map(String::as_str),
        );
        if let Some(footer) = &self.footer {
            let _ = write!(help, "\n\n{footer}");
        }

        if self.path.is_empty() {
            formatter.write_str(help.trim_start())
        } else {
            formatter.write_str(&help)
        }
    }
}

pub(crate) fn page_of<S, O>(node: &Command<S, O>, path: &str, unknown: &str) -> HelpPage {
    let entries = |predicate: fn(&Command<S, O>) -> bool| -> Vec<HelpEntry> {
        node.children
            .iter()
            .filter(|child| predicate(child))
            .map(|child| HelpEntry {
                name: child.usage_text(),
                aliases: child.aliases().to_vec(),
                description: child.help.clone(),
            })
            .collect()
    };
    let commands = entries(|child| matches!(child.node_type, NodeType::Literal { .. }));
    let arguments = entries(|child| matches!(child.node_type, NodeType::Argument { .. }));
    let footer = (!commands.is_empty())
        .then(|| format!("Run \"{path} <command> --help\" for more about a command."));
    HelpPage {
        path: path.to_owned(),
        aliases: node.aliases().to_vec(),
        description: node.help.clone(),
        unknown: (!unknown.is_empty()).then(|| unknown.to_owned()),
        usages: usages(node, path),
        commands,
        arguments,
        examples: node.examples.clone(),
        footer,
    }
}

pub(crate) fn overview_page<S, O>(commands: &[Command<S, O>]) -> HelpPage {
    let entries = commands
        .iter()
        .map(|command| HelpEntry {
            name: command.usage_text(),
            aliases: command.aliases().to_vec(),
            description: command.help.clone(),
        })
        .collect();
    HelpPage {
        path: String::new(),
        aliases: Vec::new(),
        description: None,
        unknown: None,
        usages: Vec::new(),
        commands: entries,
        arguments: Vec::new(),
        examples: Vec::new(),
        footer: Some("Run \"<command> --help\" for more about a command.".to_owned()),
    }
}

fn list<'a>(help: &mut String, title: &str, lines: impl Iterator<Item = &'a str>) {
    let mut lines = lines.peekable();
    if lines.peek().is_none() {
        return;
    }

    let _ = write!(help, "\n{title}");
    for line in lines {
        let _ = write!(help, "\n{INDENT}{line}");
    }
}

fn entry_label(entry: &HelpEntry) -> String {
    if entry.aliases.is_empty() {
        entry.name.clone()
    } else {
        format!("{}, {}", entry.name, entry.aliases.join(", "))
    }
}

fn list_entries(help: &mut String, title: &str, entries: &[HelpEntry]) {
    if entries.is_empty() {
        return;
    }

    let labels: Vec<String> = entries.iter().map(entry_label).collect();
    let width = labels.iter().map(String::len).max().unwrap_or(0);
    let _ = write!(help, "\n{title}");
    for (entry, label) in entries.iter().zip(&labels) {
        match &entry.description {
            Some(description) => {
                let description = description.replace('\n', " ");
                let _ = write!(help, "\n{INDENT}{label:<width$}{GAP}{description}");
            }
            None => {
                let _ = write!(help, "\n{INDENT}{label}");
            }
        }
    }
}

fn usages<S, O>(node: &Command<S, O>, path: &str) -> Vec<String> {
    let optional = node.handler.is_some();
    let mut usages = Vec::new();
    if optional {
        usages.push(path.to_string());
    }

    for child in &node.children {
        let usage = smart_usage(child, optional, false);
        let bracketed = format!("[{}]", child.usage_text());
        let usage = match usage.strip_prefix(&bracketed) {
            Some(rest) => child.usage_text() + rest,
            None => usage,
        };
        usages.push(format!("{path} {usage}"));
    }

    usages
}

fn smart_usage<S, O>(node: &Command<S, O>, optional: bool, deep: bool) -> String {
    let own = if optional {
        format!("[{}]", node.usage_text())
    } else {
        node.usage_text()
    };
    let child_optional = node.handler.is_some();
    if deep {
        return own;
    }

    match node.children.as_slice() {
        [] => own,
        [child] => format!(
            "{own} {}",
            smart_usage(child, child_optional, child_optional)
        ),
        children => {
            let mut usages: Vec<String> = Vec::new();
            for child in children {
                let usage = smart_usage(child, child_optional, true);
                if !usages.contains(&usage) {
                    usages.push(usage);
                }
            }

            if let [usage] = usages.as_slice() {
                return if child_optional {
                    format!("{own} [{usage}]")
                } else {
                    format!("{own} {usage}")
                };
            }

            let (open, close) = if child_optional {
                ("[", "]")
            } else {
                ("(", ")")
            };
            let alternatives: Vec<String> = children.iter().map(Command::usage_text).collect();
            format!("{own} {open}{}{close}", alternatives.join("|"))
        }
    }
}

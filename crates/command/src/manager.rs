use std::collections::HashSet;

use crate::argument::TRAILING;
use crate::command::{Args, NodeType};
use crate::reader::{Reader, partial_token};
use crate::{Command, Completion, Context, ExpectedArg, HelpPage, Suggestion, help};

pub const HELP_FLAGS: [&str; 2] = ["--help", "-h"];

const FLAG_DESCRIPTION: &str = "Shows the help of what comes before.";
const ERROR_CONTEXT_CHARS: usize = 10;

pub struct CommandManager<S, O> {
    commands: Vec<Command<S, O>>,
}

struct Parsed<'n, S, O> {
    nodes: Vec<&'n Command<S, O>>,
    args: Args,
    cursor: usize,
    errors: Vec<(String, usize)>,
}

impl<S, O> Parsed<'_, S, O> {
    fn is_complete(&self, input: &str) -> bool {
        input[self.cursor..].trim().is_empty()
    }
}

struct Collected {
    typed_word: String,
    items: Vec<Suggestion>,
    expected: Vec<ExpectedArg>,
    preserve_order: bool,
}

pub fn help_target(input: &str) -> Option<&str> {
    let input = input.trim();
    HELP_FLAGS.iter().find_map(|flag| {
        if input == *flag {
            return Some("");
        }

        input
            .strip_suffix(flag)
            .filter(|before| before.ends_with(char::is_whitespace))
            .map(str::trim)
    })
}

impl<S, O> CommandManager<S, O> {
    pub fn new(commands: Vec<Command<S, O>>) -> Self {
        Self { commands }
    }

    pub fn execute(&self, source: &S, input: &str) -> Result<O, String> {
        let parsed = self.parse(source, input);
        if !parsed.is_complete(input) {
            let message = match parsed.errors.as_slice() {
                [(message, cursor)] => return Err(at(input, *cursor, message)),
                _ if parsed.nodes.is_empty() => "Unknown command",
                _ => "Incorrect argument for command",
            };
            return Err(at(input, parsed.cursor, message));
        }

        let Some(node) = parsed.nodes.last() else {
            return Err(at(input, input.len(), "Unknown command"));
        };
        let Some(handler) = &node.handler else {
            return Err(at(input, input.len(), "Incomplete command"));
        };
        handler(&Context {
            commands: self,
            args: parsed.args,
            source,
        })
    }

    pub fn help_page(&self, source: &S, target: &str) -> Result<HelpPage, String> {
        let parsed = self.parse(source, target);
        let Some(&node) = parsed.nodes.last() else {
            return Err(at(target, parsed.cursor, "Unknown command"));
        };
        let path = parsed
            .nodes
            .iter()
            .map(|node| node.usage_text())
            .collect::<Vec<_>>()
            .join(" ");
        Ok(help::page_of(node, &path, target[parsed.cursor..].trim()))
    }

    pub fn help(&self, source: &S, target: &str) -> Result<String, String> {
        self.help_page(source, target).map(|page| page.to_string())
    }

    pub fn overview_page(&self) -> HelpPage {
        help::overview_page(&self.commands)
    }

    pub fn overview(&self) -> String {
        self.overview_page().to_string()
    }

    pub fn suggest(&self, source: &S, input: &str, cursor: usize) -> Completion {
        let typed = &input[..cursor];
        let partial = partial_token(typed);
        let mut collected = Collected {
            typed_word: partial.text,
            items: Vec::new(),
            expected: Vec::new(),
            preserve_order: false,
        };
        self.suggest_children(source, typed, &self.commands, 0, Vec::new(), &mut collected);
        if collected.typed_word.starts_with('-') {
            collected.items.extend(
                HELP_FLAGS
                    .iter()
                    .map(|flag| Suggestion::described(*flag, FLAG_DESCRIPTION)),
            );
        }

        collected.finish(partial.start)
    }

    pub fn matched(&self, source: &S, input: &str) -> usize {
        input[..self.parse(source, input).cursor].trim_end().len()
    }

    fn parse(&self, source: &S, input: &str) -> Parsed<'_, S, O> {
        let parsed = Parsed {
            nodes: Vec::new(),
            args: Vec::new(),
            cursor: 0,
            errors: Vec::new(),
        };
        self.parse_children(source, input, &self.commands, parsed)
    }

    fn parse_children<'n>(
        &'n self,
        source: &S,
        input: &str,
        children: &'n [Command<S, O>],
        parsed: Parsed<'n, S, O>,
    ) -> Parsed<'n, S, O> {
        let mut reader = Reader::at(input, parsed.cursor);
        reader.skip_whitespace();
        if reader.is_at_end() {
            return parsed;
        }

        let start = reader.cursor();
        let word = reader.read_word();
        let mut best: Option<Parsed<S, O>> = None;
        let mut errors = Vec::new();

        for child in relevant(children, word) {
            let mut reader = Reader::at(input, start);
            let ctx = Context {
                commands: self,
                args: parsed.args.clone(),
                source,
            };
            let value = match &child.node_type {
                NodeType::Literal { .. } => {
                    reader.read_word();
                    Ok(None)
                }
                NodeType::Argument { name, argument } => argument
                    .parse(&mut reader, &ctx)
                    .map(|value| Some((*name, value))),
            };
            let value = value.and_then(|value| {
                if reader.is_at_separator() {
                    Ok(value)
                } else {
                    Err(TRAILING.to_string())
                }
            });
            let value = match value {
                Ok(value) => value,
                Err(message) => {
                    errors.push((message, reader.cursor()));
                    continue;
                }
            };
            let mut next = Parsed {
                nodes: parsed.nodes.clone(),
                args: ctx.args,
                cursor: reader.cursor(),
                errors: Vec::new(),
            };
            next.nodes.push(child);
            next.args.extend(value);
            let next = self.parse_children(source, input, &child.children, next);
            best = match best {
                Some(best) if !is_better(&next, &best, input) => Some(best),
                _ => Some(next),
            };
        }

        best.unwrap_or(Parsed {
            cursor: start,
            errors,
            ..parsed
        })
    }

    fn suggest_children(
        &self,
        source: &S,
        typed: &str,
        children: &[Command<S, O>],
        cursor: usize,
        args: Args,
        collected: &mut Collected,
    ) {
        let mut reader = Reader::at(typed, cursor);
        reader.skip_whitespace();
        let start = reader.cursor();
        let (word, _) = reader.scan_token();
        let after_word = reader.cursor();
        let is_last = reader.is_at_end();
        let ctx = Context {
            commands: self,
            args,
            source,
        };
        for child in children {
            match &child.node_type {
                NodeType::Literal { name, aliases } if is_last => {
                    let canonical = Suggestion {
                        text: name.clone(),
                        description: child.help.clone(),
                    };
                    let matches_canonical =
                        canonical.starts_with_ignore_case(&collected.typed_word);
                    collected.items.push(canonical);
                    if !collected.typed_word.is_empty() && !matches_canonical {
                        collected
                            .items
                            .extend(aliases.iter().map(|alias| Suggestion {
                                text: alias.clone(),
                                description: child.help.clone(),
                            }));
                    }
                }
                NodeType::Literal { .. } => {
                    if child.matches_literal(&word) {
                        let args = ctx.args.clone();
                        self.suggest_children(
                            source,
                            typed,
                            &child.children,
                            after_word,
                            args,
                            collected,
                        );
                    }
                }
                NodeType::Argument { name, argument } if is_last || argument.is_greedy() => {
                    let before = collected.items.len();
                    argument.suggest(
                        if argument.is_greedy() {
                            &typed[start..]
                        } else {
                            &word
                        },
                        &ctx,
                        &mut collected.items,
                    );
                    let contributed = collected.items[before..]
                        .iter()
                        .any(|item| item.starts_with_ignore_case(&collected.typed_word));
                    if contributed {
                        collected.preserve_order |= argument.preserve_order();
                    } else {
                        collected.expected.push(ExpectedArg {
                            label: format!("<{name}>"),
                            description: child.help.clone(),
                        });
                    }
                }
                NodeType::Argument { name, argument } => {
                    let mut reader = Reader::at(typed, start);
                    if let Ok(value) = argument.parse(&mut reader, &ctx)
                        && reader.is_at_separator()
                    {
                        let mut args = ctx.args.clone();
                        args.push((name, value));
                        self.suggest_children(
                            source,
                            typed,
                            &child.children,
                            reader.cursor(),
                            args,
                            collected,
                        );
                    }
                }
            }
        }
    }
}

impl Collected {
    fn finish(mut self, start: usize) -> Completion {
        let typed_word = &self.typed_word;
        self.items
            .retain(|item| item.starts_with_ignore_case(typed_word));
        if self.preserve_order {
            let mut seen = HashSet::new();
            self.items.retain(|item| seen.insert(item.text.clone()));
        } else {
            self.items.sort_by(|a, b| {
                a.text
                    .to_lowercase()
                    .cmp(&b.text.to_lowercase())
                    .then_with(|| a.text.cmp(&b.text))
            });
            self.items.dedup_by(|a, b| a.text == b.text);
        }

        Completion {
            start,
            items: self.items,
            expected: self.expected,
        }
    }
}

fn relevant<'n, S, O>(children: &'n [Command<S, O>], word: &str) -> Vec<&'n Command<S, O>> {
    let literal = children.iter().find(|child| child.matches_literal(word));
    match literal {
        Some(literal) => vec![literal],
        None => children
            .iter()
            .filter(|child| matches!(child.node_type, NodeType::Argument { .. }))
            .collect(),
    }
}

fn is_better<S, O>(next: &Parsed<S, O>, best: &Parsed<S, O>, input: &str) -> bool {
    match (next.is_complete(input), best.is_complete(input)) {
        (true, false) => true,
        (false, true) => false,
        _ => next.errors.len() < best.errors.len(),
    }
}

fn at(input: &str, cursor: usize, message: &str) -> String {
    let before = &input[..cursor];
    let start = before
        .char_indices()
        .rev()
        .nth(ERROR_CONTEXT_CHARS - 1)
        .map_or(0, |(index, _)| index);
    let ellipsis = if start > 0 { "..." } else { "" };
    format!(
        "{message} at position {}: {ellipsis}{}<--[HERE]",
        before.chars().count(),
        &before[start..]
    )
}

use std::error::Error;
use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub struct UnterminatedQuote;

impl fmt::Display for UnterminatedQuote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unterminated quote")
    }
}

impl Error for UnterminatedQuote {}

pub struct Reader<'a> {
    input: &'a str,
    cursor: usize,
}

pub(crate) struct PartialToken {
    pub start: usize,
    pub text: String,
}

impl<'a> Reader<'a> {
    pub fn new(input: &'a str) -> Self {
        Self::at(input, 0)
    }

    pub fn at(input: &'a str, cursor: usize) -> Self {
        Self { input, cursor }
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn set_cursor(&mut self, cursor: usize) {
        self.cursor = cursor;
    }

    pub fn remaining(&self) -> &'a str {
        &self.input[self.cursor..]
    }

    pub fn is_at_end(&self) -> bool {
        self.cursor == self.input.len()
    }

    pub fn is_at_separator(&self) -> bool {
        self.is_at_end() || self.remaining().starts_with(char::is_whitespace)
    }

    pub fn skip_whitespace(&mut self) {
        let remaining = self.remaining();
        self.cursor += remaining.len() - remaining.trim_start().len();
    }

    pub fn read_word(&mut self) -> &'a str {
        let remaining = self.remaining();
        let word = remaining
            .find(char::is_whitespace)
            .map_or(remaining, |end| &remaining[..end]);
        self.cursor += word.len();
        word
    }

    /// `'...'` and `"..."` group; `\` escapes outside quotes (not on Windows) and `\"` `\\` inside double quotes.
    pub fn read_token(&mut self) -> Result<String, UnterminatedQuote> {
        match self.scan_token() {
            (token, false) => Ok(token),
            (_, true) => Err(UnterminatedQuote),
        }
    }

    pub fn read_rest(&mut self) -> &'a str {
        let rest = self.remaining();
        self.cursor = self.input.len();
        rest
    }

    pub(crate) fn scan_token(&mut self) -> (String, bool) {
        let remaining = self.remaining();
        let mut token = String::new();
        let mut quote: Option<char> = None;
        let mut end = remaining.len();
        let mut chars = remaining.char_indices();
        while let Some((index, c)) = chars.next() {
            match quote {
                Some(open) if c == open => quote = None,
                Some('"') if c == '\\' => {
                    let mut ahead = chars.clone();
                    match ahead.next() {
                        Some((_, escaped @ ('"' | '\\'))) => {
                            token.push(escaped);
                            chars = ahead;
                        }
                        _ => token.push(c),
                    }
                }
                Some(_) => token.push(c),
                None if c.is_whitespace() => {
                    end = index;
                    break;
                }
                None if c == '\'' || c == '"' => quote = Some(c),
                None if c == '\\' && !cfg!(windows) => {
                    token.push(chars.next().map_or('\\', |(_, escaped)| escaped));
                }
                None => token.push(c),
            }
        }
        self.cursor += end;
        (token, quote.is_some())
    }
}

pub(crate) fn partial_token(typed: &str) -> PartialToken {
    let mut reader = Reader::new(typed);
    loop {
        reader.skip_whitespace();
        let start = reader.cursor();
        let (text, _) = reader.scan_token();
        if reader.is_at_end() {
            return PartialToken { start, text };
        }
    }
}

/// The inverse of reading one token per argument, for re-parsing `std::env::args`.
pub fn quote_argv(args: &[String]) -> String {
    let quoted: Vec<String> = args.iter().map(|arg| quote(arg)).collect();
    quoted.join(" ")
}

pub fn quote(arg: &str) -> String {
    let needs_quotes = arg.is_empty()
        || arg.contains(|c: char| c.is_whitespace() || c == '\'' || c == '"')
        || (!cfg!(windows) && arg.contains('\\'));
    if !needs_quotes {
        arg.to_string()
    } else if arg.contains('\'') {
        format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        format!("'{arg}'")
    }
}

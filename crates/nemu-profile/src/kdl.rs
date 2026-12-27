//! The part of KDL 2 that profiles use: nodes with values, properties and children, strings on
//! one line, whole numbers, `#true` and `#false`, comments, and `\` before the end of a line.
//!
//! A user's file can be anything. The `kdl` crate overflows the stack on some, which nothing can
//! catch, so this reads them itself: it never goes deeper than [`DEPTH`].

use crate::ProfileError;

/// A model, a component in it, a fact in that.
const DEPTH: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Number(u32),
    Text(String),
    Flag(bool),
}

#[derive(Debug)]
pub(crate) struct Node {
    pub name: String,
    pub line: u32,
    pub values: Vec<Value>,
    pub properties: Vec<(String, Value)>,
    pub children: Vec<Node>,
}

#[derive(Debug, PartialEq)]
enum Token {
    /// Without quotes: a name, a number or a text.
    Word(String),
    Value(Value),
    Equals,
    Open,
    Close,
    /// The end of a line, or `;`.
    End,
}

struct Reader<'a> {
    rest: &'a str,
    line: u32,
    /// The line of the last token.
    at: u32,
}

impl Reader<'_> {
    fn error(&self, reason: impl Into<String>) -> ProfileError {
        ProfileError { line: self.at, reason: reason.into() }
    }

    /// Go to the end of this many bytes, over the ends of lines in them.
    fn skip(&mut self, bytes: usize) {
        let (skipped, rest) = self.rest.split_at(bytes);
        self.line += skipped.matches('\n').count() as u32;
        self.rest = rest;
    }

    fn skip_line(&mut self) {
        self.skip(self.rest.find('\n').unwrap_or(self.rest.len()));
    }

    fn block_comment(&mut self) -> Result<(), ProfileError> {
        let start = self.error("this comment has no end");
        let mut depth = 0;
        loop {
            if self.rest.starts_with("/*") {
                depth += 1;
                self.skip(2);
            } else if self.rest.starts_with("*/") {
                depth -= 1;
                self.skip(2);
                if depth == 0 {
                    return Ok(());
                }
            } else {
                let next = self.rest.chars().next().ok_or_else(|| start.clone())?;
                self.skip(next.len_utf8());
            }
        }
    }

    fn string(&mut self) -> Result<Value, ProfileError> {
        let mut text = String::new();
        let mut chars = self.rest.char_indices().skip(1);
        while let Some((at, c)) = chars.next() {
            match c {
                '"' => {
                    self.skip(at + 1);
                    return Ok(Value::Text(text));
                }
                '\n' => break,
                '\\' => match chars.next() {
                    Some((_, c @ ('"' | '\\'))) => text.push(c),
                    _ => return Err(self.error("after `\\` in a text there can only be `\\` or `\"`")),
                },
                c => text.push(c),
            }
        }
        Err(self.error("this text has no `\"` at its end"))
    }

    /// The next token; `None` at the end of the file.
    fn token(&mut self) -> Result<Option<Token>, ProfileError> {
        loop {
            let Some(c) = self.rest.chars().next() else { return Ok(None) };
            self.at = self.line;
            let token = match c {
                '\n' | ';' => Token::End,
                ' ' | '\t' | '\r' | '\u{FEFF}' => {
                    self.skip(c.len_utf8());
                    continue;
                }
                '/' if self.rest.starts_with("//") => {
                    self.skip_line();
                    continue;
                }
                '/' if self.rest.starts_with("/*") => {
                    self.block_comment()?;
                    continue;
                }
                '\\' => {
                    self.skip(1);
                    let blank = self.rest.len() - self.rest.trim_start_matches([' ', '\t', '\r']).len();
                    self.skip(blank);
                    if !self.rest.starts_with('\n') && !self.rest.starts_with("//") {
                        return Err(self.error("after `\\` the line must end"));
                    }
                    self.skip_line();
                    self.skip(self.rest.len().min(1));
                    continue;
                }
                '{' => Token::Open,
                '}' => Token::Close,
                '=' => Token::Equals,
                '"' => return self.string().map(|v| Some(Token::Value(v))),
                _ => {
                    let end = |c: char| c.is_whitespace() || "{}()[]/\\\"=;".contains(c);
                    let word = &self.rest[..self.rest.find(end).unwrap_or(self.rest.len())];
                    let token = match word {
                        "" => return Err(self.error(format!("profiles do not use `{c}`"))),
                        "#true" => Token::Value(Value::Flag(true)),
                        "#false" => Token::Value(Value::Flag(false)),
                        _ if c == '#' => return Err(self.error(format!("`{}` is neither #true nor #false", short(word)))),
                        _ => Token::Word(word.into()),
                    };
                    self.skip(word.len());
                    return Ok(Some(token));
                }
            };
            self.skip(1);
            return Ok(Some(token));
        }
    }

    fn value(&self, word: &str) -> Result<Value, ProfileError> {
        if !word.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c)) {
            return Ok(Value::Text(word.into()));
        }
        let digits = word.replace('_', "");
        let number = match digits.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => digits.parse(),
        };
        let wrong = |_| self.error(format!("`{}` is not a whole number from 0 to 0xFFFFFFFF", short(word)));
        number.map(Value::Number).map_err(wrong)
    }

    /// The nodes up to the `}` of their parent, or to the end of the file.
    fn nodes(&mut self, depth: usize) -> Result<Vec<Node>, ProfileError> {
        let opened = self.at;
        let mut nodes = Vec::new();
        loop {
            let name = match self.token()? {
                Some(Token::End) => continue,
                Some(Token::Word(name)) => name,
                Some(Token::Close) if depth > 0 => return Ok(nodes),
                None if depth == 0 => return Ok(nodes),
                None => return Err(ProfileError { line: opened, reason: "this `{` has no `}`".into() }),
                Some(Token::Close) => return Err(self.error("this `}` has no `{`")),
                Some(_) => return Err(self.error("here a line must begin with a name")),
            };
            let mut node =
                Node { name, line: self.at, values: Vec::new(), properties: Vec::new(), children: Vec::new() };
            // a word that is a value, or the name of a property if a `=` follows
            let mut word: Option<String> = None;
            let more = loop {
                let token = self.token()?;
                if token == Some(Token::Equals) {
                    let name = word.take().ok_or_else(|| self.error("before `=` there must be a name"))?;
                    let value = match self.token()? {
                        Some(Token::Value(value)) => value,
                        Some(Token::Word(word)) => self.value(&word)?,
                        _ => return Err(self.error(format!("`{}=` has no value", short(&name)))),
                    };
                    node.properties.push((name, value));
                    continue;
                }
                if let Some(word) = word.take() {
                    node.values.push(self.value(&word)?);
                }
                match token {
                    Some(Token::Word(next)) => word = Some(next),
                    Some(Token::Value(value)) => node.values.push(value),
                    Some(Token::Open) if depth + 1 == DEPTH => {
                        return Err(self.error(format!("`{}` cannot have a block", short(&node.name))));
                    }
                    Some(Token::Open) => {
                        node.children = self.nodes(depth + 1)?;
                        break true;
                    }
                    Some(Token::Close) if depth == 0 => return Err(self.error("this `}` has no `{`")),
                    Some(Token::Close) => break false,
                    _ => break true,
                }
            };
            nodes.push(node);
            if !more {
                return Ok(nodes);
            }
        }
    }
}

/// What the file says, shortened for a message.
pub(crate) fn short(text: &str) -> String {
    match text.char_indices().nth(40) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

pub(crate) fn read(source: &str) -> Result<Vec<Node>, ProfileError> {
    Reader { rest: source, line: 1, at: 1 }.nodes(0)
}

//! Reads and writes JSON, which Hyprland, sway, PipeWire and waybar speak.

use std::borrow::Cow;
use std::fmt::{self, Display, Formatter, Write};

/// How many lists and objects may be inside each other. Reading one takes some of the stack.
const DEEPEST: usize = 500;

/// Text without escapes is borrowed from the input: that saves copying nearly all of it.
#[derive(Debug, Clone, PartialEq)]
pub enum Json<'a> {
    Null,
    Bool(bool),
    Number(f64),
    Text(Cow<'a, str>),
    List(Vec<Json<'a>>),
    Object(Vec<(Cow<'a, str>, Json<'a>)>),
}

impl<'a> Json<'a> {
    /// None for anything that isn't exactly one JSON value. It isn't strict about how numbers are
    /// written, or about line breaks in a text.
    pub fn parse(text: &'a str) -> Option<Self> {
        let mut reader = Reader { text, at: 0 };
        let value = reader.value(0)?;
        reader.skip_spaces();
        (reader.at == text.len()).then_some(value)
    }

    /// The value of a key. Null when it is missing, and for anything but an object, so that
    /// `a.get("b").get("c")` needs no checks in between.
    pub fn get(&self, key: &str) -> &Self {
        let Self::Object(fields) = self else {
            return &Self::Null;
        };
        // Of the same key twice, everyone else takes the last one.
        let field = fields.iter().rfind(|(name, _)| name == key);
        field.map_or(&Self::Null, |(_, value)| value)
    }

    /// The items of a list; none for anything else.
    pub fn items(&self) -> &[Self] {
        match self {
            Self::List(items) => items,
            _ => &[],
        }
    }

    /// The text, if it is one that isn't empty.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) if !text.is_empty() => Some(text),
            _ => None,
        }
    }

    pub fn whole_number(&self) -> Option<i64> {
        match self {
            Self::Number(number) if number.fract() == 0.0 => Some(*number as i64),
            _ => None,
        }
    }
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    /// Moves on to the first byte that `skip` doesn't want to skip.
    fn skip(&mut self, skip: impl Fn(u8) -> bool) {
        let rest = &self.text.as_bytes()[self.at..];
        let length = rest.iter().position(|&byte| !skip(byte));
        self.at += length.unwrap_or(rest.len());
    }

    fn skip_spaces(&mut self) {
        self.skip(|byte| matches!(byte, b' ' | b'\n' | b'\r' | b'\t'));
    }

    /// Whether `what` comes next. If so it is read.
    fn take(&mut self, what: &str) -> bool {
        let found = self.text.as_bytes()[self.at..].starts_with(what.as_bytes());
        self.at += if found { what.len() } else { 0 };
        found
    }

    fn value(&mut self, depth: usize) -> Option<Json<'a>> {
        if depth > DEEPEST {
            return None;
        }
        self.skip_spaces();
        match self.peek()? {
            b'"' => self.string().map(Json::Text),
            b'{' => self.object(depth),
            b'[' => self.list(depth),
            b'n' => self.take("null").then_some(Json::Null),
            b't' => self.take("true").then_some(Json::Bool(true)),
            b'f' => self.take("false").then_some(Json::Bool(false)),
            _ => {
                let start = self.at;
                self.skip(|byte| matches!(byte, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'));
                self.text[start..self.at].parse().ok().map(Json::Number)
            }
        }
    }

    fn list(&mut self, depth: usize) -> Option<Json<'a>> {
        self.at += 1;
        let mut items = Vec::new();
        self.skip_spaces();
        if self.take("]") {
            return Some(Json::List(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.skip_spaces();
            if self.take("]") {
                return Some(Json::List(items));
            }
            self.take(",").then_some(())?;
        }
    }

    fn object(&mut self, depth: usize) -> Option<Json<'a>> {
        self.at += 1;
        let mut fields = Vec::new();
        self.skip_spaces();
        if self.take("}") {
            return Some(Json::Object(fields));
        }
        loop {
            self.skip_spaces();
            let key = self.string()?;
            self.skip_spaces();
            self.take(":").then_some(())?;
            fields.push((key, self.value(depth + 1)?));
            self.skip_spaces();
            if self.take("}") {
                return Some(Json::Object(fields));
            }
            self.take(",").then_some(())?;
        }
    }

    fn string(&mut self) -> Option<Cow<'a, str>> {
        self.take("\"").then_some(())?;
        let mut unescaped = String::new();
        loop {
            let start = self.at;
            self.skip(|byte| byte != b'"' && byte != b'\\');
            let part = &self.text[start..self.at];
            if self.take("\"") {
                return Some(if unescaped.is_empty() {
                    Cow::Borrowed(part)
                } else {
                    Cow::Owned(unescaped + part)
                });
            }
            unescaped.push_str(part);
            unescaped.push(self.escape()?);
        }
    }

    /// What a backslash and the characters after it stand for.
    fn escape(&mut self) -> Option<char> {
        self.at += 1;
        let kind = self.peek()?;
        self.at += 1;
        Some(match kind {
            b'"' | b'\\' | b'/' => char::from(kind),
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let mut code = [self.four_digits()?, 0];
                // Characters past U+FFFF, such as emoji, are written as two of these.
                if (0xD800..0xDC00).contains(&code[0]) && self.take("\\u") {
                    code[1] = self.four_digits()?;
                }
                let decoded = char::decode_utf16(code).next()?;
                decoded.unwrap_or(char::REPLACEMENT_CHARACTER)
            }
            _ => return None,
        })
    }

    fn four_digits(&mut self) -> Option<u16> {
        let digits = self.text.get(self.at..self.at + 4)?;
        self.at += 4;
        u16::from_str_radix(digits, 16).ok()
    }
}

impl Display for Json<'_> {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => out.write_str("null"),
            Self::Bool(value) => write!(out, "{value}"),
            Self::Number(value) => write!(out, "{value}"),
            Self::Text(text) => write_text(out, text),
            Self::List(items) => {
                out.write_char('[')?;
                for (i, item) in items.iter().enumerate() {
                    out.write_str(if i == 0 { "" } else { ", " })?;
                    write!(out, "{item}")?;
                }
                out.write_char(']')
            }
            Self::Object(fields) => {
                out.write_char('{')?;
                for (i, (key, value)) in fields.iter().enumerate() {
                    out.write_str(if i == 0 { "" } else { ", " })?;
                    write_text(out, key)?;
                    write!(out, ": {value}")?;
                }
                out.write_char('}')
            }
        }
    }
}

fn write_text(out: &mut Formatter<'_>, text: &str) -> fmt::Result {
    out.write_char('"')?;
    for c in text.chars() {
        match c {
            '\n' => out.write_str("\\n")?,
            '"' | '\\' => write!(out, "\\{c}")?,
            '\0'..' ' | '\u{7f}' => write!(out, "\\u{:04x}", u32::from(c))?,
            _ => out.write_char(c)?,
        }
    }
    out.write_char('"')
}

#[cfg(test)]
mod tests;

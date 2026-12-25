//! Commands in Hyprland's Lua config (introduced in 0.56, the only format since 0.57).

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::{Entry, Source};

/// Commands run from `hl.on("hyprland.start", ...)` handlers. Files pulled in with require() are
/// followed.
///
/// limitation: this only looks at the text. Commands built at runtime show up as written, and a
/// handler passed by name is not found.
pub fn autostart(config: &Path, home: &Path) -> Vec<Entry> {
    let mut variables = HashMap::new();
    let mut commands = Vec::new();
    let mut seen = HashSet::new();
    let mut waiting = VecDeque::from([config.to_owned()]);
    while let Some(path) = waiting.pop_front() {
        let (Ok(resolved), Ok(text)) = (path.canonicalize(), fs::read(&path)) else {
            continue;
        };
        if !seen.insert(resolved) {
            continue;
        }
        let text = String::from_utf8_lossy(&text);
        let lua = Lua::parse(&text);
        variables.extend(lua.variables());
        commands.extend(lua.start_commands());
        let folder = config.parent().unwrap_or(config);
        waiting.extend(
            lua.modules()
                .flat_map(|module| module_files(module, folder, home)),
        );
    }
    let entries = commands.into_iter().filter_map(|command| {
        let command = match command {
            Command::Text(text) => text,
            Command::Code(code) => variables.get(&code).cloned().unwrap_or(code),
        };
        let mut entry = Entry::new(Source::Hyprland, String::new(), command);
        entry.name = entry.programs.first().unwrap_or(&entry.command).clone();
        (!entry.command.is_empty()).then_some(entry)
    });
    entries.collect()
}

#[derive(Debug, PartialEq)]
enum Command {
    Text(String),
    /// A variable, or something that is only known when it runs.
    Code(String),
}

#[derive(Debug, PartialEq)]
enum Token<'a> {
    Name(&'a str),
    /// What a string says, without its quotes.
    Text(String),
    /// Any other character.
    Symbol(char),
}

use Token::{Name, Symbol, Text};

/// A Lua source without its comments.
struct Lua<'a> {
    source: &'a str,
    tokens: Vec<Token<'a>>,
    /// Where each token is in the source.
    places: Vec<Range<usize>>,
}

impl<'a> Lua<'a> {
    fn parse(source: &'a str) -> Self {
        let mut lua = Self {
            source,
            tokens: Vec::new(),
            places: Vec::new(),
        };
        let mut at = 0;
        while let Some(first) = source[at..].chars().next() {
            let text = &source[at..];
            let (token, length) = if text.starts_with("--") {
                (None, comment_length(text))
            } else if let Some((inside, _)) = text
                .strip_prefix("[[")
                .and_then(|text| text.split_once("]]"))
            {
                (Some(Text(inside.to_owned())), inside.len() + 4)
            } else if let Some((inside, length)) = quoted(text) {
                (Some(Text(inside)), length)
            } else if is_part_of_name(first) {
                let length = text.find(|c| !is_part_of_name(c)).unwrap_or(text.len());
                (Some(Name(&text[..length])), length)
            } else if first.is_whitespace() {
                (None, first.len_utf8())
            } else {
                (Some(Symbol(first)), first.len_utf8())
            };
            if let Some(token) = token {
                lua.tokens.push(token);
                lua.places.push(at..at + length);
            }
            at += length;
        }
        lua
    }

    /// What comes at each token and after it.
    fn rests(&self) -> impl Iterator<Item = &[Token<'a>]> {
        (0..self.tokens.len()).map(|i| &self.tokens[i..])
    }

    /// The variables that hold a string: `terminal = "kitty"`.
    fn variables(&self) -> impl Iterator<Item = (String, String)> {
        self.rests().filter_map(|tokens| match tokens {
            [Name(name), Symbol('='), Text(value), ..] => Some(((*name).to_owned(), value.clone())),
            _ => None,
        })
    }

    /// The modules it wants: `require("conf.bar")`, with or without brackets.
    fn modules(&self) -> impl Iterator<Item = &str> {
        self.rests().filter_map(|tokens| match tokens {
            [Name("require"), Symbol('('), Text(module), ..]
            | [Name("require"), Text(module), ..] => Some(module.as_str()),
            _ => None,
        })
    }

    /// What `exec_cmd` and `exec_raw` run in the handlers for Hyprland's start.
    fn start_commands(&self) -> Vec<Command> {
        let mut commands = Vec::new();
        for (i, tokens) in self.rests().enumerate() {
            match tokens {
                [
                    Name("hl"),
                    Symbol('.'),
                    Name("on"),
                    Symbol('('),
                    Text(event),
                    ..,
                ] if event == "hyprland.start" => {
                    let body = i + 4..self.find(i + 4, &[')']);
                    commands.extend(body.filter_map(|i| self.command(i)));
                }
                _ => {}
            }
        }
        commands
    }

    /// The first argument of the call that starts at this token, if it runs a command.
    fn command(&self, i: usize) -> Option<Command> {
        let [Name("exec_cmd" | "exec_raw"), Symbol('('), ..] = self.tokens[i..] else {
            return None;
        };
        let argument = i + 2..self.find(i + 2, &[',', ')']);
        match &self.tokens[argument.clone()] {
            [] => None,
            [Text(text)] => Some(Command::Text(text.clone())),
            [..] => {
                let places = &self.places[argument];
                let code = places.first()?.start..places.last()?.end;
                Some(Command::Code(self.source[code].to_owned()))
            }
        }
    }

    /// The first of these symbols from token `start` on that isn't inside brackets.
    fn find(&self, start: usize, symbols: &[char]) -> usize {
        let mut depth = 0;
        for (i, token) in self.tokens.iter().enumerate().skip(start) {
            match token {
                Symbol(symbol) if depth == 0 && symbols.contains(symbol) => return i,
                Symbol('(' | '{' | '[') => depth += 1,
                Symbol(')' | '}' | ']') => depth -= 1,
                _ => {}
            }
        }
        self.tokens.len()
    }
}

fn is_part_of_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The length of the comment that `text` starts with: `--[[ until here ]]`, or the rest of the line.
fn comment_length(text: &str) -> usize {
    let block = text.strip_prefix("--[[").and_then(|text| text.find("]]"));
    let block = block.map(|length| length + 6);
    block.or_else(|| text.find('\n')).unwrap_or(text.len())
}

/// What the string at the start of `text` says, and its length. None when there is none, or when
/// it doesn't end on its line.
fn quoted(text: &str) -> Option<(String, usize)> {
    let mut chars = text.char_indices();
    let (_, quote @ ('"' | '\'')) = chars.next()? else {
        return None;
    };
    let mut inside = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            _ if c == quote => return Some((inside, i + 1)),
            '\\' => inside.push(chars.next()?.1),
            '\n' => return None,
            _ => inside.push(c),
        }
    }
    None
}

/// Files that a require() refers to, following Hyprland's rules.
fn module_files(module: &str, folder: &Path, home: &Path) -> Vec<PathBuf> {
    let is_path = ["/", "./", "../"]
        .iter()
        .any(|start| module.starts_with(start));
    let base = match module.strip_prefix("~/") {
        Some(path) => home.join(path),
        None if is_path => folder.join(module),
        None => folder.join(module.replace('.', "/")),
    };
    let mut found = Vec::new();
    for base in expand(&base) {
        let with_ending = PathBuf::from(format!("{}.lua", base.display()));
        let init = base.join("init.lua");
        found.extend(
            [base, with_ending, init]
                .into_iter()
                .filter(|path| path.is_file()),
        );
    }
    found
}

/// The paths that a pattern with `*` and `?` stands for, sorted. A path without them is only itself.
///
/// limitation: no [abc] in patterns.
fn expand(pattern: &Path) -> Vec<PathBuf> {
    let mut paths = vec![PathBuf::new()];
    for part in pattern {
        let part = part.to_string_lossy();
        if !part.contains(['*', '?']) {
            paths.iter_mut().for_each(|path| path.push(&*part));
            continue;
        }
        let entries = paths
            .iter()
            .filter_map(|folder| fs::read_dir(folder).ok())
            .flatten();
        let mut found: Vec<PathBuf> = entries
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                !name.starts_with('.') && matches(&part, &name)
            })
            .collect();
        found.sort_unstable();
        paths = found;
    }
    paths
}

fn matches(pattern: &str, name: &str) -> bool {
    let mut rest = pattern.chars();
    match rest.next() {
        None => name.is_empty(),
        Some('*') => {
            let mut ends = name.char_indices().map(|(i, _)| i).chain([name.len()]);
            ends.any(|i| matches(rest.as_str(), &name[i..]))
        }
        Some(wanted) => {
            let mut name = name.chars();
            let fits = name.next().is_some_and(|c| c == wanted || wanted == '?');
            fits && matches(rest.as_str(), name.as_str())
        }
    }
}

#[cfg(test)]
mod tests;

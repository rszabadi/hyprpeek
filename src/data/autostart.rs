//! What starts by itself: Hyprland's start handler, XDG autostart entries, systemd user units.

mod hyprland;
mod systemd;
mod xdg;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

use super::processes::Proc;
use super::state::config_folder;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Hyprland,
    Xdg,
    Systemd,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub source: Source,
    pub name: String,
    pub command: String,
    pub enabled: bool,
    /// systemd only: its own answer, since timers have no process.
    pub active: bool,
    /// The names of what the command starts.
    programs: Vec<String>,
}

impl Entry {
    fn new(source: Source, name: String, command: String) -> Self {
        Self {
            source,
            name,
            programs: programs(&command),
            command,
            enabled: true,
            active: false,
        }
    }

    /// The running processes whose name matches a program that this entry starts.
    pub fn running_pids(&self, running: &HashMap<&str, Vec<u32>>) -> Vec<u32> {
        let programs = self.programs.iter();
        let pids = programs.filter_map(|name| running.get(name.as_str()));
        let pids: BTreeSet<u32> = pids.flatten().copied().collect();
        pids.into_iter().collect()
    }
}

/// Every autostart entry of the current user. `env` looks up a variable of the environment.
pub fn list_autostart(env: impl Fn(&str) -> Option<String>) -> Vec<Entry> {
    let config = config_folder(&env);
    let env = |name| env(name).filter(|value| !value.is_empty());
    let home = PathBuf::from(env("HOME").unwrap_or_default());
    let system = env("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".into());
    let system = system
        .split(':')
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from);
    let folders: Vec<PathBuf> = [config.clone()].into_iter().chain(system).collect();
    let desktops = env("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let desktops: Vec<&str> = desktops.split(':').collect();
    let units = [config.join("systemd/user"), "/etc/systemd/user".into()];
    let runtime = PathBuf::from(env("XDG_RUNTIME_DIR").unwrap_or_default());

    let mut entries = hyprland::autostart(&config.join("hypr/hyprland.lua"), &home);
    entries.extend(xdg::autostart(&folders, &desktops));
    entries.extend(systemd::user_units(
        &units,
        &runtime.join("systemd/private"),
    ));
    entries
}

/// Name -> pids. A script is in there twice, as itself and as its interpreter.
pub fn pids_by_program<'a>(procs: impl Iterator<Item = &'a Proc>) -> HashMap<&'a str, Vec<u32>> {
    let mut found: HashMap<&str, Vec<u32>> = HashMap::new();
    for p in procs {
        let program = p.cmdline.split(' ').next().unwrap_or_default();
        for name in [&*p.name, file_name(program)] {
            found.entry(name).or_default().push(p.pid);
        }
    }
    found
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

/// Names of the programs a shell command starts: "waybar & hyprpaper" -> waybar and hyprpaper.
///
/// limitation: ignores quoting around shell operators and only unwraps `uwsm app --`.
fn programs(command: &str) -> Vec<String> {
    // Covers && and || too: there is nothing between the two characters.
    let parts = command.split([';', '&', '|']);
    parts.filter_map(first_program).collect()
}

fn first_program(command: &str) -> Option<String> {
    let command = command.trim();
    let words = split_words(command);
    // A quote that is never closed.
    let words = words.unwrap_or_else(|| command.split_whitespace().map(str::to_owned).collect());
    let mut words = words.as_slice();
    if let [uwsm, app, rest @ ..] = words
        && uwsm == "uwsm"
        && app == "app"
        && let Some(end) = rest.iter().position(|word| word == "--")
        && end + 1 < rest.len()
    {
        words = &rest[end + 1..];
    }
    let program = words.iter().find(|word| !is_assignment(word))?;
    Some(file_name(program).to_owned()).filter(|name| !name.is_empty())
}

/// Whether a word sets a variable for the command after it, as in "GTK_THEME=Adwaita nm-applet".
fn is_assignment(word: &str) -> bool {
    let name = word.split_once('=').map_or("", |(name, _)| name);
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Splits a command into words like a shell. None when a quote is never closed.
fn split_words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        if quote.is_none() && c.is_whitespace() {
            words.extend(word.take());
            continue;
        }
        let word = word.get_or_insert_default();
        match quote {
            Some(mark) if c == mark => quote = None,
            Some('"') if c == '\\' => {
                word.push(chars.next_if(|c| "\"\\".contains(*c)).unwrap_or(c))
            }
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '\\' => word.push(chars.next()?),
            None => word.push(c),
        }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

#[cfg(test)]
mod tests;

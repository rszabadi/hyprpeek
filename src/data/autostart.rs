//! What starts by itself: Hyprland's start handler, XDG autostart entries, systemd user units.

mod hyprland;
mod systemd;
mod xdg;

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::{fs, mem};

use super::processes::Proc;
use super::state::config_folder;

const SHELLS: [&str; 6] = ["sh", "bash", "dash", "zsh", "fish", "ksh"];
/// Programs that only start the one after them.
const WRAPPERS: [&str; 4] = ["exec", "env", "nohup", "setsid"];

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
    pub fn running_pids(&self, running: &HashMap<Cow<str>, Vec<u32>>) -> Vec<u32> {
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

/// Name -> pids. A script is in there by its own name too, and a Flatpak app by its ID, which
/// `flatpak_app` looks up.
pub fn pids_by_program<'a>(
    procs: impl Iterator<Item = &'a Proc>,
    flatpak_app: impl Fn(u32) -> Option<String>,
) -> HashMap<Cow<'a, str>, Vec<u32>> {
    let mut found: HashMap<Cow<str>, Vec<u32>> = HashMap::new();
    for p in procs {
        let mut words = p.cmdline.split(' ');
        let program = file_name(words.next().unwrap_or_default());
        let script = is_interpreter(program).then(|| first_argument(&mut words));
        let script = script.flatten().filter(|word| !is_code_option(word));
        let names = [Some(&*p.name), Some(program), script.map(file_name)];
        let names = names.into_iter().flatten().map(Cow::Borrowed);
        for name in names.chain(flatpak_app(p.pid).map(Cow::Owned)) {
            found.entry(name).or_default().push(p.pid);
        }
    }
    found
}

/// The ID of the Flatpak app that a process belongs to.
///
/// limitation: only systemd knows it. Without it, Flatpak apps are always "stopped".
pub fn flatpak_app(pid: u32) -> Option<String> {
    app_in_scope(&fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?)
}

/// Flatpak starts every app in a scope of its own: "app-flatpak-org.example.App-1234.scope".
fn app_in_scope(cgroup: &str) -> Option<String> {
    let scope = file_name(cgroup.trim_end()).strip_prefix("app-flatpak-")?;
    let (app, _) = scope.strip_suffix(".scope")?.rsplit_once('-')?;
    Some(app.replace(r"\x2d", "-")) // the only sign in an ID that systemd wants escaped
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or_default()
}

/// Names of the programs a shell command starts: "waybar & hyprpaper" -> waybar and hyprpaper.
///
/// Shells and other interpreters are not among them, only what they run: there is always some
/// other shell running, and "End task" would hit that one.
///
/// limitation: of the programs that start another one, it only knows `uwsm app --` and `WRAPPERS`,
/// those without options.
fn programs(command: &str) -> Vec<String> {
    let commands = split(command);
    commands
        .iter()
        .flat_map(|words| started_by(words))
        .collect()
}

/// The same for a single command.
fn started_by(mut words: &[String]) -> Vec<String> {
    if let [uwsm, app, rest @ ..] = words
        && uwsm == "uwsm"
        && app == "app"
        && let Some(end) = rest.iter().position(|word| word == "--")
        && end + 1 < rest.len()
    {
        words = &rest[end + 1..];
    }
    let mut words = words.iter().map(String::as_str);
    let is_program = |word: &&str| !is_assignment(word) && !WRAPPERS.contains(&file_name(word));
    let program = file_name(words.find(is_program).unwrap_or_default());
    let name = match program {
        "" | "sleep" => None,
        "flatpak" => {
            let mut words = words.skip_while(|word| *word != "run").skip(1);
            words.find(|word| !word.starts_with('-')).or(Some(program))
        }
        _ if is_interpreter(program) => {
            let first = first_argument(&mut words);
            if first.is_some_and(is_code_option) {
                let code = words.next().filter(|_| SHELLS.contains(&program));
                return code.map(programs).unwrap_or_default();
            }
            first.map(file_name)
        }
        _ => Some(program),
    };
    name.map(str::to_owned).into_iter().collect()
}

fn is_interpreter(program: &str) -> bool {
    // Some have their version in the name: python3.13
    let name = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    SHELLS.contains(&name) || ["python", "perl", "ruby", "node", "lua", "gjs"].contains(&name)
}

/// What an interpreter runs: its script, the module after `-m`, or `-c` when code comes next.
///
/// limitation: takes the value of an option for the script, as in "python3 -W ignore tray.py".
fn first_argument<'a>(arguments: &mut impl Iterator<Item = &'a str>) -> Option<&'a str> {
    arguments.find(|word| !word.starts_with('-') || is_code_option(word))
}

/// Whether the next argument is code: `-c`, also together with others as in `-lc`.
fn is_code_option(word: &str) -> bool {
    word.starts_with('-') && !word.starts_with("--") && word.contains('c')
}

/// Whether a word sets a variable for the command after it, as in "GTK_THEME=Adwaita nm-applet".
fn is_assignment(word: &str) -> bool {
    let name = word.split_once('=').map_or("", |(name, _)| name);
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Splits text like a shell: into commands, and those into words. A quote that is never closed goes
/// on to the end.
fn split(text: &str) -> Vec<Vec<String>> {
    let mut commands = Vec::new();
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        // Covers && and || too: there is nothing between the two characters.
        let is_end = ";&|\n".contains(c);
        if quote.is_none() && (is_end || c.is_whitespace()) {
            words.extend(word.take());
            if is_end {
                commands.push(mem::take(&mut words));
            }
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
            None if c == '\\' => word.push(chars.next().unwrap_or(c)),
            None => word.push(c),
        }
    }
    words.extend(word);
    commands.push(words);
    commands
}

#[cfg(test)]
mod tests;

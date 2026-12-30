//! What the apps with a window are called, and their icons, from their .desktop files.
//!
//! Only those of the windows that are open get read, a handful of the hundred there are. All of them only for a
//! class that no file is named after, once.
//! <https://specifications.freedesktop.org/desktop-entry-spec/latest/>

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// With the number of a game behind it, this is the class of a Windows game that Steam runs.
pub const STEAM_GAME: &str = "steam_app_";

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub name: String,
    /// Its name in the icon theme, or a path. Empty: none.
    pub icon: String,
}

/// Finds an app by the class of its windows, and remembers it.
pub struct Apps {
    /// Where the .desktop files are, the user's own first.
    places: Vec<PathBuf>,
    /// The languages the user reads, the best first.
    languages: Vec<String>,
    /// By class. None: there is no such app.
    known: HashMap<String, Option<App>>,
}

impl Apps {
    /// `env` looks up a variable of the environment.
    pub fn new(env: impl Fn(&str) -> Option<String>) -> Self {
        let env = |name: &str| env(name).filter(|value| !value.is_empty());
        let home = PathBuf::from(env("HOME").unwrap_or_default());
        let mine = env("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from);
        let system = env("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let system = system.split(':').map(PathBuf::from);
        let places = [mine].into_iter().chain(system);
        Self {
            places: places.map(|place| place.join("applications")).collect(),
            languages: languages(env),
            known: HashMap::new(),
        }
    }

    /// Windows call themselves like the .desktop file of their app, but upper and lower case may differ.
    pub fn find(&mut self, class: &str) -> Option<&App> {
        if !self.known.contains_key(class) {
            let app = self.read(&format!("{class}.desktop").to_lowercase());
            let app = app.or_else(|| self.search(class));
            self.known.insert(class.to_owned(), app);
        }
        self.known[class].as_ref()
    }

    fn read(&self, id: &str) -> Option<App> {
        let places = self.places.iter();
        let text = places
            .filter_map(|place| find_file(place, "", id))
            .find_map(|path| fs::read(path).ok())?;
        self.app(&parse_fields(&String::from_utf8_lossy(&text)))
    }

    /// An app whose file has another name: it says the class in the file, or the file starts this game.
    fn search(&self, class: &str) -> Option<App> {
        if class.is_empty() {
            return None;
        }
        let game = class.strip_prefix(STEAM_GAME);
        let game = game.and_then(|number| number.parse::<u64>().ok());
        let game = game.map(|number| format!("steam://rungameid/{number}"));
        let is_it = |fields: &HashMap<&str, &str>| {
            let says_so = fields
                .get("StartupWMClass")
                .is_some_and(|name| name.eq_ignore_ascii_case(class));
            let starts = |game: &String| {
                let words = fields.get("Exec").map(|exec| exec.split_whitespace());
                let mut words = words.into_iter().flatten();
                words.any(|word| word.trim_matches('"') == game)
            };
            says_so || game.as_ref().is_some_and(starts)
        };
        let mut known = HashSet::new();
        let mut not_in_menus = None;
        for place in &self.places {
            let mut files = Vec::new();
            list_files(place, "", &mut files);
            files.sort_unstable();
            for (id, path) in files {
                // The first file with an id replaces the others.
                if !known.insert(id) {
                    continue;
                }
                let Ok(text) = fs::read(path) else { continue };
                let text = String::from_utf8_lossy(&text);
                let fields = parse_fields(&text);
                if !is_it(&fields) {
                    continue;
                }
                // Many have a second file that only opens links, under a name like "Code - URL Handler".
                if !is_true(&fields, "NoDisplay") {
                    return self.app(&fields);
                }
                not_in_menus = not_in_menus.or_else(|| self.app(&fields));
            }
        }
        not_in_menus
    }

    fn app(&self, fields: &HashMap<&str, &str>) -> Option<App> {
        // A file that says so takes the app away, also one that another folder has.
        if is_true(fields, "Hidden") {
            return None;
        }
        let field = |name: &str| {
            fields
                .get(name)
                .map(|text| unescape(text))
                .unwrap_or_default()
        };
        let names = self
            .languages
            .iter()
            .map(|language| format!("Name[{language}]"));
        let name = names
            .chain(["Name".into()])
            .map(|name| field(&name))
            .find(|name| !name.is_empty());
        Some(App {
            name: name?,
            icon: field("Icon"),
        })
    }
}

/// What the [Desktop Entry] part of a .desktop file says.
pub(super) fn parse_fields(text: &str) -> HashMap<&str, &str> {
    let mut fields = HashMap::new();
    let mut in_group = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_group = line == "[Desktop Entry]";
        } else if in_group
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            fields.insert(key.trim(), value.trim());
        }
    }
    fields
}

fn is_true(fields: &HashMap<&str, &str>, name: &str) -> bool {
    fields
        .get(name)
        .is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

/// Every .desktop file in this folder with its id, see `find_file`.
fn list_files(folder: &Path, prefix: &str, files: &mut Vec<(String, PathBuf)>) {
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(name) = file.file_name().into_string() else {
            continue;
        };
        let name = format!("{prefix}{}", name.to_lowercase());
        // Not the folders behind links: those could go round in a circle.
        if file.file_type().is_ok_and(|kind| kind.is_dir()) {
            list_files(&file.path(), &format!("{name}-"), files);
        } else if name.ends_with(".desktop") {
            files.push((name, file.path()));
        }
    }
}

/// The file with this id: that is its path below the folder, with "-" for every "/".
fn find_file(folder: &Path, prefix: &str, id: &str) -> Option<PathBuf> {
    let mut folders = Vec::new();
    for file in fs::read_dir(folder).ok()?.flatten() {
        let Ok(name) = file.file_name().into_string() else {
            continue;
        };
        let name = format!("{prefix}{}", name.to_lowercase());
        if name == id {
            return Some(file.path());
        }
        let below = format!("{name}-");
        if id.starts_with(&below) && file.path().is_dir() {
            folders.push((file.path(), below));
        }
    }
    folders
        .iter()
        .find_map(|(folder, prefix)| find_file(folder, prefix, id))
}

/// "es_ES.UTF-8" as `["es_ES", "es"]`, for every language the user set.
fn languages(env: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let locale = env("LC_ALL")
        .or_else(|| env("LC_MESSAGES"))
        .or_else(|| env("LANG"))
        .unwrap_or_default();
    // This list only counts for someone who uses translations at all.
    let list = env("LANGUAGE").filter(|_| !matches!(&*locale, "" | "C" | "C.UTF-8" | "POSIX"));
    let list = list.unwrap_or_default();
    let mut found: Vec<String> = Vec::new();
    for locale in list.split(':').chain([&*locale]) {
        // language_COUNTRY.encoding@variant
        let (name, variant) = locale.split_once('@').unwrap_or((locale, ""));
        let name = name.split('.').next().unwrap_or_default();
        if matches!(name, "" | "C" | "POSIX") {
            continue;
        }
        let language = name.split('_').next().unwrap_or_default();
        for name in [name, language] {
            for name in [format!("{name}@{variant}"), name.to_owned()] {
                if !name.ends_with('@') && !found.contains(&name) {
                    found.push(name);
                }
            }
        }
    }
    found
}

/// The text that a value stands for: "\s" is a space, for example.
fn unescape(value: &str) -> String {
    let mut text = String::new();
    let mut rest = value.chars();
    while let Some(c) = rest.next() {
        match (c, rest.clone().next()) {
            ('\\', Some(code @ ('s' | 'n' | 't' | 'r' | '\\'))) => {
                rest.next();
                text.push(match code {
                    's' => ' ',
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    _ => '\\',
                });
            }
            _ => text.push(c),
        }
    }
    text
}

#[cfg(test)]
mod tests;

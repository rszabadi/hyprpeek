//! What the apps with a window are called, and their icons, from their .desktop files.
//!
//! Only those of the windows that are open get read, a handful of the hundred there are.
//! <https://specifications.freedesktop.org/desktop-entry-spec/latest/>

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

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
            self.known.insert(class.to_owned(), app);
        }
        self.known[class].as_ref()
    }

    fn read(&self, id: &str) -> Option<App> {
        let places = self.places.iter();
        let text = places
            .filter_map(|place| find_file(place, "", id))
            .find_map(|path| fs::read(path).ok())?;
        let text = String::from_utf8_lossy(&text);
        let fields = parse_fields(&text);
        // A file that says so takes the app away, also one that another folder has.
        if fields
            .get("Hidden")
            .is_some_and(|hidden| hidden.eq_ignore_ascii_case("true"))
        {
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

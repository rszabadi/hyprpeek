//! Finds the icon of an app in the user's icon theme.
//!
//! GTK can do that too, but it reads the whole theme first. For one with 300,000 files, like
//! Papirus, that is a quarter of a second of work and 8 MiB of memory, just to open the window.
//! <https://specifications.freedesktop.org/icon-theme-spec/latest/>

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Pixels: the icons are drawn at 20, or at 40 on a HiDPI screen.
const SIZE: u32 = 48;

/// Remembers the themes it has read.
pub struct Icons {
    /// Where the themes are, the user's own first.
    places: Vec<PathBuf>,
    themes: HashMap<String, Theme>,
}

#[derive(Default)]
struct Theme {
    /// The best size first.
    folders: Vec<PathBuf>,
    /// The themes it builds on.
    parents: Vec<String>,
}

impl Icons {
    /// `env` looks up a variable of the environment.
    pub fn new(env: impl Fn(&str) -> Option<String>) -> Self {
        let env = |name| env(name).filter(|value| !value.is_empty());
        let home = PathBuf::from(env("HOME").unwrap_or_default());
        let mine = env("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from);
        let system = env("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
        let system = system
            .split(':')
            .map(|folder| Path::new(folder).join("icons"));
        Self {
            places: [mine.join("icons"), home.join(".icons")]
                .into_iter()
                .chain(system)
                .collect(),
            themes: HashMap::new(),
        }
    }

    /// The file with the first of these icons that the theme has, or else a theme it builds on.
    pub fn find(&mut self, names: &[&str], theme: &str) -> Option<PathBuf> {
        let mut waiting = vec![theme.to_owned()];
        // Every theme builds on that one, and GTK looks there by itself.
        let mut seen = vec!["hicolor".to_owned()];
        while let Some(name) = waiting.pop() {
            if seen.contains(&name) {
                continue;
            }
            let theme = self
                .themes
                .entry(name.clone())
                .or_insert_with(|| Theme::read(&self.places, &name));
            for icon in names {
                let files = [format!("{icon}.svg"), format!("{icon}.png")];
                let mut paths = theme
                    .folders
                    .iter()
                    .flat_map(|folder| files.iter().map(|file| folder.join(file)));
                if let Some(path) = paths.find(|path| path.exists()) {
                    return Some(path);
                }
            }
            waiting.extend(theme.parents.iter().rev().cloned()); // the last one is taken first
            seen.push(name);
        }
        None
    }
}

impl Theme {
    fn read(places: &[PathBuf], name: &str) -> Self {
        let places = places.iter().map(|place| place.join(name));
        let places: Vec<PathBuf> = places.filter(|place| place.is_dir()).collect();
        // Where it's missing there are only some extra icons for a theme that is somewhere else.
        let Some(index) = places
            .iter()
            .find_map(|place| fs::read(place.join("index.theme")).ok())
        else {
            return Self::default();
        };
        let mut sizes: Vec<(&str, u32)> = Vec::new();
        let mut parents = Vec::new();
        let mut folder = "";
        let index = String::from_utf8_lossy(&index);
        for line in index.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[') {
                folder = name.strip_suffix(']').unwrap_or(name);
            } else if let Some(size) = line.strip_prefix("Size=") {
                sizes.extend(size.parse().ok().map(|size| (folder, size)));
            } else if let Some(names) = line.strip_prefix("Inherits=") {
                parents = names
                    .split(',')
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
        }
        // A smaller picture would have to be blown up, so those come last.
        sizes.sort_by_key(|&(_, size)| (size < SIZE, size.abs_diff(SIZE)));
        let folders = sizes
            .iter()
            .flat_map(|(folder, _)| places.iter().map(move |place| place.join(folder)));
        Self {
            folders: folders.collect(),
            parents,
        }
    }
}

#[cfg(test)]
mod tests;

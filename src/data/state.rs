//! What the window remembers between runs: panels, header, sort, window size and how often it refreshes.
//!
//! Plain JSON in ~/.config/hyprpeek/state.json. It is only ever read as a hint: anything
//! unexpected in it is dropped, and a broken file means starting with the defaults.

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::{fs, io};

use super::json::Json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Cpu,
    Memory,
    Windows,
    Privacy,
    Gpu,
}

impl Panel {
    /// In the order of the keys that show and hide them.
    pub const ALL: [Self; 5] = [
        Self::Cpu,
        Self::Memory,
        Self::Windows,
        Self::Privacy,
        Self::Gpu,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Cpu,
    Memory,
    Pid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Ascending,
    Descending,
}

// Their names in the file.
const PANELS: [(&str, Panel); 5] = [
    ("cpu", Panel::Cpu),
    ("memory", Panel::Memory),
    ("windows", Panel::Windows),
    ("privacy", Panel::Privacy),
    ("gpu", Panel::Gpu),
];
const COLUMNS: [(&str, Column); 4] = [
    ("name", Column::Name),
    ("cpu", Column::Cpu),
    ("memory", Column::Memory),
    ("pid", Column::Pid),
];
const ORDERS: [(&str, Order); 2] = [
    ("ascending", Order::Ascending),
    ("descending", Order::Descending),
];
/// Pixels: the window can't be smaller, and no screen is bigger.
const SIZES: RangeInclusive<i32> = 360..=16384;
/// Seconds between refreshes that the user can pick.
pub const INTERVALS: [u32; 3] = [1, 2, 4];
const DEFAULT_INTERVAL: u32 = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub hidden: Vec<Panel>,
    /// Whether the header is there all the time.
    pub header: bool,
    pub sort: Option<(Column, Order)>,
    /// Width and height.
    pub size: Option<(i32, i32)>,
    /// Seconds between refreshes.
    pub interval: u32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            hidden: Vec::new(),
            header: true,
            sort: None,
            size: None,
            interval: DEFAULT_INTERVAL,
        }
    }
}

impl State {
    /// The defaults when there is no such file, or something else in it.
    pub fn load(path: &Path) -> Self {
        let text = fs::read_to_string(path).unwrap_or_default();
        Json::parse(&text).map_or_else(Self::default, |saved| Self::parse(&saved))
    }

    fn parse(saved: &Json) -> Self {
        let hidden = saved.get("hidden").items();
        let hidden: Vec<Panel> = hidden
            .iter()
            .filter_map(|name| find(&PANELS, name))
            .collect();
        let interval = number(saved.get("interval"));
        Self {
            // In the order of the panels, and each one once.
            hidden: Panel::ALL
                .into_iter()
                .filter(|panel| hidden.contains(panel))
                .collect(),
            header: *saved.get("header") != Json::Bool(false),
            sort: match saved.get("sort").items() {
                [column, order] => find(&COLUMNS, column).zip(find(&ORDERS, order)),
                _ => None,
            },
            size: match saved.get("size").items() {
                [width, height] => number(width).zip(number(height)),
                _ => None,
            }
            .filter(|(width, height)| SIZES.contains(width) && SIZES.contains(height)),
            interval: interval
                .filter(|seconds| INTERVALS.contains(seconds))
                .unwrap_or(DEFAULT_INTERVAL),
        }
    }

    /// Writes through a temporary file, so a crash halfway never leaves half a file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let hidden = self.hidden.iter().map(|&panel| name(&PANELS, panel));
        let sort = self
            .sort
            .map(|(column, order)| vec![name(&COLUMNS, column), name(&ORDERS, order)]);
        let size = self
            .size
            .map(|(width, height)| [width, height].map(|n| Json::Number(n.into())).into());
        let fields = [
            ("hidden", Json::List(hidden.collect())),
            ("header", Json::Bool(self.header)),
            ("sort", sort.map_or(Json::Null, Json::List)),
            ("size", size.map_or(Json::Null, Json::List)),
            ("interval", Json::Number(self.interval.into())),
        ];
        let saved = Json::Object(fields.map(|(key, value)| (key.into(), value)).into());
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, format!("{saved}\n"))?;
        fs::rename(temporary, path)
    }
}

/// What a name in the file stands for.
fn find<T: Copy>(all: &[(&str, T)], name: &Json) -> Option<T> {
    let name = name.text()?;
    all.iter()
        .find(|(known, _)| *known == name)
        .map(|&(_, value)| value)
}

fn name<T: PartialEq>(all: &[(&'static str, T)], value: T) -> Json<'static> {
    let found = all.iter().find(|(_, known)| *known == value);
    found.map_or(Json::Null, |(name, _)| Json::Text((*name).into()))
}

fn number<T: TryFrom<i64>>(value: &Json) -> Option<T> {
    value
        .whole_number()
        .and_then(|number| number.try_into().ok())
}

/// The folder with the user's settings. `env` looks up a variable of the environment.
pub fn config_folder(env: impl Fn(&str) -> Option<String>) -> PathBuf {
    let env = |name| env(name).filter(|value| !value.is_empty());
    let in_home = || PathBuf::from(env("HOME").unwrap_or_default()).join(".config");
    env("XDG_CONFIG_HOME").map_or_else(in_home, PathBuf::from)
}

#[cfg(test)]
mod tests;

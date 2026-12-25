//! Reads btop's .theme files and turns them into this app's colour names.
//!
//! btop themes are lines like `theme[main_bg]="#2E3440"`. A colour can be "#rrggbb", a grey as
//! "#rr", "r g b" in decimal, or empty for "the terminal's own colour".

use std::collections::HashMap;
use std::fmt::{self, Display, Formatter};
use std::fs;
use std::path::{Path, PathBuf};

use super::state::config_folder;

const DANGER: Color = Color([0xe5, 0x48, 0x4d]);
const BLACK: Color = Color([0; 3]);
const WHITE: Color = Color([0xff; 3]);

/// Red, green and blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color([u8; 3]);

impl Color {
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(digits) = text.strip_prefix('#') {
            let is_number = digits.bytes().all(|byte| byte.is_ascii_hexdigit());
            let number = u32::from_str_radix(digits, 16).ok().filter(|_| is_number)?;
            let [_, red, green, blue] = number.to_be_bytes();
            return match digits.len() {
                6 => Some(Self([red, green, blue])),
                2 => Some(Self([blue; 3])),
                _ => None,
            };
        }
        let is_number = |part: &&str| part.bytes().all(|byte| byte.is_ascii_digit());
        let parts = text.split_whitespace();
        let parts: Option<Vec<u8>> = parts
            .map(|part| Some(part).filter(is_number)?.parse().ok())
            .collect();
        parts?.try_into().ok().map(Self)
    }

    /// Each part from 0 to 1.
    fn parts(self) -> [f64; 3] {
        self.0.map(|part| f64::from(part) / 255.0)
    }

    /// Relative luminance (WCAG), 0 black to 1 white.
    fn luminance(self) -> f64 {
        let [red, green, blue] = self.parts().map(|part| {
            if part <= 0.03928 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    /// WCAG contrast ratio, 1 (same) to 21 (black on white).
    fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance() + 0.05, other.luminance() + 0.05);
        a.max(b) / a.min(b)
    }

    /// `parts` go from 0 to 1.
    pub fn new(parts: [f32; 3]) -> Self {
        Self(parts.map(|part| (part * 255.0).round() as u8))
    }

    pub fn is_dark(self) -> bool {
        self.luminance() < 0.18
    }

    /// Neither grey, nor nearly black or white.
    fn is_colorful(self) -> bool {
        let [red, green, blue] = self.parts();
        let (high, low) = (red.max(green).max(blue), red.min(green).min(blue));
        let lightness = (high + low) / 2.0;
        // As in HSL. Black and white have none, and they fail the second half.
        let saturation = (high - low) / (1.0 - (2.0 * lightness - 1.0).abs());
        saturation > 0.35 && lightness > 0.25 && lightness < 0.85
    }
}

impl Display for Color {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let [red, green, blue] = self.0;
        write!(out, "#{red:02x}{green:02x}{blue:02x}")
    }
}

/// The colours a theme file sets, by btop's names. Empty or broken values are left out.
fn parse(text: &str) -> HashMap<&str, Color> {
    text.lines().filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<(&str, Color)> {
    let (name, value) = line.trim().strip_prefix("theme[")?.split_once(']')?;
    let value = value.trim_start().strip_prefix('=')?.trim_start();
    let value = value.strip_prefix('"').unwrap_or(value);
    let value = value.strip_suffix('"').unwrap_or(value);
    Some((name, Color::parse(value)?))
}

/// A theme file in terms of this app.
#[derive(Debug, PartialEq)]
pub struct Palette {
    pub is_dark: bool,
    /// Our colour names with their values, both as CSS writes them.
    pub colors: Vec<(&'static str, String)>,
}

impl Palette {
    /// `text` is what the file says.
    pub fn new(text: &str) -> Self {
        let colors = parse(text);
        let get = |name| colors.get(name).copied();
        let foreground = get("main_fg");
        let background = get("main_bg").unwrap_or(match foreground {
            Some(color) if color.is_dark() => Color([0xfa; 3]),
            _ => Color([0x12; 3]),
        });
        let is_dark = background.is_dark();
        let foreground = foreground
            .filter(|color| color.contrast(background) >= 3.0)
            .unwrap_or(Color([if is_dark { 0xe0 } else { 0x20 }; 3]));

        // The theme's colour, unless it is missing or too close to the background to see.
        let visible = |name, contrast| {
            get(name).filter(|color: &Color| color.contrast(background) >= contrast)
        };
        let or = |color: Option<Color>, other: &str| {
            color.map_or(other.to_owned(), |color| color.to_string())
        };
        let accent = visible("hi_fg", 1.8)
            .or(visible("title", 1.8))
            .unwrap_or(foreground);
        let second = visible("cached_mid", 1.6)
            .or(visible("title", 1.6))
            .unwrap_or(accent);
        let on_accent = if accent.contrast(BLACK) > accent.contrast(WHITE) {
            BLACK
        } else {
            WHITE
        };
        let danger = get("temp_end")
            .filter(|color| color.is_colorful())
            .unwrap_or(DANGER);
        let line = or(visible("div_line", 1.2), "mix(@app_bg, @app_fg, 0.18)");
        let mut colors = vec![
            ("app_bg", background.to_string()),
            ("app_fg", foreground.to_string()),
            (
                "app_dim",
                or(visible("inactive_fg", 2.2), "mix(@app_fg, @app_bg, 0.45)"),
            ),
            ("app_raised", "mix(@app_bg, @app_fg, 0.07)".to_owned()),
            ("app_line", line.clone()),
            ("app_border", line),
            ("app_accent", accent.to_string()),
            ("app_accent2", second.to_string()),
            ("app_on_accent", on_accent.to_string()),
            ("app_danger", danger.to_string()),
            ("panel_title", or(visible("title", 2.2), "@app_fg")),
            ("panel_key", or(visible("hi_fg", 1.6), "@app_accent")),
            ("graph_low", or(visible("cpu_start", 1.4), "@app_accent")),
            ("graph_mid", or(visible("cpu_mid", 1.4), "@app_accent")),
            ("graph_high", or(visible("cpu_end", 1.4), "@app_danger")),
            ("box_cpu", or(visible("cpu_box", 1.2), "@app_border")),
            ("box_mem", or(visible("mem_box", 1.2), "@app_border")),
            ("box_proc", or(visible("proc_box", 1.2), "@app_border")),
            ("box_privacy", or(visible("net_box", 1.2), "@app_border")),
        ];
        if let (Some(back), Some(front)) = (get("selected_bg"), get("selected_fg"))
            && back.contrast(front) >= 3.0
        {
            colors.push(("row_selected_bg", back.to_string()));
            colors.push(("row_selected_fg", front.to_string()));
        }
        Self { is_dark, colors }
    }
}

/// "gruvbox_dark_v2" as "Gruvbox dark v2".
pub fn title(name: &str) -> String {
    let name = name.replace(['_', '-'], " ");
    let mut rest = name.chars();
    let first = rest.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(rest).collect()
}

/// Where themes can be, the user's own first. `env` looks up a variable of the environment.
pub fn folders(env: impl Fn(&str) -> Option<String>) -> [PathBuf; 3] {
    [
        config_folder(env).join("btop/themes"),
        "/usr/local/share/btop/themes".into(),
        "/usr/share/btop/themes".into(),
    ]
}

/// The theme files by name, which is the file name without its `ending`: ".theme" for btop's.
/// Sorted; of two with the same name the one in the first folder wins.
pub fn find(folders: &[impl AsRef<Path>], ending: &str) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for folder in folders {
        let files = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut themes: Vec<(String, PathBuf)> = files
            .filter_map(|file| {
                let name = file.file_name().into_string().ok()?;
                Some((name.strip_suffix(ending)?.to_owned(), file.path()))
            })
            .filter(|(name, _)| found.iter().all(|(other, _)| other != name))
            .collect();
        themes.sort();
        found.append(&mut themes);
    }
    found.sort_by_key(|(name, _)| name.to_lowercase());
    found
}

/// A theme name boiled down for comparing: "Gruvbox_dark" and "Gruvbox" both give "gruvbox".
///
/// Only a "dark" at the end goes: "Gruvbox light" stays a different theme.
pub fn plain_name(name: &str) -> String {
    let name = name.to_lowercase();
    let words = name.split(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit());
    let mut words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    if words.len() > 1 {
        words.pop_if(|word| *word == "dark");
    }
    words.concat()
}

#[cfg(test)]
mod tests;

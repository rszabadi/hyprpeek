//! The .desktop files in autostart folders, which most desktops start.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::super::apps::parse_fields;
use super::{Entry, Source};

/// The entries in the `autostart` folders below these. Earlier folders win, as the specification
/// says. `desktops` holds the names of the current desktop.
///
/// Note that Hyprland does not run these itself; they start only if the session uses systemd's
/// XDG autostart generator, uwsm or a tool like dex.
pub fn autostart(folders: &[PathBuf], desktops: &[&str]) -> Vec<Entry> {
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for folder in folders {
        let folder = folder.join("autostart");
        let files = fs::read_dir(&folder).into_iter().flatten();
        let names = files.filter_map(|file| Some(file.ok()?.file_name()));
        let mut names: Vec<OsString> = names.collect();
        names.retain(|name| name.as_encoded_bytes().ends_with(b".desktop"));
        names.sort_unstable();
        for name in names {
            let path = folder.join(&name);
            // Remember the file name even without a usable command: that is how a user file masks
            // a system one.
            if seen.insert(name) {
                entries.extend(parse_entry(&path, desktops));
            }
        }
    }
    entries
}

fn parse_entry(path: &Path, desktops: &[&str]) -> Option<Entry> {
    let text = fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&text);
    let fields = parse_fields(&text);
    let field = |name| fields.get(name).copied().unwrap_or_default();
    let is_here = |name| {
        field(name)
            .split(';')
            .any(|name| desktops.contains(&name) && !name.is_empty())
    };

    let command = without_field_codes(field("Exec"));
    let name = match field("Name") {
        "" => path.file_stem()?.to_string_lossy().into_owned(),
        name => name.to_owned(),
    };
    let anywhere = field("OnlyShowIn").split(';').all(str::is_empty);
    let enabled = !field("Hidden").eq_ignore_ascii_case("true")
        && !field("X-GNOME-Autostart-enabled").eq_ignore_ascii_case("false")
        && (anywhere || is_here("OnlyShowIn"))
        && !is_here("NotShowIn");
    let entry = Entry {
        enabled,
        ..Entry::new(Source::Xdg, name, command)
    };
    (!field("Exec").is_empty()).then_some(entry)
}

/// Without what stands for the files to open, such as %U.
fn without_field_codes(command: &str) -> String {
    let mut parts = command.split('%');
    let mut result = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        if part.starts_with(|c: char| c.is_ascii_alphabetic()) {
            result.truncate(result.trim_end().len());
            result.push_str(&part[1..]);
        } else {
            result.push('%');
            result.push_str(part);
        }
    }
    result
}

#[cfg(test)]
mod tests;

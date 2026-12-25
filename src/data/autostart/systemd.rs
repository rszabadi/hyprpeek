//! Units of the user's own systemd, the ones that `systemctl --user` shows.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::process::getuid;

use super::{Entry, Source};

const PATIENCE: Duration = Duration::from_secs(2);

/// Enabled units; none when systemd cannot be asked.
///
/// `folders` is where units are enabled and changed, the most important one first.
pub fn user_units(folders: &[PathBuf], socket: &Path) -> Vec<Entry> {
    let units = enabled_units(folders);
    if units.is_empty() {
        return Vec::new();
    }
    // When its file is a link to another one, a unit runs under the name of that one.
    let real_name =
        |file: &PathBuf| Some(file.canonicalize().ok()?.file_name()?.to_str()?.to_owned());
    let real_names: Vec<String> = units.values().filter_map(real_name).collect();
    let names = units.keys().chain(&real_names).map(String::as_str);
    let Some(active) = active_units(socket, &names.collect::<Vec<_>>()) else {
        return Vec::new();
    };
    let entries = units.iter().map(|(unit, file)| {
        let command = unit_command(unit, file, folders);
        let is_active = |name: &String| active.contains(name);
        Entry {
            active: is_active(unit) || real_name(file).as_ref().is_some_and(is_active),
            ..Entry::new(Source::Systemd, unit.clone(), command)
        }
    });
    entries.collect()
}

/// Enabled unit -> its file, from the links that `systemctl enable` makes in these folders.
///
/// systemctl can list them as well, but then systemd reads every unit file there is, which takes it
/// 80 ms, and almost as long again to say what they start.
fn enabled_units(folders: &[PathBuf]) -> BTreeMap<String, PathBuf> {
    let paths_in = |folder: &Path| {
        let entries = fs::read_dir(folder).into_iter().flatten();
        entries.filter_map(|entry| Some(entry.ok()?.path()))
    };
    let name = |path: &Path| Some(path.file_name()?.to_str()?.to_owned());
    let mut links = BTreeMap::new();
    for path in folders.iter().flat_map(|folder| paths_in(folder)) {
        let ending = path.extension().and_then(|ending| ending.to_str());
        if let Some("wants" | "requires" | "upholds") = ending {
            links.extend(paths_in(&path).filter_map(|link| Some((name(&link)?, link))));
        } else if path.is_symlink()
            // It may lead nowhere, while someone has their own version of that unit.
            && let Ok(unit) = path.canonicalize().or_else(|_| fs::read_link(&path))
            && unit.file_name() != path.file_name()
        {
            links.extend(name(&unit).map(|unit| (unit, path))); // a second name counts too
        }
    }
    let units = links.into_iter().filter_map(|(unit, link)| {
        // Someone's own version of a unit goes before the packaged one. If that is a link to
        // /dev/null ("masked"), the unit can't start at all.
        let mut own = folders.iter().map(|folder| folder.join(&unit));
        let file = own
            .find(|path| path.symlink_metadata().is_ok())
            .unwrap_or(link);
        // Templates can't start by themselves. Sockets are plumbing: pipewire.socket only starts
        // pipewire.service once something connects, and that one is listed already.
        let is_shown = file.is_file() && !unit.contains("@.") && !unit.ends_with(".socket");
        is_shown.then_some((unit, file))
    });
    units.collect()
}

/// What a unit starts, as written in its file or in a later change to it (`systemctl edit`).
fn unit_command(unit: &str, file: &Path, folders: &[PathBuf]) -> String {
    let mut changes = Vec::new();
    for folder in folders {
        let entries = fs::read_dir(folder.join(format!("{unit}.d")))
            .into_iter()
            .flatten();
        changes.extend(entries.filter_map(|entry| Some(entry.ok()?.path())));
    }
    changes.retain(|path| path.extension().is_some_and(|ending| ending == "conf"));
    changes.sort_by(|a, b| b.file_name().cmp(&a.file_name())); // the last one counts
    let files = changes.iter().map(PathBuf::as_path).chain([file]);
    let mut commands = files.filter_map(|file| {
        let text = fs::read(file).ok()?;
        parse_exec_start(&String::from_utf8_lossy(&text))
    });
    commands.next().unwrap_or_default()
}

/// The first command in a unit file. An empty "ExecStart=" only takes back an earlier one.
fn parse_exec_start(text: &str) -> Option<String> {
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let value = line.trim_start().strip_prefix("ExecStart");
        let Some(value) = value.and_then(|rest| rest.trim_start().strip_prefix('=')) else {
            continue;
        };
        // Without the signs that mean something to systemd only, as in "ExecStart=-/usr/bin/thing".
        let value = value
            .trim_start()
            .trim_start_matches(['-', '@', ':', '+', '!', '|']);
        if value.trim().is_empty() {
            continue;
        }
        let mut command = value.to_owned();
        while command.ends_with('\\') {
            command.pop();
            command.push(' ');
            command.push_str(lines.next().unwrap_or_default());
        }
        return Some(command.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    None
}

// --- asking systemd --------------------------------------------------------------------

/// Which of these units are active.
///
/// `systemctl is-active` tells the same, over the same socket. But it takes 5 ms to start, and
/// systemd 1 ms to read the files of all units that aren't running. This takes it 0.1 ms.
/// The language is D-Bus: <https://dbus.freedesktop.org/doc/dbus-specification.html>
fn active_units(socket: &Path, units: &[&str]) -> Option<HashSet<String>> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    stream.set_write_timeout(Some(PATIENCE)).ok()?;
    let user = getuid().as_raw().to_string();
    let user: String = user.bytes().map(|digit| format!("{digit:02x}")).collect();
    let mut hello = format!("\0AUTH EXTERNAL {user}\r\nBEGIN\r\n").into_bytes();
    hello.extend(call(units));
    stream.write_all(&hello).ok()?;

    let mut stream = BufReader::new(stream);
    let mut welcome = Vec::new();
    stream
        .by_ref()
        .take(1024)
        .read_until(b'\n', &mut welcome)
        .ok()?;
    if !welcome.starts_with(b"OK ") {
        return None;
    }
    let mut head = [0; 16];
    stream.read_exact(&mut head).ok()?;
    let mut head = Reader {
        bytes: &head,
        at: 4,
    };
    let (body, _serial, fields) = (head.number()?, head.number()?, head.number()?);
    let mut answer = vec![0; fields.next_multiple_of(8).checked_add(body)?];
    stream.read_exact(&mut answer).ok()?;
    if head.bytes[1] != ANSWER {
        return None;
    }
    parse_units(&answer[fields.next_multiple_of(8)..])
}

// Kinds of messages.
const CALL: u8 = 1;
const ANSWER: u8 = 2;

/// The message that asks which of these units are active.
fn call(units: &[&str]) -> Vec<u8> {
    let mut body = Vec::new();
    for list in [&["active", "reloading"], units] {
        let mut texts = Vec::new();
        for text in list {
            put_text(&mut texts, text);
        }
        put_number(&mut body, texts.len());
        body.extend(texts);
    }

    let mut fields = Vec::new();
    for (field, kind, text) in [
        (1, b'o', "/org/freedesktop/systemd1"),
        (2, b's', "org.freedesktop.systemd1.Manager"),
        (3, b's', "ListUnitsByPatterns"),
        (6, b's', "org.freedesktop.systemd1"),
    ] {
        fields.resize(fields.len().next_multiple_of(8), 0);
        fields.extend([field, 1, kind, 0]);
        put_text(&mut fields, text);
    }
    fields.resize(fields.len().next_multiple_of(8), 0);
    fields.extend([8, 1, b'g', 0]); // what is in the body: two lists of texts
    fields.extend(b"\x04asas\0");

    let byte_order = if cfg!(target_endian = "little") {
        b'l'
    } else {
        b'B'
    };
    let mut message = vec![byte_order, CALL, 0, 1];
    put_number(&mut message, body.len());
    put_number(&mut message, 1); // the number of this message
    put_number(&mut message, fields.len());
    message.extend(fields);
    message.resize(message.len().next_multiple_of(8), 0);
    message.extend(body);
    message
}

fn put_number(out: &mut Vec<u8>, number: usize) {
    out.resize(out.len().next_multiple_of(4), 0);
    out.extend((number as u32).to_ne_bytes());
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    put_number(out, text.len());
    out.extend(text.as_bytes());
    out.push(0);
}

/// The names of the units in the answer.
fn parse_units(body: &[u8]) -> Option<HashSet<String>> {
    let mut reader = Reader { bytes: body, at: 0 };
    let length = reader.number()?;
    reader.align(8);
    let end = reader.at + length;
    let mut units = HashSet::new();
    while reader.at < end {
        reader.align(8);
        units.insert(reader.text()?.to_owned());
        // What it is, three kinds of states, what it follows, and its path. Then a job, if any.
        let _unit: [&str; 6] = reader.texts()?;
        let (_job, _kind_and_path) = (reader.number()?, reader.texts::<2>()?);
    }
    Some(units)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let bytes = self.bytes.get(self.at..self.at.checked_add(length)?)?;
        self.at += length;
        Some(bytes)
    }

    fn number(&mut self) -> Option<usize> {
        self.align(4);
        let bytes = self.take(4)?.try_into().ok()?;
        Some(u32::from_ne_bytes(bytes) as usize)
    }

    fn text(&mut self) -> Option<&'a str> {
        let length = self.number()?;
        let text = str::from_utf8(self.take(length)?).ok()?;
        self.take(1)?; // a zero at the end
        Some(text)
    }

    fn texts<const COUNT: usize>(&mut self) -> Option<[&'a str; COUNT]> {
        let mut texts = [""; COUNT];
        for text in &mut texts {
            *text = self.text()?;
        }
        Some(texts)
    }
}

#[cfg(test)]
mod tests;

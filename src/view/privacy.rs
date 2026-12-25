//! The privacy panel: who is recording, who is online, and what starts by itself.

use std::sync::Arc;

use crate::data::autostart::Source;
use crate::data::load::Load;
use crate::data::privacy::network::{NetProgram, Protocol};
use crate::data::privacy::{Kind, MediaUse};
use crate::data::snapshot::Privacy;

use super::rows::{Icon, Key, Place, Row, Tone, Values};
use super::text::size;

const NOT_SEEN: &str = "Programs that grab the screen directly, like gpu-screen-recorder or grim, \
                        only show up here if they record sound too.";
const NETWORK_NOTE: &str = "Speed is what all network cards move together. Connections to this \
                            computer itself are left out";
const OTHERS_NOTE: &str = "Without root, other users' connections have no process";

/// The rows of the panel. `name_of` finds the name of a process.
pub fn rows(privacy: &Privacy, load: &Load, name_of: impl Fn(u32) -> Option<Arc<str>>) -> Vec<Row> {
    vec![
        recording(privacy, name_of),
        network(privacy, load),
        autostart(privacy),
    ]
}

/// How many programs are recording right now.
pub fn active(privacy: &Privacy) -> usize {
    privacy.media.uses.iter().filter(|one| one.active).count()
}

fn heading(place: u8, name: &str, values: Values, rows: Vec<Row>) -> Row {
    let values = Values {
        name: name.into(),
        ..values
    };
    Row::new(Key::Heading(Place(place, 0, String::new())), values).holding(rows)
}

fn recording(privacy: &Privacy, name_of: impl Fn(u32) -> Option<Arc<str>>) -> Row {
    let mut rows: Vec<Row> = Vec::new();
    for one in &privacy.media.uses {
        let row = recording_row(one, &name_of);
        // Two streams of the same program from the same device are one row, active if either is.
        match rows.iter_mut().find(|known| known.key == row.key) {
            Some(known) if one.active => *known = row,
            Some(_) => {}
            None => rows.push(row),
        }
    }
    let active = active(privacy);
    let values = Values {
        detail: if privacy.media.pipewire {
            ""
        } else {
            "PipeWire is not answering"
        }
        .into(),
        info: match active {
            0 => "nothing".into(),
            _ => format!("{active} active"),
        },
        tone: if active > 0 {
            Tone::Recording
        } else {
            Tone::Dim
        },
        tooltip: NOT_SEEN.into(),
        ..Values::default()
    };
    heading(0, "recording", values, rows)
}

fn recording_row(one: &MediaUse, name_of: impl Fn(u32) -> Option<Arc<str>>) -> Row {
    let who = match one.pid {
        Some(pid) => {
            let name = name_of(pid);
            let name = name.as_deref().unwrap_or("unknown process");
            format!("{name}, pid {pid}")
        }
        None => "pid unknown".into(),
    };
    let icon = match one.kind {
        Kind::Camera => "camera-web-symbolic",
        Kind::Screen => "video-display-symbolic",
        Kind::Microphone => "audio-input-microphone-symbolic",
        Kind::DesktopAudio => "audio-speakers-symbolic",
    };
    let paused = if one.active { "" } else { ", paused" };
    let line_break = if one.detail.is_empty() { "" } else { "\n" };
    let values = Values {
        name: one.app.clone(),
        icon: Some(Icon::Named(icon.into())),
        tone: if one.active {
            Tone::Recording
        } else {
            Tone::Dim
        },
        info: format!("{}{paused}", one.kind.label()),
        tooltip: format!("{}{line_break}{who}", one.detail),
        ..Values::default()
    };
    let key = Key::Capture(one.kind, one.app.clone(), one.pid, one.detail.clone());
    Row::new(key, values)
}

fn network(privacy: &Privacy, load: &Load) -> Row {
    let rows = privacy.network.iter().map(program).collect();
    let programs = privacy
        .network
        .iter()
        .filter(|program| program.name.is_some());
    let online = programs
        .filter(|program| !program.remote.is_empty())
        .count();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "bytes per second, never negative"
    )]
    let speed = |(received, sent)| {
        let (received, sent) = (size(received as u64), size(sent as u64));
        format!("↓ {received}/s  ↑ {sent}/s")
    };
    let values = Values {
        detail: load.net_speed.map(speed).unwrap_or_default(),
        info: format!("{online} online"),
        tooltip: NETWORK_NOTE.into(),
        ..Values::default()
    };
    heading(1, "network", values, rows)
}

fn program(program: &NetProgram) -> Row {
    let name: Option<Arc<str>> = program.name.as_deref().map(Into::into);
    let address = |key, text: String, state: &str| {
        let values = Values {
            name: text,
            info: state.into(),
            tone: Tone::Dim,
            ..Values::default()
        };
        Row::new(key, values)
    };
    let remote = program
        .remote
        .iter()
        .map(|&peer| address(Key::Peer(name.clone(), peer), peer.to_string(), "connected"));
    let listening = program.listening.iter().map(|&(protocol, port)| {
        let text = match protocol {
            Protocol::Tcp => format!("tcp :{port}"),
            Protocol::Udp => format!("udp :{port}"),
        };
        address(Key::Port(name.clone(), protocol, port), text, "open")
    });
    let addresses = remote.chain(listening).collect();
    let counts = [
        (program.remote.len(), "conn"),
        (program.listening.len(), "port"),
    ];
    let counts = counts.iter().filter(|(count, _)| *count > 0);
    let counts: Vec<String> = counts
        .map(|(count, what)| format!("{count} {what}"))
        .collect();
    let pids: Vec<String> = program.pids.iter().map(ToString::to_string).collect();
    let values = Values {
        name: name.as_deref().unwrap_or("other users").into(),
        info: counts.join("  "),
        tooltip: match (&name, &pids[..]) {
            (None, _) => OTHERS_NOTE.into(),
            (_, [pid]) => format!("pid {pid}"),
            _ => format!("pids {}", pids.join(", ")),
        },
        ..Values::default()
    };
    Row::new(Key::Program(name), values).holding(addresses)
}

fn autostart(privacy: &Privacy) -> Row {
    let mut running = 0;
    let rows: Vec<Row> = privacy
        .autostart
        .iter()
        .map(|(entry, pids)| {
            let is_running = entry.active || !pids.is_empty();
            running += u64::from(is_running);
            let (source, short) = match entry.source {
                Source::Hyprland => ("Hyprland", "hyprland"),
                Source::Xdg => ("XDG autostart", "xdg"),
                Source::Systemd => ("systemd user unit", "systemd"),
            };
            let values = Values {
                name: entry.name.clone(),
                info: match (is_running, entry.enabled) {
                    (true, _) => "running",
                    (false, true) => "stopped",
                    (false, false) => "disabled",
                }
                .into(),
                tone: if is_running { Tone::Running } else { Tone::Dim },
                tooltip: match entry.command.as_str() {
                    "" => source.into(),
                    command => format!("{short}: {command}"),
                },
                ..Values::default()
            };
            let (name, command) = (entry.name.clone(), entry.command.clone());
            Row::new(Key::Autostart(entry.source, name, command), values)
        })
        .collect();
    let values = Values {
        info: format!("{running} of {} running", rows.len()),
        ..Values::default()
    };
    heading(2, "autostart", values, rows)
}

/// The processes behind a row, to show them in the windows panel.
pub fn pids(privacy: &Privacy, key: &Key) -> Vec<u32> {
    match key {
        Key::Capture(_, _, pid, _) => pid.iter().copied().collect(),
        Key::Program(name) => {
            let mut programs = privacy.network.iter();
            let program = programs.find(|program| program.name.as_deref() == name.as_deref());
            program
                .map(|program| program.pids.clone())
                .unwrap_or_default()
        }
        Key::Autostart(source, name, command) => {
            let mut entries = privacy.autostart.iter();
            let entry = entries.find(|(entry, _)| {
                (entry.source, &entry.name, &entry.command) == (*source, name, command)
            });
            entry.map(|(_, pids)| pids.clone()).unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// What to put next to the title while someone is recording.
pub fn warning(privacy: &Privacy) -> String {
    match active(privacy) {
        0 => String::new(),
        count => format!("● {count} recording"),
    }
}

#[cfg(test)]
mod tests;

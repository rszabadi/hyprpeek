use std::fs;

use super::*;
use crate::data::autostart::list_autostart;
use crate::data::privacy::Media;
use crate::data::testing::Folder;

fn capture(kind: Kind, app: &str, pid: Option<u32>, detail: &str, active: bool) -> MediaUse {
    MediaUse {
        kind,
        pid,
        app: app.into(),
        detail: detail.into(),
        active,
    }
}

fn load(net_speed: Option<(f64, f64)>) -> Load {
    Load {
        cpu: 0.0,
        cores: vec![],
        memory_used: 0,
        memory_cached: 0,
        memory_total: 1,
        swap_used: 0,
        swap_total: 0,
        load_average: [0.0; 3],
        uptime: 0.0,
        frequency_mhz: None,
        temperature: None,
        net_speed,
    }
}

fn privacy() -> Privacy {
    let home = Folder::new();
    home.write(
        "config/autostart/a.desktop",
        "[Desktop Entry]\nName=Sync\nExec=syncer --quiet\n",
    );
    home.write(
        "config/autostart/b.desktop",
        "[Desktop Entry]\nName=Old\nExec=old\nHidden=true\n",
    );
    home.write(
        "config/autostart/c.desktop",
        "[Desktop Entry]\nName=Tray\nExec=tray\n",
    );
    fs::create_dir_all(home.path("empty")).unwrap();
    let entries = list_autostart(|name| {
        let folder = match name {
            "XDG_CONFIG_HOME" => "config",
            _ => "empty",
        };
        Some(home.path(folder).to_str()?.to_owned())
    });
    let entries = entries
        .into_iter()
        .filter(|entry| entry.source == Source::Xdg);
    Privacy {
        media: Media {
            uses: vec![
                capture(Kind::Microphone, "Call", Some(7), "Headset", false),
                capture(Kind::Microphone, "Call", Some(7), "Headset", true),
                capture(Kind::Microphone, "Call", Some(7), "Headset", false),
                capture(Kind::DesktopAudio, "Recorder", None, "", false),
            ],
            pipewire: true,
        },
        network: vec![
            NetProgram {
                name: Some("browser".into()),
                pids: vec![10, 11],
                remote: vec!["1.2.3.4:443".parse().unwrap(), "[::2]:80".parse().unwrap()],
                listening: vec![(Protocol::Udp, 5353)],
            },
            NetProgram {
                name: Some("server".into()),
                pids: vec![20],
                remote: vec![],
                listening: vec![(Protocol::Tcp, 22), (Protocol::Tcp, 80)],
            },
            NetProgram {
                name: None,
                pids: vec![],
                remote: vec!["1.2.3.4:443".parse().unwrap()],
                listening: vec![],
            },
        ],
        autostart: entries
            .map(|entry| {
                let pids = if entry.name == "Sync" {
                    vec![5, 6]
                } else {
                    vec![]
                };
                (entry, pids)
            })
            .collect(),
    }
}

fn all() -> Vec<Row> {
    let name_of = |pid| (pid == 7).then(|| "call-bin".into());
    rows(&privacy(), &load(Some((2048.0, 10.9))), name_of)
}

/// (name, detail, info, tone, tooltip) of what is inside of a row.
fn inside(row: &Row) -> Vec<(&str, &str, Tone, &str)> {
    let rows = row.children.iter().flatten().map(|row| &*row.values);
    rows.map(|v| (&*v.name, &*v.info, v.tone, &*v.tooltip))
        .collect()
}

#[test]
fn recordings_say_who_and_what() {
    let recording = &all()[0];
    let values = &recording.values;
    assert_eq!((&*values.name, &*values.info), ("recording", "1 active"));
    assert_eq!((values.tone, &*values.detail), (Tone::Recording, ""));
    // The same stream twice is one row, and one of the two is active.
    let expected = [
        (
            "Call",
            "microphone",
            Tone::Recording,
            "Headset\ncall-bin, pid 7",
        ),
        (
            "Recorder",
            "desktop audio, paused",
            Tone::Dim,
            "pid unknown",
        ),
    ];
    assert_eq!(inside(recording), expected);
    assert_eq!(warning(&privacy()), "● 1 recording");
}

#[test]
fn nobody_is_recording() {
    let mut privacy = privacy();
    privacy.media.uses.clear();
    privacy.media.pipewire = false;
    let row = &rows(&privacy, &load(None), |_| None)[0];
    assert_eq!((&*row.values.info, row.values.tone), ("nothing", Tone::Dim));
    assert_eq!(row.values.detail, "PipeWire is not answering");
    assert_eq!(row.children, Some(vec![]));
    assert_eq!(warning(&privacy), "");
}

#[test]
fn programs_show_their_connections_and_ports() {
    let network = &all()[1];
    assert_eq!(
        network.values.info,
        "2 online".replace('2', "1"),
        "ports and others don't count"
    );
    assert_eq!(network.values.detail, "↓ 2.0\u{a0}KiB/s  ↑ 10\u{a0}B/s");
    let expected = [
        ("browser", "2 conn  1 port", Tone::Plain, "pids 10, 11"),
        ("server", "2 port", Tone::Plain, "pid 20"),
        ("other users", "1 conn", Tone::Plain, OTHERS_NOTE),
    ];
    assert_eq!(inside(network), expected);
    let browser = &network.children.as_ref().unwrap()[0];
    let expected = [
        ("1.2.3.4:443", "connected", Tone::Dim, ""),
        ("[::2]:80", "connected", Tone::Dim, ""),
        ("udp :5353", "open", Tone::Dim, ""),
    ];
    assert_eq!(inside(browser), expected);
    let speed = &rows(&privacy(), &load(None), |_| None)[1].values.detail;
    assert_eq!(speed, "", "the first sample can't know it");
}

#[test]
fn autostart_says_what_runs() {
    let autostart = &all()[2];
    assert_eq!(autostart.values.info, "1 of 3 running");
    let expected = [
        ("Sync", "running", Tone::Running, "xdg: syncer --quiet"),
        ("Old", "disabled", Tone::Dim, "xdg: old"),
        ("Tray", "stopped", Tone::Dim, "xdg: tray"),
    ];
    assert_eq!(inside(autostart), expected);
}

#[test]
fn every_row_has_its_own_key_and_its_processes() {
    let (rows, privacy) = (all(), privacy());
    let mut found = Vec::new();
    let mut waiting: Vec<&Row> = rows.iter().collect();
    while let Some(row) = waiting.pop() {
        assert!(!found.contains(&&row.key), "{:?} is there twice", row.key);
        found.push(&row.key);
        waiting.extend(row.children.iter().flatten());
    }
    let of = |heading: usize, row: usize| {
        let row: &Row = &rows[heading].children.as_ref().unwrap()[row];
        pids(&privacy, &row.key)
    };
    assert_eq!((of(0, 0), of(0, 1)), (vec![7], vec![]));
    assert_eq!(
        (of(1, 0), of(1, 1), of(1, 2)),
        (vec![10, 11], vec![20], vec![])
    );
    assert_eq!((of(2, 0), of(2, 1)), (vec![5, 6], vec![]));
    assert!(pids(&privacy, &rows[0].key).is_empty());
}

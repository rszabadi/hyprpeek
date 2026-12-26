#![cfg(target_endian = "little")] // like the computer where it was recorded

use std::io::{Read, Write};
use std::net::Shutdown;

use super::super::testing::Server;
use super::*;

/// What a real bus and KWin 6.8.4 sent to `list_windows`, with test windows and KDE's search open.
/// One of the windows closed after it was found.
const RECORDING: &[u8] = include_bytes!("../../../tests/fixtures/kwin-windows");

/// Something that always says the same, and remembers what it was asked.
fn replay(recording: &[u8]) -> Server {
    let recording = recording.to_vec();
    Server::start(move |connection| {
        // Whoever has enough hangs up.
        let _ = connection.write_all(&recording);
        let _ = connection.shutdown(Shutdown::Write);
        let mut asked = Vec::new();
        let _ = connection.read_to_end(&mut asked);
        String::from_utf8_lossy(&asked).into_owned()
    })
}

fn window(id: u64, pid: u32, app_class: &str, title: &str, workspace: &str, number: i64) -> Window {
    Window {
        id,
        pid: Some(pid),
        app_class: app_class.into(),
        title: title.into(),
        workspace: workspace.into(),
        workspace_id: Some(number).filter(|&number| number > 0),
    }
}

#[test]
fn list_windows_reads_what_kwin_says() {
    let server = replay(RECORDING);
    let hyprpeek = "io.github.rszabadi.hyprpeek";

    let expected = vec![
        window(0xad9f95bc11254d7f, 31, "foot", "First one", "Desktop 1", 1),
        // This one is minimized, and the next one an X11 app.
        window(
            0xd1ee3f44317b4278,
            43,
            "foot",
            "Zwei \"quoted\" ü",
            "Desktop 1",
            1,
        ),
        window(0xcf5fed612f9a4860, 53, hyprpeek, "hyprpeek", "Desktop 1", 1),
        window(0xa9ef819a21c24416, 138, "foot", "On two", "Música", 2),
        window(
            0xec03be0717954f40,
            148,
            "foot",
            "Everywhere",
            ALL_WORKSPACES,
            0,
        ),
    ];
    assert_eq!(list_windows(&server.socket), Some(expected));
    // Once for each window, also for the one that closed and the search. And not for a workspace.
    assert_eq!(server.asked()[0].matches("getWindowInfo").count(), 7);
}

#[test]
fn before_plasma_6_7_there_are_no_windows() {
    let mut recording = RECORDING.to_vec();
    let pid = recording.windows(4).position(|part| part == b"pid\0");
    recording[pid.unwrap()] = b'?';

    assert_eq!(list_windows(&replay(&recording).socket), None);
}

#[test]
fn window_actions() {
    let server = replay(RECORDING);
    let id = 0xa9ef819a21c24416;

    assert!(focus_window(&server.socket, id) && close_window(&server.socket, id));
    let asked = server.asked();
    assert!(asked[0].contains("\0Run\0") && asked[0].contains("0_{a9ef819a-21c2-4416-"));
    assert!(asked[1].contains("\0Run\0") && asked[1].contains("1_{a9ef819a-21c2-4416-"));
}

#[test]
fn a_window_that_is_gone_is_reported() {
    let server = replay(RECORDING);

    assert!(!focus_window(&server.socket, 5) && !close_window(&server.socket, 5));
    assert!(!server.asked().concat().contains("\0Run\0"));
}

#[test]
fn a_kwin_that_hangs_up_or_answers_nonsense_gives_no_windows() {
    let last = RECORDING.len() - 1;
    for recording in [
        &[][..],
        b"REJECTED EXTERNAL\r\n",
        b"OK 1\r\nnonsense, but more than sixteen bytes of it",
        &RECORDING[..500],
        &RECORDING[..last],
    ] {
        assert_eq!(list_windows(&replay(recording).socket), None);
    }
    assert!(!focus_window(
        &replay(&RECORDING[..500]).socket,
        0xa9ef819a21c24416
    ));
    assert_eq!(parse_workspaces(b"\x01s\0\0\x02\0\0\0hi\0"), None);
}

#[test]
fn without_kwin_there_are_no_windows() {
    assert_eq!(list_windows(Path::new("/nowhere")), None);
    assert!(!focus_window(Path::new("/nowhere"), 5));
}

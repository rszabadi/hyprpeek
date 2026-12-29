use std::io::{Read, Write};

use super::super::testing::{CLIENTS, Folder, Server};
use super::*;

fn detect(env: &[(&str, &str)]) -> Desktop {
    let find = |name: &str| env.iter().rfind(|(key, _)| *key == name);
    Desktop::detect(|name| Some(find(name)?.1.to_owned()))
}

const X11: [(&str, &str); 2] = [("XDG_SESSION_TYPE", "x11"), ("DISPLAY", ":0")];
/// The DISPLAY is XWayland's.
const WAYLAND: [(&str, &str); 3] = [
    ("XDG_SESSION_TYPE", "wayland"),
    ("DISPLAY", ":0"),
    ("WAYLAND_DISPLAY", "wayland-0"),
];

#[test]
fn detects_the_desktop_and_who_lists_its_windows() {
    let on_x11 = |name| [&X11[..], &[("XDG_CURRENT_DESKTOP", name)]].concat();
    let on_wayland = |name| [&WAYLAND[..], &[("XDG_CURRENT_DESKTOP", name)]].concat();
    let hyprland = ("HYPRLAND_INSTANCE_SIGNATURE", "abc");
    let sway = ("SWAYSOCK", "/run/user/1000/sway-ipc.sock");
    let tty = ("XDG_SESSION_TYPE", "tty");
    let i3 = ("XDG_CURRENT_DESKTOP", "i3");
    let cases = [
        (
            [&on_wayland("Hyprland")[..], &[hyprland]].concat(),
            "Hyprland",
            Some("Hyprland"),
        ),
        (vec![hyprland], "Hyprland", Some("Hyprland")),
        (
            [&on_wayland("sway")[..], &[sway]].concat(),
            "sway",
            Some("sway"),
        ),
        (vec![tty, sway, ("DISPLAY", ":0")], "sway", Some("sway")), // started from a console
        (on_x11("X-Cinnamon"), "Cinnamon", Some("X11")),
        (on_x11("XFCE"), "XFCE", Some("X11")),
        (X11.to_vec(), "X11", Some("X11")),
        (vec![("XDG_SESSION_TYPE", "x11")], "This desktop", None),
        (vec![tty, ("DISPLAY", ":0"), i3], "i3", Some("X11")), // startx
        (vec![("DISPLAY", ":1")], "X11", Some("X11")),
        (
            vec![tty, ("DISPLAY", "localhost:10.0")],
            "This desktop",
            None,
        ), // ssh -X
        (
            vec![tty, ("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-1")],
            "This desktop",
            None,
        ),
        (
            vec![("XDG_SESSION_TYPE", "wayland"), ("DISPLAY", ":0")],
            "This desktop",
            None,
        ),
        (on_wayland("GNOME-Classic:GNOME"), "GNOME-Classic", None),
        (on_x11("KDE"), "KDE", Some("X11")),
        (
            [
                &on_wayland("KDE")[..],
                &[("HYPRLAND_INSTANCE_SIGNATURE", "")],
            ]
            .concat(),
            "KDE",
            Some("KDE"),
        ),
        (vec![], "This desktop", None),
    ];
    for (env, name, windows_from) in cases {
        let desktop = detect(&env);
        assert_eq!(
            (desktop.name.as_str(), desktop.windows_from()),
            (name, windows_from),
            "{env:?}"
        );
    }
}

#[test]
fn only_some_desktops_have_window_buttons() {
    let has_buttons = |env: &[(&str, &str)]| detect(env).has_window_buttons;
    for name in ["X-Cinnamon", "KDE", "XFCE", "ubuntu:GNOME", "Budgie:GNOME"] {
        assert!(has_buttons(&[("XDG_CURRENT_DESKTOP", name)]), "{name}");
    }
    for name in ["Hyprland", "sway:wlroots", "i3", "niri", ""] {
        assert!(!has_buttons(&[("XDG_CURRENT_DESKTOP", name)]), "{name}");
    }
    for tiling in ["HYPRLAND_INSTANCE_SIGNATURE", "SWAYSOCK"] {
        let env = [(tiling, "/nowhere"), ("XDG_CURRENT_DESKTOP", "GNOME")];
        assert!(!has_buttons(&env), "{tiling}");
    }
}

#[test]
fn hyprlands_socket_is_in_the_folder_of_its_instance() {
    let server = Server::start(|connection| {
        let mut request = [0; 100];
        let length = connection.read(&mut request).unwrap();
        let answer = if request.starts_with(b"j/") {
            CLIENTS
        } else {
            "ok"
        };
        connection.write_all(answer.as_bytes()).unwrap();
        String::from_utf8_lossy(&request[..length]).into_owned()
    });
    let runtime = Folder::new();
    runtime.link("hypr/abc/.socket.sock", &server.socket);
    let desktop = detect(&[
        ("XDG_RUNTIME_DIR", runtime.path("").to_str().unwrap()),
        ("HYPRLAND_INSTANCE_SIGNATURE", "abc"),
    ]);

    assert_eq!(desktop.list_windows().unwrap().len(), 5);
    assert!(desktop.focus_window(1) && desktop.close_window(2));
    assert!(server.asked()[1].contains("focus") && server.asked()[2].contains("close"));
    // Without a valid address Hyprland closes the window that has the focus.
    assert!(!desktop.focus_window(0) && !desktop.close_window(0));
    assert_eq!(server.asked().len(), 3);
}

#[test]
fn kde_is_asked_over_the_session_bus() {
    let server = Server::start(|_| String::new()); // hangs up
    let runtime = Folder::new();
    runtime.link("bus", &server.socket);
    let address = format!("unix:path={},guid=8a2c", server.socket.display());
    for bus in [
        ("DBUS_SESSION_BUS_ADDRESS", address.as_str()),
        ("XDG_RUNTIME_DIR", runtime.path("").to_str().unwrap()), // the usual place
    ] {
        let kde = [("XDG_CURRENT_DESKTOP", "KDE"), bus];
        let desktop = detect(&[&WAYLAND[..], &kde].concat());

        // An older Plasma can't say either, and that is nothing to complain about.
        assert_eq!((desktop.list_windows(), desktop.problem()), (None, None));
        assert!(!desktop.focus_window(1) && !desktop.close_window(1));
    }
    assert_eq!(server.asked().len(), 6);
}

#[test]
fn an_unsupported_desktop_has_no_windows_and_no_complaint() {
    let desktop = detect(&[("XDG_CURRENT_DESKTOP", "GNOME")]);

    assert_eq!((desktop.list_windows(), desktop.problem()), (None, None));
    assert!(!desktop.focus_window(1) && !desktop.close_window(1));
}

#[test]
fn a_supported_desktop_that_fails_says_why() {
    let nowhere = [("SWAYSOCK", "/nowhere"), ("XDG_CURRENT_DESKTOP", "sway")];
    let desktop = detect(&nowhere);

    assert_eq!(desktop.list_windows(), None);
    let problem = "sway is not answering, so processes are not grouped by window";
    assert_eq!(desktop.problem().as_deref(), Some(problem));
}

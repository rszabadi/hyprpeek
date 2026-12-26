use std::process;

use super::super::testing;
use super::*;

// Atoms: the X server hands out the numbers.
const NORMAL: u32 = 300;
const DESKTOP: u32 = 301;
const DOCK: u32 = 302;
const DIALOG: u32 = 303;
const MINE: [u32; 2] = [100, 200];
const ID: u32 = 0x3400076;

fn text(text: &str) -> Property {
    Property::Text(text.into())
}

fn one(number: u32) -> Property {
    Property::Numbers(vec![number])
}

fn firefox() -> Properties {
    Properties {
        kind: one(NORMAL),
        class: text("Navigator\0firefox-esr\0"),
        title: text("Año nuevo — Firefox"),
        desktop: one(1),
        pid: one(100),
    }
}

fn parse_with(properties: &Properties, names: &str, pids: Option<&[(u32, u32)]>) -> Option<Window> {
    let pids = pids.map(|pids| pids.iter().copied().collect());
    let own = |pid| MINE.contains(&pid);
    parse_window(
        ID,
        properties,
        &text(names).texts(),
        &[DESKTOP, DOCK],
        pids.as_ref(),
        own,
    )
}

fn parse(properties: &Properties) -> Window {
    parse_with(properties, "Área de trabajo 1\0Área de trabajo 2\0", None).unwrap()
}

#[test]
fn parse_window_reads_the_fields_we_use() {
    let expected = Window {
        id: 0x3400076,
        pid: Some(100),
        app_class: "firefox-esr".into(),
        title: "Año nuevo — Firefox".into(),
        workspace: "Área de trabajo 2".into(),
        workspace_id: Some(2),
    };

    assert_eq!(parse(&firefox()), expected);
}

#[test]
fn backgrounds_and_panels_are_skipped_and_other_types_are_kept() {
    let kept = |kind| parse_with(&Properties { kind, ..firefox() }, "", None).is_some();

    assert!(!kept(one(DESKTOP)) && !kept(one(DOCK)));
    assert!(kept(one(DIALOG)) && kept(Property::Missing));
}

#[test]
fn a_workspace_without_a_name_gets_its_number() {
    for names in ["", "only the first\0", "first\0\0third\0"] {
        let window = parse_with(&firefox(), names, None).unwrap();

        assert_eq!(
            (window.workspace.as_str(), window.workspace_id),
            ("2", Some(2))
        );
    }
}

#[test]
fn sticky_windows_are_on_all_workspaces() {
    for desktop in [one(0xFFFFFFFF), Property::Missing] {
        let window = parse(&Properties {
            desktop,
            ..firefox()
        });

        assert_eq!(
            (window.workspace.as_str(), window.workspace_id),
            ("All workspaces", None)
        );
    }
}

#[test]
fn a_pid_that_cannot_be_trusted_is_unknown() {
    // 0 and 1 are never an app; 3 is what a Flatpak app reported from inside its sandbox.
    let numbers = [0, 1, 3, 0xFFFFFFFF].map(one);
    let others = [Property::Missing, Property::Numbers(vec![]), text("100")];
    for pid in numbers.into_iter().chain(others) {
        assert_eq!(parse(&Properties { pid, ..firefox() }).pid, None);
    }
}

#[test]
fn the_x_server_knows_the_pid_better_than_the_app() {
    let pid = |claimed, known: &[(u32, u32)]| {
        let properties = Properties {
            pid: claimed,
            ..firefox()
        };
        parse_with(&properties, "", Some(known)).unwrap().pid
    };

    assert_eq!(pid(one(3), &[(ID, 200)]), Some(200)); // from inside a sandbox
    assert_eq!(pid(Property::Missing, &[(ID, 200)]), Some(200));
    assert_eq!(pid(one(100), &[(ID, 999)]), None); // someone else's process: the same rule as before
    assert_eq!(pid(one(100), &[]), None); // a program on another computer that claims pid 100
}

#[test]
fn pid_1_is_never_trusted_even_if_it_is_ours() {
    // Inside a container it can be.
    let properties = Properties {
        pid: one(1),
        ..firefox()
    };

    assert_eq!(
        parse_window(1, &properties, &[], &[], None, |_| true)
            .unwrap()
            .pid,
        None
    );
}

#[test]
fn own_processes() {
    assert!(is_own_process(process::id()));
    assert!(!is_own_process(0xFFFFFFFF)); // more than a pid can be
}

#[test]
fn missing_or_broken_properties_leave_blanks() {
    let nothing = Properties {
        kind: Property::Missing,
        class: Property::Missing,
        title: Property::Missing,
        desktop: Property::Missing,
        pid: Property::Missing,
    };
    let window = parse(&nothing);
    assert_eq!(
        (window.app_class.as_str(), window.title.as_str(), window.pid),
        ("", "", None)
    );

    let old = Properties {
        class: text("xterm\0"),
        ..firefox()
    };
    assert_eq!(parse(&old).app_class, "xterm");
    let latin = Property::Text(b"caf\xe9\0junk".into());
    let broken = Properties {
        class: one(1),
        title: latin,
        ..firefox()
    };
    assert_eq!(parse(&broken).title, "caf\u{fffd}");
}

#[test]
fn parse_display_only_takes_this_computer() {
    assert_eq!(parse_display(":0"), Some(0));
    assert_eq!(parse_display(":12.0"), Some(12));
    for other in ["", ":", ":x", ":0.1", "localhost:10.0", "wayland-1"] {
        assert_eq!(parse_display(other), None, "{other}");
    }
}

/// A line of an xauth file.
fn cookie(family: u16, host: &str, display: &str, kind: &[u8], cookie: &[u8]) -> Vec<u8> {
    let mut line = family.to_be_bytes().to_vec();
    for part in [host.as_bytes(), display.as_bytes(), kind, cookie] {
        line.extend((part.len() as u16).to_be_bytes());
        line.extend(part);
    }
    line
}

#[test]
fn find_cookie_picks_the_one_for_this_display() {
    let (local, internet, any) = (256, 0, 65535);
    let file = [
        cookie(internet, "laptop", "0", COOKIE, b"wrong kind of address"),
        cookie(local, "laptop", "1", COOKIE, b"other display"),
        cookie(local, "laptop", "0", b"XDM-AUTHORIZATION-1", b"other kind"),
        cookie(local, "old-name", "0", COOKIE, b"old"),
        cookie(local, "laptop", "0", COOKIE, b"right"),
    ]
    .concat();

    assert_eq!(find_cookie(&file, 0, "laptop"), Some(&b"right"[..]));
    assert_eq!(find_cookie(&file, 0, "new-name"), Some(&b"old"[..]));
    assert_eq!(find_cookie(&file, 2, "laptop"), None);
    assert_eq!(
        find_cookie(&file[..file.len() - 1], 0, "laptop"),
        Some(&b"old"[..])
    ); // cut off
    let everywhere = cookie(any, "", "", COOKIE, b"any");
    assert_eq!(find_cookie(&everywhere, 7, "laptop"), Some(&b"any"[..]));
    assert_eq!(find_cookie(b"", 0, "laptop"), None);
}

// --- with an X server ------------------------------------------------------------------

const ROOT: u32 = 0x500;
const EDITOR: u32 = 0x200001;
const PANEL: u32 = 0x400001;
const CLOSING: u32 = 0x600001;
const STRANGER: u32 = 0x800001;
/// The first id that the X server gives us.
const OWN: u32 = 0xA00000;
const TIME: u32 = 4711;

/// What the X server below says when asked for a property: (type, format, value).
fn property(window: u32, name: &str, atom: impl Fn(&str) -> u32) -> Option<(u32, u8, Vec<u8>)> {
    let numbers = |numbers: &[u32]| Some((6, 32, bytes(numbers)));
    let text = |text: &str| Some((31, 8, text.as_bytes().to_vec()));
    match (window, name) {
        (ROOT, "_NET_CLIENT_LIST") => numbers(&[EDITOR, PANEL, CLOSING, STRANGER]),
        (ROOT, "_NET_DESKTOP_NAMES") => text("Uno\0Dos\0"),
        (PANEL, "_NET_WM_WINDOW_TYPE") => numbers(&[atom("_NET_WM_WINDOW_TYPE_DOCK")]),
        (EDITOR, "WM_CLASS") => text("editor\0Editor\0"),
        (EDITOR, "_NET_WM_NAME") => text("notes.txt"), // 9 bytes: not a multiple of 4
        (EDITOR, "_NET_WM_DESKTOP") => numbers(&[1]),
        (EDITOR | STRANGER, "_NET_WM_PID") => numbers(&[process::id()]),
        _ => None,
    }
}

/// An X server with four windows. It writes down the messages for the window manager.
fn x_server(cookie: &'static [u8], with_resources: bool) -> testing::Server {
    testing::Server::start(move |stream| {
        let mut read = |length: usize| {
            let mut bytes = vec![0; length];
            stream.read_exact(&mut bytes).ok().map(|()| bytes)
        };
        let hello = read(12).unwrap();
        assert_eq!((short(&hello, 2), short(&hello, 4)), (Some(11), Some(0)));
        let name = read(usize::from(short(&hello, 6).unwrap()).next_multiple_of(4)).unwrap();
        let key = read(usize::from(short(&hello, 8).unwrap()).next_multiple_of(4)).unwrap();
        assert!(key.is_empty() || name.starts_with(COOKIE));
        if !key.starts_with(cookie) {
            stream
                .write_all(&[0, 2, 11, 0, 0, 0, 1, 0, b'n', b'o', 0, 0])
                .unwrap();
            return "refused".into();
        }
        // The maker is "Maker", there are two picture formats, and then comes the screen.
        let mut greeting = bytes(&[1, OWN, 0x1FFFFF, 0]);
        greeting.extend([5u16.to_ne_bytes(), 0xFFFFu16.to_ne_bytes()].concat());
        greeting.extend([1, 2, 0, 0, 32, 32, 8, 255, 0, 0, 0, 0]);
        greeting.extend(b"Maker\0\0\0");
        greeting.extend([0; 16]);
        greeting.extend(bytes(&[ROOT, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        let length = (greeting.len() / 4) as u16;
        stream
            .write_all(&[&[1, 0, 11, 0, 0, 0][..], &length.to_ne_bytes(), &greeting].concat())
            .unwrap();

        let mut atoms: Vec<String> = Vec::new();
        let mut told = Vec::new();
        loop {
            let mut head = [0; 4];
            if stream.read_exact(&mut head).is_err() {
                return told.join(", "); // it hung up
            }
            let mut body = vec![0; usize::from(short(&head, 2).unwrap()) * 4 - 4];
            stream.read_exact(&mut body).unwrap();
            let field = |i: usize| number(&body, i * 4).unwrap();
            let mut answer = [0; 32];
            answer[0] = 1;
            let mut put =
                |at: usize, value: u32| answer[at..at + 4].copy_from_slice(&value.to_ne_bytes());
            let mut rest = Vec::new();
            match head[0] {
                16 => {
                    // InternAtom
                    let length = usize::from(short(&body, 0).unwrap());
                    atoms.push(String::from_utf8(body[4..4 + length].to_vec()).unwrap());
                    put(8, 100 + atoms.len() as u32);
                }
                98 => {
                    // QueryExtension
                    assert_eq!(body[4..14], *b"X-Resource");
                    put(8, u32::from_ne_bytes([with_resources.into(), 150, 0, 0]));
                }
                20 if field(0) == CLOSING => answer[0] = 0,
                20 => {
                    // GetProperty, of any type and from its start
                    assert_eq!((field(2), field(3)), (0, 0));
                    // News that nobody asked for may come at any time.
                    stream.write_all(&[34; 32]).unwrap();
                    let atom = |name: &str| {
                        101 + atoms.iter().position(|atom| atom == name).unwrap() as u32
                    };
                    let name = &atoms[field(1) as usize - 101];
                    if let Some((kind, format, value)) = property(field(0), name, atom) {
                        put(16, (value.len() / (usize::from(format) / 8)) as u32);
                        put(8, kind);
                        put(4, value.len().div_ceil(4) as u32);
                        rest = value;
                        rest.resize(rest.len().next_multiple_of(4), 0xFF);
                        answer[1] = format;
                    }
                }
                150 => {
                    assert_eq!(head[1], 4); // QueryClientIds
                    assert_eq!(body[..12], bytes(&[4, EDITOR, 2]));
                    // One program with a pid, and one without: it is on another computer.
                    rest = bytes(&[0x800000, 2, 0, 0x200000, 2, 4, process::id()]);
                    put(4, rest.len() as u32 / 4);
                    put(8, 2);
                }
                25 => {
                    // SendEvent, with a ClientMessage
                    assert_eq!((field(0), field(1)), (ROOT, 0x180000));
                    assert_eq!(body[8..12], [33, 32, 0, 0]);
                    assert_eq!(body[28..], [0; 12]);
                    let name = &atoms[field(4) as usize - 101];
                    told.push(format!("{name} {:#x} {} {}", field(3), field(5), field(6)));
                    continue; // this one has no answer
                }
                // Our own window, only to be told about a change with the time.
                1 => {
                    // CreateWindow: 1x1, not to be drawn on, with news about its properties
                    let expected = [OWN, ROOT, 0, 0x10001, 0, 0, 0x800, 0x400000];
                    assert_eq!(body, bytes(&expected));
                    continue;
                }
                18 => {
                    // ChangeProperty, answered with PropertyNotify
                    assert_eq!((field(0), field(4)), (OWN, 0));
                    assert_eq!(body[12..16], [8, 0, 0, 0]); // in units of 8 bits
                    answer[0] = 28;
                    answer[4..16].copy_from_slice(&bytes(&[OWN, field(1), TIME]));
                }
                4 => {
                    // DestroyWindow
                    assert_eq!(field(0), OWN);
                    continue;
                }
                43 => {} // GetInputFocus
                kind => panic!("request {kind}"),
            }
            stream.write_all(&[&answer[..], &rest].concat()).unwrap();
        }
    })
}

fn connect(server: &testing::Server) -> Server {
    Server {
        socket: server.socket.clone(),
        display: 0,
        cookies: "/nowhere".into(),
        connection: Mutex::new(None),
    }
}

#[test]
fn list_windows_from_an_x_server() {
    for with_resources in [true, false] {
        let fake = x_server(b"", with_resources);
        let server = connect(&fake);
        let windows = server.list_windows().unwrap();

        let [editor, stranger] = windows.as_slice() else {
            panic!("{windows:?}"); // not the panel, and not the one that closed
        };
        let expected = Window {
            id: EDITOR.into(),
            pid: Some(process::id()),
            app_class: "Editor".into(),
            title: "notes.txt".into(),
            workspace: "Dos".into(),
            workspace_id: Some(2),
        };
        assert_eq!(*editor, expected);
        // What it claims only counts when the X server can't say it better.
        assert_eq!(stranger.pid.is_none(), with_resources);
        assert_eq!(server.list_windows().unwrap(), windows);
        drop(server);
        assert_eq!(fake.asked().len(), 1); // both over the same connection
    }
}

#[test]
fn window_actions_tell_the_window_manager() {
    let fake = x_server(b"", true);
    let server = connect(&fake);

    assert!(server.focus_window(EDITOR.into()));
    assert!(server.close_window(EDITOR.into()));
    assert!(!server.close_window(0x999)); // there is no such window
    assert!(!server.focus_window(u64::MAX));
    drop(server);
    assert_eq!(
        fake.asked(),
        ["_NET_ACTIVE_WINDOW 0x200001 2 4711, _NET_CLOSE_WINDOW 0x200001 4711 2"]
    );
}

#[test]
fn a_locked_display_needs_the_cookie() {
    let fake = x_server(b"secret", true);
    let mut server = connect(&fake);
    assert_eq!(server.list_windows(), None);

    let folder = testing::Folder::new();
    server.cookies = folder.path("cookies");
    fs::write(&server.cookies, cookie(256, "", "0", COOKIE, b"secret")).unwrap();
    assert!(server.list_windows().is_some());
}

#[test]
fn without_an_x_server_there_are_no_windows() {
    let server = Server {
        socket: "/nowhere".into(),
        ..Server::new(":0", "/nowhere".into()).unwrap()
    };

    assert_eq!(server.list_windows(), None);
    assert!(!server.focus_window(1));
}

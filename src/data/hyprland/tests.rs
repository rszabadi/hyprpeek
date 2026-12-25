use super::super::testing::{CLIENTS, Server};
use super::*;

#[test]
fn parse_clients_reads_the_fields_we_use() {
    let windows = parse_clients(CLIENTS).unwrap();

    assert_eq!(
        windows[0],
        Window {
            id: 0x55d0a1b2c3d0,
            pid: Some(100),
            app_class: "kitty".into(),
            title: "nvim src/main.rs".into(),
            workspace: "1".into(),
            workspace_id: Some(1),
        }
    );
    assert_eq!(windows[1].title, "Arch Wiki — \"Hyprland\" & friends <3");
    let pids: Vec<_> = windows.iter().map(|w| w.pid).collect();
    assert_eq!(pids, [Some(100), Some(200), Some(200), Some(999), None]);
}

#[test]
fn parse_clients_handles_workspaces_without_a_number_and_missing_class() {
    let windows = parse_clients(CLIENTS).unwrap();
    let (special, x11) = (&windows[3], &windows[4]);

    assert_eq!(special.workspace, "special:magic");
    assert_eq!(special.workspace_id, None);
    assert_eq!(x11.app_class, "legacy-x11-tool");
    assert_eq!(x11.title, "Legacy X11 tool");
}

#[test]
fn parse_clients_accepts_the_older_workspace_shape() {
    let old = r#"[{"address": "0x1", "workspace": {"id": -98, "name": "special:magic"}, "class": "foot", "title": "~", "pid": 7}]"#;
    let windows = parse_clients(old).unwrap();

    assert_eq!(windows[0].workspace, "special:magic");
    assert_eq!(windows[0].workspace_id, Some(-98));
    assert_eq!((windows[0].id, windows[0].pid), (1, Some(7)));
}

#[test]
fn parse_clients_rejects_anything_that_is_not_a_window_list() {
    for answer in ["", "unknown request", "{\"error\": \"x\"}", "[1, 2]"] {
        assert_eq!(parse_clients(answer), None, "{answer}");
    }
    assert_eq!(parse_clients("[]"), Some(vec![]));
}

/// Something that answers like Hyprland does: with one text for each request, and then hangs up.
fn hyprland(answers: &'static [&'static str]) -> Server {
    let mut answers = answers.iter();
    Server::start(move |connection| {
        let mut request = [0; 1024];
        let length = connection.read(&mut request).unwrap();
        let answer = answers.next().copied().unwrap_or_default();
        connection.write_all(answer.as_bytes()).unwrap();
        String::from_utf8_lossy(&request[..length]).into_owned()
    })
}

#[test]
fn list_windows_asks_for_the_clients() {
    let server = hyprland(&[CLIENTS]);

    assert_eq!(list_windows(&server.socket), parse_clients(CLIENTS));
    assert_eq!(server.asked(), ["j/clients"]);
}

#[test]
fn without_hyprland_there_are_no_windows() {
    assert_eq!(list_windows(Path::new("/nowhere")), None);
    assert!(!focus_window(Path::new("/nowhere"), 1));
    assert_eq!(list_windows(&hyprland(&[""]).socket), None); // it hung up without a word
}

#[test]
fn focus_window_uses_the_lua_dispatcher() {
    let server = hyprland(&["ok\n"]);

    assert!(focus_window(&server.socket, 0x55bf7f7953e0));
    assert_eq!(
        server.asked(),
        ["/dispatch hl.dsp.focus({ window = \"address:0x55bf7f7953e0\" })"]
    );
}

#[test]
fn close_window_falls_back_to_the_classic_syntax() {
    let server = hyprland(&["Invalid dispatcher\n", "ok\n"]); // the answer with a hyprland.conf

    assert!(close_window(&server.socket, 0xabc));
    assert_eq!(server.asked()[1], "/dispatch closewindow address:0xabc");
}

#[test]
fn a_window_that_is_gone_is_reported() {
    let server = hyprland(&["error: no such window", "Invalid dispatcher"]);

    assert!(!focus_window(&server.socket, 0xabc));
}

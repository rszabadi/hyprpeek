use super::super::testing::Server;
use super::*;

/// Real output of sway 1.10.1, with test windows.
const TREE: &str = include_str!("../../../tests/fixtures/sway-tree.json");

fn tree(node: &str, name: &str, num: i32) -> String {
    let workspace = format!(
        r#"{{"type": "workspace", "name": "{name}", "num": {num}, "nodes": [{node}], "floating_nodes": []}}"#
    );
    format!(r#"{{"type": "root", "nodes": [{{"type": "output", "nodes": [{workspace}]}}]}}"#)
}

fn window(id: u64, pid: u32, app_class: &str, title: &str, workspace: &str, number: i64) -> Window {
    Window {
        id,
        pid: Some(pid).filter(|&pid| pid > 0),
        app_class: app_class.into(),
        title: title.into(),
        workspace: workspace.into(),
        workspace_id: Some(number).filter(|&number| number > 0),
    }
}

#[test]
fn parse_tree_reads_tiled_floating_and_hidden_windows() {
    let expected = vec![
        window(6, 327956, "org.example.Editor", "notes.txt", "1", 1),
        window(11, 327970, "org.example.Player", "Song – Artist", "1", 1),
        window(9, 327971, "org.example.Notes", "Pinned", "1", 1),
        window(5, 327956, "org.example.Editor", "todo.txt", "3", 3),
        window(8, 327971, "org.example.Notes", "Named", "web", 0),
        window(10, 327971, "org.example.Notes", "Scratch", "Scratchpad", 0), // hidden: always last
    ];

    assert_eq!(parse_tree(TREE), Some(expected));
}

#[test]
fn parse_tree_looks_inside_containers() {
    let foot = r#"{"type": "con", "id": 9, "pid": 100, "app_id": "foot", "name": "~", "nodes": [], "floating_nodes": []}"#;
    let tabbed = format!(
        r#"{{"type": "con", "id": 8, "name": null, "nodes": [{{"type": "con", "id": 7, "nodes": [{foot}]}}]}}"#
    );

    let expected = vec![window(9, 100, "foot", "~", "2: web", 2)];
    assert_eq!(parse_tree(&tree(&tabbed, "2: web", 2)), Some(expected));
}

#[test]
fn parse_tree_reads_the_class_of_x11_apps() {
    // Shaped after sway-ipc(7), not real output.
    let xterm = r#"{"type": "con", "id": 9, "pid": 0, "app_id": null, "name": null, "window_properties": {"class": "XTerm"}}"#;

    let expected = vec![window(9, 0, "XTerm", "", "1", 1)];
    assert_eq!(parse_tree(&tree(xterm, "1", 1)), Some(expected));
}

#[test]
fn parse_tree_rejects_anything_that_is_not_a_tree() {
    for answer in ["", "Unable to connect", "[]", "{\"success\": false}"] {
        assert_eq!(parse_tree(answer), None, "{answer}");
    }
}

fn message(kind: u32, text: &str) -> Vec<u8> {
    let length = (text.len() as u32).to_ne_bytes();
    [MAGIC, &length[..], &kind.to_ne_bytes(), text.as_bytes()].concat()
}

/// Something that speaks sway's protocol and always gives the same answer.
fn sway(answer: Vec<u8>) -> Server {
    Server::start(move |connection| {
        let mut header = [0; 14];
        connection.read_exact(&mut header).unwrap();
        assert_eq!(header[..6], *MAGIC);
        let number = |at: usize| u32::from_ne_bytes(header[at..at + 4].try_into().unwrap());
        let mut text = vec![0; number(6) as usize];
        connection.read_exact(&mut text).unwrap();
        connection.write_all(&answer).unwrap();
        format!("{} {}", number(10), String::from_utf8_lossy(&text))
    })
}

#[test]
fn list_windows_reads_the_tree_from_the_socket() {
    let server = sway(message(4, TREE));

    assert_eq!(list_windows(&server.socket), parse_tree(TREE));
    assert_eq!(server.asked(), ["4 "]);
}

#[test]
fn window_actions() {
    let server = sway(message(0, "[{\"success\": true}]"));

    assert!(focus_window(&server.socket, 5) && close_window(&server.socket, 5));
    assert_eq!(server.asked(), ["0 [con_id=5] focus", "0 [con_id=5] kill"]);
}

#[test]
fn a_window_that_is_gone_is_reported() {
    let answer = r#"[{"success": false, "parse_error": false, "error": "No matching node."}]"#;

    assert!(!focus_window(&sway(message(0, answer)).socket, 5));
}

#[test]
fn a_sway_that_hangs_up_or_answers_nonsense_gives_no_windows() {
    let cut_off = message(4, TREE)[..500].to_vec();
    for answer in [vec![], b"i3-".to_vec(), message(4, "{}"), cut_off] {
        let server = sway(answer);

        assert_eq!(list_windows(&server.socket), None);
        assert!(!focus_window(&server.socket, 5));
    }
}

#[test]
fn without_sway_there_are_no_windows() {
    assert_eq!(list_windows(Path::new("/nowhere")), None);
    assert!(!focus_window(Path::new("/nowhere"), 5));
}

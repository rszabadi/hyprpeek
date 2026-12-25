//! Windows on sway, over the socket that its `swaymsg` command uses too, see sway-ipc(7).

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use super::json::Json;
use super::windows::Window;

/// Where hidden windows are, as a workspace name.
pub const SCRATCHPAD: &str = "Scratchpad";
const SCRATCHPAD_NAME: &str = "__i3_scratch"; // sway's own name for it
const PATIENCE: Duration = Duration::from_secs(2);

// What a message asks for.
const RUN_COMMAND: u32 = 0;
const GET_TREE: u32 = 4;
// In front of every message, both ways, with its length and its type after it.
const MAGIC: &[u8; 6] = b"i3-ipc";

/// Parse sway's tree, as `swaymsg -t get_tree` prints it. None for anything else.
///
/// Everything is a node in one tree: screens hold workspaces, which hold windows or
/// containers with more windows. Only windows have a pid. Panels are not in it.
fn parse_tree(text: &str) -> Option<Vec<Window>> {
    let root = Json::parse(text)?;
    if root.get("type").text() != Some("root") {
        return None;
    }
    let mut windows = Vec::new();
    collect_windows(&root, "", None, &mut windows);
    // sway puts the scratchpad first. An app counts as being where its first window is, so hidden ones go last.
    windows.sort_by_key(|window| window.workspace == SCRATCHPAD);
    Some(windows)
}

/// `workspace` and `number` say where the node is.
fn collect_windows(node: &Json, workspace: &str, number: Option<i64>, windows: &mut Vec<Window>) {
    let (mut workspace, mut number) = (workspace, number);
    if node.get("type").text() == Some("workspace") {
        workspace = match node.get("name").text().unwrap_or_default() {
            SCRATCHPAD_NAME => SCRATCHPAD,
            name => name,
        };
        // -1: a workspace with only a name.
        number = node.get("num").whole_number().filter(|&number| number >= 0);
    }
    if *node.get("pid") != Json::Null {
        // X11 apps have no app_id, their class is in window_properties.
        let x11_class = node.get("window_properties").get("class").text();
        let pid = node.get("pid").whole_number().filter(|&pid| pid > 0);
        windows.push(Window {
            id: node.get("id").whole_number().unwrap_or(0) as u64,
            pid: pid.and_then(|pid| pid.try_into().ok()),
            app_class: node
                .get("app_id")
                .text()
                .or(x11_class)
                .unwrap_or_default()
                .into(),
            title: node.get("name").text().unwrap_or_default().into(),
            workspace: workspace.into(),
            workspace_id: number,
        });
    }
    let children = [node.get("nodes"), node.get("floating_nodes")];
    for child in children.into_iter().flat_map(Json::items) {
        collect_windows(child, workspace, number, windows);
    }
}

/// Send sway one message and return its answer.
fn ask(socket: &Path, kind: u32, text: &str) -> io::Result<String> {
    let mut connection = UnixStream::connect(socket)?;
    connection.set_read_timeout(Some(PATIENCE))?;
    let length = (text.len() as u32).to_ne_bytes();
    let message = [MAGIC, &length[..], &kind.to_ne_bytes(), text.as_bytes()];
    connection.write_all(&message.concat())?;
    let mut header = [0; 14];
    connection.read_exact(&mut header)?;
    let [.., a, b, c, d, _, _, _, _] = header;
    let mut answer = vec![0; u32::from_ne_bytes([a, b, c, d]) as usize];
    connection.read_exact(&mut answer)?;
    Ok(String::from_utf8_lossy(&answer).into_owned())
}

/// The current windows, or None when sway cannot be asked.
pub(super) fn list_windows(socket: &Path) -> Option<Vec<Window>> {
    parse_tree(&ask(socket, GET_TREE, "").ok()?)
}

fn command(socket: &Path, id: u64, command: &str) -> bool {
    let answer = ask(socket, RUN_COMMAND, &format!("[con_id={id}] {command}")).unwrap_or_default();
    let results = Json::parse(&answer).unwrap_or(Json::Null);
    let success = |result: &Json| *result.get("success") == Json::Bool(true);
    results.items().first().is_some_and(success) // false when the window is gone
}

/// Switch to the window's workspace and focus it. A window in the scratchpad comes out of it.
pub(super) fn focus_window(socket: &Path, id: u64) -> bool {
    command(socket, id, "focus")
}

/// Ask a window to close, like its close button would. The app may ask to save first.
pub(super) fn close_window(socket: &Path, id: u64) -> bool {
    command(socket, id, "kill")
}

#[cfg(test)]
mod tests;

//! Windows on Hyprland, over the socket that its `hyprctl` command uses too.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use super::json::Json;
use super::windows::Window;

const PATIENCE: Duration = Duration::from_secs(2);

/// Parse the answer to `clients`. None for anything else.
pub(super) fn parse_clients(text: &str) -> Option<Vec<Window>> {
    let Json::List(clients) = Json::parse(text)? else {
        return None;
    };
    clients.iter().map(parse_client).collect()
}

fn parse_client(client: &Json) -> Option<Window> {
    if !matches!(client, Json::Object(_)) {
        return None;
    }
    let either = |key, other| client.get(key).text().or(client.get(other).text());
    let workspace = client.get("workspace");
    Some(Window {
        id: client
            .get("address")
            .text()
            .and_then(parse_address)
            .unwrap_or(0),
        pid: client
            .get("pid")
            .whole_number()
            .and_then(|pid| pid.try_into().ok()),
        app_class: either("class", "initialClass").unwrap_or_default().into(),
        title: either("title", "initialTitle").unwrap_or_default().into(),
        workspace: workspace.get("name").text().unwrap_or_default().into(),
        workspace_id: workspace.get("id").whole_number(),
    })
}

/// "0x55d0a1b2c3d0" as a number.
fn parse_address(text: &str) -> Option<u64> {
    u64::from_str_radix(text.strip_prefix("0x")?, 16).ok()
}

fn ask(socket: &Path, request: &str) -> io::Result<String> {
    let mut connection = UnixStream::connect(socket)?;
    // Write right away: Hyprland 0.55 stands still, with the whole desktop, until it can read a request.
    connection.write_all(request.as_bytes())?;
    connection.set_read_timeout(Some(PATIENCE))?;
    let mut answer = Vec::with_capacity(16 * 1024);
    connection.read_to_end(&mut answer)?;
    // An app can put anything in its title.
    Ok(String::from_utf8_lossy(&answer).into_owned())
}

/// The current windows, or None when Hyprland cannot be asked.
pub(super) fn list_windows(socket: &Path) -> Option<Vec<Window>> {
    parse_clients(&ask(socket, "j/clients").ok()?)
}

// --- acting on windows -----------------------------------------------------------

/// Run a dispatcher. With a hyprland.lua Hyprland takes Lua, with a hyprland.conf the classic form.
///
/// The wrong form does nothing: Hyprland answers "Invalid dispatcher" or with an error from Lua.
fn dispatch(socket: &Path, lua: &str, classic: &str) -> bool {
    let works =
        |form| ask(socket, &format!("/dispatch {form}")).is_ok_and(|text| text.trim() == "ok");
    works(lua) || works(classic)
}

/// Switch to the window's workspace and focus it.
pub(super) fn focus_window(socket: &Path, address: u64) -> bool {
    dispatch(
        socket,
        &format!("hl.dsp.focus({{ window = \"address:{address:#x}\" }})"),
        &format!("focuswindow address:{address:#x}"),
    )
}

/// Ask a window to close, like its close button would. The app may ask to save first.
pub(super) fn close_window(socket: &Path, address: u64) -> bool {
    dispatch(
        socket,
        &format!("hl.dsp.window.close({{ window = \"address:{address:#x}\" }})"),
        &format!("closewindow address:{address:#x}"),
    )
}

#[cfg(test)]
mod tests;

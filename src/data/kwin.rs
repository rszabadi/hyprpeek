//! Windows on KDE Plasma with Wayland, from KWin, its window manager.
//!
//! KWin has no call that lists the windows. But KDE's search finds them by their title, and KWin
//! answers that part of it. An empty text is in every title, so it finds them all. Whoever knows
//! the id of a window may ask KWin for the rest.

use std::path::Path;

use super::dbus::{self, Call, Connection, Reader, put_text};
use super::windows::{ALL_WORKSPACES, Window};

const SEARCH: [&str; 2] = ["/WindowsRunner", "org.kde.krunner1"];
// What to do with something that was found. Its id comes after that: "0_{1d8cb3be-4c7f-…}".
const GO_TO: &str = "0_";
const CLOSE: &str = "1_";

/// Calls a function of KWin that takes nothing but texts.
fn call<'a>([object, interface]: [&'a str; 2], function: &'a str, texts: &[&str]) -> Call<'a> {
    let mut body = Vec::new();
    for text in texts {
        put_text(&mut body, text);
    }
    Call {
        program: "org.kde.KWin",
        object,
        interface,
        function,
        kinds: &"ss"[..texts.len()],
        body,
    }
}

fn search() -> Call<'static> {
    call(SEARCH, "Match", &[""])
}

/// The ids of the windows in KWin's answer to `search`, the oldest window first.
fn parse_found(body: &[u8]) -> Option<Vec<&str>> {
    let mut reader = Reader::new(body);
    let end = reader.list(8)?;
    let mut ids = Vec::new();
    while reader.at < end {
        reader.align(8);
        let found = reader.text()?;
        reader.skip("ssida{sv}")?; // title, icon, how well it fits, and more for the search
        // It finds the workspaces too, and every window once more for the one that it is on.
        if let Some(id) = found.strip_prefix(GO_TO)
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    Some(ids)
}

/// (id, name) of the workspaces, in their order.
fn parse_workspaces(body: &[u8]) -> Option<Vec<(&str, &str)>> {
    let mut reader = Reader::new(body);
    if reader.kinds()? != "a(uss)" {
        return None;
    }
    let end = reader.list(8)?;
    let mut workspaces = Vec::new();
    while reader.at < end {
        reader.align(8);
        let _position = reader.number()?;
        workspaces.push((reader.text()?, reader.text()?));
    }
    Some(workspaces)
}

/// One window from what KWin knows about it, or Some(None) when there is nothing to list.
/// None before Plasma 6.7: there it leaves out the pid.
fn parse_window(body: &[u8], workspaces: &[(&str, &str)]) -> Option<Option<Window>> {
    let mut reader = Reader::new(body);
    let end = reader.list(8)?;
    if reader.at == end {
        return Some(None); // it closed a moment ago
    }
    let (mut id, mut pid, mut left_out) = (None, None, 0);
    let (mut app_class, mut title, mut workspace) = ("", "", "");
    while reader.at < end {
        reader.align(8);
        match (reader.text()?, reader.kinds()?) {
            ("uuid", "s") => id = short_id(reader.text()?),
            ("pid", "i") => pid = Some(reader.number()?),
            ("resourceClass", "s") => app_class = reader.text()?,
            ("caption", "s") => title = reader.text()?,
            ("desktops", "as") => {
                let end = reader.list(4)?;
                if reader.at < end {
                    workspace = reader.text()?; // it can be on several, one is enough
                }
                reader.at = end;
            }
            ("skipTaskbar" | "skipPager" | "skipSwitcher", "b") => left_out += reader.number()?,
            (_, kinds) => reader.skip(kinds)?,
        }
    }
    let (id, pid) = (id?, pid?);
    // That's a bar, a dock or KDE's search. Hyprland and sway don't call these windows either.
    if left_out == 3 {
        return Some(None);
    }
    let at = workspaces.iter().position(|(id, _)| *id == workspace);
    Some(Some(Window {
        id,
        pid: i32::try_from(pid).ok().map(i32::cast_unsigned),
        app_class: app_class.into(),
        title: title.into(),
        workspace: at.map_or(ALL_WORKSPACES, |at| workspaces[at].1).into(),
        workspace_id: at.map(|at| at as i64 + 1),
    }))
}

/// KWin's ids are twice as long as ours. They are random, so one half is as good as the whole.
fn short_id(id: &str) -> Option<u64> {
    let digits: String = id
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(16)
        .collect();
    u64::from_str_radix(&digits, 16).ok()
}

/// The current windows, or None when KWin doesn't say.
pub(super) fn list_windows(bus: &Path) -> Option<Vec<Window>> {
    let workspaces = call(
        ["/VirtualDesktopManager", "org.freedesktop.DBus.Properties"],
        "Get",
        &["org.kde.KWin.VirtualDesktopManager", "desktops"],
    );
    let (mut kwin, answers) = Connection::open(bus, &[dbus::hello(), search(), workspaces])?;
    let [_, found, workspaces] = &answers[..] else {
        return None;
    };
    let workspaces = parse_workspaces(workspaces)?;
    let about = |id| call(["/KWin", "org.kde.KWin"], "getWindowInfo", &[id]);
    let calls: Vec<Call> = parse_found(found)?.into_iter().map(about).collect();
    let mut windows = Vec::new();
    for answer in kwin.ask(&calls)? {
        windows.extend(parse_window(&answer, &workspaces)?);
    }
    Some(windows)
}

/// None when the window is gone. KWin itself wouldn't tell.
fn run(bus: &Path, action: &str, id: u64) -> Option<()> {
    let (mut kwin, answers) = Connection::open(bus, &[dbus::hello(), search()])?;
    let mut found = parse_found(answers.last()?)?.into_iter();
    let window = found.find(|window| short_id(window) == Some(id))?;
    kwin.ask(&[call(SEARCH, "Run", &[&format!("{action}{window}"), ""])])?;
    Some(())
}

/// Switch to the window's workspace and focus it. A minimized window comes back.
pub(super) fn focus_window(bus: &Path, id: u64) -> bool {
    run(bus, GO_TO, id).is_some()
}

/// Ask a window to close, like its close button would. The app may ask to save first.
pub(super) fn close_window(bus: &Path, id: u64) -> bool {
    run(bus, CLOSE, id).is_some()
}

#[cfg(test)]
mod tests;

//! Which desktop this is, and who can say which windows are open on it.
//!
//! Wayland has no common way to list windows, so each desktop needs its own backend. Everything
//! else in the program works anywhere.

use std::path::PathBuf;

use rustix::process::getuid;

use super::windows::Window;
use super::{hyprland, kwin, sway, x11};

/// Where windows can have buttons to minimize and maximize. Where windows are tiled, those have no use.
const WITH_WINDOW_BUTTONS: [&str; 12] = [
    "Budgie", "Cinnamon", "COSMIC", "DDE", "GNOME", "KDE", "LXDE", "LXQt", "MATE", "Pantheon",
    "Unity", "XFCE",
];

pub struct Desktop {
    /// For messages, e.g. "Cinnamon".
    pub name: String,
    /// Whether the user of this desktop decides which buttons a window has. If not, it's only the
    /// one to close.
    pub has_window_buttons: bool,
    backend: Option<Backend>,
}

/// Who to ask, and where.
enum Backend {
    Hyprland(PathBuf),
    Sway(PathBuf),
    /// Over the session bus.
    Kwin(PathBuf),
    X11(x11::Server),
}

impl Desktop {
    /// The desktop that the environment describes: `env` looks up one of its variables.
    pub fn detect(env: impl Fn(&str) -> Option<String>) -> Self {
        let env = |name| env(name).filter(|value| !value.is_empty());
        let current = env("XDG_CURRENT_DESKTOP").unwrap_or_default();
        // Some say what they are made of too: "ubuntu:GNOME".
        let mut names = current
            .split(':')
            .map(|name| name.strip_prefix("X-").unwrap_or(name));
        let has_buttons = names
            .clone()
            .any(|name| WITH_WINDOW_BUTTONS.contains(&name));
        let name = names.next().unwrap_or_default();
        let named = |fallback: &str, backend| Self {
            name: if name.is_empty() { fallback } else { name }.to_owned(),
            // Not on these two, whatever they are called: some set GNOME there for its programs.
            has_window_buttons: has_buttons
                && !matches!(backend, Some(Backend::Hyprland(_) | Backend::Sway(_))),
            backend,
        };

        let runtime = env("XDG_RUNTIME_DIR");
        let runtime = runtime.unwrap_or_else(|| format!("/run/user/{}", getuid().as_raw()));

        // These two first: they set DISPLAY too, for XWayland.
        if let Some(instance) = env("HYPRLAND_INSTANCE_SIGNATURE") {
            let socket = format!("{runtime}/hypr/{instance}/.socket.sock");
            return named("Hyprland", Some(Backend::Hyprland(socket.into())));
        }
        if let Some(socket) = env("SWAYSOCK") {
            return named("sway", Some(Backend::Sway(socket.into())));
        }
        // startx leaves the type at "tty". A Wayland session also has a DISPLAY, for XWayland.
        let is_x11 = match env("XDG_SESSION_TYPE").as_deref() {
            Some("x11") => true,
            Some("wayland") => false,
            _ => env("WAYLAND_DISPLAY").is_none(),
        };
        if name == "KDE" && !is_x11 {
            // limitation: only a bus with a file, "unix:path=/run/user/1000/bus,guid=…". Without systemd
            // an old dbus-daemon may use a socket that has none ("unix:abstract="), see x11.rs for those.
            let address = env("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
            let path = address.strip_prefix("unix:path=");
            let path = path.and_then(|path| path.split([',', ';']).next());
            let bus = path.map_or_else(|| format!("{runtime}/bus"), str::to_owned);
            return named("KDE", Some(Backend::Kwin(bus.into())));
        }
        let display = env("DISPLAY").filter(|_| is_x11);
        let cookies = || {
            let home = env("HOME").unwrap_or_default();
            env("XAUTHORITY").unwrap_or_else(|| format!("{home}/.Xauthority"))
        };
        match display.and_then(|display| x11::Server::new(&display, cookies().into())) {
            Some(server) => named("X11", Some(Backend::X11(server))),
            None => named("This desktop", None),
        }
    }

    /// Who lists the windows. None when this desktop doesn't.
    pub fn windows_from(&self) -> Option<&'static str> {
        self.backend.as_ref().map(|backend| match backend {
            Backend::Hyprland(_) => "Hyprland",
            Backend::Sway(_) => "sway",
            Backend::Kwin(_) => "KDE",
            Backend::X11(_) => "X11",
        })
    }

    /// The open windows, or None when nobody can say. `problem` tells why.
    pub fn list_windows(&self) -> Option<Vec<Window>> {
        match self.backend.as_ref()? {
            Backend::Hyprland(socket) => hyprland::list_windows(socket),
            Backend::Sway(socket) => sway::list_windows(socket),
            Backend::Kwin(bus) => kwin::list_windows(bus),
            Backend::X11(server) => server.list_windows(),
        }
    }

    /// What to tell the user when there were no windows. None where they aren't supported anyway.
    pub fn problem(&self) -> Option<String> {
        // Before Plasma 6.7 KDE is one of those. And when a newer KWin doesn't answer, nobody sees
        // the message: it is what draws the screen.
        if matches!(self.backend.as_ref()?, Backend::Kwin(_)) {
            return None;
        }
        let name = &self.name;
        Some(format!(
            "{name} is not answering, so processes are not grouped by window"
        ))
    }

    /// Switch to a window's workspace and focus it. False when that didn't work.
    pub fn focus_window(&self, id: u64) -> bool {
        match &self.backend {
            _ if id == 0 => false, // not a valid one
            Some(Backend::Hyprland(socket)) => hyprland::focus_window(socket, id),
            Some(Backend::Sway(socket)) => sway::focus_window(socket, id),
            Some(Backend::Kwin(bus)) => kwin::focus_window(bus, id),
            Some(Backend::X11(server)) => server.focus_window(id),
            None => false,
        }
    }

    /// Ask a window to close, like its close button would. The app may ask to save first.
    pub fn close_window(&self, id: u64) -> bool {
        match &self.backend {
            _ if id == 0 => false, // not a valid one
            Some(Backend::Hyprland(socket)) => hyprland::close_window(socket, id),
            Some(Backend::Sway(socket)) => sway::close_window(socket, id),
            Some(Backend::Kwin(bus)) => kwin::close_window(bus, id),
            Some(Backend::X11(server)) => server.close_window(id),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests;

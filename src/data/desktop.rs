//! Which desktop this is, and who can say which windows are open on it.
//!
//! Wayland has no common way to list windows, so each desktop needs its own backend. Everything
//! else in the program works anywhere.

use std::path::PathBuf;

use rustix::process::getuid;

use super::windows::Window;
use super::{hyprland, sway, x11};

pub struct Desktop {
    /// For messages, e.g. "Cinnamon".
    pub name: String,
    backend: Option<Backend>,
}

/// Who to ask, and where.
enum Backend {
    Hyprland(PathBuf),
    Sway(PathBuf),
    X11(x11::Server),
}

impl Desktop {
    /// The desktop that the environment describes: `env` looks up one of its variables.
    pub fn detect(env: impl Fn(&str) -> Option<String>) -> Self {
        let env = |name| env(name).filter(|value| !value.is_empty());
        let current = env("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let name = current.split(':').next().unwrap_or_default();
        let name = name.strip_prefix("X-").unwrap_or(name);
        let named = |fallback: &str, backend| Self {
            name: if name.is_empty() { fallback } else { name }.to_owned(),
            backend,
        };

        // These two first: they set DISPLAY too, for XWayland.
        if let Some(instance) = env("HYPRLAND_INSTANCE_SIGNATURE") {
            let runtime = env("XDG_RUNTIME_DIR");
            let runtime = runtime.unwrap_or_else(|| format!("/run/user/{}", getuid().as_raw()));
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
            Backend::X11(_) => "X11",
        })
    }

    /// The open windows, or None when nobody can say. `problem` tells why.
    pub fn list_windows(&self) -> Option<Vec<Window>> {
        match self.backend.as_ref()? {
            Backend::Hyprland(socket) => hyprland::list_windows(socket),
            Backend::Sway(socket) => sway::list_windows(socket),
            Backend::X11(server) => server.list_windows(),
        }
    }

    /// What to tell the user when there were no windows. None where they aren't supported anyway.
    pub fn problem(&self) -> Option<String> {
        self.backend.as_ref()?;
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
            Some(Backend::X11(server)) => server.close_window(id),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests;

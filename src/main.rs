//! The `hyprpeek` command: opens the window, or with `--waybar` runs the module for waybar.
//!
//! The window is a program of its own, next to this one. So the module, which runs all day, doesn't
//! carry GTK along (16 MiB), and GTK finds the environment it needs to start quickly.

use std::env;
use std::io::{self, ErrorKind, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};

use hyprpeek::waybar;

const VERSION: &str = concat!("hyprpeek ", env!("CARGO_PKG_VERSION"), "\n");
const HELP: &str = "\
Task manager for Hyprland: processes grouped by window, plus a privacy view.

Usage: hyprpeek [option]

  --waybar       run as a module for waybar: one line of JSON whenever a
                 program starts or stops recording
  -h, --help     show this help
  -V, --version  show the version

Keys, themes and settings: man hyprpeek
";

fn main() -> ExitCode {
    let option = env::args_os().nth(1);
    let result = match option.as_ref().map(|option| option.to_str()) {
        None => open_window(),
        Some(Some("--waybar")) => waybar::run(),
        Some(Some("-h" | "--help")) => io::stdout().write_all(HELP.as_bytes()),
        Some(Some("-V" | "--version")) => io::stdout().write_all(VERSION.as_bytes()),
        Some(_) => {
            let option = option.unwrap_or_default();
            eprintln!("hyprpeek: there is no {option:?}, see hyprpeek --help");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        // Waybar has quit, or `head` has seen enough.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("hyprpeek: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The list in this variable of the environment, and `value`.
fn with(name: &str, value: &str) -> String {
    match env::var(name) {
        Ok(list) if !list.is_empty() => format!("{list},{value}"),
        _ => value.to_owned(),
    }
}

/// Turns this process into the window's program. Only returns if that didn't work.
fn open_window() -> io::Result<()> {
    let program = env::current_exe()?.with_file_name("hyprpeek-window");
    let mut window = Command::new(&program);
    // Keeps the name it was started with, so the autostart list finds it.
    window.arg0("hyprpeek");
    // GTK reads its own stylesheet and the user's whole icon theme before it asks us anything.
    // Without a theme it does neither: widgets.css and data/icons.rs do that part.
    window.env("GTK_THEME", "Empty");
    // Loading a graphics driver takes longer than all the rest and costs 80 MiB. With this set by the
    // user, it's their choice.
    if env::var_os("GSK_RENDERER").is_none() {
        window.env("GSK_RENDERER", "cairo");
        // On X11 GTK would load the driver anyway.
        window.env("GDK_DISABLE", with("GDK_DISABLE", "gl"));
    }
    // Hyprland blurs what is behind a see-through window by itself. But not once a program knows how to
    // ask for it, and GTK 4.24 only asks when it also calculates a blur of its own: five times the CPU.
    let asks_for_blur = "ext_background_effect_manager_v1";
    window.env(
        "GDK_WAYLAND_DISABLE",
        with("GDK_WAYLAND_DISABLE", asks_for_blur),
    );
    // GTK opens all of GStreamer in case somebody shows a video. Modules for keyboard input lie in the
    // same place, but on Wayland the desktop does that part.
    if env::var_os("WAYLAND_DISPLAY").is_some() && env::var_os("GTK_IM_MODULE").is_none() {
        window.env("GTK_EXE_PREFIX", "/nonexistent");
    }
    let error = window.exec();
    Err(io::Error::other(format!(
        "could not start {}: {error}",
        program.display()
    )))
}

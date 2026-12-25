//! The window. `hyprpeek` starts this program with the environment that makes GTK start quickly.

mod actions;
mod cells;
mod figures;
mod graph;
mod looks;
mod messages;
mod panel;
mod pictures;
mod privacy_view;
mod refresh_button;
mod resources;
mod sampling;
mod table;
mod theme_button;
mod themes;
mod window;
mod windows_view;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::{env, io};

use gtk::prelude::*;
use gtk::{gdk, glib};
use hyprpeek::data::desktop::Desktop;
use hyprpeek::data::state::State;

use looks::Looks;
use themes::Styles;
use window::{MainWindow, Start};

/// Hyprland reports it as the class of the window, and docks find our .desktop file by it.
const APP_ID: &str = "io.github.rszabadi.hyprpeek";

fn main() -> glib::ExitCode {
    // The kernel makes the table of open files bigger in steps, and once a program has threads, each
    // step stops them all for milliseconds. The first sample opens many files: make room right away.
    drop(rustix::io::fcntl_dupfd_cloexec(io::stdin(), 1023));

    let state_file = themes::settings_folder().join("state.json");
    let state = State::load(&state_file);
    let desktop = Arc::new(Desktop::detect(|name| env::var(name).ok()));
    // GTK needs a while to start, which leaves a CPU core free for this.
    let (send_looks, looks) = mpsc::channel();
    let first = sampling::first_sample(desktop.clone(), state.interval, looks);

    glib::set_prgname(Some(APP_ID));
    let display = gtk::init().ok().and_then(|()| gdk::Display::default());
    let Some(display) = display else {
        eprintln!("hyprpeek: there is no display to open a window on");
        return glib::ExitCode::FAILURE;
    };
    let icon_theme = read_small_icon_theme(&display);
    let _ = send_looks.send(Looks::new(icon_theme.clone())); // if that thread is gone, it has said why
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.set_resource_base_path(None); // a place to look for icons too, and there is nothing
    app.set_accels_for_action("window.close", &["<Control>q", "<Control>w"]);
    let start = RefCell::new(Some((desktop, state_file, state, icon_theme, first)));
    // Everything else only borrows the window, so this is what keeps it.
    let open: RefCell<Option<Rc<MainWindow>>> = RefCell::default();
    app.connect_activate(move |app| {
        if let Some((desktop, state_file, state, icon_theme, first)) = start.take() {
            let styles = Styles::new(&display);
            let start = Start {
                desktop,
                state_file,
                state,
                icon_theme,
                styles,
                first,
            };
            open.replace(Some(MainWindow::new(app, start)));
        }
        // Also runs when the app is started a second time: show the window there is.
        if let Some(main) = &*open.borrow() {
            main.window.present();
        }
    });
    app.run()
}

/// GTK lists every file of the icon theme before it shows one icon. Adwaita is small, always there
/// and has all of ours; data/icons.rs finds the icons of the apps in the user's theme.
///
/// Returns the name of that one.
//
// limitation: another icon theme picked while the app runs only shows after a restart.
fn read_small_icon_theme(display: &gdk::Display) -> String {
    let settings = gtk::Settings::for_display(display);
    let theme = settings.gtk_icon_theme_name().unwrap_or_default();
    settings.set_gtk_icon_theme_name(Some("Adwaita"));
    // This makes GTK read it on another thread. Whatever changes the places to look in afterwards, or
    // asks for an icon too early, would make this thread wait for that and read it all again.
    gtk::IconTheme::for_display(display);
    gtk::Window::set_default_icon_name(APP_ID); // or GTK checks whether there is an icon for it
    theme.into()
}

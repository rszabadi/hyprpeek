//! Everything the program knows about the system lives in `data`. It never uses GTK, so it can be
//! tested by itself and could serve a terminal interface just as well. `view` turns that into rows
//! and texts, without GTK too. What needs GTK is only in the program with the window.

pub mod data {
    pub mod apps;
    pub mod autostart;
    pub mod btop_themes;
    pub mod css;
    pub(crate) mod dbus;
    pub mod desktop;
    pub(crate) mod files;
    pub mod gpu;
    pub mod hyprland;
    pub mod icons;
    pub(crate) mod json;
    pub mod kwin;
    pub mod load;
    pub mod privacy;
    pub mod processes;
    pub mod snapshot;
    pub mod state;
    pub mod sway;
    #[cfg(test)]
    pub(crate) mod testing;
    pub mod windows;
    pub mod x11;
}
pub mod view {
    pub mod privacy;
    pub mod rows;
    pub mod text;
    pub mod windows;
}
pub mod waybar;

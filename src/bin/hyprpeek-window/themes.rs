//! Themes: our own stylesheets in themes/, the user's in ~/.config/hyprpeek/themes, and every btop
//! theme installed on the system.
//!
//! A theme only sets colours (@app_*, @graph_*, @box_*, ...) and a corner radius; the layout is in
//! style.css. The user's files count as soon as they are saved, see `watch`.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::Duration;
use std::{env, fs, io};

use gtk::glib::{self, clone};
use gtk::prelude::*;
use gtk::{gdk, gio};
use hyprpeek::data::btop_themes::{self, Color, Palette};
use hyprpeek::data::css::{self, Colors};
use hyprpeek::data::state::config_folder;

/// What the names of btop's themes start with in the settings.
const BTOP_PREFIX: &str = "btop:";
const BTOP_SHAPE: &str = r#"
:root { --app-radius: 6px; }
window, popover { font-family: "JetBrainsMono Nerd Font", "JetBrains Mono", monospace; }
"#;

const STYLE: &str = include_str!("style.css");
const GLASS: &str = include_str!("themes/glass-shape.css");
const CRT: &str = include_str!("themes/crt-shape.css");

/// Name in the settings, name in the menu, whether it is dark, and the stylesheets it is made of.
type Ours = (&'static str, &'static str, bool, [&'static str; 2]);

/// The first one is the default.
const OURS: [Ours; 12] = [
    (
        "crimson",
        "Crimson",
        true,
        ["", include_str!("themes/crimson.css")],
    ),
    (
        "glass",
        "Glass",
        true,
        [GLASS, include_str!("themes/glass.css")],
    ),
    (
        "glass-light",
        "Glass light",
        false,
        [GLASS, include_str!("themes/glass-light.css")],
    ),
    (
        "catppuccin-mocha",
        "Catppuccin Mocha",
        true,
        ["", include_str!("themes/catppuccin-mocha.css")],
    ),
    (
        "catppuccin-latte",
        "Catppuccin Latte",
        false,
        ["", include_str!("themes/catppuccin-latte.css")],
    ),
    (
        "rose-pine",
        "Rosé Pine",
        true,
        ["", include_str!("themes/rose-pine.css")],
    ),
    (
        "rose-pine-dawn",
        "Rosé Pine Dawn",
        false,
        ["", include_str!("themes/rose-pine-dawn.css")],
    ),
    (
        "tokyo-night",
        "Tokyo Night",
        true,
        ["", include_str!("themes/tokyo-night.css")],
    ),
    (
        "gruvbox",
        "Gruvbox",
        true,
        ["", include_str!("themes/gruvbox.css")],
    ),
    (
        "phosphor",
        "Phosphor",
        true,
        [CRT, include_str!("themes/phosphor.css")],
    ),
    (
        "amber",
        "Amber",
        true,
        [CRT, include_str!("themes/amber.css")],
    ),
    (
        "paper",
        "Paper",
        false,
        ["", include_str!("themes/paper.css")],
    ),
];

// Our stylesheet, the theme, and the user's own for this app. All of them go above the user's
// ~/.config/gtk-4.0/gtk.css: many set the colours of all their apps in there, and a light theme
// with someone else's dark background can't be read.
const STYLE_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 1;
const THEME_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 2;
const OWN_PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Its name in the settings.
    pub key: String,
    pub name: String,
    pub is_dark: bool,
    css: String,
    colors: Colors,
    /// None for ours.
    file: Option<PathBuf>,
}

impl Theme {
    fn ours((key, name, is_dark, css): &Ours) -> Self {
        let css = css.concat();
        Self {
            key: (*key).into(),
            name: (*name).into(),
            is_dark: *is_dark,
            colors: css::colors(&css),
            css,
            file: None,
        }
    }

    /// `name` is the file name without ".css".
    fn yours(name: &str, file: &Path, css: String) -> Self {
        let mut theme = Self {
            key: name.into(),
            name: btop_themes::title(name),
            is_dark: true,
            colors: css::colors(&css),
            css,
            file: Some(file.into()),
        };
        if let Some(back) = theme.color(&["app_bg"]) {
            theme.is_dark = Color::new([back.red(), back.green(), back.blue()]).is_dark();
        }
        theme
    }

    /// `name` is the file name without ".theme".
    fn btop(name: &str, file: &Path, text: &str) -> Self {
        let palette = Palette::new(text);
        let colors = palette.colors.iter();
        let colors = colors.map(|(name, value)| format!("@define-color {name} {value};\n"));
        let css = colors.collect::<String>() + BTOP_SHAPE;
        Self {
            key: format!("{BTOP_PREFIX}{name}"),
            name: btop_themes::title(name),
            is_dark: palette.is_dark,
            colors: css::colors(&css),
            css,
            file: Some(file.into()),
        }
    }

    pub fn is_from_btop(&self) -> bool {
        self.key.starts_with(BTOP_PREFIX)
    }

    /// The first of these colours that has a value.
    pub fn color(&self, names: &[&str]) -> Option<gdk::RGBA> {
        static DEFAULTS: LazyLock<Colors> = LazyLock::new(|| css::colors(STYLE));
        let find = |name: &str| {
            let value = self.colors.get(name).or_else(|| DEFAULTS.get(name));
            value.map(String::as_str)
        };
        let mut values = names.iter().filter_map(|name| css::resolve(name, find));
        values.find_map(|value| gdk::RGBA::parse(value).ok())
    }
}

/// Our themes, the default one first. One with the name of the user's own is replaced by that.
pub fn ours(yours: &[Theme]) -> Vec<Theme> {
    let ours = OURS.iter().map(Theme::ours);
    ours.filter(|theme| yours.iter().all(|other| other.key != theme.key))
        .collect()
}

/// The stylesheets in the user's own folder.
pub fn yours() -> Vec<Theme> {
    let files = btop_themes::find(&[themes_folder()], ".css").into_iter();
    let themes = files.filter_map(|(name, path)| Some(Theme::yours(&name, &path, read(&path)?)));
    themes.collect()
}

/// btop ships its own Tokyo Night, Gruvbox and Paper: those are left out, ours stay.
pub fn from_btop() -> Vec<Theme> {
    let ours = OURS.map(|(_, name, ..)| btop_themes::plain_name(name));
    let files = btop_files()
        .into_iter()
        .filter(|(name, _)| !ours.contains(&btop_themes::plain_name(&btop_themes::title(name))));
    let themes = files.filter_map(|(name, path)| Some(Theme::btop(&name, &path, &read(&path)?)));
    themes.collect()
}

fn btop_files() -> Vec<(String, PathBuf)> {
    btop_themes::find(&btop_themes::folders(variable), ".theme")
}

fn read(path: &Path) -> Option<String> {
    let text = fs::read(path).inspect_err(|error| {
        eprintln!("hyprpeek: could not read {}: {error}", path.display());
    });
    Some(String::from_utf8_lossy(&text.ok()?).into_owned())
}

fn variable(name: &str) -> Option<String> {
    env::var(name).ok()
}

/// The folder with this program's settings.
pub fn settings_folder() -> PathBuf {
    config_folder(variable).join("hyprpeek")
}

fn themes_folder() -> PathBuf {
    settings_folder().join("themes")
}

/// The theme that the user picked last, or the default.
pub fn saved() -> Theme {
    let key = fs::read_to_string(settings_folder().join("theme")).unwrap_or_default();
    let key = key.trim();
    // Only that one is read: there can be dozens.
    let named = |files: Vec<(String, PathBuf)>, wanted: &str| {
        let (name, path) = files.into_iter().find(|(name, _)| name == wanted)?;
        let text = read(&path)?;
        Some((name, path, text))
    };
    let found = if let Some(wanted) = key.strip_prefix(BTOP_PREFIX) {
        named(btop_files(), wanted).map(|(name, path, text)| Theme::btop(&name, &path, &text))
    } else {
        let yours = named(btop_themes::find(&[themes_folder()], ".css"), key);
        let yours = yours.map(|(name, path, text)| Theme::yours(&name, &path, text));
        let ours = || OURS.iter().find(|(known, ..)| *known == key);
        yours.or_else(|| ours().map(Theme::ours))
    };
    found.unwrap_or_else(|| Theme::ours(&OURS[0]))
}

fn save(theme: &Theme) {
    let folder = settings_folder();
    let path = folder.join("theme");
    let write = || -> io::Result<()> {
        fs::create_dir_all(&folder)?;
        fs::write(&path, format!("{}\n", theme.key))
    };
    if let Err(error) = write() {
        eprintln!(
            "hyprpeek: could not save the theme to {}: {error}",
            path.display()
        );
    }
}

/// Whether GTK has CSS variables: Ubuntu 24.04 comes with one that doesn't.
fn has_variables() -> bool {
    gtk::check_version(4, 16, 0).is_none()
}

/// The stylesheets in use.
pub struct Styles {
    /// style.css in this folder.
    style: gtk::CssProvider,
    theme: gtk::CssProvider,
    /// The user's style.css.
    own: gtk::CssProvider,
    own_css: RefCell<String>,
    current: RefCell<Theme>,
    /// The first one since the last time that somebody was told.
    mistake: Rc<RefCell<Option<String>>>,
    /// Gets that when the looks have changed.
    tell: RefCell<Option<Tell>>,
    /// Folders with files of the user that are in use.
    watched: RefCell<Vec<(PathBuf, gio::FileMonitor)>>,
    /// The files will be read again in a moment.
    is_waiting: Cell<bool>,
}

type Tell = Box<dyn Fn(Option<&str>)>;

impl Styles {
    /// Ours, the theme that was picked last, and the user's own on top of it.
    pub fn new(display: &gdk::Display) -> Rc<Self> {
        let add = |provider: &gtk::CssProvider, priority| {
            gtk::style_context_add_provider_for_display(display, provider, priority);
        };
        // In place of GTK's own theme, which `hyprpeek` turns off in the environment. The user's
        // ~/.config/gtk-4.0/gtk.css goes above it.
        gtk::Settings::for_display(display).set_gtk_theme_name(Some("Empty"));
        let widgets = gtk::CssProvider::new();
        widgets.load_from_string(include_str!("widgets.css"));
        add(&widgets, gtk::STYLE_PROVIDER_PRIORITY_THEME);
        let styles = Rc::new(Self {
            style: gtk::CssProvider::new(),
            theme: gtk::CssProvider::new(),
            own: gtk::CssProvider::new(),
            own_css: RefCell::default(),
            current: saved().into(),
            mistake: Rc::default(),
            tell: RefCell::default(),
            watched: RefCell::default(),
            is_waiting: Cell::default(),
        });
        for provider in [&styles.style, &styles.theme, &styles.own] {
            styles.note_mistakes_in(provider);
        }
        if has_variables() {
            styles.style.load_from_string(STYLE);
        }
        styles.show_theme();
        styles.read_own();
        styles.fill_in_radius();
        add(&styles.style, STYLE_PRIORITY);
        add(&styles.theme, THEME_PRIORITY);
        add(&styles.own, OWN_PRIORITY);
        styles
    }

    /// The key of the theme in use.
    pub fn current(&self) -> String {
        self.current.borrow().key.clone()
    }

    pub fn pick(&self, theme: &Theme) {
        self.current.replace(theme.clone());
        self.show_theme();
        self.fill_in_radius();
        save(theme);
        self.tell();
    }

    fn show_theme(&self) {
        let theme = self.current.borrow();
        match &theme.file {
            // As a file: it may name pictures that lie next to it, and mistakes have a line in it.
            Some(file) if !theme.is_from_btop() => load(&self.theme, file),
            _ if theme.is_dark => self.theme.load_from_string(&theme.css),
            _ => {
                let less = "@define-color dimming alpha(black, 0.25);\n";
                self.theme.load_from_string(&(less.to_owned() + &theme.css));
            }
        }
    }

    /// Without variables in GTK, our stylesheet gets the value of the only one it uses.
    fn fill_in_radius(&self) {
        const RADIUS: &str = "--app-radius";
        if !has_variables() {
            let (own, theme) = (self.own_css.borrow(), self.current.borrow());
            let mut from_the_top = [own.as_str(), &theme.css, STYLE].into_iter();
            let radius = from_the_top.find_map(|css| css::variable(css, RADIUS));
            let css = STYLE.replace(&format!("var({RADIUS})"), &radius.unwrap_or_default());
            self.style.load_from_string(&css);
        }
    }

    /// Whether the user's style.css says something else than before.
    fn read_own(&self) -> bool {
        let file = settings_folder().join("style.css");
        let css = if file.exists() { read(&file) } else { None };
        let css = css.unwrap_or_default();
        if *self.own_css.borrow() == css {
            return false;
        }
        if css.is_empty() {
            self.own.load_from_string("");
        } else {
            load(&self.own, &file);
        }
        self.own_css.replace(css);
        true
    }

    fn note_mistakes_in(&self, provider: &gtk::CssProvider) {
        let mistake = self.mistake.clone();
        provider.connect_parsing_error(move |_, section, error| {
            if error.is::<gtk::CssParserWarning>() {
                return; // it works, but a later GTK might want it in another way
            }
            if !has_variables() && error.message().contains("pseudo-class") {
                return; // `:root` with a variable in it, see fill_in_radius
            }
            let file = section.file().and_then(|file| file.basename());
            let file = file.unwrap_or_default();
            let line = section.start_location().lines() + 1;
            let text = format!("{}, line {line}: {}", file.display(), error.message());
            eprintln!("hyprpeek: {text}");
            mistake.borrow_mut().get_or_insert(text);
        });
    }

    fn tell(&self) {
        let mistake = self.mistake.take();
        if let Some(tell) = &*self.tell.borrow() {
            tell(mistake.as_deref());
        }
    }

    /// From now on, use the user's files whenever they change. `tell` gets the first mistake in them,
    /// if there is one: right away, and each time that the looks have changed.
    pub fn watch(self: &Rc<Self>, tell: impl Fn(Option<&str>) + 'static) {
        self.tell.replace(Some(Box::new(tell)));
        let _ = fs::create_dir_all(themes_folder()); // there may be no way to, and nothing to watch then
        self.watch_folders();
        if self.mistake.borrow().is_some() {
            self.tell();
        }
    }

    fn watch_folders(self: &Rc<Self>) {
        let settings = settings_folder();
        let mut files = vec![settings.join("style.css"), settings.join("theme")];
        files.extend(self.current.borrow().file.clone());
        // Many keep these files somewhere else, with links to them here.
        let real = files.iter().filter_map(|file| file.canonicalize().ok());
        files.extend(real.collect::<Vec<_>>());
        let folders = files
            .iter()
            .filter_map(|file| Some(file.parent()?.to_owned()));
        let mut folders: Vec<PathBuf> = folders.collect();
        folders.sort_unstable();
        folders.dedup();
        folders.retain(|folder| folder.is_dir()); // GIO would look for a missing one again and again
        let mut watched = self.watched.borrow_mut();
        // One that isn't in there any more is let go, and with that it stops.
        *watched = folders
            .into_iter()
            .filter_map(|folder| {
                let known = watched.iter().position(|(known, _)| *known == folder);
                known.map(|index| watched.swap_remove(index)).or_else(|| {
                    let monitor = self.monitor(&folder).inspect_err(|error| {
                        eprintln!(
                            "hyprpeek: can't follow changes in {}: {error}",
                            folder.display()
                        );
                    });
                    Some((folder, monitor.ok()?))
                })
            })
            .collect();
    }

    fn monitor(self: &Rc<Self>, folder: &Path) -> Result<gio::FileMonitor, glib::Error> {
        let monitor =
            local(folder).monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)?;
        monitor.connect_changed(clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _, _, event| {
                // Which file it was doesn't matter: they are few and small. But it has to be complete.
                if event != gio::FileMonitorEvent::Changed {
                    this.look_again_soon();
                }
            }
        ));
        Ok(monitor)
    }

    /// Editors do several things to a file when they save it.
    fn look_again_soon(self: &Rc<Self>) {
        const MOMENT: Duration = Duration::from_millis(50);
        if !self.is_waiting.replace(true) {
            glib::timeout_add_local_once(
                MOMENT,
                clone!(
                    #[weak(rename_to = this)]
                    self,
                    move || {
                        this.is_waiting.set(false);
                        this.look_again();
                    }
                ),
            );
        }
    }

    fn look_again(self: &Rc<Self>) {
        let theme = saved();
        let is_new = *self.current.borrow() != theme;
        if is_new {
            self.current.replace(theme);
            self.show_theme();
        }
        if self.read_own() || is_new {
            self.fill_in_radius();
            self.tell();
        }
        self.watch_folders();
    }
}

fn load(provider: &gtk::CssProvider, file: &Path) {
    provider.load_from_file(&local(file));
}

/// A plain `gio::File::for_path` loads what it takes to open files on other computers.
fn local(path: &Path) -> gio::File {
    gio::Vfs::local().file_for_path(path)
}

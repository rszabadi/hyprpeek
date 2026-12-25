//! What to call an app and which icon it has. This is for the sampling thread: it reads files.

use std::collections::HashMap;
use std::env;

use hyprpeek::data::apps::Apps;
use hyprpeek::data::icons::Icons;
use hyprpeek::view::rows::Icon;
use hyprpeek::view::windows::Look;

/// Finds both by the class of the app's windows, and remembers them.
pub struct Looks {
    apps: Apps,
    icons: Icons,
    icon_theme: String,
    known: HashMap<String, Option<Look>>,
}

impl Looks {
    pub fn new(icon_theme: String) -> Self {
        let env = |name: &str| env::var(name).ok();
        Self {
            apps: Apps::new(env),
            icons: Icons::new(env),
            icon_theme,
            known: HashMap::new(),
        }
    }

    pub fn find(&mut self, class: &str) -> Option<Look> {
        if let Some(known) = self.known.get(class) {
            return known.clone();
        }
        let look = self.apps.find(class).map(|app| Look {
            name: app.name.clone(),
            icon: icon(&app.icon, &mut self.icons, &self.icon_theme),
        });
        self.known.insert(class.to_owned(), look.clone());
        look
    }
}

/// `name` is what a .desktop file says: a path, or a name in the icon theme.
fn icon(name: &str, icons: &mut Icons, theme: &str) -> Option<Icon> {
    if name.is_empty() {
        return None;
    }
    if name.starts_with('/') {
        return Some(Icon::File(name.into()));
    }
    // Some give the name of a file, against the rules.
    let endings = [".png", ".svg", ".xpm"];
    let name = endings
        .iter()
        .find_map(|ending| name.strip_suffix(ending))
        .unwrap_or(name);
    let file = icons.find(&[name, &format!("{name}-symbolic")], theme);
    // GTK looks in the themes that everyone has.
    Some(file.map_or_else(|| Icon::Named(name.into()), Icon::File))
}

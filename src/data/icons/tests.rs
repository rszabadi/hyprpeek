use super::super::testing::Folder;
use super::*;

/// Icon themes in a folder of their own.
struct Themes(Folder);

impl Themes {
    fn new() -> Self {
        Self(Folder::new())
    }

    /// Makes one: its folders with their size and their files.
    fn add(&self, name: &str, parents: &str, folders: &[(&str, u32, &[&str])]) {
        let mut index = format!("[Icon Theme]\nName={name}\nInherits={parents}\nDirectories=\n");
        for (folder, size, files) in folders {
            index += &format!("[{folder}]\nSize={size}\nType=Fixed\n");
            for file in *files {
                self.0
                    .write(&format!("system/icons/{name}/{folder}/{file}"), "");
            }
        }
        self.0
            .write(&format!("system/icons/{name}/index.theme"), &index);
    }

    /// The path of the icon it finds, without the part that all have.
    fn find(&self, names: &[&str], theme: &str) -> Option<String> {
        let root = self.0.path("");
        let folder = |name: &str| root.join(name).to_str().unwrap().to_owned();
        let mut icons = Icons::new(|name| match name {
            "HOME" => Some(folder("home")),
            "XDG_DATA_HOME" => Some(folder("mine")),
            "XDG_DATA_DIRS" => Some(format!("{}:{}", folder("local"), folder("system"))),
            _ => None,
        });
        let found = icons.find(names, theme)?;
        Some(
            found
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace("icons/", ""),
        )
    }
}

#[test]
fn the_best_size_wins() {
    let themes = Themes::new();
    themes.add(
        "Main",
        "",
        &[
            ("16x16/apps", 16, &["a.png", "small.png"]),
            ("256x256/apps", 256, &["a.png", "big.png"]),
            ("48x48/apps", 48, &["a.png"]),
            ("32x32/apps", 32, &["a.png", "small.png", "big.png"]),
            ("64x64/apps", 64, &["big.png", "big.svg"]),
        ],
    );
    let find = |name| themes.find(&[name], "Main");
    assert_eq!(find("a").unwrap(), "system/Main/48x48/apps/a.png");
    // Shrinking looks better than blowing up.
    assert_eq!(find("big").unwrap(), "system/Main/64x64/apps/big.svg");
    assert_eq!(find("small").unwrap(), "system/Main/32x32/apps/small.png");
    assert_eq!(find("nothing"), None);
}

#[test]
fn other_names_go_before_other_themes() {
    let themes = Themes::new();
    themes.add("Main", "Middle,Last", &[("48/apps", 48, &["second.svg"])]);
    themes.add("Middle", "Deep", &[("48/apps", 48, &["first.svg"])]);
    // A loop: it must come to an end.
    themes.add(
        "Deep",
        "Main",
        &[("48/apps", 48, &["deep.svg", "both.svg"])],
    );
    themes.add(
        "Last",
        "hicolor",
        &[("48/apps", 48, &["both.svg", "last.svg"])],
    );
    let find = |names: &[&str]| themes.find(names, "Main");
    assert_eq!(
        find(&["first", "second"]).unwrap(),
        "system/Main/48/apps/second.svg"
    );
    assert_eq!(find(&["first"]).unwrap(), "system/Middle/48/apps/first.svg");
    assert_eq!(find(&["both"]).unwrap(), "system/Deep/48/apps/both.svg");
    assert_eq!(find(&["last"]).unwrap(), "system/Last/48/apps/last.svg");
}

#[test]
fn hicolor_is_left_to_gtk() {
    let themes = Themes::new();
    themes.add("hicolor", "", &[("48x48/apps", 48, &["a.png"])]);
    themes.add("Main", "hicolor", &[("48x48/apps", 48, &["b.png"])]);
    assert_eq!(themes.find(&["a"], "Main"), None);
    assert_eq!(themes.find(&["a"], "Missing"), None);
}

#[test]
fn the_users_own_icons_for_a_theme_come_first() {
    let themes = Themes::new();
    themes.add("Main", "", &[("48x48/apps", 48, &["a.png", "b.png"])]);
    themes.0.write("mine/icons/Main/48x48/apps/a.png", "");
    themes.0.write("home/.icons/Main/48x48/apps/b.png", "");
    themes.0.write("home/.icons/Main/48x48/apps/a.png", "");
    assert_eq!(
        themes.find(&["a"], "Main").unwrap(),
        "mine/Main/48x48/apps/a.png"
    );
    assert_eq!(
        themes.find(&["b"], "Main").unwrap(),
        "home/.Main/48x48/apps/b.png"
    );
}

use std::fs;

use super::super::testing::Folder;
use super::*;

const EDITOR: &str = "[Desktop Entry]\nName=Editor\nName[es]=Editor de texto\nIcon=accessories-text-editor\n\
                      [Desktop Action new]\nName=New window\n";

/// `mine` comes before `system`.
fn apps(folder: &Folder, language: &'static str) -> Apps {
    let (mine, system) = (folder.path("mine"), folder.path("system"));
    Apps::new(move |name| match name {
        "XDG_DATA_HOME" => Some(mine.to_str()?.into()),
        "XDG_DATA_DIRS" => Some(format!("/nowhere:{}", system.to_str()?)),
        "LANG" => Some(language.into()),
        _ => None,
    })
}

fn app(name: &str, icon: &str) -> App {
    App {
        name: name.into(),
        icon: icon.into(),
    }
}

#[test]
fn a_window_class_leads_to_its_app() {
    let folder = Folder::new();
    folder.write("system/applications/org.Editor.desktop", EDITOR);
    folder.write(
        "system/applications/kde/deep/Tool.desktop",
        "[Desktop Entry]\nName=Tool\nIcon=/t.png\n",
    );
    folder.write("system/applications/kde/deep-Tool.desktop", "no app");
    let mut apps = apps(&folder, "en_US.UTF-8");
    let editor = app("Editor", "accessories-text-editor");
    assert_eq!(apps.find("org.editor"), Some(&editor));
    assert_eq!(apps.find("org.Editor"), Some(&editor));
    assert_eq!(apps.find("editor"), None);
    assert_eq!(apps.find(""), None);
    assert_eq!(
        apps.find("KDE-deep-tool"),
        None,
        "the first file with this id is broken"
    );
    fs::remove_file(folder.path("system/applications/kde/deep-Tool.desktop")).unwrap();
    assert_eq!(apps.find("kde-deep-tool"), Some(&app("Tool", "/t.png")));
}

#[test]
fn the_users_own_file_comes_first() {
    let folder = Folder::new();
    for name in ["a", "b", "c"] {
        folder.write(&format!("system/applications/{name}.desktop"), EDITOR);
    }
    folder.write(
        "mine/applications/A.desktop",
        "[Desktop Entry]\nName=Mine\n",
    );
    folder.write(
        "mine/applications/b.desktop",
        "[Desktop Entry]\nName=Gone\nHidden=true\n",
    );
    let mut apps = apps(&folder, "C");
    assert_eq!(apps.find("a"), Some(&app("Mine", "")));
    assert_eq!(apps.find("b"), None);
    assert_eq!(
        apps.find("c"),
        Some(&app("Editor", "accessories-text-editor"))
    );
}

#[test]
fn an_app_that_is_known_is_not_read_again() {
    let folder = Folder::new();
    let file = folder.write("mine/applications/a.desktop", EDITOR);
    let mut apps = apps(&folder, "es_ES.UTF-8");
    assert_eq!(apps.find("a").unwrap().name, "Editor de texto");
    fs::remove_file(file).unwrap();
    assert_eq!(apps.find("a").unwrap().name, "Editor de texto");
    // Installed while this runs: its first window is also the first time that anyone asks.
    folder.write("mine/applications/b.desktop", EDITOR);
    assert!(apps.find("b").is_some());
}

#[test]
fn languages_go_from_exact_to_general() {
    let of = |set: &'static [(&str, &str)]| {
        languages(|name| {
            let found = set.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| (*value).to_owned())
        })
    };
    assert_eq!(of(&[("LANG", "es_ES.UTF-8")]), ["es_ES", "es"]);
    assert_eq!(of(&[("LANG", "es_ES.UTF-8"), ("LC_ALL", "C")]), [""; 0]);
    assert_eq!(
        of(&[("LANG", "de"), ("LC_MESSAGES", "fr_FR")]),
        ["fr_FR", "fr"]
    );
    assert_eq!(
        of(&[("LANG", "ca_ES.UTF-8@valencia")]),
        ["ca_ES@valencia", "ca_ES", "ca@valencia", "ca"]
    );
    let both = [("LANG", "es_ES.UTF-8"), ("LANGUAGE", "pt_BR:es:en")];
    assert_eq!(
        of(Box::leak(Box::new(both))),
        ["pt_BR", "pt", "es", "en", "es_ES"]
    );
    assert_eq!(of(&[("LANG", "C.UTF-8"), ("LANGUAGE", "es")]), ["C"; 0]);
    assert_eq!(of(&[]), [""; 0]);
}

#[test]
fn only_what_is_in_the_right_group_counts() {
    let text = "Exec=before\n[Desktop Entry]\nExec=right\n[Other]\nExec=after\n";
    assert_eq!(parse_fields(text), HashMap::from([("Exec", "right")]));
}

#[test]
fn escapes_are_resolved() {
    assert_eq!(unescape(r"a\sb\\sc\n\x\"), "a b\\sc\n\\x\\");
}

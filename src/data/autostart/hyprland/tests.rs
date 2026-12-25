use super::super::super::testing::Folder;
use super::*;

const NOWHERE: &str = "/nowhere";

fn commands(config: &Path) -> Vec<(String, String)> {
    let entries = autostart(config, Path::new(NOWHERE)).into_iter();
    entries.map(|entry| (entry.name, entry.command)).collect()
}

/// What a config of one file starts.
fn started_by(lua: &str) -> Vec<String> {
    let folder = Folder::new();
    let config = folder.write("hyprland.lua", lua);
    commands(&config)
        .into_iter()
        .map(|(_, command)| command)
        .collect()
}

#[test]
fn reads_the_start_handlers() {
    let config = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/hypr/hyprland.lua"
    ));
    let expected = [
        ("kitty", "kitty"), // the `terminal` variable, resolved
        ("nm-applet", "nm-applet"),
        ("waybar", "waybar & hyprpaper & firefox"),
        ("wl-paste", "wl-paste --type text --watch cliphist store"), // "--" in a string is not a comment
        ("kitty", "kitty --class scratch"), // the rules table is not part of the command
        ("notify-send", "notify-send 'ready :)' \"now\""),
        ("terminal", "terminal .. \" -e btop\""), // computed at runtime: shown as written
        ("dunst", "dunst"),                       // from extra.lua, via require("extra")
        ("eww", "eww daemon"),                    // from conf/bar.lua, via require "conf.bar"
    ];
    let expected = expected.map(|(name, command)| (name.to_owned(), command.to_owned()));

    assert_eq!(commands(config), expected);
}

#[test]
fn without_a_config_nothing_is_started() {
    assert_eq!(commands(Path::new("/nowhere/hyprland.lua")), []);
    assert_eq!(
        started_by("hl.on('hyprland.start', function() hl.exec_cmd() hl.exec_cmd('') end)"),
        [""; 0]
    );
}

#[test]
fn text_that_only_looks_like_a_handler_is_not_one() {
    let handler = r#"hl.on("hyprland.start", function() hl.exec_cmd("no") end)"#;
    assert_eq!(started_by(handler), ["no"]);
    let between = [
        format!("--[[ x ]] {handler} --[[ y ]]"),
        format!("x = [[y]] {handler} z = [[y]]"),
    ];
    assert!(between.iter().all(|text| started_by(text) == ["no"]));
    for hidden in [
        format!("-- {handler}"),
        format!("--[[ x\n {handler} ]]"),
        format!("x = [[ {handler} ]]"),
        format!("x = '{handler}'"),
        r#"hl.on("workspace.created", function() hl.exec_cmd("no") end)"#.into(),
        r#"hl.on("hyprland.start", function() end) hl.exec_cmd("no")"#.into(),
        r#"xhl.on("hyprland.start", function() hl.exec_cmd("no") end)"#.into(),
    ] {
        assert_eq!(started_by(&hidden), [""; 0], "{hidden}");
    }
}

#[test]
fn strings_come_in_three_kinds() {
    let lua = r#"
        it's = "never closed
        hl . on ( 'hyprland.start' , function()
            hl.exec_raw([[ say "hi" ]])
            hl.exec_cmd('it\'s') hl.dispatch(hl.dsp.exec_cmd("a\\b ñ"))
            hl.exec_cmd(menu({ "a", "b" }), { 1 })
        end)"#;

    assert_eq!(
        started_by(lua),
        [" say \"hi\" ", "it's", "a\\b ñ", "menu({ \"a\", \"b\" })"]
    );
}

#[test]
fn modules_are_found_like_hyprland_does() {
    let folder = Folder::new();
    for name in [
        "a.lua",
        "b/init.lua",
        "c/d.lua",
        "c/e.lua",
        "c/.hidden.lua",
        "exact",
        "home/f.lua",
    ] {
        folder.write(name, "");
    }
    let find = |module| {
        let files = module_files(module, &folder.path(""), &folder.path("home"));
        let files = files
            .iter()
            .map(|path| path.strip_prefix(folder.path("")).unwrap());
        files
            .map(|path| path.to_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };

    assert_eq!(find("a"), ["a.lua"]);
    assert_eq!(find("b"), ["b/init.lua"]);
    assert_eq!(find("c.d"), ["c/d.lua"]);
    assert_eq!(
        find("./c/d.lua"),
        ["./c/d.lua"].map(|path| path.trim_start_matches("./"))
    );
    assert_eq!(find("exact"), ["exact"]);
    assert_eq!(find("c/*"), ["c/d.lua", "c/e.lua"]);
    assert_eq!(find("~/f"), ["home/f.lua"]);
    assert_eq!(find("missing"), [""; 0]);
}

#[test]
fn patterns() {
    for (pattern, name) in [
        ("*", ""),
        ("a*c", "abbc"),
        ("a*c", "ac"),
        ("?", "ñ"),
        ("*.lua", "a.lua.lua"),
    ] {
        assert!(matches(pattern, name), "{pattern} {name}");
    }
    for (pattern, name) in [
        ("?", ""),
        ("a", "ab"),
        ("a*c", "ab"),
        ("*.lua", "a.lu"),
        ("", "a"),
    ] {
        assert!(!matches(pattern, name), "{pattern} {name}");
    }
}

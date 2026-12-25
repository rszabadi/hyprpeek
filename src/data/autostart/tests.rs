use super::super::testing::Folder;
use super::*;

fn proc(pid: u32, name: &str, cmdline: &str) -> Proc {
    Proc {
        pid,
        ppid: 1,
        name: name.into(),
        cpu_percent: 0.0,
        memory: 0,
        cmdline: cmdline.into(),
        started: 0,
    }
}

#[test]
fn programs_are_what_a_command_starts() {
    let cases: [(&str, &[&str]); 23] = [
        ("waybar", &["waybar"]),
        (
            "waybar & hyprpaper & firefox",
            &["waybar", "hyprpaper", "firefox"],
        ),
        (
            "/usr/lib/polkit-kde-authentication-agent-1",
            &["polkit-kde-authentication-agent-1"],
        ),
        (
            "GTK_THEME=Adwaita:dark XCURSOR_SIZE=24 nm-applet --indicator",
            &["nm-applet"],
        ),
        ("uwsm app -- waybar", &["waybar"]),
        ("uwsm app -s b -- firefox --new-window", &["firefox"]),
        ("uwsm app --", &["uwsm"]),
        (
            "sleep 2 && ~/.config/hypr/scripts/wall.sh",
            &["sleep", "wall.sh"],
        ),
        ("a || b; c | d", &["a", "b", "c", "d"]),
        ("wl-paste --type text --watch cliphist store", &["wl-paste"]),
        ("sh -c 'unbalanced", &["sh"]),
        ("'/opt/My App/run me' --now", &["run me"]),
        (r#""/opt/a \"b\" \c/d" x"#, &["d"]),
        (r"/opt/My\ App/run\ me", &["run me"]),
        ("A=b=c x", &["x"]),
        ("a-b=c x", &["a-b=c"]),
        (r"a\ ", &[r"a\"]),
        ("=x 1a=b", &["=x"]),
        ("1a=b x", &["1a=b"]),
        ("ña=b x", &["ña=b"]),
        ("/usr/bin/", &[]),
        ("A=1", &[]),
        ("", &[]),
    ];
    for (command, expected) in cases {
        assert_eq!(programs(command), expected, "{command}");
    }
}

#[test]
fn words_are_split_like_in_a_shell() {
    let split = |command| split_words(command).map(|words| words.join("|"));
    assert_eq!(split("a  b\tc\n").as_deref(), Some("a|b|c"));
    assert_eq!(
        split(r#"a"b c"'d "e' "" x"#).as_deref(),
        Some("ab cd \"e||x")
    );
    assert_eq!(
        split(r#"\"a\ b "\x\"\\" '\'"#).as_deref(),
        Some(r#""a b|\x"\|\"#)
    );
    for never_closed in ["'a", "\"a", "\"a\\\"", "a\\"] {
        assert_eq!(split(never_closed), None, "{never_closed}");
    }
}

#[test]
fn running_pids_match_by_the_name_of_the_program() {
    let procs = [
        proc(14, "waybar", "waybar -c other"),
        proc(10, "waybar", "waybar"),
        proc(
            11,
            "wall.sh",
            "/bin/bash /home/me/.config/hypr/scripts/wall.sh",
        ),
        proc(12, "python3", "/usr/bin/syncthing-gtk --minimized"), // the interpreter's name
        proc(13, "bash", "-bash"),
    ];
    let running = pids_by_program(procs.iter());
    let pids = |command: &str| {
        let entry = Entry::new(Source::Hyprland, String::new(), command.into());
        entry.running_pids(&running)
    };

    assert_eq!(pids("waybar & hyprpaper"), [10, 14]);
    assert_eq!(pids("~/.config/hypr/scripts/wall.sh"), [11]);
    assert_eq!(pids("syncthing-gtk --minimized"), [12]);
    assert_eq!(pids(""), []);
}

#[test]
fn list_autostart_reads_the_usual_places() {
    let folder = Folder::new();
    folder.write(
        "hypr/hyprland.lua",
        r#"hl.on("hyprland.start", function() hl.exec_cmd("waybar") end)"#,
    );
    folder.write("autostart/a.desktop", "[Desktop Entry]\nName=A\nExec=a\n");
    folder.write(
        "etc/autostart/b.desktop",
        "[Desktop Entry]\nName=B\nExec=b\nOnlyShowIn=Hyprland;\n",
    );
    let path = |name| folder.path(name).to_str().unwrap().to_owned();
    let entries = list_autostart(|name| match name {
        "XDG_CONFIG_HOME" => Some(path("")),
        "XDG_CONFIG_DIRS" => Some(path("etc")),
        "XDG_CURRENT_DESKTOP" => Some("Hyprland".into()),
        _ => None, // no runtime folder, so systemd can't be asked
    });

    let entry = |source, name: &str, command: &str| Entry::new(source, name.into(), command.into());
    let expected = [
        entry(Source::Hyprland, "waybar", "waybar"),
        entry(Source::Xdg, "A", "a"),
        entry(Source::Xdg, "B", "b"),
    ];
    assert_eq!(entries, expected);
}

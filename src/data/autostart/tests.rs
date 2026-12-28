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
    let cases: [(&str, &[&str]); 44] = [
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
        ("sleep 2 && ~/.config/hypr/scripts/wall.sh", &["wall.sh"]),
        ("sleep 5", &[]),
        ("a || b; c | d", &["a", "b", "c", "d"]),
        ("wl-paste --type text --watch cliphist store", &["wl-paste"]),
        // What a shell runs, not the shell: some other one is always running.
        (r#"sh -c "sleep 5; /home/me/screen-tune""#, &["screen-tune"]),
        ("bash -lc 'exec waybar'", &["waybar"]),
        ("/bin/sh -e -c 'a & b' name", &["a", "b"]),
        (r#"sh -c "bash -c 'a; b' && c""#, &["a", "b", "c"]),
        ("uwsm app -- sh -c 'sleep 1; waybar'", &["waybar"]),
        ("sh -c 'sleep 1\nwaybar'", &["waybar"]),
        ("sh -c 'unbalanced", &["unbalanced"]),
        ("sh -c", &[]),
        ("bash", &[]),
        // The same for other interpreters.
        ("bash /home/me/wall.sh", &["wall.sh"]),
        ("bash -e /home/me/wall.sh --now", &["wall.sh"]),
        ("bash --norc /home/me/wall.sh", &["wall.sh"]),
        ("bash /home/me/wall.sh -c dark", &["wall.sh"]),
        ("/usr/bin/python3.13 -u /opt/tray.py", &["tray.py"]),
        ("python3 -m tray", &["tray"]),
        ("python3 -c 'import tray'", &[]),
        ("/usr/bin/env A=1 nohup setsid waybar", &["waybar"]),
        // A Flatpak app by its ID.
        (
            "/usr/bin/flatpak run --branch=stable --command=app org.example.App @@u @@",
            &["org.example.App"],
        ),
        ("flatpak update", &["flatpak"]),
        ("flatpak run", &["flatpak"]),
        ("notify-send 'a; b & c'", &["notify-send"]),
        ("'/opt/My App/run me' --now", &["run me"]),
        (r#""/opt/a \"b\" \c/d" x"#, &["d"]),
        (r"/opt/My\ App/run\ me", &["run me"]),
        ("A=b=c x", &["x"]),
        ("a-b=c x", &["a-b=c"]),
        (r"a\ ", &["a "]),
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
    let split = |command| {
        let commands = split(command).into_iter().map(|words| words.join("|"));
        commands.collect::<Vec<_>>().join(" ; ")
    };
    assert_eq!(split("a  b\tc "), "a|b|c");
    assert_eq!(split(r#"a"b c"'d "e' "" x"#), "ab cd \"e||x");
    assert_eq!(split(r#"\"a\ b "\x\"\\" '\'"#), r#""a b|\x"\|\"#);
    assert_eq!(split(r#"a 'b;c' "d&e" f\|g"#), "a|b;c|d&e|f|g");
    assert_eq!(split("a b;c&&d|e\nf"), "a|b ; c ;  ; d ; e ; f");
    // Never closed: as far as it goes.
    assert_eq!(split("a 'b c"), "a|b c");
    assert_eq!(split("\"a\\\""), "a\"");
    assert_eq!(split("a\\"), "a\\");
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
        // Scripts that start with "#!/usr/bin/env" have the name of the interpreter.
        proc(15, "bash", "bash --norc /home/me/bin/screen-tune"),
        proc(16, "python3", "python3 -u /home/me/bin/tray"),
        proc(17, "sh", "sh -c /home/me/bin/later; sleep 5"),
        proc(18, "vim", "vim /home/me/bin/notes"),
        proc(19, "bwrap", "bwrap --args 78 -- app"),
        proc(20, "app", "app"),
    ];
    let running = pids_by_program(procs.iter(), |pid| {
        (pid == 19 || pid == 20).then(|| "org.example.App".to_owned())
    });
    let pids = |command: &str| {
        let entry = Entry::new(Source::Hyprland, String::new(), command.into());
        entry.running_pids(&running)
    };

    assert_eq!(pids("waybar & hyprpaper"), [10, 14]);
    assert_eq!(pids("~/.config/hypr/scripts/wall.sh"), [11]);
    assert_eq!(pids("syncthing-gtk --minimized"), [12]);
    assert_eq!(pids(""), []);
    assert_eq!(pids("sh -c 'sleep 5; /home/me/bin/screen-tune'"), [15]);
    assert_eq!(pids("/home/me/bin/tray"), [16]);
    assert_eq!(pids("flatpak run org.example.App"), [19, 20]);
    // Not running, although their shell, "sleep" or an editor with that file is.
    for command in [
        "sh -c 'sleep 5; /home/me/bin/later'",
        "bash /home/me/bin/other",
        "/home/me/bin/notes",
        "flatpak run org.example.Other",
    ] {
        assert_eq!(pids(command), [], "{command}");
    }
}

#[test]
fn a_flatpak_app_is_known_by_its_scope() {
    let app = |unit: &str| app_in_scope(&format!("0::/user.slice/app.slice/{unit}\n"));
    assert_eq!(
        app("app-flatpak-org.example.App-2276528193.scope").as_deref(),
        Some("org.example.App")
    );
    assert_eq!(
        app(r"app-flatpak-org.example.my\x2dapp-12.scope").as_deref(),
        Some("org.example.my-app")
    );
    for other in [
        "app-gnome-org.example.App-12.scope",
        "flatpak-session-helper.service",
        "app-flatpak-.scope",
        "",
    ] {
        assert_eq!(app(other), None, "{other}");
    }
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

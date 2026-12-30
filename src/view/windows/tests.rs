use super::*;
use crate::data::load::Load;
use crate::data::windows::group_by_window;

const GIB: u64 = 1 << 30;

fn proc(pid: u32, ppid: u32, cmdline: &str, cpu_percent: f64, memory: u64) -> Proc {
    Proc {
        pid,
        ppid,
        name: cmdline.split(' ').next().unwrap().into(),
        cpu_percent,
        memory,
        cmdline: cmdline.into(),
        started: 0,
    }
}

fn window(id: u64, pid: Option<u32>, app_class: &str, title: &str, workspace: &str) -> Window {
    Window {
        id,
        pid,
        app_class: app_class.into(),
        title: title.into(),
        workspace: workspace.into(),
        workspace_id: workspace.parse().ok(),
    }
}

/// A browser with two windows and two helpers, a terminal, a window nobody knows the process of,
/// and two processes without a window. The computer has two cores and 10 GiB.
fn snapshot() -> Snapshot {
    let procs = vec![
        proc(1, 0, "systemd --user", 0.0, 0),
        proc(10, 1, "browser --new", 60.0, GIB),
        proc(11, 10, "helper -a", 40.0, GIB),
        proc(12, 11, "zygote", 0.0, 0),
        proc(13, 10, "gpu", 2.0, 0),
        proc(20, 1, "kitty", 0.0, GIB / 8),
        proc(30, 1, "waybar", 0.0, 0),
    ];
    let windows = vec![
        window(0xa, Some(10), "Browser", "News", "2"),
        window(0xb, Some(20), "kitty", "KITTY", "1"),
        window(0xc, Some(10), "Browser", "", "special:magic"),
        window(0xd, None, "", "ghost", "1"),
    ];
    let (groups, background) = group_by_window(procs, windows);
    Snapshot {
        load: Load {
            cpu: 0.0,
            cores: vec![0.0; 2],
            memory_used: 0,
            memory_cached: 0,
            memory_total: 10 * GIB,
            swap_used: 0,
            swap_total: 0,
            load_average: [0.0; 3],
            uptime: 0.0,
            frequency_mhz: None,
            temperature: None,
            net_speed: None,
        },
        gpu: None,
        windows_from: Some("Hyprland"),
        problem: None,
        groups,
        background,
    }
}

/// Only the browser is installed properly.
fn look(class: &str) -> Option<Look> {
    (class == "Browser").then(|| Look {
        name: "The Browser".into(),
        icon: Some(Icon::File("/icons/browser.svg".into())),
    })
}

fn children(row: &Row) -> &[Row] {
    row.children.as_deref().unwrap_or_default()
}

fn names(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|row| row.values.name.as_str()).collect()
}

#[test]
fn apps_are_grouped_by_workspace() {
    let rows = rows(&snapshot(), look);
    assert_eq!(
        names(&rows),
        ["Workspace 2", "Workspace 1", "Background processes"]
    );
    let details: Vec<_> = rows.iter().map(|row| row.values.detail.as_str()).collect();
    assert_eq!(details, ["1 app", "2 apps", "2 processes"]);
    assert_eq!(names(children(&rows[0])), ["The Browser"]);
    assert_eq!(names(children(&rows[1])), ["kitty", "Unknown app"]);
    assert_eq!(names(children(&rows[2])), ["systemd", "waybar"]);
    assert_eq!(children(&rows[2])[0].values.detail, "--user");
    assert_eq!(children(&rows[2])[0].values.tooltip, "systemd --user");
}

#[test]
fn a_steam_game_is_found_by_its_number() {
    let mut snapshot = snapshot();
    for group in &mut snapshot.groups {
        group.steam_game = Some(730);
    }
    let look = |class: &str| {
        let name = match class {
            "steam_app_730" => "The Game",
            _ => return look(class),
        };
        Some(Look {
            name: name.into(),
            icon: None,
        })
    };
    let rows = rows(&snapshot, look);
    // Something with an app of its own keeps that name, even if a game started it.
    assert_eq!(names(children(&rows[0])), ["The Browser"]);
    assert_eq!(names(children(&rows[1])), ["The Game", "The Game"]);
}

#[test]
fn a_window_row_stands_for_its_main_process() {
    let rows = rows(&snapshot(), look);
    let browser = &children(&rows[0])[0];
    assert_eq!(browser.key, Key::Process(10));
    assert_eq!(names(children(browser)), ["helper", "gpu"]);
    assert_eq!(names(children(&children(browser)[0])), ["zygote"]);
    assert_eq!(
        browser.values.icon,
        Some(Icon::File("/icons/browser.svg".into()))
    );
    assert_eq!(
        browser.values.detail,
        "2 windows (also on special:magic): News"
    );
    assert_eq!(browser.values.tooltip, "News");
    let expected = Numbers {
        cpu: Some(51.0), // of both cores
        memory: Some(2 * GIB),
        pid: Some(10),
        cpu_heat: 4, // 102% of one
        memory_heat: 4,
    };
    assert_eq!(browser.values.numbers.as_ref(), Some(&expected));

    let kitty = &children(&rows[1])[0].values;
    assert_eq!(kitty.detail, "", "its title only repeats the name");
    assert_eq!(kitty.icon, Some(Icon::Named(FALLBACK_ICON.into())));
    assert_eq!(kitty.tone, Tone::Dim);
    let kitty = kitty.numbers.as_ref().unwrap();
    assert_eq!((kitty.cpu_heat, kitty.memory_heat), (0, 1));
}

#[test]
fn a_window_without_a_known_process_has_no_numbers() {
    let snapshot = snapshot();
    let rows = rows(&snapshot, look);
    let ghost = &children(&rows[1])[1];
    assert_eq!(ghost.values.numbers, Some(Numbers::default()));
    assert_eq!(ghost.children, None);
    let target = target(&snapshot, &ghost.key, 0, "Unknown app", "ghost").unwrap();
    assert!(target.procs.is_empty());
    assert_eq!(target.windows, [0xd]);
}

#[test]
fn a_heading_adds_up_what_is_below() {
    let rows = rows(&snapshot(), look);
    assert_eq!(
        rows[0].values.numbers, None,
        "with one app it would only repeat it"
    );
    let numbers = rows[1].values.numbers.as_ref().unwrap();
    assert_eq!((numbers.cpu, numbers.memory), (Some(0.0), Some(GIB / 8)));
    assert_eq!(
        (numbers.pid, numbers.cpu_heat, numbers.memory_heat),
        (None, 0, 0)
    );
}

#[test]
fn nobody_listed_the_windows() {
    let mut snapshot = snapshot();
    let (_, background) = group_by_window(snapshot.processes().cloned().collect(), vec![]);
    (snapshot.groups, snapshot.background) = (vec![], background);
    snapshot.windows_from = None;
    assert_eq!(names(&rows(&snapshot, look)), ["All processes"]);
    assert_eq!(summary(&snapshot), "7 processes");
    snapshot.background.clear();
    assert_eq!(rows(&snapshot, look), []);
}

#[test]
fn the_summary_counts_windows_and_processes() {
    assert_eq!(summary(&snapshot()), "4 windows  7 processes");
}

#[test]
fn an_action_on_a_process_covers_what_it_started() {
    let snapshot = snapshot();
    let find = |pid| target(&snapshot, &Key::Process(pid), 30, "The Browser", "News");
    let pids = |pid| -> Vec<u32> { find(pid).unwrap().procs.iter().map(|p| p.pid).collect() };
    assert_eq!(pids(10), [10, 11, 12, 13]);
    assert_eq!(pids(11), [11, 12]);
    assert_eq!(pids(13), [13]);
    assert_eq!(pids(1), [1], "the others are not its business");
    let (browser, helper) = (find(10).unwrap(), find(11).unwrap());
    assert_eq!((&*browser.name, &*browser.detail), ("The Browser", "News"));
    assert_eq!(browser.windows, [0xa, 0xc]);
    assert_eq!((&*helper.name, &*helper.detail), ("helper", "helper -a"));
    assert!(helper.windows.is_empty());

    let me = find(30).unwrap(); // this program: only good for copying
    assert!(me.is_me && me.windows.is_empty() && me.procs[0].pid == 30);
    assert!(!browser.is_me && !helper.is_me);
    assert_eq!(find(99), None);
    let heading = Key::Heading(Place(0, 1, String::new()));
    assert_eq!(target(&snapshot, &heading, 0, "", ""), None);
}

#[test]
fn every_kind_of_workspace_has_its_place() {
    let check = |from, name: &str, number, place: (u8, i64, &str), heading: &str| {
        let window = Window {
            workspace_id: number,
            ..window(1, None, "", "", name)
        };
        let place = Place(place.0, place.1, place.2.into());
        assert_eq!(section(&window, Some(from)), (place, heading.into()));
    };
    check("Hyprland", "3", Some(3), (0, 3, ""), "Workspace 3");
    check("Hyprland", "0", None, (1, 0, "0"), "Workspace 0");
    check("Hyprland", "+3", None, (1, 0, "+3"), "Workspace +3");
    check(
        "Hyprland",
        "web",
        Some(-1337),
        (1, 0, "web"),
        "Workspace web",
    );
    check(
        "Hyprland",
        "special",
        None,
        (1, 0, "special"),
        "Special workspace",
    );
    check(
        "Hyprland",
        "special:magic",
        None,
        (1, 0, "special:magic"),
        "Special workspace magic",
    );
    check(
        "sway",
        "1: web",
        Some(1),
        (0, 1, "1: web"),
        "Workspace 1: web",
    );
    check("sway", "web", None, (1, 0, "web"), "Workspace web");
    check("sway", SCRATCHPAD, None, (1, 1, SCRATCHPAD), SCRATCHPAD);
    check("X11", "2", Some(1), (0, 1, "2"), "Workspace 2");
    check(
        "X11",
        "Área de trabajo 1",
        Some(0),
        (0, 0, "Área de trabajo 1"),
        "Área de trabajo 1",
    );
    check(
        "KDE",
        "Desktop 1",
        Some(1),
        (0, 1, "Desktop 1"),
        "Desktop 1",
    );
    check("KDE", "2", Some(2), (0, 2, "2"), "Workspace 2");
    check(
        "X11",
        "All workspaces",
        None,
        (1, 0, "All workspaces"),
        "All workspaces",
    );
}

#[test]
fn heat_rises_with_every_step() {
    let steps = [1.0, 2.0, 15.0, 50.0, 100.0, 1600.0].map(|cpu| heat(cpu, CPU_STEPS));
    assert_eq!(steps, [0, 1, 2, 3, 4, 4]);
}

use super::super::hyprland::parse_clients;
use super::super::testing::CLIENTS;
use super::*;

fn proc(pid: u32, ppid: u32, name: &str, cpu_percent: f64, memory: u64) -> Proc {
    Proc {
        pid,
        ppid,
        name: name.into(),
        cpu_percent,
        memory,
        cmdline: name.into(),
        started: 0,
    }
}

fn procs() -> Vec<Proc> {
    vec![
        proc(1, 0, "systemd", 0.0, 0),
        proc(100, 1, "kitty", 1.0, 10),
        proc(101, 100, "bash", 0.5, 20),
        proc(102, 101, "nvim", 2.0, 30),
        proc(200, 101, "firefox", 10.0, 100), // started from the terminal's shell
        proc(201, 200, "Web Content", 5.0, 50),
        proc(300, 1, "waybar", 0.0, 0),
    ]
}

fn window(pid: u32) -> Window {
    Window {
        id: 1,
        pid: Some(pid),
        app_class: "a".into(),
        title: "a".into(),
        workspace: "1".into(),
        workspace_id: Some(1),
    }
}

fn tree(group: &WindowGroup) -> Vec<(usize, &str)> {
    let procs = group.procs.iter();
    procs.map(|(depth, p)| (*depth, &*p.name)).collect()
}

fn titles(group: &WindowGroup) -> Vec<&str> {
    group.windows.iter().map(|w| w.title.as_str()).collect()
}

#[test]
fn group_by_window_builds_one_tree_per_owning_process() {
    let (groups, background) = group_by_window(procs(), parse_clients(CLIENTS).unwrap());
    let keys: Vec<Key> = groups.iter().map(|group| group.key).collect();
    let [kitty, firefox, unknown, x11] = groups.as_slice() else {
        panic!("{keys:?}");
    };

    let unknown_owners = [0x55d0a1b31990, 0x55d0a1b33ee0].map(Key::Window);
    assert_eq!(keys[..2], [Key::Process(100), Key::Process(200)]);
    assert_eq!(keys[2..], unknown_owners);

    assert_eq!(tree(kitty), [(0, "kitty"), (1, "bash"), (2, "nvim")]);
    assert_eq!((kitty.cpu_percent(), kitty.memory()), (3.5, 60));

    // Both Firefox windows share one group, and its tree is not listed under the terminal.
    assert_eq!(
        titles(firefox),
        ["Arch Wiki — \"Hyprland\" & friends <3", "Library"]
    );
    assert_eq!(tree(firefox), [(0, "firefox"), (1, "Web Content")]);

    // Windows whose process is unknown still get a group, without processes.
    assert!(unknown.procs.is_empty() && x11.procs.is_empty());

    let background: Vec<&str> = background.iter().map(|p| &*p.name).collect();
    assert_eq!(background, ["systemd", "waybar"]);
}

#[test]
fn group_by_window_shows_children_in_pid_order() {
    let mut procs = procs();
    procs.push(proc(150, 100, "htop", 0.0, 0));
    procs.reverse();
    let (groups, _) = group_by_window(procs, vec![window(100)]);

    let below = [
        (1, "bash"),
        (2, "nvim"),
        (2, "firefox"),
        (3, "Web Content"),
        (1, "htop"),
    ];
    assert_eq!(tree(&groups[0])[1..], below);
}

#[test]
fn group_by_window_without_windows_puts_everything_in_background() {
    assert_eq!(group_by_window(procs(), vec![]), (vec![], procs()));
}

#[test]
fn group_by_window_survives_a_ppid_cycle() {
    let looped = vec![proc(10, 11, "a", 0.0, 0), proc(11, 10, "b", 0.0, 0)];
    let (groups, background) = group_by_window(looped, vec![window(10)]);

    assert_eq!(tree(&groups[0]), [(0, "a"), (1, "b")]);
    assert_eq!(background, []);
}

#[test]
fn group_by_window_knows_which_steam_game_it_is() {
    let started_by_steam = |pid, ppid, cmdline: &str| Proc {
        cmdline: cmdline.into(),
        ..proc(pid, ppid, "a", 0.0, 0)
    };
    let procs = vec![
        proc(1, 0, "systemd", 0.0, 0),
        proc(10, 1, "steam", 0.0, 0),
        started_by_steam(20, 10, "/s/reaper SteamLaunch AppId=730 -- /s/run game.sh"),
        proc(21, 20, "game.sh", 0.0, 0),
        proc(22, 21, "game", 0.0, 0),
        started_by_steam(30, 10, "/s/reaper SteamLaunch AppId=x"),
    ];
    let windows = [22, 10, 30, 99].map(window).into();
    let (groups, _) = group_by_window(procs, windows);
    let games: Vec<_> = groups.iter().map(|group| group.steam_game).collect();
    assert_eq!(games, [Some(730), None, None, None]);
}

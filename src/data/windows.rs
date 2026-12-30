//! Windows, and the processes behind each of them.

use std::collections::HashMap;
use std::iter;

use super::processes::Proc;

/// Where a window is that shows up on every workspace.
pub const ALL_WORKSPACES: &str = "All workspaces";

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// What the desktop calls it: Hyprland's address, the id that sway or the X server gave it, or
    /// the first half of KWin's.
    pub id: u64,
    /// None when the owning process is unknown.
    pub pid: Option<u32>,
    pub app_class: String,
    pub title: String,
    /// Display name, e.g. "2" or "special:magic".
    pub workspace: String,
    /// None for workspaces without a number (Hyprland >= 0.57 omits it, X11 and KDE "all").
    pub workspace_id: Option<i64>,
}

/// Tells a group from the others, and stays the same from one sample to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Process(u32),
    /// Its process is unknown.
    Window(u64),
}

/// The windows owned by one process, and the process tree behind them.
#[derive(Debug, PartialEq)]
pub struct WindowGroup {
    pub key: Key,
    pub windows: Vec<Window>,
    /// (depth, process), root first.
    pub procs: Vec<(usize, Proc)>,
    /// The number that Steam has for the game, if this is one that it started.
    pub steam_game: Option<u64>,
}

impl WindowGroup {
    pub fn cpu_percent(&self) -> f64 {
        self.procs.iter().map(|(_, p)| p.cpu_percent).sum()
    }

    pub fn memory(&self) -> u64 {
        self.procs.iter().map(|(_, p)| p.memory).sum()
    }
}

/// Assign every process to the nearest ancestor that owns a window.
///
/// Returns (groups, background). Windows of the same process share one group.
/// A tree stops where another window's owner begins, so a browser started from
/// a terminal is listed under the browser and not under the terminal.
/// `background` holds the processes that belong to no window.
pub fn group_by_window(procs: Vec<Proc>, windows: Vec<Window>) -> (Vec<WindowGroup>, Vec<Proc>) {
    let by_pid: HashMap<u32, usize> = (0..).zip(&procs).map(|(i, p)| (p.pid, i)).collect();
    let mut children: HashMap<u32, Vec<(u32, usize)>> = HashMap::new();
    for (i, p) in procs.iter().enumerate() {
        children.entry(p.ppid).or_default().push((p.pid, i));
    }

    let mut groups: Vec<WindowGroup> = Vec::new();
    for window in windows {
        let owner = window.pid.filter(|pid| by_pid.contains_key(pid));
        let key = owner.map_or(Key::Window(window.id), Key::Process);
        match groups.iter_mut().find(|group| group.key == key) {
            Some(group) => group.windows.push(window),
            None => groups.push(WindowGroup {
                key,
                windows: vec![window],
                procs: Vec::new(),
                steam_game: owner.and_then(|pid| steam_game(pid, &procs, &by_pid)),
            }),
        }
    }

    // A process moves out of here and into its group, which also ends the walk if a stale
    // sample has a circle in it.
    let mut procs: Vec<Option<Proc>> = procs.into_iter().map(Some).collect();
    let owners: Vec<Key> = groups.iter().map(|group| group.key).collect();
    for group in &mut groups {
        let Key::Process(pid) = group.key else {
            continue;
        };
        let mut waiting = vec![(0, by_pid[&pid])];
        while let Some((depth, i)) = waiting.pop() {
            let Some(p) = procs[i].take() else {
                continue;
            };
            let kids = children.entry(p.pid).or_default();
            // The last one is taken first, so this visits children in pid order, depth-first.
            kids.sort_unstable_by(|a, b| b.cmp(a));
            let kids = kids
                .iter()
                .filter(|(pid, _)| !owners.contains(&Key::Process(*pid)));
            waiting.extend(kids.map(|&(_, i)| (depth + 1, i)));
            group.procs.push((depth, p));
        }
    }
    (groups, procs.into_iter().flatten().collect())
}

/// Steam starts every game with a small program that has the game's number in its command line.
fn steam_game(pid: u32, procs: &[Proc], by_pid: &HashMap<u32, usize>) -> Option<u64> {
    let find = |pid: u32| by_pid.get(&pid).map(|&i| &procs[i]);
    iter::successors(find(pid), |p| find(p.ppid))
        .take(procs.len()) // a stale sample can have a circle in it
        .find_map(|p| {
            let (_, number) = p.cmdline.split_once("/reaper SteamLaunch AppId=")?;
            number.split(' ').next()?.parse().ok()
        })
}

#[cfg(test)]
mod tests;

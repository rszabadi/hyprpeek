//! The windows panel: every process, under the window it belongs to, grouped by workspace.

use crate::data::apps::STEAM_GAME;
use crate::data::processes::Proc;
use crate::data::snapshot::Snapshot;
use crate::data::sway::SCRATCHPAD;
use crate::data::windows::{self, Window, WindowGroup};

use super::rows::{Icon, Key, Numbers, Place, Row, Tone, Values};
use super::text::plural;

/// Percent of ONE core where the shading of a cell gets stronger, see `Totals::numbers`.
const CPU_STEPS: [f64; 4] = [2.0, 15.0, 50.0, 100.0];
/// Share of all memory, same idea.
const MEMORY_STEPS: [f64; 4] = [0.01, 0.04, 0.1, 0.2];
/// For programs without an icon.
const FALLBACK_ICON: &str = "application-x-executable-symbolic";

/// How an installed app wants to be shown.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub name: String,
    pub icon: Option<Icon>,
}

/// What the actions on a row work on.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub name: String,
    pub detail: String,
    /// The process of the row first, then everything it started.
    pub procs: Vec<Proc>,
    /// "End" closes these, "Go to" takes the first.
    pub windows: Vec<u64>,
    /// This program itself. It can't be ended from here, and there is no window to go to.
    pub is_me: bool,
}

/// What the numbers in a row are measured against.
struct Totals {
    memory: f64,
    cores: f64,
}

#[expect(clippy::cast_precision_loss, reason = "memory is far below 2^53 bytes")]
impl Totals {
    /// CPU is shown as a share of the whole processor, like in the cpu panel, waybar and btop. The
    /// shading follows the load on one core: a process that keeps a core busy is busy, however
    /// many cores there are. A `Proc` has percent of one core, so 1600% is all 16 of them.
    fn numbers(&self, cpu: f64, memory: u64, pid: Option<u32>) -> Numbers {
        Numbers {
            cpu: Some(cpu / self.cores),
            memory: Some(memory),
            pid,
            cpu_heat: heat(cpu, CPU_STEPS),
            memory_heat: heat(memory as f64 / self.memory, MEMORY_STEPS),
        }
    }
}

fn heat(value: f64, steps: [f64; 4]) -> u8 {
    steps.iter().map(|&step| u8::from(value >= step)).sum()
}

/// The rows of the panel. `look` finds the installed app that a window class belongs to.
pub fn rows(snapshot: &Snapshot, mut look: impl FnMut(&str) -> Option<Look>) -> Vec<Row> {
    #[expect(clippy::cast_precision_loss, reason = "see Totals")]
    let totals = Totals {
        memory: snapshot.load.memory_total as f64,
        cores: snapshot.load.cores.len().max(1) as f64,
    };
    let mut workspaces: Vec<(Place, String, Vec<Row>)> = Vec::new();
    for group in &snapshot.groups {
        let (place, heading) = section(&group.windows[0], snapshot.windows_from);
        let look = look(&group.windows[0].app_class).or_else(|| {
            let game = group.steam_game?;
            look(&format!("{STEAM_GAME}{game}"))
        });
        let row = group_row(group, &totals, look);
        match workspaces.iter_mut().find(|(known, ..)| *known == place) {
            Some((.., rows)) => rows.push(row),
            None => workspaces.push((place, heading, vec![row])),
        }
    }
    let workspaces = workspaces.into_iter();
    let mut rows: Vec<Row> = workspaces
        .map(|(place, heading, rows)| heading_row(place, heading, rows, ("app", "s")))
        .collect();
    if !snapshot.background.is_empty() {
        let heading = match snapshot.windows_from {
            Some(_) => "Background processes",
            None => "All processes",
        };
        let background = snapshot.background.iter().map(|p| process_row(p, &totals));
        let place = Place(2, 0, String::new());
        let what = ("process", "es");
        rows.push(heading_row(
            place,
            heading.into(),
            background.collect(),
            what,
        ));
    }
    rows
}

/// Where the workspace of a window goes, and its heading. Background processes come last.
fn section(window: &Window, windows_from: Option<&str>) -> (Place, String) {
    let name = &window.workspace;
    if let Some(from @ ("X11" | "KDE" | "sway")) = windows_from {
        // Those without a number after the others, and hidden windows after those.
        let place = match window.workspace_id {
            Some(number) => Place(0, number, name.clone()),
            None => Place(1, i64::from(name == SCRATCHPAD), name.clone()),
        };
        // The others have whole labels, in the user's language: "Área de trabajo 1".
        let is_label = from != "sway" && !is_number(name);
        let heading = if name == SCRATCHPAD || is_label {
            name.clone()
        } else {
            format!("Workspace {name}")
        };
        return (place, heading);
    }
    if let Some(number) = name
        .parse()
        .ok()
        .filter(|&n: &i64| n > 0 && is_number(name))
    {
        return (Place(0, number, String::new()), format!("Workspace {name}"));
    }
    let heading = match name.strip_prefix("special") {
        Some(rest) => {
            let name = rest.split_once(':').map_or("", |(_, name)| name);
            format!("Special workspace {name}").trim_end().to_owned()
        }
        None => format!("Workspace {name}"),
    };
    (Place(1, 0, name.clone()), heading)
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// A workspace (or the background) with what its rows use together, in dim text.
///
/// With one row the totals would only repeat it, so they are left out.
fn heading_row(place: Place, name: String, rows: Vec<Row>, (word, ending): (&str, &str)) -> Row {
    let numbers = rows.iter().filter_map(|row| row.values.numbers.as_ref());
    let numbers = (rows.len() > 1).then(|| Numbers {
        cpu: Some(numbers.clone().filter_map(|numbers| numbers.cpu).sum()),
        memory: Some(numbers.filter_map(|numbers| numbers.memory).sum()),
        ..Numbers::default()
    });
    let values = Values {
        name,
        detail: plural(rows.len() as u64, word, ending),
        tone: Tone::Dim,
        numbers,
        ..Values::default()
    };
    Row::new(Key::Heading(place), values).holding(rows)
}

fn group_row(group: &WindowGroup, totals: &Totals, look: Option<Look>) -> Row {
    let (name, icon) = match look {
        Some(look) => (look.name, look.icon),
        None => (class_name(group), None),
    };
    let titles = group.windows.iter().map(|window| window.title.as_str());
    let titles: Vec<&str> = titles.filter(|title| !title.is_empty()).collect();
    let pid = group.procs.first().map(|(_, root)| root.pid);
    let values = Values {
        detail: window_summary(group, &name),
        name,
        tooltip: titles.join("\n"),
        tone: if icon.is_some() {
            Tone::Plain
        } else {
            Tone::Dim
        },
        icon: Some(icon.unwrap_or(Icon::Named(FALLBACK_ICON.into()))),
        numbers: Some(match pid {
            Some(_) => totals.numbers(group.cpu_percent(), group.memory(), pid),
            None => Numbers::default(), // it isn't known which process owns the window
        }),
        ..Values::default()
    };
    // The row stands for the main process, so opening it shows what that process started.
    let started = nested(group.procs.get(1..).unwrap_or_default(), totals);
    Row::new(group_key(group), values).holding(started)
}

fn group_key(group: &WindowGroup) -> Key {
    match group.key {
        windows::Key::Process(pid) => Key::Process(pid),
        windows::Key::Window(id) => Key::Window(id),
    }
}

/// What to call an app that has no .desktop file.
fn class_name(group: &WindowGroup) -> String {
    match group.windows[0].app_class.as_str() {
        "" => "Unknown app".into(),
        class => class.into(),
    }
}

/// The window title, or how many windows there are and where.
fn window_summary(group: &WindowGroup, name: &str) -> String {
    let (first, others) = (&group.windows[0], &group.windows[1..]);
    if others.is_empty() {
        let says_nothing_new = first.title.to_lowercase() == name.to_lowercase();
        return if says_nothing_new {
            String::new()
        } else {
            first.title.clone()
        };
    }
    let mut elsewhere: Vec<&str> = Vec::new();
    for window in others {
        if window.workspace != first.workspace && !elsewhere.contains(&&*window.workspace) {
            elsewhere.push(&window.workspace);
        }
    }
    let elsewhere = match elsewhere.join(", ") {
        names if names.is_empty() => names,
        names => format!(" (also on {names})"),
    };
    let titles = group.windows.iter().map(|window| window.title.as_str());
    let titles: Vec<&str> = titles.filter(|title| !title.is_empty()).collect();
    format!(
        "{} windows{elsewhere}: {}",
        group.windows.len(),
        titles.join(", ")
    )
}

/// Rows inside of rows, from processes that are listed depth-first.
fn nested(procs: &[(usize, Proc)], totals: &Totals) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut rest = procs;
    while let Some(((_, p), below)) = rest.split_first() {
        let (inside, after) = below.split_at(subtree(rest) - 1);
        rows.push(process_row(p, totals).holding(nested(inside, totals)));
        rest = after;
    }
    rows
}

/// How many of these processes are the first one and everything it started.
fn subtree(procs: &[(usize, Proc)]) -> usize {
    let started = procs.iter().skip(1);
    1 + started.take_while(|(depth, _)| *depth > procs[0].0).count()
}

fn process_row(p: &Proc, totals: &Totals) -> Row {
    let values = Values {
        name: p.name.to_string(),
        detail: arguments(p).to_owned(),
        tooltip: if p.cmdline.is_empty() {
            &p.name
        } else {
            &p.cmdline
        }
        .to_string(),
        numbers: Some(totals.numbers(p.cpu_percent, p.memory, Some(p.pid))),
        ..Values::default()
    };
    Row::new(Key::Process(p.pid), values)
}

fn arguments(p: &Proc) -> &str {
    p.cmdline
        .split_once(' ')
        .map_or("", |(_, arguments)| arguments)
}

/// What the actions on this row work on. Nothing for a heading. `me` is the pid of this program.
pub fn target(snapshot: &Snapshot, key: &Key, me: u32, name: &str, detail: &str) -> Option<Target> {
    if key.is_heading() {
        return None;
    }
    let is_me = *key == Key::Process(me);
    let of_procs = |procs: &[(usize, Proc)]| Target {
        name: procs[0].1.name.to_string(),
        detail: procs[0].1.cmdline.to_string(),
        procs: procs[..subtree(procs)]
            .iter()
            .map(|(_, p)| p.clone())
            .collect(),
        windows: Vec::new(),
        is_me,
    };
    for group in &snapshot.groups {
        if group_key(group) == *key {
            return Some(Target {
                name: name.to_owned(),
                detail: detail.to_owned(),
                procs: group.procs.iter().map(|(_, p)| p.clone()).collect(),
                windows: if is_me {
                    Vec::new()
                } else {
                    group.windows.iter().map(|window| window.id).collect()
                },
                is_me,
            });
        }
        let found = group
            .procs
            .iter()
            .position(|(_, p)| Key::Process(p.pid) == *key);
        if let Some(found) = found {
            return Some(of_procs(&group.procs[found..]));
        }
    }
    let mut background = snapshot.background.iter();
    let found = background.find(|p| Key::Process(p.pid) == *key)?;
    Some(of_procs(&[(0, found.clone())]))
}

/// What the panel's border says, e.g. "3 windows  120 processes".
pub fn summary(snapshot: &Snapshot) -> String {
    let processes = plural(snapshot.processes().count() as u64, "process", "es");
    if snapshot.windows_from.is_none() {
        return processes;
    }
    let windows: usize = snapshot
        .groups
        .iter()
        .map(|group| group.windows.len())
        .sum();
    format!("{}  {processes}", plural(windows as u64, "window", "s"))
}

#[cfg(test)]
mod tests;

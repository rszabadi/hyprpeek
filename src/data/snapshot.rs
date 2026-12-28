//! One call that gathers everything a front-end shows.
//!
//! The interface calls `collect()` on a timer; one for the terminal could do exactly the same.

use std::collections::HashMap;
use std::env;
use std::io;
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use super::autostart::{Entry, flatpak_app, list_autostart, pids_by_program};
use super::desktop::Desktop;
use super::gpu::{self, Gpu};
use super::load::{self, Load};
use super::privacy::network::{self, NetProgram};
use super::privacy::{Media, MediaSampler, Watcher};
use super::processes::{self, Proc};
use super::windows::{WindowGroup, group_by_window};

/// Between two samples. A few milliseconds apart the kernel's CPU counters have not moved, and
/// everything would read 0%.
const MIN_INTERVAL: Duration = Duration::from_millis(500);
/// How long to keep the autostart entries, which are in some hundred files.
const KEEP_ENTRIES: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub struct Snapshot {
    pub load: Load,
    /// None without a card that reports its load: AMD's do, and NVIDIA's with their own driver.
    pub gpu: Option<Gpu>,
    /// "Hyprland", "sway", "KDE" or "X11". None: nobody listed the windows, every process is in `background`.
    pub windows_from: Option<&'static str>,
    /// What to tell the user when grouping should work here but doesn't.
    pub problem: Option<String>,
    pub groups: Vec<WindowGroup>,
    pub background: Vec<Proc>,
}

impl Snapshot {
    /// Every process, with a window or without.
    pub fn processes(&self) -> impl Iterator<Item = &Proc> {
        let grouped = self.groups.iter().flat_map(|group| &group.procs);
        grouped.map(|(_, p)| p).chain(&self.background)
    }
}

#[derive(Debug)]
pub struct Privacy {
    pub media: Media,
    pub network: Vec<NetProgram>,
    /// With the pids that run it right now.
    pub autostart: Vec<(Entry, Vec<u32>)>,
}

/// Samples the system, and keeps what makes the next sample cheaper.
pub struct Collector {
    /// Shared with whoever acts on the windows.
    desktop: Arc<Desktop>,
    processes: processes::Sampler,
    load: load::Sampler,
    gpu: gpu::Sampler,
    media: MediaSampler,
    network: network::Sampler,
    entries: Vec<Entry>,
    entries_read: Option<Instant>,
    last_sample: Option<Instant>,
}

impl Collector {
    pub fn new(desktop: Arc<Desktop>) -> io::Result<Self> {
        Ok(Self {
            desktop,
            processes: processes::Sampler::default(),
            load: load::Sampler::new()?,
            gpu: gpu::Sampler::default(),
            media: MediaSampler::new(|name| env::var(name).ok()),
            network: network::Sampler::default(),
            entries: Vec::new(),
            entries_read: None,
            last_sample: None,
        })
    }

    /// Sample the system once, without the expensive part.
    ///
    /// CPU figures cover the time since the previous call, so the first snapshot reports 0 for them.
    /// `every`: how long until the next call, for what has to be asked ahead.
    pub fn collect(&mut self, every: Duration) -> io::Result<Snapshot> {
        self.keep_apart();
        let procs = self.processes.list_processes()?;
        let windows = self.desktop.list_windows();
        let windows_from = windows.as_ref().and(self.desktop.windows_from());
        let problem = if windows.is_none() {
            self.desktop.problem()
        } else {
            None
        };
        let (groups, background) = group_by_window(procs, windows.unwrap_or_default());
        Ok(Snapshot {
            load: self.load.system_load()?,
            gpu: self.gpu.read(every),
            windows_from,
            problem,
            groups,
            background,
        })
    }

    /// Who records, who is online and what starts by itself. This is the expensive part.
    pub fn privacy(&mut self, snapshot: &Snapshot) -> io::Result<Privacy> {
        let names: HashMap<u32, &str> = snapshot.processes().map(|p| (p.pid, &*p.name)).collect();
        let name_of = |pid| names.get(&pid).map(|&name| name.to_owned());
        let mut pids: Vec<u32> = names.keys().copied().collect();
        pids.sort_unstable();
        if self
            .entries_read
            .is_none_or(|then| then.elapsed() >= KEEP_ENTRIES)
        {
            self.entries = list_autostart(|name| env::var(name).ok());
            self.entries_read = Some(Instant::now());
        }
        // It takes a file of every process, so only when there is something to find.
        let has_flatpak = self.entries.iter().any(|e| e.command.contains("flatpak"));
        let running = pids_by_program(snapshot.processes(), |pid| {
            has_flatpak.then(|| flatpak_app(pid)).flatten()
        });
        let entries = self.entries.iter();
        Ok(Privacy {
            autostart: entries
                .map(|entry| (entry.clone(), entry.running_pids(&running)))
                .collect(),
            network: self.network.read(&pids, name_of)?,
            media: self.media.read(|| Ok(pids), name_of),
        })
    }

    /// Tells when a recording starts or stops, so nobody has to ask for `privacy` all the time.
    pub fn watcher(&self) -> Watcher {
        self.media.watcher()
    }

    /// Only the load of the whole system, for the graphs of a window nobody sees right now.
    pub fn load(&mut self) -> io::Result<Load> {
        self.gpu.rest();
        self.keep_apart();
        self.load.system_load()
    }

    fn keep_apart(&mut self) {
        if let Some(last) = self.last_sample {
            sleep(MIN_INTERVAL.saturating_sub(last.elapsed()));
        }
        self.last_sample = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests;

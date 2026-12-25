//! The running processes, straight from /proc, and ending them.

use std::fs;
use std::io;
use std::mem;
use std::process;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::param::{clock_ticks_per_second, page_size};
pub use rustix::process::Signal;
use rustix::process::{Pid, PidfdFlags, Resource, getrlimit, pidfd_open, pidfd_send_signal};

use super::files::{Live, list_pids};

const NAME_LIMIT: usize = 15; // bytes: the kernel cuts process names there
const KTHREADD: u32 = 2; // the pid of the parent of all kernel threads
const STAT_ROOM: usize = 1024; // for all of /proc/<pid>/stat
const CMDLINE_ROOM: usize = 64 * 1024;
/// Every so many samples everything is read anew, in case one of the short cuts below missed something.
const ROUNDS: u32 = 16;
/// With more new pids than this it is faster to list all of them.
const FEW: u32 = 64;
/// Every so many samples a process's share of the common memory is read again even if it looks the same.
/// limitation: when others that had a part in it end, this share is too small until then, 17 minutes at the
/// most. Reading it anew for the children of the same parent would do, once that bothers somebody.
const SHARE_ROUNDS: u32 = 16 * ROUNDS;
/// Reading that again may take this part of the time at most.
const SHARE_COST: u32 = 1000;

/// Lists the processes, and remembers the previous list: CPU figures are what happened in between.
///
/// Between two samples nine out of ten processes do nothing at all. What this reads of those, and
/// how it finds new ones, decides how much a sample costs.
pub struct Sampler {
    /// When the processes were listed.
    scanned: Option<Instant>,
    /// Sorted by pid.
    seen: Vec<Seen>,
    round: u32,
    /// The newest pid at the last two samples, from `averages`.
    newest: [Option<u32>; 2],
    /// /proc/loadavg.
    averages: Option<Live>,
    has_kernel_threads: bool,
    /// How many files may stay open.
    most_files: usize,
    /// limitation: a longer command line is cut.
    room: Vec<u8>,
}

/// A process in the list, and what makes looking at it again cheaper.
struct Seen {
    proc: Proc,
    ticks: u64,
    /// When that was. Every process has its own time, because reading the shares can take long.
    at: Instant,
    /// All that its stat file said. While that stays the same, the process does nothing.
    text: Vec<u8>,
    /// None when too many files were open already.
    stat: Option<Live>,
    /// Only while the process is busy.
    details: Option<Details>,
    /// None until the second sample. Most processes that are gone by then were small.
    share: Option<Share>,
}

/// The files that only matter when a process does something.
struct Details {
    statm: Live,
    cmdline: Live,
}

impl Details {
    fn open(pid: u32) -> io::Result<Self> {
        Ok(Self {
            statm: open(pid, "statm")?,
            cmdline: open(pid, "cmdline")?,
        })
    }
}

/// What a process has in memory, in bytes.
#[derive(Clone, Copy)]
struct Resident {
    /// Pages nobody else has, except for a parent it was copied from.
    own: u64,
    /// Files and shared memory: libraries, for example, which are only there once for everybody.
    common: u64,
}

/// A process's share of the memory it has in common with others: a page that ten processes use
/// counts as a tenth of a page for each. Without that the 12 processes of a browser would look
/// half as big again as they are, and this is what the kernel calls PSS.
///
/// It takes the kernel some milliseconds for a big process, so it is kept for as long as the
/// process has about as much in common as it had then.
struct Share {
    /// What to add to its own pages. Less than nothing if even most of those are its parent's too.
    /// None: the kernel doesn't tell, as with the processes of other users.
    extra: Option<i64>,
    /// `Resident::common` at that time.
    common: u64,
    read: Instant,
    took: Duration,
}

impl Resident {
    /// `statm` has pages: all that the program could use, all that is there, and the common ones.
    fn parse(statm: &str) -> Option<Self> {
        let mut pages = statm.split(' ').skip(1);
        let mut bytes = || Some(pages.next()?.parse::<u64>().ok()? * page_size() as u64);
        let (all, common) = (bytes()?, bytes()?);
        Some(Self {
            own: all.saturating_sub(common),
            common,
        })
    }

    fn with(self, share: Option<&Share>) -> u64 {
        match share.and_then(|share| share.extra) {
            Some(extra) => self.own.saturating_add_signed(extra),
            // What it came to on average for 75 processes of a desktop.
            None => self.own + self.common / 3,
        }
    }
}

impl Share {
    fn read(pid: u32, now: Resident) -> Self {
        let read = Instant::now();
        let text = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).unwrap_or_default();
        Self {
            extra: parse_pss(&text)
                .and_then(|pss| i64::try_from(pss).ok()?.checked_sub_unsigned(now.own)),
            common: now.common,
            read,
            took: read.elapsed(),
        }
    }

    fn is_outdated(&self, now: Resident) -> bool {
        const LITTLE: u64 = 1 << 20;
        self.extra.is_some()
            && self.common.abs_diff(now.common) > self.common / 8 + LITTLE
            && self.read.elapsed() > self.took * SHARE_COST
    }
}

/// The bytes in the line "Pss:   1234 kB".
fn parse_pss(rollup: &str) -> Option<u64> {
    let line = rollup.lines().find_map(|line| line.strip_prefix("Pss:"))?;
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    Some(kib * 1024)
}

fn open(pid: u32, name: &str) -> io::Result<Live> {
    Live::open(format!("/proc/{pid}/{name}"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub name: Arc<str>,
    /// % of ONE core since the previous `list_processes()` call; can exceed 100.
    pub cpu_percent: f64,
    /// Bytes that are only there because of this process: PSS, see `Share`.
    pub memory: u64,
    pub cmdline: Arc<str>,
    /// Clock ticks after boot. Pids get reused; a pid with its start time doesn't.
    pub started: u64,
}

/// The part of `/proc/<pid>/stat` we use, see proc_pid_stat(5).
#[derive(Debug, PartialEq)]
struct Stat<'a> {
    /// At most `NAME_LIMIT` long.
    name: &'a [u8],
    /// `Z`: already dead, only waiting for its parent to collect it.
    state: u8,
    ppid: u32,
    cpu_ticks: u64,
    started: u64,
    /// Threads have a pid of their own, and can be read like a process with it.
    is_thread: bool,
}

fn parse_stat(text: &[u8]) -> Option<Stat<'_>> {
    // The name is in brackets and can hold anything, even brackets and spaces: look for the
    // last one.
    let start = text.iter().position(|&byte| byte == b'(')? + 1;
    let end = text.iter().rposition(|&byte| byte == b')')?;
    let fields = str::from_utf8(text.get(end + 2..)?).ok()?;
    let mut fields = fields.split(' '); // from field 3 of the manual on
    let state = *fields.next()?.as_bytes().first()?;
    let ppid = fields.next()?.parse().ok()?;
    let mut ticks = |skip| fields.nth(skip)?.parse::<u64>().ok();
    Some(Stat {
        name: text.get(start..end)?,
        state,
        ppid,
        cpu_ticks: ticks(9)? + ticks(0)?, // fields 14 and 15: its own code, and the kernel's for it
        started: ticks(6)?,               // field 22
        is_thread: fields.nth(15) == Some("-1"), // field 38: they send no signal when they end
    })
}

/// The process name, completed from the command line when the kernel cut it.
fn full_name(name: &[u8], cmdline: &[u8]) -> String {
    let path = cmdline.split(|&byte| byte == 0).next().unwrap_or_default();
    let program = path.rsplit(|&byte| byte == b'/').next().unwrap_or_default();
    let was_cut = name.len() >= NAME_LIMIT && program.starts_with(name);
    String::from_utf8_lossy(if was_cut { program } else { name }).into_owned()
}

/// The command line as text. Arguments end in a zero byte. Some programs (nginx, Chromium)
/// leave empty ones at the end.
fn readable(cmdline: &mut [u8]) -> String {
    for byte in cmdline.iter_mut() {
        if *byte == 0 {
            *byte = b' ';
        }
    }
    String::from_utf8_lossy(cmdline.trim_ascii()).into_owned()
}

impl Default for Sampler {
    fn default() -> Self {
        // Half of the files this program may open at once, so the rest of it never runs out.
        let limit = getrlimit(Resource::Nofile).current.unwrap_or(u64::MAX);
        Self {
            scanned: None,
            seen: Vec::new(),
            round: 0,
            newest: [None; 2],
            averages: Live::open("/proc/loadavg").ok(),
            // Inside a container pid 2 can be an ordinary process.
            has_kernel_threads: name_of(KTHREADD).as_deref() == Some("kthreadd"),
            most_files: usize::try_from(limit / 2).unwrap_or(usize::MAX),
            room: vec![0; CMDLINE_ROOM],
        }
    }
}

impl Sampler {
    /// Snapshot of all live userspace processes (kernel threads and zombies are left out),
    /// sorted by pid.
    ///
    /// CPU is measured since the previous call, so the first one reports 0 for everything.
    /// A process that started in between counts from its start.
    pub fn list_processes(&mut self) -> io::Result<Vec<Proc>> {
        let now = Instant::now();
        let new = self.new_pids()?;
        let before = mem::take(&mut self.seen);
        let before = before.into_iter().map(|seen| (seen.proc.pid, Some(seen)));
        let mut files = 0;
        for (pid, before) in before.chain(new.into_iter().map(|pid| (pid, None))) {
            let Some(mut seen) = self.look_at(pid, before) else {
                continue;
            };
            files += if seen.details.is_some() { 3 } else { 1 };
            if files > self.most_files {
                (seen.stat, seen.details) = (None, None);
            }
            self.seen.push(seen);
        }
        self.seen.sort_unstable_by_key(|seen| seen.proc.pid);
        self.scanned = Some(now);
        self.round = self.round.wrapping_add(1);
        Ok(self.seen.iter().map(|seen| seen.proc.clone()).collect())
    }

    /// The pids that aren't in the list yet. Some of them belong to threads or to nobody.
    fn new_pids(&mut self) -> io::Result<Vec<u32>> {
        let is_new = |pid: &u32| {
            self.seen
                .binary_search_by_key(pid, |seen| seen.proc.pid)
                .is_err()
        };
        let newest = self.averages.as_ref().and_then(newest_pid);
        // Not only since the last sample but since the one before it: a pid is handed out a moment
        // before its process can be seen, which may have been too late for the last one.
        let [then, last] = self.newest;
        self.newest = [last, newest];
        // Pids are handed out in order, so a new process has one of the few after that. Listing
        // them all takes the kernel almost as long as everything else in here.
        if let (Some(then), Some(newest)) = (then, newest)
            && !self.round.is_multiple_of(ROUNDS)
            && (then..=then.saturating_add(FEW)).contains(&newest)
        {
            return Ok((then + 1..=newest).filter(is_new).collect());
        }
        let kernel = kernel_threads();
        let mut pids = list_pids()?;
        pids.retain(|pid| kernel.binary_search(pid).is_err() && is_new(pid));
        Ok(pids)
    }

    /// What a process does now. None for a zombie or a kernel thread, for a thread of another
    /// process, and when it exits while we look.
    fn look_at(&mut self, pid: u32, mut before: Option<Seen>) -> Option<Seen> {
        let mut room = [0; STAT_ROOM];
        let mut read = |file: Live| Some((file.read(&mut room).ok()?.len(), file));
        // An open file belongs to the process and not to its pid: once the process is gone it
        // can't be read any more, even when another one has the pid by then.
        let kept = before.as_mut().and_then(|seen| seen.stat.take());
        let (length, file) = kept
            .and_then(&mut read)
            .or_else(|| read(open(pid, "stat").ok()?))?;
        let now = Instant::now();
        let text = &room[..length];

        let is_idle = before
            .as_ref()
            .is_some_and(|seen| seen.text == text && seen.share.is_some());
        let turn = self.round.wrapping_add(pid);
        if is_idle && !turn.is_multiple_of(ROUNDS) {
            let mut seen = before?;
            seen.at = now;
            seen.proc.cpu_percent = 0.0;
            seen.stat = Some(file);
            return Some(seen);
        }

        let stat = parse_stat(text)?;
        let is_kernels = self.has_kernel_threads && (stat.ppid == KTHREADD || pid == KTHREADD);
        if stat.state == b'Z' || stat.is_thread || is_kernels {
            return None;
        }
        let mut before = before.filter(|seen| seen.proc.started == stat.started);
        let details = before.as_mut().and_then(|seen| seen.details.take());
        let details = details.or_else(|| Details::open(pid).ok())?;
        // stat has the memory too, but only roughly.
        let mut statm = [0; 128];
        let statm = str::from_utf8(details.statm.read(&mut statm).ok()?).ok()?;
        let resident = Resident::parse(statm)?;
        let share = before.as_mut().map(|seen| match seen.share.take() {
            Some(share) if !turn.is_multiple_of(SHARE_ROUNDS) && !share.is_outdated(resident) => {
                share
            }
            _ => Share::read(pid, resident),
        });
        let cmdline = details.cmdline.read(&mut self.room).ok()?;
        // A new process counts from its start, which was after the last sample.
        let (ticks, then) = before.map_or((0, self.scanned), |seen| (seen.ticks, Some(seen.at)));
        let seconds = then.map_or(0.0, |then| (now - then).as_secs_f64());
        let worked = stat.cpu_ticks.saturating_sub(ticks) as f64 / clock_ticks_per_second() as f64;
        let proc = Proc {
            pid,
            ppid: stat.ppid,
            name: full_name(stat.name, cmdline).into(),
            cpu_percent: if seconds > 0.0 {
                100.0 * worked / seconds
            } else {
                0.0
            },
            memory: resident.with(share.as_ref()),
            cmdline: readable(cmdline).into(),
            started: stat.started,
        };
        Some(Seen {
            proc,
            ticks: stat.cpu_ticks,
            at: now,
            text: text.to_vec(),
            stat: Some(file),
            details: (!is_idle).then_some(details),
            share,
        })
    }
}

/// The pid that was handed out last, which is the last value in /proc/loadavg.
fn newest_pid(averages: &Live) -> Option<u32> {
    let mut room = [0; 128];
    let text = str::from_utf8(averages.read(&mut room).ok()?).ok()?;
    text.split_ascii_whitespace().next_back()?.parse().ok()
}

/// The pids of the kernel's own threads, sorted: kthreadd and its children.
///
/// They are about half of all pids, so it pays not to open each one. The kernel may leave
/// some out of its list, so `look_at()` still checks the parent. Empty inside a container.
fn kernel_threads() -> Vec<u32> {
    if name_of(KTHREADD).as_deref() != Some("kthreadd") {
        return Vec::new();
    }
    let children = format!("/proc/{KTHREADD}/task/{KTHREADD}/children");
    // Some kernels are built without this file.
    let children = fs::read_to_string(children).unwrap_or_default();
    let children = children
        .split_whitespace()
        .filter_map(|pid| pid.parse().ok());
    let mut threads: Vec<u32> = children.chain([KTHREADD]).collect();
    threads.sort_unstable();
    threads
}

/// The name of a process, or None when there is no such process.
///
/// limitation: it stays cut at 15 characters. Fine for labels, not for matching.
pub fn name_of(pid: u32) -> Option<String> {
    let name = fs::read(format!("/proc/{pid}/comm")).ok()?;
    Some(
        String::from_utf8_lossy(&name)
            .trim_end_matches('\n')
            .to_owned(),
    )
}

/// The user a process runs as, or None when there is no such process.
pub fn real_user(pid: u32) -> Option<u32> {
    let status = fs::read(format!("/proc/{pid}/status")).ok()?;
    let status = String::from_utf8_lossy(&status);
    let users = status.lines().find_map(|line| line.strip_prefix("Uid:"))?;
    users.split_whitespace().next()?.parse().ok()
}

/// Send `signal` to exactly these processes, in the given order.
///
/// Returns (how many were signalled, one message per failure). A process that
/// has already exited is neither. Never signals pid <= 1 or this program.
pub fn signal_processes(procs: &[Proc], signal: Signal) -> (usize, Vec<String>) {
    let (mut sent, mut failed) = (0, Vec::new());
    for p in procs {
        if p.pid <= 1 || p.pid == process::id() {
            continue;
        }
        let Err(error) = send_signal(p, signal) else {
            sent += 1;
            continue;
        };
        match Errno::from_io_error(&error) {
            // It exited, or the pid now belongs to a different process.
            Some(Errno::SRCH | Errno::NOENT) => {}
            _ => failed.push(format!("{} ({}): {}", p.name, p.pid, reason(&error))),
        }
    }
    (sent, failed)
}

/// What the system says about an error, without the " (os error 1)" that Rust adds.
fn reason(error: &io::Error) -> String {
    let text = error.to_string().to_lowercase();
    let end = text.find(" (os error").unwrap_or(text.len());
    text[..end].to_owned()
}

fn send_signal(p: &Proc, signal: Signal) -> io::Result<()> {
    // A pidfd stays tied to one process. Once the start time says it is the right one,
    // the signal can't reach another, even if this one exits and its pid is reused.
    let pid = i32::try_from(p.pid)
        .ok()
        .and_then(Pid::from_raw)
        .ok_or(Errno::SRCH)?;
    let process = pidfd_open(pid, PidfdFlags::empty())?;
    let text = fs::read(format!("/proc/{}/stat", p.pid))?;
    if parse_stat(&text).is_none_or(|stat| stat.started != p.started) {
        return Err(Errno::SRCH.into());
    }
    Ok(pidfd_send_signal(process, signal)?)
}

#[cfg(test)]
mod tests;

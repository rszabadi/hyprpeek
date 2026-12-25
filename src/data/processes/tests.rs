use std::collections::HashSet;
use std::hint::black_box;
use std::io::Write;
use std::os::unix::process::{ExitStatusExt, parent_id};
use std::thread::{self, sleep};
use std::time::Duration;

use super::super::testing::{Running, wait_for};
use super::*;

fn find(sampler: &mut Sampler, pid: u32) -> Proc {
    sampler
        .list_processes()
        .unwrap()
        .into_iter()
        .find(|p| p.pid == pid)
        .unwrap()
}

fn snapshot(pid: u32) -> Proc {
    find(&mut Sampler::default(), pid)
}

/// Waits for a process to get there.
fn wait_until(pid: u32, mut is_there: impl FnMut(Stat) -> bool) {
    wait_for(|| {
        let stat = fs::read(format!("/proc/{pid}/stat")).unwrap();
        is_there(parse_stat(&stat).unwrap()).then_some(())
    });
}

/// A process that does nothing. While it starts it can look like that too, for a moment.
fn asleep() -> Running {
    let child = Running::start("sleep", &["60"]);
    wait_until(child.pid(), |stat| stat.state == b'S');
    child
}

/// Waits until a busy process has used the CPU for so many hundredths of a second.
fn let_it_work(pid: u32, ticks: u64) {
    let mut start = None;
    wait_until(pid, |stat| {
        stat.cpu_ticks >= *start.get_or_insert(stat.cpu_ticks) + ticks
    });
}

#[test]
fn list_processes_includes_this_process() {
    let procs = Sampler::default().list_processes().unwrap();
    let me = snapshot(process::id());

    assert_eq!(me.ppid, parent_id());
    assert!(!me.name.is_empty());
    assert!(me.memory > 0);
    assert!(me.cpu_percent >= 0.0);
    assert!(me.cmdline.contains("hyprpeek"));
    assert_eq!(
        procs.iter().map(|p| p.pid).collect::<HashSet<_>>().len(),
        procs.len()
    );
}

#[test]
fn list_processes_strips_padding_from_the_command_line() {
    // Two trailing empty arguments, like the padding a program leaves after rewriting its title.
    let child = Running::start("sh", &["-c", "read forever", "", ""]);

    assert!(snapshot(child.pid()).cmdline.ends_with("read forever"));
}

#[test]
fn list_processes_leaves_out_zombies() {
    let child = Running::start("true", &[]);
    wait_until(child.pid(), |stat| stat.state == b'Z'); // and it stays one until wait() collects it

    let procs = Sampler::default().list_processes().unwrap();

    assert!(procs.iter().all(|p| p.pid != child.pid()));
}

#[test]
fn parse_stat_copes_with_any_name() {
    let rest = " S 1 10 10 0 -1 4194304 500 0 0 0 120 34 7 8 20 0 5 0 98765 1000000 2500 18446744073709551615 \
        1 1 0 0 0 0 0 4096 2 0 0 0 17 1 0 0 0 0 0 0 0 0 0 0 0 0 0\n";
    let simple = format!("42 (bash){rest}");
    let nasty = format!("42 (a) b (c)) Z){rest}");

    let expected = || Stat {
        name: b"bash",
        state: b'S',
        ppid: 1,
        cpu_ticks: 154,
        started: 98765,
        is_thread: false,
    };
    assert_eq!(parse_stat(simple.as_bytes()), Some(expected()));
    assert_eq!(parse_stat(nasty.as_bytes()).unwrap().name, b"a) b (c)) Z");
    let thread = simple.replace(" 17 1 ", " -1 1 ");
    let expected = Stat {
        is_thread: true,
        ..expected()
    };
    assert_eq!(parse_stat(thread.as_bytes()), Some(expected));
}

#[test]
fn full_name_completes_what_the_kernel_cut() {
    let cases: [(&[u8], &[u8], &str); 5] = [
        (b"kitty", b"/usr/bin/kitty\0", "kitty"),
        (
            b"systemd-timesyn",
            b"/usr/lib/systemd/systemd-timesyncd\0",
            "systemd-timesyncd",
        ),
        // Renamed itself
        (
            b"Isolated Web Co",
            b"/usr/lib/firefox/firefox\0-contentproc\0",
            "Isolated Web Co",
        ),
        (b"exactly15chars_", b"", "exactly15chars_"),
        (b"caf\xe9", b"", "caf\u{fffd}"),
    ];
    for (name, cmdline, expected) in cases {
        assert_eq!(full_name(name, cmdline), expected);
    }
}

#[test]
fn a_process_started_since_the_last_call_counts_from_its_start() {
    // Compilers and other short jobs would otherwise always read 0%.
    let mut sampler = Sampler::default();
    sampler.list_processes().unwrap();
    let child = Running::start("sh", &["-c", "while :; do :; done"]);
    let_it_work(child.pid(), 5);

    assert!(find(&mut sampler, child.pid()).cpu_percent > 0.0);
}

#[test]
fn list_processes_leaves_out_kernel_threads() {
    let mut sampler = Sampler::default();
    if !sampler.has_kernel_threads {
        return; // pid 2 is an ordinary process here
    }
    let is_kernels = |p: &Proc| p.pid == KTHREADD || p.ppid == KTHREADD;
    assert!(!sampler.list_processes().unwrap().iter().any(is_kernels));
    // The kernel may leave some out of its list.
    let threads = kernel_threads();
    assert!(threads.contains(&KTHREADD) && threads.len() > 1);
    for pid in [KTHREADD, *threads.last().unwrap()] {
        assert!(sampler.look_at(pid, None).is_none());
    }
}

#[test]
fn new_processes_are_found_whichever_way_they_are_looked_for() {
    let mut sampler = Sampler::default();
    for _ in 0..2 * ROUNDS {
        let child = Running::start("sleep", &["60"]);
        // Like a new process, a new thread has the next pid.
        let thread = thread::spawn(|| {
            let thread = fs::read_link("/proc/thread-self").unwrap();
            thread::sleep(Duration::from_millis(20));
            thread
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .parse()
                .unwrap()
        });
        sleep(Duration::from_millis(5));
        let procs = sampler.list_processes().unwrap();
        let has = |pid| procs.iter().filter(|p| p.pid == pid).count();

        assert_eq!((has(child.pid()), has(process::id())), (1, 1));
        assert_eq!(has(thread.join().unwrap()), 0);
        assert!(procs.is_sorted_by_key(|p| p.pid));
    }
}

#[test]
fn few_pids_are_new_after_a_moment() {
    let mut sampler = Sampler::default();
    for _ in 0..3 {
        sampler.list_processes().unwrap();
    }
    assert_ne!(sampler.newest, [None; 2]);
    let new = sampler.new_pids().unwrap();
    assert!(new.len() <= FEW as usize && new.is_sorted(), "{new:?}");

    // Pids started over at the bottom: all of them have to be listed.
    sampler.newest = [Some(u32::MAX); 2];
    sampler.seen.clear();
    assert!(sampler.new_pids().unwrap().contains(&process::id()));
}

fn seen(sampler: &mut Sampler, pid: u32) -> &mut Seen {
    let mut seen = sampler.seen.iter_mut();
    seen.find(|seen| seen.proc.pid == pid).unwrap()
}

#[test]
fn an_idle_process_costs_one_open_file() {
    let idle = asleep();
    let busy = Running::start("sh", &["-c", "while :; do :; done"]);
    let mut sampler = Sampler::default();
    sampler.list_processes().unwrap();
    // Until it was looked at closely while it did nothing.
    while seen(&mut sampler, idle.pid()).details.is_some() {
        sampler.list_processes().unwrap();
    }
    let_it_work(busy.pid(), 1);
    sampler.list_processes().unwrap();

    assert!(seen(&mut sampler, busy.pid()).details.is_some());
    let idle = seen(&mut sampler, idle.pid());
    assert!(idle.details.is_none() && idle.stat.is_some());
}

#[test]
fn a_process_that_stops_goes_back_to_0_percent() {
    let mut sampler = Sampler::default();
    let child = Running::start("sh", &["-c", "while :; do :; done"]);
    find(&mut sampler, child.pid());
    let_it_work(child.pid(), 5);
    let busy = find(&mut sampler, child.pid());
    assert!(busy.cpu_percent > 0.0);

    signal_processes(&[busy], Signal::STOP);
    wait_until(child.pid(), |stat| stat.state == b'T');
    find(&mut sampler, child.pid());
    let stopped = find(&mut sampler, child.pid());
    assert_eq!(stopped.cpu_percent, 0.0);
    // Its time goes on, or it would show too little once it starts again.
    seen(&mut sampler, child.pid()).at -= Duration::from_secs(100);
    find(&mut sampler, child.pid());
    assert!(seen(&mut sampler, child.pid()).at.elapsed() < Duration::from_secs(50));
}

#[test]
fn what_a_short_cut_missed_is_put_right_in_a_while() {
    let child = asleep();
    let mut sampler = Sampler::default();
    let mut right = find(&mut sampler, child.pid());
    // Until it was looked at closely while it did nothing.
    while seen(&mut sampler, child.pid()).details.is_some() {
        right = find(&mut sampler, child.pid());
    }
    seen(&mut sampler, child.pid()).proc.cmdline = "an old title".into();
    seen(&mut sampler, child.pid()).proc.memory = 1;
    assert_eq!(&*find(&mut sampler, child.pid()).cmdline, "an old title");

    for _ in 0..ROUNDS {
        sampler.list_processes().unwrap();
    }
    let mut now = find(&mut sampler, child.pid());
    assert!(now.memory > 1);
    now.memory = right.memory; // its share changes when others with the same libraries come and go
    assert_eq!(now, right);
}

#[test]
fn cpu_percent_is_measured_between_calls() {
    let child = Running::start("sh", &["-c", "while :; do :; done"]);
    let_it_work(child.pid(), 20);
    // The same when there are too many processes to keep their files open.
    for most_files in [usize::MAX, 0] {
        let mut sampler = Sampler {
            most_files,
            ..Sampler::default()
        };
        // The first call only sets the baseline.
        assert_eq!(find(&mut sampler, child.pid()).cpu_percent, 0.0);
        let_it_work(child.pid(), 5);
        let busy = find(&mut sampler, child.pid()).cpu_percent;

        assert!(0.0 < busy && busy < 200.0, "{busy}"); // without what it did before
        let kept = seen(&mut sampler, child.pid()).stat.is_some();
        assert_eq!(kept, most_files > 0);
    }
}

#[test]
fn every_process_has_its_own_time() {
    let child = Running::start("sh", &["-c", "while :; do :; done"]);
    let mut sampler = Sampler::default();
    find(&mut sampler, child.pid());
    seen(&mut sampler, child.pid()).at -= Duration::from_secs(100);
    let_it_work(child.pid(), 5);

    let busy = find(&mut sampler, child.pid()).cpu_percent;
    assert!(0.0 < busy && busy < 1.0, "{busy}"); // 0.05 s of 100
}

#[test]
fn memory_is_what_a_process_really_uses() {
    const MORE: u64 = 64 << 20;
    let before = snapshot(process::id()).memory;
    let room = vec![1_u8; MORE as usize];
    let after = snapshot(process::id()).memory;
    drop(black_box(room));

    let more = after - before;
    assert!((MORE / 2..MORE * 2).contains(&more), "{more}");
}

const MIB: u64 = 1 << 20;

#[test]
fn common_memory_only_counts_in_part() {
    let child = Running::start("sleep", &["60"]);
    let as_the_kernel_says = || {
        let mut sampler = Sampler::default();
        find(&mut sampler, child.pid()); // the shares are only read the second time
        let memory = find(&mut sampler, child.pid()).memory;
        let kernels = fs::read_to_string(format!("/proc/{}/smaps_rollup", child.pid())).unwrap();
        Some(memory) == parse_pss(&kernels)
    };
    // Its share changes when another program with the same libraries comes or goes, but not every time.
    assert!((0..50).any(|_| as_the_kernel_says()));
}

#[test]
fn the_share_of_the_common_memory_is_kept_until_there_is_more_of_it() {
    let share = |extra| Share {
        extra,
        common: 40 * MIB,
        read: Instant::now(),
        took: Duration::ZERO,
    };
    let resident = |own, common| Resident {
        own: own * MIB,
        common: common * MIB,
    };
    let kept = share(Some(4 * MIB as i64));
    assert_eq!(resident(10, 40).with(Some(&kept)), 14 * MIB);
    assert_eq!(resident(25, 44).with(Some(&kept)), 29 * MIB);
    for (common, is_outdated) in [
        (33, true),
        (34, false),
        (40, false),
        (46, false),
        (47, true),
    ] {
        assert_eq!(
            kept.is_outdated(resident(10, common)),
            is_outdated,
            "{common}"
        );
    }
    // Big processes take the kernel longer, so they are read less often.
    let slow = Share {
        took: Duration::from_millis(5),
        ..share(Some(0))
    };
    assert!(!slow.is_outdated(resident(10, 80)));
    // Copies of a parent have less than their own pages.
    let copy = share(Some(-3 * MIB as i64));
    assert_eq!(resident(10, 40).with(Some(&copy)), 7 * MIB);
    assert_eq!(resident(2, 40).with(Some(&copy)), 0);
}

#[test]
fn what_the_kernel_does_not_tell_is_estimated() {
    let resident = Resident::parse("5000 300 90 10 0 200 0").unwrap();
    let page = page_size() as u64;
    assert_eq!((resident.own, resident.common), (210 * page, 90 * page));
    assert_eq!(resident.with(None), 240 * page);
    // Asking for a process of root fails, like for one that isn't there. It isn't tried again each time.
    let denied = Share::read(0xFFFFFFFF, resident);
    assert_eq!(denied.extra, None);
    assert_eq!(resident.with(Some(&denied)), 240 * page);
    let more = Resident {
        common: 9 * resident.common,
        ..resident
    };
    assert!(!denied.is_outdated(more));

    assert_eq!(
        parse_pss("5-7 ---p 0 00:00 0 [rollup]\nRss: 90 kB\nPss:   12 kB\nPss_Anon: 5 kB\n"),
        Some(12 * 1024)
    );
    assert_eq!(parse_pss(""), None);
}

#[test]
fn a_process_that_starts_another_program_shows_the_new_one() {
    let mut child = Running::start("sh", &["-c", "read line; exec sleep 60"]);
    let mut sampler = Sampler::default();
    let before = find(&mut sampler, child.pid());
    let input = child.0.stdin.as_mut().unwrap();
    input.write_all(b"go\n").unwrap();
    let cmdline = format!("/proc/{}/cmdline", child.pid());
    wait_for(|| (fs::read(&cmdline).unwrap() == b"sleep\x0060\0").then_some(()));
    let after = find(&mut sampler, child.pid());

    assert_eq!((&*before.name, &*after.name), ("sh", "sleep"));
    assert_eq!(&*after.cmdline, "sleep 60");
    assert_eq!(after.started, before.started);
}

#[test]
fn a_reused_pid_is_a_new_process() {
    let mut sampler = Sampler::default();
    let earlier = Running::start("sleep", &["60"]);
    find(&mut sampler, earlier.pid());
    let place = sampler
        .seen
        .iter()
        .position(|seen| seen.proc.pid == earlier.pid());
    let mut left = sampler.seen.remove(place.unwrap());
    drop(earlier);
    let busy = Running::start("sh", &["-c", "while :; do :; done"]);
    let_it_work(busy.pid(), 5);
    // What is left of the earlier process when its pid is in use again
    left.proc.pid = busy.pid();
    left.proc.started -= 1;
    left.ticks = u64::MAX;
    sampler.seen.push(left);
    let found = find(&mut sampler, busy.pid());

    assert_eq!(
        (&*found.name, &*found.cmdline),
        ("sh", "sh -c while :; do :; done")
    );
    assert!(found.cpu_percent > 0.0);
}

#[test]
fn signal_processes_terminates_the_given_process() {
    let mut child = Running::start("sleep", &["10"]);

    assert_eq!(
        signal_processes(&[snapshot(child.pid())], Signal::TERM),
        (1, vec![])
    );
    assert_eq!(
        child.0.wait().unwrap().signal(),
        Some(Signal::TERM.as_raw())
    );
}

#[test]
fn signal_processes_ignores_a_process_that_already_exited() {
    let child = Running::start("sleep", &["60"]);
    let earlier = snapshot(child.pid());
    drop(child);

    assert_eq!(signal_processes(&[earlier], Signal::TERM), (0, vec![]));
}

#[test]
fn signal_processes_leaves_a_reused_pid_alone() {
    let mut child = Running::start("sleep", &["60"]);
    let found = snapshot(child.pid());
    // What a snapshot of the pid's previous owner looks like
    let earlier = Proc {
        started: found.started - 1,
        ..found
    };

    assert_eq!(signal_processes(&[earlier], Signal::KILL), (0, vec![]));
    assert!(child.0.try_wait().unwrap().is_none());
}

#[test]
fn signal_processes_reports_what_it_may_not_signal() {
    if real_user(process::id()) == Some(0) {
        return; // root may signal anyone
    }
    let mut procs = Sampler::default().list_processes().unwrap();
    procs.retain(|p| p.pid > 1 && real_user(p.pid) == Some(0));
    procs.truncate(1);
    let Some(other) = procs.first() else {
        return; // no process of another user
    };

    // Programs ignore this signal unless they ask for it, in case it does arrive.
    let (sent, failed) = signal_processes(&procs, Signal::URG);

    assert_eq!(sent, 0);
    assert_eq!(
        failed,
        [format!(
            "{} ({}): operation not permitted",
            other.name, other.pid
        )]
    );
}

#[test]
fn signal_processes_never_signals_this_program_or_pid_1() {
    let me = snapshot(process::id());

    assert_eq!(signal_processes(&[me], Signal::KILL), (0, vec![]));
    assert_eq!(signal_processes(&[snapshot(1)], Signal::URG), (0, vec![]));
}

#[test]
fn real_user_of_a_process() {
    assert_eq!(
        real_user(process::id()),
        Some(rustix::process::getuid().as_raw())
    );
    assert_eq!(real_user(0xFFFFFFFF), None); // more than a pid can be
}

#[test]
fn name_of_reads_comm() {
    let me = process::id();
    let comm = fs::read_to_string(format!("/proc/{me}/comm")).unwrap();

    assert_eq!(name_of(me).as_deref(), Some(comm.trim()));
    assert_eq!(name_of((1 << 22) + 1), None); // no pid is that high
}

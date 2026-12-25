use std::collections::HashSet;
use std::process;

use super::*;

const EVERY: Duration = Duration::from_secs(4);

fn collector() -> Collector {
    Collector::new(Arc::new(Desktop::detect(|_| None))).unwrap()
}

#[test]
fn collect_lists_every_process_exactly_once() {
    let snapshot = collector().collect(EVERY).unwrap();
    let pids: Vec<u32> = snapshot.processes().map(|p| p.pid).collect();

    assert!(pids.contains(&process::id()));
    assert_eq!(pids.iter().collect::<HashSet<_>>().len(), pids.len());
    assert!((0.0..=100.0).contains(&snapshot.load.cpu));
    assert!(
        0 < snapshot.load.memory_used && snapshot.load.memory_used < snapshot.load.memory_total
    );
    // Nobody lists the windows of an unknown desktop, and that is no reason to complain.
    assert_eq!((snapshot.windows_from, snapshot.problem), (None, None));
    assert!(snapshot.groups.is_empty());
}

#[test]
fn a_desktop_that_does_not_answer_is_a_problem() {
    let sway = |name: &str| (name == "SWAYSOCK").then(|| "/nowhere".to_owned());
    let mut collector = Collector::new(Arc::new(Desktop::detect(sway))).unwrap();
    let snapshot = collector.collect(EVERY).unwrap();

    assert_eq!(snapshot.windows_from, None);
    assert!(
        snapshot
            .problem
            .unwrap()
            .starts_with("sway is not answering")
    );
    assert!(!snapshot.background.is_empty());
}

#[test]
fn samples_are_kept_apart() {
    let mut collector = collector();
    let start = Instant::now();
    collector.collect(EVERY).unwrap();
    collector.load().unwrap();
    collector.collect(EVERY).unwrap();

    assert!(start.elapsed() >= 2 * MIN_INTERVAL); // CPU usage over a few milliseconds would read 0%
}

#[test]
fn privacy_knows_the_programs_of_the_snapshot() {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    let mut collector = collector();
    let snapshot = collector.collect(EVERY).unwrap();
    let privacy = collector.privacy(&snapshot).unwrap();

    let me = snapshot
        .processes()
        .find(|p| p.pid == process::id())
        .unwrap();
    let mine = privacy
        .network
        .iter()
        .find(|program| program.name.as_deref() == Some(&*me.name));
    assert!(
        mine.unwrap()
            .listening
            .contains(&(network::Protocol::Udp, port))
    );
}

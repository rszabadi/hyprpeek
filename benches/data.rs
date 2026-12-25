//! CPU time per call in a release build, to compare with the Python version: `cargo bench --bench data`.

use std::hint::black_box;
use std::sync::Arc;
use std::time::Duration;
use std::{env, fs, io};

use hyprpeek::data::autostart::list_autostart;
use hyprpeek::data::desktop::Desktop;
use hyprpeek::data::privacy::{MediaSampler, network};
use hyprpeek::data::snapshot::Collector;
use hyprpeek::data::{gpu, load, processes};

const EVERY: Duration = Duration::from_secs(4);

fn main() -> io::Result<()> {
    let env = |name: &str| env::var(name).ok();
    let desktop = Arc::new(Desktop::detect(env));
    let mut processes = processes::Sampler::default();
    let mut load = load::Sampler::new()?;
    let mut gpu = gpu::Sampler::default();
    let mut media = MediaSampler::new(|name| env::var(name).ok());
    let mut network = network::Sampler::default();
    let mut pids: Vec<u32> = processes.list_processes()?.iter().map(|p| p.pid).collect();
    pids.sort_unstable();
    println!("{} processes", pids.len());
    measure("list_processes", 500, || processes.list_processes());
    measure("system_load", 5000, || load.system_load());
    measure("windows", 1000, || desktop.list_windows());
    measure("gpu", 5000, || gpu.read(EVERY));
    measure("devices", 2000, || {
        media.read(|| Ok(pids.clone()), |_| None)
    });
    measure("network", 2000, || network.read(&pids, |_| None));
    measure("autostart", 200, || list_autostart(env));
    let mut collector = Collector::new(desktop)?;
    // Half a second lies between two of these, so it runs as cold as in real life.
    measure("everything", 20, || {
        let snapshot = collector.collect(EVERY)?;
        let privacy = collector.privacy(&snapshot)?;
        io::Result::Ok((snapshot, privacy))
    });
    Ok(())
}

fn measure<T>(name: &str, rounds: u32, mut call: impl FnMut() -> T) {
    call(); // the first one opens what stays open from then on
    let before = cpu_ms();
    for _ in 0..rounds {
        black_box(call());
    }
    println!(
        "{name:<15} {:7.3} ms",
        (cpu_ms() - before) / f64::from(rounds)
    );
}

/// What the main thread has used so far, with the kernel's work for it.
fn cpu_ms() -> f64 {
    let times = fs::read_to_string("/proc/self/schedstat").unwrap();
    let nanoseconds = times.split(' ').next().unwrap();
    nanoseconds.parse::<f64>().unwrap() / 1e6
}

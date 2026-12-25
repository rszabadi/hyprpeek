//! The load of the whole system: CPU, memory, temperature and network speed, from /proc and /sys.

use std::array;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::files::Live;

/// Measures the load, and remembers the previous sample: CPU and network figures are what
/// happened in between.
pub struct Sampler {
    stat: Live,
    meminfo: Live,
    averages: Live,
    uptime: Live,
    interfaces: Live,
    /// One for each core, or for each group of cores that share a clock.
    frequencies: Vec<Live>,
    temperature: Option<Live>,
    room: Vec<u8>,
    /// See `parse_cpu_times()`.
    cpu_times: Vec<(i64, i64)>,
    /// Every network interface, and whether it is a card.
    cards: Vec<(String, bool)>,
    /// (when, bytes received, bytes sent).
    net: Option<(Instant, u64, u64)>,
}

#[derive(Debug)]
pub struct Load {
    /// All cores together, 0-100.
    pub cpu: f64,
    /// Each core, 0-100.
    pub cores: Vec<f64>,
    /// Bytes, like all of the memory.
    pub memory_used: u64,
    /// Page cache and buffers: given back when programs need it.
    pub memory_cached: u64,
    pub memory_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    /// 1, 5 and 15 minutes.
    pub load_average: [f64; 3],
    /// Seconds.
    pub uptime: f64,
    /// None where the kernel doesn't say.
    pub frequency_mhz: Option<f64>,
    /// °C, None without a known CPU sensor.
    pub temperature: Option<f64>,
    /// Bytes per second received and sent over the network cards, None on the first call.
    pub net_speed: Option<(f64, f64)>,
}

/// AMD, Intel, AMD (zenpower), ARM boards.
const CPU_SENSORS: [&str; 4] = ["k10temp", "coretemp", "zenpower", "cpu_thermal"];

/// The CPU's temperature file. Its first input is Tctl (AMD) or the package (Intel).
fn cpu_sensor(hwmon: &Path) -> Option<PathBuf> {
    let mut folders: Vec<_> = fs::read_dir(hwmon)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    folders.sort();
    let is_cpu = |folder: &PathBuf| {
        let name = fs::read_to_string(folder.join("name")).unwrap_or_default();
        CPU_SENSORS.contains(&name.trim()) && folder.join("temp1_input").exists()
    };
    Some(folders.into_iter().find(is_cpu)?.join("temp1_input"))
}

fn frequency_files() -> Vec<Live> {
    let Ok(policies) = fs::read_dir("/sys/devices/system/cpu/cpufreq") else {
        return Vec::new();
    };
    policies
        .flatten()
        .filter_map(|policy| Live::open(policy.path().join("scaling_cur_freq")).ok())
        .collect()
}

/// The numbers at the start of a text.
fn numbers(text: &[u8]) -> impl Iterator<Item = f64> {
    let words = str::from_utf8(text).unwrap_or_default().split_whitespace();
    words.map_while(|word| word.parse().ok())
}

/// A file with one number in thousandths: a temperature in °C, or a clock speed in MHz.
fn read_thousandths(file: &Live) -> Option<f64> {
    Some(numbers(file.read(&mut [0; 64]).ok()?).next()? / 1000.0)
}

/// (busy, total) clock ticks since boot from /proc/stat: all cores together, then each one.
fn parse_cpu_times(stat: &str) -> Vec<(i64, i64)> {
    stat.lines()
        .take_while(|line| line.starts_with("cpu"))
        .map(|line| {
            // user, nice, system, idle, iowait, irq, softirq, steal. The guest time after those
            // is part of user.
            let mut ticks = [0; 8];
            for (ticks, field) in ticks.iter_mut().zip(line.split_whitespace().skip(1)) {
                *ticks = field.parse().unwrap_or(0);
            }
            let total = ticks.iter().sum::<i64>();
            (total - ticks[3] - ticks[4], total)
        })
        .collect()
}

/// How busy the CPU was between two (busy, total) samples, 0-100.
fn busy_percent(before: (i64, i64), after: (i64, i64)) -> f64 {
    let (busy, total) = (after.0 - before.0, after.1 - before.1);
    if total > 0 {
        (100.0 * busy as f64 / total as f64).clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// /proc/meminfo in bytes. Its "kB" are really KiB.
fn parse_meminfo(text: &str) -> HashMap<&str, u64> {
    text.lines()
        .filter_map(|line| {
            let (name, amount) = line.split_once(':')?;
            let kib: u64 = amount.split_whitespace().next()?.parse().ok()?;
            Some((name, kib * 1024))
        })
        .collect()
}

impl Sampler {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            stat: Live::open("/proc/stat")?,
            meminfo: Live::open("/proc/meminfo")?,
            averages: Live::open("/proc/loadavg")?,
            uptime: Live::open("/proc/uptime")?,
            interfaces: Live::open("/proc/net/dev")?,
            frequencies: frequency_files(),
            temperature: cpu_sensor(Path::new("/sys/class/hwmon"))
                .and_then(|file| Live::open(file).ok()),
            room: vec![0; 64 * 1024],
            cpu_times: Vec::new(),
            cards: Vec::new(),
            net: None,
        })
    }

    /// CPU, memory and swap. The CPU figures cover the time since the previous call.
    pub fn system_load(&mut self) -> io::Result<Load> {
        let stat = self.stat.read(&mut self.room)?;
        let now = parse_cpu_times(&String::from_utf8_lossy(stat));
        if self.cpu_times.len() != now.len() {
            self.cpu_times = now.clone(); // first call, or a core went offline
        }
        let samples = self.cpu_times.iter().zip(&now);
        let mut busy = samples.map(|(&before, &after)| busy_percent(before, after));
        let cpu = busy.next().unwrap_or(0.0);
        let cores = busy.collect();
        self.cpu_times = now;

        // A core that is switched off has no number.
        let speeds: Vec<f64> = self
            .frequencies
            .iter()
            .filter_map(read_thousandths)
            .collect();
        let net_speed = self.net_speed()?;
        let mut averages = [0; 128];
        let mut averages = numbers(self.averages.read(&mut averages)?);
        let mut uptime = [0; 128];
        let meminfo = String::from_utf8_lossy(self.meminfo.read(&mut self.room)?);
        let memory = parse_meminfo(&meminfo);
        Ok(Load {
            cpu,
            cores,
            memory_used: memory["MemTotal"].saturating_sub(memory["MemAvailable"]),
            memory_cached: memory["Cached"] + memory["Buffers"] + memory["SReclaimable"],
            memory_total: memory["MemTotal"],
            swap_used: memory["SwapTotal"].saturating_sub(memory["SwapFree"]),
            swap_total: memory["SwapTotal"],
            load_average: array::from_fn(|_| averages.next().unwrap_or(0.0)),
            uptime: numbers(self.uptime.read(&mut uptime)?)
                .next()
                .unwrap_or(0.0),
            frequency_mhz: (!speeds.is_empty())
                .then(|| speeds.iter().sum::<f64>() / speeds.len() as f64),
            temperature: self.temperature.as_ref().and_then(read_thousandths),
            net_speed,
        })
    }
}

// --- network speed -------------------------------------------------------------

/// Whether an interface is a network card: those have a device behind them.
///
/// Loopback, Docker bridges, veths and VPN tunnels like tailscale0 don't. Their traffic goes
/// through a card as well, so counting them too would count it twice.
fn is_card(net: &Path, interface: &str) -> bool {
    net.join(interface).join("device").exists()
}

/// Bytes per second received and sent between two (time, received, sent) samples.
///
/// None on the first sample. A counter that went down (a card was reset or unplugged)
/// counts as no traffic, not as a negative speed.
fn rates(before: Option<(Instant, u64, u64)>, after: (Instant, u64, u64)) -> Option<(f64, f64)> {
    let before = before.filter(|before| after.0 > before.0)?;
    let seconds = (after.0 - before.0).as_secs_f64();
    let per_second = |before, after| u64::saturating_sub(after, before) as f64 / seconds;
    Some((per_second(before.1, after.1), per_second(before.2, after.2)))
}

/// Each interface with the bytes it received and sent, from /proc/net/dev.
fn parse_net_dev(text: &str) -> Vec<(&str, u64, u64)> {
    text.lines()
        .skip(2)
        .filter_map(|line| {
            let (name, fields) = line.split_once(':')?;
            let mut fields = fields.split_whitespace();
            let received = fields.next()?.parse().ok()?;
            let sent = fields.nth(7)?.parse().ok()?;
            Some((name.trim(), received, sent))
        })
        .collect()
}

impl Sampler {
    fn net_speed(&mut self) -> io::Result<Option<(f64, f64)>> {
        let text = String::from_utf8_lossy(self.interfaces.read_all(&mut self.room)?);
        let interfaces = parse_net_dev(&text);
        let names = interfaces.iter().map(|&(name, ..)| name);
        if !names.clone().eq(self.cards.iter().map(|(name, _)| name)) {
            let net = Path::new("/sys/class/net");
            let cards = names.map(|name| (name.to_owned(), is_card(net, name)));
            self.cards = cards.collect();
        }
        let (mut received, mut sent) = (0, 0);
        for ((_, bytes_in, bytes_out), (_, is_card)) in interfaces.iter().zip(&self.cards) {
            if *is_card {
                received += bytes_in;
                sent += bytes_out;
            }
        }
        let now = (Instant::now(), received, sent);
        Ok(rates(self.net.replace(now), now))
    }
}

#[cfg(test)]
mod tests;

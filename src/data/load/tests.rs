use std::thread::{self, sleep};
use std::time::Duration;

use super::super::testing::{Folder, keep_busy};
use super::*;

#[test]
fn system_load_is_plausible() {
    let mut sampler = Sampler::new().unwrap();
    sampler.system_load().unwrap();
    sleep(Duration::from_millis(50));
    let load = sampler.system_load().unwrap();
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap();

    assert!((0.0..=100.0).contains(&load.cpu));
    assert_eq!(
        load.cores.len(),
        cpuinfo
            .lines()
            .filter(|l| l.starts_with("processor"))
            .count()
    );
    assert!(load.cores.iter().all(|core| (0.0..=100.0).contains(core)));
    assert!(0 < load.memory_used && load.memory_used < load.memory_total);
    assert!(load.memory_cached < load.memory_total);
    assert!(load.swap_used <= load.swap_total);
    assert!(load.load_average.iter().all(|&average| average >= 0.0));
    assert!(load.uptime > 0.0);
    assert!(
        load.temperature
            .is_none_or(|celsius| 0.0 < celsius && celsius < 125.0)
    );
}

fn hwmon(sensors: &[(&str, &str)]) -> Folder {
    let hwmon = Folder::new();
    for (i, (name, millidegrees)) in sensors.iter().enumerate() {
        hwmon.write(
            &format!("hwmon{i}/name"),
            &format!(
                "{name}
"
            ),
        );
        hwmon.write(
            &format!("hwmon{i}/temp1_input"),
            &format!(
                "{millidegrees}
"
            ),
        );
    }
    hwmon
}

#[test]
fn cpu_temperature_reads_the_cpu_sensor_only() {
    let hwmon = hwmon(&[("nvme", "39850"), ("amdgpu", "47000"), ("k10temp", "44125")]);
    let sensor = Live::open(cpu_sensor(&hwmon.path("")).unwrap()).unwrap();

    assert_eq!(read_thousandths(&sensor), Some(44.125));
}

#[test]
fn cpu_temperature_without_a_known_sensor() {
    let hwmon = hwmon(&[("nvme", "39850")]);

    assert_eq!(cpu_sensor(&hwmon.path("")), None);
    assert_eq!(cpu_sensor(&hwmon.path("missing")), None);
}

#[test]
fn parse_cpu_times_adds_up_the_right_columns() {
    // user nice system idle iowait irq softirq steal guest guest_nice
    let stat =
        "cpu  140 1 50 820 50 2 3 4 20 0\ncpu0 100 0 0 900 0 0 0 0 0 0\nintr 5 1 2\nctxt 99\n";

    // guest time is inside user time already: it must not count twice
    assert_eq!(parse_cpu_times(stat), [(200, 1070), (100, 1000)]);
}

#[test]
fn busy_percent_stays_between_0_and_100() {
    assert_eq!(busy_percent((150, 1000), (200, 1100)), 50.0);
    assert_eq!(busy_percent((150, 1000), (150, 1100)), 0.0);
    assert_eq!(busy_percent((150, 1000), (150, 1000)), 0.0); // no time passed
    assert_eq!(busy_percent((150, 1000), (140, 1100)), 0.0); // iowait can go down, so "busy" can too
}

#[test]
fn parse_meminfo_and_net_dev() {
    let meminfo =
        "MemTotal:        5978708 kB\nMemAvailable:    3300000 kB\nHugePages_Total:       0\n";
    assert_eq!(parse_meminfo(meminfo)["MemTotal"], 5978708 * 1024);
    let net_dev = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 5512    60    0    0    0     0          0         0     5512      60    0    0    0     0       0          0
wlp1s0:123456789 1000   0    2    0     0          0         0  9876543     800    0    0    0     0       0          0
";
    let expected = [("lo", 5512, 5512), ("wlp1s0", 123456789, 9876543)];
    assert_eq!(parse_net_dev(net_dev), expected);
}

#[test]
fn system_load_works_from_a_new_thread_each_time() {
    // The app samples on a fresh worker thread every time: the last sample has to come along.
    let mut sampler = Sampler::new().unwrap();
    thread::scope(|scope| scope.spawn(|| sampler.system_load()).join())
        .unwrap()
        .unwrap();
    keep_busy(Duration::from_millis(300));
    let load = thread::scope(|scope| scope.spawn(|| sampler.system_load()).join())
        .unwrap()
        .unwrap();

    assert!(load.cpu > 0.0); // one busy core of 128 is less than 1%
}

#[test]
fn rates_are_bytes_per_second_and_never_negative() {
    let start = Instant::now();
    let later = start + Duration::from_secs(2);

    assert_eq!(rates(None, (start, 100, 50)), None);
    assert_eq!(
        rates(Some((start, 100, 50)), (later, 300, 50)),
        Some((100.0, 0.0))
    );
    // Card reset: no negative speed
    assert_eq!(
        rates(Some((start, 500, 50)), (later, 100, 90)),
        Some((0.0, 20.0))
    );
    assert_eq!(rates(Some((later, 1, 1)), (later, 2, 2)), None);
}

#[test]
fn cards_are_the_interfaces_with_a_device() {
    let net = Folder::new();
    net.write(
        "eno1/device/vendor",
        "0x10ec
",
    );
    net.write(
        "tailscale0/type",
        "65534
",
    );

    assert!(is_card(&net.path(""), "eno1"));
    assert!(!is_card(&net.path(""), "tailscale0"));
    assert!(!is_card(&net.path(""), "missing"));
}

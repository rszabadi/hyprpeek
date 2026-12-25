use super::super::testing::{Folder, wait_for};
use super::*;

const PCI_IDS: &str = "1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t13c0  Granite Ridge [Radeon 610M]
#\tA comment inside the vendor block

\t7590  Navi 44 [Radeon RX 9050 / 9060 XT]
\t\t1002 0001  Not a device of its own
\t9999  Without a marketing name
1022  Advanced Micro Devices, Inc. [AMD]
\t7590  Not a graphics card
10de  NVIDIA Corporation
\t2484  GA104 [GeForce RTX 3070]
";
const EVERY: Duration = Duration::from_secs(4);

fn card(drm: &Folder, name: &str, files: &[(&str, &str)]) {
    let usual = [("vendor", "0x1002"), ("power/runtime_status", "active")];
    for (file, text) in usual.iter().chain(files) {
        drm.write(&format!("{name}/device/{file}"), &format!("{text}\n"));
    }
}

fn sampler(drm: &Folder) -> Sampler {
    let pci_ids = drm.write("pci.ids", PCI_IDS);
    Sampler::new(drm.path(""), pci_ids, drm.path("nvidia-smi"))
}

const SMALL: [(&str, &str); 3] = [
    ("device", "0x13c0"),
    ("gpu_busy_percent", "3"),
    ("mem_info_vram_total", "536870912"),
];
const BIG: [(&str, &str); 7] = [
    ("device", "0x7590"),
    ("gpu_busy_percent", "32"),
    ("mem_info_vram_total", "17179869184"),
    ("mem_info_vram_used", "3221225472"),
    ("hwmon/hwmon2/temp1_input", "48000"),
    ("hwmon/hwmon2/power1_average", "61000000"),
    ("hwmon/hwmon3/temp1_input", "99000"), // the first folder counts
];

fn small() -> Gpu {
    Gpu {
        name: "Radeon 610M".into(),
        busy: 3.0,
        vram_used: 0,
        vram_total: 512 << 20,
        temperature: None,
        power: None,
    }
}

fn big() -> Gpu {
    Gpu {
        name: "Radeon RX 9050 / 9060 XT".into(),
        busy: 32.0,
        vram_used: 3 << 30,
        vram_total: 16 << 30,
        temperature: Some(48.0),
        power: Some(61.0),
    }
}

#[test]
fn the_card_with_the_most_video_memory_wins() {
    let drm = Folder::new();
    card(&drm, "card0", &SMALL);
    card(&drm, "card1", &BIG);
    drm.write("card1-DP-1/status", "connected\n"); // a connector, not a card
    let mut sampler = sampler(&drm);

    assert_eq!(sampler.read(EVERY), Some(big()));
    drm.write("card1/device/gpu_busy_percent", "33\n");
    assert_eq!(
        sampler.read(EVERY),
        Some(Gpu {
            busy: 33.0,
            ..big()
        })
    );
}

#[test]
fn a_sleeping_card_is_left_alone_until_it_wakes_up() {
    let drm = Folder::new();
    let status = "card1/device/power/runtime_status";
    card(&drm, "card0", &SMALL);
    drm.write(status, "suspended\n"); // and nothing else: looking for more would wake it
    let mut sampler = sampler(&drm);
    assert_eq!(sampler.read(EVERY), Some(small()));

    card(&drm, "card1", &BIG);
    assert_eq!(sampler.read(EVERY), Some(big()));
    drm.write(status, "suspended\n");
    assert_eq!(sampler.read(EVERY), Some(small()));
}

#[test]
fn cards_can_come_and_go() {
    let drm = Folder::new();
    let mut sampler = sampler(&drm);
    assert_eq!(sampler.read(EVERY), None);

    card(&drm, "card0", &BIG);
    assert_eq!(sampler.read(EVERY), Some(big()));
    fs::remove_dir_all(drm.path("card0")).unwrap();
    assert_eq!(sampler.read(EVERY), None);
}

#[test]
fn an_nvidia_card_wins_over_the_one_in_the_cpu_if_it_can_be_asked() {
    let drm = Folder::new();
    card(&drm, "card0", &SMALL);
    let nvidia = [
        ("vendor", "0x10de"),
        ("device", "0x2484"),
        (
            "uevent",
            "DRIVER=nvidia\nPCI_ID=10DE:2484\nPCI_SLOT_NAME=0000:01:00.0",
        ),
    ];
    card(&drm, "card1", &nvidia);
    // Without NVIDIA's program there is only the other card.
    assert_eq!(sampler(&drm).read(EVERY), Some(small()));

    nvidia::tests::stand_in(&drm, "12, 1024, 8192, 45, 35.20, NVIDIA GeForce RTX 3070");
    let mut sampler = sampler(&drm);
    // The name is there from the start, the figures come when they come.
    assert_eq!(sampler.read(EVERY).unwrap().name, "GeForce RTX 3070");
    let answer = wait_for(|| sampler.read(EVERY).filter(|gpu| gpu.vram_total > 0));
    assert_eq!(answer.busy, 12.0);
    let asked = fs::read_to_string(drm.path("nvidia-smi.asked")).unwrap();
    assert!(
        asked.starts_with("--id=0000:01:00.0 --query-gpu="),
        "{asked}"
    );

    // Asking it while it sleeps would wake it up.
    drm.write("card1/device/power/runtime_status", "suspended\n");
    assert_eq!(sampler.read(EVERY), Some(small()));
    let source = sampler.cards.iter().find_map(|card| match &card.source {
        Some(Source::Nvidia(card)) => Some(card),
        _ => None,
    });
    assert!(!source.unwrap().is_running());
}

#[test]
fn only_a_second_card_may_sleep() {
    let drm = Folder::new();
    let may_sleep = |control, boot_vga| {
        let uevent = "DRIVER=nvidia\nPCI_SLOT_NAME=0000:01:00.0";
        let files = [
            ("uevent", uevent),
            ("power/control", control),
            ("boot_vga", boot_vga),
        ];
        card(&drm, "card0", &files);
        let device = drm.path("card0/device");
        match Source::find(&device, &drm.path("pci.ids"), &drm.path("nvidia-smi")) {
            Some(Source::Nvidia(card)) => card.may_sleep(),
            _ => panic!("not an NVIDIA card"),
        }
    };
    assert!(may_sleep("auto", "0"));
    assert!(!may_sleep("auto", "1")); // it shows the desktop
    assert!(!may_sleep("on", "0"));
}

#[test]
fn a_card_that_cannot_tell_is_not_shown() {
    let drm = Folder::new();
    card(&drm, "card0", &[]);
    card(
        &drm,
        "card1",
        &[("vendor", "0x10de"), ("uevent", "DRIVER=nouveau")],
    );
    card(
        &drm,
        "card2",
        &[("vendor", "0x8086"), ("uevent", "DRIVER=i915")],
    );
    assert_eq!(sampler(&drm).read(EVERY), None);

    let nowhere = || drm.path("missing");
    let mut sampler = Sampler::new(nowhere(), nowhere(), nowhere());
    assert_eq!(sampler.read(EVERY), None);
}

#[test]
fn card_names_come_from_the_id_list() {
    let folder = Folder::new();
    let ids = folder.write("pci.ids", PCI_IDS);
    let name = |vendor: &str, device: &str, ids: &Path| {
        card(&folder, "card0", &[("vendor", vendor), ("device", device)]);
        card_name(&folder.path("card0/device"), ids)
    };

    assert_eq!(name("0x1002", "0x7590", &ids), "Radeon RX 9050 / 9060 XT");
    assert_eq!(name("0x1002", "0x9999", &ids), "Without a marketing name");
    assert_eq!(name("0x10de", "0x2484", &ids), "GeForce RTX 3070");
    assert_eq!(name("0x1002", "0x0001", &ids), "AMD GPU");
    assert_eq!(name("0x1002", "0x7590", &folder.path("missing")), "AMD GPU");
    assert_eq!(name("0x10de", "0x7590", &ids), "NVIDIA GPU");
    assert_eq!(name("", "", &ids), "GPU");
}

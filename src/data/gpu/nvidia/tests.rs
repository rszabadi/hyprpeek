//! No real card was at hand: the lines are as in the manual of nvidia-smi, and a script prints them.

use std::fs;
use std::path::Path;
use std::thread::sleep;

use super::super::super::testing::{Folder, wait_for};
use super::*;

const EVERY: Duration = Duration::from_secs(2);
const IDLE_CARD: &str = "0, 210, 8192, 38, 9.80, NVIDIA GeForce RTX 3050 Laptop GPU";
const BUSY_CARD: &str = "97, 6000, 8192, 71, 80.00, NVIDIA GeForce RTX 3050 Laptop GPU";

/// Puts something into the folder that answers like nvidia-smi.
pub fn stand_in(folder: &Folder, says: &str) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/nvidia-smi");
    folder.write("nvidia-smi.says", &format!("{says}\n"));
    folder.link("nvidia-smi", script);
}

impl Nvidia {
    pub fn is_running(&self) -> bool {
        self.helper.is_some()
    }

    pub fn may_sleep(&self) -> bool {
        self.may_sleep
    }
}

fn nvidia(folder: &Folder, may_sleep: bool) -> Nvidia {
    let program = folder.path("nvidia-smi");
    Nvidia::new(program, "0000:01:00.0".into(), may_sleep, "RTX".into())
}

fn asked(folder: &Folder) -> Vec<String> {
    let asked = fs::read_to_string(folder.path("nvidia-smi.asked")).unwrap_or_default();
    asked.lines().map(str::to_owned).collect()
}

#[test]
fn parse_reads_what_a_card_can_tell() {
    let gpu = Gpu {
        name: "GeForce RTX 3070".into(),
        busy: 12.0,
        vram_used: 1234 << 20,
        vram_total: 8192 << 20,
        temperature: Some(45.0),
        power: Some(35.2),
    };
    let line = "12, 1234, 8192, 45, 35.20, NVIDIA GeForce RTX 3070";
    assert_eq!(parse(line), Some(gpu.clone()));
    let without_power = Gpu { power: None, ..gpu };
    let line = "12, 1234, 8192, 45, [N/A], NVIDIA GeForce RTX 3070";
    assert_eq!(parse(line), Some(without_power));
    assert_eq!(
        parse("1, 2, 3, 4, 5, Quadro, with a comma").unwrap().name,
        "Quadro, with a comma"
    );

    for useless in [
        "",
        "No devices were found",
        "NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver.",
        "[N/A], 1234, 8192, 45, 35.20, a card that can't tell its load",
        "12, [N/A], [N/A], 45, 35.20, a card without memory of its own",
    ] {
        assert_eq!(parse(useless), None, "{useless}");
    }
}

#[test]
fn the_program_stays_and_its_newest_line_counts() {
    let folder = Folder::new();
    stand_in(&folder, BUSY_CARD);
    let mut card = nvidia(&folder, false);
    wait_for(|| card.read(EVERY).filter(|gpu| gpu.busy == 97.0));
    stand_in_says(&folder, IDLE_CARD);
    wait_for(|| card.read(EVERY).filter(|gpu| gpu.busy == 0.0));
    for _ in 0..2 * IDLE_ROUNDS {
        sleep(Duration::from_millis(30));
        card.read(EVERY);
    }
    // A card that never sleeps is asked for as long as somebody looks, by one process.
    assert!(card.is_running());
    assert_eq!(asked(&folder).len(), 1);

    card.read(2 * EVERY);
    wait_for(|| (asked(&folder).len() == 2).then_some(()));
    let loops = asked(&folder);
    assert!(
        loops[0].ends_with(" --loop=2") && loops[1].ends_with(" --loop=4"),
        "{loops:?}"
    );

    let process = format!("/proc/{}", card.helper.as_ref().unwrap().child.id());
    assert!(Path::new(&process).exists());
    card.stop();
    assert!(!Path::new(&process).exists());
}

#[test]
fn a_card_that_may_sleep_is_left_alone_while_it_has_nothing_to_do() {
    let folder = Folder::new();
    stand_in(&folder, IDLE_CARD);
    let mut card = nvidia(&folder, true);
    let last = wait_for(|| {
        let gpu = card.read(EVERY);
        gpu.filter(|_| !card.is_running())
    });
    assert_eq!(last.vram_total, 8192 << 20); // it still shows what it said last
    assert_eq!(card.read(EVERY), Some(last));
    assert!(!card.is_running());

    // After a while it is asked again, and then for as long as it's busy.
    stand_in_says(&folder, BUSY_CARD);
    card.rests_until = Some(Instant::now());
    wait_for(|| card.read(EVERY).filter(|gpu| gpu.busy == 97.0));
    for _ in 0..2 * IDLE_ROUNDS {
        sleep(Duration::from_millis(30));
        card.read(EVERY);
    }
    assert!(card.is_running());
}

#[test]
fn a_program_that_fails_is_tried_again_later() {
    let folder = Folder::new();
    stand_in(
        &folder,
        "NVIDIA-SMI has failed because it couldn't communicate with the driver.",
    );
    let mut card = nvidia(&folder, false);
    assert_eq!(card.vram_total(), u64::MAX); // asked before the others until it's known
    wait_for(|| card.read(EVERY).is_none().then_some(()));
    assert_eq!((card.is_running(), card.vram_total()), (false, 0));

    stand_in_says(&folder, BUSY_CARD);
    assert_eq!(card.read(EVERY), None);
    card.rests_until = Some(Instant::now());
    assert_eq!(card.vram_total(), u64::MAX);
    wait_for(|| card.read(EVERY));
    assert_eq!(card.vram_total(), 8192 << 20);

    fs::remove_file(folder.path("nvidia-smi.says")).unwrap(); // so it ends
    wait_for(|| card.read(EVERY).is_none().then_some(()));
}

/// In one step, or the script might read half a line.
fn stand_in_says(folder: &Folder, says: &str) {
    let new = folder.write("new", &format!("{says}\n"));
    fs::rename(new, folder.path("nvidia-smi.says")).unwrap();
}

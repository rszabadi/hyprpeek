//! The graphics card: load, video memory, temperature and power. The amdgpu driver has files for that,
//! NVIDIA's has a program.
//!
//! limitation: Intel's drivers only tell root how busy a card is, or each program for itself. There is
//! no GPU panel with those, nor with nouveau.

use std::cmp::Reverse;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::files::{Live, each_name, open_folder};
use nvidia::Nvidia;

mod nvidia;

const AMD: &str = "0x1002";
const NVIDIA: &str = "0x10de";

#[derive(Debug, Clone, PartialEq)]
pub struct Gpu {
    pub name: String,
    /// 0-100.
    pub busy: f64,
    /// Bytes.
    pub vram_used: u64,
    pub vram_total: u64,
    /// °C.
    pub temperature: Option<f64>,
    /// Watts.
    pub power: Option<f64>,
}

/// Reads the card's figures, and keeps their files open for the next time.
pub struct Sampler {
    drm: PathBuf,
    pci_ids: PathBuf,
    nvidia_smi: PathBuf,
    /// What was in `drm` when `cards` was made.
    names: Vec<CString>,
    /// The one with the most video memory first.
    cards: Vec<Card>,
}

struct Card {
    device: PathBuf,
    status: Option<Live>,
    /// None as long as the card sleeps, because asking would wake it up. And for a card that can't tell.
    source: Option<Source>,
}

/// Where the figures of a card come from.
enum Source {
    Files(Files),
    Nvidia(Nvidia),
}

struct Files {
    name: String,
    vram_total: u64,
    busy: Live,
    vram_used: Option<Live>,
    temperature: Option<Live>,
    power: Option<Live>,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new(
            "/sys/class/drm".into(),
            "/usr/share/hwdata/pci.ids".into(),
            "nvidia-smi".into(),
        )
    }
}

impl Sampler {
    fn new(drm: PathBuf, pci_ids: PathBuf, nvidia_smi: PathBuf) -> Self {
        Self {
            drm,
            pci_ids,
            nvidia_smi,
            names: Vec::new(),
            cards: Vec::new(),
        }
    }

    /// The card with the most video memory, so a graphics card wins over the one in the CPU.
    /// None without a card that says how busy it is. `every`: how long until the next call.
    pub fn read(&mut self, every: Duration) -> Option<Gpu> {
        let mut names = Vec::new();
        each_name(open_folder(&self.drm).ok()?, |name| {
            names.push(name.to_owned())
        })
        .ok()?;
        if names != self.names {
            self.cards = find_cards(&self.drm, &names);
            self.names = names;
        }
        for card in &mut self.cards {
            if card.source.is_none() && !card.is_asleep() {
                card.source = Source::find(&card.device, &self.pci_ids, &self.nvidia_smi);
            }
        }
        self.cards
            .sort_by_key(|card| Reverse(card.source.as_ref().map_or(0, Source::vram_total)));
        let mut gpu = None;
        for card in &mut self.cards {
            if gpu.is_none() && !card.is_asleep() {
                gpu = card.source.as_mut().and_then(|source| source.read(every));
            } else {
                card.rest();
            }
        }
        gpu
    }

    /// Nobody looks at the figures for now.
    pub fn rest(&mut self) {
        self.cards.iter_mut().for_each(Card::rest);
    }
}

/// The cards among the names in /sys/class/drm. The others are connectors, like card1-DP-1.
fn find_cards(drm: &Path, names: &[CString]) -> Vec<Card> {
    let mut names: Vec<&str> = names.iter().filter_map(|name| name.to_str().ok()).collect();
    names.retain(|name| {
        let number = name.strip_prefix("card").unwrap_or_default();
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    });
    names.sort_unstable();
    let cards = names.into_iter().map(|name| {
        let device = drm.join(name).join("device");
        Card {
            status: Live::open(device.join("power/runtime_status")).ok(),
            device,
            source: None,
        }
    });
    cards.collect()
}

impl Card {
    /// Whether it is switched off to save power, as laptops do with their second card.
    fn is_asleep(&self) -> bool {
        let mut room = [0; 64];
        let status = self
            .status
            .as_ref()
            .and_then(|file| file.read(&mut room).ok());
        status.is_some_and(|status| status.starts_with(b"suspended"))
    }

    fn rest(&mut self) {
        if let Some(Source::Nvidia(card)) = &mut self.source {
            card.stop();
        }
    }
}

impl Source {
    fn find(device: &Path, pci_ids: &Path, nvidia_smi: &Path) -> Option<Self> {
        if let Some(files) = Files::open(device, pci_ids) {
            return Some(Self::Files(files));
        }
        let text = |name| fs::read_to_string(device.join(name)).unwrap_or_default();
        let about = text("uevent");
        let about = |key| about.lines().find_map(|line| line.strip_prefix(key));
        if about("DRIVER=") != Some("nvidia") {
            return None;
        }
        // The card that shows the desktop never sleeps, whatever it is allowed to.
        let may_sleep = text("power/control").trim() == "auto" && text("boot_vga").trim() != "1";
        Some(Self::Nvidia(Nvidia::new(
            nvidia_smi.to_owned(),
            about("PCI_SLOT_NAME=")?.to_owned(),
            may_sleep,
            card_name(device, pci_ids),
        )))
    }

    fn vram_total(&self) -> u64 {
        match self {
            Self::Files(files) => files.vram_total,
            Self::Nvidia(card) => card.vram_total(),
        }
    }

    fn read(&mut self, every: Duration) -> Option<Gpu> {
        match self {
            Self::Files(files) => files.read(),
            Self::Nvidia(card) => card.read(every),
        }
    }
}

impl Files {
    /// None for a card that doesn't have them.
    fn open(device: &Path, pci_ids: &Path) -> Option<Self> {
        let open = |name| Live::open(device.join(name)).ok();
        let hwmon = fs::read_dir(device.join("hwmon")).into_iter().flatten();
        let hwmon = hwmon.filter_map(|folder| Some(folder.ok()?.path())).min();
        let sensor = |name| Live::open(hwmon.as_ref()?.join(name)).ok();
        Some(Self {
            vram_total: open("mem_info_vram_total")?
                .read_number()
                .filter(|&total| total > 0)?,
            busy: open("gpu_busy_percent")?,
            vram_used: open("mem_info_vram_used"),
            temperature: sensor("temp1_input"), // at the edge of the chip
            power: sensor("power1_average"),
            name: card_name(device, pci_ids),
        })
    }

    fn read(&self) -> Option<Gpu> {
        let number = |file: &Option<Live>| file.as_ref()?.read_number();
        Some(Gpu {
            name: self.name.clone(),
            busy: self.busy.read_number()? as f64,
            vram_used: number(&self.vram_used).unwrap_or(0),
            vram_total: self.vram_total,
            temperature: number(&self.temperature).map(|millidegrees| millidegrees as f64 / 1e3),
            power: number(&self.power).map(|microwatts| microwatts as f64 / 1e6),
        })
    }
}

/// The marketing name from the PCI ID list, e.g. "Radeon RX 9050 / 9060 XT".
fn card_name(device: &Path, pci_ids: &Path) -> String {
    let id = |name| fs::read_to_string(device.join(name)).unwrap_or_default();
    let (vendor, device) = (id("vendor"), id("device"));
    find_name(vendor.trim(), device.trim(), pci_ids).unwrap_or_else(|| {
        match vendor.trim() {
            AMD => "AMD GPU",
            NVIDIA => "NVIDIA GPU",
            _ => "GPU",
        }
        .to_owned()
    })
}

fn find_name(vendor: &str, device: &str, pci_ids: &Path) -> Option<String> {
    // "1002  Advanced Micro Devices", with its devices below: "<tab>7590  Navi 44 [Radeon ...]"
    let vendor = format!("{} ", vendor.strip_prefix("0x")?);
    let device = format!("\t{} ", device.strip_prefix("0x")?);
    let mut in_vendor = false;
    for line in BufReader::new(File::open(pci_ids).ok()?).split(b'\n') {
        let line = line.ok()?;
        if in_vendor && line.starts_with(device.as_bytes()) {
            let name = String::from_utf8_lossy(&line[device.len()..])
                .trim()
                .to_owned();
            let brackets = name
                .split_once('[')
                .and_then(|(_, rest)| rest.rsplit_once(']'));
            return Some(match brackets {
                Some((inside, _)) if !inside.is_empty() => inside.to_owned(),
                _ => name,
            });
        }
        // Comments and blank lines are inside the lists of devices too.
        if !matches!(line.first(), None | Some(b'\t' | b'#')) {
            in_vendor = line.starts_with(vendor.as_bytes());
        }
    }
    None
}

#[cfg(test)]
mod tests;

//! An NVIDIA card. Its driver has no files with figures, but it comes with nvidia-smi, which can stay
//! and print a line every few seconds.
//!
//! limitation: that is one more process while the window is in view. NVIDIA's library would do without,
//! but needs `unsafe` code or another crate.

use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::fs::{OFlags, fcntl_setfl};

use super::Gpu;

/// `parse()` expects this order. The name is last because only that may have commas in it.
const FIGURES: &str =
    "--query-gpu=utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw,name";
/// Below this many percent a card has nothing to do.
const IDLE: f64 = 5.0;
/// So often in a row before it's left alone.
const IDLE_ROUNDS: u32 = 3;
/// And for so long. Without anybody asking it falls asleep within seconds, unless a program uses it.
const REST: Duration = Duration::from_secs(30);
/// Before asking again when that didn't work.
const RETRY: Duration = Duration::from_secs(60);

pub struct Nvidia {
    program: PathBuf,
    /// Where the card sits: 0000:01:00.0.
    address: String,
    /// Laptops switch their second card off while nobody uses it. Asking it is using it too.
    may_sleep: bool,
    helper: Option<Helper>,
    /// None when nvidia-smi can't tell.
    last: Option<Gpu>,
    idle_rounds: u32,
    rests_until: Option<Instant>,
}

/// The running nvidia-smi.
struct Helper {
    child: Child,
    lines: ChildStdout,
    every: Duration,
    text: Vec<u8>,
}

impl Nvidia {
    pub fn new(program: PathBuf, address: String, may_sleep: bool, name: String) -> Self {
        Self {
            program,
            address,
            may_sleep,
            helper: None,
            // All that is known until the first line is there, half a second later.
            last: Some(Gpu {
                name,
                busy: 0.0,
                vram_used: 0,
                vram_total: 0,
                temperature: None,
                power: None,
            }),
            idle_rounds: 0,
            rests_until: None,
        }
    }

    /// Bytes. As much as there can be as long as nobody has told, so that this card is asked first.
    pub fn vram_total(&self) -> u64 {
        match &self.last {
            Some(gpu) if gpu.vram_total > 0 => gpu.vram_total,
            None if self.rests() => 0,
            _ => u64::MAX,
        }
    }

    fn rests(&self) -> bool {
        self.rests_until.is_some_and(|until| Instant::now() < until)
    }

    /// The newest figures. `every`: how long until the next call.
    pub fn read(&mut self, every: Duration) -> Option<Gpu> {
        if self
            .helper
            .as_ref()
            .is_some_and(|helper| helper.every != every)
        {
            self.stop();
        }
        if self.helper.is_none() && !self.rests() {
            self.helper = Helper::start(self, every);
            if self.helper.is_none() {
                self.give_up(); // there is no nvidia-smi
            }
        }
        match self.helper.as_mut().map(Helper::newest_line) {
            Some(Ok(Some(line))) => match parse(&line) {
                Some(gpu) => self.keep(gpu),
                None => self.give_up(),
            },
            Some(Err(_)) => self.give_up(), // it has ended
            Some(Ok(None)) | None => {}
        }
        self.last.clone()
    }

    pub fn stop(&mut self) {
        self.helper = None;
        self.idle_rounds = 0;
    }

    fn keep(&mut self, gpu: Gpu) {
        self.idle_rounds = if gpu.busy < IDLE {
            self.idle_rounds + 1
        } else {
            0
        };
        self.last = Some(gpu);
        if self.may_sleep && self.idle_rounds >= IDLE_ROUNDS {
            self.rest(REST);
        }
    }

    fn give_up(&mut self) {
        self.last = None;
        self.rest(RETRY);
    }

    fn rest(&mut self, time: Duration) {
        self.stop();
        self.rests_until = Some(Instant::now() + time);
    }
}

impl Helper {
    fn start(card: &Nvidia, every: Duration) -> Option<Self> {
        let mut child = Command::new(&card.program)
            .arg(format!("--id={}", card.address))
            .args([FIGURES, "--format=csv,noheader,nounits"])
            .arg(format!("--loop={}", every.as_secs().max(1)))
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let lines = child.stdout.take()?;
        let helper = Self {
            child,
            lines,
            every,
            text: Vec::new(),
        };
        fcntl_setfl(&helper.lines, OFlags::NONBLOCK).ok()?; // whoever asks never waits for it
        Some(helper)
    }

    /// None if nothing came since the last time. An error once it has ended.
    fn newest_line(&mut self) -> Result<Option<String>, ErrorKind> {
        loop {
            let mut room = [0; 1024];
            match self.lines.read(&mut room) {
                Ok(0) => return Err(ErrorKind::BrokenPipe),
                Ok(length) => self.text.extend_from_slice(&room[..length]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) => return Err(error.kind()),
            }
        }
        let Some(end) = self.text.iter().rposition(|&byte| byte == b'\n') else {
            return Ok(None);
        };
        let rest = self.text.split_off(end + 1);
        let lines = String::from_utf8_lossy(&self.text);
        let newest = lines.lines().next_back().map(str::to_owned);
        self.text = rest;
        Ok(newest)
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // If this program ends without coming here, the helper ends when it prints its next line.
        let _ = self.child.kill(); // an error means that it has ended already
        let _ = self.child.wait();
    }
}

/// "12, 1234, 8192, 45, 35.20, NVIDIA GeForce RTX 3070". What a card can't tell is "[N/A]".
fn parse(line: &str) -> Option<Gpu> {
    let figures: Vec<&str> = line.splitn(6, ',').map(str::trim).collect();
    let [busy, used, total, temperature, power, name] = figures[..] else {
        return None;
    };
    let mib = |text: &str| text.parse::<u64>().ok().map(|mib| mib << 20);
    Some(Gpu {
        name: name.strip_prefix("NVIDIA ").unwrap_or(name).to_owned(),
        busy: busy.parse().ok()?,
        vram_used: mib(used).unwrap_or(0),
        vram_total: mib(total).filter(|&total| total > 0)?,
        temperature: temperature.parse().ok(),
        power: power.parse().ok(),
    })
}

#[cfg(test)]
pub mod tests;

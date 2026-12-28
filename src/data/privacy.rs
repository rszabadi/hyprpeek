//! Privacy signals: who is capturing audio or video, and who is talking to the network.

mod devices;
pub mod network;
mod pipewire;

use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;

use devices::{capture_devices_idle, describe, device_users};
pub use pipewire::Watcher;

/// A recording starts in several steps. This also limits how much work a busy program can cause.
pub const SETTLE: Duration = Duration::from_millis(50);

/// What someone is capturing, the most sensitive one first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Camera,
    Screen,
    Microphone,
    DesktopAudio,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Screen => "screen",
            Self::Microphone => "microphone",
            Self::DesktopAudio => "desktop audio",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaUse {
    pub kind: Kind,
    /// None when the use cannot be tied to a process.
    pub pid: Option<u32>,
    /// For PipeWire clients: the name the application reports about itself.
    pub app: String,
    /// Which device or stream.
    pub detail: String,
    /// False: connected, but no data is flowing right now.
    pub active: bool,
}

/// Finds out who is capturing. It follows PipeWire as long as it exists.
pub struct MediaSampler {
    pipewire: pipewire::Monitor,
}

/// Everything that is captured, and whether PipeWire could be asked. If not, only the programs
/// that opened a device themselves are known.
#[derive(Debug, PartialEq)]
pub struct Media {
    pub uses: Vec<MediaUse>,
    pub pipewire: bool,
}

impl MediaSampler {
    /// `env` looks up an environment variable.
    pub fn new(env: impl Fn(&str) -> Option<String>) -> Self {
        Self {
            pipewire: pipewire::Monitor::new(env),
        }
    }

    /// `pids` lists the processes to look at, but only when a device is in use. `name_of` finds
    /// the name of one.
    pub fn read(
        &mut self,
        pids: impl FnOnce() -> io::Result<Vec<u32>>,
        name_of: impl Fn(u32) -> Option<String>,
    ) -> Media {
        let streams = self.pipewire.streams();
        let devices = if capture_devices_idle(Path::new("/")) {
            Vec::new()
        } else {
            device_users(Path::new("/proc"), &pids().unwrap_or_default())
        };
        Media {
            pipewire: streams.is_some(),
            uses: merge_media(streams, devices, name_of, runs_pipewire),
        }
    }

    /// Tells when someone starts or stops recording through PipeWire. It goes on without this one.
    pub fn watcher(&self) -> Watcher {
        self.pipewire.watcher()
    }

    /// Returns as soon as someone starts or stops recording through PipeWire, or after this time.
    pub fn wait(&self, time: Duration) {
        self.pipewire.wait(time);
    }
}

/// PipeWire's streams plus the programs that opened a device directly.
fn merge_media(
    streams: Option<Vec<MediaUse>>,
    devices: Vec<(u32, String)>,
    name_of: impl Fn(u32) -> Option<String>,
    runs_pipewire: impl Fn(u32) -> bool,
) -> Vec<MediaUse> {
    let pipewire = streams.is_some();
    let mut uses = streams.unwrap_or_default();
    for stream in &mut uses {
        // An unknown pid would only mislabel the row.
        stream.pid = stream.pid.filter(|&pid| name_of(pid).is_some());
    }
    for (pid, device) in devices {
        // PipeWire holds the device for its clients, and those are already in `streams`.
        if pipewire && runs_pipewire(pid) {
            continue;
        }
        let app = name_of(pid).unwrap_or_else(|| format!("pid {pid}"));
        let is_camera = device.starts_with("/dev/video");
        uses.push(MediaUse {
            kind: if is_camera {
                Kind::Camera
            } else {
                Kind::Microphone
            },
            pid: Some(pid),
            app,
            detail: format!("holds {} open", describe(&device)),
            active: true,
        });
    }
    uses
}

/// Whether a process is the real PipeWire. Its name doesn't say so: every program can choose its own.
fn runs_pipewire(pid: u32) -> bool {
    let process = Path::new("/proc").join(pid.to_string());
    let exe = process.join("exe");
    let owner = |path: &Path| path.metadata().map(|file| file.uid());
    match (exe.read_link(), owner(&exe), owner(&process)) {
        (Ok(path), Ok(owner), Ok(user)) => is_pipewire(&path, owner, user),
        _ => false,
    }
}

/// `owner` has the program file and `user` runs it. One's own file could be anything.
///
/// limitation: PipeWire built into a home folder counts as one more program that uses the camera.
fn is_pipewire(program: &Path, owner: u32, user: u32) -> bool {
    let name = program.file_name().unwrap_or_default();
    // After an update, the one that still runs is called "pipewire (deleted)".
    owner != user
        && ["pipewire", "pipewire (deleted)"]
            .iter()
            .any(|real| name == *real)
}

#[cfg(test)]
mod tests;

//! Who has a camera or a sound input open, without PipeWire in between.

use std::fs;
use std::io;
use std::mem::MaybeUninit;
use std::path::Path;

use rustix::fs::readlinkat_raw;

use super::super::files::{each_name, open_folder};

/// The driver of USB webcams. Whoever has a camera open counts as a user of its driver, but that
/// was only checked for this one.
const WEBCAMS: &str = "uvcvideo";

/// Whether the kernel can rule out that anyone has a camera or a sound input open.
///
/// A few small files instead of everything that every process has open. False only means "can't
/// tell, look closer".
pub fn capture_devices_idle(root: &Path) -> bool {
    cameras_idle(root) && sound_inputs_idle(root)
}

fn cameras_idle(root: &Path) -> bool {
    let folder = root.join("sys/class/video4linux");
    let mut cameras = names_in(&folder);
    cameras.retain(|name| name.starts_with("video"));
    let is_webcam = |name: &String| {
        let driver = fs::read_link(folder.join(name).join("device/driver/module"));
        driver.is_ok_and(|driver| driver.ends_with(WEBCAMS))
    };
    let users = || fs::read_to_string(root.join("sys/module").join(WEBCAMS).join("refcnt"));
    cameras.is_empty()
        || (cameras.iter().all(is_webcam) && users().is_ok_and(|count| count.trim() == "0"))
}

fn sound_inputs_idle(root: &Path) -> bool {
    names_in(&root.join("dev/snd")).iter().all(|name| {
        let Some((card, device)) = parse_sound_input(name) else {
            return true; // speakers and the like
        };
        let folder = root.join(format!("proc/asound/card{card}/pcm{device}c"));
        let mut streams = names_in(&folder);
        streams.retain(|name| name.starts_with("sub"));
        let is_closed = |name: &String| {
            let status = fs::read_to_string(folder.join(name).join("status"));
            status.is_ok_and(|status| status.trim() == "closed")
        };
        !streams.is_empty() && streams.iter().all(is_closed)
    })
}

/// The names in a folder, none when it doesn't exist.
fn names_in(folder: &Path) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(folder) = open_folder(folder) {
        let _ = each_name(folder, |name| {
            names.push(name.to_string_lossy().into_owned())
        });
    }
    names
}

/// The card and the device in the name of a sound input: "pcmC1D0c". Outputs end in a "p".
fn parse_sound_input(name: &str) -> Option<(u32, u32)> {
    let (card, device) = name
        .strip_prefix("pcmC")?
        .strip_suffix('c')?
        .split_once('D')?;
    Some((card.parse().ok()?, device.parse().ok()?))
}

fn is_capture_device(path: &str) -> bool {
    let Some(name) = path.strip_prefix("/dev/") else {
        return false;
    };
    match name.strip_prefix("snd/") {
        Some(name) => parse_sound_input(name).is_some(),
        None => name
            .strip_prefix("video")
            .is_some_and(|number| number.parse::<u32>().is_ok()),
    }
}

/// (pid, device) for every capture device that one of these processes has open.
pub fn device_users(proc: &Path, pids: &[u32]) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    for &pid in pids {
        each_open_file(proc, pid, |file| {
            let path = str::from_utf8(file).unwrap_or_default();
            if is_capture_device(path) {
                found.push((pid, path.to_owned()));
            }
        });
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// Calls `visit` with what every open file of a process is, such as "/dev/null" or "socket:[4711]".
///
/// Without root this only sees your own processes: the folders of other users are unreadable.
pub fn each_open_file(proc: &Path, pid: u32, mut visit: impl FnMut(&[u8])) {
    let Ok(folder) = open_folder(proc.join(format!("{pid}/fd"))) else {
        return; // not our process, or it just exited
    };
    let mut room = [MaybeUninit::uninit(); 64];
    let _: io::Result<()> = each_name(&folder, |name| {
        if name.to_bytes().starts_with(b".") {
            return;
        }
        // An error means that it was closed while we were looking. Without any room left the text
        // may be cut, but nothing that we look for is that long.
        if let Ok((file, [_, ..])) = readlinkat_raw(&folder, name, &mut room) {
            visit(file);
        }
    });
}

/// Adds the kernel's name for a camera, e.g. "/dev/video0 (Integrated Camera)".
pub fn describe(device: &str) -> String {
    let name = device.strip_prefix("/dev/").unwrap_or(device);
    match fs::read_to_string(format!("/sys/class/video4linux/{name}/name")) {
        Ok(name) => format!("{device} ({})", name.trim()),
        Err(_) => device.to_owned(),
    }
}

#[cfg(test)]
mod tests;

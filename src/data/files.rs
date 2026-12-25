//! The kernel's own files in /proc and /sys.

use std::ffi::CStr;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::path::Path;

use rustix::fs::{CWD, Mode, OFlags, RawDir, openat};

/// How much of a file with a line per thing the kernel hands out at once.
const PIECE: usize = 4096;

/// A file that stays open from one sample to the next. The kernel writes its text anew for every
/// read, and opening and closing it would take longer than that.
#[derive(Debug)]
pub struct Live(File);

impl Live {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        File::open(path).map(Self)
    }

    /// What it says now, as far as it fits into `room`.
    ///
    /// Not for files with a line per thing, like /proc/net/dev: this only gets their first piece.
    pub fn read<'a>(&self, room: &'a mut [u8]) -> io::Result<&'a mut [u8]> {
        let length = self.0.read_at(room, 0)?;
        Ok(&mut room[..length])
    }

    /// All of it, however long it is. `room` grows as needed.
    pub fn read_all<'a>(&self, room: &'a mut Vec<u8>) -> io::Result<&'a [u8]> {
        let mut length = 0;
        loop {
            if room.len() < length + PIECE {
                room.resize(length + PIECE, 0);
            }
            match self.0.read_at(&mut room[length..], length as u64)? {
                0 => return Ok(&room[..length]),
                more => length += more,
            }
        }
    }

    /// The number it starts with, for files that hold just one.
    pub fn read_number(&self) -> Option<u64> {
        let mut room = [0; 64];
        let text = str::from_utf8(self.read(&mut room).ok()?).ok()?;
        text.split_whitespace().next()?.parse().ok()
    }
}

pub fn open_folder(path: impl AsRef<Path>) -> io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    Ok(openat(CWD, path.as_ref(), flags, Mode::empty())?)
}

/// Calls `visit` with every name in a folder. For the folders with hundreds of entries that are
/// read all the time: `fs::read_dir` takes some memory for each one, and a quarter longer.
pub fn each_name(folder: impl AsFd, mut visit: impl FnMut(&CStr)) -> io::Result<()> {
    let mut room = Vec::with_capacity(32 * 1024);
    let mut entries = RawDir::new(folder, room.spare_capacity_mut());
    while let Some(entry) = entries.next() {
        visit(entry?.file_name());
    }
    Ok(())
}

/// The process folders in /proc.
pub fn list_pids() -> io::Result<Vec<u32>> {
    let mut pids = Vec::new();
    each_name(open_folder("/proc")?, |name| {
        pids.extend(name.to_str().ok().and_then(|name| name.parse::<u32>().ok()));
    })?;
    Ok(pids)
}

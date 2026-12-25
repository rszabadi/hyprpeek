//! What the tests of several modules need.

use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

/// A program that is ended with the test, even when the test fails.
pub struct Running(pub Child);

impl Running {
    pub fn start(program: &str, arguments: &[&str]) -> Self {
        // Its input stays open until it is dropped, so `read` in a shell waits as long as needed.
        let mut command = Command::new(program);
        Self::spawn(command.args(arguments).stdin(Stdio::piped()))
    }

    pub fn spawn(command: &mut Command) -> Self {
        let child = Self(command.spawn().unwrap());
        // The kernel lets us go on a moment before the program takes over its process. Until then
        // that looks like this one. If it has ended already, it has no program any more.
        let folder = PathBuf::from(format!("/proc/{}", child.pid()));
        let program = command.get_program().as_bytes();
        let has_started = || {
            let cmdline = fs::read(folder.join("cmdline")).unwrap_or_default();
            cmdline.starts_with(program) || folder.join("exe").read_link().is_err()
        };
        while !has_started() {
            thread::yield_now();
        }
        child
    }

    pub fn pid(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill(); // an error means that it has exited already
        let _ = self.0.wait();
    }
}

/// A folder of our own that goes away with the test.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("hyprpeek-{}-{number}", process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Makes a file, and the folders it is in.
    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    /// Makes a link, and the folders it is in.
    pub fn link(&self, name: &str, target: impl AsRef<Path>) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(target, &path).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A fixed time to wait is too short on a computer with a lot to do, and too long on all others.
pub fn wait_for<T>(mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "it never came");
        thread::sleep(Duration::from_millis(5));
    }
}

pub fn keep_busy(time: Duration) {
    let start = Instant::now();
    while start.elapsed() < time {}
}

/// Shaped like the JSON template in Hyprland 0.57 (src/ipc/s1/Commands.cpp).
pub const CLIENTS: &str = include_str!("../../tests/fixtures/hyprctl-clients.json");

/// A socket that answers like a desktop, and remembers what it was asked.
pub struct Server {
    pub socket: PathBuf,
    asked: Arc<Mutex<Vec<String>>>,
    _folder: Folder,
}

impl Server {
    /// `answer` deals with one connection and returns what it was asked.
    pub fn start(mut answer: impl FnMut(&mut UnixStream) -> String + Send + 'static) -> Self {
        let folder = Folder::new();
        let socket = folder.path("socket");
        let listener = UnixListener::bind(&socket).unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let remember = Arc::clone(&asked);
        // It waits for the next connection until the tests are over.
        thread::spawn(move || {
            for connection in listener.incoming() {
                let mut connection = connection.unwrap();
                let mut asked = remember.lock().unwrap(); // whoever has the answer can look here
                asked.push(answer(&mut connection));
            }
        });
        Self {
            socket,
            asked,
            _folder: folder,
        }
    }

    /// Waits until a connection that is still open has been dealt with.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

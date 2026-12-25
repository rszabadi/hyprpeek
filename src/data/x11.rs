//! Windows on any X11 desktop, through the hints every modern window manager keeps (EWMH).
//!
//! X11 has no "list the windows" command. Instead every window carries small named values,
//! "properties", that any program may read: the app writes its title and pid on its own window,
//! the window manager writes the list of windows on the "root" window (the one behind all others).
//! To act on a window you send the root window a message and the window manager does the work.
//!
//! This speaks the X protocol itself. It takes six kinds of requests, and a library for all of X11
//! would be bigger than the rest of the program.
//! <https://www.x.org/releases/X11R7.7/doc/xproto/x11protocol.html>

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufReader, Error, Read, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use rustix::process::getuid;

use super::processes::real_user;
use super::windows::Window;

const ALL_WORKSPACES: &str = "All workspaces";
const ON_ALL_DESKTOPS: u32 = 0xFFFF_FFFF; // what _NET_WM_DESKTOP says for a sticky window
const PATIENCE: Duration = Duration::from_secs(2);

// --- parsing: no X server needed ---------------------------------------------------

/// A property as the X server sends it.
#[derive(Debug, Clone, PartialEq)]
enum Property {
    Missing,
    Text(Vec<u8>),
    Numbers(Vec<u32>),
}

impl Property {
    fn numbers(&self) -> &[u32] {
        match self {
            Self::Numbers(numbers) => numbers,
            _ => &[],
        }
    }

    /// X11 packs several strings into one property, each ended by a zero byte.
    fn texts(&self) -> Vec<String> {
        let Self::Text(text) = self else {
            return Vec::new();
        };
        let parts = text.split(|&byte| byte == 0);
        parts
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect()
    }
}

/// What we ask of every window. Apps write these themselves, so anything may be missing or have
/// the wrong type.
#[derive(Debug, Clone)]
struct Properties {
    kind: Property,
    class: Property,
    title: Property,
    desktop: Property,
    pid: Property,
}

/// One window from its raw properties, or None for desktop backgrounds and panels.
///
/// `not_apps` holds the window types to skip, as the numbers the X server uses for them.
/// `client_pids` is what the X server knows itself: window id -> pid. None when it can't tell.
fn parse_window(
    id: u32,
    properties: &Properties,
    desktop_names: &[String],
    not_apps: &[u32],
    client_pids: Option<&HashMap<u32, u32>>,
    mut is_own_process: impl FnMut(u32) -> bool,
) -> Option<Window> {
    let kinds = properties.kind.numbers();
    if kinds.iter().any(|kind| not_apps.contains(kind)) {
        return None;
    }
    let pid = match client_pids {
        // A window missing here belongs to a program on another computer: its own claim is a pid over there.
        Some(pids) => pids.get(&id),
        // limitation: apps in a sandbox (Flatpak) claim the pid they have inside it, which is some other
        // process out here. The check below drops most of those, but one can match another process of
        // the same user. Only for X servers without XRes 1.2, see client_pids().
        None => properties.pid.numbers().first(),
    };
    let pid = pid.copied().filter(|&pid| pid > 1 && is_own_process(pid));

    // WM_CLASS is (instance, class); a few old programs only set the first.
    let mut classes = properties.class.texts().into_iter().take(2);
    let app_class = classes.rfind(|class| !class.is_empty());
    let desktop = properties.desktop.numbers().first().copied();
    let desktop = desktop.filter(|&desktop| desktop != ON_ALL_DESKTOPS);
    let workspace_id = desktop.map(|desktop| i64::from(desktop) + 1); // X11 counts from 0, people from 1
    let name = desktop.and_then(|desktop| desktop_names.get(desktop as usize));
    let workspace = match (name, workspace_id) {
        (Some(name), _) if !name.is_empty() => name.clone(),
        (_, Some(number)) => number.to_string(),
        (_, None) => ALL_WORKSPACES.into(),
    };
    Some(Window {
        id: id.into(),
        pid,
        app_class: app_class.unwrap_or_default(),
        title: properties
            .title
            .texts()
            .into_iter()
            .next()
            .unwrap_or_default(),
        workspace,
        workspace_id,
    })
}

fn is_own_process(pid: u32) -> bool {
    // Not the owner of /proc/<pid>: that is root for programs that forbid memory dumps (KeePassXC).
    real_user(pid) == Some(getuid().as_raw())
}

/// The number of a display on this computer: 0 for ":0".
///
/// limitation: only the first screen of a display. ":0.1" is a second one with its own window
/// manager, which hardly anyone has.
fn parse_display(name: &str) -> Option<u32> {
    let name = name.strip_prefix(':')?;
    name.strip_suffix(".0").unwrap_or(name).parse().ok()
}

const COOKIE: &[u8] = b"MIT-MAGIC-COOKIE-1";

/// The key that opens a display, from the file that `xauth` keeps. Whoever may read the file may
/// use the display.
fn find_cookie<'a>(mut file: &'a [u8], display: u32, host: &str) -> Option<&'a [u8]> {
    let display = display.to_string();
    let mut found = None;
    while let Some([family, address, number, kind, cookie]) = split_entry(&mut file) {
        let local = matches!(family, [1, 0] | [255, 255]); // this computer, or any
        let fits = local && kind == COOKIE && (number.is_empty() || number == display.as_bytes());
        // Better one for an old name of this computer than none.
        if fits && (found.is_none() || address == host.as_bytes()) {
            found = Some(cookie);
        }
    }
    found
}

/// Takes the next entry off an xauth file: address family, address, display number, kind and key.
fn split_entry<'a>(file: &mut &'a [u8]) -> Option<[&'a [u8]; 5]> {
    let family = file.split_off(..2)?;
    // Each of the others has its length in front of it.
    let mut part = || {
        let length = file.split_off(..2)?;
        file.split_off(..usize::from(u16::from_be_bytes([length[0], length[1]])))
    };
    Some([family, part()?, part()?, part()?, part()?])
}

// --- the protocol ----------------------------------------------------------------------

// Kinds of requests.
const CREATE_WINDOW: u8 = 1;
const DESTROY_WINDOW: u8 = 4;
const INTERN_ATOM: u8 = 16;
const CHANGE_PROPERTY: u8 = 18;
const GET_PROPERTY: u8 = 20;
const SEND_EVENT: u8 = 25;
const GET_INPUT_FOCUS: u8 = 43;
const QUERY_EXTENSION: u8 = 98;
const QUERY_CLIENT_IDS: u8 = 4; // of the X-Resource extension

// Kinds of news.
const PROPERTY_CHANGED: u8 = 28;
const CLIENT_MESSAGE: u8 = 33;
/// How a message reaches the window manager: only it listens for these on the root window.
const FOR_THE_WINDOW_MANAGER: u32 = 1 << 20 | 1 << 19; // substructure redirect and notify
const FROM_A_PAGER: u32 = 2; // "the user asked for this", so it isn't treated as focus stealing
const LOCAL_CLIENT_PID: u32 = 2;
const MAX_LENGTH: u32 = 4096; // 4-byte units per property: 4096 windows, or a 16 KiB title

/// Adds a request to `out`: its kind, the detail that goes in its second byte, and the rest.
fn request(out: &mut Vec<u8>, kind: u8, detail: u8, body: &[u8]) {
    let length = 1 + body.len().div_ceil(4); // in units of 4 bytes, like everything in X11
    out.extend([kind, detail]);
    out.extend((length as u16).to_ne_bytes());
    out.extend(body);
    out.resize(out.len().next_multiple_of(4), 0);
}

/// A request that is about a name.
fn named_request(out: &mut Vec<u8>, kind: u8, name: &str) {
    let length = (name.len() as u16).to_ne_bytes();
    request(out, kind, 0, &[&length, &[0, 0], name.as_bytes()].concat());
}

fn get_property(out: &mut Vec<u8>, window: u32, name: u32) {
    let any_type = 0;
    let body = bytes(&[window, name, any_type, 0, MAX_LENGTH]);
    request(out, GET_PROPERTY, 0, &body);
}

fn bytes(numbers: &[u32]) -> Vec<u8> {
    let bytes = numbers.iter().flat_map(|number| number.to_ne_bytes());
    bytes.collect()
}

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    let bytes = bytes.get(at..at + 2)?;
    Some(u16::from_ne_bytes(bytes.try_into().ok()?))
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at + 4)?;
    Some(u32::from_ne_bytes(bytes.try_into().ok()?))
}

/// (root window, the first id we may give to something, which bits of an id say what program made
/// it), from the X server's greeting.
fn parse_greeting(text: &[u8]) -> Option<(u32, u32, u32)> {
    // After the first 32 bytes come the name of the maker, 8 bytes for each picture format, and
    // the first screen, which starts with its root window.
    let maker = usize::from(short(text, 16)?).next_multiple_of(4);
    let formats = usize::from(*text.get(21)?);
    let root = number(text, 32 + maker + 8 * formats)?;
    Some((root, number(text, 4)?, !number(text, 8)?))
}

/// Program -> pid, from the answer to QUERY_CLIENT_IDS.
fn parse_client_ids(text: &[u8]) -> HashMap<u32, u32> {
    let mut pids = HashMap::new();
    let mut at = 0;
    while let (Some(program), Some(length)) = (number(text, at), number(text, at + 8)) {
        if let Some(pid) = number(text, at + 12).filter(|_| length > 0) {
            pids.insert(program, pid);
        }
        at += 12 + length as usize;
    }
    pids
}

/// The answer to a request, or news: always 32 bytes, and what didn't fit in those.
struct Answer {
    head: [u8; 32],
    rest: Vec<u8>,
}

impl Answer {
    fn property(mut self) -> Property {
        let (format, kind) = (self.head[1], number(&self.head, 8));
        let length = number(&self.head, 16).unwrap_or(0) as usize * usize::from(format) / 8;
        self.rest.truncate(length); // there is padding after it
        let rest = &self.rest;
        match format {
            _ if kind == Some(0) => Property::Missing,
            8 => Property::Text(self.rest),
            32 => Property::Numbers((0..).step_by(4).map_while(|at| number(rest, at)).collect()),
            _ => Property::Missing, // nothing that we ask for has 16 bits
        }
    }
}

/// Requests out, answers in. The answers come in the order of the requests.
struct Wire(BufReader<UnixStream>);

impl Wire {
    /// The connection, and what the X server says about itself.
    fn open(socket: &Path, cookie: &[u8]) -> io::Result<(Self, Vec<u8>)> {
        let stream = UnixStream::connect(socket).or_else(|_| {
            // Some X servers only have the kind of socket that isn't a file.
            let name = socket.as_os_str().as_bytes();
            UnixStream::connect_addr(&SocketAddr::from_abstract_name(name)?)
        })?;
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let mut wire = Self(BufReader::new(stream));

        let byte_order = if cfg!(target_endian = "little") {
            b'l'
        } else {
            b'B'
        };
        let kind = if cookie.is_empty() { &[][..] } else { COOKIE };
        let mut hello = vec![byte_order, 0];
        for number in [11, 0, kind.len() as u16, cookie.len() as u16, 0] {
            hello.extend(number.to_ne_bytes()); // the version is 11.0
        }
        for text in [kind, cookie] {
            hello.extend(text);
            hello.resize(hello.len().next_multiple_of(4), 0);
        }
        wire.send(&hello)?;

        let mut head = [0; 8];
        wire.0.read_exact(&mut head)?;
        let length = short(&head, 6).unwrap_or(0);
        let mut greeting = vec![0; usize::from(length) * 4];
        wire.0.read_exact(&mut greeting)?;
        if head[0] != 1 {
            return Err(Error::other(
                String::from_utf8_lossy(&greeting).into_owned(),
            )); // the reason
        }
        Ok((wire, greeting))
    }

    fn send(&mut self, requests: &[u8]) -> io::Result<()> {
        self.0.get_mut().write_all(requests)
    }

    /// Whatever the X server says next. The first byte tells what it is: 0 for a refused request,
    /// 1 for an answer, and the others are news.
    fn next(&mut self) -> io::Result<Answer> {
        let mut head = [0; 32];
        self.0.read_exact(&mut head)?;
        let length = number(&head, 4).filter(|_| head[0] == 1).unwrap_or(0);
        let mut rest = vec![0; length as usize * 4];
        self.0.read_exact(&mut rest)?;
        Ok(Answer { head, rest })
    }

    /// The answer to the next request. None when the X server refuses it.
    fn answer(&mut self) -> io::Result<Option<Answer>> {
        loop {
            let answer = self.next()?;
            match answer.head[0] {
                0 => return Ok(None),
                1 => return Ok(Some(answer)),
                _ => {} // news for everyone, such as another keyboard layout
            }
        }
    }

    fn property(&mut self) -> io::Result<Option<Property>> {
        Ok(self.answer()?.map(Answer::property))
    }
}

/// Names that the X server keeps as numbers, "atoms". It hands those out, so we ask once.
const ATOMS: [&str; 11] = [
    "_NET_CLIENT_LIST",
    "_NET_DESKTOP_NAMES",
    "_NET_WM_WINDOW_TYPE",
    "WM_CLASS",
    "_NET_WM_NAME",
    "_NET_WM_DESKTOP",
    "_NET_WM_PID",
    "_NET_WM_WINDOW_TYPE_DESKTOP",
    "_NET_WM_WINDOW_TYPE_DOCK",
    "_NET_ACTIVE_WINDOW",
    "_NET_CLOSE_WINDOW",
];

struct Connection {
    wire: Wire,
    root: u32,
    /// An id for a window of our own.
    own_window: u32,
    /// The bits of a window's id that say which program made it.
    program: u32,
    atoms: [u32; ATOMS.len()],
    /// The number of the X-Resource extension. None when the X server doesn't have it.
    resources: Option<u8>,
    /// Whether the pids in the last listing are processes of this user.
    own: HashMap<u32, bool>,
}

impl Connection {
    fn open(socket: &Path, cookie: &[u8]) -> io::Result<Self> {
        let garbled = || Error::other("this is not how an X server answers");
        let (mut wire, greeting) = Wire::open(socket, cookie)?;
        let (root, own_window, program) = parse_greeting(&greeting).ok_or_else(garbled)?;
        let mut requests = Vec::new();
        for name in ATOMS {
            named_request(&mut requests, INTERN_ATOM, name);
        }
        named_request(&mut requests, QUERY_EXTENSION, "X-Resource");
        wire.send(&requests)?;
        let mut atoms = [0; ATOMS.len()];
        for atom in &mut atoms {
            let answer = wire.answer()?.ok_or_else(garbled)?;
            *atom = number(&answer.head, 8).ok_or_else(garbled)?;
        }
        let extension = wire.answer()?.ok_or_else(garbled)?.head;
        Ok(Self {
            wire,
            root,
            own_window,
            program,
            atoms,
            resources: (extension[8] != 0).then_some(extension[9]),
            own: HashMap::new(),
        })
    }

    /// (windows, workspace names). None when no window manager keeps the list.
    fn client_list(&mut self) -> io::Result<Option<(Vec<u32>, Vec<String>)>> {
        let [client_list, desktop_names, ..] = self.atoms;
        let mut requests = Vec::new();
        get_property(&mut requests, self.root, client_list);
        get_property(&mut requests, self.root, desktop_names);
        self.wire.send(&requests)?;
        let (clients, names) = (self.wire.property()?, self.wire.property()?);
        let clients = clients.filter(|clients| *clients != Property::Missing);
        let names = names.map(|names| names.texts()).unwrap_or_default();
        Ok(clients.map(|clients| (clients.numbers().to_vec(), names)))
    }

    /// The current windows, or None when the window manager doesn't say.
    fn list_windows(&mut self) -> io::Result<Option<Vec<Window>>> {
        let Some((clients, desktop_names)) = self.client_list()? else {
            return Ok(None);
        };
        let [
            _,
            _,
            kind,
            class,
            title,
            desktop,
            pid,
            background,
            panel,
            ..,
        ] = self.atoms;
        // Ask for everything before reading the first answer. Waiting for each one takes longer.
        let mut requests = Vec::new();
        if let Some(extension) = self.resources {
            let wanted = clients.iter().flat_map(|&id| [id, LOCAL_CLIENT_PID]);
            let body: Vec<u32> = [clients.len() as u32].into_iter().chain(wanted).collect();
            request(&mut requests, extension, QUERY_CLIENT_IDS, &bytes(&body));
        }
        for &id in &clients {
            for property in [kind, class, title, desktop, pid] {
                get_property(&mut requests, id, property);
            }
        }
        self.wire.send(&requests)?;

        // The process behind each window according to the X server, which sees who is really
        // connected. Programs on another computer (X over TCP) have no pid here and are left out.
        // None when it refuses: X-Resource before version 1.2 can't do this.
        let mut client_pids = None;
        if self.resources.is_some()
            && let Some(answer) = self.wire.answer()?
        {
            let pids = parse_client_ids(&answer.rest);
            let pid = |&id: &u32| Some((id, *pids.get(&(id & self.program))?));
            client_pids = Some(clients.iter().filter_map(pid).collect::<HashMap<_, _>>());
        }

        let mut windows = Vec::with_capacity(clients.len());
        let mut own = HashMap::new();
        for id in clients {
            let mut read = || self.wire.property();
            let (kind, class, title, desktop, pid) = (read()?, read()?, read()?, read()?, read()?);
            let (Some(kind), Some(class), Some(title), Some(desktop), Some(pid)) =
                (kind, class, title, desktop, pid)
            else {
                continue; // it closed while we were reading
            };
            let properties = Properties {
                kind,
                class,
                title,
                desktop,
                pid,
            };
            // This never changes for a process, and finding out takes longer than all the rest.
            let is_own = |pid| {
                let known = self.own.get(&pid).copied();
                *own.entry(pid)
                    .or_insert_with(|| known.unwrap_or_else(|| is_own_process(pid)))
            };
            let not_apps = [background, panel];
            let pids = client_pids.as_ref();
            windows.extend(parse_window(
                id,
                &properties,
                &desktop_names,
                &not_apps,
                pids,
                is_own,
            ));
        }
        self.own = own;
        Ok(Some(windows))
    }

    fn atom(&self, name: &str) -> u32 {
        let known = ATOMS
            .iter()
            .zip(self.atoms)
            .find(|(known, _)| **known == name);
        known.map_or(0, |(_, atom)| atom)
    }

    /// The X server's clock. It only says what time it is in its news, so we need some: about a
    /// window of our own that nobody ever sees.
    fn time(&mut self) -> io::Result<u32> {
        let (window, name) = (self.own_window, self.atom("_NET_WM_NAME"));
        let (one_by_one, only_events, property_changes) = (1 << 16 | 1, 1 << 11, 1 << 22);
        let body = [
            window,
            self.root,
            0,
            one_by_one,
            0,
            0,
            only_events,
            property_changes,
        ];
        let mut requests = Vec::new();
        request(&mut requests, CREATE_WINDOW, 0, &bytes(&body));
        let nothing = [
            &bytes(&[window, name, name])[..],
            &[8, 0, 0, 0],
            &bytes(&[0]),
        ];
        request(&mut requests, CHANGE_PROPERTY, 0, &nothing.concat());
        request(&mut requests, DESTROY_WINDOW, 0, &bytes(&[window]));
        self.wire.send(&requests)?;
        loop {
            let news = self.wire.next()?.head;
            match (news[0], number(&news, 12)) {
                (0, _) => return Err(Error::other("the X server doesn't tell the time")),
                (PROPERTY_CHANGED, Some(time)) => return Ok(time),
                _ => {}
            }
        }
    }

    /// Send the window manager a message about a window. False if the window is gone.
    ///
    /// `data` gets the time. A request without one can look older than what the user did last, and
    /// then the window only blinks in the taskbar (seen on Cinnamon).
    fn tell_window_manager(
        &mut self,
        message: &str,
        id: u32,
        data: impl FnOnce(u32) -> [u32; 2],
    ) -> io::Result<bool> {
        // It ignores messages about unknown windows without a word, so look first.
        let clients = self.client_list()?;
        if !clients.is_some_and(|(clients, _)| clients.contains(&id)) {
            return Ok(false);
        }
        let (message, data) = (self.atom(message), data(self.time()?));
        let event = [
            &bytes(&[self.root, FOR_THE_WINDOW_MANAGER])[..],
            &[CLIENT_MESSAGE, 32, 0, 0], // with data in units of 32 bits
            &bytes(&[id, message, data[0], data[1], 0, 0, 0]),
        ];
        let mut requests = Vec::new();
        request(&mut requests, SEND_EVENT, 0, &event.concat());
        // Sending has no answer. This has one, and once it is here the message has arrived too.
        request(&mut requests, GET_INPUT_FOCUS, 0, &[]);
        self.wire.send(&requests)?;
        while self.wire.answer()?.is_none() {} // refused: that was about the message
        Ok(true)
    }
}

/// The X server of a display.
pub struct Server {
    socket: PathBuf,
    display: u32,
    cookies: PathBuf,
    /// Kept open: connecting takes longer than a whole listing. Behind a lock, because samples
    /// are taken on another thread than the clicks on "go to window".
    connection: Mutex<Option<Connection>>,
}

impl Server {
    /// `display` as in $DISPLAY, `cookies` is the file in $XAUTHORITY. None for a display of
    /// another computer (ssh -X): that would list the windows over there.
    pub fn new(display: &str, cookies: PathBuf) -> Option<Self> {
        let display = parse_display(display)?;
        Some(Self {
            socket: format!("/tmp/.X11-unix/X{display}").into(),
            display,
            cookies,
            connection: Mutex::new(None),
        })
    }

    /// The result of `question`, or None when the X server can't be asked.
    fn ask<T>(&self, question: impl FnOnce(&mut Connection) -> io::Result<T>) -> Option<T> {
        let mut connection = self
            .connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut open = match connection.take() {
            Some(open) => open,
            None => {
                let file = fs::read(&self.cookies).unwrap_or_default(); // some work without one
                let host = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
                let cookie = find_cookie(&file, self.display, host.trim()).unwrap_or_default();
                Connection::open(&self.socket, cookie).ok()?
            }
        };
        let result = question(&mut open).ok()?; // after an error the next call starts afresh
        *connection = Some(open);
        Some(result)
    }

    /// The current windows, or None when the X server or the window manager doesn't say.
    pub fn list_windows(&self) -> Option<Vec<Window>> {
        self.ask(Connection::list_windows)?
    }

    /// Switch to the window's workspace and focus it.
    pub fn focus_window(&self, id: u64) -> bool {
        self.tell_window_manager("_NET_ACTIVE_WINDOW", id, |time| [FROM_A_PAGER, time])
    }

    /// Ask a window to close, like its close button would. The app may ask to save first.
    pub fn close_window(&self, id: u64) -> bool {
        self.tell_window_manager("_NET_CLOSE_WINDOW", id, |time| [time, FROM_A_PAGER])
    }

    fn tell_window_manager(
        &self,
        message: &str,
        id: u64,
        data: impl FnOnce(u32) -> [u32; 2],
    ) -> bool {
        let Ok(id) = u32::try_from(id) else {
            return false;
        };
        let told = self.ask(|connection| connection.tell_window_manager(message, id, data));
        told.unwrap_or(false)
    }
}

#[cfg(test)]
mod tests;

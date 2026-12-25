//! Who records through PipeWire, the server for sound and video.
//!
//! This talks to it directly. `pw-dump --monitor` says the same, but it takes 15 ms to start and
//! 6 MiB of memory to stay.

mod protocol;

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use super::{Kind, MediaUse, SETTLE};
use protocol::Value::{Number, Struct, Text};
use protocol::{Properties, Values, Wire};

/// How long the first answer may take.
const PATIENCE: Duration = Duration::from_secs(3);

/// What we need of PipeWire's objects.
#[derive(Debug, PartialEq)]
enum Object {
    /// Anything that sound or video flows out of or into.
    Node(Node),
    /// A program that is connected to PipeWire.
    Client(Client),
    /// What flows from one node to another. A recording has one for each channel.
    Link {
        source: i64,
        consumer: i64,
        active: bool,
    },
}

#[derive(Debug, Default, PartialEq)]
struct Node {
    /// What someone captures who reads from it. None for anything but a source.
    gives: Option<Kind>,
    /// Whether it is the recording stream of a program. The others are devices.
    records_sound: bool,
    client: Option<i64>,
    app: Option<String>,
    name: Option<String>,
    description: Option<String>,
    reported_pid: Option<u32>,
}

#[derive(Debug, Default, PartialEq)]
struct Client {
    app: Option<String>,
    reported_pid: Option<u32>,
    /// Set by PipeWire itself, so it can be trusted.
    peer_pid: Option<u32>,
    /// It speaks PulseAudio's protocol, through another process.
    is_pulse: bool,
    /// It comes through a desktop portal, which is another process too.
    is_portal: bool,
    is_flatpak: bool,
}

impl Node {
    fn new(props: &Properties) -> Self {
        Self {
            gives: what_it_gives(props),
            records_sound: text(props, "media.class") == "Stream/Input/Audio",
            client: text(props, "client.id").parse().ok(),
            app: name(props, "application.name"),
            name: name(props, "node.name"),
            description: name(props, "node.description"),
            reported_pid: pid(props, "application.process.id"),
        }
    }
}

impl Client {
    fn new(props: &Properties) -> Self {
        Self {
            app: name(props, "application.name"),
            reported_pid: pid(props, "application.process.id"),
            peer_pid: pid(props, "pipewire.sec.pid"),
            is_pulse: text(props, "client.api") == "pipewire-pulse",
            is_portal: text(props, "pipewire.access") == "portal",
            is_flatpak: text(props, "pipewire.access") == "flatpak",
        }
    }
}

/// Empty when it isn't there.
fn text<'a>(props: &'a Properties, key: &str) -> &'a str {
    props.get(key).map_or("", |text| text)
}

fn name(props: &Properties, key: &str) -> Option<String> {
    Some(text(props, key).to_owned()).filter(|name| !name.is_empty())
}

fn pid(props: &Properties, key: &str) -> Option<u32> {
    text(props, key).parse().ok().filter(|&pid| pid > 0)
}

fn what_it_gives(props: &Properties) -> Option<Kind> {
    let class = text(props, "media.class");
    if class.starts_with("Audio/Source") || class.starts_with("Audio/Duplex") {
        return Some(Kind::Microphone);
    }
    if class.starts_with("Audio/Sink") {
        return Some(Kind::DesktopAudio); // what the speakers play
    }
    // Hyprland and sway offer the screen like a device, GNOME and KDE as the stream of a program.
    if class.starts_with("Video/Source") || class == "Stream/Output/Video" {
        // A video source that isn't a camera device is a screen share in practice.
        let is_camera = text(props, "media.role") == "Camera"
            || ["v4l2", "libcamera"].contains(&text(props, "device.api"));
        return Some(if is_camera {
            Kind::Camera
        } else {
            Kind::Screen
        });
    }
    None
}

/// Who records: one use for every program and source, however many channels it has.
fn capture_streams(objects: &BTreeMap<i64, Object>) -> Vec<MediaUse> {
    let node = |id: &i64| match objects.get(id) {
        Some(Object::Node(node)) => Some(node),
        _ => None,
    };
    let nobody = Client::default();
    let mut uses: BTreeMap<(i64, i64), MediaUse> = BTreeMap::new();
    for object in objects.values() {
        let Object::Link {
            source: from,
            consumer: to,
            active,
        } = object
        else {
            continue;
        };
        let (Some(source), Some(consumer)) = (node(from), node(to)) else {
            continue;
        };
        let Some(kind) = source.gives else {
            continue;
        };
        // Speakers that feed another device are only a detour of the sound. Screen recorders and
        // visualisers do record it.
        if kind == Kind::DesktopAudio && !consumer.records_sound {
            continue;
        }
        if let Some(known) = uses.get_mut(&(*to, *from)) {
            known.active |= active;
            continue;
        }
        let client = match consumer.client.and_then(|id| objects.get(&id)) {
            Some(Object::Client(client)) => client,
            _ => &nobody,
        };
        let app = [&consumer.app, &client.app, &consumer.name]
            .into_iter()
            .flatten()
            .next();
        let detail = source.description.as_ref().or(source.name.as_ref());
        let media_use = MediaUse {
            kind,
            pid: owner(consumer, client),
            app: app.cloned().unwrap_or_else(|| "?".into()),
            detail: detail.cloned().unwrap_or_default(),
            active: *active,
        };
        uses.insert((*to, *from), media_use);
    }
    uses.into_values().collect()
}

/// The pid behind a stream.
///
/// PulseAudio and portal clients go through another process, so for those we need the pid that the
/// app reports. Flatpak apps report the one they have in their sandbox, which is useless out here.
fn owner(node: &Node, client: &Client) -> Option<u32> {
    if client.is_pulse && client.is_flatpak {
        return None;
    }
    let reported = node.reported_pid.or(client.reported_pid);
    if client.is_pulse || client.is_portal {
        reported.or(client.peer_pid)
    } else {
        client.peer_pid.or(reported)
    }
}

// --- following it ----------------------------------------------------------------------

// Who a message is for, or from. The first two always have these numbers, all others get theirs
// from us.
const CORE: i64 = 0;
const CLIENT: i64 = 1;
const REGISTRY: i64 = 2; // the list of everything there is

// What we ask for: of the core, of the client that we are, and of the registry.
const HELLO: u32 = 1;
const SYNC: u32 = 2;
const PONG: u32 = 3;
const GET_REGISTRY: u32 = 5;
const UPDATE_PROPERTIES: u32 = 2;
const BIND: u32 = 1;

// What we are told: by the core, by the registry, and by any object.
const DONE: u32 = 1;
const PING: u32 = 2;
const REMOVE_ID: u32 = 4;
const GLOBAL: u32 = 0;
const GLOBAL_REMOVE: u32 = 1;
const INFO: u32 = 0;

// What we wait for. The answer to SYNC comes when everything before it has been dealt with.
const LIST: i64 = 1;
const DETAILS: i64 = 2;

/// Of the protocol, and of the three types of objects.
const VERSION: i64 = 3;
const NODE: &str = "PipeWire:Interface:Node";
const CLIENT_TYPE: &str = "PipeWire:Interface:Client";
const LINK: &str = "PipeWire:Interface:Link";
const ACTIVE: i64 = 4; // the state of a link

/// What a message with news about an object says. None when it's about something we don't need.
fn parse_info(object_type: &str, values: &mut Values) -> Option<Object> {
    let [_id] = values.numbers()?;
    match object_type {
        NODE => {
            let [_inputs, _outputs, changed] = values.numbers()?;
            let [_used_inputs, _used_outputs, _state] = values.numbers()?;
            let _error = values.text()?;
            let props = values.properties()?;
            (changed & 1 << 3 != 0).then(|| Object::Node(Node::new(&props)))
        }
        CLIENT_TYPE => {
            let [changed] = values.numbers()?;
            let props = values.properties()?;
            (changed & 1 != 0).then(|| Object::Client(Client::new(&props)))
        }
        LINK => {
            let [source, _output, consumer, _input] = values.numbers()?;
            let [changed, state] = values.numbers()?;
            (changed & 1 != 0).then_some(Object::Link {
                source,
                consumer,
                active: state == ACTIVE,
            })
        }
        _ => None,
    }
}

/// The objects that PipeWire tells us about.
#[derive(Default)]
struct Watched {
    /// Our number for an object -> its own, and its type.
    objects: HashMap<i64, (i64, &'static str)>,
    /// Numbers of ours that were in use before.
    free: Vec<i64>,
}

impl Watched {
    /// Returns our number: the lowest that was never used, or a free one. PipeWire insists on it.
    fn add(&mut self, id: i64, object_type: &'static str) -> i64 {
        let next = REGISTRY + 1 + self.objects.len() as i64;
        let number = self.free.pop().unwrap_or(next);
        self.objects.insert(number, (id, object_type));
        number
    }

    fn remove(&mut self, number: i64) {
        if self.objects.remove(&number).is_some() {
            self.free.push(number);
        }
    }
}

/// Keeps up with what PipeWire has until the connection ends, and reports who records.
fn follow(stream: impl Read + Write, report: impl Fn(Vec<MediaUse>)) -> io::Result<()> {
    let mut wire = Wire::new(stream);
    let us = [Number(1), Text("application.name"), Text("hyprpeek")];
    wire.send(CORE, HELLO, &[Number(VERSION)]);
    wire.send(CLIENT, UPDATE_PROPERTIES, &[Struct(&us)]);
    wire.send(CORE, GET_REGISTRY, &[Number(VERSION), Number(REGISTRY)]);
    wire.send(CORE, SYNC, &[Number(CORE), Number(LIST)]);

    let mut objects = BTreeMap::new();
    let mut watched = Watched::default();
    let mut is_complete = false;
    loop {
        let (sender, event, mut values) = wire.read()?;
        match (sender, event) {
            (CORE, DONE) => match values.numbers() {
                // By now we have asked about everything in the list.
                Some([CORE, LIST]) => wire.send(CORE, SYNC, &[Number(CORE), Number(DETAILS)]),
                Some([CORE, DETAILS]) => is_complete = true,
                _ => {} // PipeWire greets us with one
            },
            (CORE, PING) => {
                if let Some(same) = values.numbers::<2>() {
                    wire.send(CORE, PONG, &same.map(Number));
                }
            }
            (CORE, REMOVE_ID) => {
                if let Some([number]) = values.numbers() {
                    watched.remove(number);
                }
            }
            (REGISTRY, GLOBAL) => {
                let ids = values.numbers();
                let object_type = values.text().unwrap_or_default();
                let mut types = [NODE, CLIENT_TYPE, LINK].into_iter();
                if let Some([id, _permissions]) = ids
                    && let Some(object_type) = types.find(|&name| name == object_type)
                {
                    let number = Number(watched.add(id, object_type));
                    let values = [Number(id), Text(object_type), Number(VERSION), number];
                    wire.send(REGISTRY, BIND, &values);
                }
            }
            (REGISTRY, GLOBAL_REMOVE) => {
                if let Some([id]) = values.numbers() {
                    objects.remove(&id);
                }
            }
            (number, INFO) => {
                if let Some(&(id, object_type)) = watched.objects.get(&number)
                    && let Some(object) = parse_info(object_type, &mut values)
                {
                    objects.insert(id, object);
                }
            }
            _ => {}
        }
        if is_complete && wire.is_empty() {
            report(capture_streams(&objects));
        }
    }
}

/// Follows PipeWire on a thread of its own, which sleeps until something happens.
pub struct Monitor {
    /// Where PipeWire listens, the best place first.
    sockets: Vec<PathBuf>,
    shared: Arc<Shared>,
    /// The last news that `streams` gave out.
    seen: u64,
}

/// Tells when a recording starts or stops, on another thread than the one with the `Monitor`.
pub struct Watcher {
    shared: Arc<Shared>,
    seen: u64,
}

#[derive(Default)]
struct Shared {
    news: Mutex<News>,
    changed: Condvar,
}

#[derive(Default)]
struct News {
    state: State,
    /// How many news there were before.
    number: u64,
}

#[derive(Default, PartialEq)]
enum State {
    #[default]
    Ended,
    Starting,
    Following(Vec<MediaUse>),
}

impl Shared {
    fn set(&self, state: State) {
        let mut news = self.news.lock().unwrap();
        if news.state != state {
            let number = news.number + 1;
            *news = News { state, number };
            self.changed.notify_all();
        }
    }
}

impl Monitor {
    /// `env` looks up an environment variable.
    pub fn new(env: impl Fn(&str) -> Option<String>) -> Self {
        let name = env("PIPEWIRE_REMOTE").filter(|name| !name.is_empty());
        let name = name.unwrap_or_else(|| "pipewire-0".into());
        let own = env("PIPEWIRE_RUNTIME_DIR").or_else(|| env("XDG_RUNTIME_DIR"));
        let folders = own.into_iter().chain(["/run/pipewire".into()]);
        let folders: Vec<PathBuf> = folders.map(PathBuf::from).collect();
        // Programs on the first one don't have to wait until the session manager lets them in.
        // Older versions don't have it.
        let names = [format!("{name}-manager"), name];
        let sockets = |name| folders.iter().map(move |folder| folder.join(name));
        Self {
            sockets: names.iter().flat_map(sockets).collect(),
            shared: Arc::default(),
            seen: 0,
        }
    }

    /// Who records through PipeWire right now, or None when it cannot be asked.
    pub fn streams(&mut self) -> Option<Vec<MediaUse>> {
        let mut news = self.shared.news.lock().unwrap();
        // The first call, or PipeWire was restarted.
        if news.state == State::Ended {
            let connect = |socket| UnixStream::connect(socket).ok();
            let stream = self.sockets.iter().find_map(connect)?;
            news.state = State::Starting;
            let shared = Arc::clone(&self.shared);
            thread::spawn(move || {
                let report = |streams| shared.set(State::Following(streams));
                let _ = follow(stream, report); // it only ends when PipeWire does
                shared.set(State::Ended);
            });
            let is_starting = |news: &mut News| news.state == State::Starting;
            let changed = &self.shared.changed;
            let waited = changed.wait_timeout_while(news, PATIENCE, is_starting);
            news = waited.unwrap().0;
        }
        self.seen = news.number;
        match &news.state {
            State::Following(streams) => Some(streams.clone()),
            State::Ended | State::Starting => None,
        }
    }

    /// Returns as soon as `streams` has something new to say, or after this time.
    pub fn wait(&self, time: Duration) {
        let news = self.shared.news.lock().unwrap();
        let is_old = |news: &mut News| news.number == self.seen;
        let _ = self.shared.changed.wait_timeout_while(news, time, is_old);
    }

    pub fn watcher(&self) -> Watcher {
        Watcher {
            shared: Arc::clone(&self.shared),
            seen: self.seen,
        }
    }
}

impl Watcher {
    /// Returns a moment after something has changed since the last call.
    pub fn wait(&mut self) {
        let news = self.shared.news.lock().unwrap();
        let is_old = |news: &mut News| news.number == self.seen;
        drop(self.shared.changed.wait_while(news, is_old).unwrap());
        thread::sleep(SETTLE);
        self.seen = self.shared.news.lock().unwrap().number;
    }
}

#[cfg(test)]
mod tests;

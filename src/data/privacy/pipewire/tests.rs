use std::cell::RefCell;
use std::sync::mpsc;
use std::time::Instant;

use super::super::super::json::Json;
use super::super::super::testing::{Server, wait_for};
use super::*;

/// Captured from a real PipeWire 1.0 with pw-dump: a virtual microphone ("Fake Mic") recorded by
/// pw-record (native client, pid 1254) and by parecord (PulseAudio client, pid 1255, connected
/// through the pipewire-pulse bridge, pid 1248).
const PW_DUMP: &str = include_str!("../../../../tests/fixtures/pw-dump.json");

type Pairs<'a> = &'a [(&'a str, &'a str)];

fn properties<'a>(pairs: Pairs<'a>) -> Properties<'a> {
    let pairs = pairs.iter().map(|&(key, value)| (key.into(), value.into()));
    pairs.collect()
}

fn node(id: i64, props: Pairs) -> (i64, Object) {
    (id, Object::Node(Node::new(&properties(props))))
}

fn client(id: i64, props: Pairs) -> (i64, Object) {
    (id, Object::Client(Client::new(&properties(props))))
}

fn link(id: i64, source: i64, consumer: i64, active: bool) -> (i64, Object) {
    let link = Object::Link {
        source,
        consumer,
        active,
    };
    (id, link)
}

fn streams<const COUNT: usize>(objects: [(i64, Object); COUNT]) -> Vec<MediaUse> {
    capture_streams(&objects.into())
}

fn media_use(kind: Kind, pid: u32, app: &str, detail: &str) -> MediaUse {
    MediaUse {
        kind,
        pid: Some(pid),
        app: app.into(),
        detail: detail.into(),
        active: true,
    }
}

#[test]
fn tells_camera_screen_share_and_playback_apart() {
    let camera = [
        ("media.class", "Video/Source"),
        ("media.role", "Camera"),
        ("device.api", "v4l2"),
        ("node.description", "Integrated Camera"),
    ];
    let screen = [
        ("media.class", "Video/Source"),
        ("node.name", "xdph-streaming"),
    ];
    let speakers = [
        ("media.class", "Audio/Sink"),
        ("node.description", "Speakers"),
    ];
    let firefox = [("application.name", "Firefox"), ("pipewire.sec.pid", "900")];
    let video = [("media.class", "Stream/Input/Video"), ("client.id", "50")];
    let sound = [("media.class", "Stream/Input/Audio"), ("client.id", "50")];
    let headset = [("media.class", "Audio/Sink"), ("node.name", "Headset")];

    let uses = streams([
        node(40, &camera),
        node(41, &screen),
        node(42, &speakers),
        client(50, &firefox),
        node(60, &video),
        node(61, &video),
        node(62, &sound),
        link(70, 40, 60, true),
        link(71, 41, 61, true),
        link(72, 42, 62, true), // recording what the speakers play
        node(63, &headset),
        link(73, 42, 63, true), // speakers feeding another device is not recording
    ]);
    let expected = [
        media_use(Kind::Camera, 900, "Firefox", "Integrated Camera"),
        media_use(Kind::Screen, 900, "Firefox", "xdph-streaming"),
        media_use(Kind::DesktopAudio, 900, "Firefox", "Speakers"),
    ];
    assert_eq!(uses, expected);
}

#[test]
fn sources_are_told_apart_by_their_class() {
    let gives =
        |class, key, value| what_it_gives(&properties(&[("media.class", class), (key, value)]));

    let microphone = Some(Kind::Microphone);
    assert_eq!(gives("Audio/Source/Virtual", "", ""), microphone);
    assert_eq!(gives("Audio/Duplex", "", ""), microphone);
    let desktop_audio = Some(Kind::DesktopAudio);
    assert_eq!(gives("Audio/Sink/Internal", "", ""), desktop_audio);
    let camera = Some(Kind::Camera);
    assert_eq!(gives("Video/Source", "media.role", "Camera"), camera);
    assert_eq!(gives("Video/Source", "device.api", "libcamera"), camera);
    assert_eq!(gives("Video/Source/Virtual", "", ""), Some(Kind::Screen));
    // GNOME 51 while it shares the screen.
    assert_eq!(gives("Stream/Output/Video", "", ""), Some(Kind::Screen));
    assert_eq!(gives("Stream/Output/Audio", "", ""), None);
    assert_eq!(what_it_gives(&Properties::new()), None);
}

#[test]
fn channels_are_merged_and_paused_streams_flagged() {
    let with_links = |first, second| {
        streams([
            node(
                1,
                &[("media.class", "Audio/Source"), ("node.description", "Mic")],
            ),
            client(2, &[("application.name", "app"), ("pipewire.sec.pid", "5")]),
            node(3, &[("client.id", "2")]),
            link(10, 1, 3, first),
            link(11, 1, 3, second),
        ])
    };
    let live = media_use(Kind::Microphone, 5, "app", "Mic");
    let paused = MediaUse {
        active: false,
        ..live.clone()
    };

    assert_eq!(with_links(false, false), [paused]);
    assert_eq!(with_links(false, true), with_links(true, false));
    assert_eq!(with_links(true, false), [live]);
}

#[test]
fn picks_the_pid_of_the_application() {
    let pid = |props: Pairs| {
        let uses = streams([
            node(1, &[("media.class", "Audio/Source")]),
            client(2, props),
            node(3, &[("client.id", "2")]),
            link(4, 1, 3, true),
        ]);
        uses[0].pid
    };
    let (real, reported) = (("pipewire.sec.pid", "10"), ("application.process.id", "99"));
    let pulse = ("client.api", "pipewire-pulse");
    let access = |by| ("pipewire.access", by);

    assert_eq!(pid(&[real, reported]), Some(10)); // native client: trust what PipeWire says
    assert_eq!(pid(&[real, reported, pulse]), Some(99));
    assert_eq!(pid(&[real, reported, access("portal")]), Some(99));
    // Inside a Flatpak sandbox the app only knows its sandbox pid.
    assert_eq!(pid(&[real, reported, pulse, access("flatpak")]), None);
    assert_eq!(pid(&[reported]), Some(99));
    assert_eq!(pid(&[("application.process.id", "none")]), None);
    assert_eq!(pid(&[("pipewire.sec.pid", "0"), reported]), Some(99));
    assert_eq!(pid(&[("pipewire.sec.pid", "1")]), Some(1));
    assert_eq!(pid(&[]), None);
}

#[test]
fn an_app_without_a_name_is_called_after_its_stream() {
    let app = |props| {
        let microphone = node(1, &[("media.class", "Audio/Source")]);
        streams([microphone, node(3, props), link(4, 1, 3, true)])[0]
            .app
            .clone()
    };

    assert_eq!(app(&[("application.name", "a"), ("node.name", "b")]), "a");
    assert_eq!(app(&[("application.name", ""), ("node.name", "b")]), "b");
    assert_eq!(app(&[]), "?");
}

// --- what goes over the wire ------------------------------------------------------------
// All numbers in here are from PipeWire's documentation, not from the code that is tested.

fn value(kind: u32, bytes: &[u8]) -> Vec<u8> {
    let length = bytes.len() as u32;
    let filler = vec![0; bytes.len().next_multiple_of(8) - bytes.len()];
    [&length.to_ne_bytes(), &kind.to_ne_bytes(), bytes, &filler].concat()
}

fn nothing() -> Vec<u8> {
    value(1, &[])
}

fn id(number: i32) -> Vec<u8> {
    value(3, &number.to_ne_bytes())
}

fn int(number: i32) -> Vec<u8> {
    value(4, &number.to_ne_bytes())
}

fn long(number: i64) -> Vec<u8> {
    value(5, &number.to_ne_bytes())
}

fn string(text: &str) -> Vec<u8> {
    value(8, format!("{text}\0").as_bytes())
}

fn list(values: &[Vec<u8>]) -> Vec<u8> {
    value(14, &values.concat())
}

fn dictionary(pairs: &[(String, String)]) -> Vec<u8> {
    let pairs_only = pairs
        .iter()
        .flat_map(|(key, text)| [string(key), string(text)]);
    let count = int(pairs.len() as i32);
    list(&[count].into_iter().chain(pairs_only).collect::<Vec<_>>())
}

fn message(object: u32, what: u32, number: u32, values: &[Vec<u8>]) -> Vec<u8> {
    let body = list(values);
    let head = [object, what << 24 | body.len() as u32, number, 0];
    [head.map(u32::to_ne_bytes).concat(), body].concat()
}

/// Something that PipeWire tells.
fn event(object: u32, what: u32, values: &[Vec<u8>]) -> Vec<u8> {
    message(object, what, 0, values)
}

/// The end of an answer.
fn done(id: i32, number: i32) -> Vec<u8> {
    event(0, 1, &[int(id), int(number)])
}

fn global(number: i32, object_type: &str) -> Vec<u8> {
    let object_type = format!("PipeWire:Interface:{object_type}");
    let permissions = int(0o500);
    let values = [int(number), permissions, string(&object_type), int(3)];
    event(2, 0, &[&values[..], &[dictionary(&[])]].concat())
}

fn node_info(object: u32, changed: i64, props: &[(String, String)]) -> Vec<u8> {
    let (ports, running, no_error) = ([int(1), int(1)].concat(), id(3), nothing());
    let head = [
        int(0),
        ports.clone(),
        long(changed),
        ports,
        running,
        no_error,
    ];
    event(
        object,
        0,
        &[&head[..], &[dictionary(props), list(&[])]].concat(),
    )
}

fn client_info(object: u32, changed: i64, props: &[(String, String)]) -> Vec<u8> {
    event(object, 0, &[int(0), long(changed), dictionary(props)])
}

fn link_info(object: u32, nodes: [i32; 2], changed: i64, state: i32) -> Vec<u8> {
    let [source, consumer] = nodes.map(int);
    let (port, no_error, format) = (int(99), nothing(), nothing());
    let ends = [int(0), source, port.clone(), consumer, port];
    let rest = [long(changed), int(state), no_error, format, dictionary(&[])];
    event(object, 0, &[ends, rest].concat())
}

/// How PipeWire starts when it has what is in this output of pw-dump. Also returns how we have to
/// ask for it.
fn start(dump: &str) -> (Vec<u8>, Vec<u8>) {
    let greeting = event(0, 0, &[int(0), int(4711), string("someone")]);
    let (mut names, mut details) = ([greeting, done(-1, 0)].concat(), Vec::new());
    let (mut asked, mut number) = (greetings(), 3);
    for object in Json::parse(dump).unwrap().items() {
        let info = object.get("info");
        let number_in = |key| info.get(key).whole_number().unwrap() as i32;
        let own = object.get("id").whole_number().unwrap() as i32;
        let full_type = object.get("type").text().unwrap();
        let object_type = full_type.rsplit(':').next().unwrap();
        names.extend(global(own, object_type));
        details.extend(match object_type {
            "Node" => node_info(number, 31, &pairs(info.get("props"))),
            "Client" => client_info(number, 3, &pairs(info.get("props"))),
            "Link" => {
                let ends = ["output-node-id", "input-node-id"].map(number_in);
                let state = info.get("state").text().unwrap();
                link_info(number, ends, 7, if state == "active" { 4 } else { 3 })
            }
            _ => continue,
        });
        let values = [int(own), string(full_type), int(3), int(number as i32)];
        asked.extend(message(2, 1, number + 1, &values));
        number += 1;
    }
    asked.extend(message(0, 2, number + 1, &[int(0), int(2)]));
    ([names, done(0, 1), details, done(0, 2)].concat(), asked)
}

/// What we say at first: hello, our name, that we want the list as number 2, and to be told when
/// that has been dealt with.
fn greetings() -> Vec<u8> {
    let name = ("application.name".to_owned(), "hyprpeek".to_owned());
    let greetings = [
        message(0, 1, 0, &[int(3)]),
        message(1, 2, 1, &[dictionary(&[name])]),
        message(0, 5, 2, &[int(3), int(2)]),
        message(0, 2, 3, &[int(0), int(1)]),
    ];
    greetings.concat()
}

/// PipeWire only has texts there. pw-dump shows some of them as numbers.
fn pairs(props: &Json) -> Vec<(String, String)> {
    let Json::Object(props) = props else {
        return Vec::new();
    };
    let text = |value: &Json| {
        value
            .text()
            .map_or_else(|| value.to_string(), str::to_owned)
    };
    let pairs = props
        .iter()
        .map(|(key, value)| (key.to_string(), text(value)));
    pairs.collect()
}

/// A PipeWire that says one thing after the other, and writes down what it is told.
struct Script<'a> {
    says: Box<dyn Read>,
    hears: &'a mut Vec<u8>,
}

impl Read for Script<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.says.read(buffer)
    }
}

impl Write for Script<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.hears.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Returns what is reported after each part that PipeWire says, and what it is told.
fn play<const COUNT: usize>(parts: [Vec<u8>; COUNT]) -> (Vec<Vec<MediaUse>>, Vec<u8>) {
    let nothing: Box<dyn Read> = Box::new(io::empty());
    let says = |before: Box<dyn Read>, part| -> Box<dyn Read> {
        Box::new(before.chain(io::Cursor::new(part)))
    };
    let mut heard = Vec::new();
    let script = Script {
        says: parts.into_iter().fold(nothing, says),
        hears: &mut heard,
    };
    let reports = RefCell::new(Vec::new());
    let result = follow(script, |streams| reports.borrow_mut().push(by_app(streams)));
    let end = result.unwrap_err().kind();
    assert_eq!(end, io::ErrorKind::UnexpectedEof); // PipeWire has nothing more to say
    (reports.into_inner(), heard)
}

/// The self-reported pid of parecord, not the bridge's 1248.
fn recorders() -> [MediaUse; 2] {
    let of = |pid, app| media_use(Kind::Microphone, pid, app, "Fake Mic");
    [of(1255, "parecord"), of(1254, "pw-record")]
}

fn by_app(mut uses: Vec<MediaUse>) -> Vec<MediaUse> {
    uses.sort_by(|a, b| a.app.cmp(&b.app));
    uses
}

#[test]
fn messages_look_like_the_ones_of_pipewires_library() {
    // Captured from pw-dump 1.4.2: the list, please, and call it number 2.
    let head = [0, 5 << 24 | 40, 2, 0];
    let body = [32, 14, 4, 4, 3, 0, 4, 4, 2, 0];
    let captured = [&head[..], &body].concat();
    let captured = captured.into_iter().flat_map(u32::to_ne_bytes);

    let expected = message(0, 5, 2, &[int(3), int(2)]);
    assert_eq!(expected, captured.collect::<Vec<_>>());
}

#[test]
fn finds_both_recorders_in_a_real_pipewire() {
    let (says, asked) = start(PW_DUMP);
    let (reports, heard) = play([says]);

    assert_eq!(reports, [recorders()]);
    assert_eq!(heard, asked);
}

/// A microphone (number 3 for us, 40 for PipeWire) that a stream (4, 41) of a program (6, 43)
/// reads from (5, 42).
fn one_recorder(state: i32) -> Vec<u8> {
    let owned = |pairs: Pairs| -> Vec<_> {
        let pairs = pairs.iter();
        let pairs = pairs.map(|(key, text)| (key.to_string(), text.to_string()));
        pairs.collect()
    };
    let microphone = owned(&[("media.class", "Audio/Source"), ("node.name", "Mic")]);
    let stream = owned(&[("client.id", "43")]);
    let program = owned(&[("application.name", "app"), ("pipewire.sec.pid", "5")]);
    let parts = [
        done(-1, 0),
        global(40, "Node"),
        global(41, "Node"),
        global(42, "Link"),
        global(43, "Client"),
        done(0, 1),
        // The bits say what is new: the properties, or the state of the link.
        node_info(3, 1 << 3, &microphone),
        node_info(4, 1 << 3, &stream),
        link_info(5, [40, 41], 1 << 0, state),
        client_info(6, 1 << 0, &program),
        done(0, 2),
    ];
    parts.concat()
}

#[test]
fn keeps_up_with_what_changes() {
    let (paused, active) = (3, 4);
    let nodes = [40, 41];
    let new_link = [global(42, "Link"), link_info(7, nodes, 7, active)];
    let (reports, _) = play([
        one_recorder(paused),
        link_info(5, nodes, 1 << 0, active),
        // Everything but what we look at is new here. What we look at isn't filled in then.
        link_info(5, nodes, !1, paused),
        node_info(3, !(1 << 3), &[]),
        client_info(6, !1, &[]),
        event(9, 0, &[]),        // nobody that we know
        event(2, 1, &[int(42)]), // the link goes
        new_link.concat(),
        event(2, 1, &[int(40)]), // the microphone is pulled out
    ]);

    let live = media_use(Kind::Microphone, 5, "app", "Mic");
    let paused = MediaUse {
        active: false,
        ..live.clone()
    };
    assert_eq!(reports[0], [paused]);
    assert_eq!(reports[1..6], [(); 5].map(|()| vec![live.clone()]));
    assert_eq!(reports[6..], [vec![], vec![live], vec![]]);
}

#[test]
fn numbers_are_used_again_once_they_are_free() {
    let (_, heard) = play([
        one_recorder(4),
        event(0, 4, &[int(4)]), // number 4 is free now
        event(0, 4, &[int(9)]), // this one was never used
        [global(50, "Client"), global(51, "Node"), global(52, "Port")].concat(),
    ]);

    let ask = |count, own, object_type, number| {
        let object_type = string(&format!("PipeWire:Interface:{object_type}"));
        message(2, 1, count, &[int(own), object_type, int(3), int(number)])
    };
    // Four messages at the start, four for the objects and one to know when that's all.
    let expected = [ask(9, 50, "Client", 4), ask(10, 51, "Node", 7)].concat();
    assert!(heard.ends_with(&expected));
}

#[test]
fn a_ping_is_answered() {
    let (reports, heard) = play([event(0, 2, &[int(7), int(8)])]);

    assert_eq!(
        heard,
        [greetings(), message(0, 3, 4, &[int(7), int(8)])].concat()
    );
    assert!(reports.is_empty()); // it is too early to say who records
}

#[test]
fn nonsense_does_not_stop_it() {
    let node_with = |props| {
        let ports = [int(1), int(1)].concat();
        let head = [int(0), ports.clone(), long(1 << 3), ports, id(3), nothing()];
        event(4, 0, &[&head[..], &[props]].concat())
    };
    let raw = |words: &[u32]| words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    let nonsense = [
        event(0, 1, &[]),
        event(0, 2, &[string("ping")]),
        event(0, 4, &[]),
        event(2, 0, &[int(60)]),
        event(2, 1, &[nothing()]),
        node_with(string("not a list")),
        node_with(list(&[int(1000)])), // where are they?
        event(6, 0, &[int(0), long(1), string("not a list")]),
        raw(&[4, 8, 0, 0, 100, 14]), // the list is longer than the message
        raw(&[4, 4, 0, 0, 100]),     // not even a list
    ];
    let (reports, _) = play([one_recorder(4), nonsense.concat()]);

    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0], reports[1]);
}

// --- the monitor -------------------------------------------------------------------------

fn monitor(server: &Server) -> Monitor {
    let socket = server.socket.to_str().unwrap().to_owned();
    Monitor::new(move |name| (name == "PIPEWIRE_REMOTE").then(|| socket.clone()))
}

#[test]
fn a_monitor_goes_on_until_pipewire_ends_and_then_starts_again() {
    let mut count = 0;
    let (stop, stopped) = mpsc::channel();
    let server = Server::start(move |connection| {
        count += 1;
        let state = if count == 1 { 4 } else { 3 };
        connection.write_all(&one_recorder(state)).unwrap();
        let _ = stopped.recv(); // the connection stays until then
        String::new()
    });
    let mut monitor = monitor(&server);
    let mut is_active = || monitor.streams().map(|streams| streams[0].active);

    assert_eq!(is_active(), Some(true));
    assert_eq!(is_active(), Some(true));
    stop.send(()).unwrap();
    wait_for(|| (is_active() == Some(false)).then_some(())); // the next one says "paused"
}

#[test]
fn waiting_ends_as_soon_as_something_changes() {
    let (say, says) = mpsc::channel::<Vec<u8>>();
    let server = Server::start(move |connection| {
        for part in &says {
            connection.write_all(&part).unwrap();
        }
        String::new() // the channel is closed, so PipeWire ends
    });
    let mut monitor = monitor(&server);
    let nodes = [40, 41];
    let short = Duration::from_millis(20);
    let changes_within = |monitor: &Monitor, time| {
        let start = Instant::now();
        monitor.wait(time);
        start.elapsed() < time
    };

    say.send(one_recorder(4)).unwrap();
    assert!(monitor.streams().unwrap()[0].active);
    assert!(!changes_within(&monitor, short));
    say.send(link_info(5, nodes, 1, 4)).unwrap(); // the same as before
    assert!(!changes_within(&monitor, short));
    say.send(link_info(5, nodes, 1, 3)).unwrap();
    assert!(changes_within(&monitor, PATIENCE));
    assert!(changes_within(&monitor, PATIENCE)); // nobody has looked at it yet
    assert!(!monitor.streams().unwrap()[0].active);
    assert!(!changes_within(&monitor, short));
    drop(say);
    assert!(changes_within(&monitor, PATIENCE));
}

#[test]
fn a_watcher_hears_of_every_change_once() {
    let (say, says) = mpsc::channel::<Vec<u8>>();
    let server = Server::start(move |connection| {
        for part in &says {
            connection.write_all(&part).unwrap();
        }
        String::new()
    });
    let mut monitor = monitor(&server);
    say.send(one_recorder(4)).unwrap();
    assert!(monitor.streams().unwrap()[0].active);
    let (tell, told) = mpsc::channel();
    let mut watcher = monitor.watcher();
    thread::spawn(move || {
        loop {
            watcher.wait();
            tell.send(()).unwrap();
        }
    });

    assert!(told.recv_timeout(SETTLE * 2).is_err()); // `streams` has told about that one
    say.send(link_info(5, [40, 41], 1, 3)).unwrap();
    assert!(told.recv_timeout(PATIENCE).is_ok());
    assert!(told.recv_timeout(SETTLE * 2).is_err());
    assert!(!monitor.streams().unwrap()[0].active);
    drop(say); // PipeWire ends
    assert!(told.recv_timeout(PATIENCE).is_ok());
}

#[test]
fn without_an_answer_nobody_knows() {
    let nowhere = Monitor::new(|_| Some("/nowhere".into())).streams();
    assert_eq!(nowhere, None);

    let server = Server::start(|connection| {
        connection.write_all(b"not what we expect").unwrap();
        String::new()
    });
    assert_eq!(monitor(&server).streams(), None);
}

#[test]
fn looks_for_pipewire_where_its_library_does() {
    let sockets = |variables: Pairs| {
        let variables = properties(variables);
        let monitor = Monitor::new(|name| variables.get(name).map(|value| value.to_string()));
        let sockets = monitor
            .sockets
            .iter()
            .map(|path| path.display().to_string());
        sockets.collect::<Vec<_>>()
    };
    let user = ("XDG_RUNTIME_DIR", "/run/user/1");

    let usual = [
        "/run/user/1/pipewire-0-manager",
        "/run/pipewire/pipewire-0-manager",
        "/run/user/1/pipewire-0",
        "/run/pipewire/pipewire-0",
    ];
    assert_eq!(sockets(&[user]), usual);
    assert_eq!(sockets(&[user, ("PIPEWIRE_REMOTE", "")]), usual);
    let other = [
        user,
        ("PIPEWIRE_RUNTIME_DIR", "/a"),
        ("PIPEWIRE_REMOTE", "b"),
    ];
    let expected = [
        "/a/b-manager",
        "/run/pipewire/b-manager",
        "/a/b",
        "/run/pipewire/b",
    ];
    assert_eq!(sockets(&other), expected);
    let whole = ["/c/d-manager", "/c/d-manager", "/c/d", "/c/d"];
    assert_eq!(sockets(&[user, ("PIPEWIRE_REMOTE", "/c/d")]), whole);
    assert_eq!(sockets(&[]).len(), 2);
}

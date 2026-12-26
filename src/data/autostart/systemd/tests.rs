use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::symlink;

use rustix::process::getuid;

use super::super::super::testing::{Folder, Server};
use super::*;

/// The folders of the user, the administrator and the packages, with one plain unit in the last one.
struct Units(Folder);

impl Units {
    fn new() -> Self {
        let units = Self(Folder::new());
        units.write("packaged/a.service", "[Service]\nExecStart=/bin/a -x\n");
        for folder in ["user", "admin"] {
            fs::create_dir(units.0.path(folder)).unwrap();
        }
        units
    }

    fn write(&self, name: &str, text: &str) {
        self.0.write(name, text);
    }

    /// What `systemctl enable` does.
    fn enable(&self, folder: &str, unit: &str, name: &str) {
        let target = self.0.path(&format!("packaged/{unit}"));
        self.0
            .link(&format!("{folder}/default.target.wants/{name}"), target);
    }

    fn folders(&self) -> [PathBuf; 2] {
        ["user", "admin"].map(|name| self.0.path(name))
    }

    fn enabled(&self) -> Vec<(String, PathBuf)> {
        enabled_units(&self.folders()).into_iter().collect()
    }
}

#[test]
fn enabled_units_are_the_ones_with_a_link() {
    let units = Units::new();
    for name in [
        "b.service",
        "gone.service",
        "plain.service",
        "second.service",
        "s.socket",
        "t@.service",
    ] {
        units.write(&format!("packaged/{name}"), "[Service]\n");
    }
    units.enable("user", "b.service", "b.service");
    for name in ["a.service", "s.socket", "t@.service", "gone.service"] {
        units.enable("admin", name, name);
    }
    units.enable("admin", "t@.service", "t@one.service");
    fs::remove_file(units.0.path("packaged/gone.service")).unwrap(); // uninstalled, the link is still there
    let packaged = |name: &str| units.0.path(&format!("packaged/{name}"));
    units
        .0
        .link("admin/alias.service", packaged("second.service"));
    units
        .0
        .link("user/plain.service", packaged("plain.service")); // `systemctl link`: known, not enabled
    units.write("user/broken.wants", "not a folder");

    let found = units.enabled();
    let names: Vec<_> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["a.service", "b.service", "second.service", "t@one.service"]
    );
    assert_eq!(
        found[0].1.canonicalize().unwrap(),
        packaged("a.service").canonicalize().unwrap()
    );
}

#[test]
fn the_users_own_version_of_a_unit_comes_first() {
    let units = Units::new();
    units.enable("admin", "a.service", "a.service");
    let own = |folder: &str| {
        vec![(
            "a.service".to_owned(),
            units.0.path(&format!("{folder}/a.service")),
        )]
    };
    units.write("admin/a.service", "[Service]\nExecStart=/bin/admin\n");
    assert_eq!(units.enabled(), own("admin"));
    units.write("user/a.service", "[Service]\nExecStart=/bin/mine\n");
    assert_eq!(units.enabled(), own("user"));

    fs::remove_file(units.0.path("user/a.service")).unwrap();
    symlink("/dev/null", units.0.path("user/a.service")).unwrap(); // `systemctl mask`
    assert_eq!(units.enabled(), []);
}

#[test]
fn an_own_version_counts_when_the_packaged_one_is_gone() {
    let units = Units::new();
    units.0.link("admin/alias.service", "/nowhere/a.service");
    assert_eq!(units.enabled(), []);
    units.write("user/a.service", "[Service]\n");
    let own = units.0.path("user/a.service");
    assert_eq!(units.enabled(), [("a.service".to_owned(), own)]);
}

#[test]
fn the_command_is_the_first_one_in_the_file() {
    let cases = [
        (
            "[Service]\nType=simple\nExecStart=/bin/a -x\n",
            Some("/bin/a -x"),
        ),
        (
            "[Service]\nExecStart = -/bin/a  --b=c",
            Some("/bin/a --b=c"),
        ),
        (
            "[Service]\nExecStart=@!/bin/a \\\n  -x \\\n  -y\nRestart=no\n",
            Some("/bin/a -x -y"),
        ),
        ("[Service]\nExecStart=\nExecStart=/bin/a\n", Some("/bin/a")),
        (
            "[Service]\nExecStartPre=/bin/first\n#ExecStart=/bin/old\nExecStart=/bin/a\n",
            Some("/bin/a"),
        ),
        ("ExecStart=/bin/a \\", Some("/bin/a")),
        ("ExecStart=-\n", None),
        ("[Timer]\nOnCalendar=daily\n", None),
    ];
    for (text, expected) in cases {
        assert_eq!(parse_exec_start(text).as_deref(), expected, "{text}");
    }
}

#[test]
fn the_command_follows_systemctl_edit() {
    let units = Units::new();
    let command = || {
        unit_command(
            "a.service",
            &units.0.path("packaged/a.service"),
            &units.folders(),
        )
    };
    assert_eq!(command(), "/bin/a -x");

    units.write(
        "admin/a.service.d/10-first.conf",
        "[Service]\nExecStart=\nExecStart=/bin/a --admin\n",
    );
    units.write("admin/a.service.d/zz-nice.conf", "[Service]\nNice=5\n");
    units.write(
        "admin/a.service.d/zz-old.conf~",
        "[Service]\nExecStart=/bin/old\n",
    );
    assert_eq!(command(), "/bin/a --admin");
    units.write(
        "user/a.service.d/override.conf",
        "[Service]\nExecStart=\nExecStart=/bin/a --mine\n",
    );
    assert_eq!(command(), "/bin/a --mine");
}

#[test]
#[cfg(target_endian = "little")]
fn the_question_is_one_that_systemd_understands() {
    // It answered exactly this.
    let expected = [
        &b"l\x01\x00\x01"[..], // a call, without flags, in version 1 of the protocol
        b"\x42\x00\x00\x00\x01\x00\x00\x00\xaa\x00\x00\x00", // length, number, length of the fields
        b"\x01\x01o\x00\x19\x00\x00\x00/org/freedesktop/systemd1\0\0\0\0\0\0\0",
        b"\x02\x01s\x00\x20\x00\x00\x00org.freedesktop.systemd1.Manager\0\0\0\0\0\0\0\0",
        b"\x03\x01s\x00\x13\x00\x00\x00ListUnitsByPatterns\0\0\0\0\0",
        b"\x06\x01s\x00\x18\x00\x00\x00org.freedesktop.systemd1\0\0\0\0\0\0\0\0",
        b"\x08\x01g\x00\x04asas\0\0\0\0\0\0\0",
        b"\x1a\x00\x00\x00\x06\x00\x00\x00active\0\0\x09\x00\x00\x00reloading\0\0\0",
        b"\x1e\x00\x00\x00\x09\x00\x00\x00a.service\0\0\0\x09\x00\x00\x00b@c.timer\0",
    ];
    assert_eq!(
        call(&["a.service", "b@c.timer"])
            .message(1)
            .escape_ascii()
            .to_string(),
        expected.concat().escape_ascii().to_string()
    );
}

/// systemd's answer when these units are active.
fn answer(units: &[&str]) -> Vec<u8> {
    let mut list = Vec::new();
    for name in units {
        list.resize(list.len().next_multiple_of(8), 0);
        for text in [
            *name,
            "What it is — ñ",
            "loaded",
            "active",
            "running",
            "",
            "/org/unit",
        ] {
            put_text(&mut list, text);
        }
        put_number(&mut list, 0);
        put_text(&mut list, "");
        put_text(&mut list, "/");
    }
    let mut body = Vec::new();
    put_number(&mut body, list.len());
    body.resize(8, 0);
    body.extend(list);
    message(2, &body)
}

/// A message with one field, the number of the message that it answers.
fn message(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut message = vec![
        if cfg!(target_endian = "little") {
            b'l'
        } else {
            b'B'
        },
        kind,
        1,
        1,
    ];
    for number in [body.len(), 7, 8] {
        put_number(&mut message, number);
    }
    message.extend([5, 1, b'u', 0]);
    put_number(&mut message, 1);
    message.extend(body);
    message
}

/// Something that speaks enough D-Bus to answer one call.
fn systemd(welcome: &'static str, answer: Vec<u8>) -> Server {
    Server::start(move |connection| {
        let mut reader = BufReader::new(connection.try_clone().unwrap());
        let mut hello = String::new();
        reader.read_line(&mut hello).unwrap();
        reader.read_line(&mut hello).unwrap();
        connection.write_all(welcome.as_bytes()).unwrap();
        let mut head = [0; 16];
        reader.read_exact(&mut head).unwrap();
        let mut numbers = Reader {
            bytes: &head,
            at: 4,
        };
        let body = numbers.number().unwrap();
        let fields = numbers.at + 4;
        let fields = Reader {
            bytes: &head,
            at: fields,
        }
        .number()
        .unwrap();
        let mut rest = vec![0; fields.next_multiple_of(8) + body];
        reader.read_exact(&mut rest).unwrap();
        let _ = connection.write_all(&answer); // nobody reads it when the welcome was a refusal
        let mut lists = Reader {
            bytes: &rest[fields.next_multiple_of(8)..],
            at: 0,
        };
        for _ in ["states", "names"] {
            let end = lists.number().unwrap() + lists.at;
            while lists.at < end {
                hello.push_str(lists.text().unwrap());
                hello.push(' ');
            }
        }
        hello
    })
}

#[test]
fn units_get_their_state_from_systemd() {
    let units = Units::new();
    units.write("packaged/b.timer", "[Timer]\n");
    units.enable("admin", "a.service", "a.service");
    units.enable("admin", "b.timer", "b.timer");
    let server = systemd("OK 1234\r\n", answer(&["a.service"]));

    let entry =
        |name: &str, command: &str| Entry::new(Source::Systemd, name.into(), command.into());
    let expected = [
        Entry {
            active: true,
            ..entry("a.service", "/bin/a -x")
        },
        entry("b.timer", ""),
    ];
    assert_eq!(user_units(&units.folders(), &server.socket), expected);
    let user: String = getuid()
        .as_raw()
        .to_string()
        .bytes()
        .map(|b| format!("{b:x}"))
        .collect();
    let hello = format!(
        "\0AUTH EXTERNAL {user}\r\nBEGIN\r\nactive reloading a.service b.timer a.service b.timer "
    );
    assert_eq!(server.asked(), [hello]);
}

#[test]
fn a_unit_can_be_active_under_another_name() {
    let units = Units::new();
    units.0.link("packaged/second.service", "a.service");
    units.enable("admin", "second.service", "second.service");
    let active = |answer| {
        let server = systemd("OK 1\r\n", answer);
        user_units(&units.folders(), &server.socket)[0].active
    };
    assert!(active(answer(&["a.service"])));
    assert!(active(answer(&["b.service", "second.service"])));
    assert!(!active(answer(&["b.service"])) && !active(answer(&[])));
}

#[test]
fn without_systemd_there_are_no_units() {
    let units = Units::new();
    let nowhere = Path::new("/nowhere");
    assert_eq!(user_units(&units.folders(), nowhere), []); // nothing is enabled
    units.enable("admin", "a.service", "a.service");
    assert_eq!(user_units(&units.folders(), nowhere), []);

    let good = answer(&["a.service"]);
    let cut_off = good[..good.len() - 9].to_vec();
    let mut garbled = good.clone();
    garbled[32] = 0xFF; // more than there is
    for server in [
        systemd("REJECTED EXTERNAL\r\n", good),
        systemd("OK 1\r\n", message(3, b"")), // an error
        systemd("OK 1\r\n", garbled),
        systemd("", vec![]),
    ] {
        assert_eq!(user_units(&units.folders(), &server.socket), []);
    }
    assert_eq!(parse_units(&cut_off[24..]), None);
}

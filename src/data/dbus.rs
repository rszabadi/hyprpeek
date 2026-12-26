//! The little bit of D-Bus that it takes to ask another program something.
//!
//! D-Bus is how programs on Linux call each other's functions. Most of them are on the "session
//! bus", a program that passes the messages on. systemd also answers on a socket of its own.
//! <https://dbus.freedesktop.org/doc/dbus-specification.html>

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use rustix::process::getuid;

const PATIENCE: Duration = Duration::from_secs(2);

// Kinds of messages.
const CALL: u8 = 1;
const ANSWER: u8 = 2;
const REFUSAL: u8 = 3;

/// A function of another program, and what to give it.
pub struct Call<'a> {
    pub program: &'a str,
    pub object: &'a str,
    pub interface: &'a str,
    pub function: &'a str,
    /// What is in the body, e.g. "ss" for two texts. See `Reader::kinds`.
    pub kinds: &'a str,
    pub body: Vec<u8>,
}

impl Call<'_> {
    /// The bytes to send. `number` tells this message from the others.
    pub fn message(&self, number: usize) -> Vec<u8> {
        let mut fields = Vec::new();
        for (field, kind, text) in [
            (1, b'o', self.object),
            (2, b's', self.interface),
            (3, b's', self.function),
            (6, b's', self.program),
        ] {
            fields.resize(fields.len().next_multiple_of(8), 0);
            fields.extend([field, 1, kind, 0]);
            put_text(&mut fields, text);
        }
        if !self.kinds.is_empty() {
            fields.resize(fields.len().next_multiple_of(8), 0);
            fields.extend([8, 1, b'g', 0, self.kinds.len() as u8]);
            fields.extend(self.kinds.as_bytes());
            fields.push(0);
        }

        let byte_order = if cfg!(target_endian = "little") {
            b'l'
        } else {
            b'B'
        };
        let mut message = vec![byte_order, CALL, 0, 1];
        put_number(&mut message, self.body.len());
        put_number(&mut message, number);
        put_number(&mut message, fields.len());
        message.extend(fields);
        message.resize(message.len().next_multiple_of(8), 0);
        message.extend(&self.body);
        message
    }
}

/// What a bus wants to hear before anything else.
pub fn hello() -> Call<'static> {
    Call {
        program: "org.freedesktop.DBus",
        object: "/org/freedesktop/DBus",
        interface: "org.freedesktop.DBus",
        function: "Hello",
        kinds: "",
        body: Vec::new(),
    }
}

pub struct Connection {
    stream: BufReader<UnixStream>,
    /// How many calls went out.
    calls: usize,
}

impl Connection {
    /// Connects and makes the first calls in one go. Returns their answers too, like `ask`.
    pub fn open(socket: &Path, calls: &[Call]) -> Option<(Self, Vec<Vec<u8>>)> {
        let stream = UnixStream::connect(socket).ok()?;
        stream.set_read_timeout(Some(PATIENCE)).ok()?;
        stream.set_write_timeout(Some(PATIENCE)).ok()?;
        let mut connection = Self {
            stream: BufReader::new(stream),
            calls: 0,
        };
        let user = getuid().as_raw().to_string();
        let user: String = user.bytes().map(|digit| format!("{digit:02x}")).collect();
        let login = format!("\0AUTH EXTERNAL {user}\r\nBEGIN\r\n");
        connection.send(login.into_bytes(), calls)?;

        let mut welcome = Vec::new();
        let mut line = connection.stream.by_ref().take(1024);
        line.read_until(b'\n', &mut welcome).ok()?;
        if !welcome.starts_with(b"OK ") {
            return None;
        }
        let answers = connection.answers(calls.len())?;
        Some((connection, answers))
    }

    /// What each of these calls returns. None when one of them is refused.
    pub fn ask(&mut self, calls: &[Call]) -> Option<Vec<Vec<u8>>> {
        self.send(Vec::new(), calls)?;
        self.answers(calls.len())
    }

    /// Sends everything at once. Waiting for each answer takes longer.
    fn send(&mut self, mut bytes: Vec<u8>, calls: &[Call]) -> Option<()> {
        for call in calls {
            self.calls += 1;
            bytes.extend(call.message(self.calls));
        }
        self.stream.get_mut().write_all(&bytes).ok()
    }

    /// The next answers. One program gives them in the order of the calls.
    fn answers(&mut self, count: usize) -> Option<Vec<Vec<u8>>> {
        (0..count).map(|_| self.answer()).collect()
    }

    fn answer(&mut self) -> Option<Vec<u8>> {
        loop {
            let mut head = [0; 16];
            self.stream.read_exact(&mut head).ok()?;
            let mut numbers = Reader {
                bytes: &head,
                at: 4,
            };
            let (body, _number, fields) = (numbers.number()?, numbers.number()?, numbers.number()?);
            let fields = fields.next_multiple_of(8);
            let mut message = vec![0; fields.checked_add(body)?];
            self.stream.read_exact(&mut message).ok()?;
            match head[1] {
                ANSWER => return Some(message.split_off(fields)),
                REFUSAL => return None,
                _ => {} // news, such as the name that the bus gave us
            }
        }
    }
}

pub fn put_number(out: &mut Vec<u8>, number: usize) {
    out.resize(out.len().next_multiple_of(4), 0);
    out.extend((number as u32).to_ne_bytes());
}

pub fn put_text(out: &mut Vec<u8>, text: &str) {
    put_number(out, text.len());
    out.extend(text.as_bytes());
    out.push(0);
}

/// Takes a body apart. Every kind of value begins at a multiple of its size, so there are gaps.
pub struct Reader<'a> {
    pub bytes: &'a [u8],
    pub at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub fn align(&mut self, to: usize) {
        self.at = self.at.next_multiple_of(to);
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let bytes = self.bytes.get(self.at..self.at.checked_add(length)?)?;
        self.at += length;
        Some(bytes)
    }

    pub fn number(&mut self) -> Option<usize> {
        self.align(4);
        let bytes = self.take(4)?.try_into().ok()?;
        Some(u32::from_ne_bytes(bytes) as usize)
    }

    pub fn text(&mut self) -> Option<&'a str> {
        let length = self.number()?;
        let text = str::from_utf8(self.take(length)?).ok()?;
        self.take(1)?; // a zero at the end
        Some(text)
    }

    pub fn texts<const COUNT: usize>(&mut self) -> Option<[&'a str; COUNT]> {
        let mut texts = [""; COUNT];
        for text in &mut texts {
            *text = self.text()?;
        }
        Some(texts)
    }

    /// Goes to the first item of a list and returns where the list ends. `align` is for the items.
    pub fn list(&mut self, align: usize) -> Option<usize> {
        let length = self.number()?;
        self.align(align);
        self.at.checked_add(length)
    }

    /// What kinds of values come next, a letter for each: 's' is a text, 'i' a number, "as" a list
    /// of texts, and what is in brackets belongs together.
    pub fn kinds(&mut self) -> Option<&'a str> {
        let length = self.take(1)?[0];
        let kinds = str::from_utf8(self.take(length.into())?).ok()?;
        self.take(1)?; // a zero at the end
        Some(kinds)
    }

    /// Steps over values of these kinds.
    pub fn skip(&mut self, kinds: &str) -> Option<()> {
        let mut kinds = kinds.as_bytes();
        while let [kind, rest @ ..] = kinds {
            kinds = rest;
            self.align(size(*kind));
            match kind {
                b'(' | b')' | b'{' | b'}' => {} // what is inside follows
                b's' | b'o' => _ = self.text()?,
                b'g' => _ = self.kinds()?,
                b'v' => {
                    let inside = self.kinds()?;
                    self.skip(inside)?;
                }
                b'a' => {
                    let (item, after) = kinds.split_at(first(kinds));
                    self.at = self.list(size(*item.first()?))?;
                    kinds = after;
                }
                _ => _ = self.take(size(*kind))?,
            }
        }
        Some(())
    }
}

/// How long a value of this kind is, or its first part. It begins at a multiple of that.
fn size(kind: u8) -> usize {
    match kind {
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b'h' | b's' | b'o' | b'a' => 4,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 1,
    }
}

/// How many letters are about the first value.
fn first(kinds: &[u8]) -> usize {
    let mut open = 0;
    for (i, kind) in kinds.iter().enumerate() {
        match kind {
            b'(' | b'{' => open += 1,
            b')' | b'}' => open -= 1,
            _ => {}
        }
        if open == 0 && *kind != b'a' {
            return i + 1;
        }
    }
    kinds.len()
}

#[cfg(test)]
mod tests;

//! The messages to and from PipeWire.
//! <https://docs.pipewire.org/page_native_protocol.html>

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{self, BufReader, Read, Write};

// Kinds of values.
const NONE: u32 = 1;
const ID: u32 = 3;
const INT: u32 = 4;
const LONG: u32 = 5;
const TEXT: u32 = 8;
const STRUCT: u32 = 14;

/// What PipeWire tells about something: "application.name" -> "Firefox".
pub type Properties<'a> = HashMap<Cow<'a, str>, Cow<'a, str>>;

/// The kinds of values that we send.
#[derive(Clone, Copy)]
pub enum Value<'a> {
    Number(i64),
    Text(&'a str),
    Struct(&'a [Value<'a>]),
}

impl Value<'_> {
    /// Each value has its length and its kind in front of it, and fills up a multiple of 8 bytes.
    fn write(self, out: &mut Vec<u8>) {
        let start = out.len();
        let kind = match self {
            Self::Number(_) => INT,
            Self::Text(_) => TEXT,
            Self::Struct(_) => STRUCT,
        };
        out.extend([0; 4]); // the length, which isn't known yet
        out.extend(kind.to_ne_bytes());
        match self {
            Self::Number(number) => out.extend((number as i32).to_ne_bytes()),
            Self::Text(text) => out.extend(text.bytes().chain([0])),
            Self::Struct(values) => values.iter().for_each(|value| value.write(out)),
        }
        let length = (out.len() - start - 8) as u32;
        out[start..start + 4].copy_from_slice(&length.to_ne_bytes());
        out.resize(out.len().next_multiple_of(8), 0);
    }
}

/// The values in a message. Every method takes the next one or more, and returns None when there is
/// something else or nothing.
#[derive(Default)]
pub struct Values<'a>(&'a [u8]);

impl<'a> Values<'a> {
    /// The kind of the next value, and its bytes.
    fn take(&mut self) -> Option<(u32, &'a [u8])> {
        let (length, rest) = self.0.split_first_chunk()?;
        let (kind, rest) = rest.split_first_chunk()?;
        let length = u32::from_ne_bytes(*length) as usize;
        let value = rest.get(..length)?;
        self.0 = rest.get(length.next_multiple_of(8)..).unwrap_or_default();
        Some((u32::from_ne_bytes(*kind), value))
    }

    pub fn numbers<const COUNT: usize>(&mut self) -> Option<[i64; COUNT]> {
        let mut numbers = [0; COUNT];
        for number in &mut numbers {
            *number = match self.take()? {
                (ID | INT, value) => i32::from_ne_bytes(value.try_into().ok()?).into(),
                (LONG, value) => i64::from_ne_bytes(value.try_into().ok()?),
                _ => return None,
            };
        }
        Some(numbers)
    }

    pub fn text(&mut self) -> Option<Cow<'a, str>> {
        match self.take()? {
            (TEXT, value) => Some(String::from_utf8_lossy(value.strip_suffix(b"\0")?)),
            (NONE, _) => Some(Cow::default()),
            _ => None,
        }
    }

    fn values(&mut self) -> Option<Self> {
        let (kind, inside) = self.take()?;
        (kind == STRUCT).then_some(Self(inside))
    }

    pub fn properties(&mut self) -> Option<Properties<'a>> {
        let mut inside = self.values()?;
        let [count] = inside.numbers()?;
        let pairs = (0..count).map(|_| Some((inside.text()?, inside.text()?)));
        pairs.collect()
    }
}

/// A connection, over a socket.
pub struct Wire<S> {
    stream: BufReader<S>,
    /// The message that came in last.
    message: Vec<u8>,
    /// Our messages that still have to go out, and how many there have been.
    unsent: Vec<u8>,
    count: u32,
}

impl<S: Read + Write> Wire<S> {
    pub fn new(stream: S) -> Self {
        Self {
            stream: BufReader::new(stream),
            message: Vec::new(),
            unsent: Vec::new(),
            count: 0,
        }
    }

    /// `method` is the number of what `receiver` shall do with the values.
    pub fn send(&mut self, receiver: i64, method: u32, values: &[Value]) {
        let mut body = Vec::new();
        Value::Struct(values).write(&mut body);
        let files = 0;
        let head = [
            receiver as u32,
            method << 24 | body.len() as u32,
            self.count,
            files,
        ];
        self.unsent
            .extend(head.into_iter().flat_map(u32::to_ne_bytes));
        self.unsent.append(&mut body);
        self.count = self.count.wrapping_add(1);
    }

    /// Sends ours if there is nothing else to do, and waits for the next message: who sent it, the
    /// number of what happened, and the values.
    pub fn read(&mut self) -> io::Result<(i64, u32, Values<'_>)> {
        if self.is_empty() {
            self.stream.get_mut().write_all(&self.unsent)?;
            self.unsent.clear();
        }
        let mut head = [[0; 4]; 4];
        self.stream.read_exact(head.as_flattened_mut())?;
        let [sender, what, _number, _files] = head.map(u32::from_ne_bytes);
        self.message.resize((what & 0xFF_FFFF) as usize, 0);
        self.stream.read_exact(&mut self.message)?;
        // One struct has all the values in it. What may come after that is for PipeWire's library.
        let values = Values(&self.message).values().unwrap_or_default();
        Ok((sender.into(), what >> 24, values))
    }

    /// Whether nothing else has arrived yet.
    pub fn is_empty(&self) -> bool {
        self.stream.buffer().is_empty()
    }
}

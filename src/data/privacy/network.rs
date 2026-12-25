//! Which programs talk to other computers, or could be reached from there.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::process::getuid;

use super::super::files::Live;
use super::devices::each_open_file;

/// How long to trust what we remember. A socket can be handed on to another process without a trace.
const TRUST: Duration = Duration::from_secs(60);
/// The kernel goes through its whole table of connections for every read, so read a lot at once.
const ROOM: usize = 64 * 1024;
const LISTENING: &str = "0A"; // as /proc/net/tcp writes it, see include/net/tcp_states.h

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Protocol {
    Tcp,
    Udp,
}

/// The network use of every process with one name: Steam's helpers become one row.
///
/// No names of the other computers on purpose: a privacy view should not send lookups of its own.
#[derive(Debug, PartialEq)]
pub struct NetProgram {
    /// None: sockets without a visible owner. Only root can see whose they are.
    pub name: Option<String>,
    pub pids: Vec<u32>,
    /// The other ends of its connections, without those to this computer itself.
    pub remote: Vec<SocketAddr>,
    /// Where it can be reached from other computers.
    pub listening: Vec<(Protocol, u16)>,
}

/// A socket that reaches beyond this computer.
#[derive(Debug, Clone, PartialEq)]
struct Socket {
    /// The number that tells it from other sockets.
    inode: u64,
    /// The user it belongs to.
    user: u32,
    end: End,
}

#[derive(Debug, Clone, PartialEq)]
enum End {
    Connected(SocketAddr),
    Open(Protocol, u16),
}

/// One of the files tcp, tcp6, udp and udp6 in /proc/net.
fn parse_table(protocol: Protocol, table: &str) -> Vec<Socket> {
    let lines = table.lines().skip(1); // the headings
    lines
        .filter_map(|line| parse_socket(protocol, line))
        .collect()
}

/// One line of it. None for a socket that only reaches this computer, or nobody.
fn parse_socket(protocol: Protocol, line: &str) -> Option<Socket> {
    let mut fields = line.split_ascii_whitespace().skip(1);
    let own = parse_address(fields.next()?)?;
    let peer = parse_address(fields.next()?)?;
    let state = fields.next()?;
    let user = fields.nth(3)?.parse().ok()?;
    let inode = fields.nth(1)?.parse().ok()?;
    if inode == 0 {
        return None; // its program closed it already, the kernel only waits for late packets
    }
    let (end, address) = if peer.port() != 0 {
        (End::Connected(peer), peer)
    } else if protocol == Protocol::Udp || state == LISTENING {
        (End::Open(protocol, own.port()), own)
    } else {
        return None;
    };
    let far = !address.ip().is_loopback();
    far.then_some(Socket { inode, user, end })
}

/// "0100007F:0277" is 127.0.0.1, port 631. The kernel prints every 4 bytes of the address as one number.
fn parse_address(text: &str) -> Option<SocketAddr> {
    let (digits, port) = text.split_once(':')?;
    let word = |at: usize| {
        let digits = digits.get(at * 8..at * 8 + 8)?;
        Some(u32::from_str_radix(digits, 16).ok()?.to_ne_bytes())
    };
    let ip = if digits.len() == 8 {
        IpAddr::from(Ipv4Addr::from(word(0)?))
    } else {
        let words = [word(0)?, word(1)?, word(2)?, word(3)?];
        let ip = Ipv6Addr::from_octets(words.concat().try_into().ok()?);
        // An IPv6 socket talking to an IPv4 machine has the address as ::ffff:1.2.3.4.
        IpAddr::from(ip).to_canonical()
    };
    Some(SocketAddr::new(ip, u16::from_str_radix(port, 16).ok()?))
}

/// "socket:[4711]" -> 4711
fn parse_inode(file: &[u8]) -> Option<u64> {
    let number = file.strip_prefix(b"socket:[")?.strip_suffix(b"]")?;
    str::from_utf8(number).ok()?.parse().ok()
}

/// Sockets grouped by program and sorted by name, with the ownerless ones last.
fn by_program(
    sockets: impl IntoIterator<Item = (Option<u32>, End)>,
    name_of: impl Fn(u32) -> Option<String>,
) -> Vec<NetProgram> {
    let mut names = HashMap::new();
    let mut programs: BTreeMap<_, (BTreeSet<_>, BTreeSet<_>, BTreeSet<_>)> = BTreeMap::new();
    for (pid, end) in sockets {
        let name: &Option<String> = names
            .entry(pid)
            .or_insert_with(|| pid.map(|pid| name_of(pid).unwrap_or_else(|| format!("pid {pid}"))));
        let order = name.as_ref().map(|name| name.to_lowercase());
        let program = programs
            .entry((name.is_none(), order, name.clone()))
            .or_default();
        program.0.extend(pid);
        match end {
            End::Connected(address) => drop(program.1.insert(address)),
            End::Open(protocol, port) => drop(program.2.insert((protocol, port))),
        }
    }
    let programs = programs
        .into_iter()
        .map(|((_, _, name), (pids, remote, listening))| NetProgram {
            name,
            pids: pids.into_iter().collect(),
            remote: remote.into_iter().collect(),
            listening: listening.into_iter().collect(),
        });
    programs.collect()
}

/// Lists the sockets, and remembers what is not likely to change.
///
/// Reading everything takes about a hundred times as long as finding out that nothing happened.
pub struct Sampler {
    counters: Counters,
    tcp: Vec<Socket>,
    owners: Owners,
    /// When everything was last read anew.
    renewed: Option<Instant>,
}

impl Default for Sampler {
    fn default() -> Self {
        Self {
            counters: Counters::open(),
            tcp: Vec::new(),
            owners: Owners::default(),
            renewed: None,
        }
    }
}

impl Sampler {
    /// The programs among these processes with sockets that reach beyond this computer.
    /// `pids` is sorted.
    pub fn read(
        &mut self,
        pids: &[u32],
        name_of: impl Fn(u32) -> Option<String>,
    ) -> io::Result<Vec<NetProgram>> {
        let renew = self.renewed.is_none_or(|then| then.elapsed() >= TRUST);
        if renew {
            self.owners.known.clear();
            self.renewed = Some(Instant::now());
        }
        let someone_left = self.owners.forget_all_but(pids);
        // `|` and not `||`: the counters have to be read every time.
        if self.counters.have_changed() | renew | someone_left {
            self.tcp = read_tables(Protocol::Tcp, ["/proc/net/tcp", "/proc/net/tcp6"])?;
        }
        // These are small, and nothing tells when one socket has taken the place of another.
        let udp = read_tables(Protocol::Udp, ["/proc/net/udp", "/proc/net/udp6"])?;

        let me = getuid();
        let sockets = || self.tcp.iter().chain(&udp);
        // The programs of other users are out of sight. Now and then one of ours has their socket.
        let visible = sockets().filter(|s| renew || me.is_root() || s.user == me.as_raw());
        self.owners.find(visible.map(|socket| socket.inode), pids);
        let owned = sockets().map(|socket| (self.owners.of(socket), socket.end.clone()));
        Ok(by_program(owned, name_of))
    }
}

/// Which process has which socket. Finding out means to look at every open file.
#[derive(Default)]
struct Owners {
    /// inode -> pid. None: nobody we can see has it.
    known: HashMap<u64, Option<u32>>,
    /// Sockets whose owner wasn't there last time. It may have been too new.
    missed: HashSet<u64>,
}

impl Owners {
    fn of(&self, socket: &Socket) -> Option<u32> {
        self.known.get(&socket.inode).copied().flatten()
    }

    /// Returns whether there were any others.
    fn forget_all_but(&mut self, pids: &[u32]) -> bool {
        let before = self.known.len();
        self.known
            .retain(|_, pid| pid.is_none_or(|pid| pids.binary_search(&pid).is_ok()));
        self.known.len() < before
    }

    /// Looks for the processes that have these sockets open, as far as they aren't known.
    fn find(&mut self, inodes: impl Iterator<Item = u64>, pids: &[u32]) {
        let mut wanted: HashSet<u64> = inodes.collect();
        wanted.retain(|inode| !self.known.contains_key(inode));
        // Programs that have connections are the most likely to open another one. After those the
        // newest process first: when several share a socket, it is the one that works with it.
        let online: BTreeSet<u32> = self.known.values().copied().flatten().collect();
        let others = pids.iter().rev().filter(|pid| !online.contains(pid));
        for &pid in online.iter().rev().chain(others) {
            if wanted.is_empty() {
                break;
            }
            each_open_file(Path::new("/proc"), pid, |file| {
                if let Some(inode) = parse_inode(file).filter(|inode| wanted.remove(inode)) {
                    self.known.insert(inode, Some(pid));
                }
            });
        }
        // Some processes don't let anyone see their files. Give up on those after the second time.
        let (hopeless, missed): (HashSet<u64>, _) = wanted
            .into_iter()
            .partition(|inode| self.missed.contains(inode));
        self.known
            .extend(hopeless.into_iter().map(|inode| (inode, None)));
        self.missed = missed;
    }
}

fn read_tables(protocol: Protocol, paths: [&str; 2]) -> io::Result<Vec<Socket>> {
    let mut room = vec![0; ROOM];
    let mut sockets = Vec::new();
    for path in paths {
        let mut table = match File::open(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue, // IPv6 is switched off
            table => table?,
        };
        let mut length = 0;
        loop {
            if length == room.len() {
                room.resize(2 * length, 0);
            }
            match table.read(&mut room[length..])? {
                0 => break,
                more => length += more,
            }
        }
        let table = str::from_utf8(&room[..length]).map_err(io::Error::other)?;
        sockets.extend(parse_table(protocol, table));
    }
    Ok(sockets)
}

/// The kernel's counters of TCP connections. When they stand still, so does the list.
struct Counters {
    files: Vec<Live>,
    last: Vec<u64>,
}

impl Counters {
    fn open() -> Self {
        let paths = [
            "/proc/net/snmp",
            "/proc/net/sockstat",
            "/proc/net/sockstat6",
        ];
        Self {
            files: paths
                .iter()
                .filter_map(|path| Live::open(path).ok())
                .collect(),
            last: Vec::new(),
        }
    }

    /// Whether anything has changed since the last call. The first time everything has.
    fn have_changed(&mut self) -> bool {
        let mut room = Vec::new();
        let mut counters = Vec::new();
        for file in &self.files {
            let text = file.read_all(&mut room).unwrap_or_default();
            counters.extend(parse_counters(str::from_utf8(text).unwrap_or_default()));
        }
        let changed = counters.is_empty() || counters != self.last;
        self.last = counters;
        changed
    }
}

/// How many connections were opened, accepted, refused and cut, and how many there are, from
/// /proc/net/snmp. How many sockets are in use and left over, from /proc/net/sockstat.
fn parse_counters(text: &str) -> Vec<u64> {
    let mut counters = Vec::new();
    for line in text.lines() {
        let Some((name, values)) = line.split_once(": ") else {
            continue;
        };
        let values = values.split(' ');
        match name {
            // The first of the two lines with this name has the headings, which aren't numbers.
            "Tcp" => counters.extend(
                values
                    .skip(4)
                    .take(5)
                    .filter_map(|value| value.parse::<u64>().ok()),
            ),
            // "inuse 6 orphan 0 tw 0": the last one doesn't matter, those have lost their program.
            "TCP" | "TCP6" => {
                counters.extend(values.take(4).filter_map(|value| value.parse::<u64>().ok()))
            }
            _ => {}
        }
    }
    counters
}

#[cfg(test)]
mod tests;

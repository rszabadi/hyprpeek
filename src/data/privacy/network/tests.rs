use std::net::{TcpListener, TcpStream, UdpSocket};
use std::os::fd::OwnedFd;
use std::process::{self, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::super::super::testing::{Folder, Running};
use super::*;

const HEADINGS: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
const NOBODY: &str = "00000000:0000";
const CONNECTED: &str = "01";
const TIME_WAIT: &str = "06";
const CLOSED: &str = "07";

/// A file of /proc/net, with the columns the kernel prints.
fn table(sockets: &[(&str, &str, &str, u64)]) -> String {
    let row = |(own, peer, state, inode): &(&str, &str, &str, u64)| {
        format!(
            "   0: {own} {peer} {state} 00000000:00000000 00:00000000 00000000  1000        0 {inode} 1 0000000000000000 100 0 0 10 0\n"
        )
    };
    HEADINGS.to_owned() + &sockets.iter().map(row).collect::<String>()
}

fn addresses(addresses: &[&str]) -> Vec<SocketAddr> {
    addresses
        .iter()
        .map(|address| address.parse().unwrap())
        .collect()
}

#[test]
#[cfg(target_endian = "little")] // these addresses are written the way such a machine does
fn sockets_are_grouped_by_program_without_loopback() {
    let here = "0501A8C0:C350"; // 192.168.1.5:50000
    let here6 = "B80D0120000000000000000005000000:C350";
    let nobody6 = "00000000000000000000000000000000:0000";
    let tcp = table(&[
        (here, "22D8B85D:01BB", CONNECTED, 1),
        (here, "22D8B85D:01BB", CONNECTED, 2), // a second connection to the same place
        (here, "0100007F:1538", CONNECTED, 3),
        ("00000000:1F90", NOBODY, LISTENING, 4),
        ("0100007F:0277", NOBODY, LISTENING, 5), // only reachable from this machine
        ("00000000:9C40", NOBODY, CLOSED, 6),    // bound but not listening
        (here, "08080808:0035", TIME_WAIT, 0),   // closed a moment ago: no process has it any more
    ]);
    let tcp6 = table(&[
        (here6, "00470626000000000000000011110000:01BB", CONNECTED, 7),
        (here6, "0000000000000000FFFF000022D8B85D:0050", CONNECTED, 8), // IPv4 through an IPv6 socket
        (here6, "0000000000000000FFFF00000100007F:1538", CONNECTED, 9),
        (
            "00000000000000000000000001000000:1770",
            "00000000000000000000000001000000:1771",
            CONNECTED,
            10,
        ),
        (
            "00000000000000000000000000000000:0016",
            nobody6,
            LISTENING,
            11,
        ),
    ]);
    let udp = table(&[("00000000:14E9", NOBODY, CLOSED, 12)]);
    let sockets = [
        parse_table(Protocol::Tcp, &tcp),
        parse_table(Protocol::Tcp, &tcp6),
        parse_table(Protocol::Udp, &udp),
    ];

    let owner = |inode| match inode {
        1 | 2 | 3 | 7 | 8 | 9 => Some(10),
        4 | 5 | 6 | 12 => Some(20),
        10 => Some(30),
        _ => None, // another user's
    };
    let sockets = sockets.concat().into_iter();
    let owned = sockets.map(|socket| (owner(socket.inode), socket.end));
    let expected = [
        NetProgram {
            name: Some("browser".into()),
            pids: vec![10],
            remote: addresses(&[
                "93.184.216.34:80",
                "93.184.216.34:443",
                "[2606:4700::1111]:443",
            ]),
            listening: vec![],
        },
        NetProgram {
            name: Some("pid 20".into()),
            pids: vec![20],
            remote: vec![],
            listening: vec![(Protocol::Tcp, 8080), (Protocol::Udp, 5353)],
        },
        NetProgram {
            name: None,
            pids: vec![],
            remote: vec![],
            listening: vec![(Protocol::Tcp, 22)],
        },
    ];
    let name_of = |pid| (pid == 10).then(|| "browser".to_owned());
    assert_eq!(by_program(owned, name_of), expected);
}

#[test]
fn processes_with_one_name_are_one_program() {
    let [first, second, third] =
        [0, 1, 2].map(|i| addresses(&["1.1.1.1:443", "8.8.8.8:53", "9.9.9.9:443"])[i]);
    let sockets = [
        (Some(11), End::Connected(second)),
        (Some(11), End::Connected(first)),
        (Some(11), End::Open(Protocol::Udp, 5353)),
        (Some(10), End::Connected(first)),
        (None, End::Connected(third)),
        (Some(20), End::Open(Protocol::Tcp, 22)),
    ];
    let name_of = |pid| Some(if pid == 20 { "Sshd" } else { "steamwebhelper" }.to_owned());
    let programs = by_program(sockets, name_of);

    let names: Vec<_> = programs
        .iter()
        .map(|program| program.name.as_deref())
        .collect();
    assert_eq!(names, [Some("Sshd"), Some("steamwebhelper"), None]);
    assert_eq!(programs[1].pids, [10, 11]);
    assert_eq!(programs[1].remote, [first, second]);
    assert_eq!(programs[1].listening, [(Protocol::Udp, 5353)]);
    assert_eq!(programs[2].remote, [third]);
}

#[test]
fn broken_lines_are_left_out() {
    for line in [
        "",
        "0:",
        "0: 0100007F 0:0",
        "0: zz:1 00000000:0000 0A",
        "   0: 00000000:0016 00000000:0000 0A",
    ] {
        assert_eq!(parse_socket(Protocol::Tcp, line), None, "{line}");
    }
    assert_eq!(parse_inode(b"socket:[4711]"), Some(4711));
    assert_eq!(parse_inode(b"pipe:[4711]"), None);
}

#[test]
fn a_table_can_be_missing() {
    let folder = Folder::new();
    let one = table(&[("00000000:1F90", NOBODY, "0A", 4711)]);
    let path = folder.write("tcp", &one);
    let read = |paths| read_tables(Protocol::Tcp, paths).unwrap().len();

    assert_eq!(read([path.to_str().unwrap(), "/nowhere"]), 1); // IPv6 is switched off
    assert_eq!(read(["/nowhere"; 2]), 0);
}

#[test]
fn counters_are_the_ones_that_connections_change() {
    let snmp = "Ip: Forwarding DefaultTTL\nIp: 1 64\n\
        Tcp: RtoAlgorithm RtoMin RtoMax MaxConn ActiveOpens PassiveOpens AttemptFails EstabResets CurrEstab InSegs\n\
        Tcp: 1 200 120000 -1 4442 28 68 470 4 1587988\nUdp: InDatagrams\nUdp: 5\n";
    let sockstat =
        "sockets: used 531\nTCP: inuse 6 orphan 1 tw 9 alloc 7 mem 66\nUDP: inuse 3 mem 0\n";

    assert_eq!(parse_counters(snmp), [4442, 28, 68, 470, 4]);
    assert_eq!(parse_counters(sockstat), [6, 1]);
    assert_eq!(parse_counters("TCP6: inuse 1\nUDP6: inuse 0\n"), [1]);
    assert_eq!(Counters::open().files.len(), 3);
}

// --- with real sockets -----------------------------------------------------------------

/// What a process listens on, according to the sampler.
fn ports(sampler: &mut Sampler, pids: &[u32], pid: u32) -> Vec<(Protocol, u16)> {
    let mut pids = pids.to_vec();
    pids.sort_unstable();
    let name_of = |pid: u32| Some(pid.to_string());
    let programs = sampler.read(&pids, name_of).unwrap();
    let mine = programs.into_iter().find(|program| program.pids == [pid]);
    mine.map(|program| program.listening).unwrap_or_default()
}

/// For the tests that open sockets, one after the other. A socket that opens while another one
/// closes looks as if nothing had changed.
fn wait_for_the_others() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn listen() -> (TcpListener, (Protocol, u16)) {
    let listener = TcpListener::bind("0.0.0.0:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, (Protocol::Tcp, port))
}

/// A program with this socket as its input.
fn hand_over(listener: TcpListener) -> Running {
    let input = Stdio::from(OwnedFd::from(listener));
    Running::spawn(Command::new("sleep").arg("60").stdin(input))
}

#[test]
fn sockets_show_up_when_they_are_opened_and_leave_when_they_are_closed() {
    let _turn = wait_for_the_others();
    let me = process::id();
    let mut sampler = Sampler::default();
    ports(&mut sampler, &[me], me);
    let mut works = || {
        let udp = UdpSocket::bind("0.0.0.0:0").unwrap();
        let udp_port = (Protocol::Udp, udp.local_addr().unwrap().port());
        let (tcp, tcp_port) = listen();
        let open = ports(&mut sampler, &[me], me);
        drop((udp, tcp));
        let closed = ports(&mut sampler, &[me], me);
        [udp_port, tcp_port].map(|port| (open.contains(&port), closed.contains(&port)))
            == [(true, false); 2]
    };

    // Another program may open or close one at the same moment, but not every time.
    assert!((0..50).any(|_| works()));
}

#[test]
fn connections_to_this_computer_are_left_out() {
    let _turn = wait_for_the_others();
    let (listener, (_, port)) = listen();
    let _connection = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let _other_end = listener.accept().unwrap();
    let programs = Sampler::default().read(&[process::id()], |_| None).unwrap();

    let mut remote = programs.iter().flat_map(|program| &program.remote);
    assert!(remote.all(|address| !address.ip().is_loopback()));
}

#[test]
fn a_socket_that_was_handed_on_belongs_to_the_other_process() {
    let _turn = wait_for_the_others();
    let me = process::id();
    let mut sampler = Sampler::default();
    let (listener, port) = listen();
    assert!(ports(&mut sampler, &[me], me).contains(&port));

    let child = hand_over(listener);
    sampler.renewed = Instant::now().checked_sub(TRUST);
    assert_eq!(ports(&mut sampler, &[me, child.pid()], child.pid()), [port]);
    assert!(!ports(&mut sampler, &[me, child.pid()], me).contains(&port));
}

#[test]
fn a_socket_stays_when_one_of_its_processes_leaves() {
    let _turn = wait_for_the_others();
    let mut sampler = Sampler::default();
    let (listener, port) = listen();
    let copy = listener.try_clone().unwrap();
    let mut both = [hand_over(listener), hand_over(copy)].map(|child| (child.pid(), child));
    both.sort_by_key(|(pid, _)| *pid);
    let [(first, _first), (second, last)] = both;
    // The newest one is shown when there are several.
    assert_eq!(ports(&mut sampler, &[first, second], second), [port]);
    assert_eq!(ports(&mut sampler, &[first, second], first), []);

    drop(last);
    assert_eq!(ports(&mut sampler, &[first], first), [port]);
}

#[test]
fn a_socket_without_a_visible_owner_is_looked_for_twice() {
    let mut owners = Owners::default();
    let me = [process::id()];
    let nobodys = u64::MAX;

    owners.find([nobodys].into_iter(), &me);
    assert!(owners.missed.contains(&nobodys) && owners.known.is_empty());
    owners.find([nobodys].into_iter(), &me);
    assert_eq!(owners.known.get(&nobodys), Some(&None));
    owners.find([nobodys].into_iter(), &me);
    assert!(owners.missed.is_empty());
}

//! The game after the room's Start, over UDP in the original's sealed datagrams
//! (`notes/network_transport.md` 2, `notes/neoee_host.md` 2 to 5,
//! `notes/neoee_join.md` 3 to
//! 7): the host's socket on the game port (33334) with every peer that writes to it, and a
//! joiner's socket to its host. The protocol is `lockstep::original_server` (the host) and
//! `lockstep::original_guest` (the joiner); this is only the sockets and the clock, shared by
//! the app's LAN game and the tools.

use crate::history::History;
use crate::weather::Weather;
use lockstep::original::{KEY_BYTE_MAX, KeyTable, crypt, key_table, seal};
use lockstep::original_engine::{CONNECTION_RESPONSE, RECONNECTION_RESPONSE};
use lockstep::original_guest::{self, Guest, Outbox as Datagrams};
use lockstep::original_join::Step;
use lockstep::original_server::{self as server, Heard, Outbox, Server, To};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Instant;

/// The most datagrams one poll reads.
const DATAGRAMS_PER_POLL: u32 = 64;
/// The most peers the host's socket keeps.
const PEERS_MAX: usize = 64;
/// The largest datagram read.
const DATAGRAM_BYTES_MAX: usize = 2048;

/// The sealing state of one socket: the key table and the last key byte used.
struct Seal {
    table: KeyTable,
    key: u8,
}

impl Seal {
    fn new() -> Seal {
        let seal = Seal { table: key_table(), key: 0 };
        assert_eq!(seal.key, 0, "no datagram sealed yet");
        assert!(seal.table.iter().any(|b| *b != 0), "a key table");
        seal
    }

    /// `datagram` sealed with the next key byte (1 to `KEY_BYTE_MAX`, as the original cycles
    /// them) in its first byte.
    fn sealed(&mut self, datagram: &[u8]) -> Vec<u8> {
        self.key = self.key % KEY_BYTE_MAX + 1;
        let mut sealed = datagram.to_vec();
        seal(&self.table, self.key, &mut sealed);
        assert!((1..=KEY_BYTE_MAX).contains(&self.key), "a key byte");
        assert_eq!(sealed.first(), Some(&self.key), "the key byte in the clear");
        assert_eq!(sealed.len(), datagram.len(), "sealed in place");
        sealed
    }
}

/// Milliseconds since `last`, which becomes now.
fn since(last: &mut Instant) -> u32 {
    let elapsed = u32::try_from(last.elapsed().as_millis()).unwrap_or(u32::MAX);
    *last = Instant::now();
    assert!(last.elapsed().as_secs() < 1, "just now");
    elapsed
}

/// Sends `sealed` to `target`, through the test's `weather` if any. A lost datagram is the
/// protocol's to repeat.
fn send(socket: &UdpSocket, weather: &mut Option<Weather>, target: SocketAddr, sealed: &[u8]) {
    let copies = weather.as_mut().map_or(1, |weather| weather.copies(target, sealed));
    for _ in 0..copies {
        let _ = socket.send_to(sealed, target);
    }
    assert!(copies <= 2, "twice at most");
    assert!(!sealed.is_empty(), "a datagram");
}

/// The time since the last call: the machine's, or what the test's `weather` says, with the
/// datagrams it held back that long sent.
fn passed(socket: &UdpSocket, weather: &mut Option<Weather>, last: &mut Instant) -> u32 {
    let elapsed = since(last);
    let Some(weather) = weather else { return elapsed };
    let (told, due) = weather.due();
    for (target, sealed) in due {
        let _ = socket.send_to(&sealed, target);
        assert!(!sealed.is_empty(), "a datagram");
    }
    assert!(told < 1 << 24, "a short while");
    told
}

/// The host's game socket: the server, and every peer that wrote to it by handle.
pub struct Hosted {
    socket: UdpSocket,
    seal: Seal,
    peers: Vec<SocketAddr>,
    pub server: Box<Server<'static>>,
    last: Instant,
    /// What went over the socket lately, for an out of sync.
    pub history: History,
    /// A test's trouble and clock.
    pub weather: Option<Weather>,
}

impl std::fmt::Debug for Hosted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        assert!(self.peers.len() <= PEERS_MAX, "bounded");
        assert!(self.server.config().version.len() < 64, "a version string");
        f.debug_struct("Hosted").field("peers", &self.peers).finish_non_exhaustive()
    }
}

impl Hosted {
    /// The game socket on `port` of every interface (0: any free port, for tests) for
    /// `server`.
    pub fn open(server: Box<Server<'static>>, port: u16) -> Result<Hosted, String> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))
            .map_err(|e| format!("UDP {port}: {e}"))?;
        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        let hosted = Hosted {
            socket,
            seal: Seal::new(),
            peers: Vec::new(),
            server,
            last: Instant::now(),
            history: History::default(),
            weather: None,
        };
        assert!(hosted.peers.is_empty(), "nobody yet");
        assert!(port == 0 || hosted.port() == port, "the port asked for");
        Ok(hosted)
    }

    /// The port the socket listens on.
    pub fn port(&self) -> u16 {
        let port = self.socket.local_addr().map_or(0, |a| a.port());
        assert!(self.peers.len() <= PEERS_MAX, "bounded");
        assert!(port != 0, "a bound socket");
        port
    }

    /// Sends what the server wrote.
    pub fn send(&mut self, out: &Outbox) {
        for (to, datagram) in out.iter() {
            let targets: Vec<SocketAddr> = match to {
                To::Peer(peer) => self.peers.get(peer as usize).copied().into_iter().collect(),
                To::Slots(mask) => (1..=server::CLIENT_SLOTS)
                    .filter(|s| mask & (1 << s) != 0)
                    .filter_map(|s| self.server.peer(s))
                    .filter_map(|p| self.peers.get(p as usize).copied())
                    .collect(),
            };
            for target in targets {
                self.history.sent(target, datagram);
                let sealed = self.seal.sealed(datagram);
                send(&self.socket, &mut self.weather, target, &sealed);
            }
        }
        assert!(out.count <= server::OUTBOX_DATAGRAMS, "a bounded outbox");
        assert!(self.peers.len() <= PEERS_MAX, "bounded");
    }

    /// The leaving host's last tick again, to whoever still lacks it
    /// ([`Server::repeat_farewell`]).
    pub fn repeat_farewell(&mut self) {
        let mut out = Outbox::default();
        self.server.repeat_farewell(&mut out);
        self.send(&out);
        assert!(out.count <= server::OUTBOX_DATAGRAMS, "a bounded outbox");
        assert!(!self.server.told_gone() || out.count == 0, "nothing once all know");
    }

    /// One poll: every datagram that arrived, then the time since the last poll. What the
    /// server reported, in order, with any datagram it dropped and why.
    pub fn poll(&mut self) -> (Vec<Heard>, Vec<String>) {
        let (mut heard, mut dropped) = (Vec::new(), Vec::new());
        let mut buffer = [0u8; DATAGRAM_BYTES_MAX];
        for _ in 0..DATAGRAMS_PER_POLL {
            let Some((length, from)) = crate::next_datagram(&self.socket, &mut buffer) else {
                break;
            };
            if length < 4 || self.weather.as_ref().is_some_and(|w| w.cut) {
                continue;
            }
            let peer = self.peer(from);
            let datagram = &mut buffer[..length];
            crypt(&self.seal.table, datagram);
            self.history.received(from, datagram);
            let text = from.ip().to_string();
            let mut out = Outbox::default();
            match self.server.receive(peer, datagram, text.as_bytes(), &mut out) {
                Ok(mut h) => {
                    crate::guest_port::mark(&mut self.server, &mut h, from);
                    heard.push(h);
                }
                Err(e) => dropped.push(format!("{from}: {e:?}")),
            }
            self.send(&out);
        }
        let elapsed = passed(&self.socket, &mut self.weather, &mut self.last);
        let mut out = Outbox::default();
        heard.push(self.server.elapse(elapsed, &mut out));
        self.send(&out);
        assert!(heard.len() <= DATAGRAMS_PER_POLL as usize + 1, "bounded");
        assert!(!heard.is_empty(), "the elapse's report at least");
        (heard, dropped)
    }

    /// The peer handle of `from`, a new one for an address not seen.
    fn peer(&mut self, from: SocketAddr) -> u32 {
        let at = match self.peers.iter().position(|p| *p == from) {
            Some(at) => at,
            None if self.peers.len() < PEERS_MAX => {
                self.peers.push(from);
                self.peers.len() - 1
            }
            None => PEERS_MAX,
        };
        assert!(at <= PEERS_MAX, "a peer or the overflow handle");
        assert!(self.peers.len() <= PEERS_MAX, "bounded");
        u32::try_from(at).expect("bounded")
    }

    /// The address of the peer with handle `peer`.
    pub fn address(&self, peer: u32) -> Option<SocketAddr> {
        let address = self.peers.get(peer as usize).copied();
        assert!(address.is_none() || (peer as usize) < self.peers.len(), "a known handle");
        assert!(address.is_some() || peer as usize >= self.peers.len(), "every handle known");
        address
    }
}

/// A joiner's game socket: the guest, and its host's address, adopting whatever port the
/// host answers from (NeoEE binds its game socket through `neoee.dll!punch_hole`,
/// `notes/neoee.md` 3).
pub struct Joined {
    socket: UdpSocket,
    seal: Seal,
    pub host: IpAddr,
    pub peer: SocketAddr,
    pub game_port: u16,
    pub guest: Box<Guest<'static>>,
    last: Instant,
    /// When the host last wrote, or the socket was opened.
    heard: Instant,
    /// What went over the socket lately, for an out of sync.
    pub history: History,
    /// A test's trouble and clock.
    pub weather: Option<Weather>,
    /// A test's: this joiner is numbered as an original host would (`crate::numbering`).
    pub from_zero: bool,
}

impl std::fmt::Debug for Joined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        assert_eq!(self.peer.ip(), self.host, "the host's address");
        assert!(self.game_port != 0, "a game port");
        f.debug_struct("Joined").field("peer", &self.peer).finish_non_exhaustive()
    }
}

impl Joined {
    /// A socket on a port of [`crate::guest_port::OWN_PORTS`] to the host at `host`'s
    /// game port `port`, for `guest`.
    pub fn open(guest: Box<Guest<'static>>, host: IpAddr, port: u16) -> Result<Joined, String> {
        let socket = crate::guest_port::socket().map_err(|e| e.to_string())?;
        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        let peer = SocketAddr::new(host, port);
        let (seal, last) = (Seal::new(), Instant::now());
        let (weather, from_zero) = (None, false);
        let joined = Joined {
            socket,
            seal,
            host,
            peer,
            game_port: port,
            guest,
            last,
            heard: last,
            history: History::default(),
            weather,
            from_zero,
        };
        assert_eq!(joined.peer.ip(), host, "the host's address");
        assert!(port != 0, "a game port");
        Ok(joined)
    }

    /// A test's guest writes from any port the system gives, as NeoEE's does, so that a host
    /// marks it ([`crate::guest_port::mark`]). Before its first request only.
    pub fn write_from_any_port(&mut self) -> Result<(), String> {
        let own = crate::guest_port::OWN_PORTS.contains(&self.port());
        if own {
            assert!(self.guest.seat().is_none(), "before it is admitted");
            let any = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| e.to_string())?;
            any.set_nonblocking(true).map_err(|e| e.to_string())?;
            self.socket = any;
        }
        assert!(self.port() != 0, "bound");
        Ok(())
    }

    /// Sends what the guest wrote to the host.
    pub fn send(&mut self, out: &Datagrams) {
        for datagram in out.iter() {
            let mut datagram = datagram.to_vec();
            if self.from_zero {
                crate::numbering::to_host(&mut datagram);
            }
            self.history.sent(self.peer, &datagram);
            let sealed = self.seal.sealed(&datagram);
            send(&self.socket, &mut self.weather, self.peer, &sealed);
        }
        assert!(out.count <= original_guest::OUTBOX_DATAGRAMS, "a bounded outbox");
        assert_eq!(self.peer.ip(), self.host, "to the host");
    }

    /// The time since the last call, given to the guest (its connection requests while
    /// joining); what it sent is sent.
    pub fn elapse(&mut self) -> (u32, Step) {
        let elapsed = passed(&self.socket, &mut self.weather, &mut self.last);
        let mut out = Datagrams::default();
        let step = self.guest.elapse(elapsed, &mut out);
        self.send(&out);
        assert!(out.count <= original_guest::OUTBOX_DATAGRAMS, "bounded");
        assert!(elapsed < u32::MAX || step != Step::Send || out.count > 0, "a request sent");
        (elapsed, step)
    }

    /// The port the host knows this joiner by.
    pub fn port(&self) -> u16 {
        let port = self.socket.local_addr().map_or(0, |a| a.port());
        assert!(port != 0, "a bound socket");
        assert_eq!(self.peer.ip(), self.host, "the host's address");
        port
    }

    /// The next opened datagram from the host's address and port, as `NPIMReceive`
    /// (tcp:10002372) drops any other: another game on the host's machine may write to a port
    /// the system gave this joiner after one of its own. An answer to the joiner's request may
    /// come from another port, which is the host's from then on; whether it did.
    /// **[port: NeoEE's client asks its DLL for the host's port, `notes/neoee.md` 3]**.
    pub fn receive(&mut self) -> Option<(Vec<u8>, bool)> {
        let mut buffer = [0u8; DATAGRAM_BYTES_MAX];
        for _ in 0..DATAGRAMS_PER_POLL {
            let (length, source) = crate::next_datagram(&self.socket, &mut buffer)?;
            if source.ip() != self.host
                || length < 4
                || self.weather.as_ref().is_some_and(|w| w.cut)
            {
                continue;
            }
            let datagram = &mut buffer[..length];
            crypt(&self.seal.table, datagram);
            let answer = matches!(datagram[1], CONNECTION_RESPONSE | RECONNECTION_RESPONSE);
            let moved = source != self.peer;
            if moved && !(answer && self.guest.awaits_answer()) {
                if std::env::var_os("WON_TRACE").is_some() {
                    eprintln!("not the host {}: {source} {:02x?}", self.peer, &datagram[1..]);
                }
                continue;
            }
            self.peer = source;
            self.heard = Instant::now();
            self.history.received(source, datagram);
            if self.from_zero {
                crate::numbering::from_host(datagram);
            }
            assert!(datagram.len() >= 4, "a header");
            assert_eq!(self.peer, source, "locked on the host");
            return Some((datagram.to_vec(), moved));
        }
        None
    }

    /// How long the host has written nothing.
    pub fn quiet(&self) -> std::time::Duration {
        let quiet = self.heard.elapsed();
        assert!(self.game_port != 0, "a game port");
        assert_eq!(self.peer.ip(), self.host, "the host's address");
        quiet
    }

    /// Points the socket at a new host (a migration's chosen peer) on the game port.
    pub fn redirect(&mut self, host: IpAddr) {
        self.host = host;
        self.peer = SocketAddr::new(host, self.game_port);
        assert_eq!(self.peer.ip(), host, "the new host");
        assert!(self.game_port != 0, "a game port");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sealing cycles the key byte from 1, writes it in the first byte, and opening gives the
    /// datagram back.
    #[test]
    fn datagrams_are_sealed_with_cycling_keys() {
        let mut seal = Seal::new();
        let mut first = seal.sealed(&[0, 2, 3, 4]);
        assert_eq!((seal.key, first[0]), (1, 1));
        crypt(&seal.table, &mut first);
        assert_eq!(&first[1..], &[2, 3, 4]);
        for _ in 0..KEY_BYTE_MAX {
            let _ = seal.sealed(&[0; 4]);
        }
        assert_eq!(seal.key, 1, "wrapped past the last key");
    }

    /// A joiner hears its host alone: the answer to its request may come from another port of
    /// the host's machine and makes that port the host's; after it, another game's ticks from
    /// the same machine are dropped, and its answers too, while the host's are read.
    #[test]
    fn a_joiner_hears_no_other_game_on_its_hosts_machine() {
        let local = (Ipv4Addr::LOCALHOST, 0);
        let [asked, host, other] = [0; 3].map(|_| UdpSocket::bind(local).unwrap());
        let config = original_guest::Config {
            name: b"Probe",
            version: b"v2.00.3750",
            content: 1,
            behind_firewall: true,
            attempts: 5,
            neoee: true,
        };
        let port = asked.local_addr().unwrap().port();
        let guest = Box::new(Guest::new(config));
        let mut joined = Joined::open(guest, Ipv4Addr::LOCALHOST.into(), port).unwrap();
        let to = (Ipv4Addr::LOCALHOST, joined.port());
        let mut seal = Seal::new();
        let mut write = |from: &UdpSocket, datagram: &[u8]| {
            from.send_to(&seal.sealed(datagram), to).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let tick = [0, 0x26, 0xff, 0xfe, 0x88, 0x13, 0, 0, 7, 20, 0, 0, 0];
        let mut accept = vec![0, 0x23, 0xff, 0xfe, 1, 0, 0, 0, 1, 1, 1, 0, 0, 0, 12, 0, 0, 0];
        accept.extend_from_slice(b"v2.00.3750\0\0");
        joined.elapse();
        write(&other, &tick);
        assert!(joined.receive().is_none(), "no answer to a request");
        assert_eq!(joined.peer.port(), port, "still asking the same host");
        write(&host, &accept);
        let (answer, moved) = joined.receive().expect("the answer");
        assert!(moved, "from another port");
        joined.guest.receive(&answer, &mut Datagrams::default()).unwrap();
        assert!(joined.guest.seat().is_some(), "admitted");
        write(&other, &tick);
        write(&other, &accept);
        assert!(joined.receive().is_none(), "another game's");
        assert_eq!(joined.peer, host.local_addr().unwrap(), "the host's still");
        write(&other, &tick);
        write(&host, &tick);
        let (heard, moved) = joined.receive().expect("the host's tick, past the other's");
        assert_eq!((&heard[1..], moved), (&tick[1..], false));
    }
}

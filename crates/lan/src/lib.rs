//! The original's WON LAN lobby over real sockets (`notes/network_transport.md` 3a and 3b,
//! `notes/neoee_host.md`), shared by the game's executable (`crates/app`, its LAN screens)
//! and
//! the tools (`cargo lan`). The protocol is `lockstep::original_won` (the host),
//! `lockstep::original_won_join` (the joiner) and `lockstep::original`'s broadcasts and pings;
//! this crate is only the sockets and the clock, the edge: it reads the OS and never decides
//! what the lobby means.
//!
//! - UDP 8585 (`LanBroadcastPort`): browsers ask "who is hosting?"; a host answers the asker
//!   with its game in full and broadcasts "still here" every 15 s.
//! - UDP 33336 (`LobbyPort`): pings, answered with the summary and the details.
//! - TCP 33336: the lobby connection, frames of a length, a type and a body.
//! - TCP 33335 (`EEFileTransferPort`): the room's scenario or saved game, sent as it is.
//!
//! # Modules
//!
//! - `browse`: the games on the LAN, found as a browser finds them.
//! - `details`: a listed game's details, asked of its host with a ping.
//! - `game`: the game after Start on UDP: the host's game socket and a joiner's.
//! - `guest_port`: the UDP ports the port's guests write from, by which a port host knows them.
//! - `history`: what a game socket sent and received lately, told at an out of sync.
//! - `host`: a hosted lobby: its sockets, its connections and the host's state machine.
//! - `join`: a joiner's lobby connection.
//! - `networks`: the machine's networks: broadcasts on each, and the address a host gives out.
//! - `numbering`: the original host's slot numbers on the port's host's datagrams, for tests.
//! - `transfer`: the room's game file over TCP: the host's server and a joiner's download.
//! - `weather`: seeded trouble and a told clock for the game's sockets, for tests.

pub mod browse;
pub mod details;
pub mod game;
pub mod guest_port;
pub mod history;
pub mod host;
pub mod join;
pub mod networks;
pub mod numbering;
pub mod transfer;
pub mod weather;

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};

/// Whether the system refused a broadcast just sent: macOS 15 and later answer "no route to
/// host" to a program not allowed on the local network (System Settings, Privacy & Security,
/// Local Network), and keep everyone's 255.255.255.255 broadcasts from it too, so it neither
/// finds a game nor is found. Measured on macOS 27.2.1 (2026-12-20): a program run from a
/// terminal or ssh is allowed by itself, the same one started on its own is not.
pub(crate) fn refused(sent: &std::io::Result<usize>) -> bool {
    let refused = sent.as_ref().is_err_and(|e| e.kind() == ErrorKind::HostUnreachable);
    assert!(!refused || sent.is_err(), "an error");
    assert!(sent.is_err() || !refused, "a broadcast sent");
    refused
}

/// The most failed reads passed over at once.
const FAILED_READS_MAX: u32 = 256;

/// The next datagram waiting at `socket`, none when there is none. Windows reports a datagram
/// sent to a closed port as a failed read of the sender's socket (`WSAECONNRESET`), and one
/// longer than `buffer` as another (`WSAEMSGSIZE`): neither says anything of the datagrams
/// behind it, so a joiner whose program ended must not keep the host from hearing the others.
pub(crate) fn next_datagram(socket: &UdpSocket, buffer: &mut [u8]) -> Option<(usize, SocketAddr)> {
    assert!(!buffer.is_empty(), "room for a datagram");
    for _ in 0..FAILED_READS_MAX {
        match socket.recv_from(buffer) {
            Ok((length, from)) => {
                assert!(length <= buffer.len(), "within the buffer");
                return Some((length, from));
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => return None,
            Err(_) => {}
        }
    }
    None
}

/// The ports a lobby uses: the browsers' broadcast port (UDP 8585) and the lobby's own (UDP
/// and TCP 33336). The original's are fixed; tests take free ones, so that they never meet
/// another program's lobby or each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ports {
    pub broadcast: u16,
    pub lobby: u16,
}

impl Ports {
    /// The original's ports.
    pub const ORIGINAL: Ports = Ports {
        broadcast: lockstep::original::LAN_BROADCAST_PORT,
        lobby: lockstep::original::LOBBY_PORT,
    };

    /// Ports the OS chooses when the lobby binds them (`WonLobby::ports` then says which), for
    /// tests: bound at once and held, so no other program can take them in between.
    pub const ANY: Ports = Ports { broadcast: 0, lobby: 0 };

    /// Free ports on this machine: a UDP port for the broadcasts, and one port free for both
    /// UDP and TCP for the lobby. They are free when found but released again, so another
    /// program can take them before they are bound: a test hosting a lobby uses
    /// [`Ports::ANY`] instead.
    pub fn free() -> Result<Ports, String> {
        let udp = |port: u16| UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
        let broadcast = udp(0).and_then(|s| s.local_addr()).map_err(|e| e.to_string())?.port();
        let tcp =
            |port: u16| std::net::TcpListener::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
        for again in 0..64 {
            // The two protocols take turns at choosing, as in `host::bind_lobby`.
            let (lobby, both) = if again % 2 == 0 {
                let chosen = tcp(0).map_err(|e| e.to_string())?;
                let lobby = chosen.local_addr().map_err(|e| e.to_string())?.port();
                (lobby, udp(lobby).is_ok())
            } else {
                let chosen = udp(0).map_err(|e| e.to_string())?;
                let lobby = chosen.local_addr().map_err(|e| e.to_string())?.port();
                (lobby, tcp(lobby).is_ok())
            };
            if lobby != broadcast && both {
                let ports = Ports { broadcast, lobby };
                assert!(ports.broadcast != 0 && ports.lobby != 0, "real ports");
                assert_ne!(ports, Ports::ORIGINAL, "not the original's");
                return Ok(ports);
            }
        }
        Err("no free lobby port".to_owned())
    }
}

/// UTF-16 little-endian bytes of `text`, as the lobby's strings travel.
pub fn wide(text: &str) -> Vec<u8> {
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(bytes.len() % 2, 0, "whole units");
    assert!(bytes.len() >= text.len().min(1), "at least a unit a character");
    bytes
}

/// The game type of a game hosted from the lobby's Direct Connect page: its list is made with
/// type 3 (`FUN_00793020(3)`, the LAN list with 1), its items and their pings carry it, and a
/// host answers only its own (007d1820).
pub const DIRECT_GAME_TYPE: u8 = 3;

/// A chat line heard in a room: the sender's and the target's client ids, the relay's flags
/// (`lockstep::original_won::CHAT_WHISPER`, `CHAT_TEAM`) and the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub sender: u16,
    pub flags: u16,
    pub target: u16,
    pub text: String,
}

/// Text from UTF-16 little-endian bytes.
pub fn narrow(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
    let text = String::from_utf16_lossy(&units);
    assert!(units.len() <= bytes.len() / 2, "two bytes a unit");
    assert!(text.chars().count() <= units.len(), "at most a character a unit");
    text
}

/// A UDP socket on `port` of every interface (0: one the OS chooses), allowed to broadcast.
pub fn bind_udp(port: u16) -> Result<UdpSocket, String> {
    let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port))
        .map_err(|e| format!("binding UDP port {port}: {e}"))?;
    socket.set_broadcast(true).map_err(|e| e.to_string())?;
    let bound = socket.local_addr().map_err(|e| e.to_string())?.port();
    assert!(port == 0 || bound == port, "the port asked for");
    assert!(bound != 0, "a bound port");
    Ok(socket)
}

/// This machine's address on the LAN: the one its route out goes from (no datagram is sent).
pub fn local_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let SocketAddr::V4(address) = socket.local_addr().ok()? else { return None };
    assert!(!address.ip().is_multicast(), "a host's address");
    assert!(address.port() != 0, "bound to a port");
    (!address.ip().is_unspecified()).then(|| *address.ip())
}

/// Bytes as spaced hex pairs, for the logs.
pub fn hex_bytes(bytes: &[u8]) -> String {
    let text: String = bytes.iter().map(|b| format!("{b:02x} ")).collect();
    assert_eq!(text.len(), bytes.len() * 3, "three characters a byte");
    assert!(text.is_ascii(), "hex digits");
    text.trim_end().to_owned()
}

/// `time()`'s seconds, as the lobby's timer counts them (007cb660).
pub fn seconds_now() -> u32 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let seconds = since.as_ref().map(|d| d.as_secs()).unwrap_or(0);
    assert!(seconds < u64::from(u32::MAX) * 2, "a time the lobby counts");
    assert!(seconds > 0 || since.is_err(), "a clock past 1970, or none");
    u32::try_from(seconds).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names travel as UTF-16 and come back as they went, odd trailing bytes dropped.
    #[test]
    fn names_go_wide_and_back() {
        assert_eq!(wide("Al"), [b'A', 0, b'l', 0]);
        assert_eq!(narrow(&wide("Élan")), "Élan");
        assert_eq!(narrow(&[b'A', 0, b'B']), "A");
        assert!(seconds_now() > 1_700_000_000, "after 2023");
    }
}

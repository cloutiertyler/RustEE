//! How a port host tells the port's own guests from NeoEE's, without a byte more on the wire:
//! by the UDP port they write from (`notes/neoee_host.md` 5.2).
//!
//! NeoEE elected host with others still in the game stops for good (its autosave leaves its
//! server waiting for answers instead of reconnections), so a port host marks every guest that
//! is not the port's own as one that cannot host, with the flag the original's 0x6a already
//! carries for a player behind a firewall. The original reads that flag in the election alone
//! (0040529a), where a marked player is passed over while anyone unmarked could host.
//!
//! The original's client lets the system choose its port, which on Windows is 49152 or more;
//! the port's guest takes one of [`OWN_PORTS`] when it can. A guest of an older build, or one
//! whose port was taken or rewritten on the way, is marked too, and only passed over.

use lockstep::original_server::{Heard, Server};
use std::io::Result;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::ops::RangeInclusive;

/// The ports the port's guest writes from: below every range Windows gives out, past the
/// game's own (33334 to 33336), and enough for many games on one machine.
pub const OWN_PORTS: RangeInclusive<u16> = 33340..=33839;

const _: () = assert!(*OWN_PORTS.start() > lockstep::original::LOBBY_PORT);
const _: () = assert!(*OWN_PORTS.start() > lockstep::original::GAME_PORT);
const _: () = assert!(*OWN_PORTS.end() < 49152);

/// A socket for a guest to play from: on the first of [`OWN_PORTS`] the system gives, else, as
/// Windows may keep any of them to itself, on any port.
pub fn socket() -> Result<UdpSocket> {
    socket_among(OWN_PORTS)
}

fn socket_among(mut ports: RangeInclusive<u16>) -> Result<UdpSocket> {
    assert!(ports.clone().count() <= OWN_PORTS.count(), "a bounded search");
    let own = ports.find_map(|port| UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).ok());
    match own {
        Some(socket) => Ok(socket),
        None => UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)),
    }
}

/// Marks the player just admitted, if `heard` says one was, as one that cannot host when it
/// wrote `from` a port that is not the port's own guests'. `heard` then says whom.
pub fn mark(server: &mut Server<'_>, heard: &mut Heard, from: SocketAddr) {
    let Some((_, slot, _)) = heard.joined else { return };
    if OWN_PORTS.contains(&from.port()) || !server.pass_over(slot) {
        return;
    }
    heard.passed_over = Some(slot);
    assert!(server.peer(slot).is_some(), "a seated player");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guests on one machine each take a port of their own in the range; with no port of the
    /// range to be had, any port does.
    #[test]
    fn guests_take_their_own_ports_or_any() {
        let port = |socket: &UdpSocket| socket.local_addr().unwrap().port();
        let two = [socket().unwrap(), socket().unwrap()];
        assert_ne!(port(&two[0]), port(&two[1]));
        assert!(two.iter().all(|s| OWN_PORTS.contains(&port(s))), "{two:?}");
        let taken = port(&two[0]);
        let other = socket_among(taken..=taken).unwrap();
        assert_ne!(port(&other), taken, "taken, so any other");
    }
}

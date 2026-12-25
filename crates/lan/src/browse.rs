//! The games on the LAN, as a browser finds them (`notes/network_transport.md` 3a): "who is
//! hosting?" broadcast to UDP 8585, each host's answer (its game in full) and its "still here"
//! kept in `lockstep::original_won_join::Games`, which forgets a game silent for 30 s.
//!
//! The browser listens on UDP 8585 itself, as the original's does, to hear the hosts' "still
//! here"; when a host on the same machine holds that port it listens on a port of its own and
//! asks again every few seconds instead, since the answers come to the asker.

use crate::{bind_udp, narrow};
use lockstep::original::{
    Broadcast, LAN_BROADCAST_PORT, LOBBY_DATAGRAM_BYTES_MAX, read_broadcast, write_broadcast,
};
use lockstep::original_won::LAN_VERSION;
use lockstep::original_won_join::Games;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

/// How often the browser asks again.
const ASK_EVERY: Duration = Duration::from_secs(5);
const DATAGRAMS_PER_POLL: u32 = 64;

/// A browser: its socket, when it asked last, and the games heard.
#[derive(Debug)]
pub struct Browser {
    socket: UdpSocket,
    /// The hosts' broadcast port asked on.
    port: u16,
    asked: Option<Instant>,
    started: Instant,
    pub games: Games,
    /// The system refused the last broadcast ([`crate::refused`]).
    pub refused: bool,
    /// The networks to ask on besides the one the system prefers ([`crate::networks`]).
    pub networks: Vec<crate::networks::Network>,
}

/// A game as the list shows it: its name, its lobby's address, the people in it and its seats,
/// and whether it has started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub lobby: SocketAddr,
    pub counts: [u16; 2],
    pub in_progress: bool,
    /// Empire Earth's options 4, 0 and 2 the game broadcasts: starting epoch, game type and
    /// map type.
    pub options: [u8; 3],
    /// Bit 0 a password, bit 1 only the invited may join, bit 2 a join is asked for (007923e0).
    pub flags: u8,
}

impl Browser {
    pub fn open() -> Result<Browser, String> {
        let browser = Browser::open_on(LAN_BROADCAST_PORT)?;
        assert_eq!(browser.port, LAN_BROADCAST_PORT, "the original's port");
        assert_eq!(browser.games.count(), 0, "nothing heard yet");
        Ok(browser)
    }

    /// A browser asking on broadcast port `port` (the original's, or a test's).
    pub fn open_on(port: u16) -> Result<Browser, String> {
        let socket = match bind_udp(port) {
            Ok(socket) => socket,
            Err(_) => {
                let any = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))
                    .map_err(|e| e.to_string())?;
                any.set_broadcast(true).map_err(|e| e.to_string())?;
                any
            }
        };
        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        let now = Instant::now();
        let games = Games::new(LAN_VERSION);
        let browser = Browser {
            socket,
            port,
            asked: None,
            started: now,
            games,
            refused: false,
            networks: Vec::new(),
        };
        assert_eq!(browser.games.count(), 0, "nothing heard yet");
        assert!(browser.asked.is_none(), "not asked yet");
        Ok(browser)
    }

    /// Asks now, at the next poll (the list's Refresh).
    pub fn refresh(&mut self) {
        assert!(self.games.count() <= lockstep::original_won_join::GAMES_MAX, "bounded");
        self.asked = None;
        assert!(self.asked.is_none(), "asks at the next poll");
    }

    /// Asks when due, reads the answers, forgets the silent games; whether the list changed.
    pub fn poll(&mut self) -> bool {
        if self.asked.is_none_or(|at| at.elapsed() >= ASK_EVERY) {
            let mut ask = [0u8; 4];
            if let Ok(length) = write_broadcast(&Broadcast::Solicit, &mut ask) {
                let asking = (&ask[..length as usize], self.port);
                let sent = crate::networks::broadcast(&self.socket, asking, &self.networks);
                self.refused = crate::refused(&sent);
                let here = SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.port);
                let _ = self.socket.send_to(&ask[..length as usize], here);
            }
            self.asked = Some(Instant::now());
        }
        let mut changed = false;
        let mut buffer = [0u8; LOBBY_DATAGRAM_BYTES_MAX as usize];
        let now = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        for _ in 0..DATAGRAMS_PER_POLL {
            let Some((length, from)) = crate::next_datagram(&self.socket, &mut buffer) else {
                break;
            };
            let SocketAddr::V4(from) = from else { continue };
            if let Ok(broadcast) = read_broadcast(&buffer[..length]) {
                changed |= self.games.hear(from.ip().octets(), &broadcast, now);
            }
        }
        let before = self.games.count();
        self.games.expire(now);
        changed |= self.games.count() != before;
        assert!(self.asked.is_some(), "asked");
        assert!(self.games.count() <= lockstep::original_won_join::GAMES_MAX, "bounded");
        changed
    }

    /// The games heard, in the order they were heard.
    pub fn listed(&self) -> Vec<Listed> {
        let listed: Vec<Listed> = self
            .games
            .iter()
            .map(|g| Listed {
                name: narrow(g.name()),
                lobby: SocketAddr::from((Ipv4Addr::from(g.address), g.port)),
                counts: g.counts,
                in_progress: g.in_progress,
                options: g.options,
                flags: g.flags,
            })
            .collect();
        assert_eq!(listed.len() as u64, u64::from(self.games.count()), "every game");
        assert!(listed.iter().all(|l| l.lobby.port() != 0), "a lobby port each");
        listed
    }
}

/// Waits up to `wait` for the game named `target` (or the first) and returns its lobby.
pub fn find(target: Option<&str>, wait: Duration) -> Result<SocketAddr, String> {
    assert!(wait.as_secs() <= 3600, "a bounded wait");
    let mut browser = Browser::open()?;
    let start = Instant::now();
    while start.elapsed() < wait {
        browser.poll();
        let listed = browser.listed();
        if let Some(game) = listed.iter().find(|g| target.is_none_or(|t| g.name == t)) {
            return Ok(game.lobby);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(start.elapsed() >= wait, "only the wait ends the search");
    Err(format!("no game {target:?} answered within {} s", wait.as_secs()))
}

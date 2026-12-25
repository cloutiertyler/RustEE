//! A listed game's details, asked of its host with a ping (`notes/network_transport.md` 3a):
//! opening a game in the list pings its lobby port over UDP for the details (`PingGameOp`
//! 007d13c0, started by 007d1cd0), waits `PingCeiling` for the answer and asks again up to
//! three times (007d1a30), then calls the query failed. The details of the last answer stay
//! until another comes. The Direct Connect page's saved games are asked with their own game
//! type and for the summary too, since no broadcast carries theirs (007d1cd0).

use crate::{DIRECT_GAME_TYPE, narrow};
use lockstep::original::{
    LAN_GAME_TYPE, LOBBY_DATAGRAM_BYTES_MAX, PING_DETAILS, PING_SUMMARY, Summary, ping,
    read_ping_reply,
};
use lockstep::original_won::{BASE_LAN_VERSION, Details, LAN_VERSION};
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

/// How long a ping waits (`PingCeiling`, 5000 ms without a configuration), and how often one
/// is sent again (007d1a30 counts to 3).
pub const PING_WAIT: Duration = Duration::from_secs(5);
pub const PINGS_AGAIN_MAX: u8 = 3;
const DATAGRAMS_PER_POLL: u32 = 64;
/// The games whose details are kept; as many as a browser lists, twice over.
const KEPT_MAX: usize = 128;

/// A game's details as text and numbers: its sixteen options and its people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameDetails {
    pub options: [u32; 16],
    pub players: Vec<String>,
}

/// A game's summary as a ping answered it (007922b0): what a broadcast says of a LAN game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    pub name: String,
    pub counts: [u16; 2],
    /// Empire Earth's options 4, 0 and 2: starting epoch, game type and map type.
    pub options: [u8; 3],
    pub flags: u8,
    pub in_progress: bool,
    /// The round trip, in milliseconds (the game's `+0x64`).
    pub millis: u32,
}

/// The ping in flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sent {
    id: u16,
    at: Instant,
    again: u8,
    flags: u8,
}

/// What is known of a game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub details: Option<GameDetails>,
    /// The summary, when a ping asked for it.
    pub summary: Option<Answered>,
    waiting: Option<Sent>,
}

impl Query {
    /// Whether an answer is awaited ("Querying"; otherwise without details "Query Failed").
    pub fn waiting(&self) -> bool {
        assert!(self.waiting.is_none_or(|w| w.again <= PINGS_AGAIN_MAX), "then it has failed");
        self.waiting.is_some()
    }
}

/// The pings' socket and every game asked, by its lobby's address.
#[derive(Debug)]
pub struct Asker {
    socket: UdpSocket,
    next: u16,
    game_type: u8,
    games: BTreeMap<SocketAddr, Query>,
}

impl Asker {
    pub fn open() -> Result<Asker, String> {
        Asker::open_for(LAN_GAME_TYPE)
    }

    /// The pings of the Direct Connect page's games, which only a game hosted from it answers.
    pub fn open_direct() -> Result<Asker, String> {
        let asker = Asker::open_for(DIRECT_GAME_TYPE)?;
        assert_eq!(asker.game_type, DIRECT_GAME_TYPE, "that page's");
        assert!(asker.games.is_empty(), "nothing asked yet");
        Ok(asker)
    }

    fn open_for(game_type: u8) -> Result<Asker, String> {
        assert!(game_type == LAN_GAME_TYPE || game_type == DIRECT_GAME_TYPE, "a LAN page's");
        let any = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0);
        let socket = UdpSocket::bind(any).map_err(|e| e.to_string())?;
        socket.set_nonblocking(true).map_err(|e| e.to_string())?;
        assert!(socket.local_addr().is_ok_and(|a| a.port() != 0), "a port of its own");
        let asker = Asker { socket, next: 0, game_type, games: BTreeMap::new() };
        assert_eq!(asker.game_type, game_type, "as asked");
        assert!(asker.games.is_empty(), "nothing asked");
        Ok(asker)
    }

    /// Asks the game at `lobby` for its details, unless an answer is already awaited.
    pub fn ask(&mut self, lobby: SocketAddr) {
        self.send(lobby, PING_DETAILS);
        assert!(self.games.contains_key(&lobby), "asked");
    }

    /// Asks the game at `lobby` for its summary, and its details with `details`, as a list
    /// whose games no broadcast tells of does. A ping in flight without the details wanted now
    /// is replaced.
    pub fn ask_summary(&mut self, lobby: SocketAddr, details: bool) {
        let flags = PING_SUMMARY | if details { PING_DETAILS } else { 0 };
        if let Some(query) = self.games.get_mut(&lobby)
            && query.waiting.is_some_and(|w| w.flags & flags != flags)
        {
            query.waiting = None;
        }
        self.send(lobby, flags);
        assert!(flags & PING_SUMMARY != 0, "for the summary at least");
        assert!(self.games.contains_key(&lobby), "asked");
    }

    fn send(&mut self, lobby: SocketAddr, flags: u8) {
        if self.games.len() >= KEPT_MAX && !self.games.contains_key(&lobby) {
            self.games.pop_first();
        }
        let query = self.games.entry(lobby).or_default();
        if query.waiting.is_none() {
            let id = self.next;
            self.next = self.next.wrapping_add(1);
            query.waiting = Some(Sent { id, at: Instant::now(), again: 0, flags });
            let _ = self.socket.send_to(&ping(id, self.game_type, flags), lobby);
        }
        assert!(self.games.len() <= KEPT_MAX, "bounded");
        assert!(self.games[&lobby].waiting(), "an answer is awaited");
    }

    /// Forgets the game at `lobby`.
    pub fn forget(&mut self, lobby: SocketAddr) {
        self.games.remove(&lobby);
        assert!(!self.games.contains_key(&lobby), "forgotten");
    }

    /// Reads the answers and sends the overdue pings again; whether anything changed.
    /// `generators` is the number of random-map scripts, the limit of the map type.
    pub fn poll(&mut self, generators: u32) -> bool {
        assert!(generators >= 1, "a map type at least");
        let mut changed = false;
        let mut buffer = [0u8; LOBBY_DATAGRAM_BYTES_MAX as usize];
        for _ in 0..DATAGRAMS_PER_POLL {
            let Some((length, from)) = crate::next_datagram(&self.socket, &mut buffer) else {
                break;
            };
            let Ok(reply) = read_ping_reply(&buffer[..length]) else { continue };
            let Some(query) = self.games.get_mut(&from) else { continue };
            let Some(sent) = query.waiting.filter(|w| w.id == reply.id) else { continue };
            // Details that do not read leave the last ones, or the query failed (00792620).
            query.waiting = None;
            if let Some(summary) = reply.summary {
                // A game of another version is dropped (007923e0).
                query.summary = answered(&summary, sent.at);
            }
            if reply.flags & PING_DETAILS != 0
                && let Ok(details) = Details::read(reply.details, generators)
            {
                let names = (0..details.players).filter_map(|i| details.name(i)).map(narrow);
                let players: Vec<String> = names.collect();
                assert!(players.len() <= usize::from(u8::MAX), "a byte counts them");
                query.details = Some(GameDetails { options: details.options, players });
            }
            changed = true;
        }
        for (lobby, query) in &mut self.games {
            let Some(sent) = query.waiting.filter(|w| w.at.elapsed() >= PING_WAIT) else {
                continue;
            };
            assert!(sent.at.elapsed() >= PING_WAIT, "overdue");
            if sent.again < PINGS_AGAIN_MAX {
                query.waiting = Some(Sent { at: Instant::now(), again: sent.again + 1, ..sent });
                let _ = self.socket.send_to(&ping(sent.id, self.game_type, sent.flags), lobby);
            } else {
                query.waiting = None;
                query.summary = None;
                changed = true;
            }
        }
        assert!(self.games.len() <= KEPT_MAX, "bounded");
        changed
    }

    /// What is known of the game at `lobby`.
    pub fn known(&self, lobby: SocketAddr) -> Query {
        let query = self.games.get(&lobby).cloned().unwrap_or_default();
        assert!(query == Query::default() || self.games.contains_key(&lobby), "asked");
        assert!(self.games.len() <= KEPT_MAX, "bounded");
        query
    }
}

/// The summary `summary` of a ping sent at `at`, unless it is another version's.
fn answered(summary: &Summary<'_>, at: Instant) -> Option<Answered> {
    assert!(at.elapsed() < PING_WAIT * u32::from(PINGS_AGAIN_MAX + 2), "a ping in flight");
    if summary.version != LAN_VERSION && summary.version != BASE_LAN_VERSION {
        return None;
    }
    let kept = Answered {
        name: narrow(summary.name),
        counts: summary.counts,
        options: summary.options,
        flags: summary.flags,
        in_progress: summary.in_progress,
        millis: u32::try_from(at.elapsed().as_millis()).unwrap_or(u32::MAX),
    };
    assert_eq!(kept.name.is_empty(), summary.name.len() < 2, "the name it sent");
    Some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::WonLobby;

    /// Over loopback on free ports: a hosted game answers with its options and its people;
    /// one nobody hosts is awaited, and a ping overdue three times and once more fails.
    #[test]
    fn a_host_answers_with_its_details_and_silence_fails() {
        let at = (Ipv4Addr::LOCALHOST, crate::Ports::ANY);
        let mut host = WonLobby::open_on("Host", "Loop", at, 4).unwrap();
        let ports = host.ports();
        let lobby = SocketAddr::from((Ipv4Addr::LOCALHOST, ports.lobby));
        let mut asker = Asker::open().unwrap();
        assert_eq!(asker.known(lobby), Query::default());
        asker.ask(lobby);
        assert!(asker.known(lobby).waiting());
        for _ in 0..1000 {
            host.poll(&mut |_| {}).unwrap();
            if asker.poll(4) {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let known = asker.known(lobby);
        let details = known.details.clone().expect("answered");
        assert_eq!(details.players, ["Host"]);
        assert_eq!(
            details.options,
            std::array::from_fn(|o| { host.host.room().option(u8::try_from(o).expect("sixteen")) })
        );
        assert!(!known.waiting());

        let nobody = SocketAddr::from((Ipv4Addr::LOCALHOST, crate::Ports::free().unwrap().lobby));
        asker.ask(nobody);
        let long_ago = Instant::now().checked_sub(PING_WAIT).expect("a clock running a while");
        for again in 0..=PINGS_AGAIN_MAX {
            let waiting = asker.games.get_mut(&nobody).unwrap().waiting.as_mut().expect("asked");
            assert_eq!(waiting.again, again);
            waiting.at = long_ago;
            assert_eq!(asker.poll(4), again == PINGS_AGAIN_MAX);
        }
        assert_eq!(asker.known(nobody), Query::default(), "failed");
    }

    /// Over loopback: a game hosted from the Direct Connect page answers its page's pings with
    /// a summary and, asked for, details, and a LAN list's not at all; a LAN game answers only
    /// the LAN's.
    #[test]
    fn a_direct_game_answers_only_direct_pings() {
        let at = (Ipv4Addr::LOCALHOST, crate::Ports::ANY);
        for direct in [true, false] {
            let mut host = WonLobby::open_on("Host", "Loop", at, 4).unwrap();
            host.direct = direct;
            let lobby = SocketAddr::from((Ipv4Addr::LOCALHOST, host.ports().lobby));
            let mut ours = Asker::open_direct().unwrap();
            let mut lan = Asker::open().unwrap();
            ours.ask_summary(lobby, true);
            lan.ask_summary(lobby, false);
            for _ in 0..200 {
                host.poll(&mut |_| {}).unwrap();
                ours.poll(4);
                lan.poll(4);
                std::thread::sleep(Duration::from_millis(2));
            }
            let (answered, other) = if direct { (&ours, &lan) } else { (&lan, &ours) };
            let summary = answered.known(lobby).summary.expect("answered");
            assert_eq!(summary.name, "Loop");
            assert_eq!(summary.counts, [1, 8]);
            assert!(!summary.in_progress);
            assert_eq!(answered.known(lobby).details.is_some(), direct, "asked only by ours");
            assert!(other.known(lobby).waiting(), "not answered");
            assert_eq!(other.known(lobby).summary, None);
        }
    }
}

//! The lobby: the game's setup shared over connections before it starts, as the original's
//! "Multi/Single Setup Screen(Lobby)" shares its options and player blocks
//! (`notes/network_messages.md` 3.5 and 6, `notes/interface.md` 8).
//!
//! The host owns the setup. Clients say hello and are welcomed into a free seat with a token,
//! and from then on are sent every revision of the setup; they ask the host for changes to
//! their own seat with requests, which the host's caller applies (or not) and sends out as a new
//! revision. Chat lines go to the host, which relays them. Start sends every client the
//! revision started and its hash: a client that does not hold exactly that setup refuses it, so
//! no two peers start different games. The setup and the requests are bytes whose meaning is the
//! caller's (the app's settings, as text); the lobby only keeps them in step.
//!
//! The seats' tokens then let each client rejoin the game's session as an expected player
//! (`HostSession::expect`, `ClientSession::rejoin`), so the start is a reconnection.
//!
//! Like the session, these are state machines with no I/O: the caller passes in each message
//! and sends what they give it ([`Outbox`]). The original puts these messages in its CTs
//! (0xa9 the options, 0x5b a player block, 0x60 one option, 0x5d the start); the port's are its
//! own (`wire` kinds 8 to 12).

use crate::session::{Outbox, SessionError};
use crate::wire::{self, Removal, SETUP_BYTES_MAX, Welcome};
use game::world::PLAYER_COUNT_MAX;

/// What a client's message was to the host's lobby.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lobbied {
    /// A request to change field `field` of the sender's seat; [`wire::decode_request`] reads
    /// its value.
    Request { field: u8 },
    /// A chat line ([`wire::decode_chat`]); the caller shows it and relays it
    /// ([`HostLobby::chat`]).
    Chat,
    /// It left; its seat is free again.
    Left,
    /// It asks for the game file's bytes from `offset` (`crate::lobby_file::serve`).
    Fetch { offset: u32 },
}

/// The host's lobby.
#[derive(Debug)]
pub struct HostLobby {
    seats: u8,
    own: u8,
    /// Seats clients may take, one bit each.
    open: u32,
    /// Seats a client holds, one bit each, and each one's token.
    members: u32,
    tokens: [u32; PLAYER_COUNT_MAX],
    setup: [u8; SETUP_BYTES_MAX as usize],
    setup_length: u32,
    revision: u32,
    started: bool,
}

impl HostLobby {
    /// A lobby of `seats` seats, the host in `own`, clients welcome in `open` (one bit each),
    /// with `setup` as revision 0.
    pub fn new((seats, own, open): (u8, u8, u32), setup: &[u8]) -> HostLobby {
        assert!(seats >= 1 && usize::from(seats) <= PLAYER_COUNT_MAX, "a lobby's seats");
        assert!(own < seats, "the host has a seat");
        assert_eq!(open & (1 << own), 0, "nobody takes the host's seat");
        assert_eq!(open >> seats, 0, "only seats open");
        let mut lobby = HostLobby {
            seats,
            own,
            open,
            members: 0,
            tokens: [0; PLAYER_COUNT_MAX],
            setup: [0; SETUP_BYTES_MAX as usize],
            setup_length: 0,
            revision: 0,
            started: false,
        };
        lobby.keep(setup);
        assert_eq!(lobby.revision, 0, "the first revision");
        lobby
    }

    fn keep(&mut self, setup: &[u8]) {
        assert!(setup.len() <= SETUP_BYTES_MAX as usize, "a setup the wire carries");
        self.setup[..setup.len()].copy_from_slice(setup);
        self.setup_length = u32::try_from(setup.len()).expect("a short setup");
        assert_eq!(self.setup(), setup, "kept");
    }

    /// The seats clients may take; a seat held stays held whatever this says.
    pub fn set_open(&mut self, open: u32) {
        assert_eq!(open & (1 << self.own), 0, "nobody takes the host's seat");
        assert_eq!(open >> self.seats, 0, "only seats open");
        self.open = open;
        assert_eq!(self.open, open);
    }

    /// A new connection's first message: a hello for a free open seat (the one it wants if
    /// free), welcomed with the caller's fresh `token` and sent the setup. A rejoin, a full
    /// lobby or a started game refuses it. Returns the seat.
    pub fn hello(
        &mut self,
        bytes: &[u8],
        token: u32,
        out: &mut dyn Outbox,
    ) -> Result<u8, SessionError> {
        assert!(token != 0 && token != u32::MAX, "a client's token");
        let hello = wire::decode_hello(bytes).map_err(SessionError::Wire)?;
        let free = self.open & !self.members;
        if self.started || hello.rejoin.is_some() || free == 0 {
            return Err(SessionError::Refused);
        }
        let seat = if hello.wanted != wire::ANY_SLOT && free & (1 << hello.wanted) != 0 {
            hello.wanted
        } else {
            u8::try_from(free.trailing_zeros()).expect("a seat")
        };
        self.members |= 1 << seat;
        self.tokens[usize::from(seat)] = token;
        let welcome = Welcome { player: seat, players: self.seats, token };
        let mut message = [0u8; 16];
        let length = wire::encode_welcome(&welcome, &mut message).expect("sized for it");
        out.send(seat, &message[..length as usize]);
        self.send_setup(1 << seat, out);
        assert_ne!(free & (1 << seat), 0, "a free seat");
        assert_ne!(seat, self.own, "never the host's");
        Ok(seat)
    }

    /// A message from the client in `seat`.
    pub fn receive(&mut self, seat: u8, bytes: &[u8]) -> Result<Lobbied, SessionError> {
        assert!(seat < self.seats, "a seat");
        if self.members & (1 << seat) == 0 {
            return Err(SessionError::Unexpected);
        }
        let heard = match bytes.first().copied() {
            Some(wire::KIND_REQUEST) => {
                let (field, _) = wire::decode_request(bytes).map_err(SessionError::Wire)?;
                Lobbied::Request { field }
            }
            Some(wire::KIND_CHAT) => {
                wire::decode_chat(bytes).map_err(SessionError::Wire)?;
                Lobbied::Chat
            }
            Some(wire::KIND_LEAVE) => {
                wire::decode_bare(wire::KIND_LEAVE, bytes).map_err(SessionError::Wire)?;
                self.dropped(seat);
                Lobbied::Left
            }
            Some(wire::KIND_FETCH) => {
                let offset = crate::lobby_file::decode_fetch(bytes).map_err(SessionError::Wire)?;
                Lobbied::Fetch { offset }
            }
            _ => return Err(SessionError::Wire(wire::Error::Kind)),
        };
        assert!(heard != Lobbied::Left || self.members & (1 << seat) == 0, "gone");
        assert_ne!(seat, self.own, "the host's seat sends nothing");
        Ok(heard)
    }

    /// The connection of the client in `seat` closed: in the lobby that frees its seat.
    pub fn dropped(&mut self, seat: u8) {
        assert!(seat < self.seats, "a seat");
        self.members &= !(1 << seat);
        self.tokens[usize::from(seat)] = 0;
        assert_eq!(self.members & (1 << seat), 0, "free");
    }

    /// A new revision of the setup, sent to every client.
    pub fn set_setup(&mut self, setup: &[u8], out: &mut dyn Outbox) {
        assert!(!self.started, "the setup is fixed once started");
        let revision = self.revision;
        self.keep(setup);
        self.revision += 1;
        self.send_setup(self.members, out);
        assert_eq!(self.revision, revision + 1, "one more revision");
    }

    fn send_setup(&self, seats: u32, out: &mut dyn Outbox) {
        let mut message = [0u8; 7 + SETUP_BYTES_MAX as usize];
        let length = wire::encode_setup(self.revision, self.setup(), &mut message);
        let length = length.expect("a kept setup fits");
        for seat in (0..self.seats).filter(|s| seats & (1 << s) != 0) {
            out.send(seat, &message[..length as usize]);
        }
        assert_eq!(seats & !self.members, 0, "only clients are sent it");
        assert!(length >= 7, "the setup's header");
    }

    /// Sends a chat line from seat `from` (a client's, or the host's own) to every other
    /// client. A line longer than [`wire::CHAT_BYTES_MAX`] is refused.
    pub fn chat(&self, from: u8, text: &[u8], out: &mut dyn Outbox) -> Result<(), SessionError> {
        assert!(from < self.seats, "a seat speaks");
        let mut message = [0u8; 3 + wire::CHAT_BYTES_MAX as usize];
        let length = wire::encode_chat(from, text, &mut message).ok_or(SessionError::Unexpected)?;
        let reached = self.members & !(1 << from);
        for seat in (0..self.seats).filter(|s| reached & (1 << s) != 0) {
            out.send(seat, &message[..length as usize]);
        }
        assert_eq!(reached & (1 << self.own), 0, "the host's own seat is local");
        assert!(length >= 3, "a chat's header");
        Ok(())
    }

    /// Removes the client in `seat` (the host closed it), telling it why.
    pub fn remove(&mut self, seat: u8, out: &mut dyn Outbox) {
        self.remove_for(seat, Removal::Left, out);
    }

    /// The host kicks the client in `seat` (the original's Boot this Player,
    /// `crate::original_kick`): it is told [`Removal::Kicked`], its seat is free again, and
    /// every other client is told it went. The caller opens the seat in the next setup.
    pub fn kick(&mut self, seat: u8, out: &mut dyn Outbox) {
        assert_ne!(seat, self.own, "never the host's own seat");
        let member = self.members & (1 << seat) != 0;
        self.remove_for(seat, Removal::Kicked, out);
        if member {
            let mut message = [0u8; 3];
            wire::encode_removed(seat, Removal::Kicked, &mut message).expect("three bytes");
            for other in (0..self.seats).filter(|s| self.members & (1 << s) != 0) {
                out.send(other, &message);
            }
        }
        assert_eq!(self.members & (1 << seat), 0, "kicked");
    }

    fn remove_for(&mut self, seat: u8, reason: Removal, out: &mut dyn Outbox) {
        assert!(seat < self.seats, "a seat");
        if self.members & (1 << seat) != 0 {
            let mut message = [0u8; 3];
            wire::encode_removed(seat, reason, &mut message).expect("three bytes");
            out.send(seat, &message);
        }
        self.dropped(seat);
        assert_eq!(self.members & (1 << seat), 0, "removed");
    }

    /// The original's join result for a hello [`HostLobby::hello`] refused, which the caller
    /// sends back ([`wire::encode_refused`]) before closing the connection: the game in
    /// progress once started, else no room (a full lobby, or a rejoin, which only a game takes).
    pub fn refusal(&self) -> i32 {
        let result = if self.started {
            crate::original_join::ALREADY_STARTED
        } else {
            crate::original_join::NO_ROOM
        };
        assert_ne!(result, crate::original_join::ACCEPTED, "a refusal");
        assert!(!self.started || result == crate::original_join::ALREADY_STARTED, "in progress");
        result
    }

    /// Starts the game set up now: every client is sent the revision and its hash, and the
    /// lobby takes no one else. Returns the hash.
    pub fn start(&mut self, out: &mut dyn Outbox) -> u64 {
        assert!(!self.started, "a game starts once");
        let hash = hash(self.setup());
        let mut message = [0u8; 16];
        let length = wire::encode_start(self.revision, hash, &mut message).expect("sized for it");
        for seat in (0..self.seats).filter(|s| self.members & (1 << s) != 0) {
            out.send(seat, &message[..length as usize]);
        }
        self.started = true;
        assert!(self.started, "started");
        hash
    }

    /// The seats clients hold, one bit each.
    pub fn members(&self) -> u32 {
        assert_eq!(self.members & (1 << self.own), 0, "the host's seat is local");
        assert_eq!(self.members >> self.seats, 0, "only seats");
        self.members
    }

    /// The token the client in `seat` was welcomed with (0 for a seat no client holds).
    pub fn token(&self, seat: u8) -> u32 {
        assert!(seat < self.seats, "a seat");
        let token = self.tokens[usize::from(seat)];
        assert_eq!(token != 0, self.members & (1 << seat) != 0, "a member has a token");
        token
    }

    pub fn setup(&self) -> &[u8] {
        assert!(self.setup_length <= SETUP_BYTES_MAX, "a setup the wire carries");
        &self.setup[..self.setup_length as usize]
    }

    pub fn revision(&self) -> u32 {
        assert!(self.revision < u32::MAX, "revisions are counted");
        self.revision
    }
}

/// What a message from the host was to a client's lobby.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lobbying {
    Welcome(Welcome),
    /// A new revision of the setup ([`ClientLobby::setup`]).
    Setup {
        revision: u32,
    },
    /// A chat line ([`wire::decode_chat`]).
    Chat {
        from: u8,
    },
    /// The game starts with the setup held.
    Start,
    /// The host removed `player` (this client, when it is its seat).
    Removed {
        player: u8,
        reason: Removal,
    },
    /// The host names the game file ([`crate::lobby_file::decode_offer`]).
    File,
    /// A chunk of the game file ([`crate::lobby_file::decode_chunk`]).
    Chunk,
    /// The host turned this client away with the original's join `result`
    /// ([`wire::KIND_REFUSED`]): the game is in progress, or has no room.
    Refused {
        result: i32,
    },
}

/// A client's lobby.
#[derive(Debug)]
pub struct ClientLobby {
    wanted: u8,
    welcome: Option<Welcome>,
    setup: [u8; SETUP_BYTES_MAX as usize],
    setup_length: u32,
    revision: Option<u32>,
    started: bool,
}

impl ClientLobby {
    /// A client that would like seat `wanted` ([`wire::ANY_SLOT`] for any).
    pub fn new(wanted: u8) -> ClientLobby {
        assert!(wanted == wire::ANY_SLOT || usize::from(wanted) < PLAYER_COUNT_MAX, "a seat");
        let lobby = ClientLobby {
            wanted,
            welcome: None,
            setup: [0; SETUP_BYTES_MAX as usize],
            setup_length: 0,
            revision: None,
            started: false,
        };
        assert!(lobby.welcome.is_none(), "not welcomed yet");
        lobby
    }

    /// The hello to send on connecting; returns its length.
    pub fn hello(&self, out: &mut [u8]) -> u32 {
        let hello = wire::Hello { wanted: self.wanted, rejoin: None };
        let length = wire::encode_hello(&hello, out).expect("a hello fits");
        assert_eq!(out[0], wire::KIND_HELLO, "a hello");
        assert!(length > 1, "a hello has a body");
        length
    }

    /// A message from the host.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<Lobbying, SessionError> {
        let got = match bytes.first().copied() {
            Some(wire::KIND_WELCOME) => {
                let welcome = wire::decode_welcome(bytes).map_err(SessionError::Wire)?;
                if self.welcome.is_some() {
                    return Err(SessionError::Unexpected);
                }
                self.welcome = Some(welcome);
                Lobbying::Welcome(welcome)
            }
            Some(wire::KIND_SETUP) => {
                let (revision, setup) = wire::decode_setup(bytes).map_err(SessionError::Wire)?;
                if self.welcome.is_none() || self.started {
                    return Err(SessionError::Unexpected);
                }
                self.setup[..setup.len()].copy_from_slice(setup);
                self.setup_length = u32::try_from(setup.len()).expect("a short setup");
                self.revision = Some(revision);
                Lobbying::Setup { revision }
            }
            Some(wire::KIND_CHAT) => {
                let (from, _) = wire::decode_chat(bytes).map_err(SessionError::Wire)?;
                Lobbying::Chat { from }
            }
            Some(wire::KIND_START) => {
                let (revision, hash_sent) =
                    wire::decode_start(bytes).map_err(SessionError::Wire)?;
                if self.revision != Some(revision) || hash(self.setup()) != hash_sent {
                    return Err(SessionError::Unexpected);
                }
                self.started = true;
                Lobbying::Start
            }
            Some(wire::KIND_REMOVED) => {
                let (player, reason) = wire::decode_removed(bytes).map_err(SessionError::Wire)?;
                Lobbying::Removed { player, reason }
            }
            Some(wire::KIND_FILE) => {
                crate::lobby_file::decode_offer(bytes).map_err(SessionError::Wire)?;
                if self.welcome.is_none() || self.started {
                    return Err(SessionError::Unexpected);
                }
                Lobbying::File
            }
            Some(wire::KIND_CHUNK) => {
                crate::lobby_file::decode_chunk(bytes).map_err(SessionError::Wire)?;
                if self.welcome.is_none() {
                    return Err(SessionError::Unexpected);
                }
                Lobbying::Chunk
            }
            Some(wire::KIND_REFUSED) => {
                let result = wire::decode_refused(bytes).map_err(SessionError::Wire)?;
                if self.welcome.is_some() {
                    return Err(SessionError::Unexpected);
                }
                Lobbying::Refused { result }
            }
            _ => return Err(SessionError::Wire(wire::Error::Kind)),
        };
        assert!(!self.started || self.revision.is_some(), "a start holds a setup");
        assert!(self.revision.is_none() || self.welcome.is_some(), "a setup after the welcome");
        Ok(got)
    }

    /// A request to change field `field` of this client's seat to `value`; returns its length
    /// in `out`, or `None` when the value is too long.
    pub fn request(&self, field: u8, value: &[u8], out: &mut [u8]) -> Option<u32> {
        let length = wire::encode_request(field, value, out)?;
        assert_eq!(out[0], wire::KIND_REQUEST, "a request");
        assert!(length >= 3, "a request's header");
        Some(length)
    }

    /// A chat line from this client; `None` when it is too long.
    pub fn chat(&self, text: &[u8], out: &mut [u8]) -> Option<u32> {
        // The host stamps the speaker's seat; before the welcome, this one is a placeholder.
        let seat = self.welcome.map_or(0, |w| w.player);
        let length = wire::encode_chat(seat, text, out)?;
        assert_eq!(out[0], wire::KIND_CHAT, "a chat line");
        assert!(length >= 3, "a chat's header");
        Some(length)
    }

    pub fn welcome(&self) -> Option<Welcome> {
        assert!(self.welcome.is_none_or(|w| w.player < w.players), "a seat of the lobby");
        assert!(self.welcome.is_some() || self.revision.is_none(), "a setup after the welcome");
        self.welcome
    }

    /// The setup as last sent.
    pub fn setup(&self) -> &[u8] {
        assert!(self.setup_length <= SETUP_BYTES_MAX, "a setup the wire carries");
        assert!(self.revision.is_some() || self.setup_length == 0, "nothing before the first");
        &self.setup[..self.setup_length as usize]
    }

    /// The revision held, once one arrived.
    pub fn revision(&self) -> Option<u32> {
        assert!(self.revision.is_none() || self.welcome.is_some(), "a setup after the welcome");
        self.revision
    }

    pub fn started(&self) -> bool {
        assert!(!self.started || self.revision.is_some(), "a start holds a setup");
        self.started
    }
}

/// The setup's hash, which the start carries: FNV-1a over its bytes.
pub fn hash(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(PRIME);
    }
    assert!(!bytes.is_empty() || hash == OFFSET, "nothing hashed is the offset");
    assert!(bytes.len() <= SETUP_BYTES_MAX as usize * 2, "a setup's bytes");
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The messages a lobby sent: each one's seat and bytes.
    struct Sent {
        messages: [(u8, [u8; 520], usize); 24],
        count: usize,
    }

    impl Outbox for Sent {
        fn send(&mut self, seat: u8, message: &[u8]) {
            let slot = &mut self.messages[self.count];
            slot.0 = seat;
            slot.1[..message.len()].copy_from_slice(message);
            slot.2 = message.len();
            self.count += 1;
        }
    }

    impl Sent {
        fn new() -> Sent {
            Sent { messages: [(0, [0; 520], 0); 24], count: 0 }
        }
        /// Hands every message for `seat` to `client`, oldest first, and forgets them all.
        fn deliver(&mut self, seat: u8, client: &mut ClientLobby) -> [Option<Lobbying>; 8] {
            let mut got = [None; 8];
            let mut at = 0;
            for (to, bytes, length) in &self.messages[..self.count] {
                if *to == seat {
                    got[at] = Some(client.receive(&bytes[..*length]).unwrap());
                    at += 1;
                }
            }
            got
        }
        fn clear(&mut self) {
            self.count = 0;
        }
    }

    fn hello(lobby: &mut HostLobby, client: &ClientLobby, token: u32, out: &mut Sent) -> u8 {
        let mut bytes = [0u8; 16];
        let length = client.hello(&mut bytes) as usize;
        lobby.hello(&bytes[..length], token, out).unwrap()
    }

    /// Two clients join a host's lobby, each welcomed into a free seat and sent the setup; a
    /// request and a chat line reach the host, a new revision reaches both, and the start is
    /// accepted by a client holding the setup it names. A client holding another setup refuses
    /// it; a full lobby and a rejoin are refused.
    #[test]
    fn clients_join_follow_the_setup_and_start() {
        let mut lobby = HostLobby::new((4, 0, 0b0110), b"map=1;seed=7");
        let mut out = Sent::new();
        let (mut first, mut second) = (ClientLobby::new(wire::ANY_SLOT), ClientLobby::new(2));
        assert_eq!(hello(&mut lobby, &second, 11, &mut out), 2, "the seat it wanted");
        assert_eq!(hello(&mut lobby, &first, 13, &mut out), 1, "the free one");
        assert_eq!(lobby.members(), 0b0110);
        let got = out.deliver(2, &mut second);
        let welcome = Welcome { player: 2, players: 4, token: 11 };
        assert_eq!(
            got[..2],
            [Some(Lobbying::Welcome(welcome)), Some(Lobbying::Setup { revision: 0 })]
        );
        out.deliver(1, &mut first);
        out.clear();
        assert_eq!(second.setup(), b"map=1;seed=7");
        let mut bytes = [0u8; 64];
        let length = second.request(1, &[5], &mut bytes).unwrap() as usize;
        assert_eq!(lobby.receive(2, &bytes[..length]), Ok(Lobbied::Request { field: 1 }));
        let length = second.chat(b"ready", &mut bytes).unwrap() as usize;
        assert_eq!(lobby.receive(2, &bytes[..length]), Ok(Lobbied::Chat));
        lobby.chat(2, b"ready", &mut out).unwrap();
        assert_eq!(out.deliver(1, &mut first)[0], Some(Lobbying::Chat { from: 2 }), "relayed");
        out.clear();
        lobby.set_setup(b"map=1;seed=8", &mut out);
        out.deliver(1, &mut first);
        out.deliver(2, &mut second);
        out.clear();
        let refused = ClientLobby::new(wire::ANY_SLOT);
        let mut hello_bytes = [0u8; 16];
        let length = refused.hello(&mut hello_bytes) as usize;
        assert_eq!(lobby.hello(&hello_bytes[..length], 17, &mut out), Err(SessionError::Refused));
        let rejoin = wire::Hello { wanted: 1, rejoin: Some((1, 13)) };
        let length = wire::encode_hello(&rejoin, &mut hello_bytes).unwrap() as usize;
        assert_eq!(lobby.hello(&hello_bytes[..length], 17, &mut out), Err(SessionError::Refused));
        // The second client misses the revision before the start: it refuses the start.
        second.setup_length = 3;
        let hash_started = lobby.start(&mut out);
        assert_eq!(hash_started, hash(b"map=1;seed=8"));
        assert_eq!(out.deliver(1, &mut first)[0], Some(Lobbying::Start));
        assert!(first.started());
        let (to, bytes, length) = out.messages[1];
        assert_eq!(to, 2, "the second client's start");
        assert_eq!(second.receive(&bytes[..length]), Err(SessionError::Unexpected));
        assert_eq!((lobby.token(1), lobby.token(2)), (13, 11), "the tokens to rejoin by");
    }

    /// A client that leaves frees its seat for another; the host removing a client tells it.
    #[test]
    fn seats_free_up() {
        let mut lobby = HostLobby::new((3, 0, 0b0110), b"x");
        let mut out = Sent::new();
        let mut client = ClientLobby::new(wire::ANY_SLOT);
        assert_eq!(hello(&mut lobby, &client, 3, &mut out), 1);
        let mut leave = [0u8; 1];
        wire::encode_bare(wire::KIND_LEAVE, &mut leave).unwrap();
        assert_eq!(lobby.receive(1, &leave), Ok(Lobbied::Left));
        assert_eq!(lobby.members(), 0, "free again");
        assert_eq!(lobby.receive(1, &leave), Err(SessionError::Unexpected), "no longer here");
        let other = ClientLobby::new(wire::ANY_SLOT);
        assert_eq!(hello(&mut lobby, &other, 5, &mut out), 1, "the freed seat");
        out.clear();
        lobby.remove(1, &mut out);
        assert_eq!(out.count, 1, "told");
        assert_eq!(lobby.members(), 0, "removed");
        let (_, bytes, length) = out.messages[0];
        client.welcome = Some(Welcome { player: 1, players: 3, token: 5 });
        let removed = client.receive(&bytes[..length]).unwrap();
        assert_eq!(removed, Lobbying::Removed { player: 1, reason: Removal::Left });
    }
}

//! Joining a WON LAN game the original hosts, as its "Other Multiplayer" → LAN screen does
//! (`notes/network_transport.md` 3b, `notes/neoee_join.md`): the browser's list of games,
//! and
//! [`LanGuest`], the joiner's side of the lobby connection and the game room. After the room's
//! Start the game itself is joined on UDP 33334 with `crate::original_guest`.
//!
//! The sequence, from the client's join (007dba30, `LanLogic` 007ceea0,
//! 007cc110):
//!
//! 1. A join request (type 1): the player's name and an empty password.
//! 2. The join reply (type 2): status 0 admits, with the host's id, the joiner's id and every
//!    client's id and name; any other status refuses.
//! 3. The room join (game data type 1, 00792690): the ping (`0xfffe` when none was measured),
//!    the version string and the version number. NeoEE's dreXmod sends its own game-data
//!    message (`0xe6`, [`DREXMOD_HELLO`]) just before it.
//! 4. The room reply (game data type 2, 00792cb0): status 0, every player's record, then
//!    Empire Earth's room state (`original_room::Room::accept_reply`, 00679a25).
//! 5. In the room: players joining (3), ready changes (5), the room's own messages (0x64 to
//!    0x6a), and Start (7). The joiner may say it is ready (4).
//! 6. After Start the joiner connects to the game; when its join is accepted it reports 0x68
//!    (connected) to the host over the lobby, which the host relays as 0x69 until every
//!    player's row in its connecting dialog is marked (`EELobbyConnectDialog` 0067748c).
//!
//! Like the host ([`crate::original_won::LanHost`]) it has no I/O: frames go to an
//! [`Outbox`] on connection [`HOST_CONNECTION`].

use crate::original::{Broadcast, Summary};
use crate::original_engine::Error;
use crate::original_join;
use crate::original_room::{self, ConnectPhase, Room, Sink, To};
use crate::original_won::{
    self, Clients, FRAME_BYTES_MAX, JOIN_ADMITTED, Message, Outbox, Record, Staging,
    decode_staging, encode, encode_staging,
};

/// The base of the version string both 1.13 and NeoEE build (00537fe5): `v2.00`, then `.%04d`
/// of the content checksum's low 13 bits (`original_join::version`). Read from captures: base
/// 1.13 sends `v2.00.6345` (`game/parity/live-13.log`), NeoEE `v2.00.3750` (`neoee-1.log` on).
pub const VERSION_BASE: &[u8] = b"v2.00";
/// NeoEE 2.00.3466's content checksum, as its 0x22 and room join carry it (`0x140f4ea6`, the
/// same in every capture), and its version string.
pub const NEOEE_CONTENT: u32 = 0x140f_4ea6;
pub const NEOEE_VERSION: &[u8] = b"v2.00.3750";
/// Base 1.13's (the user's retail install, `live-13.log`).
pub const BASE_CONTENT: u32 = 0x140c_98c9;
pub const BASE_VERSION: &[u8] = b"v2.00.6345";
/// The ping a joiner sends when none was measured: NeoEE joining from its LAN list sent this
/// (the game's `+0x64`, `0xfffd`..`0xfffe` marking pending and failed).
pub const UNPINGED: u16 = 0xfffe;
/// dreXmod 3.4's game-data message a NeoEE joiner sends before its room join: type `0xe6`, a
/// `u16` length and the JSON text `{"f":3,"v":50593792}` (`v` is `0x03040000`, its version).
/// What a NeoEE host does without it is not known **[gap]**, so a port joining NeoEE sends it.
pub const DREXMOD_HELLO: &[u8] = b"\xe6\x14\x00{\"f\":3,\"v\":50593792}";
/// The one connection a joiner has.
pub const HOST_CONNECTION: u32 = 0;
/// Games a browser lists at once, and the silence after which a game is dropped (00793d50).
pub const GAMES_MAX: u32 = 16;
pub const GAME_SILENCE_MS: u32 = 30_000;
/// Clients a joiner keeps track of.
const CLIENTS_MAX: u32 = original_won::CLIENTS_MAX;
const NAME_BYTES_MAX: u32 = original_won::NAME_BYTES_MAX;
const CLIENTS_U16: u16 = 16;

const _: () = assert!(CLIENTS_U16 as u32 == CLIENTS_MAX, "the same bound");

const _: () = assert!(DREXMOD_HELLO.len() == 3 + 0x14, "the type, the length and the text");
const _: () = assert!(GAMES_MAX <= 64, "a short list");

/// A game a browser heard of, keyed by its address and lobby port (006ad760).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Game {
    pub address: [u8; 4],
    pub port: u16,
    name: [u8; NAME_BYTES_MAX as usize],
    name_length: u8,
    pub in_progress: bool,
    pub counts: [u16; 2],
    pub options: [u8; 3],
    pub flags: u8,
    heard_ms: u64,
}

impl Game {
    /// The game's name, UTF-16 little-endian.
    pub fn name(&self) -> &[u8] {
        assert!(u32::from(self.name_length) <= NAME_BYTES_MAX, "bounded");
        assert_eq!(self.name_length % 2, 0, "whole units");
        &self.name[..usize::from(self.name_length)]
    }
}

/// The browser's list (`LanLogic`, 007cfe30, 007d0040, 007d01d0, 00793d50).
#[derive(Clone, Debug)]
pub struct Games {
    games: [Option<Game>; GAMES_MAX as usize],
    version: u16,
}

impl Games {
    /// An empty list that keeps games of LAN version `version`.
    pub fn new(version: u16) -> Games {
        let games = Games { games: [None; GAMES_MAX as usize], version };
        assert!(games.games.iter().all(Option::is_none), "empty");
        assert_eq!(games.version, version, "kept");
        games
    }

    /// A broadcast from `address` at `now_ms`: a game in full adds or updates it (unless its
    /// LAN version is another, which drops it), "still here" refreshes a known one only, and
    /// "gone" removes it. Returns whether the list changed.
    pub fn hear(&mut self, address: [u8; 4], broadcast: &Broadcast<'_>, now_ms: u64) -> bool {
        let changed = match *broadcast {
            Broadcast::Game { port, summary } => {
                // The port lists both releases' games (`BASE_LAN_VERSION`) **[port]**.
                let base = original_won::BASE_LAN_VERSION;
                if summary.version == self.version || summary.version == base {
                    self.add(address, port, &summary, now_ms)
                } else {
                    self.remove(address, port)
                }
            }
            Broadcast::Alive { port } => {
                if let Some(game) = self.find_mut(address, port) {
                    game.heard_ms = now_ms;
                }
                false
            }
            Broadcast::Gone { port } => self.remove(address, port),
            Broadcast::Solicit => false,
        };
        assert!(self.count() <= GAMES_MAX, "bounded");
        assert!(!matches!(broadcast, Broadcast::Solicit) || !changed, "a question adds nothing");
        changed
    }

    fn find_mut(&mut self, address: [u8; 4], port: u16) -> Option<&mut Game> {
        self.games.iter_mut().flatten().find(|g| g.address == address && g.port == port)
    }

    fn add(&mut self, address: [u8; 4], port: u16, summary: &Summary<'_>, now_ms: u64) -> bool {
        let at = self
            .games
            .iter()
            .position(|g| g.is_some_and(|g| g.address == address && g.port == port))
            .or_else(|| self.games.iter().position(Option::is_none));
        let Some(at) = at else { return false };
        let mut game = Game {
            address,
            port,
            name: [0; NAME_BYTES_MAX as usize],
            name_length: 0,
            in_progress: summary.in_progress,
            counts: summary.counts,
            options: summary.options,
            flags: summary.flags,
            heard_ms: now_ms,
        };
        let kept = summary.name.len().min(NAME_BYTES_MAX as usize) & !1;
        game.name[..kept].copy_from_slice(&summary.name[..kept]);
        game.name_length = u8::try_from(kept).expect("at most 64");
        self.games[at] = Some(game);
        assert!(self.games[at].is_some(), "kept");
        assert!(kept <= summary.name.len(), "never longer");
        true
    }

    fn remove(&mut self, address: [u8; 4], port: u16) -> bool {
        let at = self
            .games
            .iter()
            .position(|g| g.is_some_and(|g| g.address == address && g.port == port));
        if let Some(at) = at {
            self.games[at] = None;
        }
        assert!(self.games.iter().flatten().all(|g| g.address != address || g.port != port));
        assert!(self.count() < GAMES_MAX || at.is_none(), "one fewer");
        at.is_some()
    }

    /// Drops games not heard for [`GAME_SILENCE_MS`] (the 15 s tick, 007cfd60).
    pub fn expire(&mut self, now_ms: u64) {
        for slot in &mut self.games {
            if slot.is_some_and(|g| now_ms.saturating_sub(g.heard_ms) >= u64::from(GAME_SILENCE_MS))
            {
                *slot = None;
            }
        }
        assert!(self.count() <= GAMES_MAX, "bounded");
        assert!(self.iter().all(|g| now_ms.saturating_sub(g.heard_ms) < 30_000), "recent");
    }

    pub fn iter(&self) -> impl Iterator<Item = &Game> {
        assert!(self.games.len() == GAMES_MAX as usize, "fixed");
        self.games.iter().flatten()
    }

    pub fn count(&self) -> u32 {
        let count = u32::try_from(self.games.iter().flatten().count()).expect("bounded");
        assert!(count <= GAMES_MAX, "bounded");
        count
    }
}

/// Where the joiner stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Nothing sent yet.
    Idle,
    /// The join request went; waiting for the reply.
    Joining,
    /// In the lobby; the room join went, waiting for the room's reply.
    Seating,
    /// Seated in the room.
    Seated,
    /// The host started the game: join it on the game port.
    Started,
    /// The lobby refused the join (its status), or the room did (its status).
    Refused(u16),
    RoomRefused(u16),
    /// The host closed the game or left.
    Closed,
}

/// What the joiner's caller is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    None,
    /// In the lobby as client `you`; the room join went out.
    Joined {
        you: u16,
    },
    Refused {
        status: u16,
    },
    /// Seated in slot `slot` of the room.
    Seated {
        slot: u8,
    },
    RoomRefused {
        status: u16,
    },
    /// Another client joined the lobby, left it, or took a seat in the room.
    ClientJoined {
        id: u16,
    },
    ClientLeft {
        id: u16,
    },
    PlayerSeated {
        id: u16,
        slot: u8,
    },
    Ready {
        id: u16,
        ready: bool,
    },
    /// A chat line from `sender` (UTF-16 in the frame).
    Chat {
        sender: u16,
    },
    /// Client `id` joined this player's team, or left it (00679ffc).
    TeamChanged {
        id: u16,
        left: bool,
    },
    /// The room changed (an option, a slot, the whole state).
    RoomChanged,
    /// A whole state named the room's game file: the joiner starts its transfer
    /// (`EELobbyGame::StartTransfer` 00678fe0, `crate::original_transfer`).
    FileNamed,
    /// The connecting dialog: a slot reached the game, or the host gave up.
    Connected {
        slot: u8,
        connected: bool,
    },
    ConnectCancelled,
    /// Start: join the game on the host's game port.
    Start,
    Closed,
    /// The host removed this joiner from the game, by a kick or a ban.
    Removed {
        banned: bool,
    },
    /// A game-data message this port does not read (NeoEE's dreXmod sends `0xe6`).
    Foreign {
        kind: u8,
    },
}

/// What the joiner claims and who it is.
#[derive(Clone, Copy, Debug)]
pub struct Claim<'a> {
    /// UTF-16 little-endian.
    pub name: &'a [u8],
    pub password: &'a [u8],
    /// The version string (UTF-16) and number of the room join.
    pub version: &'a [u8],
    pub number: u32,
    pub ping: u16,
    /// A game-data message sent just before the room join, if any ([`DREXMOD_HELLO`]).
    pub hello: Option<&'a [u8]>,
}

/// The joiner (`LanLogic` and `StagingLogic` as a client, with Empire Earth's room).
#[derive(Clone, Debug)]
pub struct LanGuest<'a> {
    claim: Claim<'a>,
    phase: Phase,
    host: u16,
    you: u16,
    /// The clients in the lobby, by id, and the records of those in the room.
    ids: [u16; CLIENTS_MAX as usize],
    records: [Option<Record>; CLIENTS_MAX as usize],
    room: Room,
    /// The connecting dialog's rows after Start, until the host cancels it.
    connecting: Option<ConnectPhase>,
}

impl<'a> LanGuest<'a> {
    /// A joiner of a room whose map list has `generators` scripts.
    pub fn new(claim: Claim<'a>, generators: u32) -> LanGuest<'a> {
        assert_eq!(claim.name.len() % 2, 0, "a UTF-16 name");
        assert_eq!(claim.version.len() % 2, 0, "a UTF-16 version");
        let guest = LanGuest {
            claim,
            phase: Phase::Idle,
            host: 0,
            you: 0,
            ids: [0; CLIENTS_MAX as usize],
            records: [None; CLIENTS_MAX as usize],
            room: Room::new(false, generators),
            connecting: None,
        };
        assert!(!guest.room.host(), "a joiner's room");
        assert_eq!(guest.phase, Phase::Idle, "nothing sent");
        guest
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn room(&self) -> &Room {
        assert!(!self.room.host(), "a joiner's room");
        &self.room
    }

    /// The host's client id and this joiner's, once admitted.
    pub fn ids(&self) -> (u16, u16) {
        assert!(self.you != self.host || self.you == 0, "two clients");
        (self.host, self.you)
    }

    /// Client `id`'s record in the room, if it has one.
    pub fn record(&self, id: u16) -> Option<Record> {
        let at = self.ids.iter().position(|i| *i == id && id != 0)?;
        assert!(at < CLIENTS_MAX as usize, "a known client");
        self.records[at]
    }

    /// The join request (007ceea0).
    pub fn connect(&mut self, out: &mut dyn Outbox) -> Result<(), Error> {
        assert_eq!(self.phase, Phase::Idle, "joins once");
        let request = Message::JoinRequest { name: self.claim.name, password: self.claim.password };
        send(&request, out)?;
        self.phase = Phase::Joining;
        assert_eq!(self.phase, Phase::Joining, "waiting for the reply");
        Ok(())
    }

    /// Ready or not (game data type 4).
    pub fn ready(&self, ready: bool, out: &mut dyn Outbox) -> Result<(), Error> {
        assert!(matches!(self.phase, Phase::Seated), "ready in the room");
        send_staging(&Staging::Ready(ready), out)?;
        assert!(self.you != 0, "a client");
        Ok(())
    }

    /// The connecting dialog's rows, while the game connects.
    pub fn connecting(&self) -> Option<&ConnectPhase> {
        assert!(self.connecting.is_none() || self.phase != Phase::Idle, "only after Start");
        assert!(!self.room.host(), "a joiner's room");
        self.connecting.as_ref()
    }

    /// Whether the game accepted this joiner, or it gives the dialog up (`connected` false,
    /// 0067c5d4): 0x68 to the host (00679e10).
    pub fn connected(&self, connected: bool, out: &mut dyn Outbox) -> Result<(), Error> {
        let mut sink = Collect::new();
        self.room.send_connect_status(connected, &mut sink);
        sink.flush(out)?;
        assert!(self.room.own().is_some(), "seated before connecting");
        assert!(matches!(self.phase, Phase::Started), "after Start");
        Ok(())
    }

    /// A chat line (UTF-16) to everyone.
    pub fn chat(
        &self,
        flags: u16,
        text: &[u8],
        target: u16,
        out: &mut dyn Outbox,
    ) -> Result<(), Error> {
        send(&Message::Chat { flags, text, target }, out)?;
        assert!(self.you != 0, "in the lobby");
        assert_eq!(text.len() % 2, 0, "UTF-16");
        Ok(())
    }
}

/// What the joiner's screen needs.
impl LanGuest<'_> {
    /// The ids of the clients in the lobby.
    pub fn client_ids(&self) -> impl Iterator<Item = u16> + '_ {
        assert!(self.ids.iter().filter(|i| **i != 0).count() <= CLIENTS_MAX as usize, "bounded");
        let listed = self.you == 0 || self.ids.contains(&self.you);
        assert!(listed || self.phase == Phase::Closed, "the joiner is listed");
        self.ids.iter().copied().filter(|i| *i != 0)
    }

    /// Runs `change` on the joiner's room, as its screen's controls do (a row's change is a
    /// request to the host, 0x66, `PlayerOptionChanged` 006807e3), and sends what it sent.
    pub fn with_room<R>(
        &mut self,
        change: impl FnOnce(&mut Room, &mut dyn Sink) -> R,
        out: &mut dyn Outbox,
    ) -> Result<R, Error> {
        let mut sink = Collect::new();
        let result = change(&mut self.room, &mut sink);
        sink.flush(out)?;
        assert!(!self.room.host(), "still a joiner's room");
        assert!(sink.count <= 1, "one request at most");
        Ok(result)
    }
}

fn send(message: &Message<'_>, out: &mut dyn Outbox) -> Result<(), Error> {
    let mut frame = [0u8; FRAME_BYTES_MAX as usize];
    let length = encode(message, &mut frame)?;
    out.send(HOST_CONNECTION, &frame[..crate::index(length)]);
    assert!(length >= 3, "a prefix and a type");
    assert!(length <= FRAME_BYTES_MAX, "bounded");
    Ok(())
}

fn send_staging(staging: &Staging<'_>, out: &mut dyn Outbox) -> Result<(), Error> {
    let mut body = [0u8; FRAME_BYTES_MAX as usize];
    let length = encode_staging(staging, &mut body[..FRAME_BYTES_MAX as usize - 3])?;
    send(&Message::GameData(&body[..crate::index(length)]), out)?;
    assert!(length >= 1, "a type");
    assert!(length <= FRAME_BYTES_MAX, "bounded");
    Ok(())
}

/// Receiving.
impl LanGuest<'_> {
    /// A frame's type and body from the host. Bodies that do not read are errors; types the
    /// joiner does not act on are ignored.
    pub fn receive(
        &mut self,
        kind: u8,
        body: &[u8],
        out: &mut dyn Outbox,
    ) -> Result<Notice, Error> {
        if matches!(self.phase, Phase::Idle | Phase::Refused(_) | Phase::Closed) {
            return Ok(Notice::None);
        }
        let message = match original_won::decode(kind, body) {
            Ok(message) => message,
            Err(Error::Kind) => return Ok(Notice::None),
            Err(error) => return Err(error),
        };
        let notice = match message {
            Message::JoinReply { status, host, you, clients } if self.phase == Phase::Joining => {
                self.join_reply(status, host, you, clients, out)?
            }
            Message::ClientJoined { id, .. } => {
                self.add_client(id);
                Notice::ClientJoined { id }
            }
            Message::ClientLeft { id } => self.client_left(id),
            Message::ChatRelay { sender, .. } => Notice::Chat { sender },
            Message::GameData(data) if self.you != 0 => self.game_data(data)?,
            _ => Notice::None,
        };
        assert!(self.you == 0 || self.host != 0, "the host known with the joiner");
        assert!(!matches!(notice, Notice::Seated { .. }) || self.room.own().is_some(), "seated");
        Ok(notice)
    }

    /// The join reply (007cc110): admitted, the joiner sends the room join at once.
    fn join_reply(
        &mut self,
        status: u16,
        host: u16,
        you: u16,
        clients: Clients<'_>,
        out: &mut dyn Outbox,
    ) -> Result<Notice, Error> {
        if status != JOIN_ADMITTED {
            self.phase = Phase::Refused(status);
            return Ok(Notice::Refused { status });
        }
        if host == 0 || you == 0 || host == you {
            return Err(Error::Kind);
        }
        (self.host, self.you) = (host, you);
        for index in 0..clients.count.min(CLIENTS_U16) {
            if let Some((id, _)) = clients.get(index) {
                self.add_client(id);
            }
        }
        self.add_client(host);
        self.add_client(you);
        // A list that is full without the two of them is no lobby's.
        if !self.ids.contains(&host) || !self.ids.contains(&you) {
            (self.host, self.you) = (0, 0);
            return Err(Error::Kind);
        }
        if let Some(hello) = self.claim.hello {
            send(&Message::GameData(hello), out)?;
        }
        let join = Staging::Join {
            ping: self.claim.ping,
            version: self.claim.version,
            number: self.claim.number,
        };
        send_staging(&join, out)?;
        self.phase = Phase::Seating;
        assert!(self.ids.contains(&you), "the joiner listed");
        assert!(self.ids.contains(&host), "the host listed");
        Ok(Notice::Joined { you })
    }

    fn add_client(&mut self, id: u16) {
        if id == 0 || self.ids.contains(&id) {
            return;
        }
        if let Some(at) = self.ids.iter().position(|i| *i == 0) {
            self.ids[at] = id;
            self.records[at] = None;
        }
        assert!(self.ids.iter().filter(|i| **i == id).count() <= 1, "once");
        assert!(id != 0, "a usable id");
    }

    fn client_left(&mut self, id: u16) -> Notice {
        let Some(at) = self.ids.iter().position(|i| *i == id && id != 0) else {
            return Notice::None;
        };
        if let Some(record) = self.records[at] {
            let mut sink = Collect::new();
            self.room.left(id, record.slot, &[], false, &mut sink);
        }
        (self.ids[at], self.records[at]) = (0, None);
        // A host that says this joiner itself has left keeps no seat for it: the room is over
        // for it as when the host goes **[port]**.
        if id == self.host || id == self.you {
            self.phase = Phase::Closed;
            return Notice::Closed;
        }
        assert!(!self.ids.contains(&id), "gone");
        assert!(self.records[at].is_none(), "no record");
        Notice::ClientLeft { id }
    }

    fn set_record(&mut self, id: u16, record: Record) {
        // Id 0 is no client: a record naming it (a malformed host's) is dropped.
        if id == 0 {
            return;
        }
        self.add_client(id);
        if let Some(at) = self.ids.iter().position(|i| *i == id) {
            self.records[at] = Some(record);
        }
        assert!(id != 0, "a client");
        assert!(self.record(id).is_none_or(|r| r == record), "kept");
    }
}

/// The game room, joiner side (007dacd0).
impl LanGuest<'_> {
    fn game_data(&mut self, data: &[u8]) -> Result<Notice, Error> {
        let notice = match decode_staging(data)? {
            Staging::Reply { status, players, room } if self.phase == Phase::Seating => {
                if status != JOIN_ADMITTED {
                    self.phase = Phase::RoomRefused(status);
                    return Ok(Notice::RoomRefused { status });
                }
                let mut members = [(0u16, 0u8); CLIENTS_MAX as usize];
                let count = players.count.min(CLIENTS_U16);
                let mut own = 0xff;
                for index in 0..count {
                    let (id, record) = players.get(index).ok_or(Error::Truncated)?;
                    members[usize::from(index)] = (id, record.slot);
                    self.set_record(id, record);
                    if id == self.you {
                        own = record.slot;
                    }
                }
                self.room.accept_reply(room, &members[..usize::from(count)], own)?;
                let Some(slot) = self.room.own() else { return Err(Error::Kind) };
                self.phase = Phase::Seated;
                Notice::Seated { slot }
            }
            Staging::Player { id, record } => {
                self.set_record(id, record);
                if (original_room::SLOTS..original_room::ROWS).contains(&record.slot) {
                    self.room.extend();
                }
                if self.claim.number == NEOEE_CONTENT {
                    self.room.seat_newcomer(id, record.slot);
                } else {
                    self.room.seat(id, record.slot);
                }
                Notice::PlayerSeated { id, slot: record.slot }
            }
            Staging::ReadyRelay { id, ready } => {
                if let Some(record) = self.record(id) {
                    self.set_record(id, Record { ready, ..record });
                }
                Notice::Ready { id, ready }
            }
            Staging::Closed => {
                self.phase = Phase::Closed;
                Notice::Closed
            }
            Staging::Removed { id, banned } if id == self.you => {
                self.phase = Phase::Closed;
                Notice::Removed { banned }
            }
            Staging::Start if self.phase == Phase::Seated => {
                self.phase = Phase::Started;
                self.connecting = Some(ConnectPhase::begin(&self.room).0);
                Notice::Start
            }
            Staging::Room(body) => self.room_message(body)?,
            _ => Notice::None,
        };
        assert!(self.you != 0, "in the lobby");
        assert!(!data.is_empty(), "a type at least");
        Ok(notice)
    }

    /// Empire Earth's room messages (0x64 to 0x6a); anything else from 0x64 up is a mod's.
    fn room_message(&mut self, body: &[u8]) -> Result<Notice, Error> {
        let kind = body[0];
        if !(original_room::SYNC_OPTION..=original_room::CANCEL_CONNECT).contains(&kind) {
            return Ok(Notice::Foreign { kind });
        }
        if self.room.own().is_none() {
            return Ok(Notice::None);
        }
        let (ids, records) = (self.ids, self.records);
        let seated = move |id: u16| ids.iter().zip(&records).any(|(i, r)| *i == id && r.is_some());
        let ctx = original_room::Context { seated: &seated, dialog: self.phase == Phase::Started };
        let mut sink = Collect::new();
        self.room.receive((self.host, 0), body, ctx, &mut sink)?;
        if original_room::clears_ready(body) {
            for record in self.records.iter_mut().flatten() {
                record.ready = false;
            }
        }
        let notice = match sink.event {
            Some(original_room::Event::Connected { slot, connected }) => {
                if let Some(phase) = self.connecting.as_mut() {
                    phase.set(slot, connected);
                }
                Notice::Connected { slot, connected }
            }
            // The dialog ends and the joiner is in the room again (0067c5d4).
            Some(original_room::Event::ConnectCancelled) => {
                self.phase = Phase::Seated;
                self.connecting = None;
                Notice::ConnectCancelled
            }
            Some(original_room::Event::FileNamed) => Notice::FileNamed,
            Some(original_room::Event::TeamChanged { client, left }) => {
                Notice::TeamChanged { id: client, left }
            }
            _ => Notice::RoomChanged,
        };
        assert!(sink.count == 0, "a joiner's room answers nothing it receives");
        assert!(kind >= original_room::SYNC_OPTION, "the room's");
        Ok(notice)
    }
}

/// Collects what the joiner's room sends (to the host only) and its last notable event.
struct Collect {
    body: [u8; 8],
    length: u32,
    count: u32,
    event: Option<original_room::Event>,
}

impl Collect {
    fn new() -> Collect {
        let collect = Collect { body: [0; 8], length: 0, count: 0, event: None };
        assert_eq!(collect.count, 0, "empty");
        assert!(collect.event.is_none(), "nothing happened");
        collect
    }

    fn flush(&self, out: &mut dyn Outbox) -> Result<(), Error> {
        if self.count == 1 {
            send(&Message::GameData(&self.body[..crate::index(self.length)]), out)?;
        }
        assert!(self.count <= 1, "one body at most");
        assert!(self.length <= 8, "a short body");
        Ok(())
    }
}

impl Sink for Collect {
    fn send(&mut self, to: To, body: &[u8]) {
        // A joiner's room sends only its short requests, and only to the host.
        if to != To::Host || body.len() > self.body.len() || self.count >= 1 {
            return;
        }
        self.body[..body.len()].copy_from_slice(body);
        self.length = u32::try_from(body.len()).expect("short");
        self.count += 1;
    }

    fn event(&mut self, event: original_room::Event) {
        if matches!(
            event,
            original_room::Event::Connected { .. } | original_room::Event::ConnectCancelled
        ) || self.event.is_none()
        {
            self.event = Some(event);
        }
    }
}

/// The version string and number a joiner claims for `content`, UTF-16 for the room join.
pub fn claim_version(content: u32, out: &mut [u8; 32]) -> u32 {
    let mut narrow = [0u8; 16];
    let length = original_join::version(VERSION_BASE, content, &mut narrow).expect("sized");
    for (at, byte) in narrow[..crate::index(length)].iter().enumerate() {
        out[2 * at] = *byte;
        out[2 * at + 1] = 0;
    }
    assert_eq!(length, 10, "v2.00 and five more");
    assert!(narrow[..crate::index(length)].is_ascii(), "ASCII");
    length * 2
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::original_room::Connection;
    use crate::original_won::{LAN_VERSION, LanHost, next_frame};
    use std::{vec, vec::Vec};

    /// A NeoEE host's answer as captured on 2026-12-21 (its game named "testes", one player of
    /// ten): it is listed, by its name, where the port once dropped it for its LAN version.
    #[test]
    fn a_neoee_hosts_answer_is_listed() {
        let mut bytes = vec![0x01, 0x38, 0x82, 0x57, 0x8b, 0x00, 0x06, 0x00];
        bytes.extend("testes".encode_utf16().flat_map(u16::to_le_bytes));
        bytes.extend([0x00, 0x00, 0x01, 0x00, 0x0a, 0x00, 0x05, 0x00, 0x03]);
        assert_eq!(bytes.len(), 29, "as captured");
        let broadcast = crate::original::read_broadcast(&bytes).expect("read");
        let mut games = Games::new(LAN_VERSION);
        assert!(games.hear([192, 168, 1, 2], &broadcast, 1), "listed");
        assert_eq!(games.count(), 1);
        let game = games.iter().next().expect("the game");
        assert_eq!(game.name(), &bytes[8..20]);
        assert_eq!(game.counts, [1, 10]);
    }

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: Vec<u8> = hex.bytes().filter(u8::is_ascii_hexdigit).collect();
        let value = |d: u8| u8::try_from((d as char).to_digit(16).unwrap()).unwrap();
        digits.chunks(2).map(|p| value(p[0]) << 4 | value(p[1])).collect()
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// Frames by connection, as either side sends them.
    #[derive(Default)]
    struct Wire(Vec<(u32, Vec<u8>)>);

    impl Outbox for Wire {
        fn send(&mut self, connection: u32, frame: &[u8]) {
            self.0.push((connection, frame.to_vec()));
        }
    }

    fn split(frame: &[u8]) -> (u8, Vec<u8>) {
        let read = next_frame(frame).unwrap().unwrap();
        assert_eq!(read.length as usize, frame.len(), "one whole frame");
        (read.kind, read.body.to_vec())
    }

    struct Names {
        name: Vec<u8>,
        version: Vec<u8>,
    }

    fn claim(names: &Names) -> Claim<'_> {
        Claim {
            name: &names.name,
            password: &[],
            version: &names.version,
            number: NEOEE_CONTENT,
            ping: UNPINGED,
            hello: Some(DREXMOD_HELLO),
        }
    }

    /// The version a joiner claims is built as the original builds it: `v2.00` and four digits
    /// of the content checksum's low 13 bits, which reproduces both captured strings.
    #[test]
    fn versions_are_built_from_the_content_checksum() {
        let mut out = [0u8; 32];
        let length = claim_version(NEOEE_CONTENT, &mut out) as usize;
        assert_eq!(&out[..length], &wide("v2.00.3750")[..]);
        let mut narrow = [0u8; 16];
        let length = original_join::version(VERSION_BASE, BASE_CONTENT, &mut narrow).unwrap();
        assert_eq!(&narrow[..length as usize], BASE_VERSION);
        let length = original_join::version(VERSION_BASE, NEOEE_CONTENT, &mut narrow).unwrap();
        assert_eq!(&narrow[..length as usize], NEOEE_VERSION);
    }

    /// The joiner's first frames are NeoEE's, byte for byte, as `game/parity/neoee-1.log`
    /// recorded them from "Unknown1500": the join request, then dreXmod's hello and the room
    /// join with the ping unmeasured, NeoEE's version string and number.
    #[test]
    fn the_join_is_neoees_byte_for_byte() {
        let names = Names { name: wide("Unknown1500"), version: wide("v2.00.3750") };
        let mut guest = LanGuest::new(claim(&names), 16);
        let mut wire = Wire::default();
        guest.connect(&mut wire).unwrap();
        let request =
            "0b 00 55 00 6e 00 6b 00 6e 00 6f 00 77 00 6e 00 31 00 35 00 30 00 30 00 00 00";
        assert_eq!(split(&wire.0[0].1), (1, bytes(request)));
        let mut host = LanHost::new(&wide("Port"), &wide("Port"), [10, 0, 0, 9], 16);
        let mut to_guest = Wire::default();
        let (kind, body) = split(&wire.0[0].1);
        host.receive(7, kind, &body, [10, 0, 0, 12], &mut to_guest).unwrap();
        let mut wire = Wire::default();
        let (kind, body) = split(&to_guest.0[0].1);
        assert_eq!(guest.receive(kind, &body, &mut wire), Ok(Notice::Joined { you: 2 }));
        assert_eq!(guest.phase(), Phase::Seating);
        let hello = "e61400 7b2266223a332c2276223a35303539333739327d";
        assert_eq!(split(&wire.0[0].1), (8, bytes(hello)));
        let join = "01 feff 0a00 760032002e00300030002e0033003700350030 00 a64e0f14";
        assert_eq!(split(&wire.0[1].1), (8, bytes(join)));
        assert!(wire.0.iter().all(|(c, _)| *c == HOST_CONNECTION), "all to the host");
    }

    /// An original host's game behind a password, by the bytes it writes (007cb8e0): the joiner's
    /// request carries the password as it was typed after its name; a wrong one is answered with
    /// status 2 and nothing else; the right one with status 0, the host's id, the joiner's and
    /// everyone's name, to which the joiner answers with its room join. Bytes a host's release
    /// adds after them change nothing.
    #[test]
    fn a_protected_original_host_refuses_and_admits() {
        let names = Names { name: wide("Al"), version: wide("v2.00.3750") };
        let (wrong, right) = (wide("no"), wide("Key"));
        let ask = |password| {
            let mut wire = Wire::default();
            let mut guest = LanGuest::new(Claim { password, ..claim(&names) }, 16);
            guest.connect(&mut wire).unwrap();
            (guest, split(&wire.0[0].1))
        };
        let (mut guest, request) = ask(&wrong);
        assert_eq!(request, (1, bytes("0200 4100 6c00 0200 6e00 6f00")));
        let mut wire = Wire::default();
        let refused = guest.receive(2, &bytes("0200"), &mut wire);
        assert_eq!(refused, Ok(Notice::Refused { status: 2 }));
        assert_eq!(guest.phase(), Phase::Refused(2));
        assert!(wire.0.is_empty(), "nothing more on that connection");
        let (guest, request) = ask(&right);
        assert_eq!(request, (1, bytes("0200 4100 6c00 0300 4b00 6500 7900")));
        let admitted = "0000 0100 0200 0200  0100 0200 4800 6f00  0200 0200 4100 6c00";
        for more in ["", "0700 01"] {
            let mut guest = guest.clone();
            let mut wire = Wire::default();
            let reply = [bytes(admitted), bytes(more)].concat();
            assert_eq!(guest.receive(2, &reply, &mut wire), Ok(Notice::Joined { you: 2 }));
            assert_eq!(guest.phase(), Phase::Seating);
            assert_eq!(split(&wire.0[1].1).1[0], 1, "the room join, after the mod's hello");
        }
    }

    /// Plays the lobby against the port's own host of the original's lobby (`LanHost`, a
    /// synthetic NeoEE host requiring NeoEE's version): every frame from one side delivered to
    /// the other until both are quiet.
    fn exchange(host: &mut LanHost, guest: &mut LanGuest<'_>, first: Wire) -> Vec<Notice> {
        let (mut to_host, mut notices) = (first.0, Vec::new());
        for _ in 0..32 {
            let mut to_guest = Wire::default();
            for (_, frame) in to_host.drain(..) {
                let (kind, body) = split(&frame);
                // A mod's message is ignored by the host, as the original's would.
                host.receive(7, kind, &body, [10, 0, 0, 12], &mut to_guest).unwrap();
            }
            let mut back = Wire::default();
            for (connection, frame) in to_guest.0 {
                assert_eq!(connection, 7, "the joiner's connection");
                let (kind, body) = split(&frame);
                notices.push(guest.receive(kind, &body, &mut back).unwrap());
            }
            if back.0.is_empty() {
                return notices;
            }
            to_host = back.0;
        }
        panic!("the lobby never went quiet");
    }

    /// Joined, seated in the first open slot with the room's state, ready, started; then the
    /// 0x68 the joiner sends once its game join is accepted comes back as the host's 0x69.
    #[test]
    fn it_joins_a_room_and_follows_it_to_the_game() {
        let names = Names { name: wide("Port"), version: wide("v2.00.3750") };
        let mut guest = LanGuest::new(claim(&names), 16);
        let mut host = LanHost::new(&wide("Neo"), &wide("Neo game"), [10, 0, 0, 12], 16);
        host.require_version(&wide("v2.00.3750"), NEOEE_CONTENT);
        let mut first = Wire::default();
        guest.connect(&mut first).unwrap();
        let notices = exchange(&mut host, &mut guest, first);
        assert!(notices.contains(&Notice::Seated { slot: 1 }), "{notices:?}");
        assert_eq!(guest.phase(), Phase::Seated);
        assert_eq!(guest.ids(), (1, 2), "the host first, then the joiner");
        assert_eq!(guest.room().own(), Some(1));
        assert_eq!(guest.room().slot(0).map(|s| s.client), Some(1), "the host in slot 0");
        assert_eq!(guest.record(2).map(|r| r.slot), Some(1));
        let mut ready = Wire::default();
        guest.ready(true, &mut ready).unwrap();
        let notices = exchange(&mut host, &mut guest, ready);
        assert_eq!(notices, [Notice::Ready { id: 2, ready: true }]);
        assert_eq!(guest.record(2).map(|r| r.ready), Some(true));
        // The host changes an option, then a row's citizens: each takes everyone's Ready back on
        // both machines with nothing else said (007dab30), so pressing it again says ready; a
        // row's team leaves it.
        let changes = [(None, false), (Some(original_room::CITIZENS), false)];
        for (row, kept) in changes.into_iter().chain([(Some(original_room::TEAM), true)]) {
            let mut change = Wire::default();
            let changed = match row {
                None => host.set_option(original_room::MAP_SIZE, 3, &mut change),
                Some(option) => host.with_room(
                    |room, sink| room.change_player_option(0, option, 2, sink),
                    &mut change,
                ),
            };
            assert_eq!(changed, Ok(true), "{row:?}");
            let (kind, body) = split(&change.0[0].1);
            guest.receive(kind, &body, &mut Wire::default()).unwrap();
            assert_eq!(guest.record(2).map(|r| r.ready), Some(kept), "{row:?}");
            let hosts = host.client(2).and_then(|(_, r)| r.map(|r| r.ready));
            assert_eq!(hosts, Some(kept), "{row:?}");
            if !kept {
                let mut again = Wire::default();
                guest.ready(true, &mut again).unwrap();
                let notices = exchange(&mut host, &mut guest, again);
                assert_eq!(notices, [Notice::Ready { id: 2, ready: true }]);
            }
        }
        let mut start = Wire::default();
        host.start(&mut start).unwrap();
        let (kind, body) = split(&start.0[0].1);
        assert_eq!(guest.receive(kind, &body, &mut Wire::default()), Ok(Notice::Start));
        let mut connected = Wire::default();
        assert_eq!(guest.connecting().and_then(|p| p.row(1)), Some(Connection::Waiting));
        guest.connected(true, &mut connected).unwrap();
        assert_eq!(split(&connected.0[0].1), (8, std::vec![0x68, 1, 1]), "slot 1 connected");
        let notices = exchange(&mut host, &mut guest, connected);
        assert_eq!(notices, [Notice::Connected { slot: 1, connected: true }]);
        assert_eq!(guest.connecting().and_then(|p| p.row(1)), Some(Connection::Connected));
        // The host cancels: the joiner is in the room again, and can be started again.
        let mut cancel = Wire::default();
        host.cancel_start(&mut cancel).unwrap();
        let (kind, body) = split(&cancel.0[0].1);
        let heard = guest.receive(kind, &body, &mut Wire::default());
        assert_eq!(heard, Ok(Notice::ConnectCancelled));
        assert_eq!(guest.phase(), Phase::Seated);
        assert!(guest.connecting().is_none(), "its dialog closed");
    }

    /// A host's kick as the original words it: only the joiner named is out, and it knows why.
    #[test]
    fn a_kicked_joiner_is_told() {
        let names = Names { name: wide("Port"), version: wide("v2.00.3750") };
        let mut guest = LanGuest::new(claim(&names), 16);
        let mut host = LanHost::new(&wide("Neo"), &wide("Neo game"), [10, 0, 0, 12], 16);
        let mut first = Wire::default();
        guest.connect(&mut first).unwrap();
        exchange(&mut host, &mut guest, first);
        let other = [10, 7, 0, 0];
        let quiet = guest.game_data(&other);
        assert_eq!(quiet, Ok(Notice::None), "somebody else's");
        let mut sent = Wire::default();
        host.kicked(2, &mut sent).unwrap();
        let (kind, body) = split(&sent.0[0].1);
        assert_eq!((kind, &body[..]), (original_won::GAME_DATA, &[10u8, 2, 0, 0][..]));
        let told = guest.receive(kind, &body, &mut Wire::default());
        assert_eq!(told, Ok(Notice::Removed { banned: false }));
        assert_eq!(guest.phase(), Phase::Closed, "out of the room");

        // A computer in its seat kicks it too, before the seat changes hands.
        let mut sent = Wire::default();
        let took = host.with_room(
            |room, sink| {
                room.change_player_option(1, original_room::STATE, original_room::COMPUTER, sink)
            },
            &mut sent,
        );
        assert_eq!(took, Ok(true));
        assert_eq!(split(&sent.0[0].1), (original_won::GAME_DATA, vec![10, 2, 0, 0]));
        assert!(host.client(2).is_none(), "gone");
        let seat = host.room().slot(1).unwrap();
        assert_eq!((seat.option(original_room::STATE), seat.client), (original_room::COMPUTER, 0));
    }

    /// A joiner told that it has itself left is out of the room, and its screen can still ask
    /// who is there; a reply whose list is full without the joiner is refused. Both once
    /// stopped the game at an assertion.
    #[test]
    fn a_joiner_told_it_left_is_out() {
        let names = Names { name: wide("Port"), version: wide("v2.00.3750") };
        let mut guest = LanGuest::new(claim(&names), 16);
        let mut host = LanHost::new(&wide("Neo"), &wide("Neo game"), [10, 0, 0, 12], 16);
        let mut first = Wire::default();
        guest.connect(&mut first).unwrap();
        exchange(&mut host, &mut guest, first);
        assert_eq!(guest.ids(), (1, 2), "seated as client 2");
        let frame = |message: &Message<'_>| {
            let mut bytes = [0u8; FRAME_BYTES_MAX as usize];
            let length = encode(message, &mut bytes).unwrap();
            split(&bytes[..crate::index(length)])
        };
        let (kind, body) = frame(&Message::ClientLeft { id: 2 });
        assert_eq!(guest.receive(kind, &body, &mut Wire::default()), Ok(Notice::Closed));
        assert_eq!(guest.client_ids().collect::<Vec<_>>(), [1], "only the host listed");
        let mut crowd = Vec::new();
        let count = CLIENTS_U16;
        for id in 10..10 + count {
            crowd.extend(id.to_le_bytes());
            crowd.extend([0, 0]);
        }
        let clients = Clients { count, bytes: &crowd };
        let (kind, body) =
            frame(&Message::JoinReply { status: JOIN_ADMITTED, host: 1, you: 2, clients });
        let mut late = LanGuest::new(claim(&names), 16);
        late.connect(&mut Wire::default()).unwrap();
        assert_eq!(late.receive(kind, &body, &mut Wire::default()), Err(Error::Kind));
        assert_eq!(late.client_ids().count(), usize::from(count), "asked all the same");
    }

    /// A host of another version refuses the room join with the original's status, and the
    /// joiner stops there.
    #[test]
    fn another_version_is_refused_by_the_room() {
        let names = Names { name: wide("Port"), version: wide("v2.00.3750") };
        let mut guest = LanGuest::new(claim(&names), 16);
        let mut host = LanHost::new(&wide("Base"), &wide("Base game"), [10, 0, 0, 12], 16);
        host.require_version(&wide("v2.00.6345"), BASE_CONTENT);
        let announced = host.game_broadcast(crate::original::LOBBY_PORT);
        let mut games = Games::new(LAN_VERSION);
        assert!(games.hear([10, 0, 0, 1], &announced, 1), "base 1.13's game is listed too");
        let Broadcast::Game { summary, .. } = announced else { panic!("a game in full") };
        assert_eq!(summary.version, original_won::BASE_LAN_VERSION);
        let mut first = Wire::default();
        guest.connect(&mut first).unwrap();
        let notices = exchange(&mut host, &mut guest, first);
        assert!(notices.contains(&Notice::RoomRefused { status: 0x2711 }), "{notices:?}");
        assert_eq!(guest.phase(), Phase::RoomRefused(0x2711));
        let mut wire = Wire::default();
        assert_eq!(guest.receive(8, &[7], &mut wire), Ok(Notice::None), "no Start for it");
    }

    /// The browser keeps a game of its own LAN version from its full broadcast, refreshes it
    /// on "still here", drops it when gone, on another version, or after 30 s of silence.
    #[test]
    fn the_browser_lists_games() {
        let name = wide("Neo game");
        let summary = Summary {
            version: LAN_VERSION,
            in_progress: false,
            name: &name,
            level: 0,
            flags: 0,
            counts: [1, 8],
            options: [0, 0, 3],
        };
        let mut games = Games::new(LAN_VERSION);
        let at = [10, 0, 0, 12];
        assert!(games.hear(at, &Broadcast::Game { port: 33336, summary }, 1_000));
        assert_eq!(games.count(), 1);
        assert_eq!(games.iter().next().map(Game::name), Some(&name[..]));
        assert!(!games.hear(at, &Broadcast::Alive { port: 33336 }, 20_000), "a refresh only");
        games.expire(45_000);
        assert_eq!(games.count(), 1, "heard 25 s ago");
        games.expire(50_000);
        assert_eq!(games.count(), 0, "30 s of silence");
        assert!(!games.hear(at, &Broadcast::Alive { port: 33336 }, 51_000), "unknown: nothing");
        assert_eq!(games.count(), 0, "a type 2 alone teaches nothing");
        games.hear(at, &Broadcast::Game { port: 33336, summary }, 52_000);
        let other = Summary { version: LAN_VERSION ^ 1, ..summary };
        assert!(games.hear(at, &Broadcast::Game { port: 33336, summary: other }, 53_000));
        assert_eq!(games.count(), 0, "another version drops it");
        games.hear(at, &Broadcast::Game { port: 33336, summary }, 54_000);
        assert!(games.hear(at, &Broadcast::Gone { port: 33336 }, 55_000));
        assert_eq!(games.count(), 0);
    }

    mod fuzz_inputs;
}

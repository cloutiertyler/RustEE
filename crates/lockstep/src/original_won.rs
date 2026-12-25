//! The WON LAN lobby: what the original's "Other Multiplayer" → LAN speaks before the game
//! (`notes/network_transport.md` 3a and 3b). Three channels, none of them encrypted:
//!
//! - **Broadcasts** on UDP `LanBroadcastPort` (8585): `crate::original`'s [`Broadcast`]. A
//!   host answers a browser's "who is hosting?" (type 4) with its game in full (type 1).
//! - **Pings** on UDP `LobbyPort` (33336): `crate::original`'s ping and reply; the details are
//!   the room's sixteen options and the players' names ([`LanHost::ping_reply`]).
//! - **The lobby connection** on TCP `LobbyPort`: frames of a `u16` length that counts itself,
//!   a type byte and a body ([`next_frame`], [`frame`]). A join request and its reply, clients
//!   joining and leaving, chat, and game data, whose body is the game room's (`StagingLogic`,
//!   [`Staging`]) or Empire Earth's room (`crate::original_room`).
//!
//! [`LanHost`] is the host's side: it admits joiners, seats them in the room, relays chat and
//! room messages and starts the game, after which the original's clients connect to the host's
//! address on UDP 33334 as `-joinbyip` does (`EELobbyJoinGame` 0067e310), where
//! `crate::original_host` takes over. Like the rest of the crate it has no I/O: frames go to an
//! [`Outbox`] by the caller's connection number, and the caller owns sockets and clocks.

use crate::original::{
    Broadcast, LAN_GAME_TYPE, PING_DETAILS, PING_SUMMARY, PingReply, Summary, write_ping_reply,
};
use crate::original_engine::{Error, Reader, Writer};
use crate::original_room::{self, COLOUR, ConnectPhase, GameFile, PLAYER_OPTION, Room, Sink, To};

/// `ProductName` in the shipped `WONLobby.cfg`.
pub const PRODUCT_NAME: &[u8] = b"EmpireEarth";
/// The LAN version NeoEE announces, and the port with it: the product name's CRC carried on over
/// "2.0.0.5" **[sure: 0x8b57 in a NeoEE host's answers, 2026-12-21]**. A browser drops a game
/// whose summary carries another, name and all.
pub const LAN_VERSION: u16 = lan_version(PRODUCT_NAME, b"2.0.0.5");
/// The LAN version base 1.13 announces, over its `Version: 2.0.0.0` **[likely: read, not
/// captured]**. Neither release's `WONLobby.cfg` or `zzWONVersion.cfg` sets `LanVersion`, and the
/// configuration's reader then gives it the value of `Version` (00743dc0:
/// an empty string at `+0xa8` is assigned the one at `+0x98`). The port lists such
/// games too, and announces it when it hosts for base clients.
pub const BASE_LAN_VERSION: u16 = lan_version(PRODUCT_NAME, b"2.0.0.0");
const _: () = assert!(LAN_VERSION == 0x8b57, "as captured");
const _: () = assert!(BASE_LAN_VERSION == 0x8b49, "another release's");

/// The lobby connection's message types (`LanLogic`, 007ceea0, 007cb8e0, 007ccc50, 007cd200,
/// 007ce0c0, 007cd2e0, slots 9 to 11).
pub const JOIN_REQUEST: u8 = 1;
pub const JOIN_REPLY: u8 = 2;
pub const CLIENT_JOINED: u8 = 3;
pub const CLIENT_LEFT: u8 = 4;
pub const CHAT: u8 = 5;
pub const CHAT_RELAY: u8 = 6;
/// A client's keep-alive, an empty body: `LanLogic`'s timer (007cb7a0, handler 007cb660) sends
/// it when the client has sent nothing for 120 s; on the host the same timer closes a client it
/// has heard nothing from for 300 s.
pub const KEEP_ALIVE: u8 = 7;
pub const GAME_DATA: u8 = 8;
/// A client sends a keep-alive after this long without sending (007cb660: `>= 0x78`).
pub const KEEP_ALIVE_SECONDS: u32 = 120;
/// A host closes a client it has not heard from for longer than this (007cb660: `> 0x12c`).
pub const SILENCE_SECONDS_MAX: u32 = 300;
const _: () = assert!(SILENCE_SECONDS_MAX > KEEP_ALIVE_SECONDS, "a quiet client keeps alive");
/// Join reply statuses (007cb8e0): admitted, a wrong password, another network.
pub const JOIN_ADMITTED: u16 = 0;
pub const JOIN_WRONG_PASSWORD: u16 = 2;
pub const JOIN_OTHER_NETWORK: u16 = 3;
/// The game room's statuses for its own join (00792940), besides `original_room`'s.
pub const ROOM_FULL: u16 = 2;
pub const ROOM_IN_PROGRESS: u16 = 3;
pub const ROOM_NAME_TAKEN: u16 = 8;
/// A whisper: the relay goes to the target and the sender only (007cd2e0).
pub const CHAT_WHISPER: u16 = 4;
/// A line for the sender's team: the relay goes to its teammates and itself (007cd2e0).
pub const CHAT_TEAM: u16 = 0x100;

/// The game room's message types, the first byte of a game-data body (007dacd0). Types 0x64
/// and up are Empire Earth's room (`original_room`).
pub const STAGING_JOIN: u8 = 1;
pub const STAGING_REPLY: u8 = 2;
pub const STAGING_PLAYER: u8 = 3;
pub const STAGING_READY: u8 = 4;
pub const STAGING_READY_RELAY: u8 = 5;
pub const STAGING_CLOSED: u8 = 6;
pub const STAGING_START: u8 = 7;
pub const STAGING_REMOVED: u8 = 10;

/// The longest frame this port reads or writes. The original's length can escape to a `u32`
/// past 65535 (006a39d0); nothing in a LAN lobby comes near this bound (a whole room state is
/// under 700 bytes), so longer frames are refused.
pub const FRAME_BYTES_MAX: u32 = 4096;
/// The most clients a host keeps, itself included: eight seats and room to refuse more.
pub const CLIENTS_MAX: u32 = 16;
/// A player's name, in UTF-16 bytes, at most; longer names are cut to this.
pub const NAME_BYTES_MAX: u32 = original_room::NAME_BYTES_MAX;
/// The host's own client id: the first the numbering gives (007cb290, from 007ce920).
pub const HOST_ID: u16 = 1;
/// A record in a room reply: the client's id, its ping, ready and its seat.
const PLAYER_ENTRY_BYTES: u32 = 2 + RECORD_BYTES;
const RECORD_BYTES: u32 = 2 + 1 + 1;

const _: () = assert!(FRAME_BYTES_MAX <= u16::MAX as u32, "a frame's length fits its u16");
const _: () = assert!(CLIENTS_MAX < u16::MAX as u32 - 1, "ids skip 0 and 0xffff");
const _: () = assert!(NAME_BYTES_MAX % 2 == 0, "whole UTF-16 units");

/// The CRC-16 the lobby versions with (0069c210 over the table at 008bd670): polynomial
/// 0x8005, most significant bit first, no reflection, continuing from `crc`. The table in the
/// binary's `.data` begins `0000 8005 800f 000a`, this polynomial's.
pub const fn crc16(mut crc: u16, bytes: &[u8]) -> u16 {
    let mut at = 0;
    while at < bytes.len() {
        crc ^= (bytes[at] as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 };
            bit += 1;
        }
        at += 1;
    }
    crc
}

/// A lobby's LAN version (00750d80, into `+0xb6`): the CRC from 0 over `ProductName` then
/// `LanVersion`. A browser drops a game whose summary carries another (007923e0).
pub const fn lan_version(product: &[u8], lan: &[u8]) -> u16 {
    crc16(crc16(0, product), lan)
}

/// Same network, as a LAN host checks a joiner (007cb8e0): the joiner's address shares its
/// first two octets with the address the host's name resolves to; otherwise status 3.
pub fn same_network(host: [u8; 4], joiner: [u8; 4]) -> bool {
    let same = host[0] == joiner[0] && host[1] == joiner[1];
    assert!(!same || host[..2] == joiner[..2], "the first two octets");
    assert!(same || host[..2] != joiner[..2], "they differ");
    same
}

/// A whole frame read from a stream: its total length, its type and its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame<'a> {
    pub length: u32,
    pub kind: u8,
    pub body: &'a [u8],
}

/// The first whole frame at the front of `stream`, or none yet when more bytes are needed. A
/// length under 3 or over [`FRAME_BYTES_MAX`] is refused.
pub fn next_frame(stream: &[u8]) -> Result<Option<Frame<'_>>, Error> {
    if stream.len() < 2 {
        return Ok(None);
    }
    let length = u32::from(u16::from_le_bytes([stream[0], stream[1]]));
    if !(3..=FRAME_BYTES_MAX).contains(&length) {
        return Err(Error::Truncated);
    }
    if stream.len() < crate::index(length) {
        return Ok(None);
    }
    let kind = stream[2];
    let body = &stream[3..crate::index(length)];
    assert_eq!(body.len() + 3, crate::index(length), "the length counts itself and the type");
    assert!(length <= FRAME_BYTES_MAX, "bounded");
    Ok(Some(Frame { length, kind, body }))
}

/// A frame of `kind` with `body` into `out`, returning its length.
pub fn frame(kind: u8, body: &[u8], out: &mut [u8]) -> Result<u32, Error> {
    let length = u32::try_from(body.len()).map_err(|_| Error::Truncated)? + 3;
    if length > FRAME_BYTES_MAX {
        return Err(Error::Truncated);
    }
    let mut w = Writer { bytes: out, at: 0 };
    w.put(&u16::try_from(length).expect("bounded").to_le_bytes())?;
    w.put(&[kind])?;
    w.put(body)?;
    assert_eq!(w.at, length, "the whole frame");
    let read = next_frame(&w.bytes[..crate::index(length)]);
    assert_eq!(read, Ok(Some(Frame { length, kind, body })), "reads back");
    Ok(length)
}

/// A WON string: a `u16` count of UTF-16 units, then the units.
fn put_wide(w: &mut Writer<'_>, text: &[u8]) -> Result<(), Error> {
    if text.len() % 2 != 0 {
        return Err(Error::Text);
    }
    let units = u16::try_from(text.len() / 2).map_err(|_| Error::Text)?;
    let before = w.at;
    w.put(&units.to_le_bytes())?;
    w.put(text)?;
    assert_eq!(w.at - before, 2 + u32::from(units) * 2, "the count and the units");
    assert!(w.at >= 2, "the count is in");
    Ok(())
}

fn take_wide<'a>(r: &mut Reader<'a>) -> Result<&'a [u8], Error> {
    let units = r.u16()?;
    let text = r.take(u32::from(units) * 2)?;
    assert_eq!(text.len(), usize::from(units) * 2, "two bytes a unit");
    assert_eq!(text.len() % 2, 0, "whole units");
    Ok(text)
}

/// The clients a join reply lists: a count and that many `u16` ids, each with a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clients<'a> {
    pub count: u16,
    /// The entries as they travel, already checked to hold `count` of them exactly.
    pub bytes: &'a [u8],
}

impl<'a> Clients<'a> {
    /// The `index`th entry's id and name (UTF-16 bytes), walking from the first.
    pub fn get(&self, index: u16) -> Option<(u16, &'a [u8])> {
        if index >= self.count {
            return None;
        }
        let mut r = Reader { bytes: self.bytes, at: 0 };
        for _ in 0..index {
            r.u16().ok()?;
            take_wide(&mut r).ok()?;
        }
        let entry = (r.u16().ok()?, take_wide(&mut r).ok()?);
        assert!(index < self.count, "one of the listed");
        assert!(crate::index(r.at) <= self.bytes.len(), "inside the list");
        Some(entry)
    }
}

/// A listed game's details, as a ping reply carries them (`EELobbyGame::ReadDetails` 0067962e):
/// the sixteen options, then the names of the people in the room (`EELobbyGame::GetFile`
/// 00678cb5 gives them by their place, an empty one past the last).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Details<'a> {
    pub options: [u32; original_room::OPTIONS as usize],
    pub players: u8,
    /// The names as they travel, already checked to hold `players` of them.
    names: &'a [u8],
}

impl<'a> Details<'a> {
    /// Reads the details: an option past its limit is not stored, so it stays 0, and no bytes
    /// after the options mean no names. `generators` is the number of random-map scripts.
    pub fn read(bytes: &'a [u8], generators: u32) -> Result<Details<'a>, Error> {
        let mut r = Reader { bytes, at: 0 };
        let mut options = [0; original_room::OPTIONS as usize];
        for option in 0..original_room::OPTIONS {
            let value = original_room::read_option(&mut r, option)?;
            if value < original_room::limit(option, generators) {
                options[usize::from(option)] = value;
            }
        }
        let options_end = r.at;
        let players = if crate::index(r.at) < bytes.len() { r.u8()? } else { 0 };
        let names = &bytes[crate::index(r.at)..];
        for _ in 0..players {
            take_wide(&mut r)?;
        }
        assert_eq!(options_end, options_bytes(), "the options at their widths");
        assert!(options[0] < 3, "a game type");
        Ok(Details { options, players, names })
    }

    /// The `index`th person's name (UTF-16 bytes), or none past the last.
    pub fn name(&self, index: u8) -> Option<&'a [u8]> {
        if index >= self.players {
            return None;
        }
        let mut r = Reader { bytes: self.names, at: 0 };
        for _ in 0..index {
            take_wide(&mut r).ok()?;
        }
        let name = take_wide(&mut r).ok()?;
        assert_eq!(name.len() % 2, 0, "whole units");
        assert!(crate::index(r.at) <= self.names.len(), "inside the names");
        Some(name)
    }
}

/// A lobby connection message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message<'a> {
    JoinRequest {
        name: &'a [u8],
        password: &'a [u8],
    },
    /// The status; on admission the host's id, the joiner's, and every client with its name.
    JoinReply {
        status: u16,
        host: u16,
        you: u16,
        clients: Clients<'a>,
    },
    ClientJoined {
        id: u16,
        name: &'a [u8],
    },
    ClientLeft {
        id: u16,
    },
    /// Client to host: flags, text, the target id.
    Chat {
        flags: u16,
        text: &'a [u8],
        target: u16,
    },
    /// Host to clients: the sender's id comes from its connection, not from the message.
    ChatRelay {
        flags: u16,
        sender: u16,
        text: &'a [u8],
        target: u16,
    },
    GameData(&'a [u8]),
    /// Client to host, every 120 s without other traffic: nothing but the time it arrives.
    KeepAlive,
}

/// Reads a frame's body by its type. Bytes after the fields are left unread, as the original's
/// readers leave them (007cc110 takes the join reply's list and returns; nothing asks whether
/// the buffer is at its end), so a host that writes more than the retail game is still joined.
pub fn decode(kind: u8, body: &[u8]) -> Result<Message<'_>, Error> {
    let mut r = Reader { bytes: body, at: 0 };
    let message = match kind {
        JOIN_REQUEST => {
            Message::JoinRequest { name: take_wide(&mut r)?, password: take_wide(&mut r)? }
        }
        JOIN_REPLY => decode_join_reply(&mut r)?,
        CLIENT_JOINED => Message::ClientJoined { id: r.u16()?, name: take_wide(&mut r)? },
        CLIENT_LEFT => Message::ClientLeft { id: r.u16()? },
        CHAT => Message::Chat { flags: r.u16()?, text: take_wide(&mut r)?, target: r.u16()? },
        CHAT_RELAY => Message::ChatRelay {
            flags: r.u16()?,
            sender: r.u16()?,
            text: take_wide(&mut r)?,
            target: r.u16()?,
        },
        GAME_DATA => Message::GameData(r.rest()),
        KEEP_ALIVE => Message::KeepAlive,
        _ => return Err(Error::Kind),
    };
    assert!(crate::index(r.at) <= body.len(), "within the body");
    assert!(kind <= GAME_DATA, "a known type");
    Ok(message)
}

fn decode_join_reply<'a>(r: &mut Reader<'a>) -> Result<Message<'a>, Error> {
    let status = r.u16()?;
    if status != JOIN_ADMITTED {
        let empty = Clients { count: 0, bytes: &[] };
        return Ok(Message::JoinReply { status, host: 0, you: 0, clients: empty });
    }
    let (host, you, count) = (r.u16()?, r.u16()?, r.u16()?);
    let start = r.at;
    for _ in 0..count {
        r.u16()?;
        take_wide(r)?;
    }
    let bytes = &r.bytes[crate::index(start)..crate::index(r.at)];
    assert!(r.at >= start, "the list read");
    assert!(count == 0 || !bytes.is_empty(), "entries for a count");
    Ok(Message::JoinReply { status, host, you, clients: Clients { count, bytes } })
}

/// Writes `message` as a whole frame into `out`, returning its length.
pub fn encode(message: &Message<'_>, out: &mut [u8]) -> Result<u32, Error> {
    let mut body = [0u8; FRAME_BYTES_MAX as usize];
    let mut w = Writer { bytes: &mut body, at: 0 };
    let kind = match *message {
        Message::JoinRequest { name, password } => {
            put_wide(&mut w, name)?;
            put_wide(&mut w, password)?;
            JOIN_REQUEST
        }
        Message::JoinReply { status, host, you, clients } => {
            w.put(&status.to_le_bytes())?;
            if status == JOIN_ADMITTED {
                for word in [host, you, clients.count] {
                    w.put(&word.to_le_bytes())?;
                }
                w.put(clients.bytes)?;
            }
            JOIN_REPLY
        }
        Message::ClientJoined { id, name } => {
            w.put(&id.to_le_bytes())?;
            put_wide(&mut w, name)?;
            CLIENT_JOINED
        }
        Message::ClientLeft { id } => {
            w.put(&id.to_le_bytes())?;
            CLIENT_LEFT
        }
        Message::Chat { flags, text, target } => {
            w.put(&flags.to_le_bytes())?;
            put_wide(&mut w, text)?;
            w.put(&target.to_le_bytes())?;
            CHAT
        }
        Message::ChatRelay { flags, sender, text, target } => {
            w.put(&flags.to_le_bytes())?;
            w.put(&sender.to_le_bytes())?;
            put_wide(&mut w, text)?;
            w.put(&target.to_le_bytes())?;
            CHAT_RELAY
        }
        Message::GameData(data) => {
            w.put(data)?;
            GAME_DATA
        }
        Message::KeepAlive => KEEP_ALIVE,
    };
    let length = w.at;
    let written = frame(kind, &body[..crate::index(length)], out)?;
    assert_eq!(written, length + 3, "the prefix and the type");
    assert_eq!(out[2], kind, "the type after the length");
    Ok(written)
}

/// A player's record in the game room (00794530, read 007944b0): the `u16` the joiner sent
/// with its join (its ping to the host, the game's `+0x64`), whether it is ready, and Empire
/// Earth's player data, the slot it sits in (`EELobbyPlayer` slot 1, 006800f8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub ping: u16,
    pub ready: bool,
    pub slot: u8,
}

fn put_record(w: &mut Writer<'_>, record: Record) -> Result<(), Error> {
    let before = w.at;
    w.put(&record.ping.to_le_bytes())?;
    w.put(&[u8::from(record.ready), record.slot])?;
    assert_eq!(w.at - before, RECORD_BYTES, "a whole record");
    assert!(w.at >= RECORD_BYTES, "written");
    Ok(())
}

fn take_record(r: &mut Reader<'_>) -> Result<Record, Error> {
    let before = r.at;
    let record = Record { ping: r.u16()?, ready: r.u8()? != 0, slot: r.u8()? };
    assert_eq!(r.at - before, RECORD_BYTES, "a whole record");
    assert!(record.slot == r.bytes[crate::index(r.at - 1)], "the last byte the slot");
    Ok(record)
}

/// The players a room reply lists: a count and that many fixed entries (id and record).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Players<'a> {
    pub count: u16,
    pub bytes: &'a [u8],
}

impl Players<'_> {
    /// The `index`th player's client id and record.
    pub fn get(&self, index: u16) -> Option<(u16, Record)> {
        if index >= self.count {
            return None;
        }
        let at = u32::from(index) * PLAYER_ENTRY_BYTES;
        let mut r = Reader { bytes: self.bytes, at };
        let entry = (r.u16().ok()?, take_record(&mut r).ok()?);
        assert_eq!(r.at, at + PLAYER_ENTRY_BYTES, "one entry");
        assert!(index < self.count, "listed");
        Some(entry)
    }
}

/// A game room message (`StagingLogic`, 007dacd0), the body of a game-data message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Staging<'a> {
    /// Client to host (00792690, `EELobbyGame` slot 13): the ping, the game's version string
    /// (UTF-16) and its version number (`DAT_00913260`, `DAT_00919868`).
    Join { ping: u16, version: &'a [u8], number: u32 },
    /// Host to the joiner (00792c00): the status; on admission every player and then Empire
    /// Earth's room state without client ids (006799d9).
    Reply { status: u16, players: Players<'a>, room: &'a [u8] },
    /// Host to all (007da430): a player joined the room.
    Player { id: u16, record: Record },
    /// Client to host: ready or not.
    Ready(bool),
    /// Host to all (007da7a0): a player's ready changed.
    ReadyRelay { id: u16, ready: bool },
    /// Host to all: the game was closed. A client's staging dispatch (007dacd0, its jump table
    /// at 007dae78 indexed by type − 1) hands type 6 to 007daaf0, which, when the room is not
    /// its own (`FUN_007daf90`: `+0x40`'s byte `+0x15`), leaves it (`FUN_007dbde0(0)`) and
    /// shows a message (`FUN_00744170`).
    Closed,
    /// Host to all: start (007dac40); a client's lobby returns 1 and it joins the game.
    Start,
    /// Empire Earth's room, 0x64 and up: the whole body, its type included.
    Room(&'a [u8]),
    /// Host to all (007dc270, the host's Kick and a seat closed under a player): `id` is removed
    /// from the game, kicked or banned. The client named leaves and says so (007dbf90); the
    /// others only note it in the chat.
    Removed { id: u16, banned: bool },
    /// Types 8 and 9 (pings) and others this port does not act on, whole.
    Other(&'a [u8]),
}

/// Reads a game-data body, leaving bytes after the fields unread ([`decode`]).
pub fn decode_staging(body: &[u8]) -> Result<Staging<'_>, Error> {
    let Some((&kind, fields)) = body.split_first() else { return Err(Error::Truncated) };
    let mut r = Reader { bytes: fields, at: 0 };
    let staging = match kind {
        STAGING_JOIN => {
            Staging::Join { ping: r.u16()?, version: take_wide(&mut r)?, number: r.u32()? }
        }
        STAGING_REPLY => decode_staging_reply(&mut r)?,
        STAGING_PLAYER => Staging::Player { id: r.u16()?, record: take_record(&mut r)? },
        STAGING_READY => Staging::Ready(r.u8()? != 0),
        STAGING_READY_RELAY => Staging::ReadyRelay { id: r.u16()?, ready: r.u8()? != 0 },
        STAGING_CLOSED => Staging::Closed,
        STAGING_START => Staging::Start,
        STAGING_REMOVED => Staging::Removed { id: r.u16()?, banned: r.u8()? != 0 },
        0x64.. => Staging::Room(body),
        _ => Staging::Other(body),
    };
    if matches!(staging, Staging::Room(_) | Staging::Other(_)) {
        r.rest();
    }
    assert!(crate::index(r.at) <= fields.len(), "within the body");
    assert!(!body.is_empty(), "a type at least");
    Ok(staging)
}

fn decode_staging_reply<'a>(r: &mut Reader<'a>) -> Result<Staging<'a>, Error> {
    let status = r.u16()?;
    let none = Players { count: 0, bytes: &[] };
    if status != JOIN_ADMITTED {
        return Ok(Staging::Reply { status, players: none, room: &[] });
    }
    let count = r.u16()?;
    let bytes = r.take(u32::from(count) * PLAYER_ENTRY_BYTES)?;
    let room = r.rest();
    assert_eq!(bytes.len(), usize::from(count) * PLAYER_ENTRY_BYTES as usize, "fixed entries");
    assert!(crate::index(r.at) == r.bytes.len(), "the room state is the rest");
    Ok(Staging::Reply { status, players: Players { count, bytes }, room })
}

/// Writes a game-data body into `out`, returning its length. A reply's players are written as
/// given: [`LanHost`] builds them.
pub fn encode_staging(staging: &Staging<'_>, out: &mut [u8]) -> Result<u32, Error> {
    let mut w = Writer { bytes: out, at: 0 };
    match *staging {
        Staging::Join { ping, version, number } => {
            w.put(&[STAGING_JOIN])?;
            w.put(&ping.to_le_bytes())?;
            put_wide(&mut w, version)?;
            w.put(&number.to_le_bytes())?;
        }
        Staging::Reply { status, players, room } => {
            w.put(&[STAGING_REPLY])?;
            w.put(&status.to_le_bytes())?;
            if status == JOIN_ADMITTED {
                w.put(&players.count.to_le_bytes())?;
                w.put(players.bytes)?;
                w.put(room)?;
            }
        }
        Staging::Player { id, record } => {
            w.put(&[STAGING_PLAYER])?;
            w.put(&id.to_le_bytes())?;
            put_record(&mut w, record)?;
        }
        Staging::Ready(ready) => w.put(&[STAGING_READY, u8::from(ready)])?,
        Staging::ReadyRelay { id, ready } => {
            w.put(&[STAGING_READY_RELAY])?;
            w.put(&id.to_le_bytes())?;
            w.put(&[u8::from(ready)])?;
        }
        Staging::Closed => w.put(&[STAGING_CLOSED])?,
        Staging::Start => w.put(&[STAGING_START])?,
        Staging::Removed { id, banned } => {
            w.put(&[STAGING_REMOVED])?;
            w.put(&id.to_le_bytes())?;
            w.put(&[u8::from(banned)])?;
        }
        Staging::Room(body) | Staging::Other(body) => w.put(body)?,
    }
    let length = w.at;
    assert!(length >= 1, "a type at least");
    assert!(crate::index(length) <= w.bytes.len(), "within the buffer");
    Ok(length)
}

/// Where a host's frames go: to the caller's connection `connection`.
pub trait Outbox {
    fn send(&mut self, connection: u32, frame: &[u8]);
}

/// What the host's caller is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Nothing to report.
    None,
    /// A connection joined the lobby as client `id`.
    Joined { id: u16 },
    /// A join was refused with `status`; the caller closes the connection.
    Refused { status: u16 },
    /// Client `id` took a seat in the room.
    Seated { id: u16, slot: u8 },
    /// The room refused client `id` with `status`.
    RoomRefused { id: u16, status: u16 },
    /// Client `id` said something the host's player hears; the text is the relay's.
    Chat { id: u16 },
    /// Client `id` is ready, or not.
    Ready { id: u16, ready: bool },
}

/// One client in the host's lobby.
#[derive(Clone, Copy, Debug)]
struct Client {
    id: u16,
    connection: u32,
    name: [u8; NAME_BYTES_MAX as usize],
    name_length: u8,
    /// Its record, once it is in the room.
    record: Option<Record>,
    /// When the host last heard from it, in `time()` seconds (stamped 007cc420).
    heard: u32,
}

impl Client {
    fn name(&self) -> &[u8] {
        assert!(u32::from(self.name_length) <= NAME_BYTES_MAX, "bounded");
        assert_eq!(self.name_length % 2, 0, "whole units");
        &self.name[..usize::from(self.name_length)]
    }
}

/// The room messages one received body can make the host send, at most, and their size.
const QUEUED_MAX: u32 = 8;
const QUEUED_BYTES_MAX: u32 = 768;

/// Collects what the room sends while it handles one body, for the host to deliver after.
struct Queue {
    bodies: [[u8; QUEUED_BYTES_MAX as usize]; QUEUED_MAX as usize],
    lengths: [u32; QUEUED_MAX as usize],
    to: [To; QUEUED_MAX as usize],
    count: u32,
    /// A person who joined the host's own team (false) or left it (true).
    team: Option<(u16, bool)>,
    /// The person whose seat the host gave away.
    unseated: Option<u16>,
}

impl Queue {
    fn new() -> Queue {
        let queue = Queue {
            bodies: [[0; QUEUED_BYTES_MAX as usize]; QUEUED_MAX as usize],
            lengths: [0; QUEUED_MAX as usize],
            to: [To::Host; QUEUED_MAX as usize],
            count: 0,
            team: None,
            unseated: None,
        };
        assert_eq!(queue.count, 0, "empty");
        assert!(queue.lengths.iter().all(|l| *l == 0), "nothing held");
        queue
    }
}

impl Sink for Queue {
    fn send(&mut self, to: To, body: &[u8]) {
        // A body over the bound or past the queue's room is dropped: the room's own bodies are
        // under 700 bytes and one received body makes at most a few.
        let Ok(length) = u32::try_from(body.len()) else { return };
        if self.count >= QUEUED_MAX || length > QUEUED_BYTES_MAX {
            return;
        }
        let at = crate::index(self.count);
        self.bodies[at][..body.len()].copy_from_slice(body);
        (self.lengths[at], self.to[at]) = (length, to);
        self.count += 1;
        assert!(self.count <= QUEUED_MAX, "bounded");
        assert_eq!(self.lengths[at], length, "kept");
    }

    fn event(&mut self, event: original_room::Event) {
        if let original_room::Event::TeamChanged { client, left } = event {
            self.team = Some((client, left));
        }
        if let original_room::Event::Kick(client) = event {
            self.unseated = Some(client);
        }
    }
}

/// The host of a WON LAN game (`LanLogic` and `StagingLogic` as host, with Empire Earth's
/// room): its clients, itself first, and the room they sit in.
#[derive(Debug)]
pub struct LanHost {
    clients: [Option<Client>; CLIENTS_MAX as usize],
    next_id: u16,
    room: Room,
    game_name: [u8; NAME_BYTES_MAX as usize],
    game_name_length: u8,
    /// The skill level, 0 (Open) to 4 (Expert), Host Game's dialog chose (`CreateGameDialog`
    /// 007e1990 writes it at the game record's +0x30): the summary's level.
    level: u8,
    /// The password a joiner must give (UTF-16), empty for an open game (007e1990 sets the
    /// record's password only under Password Protect).
    password: [u8; NAME_BYTES_MAX as usize],
    password_length: u8,
    /// The address the host's name resolves to, for the joiners' network check.
    address: [u8; 4],
    /// The version string (UTF-16) and number joiners must match, or none to take any: a port
    /// addition, since the port's own build has no retail version to compare.
    version: Option<([u8; NAME_BYTES_MAX as usize], u8, u32)>,
    started: bool,
    /// The connecting dialog's rows after Start, until it is cancelled.
    connecting: Option<ConnectPhase>,
    /// The last person to join or leave the host's team, until [`LanHost::take_team_change`].
    team_change: Option<(u16, bool)>,
}

/// The host's own connection number: it never sends to itself.
const OWN_CONNECTION: u32 = u32::MAX;

impl LanHost {
    /// A host named `player` hosting `game` (both UTF-16, cut to [`NAME_BYTES_MAX`]) from
    /// `address`, seated in slot 0 of a random-map room with `generators` map scripts.
    pub fn new(player: &[u8], game: &[u8], address: [u8; 4], generators: u32) -> LanHost {
        let mut room = Room::new(true, generators);
        room.seat_host(HOST_ID);
        let mut host = LanHost {
            clients: [None; CLIENTS_MAX as usize],
            next_id: HOST_ID + 1,
            room,
            game_name: [0; NAME_BYTES_MAX as usize],
            game_name_length: 0,
            level: 0,
            password: [0; NAME_BYTES_MAX as usize],
            password_length: 0,
            address,
            version: None,
            started: false,
            connecting: None,
            team_change: None,
        };
        host.game_name_length = copy_name(&mut host.game_name, game);
        let record = Record { ping: 0, ready: false, slot: 0 };
        host.clients[0] = Some(client(HOST_ID, OWN_CONNECTION, player, Some(record)));
        assert_eq!(host.room.own(), Some(0), "the host plays from slot 0");
        assert!(host.clients[0].is_some(), "the host is its own first client");
        host
    }

    /// The terms Host Game's dialog set (`CreateGameDialog` 007e1990): the skill level (0 to 4,
    /// anything else 0, as 007e1990 keeps it) and the password (UTF-16, empty for none, cut to
    /// [`NAME_BYTES_MAX`]: the dialog's box holds 32 characters).
    pub fn set_terms(&mut self, level: u8, password: &[u8]) {
        self.level = if level <= 4 { level } else { 0 };
        self.password_length = copy_name(&mut self.password, password);
        assert!(self.level <= 4, "a level of the combo");
        assert!(usize::from(self.password_length) <= password.len(), "never longer");
    }

    /// The password a joiner must give (UTF-16), empty for none.
    pub fn password(&self) -> &[u8] {
        let password = &self.password[..usize::from(self.password_length)];
        assert_eq!(password.len() % 2, 0, "whole units");
        password
    }

    /// Joiners must send this version string (UTF-16) and number (`EELobbyGame` slot 14).
    pub fn require_version(&mut self, version: &[u8], number: u32) {
        let mut kept = [0u8; NAME_BYTES_MAX as usize];
        let length = copy_name(&mut kept, version);
        self.version = Some((kept, length, number));
        assert!(u32::from(length) <= NAME_BYTES_MAX, "bounded");
        assert!(self.version.is_some(), "required");
    }

    pub fn room(&self) -> &Room {
        assert!(self.room.host(), "the host's room");
        assert_eq!(self.room.own(), Some(0), "from slot 0");
        &self.room
    }

    pub fn started(&self) -> bool {
        self.started
    }

    /// Client `id`'s name (UTF-16) and record, if it is here.
    pub fn client(&self, id: u16) -> Option<(&[u8], Option<Record>)> {
        let found = self.clients.iter().flatten().find(|c| c.id == id)?;
        assert_eq!(found.id, id, "the one asked for");
        assert!(id != 0, "ids start at 1");
        Some((found.name(), found.record))
    }

    /// The people in the room, the host included.
    pub fn players(&self) -> u16 {
        let count = self.clients.iter().flatten().filter(|c| c.record.is_some()).count();
        let count = u16::try_from(count).expect("bounded by the clients");
        assert!(count >= 1, "the host is in its room");
        assert!(u32::from(count) <= CLIENTS_MAX, "bounded");
        count
    }

    /// The game's summary (007922b0): the LAN version, in progress, the name, then the
    /// counts and Empire Earth's options 4, 0 and 2 (starting epoch, game type, map).
    pub fn summary(&self) -> Summary<'_> {
        let option = |o: u8| u8::try_from(self.room.option(o)).unwrap_or(u8::MAX);
        let summary = Summary {
            version: self.lan_version(),
            in_progress: self.started,
            name: &self.game_name[..usize::from(self.game_name_length)],
            level: self.level,
            // Bit 0: a password (007923e0).
            flags: u8::from(self.password_length != 0),
            counts: [self.players(), u16::try_from(self.room.capacity).expect("at most 8")],
            options: [
                option(original_room::STARTING_EPOCH),
                option(original_room::GAME_TYPE),
                option(original_room::MAP_TYPE),
            ],
        };
        assert!(summary.counts[1] <= 8, "at most eight seats");
        assert_eq!(summary.name.len() % 2, 0, "whole units");
        summary
    }

    /// The LAN version announced: base 1.13's when joiners must have base 1.13, else NeoEE's.
    fn lan_version(&self) -> u16 {
        let content = self.version.map(|(_, _, number)| number);
        let base = content == Some(crate::original_won_join::BASE_CONTENT);
        let version = if base { BASE_LAN_VERSION } else { LAN_VERSION };
        assert!(version != 0, "a CRC");
        assert_eq!(version == BASE_LAN_VERSION, base, "one release's");
        version
    }

    /// The broadcast that answers a browser's "who is hosting?" (007cfe10), naming `port`.
    pub fn game_broadcast(&self, port: u16) -> Broadcast<'_> {
        let broadcast = Broadcast::Game { port, summary: self.summary() };
        assert!(port != 0, "a lobby port");
        assert!(matches!(broadcast, Broadcast::Game { .. }), "a game in full");
        broadcast
    }
}

fn copy_name(target: &mut [u8; NAME_BYTES_MAX as usize], name: &[u8]) -> u8 {
    let kept = name.len().min(NAME_BYTES_MAX as usize) & !1;
    target[..kept].copy_from_slice(&name[..kept]);
    assert!(kept <= NAME_BYTES_MAX as usize, "bounded");
    assert_eq!(kept % 2, 0, "whole units");
    u8::try_from(kept).expect("at most 64")
}

fn client(id: u16, connection: u32, name: &[u8], record: Option<Record>) -> Client {
    let mut made = Client { id, connection, name: [0; 64], name_length: 0, record, heard: 0 };
    made.name_length = copy_name(&mut made.name, name);
    assert!(id != 0 && id != u16::MAX, "a usable id");
    assert!(made.name().len() <= name.len(), "never longer");
    made
}

/// The lobby connection, host side (007cb8e0, 007cd2e0, 007da430, 007da7a0).
impl LanHost {
    /// A frame's type and body from `connection`, whose peer is at `peer`. A connection that
    /// has not joined may only ask to; anything else from it is an error, as is a body that
    /// does not read. Types the host does not act on are ignored.
    pub fn receive(
        &mut self,
        connection: u32,
        kind: u8,
        body: &[u8],
        peer: [u8; 4],
        out: &mut dyn Outbox,
    ) -> Result<Notice, Error> {
        assert_ne!(connection, OWN_CONNECTION, "the host's own messages do not arrive");
        let joined = self.clients.iter().flatten().find(|c| c.connection == connection);
        let id = joined.map(|c| c.id);
        if kind != JOIN_REQUEST && kind != CHAT && kind != GAME_DATA {
            return Ok(Notice::None);
        }
        let notice = match (decode(kind, body)?, id) {
            (Message::JoinRequest { name, password }, None) => {
                self.join(connection, name, password, peer, out)?
            }
            (Message::Chat { flags, text, target }, Some(id)) => {
                if self.relay_chat(id, flags, text, target, out)? {
                    Notice::Chat { id }
                } else {
                    Notice::None
                }
            }
            (Message::GameData(data), Some(id)) => self.game_data(id, data, out)?,
            _ => return Err(Error::Kind),
        };
        assert!(notice != Notice::Joined { id: HOST_ID }, "the host never joins itself");
        assert!(self.clients[0].is_some_and(|c| c.id == HOST_ID), "the host stays first");
        Ok(notice)
    }

    /// A join request (007cb8e0): the network check, the password (the game's), a new id, then
    /// "joined" to everyone already here and the reply listing every client to the joiner.
    fn join(
        &mut self,
        connection: u32,
        name: &[u8],
        password: &[u8],
        peer: [u8; 4],
        out: &mut dyn Outbox,
    ) -> Result<Notice, Error> {
        let free = self.clients.iter().position(Option::is_none);
        let status = if !same_network(self.address, peer) {
            JOIN_OTHER_NETWORK
        } else if password != self.password() || free.is_none() {
            JOIN_WRONG_PASSWORD
        } else {
            JOIN_ADMITTED
        };
        let mut buffer = [0u8; FRAME_BYTES_MAX as usize];
        let empty = Clients { count: 0, bytes: &[] };
        if status != JOIN_ADMITTED {
            let reply = Message::JoinReply { status, host: 0, you: 0, clients: empty };
            let length = encode(&reply, &mut buffer)?;
            out.send(connection, &buffer[..crate::index(length)]);
            return Ok(Notice::Refused { status });
        }
        let id = self.take_id();
        let joiner = client(id, connection, name, None);
        let joined = Message::ClientJoined { id, name: joiner.name() };
        let length = encode(&joined, &mut buffer)?;
        self.send_all(&buffer[..crate::index(length)], out);
        self.clients[free.expect("checked")] = Some(joiner);
        let mut list = [0u8; FRAME_BYTES_MAX as usize];
        let (count, list_length) = self.write_clients(&mut list)?;
        let clients = Clients { count, bytes: &list[..crate::index(list_length)] };
        let reply = Message::JoinReply { status, host: HOST_ID, you: id, clients };
        let length = encode(&reply, &mut buffer)?;
        out.send(connection, &buffer[..crate::index(length)]);
        assert!(self.client(id).is_some(), "the joiner is kept");
        assert!(id != HOST_ID, "a new id");
        Ok(Notice::Joined { id })
    }

    /// The next client id: counting from the last, skipping 0, `0xffff` and ids in use
    /// (007cb290).
    fn take_id(&mut self) -> u16 {
        let mut id = self.next_id;
        for _ in 0..CLIENTS_MAX + 2 {
            let used = self.clients.iter().flatten().any(|c| c.id == id);
            if id != 0 && id != u16::MAX && !used {
                break;
            }
            id = id.wrapping_add(1);
        }
        self.next_id = id.wrapping_add(1);
        assert!(id != 0 && id != u16::MAX, "a usable id");
        assert!(self.clients.iter().flatten().all(|c| c.id != id), "unused");
        id
    }

    /// Every client's id and name, as a join reply lists them.
    fn write_clients(&self, out: &mut [u8]) -> Result<(u16, u32), Error> {
        let mut w = Writer { bytes: out, at: 0 };
        let mut count = 0u16;
        for joined in self.clients.iter().flatten() {
            w.put(&joined.id.to_le_bytes())?;
            put_wide(&mut w, joined.name())?;
            count += 1;
        }
        assert!(u32::from(count) <= CLIENTS_MAX, "bounded");
        assert!(count >= 2, "the host and the joiner");
        Ok((count, w.at))
    }

    /// Sends `frame` to every client but the host.
    fn send_all(&self, frame: &[u8], out: &mut dyn Outbox) {
        assert!(frame.len() >= 3, "a whole frame");
        assert!(self.clients[0].is_some_and(|c| c.connection == OWN_CONNECTION), "the host");
        for joined in self.clients.iter().flatten().filter(|c| c.connection != OWN_CONNECTION) {
            out.send(joined.connection, frame);
        }
    }

    /// Sends a game-data `body` to one client, or to all.
    fn send_data(&self, to: Option<u16>, body: &[u8], out: &mut dyn Outbox) -> Result<(), Error> {
        let mut buffer = [0u8; FRAME_BYTES_MAX as usize];
        let length = encode(&Message::GameData(body), &mut buffer)?;
        let frame = &buffer[..crate::index(length)];
        match to {
            None => self.send_all(frame, out),
            Some(id) => {
                let target = self.clients.iter().flatten().find(|c| c.id == id);
                if let Some(target) = target.filter(|c| c.connection != OWN_CONNECTION) {
                    out.send(target.connection, frame);
                }
            }
        }
        assert!(length > 3, "a body");
        assert_eq!(frame[2], GAME_DATA, "game data");
        Ok(())
    }

    /// A chat message relayed (007cd2e0): the sender from the connection. A whisper goes to
    /// the target and the sender, and to nobody when no client has the target's id; a line for
    /// the team to each client [`LanHost::hears_team`] says; any other to everyone. The host's
    /// own client is one of them in the original (007cd790 takes the relay as it would a
    /// host's): whether it hears the line.
    fn relay_chat(
        &self,
        sender: u16,
        flags: u16,
        text: &[u8],
        target: u16,
        out: &mut dyn Outbox,
    ) -> Result<bool, Error> {
        let relay = Message::ChatRelay { flags, sender, text, target };
        let mut buffer = [0u8; FRAME_BYTES_MAX as usize];
        let length = encode(&relay, &mut buffer)?;
        let frame = &buffer[..crate::index(length)];
        let hears = |id: u16| {
            if flags & CHAT_WHISPER != 0 {
                self.client(target).is_some() && (id == target || id == sender)
            } else {
                flags & CHAT_TEAM == 0 || self.hears_team(id, sender)
            }
        };
        for joined in self.clients.iter().flatten().filter(|c| c.connection != OWN_CONNECTION) {
            if hears(joined.id) {
                out.send(joined.connection, frame);
            }
        }
        assert!(sender != 0, "a client speaks");
        assert_eq!(frame[2], CHAT_RELAY, "a relay");
        Ok(hears(HOST_ID))
    }

    /// Whether client `id` hears what `sender` says to its team (007909e0): both sit in the
    /// room, and `id` is the sender or on its team (00794560, `EELobbyPlayer::IsTeammate`
    /// 0068011f: the same team, team 0 being none).
    fn hears_team(&self, id: u16, sender: u16) -> bool {
        let team = |id: u16| {
            let mut slots = (0..original_room::ROWS).filter_map(|at| self.room.slot(at));
            slots.find(|s| s.client == id).map(|s| s.options[usize::from(original_room::TEAM)])
        };
        let (Some(own), Some(theirs)) = (team(id), team(sender)) else { return false };
        assert!(id != 0 && sender != 0, "clients' ids count from 1");
        let hears = id == sender || (own != 0 && own == theirs);
        assert!(hears || id != sender, "what one says oneself is heard");
        hears
    }
}

/// The game room, host side.
impl LanHost {
    /// Tells everyone that client `id` is kicked, as the original's host does before it drops
    /// the client (007dc270); the caller then closes its connection.
    pub fn kicked(&self, id: u16, out: &mut dyn Outbox) -> Result<(), Error> {
        assert!(id != HOST_ID, "the host is not kicked");
        assert!(self.client(id).is_some(), "still here");
        let mut body = [0u8; 8];
        let length = encode_staging(&Staging::Removed { id, banned: false }, &mut body)?;
        self.send_data(None, &body[..crate::index(length)], out)
    }

    fn game_data(&mut self, id: u16, data: &[u8], out: &mut dyn Outbox) -> Result<Notice, Error> {
        let notice = match decode_staging(data)? {
            Staging::Join { ping, version, number } => {
                self.room_join(id, ping, (version, number), out)?
            }
            Staging::Ready(ready) => self.ready(id, ready, out)?,
            // A mod's message (NeoEE's dreXmod sends 0xe6 before its room join) is not the
            // room's: ignored rather than refused.
            Staging::Room(body) if body[0] <= original_room::CANCEL_CONNECT => {
                self.room_message(id, body, out)?;
                Notice::None
            }
            _ => Notice::None,
        };
        assert!(id != HOST_ID, "from a joined client");
        assert!(self.client(id).is_some(), "still here");
        Ok(notice)
    }

    /// The status a room join gets before Empire Earth's checks (00792940): full, in
    /// progress, or (with `AllowDuplicateNames` off, as shipped) a name already in the room.
    fn room_status(&self, id: u16) -> u16 {
        let name = self.client(id).map_or(&[][..], |c| c.0);
        let taken = self
            .clients
            .iter()
            .flatten()
            .any(|c| c.id != id && c.record.is_some() && c.name().eq_ignore_ascii_case(name));
        let status = if u32::from(self.players()) >= self.room.capacity {
            ROOM_FULL
        } else if self.started {
            ROOM_IN_PROGRESS
        } else if taken {
            ROOM_NAME_TAKEN
        } else {
            JOIN_ADMITTED
        };
        assert!(status != JOIN_ADMITTED || !self.started, "no seats once started");
        assert!(id != HOST_ID, "a joiner");
        status
    }

    /// A room join (007da430): checked, seated by Empire Earth's room, answered with every
    /// player and the room's state, then announced to everyone.
    fn room_join(
        &mut self,
        id: u16,
        ping: u16,
        version: (&[u8], u32),
        out: &mut dyn Outbox,
    ) -> Result<Notice, Error> {
        let at = self.clients.iter().position(|c| c.is_some_and(|c| c.id == id)).expect("here");
        let mut status = self.room_status(id);
        if self.clients[at].is_some_and(|c| c.record.is_some()) {
            status = ROOM_IN_PROGRESS;
        }
        let mut seat = Err(status);
        if status == JOIN_ADMITTED {
            let name = self.clients[at].expect("here").name;
            let length = usize::from(self.clients[at].expect("here").name_length);
            let ours = match &self.version {
                Some((kept, length, number)) => (&kept[..usize::from(*length)], *number),
                None => version,
            };
            seat = self.room.admit(id, &name[..length], version, ours);
        }
        let mut body = [0u8; FRAME_BYTES_MAX as usize];
        let Ok(slot) = seat else {
            let status = seat.expect_err("refused");
            let reply =
                Staging::Reply { status, players: Players { count: 0, bytes: &[] }, room: &[] };
            let length = encode_staging(&reply, &mut body)?;
            self.send_data(Some(id), &body[..crate::index(length)], out)?;
            return Ok(Notice::RoomRefused { id, status });
        };
        let record = Record { ping, ready: false, slot };
        self.clients[at].as_mut().expect("here").record = Some(record);
        let length = self.write_room_reply(&mut body)?;
        self.send_data(Some(id), &body[..crate::index(length)], out)?;
        let length = encode_staging(&Staging::Player { id, record }, &mut body)?;
        self.send_data(None, &body[..crate::index(length)], out)?;
        // The newcomer's colour, which only its own room works out for itself.
        let colour = self.room.slot(slot).map_or(0, |s| s.option(COLOUR));
        self.send_data(None, &[PLAYER_OPTION, slot, COLOUR, colour], out)?;
        assert_eq!(self.room.slot(slot).map(|s| s.client), Some(id), "seated");
        assert!(slot != 0, "slot 0 is the host's");
        Ok(Notice::Seated { id, slot })
    }

    /// A room reply admitting the latest joiner (00792c00): status 0, every player in the room
    /// with its record, then Empire Earth's room state without ids.
    fn write_room_reply(&self, out: &mut [u8]) -> Result<u32, Error> {
        let mut entries = [0u8; (CLIENTS_MAX * PLAYER_ENTRY_BYTES) as usize];
        let mut w = Writer { bytes: &mut entries, at: 0 };
        let mut count = 0u16;
        for joined in self.clients.iter().flatten() {
            let Some(record) = joined.record else { continue };
            w.put(&joined.id.to_le_bytes())?;
            put_record(&mut w, record)?;
            count += 1;
        }
        let players = Players {
            count,
            bytes: &entries[..crate::index(u32::from(count) * PLAYER_ENTRY_BYTES)],
        };
        let mut room = [0u8; 700];
        let room_length = self.room.write_state(false, &mut room)?;
        let reply = Staging::Reply {
            status: JOIN_ADMITTED,
            players,
            room: &room[..crate::index(room_length)],
        };
        let length = encode_staging(&reply, out)?;
        assert!(count >= 2, "the host and the joiner");
        assert!(length > room_length, "the players and the room");
        Ok(length)
    }

    /// Ready or not (007da7a0): relayed to everyone when it changes.
    fn ready(&mut self, id: u16, ready: bool, out: &mut dyn Outbox) -> Result<Notice, Error> {
        let at = self.clients.iter().position(|c| c.is_some_and(|c| c.id == id)).expect("here");
        let Some(record) = self.clients[at].as_mut().and_then(|c| c.record.as_mut()) else {
            return Ok(Notice::None);
        };
        if record.ready == ready {
            return Ok(Notice::None);
        }
        record.ready = ready;
        let mut body = [0u8; 8];
        let length = encode_staging(&Staging::ReadyRelay { id, ready }, &mut body)?;
        self.send_data(None, &body[..crate::index(length)], out)?;
        assert_eq!(length, 4, "type, id and the flag");
        assert!(self.client(id).is_some_and(|c| c.1.is_some_and(|r| r.ready == ready)));
        Ok(Notice::Ready { id, ready })
    }

    /// Empire Earth's room message from client `id`: the room handles it and what it sends
    /// goes out; what it sends to everyone comes back to the host's own room once, as the
    /// original's host delivers its own messages to itself (007cd790).
    fn room_message(&mut self, id: u16, body: &[u8], out: &mut dyn Outbox) -> Result<(), Error> {
        let Some((_, Some(record))) = self.client(id) else { return Ok(()) };
        let mut queue = Queue::new();
        self.room_receive((id, record.slot), body, &mut queue)?;
        self.deliver_own(&queue, out)?;
        assert!(queue.count <= QUEUED_MAX, "bounded");
        assert!(id != HOST_ID, "a client's message");
        Ok(())
    }

    fn room_receive(
        &mut self,
        from: (u16, u8),
        body: &[u8],
        sink: &mut Queue,
    ) -> Result<(), Error> {
        let clients = &self.clients;
        let seated = |id: u16| clients.iter().flatten().any(|c| c.id == id && c.record.is_some());
        // After Start the host's connecting dialog is open (`EELobbyConnectDialog::Run`
        // 0067748c), so each client's 0x68 is relayed as the 0x69 that marks its row; the
        // client's own dialog stays up, "Leave Game" and all, until every row is connected.
        let ctx = original_room::Context { seated: &seated, dialog: self.started };
        let before = sink.count;
        self.room.receive(from, body, ctx, sink)?;
        if from.0 == HOST_ID && original_room::clears_ready(body) {
            for record in self.clients.iter_mut().flatten().filter_map(|c| c.record.as_mut()) {
                record.ready = false;
            }
        }
        self.team_change = sink.team.take().or(self.team_change);
        // The 0x69 the host relays marks its own dialog's row too (0067c668).
        if let (&[original_room::CONNECT_STATUS, slot, on], Some(phase)) =
            (body, self.connecting.as_mut())
        {
            phase.set(slot, on != 0);
        }
        assert!(sink.count >= before, "only added to");
        assert!(self.room.host(), "the host's room");
        Ok(())
    }
}

/// The host's own controls: the options, the seats and the game file. What the room sends
/// to everyone goes to every client and back into the host's own room, as the original's host
/// delivers its own messages to itself (007cd790).
impl LanHost {
    /// Sets game option `option` (0067a268); whether it was stored.
    pub fn set_option(
        &mut self,
        option: u8,
        value: u32,
        out: &mut dyn Outbox,
    ) -> Result<bool, Error> {
        let mut queue = Queue::new();
        let stored = self.room.set_option(option, value, true, &mut queue);
        self.deliver_own(&queue, out)?;
        assert!(!stored || self.room.option(option) == value, "stored as asked");
        assert!(queue.count <= QUEUED_MAX, "bounded");
        Ok(stored)
    }

    /// Changes option `option` of slot `index` as the host (0067a4e6): a computer or a
    /// closed seat, an empty seat's team or colour, anyone's citizens; whether it went out.
    pub fn set_slot_option(
        &mut self,
        index: u8,
        option: u8,
        value: u8,
        out: &mut dyn Outbox,
    ) -> Result<bool, Error> {
        let mut queue = Queue::new();
        let sent = self.room.change_player_option(index, option, value, &mut queue);
        self.deliver_own(&queue, out)?;
        assert!(queue.count <= QUEUED_MAX, "bounded");
        assert!(!sent || queue.count >= 1, "a change goes out");
        Ok(sent)
    }

    /// Plays a scenario (or a saved game) the host holds.
    pub fn choose_file(
        &mut self,
        scenario: bool,
        file: GameFile,
        out: &mut dyn Outbox,
    ) -> Result<(), Error> {
        let mut queue = Queue::new();
        self.room.choose_file(scenario, file, &mut queue);
        self.deliver_own(&queue, out)?;
        assert!(self.room.plays_file(), "a file game");
        assert!(queue.count >= 1, "the state went out");
        Ok(())
    }

    /// Delivers what the host's room sent: to the clients, and what is for everyone or the
    /// host back into its own room.
    fn deliver_own(&mut self, queue: &Queue, out: &mut dyn Outbox) -> Result<(), Error> {
        let mut echoes = Queue::new();
        for at in 0..crate::index(queue.count) {
            let sent = &queue.bodies[at][..crate::index(queue.lengths[at])];
            match queue.to[at] {
                To::All => {
                    self.send_data(None, sent, out)?;
                    self.room_receive((HOST_ID, 0), sent, &mut echoes)?;
                }
                To::Client(target) => self.send_data(Some(target), sent, out)?,
                To::Host => self.room_receive((HOST_ID, 0), sent, &mut echoes)?,
            }
        }
        for at in 0..crate::index(echoes.count) {
            let sent = &echoes.bodies[at][..crate::index(echoes.lengths[at])];
            let to = if let To::Client(target) = echoes.to[at] { Some(target) } else { None };
            self.send_data(to, sent, out)?;
        }
        assert!(queue.count <= QUEUED_MAX, "bounded");
        assert!(echoes.count <= QUEUED_MAX, "bounded");
        Ok(())
    }
}

/// Leaving, starting and pings.
impl LanHost {
    /// `connection` closed: its client leaves the room and the lobby, and everyone is told.
    pub fn disconnect(
        &mut self,
        connection: u32,
        out: &mut dyn Outbox,
    ) -> Result<Option<u16>, Error> {
        assert_ne!(connection, OWN_CONNECTION, "the host does not leave its own game");
        let Some(at) =
            self.clients.iter().position(|c| c.is_some_and(|c| c.connection == connection))
        else {
            return Ok(None);
        };
        let gone = self.clients[at].take().expect("found");
        if let Some(record) = gone.record {
            let mut queue = Queue::new();
            self.room.left(gone.id, record.slot, gone.name(), false, &mut queue);
        }
        let mut buffer = [0u8; 8];
        let length = encode(&Message::ClientLeft { id: gone.id }, &mut buffer)?;
        self.send_all(&buffer[..crate::index(length)], out);
        assert!(self.client(gone.id).is_none(), "gone");
        assert_eq!(length, 5, "the prefix, the type and the id");
        Ok(Some(gone.id))
    }

    /// Start (007dac40 at each client): everyone's lobby closes into the game, which they
    /// join over the game port. The summary now says the game is in progress.
    pub fn start(&mut self, out: &mut dyn Outbox) -> Result<(), Error> {
        let mut body = [0u8; 4];
        let length = encode_staging(&Staging::Start, &mut body)?;
        self.send_data(None, &body[..crate::index(length)], out)?;
        self.started = true;
        self.connecting = Some(ConnectPhase::begin(&self.room).0);
        assert_eq!(length, 1, "a bare type");
        assert!(self.summary().in_progress, "in progress");
        Ok(())
    }

    /// The connecting dialog's rows, while the game connects.
    pub fn connecting(&self) -> Option<&ConnectPhase> {
        assert!(self.started || self.connecting.is_none(), "only after Start");
        assert!(self.room.host(), "the host's room");
        self.connecting.as_ref()
    }

    /// The host cancels its connecting dialog (`EELobbyRunConnectDialog` 0067c5d4): the game is
    /// open again, not in progress, and everyone's dialog is told to close (0x6a).
    pub fn cancel_start(&mut self, out: &mut dyn Outbox) -> Result<(), Error> {
        assert!(self.started, "a started game");
        self.started = false;
        self.connecting = None;
        let mut queue = Queue::new();
        self.room.send_cancel_connect(&mut queue);
        self.deliver_own(&queue, out)?;
        assert!(!self.summary().in_progress, "open again");
        Ok(())
    }

    /// The details a ping asks for (`EELobbyGame` slot 21, 00679590): the sixteen options at
    /// their widths, then the count and names of the people in the room.
    pub fn details(&self, out: &mut [u8]) -> Result<u32, Error> {
        let mut state = [0u8; 700];
        let length = self.room.write_state(false, &mut state)?;
        let options = options_bytes();
        let mut w = Writer { bytes: out, at: 0 };
        w.put(&state[..crate::index(options)])?;
        w.put(&[u8::try_from(self.players()).expect("bounded")])?;
        for joined in self.clients.iter().flatten().filter(|c| c.record.is_some()) {
            put_wide(&mut w, joined.name())?;
        }
        assert!(length >= options, "the state starts with the options");
        assert!(w.at > options, "the options and a count");
        Ok(w.at)
    }

    /// The reply to a ping `query` for a LAN game, or none when it is not one this host
    /// answers (another game type; or in progress, as `NoPingInProgress` is set).
    pub fn ping_reply(&self, query: &[u8], out: &mut [u8]) -> Option<u32> {
        let (id, game_type, flags) = crate::original::read_ping(query).ok()?;
        if game_type != LAN_GAME_TYPE || self.started {
            return None;
        }
        let flags = flags & (PING_SUMMARY | PING_DETAILS);
        let mut details = [0u8; 1024];
        let details_length =
            if flags & PING_DETAILS == 0 { 0 } else { self.details(&mut details).ok()? };
        let summary = (flags & PING_SUMMARY != 0).then(|| self.summary());
        let details = &details[..crate::index(details_length)];
        let length = write_ping_reply(&PingReply { id, flags, summary, details }, out).ok()?;
        assert!(length >= 4, "type, id and flags");
        assert!(flags & PING_DETAILS != 0 || details_length == 0, "details when asked");
        Some(length)
    }
}

/// The host's lobby timer (007cb7a0, its handler 007cb660) and what the screens need: the
/// clients by id, the host's own chat, and the room changed by the host's own controls.
impl LanHost {
    /// A frame arrived on `connection` at `now` (`time()` seconds): its client's last receipt
    /// (007cc420). A connection with no client yet is not stamped.
    pub fn stamp(&mut self, connection: u32, now: u32) {
        let found = self.clients.iter_mut().flatten().find(|c| c.connection == connection);
        if let Some(client) = found {
            client.heard = now;
            assert_ne!(client.connection, OWN_CONNECTION, "the host hears no frame of its own");
        }
        assert!(self.clients[0].is_some_and(|c| c.id == HOST_ID), "the host stays first");
    }

    /// The first client the host has not heard from for more than [`SILENCE_SECONDS_MAX`] at
    /// `now` (007cb660: `time() - receipt > 0x12c`), by its connection: the caller closes it
    /// and [`LanHost::disconnect`]s it, as the timer closes the client's connection.
    pub fn silent(&self, now: u32) -> Option<u32> {
        let late = |c: &&Client| now.saturating_sub(c.heard) > SILENCE_SECONDS_MAX;
        let found = self.clients.iter().flatten().filter(|c| c.id != HOST_ID).find(late);
        assert!(found.is_none_or(|c| c.connection != OWN_CONNECTION), "never the host");
        assert!(found.is_none_or(|c| now > c.heard), "silent for a while");
        found.map(|c| c.connection)
    }

    /// The person who joined the host's own team (false) or left it (true) since the last call,
    /// for the room's chat (`PlayerTeamChangedEvent` 00745ff0, posted by 00679ffc).
    pub fn take_team_change(&mut self) -> Option<(u16, bool)> {
        let change = self.team_change.take();
        assert!(self.team_change.is_none(), "taken");
        assert!(change.is_none_or(|(id, _)| id != HOST_ID), "its own change is not news");
        change
    }

    /// The ids of the clients in the lobby, the host first.
    pub fn client_ids(&self) -> impl Iterator<Item = u16> + '_ {
        assert!(self.clients[0].is_some_and(|c| c.id == HOST_ID), "the host first");
        assert!(self.clients.iter().flatten().all(|c| c.id != 0), "usable ids");
        self.clients.iter().flatten().map(|c| c.id)
    }

    /// The host says `text` (UTF-16) to everyone: the relay its clients receive, from the
    /// host's own id, 007cd2e0's frame. The host's own line goes the client's way, as a chat
    /// (5, 007ce0c0), but the send (007ccb00) on the host hands it to its own receipt (007cd790)
    /// with the host's own client (`+0xb0`), so 007cd2e0 relays it as 6 under that client's id,
    /// to everyone when neither whisper (4) nor team (`0x100`) is flagged (007ccc50).
    /// Returns whether the host's own player is among those the line is for.
    pub fn say(
        &self,
        flags: u16,
        text: &[u8],
        target: u16,
        out: &mut dyn Outbox,
    ) -> Result<bool, Error> {
        let heard = self.relay_chat(HOST_ID, flags, text, target, out)?;
        assert_eq!(text.len() % 2, 0, "UTF-16");
        assert!(heard || flags & CHAT_WHISPER != 0, "one hears oneself, a whisper apart");
        Ok(heard)
    }

    /// Runs `change` on the host's room, as its screen's controls do (the options panel and
    /// the rows, `EELobbyGameOptionsCtrl::OptionChanged` 0067b434 and
    /// `EELobbyPlayerOptionsCtrl::PlayerOptionChanged` 006807e3), and delivers what the room
    /// sent as the host's own controls deliver it.
    pub fn with_room<R>(
        &mut self,
        change: impl FnOnce(&mut Room, &mut dyn Sink) -> R,
        out: &mut dyn Outbox,
    ) -> Result<R, Error> {
        let mut queue = Queue::new();
        let result = change(&mut self.room, &mut queue);
        // A seat closed or given to a computer under a person: the person is kicked first, as
        // the original does (0067a4e6 calls 0074ce80 before its 0x65). Its connection is the
        // caller's to close.
        let unseated = queue.unseated.filter(|&id| id != HOST_ID);
        let found = self.clients.iter().flatten().find(|c| Some(c.id) == unseated);
        if let Some((id, connection)) = found.map(|c| (c.id, c.connection)) {
            self.kicked(id, out)?;
            self.disconnect(connection, out)?;
        }
        self.deliver_own(&queue, out)?;
        assert!(self.room.host(), "still the host's room");
        assert!(queue.count <= QUEUED_MAX, "bounded");
        Ok(result)
    }
}

/// The sixteen options' bytes at their widths.
fn options_bytes() -> u32 {
    let bytes: u32 = original_room::WIDTHS
        .iter()
        .map(|w| if *w == original_room::Width::Word { 2 } else { 1 })
        .sum();
    assert_eq!(bytes, 17, "fifteen bytes and a word");
    assert!(bytes > u32::from(original_room::OPTIONS), "one word among them");
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::original::{self, read_broadcast, read_ping_reply};
    use std::vec::Vec;

    extern crate std;

    /// Frames sent, by connection.
    #[derive(Default)]
    struct Sent(Vec<(u32, Vec<u8>)>);

    impl Outbox for Sent {
        fn send(&mut self, connection: u32, frame: &[u8]) {
            self.0.push((connection, frame.to_vec()));
        }
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// The CRC is the table's: one byte 1 and 2 give the binary's table entries 1 and 2
    /// (`8005`, `800f`), and "123456789" gives the published check value of this polynomial
    /// without reflection (0xfee8). The LAN version is the product name's.
    #[test]
    fn the_lan_version_is_the_binarys_crc() {
        assert_eq!(crc16(0, &[1]), 0x8005);
        assert_eq!(crc16(0, &[2]), 0x800f);
        assert_eq!(crc16(0, &[3]), 0x000a);
        assert_eq!(crc16(0, b"123456789"), 0xfee8);
        assert_eq!(BASE_LAN_VERSION, crc16(0, b"EmpireEarth2.0.0.0"));
        assert_eq!(LAN_VERSION, crc16(0, b"EmpireEarth2.0.0.5"));
        assert_eq!(lan_version(b"Empire", b"Earth2.0.0.0"), BASE_LAN_VERSION, "one CRC");
    }

    /// A frame is its length (counting itself), its type and its body; partial frames wait,
    /// and impossible lengths are refused.
    #[test]
    fn frames_carry_their_length() {
        let mut out = [0u8; 16];
        let length = frame(GAME_DATA, &[7], &mut out).unwrap();
        assert_eq!(out[..4], [4, 0, 8, 7]);
        let read = next_frame(&out[..5]).unwrap().unwrap();
        assert_eq!((read.length, read.kind, read.body), (length, GAME_DATA, &[7][..]));
        assert_eq!(next_frame(&out[..3]), Ok(None), "one byte short");
        assert_eq!(next_frame(&[2, 0, 1]), Err(Error::Truncated), "shorter than its header");
        assert_eq!(next_frame(&[0xff, 0xff, 1]), Err(Error::Truncated), "the long escape");
    }

    /// A join request is the name and password strings; a join reply admitting lists every
    /// client with its name. Bytes past the fields are left unread.
    #[test]
    fn lobby_messages_have_the_read_layouts() {
        let name = wide("Al");
        let mut out = [0u8; 64];
        let request = Message::JoinRequest { name: &name, password: &[] };
        let length = crate::index(encode(&request, &mut out).unwrap());
        assert_eq!(out[..length], [11, 0, 1, 2, 0, b'A', 0, b'l', 0, 0, 0]);
        let read = next_frame(&out[..length]).unwrap().unwrap();
        assert_eq!(decode(read.kind, read.body), Ok(request));
        assert_eq!(decode(CLIENT_LEFT, &[1, 0, 9]), Ok(Message::ClientLeft { id: 1 }));
        assert_eq!(decode(9, &[]), Err(Error::Kind));
        // The keep-alive NeoEE sent the port's host in the room (007cb660): a type alone.
        let length = crate::index(encode(&Message::KeepAlive, &mut out).unwrap());
        assert_eq!(out[..length], [3, 0, KEEP_ALIVE]);
        assert_eq!(decode(KEEP_ALIVE, &[]), Ok(Message::KeepAlive));
        assert_eq!(decode(KEEP_ALIVE, &[0]), Ok(Message::KeepAlive));
        let list = [1, 0, 1, 0, b'H', 0, 2, 0, 1, 0, b'A', 0];
        let reply = Message::JoinReply {
            status: 0,
            host: 1,
            you: 2,
            clients: Clients { count: 2, bytes: &list },
        };
        let length = crate::index(encode(&reply, &mut out).unwrap());
        let read = next_frame(&out[..length]).unwrap().unwrap();
        let Ok(Message::JoinReply { clients, .. }) = decode(read.kind, read.body) else {
            panic!("a reply")
        };
        assert_eq!(clients.get(1), Some((2, &[b'A', 0][..])));
        assert_eq!(clients.get(2), None);
    }

    /// Hosting end to end without sockets: a joiner on the same network is admitted as client
    /// 2 with the host listed first, joins the room with the room's version, is seated in slot
    /// 1 and announced to everyone; a ping gets the summary and the details; Start goes to all.
    #[test]
    fn a_joiner_is_admitted_seated_and_started() {
        let mut host = LanHost::new(&wide("Host"), &wide("Game"), [10, 0, 0, 9], 10);
        let mut sent = Sent::default();
        let mut out = [0u8; 128];
        let name = wide("Al");
        let request = Message::JoinRequest { name: &name, password: &[] };
        let length = crate::index(encode(&request, &mut out).unwrap());
        let notice = host.receive(7, JOIN_REQUEST, &out[3..length], [10, 0, 0, 12], &mut sent);
        assert_eq!(notice, Ok(Notice::Joined { id: 2 }));
        let (to, reply) = &sent.0[0];
        assert_eq!(*to, 7, "the reply to the joiner alone");
        assert_eq!(reply[2..11], [JOIN_REPLY, 0, 0, 1, 0, 2, 0, 2, 0], "admitted, ids, count");
        let version = wide("1.0");
        let join = Staging::Join { ping: 30, version: &version, number: 42 };
        let mut body = [0u8; 64];
        let length = crate::index(encode_staging(&join, &mut body).unwrap());
        assert_eq!(body[..length], [1, 30, 0, 3, 0, b'1', 0, b'.', 0, b'0', 0, 42, 0, 0, 0]);
        let notice = host.receive(7, GAME_DATA, &body[..length], [10, 0, 0, 12], &mut sent);
        assert_eq!(notice, Ok(Notice::Seated { id: 2, slot: 1 }));
        let (_, room_reply) = &sent.0[1];
        let Ok(Staging::Reply { status: 0, players, room }) = decode_staging(&room_reply[3..])
        else {
            panic!("an admitting room reply")
        };
        assert_eq!(players.get(0), Some((1, Record { ping: 0, ready: false, slot: 0 })));
        assert_eq!(players.get(1), Some((2, Record { ping: 30, ready: false, slot: 1 })));
        assert_eq!(room.len(), 17 + 48, "the options and the slots, no ids, no file");
        assert_eq!(room[17 + 6], original_room::HUMAN, "slot 1 is the joiner's");
        let announced = decode_staging(&sent.0[2].1[3..]);
        assert_eq!(announced, Ok(Staging::Player { id: 2, record: players.get(1).unwrap().1 }));
        let mut datagram = [0u8; 256];
        let ping = original::ping(5, LAN_GAME_TYPE, PING_SUMMARY | PING_DETAILS);
        let length = crate::index(host.ping_reply(&ping, &mut datagram).unwrap());
        let reply = read_ping_reply(&datagram[..length]).unwrap();
        assert_eq!(reply.summary.unwrap().counts, [2, 8]);
        assert_eq!(reply.details[17], 2, "two names after the options");
        // The browser's reading of the same bytes (0067962e), an option past its limit and
        // details cut off included.
        let details = Details::read(reply.details, 16).unwrap();
        assert_eq!(
            details.options,
            core::array::from_fn(|o| { host.room().option(u8::try_from(o).expect("sixteen")) })
        );
        assert_eq!(details.players, 2);
        assert_eq!(details.name(0), Some(host.client(1).unwrap().0));
        assert_eq!(details.name(1), Some(host.client(2).unwrap().0));
        assert_eq!(details.name(2), None);
        assert_eq!(Details::read(&reply.details[..17], 16).unwrap().players, 0);
        assert!(Details::read(&reply.details[..16], 16).is_err());
        assert!(Details::read(&reply.details[..reply.details.len() - 1], 16).is_err());
        let mut wrong = reply.details[..17].to_vec();
        (wrong[0], wrong[1]) = (3, 0xff);
        assert_eq!(Details::read(&wrong, 16).unwrap().options[..2], [0, 0]);
        let broadcast = host.game_broadcast(original::LOBBY_PORT);
        let mut buffer = [0u8; 128];
        let length = original::write_broadcast(&broadcast, &mut buffer).unwrap();
        assert_eq!(read_broadcast(&buffer[..crate::index(length)]), Ok(broadcast));
        host.start(&mut sent).unwrap();
        assert_eq!(sent.0.last().unwrap().1, [4, 0, GAME_DATA, STAGING_START]);
        assert!(host.ping_reply(&ping, &mut datagram).is_none(), "no pings in progress");
        // The connecting dialog: the host is connected, the joiner waits, then is connected by
        // its 0x68; a cancel tells the joiner (0x6a) and opens the game again.
        let row = |host: &LanHost, slot| host.connecting().and_then(|p| p.row(slot));
        assert_eq!(row(&host, 0), Some(original_room::Connection::Connected));
        assert_eq!(row(&host, 1), Some(original_room::Connection::Waiting));
        let body = [original_room::CONNECT_STATUS_TO_HOST, 1, 1];
        host.receive(7, GAME_DATA, &body, [10, 0, 0, 12], &mut sent).unwrap();
        assert_eq!(row(&host, 1), Some(original_room::Connection::Connected));
        host.cancel_start(&mut sent).unwrap();
        assert_eq!(sent.0.last().unwrap().1[2..], [GAME_DATA, original_room::CANCEL_CONNECT]);
        assert!(host.connecting().is_none() && !host.started(), "open again");
        assert!(host.ping_reply(&ping, &mut datagram).is_some(), "listed again");
    }

    /// The host's own controls: an option goes to everyone as 0x64 and is the room's; a
    /// computer seat goes as 0x65 and is applied when it comes back to the host's room; a
    /// scenario makes the whole state (0x67) with the file go out.
    #[test]
    fn the_hosts_controls_reach_the_joiners() {
        let mut host = LanHost::new(&wide("Host"), &wide("Game"), [10, 0, 0, 9], 10);
        let mut sent = Sent::default();
        let mut out = [0u8; 128];
        let name = wide("Al");
        let request = Message::JoinRequest { name: &name, password: &[] };
        let length = crate::index(encode(&request, &mut out).unwrap());
        host.receive(7, JOIN_REQUEST, &out[3..length], [10, 0, 0, 12], &mut sent).unwrap();
        sent.0.clear();
        assert_eq!(host.set_option(original_room::MAP_SIZE, 3, &mut sent), Ok(true));
        assert_eq!(host.room().option(original_room::MAP_SIZE), 3);
        assert_eq!(sent.0[0].1[2..], [GAME_DATA, original_room::SYNC_OPTION, 1, 3]);
        sent.0.clear();
        let seat =
            host.set_slot_option(2, original_room::STATE, original_room::COMPUTER, &mut sent);
        assert_eq!(seat, Ok(true));
        assert_eq!(host.room().slot(2).map(|s| s.options[0]), Some(original_room::COMPUTER));
        assert_eq!(sent.0[0].1[3..], [PLAYER_OPTION, 2, 0, 1]);
        sent.0.clear();
        let file = GameFile::new(&wide("a.scn"), 100, 5, original_room::FILE_TRANSFER_PORT);
        host.choose_file(true, file.unwrap(), &mut sent).unwrap();
        assert!(host.room().plays_file(), "a scenario");
        assert_eq!(sent.0[0].1[3], original_room::GAME_STATE, "the whole state");
    }

    /// The lobby timer (007cb660): a client stamped at 100 s is still in at 400 s (300 s
    /// silent) and late at 401 s; another frame stamps it again; the host is never late. The
    /// host's own chat goes to every client as a relay from the host's id, and a change the
    /// host's screen makes through `with_room` goes out as its own control would.
    #[test]
    fn silent_clients_the_hosts_chat_and_its_screens_changes() {
        let mut host = LanHost::new(&wide("Host"), &wide("Game"), [10, 0, 0, 9], 10);
        let mut sent = Sent::default();
        let mut out = [0u8; 128];
        let name = wide("Al");
        let request = Message::JoinRequest { name: &name, password: &[] };
        let length = crate::index(encode(&request, &mut out).unwrap());
        host.receive(7, JOIN_REQUEST, &out[3..length], [10, 0, 0, 12], &mut sent).unwrap();
        host.stamp(7, 100);
        host.stamp(99, 100);
        assert_eq!(host.silent(400), None, "300 s is not more than 300 s");
        assert_eq!(host.silent(401), Some(7), "the client's connection");
        host.stamp(7, 350);
        assert_eq!(host.silent(401), None, "heard again");
        assert_eq!(host.client_ids().collect::<Vec<_>>(), [HOST_ID, 2]);
        sent.0.clear();
        host.say(0, &wide("hi"), 0, &mut sent).unwrap();
        let (to, frame) = &sent.0[0];
        assert_eq!(*to, 7, "to the client");
        let read = next_frame(frame).unwrap().unwrap();
        let relay = Message::ChatRelay { flags: 0, sender: HOST_ID, text: &wide("hi"), target: 0 };
        assert_eq!(decode(read.kind, read.body), Ok(relay));
        sent.0.clear();
        let stored = host.with_room(
            |room, sink| room.set_option(original_room::MAP_SIZE, 2, true, sink),
            &mut sent,
        );
        assert_eq!(stored, Ok(true));
        assert_eq!(host.room().option(original_room::MAP_SIZE), 2);
        assert_eq!(sent.0[0].1[2..], [GAME_DATA, original_room::SYNC_OPTION, 1, 2]);
    }

    /// What a joiner says to its team reaches its teammates and itself; to one person, that
    /// person and itself; to somebody who is gone, nobody. The host's player hears only what
    /// was for it (007cd2e0).
    #[test]
    fn a_line_for_a_team_or_a_person_reaches_no_one_else() {
        let mut host = LanHost::new(&wide("Host"), &wide("Game"), [10, 0, 0, 9], 10);
        let mut sent = Sent::default();
        let mut out = [0u8; 128];
        for (connection, name) in [(1, "Al"), (2, "Bo"), (3, "Cy")] {
            let name = wide(name);
            let request = Message::JoinRequest { name: &name, password: &[] };
            let length = crate::index(encode(&request, &mut out).unwrap());
            host.receive(connection, JOIN_REQUEST, &out[3..length], [10, 0, 0, 1], &mut sent)
                .unwrap();
            let join = Staging::Join { ping: 0, version: &[], number: 0 };
            let length = crate::index(encode_staging(&join, &mut out).unwrap());
            host.receive(connection, GAME_DATA, &out[..length], [10, 0, 0, 1], &mut sent).unwrap();
        }
        let mut say = |host: &mut LanHost, flags: u16, target: u16| {
            sent.0.clear();
            let chat = Message::Chat { flags, text: &wide("hi"), target };
            let mut out = [0u8; 64];
            let length = crate::index(encode(&chat, &mut out).unwrap());
            let heard = host.receive(1, CHAT, &out[3..length], [10, 0, 0, 1], &mut sent).unwrap();
            let to: Vec<u32> = sent.0.iter().map(|(to, _)| *to).collect();
            (to, heard == Notice::Chat { id: 2 })
        };
        assert_eq!(say(&mut host, 0, 0), (std::vec![1, 2, 3], true), "everyone");
        assert_eq!(say(&mut host, CHAT_TEAM, 0), (std::vec![1], false), "on no team");
        // Al and Cy each take team 2, as a joiner's own row asks for it.
        let mut quiet = Sent::default();
        for connection in [1, 3] {
            let ask = [original_room::PLAYER_OPTION_REQUEST, original_room::TEAM, 2];
            host.receive(connection, GAME_DATA, &ask, [10, 0, 0, 1], &mut quiet).unwrap();
        }
        assert_eq!(say(&mut host, CHAT_TEAM, 0), (std::vec![1, 3], false), "Cy is on its team");
        let own = |room: &mut Room, sink: &mut dyn Sink| {
            room.change_player_option(0, original_room::TEAM, 2, sink)
        };
        assert_eq!(host.with_room(own, &mut quiet), Ok(true));
        assert_eq!(say(&mut host, CHAT_TEAM, 0), (std::vec![1, 3], true), "and the host");
        assert_eq!(say(&mut host, CHAT_WHISPER, 3), (std::vec![1, 2], false), "to Bo");
        assert_eq!(say(&mut host, CHAT_WHISPER, HOST_ID), (std::vec![1], true), "to the host");
        assert_eq!(say(&mut host, CHAT_WHISPER, 77), (std::vec![], false), "to nobody here");
    }

    /// A game Host Game's dialog protected lists its password in the summary's flags and its
    /// level, refuses a joiner with no password or another with status 2, and admits the one
    /// with its password; a level past the combo's is kept as 0.
    #[test]
    fn a_password_game_admits_only_its_password() {
        let mut host = LanHost::new(&wide("Host"), &wide("Game"), [10, 0, 0, 9], 10);
        assert_eq!((host.summary().flags, host.summary().level), (0, 0), "open at first");
        host.set_terms(3, &wide("secret"));
        assert_eq!((host.summary().flags, host.summary().level), (1, 3));
        let mut sent = Sent::default();
        let mut out = [0u8; 64];
        let name = wide("Al");
        let (wrong, right) = (wide("guess"), wide("secret"));
        for (connection, pass, admitted) in
            [(1, &[][..], false), (2, &wrong[..], false), (3, &right[..], true)]
        {
            let request = Message::JoinRequest { name: &name, password: pass };
            let length = crate::index(encode(&request, &mut out).unwrap());
            let notice =
                host.receive(connection, JOIN_REQUEST, &out[3..length], [10, 0, 0, 1], &mut sent);
            if admitted {
                assert!(matches!(notice, Ok(Notice::Joined { .. })), "{notice:?}");
            } else {
                assert_eq!(notice, Ok(Notice::Refused { status: JOIN_WRONG_PASSWORD }));
            }
        }
        host.set_terms(9, &[]);
        assert_eq!((host.summary().flags, host.summary().level), (0, 0), "open again");
    }

    /// A joiner from another network is refused with status 3, a password with 2; the room
    /// refuses a second joiner of the same name; leaving tells the others.
    #[test]
    fn refusals_and_leaving() {
        let mut host = LanHost::new(&wide("Host"), &wide("Game"), [10, 0, 0, 9], 10);
        let mut sent = Sent::default();
        let mut out = [0u8; 64];
        let name = wide("Al");
        let password = wide("x");
        for (peer, pass, status) in
            [([192, 168, 0, 2], &[][..], 3), ([10, 0, 1, 1], &password[..], 2)]
        {
            let request = Message::JoinRequest { name: &name, password: pass };
            let length = crate::index(encode(&request, &mut out).unwrap());
            let notice = host.receive(1, JOIN_REQUEST, &out[3..length], peer, &mut sent);
            assert_eq!(notice, Ok(Notice::Refused { status }));
        }
        let request = Message::JoinRequest { name: &name, password: &[] };
        let length = crate::index(encode(&request, &mut out).unwrap());
        for connection in [1, 2] {
            let notice =
                host.receive(connection, JOIN_REQUEST, &out[3..length], [10, 0, 0, 1], &mut sent);
            assert!(matches!(notice, Ok(Notice::Joined { .. })));
        }
        let mut body = [0u8; 32];
        let join = Staging::Join { ping: 0, version: &[], number: 0 };
        let length = crate::index(encode_staging(&join, &mut body).unwrap());
        let seated = host.receive(1, GAME_DATA, &body[..length], [10, 0, 0, 1], &mut sent);
        assert_eq!(seated, Ok(Notice::Seated { id: 2, slot: 1 }));
        let refused = host.receive(2, GAME_DATA, &body[..length], [10, 0, 0, 1], &mut sent);
        assert_eq!(refused, Ok(Notice::RoomRefused { id: 3, status: ROOM_NAME_TAKEN }));
        sent.0.clear();
        assert_eq!(host.disconnect(1, &mut sent), Ok(Some(2)));
        assert_eq!(sent.0, [(2, std::vec![5, 0, CLIENT_LEFT, 2, 0])], "the other client told");
        assert_eq!(host.room().slot(1).map(|s| s.client), Some(0), "the seat is free again");
        assert_eq!(
            host.receive(9, CHAT, &[0, 0, 0, 0, 0, 0], [10, 0, 0, 1], &mut sent),
            Err(Error::Kind)
        );
    }
}

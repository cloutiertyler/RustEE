//! The messages, as bytes. Little-endian; each message starts with its kind:
//!
//! | Kind | Message | Body |
//! | --- | --- | --- |
//! | 1 | turn (host to clients) | `u32` turn, `u32` first tick, `u8` ticks, `u16` count, then each command: `u8` player, `u32` sequence, action |
//! | 2 | submit (client to host) | `u32` sequence, action |
//! | 3 | checksum (client to host) | `u32` turn, `u64` checksum |
//! | 4 | alive (host to clients): a heartbeat in a period with no turn | nothing |
//! | 5 | hello (client to host) | `u8` wanted (255 any), `u8` rejoin 0/1, `u8` slot, `u32` token |
//! | 6 | welcome (host to client) | `u8` slot, `u8` players, `u32` token |
//! | 7 | leave (client to host): leaving on purpose | nothing |
//! | 8 | chat (both ways) | `u8` from slot, `u8` length, that many bytes of UTF-8 |
//! | 9 | setup (host to clients, in the lobby) | `u32` revision, `u16` length, the setup's bytes |
//! | 10 | request (client to host, in the lobby) | `u8` field, `u8` length, its bytes |
//! | 11 | start (host to clients, in the lobby) | `u32` revision started, `u64` the setup's hash |
//! | 12 | removed (host to clients) | `u8` slot, `u8` reason ([`Removal`]) |
//!
//! An action is a `u8` tag and its fields: 0 resign; 1 move (`u32` unit, `u16` x, `u16` y);
//! 2 attack (`u32` unit, `u32` target); 3 train (`u32` building, `u16` class); 4 research
//! (`u32` building, `i32` tech); 5 build (`u32` unit, `u16` class, `u16` x, `u16` y);
//! 6 construct (`u32` unit, `u32` target); 7 gather (`u32` unit, `u32` target).
//!
//! On a stream, each message follows its `u32` length ([`encode_frame`], [`next_frame`]); a
//! zero length ends the game. A message must be exactly as long as its fields: anything else
//! is an [`Error`].

use game::command::{Action, Command, Queued};

pub const KIND_TURN: u8 = 1;
pub const KIND_SUBMIT: u8 = 2;
pub const KIND_CHECKSUM: u8 = 3;
pub const KIND_ALIVE: u8 = 4;
pub const KIND_HELLO: u8 = 5;
pub const KIND_WELCOME: u8 = 6;
pub const KIND_LEAVE: u8 = 7;
pub const KIND_CHAT: u8 = 8;
pub const KIND_SETUP: u8 = 9;
pub const KIND_REQUEST: u8 = 10;
pub const KIND_START: u8 = 11;
pub const KIND_REMOVED: u8 = 12;
/// The host's lag status (the original's `EEMLagStatus`, 0xa8): which players lag, a bit
/// each by slot, and whether the host resent the last turn this period.
pub const KIND_LAG: u8 = 13;
/// A player's chat audience (the original's `EEMSelectPlayerChatType` 0xa1 and
/// `EEMSelectCustomPlayerForChat` 0xa2 in one): its chat type and its custom recipients, a bit
/// each by world player (`crate::original_chat`).
pub const KIND_CHAT_TYPE: u8 = 14;
/// Where each person's peer can be reached should the host be lost, so that a new host can be
/// elected and joined (`crate::original_migration`): a guest sends its own [`Contact`], the
/// host every one it knows.
pub const KIND_CONTACTS: u8 = 15;
/// A connection's hello turned away, with the original's join result saying why
/// (`crate::original_join`: [`crate::original_join::ALREADY_STARTED`] for a game in progress,
/// [`crate::original_join::NO_ROOM`] for no seat), as the original's host answers a refused
/// 0x22 with a 0x23 before it forgets the peer (`EEHost::HandleClientConnectionRequest`
/// 004c26ff). The host closes the connection after it.
pub const KIND_REFUSED: u8 = 16;
/// The lobby's game file (`crate::lobby_file`): the host's offer of it, a guest's fetch from
/// an offset, and the host's chunks.
pub const KIND_FILE: u8 = 17;
pub const KIND_FETCH: u8 = 18;
pub const KIND_CHUNK: u8 = 19;
/// The longest chat line, in bytes.
pub const CHAT_BYTES_MAX: u32 = 160;
/// The longest setup the lobby agrees (the app's settings, as text).
pub const SETUP_BYTES_MAX: u32 = 512;
/// The longest value of a lobby request (a player's name).
pub const REQUEST_BYTES_MAX: u32 = 32;
/// A slot wanted by a client that takes any.
pub const ANY_SLOT: u8 = u8::MAX;
const HELLO_BYTES: usize = 1 + 1 + 1 + 1 + 4;
const WELCOME_BYTES: usize = 1 + 1 + 1 + 4;
/// The longest action: a chat line (its tag, its length and its bytes). The longest of the
/// orders, a cast at a tile, is [`ORDER_BYTES_MAX`].
pub const ACTION_BYTES_MAX: u32 = 1 + 1 + game::chat::LINE_BYTES_MAX_U32;
/// The longest order: an airport's command.
pub const ORDER_BYTES_MAX: u32 = 1 + 4 + 2 + 2 + 4 + 1;
const _: () = assert!(ORDER_BYTES_MAX < ACTION_BYTES_MAX, "a chat line is the longest");
const TURN_HEADER_BYTES: u32 = 1 + 4 + 4 + 1 + 2;
/// The longest turn message.
pub const TURN_BYTES_MAX: u32 =
    TURN_HEADER_BYTES + super::COMMANDS_PER_TURN_MAX * (1 + 4 + ACTION_BYTES_MAX);

pub(crate) const EMPTY_COMMAND: Command =
    Command { tick: 0, player: 0, sequence: 0, action: Action::Resign };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Ends inside a field.
    Truncated,
    /// Bytes after the last field.
    Trailing,
    /// Not the kind expected, or an unknown action tag.
    Kind,
    /// A field out of range: ticks outside `1..=TICKS_PER_TURN_MAX`, too many commands, or a
    /// player outside the game's slots.
    Range,
}

/// A communications tick's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub turn: u32,
    pub first_tick: u32,
    pub ticks: u8,
}

/// Appends bytes to a buffer, or fails once it is full.
struct Writer<'a> {
    out: &'a mut [u8],
    at: usize,
    full: bool,
}

impl Writer<'_> {
    fn put(&mut self, bytes: &[u8]) {
        assert!(bytes.len() <= 8, "fields are at most eight bytes");
        match self.out.get_mut(self.at..self.at + bytes.len()) {
            Some(slot) if !self.full => {
                slot.copy_from_slice(bytes);
                self.at += bytes.len();
            }
            _ => self.full = true,
        }
        assert!(self.at <= self.out.len());
    }

    /// A field of any length (a chat line, a setup): the bytes as they are.
    fn put_bytes(&mut self, bytes: &[u8]) {
        let before = self.at;
        for chunk in bytes.chunks(8) {
            self.put(chunk);
        }
        assert!(self.full || self.at == before + bytes.len(), "every byte written");
        assert!(self.at <= self.out.len(), "within the buffer");
    }

    fn finish(self) -> Option<u32> {
        let length = u32::try_from(self.at).expect("messages are small");
        assert!(self.full || length > 0);
        assert!(length <= TURN_BYTES_MAX);
        (!self.full).then_some(length)
    }
}

/// Reads fields from a message.
#[derive(Debug)]
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let field = self.bytes.get(self.at..self.at + N).ok_or(Error::Truncated)?;
        self.at += N;
        let mut array = [0u8; N];
        array.copy_from_slice(field);
        assert!(self.at <= self.bytes.len());
        Ok(array)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        let [byte] = self.take::<1>()?;
        assert!(self.at >= 1);
        assert!(self.at <= self.bytes.len(), "within the bytes");
        Ok(byte)
    }
    fn u16(&mut self) -> Result<u16, Error> {
        let value = u16::from_le_bytes(self.take()?);
        assert!(self.at >= 2);
        assert!(self.at <= self.bytes.len(), "within the bytes");
        Ok(value)
    }
    fn u32(&mut self) -> Result<u32, Error> {
        let value = u32::from_le_bytes(self.take()?);
        assert!(self.at >= 4);
        assert!(self.at <= self.bytes.len(), "within the bytes");
        Ok(value)
    }
    /// `length` bytes as they are.
    fn bytes(&mut self, length: usize) -> Result<&'a [u8], Error> {
        let field = self.bytes.get(self.at..self.at + length).ok_or(Error::Truncated)?;
        self.at += length;
        assert_eq!(field.len(), length, "the field's length");
        assert!(self.at <= self.bytes.len(), "within the bytes");
        Ok(field)
    }
    fn end(&self) -> Result<(), Error> {
        assert!(self.at <= self.bytes.len(), "reads never pass the end");
        if self.at != self.bytes.len() {
            return Err(Error::Trailing);
        }
        assert_eq!(self.at, self.bytes.len());
        Ok(())
    }
}

fn put_action(w: &mut Writer<'_>, action: &Action) {
    let start = w.at;
    match *action {
        Action::Resign => w.put(&[0]),
        Action::Move { unit, goal } => {
            w.put(&[1]);
            w.put(&unit.to_le_bytes());
            w.put(&goal.0.to_le_bytes());
            w.put(&goal.1.to_le_bytes());
        }
        Action::Attack { unit, target } => pair(w, 2, unit, target),
        Action::Train { building, class } => {
            w.put(&[3]);
            w.put(&building.to_le_bytes());
            w.put(&class.to_le_bytes());
        }
        Action::Research { building, tech } => {
            w.put(&[4]);
            w.put(&building.to_le_bytes());
            w.put(&tech.to_le_bytes());
        }
        Action::Build { unit, class, tile } => {
            w.put(&[5]);
            w.put(&unit.to_le_bytes());
            w.put(&class.to_le_bytes());
            w.put(&tile.0.to_le_bytes());
            w.put(&tile.1.to_le_bytes());
        }
        Action::Construct { unit, target } => pair(w, 6, unit, target),
        Action::Gather { unit, target } => pair(w, 7, unit, target),
        Action::SetStance { other, war } => {
            assert!(usize::from(other) < game::world::PLAYER_COUNT_MAX, "a player slot");
            w.put(&[8, other, u8::from(war)]);
        }
        Action::Queue { unit, order } => put_queued(w, unit, order),
        Action::Chat { line } => {
            let bytes = line.bytes();
            w.put(&[CHAT_TAG, u8::try_from(bytes.len()).expect("a line's length fits a byte")]);
            w.put_bytes(bytes);
            assert!(w.full || w.at - start == 2 + bytes.len(), "a tag, a length, the bytes");
        }
        _ => put_later(w, action),
    }
    assert!(w.full || w.at - start <= ACTION_BYTES_MAX as usize);
    assert!(w.full || w.at > start, "an action has its tag");
}

/// An order on a unit with one byte: tag 14 a stance, 19 an upgrade bought, 20 one taken
/// back (the stat), 28 a lock (1 locks, 0 unlocks).
fn put_unit_byte(w: &mut Writer<'_>, action: &Action) {
    let start = w.at;
    let (tag, unit, byte) = match *action {
        Action::SetBehavior { unit, stance } => (14u8, unit, stance),
        Action::Improve { unit, stat } => (19, unit, stat),
        Action::Unimprove { unit, stat } => (20, unit, stat),
        Action::Lock { unit, locked } => (28, unit, u8::from(locked)),
        _ => unreachable!("only orders on a unit with a byte come here"),
    };
    w.put(&[tag]);
    w.put(&unit.to_le_bytes());
    w.put(&[byte]);
    assert!(w.full || w.at - start == 6, "a unit and a byte are six bytes");
    assert!(matches!(tag, 14 | 19 | 20 | 28), "a tag of a unit and a byte");
    assert!(w.full || w.out[start] == tag, "the tag first");
    assert!(tag != 28 || byte <= 1, "a lock is 1 or 0");
}

/// An order for one unit: tag 15 explore, 17 delete, 25 select, 26 unselect, 30 replant,
/// 31 disband and 32 self-destruct (the unit), 21 garrison (the unit and the building),
/// 23 load (the unit and the transport) and 29 heal (the healer and the target).
fn put_unit_order(w: &mut Writer<'_>, action: &Action) {
    let start = w.at;
    let (tag, unit, other) = match *action {
        Action::Explore { unit } => (15u8, unit, None),
        Action::Delete { unit } => (17, unit, None),
        Action::Select { unit } => (25, unit, None),
        Action::Unselect { unit } => (26, unit, None),
        Action::Garrison { unit, container } => (21, unit, Some(container)),
        Action::Load { unit, transport } => (23, unit, Some(transport)),
        Action::Heal { unit, target } => (29, unit, Some(target)),
        Action::Replant { granary } => (30, granary, None),
        Action::Disband { unit } => (31, unit, None),
        Action::SelfDestruct { unit } => (32, unit, None),
        _ => unreachable!("only one-unit orders come here"),
    };
    w.put(&[tag]);
    w.put(&unit.to_le_bytes());
    if let Some(other) = other {
        w.put(&other.to_le_bytes());
    }
    assert!(w.full || w.at - start == if other.is_some() { 9 } else { 5 }, "its length");
    assert!(matches!(tag, 15 | 17 | 21 | 23 | 25 | 26 | 29..=32), "a one-unit tag");
    assert!(w.full || w.at > start, "the tag was written");
}

/// Whether `action` is an order for one unit at a tile, which [`put_point_order`] writes.
fn at_a_tile(action: &Action) -> bool {
    let at = matches!(
        action,
        Action::Patrol { .. } | Action::Unload { .. } | Action::AttackGround { .. }
    );
    assert!(!at || !matches!(action, Action::Move { .. }), "a move has its own tag");
    assert!(!at || action.ordered_unit().is_some(), "it orders one unit");
    assert!(at || !matches!(action, Action::AttackGround { .. }), "every tile order is one");
    at
}

/// An order for one unit at a tile: tag 22 patrol, 24 unload and 27 attack-ground (the unit,
/// then x and y).
fn put_point_order(w: &mut Writer<'_>, action: &Action) {
    let start = w.at;
    let (tag, unit, x, y) = match *action {
        Action::Patrol { unit, x, y } => (22u8, unit, x, y),
        Action::Unload { transport, x, y } => (24, transport, x, y),
        Action::AttackGround { unit, tile } => (27, unit, tile.0, tile.1),
        _ => unreachable!("only orders at a tile come here"),
    };
    w.put(&[tag]);
    w.put(&unit.to_le_bytes());
    w.put(&x.to_le_bytes());
    w.put(&y.to_le_bytes());
    assert!(w.full || w.at - start == 9, "an order at a tile is nine bytes");
    assert!(matches!(tag, 22 | 24 | 27), "a tile order's tag");
    assert!(w.full || w.out[start] == tag, "the tag first");
}

/// The actions added after the first eight: paced moves, tributes, casts, stops and stances.
/// A member of a move (the tag, the unit, the point's and the yaw's bits, the settings) or of
/// another order on the selection (the tag, the order, the unit, the two words, the marks).
fn put_member(w: &mut Writer<'_>, action: &Action) {
    let start = w.at;
    if let Action::GroupMove { unit, x, y, yaw, settings } = *action {
        w.put(&[GROUP_MOVE_WIDE_TAG]);
        [unit, x, y, yaw].iter().for_each(|v| w.put(&v.to_le_bytes()));
        w.put(&settings.to_le_bytes());
        let bytes = GROUP_MOVE_WIDE_BYTES;
        assert!(w.full || w.at - start == bytes, "a member of a move is 19 bytes");
        return;
    }
    let Action::Member { order, unit, a, b, marks } = *action else { unreachable!("a member") };
    w.put(&[MEMBER_TAG, order]);
    [unit, a, b].iter().for_each(|v| w.put(&v.to_le_bytes()));
    w.put(&[marks]);
    assert!(w.full || w.at - start == 15, "a member of an order is 15 bytes");
    assert!(w.full || w.at > start, "written");
}

/// A member of a wall order: the tag, the unit, the two tiles, the tech and the marks.
fn put_wall(w: &mut Writer<'_>, action: &Action) {
    let start = w.at;
    let Action::BuildWall { unit, start: from, end, tech, marks } = *action else {
        unreachable!("a wall's member")
    };
    w.put(&[BUILD_WALL_TAG]);
    w.put(&unit.to_le_bytes());
    [from.0, from.1, end.0, end.1].iter().for_each(|v| w.put(&v.to_le_bytes()));
    w.put(&tech.to_le_bytes());
    w.put(&[marks]);
    assert!(w.full || w.at - start == BUILD_WALL_BYTES, "a wall's member is 18 bytes");
}

/// A member of a wall order, after its tag ([`put_wall`]).
fn get_wall(r: &mut Reader<'_>) -> Result<Action, Error> {
    let start = r.at;
    let unit = r.u32()?;
    let (from, end) = ((r.u16()?, r.u16()?), (r.u16()?, r.u16()?));
    let tech = i32::from_le_bytes(r.take()?);
    let action = Action::BuildWall { unit, start: from, end, tech, marks: r.u8()? };
    assert_eq!(r.at - start, BUILD_WALL_BYTES - 1, "the wall's fields");
    Ok(action)
}

fn put_later(w: &mut Writer<'_>, action: &Action) {
    let start = w.at;
    match *action {
        Action::MoveAt { unit, goal, pace } => {
            w.put(&[9]);
            w.put(&unit.to_le_bytes());
            w.put(&goal.0.to_le_bytes());
            w.put(&goal.1.to_le_bytes());
            w.put(&pace.to_le_bytes());
            assert!(w.full || w.at - start == 11, "a paced move is eleven bytes");
        }
        Action::Tribute { to, resource, amount } => {
            w.put(&[10, to, resource]);
            w.put(&amount.to_le_bytes());
            assert!(w.full || w.at - start == 7, "a tribute is seven bytes");
        }
        Action::Cast { unit, tech, tile } => {
            w.put(&[11]);
            w.put(&unit.to_le_bytes());
            w.put(&tech.to_le_bytes());
            w.put(&tile.0.to_le_bytes());
            w.put(&tile.1.to_le_bytes());
            assert!(w.full || w.at - start < ORDER_BYTES_MAX as usize, "an order's length");
            assert!(w.full || w.at > start + 9, "the tile follows the tech");
        }
        Action::Dequeue { building, tech } => {
            w.put(&[16]);
            w.put(&building.to_le_bytes());
            w.put(&tech.to_le_bytes());
            assert!(w.full || w.at - start == 9, "a dequeue is nine bytes");
        }
        Action::SetRally { building, tile, target } => put_rally(w, building, (tile, target), 0),
        Action::Improve { .. }
        | Action::Unimprove { .. }
        | Action::SetBehavior { .. }
        | Action::Lock { .. } => put_unit_byte(w, action),
        Action::Delete { .. }
        | Action::Select { .. }
        | Action::Unselect { .. }
        | Action::Explore { .. }
        | Action::Garrison { .. }
        | Action::Load { .. }
        | Action::Heal { .. }
        | Action::Replant { .. }
        | Action::Disband { .. }
        | Action::SelfDestruct { .. } => put_unit_order(w, action),
        Action::Stop { unit } => {
            w.put(&[13]);
            w.put(&unit.to_le_bytes());
            assert!(w.full || w.at - start == 5, "a stop is five bytes");
        }
        Action::CastOn { unit, tech, target, tile } => {
            w.put(&[CAST_ON_TAG]);
            w.put(&unit.to_le_bytes());
            w.put(&tech.to_le_bytes());
            w.put(&target.to_le_bytes());
            w.put(&tile.0.to_le_bytes());
            w.put(&tile.1.to_le_bytes());
            assert!(w.full || w.at - start == CAST_ON_BYTES, "a cast on a unit at its length");
        }
        Action::Flare { tile } => {
            w.put(&[FLARE_TAG]);
            w.put(&tile.0.to_le_bytes());
            w.put(&tile.1.to_le_bytes());
            assert!(w.full || w.at - start == 5, "a flare is five bytes");
        }
        Action::AttackPlayers { defend } => {
            w.put(&[ATTACK_PLAYERS_TAG, u8::from(defend)]);
            assert!(w.full || w.at - start == 2, "an attack-player key is two bytes");
        }
        Action::SortSelection { order, target } => {
            w.put(&[SORT_SELECTION_TAG, order]);
            w.put(&target.to_le_bytes());
            assert!(w.full || w.at - start == SORT_SELECTION_BYTES, "a sort is six bytes");
        }
        Action::ReportStatistics { .. }
        | Action::GameSpeed { .. }
        | Action::CivilizationTimerExpired { .. }
        | Action::CivilizationPurchase { .. }
        | Action::CivilizationRequest { .. }
        | Action::DropOff { .. }
        | Action::AddRemoveResources { .. }
        | Action::ShiftMode { .. }
        | Action::ClickPoint { .. }
        | Action::Gesture { .. }
        | Action::CancelProduction { .. }
        | Action::Cheat { .. }
        | Action::IncrementEpoch
        | Action::ToggleWorldVisible
        | Action::GroupFormation { .. }
        | Action::Produce { .. }
        | Action::Unproduce { .. }
        | Action::PlaceBuilding { .. }
        | Action::DeleteLeader
        | Action::Concede
        | Action::GameSaved => put_reports(w, action),
        Action::GroupMove { .. } | Action::Member { .. } => put_member(w, action),
        Action::BuildWall { .. } => put_wall(w, action),
        _ if at_a_tile(action) => put_point_order(w, action),
        _ => put_airport_order(w, action),
    }
    assert!(w.full || w.at > start, "an action has its tag");
    assert!(w.full || w.at - start <= ACTION_BYTES_MAX as usize, "within the longest");
}

/// The actions added last: the interface's statistics, a drop-off and the diplomacy form's
/// change of a stockpile; a game speed and the host's civilization timer.
fn put_reports(w: &mut Writer<'_>, action: &Action) {
    let start = w.at;
    match *action {
        Action::GameSpeed { speed } => {
            w.put(&[GAME_SPEED_TAG]);
            w.put(&speed.to_le_bytes());
            assert!(w.full || w.at - start == 5, "a game speed is five bytes");
        }
        Action::CivilizationTimerExpired { warning } => {
            w.put(&[CIVILIZATION_TIMER_TAG, u8::from(warning)]);
            assert!(w.full || w.at - start == 2, "a timer's message is two bytes");
        }
        Action::CivilizationPurchase { player, codes, count, first, last } => {
            let marks = u8::from(first) | u8::from(last) << 1;
            w.put(&[CIVILIZATION_PURCHASE_TAG, player, count, marks]);
            codes.iter().for_each(|code| w.put(&code.to_le_bytes()));
            assert!(w.full || w.at - start == CIVILIZATION_PURCHASE_BYTES, "a whole part");
        }
        Action::CivilizationRequest { player, codes, count, first, last, premade } => {
            let marks = u8::from(first) | u8::from(last) << 1 | u8::from(premade) << 2;
            w.put(&[CIVILIZATION_REQUEST_TAG, player, count, marks]);
            codes.iter().for_each(|code| w.put(&code.to_le_bytes()));
            assert!(w.full || w.at - start == CIVILIZATION_PURCHASE_BYTES, "a whole part");
        }
        Action::ReportStatistics { clicks, selections } => {
            w.put(&[REPORT_STATISTICS_TAG]);
            w.put(&clicks.to_le_bytes());
            w.put(&selections.to_le_bytes());
            assert!(w.full || w.at - start == 9, "a report is nine bytes");
        }
        Action::ShiftMode { on, clock } => {
            w.put(&[SHIFT_MODE_TAG, u8::from(on)]);
            w.put(&clock.to_le_bytes());
            assert!(w.full || w.at - start == 6, "a shift mode is six bytes");
        }
        Action::ClickPoint { x, y } => {
            w.put(&[CLICK_POINT_TAG]);
            w.put(&x.to_le_bytes());
            w.put(&y.to_le_bytes());
            assert!(w.full || w.at - start == 9, "a point is nine bytes");
        }
        Action::CancelProduction { building } => {
            w.put(&[CANCEL_PRODUCTION_TAG]);
            w.put(&building.to_le_bytes());
            assert!(w.full || w.at - start == 5, "a cancel is five bytes");
        }
        Action::Gesture { message, value } => {
            w.put(&[GESTURE_TAG, message]);
            w.put(&value.to_le_bytes());
            assert!(w.full || w.at - start == 6, "a gesture is six bytes");
        }
        Action::DeleteLeader | Action::Concede | Action::GameSaved => {
            w.put(&[match *action {
                Action::DeleteLeader => DELETE_LEADER_TAG,
                Action::Concede => CONCEDE_TAG,
                _ => GAME_SAVED_TAG,
            }]);
            assert!(w.full || w.at - start == 1, "the tag alone");
        }
        Action::Produce { named, tech, five } => {
            w.put(&[PRODUCE_TAG]);
            w.put(&named.to_le_bytes());
            w.put(&tech.to_le_bytes());
            w.put(&[u8::from(five)]);
            assert!(w.full || w.at - start == PRODUCE_BYTES, "a produce is ten bytes");
        }
        Action::Unproduce { named, tech, five } => {
            w.put(&[UNPRODUCE_TAG]);
            w.put(&named.to_le_bytes());
            w.put(&tech.to_le_bytes());
            w.put(&[u8::from(five)]);
            assert!(w.full || w.at - start == PRODUCE_BYTES, "as long as a produce");
        }
        Action::PlaceBuilding { x, y, tech, shift } => {
            w.put(&[PLACE_BUILDING_TAG]);
            w.put(&x.to_le_bytes());
            w.put(&y.to_le_bytes());
            w.put(&tech.to_le_bytes());
            w.put(&[u8::from(shift)]);
            assert!(w.full || w.at - start == PLACE_BUILDING_BYTES, "a placement is 14 bytes");
        }
        Action::DropOff { unit, building } => {
            w.put(&[DROP_OFF_TAG]);
            w.put(&unit.to_le_bytes());
            w.put(&building.to_le_bytes());
            assert!(w.full || w.at - start == 9, "a drop-off is nine bytes");
        }
        Action::AddRemoveResources { player, resource, amount, add } => {
            w.put(&[ADD_REMOVE_TAG, player, resource, u8::from(add)]);
            w.put(&amount.to_le_bytes());
            assert!(w.full || w.at - start == ADD_REMOVE_BYTES, "a change is eight bytes");
        }
        Action::Cheat { code, argument } => {
            w.put(&[CHEAT_TAG]);
            w.put(&code.to_le_bytes());
            w.put(&argument.to_le_bytes());
            assert!(w.full || w.at - start == CHEAT_BYTES, "a cheat is nine bytes");
        }
        Action::IncrementEpoch => w.put(&[INCREMENT_EPOCH_TAG]),
        Action::GroupFormation { message, value } => {
            w.put(&[GROUP_FORMATION_TAG, message, value]);
            assert!(w.full || w.at - start == 3, "a formation change is three bytes");
        }
        Action::ToggleWorldVisible => w.put(&[WORLD_VISIBLE_TAG]),
        _ => unreachable!("only reports, drop-offs, stockpile changes and orders on the selection"),
    }
    assert!(w.full || w.at - start <= ACTION_BYTES_MAX as usize, "within the longest");
}

/// The tags of the airport's orders: a command, its number from 0 to 16 in the tag (a larger
/// one, which does nothing, as 16), with the airport, the tile and the target or −1;
/// clearing the commands, with the airport; Scramble, with the airplane and the tile.
const AIRPORT_COMMAND_TAG: u8 = 33;
const AIRPORT_COMMAND_MAX: u8 = 16;
const CLEAR_AIRPORT_TAG: u8 = AIRPORT_COMMAND_TAG + AIRPORT_COMMAND_MAX + 1;
const SCRAMBLE_TAG: u8 = CLEAR_AIRPORT_TAG + 1;

/// A shift-queued order (the port's own wire, not the original's): the tag, the order's kind
/// (0 move, 1 attack, 2 attack ground, 3 gather, 4 construct, 5 return to base, 6 rally), the
/// unit, and the order's four bytes, a tile as two `u16` or a target as a `u32`. A queued
/// building has its own tag, with the unit, the class and the tile.
const QUEUED_TAG: u8 = SCRAMBLE_TAG + 1;
const QUEUED_BYTES: usize = 1 + 1 + 4 + 4;
const QUEUED_BUILD_TAG: u8 = QUEUED_TAG + 1;
const QUEUED_BUILD_BYTES: usize = 1 + 4 + 2 + 4;
/// Return to base (the airplane and the airport), smart farmers (the unit and the granary;
/// the second tag for the selection's first member), and a passenger set down (the transport
/// and the passenger).
const RETURN_TO_BASE_TAG: u8 = QUEUED_BUILD_TAG + 1;
const SMART_FARMERS_TAG: u8 = RETURN_TO_BASE_TAG + 1;
const SMART_FARMERS_FIRST_TAG: u8 = SMART_FARMERS_TAG + 1;
const UNLOAD_PASSENGER_TAG: u8 = SMART_FARMERS_FIRST_TAG + 1;
/// The portrait's cancel of the items in production (the building), and a flare (the tile's x
/// and y as `u16`).
const CANCEL_PRODUCTION_TAG: u8 = UNLOAD_PASSENGER_TAG + 1;
const FLARE_TAG: u8 = CANCEL_PRODUCTION_TAG + 1;
/// A game speed: the `f32` speed's bits.
const GAME_SPEED_TAG: u8 = FLARE_TAG + 1;
/// A gate built: the tag, the tech, the tile and the orientation.
const BUILD_GATE_TAG: u8 = GAME_SPEED_TAG + 1;
const BUILD_GATE_BYTES: usize = 1 + 4 + 2 + 2 + 1;
/// A member of a group move: the tag, the unit, the point's and the yaw's bits, the settings
/// byte (written before the facing was carried; [`GROUP_MOVE_WIDE_TAG`] since).
const GROUP_MOVE_TAG: u8 = CHAT_TAG + 1;
const GROUP_MOVE_BYTES: usize = 1 + 4 + 4 + 4 + 4 + 1;
const _: () = assert!(GROUP_MOVE_BYTES <= ACTION_BYTES_MAX as usize);
const MEMBER_TAG: u8 = GROUP_MOVE_TAG + 1;
/// A rally (`put_rally`): the tag, the building, the tile, the unit clicked on, the append
/// byte.
const RALLY_TAG: u8 = MEMBER_TAG + 1;

const RALLY_BYTES: usize = 1 + 4 + 4 + 4 + 1;
const _: () = assert!(RALLY_BYTES <= ACTION_BYTES_MAX as usize);
const _: () = assert!(BUILD_GATE_BYTES <= ACTION_BYTES_MAX as usize);
/// The interface's statistics: the clicks and the selections.
const REPORT_STATISTICS_TAG: u8 = BUILD_GATE_TAG + 1;
/// A drop-off: the tag, the unit and the building.
const DROP_OFF_TAG: u8 = REPORT_STATISTICS_TAG + 1;
/// A chat line (`game::command::Action::Chat`): the tag, the length and the bytes.
const CHAT_TAG: u8 = DROP_OFF_TAG + 1;
/// A member of a wall order: the tag, the unit, the two tiles, the tech and the marks.
const BUILD_WALL_TAG: u8 = RALLY_TAG + 1;

const BUILD_WALL_BYTES: usize = 1 + 4 + 2 + 2 + 2 + 2 + 4 + 1;
const _: () = assert!(BUILD_WALL_BYTES <= ACTION_BYTES_MAX as usize);
/// A stockpile's change from the diplomacy form: the tag, the player, the resource, whether it
/// adds, and the amount.
const ADD_REMOVE_TAG: u8 = BUILD_WALL_TAG + 1;
const ATTACK_PLAYERS_TAG: u8 = ADD_REMOVE_TAG + 1;
/// The shift mode entered or left: the tag, on, the sender's clock.
const SHIFT_MODE_TAG: u8 = SORT_SELECTION_TAG + 1;
const ADD_REMOVE_BYTES: usize = 1 + 1 + 1 + 1 + 4;
/// A member of a group move with its settings widened to a `u16` for the facing byte
/// (`game::group_move::FACING_REQUIRED`); [`GROUP_MOVE_TAG`], whose settings are a byte, is read
/// still.
const GROUP_MOVE_WIDE_TAG: u8 = SHIFT_MODE_TAG + 1;
const GROUP_MOVE_WIDE_BYTES: usize = GROUP_MOVE_BYTES + 1;
/// The bare Delete key's delete of the selection's leader: the tag alone.
const DELETE_LEADER_TAG: u8 = GROUP_FORMATION_TAG + 1;
/// A cheat code: the tag, the code and the argument; an epoch advanced and the whole map's
/// sight toggled: the tag alone.
const CHEAT_TAG: u8 = DELETE_LEADER_TAG + 1;
const INCREMENT_EPOCH_TAG: u8 = CHEAT_TAG + 1;
const WORLD_VISIBLE_TAG: u8 = INCREMENT_EPOCH_TAG + 1;
const CHEAT_BYTES: usize = 1 + 4 + 4;
const _: () = assert!(CHEAT_BYTES <= ACTION_BYTES_MAX as usize);
/// The original's train-or-research message on the selection: the tag, the named unit, the
/// tech and five.
const PRODUCE_TAG: u8 = WORLD_VISIBLE_TAG + 1;
const PRODUCE_BYTES: usize = 1 + 4 + 4 + 1;
/// The original's building placement on the selection: the tag, the point's two `f32`, the
/// tech and Shift.
const PLACE_BUILDING_TAG: u8 = PRODUCE_TAG + 1;
const PLACE_BUILDING_BYTES: usize = 1 + 4 + 4 + 4 + 1;
/// The host's civilization timer ran out: the tag and 1 for a warning, 0 for the end.
const CIVILIZATION_TIMER_TAG: u8 = PLACE_BUILDING_TAG + 1;
/// A part of the in-game civilization purchase: the tag, the player, the count, the marks
/// (first 1, last 2) and the part's codes.
const CIVILIZATION_PURCHASE_TAG: u8 = CIVILIZATION_TIMER_TAG + 1;
const CIVILIZATION_PURCHASE_BYTES: usize = 4 + 2 * game::civilization_purchase::CODES_PER_PART;
const _: () = assert!(CIVILIZATION_PURCHASE_BYTES <= ACTION_BYTES_MAX as usize);
/// A part of a civilization request the host runs: as a purchase's part, with the premade
/// check's mark (4).
const CIVILIZATION_REQUEST_TAG: u8 = CIVILIZATION_PURCHASE_TAG + 1;
/// An airport's command timed longer (`EEMIncrementRallyTimer`): the tag, the airport, the
/// queue.
const RALLY_TIMER_TAG: u8 = CIVILIZATION_REQUEST_TAG + 1;
const _: () = assert!(PLACE_BUILDING_BYTES <= ACTION_BYTES_MAX as usize);
const _: () = assert!(PRODUCE_BYTES <= ACTION_BYTES_MAX as usize);
const _: () = assert!(GROUP_MOVE_WIDE_BYTES <= ACTION_BYTES_MAX as usize);
const _: () = assert!(ADD_REMOVE_BYTES <= ACTION_BYTES_MAX as usize);
/// The exact point of a click: the tag and the coordinates' bits.
const CLICK_POINT_TAG: u8 = RALLY_TIMER_TAG + 1;
/// A selection gesture for the original's protocol: the tag, its message and value.
const GESTURE_TAG: u8 = CLICK_POINT_TAG + 1;
/// The in-game resignation (the options' Resign), and a save of the game for a recording
/// (`game::saving`): the tag alone.
const CONCEDE_TAG: u8 = GESTURE_TAG + 1;
const GAME_SAVED_TAG: u8 = CONCEDE_TAG + 1;
/// A cast on a unit: the tag, the caster, the tech, the target and the target's tile. Tag 12,
/// which carried no tile, is no longer read (`replay::VERSION` 6).
const CAST_ON_TAG: u8 = GAME_SAVED_TAG + 1;
const CAST_ON_BYTES: usize = 1 + 4 + 4 + 4 + 2 + 2;
const _: () = assert!(CAST_ON_BYTES <= ACTION_BYTES_MAX as usize);
/// The original's message dropping a queued item, on the selection: as [`PRODUCE_TAG`]'s.
const UNPRODUCE_TAG: u8 = CAST_ON_TAG + 1;
/// A sort of the selection ahead of an order on it: the tag, the order's message type and the
/// target.
const SORT_SELECTION_TAG: u8 = ATTACK_PLAYERS_TAG + 1;
const SORT_SELECTION_BYTES: usize = 1 + 1 + 4;
/// A change of the selection's formation object: the tag, the message and its type or saved
/// group. One past the shift mode's next, which `port/heroes11` takes for its widened move.
const GROUP_FORMATION_TAG: u8 = SHIFT_MODE_TAG + 2;
const _: () = assert!(QUEUED_BYTES <= ACTION_BYTES_MAX as usize);
const _: () = assert!(QUEUED_BUILD_BYTES <= ACTION_BYTES_MAX as usize);

/// A rally (tag 18 before the click's unit was carried, read still): the building, the tile,
/// the unit clicked on and the append byte.
fn put_rally(w: &mut Writer<'_>, building: u32, (tile, target): ((u16, u16), u32), append: u8) {
    let start = w.at;
    w.put(&[RALLY_TAG]);
    w.put(&building.to_le_bytes());
    w.put(&tile_bytes(tile));
    w.put(&target.to_le_bytes());
    w.put(&[append]);
    assert!(append <= 1, "a flag");
    assert!(w.full || w.at - start == RALLY_BYTES, "a rally is 14 bytes");
}

fn put_queued(w: &mut Writer<'_>, unit: u32, order: Queued) {
    let start = w.at;
    if let Queued::Rally { tile, target } = order {
        put_rally(w, unit, (tile, target), 1);
        return;
    }
    if let Queued::Build { class, tile } = order {
        w.put(&[QUEUED_BUILD_TAG]);
        w.put(&unit.to_le_bytes());
        w.put(&class.to_le_bytes());
        w.put(&tile_bytes(tile));
        assert!(w.full || w.at - start == QUEUED_BUILD_BYTES, "a queued building is 11 bytes");
        return;
    }
    let (kind, payload) = match order {
        Queued::Move { goal } => (0u8, tile_bytes(goal)),
        Queued::Attack { target } => (1, target.to_le_bytes()),
        Queued::AttackGround { tile } => (2, tile_bytes(tile)),
        Queued::Gather { target } => (3, target.to_le_bytes()),
        Queued::Construct { target } => (4, target.to_le_bytes()),
        Queued::ReturnToBase { airport } => (5, airport.to_le_bytes()),
        Queued::Build { .. } | Queued::Rally { .. } => {
            unreachable!("written with its own tag above")
        }
    };
    w.put(&[QUEUED_TAG, kind]);
    w.put(&unit.to_le_bytes());
    w.put(&payload);
    assert!(kind <= 6, "seven queued kinds of ten bytes");
    assert!(w.full || w.at - start == QUEUED_BYTES, "a queued order is ten bytes");
}

fn tile_bytes(tile: (u16, u16)) -> [u8; 4] {
    let [x0, x1] = tile.0.to_le_bytes();
    let [y0, y1] = tile.1.to_le_bytes();
    [x0, x1, y0, y1]
}

/// The rally [`put_rally`] wrote, after its tag.
fn get_rally(r: &mut Reader<'_>) -> Result<Action, Error> {
    let start = r.at;
    let (building, tile, target) = (r.u32()?, (r.u16()?, r.u16()?), r.u32()?);
    let action = match r.u8()? {
        0 => Action::SetRally { building, tile, target },
        1 => Action::Queue { unit: building, order: Queued::Rally { tile, target } },
        _ => return Err(Error::Range),
    };
    assert_eq!(r.at - start, RALLY_BYTES - 1, "the rally after its tag");
    assert!(r.at <= r.bytes.len(), "read inside the message");
    Ok(action)
}

fn get_queued(r: &mut Reader<'_>) -> Result<Action, Error> {
    let start = r.at;
    let kind = r.u8()?;
    let unit = r.u32()?;
    let order = match kind {
        0 => Queued::Move { goal: (r.u16()?, r.u16()?) },
        1 => Queued::Attack { target: r.u32()? },
        2 => Queued::AttackGround { tile: (r.u16()?, r.u16()?) },
        3 => Queued::Gather { target: r.u32()? },
        4 => Queued::Construct { target: r.u32()? },
        5 => Queued::ReturnToBase { airport: r.u32()? },
        6 => Queued::Rally { tile: (r.u16()?, r.u16()?), target: game::command::NO_TARGET },
        _ => return Err(Error::Kind),
    };
    assert_eq!(r.at - start, QUEUED_BYTES - 1, "the queued order after its tag");
    assert!(r.at <= r.bytes.len(), "read inside the message");
    Ok(Action::Queue { unit, order })
}

fn put_airport_order(w: &mut Writer<'_>, action: &Action) {
    let start = w.at;
    let (tag, unit, tile, target) = match *action {
        Action::AirportCommand { airport, command, tile, target, .. } => (
            AIRPORT_COMMAND_TAG + command.min(AIRPORT_COMMAND_MAX),
            airport,
            Some(tile),
            Some(target.unwrap_or(u32::MAX)),
        ),
        Action::ClearAirport { airport } => (CLEAR_AIRPORT_TAG, airport, None, None),
        Action::Scramble { unit, tile } => (SCRAMBLE_TAG, unit, Some(tile), None),
        Action::IncrementRallyTimer { airport, queue } => {
            w.put(&[RALLY_TIMER_TAG]);
            w.put(&airport.to_le_bytes());
            w.put(&[queue]);
            assert!(w.full || w.at - start == 6, "a rally's timer is six bytes");
            return;
        }
        Action::ReturnToBase { .. }
        | Action::SmartFarmers { .. }
        | Action::UnloadPassenger { .. } => {
            put_two_units(w, action);
            return;
        }
        Action::BuildGate { tech, tile, orientation } => {
            w.put(&[BUILD_GATE_TAG]);
            w.put(&tech.to_le_bytes());
            w.put(&tile.0.to_le_bytes());
            w.put(&tile.1.to_le_bytes());
            w.put(&[orientation]);
            assert!(w.full || w.at - start == BUILD_GATE_BYTES, "a gate is ten bytes");
            return;
        }
        _ => unreachable!("put_action encodes the first eight; only the airport's are left"),
    };
    w.put(&[tag]);
    w.put(&unit.to_le_bytes());
    if let Some((x, y)) = tile {
        w.put(&x.to_le_bytes());
        w.put(&y.to_le_bytes());
    }
    if let Some(target) = target {
        w.put(&target.to_le_bytes());
    }
    if let Action::AirportCommand { append, .. } = *action {
        w.put(&[u8::from(append)]);
    }
    assert!(w.full || w.at - start <= ORDER_BYTES_MAX as usize, "within the longest");
    assert!((AIRPORT_COMMAND_TAG..=SCRAMBLE_TAG).contains(&tag), "an airport tag");
    assert_eq!(tile.is_none(), tag == CLEAR_AIRPORT_TAG, "all but clearing have a tile");
    assert_eq!(target.is_some(), tag < CLEAR_AIRPORT_TAG, "only a command names a target");
    assert!(tag != CLEAR_AIRPORT_TAG || w.full || w.at - start == 5, "clearing is five bytes");
    assert!(tag != SCRAMBLE_TAG || w.full || w.at - start == 9, "a scramble is nine bytes");
}

/// Return to base and smart farmers: the tag, the unit, and the airport or granary.
fn put_two_units(w: &mut Writer<'_>, action: &Action) {
    let start = w.at;
    let (tag, unit, other) = match *action {
        Action::ReturnToBase { unit, airport } => (RETURN_TO_BASE_TAG, unit, airport),
        Action::SmartFarmers { unit, granary, first: false } => (SMART_FARMERS_TAG, unit, granary),
        Action::SmartFarmers { unit, granary, first: true } => {
            (SMART_FARMERS_FIRST_TAG, unit, granary)
        }
        Action::UnloadPassenger { transport, unit } => (UNLOAD_PASSENGER_TAG, transport, unit),
        _ => unreachable!("only return to base and smart farmers"),
    };
    w.put(&[tag]);
    w.put(&unit.to_le_bytes());
    w.put(&other.to_le_bytes());
    assert!(w.full || w.at - start == 9, "two units are nine bytes");
    assert!((RETURN_TO_BASE_TAG..=UNLOAD_PASSENGER_TAG).contains(&tag), "their tags");
}

/// A queued building, return to base and smart farmers, after the tag.
fn get_newest(r: &mut Reader<'_>, tag: u8) -> Result<Action, Error> {
    let start = r.at;
    let action = match tag {
        QUEUED_BUILD_TAG => {
            let (unit, class, tile) = (r.u32()?, r.u16()?, (r.u16()?, r.u16()?));
            Action::Queue { unit, order: Queued::Build { class, tile } }
        }
        RETURN_TO_BASE_TAG => Action::ReturnToBase { unit: r.u32()?, airport: r.u32()? },
        UNLOAD_PASSENGER_TAG => Action::UnloadPassenger { transport: r.u32()?, unit: r.u32()? },
        BUILD_GATE_TAG => {
            let tech = i32::from_le_bytes(r.take()?);
            let (tile, orientation) = ((r.u16()?, r.u16()?), r.u8()?);
            return Ok(Action::BuildGate { tech, tile, orientation });
        }
        ATTACK_PLAYERS_TAG => return get_attack_players(r),
        ADD_REMOVE_TAG => {
            let (player, resource, add) = (r.u8()?, r.u8()?, r.u8()?);
            if add > 1 {
                return Err(Error::Kind);
            }
            let amount = r.u32()?;
            assert!(r.at - start == ADD_REMOVE_BYTES - 1, "the change after its tag");
            return Ok(Action::AddRemoveResources { player, resource, amount, add: add == 1 });
        }
        SORT_SELECTION_TAG => {
            return Ok(Action::SortSelection { order: r.u8()?, target: r.u32()? });
        }
        _ => Action::SmartFarmers {
            unit: r.u32()?,
            granary: r.u32()?,
            first: tag == SMART_FARMERS_FIRST_TAG,
        },
    };
    assert!((QUEUED_BUILD_TAG..=UNLOAD_PASSENGER_TAG).contains(&tag), "the newest tags");
    assert!(r.at - start >= 8, "a unit and more");
    Ok(action)
}

/// A chat line, after its tag.
fn get_chat(r: &mut Reader<'_>) -> Result<Action, Error> {
    let length = r.u8()?;
    let line = game::chat::Line::new(r.bytes(usize::from(length))?).ok_or(Error::Range)?;
    assert_eq!(line.bytes().len(), usize::from(length), "the whole line");
    assert!(r.at <= r.bytes.len(), "read inside the message");
    Ok(Action::Chat { line })
}

/// The airport's orders, after the tag.
fn get_airport_order(r: &mut Reader<'_>, tag: u8) -> Result<Action, Error> {
    let start = r.at;
    let action = match tag {
        CLEAR_AIRPORT_TAG => Action::ClearAirport { airport: r.u32()? },
        RALLY_TIMER_TAG => Action::IncrementRallyTimer { airport: r.u32()?, queue: r.u8()? },
        SCRAMBLE_TAG => Action::Scramble { unit: r.u32()?, tile: (r.u16()?, r.u16()?) },
        _ => Action::AirportCommand {
            airport: r.u32()?,
            command: tag - AIRPORT_COMMAND_TAG,
            tile: (r.u16()?, r.u16()?),
            target: Some(r.u32()?).filter(|t| *t != u32::MAX),
            append: match r.u8()? {
                0 => false,
                1 => true,
                _ => return Err(Error::Kind),
            },
        },
    };
    let tagged = (AIRPORT_COMMAND_TAG..=SCRAMBLE_TAG).contains(&tag);
    assert!(tagged || tag == RALLY_TIMER_TAG, "an airport tag");
    assert!(r.at - start >= 4, "every airport order names a unit");
    assert!(r.at - start <= 13, "no airport order is longer than a command");
    assert!(r.at <= r.bytes.len(), "read inside the message");
    assert!(
        !matches!(action, Action::AirportCommand { command, .. } if command > AIRPORT_COMMAND_MAX),
        "commands up to 16"
    );
    Ok(action)
}

fn pair(w: &mut Writer<'_>, tag: u8, first: u32, second: u32) {
    assert!(matches!(tag, 2 | 6 | 7));
    let start = w.at;
    w.put(&[tag]);
    w.put(&first.to_le_bytes());
    w.put(&second.to_le_bytes());
    assert!(w.full || w.at - start == 9);
}

/// A part of the civilization purchase or request: the player, the count, the marks and the
/// codes.
fn get_purchase(r: &mut Reader<'_>, tag: u8) -> Result<Action, Error> {
    use game::civilization_purchase::CODES_PER_PART;
    let (player, count, marks) = (r.u8()?, r.u8()?, r.u8()?);
    let mut codes = [0u16; CODES_PER_PART];
    for code in &mut codes {
        *code = r.u16()?;
    }
    let players = u8::try_from(game::world::PLAYER_COUNT_MAX).expect("a few slots");
    let request = tag == CIVILIZATION_REQUEST_TAG;
    let marks_max = if request { 7 } else { 3 };
    if player >= players || usize::from(count) > CODES_PER_PART || marks > marks_max {
        return Err(Error::Range);
    }
    assert!(usize::from(count) <= CODES_PER_PART, "a part's codes");
    assert!(marks <= marks_max, "two marks, or three for a request");
    if request {
        let (first, last, premade) = (marks & 1 == 1, marks & 2 == 2, marks & 4 == 4);
        return Ok(Action::CivilizationRequest { player, codes, count, first, last, premade });
    }
    Ok(Action::CivilizationPurchase {
        player,
        codes,
        count,
        first: marks & 1 == 1,
        last: marks & 2 == 2,
    })
}

/// A cheat code, an epoch advanced, the whole map's sight toggled, and the host's civilization
/// timer (1 a warning, 0 the end).
fn get_player_action(r: &mut Reader<'_>, tag: u8) -> Result<Action, Error> {
    let start = r.at;
    let action = match tag {
        CHEAT_TAG => Action::Cheat { code: r.u32()?, argument: r.u32()? },
        INCREMENT_EPOCH_TAG => Action::IncrementEpoch,
        WORLD_VISIBLE_TAG => Action::ToggleWorldVisible,
        CIVILIZATION_TIMER_TAG => match r.u8()? {
            flag @ (0 | 1) => Action::CivilizationTimerExpired { warning: flag == 1 },
            _ => return Err(Error::Kind),
        },
        _ => unreachable!("only the player actions' tags"),
    };
    assert!(r.at - start < CHEAT_BYTES, "at most a cheat's words");
    assert!(tag != CHEAT_TAG || r.at - start == CHEAT_BYTES - 1, "a cheat's two words");
    Ok(action)
}

/// A change of stance (tag 8): toward a slot of the game, at war (1) or not (0).
fn get_stance(r: &mut Reader<'_>) -> Result<Action, Error> {
    let other = match r.u8()? {
        slot if usize::from(slot) < game::world::PLAYER_COUNT_MAX => slot,
        _ => return Err(Error::Kind),
    };
    let war = match r.u8()? {
        0 => false,
        1 => true,
        _ => return Err(Error::Kind),
    };
    assert!(usize::from(other) < game::world::PLAYER_COUNT_MAX, "a stance toward a slot");
    assert!(r.at >= 2, "both bytes were read");
    Ok(Action::SetStance { other, war })
}

/// The actions of tags 19 to 32, after the tag.
fn get_later(r: &mut Reader<'_>, tag: u8) -> Result<Action, Error> {
    let start = r.at;
    let action = match tag {
        19 => Action::Improve { unit: r.u32()?, stat: r.u8()? },
        20 => Action::Unimprove { unit: r.u32()?, stat: r.u8()? },
        21 => Action::Garrison { unit: r.u32()?, container: r.u32()? },
        22 => Action::Patrol { unit: r.u32()?, x: r.u16()?, y: r.u16()? },
        23 => Action::Load { unit: r.u32()?, transport: r.u32()? },
        24 => Action::Unload { transport: r.u32()?, x: r.u16()?, y: r.u16()? },
        25 => Action::Select { unit: r.u32()? },
        26 => Action::Unselect { unit: r.u32()? },
        27 => Action::AttackGround { unit: r.u32()?, tile: (r.u16()?, r.u16()?) },
        28 => Action::Lock {
            unit: r.u32()?,
            locked: match r.u8()? {
                0 => false,
                1 => true,
                _ => return Err(Error::Kind),
            },
        },
        29 => Action::Heal { unit: r.u32()?, target: r.u32()? },
        30 => Action::Replant { granary: r.u32()? },
        31 => Action::Disband { unit: r.u32()? },
        32 => Action::SelfDestruct { unit: r.u32()? },
        _ => return Err(Error::Kind),
    };
    assert!((19..=32).contains(&tag), "a later tag");
    assert!(!matches!(action, Action::Lock { .. }) || r.at - start == 5, "a unit and a byte");
    assert!(
        !matches!(action, Action::Heal { .. } | Action::Garrison { .. } | Action::Load { .. })
            || r.at - start == 8,
        "two units"
    );
    assert!(r.at - start >= 4, "every later action names a unit");
    assert!(r.at <= r.bytes.len(), "read inside the message");
    Ok(action)
}

/// A member of a move after its tag: the unit, the point and the yaw, then the settings, a byte
/// under the old tag and a `u16` under the wide one.
fn get_group_move(r: &mut Reader<'_>, tag: u8) -> Result<Action, Error> {
    assert!(tag == GROUP_MOVE_TAG || tag == GROUP_MOVE_WIDE_TAG, "a move's tags");
    let (unit, x, y, yaw) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?);
    let settings = if tag == GROUP_MOVE_WIDE_TAG { r.u16()? } else { u16::from(r.u8()?) };
    assert!(tag == GROUP_MOVE_WIDE_TAG || settings <= u16::from(u8::MAX), "a byte");
    Ok(Action::GroupMove { unit, x, y, yaw, settings })
}

/// The interface's statistics, a drop-off, or the shift mode, after its tag.
fn get_report(r: &mut Reader<'_>, tag: u8) -> Result<Action, Error> {
    let action = match tag {
        REPORT_STATISTICS_TAG => {
            Action::ReportStatistics { clicks: r.u32()?, selections: r.u32()? }
        }
        DROP_OFF_TAG => Action::DropOff { unit: r.u32()?, building: r.u32()? },
        _ => match r.u8()? {
            on @ 0..=1 => Action::ShiftMode { on: on == 1, clock: r.u32()? },
            _ => return Err(Error::Range),
        },
    };
    assert!(matches!(tag, REPORT_STATISTICS_TAG | DROP_OFF_TAG | SHIFT_MODE_TAG), "its tags");
    assert!(r.at <= r.bytes.len(), "within the bytes");
    Ok(action)
}

/// The orders on the selection as it stands: the bare Delete's, the train-or-research message
/// and the building placement.
fn get_on_selection(r: &mut Reader<'_>, tag: u8) -> Result<Action, Error> {
    let start = r.at;
    let action = match tag {
        DELETE_LEADER_TAG => Action::DeleteLeader,
        PRODUCE_TAG | UNPRODUCE_TAG => {
            let (named, tech) = (r.u32()?, i32::from_le_bytes(r.take()?));
            match r.u8()? {
                five @ 0..=1 if tag == PRODUCE_TAG => {
                    Action::Produce { named, tech, five: five == 1 }
                }
                five @ 0..=1 => Action::Unproduce { named, tech, five: five == 1 },
                _ => return Err(Error::Range),
            }
        }
        _ => {
            let (x, y, tech) = (r.u32()?, r.u32()?, i32::from_le_bytes(r.take()?));
            match r.u8()? {
                shift @ 0..=1 => Action::PlaceBuilding { x, y, tech, shift: shift == 1 },
                _ => return Err(Error::Range),
            }
        }
    };
    let read = [DELETE_LEADER_TAG, PRODUCE_TAG, UNPRODUCE_TAG, PLACE_BUILDING_TAG];
    assert!(read.contains(&tag), "its tags");
    assert!(r.at - start < ACTION_BYTES_MAX as usize, "within the longest");
    Ok(action)
}

/// The attack-player key: its defend flag, 0 or 1.
fn get_attack_players(r: &mut Reader<'_>) -> Result<Action, Error> {
    let flag = r.u8()?;
    if flag > 1 {
        return Err(Error::Range);
    }
    assert!(flag <= 1, "a flag");
    Ok(Action::AttackPlayers { defend: flag == 1 })
}

fn get_action(r: &mut Reader<'_>) -> Result<Action, Error> {
    let start = r.at;
    let action = match r.u8()? {
        0 => Action::Resign,
        1 => Action::Move { unit: r.u32()?, goal: (r.u16()?, r.u16()?) },
        2 => Action::Attack { unit: r.u32()?, target: r.u32()? },
        3 => Action::Train { building: r.u32()?, class: r.u16()? },
        4 => Action::Research { building: r.u32()?, tech: i32::from_le_bytes(r.take()?) },
        5 => Action::Build { unit: r.u32()?, class: r.u16()?, tile: (r.u16()?, r.u16()?) },
        6 => Action::Construct { unit: r.u32()?, target: r.u32()? },
        7 => Action::Gather { unit: r.u32()?, target: r.u32()? },
        8 => get_stance(r)?,
        9 => Action::MoveAt { unit: r.u32()?, goal: (r.u16()?, r.u16()?), pace: r.u16()? },
        10 => Action::Tribute { to: r.u8()?, resource: r.u8()?, amount: r.u32()? },
        11 => Action::Cast {
            unit: r.u32()?,
            tech: i32::from_le_bytes(r.take()?),
            tile: (r.u16()?, r.u16()?),
        },
        CAST_ON_TAG => Action::CastOn {
            unit: r.u32()?,
            tech: i32::from_le_bytes(r.take()?),
            target: r.u32()?,
            tile: (r.u16()?, r.u16()?),
        },
        13 => Action::Stop { unit: r.u32()? },
        15 => Action::Explore { unit: r.u32()? },
        17 => Action::Delete { unit: r.u32()? },
        tag @ 19..=32 => get_later(r, tag)?,
        tag @ (AIRPORT_COMMAND_TAG..=SCRAMBLE_TAG | RALLY_TIMER_TAG) => get_airport_order(r, tag)?,
        QUEUED_TAG => get_queued(r)?,
        tag @ QUEUED_BUILD_TAG..=UNLOAD_PASSENGER_TAG => get_newest(r, tag)?,
        CANCEL_PRODUCTION_TAG => Action::CancelProduction { building: r.u32()? },
        FLARE_TAG => Action::Flare { tile: (r.u16()?, r.u16()?) },
        GAME_SPEED_TAG => Action::GameSpeed { speed: r.u32()? },
        BUILD_GATE_TAG => get_newest(r, BUILD_GATE_TAG)?,
        CHAT_TAG => get_chat(r)?,
        MEMBER_TAG => {
            let order = r.u8()?;
            let (unit, a, b) = (r.u32()?, r.u32()?, r.u32()?);
            Action::Member { order, unit, a, b, marks: r.u8()? }
        }
        tag @ (REPORT_STATISTICS_TAG | DROP_OFF_TAG | SHIFT_MODE_TAG) => get_report(r, tag)?,
        CLICK_POINT_TAG => Action::ClickPoint { x: r.u32()?, y: r.u32()? },
        GESTURE_TAG => Action::Gesture { message: r.u8()?, value: r.u32()? },
        CONCEDE_TAG => Action::Concede,
        GAME_SAVED_TAG => Action::GameSaved,
        tag @ (ADD_REMOVE_TAG | ATTACK_PLAYERS_TAG | SORT_SELECTION_TAG) => get_newest(r, tag)?,
        BUILD_WALL_TAG => get_wall(r)?,
        tag @ (CIVILIZATION_PURCHASE_TAG | CIVILIZATION_REQUEST_TAG) => get_purchase(r, tag)?,
        tag @ (CHEAT_TAG | INCREMENT_EPOCH_TAG | WORLD_VISIBLE_TAG | CIVILIZATION_TIMER_TAG) => {
            get_player_action(r, tag)?
        }
        GROUP_FORMATION_TAG => Action::GroupFormation { message: r.u8()?, value: r.u8()? },
        tag @ (DELETE_LEADER_TAG | PRODUCE_TAG | PLACE_BUILDING_TAG | UNPRODUCE_TAG) => {
            get_on_selection(r, tag)?
        }
        tag @ (GROUP_MOVE_TAG | GROUP_MOVE_WIDE_TAG) => get_group_move(r, tag)?,
        18 => Action::SetRally {
            building: r.u32()?,
            tile: (r.u16()?, r.u16()?),
            target: game::command::NO_TARGET,
        },
        RALLY_TAG => get_rally(r)?,
        16 => Action::Dequeue { building: r.u32()?, tech: i32::from_le_bytes(r.take()?) },
        14 => Action::SetBehavior { unit: r.u32()?, stance: r.u8()? },
        _ => return Err(Error::Kind),
    };
    assert!(r.at <= r.bytes.len());
    assert!(r.at >= 1, "the tag was read");
    assert!(r.at - start <= ACTION_BYTES_MAX as usize, "no action is longer than the longest");
    let cast_on = matches!(action, Action::CastOn { .. });
    assert!(!cast_on || r.at - start == CAST_ON_BYTES, "a unit cast's length");
    let rally = matches!(action, Action::SetRally { .. });
    assert!(!rally || r.at - start == 9 || r.at - start == RALLY_BYTES, "a rally's length");
    assert!(!matches!(action, Action::Garrison { .. }) || r.at - start == 9, "a garrison's length");
    assert!(!matches!(action, Action::Heal { .. }) || r.at - start == 9, "a heal's length");
    assert!(!matches!(action, Action::Lock { .. }) || r.at - start == 6, "a lock's length");
    assert!(
        !matches!(
            action,
            Action::Replant { .. } | Action::Disband { .. } | Action::SelfDestruct { .. }
        ) || r.at - start == 5,
        "a panel order's length"
    );
    assert!(!matches!(action, Action::Patrol { .. }) || r.at - start == 9, "a patrol's length");
    assert!(
        !matches!(action, Action::Select { .. } | Action::Unselect { .. }) || r.at - start == 5,
        "a selection's length"
    );
    assert!(
        !matches!(action, Action::Load { .. } | Action::Unload { .. }) || r.at - start == 9,
        "a transport order's length"
    );
    assert!(
        !matches!(action, Action::Delete { .. } | Action::Explore { .. }) || r.at - start == 5,
        "a one-unit order's length"
    );
    assert!(
        !matches!(action, Action::Improve { .. } | Action::Unimprove { .. }) || r.at - start == 6,
        "an upgrade order's length"
    );
    assert!(
        !matches!(action, Action::SetStance { other, .. } if usize::from(other) >= game::world::PLAYER_COUNT_MAX),
        "a stance toward a slot"
    );
    Ok(action)
}

/// Writes a turn and its commands (all scheduled for its first tick). `None` if `out` is too
/// small.
pub fn encode_turn(turn: &Turn, commands: &[Command], out: &mut [u8]) -> Option<u32> {
    assert!(commands.len() <= super::COMMANDS_PER_TURN_MAX as usize);
    assert!(commands.iter().all(|c| c.tick == turn.first_tick));
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_TURN]);
    w.put(&turn.turn.to_le_bytes());
    w.put(&turn.first_tick.to_le_bytes());
    w.put(&[turn.ticks]);
    w.put(&u16::try_from(commands.len()).expect("bounded").to_le_bytes());
    for command in commands {
        w.put(&[command.player]);
        w.put(&command.sequence.to_le_bytes());
        put_action(&mut w, &command.action);
    }
    w.finish()
}

/// Reads a whole turn message, checking every field, and returns its header and its commands
/// (which can then be read without failing).
pub fn decode_turn(bytes: &[u8]) -> Result<(Turn, Commands<'_>), Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_TURN {
        return Err(Error::Kind);
    }
    let turn = Turn { turn: r.u32()?, first_tick: r.u32()?, ticks: r.u8()? };
    let count = r.u16()?;
    if !(1..=super::TICKS_PER_TURN_MAX).contains(&turn.ticks)
        || u32::from(count) > super::COMMANDS_PER_TURN_MAX
    {
        return Err(Error::Range);
    }
    let first = r.at;
    for _ in 0..count {
        if usize::from(r.u8()?) >= game::world::PLAYER_COUNT_MAX {
            return Err(Error::Range);
        }
        r.u32()?;
        get_action(&mut r)?;
    }
    r.end()?;
    assert_eq!(r.at, bytes.len());
    assert!(first == TURN_HEADER_BYTES as usize);
    Ok((turn, Commands { reader: Reader { bytes, at: first }, left: count, tick: turn.first_tick }))
}

/// A checked turn's commands.
#[derive(Debug)]
pub struct Commands<'a> {
    reader: Reader<'a>,
    left: u16,
    tick: u32,
}

impl Iterator for Commands<'_> {
    type Item = Command;

    fn next(&mut self) -> Option<Command> {
        if self.left == 0 {
            return None;
        }
        self.left -= 1;
        let player = self.reader.u8().expect("decode_turn checked it");
        let sequence = self.reader.u32().expect("decode_turn checked it");
        let action = get_action(&mut self.reader).expect("decode_turn checked it");
        assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX);
        assert!(self.left > 0 || self.reader.at == self.reader.bytes.len(), "the last ends it");
        Some(Command { tick: self.tick, player, sequence, action })
    }
}

pub fn encode_submit(sequence: u32, action: &Action, out: &mut [u8]) -> Option<u32> {
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_SUBMIT]);
    w.put(&sequence.to_le_bytes());
    put_action(&mut w, action);
    assert!(w.full || w.at > 5, "a kind, a sequence and an action tag");
    assert!(w.full || w.at <= 5 + ACTION_BYTES_MAX as usize);
    w.finish()
}

pub fn decode_submit(bytes: &[u8]) -> Result<(u32, Action), Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_SUBMIT {
        return Err(Error::Kind);
    }
    let sequence = r.u32()?;
    let action = get_action(&mut r)?;
    r.end()?;
    assert_eq!(r.at, bytes.len());
    assert!(bytes.len() > 5);
    Ok((sequence, action))
}

pub fn encode_checksum(turn: u32, checksum: u64, out: &mut [u8]) -> Option<u32> {
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_CHECKSUM]);
    w.put(&turn.to_le_bytes());
    w.put(&checksum.to_le_bytes());
    assert!(w.full || w.at == 13);
    assert!(w.full || w.out[0] == KIND_CHECKSUM);
    w.finish()
}

pub fn decode_checksum(bytes: &[u8]) -> Result<(u32, u64), Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_CHECKSUM {
        return Err(Error::Kind);
    }
    let turn = r.u32()?;
    let checksum = u64::from_le_bytes(r.take()?);
    r.end()?;
    assert_eq!(r.at, bytes.len());
    assert_eq!(bytes.len(), 13);
    Ok((turn, checksum))
}

/// A client's first message on a connection: a slot to join, or the slot and token it was
/// welcomed with, to rejoin after its connection dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The slot it would like when joining ([`ANY_SLOT`] for any).
    pub wanted: u8,
    pub rejoin: Option<(u8, u32)>,
}

/// The host's answer to a hello: the client's slot, the number of slots, and the token that
/// lets it rejoin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Welcome {
    pub player: u8,
    pub players: u8,
    pub token: u32,
}

/// A message with no body: [`KIND_ALIVE`] or [`KIND_LEAVE`].
pub fn encode_bare(kind: u8, out: &mut [u8]) -> Option<u32> {
    assert!(kind == KIND_ALIVE || kind == KIND_LEAVE, "a message with no body");
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[kind]);
    assert!(w.full || w.at == 1, "one byte");
    w.finish()
}

/// Reads a message with no body of `kind`.
pub fn decode_bare(kind: u8, bytes: &[u8]) -> Result<(), Error> {
    assert!(kind == KIND_ALIVE || kind == KIND_LEAVE, "a message with no body");
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != kind {
        return Err(Error::Kind);
    }
    r.end()?;
    assert_eq!(bytes[0], kind, "its kind");
    assert_eq!(bytes.len(), 1, "the kind alone");
    Ok(())
}

/// A refused hello's answer: the kind and the result as an `i32`.
pub fn encode_refused(result: i32, out: &mut [u8]) -> Option<u32> {
    assert_ne!(result, crate::original_join::ACCEPTED, "a refusal");
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_REFUSED]);
    w.put(&result.to_le_bytes());
    let written = w.finish();
    assert!(written.is_none_or(|n| n == 5), "a refusal is five bytes");
    written
}

pub fn decode_refused(bytes: &[u8]) -> Result<i32, Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_REFUSED {
        return Err(Error::Kind);
    }
    let result = i32::from_le_bytes(r.u32()?.to_le_bytes());
    r.end()?;
    if result == crate::original_join::ACCEPTED {
        return Err(Error::Range);
    }
    assert_eq!(r.at, 5, "a refusal is five bytes");
    Ok(result)
}

pub fn encode_hello(hello: &Hello, out: &mut [u8]) -> Option<u32> {
    let (rejoining, slot, token) = hello.rejoin.map_or((0, 0, 0), |(p, t)| (1, p, t));
    assert!(usize::from(slot) < game::world::PLAYER_COUNT_MAX, "a slot");
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_HELLO, hello.wanted, rejoining, slot]);
    w.put(&token.to_le_bytes());
    assert!(w.full || w.at == HELLO_BYTES, "a hello's length");
    w.finish()
}

pub fn decode_hello(bytes: &[u8]) -> Result<Hello, Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_HELLO {
        return Err(Error::Kind);
    }
    let (wanted, rejoining, slot, token) = (r.u8()?, r.u8()?, r.u8()?, r.u32()?);
    r.end()?;
    assert!(r.at == HELLO_BYTES, "every field was read");
    let slot_bad = usize::from(slot) >= game::world::PLAYER_COUNT_MAX;
    let wanted_bad = wanted != ANY_SLOT && usize::from(wanted) >= game::world::PLAYER_COUNT_MAX;
    if rejoining > 1 || slot_bad || wanted_bad {
        return Err(Error::Range);
    }
    assert_eq!(bytes.len(), HELLO_BYTES, "a hello's length");
    let rejoin = (rejoining == 1).then_some((slot, token));
    assert!(rejoining == 1 || rejoin.is_none(), "a join names no slot");
    Ok(Hello { wanted, rejoin })
}

pub fn encode_welcome(welcome: &Welcome, out: &mut [u8]) -> Option<u32> {
    assert!(welcome.player < welcome.players, "a slot of the game");
    assert!(usize::from(welcome.players) <= game::world::PLAYER_COUNT_MAX, "slots");
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_WELCOME, welcome.player, welcome.players]);
    w.put(&welcome.token.to_le_bytes());
    assert!(w.full || w.at == WELCOME_BYTES, "a welcome's length");
    w.finish()
}

pub fn decode_welcome(bytes: &[u8]) -> Result<Welcome, Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_WELCOME {
        return Err(Error::Kind);
    }
    let welcome = Welcome { player: r.u8()?, players: r.u8()?, token: r.u32()? };
    r.end()?;
    assert_eq!(r.at, WELCOME_BYTES, "every field was read");
    if welcome.player >= welcome.players
        || usize::from(welcome.players) > game::world::PLAYER_COUNT_MAX
    {
        return Err(Error::Range);
    }
    assert_eq!(bytes.len(), WELCOME_BYTES, "a welcome's length");
    assert!(welcome.player < welcome.players, "a slot of the game");
    Ok(welcome)
}

/// Why the host removed a player, as the removal notice says it (the original shows a message
/// for each: a player who left, was lost, fell out of sync or lagged).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    /// It left on purpose.
    Left = 0,
    /// Its connection dropped and it did not come back within the reconnect window.
    Lost = 1,
    /// A checksum vote found it out of sync.
    OutOfSync = 2,
    /// It answered too slowly for too long and was booted.
    Lagging = 3,
    /// It never arrived for the start.
    Absent = 4,
    /// The host removed it from the lobby (the original's kick, `crate::original_kick`).
    Kicked = 5,
}

impl Removal {
    fn from_byte(byte: u8) -> Result<Removal, Error> {
        let reason = match byte {
            0 => Removal::Left,
            1 => Removal::Lost,
            2 => Removal::OutOfSync,
            3 => Removal::Lagging,
            4 => Removal::Absent,
            5 => Removal::Kicked,
            _ => return Err(Error::Range),
        };
        assert_eq!(reason as u8, byte, "the byte names the reason");
        assert!(byte <= 5, "one of six reasons");
        Ok(reason)
    }
}

/// A chat line from slot `from`: at most [`CHAT_BYTES_MAX`] bytes.
pub fn encode_chat(from: u8, text: &[u8], out: &mut [u8]) -> Option<u32> {
    let length = u8::try_from(text.len()).ok().filter(|l| u32::from(*l) <= CHAT_BYTES_MAX)?;
    assert!(usize::from(from) < game::world::PLAYER_COUNT_MAX, "a slot speaks");
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_CHAT, from, length]);
    w.put_bytes(text);
    let written = w.finish();
    assert!(written.is_none_or(|n| n == 3 + u32::from(length)), "the header and the line");
    written
}

/// A chat line: who said it, and its bytes.
pub fn decode_chat(bytes: &[u8]) -> Result<(u8, &[u8]), Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_CHAT {
        return Err(Error::Kind);
    }
    let (from, length) = (r.u8()?, r.u8()?);
    if usize::from(from) >= game::world::PLAYER_COUNT_MAX || u32::from(length) > CHAT_BYTES_MAX {
        return Err(Error::Range);
    }
    let text = r.bytes(usize::from(length))?;
    r.end()?;
    assert_eq!(text.len(), usize::from(length), "the line as long as it said");
    Ok((from, text))
}

/// The lobby's setup at `revision`: at most [`SETUP_BYTES_MAX`] bytes.
pub fn encode_setup(revision: u32, setup: &[u8], out: &mut [u8]) -> Option<u32> {
    let length = u16::try_from(setup.len()).ok().filter(|l| u32::from(*l) <= SETUP_BYTES_MAX)?;
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_SETUP]);
    w.put(&revision.to_le_bytes());
    w.put(&length.to_le_bytes());
    w.put_bytes(setup);
    let written = w.finish();
    assert!(written.is_none_or(|n| n == 7 + u32::from(length)), "the header and the setup");
    written
}

pub fn decode_setup(bytes: &[u8]) -> Result<(u32, &[u8]), Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_SETUP {
        return Err(Error::Kind);
    }
    let (revision, length) = (r.u32()?, r.u16()?);
    if u32::from(length) > SETUP_BYTES_MAX {
        return Err(Error::Range);
    }
    let setup = r.bytes(usize::from(length))?;
    r.end()?;
    assert_eq!(setup.len(), usize::from(length), "the setup as long as it said");
    Ok((revision, setup))
}

/// A client's request to change field `field` of its own seat to `value` (at most
/// [`REQUEST_BYTES_MAX`] bytes); what the fields mean is the caller's.
pub fn encode_request(field: u8, value: &[u8], out: &mut [u8]) -> Option<u32> {
    let length = u8::try_from(value.len()).ok().filter(|l| u32::from(*l) <= REQUEST_BYTES_MAX)?;
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_REQUEST, field, length]);
    w.put_bytes(value);
    let written = w.finish();
    assert!(written.is_none_or(|n| n == 3 + u32::from(length)), "the header and the value");
    written
}

pub fn decode_request(bytes: &[u8]) -> Result<(u8, &[u8]), Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_REQUEST {
        return Err(Error::Kind);
    }
    let (field, length) = (r.u8()?, r.u8()?);
    if u32::from(length) > REQUEST_BYTES_MAX {
        return Err(Error::Range);
    }
    let value = r.bytes(usize::from(length))?;
    r.end()?;
    assert_eq!(value.len(), usize::from(length), "the value as long as it said");
    Ok((field, value))
}

/// The start of the game set up at `revision`, whose setup hashes to `hash`.
pub fn encode_start(revision: u32, hash: u64, out: &mut [u8]) -> Option<u32> {
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_START]);
    w.put(&revision.to_le_bytes());
    w.put(&hash.to_le_bytes());
    let written = w.finish();
    assert!(written.is_none_or(|n| n == 13), "a start is thirteen bytes");
    written
}

pub fn decode_start(bytes: &[u8]) -> Result<(u32, u64), Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_START {
        return Err(Error::Kind);
    }
    let revision = r.u32()?;
    let hash = u64::from_le_bytes(r.take()?);
    r.end()?;
    assert_eq!(r.at, 13, "a start is thirteen bytes");
    Ok((revision, hash))
}

/// The host removed slot `player` for `reason`.
pub fn encode_removed(player: u8, reason: Removal, out: &mut [u8]) -> Option<u32> {
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a slot");
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_REMOVED, player, reason as u8]);
    let written = w.finish();
    assert!(written.is_none_or(|n| n == 3), "a removal is three bytes");
    written
}

pub fn decode_removed(bytes: &[u8]) -> Result<(u8, Removal), Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_REMOVED {
        return Err(Error::Kind);
    }
    let player = r.u8()?;
    let reason = Removal::from_byte(r.u8()?)?;
    r.end()?;
    if usize::from(player) >= game::world::PLAYER_COUNT_MAX {
        return Err(Error::Range);
    }
    assert_eq!(r.at, 3, "a removal is three bytes");
    Ok((player, reason))
}

/// The lag status: the kind, the lagging slots as a `u16` (a bit each) and the resent flag.
pub fn encode_lag(lagging: u16, resent: bool, out: &mut [u8]) -> Option<u32> {
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_LAG]);
    w.put(&lagging.to_le_bytes());
    w.put(&[u8::from(resent)]);
    let written = w.finish();
    assert!(written.is_none_or(|n| n == 4), "a lag status is four bytes");
    written
}

pub fn decode_lag(bytes: &[u8]) -> Result<(u16, bool), Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_LAG {
        return Err(Error::Kind);
    }
    let lagging = r.u16()?;
    let resent = match r.u8()? {
        0 => false,
        1 => true,
        _ => return Err(Error::Range),
    };
    r.end()?;
    assert_eq!(r.at, 4, "a lag status is four bytes");
    assert!(resent || bytes[3] == 0, "the flag read");
    Ok((lagging, resent))
}

/// Bytes of a chat audience message.
pub const CHAT_TYPE_BYTES: u32 = 7;

/// Slot `from`'s chat audience: chat type `kind` (0 everyone, 1 allies, 2 enemies, 3 custom) and
/// its custom recipients `custom`, a bit each by world player.
pub fn encode_chat_type(from: u8, kind: u8, custom: u32, out: &mut [u8]) -> Option<u32> {
    assert!(usize::from(from) < game::world::PLAYER_COUNT_MAX, "a slot speaks");
    assert!(u32::from(kind) <= crate::original_chat::CUSTOM, "one of the four types");
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_CHAT_TYPE, from, kind]);
    w.put(&custom.to_le_bytes());
    let written = w.finish();
    assert!(written.is_none_or(|n| n == CHAT_TYPE_BYTES), "seven bytes");
    written
}

/// A chat audience: the slot, its chat type and its custom recipients.
pub fn decode_chat_type(bytes: &[u8]) -> Result<(u8, u8, u32), Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_CHAT_TYPE {
        return Err(Error::Kind);
    }
    let (from, kind) = (r.u8()?, r.u8()?);
    let custom = r.u32()?;
    let players = u32::try_from(game::world::PLAYER_COUNT_MAX).expect("a few players");
    let known = usize::from(from) < game::world::PLAYER_COUNT_MAX
        && u32::from(kind) <= crate::original_chat::CUSTOM
        && custom >> players == 0;
    if !known {
        return Err(Error::Range);
    }
    r.end()?;
    assert_eq!(r.at, CHAT_TYPE_BYTES as usize, "seven bytes");
    Ok((from, kind, custom))
}

/// Where world player `player`'s peer listens for a migrated game: its IPv4 address (zero
/// when the sender does not know it: the host fills in the address it hears a guest from),
/// its port (0 for the host's own peer, which has no other, and for a guest that cannot listen),
/// the token it rejoins by (0 for the host's own), and whether it is behind a firewall, so the
/// election passes it over while another could host (the original's behind-firewall flag,
/// `original_migration::Seat::firewalled`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contact {
    pub player: u8,
    pub address: [u8; 4],
    pub port: u16,
    pub token: u32,
    pub firewalled: bool,
}

/// Bytes of one contact.
pub const CONTACT_BYTES: u32 = 12;

/// Contacts, at most one a world player.
pub fn encode_contacts(contacts: &[Contact], out: &mut [u8]) -> Option<u32> {
    let count = u8::try_from(contacts.len()).ok()?;
    if usize::from(count) > game::world::PLAYER_COUNT_MAX {
        return None;
    }
    let mut w = Writer { out, at: 0, full: false };
    w.put(&[KIND_CONTACTS, count]);
    for contact in contacts {
        assert!(usize::from(contact.player) < game::world::PLAYER_COUNT_MAX, "a world player");
        w.put(&[contact.player]);
        w.put(&contact.address);
        w.put(&contact.port.to_le_bytes());
        w.put(&contact.token.to_le_bytes());
        w.put(&[u8::from(contact.firewalled)]);
    }
    let written = w.finish();
    assert!(written.is_none_or(|n| n == 2 + CONTACT_BYTES * u32::from(count)), "the size");
    written
}

/// Contacts into `out`; returns how many.
pub fn decode_contacts(
    bytes: &[u8],
    out: &mut [Contact; game::world::PLAYER_COUNT_MAX],
) -> Result<u32, Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.u8()? != KIND_CONTACTS {
        return Err(Error::Kind);
    }
    let count = r.u8()?;
    if usize::from(count) > game::world::PLAYER_COUNT_MAX {
        return Err(Error::Range);
    }
    for slot in out.iter_mut().take(usize::from(count)) {
        let player = r.u8()?;
        let address = [r.u8()?, r.u8()?, r.u8()?, r.u8()?];
        let (port, token, flag) = (r.u16()?, r.u32()?, r.u8()?);
        if usize::from(player) >= game::world::PLAYER_COUNT_MAX || flag > 1 {
            return Err(Error::Range);
        }
        *slot = Contact { player, address, port, token, firewalled: flag == 1 };
    }
    r.end()?;
    assert_eq!(r.at, 2 + usize::from(count) * CONTACT_BYTES as usize, "every contact read");
    Ok(u32::from(count))
}

/// Bytes before each message on a stream: its length.
pub const FRAME_HEADER_BYTES: u32 = 4;

/// Writes `message` with its length before it into `out`; `None` if it does not fit. An empty
/// message is the end of the game.
pub fn encode_frame(message: &[u8], out: &mut [u8]) -> Option<u32> {
    let length = u32::try_from(message.len()).ok().filter(|l| *l <= TURN_BYTES_MAX)?;
    let total = FRAME_HEADER_BYTES + length;
    let slot = out.get_mut(..super::index(total))?;
    slot[..4].copy_from_slice(&length.to_le_bytes());
    slot[4..].copy_from_slice(message);
    assert_eq!(slot.len(), message.len() + 4, "the length and the message");
    assert!(total >= FRAME_HEADER_BYTES, "a header at least");
    Some(total)
}

/// The first whole message at the start of `bytes`, read from a stream: how many bytes it
/// takes with its length, and the message (empty at the end of the game). `Ok(None)` when it
/// has not all arrived; an error when the length is more than any message.
pub fn next_frame(bytes: &[u8]) -> Result<Option<(u32, &[u8])>, Error> {
    let Some(head) = bytes.get(..4) else { return Ok(None) };
    let length = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
    assert!(bytes.len() >= 4, "the length has arrived");
    if length > TURN_BYTES_MAX {
        return Err(Error::Range);
    }
    let total = FRAME_HEADER_BYTES + length;
    let Some(message) = bytes.get(4..super::index(total)) else { return Ok(None) };
    assert_eq!(message.len(), super::index(length), "the whole message");
    assert!(super::index(total) <= bytes.len(), "inside the bytes");
    Ok(Some((total, message)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIONS: [Action; 88] = [
        Action::Cheat { code: 0x0c, argument: u32::MAX },
        Action::IncrementEpoch,
        Action::ToggleWorldVisible,
        Action::CivilizationTimerExpired { warning: true },
        Action::CivilizationTimerExpired { warning: false },
        Action::CivilizationPurchase {
            player: 16,
            codes: [0x15, 0x60c, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, u16::MAX],
            count: 2,
            first: true,
            last: false,
        },
        Action::CivilizationRequest {
            player: 3,
            codes: [0x60c, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7],
            count: 1,
            first: false,
            last: true,
            premade: true,
        },
        Action::GroupFormation { message: 0x78, value: 5 },
        Action::GroupFormation { message: 0x84, value: 19 },
        Action::ShiftMode { on: true, clock: 0x0102_0304 },
        Action::ShiftMode { on: false, clock: u32::MAX },
        Action::ClickPoint { x: 0x4148_0000, y: 0x41f4_0001 },
        Action::Gesture { message: 0x84, value: 0x103 },
        Action::Chat { line: game::chat::Line::EMPTY },
        Action::BuildWall { unit: 4, start: (3, 65535), end: (9, 0), tech: -12, marks: 0x60 },
        Action::DropOff { unit: 4, building: 1 << 24 },
        Action::AddRemoveResources { player: 3, resource: 6, amount: 1 << 31, add: true },
        Action::AddRemoveResources { player: 1, resource: 2, amount: 100, add: false },
        Action::Member { order: 0x9f, unit: 4, a: 12, b: 30, marks: 0x60 },
        Action::GroupMove {
            unit: 4,
            x: 0x4148_0000,
            y: 0x41f4_0000,
            yaw: 0x3e80_0000,
            settings: 0x16c,
        },
        Action::GameSpeed { speed: 0x3fc0_0000 },
        Action::SortSelection { order: 0x51, target: u32::MAX },
        Action::DeleteLeader,
        Action::Concede,
        Action::GameSaved,
        Action::Produce { named: 1 << 24, tech: -1, five: true },
        Action::Produce { named: 7, tech: 9000, five: false },
        Action::Unproduce { named: 7, tech: 9000, five: false },
        Action::Unproduce { named: 1 << 24, tech: -1, five: true },
        Action::PlaceBuilding {
            x: 12.0f32.to_bits(),
            y: 3.5f32.to_bits(),
            tech: 9200,
            shift: true,
        },
        Action::PlaceBuilding { x: u32::MAX, y: 0, tech: -1, shift: false },
        Action::ReportStatistics { clicks: 7, selections: u32::MAX },
        Action::UnloadPassenger { transport: 5, unit: 1 << 24 },
        Action::CancelProduction { building: 1 << 24 },
        Action::Flare { tile: (65535, 7) },
        Action::AttackPlayers { defend: true },
        Action::BuildGate { tech: -473, tile: (65535, 7), orientation: 3 },
        Action::Queue { unit: 4, order: Queued::Move { goal: (6, 7) } },
        Action::Queue { unit: 4, order: Queued::Attack { target: 1 << 24 } },
        Action::Queue { unit: 4, order: Queued::AttackGround { tile: (65535, 0) } },
        Action::Queue { unit: 4, order: Queued::Gather { target: 9 } },
        Action::Queue { unit: 4, order: Queued::Construct { target: 8 } },
        Action::Queue { unit: 4, order: Queued::Build { class: 300, tile: (6, 7) } },
        Action::Queue { unit: 4, order: Queued::ReturnToBase { airport: 9 } },
        Action::Queue { unit: 4, order: Queued::Rally { tile: (6, 7), target: 9 } },
        Action::ReturnToBase { unit: 4, airport: 9 },
        Action::SmartFarmers { unit: 4, granary: 9, first: true },
        Action::SmartFarmers { unit: 4, granary: 9, first: false },
        Action::AirportCommand {
            airport: 4,
            command: 8,
            tile: (6, 7),
            target: Some(9),
            append: true,
        },
        Action::AirportCommand {
            airport: 4,
            command: 15,
            tile: (6, 7),
            target: None,
            append: false,
        },
        Action::ClearAirport { airport: 4 },
        Action::IncrementRallyTimer { airport: 4, queue: 3 },
        Action::Scramble { unit: 4, tile: (6, 7) },
        Action::Lock { unit: 4, locked: true },
        Action::Lock { unit: 4, locked: false },
        Action::Heal { unit: 4, target: 5 },
        Action::Replant { granary: 4 },
        Action::Disband { unit: 4 },
        Action::SelfDestruct { unit: 4 },
        Action::Select { unit: 4 },
        Action::Unselect { unit: 4 },
        Action::Load { unit: 4, transport: 5 },
        Action::Unload { transport: 5, x: 6, y: 7 },
        Action::Patrol { unit: 4, x: 6, y: 7 },
        Action::AttackGround { unit: 4, tile: (6, 7) },
        Action::Garrison { unit: 4, container: 5 },
        Action::Improve { unit: 4, stat: 9 },
        Action::Unimprove { unit: 4, stat: 2 },
        Action::SetRally { building: 4, tile: (2, 3), target: u32::MAX },
        Action::SetRally { building: 4, tile: (2, 3), target: 12 },
        Action::Delete { unit: 4 },
        Action::Dequeue { building: 4, tech: 9100 },
        Action::Explore { unit: 4 },
        Action::SetBehavior { unit: 4, stance: 5 },
        Action::Stop { unit: 4 },
        Action::CastOn { unit: 3, tech: 1019, target: 1 << 24, tile: (9, 511) },
        Action::Cast { unit: 3, tech: 1018, tile: (9, 10) },
        Action::Tribute { to: 2, resource: 5, amount: 300 },
        Action::MoveAt { unit: 7, goal: (3, 4), pace: 250 },
        Action::Resign,
        Action::Move { unit: 7, goal: (3, 4) },
        Action::Attack { unit: 1, target: 2 },
        Action::Train { building: 9, class: 20 },
        Action::Research { building: 9, tech: -1 },
        Action::Build { unit: 5, class: 40, tile: (6, 7) },
        Action::Construct { unit: 5, target: 8 },
        Action::Gather { unit: 5, target: 9 },
        Action::SetStance { other: 3, war: true },
    ];

    /// Every action survives a submit and a turn; every cut, and every byte added, is an error.
    #[test]
    fn messages_round_trip_and_reject_damage() {
        let mut out = [0u8; TURN_BYTES_MAX as usize];
        for (sequence, action) in (0u32..).zip(ACTIONS) {
            let length = encode_submit(sequence, &action, &mut out).unwrap() as usize;
            assert_eq!(decode_submit(&out[..length]), Ok((sequence, action)));
            for cut in 0..length {
                assert!(decode_submit(&out[..cut]).is_err());
            }
        }
        let commands = ACTIONS.map(|action| Command { tick: 30, player: 2, sequence: 1, action });
        let turn = Turn { turn: 5, first_tick: 30, ticks: 4 };
        // More actions than a turn holds: a turn for each full share.
        for commands in commands.chunks(crate::COMMANDS_PER_TURN_MAX as usize) {
            let length = encode_turn(&turn, commands, &mut out).unwrap() as usize;
            let (decoded, list) = decode_turn(&out[..length]).unwrap();
            assert_eq!(decoded, turn);
            assert!(list.eq(commands.iter().copied()));
            for cut in 0..length {
                assert!(decode_turn(&out[..cut]).is_err(), "{cut}");
            }
            assert!(matches!(decode_turn(&out[..length + 1]), Err(Error::Trailing)));
        }
        let length = encode_checksum(9, u64::MAX - 3, &mut out).unwrap() as usize;
        assert_eq!(decode_checksum(&out[..length]), Ok((9, u64::MAX - 3)));
        assert_eq!(encode_checksum(9, 0, &mut out[..4]), None, "too small");
    }

    /// A chat line is its tag, its length and its bytes; the longest the game keeps round-trips
    /// in a turn, and a longer one cannot be made.
    #[test]
    fn a_chat_line_rides_in_a_turn() {
        let mut out = [0u8; TURN_BYTES_MAX as usize];
        let line = game::chat::Line::new(b"Help").unwrap();
        let length = encode_submit(3, &Action::Chat { line }, &mut out).unwrap() as usize;
        assert_eq!(out[5..length], [CHAT_TAG, 4, b'H', b'e', b'l', b'p']);
        assert_eq!(decode_submit(&out[..length]), Ok((3, Action::Chat { line })));
        let longest = game::chat::Line::new(&[b'a'; game::chat::LINE_BYTES_MAX]).unwrap();
        let commands =
            [Command { tick: 1, player: 1, sequence: 0, action: Action::Chat { line: longest } };
                64];
        let turn = Turn { turn: 1, first_tick: 1, ticks: 1 };
        let length = encode_turn(&turn, &commands, &mut out).unwrap() as usize;
        assert!(length <= TURN_BYTES_MAX as usize, "a full turn of the longest lines fits");
        assert!(decode_turn(&out[..length]).unwrap().1.eq(commands));
    }

    /// A passenger set down is its tag (the one after smart farmers' two), the transport and
    /// the passenger, little-endian: nine bytes after the submit's kind and sequence.
    #[test]
    fn a_passenger_set_down_is_nine_bytes() {
        let mut out = [0u8; 32];
        let action = Action::UnloadPassenger { transport: 0x0102_0304, unit: 0x0a0b_0c0d };
        let length = encode_submit(7, &action, &mut out).unwrap() as usize;
        assert_eq!(length, 5 + 9);
        assert_eq!(out[5], UNLOAD_PASSENGER_TAG);
        assert_eq!(UNLOAD_PASSENGER_TAG, SMART_FARMERS_TAG + 2);
        assert_eq!(out[6..14], [4, 3, 2, 1, 0x0d, 0x0c, 0x0b, 0x0a]);
        assert_eq!(decode_submit(&out[..length]), Ok((7, action)));
    }

    /// A member of a move goes with its settings as a `u16` under its own tag, the facing
    /// above the byte; one written under the old tag, its settings a byte, is read still.
    #[test]
    fn a_move_carries_its_facing_and_the_old_tag_reads() {
        let mut out = [0u8; 32];
        let settings = game::group_move::FACING_REQUIRED | 0x61;
        let action = Action::GroupMove { unit: 9, x: 1, y: 2, yaw: 3, settings };
        let length = encode_submit(4, &action, &mut out).unwrap() as usize;
        assert_eq!(length, 5 + GROUP_MOVE_WIDE_BYTES);
        assert_eq!(out[5], GROUP_MOVE_WIDE_TAG);
        assert_eq!(out[length - 2..length], [0x61, 0x01], "the settings, little-endian");
        assert_eq!(decode_submit(&out[..length]), Ok((4, action)));
        // The same member as the old tag wrote it: one byte of settings, no facing.
        out[5] = GROUP_MOVE_TAG;
        let old = Action::GroupMove { unit: 9, x: 1, y: 2, yaw: 3, settings: 0x61 };
        assert_eq!(decode_submit(&out[..length - 1]), Ok((4, old)));
    }

    /// The session messages round-trip, and damaged ones are errors.
    #[test]
    fn session_messages_round_trip() {
        let mut out = [0u8; 32];
        for hello in
            [Hello { wanted: ANY_SLOT, rejoin: None }, Hello { wanted: 3, rejoin: Some((2, 77)) }]
        {
            let length = encode_hello(&hello, &mut out).unwrap() as usize;
            assert_eq!(decode_hello(&out[..length]), Ok(hello));
            assert!(decode_hello(&out[..length - 1]).is_err(), "cut");
        }
        out[2] = 2;
        assert_eq!(decode_hello(&out[..8]), Err(Error::Range), "rejoining is 0 or 1");
        let welcome = Welcome { player: 2, players: 3, token: 0xdead_beef };
        let length = encode_welcome(&welcome, &mut out).unwrap() as usize;
        assert_eq!(decode_welcome(&out[..length]), Ok(welcome));
        out[1] = 3;
        assert_eq!(decode_welcome(&out[..length]), Err(Error::Range), "a slot outside the game");
        assert_eq!(encode_bare(KIND_ALIVE, &mut out), Some(1));
        assert_eq!(decode_bare(KIND_ALIVE, &out[..1]), Ok(()));
        assert_eq!(decode_bare(KIND_LEAVE, &out[..1]), Err(Error::Kind));
        assert_eq!(decode_bare(KIND_ALIVE, &[KIND_ALIVE, 0]), Err(Error::Trailing));
    }

    /// The lobby's and the chat's messages round-trip; every cut, every byte added and every
    /// length past its limit is an error.
    #[test]
    fn lobby_messages_round_trip() {
        let mut out = [0u8; 600];
        let line = "hello, world: ça va".as_bytes();
        let length = encode_chat(3, line, &mut out).unwrap() as usize;
        assert_eq!(decode_chat(&out[..length]), Ok((3, line)));
        let setup = [7u8; SETUP_BYTES_MAX as usize];
        let setup_length = encode_setup(9, &setup, &mut out).unwrap() as usize;
        assert_eq!(decode_setup(&out[..setup_length]), Ok((9, &setup[..])));
        for cut in 0..setup_length {
            assert!(decode_setup(&out[..cut]).is_err(), "cut at {cut}");
        }
        assert!(encode_setup(1, &[0u8; SETUP_BYTES_MAX as usize + 1], &mut out).is_none());
        let length = encode_request(2, b"Tyler", &mut out).unwrap() as usize;
        assert_eq!(decode_request(&out[..length]), Ok((2, &b"Tyler"[..])));
        assert!(decode_request(&out[..=length]).is_err(), "a byte added");
        let length = encode_start(4, u64::MAX - 1, &mut out).unwrap() as usize;
        assert_eq!(decode_start(&out[..length]), Ok((4, u64::MAX - 1)));
        let length = encode_removed(2, Removal::OutOfSync, &mut out).unwrap() as usize;
        assert_eq!(decode_removed(&out[..length]), Ok((2, Removal::OutOfSync)));
        out[2] = 9;
        assert_eq!(decode_removed(&out[..length]), Err(Error::Range), "no such reason");
        assert!(encode_chat(1, &[b'a'; CHAT_BYTES_MAX as usize + 1], &mut out).is_none());
        out[..3].copy_from_slice(&[KIND_CHAT, 1, 200]);
        assert_eq!(decode_chat(&out[..203]), Err(Error::Range), "a line too long");
        let length = encode_chat_type(3, 3, 0b1_0100, &mut out).unwrap() as usize;
        assert_eq!(out[..length], [KIND_CHAT_TYPE, 3, 3, 0x14, 0, 0, 0]);
        assert_eq!(decode_chat_type(&out[..length]), Ok((3, 3, 0b1_0100)));
        assert!(decode_chat_type(&out[..length - 1]).is_err(), "cut");
        out[2] = 4;
        assert_eq!(decode_chat_type(&out[..length]), Err(Error::Range), "no such type");
        let contacts = [
            Contact { player: 1, address: [0; 4], port: 0, token: 0, firewalled: false },
            Contact {
                player: 3,
                address: [192, 168, 1, 9],
                port: 40_000,
                token: 77,
                firewalled: true,
            },
        ];
        let length = encode_contacts(&contacts, &mut out).unwrap() as usize;
        assert_eq!(length, 26);
        let mut read = [Contact::default(); game::world::PLAYER_COUNT_MAX];
        assert_eq!(decode_contacts(&out[..length], &mut read), Ok(2));
        assert_eq!(read[..2], contacts);
        assert!(decode_contacts(&out[..length - 1], &mut read).is_err(), "cut");
        out[length - 1] = 2;
        assert_eq!(decode_contacts(&out[..length], &mut read), Err(Error::Range), "a flag");
    }

    /// Frames come apart only when whole; an overlong length is an error.
    #[test]
    fn frames_split_a_stream() {
        let mut stream = [0u8; 32];
        let first = encode_frame(&[KIND_ALIVE], &mut stream).unwrap() as usize;
        let second = encode_frame(&[], &mut stream[first..]).unwrap() as usize;
        assert_eq!((first, second), (5, 4));
        assert_eq!(next_frame(&stream[..3]), Ok(None), "the length is not all here");
        assert_eq!(next_frame(&stream[..4]), Ok(None), "the message is not here");
        assert_eq!(next_frame(&stream[..9]), Ok(Some((5, &[KIND_ALIVE][..]))));
        assert_eq!(next_frame(&stream[5..9]), Ok(Some((4, &[][..]))), "the end of the game");
        assert_eq!(next_frame(&u32::MAX.to_le_bytes()), Err(Error::Range));
    }
}

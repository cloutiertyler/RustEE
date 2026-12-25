//! The port's own player's orders, sent to an original host as the original's client sends
//! them (`notes/neoee_join.md` 5).
//!
//! - **When.** The original's interface hands each message to
//!   `NESynchronousClient::ProcessUserInputMessage` (lle:10052903) as the player gives the
//!   order. NeoEE's client sent every one as a datagram of its own at once, between its tick
//!   answers (`game/parity/neoee-6.log`: 0x4e and 0x4d; `neoee-15.log`: 0x4b and 0xa6). The
//!   order is not run locally: the host puts it in a later communications tick for everyone,
//!   and every peer, this one included, runs it in that tick. So [`Orders`] only queues and
//!   sends; the caller applies the order when the host's tick carries it back.
//! - **How.** Each action is the original's messages (`original_encode`): select the unit
//!   (0x48), then the order, or one message for the player's own actions. A move on the
//!   selection (`Action::GroupMove`, a member per unit) waits for its last member and goes as
//!   the original's client sends a move: the selection's packed ids (0x4e) when they changed
//!   since the last ones queued, the formation when it changed since the last move (0x78; a
//!   fresh selection's is the short line), and the move (0x4d), so the host runs one group move
//!   with one draw, as it would for an original player. Every message carries the selection
//!   stamp at byte 4, raised by each selection message as it leaves
//!   (`EEClient::HandleUserInput` 004b0aa3).
//! - **The rate limit** ([`Limiter`]): in a window of 1000 ms from a first message, ten more
//!   pass and the rest are dropped (`TMGetTime() - +0xc4 < 0x3e9`, `9 < +0xc8`); a message after
//!   the window opens a new one. The original drops a refused message; the port keeps it queued
//!   and sends it in a later window, so an order is late rather than lost. The message's own
//!   permission (its vtable `+0xc`) is taken to be granted **[gap]**.

use crate::original_encode::{self as encode, ACTION_BYTES_MAX};
use crate::original_game;
use game::command::Action;

/// A window's length: messages strictly less than 1001 ms after its first share it.
pub const WINDOW_MS: u64 = 1001;
/// Messages a window lets through after its first.
pub const WINDOW_MORE_MAX: u32 = 10;
/// Actions the queue holds.
pub const ORDERS_MAX: u32 = 64;
const QUEUE_BYTES: u32 = ORDERS_MAX * ACTION_BYTES_MAX + 2 * encode::GROUP_MOVE_BYTES_MAX;
/// The most members one move takes.
const MEMBERS_MAX: usize = game::group_move::MEMBERS_MAX;

const _: () = assert!(WINDOW_MORE_MAX == 10, "`9 < count` refuses the eleventh");
const _: () = assert!(QUEUE_BYTES <= 32_768, "a small queue, room for chat lines");

/// The client's rate limit on its own messages (`+0xc4` the window's start, `+0xc8` the
/// messages after it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limiter {
    start_ms: Option<u64>,
    more: u32,
}

impl Limiter {
    /// Whether a message at `now_ms` may go, counting it when it does.
    pub fn admit(&mut self, now_ms: u64) -> bool {
        let inside = self.start_ms.is_some_and(|s| now_ms.saturating_sub(s) < WINDOW_MS);
        if !inside {
            (self.start_ms, self.more) = (Some(now_ms), 0);
            return true;
        }
        if self.more >= WINDOW_MORE_MAX {
            return false;
        }
        self.more += 1;
        assert!(self.more <= WINDOW_MORE_MAX, "bounded");
        assert!(self.start_ms.is_some(), "inside a window");
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The queue is full.
    Full,
    /// The action has no message of the original's yet.
    Encode(encode::Error),
}

/// Writes the sender's world player into the messages that name one: a wall (0x59, the word at
/// 25), a gate (0x86, 21) and the attack-player key (0x70, 5). The original's interface names the
/// local player by its number (`+0x45c`, `QueueBuildWallMessage_00401934`), and every peer builds
/// for the player that word finds in `DAT_00918374` (`EEMBuildWall::Execute` 004b420a,
/// `FUN_005346e4`): the sender's network slot there is another player, or none.
pub fn name_player(message: &mut [u8], player: u8) {
    assert!(message.len() >= 5, "a game message's header");
    let at = match message[1] {
        0x59 => 25,
        0x86 => 21,
        0x70 => 5,
        _ => return,
    };
    message[at..at + 4].copy_from_slice(&u32::from(player).to_le_bytes());
    assert_eq!(message[at], player, "the player named");
}

/// The player's orders waiting to go, as whole messages back to back.
#[derive(Clone, Debug)]
pub struct Orders {
    bytes: [u8; QUEUE_BYTES as usize],
    length: u32,
    queued: u32,
    /// A move's members so far, waiting for its last.
    members: [u32; MEMBERS_MAX],
    member_count: u16,
    /// The formation the host was last told of (0x78; the selection's `+0x34`, a short line
    /// until changed).
    formation: u8,
    /// The point of the person's last click this frame (`Action::ClickPoint`), which the
    /// orders at its tile take ([`encode::place_click`]).
    clicked: Option<(u32, u32)>,
    /// The selection stamp (`EEClient+0xf3`): raised by each selection message sent, and
    /// carried at byte 4 by every message ([`Orders::flush`]).
    stamp: u8,
    /// The selection the host holds for this sender, as its messages left it (`told_known`
    /// false after a selection message the queue cannot follow): a move or order on the same
    /// members sends no selection again, as the original's client sends one only when it
    /// changes.
    told: [u32; MEMBERS_MAX],
    told_count: u16,
    told_known: bool,
    /// The person's selection as `Action::Select` and `Action::Unselect` changed it, and whether
    /// it changed since it was last told ([`Orders::tell_selection`]).
    wanted: [u32; MEMBERS_MAX],
    wanted_count: u16,
    changed: bool,
    /// The sender's world player (the top byte of its units' ids): a `Select` of another
    /// player's unit is a look (`Orders::set_player`).
    player: Option<u8>,
    /// The sender's slot, as the last push gave it.
    slot: Option<u8>,
    /// The gesture the person changed the selection with (`Action::Gesture`), whose own
    /// message the change goes as, and the units a box carries.
    gesture: Option<(u8, u32)>,
    carried: [u32; MEMBERS_MAX],
    carried_count: u16,
}

/// The selection messages (`FUN_005470b0` runs them through `ExecuteSelectionMessage_004b18c5`;
/// `EEClient::HandleUserInput` 004b0aa3 raises the stamp for them): select unit, add, remove,
/// unselect all, select units, add units, add and remove units, always add, and 0x82, 0x84,
/// 0x96.
pub const SELECTION_MESSAGES: [u8; 11] =
    [0x48, 0x49, 0x4a, 0x4b, 0x4e, 0x4f, 0x50, 0x76, 0x82, 0x84, 0x96];

impl Default for Orders {
    fn default() -> Orders {
        Orders {
            bytes: [0; QUEUE_BYTES as usize],
            length: 0,
            queued: 0,
            members: [0; MEMBERS_MAX],
            member_count: 0,
            formation: 0,
            clicked: None,
            stamp: 0,
            told: [0; MEMBERS_MAX],
            told_count: 0,
            told_known: true,
            wanted: [0; MEMBERS_MAX],
            wanted_count: 0,
            changed: false,
            player: None,
            slot: None,
            gesture: None,
            carried: [0; MEMBERS_MAX],
            carried_count: 0,
        }
    }
}

impl Orders {
    /// Messages waiting.
    pub fn waiting(&self) -> u32 {
        assert!(self.length <= QUEUE_BYTES, "within the queue");
        self.queued
    }

    /// Queues `action` as the original's messages from `slot`: how many messages (none for a
    /// move's member before its last, and for a click's point, which goes in the order after it).
    pub fn push(&mut self, action: &Action, slot: u8) -> Result<u32, Error> {
        if let Action::ClickPoint { x, y } = *action {
            self.clicked = Some((x, y));
            return Ok(0);
        }
        // The sort is no message of the original's: its order's `Execute` sorts, and the host's
        // tick carries the order back with the sort ahead of it (`original_orders`).
        if let Action::SortSelection { .. } = *action {
            return Ok(0);
        }
        self.slot = Some(slot);
        // A selection's changes gather until the next message, then go as the original's
        // interface sends them ([`Orders::tell_selection`]); a look goes at once.
        match *action {
            Action::Select { unit } => return self.select(unit, slot),
            Action::Unselect { unit } => {
                self.unselect(unit);
                return Ok(0);
            }
            Action::Gesture { message, value } => {
                self.note_gesture(message, value);
                return Ok(0);
            }
            _ => {}
        }
        let told = self.tell_selection(slot)?;
        self.push_order(action, slot).map(|count| count + told)
    }

    /// [`Orders::push`] for an action that is no selection change.
    fn push_order(&mut self, action: &Action, slot: u8) -> Result<u32, Error> {
        if let Action::GroupMove { unit, x, y, yaw, settings } = *action {
            return self.push_member(unit, (x, y, yaw), settings, slot);
        }
        if let Action::Member { order, unit, a, b, marks } = *action {
            return self.push_order_member((order, unit, a, b), marks, slot);
        }
        if let Action::BuildWall { unit, marks, .. } = *action {
            return self.push_wall_member(action, (unit, marks), slot);
        }
        let told = self.stand(action, slot)?;
        let mut message = [0u8; ACTION_BYTES_MAX as usize];
        let length = encode::encode(action, slot, &mut message).map_err(Error::Encode)?;
        let message = &message[..crate::index(length)];
        // A production message at one of the person's selected buildings goes bare, for all of
        // them; at any other building, on that one alone.
        let mut bare = self.unrepeated(message);
        if encode::produced(action).is_some_and(|named| self.wants(named)) && message[1] == 0x48 {
            bare = original_game::next(message).expect("whole messages").1;
        }
        Ok(told + self.queue_whole(bare)?)
    }

    /// Starts from a loaded game: the sender's selection as the file had it, which every peer
    /// holds for it already (`game::saved_selections`), and its formation.
    pub fn resume(&mut self, selected: &[u32], formation: u8) {
        assert!(selected.len() <= MEMBERS_MAX, "a bounded selection");
        assert_eq!((self.stamp, self.waiting()), (0, 0), "before anything is sent");
        self.told[..selected.len()].copy_from_slice(selected);
        self.wanted[..selected.len()].copy_from_slice(selected);
        let count = u16::try_from(selected.len()).expect("a bounded selection");
        (self.told_count, self.wanted_count) = (count, count);
        self.formation = formation;
        assert!(self.told_known && !self.changed, "nothing to tell");
    }

    /// The person's selection as the actions pushed left it.
    pub fn selected(&self) -> &[u32] {
        let count = usize::from(self.wanted_count);
        assert!(count <= MEMBERS_MAX, "a bounded selection");
        assert!(count == 0 || self.wanted[0] != 0, "units have ids");
        &self.wanted[..count]
    }

    /// Whether the person has `unit` selected.
    fn wants(&self, unit: u32) -> bool {
        assert!(usize::from(self.wanted_count) <= MEMBERS_MAX, "a bounded selection");
        self.wanted[..usize::from(self.wanted_count)].contains(&unit)
    }

    /// Queues the first of `actions`, or with it all those after it that the original's
    /// interface sends as one message on the selection ([`encode::whole`]): the same order to
    /// every unit the person has selected, one after another. How many actions went, and how
    /// many messages they made.
    pub fn push_run(&mut self, actions: &[Action], slot: u8) -> (usize, Result<u32, Error>) {
        let Some(first) = actions.first() else { return (0, Ok(0)) };
        if let Action::Tribute { to, .. } = *first {
            return self.push_tributes(to, actions, slot);
        }
        let wanted = usize::from(self.wanted_count);
        let mut message = [0u8; ACTION_BYTES_MAX as usize];
        let length = match encode::whole(first, slot, &mut message) {
            Ok(Some(length)) if wanted > 1 && actions.len() >= wanted => length,
            _ => return (1, self.push(first, slot)),
        };
        let message = &message[..crate::index(length)];
        let run = &actions[..wanted];
        let same = run.iter().all(|action| {
            let mut other = [0u8; ACTION_BYTES_MAX as usize];
            let written = encode::whole(action, slot, &mut other);
            written == Ok(Some(length)) && other[..message.len()] == *message
        });
        let ordered = |unit: &u32| run.iter().any(|a| encode::ordered_unit(a) == Some(*unit));
        if !same || !self.wanted[..wanted].iter().all(ordered) {
            return (1, self.push(first, slot));
        }
        self.slot = Some(slot);
        let queued = self.tell_selection(slot).and_then(|told| {
            let again = self.hold_wanted(slot)?;
            Ok(told + again + self.queue_whole(message)?)
        });
        assert_eq!(run.len(), wanted, "an action for each selected unit");
        (wanted, queued)
    }

    /// Queues the tributes to `to` that open `actions`, each of another resource, as the one
    /// message the diplomacy form's OK sends for a row (005c5995): the original tells both
    /// players of each message in a chat line of its own (`EEMPayTribute::Execute` 004ba6be).
    fn push_tributes(
        &mut self,
        to: u8,
        actions: &[Action],
        slot: u8,
    ) -> (usize, Result<u32, Error>) {
        let mut amounts = [0u32; 5];
        let mut taken = 0usize;
        for action in actions.iter().take(amounts.len()) {
            let Action::Tribute { to: other, resource, amount } = *action else { break };
            let held = amounts.get_mut(usize::from(resource.wrapping_sub(2)));
            let Some(held) = held.filter(|held| other == to && **held == 0) else { break };
            *held = amount;
            taken += 1;
        }
        if taken == 0 {
            return (1, self.push(&actions[0], slot));
        }
        self.slot = Some(slot);
        let queued = self.tell_selection(slot).and_then(|told| {
            let mut message = [0u8; ACTION_BYTES_MAX as usize];
            let length =
                encode::tributes(slot, to, amounts, &mut message).map_err(Error::Encode)?;
            Ok(told + self.queue_whole(&message[..crate::index(length)])?)
        });
        assert!(taken <= amounts.len(), "a row's five at most");
        assert!(taken <= actions.len(), "of those given");
        (taken, queued)
    }

    /// Makes the host's selection the person's when an order left it another. How many messages
    /// went in.
    fn hold_wanted(&mut self, slot: u8) -> Result<u32, Error> {
        let wanted = &self.wanted[..usize::from(self.wanted_count)];
        let told = &self.told[..usize::from(self.told_count)];
        let same = told.len() == wanted.len() && wanted.iter().all(|u| told.contains(u));
        if self.told_known && same {
            return Ok(0);
        }
        self.changed = true;
        let queued = self.tell_selection(slot)?;
        assert!(!self.changed, "told");
        assert!(self.told_known, "and known");
        Ok(queued)
    }

    /// Before an order that runs on the selection as it stands, makes the host's selection the
    /// person's again: an order on one unit (0x48 and the order) leaves that unit alone selected
    /// there. A rally on a building outside the person's selection selects it alone first. How
    /// many messages went in.
    ///
    /// A rally must never run on an empty selection: `EEMSetRallyGoal::Execute` (004be00d)
    /// acknowledges its goal with the selection's leader and no check (004be5fc), and
    /// `EEPlayer::PlayOrderAcknowledgement` (00558f8d) reads through it, which stops the original
    /// on every machine of the game at once (`notes/network_messages.md` 3.8). A cast (0x75) on
    /// the selection an order on another unit left behind is cast by nobody.
    fn stand(&mut self, action: &Action, slot: u8) -> Result<u32, Error> {
        // A cast is kept to the casters selected in the same way.
        let rallied = encode::rallied(action).or(encode::cast_by(action));
        let stands = matches!(
            action,
            Action::DeleteLeader
                | Action::CancelProduction { .. }
                | Action::Unimprove { .. }
                | Action::Load { .. }
                | Action::PlaceBuilding { .. }
        ) || encode::produced(action).is_some_and(|named| self.wants(named));
        if rallied.is_none() && !stands {
            return Ok(0);
        }
        let wanted = &self.wanted[..usize::from(self.wanted_count)];
        let told = &self.told[..usize::from(self.told_count)];
        if !wanted.is_empty() && rallied.is_none_or(|building| wanted.contains(&building)) {
            return self.hold_wanted(slot);
        }
        let Some(building) = rallied else { return Ok(0) };
        if self.told_known && told.contains(&building) {
            return Ok(0);
        }
        let mut message = [0u8; 9];
        let length = encode::selection_change(0x48, Some(building), slot, &mut message)
            .map_err(Error::Encode)?;
        let queued = self.append(&message[..crate::index(length)], 1)?;
        (self.told[0], self.told_count, self.told_known) = (building, 1, true);
        assert_eq!(queued, 1, "one selection");
        assert!(self.told[..1].contains(&building), "the building selected");
        Ok(queued)
    }

    /// `messages` without a leading select unit (0x48) that would select again the one unit the
    /// person has selected and the host was told of: the original's interface sends a selection
    /// only when it changes. Sent again it could also empty the selection, since
    /// `EEPlayer::SelectUnit` (0055b2e2) empties it before refusing a unit out of hit points,
    /// which otherwise stays selected until it rots.
    fn unrepeated<'m>(&self, messages: &'m [u8]) -> &'m [u8] {
        let Ok((message, after)) = original_game::next(messages) else { return messages };
        if message[1] != 0x48 || message.len() < 9 || after.is_empty() {
            return messages;
        }
        let unit = [u32::from_le_bytes([message[5], message[6], message[7], message[8]])];
        let told = self.told_known && self.told[..usize::from(self.told_count)] == unit;
        let wanted = self.wanted[..usize::from(self.wanted_count)] == unit;
        if told && wanted { after } else { messages }
    }

    /// Drops the orders still waiting that would fault the original for want of a unit that no
    /// longer `stands` in the sender's world: a rally whose building is gone, which its host's
    /// selection may have lost by the rally's turn ([`Orders::stand`]), and a load (0x67) whose
    /// named passenger is, which `EEMLoadTransport::Execute` (004b9446) looks up and reads
    /// without a check. Called before each [`Orders::flush`]. How many went.
    pub fn forget_gone(&mut self, stands: &dyn Fn(u32) -> bool) -> u32 {
        let (mut at, mut dropped) = (0usize, 0u32);
        for _ in 0..self.queued {
            let end = crate::index(self.length);
            let (message, _) =
                original_game::next(&self.bytes[at..end]).expect("whole messages queued");
            let size = message.len();
            let word = |at: usize| {
                u32::from_le_bytes([message[at], message[at + 1], message[at + 2], message[at + 3]])
            };
            let named = match message[1] {
                0x66 if size >= 21 => Some(word(17)),
                // The passenger, or -1 for the whole selection.
                0x67 if size >= 13 => Some(word(9)).filter(|unit| *unit != u32::MAX),
                _ => None,
            };
            if named.is_none_or(stands) {
                at += size;
                continue;
            }
            self.bytes.copy_within(at + size..end, at);
            self.length -= u32::try_from(size).expect("a message");
            dropped += 1;
        }
        self.queued -= dropped;
        assert_eq!(at, crate::index(self.length), "every message looked at");
        assert!(self.queued > 0 || self.length == 0, "an empty queue holds no bytes");
        dropped
    }

    /// Queues `action` as [`Orders::push`] does, after selecting unit `unit` alone (0x48):
    /// the original's messages on the selection as it stands
    /// ([`encode::as_original`]).
    pub fn push_on(&mut self, unit: u32, action: &Action, slot: u8) -> Result<u32, Error> {
        self.slot = Some(slot);
        self.tell_selection(slot)?;
        let mut message = [0u8; ACTION_BYTES_MAX as usize + 9];
        let length = encode::encode_on(unit, action, slot, &mut message).map_err(Error::Encode)?;
        let count = self.queue_whole(self.unrepeated(&message[..crate::index(length)]))?;
        assert!(count >= 1, "the order, after its selection unless that stands");
        Ok(count)
    }

    /// Queues whole encoded messages, at most three (a selection, then an action's
    /// selection and order); how many.
    fn queue_whole(&mut self, messages: &[u8]) -> Result<u32, Error> {
        let length = u32::try_from(messages.len()).expect("a few messages");
        if self.length + length > QUEUE_BYTES {
            return Err(Error::Full);
        }
        let at = crate::index(self.length);
        self.bytes[at..at + messages.len()].copy_from_slice(messages);
        self.place_click(at, messages.len());
        self.length += length;
        let mut rest = messages;
        let mut count = 0u32;
        for _ in 0..3 {
            if rest.is_empty() {
                break;
            }
            rest = original_game::next(rest).expect("the encoder writes whole messages").1;
            count += 1;
        }
        assert!(rest.is_empty(), "at most three messages an action");
        self.follow_selections(messages);
        self.queued += count;
        assert!(self.length <= QUEUE_BYTES, "within the queue");
        Ok(count)
    }

    /// A member of a move: listed (afresh on the first), and on the last the move's messages
    /// queued ([`encode::group_move`]).
    fn push_member(
        &mut self,
        unit: u32,
        point: (u32, u32, u32),
        settings: u16,
        slot: u8,
    ) -> Result<u32, Error> {
        use game::group_move::{FIRST, FORMATION, LAST};
        if settings & u16::from(FIRST) != 0 {
            self.member_count = 0;
        }
        let count = usize::from(self.member_count);
        if count < MEMBERS_MAX && !self.members[..count].contains(&unit) {
            self.members[count] = unit;
            self.member_count += 1;
        }
        if settings & u16::from(LAST) == 0 {
            return Ok(0);
        }
        let formation = u8::try_from(settings & u16::from(FORMATION)).expect("three bits");
        let changed = (formation != self.formation).then_some(formation);
        let mut message = [0u8; encode::GROUP_MOVE_BYTES_MAX as usize];
        let members = &self.members[..usize::from(self.member_count)];
        let (length, count) =
            encode::group_move(members, point, (settings, changed), slot, &mut message)
                .map_err(Error::Encode)?;
        assert!(count >= 2, "a selection and the move");
        let queued = self.queue_on_members(&message[..crate::index(length)], count)?;
        self.member_count = 0;
        self.formation = formation;
        assert!(self.length <= QUEUE_BYTES, "within the queue");
        Ok(queued)
    }

    /// A member of another order on the selection (`Action::Member`): listed, and on the last
    /// the selection and the order queued ([`encode::selection_order`]).
    fn push_order_member(
        &mut self,
        (order, unit, a, b): (u8, u32, u32, u32),
        marks: u8,
        slot: u8,
    ) -> Result<u32, Error> {
        use game::group_move::{FIRST, LAST};
        let unmapped = Error::Encode(encode::Error::Unmapped);
        let member = Action::Member { order, unit, a, b, marks };
        let plain = encode::member_plain(&member).ok_or(unmapped)?;
        if marks & FIRST != 0 {
            self.member_count = 0;
        }
        let count = usize::from(self.member_count);
        if count < MEMBERS_MAX && !self.members[..count].contains(&unit) {
            self.members[count] = unit;
            self.member_count += 1;
        }
        if marks & LAST == 0 {
            return Ok(0);
        }
        let mut message = [0u8; encode::GROUP_MOVE_BYTES_MAX as usize];
        let members = &self.members[..usize::from(self.member_count)];
        let (length, count) =
            encode::selection_order(members, &plain, slot, &mut message).map_err(Error::Encode)?;
        let queued = self.queue_on_members(&message[..crate::index(length)], count)?;
        self.member_count = 0;
        Ok(queued)
    }

    /// A member of a wall order (`Action::BuildWall`): listed, and on the last the selection
    /// and the wall (0x59) queued ([`encode::selection_order`]), as the original's client sends
    /// it after the person's second click.
    fn push_wall_member(
        &mut self,
        action: &Action,
        (unit, marks): (u32, u8),
        slot: u8,
    ) -> Result<u32, Error> {
        use game::group_move::{FIRST, LAST};
        if marks & FIRST != 0 {
            self.member_count = 0;
        }
        let count = usize::from(self.member_count);
        if count < MEMBERS_MAX && !self.members[..count].contains(&unit) {
            self.members[count] = unit;
            self.member_count += 1;
        }
        if marks & LAST == 0 {
            return Ok(0);
        }
        let mut message = [0u8; encode::GROUP_MOVE_BYTES_MAX as usize];
        let members = &self.members[..usize::from(self.member_count)];
        let (length, count) =
            encode::selection_order(members, action, slot, &mut message).map_err(Error::Encode)?;
        assert!(matches!(action, Action::BuildWall { .. }), "a wall's member");
        let queued = self.queue_on_members(&message[..crate::index(length)], count)?;
        self.member_count = 0;
        Ok(queued)
    }

    /// Queues `count` messages of a move's or another order's members, led by the members'
    /// packed selection (0x4e, and 0x4f past 63): without it when the members are those of the
    /// last packed selection queued and no other selection message was queued since, as the
    /// original's client sends a selection only when it changes (`game/parity/neoee-6.log`: one
    /// 0x4e, then four moves alone).
    fn queue_on_members(&mut self, messages: &[u8], count: u32) -> Result<u32, Error> {
        let listed = usize::from(self.member_count);
        let told = &self.told[..usize::from(self.told_count)];
        let same = self.told_known
            && told.len() == listed
            && self.members[..listed].iter().all(|m| told.contains(m));
        let (mut rest, mut count) = (messages, count);
        if same {
            for _ in 0..2 {
                let (message, after) = original_game::next(rest).expect("whole messages");
                if !matches!(message[1], 0x4e | 0x4f) || after.is_empty() {
                    break;
                }
                (rest, count) = (after, count - 1);
            }
        }
        let queued = self.append(rest, count)?;
        let (members, told) = (self.members, &mut self.told);
        told[..listed].copy_from_slice(&members[..listed]);
        (self.told_count, self.told_known) = (self.member_count, true);
        assert!(queued >= 1, "the order at least");
        assert!(!same || rest.len() < messages.len() || messages[1] != 0x4e, "sent once");
        Ok(queued)
    }

    /// Puts the last click's point into the orders among the `length` bytes queued at `at`.
    fn place_click(&mut self, at: usize, length: usize) {
        assert!(at + length <= QUEUE_BYTES as usize, "within the queue");
        assert!(length > 0, "a message at least");
        if let Some(click) = self.clicked {
            encode::place_click(&mut self.bytes[at..at + length], click);
        }
    }

    /// Appends whole messages to the queue as they are.
    fn append(&mut self, messages: &[u8], count: u32) -> Result<u32, Error> {
        let length = u32::try_from(messages.len()).expect("a bounded buffer");
        if self.length + length > QUEUE_BYTES {
            return Err(Error::Full);
        }
        let at = crate::index(self.length);
        self.bytes[at..at + messages.len()].copy_from_slice(messages);
        self.place_click(at, messages.len());
        self.length += length;
        self.queued += count;
        assert!(self.length <= QUEUE_BYTES, "within the queue");
        assert!(count >= 1, "a message at least");
        Ok(count)
    }

    /// The sender's world player, whose units' ids carry it in their top byte: a `Select` of
    /// another's unit is a look, which the original's interface sends at once as 0x48.
    pub fn set_player(&mut self, player: u8) {
        self.player = Some(player);
        assert_eq!(self.player, Some(player), "kept");
    }

    /// `unit` joins the person's selection, or, another player's, is looked at: a look goes at
    /// once as select unit (0x48), whose `Execute` empties the sender's selection first.
    fn select(&mut self, unit: u32, slot: u8) -> Result<u32, Error> {
        let look = self.player.is_some_and(|player| unit.to_be_bytes()[0] != player);
        if !look {
            let count = usize::from(self.wanted_count);
            if count < MEMBERS_MAX && !self.wanted[..count].contains(&unit) {
                self.wanted[count] = unit;
                self.wanted_count += 1;
            }
            self.changed = true;
            return Ok(0);
        }
        let mut message = [0u8; 9];
        let length = encode::selection_change(0x48, Some(unit), slot, &mut message)
            .map_err(Error::Encode)?;
        let queued = self.append(&message[..crate::index(length)], 1)?;
        (self.wanted_count, self.told_count, self.told_known, self.changed) = (0, 0, true, false);
        (self.gesture, self.carried_count) = (None, 0);
        assert_eq!(queued, 1, "one message");
        Ok(queued)
    }

    /// `unit` leaves the person's selection (none for the look's end, which sends nothing).
    fn unselect(&mut self, unit: u32) {
        let count = usize::from(self.wanted_count);
        let Some(at) = self.wanted[..count].iter().position(|u| *u == unit) else { return };
        self.wanted.copy_within(at + 1..count, at);
        self.wanted_count -= 1;
        self.changed = true;
        assert!(!self.wanted[..count - 1].contains(&unit), "out of it");
    }

    /// Sends the selection's changes since it was last told, as the original's interface sends
    /// them (`EEAMouseClick::SelectAtMouse` 00403c1e, `QueueSelectUnitsMessage_0040337d`):
    /// nothing left, unselect all (0x4b); one unit added, always add (0x76); one taken out, add
    /// unit (0x49, which takes a selected unit out); one alone, select unit (0x48); else the
    /// box's select units (0x4e, 0x4f past 63). How many messages went in.
    fn tell_selection(&mut self, slot: u8) -> Result<u32, Error> {
        if !self.changed {
            return Ok(0);
        }
        self.changed = false;
        if let Some(gesture) = self.gesture.take() {
            return self.tell_gesture(gesture, slot);
        }
        let wanted = &self.wanted[..usize::from(self.wanted_count)];
        let told = &self.told[..usize::from(self.told_count)];
        if self.told_known && wanted == told {
            return Ok(0);
        }
        let mut message = [0u8; encode::GROUP_MOVE_BYTES_MAX as usize];
        let known = self.told_known;
        // One unit added to a selection: Shift and a click; to nothing, a plain click (0x48).
        let added = known
            && !told.is_empty()
            && wanted.len() == told.len() + 1
            && wanted[..told.len()] == *told;
        let removed = known
            && told.len() == wanted.len() + 1
            && told.iter().filter(|u| !wanted.contains(u)).count() == 1
            && wanted.iter().all(|u| told.contains(u));
        let change = |kind, unit, out: &mut [u8]| {
            encode::selection_change(kind, unit, slot, out).map(|length| (length, 1))
        };
        let (length, count) = if wanted.is_empty() {
            change(0x4b, None, &mut message)
        } else if added {
            change(0x76, wanted.last().copied(), &mut message)
        } else if removed {
            let gone = told.iter().copied().find(|u| !wanted.contains(u));
            change(0x49, gone, &mut message)
        } else if wanted.len() == 1 {
            change(0x48, Some(wanted[0]), &mut message)
        } else {
            encode::packed(wanted, slot, &mut message)
        }
        .map_err(Error::Encode)?;
        let queued = self.append(&message[..crate::index(length)], count)?;
        let (wanted, told) = (self.wanted, &mut self.told);
        told[..usize::from(self.wanted_count)]
            .copy_from_slice(&wanted[..usize::from(self.wanted_count)]);
        (self.told_count, self.told_known) = (self.wanted_count, true);
        assert!(queued >= 1, "a change sends a message");
        Ok(queued)
    }

    /// Keeps the person's gesture (`Action::Gesture`): a box's units gather, one per action.
    fn note_gesture(&mut self, message: u8, value: u32) {
        let boxed = matches!(message, 0x4e..=0x50);
        if self.gesture.is_none_or(|(kind, _)| kind != message) || !boxed {
            self.carried_count = 0;
        }
        self.gesture = Some((message, value));
        let count = usize::from(self.carried_count);
        if boxed && value != u32::MAX && count < MEMBERS_MAX {
            self.carried[count] = value;
            self.carried_count += 1;
        }
        self.changed = true;
        assert!(self.gesture.is_some(), "kept");
    }

    /// The selection's change as the person's gesture `(message, value)` sends it, the
    /// original's own message; afterwards the host holds the person's selection.
    fn tell_gesture(&mut self, (message, value): (u8, u32), slot: u8) -> Result<u32, Error> {
        let mut out = [0u8; encode::GROUP_MOVE_BYTES_MAX as usize];
        let owner = self.player.unwrap_or_else(|| self.wanted[0].to_be_bytes()[0]);
        let length = match message {
            0x4e..=0x50 => {
                let carried = &self.carried[..usize::from(self.carried_count)];
                encode::box_selection(message, owner, carried, slot, &mut out)
            }
            0x4b => encode::selection_change(message, None, slot, &mut out),
            _ => encode::selection_change(message, Some(value), slot, &mut out),
        }
        .map_err(Error::Encode)?;
        let queued = self.append(&out[..crate::index(length)], 1)?;
        let (wanted, told) = (self.wanted, &mut self.told);
        told[..usize::from(self.wanted_count)]
            .copy_from_slice(&wanted[..usize::from(self.wanted_count)]);
        (self.told_count, self.told_known, self.carried_count) = (self.wanted_count, true, 0);
        assert_eq!(queued, 1, "one message");
        Ok(queued)
    }

    /// Follows the selection messages among `messages`, queued for another order: a select unit
    /// (0x48) leaves that unit alone selected on the host; another, the host's selection is
    /// no longer known.
    fn follow_selections(&mut self, messages: &[u8]) {
        let mut rest = messages;
        for _ in 0..3 {
            let Ok((message, after)) = original_game::next(rest) else { return };
            if message[1] == 0x48 && message.len() >= 9 {
                let unit = u32::from_le_bytes([message[5], message[6], message[7], message[8]]);
                (self.told[0], self.told_count, self.told_known) = (unit, 1, true);
            } else if SELECTION_MESSAGES.contains(&message[1]) {
                self.told_known = false;
            }
            if after.is_empty() {
                return;
            }
            rest = after;
        }
    }

    /// The host is lost and this peer elects another: the selection is empty and the stamp 0
    /// again on every peer (`EEAServerMigration::Execute` 0040529a through 004b0fe7,
    /// `original_feed::Feed::migrated`), and what still waited for the old host is dropped, as
    /// the original's client had sent it there. The formation stays: emptying a selection
    /// (005f6dfc) leaves it.
    ///
    /// **[port]** The original raises its stamp no more after an election (`+0xf5`, 004b0aa3)
    /// and its selections go with the 0 they were made with; the port goes on counting, which
    /// every receiver takes, since it keeps whatever stamp a selection carries (004b18c5).
    pub fn migrated(&mut self) {
        *self = Orders {
            formation: self.formation,
            player: self.player,
            slot: self.slot,
            ..Orders::default()
        };
        assert_eq!((self.stamp, self.waiting()), (0, 0), "started again");
        assert!(self.told_known && self.told_count == 0, "an empty selection, known");
    }

    /// Writes the selection stamp into `message`, a game message of this sender's that does not
    /// go through the queue (chat, a civilization request or answer, the host's timer): every
    /// game message the original sends carries it (`EEClient::HandleUserInput` 004b0aa3), and
    /// a receiver runs one only when it agrees with the sender's last selection
    /// (`ExecuteSelectionMessage_004b1a29`).
    pub fn stamp(&self, message: &mut [u8]) {
        if message.len() < 5 {
            return;
        }
        assert!(!SELECTION_MESSAGES.contains(&message[1]), "a selection goes through the queue");
        message[4] = self.stamp;
        assert_eq!(message[4], self.stamp, "stamped");
    }

    /// Sends what the rate limit lets through at `now_ms`, oldest first, through `send`, while
    /// at most `most` of them. Returns how many went.
    pub fn flush(
        &mut self,
        limiter: &mut Limiter,
        now_ms: u64,
        most: u32,
        send: &mut dyn FnMut(&[u8]),
    ) -> u32 {
        // The frame's orders are queued: its click names no later one; a selection changed
        // with no order after it goes now, as the original's interface sends it at once.
        self.clicked = None;
        if let Some(slot) = self.slot {
            let _ = self.tell_selection(slot);
        }
        let mut sent = 0u32;
        for _ in 0..self.queued {
            if sent >= most || !limiter.admit(now_ms) {
                break;
            }
            let queue = &self.bytes[..crate::index(self.length)];
            let (message, _) = original_game::next(queue).expect("whole messages queued");
            let size = message.len();
            assert!(size >= 5, "a game message's header");
            // The stamp as the sender's client writes it once the rate limit lets the message
            // through (`EEClient::HandleUserInput` 004b0aa3): a selection raises it.
            if SELECTION_MESSAGES.contains(&self.bytes[1]) {
                self.stamp = self.stamp.wrapping_add(1);
            }
            self.bytes[4] = self.stamp;
            if let Some(player) = self.player {
                name_player(&mut self.bytes[..size], player);
            }
            send(&self.bytes[..size]);
            self.bytes.copy_within(size..crate::index(self.length), 0);
            self.length -= u32::try_from(size).expect("a message");
            self.queued -= 1;
            sent += 1;
        }
        assert!(self.queued > 0 || self.length == 0, "an empty queue holds no bytes");
        assert!(sent <= ORDERS_MAX * 2, "bounded");
        sent
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// The window: a first message opens it, ten more pass within 1000 ms, the twelfth is
    /// refused, and one at 1001 ms opens the next (`< 0x3e9`).
    #[test]
    fn the_rate_limit_is_the_originals() {
        let mut limiter = Limiter::default();
        assert!(limiter.admit(5000), "the first opens a window");
        for at in 0..10 {
            assert!(limiter.admit(5000 + at * 100), "message {at} after the first");
        }
        assert!(!limiter.admit(6000), "the eleventh after the first, at 1000 ms");
        assert!(limiter.admit(6001), "1001 ms opens a new window");
        assert!(limiter.admit(6001), "and counts from it");
    }

    /// The panel's click goes as the original's client sends it: the point under the cursor
    /// itself in the rally's message, which a peer reads back as the click and the order; a later
    /// frame's rally on the same tile keeps its centre.
    #[test]
    fn a_click_keeps_its_exact_point() {
        use crate::original_orders::{NO_ACTIONS, Selections};
        let mut orders = Orders::default();
        let mut limiter = Limiter::default();
        let mut selections = Selections::default();
        let click = Action::ClickPoint { x: 12.25f32.to_bits(), y: 30.75f32.to_bits() };
        let rally = Action::SetRally { building: 5, tile: (12, 30), target: u32::MAX };
        let mut read = |orders: &mut Orders| {
            let mut got = Vec::new();
            orders.flush(&mut limiter, 0, u32::MAX, &mut |message| {
                let mut out = NO_ACTIONS;
                let count = selections.apply(1, message, &mut out).unwrap();
                got.extend_from_slice(&out[..count as usize]);
            });
            got
        };
        assert_eq!(orders.push(&Action::Select { unit: 5 }, 1), Ok(0), "the building selected");
        assert_eq!(orders.push(&click, 1), Ok(0), "no message of its own");
        assert_eq!(orders.push(&rally, 1), Ok(2), "the selection, then the rally");
        assert_eq!(read(&mut orders), [Action::Select { unit: 5 }, click, rally]);
        assert_eq!(orders.push(&rally, 1), Ok(1));
        assert_eq!(read(&mut orders), [rally], "the centre");
    }

    /// An attack is a selection and the order; a resignation one message. They leave in order,
    /// as whole messages from the client's slot, and what the limit holds back waits.
    #[test]
    fn orders_leave_whole_in_order_within_the_limit() {
        let mut orders = Orders::default();
        assert_eq!(
            orders.push(&Action::Attack { unit: 0x0200_0007, target: 0x0100_0003 }, 1),
            Ok(2)
        );
        assert_eq!(orders.push(&Action::Concede, 1), Ok(1));
        let mut limiter = Limiter::default();
        for _ in 0..10 {
            assert!(limiter.admit(0));
        }
        let mut sent: Vec<Vec<u8>> = Vec::new();
        let count = orders.flush(&mut limiter, 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
        assert_eq!(count, 1, "one more fits the window");
        assert_eq!(sent[0][1], 0x48, "the selection first");
        assert_eq!(orders.waiting(), 2);
        let count = orders.flush(&mut limiter, 2000, u32::MAX, &mut |m| sent.push(m.to_vec()));
        assert_eq!(count, 2);
        let kinds: Vec<u8> = sent.iter().map(|m| m[1]).collect();
        assert_eq!(kinds[0], 0x48);
        assert!(sent.iter().all(|m| m[3] == 1), "from the client's slot");
        assert!(sent.iter().all(|m| original_game::next(m).unwrap().1.is_empty()), "whole");
        assert_eq!(orders.waiting(), 0);
    }

    /// Sends a move of `units` in formation `formation` through `orders` and returns the
    /// messages it queued.
    fn sent_move(orders: &mut Orders, units: &[u32], settings: u16) -> Vec<Vec<u8>> {
        use game::group_move::{FIRST, LAST};
        let (x, y, yaw) = (12.5f32.to_bits(), 30.5f32.to_bits(), 0.25f32.to_bits());
        let last = units.len() - 1;
        for (at, &unit) in units.iter().enumerate() {
            let mut member = settings;
            if at == 0 {
                member |= u16::from(FIRST);
            }
            if at == last {
                member |= u16::from(LAST);
            }
            let count = orders.push(&Action::GroupMove { unit, x, y, yaw, settings: member }, 1);
            assert_eq!(count.unwrap() == 0, at < last, "only the last queues messages");
        }
        let mut sent: Vec<Vec<u8>> = Vec::new();
        let mut limiter = Limiter::default();
        orders.flush(&mut limiter, 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
        assert_eq!(orders.waiting(), 0, "all sent");
        sent
    }

    /// A move on several units goes as the original's client sends one: the selection's packed
    /// ids (0x4e) and the move (0x4d, no-engage 1), and the host's decoding gives back one
    /// `GroupMove` per unit, first and last marked, the formation from the selection. A changed
    /// formation goes first as 0x78, once; a move back to the short line sends 0x78 again.
    #[test]
    fn a_move_goes_as_one_selection_and_one_move() {
        use crate::original_orders::{NO_ACTIONS, Selections};
        use game::group_move::{FIRST, LAST, QUEUED};
        let units = [0x0200_0107, 0x0200_0009, 0x0200_000a];
        let mut orders = Orders::default();
        let sent = sent_move(&mut orders, &units, u16::from(QUEUED));
        let kinds: Vec<u8> = sent.iter().map(|m| m[1]).collect();
        assert_eq!(kinds, [0x4e, 0x4d], "a selection and a move");
        assert_eq!(sent[1][17..21], [1, 0, 1, 0], "no-engage, no facing, shifted, no formation");
        let mut selections = Selections::default();
        let mut decoded = NO_ACTIONS;
        assert_eq!(selections.apply(1, &sent[0], &mut decoded), Ok(3), "three adds");
        assert_eq!(selections.apply(1, &sent[1], &mut decoded), Ok(3));
        // The packed ids come back grouped by their middle bits: 0x0107 after the other two.
        let back: Vec<u32> = decoded[..3]
            .iter()
            .map(|a| match a {
                Action::GroupMove { unit, settings, .. } => {
                    assert_ne!(settings & u16::from(QUEUED), 0, "shifted");
                    *unit
                }
                _ => panic!("a member"),
            })
            .collect();
        assert_eq!(back, [0x0200_0009, 0x0200_000a, 0x0200_0107]);
        assert!(
            matches!(decoded[0], Action::GroupMove { settings, .. } if settings & u16::from(FIRST) != 0)
        );
        assert!(
            matches!(decoded[2], Action::GroupMove { settings, .. } if settings & u16::from(LAST) != 0)
        );
        // A wedge: 0x78 before the move, the host's selection takes it.
        let sent = sent_move(&mut orders, &units, 4);
        let kinds: Vec<u8> = sent.iter().map(|m| m[1]).collect();
        // The same members: their selection is not sent again (neoee-6.log).
        assert_eq!(kinds, [0x78, 0x4d], "the formation changed");
        assert_eq!(sent[0][5..10], [4, 0, 0, 0, 1], "the type, and the 1 the button writes");
        for message in &sent {
            selections.apply(1, message, &mut decoded).unwrap();
        }
        assert!(matches!(decoded[0], Action::GroupMove { settings, .. } if settings & 7 == 4));
        // The host decodes every message sent, so its selection and stamp follow the sender's.
        let mut sent_and_decoded = |orders: &mut Orders, units: &[u32], settings| {
            let sent = sent_move(orders, units, settings);
            for message in &sent {
                selections.apply(1, message, &mut decoded).unwrap();
            }
            sent.iter().map(|m| m[1]).collect::<Vec<u8>>()
        };
        let kinds = sent_and_decoded(&mut orders, &units, 4);
        assert_eq!(kinds, [0x4d], "the same formation and selection are not sent again");
        let kinds = sent_and_decoded(&mut orders, &units[..1], 0);
        assert_eq!(kinds, [0x4e, 0x78, 0x4d], "back to the short line");
        // A move that requires its facing sends byte 18, which the host decodes back.
        let facing = game::group_move::FACING_REQUIRED;
        let sent = sent_move(&mut orders, &units[..1], facing);
        assert_eq!(sent[0][17..21], [1, 1, 0, 0], "no-engage, the facing, no shift or formation");
        for message in &sent {
            selections.apply(1, message, &mut decoded).unwrap();
        }
        assert!(matches!(decoded[0], Action::GroupMove { settings, .. } if settings & facing != 0));
    }

    /// A wall, a gate and the attack-player key name the sender's world player, not its slot.
    #[test]
    fn a_wall_a_gate_and_the_attack_key_name_the_world_player() {
        let (tech, tile, from) = (4062, (12, 30), 0u8);
        let wall = Action::BuildWall {
            unit: 0x0200_0007,
            start: tile,
            end: (15, 30),
            tech,
            marks: game::group_move::FIRST | game::group_move::LAST,
        };
        let gate = Action::BuildGate { tech, tile, orientation: 1 };
        for (action, kind, at) in
            [(wall, 0x59, 25), (gate, 0x86, 21), (Action::AttackPlayers { defend: false }, 0x70, 5)]
        {
            let mut orders = Orders::default();
            orders.set_player(2);
            orders.push(&action, from).unwrap();
            let mut sent = Vec::new();
            orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
            let message = sent.iter().find(|m| m[1] == kind).expect("sent");
            assert_eq!(message[3], from, "from the slot");
            assert_eq!(message[at..at + 4], [2, 0, 0, 0], "for the world player");
        }
    }

    /// After an election (0040529a) every peer's selections are empty and their stamps 0
    /// (004b0fe7): a sender that started again too selects afresh and its order runs; one that
    /// went on from its old selection would have its order dropped (004b1a29). What waited for
    /// the old host goes no more, and the formation, which the selection keeps, is not told
    /// again.
    #[test]
    fn an_election_starts_the_selection_again() {
        use crate::original_orders::{NO_ACTIONS, Selections};
        let units = [0x0200_0009, 0x0200_000a];
        let mut decoded = NO_ACTIONS;
        let mut orders = Orders::default();
        let mut selections = Selections::default();
        for message in &sent_move(&mut orders, &units, 4) {
            selections.apply(1, message, &mut decoded).unwrap();
        }
        selections.start_again();
        let mut old = orders.clone();
        let sent = sent_move(&mut old, &units, 4);
        assert_eq!(sent.len(), 1, "the move alone, on the selection the sender believes held");
        assert_eq!(selections.apply(1, &sent[0], &mut decoded), Ok(0), "dropped");

        orders.push(&Action::Concede, 1).unwrap();
        orders.migrated();
        let sent = sent_move(&mut orders, &units, 4);
        let kinds: Vec<(u8, u8)> = sent.iter().map(|m| (m[1], m[4])).collect();
        assert_eq!(kinds, [(0x4e, 1), (0x4d, 1)], "selected afresh, the stamp from 0");
        assert_eq!(selections.apply(1, &sent[0], &mut decoded), Ok(2), "two adds");
        assert_eq!(selections.apply(1, &sent[1], &mut decoded), Ok(2), "and both move");
    }

    /// An attack on the ground goes as a selection and one 0x9f, and the host's decoding gives
    /// back its members, first and last marked.
    #[test]
    fn an_attack_on_the_ground_goes_as_one_selection_and_one_order() {
        use crate::original_orders::{NO_ACTIONS, Selections};
        use game::group_move::{FIRST, LAST};
        let units = [0x0200_0009u32, 0x0200_000a];
        let mut orders = Orders::default();
        for (at, &unit) in units.iter().enumerate() {
            let marks = if at == 0 { FIRST } else { LAST };
            let member = Action::Member { order: 0x9f, unit, a: 12, b: 30, marks };
            assert_eq!(orders.push(&member, 1), Ok(if at == 0 { 0 } else { 2 }));
        }
        let mut sent: Vec<Vec<u8>> = Vec::new();
        orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
        let kinds: Vec<u8> = sent.iter().map(|m| m[1]).collect();
        assert_eq!(kinds, [0x4e, 0x9f]);
        let mut selections = Selections::default();
        let mut decoded = NO_ACTIONS;
        assert_eq!(selections.apply(1, &sent[0], &mut decoded), Ok(2), "two adds");
        assert_eq!(selections.apply(1, &sent[1], &mut decoded), Ok(3), "a sort, two members");
        assert_eq!(decoded[0], Action::SortSelection { order: 0x9f, target: u32::MAX });
        assert_eq!(
            decoded[1],
            Action::Member { order: 0x9f, unit: units[0], a: 12, b: 30, marks: FIRST }
        );
        assert_eq!(
            decoded[2],
            Action::Member { order: 0x9f, unit: units[1], a: 12, b: 30, marks: LAST }
        );
    }
}

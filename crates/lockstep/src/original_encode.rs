//! The port's actions as the original's game messages, the reverse of
//! [`super::original_orders`] (`notes/network_messages.md` 3).
//!
//! The original orders a selection, so an action on one unit is two messages: select that unit
//! (0x48), then the order. Actions that name their own unit, and the player's own actions
//! (diplomacy, tribute and the stockpile changes the diplomacy form sends, resigning), are one
//! message. Each message is the game header (byte 0
//! left for the cipher key, the type, for everyone, the sender's slot, the unused game byte)
//! and its fields, little-endian. A queued order (`Action::Queue`) is its plain order with the
//! shift flag set.
//!
//! Training and building go as the train-or-research message and the building placement
//! once [`as_original`] has named the class's tech.

use game::command::{Action, Queued};
use game::selection_orders::{PATROL, REPLANT, SMART_FARMERS};

/// The most bytes one action's messages take: a chat line (0x7d: the header, the string's
/// count, the longest line the port carries and two zeros). Of the orders, a selection (9) and
/// a calamity (25); a tribute (26) is one message alone.
pub const ACTION_BYTES_MAX: u32 = 5 + 4 + game::chat::LINE_BYTES_MAX_U32 + 2;
const _: () = assert!(ACTION_BYTES_MAX > 9 + 25, "a chat line is the longest");
/// The for-slot of game messages: everyone.
const EVERYONE: u8 = 0xff;
/// A move's byte 17 (`EEMPathTo` `+0x1c`, the goal's no-engage `+0x30`): a right click sets it
/// unless bit 1 of its key state is held (`IssueRightClickOrder` 00403cf1: `+0x1c = (bit 1 ==
/// 0)`), so a plain move walks past enemies, as the port's player-given location goals do. 0
/// would make the original's members engage on the way, which the port's goals never do.
pub const NO_ENGAGE: u8 = 1;
/// The most bytes [`group_move`] writes: the packed selections (0x4e, then 0x4f, each at
/// most 6 + 255), a change of formation (10) and the move (21).
pub const GROUP_MOVE_BYTES_MAX: u32 = SELECTIONS_MAX * (6 + 255) + 10 + 21;
/// The most packed selections a full selection takes: one and its additions.
const SELECTIONS_MAX: u32 = 20;
/// The ids one packed selection carries.
const PACKED_IDS: usize = super::original_selection::PACKED_IDS_MAX as usize;

const _: () = assert!(
    game::group_move::MEMBERS_MAX <= SELECTIONS_MAX as usize * PACKED_IDS,
    "a move's members fit a selection and its additions"
);
/// The original's stance values for "at war" and "not at war" (`notes/players.md`): the
/// diplomacy form sends its allied box's state as `allied == 0`, a `bool` widened to a word
/// (`EEMSetDiplomaticStance::EEMSetDiplomaticStance` 005c5ee9, called at 005c5c11), and
/// `EEWorld::SetDiplomaticStance` (0052d5d7) reads 0 as peace and anything else as war.
pub const STANCE_WAR: u32 = 1;
pub const STANCE_PEACE: u32 = 0;
/// The tribute message's field offset for each port resource type (2 food, 3 wood, 4 stone,
/// 5 gold, 6 iron): the message holds food, gold, iron, stone and wood at 5, 9, 13, 17, 21.
const TRIBUTE_OFFSETS: [u8; 5] = [5, 21, 17, 9, 13];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The output buffer is too small.
    Truncated,
    /// An action the original's messages cannot carry yet.
    Unmapped,
    /// A field out of the message's range (a resource type, a player slot).
    Range,
}

/// One message being built: up to 29 bytes (a wall), the header first.
struct Message {
    bytes: [u8; 29],
    length: u8,
}

impl Message {
    fn new(kind: u8, from_slot: u8) -> Message {
        let mut message = Message { bytes: [0; 29], length: 5 };
        message.bytes[1..4].copy_from_slice(&[kind, EVERYONE, from_slot]);
        assert_eq!(message.bytes[1], kind, "the type in byte 1");
        assert!((0x41..=0xaa).contains(&kind), "a game message type");
        message
    }

    fn word(mut self, value: u32) -> Message {
        let at = usize::from(self.length);
        assert!(at + 4 <= self.bytes.len(), "within the longest message");
        self.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        self.length += 4;
        assert_eq!(usize::from(self.length), at + 4, "four bytes further");
        assert!(usize::from(self.length) <= self.bytes.len(), "bounded");
        self
    }

    fn byte(mut self, value: u8) -> Message {
        let at = usize::from(self.length);
        assert!(at < self.bytes.len(), "within the longest message");
        self.bytes[at] = value;
        self.length += 1;
        assert_eq!(usize::from(self.length), at + 1, "one byte further");
        assert!(usize::from(self.length) <= self.bytes.len(), "bounded");
        self
    }

    /// A tile as the point at its centre, two `f32`.
    fn point(self, tile: (u16, u16)) -> Message {
        let x = f32::from(tile.0) + 0.5;
        let y = f32::from(tile.1) + 0.5;
        assert!(usize::from(self.length) + 8 <= self.bytes.len(), "room for both coordinates");
        assert!(x > f32::from(tile.0), "the centre, past the corner");
        assert!(y < f32::from(tile.1) + 1.0, "inside the tile");
        self.word(x.to_bits()).word(y.to_bits())
    }

    fn signed(self, value: i32) -> Message {
        let bits = u32::from_le_bytes(value.to_le_bytes());
        assert_eq!(i32::from_le_bytes(bits.to_le_bytes()), value, "the same bits");
        assert!(usize::from(self.length) + 4 <= self.bytes.len(), "room for a word");
        self.word(bits)
    }
}

/// Appends `message` to `out` at `at`, returning the new end.
fn append(out: &mut [u8], at: u32, message: &Message) -> Result<u32, Error> {
    let end = at + u32::from(message.length);
    if crate::index(end) > out.len() {
        return Err(Error::Truncated);
    }
    out[crate::index(at)..crate::index(end)]
        .copy_from_slice(&message.bytes[..usize::from(message.length)]);
    let size = super::original_game::size(&out[crate::index(at)..]).ok();
    assert_eq!(size, Some(u32::from(message.length)), "the size the original's table gives");
    assert!(end > at, "a message is written");
    assert_eq!(out[crate::index(at) + 1], message.bytes[1], "its type copied");
    Ok(end)
}

/// The order message for an action on one unit, already selected; none when it is not one. A
/// queued order is its plain order's message with the shift flag set to 1: byte 9 of an
/// attack, gather or repair, byte 19 of a move (`EEMAttackUnit::ExportMessage` 004b3b08 and its
/// kin). A queued attack on the ground has no message: the original's 0x9f carries no flag.
fn order(action: &Action, from_slot: u8) -> Option<Message> {
    let m = |kind| Message::new(kind, from_slot);
    let (plain, queued) = action.queued().unwrap_or((*action, false));
    let shift = u8::from(queued);
    let message = match plain {
        Action::Attack { target, .. } => m(0x4c).word(target).byte(shift),
        // The building named, the tech and five (`EEMResearchTechnology::ExportMessage`
        // 004bbfd7: `+0x10`, `+0x14`, `+0x18`); `Execute` starts it at the selected buildings
        // like the named one, so the building is selected first.
        Action::Research { building, tech } => m(0x52).word(building).signed(tech).byte(0),
        Action::Produce { named, tech, five } => {
            m(0x52).word(named).signed(tech).byte(u8::from(five))
        }
        // The same for dropping an item (`EEMRemoveTechnology::Execute` 004bbbb1: the current
        // flag at 13, five at 14), which every selected building of the kind would run.
        Action::Dequeue { building, tech } => m(0x53).word(building).signed(tech).byte(0).byte(0),
        Action::Unproduce { named, tech, five } => {
            m(0x53).word(named).signed(tech).byte(0).byte(u8::from(five))
        }
        Action::Move { goal, .. } | Action::MoveAt { goal, .. } => {
            m(0x4d).word(0).point(goal).byte(NO_ENGAGE).byte(0).byte(shift).byte(0)
        }
        Action::Gather { target, .. } => m(0x51).word(target).byte(shift),
        Action::Construct { target, .. } => m(0x57).word(target).byte(shift),
        Action::Stop { .. } => m(0x8a),
        Action::Explore { .. } => m(0x79),
        // On the unit selected alone, mode 1 (every member) deletes it, as mode 0 would.
        Action::Delete { .. } => m(0x5c).byte(1),
        Action::SetBehavior { stance, .. } => m(0x9e).word(u32::from(stance)),
        Action::Garrison { unit, container } => m(0x7b).word(container).word(unit).byte(0),
        Action::Unload { transport, x, y } => {
            m(0x68).word(transport).word(u32::from(x)).word(u32::from(y))
        }
        Action::Lock { locked, .. } => m(0x8c).byte(u8::from(locked)),
        Action::Heal { target, .. } => m(0x92).word(target),
        Action::Disband { .. } => m(0xa4),
        Action::SelfDestruct { .. } => m(0xa5),
        Action::AirportCommand { command, tile, target, append, .. } => {
            let message = m(0x80).point(tile).word(u32::from(command));
            message.word(target.unwrap_or(u32::MAX)).byte(u8::from(append))
        }
        Action::ClearAirport { .. } => m(0x87),
        Action::IncrementRallyTimer { queue, .. } => m(0x8e).byte(queue),
        // A patrol point and an attack on the ground: the point as two `f32`
        // (`EEMAddPatrolPoint::ExportMessage` 004b3140, `EEMAttackGround::ExportMessage`
        // 004b3759). Only the plain attack on the ground: its message has no shift flag.
        Action::Patrol { x, y, .. } => m(0x72).point((x, y)),
        Action::AttackGround { tile, .. } if !queued => m(0x9f).point(tile),
        Action::ReturnToBase { airport, .. } => m(0x90).word(airport).byte(shift),
        // The flag is never read (`EEMSmartFarmers::Execute` 004be8b4).
        Action::SmartFarmers { granary, .. } => m(0x8f).word(granary).byte(0),
        // The building's id at 5 (`EEMDropoffResource::ExportMessage` 004b59a1), no flag.
        Action::DropOff { building, .. } => m(0x61).word(building),
        // A wall (`EEMBuildWall::ExportMessage` 004b4340): the two ends, each a tile's centre
        // (which the builder truncates back to the tile), the tech and the player it is for,
        // the sender's own (`QueueBuildWallMessage_00401934` names the local player).
        Action::BuildWall { start, end, tech, .. } => {
            m(0x59).point(start).point(end).signed(tech).word(u32::from(from_slot))
        }
        _ => return None,
    };
    assert!(message.length >= 5, "a header at least");
    assert_eq!(message.bytes[3], from_slot, "from the sender");
    assert!((0x4c..=0xa5).contains(&message.bytes[1]), "an order's type");
    assert!(!matches!(action, Action::Lock { .. }) || message.length == 6, "a lock's six bytes");
    assert!(!matches!(action, Action::Load { .. }), "a load names its passenger in one message");
    assert!(!queued || message.bytes[1] != 0x4d || message.bytes[19] == 1, "a move's flag");
    Some(message)
}

/// The unit an order on the selection applies to.
pub fn ordered_unit(action: &Action) -> Option<u32> {
    let (plain, queued) = action.queued().unwrap_or((*action, false));
    if queued && matches!(plain, Action::AttackGround { .. }) {
        return None;
    }
    let unit = match plain {
        Action::Attack { unit, .. }
        | Action::Move { unit, .. }
        | Action::MoveAt { unit, .. }
        | Action::Gather { unit, .. }
        | Action::Construct { unit, .. }
        | Action::Stop { unit }
        | Action::Explore { unit }
        | Action::Delete { unit }
        | Action::SetBehavior { unit, .. }
        | Action::Garrison { unit, .. }
        | Action::Lock { unit, .. }
        | Action::Heal { unit, .. }
        | Action::Disband { unit }
        | Action::SelfDestruct { unit }
        | Action::AirportCommand { airport: unit, .. }
        | Action::ClearAirport { airport: unit }
        | Action::IncrementRallyTimer { airport: unit, .. }
        | Action::ReturnToBase { unit, .. }
        | Action::SmartFarmers { unit, .. }
        | Action::DropOff { unit, .. }
        | Action::Patrol { unit, .. }
        | Action::AttackGround { unit, .. }
        | Action::Unload { transport: unit, .. }
        | Action::Research { building: unit, .. }
        | Action::Produce { named: unit, .. }
        | Action::Dequeue { building: unit, .. }
        | Action::Unproduce { named: unit, .. } => unit,
        _ => return None,
    };
    assert!(order(action, 0).is_some(), "an order for every ordered unit");
    assert!(!matches!(action, Action::Resign | Action::Concede), "resigning orders no unit");
    assert!(
        !queued
            || matches!(
                plain,
                Action::Attack { .. }
                    | Action::Move { .. }
                    | Action::Gather { .. }
                    | Action::Construct { .. }
                    | Action::ReturnToBase { .. }
            ),
        "a queued order the original flags"
    );
    Some(unit)
}

/// A chat line as the original's in-game chat (`EEMInGameChat`, 0x7d): the header and the
/// line as a string (`crate::original_messages::encode_text`). A line holding a zero byte,
/// which the string would cut, is not sent.
fn chat(line: &game::chat::Line, from_slot: u8, out: &mut [u8]) -> Result<u32, Error> {
    use crate::original_messages as messages;
    let fields = messages::Fields::new(0x7d, from_slot, &[]).map_err(|_| Error::Range)?;
    let length = messages::encode_text(&fields, &[], line.bytes(), out).map_err(|e| match e {
        messages::Error::Truncated => Error::Truncated,
        _ => Error::Range,
    })?;
    assert!(length <= ACTION_BYTES_MAX, "within the longest");
    assert_eq!(out[1], 0x7d, "an in-game chat");
    Ok(length)
}

/// The message for an action that names its own unit, or the player's own action.
fn single(action: &Action, from_slot: u8) -> Result<Option<Message>, Error> {
    let m = |kind| Message::new(kind, from_slot);
    let message = match *action {
        // The unit clicked on at 13 (`+0x18`), the building at 17.
        Action::SetRally { building, tile, target } => {
            m(0x66).point(tile).word(target).word(building).byte(0)
        }
        // The rally's append byte (21, `+0x20`).
        Action::Queue { unit, order: Queued::Rally { tile, target } } => {
            m(0x66).point(tile).word(target).word(unit).byte(1)
        }
        // The current flag at 13 (`+0x18`); `Execute` reads no tech then, so none is named.
        Action::CancelProduction { building } => m(0x53).word(building).signed(-1).byte(1).byte(0),
        // The tile as two whole words (`EEMSendFlare::ExportMessage` 004bd5e3).
        Action::Flare { tile } => m(0x9c).word(u32::from(tile.0)).word(u32::from(tile.1)),
        // The speed's `f32` at 5 (`FUN_0064a631` keeps it; nine bytes in all).
        Action::GameSpeed { speed } => m(0x5f).word(speed),
        Action::ReportStatistics { clicks, selections } => m(0xa6).word(clicks).word(selections),
        // The sender's clock at 5 (`EEMEnterShiftMode` 0064a5e0, `EEMExitShiftMode` 00547e5a).
        Action::ShiftMode { on, clock } => m(if on { 0x88 } else { 0x89 }).word(clock),
        // On the sender's selection as it stands, mode 0 (`EEMKillUnit` 0064a68b).
        Action::DeleteLeader => m(0x5c).byte(0),
        // On the selection as it stands too: the point, the tech and Shift
        // (`EEMBuildUnit::ExportMessage` 004b40ea: `+0x10` eight bytes, `+0x18`, `+0x1c`).
        Action::PlaceBuilding { x, y, tech, shift } => {
            m(0x56).word(x).word(y).signed(tech).byte(u8::from(shift))
        }
        Action::Improve { unit, stat } => m(0x77).word(unit).word(u32::from(stat)),
        Action::Unimprove { unit, stat } => m(0x8b).word(unit).word(u32::from(stat)),
        Action::Cast { unit, tech, tile } => m(0x75)
            .word(unit)
            .word(u32::MAX)
            .word(u32::from(tile.0))
            .word(u32::from(tile.1))
            .signed(tech),
        // With a target too, the tile is what `CanCast` (004a8952) is asked about: (0, 0) is
        // off every map, and the original refuses the cast.
        Action::CastOn { unit, tech, target, tile } => m(0x75)
            .word(unit)
            .word(target)
            .word(u32::from(tile.0))
            .word(u32::from(tile.1))
            .signed(tech),
        Action::SetStance { other, war } => {
            m(0x99).word(u32::from(other)).word(if war { STANCE_WAR } else { STANCE_PEACE })
        }
        Action::Tribute { to, resource, amount } => tribute(from_slot, to, resource, amount)?,
        // The amount, the player, the resource and whether it adds (`EEMAddRemoveResources`,
        // 005c5e25: `+0x10`, `+0x14`, `+0x18`, `+0x1c`; export 004b3214).
        Action::AddRemoveResources { player, resource, amount, add } => m(0x9b)
            .word(amount)
            .word(u32::from(player))
            .word(u32::from(resource))
            .byte(u8::from(add)),
        Action::Load { unit, transport } => m(0x67).word(transport).word(unit).byte(0),
        Action::Replant { granary } => m(0x81).word(granary),
        Action::Scramble { unit, tile } => {
            m(0xa0).word(u32::from(tile.0)).word(u32::from(tile.1)).word(unit)
        }
        // The point, the tech, the orientation and the player the gate is for
        // (`EEMBuildGate::ExportMessage` 004b3c3a: `+0x10` eight bytes, `+0x18`, `+0x1c`,
        // `+0x20`), the sender's own.
        Action::BuildGate { tech, tile, orientation } => {
            m(0x86).point(tile).signed(tech).word(u32::from(orientation)).word(u32::from(from_slot))
        }
        // The holder, the passenger and a byte the icon bar sets to 0 (00644b02).
        Action::UnloadPassenger { transport, unit } => m(0x95).word(transport).word(unit).byte(0),
        // The sender at 5 (`+0x10`) and the defend flag at 9 (`+0x14`; ten bytes in all,
        // `EEMAttackPlayers::ExportMessage` 004b3862, `notes/network_messages.md`).
        Action::AttackPlayers { defend } => {
            m(0x70).word(u32::from(from_slot)).byte(u8::from(defend))
        }
        // The options form's Resign (`EEMResign`, 0xa3, five bytes: `FUN_005d125d` builds it,
        // 005d05cc sends it). A player's leaving (`Action::Resign`) is no input: the engine's
        // removal (0x2b) carries it.
        Action::Concede => m(0xa3),
        // The code at 5 (`+0x10`) and the argument at 9 (`+0x14`; `EEMCheatCode_005c29fb`).
        Action::Cheat { code, argument } => m(0x85).word(code).word(argument),
        Action::IncrementEpoch => m(0x6c),
        Action::ToggleWorldVisible => m(0x55),
        // The byte `+0x10`, 1 a warning and 0 the end (`FUN_00547e2d`; export 004b50b8 writes
        // the game byte and it, six bytes in all). Only the host's timer sends it.
        Action::CivilizationTimerExpired { warning } => m(0xa7).byte(u8::from(warning)),
        _ => return Ok(None),
    };
    assert!(message.length >= 5, "a header at least");
    assert_eq!(message.bytes[2], EVERYONE, "for everyone");
    assert!(usize::from(message.length) <= message.bytes.len(), "within the buffer");
    Ok(Some(message))
}

/// A row's tributes to `to` as one message (0x44), its `amounts` by the port's resource types,
/// food to iron. The bytes written.
pub fn tributes(from_slot: u8, to: u8, amounts: [u32; 5], out: &mut [u8]) -> Result<u32, Error> {
    let mut message = tribute(from_slot, to, 2, amounts[0])?;
    for (offset, amount) in TRIBUTE_OFFSETS.iter().zip(amounts) {
        let at = usize::from(*offset);
        message.bytes[at..at + 4].copy_from_slice(&amount.to_le_bytes());
    }
    let length = usize::from(message.length);
    let Some(room) = out.get_mut(..length) else { return Err(Error::Truncated) };
    room.copy_from_slice(&message.bytes[..length]);
    assert_eq!(length, 26, "five resources and the receiver");
    assert_eq!(room[25], to, "the receiver last");
    Ok(26)
}

/// A tribute of one resource: the message carries all five, the others zero.
fn tribute(from_slot: u8, to: u8, resource: u8, amount: u32) -> Result<Message, Error> {
    let Some(&offset) = TRIBUTE_OFFSETS.get(usize::from(resource.wrapping_sub(2))) else {
        return Err(Error::Range);
    };
    let mut message =
        Message::new(0x44, from_slot).word(0).word(0).word(0).word(0).word(0).byte(to);
    let at = usize::from(offset);
    message.bytes[at..at + 4].copy_from_slice(&amount.to_le_bytes());
    assert_eq!(message.length, 26, "five resources and the receiver");
    assert!((5..=21).contains(&offset), "a resource field");
    assert_eq!(message.bytes[25], to, "the receiver last");
    Ok(message)
}

/// A member of a group move: the selection's first selects it alone (0x48), any other is added
/// (0x49); the last is followed by the move (0x4d) with the yaw, the point and the flags (the
/// facing at 18, the shift at 19, the formation byte at 20; no-engage 1, [`NO_ENGAGE`]). The
/// formation is the selection's own, which this per-action form does not send (0x78); the
/// player's own moves go as [`group_move`] does it.
fn group_member(
    (unit, x, y, yaw): (u32, u32, u32, u32),
    settings: u16,
    from_slot: u8,
    out: &mut [u8],
) -> Result<u32, Error> {
    use game::group_move::{FIRST, LAST};
    let kind = if settings & u16::from(FIRST) != 0 { 0x48 } else { 0x49 };
    let mut end = append(out, 0, &Message::new(kind, from_slot).word(unit))?;
    if settings & u16::from(LAST) != 0 {
        let path = Message::new(0x4d, from_slot).word(yaw).word(x).word(y);
        end = append(out, end, &move_flags(path, settings))?;
    }
    assert!(end == 9 || end == 9 + 21, "a selection, and the move after the last");
    assert!(end <= ACTION_BYTES_MAX, "within the longest");
    Ok(end)
}

/// A player's move on `members` (`Action::GroupMove`'s list, in order) as the original's client
/// sends it: the selection as packed ids (`EEMSelectUnits`, 0x4e, the first 63; any more added
/// by `EEMAddUnitsToSelectedGroup`, 0x4f), then, when `formation` is `Some`, the change of
/// formation (`EEMChangeFormation`, 0x78: the type, and byte 9 1, which the formation buttons'
/// handler always writes, 005c61b8, as a new formation's `+0x5c` is, 004d7869), then the move (0x4d: the yaw, the point, no-engage [`NO_ENGAGE`], and
/// the facing, the shift and the formation byte from `settings`). Returns the length and the message
/// count.
pub fn group_move(
    members: &[u32],
    (x, y, yaw): (u32, u32, u32),
    (settings, formation): (u16, Option<u8>),
    from_slot: u8,
    out: &mut [u8],
) -> Result<(u32, u32), Error> {
    use game::group_move::MEMBERS_MAX;
    if members.is_empty() || members.len() > MEMBERS_MAX {
        return Err(Error::Range);
    }
    let (mut end, mut count) = packed_selection(members, from_slot, out)?;
    if let Some(formation) = formation {
        let change = Message::new(0x78, from_slot).word(u32::from(formation)).byte(1);
        end = append(out, end, &change)?;
        count += 1;
    }
    let path = Message::new(0x4d, from_slot).word(yaw).word(x).word(y);
    end = append(out, end, &move_flags(path, settings))?;
    count += 1;
    assert!(end <= GROUP_MOVE_BYTES_MAX, "within the longest");
    assert!((2..=SELECTIONS_MAX + 2).contains(&count), "a selection, perhaps more, and the move");
    Ok((end, count))
}

/// A move's four flag bytes after its point (17 to 20): no-engage [`NO_ENGAGE`], or 0 with
/// `ENGAGE`, then the facing, the shift and the formation byte from `settings`, each 1 when
/// set.
fn move_flags(path: Message, settings: u16) -> Message {
    use game::group_move::{ENGAGE, FACING_REQUIRED, KEEP_FORMATION, QUEUED};
    let no_engage = if settings & ENGAGE != 0 { 0 } else { NO_ENGAGE };
    let facing = u8::from(settings & FACING_REQUIRED != 0);
    let shift = u8::from(settings & u16::from(QUEUED) != 0);
    let keep = u8::from(settings & u16::from(KEEP_FORMATION) != 0);
    let length = path.length;
    let path = path.byte(no_engage).byte(facing).byte(shift).byte(keep);
    assert_eq!(path.length, length + 4, "four bytes");
    assert!(path.length == 21, "a move is 21 bytes");
    path
}

/// A change of the sender's selection as the original's interface sends it, into `out`: its
/// length. `unit` is the unit named (none for unselect all, 0x4b): select unit (0x48, a click),
/// add unit (0x49, which takes a selected unit out), always add (0x76, Shift and a click).
pub fn selection_change(
    kind: u8,
    unit: Option<u32>,
    from_slot: u8,
    out: &mut [u8],
) -> Result<u32, Error> {
    let message = match (kind, unit) {
        (0x4b, None) => Message::new(kind, from_slot),
        (0x48 | 0x49 | 0x76, Some(unit)) => Message::new(kind, from_slot).word(unit),
        // A saved group's add, create and clear: the group (`+0x10`); select: the group and
        // the camera flag (`+0x11`), carried at bit 8 of `unit`.
        (0x82 | 0x83 | 0x93, Some(group)) if group < 20 => {
            Message::new(kind, from_slot).byte(u8::try_from(group).expect("below 20"))
        }
        (0x84, Some(value)) if value & 0xff < 20 && value >> 8 <= 1 => {
            let [group, flag, _, _] = value.to_le_bytes();
            Message::new(kind, from_slot).byte(group).byte(flag)
        }
        _ => return Err(Error::Unmapped),
    };
    let end = append(out, 0, &message)?;
    assert!((5..=9).contains(&end), "unselect all, a unit or a group named");
    assert_eq!(out[1], kind, "the change asked for");
    Ok(end)
}

/// A box's or a double click's selection message as the original's sends it
/// (`QueueSelectUnitsMessage_0040337d`, the constructor 004bd072): select units (0x4e), add
/// units (0x4f) or add and remove (0x50), with the units the box carries packed, at most 63,
/// `owner`'s; none packs as the empty selection. One message: its length.
pub fn box_selection(
    kind: u8,
    owner: u8,
    units: &[u32],
    from_slot: u8,
    out: &mut [u8],
) -> Result<u32, Error> {
    if !matches!(kind, 0x4e..=0x50) {
        return Err(Error::Unmapped);
    }
    let units = &units[..units.len().min(PACKED_IDS)];
    let mut packed = [0u8; 256];
    let length =
        super::original_selection::encode(owner, units, &mut packed).map_err(|_| Error::Range)?;
    let total = 6 + usize::from(length);
    if total > out.len() {
        return Err(Error::Truncated);
    }
    out[..6].copy_from_slice(&[0, kind, EVERYONE, from_slot, 0, length]);
    out[6..total].copy_from_slice(&packed[..usize::from(length)]);
    assert!(total >= 8, "the owner and a group at least");
    assert_eq!(out[1], kind, "the box's message");
    Ok(u32::try_from(total).expect("a byte's count"))
}

/// The selection's packed ids as the original's box sends them (0x4e, then 0x4f for each further
/// 63), into `out`: length and count.
pub fn packed(members: &[u32], from_slot: u8, out: &mut [u8]) -> Result<(u32, u32), Error> {
    packed_selection(members, from_slot, out)
}

/// `members` as packed selections (0x4e, then 0x4f for each further 63): length and count.
fn packed_selection(members: &[u32], from_slot: u8, out: &mut [u8]) -> Result<(u32, u32), Error> {
    if members.is_empty() || members.len() > game::group_move::MEMBERS_MAX {
        return Err(Error::Range);
    }
    // The packed ids' owner is the sender's player, whose units these are (each id's top byte).
    let owner = members[0].to_be_bytes()[0];
    if members.iter().any(|m| m.to_be_bytes()[0] != owner) {
        return Err(Error::Range);
    }
    let (mut end, mut count) = (0u32, 0u32);
    for (index, chunk) in members.chunks(PACKED_IDS).enumerate() {
        let mut packed = [0u8; 256];
        let length = super::original_selection::encode(owner, chunk, &mut packed)
            .map_err(|_| Error::Range)?;
        let total = 6 + u32::from(length);
        let at = crate::index(end);
        if at + crate::index(total) > out.len() {
            return Err(Error::Truncated);
        }
        let kind = if index == 0 { 0x4e } else { 0x4f };
        out[at..at + 6].copy_from_slice(&[0, kind, EVERYONE, from_slot, 0, length]);
        out[at + 6..at + crate::index(total)].copy_from_slice(&packed[..usize::from(length)]);
        end += total;
        count += 1;
    }
    assert!((1..=SELECTIONS_MAX).contains(&count), "a selection and its additions");
    assert!(end > 6, "a payload");
    Ok((end, count))
}

/// An order on `members` (`Action::Member`'s list, in order) as the original's client sends
/// one: the packed selection (0x4e, 0x4f past 63) and the order's message for `plain`, the
/// last member's plain order. Returns the length and the message count.
pub fn selection_order(
    members: &[u32],
    plain: &Action,
    from_slot: u8,
    out: &mut [u8],
) -> Result<(u32, u32), Error> {
    let (mut end, mut count) = packed_selection(members, from_slot, out)?;
    end = append(out, end, &member_order(plain, from_slot).ok_or(Error::Unmapped)?)?;
    count += 1;
    assert!(end <= GROUP_MOVE_BYTES_MAX, "within the longest");
    assert!((2..=SELECTIONS_MAX + 1).contains(&count), "a selection, perhaps more, and the order");
    Ok((end, count))
}

/// The message of an order on the selection for its members' plain order `plain`: the
/// selection's load names no passenger (0x67 with −1, `EEMLoadTransport::Execute` 004b9446),
/// any other is [`order`]'s.
fn member_order(plain: &Action, from_slot: u8) -> Option<Message> {
    if let Action::Member { order: kind @ (PATROL | REPLANT), a, .. } = *plain {
        return Some(Message::new(kind, from_slot).word(a));
    }
    // The granary and the Shift byte the right click copies in (00403cf1), never read
    // (`EEMSmartFarmers::Execute` 004be8b4).
    if let Action::Member { order: kind @ SMART_FARMERS, a, b, .. } = *plain {
        let shift = u8::try_from(b).ok()?;
        return Some(Message::new(kind, from_slot).word(a).byte(shift));
    }
    if let Action::Load { transport, .. } = *plain {
        let message = Message::new(0x67, from_slot).word(transport).word(u32::MAX).byte(0);
        assert!(message.length == 14, "a load is 14 bytes");
        return Some(message);
    }
    let message = order(plain, from_slot);
    assert!(message.as_ref().is_none_or(|m| m.bytes[1] != 0x67), "only the selection's load");
    message
}

/// A member of a wall order: the selection's first selects it alone (0x48), any other is added
/// (0x49); the last is followed by the wall (0x59).
fn wall_member(
    action: &Action,
    (unit, marks): (u32, u8),
    from_slot: u8,
    out: &mut [u8],
) -> Result<u32, Error> {
    let selection = if marks & game::group_move::FIRST != 0 { 0x48 } else { 0x49 };
    let mut end = append(out, 0, &Message::new(selection, from_slot).word(unit))?;
    if marks & game::group_move::LAST != 0 {
        end = append(out, end, &order(action, from_slot).ok_or(Error::Unmapped)?)?;
    }
    assert!(end == 9 || end == 9 + 29, "a selection, and the wall after the last");
    assert!(matches!(action, Action::BuildWall { .. }), "a wall's member");
    Ok(end)
}

/// What stands for the members' order in its message ([`selection_order`]): the plain order
/// of member `member` (`Action::Member`), or the member itself for the Patrol button's (0x73)
/// and the Replant Farms button's (0x81), which have none, and for smart farmers (0x8f), whose
/// plain order drops the Shift byte the message carries (`b`).
pub fn member_plain(member: &Action) -> Option<Action> {
    let Action::Member { order, unit, a, b, .. } = *member else { return None };
    let itself = matches!(order, PATROL | REPLANT | SMART_FARMERS);
    // Smart farmers' fields must still be a member's (the granary, and a flag of 0 or 1).
    if order == SMART_FARMERS {
        game::group_move::member(order, unit, (a, b))?;
    }
    let plain = if itself { *member } else { game::group_move::member(order, unit, (a, b))? };
    assert!(itself || !matches!(plain, Action::Member { .. }), "one level");
    assert!(!itself || plain == *member, "the member itself");
    Some(plain)
}

/// Writes `action`, sent by `from_slot`, as the original's messages into `out`: its length.
pub fn encode(action: &Action, from_slot: u8, out: &mut [u8]) -> Result<u32, Error> {
    if let Action::Chat { line } = action {
        return chat(line, from_slot, out);
    }
    if let Action::GroupMove { unit, x, y, yaw, settings } = *action {
        return group_member((unit, x, y, yaw), settings, from_slot, out);
    }
    if let Action::BuildWall { unit, marks, .. } = *action {
        return wall_member(action, (unit, marks), from_slot, out);
    }
    if let Action::Member { unit, marks, .. } = *action {
        let plain = member_plain(action).ok_or(Error::Unmapped)?;
        let selection = if marks & game::group_move::FIRST != 0 { 0x48 } else { 0x49 };
        let mut end = append(out, 0, &Message::new(selection, from_slot).word(unit))?;
        if marks & game::group_move::LAST != 0 {
            end = append(out, end, &member_order(&plain, from_slot).ok_or(Error::Unmapped)?)?;
        }
        assert!(end >= 9, "a selection at least");
        return Ok(end);
    }
    if let Some(message) = single(action, from_slot)? {
        return append(out, 0, &message);
    }
    let (Some(unit), Some(order)) = (ordered_unit(action), order(action, from_slot)) else {
        return Err(Error::Unmapped);
    };
    let select = Message::new(0x48, from_slot).word(unit);
    let end = append(out, 0, &select)?;
    let end = append(out, end, &order)?;
    assert!(end <= ACTION_BYTES_MAX, "a selection and an order");
    assert_eq!(out[1], 0x48, "the selection first");
    assert!(end >= 9 + 5, "a selection and at least a bare order");
    Ok(end)
}

/// The action as the original's interface sends it, for the actions the port names by class
/// where the original names a tech, with the unit to select alone first when the message acts
/// on the selection as it stands: training a unit at a building is the train-or-research
/// message with the class's tech (`EEMResearchTechnology`, 0x52, units are techs too), which
/// selects its building itself; a building placed by a citizen is the placement
/// (`EEMBuildUnit`, 0x56) at the corner tile's point with the class's tech, Shift for a
/// queued one, the citizen selected first. Every other action is its own.
pub fn as_original(world: &game::world::World<'_>, action: Action) -> (Option<u32>, Action) {
    let tech_of = |class| world.class(class).map(|c| c.tech_id).filter(|t| *t != 0);
    let point = |t: u16| f32::from(t).to_bits();
    let (select, original) = match action.queued().unwrap_or((action, false)) {
        (Action::Train { building, class }, false) => {
            let Some(tech) = tech_of(class) else { return (None, action) };
            (Some(building), Action::Produce { named: building, tech, five: false })
        }
        (Action::Build { unit, class, tile }, shift) => {
            let Some(tech) = tech_of(class) else { return (None, action) };
            let (x, y) = (point(tile.0), point(tile.1));
            (Some(unit), Action::PlaceBuilding { x, y, tech, shift })
        }
        _ => return (None, action),
    };
    assert!(!matches!(original, Action::Train { .. } | Action::Build { .. }), "the original's");
    assert!(select.is_some(), "the one unit it was given to");
    (select, original)
}

/// The building whose object a production message (0x52, 0x53) names: `Execute` (004bbe02,
/// 004bbbb1) runs it at every selected building like that one.
pub fn produced(action: &Action) -> Option<u32> {
    let named = match *action {
        Action::Produce { named, .. } | Action::Unproduce { named, .. } => Some(named),
        _ => None,
    };
    assert!(named.is_none() || ordered_unit(action) == named, "an order on the building");
    named
}

/// The one message, without a selection, of an order the original's interface sends once for the
/// whole selection and whose `Execute` walks it, where the port has an action for each unit:
/// its length in `out`; none for any other action.
pub fn whole(action: &Action, from_slot: u8, out: &mut [u8]) -> Result<Option<u32>, Error> {
    if !matches!(
        action,
        Action::Stop { .. }
            | Action::Delete { .. }
            | Action::SetBehavior { .. }
            | Action::Lock { .. }
            | Action::Disband { .. }
            | Action::SelfDestruct { .. }
            | Action::AirportCommand { .. }
            | Action::ClearAirport { .. }
            | Action::IncrementRallyTimer { .. }
    ) {
        return Ok(None);
    }
    let message = order(action, from_slot).ok_or(Error::Unmapped)?;
    let end = append(out, 0, &message)?;
    assert!(ordered_unit(action).is_some(), "an order on a unit");
    assert!(!super::original_guest_orders::SELECTION_MESSAGES.contains(&out[1]), "an order");
    Ok(Some(end))
}

/// The building (or airplane) a rally's message names, which must be selected as it runs
/// ([`crate::original_guest_orders`]); none for another action.
pub fn rallied(action: &Action) -> Option<u32> {
    let building = match *action {
        Action::SetRally { building, .. } => Some(building),
        Action::Queue { unit, order: Queued::Rally { .. } } => Some(unit),
        _ => None,
    };
    assert!(building.is_none() || ordered_unit(action).is_none(), "it sends no selection");
    building
}

/// The caster a cast names, for a cast alone: its message runs on the selection as it stands,
/// whoever it names, and with nobody selected nothing happens (`EEMCastCalamity::Execute`
/// 004b455d).
pub fn cast_by(action: &Action) -> Option<u32> {
    let caster = match *action {
        Action::Cast { unit, .. } | Action::CastOn { unit, .. } => Some(unit),
        _ => None,
    };
    assert!(caster.is_none() || ordered_unit(action).is_none(), "it sends no selection");
    assert!(caster.is_none() || rallied(action).is_none(), "no rally");
    caster
}

/// [`encode`] after selecting unit `unit` alone (0x48), for a message on the selection as it
/// stands ([`as_original`]).
pub fn encode_on(unit: u32, action: &Action, from_slot: u8, out: &mut [u8]) -> Result<u32, Error> {
    // An order on the unit selects it itself.
    if ordered_unit(action) == Some(unit) {
        return encode(action, from_slot, out);
    }
    let end = append(out, 0, &Message::new(0x48, from_slot).word(unit))?;
    let length = encode(action, from_slot, &mut out[crate::index(end)..])?;
    assert_eq!(out[1], 0x48, "the selection first");
    assert!(end + length <= ACTION_BYTES_MAX + 9, "a selection and one action");
    Ok(end + length)
}

/// Puts the exact point of a click (`game::clicked_point`) into the rallies, airport commands
/// and attacks on the ground of `messages`, whole ones, that name its tile: the two `f32` at
/// 5, as the original's panel sends them (`FUN_0066326e`'s point).
pub fn place_click(messages: &mut [u8], (x, y): (u32, u32)) {
    let Some(tile) = game::clicked_point::tile_of((x, y)) else { return };
    let length = messages.len();
    let mut at = 0;
    for _ in 0..length {
        let Ok((message, _)) = crate::original_game::next(&messages[at..]) else { break };
        let size = message.len();
        if size >= 13 && crate::original_orders::CLICKS.contains(&message[1]) {
            let held = |from: usize| {
                let bytes = message[from..from + 4].try_into().expect("four bytes");
                u32::from_le_bytes(bytes)
            };
            if game::clicked_point::tile_of((held(5), held(9))) == Some(tile) {
                messages[at + 5..at + 9].copy_from_slice(&x.to_le_bytes());
                messages[at + 9..at + 13].copy_from_slice(&y.to_le_bytes());
            }
        }
        at += size;
        if at >= length {
            break;
        }
    }
    assert!(at <= length, "inside the messages");
    assert_eq!(messages.len(), length, "the same messages");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::original_orders::{NO_ACTIONS, Selections};

    /// A chat line is the original's in-game chat, byte for byte as the harness's capture
    /// writes one (`[0, 0x7d, 0xff, slot, 0, count, .., the bytes, 0, 0]`), and reads back as
    /// the same line; a line holding a zero byte is not sent.
    /// The selection's load as members: each member selects its unit (0x48 for the first,
    /// 0x49 after), and the last is followed by the load naming no passenger (0x67 with −1).
    #[test]
    fn the_selections_load_names_no_passenger() {
        use game::group_move::{FIRST, LAST};
        let member = Action::Member {
            order: game::group_load::LOAD,
            unit: 7,
            a: 9,
            b: 0,
            marks: FIRST | LAST,
        };
        let mut out = [0u8; ACTION_BYTES_MAX as usize];
        let length = encode(&member, 2, &mut out).unwrap() as usize;
        assert_eq!(length, 9 + 14, "a selection and the load");
        assert_eq!((out[1], out[10]), (0x48, 0x67));
        assert_eq!(out[14..18], 9u32.to_le_bytes(), "the transport");
        assert_eq!(out[18..22], u32::MAX.to_le_bytes(), "the selection's passengers");
    }

    #[test]
    fn a_chat_line_is_an_in_game_chat() {
        let mut out = [0u8; ACTION_BYTES_MAX as usize];
        let line = game::chat::Line::new(b"gg").unwrap();
        let length = encode(&Action::Chat { line }, 1, &mut out).unwrap() as usize;
        assert_eq!(out[..length], [0, 0x7d, 0xff, 1, 0, 4, 0, 0, 0, b'g', b'g', 0, 0]);
        let read = crate::original_orders::chat(&out[..length]).unwrap();
        assert_eq!(read, Some(Action::Chat { line }));
        assert_eq!(crate::original_orders::chat(&[0, 0x4c, 0xff, 1, 0]), Ok(None), "not chat");
        let longest = game::chat::Line::new(&[b'a'; game::chat::LINE_BYTES_MAX]).unwrap();
        let length = encode(&Action::Chat { line: longest }, 1, &mut out).unwrap();
        assert_eq!(length, ACTION_BYTES_MAX, "the longest line is the longest action");
        let zero = game::chat::Line::new(b"a\0b").unwrap();
        assert_eq!(encode(&Action::Chat { line: zero }, 1, &mut out), Err(Error::Range));
    }

    /// Every action the original's messages carry encodes to messages the original's size table
    /// splits, and decodes through a selection back to the same action.
    /// A NeoEE player's train at a selected Town Center, as its client exports it (the game's
    /// byte at 4 the selection stamp, `notes/network_messages.md` 1.1: the order carries the
    /// stamp its selection raised): select the building
    /// (0x48), then the train-or-research message with Shift (0x52), read back as the
    /// selection and the port's `Action::Produce`; and the port's own research and training
    /// go as the same two messages.
    #[test]
    fn a_neoee_train_reads_back_and_the_ports_goes_the_same_way() {
        let neoee: [u8; 9 + 14] = [
            0, 0x48, 0xff, 3, 0x5a, 0x10, 0, 0, 0x03, // select unit 0x0300_0010
            0, 0x52, 0xff, 3, 0x5a, 0x10, 0, 0, 0x03, 0x28, 0x23, 0, 0, 1, // tech 9000, five
        ];
        let mut selections = Selections::default();
        let mut decoded = NO_ACTIONS;
        let (select, rest) = crate::original_game::next(&neoee).unwrap();
        assert_eq!(selections.apply(3, select, &mut decoded), Ok(1));
        assert_eq!(decoded[0], Action::Select { unit: 0x0300_0010 });
        assert_eq!(selections.apply(3, rest, &mut decoded), Ok(1));
        let produce = Action::Produce { named: 0x0300_0010, tech: 9000, five: true };
        assert_eq!(decoded[0], produce);
        let mut out = [0u8; ACTION_BYTES_MAX as usize];
        let length = encode(&produce, 3, &mut out).unwrap() as usize;
        let garbage_free = |bytes: &[u8]| {
            let mut bytes = bytes.to_vec();
            (bytes[4], bytes[13]) = (0, 0);
            bytes
        };
        assert_eq!(out[..length], garbage_free(&neoee)[..], "the same but the game's bytes");
        let research = Action::Research { building: 0x0300_0010, tech: 9000 };
        let length = encode(&research, 3, &mut out).unwrap() as usize;
        let mut plain = garbage_free(&neoee);
        plain[22] = 0;
        assert_eq!(out[..length], plain[..], "a research is the message without Shift");
    }

    /// Seeded damage to a NeoEE train (0x52) and building placement (0x56): every mutant is
    /// read or refused, never a panic, and whatever reads as the port's action writes back to
    /// the same fields and reads again as the same action.
    #[test]
    fn damaged_trains_and_placements_read_or_refuse() {
        let train: [u8; 14] = [0, 0x52, 0xff, 3, 0xc7, 0x10, 0, 0, 3, 0x28, 0x23, 0, 0, 1];
        let mut place = [0u8; 18];
        place[1..5].copy_from_slice(&[0x56, 0xff, 3, 0x5a]);
        place[5..9].copy_from_slice(&12.75f32.to_bits().to_le_bytes());
        place[9..13].copy_from_slice(&40.0f32.to_bits().to_le_bytes());
        place[13..17].copy_from_slice(&5007i32.to_le_bytes());
        place[17] = 1;
        let corpus = [train.to_vec(), place.to_vec()];
        crate::fuzz::cases("train and place", 2000, &corpus, |bytes| {
            let mut selections = Selections::default();
            let mut decoded = NO_ACTIONS;
            let Ok(count) = selections.apply(3, bytes, &mut decoded) else { return };
            for action in &decoded[..count as usize] {
                if !matches!(action, Action::Produce { .. } | Action::PlaceBuilding { .. }) {
                    continue;
                }
                let mut out = [0u8; ACTION_BYTES_MAX as usize];
                let length = encode(action, 3, &mut out).unwrap() as usize;
                let (_, order) = crate::original_game::next(&out[..length]).unwrap();
                let order = if order.is_empty() { &out[..length] } else { order };
                let mut again = NO_ACTIONS;
                let mut fresh = Selections::default();
                let read = fresh.apply(3, order, &mut again).unwrap() as usize;
                assert_eq!(again[read - 1], *action, "written back as read");
            }
        });
    }

    #[test]
    fn actions_round_trip_through_the_originals_messages() {
        let actions = [
            Action::Attack { unit: 7, target: 42 },
            // One unit alone is the selection's first and last.
            Action::GroupMove {
                unit: 7,
                x: 12.5f32.to_bits(),
                y: 30.5f32.to_bits(),
                yaw: 0.25f32.to_bits(),
                settings: u16::from(
                    game::group_move::FIRST | game::group_move::LAST | game::group_move::QUEUED,
                ),
            },
            Action::Gather { unit: 7, target: 3 },
            Action::Construct { unit: 7, target: 4 },
            Action::Stop { unit: 7 },
            Action::Explore { unit: 7 },
            Action::Delete { unit: 7 },
            Action::SetBehavior { unit: 7, stance: 2 },
            Action::Garrison { unit: 7, container: 9 },
            Action::Load { unit: 7, transport: 9 },
            Action::Unload { transport: 9, x: 12, y: 30 },
            Action::AirportCommand {
                airport: 9,
                command: 8,
                tile: (12, 30),
                target: Some(42),
                append: false,
            },
            Action::AirportCommand {
                airport: 9,
                command: 15,
                tile: (12, 30),
                target: None,
                append: true,
            },
            Action::ClearAirport { airport: 9 },
            Action::IncrementRallyTimer { airport: 9, queue: 2 },
            Action::Scramble { unit: 7, tile: (12, 30) },
            Action::UnloadPassenger { transport: 9, unit: 7 },
            Action::BuildGate { tech: 1234, tile: (12, 30), orientation: 3 },
            Action::SetRally { building: 5, tile: (1, 2), target: u32::MAX },
            Action::SetRally { building: 5, tile: (1, 2), target: 8 },
            Action::Produce { named: 5, tech: 300, five: false },
            Action::Produce { named: 5, tech: 9000, five: true },
            Action::Unproduce { named: 5, tech: 300, five: false },
            Action::Unproduce { named: 5, tech: 9000, five: true },
            Action::Improve { unit: 7, stat: 3 },
            Action::Unimprove { unit: 7, stat: 3 },
            Action::Cast { unit: 6, tech: 77, tile: (10, 11) },
            Action::CastOn { unit: 6, tech: 77, target: 8, tile: (10, 11) },
            Action::Lock { unit: 7, locked: true },
            Action::Lock { unit: 7, locked: false },
            Action::Heal { unit: 7, target: 8 },
            Action::Replant { granary: 5 },
            Action::Disband { unit: 7 },
            Action::SelfDestruct { unit: 7 },
            Action::ReturnToBase { unit: 7, airport: 9 },
            Action::Queue { unit: 7, order: Queued::ReturnToBase { airport: 9 } },
            // One member alone is the selection's first.
            Action::SmartFarmers { unit: 7, granary: 9, first: true },
            Action::DropOff { unit: 7, building: 9 },
            Action::Queue { unit: 5, order: Queued::Rally { tile: (1, 2), target: 8 } },
            Action::Patrol { unit: 7, x: 12, y: 30 },
            Action::AttackGround { unit: 7, tile: (12, 30) },
            Action::ShiftMode { on: true, clock: 61_250 },
            Action::ShiftMode { on: false, clock: 62_000 },
            Action::DeleteLeader,
        ];
        let mut out = [0u8; ACTION_BYTES_MAX as usize];
        let mut decoded = NO_ACTIONS;
        for action in &actions {
            let length = encode(action, 2, &mut out).unwrap();
            let mut selections = Selections::default();
            let (mut bytes, mut got) = (&out[..length as usize], None);
            while !bytes.is_empty() {
                let (message, rest) = crate::original_game::next(bytes).unwrap();
                // A selection gives its changes; an order its sort, if any, then its action.
                let count = selections.apply(2, message, &mut decoded).unwrap() as usize;
                let last = count.checked_sub(1).map(|at| decoded[at]);
                if !matches!(last, None | Some(Action::Select { .. } | Action::Unselect { .. })) {
                    got = last;
                }
                bytes = rest;
            }
            // An order run on its list comes back as the selection's one member, smart farmers'
            // without the first member's flag, which the world's run sets.
            let action = &match *action {
                Action::SmartFarmers { unit, granary, .. } => {
                    Action::SmartFarmers { unit, granary, first: false }
                }
                other => other,
            };
            let both = game::group_move::FIRST | game::group_move::LAST;
            let expected = game::group_move::member_of(*action, both).unwrap_or(*action);
            assert_eq!(got, Some(expected), "{action:?}");
            // And the member itself encodes to the same messages.
            if expected != *action {
                let mut again = [0u8; ACTION_BYTES_MAX as usize];
                let same = encode(&expected, 2, &mut again).unwrap();
                assert_eq!(again[..same as usize], out[..length as usize], "{action:?}");
            }
        }
    }

    /// A queued order is its plain order's messages with the shift flag set: byte 9 of the
    /// attack, gather and repair, byte 19 of the move, the rest of the bytes the plain order's;
    /// each decodes back to the same `Action::Queue`. A queued attack on the ground, which the
    /// original's 0x9f cannot flag, is refused.
    #[test]
    fn queued_orders_carry_the_shift_flag() {
        use game::command::Queued;
        let mut out = [0u8; ACTION_BYTES_MAX as usize];
        let mut plain = [0u8; ACTION_BYTES_MAX as usize];
        let mut decoded = NO_ACTIONS;
        for (order, flag_at) in [
            (Queued::Attack { target: 42 }, 9),
            (Queued::Gather { target: 3 }, 9),
            (Queued::Construct { target: 4 }, 9),
        ] {
            let queued = Action::Queue { unit: 7, order };
            let length = encode(&queued, 2, &mut out).unwrap();
            assert_eq!(encode(&order.plain(7), 2, &mut plain), Ok(length), "the same length");
            let at = 9 + flag_at;
            assert_eq!((out[at], plain[at]), (1, 0), "{order:?}: the flag at byte {flag_at}");
            out[at] = 0;
            assert_eq!(out[..length as usize], plain[..length as usize], "nothing else differs");
            out[at] = 1;
            let mut selections = Selections::default();
            let (select, rest) = crate::original_game::next(&out[..length as usize]).unwrap();
            assert_eq!(selections.apply(2, select, &mut decoded), Ok(1), "the unit's add");
            let (message, _) = crate::original_game::next(rest).unwrap();
            let count = selections.apply(2, message, &mut decoded).unwrap() as usize;
            let member = game::group_move::member_of(
                queued,
                game::group_move::FIRST | game::group_move::LAST,
            );
            assert_eq!(Some(decoded[count - 1]), member, "back to the queued order's member");
        }
        // A queued move's flag is byte 19, which decodes into the group move's settings.
        let queued = Action::Queue { unit: 7, order: Queued::Move { goal: (12, 30) } };
        let length = encode(&queued, 2, &mut out).unwrap();
        assert_eq!(out[9 + 19], 1, "the move's flag at byte 19");
        let mut selections = Selections::default();
        let (select, rest) = crate::original_game::next(&out[..length as usize]).unwrap();
        assert_eq!(selections.apply(2, select, &mut decoded), Ok(1));
        let (message, _) = crate::original_game::next(rest).unwrap();
        assert_eq!(selections.apply(2, message, &mut decoded), Ok(1));
        let settings =
            u16::from(game::group_move::QUEUED | game::group_move::FIRST | game::group_move::LAST);
        assert!(
            matches!(decoded[0], Action::GroupMove { unit: 7, settings: s, .. } if s == settings)
        );
        let ground = Action::Queue { unit: 7, order: Queued::AttackGround { tile: (1, 2) } };
        assert_eq!(encode(&ground, 2, &mut out), Err(Error::Unmapped));
    }

    /// A passenger set down is one 14-byte message, the original's layout
    /// (`EEMImmediateCargoUnload::ExportMessage` 004b76e0): the header, the holder at 5, the
    /// passenger at 9 and a zero byte at 13; no selection goes before it.
    #[test]
    fn a_passenger_set_down_is_the_originals_0x95() {
        let mut out = [0u8; ACTION_BYTES_MAX as usize];
        let action = Action::UnloadPassenger { transport: 0x0102_0304, unit: 0x0a0b_0c0d };
        assert_eq!(encode(&action, 3, &mut out), Ok(14));
        assert_eq!(out[..5], [0, 0x95, EVERYONE, 3, 0]);
        assert_eq!(out[5..14], [4, 3, 2, 1, 0x0d, 0x0c, 0x0b, 0x0a, 0]);
    }

    /// The Patrol button's order (0x73, nine bytes: the header, the game's byte and the point, −1
    /// for the leader's town) follows its member's selection, and reads back as the same member.
    #[test]
    fn the_patrol_button_is_the_originals_0x73() {
        use crate::original_orders::{NO_ACTIONS, Selections};
        let marks = game::group_move::FIRST | game::group_move::LAST;
        for target in [u32::MAX, 0x0200_0014] {
            let member = Action::Member { order: PATROL, unit: 7, a: target, b: 0, marks };
            let mut out = [0u8; ACTION_BYTES_MAX as usize];
            assert_eq!(encode(&member, 2, &mut out), Ok(18));
            assert_eq!(out[..9], [0, 0x48, EVERYONE, 2, 0, 7, 0, 0, 0]);
            assert_eq!(out[9..14], [0, 0x73, EVERYONE, 2, 0]);
            assert_eq!(out[14..18], target.to_le_bytes());
            let mut back = NO_ACTIONS;
            let mut selections = Selections::default();
            selections.apply(2, &out[..9], &mut back).unwrap();
            assert_eq!(selections.apply(2, &out[9..18], &mut back), Ok(2));
            assert_eq!(back[0], Action::SortSelection { order: PATROL, target });
            assert_eq!(back[1], member, "the same member");
        }
    }

    /// The Replant Farms button's order (0x81 with -1, nine bytes) follows its members'
    /// selection once, after the last, and reads back as the same members; a replant naming a
    /// granary stays an order of its own.
    #[test]
    fn the_replant_button_is_one_0x81_for_the_selection() {
        use crate::original_orders::{NO_ACTIONS, Selections};
        use game::group_move::{FIRST, LAST};
        let member =
            |unit, marks| Action::Member { order: REPLANT, unit, a: u32::MAX, b: 0, marks };
        let (first, last) = (member(7, FIRST), member(9, LAST));
        let mut out = [0u8; ACTION_BYTES_MAX as usize];
        let mut selections = Selections::default();
        let mut back = NO_ACTIONS;
        assert_eq!(encode(&first, 2, &mut out), Ok(9), "a selection alone");
        selections.apply(2, &out[..9], &mut back).unwrap();
        assert_eq!(encode(&last, 2, &mut out), Ok(18), "added, then the order");
        assert_eq!(out[9..18], [0, 0x81, EVERYONE, 2, 0, 0xff, 0xff, 0xff, 0xff]);
        selections.apply(2, &out[..9], &mut back).unwrap();
        assert_eq!(selections.apply(2, &out[9..18], &mut back), Ok(2));
        assert_eq!(back[..2], [first, last], "the same members");
        let named = Action::Replant { granary: 7 };
        assert_eq!(encode(&named, 2, &mut out), Ok(9), "no selection");
        assert_eq!(selections.apply(2, &out[..9], &mut back), Ok(1));
        assert_eq!(back[0], named);
    }

    /// The shift mode is the original's 0x88 to enter and 0x89 to leave, nine bytes each: the
    /// header, the game's byte and the sender's clock (`EEMEnterShiftMode::ExportMessage`
    /// 004b5f71, its `+0x10`).
    #[test]
    fn the_shift_mode_is_the_originals_0x88_and_0x89() {
        let mut out = [0u8; ACTION_BYTES_MAX as usize];
        let enter = Action::ShiftMode { on: true, clock: 0x0102_0304 };
        assert_eq!(encode(&enter, 3, &mut out), Ok(9));
        assert_eq!(out[..9], [0, 0x88, EVERYONE, 3, 0, 4, 3, 2, 1]);
        let leave = Action::ShiftMode { on: false, clock: 5 };
        assert_eq!(encode(&leave, 1, &mut out), Ok(9));
        assert_eq!(out[..9], [0, 0x89, EVERYONE, 1, 0, 5, 0, 0, 0]);
    }

    /// The civilization timer's message is the original's 0xa7, six bytes: the header, the
    /// game's byte and the flag `+0x10` (`FUN_00547e2d`, export 004b50b8), which the player
    /// messages' reader takes back.
    #[test]
    fn the_civilization_timer_is_the_originals_0xa7() {
        let mut out = [0u8; ACTION_BYTES_MAX as usize];
        let mut back = [Action::Resign; crate::original_diplomacy::ACTIONS_MAX as usize];
        for warning in [true, false] {
            let action = Action::CivilizationTimerExpired { warning };
            assert_eq!(encode(&action, 1, &mut out), Ok(6));
            assert_eq!(out[..6], [0, 0xa7, EVERYONE, 1, 0, u8::from(warning)]);
            assert_eq!(crate::original_game::size(&out[..6]), Ok(6), "the reader's size");
            assert_eq!(crate::original_diplomacy::decode(&out[..6], &mut back), Ok(1));
            assert_eq!(back[0], action, "read back");
        }
    }

    /// Player actions are one message each with the original's layout; training and building
    /// are not encoded yet, and a resource past iron is refused.
    #[test]
    fn player_actions_and_refusals() {
        let mut out = [0u8; ACTION_BYTES_MAX as usize];
        assert_eq!(encode(&Action::Concede, 1, &mut out), Ok(5));
        assert_eq!(out[..5], [0, 0xa3, EVERYONE, 1, 0]);
        assert_eq!(encode(&Action::Resign, 1, &mut out), Err(Error::Unmapped), "a removal");
        assert_eq!(encode(&Action::SetStance { other: 3, war: true }, 1, &mut out), Ok(13));
        assert_eq!(out[5..13], [3, 0, 0, 0, 1, 0, 0, 0]);
        let tribute = Action::Tribute { to: 4, resource: 3, amount: 100 };
        assert_eq!(encode(&tribute, 1, &mut out), Ok(26));
        assert_eq!(out[21..26], [100, 0, 0, 0, 4], "wood is the fifth field, then the receiver");
        assert_eq!(
            encode(&Action::Train { building: 1, class: 2 }, 1, &mut out),
            Err(Error::Unmapped)
        );
        let change = Action::AddRemoveResources { player: 1, resource: 5, amount: 300, add: false };
        assert_eq!(encode(&change, 1, &mut out), Ok(18));
        assert_eq!(out[..5], [0, 0x9b, EVERYONE, 1, 0]);
        assert_eq!(
            out[5..18],
            [44, 1, 0, 0, 1, 0, 0, 0, 5, 0, 0, 0, 0],
            "amount, player, resource"
        );
        let bad = Action::Tribute { to: 4, resource: 7, amount: 1 };
        assert_eq!(encode(&bad, 1, &mut out), Err(Error::Range));
        assert_eq!(encode(&Action::Stop { unit: 1 }, 1, &mut out[..8]), Err(Error::Truncated));
    }
}

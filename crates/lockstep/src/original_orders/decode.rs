//! The original's order messages read for one selected unit or for the whole message: each
//! type's fields and shift flag ([`order`], [`single`]), a move's ([`group_move`]), the marks
//! of a list's members ([`mark_members`]), and the clicks' exact points ([`click_point`]).
//! [`super::Selections`] keeps the selections these orders apply to.

use super::*;

/// Where an order carries its shift flag on the wire, or none for an order without one: the
/// object's `+0x14` (byte 9) for attack, gather and repair (`EEMAttackUnit::ImportMessage`
/// 004b3b9d and its kin); a move's (byte 19) goes into its settings ([`group_move`]). `Execute` hands the byte to
/// `EEActiveGroup::SetGoal_005dd436` (repair: `AppendToBuildQueue_005e8b19`), which tests it
/// against zero. Return to base (0x90) keeps the flag at `+0x14` too, and its `Execute`
/// (004bc0f7) tests it against zero to keep the flight time; an airport's command (0x80)
/// keeps its own at `+0x20` (byte 21), tested by 004bd8c9 to append the goal.
pub(super) fn shift_at(kind: u8) -> Option<usize> {
    let at = match kind {
        0x4c | 0x51 | 0x57 | 0x90 => 9,
        _ => return None,
    };
    assert!(at >= 9, "the flag follows the order's first field");
    assert!(at < 10, "the byte after the first word");
    Some(at)
}

/// A move (`EEMPathTo`, 0x4d) for one selected unit: the yaw at 5, the point at 9 and 13 (a
/// finite `f32` pair, else an error; one off the map is the world's to bring onto it, as
/// Execute does through `GetClosestTile`; a yaw of any number of turns is taken, the cosine
/// taking them off one by one as `UMCos` does, but one of more than
/// [`game::group_move::YAW_MAX`], which no client sends and which the original would count down
/// for seconds or for ever, is an error **[port]**), and the
/// flags: shift at 19 and the formation byte at 20, any byte but 0 setting each
/// (`EEMPathTo::Execute` 004b9d7b hands 19 to `SetGoal_005dd436` and 20 to the goal's `+0x33`,
/// both tested against 0), and the facing byte at 18 ([`game::group_move::FACING_REQUIRED`]; Execute
/// hands it to the move's goal's `+0x31`, which every member's goal copies); the no-engage
/// byte at 17 at 0 gives [`game::group_move::ENGAGE`] (the goal's `+0x30`, copied likewise).
pub(super) fn group_move(unit: u32, message: &[u8]) -> Result<Action, Error> {
    let number = |at| word(message, at).map(f32::from_bits);
    let facing = number(5)?.abs() <= game::group_move::YAW_MAX;
    if !(facing && number(9)?.is_finite() && number(13)?.is_finite()) {
        return Err(Error::Point);
    }
    let mut settings = 0u16;
    if byte(message, 17)? == 0 {
        settings |= game::group_move::ENGAGE;
    }
    if byte(message, 18)? != 0 {
        settings |= game::group_move::FACING_REQUIRED;
    }
    if byte(message, 19)? != 0 {
        settings |= u16::from(game::group_move::QUEUED);
    }
    if byte(message, 20)? != 0 {
        settings |= u16::from(game::group_move::KEEP_FORMATION);
    }
    let (x, y, yaw) = (word(message, 9)?, word(message, 13)?, word(message, 5)?);
    assert!(f32::from_bits(x).is_finite() && f32::from_bits(y).is_finite(), "a checked point");
    let formation = u16::from(game::group_move::FORMATION);
    assert_eq!(settings & formation, 0, "the formation comes from the slot");
    Ok(Action::GroupMove { unit, x, y, yaw, settings })
}

/// Gives a move's actions, in the selection's order, the slot's formation, and marks the first
/// and the last.
pub(super) fn mark_group_move(actions: &mut [Action], (formation, fresh): (u8, bool)) {
    let last = actions.len().saturating_sub(1);
    for (at, action) in actions.iter_mut().enumerate() {
        let Action::GroupMove { settings, .. } = action else { continue };
        let mut marks = formation & game::group_move::FORMATION;
        if fresh {
            marks |= game::group_move::FRESH_FORMATION;
        }
        if at == 0 {
            marks |= game::group_move::FIRST;
        }
        if at == last {
            marks |= game::group_move::LAST;
        }
        *settings |= u16::from(marks);
    }
    assert!(formation < 8, "one of the eight formations");
    assert!(actions.iter().all(|a| matches!(a, Action::GroupMove { .. })), "a move's actions");
}

/// Turns an order the world acknowledges per group (`game::group_move::member_of`: attack
/// ground, drop off, and the orders `game::selection_orders` runs on the list, smart farmers'
/// farm list among them) or runs on the whole list (the load, `game::group_load::load_member`)
/// into its members, the first and last marked; any other order is left as it is.
pub(super) fn mark_members(actions: &mut [Action]) {
    use game::group_move::{FIRST, LAST};
    let last = actions.len().saturating_sub(1);
    for (at, action) in actions.iter_mut().enumerate() {
        let mut marks = 0;
        if at == 0 {
            marks |= FIRST;
        }
        if at == last {
            marks |= LAST;
        }
        if let Some(member) = game::group_move::member_of(*action, marks) {
            *action = member;
        }
        // The selection's load (0x67 with −1) runs once on the whole list (`game::group_load`).
        if let Some(member) = game::group_load::load_member(*action, marks) {
            *action = member;
        }
        if let Action::Member { marks: member, .. } = action {
            *member = marks;
        }
        if let Action::BuildWall { marks: wall, .. } = action {
            *wall = marks;
        }
    }
    assert!(last < SELECTED_MAX as usize || actions.is_empty(), "a bounded selection");
}

/// The order as sent: `Action::Queue` when its shift flag is set, else the plain action.
pub(super) fn queued_if_shifted(kind: u8, plain: Action, message: &[u8]) -> Result<Action, Error> {
    let Some(at) = shift_at(kind) else { return Ok(plain) };
    if byte(message, at)? == 0 {
        return Ok(plain);
    }
    let order = match plain {
        Action::Attack { target, .. } => Queued::Attack { target },
        Action::Gather { target, .. } => Queued::Gather { target },
        Action::Construct { target, .. } => Queued::Construct { target },
        Action::ReturnToBase { airport, .. } => Queued::ReturnToBase { airport },
        _ => unreachable!("only the four orders carry a shift flag here"),
    };
    let unit = plain.ordered_unit().expect("an order for a unit");
    let action = Action::Queue { unit, order };
    assert_eq!(order.plain(unit), plain, "the queued order is the plain one");
    assert!(message[at] != 0, "any byte but 0 queues");
    Ok(action)
}

/// An order on the selection as `unit`'s action, or none for an order the port lacks.
pub(super) fn order(kind: u8, unit: u32, message: &[u8]) -> Result<Option<Action>, Error> {
    let action = match kind {
        0x4c => Action::Attack { unit, target: word(message, 5)? },
        0x4d => return group_move(unit, message).map(Some),
        0x51 => Action::Gather { unit, target: word(message, 5)? },
        0x57 => Action::Construct { unit, target: word(message, 5)? },
        0x58 | 0x8a => Action::Stop { unit },
        0x79 => Action::Explore { unit },
        0x5c => Action::Delete { unit },
        0x9e => Action::SetBehavior { unit, stance: byte(message, 5)? },
        0x7b => Action::Garrison { unit, container: word(message, 5)? },
        0x67 => Action::Load { unit, transport: word(message, 5)? },
        0x68 => Action::Unload { transport: unit, x: half(message, 9)?, y: half(message, 13)? },
        // The original stores the byte; any but 0 locks.
        0x8c => Action::Lock { unit, locked: byte(message, 5)? != 0 },
        0x92 => Action::Heal { unit, target: word(message, 5)? },
        // With −1, every selected granary, laid together and flushed once
        // (`game::selection_orders`); a granary's own id is a single order.
        0x81 if word(message, 5)? == u32::MAX => {
            Action::Member { order: 0x81, unit, a: u32::MAX, b: 0, marks: 0 }
        }
        0xa4 => Action::Disband { unit },
        0xa5 => Action::SelfDestruct { unit },
        // Every selected airport takes the command (`EEMSetAirportCommand::Execute` 004bd8c9);
        // the port's commands stop at 16, past which none does anything.
        0x80 => Action::AirportCommand {
            airport: unit,
            command: u8::try_from(word(message, 13)?.min(16)).expect("at most 16"),
            tile: point(message, 5)?,
            target: Some(word(message, 17)?).filter(|t| *t != u32::MAX),
            append: byte(message, 21)? != 0,
        },
        0x87 => Action::ClearAirport { airport: unit },
        // The goal queue's index, a byte (`EEMIncrementRallyTimer::Execute` 004b7c6d).
        0x8e => Action::IncrementRallyTimer { airport: unit, queue: byte(message, 5)? },
        0x90 => Action::ReturnToBase { unit, airport: word(message, 5)? },
        // The flag at 9 is carried but never read (`EEMSmartFarmers::Execute` 004be8b4).
        0x8f => Action::SmartFarmers { unit, granary: word(message, 5)?, first: false },
        // The drop site at 5 (`EEMDropoffResource::ImportMessage`), each member delivering.
        0x61 => Action::DropOff { unit, building: word(message, 5)? },
        // The Patrol button (`EEMPatrol::Execute` 004ba255) has no plain order: its members
        // carry the target, −1 for the leader's town (`game::selection_orders`).
        0x73 => Action::Member { order: 0x73, unit, a: word(message, 5)?, b: 0, marks: 0 },
        // A patrol point for each selected unit (`EEMAddPatrolPoint::Execute` 004b2f61), the
        // point at 5 as two `f32`.
        0x72 => {
            let (x, y) = point(message, 5)?;
            Action::Patrol { unit, x, y }
        }
        // Attack the ground at the point at 5, two `f32` (`EEMAttackGround::ImportMessage`
        // 004b37ea; `Execute` 004b35b1 reads them as the point it asks the terrain's height
        // of). It carries no shift flag.
        0x9f => Action::AttackGround { unit, tile: point(message, 5)? },
        // A wall (`EEMBuildWall::ImportMessage` 004b4405): the two ends at 5 and 13, each two
        // `f32` the builder truncates (`FUN_006357bf`), the wall class's tech at 21 and the
        // player at 25, which `Execute` (004b420a) builds for and takes the selection of; the
        // sender's interface names itself, and the port builds for the sender. The selection's
        // members are marked first and last (`mark_members`).
        0x59 => Action::BuildWall {
            unit,
            start: point(message, 5)?,
            end: point(message, 13)?,
            tech: signed(message, 21)?,
            marks: 0,
        },
        _ => return Ok(None),
    };
    let action = queued_if_shifted(kind, action, message)?;
    // An order with no fields (Stop, Explore...) can be named by a message cut inside its
    // header: refused, not asserted.
    if message.len() < crate::original_game::HEADER_BYTES as usize {
        return Err(Error::Truncated);
    }
    assert!(!matches!(kind, 0x48..=0x4b | 0x4e | 0x4f | 0x96), "selections are not orders");
    assert!(!matches!(action, Action::Replant { .. }) || kind == 0x81, "a replant's own type");
    assert!(
        !matches!(action, Action::AirportCommand { command, .. } if command > 16),
        "commands up to 16"
    );
    assert!(!matches!(action, Action::ClearAirport { .. }) || kind == 0x87, "a clear's type");
    assert!(
        !matches!(action, Action::Lock { locked: true, .. }) || message[5] != 0,
        "any byte but 0 locks"
    );
    Ok(Some(action))
}

/// An order that names its own unit: one action, or none when `message` is not one.
/// An in-game chat message (0x7d) as the port's chat line (`EEMInGameChat::Execute` 004b78c7
/// fills the triggers' chat buffer, `game::chat`); `None` for any other message. A line
/// longer than the port carries is cut to [`game::chat::LINE_BYTES_MAX`] bytes **[port]**.
/// Separate from [`Selections::apply`], which the capture harness replays without chat.
pub fn chat(message: &[u8]) -> Result<Option<Action>, Error> {
    if message.get(1) != Some(&0x7d) {
        return Ok(None);
    }
    let read = crate::original_messages::decode_text(message).map_err(|_| Error::Truncated)?;
    let text = &read.text[..read.text.len().min(game::chat::LINE_BYTES_MAX)];
    let line = game::chat::Line::new(text).expect("cut to the longest line");
    assert!(line.bytes().len() <= game::chat::LINE_BYTES_MAX);
    assert_eq!(read.fields.kind, 0x7d, "an in-game chat");
    Ok(Some(Action::Chat { line }))
}

pub(super) fn single(message: &[u8]) -> Result<Option<Action>, Error> {
    let kind = byte(message, 1)?;
    let action = match kind {
        0x66 => rally(message)?,
        // Train or research at the selected buildings like the one named at 5, the tech at 9,
        // five times with any byte but 0 at 13 (`EEMResearchTechnology::Execute` 004bbe02,
        // `game::produce_order`).
        // A building placed for the selection's citizens (`EEMBuildUnit::Execute` 004b3d85,
        // `game::build_order`): the point at 5 and 9 (two `f32`, truncated by `Execute`;
        // refused when not finite), the tech at 13 and Shift at 17.
        0x56 => {
            let (x, y) = (word(message, 5)?, word(message, 9)?);
            if !(f32::from_bits(x).is_finite() && f32::from_bits(y).is_finite()) {
                return Err(Error::Point);
            }
            Action::PlaceBuilding {
                x,
                y,
                tech: signed(message, 13)?,
                shift: byte(message, 17)? != 0,
            }
        }
        0x52 => Action::Produce {
            named: word(message, 5)?,
            tech: signed(message, 9)?,
            five: byte(message, 13)? != 0,
        },
        // With its current flag (13) and not five (14), the items in production are cancelled
        // (`EEMRemoveTechnology::Execute` 004bbbb1).
        0x53 if byte(message, 13)? != 0 && byte(message, 14)? == 0 => {
            Action::CancelProduction { building: word(message, 5)? }
        }
        0x53 => Action::Unproduce {
            named: word(message, 5)?,
            tech: signed(message, 9)?,
            five: byte(message, 14)? != 0,
        },
        // The flag at 9; `Execute` (004b3851) acts for the player named at 5, which the
        // port takes as the sender's.
        0x70 => Action::AttackPlayers { defend: byte(message, 9)? != 0 },
        // A delete's mode 0 (the bare Delete key) kills the group's leader alone, which the
        // simulation takes from the selection it keeps, sorted as the original's is
        // (`EEMKillUnit::Execute` 004b7ed0, `GetGroupLeader_004039d7`); any other mode every member.
        0x5c if byte(message, 5)? == 0 => Action::DeleteLeader,
        0x9c => {
            let x = u16::try_from(word(message, 5)?).map_err(|_| Error::Point)?;
            Action::Flare { tile: (x, half(message, 9)?) }
        }
        0x77 | 0x8b => {
            let unit = word(message, 5)?;
            let stat = u8::try_from(word(message, 9)?).map_err(|_| Error::Point)?;
            if kind == 0x77 {
                Action::Improve { unit, stat }
            } else {
                Action::Unimprove { unit, stat }
            }
        }
        0x75 => cast(message)?,
        // A load naming its passenger; with −1 it loads the selection (`order`).
        0x67 if word(message, 9)? != u32::MAX => {
            Action::Load { unit: word(message, 9)?, transport: word(message, 5)? }
        }
        // A replant naming its granary (`EEMReplantFarms::Execute` 004bb625).
        0x81 if word(message, 5)? != u32::MAX => Action::Replant { granary: word(message, 5)? },
        // Scramble names its airplane at 13 after the holder's tile, two whole `u32`
        // (`EEMScrambleAircraft::Execute` 004bc873).
        0xa0 => {
            let x = u16::try_from(word(message, 5)?).map_err(|_| Error::Point)?;
            Action::Scramble { unit: word(message, 13)?, tile: (x, half(message, 9)?) }
        }
        // A gate: the point (its coordinates truncated, `_ftol`), the tech whose object is the
        // gate class at 13, the orientation at 17 and the player at 21, which `Execute`
        // (004b3c04) builds for; the sender's interface names itself, and the port builds
        // for the sender.
        0x86 => Action::BuildGate {
            tile: point(message, 5)?,
            tech: signed(message, 13)?,
            orientation: u8::try_from(word(message, 17)?).map_err(|_| Error::Point)?,
        },
        // A passenger set down names the holder at 5 and the passenger at 9; the byte at 13 is
        // never read (`EEMImmediateCargoUnload::Execute` 004b77fa).
        0x95 => Action::UnloadPassenger { transport: word(message, 5)?, unit: word(message, 9)? },
        // The game speed: an `f32` at 5, for the whole game rather than a unit.
        0x5f => Action::GameSpeed { speed: word(message, 5)? },
        // The interface's statistics: the clicks at 5, the selections at 9.
        0xa6 => {
            Action::ReportStatistics { clicks: word(message, 5)?, selections: word(message, 9)? }
        }
        // The shift mode, for the sender's player (`EEMEnterShiftMode::Execute` 004b5f36,
        // `EEMExitShiftMode::Execute` 004b6045); the sender's clock at 5 is not read.
        0x88 | 0x89 => Action::ShiftMode { on: kind == 0x88, clock: word(message, 5)? },
        _ => return Ok(None),
    };
    assert!(
        matches!(
            kind,
            0x52 | 0x53
                | 0x56
                | 0x5c
                | 0x5f
                | 0x70
                | 0x66
                | 0x67
                | 0x75
                | 0x77
                | 0x81
                | 0x86
                | 0x88
                | 0x89
                | 0x8b
                | 0x95
                | 0x9c
                | 0xa0
                | 0xa6
        ),
        "a single-unit order"
    );
    assert!(!matches!(kind, 0x48..=0x4b | 0x4e | 0x4f | 0x96), "not a selection");
    // The delete's mode alone at 5; every other names a unit or a value at 5 to 8.
    assert!(message.len() >= if kind == 0x5c { 6 } else { 9 }, "long enough for its fields");
    assert!(!matches!(action, Action::Scramble { .. }) || kind == 0xa0, "a scramble's type");
    Ok(Some(action))
}

/// The exact point at 5 of a rally (0x66), an airport's command (0x80) or an attack on the
/// ground (0x9f), as the action ahead of the order ([`game::clicked_point`]); `None` for any
/// other message, and for a point that is its tile's centre, which the tile says already.
pub(super) fn click_point(message: &[u8]) -> Result<Option<Action>, Error> {
    if !CLICKS.contains(&byte(message, 1)?) {
        return Ok(None);
    }
    let tile = point(message, 5)?;
    let at = (word(message, 5)?, word(message, 9)?);
    let off = game::clicked_point::off_centre(at);
    assert_eq!(game::clicked_point::tile_of(at), Some(tile), "the order's own tile");
    assert!(message.len() >= 13, "a whole point");
    Ok(off.then_some(Action::ClickPoint { x: at.0, y: at.1 }))
}

/// The messages whose point the original's `Execute` takes as it is.
pub(crate) const CLICKS: [u8; 3] = [0x66, 0x80, 0x9f];

/// A rally point (`EEMSetRallyGoal`): the point at 5, the unit clicked on at 13 (`+0x18`, −1
/// for none), the building at 17; with its append byte (21, `+0x20`) not 0, one more goal
/// behind the building's others (`Queued::Rally`).
pub(super) fn rally(message: &[u8]) -> Result<Action, Error> {
    let (building, tile) = (word(message, 17)?, point(message, 5)?);
    let target = word(message, 13)?;
    let append = byte(message, 21)? != 0;
    let action = if append {
        Action::Queue { unit: building, order: Queued::Rally { tile, target } }
    } else {
        Action::SetRally { building, tile, target }
    };
    assert!(message.len() >= 22, "a rally's length");
    assert_eq!(append, matches!(action, Action::Queue { .. }), "queued when appended");
    Ok(action)
}

/// A signed word (a tech id).
pub(super) fn signed(message: &[u8], at: usize) -> Result<i32, Error> {
    assert!(at >= 9, "a tech id follows its unit");
    let value = i32::from_le_bytes(word(message, at)?.to_le_bytes());
    assert_eq!(value.to_le_bytes(), word(message, at)?.to_le_bytes(), "the same bits");
    assert!(at + 4 <= message.len(), "within the message");
    Ok(value)
}

/// A calamity: on a unit when the target is not â1, else on a tile.
pub(super) fn cast(message: &[u8]) -> Result<Action, Error> {
    let (unit, target, tech) = (word(message, 5)?, word(message, 9)?, signed(message, 21)?);
    // Calamities send whole tiles as two `u32`.
    let (x, y) = (word(message, 13)?, word(message, 17)?);
    let action = if target == u32::MAX {
        let x = u16::try_from(x).map_err(|_| Error::Point)?;
        let y = u16::try_from(y).map_err(|_| Error::Point)?;
        Action::Cast { unit, tech, tile: (x, y) }
    } else {
        // A target off the map stands at tile (-10000, -10000): off it here too.
        let half = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
        Action::CastOn { unit, tech, target, tile: (half(x), half(y)) }
    };
    assert!(message.len() >= 25, "a cast's length");
    assert_eq!(tech.to_le_bytes(), word(message, 21)?.to_le_bytes(), "the tech as sent");
    assert!(target == u32::MAX || matches!(action, Action::CastOn { .. }), "on a unit");
    Ok(action)
}

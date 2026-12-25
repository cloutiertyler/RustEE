//! The setup screen's single changes: one game option (0x60, `EEMGameOptions`) and one field of
//! a player's block (0xaa, `EEMPlayerInformation`), which the screen's controls send one at a
//! time after the whole settings (0xa9 and 0x5b, [`crate::original_lobby`]). Each is applied to
//! the whole message kept, rewriting it in place, so a reader of the kept message finds the
//! settings as they stand.

use crate::original_engine::{Error, Reader};
use crate::original_lobby::{self as lobby, GameOptions, Lobby, PlayerInformation};

/// The longest kept message a change rewrites (an options message with the longest map name).
pub const KEPT_BYTES_MAX: u32 = 5 + 48 + 4 + crate::original_engine::TEXT_BYTES_MAX + 2;

/// One game option (0x60, `ImportMessage` 004b6a82): which (`+0x10`), its value (`+0x28`) and,
/// for the map's name, the string (`+0x14`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionChange<'a> {
    pub option: u32,
    pub value: u32,
    pub text: &'a [u8],
}

/// One field of a player's block (0xaa, `ImportMessage` 004babdb), in wire order: the value
/// (`+0x1c`), which field (`+0x10`), the word only field 1 takes (`+0x14`) and the block
/// (`+0x18`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockChange {
    pub value: u32,
    pub field: u32,
    pub other: u32,
    pub block: u32,
}

/// Whether `message` is one of the two.
pub fn is_change(message: &[u8]) -> bool {
    let kind = message.get(1).copied();
    let change = kind == Some(crate::original_game::GAME_OPTION) || kind == Some(BLOCK_CHANGE);
    assert!(!change || message.len() >= 2, "a type byte");
    change
}

/// Reads a 0x60.
pub fn decode_option(message: &[u8]) -> Result<OptionChange<'_>, Error> {
    let mut reader = body(message, crate::original_game::GAME_OPTION)?;
    let change = OptionChange { option: reader.u32()?, value: reader.u32()?, text: reader.text()? };
    if crate::index(reader.at) != message.len() {
        return Err(Error::Trailing);
    }
    assert!(change.text.len() < message.len(), "a part of the message");
    Ok(change)
}

/// Reads a 0xaa.
pub fn decode_block(message: &[u8]) -> Result<BlockChange, Error> {
    let mut reader = body(message, BLOCK_CHANGE)?;
    let change = BlockChange {
        value: reader.u32()?,
        field: reader.u32()?,
        other: reader.u32()?,
        block: reader.u32()?,
    };
    if crate::index(reader.at) != message.len() {
        return Err(Error::Trailing);
    }
    assert_eq!(message.len(), 21, "the header and four words");
    Ok(change)
}

/// The type byte of one field of a player's block.
pub const BLOCK_CHANGE: u8 = 0xaa;

fn body(message: &[u8], kind: u8) -> Result<Reader<'_>, Error> {
    let mut reader = Reader { bytes: message, at: 0 };
    let header = reader.take(crate::original_game::HEADER_BYTES)?;
    if header[1] != kind {
        return Err(Error::Kind);
    }
    assert_eq!(reader.at, crate::original_game::HEADER_BYTES, "past the header");
    Ok(reader)
}

/// `EEMGameOptions::Execute` (004b6859): the option stored, a flag as whether the value is not
/// zero; an option past the last changes nothing.
pub fn apply_option<'a>(options: &mut GameOptions<'a>, change: &OptionChange<'a>) {
    let (value, flag) = (change.value, u8::from(change.value != 0));
    match change.option {
        0 => options.game_type = value,
        1 => options.map_size = value,
        2 => options.map = change.text,
        3 => options.resources = value,
        4 => options.starting_epoch = value,
        5 => options.ending_epoch = value,
        6 => options.unit_limit = value,
        7 => options.wonders = value,
        8 => options.variant = value,
        9 => options.difficulty = value,
        10 => options.speed = value,
        11 => options.record = flag,
        12 => options.custom_civilizations = flag,
        13 => options.reveal = flag,
        14 => options.lock_teams = flag,
        15 => options.lock_speed = flag,
        16 => options.cheats = flag,
        17 => options.victory = flag,
        _ => {}
    }
    assert!(change.option != 2 || options.map == change.text, "the map's name taken");
    assert!(change.option != 0 || options.game_type == value, "the type taken");
}

/// `EEMPlayerInformation::Execute` (004baa62): the field stored in the block; a field past the
/// last changes nothing.
pub fn apply_block(block: &mut PlayerInformation<'_>, change: &BlockChange) {
    assert_eq!(block.index, change.block, "the block the message names");
    match change.field {
        0 => block.kind = change.value,
        1 => block.unread = change.other,
        2 => block.colour = change.value,
        3 => block.team = change.value,
        4 => block.citizens = change.value,
        5 => block.ready = u8::from(change.value != 0),
        _ => {}
    }
    assert_eq!(block.index, change.block, "still that block");
}

/// Applies the change `message` carries (0x60 or 0xaa) to `kept`, a whole 0xa9 or 0x5b of
/// `length` bytes, and returns its new length. With nothing kept yet, or a result too long for
/// `kept`, the kept message stays as it is.
pub fn rewrite(kept: &mut [u8], length: u32, message: &[u8]) -> Result<u32, Error> {
    assert!(crate::index(length) <= kept.len(), "kept in its buffer");
    assert!(length <= KEPT_BYTES_MAX, "bounded");
    let mut copy = [0u8; KEPT_BYTES_MAX as usize];
    copy[..crate::index(length)].copy_from_slice(&kept[..crate::index(length)]);
    let Ok((route, mut whole)) = lobby::decode(&copy[..crate::index(length)]) else {
        return Ok(length);
    };
    match &mut whole {
        Lobby::GameOptions(options) => apply_option(options, &decode_option(message)?),
        Lobby::PlayerInformation(block) => apply_block(block, &decode_block(message)?),
        _ => return Err(Error::Kind),
    }
    let mut written = [0u8; KEPT_BYTES_MAX as usize];
    let count = match lobby::encode(route, &whole, &mut written) {
        Ok(count) if crate::index(count) <= kept.len() => count,
        Ok(_) | Err(Error::Truncated) => return Ok(length),
        Err(error) => return Err(error),
    };
    kept[..crate::index(count)].copy_from_slice(&written[..crate::index(count)]);
    Ok(count)
}

/// Writes a 0x60 as the setup screen sends it (`EEMGameOptions_005d01f4`: for everyone), as a
/// test's host does.
#[cfg(test)]
pub(crate) fn encode_option(from: u8, change: &OptionChange<'_>, out: &mut [u8]) -> u32 {
    let mut writer = crate::original_engine::Writer { bytes: out, at: 0 };
    let kind = crate::original_game::GAME_OPTION;
    writer.put(&[0, kind, 0xff, from, 0]).expect("room");
    writer.put(&change.option.to_le_bytes()).expect("room");
    writer.put(&change.value.to_le_bytes()).expect("room");
    writer.text(change.text).expect("room");
    writer.at
}

/// Writes a 0xaa as the setup screen sends it (`EEMPlayerInformation_005d024b`).
#[cfg(test)]
pub(crate) fn encode_block(from: u8, change: &BlockChange, out: &mut [u8]) -> u32 {
    let mut writer = crate::original_engine::Writer { bytes: out, at: 0 };
    writer.put(&[0, BLOCK_CHANGE, 0xff, from, 0]).expect("room");
    for word in [change.value, change.field, change.other, change.block] {
        writer.put(&word.to_le_bytes()).expect("room");
    }
    writer.at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::original_engine::Route;

    const ROUTE: Route = Route { for_slot: 1, from_slot: 0xfe };

    fn options() -> GameOptions<'static> {
        GameOptions {
            custom_civilizations: 0,
            unapplied: 0,
            cheats: 0,
            difficulty: 1,
            ending_epoch: 13,
            speed: 0,
            game_type: lobby::GAME_RANDOM_MAP,
            variant: 0,
            lock_speed: 0,
            lock_teams: 0,
            map_size: 2,
            record: 0,
            resources: 4,
            reveal: 0,
            starting_epoch: 4,
            unit_limit: 200,
            victory: 1,
            wonders: 0,
            map: b"Plains",
        }
    }

    /// A change of the map's name and of a flag rewrite the kept options, the rest staying; an
    /// option past the last changes nothing.
    #[test]
    fn an_option_rewrites_the_kept_options() {
        let mut kept = [0u8; KEPT_BYTES_MAX as usize];
        let mut length = lobby::encode(ROUTE, &Lobby::GameOptions(options()), &mut kept).unwrap();
        let mut message = [0u8; 64];
        let changes: [(u32, u32, &[u8]); 4] =
            [(2, 0, b"Large Islands"), (16, 7, b""), (5, 9, b""), (18, 9, b"")];
        for (option, value, text) in changes {
            let change = OptionChange { option, value, text };
            let count = encode_option(0xfe, &change, &mut message);
            assert_eq!(crate::original_game::size(&message[..count as usize]), Ok(count));
            length = rewrite(&mut kept, length, &message[..count as usize]).unwrap();
        }
        let expected =
            GameOptions { map: b"Large Islands", cheats: 1, ending_epoch: 9, ..options() };
        let read = lobby::decode(&kept[..length as usize]);
        assert_eq!(read, Ok((ROUTE, Lobby::GameOptions(expected))), "the rest as it was");
    }

    /// Each field of a block: the kind, the word field 1 takes from its own place, the colour,
    /// the team, the citizens and the ready flag.
    #[test]
    fn a_field_rewrites_the_kept_block() {
        let block = PlayerInformation {
            index: 3,
            kind: lobby::BLOCK_HUMAN,
            saved_kind: lobby::BLOCK_HUMAN,
            name: b"Probe",
            unread: 0,
            colour: 2,
            team: 0,
            citizens: 0,
            ready: 0,
            local: 0,
            last: 1,
        };
        let mut kept = [0u8; 128];
        let mut length = lobby::encode(ROUTE, &Lobby::PlayerInformation(block), &mut kept).unwrap();
        let mut message = [0u8; 32];
        for (field, value) in [(0, 4), (1, 0), (2, 9), (3, 2), (4, 5), (5, 1), (6, 8)] {
            let change = BlockChange { value, field, other: 11, block: 3 };
            let count = encode_block(0xfe, &change, &mut message);
            assert_eq!(decode_block(&message[..count as usize]), Ok(change));
            length = rewrite(&mut kept, length, &message[..count as usize]).unwrap();
        }
        let expected = PlayerInformation {
            kind: lobby::BLOCK_CLOSED,
            unread: 11,
            colour: 9,
            team: 2,
            citizens: 5,
            ready: 1,
            ..block
        };
        let read = lobby::decode(&kept[..length as usize]);
        assert_eq!(read, Ok((ROUTE, Lobby::PlayerInformation(expected))));
    }

    /// A change before the whole settings is dropped, and a name too long for the room kept for
    /// it leaves the settings as they were; a message cut short is refused.
    #[test]
    fn what_cannot_be_applied_changes_nothing() {
        let mut message = [0u8; 128];
        let change = OptionChange { option: 2, value: 0, text: b"A much longer name" };
        let count = encode_option(0xfe, &change, &mut message);
        let message = &message[..count as usize];
        let mut kept = [0u8; 72];
        assert_eq!(rewrite(&mut kept, 0, message), Ok(0), "nothing kept yet");
        let length = lobby::encode(ROUTE, &Lobby::GameOptions(options()), &mut kept).unwrap();
        let before = kept;
        assert_eq!(rewrite(&mut kept, length, message), Ok(length), "no room");
        assert_eq!(kept, before, "as it was");
        assert!(rewrite(&mut kept, length, &message[..10]).is_err(), "cut short");
    }
}

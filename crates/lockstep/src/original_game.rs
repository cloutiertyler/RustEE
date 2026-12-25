//! The original's game messages (`EEMessage`, types 0x41 to 0xaa) as they travel inside a
//! communications tick (`notes/network_messages.md` 3): back to back, with no lengths, so each
//! message's size comes from its type. Sizes are each class's `ExportSize`, which every
//! `ExportMessage` asserts, so they are exact.
//!
//! 0x45 and 0x69 have no constructor in the original, and 0x9d cannot be received: a tick
//! holding one is refused rather than misread. One game option (0x60), load or save (0x64) and
//! the civilization upgrades (0x7e, 0x7f) end in a string, so their sizes come from its count.
//!
//! Before the game, the host's ticks also carry the lobby's messages (0xa9, 0x5b, 0x6a, each
//! ending in a string, `original_lobby`) and two engine messages: the connection response that
//! completes a join (0x23, result 0) and the start of the game (0x2d).

/// The fixed-size game messages' types, ascending, and each one's whole size (header included)
/// at the same position.
pub const FIXED_KINDS: [u8; 90] = [
    0x41, 0x42, 0x43, 0x44, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x4b, 0x4c, 0x4d, 0x51, 0x52, 0x53, 0x54,
    0x55, 0x56, 0x57, 0x58, 0x59, 0x5c, 0x5d, 0x5e, 0x5f, 0x61, 0x62, 0x63, 0x65, 0x66, 0x67, 0x68,
    0x6b, 0x6c, 0x6d, 0x6e, 0x6f, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a,
    0x7b, 0x7c, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x8b, 0x8c, 0x8d,
    0x8e, 0x8f, 0x90, 0x91, 0x92, 0x93, 0x94, 0x95, 0x97, 0x98, 0x99, 0x9a, 0x9b, 0x9c, 0x9e, 0x9f,
    0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xaa,
];
pub const FIXED_SIZES: [u8; 90] = [
    7, 9, 12, 26, 7, 9, 9, 9, 9, 5, 10, 21, 10, 14, 15, 6, 5, 18, 10, 5, 29, 6, 10, 8, 9, 9, 5, 5,
    13, 22, 14, 17, 18, 5, 6, 17, 9, 10, 10, 13, 9, 9, 25, 9, 13, 10, 5, 10, 14, 7, 22, 9, 6, 6, 7,
    13, 25, 5, 9, 9, 5, 13, 6, 6, 6, 10, 10, 5, 9, 6, 13, 14, 6, 7, 13, 9, 18, 13, 9, 13, 17, 9,
    10, 5, 5, 5, 13, 6, 8, 21,
];
/// Chat (0x5a): header, a byte, then a string (count, text and two zeros).
pub const CHAT: u8 = 0x5a;
/// In-game chat (0x7d): header, then a string.
pub const IN_GAME_CHAT: u8 = 0x7d;
/// Select, add and the third selection variant (0x4e, 0x4f, 0x50): header, a `u8` byte count
/// `n`, then `n` bytes of packed ids.
pub const SELECT_PACKED: [u8; 3] = [0x4e, 0x4f, 0x50];
/// One game option (0x60): header, two words, then a string (`EEMGameOptions::ImportMessage`
/// 004b6a82).
pub const GAME_OPTION: u8 = 0x60;
/// Load or save the game (0x64): header, fifteen bytes of fields, then a string
/// (`EEMLoadOrSaveGame::ExportMessage` 004b85a0).
pub const LOAD_OR_SAVE: u8 = 0x64;
/// Civilization upgrades requested and purchased (0x7e, 0x7f): header, a `u8`, a `u32`, a `u8`
/// count `k`, `k` `u16` entries, then a string (`EEMCivUpgrades::ExportMessage` 004b51ac).
pub const CIV_UPGRADES: [u8; 2] = [0x7e, 0x7f];
/// Select these units (0x96): header, a `u32` count `k`, then `k` unit ids.
pub const SELECT_UNITS: u8 = 0x96;
/// The most units one selection message may name: what a tick carries. `EEMSelectTheseUnits`
/// (004bcdee) writes every id into one message, `SendCommunicationsTick` (lle:10054ab8) packs an
/// input of at most 534 bytes, and a client's message reaches the host in at most 512 (125).
pub const SELECTED_UNITS_MAX: u32 = (super::original_server::INPUT_BYTES_MAX - 9) / 4;
/// The game messages' header: the engine's four bytes and the game's unused byte.
pub const HEADER_BYTES: u32 = 5;
/// The lobby's messages that end in a string, and the offset of its count.
pub const PLAYER_INFORMATION: u8 = 0x5b;
pub const PLAYER_SLOT: u8 = 0x6a;
pub const GAME_OPTIONS: u8 = 0xa9;
/// The engine messages a pre-game tick carries: a connection response (four-byte header, then
/// `i32`, `u8`, `u8`, `u32` and a string) and the start of the game (header and a `u32`).
pub const ENGINE_CONNECTION_RESPONSE: u8 = 0x23;
pub const ENGINE_START_GAME: u8 = 0x2d;
/// A player's removal (0x2b: four-byte header, then the slot and three flags), which the host
/// queues for everyone (`RemovePlayerFromGameInProgress` lle:1005499e sends it through
/// `ProcessLocalUserInput`, so it rides in a tick).
pub const ENGINE_REMOVE_PLAYER: u8 = 0x2b;
/// The host's connection check (0x29: four-byte header, then its clock). Before the game runs
/// `SendCommunicationsTick` (lle:10054ab8) queues one for everyone every 3 s through
/// `ProcessLocalUserInput`, so it rides in a tick with the lobby's messages. With the three
/// above these are all the engine's types the original's host queues.
pub const ENGINE_CONNECTION_CHECK: u8 = 0x29;
/// The first game message type; the engine's lie below.
pub const FIRST_GAME_KIND: u8 = 0x41;

const _: () = assert!(SELECTED_UNITS_MAX == 131);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Ends inside a message.
    Truncated,
    /// A type whose size is not known.
    Kind,
    /// More or fewer messages than the tick's count, or a count field out of range.
    Count,
}

/// The size of a fixed-size message of `kind`, if it is one.
pub fn fixed_size(kind: u8) -> Option<u32> {
    let found = FIXED_KINDS.binary_search(&kind).ok();
    assert!(found.is_none_or(|at| FIXED_KINDS[at] == kind), "the entry asked for");
    let size = found.map(|at| u32::from(FIXED_SIZES[at]));
    assert!(size.is_none_or(|s| s >= HEADER_BYTES), "a message holds its header");
    assert!(size.is_none_or(|s| s <= 64), "fixed messages are short");
    size
}

/// Whether a tick may carry a message of `kind`: a game message, or one of the four engine
/// messages the host queues.
fn inside_tick(kind: u8) -> bool {
    let engine = matches!(
        kind,
        ENGINE_CONNECTION_RESPONSE
            | ENGINE_START_GAME
            | ENGINE_REMOVE_PLAYER
            | ENGINE_CONNECTION_CHECK
    );
    assert!(!engine || kind < FIRST_GAME_KIND, "the engine's types lie below the game's");
    engine || (0x41..=0xaa).contains(&kind)
}

/// A little-endian `u32` at `at` in `bytes`.
fn u32_at(bytes: &[u8], at: u32) -> Result<u32, Error> {
    let start = crate::index(at);
    let field = bytes.get(start..start + 4).ok_or(Error::Truncated)?;
    assert_eq!(field.len(), 4, "a whole word");
    assert!(start + 4 <= bytes.len(), "within the bytes");
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

/// The size of the message at the start of `bytes`, from its type (byte 1) and, for the
/// variable ones, its count field.
pub fn size(bytes: &[u8]) -> Result<u32, Error> {
    let kind = *bytes.get(1).ok_or(Error::Truncated)?;
    let size = match kind {
        CHAT => 10 + u32_at(bytes, 6)?.min(u32::MAX - 10),
        PLAYER_INFORMATION => 40 + u32_at(bytes, 17)?.min(u32::MAX - 40),
        PLAYER_SLOT => 12 + u32_at(bytes, 8)?.min(u32::MAX - 12),
        GAME_OPTIONS => 57 + u32_at(bytes, 53)?.min(u32::MAX - 57),
        ENGINE_CONNECTION_RESPONSE => 18 + u32_at(bytes, 14)?.min(u32::MAX - 18),
        ENGINE_START_GAME | ENGINE_REMOVE_PLAYER | ENGINE_CONNECTION_CHECK => 8,
        IN_GAME_CHAT => 9 + u32_at(bytes, 5)?.min(u32::MAX - 9),
        GAME_OPTION => 17 + u32_at(bytes, 13)?.min(u32::MAX - 17),
        LOAD_OR_SAVE => 24 + u32_at(bytes, 20)?.min(u32::MAX - 24),
        0x7e | 0x7f => {
            let entries = u32::from(*bytes.get(10).ok_or(Error::Truncated)?);
            15 + 2 * entries + u32_at(bytes, 11 + 2 * entries)?.min(u32::MAX - 525)
        }
        0x4e..=0x50 => 6 + u32::from(*bytes.get(5).ok_or(Error::Truncated)?),
        SELECT_UNITS => {
            let count = u32_at(bytes, 5)?;
            if count > SELECTED_UNITS_MAX {
                return Err(Error::Count);
            }
            9 + 4 * count
        }
        _ => fixed_size(kind).ok_or(Error::Kind)?,
    };
    assert!(size >= HEADER_BYTES, "a message holds its header");
    assert!(inside_tick(kind), "only messages a tick carries have sizes");
    assert!(kind != SELECT_UNITS || (size - 9) % 4 == 0, "whole unit ids");
    Ok(size)
}

/// Splits the first message off `bytes`: the message and the rest.
pub fn next(bytes: &[u8]) -> Result<(&[u8], &[u8]), Error> {
    let size = size(bytes)?;
    if crate::index(size) > bytes.len() {
        return Err(Error::Truncated);
    }
    let (message, rest) = bytes.split_at(crate::index(size));
    assert_eq!(message.len(), crate::index(size), "the whole message");
    assert_eq!(message.len() + rest.len(), bytes.len(), "nothing lost");
    Ok((message, rest))
}

/// Checks that a tick's game messages are exactly `count` whole messages of known types, and
/// returns the first byte of each (their types) into `kinds`.
pub fn split(mut bytes: &[u8], count: u8, kinds: &mut [u8; 256]) -> Result<(), Error> {
    let total = bytes.len();
    for slot in kinds.iter_mut().take(usize::from(count)) {
        let (message, rest) = next(bytes)?;
        *slot = message[1];
        bytes = rest;
    }
    if !bytes.is_empty() {
        return Err(Error::Count);
    }
    assert!(bytes.len() <= total, "consumed from the front");
    let split = &kinds[..usize::from(count)];
    assert!(split.iter().all(|k| inside_tick(*k)), "types a tick carries");
    assert!(count > 0 || total == 0, "no messages, no bytes");
    Ok(())
}

/// The lag status (`EEMLagStatus`, 0xa8, 8 bytes): the host's report of which players lag. The
/// host (`EEServer::ReportLaggers` 004c470e, called from the engine's `TuneServer` each period
/// while anyone lags and once after) sends it to everyone from slot 0xfe: byte 4 the game
/// byte, 5 a `u16` with bit `n − 1` for each lagging player numbered `n`, 7 a flag the engine
/// sets when it resent a tick this period (`NESynchronousServer+0x207`). `Execute` (004b805e)
/// keeps the mask (`DAT_00918e94`) and posts it to the interface (`ShowLagStatus` 0066218b),
/// which on the game form adds a chat line only when the flag is set.
pub const LAG_STATUS: u8 = 0xa8;
/// The slot the host's own messages come from.
pub const FROM_SERVER: u8 = 0xfe;
pub const LAG_STATUS_BYTES: usize = 8;

/// The lag status message: `mask` and `resent`, from the server, for everyone.
pub fn encode_lag_status(mask: u16, resent: bool) -> [u8; LAG_STATUS_BYTES] {
    let [low, high] = mask.to_le_bytes();
    let message = [0, LAG_STATUS, 0xff, FROM_SERVER, 0, low, high, u8::from(resent)];
    assert_eq!(fixed_size(LAG_STATUS), Some(8), "the size table's");
    assert_eq!(message[1], LAG_STATUS, "its type");
    message
}

/// A lag status message's mask and flag (any byte but 0 sets it), or none for another message.
pub fn decode_lag_status(message: &[u8]) -> Result<Option<(u16, bool)>, Error> {
    if message.get(1) != Some(&LAG_STATUS) {
        return Ok(None);
    }
    let fields = message.get(5..LAG_STATUS_BYTES).ok_or(Error::Truncated)?;
    let mask = u16::from_le_bytes([fields[0], fields[1]]);
    assert_eq!(fields.len(), 3, "a mask and a flag");
    assert!(message.len() >= LAG_STATUS_BYTES, "the whole message");
    Ok(Some((mask, fields[2] != 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lag status is the original's eight bytes: type 0xa8 for everyone from the server,
    /// the mask little-endian at 5 and the flag at 7; it splits by the size table, reads back,
    /// takes any nonzero flag as set, and a cut one is refused.
    #[test]
    fn the_lag_status_is_eight_bytes() {
        let message = encode_lag_status(0b101, true);
        assert_eq!(message, [0, 0xa8, 0xff, 0xfe, 0, 5, 0, 1]);
        assert_eq!(size(&message), Ok(8));
        assert_eq!(decode_lag_status(&message), Ok(Some((5, true))));
        let mut flagged = encode_lag_status(0x8000, false);
        assert_eq!(decode_lag_status(&flagged), Ok(Some((0x8000, false))));
        flagged[7] = 7;
        assert_eq!(decode_lag_status(&flagged), Ok(Some((0x8000, true))));
        assert_eq!(decode_lag_status(&message[..6]), Err(Error::Truncated));
        assert_eq!(decode_lag_status(&[0, 0x4c, 0, 0, 0]), Ok(None), "another message");
    }

    /// The size table is sorted by type, so lookups find every entry, and it lists the orders
    /// the port sends with the sizes the notes give.
    #[test]
    fn the_size_table_is_sorted_and_matches_the_notes() {
        assert!(FIXED_KINDS.windows(2).all(|pair| pair[0] < pair[1]), "sorted, unique");
        assert_eq!(fixed_size(0x4c), Some(10), "attack");
        assert_eq!(fixed_size(0x4d), Some(21), "path to");
        assert_eq!(fixed_size(0x56), Some(18), "build");
        assert_eq!(fixed_size(0x58), Some(5), "halt");
        assert_eq!(fixed_size(0x60), None, "a game option ends in a string");
        assert_eq!(fixed_size(0x45), None, "no such message");
    }

    /// A tick's messages split by type: a fixed order, a selection of two units and a chat
    /// line, back to back; a wrong count, a cut message or an unknown type is refused.
    #[test]
    fn tick_messages_split_by_type() {
        let mut bytes = [0u8; 64];
        bytes[1] = 0x4c; // attack, 10 bytes
        bytes[10 + 1] = SELECT_UNITS;
        bytes[10 + 5] = 2; // two ids: 17 bytes
        bytes[27 + 1] = IN_GAME_CHAT;
        bytes[27 + 5] = 4; // "hi" and two zeros: 13 bytes
        bytes[27 + 9] = b'h';
        bytes[27 + 10] = b'i';
        let tick = &bytes[..40];
        let mut kinds = [0u8; 256];
        assert_eq!(split(tick, 3, &mut kinds), Ok(()));
        assert_eq!(kinds[..3], [0x4c, SELECT_UNITS, IN_GAME_CHAT]);
        assert_eq!(split(tick, 2, &mut kinds), Err(Error::Count), "a message left over");
        assert_eq!(split(&tick[..39], 3, &mut kinds), Err(Error::Truncated));
        assert_eq!(split(&[0, 0x45, 0, 0, 0], 1, &mut kinds), Err(Error::Kind));
        let mut many = [0u8; 9];
        many[1] = SELECT_UNITS;
        many[5] = 131;
        assert_eq!(size(&many), Ok(533), "the most units a tick carries in one message");
        many[5] = 132;
        assert_eq!(size(&many), Err(Error::Count), "no tick carries more");
    }
}

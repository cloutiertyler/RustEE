//! Every game message's fields as the original writes and reads them: each class's
//! `ExportMessage` and `ImportMessage` (`notes/network_messages.md` 3).
//!
//! The original's exports all have one shape: the engine's four-byte header (`ExportHeader`),
//! the game's unused byte (`+0x0c`), then the class's fields copied one after another from the
//! object, little-endian, with no padding; the import copies them back in the same order. So a
//! fixed message is its type's list of field widths ([`LAYOUTS`], each read from the class's
//! export), and [`decode`] and [`encode`] are every fixed class's import and export at once.
//! Points are two words (`f32` bits) and the camera's location three.
//!
//! Six messages end in a string (`UWideString::Export`: a `u32` of the length plus two, the
//! bytes, two zeros): chat (0x5a), one game option (0x60, two words first), in-game chat
//! (0x7d), load or save (0x64) and the two
//! civilization upgrade messages (0x7e, 0x7f, with a counted list of `u16` before the string).
//! [`decode_text`] and [`encode_text`] read and write them. The packed selections are
//! `original_selection`'s, the lobby's strings `original_lobby`'s.
//!
//! Which fields mean what is the business of the readers that act on them
//! (`original_orders`); this module only moves them.

use super::original_game::{HEADER_BYTES, fixed_size};

/// The most fields one fixed message has (`EEMPathTo`: yaw, the point, four flags).
pub const FIELDS_MAX: usize = 7;
/// The most `u16` entries a civilization upgrade message carries: its count is a byte.
pub const ENTRIES_MAX: usize = 255;
/// The for-slot that means every peer.
pub const EVERYONE: u8 = 0xff;

/// A fixed message's type and its fields' widths in bytes, in wire order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub kind: u8,
    pub widths: &'static [u8],
}

const fn l(kind: u8, widths: &'static [u8]) -> Layout {
    Layout { kind, widths }
}

/// The fixed messages, ascending by type, each from its class's `ExportMessage`: edicts (0x41
/// to 0x47), tribute (0x44, five amounts and the receiver), the selection and order messages,
/// the session's, the debug ones. 0x5f (game speed, `FUN_0064a631`) is the one whose export is
/// not in the decompilation; its width is its constructor's single word.
pub const LAYOUTS: [Layout; 90] = [
    l(0x41, &[2]),
    l(0x42, &[2, 1, 1]),
    l(0x43, &[2, 2, 2, 1]),
    l(0x44, &[4, 4, 4, 4, 4, 1]),
    l(0x46, &[2]),
    l(0x47, &[2, 2]),
    l(0x48, &[4]),
    l(0x49, &[4]),
    l(0x4a, &[4]),
    l(0x4b, &[]),
    l(0x4c, &[4, 1]),
    l(0x4d, &[4, 4, 4, 1, 1, 1, 1]),
    l(0x51, &[4, 1]),
    l(0x52, &[4, 4, 1]),
    l(0x53, &[4, 4, 1, 1]),
    l(0x54, &[1]),
    l(0x55, &[]),
    l(0x56, &[4, 4, 4, 1]),
    l(0x57, &[4, 1]),
    l(0x58, &[]),
    l(0x59, &[4, 4, 4, 4, 4, 4]),
    l(0x5c, &[1]),
    l(0x5d, &[1, 4]),
    l(0x5e, &[1, 1, 1]),
    l(0x5f, &[4]),
    l(0x61, &[4]),
    l(0x62, &[]),
    l(0x63, &[]),
    l(0x65, &[4, 4]),
    l(0x66, &[4, 4, 4, 4, 1]),
    l(0x67, &[4, 4, 1]),
    l(0x68, &[4, 4, 4]),
    l(0x6b, &[4, 4, 4, 1]),
    l(0x6c, &[]),
    l(0x6d, &[1]),
    l(0x6e, &[4, 4, 4]),
    l(0x6f, &[4]),
    l(0x70, &[4, 1]),
    l(0x71, &[4, 1]),
    l(0x72, &[4, 4]),
    l(0x73, &[4]),
    l(0x74, &[4]),
    l(0x75, &[4, 4, 4, 4, 4]),
    l(0x76, &[4]),
    l(0x77, &[4, 4]),
    l(0x78, &[4, 1]),
    l(0x79, &[]),
    l(0x7a, &[1, 4]),
    l(0x7b, &[4, 4, 1]),
    l(0x7c, &[1, 1]),
    l(0x80, &[4, 4, 4, 4, 1]),
    l(0x81, &[4]),
    l(0x82, &[1]),
    l(0x83, &[1]),
    l(0x84, &[1, 1]),
    l(0x85, &[4, 4]),
    l(0x86, &[4, 4, 4, 4, 4]),
    l(0x87, &[]),
    l(0x88, &[4]),
    l(0x89, &[4]),
    l(0x8a, &[]),
    l(0x8b, &[4, 4]),
    l(0x8c, &[1]),
    l(0x8d, &[1]),
    l(0x8e, &[1]),
    l(0x8f, &[4, 1]),
    l(0x90, &[4, 1]),
    l(0x91, &[]),
    l(0x92, &[4]),
    l(0x93, &[1]),
    l(0x94, &[4, 4]),
    l(0x95, &[4, 4, 1]),
    l(0x97, &[1]),
    l(0x98, &[1, 1]),
    l(0x99, &[4, 4]),
    l(0x9a, &[4]),
    l(0x9b, &[4, 4, 4, 1]),
    l(0x9c, &[4, 4]),
    l(0x9e, &[4]),
    l(0x9f, &[4, 4]),
    l(0xa0, &[4, 4, 4]),
    l(0xa1, &[4]),
    l(0xa2, &[4, 1]),
    l(0xa3, &[]),
    l(0xa4, &[]),
    l(0xa5, &[]),
    l(0xa6, &[4, 4]),
    l(0xa7, &[1]),
    l(0xa8, &[2, 1]),
    l(0xaa, &[4, 4, 4, 4]),
];

/// The messages that end in a string, and the fixed fields before it (the civilization upgrade
/// messages' list of entries comes between).
pub const CHAT: Layout = l(0x5a, &[1]);
pub const IN_GAME_CHAT: Layout = l(0x7d, &[]);
pub const GAME_OPTION: Layout = l(0x60, &[4, 4]);
pub const LOAD_OR_SAVE: Layout = l(0x64, &[1, 1, 4, 4, 1, 4]);
pub const CIV_UPGRADES_REQUESTED: Layout = l(0x7e, &[1, 4]);
pub const CIV_UPGRADES_PURCHASED: Layout = l(0x7f, &[1, 4]);
const TEXT_LAYOUTS: [Layout; 6] =
    [CHAT, GAME_OPTION, LOAD_OR_SAVE, IN_GAME_CHAT, CIV_UPGRADES_REQUESTED, CIV_UPGRADES_PURCHASED];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Shorter than its layout, or a string's count past the message.
    Truncated,
    /// A type with no layout here.
    Kind,
    /// More fields or entries than the layout takes, or a value wider than its field.
    Range,
}

/// One message's header and fixed fields: a field narrower than a word holds its low bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fields {
    pub kind: u8,
    /// The slot it is for, [`EVERYONE`] for all.
    pub for_slot: u8,
    /// The originating slot, whose player `Execute` acts for.
    pub from_slot: u8,
    pub values: [u32; FIELDS_MAX],
    pub count: u8,
}

impl Fields {
    /// A message of `kind` from `from_slot` for everyone, with `values` as its fields.
    pub fn new(kind: u8, from_slot: u8, values: &[u32]) -> Result<Fields, Error> {
        if values.len() > FIELDS_MAX {
            return Err(Error::Range);
        }
        let mut fields = Fields {
            kind,
            for_slot: EVERYONE,
            from_slot,
            values: [0; FIELDS_MAX],
            count: u8::try_from(values.len()).expect("at most seven"),
        };
        fields.values[..values.len()].copy_from_slice(values);
        assert_eq!(fields.values(), values, "the fields given");
        assert!(fields.values[values.len()..].iter().all(|v| *v == 0), "unused fields zero");
        Ok(fields)
    }

    /// The fields in use.
    pub fn values(&self) -> &[u32] {
        let count = usize::from(self.count);
        assert!(count <= FIELDS_MAX, "a bounded field count");
        assert!(self.values.len() == FIELDS_MAX, "a fixed array");
        &self.values[..count]
    }
}

/// The widths of a fixed message's fields, if `kind` is one.
pub fn layout(kind: u8) -> Option<&'static [u8]> {
    let found = LAYOUTS.binary_search_by_key(&kind, |entry| entry.kind).ok();
    let widths = found.map(|at| LAYOUTS[at].widths);
    assert!(found.is_none_or(|at| LAYOUTS[at].kind == kind), "the entry asked for");
    assert!(widths.is_none_or(|w| w.len() <= FIELDS_MAX), "within the fields kept");
    widths
}

/// The fixed fields of `widths` read from `message` at `at`, into `fields`; the offset past
/// them.
fn read_fields(
    message: &[u8],
    mut at: usize,
    widths: &[u8],
    fields: &mut Fields,
) -> Result<usize, Error> {
    assert!(widths.len() <= FIELDS_MAX, "within the fields kept");
    for (value, width) in fields.values.iter_mut().zip(widths) {
        let width = usize::from(*width);
        let bytes = message.get(at..at + width).ok_or(Error::Truncated)?;
        let mut word = [0u8; 4];
        word[..width].copy_from_slice(bytes);
        *value = u32::from_le_bytes(word);
        at += width;
    }
    fields.count = u8::try_from(widths.len()).expect("at most seven");
    assert!(at <= message.len(), "within the message");
    Ok(at)
}

/// A message's header: type, for-slot and origin, the fields still empty.
fn header(message: &[u8]) -> Result<Fields, Error> {
    let bytes = message.get(..HEADER_BYTES as usize).ok_or(Error::Truncated)?;
    let fields = Fields {
        kind: bytes[1],
        for_slot: bytes[2],
        from_slot: bytes[3],
        values: [0; FIELDS_MAX],
        count: 0,
    };
    assert_eq!(fields.kind, message[1], "the type at byte 1");
    assert!(message.len() >= HEADER_BYTES as usize, "a whole header");
    Ok(fields)
}

/// Reads a fixed message: its header and fields (each class's `ImportMessage`). Bytes past the
/// layout are not this message's.
pub fn decode(message: &[u8]) -> Result<Fields, Error> {
    let mut fields = header(message)?;
    let widths = layout(fields.kind).ok_or(Error::Kind)?;
    let end = read_fields(message, HEADER_BYTES as usize, widths, &mut fields)?;
    assert_eq!(
        u32::try_from(end).ok(),
        fixed_size(fields.kind),
        "the layout spans the size the size table gives"
    );
    assert_eq!(usize::from(fields.count), widths.len(), "a value per field");
    Ok(fields)
}

/// Writes the header for `fields` into `out`: the engine flag 0, the type, the for-slot, the
/// origin, and the game's byte 0.
fn write_header(fields: &Fields, out: &mut [u8]) -> Result<usize, Error> {
    let bytes = out.get_mut(..HEADER_BYTES as usize).ok_or(Error::Truncated)?;
    bytes.copy_from_slice(&[0, fields.kind, fields.for_slot, fields.from_slot, 0]);
    assert_eq!(out[1], fields.kind, "the type at byte 1");
    assert_eq!(out[4], 0, "the unused game byte");
    Ok(HEADER_BYTES as usize)
}

/// Writes `values` at `widths` into `out` from `at`; the offset past them. A value wider than
/// its field is refused.
fn write_fields(
    out: &mut [u8],
    mut at: usize,
    widths: &[u8],
    values: &[u32],
) -> Result<usize, Error> {
    if values.len() != widths.len() {
        return Err(Error::Range);
    }
    for (value, width) in values.iter().zip(widths) {
        let width = usize::from(*width);
        if width < 4 && *value >> (8 * width) != 0 {
            return Err(Error::Range);
        }
        let target = out.get_mut(at..at + width).ok_or(Error::Truncated)?;
        target.copy_from_slice(&value.to_le_bytes()[..width]);
        at += width;
    }
    assert!(at <= out.len(), "within the buffer");
    assert!(widths.iter().all(|w| matches!(w, 1 | 2 | 4)), "bytes, halves and words");
    Ok(at)
}

/// Writes a fixed message into `out` (each class's `ExportMessage`): its size.
pub fn encode(fields: &Fields, out: &mut [u8]) -> Result<u32, Error> {
    let widths = layout(fields.kind).ok_or(Error::Kind)?;
    let at = write_header(fields, out)?;
    let end = write_fields(out, at, widths, fields.values())?;
    let size = u32::try_from(end).expect("a short message");
    assert_eq!(Some(size), fixed_size(fields.kind), "the size the original asserts");
    assert_eq!(super::original_game::size(out), Ok(size), "the size table agrees");
    Ok(size)
}

/// A message that ends in a string: its header and fixed fields, the civilization upgrades'
/// entries (raw, two bytes each, little-endian), and the string's bytes without its two zeros.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text<'a> {
    pub fields: Fields,
    pub entries: &'a [u8],
    pub text: &'a [u8],
}

impl Text<'_> {
    /// The `n`th `u16` entry.
    pub fn entry(&self, n: usize) -> Option<u16> {
        let pair = self.entries.get(2 * n..2 * n + 2)?;
        assert_eq!(pair.len(), 2, "a whole entry");
        assert!(self.entries.len() % 2 == 0, "whole entries");
        Some(u16::from_le_bytes([pair[0], pair[1]]))
    }
}

/// The layout of a message that ends in a string, if `kind` is one.
fn text_layout(kind: u8) -> Option<Layout> {
    let found = TEXT_LAYOUTS.iter().find(|entry| entry.kind == kind).copied();
    assert!(found.is_none_or(|entry| entry.kind == kind), "the entry asked for");
    assert!(found.is_none_or(|entry| layout(entry.kind).is_none()), "not a fixed one too");
    found
}

/// Reads a message that ends in a string (`EEMChat`, `EEMGameOptions`, `EEMInGameChat`, `EEMLoadOrSaveGame` and
/// `EEMCivUpgrades` `ImportMessage`).
pub fn decode_text(message: &[u8]) -> Result<Text<'_>, Error> {
    let mut fields = header(message)?;
    let layout = text_layout(fields.kind).ok_or(Error::Kind)?;
    let mut at = read_fields(message, HEADER_BYTES as usize, layout.widths, &mut fields)?;
    let mut entries: &[u8] = &[];
    if matches!(fields.kind, 0x7e | 0x7f) {
        let count = usize::from(*message.get(at).ok_or(Error::Truncated)?);
        entries = message.get(at + 1..at + 1 + 2 * count).ok_or(Error::Truncated)?;
        at += 1 + 2 * count;
    }
    let length = message.get(at..at + 4).ok_or(Error::Truncated)?;
    let length = u32::from_le_bytes([length[0], length[1], length[2], length[3]]);
    // The count is the string's length plus its two zeros.
    let text_bytes = length.checked_sub(2).ok_or(Error::Range)?;
    let start = at + 4;
    let end = start.checked_add(crate::index(text_bytes)).ok_or(Error::Truncated)?;
    let text = message.get(start..end).ok_or(Error::Truncated)?;
    if message.get(end..end + 2).is_none() {
        return Err(Error::Truncated);
    }
    assert_eq!(text.len(), crate::index(text_bytes), "the whole string");
    assert!(entries.len() % 2 == 0, "whole entries");
    Ok(Text { fields, entries, text })
}

/// Writes a message that ends in a string (the four classes' `ExportMessage`): the header, the
/// fixed fields, for the civilization upgrades a byte count and the `entries`, then `text` as
/// `UWideString::Export` writes it. Its size.
pub fn encode_text(
    fields: &Fields,
    entries: &[u16],
    text: &[u8],
    out: &mut [u8],
) -> Result<u32, Error> {
    let layout = text_layout(fields.kind).ok_or(Error::Kind)?;
    let upgrades = matches!(fields.kind, 0x7e | 0x7f);
    if entries.len() > ENTRIES_MAX || (!upgrades && !entries.is_empty()) {
        return Err(Error::Range);
    }
    if text.contains(&0) || text.len() > crate::index(u32::MAX - 6) {
        return Err(Error::Range);
    }
    let mut at = write_header(fields, out)?;
    at = write_fields(out, at, layout.widths, fields.values())?;
    if upgrades {
        *out.get_mut(at).ok_or(Error::Truncated)? = u8::try_from(entries.len()).expect("checked");
        at += 1;
        for entry in entries {
            out.get_mut(at..at + 2).ok_or(Error::Truncated)?.copy_from_slice(&entry.to_le_bytes());
            at += 2;
        }
    }
    let length = u32::try_from(text.len()).expect("checked") + 2;
    let end = at + 4 + text.len() + 2;
    let target = out.get_mut(at..end).ok_or(Error::Truncated)?;
    target[..4].copy_from_slice(&length.to_le_bytes());
    target[4..4 + text.len()].copy_from_slice(text);
    target[4 + text.len()..].copy_from_slice(&[0, 0]);
    let size = u32::try_from(end).map_err(|_| Error::Range)?;
    assert_eq!(super::original_game::size(out), Ok(size), "the size the count gives");
    assert_eq!(out[end - 1], 0, "two zeros last");
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::original_game::{FIXED_KINDS, FIXED_SIZES};

    /// The layouts are the size table's types, in order, and each spans exactly its type's size:
    /// five header bytes and its fields, as every export asserts.
    #[test]
    fn layouts_span_the_size_table() {
        assert_eq!(LAYOUTS.len(), FIXED_KINDS.len());
        for ((entry, kind), size) in LAYOUTS.iter().zip(FIXED_KINDS).zip(FIXED_SIZES) {
            assert_eq!(entry.kind, kind);
            let fields: u32 = entry.widths.iter().map(|w| u32::from(*w)).sum();
            assert_eq!(HEADER_BYTES + fields, u32::from(size), "type {kind:#x}");
            assert!(entry.widths.iter().all(|w| matches!(w, 1 | 2 | 4)));
        }
        assert!(LAYOUTS.windows(2).all(|pair| pair[0].kind < pair[1].kind), "sorted");
    }

    /// Every fixed message writes and reads back with distinct values in each field; the
    /// header carries the type, the for-slot and the origin, and the game byte is 0.
    #[test]
    fn every_fixed_message_round_trips() {
        let mut out = [0u8; 64];
        for entry in &LAYOUTS {
            let mut values = [0u32; FIELDS_MAX];
            for ((value, width), n) in values.iter_mut().zip(entry.widths).zip(1u32..) {
                *value = match width {
                    1 => n,
                    2 => 0x100 + n,
                    _ => 0x0102_0300 + n,
                };
            }
            let fields = Fields::new(entry.kind, 3, &values[..entry.widths.len()]).unwrap();
            let size = encode(&fields, &mut out).unwrap();
            assert_eq!(out[..5], [0, entry.kind, 0xff, 3, 0]);
            assert_eq!(decode(&out[..crate::index(size)]), Ok(fields));
            let cut = crate::index(size) - 1;
            assert!(size == 5 || decode(&out[..cut]) == Err(Error::Truncated));
        }
    }

    /// A tribute's layout is the original's: five words, food, gold, iron, stone, wood, then
    /// the receiver's byte (`EEMPayTribute::ImportMessage` 004ba612); a value wider than its
    /// field, a wrong field count and an unknown type are refused.
    #[test]
    fn fields_have_the_exports_widths() {
        let mut out = [0u8; 64];
        let tribute = Fields::new(0x44, 1, &[10, 20, 30, 40, 50, 2]).unwrap();
        assert_eq!(encode(&tribute, &mut out), Ok(26));
        assert_eq!(out[5..9], 10u32.to_le_bytes());
        assert_eq!(out[21..26], [50, 0, 0, 0, 2]);
        let wide = Fields::new(0x8c, 1, &[256]).unwrap();
        assert_eq!(encode(&wide, &mut out), Err(Error::Range));
        let short = Fields::new(0x4c, 1, &[5]).unwrap();
        assert_eq!(encode(&short, &mut out), Err(Error::Range));
        let unknown = Fields::new(0x45, 1, &[]).unwrap();
        assert_eq!(encode(&unknown, &mut out), Err(Error::Kind));
        assert_eq!(decode(&[0, 0x45, 0, 0, 0]), Err(Error::Kind));
        assert_eq!(encode(&tribute, &mut out[..20]), Err(Error::Truncated));
    }

    /// The string messages: in-game chat is the header and the string, chat a byte first, load
    /// or save fifteen bytes of fields first, the civilization upgrades a byte, a word and a
    /// counted list of `u16`; each string a count of its length plus two, the bytes, two zeros.
    /// They split by the size table and read back; a count past the message is refused.
    #[test]
    fn string_messages_round_trip() {
        let mut out = [0u8; 64];
        let chat = Fields::new(0x7d, 2, &[]).unwrap();
        assert_eq!(encode_text(&chat, &[], b"gg", &mut out), Ok(13));
        assert_eq!(out[..13], [0, 0x7d, 0xff, 2, 0, 4, 0, 0, 0, b'g', b'g', 0, 0]);
        let read = decode_text(&out[..13]).unwrap();
        assert_eq!((read.fields, read.text), (chat, &b"gg"[..]));
        let line = Fields::new(0x5a, 2, &[1]).unwrap();
        assert_eq!(encode_text(&line, &[], b"hi", &mut out), Ok(14));
        assert_eq!(decode_text(&out[..14]).unwrap().text, b"hi");
        let option = Fields::new(0x60, 0, &[10, 1]).unwrap();
        assert_eq!(encode_text(&option, &[], b"", &mut out), Ok(19));
        assert_eq!(decode_text(&out[..19]).unwrap().fields, option);
        let save = Fields::new(0x64, 0, &[1, 0, 7, 8, 1, 9]).unwrap();
        assert_eq!(encode_text(&save, &[], b"a.sav", &mut out), Ok(24 + 7));
        assert_eq!(decode_text(&out[..31]).unwrap().fields, save);
        let upgrades = Fields::new(0x7f, 4, &[3, 1000]).unwrap();
        let size = encode_text(&upgrades, &[0x0102, 0x0304], b"", &mut out).unwrap();
        assert_eq!(size, 15 + 4 + 2);
        let read = decode_text(&out[..crate::index(size)]).unwrap();
        assert_eq!(
            (read.entry(0), read.entry(1), read.entry(2)),
            (Some(0x0102), Some(0x0304), None)
        );
        assert_eq!(read.fields, upgrades);
        assert_eq!(decode_text(&out[..crate::index(size) - 1]), Err(Error::Truncated));
        assert_eq!(encode_text(&chat, &[1], b"", &mut out), Err(Error::Range), "no entries");
        assert_eq!(encode_text(&chat, &[], b"a\0", &mut out), Err(Error::Range), "no zeros");
    }
}

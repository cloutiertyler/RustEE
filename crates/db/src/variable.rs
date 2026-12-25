//! Tables whose records are not all one size. Each is split into typed pieces: runs of
//! same-sized structs (which schemas describe like any fixed table, as `<table>.<kind>`) and
//! the variable-length parts between them.
//!
//! Framing is all a framer does: it proves where every byte belongs, consuming the file
//! exactly, and leaves the meaning of each piece to its schema.

use crate::{Error, Record, read_u32};

/// One piece of a variable table: its kind, its position among pieces of that kind, and its
/// bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece<'a> {
    pub kind: &'static str,
    pub record: Record<'a>,
}

/// Splits `bytes`, the contents of `file_name`, into pieces, in file order. Returns how many.
pub fn frame(
    file_name: &str,
    bytes: &[u8],
    found: &mut dyn FnMut(Piece<'_>),
) -> Result<u32, Error> {
    assert!(!file_name.is_empty());
    if u32::try_from(bytes.len()).map_or(true, |length| length > crate::FILE_BYTES_MAX) {
        return Err(Error::TooLarge);
    }
    let mut yielded: u32 = 0;
    let mut counting = |piece: Piece<'_>| {
        yielded += 1;
        found(piece);
    };
    let table = TABLES.iter().find(|t| t.file_name.eq_ignore_ascii_case(file_name));
    let count = (table.ok_or(Error::Unsupported)?.framer)(bytes, &mut counting)?;
    // A counted table can be empty, so zero pieces is a valid frame, not a broken invariant.
    assert!(
        crate::index(count) <= bytes.len(),
        "each record has a fixed block, so pieces never outnumber bytes"
    );
    assert_eq!(count, yielded, "a framer's count is the pieces it yielded");
    Ok(count)
}

type Framer = fn(&[u8], &mut dyn FnMut(Piece<'_>)) -> Result<u32, Error>;

/// A variable table: its file, the kinds of piece it yields, and its framer.
struct VariableTable {
    file_name: &'static str,
    kinds: &'static [&'static str],
    framer: Framer,
}

const TABLES: [VariableTable; 8] = [
    VariableTable { file_name: "dbtechtree.dat", kinds: &TECH_TREE_KINDS, framer: tech_tree },
    VariableTable { file_name: "dbevents.dat", kinds: &["event", "event_effects"], framer: events },
    VariableTable { file_name: "dbeffects.dat", kinds: &["effect"], framer: effects },
    VariableTable { file_name: "dbsounds.dat", kinds: &["sound_path", "sound"], framer: sounds },
    VariableTable { file_name: "dbgraphics.dat", kinds: &GRAPHIC_KINDS, framer: graphics },
    VariableTable {
        file_name: "dbterrain.dat",
        kinds: &["terrain_texture_path", "terrain"],
        framer: terrain,
    },
    VariableTable {
        file_name: "dbterraingraytextures.dat",
        kinds: &["gray_texture_path", "gray_texture"],
        framer: gray_textures,
    },
    VariableTable { file_name: "dbrandommap.dat", kinds: &["terrain_band"], framer: random_map },
];

/// The size of every piece of a fixed-size kind, or `None` for strings and lists.
pub fn kind_bytes(file_name: &str, kind: &str) -> Option<u32> {
    assert!(!kind.is_empty());
    let table = TABLES.iter().find(|t| t.file_name.eq_ignore_ascii_case(file_name))?;
    let size = match (table.file_name, kind) {
        ("dbtechtree.dat", "epoch" | "tech") => TECH_BLOCK_BYTES,
        ("dbevents.dat", "event") => EVENT_BLOCK_BYTES,
        ("dbeffects.dat", "effect") => EFFECT_BYTES,
        ("dbsounds.dat", "sound") => SOUND_BLOCK_BYTES,
        ("dbgraphics.dat", "graphic") => GRAPHIC_BLOCK_BYTES,
        ("dbterrain.dat", "terrain") => TERRAIN_BLOCK_BYTES,
        ("dbterraingraytextures.dat", "gray_texture") => GRAY_TEXTURE_BLOCK_BYTES,
        ("dbrandommap.dat", "terrain_band") => TERRAIN_BAND_BYTES,
        _ => return None,
    };
    assert!(kinds(file_name).contains(&kind), "a sized kind is one the framer yields");
    assert_eq!(size % 4, 0, "blocks are word-aligned structs");
    Some(size)
}

/// The kinds each variable table's framer yields.
pub fn kinds(file_name: &str) -> &'static [&'static str] {
    assert!(!file_name.is_empty());
    let table = TABLES.iter().find(|t| t.file_name.eq_ignore_ascii_case(file_name));
    let kinds = table.map_or(&[][..], |t| t.kinds);
    assert!(kinds.iter().all(|k| !k.is_empty()));
    kinds
}

/// The tech tree's 14 epochs, as loaded by `FUN_005bb41b`: each epoch is a tech count, the
/// epoch's own 264-byte block and a `u32` list (`FUN_005bd6a8`), then that many techs, each
/// a 264-byte block and a `u32` list (`FUN_005bec77`). Epochs and techs share the block layout.
pub const EPOCH_COUNT: u32 = 14;
pub const TECH_BLOCK_BYTES: u32 = 264;
/// No epoch holds more techs than this; the largest holds 920.
pub const TECHS_PER_EPOCH_MAX: u32 = 4096;
/// No list is longer than this; the longest in the shipped data holds 3.
pub const LIST_LENGTH_MAX: u32 = 256;
const TECH_TREE_KINDS: [&str; 4] = ["epoch", "epoch_list", "tech", "tech_list"];

const _: () = assert!(TECH_BLOCK_BYTES % 4 == 0);

/// Reads bytes in order, failing cleanly at the end.
struct Cursor<'a> {
    bytes: &'a [u8],
    offset: u32,
}

impl<'a> Cursor<'a> {
    fn word(&mut self) -> Result<u32, Error> {
        let before = self.offset;
        let value = read_u32(self.bytes, self.offset).ok_or(Error::Truncated)?;
        self.offset += 4;
        assert!(crate::index(self.offset) <= self.bytes.len());
        assert_eq!(self.offset, before + 4);
        Ok(value)
    }

    fn take(&mut self, length: u32) -> Result<Record<'a>, Error> {
        let end = self.offset.checked_add(length).ok_or(Error::Truncated)?;
        let bytes = self.bytes.get(crate::index(self.offset)..crate::index(end));
        let bytes = bytes.ok_or(Error::Truncated)?;
        self.offset = end;
        assert_eq!(bytes.len(), crate::index(length));
        assert!(crate::index(self.offset) <= self.bytes.len());
        Ok(Record { bytes })
    }

    /// A `u32` count, then that many `u32`s.
    fn list(&mut self) -> Result<Record<'a>, Error> {
        let length = self.word()?;
        if length > LIST_LENGTH_MAX {
            return Err(Error::Malformed);
        }
        assert!(length <= LIST_LENGTH_MAX, "so length * 4 cannot overflow");
        let list = self.take(length * 4)?;
        assert_eq!(list.bytes.len() % 4, 0);
        assert_eq!(list.bytes.len(), crate::index(length) * 4);
        Ok(list)
    }
}

fn tech_tree(bytes: &[u8], found: &mut dyn FnMut(Piece<'_>)) -> Result<u32, Error> {
    let mut cursor = Cursor { bytes, offset: 0 };
    let mut pieces: u32 = 0;
    for _ in 0..EPOCH_COUNT {
        let techs = cursor.word()?;
        if techs > TECHS_PER_EPOCH_MAX {
            return Err(Error::Malformed);
        }
        found(Piece { kind: "epoch", record: cursor.take(TECH_BLOCK_BYTES)? });
        found(Piece { kind: "epoch_list", record: cursor.list()? });
        for _ in 0..techs {
            found(Piece { kind: "tech", record: cursor.take(TECH_BLOCK_BYTES)? });
            found(Piece { kind: "tech_list", record: cursor.list()? });
        }
        pieces += 2 + 2 * techs;
    }
    if crate::index(cursor.offset) != bytes.len() {
        return Err(Error::Malformed);
    }
    assert!(pieces >= 2 * EPOCH_COUNT);
    assert!(pieces <= 2 * EPOCH_COUNT * (1 + TECHS_PER_EPOCH_MAX));
    assert_eq!(crate::index(cursor.offset), bytes.len(), "every byte belongs to a piece");
    Ok(pieces)
}

/// `dbevents` and `dbeffects` are loaded together by `FUN_005b9f42`. Events are a fixed 1,500
/// with no header: each a 108-byte block (a 100-byte name, an id, and at 0x68 a count) and then
/// that many `u32` effect positions. Effects are a fixed 2,000 records of 68 bytes, read in one
/// call, also with no header.
pub const EVENT_COUNT: u32 = 1500;
pub const EVENT_BLOCK_BYTES: u32 = 108;
const EVENT_EFFECT_COUNT_OFFSET: u32 = 0x68;
pub const EFFECT_COUNT: u32 = 2000;
pub const EFFECT_BYTES: u32 = 68;

const _: () = assert!(EVENT_EFFECT_COUNT_OFFSET + 4 == EVENT_BLOCK_BYTES);
const _: () = assert!(EFFECT_COUNT * EFFECT_BYTES == 136_000);

fn events(bytes: &[u8], found: &mut dyn FnMut(Piece<'_>)) -> Result<u32, Error> {
    let mut cursor = Cursor { bytes, offset: 0 };
    for _ in 0..EVENT_COUNT {
        let event = cursor.take(EVENT_BLOCK_BYTES)?;
        let effects = event.u32_at(EVENT_EFFECT_COUNT_OFFSET).ok_or(Error::Truncated)?;
        if effects > LIST_LENGTH_MAX {
            return Err(Error::Malformed);
        }
        assert!(effects <= LIST_LENGTH_MAX, "so the list length cannot overflow");
        found(Piece { kind: "event", record: event });
        let list = cursor.take(effects * 4)?;
        assert_eq!(list.bytes.len(), crate::index(effects) * 4);
        found(Piece { kind: "event_effects", record: list });
    }
    if crate::index(cursor.offset) != bytes.len() {
        return Err(Error::Malformed);
    }
    assert_eq!(crate::index(cursor.offset), bytes.len(), "every byte belongs to a piece");
    Ok(2 * EVENT_COUNT)
}

fn effects(bytes: &[u8], found: &mut dyn FnMut(Piece<'_>)) -> Result<u32, Error> {
    if bytes.len() != crate::index(EFFECT_COUNT * EFFECT_BYTES) {
        return Err(Error::Malformed);
    }
    let mut cursor = Cursor { bytes, offset: 0 };
    for _ in 0..EFFECT_COUNT {
        found(Piece { kind: "effect", record: cursor.take(EFFECT_BYTES)? });
        assert_eq!(cursor.offset % EFFECT_BYTES, 0, "effects are back to back");
    }
    assert_eq!(crate::index(cursor.offset), bytes.len());
    Ok(EFFECT_COUNT)
}

/// Strings are stored as `UString::Load` reads them: a `u32` length, then that many bytes, with
/// no terminator. The game cuts a string at its first NUL; the piece keeps every stored byte.
pub const STRING_BYTES_MAX: u32 = 4096;
/// The most records a counted table holds; dbsounds has 965 and dbgraphics 858.
const COUNTED_RECORDS_MAX: u32 = 1 << 16;

impl<'a> Cursor<'a> {
    fn string(&mut self) -> Result<Record<'a>, Error> {
        let length = self.word()?;
        if length > STRING_BYTES_MAX {
            return Err(Error::Malformed);
        }
        let text = self.take(length)?;
        assert!(text.bytes.len() <= crate::index(STRING_BYTES_MAX));
        assert_eq!(text.bytes.len(), crate::index(length));
        Ok(text)
    }

    /// A leading record count, bounded.
    fn count(&mut self) -> Result<u32, Error> {
        let count = self.word()?;
        if count > COUNTED_RECORDS_MAX {
            return Err(Error::TooManyRecords);
        }
        assert!(count <= COUNTED_RECORDS_MAX);
        Ok(count)
    }
}

/// `dbsounds`, loaded by `FUN_004d4840`: a count, then per sound its file path (a string) and
/// a 132-byte block. Empty records stay in place, so positions are the sounds' indexes.
pub const SOUND_BLOCK_BYTES: u32 = 132;

fn sounds(bytes: &[u8], found: &mut dyn FnMut(Piece<'_>)) -> Result<u32, Error> {
    let pieces = strings_and_blocks(bytes, ["sound_path", "sound"], SOUND_BLOCK_BYTES, found)?;
    assert_eq!(pieces % 2, 0, "every sound has its path");
    Ok(pieces)
}

/// `dbgraphics`, loaded by `FUN_004d1c66`: a count, then per graphic 33 strings and a 716-byte
/// block. The strings are its name, model and texture, 14 animations' texture and model (in
/// that order, alternating), an extra model and a shadow texture. Empty records (id 0) stay in
/// place, so positions are the graphics' indexes.
pub const GRAPHIC_BLOCK_BYTES: u32 = 716;
pub const GRAPHIC_ANIMATION_COUNT: u32 = 14;
const GRAPHIC_KINDS: [&str; 8] = [
    "graphic_name",
    "graphic_model",
    "graphic_texture",
    "graphic_animation_texture",
    "graphic_animation_model",
    "graphic_extra_model",
    "graphic_shadow_texture",
    "graphic",
];

fn graphics(bytes: &[u8], found: &mut dyn FnMut(Piece<'_>)) -> Result<u32, Error> {
    let mut cursor = Cursor { bytes, offset: 0 };
    let count = cursor.count()?;
    for _ in 0..count {
        for kind in &GRAPHIC_KINDS[..3] {
            found(Piece { kind, record: cursor.string()? });
        }
        for _ in 0..GRAPHIC_ANIMATION_COUNT {
            found(Piece { kind: "graphic_animation_texture", record: cursor.string()? });
            found(Piece { kind: "graphic_animation_model", record: cursor.string()? });
        }
        found(Piece { kind: "graphic_extra_model", record: cursor.string()? });
        found(Piece { kind: "graphic_shadow_texture", record: cursor.string()? });
        let before = cursor.offset;
        found(Piece { kind: "graphic", record: cursor.take(GRAPHIC_BLOCK_BYTES)? });
        assert_eq!(cursor.offset, before + GRAPHIC_BLOCK_BYTES);
    }
    if crate::index(cursor.offset) != bytes.len() {
        return Err(Error::Malformed);
    }
    let per_graphic = 3 + 2 * GRAPHIC_ANIMATION_COUNT + 3;
    assert_eq!(per_graphic, 34, "33 strings and the block");
    Ok(per_graphic * count)
}

/// A count, then per record a string and a fixed block: the shape of `dbsounds`, `dbterrain`
/// (`FUN_004d54a0`, 204-byte blocks) and `dbterraingraytextures` (120-byte blocks, which no
/// code in either game reads; its shape is the data's).
fn strings_and_blocks(
    bytes: &[u8],
    kinds: [&'static str; 2],
    block_bytes: u32,
    found: &mut dyn FnMut(Piece<'_>),
) -> Result<u32, Error> {
    assert!(block_bytes > 0 && block_bytes % 4 == 0);
    let mut cursor = Cursor { bytes, offset: 0 };
    let count = cursor.count()?;
    assert_ne!(kinds[0], kinds[1]);
    for _ in 0..count {
        found(Piece { kind: kinds[0], record: cursor.string()? });
        found(Piece { kind: kinds[1], record: cursor.take(block_bytes)? });
    }
    if crate::index(cursor.offset) != bytes.len() {
        return Err(Error::Malformed);
    }
    assert_eq!(crate::index(cursor.offset), bytes.len(), "every byte belongs to a piece");
    Ok(2 * count)
}

pub const TERRAIN_BLOCK_BYTES: u32 = 204;
pub const GRAY_TEXTURE_BLOCK_BYTES: u32 = 120;

fn terrain(bytes: &[u8], found: &mut dyn FnMut(Piece<'_>)) -> Result<u32, Error> {
    let kinds = ["terrain_texture_path", "terrain"];
    let pieces = strings_and_blocks(bytes, kinds, TERRAIN_BLOCK_BYTES, found)?;
    assert_eq!(pieces % 2, 0, "every terrain has its texture path");
    Ok(pieces)
}

fn gray_textures(bytes: &[u8], found: &mut dyn FnMut(Piece<'_>)) -> Result<u32, Error> {
    let kinds = ["gray_texture_path", "gray_texture"];
    let pieces = strings_and_blocks(bytes, kinds, GRAY_TEXTURE_BLOCK_BYTES, found)?;
    assert_eq!(pieces % 2, 0, "every gray texture has its path");
    Ok(pieces)
}

/// `dbrandommap`: a group count, a band count, then that many 132-byte terrain bands. The
/// game's loader (`FUN_004d4647`) reads the group count as a record count from the wrong
/// offset and discards what it reads, so this follows the data, which it accounts for exactly.
pub const TERRAIN_BAND_BYTES: u32 = 132;
const TERRAIN_BAND_GROUPS_MAX: u32 = 256;

fn random_map(bytes: &[u8], found: &mut dyn FnMut(Piece<'_>)) -> Result<u32, Error> {
    let mut cursor = Cursor { bytes, offset: 0 };
    let groups = cursor.word()?;
    let bands = cursor.count()?;
    if groups > TERRAIN_BAND_GROUPS_MAX {
        return Err(Error::Malformed);
    }
    assert!(groups <= TERRAIN_BAND_GROUPS_MAX);
    for _ in 0..bands {
        found(Piece { kind: "terrain_band", record: cursor.take(TERRAIN_BAND_BYTES)? });
    }
    if crate::index(cursor.offset) != bytes.len() {
        return Err(Error::Malformed);
    }
    assert_eq!(crate::index(cursor.offset), bytes.len(), "every byte belongs to a piece");
    assert_eq!(u64::from(cursor.offset), 8 + u64::from(bands) * u64::from(TERRAIN_BAND_BYTES));
    Ok(bands)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tree of 14 empty epochs frames into 28 pieces; one byte more or less does not.
    #[test]
    fn frames_a_minimal_tech_tree() {
        let epoch_bytes = 4 + TECH_BLOCK_BYTES as usize + 4;
        let bytes = [0u8; 14 * (4 + 264 + 4)];
        assert_eq!(bytes.len(), 14 * epoch_bytes);
        let mut kinds = [0u32; 2];
        let count = frame("dbtechtree.dat", &bytes, &mut |piece| {
            kinds[usize::from(piece.kind == "epoch_list")] += 1;
        });
        assert_eq!(count, Ok(28));
        assert_eq!(kinds, [14, 14]);
        assert_eq!(frame("dbtechtree.dat", &bytes[1..], &mut |_| {}), Err(Error::Truncated));
        assert_eq!(frame("dbobjects.dat", &bytes, &mut |_| {}), Err(Error::Unsupported));
    }
}

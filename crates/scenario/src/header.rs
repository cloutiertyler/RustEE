//! The header of a scenario or saved game in full (`EEPSaveGameHeader`), read as `Restore`
//! reads it and written as `Save` writes it, field for field (`notes/saved-games-format.md` 1,
//! `notes/players.md` 6):
//!
//! ```text
//! SaveHeader (0053f69d)    string name, string description, u32 major, u32 minor
//! SaveBody (0053f6e6)      string players, string date, u32 +0x4e4,
//!                          game options (EEGameOptions::Save 00525538), u32 +0x4e8,
//!                          i32 n, n x i32 chunk kinds, 7 strings (005b571e), u32 +0x4ec
//! game options             16 x player (EEGameOptionsPlayer::Save 005248d5: u32, string,
//!                          f32, 4 x u32, 3 x u8), 10 x u32, 8 x u8, 2 strings, u32 +0x3fc,
//!                          u8 +0x409, string (from format 0.200 on)
//! ```
//!
//! The crate root's `Header` keeps the fields the port reads elsewhere; this module keeps
//! every one, so a header the original wrote is written again byte for byte.

use crate::{Cursor, Error, PLAYER_SLOTS, index, writer::Writer};

/// The bytes a header takes at most: sixteen player slots, the options and seven texts, each
/// string bounded by [`crate::STRING_BYTES_MAX`].
pub const HEADER_BYTES_MAX: u32 = 1 << 21;

/// One player slot of the game options (`EEGameOptionsPlayer`, 0x38 bytes in memory), named
/// by its offsets; `notes/players.md` 6 says what is known of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OptionsPlayer<'a> {
    /// `+0`, which the loader also copies to `+4`.
    pub word_0: u32,
    /// The string at `+8`: the player's name.
    pub name: &'a [u8],
    /// `+0x1c`.
    pub float_1c: f32,
    /// `+0x20`, `+0x24`, `+0x28`, `+0x2c`.
    pub words: [u32; 4],
    /// `+0x34`, `+0x35`, `+0x36`.
    pub flags: [u8; 3],
}

/// The game options (`EEGameOptions`, 0x40c bytes in memory) as the header holds them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameOptions<'a> {
    pub players: [OptionsPlayer<'a>; PLAYER_SLOTS as usize],
    /// In file order: `+0x3d4`, `+0x3d8`, `+0x3e8` (the game variant), `+0x3dc`, `+0x3e0`
    /// (starting epoch), `+0x3e4` (ending epoch), `+0x3ec`, `+0x3f0` (population limit),
    /// `+0x3f4`, `+0x3f8`. Words 4 and 5 are written as signed.
    pub words: [u32; 10],
    /// `+0x400..+0x406` and `+0x408`; flag 0 is victory allowed.
    pub flags: [u8; 8],
    /// The two strings after the flags.
    pub strings: [&'a [u8]; 2],
    /// `+0x3fc`.
    pub word_3fc: u32,
    /// `+0x409`.
    pub flag_409: u8,
    /// The last string, which only format 0.200 and later hold.
    pub last: Option<&'a [u8]>,
}

/// Option word positions the loader checks (`EEGameOptions::Load` 0052501a).
const WORD_VARIANT: usize = 2;
const WORD_TYPE: usize = 6;

impl GameOptions<'_> {
    /// What `EEGameOptions::Load` does after reading: the word at `+0x3ec` goes back to 0 when
    /// it is not below `type_count` (the vector at `DAT_008d1f94`: the starting resources,
    /// every `dbstartingresources` record `LoadStartingResources_004d4bc3` reads, pushed by
    /// `FUN_004d4ce4`; so the word is the starting-resources choice), and the game variant
    /// (`+0x3e8`) goes back to 0 when it is not a position in the variant list with an entry
    /// (`variant_exists`).
    pub fn check_loaded(&mut self, type_count: u32, variant_exists: &dyn Fn(u32) -> bool) {
        if self.words[WORD_TYPE] >= type_count {
            self.words[WORD_TYPE] = 0;
        }
        if !variant_exists(self.words[WORD_VARIANT]) {
            self.words[WORD_VARIANT] = 0;
        }
        assert!(self.words[WORD_TYPE] < type_count || self.words[WORD_TYPE] == 0);
        assert!(variant_exists(self.words[WORD_VARIANT]) || self.words[WORD_VARIANT] == 0);
    }
}

/// A whole header, every field as the file holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SaveHeader<'a> {
    pub name: &'a [u8],
    pub description: &'a [u8],
    pub major: u32,
    pub minor: u32,
    /// The player names, joined by spaces.
    pub players: &'a [u8],
    pub date: &'a [u8],
    /// The record's `+0x4e4`.
    pub word_4e4: u32,
    pub options: GameOptions<'a>,
    /// The record's `+0x4e8`.
    pub word_4e8: u32,
    /// The chunk kinds listed, as [`SaveHeader::kinds`] reads them. A negative count reads as
    /// none, as the loader's loop runs while the index is below it.
    pub kind_count: u32,
    kinds: &'a [u8],
    /// The scenario's seven texts (`crate::Header::texts`).
    pub texts: [&'a [u8]; 7],
    /// The record's `+0x4ec`: the clock of the machine that asked for the save, in milliseconds.
    pub word_4ec: u32,
}

impl<'a> SaveHeader<'a> {
    /// The chunk kinds the header lists, in file order.
    pub fn kinds(&self) -> impl Iterator<Item = i32> + 'a {
        let mut cursor = Cursor { bytes: self.kinds, offset: 0 };
        assert_eq!(self.kinds.len(), index(4 * self.kind_count), "a word a kind");
        (0..self.kind_count).map(move |_| cursor.i32().expect("framed when read"))
    }
}

/// Reads a whole header (a file's [`crate::Scenario::header_bytes`]), which must end at its
/// last byte.
pub fn read(bytes: &[u8]) -> Result<SaveHeader<'_>, Error> {
    let mut cursor = Cursor { bytes, offset: 0 };
    let (name, description) = (cursor.string()?, cursor.string()?);
    let (major, minor) = (cursor.u32()?, cursor.u32()?);
    if major == 0 && minor < 0xc5 {
        return Err(Error::UnsupportedVersion { major, minor });
    }
    let (players, date) = (cursor.string()?, cursor.string()?);
    let word_4e4 = cursor.u32()?;
    let options = options(&mut cursor, (major, minor))?;
    let word_4e8 = cursor.u32()?;
    let kind_count = u32::try_from(cursor.i32()?.max(0)).expect("not negative");
    if kind_count > crate::CHUNK_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let kinds = cursor.take(4 * kind_count)?;
    let mut texts: [&[u8]; 7] = [&[]; 7];
    for text in &mut texts {
        *text = cursor.string()?;
    }
    let word_4ec = cursor.u32()?;
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    assert!(kind_count <= crate::CHUNK_COUNT_MAX, "bounded kinds");
    assert_eq!(index(cursor.offset), bytes.len(), "the whole header read");
    Ok(SaveHeader {
        name,
        description,
        major,
        minor,
        players,
        date,
        word_4e4,
        options,
        word_4e8,
        kind_count,
        kinds,
        texts,
        word_4ec,
    })
}

/// `EEGameOptions::Load` (0052501a): sixteen player slots, then the options, field by field.
/// The checks it makes after reading need the game's data; [`GameOptions::check_loaded`].
fn options<'a>(
    cursor: &mut Cursor<'a>,
    (major, minor): (u32, u32),
) -> Result<GameOptions<'a>, Error> {
    let blank = OptionsPlayer { word_0: 0, name: &[], float_1c: 0.0, words: [0; 4], flags: [0; 3] };
    let mut players = [blank; PLAYER_SLOTS as usize];
    for player in &mut players {
        // `EEGameOptionsPlayer::Load` (00524830).
        player.word_0 = cursor.u32()?;
        player.name = cursor.string()?;
        player.float_1c = cursor.f32()?;
        for word in &mut player.words {
            *word = cursor.u32()?;
        }
        for flag in &mut player.flags {
            *flag = cursor.u8()?;
        }
    }
    let mut words = [0u32; 10];
    for word in &mut words {
        *word = cursor.u32()?;
    }
    let mut flags = [0u8; 8];
    for flag in &mut flags {
        *flag = cursor.u8()?;
    }
    let strings = [cursor.string()?, cursor.string()?];
    let word_3fc = cursor.u32()?;
    let flag_409 = cursor.u8()?;
    let last = if major == 0 && minor < 200 { None } else { Some(cursor.string()?) };
    assert_eq!(players.len(), index(PLAYER_SLOTS), "every slot read");
    assert!(last.is_some() || major == 0 && minor < 200, "the last string from 0.200 on");
    Ok(GameOptions { players, words, flags, strings, word_3fc, flag_409, last })
}

/// Writes `header` as `EEPSaveGameHeader::Save` (0053f67e) does: `SaveHeader` (0053f69d), then
/// `SaveBody` (0053f6e6). Returns the bytes written.
pub fn write(header: &SaveHeader<'_>, out: &mut [u8]) -> Result<u32, Error> {
    let mut writer = Writer::new(out);
    writer.string(header.name)?;
    writer.string(header.description)?;
    writer.u32(header.major)?;
    writer.u32(header.minor)?;
    writer.string(header.players)?;
    writer.string(header.date)?;
    writer.u32(header.word_4e4)?;
    write_options(&mut writer, &header.options)?;
    writer.u32(header.word_4e8)?;
    writer.u32(header.kind_count)?;
    for kind in header.kinds() {
        writer.i32(kind)?;
    }
    // `SaveSevenWideStrings_005b571e`.
    for text in header.texts {
        writer.string(text)?;
    }
    writer.u32(header.word_4ec)?;
    assert!(writer.at >= 4 * 7, "the texts' lengths at least");
    assert!(writer.at > 16 * (4 * 7 + 3), "the player slots at least");
    Ok(writer.at)
}

/// `EEGameOptions::Save` (00525538), each slot by `EEGameOptionsPlayer::Save` (005248d5). The
/// last string is written when the options have one: a header of format 0.200 or later.
fn write_options(writer: &mut Writer<'_>, options: &GameOptions<'_>) -> Result<(), Error> {
    let before = writer.at;
    for player in &options.players {
        writer.u32(player.word_0)?;
        writer.string(player.name)?;
        writer.f32(player.float_1c)?;
        for word in player.words {
            writer.u32(word)?;
        }
        writer.put(&player.flags)?;
    }
    for word in options.words {
        writer.u32(word)?;
    }
    writer.put(&options.flags)?;
    writer.string(options.strings[0])?;
    writer.string(options.strings[1])?;
    writer.u32(options.word_3fc)?;
    writer.u8(options.flag_409)?;
    if let Some(last) = options.last {
        writer.string(last)?;
    }
    assert!(writer.at - before >= 16 * (4 * 7 + 3 + 1) + 4 * 10 + 8, "every slot and word");
    assert!(index(writer.at) <= writer.bytes.len(), "inside the buffer");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blank scenario's header (`crate::blank::header`) reads field by field: the version,
    /// the sixteen slots, the options words and flags, the kinds; and writes back to the same
    /// bytes. A byte more is refused.
    #[test]
    fn a_header_reads_and_writes_back() {
        let mut bytes = [0u8; 2048];
        let kinds = [crate::ChunkKind::Map, crate::ChunkKind::Players];
        let length = index(crate::blank::header(b"Test", &kinds, &mut bytes).unwrap());
        let header = read(&bytes[..length]).unwrap();
        assert_eq!((header.name, header.major, header.minor), (&b"Test"[..], 0, 231));
        assert_eq!(header.options.players[15].word_0, 4);
        assert_eq!(header.options.players[3].flags, [0, 0, 1]);
        assert_eq!(header.options.words[8], 3, "the wonders word");
        assert_eq!(header.options.flags[0], 1, "victory allowed");
        assert_eq!(header.options.last, Some(&b""[..]));
        let mut listed = header.kinds();
        assert_eq!((listed.next(), listed.next(), listed.next()), (Some(4), Some(5), None));
        let mut again = [0u8; 2048];
        let written = index(write(&header, &mut again).unwrap());
        assert_eq!(again[..written], bytes[..length], "written byte for byte");
        assert_eq!(read(&bytes[..length + 1]), Err(Error::Malformed), "a byte more");
        assert_eq!(write(&header, &mut again[..written - 1]), Err(Error::OutputSmall));
    }

    /// The loader's checks: a type word past the list and a variant without an entry go back
    /// to 0; values in range are kept.
    #[test]
    fn loaded_options_are_checked() {
        let mut bytes = [0u8; 2048];
        let length = index(crate::blank::header(b"T", &[], &mut bytes).unwrap());
        let mut options = read(&bytes[..length]).unwrap().options;
        options.words[WORD_TYPE] = 3;
        options.words[WORD_VARIANT] = 2;
        options.check_loaded(4, &|variant| variant < 3);
        assert_eq!((options.words[WORD_TYPE], options.words[WORD_VARIANT]), (3, 2), "kept");
        options.check_loaded(3, &|variant| variant != 2);
        assert_eq!((options.words[WORD_TYPE], options.words[WORD_VARIANT]), (0, 0), "reset");
    }

    /// A negative kind count lists no kind, as the loader's loop does not run.
    #[test]
    fn a_negative_kind_count_lists_none() {
        let mut bytes = [0u8; 2048];
        let length = index(crate::blank::header(b"T", &[], &mut bytes).unwrap());
        // Before the seven empty texts (a length and a NUL each) and the last word.
        let count_at = length - 4 - 7 * 5 - 4;
        bytes[count_at..count_at + 4].copy_from_slice(&(-1i32).to_le_bytes());
        let header = read(&bytes[..length]).unwrap();
        assert_eq!(header.kind_count, 0);
        assert_eq!(header.kinds().count(), 0);
    }
}

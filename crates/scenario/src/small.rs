//! The smaller chunks of a scenario or saved game (`notes/saved-games-format.md` 7): the
//! checksums (kind 1), the generic word (kind 2), the camera (kind 3), the calamities (kind 11)
//! and the environment (kind 12). Each reads to its last byte or is refused.
//!
//! Campaign scenarios hold no calamity, contagion or storm; the user's saved games hold
//! calamities and contagions, which are framed (not yet applied), and no storm either.

use crate::{
    Cursor, Error,
    persist::{self, List, record},
    writer::Writer,
};

/// The most named checksums the checksum chunk may hold; every campaign file has one.
pub const CHECKSUM_COUNT_MAX: u32 = 64;

/// The checksum chunk (kind 1, `EEPChecksum`, restored by `FUN_0053d5bd`): a verbose-mode
/// byte, then named checksums.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checksums<'a> {
    /// The byte the loader copies to the game-state record's `+0x434` (`FUN_0053db9c`);
    /// named `EEPChecksum_VerboseMode` by the strings beside the class **[likely]**.
    pub verbose: u8,
    /// The entries read: the stored count, or none when that count is zero or negative.
    pub count: u32,
    /// The count as stored, a signed word. `EEPChecksum::Restore` (0053d5bd) runs its loop
    /// only while the index is below it (`0 < count`), so a negative count loads no entry; it is
    /// kept so the chunk writes back as it was read.
    pub count_word: i32,
    entries: &'a [u8],
}

impl<'a> Checksums<'a> {
    /// The named checksums, in file order: a name (empty in every campaign file) and a word.
    pub fn entries(&self) -> impl Iterator<Item = (&'a [u8], u32)> + 'a {
        let mut cursor = Cursor { bytes: self.entries, offset: 0 };
        assert!(self.count <= CHECKSUM_COUNT_MAX, "checked by read_checksums");
        (0..self.count).map(move |_| {
            let name = cursor.string().expect("read_checksums checked it");
            assert!(name.len() < crate::index(crate::STRING_BYTES_MAX), "a bounded name");
            (name, cursor.u32().expect("read_checksums checked it"))
        })
    }
}

/// Reads the checksum chunk.
pub fn read_checksums(body: &[u8]) -> Result<Checksums<'_>, Error> {
    let mut cursor = Cursor { bytes: body, offset: 0 };
    let verbose = cursor.u8()?;
    let count_word = cursor.i32()?;
    // A count of zero or less is an empty chunk to the original's loop (0053d5bd).
    let count = u32::try_from(count_word.max(0)).expect("not negative");
    assert!(count_word <= 0 || count == count_word.unsigned_abs());
    if count > CHECKSUM_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let entries_at = cursor.offset;
    for _ in 0..count {
        cursor.string()?;
        cursor.u32()?;
    }
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    let entries = &body[crate::index(entries_at)..];
    assert_eq!(entries_at, 5, "a byte and a count");
    assert_eq!(crate::index(cursor.offset), body.len(), "the whole chunk read");
    assert!(entries.len() >= 8 * count as usize, "a length and a word each");
    Ok(Checksums { verbose, count, count_word, entries })
}

/// Writes a checksum chunk back as it was read: [`write_checksums`] for its entries, with the
/// stored count kept when it was negative (no entry follows one). Returns the bytes written.
pub fn write_checksums_read(read: &Checksums<'_>, out: &mut [u8]) -> Result<u32, Error> {
    let written = write_checksums(read.verbose, &mut read.entries(), out)?;
    if read.count_word < 0 {
        assert_eq!(read.count, 0, "a negative count holds no entry");
        out[1..5].copy_from_slice(&read.count_word.to_le_bytes());
    }
    assert!(written >= 5, "a byte and a count");
    assert_eq!(out[1..5], read.count_word.to_le_bytes(), "the stored count");
    Ok(written)
}

/// Reads the generic chunk (kind 2): one word, which the loader copies to the game-state
/// record's `+0x4e4` **[gap: its meaning; zero in 11 campaign files, up to about a million in
/// the others]**.
pub fn read_generic(body: &[u8]) -> Result<u32, Error> {
    let mut cursor = Cursor { bytes: body, offset: 0 };
    let word = cursor.u32()?;
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    assert_eq!(cursor.offset, 4, "one word");
    assert_eq!(body.len(), 4, "the whole chunk");
    Ok(word)
}

/// Reads the camera chunk (kind 3): three `f32`, which the loader copies to the game-state
/// record's `+0x414..+0x41c` when the header's last word is at least 0x43. The first two are
/// where the camera looks, in tiles of the map's `N`×`N` diamond grid (`map.rs`), inside it in
/// every campaign file **[likely]**; the third is 0.4
/// in most and negative in a few **[gap: what it is]**.
pub fn read_camera(body: &[u8]) -> Result<[f32; 3], Error> {
    let mut cursor = Cursor { bytes: body, offset: 0 };
    let camera = [cursor.f32()?, cursor.f32()?, cursor.f32()?];
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    assert_eq!(cursor.offset, 12, "three floats");
    assert_eq!(camera[0].to_bits().to_le_bytes(), body[..4], "the first float as stored");
    assert_eq!(body.len(), 12, "the whole chunk");
    Ok(camera)
}

/// The most calamities or contagions the calamities chunk may hold; saved games hold a few.
pub const CALAMITY_COUNT_MAX: u32 = 1024;
/// The most unit ids one calamity or contagion lists.
const CALAMITY_LIST_MAX: u32 = 1 << 16;
/// `EECalamity::Restore` (004a8074) after its list: the class index and the fixed fields.
const CALAMITY_TAIL_BYTES: u32 = 4 + 4 + 4 * 4 + 4 + 4 + 4 + 4 + 4 + 4 * 2 + 4 * 2 + 4 + 5;

/// What the calamities chunk holds: how many calamities are in play and how many contagions
/// spread (plagues and the like).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Calamities {
    pub calamities: u32,
    pub contagions: u32,
    /// The units the contagions list, all together.
    pub infected: u32,
}

/// Reads the calamities chunk (kind 11, `EEPCalamityHelper::Restore` 0053d1b0): an `i32`
/// count of calamities in play, each an `EECalamity` (`EECalamity::Restore` 004a8074: a
/// rectangle of four words, two points, a `list<u32>` of unit ids, a word, the class index,
/// four `f32`, two words, an `f32`, two words, two `f32`, two words, a word and five bytes);
/// then the contagion manager (`EEContagionManager::Restore` 004af5cb): a `u32` count, each a
/// calamity id and an `EEContagionHelper` (`EEContagionHelper::Restore` 004aec97, from 0.0xe7:
/// a `list<u32>` of the infected units' ids, an `i32` and two `f32`). Framed, not applied.
pub fn read_calamities(body: &[u8]) -> Result<Calamities, Error> {
    let mut cursor = Cursor { bytes: body, offset: 0 };
    let calamities = u32::try_from(cursor.i32()?.max(0)).map_err(|_| Error::Malformed)?;
    if calamities > CALAMITY_COUNT_MAX {
        return Err(Error::Malformed);
    }
    for _ in 0..calamities {
        cursor.take(16 + 12 + 12)?;
        let ids = cursor.u32()?;
        if ids > CALAMITY_LIST_MAX {
            return Err(Error::Malformed);
        }
        cursor.take(ids * 4)?;
        cursor.take(CALAMITY_TAIL_BYTES)?;
    }
    let contagions = cursor.u32()?;
    if contagions > CALAMITY_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let mut infected = 0u32;
    for _ in 0..contagions {
        cursor.u32()?;
        let ids = cursor.u32()?;
        if ids > CALAMITY_LIST_MAX {
            return Err(Error::Malformed);
        }
        cursor.take(ids * 4)?;
        cursor.take(4 + 4 + 4)?;
        infected += ids;
    }
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    assert!(calamities <= CALAMITY_COUNT_MAX && contagions <= CALAMITY_COUNT_MAX);
    assert!(cursor.offset >= 8 + calamities * (44 + CALAMITY_TAIL_BYTES), "the records read");
    Ok(Calamities { calamities, contagions, infected })
}

record! {
    /// One storm (`EEEMStorm`, 0x74 bytes; `Load` 00523847, `Save` 00523b24): the cells it
    /// covers (pairs of words, `LoadPoint2i_00417198`, into the vector at `+0x18`), the
    /// rectangle at `+0x28` (four words, `FUN_00417206`), the pairs at `+0x38` and `+0x40`, the
    /// rectangle again (both functions read and write `+0x28` twice, so a file the original
    /// wrote holds it twice and the second read is the one kept), `+0x48`, three floats
    /// `+0x54..+0x5c`, `+0x60`, `+0x64`, `+0x68`, the byte `+0x70` and `+0x6c`. What each
    /// means is **[gap]**; none is in the user's files.
    pub struct Storm<'a> {
        pub cells: List<'a, [u32; 2]>,
        pub rectangle: [u32; 4],
        pub pairs: [[u32; 2]; 2],
        pub rectangle_again: [u32; 4],
        pub word_48: i32,
        pub floats_54: [f32; 3],
        pub words_60: [u32; 2],
        pub word_68: i32,
        pub byte_70: u8,
        pub word_6c: i32,
    }
}

record! {
    /// The environment chunk (kind 12, `EEEnvironmentManager::Restore` 00524223, `Save`
    /// 005243ad): the storms (an empty list in every campaign file and saved game), then the
    /// manager's fields, named by its offsets; what each means is **[gap]**, except that the
    /// two colours read with `GEColor::Load`.
    pub struct Environment<'a> {
        pub storms: List<'a, Storm<'a>>,
        /// `+0x30`, zero in every campaign file.
        pub word_30: u32,
        /// `+0x34..+0x3c`: three small `f32` (about 1e-6).
        pub values: [f32; 3],
        /// `+0x48`: zero in all but one campaign file.
        pub word_48: u32,
        /// `+0x54`: 5,000 in every campaign file.
        pub word_54: u32,
        /// The two colours, white in every campaign file.
        pub colours: [[f32; 3]; 2],
        /// `+0x50`, read last: zero in most campaign files, an arbitrary word in the others.
        pub word_50: u32,
    }
}

/// Reads the environment chunk; it must end at its last byte.
pub fn read_environment(body: &[u8]) -> Result<Environment<'_>, Error> {
    let environment: Environment<'_> = persist::read_whole(body)?;
    let storms = environment.storms.count();
    assert!(body.len() >= 56 + 85 * crate::index(storms), "fourteen words and the storms");
    assert_eq!(environment.word_50.to_le_bytes(), body[body.len() - 4..], "+0x50 last");
    Ok(environment)
}

/// The environment chunk of a new `EEEnvironmentManager` (its constructor 00523ffc, as the
/// editor's new maps make one, 005955fe and 00596426): no storms, `+0x30` 0, the three floats
/// 1.25e-6, 1.25e-6 and 1.333e-6 (`DAT_0082c764`, `DAT_0082c760`), `+0x48` 0, `+0x54` 5,000,
/// both colours white, and `+0x50`, which the constructor never sets, 0 **[port]**.
pub fn new_environment() -> [u8; 56] {
    let small =
        [f32::from_bits(0x35a7_c5ac), f32::from_bits(0x35a7_c5ac), f32::from_bits(0x35b2_f4fc)];
    let mut bytes = [0u8; 56];
    for (at, value) in small.iter().enumerate() {
        bytes[8 + at * 4..12 + at * 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[24..28].copy_from_slice(&5000u32.to_le_bytes());
    for at in 0..6 {
        bytes[28 + at * 4..32 + at * 4].copy_from_slice(&1.0f32.to_le_bytes());
    }
    assert!(read_environment(&bytes).is_ok_and(|e| e.storms.count() == 0), "no storms");
    assert_eq!(bytes[52..], [0; 4], "+0x50 last, 0");
    bytes
}

/// Writes the checksum chunk as `EEPChecksum::Save` (0053d67e) does: the verbose byte, the
/// count as a signed word, then each checksum's name and word. Returns the bytes written.
pub fn write_checksums(
    verbose: u8,
    entries: &mut dyn Iterator<Item = (&[u8], u32)>,
    out: &mut [u8],
) -> Result<u32, Error> {
    let mut writer = Writer::new(out);
    writer.u8(verbose)?;
    writer.i32(0)?; // The count, set once the entries are written.
    let mut count = 0u32;
    for (name, word) in entries {
        if count == CHECKSUM_COUNT_MAX {
            return Err(Error::Malformed);
        }
        writer.string(name)?;
        writer.u32(word)?;
        count += 1;
    }
    writer.bytes[1..5].copy_from_slice(&count.to_le_bytes());
    assert!(count <= CHECKSUM_COUNT_MAX, "bounded checksums");
    assert!(writer.at >= 5 + 9 * count, "a length, a NUL and a word each");
    Ok(writer.at)
}

/// Writes the generic chunk as `EEPTGeneric::Save` (005398c9) does: its four bytes.
pub fn write_generic(word: u32, out: &mut [u8]) -> Result<u32, Error> {
    let mut writer = Writer::new(out);
    writer.u32(word)?;
    assert_eq!(writer.at, 4, "one word");
    assert_eq!(read_generic(&writer.bytes[..4]), Ok(word), "reads back");
    Ok(writer.at)
}

/// Writes the camera chunk: its three floats.
pub fn write_camera(camera: [f32; 3], out: &mut [u8]) -> Result<u32, Error> {
    let mut writer = Writer::new(out);
    for value in camera {
        writer.f32(value)?;
    }
    assert_eq!(writer.at, 12, "three floats");
    assert_eq!(writer.bytes[..4], camera[0].to_bits().to_le_bytes(), "the first float");
    Ok(writer.at)
}

/// Writes the environment chunk as `EEEnvironmentManager::Save` (005243ad) does: the storm
/// count and each storm by `EEEMStorm::Save`, `+0x30`, three floats, `+0x48`, `+0x54`, the two
/// colours (`GEColor::Save`, three floats each) and `+0x50`. Returns the bytes written.
pub fn write_environment(environment: &Environment<'_>, out: &mut [u8]) -> Result<u32, Error> {
    let written = persist::write(environment, out)?;
    let storms = environment.storms.count();
    assert!(written >= 56 + 85 * storms, "fourteen words and the storms");
    assert_eq!(out[..4], storms.to_le_bytes(), "the storm count first");
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each writer gives back the bytes its reader read, and a short buffer is refused.
    #[test]
    fn small_chunks_write_back() {
        let checksum = [0u8, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0x78, 0x56, 0x34, 0x12];
        let read = read_checksums(&checksum).unwrap();
        let mut out = [0u8; 64];
        let length = write_checksums(read.verbose, &mut read.entries(), &mut out).unwrap();
        assert_eq!(out[..length as usize], checksum);
        assert_eq!(write_generic(9, &mut out), Ok(4));
        assert_eq!(read_generic(&out[..4]), Ok(9));
        assert_eq!(write_camera([1.0, 2.0, -0.5], &mut out[..11]), Err(Error::OutputSmall));
        assert_eq!(write_camera([1.0, 2.0, -0.5], &mut out), Ok(12));
        assert_eq!(read_camera(&out[..12]), Ok([1.0, 2.0, -0.5]));
        let mut environment = [0u8; 56];
        environment[24..28].copy_from_slice(&5000u32.to_le_bytes());
        environment[52..].copy_from_slice(&7u32.to_le_bytes());
        let read = read_environment(&environment).unwrap();
        assert_eq!(write_environment(&read, &mut out), Ok(56));
        assert_eq!(out[..56], environment);
    }

    /// A negative count loads no checksum, as `EEPChecksum::Restore` (0053d5bd) runs its loop
    /// only for a count above zero, and writes back with its stored word; a negative count with
    /// an entry after it leaves bytes unread, which is refused.
    #[test]
    fn a_negative_checksum_count_is_empty() {
        let negative = [1u8, 0xfe, 0xff, 0xff, 0xff];
        let read = read_checksums(&negative).unwrap();
        assert_eq!((read.verbose, read.count, read.count_word), (1, 0, -2));
        assert_eq!(read.entries().count(), 0);
        let mut out = [0u8; 16];
        assert_eq!(write_checksums_read(&read, &mut out), Ok(5));
        assert_eq!(out[..5], negative);
        let followed = [0u8, 0xff, 0xff, 0xff, 0xff, 1, 0, 0, 0, 0, 7, 0, 0, 0];
        assert_eq!(read_checksums(&followed), Err(Error::Malformed));
    }

    /// Each chunk as a campaign file holds it reads back, and a byte more or less is refused.
    #[test]
    fn small_chunks_read_exactly() {
        let checksum = [0u8, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0x78, 0x56, 0x34, 0x12];
        let read = read_checksums(&checksum).unwrap();
        assert_eq!((read.verbose, read.count, read.count_word), (0, 1, 1));
        assert_eq!(read.entries().next(), Some((&b""[..], 0x1234_5678)));
        assert_eq!(read_checksums(&checksum[..13]), Err(Error::Truncated));
        assert_eq!(read_generic(&[1, 0, 0, 0]), Ok(1));
        assert_eq!(read_generic(&[1, 0, 0, 0, 0]), Err(Error::Malformed));
        let mut camera = [0u8; 12];
        camera[..4].copy_from_slice(&64.0f32.to_le_bytes());
        assert_eq!(read_camera(&camera), Ok([64.0, 0.0, 0.0]));
        assert_eq!(read_calamities(&[0; 8]), Ok(Calamities::default()));
        assert_eq!(read_calamities(&[1, 0, 0, 0, 0, 0, 0, 0]), Err(Error::Truncated));
        let mut contagion = [0u8; 8 + 4 + 4 + 4 + 12];
        contagion[4] = 1;
        contagion[12] = 1;
        let read = read_calamities(&contagion).unwrap();
        assert_eq!((read.calamities, read.contagions, read.infected), (0, 1, 1));
        assert_eq!(read_calamities(&contagion[..27]), Err(Error::Truncated));
        let mut environment = [0u8; 56];
        environment[24..28].copy_from_slice(&5000u32.to_le_bytes());
        environment[28..32].copy_from_slice(&1.0f32.to_le_bytes());
        let read = read_environment(&environment).unwrap();
        assert_eq!((read.word_54, read.colours[0][0]), (5000, 1.0));
        assert_eq!(read_environment(&environment[..55]), Err(Error::Truncated));
        environment[0] = 1;
        assert_eq!(read_environment(&environment), Err(Error::Truncated), "no storm's bytes");
    }

    /// A new manager's environment reads as its constructor leaves it: 5,000, white, the three
    /// small values.
    #[test]
    fn a_new_environment_is_the_constructors() {
        let bytes = new_environment();
        let read = read_environment(&bytes).unwrap();
        assert_eq!((read.word_54, read.colours), (5000, [[1.0; 3]; 2]));
        assert_eq!(read.values, [1.25e-6, 1.25e-6, f32::from_bits(0x35b2_f4fc)]);
        assert_eq!((read.word_30, read.word_48, read.word_50), (0, 0, 0));
    }

    /// An environment with one storm of two cells reads every field and writes back byte for
    /// byte; a storm is 85 bytes and eight more for each cell.
    #[test]
    fn a_storm_reads_and_writes_back() {
        let mut bytes = [0u8; 4 + 4 + 16 + 81 + 52];
        bytes[0] = 1;
        bytes[4] = 2;
        bytes[8..24].copy_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0]);
        // The storm's byte `+0x70` and last word, then the manager's `+0x54` and `+0x50`.
        bytes[24 + 76] = 9;
        bytes[24 + 77..24 + 81].copy_from_slice(&(-1i32).to_le_bytes());
        bytes[105 + 20..105 + 24].copy_from_slice(&5000u32.to_le_bytes());
        bytes[153..].copy_from_slice(&7u32.to_le_bytes());
        let read = read_environment(&bytes).unwrap();
        let storm = read.storms.iter().next().unwrap();
        assert_eq!(storm.cells.iter().nth(1), Some([3, 4]));
        assert_eq!((storm.byte_70, storm.word_6c), (9, -1));
        assert_eq!((read.word_54, read.word_50), (5000, 7));
        let mut out = [0u8; 256];
        assert_eq!(write_environment(&read, &mut out), Ok(157));
        assert_eq!(out[..157], bytes);
    }
}

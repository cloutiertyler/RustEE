//! The calamities chunk (kind 11) in full: each calamity in play as `EECalamity::Restore`
//! (004a8074) reads it and `EECalamity::Save` (004a82ba) writes it, then each contagion as
//! `EEContagionManager::Restore` (004af5cb) and `EEContagionHelper::Restore` (004aec97, format
//! 0.0xe7) read it and their `Save`s (004af749, 004aeedf) write it. `EEPCalamityHelper::Save`
//! (0053d352) writes the calamities' count as a signed word, each calamity, then the contagion
//! manager. `crate::small::read_calamities` counts them; this module keeps every field, so a
//! chunk the original wrote is written again byte for byte (`notes/saved-games-format.md` 7).

use crate::{Cursor, Error, index, small::CALAMITY_COUNT_MAX, writer::Writer};

/// The most unit ids one calamity or contagion lists, as `crate::small` bounds them.
const LIST_MAX: u32 = 1 << 16;

/// One calamity in play, its fields named by the offsets `Restore` puts them at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calamity<'a> {
    /// The rectangle (four words) and two points (three words each) at the record's head.
    pub rectangle: [u32; 4],
    pub points: [[u32; 3]; 2],
    /// The units the calamity holds (`+0x2c`), as [`Calamity::units`] reads them.
    unit_count: u32,
    units: &'a [u8],
    /// `+0x80`: the id of the unit at `+0x44` (`Save` writes that unit's `+0x24`, or -1).
    pub id_80: u32,
    /// The calamity class's index (`EECalamityManager::GetClassByIndex`; `Save` writes the
    /// class's `+0x18`).
    pub class_index: i32,
    /// `+0x58`, `+0x5c`, `+0x60`, `+0x64`.
    pub floats_58: [f32; 4],
    /// `+0x78`, `+0x7c`, written as signed words.
    pub words_78: [u32; 2],
    /// `+0x68`.
    pub float_68: f32,
    /// `+0x84`: the id of the unit at `+0x48` (`Save` writes that unit's `+0x24`, or -1).
    pub id_84: u32,
    /// `+0x88`.
    pub word_88: u32,
    /// `+0x6c`, `+0x70`.
    pub floats_6c: [f32; 2],
    /// `+0x3c`, `+0x40`, written as signed words.
    pub words_3c: [u32; 2],
    /// `+0x74`.
    pub word_74: u32,
    /// `+0x8c..+0x90`.
    pub bytes_8c: [u8; 5],
}

/// One contagion: the calamity it belongs to and its helper's fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contagion<'a> {
    /// The calamity's id (`EEContagionManager::Save` writes the one its lookup finds).
    pub calamity: u32,
    /// The infected units (`+8`; `Save` writes each unit's `+0x24`), as
    /// [`Contagion::units`] reads them.
    unit_count: u32,
    units: &'a [u8],
    /// `+0x1c`, written as a signed word.
    pub word_1c: u32,
    /// `+0x20`, `+0x24`.
    pub floats_20: [f32; 2],
}

impl Calamity<'static> {
    /// A calamity as its constructor leaves it (`Reset_004a7d2d`: `+0x58` 1.0, no units) with the
    /// six empty graphic handles every saved calamity lists.
    pub const BLANK: Calamity<'static> = Calamity {
        rectangle: [0; 4],
        points: [[0; 3]; 2],
        unit_count: 6,
        units: &[0; 24],
        id_80: u32::MAX,
        class_index: 0,
        floats_58: [1.0, 0.0, 0.0, 0.0],
        words_78: [0; 2],
        float_68: 0.0,
        id_84: u32::MAX,
        word_88: 0,
        floats_6c: [0.0; 2],
        words_3c: [0; 2],
        word_74: 0,
        bytes_8c: [0; 5],
    };
}

impl<'a> Calamity<'a> {
    /// The units' ids, in file order.
    pub fn units(&self) -> impl Iterator<Item = u32> + 'a {
        assert!(self.unit_count <= LIST_MAX, "bounded when read");
        ids(self.units, self.unit_count)
    }
}

impl<'a> Contagion<'a> {
    /// The infected units' ids, in file order.
    pub fn units(&self) -> impl Iterator<Item = u32> + 'a {
        assert!(self.unit_count <= LIST_MAX, "bounded when read");
        ids(self.units, self.unit_count)
    }
}

fn ids(bytes: &[u8], count: u32) -> impl Iterator<Item = u32> + '_ {
    assert_eq!(bytes.len(), index(4 * count), "a word an id");
    let mut cursor = Cursor { bytes, offset: 0 };
    (0..count).map(move |_| cursor.u32().expect("framed when read"))
}

/// A list of ids: a count, then the ids.
fn list<'a>(cursor: &mut Cursor<'a>) -> Result<(u32, &'a [u8]), Error> {
    let count = cursor.u32()?;
    if count > LIST_MAX {
        return Err(Error::Malformed);
    }
    let bytes = cursor.take(4 * count)?;
    assert_eq!(bytes.len(), index(4 * count), "the ids");
    Ok((count, bytes))
}

fn words<const N: usize>(cursor: &mut Cursor<'_>) -> Result<[u32; N], Error> {
    let mut words = [0u32; N];
    for word in &mut words {
        *word = cursor.u32()?;
    }
    Ok(words)
}

fn floats<const N: usize>(cursor: &mut Cursor<'_>) -> Result<[f32; N], Error> {
    let mut floats = [0.0f32; N];
    for float in &mut floats {
        *float = cursor.f32()?;
    }
    Ok(floats)
}

fn calamity<'a>(cursor: &mut Cursor<'a>) -> Result<Calamity<'a>, Error> {
    let before = cursor.offset;
    let rectangle = words(cursor)?;
    let points = [words(cursor)?, words(cursor)?];
    let (unit_count, units) = list(cursor)?;
    assert!(unit_count <= LIST_MAX, "checked by list");
    let record = Calamity {
        rectangle,
        points,
        unit_count,
        units,
        id_80: cursor.u32()?,
        class_index: cursor.i32()?,
        floats_58: floats(cursor)?,
        words_78: words(cursor)?,
        float_68: cursor.f32()?,
        id_84: cursor.u32()?,
        word_88: cursor.u32()?,
        floats_6c: floats(cursor)?,
        words_3c: words(cursor)?,
        word_74: cursor.u32()?,
        bytes_8c: [cursor.u8()?, cursor.u8()?, cursor.u8()?, cursor.u8()?, cursor.u8()?],
    };
    // The same size `write_calamity` writes: 40 bytes of rectangle and points, the list, 69.
    assert_eq!(cursor.offset - before, 40 + 4 + 4 * unit_count + 69, "the record's size");
    Ok(record)
}

fn contagion<'a>(cursor: &mut Cursor<'a>) -> Result<Contagion<'a>, Error> {
    let before = cursor.offset;
    let calamity = cursor.u32()?;
    let (unit_count, units) = list(cursor)?;
    assert!(unit_count <= LIST_MAX, "checked by list");
    let record = Contagion {
        calamity,
        unit_count,
        units,
        word_1c: cursor.u32()?,
        floats_20: floats(cursor)?,
    };
    // The calamity's id, the list, the signed word and two floats.
    assert_eq!(cursor.offset - before, 4 + 4 + 4 * unit_count + 12, "the record's size");
    Ok(record)
}

/// A whole calamities chunk, read as [`Chunk::calamities`] and [`Chunk::contagions`] hand its
/// records out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk<'a> {
    pub calamity_count: u32,
    calamities: &'a [u8],
    pub contagion_count: u32,
    contagions: &'a [u8],
}

impl<'a> Chunk<'a> {
    pub fn calamities(&self) -> impl Iterator<Item = Calamity<'a>> + 'a {
        assert!(self.calamity_count <= CALAMITY_COUNT_MAX, "bounded when read");
        // Every calamity is at least 113 bytes, so a count of none is no bytes and back.
        assert_eq!(self.calamities.is_empty(), self.calamity_count == 0, "records a count");
        let mut cursor = Cursor { bytes: self.calamities, offset: 0 };
        (0..self.calamity_count).map(move |_| calamity(&mut cursor).expect("framed when read"))
    }

    pub fn contagions(&self) -> impl Iterator<Item = Contagion<'a>> + 'a {
        assert!(self.contagion_count <= CALAMITY_COUNT_MAX, "bounded when read");
        // Every contagion is at least 24 bytes.
        assert_eq!(self.contagions.is_empty(), self.contagion_count == 0, "records a count");
        let mut cursor = Cursor { bytes: self.contagions, offset: 0 };
        (0..self.contagion_count).map(move |_| contagion(&mut cursor).expect("framed when read"))
    }
}

/// Reads a whole calamities chunk of format 0.0xe7 or later; it must end at its last byte. A
/// negative calamity count reads as none, as the restore's loop does not run.
pub fn read(body: &[u8]) -> Result<Chunk<'_>, Error> {
    let mut cursor = Cursor { bytes: body, offset: 0 };
    let calamity_count = u32::try_from(cursor.i32()?.max(0)).expect("not negative");
    if calamity_count > CALAMITY_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let start = cursor.offset;
    for _ in 0..calamity_count {
        calamity(&mut cursor)?;
    }
    let calamities = &body[index(start)..index(cursor.offset)];
    let contagion_count = cursor.u32()?;
    if contagion_count > CALAMITY_COUNT_MAX {
        return Err(Error::Malformed);
    }
    let start = cursor.offset;
    for _ in 0..contagion_count {
        contagion(&mut cursor)?;
    }
    let contagions = &body[index(start)..index(cursor.offset)];
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    assert!(calamity_count <= CALAMITY_COUNT_MAX && contagion_count <= CALAMITY_COUNT_MAX);
    assert_eq!(index(cursor.offset), body.len(), "the whole chunk read");
    Ok(Chunk { calamity_count, calamities, contagion_count, contagions })
}

/// Writes the chunk as `EEPCalamityHelper::Save` does: the calamity count as a signed word,
/// each calamity by `EECalamity::Save`, then the contagion manager by
/// `EEContagionManager::Save` (a count, then each calamity id and helper). Returns the bytes
/// written.
pub fn write(chunk: &Chunk<'_>, out: &mut [u8]) -> Result<u32, Error> {
    let mut writer = ChunkWriter::new(chunk.calamity_count, out)?;
    for calamity in chunk.calamities() {
        writer.calamity(&calamity)?;
    }
    writer.contagions(chunk.contagion_count)?;
    for contagion in chunk.contagions() {
        let units = (contagion.unit_count, contagion.units());
        writer.helper(contagion.calamity, units, contagion.word_1c, contagion.floats_20)?;
    }
    let length = writer.finish();
    assert!(length >= 8, "the two counts");
    Ok(length)
}

/// Writes a calamities chunk record by record: the calamities, their count first, then
/// [`ChunkWriter::contagions`] and each contagion.
#[derive(Debug)]
pub struct ChunkWriter<'o> {
    writer: Writer<'o>,
    /// The records still to come of the list being written.
    left: u32,
}

impl<'o> ChunkWriter<'o> {
    pub fn new(calamity_count: u32, out: &'o mut [u8]) -> Result<ChunkWriter<'o>, Error> {
        if calamity_count > CALAMITY_COUNT_MAX {
            return Err(Error::Malformed);
        }
        let mut writer = Writer::new(out);
        writer.i32(i32::try_from(calamity_count).expect("bounded"))?;
        assert_eq!(writer.at, 4, "the count");
        Ok(ChunkWriter { writer, left: calamity_count })
    }

    pub fn calamity(&mut self, calamity: &Calamity<'_>) -> Result<(), Error> {
        self.left = self.left.checked_sub(1).expect("one of those counted");
        write_calamity(&mut self.writer, calamity)
    }

    /// The contagions' count, after the last calamity.
    pub fn contagions(&mut self, count: u32) -> Result<(), Error> {
        assert_eq!(self.left, 0, "every calamity written");
        if count > CALAMITY_COUNT_MAX {
            return Err(Error::Malformed);
        }
        self.left = count;
        self.writer.u32(count)
    }

    /// One contagion: the index of its calamity, its units, its handle (`+0x1c`) and its two
    /// spread clocks.
    pub fn contagion(
        &mut self,
        calamity: u32,
        units: &[u32],
        handle: u32,
        clocks: [f32; 2],
    ) -> Result<(), Error> {
        let count = u32::try_from(units.len()).map_err(|_| Error::Malformed)?;
        if count > LIST_MAX {
            return Err(Error::Malformed);
        }
        self.helper(calamity, (count, units.iter().copied()), handle, clocks)
    }

    fn helper(
        &mut self,
        calamity: u32,
        (count, units): (u32, impl Iterator<Item = u32>),
        handle: u32,
        clocks: [f32; 2],
    ) -> Result<(), Error> {
        self.left = self.left.checked_sub(1).expect("one of those counted");
        self.writer.u32(calamity)?;
        write_ids(&mut self.writer, count, units)?;
        self.writer.u32(handle)?;
        self.writer.f32(clocks[0])?;
        self.writer.f32(clocks[1])
    }

    /// The bytes written.
    pub fn finish(self) -> u32 {
        assert_eq!(self.left, 0, "every record counted is written");
        assert!(index(self.writer.at) <= self.writer.bytes.len(), "inside the buffer");
        self.writer.at
    }
}

fn write_ids(
    writer: &mut Writer<'_>,
    count: u32,
    ids: impl Iterator<Item = u32>,
) -> Result<(), Error> {
    let before = writer.at;
    writer.u32(count)?;
    for id in ids {
        writer.u32(id)?;
    }
    assert_eq!(writer.at - before, 4 + 4 * count, "the count and the ids");
    Ok(())
}

/// `EECalamity::Save`.
fn write_calamity(writer: &mut Writer<'_>, calamity: &Calamity<'_>) -> Result<(), Error> {
    let before = writer.at;
    let leading = calamity.rectangle.into_iter().chain(calamity.points.into_iter().flatten());
    for word in leading {
        writer.u32(word)?;
    }
    write_ids(writer, calamity.unit_count, calamity.units())?;
    writer.u32(calamity.id_80)?;
    writer.i32(calamity.class_index)?;
    for value in calamity.floats_58 {
        writer.f32(value)?;
    }
    writer.u32(calamity.words_78[0])?;
    writer.u32(calamity.words_78[1])?;
    writer.f32(calamity.float_68)?;
    writer.u32(calamity.id_84)?;
    writer.u32(calamity.word_88)?;
    writer.f32(calamity.floats_6c[0])?;
    writer.f32(calamity.floats_6c[1])?;
    writer.u32(calamity.words_3c[0])?;
    writer.u32(calamity.words_3c[1])?;
    writer.u32(calamity.word_74)?;
    writer.put(&calamity.bytes_8c)?;
    assert_eq!(writer.at - before, 40 + 4 + 4 * calamity.unit_count + 69, "the record's size");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chunk with one calamity holding two units and one contagion with one infected unit
    /// reads field by field, agrees with `crate::small`'s count, and writes back byte for byte.
    #[test]
    fn calamities_read_and_write_back() {
        let mut bytes = [0u8; 8 + 40 + 4 + 8 + 69 + 4 + 4 + 4 + 12];
        let mut at = 0usize;
        let mut put = |field: &[u8]| {
            bytes[at..at + field.len()].copy_from_slice(field);
            at += field.len();
        };
        put(&1i32.to_le_bytes());
        put(&[3; 40]);
        put(&2u32.to_le_bytes());
        put(&[7, 0, 0, 0, 9, 0, 0, 0]);
        put(&[5; 69]);
        put(&1u32.to_le_bytes());
        put(&11u32.to_le_bytes());
        put(&1u32.to_le_bytes());
        put(&[13, 0, 0, 0]);
        put(&[1; 12]);
        let length = at;
        let chunk = read(&bytes[..length]).unwrap();
        let first = chunk.calamities().next().unwrap();
        let mut units = first.units();
        assert_eq!((units.next(), units.next(), units.next()), (Some(7), Some(9), None));
        assert_eq!((first.id_80, first.bytes_8c), (0x0505_0505, [5; 5]));
        let infected = chunk.contagions().next().unwrap();
        assert_eq!((infected.calamity, infected.units().next()), (11, Some(13)));
        let counted = crate::small::read_calamities(&bytes[..length]).unwrap();
        assert_eq!((counted.calamities, counted.contagions, counted.infected), (1, 1, 1));
        let mut out = [0u8; 256];
        assert_eq!(write(&chunk, &mut out), Ok(u32::try_from(length).unwrap()));
        assert_eq!(out[..length], bytes[..length]);
        assert_eq!(read(&bytes[..length - 1]), Err(Error::Truncated));
    }
}

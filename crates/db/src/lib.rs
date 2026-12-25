//! Empire Earth's game databases, the `db/*.dat` files inside `data.ssa`.
//!
//! Each file is a dump of the game's in-memory tables. Most are a `u32` record count followed
//! by that many fixed-size records, each a raw copy of one C++ struct: that is [`Table`]. The
//! record sizes below come from the files themselves and, where found, the loaders that read
//! them (`dbobjects`'s 1,948-byte records are read whole by `FUN_004d108b`). Struct padding was
//! written as is, so unused bytes can hold stack garbage and are never interpreted.
//!
//! The other tables mix fixed buffers with length-prefixed strings, and `dbeffects` is a
//! single 136,000-byte block. They are listed in [`VARIABLE_TABLES`] until their readers exist.
//!
//! The crate is `#![no_std]` and never allocates: it borrows the file's bytes.
//!
//! # Modules
//!
//! The crate root frames fixed-record tables ([`Table`]).
//!
//! - `civilization`: civilization files (`*.civ`) made in the Civilization Builder.
//! - `generated`: typed records generated from `schemas/` by `cargo db generate`; never edit.
//! - `schema`: field schemas (`schemas/<table>.tsv`), read and checked.
//! - `strings`: the language DLL's string table.
//! - `variable`: tables whose records are not all one size, split into typed pieces.

#![no_std]

pub mod civilization;
pub mod generated;
pub mod schema;
pub mod strings;
pub mod variable;

/// The largest database file accepted; `dbuicontrols.dat`, the largest, is 2.8 MiB.
pub const FILE_BYTES_MAX: u32 = 1 << 26;
/// No table holds more records than this; `dbuicontrols` has 3,376.
pub const RECORD_COUNT_MAX: u32 = 1 << 16;
const COUNT_BYTES: u32 = 4;

/// Every fixed-record table: its file name (lowercase) and the size of one record in bytes.
pub const FIXED_TABLES: [(&str, u32); 31] = [
    ("dbaiunittargeting.dat", 160),
    ("dbambientsounds.dat", 152),
    ("dbanimals.dat", 272),
    ("dbareaeffect.dat", 188),
    ("dbbuttons.dat", 224),
    ("dbcalamity.dat", 236),
    ("dbcivilization.dat", 416),
    ("dbcliffterrain.dat", 124),
    ("dbcolortable.dat", 168),
    ("dbcpbehavior.dat", 56),
    ("dbfamily.dat", 380),
    ("dbgamevariant.dat", 276),
    ("dbgfxeffects.dat", 232),
    ("dbmusic.dat", 196),
    ("dbobjects.dat", 1948),
    ("dbpremadecivs.dat", 120),
    ("dbstartingresources.dat", 132),
    ("dbterraintype.dat", 128),
    ("dbuiback.dat", 308),
    ("dbuicontrolevents.dat", 116),
    ("dbuicontrols.dat", 860),
    ("dbuifonts.dat", 128),
    ("dbuiformevents.dat", 116),
    ("dbuiforms.dat", 268),
    ("dbuihotkey.dat", 124),
    ("dbunitbehavior.dat", 124),
    ("dbunitset.dat", 184),
    ("dbupgrade.dat", 240),
    ("dbweapontohit.dat", 132),
    ("dbworld.dat", 28),
    // An older dbgamevariant layout, left in the shipped data; the game doesn't load it.
    ("copy of dbgamevariant.dat", 184),
];

/// Tables whose records are not fixed-size, awaiting their own readers.
pub const VARIABLE_TABLES: [&str; 8] = [
    "dbeffects.dat",
    "dbevents.dat",
    "dbgraphics.dat",
    "dbrandommap.dat",
    "dbsounds.dat",
    "dbtechtree.dat",
    "dbterrain.dat",
    "dbterraingraytextures.dat",
];

const _: () = assert!(FIXED_TABLES.len() + VARIABLE_TABLES.len() == 39);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    TooLarge,
    Truncated,
    /// The file is not a count followed by that many records of the expected size, and at most
    /// a few bytes more ([`Table::parse`]).
    WrongSize {
        expected_bytes: u64,
        actual_bytes: u32,
    },
    TooManyRecords,
    /// A variable table's structure doesn't hold (a count out of range, bytes left over).
    Malformed,
    /// A table with no framer yet.
    Unsupported,
}

/// The record size for a fixed table, by file name in any case.
pub fn record_bytes(file_name: &str) -> Option<u32> {
    assert!(!file_name.is_empty());
    let found = FIXED_TABLES.iter().find(|(name, _)| name.eq_ignore_ascii_case(file_name));
    let size = found.map(|(_, size)| *size);
    assert!(size.is_none_or(|size| size >= 4 && size % 4 == 0), "records are word-aligned");
    size
}

/// A fixed-record table: a count, then that many records.
#[derive(Clone, Copy, Debug)]
pub struct Table<'a> {
    records: &'a [u8],
    record_bytes: u32,
    count: u32,
}

impl<'a> Table<'a> {
    /// Frames a table. The game reads the count and that many records and never looks at what
    /// follows (`LoadStartingResources_004d4bc3`, as every loader): NeoEE's
    /// `dbstartingresources` ends in one byte more. So a tail shorter than a record is passed
    /// over; a longer one means the records are of another size.
    pub fn parse(bytes: &'a [u8], record_bytes: u32) -> Result<Table<'a>, Error> {
        assert!(record_bytes > 0 && record_bytes % 4 == 0);
        let length = u32::try_from(bytes.len()).ok().filter(|l| *l <= FILE_BYTES_MAX);
        let length = length.ok_or(Error::TooLarge)?;
        let count = read_u32(bytes, 0).ok_or(Error::Truncated)?;
        if count > RECORD_COUNT_MAX {
            return Err(Error::TooManyRecords);
        }
        let expected_bytes = u64::from(COUNT_BYTES) + u64::from(count) * u64::from(record_bytes);
        let held = expected_bytes..expected_bytes + u64::from(record_bytes);
        if !held.contains(&u64::from(length)) {
            return Err(Error::WrongSize { expected_bytes, actual_bytes: length });
        }
        let end = usize::try_from(expected_bytes).expect("within the file");
        let records = &bytes[index(COUNT_BYTES)..end];
        assert_eq!(records.len() as u64, u64::from(count) * u64::from(record_bytes));
        Ok(Table { records, record_bytes, count })
    }

    pub fn count(&self) -> u32 {
        assert_eq!(self.records.len() as u64, u64::from(self.count) * u64::from(self.record_bytes));
        assert!(self.count <= RECORD_COUNT_MAX);
        self.count
    }

    /// Record `position`, as raw bytes.
    pub fn record(&self, position: u32) -> Option<Record<'a>> {
        assert!(self.record_bytes > 0);
        if position >= self.count {
            return None;
        }
        let start = index(position * self.record_bytes);
        let bytes = &self.records[start..start + index(self.record_bytes)];
        assert_eq!(bytes.len(), index(self.record_bytes));
        Some(Record { bytes })
    }
}

/// One record: a raw struct. Fields are read by offset, as the game's code reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record<'a> {
    pub bytes: &'a [u8],
}

impl<'a> Record<'a> {
    pub fn u32_at(&self, offset: u32) -> Option<u32> {
        assert!(offset % 4 == 0, "the game's fields are word-aligned");
        assert!(self.bytes.len() % 4 == 0, "records are word-aligned");
        read_u32(self.bytes, offset)
    }

    pub fn i32_at(&self, offset: u32) -> Option<i32> {
        let value = self.u32_at(offset)?;
        let signed = i32::from_le_bytes(value.to_le_bytes());
        assert_eq!(signed.to_le_bytes(), value.to_le_bytes());
        assert_eq!(signed < 0, value >= 1 << 31);
        Some(signed)
    }

    /// `N` bytes at `offset`, for reading fields of any width.
    pub fn array<const N: usize>(&self, offset: u32) -> Option<[u8; N]> {
        let end = offset.checked_add(u32::try_from(N).ok()?)?;
        let bytes = self.bytes.get(index(offset)..index(end))?;
        assert_eq!(bytes.len(), N);
        assert!(index(end) <= self.bytes.len());
        bytes.try_into().ok()
    }

    /// A NUL-terminated string in a fixed buffer of `capacity` bytes. Bytes after the NUL are
    /// padding, not part of the string.
    pub fn text_at(&self, offset: u32, capacity: u32) -> Option<&'a [u8]> {
        assert!(capacity > 0);
        let end = offset.checked_add(capacity)?;
        let buffer = self.bytes.get(index(offset)..index(end))?;
        let length = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
        assert!(length <= buffer.len());
        Some(&buffer[..length])
    }
}

pub(crate) fn index(offset: u32) -> usize {
    const _: () = assert!(usize::BITS >= u32::BITS);
    let index = offset as usize;
    assert_eq!(index as u64, u64::from(offset));
    index
}

fn read_u32(bytes: &[u8], offset: u32) -> Option<u32> {
    let slice = bytes.get(index(offset)..index(offset.checked_add(4)?))?;
    assert_eq!(slice.len(), 4);
    assert!(index(offset) + 4 <= bytes.len());
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_records_and_rejects_bad_sizes() {
        let mut bytes = [0u8; 12];
        bytes[0] = 2;
        bytes[4..7].copy_from_slice(b"ab\0");
        let table = Table::parse(&bytes, 4).unwrap();
        assert_eq!(table.count(), 2);
        assert_eq!(table.record(0).unwrap().text_at(0, 4), Some(&b"ab"[..]));
        assert_eq!(table.record(2), None);
        assert!(matches!(Table::parse(&bytes[..11], 4), Err(Error::WrongSize { .. })));
        assert_eq!(Table::parse(&bytes[..3], 4).unwrap_err(), Error::Truncated);
        assert_eq!(record_bytes("DBObjects.dat"), Some(1948));
        // A byte after the records, as NeoEE's `dbstartingresources` has, is passed over; a
        // whole record after them is not.
        let mut long = [0u8; 16];
        long[..12].copy_from_slice(&bytes);
        assert_eq!(Table::parse(&long[..13], 4).unwrap().count(), 2);
        assert!(matches!(Table::parse(&long, 4), Err(Error::WrongSize { .. })));
    }
}

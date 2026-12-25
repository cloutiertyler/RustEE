//! Empire Earth's `.ssa` archives (`data.ssa` and the campaign archives).
//!
//! Layout, all integers little-endian `u32`:
//!
//! ```text
//! "rass"  version (1)  reserved (0)  directory_bytes
//! directory: { name_bytes, name (NUL-terminated, `\`-separated path), start, end, size }*
//! data:      every entry's bytes, contiguous; size == end - start + 1
//! ```
//!
//! An entry is either stored as is (sounds, MP3s, JPEGs) or packed: `"PK01"`, the unpacked
//! size, a reserved word, then a PKWARE DCL "implode" stream (see [`dcl`]).
//!
//! The crate is `#![no_std]` and never allocates: it borrows the archive's bytes and explodes
//! into a buffer the caller provides. Every read is bounds-checked, because archives are input.
//!
//! # Modules
//!
//! - `dcl`: the PKWARE DCL "explode" decompressor for packed entries.
//! - `write`: writes an archive (directory, tags, packed files) as `FSArchive::Create` does.

#![no_std]

pub mod dcl;
pub mod write;

pub const MAGIC: &[u8; 4] = b"rass";
pub const PACKED_MAGIC: &[u8; 4] = b"PK01";
const HEADER_BYTES: u32 = 16;
const PACKED_HEADER_BYTES: u32 = 12;
/// A path in the directory is never longer than this; real ones are under 100 bytes.
pub const NAME_BYTES_MAX: u32 = 1024;
/// The largest archive accepted; `data.ssa` is 156 MiB.
pub const ARCHIVE_BYTES_MAX: u32 = 1 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    NotAnArchive,
    UnsupportedVersion(u32),
    Truncated,
    BadEntry,
    Dcl(dcl::Error),
}

const _: () = assert!(HEADER_BYTES == 4 * 4);

fn index(offset: u32) -> usize {
    const _: () = assert!(usize::BITS >= u32::BITS);
    let index = offset as usize;
    assert_eq!(u64::try_from(index).ok(), Some(u64::from(offset)));
    index
}

fn read_u32(bytes: &[u8], offset: u32) -> Option<u32> {
    let slice = bytes.get(index(offset)..index(offset.checked_add(4)?))?;
    assert_eq!(slice.len(), 4);
    assert!(index(offset) + 4 <= bytes.len());
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[derive(Clone, Copy, Debug)]
pub struct Archive<'a> {
    bytes: &'a [u8],
    directory_end: u32,
}

impl<'a> Archive<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Archive<'a>, Error> {
        let length = u32::try_from(bytes.len()).ok().filter(|l| *l <= ARCHIVE_BYTES_MAX);
        let length = length.ok_or(Error::NotAnArchive)?;
        if bytes.get(..4) != Some(MAGIC.as_slice()) {
            return Err(Error::NotAnArchive);
        }
        let version = read_u32(bytes, 4).ok_or(Error::Truncated)?;
        if version != 1 {
            return Err(Error::UnsupportedVersion(version));
        }
        let directory_bytes = read_u32(bytes, 12).ok_or(Error::Truncated)?;
        let directory_end = HEADER_BYTES.checked_add(directory_bytes).ok_or(Error::Truncated)?;
        if directory_end > length {
            return Err(Error::Truncated);
        }
        assert!(directory_end >= HEADER_BYTES);
        assert!(directory_end <= length);
        Ok(Archive { bytes, directory_end })
    }

    /// The directory, in stored order. Iteration stops at the first malformed entry, which it
    /// yields as an error.
    pub fn entries(&self) -> Entries<'a> {
        assert!(self.directory_end >= HEADER_BYTES);
        assert!(index(self.directory_end) <= self.bytes.len(), "checked by parse");
        Entries { archive: *self, cursor: HEADER_BYTES, failed: false }
    }

    /// The archive's tags (`FSArchive::ReadTags`, 1001f1f7): right after the directory, a `u32`
    /// count, then that many pairs of strings, each a `u32` length and that many bytes with a
    /// trailing NUL (`UWideString::Load`). Campaign archives name their author, description and
    /// so on here; `data.ssa` has none. An archive whose count would not fit is refused.
    pub fn tags(&self) -> Result<Tags<'a>, Error> {
        let count = read_u32(self.bytes, self.directory_end).ok_or(Error::Truncated)?;
        if count > TAG_COUNT_MAX {
            return Err(Error::BadEntry);
        }
        let cursor = self.directory_end + 4;
        assert!(cursor > self.directory_end, "past the count");
        assert!(index(cursor) <= self.bytes.len(), "the count was inside the archive");
        Ok(Tags { bytes: self.bytes, cursor, left: count, failed: false })
    }

    /// The value of tag `key`, if the archive has it; `None` too when the tags are damaged.
    pub fn tag(&self, key: &[u8]) -> Option<&'a [u8]> {
        assert!(!key.is_empty(), "a key to look for");
        let found = self.tags().ok()?.map_while(Result::ok).find(|(k, _)| *k == key)?;
        assert_eq!(found.0, key);
        assert!(found.1.len() <= index(TAG_BYTES_MAX), "bounded by the reader");
        Some(found.1)
    }
}

/// The most tags an archive may hold; campaign archives have six or seven.
pub const TAG_COUNT_MAX: u32 = 256;
/// The longest tag string; campaign descriptions are under 2 KB.
const TAG_BYTES_MAX: u32 = 1 << 16;

/// The tags as `(key, value)` pairs in stored order, without their NULs. Iteration stops after
/// the first malformed pair, yielded as an error.
#[derive(Clone, Copy, Debug)]
pub struct Tags<'a> {
    bytes: &'a [u8],
    cursor: u32,
    left: u32,
    failed: bool,
}

impl<'a> Tags<'a> {
    fn string(&mut self) -> Result<&'a [u8], Error> {
        let length = read_u32(self.bytes, self.cursor).ok_or(Error::Truncated)?;
        if length > TAG_BYTES_MAX {
            return Err(Error::BadEntry);
        }
        let start = self.cursor + 4;
        let end = start.checked_add(length).ok_or(Error::Truncated)?;
        let text = self.bytes.get(index(start)..index(end)).ok_or(Error::Truncated)?;
        self.cursor = end;
        let text = text.strip_suffix(&[0]).unwrap_or(text);
        assert!(text.len() <= index(length));
        assert!(index(self.cursor) <= self.bytes.len(), "inside the archive");
        Ok(text)
    }
}

impl<'a> Iterator for Tags<'a> {
    type Item = Result<(&'a [u8], &'a [u8]), Error>;

    fn next(&mut self) -> Option<Self::Item> {
        assert!(self.left <= TAG_COUNT_MAX, "checked by tags()");
        if self.failed || self.left == 0 {
            return None;
        }
        self.left -= 1;
        let before = self.cursor;
        let pair = self.string().and_then(|key| Ok((key, self.string()?)));
        self.failed = pair.is_err();
        assert!(self.failed || self.cursor >= before + 8, "two lengths read");
        Some(pair)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    /// The stored path, `\`-separated, without its terminating NUL. Not necessarily UTF-8.
    pub name: &'a [u8],
    /// The entry's stored bytes, packed or not.
    pub data: &'a [u8],
}

impl<'a> Entry<'a> {
    /// `Some((unpacked size, DCL stream))` when the entry is packed.
    pub fn packed(&self) -> Option<(u32, &'a [u8])> {
        assert!(!self.data.is_empty(), "entries have at least one byte");
        if self.data.get(..4) != Some(PACKED_MAGIC.as_slice()) {
            return None;
        }
        let unpacked_bytes = read_u32(self.data, 4)?;
        let stream = self.data.get(index(PACKED_HEADER_BYTES)..)?;
        assert!(stream.len() + index(PACKED_HEADER_BYTES) == self.data.len());
        Some((unpacked_bytes, stream))
    }

    /// The entry's contents: unpacked into `output` if packed, otherwise copied. Returns the
    /// number of bytes written.
    pub fn read_into(&self, output: &mut [u8]) -> Result<u32, Error> {
        assert!(!self.data.is_empty(), "entries have at least one byte");
        let written = match self.packed() {
            Some((unpacked_bytes, stream)) => {
                let target = output.get_mut(..index(unpacked_bytes)).ok_or(Error::BadEntry)?;
                let written = dcl::explode(stream, target).map_err(Error::Dcl)?;
                if written != unpacked_bytes {
                    return Err(Error::Dcl(dcl::Error::WrongLength));
                }
                written
            }
            None => {
                let target = output.get_mut(..self.data.len()).ok_or(Error::BadEntry)?;
                target.copy_from_slice(self.data);
                u32::try_from(self.data.len()).expect("archives are under ARCHIVE_BYTES_MAX")
            }
        };
        assert!(index(written) <= output.len());
        Ok(written)
    }

    /// How many bytes `read_into` needs.
    pub fn unpacked_bytes(&self) -> u32 {
        assert!(!self.data.is_empty(), "entries have at least one byte");
        let stored = u32::try_from(self.data.len()).expect("archives are under ARCHIVE_BYTES_MAX");
        let unpacked = self.packed().map_or(stored, |(unpacked, _)| unpacked);
        assert!(self.packed().is_some() || unpacked == stored);
        unpacked
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Entries<'a> {
    archive: Archive<'a>,
    cursor: u32,
    failed: bool,
}

impl<'a> Entries<'a> {
    fn entry(&mut self) -> Result<Entry<'a>, Error> {
        let bytes = self.archive.bytes;
        let name_bytes = read_u32(bytes, self.cursor).ok_or(Error::Truncated)?;
        if name_bytes == 0 || name_bytes > NAME_BYTES_MAX {
            return Err(Error::BadEntry);
        }
        let name_start = self.cursor + 4;
        let name_end = name_start + name_bytes;
        let fields = name_end;
        if fields + 12 > self.archive.directory_end {
            return Err(Error::Truncated);
        }
        let name = &bytes[index(name_start)..index(name_end)];
        let name = name.strip_suffix(&[0]).unwrap_or(name);
        let start = read_u32(bytes, fields).ok_or(Error::Truncated)?;
        let end = read_u32(bytes, fields + 4).ok_or(Error::Truncated)?;
        let size = read_u32(bytes, fields + 8).ok_or(Error::Truncated)?;
        let consistent = end >= start && end - start == size.wrapping_sub(1) && size > 0;
        if !consistent || start < self.archive.directory_end {
            return Err(Error::BadEntry);
        }
        let data = bytes.get(index(start)..=index(end)).ok_or(Error::Truncated)?;
        self.cursor = fields + 12;
        assert_eq!(u32::try_from(data.len()).ok(), Some(size));
        assert!(self.cursor <= self.archive.directory_end);
        Ok(Entry { name, data })
    }
}

impl<'a> Iterator for Entries<'a> {
    type Item = Result<Entry<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        assert!(self.cursor >= HEADER_BYTES);
        // Each entry advances the cursor by at least 17 bytes, so the directory bounds the walk.
        if self.failed || self.cursor >= self.archive.directory_end {
            return None;
        }
        let before = self.cursor;
        let entry = self.entry();
        self.failed = entry.is_err();
        assert!(self.failed || self.cursor > before);
        Some(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A two-entry archive: one stored, one packed (a DCL stream of the literal "hi").
    fn archive() -> [u8; 80] {
        let mut bytes = [0u8; 80];
        bytes[..4].copy_from_slice(MAGIC);
        bytes[4] = 1;
        let directory = [
            &5u32.to_le_bytes()[..],
            b"a.txt",
            &46u32.to_le_bytes(),
            &48u32.to_le_bytes(),
            &3u32.to_le_bytes(),
        ];
        let mut cursor = 16;
        for piece in directory {
            bytes[cursor..cursor + piece.len()].copy_from_slice(piece);
            cursor += piece.len();
        }
        bytes[12..16].copy_from_slice(&u32::try_from(cursor - 16).unwrap().to_le_bytes());
        bytes[46..49].copy_from_slice(b"abc");
        bytes
    }

    #[test]
    fn reads_the_directory() {
        let bytes = archive();
        let archive = Archive::parse(&bytes[..49]).unwrap();
        let entries: [_; 1] = core::array::from_fn(|_| archive.entries().next().unwrap().unwrap());
        assert_eq!(entries[0].name, b"a.txt");
        assert_eq!(entries[0].data, b"abc");
        assert!(entries[0].packed().is_none());
        let mut output = [0u8; 3];
        assert_eq!(entries[0].read_into(&mut output), Ok(3));
        assert_eq!(&output, b"abc");
    }

    #[test]
    fn rejects_damage() {
        let bytes = archive();
        assert_eq!(Archive::parse(&bytes[..10]).unwrap_err(), Error::Truncated);
        assert_eq!(Archive::parse(b"nope").unwrap_err(), Error::NotAnArchive);
        let truncated = Archive::parse(&bytes[..47]).unwrap();
        assert_eq!(truncated.entries().next(), Some(Err(Error::Truncated)));
    }

    /// The tags after the directory: none in the plain test archive; two written into the gap
    /// before its data read back in order, by key too; a count past the limit and a string
    /// running off the end are refused.
    #[test]
    fn reads_the_tags() {
        let bytes = archive();
        let plain = Archive::parse(&bytes[..49]).unwrap();
        assert_eq!(plain.tags().unwrap().count(), 0);
        let mut tagged = [0u8; 96];
        tagged[..37].copy_from_slice(&bytes[..37]);
        let tags: [&[u8]; 9] = [
            &2u32.to_le_bytes(),
            &2u32.to_le_bytes(),
            b"A\0",
            &3u32.to_le_bytes(),
            b"xy\0",
            &2u32.to_le_bytes(),
            b"B\0",
            &1u32.to_le_bytes(),
            b"\0",
        ];
        let mut cursor = 37;
        for piece in tags {
            tagged[cursor..cursor + piece.len()].copy_from_slice(piece);
            cursor += piece.len();
        }
        let archive = Archive::parse(&tagged).unwrap();
        let pairs: [_; 2] = core::array::from_fn({
            let mut tags = archive.tags().unwrap();
            move |_| tags.next().unwrap().unwrap()
        });
        assert_eq!(pairs, [(&b"A"[..], &b"xy"[..]), (&b"B"[..], &b""[..])]);
        assert_eq!(archive.tag(b"A"), Some(&b"xy"[..]));
        assert_eq!(archive.tag(b"C"), None);
        tagged[37..41].copy_from_slice(&(TAG_COUNT_MAX + 1).to_le_bytes());
        assert_eq!(Archive::parse(&tagged).unwrap().tags().unwrap_err(), Error::BadEntry);
        tagged[37..41].copy_from_slice(&2u32.to_le_bytes());
        tagged[41..45].copy_from_slice(&200u32.to_le_bytes());
        let mut damaged = Archive::parse(&tagged).unwrap().tags().unwrap();
        assert_eq!(damaged.next(), Some(Err(Error::Truncated)));
        assert_eq!(damaged.next(), None, "stops after the first error");
    }
}

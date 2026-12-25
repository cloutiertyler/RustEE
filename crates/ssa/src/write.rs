//! Writing an archive as `FSArchive::Create` (Low-Level Engine 1001e816) writes one: the
//! header, the directory (`WriteFAT` 1001f3d7), the tags (`WriteTags` 1001f682), then each
//! file's bytes (`WriteFATFiles` 1001f46b) at the offsets `SetFATFileOffsets` (1001f2e0) gave
//! it. The directory and the tags are sorted maps in the engine, so they are written in key
//! order; the caller passes them sorted and the writer refuses them otherwise.
//!
//! Each file goes through `FSMemoryFile::Compress` (1002313f) first: a file under 13 bytes is
//! stored as is; a longer one is imploded with a 4 KiB dictionary into a buffer as long as the
//! file, behind the `PK01` header, and stored as is when that does not fit **[likely: the
//! compressor's refusal (0x16) is read as the packed form not fitting the buffer it is given]**.

use crate::{HEADER_BYTES, MAGIC, NAME_BYTES_MAX, PACKED_HEADER_BYTES, PACKED_MAGIC, dcl, index};

/// Files under this many bytes are stored without trying to pack them (`Compress`: `< 0xd`).
pub const PACK_BYTES_MIN: u32 = 13;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The archive does not fit the caller's buffer.
    OutputFull,
    /// A name or key out of order or repeated: the engine's maps hold each once, sorted.
    Unordered,
    /// An empty name, a name longer than [`NAME_BYTES_MAX`] with its NUL, or a NUL inside it.
    BadName,
    /// More files or tags than [`crate::TAG_COUNT_MAX`], or a file of 1 GiB or more.
    TooLarge,
}

/// One file to archive: its name in the directory (`\`-separated, as the reader finds it) and
/// its unpacked bytes.
#[derive(Clone, Copy, Debug)]
pub struct File<'a> {
    pub name: &'a [u8],
    pub data: &'a [u8],
}

fn length(bytes: &[u8]) -> Result<u32, Error> {
    let found = u32::try_from(bytes.len()).ok().filter(|l| *l < crate::ARCHIVE_BYTES_MAX);
    let found = found.ok_or(Error::TooLarge)?;
    assert!(found < crate::ARCHIVE_BYTES_MAX);
    assert_eq!(index(found), bytes.len());
    Ok(found)
}

/// A string as `UString::Save` writes it: its length with the NUL, its bytes, the NUL.
fn string_bytes(text: &[u8]) -> Result<u32, Error> {
    if text.contains(&0) {
        return Err(Error::BadName);
    }
    let bytes = length(text)?.checked_add(5).ok_or(Error::TooLarge)?;
    assert!(bytes >= 5, "a length and a NUL");
    assert!(index(bytes) == text.len() + 5);
    Ok(bytes)
}

struct Cursor<'o> {
    output: &'o mut [u8],
    at: u32,
}

impl Cursor<'_> {
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let end = self.at.checked_add(length(bytes)?).ok_or(Error::OutputFull)?;
        let target = self.output.get_mut(index(self.at)..index(end)).ok_or(Error::OutputFull)?;
        target.copy_from_slice(bytes);
        assert_eq!(target.len(), bytes.len());
        self.at = end;
        assert!(index(self.at) <= self.output.len());
        Ok(())
    }

    fn word(&mut self, value: u32) -> Result<(), Error> {
        let before = self.at;
        self.bytes(&value.to_le_bytes())?;
        assert_eq!(self.at, before + 4);
        Ok(())
    }

    fn string(&mut self, text: &[u8]) -> Result<(), Error> {
        let before = self.at;
        self.word(string_bytes(text)? - 4)?;
        self.bytes(text)?;
        self.bytes(&[0])?;
        assert_eq!(self.at - before, string_bytes(text)?);
        Ok(())
    }
}

/// Stores `data` at `at` in `output` as `Compress` leaves it; returns its stored length.
fn store(data: &[u8], output: &mut [u8], at: u32) -> Result<u32, Error> {
    let size = length(data)?;
    let end = at.checked_add(size).ok_or(Error::OutputFull)?;
    let room = output.get_mut(index(at)..index(end)).ok_or(Error::OutputFull)?;
    if size >= PACK_BYTES_MIN {
        let (header, stream) = room.split_at_mut(index(PACKED_HEADER_BYTES));
        if let Ok(packed) = dcl::implode(data, stream) {
            header[..4].copy_from_slice(PACKED_MAGIC);
            header[4..8].copy_from_slice(&size.to_le_bytes());
            header[8..12].copy_from_slice(&[0; 4]);
            let stored = PACKED_HEADER_BYTES + packed;
            assert!(stored <= size, "the packed form fits the file's own length");
            return Ok(stored);
        }
    }
    room.copy_from_slice(data);
    assert_eq!(room.len(), data.len());
    assert!(size < PACK_BYTES_MIN || size >= PACKED_HEADER_BYTES);
    Ok(size)
}

/// Writes an archive of `files` (sorted by name) and `tags` (sorted by key) into `output`;
/// returns its length. The directory's offsets are those of the files as stored.
pub fn write(files: &[File<'_>], tags: &[(&[u8], &[u8])], output: &mut [u8]) -> Result<u32, Error> {
    if files.len() > index(crate::TAG_COUNT_MAX) || tags.len() > index(crate::TAG_COUNT_MAX) {
        return Err(Error::TooLarge);
    }
    if files.windows(2).any(|w| w[0].name >= w[1].name) || tags.windows(2).any(|w| w[0].0 >= w[1].0)
    {
        return Err(Error::Unordered);
    }
    let mut directory_bytes = 0u32;
    for file in files {
        let name = string_bytes(file.name)?;
        if file.name.is_empty() || name - 4 > NAME_BYTES_MAX {
            return Err(Error::BadName);
        }
        directory_bytes = directory_bytes.checked_add(name + 12).ok_or(Error::TooLarge)?;
    }
    let mut tags_bytes = 4u32;
    for (key, value) in tags {
        let pair = string_bytes(key)?.checked_add(string_bytes(value)?).ok_or(Error::TooLarge)?;
        tags_bytes = tags_bytes.checked_add(pair).ok_or(Error::TooLarge)?;
    }
    let first = HEADER_BYTES + directory_bytes + tags_bytes;
    // The files first, so the directory can name where each landed.
    let mut at = first;
    let mut cursor = Cursor { output, at: 0 };
    cursor.bytes(MAGIC)?;
    for word in [1, 0, directory_bytes] {
        cursor.word(word)?;
    }
    for file in files {
        let stored = store(file.data, cursor.output, at)?;
        // `SetFATFileOffsets`: an empty file ends where it starts.
        let end = if stored == 0 { at } else { at + stored - 1 };
        cursor.string(file.name)?;
        for word in [at, end, stored] {
            cursor.word(word)?;
        }
        at += stored;
    }
    assert_eq!(cursor.at, HEADER_BYTES + directory_bytes, "the directory as measured");
    cursor.word(u32::try_from(tags.len()).expect("bounded above"))?;
    for (key, value) in tags {
        cursor.string(key)?;
        cursor.string(value)?;
    }
    assert_eq!(cursor.at, first, "the tags as measured");
    assert!(at >= first, "the files after the tags");
    Ok(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An archive written with two files, one long and repetitive (packed) and one short
    /// (stored), and two tags, reads back through the reader: the same names, contents and
    /// tags. Unsorted names and a buffer too small are refused.
    #[test]
    fn written_archives_read_back() {
        let long = [b'e'; 400];
        let files = [
            File { name: b"civilizations\\a.civ", data: &long },
            File { name: b"civilizations\\b.civ", data: b"short" },
        ];
        let tags: [(&[u8], &[u8]); 2] = [(b"Checksum", b"12"), (b"NumScenariosCompleted", b"1")];
        let mut output = [0u8; 1024];
        let written = write(&files, &tags, &mut output).unwrap();
        let archive = crate::Archive::parse(&output[..index(written)]).unwrap();
        assert_eq!(archive.tag(b"Checksum"), Some(&b"12"[..]));
        assert_eq!(archive.tag(b"NumScenariosCompleted"), Some(&b"1"[..]));
        let mut read = 0;
        for (entry, file) in archive.entries().zip(&files) {
            let entry = entry.unwrap();
            assert_eq!(entry.name, file.name);
            let mut back = [0u8; 400];
            let size = entry.read_into(&mut back).unwrap();
            assert_eq!(&back[..index(size)], file.data);
            read += 1;
        }
        assert_eq!(read, 2);
        assert!(archive.entries().next().unwrap().unwrap().packed().is_some(), "packed");
        let swapped = [files[1], files[0]];
        assert_eq!(write(&swapped, &tags, &mut output), Err(Error::Unordered));
        assert_eq!(write(&files, &tags, &mut output[..40]), Err(Error::OutputFull));
    }
}

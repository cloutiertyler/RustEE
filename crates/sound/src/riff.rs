//! RIFF chunks, as DirectMusic's files (`.sgt`, `.sty`, `.dls`) are made of them: a four-byte
//! id, a little-endian length and the body, padded to an even size. `RIFF` and `LIST` chunks
//! carry a four-byte form and then children. Everything is read from borrowed bytes; a chunk that
//! runs past its parent is cut at the parent's end, as the WAV reader cuts its data.

/// Chunks walked in one list at most: the largest list in the game's music (a style's patterns
/// and parts) holds about 1,300.
pub const CHILDREN_MAX: u32 = 1 << 14;

/// One chunk: its id, its form for `RIFF` and `LIST` (else zero), and its body after the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk<'a> {
    pub id: [u8; 4],
    pub form: [u8; 4],
    pub body: &'a [u8],
}

impl<'a> Chunk<'a> {
    /// Whether this is a `LIST` (or `RIFF`) of form `form`.
    pub fn is_list(&self, form: &[u8; 4]) -> bool {
        let list = &self.id == b"LIST" || &self.id == b"RIFF";
        assert!(form != &[0; 4], "a list has a form");
        assert!(self.body.len() < 1 << 31, "a chunk within a file");
        list && &self.form == form
    }

    /// The chunk's children (a list's).
    pub fn children(&self) -> Chunks<'a> {
        let chunks = Chunks::new(self.body);
        assert!(chunks.bytes.len() == self.body.len(), "the body's chunks");
        assert!(chunks.walked == 0, "from the start");
        chunks
    }

    /// The first child with id `id`.
    pub fn find(&self, id: &[u8; 4]) -> Option<Chunk<'a>> {
        assert!(id != b"LIST" && id != b"RIFF", "lists are found by form");
        let found = self.children().find(|c| &c.id == id);
        assert!(found.is_none_or(|c| &c.id == id), "the id asked for");
        found
    }

    /// The first child list of form `form`.
    pub fn list(&self, form: &[u8; 4]) -> Option<Chunk<'a>> {
        assert!(form != &[0; 4], "a list has a form");
        let found = self.children().find(|c| c.is_list(form));
        assert!(found.is_none_or(|c| &c.form == form), "the form asked for");
        found
    }
}

/// The chunks of a body, in order.
#[derive(Clone, Debug)]
pub struct Chunks<'a> {
    bytes: &'a [u8],
    at: usize,
    walked: u32,
}

impl<'a> Chunks<'a> {
    pub fn new(bytes: &'a [u8]) -> Chunks<'a> {
        let chunks = Chunks { bytes, at: 0, walked: 0 };
        assert_eq!(chunks.at, 0, "from the start");
        assert!(chunks.bytes.len() == bytes.len(), "over the bytes given");
        chunks
    }
}

impl<'a> Iterator for Chunks<'a> {
    type Item = Chunk<'a>;

    fn next(&mut self) -> Option<Chunk<'a>> {
        if self.walked >= CHILDREN_MAX {
            return None;
        }
        let head = self.bytes.get(self.at..self.at.checked_add(8)?)?;
        let id = [head[0], head[1], head[2], head[3]];
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let start = self.at + 8;
        let end = start.saturating_add(size).min(self.bytes.len());
        let body = &self.bytes[start..end];
        let list = &id == b"LIST" || &id == b"RIFF";
        let (form, body) = match (list, body.get(..4)) {
            (true, Some(f)) => ([f[0], f[1], f[2], f[3]], &body[4..]),
            (true, None) => return None,
            (false, _) => ([0; 4], body),
        };
        self.at = start.saturating_add(size).saturating_add(size & 1);
        self.walked += 1;
        assert!(self.at > start - 8, "the walk moves forward");
        assert!(body.len() <= size, "no more than the chunk says");
        Some(Chunk { id, form, body })
    }
}

/// A whole file: its outer `RIFF` chunk if its form is `form`.
pub fn file<'a>(bytes: &'a [u8], form: &[u8; 4]) -> Option<Chunk<'a>> {
    let outer = Chunks::new(bytes).next()?;
    assert!(outer.body.len() <= bytes.len(), "inside the file");
    assert!(form != &[0; 4], "a file has a form");
    (&outer.id == b"RIFF" && &outer.form == form).then_some(outer)
}

pub fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let pair = bytes.get(at..at.checked_add(2)?)?;
    assert_eq!(pair.len(), 2, "two bytes");
    assert!(at + 2 <= bytes.len(), "inside");
    Some(u16::from_le_bytes([pair[0], pair[1]]))
}

pub fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let quad = bytes.get(at..at.checked_add(4)?)?;
    assert_eq!(quad.len(), 4, "four bytes");
    assert!(at + 4 <= bytes.len(), "inside");
    Some(u32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]]))
}

pub fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    let value = u32_at(bytes, at)?;
    let signed = i32::from_le_bytes(value.to_le_bytes());
    assert_eq!(signed.to_le_bytes(), value.to_le_bytes(), "the same bits");
    assert!(at + 4 <= bytes.len(), "inside");
    Some(signed)
}

/// An array chunk as DirectMusic writes them: a record size, then records of that size. Returns
/// the size and the records' bytes (whole records only); `None` for a size below `least`.
pub fn records(body: &[u8], least: usize) -> Option<(usize, &[u8])> {
    let size = u32_at(body, 0)? as usize;
    if size < least || size > 1 << 12 {
        return None;
    }
    let whole = (body.len() - 4) / size * size;
    let records = &body[4..4 + whole];
    assert_eq!(records.len() % size, 0, "whole records");
    assert!(size >= least, "records hold what is read");
    Some((size, records))
}

/// Whether a UTF-16 name (a `file` or `UNAM` chunk, NUL-terminated) equals `ascii`, ignoring
/// case: the files name each other this way.
pub fn name_is(utf16: &[u8], ascii: &str) -> bool {
    let units = utf16.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]]));
    let mut named = units.take_while(|u| *u != 0);
    let mut asked = ascii.bytes();
    let mut compared = 0u32;
    loop {
        compared += 1;
        match (named.next(), asked.next()) {
            (None, None) => break true,
            (Some(n), Some(a))
                if u8::try_from(n).is_ok_and(|n| n < 0x80 && n.eq_ignore_ascii_case(&a)) => {}
            _ => break false,
        }
        assert!(compared as usize <= utf16.len(), "a unit per two bytes");
    }
}

/// A UTF-16 name as ASCII into `into` (other characters become `?`); returns its length.
pub fn name_into(utf16: &[u8], into: &mut [u8]) -> usize {
    let units = utf16.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]]));
    let mut length = 0;
    for (slot, unit) in into.iter_mut().zip(units.take_while(|u| *u != 0)) {
        *slot = u8::try_from(unit).ok().filter(u8::is_ascii).unwrap_or(b'?');
        length += 1;
    }
    assert!(length <= into.len(), "within the buffer");
    assert!(into[..length].is_ascii(), "ASCII out");
    length
}

#[cfg(test)]
mod tests {
    use super::{Chunks, file, name_is, records};

    /// A RIFF file with a list and a plain chunk walks into both; an odd chunk is padded; a
    /// chunk longer than its parent is cut; names compare ignoring case.
    #[test]
    fn walks_lists_and_chunks() {
        let mut bytes = b"RIFF\x1e\0\0\0TEST".to_vec();
        bytes.extend_from_slice(b"LIST\x0a\0\0\0lstaabc\x01\0\0\0x\0");
        bytes.extend_from_slice(b"zzzz\x40\0\0\0");
        let outer = file(&bytes, b"TEST").unwrap();
        let children: std::vec::Vec<_> = outer.children().collect();
        assert_eq!(children.len(), 2);
        assert!(children[0].is_list(b"lsta"));
        assert_eq!(children[0].find(b"abc\x01"), None, "the list holds a cut chunk");
        assert!(children[1].body.is_empty(), "cut at the end");
        assert!(file(&bytes, b"NOPE").is_none());
        assert_eq!(Chunks::new(b"ab").count(), 0, "too short for a header");
        assert!(name_is(b"H\0o\0n\0o\0r\0.\0s\0t\0y\0\0\0", "honor.STY"));
        assert!(!name_is(b"H\0o\0\0\0", "Hon"));
        let (size, all) = records(b"\x02\0\0\0abcde", 2).unwrap();
        assert_eq!((size, all.len()), (2, 4), "whole records only");
        extern crate std;
    }
}

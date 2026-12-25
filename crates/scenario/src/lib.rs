//! Empire Earth's scenario files (`.scn`; saved games share the container).
//!
//! Layout, all integers little-endian:
//!
//! ```text
//! u32 length of the rest
//! header      (EEPSaveGameHeader::Restore): name, description, version, players, options...
//! chunks      until the end: u32 major, u32 minor, i32 kind, u32 size, then size bytes
//! ```
//!
//! A chunk's body is either stored or packed like a `.ssa` entry: `"PK01"`, the unpacked size,
//! a reserved word, then a PKWARE DCL stream. Chunk kinds name the game's persistent classes
//! ([`ChunkKind`]); the map is decoded by [`map`], the players and their units by [`players`],
//! the triggers by [`triggers`], the world's settings by [`world`], the physics with the game
//! clock by [`physics`], and the checksums, camera, calamities and environment by [`small`].
//! Campaigns, archives of scenarios with a list of them, are read by [`campaign`].
//!
//! The crate never allocates: it borrows the file and explodes into caller-provided buffers.
//!
//! # Modules
//!
//! The crate root reads the header and the chunk directory.
//!
//! - `blank`: a new, blank scenario, as the editor's "new map" starts from.
//! - `board`: a unit put aboard a carrier in a players chunk, as the editor places one.
//! - `calamity_fields`: the calamities chunk in full, read and written field for field.
//! - `computer_fields`: a computer player's managers and tuning, read and written field for
//!   field.
//! - `campaign`: campaign archives and their list of scenarios.
//! - `campaign_password`: a campaign's password as the file keeps it, encrypted and decrypted.
//! - `check`: the check a saved game passes before it loads: its format and its chunk kinds.
//! - `delete`: the scenario editor's Delete and Bulldozer, applied to a players chunk.
//! - `effect_fields`: the effects chunk (kind 10) in full: every effect in play, read and
//!   written field for field.
//! - `elevation`: the scenario editor's elevation brush, applied to a map chunk.
//! - `explored`: the exploration forgotten as the scenario editor saves a map chunk.
//! - `facing`: the scenario editor's rotation, applied to a unit in a players chunk.
//! - `fresh`: a unit entry written from its class, as the editor saves a unit it just made.
//! - `header`: the header in full, read and written field for field.
//! - `map`: the map chunk (kind 4).
//! - `mesh`: a map chunk's tiles and vertices by grid position, and the terrain brush's colour pass.
//! - `map_fields`: the map chunk in full, read and written field for field.
//! - `physics`: the multiplayer chunk (kind 8), with the game clock.
//! - `physics_fields`: the multiplayer chunk in full, read and written field for field.
//! - `persist`: one description of a record for reading and writing it.
//! - `players`: the players chunk (kind 5): every player and every unit.
//! - `players_fields`: the players chunk in full, read and written field for field.
//! - `put_down`: a unit put down elsewhere in a players chunk, as the editor's move does.
//! - `rewrite`: writing play's state back into a players chunk.
//! - `small`: the smaller chunks: checksums, camera, calamities, environment.
//! - `triggers`: the scenario chunk (kind 6): triggers and the pools they draw on.
//! - `triggers::write`: writing the scenario chunk back, byte for byte.
//! - `upgrade_levels`: a class's upgrade levels, read and changed as the editor's status box does.
//! - `world`: the world chunk (kind 7): the game's settings.
//! - `writer`: writing fields as the original's persistent stream does.

#![no_std]

pub mod blank;
pub mod board;
pub mod calamity_fields;
pub mod campaign;
pub mod campaign_password;
pub mod check;
pub mod computer_fields;
pub mod delete;
pub mod effect_fields;
pub mod elevation;
pub mod explored;
pub mod facing;
pub mod fresh;
pub mod header;
pub mod map;
pub mod map_fields;
pub mod mesh;
pub mod persist;
pub mod physics;
pub mod physics_fields;
pub mod players;
pub mod players_fields;
pub mod put_down;
pub mod rewrite;
pub mod small;
pub mod triggers;
pub mod upgrade_levels;
pub mod world;
mod writer;

/// The largest file accepted; campaign scenarios are under 250 KB.
pub const FILE_BYTES_MAX: u32 = 1 << 28;
/// The longest string in a header; real ones are under 4 KB.
pub const STRING_BYTES_MAX: u32 = 1 << 16;
/// Player slots in the header's game options.
pub const PLAYER_SLOTS: u32 = 16;
/// The most chunks a file lists; every campaign scenario has 11.
pub const CHUNK_COUNT_MAX: u32 = 64;
const PACKED_HEADER_BYTES: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    TooLarge,
    Truncated,
    /// The leading length does not match the file.
    WrongLength,
    /// The game rejects files older than this format (major 0, minor below 0xc5).
    UnsupportedVersion {
        major: u32,
        minor: u32,
    },
    BadChunk,
    Dcl(ssa::dcl::Error),
    /// A structure the reader does not decode yet (tile objects, say).
    Unsupported,
    /// A count or size is out of range.
    Malformed,
    /// The output buffer is too small for what is written.
    OutputSmall,
}

/// The chunk kinds the game's loader dispatches on (`FUN_0053db9c`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkKind {
    Checksum,
    Generic,
    Camera,
    Map,
    Players,
    Scenario,
    World,
    Effects,
    Calamities,
    Environment,
    Other(i32),
}

impl ChunkKind {
    pub fn from_code(code: i32) -> ChunkKind {
        let kind = match code {
            1 => ChunkKind::Checksum,
            2 => ChunkKind::Generic,
            3 => ChunkKind::Camera,
            4 => ChunkKind::Map,
            5 => ChunkKind::Players,
            6 => ChunkKind::Scenario,
            7 => ChunkKind::World,
            10 => ChunkKind::Effects,
            11 => ChunkKind::Calamities,
            12 => ChunkKind::Environment,
            other => ChunkKind::Other(other),
        };
        assert!(!matches!(kind, ChunkKind::Other(c) if (1..=7).contains(&c)));
        assert!(
            matches!(kind, ChunkKind::Other(_)) == !matches!(code, 1..=7 | 10..=12),
            "exactly the dispatched kinds other than 8 and 9 are named"
        );
        kind
    }

    /// The code the file holds for this kind; the inverse of [`ChunkKind::from_code`].
    pub fn code(self) -> i32 {
        let code = match self {
            ChunkKind::Checksum => 1,
            ChunkKind::Generic => 2,
            ChunkKind::Camera => 3,
            ChunkKind::Map => 4,
            ChunkKind::Players => 5,
            ChunkKind::Scenario => 6,
            ChunkKind::World => 7,
            ChunkKind::Effects => 10,
            ChunkKind::Calamities => 11,
            ChunkKind::Environment => 12,
            ChunkKind::Other(other) => other,
        };
        assert_eq!(ChunkKind::from_code(code), self, "codes round-trip");
        assert!(!matches!(self, ChunkKind::Other(c) if (1..=7).contains(&c)), "named kinds");
        code
    }
}

/// Reads bytes in order, failing cleanly at the end.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cursor<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) offset: u32,
}

impl<'a> Cursor<'a> {
    pub(crate) fn take(&mut self, length: u32) -> Result<&'a [u8], Error> {
        let end = self.offset.checked_add(length).ok_or(Error::Truncated)?;
        let taken = self.bytes.get(index(self.offset)..index(end)).ok_or(Error::Truncated)?;
        self.offset = end;
        assert_eq!(taken.len(), index(length));
        assert!(index(self.offset) <= self.bytes.len());
        Ok(taken)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, Error> {
        let byte = self.take(1)?[0];
        assert!(self.offset > 0);
        assert!(index(self.offset) <= self.bytes.len(), "read inside the bytes");
        Ok(byte)
    }

    pub(crate) fn u32(&mut self) -> Result<u32, Error> {
        let bytes = self.take(4)?;
        assert_eq!(bytes.len(), 4);
        assert!(self.offset >= 4, "a whole word read");
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub(crate) fn i32(&mut self) -> Result<i32, Error> {
        let value = self.u32()?;
        let signed = i32::from_le_bytes(value.to_le_bytes());
        assert_eq!(signed < 0, value >= 1 << 31);
        assert_eq!(u32::from_le_bytes(signed.to_le_bytes()), value, "the same bits");
        Ok(signed)
    }

    pub(crate) fn f32(&mut self) -> Result<f32, Error> {
        let bits = self.u32()?;
        let value = f32::from_bits(bits);
        assert_eq!(value.to_bits(), bits, "the bits round-trip, NaN payloads included");
        assert!(self.offset >= 4, "a whole word read");
        Ok(value)
    }

    /// A `UString` as `UString::Load` reads it: a `u32` length, then that many bytes, which
    /// include a trailing NUL. The result drops the NUL.
    pub(crate) fn string(&mut self) -> Result<&'a [u8], Error> {
        let length = self.u32()?;
        if length > STRING_BYTES_MAX {
            return Err(Error::Malformed);
        }
        let bytes = self.take(length)?;
        assert!(bytes.len() <= index(STRING_BYTES_MAX));
        let text = bytes.strip_suffix(&[0]).unwrap_or(bytes);
        assert!(bytes.len() - text.len() <= 1, "only the one trailing NUL is dropped");
        Ok(text)
    }

    pub(crate) fn at_end(&self) -> bool {
        assert!(index(self.offset) <= self.bytes.len());
        index(self.offset) == self.bytes.len()
    }
}

pub(crate) fn index(offset: u32) -> usize {
    const _: () = assert!(usize::BITS >= u32::BITS);
    let index = offset as usize;
    assert_eq!(index as u64, u64::from(offset));
    index
}

/// What the header says about the scenario. The game options it also holds are skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header<'a> {
    pub name: &'a [u8],
    pub description: &'a [u8],
    pub major: u32,
    pub minor: u32,
    /// The player names, joined by spaces.
    pub players: &'a [u8],
    pub date: &'a [u8],
    /// How many chunk kinds the header lists.
    pub chunk_count: u32,
    /// The scenario's seven texts (`FUN_005b56ca` loads them into consecutive fields of one
    /// object, offsets 0 to 0x78 by 0x14). Told apart by content in the user's campaigns:
    /// index 5 is the briefing (introduction and objectives) and index 1 the hints; index 2,
    /// the longest, is likely the history.
    pub texts: [&'a [u8]; 7],
    /// The game's options: ten words (2 the variant, 8 the wonders needed) and eight flags (0
    /// victory allowed).
    pub options: [u32; 10],
    pub flags: [u8; 8],
    /// Where the seven texts begin and end in the header as the file holds it
    /// ([`Scenario::header_bytes`]), for [`set_header_text`].
    pub texts_span: (u32, u32),
}

/// A scenario file: its header and the chunks after it.
#[derive(Clone, Copy, Debug)]
pub struct Scenario<'a> {
    pub header: Header<'a>,
    /// The header as the file holds it, between the leading length and the chunks.
    pub header_bytes: &'a [u8],
    chunks: &'a [u8],
}

impl<'a> Scenario<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Scenario<'a>, Error> {
        let length = u32::try_from(bytes.len()).ok().filter(|l| *l <= FILE_BYTES_MAX);
        let length = length.ok_or(Error::TooLarge)?;
        let mut cursor = Cursor { bytes, offset: 0 };
        if u64::from(cursor.u32()?) + 4 != u64::from(length) {
            return Err(Error::WrongLength);
        }
        let header = header(&mut cursor)?;
        let chunks = &bytes[index(cursor.offset)..];
        let header_bytes = &bytes[4..index(cursor.offset)];
        assert!(chunks.len() < bytes.len());
        assert!(header.major != 0 || header.minor >= 0xc5, "header rejects older versions");
        Ok(Scenario { header, header_bytes, chunks })
    }

    pub fn chunks(&self) -> Chunks<'a> {
        assert!(self.header.chunk_count <= CHUNK_COUNT_MAX);
        Chunks { cursor: Cursor { bytes: self.chunks, offset: 0 }, failed: false, read: 0 }
    }

    /// Whether the loader takes every chunk (`LoadSavedGameChunk_0053db9c`): as many as the
    /// header's list names, each chunk's frame reading and its kind one the dispatch has a case
    /// for, 1 to 8 and 10 to 12. Any other kind, 9 included, fails the load ("Load game file is
    /// corrupt", `LoadSavedGameFile_0053dfe7`), as does a chunk that does not read. A
    /// second chunk of a kind is refused too **[port]**: the original takes each in turn, so the
    /// last of a kind stands (0053db9c), where the port reads the first; no file at hand has two.
    /// Returns the chunks taken.
    pub fn check_dispatch(&self) -> Result<u32, Error> {
        let (mut count, mut seen) = (0u32, 0u32);
        for chunk in self.chunks().take(index(self.header.chunk_count)) {
            let code = chunk?.kind.code();
            if !matches!(code, 1..=8 | 10..=12) {
                return Err(Error::BadChunk);
            }
            if seen & 1 << code != 0 {
                return Err(Error::BadChunk);
            }
            seen |= 1 << code;
            count += 1;
        }
        // A chunk the list names past the file's end does not read either.
        if count < self.header.chunk_count {
            return Err(Error::Truncated);
        }
        assert!(count <= CHUNK_COUNT_MAX, "a bounded list");
        assert_eq!(count, self.header.chunk_count, "every chunk the header lists");
        Ok(count)
    }
}

/// The header, as `EEPSaveGameHeader::Restore` reads it (`FUN_0053f496`, `FUN_0053f4ec`), with
/// the game options (`FUN_0052501a`, 16 player slots by `FUN_00524830`) and the scenario's text
/// (`FUN_005b56ca`) skipped field by field.
fn header<'a>(cursor: &mut Cursor<'a>) -> Result<Header<'a>, Error> {
    let start = cursor.offset;
    let name = cursor.string()?;
    let description = cursor.string()?;
    let (major, minor) = (cursor.u32()?, cursor.u32()?);
    if major == 0 && minor < 0xc5 {
        return Err(Error::UnsupportedVersion { major, minor });
    }
    let players = cursor.string()?;
    let date = cursor.string()?;
    cursor.u32()?;
    for _ in 0..PLAYER_SLOTS {
        cursor.u32()?;
        cursor.string()?;
        cursor.take(4 * 5 + 3)?; // An f32, four u32 and three flags.
    }
    // Ten words of options, then eight flags (`FUN_0052501a`; `notes/players.md` 4): word 2 is
    // the game variant and word 8 the wonders needed for victory; flag 0 is victory allowed.
    let options_at = cursor.offset;
    let mut options = [0u32; 10];
    for word in &mut options {
        *word = cursor.u32()?;
    }
    let mut flags = [0u8; 8];
    for flag in &mut flags {
        *flag = cursor.u8()?;
    }
    assert_eq!(cursor.offset - options_at, 4 * 10 + 8, "ten words and eight flags");
    assert!(options_at > 0, "the options follow the header's earlier fields");
    assert!(cursor.offset as usize <= cursor.bytes.len(), "read inside the file");
    cursor.string()?;
    cursor.string()?;
    cursor.u32()?;
    cursor.u8()?;
    if major != 0 || minor >= 200 {
        cursor.string()?;
    }
    cursor.u32()?;
    // A negative count lists none: the loader's loop runs while its index is below it.
    let chunk_count = u32::try_from(cursor.i32()?.max(0)).expect("not negative");
    if chunk_count > CHUNK_COUNT_MAX {
        return Err(Error::Malformed);
    }
    cursor.take(4 * chunk_count)?;
    // Relative to the header's own first byte, as `Scenario::header_bytes` holds it.
    let texts_start = cursor.offset - start;
    let mut texts: [&[u8]; 7] = [&[]; 7];
    for text in &mut texts {
        *text = cursor.string()?;
    }
    let texts_span = (texts_start, cursor.offset - start);
    assert!(texts_span.1 >= texts_span.0 + 4 * 7, "seven lengths at least");
    assert!(texts.iter().all(|t| t.len() <= cursor.bytes.len()), "texts within the file");
    assert_eq!(texts.len(), 7, "the seven texts");
    cursor.u32()?;
    assert!(chunk_count <= CHUNK_COUNT_MAX);
    assert!(major != 0 || minor >= 0xc5);
    Ok(Header {
        name,
        description,
        major,
        minor,
        players,
        date,
        chunk_count,
        texts,
        options,
        flags,
        texts_span,
    })
}

/// Writes `header` (a file's [`Scenario::header_bytes`]) into `output` with its text `slot`
/// replaced by `text`, written as `UString::Save` writes a string (its length with the NUL,
/// the bytes, the NUL); the other texts and every other field are kept as they are. Returns
/// the bytes written.
pub fn set_header_text(
    header: &[u8],
    slot: u32,
    text: &[u8],
    output: &mut [u8],
) -> Result<u32, Error> {
    if slot >= 7 || text.len() >= index(STRING_BYTES_MAX) {
        return Err(Error::Malformed);
    }
    let parsed = self::header(&mut Cursor { bytes: header, offset: 0 })?;
    let (texts_start, texts_end) = parsed.texts_span;
    let mut at = 0usize;
    put(output, &mut at, &header[..index(texts_start)])?;
    let mut texts = Cursor { bytes: header, offset: texts_start };
    for each in 0..7 {
        let before = texts.offset;
        texts.string()?;
        if each == slot {
            let stored = u32::try_from(text.len()).map_err(|_| Error::TooLarge)? + 1;
            put(output, &mut at, &stored.to_le_bytes())?;
            put(output, &mut at, text)?;
            put(output, &mut at, &[0])?;
        } else {
            put(output, &mut at, &header[index(before)..index(texts.offset)])?;
        }
    }
    assert_eq!(texts.offset, texts_end, "the seven texts, as the header read them");
    put(output, &mut at, &header[index(texts_end)..])?;
    assert!(at + index(texts_end - texts_start) >= header.len(), "the rest is in");
    u32::try_from(at).map_err(|_| Error::TooLarge)
}

/// Writes `file` again into `output` with its header replaced by `header` (as
/// [`Scenario::header_bytes`] holds one) and every chunk copied as the file holds it, packed or
/// not. Returns the bytes written.
pub fn replace_header(file: &[u8], header: &[u8], output: &mut [u8]) -> Result<u32, Error> {
    let parsed = Scenario::parse(file)?;
    let mut chunks = [Chunk { major: 0, minor: 0, kind: ChunkKind::Other(0), body: &[] };
        CHUNK_COUNT_MAX as usize];
    let mut count = 0usize;
    for chunk in parsed.chunks() {
        chunks[count] = chunk?;
        count += 1;
    }
    let length = write_chunks(header, &chunks[..count], output, Bodies::AsTheyAre)?;
    assert!(count <= CHUNK_COUNT_MAX as usize, "the chunks iterator stops at the bound");
    assert!(index(length) >= 4 + header.len(), "the header is in");
    Ok(length)
}

/// One chunk: its kind and its body, stored or packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chunk<'a> {
    pub major: u32,
    pub minor: u32,
    pub kind: ChunkKind,
    pub body: &'a [u8],
}

impl<'a> Chunk<'a> {
    /// `Some((unpacked size, DCL stream))` when the body is packed.
    pub fn packed(&self) -> Option<(u32, &'a [u8])> {
        if self.body.get(..4) != Some(ssa::PACKED_MAGIC.as_slice()) {
            return None;
        }
        let mut cursor = Cursor { bytes: self.body, offset: 4 };
        let unpacked = cursor.u32().ok()?;
        let stream = self.body.get(index(PACKED_HEADER_BYTES)..)?;
        assert!(stream.len() < self.body.len());
        assert_eq!(&self.body[..4], ssa::PACKED_MAGIC.as_slice());
        Some((unpacked, stream))
    }

    /// How many bytes [`Chunk::read_into`] needs.
    pub fn unpacked_bytes(&self) -> u32 {
        let stored = u32::try_from(self.body.len()).expect("files are under FILE_BYTES_MAX");
        let unpacked = self.packed().map_or(stored, |(unpacked, _)| unpacked);
        assert!(self.packed().is_some() || unpacked == stored);
        unpacked
    }

    /// The body, exploded into `output` if packed, otherwise copied. Returns the bytes written.
    pub fn read_into(&self, output: &mut [u8]) -> Result<u32, Error> {
        let written = match self.packed() {
            Some((unpacked, stream)) => {
                let target = output.get_mut(..index(unpacked)).ok_or(Error::BadChunk)?;
                let written = ssa::dcl::explode(stream, target).map_err(Error::Dcl)?;
                if written != unpacked {
                    return Err(Error::Dcl(ssa::dcl::Error::WrongLength));
                }
                written
            }
            None => {
                let target = output.get_mut(..self.body.len()).ok_or(Error::BadChunk)?;
                target.copy_from_slice(self.body);
                u32::try_from(self.body.len()).expect("files are under FILE_BYTES_MAX")
            }
        };
        assert!(index(written) <= output.len());
        assert!(self.packed().is_some() || index(written) == self.body.len());
        Ok(written)
    }
}

/// The chunks, in file order. Iteration stops after the first malformed chunk, yielded as an
/// error.
#[derive(Clone, Copy, Debug)]
pub struct Chunks<'a> {
    cursor: Cursor<'a>,
    failed: bool,
    read: u32,
}

impl<'a> Iterator for Chunks<'a> {
    type Item = Result<Chunk<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.cursor.at_end() {
            return None;
        }
        if self.read == CHUNK_COUNT_MAX {
            self.failed = true;
            return Some(Err(Error::Malformed));
        }
        let before = self.cursor.offset;
        let chunk = self.chunk();
        self.failed = chunk.is_err();
        self.read += 1;
        assert!(self.failed || self.cursor.offset > before);
        assert!(self.read <= CHUNK_COUNT_MAX);
        Some(chunk)
    }
}

impl<'a> Chunks<'a> {
    fn chunk(&mut self) -> Result<Chunk<'a>, Error> {
        let (major, minor) = (self.cursor.u32()?, self.cursor.u32()?);
        let kind = ChunkKind::from_code(self.cursor.i32()?);
        let size = self.cursor.u32()?;
        let body = self.cursor.take(size)?;
        assert_eq!(body.len(), index(size));
        assert!(self.cursor.offset >= 16 + size, "a chunk is a 16-byte header and its body");
        Ok(Chunk { major, minor, kind, body })
    }
}

/// Writes a scenario file into `output`: the leading length, `header` as a file holds it (see
/// [`Scenario::header_bytes`]), then each chunk with its body stored, not packed. A stored body
/// is one without the packed marker, which the reader copies as it is; the game's file layer
/// reads stored entries the same way in `.ssa` archives **[likely for chunks]**. Returns the
/// bytes written.
pub fn write(header: &[u8], chunks: &[Chunk<'_>], output: &mut [u8]) -> Result<u32, Error> {
    let length = write_chunks(header, chunks, output, Bodies::Stored)?;
    assert!(length >= 4, "the leading length at least");
    assert!(index(length) <= output.len(), "inside the output");
    Ok(length)
}

/// Writes a scenario as [`write`] does, but with every chunk body packed as the game packs
/// them: `"PK01"`, the unpacked size, a zero reserved word, then a DCL stream ([`ssa::dcl::implode`], binary mode, a
/// 4 KiB dictionary). The streams are valid for the game's exploder, though not necessarily
/// the bytes its own packer wrote.
pub fn write_packed(header: &[u8], chunks: &[Chunk<'_>], output: &mut [u8]) -> Result<u32, Error> {
    let length = write_chunks(header, chunks, output, Bodies::Packed)?;
    assert!(length >= 4, "the leading length at least");
    assert!(index(length) <= output.len(), "inside the output");
    Ok(length)
}

/// Writes `file` again into `output` with some chunks' bodies replaced: each `(kind, body)`
/// replaces the body of the file's chunk of that kind, stored (unpacked), with the chunk's
/// version kept; every other chunk is copied as the file holds it, packed or not. The game
/// reads each chunk on its own, so stored and packed chunks may mix **[likely]**. A kind the
/// file does not hold, or a body that begins like a packed one, is refused. Returns the bytes
/// written.
pub fn replace_chunks(
    file: &[u8],
    bodies: &[(ChunkKind, &[u8])],
    output: &mut [u8],
) -> Result<u32, Error> {
    let parsed = Scenario::parse(file)?;
    let mut chunks = [Chunk { major: 0, minor: 0, kind: ChunkKind::Other(0), body: &[] };
        CHUNK_COUNT_MAX as usize];
    let mut count = 0usize;
    let mut replaced = 0usize;
    for chunk in parsed.chunks() {
        let mut chunk = chunk?;
        if let Some((_, body)) = bodies.iter().find(|(kind, _)| *kind == chunk.kind) {
            if body.get(..4) == Some(ssa::PACKED_MAGIC.as_slice()) {
                return Err(Error::BadChunk);
            }
            chunk.body = body;
            replaced += 1;
        }
        chunks[count] = chunk;
        count += 1;
    }
    if replaced != bodies.len() {
        return Err(Error::BadChunk);
    }
    let written = &chunks[..count];
    let kept = bodies.iter().all(|(k, b)| written.iter().any(|c| c.kind == *k && c.body == *b));
    assert!(kept, "every replacement is among the chunks written");
    let length = write_chunks(parsed.header_bytes, written, output, Bodies::AsTheyAre)?;
    assert!(count <= CHUNK_COUNT_MAX as usize, "the chunks iterator stops at the bound");
    assert!(index(length) >= 4 + parsed.header_bytes.len(), "the header is in");
    Ok(length)
}

/// How [`write_chunks`] writes the bodies it is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bodies {
    /// Each stored; none may begin like a packed body.
    Stored,
    /// Each packed.
    Packed,
    /// Each as it is, packed bodies included.
    AsTheyAre,
}

/// Copies `bytes` into `output` at `at`, moving `at` past them.
fn put(output: &mut [u8], at: &mut usize, bytes: &[u8]) -> Result<(), Error> {
    let end = at.checked_add(bytes.len()).ok_or(Error::TooLarge)?;
    output.get_mut(*at..end).ok_or(Error::OutputSmall)?.copy_from_slice(bytes);
    assert_eq!(&output[*at..end], bytes, "copied");
    assert!(end <= output.len(), "within the output");
    *at = end;
    Ok(())
}

fn write_chunks(
    header: &[u8],
    chunks: &[Chunk<'_>],
    output: &mut [u8],
    bodies: Bodies,
) -> Result<u32, Error> {
    let pack = bodies == Bodies::Packed;
    if chunks.len() > CHUNK_COUNT_MAX as usize {
        return Err(Error::Malformed);
    }
    let mut at = 4usize;
    put(output, &mut at, header)?;
    for chunk in chunks {
        let magic = chunk.body.get(..4) == Some(ssa::PACKED_MAGIC.as_slice());
        if bodies == Bodies::Stored && magic {
            // A stored body may not begin like a packed one, or it would be read as packed.
            return Err(Error::BadChunk);
        }
        put(output, &mut at, &chunk.major.to_le_bytes())?;
        put(output, &mut at, &chunk.minor.to_le_bytes())?;
        put(output, &mut at, &chunk.kind.code().to_le_bytes())?;
        let size_at = at;
        put(output, &mut at, &[0; 4])?;
        let before = at;
        if pack {
            let unpacked = u32::try_from(chunk.body.len()).map_err(|_| Error::TooLarge)?;
            put(output, &mut at, ssa::PACKED_MAGIC.as_slice())?;
            put(output, &mut at, &unpacked.to_le_bytes())?;
            // The reserved word is zero in every packed chunk of the user's scenarios.
            put(output, &mut at, &[0; 4])?;
            let target = output.get_mut(at..).ok_or(Error::OutputSmall)?;
            let stream = ssa::dcl::implode(chunk.body, target).map_err(|_| Error::OutputSmall)?;
            at += index(stream);
        } else {
            put(output, &mut at, chunk.body)?;
            assert_eq!(at - before, chunk.body.len(), "the whole body");
        }
        assert_eq!(before, size_at + 4, "the body follows its size");
        let size = u32::try_from(at - before).map_err(|_| Error::TooLarge)?;
        output[size_at..size_at + 4].copy_from_slice(&size.to_le_bytes());
        assert!(pack || index(size) == chunk.body.len(), "a stored body as it is");
    }
    let length = u32::try_from(at).ok().filter(|l| *l <= FILE_BYTES_MAX).ok_or(Error::TooLarge)?;
    output.get_mut(..4).ok_or(Error::OutputSmall)?.copy_from_slice(&(length - 4).to_le_bytes());
    assert_eq!(output[..4], (length - 4).to_le_bytes(), "the leading length");
    assert!(length >= 4 + u32::try_from(header.len()).expect("checked"), "the header is in");
    assert!(index(length) <= output.len(), "inside the output");
    Ok(length)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;

    /// A new scenario (both chunks packed) with its players chunk replaced: the new body is
    /// stored and reads back as given, the map is copied as it was, packed, and a kind the file
    /// lacks or a body that looks packed is refused.
    #[test]
    fn chunks_are_replaced_and_the_rest_kept() {
        let mut scratch = vec![0u8; blank::scratch_bytes(8, 8).unwrap() as usize];
        let mut file = vec![0u8; scratch.len() * 2];
        let length =
            blank::scenario(b"Test", ((8, 8), 3, 1), &|_, _| 0, &mut scratch, &mut file).unwrap();
        file.truncate(index(length));
        let mut players = vec![0u8; index(blank::players_bytes())];
        let players_length = blank::players_chunk(3, &[], &mut players).unwrap();
        let players = &players[..index(players_length)];
        let mut out = vec![0u8; file.len() + players.len() + 64];
        let written = replace_chunks(&file, &[(ChunkKind::Players, players)], &mut out).unwrap();
        let parsed = Scenario::parse(&out[..index(written)]).unwrap();
        let chunks: vec::Vec<Chunk<'_>> = parsed.chunks().map(Result::unwrap).collect();
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].packed().is_some(), "the map kept packed");
        assert_eq!((chunks[1].kind, chunks[1].body), (ChunkKind::Players, players));
        let missing = replace_chunks(&file, &[(ChunkKind::World, players)], &mut out);
        assert_eq!(missing, Err(Error::BadChunk));
        let packed = replace_chunks(&file, &[(ChunkKind::Players, b"PK01....")], &mut out);
        assert_eq!(packed, Err(Error::BadChunk));
    }

    /// The loader's dispatch (`LoadSavedGameChunk_0053db9c`) takes a new scenario's two
    /// chunks, and fails a file whose first chunk is of kind 9 or 13, which it has no case for,
    /// or whose chunk list names a chunk past the file's end.
    #[test]
    fn the_dispatch_takes_only_its_kinds() {
        let mut scratch = vec![0u8; blank::scratch_bytes(8, 8).unwrap() as usize];
        let mut file = vec![0u8; scratch.len() * 2];
        let length =
            blank::scenario(b"Test", ((8, 8), 3, 1), &|_, _| 0, &mut scratch, &mut file).unwrap();
        file.truncate(index(length));
        assert_eq!(Scenario::parse(&file).unwrap().check_dispatch(), Ok(2));
        let first = Scenario::parse(&file).unwrap().header_bytes.len() + 4;
        for (code, taken) in [(9i32, false), (13, false), (8, true), (12, true)] {
            let mut changed = file.clone();
            changed[first + 8..first + 12].copy_from_slice(&code.to_le_bytes());
            let checked = Scenario::parse(&changed).unwrap().check_dispatch();
            assert_eq!(checked.is_ok(), taken, "kind {code}");
        }
        let second = first
            + 16
            + index(
                Scenario::parse(&file)
                    .unwrap()
                    .chunks()
                    .next()
                    .unwrap()
                    .unwrap()
                    .body
                    .len()
                    .try_into()
                    .unwrap(),
            );
        // The second chunk given the first one's kind: neither is taken for the other.
        let kind = Scenario::parse(&file).unwrap().chunks().next().unwrap().unwrap().kind.code();
        let mut twice = file.clone();
        twice[second + 8..second + 12].copy_from_slice(&kind.to_le_bytes());
        let parsed = Scenario::parse(&twice).unwrap();
        assert!(parsed.chunks().all(|c| c.unwrap().kind.code() == kind), "two of a kind");
        assert_eq!(parsed.check_dispatch(), Err(Error::BadChunk));
        // The second chunk cut off: the list still names it.
        let mut short = file[..second].to_vec();
        let leading = u32::try_from(short.len() - 4).unwrap();
        short[..4].copy_from_slice(&leading.to_le_bytes());
        let checked = Scenario::parse(&short).unwrap().check_dispatch();
        assert_eq!(checked, Err(Error::Truncated));
    }

    /// A new scenario's briefing (text 5) set through `set_header_text` and `replace_header`
    /// reads back as the new text, with the other texts, the name and the chunks as they were;
    /// a slot past the seventh is refused.
    #[test]
    fn a_header_text_is_replaced_and_the_rest_kept() {
        let mut scratch = vec![0u8; blank::scratch_bytes(8, 8).unwrap() as usize];
        let mut file = vec![0u8; scratch.len() * 2];
        let length =
            blank::scenario(b"Test", ((8, 8), 3, 1), &|_, _| 0, &mut scratch, &mut file).unwrap();
        file.truncate(index(length));
        let before = Scenario::parse(&file).unwrap();
        let mut header = vec![0u8; before.header_bytes.len() + 64];
        let written = set_header_text(before.header_bytes, 5, b"Hold the bridge.", &mut header);
        header.truncate(index(written.unwrap()));
        let mut out = vec![0u8; file.len() + 64];
        let written = replace_header(&file, &header, &mut out).unwrap();
        let after = Scenario::parse(&out[..index(written)]).unwrap();
        assert_eq!(after.header.texts[5], b"Hold the bridge.");
        for slot in [0, 1, 2, 3, 4, 6] {
            assert_eq!(after.header.texts[slot], before.header.texts[slot], "text {slot}");
        }
        assert_eq!(after.header.name, before.header.name);
        assert!(after.chunks().zip(before.chunks()).all(|(a, b)| a == b), "the chunks kept");
        let refused = set_header_text(before.header_bytes, 7, b"", &mut header);
        assert_eq!(refused, Err(Error::Malformed));
    }
}

//! The port's own lobby's game file: a scenario or saved game the host chose, which every guest
//! must hold before the game can start, fetched from the host when its copy differs
//! (`notes/interface.md` 8.1). The rules are the original room's (`original_transfer`,
//! `notes/network_transport.md` 3d): the room names the file with its size and its saved-game
//! header's word; a guest whose copy in its saved-games folder has both is ready to go (its row
//! 100), any other fetches it (its row 0, then the percent as `UpdateTransferProgress` 00678f88
//! computes it, at most once a second); a guest may not say it is ready, and so the host may not
//! start, while the file is not here (0067908f).
//!
//! The transport is the port's own: the original serves the bytes on a TCP port of their own
//! with no header and no check; here they travel on the room's connection as chunks the guest
//! asks for ([`wire::KIND_FETCH`], [`wire::KIND_CHUNK`]), a window at a time, and the offer
//! carries an FNV-1a hash of the whole file ([`crate::lobby::hash`]'s), which both the guest's
//! own copy and the downloaded one must match **[port: a copy with the original's size and
//! word but other bytes would desync the game]**.
//!
//! No I/O: the caller reads its copy and the host's file, and writes what arrives.

use crate::original_transfer::{FileInfo, PROGRESS_INTERVAL_MS};
use crate::wire::{self, Error};

/// The bytes one chunk carries, and the chunks a fetch asks for at once.
pub const CHUNK_BYTES: u32 = 4096;
pub const WINDOW_CHUNKS: u32 = 16;
/// The longest file name an offer carries (its last component; `original_transfer`'s folder
/// rule is the caller's).
pub const NAME_BYTES_MAX: u32 = 64;
/// The largest file the room will move: a saved game is a few megabytes at most.
pub const FILE_BYTES_MAX: u32 = 64 << 20;
const OFFER_FIXED_BYTES: u32 = 1 + 4 + 4 + 8 + 1;
const CHUNK_HEADER_BYTES: u32 = 1 + 4 + 2;

const _: () = assert!(CHUNK_HEADER_BYTES + CHUNK_BYTES <= wire::TURN_BYTES_MAX, "a frame");
const _: () = assert!(OFFER_FIXED_BYTES + NAME_BYTES_MAX <= wire::TURN_BYTES_MAX, "a frame");
const _: () = assert!(NAME_BYTES_MAX < 256, "a byte counts it");

/// The file the room names: none for a random map (an empty name).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offer<'a> {
    pub name: &'a [u8],
    /// Its size and its saved-game header's word, as the original's room compares them.
    pub info: FileInfo,
    /// FNV-1a over its bytes.
    pub hash: u64,
}

/// The offer: the kind, the size, the word, the hash, the name's length and the name.
pub fn encode_offer(offer: &Offer<'_>, out: &mut [u8]) -> Option<u32> {
    let length = u8::try_from(offer.name.len()).ok().filter(|l| u32::from(*l) <= NAME_BYTES_MAX)?;
    let fixed = crate::index(OFFER_FIXED_BYTES);
    let total = fixed + offer.name.len();
    let target = out.get_mut(..total)?;
    target[0] = wire::KIND_FILE;
    target[1..5].copy_from_slice(&offer.info.size.to_le_bytes());
    target[5..9].copy_from_slice(&offer.info.checksum.to_le_bytes());
    target[9..17].copy_from_slice(&offer.hash.to_le_bytes());
    target[17] = length;
    target[fixed..].copy_from_slice(offer.name);
    assert!(offer.info.size <= FILE_BYTES_MAX || offer.name.is_empty(), "a file the room moves");
    assert_eq!(total, fixed + usize::from(length), "the whole name");
    Some(u32::try_from(total).expect("a short message"))
}

pub fn decode_offer(bytes: &[u8]) -> Result<Offer<'_>, Error> {
    if bytes.first() != Some(&wire::KIND_FILE) {
        return Err(Error::Kind);
    }
    let fixed = crate::index(OFFER_FIXED_BYTES);
    let head = bytes.get(..fixed).ok_or(Error::Truncated)?;
    let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let (size, checksum) = (word(1), word(5));
    let hash = u64::from(word(9)) | u64::from(word(13)) << 32;
    let length = usize::from(head[17]);
    let name = bytes.get(fixed..fixed + length).ok_or(Error::Truncated)?;
    if bytes.len() != fixed + length {
        return Err(Error::Trailing);
    }
    if length > crate::index(NAME_BYTES_MAX) || size > FILE_BYTES_MAX {
        return Err(Error::Range);
    }
    assert_eq!(name.len(), length, "the name as counted");
    assert!(size <= FILE_BYTES_MAX, "a file the room moves");
    Ok(Offer { name, info: FileInfo { size, checksum }, hash })
}

/// A guest's fetch: the kind and the offset it wants from.
pub fn encode_fetch(offset: u32, out: &mut [u8]) -> Option<u32> {
    let target = out.get_mut(..5)?;
    target[0] = wire::KIND_FETCH;
    target[1..5].copy_from_slice(&offset.to_le_bytes());
    assert_eq!(target[0], wire::KIND_FETCH, "a fetch");
    assert!(offset <= FILE_BYTES_MAX, "inside a file the room moves");
    Some(5)
}

pub fn decode_fetch(bytes: &[u8]) -> Result<u32, Error> {
    if bytes.first() != Some(&wire::KIND_FETCH) {
        return Err(Error::Kind);
    }
    let field: [u8; 4] = bytes.get(1..5).ok_or(Error::Truncated)?.try_into().expect("four");
    if bytes.len() != 5 {
        return Err(Error::Trailing);
    }
    let offset = u32::from_le_bytes(field);
    if offset > FILE_BYTES_MAX {
        return Err(Error::Range);
    }
    assert_eq!(bytes.len(), 5, "a fetch is five bytes");
    Ok(offset)
}

/// A chunk: the kind, its offset, its length as a `u16`, and its bytes.
pub fn encode_chunk(offset: u32, bytes: &[u8], out: &mut [u8]) -> Option<u32> {
    let length = u16::try_from(bytes.len()).ok().filter(|l| u32::from(*l) <= CHUNK_BYTES)?;
    let header = crate::index(CHUNK_HEADER_BYTES);
    let target = out.get_mut(..header + bytes.len())?;
    target[0] = wire::KIND_CHUNK;
    target[1..5].copy_from_slice(&offset.to_le_bytes());
    target[5..7].copy_from_slice(&length.to_le_bytes());
    target[header..].copy_from_slice(bytes);
    assert!(!bytes.is_empty(), "a chunk carries bytes");
    assert_eq!(target.len(), header + usize::from(length), "the whole chunk");
    u32::try_from(target.len()).ok()
}

pub fn decode_chunk(bytes: &[u8]) -> Result<(u32, &[u8]), Error> {
    if bytes.first() != Some(&wire::KIND_CHUNK) {
        return Err(Error::Kind);
    }
    let header = crate::index(CHUNK_HEADER_BYTES);
    let head = bytes.get(..header).ok_or(Error::Truncated)?;
    let offset = u32::from_le_bytes([head[1], head[2], head[3], head[4]]);
    let length = usize::from(u16::from_le_bytes([head[5], head[6]]));
    let body = bytes.get(header..header + length).ok_or(Error::Truncated)?;
    if bytes.len() != header + length {
        return Err(Error::Trailing);
    }
    if length == 0 || length > crate::index(CHUNK_BYTES) {
        return Err(Error::Range);
    }
    assert_eq!(body.len(), length, "the chunk as counted");
    assert!(!body.is_empty(), "a chunk carries bytes");
    Ok((offset, body))
}

/// The chunks the host answers a fetch from `offset` with: up to [`WINDOW_CHUNKS`] of `file`,
/// each passed to `send` encoded. A fetch past the end gets nothing. Returns the chunks sent.
pub fn serve(file: &[u8], offset: u32, send: &mut dyn FnMut(&[u8])) -> u32 {
    let size = u32::try_from(file.len()).unwrap_or(u32::MAX);
    assert!(size <= FILE_BYTES_MAX, "a file the room moves");
    let mut at = offset;
    let mut sent = 0;
    let mut message = [0u8; (CHUNK_HEADER_BYTES + CHUNK_BYTES) as usize];
    while sent < WINDOW_CHUNKS && at < size {
        let end = at.saturating_add(CHUNK_BYTES).min(size);
        let bytes = &file[crate::index(at)..crate::index(end)];
        let length = encode_chunk(at, bytes, &mut message).expect("a chunk fits");
        send(&message[..crate::index(length)]);
        (at, sent) = (end, sent + 1);
    }
    assert!(sent <= WINDOW_CHUNKS, "a window at most");
    assert!(at <= size || sent == 0, "inside the file");
    sent
}

/// The percent of `received` bytes of `total`, as `UpdateTransferProgress` (00678f88) puts it
/// in the row: 100 when equal, else the quotient times 100.0 truncated, below 100
/// (`original_room::Room::transfer_progress`).
pub fn percent(received: u32, total: u32) -> u8 {
    if received == total {
        return 100;
    }
    #[allow(clippy::cast_possible_wrap, reason = "fild of a dword, as the original's")]
    let (count, whole) = (f64::from(received as i32), f64::from(total.max(1) as i32));
    #[allow(clippy::cast_possible_truncation, reason = "_ftol truncates toward zero")]
    let percent = (count / whole * 100.0) as i64;
    let percent = u8::try_from(percent.clamp(0, 99)).expect("a percent");
    assert!(percent < 100, "not done");
    assert!(received != total, "partial");
    percent
}

/// Why a download failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileError {
    /// A chunk not at the next offset, or past the size offered.
    Order,
    /// The whole file arrived with another hash than offered.
    Hash,
}

/// A guest's side of the room's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fetch {
    info: FileInfo,
    hash: u64,
    received: u32,
    /// FNV-1a's state over the bytes received.
    running: u64,
    here: bool,
    /// The offset the last fetch asked for, until its window has arrived.
    asked: Option<u32>,
    failed: Option<FileError>,
    reported_ms: u64,
    /// The last percent reported.
    reported: Option<u8>,
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

impl Fetch {
    /// The room named `offer`; the guest's own copy is `local` (zero when absent) with hash
    /// `local_hash`. Here when all three agree (`IsFileHere` 00678232 with the port's hash),
    /// else a download from the start, its progress clock at `now_ms`.
    pub fn new(offer: &Offer<'_>, local: FileInfo, local_hash: u64, now_ms: u64) -> Fetch {
        let here = offer.info == local && offer.hash == local_hash;
        let fetch = Fetch {
            info: offer.info,
            hash: offer.hash,
            received: if here { offer.info.size } else { 0 },
            running: FNV_OFFSET,
            here,
            asked: None,
            failed: None,
            reported_ms: now_ms,
            reported: None,
        };
        assert!(fetch.here || fetch.received == 0, "a download starts at nothing");
        assert_eq!(fetch.percent() == 100, here, "100 exactly when here");
        fetch
    }

    /// Whether the file is here (and the guest may be ready).
    pub fn here(&self) -> bool {
        assert!(!self.here || self.received == self.info.size, "all of it");
        assert!(!self.here || self.failed.is_none(), "here is no failure");
        self.here
    }

    pub fn failed(&self) -> Option<FileError> {
        assert!(self.failed.is_none() || !self.here, "a failure is not here");
        self.failed
    }

    /// The row's percent.
    pub fn percent(&self) -> u8 {
        let shown = if self.here { 100 } else { percent(self.received, self.info.size).min(99) };
        assert!(shown <= 100, "a percent");
        assert!(shown < 100 || self.here, "done only when here");
        shown
    }

    /// The next fetch to send, when the last window has arrived and more is wanted: its offset.
    pub fn next_fetch(&mut self) -> Option<u32> {
        if self.here || self.failed.is_some() || self.asked.is_some() {
            return None;
        }
        self.asked = Some(self.received);
        assert!(self.received < self.info.size || self.info.size == 0, "something to fetch");
        assert!(self.asked.is_some(), "asked");
        Some(self.received)
    }

    /// A chunk arrived: it must start where the bytes so far end and stay inside the size.
    /// The last byte checks the hash. Returns the bytes to append to the file.
    pub fn chunk<'b>(&mut self, offset: u32, bytes: &'b [u8]) -> Result<&'b [u8], FileError> {
        let length = u32::try_from(bytes.len()).map_err(|_| FileError::Order)?;
        let end = offset.checked_add(length).ok_or(FileError::Order)?;
        if self.here || self.failed.is_some() || offset != self.received || end > self.info.size {
            self.failed = Some(self.failed.unwrap_or(FileError::Order));
            self.here = false;
            return Err(FileError::Order);
        }
        for byte in bytes {
            self.running = (self.running ^ u64::from(*byte)).wrapping_mul(FNV_PRIME);
        }
        self.received = end;
        let window_end = self.asked.map_or(0, |a| a.saturating_add(WINDOW_CHUNKS * CHUNK_BYTES));
        if end >= window_end.min(self.info.size) {
            self.asked = None;
        }
        if end == self.info.size {
            if self.running != self.hash {
                self.failed = Some(FileError::Hash);
                return Err(FileError::Hash);
            }
            self.here = true;
        }
        assert!(self.received <= self.info.size, "inside the file");
        assert!(!self.here || self.received == self.info.size, "here when whole");
        Ok(bytes)
    }

    /// The percent to report now: the first at once (`StartTransfer` 00678fe0 sets the row to
    /// 100 or 0), the whole file at once (`OnFileReceived` 006783b5), and the progress only
    /// more than 999 ms after the last report (`OnProgress` 00678377); never the same twice.
    pub fn report(&mut self, now_ms: u64) -> Option<u8> {
        let shown = self.percent();
        let due = now_ms.saturating_sub(self.reported_ms) >= PROGRESS_INTERVAL_MS;
        let fresh = self.reported.is_none() || (shown == 100 && self.reported != Some(100));
        if self.reported == Some(shown) || !(due || fresh) {
            return None;
        }
        (self.reported_ms, self.reported) = (now_ms, Some(shown));
        assert!(shown <= 100, "a percent");
        assert_eq!(self.reported, Some(shown), "kept");
        Some(shown)
    }
}

/// The file's hash as an offer carries it, for the host's file and a guest's own copy.
pub fn hash(bytes: &[u8]) -> u64 {
    let mut running = FNV_OFFSET;
    for byte in bytes {
        running = (running ^ u64::from(*byte)).wrapping_mul(FNV_PRIME);
    }
    assert!(!bytes.is_empty() || running == FNV_OFFSET, "nothing hashed is the offset");
    assert!(bytes.len() <= crate::index(FILE_BYTES_MAX), "a file the room moves");
    running
}

#[cfg(test)]
mod tests;

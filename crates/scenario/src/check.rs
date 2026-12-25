//! The check a saved game passes before it is loaded (`CheckSaveGameHeader` 005414d4, called by
//! `ValidateSavedGameFile_0054139e` once the header is restored): the file's format is one this
//! build reads, its header lists the chunk kinds a saved game must hold, each once, and the
//! chunks it lists follow, each framed and no larger than 2 GiB (`notes/saved-games-format.md`
//! 9).
//!
//! The check reports why it refused with a string of `Language.dll`; the screens that load a
//! saved game show their own 0x1bf1 over it (`ValidateSavedGameFile_0054139e` fetches 0x1bf1 into
//! the caller's string whenever the check fails), so the reason is kept for the log.

use crate::{Scenario, header};

/// The newest format this build reads: `DAT_0082c90c` and `DAT_0082c910` in `.rdata`, read from
/// the binary (0 and 0xe7, the user's saves' 0.231).
pub const SUPPORTED: (u32, u32) = (0, 0xe7);
/// The kinds a saved game holds exactly once each: the checksum, generic, camera, map, players,
/// scenario and world chunks, the effects and the calamities. The multiplayer chunk (8), kind 9
/// and the environment (12) are not counted.
pub const REQUIRED: [i32; 9] = [1, 2, 3, 4, 5, 6, 7, 10, 11];
/// The largest chunk the walk skips (`local_c < 0x80000001`).
pub const CHUNK_BYTES_MAX: u32 = 0x8000_0000;

const _: () = assert!(SUPPORTED.0 == 0 && SUPPORTED.1 == 231);
const _: () = assert!(REQUIRED.len() == 9 && CHUNK_BYTES_MAX == 1 << 31);

/// Why a saved game was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Its format is newer than [`SUPPORTED`] (string 0x1bf2).
    Newer,
    /// Its header lists a kind 0 (string 0x1bf4).
    KindZero,
    /// One of the [`REQUIRED`] kinds is missing or listed twice (string 0x1bf5).
    Kinds,
    /// A listed chunk does not follow, or is too large: the walk's error, with no string.
    Chunk,
    /// The header does not read (the restore before the check fails: the caller's 0x1bf1).
    Header,
}

impl Refused {
    /// The string the check puts in `DAT_00919ae8`, when it sets one.
    pub fn string(self) -> Option<u32> {
        let id = match self {
            Refused::Newer => Some(0x1bf2),
            Refused::KindZero => Some(0x1bf4),
            Refused::Kinds => Some(0x1bf5),
            Refused::Chunk | Refused::Header => None,
        };
        assert!(id.is_none_or(|i| (0x1bf2..=0x1bf5).contains(&i)), "the save-load strings");
        assert!(
            id.is_some() == matches!(self, Refused::Newer | Refused::KindZero | Refused::Kinds)
        );
        id
    }
}

/// `CheckSaveGameHeader` (005414d4) on a file the scenario reader framed: the version first
/// (either word beyond [`SUPPORTED`]'s), then the kinds (none of kind 0, each [`REQUIRED`]
/// one exactly once), then a walk over as many chunks as the header lists, each one's header
/// read and its body, at most [`CHUNK_BYTES_MAX`], skipped.
pub fn saved_game(file: &Scenario<'_>) -> Result<(), Refused> {
    let saved = header::read(file.header_bytes).map_err(|_| Refused::Header)?;
    if saved.major > SUPPORTED.0 || saved.minor > SUPPORTED.1 {
        return Err(Refused::Newer);
    }
    let count = |kind: i32| saved.kinds().fold(0u32, |n, k| n + u32::from(k == kind));
    if count(0) != 0 {
        return Err(Refused::KindZero);
    }
    if REQUIRED.iter().any(|k| count(*k) != 1) {
        return Err(Refused::Kinds);
    }
    let mut chunks = file.chunks();
    for _ in 0..saved.kind_count {
        match chunks.next() {
            Some(Ok(chunk)) if chunk.body.len() <= crate::index(CHUNK_BYTES_MAX) => {}
            _ => return Err(Refused::Chunk),
        }
    }
    assert!(saved.kind_count >= 9, "the required kinds are listed");
    assert!(saved.major == 0 && saved.minor <= SUPPORTED.1, "a format this build reads");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{REQUIRED, Refused, saved_game};
    use crate::{ChunkKind, Scenario, blank};

    /// A blank file listing `kinds`, with an empty chunk of each kind after its header, in a
    /// buffer the caller keeps.
    fn file(kinds: &[i32], chunks: usize, out: &mut [u8]) -> usize {
        let named: [ChunkKind; 16] =
            core::array::from_fn(|i| ChunkKind::from_code(kinds.get(i).copied().unwrap_or(1)));
        let mut header = [0u8; 8192];
        let length =
            crate::index(blank::header(b"Check", &named[..kinds.len()], &mut header).unwrap());
        let made: [crate::Chunk<'_>; 16] = core::array::from_fn(|i| crate::Chunk {
            major: 0,
            minor: 0xe7,
            kind: named[i],
            body: &[],
        });
        let written = crate::write(&header[..length], &made[..chunks], out).unwrap();
        crate::index(written)
    }

    /// A file listing every required kind once, its chunks following, passes; kind 0, a kind
    /// twice or missing, or a chunk short are each refused with the original's reason.
    #[test]
    fn the_check_refuses_as_the_original_does() {
        let mut bytes = [0u8; 16384];
        let length = file(&REQUIRED, REQUIRED.len(), &mut bytes);
        assert_eq!(saved_game(&Scenario::parse(&bytes[..length]).unwrap()), Ok(()));
        let with_zero = [1, 2, 3, 4, 5, 6, 7, 10, 11, 0];
        let length = file(&with_zero, with_zero.len(), &mut bytes);
        let refused = saved_game(&Scenario::parse(&bytes[..length]).unwrap());
        assert_eq!(refused, Err(Refused::KindZero));
        assert_eq!(refused.unwrap_err().string(), Some(0x1bf4));
        let twice = [1, 2, 3, 4, 5, 6, 7, 10, 11, 11];
        let length = file(&twice, twice.len(), &mut bytes);
        assert_eq!(saved_game(&Scenario::parse(&bytes[..length]).unwrap()), Err(Refused::Kinds));
        let length = file(&REQUIRED[..8], 8, &mut bytes);
        assert_eq!(saved_game(&Scenario::parse(&bytes[..length]).unwrap()), Err(Refused::Kinds));
        let length = file(&REQUIRED, REQUIRED.len() - 1, &mut bytes);
        let refused = saved_game(&Scenario::parse(&bytes[..length]).unwrap());
        assert_eq!(refused, Err(Refused::Chunk));
        assert_eq!(refused.unwrap_err().string(), None);
        // A newer minor format is refused before the kinds are looked at: the version words
        // follow the name and the description.
        let length = file(&REQUIRED, REQUIRED.len(), &mut bytes);
        let at = bytes[..length].windows(8).position(|w| w == [0, 0, 0, 0, 0xe7, 0, 0, 0]);
        bytes[at.unwrap() + 4] = 0xe8;
        let refused = saved_game(&Scenario::parse(&bytes[..length]).unwrap());
        assert_eq!(refused.map_err(Refused::string), Err(Some(0x1bf2)));
        // The multiplayer chunk and the environment are not counted.
        let more = [1, 2, 3, 4, 5, 6, 7, 8, 8, 10, 11, 12];
        let length = file(&more, more.len(), &mut bytes);
        assert_eq!(saved_game(&Scenario::parse(&bytes[..length]).unwrap()), Ok(()));
    }
}

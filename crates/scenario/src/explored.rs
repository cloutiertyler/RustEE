//! What an editor's save forgets: the exploration (`RTSMap::ResetExploredTiles` 00517e3a, which
//! `EESEASaveScenario::Execute` 0059a706 runs before a scenario is written; `notes/world.md`
//! 4.1), applied to an unpacked map chunk.
//!
//! What the file then holds follows from the original's whole path, since its editor is a
//! running game and this port's edits the file. The load sets every counter whose low byte is
//! not 0 to 1 (`RTSMap::SeedPlayerVisibilityFromTiles` 00519022, `rts_engine::map`), the units
//! lay their sight down on top, and the editor's opening takes every unit's sight up again
//! (`EEWorld::RefreshUnits` 00530bcd: each unit's slot 9) and lets none be laid from then on
//! (`DAT_008b0fa8` cleared). So at the save each such counter reads 1, and the reset puts those
//! of players 1 and up at 0 and forgets those players' doppelgangers
//! (`RemoveAllPlayerDoppelgangers_0040e926`). Player 0, the world, is not reset: its counters
//! stay at 1 and its doppelgangers stay.

use crate::map::{COMPLEX_DOPPELGANGER_BYTES, DOPPELGANGER_BYTES, Map};
use crate::{Cursor, Error, index};

/// Copies `body`, a map chunk, into `target` with the exploration forgotten, and returns the
/// new chunk's length, at most `body`'s. `target` must be at least as long as `body`.
pub fn forget_explored(body: &[u8], target: &mut [u8]) -> Result<u32, Error> {
    if target.len() < body.len() {
        return Err(Error::Truncated);
    }
    let map = Map::parse(body)?;
    let terrain_at = index(map.terrain_at);
    // The sides and the player count, then the tiles; the terrain's own two sides end the gap.
    const HEAD: usize = 12;
    const SIDES: usize = 8;
    target[..HEAD].copy_from_slice(&body[..HEAD]);
    let mut written = HEAD;
    let mut tiles = Cursor { bytes: map.tiles, offset: 0 };
    while !tiles.at_end() {
        written += tile(&mut tiles, (map.tile_players, map.complex_flag), &mut target[written..])?;
    }
    assert_eq!(HEAD + map.tiles.len() + SIDES, terrain_at, "the tiles end at the terrain");
    let rest = &body[terrain_at - SIDES..];
    target[written..written + rest.len()].copy_from_slice(rest);
    let length = written + rest.len();
    assert!(length <= body.len(), "forgetting never grows a chunk");
    u32::try_from(length).map_err(|_| Error::TooLarge)
}

/// One tile's record with its counters and doppelgangers forgotten, written at the start of
/// `target`; returns its length.
fn tile(
    cursor: &mut Cursor<'_>,
    (players, complex_flag): (u32, bool),
    target: &mut [u8],
) -> Result<usize, Error> {
    let elevation = cursor.take(4)?;
    target[..4].copy_from_slice(elevation);
    let words = cursor.take(players.div_ceil(2) * 4)?;
    let mut at = 4;
    for (player, counter) in words.chunks_exact(2).enumerate() {
        let kept = match (counter[0], player) {
            (0, _) => [counter[0], counter[1]],
            (_, 0) => [1, 0],
            _ => [0, 0],
        };
        target[at..at + 2].copy_from_slice(&kept);
        at += 2;
    }
    let count = cursor.u32()?;
    let (count_at, mut kept) = (at, 0u32);
    at += 4;
    for _ in 0..count {
        let kind = cursor.u8()?;
        let length = if kind == 0 {
            DOPPELGANGER_BYTES
        } else {
            COMPLEX_DOPPELGANGER_BYTES + u32::from(complex_flag)
        };
        let record = cursor.take(length)?;
        let player = i32::from_le_bytes([record[4], record[5], record[6], record[7]]);
        if player <= 0 {
            target[at] = kind;
            target[at + 1..=at + record.len()].copy_from_slice(record);
            at += 1 + record.len();
            kept += 1;
        }
    }
    target[count_at..count_at + 4].copy_from_slice(&kept.to_le_bytes());
    assert!(kept <= count, "some of the tile's own");
    assert!(at >= 8, "an elevation and a count at least");
    Ok(at)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// A chunk of a 2 by 2 map for three players, with `counters` (players 0, 1 and 2) and
    /// `doppelgangers` (the unit's id, its player and whether it is complex) on every tile.
    fn chunk(counters: [u16; 3], doppelgangers: &[(u32, i32, bool)]) -> Vec<u8> {
        let (tiles, vertices) = crate::map::cell_counts(2, 2).unwrap();
        let mut body = Vec::new();
        for word in [2u32, 2, 3] {
            body.extend_from_slice(&word.to_le_bytes());
        }
        for tile in 0..tiles {
            #[allow(clippy::cast_precision_loss, reason = "a few tiles")]
            body.extend_from_slice(&(tile as f32).to_le_bytes());
            for counter in [counters[0], counters[1], counters[2], 0] {
                body.extend_from_slice(&counter.to_le_bytes());
            }
            body.extend_from_slice(&u32::try_from(doppelgangers.len()).unwrap().to_le_bytes());
            for &(unit, player, complex) in doppelgangers {
                body.push(u8::from(complex));
                body.extend_from_slice(&unit.to_le_bytes());
                body.extend_from_slice(&player.to_le_bytes());
                if complex {
                    body.extend_from_slice(&[0xab; 64 + 7 * 4 + 1]);
                }
            }
        }
        for word in [2u32, 2] {
            body.extend_from_slice(&word.to_le_bytes());
        }
        body.extend((0..tiles * 2).map(|i| u8::try_from(i % 7).unwrap()));
        body.extend(vec![0u8; index(vertices) * 5]);
        for word in [11u32, 12, 13, 14] {
            body.extend_from_slice(&word.to_le_bytes());
        }
        body
    }

    /// Runs the reset over `body` and returns what it wrote.
    fn forgotten(body: &[u8]) -> Vec<u8> {
        let mut target = vec![0xee; body.len()];
        let length = forget_explored(body, &mut target).unwrap();
        target.truncate(index(length));
        target
    }

    /// Checks `ResetExploredTiles` after the editor's load and opening: a player's counters go
    /// to 0 whether the file had the tile explored (1) or in sight (3), the world's read 1, and
    /// a counter whose low byte is 0 (256, which every reader takes for unexplored and the
    /// load's seed passes over) stays as it is.
    #[test]
    fn players_forget_and_the_world_does_not() {
        let after = |counters| forgotten(&chunk(counters, &[]));
        assert_eq!(after([3, 1, 3]), chunk([1, 0, 0], &[]));
        assert_eq!(after([0, 256, 2]), chunk([0, 256, 0], &[]));
        assert_eq!(after([0, 0, 0]), chunk([0, 0, 0], &[]), "nothing seen, nothing changed");
    }

    /// Checks that the players' doppelgangers go, plain and complex, the world's stay where
    /// they were in the list, and everything after the tiles is copied.
    #[test]
    fn the_players_doppelgangers_go() {
        let before = [(7, 1, false), (8, 0, true), (9, 2, true), (10, 0, false)];
        let found = forgotten(&chunk([0, 1, 0], &before));
        assert_eq!(found, chunk([0, 0, 0], &[(8, 0, true), (10, 0, false)]));
        let map = Map::parse(&found).unwrap();
        assert_eq!((map.mesh_seed, map.cliff_set), (11, 14));
        assert_eq!(forgotten(&found), found, "forgetting twice is forgetting once");
    }

    /// A damaged chunk and a short target are refused.
    #[test]
    fn a_damaged_chunk_is_refused() {
        let body = chunk([0, 1, 0], &[]);
        let mut target = vec![0; body.len()];
        assert_eq!(forget_explored(&body[..body.len() - 1], &mut target), Err(Error::Truncated));
        assert_eq!(forget_explored(&body, &mut target[1..]), Err(Error::Truncated));
    }
}

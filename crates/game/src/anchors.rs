//! The units each tile anchors (`crate::contacts`: the low corner of the square a unit is
//! listed on, `Hot::tile`), as chains, so a question about the units listed on one tile reads
//! the few anchored on and just below it rather than every unit the spatial grid holds near it.
//!
//! A unit of footprint side `s` anchored on `(ax, ay)` covers the tiles `ax .. ax + s` by
//! `ay .. ay + s`, so the units covering a tile are anchored on it or, with a footprint above
//! one, up to `s − 1` tiles below it on each axis. The few units with a footprint above one
//! (buildings, resources, ambients) are counted by blocks of [`BLOCK_TILES`] tiles, so a
//! question whose blocks hold none reads one chain only.
//!
//! Derived from the hot records, never saved or hashed: kept in step wherever a unit's anchor
//! changes (`World::index_new`, `World::moved`, a deletion), rebuilt with the other lookups,
//! and held to the hot records by `World::check_lookups`. Chains are unordered: their readers
//! sum, so the order of a chain never shows.

use crate::lookup::NONE;
use crate::units::UNIT_COUNT_MAX;
use crate::world::World;
use rts_engine::map::SIDE_MAX;

/// Tiles of the largest map, numbered `y · 512 + x` as the hot records number them.
const TILES: usize = 512 * 512;
const SLOTS: usize = UNIT_COUNT_MAX as usize;
/// The side of a block of tiles counted for its anchored large-footprint units.
pub(crate) const BLOCK_TILES: u32 = 8;
const BLOCKS_PER_SIDE: u32 = 512 / BLOCK_TILES;
const BLOCKS: usize = (BLOCKS_PER_SIDE * BLOCKS_PER_SIDE) as usize;

const _: () = assert!(SIDE_MAX <= 512, "tiles numbered in nine bits an axis");
const _: () = assert!(512 % BLOCK_TILES == 0, "whole blocks");
const _: () = assert!(UNIT_COUNT_MAX < NONE, "no slot is the end");

/// The chains (see the module's note), held with the path tables (`crate::world_tables`).
#[derive(Debug)]
pub struct Anchors {
    heads: [u32; TILES],
    next: [u32; SLOTS],
    previous: [u32; SLOTS],
    /// The tile each slot is chained on, [`NONE`] for none.
    tile: [u32; SLOTS],
    /// The units of footprint above one anchored in each block.
    large: [u32; BLOCKS],
}

impl Anchors {
    /// No unit anchored.
    #[allow(clippy::large_stack_arrays, reason = "built once, by the caller, for every world")]
    pub(crate) const EMPTY: Anchors = Anchors {
        heads: [NONE; TILES],
        next: [NONE; SLOTS],
        previous: [NONE; SLOTS],
        tile: [NONE; SLOTS],
        large: [0; BLOCKS],
    };

    /// What decides later play (`crate::world::fields`): the tile each slot is chained on and
    /// the blocks' counts. The chains' order never shows (the module's note).
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Anchors { heads, next, previous, tile, large } = self;
        assert_eq!(heads.len(), TILES, "a chain a tile");
        assert!(next.len() == tile.len() && previous.len() == tile.len(), "links a slot");
        let word = |word: &u32| [u64::from(*word)];
        (crate::digest::Packed(tile, word), crate::digest::Packed(large, word))
    }

    /// Empties every chain, in place.
    pub(crate) fn reset(&mut self) {
        self.heads.fill(NONE);
        self.next.fill(NONE);
        self.previous.fill(NONE);
        self.tile.fill(NONE);
        self.large.fill(0);
        assert!(self.large.iter().all(|c| *c == 0), "nothing counted");
    }

    /// The block holding tile `tile`.
    fn block(tile: u32) -> usize {
        assert!(crate::map::index(tile) < TILES, "a tile of the largest map");
        let (x, y) = (tile % 512, tile / 512);
        let block = crate::map::index((y / BLOCK_TILES) * BLOCKS_PER_SIDE + x / BLOCK_TILES);
        assert!(block < BLOCKS, "a block of the table");
        block
    }

    /// Chains `slot`, of footprint side `side`, on tile `tile`.
    fn link(&mut self, slot: u32, tile: u32, side: u8) {
        let at = crate::map::index(slot);
        assert_eq!(self.tile[at], NONE, "on no chain yet");
        let head = self.heads[crate::map::index(tile)];
        (self.next[at], self.previous[at], self.tile[at]) = (head, NONE, tile);
        if head != NONE {
            self.previous[crate::map::index(head)] = slot;
        }
        self.heads[crate::map::index(tile)] = slot;
        if side > 1 {
            self.large[Self::block(tile)] += 1;
        }
        assert_eq!(self.heads[crate::map::index(tile)], slot, "the chain's head");
    }

    /// Takes `slot`, of footprint side `side`, off its chain.
    fn unlink(&mut self, slot: u32, side: u8) {
        let at = crate::map::index(slot);
        let tile = self.tile[at];
        assert_ne!(tile, NONE, "on a chain");
        let (next, previous) = (self.next[at], self.previous[at]);
        match previous {
            NONE => self.heads[crate::map::index(tile)] = next,
            previous => self.next[crate::map::index(previous)] = next,
        }
        if next != NONE {
            self.previous[crate::map::index(next)] = previous;
        }
        if side > 1 {
            let block = Self::block(tile);
            assert!(self.large[block] > 0, "counted when linked");
            self.large[block] -= 1;
        }
        (self.next[at], self.previous[at], self.tile[at]) = (NONE, NONE, NONE);
    }

    /// The first slot anchored on `tile`, or [`NONE`].
    pub(crate) fn first(&self, tile: u32) -> u32 {
        self.heads[crate::map::index(tile)]
    }

    /// The slot after `slot` on its chain, or [`NONE`].
    pub(crate) fn next(&self, slot: u32) -> u32 {
        self.next[crate::map::index(slot)]
    }

    /// Whether any unit of footprint above one is anchored in the tiles `x0..=x1` by
    /// `y0..=y1`'s blocks.
    pub(crate) fn large_in(&self, (x0, y0): (u32, u32), (x1, y1): (u32, u32)) -> bool {
        assert!(x0 <= x1 && y0 <= y1 && x1 < 512 && y1 < 512, "a range of tiles");
        let blocks_x = x0 / BLOCK_TILES..=x1 / BLOCK_TILES;
        let mut any = false;
        for by in y0 / BLOCK_TILES..=y1 / BLOCK_TILES {
            for bx in blocks_x.clone() {
                any |= self.large[crate::map::index(by * BLOCKS_PER_SIDE + bx)] > 0;
            }
        }
        any
    }
}

impl World<'_> {
    /// Unit `index`'s anchor went from `before` to `after` (`crate::contacts::END` for none),
    /// its footprint side from `side_before` to `side_after`.
    pub(crate) fn anchor_moved(
        &mut self,
        index: u32,
        (before, side_before): (u32, u8),
        (after, side_after): (u32, u8),
    ) {
        if (before, side_before) == (after, side_after) {
            return;
        }
        if before != crate::contacts::END {
            self.anchors.unlink(index, side_before);
        }
        if after != crate::contacts::END {
            self.anchors.link(index, after, side_after);
        }
        let chained = self.anchors.tile[crate::map::index(index)];
        assert_eq!(chained == NONE, after == crate::contacts::END, "chained while anchored");
    }

    /// Asserts that every unit is chained on its hot record's anchor.
    pub(crate) fn check_anchors(&self) {
        let hot = &self.hot[..crate::map::index(self.unit_count)];
        let chained = &self.anchors.tile[..hot.len()];
        assert!(
            hot.iter().zip(chained).all(|(h, t)| {
                if h.tile == crate::contacts::END { *t == NONE } else { *t == h.tile }
            }),
            "every anchor change rechains its unit"
        );
        let large = hot.iter().filter(|h| h.tile != crate::contacts::END && h.footprint > 1);
        assert_eq!(large.count(), self.anchors.large.iter().map(|c| *c as usize).sum::<usize>());
    }
}

//! The tiles an exploration has tried (`EEUGExplore+0x20`, a `U2DSparseArrayPointContainer`):
//! the places it picked before and the tiles its searches refused, which no later search of the
//! same goal tests again (`crate::behavior::explore`).
//!
//! In the original each goal holds a container of its own, without a bound **[sure: read]**. The
//! goal's picker (0060eda9) puts a tile in at two places and asks for it at one; `Insert`
//! (lle 100602a8, 10060330) keeps a tile it has already once; and nothing takes one out before
//! the goal goes, for a clone starts empty (0060ed7f), a save writes none (0060f4be) and a load
//! clears it (0060f3fd). So one goal holds at most every tile of the map, once. Only a person's
//! goals search: a computer player's go straight to a place drawn at random.
//!
//! The port keeps a bit a tile, in blocks of [`BLOCK`] tiles square, every goal's in the one
//! room its world is lent: a goal carries a number (`Target::Explore`'s `tried`, 0 until its
//! first tile), given by the world in order, and a block is found by that number and its place
//! on the map. A number whose goal is gone keeps its blocks until there are [`BLOCKS_USUAL`];
//! then, and at every [`BLOCKS_STEP`] more, those no unit's goal carries are dropped. The room
//! ([`TRIED_WORDS`]) is for the whole of the largest map tried by every unit of eight people
//! with the highest population limit, [`EXPLORERS_MAX`] units, so that no game fills it; the
//! memory of the blocks never used is never touched. Past it the game stops, since a tile left
//! out would be tested again here and not in the original. Until 2026-12-25 every tile took a
//! word of a table for 196,608, which 22 units of one player filled 2,000 ticks after the load
//! of a user's save.
//!
//! The order the blocks lie in is never read: worlds are compared and hashed by the tiles alone.

use crate::behavior::Target;
use crate::units::Unit;
use crate::world::World;

/// The tiles along a block's side.
const BLOCK: u16 = 32;
/// The words of a block, a row of its tiles each.
pub(crate) const BLOCK_WORDS: usize = 32;
/// The units that may explore at once: eight people's, 1,200 each.
const EXPLORERS_MAX: usize = 8 * 1_200;
/// The blocks that hold the tiles of the largest map, a diamond in its grid.
const BLOCKS_A_MAP: usize = 160;
/// The index's places for a whole game: a power of two.
const PLACES: usize = 1 << 21;
/// The words of the room a game's explorations are lent (`crate::units::Storage`), all 0 at
/// first.
pub const TRIED_WORDS: usize = words(PLACES);
/// The blocks at which dead goals' are first dropped.
const BLOCKS_USUAL: u32 = 16_384;
/// The further blocks after which they are dropped again.
const BLOCKS_STEP: u32 = 8_192;
/// The last goal number: a saved goal keeps it in fourteen bits.
const NUMBER_MAX: u16 = (1 << 14) - 1;

const _: () = assert!(BLOCK as usize == BLOCK_WORDS && BLOCK as u32 == u32::BITS, "a row a word");
const _: () = assert!(crate::map::SIDE_MAX <= 16 * BLOCK as u32, "sixteen blocks a side");
const _: () = assert!(blocks(PLACES) >= EXPLORERS_MAX * BLOCKS_A_MAP, "every explorer's whole map");
const _: () = assert!(NUMBER_MAX as usize > EXPLORERS_MAX, "a number each");
const _: () = assert!(BLOCKS_USUAL % BLOCKS_STEP == 0 && (BLOCKS_USUAL as usize) < blocks(PLACES));

/// The blocks an index of `places` finds, three quarters of them, so that a probe soon ends.
const fn blocks(places: usize) -> usize {
    assert!(places.is_power_of_two() && places >= 4, "a mask probes the index");
    places / 4 * 3
}

/// The words of a room whose index has `places`: the index, then each block's key and tiles.
pub(crate) const fn words(places: usize) -> usize {
    places + blocks(places) * (1 + BLOCK_WORDS)
}

/// The tiles of every exploration, and the number the next goal takes.
#[derive(Debug)]
pub(crate) struct Tried<'a> {
    /// The block a key is at, plus one, where [`Tried::place`] finds it; 0 for none.
    index: &'a mut [u32],
    /// Each block's key, the first `count` in use.
    keys: &'a mut [u32],
    /// Each block's rows of tiles, a bit a tile from the lowest x.
    tiles: &'a mut [u32],
    count: u32,
    next: u16,
}

/// The key of the block of goal `number` that `tile` lies in, never 0, and the tile's row and bit.
fn split(number: u16, (x, y): (u16, u16)) -> (u32, usize, u32) {
    assert!((1..=NUMBER_MAX).contains(&number), "a goal's number");
    assert!(x < 16 * BLOCK && y < 16 * BLOCK, "a tile of the grid");
    let key = u32::from(number) << 8 | u32::from(y / BLOCK) << 4 | u32::from(x / BLOCK);
    (key, usize::from(y % BLOCK), 1 << (x % BLOCK))
}

/// The goal's number in a key.
fn number_of(key: u32) -> u16 {
    let number = u16::try_from(key >> 8).expect("fourteen bits");
    assert!(number != 0, "a goal's");
    number
}

impl<'a> Tried<'a> {
    /// Nothing tried, in the `room` a caller lends, whatever an earlier world left there.
    pub(crate) fn over(room: &'a mut [u32]) -> Tried<'a> {
        let places = (2..=PLACES.ilog2()).map(|bits| 1usize << bits);
        let places = places.take_while(|places| words(*places) <= room.len()).last();
        let places = places.expect("room for the tiles explorations try");
        assert_eq!(words(places), room.len(), "a room of a size made for it");
        let (index, rest) = room.split_at_mut(places);
        let (keys, tiles) = rest.split_at_mut(blocks(places));
        index.fill(0);
        assert_eq!(tiles.len(), keys.len() * BLOCK_WORDS, "a block's tiles a key");
        Tried { index, keys, tiles, count: 0, next: 1 }
    }

    /// Forgets everything.
    pub(crate) fn reset(&mut self) {
        self.index.fill(0);
        (self.count, self.next) = (0, 1);
        assert!(self.index[0] == 0, "an empty index");
        assert_eq!(self.count, 0);
    }

    /// The blocks there is room for.
    pub(crate) fn room(&self) -> usize {
        assert!(crate::map::index(self.count) <= self.keys.len(), "a bounded table");
        assert!(self.keys.len() < self.index.len(), "empty places to end a probe");
        self.keys.len()
    }

    /// The blocks in use, each its key and its tiles, in no particular order.
    pub(crate) fn blocks(&self) -> impl Iterator<Item = (u32, &[u32])> {
        let used = crate::map::index(self.count);
        assert!(used <= self.keys.len(), "a bounded table");
        assert_eq!(self.tiles.len(), self.keys.len() * BLOCK_WORDS, "a block's tiles a key");
        self.keys[..used].iter().copied().zip(self.tiles.chunks_exact(BLOCK_WORDS))
    }

    /// What decides later play (`crate::world::fields`): the number the next goal takes and the
    /// blocks as a set, since where they lie depends on the order they came in.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Tried { index: _, keys: _, tiles: _, count, next } = self;
        let (held, sum) = crate::digest::unordered(self.blocks());
        assert_eq!(held, *count, "every block counted");
        assert!(*next > 0, "0 numbers no goal");
        (held, sum, next)
    }

    /// The place of the index that leads to `key`, or the empty one it would take.
    fn place(&self, key: u32) -> usize {
        assert!(key != 0, "a key");
        let places = self.index.len();
        let mut at = crate::map::index(key.wrapping_mul(0x9e37_79b1) >> (32 - places.ilog2()));
        for _ in 0..places {
            let block = self.index[at];
            if block == 0 || self.keys[crate::map::index(block - 1)] == key {
                return at;
            }
            at = (at + 1) % places;
        }
        unreachable!("a quarter of the places are empty")
    }

    /// Where the block of `key` is, if there is one.
    fn block(&self, key: u32) -> Option<usize> {
        let block = self.index[self.place(key)].checked_sub(1).map(crate::map::index);
        assert!(block.is_none_or(|at| at < crate::map::index(self.count)), "one in use");
        assert!(block.is_none_or(|at| self.keys[at] == key), "the one asked for");
        block
    }

    /// Whether exploration `number` has tried `tile`; one without a number has tried nothing.
    pub(crate) fn contains(&self, number: u16, tile: (u16, u16)) -> bool {
        if number == 0 {
            return false;
        }
        let (key, row, bit) = split(number, tile);
        self.block(key).is_some_and(|at| self.tiles[at * BLOCK_WORDS + row] & bit != 0)
    }

    /// The block of `key`, made empty when there is none; `None` when every block is in use.
    fn block_for(&mut self, key: u32) -> Option<usize> {
        let place = self.place(key);
        if let Some(at) = self.index[place].checked_sub(1) {
            return Some(crate::map::index(at));
        }
        let at = crate::map::index(self.count);
        if at == self.keys.len() {
            return None;
        }
        self.count += 1;
        (self.index[place], self.keys[at]) = (self.count, key);
        self.tiles[at * BLOCK_WORDS..][..BLOCK_WORDS].fill(0);
        assert!(crate::map::index(self.count) <= self.keys.len(), "a bounded table");
        assert_eq!(self.block(key), Some(at), "found again");
        Some(at)
    }

    /// Keeps `tile` for exploration `number`; false when there is no block left for it.
    fn keep(&mut self, number: u16, tile: (u16, u16)) -> bool {
        let (key, row, bit) = split(number, tile);
        let Some(at) = self.block_for(key) else { return false };
        self.tiles[at * BLOCK_WORDS + row] |= bit;
        assert!(self.contains(number, tile), "kept");
        true
    }

    /// Drops every block whose number `living` does not hold, moving the rest together.
    fn drop_dead(&mut self, living: &[u64; NUMBER_WORDS]) {
        let before = crate::map::index(self.count);
        self.index.fill(0);
        self.count = 0;
        for at in 0..before {
            let key = self.keys[at];
            if !holds(living, number_of(key)) {
                continue;
            }
            let to = crate::map::index(self.count);
            assert!(to <= at, "only toward the front");
            let from = at * BLOCK_WORDS;
            self.tiles.copy_within(from..from + BLOCK_WORDS, to * BLOCK_WORDS);
            self.keys[to] = key;
            let place = self.place(key);
            self.count += 1;
            self.index[place] = self.count;
        }
        assert!(crate::map::index(self.count) <= before, "only dropped");
    }

    /// The number the next goal takes and how many blocks are kept, for a save.
    pub(crate) fn counters(&self) -> (u16, u32) {
        assert!((1..=NUMBER_MAX).contains(&self.next), "a goal's number");
        assert!(crate::map::index(self.count) <= self.keys.len(), "a bounded table");
        (self.next, self.count)
    }

    /// Puts a save's block back; false for one no goal and tile make, one it has already, or
    /// one past the room.
    pub(crate) fn load(&mut self, key: u32, tiles: &[u32; BLOCK_WORDS]) -> bool {
        if !sound(key, tiles) || self.block(key).is_some() {
            return false;
        }
        let Some(at) = self.block_for(key) else { return false };
        self.tiles[at * BLOCK_WORDS..][..BLOCK_WORDS].copy_from_slice(tiles);
        assert!(self.block(key) == Some(at), "found again");
        true
    }

    /// Puts back a tile a save before version 347 kept, a word each: its goal's number in
    /// fourteen bits, then its column and its row in nine.
    pub(crate) fn load_older(&mut self, word: u32) -> bool {
        let part = |bits: u32| u16::try_from(word >> bits & 0x1ff).expect("nine bits");
        let number = u16::try_from(word >> 18).expect("fourteen bits");
        assert!(part(9) < 16 * BLOCK && part(0) < 16 * BLOCK, "a tile of the grid");
        number != 0 && self.keep(number, (part(9), part(0)))
    }

    /// Whether a save's next number can be a table's.
    pub(crate) fn numbers(next: u16) -> bool {
        (1..=NUMBER_MAX).contains(&next)
    }

    /// The next goal's number, as a save gives it.
    pub(crate) fn set_next(&mut self, next: u16) {
        assert!(Tried::numbers(next), "a goal's number");
        self.next = next;
        assert_eq!(self.next, next);
    }

    /// Continues `digest` over the tiles, whatever order their blocks lie in; an empty table
    /// leaves it.
    pub(crate) fn hash(&self, digest: u64) -> u64 {
        const PRIME: u64 = 0x100_0000_01b3;
        if self.count == 0 {
            return digest;
        }
        let sum = self.blocks().fold(0u64, |sum, (key, tiles)| {
            let first = (u64::from(key) ^ 0xcbf2_9ce4_8422_2325).wrapping_mul(PRIME);
            let mixed = tiles.iter().fold(first, |mixed, row| {
                let mixed = (mixed ^ u64::from(*row)).wrapping_mul(PRIME);
                mixed ^ mixed >> 29
            });
            sum.wrapping_add(mixed)
        });
        assert!(self.count > 0, "tiles to hash");
        assert!(self.next != 0, "a goal's number");
        (digest ^ sum ^ u64::from(self.next)).wrapping_mul(PRIME)
    }
}

/// Whether a goal and its tiles make the block of `key` with `tiles`.
pub(crate) fn sound(key: u32, tiles: &[u32; BLOCK_WORDS]) -> bool {
    let sound =
        (1..=u32::from(NUMBER_MAX)).contains(&(key >> 8)) && tiles.iter().any(|row| *row != 0);
    assert!(!sound || number_of(key) != 0, "a goal's");
    assert!(!sound || key != 0, "a key");
    sound
}

/// A bit per goal number.
const NUMBER_WORDS: usize = (NUMBER_MAX as usize + 1).div_ceil(64);

fn holds(living: &[u64; NUMBER_WORDS], number: u16) -> bool {
    let word = living[usize::from(number / 64)];
    assert!(living[0] & 1 == 0, "no goal carries 0");
    word >> (number % 64) & 1 == 1
}

impl World<'_> {
    /// The numbers the units' goals carry, wherever a unit keeps one.
    fn exploring_numbers(&self) -> [u64; NUMBER_WORDS] {
        let mut living = [0u64; NUMBER_WORDS];
        let mut mark = |target: &Target| {
            if let Target::Explore { tried, .. } = target
                && *tried != 0
            {
                living[usize::from(*tried / 64)] |= 1 << (*tried % 64);
            }
        };
        for unit in self.units() {
            let Unit { goal, sorties, chain, queue_one, .. } = unit;
            mark(&goal.target);
            mark(&chain.order.target);
            mark(&queue_one.target);
            sorties.iter().for_each(|sortie| mark(&sortie.target));
            self.goals_queued(unit).iter().for_each(|queued| mark(&queued.target));
        }
        // Every goal that waits here is fresh, loaded or a clone, none of which has tried a tile;
        // one that had would lose them, and its number, if this did not ask.
        self.queue_tails.entries().iter().for_each(|tail| mark(&tail.goal.target));
        assert!(living[0] & 1 == 0, "no goal carries 0");
        assert!(self.unit_count <= crate::units::UNIT_COUNT_MAX, "a bounded walk");
        living
    }

    /// A number for an exploration that tries its first tile: the next in order, or, once the
    /// last has been given, the lowest no goal carries, the dead ones' tiles dropped first.
    fn number_exploration(&mut self) -> u16 {
        let next = self.explore_tried.next;
        if next < NUMBER_MAX {
            self.explore_tried.next = next + 1;
            return next;
        }
        let living = self.exploring_numbers();
        self.explore_tried.drop_dead(&living);
        let free = (1..=NUMBER_MAX).find(|n| !holds(&living, *n));
        let free = free.expect("fewer goals than numbers explore");
        assert!(!holds(&living, free), "no other goal's");
        assert!((1..=NUMBER_MAX).contains(&free));
        free
    }

    /// `U2DSparseArrayPointContainer::Insert` on the explore goal numbered `number` (0 before
    /// its first tile): keeps `tile`. Returns the goal's number.
    pub(crate) fn mark_tried(&mut self, number: u16, tile: (u16, u16)) -> u16 {
        let number = if number == 0 { self.number_exploration() } else { number };
        let count = self.explore_tried.count;
        let due = count >= BLOCKS_USUAL && count % BLOCKS_STEP == 0;
        let due = due && self.explore_tried.block(split(number, tile).0).is_none();
        if due || !self.explore_tried.keep(number, tile) {
            let mut living = self.exploring_numbers();
            living[usize::from(number / 64)] |= 1 << (number % 64);
            self.explore_tried.drop_dead(&living);
            // One left out would be drawn again here and not in the original.
            let kept = self.explore_tried.keep(number, tile);
            let (held, room) = (self.explore_tried.count, self.explore_tried.room());
            assert!(kept, "the tiles explorations tried are full: {held} blocks, {room} fit");
        }
        assert!(number != 0, "a numbered goal");
        assert!(self.explore_tried.contains(number, tile), "never left out");
        number
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use std::vec;
    use std::vec::Vec;

    /// A room whose index has 16 places, for 12 blocks.
    const SMALL: usize = words(16);

    /// A tile in the block `at` of the grid, row by row.
    fn in_block(at: u16) -> (u16, u16) {
        (at % 16 * BLOCK + 3, at / 16 * BLOCK + 31)
    }

    /// Tiles are kept by goal: one goal's are not another's, a goal without a number has none,
    /// and a tile kept twice changes nothing, whatever the room held before.
    #[test]
    fn tiles_are_kept_by_goal() {
        let mut room = vec![u32::MAX; SMALL];
        let mut tried = Tried::over(&mut room);
        assert!(!tried.contains(0, (3, 4)), "no number, no tiles");
        assert!(tried.keep(1, (3, 4)));
        let once = std::format!("{:?}", tried.decides());
        assert!(tried.keep(1, (3, 4)));
        assert_eq!(std::format!("{:?}", tried.decides()), once, "once");
        assert!(tried.contains(1, (3, 4)));
        assert!(!tried.contains(2, (3, 4)), "another goal's");
        assert!(!tried.contains(1, (4, 3)), "another tile");
        let bits = tried.blocks().map(|(_, rows)| rows.iter().map(|r| r.count_ones()).sum());
        assert_eq!(bits.collect::<Vec<u32>>(), [1], "one tile of one block");
    }

    /// Dropping dead goals keeps every living goal's tiles findable, in a full room too, which
    /// has no block for one more before.
    #[test]
    fn a_full_room_drops_dead_goals() {
        let mut room = vec![0; SMALL];
        let mut tried = Tried::over(&mut room);
        for at in 0..12 {
            assert!(tried.keep(at % 3 + 1, in_block(at)));
        }
        assert!(!tried.keep(4, (1, 1)), "full");
        assert!(tried.keep(1, (4, 31)), "a block it has");
        let mut living = [0u64; NUMBER_WORDS];
        living[0] = 1 << 2;
        tried.drop_dead(&living);
        assert_eq!(tried.counters().1, 4, "goal 2's");
        for at in 0..12 {
            assert_eq!(tried.contains(2, in_block(at)), at % 3 == 1, "block {at}");
        }
        assert!(tried.keep(4, (1, 1)), "room again");
        assert!(!tried.contains(4, in_block(0)), "a block used again starts empty");
    }

    /// Two tables with the same tiles kept in another order are equal and hash alike.
    #[test]
    fn the_order_does_not_count() {
        let (mut one, mut two) = (vec![0; words(1 << 8)], vec![0; words(1 << 8)]);
        let (mut a, mut b) = (Tried::over(&mut one), Tried::over(&mut two));
        assert_eq!(a.hash(9), 9, "none leaves the digest");
        for at in 0..500u16 {
            assert!(a.keep(1 + at % 5, (at, 7)));
            assert!(b.keep(1 + (499 - at) % 5, (499 - at, 7)));
        }
        assert!(a.decides() == b.decides(), "the same tiles");
        assert_eq!(a.hash(9), b.hash(9));
        assert!(b.keep(1, (1, 1)));
        assert!(a.decides() != b.decides(), "one more");
        assert_ne!(a.hash(9), b.hash(9));
    }

    /// The largest map, tried whole by every unit of eight people with the highest population
    /// limit: a goal keeps each of its tiles, in no more blocks than a map is counted for, and
    /// as many goals as may explore find room for as much.
    #[test]
    fn every_explorer_may_try_the_largest_map() {
        let mut fixture = Fixture::sized(crate::map::SIDE_MAX / 2);
        let world = fixture.world(1);
        let side = u16::try_from(crate::map::SIDE_MAX).unwrap();
        let on_map = |x: u16, y: u16| {
            world.map().tile(u32::from(x), u32::from(y)).is_some_and(|tile| tile.on_map)
        };
        let mut room = vec![0; TRIED_WORDS];
        let mut tried = Tried::over(&mut room);
        let mut tiles = 0u32;
        for (x, y) in (0..side).flat_map(|y| (0..side).map(move |x| (x, y))) {
            if on_map(x, y) {
                assert!(!tried.contains(1, (x, y)), "not yet");
                assert!(tried.keep(1, (x, y)));
                tiles += 1;
            }
        }
        assert!(tiles > 512 * 512 / 3, "a whole map: {tiles}");
        let whole: Vec<(u32, [u32; BLOCK_WORDS])> =
            tried.blocks().map(|(key, rows)| (key, rows.try_into().unwrap())).collect();
        let kept: u32 = whole.iter().flat_map(|(_, rows)| rows).map(|row| row.count_ones()).sum();
        assert_eq!(kept, tiles, "a bit a tile");
        assert!(whole.len() <= BLOCKS_A_MAP, "{} blocks", whole.len());
        for number in 2..=u32::try_from(EXPLORERS_MAX).unwrap() {
            for (key, rows) in &whole {
                assert!(tried.load((key & 0xff) | number << 8, rows), "goal {number}'s");
            }
        }
        assert_eq!(tried.counters().1 as usize, EXPLORERS_MAX * whole.len(), "all of them");
        for number in [1, 77, u16::try_from(EXPLORERS_MAX).unwrap()] {
            for (x, y) in (0..side).map(|at| (at, at)).chain((0..side).map(|at| (at, 255))) {
                assert_eq!(tried.contains(number, (x, y)), on_map(x, y), "{number}: {x}, {y}");
            }
        }
    }

    /// A tile past the room, every goal in it still living, stops the game, with the counts.
    #[test]
    #[should_panic(expected = "the tiles explorations tried are full: 12 blocks, 12 fit")]
    fn a_tile_past_the_room_stops_the_game() {
        let mut fixture = Fixture::new();
        fixture.tried = vec![0; SMALL];
        let mut world = fixture.world(1);
        let number = (0..12).fold(0, |number, at| world.mark_tried(number, in_block(at)));
        world.mark_tried(number, in_block(12));
    }

    /// A goal's tiles stay wherever the goal is kept: at the head of its unit's queue, waiting in
    /// it, behind its auto waypoints, or in one of the queues for airplanes, head or not. A
    /// number no goal carries is not among the living.
    #[test]
    fn a_goal_is_found_wherever_it_waits() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let unit = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(unit).unwrap();
        let goal = |tried| crate::behavior::Goal {
            target: Target::Explore { x: 1, y: 1, window: 0, modes: 0, tried },
            ..Default::default()
        };
        world.unit_mut(index).goal = goal(1);
        world.goal_push_back(index, goal(2), None);
        world.unit_mut(index).chain.order = goal(3);
        world.unit_mut(index).queue_one = goal(4);
        world.unit_mut(index).sorties = [goal(5), goal(6), goal(7)];
        world.queue_tails.push(crate::queue_tails::Tail { unit, queue: 1, goal: goal(8) });
        let living = world.exploring_numbers();
        assert_eq!((1..=NUMBER_MAX).filter(|n| holds(&living, *n)).collect::<Vec<u16>>().len(), 8);
        assert!((1..=8).all(|number| holds(&living, number)), "each of them");
    }

    /// A word of an older save gives its tile back, column first, to its goal.
    #[test]
    fn an_older_save_gives_its_tiles() {
        let mut room = vec![0; SMALL];
        let mut tried = Tried::over(&mut room);
        assert!(tried.load_older(5 << 18 | 300 << 9 | 41));
        assert!(tried.contains(5, (300, 41)));
        assert!(!tried.contains(5, (41, 300)));
        assert!(!tried.load_older(300 << 9 | 41), "no goal's");
    }
}

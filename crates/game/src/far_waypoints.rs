//! The auto waypoints a unit has beyond those its chain keeps ([`crate::routes::Chain`]).
//!
//! The original's goal queue has no bound, and a walk's auto waypoints are goals of it
//! (`CreateAutoWaypointGoals_004a26e3`). A waypoint that comes up is routed as any goal is, so
//! each time a walker has strayed from it (after a fight, or a push) the route back puts more in
//! front of those that wait, and a computer player's explorer gathers scores of them (party game
//! 7019: 80 at tick 14,617). The port kept 64 and dropped the route once it had them, so the
//! unit walked on another way.
//!
//! The chain still keeps the nearest, beside the unit; the farthest go [`BLOCK`] at a time into
//! blocks here, the last put away the first to come back. A block is never changed while a chain
//! leads to it, so copies of a unit may share it. Nothing gives one back: when none is free,
//! those no unit's chain leads to are ([`World::sweep_far`]). Which block holds what is no
//! rule's, so nothing compares, hashes or saves it.

use crate::behavior::{Facing, Point, Target};
use crate::routes::{CHAIN_MAX, Chain};
use crate::world::World;

/// The waypoints one block keeps: half of a chain, so that a chain has room after one goes and
/// still after one comes back.
pub const BLOCK: usize = 32;
/// The blocks one unit's chain leads to at most **[port: the original's queue has no bound]**:
/// with the chain's own, 8,224 waypoints. A computer player's frigate that cannot get on as it
/// explores is given the same four again and again, some 38 in a thousand ticks: 818 at tick
/// 32,518 of generated game 2064, as many as NeoEE gives it, so this is enough for 200,000. One
/// more stops the game: a waypoint forgotten would part it from NeoEE without a word.
pub const UNIT_BLOCKS_MAX: usize = 255;
/// The waypoints a unit has at most, its chain's and those here.
pub const WAYPOINTS_MAX: usize = CHAIN_MAX + UNIT_BLOCKS_MAX * BLOCK;
/// The blocks of all units together **[port]**: two each for a thousand walkers. One more stops
/// the game, as above.
const BLOCKS_MAX: usize = 2048;
const WORDS: usize = BLOCKS_MAX / 64;
/// The waypoints of all units here at most.
pub(crate) const HELD_MAX: usize = BLOCKS_MAX * BLOCK;

const _: () = assert!(BLOCK * 2 == CHAIN_MAX, "half a chain");
const _: () = assert!(BLOCK == u32::BITS as usize, "a bit a waypoint");
const _: () = assert!(BLOCKS_MAX < u16::MAX as usize && WORDS * 64 == BLOCKS_MAX);
const _: () = assert!(UNIT_BLOCKS_MAX < BLOCKS_MAX, "room for a unit's");
const _: () = assert!(UNIT_BLOCKS_MAX <= u8::MAX as usize, "a chain counts its blocks");
// Every block is a [`BLOCK`] of waypoints and more stay beside the unit, so any file whose goals
// fit the goal queues (`crate::load_room`) has room here for its waypoints.
const _: () = assert!(crate::goal_queues::GOALS_MAX / BLOCK < BLOCKS_MAX, "room for a file's");

/// [`BLOCK`] waypoints as a chain keeps them, the farthest first, and the block of those farther
/// still.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Block {
    pub(crate) tiles: [(u16, u16); BLOCK],
    pub(crate) points: [[u32; 3]; BLOCK],
    pub(crate) exact: u32,
    pub(crate) engages: u32,
    next: u16,
}

impl Block {
    pub(crate) const EMPTY: Block =
        Block { tiles: [(0, 0); BLOCK], points: [[0; 3]; BLOCK], exact: 0, engages: 0, next: 0 };

    /// The location goal's target at waypoint `at`, as the chain gives its own.
    fn target(&self, at: usize) -> Target {
        assert!(at < BLOCK, "a waypoint of the block");
        let ((x, y), [px, py, pz]) = (self.tiles[at], self.points[at]);
        let exact = self.exact >> at & 1 == 1;
        assert!(exact || [px, py, pz] == [0; 3], "a centre keeps no words");
        let point = if exact { Point::Exact { x: px, y: py, z: pz } } else { Point::Centre };
        let facing = Facing::NONE.with_engage(self.engages >> at & 1 == 1);
        Target::Location { x, y, point, facing }
    }
}

/// Where a chain's farther waypoints lie: the block of the nearest of them, and how many blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Far {
    at: u16,
    blocks: u8,
}

impl Far {
    /// How many waypoints lie there.
    pub fn len(self) -> usize {
        assert!(usize::from(self.blocks) <= UNIT_BLOCKS_MAX, "a unit's most");
        assert!(self.blocks > 0 || self.at == 0, "none lie nowhere");
        usize::from(self.blocks) * BLOCK
    }

    /// Whether there are none.
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// The handle with where they lie forgotten, for comparing two worlds' units.
    pub(crate) fn placeless(self) -> Far {
        let blank = Far { at: 0, blocks: self.blocks };
        assert_eq!(usize::from(blank.blocks) * BLOCK, self.len(), "as many");
        blank
    }
}

/// The blocks, and which of them are taken.
#[derive(Debug)]
pub(crate) struct FarWaypoints {
    blocks: [Block; BLOCKS_MAX],
    taken: [u64; WORDS],
}

impl FarWaypoints {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: FarWaypoints =
        FarWaypoints { blocks: [Block::EMPTY; BLOCKS_MAX], taken: [0; WORDS] };

    /// Forgets every block, for a new world or a load.
    pub(crate) fn clear(&mut self) {
        self.taken = [0; WORDS];
        assert!(self.free().is_some(), "all free");
    }

    /// The first block nobody has.
    fn free(&self) -> Option<usize> {
        let word = self.taken.iter().position(|word| *word != u64::MAX)?;
        let at = word * 64 + crate::map::index(self.taken[word].trailing_ones());
        assert!(at < BLOCKS_MAX, "a block");
        assert!(self.taken[word] >> (at % 64) & 1 == 0, "free");
        Some(at)
    }

    fn block(&self, at: u16) -> &Block {
        let at = usize::from(at);
        assert!(at < BLOCKS_MAX, "a block");
        assert!(self.taken[at / 64] >> (at % 64) & 1 == 1, "a chain's");
        &self.blocks[at]
    }
}

impl World<'_> {
    /// Puts a waypoint in front of `chain`'s others, its farthest put away when it is full.
    /// `chain` need not be its unit's yet.
    pub(crate) fn waypoint_push(
        &mut self,
        chain: &mut Chain,
        (tile, point, engages): ((u16, u16), Point, bool),
    ) {
        let before = chain.waypoints();
        if usize::from(chain.count) == CHAIN_MAX {
            self.put_away(chain);
        }
        let at = usize::from(chain.count);
        chain.count += 1;
        chain.put(at, tile, point, engages);
        assert_eq!(chain.waypoints(), before + 1, "one more");
        assert_eq!(chain.tiles().last(), Some(&tile), "the nearest");
    }

    /// Puts a full chain's farthest [`BLOCK`] away. The original's queue takes any number, so
    /// with no room for them the game stops.
    fn put_away(&mut self, chain: &mut Chain) {
        assert_eq!(usize::from(chain.count), CHAIN_MAX, "a full chain");
        let mut block = chain.shed();
        let far = chain.far;
        assert!(
            usize::from(far.blocks) < UNIT_BLOCKS_MAX,
            "a unit's far waypoints are full: {} blocks of {BLOCK}, {UNIT_BLOCKS_MAX} fit",
            far.blocks
        );
        if self.far_waypoints.free().is_none() {
            self.sweep_far(far);
        }
        let free = self.far_waypoints.free();
        let at = free.unwrap_or_else(|| {
            panic!("the far waypoints are full: all {BLOCKS_MAX} blocks of {BLOCK} are walked to")
        });
        block.next = far.at;
        self.far_waypoints.blocks[at] = block;
        self.far_waypoints.taken[at / 64] |= 1 << (at % 64);
        chain.far = Far { at: u16::try_from(at).expect("bounded"), blocks: far.blocks + 1 };
        assert_eq!(chain.far.len(), far.len() + BLOCK, "a block more");
    }

    /// Brings `chain`'s nearest put away waypoints back once only one is left beside the unit,
    /// so passing it finds the next.
    pub(crate) fn bring_back(&self, chain: &mut Chain) {
        if chain.count > 1 || chain.far.is_empty() {
            return;
        }
        let before = chain.waypoints();
        let block = *self.far_waypoints.block(chain.far.at);
        chain.regain(&block);
        let blocks = chain.far.blocks - 1;
        chain.far = Far { at: if blocks == 0 { 0 } else { block.next }, blocks };
        assert_eq!(chain.waypoints(), before, "as many as before");
        assert!(usize::from(chain.count) > BLOCK, "a block's and the one left");
    }

    /// The goal at `chain`'s waypoint `from_nearest`, 0 the next to walk to.
    pub(crate) fn waypoint_target(&self, chain: &Chain, from_nearest: usize) -> Target {
        assert!(from_nearest < chain.waypoints(), "a waypoint of the walk");
        let near = usize::from(chain.count);
        if from_nearest < near {
            return chain.target(near - 1 - from_nearest);
        }
        let farther = from_nearest - near;
        let mut at = chain.far.at;
        for _ in 0..farther / BLOCK {
            at = self.far_waypoints.block(at).next;
        }
        self.far_waypoints.block(at).target(BLOCK - 1 - farther % BLOCK)
    }

    /// Whether a waypoint of `chain` put away lets the unit fight on the way, as
    /// [`Chain::any_engages`] asks of the near ones.
    pub(crate) fn far_engages(&self, chain: &Chain) -> bool {
        assert!(chain.far.is_empty() || chain.count > 0, "behind nearer ones");
        assert!(chain.waypoints() <= WAYPOINTS_MAX, "a bounded walk");
        let mut at = chain.far.at;
        for _ in 0..chain.far.blocks {
            let block = self.far_waypoints.block(at);
            if block.engages != 0 {
                return true;
            }
            at = block.next;
        }
        false
    }

    /// Unit `index`'s waypoints past its chain's own as a save has them, nearest first, put away
    /// as they were.
    pub(crate) fn far_restore(&mut self, index: u32, targets: &[Target]) {
        assert!(targets.len() % BLOCK == 0, "whole blocks");
        assert!(targets.len() <= UNIT_BLOCKS_MAX * BLOCK, "a unit's most");
        let mut far = Far::default();
        for nearer in targets.rchunks(BLOCK) {
            let mut held = Chain::default();
            for (at, target) in nearer.iter().rev().enumerate() {
                let Target::Location { x, y, point, facing } = *target else {
                    unreachable!("an auto waypoint is a location goal")
                };
                held.count += 1;
                held.put(at, (x, y), point, facing.engage);
            }
            let mut block = held.first_block();
            block.next = far.at;
            let at = self.far_waypoints.free().expect("the load refuses more than fit");
            self.far_waypoints.blocks[at] = block;
            self.far_waypoints.taken[at / 64] |= 1 << (at % 64);
            far = Far { at: u16::try_from(at).expect("bounded"), blocks: far.blocks + 1 };
        }
        // The world counts its units only once all are read.
        self.units[crate::map::index(index)].chain.far = far;
    }

    /// Gives back the blocks no unit's chain leads to, nor `held`, a chain not its unit's yet.
    fn sweep_far(&mut self, held: Far) {
        let mut taken = [0u64; WORDS];
        let chains = self.units().iter().map(|unit| unit.chain.far);
        for far in chains.chain(core::iter::once(held)) {
            let mut at = far.at;
            for _ in 0..far.blocks {
                taken[usize::from(at) / 64] |= 1 << (at % 64);
                at = self.far_waypoints.block(at).next;
            }
        }
        let kept = |words: &[u64; WORDS]| words.iter().map(|word| word.count_ones()).sum::<u32>();
        assert!(kept(&taken) <= kept(&self.far_waypoints.taken), "none is found");
        assert!(kept(&taken) >= u32::from(held.blocks), "the held ones stay");
        self.far_waypoints.taken = taken;
    }

    /// Unit `index`'s waypoints put away, nearest first, for a hash or a save.
    pub(crate) fn far_targets(
        &self,
        unit: &crate::units::Unit,
    ) -> impl Iterator<Item = Target> + Clone + '_ {
        let chain = unit.chain;
        assert!(chain.far.is_empty() || chain.count > 0, "behind nearer ones");
        assert!(chain.waypoints() <= WAYPOINTS_MAX, "a bounded walk");
        (usize::from(chain.count)..chain.waypoints())
            .map(move |at| self.waypoint_target(&chain, at))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    fn tile(n: usize) -> (u16, u16) {
        (u16::try_from(n % 60).unwrap(), u16::try_from(n / 60).unwrap())
    }

    /// `chain`'s tiles, nearest first.
    fn walk(world: &World<'_>, chain: &Chain) -> Vec<(u16, u16)> {
        let at = |n| match world.waypoint_target(chain, n) {
            Target::Location { x, y, .. } => (x, y),
            other => panic!("{other:?}"),
        };
        (0..chain.waypoints()).map(at).collect()
    }

    /// 200 waypoints pushed one in front of another, some at an exact point and some that let
    /// the unit fight, are walked last pushed first with both as they were, and the goal they
    /// lead to comes after the last; a copy made on the way walks the same.
    #[test]
    fn a_long_walk_loses_no_waypoint() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let order = crate::behavior::Goal {
            target: Target::Unit { id: 9, tile: (1, 1) },
            ..Default::default()
        };
        let routed = Some(crate::routes::route_key(&order.target));
        let mut chain = Chain::default();
        (chain.routed, chain.order) = (routed, order);
        let point =
            |n: usize| if n % 3 == 0 { Point::exact(4.25, 2.5, 1.0) } else { Point::Centre };
        for n in 0..200 {
            world.waypoint_push(&mut chain, (tile(n), point(n), n % 5 == 0));
        }
        let expected: Vec<_> = (0..200).rev().map(tile).collect();
        assert_eq!((chain.waypoints(), walk(&world, &chain)), (200, expected.clone()));
        let copy = chain;
        for left in (0..200).rev() {
            let Target::Location { x, y, point: at, facing } =
                chain.target(usize::from(chain.count) - 1)
            else {
                panic!("a location goal")
            };
            assert_eq!(((x, y), at, facing.engage), (tile(left), point(left), left % 5 == 0));
            world.bring_back(&mut chain);
            let next = chain.pass();
            assert_eq!(chain.waypoints(), left);
            assert_eq!(next.target == order.target, left == 0, "the order comes last");
        }
        assert_eq!(walk(&world, &copy), expected, "the copy's are untouched");
    }

    /// Blocks no unit leads to any more are taken again, so walks without end never run out.
    #[test]
    fn blocks_are_taken_again() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let unit = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
        let index = world.index_of(unit).unwrap();
        for _ in 0..3 * BLOCKS_MAX / UNIT_BLOCKS_MAX {
            let mut chain = Chain::default();
            for n in 0..WAYPOINTS_MAX {
                world.waypoint_push(&mut chain, (tile(n), Point::Centre, false));
            }
            assert_eq!(chain.waypoints(), WAYPOINTS_MAX);
            world.unit_mut(index).chain = chain;
        }
        let left = walk(&world, &world.unit(unit).unwrap().chain);
        assert_eq!(left[..2], [tile(WAYPOINTS_MAX - 1), tile(WAYPOINTS_MAX - 2)], "the nearest");
        assert_eq!(left.last(), Some(&tile(0)), "and the farthest");
    }

    /// The original's queue has no bound (`AppendGoal` 004412d4), so a waypoint past a unit's
    /// most stops the game instead of leaving the farthest out.
    #[test]
    #[should_panic(expected = "a unit's far waypoints are full: 255 blocks of 32, 255 fit")]
    fn a_waypoint_past_a_units_most_stops_the_game() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let mut chain = Chain::default();
        for n in 0..=WAYPOINTS_MAX {
            world.waypoint_push(&mut chain, (tile(n), Point::Centre, false));
        }
    }

    /// The same with every block walked to by some unit.
    #[test]
    #[should_panic(expected = "the far waypoints are full: all 2048 blocks of 32 are walked to")]
    fn a_waypoint_past_all_units_most_stops_the_game() {
        let mut fixture = Fixture::new();
        fixture.make_room(128);
        let mut world = fixture.world(3);
        for _ in 0..=BLOCKS_MAX / UNIT_BLOCKS_MAX {
            let unit = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
            let index = world.index_of(unit).unwrap();
            let mut chain = Chain::default();
            for n in 0..WAYPOINTS_MAX {
                world.waypoint_push(&mut chain, (tile(n), Point::Centre, false));
            }
            world.unit_mut(index).chain = chain;
        }
    }
}

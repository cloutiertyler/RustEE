//! Whether a unit of an attack sub-group can reach the enemy it would choose: the path tests
//! `EECPAttackSubGroupUnit::FindBestTarget` (004620df, 004624b2 to 00462837, read in the
//! disassembly) puts each choice to, and `CanReachTargetSubsector_0062a522`.
//!
//! The current target, when it stays the best, is taken as it is. Any other choice is tested;
//! one that fails is given up for 30 s (`MarkTargetUnreachable_005e8651`) and taken out, and the
//! best of those left is tried. The tests, in order:
//!
//! 1. **Sub-sector.** An earlier failure may have given up the target's whole sub-sector.
//! 2. **Line of fire**, for a target closer than twice the squared range `R²` (`f32`): it fails
//!    a target standing still (`+0x238` 0) at `R²` or more for a ranged class that sees as far
//!    as it shoots; one within the class's minimum range; and one whose line of fire is blocked
//!    (`FindLineOfFireBlocker_00637f5a`), unless the class shoots over obstacles or high. When
//!    the last block found is the target itself it passes. That block is the search's (one word,
//!    cleared as the search begins), and only a tile test writes it: a choice whose walk tests
//!    none (one standing next to the unit, or without hit points) leaves the wall of the choice
//!    before.
//! 3. **Route** ([`World::can_reach_sub_sector`]), counted by the manager (`+0x2c`), and for a
//!    wall also `CanPathToUnit_0062d696`. A failed route gives up the sub-sector too (not a
//!    wall's).
//! 4. **Firing spot**, when the route left a point in another sub-sector than the target's and
//!    the unit's: a building's, wall's or gate's sub-sector the point's opens into passes; else
//!    the class must be ranged and the point closer than twice `R²` to the target's tile, with
//!    no wall between (`IsLineOfFireClearToLocation_00637d65`), and the point becomes the spot
//!    the unit walks to behind its attack (`OrderUnitAttack` 00459ca3). A wall other than the
//!    target in between gives up the sub-sector.

use super::targeting::{Candidates, Scorer};
use crate::subsectors::kind;
use crate::units::Unit;
use crate::world::World;

/// Pops of a route test, near and far (`0xa`, `0x19`), and the squared distance between
/// (`_DAT_00827920`).
const NEAR_CAP: u32 = 10;
const FAR_CAP: u32 = 25;
const FAR_SQUARED: f32 = 64.0;
/// The route's points: the start, then at most one a pop and the goal's.
const ROUTE_MAX: usize = 2 * FAR_CAP as usize;
/// Sub-sectors given up in one search at most: one a candidate.
const GIVEN_UP_MAX: usize = 2 * super::groups::ENEMIES_MAX;
const _: () = assert!(NEAR_CAP < FAR_CAP && ROUTE_MAX > FAR_CAP as usize + 1);

type Tile = (u16, u16);

/// The answer of the tests on one choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    /// Taken, with the spot to fire from when it is in another sub-sector.
    Taken(Option<Tile>),
    /// Given up, with its sub-sector when `sector`.
    Refused { sector: bool },
}

/// What one search keeps between its choices.
struct Search {
    /// The sub-sectors given up (the set at `ebp-0x70`).
    given_up: [u16; GIVEN_UP_MAX],
    count: usize,
    /// The wall the last tile tested met, an index: a walk that tests none leaves it.
    blocker: Option<u32>,
    /// Route tests made.
    tests: u32,
}

impl Search {
    /// Keeps the wall the last tile test of `walk` met and returns whether it was blocked. A
    /// clear walk can have a wall: `TileBlocksLineOfFire_00637c09` writes the one it found
    /// whether or not it rises above the ray. A walk that tested no tile wrote nothing
    /// (00637f5a returns before its first), so the wall of the choice before stays.
    fn keep_blocker(&mut self, world: &World<'_>, walk: &crate::line_of_fire::Walk) -> bool {
        let known = |at: u32| crate::map::index(at) < world.units().len();
        assert!(walk.blocker.is_none_or(known), "a unit of the world");
        assert!(walk.tested || !walk.blocked, "only a tile tested blocks");
        if walk.tested {
            self.blocker = walk.blocker;
        }
        assert!(self.count <= GIVEN_UP_MAX, "a bounded set");
        walk.blocked
    }

    fn gave_up(&self, serial: u16) -> bool {
        assert!(self.count <= GIVEN_UP_MAX, "a bounded set");
        assert!(!self.given_up[..self.count].contains(&0), "only live sub-sectors");
        serial != 0 && self.given_up[..self.count].contains(&serial)
    }

    fn give_up(&mut self, serial: u16) {
        if serial != 0 && !self.gave_up(serial) {
            self.given_up[self.count] = serial;
            self.count += 1;
        }
        assert!(serial == 0 || self.gave_up(serial), "in the set");
        assert!(self.count <= GIVEN_UP_MAX, "one a candidate at most");
    }
}

/// `FindBestTarget` (slot 4, 004620df) over the sub-group's two lists (`+0x30`, then `+0x40`
/// only when the first gives nothing; the other way round for kind 20,
/// `computer::enemies_near`), each from its back ([`Candidates::of`]), the choice put to the
/// tests above. The target with its firing spot, if any, or none when nothing is left; and how
/// many route tests it made.
pub(super) fn find_best(
    world: &mut World<'_>,
    scorer: Scorer<'_>,
    (first, second): (&[u32], &[u32]),
    unit: &Unit,
    current: Option<u32>,
) -> (Option<(u32, Option<Tile>)>, u32) {
    let Some(me) = world.index_of(unit.id) else { return (None, 0) };
    world.ensure_sub_sectors();
    let lists =
        if super::targeting::siege(world, unit) { [second, first] } else { [first, second] };
    let mut search = Search { given_up: [0; GIVEN_UP_MAX], count: 0, blocker: None, tests: 0 };
    for listed in lists {
        let mut left = Candidates::of(world, scorer, listed, (me, unit), current);
        for _ in 0..=listed.len() {
            let Some((chosen, is_current)) = left.best(world) else { break };
            assert!(listed.contains(&chosen), "a listed enemy");
            if is_current {
                return (Some((chosen, None)), search.tests);
            }
            let at = world.index_of(chosen).expect("a scored unit");
            match tested(world, &mut search, (me, at)) {
                Verdict::Taken(spot) => return (Some((chosen, spot)), search.tests),
                Verdict::Refused { sector } => {
                    world.mark_unreachable(me, at);
                    if sector {
                        let tile = world.anchor(&world.units()[crate::map::index(at)]);
                        search.give_up(world.sub_sector_at(tile));
                    }
                    left.erase(chosen);
                }
            }
        }
    }
    assert!(crate::map::index(search.tests) <= first.len() + second.len(), "one an enemy");
    (None, search.tests)
}

/// The tests of the module's list on target `target` for unit `me` (indices).
fn tested(world: &mut World<'_>, search: &mut Search, (me, target): (u32, u32)) -> Verdict {
    let (unit, aimed) =
        (world.units()[crate::map::index(me)], world.units()[crate::map::index(target)]);
    assert!(me != target, "nobody attacks itself");
    let serial = world.sub_sector_at(world.anchor(&aimed));
    if search.gave_up(serial) {
        return Verdict::Refused { sector: false };
    }
    let range = world.class_of(&unit).range;
    // `fld`, `fmul`, `fstp dword`, then doubled and stored.
    let squared = range * range;
    let twice = squared + squared;
    if out_of_fire(world, search, (&unit, &aimed), (squared, twice))
        && search.blocker != Some(target)
    {
        return Verdict::Refused { sector: false };
    }
    search.tests += 1;
    let (reached, point) = world.can_reach_sub_sector(me, target);
    if !reached {
        return Verdict::Refused { sector: true };
    }
    if super::targeting::wall(world, &aimed) && !world.can_path_to_unit(me, target).0 {
        return Verdict::Refused { sector: false };
    }
    if serial == 0 {
        return Verdict::Refused { sector: false };
    }
    let Some(point) = point.filter(|_| serial != world.sub_sector_at(unit.tile())) else {
        return Verdict::Taken(None);
    };
    let verdict = spot_tested(world, search, (&unit, target), (point, serial), twice);
    assert!(verdict != Verdict::Taken(None) || serial != 0, "a target on the graph");
    verdict
}

/// Test 2: whether the target fails for where it stands and what stands between. The last
/// block found is kept in `search`.
fn out_of_fire(
    world: &World<'_>,
    search: &mut Search,
    (unit, aimed): (&Unit, &Unit),
    (squared, twice): (f32, f32),
) -> bool {
    let apart = crate::can_path::near(unit, aimed);
    assert!(squared >= 0.0, "a square");
    if apart >= twice {
        return false;
    }
    let stats = world.class_of(unit);
    let (sight, over) = (stats.line_of_sight, stats.ignores_line_of_fire || stats.shoots_high);
    let base = &world.rules.classes[usize::from(unit.class)];
    let sees = !base.melee && sight >= stats.range;
    let nearest = base.minimum_range * base.minimum_range;
    if (aimed.speed == 0.0 && sees && apart >= squared) || apart < nearest {
        return true;
    }
    if over {
        return false;
    }
    let Some(walk) = world.line_of_fire(unit, aimed) else { return false };
    search.keep_blocker(world, &walk)
}

/// Test 4: the route's `point` lies outside the unit's own walk to the target's sub-sector
/// `serial`.
fn spot_tested(
    world: &World<'_>,
    search: &mut Search,
    (unit, target): (&Unit, u32),
    (point, serial): (Tile, u16),
    twice: f32,
) -> Verdict {
    let signed = |v: u32| i32::try_from(v).expect("a tile of the grid");
    let tile = world.anchor(&world.units()[crate::map::index(target)]);
    let stands = (u32::from(point.0), u32::from(point.1));
    let ends = world.sub_sector_at(stands);
    assert!(serial != 0, "the target's sub-sector");
    if ends == 0 || ends == serial || world.opens_into(unit, (ends, serial)) {
        return Verdict::Taken(None);
    }
    let class = world.class_of(unit);
    if world.rules.classes[usize::from(unit.class)].melee || apart(stands, tile) >= f64::from(twice)
    {
        return Verdict::Refused { sector: false };
    }
    if class.ignores_line_of_fire || class.shoots_high {
        return Verdict::Taken(Some(point));
    }
    let walk =
        world.walls_between((signed(stands.0), signed(stands.1)), (signed(tile.0), signed(tile.1)));
    if search.keep_blocker(world, &walk) {
        Verdict::Refused { sector: walk.blocker != Some(target) }
    } else {
        Verdict::Taken(Some(point))
    }
}

/// The squared distance of two tiles (`IntPointSquaredDistanceFloat_0041210d`).
fn apart(a: (u32, u32), b: (u32, u32)) -> f64 {
    let (dx, dy) = (a.0.abs_diff(b.0), a.1.abs_diff(b.1));
    assert!(dx <= 512 && dy <= 512, "tiles of the grid");
    let squared = f64::from(dx * dx + dy * dy);
    assert!(squared >= 0.0, "a square");
    squared
}

impl World<'_> {
    /// Whether `unit` may pass from sub-sector `from` into its neighbour `into`, a building's,
    /// wall's or gate's (`PointerListContains_0041e7c3`, `AreAIAreasLinked_0042eae8` with the
    /// class's allowance).
    fn opens_into(&self, unit: &Unit, (from, into): (u16, u16)) -> bool {
        let structure = [kind::BUILDING, kind::WALL, kind::GATE];
        let gate = self.rules.catalog.in_set(crate::routes::GATE_SET, unit.class);
        let kinds = crate::routes::allowance(self.kind(unit.owner, unit.class), gate);
        let opens = self.graph.get(into).is_some_and(|s| structure.contains(&s.kind))
            && self.sub_sectors_linked(&kinds, (from, into));
        assert!(from != into, "two sub-sectors");
        assert!(!opens || into != 0, "a live one");
        opens
    }

    /// `CanReachTargetSubsector_0062a522` of unit `index` and target `target` (indices), asked
    /// with the point and no cap of its own. True with no point for a class that does not move
    /// or needs no path, when both stand in one sub-sector, or either in none; false when either
    /// is held by another. Otherwise a route query of no unit, run to its end
    /// ([`World::bounded_route`]), of [`NEAR_CAP`] pops, or [`FAR_CAP`] past 8 tiles: its last
    /// sub-sector must be the target's, or open into it when that is a structure's. A ranged
    /// class may also fire from there: the last sub-sector's tile nearest the target must lie
    /// within its range (a distance whose square is at most the range's, stored). The point is
    /// that tile, else the centre of the target's sub-sector; none without a route.
    pub(crate) fn can_reach_sub_sector(&mut self, index: u32, target: u32) -> (bool, Option<Tile>) {
        let (unit, aimed) =
            (self.units()[crate::map::index(index)], self.units()[crate::map::index(target)]);
        assert!(index != target, "a unit asks about another");
        self.ensure_sub_sectors();
        let tiles = (self.anchor(&unit), self.anchor(&aimed));
        let (start, goal) = (self.sub_sector_at(tiles.0), self.sub_sector_at(tiles.1));
        let base = &self.rules.classes[usize::from(unit.class)];
        let (melee, object) = (base.melee, unit.class);
        let still = base.maximum_velocity == 0.0
            || !crate::can_path::moves_by_path(base.unit_class, object);
        if still || start == goal || start == 0 || goal == 0 {
            return (true, None);
        }
        if crate::can_path::carried(&unit) || crate::can_path::carried(&aimed) {
            return (false, None);
        }
        let far = crate::can_path::near(&unit, &aimed) > FAR_SQUARED;
        let cap = if far { FAR_CAP } else { NEAR_CAP };
        let gate = self.rules.catalog.in_set(crate::routes::GATE_SET, unit.class);
        let kinds = crate::routes::allowance(self.kind(unit.owner, unit.class), gate);
        self.number_route_query();
        let mut route = [(0u16, 0u16); ROUTE_MAX];
        let count = self.bounded_route((unit.owner, cap), tiles, (kinds, None), &mut route);
        let Some(last) = count.filter(|n| *n > 0).map(|n| route[n.min(ROUTE_MAX) - 1]) else {
            return (false, None);
        };
        let end = self.sub_sector_at((u32::from(last.0), u32::from(last.1)));
        if end == 0 {
            return (false, None);
        }
        let center = self.graph.get(goal).expect("live").center;
        if end == goal || self.opens_into(&unit, (end, goal)) {
            return (true, Some(center));
        }
        if melee {
            return (false, Some(center));
        }
        let range = self.class_of(&unit).range;
        let squared = range * range;
        let at = tiles.1;
        let to = (u16::try_from(at.0).expect("small"), u16::try_from(at.1).expect("small"));
        let spot = self.nearest_in(end, to).expect("a live sub-sector");
        let reached = apart((spot.0.into(), spot.1.into()), at) <= f64::from(squared);
        assert!(self.sub_sector_at((spot.0.into(), spot.1.into())) == end, "a tile of its own");
        (reached, Some(spot))
    }
}

#[cfg(test)]
mod tests {
    use super::super::targeting::SHIPPED;
    use super::*;
    use crate::world::tests::Fixture;

    const SCORER: Scorer<'static> = Scorer {
        rows: &SHIPPED,
        enemy: Some(2),
        members: 0,
        fighters: 0,
        breach: None,
        wonder: false,
    };

    /// A fixture whose fighter (class 1) walks, shoots `range` tiles and sees `sight`.
    fn shooters(range: f32, sight: f32) -> Fixture {
        let mut fixture = Fixture::sized(20);
        fixture.players = 3;
        let class = &mut fixture.classes[1];
        (class.range, class.line_of_sight, class.unit_class) = (range, sight, 5);
        class.melee = false;
        class.passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
        fixture
    }

    /// Land 40 tiles across with deep water over columns `water`, players 1 and 2 at war.
    fn world_with(fixture: &mut Fixture, water: core::ops::Range<u32>) -> World<'_> {
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        for x in water {
            for y in 0..world.map().side() {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        world
    }

    /// Test 2: a ranged class that sees as far as it shoots gives up a target standing between
    /// its range and the square root of two times it, for as long as neither moves; farther or
    /// nearer it takes it, and it keeps its current target without a test.
    #[test]
    fn a_still_target_just_out_of_range_is_given_up() {
        let mut fixture = shooters(4.0, 6.0);
        for (column, taken) in [(3.5, true), (5.0, false), (6.5, true)] {
            let mut world = world_with(&mut fixture, 0..0);
            let me = world.spawn(1, 1, 14.5, 20.5, None).unwrap();
            let enemy = world.spawn(2, 1, 14.5 + column, 20.5, None).unwrap();
            let unit = *world.unit(me).unwrap();
            let listed: &[u32] = &[enemy];
            let (kept, _) = find_best(&mut world, SCORER, (listed, &[]), &unit, Some(enemy));
            assert_eq!(kept, Some((enemy, None)), "the current target at {column}");
            let (found, _) = find_best(&mut world, SCORER, (listed, &[]), &unit, None);
            assert_eq!(found, taken.then_some((enemy, None)), "at {column}");
            let (again, tests) = find_best(&mut world, SCORER, (listed, &[]), &unit, None);
            assert_eq!((again.is_some(), tests > 0), (taken, taken), "marked at {column}");
        }
    }

    /// Test 3: over deep water a walking unit reaches no sub-sector of the far shore, so a far
    /// enemy there is given up and the one on its own side taken; a narrow channel within the
    /// range is fired over from the near shore's tile nearest the target.
    #[test]
    fn an_enemy_over_the_water_is_taken_only_within_range_of_the_shore() {
        let mut fixture = shooters(5.0, 4.0);
        let mut world = world_with(&mut fixture, 12..24);
        let me = world.spawn(1, 1, 8.5, 20.5, None).unwrap();
        let over = world.spawn(2, 1, 28.5, 20.5, None).unwrap();
        let unit = *world.unit(me).unwrap();
        let (mine, aimed) = (world.index_of(me).unwrap(), world.index_of(over).unwrap());
        let answer = world.can_reach_sub_sector(mine, aimed);
        assert!(!answer.0, "no way over: {answer:?}");
        let (found, tests) = find_best(&mut world, SCORER, (&[over], &[]), &unit, None);
        assert_eq!((found, tests), (None, 1), "given up");
        let near = world.spawn(2, 1, 6.5, 20.5, None).unwrap();
        let (found, _) = find_best(&mut world, SCORER, (&[near, over], &[]), &unit, None);
        assert_eq!(found, Some((near, None)), "its own side");

        let mut world = world_with(&mut fixture, 14..16);
        let me = world.spawn(1, 1, 8.5, 20.5, None).unwrap();
        let over = world.spawn(2, 1, 17.5, 20.5, None).unwrap();
        let unit = *world.unit(me).unwrap();
        let (found, _) = find_best(&mut world, SCORER, (&[over], &[]), &unit, None);
        let (target, spot) = found.expect("fired at over the channel");
        assert_eq!(target, over);
        let (x, y) = spot.expect("from a spot on the near shore");
        assert!(x < 14 && apart((x.into(), y.into()), (17, 20)) <= 25.0, "in range: ({x}, {y})");
    }

    /// A walk from high ground over a lower wall is clear and still names the wall, as the
    /// original's tile test writes it whether or not it blocks (00637c09); from level ground
    /// the same wall blocks. The search keeps the wall either way.
    #[test]
    fn a_wall_fired_over_is_kept_without_a_block() {
        let mut fixture = shooters(4.0, 6.0);
        let wall = crate::classes::Class {
            present: true,
            hit_points: 100,
            blocks: true,
            tile_size: 1,
            passes: [true; crate::map::TILE_CLASS_COUNT],
            ..crate::classes::Class::default()
        };
        let class = u16::try_from(fixture.classes.len()).unwrap();
        fixture.classes.push(wall);
        fixture.sets = [[0u64; crate::effects::SET_WORDS]; 10].to_vec();
        fixture.sets[9][0] = 1 << class;
        let mut world = fixture.world(3);
        let id = world.spawn(2, class, 14.5, 10.5, None).unwrap();
        world.count_blockers();
        let wall = world.index_of(id);
        let mut search = Search { given_up: [0; GIVEN_UP_MAX], count: 0, blocker: None, tests: 0 };
        let level = world.walls_between((10, 10), (15, 10));
        assert!(search.keep_blocker(&world, &level), "level, the wall blocks");
        assert_eq!(search.blocker, wall);
        search.blocker = None;
        assert!(world.map_mut().set_lowest(10, 10, 5.0), "the shooter's tile raised");
        let over = world.walls_between((10, 10), (15, 10));
        assert!(!search.keep_blocker(&world, &over), "from above, it is fired over");
        assert_eq!(search.blocker, wall, "and kept all the same");
        // The next tile over, no tile lies between: nothing is tested and the wall stays.
        let beside = world.walls_between((10, 10), (11, 10));
        assert!(!beside.tested && !search.keep_blocker(&world, &beside), "nothing between");
        assert_eq!(search.blocker, wall, "the wall met before");
        // Open ground tested leaves none.
        let open = world.walls_between((10, 14), (15, 14));
        assert!(open.tested && !search.keep_blocker(&world, &open), "nothing in the way");
        assert_eq!(search.blocker, None, "a tile tested says there is none");
    }
}

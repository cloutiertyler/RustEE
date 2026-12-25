//! Running from danger (`notes/actions.md` 3.2, `notes/citizens.md` 4.3): RunFromAttacker
//! (2019, class slot 38, `EEUnitClass::RunFromAttacker` 0062371e) runs from the recorded attacker
//! or else the nearest threat, and FleeDanger (8019, class slot 16, `EEUnitClass::FleeDanger`
//! 00620687) from the nearest threat only.
//!
//! Both take the octant from the unit's tile toward the threat's (`FUN_0062f451`), turn it by a
//! random three to six octants (`RandomOctantAround_00632ffc`: two draws), then try up to seven
//! octants in numeric order, a fixed distance away, for a tile the unit may stand on. Nature's
//! units (player slot 0: animals) run a random one or two tiles (one draw before the turn);
//! everyone else `round(LOS × 1.5)` tiles. A tile found becomes a location goal and the unit
//! prepares to move; none, it goes Idle.
//!
//! The nearest threat's ties are broken by the original's walk outward from the unit along the
//! world's complex-unit list, which is kept sorted by tile x as units move
//! (`EEWorld::ResortUnit` 005310b3, `crate::unit_list`).

use super::{Facing, Goal, Point, Target, action};
use crate::units::Unit;
use crate::world::World;

/// The original's π/8 (`DAT_00833b20`) and 4/π (`DAT_00833b1c`), as `FUN_0062f451` reads them.
const EIGHTH_TURN: f32 = f32::from_bits(0x3ec9_0fdb);
const OCTANTS_PER_RADIAN: f32 = f32::from_bits(0x3fa2_f983);
/// How far the others run, in lines of sight (`DAT_00832094`).
const RUN_LINES_OF_SIGHT: f32 = 1.5;
/// The tile a unit off the map stands on (`RTSUnit+0x1c`, `-10000`).
const OFF_MAP: i32 = -10_000;
/// The octants tried: the counter reaching 8 stops the search before an eighth tile is tested.
const TRIES_MAX: u8 = 7;
/// Threats at the nearest distance whose list order is compared; more are taken in slot order.
const TIED_MAX: usize = 1024;

const _: () = assert!(EIGHTH_TURN > 0.39 && EIGHTH_TURN < 0.40, "π/8");
const _: () = assert!(OCTANTS_PER_RADIAN > 1.27 && OCTANTS_PER_RADIAN < 1.28, "4/π");

/// The floor of `value` as the original takes it (`ROUND`, then one less when above).
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "map scale")]
fn floor(value: f32) -> i32 {
    assert!(value.is_finite() && value.abs() < 1.0e7, "a coordinate");
    let truncated = value as i32;
    let floored = if (truncated as f32) > value { truncated - 1 } else { truncated };
    assert!(floored as f32 <= value && value < (floored + 1) as f32);
    floored
}

/// The octant of the heading from tile `from` toward tile `to` (`FUN_0062f451`), with the
/// yaw convention (0 faces +y): 4 is +y, 0 is −x+y, 1 −x, 2 −x−y, 3 −y, 7 +x−y, 6 +x, 5 +x+y.
/// The angle is `UMArcTan2`'s, left on the stack, and the octant `_ftol` of the unrounded
/// product (0062f47a to 0062f4bc). The threat's own tile is at angle π/2, octant 1, as there.
#[allow(clippy::cast_precision_loss, reason = "tile differences under 2^24")]
pub(crate) fn octant_toward(from: (i32, i32), to: (i32, i32)) -> u8 {
    let angle = rts_engine::trig::arc_tan2((from.0 - to.0) as f32, (to.1 - from.1) as f32);
    assert!(angle.double().is_finite(), "an angle");
    let octant = if angle > EIGHTH_TURN {
        ((angle - EIGHTH_TURN) * OCTANTS_PER_RADIAN).truncate()
    } else if angle < -EIGHTH_TURN {
        let turned = (5.0 - (angle + EIGHTH_TURN) * OCTANTS_PER_RADIAN).truncate();
        if turned > 7 { 3 } else { turned }
    } else {
        4
    };
    assert!((0..8).contains(&octant), "eight octants");
    u8::try_from(octant).expect("checked")
}

/// Octant `octant` turned `turns` steps round the ring (`EETurnDirection`): toward increasing
/// yaw (0, 1, 2, 3, 7, 6, 5, 4), or the other way when `back`.
pub(crate) fn turn_octant(octant: u8, turns: u32, back: bool) -> u8 {
    const AHEAD: [u8; 8] = [1, 2, 3, 7, 0, 4, 5, 6];
    const BEHIND: [u8; 8] = [4, 0, 1, 2, 5, 6, 7, 3];
    assert!(octant < 8, "an octant");
    assert!(turns <= 8, "at most a full turn");
    let mut turned = octant;
    for _ in 0..turns {
        turned = if back { BEHIND[usize::from(turned)] } else { AHEAD[usize::from(turned)] };
    }
    turned
}

/// Tile `(x, y)` moved `distance` tiles along octant `octant` (`OffsetTileInDirection_00632e7c`).
pub(crate) fn offset_in_octant((x, y): (i32, i32), octant: u8, distance: i32) -> (i32, i32) {
    const STEPS: [(i32, i32); 8] =
        [(-1, 1), (-1, 0), (-1, -1), (0, -1), (0, 1), (1, 1), (1, 0), (1, -1)];
    assert!(octant < 8, "an octant");
    assert!(distance.unsigned_abs() <= 1 << 20, "a distance on a map's scale");
    let (dx, dy) = STEPS[usize::from(octant)];
    (x + dx * distance, y + dy * distance)
}

impl World<'_> {
    /// RunFromAttacker's entry (class slot 38, 0062371e): run from the recorded attacker
    /// (`u+0x1dc`), alive or not, by the tile it stands on or fell on, one rebuilt since too
    /// ([`World::body_named`]), or else the nearest threat; with neither,
    /// FleeDanger (class slot 16), which finds none either and goes Idle. The
    /// recorded attacker is forgotten either way.
    pub(crate) fn run_from_attacker(&mut self, index: u32) -> u16 {
        let unit = self.units()[crate::map::index(index)];
        self.unit_mut(index).attacker = None;
        let next = match unit.attacker.and_then(|a| self.body_named(a)) {
            Some(attacker) => self.run_from(index, self.list_tile(&attacker)),
            None => self.flee_danger(index),
        };
        assert!(self.units()[crate::map::index(index)].attacker.is_none(), "forgotten");
        assert!(next == action::IDLE || next == action::PREPARE_TO_MOVE);
        next
    }

    /// FleeDanger's entry (class slot 16, 00620687): run from the nearest threat; none, Idle.
    /// Unlike RunFromAttacker it neither reads nor clears the recorded attacker.
    pub(super) fn flee_danger(&mut self, index: u32) -> u16 {
        let attacker = self.units()[crate::map::index(index)].attacker;
        let next = match self.nearest_threat(index) {
            Some(threat) => {
                let toward = self.list_tile(&self.units()[crate::map::index(threat)]);
                self.run_from(index, toward)
            }
            None => action::IDLE,
        };
        assert_eq!(self.units()[crate::map::index(index)].attacker, attacker, "untouched");
        assert!(next == action::IDLE || next == action::PREPARE_TO_MOVE);
        next
    }

    /// FleeDanger's entry called straight on the unit's class (slot 16), as a computer player's
    /// pull-back does (`PullBack` 00462981): the run, or Idle, entered at once
    /// (`FUN_005efcf0`), whatever action the unit was in. Returns the action entered.
    pub(crate) fn flee_danger_now(&mut self, index: u32) -> u16 {
        assert!(self.units()[crate::map::index(index)].alive, "a living unit");
        let next = self.flee_danger(index);
        self.enter(index, next);
        assert!(next == action::IDLE || next == action::PREPARE_TO_MOVE, "run or rest");
        next
    }

    /// The run itself from the threat's tile `toward`, shared by both entries: distance, octant
    /// and the tile search; a tile found becomes a location goal (behind an explore goal, else
    /// in place of the goals).
    fn run_from(&mut self, index: u32, toward: (i32, i32)) -> u16 {
        let unit = self.units()[crate::map::index(index)];
        let from = self.list_tile(&unit);
        let nature = unit.owner == 0;
        let distance = if nature {
            self.random_integer(1, 2)
        } else {
            let sight = self.class_of(&unit).line_of_sight * RUN_LINES_OF_SIGHT;
            u32::try_from(crate::scalar::round_ties_even(sight).clamp(0, 4096)).expect("clamped")
        };
        let distance = i32::try_from(distance).expect("small");
        let spread = u32::from(!nature);
        let turns = self.random_integer(0, spread * 2 + 1) + 4 - spread;
        let back = self.random_integer(0, 1) != 0;
        let mut octant = turn_octant(octant_toward(from, toward), turns % 8, back);
        let Some((_, point)) = (0..TRIES_MAX).find_map(|_| {
            let found = self.run_tile(&unit, octant, distance);
            octant = (octant + 1) % 8;
            self.runs_to(&unit, found.0).then_some(found)
        }) else {
            return action::IDLE;
        };
        let keep = matches!(unit.goal.target, Target::Explore { .. });
        // `EEUGLocation_00614ce6` keeps the moved point itself, its height 0, not the tile's
        // centre. A flier's may lie off the map: the port's goal then holds the map's nearest tile
        // beside it, as a leaving herd's does (`crate::herd_leaving`).
        let (x, y) = crate::restore_goals::held_tile(self, point.0, point.1).expect("a point");
        let target = Target::Location {
            x,
            y,
            point: Point::exact(point.0, point.1, 0.0),
            facing: Facing::NONE,
        };
        // The goal counts as the player's own (00623879 and 006207d6 push 1).
        let goal = Goal { target, player: true, attempts: 0 };
        self.push_goal(index, goal, keep);
        assert!((3..=6).contains(&turns), "turned away");
        assert_eq!(self.units()[crate::map::index(index)].goal, goal);
        action::PREPARE_TO_MOVE
    }

    /// The unit's position moved `distance` tiles along `octant`, its place within the tile
    /// kept (`EEMoveInDirection` 00632f73), and the tile under it, off the map or on it.
    #[allow(clippy::cast_precision_loss, reason = "tiles under 2^24")]
    fn run_tile(&self, unit: &Unit, octant: u8, distance: i32) -> ((i32, i32), (f32, f32)) {
        assert!(!unit.held, "a unit that runs stands on the map");
        let (fx, fy) = (floor(unit.x), floor(unit.y));
        let (tx, ty) = offset_in_octant((fx, fy), octant, distance);
        let (x, y) = (tx as f32 + (unit.x - fx as f32), ty as f32 + (unit.y - fy as f32));
        assert!(x.is_finite() && y.is_finite(), "a point");
        ((floor(x), floor(y)), (x, y))
    }

    /// Whether the run takes the tile `(x, y)` (`IsTilePassableForUnit_0062c7c8`): a flier's
    /// class (`+0x5d4` bit 0) that is no helicopter's (class slot 23) is let through before the
    /// tile is looked at (0062c7ff), so it runs off the map; any other unit must be able to
    /// stand there ([`World::may_stand`]).
    fn runs_to(&self, unit: &Unit, (x, y): (i32, i32)) -> bool {
        let unit_class = self.class_of(unit).unit_class;
        let helicopter = crate::collision::layer(unit_class) & 4 != 0;
        if crate::flight::flies(unit_class) && !helicopter {
            return true;
        }
        let tile = u32::try_from(x).ok().zip(u32::try_from(y).ok());
        let runs = tile.is_some_and(|tile| self.may_stand(unit, tile));
        assert!(!runs || x >= 0, "on the map's columns");
        assert!(!runs || y >= 0, "on the map's rows");
        runs
    }

    /// Whether the unit may stand on `tile` (`IsTilePassableForUnit_0062c7c8`): on the map off
    /// its edge, of a tile class its class passes, let in by its water mode (`crate::water`),
    /// and blocked by no object (the tile's count of blocking units stands for slot `+0x48` of
    /// each unit listed on it). A flier may be anywhere, but a helicopter (class slot 23) asks
    /// for a tile its class passes, whatever stands there.
    pub(crate) fn may_stand(&self, unit: &Unit, (x, y): (u32, u32)) -> bool {
        let class = self.class_of(unit);
        let side = self.map().side();
        if x < side && y < side && crate::flight::flies(class.unit_class) {
            let helicopter = crate::collision::layer(class.unit_class) & 4 != 0;
            return !helicopter || self.map().passable(x, y, &class.passes);
        }
        let may = x < side
            && y < side
            && self.map().passable(x, y, &class.passes)
            && self.water_allows(unit, (x, y))
            && !self.map().blocked(x, y, class.passes_trees)
            && self.gate_lets_through(Some(unit), (x, y));
        assert!(!may || (x < side && y < side), "on the map");
        assert!(side > 0, "a map with tiles");
        may
    }

    /// The unit's tile on the world's list (`RTSUnit+0x1c/+0x20`): the footprint's lowest
    /// tile, or `-10000` on both axes when it is off the map.
    pub(super) fn list_tile(&self, unit: &Unit) -> (i32, i32) {
        let tile =
            if unit.held { (OFF_MAP, OFF_MAP) } else { crate::original::tile_of(self, unit, true) };
        assert!(tile.0 >= OFF_MAP && tile.1 >= OFF_MAP);
        assert_eq!(unit.held, tile.0 == OFF_MAP, "off the map exactly when held");
        tile
    }

    /// Whether `unit` is on the world's list of complex units (`DAT_00918318`): a complex
    /// class, its body not yet gone ([`World::original_checksum`] counts the same units).
    pub(super) fn listed(&self, unit: &Unit) -> bool {
        let listed =
            self.class(unit.class).is_some_and(|c| crate::units::is_complex(c, unit.class))
                && (unit.alive || unit.corpse > 0);
        assert!(!listed || !unit.deleted, "a deleted unit's body is gone");
        listed
    }

    /// Whether `other` threatens unit `id` (`FindNearestThreat_0062fe01`): its goal attacks
    /// it (`EEUGAttackUnit`, or an attack order) or gathers it (`EEUGGather`: a hunter). The
    /// dead never do: `EEComplexUnit::Kill` (005ed43f) clears the head goal (`+0x1f0`) the test
    /// reads, where the port keeps it for the dying actions.
    fn threatens(other: &Unit, id: u32) -> bool {
        let goal = match other.goal.target {
            Target::Unit { id: target, .. } => target == id,
            Target::Gather { resource, .. } => resource == Some(id),
            _ => false,
        };
        let ordered =
            other.action == 0 && other.order == crate::units::Order::Attack { target: id };
        assert!(other.id != id || !goal, "a unit never targets itself");
        assert!(!ordered || other.action == 0, "orders drive only unscripted units");
        other.alive && (goal || ordered)
    }

    /// The nearest threat to unit `index` (`FindNearestThreat_0062fe01`): the unit on the
    /// world's list whose goal attacks or gathers it, nearest by squared tiles from the unit's
    /// tile to the threat's nearest footprint tile; ties go to the one met first walking the
    /// list outward from the unit, one step back and then one forward. A unit made or rebuilt in
    /// this tick is on no list until the tick's end (`World::place_queued_units`), and the one it
    /// replaced is dead, so neither threatens anybody.
    pub(crate) fn nearest_threat(&self, index: u32) -> Option<u32> {
        let unit = self.units()[crate::map::index(index)];
        let from = self.list_tile(&unit);
        let mut best = i64::MAX;
        let mut tied = [0u32; TIED_MAX];
        let mut count = 0usize;
        for at in 0..self.unit_count {
            let other = &self.units()[crate::map::index(at)];
            if at == index
                || !self.listed(other)
                || !Self::threatens(other, unit.id)
                || !self.unit_list.is_linked(at)
            {
                continue;
            }
            let near = self.footprint_tile_toward(other, from);
            let squared = (i64::from(from.0) - near.0).pow(2) + (i64::from(from.1) - near.1).pow(2);
            if squared < best {
                (best, count) = (squared, 0);
            }
            if squared == best {
                crate::room::push("threats at one distance", &mut tied, &mut count, at);
            }
        }
        assert!(count <= TIED_MAX);
        assert!(count == 0 || best < i64::MAX, "a distance for every threat");
        self.first_met(index, &tied[..count])
    }

    /// The tile of `other`'s footprint nearest `from` (`NearestFootprintTile_0061680d`), as
    /// 64-bit coordinates; its list tile when off the map.
    fn footprint_tile_toward(&self, other: &Unit, from: (i32, i32)) -> (i64, i64) {
        if other.held || from.0 < 0 || from.1 < 0 {
            let tile = self.list_tile(other);
            return (i64::from(tile.0), i64::from(tile.1));
        }
        let from = (from.0.unsigned_abs(), from.1.unsigned_abs());
        let near = crate::computer::targeting::nearest_footprint_tile(self, other, from);
        assert!(near.0 >= 0 && near.1 >= 0, "on the grid");
        near
    }

    /// Of the slots `tied`, the one the outward walk along the world's list
    /// (`crate::unit_list`) meets first: one step back, then one forward, from the unit, a side
    /// that runs out leaving the other to go on.
    fn first_met(&self, index: u32, tied: &[u32]) -> Option<u32> {
        if tied.len() <= 1 {
            return tied.first().copied();
        }
        let list = &*self.unit_list;
        if !list.is_linked(index) {
            return tied.first().copied();
        }
        let (mut back, mut on) = (list.previous(index), list.next(index));
        for _ in 0..list.len() {
            if back.is_none() && on.is_none() {
                break;
            }
            if let Some(at) = back {
                if tied.contains(&at) {
                    return Some(at);
                }
                back = list.previous(at);
            }
            if let Some(at) = on {
                if tied.contains(&at) {
                    return Some(at);
                }
                on = list.next(at);
            }
        }
        // A tie the walk never met is off the list (made this tick): the first found.
        assert!(tied.iter().all(|t| !list.is_linked(*t)), "a linked tie is met");
        tied.first().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 32-tile fixture whose fighter (1) and citizen (2) are land units (unit class 5), so
    /// complex units on the world's list.
    fn land_fixture() -> crate::world::tests::Fixture {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.classes[1].unit_class = 5;
        fixture.classes[2].unit_class = 6;
        fixture
    }

    /// The octant toward a neighbour in each of the eight directions follows the yaw
    /// convention (`FUN_0062f451`), and a unit on the threat's tile takes octant 1 (−x), as
    /// the original's arc tangent of the origin is π/2.
    #[test]
    fn octants_follow_the_yaw_convention() {
        let o = (10, 10);
        assert_eq!(octant_toward(o, (10, 11)), 4, "+y");
        assert_eq!(octant_toward(o, (9, 11)), 0, "-x+y");
        assert_eq!(octant_toward(o, (9, 10)), 1, "-x");
        assert_eq!(octant_toward(o, (9, 9)), 2, "-x-y");
        assert_eq!(octant_toward(o, (10, 9)), 3, "-y");
        assert_eq!(octant_toward(o, (11, 9)), 7, "+x-y");
        assert_eq!(octant_toward(o, (11, 10)), 6, "+x");
        assert_eq!(octant_toward(o, (11, 11)), 5, "+x+y");
        assert_eq!(octant_toward(o, o), 1, "UMArcTan2(0, 0) is π/2");
        for octant in 0..8 {
            let step = offset_in_octant(o, octant, 1);
            assert_eq!(octant_toward(o, step), octant, "the offset agrees with the octant");
        }
    }

    /// An animal (nature's, slot 0) with a hunter's gather goal on it finds the hunter as its
    /// nearest threat, runs from it with three draws (distance, spread, side), and lands on a
    /// location goal away from it, at its own place within the tile moved whole tiles
    /// (`EEMoveInDirection` 00632f73), height 0; two worlds from one seed agree draw for draw.
    #[test]
    fn a_hunted_animal_runs_from_the_hunter() {
        let run = || {
            let mut fixture = land_fixture();
            let mut world = fixture.world(7);
            let deer = world.spawn(0, 1, 16.25, 16.75, None).unwrap();
            let hunter = world.spawn(1, 2, 18.5, 16.5, None).unwrap();
            let at = world.index_of(hunter).unwrap();
            let target = Target::Gather {
                resource: Some(deer),
                storage: None,
                mode: crate::behavior::Mode::Resource,
            };
            world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
            let index = world.index_of(deer).unwrap();
            assert_eq!(world.nearest_threat(index), Some(at), "the hunter");
            let before = world.random_state();
            let mut drawn = crate::random::Random::with_state(before);
            for _ in 0..3 {
                drawn.generate();
            }
            let next = world.run_from_attacker(index);
            assert_eq!(world.random_state(), drawn.state(), "three draws");
            let goal = world.units()[crate::map::index(index)].goal;
            (next, goal, world.random_state())
        };
        let (next, goal, state) = run();
        assert_eq!(next, action::PREPARE_TO_MOVE);
        assert!(goal.player, "a run counts as the player's order (00623879)");
        let Target::Location { x, y, point, .. } = goal.target else { panic!("a location goal") };
        assert!(x <= 16, "away from a hunter on +x: {x}");
        let exact = Point::exact(f32::from(x) + 0.25, f32::from(y) + 0.75, 0.0);
        assert_eq!(point, exact, "the unit's place within its tile, not the centre");
        assert_eq!(run(), (next, goal, state), "deterministic");
    }

    /// An airplane at the map's edge runs off the map (0062c7ff lets a flier through before the
    /// tile is looked at): battle 9003 parted after tick 10,800, an airplane at (55.041447,
    /// 7.138893) hit by a missile tower at (54, 5) running to (65.041443, -2.861107) in NeoEE and
    /// to (45.041447, 17.138893) in the port, which passed the tile off the map over. Here the
    /// same place and lines of sight, over the seeds until one draws that octant (7, +x-y): the
    /// goal's point is NeoEE's as its dump prints it, and a helicopter with the same draws passes
    /// it over.
    #[test]
    fn an_airplane_runs_off_the_map() {
        let run = |unit_class: i32, seed: u32| {
            let mut fixture = crate::world::tests::Fixture::sized(56);
            fixture.classes[1].unit_class = unit_class;
            fixture.classes[1].line_of_sight = 7.0;
            fixture.classes[2].unit_class = 5;
            let mut world = fixture.world(seed);
            let plane = world.spawn(1, 1, 55.041_447, 7.138_893, None).unwrap();
            let tower = world.spawn(0, 2, 54.5, 5.5, None).unwrap();
            let (index, at) = (world.index_of(plane).unwrap(), world.index_of(tower).unwrap());
            let unit = world.unit_mut(index);
            (unit.x, unit.y) = (55.041_447, 7.138_893);
            world.unit_mut(at).goal = Goal {
                target: Target::Unit { id: plane, tile: (55, 7) },
                player: false,
                attempts: 0,
            };
            assert_eq!(world.flee_danger(index), action::PREPARE_TO_MOVE, "runs");
            let goal = world.units()[crate::map::index(index)].goal;
            let Target::Location { x, y, point, .. } = goal.target else { panic!("{goal:?}") };
            assert!(u32::from(x) < world.map().side() && u32::from(y) < world.map().side());
            point.at((x, y))
        };
        let airplane = *crate::flight::FLYING_UNIT_CLASSES
            .iter()
            .find(|c| crate::physics::airborne(**c) && crate::collision::layer(**c) & 4 == 0)
            .expect("an airplane's kind");
        let helicopter = *crate::flight::FLYING_UNIT_CLASSES
            .iter()
            .find(|c| crate::collision::layer(**c) & 4 != 0)
            .expect("a helicopter's kind");
        let off = |(x, y): (f32, f32)| {
            (f64::from(x) - 65.041_443).abs() < 1.0e-5 && (f64::from(y) + 2.861_107).abs() < 1.0e-5
        };
        // Spread over the generator's range, as its first draws from near seeds are alike.
        let mut seeds = (1..100u32).map(|n| n.wrapping_mul(0x9e37_79b1));
        let seed = seeds.find(|seed| off(run(airplane, *seed)));
        let seed =
            seed.unwrap_or_else(|| panic!("off the map, not {:?}", run(airplane, 0x9e37_79b1)));
        assert!(run(helicopter, seed).1 >= 0.0, "a helicopter stays on the map");
    }

    /// With no recorded attacker and nothing targeting it, a unit goes Idle without drawing.
    #[test]
    fn nothing_to_run_from_draws_nothing() {
        let mut fixture = land_fixture();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 10.5, 10.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let before = world.random_state();
        assert_eq!(world.run_from_attacker(index), action::IDLE);
        assert_eq!(world.flee_danger(index), action::IDLE);
        assert_eq!(world.random_state(), before, "no draws");
    }

    /// Two attackers at the same distance on either side: the one behind the unit on the
    /// x-sorted list is met first (one step back before one forward).
    #[test]
    fn ties_go_to_the_first_met_on_the_list() {
        let mut fixture = land_fixture();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 10.5, 10.5, None).unwrap();
        let ahead = world.spawn(1, 1, 12.5, 10.5, None).unwrap();
        let behind = world.spawn(1, 1, 8.5, 10.5, None).unwrap();
        for attacker in [ahead, behind] {
            let at = world.index_of(attacker).unwrap();
            let target = Target::Unit { id, tile: (10, 10) };
            world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
        }
        let index = world.index_of(id).unwrap();
        assert_eq!(world.nearest_threat(index), world.index_of(behind));
    }

    /// A patrol point on the list costs the outward walk a step: with one between the unit and
    /// the attacker behind it, the attacker ahead is met first, as 0x05000045 of the hunt's
    /// raids 2005 runs from the tiger its list's points put nearer (tick 4,369).
    #[test]
    fn a_patrol_point_puts_a_threat_one_step_farther() {
        let mut fixture = land_fixture();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 10.5, 10.5, None).unwrap();
        let ahead = world.spawn(1, 1, 12.5, 10.5, None).unwrap();
        let behind = world.spawn(1, 1, 8.5, 10.5, None).unwrap();
        for attacker in [ahead, behind] {
            let at = world.index_of(attacker).unwrap();
            let target = Target::Unit { id, tile: (10, 10) };
            world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
        }
        let index = world.index_of(id).unwrap();
        assert_eq!(world.nearest_threat(index), world.index_of(behind), "a step back first");
        let group = world.new_patrol_group(1).unwrap();
        assert!(world.add_patrol_point(group, (9, 30), (1, None)));
        assert_eq!(world.nearest_threat(index), world.index_of(ahead), "the point is a step");
    }

    /// An attacker that has died threatens nobody, though its body still lies on the list and
    /// the port still holds its goal (`EEComplexUnit::Kill` 005ed43f clears `+0x1f0`): the unit
    /// goes Idle with no draw, as NeoEE's 0x0500001f does in tick 3131 of the hunt's game 10004.
    #[test]
    fn a_dead_attacker_is_no_threat() {
        let mut fixture = land_fixture();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 10.5, 10.5, None).unwrap();
        let attacker = world.spawn(1, 1, 12.5, 10.5, None).unwrap();
        let (index, at) = (world.index_of(id).unwrap(), world.index_of(attacker).unwrap());
        let target = Target::Unit { id, tile: (10, 10) };
        world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
        assert_eq!(world.nearest_threat(index), Some(at), "alive, it threatens");
        let body = world.unit_mut(at);
        (body.alive, body.hit_points, body.corpse) = (false, 0, 1000);
        assert!(world.listed(&world.units()[crate::map::index(at)]), "its body lies there");
        assert_eq!(world.nearest_threat(index), None, "dead, it does not");
        let before = world.random_state();
        assert_eq!(world.flee_danger(index), action::IDLE);
        assert_eq!(world.random_state(), before, "no draws");
    }

    /// An attacker an upgrade rebuilt in the tick threatens nobody until the tick's end: the walk
    /// of the world's list (0062fe01) finds only the old one, dead and with no goal, as in NeoEE
    /// (game 5098 of the mixed hunts, tick 10,145, whose towers an epoch replaced).
    #[test]
    fn an_attacker_rebuilt_this_tick_is_no_threat() {
        let mut fixture = land_fixture();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 10.5, 10.5, None).unwrap();
        let attacker = world.spawn(1, 1, 12.5, 10.5, None).unwrap();
        let (index, at) = (world.index_of(id).unwrap(), world.index_of(attacker).unwrap());
        let target = Target::Unit { id, tile: (10, 10) };
        world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
        assert_eq!(world.nearest_threat(index), Some(at), "on the list, it threatens");
        world.added.ticking = true;
        world.rebuild_as_new(at, 1, 1);
        assert!(world.units()[crate::map::index(at)].goal.is_some(), "the copy has the goal");
        assert_eq!(world.nearest_threat(index), None, "on no list yet");
        world.place_queued_units();
        world.added.ticking = false;
        assert_eq!(world.nearest_threat(index), Some(at), "placed, it threatens again");
    }

    /// Four turns either way is the opposite octant, eight is a full turn, and a turn ahead
    /// undone by one back returns (`EETurnDirection`).
    #[test]
    fn turns_go_round_the_ring() {
        for octant in 0..8u8 {
            let ahead = turn_octant(octant, 4, false);
            assert_eq!(ahead, turn_octant(octant, 4, true), "half a turn either way");
            let opposite = offset_in_octant((0, 0), ahead, 1);
            let own = offset_in_octant((0, 0), octant, 1);
            assert_eq!((opposite.0 + own.0, opposite.1 + own.1), (0, 0), "opposite");
            assert_eq!(turn_octant(octant, 8, false), octant, "a full turn");
            assert_eq!(turn_octant(turn_octant(octant, 1, false), 1, true), octant);
        }
    }
}

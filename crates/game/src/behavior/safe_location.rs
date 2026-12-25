//! FindSafeLocation (11001, class slot 49, `EEUnitClass::FindSafeLocation_00620207`): a
//! computer player's priest, its conversion done, walks to a point away from the enemies around
//! it; a person's priest does nothing here and the script moves on (`notes/actions.md` 8).
//!
//! **The search** (`FindSafeLocation_00630466`, read from the disassembly):
//!
//! 1. The threats (`FUN_0063133a`): the units `FindUnitsInCircle_00635f39` lists within the
//!    priest's line of sight (`class+0xa4`) of its position, with hit points (`+0x3c` above 0),
//!    another player's, and one the priest's player is at war with (`player+0x9e4`). None, no
//!    point.
//! 2. Two or more are sorted by their bearing from the priest (`FUN_0062d5a4`: `UMArcTan2` of
//!    the tile differences, `-(dx)` and `dy`, left on the stack) with the library's `std::sort`
//!    (`0063a355`), whose comparison stores the left bearing and keeps the right one
//!    (`FUN_0063ba38`, `FUN_0063b79d`). The widest gap between neighbours is found from the
//!    first pair on, the last-to-first gap never measured; each bearing and gap is stored. The
//!    bearing to run along is the gap's half plus its first bearing. One threat alone gives the
//!    bearing opposite it, `-bearing`.
//! 3. The point is the midpoint of the gap's two threats (`GE3DLine::GetPointAt(0.5)` from the
//!    first toward the second), pushed along the bearing (`(-sin, cos)`, the sine taken as
//!    `UMCos(π/2 - bearing)`) by `sqrt((r + 1)² - |d|²)`, with `r` the sight rounded and `d`
//!    the second threat less the first; not pushed when `|d|²` already reaches `(r + 1)²`. The
//!    root is of a double (`msvcrt` `sqrt`); the x offset is stored before it is added, the y
//!    offset is not. A point on the map (`MapGetTile_004039ac`) is it.
//! 4. Otherwise (one threat, two at one place, or a point off the map) the priest's tile is
//!    moved directly away from the first threat in the list (its octant, `FUN_0045049e`, turned
//!    four steps by `EETurnDirection`) by half its sight rounded (1 for a class with none)
//!    (`EEMoveInDirection` 00632f73), and that tile is it if it is on the map.
//!
//! Neither path asks whether the priest can stand there: PrepareToMove's path finds what it can.
//!
//! The entry, on a point: StopMoving (`005e9770`), a new location goal at the point, height 0,
//! not a player's (`EEUGLocation` 00614ce6, pushed by `PushUnitGoal_005f05bd`), and
//! PrepareToMove (8000) entered.

use super::{Goal, Point, Target, action};
use crate::scalar::X87;
use crate::world::World;

/// The original's π/2 (`DAT_00825984`), `UMCos(π/2 - a)` being its sine.
const HALF_PI: f32 = f32::from_bits(0x3fc9_0fdb);
/// The original's π (`DAT_00828020`) and -π (`DAT_0082ace0`), which bound a bearing.
const PI: f32 = f32::from_bits(0x4049_0fdb);
/// The threats one search compares; the circle's own bound.
const THREATS_MAX: usize = crate::regions::FOUND_MAX;

const _: () = assert!(HALF_PI > 1.570 && HALF_PI < 1.571, "π/2");
const _: () = assert!(PI == core::f32::consts::PI, "π");

/// The floor of `value` as the original takes it (`fistp` to nearest, then one less when the
/// integer is above the value).
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "map scale")]
fn floor(value: f32) -> i32 {
    assert!(value.is_finite() && value.abs() < 1.0e7, "a coordinate");
    let rounded = X87::load(value).round();
    let floored = if rounded as f32 > value { rounded - 1 } else { rounded };
    assert!(floored as f32 <= value && value < (floored + 1) as f32);
    floored
}

impl World<'_> {
    /// FindSafeLocation's entry (`00620207`): only for a computer player's unit, and only when
    /// the search finds a point, a walk there; `None` leaves the unit in the action.
    pub(super) fn find_safe_location(&mut self, index: u32) -> Option<u16> {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive && !unit.held, "a unit on the map searches");
        self.computer_state.players[usize::from(unit.owner)].as_ref()?;
        let (x, y) = self.safe_location(index)?;
        self.stop(index);
        let tile = (floor(x), floor(y));
        let target = Target::Location {
            x: u16::try_from(tile.0).expect("a tile of the map"),
            y: u16::try_from(tile.1).expect("a tile of the map"),
            point: Point::exact(x, y, 0.0),
            facing: super::Facing::NONE,
        };
        self.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
        assert_eq!(self.units()[crate::map::index(index)].goal.target, target);
        assert_eq!(self.units()[crate::map::index(index)].waypoint_count, 0, "stopped");
        Some(action::PREPARE_TO_MOVE)
    }

    /// The threats around unit `index` (`FUN_0063133a`), in the circle search's order, written
    /// to `found`; returns how many.
    fn safe_location_threats(&self, index: u32, found: &mut [u32; THREATS_MAX]) -> usize {
        let unit = self.units()[crate::map::index(index)];
        let sight = self.class_of(&unit).line_of_sight;
        let count = self.units_in_circle((unit.x, unit.y), sight.max(0.0), found);
        let mut kept = 0usize;
        for at in 0..count {
            let other = self.units()[crate::map::index(found[at])];
            let threat = other.hit_points > 0
                && other.owner != unit.owner
                && self.at_war(unit.owner, other.owner);
            if threat {
                found[kept] = found[at];
                kept += 1;
            }
        }
        assert!(kept <= count, "a filter");
        assert!(found[..kept].iter().all(|t| *t != index), "the priest is its own player's");
        kept
    }

    /// The bearing from unit `index` to unit `other` by their tiles (`FUN_0062d5a4`), on the
    /// stack: `UMArcTan2(-(dx), dy)` kept within the original's ±π.
    #[allow(clippy::cast_precision_loss, reason = "tile differences under 2^24")]
    fn bearing(&self, index: u32, other: u32) -> X87 {
        let from = crate::original::tile_of(self, &self.units()[crate::map::index(index)], true);
        let to = crate::original::tile_of(self, &self.units()[crate::map::index(other)], true);
        let dx = (X87::load_double(f64::from(to.0)) - X87::load_double(f64::from(from.0))).store();
        let dy = (X87::load_double(f64::from(to.1)) - X87::load_double(f64::from(from.1))).store();
        let mut angle = rts_engine::trig::arc_tan2(-dx, dy);
        if angle > PI {
            angle = angle - PI;
        }
        if angle < -PI {
            angle = angle + PI;
        }
        assert!(angle.double().is_finite(), "a bearing");
        assert!(angle.double().abs() <= 4.0, "within about a half turn");
        angle
    }

    /// The safe point for unit `index` (`FindSafeLocation_00630466`, the module's notes).
    pub(crate) fn safe_location(&self, index: u32) -> Option<(f32, f32)> {
        let mut threats = [0u32; THREATS_MAX];
        let count = self.safe_location_threats(index, &mut threats);
        if count == 0 {
            return None;
        }
        let threats = &mut threats[..count];
        if count >= 2 {
            let less = |a: &u32, b: &u32| self.bearing(index, *b) > self.bearing(index, *a).store();
            // Two threats on one bearing can each stand before the other, the stored bearing
            // rounded and the kept one not: no strict order, so the sort claims none.
            crate::stl_sort::sort_any_order(threats, &less);
        }
        let (bearing, first) = self.widest_gap(index, threats);
        if let Some(point) = self.point_in_gap(index, threats, bearing, first) {
            return Some(point);
        }
        self.point_away(index, threats[0])
    }

    /// The bearing to run along and the gap's first threat in the sorted `threats`.
    fn widest_gap(&self, index: u32, threats: &[u32]) -> (f32, usize) {
        if threats.len() == 1 {
            return ((-self.bearing(index, threats[0])).store(), 0);
        }
        let mut base = self.bearing(index, threats[0]).store();
        let mut gap = (self.bearing(index, threats[1]) - base).store();
        let mut first = 0usize;
        for at in 1..threats.len() - 1 {
            let left = self.bearing(index, threats[at]).store();
            let width = self.bearing(index, threats[at + 1]) - left;
            if width > gap {
                (gap, base, first) = (width.store(), left, at);
            }
        }
        let bearing = (X87::load(gap) * 0.5f32 + base).store();
        assert!(first + 1 < threats.len(), "the gap's second threat follows");
        assert!(bearing.is_finite(), "a bearing");
        (bearing, first)
    }

    /// The point between the gap's two threats pushed out along `bearing`, if they stand apart
    /// and it lies on the map.
    fn point_in_gap(
        &self,
        index: u32,
        threats: &[u32],
        bearing: f32,
        first: usize,
    ) -> Option<(f32, f32)> {
        let unit = self.units()[crate::map::index(index)];
        let sight = crate::scalar::round_ties_even(self.class_of(&unit).line_of_sight);
        let minus_sine = -rts_engine::trig::cos((X87::load(HALF_PI) - bearing).store());
        let cosine = rts_engine::trig::cos(bearing);
        let a = self.units()[crate::map::index(threats[first])];
        let b = self.units()[crate::map::index(threats[(first + 1) % threats.len()])];
        if a.id == b.id {
            return None;
        }
        let d = [(X87::load(b.x) - a.x).store(), (X87::load(b.y) - a.y).store(), 0.0];
        if d[0] == 0.0 && d[1] == 0.0 {
            return None;
        }
        let line = crate::physical::Line { start: [a.x, a.y, a.z], direction: d };
        let middle = line.point_at(0.5);
        let squared = X87::load(d[0]) * d[0] + X87::load(d[1]) * d[1] + X87::load(d[2]) * d[2];
        let reach = i64::from(sight) + 1;
        #[allow(clippy::cast_precision_loss, reason = "a square of a sight, exact")]
        let reach = X87::load_double((reach * reach) as f64);
        let point = if squared >= reach {
            (middle[0], middle[1])
        } else {
            let out = (reach - squared).sqrt();
            let x = (X87::load(middle[0]) + (X87::load(minus_sine) * out).store()).store();
            let y = (X87::load(middle[1]) + X87::load(cosine) * out).store();
            (x, y)
        };
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        assert!(sight >= 0, "a sight");
        self.on_map((floor(point.0), floor(point.1))).then_some(point)
    }

    /// The priest's tile moved straight away from `threat` by half its sight.
    #[allow(clippy::cast_precision_loss, reason = "tiles under 2^24")]
    fn point_away(&self, index: u32, threat: u32) -> Option<(f32, f32)> {
        let unit = self.units()[crate::map::index(index)];
        let from = crate::original::tile_of(self, &unit, true);
        let toward = crate::original::tile_of(self, &self.units()[crate::map::index(threat)], true);
        let octant = super::flee::turn_octant(super::flee::octant_toward(from, toward), 4, true);
        let sight = self.class_of(&unit).line_of_sight;
        let distance = if sight > 0.0 { (X87::load(sight) * 0.5f32).store() } else { 1.0 };
        let distance = crate::scalar::round_ties_even(distance);
        let tile = super::flee::offset_in_octant(from, octant, distance);
        let point = (tile.0 as f32, tile.1 as f32);
        assert!(octant < 8, "an octant");
        assert!(distance >= 0, "a distance");
        self.on_map((floor(point.0), floor(point.1))).then_some(point)
    }

    /// Whether tile `(x, y)` is a tile of the map (`MapGetTile_004039ac` not null: on the grid
    /// and inside the map's diamond).
    fn on_map(&self, (x, y): (i32, i32)) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return false };
        let on = self.map().tile(x, y).is_some();
        assert!(!on || x < self.map().side(), "on the grid");
        assert!(!on || y < self.map().side(), "on the grid");
        on
    }
}

#[cfg(test)]
mod tests {
    use super::super::priests::priest;
    use super::*;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// Runs `body` on a 32-tile map with a priest (class 1, sight 6) of player 1 at `(x, y)`,
    /// player 1 at war with player 2, and player 1 a computer player when `computer`.
    fn with_priest(computer: bool, (x, y): (f32, f32), body: impl FnOnce(&mut World<'_>, u32)) {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        fixture.classes[1].line_of_sight = 6.0;
        let mut world = fixture.world(16);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let priest = world.spawn(1, 1, x, y, None).unwrap();
        if computer {
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Hard);
            world.computer_state.players[1] = Some(computers.computer(&world, 1));
        }
        let index = world.index_of(priest).unwrap();
        body(&mut world, index);
    }

    /// Two enemies, three tiles east and three north of the priest: their bearings sort as
    /// -π/2 then 0, the measured gap between them is π/2 (the wider one round the back is
    /// never measured), and the run bisects it, toward the north-east: the point is their
    /// midpoint (16, 16) pushed √(49 − 18) along (sin π/4, cos π/4), each axis by about 3.94.
    #[test]
    fn the_point_bisects_the_gap_between_two_threats() {
        with_priest(true, (14.5, 14.5), |world, index| {
            world.spawn(2, 1, 17.5, 14.5, None).unwrap();
            world.spawn(2, 1, 14.5, 17.5, None).unwrap();
            let (x, y) = world.safe_location(index).expect("a point");
            assert!((x - 19.937).abs() < 0.01 && (y - 19.937).abs() < 0.01, "{x} {y}");
            // The x offset is stored before it is added, the y offset is not: the two may
            // differ in their last bits, never by more.
            assert!((x - y).abs() < 1.0e-5);
        });
    }

    /// One enemy three tiles east: no gap, so the priest's tile moves straight away from it,
    /// west, by half its sight (3 tiles), to the tile's corner.
    #[test]
    fn one_threat_sends_the_priest_straight_away() {
        with_priest(true, (20.5, 20.5), |world, index| {
            world.spawn(2, 1, 23.5, 20.5, None).unwrap();
            assert_eq!(world.safe_location(index), Some((17.0, 20.0)));
        });
    }

    /// Enemies west and south of a priest near the map diamond's lower edge: the gap's point
    /// (about (4.97, 4.97)) lies off the map, so the priest runs from the first threat in
    /// bearing order, the western one (π/2 before π), east to tile (13, 10).
    #[test]
    fn a_point_off_the_map_falls_back_to_running_away() {
        with_priest(true, (10.5, 10.5), |world, index| {
            world.spawn(2, 1, 8.5, 10.5, None).unwrap();
            world.spawn(2, 1, 10.5, 8.5, None).unwrap();
            assert!(world.map().tile(4, 4).is_none(), "outside the diamond");
            assert_eq!(world.safe_location(index), Some((13.0, 10.0)));
        });
    }

    /// Threats on one bearing, as when two stand on one tile: the left bearing is stored and
    /// the right one kept, so where the store rounds down each stands before the other. The
    /// search goes on as the original's does, whatever order that leaves. Every tile within the
    /// sight holds two threats in turn, and some bearing rounds down.
    #[test]
    fn two_threats_on_one_bearing_still_give_a_point() {
        let mut both_ways = 0u32;
        for (dx, dy) in (-4i8..=4).flat_map(|x| (-4i8..=4).map(move |y| (x, y))) {
            if (dx, dy) == (0, 0) {
                continue;
            }
            with_priest(true, (16.5, 16.5), |world, index| {
                let at = (16.5 + f32::from(dx), 16.5 + f32::from(dy));
                let first = world.spawn(2, 1, at.0 - 0.25, at.1, None).unwrap();
                world.spawn(2, 1, at.0 + 0.25, at.1, None).unwrap();
                let first = world.index_of(first).unwrap();
                let bearing = world.bearing(index, first);
                both_ways += u32::from(bearing > bearing.store());
                assert!(world.safe_location(index).is_some(), "threats at ({dx}, {dy})");
            });
        }
        assert!(both_ways > 0, "a bearing that rounds down");
    }

    /// Only enemies count: an ally's unit, a unit at peace, a dead one or one beyond sight
    /// gives no point.
    #[test]
    fn no_threat_no_point() {
        with_priest(true, (20.5, 20.5), |world, index| {
            world.spawn(1, 1, 22.5, 20.5, None).unwrap();
            world.spawn(2, 1, 27.5, 20.5, None).unwrap();
            assert_eq!(world.safe_location(index), None);
            let dead = world.spawn(2, 1, 21.5, 21.5, None).unwrap();
            let at = world.index_of(dead).unwrap();
            world.unit_mut(at).hit_points = 0;
            assert_eq!(world.safe_location(index), None);
        });
    }

    /// The entry: a computer player's priest stops, takes a location goal at the exact point,
    /// not a player's, and prepares to move; a person's priest stays in FindSafeLocation with
    /// its goal untouched.
    #[test]
    fn only_a_computer_players_priest_walks_to_the_point() {
        for computer in [false, true] {
            with_priest(computer, (20.5, 20.5), |world, index| {
                world.spawn(2, 1, 23.5, 20.5, None).unwrap();
                world.enter(index, priest::FIND_SAFE_LOCATION);
                let unit = world.units()[crate::map::index(index)];
                if computer {
                    let point = Point::exact(17.0, 20.0, 0.0);
                    let target = Target::Location {
                        x: 17,
                        y: 20,
                        point,
                        facing: super::super::Facing::NONE,
                    };
                    assert_eq!((unit.goal.target, unit.goal.player), (target, false));
                    // PrepareToMove's entry has counted its first path attempt.
                    assert_eq!(unit.action, action::PREPARE_TO_MOVE);
                } else {
                    assert_eq!(unit.action, priest::FIND_SAFE_LOCATION);
                    assert_eq!(unit.goal, Goal::default());
                }
            });
        }
    }

    /// One threat in each of the eight directions, three tiles away (the diagonals within
    /// sight): the priest's tile moves straight away from it, three tiles along the opposite
    /// octant (half the sight, `FUN_0045049e` turned four steps, `OffsetTileInDirection`).
    #[test]
    fn a_lone_threat_in_any_direction_sends_the_priest_the_opposite_way() {
        for (dx, dy) in [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)] {
            with_priest(true, (20.5, 20.5), |world, index| {
                let at = (20.5 + 3.0 * dx as f32, 20.5 + 3.0 * dy as f32);
                world.spawn(2, 1, at.0, at.1, None).unwrap();
                let expected = (20.0 - 3.0 * dx as f32, 20.0 - 3.0 * dy as f32);
                assert_eq!(world.safe_location(index), Some(expected), "threat at ({dx}, {dy})");
            });
        }
    }

    /// Whatever the threats and wherever they stand, the point the search returns, if any,
    /// is finite and on the map, and the same world gives the same point again. Seeded
    /// priests and one to five threats, on a 32-tile map's diamond and off it.
    #[test]
    fn a_point_is_none_or_a_tile_of_the_map() {
        let mut rng = crate::seeded::Seeded::new(0x5afe);
        let (mut found, mut none) = (0u32, 0u32);
        for _ in 0..60 {
            let spot = (rng.float(13.0, 19.0) + 0.5, rng.float(13.0, 19.0) + 0.5);
            let threats: [(f32, f32); 5] = core::array::from_fn(|_| {
                (spot.0 + rng.float(-5.0, 5.0), spot.1 + rng.float(-5.0, 5.0))
            });
            let count = 1 + rng.below(5) as usize;
            with_priest(true, spot, |world, index| {
                for at in &threats[..count] {
                    world.spawn(2, 1, at.0, at.1, None).ok();
                }
                let point = world.safe_location(index);
                assert_eq!(world.safe_location(index), point, "the same twice");
                match point {
                    Some((x, y)) => {
                        assert!(x.is_finite() && y.is_finite());
                        assert!(world.on_map((floor(x), floor(y))), "({x}, {y}) is on the map");
                        found += 1;
                    }
                    None => none += 1,
                }
            });
        }
        assert!(found > 5 && none > 0 || found > 20, "found {found}, none {none}");
    }
}

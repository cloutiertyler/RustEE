//! Where a new ship comes out of its building (`FindExitPointAroundFootprint_0062d91e`, read
//! from the disassembly at 0062d91e..0062e1ce; `UpdateProduction_00624df8` calls it for a class
//! whose movement bits `class+0x5d4` have bit 2) **[sure unless marked]**.
//!
//! The ship goes round the building's footprint at a radius from its size and takes the first
//! angle whose point lies in the building's water body, whose way out crosses only that body and
//! no shore, and where no ship and no other Dock stands.
//!
//! - **The circle.** The centre is the footprint's (`OffsetPointByFootprint_005ec443`: its
//!   corner plus half its side, 0.5 for one tile). With `h` half the ship's outer collision
//!   sphere (`class+0x470`), the radius is `r = h·0.5 + max(h, 1.5) + 0.5` and the half step
//!   `s = max(h, 1)/r·0.5`, both on the stack and stored. The first angle is the building's last
//!   exit angle (`+0x224`, 0 from `EEComplexUnit::Reset` 005ecd26) plus `s`; with a rally point
//!   (`param_4`), the angle to it from the building's place instead (`UMArcTan2` of the stored
//!   differences). Five passes, each from the angle to `start + 2π` (fixed at the first) by
//!   `2s`, the next pass from the last angle plus 0.0174 less 2π.
//! - **An angle** `a`: the point `(cos a·r + cx, sin a·r + cy)`, `sin a` being `UMCos(π/2 − a)`,
//!   each stored. It passes when its tile's water group (`FUN_00425f9f` with 1) is the
//!   building's (`GetFootprintAreaBodyId_005ecb38`, not 0); the tiles from the centre's to the
//!   far point at `r + h`, rounded to the nearest (`RasterizeTileLine_0063379d` with its ends,
//!   thin), less the footprint's (`FUN_006395cd`), lie in one water group
//!   (`PointsShareOneAreaBody_0042566f`, leading tiles of none passed over) and none is on the
//!   continent manager's shore list (`EEAIContinentManager::HasShoreTile` 00425601); and no
//!   blocker is listed on the tiles round it. The list holds the water beside the land and, for
//!   a water body, the land beside that water (`FUN_00422fa3`), so a ship never comes out onto
//!   shallows beside the land nor across a beach.
//! - **The blockers**: the units listed (`notes/world.md` 3.3.1) on the fan of `round(3·o)`
//!   rays from the centre over `a ± s` out to `r + 2.5` (`EEGetUnitsInFan` 00636125: each ray's
//!   tiles with their ends and corners, a ray skipped when its end shares a row or a column with
//!   the last one drawn), on the point's tile (`EEGetUnitsOnTile` 00636417), and on the line
//!   through the point along the radius, half the ship's inner collision sphere plus one
//!   (`class+0x474`) each way, its ends and corners (`SetOrientationYPR(a − π/2, 0, 0)`, the
//!   transformation's `(0, 1, 0)` normalized and scaled, `GE3DLine::GetPointAt(±0.5)`). A
//!   blocker is a living ship (bit 2) whose class has neither `+0x5fb` nor family 18, or any
//!   unit of object 0x41 or 0x24 (the Docks) other than the building itself.
//! - **The result.** The angle is brought under 2π by whole turns; the building keeps the angle
//!   plus `s` when found, plus `s` and 0.0174 when not, as its next start. When found, the ship
//!   stands at the point facing `a − π/2` (the transformation's `ConvertToOrientation`, which
//!   `UpdateProduction_00624df8` sets on the new unit with `SetOrientationYPR(yaw, 0, 0)`).
//!
//! A rally goal's point is `World::rally_point`'s, as for land units.

use crate::scalar::{HALF_PI, X87, cos, sin};
use crate::units::Unit;
use crate::world::World;
use rts_engine::tile_line::{tile_line, tiles_max};
use rts_engine::transformation::{IDENTITY, apply_vector, normalize_vector, set_orientation_ypr};

/// A whole turn (`DAT_00828018`, `0x40c90fdb`).
const TURN: f32 = core::f32::consts::TAU;
/// The passes round the building (`DAT_00833ad0`).
const PASSES: f32 = 5.0;
/// The nudge between passes (`DAT_00833acc`).
const NUDGE: f32 = f32::from_bits(0x3c8e_8a72);
/// The smallest radius term (`DAT_00827584`).
const RADIUS_FLOOR: f32 = 1.5;
/// How much farther than the point the fan reaches (`DAT_00833ad4`).
const FAN_REACH: f32 = 2.5;
/// Rays in the fan for each tile of the outer collision sphere (`DAT_00825ac4`).
const RAYS_PER_TILE: f32 = 3.0;
/// The Navy Yard (object 0x41) and the Dock (object 0x24), which block a ship's way out.
const NAVY_YARD: u16 = 0x41;
const DOCK: u16 = 0x24;
/// The family whose ships never block (`class+0x4c4` 0x12).
const UNBLOCKING_FAMILY: i32 = 0x12;
/// The longest line the search draws, in tiles along its major axis: the fan's reach and the
/// far point stay well inside it for any class the data holds.
const LINE_LENGTH_MAX: u32 = 60;
/// Room for one line's tiles.
const LINE_TILES_MAX: usize = 2 * LINE_LENGTH_MAX as usize + 2;
/// The side of the window round the centre in which tiles are tested once each.
const WINDOW: i32 = 128;

const _: () = assert!(NUDGE.to_bits() == 0.0174f32.to_bits());
const _: () = assert!(tiles_max(LINE_LENGTH_MAX) as usize == LINE_TILES_MAX);
const _: () = assert!(WINDOW as u32 > 2 * LINE_LENGTH_MAX);

/// What a ship's exit search needs of its building and its class.
#[derive(Clone, Copy, Debug)]
struct Circle {
    /// The footprint's centre.
    center: (f32, f32),
    /// Its tile, the floor of the centre.
    center_tile: (i32, i32),
    /// The footprint's corner and side.
    footprint: ((i32, i32), i32),
    /// The building's water group (`GetFootprintAreaBodyId_005ecb38`).
    body: u16,
    /// Half the outer collision sphere, `h`.
    half: f32,
    /// The point's distance from the centre, `r`.
    radius: f32,
    /// Half the angle between two tries, `s`.
    step: f32,
    /// The ship's outer and inner collision spheres.
    outer: f32,
    inner: f32,
}

/// The tiles already tested in one try, by their place in the window round the centre.
struct Tested {
    words: [u128; WINDOW as usize],
    origin: (i32, i32),
}

impl Tested {
    fn new(center: (i32, i32)) -> Tested {
        let origin = (center.0 - WINDOW / 2, center.1 - WINDOW / 2);
        assert!(origin.0 < center.0 && origin.1 < center.1, "the centre inside");
        Tested { words: [0; WINDOW as usize], origin }
    }

    /// Marks `tile`, true when it was not marked before (or lies outside the window).
    fn first(&mut self, tile: (i32, i32)) -> bool {
        let (x, y) = (tile.0 - self.origin.0, tile.1 - self.origin.1);
        if !(0..WINDOW).contains(&x) || !(0..WINDOW).contains(&y) {
            return true;
        }
        let word = &mut self.words[usize::try_from(y).expect("inside")];
        let bit = 1u128 << x;
        let first = *word & bit == 0;
        *word |= bit;
        assert!(*word & bit != 0, "marked");
        first
    }
}

impl World<'_> {
    /// Where unit `index`, a building, lets out a new ship of `class` (`FindExitPointAroundFootprint_0062d91e`):
    /// the point it stands on and the yaw it faces, `None` when no angle passes. The building's
    /// next start angle is kept either way.
    pub(crate) fn ship_exit(&mut self, index: u32, class: u16) -> Option<((f32, f32), f32)> {
        let building = self.units()[crate::map::index(index)];
        assert!(!building.deleted, "a listed building, or its body");
        let family = self.kind(building.owner, class).family;
        let toward = self.exit_toward(&building, family);
        let exit = self.exit_round(index, class, toward);
        assert!(exit.is_none_or(|(point, _)| point.0.is_finite()), "a point on the map");
        exit
    }

    /// [`World::ship_exit`]'s search with the first angle `toward` a rally's point, or from the
    /// building's kept angle without one (`param_4` 0).
    pub(crate) fn exit_round(
        &mut self,
        index: u32,
        class: u16,
        toward: Option<(f32, f32)>,
    ) -> Option<((f32, f32), f32)> {
        let building = self.units()[crate::map::index(index)];
        assert!(!building.deleted, "a listed building, or its body");
        let kind = self.kind(building.owner, class);
        assert!(crate::collision::on_water(kind.unit_class), "a ship's class");
        let circle =
            self.exit_circle(&building, kind.outer_collision_sphere, kind.inner_collision_sphere);
        let mut angle = match toward {
            Some((x, y)) => {
                let (dx, dy) = (x - building.x, y - building.y);
                rts_engine::trig::arc_tan2(dy, dx).store()
            }
            None => (X87::load(building.exit_angle) + circle.step).store(),
        };
        let end = (X87::load(angle) + TURN).store();
        let mut found = None;
        let mut pass = 0u16;
        'passes: while f32::from(pass) < PASSES {
            // At most a turn of tries a pass: `2s` is at least `1/r`, and `r` is bounded by the
            // class's sphere, so the count is finite; bound it all the same.
            for _ in 0..1_000_000u32 {
                if angle >= end {
                    break;
                }
                if let Some(point) = self.exit_try(&building, &circle, angle) {
                    found = Some(point);
                    break 'passes;
                }
                angle = (X87::load(circle.step) + circle.step + angle).store();
            }
            angle = (X87::load(NUDGE) + angle - TURN).store();
            pass += 1;
        }
        // Whole turns off, the comparison of the unrounded difference (`fst`, then `fcomp`).
        let mut above = angle > TURN;
        while above {
            let less = X87::load(angle) - TURN;
            angle = less.store();
            above = less > TURN;
        }
        let kept =
            if found.is_some() { X87::load(circle.step) } else { X87::load(NUDGE) + circle.step };
        self.unit_mut(index).exit_angle = (kept + angle).store();
        let point = found?;
        let mut rows = IDENTITY;
        set_orientation_ypr(&mut rows, (X87::load(angle) - HALF_PI).store(), 0.0, 0.0);
        let yaw = rts_engine::trig::arc_tan2(rows[4], rows[0]).store();
        assert!(angle <= TURN, "within a turn");
        assert!(yaw.is_finite(), "a facing");
        Some((point, yaw))
    }

    /// The circle a ship of these collision spheres goes round `building` on.
    fn exit_circle(&self, building: &Unit, outer: f32, inner: f32) -> Circle {
        let (corner, size) = self.footprint(building);
        #[allow(clippy::cast_precision_loss, reason = "a footprint of at most 16 tiles")]
        let offset = if size < 2 { 0.5 } else { size as f32 * 0.5 };
        #[allow(clippy::cast_precision_loss, reason = "tiles of a map under 512")]
        let center = (corner.0 as f32 + offset, corner.1 as f32 + offset);
        let half = (X87::load(outer) * 0.5).store();
        let least = if half > 1.0 { half } else { 1.0 };
        let term = if half > RADIUS_FLOOR { half } else { RADIUS_FLOOR };
        let radius = (X87::load(half) * 0.5 + term + 0.5).store();
        let step = (X87::load(least) / radius * 0.5).store();
        let center_tile = (floor(center.0), floor(center.1));
        let body = self.unit_water_group(building);
        assert!(radius >= 2.0 && step > 0.0, "a circle round the footprint");
        assert!(center_tile.0 >= corner.0 && center_tile.1 >= corner.1, "inside the footprint");
        Circle {
            center,
            center_tile,
            footprint: (corner, size),
            body,
            half,
            radius,
            step,
            outer,
            inner,
        }
    }

    /// One angle of the search: the point the ship would stand on, when it passes.
    fn exit_try(&self, building: &Unit, circle: &Circle, angle: f32) -> Option<(f32, f32)> {
        let (c, s) = (cos(angle), sin(angle));
        let (cx, cy) = circle.center;
        let point = (
            (X87::load(c) * circle.radius + cx).store(),
            (X87::load(s) * circle.radius + cy).store(),
        );
        // The far point: the sum kept on the stack for x, its stored copy for y.
        let far_sum = X87::load(circle.radius) + circle.half;
        let far_x = (far_sum * c + cx).store();
        let far_y = (X87::load(far_sum.store()) * s + cy).store();
        let far = (crate::scalar::round_ties_even(far_x), crate::scalar::round_ties_even(far_y));
        let tile = (floor(point.0), floor(point.1));
        if self.body_at(tile, true) != circle.body || circle.body == 0 {
            return None;
        }
        if !self.exit_line_clear(circle, far) {
            return None;
        }
        let blocked = self.exit_blocked(building, circle, angle, point);
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        (!blocked).then_some(point)
    }

    /// Whether the way out from the centre's tile to `far`, less the footprint's tiles, lies in
    /// one water group and touches no shore (`PointsShareOneAreaBody_0042566f`, then not
    /// `EEAIContinentManager::HasShoreTile`).
    fn exit_line_clear(&self, circle: &Circle, far: (i32, i32)) -> bool {
        let mut tiles = [(0i32, 0i32); LINE_TILES_MAX];
        let count = line(circle.center_tile, far, true, &mut tiles);
        let ((fx, fy), size) = circle.footprint;
        let outside =
            |t: &&(i32, i32)| !((fx..fx + size).contains(&t.0) && (fy..fy + size).contains(&t.1));
        let mut group = 0u16;
        for tile in tiles[..count].iter().filter(outside) {
            let body = self.body_at(*tile, true);
            if group == 0 {
                group = body;
            }
            if body != group {
                return false;
            }
        }
        let shore = tiles[..count].iter().filter(outside).any(|t| self.on_either_shore(*t));
        assert!(count >= 1, "the line's ends at least");
        assert!(size >= 1, "a footprint");
        !shore
    }

    /// Whether a blocker is listed on the tiles round the point at `angle`: the fan, the point's
    /// tile and the line along the radius through it.
    fn exit_blocked(
        &self,
        building: &Unit,
        circle: &Circle,
        angle: f32,
        point: (f32, f32),
    ) -> bool {
        let mut tested = Tested::new(circle.center_tile);
        let mut blocked = false;
        let mut test = |world: &World<'_>, tile: (i32, i32)| {
            if !blocked && tested.first(tile) {
                blocked = world.exit_blocker_on(building, tile);
            }
        };
        // `EEGetUnitsInFan`: the reach, the angles and the ray count, each stored.
        let reach = (X87::load(circle.radius) + FAN_REACH).store();
        let first = (X87::load(angle) - circle.step).store();
        let last = (X87::load(circle.step) + angle).store();
        let rays =
            crate::scalar::round_ties_even((X87::load(circle.outer) * RAYS_PER_TILE).store());
        self.each_fan_tile(circle.center, reach, (first, last), rays, &mut |tile| test(self, tile));
        test(self, (floor(point.0), floor(point.1)));
        // The line along the radius, half the inner sphere plus one each way.
        let mut rows = IDENTITY;
        set_orientation_ypr(&mut rows, (X87::load(angle) - HALF_PI).store(), 0.0, 0.0);
        let unit = normalize_vector(apply_vector(&rows, [0.0, 1.0, 0.0]));
        let scale = X87::load(circle.inner) + 1.0;
        let direction = unit.map(|v| (scale * v).store());
        let at = |t: f32| {
            let x = (X87::load(direction[0]) * t + point.0).store();
            let y = (X87::load(direction[1]) * t + point.1).store();
            (floor(x), floor(y))
        };
        let mut tiles = [(0i32, 0i32); LINE_TILES_MAX];
        let count = line(at(0.5), at(-0.5), false, &mut tiles);
        tiles[..count].iter().for_each(|&tile| test(self, tile));
        assert!(count >= 1, "the line's ends at least");
        assert!(reach > circle.radius, "the fan reaches past the point");
        blocked
    }

    /// The tiles of `EEGetUnitsInFan`'s fan (`FUN_00635463`): `rays + 1` rays from the floor of
    /// `center` at angles from `first` by `(last − first)/rays`, each to the floor of
    /// `cos·reach` and `sin·reach` from the centre's tile, drawn with its ends and corners when
    /// its end differs from the last drawn one's in both coordinates (the first compared with
    /// (0, 0)).
    fn each_fan_tile(
        &self,
        center: (f32, f32),
        reach: f32,
        (first, last): (f32, f32),
        rays: i32,
        visit: &mut dyn FnMut((i32, i32)),
    ) {
        let from = (floor(center.0), floor(center.1));
        let increment = ((X87::load(last) - first) / X87::load_double(f64::from(rays))).store();
        #[allow(clippy::cast_precision_loss, reason = "tiles of a map under 512")]
        let base = (from.0 as f32, from.1 as f32);
        let mut previous = (0i32, 0i32);
        let mut angle = first;
        let mut tiles = [(0i32, 0i32); LINE_TILES_MAX];
        for _ in 0..=rays.max(-1) {
            let x = floor((X87::load(cos(angle)) * reach + base.0).store());
            let y = floor((X87::load(sin(angle)) * reach + base.1).store());
            if x != previous.0 && y != previous.1 {
                previous = (x, y);
                let count = line(from, (x, y), false, &mut tiles);
                tiles[..count].iter().for_each(|&tile| visit(tile));
            }
            angle = (X87::load(angle) + increment).store();
        }
        assert!(reach > 0.0, "a reach");
        assert!(from.0 >= 0 && from.1 >= 0, "a centre on the map");
    }

    /// Whether a unit listed on `tile` blocks a ship coming out of `building`: a living ship
    /// whose class neither keeps out of buildings' way (`+0x5fb`) nor is of family 18, or a
    /// Dock or Navy Yard other than the building.
    fn exit_blocker_on(&self, building: &Unit, tile: (i32, i32)) -> bool {
        let side = self.map().side();
        let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return false };
        if x >= side || y >= side {
            return false;
        }
        let mut listed = crate::lookup::tile_units();
        let count = self.listed_on((x, y), &mut listed);
        let blocking = |unit: &Unit| {
            let class = self.class_of(unit);
            let ship = unit.hit_points > 0
                && crate::collision::on_water(class.unit_class)
                && !class.never_in_the_way
                && class.family != UNBLOCKING_FAMILY;
            ship || (unit.id != building.id && (unit.class == NAVY_YARD || unit.class == DOCK))
        };
        let blocks =
            listed[..count].iter().any(|&at| blocking(&self.units()[crate::map::index(at)]));
        assert!(count <= listed.len(), "a bounded list");
        assert!(!blocks || count > 0, "a blocker is listed");
        // A Dock is asked no hit points, so one replaced this tick blocks until it is deleted.
        blocks || self.replaced_on((x, y)).any(|old| blocking(&old))
    }
}

/// The tiles from `start` to `end` with their ends (`RasterizeTileLine_0063379d`), thin or with
/// corners, into `out`; returns how many. A line longer than the search's bound lists its ends
/// alone, which no class in the data reaches.
fn line(
    start: (i32, i32),
    end: (i32, i32),
    thin: bool,
    out: &mut [(i32, i32); LINE_TILES_MAX],
) -> usize {
    let length = (end.0 - start.0).unsigned_abs().max((end.1 - start.1).unsigned_abs());
    if length > LINE_LENGTH_MAX {
        out[0] = start;
        out[1] = end;
        return 2;
    }
    let count = crate::map::index(tile_line(start, end, true, thin, out));
    assert!(count <= LINE_TILES_MAX, "within the room");
    assert!(count >= 1, "the ends at least");
    count
}

/// The code's floor of a coordinate (`ROUND`, then one less when above the value).
fn floor(value: f32) -> i32 {
    let floored = crate::closest_tile::floor(value);
    let clamped = floored.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
    assert!(clamped == floored || value.abs() > 1.0e9, "a coordinate near the map");
    i32::try_from(clamped).expect("clamped")
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// A 32-tile map with a sea west of `x = 20`, a three-tile building (class 4) at (18, 14)
    /// to (20, 16) on the shore, and a ship class (5, unit class 4) of collision spheres 1.
    fn harbour() -> Fixture {
        let mut fixture = Fixture::sized(32);
        let mut ship = fixture.classes[1];
        ship.unit_class = 4;
        ship.passes = [false; crate::map::TILE_CLASS_COUNT];
        ship.passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = true;
        (ship.outer_collision_sphere, ship.inner_collision_sphere) = (1.0, 1.0);
        fixture.classes.push(ship);
        fixture
    }

    fn sea(world: &mut World<'_>) -> u32 {
        let side = world.map().side();
        for x in 0..20 {
            for y in 0..side {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        world.build_sub_sectors();
        let id = world.spawn(1, 4, 19.5, 15.5, None).unwrap();
        world.index_of(id).unwrap()
    }

    /// Another Dock or Navy Yard on the way out blocks whatever its hit points, so a Dock made a
    /// Navy Yard this tick blocks as the one it was until the tick's deletions, then as the new.
    #[test]
    fn a_dock_replaced_this_tick_still_blocks_a_way_out() {
        let mut fixture = harbour();
        fixture.classes.resize(usize::from(super::NAVY_YARD) + 1, crate::classes::Class::default());
        for class in [super::DOCK, super::NAVY_YARD] {
            fixture.classes[usize::from(class)] = fixture.classes[4];
        }
        let mut world = fixture.world(3);
        let dock = sea(&mut world);
        let other = world.spawn(1, super::DOCK, 19.5, 24.5, None).unwrap();
        let building = world.units()[crate::map::index(dock)];
        assert!(world.exit_blocker_on(&building, (19, 24)), "a Dock");
        world.added.ticking = true;
        world.convert_units(1, super::DOCK.into(), super::NAVY_YARD.into());
        assert!(world.index_of(other).is_none(), "rebuilt under a new id");
        assert!(world.exit_blocker_on(&building, (19, 24)), "the old one, dead");
        assert!(!world.exit_blocker_on(&building, (10, 20)), "open sea");
        world.flush_additions();
        assert!(world.exit_blocker_on(&building, (19, 24)), "the Navy Yard");
    }

    /// `FindExitPointAroundFootprint_0062d91e`: with spheres of 1, `h` is 0.5, `r` is
    /// `0.25 + 1.5 + 0.5 = 2.25` and `s` is `1/2.25·0.5`. From the building's angle 0 the
    /// tries go `s, 3s, 5s, 7s, ...` round the centre (19.5, 15.5). The first three points are on
    /// land (no water group); the fourth, (19.53, 17.75), is in the sea's group, but its way out
    /// to (20, 18), less the footprint, crosses the land beside the sea, which is on the shore
    /// list (`FUN_00422fa3`; hunted game 003, tick 1472). So the ship comes out at the fifth, in
    /// the sea all the way, facing the angle less π/2 (`ConvertToOrientation`), and the building
    /// keeps `10s`; the next ship starts from `10s + s` and comes out at `11s`.
    #[test]
    fn a_ship_comes_out_round_the_footprint_in_its_sea() {
        use crate::scalar::X87;
        let mut fixture = harbour();
        let mut world = fixture.world(3);
        let dock = sea(&mut world);
        let step = (X87::load(1.0) / 2.25 * 0.5).store();
        let odd = |k: u32| {
            let mut angle = step;
            for _ in 0..k {
                angle = (X87::load(step) + step + angle).store();
            }
            angle
        };
        let point = |angle: f32| {
            let (c, s) = (crate::scalar::cos(angle), crate::scalar::sin(angle));
            ((X87::load(c) * 2.25 + 19.5).store(), (X87::load(s) * 2.25 + 15.5).store())
        };
        let (spot, yaw) = world.ship_exit(dock, 5).unwrap();
        assert_eq!(spot, point(odd(4)), "the fifth try, 9s");
        assert_eq!((super::floor(spot.0), super::floor(spot.1)), (18, 17), "a tile of the sea");
        assert_eq!(world.body_at((18, 17), true), 1, "the sea's water group");
        let kept = world.units()[crate::map::index(dock)].exit_angle;
        assert_eq!(kept, (X87::load(step) + odd(4)).store(), "the angle plus s");
        let mut rows = rts_engine::transformation::IDENTITY;
        let turned = (X87::load(odd(4)) - crate::scalar::HALF_PI).store();
        rts_engine::transformation::set_orientation_ypr(&mut rows, turned, 0.0, 0.0);
        assert_eq!(yaw, rts_engine::trig::arc_tan2(rows[4], rows[0]).store(), "its facing");
        assert!((yaw - turned).abs() < 1.0e-3, "the angle less π/2");
        assert!(world.on_shore_list((19, 18)), "the water beside the land");
        assert!(!world.on_shore_list((20, 18)) && world.on_either_shore((20, 18)), "and the land");
        assert!(!world.on_either_shore((21, 18)), "but not a tile inland");
        let (second, _) = world.ship_exit(dock, 5).unwrap();
        let start = (X87::load(kept) + step).store();
        let eleven = point(start);
        assert_eq!(second, eleven, "the next ship one try further round");
        assert!(second != spot, "a different place");
    }

    /// A computer player's transports wait off a Dock by its own angle, wherever its rally lies
    /// (0044f807 asks 0062d91e for no goal's point), and off a fallen one that is not deleted
    /// yet: in hunted game 50005 the port asked such a Dock for its rally and stopped.
    #[test]
    fn transports_wait_off_a_fallen_dock_whatever_its_rally() {
        let waits = |rally: bool, fallen: bool| {
            let mut fixture = harbour();
            let mut world = fixture.world(3);
            let dock = sea(&mut world);
            if rally {
                let at = crate::rally::Rally::at((4.5f32.to_bits(), 15.5f32.to_bits())).unwrap();
                world.unit_mut(dock).rally = crate::rally::Rallies::from_goals(&[at]).unwrap();
            }
            if fallen {
                world.unit_mut(dock).hit_points = 0;
                world.kill(dock);
            }
            let (owner, class) = (world.units()[dock as usize].owner, 4);
            crate::computer::transport_group::wait_off(&mut world, (owner, class), 5)
        };
        let plain = waits(false, false);
        assert_eq!(plain, Some((18, 17)), "the way out of the test above");
        assert_eq!(waits(true, false), plain, "not toward its rally");
        assert_eq!(waits(false, true), plain, "off its body too");
    }

    /// A ship standing where the next would come out blocks that angle (a living ship of
    /// another family than 18 listed on the fan's tiles), so the search goes on round; with no
    /// angle free in five passes there is no exit, and the building's angle still moves on.
    #[test]
    fn a_ship_in_the_way_moves_the_exit_on() {
        let mut fixture = harbour();
        let mut world = fixture.world(3);
        let dock = sea(&mut world);
        let ((x, y), _) = world.ship_exit(dock, 5).unwrap();
        world.unit_mut(dock).exit_angle = 0.0;
        world.spawn(1, 5, x, y, None).unwrap();
        let ((other, _), _) = world.ship_exit(dock, 5).unwrap();
        assert!(other != x, "round past the ship");
        // No sea at all: no angle passes.
        let mut fixture = harbour();
        let mut world = fixture.world(3);
        world.analyze_map();
        world.build_sub_sectors();
        let id = world.spawn(1, 4, 19.5, 15.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        assert!(world.ship_exit(index, 5).is_none(), "no water, no exit");
        assert!(world.units()[crate::map::index(index)].exit_angle > 0.0, "the angle moves on");
    }
}

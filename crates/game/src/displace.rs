//! The calamities that take a unit off the map and put it back (`notes/calamities.md` 4.9):
//! Teleport (`EECCTeleport`), cast on a place, moves its caster there; Time Warp
//! (`EECCTimeWarp`), cast on a unit, sends it out of the game for a while and returns it where
//! it stood.
//!
//! Teleport freezes its caster at the cast (`Begin` 004ac171). Once its first graphic has played
//! (`+0x40`, 6000 ms in the base data, 2000 without a graphic) the caster leaves the map,
//! remembering where it stood (`TakeCasterOffMap_004ac57d`); at the duration less that time it
//! comes down on the first free tile within the record's radius (0xb4) of the place's tile, or
//! else of where it left, with `max(1, ROUND(hit points × 0x64))`, and is thawed
//! (`PlaceCasterNearPoint_004ac2d8`); with no room it is killed. A dead caster ends the calamity
//! (`Update` 004ac60d); its end thaws the caster (`End` 004ac207).
//!
//! Time Warp records its unit's tile (`PrepareInstance` 004acae2), freezes it and drops its
//! orders (`Begin` 004ac886). After its second graphic (`+0x48`, 3000 ms without one) the unit
//! leaves the map (`TimeWarpLiftOut_004ace89`); at the duration less that time it comes back on
//! the first free tile within the record's radius of the recorded tile, or is killed with no room
//! (`TimeWarpPutBack_004acc75`). A dead unit ends the calamity (`Update` 004ad00d); at its end
//! the living unit is thawed, its goals dropped, and it goes idle, or circles if it is an
//! airplane (`End` 004ac93d).
//!
//! The free tile is the free-spot search's (`crate::free_spot`, `FUN_0062e201`): round the
//! unit's footprint from its own tile, unchecked, the first point with room among the objects
//! there; a unit of no radius finds none. The graphics, sounds and the returning unit's blinking
//! colour are presentation and not simulated.

use crate::calamity::{Calamity, Class, KIND_TELEPORT, KIND_TIME_WARP};
use crate::physics::Model;
use crate::scalar::X87;
use crate::world::World;

/// The rings searched at most for a tile to come back on, whatever the record says.
const RINGS_MAX: u32 = 16;
/// The airplanes' unit class (`class+0x4b4` = 3): Time Warp's end sends one to Circle.
const AIRPLANE_KIND: i32 = 3;

impl World<'_> {
    /// Teleport's `Begin` (004ac171) for the calamity just added at `at`: its living caster is
    /// frozen; true when it started.
    pub(crate) fn begin_teleport(&mut self, at: usize) -> bool {
        let calamity = self.calamities[at];
        let Some(index) = self.displaceable(calamity.caster) else { return false };
        // The flag alone (`FUN_005f01cf`): the caster keeps its cast goal and its action, which
        // only a trigger's freeze changes ([`World::freeze`]).
        self.stop(index);
        self.set_frozen(index, true);
        assert!(self.units[map(index)].frozen, "the caster stands frozen");
        assert!(!calamity.cracked && !calamity.returned, "a fresh teleport");
        true
    }

    /// Time Warp's `PrepareInstance` and `Begin` (004acae2, 004ac886) for the calamity just
    /// added at `at`: its unit's tile is recorded and the unit frozen and stopped, or an
    /// airplane sent circling with its path kept; false, with nothing done, when the unit is
    /// dead or off the map.
    pub(crate) fn begin_warp(&mut self, at: usize) -> bool {
        let calamity = self.calamities[at];
        let target = calamity.afflicted().first().and_then(|id| self.index_of(*id));
        let Some(index) = target.filter(|i| {
            let unit = &self.units[map(*i)];
            unit.alive && unit.hit_points > 0 && !unit.held
        }) else {
            return false;
        };
        let (x, y) = self.anchor(&self.units[map(index)]);
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let home = (x as f32, y as f32);
        self.calamities[at].home = home;
        // 004ac8ca and 004ac8d1: the flag alone (`FUN_005f01cf`), then `ResetToIdle_005f0c73`,
        // which empties the build queue and every goal; a trigger's freeze ([`World::freeze`])
        // advances the goals instead and starts the next.
        self.set_frozen(index, true);
        if self.units[map(index)].action != 0 {
            self.reset_to_idle(index);
        }
        self.stop_unless_flying(index);
        assert!(self.units[map(index)].frozen, "the unit stands frozen");
        assert_eq!(self.calamities[at].home, home, "its tile recorded");
        true
    }

    /// The unit named `id` while a displacement goes on with it: both updates (004ac60d,
    /// 004ad00d) and Teleport's `Begin` (004ac171) stop at one with less than 1 hit point, dead
    /// or standing ([`crate::units::Unit::spent`]).
    fn displaceable(&self, id: u32) -> Option<u32> {
        let found = self.index_of(id).filter(|at| {
            let unit = &self.units[map(*at)];
            unit.alive && unit.hit_points > 0
        });
        assert!(found.is_none_or(|at| at < self.unit_count), "a unit of the table");
        assert!(found.is_none_or(|at| self.units[map(at)].id == id), "the one named");
        found
    }

    /// One tick of Teleport (`EECCTeleport::Update` 004ac60d).
    pub(crate) fn teleport(&mut self, calamity: &mut Calamity, class: &Class) {
        assert_eq!(class.kind, KIND_TELEPORT, "a teleport");
        calamity.advance(self.time_step().milliseconds);
        let Some(index) = self.displaceable(calamity.caster) else {
            calamity.ended = true;
            return;
        };
        if !calamity.cracked && calamity.reached(class.wait_milliseconds) {
            calamity.cracked = true;
            let unit = self.units[map(index)];
            calamity.home = (unit.x, unit.y);
            // The caster keeps the point (`FUN_004ac57d`), for a saved game to hold.
            self.units[map(index)].stood = crate::stood::Stood(unit.x, unit.y);
            self.lift(index);
        }
        let back = class.duration_milliseconds.saturating_sub(class.wait_milliseconds);
        if !calamity.returned && calamity.reached(back) {
            calamity.returned = true;
            self.bring_down(index, calamity, class);
        }
        assert!(calamity.elapsed > 0.0, "time has passed");
        assert!(!calamity.returned || calamity.reached(back), "back only at its time");
    }

    /// `PlaceCasterNearPoint_004ac2d8`: the caster comes down near the place, or near where it
    /// left, facing π, claiming the point in its group (`ClaimPoint_005df33d`), keeping its share
    /// of hit points and thawed; with no room anywhere it dies.
    fn bring_down(&mut self, index: u32, calamity: &Calamity, class: &Class) {
        let place = floor_tile(calamity.x, calamity.y);
        let left = floor_tile(calamity.home.0, calamity.home.1);
        let free =
            self.come_back_spot(index, place, class).or(self.come_back_spot(index, left, class));
        let Some(point) = free else {
            self.destroy(index);
            return;
        };
        // The free-spot search's own facing (`FUN_0062e201`, unsorted).
        self.units[map(index)].yaw = crate::exit_spot::PLAIN_YAW;
        self.set_down_at(index, point);
        // The search's point is on the ground, whatever the unit is (0062e54b to 0062e562).
        let z = self.ground_or_level(point.0, point.1);
        let z = z.store();
        self.units[map(index)].z = z;
        self.claim_point(index, (point.0, point.1, z));
        let unit = &mut self.units[map(index)];
        #[allow(clippy::cast_precision_loss, reason = "hit points")]
        let kept = crate::scalar::round_ties_even(unit.hit_points as f32 * class.hit_point_share);
        unit.hit_points = u32::try_from(kept.clamp(1, i32::MAX)).expect("clamped to at least 1");
        self.set_frozen(index, false);
        let unit = self.units[map(index)];
        assert!(unit.alive && unit.hit_points >= 1, "it lives on");
        assert!(!unit.held && !unit.frozen, "back on the map and free");
    }

    /// One tick of Time Warp (`EECCTimeWarp::Update` 004ad00d).
    pub(crate) fn warp(&mut self, calamity: &mut Calamity, class: &Class) {
        assert_eq!(class.kind, KIND_TIME_WARP, "a time warp");
        calamity.advance(self.time_step().milliseconds);
        let target = calamity.afflicted().first().and_then(|id| self.displaceable(*id));
        let Some(index) = target else {
            calamity.ended = true;
            return;
        };
        if !calamity.cracked && calamity.reached(class.wait_milliseconds) {
            calamity.cracked = true;
            let unit = self.units[map(index)];
            if unit.held {
                // Another warp lifted it first: this one loses its unit (`+0x7c` −1, both flags
                // set, 004acfbd) and is over, its end idling the unit where it is.
                (calamity.returned, calamity.ended) = (true, true);
                return;
            }
            (calamity.x, calamity.y) = (unit.x, unit.y);
            // How high it stood above the ground (`+0x5c`, 004acf53 to 004acf7d).
            calamity.height = (X87::load(unit.z) - self.ground_or_level(unit.x, unit.y)).store();
            // And the yaw read back from its transformation (`+0x60`, `ConvertToOrientation`),
            // which on a slope is not the one it faced.
            // ORIGINAL BUG: the first column's heading, which a lean both ways turns (004acf82).
            calamity.delay = crate::exit_spot::facing_back(&self.placement(&unit));
            self.lift(index);
        }
        let back = class.duration_milliseconds.saturating_sub(class.wait_milliseconds);
        if !calamity.returned && calamity.reached(back) {
            calamity.returned = true;
            let home = floor_tile(calamity.home.0, calamity.home.1);
            match self.come_back_spot(index, home, class) {
                Some(point) => {
                    self.set_down_at(index, point);
                    // `TimeWarpPutBack_004acc75` writes (the yaw recorded, 0, 0) for every unit: one
                    // that leans, with the ground or in flight, is level until it moves. So is a
                    // ship until its next bob (`crate::hull`), which reads its yaw back through
                    // no pitch, as a stop does (`RemoveBob` 0054ff76). A flier or a sea animal steers by
                    // the orientation it keeps apart (`+0x188`, 0054aa2b, 0054c19d), which nothing
                    // here writes, while what reads its transformation (a helicopter's stop,
                    // 0054d36e, and its step's yaw, 005484d9; an airplane's order, 005fd161)
                    // reads the one written.
                    self.orientation_written(index, calamity.delay, (0.0, 0.0));
                    // The search's point is on the ground (0062e54b to 0062e562), so a
                    // submarine too stands on the sea bed until it next moves; a flier comes
                    // back as high above it as it was (004acd80 to 004acda9).
                    let ground = self.ground_or_level(point.0, point.1);
                    let flies =
                        crate::flight::flies(self.class_of(&self.units[map(index)]).unit_class);
                    let height = if flies { calamity.height } else { 0.0 };
                    self.units[map(index)].z = (X87::load(height) + ground).store();
                }
                None => self.destroy(index),
            }
        }
        assert!(calamity.elapsed > 0.0, "time has passed");
        assert!(!calamity.returned || calamity.reached(back), "back only at its time");
    }

    /// The ground's height at a point, 0 off the map (004acf32 to 004acf6c), as `GetMeshZ`
    /// leaves it on the stack: both callers go on with it before they store.
    pub(crate) fn ground_or_level(&self, x: f32, y: f32) -> X87 {
        assert!(x.is_finite() && y.is_finite(), "a point");
        let ground = self.map.mesh_height(x, y).unwrap_or(X87::load(0.0));
        assert!(ground.double().is_finite(), "a height");
        ground
    }

    /// What Teleport and Time Warp leave when they end (`End` 004ac207, 004ac93d): Teleport's
    /// caster is thawed, living or dead; Time Warp's living unit, on the map or off it, is thawed, drops
    /// its goals and goes idle, or circles, without going idle first, if it is an airplane
    /// (004ac9c1 to 004ac9e0).
    pub(crate) fn end_displacement(&mut self, calamity: &Calamity, class: &Class) {
        assert!(class.kind == KIND_TELEPORT || class.kind == KIND_TIME_WARP, "a displacement");
        let id = if class.kind == KIND_TELEPORT {
            Some(calamity.caster)
        } else {
            calamity.afflicted().first().copied()
        };
        let Some(index) = id.and_then(|i| self.index_of(i)) else { return };
        if !self.units[map(index)].alive || self.units[map(index)].spent() {
            // Teleport's caster is thawed without a look at its hit points (004ac20c to 004ac214),
            // so one its owner deleted while it stood charging falls and goes as any body does;
            // Time Warp's unit with none, dead or standing, stays as it was (004ac96d).
            if class.kind == KIND_TELEPORT {
                self.set_frozen(index, false);
            }
            return;
        }
        self.set_frozen(index, false);
        if class.kind == KIND_TIME_WARP {
            self.clear_builds(index);
            let unit = self.units[map(index)];
            let airplane = self.class_of(&unit).unit_class == AIRPLANE_KIND;
            if airplane && unit.action != 0 {
                self.clear_goals(index);
                self.enter(index, crate::behavior::aircraft::flight::CIRCLE);
                self.stop_unless_flying(index);
            } else {
                self.idle(index);
            }
        }
        assert!(!self.units[map(index)].frozen, "thawed");
        assert!(self.units[map(index)].alive, "the living are let go");
    }

    /// Where unit `index` comes back within the class's radius of `center`: the free-spot
    /// search (`FUN_0062e201`) round its footprint's side, from the tile itself, unchecked
    /// (both callers pass 1, 1, 0, 0 for its flags).
    fn come_back_spot(&self, index: u32, center: (u32, u32), class: &Class) -> Option<(f32, f32)> {
        let side = self.map.side();
        if center.0 >= side || center.1 >= side {
            return None;
        }
        let unit = self.units[map(index)];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let rings = (class.radius.clamp(0.0, 16.0) as u32).min(RINGS_MAX);
        let size = self.class_of(&unit).tile_size.clamp(1, 16);
        let search = crate::free_spot::Search {
            center: (
                i32::try_from(center.0).expect("a tile"),
                i32::try_from(center.1).expect("a tile"),
            ),
            size: i32::try_from(size).expect("small"),
            rings,
            unchecked: true,
            own_tile: true,
            related: false,
        };
        let found = self.free_spot(&unit, search);
        assert!(rings <= RINGS_MAX, "a bounded search");
        assert!(found.is_none_or(|(x, y)| x >= 0.0 && y >= 0.0), "on the map");
        found
    }

    /// Unit `index` leaves the map (`TakeUnitOffMap_005ef8a8`): it stops seeing, leaves the active
    /// list at the next tick's start, and stands nowhere, its order and path dropped. A
    /// scripted unit with a goal then goes Idle, its entry run (`SetAction(5000)` and the
    /// class's slot 29), unless its goal is casting Teleport (a cast goal, type 11, of tech
    /// 0x77c), whose caster its own power lifts. So an airplane taken off the map on its way to
    /// land is Idle, which its air traffic control drops from the landing queue
    /// (`FUN_0054352e`). It is not frozen: the calamities that lift a unit froze it already.
    /// It leaves the selections and the players' views (`crate::viewed`). The original takes the
    /// units after it in its chain (`+0x1d0`) along: only a gate's parts and an airport's pieces
    /// are chained (`crate::chains`), and no power or load lifts either. What a transport carries
    /// is off the map already, and stays aboard.
    pub(crate) fn lift(&mut self, index: u32) {
        assert!(self.units[map(index)].alive, "the living are lifted");
        if self.units[map(index)].held {
            return;
        }
        self.stop(index);
        self.lean_kept(index);
        self.mark_off_map(index);
        self.sight(index, false);
        self.request_leave(index);
        self.units[map(index)].held = true;
        self.leaves_selections(index);
        self.moved(index);
        let unit = self.units[map(index)];
        let teleporting = match unit.goal.target {
            crate::behavior::Target::Cast { power, .. } => {
                self.calamity_class(power).is_some_and(|c| c.kind == KIND_TELEPORT)
            }
            _ => false,
        };
        if unit.action != 0 && unit.goal.is_some() && !teleporting {
            self.enter(index, crate::behavior::action::IDLE);
        }
        // Whatever speed it was caught at is gone (`SetSpeed(0)`, 005ef9c9), so it does not
        // coast on where it comes back.
        self.units[map(index)].speed = 0.0;
        assert!(self.units[map(index)].held, "off the map");
        assert!(self.units[map(index)].alive, "lifting kills no one");
    }

    /// Unit `index` comes back at `point`: back on the map, listed, seeing, and joining the
    /// active list (`CommitTransformation_005f043b`), tilted afresh with the ground there. A
    /// flier or submerged unit keeps its height, which its caller may then set.
    pub(crate) fn set_down_at(&mut self, index: u32, point: (f32, f32)) {
        self.forget_heading(index);
        let unit = &mut self.units[map(index)];
        assert!(unit.alive, "the living come back");
        unit.held = false;
        (unit.x, unit.y) = point;
        (unit.held_tilt, unit.kept_tile) = (None, None);
        self.moved(index);
        self.request_join(index);
        self.sight(index, true);
        let unit = self.units[map(index)];
        assert!(!unit.held && (unit.x, unit.y) == point, "at the point");
        assert!(unit.alive, "it lives");
    }

    /// The transformation of unit `index` is written whole, facing `yaw` and tilted by `tilt`,
    /// its pitch and roll (`SetOrientationYPR`, then `CommitTransformation_005f043b`), as Time
    /// Warp and object to area put a unit back. It stands so until it moves. A flier or a sea
    /// animal steers by the orientation it keeps apart (`+0x188`), which this leaves as it was.
    /// An angle its class or its model never takes (a soldier's lean, a ship's roll) stands in
    /// axes kept whole ([`World::keep_axes`]), which only these effects write. The angles a class
    /// leans by hold none without its flag.
    pub(crate) fn orientation_written(&mut self, index: u32, yaw: f32, tilt: (f32, f32)) {
        assert!(yaw.is_finite() && tilt.0.is_finite() && tilt.1.is_finite(), "angles");
        let unit = self.units[map(index)];
        let apart = !self.reads_back(&unit);
        let class = self.class_of(&unit);
        let leans = crate::models::leans(class);
        let naval = crate::physics::model(class.unit_class) == Model::Naval;
        let own = (if leans.0 { tilt.0 } else { 0.0 }, if leans.1 { tilt.1 } else { 0.0 });
        let written = &mut self.units[map(index)];
        if apart {
            written.kept_yaw = Some(unit.kept_yaw.unwrap_or(unit.yaw));
        }
        written.yaw = yaw;
        written.held_tilt =
            if apart { Some(tilt) } else { (leans != (false, false)).then_some(own) };
        written.file_axes = None;
        if naval {
            written.attitude.pitch = tilt.0;
        }
        if tilt != (0.0, 0.0) {
            self.keep_axes(index, tilt);
        }
        assert!(self.units[map(index)].alive, "a living unit's");
    }

    /// Unit `index`, about to leave the map, keeps the pitch and roll it has: only the place in
    /// its transformation changes (`MoveToVector_005f033a`, from `TakeUnitOffMap_005ef8a8`), so
    /// what reads its axes while it is away finds the lean it left with, not the ground's where
    /// its holder is.
    pub(crate) fn lean_kept(&mut self, index: u32) {
        let unit = self.units[map(index)];
        assert!(!unit.held, "on the map still");
        if crate::models::leans(self.class_of(&unit)) != (false, false) {
            self.units[map(index)].held_tilt = Some(self.land_tilt(&unit));
        }
        assert_eq!(self.units[map(index)].yaw.to_bits(), unit.yaw.to_bits(), "facing as it did");
    }

    /// Unit `index` dies where it is, off the map or on it (the unit's slot 24, `Kill(1, 0, 0)`,
    /// called at 004ac56b and 004acc75 with no room to come back). Off the map it starts Dying
    /// as any unit does and stays so for good: the lifting took it off the active list, only an
    /// entry to Dead (6003) deletes a unit, and no turn of its own takes it there. Both callers
    /// have asked for 1 hit point at least ([`World::displaceable`]).
    fn destroy(&mut self, index: u32) {
        assert!(self.units[map(index)].hit_points > 0, "a kill finds it with some");
        self.units[map(index)].hit_points = 0;
        self.kill(index);
        assert!(!self.units[map(index)].alive, "dead");
        assert_eq!(self.units[map(index)].hit_points, 0, "with nothing left");
    }
}

/// The tile under a point (the original's `ROUND` then step down, a floor).
fn floor_tile(x: f32, y: f32) -> (u32, u32) {
    let floor = |v: f32| {
        let v = v.clamp(-1.0e6, 1.0e6);
        let rounded = crate::scalar::round_ties_even(v);
        #[allow(clippy::cast_precision_loss, reason = "a place of at most a million")]
        let down = if v < rounded as f32 { rounded - 1 } else { rounded };
        u32::try_from(down).unwrap_or(u32::MAX)
    };
    let tile = (floor(x), floor(y));
    assert!(x >= 0.0 || tile.0 == u32::MAX, "a negative place is off the map");
    assert!(y >= 0.0 || tile.1 == u32::MAX, "a negative place is off the map");
    tile
}

/// A unit index as a slice index.
fn map(index: u32) -> usize {
    crate::map::index(index)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::map;
    use crate::calamity::{Calamity, Class, KIND_TELEPORT, KIND_TIME_WARP, PROPHET_SET};
    use crate::command::{Action, Command};
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec;
    use std::vec::Vec;

    /// A fixture whose class 1 is a prophet with 100 power, set 84 holding the citizen (2), and
    /// tech 9900 granting `class`, researched by player 1.
    fn fixture(class: Class) -> Fixture {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].mana_maximum = 100;
        // A radius, which the free-spot search measures room by (none finds none).
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes[2].inner_collision_sphere = 0.5;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[usize::try_from(PROPHET_SET).unwrap()][0] = 1 << 1;
        sets[84][0] = 1 << 2;
        fixture.sets = sets;
        fixture.calamities = vec![class];
        let tech = crate::techs::Tech {
            id: 9900,
            kind: crate::techs::POWER_KIND,
            calamity: 0,
            // Made by the fighter, the caster (`UnitMayCast_005befcb`).
            producers: [1, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        };
        fixture.techs.push(tech);
        fixture
    }

    /// Teleport waiting 500 ms, lasting 2000 ms, coming down within 2 tiles with half its hit
    /// points.
    const TELEPORT: Class = Class {
        kind: KIND_TELEPORT,
        cost: 25,
        range: 10_000.0,
        radius: 2.0,
        wait_milliseconds: 500,
        duration_milliseconds: 2000,
        hit_point_share: 0.5,
        ..ZERO
    };

    /// Time Warp waiting 500 ms, lasting 3000 ms, within 8 tiles, coming back within 2.
    const TIME_WARP: Class = Class {
        kind: KIND_TIME_WARP,
        cost: 35,
        unit_set: 84,
        range: 8.0,
        radius: 2.0,
        wait_milliseconds: 500,
        duration_milliseconds: 3000,
        ..ZERO
    };

    const ZERO: Class = Class {
        kind: 0,
        cost: 0,
        unit_set: -1,
        range: 0.0,
        respects_immunity: false,
        damage: 0.0,
        damage_factor: 0.0,
        pulse_milliseconds: 0,
        cracks: 0,
        radius: 0.0,
        growth_milliseconds: 0,
        travel_lifetime: 0,
        duration_milliseconds: 0,
        wait_milliseconds: 0,
        spread_radius: 0.0,
        spread_chance: 0.0,
        spread_milliseconds: 0,
        infection_percent: 0,
        spare_hostile: false,
        object: -1,
        water_only: false,
        raises_morale: false,
        inner_radius: 0.0,
        hit_point_share: 0.0,
        first_graphic: false,
        margin_tiles: 0,
        shake_period: 0.0,
        begin_height: 0.0,
    };

    fn order(world: &mut World<'_>, action: Action) {
        // The caster is selected, as its panel shows the power.
        if let Action::Cast { unit, .. } | Action::CastOn { unit, .. } = action {
            world.selection_add(1, unit);
        }
        let tick = world.tick();
        world.submit(Command { tick, player: 1, sequence: tick, action }).unwrap();
    }

    /// A tick's checksum and the caster's frozen and held flags, hit points and tile.
    type Step = (u64, bool, bool, u32, (u32, u32));

    /// A teleport, tick by tick: each tick's checksum and the caster's frozen and held flags,
    /// hit points and tile.
    fn teleport_run(fixture: &mut Fixture) -> Vec<Step> {
        let mut world = fixture.world(5);
        // Casts need the tile explored (`CanCast` 004a8952).
        world.set_sees_all(1, true);
        let caster = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.players[1].researched[0] |= 1 << (world.techs().len() - 1);
        order(&mut world, Action::Cast { unit: caster, tech: 9900, tile: (7, 6) });
        let mut trace = Vec::new();
        let yaw = world.unit(caster).unwrap().yaw;
        assert!((yaw - crate::exit_spot::PLAIN_YAW).abs() > 0.1, "facing elsewhere before");
        for _ in 0..45 {
            world.step();
            let unit = *world.unit(caster).unwrap();
            trace.push((world.checksum(), unit.frozen, unit.held, unit.hit_points, unit.tile()));
        }
        assert!(world.calamities().is_empty(), "over at 2000 ms");
        let yaw = world.unit(caster).unwrap().yaw;
        assert_eq!(yaw, crate::exit_spot::PLAIN_YAW, "comes down facing π");
        trace
    }

    /// A lifted unit that finds no room is killed off the map (`Kill(1, 0, 0)` at 004ac56b and
    /// 004acc75): it starts Dying and, taking no more turns, is never deleted.
    #[test]
    fn a_unit_with_no_room_to_come_back_stays_dying() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.lift(index);
        world.step();
        world.destroy(index);
        for _ in 0..200 {
            world.step();
        }
        let unit = world.unit(id).expect("never deleted");
        assert!(!unit.alive && unit.held, "dead, off the map");
        assert_eq!((unit.action, unit.hit_points), (crate::death::DYING, 0));
    }

    /// A caster killed while it stands charging is thawed as the calamity ends (`End` 004ac207),
    /// in the same tick, so its body runs its death through and is deleted. In NeoEE's battle
    /// 150013 the caster cast at tick 88, was deleted at 145 and was gone after 400; the port's
    /// lay frozen for good.
    #[test]
    fn a_caster_killed_charging_falls_and_goes() {
        let mut fixture = fixture(TELEPORT);
        let mut world = fixture.world(5);
        world.set_sees_all(1, true);
        let caster = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.players[1].researched[0] |= 1 << (world.techs().len() - 1);
        order(&mut world, Action::Cast { unit: caster, tech: 9900, tile: (7, 6) });
        world.step();
        assert!(world.unit(caster).unwrap().frozen, "charging");
        let index = world.index_of(caster).unwrap();
        world.destroy(index);
        world.step();
        assert!(!world.unit(caster).unwrap().frozen, "thawed with no hit points left");
        assert!(world.calamities().is_empty(), "and the calamity over");
        for _ in 0..5000 {
            world.step();
        }
        assert!(world.units()[map(index)].deleted, "its body rotted away and was deleted");
    }

    /// The caster stands frozen, leaves the map at 500 ms, and comes down at 1500 ms on the
    /// place's tile with half its 50 hit points, thawed; the calamity ends at 2000 ms. Run twice,
    /// the trace is the same.
    #[test]
    fn teleport_moves_its_caster() {
        let mut fixture = fixture(TELEPORT);
        let trace = teleport_run(&mut fixture);
        // Tick 1 casts (elapsed 50 ms); 500 ms is tick 10, 1500 ms tick 30.
        assert_eq!((trace[0].1, trace[0].2), (true, false), "frozen on the map at the cast");
        assert!(trace[8].1 && !trace[8].2, "still standing at 450 ms");
        assert!(trace[9].1 && trace[9].2, "off the map at 500 ms");
        assert!(trace[28].2, "still away at 1450 ms");
        assert_eq!((trace[29].1, trace[29].2), (false, false), "back and thawed at 1500 ms");
        assert_eq!((trace[29].3, trace[29].4), (25, (7, 6)), "half its hit points, at the place");
        let again = teleport_run(&mut fixture);
        assert_eq!(trace, again, "one cast, one trace");
    }

    /// A unit lifted while it still had speed, which it keeps while frozen, comes back with none
    /// (`TakeUnitOffMap_005ef8a8` ends with `SetSpeed(0)`, 005ef9c9) and stays where it is put.
    /// In late game 92049 a unit that cast Teleport while walking coasted 0.03 of a tile on,
    /// and was then hit by a shot that missed NeoEE's.
    #[test]
    fn a_lifted_unit_comes_back_standing() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).speed = 0.35;
        world.lift(index);
        assert_eq!(world.unit(id).unwrap().speed, 0.0, "none off the map");
        world.set_down_at(index, (7.35, 6.35));
        for _ in 0..5 {
            world.step();
        }
        let unit = world.unit(id).unwrap();
        assert_eq!((unit.x, unit.y), (7.35, 6.35), "where it was put");
    }

    /// Saved while its caster is away, a teleport loads into a world that runs on in step.
    #[test]
    fn a_saved_teleport_runs_on() {
        let mut fixture = fixture(TELEPORT);
        let mut world = fixture.world(5);
        // Casts need the tile explored (`CanCast` 004a8952).
        world.set_sees_all(1, true);
        let caster = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.players[1].researched[0] |= 1 << (world.techs().len() - 1);
        order(&mut world, Action::Cast { unit: caster, tech: 9900, tile: (7, 6) });
        for _ in 0..20 {
            world.step();
        }
        assert!(world.unit(caster).unwrap().held, "away when saved");
        let mut bytes = vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other = self::fixture(TELEPORT);
        let mut loaded = other.world(5);
        // Casts need the tile explored (`CanCast` 004a8952).
        loaded.set_sees_all(1, true);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &world);
        for _ in 0..30 {
            world.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &world);
        }
        assert!(!loaded.unit(caster).unwrap().held, "back on the map");
    }

    /// A time warp on an enemy citizen: frozen at the cast, off the map from 500 ms, back on its
    /// own tile at 2500 ms, and at 3000 ms thawed and idle; the caster pays 35. Twice, the same.
    #[test]
    fn time_warp_sends_a_unit_away_and_back() {
        let run = || {
            let mut fixture = fixture(TIME_WARP);
            let mut world = fixture.world(5);
            // Casts need the tile explored (`CanCast` 004a8952).
            world.set_sees_all(1, true);
            world.set_war(1, 2, true);
            let caster = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            let victim = world.spawn(2, 2, 6.5, 5.5, None).unwrap();
            world.players[1].researched[0] |= 1 << (world.techs().len() - 1);
            let tile = (6, 5);
            order(&mut world, Action::CastOn { unit: caster, tech: 9900, target: victim, tile });
            let mut trace = Vec::new();
            for _ in 0..62 {
                world.step();
                let unit = *world.unit(victim).unwrap();
                trace.push((world.checksum(), unit.frozen, unit.held, unit.tile()));
            }
            assert_eq!(world.unit(caster).unwrap().mana, 65, "the cost is paid");
            assert!(world.calamities().is_empty(), "over at 3000 ms");
            trace
        };
        let trace = run();
        assert!(trace[0].1 && !trace[0].2, "frozen on the map at the cast");
        assert!(trace[9].2, "away at 500 ms");
        assert!(trace[48].2, "still away at 2450 ms");
        assert_eq!((trace[49].1, trace[49].2, trace[49].3), (true, false, (6, 5)), "back home");
        assert_eq!((trace[60].1, trace[60].2), (false, false), "thawed at the end");
        assert_eq!(trace, run(), "one cast, one trace");
    }

    /// An airplane on its way keeps its path when a Time Warp catches it, when one lets it go,
    /// and when a trigger freezes it: each sends it circling with no goal, and none calls
    /// `StopMoving` (004ac8d1, 004ac9e3, 005af202). NeoEE's fighter 05000364 of deathmatch
    /// 1154, caught at 20,710 with fourteen waypoints left, had them all at 20,747. The lift
    /// drops them (`TakeUnitOffMap` 005ef8a8), and so does a citizen's Idle.
    #[test]
    fn an_airplane_caught_in_a_warp_keeps_its_path() {
        use crate::behavior::aircraft::flight::CIRCLE;
        use crate::behavior::aircraft::tests::{spawn_circling, with_airfield};
        for case in 0..3 {
            with_airfield(|world| {
                let plane = spawn_circling(world, (3.5, 7.5));
                let index = world.index_of(plane).unwrap();
                world.order_move(1, plane, (10, 7));
                for _ in 0..3 {
                    world.step();
                }
                let before = *world.unit(plane).unwrap();
                assert!(before.waypoints_left() > 0 && before.goal.is_some(), "on its way");
                let mut calamity = Calamity { home: (3.0, 7.0), ..Calamity::default() };
                (calamity.infected[0], calamity.infected_count) = (plane, 1);
                match case {
                    0 => {
                        world.calamities[0] = calamity;
                        assert!(world.begin_warp(0), "caught");
                    }
                    1 => world.end_displacement(&calamity, &TIME_WARP),
                    _ => world.freeze(index, true),
                }
                let after = *world.unit(plane).unwrap();
                assert_eq!((after.action, after.goal.is_some()), (CIRCLE, false), "case {case}");
                assert_eq!(after.waypoints_left(), before.waypoints_left(), "its path kept");
                assert_eq!(after.frozen, case != 1, "frozen, or let go");
                world.lift(index);
                assert_eq!(world.unit(plane).unwrap().waypoints_left(), 0, "lifted, without it");
            });
        }
        let mut fixture = fixture(TIME_WARP);
        let mut world = fixture.world(5);
        let walker = world.spawn(2, 2, 4.5, 5.5, None).unwrap();
        world.order_move(2, walker, (7, 5));
        let index = world.index_of(walker).unwrap();
        world.freeze(index, true);
        assert_eq!(world.unit(walker).unwrap().waypoints_left(), 0, "a walker stops");
    }

    /// A flier Time Warp puts back stands as high above the ground where it lands as it did
    /// where it was lifted (004acf7d records the height, 004acda7 adds it to the new ground's); a
    /// walker, and a submarine whatever its depth, stands on the ground.
    #[test]
    fn time_warp_puts_a_flier_back_at_its_height() {
        // A helicopter, a submarine and a walker.
        for (unit_class, height) in [(17, 2.25), (crate::submerged::SUBMARINE, 0.0), (5, 0.0)] {
            let flies = unit_class == 17;
            let mut fixture = fixture(TIME_WARP);
            // Ground that rises a quarter a tile along x.
            #[allow(clippy::cast_precision_loss, reason = "a small map")]
            fixture.shape(|x, _| x as f32 * 0.25);
            fixture.classes[2].unit_class = unit_class;
            let mut world = fixture.world(5);
            let id = world.spawn(2, 2, 4.5, 5.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let ground = |world: &World<'_>, x, y| world.map().height_at(x, y).unwrap();
            let lifted = ground(&world, 4.5, 5.5);
            world.units[map(index)].z = lifted + if unit_class == 5 { 0.0 } else { 2.25 };
            let mut calamity = Calamity { home: (7.0, 5.0), ..Calamity::default() };
            (calamity.infected[0], calamity.infected_count) = (id, 1);
            for _ in 0..50 {
                world.warp(&mut calamity, &TIME_WARP);
            }
            let back = *world.unit(id).unwrap();
            assert!(calamity.returned && !back.held, "back on the map");
            assert_eq!(back.tile(), (7, 5), "on the tile recorded");
            let under = ground(&world, back.x, back.y);
            assert!(under > lifted, "on higher ground");
            assert_eq!(back.z, under + height, "unit class {unit_class}, flies: {flies}");
        }
    }

    /// A tank Time Warp lifts off a slope comes back facing the yaw read back from its tilted
    /// transformation (`ConvertToOrientation` at 004acf8c, set level by 004acc75), which pitched
    /// and rolled at once is not the one it had: NeoEE's 0500031b of deathmatch 1154, back at
    /// 19,462, set off a little to the side at 19,502. A save in between keeps it, and on level
    /// ground the yaw is its own.
    #[test]
    fn time_warp_puts_a_tank_back_facing_as_it_leaned() {
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let hill: fn(u32, u32) -> f32 = |x, y| (x + 2 * y) as f32 * 0.25;
        let flat: fn(u32, u32) -> f32 = |_, _| 0.0;
        let cases = [
            (5, flat, -2.0f32, false),
            (5, hill, -2.0, true),
            (5, hill, 0.7, true),
            (3, flat, 0.7, true),
            (4, flat, 0.7, false),
        ];
        for (unit_class, ground, yaw, leans) in cases {
            let mut fixture = fixture(TIME_WARP);
            fixture.shape(ground);
            fixture.classes[2].tilts = (true, true);
            fixture.classes[2].unit_class = unit_class;
            let mut world = fixture.world(5);
            let id = world.spawn(2, 2, 4.5, 5.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.units[map(index)].yaw = yaw;
            if unit_class == 3 {
                // An airplane pitched and banked, which goes on by its own yaw.
                world.units[map(index)].held_tilt = Some((0.3, 0.3));
            }
            if unit_class == 4 {
                // A ship in the middle of its bob, far steeper than any bobs.
                world.units[map(index)].attitude.pitch = 0.5;
            }
            let unit = *world.unit(id).unwrap();
            let lean = crate::exit_spot::facing_back(&world.placement(&unit));
            assert_eq!((lean - yaw).abs() > 0.01, leans, "{lean} for {yaw}");
            let mut calamity = Calamity { home: (7.0, 5.0), ..Calamity::default() };
            (calamity.infected[0], calamity.infected_count) = (id, 1);
            for _ in 0..50 {
                world.warp(&mut calamity, &TIME_WARP);
                assert!(!calamity.cracked || calamity.delay == lean, "recorded at the lift");
            }
            let back = *world.unit(id).unwrap();
            assert!(calamity.returned && !back.held, "back on the map");
            if unit_class == 3 {
                assert_eq!(back.kept_yaw, Some(yaw), "steering by the orientation it kept");
                assert_eq!(back.yaw, lean, "its transformation the one written");
                assert_eq!(back.held_tilt, Some((0.0, 0.0)), "level");
                continue;
            }
            assert_eq!(back.yaw, lean, "facing as it leaned");
            if unit_class == 4 {
                assert_eq!(back.attitude.pitch, 0.0, "level, for a save at once");
                world.remove_bob(index);
                assert_eq!(world.unit(id).unwrap().yaw, lean, "a stop reads the yaw written");
                continue;
            }
            assert_eq!(world.land_tilt(&back), (0.0, 0.0), "level");
        }
    }

    /// The height recorded at the lift is the unit's less the ground's as `GetMeshZ` leaves it
    /// on the stack (004acf74), rounded once (004acf7d): on ground that rises 0.3 a tile, a
    /// point where rounding the ground first gives 0x400094cc.
    #[test]
    fn the_lifted_height_is_rounded_once() {
        let mut fixture = fixture(TIME_WARP);
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        fixture.shape(|x, _| x as f32 * 0.3);
        let mut world = fixture.world(5);
        let id = world.spawn(2, 2, 4.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = &mut world.units[map(index)];
        (unit.x, unit.y, unit.z) = (4.500_976_6, 5.765_625, 3.359_375);
        let mut calamity = Calamity { home: (7.0, 5.0), ..Calamity::default() };
        (calamity.infected[0], calamity.infected_count) = (id, 1);
        for _ in 0..50 {
            world.warp(&mut calamity, &TIME_WARP);
        }
        assert!(calamity.cracked, "lifted");
        assert_eq!(calamity.height.to_bits(), 0x4000_94cd, "one rounding");
    }

    /// A second warp whose time to lift comes while another has the unit off the map is over at
    /// once (`TimeWarpLiftOut_004ace89`: `+0x1c` −10000 sets `+0x7c` −1), and its end thaws the
    /// unit there (004ac93d asks only for hit points); the first still brings it home.
    #[test]
    fn a_second_warp_ends_when_its_unit_is_away() {
        let mut fixture = fixture(TIME_WARP);
        let mut world = fixture.world(5);
        let id = world.spawn(2, 2, 6.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.set_frozen(index, true);
        let mut first = Calamity { home: (6.0, 5.0), ..Calamity::default() };
        (first.infected[0], first.infected_count) = (id, 1);
        let mut second = first;
        for _ in 0..10 {
            world.warp(&mut first, &TIME_WARP);
        }
        assert!(world.unit(id).unwrap().held && !first.ended, "away at 500 ms");
        for _ in 0..10 {
            assert!(!second.ended, "waiting");
            world.warp(&mut second, &TIME_WARP);
        }
        assert!(second.ended && second.over(&TIME_WARP), "it lost its unit");
        world.end_displacement(&second, &TIME_WARP);
        let away = *world.unit(id).unwrap();
        assert!(away.held && !away.frozen, "thawed off the map");
        for _ in 10..50 {
            world.warp(&mut first, &TIME_WARP);
        }
        let home = *world.unit(id).unwrap();
        assert_eq!((home.held, home.tile()), (false, (6, 5)), "the first brings it home");
    }

    /// A unit killed before it is lifted ends its time warp at once, and nothing comes back.
    #[test]
    fn time_warp_ends_with_its_unit() {
        let mut fixture = fixture(TIME_WARP);
        let mut world = fixture.world(5);
        // Casts need the tile explored (`CanCast` 004a8952).
        world.set_sees_all(1, true);
        world.set_war(1, 2, true);
        let caster = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let victim = world.spawn(2, 2, 6.5, 5.5, None).unwrap();
        world.players[1].researched[0] |= 1 << (world.techs().len() - 1);
        let tile = (6, 5);
        order(&mut world, Action::CastOn { unit: caster, tech: 9900, target: victim, tile });
        world.step();
        assert_eq!(world.calamities().len(), 1, "cast");
        let index = world.index_of(victim).unwrap();
        // Frozen, it takes no damage (`TakeDamage` 006172bc), but a kill still ends it.
        world.harm(index, 1000, caster);
        assert!(world.unit(victim).unwrap().alive, "the warp's unit is invulnerable");
        world.remove(index);
        world.step();
        assert!(world.calamities().is_empty(), "ended with its unit");
        assert!(!world.unit(victim).unwrap().held, "it died where it stood");
    }

    /// A citizen lifted off the map while it was bound for a transport, and one lifted while it
    /// was to let passengers out, survive a save as they are, with what they had begun.
    #[test]
    fn a_unit_lifted_while_boarding_survives_a_save() {
        use crate::transport::Ferry;
        let (mut first, mut second) = (fixture(TIME_WARP), fixture(TIME_WARP));
        let mut world = first.world(5);
        let transport = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let states = [Ferry::Boarding { transport }, Ferry::from_words(4, 3).unwrap()];
        let passengers = [5.5, 7.5].map(|x| world.spawn(1, 2, x, 7.5, None).unwrap());
        world.step();
        for (id, ferry) in passengers.into_iter().zip(states) {
            let index = world.index_of(id).unwrap();
            world.units[crate::map::index(index)].ferry = ferry;
            world.lift(index);
            let lifted = world.unit(id).unwrap();
            assert!(lifted.held && lifted.ferry == ferry, "off the map, its state kept");
        }
        let mut bytes = vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &world);
    }
}

//! Turning to a location goal's facing (`EEUGLocation+0x2c`, required by `+0x31`;
//! `notes/actions.md` 2.1): TurnToUnitFacing (9006) and the two conditions the movement script
//! asks there, `anyof(UnitFacingNotRequired,CompletedUnitFacing) true(ReacquireGoal)`.
//!
//! `EEUGHealUnit` derives from `EEUGLocation` (its RTTI) and its constructor (00612a8a) gives the
//! base a facing of 0, not required. So a healer's goal is a location wherever the original
//! casts to one (the models' physics action 5) or asks the goal's hook (00612e35), and is none
//! where it tests the goal's type (`+5 == 1`, 0061b3fc: TurnToUnitFacing's entry).
//!
//! - **UnitFacingNotRequired** (9014, `EEUGLocation::EvaluateCondition` 006153a3): under a
//!   location goal, true when its facing is not required or goal queue 0 holds more than the
//!   head (`*(u+0x94)+0x14 > 1`); every other goal answers true (`EEUnitGoal` 0062871e).
//! - **CompletedUnitFacing** (9015, `EEUGLocation::CompletedUnitFacing` 00614f52, read from the
//!   disassembly): the yaw read back from the transformation (`UMArcTan2(-x, y)` of its
//!   forward axis, left on the stack) less the facing, wrapped once by 2π against ±π, within
//!   1° (`DAT_00831e5c`) either side; when it is, the orientation is set to the facing with no
//!   pitch or roll and committed. Any other goal does not answer it (false). A helicopter's
//!   kept orientation (`+0x188`) is not set, and the turn its physics action still makes that
//!   tick starts from it, not from the facing.
//! - **TurnToUnitFacing's entry** (0061b3f2): under a location goal whose facing is completed
//!   (the test above, snapping), nothing; otherwise physics action 5 and the walk animation.
//!   The facing is tested whether it is required or not, so a unit reaching a goal of facing 0
//!   at rest turns toward 0 for the tick before UnitFacingNotRequired moves it on.
//! - **Physics action 5** (`EEPMLand::TurnToFacing` 0054e0f1, `EEPMNaval::TurnToFacing`
//!   005501e0, `EEPMHelicopter::TurnToFacing` 0054d5f5): under a location goal, at rest (speed
//!   `+0x238` exactly 0), the yaw read back is turned toward the facing by `Turn_00548266`
//!   without its facing flag: the rate stored, the pitch and roll rates cleared, the yaw set
//!   (a ship then bobs). Still moving, the stop (slot 19). Under any other goal, nothing.
//!
//! The land model's terrain pitch and roll after the turn (class `+0x5f3`, `+0x5f4`) are
//! sampled along the level transformation at the unit's point (0054e227, 0054e23f), which
//! `World::placement` derives; the yaw is read back through that pitch
//! (`World::held_heading`). The helicopter turns its held yaw read back through the orientation
//! it shows, as its other turns do (`crate::hover`).

use super::{Facing, Target};
use crate::physics::Model;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// One degree in radians (`DAT_00831e5c`).
const DEGREE: f32 = f32::from_bits(0x3c8e_fa35);
/// The original's π (`DAT_00828020`) and 2π (`DAT_00828018`).
const PI: f32 = f32::from_bits(0x4049_0fdb);
const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);

const _: () = assert!(DEGREE > 0.0174 && DEGREE < 0.0175, "a degree");
const _: () = assert!(TWO_PI == core::f32::consts::TAU, "a turn");

/// The facing of `unit`'s head goal, when it casts to `EEUGLocation`: a location's, or a heal
/// goal's 0, not required (00612a8a).
pub(crate) fn location_facing(unit: &Unit) -> Option<Facing> {
    let facing = match unit.goal.target {
        Target::Location { facing, .. } => Some(facing),
        Target::Heal { .. } => Some(Facing::NONE),
        _ => None,
    };
    assert!(facing.is_none() || unit.goal.is_some(), "a goal");
    facing
}

impl World<'_> {
    /// UnitFacingNotRequired (9014) as the head goal answers it: a location by its facing, every
    /// other goal true. Without a goal nobody does, and the unit class's own switch (0061b677)
    /// has no case for it: false. A carrier whose airplanes have orders and which has none
    /// itself so stays open (`aircraft carrier.tai`, AirportOpen).
    pub(super) fn facing_not_required(&self, unit: &Unit) -> bool {
        let not_required = match location_facing(unit) {
            Some(facing) => !facing.required || !unit.queued.is_empty(),
            None => unit.goal.is_some(),
        };
        assert!(
            not_required || !unit.goal.is_some() || unit.queued.is_empty(),
            "a queue moves the unit on"
        );
        assert!(
            not_required
                || !unit.goal.is_some()
                || location_facing(unit).is_some_and(|f| f.required)
        );
        not_required
    }

    /// Whether TurnToUnitFacing's entry finds unit `index`'s facing completed (0061b3f2), which
    /// snaps it: asked only of a goal of a location's own type (`+5 == 1`), so not of a healer's.
    pub(crate) fn enters_faced(&mut self, index: u32) -> bool {
        let unit = &self.units()[crate::map::index(index)];
        assert_eq!(unit.action, super::action::TURN_TO_UNIT_FACING, "its entry");
        let location = matches!(unit.goal.target, Target::Location { .. });
        let faced = location && self.completed_unit_facing(index);
        assert!(!faced || location, "a location's");
        faced
    }

    /// CompletedUnitFacing (00614f52) for unit `index`: under a location goal, whether its yaw
    /// is within a degree of the facing, the yaw then set to the facing; false under any other.
    pub(crate) fn completed_unit_facing(&mut self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let Some(facing) = location_facing(&unit) else { return false };
        let facing = facing.yaw();
        // Read back through the pitch the transformation holds, unrounded.
        let heading = self.unrounded_held_heading(&unit);
        let mut difference = heading - facing;
        if difference < -PI {
            difference = difference + TWO_PI;
        } else if difference > PI {
            difference = difference - TWO_PI;
        }
        let completed = (-f64::from(DEGREE)..=f64::from(DEGREE)).contains(&difference.double());
        if completed {
            let class = self.class_of(&unit);
            let tilts = crate::models::leans(class);
            let hovers = crate::physics::model(class.unit_class) == Model::Helicopter;
            let snapped = self.unit_mut(index);
            // Only the transformation is set. A helicopter's kept orientation (`+0x188`) stays,
            // and its physics action 5, which this tick still runs, turns on from that one
            // (0054d699), so the snap does not last (`crate::hover`).
            if hovers {
                snapped.kept_yaw = Some(unit.kept_yaw.unwrap_or(unit.yaw));
            }
            snapped.yaw = facing;
            // `SetOrientationYPR(facing, 0, 0)`: level until its next move or turn.
            snapped.held_tilt = (tilts.0 || tilts.1 || hovers).then_some((0.0, 0.0));
            self.commit_level(index);
            self.tile_on_middle(index);
        }
        assert!(!completed || self.units()[crate::map::index(index)].yaw == facing, "snapped");
        assert!(difference.double().is_finite(), "headings are finite");
        completed
    }

    /// Building `index` has its transformation committed where it stands
    /// (`CommitTransformation_005f043b`): its tile becomes the one its position floors to, as
    /// any unit's does, though a building of two tiles or more was placed with its footprint's
    /// low corner there. `EEUnit::SetTile` (00616f9d) then takes it off the tiles it was listed
    /// on and lists it on the square whose low corner is its middle, half its side on, and moves
    /// its sight as far. So a Fortress ordered to unload where it stands, which walks to its own
    /// middle, shuts other tiles from then on (branch 12 of deathmatch 1155 in `cargo oracle
    /// branch`, tick 9627). A second commit changes nothing, nor does the first of a building that
    /// keeps that tile already, one of an even side half a tile off the grid, as some of the
    /// campaigns' stand: `SetTile` returns at once for the tile it has.
    pub(crate) fn tile_on_middle(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let size = self.class_of(&unit).tile_size;
        if size < 2 || unit.tile_on_middle || !crate::units::is_building(self.class_of(&unit)) {
            return;
        }
        if unit.kept_corner(size) == unit.tile() {
            return;
        }
        assert!(unit.off_map.is_none(), "no flier");
        let from = self.sight_tile(&unit);
        let disk = self.sight_mode(&unit) == Some(crate::sight::Sight::Disk);
        if !disk {
            self.sight(index, false);
        }
        let blocked = self.blocker_of(index);
        self.unit_mut(index).tile_on_middle = true;
        self.moved(index);
        // Its height is the transformation's own, a little over the ground, not read again.
        self.unit_mut(index).z = unit.z;
        self.blocking_changed(index, blocked);
        if disk {
            self.move_sight(index, from);
        } else {
            self.sight(index, true);
        }
        let unit = &self.units()[crate::map::index(index)];
        assert_eq!(self.anchor(unit), unit.tile(), "its middle's");
    }

    /// Physics action 5 at rest under a location goal (the module's notes): one tick of the
    /// turn controller from the yaw read back toward the goal's facing.
    pub(crate) fn turn_to_goal_facing(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Some(facing) = location_facing(&unit) else { return };
        assert_eq!(unit.speed, 0.0, "at rest");
        let heading = self.held_heading(&unit);
        let (yaw, yaw_rate) = self.turn_from(&unit, heading, facing.yaw());
        let turned = self.unit_mut(index);
        (turned.yaw, turned.yaw_rate) = (yaw, yaw_rate);
        turned.held_tilt = None;
        assert!(turned.yaw.is_finite() && turned.yaw_rate.is_finite(), "a turn");
        self.commit_level(index);
    }

    /// `Turn_00548266` without its facing flag, from the yaw `heading` read back toward
    /// `desired`: the new yaw and rate. A class with no angular acceleration or speed turns at
    /// once, as the walk's turn does.
    pub(crate) fn turn_from(&self, unit: &Unit, heading: f32, desired: f32) -> (f32, f32) {
        let class = self.class_of(unit);
        let error = crate::motion::heading_error(heading, desired);
        let instant = class.maximum_angular_velocity <= 0.0 || class.angular_acceleration <= 0.0;
        let from = Unit { yaw: heading, ..*unit };
        let turned = if instant {
            ((X87::load(heading) + error).store(), 0.0)
        } else {
            self.turn(&from, error)
        };
        assert!(turned.0.is_finite(), "a yaw");
        assert!(turned.1.abs() <= self.most_turn_rate(unit) + 1.0e-5, "the fastest it may turn");
        turned
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::{Goal, Point, action};
    use super::*;
    use crate::world::tests::Fixture;

    /// Runs `body` with a fighter (class 1, turning at up to 2 rad/s with 4 rad/s²) of player
    /// 1 at (10.5, 10.5) facing yaw 0, whose goal is a location there facing `facing`.
    fn with_goal(facing: Facing, body: impl FnOnce(&mut World<'_>, u32)) {
        let mut fixture = Fixture::sized(16);
        let class = &mut fixture.classes[1];
        (class.angular_acceleration, class.maximum_angular_velocity) = (4.0, 2.0);
        class.acceleration = 1.0;
        let mut world = fixture.world(4);
        let id = world.spawn(1, 1, 10.5, 10.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let point = Point::exact(10.5, 10.5, 0.0);
        let target = Target::Location { x: 10, y: 10, point, facing };
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        world.unit_mut(index).yaw = 0.0;
        body(&mut world, index);
    }

    /// A required facing is required until a goal waits behind it; a facing not required, or
    /// another goal, never is.
    #[test]
    fn a_required_facing_holds_the_unit_until_a_goal_waits() {
        with_goal(Facing::new(1.0, true), |world, index| {
            let unit = world.units()[crate::map::index(index)];
            assert!(!world.facing_not_required(&unit));
            let behind = Goal { target: Target::location(12, 12), player: true, attempts: 0 };
            world.append_goal(index, behind);
            let unit = world.units()[crate::map::index(index)];
            assert!(!unit.queued.is_empty(), "a goal waits");
            assert!(world.facing_not_required(&unit));
        });
        with_goal(Facing::new(1.0, false), |world, index| {
            let unit = world.units()[crate::map::index(index)];
            assert!(world.facing_not_required(&unit));
        });
    }

    /// A unit with no goal is asked by nobody (0061b677 has no case 0x2336): false, whatever it
    /// is, where any goal but a location answers true.
    #[test]
    fn a_unit_without_a_goal_answers_no_facing() {
        with_goal(Facing::NONE, |world, index| {
            world.unit_mut(index).goal = Goal::default();
            let unit = world.units()[crate::map::index(index)];
            assert!(!world.facing_not_required(&unit), "no goal, no answer");
            assert!(!world.completed_unit_facing(index), "nor completed");
            let target = Target::Ground { x: 3, y: 4, point: Point::exact(3.5, 4.5, 0.0) };
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
            let unit = world.units()[crate::map::index(index)];
            assert!(world.facing_not_required(&unit), "any goal but a location");
        });
    }

    /// A building facing its goal's 0, as a Fortress that unloads where it stands is, has its
    /// tile moved from its footprint's low corner to the one its middle is on (005f043b,
    /// 00616f9d), and the square it shuts and its sight with it: the ground it leaves is open,
    /// its position and height stay, a second commit changes nothing, and a save keeps it. In
    /// NeoEE's own dump (deathmatch 1155, branch 12, tick 9627) a two-tile building of middle
    /// (113, 61) has tile (113, 61), where it was placed at (112, 60).
    #[test]
    fn a_building_that_faces_its_goal_takes_its_middle_tile() {
        let mut fixture = Fixture::sized(16);
        (fixture.classes[4].line_of_sight, fixture.classes[4].blocks) = (3.0, true);
        let mut world = fixture.world(4);
        let id = world.spawn(1, 4, 15.5, 15.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let point = Point::exact(15.5, 15.5, 0.0);
        let target = Target::Location { x: 15, y: 15, point, facing: Facing::NONE };
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        world.unit_mut(index).yaw = 0.0;
        let before = *world.unit(id).unwrap();
        assert_eq!(world.anchor(&before), (14, 14), "its low corner");
        let seen = |world: &World<'_>, x, y| world.map().visibility(1, x, y) >= 2;
        assert!(seen(&world, 12, 15) && !seen(&world, 19, 16), "round its middle");
        assert!(!world.map().blocked(17, 17, false), "past its footprint");
        for commit in 0..2 {
            assert!(world.completed_unit_facing(index), "faced, commit {commit}");
            let after = *world.unit(id).unwrap();
            assert_eq!(world.anchor(&after), (15, 15), "its middle's tile");
            assert_eq!((after.x, after.y, after.z), (before.x, before.y, before.z), "it stands");
            assert_eq!(world.footprint(&after), ((15, 15), 3), "the square it shuts");
            assert!(!seen(&world, 12, 15) && seen(&world, 19, 16), "its sight a tile on");
            let shut = |x, y| world.map().blocked(x, y, false);
            assert!(!shut(14, 14) && shut(15, 15) && shut(17, 17), "open ground behind it");
        }
        world.check_anchors();
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        crate::save::load(&mut world, &bytes[..length]).unwrap();
        let loaded = *world.unit(id).unwrap();
        assert!(loaded.tile_on_middle, "saved");
        assert_eq!(world.anchor(&loaded), (15, 15), "with its tile");
        world.sight(index, false);
        assert!(!seen(&world, 19, 16) && !seen(&world, 16, 16), "its sight is taken up whole");
    }

    /// A two-tile building half a tile off the grid keeps the tile its middle is on from the
    /// first, so a commit moves nothing (00616f9d returns at once): its anchor, the square it
    /// shuts and its sight stay. The campaigns place such buildings (the battle of Hastings,
    /// 0x020001ba at 74.5, 91.5), and a load took them for moved ones.
    #[test]
    fn a_building_off_the_grid_has_its_middle_tile_already() {
        let mut fixture = Fixture::sized(16);
        (fixture.classes[4].line_of_sight, fixture.classes[4].tile_size) = (3.0, 2);
        let mut world = fixture.world(4);
        let id = world.spawn(1, 4, 15.5, 15.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let before = *world.unit(id).unwrap();
        let seen = |world: &World<'_>| {
            (0..32).map(|at| world.map().visibility(1, at, 15)).collect::<std::vec::Vec<_>>()
        };
        let sight = seen(&world);
        assert_eq!(world.anchor(&before), before.tile(), "the tile its middle is on");
        world.tile_on_middle(index);
        let after = *world.unit(id).unwrap();
        assert!(!after.tile_on_middle, "no other tile");
        assert_eq!(world.footprint(&after), world.footprint(&before), "the same square");
        assert_eq!(seen(&world), sight, "the same sight");
    }

    /// Within a degree the facing is completed and the yaw snaps to it; beyond, it is not and
    /// the yaw is kept; a facing a full turn away counts as the same heading.
    #[test]
    fn the_facing_is_completed_within_a_degree() {
        for (facing, yaw, completed) in
            [(0.5, 0.49, true), (0.5, 0.47, false), (3.1, -3.18, true), (0.0, 0.02, false)]
        {
            with_goal(Facing::new(facing, true), |world, index| {
                world.unit_mut(index).yaw = yaw;
                assert_eq!(world.completed_unit_facing(index), completed, "{facing} {yaw}");
                let now = world.units()[crate::map::index(index)].yaw;
                assert_eq!(now, if completed { facing } else { yaw });
            });
        }
    }

    /// A heal goal is a location of facing 0 to physics action 5 (`EEUGHealUnit` derives from
    /// `EEUGLocation`, which 0054e0f1 casts to): a healer whose waypoints ran out brakes in
    /// TurnToUnitFacing (battle 2, medic 0x020000fa, ticks 2301 and 2302: speed 0.25, 0.2, 0.15),
    /// then at rest turns toward 0. The entry reads the goal's type, so it snaps nothing.
    #[test]
    fn a_healer_out_of_waypoints_brakes_and_turns_to_facing_0() {
        with_goal(Facing::NONE, |world, index| {
            let id = world.units()[crate::map::index(index)].id;
            let goal =
                Goal { target: Target::Heal { id, elapsed: 0, place: [0; 3] }, ..Goal::default() };
            (world.unit_mut(index).goal, world.unit_mut(index).yaw) = (goal, 0.01);
            world.enter(index, action::TURN_TO_UNIT_FACING);
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(unit.physics, super::super::physics::Physics::TurnToFacing);
            assert_eq!(unit.yaw, 0.01, "not snapped by the entry");
            (world.unit_mut(index).speed, world.unit_mut(index).yaw) = (0.25, 1.0);
            world.physics_action(index);
            let braked = world.units()[crate::map::index(index)];
            assert!(braked.speed < 0.25, "it brakes: {}", braked.speed);
            (world.unit_mut(index).speed, world.unit_mut(index).yaw_rate) = (0.0, 0.0);
            let before = world.units()[crate::map::index(index)].yaw;
            world.physics_action(index);
            assert!(world.units()[crate::map::index(index)].yaw < before, "toward 0");
        });
    }

    /// Entering TurnToUnitFacing short of a required facing sets physics action 5; at rest the
    /// unit then turns toward the facing by its turn controller, tick by tick, until the
    /// condition completes it and the script moves on.
    #[test]
    fn a_unit_at_rest_turns_to_its_goals_facing() {
        with_goal(Facing::new(1.0, true), |world, index| {
            world.enter(index, action::TURN_TO_UNIT_FACING);
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(unit.physics, super::super::physics::Physics::TurnToFacing);
            let mut last = unit.yaw;
            for _ in 0..40 {
                world.physics_action(index);
                let yaw = world.units()[crate::map::index(index)].yaw;
                // The yaw read back through the tables may sit a hair behind the last.
                assert!(yaw >= last - 1.0e-3, "turning toward 1 from 0: {yaw}");
                last = yaw;
            }
            assert!((last - 1.0).abs() < DEGREE, "turned to the facing: {last}");
            assert!(world.completed_unit_facing(index));
            assert_eq!(world.units()[crate::map::index(index)].yaw, 1.0, "snapped");
        });
    }

    /// Already facing it, the entry leaves the physics action as it was.
    #[test]
    fn a_completed_facing_keeps_the_physics_action() {
        with_goal(Facing::new(0.0, true), |world, index| {
            let before = world.units()[crate::map::index(index)].physics;
            world.enter(index, action::TURN_TO_UNIT_FACING);
            assert_eq!(world.units()[crate::map::index(index)].physics, before);
        });
    }

    /// Seeded facings and yaws: a yaw within three quarters of a degree of the facing, either
    /// side, completes it and snaps; one beyond a degree and a half does not and is kept. The
    /// facings stay clear of the wrap at plus and minus pi, which the existing test pins.
    #[test]
    fn the_degree_is_the_edge_of_a_completed_facing() {
        let mut rng = crate::seeded::Seeded::new(11);
        let degree = DEGREE;
        for _ in 0..80 {
            let facing = rng.float(-3.0, 3.0);
            let sign = if rng.below(2) == 0 { 1.0 } else { -1.0 };
            for (offset, completed) in [(0.75 * degree, true), (1.5 * degree, false)] {
                let yaw = facing + sign * offset;
                with_goal(Facing::new(facing, true), |world, index| {
                    world.unit_mut(index).yaw = yaw;
                    assert_eq!(world.completed_unit_facing(index), completed, "{facing} {yaw}");
                    let now = world.units()[crate::map::index(index)].yaw;
                    assert_eq!(now, if completed { facing } else { yaw }, "{facing} {yaw}");
                });
            }
        }
    }

    /// Only a location goal answers: under any other goal the facing is never completed, never
    /// required, and the turn does nothing.
    #[test]
    fn other_goals_have_no_facing() {
        with_goal(Facing::new(1.0, true), |world, index| {
            world.unit_mut(index).goal.target =
                Target::Ground { x: 3, y: 4, point: Point::exact(3.5, 4.5, 0.0) };
            world.unit_mut(index).yaw = 1.0;
            assert!(!world.completed_unit_facing(index), "another goal has no facing");
            let unit = world.units()[crate::map::index(index)];
            assert!(location_facing(&unit).is_none());
            assert!(world.facing_not_required(&unit), "every other goal answers true");
            assert_eq!(unit.yaw, 1.0, "left as it was");
            let before = world.units()[crate::map::index(index)];
            world.turn_to_goal_facing(index);
            assert_eq!(world.units()[crate::map::index(index)], before, "no turn");
        });
    }

    /// A rate left from a faster group (three radians a second, where the class's top is two)
    /// is braked a tick at a time, not cut, on the side it turns from (005484d9): it stays above
    /// the class's top for a while, at rest and in place alike, and that ends no game.
    #[test]
    fn a_rate_left_from_a_faster_group_is_braked() {
        with_goal(Facing::new(-1.0, true), |world, index| {
            world.unit_mut(index).yaw_rate = 3.0;
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(world.most_turn_rate(&unit), 3.0, "what it holds, above its class's");
            let (_, rate) = world.turn_from(&unit, 0.0, -1.0);
            assert!(rate > 2.0 && rate < 3.0, "braked by a tick: {rate}");
            world.turn_toward(index, (20.5, 10.5));
            let unit = world.units()[crate::map::index(index)];
            assert!(unit.yaw_rate > 2.0 && unit.yaw_rate < 3.0, "in place too: {}", unit.yaw_rate);
        });
    }

    /// A unit standing exactly on the point it turns toward still turns, to a quarter turn:
    /// `UMArcTan2` (`lle` 1007debb) answers π/2 for no direction, and `UpdateYaw` (005484d9)
    /// tests nothing before it asks.
    #[test]
    fn a_unit_on_the_point_turns_to_a_quarter_turn() {
        with_goal(Facing::new(0.0, true), |world, index| {
            for _ in 0..200 {
                world.turn_toward(index, (10.5, 10.5));
            }
            let unit = world.units()[crate::map::index(index)];
            let quarter = core::f32::consts::FRAC_PI_2;
            assert!((unit.yaw - quarter).abs() < 1.0e-3, "turned: {}", unit.yaw);
            assert_eq!((unit.x, unit.y), (10.5, 10.5), "in place");
        });
    }

    /// A class with no turn acceleration or no top rate turns at once: the heading plus the
    /// shortest error, so the yaw is the desired one up to a whole turn and the rate 0; a class
    /// that turns by a rate never leaves its top rate. Seeded headings and goals.
    #[test]
    fn a_turn_is_instant_or_bounded_by_the_class() {
        let mut rng = crate::seeded::Seeded::new(23);
        for _ in 0..40 {
            let (heading, desired) = (rng.float(-3.0, 3.0), rng.float(-3.0, 3.0));
            with_goal(Facing::new(desired, true), |world, index| {
                let unit = world.units()[crate::map::index(index)];
                let (yaw, rate) = world.turn_from(&unit, heading, desired);
                assert!(yaw.is_finite() && rate.is_finite());
                assert!(rate.abs() <= 2.0 + 1.0e-5, "the class's top rate: {rate}");
            });
            let mut fixture = Fixture::sized(16);
            (
                fixture.classes[1].angular_acceleration,
                fixture.classes[1].maximum_angular_velocity,
            ) = (0.0, 0.0);
            let mut world = fixture.world(4);
            let id = world.spawn(1, 1, 10.5, 10.5, None).unwrap();
            let unit = *world.unit(id).unwrap();
            let (yaw, rate) = world.turn_from(&unit, heading, desired);
            let difference = (yaw - desired).rem_euclid(core::f32::consts::TAU);
            let near = !(1.0e-4..=core::f32::consts::TAU - 1.0e-4).contains(&difference);
            assert!(near, "{heading} to {desired}: {yaw}");
            assert_eq!(rate, 0.0, "no rate to keep");
        }
    }
}

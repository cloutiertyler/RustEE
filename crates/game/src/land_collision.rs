//! A scripted land unit's static collision (`notes/movement.md` 3.1, `EEPMLand::
//! ResolveStaticCollision` 0054e275, class slot 21), which its step (`EEPMLand::UpdateMovement`
//! 0054d7ae) and its stop (`EEPMLand::UpdateStop` 0054de35) move through.
//!
//! The proposed point is the unit's position plus the tick's step, each component stored. The
//! tile under it is tried ([`World::may_step_by_land`]: the unit's own tile always lets it in; else
//! the tile's class, the edge lines, the objects listed there, of which a building still to be
//! finished refuses nobody, and a diagonal step's corners):
//!
//! 1. no tile under the point (off the grid): the step is undone, `point − step`, and that is
//!    all;
//! 2. let in: the point stands;
//! 3. refused with an object looked at (the walk over the tile's objects keeps the last it read,
//!    `local_18`: the first that refuses, else the tile's last) and the unit's next waypoint
//!    (`GetTopWaypoint_005ec69d`) on that tile: the object is the waypoint's blocker
//!    (`SetWaypointBlocker`), the order code `+0x330` becomes 2 and the step is undone, the
//!    blocked time left alone; the waypoint stays (its condition and the repath take it up);
//! 4. otherwise it slides: first `x − dx` (only the step's y part), then `x + dx, y − dy` (only
//!    the x part), then `x − dx` once more (neither), each tried as above, the arithmetic chained
//!    on the stored point as the original's is (so a slide back is not always the start); a slide
//!    onto no tile ends the walk there. Any slide adds the tick's milliseconds to the blocked
//!    time `+0x248`.
//!
//! The object looked at carries over from tile to tile: a slide refused by its tile's class
//! reads no object and keeps the one before. A point let in, the first or a slide, then goes
//! through the base slot's clip to the map's diamond (`EEPhysicsModel::ResolveStaticCollision`
//! 00549ff3, `crate::edge_clip`); a point given up, refused or off the grid does not.

use crate::scalar::X87;
use crate::world::World;

/// The tries a step makes: the point and two slides (the third slide is not tried).
const TRIES_MAX: u32 = 3;

const _: () = assert!(TRIES_MAX == 3);

/// What a tile said of a point.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tried {
    /// No tile under the point.
    Off,
    /// The tile lets the unit in.
    In,
    /// The tile refuses it; the last object looked at, if any was.
    Refused(Option<u32>),
}

impl World<'_> {
    /// Where unit `index`'s step `step` to `to` ends (module docs), toward the waypoint tile
    /// `next` (a tile no map has for none). Writes the blocker, the order code and the blocked
    /// time.
    pub(crate) fn land_step(
        &mut self,
        index: u32,
        step: (f32, f32),
        to: (f32, f32),
        next: (u16, u16),
    ) -> (f32, f32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "a living unit steps");
        assert!(step.0.is_finite() && step.1.is_finite(), "a step");
        let undo =
            |(x, y): (f32, f32)| ((X87::load(x) - step.0).store(), (X87::load(y) - step.1).store());
        let waypoint = (u32::from(next.0), u32::from(next.1));
        let mut point = to;
        let mut looked = None;
        let mut slid = false;
        let mut accepted = false;
        for attempt in 0..TRIES_MAX {
            let tile = match self.land_try(&unit, point) {
                Tried::Off if attempt == 0 => return undo(point),
                Tried::Off => break,
                Tried::In => {
                    accepted = true;
                    break;
                }
                Tried::Refused(object) => {
                    looked = object.or(looked);
                    self.grid_tile(point).expect("a refused tile is on the grid")
                }
            };
            if let Some(blocker) = looked.filter(|_| tile == waypoint) {
                self.name_blocker(index, Some(blocker));
                self.unit_mut(index).order_code = crate::units::ORDER_GIVEN_UP;
                // The blocked time grows only for a slide made before (`local_5` cleared).
                slid = false;
                point = undo(point);
                break;
            }
            point = match attempt {
                1 => ((X87::load(point.0) + step.0).store(), (X87::load(point.1) - step.1).store()),
                _ => ((X87::load(point.0) - step.0).store(), point.1),
            };
            slid = true;
            if attempt == 2 {
                // The third slide is taken without a try (`goto LAB_0054e606`).
                break;
            }
        }
        if accepted {
            // The base slot's clip to the diamond, on the point let in (`local_c` unread). The
            // step is level (yaw only), so the height the clip carries is never read.
            let ([x, y, _], _) = crate::edge_clip::clip(
                self.map(),
                [point.0, point.1, unit.z],
                [step.0, step.1, 0.0],
            );
            point = (x, y);
        }
        if slid {
            let step = self.time_step().milliseconds;
            self.unit_mut(index).add_blocked(step);
        }
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        assert!(!slid || self.units()[crate::map::index(index)].blocked_ms > 0.0, "a slide counts");
        point
    }

    /// One try of the land static collision at `point` (`EEPMLand::ResolveStaticCollision`'s
    /// loop body): the tile's answer and, refused by an object or a corner, the object looked at
    /// last ([`World::static_blocker`]). A tile its class or an edge line refuses reads none.
    fn land_try(&self, unit: &crate::units::Unit, point: (f32, f32)) -> Tried {
        let Some(tile) = self.grid_tile(point) else { return Tried::Off };
        if self.may_step_by_land(unit, point) {
            return Tried::In;
        }
        let class = self.class_of(unit);
        let open = self.map().passable(tile.0, tile.1, &class.passes);
        let object = if open { self.land_blocker(unit, tile) } else { None };
        assert!(tile != unit.tile(), "the unit's own tile always lets it in");
        assert!(object.is_none() || open, "only an open tile's objects are read");
        Tried::Refused(object)
    }

    /// Moves unit `index` to `point` when it is on the grid; a point off it leaves the unit
    /// where it stands.
    pub(crate) fn relocate_on_grid(&mut self, index: u32, point: (f32, f32)) {
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        let side = self.map().side();
        #[allow(clippy::cast_precision_loss, reason = "a map side")]
        let side = side as f32;
        if point.0 >= 0.0 && point.1 >= 0.0 && point.0 < side && point.1 < side {
            self.relocate(index, point.0, point.1);
            let unit = &self.units()[crate::map::index(index)];
            assert!(unit.x == point.0 && unit.y == point.1, "moved there");
        }
    }
}

#[cfg(test)]
mod tests {
    //! Each test lays a land unit on the fixture's map, blocks tiles round it, and checks
    //! where `land_step` leaves it, as 0054e275 would.
    use super::*;
    use crate::world::tests::Fixture;

    const NONE: (u16, u16) = (u16::MAX, u16::MAX);

    fn less(a: f32, b: f32) -> f32 {
        (X87::load(a) - b).store()
    }

    fn more(a: f32, b: f32) -> f32 {
        (X87::load(a) + b).store()
    }

    /// A unit stepping onto an open tile takes the point and counts no blocked time.
    #[test]
    fn an_open_tile_takes_the_point() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        assert_eq!(world.land_step(index, (0.6, 0.0), (21.1, 20.5), NONE), (21.1, 20.5));
        assert_eq!(world.units()[crate::map::index(index)].blocked_ms, 0.0);
    }

    /// A refused diagonal step slides with its y part first, adding the tick to the blocked
    /// time; with every slide refused the unit keeps the chained arithmetic's end point.
    #[test]
    fn a_refused_tile_slides() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.map_mut().add_blocker((21, 21), 1, false);
        let point = world.land_step(index, (0.6, 0.6), (21.1, 21.1), NONE);
        assert_eq!(point, (less(21.1, 0.6), 21.1), "the y part only");
        assert!(world.units()[crate::map::index(index)].blocked_ms > 0.0, "a slide counts");
        world.map_mut().add_blocker((20, 21), 1, false);
        world.map_mut().add_blocker((21, 20), 1, false);
        let point = world.land_step(index, (0.6, 0.6), (21.1, 21.1), NONE);
        let x = less(more(less(21.1, 0.6), 0.6), 0.6);
        assert_eq!(point, (x, less(21.1, 0.6)), "neither part: the chain's end");
    }

    /// A building still to be finished lets a land unit step onto its ground, begun or not
    /// (class slot 21 true, `+0x340` clear at 0054e275); finished, the same building makes it
    /// slide. A push onto the site is refused either way (`IsTilePassableForUnit_0062c7c8`).
    #[test]
    fn a_site_lets_a_step_onto_its_ground() {
        let mut fixture = Fixture::sized(20);
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(3);
        let walker = world.spawn(0, 1, 21.5, 20.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let site = world.spawn(1, 4, 22.5, 20.5, None).unwrap();
        let at = world.index_of(site).unwrap();
        world.map_mut().add_blocker((22, 20), 1, false);
        let unit = world.units()[crate::map::index(index)];
        world.unit_mut(at).foundation = true;
        world.unit_mut(at).begun = true;
        assert!(!world.may_push(&unit, (22.1, 20.5)), "a push is refused");
        assert_eq!(world.land_step(index, (0.6, 0.0), (22.1, 20.5), NONE), (22.1, 20.5));
        assert_eq!(world.units()[crate::map::index(index)].blocked_ms, 0.0, "no slide");
        world.unit_mut(at).foundation = false;
        let point = world.land_step(index, (0.6, 0.0), (22.1, 20.5), NONE);
        assert!(point.0 < 22.0, "a finished building holds it");
        assert!(world.units()[crate::map::index(index)].blocked_ms > 0.0, "it slid");
    }

    /// An object on the next waypoint's tile becomes the blocker, the order code 2, and the
    /// step is undone without counting blocked time; the waypoint stays.
    #[test]
    fn an_object_on_the_next_waypoint_blocks() {
        let mut fixture = Fixture::sized(20);
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(3);
        let walker = world.spawn(0, 1, 21.5, 20.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let hall = world.spawn(1, 4, 22.5, 20.5, None).unwrap();
        let point = world.land_step(index, (-0.6, 0.0), (20.9, 20.5), (20, 20));
        assert_eq!(point, (20.9, 20.5), "an open tile");
        // The fixture's hall lists itself without the tile flags the step test reads.
        world.map_mut().add_blocker((22, 20), 1, false);
        let point = world.land_step(index, (0.6, 0.0), (22.1, 20.5), (22, 20));
        assert_eq!(point, (less(22.1, 0.6), 20.5), "undone");
        let unit = world.units()[crate::map::index(index)];
        assert_eq!((unit.blocker, unit.order_code), (Some(hall), 2), "named");
        assert_eq!(unit.blocked_ms, 0.0, "a blocker is no slide");
    }

    /// A walker that a neighbour stopped on its last waypoint (order code 8, `virtual_15`
    /// 00549179) has arrived at its next step, unless that step runs into the object on the
    /// waypoint's tile: the step names the blocker and leaves order code 2 (0054e482, 0054e497)
    /// before the arrival test reads it (006213ef, called at 0054da55), so it has not arrived
    /// and goes round (a friend's autosave, tick 5,136, a rider at a wall).
    #[test]
    fn a_waypoint_given_up_in_the_step_is_not_reached() {
        for blocked in [false, true] {
            let mut fixture = Fixture::sized(20);
            fixture.classes[4].blocks = true;
            let mut world = fixture.world(3);
            let walker = world.spawn(0, 1, 21.95, 20.5, None).unwrap();
            let index = world.index_of(walker).unwrap();
            let hall = world.spawn(1, 4, 22.5, 20.5, None).unwrap();
            if blocked {
                world.map_mut().add_blocker((22, 20), 1, false);
            }
            let unit = world.unit_mut(index);
            (unit.action, unit.order_code) = (10003, crate::units::ORDER_STOPPED);
            unit.waypoints[0] = (22, 20);
            (unit.waypoint_count, unit.waypoint_next) = (1, 0);
            unit.waypoint_lengths = crate::motion::path_lengths(unit);
            world.steer(index);
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(unit.arrived, !blocked, "blocked {blocked}");
            assert_eq!(unit.blocker, blocked.then_some(hall), "named by the step alone");
            assert_eq!(unit.order_code, if blocked { 2 } else { 8 });
        }
    }

    /// A patrol point on the next waypoint's tile, reached by a diagonal step whose corners
    /// refuse it, becomes the blocker as any object there: order code 2, the step undone and no
    /// blocked time (NeoEE, fleet game 511, tick 10,259, unit 0x0200001f).
    #[test]
    fn a_patrol_point_on_the_next_waypoint_blocks_a_refused_corner() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let group = world.new_patrol_group(1).expect("a free slot");
        assert!(world.put_patrol_point((1, group), (21, 21), None), "the group takes it");
        let point = world.patrols.points(group)[0].id;
        world.map_mut().add_blocker((20, 21), 1, false);
        world.map_mut().add_blocker((21, 20), 1, false);
        let to = world.land_step(index, (0.6, 0.6), (21.1, 21.1), (21, 21));
        assert_eq!(to, (less(21.1, 0.6), less(21.1, 0.6)), "undone, not slid");
        let unit = world.units()[crate::map::index(index)];
        assert_eq!((unit.blocker, unit.order_code), (Some(point), 2), "named");
        assert_eq!(unit.blocked_ms, 0.0, "a blocker is no slide");
    }

    /// An arrow in flight over the next waypoint's tile, when walls hold both corners of the
    /// diagonal step to it, becomes the blocker (0054e3a1, 0054e422, 005eff37): order code 2 and
    /// the step undone, where an empty tile names nobody and the unit is only held (a friend's
    /// autosave, tick 192,433: two riders so gave their attack up). It is avoided at its tile.
    #[test]
    fn an_arrow_over_the_next_waypoint_blocks_a_refused_corner() {
        for arrow in [false, true] {
            let mut fixture = Fixture::sized(20);
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.map_mut().add_blocker((20, 21), 1, false);
            world.map_mut().add_blocker((21, 20), 1, false);
            let mut shot =
                crate::shots::Shot { projectile: 2, id: 0x0100_00e7, ..Default::default() };
            world.joined = world.joined.max(1);
            (shot.source.owner, shot.activation) = (1, world.joined);
            (shot.source.x, shot.source.y) = (21.5, 21.5);
            (world.shots[0], world.shot_count) = (shot, usize::from(arrow));
            world.land_step(index, (0.6, 0.6), (21.1, 21.1), (21, 21));
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(unit.blocker, arrow.then_some(shot.id), "named, arrow {arrow}");
            assert_eq!(unit.order_code == crate::units::ORDER_GIVEN_UP, arrow, "given up");
            assert_eq!(unit.blocked_ms == 0.0, arrow, "held without a blocker");
        }
    }

    /// A step off the grid is undone, with no blocked time.
    #[test]
    fn a_step_off_the_grid_is_undone() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 0.2, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let point = world.land_step(index, (-0.6, 0.0), (-0.4, 20.5), NONE);
        assert_eq!(point, (less(-0.4, -0.6), 20.5));
        assert_eq!(world.units()[crate::map::index(index)].blocked_ms, 0.0);
    }
    /// The time a slide adds is the step's `f32` milliseconds (`EEPhysics+0x98`, 0054e654): at
    /// rate 119 a slide adds 8.403 ms, so 120 of them come to 1008.4 and not the 960 of whole
    /// milliseconds.
    #[test]
    fn a_fractional_step_is_counted_whole() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        world.set_rate(119);
        assert_eq!(world.step_milliseconds(), 8, "the units' whole timers");
        let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let step = world.time_step().milliseconds;
        let mut summed = 0.0f32;
        for _ in 0..120 {
            world.unit_mut(index).add_blocked(step);
            summed = more(summed, step);
        }
        let blocked = world.units()[crate::map::index(index)].blocked_ms;
        assert_eq!(blocked, summed, "each sum stored");
        assert!((1008.0..1009.0).contains(&blocked), "the fractions with it");
    }
}

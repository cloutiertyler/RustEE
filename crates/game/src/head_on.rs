//! The head-on rule between two large mobile units (`notes/movement.md` 3.2,
//! `EEPhysicsModel::ResolveHeadOnCollision` 00548a3c, slot 16), which `ResolveContacts`
//! (005498c4) uses instead of the overlap push when both collision radii are at least 1 and the
//! neighbour can move. Ships override the slot (`EEPMNaval::ResolveHeadOnCollision` 0054f84c)
//! with the same geometry, a wider head-on test, their own wait, and a plainer push of `B`;
//! aircraft have their own (`crate::hover`) or none.
//!
//! Each unit's facing, scaled by its radius, makes a line from its position. Where the
//! resolving unit `A`'s line crosses the neighbour `B`'s (`GE3DLine::IntersectsIn2D`, `lle`
//! 10025a93), `t` and `u` say how far along each, in radii. When `A`'s line also crosses the
//! line through `B` across `B`'s facing within half a tile of `B`, a little ahead of `A` (or
//! with `A` standing), and the two facings are within 5° of parallel, the pair is head-on:
//! `A` gives way sideways and slows. Otherwise, crossing within three quarters of a radius of
//! both, the smaller unit (or `A`, when the pair is head-on) is pushed along its own facing
//! away from the crossing, and the other is woken; equal moving units first let the one with
//! the shorter way left go first.
//!
//! Every float follows the original's x87 order (`notes/parity.md` 8): the facings are the
//! transformation's forward axes, a ship's pitched with its bob and a tilting land unit's with
//! the ground, normalized in three dimensions (`GEVector::Normalize`, 10001a71: the length a
//! double root, its reciprocal on the stack, each component stored); the angle between them is
//! `UMArcCos` of their stored dot product; the line parameters are stored once each.
//!
//! A unit whose waypoint was already given up to a blocker (order code `+0x330 = 2`,
//! `Unit::order_code`) gives up its goal here, holding still (physics action 6), and ends the
//! walk; one with order code 0 meeting a standing neighbour head-on names it its waypoint's
//! blocker (`SetWaypointBlocker` 005eff37), which ObstacleDetected then sees. The ways left are
//! the waypoints' cumulative lengths (`crate::motion::path_lengths`).

use crate::behavior::{Goal, Target, action};
use crate::physics::Model;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// Facings within this of parallel count as head-on (`DAT_0082cbe8`, 5°).
const PARALLEL: f32 = f32::from_bits(0x3db2_b8c3);
/// Line parameters under this are taken as their negation (`DAT_0082cbec`).
const CLOSE: f32 = 0.25;
/// A crossing beyond this many radii along either line is no collision (`DAT_008257b0`).
const FAR: f32 = 0.75;
/// The push's reach in radii (`DAT_00827588`, 1.25).
const REACH: f32 = 1.25;
/// A push component under this wakes nobody; also the nudge (`DAT_0082cbd8`).
const NUDGE: f32 = 0.001;
/// How long a ship that met another head-on with both standing waits, giving others the way
/// (0054fe41: `+0x320` set to the clock plus 5000 ms).
const SHIP_WAIT_MILLISECONDS: u32 = 5000;

const _: () = assert!(CLOSE < FAR && FAR < REACH, "the rule's distances in radii");
const _: () = assert!(PARALLEL > 0.0 && PARALLEL < 0.1, "about five degrees");

/// A line: a point and a direction (`GE3DLine`, flat).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Line {
    point: (f32, f32),
    direction: (f32, f32),
}

/// Where line `this` crosses line `other` (`GE3DLine::IntersectsIn2D`): the parameters along
/// each, both stored, or `None` when they are parallel. The differences, the determinant and its
/// reciprocal stay on the stack.
fn crossing(this: Line, other: Line) -> Option<(f32, f32)> {
    let dx = X87::load(this.point.0) - other.point.0;
    let dy = X87::load(this.point.1) - other.point.1;
    let (a, b) = (this.direction, other.direction);
    let determinant = X87::load(a.0) * b.1 - X87::load(b.0) * a.1;
    if determinant == 0.0 {
        return None;
    }
    let inverse = 1.0 / determinant;
    let along = ((X87::load(b.0) * dy - X87::load(b.1) * dx) * inverse).store();
    let across = ((X87::load(a.0) * dy - X87::load(a.1) * dx) * inverse).store();
    assert!(along.is_finite() || across.is_finite() || inverse.double().is_infinite());
    assert!(dx.double().is_finite() && dy.double().is_finite(), "points on the map");
    Some((along, across))
}

/// The facing of a unit at `body` (its transformation `+0x130`, [`World::placement`]): the
/// forward axis `(0, 1, 0)` through it, so the matrix's second column, pitched with a ship's bob
/// or with the ground under a class that tilts, normalized over its three components
/// (`GEVector::Normalize`, 0054f90b to 0054f933, land's 00548b08 to 00548b30).
fn facing(body: &crate::turrets::Rows) -> [f32; 3] {
    crate::turrets::normalized3([body[1], body[5], body[9]])
}

/// The angle between two facings, folded into `[0, π/2]` so opposite facings count as
/// parallel (00548b36, ships 0054f939): `UMArcCos` of the stored dot product, summed from the
/// heights' product down, and `π` less it when past a right angle, stored.
fn facing_angle(own: [f32; 3], other: [f32; 3]) -> f32 {
    let products = [2, 1, 0].map(|at| X87::load(other[at]) * own[at]);
    let dot = (products[0] + products[1] + products[2]).store();
    let angle = rts_engine::trig::arc_cos(dot);
    assert!(angle >= 0.0, "an angle between two directions");
    assert!(angle <= crate::scalar::PI, "at most opposite");
    let folded = if angle > crate::scalar::HALF_PI {
        (crate::scalar::PI - angle).store()
    } else {
        angle.store()
    };
    assert!(folded <= crate::scalar::HALF_PI, "folded");
    folded
}

/// What the geometry of a pair says (00548a3c to 00548dcf).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Meeting {
    /// The pair is head-on: `A` gives way.
    head_on: bool,
    /// The two lines cross.
    crossed: bool,
    /// How far along `A`'s line, in its radii, or ±0.5 when head-on.
    along: f32,
    /// How far along `B`'s line.
    across: f32,
    /// The sides `A` and `B` are pushed to, along their own facings: −1 or 1.
    sides: (f32, f32),
    /// The lines' directions: each facing times its radius.
    directions: ((f32, f32), (f32, f32)),
}

/// A unit of a pair: its point, its [`facing`] and its radius.
type Side = ((f32, f32), [f32; 3], f32);

/// The geometry of `A` at `own` against `B` at `other`, with `A` standing when `standing`.
/// Ships (`naval`, 0054fab6) take the crossing across `B` within
/// three quarters of a tile rather than half, at any distance ahead.
fn meet((own, fa, ra): Side, (other, fb, rb): Side, standing: bool, naval: bool) -> Meeting {
    let angle = facing_angle(fa, fb);
    // The lines are crossed on the map (`IntersectsIn2D`): the scaled heights are not read.
    let da = (fa[0] * ra, fa[1] * ra);
    let db = (fb[0] * rb, fb[1] * rb);
    let line = Line { point: own, direction: da };
    let theirs = Line { point: other, direction: db };
    let crossed = crossing(line, theirs);
    let beside = Line { point: other, direction: (db.1, -db.0) };
    let mut meeting = Meeting {
        head_on: false,
        crossed: crossed.is_some(),
        along: crossed.map_or(0.0, |c| c.0),
        across: crossed.map_or(0.0, |c| c.1),
        sides: (1.0, 1.0),
        directions: (da, db),
    };
    if let Some((ahead, aside)) = crossing(line, beside) {
        let near = X87::load(aside.abs()) * rb <= if naval { FAR } else { 0.5 };
        let close = ahead > 0.0 && (naval || (X87::load(rb) + ra) * 0.5 >= ahead);
        if near && (close || standing) && angle <= PARALLEL {
            meeting.head_on = true;
            meeting.along = if ahead > 0.0 { 0.5 } else { -0.5 };
        }
    }
    if meeting.crossed {
        meeting = sided(meeting);
    }
    assert!(meeting.sides.0.abs() == 1.0 && meeting.sides.1.abs() == 1.0, "a side each");
    assert!(!meeting.head_on || meeting.along.abs() == 0.5, "head-on gives way by half");
    meeting
}

/// The sides of a crossing (00548d36): a parameter under a quarter is mirrored, a positive one
/// pushes back (−1), and both are then taken as magnitudes.
fn sided(mut meeting: Meeting) -> Meeting {
    assert!(meeting.crossed, "only crossing lines have sides");
    let mirror = |value: f32| if value > 0.0 && value < CLOSE { -value } else { value };
    let (along, across) = (mirror(meeting.along), mirror(meeting.across));
    meeting.sides = (if along > 0.0 { -1.0 } else { 1.0 }, if across > 0.0 { -1.0 } else { 1.0 });
    (meeting.along, meeting.across) = (along.abs(), across.abs());
    assert!(meeting.along >= 0.0 && meeting.across >= 0.0, "magnitudes");
    meeting
}

/// A push along `direction` on `side`, `(reach − along)·top` of it, added to `push`: the x part
/// stored before the sum, the y part summed unrounded (00548ed5, 00549050).
fn pushed(
    push: (f32, f32),
    (reach, along, top): (f32, f32, f32),
    direction: (f32, f32),
    side: f32,
) -> (f32, f32) {
    let x = ((X87::load(reach) - along) * top * direction.0 * side).store();
    let y = (X87::load(reach) - along) * top * direction.1 * side;
    let summed = ((X87::load(push.0) + x).store(), (X87::load(push.1) + y).store());
    assert!(summed.0.is_finite() && summed.1.is_finite(), "a push");
    assert!(top >= 0.0, "a top speed");
    summed
}

impl World<'_> {
    /// The head-on rule for unit `index` against neighbour `other` (`ResolveHeadOnCollision`),
    /// both of collision radius at least 1. Returns whether the contact walk ends here, which
    /// only the order-code branch the port does not keep can say.
    pub(crate) fn head_on(&mut self, index: u32, other: u32) -> bool {
        let (ra, rb) =
            (self.hot[crate::map::index(index)].radius, self.hot[crate::map::index(other)].radius);
        assert!(ra >= 1.0 && rb >= 1.0, "two large units");
        // Whether they meet, read in place: most pairs do not, and a unit is a few hundred
        // bytes to copy.
        let (a, b) =
            (&self.units()[crate::map::index(index)], &self.units()[crate::map::index(other)]);
        let naval = crate::physics::model(self.class_of(a).unit_class) == Model::Naval;
        let standing = speed(a, self) == 0.0;
        let own = ((a.x, a.y), facing(&self.placement(a)), ra);
        let theirs = ((b.x, b.y), facing(&self.placement(b)), rb);
        let meeting = meet(own, theirs, standing, naval);
        if !meeting.head_on && (!meeting.crossed || meeting.along >= FAR || meeting.across >= FAR) {
            return false;
        }
        let (a, b) = (*a, *b);
        let top_b = self.top_speed(&b);
        // A ship also gives way to one still keeping its own wait (`+0x320`) or whose head goal
        // (`+0x1f0`) attacks a unit (goal type 2) (0054fbe0): an auto waypoint before the
        // attack heads it instead. A land unit gives way to an immobile one.
        let attacking =
            matches!(b.goal.target, Target::Unit { .. }) && b.chain.head(&b.goal).is_none();
        let gives_way =
            if naval { b.head_on_until >= self.milliseconds() || attacking } else { top_b <= 0.0 };
        let ended = if rb > ra || meeting.head_on || gives_way {
            self.give_way(index, other, &meeting, naval)
        } else if naval {
            self.push_ship(other, &meeting);
            false
        } else {
            if speed(&a, self) > 0.0 && speed(&b, self) > 0.0 && rb == ra {
                self.let_through(index, other);
            }
            let (_, direction) = meeting.directions;
            let push = self.units()[crate::map::index(other)].push;
            let step = (REACH, meeting.along, top_b);
            self.unit_mut(other).push = pushed(push, step, direction, meeting.sides.1);
            false
        };
        assert!(self.units()[crate::map::index(index)].alive, "a push harms nobody");
        assert!(self.units()[crate::map::index(other)].alive, "a push harms nobody");
        ended
    }

    /// The game clock in milliseconds (`DAT_00919774 + 0xd0`), as the ships' wait reads it.
    pub(crate) fn milliseconds(&self) -> u32 {
        let now = self.now_milliseconds();
        assert!(now >= self.tick() || self.time_step().milliseconds < 1.0, "a step's worth");
        now
    }

    /// A ship pushes `B` (0054fc26): `B`'s push gains its top speed along its scaled facing
    /// times its side, each part stored before the sum; when `B` is pushed back (side −1) and
    /// the crossing is farther along `B`'s line than along `A`'s, `B` stops and stops turning.
    fn push_ship(&mut self, other: u32, meeting: &Meeting) {
        let b = self.units()[crate::map::index(other)];
        let top = self.top_speed(&b);
        let (_, direction) = meeting.directions;
        let side = meeting.sides.1;
        let x = (X87::load(top) * direction.0 * side).store();
        let y = (X87::load(top) * direction.1 * side).store();
        let unit = self.unit_mut(other);
        if side < 0.0 && meeting.across > meeting.along {
            if unit.action != 0 {
                unit.speed = 0.0;
            }
            unit.yaw_rate = 0.0;
        }
        unit.push = (unit.push.0 + x, unit.push.1 + y);
        assert!(unit.push.0.is_finite() && unit.push.1.is_finite(), "a push");
        assert!(top >= 0.0, "a top speed");
    }

    /// `A` gives up its goal, its waypoint having already been given up to a blocker (order
    /// code 2; 00548f56, 0054fcfc): no blocker, no blocked time, no speed, the order code
    /// cleared, its goal queue cleared, and it enters Idle (class slot 29, the entry). The
    /// original then asks its head goal for a wood gatherer, to send it to FindNewResource
    /// (4006) instead, but reads the head (`+0x1f0`) after `ClearGoalQueue_005e9664(0)`, whose
    /// `RefreshHeadGoal` (005efc7c) has set it to the empty queue's front, null (00548f9a and
    /// 00548faf, ships 0054fd40 and 0054fd57): so every unit enters Idle. A unit on orders stops
    /// instead.
    fn give_up(&mut self, index: u32) {
        let unit = self.unit_mut(index);
        // `SetWaypointBlocker(0)`, the blocked time and the speed zeroed, physics action 6.
        (unit.blocker, unit.blocked_ms, unit.speed) = (None, 0.0, 0.0);
        unit.physics = crate::behavior::physics::Physics::Hold;
        unit.order_code = 0;
        // ORIGINAL BUG: a ship on its way to unload gives its order up here too (0054fd0d).
        self.goals_leave(index);
        self.head_dropped(index);
        self.waypoints_emptied(index);
        self.unit_mut(index).goal = Goal::default();
        self.goals_clear(index);
        if self.units()[crate::map::index(index)].action == 0 {
            self.stop(index);
        } else {
            self.enter(index, action::IDLE);
        }
        let unit = self.units()[crate::map::index(index)];
        assert_eq!(unit.order_code, 0, "cleared");
        assert_eq!(unit.speed, 0.0, "stopped");
    }

    /// Of two equal moving units, `A` slows to a quarter and drops its blocked time when its
    /// way left is the longer, or as long and `B`'s id the smaller (00548e58).
    fn let_through(&mut self, index: u32, other: u32) {
        let (own, theirs) = (self.way_left(index), self.way_left(other));
        let (a, b) =
            (self.units()[crate::map::index(index)], self.units()[crate::map::index(other)]);
        assert!(own >= 0.0 && theirs >= 0.0, "ways are lengths");
        if own > theirs || (own == theirs && b.id < a.id) {
            let slowed = speed(&a, self) * 0.25;
            let unit = self.unit_mut(index);
            if unit.action != 0 {
                unit.speed = slowed;
            }
            unit.blocked_ms = 0.0;
        }
    }

    /// `A` gives way (00548f3d, ships 0054fce3); true when it gave up its goal, which ends the
    /// contact walk. Moving and head-on: with its waypoint already given up to a blocker (order
    /// code 2) it gives up its goal ([`World::give_up`]); with order code 0 and `B` standing it
    /// names `B` its waypoint's blocker (`SetWaypointBlocker` 005eff37); else it slows by half a
    /// tile a second from the faster of its speed and `along`. It is pushed along its facing by
    /// `(k − along)·top`, `k` the slowed speed plus a half; it halves its speed, or stops and
    /// counts the tick blocked when nothing is left. On land a still `B` is nudged awake. A ship
    /// pushed back stops and stops turning; and when both ships stand still and do not turn,
    /// `A` only takes the nudge and waits five seconds, in which others give way to it.
    fn give_way(&mut self, index: u32, other: u32, meeting: &Meeting, naval: bool) -> bool {
        let a = self.units()[crate::map::index(index)];
        let b = self.units()[crate::map::index(other)];
        let (moving, b_speed) = (speed(&a, self) > 0.0, speed(&b, self));
        let mut left = FAR;
        let mut ended = false;
        if moving && meeting.head_on && a.order_code == crate::units::ORDER_GIVEN_UP {
            self.give_up(index);
            ended = true;
        } else if moving && meeting.head_on && a.order_code == 0 && b_speed == 0.0 {
            self.unit_mut(index).blocker = Some(b.id);
        } else if moving && meeting.head_on {
            left = (X87::load(speed(&a, self).max(meeting.along)) - 0.5).store();
        }
        let a = self.units()[crate::map::index(index)];
        let own = speed(&a, self);
        let still = own == 0.0 && a.yaw_rate == 0.0 && b_speed == 0.0 && b.yaw_rate == 0.0;
        let now = self.milliseconds();
        let tick = self.time_step().milliseconds;
        let unit = self.unit_mut(index);
        if naval && still {
            unit.push = (NUDGE, NUDGE);
            unit.head_on_until = now.wrapping_add(SHIP_WAIT_MILLISECONDS);
        } else {
            let (direction, _) = meeting.directions;
            let top = self.top_speed(&a);
            let step = (left + 0.5, meeting.along, top);
            let unit = self.unit_mut(index);
            unit.push = pushed(a.push, step, direction, meeting.sides.0);
            if naval && meeting.sides.0 < 0.0 {
                (unit.speed, unit.yaw_rate) = (0.0, 0.0);
            }
        }
        let unit = self.unit_mut(index);
        // A unit following orders keeps no speed of its own to slow **[port]**.
        let slowed = if left > 0.0 { unit.speed * 0.5 } else { 0.0 };
        if unit.action != 0 {
            unit.speed = slowed;
        }
        if left <= 0.0 {
            unit.add_blocked(tick);
        }
        let nudged = &mut self.units[crate::map::index(other)].push;
        if !naval && nudged.0.abs() < NUDGE && nudged.1.abs() < NUDGE {
            *nudged = (NUDGE, NUDGE);
        }
        assert!(slowed <= own.max(a.speed), "giving way never speeds up");
        assert!(!ended || a.order_code == 0, "a goal given up clears the order code");
        ended
    }

    /// A unit's top speed, its group's pace held (`GetMaxSpeed_0046123f`).
    fn top_speed(&self, unit: &Unit) -> f32 {
        self.top_speed_of(unit)
    }

    /// The way unit `index` has left along its waypoints (`GetRemainingPathLength_005ec655`,
    /// called at 00548e72 whenever the unit has a waypoint): the path's length as the deque
    /// keeps it even on the last waypoint, unlike the speed controller; none without waypoints.
    fn way_left(&self, index: u32) -> f32 {
        let unit = self.units()[crate::map::index(index)];
        if unit.waypoints_left() == 0 {
            return 0.0;
        }
        let way = unit.remaining_path_length();
        assert!(way.is_finite(), "a length");
        assert!(unit.waypoint_next < unit.waypoint_count, "a waypoint ahead");
        way
    }
}

/// A unit's speed as the rule reads it (`+0x238`): a scripted unit's own; one following orders
/// keeps none, so its top speed while it has waypoints ahead **[port]**.
fn speed(unit: &Unit, world: &World<'_>) -> f32 {
    let speed = if unit.action != 0 {
        unit.speed
    } else if unit.waypoints_left() > 0 {
        world.top_speed(unit)
    } else {
        0.0
    };
    assert!(speed >= 0.0 && speed.is_finite(), "a speed");
    speed
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Line, crossing, facing, facing_angle, meet, pushed};
    use crate::scalar::X87;

    /// The facing of a level unit turned to `yaw`.
    fn toward(yaw: f32) -> [f32; 3] {
        facing(&crate::turrets::level(yaw, (0.0, 0.0)))
    }

    /// Lines cross where both parameters say: a unit at the origin facing +y and one at (0, 3)
    /// facing −y meet at the middle; parallel lines do not cross.
    #[test]
    fn lines_cross_where_both_parameters_meet() {
        let up = Line { point: (0.0, 0.0), direction: (0.0, 1.0) };
        let across = Line { point: (-2.0, 1.5), direction: (1.0, 0.0) };
        assert_eq!(crossing(up, across), Some((1.5, 2.0)), "1.5 up, 2 across");
        let beside = Line { point: (1.0, 0.0), direction: (0.0, 2.0) };
        assert_eq!(crossing(up, beside), None, "parallel");
    }

    /// Two units facing each other along y, 0.9 apart: head-on, each giving way by half.
    /// Turned 30° apart they are not.
    #[test]
    fn units_facing_each_other_meet_head_on() {
        let pi = core::f32::consts::PI;
        let meeting =
            meet(((5.5, 5.0), toward(0.0), 1.0), ((5.5, 5.9), toward(pi), 1.0), false, false);
        assert!(meeting.head_on, "{meeting:?}");
        assert_eq!(meeting.along, 0.5, "B ahead of A");
        let turned =
            meet(((5.5, 5.0), toward(0.0), 1.0), ((5.5, 5.9), toward(pi - 0.5), 1.0), false, false);
        assert!(!turned.head_on, "{turned:?}");
        assert!(facing_angle(toward(0.0), toward(pi)) < 1.0e-3, "opposite is parallel");
    }

    /// Ships meet head-on when the crossing across `B` lies within three quarters of a tile
    /// of it, at any distance ahead: offset 0.6 sideways is head-on for ships, not for land;
    /// and 3 tiles apart, beyond the land rule's reach, is head-on for ships.
    #[test]
    fn ships_meet_head_on_wider_and_farther() {
        let pi = core::f32::consts::PI;
        let beside = (((5.5, 5.0), toward(0.0), 1.0), ((6.1, 5.9), toward(pi), 1.0));
        assert!(!meet(beside.0, beside.1, false, false).head_on, "land: past half a tile");
        assert!(meet(beside.0, beside.1, false, true).head_on, "ships: within 0.75");
        let far = (((5.5, 5.0), toward(0.0), 1.0), ((5.5, 8.0), toward(pi), 1.0));
        assert!(!meet(far.0, far.1, false, false).head_on, "land: beyond the radii");
        assert!(meet(far.0, far.1, false, true).head_on, "ships: any distance ahead");
    }

    /// A ship pitched by its bob keeps the height in its facing (0054f939 multiplies the heights
    /// in): the part on the map is shorter by the pitch's cosine, so the line it makes, and the
    /// push along it, are too.
    #[test]
    fn a_pitched_facing_is_shorter_on_the_map() {
        let body = crate::models::oriented(0.0, 0.1, 0.0, [0.0; 3]);
        let [x, y, height] = facing(&body);
        assert!(x.abs() < 1.0e-3 && (y - crate::scalar::cos(0.1)).abs() < 1.0e-4, "{y}");
        assert!((height.abs() - crate::scalar::sin(0.1)).abs() < 1.0e-4, "{height}");
        let pitched = ((5.5, 5.0), facing(&body), 1.0);
        let meeting = meet(pitched, ((5.5, 5.9), toward(0.0), 1.0), false, true);
        assert_eq!(meeting.directions.0, (x, y), "its line is as long on the map");
        assert!(y < toward(0.0)[1], "shorter than a level ship's");
        assert!(facing_angle(facing(&body), toward(0.0)) > 0.09, "pitched apart is not parallel");
    }

    /// The facing keeps the normalization's stores, and the push keeps its x part stored before
    /// the sum and its y part unrounded: each equals the double computation stored there.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the stores do")]
    fn the_rule_keeps_its_stores() {
        let mut differing = 0u32;
        for step in 0..2000u16 {
            let yaw = f32::from(step) * 0.003_1;
            let (x, y) = (-crate::scalar::sin(yaw), crate::scalar::cos(yaw));
            let length = (f64::from(x) * f64::from(x) + f64::from(y) * f64::from(y)).sqrt();
            let [x_part, y_part, height] = toward(yaw);
            assert_eq!(height, 0.0, "level");
            let normal = (x_part, y_part);
            let inverse = 1.0 / length;
            assert_eq!(normal, ((inverse * f64::from(x)) as f32, (inverse * f64::from(y)) as f32));
            let push = (0.37f32 + f32::from(step) * 1.0e-4, -0.21f32);
            let (top, along) = (1.3f32, 0.1f32 + f32::from(step) * 1.0e-4);
            let summed = pushed(push, (1.25, along, top), normal, -1.0);
            let share = (f64::from(1.25f32) - f64::from(along)) * f64::from(top);
            let y_part = -(share * f64::from(normal.1));
            assert_eq!(summed.1, (f64::from(push.1) + y_part) as f32);
            let single = push.1 - (1.25 - along) * top * normal.1;
            differing += u32::from(single != summed.1);
            assert!(X87::load(summed.0).double().is_finite());
        }
        assert!(differing > 0, "the stack order shows somewhere");
    }
}

#[cfg(test)]
mod world_tests {
    /// Two large scripted units (radius 1) moving at each other along y, 0.9 apart: the
    /// resolving one gives way, halving its speed from the faster of it and the half step, and
    /// is pushed along its own facing by `(k − ½)·top`; the other, standing pushless, is nudged.
    /// The pair never ends the contact walk.
    #[test]
    fn a_large_unit_gives_way_head_on() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].maximum_velocity = 1.0;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].inner_collision_sphere = 1.0;
        let mut world = fixture.world(3);
        let first = world.spawn(1, 1, 5.5, 5.0, None).unwrap();
        let second = world.spawn(1, 1, 5.5, 5.9, None).unwrap();
        let (a, b) = (world.index_of(first).unwrap(), world.index_of(second).unwrap());
        for (index, yaw) in [(a, 0.0), (b, core::f32::consts::PI)] {
            let unit = world.unit_mut(index);
            (unit.action, unit.speed, unit.yaw) = (1, 0.8, yaw);
        }
        assert!(!world.head_on(a, b), "the walk goes on");
        let (given, other) = (*world.unit(first).unwrap(), *world.unit(second).unwrap());
        assert_eq!(given.speed, 0.4, "half its speed");
        assert!(given.push.0.abs() < 1.0e-6, "along its facing: {:?}", given.push);
        assert!((given.push.1 - 0.3).abs() < 1.0e-6, "(0.8 − 0.5)·1: {:?}", given.push);
        assert_eq!(other.push, (0.001, 0.001), "the other is woken");
        assert_eq!(other.speed, 0.8, "and keeps its speed");
    }

    /// The same pair with the resolving unit's waypoint already given up to a blocker (order
    /// code 2): it gives its goal up, stops, enters Idle with the order code cleared, and the
    /// contact walk ends. A gatherer does the same: the original's test for FindNewResource
    /// reads the head goal after the queue is cleared (00548f9a), so it finds none.
    #[test]
    fn a_unit_whose_waypoint_was_given_up_gives_up_head_on() {
        for gathering in [false, true] {
            given_up_head_on(gathering);
        }
    }

    fn given_up_head_on(gathering: bool) {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].maximum_velocity = 1.0;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].inner_collision_sphere = 1.0;
        let mut world = fixture.world(3);
        let first = world.spawn(1, 1, 5.5, 5.0, None).unwrap();
        let second = world.spawn(1, 1, 5.5, 5.9, None).unwrap();
        let (a, b) = (world.index_of(first).unwrap(), world.index_of(second).unwrap());
        for (index, yaw) in [(a, 0.0), (b, core::f32::consts::PI)] {
            let unit = world.unit_mut(index);
            (unit.action, unit.speed, unit.yaw) = (1, 0.8, yaw);
        }
        world.unit_mut(a).order_code = crate::units::ORDER_GIVEN_UP;
        if gathering {
            let mode = crate::behavior::Mode::Resource;
            let target =
                crate::behavior::Target::Gather { resource: Some(second), storage: None, mode };
            world.unit_mut(a).goal = crate::behavior::Goal { target, ..Default::default() };
        }
        assert!(world.head_on(a, b), "the walk ends");
        let given = *world.unit(first).unwrap();
        assert_eq!((given.speed, given.order_code), (0.0, 0), "stopped, the code cleared");
        assert_eq!(given.action, crate::behavior::action::IDLE, "idle");
        assert_eq!(given.goal, crate::behavior::Goal::default(), "no goal left");
        assert_eq!(given.blocker, None, "no blocker (`SetWaypointBlocker(0)`)");
    }

    /// The pair head-on with the resolving unit's order code 0 and the other standing: the
    /// other becomes its waypoint's blocker (`SetWaypointBlocker` 005eff37 into `+0x20c`),
    /// and with the plain reach left (0.75) its speed halves.
    #[test]
    fn a_standing_unit_met_head_on_is_named_the_blocker() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].maximum_velocity = 1.0;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].inner_collision_sphere = 1.0;
        let mut world = fixture.world(3);
        let first = world.spawn(1, 1, 5.5, 5.0, None).unwrap();
        let second = world.spawn(1, 1, 5.5, 5.9, None).unwrap();
        let (a, b) = (world.index_of(first).unwrap(), world.index_of(second).unwrap());
        for (index, yaw, speed) in [(a, 0.0, 0.8), (b, core::f32::consts::PI, 0.0)] {
            let unit = world.unit_mut(index);
            (unit.action, unit.speed, unit.yaw) = (1, speed, yaw);
        }
        assert!(!world.head_on(a, b), "the walk goes on");
        let given = *world.unit(first).unwrap();
        assert_eq!(given.blocker, Some(second), "the standing unit blocks its waypoint");
        assert_eq!(given.speed, 0.4, "half its speed");
    }

    /// Two ships standing still and not turning, head-on: the resolving one only takes the
    /// nudge and waits five seconds; another ship meeting it then gives way to it, though the
    /// two are equal.
    #[test]
    fn still_ships_wait_and_are_given_way() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].unit_class = 4;
        fixture.classes[1].maximum_velocity = 1.0;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].inner_collision_sphere = 1.0;
        let mut world = fixture.world(3);
        let first = world.spawn(1, 1, 5.5, 5.0, None).unwrap();
        let second = world.spawn(1, 1, 5.5, 5.9, None).unwrap();
        let (a, b) = (world.index_of(first).unwrap(), world.index_of(second).unwrap());
        for (index, yaw) in [(a, 0.0), (b, core::f32::consts::PI)] {
            let unit = world.unit_mut(index);
            (unit.action, unit.speed, unit.yaw) = (1, 0.0, yaw);
        }
        assert!(!world.head_on(a, b), "the walk goes on");
        let waiting = *world.unit(first).unwrap();
        assert_eq!(waiting.push, (0.001, 0.001), "only the nudge");
        assert_eq!(waiting.head_on_until, world.tick() * 50 + 5000, "five seconds");
        assert_eq!(world.unit(second).unwrap().push, (0.0, 0.0), "ships nudge nobody");
    }
}

//! The predators' herd states (`EEHerd`, `notes/herds.md` 4.2): a wolf herd stalking the first
//! member of another kind's herd and then attacking it.
//!
//! **Finding prey** (`FUN_0049e022`, from the calm state when the stalk check `+0xd0` has come):
//! the owner's herds that are another herd, of another kind that does not stalk, in the same
//! area (`FUN_004a0007` with the test `FUN_004a005f`), are gathered from the list's back and
//! walked from the gathered list's end, so in list order; the one whose hull is nearest
//! (`EEAIArea::GetHullDistanceSquared` 0041135b, [`hull_distance_squared`]) wins, a later one
//! on a tie (`<=`), and 0.0 standing for "none yet" so that a distance of 0 is replaced by the
//! next. Its **first member** is the prey: the loop over its members computes each one's
//! distance and throws it away.
//!
//! **Surrounding** (`FUN_0049f0c3`): a circle formation (`CreateFormation_004d7cfc(6)`,
//! `EEFCircle`) centred on the prey, its least radius `+0x6c` drawn `U(1.25, 2.75)`
//! (`FUN_005531a8`), lays one position per member ([`circle`]); then from the last position,
//! the nearest remaining member (3D squared distance, strict `<`, the members walked from the
//! last) takes a location goal there and PrepareToMove (`IssueUnitGoalAndAction_0049de9d`).
//! The prey becomes the herd's `+0xb4` and its tile `+0x9c`.
//!
//! **Stalking** (state 2, `FUN_0049fc11`, due again in two seconds): while the prey lives the
//! herd surrounds it again whenever its tile changes, and once the stalk time `+0xd0` has come
//! every member attacks it (`FUN_0049cb32`) and the herd enters state 3. A dead prey sends the
//! herd back to calm, with its members' wander times cleared (`FUN_0049eea6`).
//!
//! **Attacking** (state 3, `FUN_0049f4fb`): while the prey lives, each member with no goal
//! (`+0x1f0`) takes an attack goal on it and enters InitialAttackState; once it is dead, a
//! member is drawn (`RandomIndex_004605b6`), every other member's wander time is cleared, the
//! stalk check is set to `U(+0x70, +0x74)` (not added to the clock) and the herd is calm.
//!
//! **Clearing wander times** (`FUN_0049eea6(index, 1)`): a copy of the members is shuffled
//! (`std::random_shuffle`, 00478f04: for `i` from 1, swap with `U(0, i)`), the copy's `index`
//! dropped when it is one, and every member left has its next wander (`+0x310`) set to 0.
//!
//! The location goals hold the exact position (`crate::behavior::Point`): the path is planned
//! to its tile and its last leg aims at the position once the path reaches that tile
//! (`SnapLastWaypoint`, `crate::paths`). The goal keeps the position's height with it, which the test
//! of whether it is the point already planned to compares (`Point::exact`).

use crate::behavior::{Target, action};
use crate::herds::{CALM, MEMBERS_MAX, NO_UNIT};
use crate::physical::distance_squared;
use crate::scalar::{X87, cos, sin};
use crate::world::World;

/// The herd states this module runs (`+0xc4`).
pub const STALKING: u8 = 2;
pub const ATTACKING: u8 = 3;
/// How long a stalking herd waits before its next update (`FUN_0049fc11` returns 2000).
const STALK_DUE_AFTER: u32 = 2000;
/// A herd's update interval otherwise.
const DUE_AFTER: u32 = 1000;
/// The circle's least radius, drawn (`DAT_00827588`, `DAT_00827b2c`, read from the user's
/// `Empire Earth.exe`).
const RING_LOW: f32 = 1.25;
const RING_HIGH: f32 = 2.75;
/// `1 / 2π` as the binary holds it (`DAT_0082758c`, `0x3e22f983`).
const RING_PER_SPHERE: f32 = f32::from_bits(0x3e22_f983);
/// The largest member's sphere starts here (`DAT_0082ab20`).
const SPHERE_FLOOR: f32 = 0.5;
/// π as the circle keeps it (`+0x60`, `0x40490fdb`).
const HALF_TURN: f32 = f32::from_bits(0x4049_0fdb);

const _: () = assert!(RING_LOW < RING_HIGH, "a range upward");
const _: () = assert!(STALK_DUE_AFTER > DUE_AFTER, "stalking updates less often");

/// A rotation's top-left 2×2 (`GETransformation` rows `(m00, m01)`, `(m10, m11)`); the rest of
/// a level turn is the identity.
type Turn = [[f32; 2]; 2];

/// `SetOrientationYPR(yaw, 0, 0)` (`lle` 100472d3): rows `(c, −s)`, `(s, c)`.
fn turn(yaw: f32) -> Turn {
    let (c, s) = (cos(yaw), sin(yaw));
    assert!(c.abs() <= 1.0 && s.abs() <= 1.0, "table values");
    [[c, -s], [s, c]]
}

/// `GETransformation::Rotate(yaw, 0, 0)` (`lle` 10046dff): the turn composed before the old
/// transformation (`Apply` 100468a9, `turn · old`), each entry `(0 + b1j·ai1) + b0j·ai0` on
/// the stack and stored once.
pub(crate) fn rotate(old: Turn, yaw: f32) -> Turn {
    let a = turn(yaw);
    let mut out = [[0.0f32; 2]; 2];
    for (row, out_row) in out.iter_mut().enumerate() {
        for (column, entry) in out_row.iter_mut().enumerate() {
            let sum = X87::load(old[1][column]) * a[row][1] + X87::load(old[0][column]) * a[row][0];
            *entry = sum.store();
        }
    }
    // The cosine table is not exact, so a composed entry may pass 1 by a little.
    assert!(out.iter().flatten().all(|v| v.abs() <= 1.0 + 1.0e-2), "a rotation");
    out
}

/// `EEFCircle::LayoutPositions` (004d7235) for `count` members round `centre`: with `largest`
/// the members' largest outer collision sphere (from 0.5) and `least` the circle's least radius
/// `+0x6c`, the ring's radius is `count · largest / 2π` (stack, stored), raised to `least`; the
/// step `2·(π / count)`; walking the members from the last, the first is placed one step round
/// and each later one a step further (`Rotate`), at `(0, radius, 0)` turned and added to the
/// centre. A lone member stands at the centre. Writes the positions in the order they are
/// pushed (member `count − 1` first) and returns them.
pub(crate) fn circle(
    centre: [f32; 3],
    (count, largest, least): (usize, f32, f32),
    out: &mut [[f32; 3]],
) -> &[[f32; 3]] {
    circle_over(centre, (count, largest, least), HALF_TURN, out)
}

/// [`circle`] with the circle's arc `+0x60` (π as constructed, `FUN_004d71f3`; the computer
/// players' formation sets π/2, `CreateFormationGoals_0045379a`): the step is `2·(arc / count)`.
pub(crate) fn circle_over(
    centre: [f32; 3],
    (count, largest, least): (usize, f32, f32),
    arc: f32,
    out: &mut [[f32; 3]],
) -> &[[f32; 3]] {
    assert!(count <= out.len(), "room for every member");
    assert!(arc > 0.0 && arc <= HALF_TURN, "an arc of at most a half turn");
    assert!(largest > 0.0 && least > 0.0, "radii");
    if count < 2 {
        out[0] = centre;
        return &out[..count];
    }
    #[allow(clippy::cast_precision_loss, reason = "a herd's count")]
    let n = count as f32;
    let mut radius = (X87::load(n) * largest * RING_PER_SPHERE).store();
    if radius <= least {
        radius = least;
    }
    let half = (X87::load(arc) / n).store();
    let step = (X87::load(half) + half).store();
    let mut orientation = turn(step);
    for (k, position) in out[..count].iter_mut().enumerate() {
        if k > 0 {
            orientation = rotate(orientation, step);
        }
        // `Apply` of (0, radius, 0): `((0·m02 + r·m01) + 0·m00) + 0`, stored, then `+=`.
        let x = (X87::load(radius) * orientation[0][1]).store();
        let y = (X87::load(radius) * orientation[1][1]).store();
        *position = [centre[0] + x, centre[1] + y, centre[2]];
    }
    assert!(radius >= least, "at least the least radius");
    assert!(out[..count].iter().all(|p| p.iter().all(|c| c.is_finite())), "points");
    &out[..count]
}

/// The facing a member asks for at `point` of a herd's circle round `centre`: the position's
/// `+0x10`, which the formation the herds lay (id 6, mode 1) makes the angle from the point
/// towards the centre (`AngleToPoint_0062d528`); the one position of a lone member faces 0.
/// `engage` clears the goal's no-engage byte.
pub(crate) fn circle_facing(
    centre: [f32; 3],
    point: [f32; 3],
    engage: bool,
) -> crate::behavior::Facing {
    assert!(point.iter().chain(&centre).all(|v| v.is_finite()), "two points");
    let alone = point == centre;
    let yaw = if alone {
        0.0
    } else {
        let across = -(X87::load(centre[0]) - point[0]).store();
        let along = (X87::load(centre[1]) - point[1]).store();
        rts_engine::scalar::atan2(across, along)
    };
    let facing = crate::behavior::Facing::new(yaw, true).with_engage(engage);
    assert!(facing.required, "asked for");
    facing
}

/// `IntPointSquaredDistanceFloat_0041210d`: the squared distance of two tiles as a float.
fn tile_distance(a: (i32, i32), b: (i32, i32)) -> f32 {
    let squared = rts_engine::points::squared(a, b);
    #[allow(clippy::cast_precision_loss, reason = "map distances are small")]
    let float = squared as f32;
    assert!(float >= 0.0, "a square");
    float
}

/// `U2DPolygon::GetNearestVertexIndex` (00415e90): from the last vertex down, strictly nearer.
fn nearest_vertex(vertices: &[(i32, i32)], point: (i32, i32)) -> usize {
    assert!(!vertices.is_empty(), "a hull with vertices");
    let mut nearest = vertices.len() - 1;
    for at in (0..vertices.len() - 1).rev() {
        let squared = rts_engine::points::squared(vertices[at], point);
        if squared < rts_engine::points::squared(vertices[nearest], point) {
            nearest = at;
        }
    }
    assert!(nearest < vertices.len(), "a vertex");
    nearest
}

/// `EEAIArea::GetHullDistanceSquared` (0041135b) of herd hull `this` from hull `other`, through
/// `U2DPolygon<>::virtual_6` (00415b36): for each of this hull's vertices from the last, the
/// other's nearest vertex and their squared distance go into an ordered map, the first of
/// equals kept; for the least pair, each hull's point nearest the other's vertex
/// (`U2DPolygon<>::virtual_5`, [`crate::herds::closest_on_hull`]), and the nearer
/// of the two pairs (`<=` keeping this hull's vertex) gives the distance.
pub(crate) fn hull_distance_squared(this: &[(i32, i32)], other: &[(i32, i32)]) -> f32 {
    assert!(!this.is_empty() && !other.is_empty(), "two hulls");
    let mut best: Option<(f32, usize, usize)> = None;
    for i in (0..this.len()).rev() {
        let j = nearest_vertex(other, this[i]);
        let distance = tile_distance(this[i], other[j]);
        if best.is_none_or(|(least, _, _)| distance < least) {
            best = Some((distance, i, j));
        }
    }
    let (_, i, j) = best.expect("a vertex at least");
    let on_other = crate::herds::closest_on_hull(other, this[i]);
    let on_this = crate::herds::closest_on_hull(this, other[j]);
    let (first, second) = (tile_distance(on_other, this[i]), tile_distance(on_this, other[j]));
    let distance = if first <= second { first } else { second };
    assert!(distance >= 0.0, "a square");
    assert!(distance <= best.expect("found").0, "never farther than the vertices");
    distance
}

impl World<'_> {
    /// The hull of herd `at`'s points, into `out`; returns how many vertices.
    fn herd_hull(&self, at: usize, out: &mut [(i32, i32); MEMBERS_MAX + 1]) -> usize {
        let set = rts_engine::points::Sorted::new(self.herds.herds[at].points());
        let count = rts_engine::points::Hull::of(&set, out).vertices().len();
        assert!(count <= MEMBERS_MAX + 1, "a bounded hull");
        assert!(count > 0 || set.points().is_empty(), "points make a hull");
        count
    }

    /// Whether herd `other` is prey for herd `at` (`FUN_004a005f`): another herd, of another
    /// kind with a record that does not stalk herds, in the same area.
    fn prey_herd(&self, at: usize, other: usize) -> bool {
        let (herd, candidate) = (&self.herds.herds[at], &self.herds.herds[other]);
        let record = self.animals.of_index(candidate.kind);
        let prey = other != at
            && candidate.kind != herd.kind
            && record.is_some_and(|r| !r.hunts_herds)
            && candidate.area == herd.area;
        assert!(!prey || other != at, "another herd");
        assert!(!prey || record.is_some(), "a record");
        prey
    }

    /// `FUN_0049e022`: herd `at` looks for prey among its owner's other herds and, finding a
    /// nearest one, surrounds its first member ([`World::surround_prey`]). Returns whether it
    /// has prey.
    pub(crate) fn find_herd_prey(&mut self, at: usize) -> bool {
        self.herds.herds[at].threat = NO_UNIT;
        let owner = self.herds.herds[at].owner;
        let mut wolves = [(0i32, 0i32); MEMBERS_MAX + 1];
        let wolves_count = self.herd_hull(at, &mut wolves);
        let mut least = 0.0f32;
        let mut nearest = None;
        for other in 0..usize::from(self.herds.count) {
            if self.herds.herds[other].owner != owner || !self.prey_herd(at, other) {
                continue;
            }
            let mut hull = [(0i32, 0i32); MEMBERS_MAX + 1];
            let count = self.herd_hull(other, &mut hull);
            if count == 0 || wolves_count == 0 {
                continue;
            }
            let distance = hull_distance_squared(&hull[..count], &wolves[..wolves_count]);
            if least == 0.0 || distance <= least {
                nearest = Some(other);
                least = distance;
            }
        }
        if let Some(prey) = nearest.and_then(|h| self.herds.herds[h].members().first()) {
            let prey = prey.id;
            self.surround_prey(at, prey);
        }
        let found = self.herds.herds[at].threat != NO_UNIT;
        assert!(!found || nearest.is_some(), "prey from a herd");
        assert!(at < usize::from(self.herds.count), "the herd stays");
        found
    }

    /// `FUN_0049f0c3`: herd `at` lays a circle of drawn least radius round `prey` and sends its
    /// members to its positions, the last position first, each to the nearest member left;
    /// the prey becomes the herd's, its tile remembered.
    pub(crate) fn surround_prey(&mut self, at: usize, prey: u32) {
        let Some(target) = self.unit(prey).copied() else { return };
        let mut members = [0u32; MEMBERS_MAX];
        let mut count = 0usize;
        let mut largest = SPHERE_FLOOR;
        for member in self.herds.herds[at].members() {
            let Some(unit) = self.unit(member.id) else { continue };
            let sphere = self.rules.classes[usize::from(unit.class)].outer_collision_sphere;
            if largest < sphere {
                largest = sphere;
            }
            members[count] = member.id;
            count += 1;
        }
        let least = self.random_range(RING_LOW, RING_HIGH);
        let mut positions = [[0.0f32; 3]; MEMBERS_MAX];
        let laid = circle([target.x, target.y, target.z], (count, largest, least), &mut positions);
        let laid_count = laid.len();
        for k in (0..laid_count).rev() {
            if count == 0 {
                break;
            }
            let point = positions[k];
            let mut pick: Option<(usize, f32)> = None;
            for m in (0..count).rev() {
                let unit = self.unit(members[m]).expect("a member stands");
                let distance = distance_squared([unit.x, unit.y, unit.z], point);
                if pick.is_none_or(|(_, least)| distance < least) {
                    pick = Some((m, distance.store()));
                }
            }
            let (m, _) = pick.expect("a member left");
            let id = members[m];
            members.copy_within(m + 1..count, m);
            count -= 1;
            // 0049f2ae: the position's facing asked for, and free to fight on the way.
            let facing = circle_facing([target.x, target.y, target.z], point, true);
            self.send_to_point(id, (point, facing), false);
        }
        let herd = &mut self.herds.herds[at];
        herd.threat = prey;
        herd.threat_tile = World::herd_tile(&target);
        assert!(self.herds.herds[at].threat == prey, "the prey is the herd's");
        assert!(count <= MEMBERS_MAX, "bounded");
    }

    /// A location goal at `point` and PrepareToMove for unit `id` (`EEUGLocation`,
    /// `IssueUnitGoalAndAction_0049de9d` with action 8000). The path is planned to the tile the
    /// point falls in, or the map's nearest, as the path request takes it
    /// (`SnapPointToMapTile_004a668a`, [`crate::closest_tile::snapped`]), and its
    /// last leg aims at the exact point once the path reaches that tile
    /// ([`World::snap_last_waypoint`]); a point off the map never snaps. The point keeps its
    /// height, which PrepareToMove's exact test compares. With `keep`, the goal goes in front
    /// of the unit's own, which waits behind it (`PushUnitGoal_005f05bd` with `keep`).
    pub(crate) fn send_to_point(
        &mut self,
        id: u32,
        (point, facing): ([f32; 3], crate::behavior::Facing),
        keep: bool,
    ) {
        let Some(index) = self.index_of(id) else { return };
        assert!(point[0].is_finite() && point[1].is_finite(), "a point");
        let floor = crate::closest_tile::floor;
        let Some(tile) =
            crate::closest_tile::snapped(self.map(), (floor(point[0]), floor(point[1])))
        else {
            return;
        };
        let exact = crate::behavior::Point::exact(point[0], point[1], point[2]);
        let target = Target::Location {
            x: u16::try_from(tile.0).expect("a map's tiles"),
            y: u16::try_from(tile.1).expect("a map's tiles"),
            point: exact,
            facing,
        };
        let _ = self.issue_herd_goal_kept(index, target, action::PREPARE_TO_MOVE, keep);
        assert!(self.map().tile(tile.0, tile.1).is_some(), "toward a tile of the map");
    }

    /// Whether the unit `id` lives (`+0x3c` above 0); a unit gone from the table does not.
    fn prey_lives(&self, id: u32) -> bool {
        let lives = id != NO_UNIT && self.unit(id).is_some_and(|u| u.hit_points > 0);
        assert!(!lives || id != NO_UNIT, "a unit");
        lives
    }

    /// State 2 (`FUN_0049fc11`): see the module's documentation.
    pub(crate) fn stalk_with_herd(&mut self, at: usize, now: u32) -> u32 {
        let prey = self.herds.herds[at].threat;
        if self.prey_lives(prey) {
            let unit = *self.unit(prey).expect("lives");
            if World::herd_tile(&unit) != self.herds.herds[at].threat_tile {
                self.surround_prey(at, prey);
            }
            if now < self.herds.herds[at].stalk_at {
                return STALK_DUE_AFTER;
            }
            let members = self.herd_member_ids(at);
            let count = self.herds.herds[at].members().len();
            self.herd_attacks(&members[..count], prey);
            self.herds.herds[at].mode = ATTACKING;
            return STALK_DUE_AFTER;
        }
        self.herds.herds[at].threat = NO_UNIT;
        let count = self.herds.herds[at].members().len();
        self.clear_herd_wanders(at, count);
        self.herds.herds[at].mode = CALM;
        assert!(self.herds.herds[at].threat == NO_UNIT, "the prey is forgotten");
        assert!(at < usize::from(self.herds.count), "the herd stays");
        STALK_DUE_AFTER
    }

    /// State 3 (`FUN_0049f4fb`): see the module's documentation.
    pub(crate) fn attack_with_herd(&mut self, at: usize) -> u32 {
        let prey = self.herds.herds[at].threat;
        if !self.prey_lives(prey) {
            let count = u32::try_from(self.herds.herds[at].members().len()).expect("small");
            let kept = if count == 0 { 0 } else { self.random_below(count) };
            self.clear_herd_wanders(at, kept as usize);
            let kind = self.herds.herds[at].kind;
            let animal = *self.animals.of_index(kind).expect("a herd's kind is a record");
            let calm = self.random_integer(
                animal.calm_minimum.unsigned_abs(),
                animal.calm_maximum.unsigned_abs(),
            );
            let herd = &mut self.herds.herds[at];
            herd.mode = CALM;
            herd.stalk_at = calm;
            return DUE_AFTER;
        }
        let target = *self.unit(prey).expect("lives");
        let (x, y) = target.tile();
        let tile = (u16::try_from(x).unwrap_or(u16::MAX), u16::try_from(y).unwrap_or(u16::MAX));
        let members = self.herd_member_ids(at);
        let count = self.herds.herds[at].members().len();
        for &id in members[..count].iter().rev() {
            let Some(index) = self.index_of(id) else { continue };
            if self.units()[crate::map::index(index)].goal.is_some() {
                continue;
            }
            let goal = Target::Unit { id: prey, tile };
            let _ = self.issue_herd_goal(index, goal, action::INITIAL_ATTACK_STATE);
        }
        assert!(count <= MEMBERS_MAX, "a herd at most");
        assert_eq!(self.herds.herds[at].mode, ATTACKING, "still attacking");
        DUE_AFTER
    }

    /// The ids of herd `at`'s members, in join order.
    fn herd_member_ids(&self, at: usize) -> [u32; MEMBERS_MAX] {
        let mut ids = [NO_UNIT; MEMBERS_MAX];
        let members = self.herds.herds[at].members();
        for (slot, member) in ids.iter_mut().zip(members) {
            *slot = member.id;
        }
        assert!(members.len() <= MEMBERS_MAX, "a herd at most");
        assert!(ids[..members.len()].iter().all(|&id| id != NO_UNIT), "units");
        ids
    }

    /// `FUN_0049eea6(index, 1)`: the members shuffled into a copy, the copy's `index` dropped
    /// when it is one, and every other member's next wander set to 0.
    pub(crate) fn clear_herd_wanders(&mut self, at: usize, index: usize) {
        let mut copy = self.herd_member_ids(at);
        let count = self.herds.herds[at].members().len();
        for i in 1..count {
            let j = self.random_below(u32::try_from(i + 1).expect("small")) as usize;
            copy.swap(i, j);
        }
        let kept = if index < count { copy[index] } else { NO_UNIT };
        let herd = &mut self.herds.herds[at];
        for member in herd.members[..count].iter_mut() {
            if member.id != kept {
                member.wander_at = 0;
            }
        }
        assert!(count <= MEMBERS_MAX, "a herd at most");
        assert!(kept == NO_UNIT || index < count, "a member kept only by its index");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::herds::{Animal, HERDS_MAX, Herd};
    use crate::world::tests::Fixture;
    use rts_engine::random::Random;

    /// A circle's positions face its centre (0062d528 from the point to it), yaw 0 toward +y;
    /// a lone member's, at the centre, faces 0.
    #[test]
    fn a_circles_places_face_its_centre() {
        let yaw = |x, y| circle_facing([5.0, 5.0, 0.0], [x, y, 0.0], true).yaw();
        assert_eq!(yaw(5.0, 2.0), 0.0, "from below");
        assert_eq!(yaw(5.0, 5.0), 0.0, "alone");
        let quarter = core::f32::consts::FRAC_PI_2;
        assert!((yaw(8.0, 5.0) - quarter).abs() < 1.0e-5, "from the right {}", yaw(8.0, 5.0));
        assert!((yaw(2.0, 5.0) + quarter).abs() < 1.0e-5, "from the left");
    }

    /// The deer's and the wolf's classes, family 17, added to the fixture's as objects 5, 6.
    const DEER: u16 = 5;
    const WOLF: u16 = 6;

    fn record(index: i32, object: u16, hunts: bool) -> Animal {
        Animal {
            index,
            object: i32::from(object),
            size_minimum: 4,
            size_maximum: 4,
            roam_maximum: 1,
            wander_minimum: 50_000,
            wander_maximum: 60_000,
            hunts_herds: hunts,
            stalk_minimum: 30_000,
            stalk_maximum: 40_000,
            calm_minimum: 70_000,
            calm_maximum: 90_000,
            newborn_size: 0.5,
            join_distance: 3,
            ..Animal::default()
        }
    }

    /// Two deer and two wolves, each pair a herd, every timer but the wolves' stalk check far
    /// off; `body` gets the world, the wolves' herd and the deer herd's first member.
    fn with_wolves_and_deer(body: impl FnOnce(&mut World<'_>, usize, u32)) {
        let mut fixture = Fixture::new();
        let mut class = fixture.classes[1];
        class.family = 0x11;
        fixture.classes.push(class);
        fixture.classes.push(class);
        let mut storage = std::vec![Herd::EMPTY; HERDS_MAX];
        let records = [record(0, DEER, false), record(1, WOLF, true)];
        let mut world = fixture.world(7);
        world.set_animals(&records, &mut storage);
        for (x, class) in [(3.5, DEER), (4.5, DEER), (8.5, WOLF), (9.5, WOLF)] {
            world.spawn(0, class, x, 2.5 + x / 4.0, None).unwrap();
        }
        world.assign_herds(0);
        world.step();
        let count = world.herds().all().len();
        assert_eq!(count, 2, "a herd of each");
        for herd in &mut world.herds.herds[..count] {
            herd.due = if herd.kind == 1 { 0 } else { u32::MAX };
            // The step may have run the herds already: start them calm.
            (herd.stalk_at, herd.mode, herd.threat) = (0, CALM, NO_UNIT);
            herd.members.iter_mut().for_each(|m| m.wander_at = u32::MAX);
        }
        let wolves = world.herds().all().iter().position(|h| h.kind == 1).unwrap();
        let deer = world.herds().all()[1 - wolves].members()[0].id;
        body(&mut world, wolves, deer);
    }

    /// The wolves' first calm update finds the deer herd, draws the circle's least radius and
    /// then the next stalk check, and stalks the deer herd's first member (`FUN_0049f5ef`,
    /// `FUN_0049e022`, `FUN_0049f0c3`).
    #[test]
    fn wolves_stalk_the_first_member_of_the_nearest_herd() {
        with_wolves_and_deer(|world, wolves, deer| {
            let mut expected = Random::with_state(world.random_state());
            world.update_herds();
            let _least = expected.range(RING_LOW, RING_HIGH);
            let stalk = expected.integer_stored(30_000, 40_000);
            let herd = world.herds().all()[wolves];
            assert_eq!((herd.mode, herd.threat), (STALKING, deer), "stalking the first deer");
            assert_eq!(world.random_state(), expected.state(), "the radius, then the check");
            assert_eq!(herd.stalk_at, 50 + stalk.unsigned_abs(), "from now");
            assert_eq!(herd.due, 50 + DUE_AFTER, "the calm state's second, though it now stalks");
        });
    }

    /// A herd attacking prey that has died draws a member to keep its wander time, shuffles
    /// its members (one draw for two), clears the others' wander times and draws its calm,
    /// which becomes the stalk check as a time of the game (`FUN_0049f4fb`, `FUN_0049eea6`).
    #[test]
    fn a_dead_prey_calms_the_attackers() {
        with_wolves_and_deer(|world, wolves, _| {
            world.herds.herds[wolves].mode = ATTACKING;
            world.herds.herds[wolves].threat = NO_UNIT;
            let mut expected = Random::with_state(world.random_state());
            world.update_herds();
            let kept = expected.integer_stored(0, 1);
            let swap = expected.integer_stored(0, 1);
            let calm = expected.integer_stored(70_000, 90_000);
            assert_eq!(world.random_state(), expected.state(), "index, shuffle, calm");
            let herd = world.herds().all()[wolves];
            assert_eq!((herd.mode, herd.stalk_at), (CALM, calm.unsigned_abs()));
            let mut order = [herd.members()[0].id, herd.members()[1].id];
            order.swap(1, swap.unsigned_abs() as usize);
            let keeper = order[kept.unsigned_abs() as usize];
            for member in herd.members() {
                let wander = if member.id == keeper { u32::MAX } else { 0 };
                assert_eq!(member.wander_at, wander, "only the drawn member keeps its time");
            }
        });
    }

    /// A ring of four laid round (10, 20) with the least radius 2: the step is π/2 as the
    /// binary's π halves and doubles it, the first member placed a quarter turn round, every
    /// point at the radius from the centre and the last back at the start's angle.
    #[test]
    fn a_circle_lays_its_members_round_the_centre() {
        let mut out = [[0.0f32; 3]; MEMBERS_MAX];
        let points = circle([10.0, 20.0, 1.5], (4, 0.5, 2.0), &mut out);
        assert_eq!(points.len(), 4);
        for p in points {
            let (dx, dy) = (p[0] - 10.0, p[1] - 20.0);
            assert!((dx * dx + dy * dy - 4.0).abs() < 1.0e-4, "on the ring: {p:?}");
            assert_eq!(p[2], 1.5, "the centre's height");
        }
        // One quarter turn of (0, 2) under rows (c, −s), (s, c) is (−2, 0).
        assert!((points[0][0] - 8.0).abs() < 1.0e-5 && (points[0][1] - 20.0).abs() < 1.0e-5);
        assert!((points[3][0] - 10.0).abs() < 1.0e-4 && (points[3][1] - 22.0).abs() < 1.0e-4);
        let lone = circle([3.0, 4.0, 0.0], (1, 0.5, 2.0), &mut out);
        assert_eq!(lone, &[[3.0, 4.0, 0.0]], "a lone member at the centre");
    }

    /// Eight large members widen the ring past its least radius: `8 · 1.5 / 2π`.
    #[test]
    fn large_members_widen_the_ring() {
        let mut out = [[0.0f32; 3]; MEMBERS_MAX];
        let points = circle([0.0, 0.0, 0.0], (8, 1.5, 1.25), &mut out);
        let radius = (X87::load(8.0) * 1.5f32 * RING_PER_SPHERE).store();
        assert!(radius > 1.25, "wider than the least");
        let p = points[7];
        assert!(((p[0] * p[0] + p[1] * p[1]).sqrt() - radius).abs() < 1.0e-4);
    }

    /// Two hulls a gap apart: the distance is the squared gap between their nearest points.
    #[test]
    fn the_hull_distance_is_between_the_nearest_points() {
        let left = [(0, 0), (2, 0), (2, 2), (0, 2)];
        let right = [(5, 1), (7, 1), (7, 3)];
        assert_eq!(hull_distance_squared(&left, &right), 9.0, "(2, 1) to (5, 1)");
        assert_eq!(hull_distance_squared(&[(4, 4)], &[(4, 4)]), 0.0, "the same point");
        assert_eq!(nearest_vertex(&left, (1, 1)), 3, "the last of equals from the back");
    }
}

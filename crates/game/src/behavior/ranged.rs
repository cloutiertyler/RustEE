//! Where an attacker goes when it does not fight hand to hand, or its target is moving
//! (`notes/combat.md` 2.1.3): the attack goal's destination (`EEUGAttackUnit::GetDestination`
//! 0060af05) outside the melee branch.
//!
//! The destination picks by the target. A complex target moving now (its speed `+0x238` above
//! 0) takes the **lead point** (`FUN_0062c963`), every other the **approach point**
//! (`FUN_0062cf6a`, whose hand-to-hand branch is `crate::behavior::melee`). The point found is
//! the goal's (slot 31, `0060b9e8`), so the path's last leg aims at it (`SnapLastWaypoint`) and
//! PrepareToMove compares it.
//!
//! The approach point, for a class with a weapon:
//!
//! 1. the attacker's own position when its weapon already reaches: a direct weapon
//!    (`DirectWeaponInRange_00631444`, `crate::weapon_range::direct_reaches`), or an arrow,
//!    shell or bomb when the squared flat distance to the aim point is at most
//!    `(r + range)²` on the stack, `r` the attacker's inner sphere (`class+0x474`), and its
//!    current mount has an arc (`ProjectileWeaponCanHit_0063189c`, the mount not walked);
//! 2. else two rings round the target's footprint, at `n/2` and `n/2 + 1` with
//!    `n = _ftol(range) − size` held at 0 (`EEGetSortedRingTiles` 0062c443: the ring's sides then
//!    its corners, a corner between two walls left out, sorted by the integer squared distance
//!    from the attacker's truncated position, `LessByTileDistance_006290d7`; ring 0 the
//!    footprint's corner alone); the inner ring appended to the outer, the whole sorted again by
//!    the squared distance from the attacker's position to each tile's corner
//!    (`SortByDistance_00639427`), and the first usable tile's point
//!    (`HasUsableApproachTile_0062c697`, `crate::behavior::approach`);
//! 3. else the target's position, or the centre of its corner tile for a simple target.
//!
//! The lead point, with the target walking toward more than one waypoint: with `A` the
//! attacker's position, `T` the target's, `P` the target's last waypoint, `d = |A − T|`
//! (`GE3DPoint::DistanceTo`, stored) and the two top speeds `s_a`, `s_t`
//! (`GetMaxSpeed_0046123f`), the time `t` to meet solves
//! `(s_a² − s_t²)·t² + 2·cos·s_t·d·t − d² = 0` (`UMQuadraticEquation`, `lle` 1007dfd0), `cos`
//! the angle at `T` between `P − T` and `A − T`. The original's cosine has two slips, kept here:
//! the length of `A − T` sums `2·dz` instead of `dz²`, and the dot product `dz + dz'` instead
//! of `dz·dz'`. The first root not below 0 (the `+` root first) gives the point `s_t·t` ahead
//! of the target along its facing (its transformation applied to `(0, s_t·t, 0)`). The point
//! is kept only when it truncates to a tile of the map; else, or with no root, or one waypoint
//! or none left, the target's position. A target killed earlier in the tick has none left, and
//! neither has one replaced in it (seed 6123 of the party's save of 23:28, tick 883: a Viking
//! whose target a tech upgraded).
//!
//! Each weapon test is followed by the line of fire (`FindLineOfFireBlocker_00637f5a`,
//! `crate::line_of_fire`), as in `crate::weapon_range`. Not ported **[gap]**: a lead point that
//! is not finite (an attacker on its
//! target's position, or a target on its last waypoint with more than one left): the original
//! goes on with the infinities, the port takes the target's position **[port]**.

use super::Target;
use super::approach::{Tiles, sort};
use super::places::Ring;
use crate::scalar::X87;
use crate::units::Unit;
use crate::weapon_range::{Weapon, direct_reaches, flat_squared};
use crate::world::World;

/// The farthest ring the approach point asks for (a port-only bound: the ring of a ranged
/// class's reach, which `World::ring` holds to a footprint of `16 + 2·64`).
const RING_MAX: i32 = 64;
/// The most tiles the two rings hold together.
const BOTH_MAX: usize = 2 * super::places::RING_TILES_MAX;
/// Half a tile (`DAT_00824ad0`): a tile's centre.
const HALF: f32 = 0.5;
/// The quadratic's `4` (`lle` `DAT_100964f0`).
const FOUR: f32 = 4.0;

const _: () = assert!(BOTH_MAX >= 2 * (4 * (16 - 2 + 2 * RING_MAX as usize) + 4));
const _: () = assert!(HALF == 0.5 && FOUR == 4.0);

/// `UMQuadraticEquation` (`lle` 1007dfd0): the roots of `a·t² + b·t + c`, each stored. With
/// `a` 0: none when `b` is 0, else `−c/b` twice. Otherwise the discriminant `b·b − (a·c)·4` as
/// a double, its root unrounded, `(root − b)/(a + a)` and `(−b − root)/(a + a)` with `a + a`
/// stored; a negative discriminant gives NaN roots, as the library's `sqrt` does.
pub(crate) fn quadratic(a: f32, b: f32, c: f32) -> Option<(f32, f32)> {
    if a == 0.0 {
        if b == 0.0 {
            return None;
        }
        let root = (-X87::load(c) / b).store();
        return Some((root, root));
    }
    let discriminant = (X87::load(b) * b - X87::load(a) * c * FOUR).double();
    let twice = (X87::load(a) + a).store();
    let root = root_or_nan(discriminant);
    let first = ((root - b) / twice).store();
    let second = ((X87::load(-b) - root) / twice).store();
    assert!(twice != 0.0 || a.is_nan(), "a is not 0 here");
    assert!(first.is_nan() || second.is_nan() || discriminant >= 0.0, "real roots");
    Some((first, second))
}

/// The library's `sqrt` of a double: the correctly rounded root, NaN for a negative value or
/// NaN, infinity for infinity.
fn root_or_nan(value: f64) -> X87 {
    if value.is_nan() || value < 0.0 {
        return X87::load_double(f64::NAN);
    }
    if value.is_infinite() {
        return X87::load_double(value);
    }
    let root = X87::load_double(value).sqrt();
    assert!(root.double() >= 0.0, "a root");
    root
}

/// The tiles of ring `ring` round the `size`-square footprint at `corner`, sorted by the
/// integer squared distance from `from` (`EEGetSortedRingTiles` 0062c443), appended to `out`.
fn sorted_ring(
    world: &World<'_>,
    from: (i32, i32),
    (corner, size): ((i32, i32), i32),
    ring: i32,
    out: &mut [(f32, (i32, i32))],
) -> usize {
    assert!((0..=RING_MAX).contains(&ring), "a bounded ring");
    if ring < 1 {
        out[0] = (0.0, corner);
        return 1;
    }
    let mut tiles = Ring::new();
    let low = (corner.0 - ring + 1, corner.1 - ring + 1);
    world.ring(low, size - 2 + 2 * ring, true, &mut tiles);
    let mut keyed = [(0i64, (0i32, 0i32)); super::places::RING_TILES_MAX];
    let count = tiles.tiles().len();
    for (slot, &tile) in keyed.iter_mut().zip(tiles.tiles()) {
        let (dx, dy) = (i64::from(tile.0 - from.0), i64::from(tile.1 - from.1));
        *slot = (dx * dx + dy * dy, tile);
    }
    sort(&mut keyed[..count]);
    for (slot, (_, tile)) in out.iter_mut().zip(&keyed[..count]) {
        slot.1 = *tile;
    }
    assert!(count <= out.len(), "the rings fit");
    count
}

/// Which branch of the approach (`FUN_0062cf6a`) gave its point, for the height it stores.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stood {
    /// Already in range: the attacker's own position, its height with it.
    Here,
    /// A ring tile's standing point or the target tile's centre: x and y only.
    Spot,
    /// The complex target's own position (slot `0x5c`), its height with it.
    Target,
}

/// Who asks the attack goal for its point (0060af05's caller), which decides the buffer it
/// passes (`param_3`) and whether a hand-to-hand attacker may give its target up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Asker {
    /// PrepareToMove (006222a8): a zeroed buffer; the target may be given up.
    PrepareToMove,
    /// RepathAroundObstacle (006225e7): the buffer holds the goal's own point (slot 10, read at
    /// 00622687) with its height; the target may be given up, and the point is then the
    /// buffer's, as the search left it.
    Repath((f32, f32, f32)),
    /// An airplane's PrepareToMove (005fbba0): as [`Asker::Other`], but a dead target counts.
    Flight,
    /// The port's own askers (waypoint replanning, a helicopter's flight), which lead to the
    /// target's tile where nothing is found **[port]**, the buffer the height stored before.
    Other,
}

impl World<'_> {
    /// The attack goal's point for unit `index` (0060af05): the lead point for a moving complex
    /// target, the hand-to-hand branch for a melee class (`Some(None)` once it gave its target
    /// up from PrepareToMove; `None` where the port leads to the target's tile), the approach
    /// point otherwise. `None` for any other goal.
    ///
    /// Neither 0060af05 nor what it calls asks whether the target lives, so PrepareToMove and
    /// RepathAroundObstacle lead to one that died earlier in the same tick, where its body
    /// lies (neoee-31, tick 10110); the script's EnemyUnitDestroyed ends the goal later. Nor do
    /// they ask whether it is on the map ([`World::point_off_the_map`]).
    ///
    /// The point's height is kept as `Unit::lead_height` (slot 31, `0060b9e8`, stores all three
    /// floats of the buffer the caller passed): the lead point's own; the attacker's own
    /// position's (`+0x15c`) when it already reaches (`FUN_0062cf6a`'s `LAB_0062d046`, both
    /// branches); the target's position's when the approach falls back to it (slot `0x5c`);
    /// and for a ring or melee spot, which writes only x and y (`FUN_0062bfca`,
    /// `FUN_0063234d`), the buffer's ([`Asker`]).
    #[allow(clippy::option_option, reason = "no answer, or the answer that leads nowhere")]
    pub(crate) fn attack_point(&mut self, index: u32, asker: Asker) -> Option<Option<(f32, f32)>> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Unit { id, .. } = unit.goal.target else { return None };
        if id == unit.id {
            return None;
        }
        self.with_old_in_place(id, |world| world.attack_point_of(index, id, asker))
    }

    /// [`World::attack_point`] for the target `id`, in its slot even when replaced this tick.
    #[allow(clippy::option_option, reason = "as World::attack_point")]
    fn attack_point_of(&mut self, index: u32, id: u32, asker: Asker) -> Option<Option<(f32, f32)>> {
        let unit = self.units()[crate::map::index(index)];
        assert!(id != unit.id, "never itself");
        // One made anew this tick is a dead one, led to where it stands.
        let target = self.named_slot(id).filter(|t| {
            let aimed = &self.units()[crate::map::index(*t)];
            (aimed.id == id && aimed.standing() && !aimed.held) || asker != Asker::Other
        })?;
        let aimed = self.units()[crate::map::index(target)];
        if aimed.held {
            return self.point_off_the_map(index, target, asker);
        }
        let complex = crate::units::is_complex(self.class_of(&aimed), aimed.class);
        // The buffer's height for a spot that writes only x and y (doc above).
        let buffer = match asker {
            Asker::PrepareToMove => Some(0.0),
            Asker::Repath(point) => Some(point.2),
            Asker::Flight | Asker::Other => unit.lead_height,
        };
        // The whole point, for a hand-to-hand attacker, which may give its target up.
        let passed = match asker {
            Asker::PrepareToMove => Some((0.0, 0.0, 0.0)),
            Asker::Repath(point) => Some(point),
            Asker::Flight | Asker::Other => None,
        };
        let (point, height) = if complex && aimed.speed > 0.0 {
            // The goal may still name a unit replaced earlier in the tick, killed with its speed
            // and no waypoint; the one standing there now walks on along the old one's.
            let named = self.unit_or_replaced(id).expect("the target found above");
            let (x, y, z) = self.lead_point(&unit, &named);
            ((x, y), Some(z))
        } else if self.class_of(&unit).melee {
            match self.melee_destination(index, target, passed) {
                super::melee::Melee::Here(point) => (point, Some(unit.z)),
                super::melee::Melee::Spot(point) => (point, buffer),
                // Nothing is written: PrepareToMove's zeroed point is claimed.
                super::melee::Melee::TargetTile => {
                    self.claim_point(index, (0.0, 0.0, 0.0));
                    return None;
                }
                super::melee::Melee::GivenUp(left) => return self.given_up(index, left),
            }
        } else {
            // The buffer's height stands with every point tried (`crate::group_claims`).
            let (point, stood) = self.approach_point(index, target, buffer.unwrap_or(0.0));
            let height = match stood {
                Stood::Here => Some(unit.z),
                Stood::Spot => buffer,
                Stood::Target => Some(aimed.z),
            };
            (point, height)
        };
        // In a group the point is claimed (`ClaimPoint_005df33d`, `crate::group_claims`) with
        // the height stored; with none stored yet, the target's.
        self.claim_point(index, (point.0, point.1, height.unwrap_or(aimed.z)));
        self.unit_mut(index).lead_height = height;
        assert!(height.is_none_or(f32::is_finite), "a height");
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        // A flier off the map (`crate::off_map`), the attacker or its target, may give a
        // point off it.
        let flown = unit.off_map.is_some() || aimed.off_map.is_some();
        // So may a lead point, by less than a tile ([`World::lead_point`]).
        assert!(flown || (point.0 > -1.0 && point.1 > -1.0), "a point on the map");
        Some(Some((point.0, point.1)))
    }

    /// [`World::attack_point`] for a target that boarded or went into a building earlier in the
    /// same tick: it stands still at (-10000, -10000) at its old height
    /// (`TakeUnitOffMap_005ef8a8`), where no weapon reaches and no ring tile can be stood on
    /// (`IsTilePassableForUnit_0062c7c8` finds no tile), so the point is its own position. A
    /// hand-to-hand attacker finds none of the eight points round it, gives it up, finds nobody
    /// near there either, and goes on toward what the search left: that position again. NeoEE's
    /// Rock Thrower in mixed game 322 (tick 6,789) set out so after a citizen used up by a
    /// building.
    #[allow(clippy::option_option, reason = "as World::attack_point")]
    fn point_off_the_map(
        &mut self,
        index: u32,
        target: u32,
        asker: Asker,
    ) -> Option<Option<(f32, f32)>> {
        assert!(asker != Asker::Other, "the port's own askers want a tile of the map");
        let (unit, held) =
            (self.units()[crate::map::index(index)], self.units()[crate::map::index(target)]);
        assert!(held.held, "off the map");
        let off = crate::missiles::OFF_MAP;
        if self.class_of(&unit).melee {
            self.mark_unreachable(index, target);
        }
        self.claim_point(index, (off, off, held.z));
        self.unit_mut(index).lead_height = Some(held.z);
        Some(Some((off, off)))
    }

    /// After a hand-to-hand attacker gave its target up (`HandleUnreachableTarget_0062cd76`,
    /// which may have set a new one), 0060af05 goes on: slot 31 stores the caller's buffer as
    /// the goal's point, the target's tile is recorded, and the buffer is claimed in the
    /// unit's group. PrepareToMove's buffer comes in zeroed (006222a8), RepathAroundObstacle's
    /// holds the goal's own point; `left` is what the search left there
    /// ([`World::melee_destination`]), and either then steers for it.
    #[allow(clippy::option_option, reason = "as World::attack_point")]
    fn given_up(&mut self, index: u32, left: (f32, f32, f32)) -> Option<Option<(f32, f32)>> {
        assert!(self.units()[crate::map::index(index)].alive, "the living give up");
        let (x, y, z) = left;
        assert!(x.is_finite() && y.is_finite() && z.is_finite(), "the goal's point");
        self.claim_point(index, (x, y, z));
        self.unit_mut(index).lead_height = Some(z);
        Some(Some((x, y)))
    }

    /// Whether unit `index`'s weapon already reaches the unit at `target` as the approach point
    /// asks (`FUN_0062cf6a`'s first test).
    fn ranged_reaches(&self, index: u32, target: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let aimed = self.units()[crate::map::index(target)];
        let class = self.class_of(&unit);
        let range = class.range;
        let aim = self.struck_point(&aimed);
        let squared = flat_squared((unit.x, unit.y), (aim[0], aim[1]));
        let reaches = match self.weapon_of(&unit) {
            Weapon::Lobbed => {
                // `(r + range)·(r + range)` on the stack, the squared distance unrounded.
                let reach = X87::load(class.inner_collision_sphere) + range;
                squared <= reach * reach && self.mount_reaches(index, target, aim)
            }
            Weapon::Direct => {
                let target_class = self.class_of(&aimed);
                let building = crate::units::is_building(target_class)
                    .then_some(target_class.inner_collision_sphere);
                direct_reaches(squared, range, building) && self.fire_clear(&unit, &aimed)
            }
            Weapon::Melee => unreachable!("the melee branch is the caller's"),
        };
        assert!(unit.id != aimed.id, "never itself");
        assert!(aim.iter().all(|v| v.is_finite()), "an aim point");
        reaches
    }

    /// The approach point (`FUN_0062cf6a` outside its melee branch) for unit `index` attacking
    /// the unit at `target`, and which of its branches gave it (for the height stored with it).
    /// `height` is the caller's buffer's.
    #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
    fn approach_point(&self, index: u32, target: u32, height: f32) -> ((f32, f32), Stood) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        assert!(crate::map::index(target) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        let aimed = self.units()[crate::map::index(target)];
        if self.ranged_reaches(index, target) {
            return ((unit.x, unit.y), Stood::Here);
        }
        let (corner, size) = self.footprint(&aimed);
        let reach = X87::load(self.class_of(&unit).range).truncate() - size;
        let half = (reach.max(0) / 2).min(RING_MAX - 1);
        let from = (X87::load(unit.x).truncate(), X87::load(unit.y).truncate());
        let mut both = [(0.0f32, (0i32, 0i32)); BOTH_MAX];
        let outer = sorted_ring(self, from, (corner, size), half + 1, &mut both);
        let inner = sorted_ring(self, from, (corner, size), half, &mut both[outer..]);
        let count = outer + inner;
        for slot in &mut both[..count] {
            let (x, y) = slot.1;
            let dy = X87::load(unit.y) - X87::load(y as f32);
            let dx = X87::load(unit.x) - X87::load(x as f32);
            slot.0 = (dy * dy + dx * dx).store();
        }
        sort(&mut both[..count]);
        let mut tiles = Tiles::new();
        both[..count].iter().for_each(|(_, tile)| tiles.push(*tile));
        let mut last = (0.0, 0.0, height);
        if let Some(point) = self.first_standing_point_into(&unit, &aimed, &tiles, &mut last) {
            return (point, Stood::Spot);
        }
        assert!(count >= 1, "ring 0 holds the corner");
        if crate::units::is_complex(self.class_of(&aimed), aimed.class) {
            ((aimed.x, aimed.y), Stood::Target)
        } else {
            // The tile's centre writes x and y only, as a ring point does.
            ((corner.0 as f32 + HALF, corner.1 as f32 + HALF), Stood::Spot)
        }
    }

    /// The lead point (`FUN_0062c963`) of `attacker` on the moving `target`, with its height:
    /// the transformed point's third float, or the target's own height with its position.
    pub(crate) fn lead_point(&self, attacker: &Unit, target: &Unit) -> (f32, f32, f32) {
        let here = (target.x, target.y, target.z);
        if target.waypoints_left() <= 1 {
            return here;
        }
        let a = [attacker.x, attacker.y, attacker.z];
        let t = [target.x, target.y, target.z];
        // `GetPathStart` (005ec49b) answers the deque's front, the waypoint the body walks to
        // (read in the disassembly: the start index `+0x88`), not the path's end.
        let front = usize::from(target.waypoint_next);
        let (px, py) = target.waypoint_point(front);
        let p = [px, py, target.waypoint_heights[front]];
        let distance = crate::flight::distance((a[0], a[1], a[2]), (t[0], t[1], t[2])).store();
        let own_speed = self.top_speed_of(attacker);
        let speed = self.top_speed_of(target);
        let cosine = lead_cosine(a, t, p);
        let quadratic_a = if own_speed == speed {
            0.0
        } else {
            (X87::load(own_speed) * own_speed - X87::load(speed) * speed).store()
        };
        let quadratic_b = {
            let product = cosine * speed * distance;
            (product + product).store()
        };
        let quadratic_c = (-(X87::load(distance) * distance)).store();
        let Some((first, second)) = quadratic(quadratic_a, quadratic_b, quadratic_c) else {
            return here;
        };
        let time = if first >= 0.0 {
            first
        } else if second >= 0.0 {
            second
        } else {
            return here;
        };
        let ahead = (X87::load(time) * speed).store();
        let point = crate::turrets::apply(&self.placement(target), [0.0, ahead, 0.0], true);
        if !point[0].is_finite() || !point[1].is_finite() {
            return here;
        }
        let tile = (X87::load(point[0]).truncate(), X87::load(point[1]).truncate());
        if self.map_tile(tile).is_none() {
            return here;
        }
        assert!(point[0] >= -1.0 && point[1] >= -1.0, "truncated onto the map");
        assert!(point[2].is_finite(), "a height");
        // A point less than a tile past the edge truncates onto the map and stays where it is:
        // PrepareToMove floors it, and the path request brings that tile to the map's nearest,
        // half a tile along the diagonal (`crate::group_move::goal_tile`).
        (point[0], point[1], point[2])
    }
}

/// The lead point's cosine (`FUN_0062c963`): `V = P − T` and `W = A − T`, each component
/// stored; `|W|` the double root of `(Wy² + Wx²) + 2·Wz`, with `Wx` unrounded from the stack,
/// stored; the dot `(Vy·Wy + (Vz + Wz)) + Vx·Wx` stored; `|V|` the double root of
/// `(Vz² + Vy²) + Vx²`; the cosine `dot / (|V|·|W|)` on the stack. NaN where a root's argument
/// is negative.
fn lead_cosine(a: [f32; 3], t: [f32; 3], p: [f32; 3]) -> X87 {
    let v = [0, 1, 2].map(|axis| (X87::load(p[axis]) - t[axis]).store());
    let raw_x = X87::load(a[0]) - t[0];
    let w = [raw_x.store(), (X87::load(a[1]) - t[1]).store(), (X87::load(a[2]) - t[2]).store()];
    let w_squared = X87::load(w[1]) * w[1] + raw_x * raw_x + (X87::load(w[2]) + w[2]);
    let w_length = root_or_nan(w_squared.double()).store();
    let dot = (X87::load(v[1]) * w[1] + (X87::load(v[2]) + w[2]) + X87::load(v[0]) * w[0]).store();
    let v_squared = X87::load(v[2]) * v[2] + X87::load(v[1]) * v[1] + X87::load(v[0]) * v[0];
    let v_length = root_or_nan(v_squared.double());
    let cosine = X87::load(dot) / (v_length * w_length);
    assert!(v.iter().all(|c| c.is_finite()), "points on the map");
    assert!(w.iter().all(|c| c.is_finite()), "points on the map");
    cosine
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// `UMQuadraticEquation` as the library computes it: the `+` root first, `−c/b` twice for
    /// `a` 0, nothing for `a` and `b` 0, and NaN roots for a negative discriminant.
    #[test]
    fn the_quadratic_is_the_librarys() {
        // t² − 3t + 2 = (t − 1)(t − 2).
        assert_eq!(quadratic(1.0, -3.0, 2.0), Some((2.0, 1.0)));
        assert_eq!(quadratic(0.0, 2.0, -4.0), Some((2.0, 2.0)));
        assert_eq!(quadratic(0.0, 0.0, 1.0), None);
        let (first, second) = quadratic(1.0, 0.0, 1.0).unwrap();
        assert!(first.is_nan() && second.is_nan(), "no real root");
        // a < 0, as when the target is faster: −t² + 2t + 3 = −(t − 3)(t + 1).
        assert_eq!(quadratic(-1.0, 2.0, 3.0), Some((-1.0, 3.0)));
    }

    /// The cosine of a target walking straight away from its attacker is 1, and straight toward
    /// it −1; the height slips change it once the heights differ.
    #[test]
    fn the_cosine_keeps_the_originals_slips() {
        let level = lead_cosine([0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 5.0, 0.0]);
        assert_eq!(level.double(), -1.0, "the target walks away: A − T against P − T");
        let toward = lead_cosine([0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 1.0, 0.0]);
        assert_eq!(toward.double(), 1.0);
        // A 0.5 above T: |W|² is 4 + 2·0.5 = 5, the dot (−1)(−2) + (0 + 0.5) = 2.5.
        let raised = lead_cosine([0.0, 0.0, 0.5], [0.0, 2.0, 0.0], [0.0, 1.0, 0.0]);
        let expected = 2.5 / (1.0 * f64::from(crate::scalar::sqrt(5.0)));
        assert_eq!(raised.double(), expected);
    }

    /// A ranged attacker in reach stays where it is; one out of reach goes to a tile of the
    /// rings round its target, at the reach's distance and the nearest to it.
    #[test]
    fn an_archer_goes_to_the_ring_at_its_reach() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].range = 6.0;
        fixture.classes[1].inner_collision_sphere = 0.3;
        fixture.classes[4].maximum_velocity = 0.0;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let archer = world.spawn(1, 1, 24.5, 32.5, None).unwrap();
        let target = world.spawn(2, 4, 32.5, 32.5, None).unwrap();
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        let tile = (32, 32);
        world.unit_mut(a).goal = super::super::Goal {
            target: Target::Unit { id: target, tile },
            player: true,
            attempts: 0,
        };
        let point = world.attack_point(a, Asker::Other).unwrap().unwrap();
        // Range 6 less a footprint of 1: rings 2 and 3, the nearest tiles three to the west,
        // (29, 32) and (29, 33) tied on the distance to their corners.
        assert_eq!(super::super::approach::floor(point.0), 29, "{point:?}");
        assert!((32..=33).contains(&super::super::approach::floor(point.1)), "{point:?}");
        assert_eq!(world.units()[a as usize].claim, None, "in no group, nothing claimed");
        // In a group PrepareToMove claims the ring tile's point at its zeroed buffer's height
        // (0060af05, ClaimPoint), not the target's, a building's a hundredth up.
        world.unit_mut(a).group = 1;
        let asked = world.attack_point(a, Asker::PrepareToMove);
        assert_eq!(asked, Some(Some(point)), "the same point");
        assert_eq!(world.units()[a as usize].claim, Some((point.0, point.1, 0.0)), "claimed");
        let near = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
        let n = world.index_of(near).unwrap();
        assert!(world.ranged_reaches(n, t), "two tiles off, within 6");
        assert_eq!(world.approach_point(n, t, 0.0).0, (30.5, 32.5), "it stays");
    }

    /// The height the attack goal stores with its point (0060af05 through slot 31, all three
    /// floats of the caller's buffer): a ring spot writes x and y only, so PrepareToMove's
    /// zeroed buffer gives 0 and a repath's (the goal's own point) keeps the height before; an
    /// attacker already in range stores its own position, height and all.
    #[test]
    fn the_goal_keeps_the_height_its_branch_wrote() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].range = 6.0;
        // A simple target: a complex one with no standing spot gives its own height.
        (fixture.classes[4].maximum_velocity, fixture.classes[4].unit_class) = (0.0, 0);
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let archer = world.spawn(1, 1, 24.5, 32.5, None).unwrap();
        let target = world.spawn(2, 4, 32.5, 32.5, None).unwrap();
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        world.unit_mut(t).z = 2.0;
        let goal = super::super::Goal {
            target: Target::Unit { id: target, tile: (32, 32) },
            player: true,
            attempts: 0,
        };
        world.unit_mut(a).goal = goal;
        world.unit_mut(a).lead_height = Some(1.25);
        world.attack_point(a, Asker::Other).unwrap().unwrap();
        assert_eq!(world.units()[crate::map::index(a)].lead_height, Some(1.25), "kept");
        world.attack_point(a, Asker::PrepareToMove).unwrap().unwrap();
        assert_eq!(world.units()[crate::map::index(a)].lead_height, Some(0.0), "zeroed");
        let near = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
        let n = world.index_of(near).unwrap();
        world.unit_mut(n).goal = goal;
        world.unit_mut(n).z = 0.75;
        assert_eq!(world.attack_point(n, Asker::Other), Some(Some((30.5, 32.5))), "in range");
        assert_eq!(world.units()[crate::map::index(n)].lead_height, Some(0.75), "its own");
    }

    /// A lead point less than a tile past the map's edge stays there (NeoEE, mixed game 322,
    /// tick 11839): it truncates to a tile of the map, so it is kept, and its floor's nearest
    /// tile, a step along the diagonal, is where the attacker plans to.
    #[test]
    fn a_lead_point_just_past_the_edge_leads_along_the_diagonal() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].maximum_velocity = 3.0;
        fixture.classes[2].maximum_velocity = 1.0;
        fixture.classes[2].unit_class = 5;
        let mut world = fixture.world(3);
        let column = (0..64).find(|&x| world.map().tile(x, 0).is_some()).expect("row 0");
        let x = column as f32 + 0.5;
        world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        world.spawn(2, 2, x, 3.25, None).unwrap();
        let (mut attacker, mut aimed) = (world.units()[0], world.units()[1]);
        (attacker.x, attacker.y) = (x - 10.0, 3.25);
        let up = u16::try_from(column).unwrap();
        (aimed.waypoints[0], aimed.waypoints[1]) = ((up, 1), (up, 0));
        (aimed.waypoint_count, aimed.waypoint_next, aimed.yaw) = (2, 0, core::f32::consts::PI);
        let point = world.lead_point(&attacker, &aimed);
        assert!(point.1 > -1.0 && point.1 < 0.0, "{point:?}: 3.54 tiles ahead");
        assert_eq!(crate::behavior::approach::floor(point.0), i32::from(up), "{point:?}");
        let tile = crate::group_move::goal_tile(world.map(), [point.0, point.1, 0.0]);
        assert_eq!(tile, (up + 1, 0), "not the tile it truncates to");
        // The whole order: the goal keeps the point itself and plans to that tile.
        let id = world.units()[1].id;
        let target = Target::Unit { id, tile: (up, 3) };
        world.set_war(1, 2, true);
        world.units[0] = attacker;
        world.units[1] = aimed;
        world.unit_mut(1).speed = 1.0;
        world.unit_mut(0).goal = super::super::Goal { target, player: true, attempts: 0 };
        let planned = world.goal_destination_giving_up(0);
        assert_eq!(planned, Some((column + 1, 0)), "along the diagonal");
        assert_eq!(world.units()[0].approach, Some((point.0, point.1)), "as it was found");
    }

    /// A faster attacker meets a target walking off at right angles ahead of it (`FUN_0062c963`):
    /// the cosine is 0, so `(s_a² − s_t²)·t² = d²` and the point is `s_t·t` along the target's
    /// facing: here speeds 3 and 1, 10 tiles apart, so `t = 10/√8` and the point 3.5355 ahead.
    /// The cosine is taken to the waypoint walked to, the deque's front (`GetPathStart`
    /// 005ec49b), not the path's end, which turns off along x here. With one waypoint left, or
    /// none, the target's own position is taken.
    #[test]
    fn the_lead_point_is_ahead_of_a_target_walking_off() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].maximum_velocity = 3.0;
        fixture.classes[2].maximum_velocity = 1.0;
        fixture.classes[2].unit_class = 5;
        let mut world = fixture.world(3);
        let attacker = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let target = world.spawn(2, 2, 40.5, 30.5, None).unwrap();
        let (a, t) = (world.index_of(attacker).unwrap(), world.index_of(target).unwrap());
        let walker = world.unit_mut(t);
        walker.waypoints[0] = (40, 40);
        walker.waypoints[1] = (50, 40);
        (walker.waypoint_count, walker.waypoint_next) = (2, 0);
        let (attacker, aimed) = (world.units()[a as usize], world.units()[t as usize]);
        let point = world.lead_point(&attacker, &aimed);
        let ahead = 10.0_f32 / 8.0_f32.sqrt();
        assert_eq!(point.0, 40.5, "straight along its facing");
        assert!((point.1 - (30.5 + ahead)).abs() < 1e-3, "{point:?}");
        assert_eq!(point.2, 0.0, "a level target's height through its transformation");
        (world.unit_mut(t).waypoint_count, world.unit_mut(t).z) = (1, 1.25);
        let aimed = world.units()[t as usize];
        assert_eq!(world.lead_point(&attacker, &aimed), (40.5, 30.5, 1.25), "one waypoint: here");
    }

    /// A walking target that a tech replaced earlier in the tick is led to where it stood: the
    /// goal names the old unit until the tick's end, whose kill popped its waypoints
    /// (`StopMoving` 005e9770) and left its speed. The new unit walks on along them, and the
    /// point is ahead of it again once the goal names it.
    #[test]
    fn a_walking_target_replaced_in_the_same_tick_is_not_led() {
        let aim = |id| super::super::Goal {
            target: Target::Unit { id, tile: (40, 30) },
            player: true,
            attempts: 0,
        };
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].maximum_velocity = 3.0;
        fixture.classes[1].range = 2.0;
        for class in [2, 3] {
            fixture.classes[class].maximum_velocity = 1.0;
            fixture.classes[class].unit_class = 5;
        }
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let attacker = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let old = world.spawn(2, 2, 40.5, 30.5, None).unwrap();
        let (a, t) = (world.index_of(attacker).unwrap(), world.index_of(old).unwrap());
        let walker = world.unit_mut(t);
        walker.waypoints[0] = (40, 40);
        walker.waypoints[1] = (50, 40);
        (walker.waypoint_count, walker.waypoint_next, walker.speed) = (2, 0, 1.0);
        world.unit_mut(a).goal = aim(old);
        let ahead = world.attack_point(a, Asker::PrepareToMove).flatten().unwrap();
        assert!(ahead.1 > 33.0, "ahead of a walker: {ahead:?}");
        world.added.ticking = true;
        world.convert_units(2, 2, 3);
        let walker = world.units()[crate::map::index(t)];
        assert!(walker.id != old && walker.speed > 0.0, "a new unit, walking on");
        assert_eq!(walker.waypoints_left(), 2, "the way it had");
        let stood = world.attack_point(a, Asker::PrepareToMove);
        assert_eq!(stood, Some(Some((40.5, 30.5))), "where the old one stood");
        world.unit_mut(a).goal = aim(walker.id);
        assert_eq!(world.attack_point(a, Asker::PrepareToMove).flatten(), Some(ahead), "led again");
    }

    /// A target slower than its attacker is caught where the roots say; one that is faster and
    /// walking away is never caught, and the point is where it stands (no root at or above 0).
    #[test]
    fn a_target_that_cannot_be_caught_is_aimed_at_where_it_stands() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].maximum_velocity = 1.0;
        fixture.classes[2].maximum_velocity = 3.0;
        fixture.classes[2].unit_class = 5;
        let mut world = fixture.world(3);
        let attacker = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let target = world.spawn(2, 2, 30.5, 40.5, None).unwrap();
        let (a, t) = (world.index_of(attacker).unwrap(), world.index_of(target).unwrap());
        let walker = world.unit_mut(t);
        walker.waypoints[0] = (30, 45);
        walker.waypoints[1] = (30, 55);
        (walker.waypoint_count, walker.waypoint_next) = (2, 0);
        let (attacker, aimed) = (world.units()[a as usize], world.units()[t as usize]);
        // Away from the attacker, both roots are negative.
        assert_eq!(world.lead_point(&attacker, &aimed), (30.5, 40.5, 0.0));
    }

    /// The attack goal has a point only for a unit target other than the attacker, not held by
    /// another (0060af05): a place or itself gives none, nor a dead one for the port's own
    /// askers.
    #[test]
    fn only_another_unit_is_a_target() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].range = 6.0;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let archer = world.spawn(1, 1, 24.5, 32.5, None).unwrap();
        let victim = world.spawn(2, 4, 32.5, 32.5, None).unwrap();
        let (a, v) = (world.index_of(archer).unwrap(), world.index_of(victim).unwrap());
        let aim = |target| super::super::Goal { target, player: true, attempts: 0 };
        world.unit_mut(a).goal = aim(Target::location(30, 30));
        assert_eq!(world.attack_point(a, Asker::Other), None, "a place is no unit");
        world.unit_mut(a).goal = aim(Target::Unit { id: archer, tile: (24, 32) });
        assert_eq!(world.attack_point(a, Asker::Other), None, "never itself");
        world.unit_mut(a).goal = aim(Target::Unit { id: victim, tile: (32, 32) });
        assert!(world.attack_point(a, Asker::Other).is_some(), "a living enemy");
        (world.unit_mut(v).alive, world.unit_mut(v).hit_points) = (false, 0);
        assert_eq!(world.attack_point(a, Asker::Other), None, "a dead target");
    }

    /// PrepareToMove goes on toward a target killed since the script chose to follow it:
    /// 0060af05 asks only its speed. The kill leaves the speed (`StopMoving` 005e9770 pops the
    /// waypoints), so it leads to the body itself (`FUN_0062c963` with no waypoint left). The
    /// attacker plans, and does not go Idle.
    #[test]
    fn a_target_killed_in_the_same_tick_is_still_walked_to() {
        use crate::behavior::action;
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].range = 2.0;
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let archer = world.spawn(1, 1, 26.5, 31.5, None).unwrap();
        let victim = world.spawn(2, 1, 36.25, 31.5, None).unwrap();
        let (a, v) = (world.index_of(archer).unwrap(), world.index_of(victim).unwrap());
        world.unit_mut(a).goal = super::super::Goal {
            target: Target::Unit { id: victim, tile: (36, 31) },
            player: true,
            attempts: 0,
        };
        world.unit_mut(a).action = action::PREPARE_TO_MOVE;
        (world.unit_mut(v).speed, world.unit_mut(v).hit_points) = (0.5, 0);
        world.kill(v);
        assert_eq!(world.attack_point(a, Asker::PrepareToMove), Some(Some((36.25, 31.5))));
        world.enter(a, action::PREPARE_TO_MOVE);
        assert_eq!(world.units()[crate::map::index(a)].action, action::PREPARE_TO_MOVE);
        assert!(world.units()[crate::map::index(a)].waypoints_left() > 0, "on its way");
    }

    /// PrepareToMove goes on toward a target that went into a building since the script chose to
    /// follow it: 0060af05 leads to its place off the map, whose tile the path request holds to
    /// the map (`FUN_004a668a`). A shooter and a hand-to-hand attacker both keep the goal and
    /// plan, only the second giving the target up, and the script drops it at its next
    /// EnemyUnitDestroyed; the port's own askers still find no point.
    #[test]
    fn a_target_gone_inside_in_the_same_tick_is_still_set_out_for() {
        use crate::behavior::action;
        for melee in [false, true] {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            fixture.classes[1].range = 2.0;
            fixture.classes[1].unit_class = 5;
            fixture.classes[1].melee = melee;
            let mut world = fixture.world(3);
            world.set_war(1, 2, true);
            let thrower = world.spawn(1, 1, 26.5, 31.5, None).unwrap();
            let victim = world.spawn(2, 1, 36.25, 31.5, None).unwrap();
            let (a, v) = (world.index_of(thrower).unwrap(), world.index_of(victim).unwrap());
            let target = Target::Unit { id: victim, tile: (36, 31) };
            world.unit_mut(a).goal = super::super::Goal { target, player: true, attempts: 0 };
            world.unit_mut(a).action = action::PREPARE_TO_MOVE;
            world.unit_mut(v).held = true;
            assert_eq!(world.attack_point(a, Asker::Other), None, "a tile of the map only");
            world.enter(a, action::PREPARE_TO_MOVE);
            let unit = world.units()[crate::map::index(a)];
            assert_eq!(unit.action, action::PREPARE_TO_MOVE, "melee {melee}: not Idle");
            // The route may put waypoints of its own in front of the order.
            let led = unit.chain.head(&unit.goal).is_some();
            let order = if led { unit.chain.order } else { unit.goal };
            assert_eq!(order.target, target, "melee {melee}: the goal and its tile kept");
            assert_eq!(unit.approach, Some((-10_000.0, -10_000.0)), "melee {melee}: its place");
            assert!(unit.waypoints_left() > 0, "melee {melee}: on its way");
            assert_eq!(world.marked_unreachable(a, v, false), melee, "only a melee one gives up");
        }
    }
}

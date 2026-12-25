//! A unit stepping round what blocks it (`notes/movement.md` 3.3): RepathAroundObstacle
//! (action 9002, class slot 53, `EEUnitClass::RepathAroundObstacle` 006225e7), the blocker
//! GetNextMoveWaypoint finds on the next waypoint's tile (slot 50, 00620c31), and the tiles a
//! repath leaves its unit's searches to avoid (`+0x194`).
//!
//! **The entry** (read from the disassembly). With a head goal (`+0x1f0`), a hand-to-hand class
//! (`class+0x61a`) still moving whose order (`+0x1ec`) attacks a unit, and whose head's point
//! (slot 10) lies within `2r + 5` of it (`GE3DPoint::DistanceToSquared` from its position, `r`
//! its inner sphere), stops; then, on the order's first such sidestep (`+0x3c` 0), it gives a
//! wall target, or any target of an order no player gave, up for another within its reach
//! ([`World::melee_retarget`]), and failing that steps aside ([`World::melee_sidestep`]). Every
//! other entry clears the attack order's sidestep count and takes the local path:
//!
//! 1. The point ahead is the next waypoint, or with none (or a ship with fewer than three) the
//!    head's destination (slot 2; a point off the map keeps the tile its floors name,
//!    [`World::goal_point_tile`]), or the unit's position. On that tile already, the unit has
//!    arrived (`+0x33f`, order code 8) and nothing more is done.
//! 2. The unit's avoided tiles are cleared, and the waypoint to reach is chosen: for a land
//!    class the eighth ahead (or the last); for a ship or flier the first 6 or more tiles from
//!    its body (`FUN_0060a86b` against 36), else the last.
//! 3. Avoided from now on: the blocker (`+0x20c`), its footprint when its sphere is 2 or more
//!    (`ListUnitFootprintTiles_0063305a`: a one-tile class's disk of its sphere, else its
//!    footprint), else its tile; the two corners of a diagonal step to the point ahead; the next
//!    waypoint when another follows; and the tiles between the unit's and the point ahead's
//!    (`RasterizeTileLine_0063379d` without its ends, thin); of these last three, never the
//!    tile of the waypoint to reach (one list, copied without it, 0062303b to 006230a8).
//!    The blocker is let go and the time blocked cleared.
//! 4. A local search from the unit's tile to the waypoint (`FindLocalPath_004a1e11`: a box of 50
//!    tiles each way, 50 expansions, the bounded machine; the sea modifier for a ship, with the
//!    goal's `+0xa2` set, so no footprint radius and no ring). A path of two or more tiles
//!    ending there has its last tile swapped for the waypoint's point, the waypoints beyond it
//!    joined on (`MergeWaypoints` 004a2034), the unit stopped, and every tile but the last
//!    pushed (unforced), from the second when the first is the unit's own: the arrival flag is
//!    cleared and the order code set to 1. Otherwise a second failure in a row (order code 2)
//!    gives the goal up: stopped, physics action 6, FindNewResource for a gatherer at a tree,
//!    else Idle; a first sets the order code to 2.
//!
//! The avoided tiles stay with the unit until a path is delivered to it (`World::install`:
//! `InstallDeliveredPath_004a2b29`, `FUN_004a32c0` and `BoundedLocalPathSearch_004a24e1` each
//! empty them), or its next repath. The local search delivers nothing, so it and the first
//! search after it treat them as blocked (the goal's slot 4, `0041d412`, marks them in the
//! passability cache as a search starts): [`Avoid`]. The original saves neither them nor the
//! blocker (`EEComplexUnit::Save` 005e6c29); the port saves both, so that a load goes on as the
//! world it left **[port]**.

use super::{Target, action};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The waypoint a land class's local path reaches for, counted from the next (`cmp 7`).
const LAND_REACH: u32 = 7;
/// The squared distance from a ship's or flier's body past which a waypoint is far enough
/// (`DAT_008320ac`, 36.0).
const FAR_SQUARED: f32 = 36.0;
/// A blocker this wide or wider has its footprint avoided, else its tile (`DAT_00825784`).
const WIDE_BLOCKER: f32 = 2.0;
/// The melee test's slack on twice the inner sphere (`DAT_00825acc`, 5.0).
const MELEE_SLACK: f32 = 5.0;
/// A head point at or below this x is no point (`DAT_008254f0`, 0.1).
const POINT_MIN: f32 = 0.1;
/// The furthest from its unit, on either axis, that a goal's point off the map is steered for:
/// a unit off the map's place, from anywhere on the largest map.
const FAR_POINT: u32 = 10_000 + crate::map::SIDE_MAX;
/// A sidestep side that may not be taken (`0x7fffffff`).
const CLOSED: i32 = i32::MAX;
/// The order codes the entry writes (`+0x330`): the path merged, and the first failure.
const ORDER_MERGED: u8 = 1;
/// The unit classes with `class+0x5d4` bit 1 that walk (`EEUnitClass::EEUnitClass` 0061c35b),
/// for which GetNextMoveWaypoint looks for a blocker.
pub(super) const WALKING_CLASSES: [i32; 5] = [5, 6, 13, 16, 23];
/// The tech kind of a wall piece (`dbtechtree` `kind` 6), which a melee retarget away from a
/// target that is not a wall passes over.
const WALL_TECH: i32 = 6;
/// The resource type of trees (`+0x38` of the gather goal's resource: 3, wood).
const WOOD: i32 = 3;
/// The most tiles an avoided set expands to: a line across the largest map, a footprint, a
/// disk and three single tiles (port-only bound).
pub(crate) const AVOID_TILES_MAX: usize = LINE_TILES_MAX + 2 * FOOTPRINT_TILES_MAX + 3;
pub(crate) const LINE_TILES_MAX: usize =
    rts_engine::tile_line::tiles_max(crate::map::SIDE_MAX) as usize;
const FOOTPRINT_TILES_MAX: usize = 1024;

const _: () = assert!(LAND_REACH == 7 && CLOSED > 0);
const _: () = assert!(AVOID_TILES_MAX > LINE_TILES_MAX, "room for more than a line");

/// What a blocker made the unit avoid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Shape {
    #[default]
    None,
    /// Its tile (`+0x1c`, `+0x20`).
    Tile((u16, u16)),
    /// A one-tile class's disk (`FUN_00635288` at its position, its sphere).
    Disk { centre: (f32, f32), radius: f32 },
    /// Its footprint (`ListFootprintTiles_00635629`), by its corners.
    Footprint { low: (u16, u16), high: (u16, u16) },
    /// A one-tile ship's turned line (`ListUnitFootprintTiles_0063305a`'s second branch): its
    /// facing scaled by its sphere, from half of it ahead to half behind, by its end tiles.
    Line { from: (i32, i32), to: (i32, i32) },
}

impl Shape {
    /// Calls `add` with each of its tiles, on the map or off it.
    pub(crate) fn each_tile(&self, add: &mut dyn FnMut((i64, i64))) {
        let wide = |(x, y): (u16, u16)| (i64::from(x), i64::from(y));
        match *self {
            Shape::None => {}
            Shape::Tile(tile) => add(wide(tile)),
            Shape::Disk { centre, radius } => {
                assert!(radius >= 0.0, "a disk's radius");
                crate::triggers::placement::tile_disk(centre, radius, &mut |(x, y)| {
                    add((i64::from(x), i64::from(y)));
                });
            }
            Shape::Footprint { low, high } => {
                assert!(low.0 <= high.0 && low.1 <= high.1, "corners in order");
                for x in low.0..=high.0 {
                    for y in low.1..=high.1 {
                        add(wide((x, y)));
                    }
                }
            }
            Shape::Line { from, to } => {
                // `RasterizeTileLine_0063379d(.., 1, 0)`: with its ends and corner tiles.
                let mut line = [(0i32, 0i32); LINE_TILES_MAX];
                let listed = rts_engine::tile_line::tile_line(from, to, true, false, &mut line);
                for &(x, y) in &line[..crate::map::index(listed)] {
                    add((i64::from(x), i64::from(y)));
                }
            }
        }
    }
}

/// The tiles a unit's searches avoid (`+0x194`), kept as the repath listed them: the blocker's,
/// and, less the goal, the corners, the next waypoint and the line to the point ahead.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Avoid {
    blocker: Shape,
    /// Off the map, as the line's far end, when the goal's point lies there.
    corners: Option<[(i32, i32); 2]>,
    next: Option<(u16, u16)>,
    line: Option<((u16, u16), (i32, i32))>,
    goal: (u16, u16),
}

impl Avoid {
    /// Whether any tile is avoided.
    pub(crate) fn is_set(&self) -> bool {
        let set = self.blocker != Shape::None
            || self.corners.is_some()
            || self.next.is_some()
            || self.line.is_some();
        assert!(set || *self == Avoid::default(), "an empty set is cleared");
        set
    }

    /// Writes the avoided tiles on a map of `side` (at most 512) into `out`, sorted and each
    /// once; returns how many.
    pub(crate) fn tiles(&self, side: u32, out: &mut [(u16, u16); AVOID_TILES_MAX]) -> usize {
        let mut count = 0usize;
        let mut add = |(x, y): (i64, i64)| {
            let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return };
            if x < side && y < side {
                let tile = (u16::try_from(x).expect("map"), u16::try_from(y).expect("map"));
                crate::room::push("tiles a search avoids", &mut out[..], &mut count, tile);
            }
        };
        let wide = |(x, y): (u16, u16)| (i64::from(x), i64::from(y));
        self.blocker.each_tile(&mut add);
        // The original lists the line, the corners and the next waypoint together and copies all
        // but the goal (0062303b): a ship whose way bends beside it has its goal on a corner.
        let goal = wide(self.goal);
        let corners = self.corners.iter().flatten().map(|&(x, y)| (i64::from(x), i64::from(y)));
        for tile in corners.chain(self.next.iter().map(|tile| wide(*tile))) {
            if tile != goal {
                add(tile);
            }
        }
        if let Some((from, to)) = self.line {
            let signed = |(x, y): (u16, u16)| (i32::from(x), i32::from(y));
            let mut line = [(0i32, 0i32); LINE_TILES_MAX];
            let ends = (signed(from), to);
            let listed =
                rts_engine::tile_line::tile_line_on_grid(ends, (false, true), side, &mut line);
            for &(x, y) in &line[..crate::map::index(listed)] {
                let tile = (i64::from(x), i64::from(y));
                if tile != goal {
                    add(tile);
                }
            }
        }
        sort_once(out, count)
    }
}

/// Sorts the first `count` tiles of `out` and keeps each once; returns how many are left.
pub(crate) fn sort_once(out: &mut [(u16, u16); AVOID_TILES_MAX], count: usize) -> usize {
    out[..count].sort_unstable();
    let mut kept = 0usize;
    for at in 0..count {
        if kept == 0 || out[kept - 1] != out[at] {
            out[kept] = out[at];
            kept += 1;
        }
    }
    assert!(kept <= count, "duplicates dropped");
    assert!(out[..kept].windows(2).all(|w| w[0] < w[1]), "sorted, each once");
    kept
}

/// The words a save keeps of an [`Avoid`] (`crate::save`).
pub(crate) const AVOID_WORDS: usize = 13;

/// A tile as one word, x high.
fn pack((x, y): (u16, u16)) -> u32 {
    let packed = u32::from(x) << 16 | u32::from(y);
    assert_eq!(packed >> 16, u32::from(x), "x is the high half");
    assert_eq!(packed & 0xffff, u32::from(y), "y is the low half");
    packed
}

fn unpack(word: u32) -> (u16, u16) {
    let tile =
        (u16::try_from(word >> 16).expect("a half"), u16::try_from(word & 0xffff).expect("a half"));
    assert_eq!(pack(tile), word, "a round trip");
    tile
}

impl Avoid {
    /// The set as words: the blocker's shape (a tag and three words), then the corners, the
    /// next waypoint and the line, each a presence word and its tiles, and the goal. The
    /// original saves none of it; the port keeps it so a load goes on as the world it left
    /// **[port]**.
    pub(crate) fn words(&self) -> [u32; AVOID_WORDS] {
        let mut words = [0u32; AVOID_WORDS];
        (words[0], words[1], words[2], words[3]) = match self.blocker {
            Shape::None => (0, 0, 0, 0),
            Shape::Tile(tile) => (1, pack(tile), 0, 0),
            Shape::Disk { centre, radius } => {
                (2, centre.0.to_bits(), centre.1.to_bits(), radius.to_bits())
            }
            Shape::Footprint { low, high } => (3, pack(low), pack(high), 0),
            Shape::Line { from, to } => (4, pack_signed(from), pack_signed(to), 0),
        };
        if let Some([first, second]) = self.corners {
            (words[4], words[5], words[6]) = (1, pack_signed(first), pack_signed(second));
        }
        if let Some(next) = self.next {
            (words[7], words[8]) = (1, pack(next));
        }
        if let Some((from, to)) = self.line {
            (words[9], words[10], words[11]) = (1, pack(from), pack_signed(to));
        }
        words[12] = pack(self.goal);
        assert!(words[0] <= 4, "a known shape");
        assert_eq!(Avoid::from_words(words), Some(*self), "a round trip");
        words
    }

    /// The set [`Avoid::words`] wrote; `None` for words no set writes.
    pub(crate) fn from_words(words: [u32; AVOID_WORDS]) -> Option<Avoid> {
        let blocker = match words[0] {
            0 => Shape::None,
            1 => Shape::Tile(unpack(words[1])),
            2 => {
                let [x, y, radius] = [words[1], words[2], words[3]].map(f32::from_bits);
                if !(x.is_finite() && y.is_finite() && radius.is_finite()) {
                    return None;
                }
                Shape::Disk { centre: (x, y), radius }
            }
            3 => Shape::Footprint { low: unpack(words[1]), high: unpack(words[2]) },
            4 => Shape::Line { from: unpack_signed(words[1]), to: unpack_signed(words[2]) },
            _ => return None,
        };
        let flag = |at: usize| match words[at] {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        let corners = flag(4)?.then(|| [unpack_signed(words[5]), unpack_signed(words[6])]);
        let next = flag(7)?.then(|| unpack(words[8]));
        let line = flag(9)?.then(|| (unpack(words[10]), unpack_signed(words[11])));
        // No line a repath made is longer than from the map to a unit's place off it.
        let near = |own: u16, v: i32| v.abs_diff(i32::from(own)) <= FAR_POINT;
        if line.is_some_and(|(from, to)| !near(from.0, to.0) || !near(from.1, to.1)) {
            return None;
        }
        let avoid = Avoid { blocker, corners, next, line, goal: unpack(words[12]) };
        assert!(avoid.goal == unpack(words[12]), "the goal read");
        Some(avoid)
    }
}

/// A tile that may lie just off the map (a line's end) as one word: x high, each half the
/// tile's 16-bit two's complement.
fn pack_signed((x, y): (i32, i32)) -> u32 {
    #[allow(clippy::cast_sign_loss, reason = "the half's two's complement")]
    let half = |v: i32| u32::from(i16::try_from(v).expect("a tile near the map") as u16);
    let word = half(x) << 16 | half(y);
    assert_eq!(unpack_signed(word), (x, y), "a round trip");
    word
}

fn unpack_signed(word: u32) -> (i32, i32) {
    #[allow(clippy::cast_possible_wrap, reason = "the half's two's complement")]
    let half = |v: u32| i32::from(u16::try_from(v & 0xffff).expect("a half") as i16);
    let tile = (half(word >> 16), half(word));
    assert!(tile.0.abs() <= i32::from(i16::MAX) && tile.1.abs() <= i32::from(i16::MAX));
    tile
}

/// The tile under a coordinate, as the original rounds (`fistp`, one less when above).
fn floor(value: f32) -> i32 {
    super::approach::floor(value)
}

/// A tile of the map as the waypoint and avoid lists keep it.
fn tile16((x, y): (i32, i32)) -> (u16, u16) {
    let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
    assert_eq!(i32::from(tile.0), x, "x kept");
    assert_eq!(i32::from(tile.1), y, "y kept");
    tile
}

impl World<'_> {
    /// RepathAroundObstacle's entry (module docs); returns the action it switches to. A melee
    /// sidestep with both sides closed runs the entry once more (the class's slot 53 again),
    /// which then takes the local path.
    pub(super) fn repath(&mut self, index: u32) -> Option<u16> {
        assert!(index < self.unit_count, "a unit of the table");
        assert!(self.units()[crate::map::index(index)].alive, "a living unit repaths");
        for _ in 0..2 {
            if let Pass::Done(next) = self.repath_once(index) {
                return next;
            }
        }
        unreachable!("the second pass counts a sidestep and takes the local path")
    }

    fn repath_once(&mut self, index: u32) -> Pass {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "a living unit repaths");
        let class = self.class_of(&unit);
        // The order (`+0x1ec`): the goal the auto waypoints lead to while they head the unit.
        let auto = unit.chain.head(&unit.goal).is_some();
        let order = if auto { unit.chain.order } else { unit.goal };
        let attack = matches!(order.target, Target::Unit { .. });
        if unit.goal.is_some() && class.melee && unit.speed > 0.0 && attack {
            let sphere = class.inner_collision_sphere;
            let reach = (X87::load(sphere) + sphere + MELEE_SLACK).store();
            let target = self.head_point(&unit);
            if target.0 > POINT_MIN {
                let near = distance_squared((unit.x, unit.y, unit.z), target)
                    < (X87::load(reach) * reach).double();
                if near {
                    let first = self.sidesteps(&unit) == 0;
                    self.stop(index);
                    if first {
                        return self.melee_repath(index, target);
                    }
                }
            }
        }
        assert!(!attack || order.is_some(), "an attack is a goal");
        Pass::Done(self.repath_locally(index, attack))
    }

    /// The head goal's point (slot 10) and its height: an auto waypoint's tile centre at height
    /// 0 (`CreateAutoWaypointGoals_004a26e3` builds it with `FUN_00614c86(x + 0.5, y + 0.5,
    /// 0, ..)`), else the goal's raw point or its tile's centre. An attack goal's point is the
    /// one its GetDestination stored, with the height its branch wrote, kept as
    /// `Unit::lead_height` (`World::attack_point`); with none stored yet, the point the goal was
    /// made with, its target's tile's centre at height 0 (0060ad45). A gather (00610545) and a
    /// passenger's goal (006136e4) answer the point they stored the same way. Any other head
    /// keeps the unit's own height **[port]**, which nothing reads: the melee test's order
    /// attacks, and those goals' own GetDestination writes all three floats of the buffer.
    pub(crate) fn head_point(&self, unit: &Unit) -> (f32, f32, f32) {
        let tile = match unit.chain.head(&unit.goal) {
            Some(head) => (u32::from(head.0), u32::from(head.1)),
            None => self.goal_tile(unit).unwrap_or_else(|| unit.tile()),
        };
        #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
        let centre = match unit.goal.target {
            Target::Unit { tile: super::INDOORS, .. } => {
                let corner = super::recorded_corner(super::INDOORS);
                (corner.0 + 0.5, corner.1 + 0.5)
            }
            _ => (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5),
        };
        let auto = unit.chain.head(&unit.goal).is_some();
        let (x, y) = if auto { centre } else { self.goal_raw_point(unit).unwrap_or(centre) };
        let z = match unit.goal.target {
            _ if auto => 0.0,
            Target::Gather { mode: super::Mode::Waiting, storage: None, .. } => {
                unit.spot.map_or(0.0, |(_, _, z)| z)
            }
            Target::Unit { .. } | Target::Gather { .. } | Target::Board { .. } => {
                unit.lead_height.unwrap_or(0.0)
            }
            _ => unit.z,
        };
        assert!(x.is_finite() && y.is_finite(), "a point");
        assert!(z.is_finite(), "a height");
        (x, y, z)
    }

    /// The tile a goal names without asking its destination.
    fn goal_tile(&self, unit: &Unit) -> Option<(u32, u32)> {
        let tile = match unit.goal.target {
            Target::Location { x, y, .. } => Some((u32::from(x), u32::from(y))),
            // The target's tile as the goal was made (`EEUGAttackUnit` 0060ad45: its point is
            // that tile's centre, until a destination is stored in its place).
            Target::Unit { tile, .. } if tile != super::INDOORS => {
                Some((u32::from(tile.0), u32::from(tile.1)))
            }
            _ => None,
        };
        assert!(tile.is_none_or(|t| t.0 < self.map().side()), "on the map");
        assert!(tile.is_none_or(|t| t.1 < self.map().side()), "on the map");
        tile
    }

    /// The attack order's sidesteps so far (`EEUGAttackUnit+0x3c`), kept by the unit for the
    /// target it holds. The original keeps them in the goal: a goal made starts with none
    /// (0060ad45), its attempts set to 0 clear them (slot 23, 0060ba00: each strike, and a
    /// goal pushed in front), and it takes its count with it when destroyed
    /// ([`World::sidesteps_dropped`]),
    /// while a change of target in place (`SetTarget` 0060b544) leaves the count alone
    /// ([`World::sidesteps_follow`]). **[port]** One count a unit: a goal waiting behind one
    /// on the same target, or behind another that steps aside too, comes back with none.
    pub(crate) fn sidesteps(&self, unit: &Unit) -> u8 {
        let auto = unit.chain.head(&unit.goal).is_some();
        let order = if auto { unit.chain.order } else { unit.goal };
        let Target::Unit { id, .. } = order.target else { return 0 };
        // The world's first unit has id 0, a target like any other: no id stands for none.
        let (target, count) = unit.sidesteps;
        let own = if target == id { count } else { 0 };
        assert!(own <= count, "the target's own, or none");
        own
    }

    fn set_sidesteps(&mut self, index: u32, count: u8) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        let auto = unit.chain.head(&unit.goal).is_some();
        let order = if auto { unit.chain.order } else { unit.goal };
        self.unit_mut(index).sidesteps = match order.target {
            Target::Unit { id, .. } => (id, count),
            _ => (0, 0),
        };
        assert!(self.sidesteps(&self.units()[crate::map::index(index)]) <= count);
    }

    /// An attack goal of unit `index` on `target` is made in front of the others, or destroyed:
    /// the count kept for that target goes.
    pub(crate) fn sidesteps_dropped(&mut self, index: u32, target: u32) {
        if self.units()[crate::map::index(index)].sidesteps.0 == target {
            self.unit_mut(index).sidesteps = (0, 0);
        }
        let kept = self.units()[crate::map::index(index)].sidesteps;
        assert!(kept.0 != target || kept == (0, 0), "no count is left for the target");
        assert!(kept.1 == 0 || kept.0 != target, "what is left is another target's");
    }

    /// The order of unit `index` took another target in place (`SetTarget` 0060b544 writes
    /// `+0x30` to `+0x38` alone): `count`, what [`World::sidesteps`] gave before, stays its own.
    pub(crate) fn sidesteps_follow(&mut self, index: u32, count: u8) {
        if count > 0 {
            self.set_sidesteps(index, count);
        }
        let now = self.sidesteps(&self.units()[crate::map::index(index)]);
        assert!(count == 0 || now <= count, "never raised");
        assert!(now == count || count == 0 || now == 0, "the count, or no attack goal");
    }

    /// The hand-to-hand branch, on the order's first sidestep: a wall target, or any target
    /// of a head goal no player gave, is given up (marked unreachable) for another within the
    /// unit's reach ([`World::melee_retarget`]); failing that the unit steps aside.
    fn melee_repath(&mut self, index: u32, target: (f32, f32, f32)) -> Pass {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        assert!(self.class_of(&unit).melee, "a hand-to-hand class");
        assert!(target.0 > POINT_MIN && target.1.is_finite(), "the head's point");
        let auto = unit.chain.head(&unit.goal).is_some();
        let order = if auto { unit.chain.order } else { unit.goal };
        if let Target::Unit { id, .. } = order.target {
            // The goal's own unit (`+0x30`, 0062275b), dead where it stood when it was replaced
            // this tick: marked and looked past like any other.
            if self.with_old_in_place(id, |world| world.melee_give_up(index, id)) {
                return Pass::Done(None);
            }
        }
        self.melee_sidestep(index, target)
    }

    /// [`World::melee_repath`]'s giving up of target `id` (00622752 to 006227c1): whether
    /// another was taken.
    fn melee_give_up(&mut self, index: u32, id: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let Some(aimed) = self.named_slot(id) else { return false };
        assert!(aimed != index, "never its own target");
        let class = self.units()[crate::map::index(aimed)].class;
        let wall = self.rules.catalog.in_set(crate::chains::WALL_SET, class);
        if !wall && unit.goal.player {
            return false;
        }
        self.mark_unreachable(index, aimed);
        let taken = self.melee_retarget(index, aimed, wall);
        if taken {
            self.set_sidesteps(index, 0);
        }
        assert!(self.units()[crate::map::index(index)].alive, "the living give up");
        taken
    }
}

/// `GE3DPoint::DistanceToSquared` (`lle` 10001dac): `(dx² + dy²) + dz²`, unrounded.
pub(crate) fn distance_squared(from: (f32, f32, f32), to: (f32, f32, f32)) -> f64 {
    let (dx, dy, dz) =
        (X87::load(to.0) - from.0, X87::load(to.1) - from.1, X87::load(to.2) - from.2);
    let squared = (dx * dx + dy * dy + dz * dz).double();
    assert!(squared >= 0.0, "a square");
    assert!(squared.is_finite(), "points on the map");
    squared
}

impl World<'_> {
    /// The local path (module docs, steps 1 to 4): `attack` when the order attacks a unit,
    /// whose sidestep count is cleared.
    fn repath_locally(&mut self, index: u32, attack: bool) -> Option<u16> {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        if attack {
            self.set_sidesteps(index, 0);
        }
        let before = self.units()[crate::map::index(index)];
        let class = self.class_of(&before).unit_class;
        let water = crate::collision::on_water(class);
        let wide = |(x, y): (u16, u16)| (u32::from(x), u32::from(y));
        let left = before.waypoints_left();
        let on_path = left != 0 && (!water || left >= 3);
        let from_goal = !on_path && before.goal.is_some();
        let ahead = if on_path {
            wide(before.waypoints[usize::from(before.waypoint_next)])
        } else if from_goal {
            self.head_destination(index)
        } else {
            before.tile()
        };
        // The head's destination may have given a hand-to-hand attacker's target up, which
        // stops the unit, lets its blocker go and enters CheckRange: the rest reads the unit
        // afresh, as the original reads `+0x8c` and `+0x20c` after it (00622d82, 00622de0).
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "a give-up leaves the unit alive");
        let left = unit.waypoints_left();
        let front = usize::from(unit.waypoint_next);
        let signed =
            |(x, y): (u32, u32)| (i32::try_from(x).expect("map"), i32::try_from(y).expect("map"));
        // The goal's own point is floored where it lies, off the map too (00622cd4 to 00622d5c);
        // only a path request brings it onto the map.
        let to = if from_goal { self.goal_point_tile(&unit, ahead) } else { signed(ahead) };
        if to == signed(unit.tile()) {
            let unit = self.unit_mut(index);
            (unit.arrived, unit.blocked_ms, unit.blocker) = (true, 0.0, None);
            unit.order_code = crate::units::ORDER_STOPPED;
            return None;
        }
        let reach = self.local_reach(&unit, water || crate::flight::flies(class));
        let blocker = self.blocker_shape(&unit);
        let here = (floor(unit.x), floor(unit.y));
        let goal = match reach {
            Some(at) => wide(self.waypoint_tile_ahead(&unit, at)),
            None => (here.0.unsigned_abs(), here.1.unsigned_abs()),
        };
        let diagonal = (here.0 - to.0).abs() == 1 && (here.1 - to.1).abs() == 1;
        let avoid = Avoid {
            blocker,
            corners: diagonal.then_some([(here.0, to.1), (to.0, here.1)]),
            next: (left > 1).then(|| unit.waypoints[front]),
            line: Some((tile16(here), to)),
            goal: tile16(signed(goal)),
        };
        let unit = self.unit_mut(index);
        (unit.avoid, unit.blocked_ms, unit.blocker) = (avoid, 0.0, None);
        assert!(self.units()[crate::map::index(index)].avoid.is_set(), "a line at least");
        self.take_local_path(index, goal, reach)
    }

    /// The destination of the head goal (slot 2, 00622cd4): an auto waypoint's tile, else the
    /// goal's, asked with the goal's own point (slot 10, read into the buffer at 00622687) so
    /// that a hand-to-hand attacker finding neither reach nor room gives its target up and
    /// leads to that point ([`World::goal_destination_repathing`]). **[gap]** A goal that
    /// finds none leads to the unit's own tile.
    fn head_destination(&mut self, index: u32) -> (u32, u32) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        let tile = match unit.chain.head(&unit.goal) {
            Some((x, y)) => (u32::from(x), u32::from(y)),
            None => {
                let point = self.head_point(&unit);
                self.goal_destination_repathing(index, point).unwrap_or_else(|| unit.tile())
            }
        };
        assert!(tile.0 < self.map().side() && tile.1 < self.map().side(), "on the map");
        tile
    }

    /// The tile the point of `unit`'s head goal lies on, `tile` being where the port's goal leads:
    /// that tile, except for a goal whose point is off the map, which names a tile outside it: a
    /// location goal's (a place in a group's formation past the edge), and an attack's on a unit
    /// that has left the map, whose point is its place at (-10000, -10000)
    /// ([`World::point_off_the_map`]). In rich game 2101 a Halberdier whose citizen had gone into
    /// a building avoided the tiles toward that corner, not those toward the map's tile nearest
    /// it. A point further off than that keeps `tile` **[port]**.
    fn goal_point_tile(&self, unit: &Unit, tile: (u32, u32)) -> (i32, i32) {
        let on_map =
            (i32::try_from(tile.0).expect("a map's"), i32::try_from(tile.1).expect("a map's"));
        if unit.chain.head(&unit.goal).is_some() {
            return on_map;
        }
        let (x, y) = match unit.goal.target {
            Target::Location { .. } => self.destination_point(unit, tile).0,
            // The point the attack goal has just stored (`+0x28`, slot 31).
            Target::Unit { .. } => match unit.approach {
                Some(point) => point,
                None => return on_map,
            },
            _ => return on_map,
        };
        let at = (floor(x), floor(y));
        let side = i32::try_from(self.map().side()).expect("a map's");
        let outside = |v: i32| v < 0 || v >= side;
        let near = |v: i32, own: f32| v.abs_diff(floor(own)) <= FAR_POINT;
        let off = outside(at.0)
            || outside(at.1)
            || self.map().tile(at.0.unsigned_abs(), at.1.unsigned_abs()).is_none();
        assert!(tile.0 < self.map().side() && tile.1 < self.map().side(), "a tile of the grid");
        assert!(x.is_finite() && y.is_finite(), "a point");
        if off && near(at.0, unit.x) && near(at.1, unit.y) { at } else { on_map }
    }

    /// Which waypoint ahead the local path reaches for, counted from the next; `None` for none
    /// (the unit's own position). A land class takes the eighth or the last; a ship or flier
    /// the first whose squared distance from its body is 36 or more (`FUN_0060a86b`:
    /// `(dx² + dy²) + dz²`, unrounded), else the last.
    fn local_reach(&self, unit: &Unit, moves_freely: bool) -> Option<u32> {
        let left = unit.waypoints_left();
        if left == 0 {
            return None;
        }
        if !moves_freely {
            return Some(if left > LAND_REACH { LAND_REACH } else { left - 1 });
        }
        let far = (0..left).find(|at| {
            let [x, y, z] = self.waypoint_ahead(unit, *at);
            let (dx, dy, dz) =
                (X87::load(x) - unit.x, X87::load(y) - unit.y, X87::load(z) - unit.z);
            dx * dx + dy * dy + dz * dz >= X87::load(FAR_SQUARED)
        });
        let reach = far.unwrap_or(left - 1);
        assert!(reach < left, "a waypoint left");
        Some(reach)
    }

    /// What the blocker (`+0x20c`) makes the unit avoid: for one whose inner sphere is 2 or
    /// more, a one-tile class's disk of its sphere round its position, or for a complex one on
    /// water its turned line ([`World::ship_line`]), else its footprint
    /// (`ListUnitFootprintTiles_0063305a` with 0); for a smaller one the tile it keeps (`+0x1c`,
    /// 00622f0f; a building's low corner). A blocker aboard
    /// a transport leaves nothing, one deleted leaves its tiles.
    fn blocker_shape(&self, unit: &Unit) -> Shape {
        let Some(id) = unit.blocker else { return Shape::None };
        let Some(blocker) = self.unit_or_replaced(id) else {
            // A patrol's PathPoint (`last_looked_at`), whose sphere is 0.5: its tile.
            // Or a projectile, whose sphere is as small: its tile now, or where it struck, or
            // the one it was deleted on.
            let struck = || {
                let (_, _, (x, y)) = self.projectile_listed(id)?;
                Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
            };
            let tile = self.point_tile(id).or_else(struck).or(unit.blocker_tile);
            return tile.map_or(Shape::None, Shape::Tile);
        };
        // One aboard a transport stands off the map, where no tile is. One deleted since is
        // listed where it lay: the unit holds a counted reference to it (005eff37), 00622de0
        // asks nothing of its life, and its removal leaves its place (0061637d).
        if blocker.held {
            return Shape::None;
        }
        let sphere = self.class_of(&blocker).inner_collision_sphere;
        assert!(sphere.is_finite(), "a class's sphere");
        if sphere < WIDE_BLOCKER {
            return Shape::Tile(crate::physics::waypoint(self.anchor(&blocker)));
        }
        self.footprint_shape(&blocker, 0.0)
    }

    /// The tick's end for the blockers among the old units of `pairs`, before the pairs are
    /// forgotten: no replacement writes a unit's reference to its blocker (`+0x20c`, 005eff37),
    /// which keeps the old object where it stood, so a repath of a later tick avoids it still
    /// (00622de0, 00622e49). A small one leaves the tile it kept. A wide one is a building or a
    /// ship, whose footprint is read again from the unit in its place **[port: the new class's,
    /// and where that unit is by then]**.
    pub(crate) fn replaced_blockers_stay(&mut self, pairs: &[(u32, u32)]) {
        assert!(!pairs.is_empty(), "units replaced");
        for index in 0..self.unit_count {
            let Some(id) = self.units[crate::map::index(index)].blocker else { continue };
            if !pairs.iter().any(|(old, _)| *old == id) {
                continue;
            }
            let Some(old) = self.unit_or_replaced(id).filter(|old| !old.held) else { continue };
            if self.class_of(&old).inner_collision_sphere < WIDE_BLOCKER {
                let tile = crate::physics::waypoint(self.anchor(&old));
                self.units[crate::map::index(index)].blocker_tile = Some(tile);
                continue;
            }
            // Replaced twice in the tick, the last in its place.
            let now = pairs.iter().fold(id, |now, (old, new)| if *old == now { *new } else { now });
            self.name_blocker(index, Some(now));
            assert_ne!(now, id, "another unit in its place");
        }
        assert!(self.unit_swaps.pairs().len() == pairs.len(), "the pairs still known");
    }

    /// The tiles `unit` covers with its sphere widened by `widening`
    /// (`ListUnitFootprintTiles_0063305a`): a one-tile class's disk, or for a complex unit on
    /// water its turned line ([`World::ship_line`]), else its footprint.
    pub(crate) fn footprint_shape(&self, unit: &Unit, widening: f32) -> Shape {
        assert!(widening >= 0.0, "widened, not shrunk");
        let class = self.class_of(unit);
        let shape = if class.tile_size < 2 {
            let radius = (X87::load(class.inner_collision_sphere) + widening).store();
            let complex = crate::units::is_complex(class, unit.class);
            if complex && crate::collision::on_water(class.unit_class) {
                self.ship_line(unit, radius)
            } else {
                Shape::Disk { centre: (unit.x, unit.y), radius }
            }
        } else {
            match self.footprint_corners(unit) {
                Some((low, high)) => Shape::Footprint {
                    low: tile16((
                        i32::try_from(low.0).expect("map"),
                        i32::try_from(low.1).expect("map"),
                    )),
                    high: tile16((
                        i32::try_from(high.0).expect("map"),
                        i32::try_from(high.1).expect("map"),
                    )),
                },
                None => Shape::None,
            }
        };
        assert!(shape != Shape::None || class.tile_size >= 2, "only a footprint can be empty");
        shape
    }

    /// A ship's turned line (`ListUnitFootprintTiles_0063305a`'s second branch): its forward
    /// axis, its transformation applied to `(0, 1, 0)` (`GETransformation::Apply`), normalized
    /// (`GEVector::Normalize`) and each component times `radius` (its widened sphere), stored;
    /// a line from its position along that (`GE3DLine`), and its points at 0.5
    /// (`DAT_00824ad0`) and −0.5 (`DAT_0082ab5c`) floored to the line's two end tiles.
    fn ship_line(&self, ship: &Unit, radius: f32) -> Shape {
        let at = [ship.x, ship.y, ship.z];
        let (from, to) = turned_line(at, (ship.yaw, ship.attitude.pitch), radius);
        assert!(radius > 0.0, "a line with a length");
        Shape::Line { from, to }
    }

    /// Step 4 (module docs): the local search to `goal`, the tile of waypoint `reach` ahead, and
    /// what follows from it.
    fn take_local_path(&mut self, index: u32, goal: (u32, u32), reach: Option<u32>) -> Option<u16> {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        let start = unit.tile();
        assert!(goal.0 < self.map().side() && goal.1 < self.map().side(), "a goal on the map");
        assert!(unit.waypoint_next <= unit.waypoint_count, "within the path");
        let mut ahead = [(0u16, 0u16); crate::paths::PATH_TILES];
        let mut path = [(0u32, 0u32); crate::paths::PATH_TILES];
        let length = self.find_local_path(index, start, goal, &mut path);
        if length > 1 {
            let last = path[crate::map::index(length) - 1];
            let left = unit.waypoints_left();
            let before_last = (left > 1).then(|| self.waypoint_tile_ahead(&unit, left - 2));
            let ends = last == goal;
            let meets =
                !ends && before_last.is_some_and(|(x, y)| (u32::from(x), u32::from(y)) == goal);
            if ends || meets {
                // The path's points are its tiles' centres at height 0, but its last gives way
                // to the point of the waypoint reached for (`FUN_00625bec` and the push after
                // it, 006230f8) when it ends there; the waypoints joined bring their own. The
                // push then leaves the merged path's last point out.
                #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
                let mut points = [[0.0f32; 3]; crate::paths::PATH_TILES];
                let count = crate::map::index(length);
                for (point, (x, y)) in points.iter_mut().zip(&path[..count]) {
                    let tile = (u16::try_from(*x).expect("map"), u16::try_from(*y).expect("map"));
                    *point = crate::unit_paths::centre(tile, 0.0);
                }
                if let (true, Some(at)) = (ends, reach) {
                    points[count - 1] = self.waypoint_ahead(&unit, at);
                }
                #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
                let mut own = [[0.0f32; 3]; crate::paths::PATH_TILES];
                let own = self.points_ahead(&unit, &mut own);
                let waypoints = self.tiles_ahead(&unit, &mut ahead);
                let merged = crate::paths::merge_waypoints(
                    (&mut path, &mut points),
                    length,
                    (waypoints, own),
                );
                self.stop(index);
                let (from, to) = if ends {
                    (usize::from(path[0] == start), crate::map::index(merged) - 1)
                } else {
                    (0, crate::map::index(merged))
                };
                self.push_waypoints(index, &path[from..to.max(from)], &points[from..to.max(from)]);
                let unit = self.unit_mut(index);
                (unit.arrived, unit.order_code) = (false, ORDER_MERGED);
                assert!(to <= crate::map::index(merged), "the pushed tiles lie in the path");
                return None;
            }
        }
        self.local_path_failed(index)
    }

    /// No local path: the second failure in a row (order code 2) gives the goal up, stopped
    /// and still (physics action 6), for FindNewResource when it gathers at a tree, else Idle;
    /// a first only sets the order code.
    fn local_path_failed(&mut self, index: u32) -> Option<u16> {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        if unit.order_code != crate::units::ORDER_GIVEN_UP {
            self.unit_mut(index).order_code = crate::units::ORDER_GIVEN_UP;
            return None;
        }
        let unit = self.unit_mut(index);
        (unit.blocker, unit.blocked_ms, unit.speed) = (None, 0.0, 0.0);
        unit.physics = super::Physics::Hold;
        let tree = match unit.goal.target {
            Target::Gather { resource: Some(id), .. } => {
                self.unit(id).is_some_and(|r| self.resource_type_of(r) == WOOD)
            }
            _ => false,
        };
        let next = if tree { super::citizen::FIND_NEW_RESOURCE } else { action::IDLE };
        self.unit_mut(index).order_code = 0;
        assert_eq!(self.units()[crate::map::index(index)].speed, 0.0, "stopped");
        assert!(self.units()[crate::map::index(index)].blocker.is_none(), "the blocker let go");
        Some(next)
    }

    /// Lays `points` on the unit in place of its waypoints, each pushed unforced (`PushWaypoint`
    /// 005e8bac with 0: a tile on one of the map's edge lines is refused), each on
    /// its tile of `tiles`.
    fn push_waypoints(&mut self, index: u32, tiles: &[(u32, u32)], points: &[[f32; 3]]) {
        assert_eq!(tiles.len(), points.len(), "a point each");
        let mut pushed = [(0u16, 0u16); crate::paths::PATH_TILES];
        #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
        let mut placed = [[0.0f32; 3]; crate::paths::PATH_TILES];
        let mut kept = 0usize;
        for (&(x, y), point) in tiles.iter().zip(points) {
            if !self.map().edge_line(x, y) {
                placed[kept] = *point;
                pushed[kept] = (u16::try_from(x).expect("map"), u16::try_from(y).expect("map"));
                kept += 1;
            }
        }
        self.lay_points(index, &pushed[..kept], &placed[..kept]);
        assert!(kept <= points.len(), "only the points given");
        let unit = &self.units()[crate::map::index(index)];
        assert_eq!(crate::map::index(unit.waypoints_left()), kept, "whole");
    }
}

/// What one pass of the entry came to: done, with the action it switches to, or to run again.
enum Pass {
    Done(Option<u16>),
    Again,
}

/// One side of a sidestep, as the probes leave it: the summed objects of its tiles, or
/// [`CLOSED`]. The count wraps as the original's `inc` does past a closed side.
type Side = i32;

impl World<'_> {
    /// `FUN_00630013` with `EEFOFindNewTargetInMeleeRange` (006233d2, its accept 00623410): the
    /// units whose anchor tile lies within a tile of the unit's, in the region table's order,
    /// with hit points and nearer the unit than the old target `aimed`, by the melee branch of
    /// `SquaredDistanceToAimPoint_00633541`: the old target's squared distance is stored
    /// (00623404), a candidate's compared as it comes from the stack (0062343a). So the old
    /// target passes too whenever its distance was rounded up, and a wide one then has the list
    /// sorted by id. The original's quirk, kept: in live game PortHost8 (tick 17842) a Capitol
    /// did so and changed who was attacked. Just marked given up, it is passed over there; but
    /// a second mark only renews the first one's expiry and keeps its tiles (005e8651), so once
    /// the unit has moved since the first, the mark no longer counts (005ec9bb) and the old
    /// target may be chosen again, as a Halberdier's wall was in siege battle 235. The first
    /// [`World::new_target_allowed`] passes and not given up becomes the order's target
    /// (`GiveUpOnUnreachableTarget_0062cd12`). Unless the old target is a `wall` (the sixth
    /// argument clear), a candidate whose class's tech (`class+0x4e0`, `FUN_004019a1`) is of
    /// kind 6, a wall tech (the node's `+0x48`), is passed over (00630013 at 006300b3..006300f8,
    /// the test at 00630198).
    fn melee_retarget(&mut self, index: u32, aimed: u32, wall: bool) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let old = self.units()[crate::map::index(aimed)];
        assert!(aimed != index, "the old target is another unit");
        // A target taken in meanwhile (a citizen who garrisons a Town Center) stands off the map
        // (`TakeUnitOffMap_005ef8a8`), so every unit in the box is nearer than it.
        let off = crate::missiles::OFF_MAP;
        let place = if old.held { (off, off) } else { (old.x, old.y) };
        let limit = super::melee::flat_distance_squared((unit.x, unit.y), place);
        let mut near = |_: u32, candidate: &Unit| {
            candidate.hit_points > 0
                && crate::weapon_range::flat_squared((unit.x, unit.y), (candidate.x, candidate.y))
                    < limit
        };
        let (x, y) = unit.tile();
        let (x, y) = (i32::try_from(x).expect("map"), i32::try_from(y).expect("map"));
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_in_box((x - 1, x + 1), (y - 1, y + 1), &mut near, &mut found);
        let chosen = found[..count].iter().copied().find(|&at| {
            let candidate = self.units()[crate::map::index(at)];
            let tech = crate::techs::find(self.rules.techs, self.class_of(&candidate).tech_id);
            let walled = !wall && tech.is_some_and(|t| t.kind == WALL_TECH);
            !walled
                && self.new_target_allowed(&unit, &candidate)
                && (unit.unreachable.count == 0 || !self.marked_unreachable(index, at, true))
        });
        assert!(count <= crate::regions::FOUND_MAX, "a bounded search");
        match chosen {
            Some(at) => {
                self.take_new_target(index, at);
                true
            }
            None => false,
        }
    }

    /// The hand-to-hand sidestep (006227cc..00622c50): the unit, stopped, is let go of its
    /// blocker and its time blocked; across the line from it to the head's point it tries a
    /// point twice its inner sphere to each side, near it and near the target, each side
    /// scored by the objects on the tiles it would take ([`World::side_score`]). The right
    /// side (`(−dy, dx)`) unless the left scores less and is open; both closed, the order's
    /// first sidestep is counted and the repath runs again. Otherwise the side's two points
    /// are pushed, the head's attempts raised by 8 and the order's sidesteps by one. The right
    /// side is had by moving the left's points back across, so with the left near point closed,
    /// whose far point never crossed, the far one ends three steps out, not one: the original's
    /// quirk, kept (a horseman of the 21:42 save's seed 9001 took it at tick 1,354).
    /// Both points are pushed at their exact spots.
    fn melee_sidestep(&mut self, index: u32, target: (f32, f32, f32)) -> Pass {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.unit_mut(index);
        (unit.blocked_ms, unit.blocker) = (0.0, None);
        let unit = self.units()[crate::map::index(index)];
        let sphere = self.class_of(&unit).inner_collision_sphere;
        let raw =
            ((-(X87::load(target.1) - unit.y)).store(), (X87::load(target.0) - unit.x).store());
        let normal = normalize(raw);
        let scale = X87::load(sphere) + sphere;
        let step = ((scale * normal.0).store(), (scale * normal.1).store());
        let twice = |v: f32| X87::load(v) + v;
        let right = ((X87::load(step.0) + unit.x).store(), (X87::load(unit.y) + step.1).store());
        let right_far =
            ((X87::load(step.0) + target.0).store(), (X87::load(target.1) + step.1).store());
        let mut right_score = self.side_score(&unit, right, 0);
        right_score = self.side_score(&unit, right_far, right_score);
        let left = (
            (X87::load(right.0) - twice(step.0)).store(),
            (X87::load(right.1) - twice(step.1)).store(),
        );
        let mut left_score = self.side_score(&unit, left, 0);
        // A near point that walls close ends the left side there (00622acb jumps to 00622bc7):
        // the far point is neither probed nor moved across from the right.
        let mut left_far = right_far;
        if left_score != CLOSED {
            left_far = (
                (X87::load(right_far.0) - twice(step.0)).store(),
                (X87::load(right_far.1) - twice(step.1)).store(),
            );
            left_score = self.side_score(&unit, left_far, left_score);
        }
        let (near, far) = if left_score < right_score && left_score != CLOSED {
            (left, left_far)
        } else if right_score == CLOSED {
            self.set_sidesteps(index, 1);
            return Pass::Again;
        } else {
            let back = |at: f32, v: f32| (twice(v) + at).store();
            (
                (back(left.0, step.0), back(left.1, step.1)),
                (back(left_far.0, step.0), back(left_far.1, step.1)),
            )
        };
        // **[port]** A point off the map is not pushed.
        let side = self.map().side();
        let tile = |(x, y): (f32, f32)| {
            let (x, y) = (u32::try_from(floor(x)).ok()?, u32::try_from(floor(y)).ok()?);
            (x < side && y < side).then_some((x, y))
        };
        let (near_tile, far_tile) = (tile(near), tile(far));
        let mut points = [(0u32, 0u32); 2];
        let mut listed = 0usize;
        for point in [near_tile, far_tile].into_iter().flatten() {
            points[listed] = point;
            listed += 1;
        }
        let centres = points.map(|(x, y)| {
            let tile = (u16::try_from(x).expect("map"), u16::try_from(y).expect("map"));
            crate::unit_paths::centre(tile, 0.0)
        });
        self.push_waypoints(index, &points[..listed], &centres[..listed]);
        // Both points keep their exact spots: the far one as the snapped waypoint, the near one
        // before it as the second (`Unit::snapped_near`).
        let pushed = self.units()[crate::map::index(index)].waypoint_count;
        let at = |slot: u8| {
            let (x, y) = self.units()[crate::map::index(index)].waypoints[usize::from(slot)];
            (u32::from(x), u32::from(y))
        };
        let far_at = (pushed > 0 && Some(at(pushed - 1)) == far_tile).then(|| pushed - 1);
        let first = far_at.map_or(pushed, |far| far);
        let near_at = (first > 0 && Some(at(first - 1)) == near_tile).then(|| first - 1);
        let walker = self.unit_mut(index);
        walker.snapped = far_at.map(|slot| (slot, far.0, far.1));
        walker.snapped_near = near_at.map(|slot| (slot, near.0, near.1));
        // Each is pushed as a whole point (005e8bac): the near one was the unit's own position
        // moved aside (slot `0x5c` at 006227e6), the far one the target's, both at their heights.
        for (slot, height) in [(near_at, walker.z), (far_at, target.2)] {
            if let Some(slot) = slot {
                walker.waypoint_heights[usize::from(slot)] = height;
            }
        }
        walker.waypoint_lengths = crate::motion::path_lengths(walker);
        assert!(near_at.is_none_or(|n| far_at.is_none_or(|f| n < f)), "the near point first");
        let count = self.sidesteps(&unit).saturating_add(1);
        let unit = self.unit_mut(index);
        unit.goal.try_again(8);
        self.set_sidesteps(index, count);
        Pass::Done(None)
    }

    /// One probe of a sidestep: the tile under `point` adds the objects listed on it to
    /// `score` when the unit may stand there (`IsTilePassableForUnit_0062c7c8`), or closes the
    /// side when it is a diagonal step from the unit's tile whose two corner tiles both hold a
    /// wall that stops a melee line (`TileBlocksLineOfFire_00637c09` at height 0); a tile it
    /// may not stand on leaves the score as it was. A closed side stays closed only until the
    /// next probe adds to it, as the original's counter does.
    fn side_score(&self, unit: &Unit, point: (f32, f32), score: Side) -> Side {
        assert!(point.0.is_finite() && point.1.is_finite(), "a probe point");
        let (x, y) = (floor(point.0), floor(point.1));
        let (Ok(tx), Ok(ty)) = (u32::try_from(x), u32::try_from(y)) else { return score };
        if !self.may_stand(unit, (tx, ty)) {
            return score;
        }
        let (ux, uy) = unit.tile();
        let (ux, uy) = (i32::try_from(ux).expect("map"), i32::try_from(uy).expect("map"));
        if (x - ux).abs() == 1 && (y - uy).abs() == 1 {
            let blocks = |tile: (i32, i32)| self.tile_blocks(tile, 0.0, true).0;
            if blocks((x, uy)) && blocks((ux, y)) {
                return CLOSED;
            }
        }
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on((tx, ty), &mut listed);
        assert!(on <= listed.len(), "a bounded list");
        // Shots in flight, their remains and patrol points are on the list too.
        let on = u32::try_from(on).expect("small") + self.apart_on((tx, ty));
        // So is a unit replaced this tick, dead but not yet deleted; the new one is on none.
        let on = on + u32::try_from(self.replaced_on((tx, ty)).count()).expect("small");
        score.wrapping_add(i32::try_from(on).expect("small"))
    }

    /// GetNextMoveWaypoint's entry (class slot 50, 00620c31): a walking class (`class+0x5d4`
    /// bit 1) with a waypoint after the one reached gives that one up to the first object on
    /// its tile that does not let it pass (unit slot 18), or, with none, to one on the second
    /// corner tile of a diagonal step from its own tile when objects on both corner tiles
    /// refuse it (`SetWaypointBlocker`, order code 2); then the reached waypoint is popped.
    pub(super) fn get_next_move_waypoint(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit).unit_class;
        assert!(index < self.unit_count, "a unit of the table");
        if WALKING_CLASSES.contains(&class) && unit.waypoints_left() >= 2 {
            let (x, y) = unit.waypoints[usize::from(unit.waypoint_next) + 1];
            if let Some(blocker) = self.waypoint_blocker(&unit, (u32::from(x), u32::from(y))) {
                self.name_blocker(index, blocker);
                self.unit_mut(index).order_code = crate::units::ORDER_GIVEN_UP;
            }
        }
        // `PopReachedWaypoint` (005edcf4) leaves the arrival flag, which Advance's entry clears.
        self.next_waypoint(index);
        assert_eq!(self.units()[crate::map::index(index)].blocked_ms, 0.0, "popping clears it");
    }

    /// Unit `index`'s next waypoint is given up to `blocker` (`SetWaypointBlocker` 005eff37); a
    /// projectile is looked for when it is deleted ([`World::projectiles_leave_tiles`]).
    pub(crate) fn name_blocker(&mut self, index: u32, blocker: Option<u32>) {
        assert!(index < self.unit_count, "a unit of the table");
        assert!(blocker != Some(u32::MAX), "an id, not the mark of none");
        let unit = self.unit_mut(index);
        (unit.blocker, unit.blocker_tile) = (blocker, None);
        if blocker.is_some_and(|id| self.projectile_listed(id).is_some()) {
            self.leaving.name();
        }
    }

    /// The object a static collision names when it gives up the waypoint on `tile`
    /// (`SetWaypointBlocker` from `EEPMLand::virtual_21` 0054e275 and
    /// `EEPMNaval::ResolveStaticCollision` 00550300): the walk over the tile's objects stops at
    /// the first that refuses the unit (slot 18), and the last object looked at is the blocker,
    /// so with none refusing (a diagonal step whose corners refuse it) the tile's last one.
    /// `None` on a tile listing nothing.
    pub(crate) fn static_blocker(&self, unit: &Unit, tile: (u32, u32)) -> Option<u32> {
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on(tile, &mut listed);
        let refuses = |object: &Unit| !self.lets_pass(object, unit);
        self.last_looked_at(tile, &listed[..on], &refuses)
    }

    /// [`World::static_blocker`] for a land unit (0054e275), whom a building still to be
    /// finished refuses no tile ([`World::may_step_by_land`]).
    pub(crate) fn land_blocker(&self, unit: &Unit, tile: (u32, u32)) -> Option<u32> {
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on(tile, &mut listed);
        let refuses =
            |object: &Unit| !self.lets_pass(object, unit) && !self.unfinished_site(object);
        self.last_looked_at(tile, &listed[..on], &refuses)
    }

    /// The id of the first of `listed`, `tile`'s units, that `refuses`, else of the last on the
    /// tile's list: where the collisions' walk over a tile's objects ends. A patrol's PathPoint
    /// is an object of the list too; it blocks nothing (`dbobjects` 223), so it is only ever
    /// the last (NeoEE, fleet game 511, tick 10,259: 0054e275 hands 005eff37 the patrol point on
    /// the waypoint's tile when the step's corners refuse it).
    fn last_looked_at(
        &self,
        tile: (u32, u32),
        listed: &[u32],
        refuses: &dyn Fn(&Unit) -> bool,
    ) -> Option<u32> {
        let refuser =
            listed.iter().copied().find(|at| refuses(&self.units()[crate::map::index(*at)]));
        assert!(listed.len() <= crate::lookup::TILE_UNITS_MAX, "a bounded list");
        assert!(refuser.is_none_or(|f| f < self.unit_count), "a unit of the world");
        let id = |at: u32| self.units()[crate::map::index(at)].id;
        refuser.map(id).or_else(|| self.last_on(tile, listed))
    }

    /// The id of the last object on `tile`'s list, whose units are `listed`: the oldest, a unit
    /// or a patrol point ([`World::oldest_point_on`]), or a projectile
    /// ([`World::oldest_projectile_on`]), which is on the list as any unit is and refuses nobody
    /// (NeoEE, a friend's autosave, tick 192,433: 005eff37 is handed the arrow over the
    /// waypoint's tile when walls hold both corners of the step). Whoever comes onto a tile goes
    /// to its list's head (00616f9d), so a unit that walked under a projectile is before it. A
    /// unit replaced this tick is on the list still, dead, and refuses nobody
    /// ([`World::replaced_on`]).
    fn last_on(&self, tile: (u32, u32), listed: &[u32]) -> Option<u32> {
        let unit = listed.last().map(|at| self.units()[crate::map::index(*at)]);
        let unit = unit.into_iter().chain(self.replaced_on(tile)).min_by_key(|u| u.listed);
        let point = self.oldest_point_on(tile);
        let stands = match (unit, point) {
            (Some(unit), Some((stamp, _))) if stamp >= unit.listed => Some(unit.id),
            (_, Some((_, id))) => Some(id),
            (unit, None) => unit.map(|u| u.id),
        };
        assert_eq!(stands.is_some(), unit.is_some() || point.is_some(), "one if there are any");
        assert!(unit.is_none_or(|u| u.listed != 0), "a listed unit");
        // A point's stamp is that of the last listing before it, so an equal one is older.
        let since = match (unit, point) {
            (Some(unit), Some((stamp, _))) => unit.listed.min(stamp.saturating_add(1)),
            (Some(unit), None) => unit.listed,
            (None, Some((stamp, _))) => stamp.saturating_add(1),
            (None, None) => u32::MAX,
        };
        let first =
            self.oldest_projectile_on(tile).filter(|(stamp, _)| stands.is_none() || *stamp < since);
        first.map(|(_, id)| id).or(stands)
    }

    /// Whether the step to tile `next` is refused `unit`, by an object on it or, for a diagonal
    /// step, at both its corners ([`World::get_next_move_waypoint`]), and the last object looked
    /// at, which `GetNextMoveWaypoint` (00620c31) names as the blocker. A corner off the map
    /// refuses the step and names nothing, so the object named before it stays.
    fn waypoint_blocker(&self, unit: &Unit, next: (u32, u32)) -> Option<Option<u32>> {
        assert!(next.0 < self.map().side() && next.1 < self.map().side(), "a waypoint's tile");
        let mut last = None;
        // Whether `tile` refuses the unit; the walk stops at the first object that does, and
        // with none it ends at the tile's last.
        let mut refuses = |tile: (u32, u32)| -> bool {
            let mut listed = crate::lookup::tile_units();
            let on = self.listed_on(tile, &mut listed);
            let refuser = listed[..on]
                .iter()
                .map(|at| &self.units()[crate::map::index(*at)])
                .find(|object| !self.lets_pass(object, unit));
            last = refuser.map(|r| r.id).or_else(|| self.last_on(tile, &listed[..on])).or(last);
            refuser.is_some()
        };
        if refuses(next) {
            return Some(last);
        }
        let here = (floor(unit.x), floor(unit.y));
        let to = (i32::try_from(next.0).expect("map"), i32::try_from(next.1).expect("map"));
        if (here.0 - to.0).abs() != 1 || (here.1 - to.1).abs() != 1 {
            return None;
        }
        let (hx, hy) = (here.0.unsigned_abs(), here.1.unsigned_abs());
        for corner in [(hx, next.1), (next.0, hy)] {
            if self.map().tile(corner.0, corner.1).is_some() && !refuses(corner) {
                return None;
            }
        }
        assert!(last != Some(0), "an object of the world");
        Some(last)
    }
}

/// `GEVector::Normalize` (`lle` 10001a71) of a level vector: the double root of the summed
/// squares; within 1e-4 of 0 a zero vector, else each component times the length's
/// reciprocal, stored.
fn normalize((x, y): (f32, f32)) -> (f32, f32) {
    let length = X87::load_double((X87::load(x) * x + X87::load(y) * y).double()).sqrt();
    if length.double() <= f64::from(f32::from_bits(0x38d1_b717)) {
        return (0.0, 0.0);
    }
    let inverse = 1.0 / length;
    let normal = ((inverse * x).store(), (inverse * y).store());
    assert!(normal.0.is_finite() && normal.1.is_finite(), "a direction");
    assert!(normal.0.abs() <= 1.0 + 1.0e-6, "a unit's component");
    normal
}

/// The end tiles of a unit's turned line (`ListUnitFootprintTiles_0063305a`'s second branch)
/// at `at`, turned by `(yaw, pitch)`: its forward axis, the transformation applied to
/// `(0, 1, 0)` (`GETransformation::Apply`), normalized (`GEVector::Normalize`) and each
/// component times `radius`, stored; a line from `at` along that (`GE3DLine`), and its points
/// at 0.5 (`DAT_00824ad0`) and −0.5 (`DAT_0082ab5c`) floored.
pub(crate) fn turned_line(
    at: [f32; 3],
    (yaw, pitch): (f32, f32),
    radius: f32,
) -> ((i32, i32), (i32, i32)) {
    let rows = crate::models::oriented(yaw, pitch, 0.0, [0.0; 3]);
    let forward = crate::turrets::normalized3(crate::turrets::apply(&rows, [0.0, 1.0, 0.0], false));
    let direction = forward.map(|v| (X87::load(radius) * v).store());
    let line = crate::physical::Line { start: at, direction };
    let (ahead, behind) = (line.point_at(0.5), line.point_at(-0.5));
    let from = (floor(ahead[0]), floor(ahead[1]));
    let to = (floor(behind[0]), floor(behind[1]));
    let span = f64::from((from.0 - to.0).abs().max((from.1 - to.1).abs()));
    assert!(radius > 0.0, "a line with a length");
    assert!(span <= f64::from(radius) + 1.0, "a line of the unit's length");
    (from, to)
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "small seeded test values"
)]
mod tests {
    extern crate std;
    use super::*;
    use crate::behavior::Goal;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Lays waypoints `tiles` on unit `index`, nearest first.
    fn lay(world: &mut World<'_>, index: u32, tiles: &[(u16, u16)]) {
        let unit = world.unit_mut(index);
        unit.waypoints[..tiles.len()].copy_from_slice(tiles);
        unit.waypoint_count = u8::try_from(tiles.len()).unwrap();
        unit.waypoint_next = 0;
        unit.waypoint_lengths = crate::motion::path_lengths(unit);
    }

    fn waypoints(world: &World<'_>, index: u32) -> Vec<(u16, u16)> {
        let unit = world.units()[crate::map::index(index)];
        unit.waypoints[usize::from(unit.waypoint_next)..usize::from(unit.waypoint_count)].to_vec()
    }

    /// The avoided tiles: the line between two tiles without its ends (thin), the corners and
    /// the next waypoint, less the goal wherever it is listed (0062303b), sorted and each once.
    #[test]
    fn avoided_tiles_are_the_line_the_corners_and_the_next_waypoint() {
        let avoid = Avoid {
            line: Some(((2, 2), (6, 2))),
            goal: (4, 2),
            next: Some((3, 3)),
            corners: Some([(1, 1), (3, 3)]),
            ..Avoid::default()
        };
        let mut out = [(0, 0); AVOID_TILES_MAX];
        let count = avoid.tiles(64, &mut out);
        assert_eq!(out[..count], [(1, 1), (3, 2), (3, 3), (5, 2)]);
        assert!(!Avoid::default().is_set() && avoid.is_set());
        let cornered = Avoid { goal: (1, 1), ..avoid };
        let count = cornered.tiles(64, &mut out);
        assert_eq!(out[..count], [(3, 2), (3, 3), (4, 2), (5, 2)], "not the goal's corner");
        let next = Avoid { goal: (3, 3), corners: None, ..avoid };
        let count = next.tiles(64, &mut out);
        assert_eq!(out[..count], [(3, 2), (4, 2), (5, 2)], "nor the goal's next waypoint");
    }

    /// A ship with one waypoint left, straight beside it, whose goal lies past the waypoint's
    /// far side: the point ahead is the goal's tile, a diagonal step away, so the waypoint is
    /// one of the step's corners. It is not avoided (0062303b), the local path reaches it, and
    /// leaving it out of the push leaves the ship no waypoints (oracle seed 50001, tick 8204).
    #[test]
    fn a_ship_reaches_the_waypoint_on_a_corner_of_its_way() {
        let mut fixture = Fixture::sized(20);
        let ship = crate::classes::Class { unit_class: 4, tile_size: 1, ..fixture.classes[1] };
        fixture.classes.push(ship);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(3);
        let id = world.spawn(0, class, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let (point, facing) = (crate::behavior::Point::Centre, crate::behavior::Facing::default());
        let target = Target::Location { x: 21, y: 19, point, facing };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        lay(&mut world, index, &[(21, 20)]);
        assert_eq!(world.repath(index), None);
        let after = world.units()[crate::map::index(index)];
        assert_eq!(after.avoid.corners, Some([(20, 19), (21, 20)]), "a diagonal step");
        assert_eq!((after.order_code, after.waypoints_left()), (ORDER_MERGED, 0));
    }

    /// A ship with one waypoint left whose goal's point is off the map, a place in its group's
    /// formation past the edge: the way ahead it avoids runs to the tile the point's floors name
    /// (006225e7: slot 2's three floats floored at 00622cd4, with no tile looked up), not to the
    /// map's tile nearest it, where a path to the goal leads. In NeoEE's game 5050 a U Boat of a
    /// computer player at the west corner bound for (-0.68, 60.24) went round another way.
    #[test]
    fn a_ship_bound_off_the_map_steers_for_the_point_itself() {
        let mut fixture = Fixture::sized(20);
        let ship = crate::classes::Class { unit_class: 4, tile_size: 1, ..fixture.classes[1] };
        fixture.classes.push(ship);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(3);
        let row = (0..world.map().side()).find(|&y| world.map().tile(3, y).is_some()).unwrap() + 2;
        let y = row as f32 + 0.5;
        let id = world.spawn(0, class, 5.5, y, None).unwrap();
        let index = world.index_of(id).unwrap();
        let goal = [-1.25, y + 3.0, 0.0];
        let (x, near) = crate::group_move::goal_tile(world.map(), goal);
        let point = crate::behavior::Point::exact(goal[0], goal[1], goal[2]);
        let facing = crate::behavior::Facing::default();
        let target = Target::Location { x, y: near, point, facing };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        let row = row as u16;
        lay(&mut world, index, &[(4, row)]);
        let _ = world.repath(index);
        let after = world.units()[crate::map::index(index)];
        assert_eq!(after.avoid.line, Some(((5, row), (-2, i32::from(row) + 3))), "off the map");
        assert_ne!((i32::from(x), i32::from(near)), (-2, i32::from(row) + 3), "not the tile's");
        assert_eq!(Avoid::from_words(after.avoid.words()), Some(after.avoid), "a save keeps it");
    }

    /// A hand-to-hand attacker whose target went into a building, repathing with no waypoints
    /// left, leads to the target's place off the map (0060af05), and the way ahead it avoids
    /// runs straight at that corner (00622cd4 floors the point itself): the diagonal, not the
    /// line to the map's tile nearest it. In rich game 2101 a Halberdier then walked round the
    /// tile across from it (tick 6996).
    #[test]
    fn an_attacker_of_a_unit_off_the_map_steers_for_its_place_there() {
        let mut fixture = Fixture::sized(20);
        fixture.players = 3;
        fixture.classes[1].melee = true;
        let mut world = fixture.world(2);
        world.set_war(1, 2, true);
        let fighter = world.spawn(1, 1, 14.5, 20.5, None).unwrap();
        let target = world.spawn(2, 1, 12.5, 14.5, None).unwrap();
        let (a, t) = (world.index_of(fighter).unwrap(), world.index_of(target).unwrap());
        world.unit_mut(t).held = true;
        let unit = world.unit_mut(a);
        unit.goal = Goal { target: Target::Unit { id: target, tile: (12, 14) }, ..unit.goal };
        let _ = world.repath(a);
        let after = world.units()[a as usize];
        assert_eq!(after.avoid.line, Some(((14, 20), (-10_000, -10_000))), "its place");
        let mut tiles = [(0, 0); AVOID_TILES_MAX];
        let count = after.avoid.tiles(world.map().side(), &mut tiles);
        assert!(tiles[..count].contains(&(13, 19)), "the diagonal: {:?}", &tiles[..count]);
        assert!(!tiles[..count].contains(&(14, 19)), "no other tile beside it");
        assert_eq!(Avoid::from_words(after.avoid.words()), Some(after.avoid), "a save keeps it");
    }

    /// The local search treats the unit's avoided tiles as blocked and gives a path when it
    /// reaches its goal, or a tile straight beside a closed one (`FindLocalPath_004a1e11`); a
    /// goal shut in gives none.
    #[test]
    fn local_paths_go_round_avoided_tiles_and_end_on_the_goal() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut path = [(0, 0); crate::paths::PATH_TILES];
        let straight = world.find_local_path(index, (20, 20), (22, 20), &mut path);
        assert_eq!(path[..crate::map::index(straight)], [(20, 20), (21, 20), (22, 20)]);
        world.unit_mut(index).avoid = Avoid { next: Some((21, 20)), ..Avoid::default() };
        let round = world.find_local_path(index, (20, 20), (22, 20), &mut path);
        let round = &path[..crate::map::index(round)];
        assert!(round.len() >= 3 && !round.contains(&(21, 20)), "round it: {round:?}");
        assert_eq!(round.last(), Some(&(22, 20)), "on the goal");
        world.map_mut().add_blocker((24, 20), 1, false);
        let beside = world.find_local_path(index, (20, 20), (24, 20), &mut path);
        assert_eq!(path[crate::map::index(beside) - 1], (23, 20), "straight beside it");
        for (x, y) in (22..=26).flat_map(|x| (18..=22).map(move |y| (x, y))) {
            world.map_mut().add_blocker((x, y), 1, false);
        }
        assert_eq!(world.find_local_path(index, (20, 20), (24, 20), &mut path), 0, "shut in");
    }

    /// A building founded over the eighth waypoint, with one more behind it: the local path
    /// ends straight beside that waypoint, is taken because the last but one of the unit's
    /// waypoints is the goal (00623216 to 006232a8), and joins the waypoints left; with nothing
    /// behind it the path is refused, a second failure in a row that ends the move. Fleet
    /// 513's tick 6,202, moved to an open map: the unit there went idle in the port.
    #[test]
    fn a_waypoint_built_over_is_passed_beside() {
        let run = |behind: bool| {
            let mut fixture = Fixture::sized(20);
            let mut world = fixture.world(3);
            let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let mut way = [(0u16, 20u16); 9];
            for (tile, x) in way.iter_mut().zip(21u16..) {
                tile.0 = x;
            }
            lay(&mut world, index, &way[..if behind { 9 } else { 8 }]);
            world.map_mut().add_blocker((28, 20), 1, false);
            world.unit_mut(index).order_code = crate::units::ORDER_GIVEN_UP;
            let next = world.repath(index);
            (next, world.units()[crate::map::index(index)], waypoints(&world, index))
        };
        let (next, unit, laid) = run(true);
        assert_eq!((next, unit.order_code), (None, ORDER_MERGED), "a path taken");
        assert!(!laid.contains(&(21, 20)), "round the tile ahead: {laid:?}");
        assert!(laid.contains(&(27, 20)), "to the tile beside the building: {laid:?}");
        let (next, unit, _) = run(false);
        assert_eq!((next, unit.speed), (Some(action::IDLE), 0.0), "no way to the last");
    }

    /// The avoided tiles last until a path is delivered: the local search, which delivers
    /// none, leaves them; the next request's bounded search (`BoundedLocalPathSearch_004a24e1`)
    /// goes round them and empties them (`VectorEraseAll_00412f8f` on `+0x194`, 004a26c0), so
    /// the request after it goes straight over the tile (neoee-31 after tick 9989).
    #[test]
    fn a_delivered_path_empties_the_avoided_tiles() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).avoid = Avoid { next: Some((21, 20)), ..Avoid::default() };
        let mut path = [(0, 0); crate::paths::PATH_TILES];
        assert!(world.find_local_path(index, (20, 20), (23, 20), &mut path) > 0);
        assert!(world.units()[crate::map::index(index)].avoid.is_set(), "nothing delivered");
        assert!(world.request_path(index, (23, 20)));
        assert!(!waypoints(&world, index).contains(&(21, 20)), "the first goes round");
        assert!(!world.units()[crate::map::index(index)].avoid.is_set(), "and empties them");
        world.stop_waypoints(index);
        assert!(world.request_path(index, (23, 20)));
        assert_eq!(waypoints(&world, index), [(21, 20), (22, 20), (23, 20)], "then straight");
    }

    /// RepathAroundObstacle's local path: the next waypoint and the line to it are avoided,
    /// the path to the third waypoint goes round, and the push stops one short of its end, so
    /// the waypoint aimed at is left out (006231fa); order code 1, not arrived.
    #[test]
    fn a_repath_goes_round_and_leaves_the_waypoint_aimed_at_out() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        lay(&mut world, index, &[(21, 20), (22, 20), (23, 20)]);
        world.unit_mut(index).blocked_ms = 4000.0;
        assert_eq!(world.repath(index), None);
        let after = world.units()[crate::map::index(index)];
        let laid = waypoints(&world, index);
        assert!(!laid.contains(&(21, 20)) && !laid.contains(&(23, 20)), "{laid:?}");
        assert_eq!(laid.last(), Some(&(22, 20)), "the tile before the aim");
        assert_eq!((after.order_code, after.arrived, after.blocked_ms), (ORDER_MERGED, false, 0.0));
        assert_eq!(after.avoid.next, Some((21, 20)), "the next waypoint stays avoided");
    }

    /// A hand-to-hand attacker with no waypoints left asks its attack goal for its destination
    /// with the goal's own point in the buffer (006225e7 at 00622687 and 00622cd4); a target
    /// with no room round it is given up (`FUN_0062cf6a`'s melee branch calls
    /// `HandleUnreachableTarget_0062cd76` whoever asks), and with no other enemy near, the
    /// buffer is left as it was (no tile round it can be stood on): the local path steers for the goal's point, not the target's
    /// tile, the point and its height stored back (slot 31) and claimed. With an enemy within two
    /// tiles of the old target's kept tile, its low corner (19, 19), that one becomes the target
    /// and the unit enters CheckRange.
    #[test]
    fn a_melee_repath_gives_a_boxed_in_target_up() {
        let run = |other: bool| {
            let mut fixture = Fixture::sized(20);
            fixture.players = 3;
            fixture.classes[1].melee = true;
            fixture.classes[1].inner_collision_sphere = 0.3;
            // It sees the enemy beside its target.
            fixture.classes[1].line_of_sight = 12.0;
            fixture.classes[4].maximum_velocity = 0.0;
            let mut world = fixture.world(4);
            world.set_war(1, 2, true);
            let fighter = world.spawn(1, 1, 14.5, 20.5, None).unwrap();
            let target = world.spawn(2, 4, 20.5, 20.5, None).unwrap();
            let other = other.then(|| world.spawn(2, 1, 17.5, 18.5, None).unwrap());
            for x in 18..=22 {
                for y in 18..=22 {
                    if (x, y) != (20, 20) {
                        world.map_mut().add_blocker((x, y), 1, false);
                    }
                }
            }
            let (a, t) = (world.index_of(fighter).unwrap(), world.index_of(target).unwrap());
            let unit = world.unit_mut(a);
            unit.goal = Goal { target: Target::Unit { id: target, tile: (20, 20) }, ..unit.goal };
            (unit.approach, unit.lead_height, unit.group) = (Some((16.5, 17.5)), Some(0.25), 1);
            let (at, mut last) = (world.units()[a as usize], (16.5, 17.5, 0.25));
            assert!(world.melee_standing_point(&at, t, &mut last).is_none());
            assert_eq!(last, (16.5, 17.5, 0.25), "no tile reached the room test");
            world.repath(a);
            (world.units()[a as usize], other)
        };
        let (alone, _) = run(false);
        assert_eq!(alone.unreachable.count, 1, "the target is marked");
        assert_eq!(alone.avoid.line, Some(((14, 20), (16, 17))), "steered for the goal's point");
        assert_eq!((alone.approach, alone.lead_height), (Some((16.5, 17.5)), Some(0.25)));
        assert_eq!(alone.claim, Some((16.5, 17.5, 0.25)), "the buffer claimed");
        let (taken, other) = run(true);
        assert!(matches!(taken.goal.target, Target::Unit { id, .. } if Some(id) == other));
        assert_eq!(taken.action, action::CHECK_RANGE, "the new target's entry");
        assert_eq!(taken.avoid.line, Some(((14, 20), (16, 17))), "the old point still steered for");
    }

    /// A target replaced this tick is the old one for the goal that holds it (`+0x30`): a
    /// hand-to-hand attacker blocked beside it marks that one and takes another near (0062275b
    /// to 006227c1), and one that finds no room round it marks that one too (0062cd76). Neither
    /// asks whether it lives, and neither knows the new one, on no list before the tick's end.
    #[test]
    fn a_target_replaced_this_tick_is_given_up_by_its_old_id() {
        let run = |boxed: bool| {
            let mut fixture = Fixture::sized(20);
            fixture.players = 3;
            fixture.classes[1].melee = true;
            fixture.classes[1].line_of_sight = 12.0;
            (fixture.classes[4].unit_class, fixture.classes[4].maximum_velocity) = (2, 0.0);
            fixture.classes.resize(6, crate::classes::Class::default());
            fixture.classes[5] = fixture.classes[4];
            let mut world = fixture.world(4);
            let x = if boxed { 14.5 } else { 18.5 };
            let fighter = world.spawn(1, 1, x, 20.5, None).unwrap();
            let old = world.spawn(2, 4, 20.5, 20.5, None).unwrap();
            let near = world.spawn(2, 1, 18.5, 19.5, None).unwrap();
            world.step();
            world.set_war(1, 2, true);
            for (x, y) in (18..=22).flat_map(|x| (18..=22).map(move |y| (x, y))) {
                if boxed && (x, y) != (20, 20) {
                    world.map_mut().add_blocker((x, y), 1, false);
                }
            }
            world.added.ticking = true;
            world.convert_units(2, 4, 5);
            assert!(world.index_of(old).is_none(), "rebuilt under a new id");
            let at = world.index_of(fighter).unwrap();
            let slot = world.named_slot(old).unwrap();
            let new = world.units()[slot as usize];
            let unit = world.unit_mut(at);
            unit.goal = Goal { target: Target::Unit { id: old, tile: (20, 20) }, ..unit.goal };
            (unit.goal.player, unit.approach) = (false, None);
            if boxed {
                world.attack_point(at, crate::behavior::ranged::Asker::PrepareToMove);
            } else {
                assert!(matches!(world.melee_repath(at, (20.5, 20.5, 0.0)), Pass::Done(None)));
            }
            assert_eq!(world.units()[slot as usize], new, "the new one back in its slot");
            let unit = world.units()[at as usize];
            let marks = [old, new.id].map(|id| unit.unreachable.find(id).is_some());
            (marks, matches!(unit.goal.target, Target::Unit { id, .. } if id == near))
        };
        assert_eq!(run(false), ([true, false], true), "blocked beside it");
        assert_eq!(run(true), ([true, false], true), "no room round it");
    }

    /// The old target passes its own nearness test when its squared distance was rounded up on
    /// being stored (00623404, 0062343a), and a wide one then has the finds sorted by id
    /// (0063a1ac); rounded down, it does not, and the last on the cell's list comes first. The
    /// positions are NeoEE's in live game PortHost8, tick 17842, moved by whole tiles.
    #[test]
    fn an_old_target_rounded_up_sorts_the_new_ones() {
        let chosen = |at: (f32, f32)| {
            let mut fixture = Fixture::sized(20);
            fixture.players = 3;
            (fixture.classes[1].melee, fixture.classes[4].tile_size) = (true, 2);
            let mut world = fixture.world(4);
            world.set_war(1, 2, true);
            let fighter = world.spawn(1, 1, at.0, at.1, None).unwrap();
            let old = world.spawn(2, 4, 20.0, 21.0, None).unwrap();
            let near = [0.5f32, 0.75].map(|x| world.spawn(2, 1, 19.0 + x, 19.9, None).unwrap());
            let [f, o] = [fighter, old].map(|id| world.index_of(id).unwrap());
            let unit = world.unit_mut(f);
            unit.goal = Goal { target: Target::Unit { id: old, tile: (20, 21) }, ..unit.goal };
            world.mark_unreachable(f, o);
            let from = (world.units()[f as usize].x, world.units()[f as usize].y);
            let limit = crate::behavior::melee::flat_distance_squared(from, (20.0, 21.0));
            let exact = crate::weapon_range::flat_squared(from, (20.0, 21.0));
            assert!(world.melee_retarget(f, o, false), "one of the two");
            let Target::Unit { id, .. } = world.units()[f as usize].goal.target else {
                panic!("still an attack")
            };
            (exact < limit, near.iter().position(|n| *n == id))
        };
        // 74.00488 and 76.26427, less 55 and 57.
        assert_eq!(chosen((19.004_883, 19.264_267)), (true, Some(0)), "sorted by id");
        assert_eq!(chosen((19.0, 19.0)), (false, Some(1)), "exact: the list's own order");
    }

    /// An attacker whose target has gone into a building turns on the building: the target
    /// stands off the map, so the building is nearer, however its distance compares with the
    /// place where the target went in. On the map the target keeps the building from passing,
    /// both being as far. A computer's Halberdier did so to a Town Center in the lab's rich game
    /// 2101, tick 13044, the citizen it was after having garrisoned there.
    #[test]
    fn a_target_gone_indoors_leaves_its_building() {
        let turned = |held: bool| {
            let mut fixture = Fixture::sized(20);
            fixture.players = 3;
            fixture.classes[1].melee = true;
            fixture.classes[4] = crate::classes::Class { tile_size: 2, ..fixture.classes[1] };
            let mut world = fixture.world(4);
            world.set_war(1, 2, true);
            let fighter = world.spawn(1, 1, 19.0, 19.0, None).unwrap();
            let house = world.spawn(2, 4, 20.0, 20.0, None).unwrap();
            let man = world.spawn(2, 1, 20.0, 20.0, None).unwrap();
            let [f, h, m] = [fighter, house, man].map(|id| world.index_of(id).unwrap());
            let at = (world.units()[h as usize].x, world.units()[h as usize].y);
            let target = world.unit_mut(m);
            (target.x, target.y) = at;
            if held {
                target.held = true;
            }
            let unit = world.unit_mut(f);
            unit.goal = Goal { target: Target::Unit { id: man, tile: (20, 20) }, ..unit.goal };
            world.mark_unreachable(f, m);
            let found = world.melee_retarget(f, m, false);
            let Target::Unit { id, .. } = world.units()[f as usize].goal.target else {
                panic!("still an attack")
            };
            assert_eq!(id, if found { house } else { man }, "the building or the old target");
            found
        };
        assert!(turned(true), "the building of one who went in");
        assert!(!turned(false), "no nearer than one who stands there");
    }

    /// A sidestep's side counts every object on its tiles' lists, and an arrow lying there (its
    /// remains, a complex unit on its anchor tile, 00621259) is one: with nothing about, the
    /// unit steps to its right (00622bca: the left only when it scores less); with an arrow on
    /// the right side's tile, to its left. NeoEE did so in the lab's battle 2, tick 2446, with a
    /// shot in flight and a fallen one on the right.
    #[test]
    fn a_sidestep_counts_the_arrows_on_the_ground() {
        let side = |arrow: bool| {
            let mut fixture = Fixture::sized(20);
            fixture.players = 3;
            fixture.classes[1].inner_collision_sphere = 0.5;
            let mut world = fixture.world(2);
            let id = world.spawn(1, 1, 14.5, 20.5, None).unwrap();
            let at = world.index_of(id).unwrap();
            if arrow {
                world.remains[0] = crate::remains::Remains {
                    id: 77,
                    tile: (14, 21),
                    action: crate::remains::HANGING,
                    ..Default::default()
                };
                world.remains_count = 1;
            }
            // Toward (+4, 0), so the right side is (0, +1) and the left (0, -1).
            world.unit_mut(at).z = 0.5;
            let _ = world.melee_sidestep(at, (18.5, 20.5, 0.25));
            // Each point keeps its whole vector: the near one the unit's height, the far one the
            // target's. NeoEE's lead on a sidestepping Short Sword reads the first (lab game n2,
            // tick 7042: without it a Javelin found no point to meet it at).
            assert_eq!(world.units()[at as usize].waypoint_heights[..2], [0.5, 0.25]);
            waypoints(&world, at)
        };
        assert_eq!(side(false), [(14, 21), (18, 21)], "the right without a reason");
        assert_eq!(side(true), [(14, 19), (18, 19)], "the emptier left");
    }

    /// Walls that close the left near point end that side before its far point moves across
    /// (00622acb), so taking the right moves the far point two steps further out (00622c15): from
    /// the target at (18.5, 24.5), with a step of (-0.707, 0.707), to three steps from it at
    /// (16.4, 26.6), where without the walls it lies one step from it at (17.8, 25.2).
    #[test]
    fn a_sidestep_with_its_left_closed_reaches_three_steps_past_the_target() {
        let side = |walled: bool| {
            let mut fixture = Fixture::sized(20);
            fixture.players = 3;
            fixture.classes[1].inner_collision_sphere = 0.5;
            let wall = crate::classes::Class {
                present: true,
                hit_points: 100,
                blocks: true,
                tile_size: 1,
                passes: [true; crate::map::TILE_CLASS_COUNT],
                ..crate::classes::Class::default()
            };
            fixture.classes.push(wall);
            let wall = fixture.classes.len() - 1;
            fixture.sets = [[0u64; crate::effects::SET_WORDS]; 10].to_vec();
            fixture.sets[9][0] = 1 << wall;
            let mut world = fixture.world(4);
            let id = world.spawn(1, 1, 14.5, 20.5, None).unwrap();
            if walled {
                // The two corners of the diagonal step to the left near point, on (15, 19).
                for (x, y) in [(15.5, 20.5), (14.5, 19.5)] {
                    world.spawn(1, u16::try_from(wall).unwrap(), x, y, None).unwrap();
                }
            }
            world.count_blockers();
            let at = world.index_of(id).unwrap();
            let _ = world.melee_sidestep(at, (18.5, 24.5, 0.0));
            waypoints(&world, at)
        };
        assert_eq!(side(false), [(13, 21), (17, 25)], "one step to the right of each");
        assert_eq!(side(true), [(13, 21), (16, 26)], "the far one three steps out");
    }

    /// A soldier replaced this tick counts on his tile until the tick's deletions, as a sidestep
    /// counts everything the list holds (00622bca) and a static collision (0054e275) names the
    /// last object there whatever its life: the old one, dead, by his old id.
    #[test]
    fn a_unit_replaced_this_tick_counts_on_its_tile() {
        let mut fixture = Fixture::sized(20);
        fixture.players = 3;
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[1];
        let mut world = fixture.world(2);
        let id = world.spawn(1, 1, 14.5, 20.5, None).unwrap();
        let other = world.spawn(2, 1, 14.5, 21.5, None).unwrap();
        world.added.ticking = true;
        world.convert_units(2, 1, 5);
        assert!(world.index_of(other).is_none(), "rebuilt under a new id");
        let at = world.index_of(id).unwrap();
        let unit = world.units()[crate::map::index(at)];
        assert_eq!(world.static_blocker(&unit, (14, 21)), Some(other), "the old one's id");
        assert_eq!(world.side_score(&unit, (14.5, 21.5), 0), 1, "one on the tile");
        let _ = world.melee_sidestep(at, (18.5, 20.5, 0.25));
        assert_eq!(waypoints(&world, at), [(14, 19), (18, 19)], "the emptier left");
        world.flush_additions();
        let now = world.static_blocker(&unit, (14, 21)).expect("the new one");
        assert!(now != other && world.index_of(now).is_some(), "listed at the tick's end");
    }

    /// The sidestep count is the attack goal's (`EEUGAttackUnit+0x3c`): an order on the same
    /// target makes a new goal, which starts with none (0060ad45), as does one whose old goal was
    /// destroyed; a target changed in place keeps the goal, its count and the tile it recorded
    /// (slot 27, 0060b931). In live game Drop6 a Phalanx whose way to a soldier was blocked took
    /// a building near him, was drawn off by another soldier, and then dropped its waypoints as
    /// soon as it reached one, because the goal still held the first soldier's tile.
    #[test]
    fn a_new_attack_goal_starts_with_no_sidesteps() {
        let mut fixture = Fixture::sized(20);
        fixture.players = 3;
        let mut world = fixture.world(4);
        world.set_war(1, 2, true);
        let fighter = world.spawn(1, 1, 18.5, 20.5, None).unwrap();
        let first = world.spawn(2, 1, 20.5, 20.5, None).unwrap();
        let second = world.spawn(2, 1, 20.5, 22.5, None).unwrap();
        let at = world.index_of(fighter).unwrap();
        let count = |world: &World<'_>| world.sidesteps(&world.units()[at as usize]);
        let attack = |id: u32, y: u16| Goal {
            target: Target::Unit { id, tile: (20, y) },
            player: true,
            attempts: 0,
        };
        assert!(world.give_order(at, attack(first, 20), false));
        world.set_sidesteps(at, 1);
        assert_eq!(count(&world), 1, "stepped aside once");
        assert!(world.give_order(at, attack(first, 20), false));
        assert_eq!(count(&world), 0, "a new goal on the same target");
        world.set_sidesteps(at, 2);
        let other = world.index_of(second).unwrap();
        world.take_new_target(at, other);
        assert_eq!(count(&world), 2, "the same goal with another target");
        let kept = Target::Unit { id: second, tile: (20, 20) };
        assert_eq!(world.units()[at as usize].goal.target, kept, "the first target's tile");
        assert!(world.condition(at, 2034), "EnemyUnitMoved");
        world.push_goal(at, attack(first, 20), true);
        assert_eq!(count(&world), 0, "a goal of its own in front");
    }

    /// The world's first unit has id 0, and an attack on it counts its sidesteps like any other
    /// (`EEUGAttackUnit+0x3c`, raised at 00622c50): the second repath takes the local path
    /// (00622738). In sea game 837, tick 23,099, a Cataphract sent at the first animal stepped
    /// aside again and again, where NeoEE's stopped and gave its waypoint up.
    #[test]
    fn a_target_of_id_0_has_its_sidesteps_counted() {
        for gaia in [true, false] {
            let mut fixture = Fixture::sized(20);
            fixture.players = 3;
            (fixture.classes[1].melee, fixture.classes[1].inner_collision_sphere) = (true, 0.5);
            let mut world = fixture.world(4);
            world.set_war(1, 2, true);
            let owner = if gaia { 0 } else { 2 };
            let target = world.spawn(owner, 1, 16.5, 10.5, None).unwrap();
            let fighter = world.spawn(1, 1, 14.5, 10.5, None).unwrap();
            assert_eq!(target == 0, gaia, "gaia's first unit alone has id 0");
            let at = world.index_of(fighter).unwrap();
            let goal = Goal {
                target: Target::Unit { id: target, tile: (16, 10) },
                player: true,
                attempts: 0,
            };
            assert!(world.give_order(at, goal, false));
            world.unit_mut(at).speed = 0.8;
            world.repath(at);
            let unit = world.units()[at as usize];
            assert_eq!((world.sidesteps(&unit), unit.waypoints_left()), (1, 2), "stepped aside");
            world.unit_mut(at).speed = 0.8;
            world.repath(at);
            let unit = world.units()[at as usize];
            assert_eq!(world.sidesteps(&unit), 0, "the second takes the local path, cleared");
            assert!(unit.avoid.is_set(), "with tiles to avoid");
        }
    }

    /// An attack goal whose attempts are set to 0 forgets its sidesteps (slot 23, 0060ba00):
    /// at each strike (0060b26f), and when another goal is pushed in front of it. In live game
    /// q2 a Short Sword who had struck since his last sidestep took another at tick 10333.
    #[test]
    fn a_strike_clears_the_sidesteps() {
        let mut fixture = Fixture::sized(20);
        fixture.players = 3;
        let mut world = fixture.world(4);
        world.set_war(1, 2, true);
        let fighter = world.spawn(1, 1, 18.5, 20.5, None).unwrap();
        let foe = world.spawn(2, 1, 19.5, 20.5, None).unwrap();
        let other = world.spawn(2, 1, 20.5, 22.5, None).unwrap();
        let at = world.index_of(fighter).unwrap();
        let attack = |id: u32, tile: (u16, u16)| Goal {
            target: Target::Unit { id, tile },
            player: true,
            attempts: 0,
        };
        assert!(world.give_order(at, attack(foe, (19, 20)), false));
        world.set_sidesteps(at, 1);
        world.attack_entry_tail(at);
        assert_eq!(world.units()[at as usize].sidesteps, (0, 0), "a strike");
        world.set_sidesteps(at, 1);
        world.push_goal(at, attack(other, (20, 22)), true);
        assert_eq!(world.units()[at as usize].sidesteps, (0, 0), "waiting behind another");
    }

    /// With more than eight waypoints a land unit aims at the eighth, and the merge joins the
    /// ones beyond it; the push still stops one short of the merged path's end.
    #[test]
    fn a_long_path_aims_at_the_eighth_waypoint_and_joins_the_rest() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let row: Vec<(u16, u16)> = (21..31).map(|x| (x, 20)).collect();
        lay(&mut world, index, &row);
        assert_eq!(world.repath(index), None);
        let laid = waypoints(&world, index);
        assert!(laid.contains(&(28, 20)) && laid.contains(&(29, 20)), "joined on: {laid:?}");
        assert_eq!(laid.last(), Some(&(29, 20)), "the last left out: {laid:?}");
        assert!(!laid.contains(&(21, 20)), "the next waypoint avoided");
    }

    /// The local path's last point is the point of the waypoint it reaches for, and the
    /// waypoints joined behind bring their own (00623157, 004a21f7): one that stood off its
    /// tile's centre still does, with its height.
    #[test]
    fn a_long_path_keeps_the_points_of_the_waypoints_it_joins() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let row: Vec<(u16, u16)> = (21..31).map(|x| (x, 20)).collect();
        let mut points: Vec<[f32; 3]> =
            row.iter().map(|tile| crate::unit_paths::centre(*tile, 0.0)).collect();
        (points[7], points[8]) = ([28.25, 20.75, 0.5], [29.75, 20.25, 0.25]);
        world.lay_points(index, &row, &points);
        assert_eq!(world.repath(index), None);
        let unit = world.units()[crate::map::index(index)];
        let left = unit.waypoints_left();
        assert_eq!(world.waypoint_ahead(&unit, left - 2), points[7], "the one reached for");
        assert_eq!(world.waypoint_ahead(&unit, left - 1), points[8], "one joined");
    }

    /// No local path: the first failure sets the order code to 2, the second gives up for Idle
    /// (a unit at no tree), stopped and still.
    #[test]
    fn two_failures_in_a_row_give_the_goal_up() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.map_mut().add_blocker((23, 20), 1, false);
        lay(&mut world, index, &[(21, 20), (22, 20), (23, 20)]);
        world.unit_mut(index).speed = 1.0;
        assert_eq!(world.repath(index), None);
        assert_eq!(world.units()[crate::map::index(index)].order_code, 2, "a first failure");
        assert_eq!(waypoints(&world, index).len(), 3, "the path kept");
        assert_eq!(world.repath(index), Some(action::IDLE));
        let after = world.units()[crate::map::index(index)];
        assert_eq!((after.order_code, after.speed), (0, 0.0));
        assert_eq!(after.physics, super::super::Physics::Hold, "physics action 6");
    }

    /// Standing on the point ahead the unit has arrived: order code 8, nothing searched.
    #[test]
    fn a_unit_on_the_point_ahead_has_arrived() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        lay(&mut world, index, &[(20, 20), (21, 20)]);
        assert_eq!(world.repath(index), None);
        let after = world.units()[crate::map::index(index)];
        assert_eq!((after.order_code, after.arrived), (crate::units::ORDER_STOPPED, true));
        assert!(!after.avoid.is_set(), "nothing listed");
    }

    /// GetNextMoveWaypoint: an object on the next waypoint's tile that refuses the walker
    /// becomes its blocker (order code 2), and the reached waypoint is popped; the repath then
    /// avoids the blocker's footprint (its sphere 3, three tiles wide) and lets it go.
    #[test]
    fn a_blocked_next_waypoint_names_its_blocker() {
        let mut fixture = Fixture::sized(20);
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(3);
        let walker = world.spawn(0, 1, 19.5, 20.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let hall = world.spawn(1, 4, 22.5, 20.5, None).unwrap();
        lay(&mut world, index, &[(19, 20), (21, 20), (25, 20)]);
        world.get_next_move_waypoint(index);
        let after = world.units()[crate::map::index(index)];
        assert_eq!((after.blocker, after.order_code), (Some(hall), 2), "named");
        assert_eq!(after.waypoints_left(), 2, "the reached one popped");
        let unit = world.units()[crate::map::index(index)];
        let shape = world.blocker_shape(&unit);
        assert!(matches!(shape, Shape::Footprint { .. }), "{shape:?}");
        let _ = world.repath(index);
        let after = world.units()[crate::map::index(index)];
        assert_eq!(after.blocker, None, "let go");
        assert_eq!(after.avoid.blocker, shape, "its footprint avoided");
    }

    /// A one-tile ship as the blocker (`ListUnitFootprintTiles_0063305a`'s second branch): its
    /// facing scaled by its sphere, from half ahead to half behind, as a line of tiles with its
    /// ends; turned a quarter, the line lies along x; and its words read back.
    #[test]
    fn a_ship_blocker_is_avoided_along_its_turned_line() {
        let mut fixture = Fixture::sized(20);
        let ship = crate::classes::Class {
            unit_class: 4,
            tile_size: 1,
            inner_collision_sphere: 2.0,
            ..fixture.classes[1]
        };
        fixture.classes.push(ship);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(3);
        let walker = world.spawn(0, 1, 15.5, 20.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let hull = world.spawn(1, class, 20.5, 20.5, None).unwrap();
        world.unit_mut(index).blocker = Some(hull);
        let unit = world.units()[crate::map::index(index)];
        let shape = world.blocker_shape(&unit);
        assert_eq!(shape, Shape::Line { from: (20, 21), to: (20, 19) }, "along its facing");
        let avoid = Avoid { blocker: shape, ..Avoid::default() };
        let mut out = [(0, 0); AVOID_TILES_MAX];
        let count = avoid.tiles(40, &mut out);
        assert_eq!(out[..count], [(20, 19), (20, 20), (20, 21)], "with its ends");
        assert_eq!(Avoid::from_words(avoid.words()), Some(avoid), "saved");
        let ship = world.index_of(hull).unwrap();
        world.unit_mut(ship).yaw = core::f32::consts::FRAC_PI_2;
        let shape = world.blocker_shape(&unit);
        assert_eq!(shape, Shape::Line { from: (19, 20), to: (21, 20) }, "turned toward −x");
        // Sunk and deleted since (seed 50001, tick 11,490), its tiles are avoided all the same;
        // aboard a transport it stands off the map.
        let gone = world.unit_mut(ship);
        (gone.alive, gone.deleted, gone.hit_points) = (false, true, 0);
        assert_eq!(world.blocker_shape(&unit), shape, "where it lay");
        let aboard = world.unit_mut(ship);
        (aboard.alive, aboard.deleted, aboard.held) = (true, false, true);
        assert_eq!(world.blocker_shape(&unit), Shape::None, "on no tile");
    }

    /// A blocker whose inner sphere is under 2 is avoided at the one tile it keeps (`+0x1c`,
    /// 006225e7, 00622f0f): a building's low corner, not the tile under its middle.
    #[test]
    fn a_small_blocker_is_avoided_at_its_low_corner() {
        let mut fixture = Fixture::sized(20);
        let hut = crate::classes::Class { inner_collision_sphere: 1.5, ..fixture.classes[4] };
        fixture.classes.push(hut);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(3);
        let walker = world.spawn(0, 1, 15.5, 20.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let hut = world.spawn(1, class, 20.5, 20.5, None).unwrap();
        world.unit_mut(index).blocker = Some(hut);
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(world.blocker_shape(&unit), Shape::Tile((19, 19)));
    }

    /// The static collisions' blocker (`SetWaypointBlocker` from 0054e275 and 00550300): the
    /// first object on the tile that refuses the unit; with none refusing, the tile's last
    /// object; on a tile listing nothing, none.
    #[test]
    fn a_static_collision_names_the_object_that_refused() {
        let mut fixture = Fixture::sized(20);
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(3);
        let walker = world.spawn(0, 1, 19.5, 20.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let hall = world.spawn(1, 4, 22.5, 20.5, None).unwrap();
        let other = world.spawn(1, 1, 30.5, 20.5, None).unwrap();
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(world.static_blocker(&unit, (22, 20)), Some(hall), "the hall refuses");
        assert_eq!(world.static_blocker(&unit, (30, 20)), Some(other), "the last one looked at");
        assert_eq!(world.static_blocker(&unit, (5, 5)), None, "nothing listed");
    }

    /// A patrol's PathPoint is on its tile's list (0054e275 walks it like any object; NeoEE,
    /// fleet game 511, tick 10,259): with no unit refusing, the oldest of the tile is named, a
    /// unit that stood there before the point, or the point before one that came since; a unit
    /// that refuses is named whatever the point's age. The point named is avoided at its tile.
    #[test]
    fn a_patrol_point_can_be_the_last_object_looked_at() {
        let mut fixture = Fixture::sized(20);
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(3);
        let walker = world.spawn(0, 1, 19.5, 20.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let first = world.spawn(1, 1, 30.5, 20.5, None).unwrap();
        let group = world.new_patrol_group(1).expect("a free slot");
        for tile in [(30, 20), (26, 20), (22, 20)] {
            assert!(world.put_patrol_point((1, group), tile, None), "the group takes it");
        }
        let ids = [0, 1].map(|at| world.patrols.points(group)[at].id);
        world.spawn(1, 1, 26.5, 20.5, None).unwrap();
        let hall = world.spawn(1, 4, 22.5, 20.5, None).unwrap();
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(world.static_blocker(&unit, (30, 20)), Some(first), "it stood there first");
        assert_eq!(world.static_blocker(&unit, (26, 20)), Some(ids[1]), "the point did");
        assert_eq!(world.land_blocker(&unit, (26, 20)), Some(ids[1]), "for a land unit too");
        assert_eq!(world.static_blocker(&unit, (22, 20)), Some(hall), "the hall refuses");
        world.unit_mut(index).blocker = Some(ids[1]);
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(world.blocker_shape(&unit), Shape::Tile((26, 20)), "its tile");
    }

    /// Whoever comes onto a tile goes to its list's head (00616f9d), so of a unit and an arrow on
    /// one tile the walk that no object stops (0054e275) ends at the one that came first: the
    /// arrow when the unit walks under it after, the unit when the arrow flies over it after. An
    /// arrow that keeps its tile keeps its place, one that comes back is the newest.
    #[test]
    fn the_first_to_come_onto_a_tile_is_the_last_looked_at() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let walker = world.spawn(0, 1, 19.5, 20.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let arrow = put_arrow(&mut world, (30, 20));
        let second = world.spawn(1, 1, 30.5, 20.5, None).unwrap();
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(world.land_blocker(&unit, (30, 20)), Some(arrow), "it was there first");
        let place = world.shots[0].list_place;
        world.projectile_moved(place, (30, 20));
        assert_eq!(world.land_blocker(&unit, (30, 20)), Some(arrow), "it has not left");
        world.projectile_moved(place, (30, 21));
        world.projectile_moved(place, (30, 20));
        assert_eq!(world.land_blocker(&unit, (30, 20)), Some(second), "the arrow came back");
    }

    /// An arrow that a unit's waypoint was given up to, struck and deleted before the unit's
    /// repath: the unit's reference keeps the object (005eff37) with the tile it stood on, which
    /// the repath avoids (00622e49).
    #[test]
    fn an_arrow_deleted_before_the_repath_is_avoided_where_it_struck() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(3);
        let walker = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let arrow = put_arrow(&mut world, (21, 21));
        world.name_blocker(index, Some(arrow));
        let shape =
            |world: &World<'_>| world.blocker_shape(&world.units()[crate::map::index(index)]);
        assert_eq!(shape(&world), Shape::Tile((21, 21)), "in flight");
        let mut struck = world.shots[0];
        struck.activation = 0;
        world.shot_leaves(&struck);
        world.shot_count = 0;
        assert_eq!(shape(&world), Shape::Tile((21, 21)), "struck, until the deletions");
        world.projectiles_leave_tiles();
        assert!(world.projectile_listed(arrow).is_none(), "deleted");
        assert_eq!(shape(&world), Shape::Tile((21, 21)), "the unit's reference keeps it");
        world.name_blocker(index, None);
        assert_eq!(shape(&world), Shape::None, "let go");
    }

    /// A unit whose waypoint was given up to a wall that an upgrade then replaces goes on
    /// avoiding the tile it stood on in the ticks after, however often it is replaced: the
    /// reference keeps the old object (005eff37), which 00622e49 asks for its tile. A wide
    /// building is avoided as the one in its place stands.
    #[test]
    fn a_blocker_an_upgrade_replaced_is_still_avoided() {
        for (sphere, twice) in [(0.5, false), (0.5, true), (3.0, false), (3.0, true)] {
            let mut fixture = Fixture::sized(20);
            fixture.classes[4].inner_collision_sphere = sphere;
            let mut world = fixture.world(3);
            let walker = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
            let wall = world.spawn(1, 4, 23.5, 21.5, None).unwrap();
            let [index, at] = [walker, wall].map(|id| world.index_of(id).unwrap());
            world.name_blocker(index, Some(wall));
            let shape =
                |world: &World<'_>| world.blocker_shape(&world.units()[crate::map::index(index)]);
            let before = shape(&world);
            assert_eq!(matches!(before, Shape::Tile(_)), sphere < WIDE_BLOCKER, "its tile");
            world.added.ticking = true;
            for _ in 0..=u32::from(twice) {
                let old = world.units()[crate::map::index(at)];
                world.rebuild_as_new(at, 1, 4);
                world.queue_replaced(&old, at, true);
            }
            assert_eq!(shape(&world), before, "in the tick");
            world.apply_unit_swaps();
            world.add_pending_units();
            world.added.ticking = false;
            assert!(world.unit(wall).is_none(), "the old id names nobody");
            assert_eq!(shape(&world), before, "and after it");
            assert!(world.units()[crate::map::index(index)].blocker.is_some(), "still held");
        }
    }

    /// When an arrow came onto its tile, and where one a waypoint was given up to was deleted,
    /// survive a save. A save of the build before (version 343 and older) ends before them and
    /// loads: the arrow is then the newest of its tile, as that build took it. Its shots have no
    /// word of a gone launcher's high mode either (version 346).
    #[test]
    fn a_save_keeps_the_projectiles_stamps_and_one_without_them_loads() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(3);
        let walker = world.spawn(0, 1, 19.5, 20.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let gone = put_arrow(&mut world, (21, 21));
        world.name_blocker(index, Some(gone));
        let mut struck = world.shots[0];
        struck.activation = 0;
        world.shot_leaves(&struck);
        world.projectile_gone(gone, struck.list_place);
        world.shot_count = 0;
        world.projectiles_leave_tiles();
        world.delete_gone_projectiles();
        let arrow = put_arrow(&mut world, (30, 20));
        let second = world.spawn(1, 1, 30.5, 20.5, None).unwrap();
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        // The count and the arrow's stamp, the count of tiles kept, and the walker's slot and
        // tile; and before them the empty parts that stand there only for their sake: the air
        // totals, the bodies' count and the saved groups'. The build before wrote none of it.
        let added = 4 + 4 + 4 + 8 + 4 * crate::traffic_load::LOADED_WORDS + 4 + 2;
        assert_eq!(bytes[length - 4..length], [21, 0, 21, 0], "the tile ends it");
        // Where the arrow's record says its launcher was in high mode, which version 346 added.
        world.shots[0].source.gone_high = true;
        let mut other_way = std::vec![0u8; 1 << 22];
        let same_length = crate::save::save(&world, &mut other_way).unwrap() as usize;
        assert_eq!(same_length, length, "a byte either way");
        let high_at = (0..length).find(|at| bytes[*at] != other_way[*at]).expect("the byte");
        assert_eq!((bytes[high_at], other_way[high_at]), (0, 1), "a flag");
        for (version, last) in [(crate::save::VERSION, arrow), (343, second), (342, second)] {
            let end = if version < 344 { length - added } else { length };
            bytes[4..8].copy_from_slice(&version.to_le_bytes());
            let mut other = Fixture::sized(32);
            let mut loaded = other.world(1);
            let mut saved = bytes[..end].to_vec();
            if version < 346 {
                saved.remove(high_at);
            }
            crate::save::load(&mut loaded, &saved)
                .unwrap_or_else(|error| panic!("{version}: {error:?}"));
            let unit = loaded.units()[crate::map::index(index)];
            assert_eq!(loaded.land_blocker(&unit, (30, 20)), Some(last), "{version}");
            let tile = (version >= 344).then_some((21, 21));
            assert_eq!((unit.blocker, unit.blocker_tile), (Some(gone), tile), "{version}");
        }
    }

    /// An arrow of player 1's in flight over `tile`, on the world's list; its id.
    fn put_arrow(world: &mut World<'_>, tile: (u16, u16)) -> u32 {
        let mut shot =
            crate::shots::Shot { projectile: 2, id: world.take_id(1), ..Default::default() };
        world.joined = world.joined.max(1);
        world.activations = world.activations.max(world.joined);
        (shot.source.owner, shot.activation) = (1, world.joined);
        (shot.source.x, shot.source.y) = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
        shot.list_place = world.list_projectile((i32::from(tile.0), i32::from(tile.1)), None);
        assert!(shot.list_place != 0, "a free place");
        (world.shots[0], world.shot_count) = (shot, 1);
        shot.id
    }

    /// Seeded avoided sets of every blocker shape, with or without corners, a next waypoint and
    /// a line: the words give the set back exactly and a word that names no set is refused; the
    /// tiles are sorted, each once and on the map; every corner and the next waypoint
    /// (but the goal's tile) and a tile blocker on the map are among them; a footprint inside
    /// the map lists exactly its rectangle; and the line never lists the goal or its two ends.
    #[test]
    fn seeded_avoided_sets_round_trip_and_list_their_tiles() {
        let mut rng = crate::seeded::Seeded::new(1400);
        let tile = |rng: &mut crate::seeded::Seeded| (rng.below(30) as u16, rng.below(30) as u16);
        // Up to five tiles off the map.
        let any =
            |rng: &mut crate::seeded::Seeded| (rng.below(40) as i32 - 5, rng.below(40) as i32 - 5);
        for case in 0..300 {
            let blocker = match rng.below(4) {
                0 => Shape::None,
                1 => Shape::Tile(tile(&mut rng)),
                2 => Shape::Disk {
                    centre: (rng.float(0.0, 30.0), rng.float(0.0, 30.0)),
                    radius: rng.float(0.5, 3.0),
                },
                _ => {
                    let (a, b) = (tile(&mut rng), tile(&mut rng));
                    Shape::Footprint {
                        low: (a.0.min(b.0), a.1.min(b.1)),
                        high: (
                            a.0.max(b.0).min(a.0.min(b.0) + 4),
                            a.1.max(b.1).min(a.1.min(b.1) + 4),
                        ),
                    }
                }
            };
            let avoid = Avoid {
                blocker,
                corners: (rng.below(2) == 0).then(|| [any(&mut rng), any(&mut rng)]),
                next: (rng.below(2) == 0).then(|| tile(&mut rng)),
                line: (rng.below(2) == 0).then(|| (tile(&mut rng), any(&mut rng))),
                goal: tile(&mut rng),
            };
            assert_eq!(Avoid::from_words(avoid.words()), Some(avoid), "case {case}");
            let mut out = [(0, 0); AVOID_TILES_MAX];
            let side = 16 + rng.below(20);
            let count = avoid.tiles(side, &mut out);
            let listed = &out[..count];
            assert!(listed.windows(2).all(|w| w[0] < w[1]), "case {case}: sorted, once");
            assert!(listed.iter().all(|t| u32::from(t.0) < side && u32::from(t.1) < side));
            let on = |t: &(u16, u16)| u32::from(t.0) < side && u32::from(t.1) < side;
            let narrow =
                |t: &(i32, i32)| Some((u16::try_from(t.0).ok()?, u16::try_from(t.1).ok()?));
            let corners = avoid.corners.iter().flatten().filter_map(narrow);
            for kept in corners.chain(avoid.next).filter(on) {
                let reached = kept == avoid.goal;
                assert!(reached || listed.contains(&kept), "case {case}: {kept:?}");
            }
            if let Shape::Tile(at) = blocker {
                assert_eq!(listed.contains(&at), on(&at), "case {case}");
            }
            if let Shape::Footprint { low, high } = blocker {
                let all_in = on(&high);
                let want = (low.0..=high.0)
                    .flat_map(|x| (low.1..=high.1).map(move |y| (x, y)))
                    .filter(on)
                    .collect::<Vec<_>>();
                assert!(want.iter().all(|t| listed.contains(t)), "case {case}: footprint");
                assert!(!all_in || count >= want.len());
            }
            if avoid.corners.is_none() && avoid.next.is_none() && blocker == Shape::None {
                if let Some((from, to)) = avoid.line {
                    for end in [Some(from), narrow(&to)].into_iter().flatten() {
                        assert!(!listed.contains(&end), "case {case}: an end of the line");
                    }
                    assert!(!listed.contains(&avoid.goal), "case {case}: the goal");
                }
            }
        }
        let mut bad = Avoid::default().words();
        bad[0] = 5;
        assert_eq!(Avoid::from_words(bad), None, "no sixth shape");
        let mut bad = Avoid::default().words();
        bad[4] = 2;
        assert_eq!(Avoid::from_words(bad), None, "a presence word is 0 or 1");
        let mut bad = Avoid { blocker: Shape::Tile((1, 1)), ..Avoid::default() }.words();
        bad[0] = 2;
        bad[1] = f32::NAN.to_bits();
        assert_eq!(Avoid::from_words(bad), None, "a disk of numbers");
    }
}

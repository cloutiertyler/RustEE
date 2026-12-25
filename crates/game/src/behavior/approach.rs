//! Approach points (`notes/citizens.md` 6.5): the point a citizen walks to beside the resource,
//! drop site or building it works, instead of the target's own tile.
//!
//! Two pickers, each read from the code:
//!
//! - **The free tile** (`FindApproachPoint_005ff7ef`): the side tiles of the ring round a
//!   footprint (a Farm the citizen gathers: the Farm's own tiles), less those off the map, with
//!   a blocking object listed on them (`TileHasBlockingUnit_005ffd43`) or of the cliff class;
//!   for a citizen whose goal is not a gather goal, when the target stands in water or no side
//!   tile is left, the ring's corners instead. The nearest to the citizen's tile wins, by
//!   integer squared distance, the first on ties; its centre is the point, or the footprint's
//!   corner when none is left. `HasFreeApproachPoint_005ffe43` (ResourceAccessible, the
//!   resource search) asks whether that point floors off the target's own tile.
//! - **The standing point** (`FindResourceApproachPoint_0063286b` for a resource that does not
//!   move, `FindSiteApproachPoint_00632a11` for a drop site or a building): the ring round the
//!   target with every corner (class slot 17), sorted by the squared distance from the unit to
//!   each tile's corner with the library's `std::sort` (`SortByDistance_00639427`), the target's
//!   own tile put first when the citizen may share it (`FUN_0062c344`); for a resource, the
//!   tiles in the citizen's region moved first (a stable sort, `FUN_00629086`) and those of
//!   another land group dropped. The first tile the unit may stand on, in an area that touches
//!   the target (`FindAdjacentLandArea_00620b3a`), with room at one of the points its offset
//!   table gives (`FUN_0062a886`, `FUN_0062bfca`) and no wall in the way from it to the
//!   target's corner tile (`IsLineOfFireClearToLocation_00637d65`, walls only), wins: that
//!   point is the destination.
//!
//! Simplifications, each named here: the region of a tile is its path sub-sector's area, kind
//! and key (`crate::subsectors`; the original's path area is the connected set of them); a
//! unit's group claims
//! (`EEActiveGroup`, `FUN_005df185`) are not kept, so no point is refused for them; a tree is
//! a class of resource type 3 (the original's class flag `+0x619`). An Airport's ring is the
//! longer one round its runway (`EEUCBuilding::GetSurroundingTiles` 00601041,
//! `World::surrounding_tiles`).

use super::places::RING_TILES_MAX;
use super::ranged::Asker;
use super::{Mode, Target};
use crate::scalar::X87;
use crate::units::{FARM, Unit};
use crate::world::World;

/// The most tiles a candidate list holds: a ring round the widest footprint.
const TILES_MAX: usize = RING_TILES_MAX;
/// Half a tile (`DAT_00824ad0`): a tile's centre, and the half radii of the room test.
const HALF: f32 = 0.5;
/// A unit at least this wide never shares a tile with a standing point (`DAT_00827584`).
const WIDE: f32 = 1.5;
/// The room test's allowance per unit of the mover's radius (`DAT_00833adc`, 0.1 as `f32`).
const ALLOWANCE: f32 = 0.1;
/// A target narrower than this lets the citizen try its own tile (`DAT_008257cc`).
const NARROW: f32 = 0.6;
/// The Granary and the Improved Granary (objects 52, 698): a farmer stands on the farm tile
/// nearest the one it delivers to.
const GRANARIES: [u16; 2] = crate::units::GRANARIES;
/// Objects that never block a free tile (`TileHasBlockingUnit_005ffd43`): the Farm and 0xdf.
const NEVER_BLOCKING: [u16; 2] = [FARM, 0xdf];
/// The object that refuses a standing point on its tile (0xf0, the Airport's piece).
const AIRPORT_PIECE: u16 = 0xf0;
/// Fishing boats' unit class, which keep tiles of any land group.
const FISHING_BOAT: i32 = crate::units::FISHING_BOAT_CLASS;

const _: () = assert!(TILES_MAX >= 16 * 16, "a Farm's footprint fits");
const _: () = assert!(HALF == 0.5 && WIDE == 1.5 && NARROW > HALF);

/// A list of tiles in the original's order.
pub(crate) struct Tiles {
    tiles: [(i32, i32); TILES_MAX],
    count: usize,
}

impl Tiles {
    pub(crate) fn new() -> Tiles {
        let tiles = Tiles { tiles: [(0, 0); TILES_MAX], count: 0 };
        assert!(tiles.tiles().is_empty());
        assert_eq!(tiles.count, 0);
        tiles
    }

    pub(crate) fn tiles(&self) -> &[(i32, i32)] {
        assert!(self.count <= TILES_MAX);
        &self.tiles[..self.count]
    }

    pub(super) fn push(&mut self, tile: (i32, i32)) {
        assert!(self.count < TILES_MAX, "a list that fits");
        self.tiles[self.count] = tile;
        self.count += 1;
    }

    /// Keeps the tiles `keep` accepts, in order (each erase closes the gap, as the vector's).
    pub(super) fn retain(&mut self, mut keep: impl FnMut((i32, i32)) -> bool) {
        let before = self.count;
        let mut kept = 0;
        for at in 0..self.count {
            let tile = self.tiles[at];
            if keep(tile) {
                self.tiles[kept] = tile;
                kept += 1;
            }
        }
        self.count = kept;
        assert!(self.count <= before);
    }
}

/// Where the standing points of one tile start, how they step, and how many there are
/// (`FUN_0062a886`, with its flag clear as `FUN_0062bfca` passes it).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Offsets {
    start: (f32, f32),
    step: (f32, f32),
    count: i32,
}

/// The parts of an offset row: half the radius (`A`), one less it (`B`), the radius, zero.
#[derive(Clone, Copy)]
enum Part {
    A,
    B,
    R,
    MinusR,
    Zero,
}

/// How many points a row gives: `floor(1 / r)`, one, `floor(1 / r)` unless the footprint's
/// size is the given value (then one), or the default's square.
#[derive(Clone, Copy)]
enum Count {
    Floor,
    One,
    FloorUnless(i32),
    Square,
}

/// The rows of `FUN_0062a886` by the tile's place `(dx, dy)` from the footprint's corner: start
/// x and y, step x and y, count. `None` is the default row.
fn offset_row(dx: i32, dy: i32) -> Option<(Part, Part, Part, Part, Count)> {
    use Count::{Floor, FloorUnless, One};
    use Part::{A, B, MinusR, R, Zero};
    let below = (A, B, R, Zero, Floor);
    let up = (A, A, Zero, R, Floor);
    let corner = (A, A, Zero, A, One);
    let above = (B, A, MinusR, Zero, Floor);
    let row = match (dx, dy) {
        (0, -3..=-1) | (1 | 2, -3..=-2) | (3, -3) | (-2, -3) | (-1, -4..=-2) => below,
        (0, 0) => (A, A, Zero, R, Count::Square),
        (0, 1..=4) | (1, 2..=4) | (2, 3..=4) | (3, 4) | (-2, 4) => above,
        (1..=4, -1) => (A, B, R, Zero, FloorUnless(dx)),
        (1, 0) | (2, 0..=1) | (3, 0..=2) | (4, -2) | (4, 0..=3) => up,
        (1, 1) | (2, 2) | (3, 3) | (4, 4) => corner,
        (3, -2) | (4, -3) => (A, B, Zero, MinusR, One),
        (-3, -3) | (-2, -2) | (-1, -1) => (B, B, Zero, Zero, One),
        (-3, -2..=3) | (-2, -1..=2) | (-1, 0) => (B, B, Zero, MinusR, Floor),
        (-3, 4) | (-2, 3) => (B, A, Zero, R, One),
        (-1, 1..=4) => (B, A, Zero, MinusR, FloorUnless(dy)),
        _ => return None,
    };
    Some(row)
}

/// `FUN_0062a886` for a mover of radius `radius` (at most 1) on the tile `(dx, dy)` from the
/// corner of a footprint `size` tiles square. With `squared` (its flag, which the free-spot
/// search passes when it measures a tile from itself), every row but the default and the
/// footprint-size exceptions gives `floor(1 / r)` squared points instead of a row or one.
#[allow(clippy::cast_possible_truncation, reason = "a small count")]
fn offsets(radius: f32, size: i32, (dx, dy): (i32, i32), squared: bool) -> Offsets {
    assert!(radius > 0.0 && radius <= 1.0, "a radius the caller clamped");
    assert!(size >= 1);
    let half = radius * HALF;
    let part = |p: Part| match p {
        Part::A => half,
        Part::B => 1.0 - half,
        Part::R => radius,
        Part::MinusR => -radius,
        Part::Zero => 0.0,
    };
    // `1 / r` stored to a float and floored (`ROUND`, one less when above).
    let inverse = 1.0 / radius;
    let floored = floor(inverse);
    let Some((sx, sy, tx, ty, count)) = offset_row(dx, dy) else {
        // The default row truncates the unstored quotient (`_ftol`) and squares it.
        let truncated = X87::load_double(1.0 / f64::from(radius)).truncate();
        return Offsets { start: (half, half), step: (0.0, radius), count: truncated * truncated };
    };
    let count = match count {
        Count::Floor | Count::One if squared => floored * floored,
        Count::Floor => floored,
        Count::One => 1,
        Count::FloorUnless(value) if size == value => 1,
        Count::FloorUnless(_) if squared => floored * floored,
        Count::FloorUnless(_) => floored,
        Count::Square => floored * floored,
    };
    assert!(count >= 1, "a radius of at most one gives a point");
    Offsets { start: (part(sx), part(sy)), step: (part(tx), part(ty)), count }
}

/// The floor of `value` as the original takes it (`ROUND`, then one less when above).
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "map scale")]
pub(super) fn floor(value: f32) -> i32 {
    assert!(value.is_finite() && value.abs() < 1.0e7, "a coordinate");
    let truncated = value as i32;
    let floored = if (truncated as f32) > value { truncated - 1 } else { truncated };
    assert!(floored as f32 <= value);
    floored
}

/// `std::sort` as the game's library has it, on `(key, tile)` pairs by key
/// (`FinalInsertionSort_Stride8_00639427`, the shared `crate::stl_sort`).
pub(crate) fn sort<K: PartialOrd + Copy, T: Copy>(items: &mut [(K, T)]) {
    let less = |a: &(K, T), b: &(K, T)| a.0 < b.0;
    crate::stl_sort::sort(items, &less);
    assert!(items.windows(2).all(|w| !less(&w[1], &w[0])), "sorted");
    assert!(items.len() <= u32::MAX as usize, "a bounded range");
}

impl World<'_> {
    /// Whether an object listed on the tile keeps a free tile from being one
    /// (`TileHasBlockingUnit_005ffd43`): any but a Farm or object 0xdf, of a unit class other
    /// than 0, that is a simple object or not a foundation still to begin.
    fn blocking_object_on(&self, tile: (i32, i32)) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return false };
        let mut listed = crate::lookup::tile_units();
        let count = self.listed_on((x, y), &mut listed);
        let blocks = |unit: &Unit| {
            let class = self.class_of(unit);
            let simple = !crate::units::is_complex(class, unit.class);
            !NEVER_BLOCKING.contains(&unit.class)
                && class.unit_class != 0
                && (simple || !not_begun(unit))
        };
        let blocking =
            listed[..count].iter().any(|&at| blocks(&self.units()[crate::map::index(at)]));
        assert!(count <= listed.len());
        assert!(!blocking || count > 0, "a blocker is listed");
        // It asks no hit points, so one replaced this tick blocks while the list holds it.
        let blocking = blocking || self.replaced_on((x, y)).any(|old| blocks(&old));
        // A projectile is a unit on the tile's list too, in flight or lying spent where it fell,
        // and of a class other than 0: an arrow in the ground takes a gatherer's place (live
        // game q1, tick 11831). The patrols' points kept apart with them are object 0xdf.
        blocking || self.projectiles_on((x, y)) > 0
    }

    /// The free tile beside the `size`-square footprint at `corner` nearest `citizen`
    /// (`FindApproachPoint_005ff7ef`): its centre, or the corner itself when none is free.
    #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
    pub(crate) fn free_tile_point(
        &self,
        citizen: &Unit,
        corner: (i32, i32),
        size: i32,
    ) -> (f32, f32) {
        let mut tiles = Tiles::new();
        let farm = match citizen.goal.target {
            Target::Gather { resource: Some(id), mode: Mode::Resource, .. } => {
                self.unit(id).filter(|r| r.class == FARM).copied()
            }
            _ => None,
        };
        if let Some(farm) = farm {
            let ((x, y), side) = self.footprint(&farm);
            for column in x..x + side {
                for row in y..y + side {
                    tiles.push((column, row));
                }
            }
        } else {
            self.ring_sides(corner, size, &mut tiles);
        }
        let cliff =
            |tile| self.map_tile(tile).is_some_and(|t| t.class == crate::map::TILE_CLASS_CLIFF);
        let water_class = |class: u8| {
            class == crate::map::TILE_CLASS_DEEP_WATER
                || class == crate::map::TILE_CLASS_SHALLOW_WATER
        };
        tiles.retain(|t| self.map_tile(t).is_some() && !self.blocking_object_on(t) && !cliff(t));
        let water = self.map_tile(corner).is_some_and(|t| water_class(t.class));
        let other_goal =
            citizen.goal.is_some() && !matches!(citizen.goal.target, Target::Gather { .. });
        if other_goal && (water || tiles.count == 0) {
            let mut ring = super::places::Ring::new();
            self.ring(corner, size, true, &mut ring);
            tiles.count = 0;
            ring.tiles()[crate::map::index(ring.sides)..].iter().for_each(|t| tiles.push(*t));
            tiles.retain(|t| {
                let found = self.map_tile(t);
                found.is_some()
                    && !self.blocking_object_on(t)
                    && !(water && found.is_some_and(|f| water_class(f.class)))
                    && !cliff(t)
            });
        }
        // A wall site's builder keeps off tiles that already hold that wall's object.
        if let Target::Build { site, .. } = citizen.goal.target {
            if let Some(found) = self.unit_or_replaced(site).filter(|s| self.is_wall(s)) {
                tiles.retain(|t| !self.holds_object(t, found.class));
            }
        }
        let from = citizen.tile();
        let from = (i64::from(from.0), i64::from(from.1));
        let squared = |(x, y): (i32, i32)| {
            let (dx, dy) = (from.0 - i64::from(x), from.1 - i64::from(y));
            dx * dx + dy * dy
        };
        let nearest =
            tiles.tiles().iter().copied().fold(None, |best: Option<(i64, (i32, i32))>, t| {
                let distance = squared(t);
                if best.is_none_or(|(b, _)| distance < b) { Some((distance, t)) } else { best }
            });
        let point = match nearest {
            Some((_, (x, y))) => (x as f32 + HALF, y as f32 + HALF),
            None => (corner.0 as f32, corner.1 as f32),
        };
        assert!(nearest.is_some() || tiles.count == 0);
        assert!(point.0.is_finite() && point.1.is_finite());
        point
    }

    /// Whether the resource has a free tile beside it for `citizen`
    /// (`HasFreeApproachPoint_005ffe43`): the point [`World::free_tile_point`] gives does not
    /// floor to the resource's own corner tile.
    pub(crate) fn approachable(&self, citizen: &Unit, resource: &Unit) -> bool {
        self.resource_approach(citizen, resource).is_some()
    }

    /// The point beside `resource` that `citizen` would gather from
    /// (`FindApproachPoint_005ff7ef` over the resource's footprint), or `None` when it floors to
    /// the resource's own corner tile, which means no tile beside it is free.
    pub(crate) fn resource_approach(&self, citizen: &Unit, resource: &Unit) -> Option<(f32, f32)> {
        let (corner, size) = self.footprint(resource);
        let point = self.free_tile_point(citizen, corner, size);
        let free = floor(point.0) != corner.0 || floor(point.1) != corner.1;
        assert!(size >= 1);
        assert!(!free || point.0 != corner.0 as f32 || point.1 != corner.1 as f32);
        free.then_some(point)
    }

    /// The side tiles of the ring round a footprint (`EEGetSquareRing` 00630b90).
    fn ring_sides(&self, corner: (i32, i32), size: i32, tiles: &mut Tiles) {
        let mut ring = super::places::Ring::new();
        self.ring(corner, size, false, &mut ring);
        tiles.count = 0;
        ring.tiles()[..crate::map::index(ring.sides)].iter().for_each(|t| tiles.push(*t));
        assert_eq!(tiles.count, crate::map::index(ring.sides));
        assert!(tiles.count == 4 * usize::try_from(size).expect("positive"));
    }

    /// Whether a unit's class is a wall (`class+0x612`, unit set 9).
    fn is_wall(&self, unit: &Unit) -> bool {
        let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class);
        assert!(usize::from(unit.class) < self.rules.classes.len(), "a class");
        assert!(!wall || self.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class));
        wall
    }

    /// Whether a unit of object `class` is listed on the tile.
    fn holds_object(&self, tile: (i32, i32), class: u16) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return false };
        let mut listed = crate::lookup::tile_units();
        let count = self.listed_on((x, y), &mut listed);
        let holds =
            listed[..count].iter().any(|&at| self.units()[crate::map::index(at)].class == class);
        assert!(count <= listed.len());
        assert!(!holds || count > 0);
        holds
    }
}

/// Whether a building's foundation is still to begin (unit slot 22, byte `+0x345`): cleared
/// once, as the first build step begins it, and never set again, so a begun site beaten back to
/// its last hit point still stands in the way.
fn not_begun(unit: &Unit) -> bool {
    crate::sight::waiting_to_begin(unit)
}

/// The eight tiles round one.
const RING: [(i32, i32); 8] =
    [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];

/// The unit classes whose class flag `+0x5d4` has bit 2 (0061ccec..0061cd84): they compare
/// tiles by their path area's `+0x84` group, every other class by `+0x86`.
pub(crate) const BIT_TWO_CLASSES: [i32; 8] = [4, 8, 10, 14, 18, 21, 22, 27];

impl World<'_> {
    /// The region of a tile (`EEAIContinentManager::GetRegionAtPoint_00425f16`, compared by its
    /// `+0x7a`): the id of its path area (`crate::path_areas`), `None` where none lies.
    pub(crate) fn region_at(&self, (x, y): (i32, i32)) -> Option<u16> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        if x >= self.map().side() || y >= self.map().side() {
            return None;
        }
        let id = self.path_area_at((x, y));
        let region = (id != 0).then_some(id);
        assert!(region.is_none_or(|r| self.path_areas.get(r).is_some()), "a live path area");
        assert!(x < self.map().side());
        region
    }

    /// The region an object on `tile` stands in (`EEComputerPlayer::GetObjectRegion` 00430ed6):
    /// the region most of the eight tiles round it (`ListSquareRingTiles_00633338`, radius 1)
    /// lie in, the lowest id among equals (its map is walked from the first key, a later one
    /// taking over only by more); 0 when none lies in one, where the original reads its map's
    /// header **[port]**.
    pub(crate) fn object_region(&self, tile: (u32, u32)) -> u16 {
        let side = self.map().side();
        assert!(tile.0 < side && tile.1 < side, "an object on the map");
        let mut ring = [0u16; 8];
        for (slot, (dx, dy)) in ring.iter_mut().zip(RING) {
            let at = (tile.0.checked_add_signed(dx), tile.1.checked_add_signed(dy));
            if let (Some(x), Some(y)) = at {
                *slot = self.path_area_at((x, y));
            }
        }
        let held = |id: u16| ring.iter().filter(|r| **r == id).count();
        let most = ring.iter().filter(|r| **r != 0);
        let region = most.copied().max_by_key(|r| (held(*r), core::cmp::Reverse(*r))).unwrap_or(0);
        assert!(region == 0 || self.path_areas.get(region).is_some(), "a live path area");
        assert!(region != 0 || ring.iter().all(|r| *r == 0), "one when there is one");
        region
    }

    /// The land or water group of a tile's path area (`GetAreaBodyId_00425f9f`): `+0x84` for a
    /// class with bit 2, else `+0x86`; 0 where no path area lies.
    pub(crate) fn body_at(&self, (x, y): (i32, i32), bit_two: bool) -> u16 {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return 0 };
        if x >= self.map().side() || y >= self.map().side() {
            return 0;
        }
        let groups = self.path_area_groups((x, y));
        let body = if bit_two { groups.0 } else { groups.1 };
        assert!(self.path_area_at((x, y)) != 0 || body == 0, "no path area, no group");
        assert!(x < self.map().side());
        body
    }

    /// The continent area of a tile (`GetAreaRecordAtTile_0041c537`), 0 where none.
    pub(crate) fn record_at(&self, tile: (i32, i32)) -> u16 {
        let area = self.map_tile(tile).map_or(0, |t| t.area);
        assert!(area <= self.continents.count(), "a labelled area");
        assert!(area == 0 || self.map_tile(tile).is_some());
        area
    }

    /// `FindAdjacentLandArea_00620b3a`: walking the ring round `target` (class slot 17, every
    /// corner, `World::surrounding_tiles`) from its
    /// end, the first tile of a land area, not a cliff, in `mover`'s own area (any, when the
    /// mover stands in none); the area of the last tile looked at.
    fn adjacent_land_area(&self, target: &Unit, mover: &Unit) -> u16 {
        let own = self.record_at(int_tile(mover.tile()));
        let mut ring = super::places::Ring::new();
        self.surrounding_tiles(target, &mut ring);
        let mut area = 0;
        for &tile in ring.tiles().iter().rev() {
            area = self.record_at(tile);
            let land =
                self.continents.area(area).is_some_and(|a| a.kind == crate::continents::LAND);
            let cliff = self.map_tile(tile).is_none_or(|t| t.class == crate::map::TILE_CLASS_CLIFF);
            if area != 0 && land && !cliff && (own == 0 || area == own) {
                break;
            }
        }
        assert!(ring.sides <= ring.count, "a ring, its sides first");
        assert!(area == 0 || self.continents.area(area).is_some());
        area
    }

    /// The tiles a unit may stand on round `target`, in order (`FUN_0062c344`): the ring with
    /// every corner (class slot 17), sorted by the squared distance from the unit's position to
    /// each tile's corner (`LessByDistance_0060a845`, stored to `f32`), and the target's own tile
    /// in front when the unit may share it: a target that is not a path obstacle or narrower
    /// than 0.6, not a tree and not a Farm.
    fn standing_tiles(&self, mover: &Unit, target: &Unit, tiles: &mut Tiles) {
        self.standing_tiles_by(mover, target, true, tiles);
    }

    /// [`World::standing_tiles`], the ring the class's slot 17 (`by_class`, an Airport's round
    /// its runway) or always `EEUnitClass::GetSurroundingTiles` (00620a1c), as `FUN_0062c344`
    /// picks by its fifth argument.
    #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
    fn standing_tiles_by(&self, mover: &Unit, target: &Unit, by_class: bool, tiles: &mut Tiles) {
        let (corner, size) = self.footprint(target);
        let mut ring = super::places::Ring::new();
        if by_class {
            self.surrounding_tiles(target, &mut ring);
        } else {
            self.ring(corner, size, false, &mut ring);
        }
        let mut keyed = [(0.0f32, (0i32, 0i32)); TILES_MAX];
        let count = crate::map::index(ring.count);
        for (slot, &tile) in keyed.iter_mut().zip(ring.tiles()) {
            let dy = X87::load(mover.y) - X87::load(tile.1 as f32);
            let dx = X87::load(mover.x) - X87::load(tile.0 as f32);
            *slot = ((dy * dy + dx * dx).store(), tile);
        }
        sort(&mut keyed[..count]);
        let class = self.class_of(target);
        let shares = (!class.path_obstacle || class.inner_collision_sphere < NARROW)
            && class.resource_type != 3
            && target.class != FARM;
        tiles.count = 0;
        if shares {
            tiles.push(corner);
        }
        keyed[..count].iter().for_each(|(_, tile)| tiles.push(*tile));
        assert_eq!(tiles.count, count + usize::from(shares));
        assert!(count >= 8, "a ring round a footprint");
    }

    /// The first point `mover` may stand at on the listed tiles round `target`
    /// (`HasUsableApproachTile_0062c697`, its fourth argument 0 at every call): a tile it may
    /// stand on, in an area that touches the target, with room at one of its points, and no
    /// wall in the way from it to the target's corner tile
    /// (`IsLineOfFireClearToLocation_00637d65`, `World::wall_between`).
    ///
    /// `last` is the caller's point ([`Buffer`]): it is left the last point the room test wrote
    /// ([`World::room_on_into`]), or as it came when no tile reached the test.
    pub(super) fn first_standing_point_into(
        &self,
        mover: &Unit,
        target: &Unit,
        tiles: &Tiles,
        last: &mut Buffer,
    ) -> Option<(f32, f32)> {
        let target_class = self.class_of(target);
        let complex = crate::units::is_complex(target_class, target.class);
        let adjacent = if complex { self.adjacent_land_area(target, mover) } else { 0 };
        let bit_two = BIT_TWO_CLASSES.contains(&self.class_of(mover).unit_class);
        let (corner, size) = self.footprint(target);
        for &tile in tiles.tiles() {
            let on = u32::try_from(tile.0).ok().zip(u32::try_from(tile.1).ok());
            let stands = on.is_some_and(|t| self.may_stand(mover, t));
            let area = self.record_at(tile);
            let touches = area == 0
                || adjacent == 0
                || adjacent == area
                || (bit_two && self.continents.adjacent(adjacent, area));
            if !stands || !touches {
                continue;
            }
            if let Some(point) = self.room_on_into(mover, (corner, size), tile, false, last) {
                // Its far edges count: a sum just under 1 is kept and stores as 1.
                assert!((0..=1).contains(&(floor(point.0) - tile.0)), "on the tile's columns");
                assert!((0..=1).contains(&(floor(point.1) - tile.1)), "on the tile's rows");
                if !self.wall_between(tile, corner) {
                    return Some(point);
                }
            }
        }
        assert!(tiles.count <= TILES_MAX);
        None
    }

    /// A point on `tile` with room for `mover` (`FUN_0062bfca`): its points from the offset
    /// table of the tile's place from `corner` (with `squared`, its flag), in turn, until one
    /// clears every object listed on the tile.
    pub(crate) fn room_on(
        &self,
        mover: &Unit,
        footprint: ((i32, i32), i32),
        tile: (i32, i32),
        squared: bool,
    ) -> Option<(f32, f32)> {
        let mut last = (0.0, 0.0, 0.0);
        let point = self.room_on_into(mover, footprint, tile, squared, &mut last);
        assert!(point.is_none_or(|p| p == (last.0, last.1)), "the point found is the last written");
        point
    }

    /// [`World::room_on`], writing each point it tries into `last` as `FUN_0062bfca` writes
    /// its caller's point (`param_9`) before testing it: when no point has room, `last` holds
    /// the last one tried, which `EEUGGather::GetDestination` (0060f76d) keeps.
    #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
    pub(crate) fn room_on_into(
        &self,
        mover: &Unit,
        (corner, size): ((i32, i32), i32),
        tile: (i32, i32),
        squared: bool,
        last: &mut Buffer,
    ) -> Option<(f32, f32)> {
        let radius = self.class_of(mover).inner_collision_sphere;
        let clamped = if radius > 1.0 { 1.0 } else { radius };
        if clamped <= 0.0 {
            return None;
        }
        let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return None };
        let mut listed = crate::lookup::tile_units();
        let count = self.listed_on((x, y), &mut listed);
        let table = offsets(clamped, size, (tile.0 - corner.0, tile.1 - corner.1), squared);
        let (mut offset_x, mut offset_y) = table.start;
        for _ in 0..table.count {
            let point = (tile.0 as f32 + offset_x, tile.1 as f32 + offset_y);
            (last.0, last.1) = point;
            // Once every object leaves room, a point a member of the mover's group claims is
            // refused (`FUN_005df185`, `crate::group_claims`), at the height the caller's
            // buffer came with, which this never writes.
            if listed[..count].iter().all(|&at| self.leaves_room(mover, radius, at, point))
                && !self.claimed(mover, *last)
            {
                return Some(point);
            }
            (offset_x, offset_y) = next_offset((offset_x, offset_y), table);
        }
        assert!(count <= listed.len());
        assert!(table.count >= 1);
        None
    }

    /// Whether the object at slot `at`, listed on the tile, leaves room for `mover` (of radius
    /// `radius`) at `point` (`FUN_0062bfca`'s inner test).
    fn leaves_room(&self, mover: &Unit, radius: f32, at: u32, point: (f32, f32)) -> bool {
        let other = &self.units()[crate::map::index(at)];
        let class = self.class_of(other);
        if other.class == FARM {
            return true;
        }
        let itself = other.id == mover.id;
        let wide = other.hit_points < 1
            || crate::units::is_building(class)
            || class.inner_collision_sphere >= WIDE
            || itself
            || (!class.blocks && !class.path_obstacle);
        if wide {
            let complex = crate::units::is_complex(class, other.class);
            let refuses = class.resource_type == 3
                || (!itself
                    && (!self.lets_pass(other, mover)
                        || (complex && not_begun(other))
                        || other.class == AIRPORT_PIECE));
            return !refuses;
        }
        let other_radius =
            if class.resource_type == 3 { 1.0 } else { class.inner_collision_sphere };
        let dx = X87::load(other.x) - X87::load(point.0);
        let dy = X87::load(other.y) - X87::load(point.1);
        let reach = (X87::load(other_radius) + X87::load(radius)) * X87::load(HALF);
        let close = (X87::load(ALLOWANCE) * X87::load(radius) + (dx * dx + dy * dy)).double()
            < (reach * reach).double();
        assert!(!itself, "the mover itself is a wide object");
        assert!(other.hit_points >= 1);
        !close
    }

    /// Whether `other` lets `mover` pass (unit slot 18, `notes/world.md` 3.3.1): a simple object
    /// when it does not block, is spent and no resource, or is a tree to a mover that passes
    /// trees; a complex unit when it does not block, is a foundation still to begin, or is
    /// spent; a living gate part as [`World::door_lets_through`] answers: never a post, nor a
    /// frozen gate's, nor a closed door but to the mover it opens for.
    pub(crate) fn lets_pass(&self, other: &Unit, mover: &Unit) -> bool {
        let class = self.class_of(other);
        let complex = crate::units::is_complex(class, other.class);
        // No mover (`crate::free_spot::NO_MOVER`): a closed gate stops it, and no tree lets it by.
        let null = mover.id == crate::free_spot::NO_MOVER;
        let passes = if class.unit_class == super::gates::GATE_CLASS && other.hit_points > 0 {
            let at = self.index_of(other.id).expect("a unit of the table");
            self.door_lets_through(at, (!null).then_some(mover))
        } else if complex {
            !class.blocks || not_begun(other) || other.hit_points < 1
        } else {
            !class.blocks
                || (other.hit_points == 0 && class.unit_class != 1)
                || (class.resource_type == 3 && !null && self.class_of(mover).passes_trees)
        };
        assert!(passes || class.blocks || class.unit_class == super::gates::GATE_CLASS);
        assert!(usize::from(other.class) < self.rules.classes.len());
        passes
    }

    /// Where a unit stands to gather `resource` (`FindResourceApproachPoint_0063286b`), for a
    /// resource that cannot move: the standing tiles, those in the citizen's region first, those
    /// of another land group dropped (not for fishing boats), and the first with room. `None`
    /// when none has room. A resource that can move takes `FUN_0063234d`'s points instead
    /// (`crate::behavior::moving_spot`, from the caller).
    pub(crate) fn resource_standing_point(
        &self,
        citizen: &Unit,
        resource: &Unit,
    ) -> Option<(f32, f32)> {
        self.resource_standing_point_into(citizen, resource, &mut (0.0, 0.0, 0.0))
    }

    /// [`World::resource_standing_point`] with the caller's point `last`, as
    /// [`World::first_standing_point_into`] leaves it.
    fn resource_standing_point_into(
        &self,
        citizen: &Unit,
        resource: &Unit,
        last: &mut Buffer,
    ) -> Option<(f32, f32)> {
        let mut tiles = Tiles::new();
        self.standing_tiles(citizen, resource, &mut tiles);
        let own = int_tile(citizen.tile());
        let region = self.region_at(own);
        // The stable sort (`FUN_0063a54b` with `FUN_00629086`): the citizen's region first.
        let mut ordered = Tiles::new();
        for pass in [true, false] {
            for &tile in tiles.tiles() {
                if (self.region_at(tile) == region) == pass {
                    ordered.push(tile);
                }
            }
        }
        let citizen_class = self.class_of(citizen).unit_class;
        if citizen_class != FISHING_BOAT {
            let bit_two = BIT_TWO_CLASSES.contains(&citizen_class);
            let body = self.body_at(own, bit_two);
            ordered.retain(|t| self.body_at(t, bit_two) == body);
        }
        assert!(tiles.count >= ordered.count);
        if ordered.count == 0 {
            return None;
        }
        self.first_standing_point_into(citizen, resource, &ordered, last)
    }

    /// Where a unit stands to work at the drop site or building `site`
    /// (`FindSiteApproachPoint_00632a11`): the standing tiles, and the first with room; `None`
    /// when none has room. A site with a part after it in its chain (a gate, an Airport and its
    /// runway pieces) gives way to the part picked for the unit
    /// ([`World::site_part`]).
    pub(crate) fn site_standing_point(&self, unit: &Unit, site: &Unit) -> Option<(f32, f32)> {
        self.site_standing_point_into(unit, site, &mut (0.0, 0.0, 0.0))
    }

    /// The free spot beside unit `target`, which does not move, for hand-to-hand attacker
    /// `unit` (`FUN_00632cf4`'s static branch): the standing tiles round the plain ring
    /// (`FUN_0062c315(…, 1, 0, 0)`, `GetSurroundingTiles` 00620a1c whatever the class), less
    /// those beyond the target's wall (`FUN_00632a8b`, `crate::behavior::wall_side`), and the
    /// first with room (`HasUsableApproachTile_0062c697`); `None` when none has room.
    ///
    /// `last` is the caller's point: the room test writes each point it tries there
    /// (`FUN_0062bfca`'s `param_9`), so a search that fails leaves the last one tried, or
    /// `last` as it came when no tile reached the test.
    pub(crate) fn melee_standing_point(
        &self,
        unit: &Unit,
        target: u32,
        last: &mut Buffer,
    ) -> Option<(f32, f32)> {
        let site = self.units()[crate::map::index(target)];
        let mut tiles = Tiles::new();
        self.standing_tiles_by(unit, &site, false, &mut tiles);
        let listed = tiles.tiles().len();
        if let Some(plane) = self.wall_side(target) {
            World::keep_side(&plane, unit, &mut tiles);
        }
        let point = self.first_standing_point_into(unit, &site, &tiles, last);
        assert!(tiles.tiles().len() <= listed, "the filter only erases");
        assert!(point.is_none_or(|p| p.0.is_finite() && p.1.is_finite()));
        point
    }

    /// The first standing point round `carrier` itself, whatever its chain, for a passenger
    /// (`EEUGLoadContainer::GetDestination` 006132b4, `FUN_0062c315` and
    /// `HasUsableApproachTile_0062c697`); `None` when none has room, `last` as the search left it.
    pub(super) fn carrier_standing_point(
        &self,
        unit: &Unit,
        carrier: &Unit,
        last: &mut Buffer,
    ) -> Option<(f32, f32)> {
        let mut tiles = Tiles::new();
        self.standing_tiles(unit, carrier, &mut tiles);
        let point = self.first_standing_point_into(unit, carrier, &tiles, last);
        assert!(tiles.count >= 8, "a ring round a footprint");
        assert!(point.is_none_or(|p| p.0.is_finite() && p.1.is_finite()), "a point");
        point
    }

    /// The unit `unit` works at for site `site`, and whether the ring round it is its class's
    /// (slot 17) rather than the plain one (`FindSiteApproachPoint_00632a11`, its start): a site
    /// with a unit after it (`+0x1d0`) gives way to the part of its chain picked
    /// (`PickGateChainPart_006311a8`, [`World::pick_gate_part`]): the nearest after the head that
    /// is no open door, the head only when there is none; the plain ring unless that part is the
    /// head (`+0x1cc` 0). Any other site is itself, with its class's ring.
    fn site_part(&self, unit: &Unit, site: &Unit) -> (Unit, bool) {
        if site.next == 0 {
            return (*site, true);
        }
        let ends = self.index_of(unit.id).zip(self.index_of(site.id));
        let picked = ends.and_then(|(from, at)| self.pick_gate_part(from, at));
        let part = picked.map_or(*site, |at| self.units()[crate::map::index(at)]);
        assert_eq!(part.owner, site.owner, "a chain has one owner");
        assert!(picked.is_some() || part.id == site.id, "no part, the site");
        (part, part.container == 0)
    }

    /// [`World::site_standing_point`] with the caller's point `last`, as
    /// [`World::first_standing_point_into`] leaves it.
    fn site_standing_point_into(
        &self,
        unit: &Unit,
        site: &Unit,
        last: &mut Buffer,
    ) -> Option<(f32, f32)> {
        let (site, by_class) = self.site_part(unit, site);
        let mut tiles = Tiles::new();
        self.standing_tiles_by(unit, &site, by_class, &mut tiles);
        let point = self.first_standing_point_into(unit, &site, &tiles, last);
        assert!(tiles.count >= 8);
        assert!(point.is_none_or(|p| p.0.is_finite() && p.1.is_finite()));
        point
    }
}

/// The next point of a tile's offset table (`FUN_0062bfca`'s advance): along the step while the
/// second coordinate stays within the tile, the first coordinate back to its start when it
/// passes the tile; both then wrapped into the tile.
fn next_offset((x, y): (f32, f32), table: Offsets) -> (f32, f32) {
    let (step_x, step_y) = table.step;
    let (mut x, mut y) = (x, y);
    // Both tests compare the sums unstored (`fcom` at 0062c244 and 0062c268): 0.6 and 0.4, each
    // a little over as an `f32`, pass the tile, though their sum stored is exactly 1.
    let sum_y = X87::load(step_y) + y;
    if sum_y <= 1.0 {
        let sum_x = X87::load(step_x) + x;
        if sum_x > 1.0 {
            x = table.start.0;
            y = (X87::load(step_x) + y).store();
        } else {
            (x, y) = (sum_x.store(), sum_y.store());
        }
    } else {
        y = table.start.1;
        x = (X87::load(step_y) + x).store();
    }
    // Each wraps at most a few times: the steps are at most one tile.
    for _ in 0..4 {
        if x > 1.0 {
            x -= 1.0;
        }
        if x < 0.0 {
            x += 1.0;
        }
        if y > 1.0 {
            y -= 1.0;
        }
        if y < 0.0 {
            y += 1.0;
        }
    }
    assert!((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y), "inside the tile");
    (x, y)
}

/// A tile as signed coordinates.
/// Whether coordinate `v` lies within a map of `side` tiles.
fn on_grid(side: u32, v: f32) -> bool {
    #[allow(clippy::cast_precision_loss, reason = "a map side")]
    let on = v >= 0.0 && v < side as f32;
    assert!(side > 0, "a map");
    on
}

/// The tile a gather goal's kept point leads to. A dead animal's point is its aim point, which
/// for a carcass at the map's edge may lie past it, and with no room round the carcass the goal
/// keeps it (`FUN_0063234d` answers its centre): the path request brings it onto the map
/// (`FUN_004a668a`), as any other goal's.
fn kept_tile(map: &rts_engine::map::Map<'_>, point: (f32, f32)) -> (u32, u32) {
    let (x, y) = crate::group_move::goal_tile(map, [point.0, point.1, 0.0]);
    assert!(point.0.is_finite() && point.1.is_finite(), "a point");
    assert!(u32::from(x) < map.side() && u32::from(y) < map.side(), "on the map");
    (u32::from(x), u32::from(y))
}

fn int_tile((x, y): (u32, u32)) -> (i32, i32) {
    let tile = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"));
    assert!(tile.0 >= 0 && tile.1 >= 0);
    tile
}

/// The point a `GetDestination`'s caller passes in, three floats the searches write into: the
/// room test (`FUN_0062bfca`) each point it tries, x and y only, so what a failed search leaves
/// is the last tried, or the buffer as it came, at the height it came with.
pub(super) type Buffer = (f32, f32, f32);

/// The buffer `asker` passes: `EEUnitClass::PrepareToMove` (006222a8) zeroes its three floats
/// before the call, RepathAroundObstacle (006225e7) reads the goal's own point into it. The
/// port's own askers pass a zeroed one.
fn buffer_of(asker: Asker) -> Buffer {
    let buffer = match asker {
        Asker::PrepareToMove | Asker::Flight | Asker::Other => (0.0, 0.0, 0.0),
        Asker::Repath(point) => point,
    };
    assert!(buffer.0.is_finite() && buffer.1.is_finite(), "a point");
    assert!(buffer.2.is_finite(), "a height");
    buffer
}

impl World<'_> {
    /// Where unit `index`'s goal leads, as its `GetDestination` slot computes it, writing the
    /// goal's standing point: a gather goal's (`EEUGGather::GetDestination` 0060f76d) and a
    /// build goal's (`EEUGBuildRepair::GetDestination` 0060bec0) lead to the tile of their
    /// standing point, and an attack goal's (`EEUGAttackUnit::GetDestination` 0060af05,
    /// `crate::behavior::ranged`) to the tile of its lead or approach point; every other goal
    /// to [`World::destination`]'s tile.
    ///
    /// The gather goal, by mode: waiting, the spot; resource, a Farm's tile nearest the
    /// granary it delivers to (else the citizen), or the standing point beside the resource,
    /// a tree with none passed over for a new search (`FindNewResource_005ff50c`) until one
    /// has a point; storage, the standing point beside the drop site, one with none replaced
    /// by the nearest drop site ([`World::storage_destination`]); neither a resource nor a
    /// drop site, the citizen's own tile, nothing stored. When no point is found the goal
    /// keeps the last point the room test wrote, or the caller's ([`Buffer`]) when none
    /// was tried, and leads to its tile ([`World::gather_destination`]).
    pub(crate) fn goal_destination(&mut self, index: u32) -> Option<(u32, u32)> {
        self.goal_destination_with(index, Asker::Other)
    }

    /// [`World::goal_destination`] for PrepareToMove, where a hand-to-hand attacker that finds
    /// neither reach nor room gives its target up (`crate::behavior::melee`) and leads nowhere.
    /// `EEUGAttackGround::GetDestination` (0060a8eb): the unit's own place when the goal's point
    /// is in weapon range (LocationInWeaponRange, `FUN_005f0e42` on the point's floored tile),
    /// else the goal's point (`+0x20`, `+0x24`, `+0x28`); claimed in the unit's active group
    /// (`ClaimPoint_005df33d`) with its height. The goal's point is the order's
    /// (`EEMAttackGround::Execute` 004b35b1: the message's floats `+0x10`, `+0x14`, at the
    /// ground's height there, `GetMeshZ`, raised to 0 when below it; [`World::ground_target`]).
    fn ground_destination(
        &mut self,
        index: u32,
        ((x, y), at): ((u16, u16), crate::behavior::Point),
    ) -> (f32, f32) {
        let unit = self.units()[crate::map::index(index)];
        let point = if self.ground_in_range(index, (x, y)) {
            (unit.x, unit.y, unit.z)
        } else {
            let [px, py, pz] = self.ground_goal_point((x, y), at);
            (px, py, pz)
        };
        self.claim_point(index, point);
        assert!(point.0 >= 0.0 && point.1 >= 0.0, "a point on the map");
        assert!(point.2.is_finite(), "a height");
        (point.0, point.1)
    }

    /// An attack-ground goal's point (`+0x20`, `+0x24`, `+0x28`, its slot 10): the order's
    /// point at the ground's height there, raised to 0 when below it (`EEMAttackGround::Execute`
    /// 004b35b1), kept with an exact point; a goal at a tile's centre finds it when asked.
    pub(crate) fn ground_goal_point(
        &self,
        tile: (u16, u16),
        at: crate::behavior::Point,
    ) -> [f32; 3] {
        let (px, py) = at.plane(tile);
        if let Some(height) = at.height() {
            return [px, py, height];
        }
        // `fcomp` against 0 (`DAT_00824e64`): below it, 0.
        let height = self.map().height_at(px, py).unwrap_or(0.0);
        let point = [px, py, if height < 0.0 { 0.0 } else { height }];
        assert!(point[2] >= 0.0, "never below 0");
        assert!(point[0] > 0.0 && point[1] > 0.0, "a tile's centre");
        point
    }

    /// The attack-ground goal of `player`'s order on `tile` (`EEMAttackGround::Execute`
    /// 004b35b1): at the point the player clicked there (`crate::clicked_point`), with the
    /// ground's height, raised to 0 when below it; else at the tile's centre.
    pub(crate) fn ground_target(&self, player: u8, tile: (u16, u16)) -> Target {
        let point = match self.clicked(player, tile) {
            Some((x, y)) => {
                let (x, y) = (f32::from_bits(x), f32::from_bits(y));
                let height = self.map().height_at(x, y).unwrap_or(0.0);
                crate::behavior::Point::exact(x, y, if height < 0.0 { 0.0 } else { height })
            }
            None => crate::behavior::Point::Centre,
        };
        assert!(point.height().is_none_or(|z| z >= 0.0), "never below 0");
        assert!(u32::from(tile.0) < self.map().side(), "a tile of the map");
        Target::Ground { x: tile.0, y: tile.1, point }
    }

    pub(crate) fn goal_destination_giving_up(&mut self, index: u32) -> Option<(u32, u32)> {
        self.goal_destination_with(index, Asker::PrepareToMove)
    }

    /// [`World::goal_destination`] for an airplane's PrepareToMove (005fbba0), which flies on
    /// to a target killed earlier in the tick.
    pub(crate) fn goal_destination_flying(&mut self, index: u32) -> Option<(u32, u32)> {
        self.goal_destination_with(index, Asker::Flight)
    }

    /// [`World::goal_destination`] for RepathAroundObstacle, whose buffer holds the goal's own
    /// point (slot 10) when it asks: a hand-to-hand attacker that finds neither reach nor room
    /// gives its target up and leads to that point's tile, or to the point its search left there
    /// ([`World::melee_destination`]).
    pub(crate) fn goal_destination_repathing(
        &mut self,
        index: u32,
        point: (f32, f32, f32),
    ) -> Option<(u32, u32)> {
        self.goal_destination_with(index, Asker::Repath(point))
    }

    fn goal_destination_with(&mut self, index: u32, asker: Asker) -> Option<(u32, u32)> {
        let attack = self.attack_point(index, asker);
        if attack == Some(None) {
            return None;
        }
        let unit = self.units()[crate::map::index(index)];
        // Waiting mode leads to the spot's point and stores nothing (0060f76d returns before
        // the `+0x2c` store), so the goal keeps the point another mode found last.
        if let (Target::Gather { mode: Mode::Waiting, .. }, Some((x, y, z))) =
            (unit.goal.target, unit.spot)
        {
            self.claim_point(index, (x, y, z));
            let tile = super::places::spot_tile((x, y));
            assert!(tile.0 < self.map().side() && tile.1 < self.map().side(), "on the map");
            return Some(tile);
        }
        // The height a passenger's (006132b4) or a gatherer's point has.
        let mut height = None;
        let point = match unit.goal.target {
            Target::Unit { .. } if attack.is_some() => attack.flatten(),
            Target::Gather { mode: Mode::Resource | Mode::Storage, .. } => {
                return self.gather_destination(index, buffer_of(asker));
            }
            Target::Gather { storage: Some(id), .. } if self.unit_or_replaced(id).is_some() => {
                let point = self.storage_destination(index, id, buffer_of(asker));
                self.claim_point(index, point);
                height = Some(point.2);
                Some((point.0, point.1))
            }
            Target::Build { site, .. } => self.build_destination(index, site),
            Target::Board { .. } if self.boards_live(&unit) => {
                let found = self.passenger_destination(index, buffer_of(asker));
                height = found.map(|(_, _, z)| z);
                found.map(|(x, y, _)| (x, y))
            }
            Target::Ground { x, y, point } => Some(self.ground_destination(index, ((x, y), point))),
            _ => None,
        };
        // A build goal that finds no standing point keeps the last it stored (0060bec0 hands
        // the site's position to the caller alone), and leads to the site's tile.
        // An auto waypoint at the head leaves the goal behind it alone (006283f8): the point kept
        // here is that order's, whose hooks still read it (`super::order_answers`).
        let led = unit.chain.head(&unit.goal).is_some();
        let stores = point.is_some() || !matches!(unit.goal.target, Target::Build { .. });
        if stores && !led {
            self.unit_mut(index).approach = point;
        }
        if attack.is_none() && !led {
            self.unit_mut(index).lead_height = height;
        }
        // The attack goal records its target's tile (`RecordTargetTile_0060b9d8`, `+0x34`,
        // `+0x38`: the tile EnemyUnitMoved compares, whatever branch led; 0060af05). The claim
        // is `World::attack_point`'s. One off the map has no tile to record; EnemyUnitMoved asks
        // whether it is held.
        if let Target::Unit { id, .. } = unit.goal.target {
            let named = self.unit_or_replaced(id).filter(|t| !t.held);
            if let Some(tile) = named.map(|t| self.attack_tile(&t)) {
                self.unit_mut(index).goal.target = Target::Unit { id, tile };
            }
        }

        let unit = self.units()[crate::map::index(index)];
        // A point off the map (beside a flier off it, `crate::off_map`) plans to its tile held
        // to the map, as the path request holds it (`FUN_004a668a`).
        let side = self.map().side();
        let destination = match point {
            Some((x, y)) if !on_grid(side, x) || !on_grid(side, y) => {
                let (tx, ty) = crate::group_move::goal_tile(self.map(), [x, y, 0.0]);
                Some((u32::from(tx), u32::from(ty)))
            }
            Some((x, y)) => Some((floor(x).unsigned_abs(), floor(y).unsigned_abs())),
            None => self.destination(&unit),
        };
        // The base slot 2 (006283f8: the location, patrol, explore and heal goals) is the goal's
        // point (slot 10), the cast goal's (0060e540) and a container's (006132b4) its own; each
        // claims it in its group (`crate::group_claims`).
        let claims = matches!(
            unit.goal.target,
            Target::Location { .. }
                | Target::Patrol { .. }
                | Target::Explore { .. }
                | Target::Heal { .. }
                | Target::Cast { .. }
                | Target::Load { .. }
                | Target::Garrison { .. }
        );
        if let (true, Some(tile)) = (claims, destination) {
            let ((x, y), height) = self.destination_point(&unit, tile);
            self.claim_point(index, (x, y, height.unwrap_or(0.0)));
        }
        assert!(point.is_none_or(|p| p.0.is_finite() && p.1.is_finite()), "a point");
        assert!(destination.is_none_or(|(x, y)| x < side && y < side), "a tile on the map");
        destination
    }

    /// The build goal's point (`EEUGBuildRepair::GetDestination` 0060bec0): with its site,
    /// the standing point beside it, else (unstored: the goal keeps its last point, the caller
    /// takes the site's position) the site's own position, claimed in the group either way
    /// (`crate::group_claims`); with none, nothing here.
    ///
    /// A goal whose site `ReplaceUnit` emptied ([`super::NO_SITE`]) leads to its point, which
    /// the emptying kept ([`World::retarget_repair`]), claiming nothing.
    fn build_destination(&mut self, index: u32, site: u32) -> Option<(f32, f32)> {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        if site == super::NO_SITE {
            assert!(unit.approach.is_none_or(|p| p.0 >= 0.0 && p.1 >= 0.0), "a point");
            return unit.approach;
        }
        // One replaced this tick is the old one still: the goal holds it, dead or not.
        let found = self.unit_or_replaced(site)?;
        let point = self.site_standing_point(&unit, &found);
        let claimed = point.map_or((found.x, found.y, found.z), |(x, y)| (x, y, 0.0));
        self.claim_point(index, claimed);
        assert!(point.is_none_or(|p| p.0.is_finite() && p.1.is_finite()), "a point");
        point
    }

    /// The gather goal's destination in resource and storage mode (0060f76d): with a resource
    /// in resource mode, [`World::resource_destination`]; else with a drop site,
    /// [`World::storage_destination`]; with neither, the citizen's own tile, its point (the
    /// tile's corner) not stored, so the goal keeps its last. The point found, or kept, is the
    /// goal's (`+0x2c`) and leads to its tile, as PrepareToMove floors it.
    ///
    /// The three floats of the caller's `buffer`, as the branch left them, are stored
    /// (0060f9e0) and claimed: every branch writes x and y, and only a resource that can move
    /// and has no free spot its height ([`World::resource_destination`]).
    fn gather_destination(&mut self, index: u32, buffer: Buffer) -> Option<(u32, u32)> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Gather { resource, storage, mode } = unit.goal.target else {
            unreachable!("a gather goal");
        };
        let point = if mode == Mode::Resource && resource.is_some_and(|r| self.unit(r).is_some()) {
            self.resource_destination(index, buffer)
        } else if let Some(id) = storage.filter(|s| self.unit_or_replaced(*s).is_some()) {
            self.storage_destination(index, id, buffer)
        } else {
            // The tile's corner at the lowest corner of the citizen's tile record (`u+0x14`,
            // its `+0x10`, 0060f934), claimed but not stored.
            let (x, y) = unit.tile();
            let lowest = self.map().lowest(x, y);
            #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
            self.claim_point(index, (x as f32, y as f32, lowest));
            return Some(unit.tile());
        };
        let citizen = self.unit_mut(index);
        (citizen.approach, citizen.lead_height) = (Some((point.0, point.1)), Some(point.2));
        self.claim_point(index, point);
        let tile = kept_tile(self.map(), (point.0, point.1));
        assert!(tile.0 < self.map().side() && tile.1 < self.map().side(), "on the map");
        Some(tile)
    }

    /// The gather goal's storage mode (0060f76d, read in the disassembly from 0060f934): the
    /// standing point beside drop site `id` (`FindSiteApproachPoint_00632a11`). With none, the
    /// drop site goes into a list and the goal's storage becomes `FindDropSite_005ff597(u, 1)`,
    /// which starts from no drop site and excludes none (the list is not passed to it), so the
    /// owner's nearest drop site taking the load; the loop ends when that has a point, is
    /// none, or is on the list already. Since the search gives the same answer while nothing
    /// changes, the nearest is the last tried: the storage ends as it, and its point is the
    /// destination; with no point, the last the room test wrote, or the caller's.
    fn storage_destination(&mut self, index: u32, id: u32, mut last: Buffer) -> Buffer {
        let unit = self.units()[crate::map::index(index)];
        let Some(site) = self.unit_or_replaced(id) else { return last };
        if self.site_standing_point_into(&unit, &site, &mut last).is_some() {
            return last;
        }
        let nearest =
            self.find_drop_site(index, true).map(|at| self.units()[crate::map::index(at)].id);
        if let Target::Gather { resource, mode, .. } = unit.goal.target {
            self.turn_gather(index, Target::Gather { resource, storage: nearest, mode });
        }
        let other = nearest.filter(|n| *n != id).and_then(|n| self.unit(n).copied());
        let point = other.and_then(|site| self.site_standing_point_into(&unit, &site, &mut last));
        assert!(point.is_none() || nearest.is_some_and(|n| n != id), "only a new site's point");
        assert!(point.is_none_or(|p| p == (last.0, last.1)), "the point found is the last written");
        last
    }

    /// The gather goal's resource mode (0060f76d): a Farm's tile, or the standing point beside
    /// the resource (`FindResourceApproachPoint_0063286b`; for a resource that can move,
    /// `FUN_0063234d`'s, which writes the resource's position when none is free, its height with
    /// it (0063282c): the only height written, kept through the resources tried after it). A
    /// tree or a resource that can move with no point is passed over for a new search
    /// (`FindNewResource_005ff50c`) until one has a point or none is found; the point is then
    /// the last written.
    #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
    fn resource_destination(&mut self, index: u32, mut last: Buffer) -> Buffer {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        // The original's list of those passed over grows. The searches' answers keep it here, a
        // place for every unit (`super::passes`), so nothing bounds it but the resources there.
        let (mut count, mut pass) = (0u32, None);
        loop {
            let unit = self.units()[crate::map::index(index)];
            let Target::Gather { resource: Some(id), storage, .. } = unit.goal.target else {
                return last;
            };
            let Some(resource) = self.unit(id).copied() else { return last };
            if resource.class == FARM && count == 0 {
                let granary = storage.and_then(|s| self.unit_or_replaced(s));
                let granary = granary.filter(|s| GRANARIES.contains(&s.class));
                let key = granary.map_or(int_tile(unit.tile()), |g| self.footprint(&g).0);
                let (x, y) = self.farm_tile(&resource, key);
                return (x as f32 + HALF, y as f32 + HALF, last.2);
            }
            let moves = self.class_of(&resource).maximum_velocity > 0.0;
            let found = if moves {
                // `FUN_0063234d`'s eight points round a resource that can move.
                let spot = self.moving_spot(&unit, &resource);
                last = match spot {
                    Some((x, y)) => (x, y, last.2),
                    None => self.spot_centre_raised(&resource).into(),
                };
                spot
            } else {
                self.resource_standing_point_into(&unit, &resource, &mut last)
            };
            if found.is_some() {
                return last;
            }
            let tree = self.resource_type_of(&resource) == 3;
            if !(tree || moves) {
                return last;
            }
            let found = self.find_new_resource_after(index, (id, pass));
            pass = Some(self.passes.at_hand());
            count += 1;
            assert!(count <= self.unit_count, "each passed over once");
            let goal = self.units()[crate::map::index(index)].goal;
            if let Target::Gather { storage, mode, .. } = goal.target {
                self.turn_gather(index, Target::Gather { resource: found, storage, mode });
            }
            assert!(found != Some(id), "a passed-over resource is not found again");
            if found.is_none() {
                return last;
            }
        }
    }

    /// The tile of a Farm's footprint (`ListFootprintTiles_00635629`, x outer and y inner)
    /// nearest `key` by integer squared distance, sorted as the library sorts
    /// (`FUN_00611a76`).
    fn farm_tile(&self, farm: &Unit, key: (i32, i32)) -> (i32, i32) {
        let ((x, y), size) = self.footprint(farm);
        let mut keyed = [(0i64, (0i32, 0i32)); 16 * 16];
        let mut count = 0;
        for column in x..x + size {
            for row in y..y + size {
                let (dx, dy) = (i64::from(column - key.0), i64::from(row - key.1));
                keyed[count] = (dx * dx + dy * dy, (column, row));
                count += 1;
            }
        }
        sort(&mut keyed[..count]);
        assert!(count >= 1, "a footprint of a tile at least");
        assert!(count <= 16 * 16);
        keyed[0].1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::Goal;

    /// The offset table (`FUN_0062a886`) for a citizen of radius 0.3: the tile left of a
    /// footprint's corner row starts by the footprint's edge and steps down, three points; a
    /// tile past the rows the table names takes the default's square; a corner tile beside a
    /// one-tile footprint gives one point.
    #[test]
    fn the_offset_table_reads_as_the_original() {
        let left = offsets(0.3, 3, (-1, 0), false);
        assert_eq!(left, Offsets { start: (0.85, 0.85), step: (0.0, -0.3), count: 3 });
        let far = offsets(0.3, 6, (5, 5), false);
        assert_eq!(far, Offsets { start: (0.15, 0.15), step: (0.0, 0.3), count: 9 });
        assert_eq!(offsets(0.3, 1, (1, -1), false).count, 1);
        assert_eq!(offsets(0.3, 3, (1, -1), false).count, 3);
        assert_eq!(offsets(0.5, 3, (0, 0), false).count, 4, "the footprint's own corner squares");
        // The flag squares a row (three points of 0.3 become nine) and a corner's one point,
        // but not the one point a footprint of the row's size gives, nor the default.
        assert_eq!(offsets(0.3, 3, (-1, 0), true).count, 9);
        assert_eq!(offsets(0.3, 1, (1, 1), false).count, 1);
        assert_eq!(offsets(0.3, 1, (1, 1), true).count, 9);
        assert_eq!(offsets(0.3, 1, (1, -1), true).count, 1, "the size exception stays one");
        assert_eq!(offsets(0.3, 3, (1, -1), true).count, 9);
        assert_eq!(offsets(0.3, 6, (5, 5), true), far, "the default ignores the flag");
    }

    /// The advance of the offset table (0062c23e) tests its sums before they are stored: for a
    /// radius of 0.4 the default row's points are 0.2 and 0.6 down each column, and never the
    /// tile's edge, which 0.6 + 0.4 rounds to and which lies on the next tile. The walk is
    /// checked point by point.
    #[test]
    fn the_offsets_of_a_radius_of_two_fifths_stay_inside_the_tile() {
        let table = offsets(0.4, 6, (5, 5), false);
        assert_eq!((table.start, table.step, table.count), ((0.2, 0.2), (0.0, 0.4), 4));
        assert_eq!(0.6f32 + 0.4, 1.0, "the sum stored is the edge");
        let mut at = table.start;
        let mut points = [(0.0f32, 0.0f32); 4];
        for point in &mut points {
            *point = at;
            at = next_offset(at, table);
        }
        let near = |a: f32, b: f32| (a - b).abs() < 1.0e-6;
        let expected = [(0.2, 0.2), (0.2, 0.6), (0.6, 0.2), (0.6, 0.6)];
        for (point, wanted) in points.iter().zip(expected) {
            assert!(near(point.0, wanted.0) && near(point.1, wanted.1), "{points:?}");
        }
    }

    /// `std::sort` as the library has it: up to 16 elements an insertion sort, which keeps
    /// equal keys in order; longer lists, with many ties, come out sorted, the same every time,
    /// and the heap sort a spent budget falls back to sorts too.
    #[test]
    fn the_library_sort_orders_and_keeps_small_ties() {
        let mut small: [(i32, (i32, i32)); 6] =
            [(3, (0, 0)), (1, (1, 0)), (3, (2, 0)), (1, (3, 0)), (0, (4, 0)), (3, (5, 0))];
        sort(&mut small);
        let order: [i32; 6] = small.map(|(_, (x, _))| x);
        assert_eq!(order, [4, 1, 3, 0, 2, 5], "ties keep their order");
        let mut long = [(0i32, (0i32, 0i32)); 40];
        for (at, item) in long.iter_mut().enumerate() {
            let at = i32::try_from(at).expect("small");
            *item = ((at * 7) % 5, (at, 0));
        }
        let mut again = long;
        sort(&mut long);
        sort(&mut again);
        assert!(long.windows(2).all(|w| w[0].0 <= w[1].0), "sorted");
        assert_eq!(long, again, "one order every time");
        let mut heap = [(0i32, (0i32, 0i32)); 20];
        for (at, item) in heap.iter_mut().enumerate() {
            *item = (20 - i32::try_from(at).expect("small"), (0, 0));
        }
        sort(&mut heap);
        assert!(heap.windows(2).all(|w| w[0].0 <= w[1].0), "sorted");
    }

    /// A blocking site lets a mover by until its first build step clears `+0x345` (unit slot 22,
    /// 005f3487), whatever its hit points: beaten back to one, a begun site still stops it.
    #[test]
    fn a_begun_site_at_one_hit_point_still_blocks() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(1);
        let site = world.spawn(1, 4, 8.5, 6.5, None).unwrap();
        let mover = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        let mover = *world.unit(mover).unwrap();
        let mut site = *world.unit(site).unwrap();
        (site.foundation, site.hit_points) = (true, 1);
        for begun in [false, true] {
            site.begun = begun;
            assert_eq!(world.lets_pass(&site, &mover), !begun, "begun: {begun}");
        }
    }

    /// The free tile beside a tree (`FindApproachPoint_005ff7ef`): the side tile nearest the
    /// citizen's tile, its centre; a tree on that tile moves it to the next, the first of two
    /// at the same distance; with every side tile taken, the tree's own corner, so it is not
    /// approachable.
    #[test]
    fn the_free_tile_is_the_nearest_open_side_tile() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[3].unit_class = 1;
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 2.5, 5.5, None).unwrap();
        let tree = world.spawn(0, 3, 5.5, 5.5, None).unwrap();
        let unit = *world.unit(citizen).unwrap();
        assert_eq!(world.free_tile_point(&unit, (5, 5), 1), (4.5, 5.5));
        world.spawn(0, 3, 4.5, 5.5, None).unwrap();
        assert_eq!(world.free_tile_point(&unit, (5, 5), 1), (5.5, 4.5), "the first of a tie");
        let resource = *world.unit(tree).unwrap();
        assert!(world.approachable(&unit, &resource));
        for (x, y) in [(6.5, 5.5), (5.5, 4.5), (5.5, 6.5)] {
            world.spawn(0, 3, x, y, None).unwrap();
        }
        assert_eq!(world.free_tile_point(&unit, (5, 5), 1), (5.0, 5.0), "the corner itself");
        assert!(!world.approachable(&unit, &resource));
    }

    /// A soldier replaced this tick beside a tree still takes that side: `TileHasBlockingUnit`
    /// (005ffd43) asks no hit points, and the old one is on the tile's list, killed, until the
    /// tick's deletions. The new one, listed at the tick's end, takes it from then on.
    #[test]
    fn a_unit_replaced_this_tick_still_takes_its_free_tile() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[3].unit_class = 1;
        fixture.classes[1].unit_class = 5;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[1];
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 2.5, 5.5, None).unwrap();
        world.spawn(0, 3, 5.5, 5.5, None).unwrap();
        let soldier = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
        let unit = *world.unit(citizen).unwrap();
        let taken = (5.5, 4.5);
        assert_eq!(world.free_tile_point(&unit, (5, 5), 1), taken, "he stands on the nearest");
        world.added.ticking = true;
        world.convert_units(1, 1, 5);
        assert!(world.index_of(soldier).is_none(), "rebuilt under a new id");
        assert_eq!(world.replaced_on((4, 5)).count(), 1, "on his own tile");
        let old = world.replaced_on((4, 5)).next().unwrap();
        assert!(old.id == soldier && !old.alive && old.listed != 0, "dead, listed");
        assert_eq!(world.replaced_on((5, 5)).count(), 0, "and no other");
        assert_eq!(world.free_tile_point(&unit, (5, 5), 1), taken, "his body holds it yet");
        world.flush_additions();
        assert_eq!(world.replaced_on((4, 5)).count(), 0, "gone with the tick");
        assert_eq!(world.free_tile_point(&unit, (5, 5), 1), taken, "then the new one");
    }

    /// An arrow lying spent beside a tree takes that side (`TileHasBlockingUnit_005ffd43` walks
    /// the tile's whole list, and a projectile stays on it until its remains go): in live game
    /// q1, tick 11831, NeoEE passed over tree 0000020d, whose last open side held one, and the
    /// port gathered there. A patrol's point (object 0xdf) takes none.
    #[test]
    fn a_spent_arrow_takes_a_free_tile() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[3].unit_class = 1;
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 2.5, 5.5, None).unwrap();
        let tree = world.spawn(0, 3, 5.5, 5.5, None).unwrap();
        for (x, y) in [(4.5, 5.5), (6.5, 5.5), (5.5, 4.5)] {
            world.spawn(0, 3, x, y, None).unwrap();
        }
        let (unit, resource) = (*world.unit(citizen).unwrap(), *world.unit(tree).unwrap());
        assert_eq!(world.free_tile_point(&unit, (5, 5), 1), (5.5, 6.5), "one side is open");
        let arrow = crate::remains::Remains {
            id: 0x0100_00e7,
            class: 1,
            tile: (5, 6),
            action: crate::death::UNIT_ROTTING,
            rot: 750,
            ..Default::default()
        };
        (world.remains[0], world.remains_count) = (arrow, 1);
        assert_eq!((world.projectiles_on((5, 6)), world.projectiles_on((6, 5))), (1, 0));
        assert!(!world.approachable(&unit, &resource), "and the arrow takes it");
        world.remains_count = 0;
        assert!(world.approachable(&unit, &resource), "open again once it has gone");
    }

    /// The standing point beside a drop site (`FindSiteApproachPoint_00632a11`): the ring
    /// tile nearest the citizen's position by the squared distance to the tile's corner, the
    /// first of a tie, and on it the offset table's first point, by the footprint's edge. A
    /// carrying citizen's goal leads to that tile and remembers the point, and a path ending
    /// there reaches the storage by the original's test (`d² ≤ (r × √2)²`).
    #[test]
    fn a_carrier_stands_by_the_drop_sites_edge() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].unit_class = 6;
        fixture.classes[2].inner_collision_sphere = 0.3;
        let hall = &mut fixture.classes[4];
        (hall.unit_class, hall.blocks, hall.path_obstacle) = (2, true, true);
        hall.inner_collision_sphere = 2.0;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[4];
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 1.5, 6.5, None).unwrap();
        let hall = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let (unit, site) = (*world.unit(citizen).unwrap(), *world.unit(hall).unwrap());
        assert_eq!(world.site_standing_point(&unit, &site), Some((4.85, 6.15)));
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: None, storage: Some(hall), mode: Mode::Storage };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        assert_eq!(world.goal_destination(index), Some((4, 6)));
        assert_eq!(world.units()[crate::map::index(index)].approach, Some((4.85, 6.15)));
        // Replaced this tick, the goal still holds the old one (0060f76d asks only that it is
        // there), so the citizen stands by it as before, not on his own tile.
        world.unit_mut(index).approach = None;
        world.added.ticking = true;
        world.convert_units(1, 4, 5);
        assert!(world.index_of(hall).is_none(), "rebuilt under a new id");
        assert_eq!(world.goal_destination(index), Some((4, 6)), "the old one's edge");
        assert_eq!(world.units()[crate::map::index(index)].approach, Some((4.85, 6.15)));
        assert!(world.point_in_storage_reach(&site, (4.85, 6.15)));
        assert!(!world.point_in_storage_reach(&site, (3.5, 6.5)), "a tile further out");
        world.check_path_reaches(index, (4, 6));
        let unit = world.units()[crate::map::index(index)];
        assert!(!world.path_falls_short(&unit), "the path ends on the standing point");
    }

    /// A builder sent to the head of a chain stands by the nearest part after it
    /// (`FindSiteApproachPoint_00632a11` picks it, the head never counting while there is one);
    /// sent to the last part, which nothing follows, by that part itself; and a passenger by
    /// the unit it boards whatever follows it.
    #[test]
    fn a_builder_stands_by_the_nearest_part_of_a_chain() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let hall = &mut fixture.classes[4];
        (hall.unit_class, hall.blocks, hall.path_obstacle) = (2, true, true);
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 9.5, 16.5, None).unwrap();
        let [head, near, far] =
            [13.5, 17.5, 21.5].map(|x| world.spawn(1, 4, x, 16.5, None).unwrap());
        let alone = |world: &World<'_>, site: u32| {
            let (unit, site) = (*world.unit(citizen).unwrap(), *world.unit(site).unwrap());
            world.carrier_standing_point(&unit, &site, &mut (0.0, 0.0, 0.0))
        };
        let before = [head, near, far].map(|site| alone(&world, site));
        let slots = [head, near, far].map(|id| world.index_of(id).unwrap());
        world.set_container(slots[2], Some(slots[1]));
        world.set_container(slots[1], Some(slots[0]));
        let unit = *world.unit(citizen).unwrap();
        for (site, expected) in [(head, before[1]), (near, before[1]), (far, before[2])] {
            let site = *world.unit(site).unwrap();
            assert_eq!(world.site_standing_point(&unit, &site), expected);
        }
        assert!(before[0] != before[1] && before[0].is_some(), "other points");
        assert_eq!(alone(&world, head), before[0], "a passenger stands by the head");
    }

    /// A drop site with no standing point (`EEUGGather::GetDestination` 0060f76d, storage mode):
    /// the goal's storage becomes the owner's nearest drop site (`FindDropSite_005ff597(u, 1)`)
    /// and the destination its standing point; a walled-in nearest one leaves the storage as it
    /// is, with no point, and the goal leads to the point it kept.
    #[test]
    fn a_drop_site_with_no_standing_point_gives_way_to_the_nearest() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.classes[2].unit_class = 6;
        fixture.classes[2].inner_collision_sphere = 0.3;
        (fixture.classes[3].unit_class, fixture.classes[3].blocks) = (1, true);
        let hall = &mut fixture.classes[4];
        (hall.unit_class, hall.blocks, hall.path_obstacle) = (2, true, true);
        hall.inner_collision_sphere = 2.0;
        let mut world = fixture.world(1);
        let walled = world.spawn(1, 4, 14.5, 14.5, None).unwrap();
        for x in 12..=16u16 {
            for y in 12..=16u16 {
                if !(13..=15).contains(&x) || !(13..=15).contains(&y) {
                    let (x, y) = (f32::from(x) + 0.5, f32::from(y) + 0.5);
                    world.spawn(0, 3, x, y, None).unwrap();
                }
            }
        }
        let citizen = world.spawn(1, 2, 20.5, 14.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        world.unit_mut(index).load_type = 3;
        let unit = *world.unit(citizen).unwrap();
        assert_eq!(world.site_standing_point(&unit, world.unit(walled).unwrap()), None);
        let target = Target::Gather { resource: None, storage: Some(walled), mode: Mode::Storage };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        // No point: the goal keeps the last the room test wrote, or the caller's (0, 0), and
        // leads to its tile, not the drop site's.
        let walled_tile = world.goal_destination(index);
        let kept = world.units()[crate::map::index(index)].approach.unwrap();
        assert_eq!(walled_tile, Some((floor(kept.0).unsigned_abs(), floor(kept.1).unsigned_abs())));
        assert_ne!(walled_tile, Some((14, 14)), "not the drop site's own tile");
        let storage = |world: &World<'_>| match world.units()[crate::map::index(index)].goal.target
        {
            Target::Gather { storage, .. } => storage,
            _ => None,
        };
        assert_eq!(storage(&world), Some(walled), "the nearest is the walled one itself");
        let open = world.spawn(1, 4, 24.5, 14.5, None).unwrap();
        world.goal_destination(index);
        assert_eq!(storage(&world), Some(open), "the nearest drop site");
        let approach = world.units()[crate::map::index(index)].approach;
        assert!(approach.is_some_and(|(x, _)| x < 23.0), "beside it: {approach:?}");
    }

    /// A gather point past the map's edge, as a carcass there may give, leads to the nearest
    /// tile of the map; one on the map leads to its own. One of the original's saved games,
    /// played on, stopped the port here.
    #[test]
    fn a_gather_point_past_the_edge_leads_to_a_tile_of_the_map() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let world = fixture.world(1);
        assert_eq!(kept_tile(world.map(), (16.7, 13.2)), (16, 13), "its own tile");
        for point in [(-0.4, 13.2), (32.0, 18.5), (14.0, -1.5)] {
            let tile = kept_tile(world.map(), point);
            assert!(world.map().tile(tile.0, tile.1).is_some(), "{point:?}: {tile:?}");
        }
    }

    /// A farmer's destination (`EEUGGather::GetDestination` 0060f76d): the Farm's tile nearest
    /// the citizen, its centre.
    #[test]
    fn a_farmer_walks_to_the_farm_tile_nearest_it() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].unit_class = 6;
        let farm_class = usize::from(FARM);
        while fixture.classes.len() <= farm_class {
            fixture.classes.push(crate::classes::Class::default());
        }
        fixture.classes[farm_class] = crate::classes::Class {
            present: true,
            hit_points: 100,
            tile_size: 2,
            resource_type: 2,
            passes: [true; crate::map::TILE_CLASS_COUNT],
            ..crate::classes::Class::default()
        };
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 9.5, 7.5, None).unwrap();
        let farm = world.spawn(1, FARM, 6.0, 6.0, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: Some(farm), storage: None, mode: Mode::Resource };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        let (corner, _) = world.footprint(world.unit(farm).unwrap());
        let destination = world.goal_destination(index).unwrap();
        let expected = (corner.0.unsigned_abs() + 1, corner.1.unsigned_abs() + 1);
        assert_eq!(destination, expected, "the tile toward the citizen");
        let approach = world.units()[crate::map::index(index)].approach;
        assert_eq!(approach.map(|(x, y)| (x.fract(), y.fract())), Some((0.5, 0.5)));
    }
}

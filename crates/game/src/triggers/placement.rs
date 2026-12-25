//! Where scenario effects put units and what areas hold (`notes/triggers.md` 4.1, 5): an
//! area's tests and tiles (`EESMArea::ContainsUnit` 005a9e1d, `ContainsTile` 005a9ea0,
//! `GetTiles` 005aa1e1), an object's placement (`EESMEffect::PickTargetPoint_005b65a5`, a
//! method of the object despite its name) and whether a point lies near an object's units
//! (`IsAnyUnitNearPoint_005b5af3`).
//!
//! The placement lists candidate tiles into the caller's tile storage, shuffles them with the
//! synchronized generator and takes the first where the class fits, so the list's order and
//! length (duplicates included) are kept as the original builds them.

use super::{Area, Object, Span, Triggers};
use crate::behavior::places::Ring;
use crate::map::{TILE_CLASS_DEEP_WATER, TILE_CLASS_SHALLOW_WATER};
use crate::units::Unit;
use crate::world::World;

/// Tiles a placement lists at most, past which the game stops. A region's "not in area" listing
/// is its tiles and the map's diamond twice over; an area's list grows each time it is built
/// again ([`Triggers::area_tiles`]), so this holds the largest map's whole diamond listed 256
/// times, which takes ten hours, and 200 by 200 tiles for 34. Room no list has reached costs
/// nothing: the system gives memory asked for as zeros only as it is written.
pub const TILES_MAX: usize = 1 << 25;
/// The coordinate of a point that is not set (`IsPointUnset_005aa1aa`, `DAT_0082c730`).
pub(super) const UNSET: i32 = -10_000;
/// Random tiles tried when placing away from an area or an object (0x19).
const RANDOM_TRIES: u32 = 25;
/// Within two tiles, squared (`DAT_00825784`).
const NEAR_SQUARED: f32 = 2.0;
/// The two classes that must touch land (0x24 and 0x41); the second is tested even when its
/// corner tile was not listed, as the original's condition reads.
const TOUCHES_LAND: u16 = 0x24;
const TOUCHES_LAND_ALWAYS: u16 = 0x41;

/// Words the town areas' kept lists hold at most, all together: each list grows by its towns'
/// tiles every time it is built again (see [`Triggers::area_tiles`]), so a town of 3,600 tiles
/// takes this four days, or ten areas in such towns ten hours.
pub const TOWN_TILES_MAX: usize = 1 << 23;
/// Physics ticks a kept list serves after its last use before it is built again (`0xbb8`).
const KEEP_TICKS: u32 = 3000;

const _: () = assert!(TILES_MAX >= 3 * 512 * 512, "any map's tiles three times over");
const _: () = assert!(TOWN_TILES_MAX <= TILES_MAX, "a kept list fits a placement's list");

/// Where a placement put a unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placed {
    /// With its low corner on this tile.
    Tile((i32, i32)),
    /// At the unset point, off the map: an "in area" test of an area whose anchor is unset.
    Unset,
    /// Found, the point left as it was: class 0x41 touching land without its corner listed.
    Kept,
}

/// A tile, packed for the tile storage: each coordinate as an `i16`.
fn pack((x, y): (i32, i32)) -> u32 {
    let (Ok(x), Ok(y)) = (i16::try_from(x), i16::try_from(y)) else { return u32::MAX };
    let bits = |v: i16| u32::from(u16::from_ne_bytes(v.to_ne_bytes()));
    let packed = bits(x) | bits(y) << 16;
    assert!(packed != u32::MAX || (x == -1 && y == -1), "only (-1, -1) packs to the mark");
    packed
}

fn unpack(packed: u32) -> (i32, i32) {
    let half = |v: u32| i32::from(i16::from_ne_bytes([v.to_ne_bytes()[0], v.to_ne_bytes()[1]]));
    let (x, y) = (half(packed), half(packed >> 16));
    assert!(x.abs() <= i32::from(i16::MAX) + 1, "an i16");
    (x, y)
}

/// A unit's tile (`+0x1c`, `+0x20`): its footprint's corner, as signed words.
fn corner(world: &World<'_>, unit: &Unit) -> (i32, i32) {
    let (x, y) = world.anchor_tile(unit);
    let tile = (i32::try_from(x).unwrap_or(UNSET), i32::try_from(y).unwrap_or(UNSET));
    assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
    assert!(!unit.held, "a unit on the map");
    tile
}

/// Whether a town holding `anchor` also holds `tile` (`EESMArea::ContainsTile` 005a9ea0, kind
/// 2): every player's towns from the last player down to 1 and each one's towns from the last
/// are tested on the anchor (`FUN_0040dda4`: the town's kept hull, `crate::town_list`), and the
/// tile on those that hold it; a town holding both answers.
fn in_anchor_town(world: &World<'_>, anchor: (i32, i32), tile: (i32, i32)) -> bool {
    for player in (1..world.player_count()).rev() {
        let count = world.town_list(player).towns().len();
        for t in (0..count).rev() {
            if world.town_hull_holds(player, t, anchor) && world.town_hull_holds(player, t, tile) {
                assert!(count <= crate::town_list::TOWNS_MAX, "a bounded list");
                return true;
            }
        }
    }
    assert!(usize::from(world.player_count()) <= crate::world::PLAYER_COUNT_MAX, "player slots");
    false
}

/// The area id of a tile, 0 off the grid (`GetTileAreaId_00412f4c`).
fn area_id(world: &World<'_>, (x, y): (i32, i32)) -> u16 {
    let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return 0 };
    world.area_at((x, y))
}

impl Area {
    /// Either anchor coordinate is the unset mark (`IsPointUnset_005aa1aa`).
    pub(super) fn unset(&self) -> bool {
        self.anchor_x == UNSET || self.anchor_y == UNSET
    }

    /// Either anchor coordinate is below zero (`IsPointNegative_005aa1bf`).
    pub(super) fn negative(&self) -> bool {
        self.anchor_x < 0 || self.anchor_y < 0
    }

    /// `EESMArea::ContainsTile` (005a9ea0): kind 0 the rectangle, bounds included
    /// (`GERectangle::Contains` lle:10003c05 refuses only a point below a low bound or above a
    /// high one); kind 1 a tile not below zero in the
    /// anchor's land or water area; kind 2 a tile the kept hull of a town holding the anchor
    /// holds ([`in_anchor_town`]); any other kind holds nothing.
    pub(super) fn contains_tile(&self, world: &World<'_>, (x, y): (i32, i32)) -> bool {
        let inside = match self.kind {
            2 => in_anchor_town(world, (self.anchor_x, self.anchor_y), (x, y)),
            0 => (self.x_min..=self.x_max).contains(&x) && (self.y_min..=self.y_max).contains(&y),
            1 => {
                x >= 0
                    && y >= 0
                    && area_id(world, (self.anchor_x, self.anchor_y)) == area_id(world, (x, y))
            }
            _ => false,
        };
        assert!(!inside || self.kind <= 2, "only the three kinds hold tiles");
        assert!(!inside || self.kind != 1 || (x >= 0 && y >= 0), "regions hold map tiles");
        inside
    }

    /// `EESMArea::ContainsUnit` (005a9e1d): an area with no anchor holds exactly the units off
    /// the map; one with a negative anchor (the built-in area 1) holds a unit whose tile
    /// (`+0x1c`, `+0x20`: its footprint's corner, -10000 off the map) equals, as floats, where
    /// it stood as a trigger took it off the map (`crate::stood`), so every unit no trigger took
    /// off and that is off the map itself; any other holds a unit whose tile it holds, which a
    /// unit off the map never is.
    pub(super) fn contains_unit(&self, world: &World<'_>, unit: &Unit) -> bool {
        if self.unset() {
            return unit.held;
        }
        if self.negative() {
            let tile = if unit.held { (UNSET, UNSET) } else { corner(world, unit) };
            return unit.stood.holds(tile);
        }
        let tile = if unit.held { (UNSET, UNSET) } else { corner(world, unit) };
        let inside = self.contains_tile(world, tile);
        assert!(!inside || !unit.held, "nobody off the map is in a placed area");
        inside
    }
}

/// A list of tiles being built in the tile storage.
#[derive(Clone, Copy, Debug, Default)]
struct List {
    count: u32,
}

impl Triggers<'_> {
    fn push_tile(&mut self, list: &mut List, tile: (i32, i32)) {
        let most = self.storage.tiles.len();
        let at = crate::room::place("tiles of a placement", crate::map::index(list.count), most);
        self.storage.tiles[at] = pack(tile);
        list.count += 1;
        assert!(crate::map::index(list.count) <= self.storage.tiles.len(), "in the storage");
    }

    /// `EESMArea::GetTiles` (005aa1e1) for area `index`, appended (005aa1e1..005aa3bc, read
    /// from the disassembly). The area keeps its list (`+0x44`) and when it was last used
    /// (`+0x60`, the physics tick `DAT_00919774+0x80`): a list that is not empty and was used
    /// within the last 3000 ticks is given again; otherwise it is built again, and in either
    /// case the use is stamped. Building does not clear the list:
    ///
    /// - kind 0 appends the rectangle's map tiles, x from least to greatest and for each x every
    ///   y, so a rectangle listed again after a long wait lists its tiles twice, then three
    ///   times ([`Area::listings`]), and every draw over the list ranges over all of them;
    /// - kind 1 builds every tile of the anchor's area afresh, as
    ///   `U2DSparseArrayPointContainer::BuildPointList` (`Low-Level Engine.dll` 1005fc87, which
    ///   clears the list first) walks it: its rows by x from the greatest down (the headers
    ///   from the last), each row's runs of y upward (1005f9be); the same tiles every time;
    /// - kind 2 appends the tiles of every town holding the anchor (`crate::triggers::town_tiles`)
    ///   and, when the list is still empty, the anchor itself; the list is kept in the town
    ///   tiles storage, as the towns were when it was built;
    /// - any other kind lists nothing.
    ///
    /// The game stops on an area's tiles the port cannot keep.
    fn area_tiles(&mut self, index: u32, world: &World<'_>, list: &mut List) {
        let before = list.count;
        let listings = self.area_tiles_once(index, world, list);
        let area = self.storage.areas.get(crate::map::index(index)).copied();
        if let Some(area) = area.filter(|a| a.kind == 2) {
            self.kept_tiles(&area, list);
        }
        self.repeat_tiles(list, before, listings);
        assert!(list.count >= before, "only appended");
        assert!(listings >= 1, "listed once at least");
    }

    /// [`Self::area_tiles`] with a rectangle's tiles listed once and a town area's left where they
    /// are kept (`Area::kept`), brought up to date: how many times over the original's list holds
    /// a rectangle's, 1 for any other area.
    fn area_tiles_once(&mut self, index: u32, world: &World<'_>, list: &mut List) -> u32 {
        let Some(mut area) = self.storage.areas.get(crate::map::index(index)).copied() else {
            return 1;
        };
        let now = world.tick();
        let before = list.count;
        if area.kind == 1 {
            self.region_tiles(&area, world, list);
        } else if area.kind == 0 {
            self.rectangle_tiles(&area, world, list);
        }
        let held = match area.kind {
            0 => area.listings > 0 && list.count > before,
            2 => area.kept.count > 0,
            _ => true,
        };
        let stale = !held || now.wrapping_sub(area.listed_tick) >= KEEP_TICKS;
        area.listed_tick = now;
        if stale && area.kind == 0 && list.count > before {
            area.listings += 1;
        }
        self.storage.areas[crate::map::index(index)] = area;
        if stale && area.kind == 2 {
            self.list_towns(index, world);
        }
        assert!(list.count >= before, "only appended");
        assert!(area.listed_tick == now, "the use stamped");
        if area.kind == 0 { area.listings.max(1) } else { 1 }
    }

    /// Kind 0's rectangle: its map tiles, x from least to greatest and for each x every y.
    fn rectangle_tiles(&mut self, area: &Area, world: &World<'_>, list: &mut List) {
        let side = i32::try_from(world.map().side()).expect("a small map");
        let x_range = (area.x_min.max(0), area.x_max.min(side - 1));
        let y_range = (area.y_min.max(0), area.y_max.min(side - 1));
        let before = list.count;
        for x in x_range.0..=x_range.1 {
            for y in y_range.0..=y_range.1 {
                if world.map_tile((x, y)).is_some() {
                    self.push_tile(list, (x, y));
                }
            }
        }
        assert!(list.count >= before, "only appended");
        assert!(area.kind == 0, "a rectangle");
    }

    /// Kind 1's region: every tile of the anchor's land or water area, rows by x from the
    /// greatest down, each row's y upward; none when the anchor is in no area.
    fn region_tiles(&mut self, area: &Area, world: &World<'_>, list: &mut List) {
        let side = i32::try_from(world.map().side()).expect("a small map");
        let id = area_id(world, (area.anchor_x, area.anchor_y));
        if id == 0 {
            return;
        }
        let before = list.count;
        for x in (0..side).rev() {
            for y in 0..side {
                if world.map_tile((x, y)).is_some() && area_id(world, (x, y)) == id {
                    self.push_tile(list, (x, y));
                }
            }
        }
        assert!(list.count >= before, "only appended");
        assert!(area.kind == 1, "a region");
    }

    /// The rectangle's tiles listed from `from` repeated until there are `listings` of them.
    fn repeat_tiles(&mut self, list: &mut List, from: u32, listings: u32) {
        let once = list.count - from;
        for _ in 1..listings {
            if once == 0 {
                break;
            }
            let (held, most) = (crate::map::index(list.count), self.storage.tiles.len());
            assert!(
                held + crate::map::index(once) <= most,
                "the tiles of a placement are full: {held} held, {once} more, {most} fit"
            );
            let source = crate::map::index(from)..crate::map::index(from + once);
            self.storage.tiles.copy_within(source, held);
            list.count += once;
        }
        assert!(list.count >= from + once, "the first listing kept");
        assert!(crate::map::index(list.count) <= self.storage.tiles.len(), "in the storage");
    }

    /// A town area's kept list, appended.
    fn kept_tiles(&mut self, area: &Area, list: &mut List) {
        let first = crate::map::index(area.kept.first);
        let before = list.count;
        for at in first..first + crate::map::index(area.kept.count) {
            let tile = unpack(self.storage.town_tiles[at]);
            self.push_tile(list, tile);
        }
        assert!(list.count >= before, "only appended");
        assert!(area.kept.first + area.kept.count <= self.town_tiles_used, "a kept list");
    }

    /// Kind 2's list built again for area `index` (005aa267..005aa31b): the towns holding the
    /// anchor, each player's from the last player down to 1 and each one's towns from the last
    /// (`FUN_0040dda4`), are gathered, then their tiles appended from the last gathered back to
    /// the first, so player 1's first town first; an empty list then takes the anchor. The
    /// area's list is moved to the end of the storage's used words first, so it can grow there.
    fn list_towns(&mut self, index: u32, world: &World<'_>) {
        let area = self.storage.areas[crate::map::index(index)];
        let (first, count) = (area.kept.first, area.kept.count);
        let used = self.town_tiles_used;
        if count > 0 && first + count < used {
            let words =
                &mut self.storage.town_tiles[crate::map::index(first)..crate::map::index(used)];
            words.rotate_left(crate::map::index(count));
            for other in self.storage.areas.iter_mut() {
                if other.kept.count > 0 && other.kept.first > first {
                    other.kept.first -= count;
                }
            }
        }
        let start = used - count;
        let mut end = used;
        let anchor = (area.anchor_x, area.anchor_y);
        let mut towns = [(0u8, 0u8); crate::world::PLAYER_COUNT_MAX * crate::town_list::TOWNS_MAX];
        let mut found = 0usize;
        for player in (1..world.player_count()).rev() {
            for t in (0..world.town_list(player).towns().len()).rev() {
                if world.town_hull_holds(player, t, anchor) {
                    towns[found] = (player, u8::try_from(t).expect("a bounded list"));
                    found += 1;
                }
            }
        }
        for &(player, t) in towns[..found].iter().rev() {
            end = self.append_town(world, (player, usize::from(t)), end);
        }
        if end == start {
            end = self.append_kept(end, anchor);
        }
        self.town_tiles_used = end;
        self.storage.areas[crate::map::index(index)].kept =
            Span { first: start, count: end - start };
        assert!(end >= start, "the list only grows");
        assert!(crate::map::index(end) <= self.storage.town_tiles.len(), "in the storage");
    }

    /// Town `t` of `player`'s tiles appended to the town tiles storage at `end`
    /// (`EEAIArea::GetTiles` 004115eb); returns the new end.
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn append_town(&mut self, world: &World<'_>, (player, t): (u8, usize), mut end: u32) -> u32 {
        let towns = world.town_list(player);
        let mut vertices = [(0i32, 0i32); crate::town_list::TILES_MAX];
        let count = towns.vertices_into(towns.towns()[t].id, &mut vertices);
        let mut rows = super::town_tiles::Rows::new();
        super::town_tiles::trace_hull(&mut rows, &vertices[..count]);
        let start = end;
        rows.visit(&mut |tile| end = self.append_kept(end, tile));
        assert!(end >= start, "only appended");
        assert!(count <= crate::town_list::TILES_MAX, "a bounded hull");
        end
    }

    /// One tile appended to the town tiles storage at `end`; returns the new end. The game stops
    /// when the storage is full.
    fn append_kept(&mut self, end: u32, tile: (i32, i32)) -> u32 {
        let most = self.storage.town_tiles.len();
        let at = crate::room::place("tiles of the towns", crate::map::index(end), most);
        self.storage.town_tiles[at] = pack(tile);
        assert!(unpack(self.storage.town_tiles[at]) == tile || tile.0.abs() > 32_767, "packed");
        assert!(end < u32::MAX, "a bounded storage");
        end + 1
    }
}

impl Triggers<'_> {
    /// `EESMArea::GetTiles` (005aa1e1) into the tile storage from its start, as
    /// [`Triggers::area_tiles`] lists them; returns how many.
    pub(super) fn list_area_tiles(&mut self, index: u32, world: &World<'_>) -> u32 {
        let mut list = List::default();
        self.area_tiles(index, world, &mut list);
        assert!(crate::map::index(list.count) <= self.storage.tiles.len(), "in the storage");
        assert!(list.count == 0 || crate::map::index(index) < self.storage.areas.len());
        list.count
    }

    /// `RandomShuffle_0042f21c` over the first `count` listed tiles: each from the second
    /// swapped with the tile a draw `U(0, k)` names at or before it, `count − 1` draws.
    pub(super) fn shuffle_tiles(&mut self, count: u32, world: &mut World<'_>) {
        assert!(crate::map::index(count) <= self.storage.tiles.len(), "tiles within the list");
        for k in 1..count {
            let drawn = world.random_integer(0, k);
            assert!(drawn <= k, "at or before the tile");
            self.storage.tiles.swap(crate::map::index(k), crate::map::index(drawn));
        }
    }

    /// The listed tile at `at`.
    pub(super) fn listed_tile(&self, at: u32) -> (i32, i32) {
        assert!(crate::map::index(at) < self.storage.tiles.len(), "a listed tile");
        unpack(self.storage.tiles[crate::map::index(at)])
    }

    /// One tile drawn from an area's list (`GetTiles`, then `RandomIntInRange(0, n − 1)`, which
    /// the original draws even for an empty list), as object kind 6 picks its goal; `None` for
    /// an empty list. The tile is found without writing out a rectangle's repeats, so a list of
    /// any length serves, and without copying a town area's.
    pub(super) fn area_tile_drawn(
        &mut self,
        index: u32,
        world: &mut World<'_>,
    ) -> Option<(u16, u16)> {
        let mut list = List::default();
        let listings = self.area_tiles_once(index, world, &mut list);
        let kept = self.storage.areas.get(crate::map::index(index)).filter(|a| a.kind == 2);
        let kept = kept.map(|a| a.kept);
        let once = kept.map_or(list.count, |k| k.count);
        let count = once.checked_mul(listings).expect("a list the original's memory held");
        let drawn = super::effects::draw_range(world, 0, count.wrapping_sub(1));
        let at = u32::try_from(drawn).ok().filter(|at| *at < count)? % once;
        let packed = match kept {
            Some(kept) => self.storage.town_tiles[crate::map::index(kept.first + at)],
            None => self.storage.tiles[crate::map::index(at)],
        };
        let (x, y) = unpack(packed);
        assert!(at < once, "a listed tile");
        Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
    }
}

/// `CanPlaceBuildingOnRect_0062e940` with no player (`PickTargetPoint` passes 0): the placement
/// test (`crate::placement_test`) on every tile of the `size` square at `corner`. With no
/// player every unit not ruled out by `World::never_in_the_way` stays in the way.
fn can_place_square(world: &World<'_>, class: u16, corner: (i32, i32), size: i32) -> bool {
    assert!((1..=16).contains(&size), "a footprint");
    let placer = world.placer(None, false);
    assert!(placer.player.is_none() && !placer.explores, "no one places");
    world.can_place_rect(&placer, class, corner, (size, size))
}

/// Whether a tile around the `size` square at `corner`, or under it, is on the map and not
/// water: the docks' test.
fn touches_land(world: &World<'_>, corner: (i32, i32), size: i32) -> bool {
    for x in corner.0 - 1..=corner.0 + size {
        for y in corner.1 - 1..=corner.1 + size {
            let land = world.map_tile((x, y)).is_some_and(|t| {
                t.class != TILE_CLASS_DEEP_WATER && t.class != TILE_CLASS_SHALLOW_WATER
            });
            if land {
                return true;
            }
        }
    }
    assert!(size >= 1, "a footprint");
    false
}

/// The tiles within `radius` of `center` (`FUN_00635288`): with a radius of 1 or less the tile
/// holding it; else each tile whose side or corner nearest the center (its near edge on each
/// axis) lies within the radius, x outer, y inner.
pub(crate) fn disk(center: (f32, f32), radius: f32, visit: &mut dyn FnMut((i32, i32))) {
    assert!(radius.is_finite() && radius < 4096.0, "a sight or a range");
    #[allow(clippy::cast_possible_truncation, reason = "small coordinates")]
    let floor = |v: f32| libm_floor(v) as i32;
    if radius <= 1.0 {
        visit((floor(center.0), floor(center.1)));
        return;
    }
    let squared = f64::from(radius * radius);
    let (x0, x1) = (floor(center.0 - radius), floor(center.0 + radius));
    let (y0, y1) = (floor(center.1 - radius), floor(center.1 + radius));
    for x in x0..=x1 {
        for y in y0..=y1 {
            #[allow(clippy::cast_precision_loss, reason = "small coordinates")]
            let near = |at: i32, c: f32| if at as f32 + 0.5 < c { at + 1 } else { at };
            let (dx, dy) = (
                f64::from(center.0) - f64::from(near(x, center.0)),
                f64::from(center.1) - f64::from(near(y, center.1)),
            );
            if dy * dy + dx * dx <= squared {
                visit((x, y));
            }
        }
    }
    assert!(x0 <= x1 && y0 <= y1, "a square around the center");
}

/// [`disk`], for an airplane's cruise altitude in a turn (`crate::airplane`).
pub(crate) fn tile_disk(center: (f32, f32), radius: f32, visit: &mut dyn FnMut((i32, i32))) {
    assert!(center.0.is_finite() && center.1.is_finite(), "a centre");
    disk(center, radius, visit);
}

/// [`disk`], for the module's tests.
#[cfg(test)]
pub(super) fn disk_for_tests(center: (f32, f32), radius: f32, visit: &mut dyn FnMut((i32, i32))) {
    disk(center, radius, visit);
}

/// The floor of a small value, as the original rounds and then steps down.
fn libm_floor(value: f32) -> f32 {
    #[allow(clippy::cast_possible_truncation, reason = "small coordinates")]
    let truncated = value as i32;
    #[allow(clippy::cast_precision_loss, reason = "small coordinates")]
    let floor = if (truncated as f32) > value { truncated - 1 } else { truncated };
    assert!(value.abs() < 1.0e7, "a coordinate");
    #[allow(clippy::cast_precision_loss, reason = "small coordinates")]
    let result = floor as f32;
    result
}

/// The squared distance from a unit to the centre of tile `point` (`FUN_006310b7` →
/// `FUN_00630fa2`): from its anchor tile's centre for a footprint of one tile; for a larger
/// one the least over its footprint's tile centres, each at the ground's height there, with the
/// point at height 0, as the original measures it.
fn distance_squared(world: &World<'_>, unit: &Unit, point: (i32, i32)) -> f32 {
    let ((ax, ay), size) = super::conditions::anchor(world, unit);
    let (px, py) = (f64::from(point.0) + 0.5, f64::from(point.1) + 0.5);
    let mut best = f32::MAX;
    for x in ax..ax + size {
        for y in ay..ay + size {
            let (cx, cy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            #[allow(clippy::cast_possible_truncation, reason = "a tile centre")]
            let height = if size < 2 {
                0.0
            } else {
                world.map().height_at(cx as f32, cy as f32).map_or(0.0, f64::from)
            };
            let squared = (cx - px) * (cx - px) + (cy - py) * (cy - py) + height * height;
            #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the original")]
            let squared = squared as f32;
            best = if squared < best { squared } else { best };
        }
    }
    assert!(best >= 0.0, "a squared distance");
    assert!(size >= 1, "a footprint");
    best
}

impl Triggers<'_> {
    /// `IsAnyUnitNearPoint_005b5af3` over the `listed` units of the nearby list: whether one is
    /// near tile `point`, by mode 0 its sight, 2 two tiles squared, against the squared
    /// distance to the tile's centre; by mode 1 the ground at the tile is in its weapon's range
    /// (`EEComplexUnit::IsLocationInWeaponRange` 005f0e42, [`World::ground_in_range`]: the
    /// squared tile distance from its own tile within the range squared, or a shell's arc),
    /// asked only of a complex unit (`+0x30`; a simple one never is); any other mode never.
    pub(super) fn near_point(
        &self,
        listed: u32,
        world: &World<'_>,
        point: (i32, i32),
        mode: u32,
    ) -> bool {
        assert!(crate::map::index(listed) <= self.storage.nearby.len(), "a list within its pool");
        for at in 0..listed {
            let slot = self.storage.nearby[crate::map::index(at)];
            let unit = world.units()[crate::map::index(slot)];
            let kind = world.kind(unit.owner, unit.class);
            let distance = f64::from(distance_squared(world, &unit, point));
            let reach = match mode {
                0 => f64::from(kind.line_of_sight) * f64::from(kind.line_of_sight),
                1 => {
                    // The trigger's tiles are the map's; one past a word is never in range.
                    let ground = u16::try_from(point.0).ok().zip(u16::try_from(point.1).ok());
                    let complex = unit.alive && world.made_complex(unit.class);
                    if complex && ground.is_some_and(|tile| world.ground_in_range(slot, tile)) {
                        return true;
                    }
                    continue;
                }
                2 => f64::from(NEAR_SQUARED),
                _ => -1.0,
            };
            if distance <= reach {
                return true;
            }
        }
        assert!(crate::map::index(listed) <= self.storage.nearby.len(), "listed nearby");
        false
    }

    /// The proximity object's units for a placement, into the nearby list, and whether the
    /// object holds: one testing selection with units listed as it stands (`+0x7c`), any other
    /// resolved, with its draws and with whatever proximity test it makes itself.
    fn near_members(&mut self, near: u32, world: &mut World<'_>) -> (bool, u32) {
        assert!(crate::map::index(near) < self.storage.objects.len(), "an object of the storage");
        let other = self.storage.objects[crate::map::index(near)];
        let (holds, listed) =
            if other.selection_test != 0 && other.frozen && other.members.count > 0 {
                (true, self.members_in_world::<1>(near, world))
            } else {
                self.resolve_near::<1>(near, world)
            };
        assert!(crate::map::index(listed) <= self.storage.nearby.len(), "listed nearby");
        (holds, listed)
    }

    /// The tiles near the proximity object's units, member after member, when that object holds
    /// (`PickTargetPoint_005b65a5` goes on only when its `Resolve` does): mode 0 the disk of
    /// its sight, 1 of its range (from the anchor tile's corner), 2 the ring around its
    /// footprint, sides then corners, corners between walls left out.
    fn near_tiles(&mut self, mode: u32, near: u32, world: &mut World<'_>, list: &mut List) {
        assert!(crate::map::index(near) < self.storage.objects.len(), "an object of the storage");
        let (holds, listed) = self.near_members(near, world);
        if !holds {
            return;
        }
        let mut ring = Ring::new();
        for at in 0..listed {
            let unit = world.units()[crate::map::index(self.storage.nearby[crate::map::index(at)])];
            if !unit.alive || unit.hit_points == 0 {
                continue;
            }
            let (anchor, size) = super::conditions::anchor(world, &unit);
            let kind = world.kind(unit.owner, unit.class);
            #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
            let corner = (anchor.0 as f32, anchor.1 as f32);
            let radius = match mode {
                0 => kind.line_of_sight,
                1 => kind.range,
                _ => 0.0,
            };
            if mode == 2 {
                world.ring(anchor, size, true, &mut ring);
                for tile in ring.tiles() {
                    self.push_tile(list, *tile);
                }
            } else if mode <= 1 && radius > 0.0 {
                disk(corner, radius, &mut |tile| self.push_tile(list, tile));
            }
        }
        assert!(listed <= u32::try_from(self.storage.nearby.len()).unwrap_or(u32::MAX));
    }

    /// The tiles a region's "not in area" listing adds (the original's walk over the map's
    /// diamond, `(c + i, c + h − i)` and the tile after it): every one for an area with no
    /// anchor or a region, whose test against an empty list always passes; for a rectangle
    /// only tiles right of its right side and left of its left at once, which is none, as
    /// the original compares **[sure: the disassembly at 005b6861]**.
    fn outside_tiles(&mut self, area: &Area, world: &World<'_>, list: &mut List) {
        let (width, height) = world.map().dimensions();
        let (width, height) =
            (i32::try_from(width).expect("small"), i32::try_from(height).expect("small"));
        let adds = |(x, y): (i32, i32)| {
            area.unset()
                || area.kind != 0
                || (area.x_max < x && x < area.x_min && area.y_max < y && y < area.y_min)
        };
        for c in 0..width {
            for i in 0..height {
                let (x, y) = (c + i, c + height - i);
                for tile in [(x, y), (x + 1, y)] {
                    if adds(tile) {
                        self.push_tile(list, tile);
                    }
                }
            }
        }
        assert!(width > 0 && height > 0, "a map");
    }

    /// The listing branch: the area's tiles, the tiles near the proximity object's units, and
    /// their meeting. Returns whether an "in area" test met an area with no anchor, which
    /// places at the unset point (after the proximity part has drawn what it draws).
    fn listed_tiles(&mut self, object: &Object, world: &mut World<'_>, list: &mut List) -> bool {
        let area = self.storage.areas.get(crate::map::index(object.area)).copied();
        let mut unset = false;
        if let Some(area) = area {
            match object.area_test {
                1 if area.unset() => unset = true,
                1 if !area.negative() => self.area_tiles(object.area, world, list),
                2 => {
                    if !area.unset() && area.kind != 0 {
                        self.area_tiles(object.area, world, list);
                    }
                    self.outside_tiles(&area, world, list);
                }
                _ => {}
            }
        }
        let area_count = list.count;
        let near = object.proximity_object;
        if object.proximity_test != 0 && crate::map::index(near) < self.storage.objects.len() {
            self.near_tiles(object.proximity_mode, near, world, list);
        }
        if object.area_test == 0 && object.proximity_test == 0 {
            list.count = 0;
        } else if object.area_test != 0 && object.proximity_test != 0 {
            // The tiles near the units are only asked about, so their order is free: sorted, a
            // long list of either is no wait.
            let range = crate::map::index(area_count)..crate::map::index(list.count);
            self.storage.tiles[range.clone()].sort_unstable();
            let mut kept = 0u32;
            for at in 0..area_count {
                let tile = self.storage.tiles[crate::map::index(at)];
                if self.storage.tiles[range.clone()].binary_search(&tile).is_ok() {
                    self.storage.tiles[crate::map::index(kept)] = tile;
                    kept += 1;
                }
            }
            list.count = kept;
        }
        assert!(object.area_test != 0 || area_count == 0, "no area, no area tiles");
        unset
    }

    /// The random branch: 25 tiles drawn over the map's diamond (`a` in `0..w`, `b` in `0..h`,
    /// the tile `(a + b, h + b − a)`), each kept unless the area holds it (a "not in area"
    /// test) or the proximity object's units are near it (a "not near" test, the object
    /// resolved once first).
    fn random_tiles(&mut self, object: &Object, world: &mut World<'_>, list: &mut List) {
        let area = self.storage.areas.get(crate::map::index(object.area)).copied();
        let near = object.proximity_object;
        let near_tested =
            object.proximity_test == 2 && crate::map::index(near) < self.storage.objects.len();
        let listed = if near_tested { self.near_members(near, world).1 } else { 0 };
        let (width, height) = world.map().dimensions();
        for _ in 0..RANDOM_TRIES {
            let a = i32::try_from(world.random_integer(0, width - 1)).expect("small");
            let b = i32::try_from(world.random_integer(0, height - 1)).expect("small");
            let tile = (a + b, i32::try_from(height).expect("small") + b - a);
            let mut keep = true;
            if object.area_test == 2 && area.is_some_and(|a| a.contains_tile(world, tile)) {
                keep = false;
            }
            if near_tested && self.near_point(listed, world, tile, object.proximity_mode) {
                keep = false;
            }
            if keep {
                self.push_tile(list, tile);
            }
        }
        assert!(list.count <= RANDOM_TRIES || list.count > 0, "at most the tries");
    }

    /// The listed tiles shuffled (`RandomShuffle_0042f21c`: each from the second swapped with
    /// a draw at or before it) and walked for the first where a `class` footprint fits with its
    /// low corner there; a larger footprint also needs its far corner listed, and the classes
    /// that touch land a tile of land around them.
    fn first_fit(&mut self, class: u16, count: u32, world: &mut World<'_>) -> Option<Placed> {
        assert!(crate::map::index(count) <= self.storage.tiles.len(), "tiles within the list");
        self.shuffle_tiles(count, world);
        let size = i32::try_from(world.rules.classes[usize::from(class)].tile_size.clamp(1, 16))
            .expect("small");
        let listed = &self.storage.tiles[..crate::map::index(count)];
        for packed in listed {
            let tile = unpack(*packed);
            if !can_place_square(world, class, tile, size) {
                continue;
            }
            if size == 1 {
                return Some(Placed::Tile(tile));
            }
            let far = pack((tile.0 + size - 1, tile.1 + size - 1));
            let written = listed.contains(&far);
            let mut found = written;
            if (found && class == TOUCHES_LAND) || class == TOUCHES_LAND_ALWAYS {
                found = touches_land(world, tile, size);
            }
            if found {
                return Some(if written { Placed::Tile(tile) } else { Placed::Kept });
            }
        }
        assert!(size >= 1, "a footprint");
        None
    }

    /// `PickTargetPoint_005b65a5` for `object` (as given, so a caller may lend it another area)
    /// and a unit of `class`: the random branch for a "not in area" test (when `retry`) or a
    /// "not near" one, else the listing branch; `None` when nothing fits. A failed random
    /// branch asked with `retry` tries once more without it.
    pub(super) fn pick_target_point(
        &mut self,
        object: &Object,
        class: u16,
        retry: bool,
        world: &mut World<'_>,
    ) -> Option<Placed> {
        assert!(world.rules.classes.get(usize::from(class)).is_some(), "a class of the rules");
        let area = self.storage.areas.get(crate::map::index(object.area)).is_some();
        let near = crate::map::index(object.proximity_object) < self.storage.objects.len();
        let mut retrying = retry;
        for _ in 0..2 {
            let random =
                (retrying && object.area_test == 2 && area) || (object.proximity_test == 2 && near);
            let mut list = List::default();
            let unset = if random {
                self.random_tiles(object, world, &mut list);
                false
            } else {
                self.listed_tiles(object, world, &mut list)
            };
            if unset {
                return Some(Placed::Unset);
            }
            let placed = self.first_fit(class, list.count, world);
            if placed.is_some() || !(retrying && random) {
                return placed;
            }
            retrying = false;
        }
        assert!(!retrying, "the second pass does not retry");
        None
    }
}

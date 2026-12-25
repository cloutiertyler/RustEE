//! The build manager's shore search (`notes/computer_players.md` 3.3.5): the shore list its
//! first update makes (`FirstTickPlan` 00465e4f), the Dock and Navy Yard search that walks it
//! (`FindShoreSite` 00466c95) with the placement test's shore half (`PlacementTest` 004686e0),
//! and the foundation a shore building is laid as.
//!
//! - **The list** **[sure for the flow]**: the largest water area (`FindLargestAreaOfKind(2)`
//!   00425db0), when it touches the base's area, gives those tiles of its list (`+0x68`, its
//!   shore tiles: a neighbour neither water nor cliff, `World::on_shore_list`) next to that area
//!   (`GetTilesNextToArea` 004218cb with `IsNextToArea` 004264bc); each adds the tiles of its
//!   ring of radius 1, the whole is sorted and made unique, tiles whose class is not deep (1)
//!   or shallow (10) water are dropped, and the rest are sorted by distance to the base
//!   (`StdSort_Stride8_0046935a`; [`nearest_first`] for the ties). The original keeps the list
//!   from the first build tick; the port derives it again from the map and the base, which
//!   never change in play **[port]**.
//! - **The search**: the first listed tile whose squared distance from every Dock and Navy
//!   Yard of the player is above 75 (`FUN_0048d795`, `FUN_00469251`: `IntPointSquaredDistance
//!   <= 75.0` is near) that passes the placement test, with a citizen to build it.
//! - **The test** for a shore building (no spacing, strict): every tile of the footprint
//!   placeable (`CanPlaceBuildingOnRect` 0062e940, as for every building: explored, a tile class
//!   the class enters, nothing that stays in the way), a tile of the ring around it in the base's land group **[sure, read 2026-12-03]**:
//!   `FindShoreSite` passes `GetAreaBodyId_00425f9f(base, 2)` (the path area's `+0x86`,
//!   shallows included, `World::body_at`), and 004686e0 looks for that group in the
//!   footprint's four sides (`FUN_00630b90`), then its four corners (`FUN_00631236` with 1),
//!   with `FUN_00469afc`; together they are the ring, so the ring decides. A tile off the map has
//!   group 0, as the base would in no path area,
//!   and around the footprint one unbroken run
//!   of at least three tiles a fishing boat cannot enter, the rest open to it; then the
//!   keep-outs every strict test meets but the towns' (`spots::shore_keep_outs`: the threat
//!   test, off an island map the zone (a choke point), the hill, the Airports' runway ends,
//!   and off an island map the gates within 4.0).

use super::Computer;
use crate::world::World;

/// Shore tiles the list keeps (port-only bound; the original's vector grows). The longest list
/// of the user's 51 saved games holds 17,225.
pub(super) const SHORE_MAX: usize = 32_768;
/// A Dock or Navy Yard this near (squared tiles, `FUN_00469251` with 75.0) rules a tile out.
const SHORE_SPACING_SQUARED: i64 = 75;
/// The fishing boat whose passage the shore test keeps open (`PlacementTest`: class 0x6c).
const FISHING_BOAT: u16 = 0x6c;
/// The run of closed tiles a shore building's edge needs (`local_10 < 3` fails).
const SHORE_RUN_LEAST: u32 = 3;
const _: () = assert!(SHORE_MAX <= u16::MAX as usize, "a count that fits");

/// A list of shore tiles, packed `x << 16 | y`.
pub(super) struct Shore {
    tiles: [u32; SHORE_MAX],
    count: usize,
}

/// Words of a bit for every tile of the widest map.
const SEEN_WORDS: usize = (crate::map::SIDE_MAX * crate::map::SIDE_MAX / 64) as usize;

/// How far along either axis a tile within [`SHORE_SPACING_SQUARED`] can lie.
const SHORE_SPACING: i64 = 8;
const _: () = assert!(SHORE_SPACING * SHORE_SPACING <= SHORE_SPACING_SQUARED);
const _: () = assert!((SHORE_SPACING + 1) * (SHORE_SPACING + 1) > SHORE_SPACING_SQUARED);

/// A set of tiles, a bit each. The list uses it for the tiles already listed (a shore tile is met
/// once for each neighbour it has on the list, and only the first time counts), the search for
/// those too near a yard.
struct Seen([u64; SEEN_WORDS]);

impl Seen {
    /// Whether `tile` is met for the first time.
    fn first(&mut self, tile: (u32, u32)) -> bool {
        assert!(tile.0 < crate::map::SIDE_MAX && tile.1 < crate::map::SIDE_MAX, "on the grid");
        let at = tile.0 * crate::map::SIDE_MAX + tile.1;
        let (word, bit) = (&mut self.0[crate::map::index(at / 64)], 1u64 << (at % 64));
        let first = *word & bit == 0;
        *word |= bit;
        assert!(*word & bit != 0, "met");
        first
    }

    /// Whether `tile` has been met.
    fn met(&self, tile: (u32, u32)) -> bool {
        assert!(tile.0 < crate::map::SIDE_MAX && tile.1 < crate::map::SIDE_MAX, "on the grid");
        let at = tile.0 * crate::map::SIDE_MAX + tile.1;
        self.0[crate::map::index(at / 64)] & (1u64 << (at % 64)) != 0
    }

    /// Meets every tile too near a yard cornered at `yard` ([`SHORE_SPACING_SQUARED`]).
    fn rule_out_near(&mut self, yard: (u32, u32)) {
        assert!(yard.0 < crate::map::SIDE_MAX && yard.1 < crate::map::SIDE_MAX, "on the grid");
        let grid = 0..i64::from(crate::map::SIDE_MAX);
        for dx in -SHORE_SPACING..=SHORE_SPACING {
            for dy in -SHORE_SPACING..=SHORE_SPACING {
                let (x, y) = (i64::from(yard.0) + dx, i64::from(yard.1) + dy);
                let near = dx * dx + dy * dy <= SHORE_SPACING_SQUARED;
                if near && grid.contains(&x) && grid.contains(&y) {
                    let tile = (u32::try_from(x).expect("on it"), u32::try_from(y).expect("on it"));
                    self.first(tile);
                }
            }
        }
        assert!(self.met(yard), "its own tile");
    }
}

impl Shore {
    /// The listed tiles, nearest the base first.
    pub(super) fn tiles(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        assert!(self.count <= SHORE_MAX, "a bounded list");
        self.tiles[..self.count].iter().map(|t| (t >> 16, t & 0xffff))
    }

    /// Adds `tile`, not listed yet. The game stops when the list is full.
    fn push(&mut self, tile: (u32, u32)) {
        assert!(tile.0 <= 0xffff && tile.1 <= 0xffff, "a tile of the map");
        let packed = tile.0 << 16 | tile.1;
        crate::room::push("tiles of the shore", &mut self.tiles, &mut self.count, packed);
        assert!(self.count <= SHORE_MAX, "a bounded list");
    }
}

/// Whether `tile` is water to the shore list: deep (1) or shallow (10).
fn water(world: &World<'_>, (x, y): (u32, u32)) -> bool {
    let class = world.map().tile(x, y).filter(|t| t.on_map).map(|t| t.class);
    let water = matches!(
        class,
        Some(crate::map::TILE_CLASS_DEEP_WATER | crate::map::TILE_CLASS_SHALLOW_WATER)
    );
    assert!(!water || class.is_some(), "a tile of the map");
    water
}

/// The tiles of the ring of radius 1 around `(x, y)` on the grid.
fn ring(world: &World<'_>, (x, y): (u32, u32), visit: &mut dyn FnMut((u32, u32))) {
    let side = i64::from(world.map().side());
    for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
        let (nx, ny) = (i64::from(x) + dx, i64::from(y) + dy);
        if (0..side).contains(&nx) && (0..side).contains(&ny) {
            visit((u32::try_from(nx).expect("on the grid"), u32::try_from(ny).expect("on it")));
        }
    }
    assert!(side > 0, "a map");
}

/// `IsNextToArea` (004264bc): the tile is in `area`, or its area touches `area` and a tile of
/// its ring lies in it.
fn next_to(world: &World<'_>, tile: (u32, u32), area: u16) -> bool {
    let own = world.area_at(tile);
    if own == area {
        return true;
    }
    if own == 0 || !world.continents().adjacent(own, area) {
        return false;
    }
    let mut found = false;
    ring(world, tile, &mut |n| found |= world.area_at(n) == area);
    assert!(area != 0 || !found, "no tile lies in area 0 to be next to");
    found
}

/// The largest water area (`FindLargestAreaOfKind(2)` 00425db0), scanned from the last id
/// down, the first of the most tiles kept **[sure: 00425db0 walks the manager's `+0x40` from
/// its last entry and replaces only on `best+0x1c < candidate+0x1c`]**.
fn largest_water(world: &World<'_>) -> Option<u16> {
    let continents = world.continents();
    let mut best: Option<(u16, u32)> = None;
    for id in (1..=continents.count()).rev() {
        let Some(area) = continents.area(id) else { continue };
        if area.kind == crate::continents::WATER && best.is_none_or(|(_, t)| area.tiles > t) {
            best = Some((id, area.tiles));
        }
    }
    assert!(best.is_none_or(|(id, _)| id >= 1), "an area id");
    best.map(|(id, _)| id)
}

/// The low and high corners of the tiles of area `sea` that can have a tile of area `home` in
/// their ring: the sea's bounds where they meet the home's, a tile wider. They may not meet (the
/// low corner then lies past the high one).
fn shared_bounds(world: &World<'_>, sea: u16, home: u16) -> ((u32, u32), (u32, u32)) {
    let bounds = |id| {
        let found = world.continents().area(id).expect("a labelled area").bounds;
        ((u32::from(found.0), u32::from(found.1)), (u32::from(found.2), u32::from(found.3)))
    };
    let ((sea_low, sea_high), (home_low, home_high)) = (bounds(sea), bounds(home));
    let low = |sea: u32, home: u32| sea.max(home.saturating_sub(1));
    let high = |sea: u32, home: u32| sea.min(home + 1);
    let corners = (
        (low(sea_low.0, home_low.0), low(sea_low.1, home_low.1)),
        (high(sea_high.0, home_high.0), high(sea_high.1, home_high.1)),
    );
    assert!(corners.0.0 >= sea_low.0 && corners.0.1 >= sea_low.1, "inside the sea's bounds");
    assert!(corners.1.0 <= sea_high.0 && corners.1.1 <= sea_high.1, "inside the sea's bounds");
    corners
}

/// The shore list (`FirstTickPlan` 00465e4f) around `base`, nearest first: empty when the
/// base has no area or the largest water area does not touch it.
pub(super) fn shore_list(world: &World<'_>, base: (u32, u32)) -> Shore {
    #[allow(clippy::large_stack_arrays, reason = "the list, once a search")]
    let mut shore = Shore { tiles: [0; SHORE_MAX], count: 0 };
    let side = world.map().side();
    let home = if base.0 < side && base.1 < side { world.area_at(base) } else { 0 };
    let Some(sea) = largest_water(world).filter(|_| home != 0) else { return shore };
    if !world.continents().adjacent(sea, home) {
        return shore;
    }
    let (low, high) = shared_bounds(world, sea, home);
    #[allow(clippy::large_stack_arrays, reason = "a bit a tile, once a search")]
    let mut seen = Seen([0; SEEN_WORDS]);
    for x in low.0..=high.0 {
        for y in low.1..=high.1 {
            // The sea's tile list (`+0x68`) holds its shore tiles alone (004235f0).
            let listed =
                world.area_at((x, y)) == sea && world.on_shore_list((signed(x), signed(y)));
            if !listed || !next_to(world, (x, y), home) {
                continue;
            }
            let mut list = |tile| {
                if seen.first(tile) {
                    shore.push(tile);
                }
            };
            list((x, y));
            ring(world, (x, y), &mut list);
        }
    }
    shore.tiles[..shore.count].sort_unstable();
    let mut kept = 0usize;
    for at in 0..shore.count {
        let tile = (shore.tiles[at] >> 16, shore.tiles[at] & 0xffff);
        if water(world, tile) {
            shore.tiles[kept] = shore.tiles[at];
            kept += 1;
        }
    }
    shore.count = kept;
    nearest_first(&mut shore.tiles[..kept], base);
    assert!(shore.count <= SHORE_MAX, "a bounded list");
    assert!(shore.tiles().all(|t| water(world, t)), "water only");
    shore
}

/// Puts the packed `tiles`, each listed once, in the list's order: by squared distance to
/// `base`, ties where the library's sort leaves them (`StdSort_Stride8_0046935a` with 00608d31)
/// after the first sort's order, a row at a time with the greatest x first
/// (`StdSort_Stride8_00417420` with `IntPointCompareYThenX_00417aa4`: a lower y, or the same y
/// and a higher x, comes first) **[sure]**.
fn nearest_first(tiles: &mut [u32], base: (u32, u32)) {
    assert!(tiles.len() <= SHORE_MAX, "the list's tiles");
    tiles.sort_unstable_by_key(|t| (t & 0xffff, core::cmp::Reverse(t >> 16)));
    let distance = |t: &u32| {
        let dx = i64::from(t >> 16) - i64::from(base.0);
        let dy = i64::from(t & 0xffff) - i64::from(base.1);
        dx * dx + dy * dy
    };
    crate::stl_sort::sort(tiles, &|a, b| distance(a) < distance(b));
    assert!(tiles.windows(2).all(|w| distance(&w[0]) <= distance(&w[1])), "nearest first");
}

/// The tiles around the `size` square at `corner`, walked as `PlacementTest` lists them: from
/// the corner's diagonal neighbour down the near column, along the far row, up the far column
/// and back along the near row; `None` for a tile off the grid.
pub(super) fn perimeter(corner: (u32, u32), size: u32, visit: &mut dyn FnMut(Option<(u32, u32)>)) {
    assert!((1..=16).contains(&size), "a footprint");
    let (mut x, mut y) = (i64::from(corner.0) - 1, i64::from(corner.1) - 1);
    let mut emit = |x: i64, y: i64| {
        visit(u32::try_from(x).ok().zip(u32::try_from(y).ok()));
    };
    emit(x, y);
    let steps = i64::from(size) + 1;
    for (dx, dy, count) in [(0, 1, steps), (1, 0, steps), (0, -1, steps), (-1, 0, steps - 1)] {
        for _ in 0..count {
            (x, y) = (x + dx, y + dy);
            emit(x, y);
        }
    }
    assert!(x == i64::from(corner.0) && y == i64::from(corner.1) - 1, "back beside the start");
}

/// A tile coordinate as the original's signed word (every map is under 512 tiles).
fn signed(at: u32) -> i32 {
    let value = i32::try_from(at).unwrap_or(i32::MAX);
    assert!(value >= 0, "a coordinate is never negative");
    assert!(i64::from(value) == i64::from(at) || at > 0x7fff_ffff, "the same number");
    value
}

/// The shore half of `PlacementTest` (004686e0, no spacing, strict) for a `class` of `size`
/// with its corner at `tile`, laid by `player`, the base's land group being `home`. The footprint is
/// asked of the test every other site is (`CanPlaceBuildingOnRect_0062e940`, `World::can_place_rect`):
/// the player has explored each tile, and what never stands in the way (most map ambients) or
/// moves aside does not refuse it (`FUN_0062e5d2`).
fn shore_test(
    world: &World<'_>,
    (player, class): (u8, u16),
    tile: (u32, u32),
    (size, home): (u32, u16),
) -> bool {
    if !super::tower_sites::rect_placeable(world, (player, class), tile, size) {
        return false;
    }
    let boat = world.rules.classes.get(usize::from(FISHING_BOAT)).filter(|c| c.present);
    let Some(boat) = boat else { return false };
    let open = |t: Option<(u32, u32)>| {
        t.and_then(|(x, y)| world.map().tile(x, y))
            .is_some_and(|t| t.on_map && boat.passes[usize::from(t.class)])
    };
    let group =
        |t: Option<(u32, u32)>| t.map_or(0, |(x, y)| world.body_at((signed(x), signed(y)), false));
    let (mut land, mut closed, mut turns, mut count) = (false, 0u32, 0u32, 0u32);
    let (mut first, mut last) = (None, None);
    perimeter(tile, size, &mut |t| {
        land |= group(t) == home;
        let shut = !open(t);
        closed += u32::from(shut);
        turns += u32::from(last == Some(false) && shut);
        first = first.or(Some(shut));
        last = Some(shut);
        count += 1;
    });
    // The walk is a circle: a run that wraps from the end to the start is one run.
    turns += u32::from(last == Some(false) && first == Some(true));
    let one_run = closed == count || turns == 1;
    assert!(count == 4 * size + 4, "the whole ring");
    assert!(closed <= count, "a part of the ring");
    land && one_run && closed >= SHORE_RUN_LEAST
}

impl super::Computers<'_> {
    /// `FindShoreSite` (00466c95): the first tile of the shore list far enough from the
    /// player's Docks and Navy Yards that passes the shore test, with a citizen to build it.
    pub(super) fn shore_site(
        &self,
        computer: &Computer,
        world: &World<'_>,
        class: u16,
    ) -> Option<(u16, u16)> {
        let player = computer.player;
        // The shore list is made round a set base only (`FirstTickPlan` 00465e4f).
        if !world.base_set(player) {
            return None;
        }
        let size = world.rules.classes.get(usize::from(class))?.tile_size.clamp(1, 16);
        let base = (signed(computer.base.0), signed(computer.base.1));
        let home = world.body_at(base, false);
        let shore = shore_list(world, computer.base);
        // The original asks every Dock and Navy Yard (00469251 over both lists), however many: a
        // computer player of the user's games has 34, most of them sites nobody builds.
        #[allow(clippy::large_stack_arrays, reason = "a bit a tile, once a search")]
        let mut near = Seen([0; SEEN_WORDS]);
        // Both classes from the player's list (`CountPlayerObjectsOfClass_006363cd`).
        for (listed, unit) in world.listed_classes(player) {
            if matches!(listed, super::build::DOCK | super::build::NAVY_YARD) {
                // The object's tile (`+0x1c`, `+0x20`): the footprint's low corner.
                near.rule_out_near(world.anchor(unit));
            }
        }
        for (x, y) in shore.tiles() {
            let tested =
                !near.met((x, y)) && shore_test(world, (player, class), (x, y), (size, home));
            let island = self.island_map();
            if tested && super::spots::shore_keep_outs(world, (player, island), (x, y), size) {
                // A tile that passes ends the search, with or without a builder.
                let site = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
                return self.nearest_builder(world, player, (site, class)).map(|_| site);
            }
        }
        assert!(size >= 1, "a footprint");
        None
    }
}

/// Lays a shore building's foundation at `tile` and sends `builder` to it, as `EEMBuildUnit`
/// does for a computer player (`PlaceBuilding` 0046580a): the unit can build (whether
/// its class produces the building is not asked, `World::place_building`), the player pays
/// now, and the site starts at one hit point. The world's own build order asks for dry, flat land (`Map::fits`), which a Dock's footprint
/// never is, so the shore search's own test stands for it here **[port]**.
pub(super) fn lay_shore_foundation(
    world: &mut World<'_>,
    (player, builder): (u8, u32),
    class: u16,
    tile: (u16, u16),
) -> bool {
    let Some(kind) = world.rules.classes.get(usize::from(class)).filter(|c| c.present).copied()
    else {
        return false;
    };
    let Some(tech) = crate::techs::find(world.rules.techs, kind.tech_id).copied() else {
        return false;
    };
    let Some(unit) = world.unit(builder).copied() else { return false };
    let can = world.class_of(&unit).work_rate > 0.0
        && tech.object == i32::from(class)
        && world.available(player, &tech);
    if !can
        || unit.owner != player
        || !world.pay_tech(player, &tech, &world.price(player, class, &tech))
    {
        return false;
    }
    let size = kind.tile_size.clamp(1, 16);
    #[allow(clippy::cast_precision_loss, reason = "a small footprint")]
    let half = size as f32 * 0.5;
    let centre = (f32::from(tile.0) + half, f32::from(tile.1) + half);
    let Ok(site) = world.spawn_foundation(player, class, centre) else { return false };
    world.place_foundation(player);
    super::build::send_to_site(world, builder, site);
    assert!(world.unit(site).is_some_and(|s| s.foundation), "a foundation");
    assert!(world.unit(site).is_some_and(|s| s.owner == player), "the player's own");
    true
}

#[cfg(test)]
mod tests {
    use super::perimeter;
    extern crate std;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Whether player 1 may lay a `class` over the one tile.
    fn free(world: &crate::world::World<'_>, class: u16, tile: (u32, u32)) -> bool {
        super::super::tower_sites::rect_placeable(world, (1, class), tile, 1)
    }

    /// `CanPlaceBuilding` (00638d96) asks for the tile's four neighbours in the map's table,
    /// which holds none off the diamond: every tile of an edge line has one off it, so no shore
    /// building stands there, though the tile itself is the map's.
    #[test]
    fn no_shore_building_stands_on_an_edge_line() {
        let mut fixture = Fixture::sized(16);
        let world = fixture.world(3);
        let side = world.map().side();
        let tiles = (0..side).flat_map(|x| (0..side).map(move |y| (x, y)));
        let edges: Vec<(u32, u32)> = tiles
            .filter(|&(x, y)| world.map().tile(x, y).is_some() && world.map().edge_line(x, y))
            .collect();
        assert!(!edges.is_empty(), "a diamond with edge lines");
        for class in [2u16, 3] {
            for &tile in &edges {
                assert!(!free(&world, class, tile), "an edge line's {tile:?}");
            }
        }
    }

    /// Tiles as far from the base as each other keep the first sort's order: a lower y first,
    /// then the greater x (00417aa4), whatever order they came in.
    #[test]
    fn shore_tiles_tie_by_row_then_the_greater_x() {
        let pack = |(x, y): (u32, u32)| x << 16 | y;
        let mut tiles = [(7, 10), (10, 7), (13, 10), (10, 13), (10, 12)].map(pack);
        super::nearest_first(&mut tiles, (10, 10));
        assert_eq!(tiles, [(10, 12), (10, 7), (13, 10), (7, 10), (10, 13)].map(pack));
        tiles.reverse();
        super::nearest_first(&mut tiles, (10, 10));
        assert_eq!(tiles, [(10, 12), (10, 7), (13, 10), (7, 10), (10, 13)].map(pack));
    }

    /// The ring around a footprint lists each of its tiles once, starting beside the corner's
    /// diagonal and ending beside it.
    #[test]
    fn the_perimeter_lists_each_tile_once() {
        let mut seen = Vec::new();
        perimeter((5, 5), 2, &mut |t| seen.push(t.unwrap()));
        assert_eq!(seen.len(), 12, "four sides of three, the corners once");
        assert_eq!(seen[0], (4, 4), "the corner's diagonal first");
        assert_eq!(seen[1], (4, 5), "down the near column");
        let mut sorted = seen.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 12, "no tile twice");
        assert!(seen.iter().all(|(x, y)| !((5..7).contains(x) && (5..7).contains(y))));
    }

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// A land of 30 columns and a sea beyond, a town center (4) at its middle, citizens (2) who
    /// build Docks (0x24, two tiles on water) and a fishing boat (0x6c) that sails only on it.
    fn coast() -> Fixture {
        let mut fixture = Fixture::sized(24);
        fixture.classes.resize(0x70, crate::classes::Class::default());
        let hall = fixture.classes[4];
        let mut water = [false; crate::map::TILE_CLASS_COUNT];
        water[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = true;
        // A Dock stands on deep water and on the shallows, as the user's does.
        let mut shore = water;
        shore[usize::from(crate::map::TILE_CLASS_SHALLOW_WATER)] = true;
        fixture.classes[0x24] = crate::classes::Class {
            tech_id: 1036,
            tile_size: 2,
            unit_class: 2,
            passes: shore,
            build_on_elevation: true,
            ..hall
        };
        fixture.classes[0x6c] = crate::classes::Class { passes: water, ..hall };
        fixture.techs.insert(
            0,
            crate::techs::Tech {
                id: 1036,
                costs: [0, 0, 0, 5, 0, 0, 0],
                build_milliseconds: 1000,
                object: 0x24,
                producers: [2, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            },
        );
        fixture.techs.sort_by_key(|t| t.id);
        fixture
    }

    /// The class of a tile of the sea from column 30: shallows along the land, broken every
    /// fourth row by deep water that reaches it.
    fn coast_class(x: u32, y: u32) -> u8 {
        if x == 30 && !y.is_multiple_of(4) { SHALLOW } else { DEEP }
    }

    /// The list starts from the sea's own shore tiles (`BuildShoreLists_004235f0`): deep water
    /// with shallows alone between it and the land is on none, though its area touches the
    /// base's, so an unbroken strip of shallows leaves the list empty; where the sea reaches the
    /// land, that tile and its ring's water are listed and nothing else. NeoEE's own lists for
    /// seven computer players in four games agree with it tile for tile, in order.
    #[test]
    fn the_shore_list_starts_where_the_sea_meets_dry_land() {
        let listed = |gap: Option<u32>| {
            let mut fixture = coast();
            let mut world = fixture.world(3);
            let side = world.map().side();
            for x in 30..side {
                for y in 0..side {
                    let shallow = x == 30 && Some(y) != gap;
                    world.map_mut().set_class(x, y, if shallow { SHALLOW } else { DEEP });
                }
            }
            world.analyze_map();
            assert_eq!(world.area_at((30, 23)), world.area_at((20, 24)), "shallows are land");
            let mut tiles: Vec<_> = super::shore_list(&world, (20, 24)).tiles().collect();
            tiles.sort_unstable();
            tiles
        };
        assert_eq!(listed(None), [], "shallows between");
        let around = [(30, 23), (30, 24), (30, 25), (31, 23), (31, 24), (31, 25)];
        assert_eq!(listed(Some(24)), around, "the gap and the water round it");
    }

    /// On a coast of shallows and then the sea, the shore list holds only water, nearest the base
    /// first; the search picks a shallow tile beside the shore where the Dock's edge is one run of
    /// land, sends the nearest citizen to lay it there, paid for, and rules out a second within
    /// 75 squared tiles of it. Two runs end alike.
    #[test]
    fn a_dock_is_laid_on_the_shore() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = coast();
            let mut world = fixture.world(3);
            let side = world.map().side();
            for x in 30..side {
                for y in 0..side {
                    world.map_mut().set_class(x, y, coast_class(x, y));
                }
            }
            world.analyze_map();
            world.spawn(1, 4, 20.5, 24.5, None).unwrap();
            let citizen = world.spawn(1, 2, 24.5, 24.5, None).unwrap();
            world.build_sub_sectors();
            world.set_stockpile(1, [0, 0, 100, 100, 100, 100, 100]);
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
            world.set_sees_all(1, true);
            let computer = computers.computer(&world, 1);
            let shore = super::shore_list(&world, computer.base);
            let tiles: Vec<(u32, u32)> = shore.tiles().collect();
            assert!(!tiles.is_empty(), "a coast");
            assert!(
                tiles.iter().all(|(x, _)| (30..33).contains(x)),
                "the shallows and the sea's first columns"
            );
            let distance = |(x, y): (u32, u32)| {
                let (bx, by) = computer.base;
                let (dx, dy) = (i64::from(x) - i64::from(bx), i64::from(y) - i64::from(by));
                dx * dx + dy * dy
            };
            assert!(tiles.windows(2).all(|w| distance(w[0]) <= distance(w[1])), "nearest first");
            let site = computers.shore_site(&computer, &world, 0x24).expect("a site");
            assert_eq!(site.0, 30, "against the shore");
            assert!(super::lay_shore_foundation(&mut world, (1, citizen), 0x24, site));
            let dock = world.units().iter().find(|u| u.class == 0x24).copied().unwrap();
            assert!(dock.foundation && dock.owner == 1, "a foundation of the player's");
            assert_eq!(world.player(1).unwrap().stockpile[3], 95, "paid for");
            let second = world.spawn(1, 2, 24.5, 20.5, None).unwrap();
            assert!(world.unit(second).is_some());
            let next = computers.shore_site(&computer, &world, 0x24);
            assert!(next.is_none_or(|(x, y)| {
                let (sx, sy) = (i64::from(site.0), i64::from(site.1));
                let (dx, dy) = (i64::from(x) - sx, i64::from(y) - sy);
                dx * dx + dy * dy > 75
            }));
            runs.push(world.checksum());
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// What never stands in a building's way (a class with byte `+0x5fb`, as the ambients of the sea
    /// floor have) does not keep a Dock off its tile, and a fish (unit class 1) does. In a game of
    /// 2026-12-21 the original laid a computer player's Dock over such an ambient, at (40, 26),
    /// where the port had passed the tile over for (40, 24) and gone out of sync at tick 463
    /// (`notes/private/playtest.md` 7).
    #[test]
    fn an_ambient_does_not_keep_a_dock_off_its_tile() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let sited = |standing: Option<(bool, (u16, u16))>| {
            let mut fixture = coast();
            fixture.classes[3] = crate::classes::Class {
                unit_class: if standing.is_some_and(|s| s.0) { 0 } else { 1 },
                never_in_the_way: standing.is_some_and(|s| s.0),
                tile_size: 1,
                passes: [true; crate::map::TILE_CLASS_COUNT],
                ..fixture.classes[3]
            };
            let mut world = fixture.world(3);
            let side = world.map().side();
            for x in 30..side {
                for y in 0..side {
                    world.map_mut().set_class(x, y, coast_class(x, y));
                }
            }
            world.analyze_map();
            world.spawn(1, 4, 20.5, 24.5, None).unwrap();
            world.spawn(1, 2, 24.5, 24.5, None).unwrap();
            if let Some((_, (x, y))) = standing {
                world.spawn(0, 3, f32::from(x) + 1.5, f32::from(y) + 0.5, None).unwrap();
            }
            world.build_sub_sectors();
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
            world.set_sees_all(1, true);
            let computer = computers.computer(&world, 1);
            computers.shore_site(&computer, &world, 0x24).expect("a site")
        };
        let clear = sited(None);
        assert_eq!(sited(Some((true, clear))), clear, "laid over the ambient");
        assert_ne!(sited(Some((false, clear))), clear, "a fish keeps its tile");
    }

    /// A Dock keeps others 75 squared tiles from the tile it keeps, its footprint's low corner
    /// (00466c95 reads `+0x1c`, `+0x20`): one cornered nine tiles along the shore from the first
    /// site (81) leaves that site, though its middle is 1 and 8 off (65); one cornered eight
    /// tiles along (64) rules it out.
    #[test]
    fn docks_are_spaced_by_their_low_corners() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let sited = |along: Option<u16>| {
            let mut fixture = coast();
            let mut world = fixture.world(3);
            let side = world.map().side();
            for x in 30..side {
                for y in 0..side {
                    world.map_mut().set_class(x, y, coast_class(x, y));
                }
            }
            world.analyze_map();
            world.spawn(1, 4, 20.5, 24.5, None).unwrap();
            world.spawn(1, 2, 24.5, 24.5, None).unwrap();
            world.build_sub_sectors();
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
            world.set_sees_all(1, true);
            let computer = computers.computer(&world, 1);
            let site = computers.shore_site(&computer, &world, 0x24).expect("a site");
            let along = along?;
            let corner = (u32::from(site.0), u32::from(site.1 - along));
            let (x, y) = (f32::from(site.0) + 1.0, f32::from(site.1 - along) + 1.0);
            let dock = world.spawn(1, 0x24, x, y, None).unwrap();
            assert_eq!(world.anchor(world.unit(dock).unwrap()), corner, "its corner");
            Some(computers.shore_site(&computer, &world, 0x24) == Some(site))
        };
        assert_eq!(sited(None), None, "a site with no Dock");
        assert_eq!(sited(Some(9)), Some(true), "81 from its corner");
        assert_eq!(sited(Some(8)), Some(false), "64 from its corner");
    }

    /// Every Dock keeps others off, however many the player has (00466c95 walks both whole lists):
    /// among 80 Docks far from the shore, one beside the first site still rules it out. In a
    /// NeoEE game a computer player with 34 laid none at tick 68,303, where the port, which looked
    /// at 32, laid one 10 squared tiles from a standing one and went out of sync
    /// (`notes/computer_players.md` 3.3.5).
    #[test]
    fn a_dock_past_the_thirty_second_still_keeps_others_off() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let sited = |inland: u32, beside: bool| {
            let mut fixture = coast();
            // Each Dock on one spot is in contact with every other.
            fixture.make_room(1024);
            let mut world = fixture.world(3);
            let side = world.map().side();
            for x in 30..side {
                for y in 0..side {
                    world.map_mut().set_class(x, y, coast_class(x, y));
                }
            }
            world.analyze_map();
            world.spawn(1, 4, 20.5, 24.5, None).unwrap();
            world.spawn(1, 2, 24.5, 24.5, None).unwrap();
            world.build_sub_sectors();
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
            world.set_sees_all(1, true);
            let computer = computers.computer(&world, 1);
            let site = computers.shore_site(&computer, &world, 0x24).expect("a site");
            let mut dock = |(x, y): (f32, f32)| world.spawn(1, 0x24, x, y, None).unwrap();
            // Laid on one another, as unstarted sites are, and on either side of the near one in
            // the player's list, so that the list's direction does not matter.
            let far = (13.0, 24.0);
            for _ in 0..inland {
                dock(far);
            }
            if beside {
                dock((f32::from(site.0) + 1.0, f32::from(site.1) - 2.0));
            }
            for _ in 0..inland {
                dock(far);
            }
            computers.shore_site(&computer, &world, 0x24) == Some(site)
        };
        assert!(sited(40, false), "none near");
        assert!(!sited(0, true), "one near");
        assert!(!sited(40, true), "one near among eighty more");
    }

    /// The shore test asks for the base's land group (`GetAreaBodyId_00425f9f` mode 2), not its
    /// continent: a wood one tree thick from edge to edge between the base and the coast leaves
    /// one continent (trees are units, not tile classes) but two land groups, since a group's
    /// flood takes no forest. So no Dock is sited on the far coast, where the continent alone
    /// would have let one; with the wood cut down the same coast takes one. Two runs agree.
    #[test]
    fn a_dock_needs_the_base_s_land_group() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut runs = Vec::new();
        for wood in [true, false, true] {
            let mut fixture = coast();
            fixture.classes[3].unit_class = 1;
            fixture.classes[3].resource_type = 3; // wood
            fixture.classes[3].blocks = true;
            fixture.classes[3].resource_amount = 5;
            let mut world = fixture.world(3);
            let side = world.map().side();
            for x in 30..side {
                for y in 0..side {
                    world.map_mut().set_class(x, y, coast_class(x, y));
                }
            }
            world.analyze_map();
            world.spawn(1, 4, 20.5, 24.5, None).unwrap();
            world.spawn(1, 2, 24.5, 24.5, None).unwrap();
            // One column of trees on every tile of the map's diamond (a straight line stops
            // the groups' eight-way flood).
            let on = |world: &crate::world::World<'_>, y| {
                world.map().tile(26, y).is_some_and(|t| t.on_map)
            };
            for y in 0..side {
                if wood && on(&world, y) {
                    #[allow(clippy::cast_precision_loss, reason = "a small map")]
                    world.spawn(0, 3, 26.5, y as f32 + 0.5, None).unwrap();
                }
            }
            world.build_sub_sectors();
            let (base, coast) = (world.body_at((20, 24), false), world.body_at((29, 24), false));
            assert_ne!(base, 0, "the base stands in a land group");
            assert_eq!(world.area_at((20, 24)), world.area_at((29, 24)), "one continent");
            assert_eq!(base != coast, wood, "the wood parts the groups");
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world);
            // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
            world.set_sees_all(1, true);
            let computer = computers.computer(&world, 1);
            let site = computers.shore_site(&computer, &world, 0x24);
            assert_eq!(site.is_none(), wood, "a site only on the base's own group");
            runs.push((wood, site, world.checksum()));
        }
        assert_eq!(runs[0], runs[2], "the same game twice");
    }

    const DEEP: u8 = crate::map::TILE_CLASS_DEEP_WATER;
    const SHALLOW: u8 = crate::map::TILE_CLASS_SHALLOW_WATER;

    /// The builder search (`FUN_0048f463`) on a coast whose sea lies west of a strip of
    /// shallows (land, as the areas label them): a Dock whose corner is at sea takes the citizen
    /// when a tile of its footprint is on the shore list of the citizen's land (`+0x68`); a Dock
    /// out at sea, or a building of another type at sea, takes nobody; on the citizen's own land
    /// anything does. Without the shallows the coast is deep water against dry land, whose last
    /// column of sea is on the land's list too (`FUN_00422fa3` files the water tile with the
    /// land tile beside it), so a Dock wholly on deep water there has its builder and is sited:
    /// this is what Small Islands' coasts are. Two runs agree.
    #[test]
    fn a_dock_needs_its_footprint_on_the_builder_s_shore_list() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = coast();
            let mut world = fixture.world(3);
            let side = world.map().side();
            for x in 0..10 {
                for y in 0..side {
                    world.map_mut().set_class(x, y, if x == 9 { SHALLOW } else { DEEP });
                }
            }
            world.analyze_map();
            world.ensure_sub_sectors(); // the path areas the builders' land is read from
            world.spawn(1, 4, 20.5, 24.5, None).unwrap();
            let citizen = world.spawn(1, 2, 14.5, 24.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
            world.set_sees_all(1, true);
            let found = |world: &crate::world::World<'_>, site: (u16, u16), class: u16| {
                computers.nearest_builder(world, 1, (site, class))
            };
            assert_eq!(
                found(&world, (8, 24), 0x24),
                Some(citizen),
                "the footprint reaches the shallows"
            );
            assert_eq!(found(&world, (6, 24), 0x24), None, "a footprint all at sea");
            assert_eq!(
                found(&world, (8, 24), 4),
                None,
                "only shore buildings and towers look past it"
            );
            assert_eq!(found(&world, (16, 20), 4), Some(citizen), "on its own land");
            for y in 0..side {
                world.map_mut().set_class(9, y, DEEP);
            }
            world.analyze_map();
            world.ensure_sub_sectors(); // the path areas the builders' land is read from
            let computer = computers.computer(&world, 1);
            assert_eq!(found(&world, (8, 24), 0x24), Some(citizen), "deep water beside the land");
            assert_eq!(found(&world, (7, 24), 0x24), None, "a column further out to sea");
            assert_eq!(found(&world, (8, 24), 4), None, "still a shore building's alone");
            let site = computers.shore_site(&computer, &world, 0x24).expect("a site");
            assert_eq!(site.0, 8, "its edge along the land");
            runs.push(world.checksum());
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// With no sea beside the base's land the list is empty and nothing is sited.
    #[test]
    fn no_sea_no_dock() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = coast();
        let mut world = fixture.world(3);
        world.spawn(1, 4, 20.5, 24.5, None).unwrap();
        world.spawn(1, 2, 24.5, 24.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let computer = computers.computer(&world, 1);
        assert_eq!(super::shore_list(&world, computer.base).tiles().count(), 0, "no shore");
        assert_eq!(computers.shore_site(&computer, &world, 0x24), None, "no site");
    }

    /// The build walk (`Update` 00468540) on a coast whose land has no room for a Barracks
    /// (34, sixteen tiles across on a strip fifteen wide): with the player in epoch 1, a payable
    /// Barracks at the front of epoch 0's queue fails to place, is filed again and ends the walk
    /// every time, so the Dock waiting in epoch 1's queue is never tried although its shore site
    /// and builder are found (Large Islands, `notes/computer_players.md` 3.3.10). Once the
    /// Barracks cannot be paid for, the walk passes it and lays the Dock. Two runs agree.
    #[test]
    fn a_barracks_with_no_room_holds_the_dock() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = coast();
            fixture.techs.retain(|t| t.id != 1036);
            let hall = fixture.classes[4];
            fixture.classes[0x24].tech_id = 2036;
            fixture.classes[34] =
                crate::classes::Class { tech_id: 1034, tile_size: 16, unit_class: 2, ..hall };
            let tech = |id, object, costs| crate::techs::Tech {
                id,
                costs,
                build_milliseconds: 1000,
                object,
                producers: [2, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            };
            fixture.techs.push(tech(1034, 34, [0, 0, 0, 0, 5, 0, 0]));
            fixture.techs.push(tech(2036, 0x24, [0, 0, 0, 5, 0, 0, 0]));
            fixture.techs.sort_by_key(|t| t.id);
            let mut world = fixture.world(3);
            let side = world.map().side();
            for x in 0..side {
                for y in 0..side {
                    let class = match x {
                        0..15 => crate::map::TILE_CLASS_CLIFF,
                        15..30 => continue,
                        _ => coast_class(x, y),
                    };
                    world.map_mut().set_class(x, y, class);
                }
            }
            world.analyze_map();
            world.set_epoch(1, 1);
            world.spawn(1, 4, 20.5, 24.5, None).unwrap();
            world.spawn(1, 2, 24.5, 24.5, None).unwrap();
            world.set_stockpile(1, [0, 0, 100, 100, 100, 100, 100]);
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
            world.set_sees_all(1, true);
            let mut computer = computers.computer(&world, 1);
            assert!(Computers::queue_building(&mut computer, &world, 34, (true, false)));
            assert!(Computers::queue_building(&mut computer, &world, 0x24, (true, false)));
            assert!(computers.shore_site(&computer, &world, 0x24).is_some(), "a site, a builder");
            let docks = |world: &crate::world::World<'_>| {
                world.units().iter().filter(|u| u.alive && u.class == 0x24).count()
            };
            for _ in 0..4 {
                computers.build(&mut computer, &mut world);
                assert_eq!(docks(&world), 0, "the walk ends at the Barracks");
                assert!(Computers::building_queued(&computer, 34), "filed again");
                assert!(Computers::building_queued(&computer, 0x24), "still waiting");
            }
            world.set_stockpile(1, [0, 0, 100, 100, 0, 100, 100]);
            computers.build(&mut computer, &mut world);
            assert_eq!(docks(&world), 1, "past an unpaid Barracks, the Dock is laid");
            assert!(Computers::building_queued(&computer, 34), "the Barracks still waits");
            runs.push(world.checksum());
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// A shore tile a tree stands on is refused until the tree is deleted, then taken.
    #[test]
    fn a_deleted_tree_leaves_its_shore_tile() {
        let mut fixture = Fixture::new();
        (fixture.classes[3].unit_class, fixture.classes[3].resource_type) = (1, 3);
        let mut world = fixture.world(7);
        world.set_sees_all(1, true);
        let tree = world.spawn(0, 3, 3.5, 5.5, None).unwrap();
        let index = world.index_of(tree).unwrap();
        assert!(!free(&world, 4, (3, 5)), "the tree stands");
        let unit = world.unit_mut(index);
        (unit.alive, unit.hit_points, unit.amount) = (false, 0, 0);
        assert!(!free(&world, 4, (3, 5)), "a felled one too");
        world.delete_queued();
        assert!(world.units()[index as usize].deleted, "gone");
        assert!(free(&world, 4, (3, 5)), "its tile is free");
    }
}

//! The resource centers' civic spots (`FindBuildingSpot` 004874f6, its House, Temple,
//! University, Hospital and Settlement cases), the civic search over the centers
//! (`FindCivicBuildingSite` 004668cf with its sort 004695ec), the Granary search
//! (`FindGranarySite` 00466abe) and `QueueHouses` (0046d06b); `notes/computer_players.md` 3.3.14.
//!
//! - **Temple, University, Hospital** **[sure]**: with an unfinished building of the type (or,
//!   for a Temple, a University; for a University, a Temple) whose tile lies within the square
//!   of the type's smallest area reach around the center's centre (three times it for a
//!   Hospital), no spot. Otherwise the center's own sites are sorted in place, those outside
//!   the type's area kind first (calamity immunity 3 for a Temple, conversion immunity 4 for a
//!   University, healing 1 for a Hospital), and around each site, on rectangles growing a tile
//!   each side up to the reach, the rectangle's edge is shuffled (one draw a tile past the
//!   first) and walked: a tile whose footprint lies under the type's kind, or the other's (4 for
//!   a Temple, 3 for a University), ends that site's search; the first tile passing the
//!   placement test (spacing, strict) on the centre's land is the spot.
//! - **Settlement** **[sure]**: rings from 2 out to below the drop-off distance around the
//!   centre, the first tile passing the placement test (spacing, strict).
//! - **House** **[sure for the flow]**: with the town's density above 0, the four neighbours a
//!   House's width away of each House of the player in the square of the drop site's morale
//!   area around its middle, those whose footprint the player's morale-from-buildings areas
//!   (kind 5) reach, shuffled; then rings from the area's reach less 2 down to beyond the drop
//!   site's size around its middle. The first passing the placement test (strict, unspaced)
//!   whose middle lies at least each site's size + 2 from that site's middle is the spot.
//!   The Houses come in the region table's order (`FUN_00488b73`, `World::units_in_box`), which
//!   a House one tile wide, as the game's is, leaves unsorted.
//! - **Granary** **[sure]**: every center, rings from the drop-off distance + 1 to + 29 around
//!   its centre, the first tile where a Farm three Granaries wide passes the placement test
//!   (strict) and the Granary a Granary's width in does too.

use super::build::land_body;
use super::{Computer, Computers};
use crate::world::World;

const HOUSE: u16 = super::build::HOUSE;
const TEMPLE: u16 = 0x27;
const SETTLEMENT: u16 = 0x2b;
const FARM: u16 = crate::units::FARM;
const GRANARY: u16 = 0x34;
const UNIVERSITY: u16 = 0x3c;
const HOSPITAL: u16 = 0x3e;
/// Morale from buildings (`EEAEMoraleFromBuildings`), the House's area kind.
const MORALE_FROM_BUILDINGS: i32 = 5;
/// The density a town must exceed before its Houses' neighbours are tried (`DAT_00824e64`),
/// and the most it may have for a House (`DAT_008254dc`).
const DENSITY_FLOOR: f32 = 0.0;
const DENSITY_FULL: f32 = 1.0;
/// Half (`DAT_00824ad0`).
const HALF: f32 = 0.5;
/// The largest reach the civic case walks (port-only bound: area reaches are a few tiles).
const REACH_MAX: i32 = 64;
/// Edge tiles of the largest rectangle: a side of two footprints and twice the reach.
const EDGE_MAX: usize = 4 * (16 + 16 + 2 * 64);
/// Houses the House case lists (port-only bound), and their neighbours.
const HOUSES_MAX: usize = 512;
/// The Granary search's rings beyond the drop-off distance (`local_18 + 1 .. local_18 + 0x1e`).
const GRANARY_RINGS: u32 = 29;
const _: () = assert!(EDGE_MAX == 640, "the largest edge");
const _: () = assert!(HOUSES_MAX * 4 <= 2048, "a bounded neighbour list");

/// The area kinds the civic case keeps out of (`FindBuildingSpot` 004874f6), and the other
/// type whose unfinished buildings stop it: the Temple's calamity immunity and the
/// University's conversion immunity keep each other apart; the Hospital's healing alone.
fn civic_keys(class: u16) -> (i32, i32, u16) {
    let keys = match class {
        HOSPITAL => (1, 0, 0),
        TEMPLE => (3, 4, UNIVERSITY),
        _ => (4, 3, TEMPLE),
    };
    assert!(keys.0 != keys.1, "two different kinds");
    assert!(keys.2 != class, "another type");
    keys
}

/// The areas of `kind` that count for `player`: `AnyAreaEffectCoversPoint_00663bc8` in its plain
/// form, over the effects listed at the last 2000 ms beat (`World::region_covers`), gathered
/// once for a search's many tiles; none for kind 0, which asks nothing.
fn areas_of(world: &World<'_>, kind: i32, player: u8) -> Option<crate::areas::Reaches> {
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    (kind != 0).then(|| world.region_reach(kind, (player, false)))
}

/// Whether one of `areas` reaches point `(x, y)` (the tile's corner as floats).
fn area_covers(
    world: &World<'_>,
    areas: Option<&crate::areas::Reaches>,
    (x, y): (i32, i32),
) -> bool {
    #[allow(clippy::cast_precision_loss, reason = "tile coordinates are small")]
    let point = (x as f32, y as f32);
    areas.is_some_and(|areas| world.reaches(areas, point))
}

/// Whether any tile of a `class` footprint at `tile` lies under one of `areas`
/// (`FUN_0048872f`).
fn footprint_covered(
    world: &World<'_>,
    (class, areas): (u16, Option<&crate::areas::Reaches>),
    tile: (i32, i32),
) -> bool {
    if areas.is_none() {
        return false;
    }
    let size = i32::try_from(world.rules.classes[usize::from(class)].tile_size.clamp(1, 16));
    let size = size.expect("a footprint");
    let mut covered = false;
    for x in tile.0..tile.0 + size {
        for y in tile.1..tile.1 + size {
            covered = covered || area_covers(world, areas, (x, y));
        }
    }
    assert!((1..=16).contains(&size), "a footprint");
    assert!(usize::from(class) < world.rules.classes.len(), "a class");
    covered
}

/// The smallest reach of `class`'s area effects, rounded (`FUN_00488279`: over its four
/// slots, a template's `+0x2c` taken when none is held yet or it is below the one held). The
/// slots are those of the player's own record of the class (`player+0x878[class]`), whose first
/// an improvement replaces (attribute 40), so an improved Hospital's reach is the wider one.
fn smallest_reach(world: &World<'_>, player: u8, class: u16) -> i32 {
    let mut held = 0i32;
    for id in world.kind(player, class).area_effects {
        let area = usize::try_from(id).ok().and_then(|i| world.rules.catalog.areas.get(i));
        #[allow(clippy::cast_precision_loss, reason = "a small reach")]
        if let Some(area) = area.filter(|_| id != 0)
            && (held == 0 || area.radius < held as f32)
        {
            held = crate::scalar::round_ties_even(area.radius);
        }
    }
    assert!(usize::from(class) < world.rules.classes.len(), "a class");
    assert!(held > i32::MIN, "a rounded reach");
    held
}

/// The edge of the `w` by `h` rectangle at `(x, y)` just outside it, as `FUN_00630b90` lists
/// it: for each row the tiles left and right, then for each column the tiles above and below.
fn rectangle_edge((x, y): (i32, i32), (w, h): (i32, i32), tiles: &mut [(i32, i32)]) -> usize {
    let mut count = 0usize;
    for row in y..y + h {
        tiles[count] = (x - 1, row);
        tiles[count + 1] = (x + w, row);
        count += 2;
    }
    for column in x..x + w {
        tiles[count] = (column, y - 1);
        tiles[count + 1] = (column, y + h);
        count += 2;
    }
    assert!(count == usize::try_from(2 * (w + h)).expect("a positive side"), "the whole edge");
    assert!(w > 0 && h > 0, "a rectangle");
    count
}

/// `RandomShuffle_0042f21c`: each tile from the second swapped with one drawn at or before it.
fn shuffle(world: &mut World<'_>, tiles: &mut [(i32, i32)]) {
    let count = tiles.len();
    for k in 1..count {
        let drawn = world.random_integer(0, u32::try_from(k).expect("small"));
        tiles.swap(k, crate::map::index(drawn));
    }
    assert!(count <= EDGE_MAX.max(4 * HOUSES_MAX), "a bounded list");
    assert!(count == tiles.len(), "every tile kept");
}

/// `tile` as a tile of the map.
fn on_map(world: &World<'_>, (x, y): (i32, i32)) -> Option<(u32, u32)> {
    let side = world.map().side();
    let tile = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    assert!(side <= 512, "the largest map");
    (tile.0 < side && tile.1 < side).then_some(tile)
}

/// A spot as the build orders take it.
fn as_spot((x, y): (u32, u32)) -> Option<(u16, u16)> {
    let spot = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
    assert!(u32::from(spot.0) == x, "the same column");
    assert!(u32::from(spot.1) == y, "the same row");
    Some(spot)
}

impl Computers<'_> {
    /// The placement test with the island flag of this game.
    fn passes(
        &self,
        world: &World<'_>,
        (player, body, class): (u8, u16, u16),
        (tile, size): ((i32, i32), u32),
        spacing: bool,
    ) -> Option<(u32, u32)> {
        let tile = on_map(world, tile)?;
        let flags = (spacing, true, self.island_map());
        let passed =
            super::spots::placement_test(world, (player, body, class), (tile, size), flags);
        assert!(size >= 1, "a footprint");
        assert!(player != 0, "the world places nothing");
        passed.then_some(tile)
    }

    /// Center `at`'s centre (`GetCentre` 0048844c), the base when it falls off the map, and its
    /// drop site while it stands.
    fn center_frame(
        computer: &Computer,
        world: &World<'_>,
        at: usize,
    ) -> ((u32, u32), Option<crate::units::Unit>) {
        let center = world.centers[usize::from(computer.player)].centers[at];
        let centre = super::centers::centre(world, &center);
        let centre = super::expansion::on_map(world, centre).unwrap_or(computer.base);
        let drop = world.unit(center.drop).filter(|d| center.drop != 0 && d.alive).copied();
        assert!(at < super::expansion::CENTERS_MAX, "a center");
        assert!(centre.0 < world.map().side(), "on the map");
        (centre, drop)
    }

    /// `FindBuildingSpot`'s Settlement case (004874f6): rings from 2 to below the drop-off
    /// distance around the centre, the first tile passing the placement test with spacing.
    pub(super) fn settlement_spot(
        &self,
        computer: &Computer,
        world: &World<'_>,
        at: usize,
    ) -> Option<(u16, u16)> {
        let (centre, _) = Self::center_frame(computer, world, at);
        let body = land_body(world, centre);
        let size = world.rules.classes.get(usize::from(SETTLEMENT))?.tile_size.clamp(1, 16);
        let mut tiles = [(0u32, 0u32); 8 * 80];
        let last = self.drop_distance().min(80);
        for ring in 2..last {
            let count = super::spots::ring_tiles(world, centre, ring, &mut tiles);
            for tile in tiles[..count].iter().copied() {
                let at = (i32::try_from(tile.0).ok()?, i32::try_from(tile.1).ok()?);
                let key = (computer.player, body, SETTLEMENT);
                if let Some(found) = self.passes(world, key, (at, size), true) {
                    return as_spot(found);
                }
            }
        }
        assert!(last <= 80, "bounded rings");
        assert!(size >= 1, "a footprint");
        None
    }

    /// Whether an unfinished building of `class` or `other` of the player's has its tile in the
    /// square of `reach` around `centre` (`FUN_006363cd` twice, the finished and simple ones
    /// erased, then `FUN_00488d59` over `ListTilesInSquare` 006355cc).
    fn unfinished_near(
        world: &World<'_>,
        player: u8,
        (class, other): (u16, u16),
        centre: (u32, u32),
        reach: i32,
    ) -> bool {
        let (cx, cy) = (i64::from(centre.0), i64::from(centre.1));
        let reach = i64::from(reach);
        let near = world.listed_classes(player).any(|(listed, u)| {
            if !u.foundation {
                return false;
            }
            let (x, y) = super::centers::object_tile(world, u);
            (listed == class || (other != 0 && listed == other))
                && (i64::from(x) - cx).abs() <= reach
                && (i64::from(y) - cy).abs() <= reach
        });
        assert!(player != 0, "a player's buildings");
        assert!(reach >= 0, "a reach");
        near
    }

    /// Sorts center `at`'s sites in place, those not under an area of `kind` for the player
    /// first (`FUN_00488ded`, the library sort with `FUN_004896af`).
    fn sort_sites(world: &mut World<'_>, player: u8, at: usize, kind: i32) {
        let center = world.centers[usize::from(player)].centers[at];
        let count = usize::from(center.site_count);
        let areas = areas_of(world, kind, player);
        let covered = |word: &u32| {
            world.unit(word & 0x00ff_ffff).is_some_and(|site| {
                area_covers(world, areas.as_ref(), super::centers::object_tile(world, site))
            })
        };
        let mut keyed = [(0u32, false); super::centers::SITES_MAX];
        for (slot, word) in keyed.iter_mut().zip(center.sites[..count].iter()) {
            *slot = (*word, covered(word));
        }
        crate::stl_sort::sort(&mut keyed[..count], &|a, b| !a.1 & b.1);
        let sites = &mut world.centers[usize::from(player)].centers[at].sites;
        for (site, keyed) in sites[..count].iter_mut().zip(keyed[..count].iter()) {
            *site = keyed.0;
        }
        assert!(count <= super::centers::SITES_MAX, "bounded");
        assert!(keyed[..count].windows(2).all(|w| !w[0].1 | w[1].1), "uncovered first");
    }
}

impl Computers<'_> {
    /// `FindBuildingSpot`'s Temple, University and Hospital case (004874f6) for center `at`.
    fn civic_spot(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        (at, class): (usize, u16),
    ) -> Option<(u16, u16)> {
        let player = computer.player;
        let (centre, _) = Self::center_frame(computer, world, at);
        let body = land_body(world, centre);
        let (kind, other_kind, other) = civic_keys(class);
        let mut reach = smallest_reach(world, player, class);
        if class == HOSPITAL {
            reach *= 3;
        }
        let reach = reach.clamp(0, REACH_MAX);
        if Self::unfinished_near(world, player, (class, other), centre, reach) {
            return None;
        }
        Self::sort_sites(world, player, at, kind);
        let size = world.rules.classes.get(usize::from(class))?.tile_size.clamp(1, 16);
        let center = world.centers[usize::from(player)].centers[at];
        let mut tiles = [(0i32, 0i32); EDGE_MAX];
        // Only the random generator changes while the search runs.
        let areas = areas_of(world, kind, player);
        let other_areas = areas_of(world, other_kind, player);
        // A tile under either kind ends its site's search, the rest of its rectangles too.
        'sites: for id in center.site_ids() {
            let Some(site) = world.unit(id).copied() else { continue };
            let (x, y) = super::centers::object_tile(world, &site);
            let site_size = world.class_of(&site).tile_size.clamp(1, 16);
            let side = i32::try_from(site_size + size).expect("small");
            let wide = i32::try_from(size).expect("small");
            for ring in 0..reach {
                let corner = (x - ring - wide, y - ring - wide);
                let count = rectangle_edge(corner, (side + 2 * ring, side + 2 * ring), &mut tiles);
                shuffle(world, &mut tiles[..count]);
                for tile in tiles[..count].iter().copied() {
                    let kept = footprint_covered(world, (class, areas.as_ref()), tile)
                        || footprint_covered(world, (class, other_areas.as_ref()), tile);
                    if kept {
                        continue 'sites;
                    }
                    let key = (player, body, class);
                    if let Some(found) = self.passes(world, key, (tile, size), true) {
                        return as_spot(found);
                    }
                }
            }
        }
        assert!(reach <= REACH_MAX, "bounded rectangles");
        assert!(size >= 1, "a footprint");
        None
    }
}

/// A tile's middle for a footprint of `size`: `round(coordinate + size × 0.5)`, the sum stored
/// as `f32` and rounded with `fistp`, ties to even.
fn middle((x, y): (i32, i32), size: u32) -> (i32, i32) {
    #[allow(clippy::cast_precision_loss, reason = "small footprints and tiles")]
    let (half, at) = (size as f32 * HALF, |c: i32| c as f32);
    let rounded = (
        crate::scalar::round_ties_even(at(x) + half),
        crate::scalar::round_ties_even(at(y) + half),
    );
    assert!(rounded.0 >= x && rounded.1 >= y, "at or past the corner");
    assert!(size >= 1, "a footprint");
    rounded
}

/// `FUN_00489d4c`: the distance between two tiles, its root taken in double and truncated
/// (`FUN_0053ba92`).
fn whole_distance(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0) - i64::from(b.0), i64::from(a.1) - i64::from(b.1));
    #[allow(clippy::cast_precision_loss, reason = "small squared distances are exact")]
    let root = crate::scalar::sqrt_double((dx * dx + dy * dy) as f64);
    #[allow(clippy::cast_possible_truncation, reason = "the original's truncation")]
    let whole = root as i64;
    assert!(whole >= dx.abs().max(dy.abs()), "at least the longer axis");
    assert!(whole <= dx.abs() + dy.abs(), "at most both axes");
    whole
}

/// The House case's sites: each site's middle and size, at most a center's.
type Middles = [((i32, i32), i64); super::centers::SITES_MAX];

/// [`Middles`] of `center`'s sites still in the world, and how many.
fn site_middles(world: &World<'_>, center: &super::centers::Center) -> (Middles, usize) {
    let mut middles = [((0i32, 0i32), 0i64); super::centers::SITES_MAX];
    let mut count = 0usize;
    for site in center.site_ids().filter_map(|id| world.unit(id)) {
        let size = world.class_of(site).tile_size.clamp(1, 16);
        middles[count] = (middle(super::centers::object_tile(world, site), size), i64::from(size));
        count += 1;
    }
    assert!(count <= usize::from(center.site_count), "the center's sites at most");
    assert!(count <= super::centers::SITES_MAX, "bounded");
    (middles, count)
}

impl Computers<'_> {
    /// Whether the House at `tile` passes the placement test (strict, unspaced) and keeps each
    /// site's size + 2 from its middle (`FindBuildingSpot` 004874f6).
    fn house_fits(
        &self,
        world: &World<'_>,
        (player, body, size): (u8, u16, u32),
        sites: &[((i32, i32), i64)],
        tile: (i32, i32),
    ) -> Option<(u32, u32)> {
        let found = self.passes(world, (player, body, HOUSE), (tile, size), false)?;
        let house = middle(tile, size);
        let apart =
            sites.iter().all(|(site, site_size)| site_size + 2 <= whole_distance(house, *site));
        assert!(size >= 1, "a footprint");
        assert!(found.0 < world.map().side(), "on the map");
        apart.then_some(found)
    }

    /// `FindBuildingSpot`'s House case (004874f6) for center `at`, which has a drop site.
    pub(super) fn house_spot(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        at: usize,
    ) -> Option<(u16, u16)> {
        let player = computer.player;
        let (_, drop) = Self::center_frame(computer, world, at);
        let drop = drop?;
        let center = world.centers[usize::from(player)].centers[at];
        let (sites, site_count) = site_middles(world, &center);
        let drop_tile = super::centers::object_tile(world, &drop);
        let first = center.site_ids().find_map(|id| world.unit(id));
        let body_tile = first.map_or(drop_tile, |s| super::centers::object_tile(world, s));
        let body = land_body(world, on_map(world, body_tile)?);
        let drop_class = world.class_of(&drop);
        let drop_size = i32::try_from(drop_class.tile_size.clamp(1, 16)).expect("small");
        let mid = (drop_tile.0 + drop_size / 2, drop_tile.1 + drop_size / 2);
        let reach = drop_class.area_effects.iter().find_map(|id| {
            let area = usize::try_from(*id).ok().and_then(|i| world.rules.catalog.areas.get(i))?;
            (*id != 0 && area.kind == MORALE_FROM_BUILDINGS)
                .then(|| (crate::scalar::X87::load(area.radius) * drop_class.reach.0).store())
        });
        let reach = reach.map_or(0, crate::scalar::round_ties_even).clamp(0, REACH_MAX);
        let size = world.rules.classes.get(usize::from(HOUSE))?.tile_size.clamp(1, 16);
        let key = (player, body, size);
        let sites = &sites[..site_count];
        let mut tiles = [(0i32, 0i32); 4 * HOUSES_MAX];
        let count = if super::build::density(world, &drop) > DENSITY_FLOOR {
            neighbours(world, (player, size), (mid, reach), &mut tiles)
        } else {
            0
        };
        shuffle(world, &mut tiles[..count]);
        if let Some(found) =
            tiles[..count].iter().find_map(|t| self.house_fits(world, key, sites, *t))
        {
            return as_spot(found);
        }
        let mut ring_tiles = [(0u32, 0u32); 8 * 64];
        let centre = on_map(world, mid)?;
        for ring in (drop_size + 1..reach - 1).rev() {
            let ring = u32::try_from(ring).expect("positive");
            let listed = super::spots::ring_tiles(world, centre, ring, &mut ring_tiles);
            for tile in ring_tiles[..listed].iter().copied() {
                let tile = (i32::try_from(tile.0).ok()?, i32::try_from(tile.1).ok()?);
                if let Some(found) = self.house_fits(world, key, sites, tile) {
                    return as_spot(found);
                }
            }
        }
        assert!(reach <= REACH_MAX, "bounded rings");
        assert!(count <= tiles.len(), "bounded neighbours");
        None
    }
}

/// The House case's neighbours: the player's Houses (hit points above 0) whose tile lies in
/// the square `[mid − reach, mid + reach − 1]` (`FUN_00488b73` with `FUN_00488d11`), in the
/// region table's order ([`World::units_in_box`]: 00488b73 sorts them by unit id only when one
/// is wider than a tile, 00488ca1, and the game's House is not), each giving the tiles a House's
/// width left, right, above and below it whose footprint an area of morale from buildings
/// reaches for the player (`FUN_0048872f` with kind 5).
fn neighbours(
    world: &World<'_>,
    (player, size): (u8, u32),
    (mid, reach): ((i32, i32), i32),
    tiles: &mut [(i32, i32); 4 * HOUSES_MAX],
) -> usize {
    let wide = i32::try_from(size).expect("small");
    let box_x = (mid.0 - reach, mid.0 + reach - 1);
    let box_y = (mid.1 - reach, mid.1 + reach - 1);
    let mut count = 0usize;
    let areas = areas_of(world, MORALE_FROM_BUILDINGS, player);
    if reach < 1 {
        return 0;
    }
    let mut houses = [0u32; crate::regions::FOUND_MAX];
    let mut house = |_, unit: &crate::units::Unit| {
        unit.owner == player && unit.class == HOUSE && unit.hit_points > 0
    };
    let listed = world.units_in_box(box_x, box_y, &mut house, &mut houses);
    assert!(listed <= HOUSES_MAX, "the Houses near are full: {listed}, {HOUSES_MAX} fit");
    for index in &houses[..listed] {
        let house = &world.units()[crate::map::index(*index)];
        let (x, y) = super::centers::object_tile(world, house);
        for tile in [(x - wide, y), (x + wide, y), (x, y - wide), (x, y + wide)] {
            if footprint_covered(world, (HOUSE, areas.as_ref()), tile) {
                tiles[count] = tile;
                count += 1;
            }
        }
    }
    assert!(count <= tiles.len(), "four a House at most");
    assert!(reach >= 0, "a reach");
    count
}

impl Computers<'_> {
    /// `FindCivicBuildingSite` (004668cf): for a Settlement, the centers with no drop site in
    /// order, each asked for its spot; for a Temple, University or Hospital, the centers with a
    /// drop site, sorted by how many of their sites lie under the type's area kind for the
    /// player, fewest first (`FUN_004695ec`, the library sort with `FUN_0046aa9f`), each asked
    /// in turn. The first spot found is the site.
    pub(super) fn civic_building_site(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        class: u16,
    ) -> Option<(u16, u16)> {
        let player = computer.player;
        let count = usize::from(world.centers[usize::from(player)].count);
        if class == SETTLEMENT {
            let mut site = None;
            for at in 0..count {
                // Looking for a spot moves no drop site.
                if world.centers[usize::from(player)].centers[at].drop == 0 {
                    site = site.or_else(|| self.settlement_spot(computer, world, at));
                }
            }
            assert!(count <= super::expansion::CENTERS_MAX, "bounded");
            return site;
        }
        let areas = areas_of(world, civic_keys(class).0, player);
        let centers = &world.centers[usize::from(player)];
        let mut order = [(0usize, 0u32); super::expansion::CENTERS_MAX];
        let mut listed = 0usize;
        for (at, center) in centers.list().iter().enumerate().filter(|(_, c)| c.drop != 0) {
            let covered = center
                .site_ids()
                .filter_map(|id| world.unit(id))
                .filter(|s| {
                    area_covers(world, areas.as_ref(), super::centers::object_tile(world, s))
                })
                .count();
            order[listed] = (at, u32::try_from(covered).expect("a center's sites"));
            listed += 1;
        }
        crate::stl_sort::sort(&mut order[..listed], &|a, b| a.1 < b.1);
        for (at, _) in order[..listed].iter().copied() {
            if let Some(site) = self.civic_spot(computer, world, (at, class)) {
                return Some(site);
            }
        }
        assert!(listed <= count, "the centers with a drop site");
        assert!(order[..listed].windows(2).all(|w| w[0].1 <= w[1].1), "fewest first");
        None
    }

    /// `FindGranarySite` (00466abe): every center in order, rings from the drop-off distance
    /// plus 1 to plus 29 around its centre, the first tile where a Farm three Granaries wide
    /// passes the placement test (strict, unspaced) on the centre's land and a Granary a
    /// Granary's width in does too.
    pub(super) fn granary_building_site(
        &self,
        computer: &Computer,
        world: &World<'_>,
    ) -> Option<(u16, u16)> {
        let player = computer.player;
        let size = world.rules.classes.get(usize::from(GRANARY))?.tile_size.clamp(1, 5);
        let wide = i32::try_from(size).expect("small");
        let count = usize::from(world.centers[usize::from(player)].count);
        let first = self.drop_distance() + 1;
        let mut tiles = [(0u32, 0u32); 8 * 128];
        for at in 0..count {
            let (centre, _) = Self::center_frame(computer, world, at);
            let body = land_body(world, centre);
            for ring in first..(first + GRANARY_RINGS).min(128) {
                let listed = super::spots::ring_tiles(world, centre, ring, &mut tiles);
                for tile in tiles[..listed].iter().copied() {
                    let tile = (i32::try_from(tile.0).ok()?, i32::try_from(tile.1).ok()?);
                    let farms = self.passes(world, (player, body, FARM), (tile, 3 * size), false);
                    let inner = (tile.0 + wide, tile.1 + wide);
                    let granary = farms.and_then(|_| {
                        self.passes(world, (player, body, GRANARY), (inner, size), false)
                    });
                    if let Some(found) = granary {
                        return as_spot(found);
                    }
                }
            }
        }
        assert!(size >= 1, "a footprint");
        assert!(count <= super::expansion::CENTERS_MAX, "bounded");
        None
    }

    /// `QueueHouses` (0046d06b): with no House waiting, the first center with a drop site
    /// whose density (`GetDensity` 004882ec) is under 1 and that has a House spot files a
    /// House there (`QueueBuildingAt` 00468189).
    pub(super) fn queue_houses(&self, computer: &mut Computer, world: &mut World<'_>) -> bool {
        super::site_handoff::catch_up(computer, world);
        if Self::building_queued(computer, HOUSE) {
            return false;
        }
        let count = usize::from(world.centers[usize::from(computer.player)].count);
        for at in 0..count {
            let (_, drop) = Self::center_frame(computer, world, at);
            let Some(drop) = drop else { continue };
            if super::build::density(world, &drop) >= DENSITY_FULL {
                continue;
            }
            if let Some(spot) = self.house_spot(computer, world, at) {
                let queued = Self::queue_building_at(computer, world, HOUSE, spot);
                assert!(!queued || Self::building_queued(computer, HOUSE), "waiting");
                return queued;
            }
        }
        assert!(count <= super::expansion::CENTERS_MAX, "bounded");
        assert!(usize::from(computer.request_count) <= super::REQUESTS_MAX, "a bounded list");
        false
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::build::land_body;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use super::{GRANARY, HOSPITAL, HOUSE, SETTLEMENT, TEMPLE, UNIVERSITY};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    const CAPITOL: u16 = 0x29;
    const GOLD: u16 = 5;
    const ROSTER: Roster = Roster {
        citizen: 2,
        town_center: CAPITOL,
        house: None,
        barracks: None,
        soldiers: [None; 4],
    };

    /// A 64-tile land map: a Capitol (41, three tiles, a drop site, with a morale-from-buildings
    /// area, kind 5, a square of reach 6 counting 2) at (12, 32), a citizen beside it and two
    /// gold mines five and seven tiles east. The Temple (39) has a calamity immunity of reach 4
    /// (area 2), the University (60) a conversion immunity of reach 3 (area 3), the Hospital
    /// (62) healing of reach 2 (area 4); they, the House (37), the Settlement (43) and the
    /// Granary (52) are two tiles across, the Farm one.
    fn town() -> (Fixture, [Attribute; ATTRIBUTE_COUNT]) {
        let mut fixture = Fixture::sized(32);
        fixture.classes.resize(474, crate::classes::Class::default());
        let tree = fixture.classes[3];
        fixture.classes[usize::from(GOLD)] =
            crate::classes::Class { resource_type: 5, resource_amount: 100, ..tree };
        let hall = crate::classes::Class { unit_class: 2, ..fixture.classes[4] };
        let area = |kind, radius| crate::effects::Area {
            kind,
            shape: 1,
            players: 1,
            unit_set: -1,
            amount: 0,
            radius,
            range: 2,
        };
        fixture.areas =
            std::vec![area(0, 0.0), area(5, 6.0), area(3, 4.0), area(4, 3.0), area(1, 2.0)];
        fixture.classes[usize::from(CAPITOL)] =
            crate::classes::Class { tech_id: 0, area_effects: [1, 0, 0, 0], ..hall };
        let building = |tech_id, area| crate::classes::Class {
            tech_id,
            tile_size: 2,
            resource_type: 0,
            area_effects: [area, 0, 0, 0],
            ..hall
        };
        fixture.classes[usize::from(TEMPLE)] = building(1039, 2);
        fixture.classes[usize::from(UNIVERSITY)] = building(1060, 3);
        fixture.classes[usize::from(HOSPITAL)] = building(1062, 4);
        fixture.classes[usize::from(HOUSE)] = building(1037, 0);
        fixture.classes[usize::from(SETTLEMENT)] = building(1043, 0);
        fixture.classes[usize::from(GRANARY)] = building(1052, 0);
        fixture.classes[usize::from(crate::units::FARM)] =
            crate::classes::Class { tile_size: 1, ..building(1042, 0) };
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[14].first = 36;
        (fixture, attributes)
    }

    /// The world on [`town`], with its centers; returns the computers and the computer.
    fn lay_out(world: &mut crate::world::World<'_>, near: bool) {
        (1..4).for_each(|p| world.set_sees_all(p, true));
        world.analyze_map();
        world.spawn(1, CAPITOL, 12.5, 32.5, None).unwrap();
        world.spawn(1, 2, 10.5, 32.5, None).unwrap();
        let mines = if near { [(17.5, 32.5), (19.5, 34.5)] } else { [(40.5, 32.5), (42.5, 34.5)] };
        for (x, y) in mines {
            world.spawn(0, GOLD, x, y, None).unwrap();
        }
    }

    /// Whether a Temple at `tile` would stand under player 1's calamity immunity (kind 3).
    fn covered(world: &crate::world::World<'_>, tile: (i32, i32)) -> bool {
        let areas = super::areas_of(world, 3, 1);
        super::footprint_covered(world, (TEMPLE, areas.as_ref()), tile)
    }

    /// The pieces: `FUN_00630b90` lists each row's left and right tiles, then each column's
    /// top and bottom; the middle rounds ties to even; the distance truncates its root; the
    /// smallest reach is the least area's radius rounded.
    #[test]
    fn the_pieces_follow_the_original() {
        let mut tiles = [(0i32, 0i32); 8];
        assert_eq!(super::rectangle_edge((5, 7), (1, 1), &mut tiles), 4);
        assert_eq!(tiles[..4], [(4, 7), (6, 7), (5, 6), (5, 8)]);
        assert_eq!(super::middle((10, 10), 1), (10, 10), "10.5 rounds to even");
        assert_eq!(super::middle((11, 11), 1), (12, 12), "11.5 rounds to even");
        assert_eq!(super::middle((11, 4), 2), (12, 5));
        assert_eq!(super::whole_distance((0, 0), (3, 4)), 5);
        assert_eq!(super::whole_distance((0, 0), (2, 2)), 2, "2.83 truncates");
        let (mut fixture, _) = town();
        let mut world = fixture.world(5);
        assert_eq!(super::smallest_reach(&world, 1, TEMPLE), 4);
        assert_eq!(super::smallest_reach(&world, 1, HOUSE), 0, "no area");
        // An improvement gives player 1's Hospitals another first area (attribute 40): the
        // reach is that player's own (00488279 reads `player+0x878[class]`). In a hunted game
        // (seed 20001) it kept the port's Hospital search to 6 rectangles of the original's 9.
        assert_eq!(super::smallest_reach(&world, 1, HOSPITAL), 2);
        world.stats_mut(1, HOSPITAL).area_effects[0] = 3;
        assert_eq!(super::smallest_reach(&world, 1, HOSPITAL), 3, "the improved area's");
        assert_eq!(super::smallest_reach(&world, 2, HOSPITAL), 2, "no other player's");
    }

    /// The Temple's spot (`FindCivicBuildingSite` 004668cf, `FindBuildingSpot`'s civic case):
    /// on the edge of a rectangle around one of the center's mines, within the Temple's reach,
    /// its footprint under no calamity or conversion immunity, on the town's land; drawn from
    /// the generator, the same twice. With an unfinished Temple standing by the centre there is
    /// none; a finished Temple's immunity keeps the next one out of its reach.
    #[test]
    fn temples_ring_the_mines_out_of_each_other_s_reach() {
        let mut runs = Vec::new();
        for _ in 0..2 {
            let (mut fixture, attributes) = town();
            let mut world = fixture.world(5);
            lay_out(&mut world, true);
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let computer = computers.computer(&world, 1);
            // The unit manager's records, whose Capitol record the centers read.
            computers.start(&mut world);
            computers.first_expansion(&computer, &mut world, 0);
            let before = world.checksum();
            let site =
                computers.civic_building_site(&computer, &mut world, TEMPLE).expect("a spot");
            assert_ne!(world.checksum(), before, "the edges were shuffled");
            let tile = (i32::from(site.0), i32::from(site.1));
            let ring = |m: (i32, i32)| (tile.0 - m.0).abs().max((tile.1 - m.1).abs());
            assert!([(17, 32), (19, 34)].iter().any(|m| ring(*m) <= 2 + 4), "by a mine");
            assert_eq!(world.area_at((tile.0 as u32, tile.1 as u32)), world.area_at((12, 32)));
            assert!(!covered(&world, tile), "outside immunity");
            let temple = world
                .spawn(1, TEMPLE, f32::from(site.0) + 1.0, f32::from(site.1) + 1.0, None)
                .unwrap();
            let second = computers.civic_building_site(&computer, &mut world, TEMPLE);
            if let Some(second) = second {
                let at = (i32::from(second.0), i32::from(second.1));
                assert!(!covered(&world, at), "kept apart");
            }
            let index = world.index_of(temple).unwrap();
            world.units[crate::map::index(index)].foundation = true;
            let centre = super::super::centers::centre(&world, &world.centers[1].centers[0]);
            let near = (centre.0 - tile.0).abs().max((centre.1 - tile.1).abs()) <= 4;
            let third = computers.civic_building_site(&computer, &mut world, TEMPLE);
            assert!(!near || third.is_none(), "an unfinished Temple by the centre stops it");
            runs.push((site, second, third, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// The Settlement's spot: only centers with no drop site are asked, so with the mines by
    /// the Capitol (its center's drop site) there is none; with them far, the mines' center is
    /// asked and its spot lies within the drop-off distance of its centre.
    #[test]
    fn settlements_go_to_centers_without_a_drop_site() {
        for near in [true, false] {
            let (mut fixture, attributes) = town();
            let mut world = fixture.world(5);
            lay_out(&mut world, near);
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let computer = computers.computer(&world, 1);
            // The unit manager's records, whose Capitol record the centers read.
            computers.start(&mut world);
            computers.first_expansion(&computer, &mut world, 0);
            let site = computers.civic_building_site(&computer, &mut world, SETTLEMENT);
            if near {
                assert_eq!(site, None, "every center has its drop site");
                continue;
            }
            let site = site.expect("by the far mines");
            let (x, y) = (i32::from(site.0), i32::from(site.1));
            let center = world.centers[1].list().iter().find(|c| c.drop == 0).copied().unwrap();
            let centre = super::super::centers::centre(&world, &center);
            assert!((x - centre.0).abs().max((y - centre.1).abs()) < 6, "within the distance");
        }
    }

    /// `QueueHouses` (0046d06b): the Capitol's density is 0, so the rings around its middle
    /// from the morale area's reach less 2 give the spot, at least a mine's size + 2 from each
    /// mine's middle; the House is filed with it, and not again while it waits.
    #[test]
    fn a_house_is_filed_beside_the_capitol() {
        let (mut fixture, attributes) = town();
        let house = crate::techs::Tech { id: 1037, object: 37, ..crate::techs::Tech::default() };
        let at = fixture.techs.partition_point(|t| t.id < house.id);
        fixture.techs.insert(at, house);
        let mut world = fixture.world(5);
        lay_out(&mut world, true);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        // The unit manager's records, whose Capitol record the centers read.
        computers.start(&mut world);
        computers.first_expansion(&computer, &mut world, 0);
        assert!(computers.queue_houses(&mut computer, &mut world), "filed");
        let request = computer.requests[usize::from(computer.request_count) - 1];
        assert_eq!(request.class, HOUSE);
        let (x, y) = (i32::from(request.spot.0), i32::from(request.spot.1));
        let ring = (x - 12).abs().max((y - 32).abs());
        assert!((4..=4).contains(&ring), "the first ring tried, reach 6 less 2: {ring}");
        let house = super::middle((x, y), 2);
        for mine in [(17, 32), (19, 34)] {
            assert!(super::whole_distance(house, super::middle(mine, 1)) >= 3, "apart");
        }
        assert!(!computers.queue_houses(&mut computer, &mut world), "one waits already");
    }

    /// The Houses whose neighbours are tried (`FUN_00488b73`): in the region table's order, by
    /// column of cells and in a cell the last to enter first, while a House is one tile wide;
    /// by unit id once one is wider. The first made stands in a later column, the third in the
    /// second's cell.
    #[test]
    fn houses_give_their_neighbours_in_the_region_tables_order() {
        for (wide, order) in [(1u32, [2usize, 1, 0]), (2, [0, 1, 2])] {
            let (mut fixture, _) = town();
            fixture.classes[usize::from(HOUSE)].tile_size = wide;
            let mut world = fixture.world(5);
            lay_out(&mut world, true);
            let half = if wide == 1 { 0.5 } else { 1.0 };
            let corners = [(15i32, 30i32), (9, 30), (10, 32)];
            for (x, y) in corners {
                world.spawn(1, HOUSE, x as f32 + half, y as f32 + half, None).unwrap();
            }
            // The areas are listed at the two-second beat.
            (0..45).for_each(|_| world.step());
            let mut tiles = [(0i32, 0i32); 4 * super::HOUSES_MAX];
            let around = ((12, 32), 6);
            let count = super::neighbours(&world, (1, wide), around, &mut tiles);
            // Each House's tile below is within the area's reach, and tells whose turn it was.
            let place = |corner: (i32, i32)| {
                let below = (corner.0, corner.1 + wide as i32);
                tiles[..count].iter().position(|t| *t == below).expect("covered")
            };
            let places = order.map(|i| place(corners[i]));
            assert!(places.windows(2).all(|w| w[0] < w[1]), "wide {wide}: {places:?}");
        }
    }

    /// `FindGranarySite` (00466abe): beyond the drop-off distance of a center's centre, the
    /// square three Granaries wide fits as a Farm and the Granary sits a Granary's width in.
    #[test]
    fn a_granary_sits_inside_room_for_farms() {
        let (mut fixture, attributes) = town();
        let mut world = fixture.world(5);
        lay_out(&mut world, true);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let computer = computers.computer(&world, 1);
        // The unit manager's records, whose Capitol record the centers read.
        computers.start(&mut world);
        computers.first_expansion(&computer, &mut world, 0);
        let site = computers.granary_building_site(&computer, &world).expect("room");
        let corner = (u32::from(site.0) - 2, u32::from(site.1) - 2);
        let body = land_body(&world, corner);
        let flags = (false, true, false);
        let farms = (1, body, crate::units::FARM);
        assert!(super::super::spots::placement_test(&world, farms, (corner, 6), flags));
        let centre = super::super::centers::centre(&world, &world.centers[1].centers[0]);
        let ring = (corner.0 as i32 - centre.0).abs().max((corner.1 as i32 - centre.1).abs());
        assert!(ring > 6, "beyond the drop-off distance");
    }

    /// The placement test's town and food halves (`PlacementTest` 004686e0, strict): a Temple
    /// within 3.0 of the Capitol's tile fails (`FUN_0046528a`), one farther passes; a Farm on a
    /// bush (object 0x37) fails (`FUN_0063634a`), beside it passes.
    #[test]
    fn strict_placement_keeps_off_towns_and_food() {
        let (mut fixture, _) = town();
        fixture.classes[0x37] = crate::classes::Class { resource_type: 1, ..fixture.classes[3] };
        let mut world = fixture.world(5);
        lay_out(&mut world, true);
        world.spawn(0, 0x37, 30.5, 10.5, None).unwrap();
        let body = land_body(&world, (12, 32));
        let test = |world: &crate::world::World<'_>, class, tile, size| {
            super::super::spots::placement_test(
                world,
                (1, body, class),
                (tile, size),
                (false, true, false),
            )
        };
        assert!(!test(&world, TEMPLE, (11, 28), 2), "the Capitol's tile is 3 away");
        assert!(test(&world, TEMPLE, (11, 26), 2), "5 away");
        assert!(!test(&world, crate::units::FARM, (30, 10), 1), "on the bush");
        assert!(test(&world, crate::units::FARM, (32, 10), 1), "beside it");
    }
}

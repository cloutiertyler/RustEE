//! The resource centers' building spots (`FindBuildingSpot` 004874f6, its tower and military
//! cases), the placement test's land half (`PlacementTest` 004686e0), the military search
//! (`FindMilitaryBuildingSite` 00466c20) and the tower search's centers and gates passes
//! (`FindTowerSite` 00466ed4); `notes/computer_players.md` 3.3.11.
//!
//! - **The centers** **[sure for the fields]**: the player's resource centers in order
//!   (`computer::centers`), each with its sites (`+0x08`), its drop site (`+0x14`) and its
//!   enabled flag; the Capitol's own center, with no sites, comes first when the first center
//!   did not take the Capitol (`PickResourceCenters` 004307a7). A site no longer in the world
//!   is passed over **[port]**.
//! - **The military case** **[sure]**: only for a center with a drop site; around its centre
//!   (the base for a center with no sites), rings from the drop-off distance + 5 down to 2,
//!   each in `ListSquareRingTiles` order, the first tile passing the placement test with the
//!   spacing and strict flags on the centre's land.
//! - **The tower case** **[sure]**: only for the epoch's tower and a center with a drop site;
//!   around each of its gold and iron sites (`+0x38` 5 or 6), rings from 2 below the tower's
//!   range rounded, each sorted by distance to the drop site's middle and its first three
//!   passed over (when it has more), the first tile not kept out (attribute 95's third × range)
//!   that passes the placement test on the drop site's land.
//! - **The placement test**, land half: the footprint (grown by a tile each side with the
//!   spacing flag) placeable, the tile on the asked land; strict, no gate of the epoch within
//!   4.0 off an island map (`FUN_00465468` with `DAT_00825988`), and but for a Granary, Farm or
//!   AA gun, the ring around the footprint holding at most one run of tiles closed to a Citizen
//!   (0x20); not within 3.0 of the player's Settlements, Town Centers and Capitols but for a
//!   shore building (`FUN_0046528a`), and a Farm not on food (object 0x37, `FUN_0063634a`);
//!   never threatened, and strict, no hill and clear of the Airports' runway ends
//!   (`computer::keep_outs`), and off an island map in no zone (a choke point's).

use super::Computer;
use super::build::land_body;
use super::expansion::CENTERS_MAX;
use crate::world::World;

/// Sites one center lists (port-only bound; a center gathers the sites within six tiles).
const SITES_MAX: usize = super::centers::SITES_MAX;
/// The types the build manager names here.
const CITIZEN: u16 = 0x20;
#[cfg(test)]
const CAPITOL: u16 = 0x29;
const FARM: u16 = crate::units::FARM;
const GRANARY: u16 = 0x34;
const AA_GUN: u16 = 0x91;
const AA_MISSILE: u16 = 0x93;
/// Always a drop site (`IsDropSiteClass` 00404aee).
const DROP_ALWAYS: u16 = 0xc2;
/// Never a drop site for a center, whatever it accepts.
const DROP_NEVER: [u16; 4] = [FARM, GRANARY, super::build::DOCK, super::build::NAVY_YARD];
/// The gold and iron sites the tower case rings (`+0x38`).
const TOWER_RESOURCES: [i32; 2] = [5, 6];
/// Ring tiles the tower case passes over, nearest the drop site first.
const TOWER_SKIP: usize = 3;
/// The military case's first ring, beyond the drop-off distance.
const MILITARY_BEYOND: u32 = 5;
/// The placement test's gate keep-out (`DAT_00825988` = 4.0, squared by `FUN_00465468`).
const GATE_KEEP_OUT_SQUARED: f32 = 16.0;
/// The towns a strict test keeps away from, but for a shore building (`FUN_0046528a`: the
/// player's Settlements, Town Centers and Capitols, built or not), and how far
/// (`DAT_00825ac4` = 3.0, squared).
const TOWNS: [u16; 3] = [0x2b, 0x23, 0x29];
const TOWN_KEEP_OUT_SQUARED: f32 = 9.0;
/// The food a Farm is not laid on (`FUN_0063634a` with object 0x37).
const FOOD: u16 = 0x37;
/// The resource type of trees, whose classes have `+0x619`.
const WOOD: i32 = 3;
/// The gates pass's square around a gate, and its keep-outs (`DAT_00825784` = 2.0: squared for
/// the gates, `FUN_00465468`, and taken as squared already for the walls, `FUN_004655a4`).
const GATE_SQUARE: i64 = 5;
const GATE_NEAR_SQUARED: f32 = 4.0;
const WALL_NEAR_SQUARED: f32 = 2.0;
/// Tiles of the gates pass's square.
const SQUARE_TILES: usize = 121;
const _: () = assert!((2 * GATE_SQUARE + 1) * (2 * GATE_SQUARE + 1) == SQUARE_TILES as i64);

/// One resource center as a search reads it.
#[derive(Clone, Copy, Default)]
pub(super) struct View {
    /// The centre (`GetCentre` 0048844c, [`super::centers::centre`]; the base when it falls off the map).
    pub centre: (u32, u32),
    /// The sites: corner tile and resource type.
    sites: [(u32, u32, i32); SITES_MAX],
    site_count: usize,
    /// The drop site: corner tile and size.
    drop: Option<((u32, u32), u32)>,
    pub enabled: bool,
}

/// The corner tile of `unit`'s footprint and the footprint's size.
fn footprint(world: &World<'_>, unit: &crate::units::Unit) -> ((u32, u32), u32) {
    let size = world.class_of(unit).tile_size.clamp(1, 16);
    let corner = unit.corner(size);
    assert!((1..=16).contains(&size), "a footprint");
    assert!(unit.x.is_finite() && unit.y.is_finite(), "a placed unit");
    (corner, size)
}

/// `IsDropSiteClass` (00404aee) less the Granary, as `TryAttachDropSite` asks it.
pub(super) fn drops_for_center(world: &World<'_>, unit: &crate::units::Unit) -> bool {
    let class = world.class_of(unit);
    let drop = unit.class == DROP_ALWAYS
        || (crate::units::is_building(class)
            && !DROP_NEVER.contains(&unit.class)
            && (1..=6).contains(&class.resource_type));
    assert!(usize::from(unit.class) < world.rules.classes.len(), "a class");
    assert!(DROP_NEVER.contains(&GRANARY), "the Granary is a farm's, never a center's");
    drop && unit.class != GRANARY
}

/// The squared distance between two tiles.
fn tile_squared(a: (u32, u32), b: (u32, u32)) -> i64 {
    let (dx, dy) = (i64::from(a.0) - i64::from(b.0), i64::from(a.1) - i64::from(b.1));
    let d = dx * dx + dy * dy;
    assert!(d >= dx * dx, "at least one axis");
    assert!(d >= dy * dy, "at least the other");
    d
}

/// The square ring of `ring` around `centre`, in `ListSquareRingTiles` order, off-grid tiles
/// left out; returns how many were written.
pub(super) fn ring_tiles(
    world: &World<'_>,
    centre: (u32, u32),
    ring: u32,
    tiles: &mut [(u32, u32)],
) -> usize {
    let side = i64::from(world.map().side());
    let mut count = 0usize;
    for step in 0..8 * ring {
        let (dx, dy) = super::build::square_ring(ring, step);
        let (x, y) = (i64::from(centre.0) + dx, i64::from(centre.1) + dy);
        if (0..side).contains(&x) && (0..side).contains(&y) && count < tiles.len() {
            tiles[count] =
                (u32::try_from(x).expect("on the grid"), u32::try_from(y).expect("on it"));
            count += 1;
        }
    }
    assert!(count <= 8 * usize::try_from(ring).expect("small"), "the ring at most");
    assert!(ring >= 1, "a ring");
    count
}

/// Whether one of `player`'s units of `class` lies within `squared` of `tile`, by whole tiles
/// (`FUN_0048d795`, `<=`), as the keep-outs ask.
pub(super) fn any_within(
    world: &World<'_>,
    (player, class): (u8, u16),
    tile: (u32, u32),
    squared: f32,
) -> bool {
    let tile = (i64::from(tile.0), i64::from(tile.1));
    let near = any_near(world, (player, class), tile, squared);
    assert!(!near || class != 0, "a class");
    assert!(!near || player != 0, "a player's");
    near
}

/// How far past its footprint's corner a unit may stand: half the widest footprint, and what
/// the corner's rounding takes off.
const CORNER_REACH: f32 = 9.0;

/// The positions of the units whose footprint corner lies within `squared` of `(x, y)`.
#[allow(clippy::cast_precision_loss, reason = "tiles and their distances are small")]
fn about((x, y): (i64, i64), squared: f32) -> crate::lookup::Rectangle {
    let reach = crate::scalar::sqrt(squared) + CORNER_REACH;
    assert!(reach >= CORNER_REACH, "a reach");
    assert!(reach * reach >= squared, "at least the distance");
    crate::lookup::around((x as f32, y as f32), reach)
}

/// [`any_within`] for a tile that may lie off the grid. The units are those on the player's
/// list (`CountPlayerObjectsOfClass_006363cd`): the dead until they are deleted, none made in the
/// running tick.
fn any_near(
    world: &World<'_>,
    (player, class): (u8, u16),
    (x, y): (i64, i64),
    squared: f32,
) -> bool {
    let within = |u: &crate::units::Unit| {
        let corner = footprint(world, u).0;
        let (dx, dy) = (i64::from(corner.0) - x, i64::from(corner.1) - y);
        #[allow(clippy::cast_precision_loss, reason = "a small squared distance")]
        let d = (dx * dx + dy * dy) as f32;
        d <= squared
    };
    let mut near = false;
    if class != 0 && !world.queued_unit_swaps().is_empty() {
        // A unit replaced this tick is on the list as it was, which only the list tells.
        near = world.listed_classes(player).any(|(listed, u)| listed == class && within(u));
    } else if class != 0 {
        // Only the units about are asked, in any order: whether one is near is all that matters.
        world.each_near(about((x, y), squared), &mut |index, u| {
            let object = u.owner == player && u.class == class;
            if near || !object || !world.on_owner_list(index) {
                return;
            }
            near = within(u);
        });
    }
    assert!(squared >= 0.0, "a squared distance");
    assert!(player != 0, "the world builds nothing");
    near
}

/// The gate and wall classes of `player`'s epoch (`GetGateClassForEpoch` 0046d23b,
/// `GetWallClassForEpoch`).
fn gate_and_wall(world: &World<'_>, player: u8) -> (u16, u16) {
    let epoch = usize::from(world.player(player).map_or(0, |p| p.epoch)).min(13);
    let classes = (super::walls::GATES[epoch], super::walls::WALLS[epoch]);
    assert!(classes.0 != 0, "every epoch has a gate");
    assert!(epoch < super::walls::GATES.len(), "an epoch");
    classes
}

/// Whether the ring around the `size` footprint at `corner` holds at most one run of tiles
/// `class` cannot enter (`FUN_004686ad`: off the map is closed), as `PlacementTest` rotates
/// and erases it.
fn one_closed_run(world: &World<'_>, class: u16, corner: (u32, u32), size: u32) -> bool {
    let kind = &world.rules.classes[usize::from(class)];
    let closed = |t: Option<(u32, u32)>| {
        !t.and_then(|(x, y)| world.map().tile(x, y))
            .is_some_and(|t| t.on_map && kind.passes[usize::from(t.class)])
    };
    let (mut runs, mut first, mut last, mut count) = (0u32, None, None, 0u32);
    super::shore::perimeter(corner, size, &mut |t| {
        let shut = closed(t);
        runs += u32::from(last == Some(false) && shut);
        first = first.or(Some(shut));
        last = Some(shut);
        count += 1;
    });
    // The walk is a circle: a run that wraps from the end to the start is one run.
    runs += u32::from(last == Some(false) && first == Some(true));
    assert!(count == 4 * size + 4, "the whole ring");
    assert!(runs <= count, "runs of the ring");
    runs <= 1
}

/// Whether a unit of object 0x37 stands on `tile` (`FUN_0063634a`: the tile's occupants, those
/// with hit points or of a tree's class, `+0x619`, resource type 3), the port asking each
/// footprint.
fn on_food(world: &World<'_>, tile: (u32, u32)) -> bool {
    let mut food = false;
    world.each_near(about((i64::from(tile.0), i64::from(tile.1)), 0.0), &mut |_, u| {
        let there = u.hit_points > 0 || world.class_of(u).resource_type == WOOD;
        if food || !there || u.held || u.class != FOOD {
            return;
        }
        let (corner, size) = footprint(world, u);
        food = (corner.0..corner.0 + size).contains(&tile.0)
            && (corner.1..corner.1 + size).contains(&tile.1);
    });
    assert!(tile.0 < world.map().side(), "a tile of the map");
    assert!(usize::from(FOOD) < world.rules.classes.len() || !food, "a class");
    food
}

/// `PlacementTest` (004686e0) for a building ashore of `class` and `size` with its corner at
/// `tile`, on `body`: with `spacing` the footprint grows by a tile each side; never a threatened
/// tile (`computer::keep_outs`, `island` the map's island bit); with `strict`, no choke point
/// (off an island map), no hill, a Farm
/// not on food, the Airports' keep-out, the towns' (but for a shore building), the gate
/// keep-out (off an island map) and the edge's one run.
pub(super) fn placement_test(
    world: &World<'_>,
    (player, body, class): (u8, u16, u16),
    (tile, size): ((u32, u32), u32),
    (spacing, strict, island): (bool, bool, bool),
) -> bool {
    if spacing && (tile.0 == 0 || tile.1 == 0) {
        return false;
    }
    let (corner, side) = if spacing { ((tile.0 - 1, tile.1 - 1), size + 2) } else { (tile, size) };
    if !super::tower_sites::rect_placeable(world, (player, class), corner, side) {
        return false;
    }
    let anywhere = matches!(class, AA_GUN | AA_MISSILE);
    if !anywhere && land_body(world, tile) != body {
        return false;
    }
    let anchor = (i32::try_from(tile.0).expect("a tile"), i32::try_from(tile.1).expect("a tile"));
    if super::keep_outs::threatened(world, player, anchor, island) {
        return false;
    }
    if !strict {
        return true;
    }
    if !island && super::keep_outs::in_choke_point(world, tile) {
        return false;
    }
    if super::keep_outs::on_hill(world, tile) || (class == FARM && on_food(world, tile)) {
        return false;
    }
    if super::keep_outs::near_runway_end(world, player, tile, size) {
        return false;
    }
    let shore = matches!(class, super::build::DOCK | super::build::NAVY_YARD);
    let towns = TOWNS.iter().any(|t| any_within(world, (player, *t), tile, TOWN_KEEP_OUT_SQUARED));
    if !shore && towns {
        return false;
    }
    let gate = gate_and_wall(world, player).0;
    if !island && any_within(world, (player, gate), tile, GATE_KEEP_OUT_SQUARED) {
        return false;
    }
    let edged = !matches!(class, GRANARY | FARM | AA_GUN | AA_MISSILE);
    assert!((1..=16).contains(&size), "a footprint");
    assert!(body != 0 || anywhere || land_body(world, tile) == 0, "the asked land");
    !edged || one_closed_run(world, CITIZEN, tile, size)
}

/// The placement test's keep-outs a shore building (a Dock or Navy Yard, strict) meets after
/// its own half (`PlacementTest` 004686e0): not threatened, in no choke point (off an island
/// map), no hill, clear of the Airports'
/// runway ends and, off an island map, of the epoch's gates; the towns do not keep it out.
pub(super) fn shore_keep_outs(
    world: &World<'_>,
    (player, island): (u8, bool),
    tile: (u32, u32),
    size: u32,
) -> bool {
    let anchor = (i32::try_from(tile.0).expect("a tile"), i32::try_from(tile.1).expect("a tile"));
    let gate = gate_and_wall(world, player).0;
    let clear = !super::keep_outs::threatened(world, player, anchor, island)
        && (island || !super::keep_outs::in_choke_point(world, tile))
        && !super::keep_outs::on_hill(world, tile)
        && !super::keep_outs::near_runway_end(world, player, tile, size)
        && (island || !any_within(world, (player, gate), tile, GATE_KEEP_OUT_SQUARED));
    assert!((1..=16).contains(&size), "a footprint");
    assert!(player != 0, "the world builds nothing");
    clear
}

impl super::Computers<'_> {
    /// Center `at` of the player's resource centers as the searches walk them: its centre
    /// (`GetCentre` 0048844c; the base when it falls off the map), its sites still in the
    /// world, its drop site while it stands, and its flag. One at a time, as a search comes to
    /// it, for all of a player's would be too much for the stack.
    pub(super) fn view(&self, computer: &Computer, world: &World<'_>, at: usize) -> View {
        let center = &world.centers[usize::from(computer.player)].list()[at];
        let centre = super::centers::centre(world, center);
        let centre = super::expansion::on_map(world, centre).unwrap_or(computer.base);
        let mut view = View { centre, enabled: center.enabled, ..View::default() };
        for id in center.site_ids() {
            let Some(site) = world.unit(id) else { continue };
            let corner = footprint(world, site).0;
            let entry = (corner.0, corner.1, world.resource_type_of(site));
            let sites = &mut view.sites;
            crate::room::push("sites of a center", sites, &mut view.site_count, entry);
        }
        let drop = world.unit(center.drop).filter(|d| center.drop != 0 && d.alive);
        view.drop = drop.map(|d| footprint(world, d));
        assert!(view.site_count <= usize::from(center.site_count), "of its sites");
        assert!(view.drop.is_none() || center.drop != 0, "its drop site");
        view
    }

    /// `FindMilitaryBuildingSite` (00466c20): the centers round robin from the cursor
    /// (`+0x13c`), each enabled one asked for its spot; the cursor moves past the one that
    /// answers.
    pub(super) fn military_site(
        &self,
        computer: &mut Computer,
        world: &World<'_>,
        class: u16,
    ) -> Option<(u16, u16)> {
        let count = world.centers[usize::from(computer.player)].list().len();
        if count == 0 {
            return None;
        }
        let mut at = usize::from(computer.military_cursor) % count;
        for _ in 0..count {
            let view = self.view(computer, world, at);
            let found =
                if view.enabled { self.military_spot(computer, world, &view, class) } else { None };
            at = (at + 1) % count;
            if found.is_some() {
                computer.military_cursor = u16::try_from(at).expect("bounded");
                return found;
            }
        }
        assert!(count <= CENTERS_MAX, "bounded");
        assert!(usize::from(computer.military_cursor) <= CENTERS_MAX, "a center's index");
        None
    }

    /// `FindBuildingSpot`'s military case (004874f6): for a center with a drop site, around its
    /// centre (the base with no sites) on rings from the drop-off distance + 5 down to 2, the
    /// first tile passing the placement test (spacing, strict) on the centre's land.
    fn military_spot(
        &self,
        computer: &Computer,
        world: &World<'_>,
        view: &View,
        class: u16,
    ) -> Option<(u16, u16)> {
        view.drop?;
        let centre = if view.site_count == 0 { computer.base } else { view.centre };
        let side = world.map().side();
        if centre.0 >= side || centre.1 >= side {
            return None;
        }
        let body = land_body(world, centre);
        let size = world.rules.classes.get(usize::from(class))?.tile_size.clamp(1, 16);
        let island = self.island_map();
        let mut tiles = [(0u32, 0u32); 8 * 80];
        let first = (self.drop_distance() + MILITARY_BEYOND).min(79);
        for ring in (2..=first).rev() {
            let count = ring_tiles(world, centre, ring, &mut tiles);
            for tile in tiles[..count].iter().copied() {
                let flags = (true, true, island);
                if placement_test(world, (computer.player, body, class), (tile, size), flags) {
                    return Some((u16::try_from(tile.0).ok()?, u16::try_from(tile.1).ok()?));
                }
            }
        }
        assert!(first <= 79, "bounded rings");
        assert!(size >= 1, "a footprint");
        None
    }
}

/// Sorts `tiles` by squared distance to `middle` with the library's sort (the tower case of
/// 004874f6 calls `StdSort_Stride8_00488a8d`), which past sixteen tiles, a ring of three or
/// more, does not keep ties in their order.
fn sort_by_distance(tiles: &mut [(i32, i32)], middle: (i32, i32)) {
    let away = |t: (i32, i32)| rts_engine::points::squared(t, middle);
    crate::stl_sort::sort(tiles, &|a, b| away(*a) < away(*b));
    assert!(tiles.windows(2).all(|w| away(w[0]) <= away(w[1])), "nearest first");
    assert!(tiles.len() <= 8 * 64, "a ring");
}

/// The whole square ring of `ring` around `centre`, as `ListSquareRingTiles` (00633338) lists
/// it: with no test of the map, so tiles off the grid count and are sorted with the others.
/// Returns how many were written, always eight a step out.
fn whole_ring((x, y): (u32, u32), ring: u32, tiles: &mut [(i32, i32)]) -> usize {
    let (x, y) = (i64::from(x), i64::from(y));
    for step in 0..8 * ring {
        let (dx, dy) = super::build::square_ring(ring, step);
        let tile = (i32::try_from(x + dx).expect("a tile"), i32::try_from(y + dy).expect("a tile"));
        tiles[crate::map::index(step)] = tile;
    }
    let count = crate::map::index(8 * ring);
    assert!(count <= tiles.len(), "room for the ring");
    assert!(ring >= 1, "a ring");
    count
}

impl super::Computers<'_> {
    /// `FindBuildingSpot`'s tower case (004874f6) for the epoch's tower `class`: for a center
    /// with a drop site, around each gold or iron site, rings from 2 below the range rounded,
    /// each nearest the drop site's middle first with its first three passed over, the first
    /// tile not kept out (`keep`, squared) passing the placement test (spacing, strict) on the
    /// drop site's land.
    fn tower_spot(
        &self,
        computer: &Computer,
        world: &World<'_>,
        view: &View,
        (class, keep): (u16, f32),
    ) -> Option<(u16, u16)> {
        let (drop, drop_size) = view.drop?;
        let player = computer.player;
        let rounded = crate::scalar::round_ties_even(world.kind(player, class).range).min(64);
        let body = land_body(world, drop);
        let half = |v: u32| i32::try_from(v + drop_size / 2).expect("a tile");
        let middle = (half(drop.0), half(drop.1));
        let size = world.rules.classes.get(usize::from(class))?.tile_size.clamp(1, 16);
        let island = self.island_map();
        let mut tiles = [(0i32, 0i32); 8 * 64];
        let sites = view.sites[..view.site_count].iter().filter(|s| TOWER_RESOURCES.contains(&s.2));
        for (x, y, _) in sites.copied() {
            for ring in 2..u32::try_from(rounded.max(2)).unwrap_or(2) {
                let count = whole_ring((x, y), ring, &mut tiles);
                sort_by_distance(&mut tiles[..count], middle);
                // A ring lists eight tiles or more, so the first three always go, whether or not
                // they lie on the map; what is off it fails the placement test.
                for tile in tiles[TOWER_SKIP..count].iter().copied() {
                    if world.map_tile(tile).is_none() {
                        continue;
                    }
                    let tile = (tile.0.unsigned_abs(), tile.1.unsigned_abs());
                    let open = !super::tower_sites::kept_out(world, (player, class), tile, keep);
                    let flags = (true, true, island);
                    if open && placement_test(world, (player, body, class), (tile, size), flags) {
                        return Some((u16::try_from(tile.0).ok()?, u16::try_from(tile.1).ok()?));
                    }
                }
            }
        }
        assert!(view.site_count <= SITES_MAX, "bounded");
        assert!(keep >= 0.0, "a squared distance");
        None
    }

    /// `FindTowerSite`'s second pass (00466ed4): every center, enabled or not, asked for the
    /// tower case's spot, the first that answers.
    pub(super) fn centers_tower_site(
        &self,
        computer: &Computer,
        world: &World<'_>,
        class: u16,
    ) -> Option<(u16, u16)> {
        let range = world.kind(computer.player, class).range;
        let reach = self.attributes[95].third * range;
        let count = world.centers[usize::from(computer.player)].list().len();
        let site = (0..count).find_map(|at| {
            let view = self.view(computer, world, at);
            self.tower_spot(computer, world, &view, (class, reach * reach))
        });
        assert!(count <= CENTERS_MAX, "bounded");
        assert!(site.is_none_or(|(x, _)| u32::from(x) < world.map().side()), "on the map");
        site
    }

    /// `FindTowerSite`'s third pass (00466ed4): the player's gates of the epoch, nearest the
    /// base first, each not kept out (`keep`, the island pass's squared 1.5 × range), give the
    /// tiles of the square of 5 around them (`ListTilesInSquare` 006355cc) with no gate within
    /// 2.0, no wall within the square root of 2.0 and not kept out; shuffled
    /// (`RandomShuffle_0042f21c`, a draw each past the first), the first where the footprint
    /// fits (`CanPlaceBuildingOnRect` 0062e940) is the site. The gates are sorted by the
    /// library's sort (`StdSort_004697a6`, comparator `FUN_0042f51a`) **[sure, disassembled]**.
    /// The gates are the player's unit list's (`FUN_006363cd`), each gate's head part alone:
    /// the one whose body (`+0x30`) has no unit before it (`+0x1cc`) and one after (`+0x1d0`)
    /// **[sure, read 2026-12-03: a gate is five parts, `crate::chains`]**, finished or not.
    pub(super) fn gates_tower_site(
        computer: &Computer,
        world: &mut World<'_>,
        (class, keep): (u16, f32),
    ) -> Option<(u16, u16)> {
        let player = computer.player;
        let (gate, wall) = gate_and_wall(world, player);
        let size = world.rules.classes.get(usize::from(class))?.tile_size.clamp(1, 16);
        let mut gates = [(0i64, 0u32, (0u32, 0u32)); 512];
        let mut count = 0usize;
        // `FUN_006363cd(gate, player)`: the player's unit list from its head, each gate's head
        // part alone (its body's `+0x1cc` clear and `+0x1d0` set, `crate::chains`).
        for (listed, unit) in world.listed_classes(player) {
            if listed == gate && crate::chains::heads_chain(unit) {
                let corner = footprint(world, unit).0;
                let entry = (tile_squared(corner, computer.base), unit.id, corner);
                crate::room::push("gates of a player", &mut gates, &mut count, entry);
            }
        }
        // `StdSort_004697a6` with `FUN_0042f51a`: the squared distance from the base to each
        // gate's tile, `setl`, on the list in the player's unit order.
        crate::stl_sort::sort(&mut gates[..count], &|a, b| a.0 < b.0);
        for (_, _, at) in gates[..count].iter().copied() {
            let tower = super::build::counted_type(super::build::TOWER, epoch_of(world, player));
            let tower = tower.unwrap_or(super::build::TOWER);
            if super::tower_sites::kept_out(world, (player, tower), at, keep) {
                continue;
            }
            let (mut tiles, listed) = square_tiles(world, (player, tower), at, (gate, wall, keep));
            for k in 1..listed {
                let drawn = world.random_integer(0, u32::try_from(k).expect("small"));
                tiles.swap(k, crate::map::index(drawn));
            }
            // A tile off the grid has been shuffled with the others and takes no building.
            let fits = tiles[..listed].iter().find_map(|t| {
                let tile = (u32::try_from(t.0).ok()?, u32::try_from(t.1).ok()?);
                super::tower_sites::rect_placeable(world, (player, class), tile, size)
                    .then_some(tile)
            });
            if let Some(tile) = fits {
                return Some((u16::try_from(tile.0).ok()?, u16::try_from(tile.1).ok()?));
            }
        }
        assert!(count <= 64, "bounded");
        assert!(size >= 1, "a footprint");
        None
    }
}

/// The player's epoch.
fn epoch_of(world: &World<'_>, player: u8) -> u8 {
    let epoch = world.player(player).map_or(0, |p| p.epoch).min(crate::techs::EPOCH_COUNT - 1);
    assert!(epoch < crate::techs::EPOCH_COUNT, "an epoch");
    assert!(player != 0, "a player");
    epoch
}

/// The gates pass's tiles around a gate at `at`: the square of 5, columns then rows, those off
/// the grid too (`ListTilesInSquare` 006355cc cuts nothing, so near an edge they are shuffled
/// and drawn for like the others), less those near a gate, near a wall or kept out.
fn square_tiles(
    world: &World<'_>,
    (player, tower): (u8, u16),
    at: (u32, u32),
    (gate, wall, keep): (u16, u16, f32),
) -> ([(i64, i64); SQUARE_TILES], usize) {
    let mut tiles = [(0i64, 0i64); SQUARE_TILES];
    let mut count = 0usize;
    for x in i64::from(at.0) - GATE_SQUARE..=i64::from(at.0) + GATE_SQUARE {
        for y in i64::from(at.1) - GATE_SQUARE..=i64::from(at.1) + GATE_SQUARE {
            let tile = (x, y);
            let dropped = any_near(world, (player, gate), tile, GATE_NEAR_SQUARED)
                || any_near(world, (player, wall), tile, WALL_NEAR_SQUARED)
                || super::tower_sites::tower_near(world, (player, tower), tile, keep);
            if !dropped {
                tiles[count] = tile;
                count += 1;
            }
        }
    }
    assert!(count <= SQUARE_TILES, "the square at most");
    assert!(keep >= 0.0, "a squared distance");
    (tiles, count)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::build::land_body;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    const CAPITOL: u16 = super::CAPITOL;
    const GOLD: u16 = 5;
    const BARRACKS: u16 = 0x22;
    const TOWER: u16 = 0x2f;
    const GATE: u16 = 46;
    const AA_GUN: u16 = 0x91;
    const DEEP: u8 = crate::map::TILE_CLASS_DEEP_WATER;
    const ROSTER: Roster = Roster {
        citizen: 2,
        town_center: CAPITOL,
        house: None,
        barracks: None,
        soldiers: [None; 4],
    };

    /// Two islands split by a channel of deep water at x 30 to 33: a Capitol (41, three tiles,
    /// a drop site for anything) at (12, 32) on the west, a citizen beside it, two gold mines
    /// (5) five and seven tiles east of it, and two more on the east island. A Barracks (34) is two tiles
    /// across; the Tower (47) one, of range 4; a Gate (46) one. Citizens (32 too) walk on land.
    fn islands() -> (Fixture, [Attribute; ATTRIBUTE_COUNT]) {
        let mut fixture = Fixture::sized(32);
        fixture.classes.resize(474, crate::classes::Class::default());
        let tree = fixture.classes[3];
        fixture.classes[usize::from(GOLD)] =
            crate::classes::Class { resource_type: 5, resource_amount: 100, ..tree };
        let hall = crate::classes::Class { unit_class: 2, ..fixture.classes[4] };
        fixture.classes[usize::from(CAPITOL)] = crate::classes::Class { tech_id: 0, ..hall };
        let mut land = [true; crate::map::TILE_CLASS_COUNT];
        land[usize::from(DEEP)] = false;
        land[usize::from(crate::map::TILE_CLASS_SHALLOW_WATER)] = false;
        let building = |tech_id, tile_size, range| crate::classes::Class {
            tech_id,
            tile_size,
            range,
            resource_type: 0,
            passes: land,
            ..hall
        };
        fixture.classes[usize::from(BARRACKS)] = building(1034, 2, 0.0);
        fixture.classes[usize::from(TOWER)] = building(1047, 1, 4.0);
        fixture.classes[usize::from(GATE)] = building(1046, 1, 0.0);
        fixture.classes[usize::from(AA_GUN)] = building(1145, 1, 3.0);
        fixture.classes[0x20] = crate::classes::Class { passes: land, ..fixture.classes[2] };
        fixture.classes[2].passes = land;
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[14].first = 36;
        attributes[95].third = 0.99;
        (fixture, attributes)
    }

    /// The world on [`islands`], analysed, with the channel, the Capitol, the citizen and the
    /// mines; returns the citizen's id.
    fn lay_out(world: &mut crate::world::World<'_>, near: bool) -> u32 {
        let side = world.map().side();
        for x in 30..34 {
            for y in 0..side {
                world.map_mut().set_class(x, y, DEEP);
            }
        }
        world.analyze_map();
        world.spawn(1, CAPITOL, 12.5, 32.5, None).unwrap();
        let citizen = world.spawn(1, 2, 10.5, 32.5, None).unwrap();
        let mines = [(17.5, 32.5), (19.5, 34.5), (48.5, 32.5), (49.5, 34.5)];
        for (x, y) in mines.iter().copied().skip(usize::from(!near)) {
            world.spawn(0, GOLD, x, y, None).unwrap();
        }
        world.build_sub_sectors();
        citizen
    }

    /// The keep-outs walk the player's list (`CountPlayerObjectsOfClass_006363cd`): a Tower or
    /// Gate made in the running tick keeps nothing out until its end, and one destroyed does
    /// until it is deleted.
    #[test]
    fn a_fallen_tower_keeps_its_ground_until_deleted() {
        let (mut fixture, _) = islands();
        let mut world = fixture.world(5);
        let near = |world: &crate::world::World<'_>, class: u16| {
            let by_cells = super::any_within(world, (1, class), (20, 22), 9.0);
            let by_list = super::super::tower_sites::tower_near(world, (1, class), (20, 22), 9.0);
            assert_eq!(by_cells, by_list, "the same units");
            by_cells
        };
        for class in [TOWER, GATE] {
            assert!(!near(&world, class), "none yet");
            world.added.ticking = true;
            let tower = world.spawn(1, class, 20.5, 20.5, None).unwrap();
            assert!(!near(&world, class), "made this tick");
            world.list_pending();
            world.place_queued_units();
            world.added.ticking = false;
            assert!(near(&world, class), "from the tick's end");
            let index = world.index_of(tower).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            assert!(near(&world, class), "dead but listed");
            world.unit_mut(index).deleted = true;
            assert!(!near(&world, class), "deleted");
        }
    }

    /// The centers (`PickResourceCenters` 004307a7, `CollectResourceCenterSites` 004312e3) take
    /// the mines in the base's region, and on an island map those of every other island: two
    /// centers, the Capitol the first's drop site, so no center of its own; off an island map the
    /// home mines' only. The military search (`FindMilitaryBuildingSite` 00466c20, `FindBuildingSpot`
    /// 004874f6's military case) then sites a Barracks on the Capitol's island, the cursor moved
    /// past the center, with a builder there. With the mines too far from the Capitol, the
    /// Capitol gets a center of its own first, whose centre is beside the Capitol and whose
    /// spot answers around the base, while the
    /// mines' center has no drop site and is passed over. Two runs agree.
    #[test]
    fn barracks_stay_on_the_town_s_island() {
        let mut runs = Vec::new();
        for _ in 0..2 {
            let (mut fixture, attributes) = islands();
            let mut world = fixture.world(5);
            // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
            (1..4).for_each(|p| world.set_sees_all(p, true));
            let citizen = lay_out(&mut world, true);
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            let mut computer = computers.computer(&world, 1);
            computers.first_expansion(&computer, &mut world, 0);
            let home = world.area_at((12, 32));
            assert_ne!(home, world.area_at((48, 32)), "two islands");
            assert_eq!(world.centers[1].count, 1, "the home mines only");
            let mut all = Computers::new(&world, 1, &attributes, ROSTER, Difficulty::Medium);
            all.set_map_characteristics(1);
            let home_only = world.centers[1];
            world.centers[1].count = 0;
            // The unit manager's records, whose Capitol record the centers read.
            all.start(&mut world);
            all.first_expansion(&computer, &mut world, 0);
            assert_eq!(world.centers[1].count, 2, "on an island map the mines across too");
            let enabled = [0, 1].map(|at| world.centers[1].centers[at].enabled);
            assert_eq!(enabled, [true, false], "only the home ones enabled");
            world.centers[1] = home_only;
            let view = computers.view(&computer, &world, 0);
            assert_eq!(world.centers[1].count, 1, "the Capitol attached to the first center");
            assert!(view.drop.is_some() && view.site_count == 2, "its mines and its drop");
            let site = computers.military_site(&mut computer, &world, BARRACKS).expect("room");
            assert_eq!(world.area_at((u32::from(site.0), u32::from(site.1))), home, "at home");
            assert_eq!(computer.military_cursor, 0, "past the only center, round to the first");
            let builder = computers.nearest_builder(&world, 1, (site, BARRACKS));
            assert_eq!(builder, Some(citizen), "a builder on the island");
            runs.push((site, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
        let (mut fixture, attributes) = islands();
        let mut world = fixture.world(5);
        // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
        (1..4).for_each(|p| world.set_sees_all(p, true));
        lay_out(&mut world, false);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world); // the unit manager's records
        let mut computer = computers.computer(&world, 1);
        computers.first_expansion(&computer, &mut world, 0);
        let views = [0, 1].map(|at| computers.view(&computer, &world, at));
        assert_eq!(world.centers[1].count, 2, "the Capitol's own center first");
        // The Capitol's center has no sites: its centre is the first free tile of the ring
        // round the Capitol's footprint (`GetCentre` 0048844c), its left column's first.
        assert_eq!(views[0].centre, (10, 31), "beside the Capitol");
        assert!(views[1].drop.is_none(), "the far mines have no drop site");
        let site = computers.military_site(&mut computer, &world, BARRACKS).expect("at the base");
        assert_eq!(computer.military_cursor, 1, "past the Capitol's center");
        assert_eq!(world.area_at((u32::from(site.0), u32::from(site.1))), world.area_at((12, 32)));
    }

    /// A Small Islands stall (`notes/computer_players.md` 3.3.11): on an island three tiles
    /// deep the Barracks (two tiles) fits unspaced, but the military case asks for its footprint
    /// grown by a tile each side, four by four, which no ring tile within the drop-off distance
    /// + 5 of any center offers, so the search finds nothing and the build walk would hold it.
    #[test]
    fn a_narrow_island_has_no_barracks_site() {
        let (mut fixture, attributes) = islands();
        let mut world = fixture.world(5);
        // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
        (1..4).for_each(|p| world.set_sees_all(p, true));
        let side = world.map().side();
        for x in 0..side {
            for y in (0..side).filter(|y| !(31..34).contains(y)) {
                world.map_mut().set_class(x, y, DEEP);
            }
        }
        world.analyze_map();
        world.spawn(1, CAPITOL, 12.5, 32.5, None).unwrap();
        world.spawn(1, 2, 9.5, 32.5, None).unwrap();
        world.spawn(0, GOLD, 17.5, 32.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        // The unit manager's records, whose Capitol record the centers read.
        computers.start(&mut world);
        computers.first_expansion(&computer, &mut world, 0);
        let body = land_body(&world, (20, 32));
        let unspaced = (16..26).any(|x| {
            super::placement_test(&world, (1, body, BARRACKS), ((x, 31), 2), (false, false, false))
        });
        assert!(unspaced, "room for the footprint alone");
        assert_eq!(
            computers.military_site(&mut computer, &world, BARRACKS),
            None,
            "no spaced room"
        );
        assert_eq!(computer.military_cursor, 0, "the cursor stays");
    }

    /// The placement test's edge (`PlacementTest` 004686e0, strict): a one-tile footprint whose
    /// ring meets water at one corner passes (one closed run), at two opposite corners fails
    /// (two runs); without the strict flag the edge is not asked.
    #[test]
    fn the_edge_holds_one_closed_run() {
        let (mut fixture, _) = islands();
        let mut world = fixture.world(5);
        // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
        (1..4).for_each(|p| world.set_sees_all(p, true));
        world.map_mut().set_class(39, 29, DEEP);
        world.analyze_map();
        let body = land_body(&world, (40, 30));
        let test = |world: &crate::world::World<'_>, strict| {
            super::placement_test(world, (1, body, TOWER), ((40, 30), 1), (false, strict, false))
        };
        assert!(test(&world, true), "one closed run");
        world.map_mut().set_class(41, 31, DEEP);
        world.analyze_map();
        assert!(!test(&world, true), "two closed runs");
        assert!(test(&world, false), "not strict, no edge");
    }

    /// The towers' centers pass (`FindBuildingSpot`'s tower case): the first Tower goes on a ring
    /// of radius 2 or 3 around a home gold mine, nearest the Capitol's middle after the ring's
    /// first three, on the Capitol's land; a second keeps 0.99 × 4 tiles from it. The gates
    /// pass, with a Gate standing (its head part leading another), sites a Tower within five
    /// tiles of it but more than two, drawing from the generator; a lone gate unit, heading no
    /// chain, is passed over. Two runs agree.
    #[test]
    fn towers_ring_the_mines_and_the_gates() {
        let mut runs = Vec::new();
        for _ in 0..2 {
            let (mut fixture, attributes) = islands();
            let mut world = fixture.world(5);
            // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
            (1..4).for_each(|p| world.set_sees_all(p, true));
            lay_out(&mut world, true);
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let computer = computers.computer(&world, 1);
            // The unit manager's records, whose Capitol record the centers read.
            computers.start(&mut world);
            computers.first_expansion(&computer, &mut world, 0);
            let first = computers.centers_tower_site(&computer, &world, TOWER).expect("a spot");
            let tile = (u32::from(first.0), u32::from(first.1));
            let ring = |m: (u32, u32)| tile.0.abs_diff(m.0).max(tile.1.abs_diff(m.1));
            assert!([(17, 32), (19, 34)].iter().any(|m| (2..4).contains(&ring(*m))), "rings");
            assert_eq!(world.area_at(tile), world.area_at((12, 32)), "the Capitol's land");
            world
                .spawn(1, TOWER, f32::from(first.0) + 0.5, f32::from(first.1) + 0.5, None)
                .unwrap();
            let second = computers.centers_tower_site(&computer, &world, TOWER).expect("another");
            let apart = super::tile_squared(tile, (u32::from(second.0), u32::from(second.1)));
            assert!(apart as f32 > 0.99 * 4.0 * (0.99 * 4.0), "kept out of the first's reach");
            // A gate counts by its head part, the one with a part after it and none before.
            let head = world.spawn(1, GATE, 20.5, 40.5, None).unwrap();
            let lone = Computers::gates_tower_site(&computer, &mut world, (TOWER, 36.0));
            assert_eq!(lone, None, "a gate unit with no parts is no gate's head");
            let part = world.spawn(1, GATE, 21.5, 40.5, None).unwrap();
            let (head, part) = (world.index_of(head).unwrap(), world.index_of(part).unwrap());
            world.set_container(part, Some(head));
            let before = world.checksum();
            let gated = Computers::gates_tower_site(&computer, &mut world, (TOWER, 36.0));
            let gated = gated.expect("room by the gate");
            let gate_distance =
                super::tile_squared((20, 40), (u32::from(gated.0), u32::from(gated.1)));
            assert!(gate_distance > 4 && gated.0.abs_diff(20) <= 5, "near the gate, not on it");
            assert_ne!(world.checksum(), before, "the shuffle drew");
            runs.push((first, second, gated, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// `ListTilesInSquare` (006355cc) cuts nothing at the grid's edge, so a gate two tiles from
    /// it has its whole square of 121 shuffled, less the 18 within two tiles of its two parts:
    /// 102 draws, as a twin world that makes just those shows.
    #[test]
    fn a_gate_at_the_edge_shuffles_the_tiles_off_the_grid() {
        let sums = [true, false].map(|searched| {
            let (mut fixture, attributes) = islands();
            let mut world = fixture.world(5);
            lay_out(&mut world, true);
            let head = world.spawn(1, GATE, 2.5, 32.5, None).unwrap();
            let part = world.spawn(1, GATE, 3.5, 32.5, None).unwrap();
            let (head, part) = (world.index_of(head).unwrap(), world.index_of(part).unwrap());
            world.set_container(part, Some(head));
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let computer = computers.computer(&world, 1);
            let before = world.checksum();
            if searched {
                let _ = Computers::gates_tower_site(&computer, &mut world, (TOWER, 36.0));
            } else {
                (1..=102).for_each(|k| _ = world.random_integer(0, k));
            }
            assert_ne!(world.checksum(), before, "the generator moved");
            world.checksum()
        });
        assert_eq!(sums[0], sums[1], "a draw for each tile past the first");
    }

    /// The mineral search (`FindMineralSite` 0048c204) asks the citizen's land group, not its
    /// continent (`GetAreaBodyId_00425f9f` mode 2 on both tiles): a wood one tree thick from
    /// edge to edge between the citizen and the home mines leaves one continent but parts the
    /// groups, so the mines are passed over for that citizen, though not when no citizen is
    /// given; with no wood the citizen is sent to a mine. Two runs agree.
    #[test]
    fn a_mine_needs_the_citizen_s_land_group() {
        let mut runs = Vec::new();
        for wood in [true, false, true] {
            let (mut fixture, attributes) = islands();
            fixture.classes[3].unit_class = 1;
            fixture.classes[3].resource_type = 3; // wood
            fixture.classes[3].blocks = true;
            fixture.classes[3].resource_amount = 5;
            let mut world = fixture.world(5);
            (1..4).for_each(|p| world.set_sees_all(p, true));
            let citizen = lay_out(&mut world, true);
            // One column of trees on every tile of the map's diamond (a straight line stops
            // the groups' eight-way flood).
            let side = world.map().side();
            let on = |world: &crate::world::World<'_>, y| {
                world.map().tile(15, y).is_some_and(|t| t.on_map)
            };
            // The centers are picked before the wood grows, which would part their region too.
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let computer = computers.computer(&world, 1);
            // The unit manager's records, whose Capitol record the centers read.
            computers.start(&mut world);
            computers.first_expansion(&computer, &mut world, 0);
            for y in 0..side {
                if wood && on(&world, y) {
                    #[allow(clippy::cast_precision_loss, reason = "a small map")]
                    world.spawn(0, 3, 15.5, y as f32 + 0.5, None).unwrap();
                }
            }
            world.build_sub_sectors();
            assert_eq!(world.area_at((10, 32)), world.area_at((17, 32)), "one continent");
            let parted = world.body_at((10, 32), false) != world.body_at((17, 32), false);
            assert_eq!(parted, wood, "the wood parts the groups");
            let anyone = computers.mineral_site(&computer, &world, (5, None), true);
            assert!(anyone.is_some(), "a home mine for anyone");
            let sent = computers.mineral_site(&computer, &world, (5, Some(citizen)), true);
            assert_eq!(sent.is_none(), wood, "a mine only on the citizen's own group");
            runs.push((wood, anyone, sent, world.checksum()));
        }
        assert_eq!(runs[0], runs[2], "the same game twice");
    }

    /// A Farm keeps off a bush by its hit points (`FUN_0063634a`: `+0x3c` at least 1, or a
    /// tree's class), not by whether it was killed.
    #[test]
    fn a_bush_out_of_hit_points_holds_no_farm_off() {
        let mut fixture = Fixture::sized(16);
        let bush = crate::classes::Class { unit_class: 1, tile_size: 1, ..fixture.classes[1] };
        fixture.classes.resize(56, crate::classes::Class::default());
        fixture.classes[usize::from(super::FOOD)] = bush;
        let mut world = fixture.world(5);
        let id = world.spawn(0, super::FOOD, 9.5, 9.5, None).unwrap();
        assert!(super::on_food(&world, (9, 9)), "a bush there");
        assert!(!super::on_food(&world, (10, 9)), "none beside");
        let at = world.index_of(id).unwrap();
        world.unit_mut(at).hit_points = 0;
        assert!(!super::on_food(&world, (9, 9)), "none left of it");
        world.unit_mut(at).hit_points = 1;
    }

    /// The anti-aircraft search (`FindAntiAircraftSite` 004665a0): the Capitol is not covered,
    /// so the rings round its footprint answer with the first tile where an AA gun, grown by a
    /// tile, passes the placement test, beside the Capitol but kept off its tile. With a gun standing there, within
    /// its range of the Capitol's tile, the Capitol is covered, and with no wonder and the
    /// Capitol's square the only one, the three passes find nothing.
    #[test]
    fn anti_aircraft_guns_cover_the_capitol() {
        let (mut fixture, attributes) = islands();
        // A reach of 4, past the town keep-out's 3.0, so that a gun kept off the Capitol's tile
        // can still cover it.
        fixture.classes[usize::from(AA_GUN)].range = 4.0;
        let mut world = fixture.world(5);
        // The first think explores the whole map for a computer player (`MarkAllTilesExplored`).
        (1..4).for_each(|p| world.set_sees_all(p, true));
        lay_out(&mut world, true);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let computer = computers.computer(&world, 1);
        let site = computers.anti_aircraft_site(&computer, &world, AA_GUN).expect("a site");
        let (x, y) = (i32::from(site.0), i32::from(site.1));
        // The Capitol's footprint is (11, 31) to (13, 33): the site is on a ring within the
        // gun's range, more than 3.0 from the Capitol's tile (`FUN_0046528a`).
        let ring = (x - 12).abs().max((y - 32).abs());
        assert!((2..=4).contains(&ring), "just outside the footprint: {ring}");
        assert!((x - 11) * (x - 11) + (y - 31) * (y - 31) > 9, "kept off the town");
        let gun_at = (f32::from(site.0) + 0.5, f32::from(site.1) + 0.5);
        let gun = world.spawn(1, AA_GUN, gun_at.0, gun_at.1, None).unwrap();
        assert_eq!(computers.anti_aircraft_site(&computer, &world, AA_GUN), None, "covered");
        // The gun's body covers it still, as the list keeps it until it is deleted (0055f947).
        let gun = world.index_of(gun).unwrap();
        world.unit_mut(gun).hit_points = 0;
        world.kill(gun);
        assert_eq!(computers.anti_aircraft_site(&computer, &world, AA_GUN), None, "a body");
    }

    /// The tower case sorts each ring with the library's sort (`StdSort_Stride8_00488a8d` in
    /// 004874f6), which past sixteen tiles does not keep ties in their order: on the full ring
    /// of three about a site whose drop site's middle lies at (+4, +2), the first tile after
    /// the three passed over is (+3, 0), where a stable sort would answer (+2, +3), as far.
    #[test]
    fn a_ring_s_ties_fall_as_the_library_leaves_them() {
        let (site, middle) = ((30, 30), (34, 32));
        let mut tiles = [(0i32, 0i32); 24];
        assert_eq!(super::whole_ring(site, 3, &mut tiles), 24, "a full ring");
        let away = |t: (i32, i32)| rts_engine::points::squared(t, middle);
        let mut stable = tiles;
        stable.sort_by_key(|t| away(*t));
        super::sort_by_distance(&mut tiles, middle);
        assert_eq!(tiles[super::TOWER_SKIP], (33, 30), "the original's first candidate");
        assert_eq!(stable[super::TOWER_SKIP], (32, 33), "a stable sort's");
        assert_eq!((away((33, 30)), away((32, 33))), (5, 5), "a tie");
    }

    /// The ring round a site beside the grid's edge is listed whole (00633338 asks nothing of
    /// the map), so of the three tiles passed over some may lie off it: about (0, 10) with the
    /// drop site's middle at (-3, 10), all three do, and the first one asked is still the fourth.
    #[test]
    fn a_ring_at_the_edge_keeps_its_tiles_off_the_map() {
        let mut tiles = [(9i32, 9i32); 16];
        assert_eq!(super::whole_ring((0, 10), 2, &mut tiles), 16, "none left out");
        assert_eq!((tiles[0], tiles[15]), ((-2, 12), (2, 8)), "from the top row's left end");
        super::sort_by_distance(&mut tiles, (-3, 10));
        assert!(tiles[..super::TOWER_SKIP].iter().all(|t| t.0 < 0), "passed over, off the map");
        assert_eq!(tiles[0], (-2, 10), "the nearest");
    }

    /// A wood one tree thick from edge to edge leaves one continent but parts its path areas
    /// and their land bodies. What asks those then stops at it: the builder search
    /// (`FUN_0048f463` compares the path areas of the site and the citizen), the placement test
    /// on an asked body (004686e0, `GetAreaBodyId_00425f9f` kind 2) and the bush search for a
    /// citizen (`FindFoodGatherSite_0048bba8`, the same); the bush is still found for the base,
    /// whose continent it asks. With no wood nothing is parted.
    #[test]
    fn a_wood_parts_the_land_for_builders_sites_and_bushes() {
        for wood in [false, true] {
            let (mut fixture, attributes) = islands();
            fixture.classes[3].unit_class = 1;
            fixture.classes[3].resource_type = 3;
            fixture.classes[3].blocks = true;
            let tree = fixture.classes[3];
            fixture.classes[55] =
                crate::classes::Class { resource_type: 2, resource_amount: 100, ..tree };
            let mut world = fixture.world(5);
            (1..4).for_each(|p| world.set_sees_all(p, true));
            let citizen = lay_out(&mut world, true);
            let bush = world.spawn(0, 55, 19.5, 30.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let mut computer = computers.computer(&world, 1);
            computer.base = (12, 32);
            computers.start(&mut world);
            let mut center = super::super::centers::Center::founded(bush, 2);
            center.enabled = true;
            world.centers[1].count = 1;
            world.centers[1].distance = 6;
            world.centers[1].centers[0] = center;
            for y in 0..world.map().side() {
                if wood && world.map().tile(15, y).is_some_and(|t| t.on_map) {
                    #[allow(clippy::cast_precision_loss, reason = "a small map")]
                    world.spawn(0, 3, 15.5, y as f32 + 0.5, None).unwrap();
                }
            }
            world.build_sub_sectors();
            let (home, beyond) = ((10, 32), (21, 33));
            assert_eq!(world.area_at(home), world.area_at(beyond), "one continent");
            assert_eq!(land_body(&world, home) != land_body(&world, beyond), wood, "parted");
            let builder = computers.nearest_builder(&world, 1, ((21, 33), BARRACKS));
            assert_eq!(builder, (!wood).then_some(citizen), "a builder of the site's path area");
            let key = (1, land_body(&world, home), BARRACKS);
            let fits = super::placement_test(&world, key, (beyond, 2), (false, false, false));
            assert_eq!(fits, !wood, "a site of the asked body");
            let far = (false, false);
            let sent = computers.food_site(&computer, &world, far, Some(citizen));
            assert_eq!(sent, (!wood).then_some(bush), "a bush the citizen's body holds");
            let anyone = computers.food_site(&computer, &world, far, None);
            assert_eq!(anyone, Some(bush), "the base asks its continent");
        }
    }
}

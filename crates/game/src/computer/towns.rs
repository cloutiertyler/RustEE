//! A player's towns (`EETown`, `notes/computer_players.md` 5.4.2) as the computer players and
//! triggers read them: once the game's start has switched the joins on, the list the world
//! keeps (`crate::town_list`); before it (a world no file or start made, the tests' fixtures),
//! rebuilt from the buildings.
//!
//! The rebuilt towns are a stand-in: a building joins every town with a member within 16 tiles
//! (`+0x94` = 0x100, squared, `FUN_004a7295`); with none it founds one; when it joins several,
//! they merge into the one with the most buildings, scanning from the back. They are rebuilt in
//! unit order, continents are not compared, walls count as other buildings, a building is one
//! tile, and a town's centre is its buildings' mean tile.

use crate::world::World;

/// Towns one player has at most.
pub const TOWNS_MAX: usize = crate::town_list::TOWNS_MAX;
/// Buildings considered per player at most, and so the tiles of all its towns' point sets.
pub const BUILDINGS_MAX: usize = crate::town_list::TILES_MAX;
/// Room for every town's tiles and then every town's hull vertices.
pub const POINTS_MAX: usize = BUILDINGS_MAX + crate::town_list::VERTICES_MAX;
/// The squared distance in tiles within which a town takes a building (`+0x94`).
const TOWN_REACH_SQUARED: i64 = 0x100;
const _: () = assert!(TOWN_REACH_SQUARED == 16 * 16, "sixteen tiles");

/// One town.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Town {
    /// Its buildings' summed threat values (`+0x78`).
    pub size: u32,
    /// The buildings it took (`+0x90`) and its point set's tiles (`+0x1c`).
    pub buildings: u32,
    pub tiles: u32,
    /// Its centre in tiles: the hull's centroid (`+0x44/+0x48`; rebuilt, its buildings' mean
    /// tile centre).
    pub centre: (f32, f32),
    /// Where its point set and its hull's vertices lie in the points [`towns_with_points`]
    /// fills: the first index and the count of each (all 0 from [`towns`]).
    pub first: u16,
    pub points: u16,
    pub hull_first: u16,
    pub hull_points: u16,
    /// The hull's box and the set's array (its first column and column count).
    pub bounds: (i32, i32, i32, i32),
    pub span: (i32, u32),
    /// The area of its first building's tile (`+0x70`, set by `EETown::AddTile` 004a69e3 for
    /// the first tile it takes), and whether a water area touching that area comes within ten
    /// tiles of one of its tiles (`+0x98`, [`water_within_reach`]).
    pub area: u16,
    pub near_water: bool,
    /// Its id (`+0x74`); 0 for a rebuilt one.
    pub id: u32,
}

impl Town {
    /// The town's point set (`EEAIArea +0x04`): its tiles, sorted and distinct.
    pub fn point_set<'a>(&self, points: &'a [(i32, i32)]) -> rts_engine::points::Sorted<'a> {
        let (first, count) = (usize::from(self.first), usize::from(self.points));
        assert!(first + count <= points.len(), "inside the points");
        assert!(count <= self.buildings as usize, "a tile per building at most");
        rts_engine::points::Sorted::new(&points[first..first + count])
    }

    /// The point set in its array as the container holds it, for its draws.
    pub fn columns<'a>(&self, points: &'a [(i32, i32)]) -> rts_engine::points::Spanned<'a> {
        let set = self.point_set(points);
        let spanned = rts_engine::points::Spanned::new(set, self.span.0, self.span.1);
        assert!(self.span.1 > 0 || self.points == 0, "points need columns");
        assert!(usize::from(self.points) == set.points().len(), "the town's tiles");
        spanned
    }
}

/// `player`'s towns, into `towns`; returns how many.
pub fn towns(world: &World<'_>, player: u8, towns: &mut [Town; TOWNS_MAX]) -> usize {
    let count = if world.towns_listed() {
        listed(world, player, towns, None)
    } else {
        build(world, player, towns, None)
    };
    assert!(count <= TOWNS_MAX, "a bounded list");
    assert!(towns[..count].iter().all(|t| t.points == 0), "no point sets asked for");
    count
}

/// `player`'s towns, into `towns`, with each town's point set (`EETown::AddTile` 004a69e3: a
/// building's tile, inserted into the area's sparse set) into `points`, sorted by x and then y,
/// without repeats, at [`Town::point_set`], and each one's hull's vertices after every set, at
/// [`hull`]. Returns how many towns.
pub fn towns_with_points(
    world: &World<'_>,
    player: u8,
    towns: &mut [Town; TOWNS_MAX],
    points: &mut [(i32, i32); POINTS_MAX],
) -> usize {
    let count = if world.towns_listed() {
        listed(world, player, towns, Some(points))
    } else {
        build(world, player, towns, Some(points))
    };
    assert!(count <= TOWNS_MAX, "a bounded list");
    // A listed town whose only tile its set dropped (a tile at x 0 left of the array) keeps its
    // place with no point and no hull (`town_list`).
    let whole = |t: &Town| t.points > 0 || t.hull_points == 0;
    assert!(towns[..count].iter().all(whole), "a hull only round tiles");
    count
}

/// The world's list of `player`'s towns (`crate::town_list`), with their point sets and kept
/// hulls when `points` is given.
fn listed(
    world: &World<'_>,
    player: u8,
    towns: &mut [Town; TOWNS_MAX],
    mut points: Option<&mut [(i32, i32); POINTS_MAX]>,
) -> usize {
    let list = world.town_list(player);
    let kept = list.towns();
    let mut cursor = 0usize;
    for (town, record) in towns.iter_mut().zip(kept) {
        #[allow(clippy::cast_precision_loss, reason = "map tiles")]
        let centre = (record.centre.0 as f32, record.centre.1 as f32);
        *town = Town {
            size: record.size,
            buildings: record.buildings,
            tiles: u32::from(record.tiles),
            centre,
            bounds: record.bounds,
            span: record.span,
            area: record.area,
            near_water: record.near_water,
            id: record.id,
            ..Town::default()
        };
        if let Some(points) = points.as_deref_mut() {
            let held = list.points_into(record.id, &mut points[cursor..BUILDINGS_MAX]);
            town.first = u16::try_from(cursor).expect("bounded by the pool");
            town.points = u16::try_from(held).expect("bounded by the pool");
            cursor += held;
        }
    }
    if let Some(points) = points {
        let mut cursor = BUILDINGS_MAX;
        for (town, record) in towns.iter_mut().zip(kept) {
            let held = list.vertices_into(record.id, &mut points[cursor..]);
            town.hull_first = u16::try_from(cursor).expect("bounded by the pool");
            town.hull_points = u16::try_from(held).expect("bounded by the pool");
            cursor += held;
        }
    }
    assert!(kept.len() <= TOWNS_MAX, "a bounded list");
    assert!(cursor <= BUILDINGS_MAX, "the tiles fit before the vertices");
    kept.len()
}

/// Whether a unit is one of `player`'s town buildings for the rebuilt towns: alive, owned,
/// and immobile with hit points (not a resource or scenery, which the world's slot owns).
fn town_building(world: &World<'_>, player: u8, unit: &crate::units::Unit) -> bool {
    let class = world.class_of(unit);
    let joins = unit.alive && unit.owner == player && class.maximum_velocity <= 0.0;
    assert!(player != 0, "the world has no towns");
    assert!(!joins || unit.owner != 0, "a player's building");
    joins
}

/// The towns, and their point sets when `points` is given.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
fn build(
    world: &World<'_>,
    player: u8,
    towns: &mut [Town; TOWNS_MAX],
    points: Option<&mut [(i32, i32); POINTS_MAX]>,
) -> usize {
    let mut tiles = [(0i32, 0i32); BUILDINGS_MAX];
    let mut threat = [0u32; BUILDINGS_MAX];
    let mut town_of = [usize::MAX; BUILDINGS_MAX];
    let mut buildings = 0usize;
    let mut count = 0usize;
    // Each town's first tile: a merge keeps the keeper's (`EETown::Merge` 004a6ace inserts
    // the other's tiles without `AddTile`).
    let mut founders = [(0i32, 0i32); TOWNS_MAX];
    for (_, unit) in world.owned_units(player).filter(|(_, u)| town_building(world, player, u)) {
        assert!(buildings < BUILDINGS_MAX, "room for a building");
        let (x, y) = unit.tile();
        let tile = (i32::try_from(x).unwrap_or(i32::MAX), i32::try_from(y).unwrap_or(i32::MAX));
        // The towns with a member within reach, in town order.
        let mut accepting = [false; TOWNS_MAX];
        for b in 0..buildings {
            let (dx, dy) = (i64::from(tiles[b].0 - tile.0), i64::from(tiles[b].1 - tile.1));
            if dx * dx + dy * dy <= TOWN_REACH_SQUARED {
                accepting[town_of[b]] = true;
            }
        }
        let keeper = match keeper(&accepting[..count], &town_of[..buildings]) {
            Some(keeper) => keeper,
            None => {
                assert!(count < TOWNS_MAX, "room for a town");
                founders[count] = tile;
                count += 1;
                count - 1
            }
        };
        // Merge every other accepting town into the keeper.
        for t in town_of[..buildings].iter_mut() {
            if accepting[*t] {
                *t = keeper;
            }
        }
        (tiles[buildings], threat[buildings], town_of[buildings]) =
            (tile, world.class_of(unit).threat_value, keeper);
        buildings += 1;
    }
    assert!(buildings <= BUILDINGS_MAX, "a bounded list of buildings");
    assert!(town_of[..buildings].iter().all(|t| *t < count), "every building in a town");
    let mut kept = 0usize;
    for t in 0..count {
        if town_of[..buildings].contains(&t) {
            founders[kept] = founders[t];
            kept += 1;
        }
    }
    let count = compact(&mut town_of[..buildings], count);
    assert_eq!(kept, count, "a founder per town kept");
    summarise(
        &tiles[..buildings],
        (&threat[..buildings], &town_of[..buildings]),
        &mut towns[..count],
    );
    for (t, town) in towns[..count].iter_mut().enumerate() {
        let (x, y) = founders[t];
        let on_map = u32::try_from(x).ok().zip(u32::try_from(y).ok());
        town.area = on_map.map_or(0, |(x, y)| world.map().area(x, y));
        let members = tiles[..buildings].iter().zip(&town_of[..buildings]);
        let mut own = members.filter(|(_, o)| **o == t).map(|(tile, _)| *tile);
        town.near_water =
            town.area != 0 && own.any(|tile| water_within_reach(world, town.area, tile));
    }
    if let Some(points) = points {
        gather(&tiles[..buildings], &town_of[..buildings], &mut towns[..count], points);
    }
    assert!(count <= TOWNS_MAX, "a bounded list");
    assert!(towns[..count].iter().all(|t| t.buildings > 0), "no empty town");
    count
}

/// Each town's tiles into `points`, grouped by town in town order, sorted and distinct.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
fn gather(tiles: &[(i32, i32)], town_of: &[usize], towns: &mut [Town], points: &mut [(i32, i32)]) {
    let mut cursor = 0usize;
    for (t, town) in towns.iter_mut().enumerate() {
        let first = cursor;
        for (tile, _) in tiles.iter().zip(town_of).filter(|(_, o)| **o == t) {
            points[cursor] = *tile;
            cursor += 1;
        }
        points[first..cursor].sort_unstable();
        // Two buildings on one tile insert it once.
        let mut kept = first;
        for i in first..cursor {
            if kept == first || points[kept - 1] != points[i] {
                points[kept] = points[i];
                kept += 1;
            }
        }
        cursor = kept;
        town.first = u16::try_from(first).expect("bounded by the buildings");
        town.points = u16::try_from(kept - first).expect("bounded by the buildings");
        town.span = (
            points[first].0,
            u32::try_from(points[kept - 1].0 - points[first].0 + 1).expect("sorted"),
        );
    }
    // Then each town's hull, built fresh, after every set.
    let mut at = BUILDINGS_MAX;
    for town in towns.iter_mut() {
        let (sets, vertices) = points.split_at_mut(BUILDINGS_MAX);
        let set = town.point_set(sets);
        let mut scratch = [(0i32, 0i32); BUILDINGS_MAX + 1];
        let hull = rts_engine::points::Hull::of(&set, &mut scratch[..set.points().len() + 1]);
        let count = hull.vertices().len();
        assert!(count <= POINTS_MAX - at, "room for a town's hull");
        vertices[at - BUILDINGS_MAX..at - BUILDINGS_MAX + count]
            .copy_from_slice(&hull.vertices()[..count]);
        (town.hull_first, town.hull_points) =
            (u16::try_from(at).expect("bounded"), u16::try_from(count).expect("bounded"));
        town.bounds = hull.bounds();
        at += count;
    }
    assert!(at <= POINTS_MAX, "the vertices fit after the sets");
    assert!(cursor <= tiles.len(), "a tile per building at most");
    assert!(towns.iter().all(|t| t.points > 0 || t.buildings == 0), "a town has a tile");
}

/// The town a building joins among the accepting ones: the one with the most buildings,
/// scanned from the back, so a tie goes to the later; `None` when none accepts.
fn keeper(accepting: &[bool], town_of: &[usize]) -> Option<usize> {
    let members = |t: usize| town_of.iter().filter(|o| **o == t).count();
    let mut kept: Option<(usize, usize)> = None;
    for t in (0..accepting.len()).rev().filter(|t| accepting[*t]) {
        let n = members(t);
        if kept.is_none_or(|(_, most)| n > most) {
            kept = Some((t, n));
        }
    }
    assert!(kept.is_none_or(|(t, _)| accepting[t]), "the keeper accepted");
    assert!(kept.is_none_or(|(_, n)| n > 0), "an accepting town has members");
    kept.map(|(t, _)| t)
}

/// Renumbers the towns still holding buildings from 0, in order; returns how many remain.
fn compact(town_of: &mut [usize], count: usize) -> usize {
    let mut renumber = [usize::MAX; TOWNS_MAX];
    let mut kept = 0usize;
    for (t, number) in renumber.iter_mut().enumerate().take(count) {
        if town_of.contains(&t) {
            *number = kept;
            kept += 1;
        }
    }
    for t in town_of.iter_mut() {
        *t = renumber[*t];
    }
    assert!(kept <= count, "merging only removes");
    assert!(town_of.iter().all(|t| *t < kept), "every building in a town");
    kept
}

/// Each town's size, building count and centre.
fn summarise(tiles: &[(i32, i32)], (threat, town_of): (&[u32], &[usize]), towns: &mut [Town]) {
    let mut sums = [(0i64, 0i64); TOWNS_MAX];
    towns.fill(Town::default());
    for ((tile, value), t) in tiles.iter().zip(threat).zip(town_of) {
        towns[*t].size = towns[*t].size.saturating_add(*value);
        towns[*t].buildings += 1;
        towns[*t].tiles += 1;
        sums[*t] = (sums[*t].0 + i64::from(tile.0), sums[*t].1 + i64::from(tile.1));
    }
    for (town, sum) in towns.iter_mut().zip(sums) {
        #[allow(clippy::cast_precision_loss, reason = "map tiles")]
        let n = town.buildings.max(1) as f32;
        #[allow(clippy::cast_precision_loss, reason = "map tiles")]
        let centre = (sum.0 as f32 / n + 0.5, sum.1 as f32 / n + 0.5);
        assert!(centre.0.is_finite() && centre.1.is_finite(), "a centre on the map");
        town.centre = centre;
    }
    assert_eq!(tiles.len(), threat.len(), "a value per building");
    assert_eq!(
        towns.iter().map(|t| t.buildings as usize).sum::<usize>(),
        tiles.len(),
        "every building counted once"
    );
}

/// The squared distance under which a water area's tile makes a town near water
/// (`EETown::UpdateNearAdjacentAreaFlag_004a6bca`: `IntPointSquaredDistance < 0x65`).
const NEAR_WATER_SQUARED: i32 = 0x65;
/// The tiles the search reaches on each side: the largest `d` with `d² < 0x65`.
const NEAR_WATER_REACH: i32 = 10;
const _: () = assert!(NEAR_WATER_REACH * NEAR_WATER_REACH < NEAR_WATER_SQUARED);
const _: () = assert!((NEAR_WATER_REACH + 1) * (NEAR_WATER_REACH + 1) >= NEAR_WATER_SQUARED);

/// Whether a tile of a water area touching `area` lies within ten tiles of `tile`: the
/// near-water flag of the towns derived from the buildings when the world keeps no town list,
/// measured from the town's tiles. The world's list measures from the hull as the original
/// does ([`water_near_hull`]), which can see water beside a hull edge further from every tile.
pub fn water_within_reach(world: &World<'_>, area: u16, (x, y): (i32, i32)) -> bool {
    let continents = world.continents();
    let water = |a: u16| {
        continents.area(a).is_some_and(|r| r.kind == crate::continents::WATER)
            && continents.adjacent(area, a)
    };
    let mut found = false;
    for dy in -NEAR_WATER_REACH..=NEAR_WATER_REACH {
        for dx in -NEAR_WATER_REACH..=NEAR_WATER_REACH {
            if found || dx * dx + dy * dy >= NEAR_WATER_SQUARED {
                continue;
            }
            let (Ok(tx), Ok(ty)) = (u32::try_from(x + dx), u32::try_from(y + dy)) else {
                continue;
            };
            found = water(world.map().area(tx, ty));
        }
    }
    assert!(area != 0, "a town lies in an area");
    assert!(!found || continents.count() > 1, "water beside land is a second area");
    found
}

/// The town's near-water flag as the world's town list keeps it
/// (`EETown::UpdateNearAdjacentAreaFlag_004a6bca`, read with the disassembly): the areas the
/// matrix marks beside the town's continent `area` (`FUN_00425541`), from the last, and for each
/// of kind 2 the water area's slot 7 (`EEAIArea::GetClosestPoints` 0041143b) with the town:
/// every point of the water area (`U2DSparseArrayPointContainer::BuildPointList`), from the
/// back, against its nearest point on the town's kept hull (the hull's own slot 5,
/// `U2DPolygon<>::virtual_5` 0041553f, [`crate::herds::closest_on_hull`], asked even for a
/// point inside the hull), the least squared distance kept; the flag is whether it is under
/// 0x65. Only the least matters, so the port asks the area's tiles within ten of the hull's box
/// (a nearest point lies in the box, the vertices being whole tiles), in any order.
pub fn water_near_hull(world: &World<'_>, area: u16, vertices: &[(i32, i32)]) -> bool {
    assert!(area != 0, "a town lies in an area");
    assert!(!vertices.is_empty(), "a town with tiles has a hull");
    let continents = world.continents();
    let water = |a: u16| {
        continents.area(a).is_some_and(|r| r.kind == crate::continents::WATER)
            && continents.adjacent(area, a)
    };
    let side = i32::try_from(world.map().side()).expect("a map side");
    let (low, high) = vertices.iter().fold(((i32::MAX, i32::MAX), (i32::MIN, i32::MIN)), |b, v| {
        ((b.0.0.min(v.0), b.0.1.min(v.1)), (b.1.0.max(v.0), b.1.1.max(v.1)))
    });
    let (x_first, y_first) = ((low.0 - NEAR_WATER_REACH).max(0), (low.1 - NEAR_WATER_REACH).max(0));
    let (x_last, y_last) =
        ((high.0 + NEAR_WATER_REACH).min(side - 1), (high.1 + NEAR_WATER_REACH).min(side - 1));
    for y in y_first..=y_last {
        for x in x_first..=x_last {
            let on_map =
                (u32::try_from(x).expect("held at 0"), u32::try_from(y).expect("held at 0"));
            let tile_area = world.map().area(on_map.0, on_map.1);
            if !water(tile_area) {
                continue;
            }
            let nearest = crate::herds::closest_on_hull(vertices, (x, y));
            if rts_engine::points::squared(nearest, (x, y)) < i64::from(NEAR_WATER_SQUARED) {
                assert!(continents.count() > 1, "water beside land is a second area");
                return true;
            }
        }
    }
    false
}

/// Tries `EETown::GetRandomPoint` makes in the town's box (`local_8` = 0xf, counted to −1).
const BOX_TRIES: u32 = 16;

/// The town's hull (`EEAIArea +0x20`) as kept, its vertices among `points`.
pub fn hull<'v>(town: &Town, points: &'v [(i32, i32)]) -> rts_engine::points::Hull<'v> {
    let (first, count) = (usize::from(town.hull_first), usize::from(town.hull_points));
    assert!(first + count <= points.len(), "inside the points");
    assert!(town.points == 0 || count > 0, "a town has a hull");
    rts_engine::points::Hull::kept(&points[first..first + count], town.bounds)
}

/// Whether the town's area holds `point` (`FUN_0040dd2e`, disassembled): its hull does
/// (`FUN_0040dda4`: the box, then slot 11) and its point set does (`Contains`), so only on one
/// of its buildings' tiles.
pub fn area_contains(town: &Town, points: &[(i32, i32)], point: (i32, i32)) -> bool {
    let inside = hull(town, points).contains(point);
    let held = inside && town.point_set(points).contains(point);
    assert!(!held || inside, "held only inside the hull");
    assert!(!held || town.points > 0, "held in a set with points");
    held
}

/// `FindUnitTown` (005ecb95) over the owner's `towns` and their `points`: the towns from the
/// first, the first whose area holds `point` ([`area_contains`], `FUN_0040dd2e`) at once, else
/// the one whose kept hull's nearest point (the polygon's slot 5 at `+0x20`, 0041553f,
/// disassembled at 005ecbfc, which measures to an edge even from inside;
/// `crate::herds::closest_on_hull`) lies closest (`FUN_00409914`, squared, the first of
/// equals); `None` with no town.
pub fn find_unit_town(towns: &[Town], points: &[(i32, i32)], point: (i32, i32)) -> Option<usize> {
    let mut found = None;
    let mut best_squared = i64::from(i32::MAX);
    for (t, town) in towns.iter().enumerate() {
        if area_contains(town, points, point) {
            return Some(t);
        }
        let (first, held) = (usize::from(town.hull_first), usize::from(town.hull_points));
        let nearest = crate::herds::closest_on_hull(&points[first..first + held], point);
        let squared = rts_engine::points::squared(nearest, point);
        if squared < best_squared {
            (found, best_squared) = (Some(t), squared);
        }
    }
    assert!(found.is_some() || towns.is_empty(), "a town when there are towns");
    assert!(found.is_none_or(|t| t < towns.len()), "one of the towns");
    found
}

/// `EEPlayer::GetNearestTown` (005563f1) over `towns` and their `points`: the towns from the
/// back, with `area` given only those whose area (`+0x70`) is it (`GetTileAreaId_00412f4c` of
/// the point, compared as a short), the one whose nearest point (slot 5, `GetClosestPoint`)
/// lies closest (`IntPointSquaredDistance`), the first found among equals; `None` when no town
/// qualifies.
pub fn nearest_town(
    towns: &[Town],
    points: &[(i32, i32)],
    point: (i32, i32),
    area: Option<u16>,
) -> Option<usize> {
    let mut found: Option<(usize, i64)> = None;
    for (t, town) in towns.iter().enumerate().rev() {
        if area.is_some_and(|area| town.area != area) {
            continue;
        }
        let squared = rts_engine::points::squared(town.point_set(points).closest(point), point);
        if found.is_none_or(|(_, best)| squared < best) {
            found = Some((t, squared));
        }
    }
    assert!(found.is_none_or(|(t, _)| t < towns.len()), "one of the towns");
    assert!(found.is_some() || area.is_some() || towns.is_empty(), "any town answers");
    found.map(|(t, _)| t)
}

/// `EEAIArea::GetClosestHullPoint` (slot 6, 004113e2) of `town`: `point` itself when the hull
/// holds it (`FUN_0040dda4`), else the hull's nearest point (`crate::herds::closest_on_hull`).
pub fn closest_hull_point(town: &Town, points: &[(i32, i32)], point: (i32, i32)) -> (i32, i32) {
    let hull = hull(town, points);
    if hull.contains(point) {
        return point;
    }
    let (first, count) = (usize::from(town.hull_first), usize::from(town.hull_points));
    let closest = crate::herds::closest_on_hull(&points[first..first + count], point);
    assert!(count > 0 || closest == point, "an empty hull answers the point");
    assert!(first + count <= points.len(), "inside the points");
    closest
}

/// Whether the town `unit` stands in for its owner ([`find_unit_town`]) is near water (its
/// `+0x98`); none with no town.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
pub fn unit_town_near_water(world: &World<'_>, unit: &crate::units::Unit) -> Option<bool> {
    if unit.owner == 0 {
        return None;
    }
    let mut towns = [Town::default(); TOWNS_MAX];
    let mut points = [(0i32, 0i32); POINTS_MAX];
    let count = towns_with_points(world, unit.owner, &mut towns, &mut points);
    // The tile the unit keeps (`+0x1c`, `+0x20`, 005ecb95), a building's low corner.
    let (x, y) = world.anchor(unit);
    let tile = (i32::try_from(x).unwrap_or(i32::MAX), i32::try_from(y).unwrap_or(i32::MAX));
    let town = find_unit_town(&towns[..count], &points, tile);
    assert!(count <= TOWNS_MAX, "a bounded list");
    assert!(town.is_none_or(|t| t < count), "one of the owner's towns");
    town.map(|t| towns[t].near_water)
}

/// The id of the town the unit that keeps `tile` (`+0x1c`, `+0x20`, a building's low corner) of
/// `player`'s belongs to ([`find_unit_town`]'s `+0x74`), 0 with no town.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
pub fn unit_town_id(world: &World<'_>, player: u8, (x, y): (u32, u32)) -> u32 {
    let mut towns = [Town::default(); TOWNS_MAX];
    let mut points = [(0i32, 0i32); POINTS_MAX];
    let count = towns_with_points(world, player, &mut towns, &mut points);
    let tile = (i32::try_from(x).unwrap_or(i32::MAX), i32::try_from(y).unwrap_or(i32::MAX));
    let town = find_unit_town(&towns[..count], &points, tile);
    assert!(count <= TOWNS_MAX, "a bounded list");
    assert!(town.is_none_or(|t| t < count), "one of the player's towns");
    town.map_or(0, |t| towns[t].id)
}

/// The id of `player`'s own town nearest `point` ([`nearest_own_town`]), 0 with none.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
pub fn nearest_own_town_id(world: &World<'_>, player: u8, point: (i32, i32)) -> u32 {
    let mut towns = [Town::default(); TOWNS_MAX];
    let mut points = [(0i32, 0i32); POINTS_MAX];
    let count = towns_with_points(world, player, &mut towns, &mut points);
    let town = nearest_own_town(&towns[..count], &points, point);
    assert!(count <= TOWNS_MAX, "a bounded list");
    assert!(town.is_some() || count == 0, "a town when there are towns");
    town.map_or(0, |(t, _)| towns[t].id)
}

/// `FindNearestOwnTown` (0055691a, disassembled) over `towns` and their `points`: the towns
/// from the back. The first whose hull holds `point` is taken at once, with `point` itself.
/// Else the first examined (the back town) is the answer, its nearest point (slot 5,
/// `GetClosestPoint`) the point. A later town nearer than that replaces the point but not the
/// town, and sets the best distance to 0 (it measures the new point against itself), so
/// nothing after it replaces it again **[sure, as disassembled: two original bugs, kept]**.
pub fn nearest_own_town(
    towns: &[Town],
    points: &[(i32, i32)],
    point: (i32, i32),
) -> Option<(usize, (i32, i32))> {
    let mut found: Option<(usize, (i32, i32))> = None;
    let mut best_squared = 0i64;
    for (t, town) in towns.iter().enumerate().rev() {
        if hull(town, points).contains(point) {
            return Some((t, point));
        }
        let nearest = town.point_set(points).closest(point);
        let squared = rts_engine::points::squared(nearest, point);
        match found {
            None => {
                found = Some((t, nearest));
                best_squared = squared;
            }
            Some((kept, _)) if squared < best_squared => {
                found = Some((kept, nearest));
                best_squared = 0;
            }
            Some(_) => {}
        }
    }
    assert!(found.is_none_or(|(t, _)| t + 1 == towns.len()), "the back town");
    assert!(found.is_some() || towns.is_empty(), "a town when there are towns");
    found
}

/// `EETown::GetRandomPoint` (slot 8, 004a6da1, disassembled): up to sixteen points of the
/// hull's box, x then y each `U(0, extent)` from its low side (`FUN_005531c2`), until one is
/// on the grid (`MapGetTileAtPoint` 0040dd00) and inside the hull (`FUN_0040dda4`); then the
/// area's (`EEAIArea::GetRandomPoint` 004115b4: the sparse set's draw, (0, 0) for none).
pub fn random_point(world: &mut World<'_>, town: &Town, points: &[(i32, i32)]) -> (i32, i32) {
    let hull = hull(town, points);
    let (x_min, y_min, x_max, y_max) = hull.bounds();
    let side = i32::try_from(world.map().side()).expect("a bounded map");
    for _ in 0..BOX_TRIES {
        let dx = world.random_integer(0, u32::try_from(x_max - x_min).expect("a box"));
        let dy = world.random_integer(0, u32::try_from(y_max - y_min).expect("a box"));
        let (dx, dy) = (i32::try_from(dx).expect("a box"), i32::try_from(dy).expect("a box"));
        let point = (x_min + dx, y_min + dy);
        let on_grid = (0..side).contains(&point.0) && (0..side).contains(&point.1);
        if on_grid && hull.contains(point) {
            return point;
        }
    }
    let set = town.point_set(points);
    let (_, random) = world.map_and_random();
    let point = rts_engine::points::random_point(&town.columns(points), random);
    assert!(set.contains(point) || set.points().is_empty(), "a point of the set");
    assert!(town.points > 0 || point == (0, 0), "none from an empty set");
    point
}

/// An area's tiles as the continent's sparse set holds them (`EEAIContinent`, made from its
/// flood's tiles by `Create`, `FUN_00419ae0`): the columns of its box, each column's runs of
/// tiles the map labels with its id.
struct AreaColumns<'m, 'a> {
    map: &'m crate::map::Map<'a>,
    /// What the map labels a tile with: its area ([`crate::map::Map::area`]) or its path area.
    label: fn(&crate::map::Map<'a>, u32, u32) -> u16,
    id: u16,
    bounds: (u16, u16, u16, u16),
}

impl AreaColumns<'_, '_> {
    /// Run `k` of column `x`, or the run count when `k` is past them.
    fn walk(&self, x: i32, k: u32) -> Result<(i32, i32), u32> {
        let (_, y_min, _, y_max) = self.bounds;
        assert!(y_min <= y_max, "a box");
        let x = u32::try_from(x).expect("a column of the box");
        let (mut runs, mut first) = (0u32, None);
        for y in u32::from(y_min)..=u32::from(y_max) + 1 {
            let held = y <= u32::from(y_max) && (self.label)(self.map, x, y) == self.id;
            match (held, first) {
                (true, None) => first = Some(y),
                (false, Some(start)) => {
                    if runs == k {
                        let last = i32::try_from(y - 1).expect("a tile");
                        return Ok((i32::try_from(start).expect("a tile"), last));
                    }
                    runs += 1;
                    first = None;
                }
                _ => {}
            }
        }
        Err(runs)
    }
}

impl rts_engine::points::Columns for AreaColumns<'_, '_> {
    fn span(&self) -> (i32, u32) {
        let (x_min, _, x_max, _) = self.bounds;
        assert!(x_min <= x_max, "a box");
        (i32::from(x_min), u32::from(x_max - x_min) + 1)
    }

    fn run_count(&self, x: i32) -> u32 {
        let runs = self.walk(x, u32::MAX).expect_err("no run that far");
        assert!(runs <= u32::from(self.bounds.3 - self.bounds.1) / 2 + 1, "runs are apart");
        runs
    }

    fn run(&self, x: i32, k: u32) -> (i32, i32) {
        let run = self.walk(x, k).expect("a run of the column");
        assert!(run.0 <= run.1, "a run holds a tile");
        run
    }
}

/// `EEAIArea::GetRandomPoint` (slot 8, 004115b4) of the area record `id`
/// (`GetAreaRecordAtTile` 0041c537): a draw over its tiles; (0, 0) for no record.
pub fn area_random_point(world: &mut World<'_>, id: u16) -> (i32, i32) {
    let Some(area) = world.continents().area(id).copied() else { return (0, 0) };
    let (map, random) = world.map_and_random();
    let columns = AreaColumns { map, label: |m, x, y| m.area(x, y), id, bounds: area.bounds };
    let point = rts_engine::points::random_point(&columns, random);
    let (x, y) = (u32::try_from(point.0).unwrap_or(0), u32::try_from(point.1).unwrap_or(0));
    assert!(world.map().area(x, y) == id, "a tile of the area");
    assert!(area.tiles > 0, "a record has tiles");
    point
}

/// `EEAIArea::GetRandomPoint` (004115b4, which `EEAIPathArea` keeps as its slot 8) of the region
/// `id` (the manager's table `+0x80`, `FUN_0049c634`): a draw over its tiles; `None` for no
/// region, which the original does not ask about.
pub fn region_random_point(world: &mut World<'_>, id: u16) -> Option<(i32, i32)> {
    let region = *world.path_areas().get(id)?;
    let (map, random) = world.map_and_random();
    let label = |m: &crate::map::Map<'_>, x, y| m.path_area(x, y);
    let columns = AreaColumns { map, label, id, bounds: region.bounds };
    let point = rts_engine::points::random_point(&columns, random);
    assert!(region.tiles > 0, "a live path area has tiles");
    assert!(point.0 >= i32::from(region.bounds.0), "inside its box");
    Some(point)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{TOWNS_MAX, Town, World, compact, keeper, summarise};

    /// A building that several towns take merges them into the one with the most buildings, a
    /// tie going to the later town (the scan runs from the back); emptied towns are renumbered
    /// away; a town's size is its buildings' threat values and its centre their mean tile.
    #[test]
    fn towns_merge_into_the_largest() {
        // Towns 0 and 2 accept; town 0 has two buildings, town 2 one: town 0 keeps.
        let town_of = [0usize, 0, 1, 2];
        assert_eq!(keeper(&[true, false, true], &town_of), Some(0));
        // A tie (one building each) goes to the later town.
        assert_eq!(keeper(&[false, true, true], &town_of), Some(2));
        assert_eq!(keeper(&[false, false, false], &town_of), None, "nobody accepts");
        // Town 1 merged into 2: renumbered to 0 (the old 0) and 1 (the old 2).
        let mut merged = [0usize, 0, 2, 2];
        assert_eq!(compact(&mut merged, 3), 2);
        assert_eq!(merged, [0, 0, 1, 1]);
        let mut towns = [Town::default(); TOWNS_MAX];
        let tiles = [(2, 2), (4, 2), (10, 10), (10, 12)];
        summarise(&tiles, (&[5, 1, 2, 2], &merged), &mut towns[..2]);
        assert_eq!((towns[0].size, towns[0].buildings), (6, 2));
        assert_eq!(towns[1].centre, (10.5, 11.5), "the mean tile's centre");
    }

    /// Point sets gather each town's tiles sorted and once each. `FindNearestOwnTown` takes
    /// the back town, with its nearest point; a nearer town in front replaces only the point;
    /// a town whose hull holds the position is taken with the position itself.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn the_nearest_town_keeps_the_back_town() {
        let mut towns = [Town { buildings: 2, ..Town::default() }; 3];
        let tiles = [(30, 3), (10, 10), (2, 2), (10, 10), (2, 4), (30, 1)];
        let mut points = [(0, 0); super::POINTS_MAX];
        super::gather(&tiles, &[2, 1, 0, 1, 0, 2], &mut towns, &mut points);
        assert_eq!(towns.map(|t| (t.first, t.points)), [(0, 2), (2, 1), (3, 2)]);
        assert_eq!(points[..5], [(2, 2), (2, 4), (10, 10), (30, 1), (30, 3)]);
        // Each hull's vertices follow every set's tiles.
        assert_eq!(towns.map(|t| t.hull_points), [2, 1, 2]);
        let points = &points[..];
        // From (9, 9): town 2 (back) first, nearest (30, 3); town 1 is nearer: the point
        // moves to (10, 10) but the town stays 2; town 0 is not nearer than "0".
        assert_eq!(super::nearest_own_town(&towns, points, (9, 9)), Some((2, (10, 10))));
        // (2, 3) lies inside town 0's hull (the segment (2, 2)..(2, 4)): taken at once.
        assert_eq!(super::nearest_own_town(&towns, points, (2, 3)), Some((0, (2, 3))));
        assert!(!super::area_contains(&towns[0], points, (2, 3)), "not one of its tiles");
        assert!(super::area_contains(&towns[0], points, (2, 4)), "one of its tiles");
        assert_eq!(super::nearest_own_town(&[], points, (2, 3)), None);
    }

    /// A town's random point (`EETown::GetRandomPoint`) lies in its hull: an L of three
    /// buildings, drawn many times, never off the triangle; the same draws from one seed.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn town_points_fall_inside_the_hull() {
        let mut runs = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let mut world = fixture.world(7);
            for (x, y) in [(20.5, 20.5), (28.5, 20.5), (20.5, 28.5)] {
                world.spawn(1, 4, x, y, None).unwrap();
            }
            let mut towns = [Town::default(); TOWNS_MAX];
            let mut points = [(0, 0); super::POINTS_MAX];
            assert_eq!(super::towns_with_points(&world, 1, &mut towns, &mut points), 1);
            let mut drawn = std::vec::Vec::new();
            for _ in 0..50 {
                let (x, y) = super::random_point(&mut world, &towns[0], &points);
                assert!(x >= 20 && y >= 20 && (x - 20) + (y - 20) <= 8, "({x}, {y}) inside");
                drawn.push((x, y));
            }
            let area = world.area_at((20, 20));
            let (x, y) = super::area_random_point(&mut world, area);
            assert_eq!(world.area_at((x as u32, y as u32)), area, "a tile of the area");
            runs.push((drawn, world.random_state()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }
    /// The near-water flag (`EETown::UpdateNearAdjacentAreaFlag_004a6bca`): a sea from column
    /// 30 touches the land, so a town whose building stands at x 20 (squared distance 100 to
    /// the sea) is near water; one at x 19 (121) is not, nor is a town on a map with no water.
    /// The town's area is its first building's.
    #[test]
    fn a_town_is_near_water_within_ten_tiles() {
        let flag = |x: u16, sea: bool| {
            let mut fixture = crate::world::tests::Fixture::sized(24);
            let mut world = fixture.world(7);
            let side = world.map().side();
            for tx in 30..side {
                for ty in 0..side {
                    if sea {
                        world.map_mut().set_class(tx, ty, crate::map::TILE_CLASS_DEEP_WATER);
                    }
                }
            }
            world.analyze_map();
            world.spawn(1, 4, f32::from(x) + 0.5, 24.5, None).unwrap();
            let mut towns = [Town::default(); TOWNS_MAX];
            assert_eq!(super::towns(&world, 1, &mut towns), 1);
            assert_eq!(towns[0].area, world.map().area(u32::from(x), 24), "its first tile's area");
            towns[0].near_water
        };
        assert!(flag(20, true), "ten tiles from the sea");
        assert!(!flag(19, true), "eleven tiles");
        assert!(!flag(20, false), "no water at all");
    }

    /// The town list's near-water flag (`EETown::UpdateNearAdjacentAreaFlag_004a6bca`) measures
    /// each water tile against the hull's nearest point (`GetClosestPoints` 0041143b with
    /// `U2DPolygon<>::virtual_5` 0041553f), not the town's tiles: a pond whose nearest tile is
    /// ten from the middle of a two-building hull's edge counts, though it is more than ten
    /// from either building; either building alone is too far, and a pond a tile further is
    /// not near.
    #[test]
    fn a_town_is_near_water_by_its_hull_not_its_tiles() {
        const EDGE: [(i32, i32); 2] = [(25, 25), (25, 45)];
        let pond = |pond_x: u32, ask: &dyn Fn(&World<'_>, u16) -> bool| {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let mut world = fixture.world(7);
            for tx in pond_x..pond_x + 6 {
                for ty in 33..38 {
                    world.map_mut().set_class(tx, ty, crate::map::TILE_CLASS_DEEP_WATER);
                }
            }
            world.analyze_map();
            let area = world.map().area(25, 25);
            assert_ne!(area, world.map().area(pond_x, 35), "the pond is its own");
            ask(&world, area)
        };
        let by_hull = |vertices: &'static [(i32, i32)]| {
            move |world: &World<'_>, area: u16| super::water_near_hull(world, area, vertices)
        };
        assert!(pond(35, &by_hull(&EDGE)), "ten from the edge's foot");
        assert!(!pond(36, &by_hull(&EDGE)), "eleven from it");
        assert!(!pond(35, &by_hull(&EDGE[..1])), "the first building alone");
        assert!(!pond(35, &by_hull(&EDGE[1..])), "the second alone");
        let by_tiles = |world: &World<'_>, area: u16| {
            EDGE.iter().any(|t| super::water_within_reach(world, area, *t))
        };
        assert!(!pond(35, &by_tiles), "the tiles' measure would not see it");
    }

    /// `FindUnitTown` (005ecb95): towns from the first, one whose area holds the point taken at
    /// once, else the nearest by its closest point, the first of equals; none without towns.
    #[test]
    fn a_unit_s_town_is_the_one_it_stands_in_else_the_nearest() {
        let points = [(5, 5), (20, 5), (12, 5)];
        let town = |first: u16| {
            let (x, y) = points[usize::from(first)];
            let (points, bounds) = (1, (x, y, x, y));
            Town {
                first,
                points,
                buildings: 1,
                hull_first: first,
                hull_points: 1,
                bounds,
                ..Town::default()
            }
        };
        let towns = [town(0), town(1), town(2)];
        assert_eq!(super::find_unit_town(&towns, &points, (20, 5)), Some(1), "stands in it");
        assert_eq!(super::find_unit_town(&towns, &points, (9, 5)), Some(2), "nearest");
        assert_eq!(super::find_unit_town(&towns[..2], &points, (12, 9)), Some(0), "the first tie");
        assert_eq!(super::find_unit_town(&[], &points, (12, 9)), None, "no town");
    }

    /// `GetNearestTown` (005563f1): from the back, a tie keeps the later town (found first),
    /// and with an area given only the towns on it answer; the slot 6 point is the tile itself
    /// inside the hull and the hull's nearest point outside it.
    #[test]
    fn the_nearest_town_on_an_area_is_found_from_the_back() {
        let points = [(5, 5), (20, 5), (12, 5)];
        let town = |first: u16, area: u16| {
            let (x, y) = points[usize::from(first)];
            Town {
                first,
                points: 1,
                buildings: 1,
                hull_first: first,
                hull_points: 1,
                bounds: (x, y, x, y),
                area,
                ..Town::default()
            }
        };
        let towns = [town(0, 1), town(1, 2), town(2, 1)];
        assert_eq!(super::nearest_town(&towns, &points, (16, 5), None), Some(2), "a tie: the back");
        assert_eq!(super::nearest_town(&towns, &points, (19, 5), Some(1)), Some(2), "on area 1");
        assert_eq!(super::nearest_town(&towns, &points, (19, 5), None), Some(1), "any area");
        assert_eq!(super::nearest_town(&towns, &points, (19, 5), Some(3)), None, "none on 3");
        assert_eq!(super::closest_hull_point(&towns[1], &points, (20, 5)), (20, 5), "inside");
        assert_eq!(super::closest_hull_point(&towns[1], &points, (23, 9)), (20, 5), "the vertex");
    }
}

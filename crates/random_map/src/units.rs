//! Stages 15 and 18: the start areas reserved, then the starting units and walls
//! (`EERandomMap::ReserveStartAreas_0066e482`, `EERandomMap::PlaceStartingUnitsAndWalls_0066b921`,
//! `EERandomMap::PlaceWall_0066c8ea`; `notes/random_maps.md` 5.10 and 5.13).
//!
//! Stage 15, before the resources: for each player in record order, every `PlaceUnit`-family
//! statement marks its footprint occupied at `floor(start + (a, b))` (the ring forms too, their
//! radii read as offsets), every `PlaceWall` line is marked, and then every cliff tile.
//!
//! Stage 18, after the forests: for each player in record order, each statement in script
//! order. A land citizen past the player's starting-citizen count is skipped before any draw.
//! `PlaceUnit(unit, dx, dy[, facing])` stands at exactly `start + (dx, dy)`; `PlaceWorldUnit`
//! likewise for the world. The ring forms try up to `MaxLoopCount` times, each drawing an angle
//! `NextInSeries/2³¹ · 2π − π` and a radius from R0, the point
//! `start + (r cos a, r cos(π/2 − a))`; its tile must be on the map, of a tile class the unit may
//! enter, its footprint (half-size the unit's tile size) all on the map and free, and the four
//! corners `(x−1, y−1)` to `(x+2, y+2)` on the map; then the unit's footprint is marked and it
//! stands at the tile's centre. A unit whose tile is off the map is not placed. A placed
//! resource repaints its tile with its type's `ResourceTerrainTexture`. Then the player's walls.
//! Last, the herds' animals, at their own points, for the world.

use crate::catalog::{CLIFF, Catalog, UnitInfo, floor, placed, wall_box};
use crate::cliffs::Cliff;
use crate::heights::vertex_height;
use crate::paint::Paint;
use crate::positions::Starts;
use crate::resources::{Animal, Placement, kind};
use crate::settings::{Generators, Resolved, Settings};
use rts_engine::scalar::cos;

const PI: f32 = core::f32::consts::PI;
/// Degrees to radians as the DLL stores a facing (`DAT_10017308`).
const RADIANS_PER_DEGREE: f32 = 0.017_453_292;
/// Starting units one map places at most, herds' animals included.
pub const START_UNITS_MAX: usize = 2048 + crate::resources::ANIMALS_MAX;
/// Tiles one wall line covers at most.
const WALL_TILES_MAX: usize = crate::corridors::LINE_MAX;

/// A placed starting unit: where, whose (0 the world), its unit as the script names it, and
/// its facing in radians.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StartUnit<'s> {
    pub x: f32,
    pub y: f32,
    pub owner: u8,
    pub unit: &'s [u8],
    pub facing: f32,
}

/// One `PlaceUnit`-family statement.
#[derive(Clone, Copy, Debug)]
struct Placing<'s> {
    unit: &'s [u8],
    numbers: (f32, f32),
    facing: f32,
    world: bool,
    ring: bool,
}

/// The statement as a placing, if it is one of the four forms.
fn placing<'s>(entry: &crate::settings::Entry<'s>) -> Option<Placing<'s>> {
    let (world, ring) = match crate::keywords::KEYWORDS[usize::from(entry.keyword)].name {
        "PlaceUnit" => (false, false),
        "PlaceWorldUnit" => (true, false),
        "PlaceUnitInRing" => (false, true),
        "PlaceWorldUnitInRing" => (true, true),
        _ => return None,
    };
    let (unit, a, b) = placed(entry.values())?;
    #[allow(clippy::cast_possible_truncation, reason = "a script angle")]
    let facing = match entry.values().get(3) {
        Some(Resolved::Number(degrees)) => *degrees as f32 * RADIANS_PER_DEGREE,
        _ => PI,
    };
    assert!(facing.is_finite());
    assert!(!unit.is_empty());
    Some(Placing { unit, numbers: (a, b), facing, world, ring })
}

/// Marks the `size × size` block from `(x, y)` occupied, cells outside the grid skipped
/// (`MarkGridRectangleOccupied_00672821`).
fn mark(placement: &mut Placement<'_, '_>, (x, y): (i32, i32), size: u32) {
    let grid = i32::try_from(placement.land.shape.cells()).expect("small");
    let size = i32::try_from(size.min(64)).expect("small");
    for cx in x..x + size {
        for cy in y..y + size {
            if (0..grid).contains(&cx) && (0..grid).contains(&cy) {
                placement.occupied[usize::try_from(cy * grid + cx).expect("inside")] = true;
            }
        }
    }
    assert!(size >= 0);
    assert!(placement.occupied.len() >= usize::try_from(grid * grid).expect("small"));
}

/// Stage 15 (`EERandomMap::ReserveStartAreas_0066e482`): footprints, wall lines and cliffs.
pub fn reserve(
    placement: &mut Placement<'_, '_>,
    settings: &Settings<'_, '_>,
    catalog: &Catalog<'_>,
    (paint, cliffs): (&[Paint<'_>], &[Cliff]),
) {
    let starts: &Starts = placement.starts;
    for player in starts.record_players() {
        let start = starts.points[player];
        for entry in settings.entries() {
            let Some(placing) = placing(entry) else { continue };
            let Some(info) = (catalog.unit)(placing.unit) else { continue };
            let (a, b) = placing.numbers;
            mark(placement, (floor(a + start.x), floor(b + start.y)), info.tile_size.max(1));
        }
        for entry in settings.all("PlaceWall") {
            let Some([x0, y0, x1, y1]) = wall_box(entry.values()) else { continue };
            #[allow(clippy::cast_precision_loss, reason = "small offsets")]
            let line = (
                (x0 as f32 + start.x + 0.5, y0 as f32 + start.y + 0.5),
                (x1 as f32 + start.x + 0.5, y1 as f32 + start.y + 0.5),
            );
            let mut tiles = [(0i32, 0i32); WALL_TILES_MAX];
            let count = wall_tiles(line.0, line.1, true, &mut tiles);
            for tile in &tiles[..count] {
                if placement.land.shape.on_map(tile.0, tile.1) {
                    mark(placement, *tile, 1);
                }
            }
        }
    }
    let grid = i32::try_from(placement.land.shape.grid()).expect("small");
    for x in 0..grid {
        for y in 0..grid {
            if placement.land.shape.on_map(x, y)
                && tile_class(catalog, (paint, cliffs), grid, (x, y)) == CLIFF
            {
                mark(placement, (x, y), 1);
            }
        }
    }
    assert!(starts.players <= 16);
    assert_eq!(paint.len(), usize::try_from(grid * grid).expect("small"), "a paint per tile");
}

/// A tile's class: a cliff's where the cliff painter made it one (`crate::cliffs`), else its
/// painted terrain's; 0 for a tile unpainted or of an unknown terrain.
pub(crate) fn tile_class(
    catalog: &Catalog<'_>,
    (paint, cliffs): (&[Paint<'_>], &[Cliff]),
    grid: i32,
    (x, y): (i32, i32),
) -> u8 {
    assert!((0..grid).contains(&x) && (0..grid).contains(&y));
    assert_eq!(paint.len(), cliffs.len(), "a cliff state per painted tile");
    if cliffs[usize::try_from(y * grid + x).expect("inside")].cliff {
        return CLIFF;
    }
    let painted = paint[usize::try_from(y * grid + x).expect("inside")];
    let class = painted.and_then(|name| (catalog.tile_class)(name)).unwrap_or(0);
    assert!(usize::from(class) < 256);
    class
}

/// The class tile `(x, y)` has by stage 18: its painted class put through the depth rule of the
/// heights the mesh already holds (stage 12), as `PaintTileTerrain_00512d13` gives every tile
/// (slot 5). So a tile under water is water whatever terrain shows on it, and a ring unit that
/// may not enter water draws again.
fn ground_class(stage: &Stage<'_, '_, '_, '_>, grid: i32, (x, y): (i32, i32)) -> u8 {
    let painted = tile_class(stage.catalog, (stage.paint, stage.cliffs), grid, (x, y));
    if painted == CLIFF {
        return CLIFF;
    }
    let placement = &*stage.placement;
    let tile = (u32::try_from(x).expect("inside"), u32::try_from(y).expect("inside"));
    let corners = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| {
        let vertex = (tile.0 + dx, tile.1 + dy);
        assert!(vertex.0 < placement.working && vertex.1 < placement.working, "a corner's vertex");
        let heights = (placement.heights, placement.working);
        vertex_height(heights.0, heights.1, &placement.terrain, vertex.0, vertex.1)
    });
    let class = rts_engine::map::depth_class(corners, painted);
    assert!(corners.iter().any(|h| *h < 0.0) || class == painted, "dry ground keeps its class");
    class
}

/// The tiles a wall line from `from` to `to` covers (`GE2DPoint::InterpolateTo` at step 1.0,
/// [`crate::corridors::interpolate`], each point truncated, then `EEDropDiagonalCorners` when the ends differ and
/// `EEDropRepeatedTiles`). Returns the count written to `out`.
pub fn wall_tiles(from: (f32, f32), to: (f32, f32), drop: bool, out: &mut [(i32, i32)]) -> usize {
    #[allow(clippy::cast_possible_truncation, reason = "truncation, as _ftol does")]
    let truncate =
        |p: (f32, f32)| (p.0.clamp(-1.0e6, 1.0e6) as i32, p.1.clamp(-1.0e6, 1.0e6) as i32);
    assert!(out.len() <= WALL_TILES_MAX, "a line's room");
    let mut points = [(0.0f32, 0.0f32); WALL_TILES_MAX];
    let mut count = crate::corridors::interpolate(from, to, 1.0, &mut points[..out.len()]);
    for (tile, point) in out.iter_mut().zip(&points[..count]) {
        *tile = truncate(*point);
    }
    if from != to && drop {
        count = drop_diagonal_corners(&mut out[..count]);
    }
    count = drop_repeated(&mut out[..count]);
    assert!(count >= 1, "a line covers its end");
    assert!(count <= out.len());
    count
}

/// `EEDropDiagonalCorners`: walking back from the end, a tile whose neighbour two ahead is one
/// step up and right of it on both axes loses the tile between them.
fn drop_diagonal_corners(tiles: &mut [(i32, i32)]) -> usize {
    let mut count = tiles.len();
    if count < 3 {
        return count;
    }
    let (mut ahead_two, mut ahead_one) = (tiles[count - 1], tiles[count - 2]);
    for at in (0..count - 2).rev() {
        let here = tiles[at];
        if ahead_two.0 - here.0 == 1 && ahead_two.1 - here.1 == 1 {
            tiles.copy_within(at + 2..count, at + 1);
            count -= 1;
        } else {
            ahead_two = ahead_one;
        }
        ahead_one = here;
    }
    assert!(count >= 2);
    assert!(count <= tiles.len());
    count
}

/// `EEDropRepeatedTiles`: a tile equal to the one before it goes.
fn drop_repeated(tiles: &mut [(i32, i32)]) -> usize {
    let mut count = 0usize;
    for at in 0..tiles.len() {
        if count > 0 && tiles[count - 1] == tiles[at] {
            continue;
        }
        tiles[count] = tiles[at];
        count += 1;
    }
    assert!(count <= tiles.len());
    assert!(tiles[..count].windows(2).all(|w| w[0] != w[1]), "no tile twice in a row");
    count
}

/// Where stage 18 works: the placement, the painted tiles it repaints, the catalog, and the
/// textures resources repaint their tiles with, by type.
struct Stage<'p, 'a, 'b, 's> {
    placement: &'p mut Placement<'a, 'b>,
    paint: &'p mut [Paint<'s>],
    cliffs: &'p mut [Cliff],
    catalog: &'p Catalog<'p>,
    textures: [Option<&'s [u8]>; 7],
    tries: u32,
}

/// Each resource type's `ResourceTerrainTexture`, the latest statement for each type winning.
pub fn textures<'s>(settings: &Settings<'s, '_>) -> [Option<&'s [u8]>; 7] {
    let mut textures = [None; 7];
    for entry in settings.all("ResourceTerrainTexture") {
        let (Some(Resolved::Name(kind_name)), Some(Resolved::Name(terrain))) =
            (entry.values().first(), entry.values().get(1))
        else {
            continue;
        };
        if let Some(found) = kind(kind_name) {
            textures[usize::from(found)] = Some(*terrain);
        }
    }
    assert!(textures.iter().flatten().all(|t| !t.is_empty()), "terrain names have letters");
    assert_eq!(textures.len(), crate::resources::TYPES.len());
    textures
}

/// Places every player's starting units and walls, then the herds' animals, into `out`;
/// returns how many. `paint` is the painted tiles, which placed resources repaint.
pub fn place_units<'s>(
    placement: &mut Placement<'_, '_>,
    settings: &Settings<'s, '_>,
    (catalog, paint, cliffs): (&Catalog<'_>, &mut [Paint<'s>], &mut [Cliff]),
    tries: u32,
    generators: &mut Generators,
    out: &mut [StartUnit<'s>],
) -> usize {
    assert!(placement.starts.players <= 16);
    assert!(tries >= 1, "rules bound the tries from below");
    let textures = textures(settings);
    let mut stage = Stage { placement, paint, cliffs, catalog, textures, tries };
    let starts = *stage.placement.starts;
    let mut count = 0usize;
    for player in starts.record_players() {
        count = player_units(&mut stage, settings, player, generators, (out, count));
        count = player_walls(&mut stage, settings, player, (out, count));
    }
    let animals = stage.placement.animal_count;
    for animal in &stage.placement.animals[..animals] {
        let Animal { x, y, facing, herd } = *animal;
        let Some(unit) = crate::herds::herd_unit(settings, herd) else { continue };
        if !standable(stage.placement.land.shape, (floor(x), floor(y))) {
            continue;
        }
        if count == out.len() {
            stage.placement.overflowed = true;
            break;
        }
        out[count] = StartUnit { x, y, owner: 0, unit, facing };
        count += 1;
    }
    assert!(count <= out.len());
    assert!(out[..count].iter().all(|u| usize::from(u.owner) <= starts.players));
    count
}

/// One player's `PlaceUnit`-family statements (the first pass of `0066b921`).
fn player_units<'s>(
    stage: &mut Stage<'_, '_, '_, 's>,
    settings: &Settings<'s, '_>,
    player: usize,
    generators: &mut Generators,
    (out, mut count): (&mut [StartUnit<'s>], usize),
) -> usize {
    let start = stage.placement.starts.points[player];
    let owner = u8::try_from(player + 1).expect("at most sixteen players");
    let (cap, mut citizens) = (stage.catalog.citizens[player], 0u32);
    for entry in settings.entries() {
        let Some(placing) = placing(entry) else { continue };
        let Some(info) = (stage.catalog.unit)(placing.unit) else { continue };
        if info.land_citizen {
            citizens = citizens.saturating_add(1);
            if citizens > cap {
                continue;
            }
        }
        let (a, b) = placing.numbers;
        let at = if placing.ring {
            in_ring(stage, (start.x, start.y), (a, b), &info, generators)
        } else {
            Some((start.x + a, start.y + b))
        };
        let Some((x, y)) = at else { continue };
        let tile = (floor(x), floor(y));
        if !standable(stage.placement.land.shape, tile) {
            continue;
        }
        if count == out.len() {
            stage.placement.overflowed = true;
            break;
        }
        let owner = if placing.world { 0 } else { owner };
        out[count] = StartUnit { x, y, owner, unit: placing.unit, facing: placing.facing };
        count += 1;
        if let Some(texture) = info.resource.and_then(|t| stage.textures[usize::from(t)]) {
            repaint((stage.paint, stage.cliffs), stage.placement.land.shape.grid(), tile, texture);
        }
    }
    assert!(count <= out.len());
    assert!(usize::from(owner) <= stage.placement.starts.players);
    count
}

/// Gives tile `(x, y)` the terrain `texture` (`PaintTileTerrain_00512d13`): the tile takes the
/// terrain's class, so it is no longer a cliff, and the mesh entries `(x − 1, y − 1)` to
/// `(x, y)` take the terrain, so they show no cliff face.
pub(crate) fn repaint<'s>(
    (paint, cliffs): (&mut [Paint<'s>], &mut [Cliff]),
    grid: u32,
    (x, y): (i32, i32),
    texture: &'s [u8],
) {
    let grid = i32::try_from(grid).expect("small");
    assert!(!texture.is_empty());
    assert_eq!(paint.len(), cliffs.len(), "a cliff state per painted tile");
    if (0..grid).contains(&x) && (0..grid).contains(&y) {
        paint[usize::try_from(y * grid + x).expect("inside")] = Some(texture);
        let own = &mut cliffs[usize::try_from(y * grid + x).expect("inside")];
        (own.cliff, own.sunk) = (false, false);
        let tile = u32::try_from(y * grid + x).expect("inside");
        for ex in (x - 1).max(0)..=x {
            for ey in (y - 1).max(0)..=y {
                let entry = &mut cliffs[usize::try_from(ey * grid + ex).expect("inside")];
                (entry.face, entry.from) = (None, Some(tile));
            }
        }
    }
    assert_eq!(paint.len(), usize::try_from(grid * grid).expect("small"));
}

/// A ring tile: up to `tries` R0 angle and radius draws; the first tile the unit may take, whose
/// footprint is then marked. Its centre, or `None` when every try failed.
fn in_ring(
    stage: &mut Stage<'_, '_, '_, '_>,
    start: (f32, f32),
    (low, high): (f32, f32),
    info: &UnitInfo,
    generators: &mut Generators,
) -> Option<(f32, f32)> {
    assert!(low.is_finite() && high.is_finite());
    let span = high - low;
    for _ in 0..stage.tries {
        #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the EXE does")]
        let angle = (generators.floats.fraction() * f64::from(2.0 * PI) - f64::from(PI)) as f32;
        assert!((-PI..=PI).contains(&angle), "half a turn either way");
        #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the EXE does")]
        let radius = (generators.floats.fraction() * f64::from(span) + f64::from(low)) as f32;
        #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the EXE does")]
        let (x, y) = (
            (f64::from(cos(angle)) * f64::from(radius) + f64::from(start.0)) as f32,
            (f64::from(cos(PI / 2.0 - angle)) * f64::from(radius) + f64::from(start.1)) as f32,
        );
        let tile = (floor(x), floor(y));
        if fits(stage, tile, info) {
            mark(stage.placement, tile, info.tile_size.max(1));
            #[allow(clippy::cast_precision_loss, reason = "small grids")]
            return Some((tile.0 as f32 + 0.5, tile.1 as f32 + 0.5));
        }
    }
    assert!(stage.tries >= 1);
    None
}

/// Whether a ring unit may take `tile`: on the map, a passable tile class, its footprint of
/// half-size `tile_size` on the map and free (`UnitFootprintFits_006726b2`), and the four corners
/// two out on the map (`FootprintUnoccupied_00672758`, which answers 0 for "fine").
fn fits(stage: &Stage<'_, '_, '_, '_>, (x, y): (i32, i32), info: &UnitInfo) -> bool {
    let shape = stage.placement.land.shape;
    if !standable(shape, (x, y)) {
        return false;
    }
    let grid = i32::try_from(shape.grid()).expect("small");
    let class = ground_class(stage, grid, (x, y));
    // The footprint reads the allowed and occupied grids, `N + 1` a side here.
    let cells = i32::try_from(shape.cells()).expect("small");
    if !info.passes.get(usize::from(class)).copied().unwrap_or(false) {
        return false;
    }
    let half = i32::try_from(info.tile_size.min(64)).expect("small");
    // Out-of-range bounds clamp as the original's unsigned ones do.
    let (low_x, low_y) =
        (if x - half < 0 { 0 } else { x - half }, if y - half < 0 { 0 } else { y - half });
    let (high_x, high_y) = ((x + half).min(cells - 1), (y + half).min(cells - 1));
    for cx in low_x..=high_x {
        for cy in low_y..=high_y {
            if !shape.allowed(cx, cy)
                || stage.placement.occupied[usize::try_from(cy * cells + cx).expect("inside")]
            {
                return false;
            }
        }
    }
    let corners = [(x - 1, y - 1), (x - 1, y + 2), (x + 2, y - 1), (x + 2, y + 2)];
    assert!(half >= 0);
    corners.iter().all(|(cx, cy)| shape.allowed(*cx, *cy))
}

/// Whether a unit may stand on tile `tile`: it exists and is not on the diamond's four edge
/// lines (`x + y = H − 1`, `y − x = H`, `x + y = 2W + H − 1`, `x − y = H`), which
/// `PlaceStartingUnitsAndWalls_0066b921` and `PlaceWall_0066c8ea` refuse.
fn standable(shape: crate::positions::Shape, (x, y): (i32, i32)) -> bool {
    let standable = shape.on_map(x, y) && !shape.on_border(x, y);
    assert!(!standable || shape.allowed(x, y), "a tile's corner is allowed");
    standable
}

/// One player's walls (`PlaceWall`, the second pass of `0066b921`): a wall unit's line from
/// `floor(start) + (x0, y0) + 0.5` to `floor(start) + (x1, y1) + 0.5`.
fn player_walls<'s>(
    stage: &mut Stage<'_, '_, '_, 's>,
    settings: &Settings<'s, '_>,
    player: usize,
    (out, mut count): (&mut [StartUnit<'s>], usize),
) -> usize {
    let start = stage.placement.starts.points[player];
    let owner = u8::try_from(player + 1).expect("at most sixteen players");
    #[allow(clippy::cast_precision_loss, reason = "small grids")]
    let base = (floor(start.x) as f32 + 0.5, floor(start.y) as f32 + 0.5);
    for entry in settings.all("PlaceWall") {
        let Some(Resolved::Name(unit)) = entry.values().first() else { continue };
        let Some([x0, y0, x1, y1]) = wall_box(entry.values()) else { continue };
        if !(stage.catalog.unit)(unit).is_some_and(|u| u.wall) {
            continue;
        }
        #[allow(clippy::cast_precision_loss, reason = "small offsets")]
        let line =
            ((base.0 + x0 as f32, base.1 + y0 as f32), (base.0 + x1 as f32, base.1 + y1 as f32));
        count = lay_wall(stage, (owner, unit), line, (out, count));
    }
    assert!(count <= out.len());
    assert!(usize::from(owner) <= stage.placement.starts.players);
    count
}

/// Lays one wall line (`EERandomMap::PlaceWall_0066c8ea`): every tile of the line on the map and
/// not a cliff takes a wall piece, at its centre facing π, unless it is deep water (tile class
/// 1) or class 10, or a unit placed earlier stands on it.
fn lay_wall<'s>(
    stage: &mut Stage<'_, '_, '_, 's>,
    (owner, unit): (u8, &'s [u8]),
    (from, to): ((f32, f32), (f32, f32)),
    (out, mut count): (&mut [StartUnit<'s>], usize),
) -> usize {
    let mut tiles = [(0i32, 0i32); WALL_TILES_MAX];
    let covered = wall_tiles(from, to, true, &mut tiles);
    // A line has a point a step, then its end: one longer than the list was cut short.
    #[allow(clippy::cast_precision_loss, reason = "a small bound")]
    let longest = (WALL_TILES_MAX - 2) as f32;
    stage.placement.overflowed |= crate::placing::squared(from, to).store() > longest * longest;
    let shape = stage.placement.land.shape;
    let grid = i32::try_from(shape.grid()).expect("small");
    for &(x, y) in &tiles[..covered] {
        if !standable(shape, (x, y)) {
            continue;
        }
        let class = ground_class(stage, grid, (x, y));
        let taken = out[..count].iter().any(|u| (floor(u.x), floor(u.y)) == (x, y));
        if class == CLIFF || class == 1 || class == 10 || taken {
            continue;
        }
        if count == out.len() {
            stage.placement.overflowed = true;
            break;
        }
        #[allow(clippy::cast_precision_loss, reason = "small grids")]
        let piece = StartUnit { x: x as f32 + 0.5, y: y as f32 + 0.5, owner, unit, facing: PI };
        out[count] = piece;
        count += 1;
    }
    assert!(count <= out.len());
    assert!(covered <= WALL_TILES_MAX);
    count
}

/// Where the game's camera starts (`EERandomMap::CreateRandomMap` 0066c48f): the viewer's
/// start plus 0.5 at its tile's base height, or with no viewer the map's centre
/// `((N + 1) / 2, (N + 1) / 2)` at the height of tile `(N/2, N/2)`. The viewer (1-based) indexes
/// the record list, which is in team order. `base(x, y)` is a tile's base height.
pub fn camera(
    starts: &Starts,
    grid: u32,
    viewer: Option<usize>,
    base: &dyn Fn(i32, i32) -> f32,
) -> [f32; 3] {
    assert!(grid >= 2);
    let camera = match viewer.filter(|v| (1..=starts.players).contains(v)) {
        Some(viewer) => {
            let point = starts.points[usize::from(starts.order[viewer - 1])];
            let (x, y) = (point.x + 0.5, point.y + 0.5);
            [x, y, base(floor(x), floor(y))]
        }
        None => {
            #[allow(clippy::cast_precision_loss, reason = "small grids")]
            let middle = (grid as f32 + 1.0) * 0.5;
            let half = i32::try_from(grid / 2).expect("small");
            [middle, middle, base(half, half)]
        }
    };
    assert!(camera.iter().all(|c| c.is_finite()));
    camera
}

#[cfg(test)]
mod tests {
    use super::{drop_diagonal_corners, wall_tiles};

    /// A straight wall covers every tile from end to end once; a diagonal one in steps of one
    /// keeps its corner tiles except where two ahead is one up and right.
    #[test]
    fn wall_lines_cover_their_tiles() {
        let mut tiles = [(0, 0); 64];
        let count = wall_tiles((10.5, 4.5), (14.5, 4.5), true, &mut tiles);
        assert_eq!(&tiles[..count], &[(10, 4), (11, 4), (12, 4), (13, 4), (14, 4)]);
        let one = wall_tiles((3.5, 3.5), (3.5, 3.5), true, &mut tiles);
        assert_eq!(&tiles[..one], &[(3, 3)]);
        let mut corner = [(0, 0), (1, 0), (1, 1), (2, 1)];
        let kept = drop_diagonal_corners(&mut corner);
        assert_eq!(&corner[..kept], &[(0, 0), (1, 0), (2, 1)], "(1, 1) lay between them");
    }
}

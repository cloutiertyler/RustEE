//! The generator's stages in order, with the playability check and the retries
//! (`EERandomMap_cpp_0066d402`, `EERandomMap_cpp_0066b434`, `EERandomMap_cpp_0066b631`;
//! `notes/random_maps.md` 2.4, 4 and 5.9).
//!
//! An attempt reads the script, takes the start box from its fixed placements
//! (`crate::catalog::StartBox`), places the starts, grows land and flat areas and makes the
//! heights. It fails when a player's start box is not dry land or two players start within
//! 6 tiles, and a failed attempt stops there (`RunGenerationStages_0066b434` returns 9 before
//! painting). A playable one goes on to paint the tiles, place the ambient objects, reserve the
//! start areas, place the resources, herds, forests and starting units, and name the objects.
//! Up to 11 attempts run; after each, the next seed is drawn from that attempt's R1 as
//! `round(Generate() · 2000001)`, 2000001 taken as 2000000, and used only if the attempt
//! failed. The last attempt stands even if it fails.

use crate::catalog::{Catalog, StartBox};
use crate::cliffs::{Cliff, CliffTerrains, paint_cliffs};
use crate::flat::{Flat, grow_flat, plan_flat};
use crate::forests::{Forests, grow_forests};
use crate::heights::{Maps, Terrain, cleanup, generate, vertex_height, working_side};
use crate::herds::place_herds;
use crate::land::{CLUMPS_MAX, FRONTIER_MAPS, Growth, Owners, grow, plan};
use crate::paint::{Ambient, Placed, Tiles, place_ambients};
use crate::positions::{RECORDS_MAX, Shape, Starts, starts};
use crate::random::{Random, round_ties_even};
use crate::resources::{ANIMALS_MAX, Animal, NeutralOrder, Object, Placement, Rules, place};
use crate::script::{Define, Error, Inputs};
use crate::settings::{Entry, Resolved, Settings, read};
use crate::units::{StartUnit, place_units, reserve};

/// Attempts at most (`attempts <= 10` in the original's loop).
pub const ATTEMPTS_MAX: u32 = 11;
/// Players closer than this make an attempt fail.
const START_DISTANCE_MIN: f32 = 6.0;
const _: () = assert!(START_DISTANCE_MIN > 0.0);

/// The caller's storage for one generation, each slice sized by [`Buffers::sizes`].
#[derive(Debug)]
pub struct Buffers<'a, 's> {
    pub defines: &'a mut [Define<'s>],
    pub entries: &'a mut [Entry<'s>],
    /// `N × N` owners.
    pub owners: &'a mut [u16],
    /// `N × N`, each cell's place in the order the land stage took it (the records' cell
    /// lists, `record+4`).
    pub taken: &'a mut [u32],
    /// [`FRONTIER_MAPS`] times `N × N`.
    pub frontiers: &'a mut [(i32, i32)],
    /// `N × N` flat flags.
    pub flat: &'a mut [u8],
    /// `N × N` cells, scratch for the flat and resource stages.
    pub cells: &'a mut [(i32, i32)],
    /// `G × G` heights.
    pub heights: &'a mut [f32],
    /// `N × N` occupied flags.
    pub occupied: &'a mut [bool],
    pub objects: &'a mut [Object],
    /// Each object's unit name as the scripts write it (empty for none), parallel to `objects`.
    pub units: &'a mut [&'s [u8]],
    /// The players' and the world's starting units.
    pub start_units: &'a mut [StartUnit<'s>],
    /// `G × G`, the painting fractal's scratch.
    pub paint_fractal: &'a mut [f32],
    /// `N × N`, each tile's painted terrain name.
    pub paint: &'a mut [crate::paint::Paint<'s>],
    /// `N × N`, each tile's cliff state (`crate::cliffs`).
    pub cliffs: &'a mut [Cliff],
}

/// The terrains' ambient objects (`notes/random_maps.md` 5.10) and where the placed ones go.
#[allow(missing_debug_implementations, reason = "it holds a closure")]
pub struct Ambients<'a> {
    /// A painted terrain's offer, from `dbterrain`; `None` for a terrain the game does not know.
    pub offer: &'a dyn Fn(&[u8]) -> Option<Ambient>,
    /// The placed objects; `N × N` holds every one.
    pub placed: &'a mut [Placed],
}

/// The sizes of the buffers for a size class: `(N + 1)²` cells (the plug-in's grids hold the
/// mesh's vertices; tile buffers use the first `N × N`) and `G × G` heights.
pub fn sizes(size: u8) -> (usize, usize) {
    let shape = Shape::new(size);
    let side = working_side(shape.grid());
    let sizes = ((shape.cells() * shape.cells()) as usize, (side * side) as usize);
    assert!(sizes.1 > sizes.0);
    assert!(side.is_power_of_two(), "the working grid halves evenly");
    assert!(sizes.0 > (shape.grid() * shape.grid()) as usize, "room for every tile");
    sizes
}

/// A generated map: its shape, starts, terrain, objects, and how it was reached.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Generated {
    pub shape: Shape,
    pub working: u32,
    pub terrain: Terrain,
    pub starts: Starts,
    pub objects: usize,
    pub start_units: usize,
    /// Ambient objects placed on painted tiles.
    pub ambients: usize,
    /// The seed of the attempt that stands.
    pub seed: u32,
    pub attempts: u32,
    pub playable: bool,
    /// The cliff record the painter drew its faces from (`CliffTexture`), if it painted: a
    /// tile it made a cliff keeps class 9 when a later repaint takes its face entry away.
    pub cliff_faces: Option<CliffTerrains>,
}

/// Generates a map, retrying as the original does, without terrain data: no terrain offers
/// ambient objects, so none are drawn ([`generate_map_with_ambients`] draws them).
pub fn generate_map<'s>(
    root: &'s [u8],
    include: &mut dyn FnMut(&[u8]) -> Option<&'s [u8]>,
    inputs: Inputs,
    seed: u32,
    buffers: &mut Buffers<'_, 's>,
) -> Result<Generated, Error> {
    let mut ambients = Ambients { offer: &|_| None, placed: &mut [] };
    let map = generate_map_with_ambients(root, include, inputs, seed, buffers, &mut ambients)?;
    assert_eq!(map.ambients, 0, "nothing offered, nothing placed");
    assert!(map.attempts >= 1);
    Ok(map)
}

/// Generates a map, retrying as the original does, with each painted terrain's ambient objects,
/// and every unit plain ([`crate::catalog::plain`]).
pub fn generate_map_with_ambients<'s>(
    root: &'s [u8],
    include: &mut dyn FnMut(&[u8]) -> Option<&'s [u8]>,
    inputs: Inputs,
    seed: u32,
    buffers: &mut Buffers<'_, 's>,
    ambients: &mut Ambients<'_>,
) -> Result<Generated, Error> {
    let catalog = crate::catalog::plain();
    let map =
        generate_map_with_catalog((root, include), inputs, seed, buffers, ambients, &catalog)?;
    assert!(map.attempts >= 1);
    assert!(map.start_units <= buffers.start_units.len());
    Ok(map)
}

/// Generates a map, retrying as the original does, with each painted terrain's ambient objects
/// and the units, tiles, teams and citizen counts `catalog` describes.
pub fn generate_map_with_catalog<'s>(
    (root, include): Sources<'_, 's>,
    inputs: Inputs,
    seed: u32,
    buffers: &mut Buffers<'_, 's>,
    ambients: &mut Ambients<'_>,
    catalog: &Catalog<'_>,
) -> Result<Generated, Error> {
    let mut seed = seed;
    for attempts in 1..=ATTEMPTS_MAX {
        let world = (ambients as &mut Ambients<'_>, catalog);
        let (mut map, next) = attempt((root, include), inputs, seed, buffers, world)?;
        map.attempts = attempts;
        assert!(attempts == 1 || map.seed <= 2_000_000, "retry seeds stay in the original's range");
        if map.playable || attempts == ATTEMPTS_MAX {
            assert!(map.attempts <= ATTEMPTS_MAX);
            return Ok(map);
        }
        seed = next;
    }
    unreachable!("the last attempt returns");
}

/// The script and its includes.
pub type Sources<'r, 's> = (&'s [u8], &'r mut dyn FnMut(&[u8]) -> Option<&'s [u8]>);

/// One attempt: every stage, the playability check, and the next seed from R1.
fn attempt<'s>(
    (root, include): Sources<'_, 's>,
    inputs: Inputs,
    seed: u32,
    buffers: &mut Buffers<'_, 's>,
    (ambients, catalog): (&mut Ambients<'_>, &Catalog<'_>),
) -> Result<(Generated, u32), Error> {
    assert!(buffers.frontiers.len() >= FRONTIER_MAPS * buffers.owners.len(), "the frontiers fit");
    assert!(buffers.cells.len() >= buffers.flat.len());
    let mut settings = Settings::new(buffers.entries);
    let mut generators = read(root, include, inputs, seed, buffers.defines, &mut settings)?;
    within_limits(&settings)?;
    let shape = Shape::new(inputs.size);
    let players = usize::from(inputs.player_count);
    if !(1..=16).contains(&players) {
        return Err(Error::BadStatement);
    }
    let start_box = StartBox::new(&settings, catalog);
    let teams = &catalog.teams[..players];
    let starts = starts(&settings, shape, teams, start_box, &mut generators.floats)?;
    assert_eq!(starts.players, players, "a start per player");
    assert_eq!(
        buffers.owners.len(),
        (shape.cells() * shape.cells()) as usize,
        "the buffers fit the size"
    );
    buffers.owners.fill(0);
    let cell_count = buffers.owners.len();
    let mut owners = Owners { shape, cells: buffers.owners };
    let scratch = (&mut *buffers.frontiers, &mut *buffers.flat, &mut *buffers.cells);
    let taken = &mut buffers.taken[..cell_count];
    let seeds =
        landform(&settings, (&mut owners, taken, &starts, start_box), scratch, &mut generators)?;
    let (terrain, working) = relief(
        &settings,
        &Maps { land: &owners, flat: buffers.flat },
        buffers.heights,
        seed,
        &mut generators,
    )?;
    let playable = playable((&starts, start_box), shape, buffers.heights, working, &terrain);
    let (objects, start_units, ambients, cliff_faces) = if playable {
        let slices = FurnishSlices {
            paint_fractal: buffers.paint_fractal,
            paint: buffers.paint,
            cliffs: buffers.cliffs,
            objects: ObjectSlices {
                taken: &buffers.taken[..cell_count],
                seeds: &seeds,
                heights: buffers.heights,
                occupied: buffers.occupied,
                objects: buffers.objects,
                cells: buffers.cells,
                units: buffers.units,
                start_units: buffers.start_units,
            },
        };
        let world = (&owners, &starts, working, terrain);
        furnish(&settings, seed, world, slices, (ambients, catalog), &mut generators)?
    } else {
        buffers.paint.fill(None);
        buffers.cliffs.fill(Cliff::default());
        (0, 0, 0, None)
    };
    let next = next_seed(&mut generators.integers);
    let map = Generated {
        shape,
        working,
        terrain,
        starts,
        objects,
        start_units,
        ambients,
        seed,
        attempts: 1,
        playable,
        cliff_faces,
    };
    assert!(map.objects <= buffers.objects.len());
    Ok((map, next))
}

/// Refuses a script that asks for more than the stages' fixed bounds hold. The plug-in has none of
/// them, so a value held at its bound would silently build another map than the original's.
fn within_limits(settings: &Settings<'_, '_>) -> Result<(), Error> {
    use crate::script::Error::TooLarge;
    let clumps = CLUMPS_MAX as f64;
    let scalars = [
        ("PlayerLandClumps", clumps),
        ("OuterNeutralLandClumps", clumps),
        ("InnerNeutralLandClumps", clumps),
        ("PlayerFlatClumps", clumps),
        ("OuterNeutralFlatClumps", clumps),
        ("InnerNeutralFlatClumps", clumps),
        ("MaxClumpsPerForest", clumps),
        ("ForestsPerPlayer", 64.0),
        ("RiverWidth", f64::from(crate::land::RIVER_WIDTH_MAX)),
        ("MaxIterationsClumpGrowth", 4096.0),
        ("MaxLoopCount", 10_000.0),
        ("MaxTreeLoopCount", 10_000.0),
    ];
    if scalars.iter().any(|(name, most)| settings.number(name).is_some_and(|n| n > *most)) {
        return Err(TooLarge);
    }
    let counts = f64::from(crate::resources::COUNT_MAX);
    let entries = [
        ("ResourcePerPlayer", 1, counts),
        ("ResourcePerNeutralLand", 1, counts),
        ("HerdPerPlayer", 1, counts),
        ("HerdPerNeutral", 1, counts),
        ("RandomHerdPerPlayer", 0, counts),
        ("RandomHerdPerNeutral", 0, counts),
        ("DefineHerd", 2, 1024.0),
    ];
    for (name, position, most) in entries {
        let past = |entry: &Entry<'_>| matches!(entry.values().get(position), Some(Resolved::Number(n)) if *n > most);
        if settings.all(name).any(past) {
            return Err(TooLarge);
        }
    }
    assert!(clumps >= 3.0, "the shipped scripts ask for three");
    assert!(counts >= 110.0, "and for 110 fish");
    Ok(())
}

/// The land and flat stages' scratch: the frontiers, the flat flags, and a cell list.
type Scratch<'a> = (&'a mut [(i32, i32)], &'a mut [u8], &'a mut [(i32, i32)]);

/// Stages 3 and 6: each record's land, then its flat areas, the players' first clumps stamping
/// the start box.
fn landform(
    settings: &Settings<'_, '_>,
    (owners, taken, starts, start_box): (&mut Owners<'_>, &mut [u32], &Starts, StartBox),
    (frontiers, flat, cells): Scratch<'_>,
    generators: &mut crate::settings::Generators,
) -> Result<crate::land::Seeds, Error> {
    let records = starts.players + starts.outer_neutrals + starts.inner_neutrals;
    assert!(records <= RECORDS_MAX);
    let mut growths = [Growth { cells: 0, clumps: 1, chaos: 0.0 }; RECORDS_MAX];
    let mut budget = plan(settings, starts, owners.allowed(), &mut growths[..records])?;
    budget.start_box = start_box;
    let seeds = grow((owners, taken), starts, &growths[..records], budget, generators, frontiers)?;
    assert!(budget.iterations >= 1, "growth runs at least one round");
    flatten(settings, (owners, starts, start_box), flat, cells, generators)?;
    Ok(seeds)
}

/// The buffers stages 14 to 19 use.
struct FurnishSlices<'a, 's> {
    paint_fractal: &'a mut [f32],
    paint: &'a mut [crate::paint::Paint<'s>],
    cliffs: &'a mut [Cliff],
    objects: ObjectSlices<'a, 's>,
}

/// Stages 14 to 19 of a playable attempt: painting, the ambient objects, then the resources,
/// herds, forests and starting units. Returns the objects, starting units and ambient objects,
/// and the cliff record painted with.
fn furnish<'s>(
    settings: &Settings<'s, '_>,
    seed: u32,
    (owners, starts, working, terrain): (&Owners<'_>, &Starts, u32, Terrain),
    slices: FurnishSlices<'_, 's>,
    (ambients, catalog): (&mut Ambients<'_>, &Catalog<'_>),
    generators: &mut crate::settings::Generators,
) -> Result<(usize, usize, usize, Option<CliffTerrains>), Error> {
    let FurnishSlices { paint_fractal, paint, cliffs, objects } = slices;
    let shape = owners.shape;
    let heights = objects.heights;
    paint_tiles(settings, seed, (shape.grid(), working, &terrain), (heights, paint_fractal, paint));
    objects.occupied.fill(false);
    let dry = |x: u32, y: u32| dry(heights, working, &terrain, x, y);
    let mut tiles = Tiles {
        shape,
        paint: &paint[..(shape.grid() * shape.grid()) as usize],
        dry: &dry,
        occupied: &mut *objects.occupied,
    };
    let placed = place_ambients(&mut tiles, ambients.offer, generators, ambients.placed);
    let capacity = objects.objects.len();
    let paint = &mut paint[..(shape.grid() * shape.grid()) as usize];
    let cliffs = &mut cliffs[..(shape.grid() * shape.grid()) as usize];
    let cliff_faces =
        paint_cliffs_after_painting(settings, (shape, working, &terrain), heights, catalog, cliffs);
    crate::paint::show(shape, paint, &dry, cliffs);
    let (count, start_units) = place_objects(
        settings,
        (owners, starts),
        (working, terrain),
        (objects, paint, cliffs),
        (catalog, generators),
    )?;
    assert!(placed <= ambients.placed.len());
    assert!(count <= capacity);
    Ok((count, start_units, placed, cliff_faces))
}

/// Stage 15's cliff painter (`PaintCliffs_00512fb0` over the whole map), after painting, which
/// gave every painted tile its terrain's class and every entry it covers its terrain. The
/// painter of stage 11 runs before the heights reach the mesh, on the mesh as it was: flat on a
/// first attempt, so it paints nothing; on a retry the failed attempt's mesh, whose cliffs
/// painting then overwrites wherever it paints (every tile, with the shipped scripts' regions).
/// No cliffs without a `CliffTexture` the catalog knows (the original's default, −1, names no
/// record). Returns the record painted with.
fn paint_cliffs_after_painting(
    settings: &Settings<'_, '_>,
    (shape, working, terrain): (Shape, u32, &Terrain),
    heights: &[f32],
    catalog: &Catalog<'_>,
    cliffs: &mut [Cliff],
) -> Option<CliffTerrains> {
    cliffs.fill(Cliff::default());
    let named = match settings.value("CliffTexture") {
        Some(Resolved::Name(name)) => (catalog.cliff)(name),
        _ => None,
    };
    let terrains = named.filter(|t| t.first <= t.last)?;
    let height = |x: u32, y: u32| vertex_height(heights, working, terrain, x, y);
    let painted = paint_cliffs(shape, (&height, crate::heights::HEIGHT_SCALE), terrains, cliffs);
    assert!(painted as usize <= cliffs.len());
    assert!(
        cliffs.iter().all(|c| c.face.is_none_or(|f| (terrains.first..=terrains.last).contains(&f)))
    );
    Some(terrains)
}

/// Stage 14, between the heights and the objects: each tile's terrain into `buffers.paint`,
/// by its elevation in the scripts' units. Returns the tiles painted.
fn paint_tiles<'s>(
    settings: &Settings<'s, '_>,
    seed: u32,
    (grid, working, terrain): (u32, u32, &Terrain),
    (heights, fractal, tiles): (&[f32], &mut [f32], &mut [crate::paint::Paint<'s>]),
) -> u32 {
    let (minimum, maximum) = (terrain.minimum, terrain.maximum);
    assert!(maximum > minimum, "a range of elevations");
    // A dry tile's level is its base height, its lowest corner in world units, over the height
    // scale: an f32 division, as the EXE's `fdiv` at 0066ed78. A water tile's is its highest
    // corner instead, read from the mesh's vertex rows, or minus one height step when that
    // corner is at or above the surface (0066ef69..0066f02b).
    let level = |x: u32, y: u32| {
        let corners = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
        let height = |(vx, vy): &(u32, u32)| vertex_height(heights, working, terrain, *vx, *vy);
        let base = corners.iter().map(height).fold(f32::INFINITY, f32::min);
        let scale = crate::heights::HEIGHT_SCALE;
        if base >= 0.0 {
            return base / scale;
        }
        let top = corners.iter().map(height).fold(f32::NEG_INFINITY, f32::max);
        if top >= 0.0 { -scale / scale } else { top / scale }
    };
    let painted = crate::paint::paint(
        settings,
        seed,
        (grid, working),
        &level,
        (fractal, &mut tiles[..(grid * grid) as usize]),
    );
    assert!(painted <= grid * grid);
    painted
}

/// Stage 6: each record's flat areas into `flat`.
fn flatten(
    settings: &Settings<'_, '_>,
    (owners, starts, start_box): (&Owners<'_>, &Starts, StartBox),
    flat: &mut [u8],
    cells: &mut [(i32, i32)],
    generators: &mut crate::settings::Generators,
) -> Result<(), Error> {
    let records = starts.players + starts.outer_neutrals + starts.inner_neutrals;
    assert!(records <= RECORDS_MAX);
    flat.fill(0);
    let mut flats = [Flat::NONE; RECORDS_MAX];
    plan_flat(settings, starts, owners.allowed(), &mut flats[..records])?;
    grow_flat(owners, flat, (starts, start_box), &flats[..records], generators, cells)?;
    assert!(flat.iter().all(|f| *f <= 1), "flat cells are flags");
    assert!(flats[..records].iter().all(|f| f.clumps >= 1));
    Ok(())
}

/// Stage 7: the terrain parameters, the working grid, and the heights. Returns the terrain and
/// the working grid's side.
fn relief(
    settings: &Settings<'_, '_>,
    maps: &Maps<'_, '_>,
    heights: &mut [f32],
    seed: u32,
    generators: &mut crate::settings::Generators,
) -> Result<(Terrain, u32), Error> {
    let terrain = Terrain::new(settings)?;
    let working = working_side(maps.land.shape.grid());
    assert!(working > maps.land.shape.grid(), "the map fits the working grid");
    assert_eq!(heights.len(), (working * working) as usize, "the buffer fits the working grid");
    generate(heights, working, maps, &terrain, seed, &mut generators.floats);
    // Stage 9: the DLL's filter, on by default (`S+0x3cd`), off in every shipped script; the
    // EXE's cleanup always runs.
    if settings.number("FilterHeightMap").is_none_or(|on| on > 0.0) {
        crate::heights::filter(heights, working, &terrain);
    }
    #[allow(clippy::cast_possible_truncation, reason = "a small script value")]
    let smoothness = settings.number("HeightMapSmoothness").unwrap_or(0.2) as f32;
    cleanup(heights, working, maps.land.shape, &terrain, smoothness);
    assert!(heights.iter().all(|h| h.is_finite()));
    Ok((terrain, working))
}

/// The buffers the object stages use.
struct ObjectSlices<'a, 's> {
    taken: &'a [u32],
    seeds: &'a crate::land::Seeds,
    heights: &'a [f32],
    occupied: &'a mut [bool],
    objects: &'a mut [Object],
    cells: &'a mut [(i32, i32)],
    units: &'a mut [&'s [u8]],
    start_units: &'a mut [StartUnit<'s>],
}

/// Stages 15 to 19: the start areas reserved, resources, herds, forests, the starting units,
/// and each object's unit. Returns the object and starting-unit counts.
fn place_objects<'s>(
    settings: &Settings<'s, '_>,
    (owners, starts): (&Owners<'_>, &Starts),
    (working, terrain): (u32, Terrain),
    (buffers, paint, cliffs): (ObjectSlices<'_, 's>, &mut [crate::paint::Paint<'s>], &mut [Cliff]),
    (catalog, generators): (&Catalog<'_>, &mut crate::settings::Generators),
) -> Result<(usize, usize), Error> {
    let rules = Rules::new(settings, &terrain);
    #[allow(clippy::large_stack_arrays, reason = "one resource stage's lists, without allocation")]
    let mut animals = [Animal::default(); ANIMALS_MAX];
    #[allow(clippy::large_stack_arrays, reason = "one resource stage's lists, without allocation")]
    let mut listed = [crate::placing::Listed::default(); crate::placing::LISTED_MAX];
    let mut placement = Placement {
        land: owners,
        taken: buffers.taken,
        seeds: buffers.seeds,
        heights: buffers.heights,
        working,
        terrain,
        starts,
        occupied: buffers.occupied,
        objects: buffers.objects,
        count: 0,
        neutral_order: NeutralOrder::default(),
        animals: &mut animals,
        animal_count: 0,
        listed: &mut listed,
        listed_count: 0,
        overflowed: false,
    };
    reserve(&mut placement, settings, catalog, (paint, cliffs));
    place(&mut placement, &rules, settings, generators, buffers.cells);
    place_herds(&mut placement, &rules, settings, generators, buffers.cells);
    let forests = Forests::new(settings);
    grow_forests(&mut placement, (&rules, settings), &forests, generators, buffers.cells);
    let start_units = place_units(
        &mut placement,
        settings,
        (catalog, &mut *paint, &mut *cliffs),
        rules.tries,
        generators,
        buffers.start_units,
    );
    if placement.overflowed {
        return Err(Error::TooLarge);
    }
    let objects = placement.count;
    let named = crate::objects::name_objects(
        settings,
        (owners.shape, &buffers.objects[..objects]),
        (catalog, paint, cliffs),
        generators,
        buffers.units,
    );
    assert_eq!(named, objects, "a name, or none, per object");
    assert!(
        buffers.objects[..objects].iter().all(|o| owners.shape.allowed(o.x, o.y)),
        "objects stand on the map"
    );
    assert!(start_units <= buffers.start_units.len());
    Ok((objects, start_units))
}

/// Whether tile `(x, y)` is dry: its lowest corner at or above sea level, as the mesh decides
/// a tile's water (`FUN_0066f59d`).
fn dry(heights: &[f32], working: u32, terrain: &Terrain, x: u32, y: u32) -> bool {
    assert!(x + 1 < working && y + 1 < working, "the tile's corners are in the working grid");
    let corners = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
    let lowest = corners
        .iter()
        .map(|(vx, vy)| vertex_height(heights, working, terrain, *vx, *vy))
        .fold(f32::INFINITY, f32::min);
    assert!(lowest.is_finite());
    assert!(lowest.abs() < 1.0e6, "heights are bounded by the elevations");
    lowest >= 0.0
}

/// Whether the map passes the playability check (`EERandomMap_cpp_0066b631`).
///
/// For each player, the start box's tiles from `floor(x + min_x)` to `floor(x + max_x)` and
/// `floor(y + min_y)` to `floor(y + max_y)` should be on the map and dry; but the original's
/// tile loop sets its row counter once, so only the box's first column is read (a negative
/// first row or column, read unsigned, reads nothing). Then no two players may start closer
/// than 6 tiles (squared distances, in extended precision).
fn playable(
    (starts, start_box): (&Starts, StartBox),
    shape: Shape,
    heights: &[f32],
    working: u32,
    terrain: &Terrain,
) -> bool {
    let players = starts.players();
    for start in players {
        assert!(start.x.is_finite() && start.y.is_finite());
        let floor = crate::catalog::floor;
        let (x, y_low) = (floor(start_box.min_x + start.x), floor(start_box.min_y + start.y));
        let (x_end, y_high) =
            (floor(start_box.max_x + start.x) + 1, floor(start_box.max_y + start.y));
        if x < 0 || y_low < 0 || x >= x_end {
            continue;
        }
        for y in y_low..=y_high {
            if !shape.on_map(x, y) {
                return false;
            }
            let (ux, uy) = (u32::try_from(x).expect("on the map"), u32::try_from(y).expect("on"));
            if !dry(heights, working, terrain, ux, uy) {
                return false;
            }
        }
    }
    for (i, start) in players.iter().enumerate() {
        let close = players[i + 1..].iter().any(|other| {
            let (dx, dy) = (f64::from(other.x - start.x), f64::from(other.y - start.y));
            dx * dx + dy * dy < f64::from(START_DISTANCE_MIN * START_DISTANCE_MIN)
        });
        if close {
            return false;
        }
    }
    assert!(players.len() <= 16);
    assert!(players.iter().all(|p| p.x.is_finite()), "starts are points");
    true
}

/// The seed of the next attempt (`EERandomMap_cpp_0066d402`): R1's draw, unstored, times
/// 2,000,001, stored once and rounded, the top value taken down by one (0066d55b..0066d57a).
/// Storing the draw before the product would give a neighbouring seed for some draws, and so
/// another map whenever the first attempt fails the playability check.
fn next_seed(integers: &mut Random) -> u32 {
    let scaled = (integers.quotient() * 2_000_001.0).store();
    let next = u32::try_from(round_ties_even(f64::from(scaled))).expect("a fraction of a count");
    assert!(next <= 2_000_001);
    let next = next.min(2_000_000);
    assert!(scaled >= 0.0);
    next
}

/// Where the game's camera starts on a generated map (`EERandomMap::CreateRandomMap`): over
/// `viewer`'s start (1-based, `None` for the map's centre) at its tile's base height, in world
/// units ([`crate::units::camera`]).
pub fn camera(map: &Generated, heights: &[f32], viewer: Option<usize>) -> [f32; 3] {
    let grid = map.shape.grid();
    assert_eq!(heights.len(), (map.working * map.working) as usize, "the working grid");
    let base = |x: i32, y: i32| -> f32 {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return 0.0 };
        if x + 1 >= map.working || y + 1 >= map.working {
            return 0.0;
        }
        [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)]
            .iter()
            .map(|(vx, vy)| vertex_height(heights, map.working, &map.terrain, *vx, *vy))
            .fold(f32::INFINITY, f32::min)
    };
    let camera = crate::units::camera(&map.starts, grid, viewer, &base);
    assert!(camera[0] >= 0.0 && camera[1] >= 0.0);
    camera
}

#[cfg(test)]
mod tests {
    use super::next_seed;
    use crate::random::Random;

    /// The next seed comes from the draw as the divide leaves it: from this state a draw rounded
    /// to `f32` first gives 61_355. The largest draw is taken down to 2,000,000.
    #[test]
    fn the_next_seed_is_rounded_once() {
        assert_eq!(next_seed(&mut Random::with_state(296)), 61_354);
        assert_eq!(next_seed(&mut Random::with_state(1_740_489_964)), 2_000_000);
    }
}

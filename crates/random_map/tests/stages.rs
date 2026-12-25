//! The late stages on a small script written for these tests (no user data): the start box,
//! the land's start-box stamp, the reservation, the starting units (fixed offsets, rings, the
//! citizen cap, facings, repainting), herds, the elevation bands, the DLL's filter and the
//! camera, and the whole generation twice from one seed.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]

use random_map::catalog::{Catalog, StartBox, UnitInfo, team_list};
use random_map::pipeline::{Ambients, Buffers, Generated, generate_map_with_catalog, sizes};
use random_map::resources::{OBJECTS_MAX, Object};
use random_map::script::{Define, Inputs};
use random_map::settings::{Entry, Resolved, Settings};
use random_map::units::{START_UNITS_MAX, StartUnit};

/// A small map of my own: one big continent, a three-tile hall, three workers, a ring mine and
/// a herd, with sand below sea level.
const SCRIPT: &[u8] = b"ConvergentSampleSize 10\nConvergentThreshold 0.01\nMaxLoopCount 40\n\
PlayerInnerRadius 0.6\nPlayerOuterRadius 0.8\nNeutralInnerRadius 0.1\nNeutralOuterRadius 0.3\n\
NumOuterNeutrals 0\nNumInnerNeutrals 0\nMinimumStartPositionToMapEdge 2\nWaterBorder 0\n\
OuterPushFromMapCenter 2\nInnerPushFromMapCenter 0\nPercentLand 0.85\nPlayerLandClumps 1\n\
PlayerLandChaos 0.2\nMaxIterationsClumpGrowth 200\nPlayerPercentFlat 0.05\n\
PlayerFlatClumps 1\nPlayerFlatChaos 0.1\nMaxIntElevation 10\nMinIntElevation -5\n\
InitialElevation 2\nFlatElevation 2\nLandElevationThreshold 0\nHeightMapChaos 0.3\n\
ElevationScale 4\nFilterHeightMap false\nHeightMapSmoothness 0\n\
DeclareRandomMapTerrain (kGround, Dirt)\nRandomMapTerrainRange (kGround, -5, -1, Sand)\n\
TerrainRegion (0, 100, kGround)\nTerrainChaos 0.5\nResourceTerrainTexture (Gold, Rock)\n\
PlaceUnit (Hall, -0.5, -0.5)\nPlaceUnit (Worker, 2, 0, 90)\nPlaceUnit (Worker, 2, 1, 90)\n\
PlaceUnit (Worker, 2, 2, 90)\nPlaceWorldUnitInRing (Mine, 6, 8)\n\
DefineHerd (kGoats, Goat, 4, 9, 11)\nDefineRandomHerdSet (kGoats)\nRandomHerdPerPlayer 1\n";

fn unit(name: &[u8]) -> Option<UnitInfo> {
    let plain = UnitInfo::PLAIN;
    match name {
        b"Hall" => Some(UnitInfo { tile_size: 3, ..plain }),
        b"Worker" => Some(UnitInfo { land_citizen: true, ..plain }),
        b"Mine" => Some(UnitInfo { tile_size: 2, resource: Some(1), ..plain }),
        b"Goat" | b"Wall" => Some(UnitInfo { wall: name == b"Wall", ..plain }),
        _ => None,
    }
}

fn tile_class(name: &[u8]) -> Option<u8> {
    match name {
        b"Dirt" => Some(0),
        b"Sand" => Some(4),
        b"Rock" => Some(2),
        _ => None,
    }
}

fn catalog<'a>(citizens: u32) -> Catalog<'a> {
    Catalog {
        unit: &unit,
        tile_class: &tile_class,
        citizens: [citizens; 16],
        ..random_map::catalog::plain()
    }
}

/// Everything one generation writes.
struct Store {
    defines: Vec<Define<'static>>,
    entries: Vec<Entry<'static>>,
    owners: Vec<u16>,
    taken: Vec<u32>,
    frontiers: Vec<(i32, i32)>,
    flat: Vec<u8>,
    cells: Vec<(i32, i32)>,
    heights: Vec<f32>,
    occupied: Vec<bool>,
    objects: Vec<Object>,
    units: Vec<&'static [u8]>,
    start_units: Vec<StartUnit<'static>>,
    paint_fractal: Vec<f32>,
    paint: Vec<random_map::paint::Paint<'static>>,
    cliffs: Vec<random_map::cliffs::Cliff>,
}

fn generate(seed: u32, players: u8, catalog: &Catalog<'_>) -> (Generated, Store) {
    generate_from(SCRIPT, seed, players, catalog).unwrap()
}

fn generate_from(
    script: &'static [u8],
    seed: u32,
    players: u8,
    catalog: &Catalog<'_>,
) -> Result<(Generated, Store), random_map::script::Error> {
    let (cells, working) = sizes(0);
    let mut store = Store {
        defines: vec![Define::default(); 256],
        entries: vec![Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 256],
        owners: vec![0; cells],
        taken: vec![0; cells],
        frontiers: vec![(0, 0); random_map::land::FRONTIER_MAPS * cells],
        flat: vec![0; cells],
        cells: vec![(0, 0); cells],
        heights: vec![0.0; working],
        occupied: vec![false; cells],
        objects: vec![Object::default(); OBJECTS_MAX],
        units: vec![&[][..]; OBJECTS_MAX],
        start_units: vec![StartUnit::default(); START_UNITS_MAX],
        paint_fractal: vec![0.0; working],
        paint: vec![None; cells],
        cliffs: vec![random_map::cliffs::Cliff::default(); cells],
    };
    let mut buffers = Buffers {
        defines: &mut store.defines,
        entries: &mut store.entries,
        owners: &mut store.owners,
        taken: &mut store.taken,
        frontiers: &mut store.frontiers,
        flat: &mut store.flat,
        cells: &mut store.cells,
        heights: &mut store.heights,
        occupied: &mut store.occupied,
        objects: &mut store.objects,
        units: &mut store.units,
        start_units: &mut store.start_units,
        paint_fractal: &mut store.paint_fractal,
        paint: &mut store.paint,
        cliffs: &mut store.cliffs,
    };
    let mut ambients = Ambients { offer: &|_| None, placed: &mut [] };
    let inputs = Inputs { player_count: players, size: 0, epoch: 1 };
    let map = generate_map_with_catalog(
        (script, &mut |_| None),
        inputs,
        seed,
        &mut buffers,
        &mut ambients,
        catalog,
    )?;
    Ok((map, store))
}

/// Reads `script` into settings.
fn settings_of<'s>(script: &'s [u8], entries: &'s mut [Entry<'s>]) -> Settings<'s, 's> {
    let mut settings = Settings::new(entries);
    let mut defines = [Define::default(); 8];
    let inputs = Inputs { player_count: 2, size: 0, epoch: 1 };
    random_map::settings::read(script, &mut |_| None, inputs, 5, &mut defines, &mut settings)
        .unwrap();
    settings
}

/// The start box takes each fixed placement, a unit of footprint 2 or more spanning its
/// footprint, and folds a wall's y extent into the x bounds as the DLL does.
#[test]
fn the_start_box_follows_the_fixed_placements() {
    let mut entries = vec![Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 64];
    let settings = settings_of(SCRIPT, &mut entries);
    let bounds = StartBox::new(&settings, &catalog(u32::MAX));
    assert_eq!(bounds, StartBox { min_x: -0.5, max_x: 2.5, min_y: -0.5, max_y: 2.5 });
    assert_eq!(bounds.span(), 3);
    let walled = b"PlaceUnit (Hall, -0.5, -0.5)\nPlaceWall (Wall, -3, 0, -3, 4)\n";
    let mut entries = vec![Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 8];
    let settings = settings_of(walled, &mut entries);
    let bounds = StartBox::new(&settings, &catalog(u32::MAX));
    assert_eq!(bounds.min_x, -3.0, "the wall's x lowers the minimum");
    assert_eq!(bounds.max_x, 4.0, "its y extent raises the x maximum");
    assert_eq!((bounds.min_y, bounds.max_y), (-0.5, 2.5), "and leaves y alone");
}

/// What a script asks for is built or refused, never cut to a bound of the port's: the shipped
/// scripts' largest counts (56 neutral lands, 110 fish) are kept whole, and a count past what the
/// stages hold is an error. (Holding such counts gave Huge and Gigantic maps other than
/// NeoEE's.)
#[test]
fn counts_are_kept_whole_or_refused() {
    use random_map::script::Error::TooLarge;
    let with = |extra: &str| -> &'static [u8] {
        let mut text = SCRIPT.to_vec();
        text.extend_from_slice(b"OuterNeutralLandClumps 1\nOuterNeutralLandChaos 0.2\n");
        text.extend_from_slice(b"OuterNeutralPercentLand 0.3\nOuterNeutralPercentFlat 0.05\n");
        text.extend_from_slice(b"OuterNeutralFlatClumps 1\nOuterNeutralFlatChaos 100\n");
        text.extend_from_slice(extra.as_bytes());
        text.leak()
    };
    let plain = catalog(u32::MAX);
    let (map, _) = generate_from(with("NumOuterNeutrals 56\n"), 17, 8, &plain).unwrap();
    assert_eq!(map.starts.outer_neutrals, 56);
    for past in [
        "NumOuterNeutrals 200\n",
        "NumOuterNeutrals 60\nNumInnerNeutrals 60\n",
        "ResourcePerPlayer (Gold, 5000)\n",
        "PlayerLandClumps 33\n",
        "MaxLoopCount 20000\n",
        "RandomHerdPerPlayer 2000\n",
    ] {
        let refused = generate_from(with(past), 17, 8, &plain).map(|(map, _)| map);
        assert_eq!(refused.unwrap_err(), TooLarge, "{past}");
    }
}

/// One seed gives one map, byte for byte, through every stage.
#[test]
fn one_seed_one_map() {
    let (first, a) = generate(17, 3, &catalog(u32::MAX));
    let (second, b) = generate(17, 3, &catalog(u32::MAX));
    assert_eq!(first, second);
    assert!(first.playable, "{first:?}");
    assert_eq!(a.owners, b.owners);
    assert_eq!(a.heights, b.heights);
    assert_eq!(a.paint, b.paint);
    assert_eq!(&a.start_units[..first.start_units], &b.start_units[..second.start_units]);
    assert_eq!(&a.objects[..first.objects], &b.objects[..second.objects]);
}

/// Starts are whole tiles after the push; each player's hall stands exactly at its offset and
/// its workers face their 90 degrees; the start box is the player's own land.
#[test]
fn fixed_units_stand_at_their_offsets() {
    let (map, store) = generate(23, 2, &catalog(u32::MAX));
    // The owners are the plug-in's grid, `N + 1` a side.
    let grid = map.shape.cells() as usize;
    for (index, start) in map.starts.players().iter().enumerate() {
        assert_eq!(start.x.fract(), 0.0, "pushed starts are whole tiles");
        let owner = u8::try_from(index + 1).unwrap();
        let mine: Vec<&StartUnit> =
            store.start_units[..map.start_units].iter().filter(|u| u.owner == owner).collect();
        assert_eq!(mine.len(), 4, "a hall and three workers");
        assert_eq!((mine[0].x, mine[0].y), (start.x - 0.5, start.y - 0.5));
        assert!((mine[1].facing - 90f32.to_radians()).abs() < 1.0e-5);
        for (dx, dy) in [(0, 0), (2, 2), (3, 3)] {
            let (x, y) = (start.x as usize + dx, start.y as usize + dy);
            assert_eq!(store.owners[y * grid + x], u16::from(owner), "the box is the player's");
        }
    }
}

/// Past the starting-citizen count, land citizens are skipped; other units are not.
#[test]
fn the_citizen_count_caps_land_citizens() {
    let (map, store) = generate(23, 2, &catalog(1));
    let units = &store.start_units[..map.start_units];
    let workers = units.iter().filter(|u| u.unit == b"Worker").count();
    assert_eq!(workers, 2, "one a player");
    assert_eq!(units.iter().filter(|u| u.unit == b"Hall").count(), 2);
}

/// A ring unit stands at a tile's centre in its ring, clear of the halls' reserved footprints;
/// as a gold resource it repaints its tile with the gold texture. Herd animals come last, for
/// the world, each within 0.375 of its cell's centre (`FUN_10013db2`'s jitter).
#[test]
fn ring_units_and_herds() {
    let (map, store) = generate(31, 2, &catalog(u32::MAX));
    let units = &store.start_units[..map.start_units];
    let grid = map.shape.grid() as usize;
    let mines: Vec<&StartUnit> = units.iter().filter(|u| u.unit == b"Mine").collect();
    assert_eq!(mines.len(), 2, "a mine a player");
    for mine in &mines {
        assert_eq!((mine.x.fract(), mine.y.fract()), (0.5, 0.5), "a tile's centre");
        assert_eq!(mine.owner, 0, "the world's");
        let near = map.starts.players().iter().any(|s| {
            let d = ((mine.x - s.x).powi(2) + (mine.y - s.y).powi(2)).sqrt();
            (5.0..=9.0).contains(&d)
        });
        assert!(near, "in a ring around a start");
        let tile = (mine.y as usize) * grid + mine.x as usize;
        assert_eq!(store.paint[tile], Some(&b"Rock"[..]), "the gold texture");
    }
    let first_goat = units.iter().position(|u| u.unit == b"Goat").expect("herds");
    assert!(units[first_goat..].iter().all(|u| u.unit == b"Goat" && u.owner == 0));
    let near_centre = |c: f32| (c - (c.floor() + 0.5)).abs() <= 0.375 + 1.0e-6;
    assert!(units[first_goat..].iter().all(|u| near_centre(u.x) && near_centre(u.y)));
    assert!(store.objects[..map.objects].iter().all(|o| o.kind != 4), "herds are not objects");
}

/// The records, which the stages follow, keep the players' order whatever their teams
/// (`FUN_10002438`, `FUN_1000263c`): a recorded game with teams 1, 2, 1 builds NeoEE's map so.
#[test]
fn teams_leave_the_record_order() {
    let teams = team_list(4, &|a, b| (a, b) == (0, 2) || (a, b) == (1, 3));
    let catalog = Catalog { teams, ..catalog(u32::MAX) };
    let (map, _) = generate(41, 4, &catalog);
    assert_eq!(&map.starts.order[..4], &[0, 1, 2, 3]);
    let (alone, _) = generate(41, 4, &self::catalog(u32::MAX));
    assert_eq!(&alone.starts.order[..4], &[0, 1, 2, 3]);
}

/// The camera starts over the viewer's start (by record order) plus 0.5, or the map's centre.
#[test]
fn the_camera_starts_over_the_viewer() {
    let (map, store) = generate(23, 2, &catalog(u32::MAX));
    let start = map.starts.points[usize::from(map.starts.order[0])];
    let camera = random_map::pipeline::camera(&map, &store.heights, Some(1));
    assert_eq!((camera[0], camera[1]), (start.x + 0.5, start.y + 0.5));
    let centre = random_map::pipeline::camera(&map, &store.heights, None);
    assert_eq!(centre[0], (map.shape.grid() as f32 + 1.0) * 0.5);
}

/// Elevation bands: floor plus 10, capped at 30, a level under −10 wrapping to 30.
#[test]
fn elevation_bands() {
    use random_map::paint::band;
    assert_eq!(band(0.0), 10);
    assert_eq!(band(-0.25), 9, "floored");
    assert_eq!(band(3.7), 13);
    assert_eq!(band(-10.0), 0);
    assert_eq!(band(-10.5), 30, "read unsigned");
    assert_eq!(band(25.0), 30);
}

/// The DLL's filter lowers a spike to one step above its swept neighbours and never raises a
/// pit; with every cell above sea level nothing is snapped.
#[test]
fn the_filter_limits_spikes() {
    let mut entries = vec![Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 64];
    let settings = settings_of(SCRIPT, &mut entries);
    let terrain = random_map::heights::Terrain::new(&settings).unwrap();
    let side = 8u32;
    let mut heights = vec![0.6f32; 64];
    heights[3 * 8 + 3] = 1.0;
    heights[5 * 8 + 5] = 0.4;
    random_map::heights::filter(&mut heights, side, &terrain);
    assert!(heights[3 * 8 + 3] <= 0.6 + terrain.step + 1.0e-6, "the spike is cut");
    assert_eq!(heights[5 * 8 + 5], 0.4, "the pit stays");
    assert!(heights.iter().all(|h| *h >= 0.4));
}

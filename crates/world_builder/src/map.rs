//! A random map generated from the user's scripts (`random_map`, `notes/random_maps.md`): its
//! tiles painted, its heights, and every unit it places, by class and by world player, in the
//! order the original makes them. The agreed game says what to generate
//! (`crate::agreed_game`); a command that draws a map or compares it looks at the generator's
//! own results as they stand ([`Drawn`]).

use crate::files::{database, normalized};
use game::agreed::Placed;
use random_map::ambients::{Offer, Offers, TERRAINS_MAX};
use random_map::catalog::{Catalog, UnitInfo};
use random_map::pipeline::{Ambients, Buffers, Generated, generate_map_with_catalog, sizes};
use random_map::resources::{OBJECTS_MAX, Object};
use random_map::script::{Define, Inputs};
use random_map::settings::{Entry, Resolved};
use std::collections::BTreeMap;
use std::path::Path;

/// Where the user's random map scripts are.
pub const SCRIPTS: &str = "game/installed/Empire Earth/Data/Random Map Scripts";
/// Folders the scripts' folder may hold, itself included.
const FOLDERS_MAX: usize = 1024;

/// Every script, keyed as includes name them (`Common\Map Climate`).
pub type Scripts = BTreeMap<Vec<u8>, Vec<u8>>;

/// What to generate.
#[derive(Clone, Copy, Debug)]
pub struct Wanted<'a> {
    /// The map script's name, whatever its case.
    pub script: &'a [u8],
    /// `player_count` is the players the generator places.
    pub inputs: Inputs,
    pub seed: u32,
    /// Each generator player's team (`random_map::catalog::team_list`) and starting-citizen cap.
    pub teams: [u8; 16],
    pub citizens: [u32; 16],
    /// The world player of each of the generator's (index 0 the world's).
    pub owners: [u8; 17],
}

/// A generated map, ready to build a world on.
#[derive(Clone, Debug)]
pub struct Map {
    /// The generator's side: the map is `2 × side` tiles across, as a scenario's two sides.
    pub side: u32,
    /// Each vertex's height in world units, `(2·side + 1)²` row by row.
    pub heights: Vec<f32>,
    /// Each tile's painted terrain (`dbterrain` position), `(2·side)²` row by row.
    pub terrains: Vec<u8>,
    /// Each mesh terrain entry's terrain, `(2·side)²` row by row: the cliff face the painter
    /// put there, else the terrain of the last tile painted over it (`crate::map::shown`). It
    /// is what the original's map chunk holds for each tile (`EEMap::Save` 005138c9), which
    /// differs from [`Map::terrains`] where a later tile was painted over the entry.
    pub shown: Vec<u8>,
    /// The terrain whose colour set each vertex took last as the map was painted,
    /// `(2·side + 1)²` row by row, none for a vertex nothing painted (`crate::map::corners`).
    pub corners: Vec<Option<u8>>,
    /// The `dbcliffterrain` id the script's `CliffTexture` names, which the map keeps
    /// (`SetCliffTexture_00513923`, `+0x181740`); none where it names no record.
    pub cliff_record: Option<u32>,
    /// The default terrain (`DAT_008d1fd0`), which the map keeps at `+0x181734`.
    pub default_terrain: u32,
    /// Every unit, in the order made.
    pub units: Vec<Placed>,
    /// How many of `units`, at the end, are ambient objects (`notes/random_maps.md` 5.10).
    pub ambients: usize,
    /// The script's `MapCharacteristics` (bit 0 an island map), which the computer players take.
    pub characteristics: u32,
    /// Where the camera opens for each of the generator's players, and for someone who only
    /// watches (`random_map::pipeline::camera`).
    pub cameras: Vec<[f32; 3]>,
    pub watcher_camera: [f32; 3],
}

/// The generator's results as they stand, for a command that draws or compares them.
#[derive(Debug)]
pub struct Drawn<'d, 's> {
    pub map: &'d Generated,
    pub store: &'d mut Store<'s>,
    pub lookups: &'d Lookups,
    /// Each ambient object's tile and class.
    pub ambients: &'d [(i32, i32, u16)],
}

/// Every `.rmv` under the scripts folder.
pub fn scripts(root: &Path) -> Result<Scripts, String> {
    let base = root.join(SCRIPTS);
    let (mut files, mut pending) = (BTreeMap::new(), vec![base.clone()]);
    for _ in 0..FOLDERS_MAX {
        let Some(directory) = pending.pop() else { break };
        let entries =
            std::fs::read_dir(&directory).map_err(|e| format!("{}: {e}", directory.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| format!("{}: {e}", directory.display()))?.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rmv")) {
                let relative = path.strip_prefix(&base).map_err(|e| e.to_string())?;
                let key = relative.with_extension("").to_string_lossy().replace('/', "\\");
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                files.insert(key.into_bytes(), bytes);
            }
        }
    }
    assert!(files.len() < 10_000, "a folder of scripts");
    assert!(files.keys().all(|k| !k.is_empty() && !k.contains(&b'/')), "as includes name them");
    Ok(files)
}

/// The script `name` names, whatever its case, its folders set off by either slash as Windows
/// opens it (NeoEE's `_Uniquely Random` includes `Common/Map Climate`).
pub fn script<'f>(files: &'f Scripts, name: &[u8]) -> Option<&'f [u8]> {
    let folded = |b: &u8| if *b == b'/' { b'\\' } else { b.to_ascii_lowercase() };
    let same = |key: &[u8]| key.iter().map(folded).eq(name.iter().map(folded));
    let found = files.iter().find(|(k, _)| same(k)).map(|(_, v)| v);
    assert!(found.is_none() || !name.is_empty(), "scripts have names");
    assert!(files.get(name).is_none() || found.is_some(), "an exact name is found");
    found.map(Vec::as_slice)
}

/// The storage one generation borrows, sized for map size `size`.
#[derive(Debug)]
pub struct Store<'s> {
    pub defines: Vec<Define<'s>>,
    pub entries: Vec<Entry<'s>>,
    pub owners: Vec<u16>,
    pub taken: Vec<u32>,
    pub frontiers: Vec<(i32, i32)>,
    pub flat: Vec<u8>,
    pub cells: Vec<(i32, i32)>,
    pub heights: Vec<f32>,
    pub occupied: Vec<bool>,
    pub objects: Vec<Object>,
    pub units: Vec<&'s [u8]>,
    pub start_units: Vec<random_map::units::StartUnit<'s>>,
    pub paint_fractal: Vec<f32>,
    pub paint: Vec<random_map::paint::Paint<'s>>,
    pub cliffs: Vec<random_map::cliffs::Cliff>,
}

impl<'s> Store<'s> {
    pub fn new(size: u8) -> Store<'s> {
        let (cells, working) = sizes(size);
        let entry = Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 };
        let frontiers = random_map::land::FRONTIER_MAPS * cells;
        let store = Store {
            defines: vec![Define::default(); 4096],
            entries: vec![entry; 1024],
            owners: vec![0; cells],
            taken: vec![0; cells],
            frontiers: vec![(0, 0); frontiers],
            flat: vec![0; cells],
            cells: vec![(0, 0); cells],
            heights: vec![0.0; working],
            occupied: vec![false; cells],
            objects: vec![Object::default(); OBJECTS_MAX],
            units: vec![&[][..]; OBJECTS_MAX],
            start_units: vec![
                random_map::units::StartUnit::default();
                random_map::units::START_UNITS_MAX
            ],
            paint_fractal: vec![0.0; working],
            paint: vec![None; cells],
            cliffs: vec![random_map::cliffs::Cliff::default(); cells],
        };
        assert!(store.heights.len() > store.owners.len(), "the working grid is the larger");
        assert_eq!(store.cells.len(), store.owners.len());
        assert_eq!(store.objects.len(), store.units.len(), "a unit name per object");
        store
    }

    pub fn buffers(&mut self) -> Buffers<'_, 's> {
        assert_eq!(self.owners.len(), self.flat.len());
        assert_eq!(self.occupied.len(), self.owners.len());
        assert_eq!(self.paint.len(), self.owners.len(), "a paint per cell");
        Buffers {
            defines: &mut self.defines,
            entries: &mut self.entries,
            owners: &mut self.owners,
            taken: &mut self.taken,
            frontiers: &mut self.frontiers,
            flat: &mut self.flat,
            cells: &mut self.cells,
            heights: &mut self.heights,
            occupied: &mut self.occupied,
            objects: &mut self.objects,
            units: &mut self.units,
            start_units: &mut self.start_units,
            paint_fractal: &mut self.paint_fractal,
            paint: &mut self.paint,
            cliffs: &mut self.cliffs,
        }
    }
}

/// The game's units and terrains as the generator asks about them: `dbobjects` for units,
/// unit set 9 for walls (`class+0x612`, `notes/world.md`), and each terrain's tile class by its
/// name.
#[derive(Debug)]
pub struct Lookups {
    objects: Vec<u8>,
    walls: Vec<bool>,
    /// Each terrain's normalized name, by position, and its class.
    terrains: Vec<(Vec<u8>, u8)>,
    /// Each `dbcliffterrain` record's normalized name and its faces.
    cliffs: Vec<(Vec<u8>, random_map::cliffs::CliffTerrains)>,
    /// Each `dbcliffterrain` record's normalized name and its id.
    cliff_ids: Vec<(Vec<u8>, u32)>,
    /// The default terrain ([`crate::tables::default_terrain`]).
    default_terrain: u32,
}

impl Lookups {
    /// Reads them under `root`; `terrains_bytes` is `dbterrain`'s bytes.
    pub fn load(root: &Path, terrains_bytes: &[u8]) -> Result<Lookups, String> {
        let objects = database(root, "dbobjects.dat")?;
        let mut classes = vec![game::classes::Class::default(); game::classes::CLASS_COUNT_MAX];
        game::classes::load(&objects, &mut classes).map_err(|e| format!("dbobjects: {e:?}"))?;
        let mut sets = vec![[0u64; game::effects::SET_WORDS]; game::effects::UNIT_SET_COUNT_MAX];
        let mut scratch = sets.clone();
        let table = database(root, "dbunitset.dat")?;
        game::effects::load_sets(&table, &classes, &mut sets, &mut scratch)
            .map_err(|e| format!("dbunitset: {e:?}"))?;
        let walls = (0..classes.len()).map(|c| sets[9][c / 64] >> (c % 64) & 1 == 1).collect();
        let names = terrain_names(terrains_bytes)?;
        let classes = crate::tables::terrain_classes(terrains_bytes)?;
        assert_eq!(names.len(), classes.len(), "a class a terrain");
        let terrains: Vec<(Vec<u8>, u8)> = names.into_iter().zip(classes).collect();
        let cliff_bytes = database(root, "dbcliffterrain.dat")?;
        let cliffs = cliff_records(&cliff_bytes)?;
        let cliff_ids = cliff_ids(&cliff_bytes)?;
        let default_terrain = u32::from(crate::tables::default_terrain(terrains_bytes)?);
        assert!(!terrains.is_empty(), "dbterrain names its terrains");
        Ok(Lookups { objects, walls, terrains, cliffs, cliff_ids, default_terrain })
    }

    /// The id of the cliff record `name` names (`CliffTexture`).
    pub fn cliff_id(&self, name: &[u8]) -> Option<u32> {
        let wanted = normalized(name);
        let found = self.cliff_ids.iter().find(|(n, _)| *n == wanted).map(|(_, id)| *id);
        assert!(!wanted.is_empty() || found.is_none(), "an empty name names nothing");
        assert!(self.cliff_ids.len() >= usize::from(found.is_some()), "found among them");
        found
    }

    /// The faces of the cliff record `name` names (`CliffTexture`).
    pub fn cliff(&self, name: &[u8]) -> Option<random_map::cliffs::CliffTerrains> {
        let wanted = normalized(name);
        let found = self.cliffs.iter().find(|(n, _)| *n == wanted).map(|(_, c)| *c);
        assert!(found.is_none_or(|c| c.first <= c.last), "faces in order");
        let faces = self.terrains.len();
        assert!(found.is_none_or(|c| usize::from(c.last) < faces), "faces are terrains");
        found
    }

    pub fn unit(&self, name: &[u8]) -> Option<UnitInfo> {
        use db::generated::dbobjects::RECORD_BYTES;
        let table = db::Table::parse(&self.objects, RECORD_BYTES).ok()?;
        let wall = |class: u16| self.walls.get(usize::from(class)).copied().unwrap_or(false);
        let info = random_map::catalog::unit_from_objects(&table, name, &wall);
        assert!(info.is_none_or(|i| i.tile_size >= 1), "a footprint");
        info
    }

    pub fn tile_class(&self, name: &[u8]) -> Option<u8> {
        let wanted = normalized(name);
        let found = self.terrains.iter().find(|(n, _)| *n == wanted).map(|(_, c)| *c);
        assert!(found.is_none() || !wanted.is_empty() || name.is_empty(), "named");
        let classes = rts_engine::map::TILE_CLASS_COUNT;
        assert!(found.is_none_or(|c| usize::from(c) < classes), "a class of the map's");
        found
    }

    /// Each painted tile's terrain by `dbterrain` position; none unpainted, or for a name the
    /// table lacks.
    pub fn painted(&self, paint: &[random_map::paint::Paint<'_>]) -> Vec<Option<u8>> {
        let place = |name: &[u8]| {
            let wanted = normalized(name);
            let at = self.terrains.iter().position(|(n, _)| *n == wanted)?;
            u8::try_from(at).ok()
        };
        let found: Vec<Option<u8>> = paint.iter().map(|p| place(p.as_ref()?)).collect();
        assert_eq!(found.len(), paint.len(), "a terrain or none per tile");
        assert!(self.terrains.len() <= 256, "terrains are indexed by a byte");
        found
    }

    /// The `dbobjects` position of each unit name ([`unit_classes`]).
    pub fn classes(&self, units: &[&[u8]]) -> Result<Vec<Option<u16>>, String> {
        let found = unit_classes(&self.objects, units)?;
        let known = |class: &u16| usize::from(*class) < self.walls.len();
        assert!(found.iter().flatten().all(known), "classes the rules hold");
        assert_eq!(found.len(), units.len(), "a lookup a name");
        Ok(found)
    }
}

/// Each cliff record of `dbcliffterrain` with an id and faces that are terrains in order.
fn cliff_records(
    bytes: &[u8],
) -> Result<Vec<(Vec<u8>, random_map::cliffs::CliffTerrains)>, String> {
    use db::generated::dbcliffterrain::{RECORD_BYTES, Row};
    let table =
        db::Table::parse(bytes, RECORD_BYTES).map_err(|e| format!("dbcliffterrain: {e:?}"))?;
    let records: Vec<_> = (0..table.count())
        .filter_map(|p| table.record(p).and_then(Row::new))
        .filter(|row| row.id() >= 0)
        .filter_map(|row| {
            let first = u8::try_from(row.terrain_first()).ok()?;
            let last = u8::try_from(row.terrain_last()).ok()?;
            let faces = random_map::cliffs::CliffTerrains { first, last };
            (first <= last).then(|| (normalized(row.name()), faces))
        })
        .collect();
    assert!(records.iter().all(|(_, c)| c.first <= c.last));
    assert!(records.len() <= usize::try_from(table.count()).unwrap_or(usize::MAX));
    Ok(records)
}

/// The script's `CliffTexture` among the reading's statements, the latest one's name.
fn cliff_texture<'s>(entries: &[Entry<'s>]) -> Option<&'s [u8]> {
    let keywords = &random_map::keywords::KEYWORDS;
    let position = keywords.iter().position(|k| k.name == "CliffTexture");
    let position = position.and_then(|p| u8::try_from(p).ok());
    assert!(position.is_some(), "CliffTexture is a keyword");
    let found = entries.iter().rev().find(|e| Some(e.keyword) == position && e.count >= 1);
    let name = match found.map(|e| e.values[0]) {
        Some(Resolved::Name(name)) => Some(name),
        _ => None,
    };
    assert!(name.is_none_or(|n| !n.is_empty()), "a name");
    name
}

/// Each mesh terrain entry's terrain, `grid²` row by row: its cliff face, else the painted
/// terrain of the last tile painted over it (`random_map::paint::show`), else the tile's own
/// (`terrains`, an entry off the map, which no file holds).
fn shown(terrains: &[u8], painted: &[Option<u8>], cliffs: &[random_map::cliffs::Cliff]) -> Vec<u8> {
    assert_eq!(terrains.len(), cliffs.len(), "an entry a tile");
    assert_eq!(painted.len(), cliffs.len(), "a paint a tile");
    let shown: Vec<u8> = terrains
        .iter()
        .zip(cliffs)
        .map(|(own, entry)| {
            let from = entry.from.and_then(|t| painted[t as usize]);
            entry.face.or(from).unwrap_or(*own)
        })
        .collect();
    assert_eq!(shown.len(), terrains.len());
    shown
}

/// The terrain whose colour set each vertex took last as the map was painted, `(grid + 1)²`
/// row by row. Painting tile `(x, y)` (`PaintTileTerrain_00512d13` through `FUN_00512dfb`)
/// gives its four corners `(x, y)` to `(x + 1, y + 1)` its terrain's colour set as it writes
/// the entries `(x − 1, y − 1)` to `(x, y)`, so vertex `(x, y)` is coloured by whatever last
/// wrote entry `(x − 1, y − 1)`: its shown terrain, a cliff face's too (`PaintCliffs_00512fb0`
/// rewrites the colours around a face). A vertex whose entry is off the diamond takes the
/// painted terrain of the last of its tiles the painter reached: every dry tile, then every
/// water tile, `x` outer and `y` inner (`PaintTiles` 0066eb76) **[port: a later repaint of such
/// a tile, a cliff face beside the edge, is not followed]**.
fn corners(
    shape: random_map::positions::Shape,
    (shown, painted): (&[u8], &[Option<u8>]),
    heights: &[f32],
) -> Vec<Option<u8>> {
    let grid = shape.grid();
    let row = grid + 1;
    assert_eq!(heights.len(), (row * row) as usize, "a height a vertex");
    assert_eq!(shown.len(), (grid * grid) as usize, "an entry a tile");
    let height = |x: u32, y: u32| heights[(y * row + x) as usize];
    let dry = |x: u32, y: u32| {
        let corners = [height(x, y), height(x + 1, y), height(x, y + 1), height(x + 1, y + 1)];
        corners.into_iter().fold(f32::INFINITY, f32::min) >= 0.0
    };
    let on = |x: i64, y: i64| {
        let fits = |v: i64| i32::try_from(v).ok();
        matches!((fits(x), fits(y)), (Some(a), Some(b)) if shape.on_map(a, b))
    };
    let mut corners = vec![None; (row * row) as usize];
    for y in 0..row {
        for x in 0..row {
            let (ex, ey) = (i64::from(x) - 1, i64::from(y) - 1);
            corners[(y * row + x) as usize] = if on(ex, ey) {
                Some(shown[(u32::try_from(ey).expect("on the map") * grid + x - 1) as usize])
            } else {
                let tiles = [(ex, ey), (ex + 1, ey), (ex, ey + 1), (ex + 1, ey + 1)];
                let painted_tiles =
                    tiles.into_iter().filter(|(tx, ty)| on(*tx, *ty)).filter_map(|(tx, ty)| {
                        let (tx, ty) = (u32::try_from(tx).ok()?, u32::try_from(ty).ok()?);
                        let terrain = painted[(ty * grid + tx) as usize]?;
                        Some(((!dry(tx, ty), tx, ty), terrain))
                    });
                painted_tiles.max_by_key(|(order, _)| *order).map(|(_, terrain)| terrain)
            };
        }
    }
    assert_eq!(corners.len(), (row * row) as usize);
    corners
}

/// Tile `(x, y)`'s water byte, the mesh entry's `+3` that a saved game's map chunk keeps as the
/// tile's variant, where `wet(x, y)` says whether a tile's lowest corner is below the sea
/// (`ApplyHeightsToMesh_0066f59d`), none off the diamond: 0 for a dry tile, and for a water tile
/// 1 with the bits of each dry tile beside it (`GETerrainMesh::ComputeShorelines` 10038e18):
/// `(x − 1, y + 1)` 4, `(x + 1, y + 1)` 8, `(x − 1, y − 1)` 2, `(x + 1, y − 1)` 0x10, `(x, y +
/// 1)` 0xc, `(x + 1, y)` 0x18, `(x, y − 1)` 0x12 and `(x − 1, y)` 6. A neighbour off the
/// diamond adds nothing.
pub fn shoreline(wet: &dyn Fn(i64, i64) -> Option<bool>, x: i64, y: i64) -> u8 {
    if wet(x, y) != Some(true) {
        return 0;
    }
    let beside = [
        ((-1, 1), 4),
        ((1, 1), 8),
        ((-1, -1), 2),
        ((1, -1), 0x10),
        ((0, 1), 0xc),
        ((1, 0), 0x18),
        ((0, -1), 0x12),
        ((-1, 0), 6),
    ];
    let byte = beside
        .iter()
        .filter(|((dx, dy), _)| wet(x + dx, y + dy) == Some(false))
        .fold(1u8, |byte, (_, bit)| byte | bit);
    assert!(byte & 1 == 1, "a water tile");
    assert!(byte < 0x20, "five bits");
    byte
}

/// Each terrain's run of palette colours (`dbterrain`'s type, `dbterraintype`'s
/// `terrain_color_first` to `terrain_color_last`), and the water's run and depth: the run of
/// the last used terrain with its water byte set, and `−(k × water_depth)` (`FUN_0051371f`,
/// `SetGlobalWaterState`), from the user's databases under `root`.
pub type ColourRuns = (Vec<Option<(u8, u8)>>, Option<((u8, u8), f32)>);

/// The [`ColourRuns`] of the user's databases under `root`.
pub fn colour_runs(root: &Path) -> Result<ColourRuns, String> {
    use db::generated::dbterraintype::{RECORD_BYTES, Row};
    let types = database(root, "dbterraintype.dat")?;
    let table = db::Table::parse(&types, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let type_run = |kind: i32| -> Option<(u8, u8)> {
        let row = table.record(u32::try_from(kind).ok()?).and_then(Row::new)?;
        let (first, last) = (row.terrain_color_first(), row.terrain_color_last());
        let count = u8::try_from(last.checked_sub(first)?.checked_add(1)?).ok()?;
        Some((u8::try_from(first).ok()?, count)).filter(|(_, n)| *n > 0)
    };
    let terrains = database(root, "dbterrain.dat")?;
    let (mut runs, mut water) = (Vec::new(), None);
    db::variable::frame("dbterrain.dat", &terrains, &mut |piece| {
        if piece.kind == "terrain"
            && let Some(row) = db::generated::dbterrain_terrain::Row::new(piece.record)
        {
            runs.push(type_run(row.terrain_type()));
            if row.water() && row.slot() != -1 {
                water = Some((runs.len() - 1, row.water_depth()));
            }
        }
    })
    .map_err(|e| format!("dbterrain: {e:?}"))?;
    #[allow(clippy::cast_precision_loss, reason = "a small depth")]
    let water = water.and_then(|(at, depth)| {
        let run = runs[at]?;
        let depth = -(random_map::heights::HEIGHT_SCALE * depth as f32);
        (depth < 0.0).then_some((run, depth))
    });
    assert!(runs.len() <= 256, "terrains are indexed by a byte");
    assert!(runs.iter().flatten().all(|(_, count)| *count > 0), "runs have colours");
    Ok((runs, water))
}

/// Each `dbcliffterrain` record's normalized name and its id, which the script's
/// `CliffTexture` resolves to and the map keeps (`SetCliffTexture_00513923`).
fn cliff_ids(bytes: &[u8]) -> Result<Vec<(Vec<u8>, u32)>, String> {
    use db::generated::dbcliffterrain::{RECORD_BYTES, Row};
    let table =
        db::Table::parse(bytes, RECORD_BYTES).map_err(|e| format!("dbcliffterrain: {e:?}"))?;
    let records: Vec<(Vec<u8>, u32)> = (0..table.count())
        .filter_map(|p| table.record(p).and_then(Row::new))
        .filter_map(|row| Some((normalized(row.name()), u32::try_from(row.id()).ok()?)))
        .collect();
    assert!(records.len() <= usize::try_from(table.count()).unwrap_or(usize::MAX));
    assert!(records.iter().all(|(name, _)| !name.contains(&b' ')), "normalized");
    Ok(records)
}

/// Each `dbterrain` terrain's normalized name, by position.
fn terrain_names(file: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut names = Vec::new();
    db::variable::frame("dbterrain.dat", file, &mut |piece| {
        if piece.kind == "terrain"
            && let Some(row) = db::generated::dbterrain_terrain::Row::new(piece.record)
        {
            names.push(normalized(row.name()));
        }
    })
    .map_err(|e| format!("dbterrain: {e:?}"))?;
    assert!(names.len() <= 256, "terrains are indexed by a byte");
    assert!(names.iter().all(|n| !n.contains(&b' ')), "normalized");
    Ok(names)
}

/// The `dbobjects` position of each unit name, matched as the game matches names; an empty
/// name finds nothing.
pub fn unit_classes(objects: &[u8], units: &[&[u8]]) -> Result<Vec<Option<u16>>, String> {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let table = db::Table::parse(objects, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let names: Vec<(u16, &[u8])> = (0..table.count())
        .filter_map(|p| Some((u16::try_from(p).ok()?, table.record(p).and_then(Row::new)?.name())))
        .filter(|(_, name)| !name.is_empty())
        .collect();
    let found: Vec<Option<u16>> = units
        .iter()
        .map(|unit| {
            let matches = |(_, name): &&(u16, &[u8])| random_map::forests::same_unit(unit, name);
            (!unit.is_empty()).then(|| names.iter().find(matches).map(|(p, _)| *p)).flatten()
        })
        .collect();
    assert_eq!(found.len(), units.len(), "a lookup per unit");
    assert!(!names.is_empty(), "dbobjects names its classes");
    assert!(
        units.iter().zip(&found).all(|(u, f)| !u.is_empty() || f.is_none()),
        "empty finds none"
    );
    Ok(found)
}

/// The map's `(N + 1)²` vertex heights in world units, row by row.
fn mesh_heights(store: &Store<'_>, map: &Generated) -> Vec<f32> {
    let row = map.shape.grid() + 1;
    let heights: Vec<f32> = (0..row * row)
        .map(|v| {
            random_map::heights::vertex_height(
                &store.heights,
                map.working,
                &map.terrain,
                v % row,
                v / row,
            )
        })
        .collect();
    assert_eq!(heights.len(), (row * row) as usize);
    assert!(heights.iter().all(|h| h.is_finite()));
    heights
}

/// Gives each cliff tile a cliff face as its terrain, so the world reads its class as a cliff's
/// (every `dbcliffterrain` face is of class 9): its own face, or, for a cliff tile whose entry
/// holds none, the first face of the record the painter used (`record`). The painter's second
/// sweep makes cliffs of tiles with no face of their own (the whole edge of the diamond toward
/// `(0, 0)`, even on a map with no other cliff), and a later repaint takes a cliff's entry away
/// without its class (`PaintTileTerrain_00512d13` writes the class of its own tile only). The
/// original keeps the class apart from the terrain, so those tiles show their painted terrain;
/// the port's map takes the class from the terrain, so a face on a tile that is not a cliff is
/// not shown.
fn show_cliffs(
    terrains: &mut [u8],
    cliffs: &[random_map::cliffs::Cliff],
    record: Option<random_map::cliffs::CliffTerrains>,
) {
    assert_eq!(terrains.len(), cliffs.len(), "a cliff state per tile");
    assert!(record.is_some() || cliffs.iter().all(|c| !c.cliff), "cliffs come from a record");
    let Some(record) = record else { return };
    for (terrain, cliff) in terrains.iter_mut().zip(cliffs) {
        if cliff.cliff || cliff.sunk {
            *terrain = cliff.face.unwrap_or(record.first);
        }
    }
    let faces = record.first..=record.last;
    assert!(cliffs.iter().zip(&*terrains).all(|(c, t)| !c.cliff || faces.contains(t)));
}

/// Generates the map `wanted` from the user's files under `root`. `look` sees the generator's own
/// results before they become the [`Map`].
pub fn generate(
    root: &Path,
    wanted: &Wanted<'_>,
    look: &mut dyn FnMut(Drawn<'_, '_>) -> Result<(), String>,
) -> Result<Map, String> {
    let files = scripts(root)?;
    let found = script(&files, wanted.script);
    let found =
        found.ok_or_else(|| format!("no map type {:?}", String::from_utf8_lossy(wanted.script)))?;
    let terrain_bytes = database(root, "dbterrain.dat")?;
    let mut offer_storage = vec![Offer::EMPTY; TERRAINS_MAX];
    let offers = Offers::read(&terrain_bytes, &mut offer_storage)
        .map_err(|e| format!("dbterrain: {e:?}"))?;
    let lookups = Lookups::load(root, &terrain_bytes)?;
    let mut store = Store::new(wanted.inputs.size);
    let mut placed = vec![random_map::paint::Placed::default(); store.owners.len()];
    let map = generate_map_with_catalog(
        (found, &mut |path| script(&files, path)),
        wanted.inputs,
        wanted.seed,
        &mut store.buffers(),
        &mut Ambients { offer: &|name| offers.offer(name), placed: &mut placed },
        &Catalog {
            unit: &|name| lookups.unit(name),
            tile_class: &|name| lookups.tile_class(name),
            cliff: &|name| lookups.cliff(name),
            teams: wanted.teams,
            citizens: wanted.citizens,
        },
    )
    .map_err(|e| format!("random map: {e:?}"))?;
    let grid = map.shape.grid();
    let players = usize::from(wanted.inputs.player_count);
    assert_eq!(map.starts.players, players, "a start a player");
    assert_eq!(grid, map.shape.side * 2, "the grid is twice the side");
    let ambients = ambient_classes(&offers, grid, &placed[..map.ambients]);
    look(Drawn { map: &map, store: &mut store, lookups: &lookups, ambients: &ambients })?;
    let tiles = (grid * grid) as usize;
    let painted = lookups.painted(&store.paint[..tiles]);
    let mut terrains: Vec<u8> = painted.iter().map(|t| t.unwrap_or(0)).collect();
    show_cliffs(&mut terrains, &store.cliffs[..tiles], map.cliff_faces);
    let shown = shown(&terrains, &painted, &store.cliffs[..tiles]);
    let heights = mesh_heights(&store, &map);
    let corners = corners(map.shape, (&shown, &painted), &heights);
    let cliff_record = cliff_texture(&store.entries).and_then(|name| lookups.cliff_id(name));
    // The ambient objects are made as their tiles are painted (`PaintTiles` 0066eb76, stage 14),
    // before every other unit, so they take the world's first ids.
    #[allow(clippy::cast_precision_loss, reason = "small grids")]
    let scenery = ambients.iter().map(|&(x, y, class)| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        Placed { owner: 0, class, x, y, facing: None }
    });
    let mut units: Vec<Placed> = scenery.collect();
    units.extend(place(&lookups, &store, &map)?);
    for unit in &mut units {
        unit.owner = wanted.owners[usize::from(unit.owner)];
    }
    let camera = |viewer| random_map::pipeline::camera(&map, &store.heights, viewer);
    let made = Map {
        side: map.shape.side,
        heights,
        terrains,
        shown,
        corners,
        cliff_record,
        default_terrain: lookups.default_terrain,
        units,
        ambients: ambients.len(),
        characteristics: random_map::settings::map_characteristics(&store.entries),
        cameras: (1..=players).map(|player| camera(Some(player))).collect(),
        watcher_camera: camera(None),
    };
    assert!(made.units[..made.ambients].iter().all(|u| u.owner == 0));
    assert_eq!(made.terrains.len(), tiles, "a terrain per tile");
    Ok(made)
}

/// Each placed ambient object's tile and `dbobjects` class: its pick in the list of
/// the terrain it was placed on (`notes/random_maps.md` 5.10).
pub fn ambient_classes(
    offers: &Offers<'_>,
    grid: u32,
    placed: &[random_map::paint::Placed],
) -> Vec<(i32, i32, u16)> {
    assert!(placed.len() <= (grid * grid) as usize, "an ambient object a tile at most");
    let found: Vec<(i32, i32, u16)> =
        placed.iter().filter_map(|p| Some((p.x, p.y, offers.class(*p)?))).collect();
    assert_eq!(found.len(), placed.len(), "every ambient object's terrain lists it");
    let inside = |at: i32| at >= 0 && at.unsigned_abs() < grid;
    assert!(found.iter().all(|(x, y, _)| inside(*x) && inside(*y)), "inside the map");
    found
}

/// The starting units (their players', each where and as the generator turned it: a fixed offset
/// from the start, a ring tile's centre, or a herd animal's jittered point), then the objects
/// (the world's, at their tiles' centres), by class; names `dbobjects` lacks are left out. For a
/// script that places no starting units, a town centre and three citizens at each start **[port]**.
fn place(lookups: &Lookups, store: &Store<'_>, map: &Generated) -> Result<Vec<Placed>, String> {
    let objects = &store.objects[..map.objects];
    let starting = &store.start_units[..map.start_units];
    let names: Vec<&[u8]> = starting.iter().map(|u| u.unit).collect();
    let mut units = Vec::new();
    for (unit, class) in starting.iter().zip(lookups.classes(&names)?) {
        let Some(class) = class else { continue };
        let facing = Some(unit.facing);
        units.push(Placed { owner: unit.owner, class, x: unit.x, y: unit.y, facing });
    }
    for (object, class) in objects.iter().zip(lookups.classes(&store.units[..map.objects])?) {
        let Some(class) = class else { continue };
        #[allow(clippy::cast_precision_loss, reason = "small grids")]
        let (x, y) = (object.x as f32 + 0.5, object.y as f32 + 0.5);
        units.push(Placed { owner: 0, class, x, y, facing: None });
    }
    if starting.is_empty() {
        let roster = game::computer::Roster::named(&lookups.objects)?;
        for (owner, start) in (1u8..).zip(map.starts.players()) {
            let mut camp = |class, dx, dy| {
                units.push(Placed { owner, class, x: start.x + dx, y: start.y + dy, facing: None });
            };
            camp(roster.town_center, 0.5, 0.5);
            for (dx, dy) in [(-2.0, 0.5), (0.5, -2.0), (2.5, 2.5)] {
                camp(roster.citizen, dx, dy);
            }
        }
    }
    assert!(units.iter().all(|u| u.x.is_finite() && u.y.is_finite()), "on the map");
    assert!(units.iter().all(|u| usize::from(u.owner) <= map.starts.players), "owners");
    Ok(units)
}

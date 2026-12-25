//! The live 3D view: a scenario's terrain drawn through the software rasterizer each frame, the
//! camera moved by the arrow keys and zoomed with `=` and `-`.

use render::command::{Command, List, Pools, Recorded};
use render::raster::{Point2, Target, Vertex};
use rts_engine::map::{Map, Storage, Tile, counts};
use view::model::Pose;
use view::scene::{
    Camera, INDICES_MAX, PASS_ENTRIES_MAX, QUAD_INDICES_MAX, QUAD_VERTICES_MAX, TextureSet,
    VERTICES_MAX, terrain, terrain_textured,
};

/// The map and terrain colours a scene draws, loaded from the user's files.
pub struct World {
    tiles: Vec<Tile>,
    heights: Vec<f32>,
    counters: Vec<u16>,
    map_chunk: Vec<u8>,
    terrain_classes: Vec<u8>,
    pub colours: Vec<[u8; 3]>,
    /// Per terrain: its texture base path, its pieces' grid and the tiles a piece spans, from
    /// `dbterrain`.
    textures: Vec<(String, u32, u32, u32)>,
    /// How the terrain is tinted (`notes/rendering.md` 8.2.1): per terrain, its type's run of
    /// palette entries; the palette from `colorpalette.tga`; the map's colour-noise seed.
    pub shading: Shading,
    /// The water terrain (`dbterrain` `water`), by terrain index.
    pub water: Option<u8>,
    /// The milliseconds between the water's frames: the water terrain's
    /// `water_frame_milliseconds` (`SetGlobalWaterState` from `FUN_0051371f`).
    pub water_period: u32,
    /// A generated map's side, vertex heights and tile terrains (`crate::skirmish`), in place
    /// of a scenario's map chunk.
    generated: Option<(u32, Vec<f32>, Vec<u8>)>,
    /// What the scenario editor's brushes colour and paint with.
    pub ground: TerrainTables,
}

/// The terrain tables the scenario editor's brushes read: per terrain its type
/// (`dbterrain` `terrain_type`) and whether the brush only places its objects
/// (`objects_only`, terrain `+0x87`); per terrain type its run in the colour table
/// (`terrain_color_first`, count).
#[derive(Clone, Debug, Default)]
pub struct TerrainTables {
    pub types: Vec<i32>,
    pub type_runs: Vec<Option<(u8, u8)>>,
    pub objects_only: Vec<bool>,
}

/// The terrain's tinting inputs: per terrain its `(first, count)` run in the palette, the
/// 256-entry palette, and the colour noise's seed.
#[derive(Clone, Debug, Default)]
pub struct Shading {
    pub runs: Vec<Option<(u8, u8)>>,
    pub palette: Vec<[u8; 3]>,
    pub seed: u32,
    /// The water terrain's run and the water depth, `−(map scale × water_depth)`.
    pub water: Option<((u8, u8), f32)>,
}

impl World {
    /// Loads a scenario's map and `dbterrain`'s classes and colours from `game/data/db` under
    /// `root`.
    /// The water terrain and the milliseconds between its frames, if the map has one.
    pub fn water_state(&self) -> Option<(u8, u32)> {
        let state = self.water.map(|terrain| (terrain, self.water_period));
        assert!(state.is_none_or(|(t, _)| usize::from(t) < self.colours.len()), "a terrain");
        assert_eq!(state.is_some(), self.water.is_some(), "with the water terrain");
        state
    }

    /// Each terrain's class (`dbterrain`), by terrain index, as the simulation's map reads them.
    pub fn terrain_classes(&self) -> Vec<u8> {
        assert!(!self.terrain_classes.is_empty(), "loaded worlds have terrains");
        assert_eq!(self.terrain_classes.len(), self.colours.len(), "a class per terrain");
        self.terrain_classes.clone()
    }

    pub fn load(root: &std::path::Path, scenario_path: &str) -> Result<World, String> {
        let Terrains {
            classes: terrain_classes,
            colours,
            textures,
            runs,
            water,
            water_depth,
            water_period,
            types,
            type_runs,
            objects_only,
        } = read_terrains(root)?;
        let mut map_chunk = map_chunk(scenario_path)?;
        let dbterrain = std::fs::read(root.join("game/data/db/dbterrain.dat"))
            .map_err(|e| format!("dbterrain: {e}"))?;
        world_builder::tables::mend_terrains(&dbterrain, &mut map_chunk)?;
        let source = scenario::map::Map::parse(&map_chunk).map_err(|e| format!("map: {e:?}"))?;
        let (tiles, vertices, visibility) = counts(source.side_a + source.side_b, 1);
        let seed = source.mesh_seed;
        assert_eq!(terrain_classes.len(), colours.len());
        assert_eq!(runs.len(), colours.len(), "a run or none per terrain");
        assert_eq!(textures.len(), colours.len(), "a texture entry per terrain");
        if colours.is_empty() {
            return Err("dbterrain has no terrains".to_owned());
        }
        assert!(!colours.is_empty(), "a loaded world has terrain colours");
        assert!(!map_chunk.is_empty(), "a map chunk has bytes");
        Ok(World {
            tiles: vec![Tile::default(); tiles as usize],
            heights: vec![0.0; vertices as usize],
            counters: vec![0; visibility as usize],
            map_chunk,
            terrain_classes,
            colours,
            textures,
            shading: Shading {
                water: water_shading(&runs, water, water_depth),
                runs,
                palette: palette(root),
                seed,
            },
            water,
            water_period,
            generated: None,
            ground: TerrainTables { types, type_runs, objects_only },
        })
    }

    /// The scene of a generated map (`crate::skirmish`): its heights and painted terrains, with
    /// `dbterrain`'s classes and colours from `game/data/db` under `root`, the colour noise
    /// seeded by the game's seed.
    pub fn generated(
        root: &std::path::Path,
        skirmish: &crate::skirmish::Skirmish,
    ) -> Result<World, String> {
        let Terrains {
            classes: terrain_classes,
            colours,
            textures,
            runs,
            water,
            water_depth,
            water_period,
            types,
            type_runs,
            objects_only,
        } = read_terrains(root)?;
        let side = skirmish.map_side();
        let (tiles, vertices, visibility) = counts(side, 1);
        if colours.is_empty() {
            return Err("dbterrain has no terrains".to_owned());
        }
        let shading = Shading {
            water: water_shading(&runs, water, water_depth),
            runs,
            palette: palette(root),
            seed: skirmish.settings.seed,
        };
        assert_eq!(vertices as usize, skirmish.map.heights.len(), "a height per vertex");
        assert_eq!(tiles as usize, skirmish.map.terrains.len(), "a terrain per tile");
        assert!(
            water.is_none_or(|w| usize::from(w) < colours.len()),
            "a water terrain that exists"
        );
        assert!(
            skirmish.map.terrains.iter().all(|t| usize::from(*t) < colours.len()),
            "known terrains"
        );
        Ok(World {
            tiles: vec![Tile::default(); tiles as usize],
            heights: vec![0.0; vertices as usize],
            counters: vec![0; visibility as usize],
            map_chunk: Vec::new(),
            terrain_classes,
            colours,
            textures,
            shading,
            water,
            water_period,
            generated: Some((
                skirmish.map.side,
                skirmish.map.heights.clone(),
                skirmish.map.terrains.clone(),
            )),
            ground: TerrainTables { types, type_runs, objects_only },
        })
    }

    /// The map, built in this world's storage.
    /// Paints tile `tile` with terrain `terrain` (the scenario editor): whether it is on the map.
    #[cfg(test)]
    pub fn paint(&mut self, tile: (u32, u32), terrain: u8) -> Result<bool, String> {
        let before = self.map_chunk.len();
        let painted = scenario::map::set_terrain(&mut self.map_chunk, tile, (terrain, 0))
            .map_err(|e| format!("map: {e:?}"))?;
        assert_eq!(self.map_chunk.len(), before, "painting keeps the chunk's size");
        assert!(!self.map_chunk.is_empty(), "a map chunk");
        assert!(usize::from(terrain) < 256, "a terrain index");
        Ok(painted)
    }

    /// Dabs the elevation brush on tile `tile` (the scenario editor; `scenario::elevation`);
    /// the rectangle of tiles it changed, `(left, bottom, right, top)`.
    pub fn elevate(
        &mut self,
        tile: (u32, u32),
        (radius, level): (u32, i32),
        mode: scenario::elevation::Mode,
    ) -> Result<(i64, i64, i64, i64), String> {
        let before = self.map_chunk.len();
        let fractal = view::fractal::Fractal::new(0.0, view::fractal::ROUGHNESS, self.shading.seed);
        let (ground, water) = (&self.ground, self.shading.water);
        // `EEMap::UpdateVertexColor` 0051183b: a dry vertex takes its terrain's type's colour
        // set at the entry the noise picks (`SetColorSet`), a wet one the water's set by depth
        // (`SetWaterColorSet`).
        let mut shade = |s: scenario::elevation::Shade| -> Option<u8> {
            if s.height < 0.0 {
                let (run, depth) = water.filter(|w| w.1 < 0.0)?;
                return u8::try_from(view::scene::water_entry(s.height, run, depth)).ok();
            }
            let kind = ground.types.get(usize::from(s.terrain?)).copied()?;
            let (first, count) = ground.type_runs.get(usize::try_from(kind).ok()?).copied()??;
            let f = f64::from(fractal.at(s.x, s.y));
            let chosen = random_map::random::round_ties_even((f64::from(count) - 1.0) * f);
            first.checked_add(u8::try_from(chosen.clamp(0, i32::from(count) - 1)).ok()?)
        };
        let changed = scenario::elevation::paint_shaded(
            &mut self.map_chunk,
            (tile.0, tile.1, radius),
            level,
            mode,
            &mut shade,
        )
        .map_err(|e| format!("map: {e:?}"))?;
        assert_eq!(self.map_chunk.len(), before, "a dab keeps the chunk's size");
        assert!(!self.map_chunk.is_empty(), "a map chunk");
        assert!(radius <= 64, "a small brush");
        Ok(changed)
    }

    /// Puts `chunk` in place of the map chunk (the scenario editor's undo, or a new map), its
    /// storage sized for the new map's side and the colour noise seeded by its mesh seed.
    pub fn replace_map_chunk(&mut self, chunk: Vec<u8>) -> Result<(), String> {
        let source = scenario::map::Map::parse(&chunk).map_err(|e| format!("map: {e:?}"))?;
        let (tiles, vertices, visibility) = counts(source.side_a + source.side_b, 1);
        self.shading.seed = source.mesh_seed;
        self.tiles = vec![Tile::default(); tiles as usize];
        self.heights = vec![0.0; vertices as usize];
        self.counters = vec![0; visibility as usize];
        self.map_chunk = chunk;
        assert!(self.generated.is_none(), "a scenario's map, not a generated one");
        assert_eq!(self.heights.len(), vertices as usize, "a height per vertex");
        Ok(())
    }

    /// The map chunk, unpacked, for the scenario editor's colour pass (`scenario::mesh`).
    pub fn map_chunk_mut(&mut self) -> &mut [u8] {
        assert!(!self.map_chunk.is_empty(), "a map chunk");
        assert!(self.generated.is_none(), "a scenario's map");
        &mut self.map_chunk
    }

    /// The map chunk as edited, unpacked.
    pub fn map_chunk(&self) -> &[u8] {
        assert!(!self.map_chunk.is_empty(), "a map chunk");
        assert!(self.map_chunk.len() < 1 << 28, "a file's size");
        &self.map_chunk
    }

    pub fn map(&mut self) -> Result<Map<'_>, String> {
        if let Some((side, heights, terrains)) = &self.generated {
            let storage = Storage {
                tiles: &mut self.tiles,
                heights: &mut self.heights,
                visibility: &mut self.counters,
            };
            return generated_map((*side, heights, terrains), &self.terrain_classes, 1, storage);
        }
        let source =
            scenario::map::Map::parse(&self.map_chunk).map_err(|e| format!("map: {e:?}"))?;
        let side = source.side_a + source.side_b;
        assert_eq!(self.heights.len(), ((side + 1) * (side + 1)) as usize, "a height per vertex");
        let storage = Storage {
            tiles: &mut self.tiles,
            heights: &mut self.heights,
            visibility: &mut self.counters,
        };
        let map = Map::load(&source, &self.terrain_classes, 1, storage)
            .map_err(|e| format!("map: {e:?}"))?;
        assert!(map.side() > 0);
        Ok(map)
    }

    /// Runs `edit` on the scenario's map (the scenario editor's cliffs and brushes) with its
    /// tiles' classes `classes` as the game holds them while it runs (the file keeps none, so
    /// an empty `classes` takes each terrain's), then writes every tile's terrain the edit
    /// changed back into the map chunk, keeping its water byte (`scenario::mesh`), and the
    /// classes back into `classes`, a tile's class at `y × side + x`.
    pub fn edit_map<T>(
        &mut self,
        classes: &mut Vec<u8>,
        edit: impl FnOnce(&mut Map<'_>) -> T,
    ) -> Result<T, String> {
        if self.generated.is_some() {
            return Err("a generated map is not edited".to_owned());
        }
        let (result, terrains, side) = {
            let mut map = self.map()?;
            let side = map.side();
            if classes.len() == map.tiles().len() {
                for (at, class) in classes.iter().enumerate() {
                    let at = u32::try_from(at).expect("a bounded map");
                    map.set_class(at % side, at / side, *class);
                }
            }
            let result = edit(&mut map);
            *classes = map.tiles().iter().map(|t| t.class).collect();
            let terrains: Vec<u8> = map.tiles().iter().map(|t| t.terrain).collect();
            (result, terrains, side)
        };
        let mut mesh =
            scenario::mesh::Mesh::open(&mut self.map_chunk).map_err(|e| format!("map: {e:?}"))?;
        for (at, terrain) in terrains.iter().enumerate() {
            let at = u32::try_from(at).expect("a bounded map");
            let (x, y) = (at % side, at / side);
            if mesh.terrain(x, y).is_some_and(|t| t != *terrain) {
                assert!(mesh.set_terrain(x, y, *terrain), "a tile of the map");
            }
        }
        assert_eq!(classes.len(), terrains.len(), "a class per tile");
        assert_eq!(terrains.len(), (side * side) as usize, "the map's grid");
        Ok(result)
    }
}

/// A generated map (`crate::skirmish`) in `storage` for `players` slots: the generator's
/// `side` makes a map twice as wide, each vertex at its height and each tile its painted
/// terrain with that terrain's class.
pub fn generated_map<'a>(
    (side, heights, terrains): (u32, &[f32], &[u8]),
    classes: &[u8],
    players: u32,
    storage: Storage<'a>,
) -> Result<Map<'a>, String> {
    let (grid, row) = (side * 2, side * 2 + 1);
    assert_eq!(heights.len(), (row * row) as usize, "a height per vertex");
    assert_eq!(terrains.len(), (grid * grid) as usize, "a terrain per tile");
    assert!(heights.iter().all(|h| h.is_finite()), "heights are numbers");
    let map = Map::generated(
        side,
        side,
        players,
        &mut |x, y| heights[(y * row + x) as usize],
        &mut |x, y| {
            let terrain = terrains.get((y * grid + x) as usize).copied().unwrap_or(0);
            (terrain, classes.get(usize::from(terrain)).copied().unwrap_or(0))
        },
        storage,
    )
    .map_err(|e| format!("map: {e:?}"))?;
    assert_eq!(map.side(), grid, "square maps on the doubled grid");
    assert!(classes.iter().all(|c| usize::from(*c) < 256), "classes by terrain");
    Ok(map)
}

/// Every terrain in `dbterrain`, by index: its class, minimap colour, texture path and grid,
/// type's palette run, and which is water with its depth.
struct Terrains {
    classes: Vec<u8>,
    colours: Vec<[u8; 3]>,
    textures: Vec<(String, u32, u32, u32)>,
    runs: Vec<Option<(u8, u8)>>,
    water: Option<u8>,
    water_depth: i32,
    water_period: u32,
    /// The terrain types (`dbterraintype`): per terrain its type, and per type its palette run.
    types: Vec<i32>,
    type_runs: Vec<Option<(u8, u8)>>,
    /// Per terrain: whether the terrain brush only places its objects (`objects_only`).
    objects_only: Vec<bool>,
}

/// Reads `dbterrain` and the terrain types' palette runs under `root`.
fn read_terrains(root: &std::path::Path) -> Result<Terrains, String> {
    let dbterrain = std::fs::read(root.join("game/data/db/dbterrain.dat"))
        .map_err(|e| format!("dbterrain: {e}"))?;
    let (mut terrain_classes, mut colours, mut textures) = (Vec::new(), Vec::new(), Vec::new());
    let type_runs = type_runs(root)?;
    let (mut types, mut objects_only) = (Vec::new(), Vec::new());
    let (mut runs, mut water, mut water_depth) = (Vec::new(), None, 0);
    // The engine's period until `SetGlobalWaterState` gives the water terrain's.
    let mut water_period = ENGINE_WATER_PERIOD;
    let mut path = String::new();
    db::variable::frame("dbterrain.dat", &dbterrain, &mut |piece| {
        if piece.kind == "terrain_texture_path" {
            path = String::from_utf8_lossy(piece.record.bytes)
                .split('\0')
                .next()
                .unwrap_or("")
                .to_owned();
            return;
        }
        if piece.kind != "terrain" {
            return;
        }
        let Some(row) = db::generated::dbterrain_terrain::Row::new(piece.record) else {
            return;
        };
        let used = row.slot() != -1;
        let grid = |v: i32| u32::try_from(v.clamp(0, 8)).expect("clamped");
        textures.push((
            if used { std::mem::take(&mut path) } else { String::new() },
            grid(row.texture_columns()),
            grid(row.texture_rows()),
            // `GETextureSet` +0x18: a texture spans this many tiles (0 would divide by zero
            // in the engine; every used record has 1).
            u32::try_from(row.tiles_per_texture().clamp(1, 64)).expect("clamped"),
        ));
        terrain_classes.push(if used { u8::try_from(row.tile_class()).unwrap_or(0) } else { 0 });
        let byte = |value: i32| u8::try_from(value.clamp(0, 255)).expect("clamped");
        colours.push([byte(row.color_red()), byte(row.color_green()), byte(row.color_blue())]);
        // This terrain's index: its colour was pushed just above. `FUN_0051371f` keeps the
        // last used terrain with the byte set (only Ocean Water has it).
        if row.water() && used {
            water = u8::try_from(colours.len() - 1).ok();
            water_depth = row.water_depth();
            water_period = u32::try_from(row.water_frame_milliseconds()).unwrap_or(0);
        }
        assert!(water.is_none_or(|w| usize::from(w) < colours.len()), "a terrain that exists");
        runs.push(
            usize::try_from(row.terrain_type())
                .ok()
                .and_then(|t| type_runs.get(t).copied().flatten()),
        );
        types.push(row.terrain_type());
        objects_only.push(row.objects_only());
    })
    .map_err(|e| format!("dbterrain: {e:?}"))?;
    assert_eq!(terrain_classes.len(), colours.len(), "a class per terrain");
    assert_eq!(runs.len(), colours.len(), "a run or none per terrain");
    assert_eq!(textures.len(), colours.len(), "a texture entry per terrain");
    assert_eq!(types.len(), colours.len(), "a type per terrain");
    Ok(Terrains {
        classes: terrain_classes,
        colours,
        textures,
        runs,
        water,
        water_depth,
        water_period,
        types,
        type_runs,
        objects_only,
    })
}

/// The water's frame period before `SetGlobalWaterState` sets the water terrain's
/// (`GETerrainMesh` constructor, `+0x17c6c8` = 0x50), and the retail Ocean Water's.
const ENGINE_WATER_PERIOD: u32 = 80;

/// The water's colour run and depth: the water terrain's run, and `−(map scale × water_depth)`
/// as the game passes it to `SetGlobalWaterState` (the map scale is 1/√6, `notes/world.md`).
fn water_shading(
    runs: &[Option<(u8, u8)>],
    water: Option<u8>,
    water_depth: i32,
) -> Option<((u8, u8), f32)> {
    let run = runs.get(usize::from(water?)).copied().flatten()?;
    #[allow(clippy::cast_precision_loss, reason = "a small depth")]
    let depth = -(random_map::heights::HEIGHT_SCALE * water_depth as f32);
    assert!(depth.is_finite(), "a depth from a small integer");
    assert!(run.1 > 0, "a run has colours");
    (depth < 0.0).then_some((run, depth))
}

/// The scenario file's map chunk, unpacked.
fn map_chunk(scenario_path: &str) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(scenario_path).map_err(|e| format!("{scenario_path}: {e}"))?;
    let parsed = scenario::Scenario::parse(&bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let chunk = parsed
        .chunks()
        .flatten()
        .find(|c| c.kind == scenario::ChunkKind::Map)
        .ok_or("no map chunk")?;
    assert!(chunk.kind == scenario::ChunkKind::Map, "the chunk found is the map's");
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).map_err(|e| format!("map: {e:?}"))?;
    assert_eq!(body.len(), chunk.unpacked_bytes() as usize, "unpacked to its stated size");
    Ok(body)
}

/// Each terrain type's run of palette entries, `(first, count)`, from `dbterraintype`.
pub(crate) fn type_runs(root: &std::path::Path) -> Result<Vec<Option<(u8, u8)>>, String> {
    use db::generated::dbterraintype::{RECORD_BYTES, Row};
    let bytes = std::fs::read(root.join("game/data/db/dbterraintype.dat"))
        .map_err(|e| format!("dbterraintype: {e}"))?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let runs: Vec<Option<(u8, u8)>> = (0..table.count())
        .map(|p| {
            let row = table.record(p).and_then(Row::new)?;
            let (first, last) = (row.terrain_color_first(), row.terrain_color_last());
            let count = last.checked_sub(first)?.checked_add(1)?;
            Some((u8::try_from(first).ok()?, u8::try_from(count).ok()?)).filter(|(_, n)| *n > 0)
        })
        .collect();
    assert_eq!(runs.len(), table.count() as usize, "a run or none per type");
    assert!(runs.iter().flatten().all(|(_, count)| *count > 0), "runs have colours");
    Ok(runs)
}

/// The terrain palette (`textures/colorpalette.tga`): entry `i` is the pixel at column `i mod
/// 16`, row `i / 16`. Empty when the file is missing, which leaves the terrain untinted.
pub(crate) fn palette(root: &std::path::Path) -> Vec<[u8; 3]> {
    let Ok(bytes) = std::fs::read(root.join("game/data/textures/colorpalette.tga")) else {
        return Vec::new();
    };
    let Ok(image) = texture::parse_tga(&bytes) else { return Vec::new() };
    let entries: Vec<[u8; 3]> = (0..image.width * image.height)
        .map(|i| {
            let [r, g, b, _] = image.rgba(i % image.width, i / image.width);
            [r, g, b]
        })
        .collect();
    assert!(entries.len() <= 1 << 16, "a small palette");
    assert_eq!(entries.len(), (image.width * image.height) as usize, "a whole image");
    entries
}

/// The terrain's tint per grid point (`notes/rendering.md` 8.2.1), for `map`.
pub fn tints(map: &Map<'_>, shading: &Shading) -> Vec<[u8; 3]> {
    let row = map.side() + 1;
    let mut tints = vec![[255u8; 3]; (row * row) as usize];
    if shading.palette.is_empty() {
        return tints;
    }
    assert!(map.side() > 0, "a map with tiles");
    let fractal = view::fractal::Fractal::new(0.0, view::fractal::ROUGHNESS, shading.seed);
    let inputs = view::scene::Shading {
        runs: &shading.runs,
        palette: &shading.palette,
        water: shading.water,
    };
    view::scene::point_tints(map, &fractal, inputs, &mut tints);
    assert_eq!(tints.len(), (row * row) as usize);
    tints
}

/// An image's texels as `0xAARRGGBB`, row by row.
fn pixels_of(image: &texture::Image<'_>) -> (u32, u32, Vec<u32>) {
    let texels: Vec<u32> = (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .map(|(x, y)| u32::from_be_bytes(image.rgba(x, y)).rotate_right(8))
        .collect();
    assert_eq!(texels.len(), (image.width * image.height) as usize, "a whole picture");
    assert!(image.width > 0 || texels.is_empty(), "an empty picture has no texels");
    assert!(image.height > 0 || texels.is_empty(), "nor one with no rows");
    (image.width, image.height, texels)
}

/// The terrain textures, loaded from `game/data/textures`: per terrain, its grid and the range of
/// its pieces in `pieces`.
pub struct Textures {
    pieces: Vec<(u32, u32, Vec<u32>)>,
    /// Each piece's smaller mip levels, largest first.
    levels: Vec<Vec<(u32, u32, Vec<u32>)>>,
    sets: Vec<Option<(u32, u32, u32, usize)>>,
}

impl Textures {
    /// Drops the `count` largest mip levels of every piece: each piece becomes its next
    /// smaller level (the texture manager's "MIP levels to drop", `Terrain MIP Levels to Drop`
    /// `DAT_00919430`, `LoadTerrainTexture_004d586f`). A piece with no smaller level keeps its
    /// picture.
    pub fn drop_mip_levels(&mut self, count: u32) {
        assert_eq!(self.pieces.len(), self.levels.len(), "levels for every piece");
        for _ in 0..count.min(11) {
            for (piece, levels) in self.pieces.iter_mut().zip(&mut self.levels) {
                if !levels.is_empty() {
                    *piece = levels.remove(0);
                }
            }
        }
        assert_eq!(self.pieces.len(), self.levels.len(), "still a level list a piece");
    }

    /// Loads every terrain's pieces: `<base>_<n>.sst`, n from 1 to columns × rows, frame 0 at
    /// full size. A terrain whose files are missing has no set and draws in its colour.
    pub fn load(root: &std::path::Path, world: &World) -> Textures {
        let (mut pieces, mut sets, mut levels) = (Vec::new(), Vec::new(), Vec::new());
        for (path, columns, rows, tiles) in &world.textures {
            let base = path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
            let first = pieces.len();
            let loaded = !base.is_empty()
                && *columns > 0
                && *rows > 0
                && (1..=columns * rows).all(|n| {
                    let file = root.join(format!("game/data/textures/{base}_{n}.sst"));
                    let Ok(bytes) = std::fs::read(file) else { return false };
                    let Ok(sst) = texture::Sst::parse(&bytes) else { return false };
                    pieces.push(pixels_of(&sst.image(0, 0)));
                    levels.push(
                        (1..sst.levels.min(12)).map(|l| pixels_of(&sst.image(0, l))).collect(),
                    );
                    true
                });
            if !loaded {
                pieces.truncate(first);
                levels.truncate(first);
            }
            sets.push(loaded.then_some((*columns, *rows, *tiles, first)));
        }
        assert_eq!(sets.len(), world.textures.len());
        assert!(
            pieces.iter().all(|(w, h, texels)| texels.len() == (*w * *h) as usize),
            "whole pictures"
        );
        assert_eq!(levels.len(), pieces.len(), "levels for each piece");
        Textures { pieces, levels, sets }
    }

    /// Each piece's smaller mip levels as the renderer takes them, for [`Textures::textures`].
    pub fn level_textures(&self) -> Vec<Vec<render::raster::Texture<'_>>> {
        let made: Vec<Vec<render::raster::Texture<'_>>> = self
            .levels
            .iter()
            .map(|levels| {
                levels
                    .iter()
                    .map(|(width, height, texels)| render::raster::Texture {
                        width: *width,
                        height: *height,
                        texels,
                        levels: &[],
                    })
                    .collect()
            })
            .collect();
        assert_eq!(made.len(), self.pieces.len(), "levels for each piece");
        assert!(made.iter().flatten().all(|t| t.width > 0 && t.height > 0), "levels with texels");
        assert!(made.iter().all(|l| l.len() < 12), "the levels loaded, at most eleven");
        made
    }

    /// The textures as the renderer takes them, each with its levels from `levels`.
    pub fn textures<'a>(
        &'a self,
        levels: &'a [Vec<render::raster::Texture<'a>>],
    ) -> Vec<render::raster::Texture<'a>> {
        let textures: Vec<_> = self
            .pieces
            .iter()
            .enumerate()
            .map(|(n, (width, height, texels))| render::raster::Texture {
                width: *width,
                height: *height,
                texels,
                levels: levels.get(n).map_or(&[], Vec::as_slice),
            })
            .collect();
        assert_eq!(textures.len(), self.pieces.len());
        assert!(textures.iter().all(|t| t.width > 0 && t.height > 0));
        assert!(
            textures.iter().all(|t| t.levels.iter().all(|l| l.width <= t.width)),
            "levels shrink"
        );
        textures
    }

    /// Each terrain's set, borrowing `textures`.
    pub fn sets<'a>(
        &self,
        textures: &'a [render::raster::Texture<'a>],
    ) -> Vec<Option<TextureSet<'a>>> {
        let sets: Vec<_> = self
            .sets
            .iter()
            .map(|set| {
                set.map(|(columns, rows, tiles, first)| TextureSet {
                    columns,
                    rows,
                    tiles,
                    pieces: &textures[first..first + (columns * rows) as usize],
                })
            })
            .collect();
        assert_eq!(sets.len(), self.sets.len());
        assert!(sets.iter().flatten().all(|s| s.pieces.len() == (s.columns * s.rows) as usize));
        sets
    }
}

/// The trees' sway clock after `elapsed` (`DAT_009128e8`): the original adds 2 whenever
/// a frame finds more than 33 ms since its last step (`BuildObjectRenderQueues_00503b83`), so
/// at most every 34 ms; the port steps it on the clock every 34 ms **[port: not tied to the
/// frames drawn]**.
pub fn sway_clock(elapsed: std::time::Duration) -> u32 {
    let steps = u32::try_from(elapsed.as_millis() / 34).unwrap_or(u32::MAX / 2);
    let clock = steps.wrapping_mul(2);
    assert!(clock % 2 == 0, "steps of 2");
    clock
}

/// The most strips a frame is drawn in, each on its own thread.
const STRIPS_MAX: usize = crate::bands::BANDS_MAX;

/// The scratch one strip's drawing needs.
struct Scratch {
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
    entries: Vec<(u32, u32, u32)>,
    model_indices: Vec<u16>,
    /// The command list's vertex and index pools (`render::command`).
    pool_vertices: Vec<Vertex>,
    pool_indices: Vec<u16>,
    /// A frame's ground shadows (`crate::shadows::shadows_of`) and morale gauges
    /// ([`gauges_of`]).
    shadows: Vec<view::shadow::Shadow>,
    gauges: Vec<view::markers::Gauge>,
    /// The pixels of the area effect's outline (`view::area_lines`), and the list's pool of
    /// 2D points they are recorded into.
    line_points: Vec<Point2>,
    pool_points: Vec<Point2>,
}

/// The most pixels a frame's area effect outline draws (`view::area_lines`).
const LINE_POINTS_MAX: usize = 1 << 15;

/// The command list's pools: room for the largest draw (a model's 32K vertices and their
/// triangles), and enough that a frame flushes only a few times.
const POOL_VERTICES: usize = QUAD_VERTICES_MAX;
const POOL_INDICES: usize = 3 << 15;
/// Commands a list holds before it flushes. The commands are made afresh each frame, since
/// they borrow the frame's textures.
const POOL_COMMANDS: usize = 512;
/// The software backend draws a strip's list each time it holds this many vertices, so that a
/// draw's vertices are still in the cache when they are rasterized (`List::flush_above`).
const SOFTWARE_FLUSH_VERTICES: u32 = 1;
const _: () = assert!(POOL_VERTICES >= view::model::MODEL_VERTICES_MAX, "a model fits");
const _: () = assert!(POOL_INDICES >= view::model::MODEL_INDICES_MAX, "its triangles fit");
const _: () = assert!(POOL_VERTICES >= QUAD_VERTICES_MAX, "a terrain chunk fits");

impl Scratch {
    fn new() -> Scratch {
        let scratch = Scratch {
            vertices: vec![Vertex::default(); QUAD_VERTICES_MAX.max(VERTICES_MAX)],
            indices: vec![0; QUAD_INDICES_MAX.max(INDICES_MAX)],
            entries: vec![(0, 0, 0); PASS_ENTRIES_MAX],
            model_indices: vec![0; view::model::MODEL_INDICES_MAX],
            pool_vertices: vec![Vertex::default(); POOL_VERTICES],
            pool_indices: vec![0; POOL_INDICES],
            shadows: Vec::new(),
            gauges: Vec::new(),
            line_points: vec![Point2 { x: 0.0, y: 0.0, z: 0.0, colour: 0 }; LINE_POINTS_MAX],
            pool_points: vec![Point2 { x: 0.0, y: 0.0, z: 0.0, colour: 0 }; LINE_POINTS_MAX],
        };
        assert!(scratch.vertices.len() >= VERTICES_MAX, "room for the terrain");
        assert!(scratch.indices.len() >= QUAD_INDICES_MAX, "room for the water");
        assert!(scratch.entries.len() >= PASS_ENTRIES_MAX, "room for every pass");
        scratch
    }
}

/// A frame's commands, made afresh: they borrow the frame's textures.
fn fresh_commands<'t>() -> Vec<Command<'t>> {
    let commands = vec![Command::Clear { colour: 0, depth: 1.0 }; POOL_COMMANDS];
    assert!(commands.iter().all(|c| matches!(c, Command::Clear { .. })), "blank commands");
    assert_eq!(commands.len(), POOL_COMMANDS, "a list's room");
    assert!(commands.capacity() >= POOL_COMMANDS);
    commands
}

/// The textured terrain and the open water as retained meshes for a GPU backend
/// (`render::command::Mesh`): the map cut into blocks of `view::scene::MESH_TILES` tiles a side,
/// each built once (`view::scene::terrain_mesh`, `view::water::water_mesh`) and drawn every
/// frame as it is, the waves and the fog of war applied by the backend
/// (`render::command::Ground`). Built again only when what it was built from changes.
#[derive(Default)]
struct Ground {
    /// What it was built from: the map's side, the tints' address and length, the water
    /// terrain and the bits of the time of day it is lit at; and the version its meshes carry.
    built_for: (u32, usize, usize, Option<u8>, u32),
    version: u32,
    terrain: Vec<Block>,
    water: Vec<Block>,
    /// The water's frames, if it has any.
    water_frames: u32,
    /// The fog of war's light as a map of texels (`Ground::light`) and the version of them.
    light: Vec<u32>,
    light_version: u32,
}

/// One block of the ground: its tiles `(x0, y0, x1, y1)`, its mesh and its runs.
struct Block {
    tiles: (u32, u32, u32, u32),
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
    runs: Vec<view::scene::TerrainRun>,
}

/// Retained meshes' ids: the terrain's blocks from here up, then the water's.
const TERRAIN_MESH_IDS: u32 = 0x1000_0000;
const WATER_MESH_IDS: u32 = 0x2000_0000;

/// A frame's ground draws, `(order, block, run)`, kept so that a frame allocates none.
type Draws = Vec<(u32, u32, u32)>;

impl Ground {
    /// Builds the blocks again if the map, the tints, the water or the terrain's step of the
    /// day (`view::day::terrain_time`, which the light is baked at) differ from what they were
    /// built from.
    fn refresh(
        &mut self,
        map: &Map<'_>,
        (colours, tints, time): (&[[u8; 3]], &[[u8; 3]], f32),
        (sets, water): (&[Option<TextureSet<'_>>], Option<u8>),
        scratch: &mut Scratch,
    ) {
        let lit = view::day::terrain_time(time);
        let wanted = (map.side(), tints.as_ptr() as usize, tints.len(), water, lit.to_bits());
        if wanted == self.built_for && !self.terrain.is_empty() {
            return;
        }
        let set = water.and_then(|w| sets.get(usize::from(w)).copied().flatten());
        let frames = set.map_or(0, |s| s.pieces.len().min(view::water::FRAMES_MAX));
        self.water_frames = u32::try_from(frames).expect("a few frames");
        let table = view::water::offsets(self.water_frames.max(1));
        let (side, step) = (map.side(), view::scene::MESH_TILES);
        self.terrain.clear();
        assert!(side > 0 && step > 0, "a map with tiles, cut into blocks");
        assert!(water.is_some() || self.water_frames == 0, "frames only for a water terrain");
        self.water.clear();
        let Scratch { vertices, indices, entries, .. } = scratch;
        let mut runs = vec![view::scene::TerrainRun::default(); view::scene::MESH_RUNS_MAX];
        for y0 in (0..side).step_by(step as usize) {
            for x0 in (0..side).step_by(step as usize) {
                let tiles = (x0, y0, (x0 + step).min(side), (y0 + step).min(side));
                let scratch =
                    (&mut vertices[..], &mut indices[..], &mut entries[..], &mut runs[..]);
                let look = (colours, tints, lit);
                let made = view::scene::terrain_mesh(map, look, sets, tiles, scratch);
                self.terrain.push(Block::of(tiles, (vertices, indices, &runs), made));
                if self.water_frames > 0 {
                    let scratch =
                        (&mut vertices[..], &mut indices[..], &mut entries[..], &mut runs[..]);
                    let look = (self.water_frames, &table);
                    let made = view::water::water_mesh(map, look, tiles, scratch);
                    self.water.push(Block::of(tiles, (vertices, indices, &runs), made));
                }
            }
        }
        (self.built_for, self.version) = (wanted, self.version.wrapping_add(1));
        let blocks = u64::from(side.div_ceil(step)).pow(2);
        assert!(self.terrain.len() as u64 == blocks, "every block");
        assert!(self.water.is_empty() || self.water.len() as u64 == blocks, "every block");
        assert!(self.terrain.iter().all(|b| b.tiles.2 <= side && b.tiles.3 <= side), "on the map");
        assert!(self.water_frames as usize <= view::water::FRAMES_MAX, "a bounded set");
    }

    /// Keeps the light map in step with `fog` (a brightness a grid point, or empty for none),
    /// its version moving on only when a point's brightness changed.
    fn refresh_light(&mut self, fog: &[u8]) {
        let before = self.light_version;
        let changed = self.light.len() != fog.len()
            || self
                .light
                .iter()
                .zip(fog)
                .any(|(texel, bright)| *texel & 0xff != u32::from(*bright));
        if changed {
            self.light.clear();
            self.light.extend(fog.iter().map(|b| 0xff00_0000 | (u32::from(*b) * 0x0001_0101)));
            self.light_version = self.light_version.wrapping_add(1);
        }
        assert_eq!(self.light.len(), fog.len(), "a texel a grid point");
        assert!(self.light.iter().all(|t| t >> 24 == 0xff), "opaque texels");
        assert_eq!(self.light_version != before, changed, "a new version exactly when it changed");
    }

    /// The ground treatment with `wave`, and the fog of war's light if it covers the map.
    fn treatment(&self, map: &Map<'_>, wave: [f32; 3]) -> render::command::Ground<'_> {
        let side = map.side() + 1;
        assert!(side >= 2, "a map with a tile");
        let covers = !self.light.is_empty() && self.light.len() == (side * side) as usize;
        let light = covers.then_some(render::raster::Texture {
            width: side,
            height: side,
            texels: &self.light,
            levels: &[],
        });
        assert!(light.is_none_or(|l| l.texels.len() == (l.width * l.height) as usize));
        assert!(wave.iter().all(|w| !w.is_nan()), "a wave");
        render::command::Ground { wave, light, light_version: self.light_version }
    }

    /// Records the terrain's blocks within the camera's window: each pass across every block
    /// in the order `terrain_textured` draws them (the passes' keys ascending), with the
    /// shore's wave at `wave`. Returns the triangles recorded.
    fn record_terrain<'t>(
        &'t self,
        map: &Map<'_>,
        (sets, camera, wave): (&[Option<TextureSet<'t>>], &Camera, f32),
        (draws, list): (&mut Draws, &mut List<'_, '_, 't>),
    ) -> u32 {
        let shore = [view::water::reduced_phase(wave), view::water::SHORE_AMPLITUDE, -0.5];
        let ground = self.treatment(map, shore);
        let fog = camera.fog();
        let look = |key: u32| view::scene::pass_look(key, sets, fog);
        let blocks = (&self.terrain[..], TERRAIN_MESH_IDS, self.version);
        let recorded =
            record_blocks(blocks, (map, camera, ground), (&|key| key, &look), (draws, list));
        assert!(recorded % 2 == 0, "two triangles a quad");
        assert!(ground.wave[2] < 0.0, "the shore's line is under the waterline");
        assert!(draws.windows(2).all(|w| w[0] <= w[1]), "in the passes' order");
        recorded
    }

    /// Records the open water's blocks within the camera's window: each frame's tiles across
    /// every block, frames ascending as `view::water::draw_water` draws them, at animation phase
    /// `phase` and wave `wave`. Returns the triangles recorded.
    fn record_water<'t>(
        &'t self,
        map: &Map<'_>,
        (frames, camera, (phase, wave)): (&[render::raster::Texture<'t>], &Camera, (u32, f32)),
        (draws, list): (&mut Draws, &mut List<'_, '_, 't>),
    ) -> u32 {
        let count = self.water_frames;
        if count == 0 || frames.len() < count as usize {
            return 0;
        }
        let ground = self.treatment(map, view::water::water_wave(wave));
        assert!(ground.wave[1] < 0.0, "the water rises and falls");
        assert!(self.water.len() == self.terrain.len(), "a water block a terrain block");
        let state = view::water::water_state(camera);
        // A run keyed by offset `o` shows frame `(phase + o) mod count` this frame.
        let frame_of = |offset: u32| (phase % count + offset) % count;
        let look = |offset: u32| (state, Some(frames[frame_of(offset) as usize]));
        let blocks = (&self.water[..], WATER_MESH_IDS, self.version);
        let recorded =
            record_blocks(blocks, (map, camera, ground), (&frame_of, &look), (draws, list));
        assert!(draws.iter().all(|d| d.0 < count), "frames the set has");
        assert!(recorded % 2 == 0, "two triangles a quad");
        assert!(draws.windows(2).all(|w| w[0] <= w[1]), "frames ascending");
        recorded
    }
}

impl Block {
    /// A block of `tiles` from what a mesh builder `made` (vertices, runs) in the scratch.
    fn of(
        tiles: (u32, u32, u32, u32),
        (vertices, indices, runs): (&[Vertex], &[u16], &[view::scene::TerrainRun]),
        (made, run_count): (usize, usize),
    ) -> Block {
        assert!(made % 4 == 0, "whole quads");
        assert!(tiles.0 < tiles.2 && tiles.1 < tiles.3, "a block of some tiles");
        let block = Block {
            tiles,
            vertices: vertices[..made].to_vec(),
            indices: indices[..made / 4 * 6].to_vec(),
            runs: runs[..run_count].to_vec(),
        };
        assert!(block.indices.len() == block.vertices.len() / 4 * 6, "two triangles a quad");
        assert!(block.runs.iter().all(|r| (r.first + r.count) as usize <= block.indices.len()));
        block
    }
}

/// How retained blocks' runs are ordered (a run's key to its place in the frame) and drawn (a
/// run's key to its state and texture).
type Looks<'f, 't> = (
    &'f dyn Fn(u32) -> u32,
    &'f dyn Fn(u32) -> (render::raster::State, Option<render::raster::Texture<'t>>),
);

/// Records the runs of `blocks` (with their mesh ids from `ids`, at `version`) that lie within
/// the camera's window, ordered by `order` of their keys and then by block, each drawn as
/// `look` says with the ground treatment `ground`. Returns the triangles recorded.
fn record_blocks<'t>(
    (blocks, ids, version): (&'t [Block], u32, u32),
    (map, camera, ground): (&Map<'_>, &Camera, render::command::Ground<'t>),
    (order, look): Looks<'_, 't>,
    (draws, list): (&mut Draws, &mut List<'_, '_, 't>),
) -> u32 {
    let (x0, y0, x1, y1) = view::scene::window(map, camera);
    draws.clear();
    for (index, block) in (0u32..).zip(blocks) {
        let (bx0, by0, bx1, by1) = block.tiles;
        if bx1 <= x0 || by1 <= y0 || bx0 + 1 >= x1 || by0 + 1 >= y1 {
            continue;
        }
        draws.extend((0u32..).zip(&block.runs).map(|(run, r)| (order(r.key), index, run)));
    }
    draws.sort_unstable();
    let viewport = list.viewport();
    assert!(draws.iter().all(|d| (d.1 as usize) < blocks.len()), "draws of the blocks given");
    assert!(x0 <= x1 && y0 <= y1, "the window is not inverted");
    let transform = camera.transform(viewport.width, viewport.height);
    let mut triangles = 0u32;
    for &(_, block, run) in draws.iter() {
        let found = &blocks[block as usize];
        let run = found.runs[run as usize];
        assert!(run.count > 0 && run.count % 6 == 0, "whole quads");
        assert!((run.first + run.count) as usize <= found.indices.len(), "a run of the block");
        let (state, texture) = look(run.key);
        let mesh = render::command::Mesh {
            id: ids + block,
            version,
            vertices: &found.vertices,
            indices: &found.indices,
        };
        let span = render::command::Span { first: run.first, count: run.count };
        let drawn =
            list.draw_mesh((&state, &transform, texture.as_ref()), mesh, span, Some(ground));
        triangles += run.count / 3 * u32::from(drawn);
    }
    assert!(draws.len() <= blocks.len() * view::scene::MESH_RUNS_MAX, "a draw a run");
    assert!(triangles as usize <= draws.len() * view::scene::MESH_INDICES_MAX / 3);
    triangles
}

/// The least time between two steps of the waves under a camera at rest (00503a7f), seconds.
const WAVE_STEP: f32 = 0.1;

/// The time the waves stand at this frame: now's (`seconds`) when the camera has changed since
/// they last moved or [`WAVE_STEP`] has passed, else where they were
/// (`UpdateVisibleTerrainForFrame_00503a7f`, which hands the mesh the time since its last step;
/// `DAT_009128cb` is clear once the camera moves). `waves` keeps the camera and the time.
fn waves_at(waves: &mut Option<(Camera, f32)>, camera: &Camera, seconds: f32) -> f32 {
    assert!(seconds >= 0.0, "time runs forward");
    let resting =
        |(last, at): &(Camera, f32)| last == camera && (0.0..WAVE_STEP).contains(&(seconds - at));
    let (_, at) = *waves.insert(waves.filter(resting).unwrap_or((*camera, seconds)));
    assert!(at <= seconds, "never ahead of the clock");
    at
}

/// What every strip reads: the water and the fog of war.
#[derive(Clone, Copy)]
struct Shared<'a> {
    water: Option<u8>,
    water_phase: u32,
    water_seconds: f32,
    /// The trees' sway clock (`view::model::sway`).
    sway_clock: u32,
    /// The clouds' scroll (`view::clouds`).
    cloud_scroll: f32,
    /// The area effect outline's marching phase (`view::area_lines::phase`).
    area_phase: f32,
    fog: &'a [u8],
}

/// The scratch one frame of terrain needs. The frame is drawn as horizontal strips, one per
/// core up to eight, each on its own thread into its own rows of the colour and depth buffers
/// (`render::raster::Target::band`): every pixel comes out as it would drawn whole.
pub struct Frame {
    pub depth: Vec<f32>,
    strips: Vec<Scratch>,
    /// The rows each strip draws, balanced by the times the last frame's took.
    bands: crate::bands::Bands,
    /// The water terrain, if the map has one, and the water's animation phase.
    pub water: Option<u8>,
    pub water_phase: u32,
    /// The milliseconds a water frame shows ([`Frame::set_water_period`]).
    water_period: u32,
    /// Seconds since the game began, for the waves.
    pub water_seconds: f32,
    /// The camera and the time the waves last moved at ([`waves_at`]).
    waves: Option<(Camera, f32)>,
    /// The trees' sway clock (`view::model::sway`), from [`Frame::set_clock`].
    pub sway_clock: u32,
    /// The clouds' scroll (`view::clouds::scrolled`, `DAT_009125bc`), the weather's drift it
    /// moves by a millisecond ([`Frame::set_drift`]), and the clock's milliseconds at the last
    /// [`Frame::set_clock`], from which each frame's milliseconds are taken.
    pub cloud_scroll: f32,
    cloud_drift: f32,
    clock_milliseconds: u128,
    /// The area effect outline's marching phase (`view::area_lines::phase`, `DAT_008d2b90`),
    /// moved by the same milliseconds as the clouds.
    pub area_phase: f32,
    /// Each grid point's brightness under the fog of war (255 full); empty for none.
    pub fog: Vec<u8>,
    /// The last frame's terrain, water, units and effects, each the slowest strip's time in
    /// nanoseconds (`crate::timing`).
    pub parts: [u64; crate::timing::PART_COUNT],
    /// The OpenGL backend, when the frame is drawn with it rather than in software strips.
    gpu: Option<crate::device::Device>,
    /// The OpenGL path's commands, kept empty between frames so that a frame allocates none
    /// (see [`lend_commands`]).
    commands: Vec<Command<'static>>,
    /// The terrain as retained meshes, for the OpenGL path.
    ground: Ground,
    /// A frame's draws of the ground's blocks, kept so that a frame allocates none.
    ground_draws: Draws,
    /// The units' model frames as retained meshes, for the OpenGL path.
    unit_meshes: UnitMeshes,
    /// The interface recorded as quads, for the OpenGL path (`crate::quads`).
    interface: crate::quads::Batch,
}

/// `spare`'s storage as a frame's commands, [`POOL_COMMANDS`] blank ones: a list of commands
/// that borrow nothing becomes one that borrows the frame's textures as it is, and keeps its
/// allocation.
fn lend_commands<'t>(spare: &mut Vec<Command<'static>>) -> Vec<Command<'t>> {
    let mut commands: Vec<Command<'t>> = std::mem::take(spare);
    commands.clear();
    commands.resize(POOL_COMMANDS, Command::Clear { colour: 0, depth: 1.0 });
    assert_eq!(commands.len(), POOL_COMMANDS, "a list's room");
    assert!(spare.is_empty(), "lent");
    assert!(commands.iter().all(|c| matches!(c, Command::Clear { .. })), "blank commands");
    commands
}

/// Gives a frame's commands' storage back to `spare`, emptied of what they borrowed: collected
/// in place, so the allocation is kept for the next frame.
fn return_commands(commands: Vec<Command<'_>>, spare: &mut Vec<Command<'static>>) {
    let mut emptied = commands;
    emptied.clear();
    let capacity = emptied.capacity();
    assert!(capacity >= POOL_COMMANDS, "a list's room, lent");
    *spare = emptied.into_iter().map(|_| unreachable!("emptied above")).collect();
    assert!(spare.is_empty(), "nothing borrowed is kept");
    assert_eq!(spare.capacity(), capacity, "the same storage, collected in place");
}

/// Each placed unit within the camera's window, standing on the ground at its position: its
/// model, its world matrix (turned by its facing, scaled, placed), its animation frame, its
/// owner's colour and its opacity. A tree whose model has two frames or more sways by
/// the frame clock `sway_clock` (`view::model::sway`). The level of detail each is drawn at
/// comes last: chosen from its size on a `(width, height)` target at the models' detail option
/// (`DrawModelHierarchy` 100042d3, `view::model::level_of_detail`; level 0 through the
/// orthographic camera).
fn shown_units<'u, 'a>(
    map: &'u Map<'_>,
    (units, sway_clock): (&'u Models<'a>, u32),
    (camera, (width, height)): (&'u Camera, (u32, u32)),
) -> impl Iterator<Item = Shown<'u, 'a>> + 'u {
    let projector = camera.projector(width, height);
    let perspective = camera.lens != view::scene::Lens::Orthographic;
    let reach = view::scene::WINDOW as f32 / 2.0;
    let turned = camera.object_yaw();
    let to_camera = camera.transform(width, height).world_view;
    let front = camera.front_clip(width, height);
    assert!(reach > 0.0, "a window around the camera");
    assert!(units.placed.len() < 1 << 20, "a bounded number of units");
    units.placed.iter().copied().filter(|p| !p.modelless).filter_map(move |placed| {
        let Placed { model, x, y, scale, owner, rotation, frame, lift, faces_camera, .. } = placed;
        if (x - camera.target.0).abs() > reach || (y - camera.target.1).abs() > reach {
            return None;
        }
        // A class that faces the camera takes the camera's turn in place of its own facing
        // (`notes/rendering.md` 8.1.1): its model has only the faces the play camera sees. Its
        // pitch stays (`FillRenderRecord_00502622`), which tips a building as it falls.
        let r = match rotation[7] {
            _ if !faces_camera => rotation,
            0.0 => view::model::yaw_rotation(turned),
            sine => game::flight::orientation(turned, sine.clamp(-1.0, 1.0).asin(), 0.0),
        };
        let found = units.models.get(model).filter(|m| m.frames > 0)?;
        let z = map.height_at(x, y).unwrap_or(0.0) + lift;
        let s = if scale > 0.0 { scale } else { 1.0 };
        assert!(s > 0.0 && s.is_finite(), "a model has a size");
        assert!(r.iter().all(|v| v.is_finite()), "facings are numbers");
        assert!(
            units.colours.is_empty() || usize::from(owner) < units.colours.len(),
            "an owner with a colour"
        );
        // Turned by the unit's facing, then scaled uniformly, its height by its own scale
        // first (a foundation's rise).
        let h = placed.height;
        assert!(h.is_finite() && h >= 0.0, "a height scale");
        let scaled = render::math::Matrix([
            r[0] * s,
            r[1] * s,
            r[2] * s * h,
            0.0,
            r[3] * s,
            r[4] * s,
            r[5] * s * h,
            0.0,
            r[6] * s,
            r[7] * s,
            r[8] * s * h,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ]);
        let world = render::math::Matrix::translation(x, y, z).then_after(&scaled);
        let player = units.colours.get(usize::from(owner)).copied().unwrap_or([1.0; 3]);
        // The smoothing option stills the animations only: the trees' draw sets their
        // sway's fraction whatever it says.
        let pose = match (placed.sway, placed.tween.filter(|_| units.smooth)) {
            (Some(id), _) if found.frames >= 2 => view::model::sway(sway_clock, id),
            (_, Some((next, fraction))) => Pose { frame, next, fraction },
            _ => Pose::still(frame),
        };
        let lod = if perspective {
            let centre = world.apply(found.centre());
            let radius = found.radius(pose.wrapped(found.frames).frame) * s;
            let pixels = projector.pixel_size([centre[0], centre[1], centre[2]], radius);
            let graphic = units.lod_scales.get(model).copied().unwrap_or(1.0);
            let scale = view::model::lod_scale(units.detail, graphic);
            #[allow(clippy::cast_precision_loss, reason = "a viewport's rows")]
            let rows = height as f32;
            view::model::level_of_detail(found.lods(), (pixels, rows), scale)
        } else {
            0
        };
        // A tinted unit's fog stands on the camera depth of its model's centre.
        let tint = placed.tint.map(|colour| {
            let centre = world.apply(found.centre());
            let depth = to_camera.apply([centre[0], centre[1], centre[2]])[2];
            view::model::tint_fog(colour, depth)
        });
        // A building fades as it nears the camera, outside the cinematics.
        let nearness = if placed.building && perspective && units.in_play {
            let [cx, cy, cz] = found.centre();
            let turn = |row: usize| r[row] * cx + r[row + 1] * cy + r[row + 2] * cz;
            let depth = to_camera.apply([x + turn(0), y + turn(3), z + turn(6)])[2];
            let radius = found.radius(pose.wrapped(found.frames).frame) * s;
            view::model::near_opacity(depth, radius, front)
        } else {
            1.0
        };
        let opacity = placed.opacity.min(nearness);
        if opacity <= 0.0 {
            return None; // Wholly faded: a cloaked enemy, or a building at the camera.
        }
        let dress = Dress {
            opacity,
            tint,
            bias: units.mip_biases.get(model).copied().unwrap_or(0.0),
            reference: units.alpha_references.get(model).copied().unwrap_or(0.0),
            light: usize::from(placed.sway.is_some()) | usize::from(placed.dim) << 1,
        };
        assert!(dress.light < LIGHTS, "one of the units' lights");
        Some((found, world, pose, player, dress, lod, units.moving_of(placed.parts)))
    })
}

/// How a shown unit's materials are drawn otherwise than the model says.
#[derive(Clone, Copy, Debug)]
struct Dress {
    opacity: f32,
    tint: Option<render::raster::Fog>,
    /// Its textures' mip bias and its alpha test's reference, its graphic's.
    bias: f32,
    reference: f32,
    /// Which of [`units_suns`] lights it.
    light: usize,
}

impl Dress {
    /// `state` drawn so: blended above the graphic's alpha reference
    /// (`view::model::tested`), at its opacity, its textures' levels biased, under its tint.
    fn on(&self, state: render::raster::State) -> render::raster::State {
        // The units' pass culls back faces (`SetCulling(1)`, 0050b9a4); the trees', which are
        // the only plain objects (class `+0x619`), culls none (0050b235). A sail is two faces
        // in one place, one each way round, which fight for the depth unless one is culled.
        let cull = if self.light & 1 == 0 {
            render::raster::Cull::Clockwise
        } else {
            render::raster::Cull::None
        };
        let state = render::raster::State { cull, ..state };
        let state = view::model::translucent(state, self.opacity);
        let state = view::model::tested(state, self.reference, self.opacity);
        view::model::tinted(view::model::sharpened(state, self.bias), self.tint)
    }
}

/// The units' lights: for units and for trees, each whole and halved out of sight.
const LIGHTS: usize = 4;

/// The camera's lights by [`Dress::light`]: bit 0 over the trees
/// (`view::model::Sun::over_trees`), bit 1 halved (`view::model::Sun::halved`).
fn units_suns(camera: &Camera, lit: bool) -> [view::model::Sun; LIGHTS] {
    let sun = units_sun(camera, lit);
    let trees = if lit { sun.over_trees() } else { sun };
    let suns = [sun, trees, sun.halved(), trees.halved()];
    assert!(suns[2].ambient[0] < suns[0].ambient[0], "dimmer out of sight");
    assert_eq!(suns[1].ambient, suns[0].ambient, "only the sun's direction differs");
    suns
}

/// A unit [`shown_units`] yields: its model, world matrix, pose, owner's colour, how its
/// materials are drawn, the root's level of detail, and its moving parts.
type Shown<'u, 'a> = (
    &'a model::Model<'a>,
    render::math::Matrix,
    Pose,
    [f32; 3],
    Dress,
    u32,
    Option<&'u view::parts::Moving>,
);

/// The camera's sun for the units: the original's by day, through the camera's fog.
/// With the unit lighting option off (`lit` false) the units take the unlit preset
/// (`view::model::Sun::unlit_at`).
fn units_sun(camera: &Camera, lit: bool) -> view::model::Sun {
    assert!(camera.half_width > 0.0, "a camera with a view");
    let fog = camera.fog();
    assert!(fog.is_none() == (camera.lens == view::scene::Lens::Orthographic), "perspective fog");
    let base = if lit {
        view::model::Sun::units_at(camera.time_of_day)
    } else {
        view::model::Sun::unlit_at(camera.time_of_day)
    };
    let sun = view::model::Sun { fog, ..base };
    assert!(sun.ambient.iter().all(|a| *a > 0.0), "some light");
    sun
}

/// Each placed unit within the camera's window, standing on the ground at its position.
/// Returns the triangles recorded.
fn draw_units<'t>(
    map: &Map<'_>,
    (units, clock): (&Models<'t>, u32),
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    let viewport = list.viewport();
    assert!(indices.len() >= view::model::MODEL_INDICES_MAX, "a model's triangles");
    let transform = camera.transform(viewport.width, viewport.height);
    let suns = units_suns(camera, units.lighting);
    let lookup =
        |node: &model::Model<'_>, m| skin_of(units.skins, node, m).map(|i| units.images[i]);
    let mut written = 0u32;
    for (found, world, pose, player, worn, lod, moving) in
        shown_units(map, (units, clock), (camera, (viewport.width, viewport.height)))
    {
        let dress = move |state| worn.on(state);
        let own = moving.map(|m| (view::parts::Parts::of(found, m), m));
        let spin = |node: &model::Model<'_>| own.as_ref().and_then(|(p, m)| p.own(m, node));
        written += view::model::draw_model_tree_spun(
            found,
            (&world, pose, lod),
            &transform,
            (&lookup, player, 1.0),
            (&suns[worn.light], (&dress, &|_| {})),
            &spin,
            list,
            &mut *indices,
        );
    }
    assert!(units.placed.len() < 1 << 20);
    written
}

/// The units' model frames as retained meshes for a GPU backend (`render::command::Mesh`): each
/// node of a hierarchy at each animation frame shown, built once with
/// `view::model::model_mesh` and then drawn where each unit stands by its own transform, with
/// its materials' textures looked up once. Emptied, and its meshes' version moved on, when it
/// holds more than [`UNIT_VERTICES_HELD_MAX`] vertices.
#[derive(Default)]
struct UnitMeshes {
    /// By node (its name's address and length in the model file) and pose: its entry.
    index: std::collections::BTreeMap<MeshKey, u32>,
    entries: Vec<UnitMesh>,
    held: usize,
    version: u32,
}

/// One node's frame: its mesh, a run of indices a material, and each material's texture (its
/// place in the frame's images).
struct UnitMesh {
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
    runs: Vec<(u32, u32)>,
    images: Vec<Option<usize>>,
}

/// A retained mesh's key: its node's name (address and length in the model file) and its frame.
/// A pose between two frames draws the frame's mesh tweened toward the next's
/// (`render::command::Tween`), so only whole frames are built.
/// at the level of detail it is drawn at.
type MeshKey = (usize, usize, u32, u32);

/// Retained meshes' ids for the units' frames, from here up.
const UNIT_MESH_IDS: u32 = 0x3000_0000;
/// Vertices the units' meshes hold before they are built afresh (about 70 MB).
const UNIT_VERTICES_HELD_MAX: usize = 1 << 21;

impl UnitMeshes {
    /// A node's pose's keys: its frame's, and its next frame's when it blends.
    fn keys(
        node: &model::Model<'_>,
        (pose, lod): (Pose, u32),
    ) -> (MeshKey, Option<(MeshKey, f32)>) {
        let pose = pose.wrapped(node.frames);
        let name = (node.name.as_ptr() as usize, node.name.len());
        let next = pose.blends().then_some(((name.0, name.1, pose.next, lod), pose.fraction));
        assert!(pose.frame < node.frames && pose.next < node.frames, "frames the node has");
        assert!(next.is_none_or(|(_, f)| (0.0..=1.0).contains(&f)), "a share of the way");
        assert!(lod < node.lods(), "a level the node has");
        ((name.0, name.1, pose.frame, lod), next)
    }

    /// Builds every node frame the shown units need that is not built yet.
    fn refresh(
        &mut self,
        map: &Map<'_>,
        (units, clock): (&Models<'_>, u32),
        (camera, size): (&Camera, (u32, u32)),
        scratch: &mut Scratch,
    ) {
        if self.held > UNIT_VERTICES_HELD_MAX {
            self.index.clear();
            self.entries.clear();
            self.held = 0;
            self.version = self.version.wrapping_add(1);
        }
        let Scratch { pool_vertices, model_indices, .. } = scratch;
        let mut runs = [(0u32, 0u32); view::model::MATERIALS_MAX];
        for (found, world, pose, _, _, lod, _) in shown_units(map, (units, clock), (camera, size)) {
            let mut root = true;
            view::model::walk_tree(found, (&world, pose.frame), &mut |node, _| {
                let level = view::model::node_level(&mut root, lod).min(node.lods() - 1);
                let (key, next) = UnitMeshes::keys(node, (pose, level));
                for key in core::iter::once(key).chain(next.map(|(k, _)| k)) {
                    self.build(
                        node,
                        key,
                        units.skins,
                        (&mut pool_vertices[..], &mut model_indices[..], &mut runs[..]),
                    );
                }
            });
        }
        assert_eq!(self.index.len(), self.entries.len(), "an entry a key");
        assert!(self.held == self.entries.iter().map(|e| e.vertices.len()).sum::<usize>());
        assert!(self.index.values().all(|at| (*at as usize) < self.entries.len()), "in place");
    }

    /// Builds node frame `key` unless it is built.
    fn build(
        &mut self,
        node: &model::Model<'_>,
        key: MeshKey,
        skins: &std::collections::BTreeMap<(usize, usize, u32), usize>,
        (pool_vertices, model_indices, runs): (&mut [Vertex], &mut [u16], &mut [(u32, u32)]),
    ) {
        if self.index.contains_key(&key) {
            return;
        }
        let scratch = (&mut pool_vertices[..], &mut model_indices[..], &mut runs[..]);
        let (made, used) = view::model::model_mesh(node, (Pose::still(key.2), key.3), scratch);
        assert!(made <= view::model::MODEL_VERTICES_MAX && used % 3 == 0, "a mesh");
        let materials = (node.materials as usize).min(view::model::MATERIALS_MAX);
        let images = (0..materials)
            .map(|m| skin_of(skins, node, u32::try_from(m).expect("small")))
            .collect();
        let at = u32::try_from(self.entries.len()).expect("a bounded cache");
        self.entries.push(UnitMesh {
            vertices: pool_vertices[..made].to_vec(),
            indices: model_indices[..used].to_vec(),
            runs: runs[..materials].to_vec(),
            images,
        });
        let fresh = self.index.insert(key, at).is_none();
        assert!(fresh, "each node frame built once");
        self.held += made;
    }

    /// Records the shown units from their built frames, each node by its own transform and
    /// each material in its state (`view::model::material_state`). Returns the triangles
    /// recorded.
    fn record<'t>(
        &'t self,
        map: &Map<'_>,
        (units, camera, clock): (&Models<'t>, &Camera, u32),
        list: &mut List<'_, '_, 't>,
    ) -> u32 {
        let viewport = list.viewport();
        let transform = camera.transform(viewport.width, viewport.height);
        let suns = units_suns(camera, units.lighting);
        let mut triangles = 0u32;
        let size = (viewport.width, viewport.height);
        for (found, world, pose, player, worn, lod, moving) in
            shown_units(map, (units, clock), (camera, size))
        {
            let mut root = true;
            let own = moving.map(|m| (view::parts::Parts::of(found, m), m));
            let spin = |node: &model::Model<'_>| own.as_ref().and_then(|(p, m)| p.own(m, node));
            view::model::walk_tree_spun(found, (&world, pose.frame), &spin, &mut |node, placed| {
                let level = view::model::node_level(&mut root, lod).min(node.lods() - 1);
                let (key, next) = UnitMeshes::keys(node, (pose, level));
                let Some(at) = self.index.get(&key) else { return };
                let entry = &self.entries[*at as usize];
                let tween = next.and_then(|(key, fraction)| {
                    let at = *self.index.get(&key)?;
                    let next = &self.entries[at as usize];
                    let mesh = render::command::Mesh {
                        id: UNIT_MESH_IDS + at,
                        version: self.version,
                        vertices: &next.vertices,
                        indices: &next.indices,
                    };
                    (next.vertices.len() == entry.vertices.len())
                        .then_some(render::command::Tween { next: mesh, fraction })
                });
                assert_eq!(entry.runs.len(), entry.images.len(), "a texture a material");
                assert!(entry.runs.iter().all(|r| (r.0 + r.1) as usize <= entry.indices.len()));
                let placed = render::raster::Transform {
                    world_view: transform.world_view.then_after(placed),
                    projection: transform.projection,
                };
                let mesh = render::command::Mesh {
                    id: UNIT_MESH_IDS + at,
                    version: self.version,
                    vertices: &entry.vertices,
                    indices: &entry.indices,
                };
                for (material, (first, count)) in (0u32..).zip(entry.runs.iter().copied()) {
                    if count == 0 {
                        continue;
                    }
                    let texture = entry.images[material as usize].map(|i| units.images[i]);
                    let view = (&transform.world_view, player);
                    let state =
                        view::model::material_state(node, material, view, &suns[worn.light]);
                    let state = worn.on(state);
                    let span = render::command::Span { first, count };
                    let look = (&state, &placed, texture.as_ref());
                    let drawn = match tween {
                        Some(tween) => list.draw_mesh_tweened(look, mesh, span, tween),
                        None => list.draw_mesh(look, mesh, span, None),
                    };
                    triangles += count / 3 * u32::from(drawn);
                }
            });
        }
        assert!(self.entries.len() == self.index.len(), "an entry a key");
        assert!(units.placed.len() < 1 << 20, "a bounded number of units");
        triangles
    }
}

/// A unit of `class` for `owner` drawn standing at `(x, y)`, facing north, with the model
/// `by_class` gives the class; `None` when the class has no model loaded.
pub fn placed_new(
    (table, by_class): (&db::Table<'_>, &std::collections::BTreeMap<u16, (usize, f32)>),
    (class, owner): (u16, u8),
    (x, y): (f32, f32),
) -> Option<Placed> {
    let (model, scale) = *by_class.get(&class)?;
    let row = table.record(u32::from(class)).and_then(db::generated::dbobjects::Row::new);
    let rotation = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let lift = row_lift(u32::from(class), row);
    let faces_camera = row.is_some_and(|r| turns_with_camera(&r));
    assert!(x.is_finite() && y.is_finite(), "a place on the map");
    assert!(owner < 17, "a player slot");
    let shadow = None;
    let (opacity, gauge, sway) = (1.0, None, None);
    Some(Placed {
        model,
        x,
        y,
        scale,
        owner,
        rotation,
        frame: 0,
        lift,
        faces_camera,
        modelless: false,
        shadow,
        opacity,
        gauge,
        sway,
        height: 1.0,
        tween: None,
        unit: 0,
        tint: None,
        parts: 0,
        dim: false,
        building: row.is_some_and(|r| crate::editor::building_class(r.unit_class())),
    })
}

/// How far above the ground a scenario's unit of `class` stands, from its `dbobjects` row
/// (`game::units::ground_lift`): a hundredth for buildings that level the ground, else 0.
fn row_lift(class: u32, row: Option<db::generated::dbobjects::Row<'_>>) -> f32 {
    let lift = match (row, u16::try_from(class)) {
        (Some(r), Ok(c)) => {
            let size = u32::try_from(r.tile_size()).unwrap_or(0);
            game::units::ground_lift(c, r.unit_class(), size)
        }
        _ => 0.0,
    };
    assert!(lift >= 0.0, "never below the ground");
    assert!(lift <= game::units::BUILDING_LIFT, "at most the original's lift");
    lift
}

/// A placed unit: its model, where it stands, its class's model scale, and its owner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub model: usize,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub owner: u8,
    /// The facing: the rotation part of a complex unit's saved transformation (row by row, 3 ×
    /// 3); the identity for plain units, which face +y.
    pub rotation: [f32; 9],
    /// The animation frame to draw.
    pub frame: u32,
    /// How far above the ground it is drawn, in tiles: 0 for units, a hundredth for buildings
    /// that level the ground (`game::units::ground_lift`), more for shots in flight; below it
    /// for a body that sinks ([`sunk`]).
    pub lift: f32,
    /// Whether it turns with the camera in place of its own facing ([`turns_with_camera`]).
    pub faces_camera: bool,
    /// Its model is not drawn, only its shadow and marks ([`modelless`]).
    pub modelless: bool,
    /// The shadow it casts on the ground, if any (`crate::shadows`).
    pub shadow: Option<crate::shadows::Cast>,
    /// How opaque it is drawn, 1 for whole (`view::model::translucent`): a cloaked unit's fade
    /// as the viewer sees it (`view::model::cloaked_opacity`).
    pub opacity: f32,
    /// Its morale gauge, if it shows one (`view::markers`): its selection size and morale.
    pub gauge: Option<(f32, u8)>,
    /// A tree's unit id, by which it sways when its model has two frames or more
    /// (`view::model::sway`); `None` for anything else.
    pub sway: Option<u32>,
    /// Its height scale, 1 for whole: a foundation being built rises with its hit points
    /// (`GETransformation::Scale(1, 1, hp / max)` in `FillRenderRecord_00502622`).
    pub height: f32,
    /// The frame its animation moves toward and how far, when it is drawn between two frames
    /// (`game::world::World::animation_tween`), blended when [`Models::smooth`] says so; `None` to
    /// stand on `frame`.
    pub tween: Option<(u32, f32)>,
    /// The world unit it draws (its id), or 0 for a memory, a scaffold or a ghost.
    pub unit: u32,
    /// The colour it is tinted in (`view::model::tint_fog`; the record's `+0x146` and `+0x4c`,
    /// from the unit's `+0x33d` and `+0x1ac`): a wall piece the gate placer marks.
    pub tint: Option<[f32; 3]>,
    /// Its moving parts as they stand: one past their place in [`Models::moving`], or 0 for
    /// none (`crate::moving_parts`).
    pub parts: u32,
    /// Whether the viewer does not see it now, so that it is lit at half strength
    /// (`view::model::Sun::halved`): a memory, or nature on explored land out of sight.
    pub dim: bool,
    /// A building (class slot 21), which fades at the camera (`view::model::near_opacity`).
    pub building: bool,
}

/// The units a frame draws: parsed models, each model's materials' textures, and the placed
/// units (model, x, y).
pub struct Models<'a> {
    pub models: &'a [model::Model<'a>],
    pub images: &'a [render::raster::Texture<'a>],
    /// Each model node's materials' textures (`Units::skins`, read with [`skin_of`]).
    pub skins: &'a std::collections::BTreeMap<(usize, usize, u32), usize>,
    pub placed: &'a [Placed],
    /// Each model's graphic's level-of-detail scale (`dbgraphics` `level_of_detail_scale`), by
    /// model, and the model detail option (`DAT_00919418`, 0 to 2) that picks how it is used
    /// (`view::model::lod_scale`).
    pub lod_scales: &'a [f32],
    /// Each model's graphic's mip bias (`view::model::sharpened`), by model.
    pub mip_biases: &'a [f32],
    /// Each model's graphic's alpha reference (`view::model::tested`), by model.
    pub alpha_references: &'a [f32],
    /// Whether no cinematic shows (`DAT_00918ea0`): buildings fade at the camera's near plane
    /// (`view::model::near_opacity`), and the markers on the ground are drawn.
    pub in_play: bool,
    pub detail: u8,
    /// Whether the units are lit by the sun (the unit lighting option, `DAT_00919462`).
    pub lighting: bool,
    /// Whether textures blend their two nearest mip levels (the "Trilinear Filter" option,
    /// `DAT_00919459`).
    pub trilinear: bool,
    /// Whether animations blend between their frames (the "Animation Smoothing" option,
    /// `DAT_0091944f`, read at each unit's draw in `DrawRenderRecord_0050b4ac`).
    pub smooth: bool,
    /// Each player's colour, by index, 0 to 1 per channel.
    pub colours: &'a [[f32; 3]],
    /// The effects drawn over the units, if any.
    pub effects: Option<&'a crate::effects::Live>,
    /// Whether the units' ground shadows are drawn (the shadows option, `DAT_00919454`).
    pub shadows: bool,
    /// The morale gauge's texture (`UnitAreaEffectCircle`), an index into `images`.
    pub gauge_picture: Option<usize>,
    /// The selection rings' texture (`UnitSelection`), an index into `images`, and the rings
    /// (`view::rings`).
    pub ring_picture: Option<usize>,
    pub rings: &'a [view::rings::Ring],
    /// The clouds' texture (`textures\fx\cloudtexture`), an index into `images`; `None` draws
    /// no clouds.
    pub cloud_picture: Option<usize>,
    /// The ground highlights over the terrain (`view::highlight`): the editor's brush and the
    /// area a trigger picks.
    pub highlights: &'a [view::highlight::Highlight],
    /// The area effect's outline on the ground (`view::area_lines`) and its texture
    /// (`textures\AreaEffect`), an index into `images`.
    pub area_lines: &'a [view::area_lines::Segment],
    /// Whether the editor's terrain grid shows (`view::terrain_grid`).
    pub grid: bool,
    pub area_picture: Option<usize>,
    /// The placed units' moving parts ([`Placed::parts`]).
    pub moving: &'a [view::parts::Moving],
}

impl Models<'_> {
    /// `placed`'s moving parts as they stand, if it has any.
    fn moving_of(&self, parts: u32) -> Option<&view::parts::Moving> {
        let at = parts.checked_sub(1)?;
        assert!((at as usize) < self.moving.len(), "parts kept with the units placed");
        self.moving.get(at as usize)
    }
}

/// No textures, for a view without units.
static NO_SKINS: std::collections::BTreeMap<(usize, usize, u32), usize> =
    std::collections::BTreeMap::new();

impl<'a> Models<'a> {
    /// The models to draw: the loaded models and textures, and the scenario's units, by name
    /// and placement, in their players' colours; none without units.
    pub fn of(
        models: &'a [model::Model<'a>],
        images: &'a [render::raster::Texture<'a>],
        units: Option<&'a Units>,
    ) -> Models<'a> {
        let made = Models {
            models,
            images,
            skins: units.map_or(&NO_SKINS, |u| &u.skins),
            placed: units.map_or(&[][..], |u| u.placed.as_slice()),
            lod_scales: units.map_or(&[][..], |u| u.lod_scales.as_slice()),
            mip_biases: units.map_or(&[][..], |u| u.mip_biases.as_slice()),
            alpha_references: units.map_or(&[][..], |u| u.alpha_references.as_slice()),
            in_play: true,
            detail: 2,
            lighting: true,
            trilinear: true,
            smooth: true,
            colours: units.map_or(&[][..], |u| u.colours.as_slice()),
            effects: None,
            shadows: true,
            gauge_picture: units.and_then(|u| u.gauge_picture),
            ring_picture: units.and_then(|u| u.ring_picture),
            rings: &[],
            cloud_picture: units.and_then(|u| u.cloud_picture),
            highlights: &[],
            area_lines: &[],
            grid: false,
            area_picture: units.and_then(|u| u.area_picture),
            moving: &[],
        };
        assert!(made.skins.values().all(|i| *i < images.len()), "skins point at textures");
        assert!(units.is_some() || made.placed.is_empty(), "no units, nothing placed");
        made
    }

    /// The same models with `placed` placed instead, with the selection's `rings`, and
    /// `session`'s effects and area effect outline drawn over them.
    pub fn showing(
        &self,
        (placed, rings): (&'a [Placed], &'a [view::rings::Ring]),
        session: &'a crate::session::Session,
    ) -> Models<'a> {
        let (effects, area_lines) = (session.effects.as_ref(), session.area_outline.as_slice());
        let moving = session.live_kept.parts.shown();
        let in_play = !session.presentation.cinematic();
        let shown = Models { placed, rings, effects, area_lines, moving, in_play, ..*self };
        assert!(core::ptr::eq(shown.models, self.models), "the same models");
        assert_eq!(shown.placed.len(), placed.len(), "the units given");
        shown
    }
}

impl Frame {
    /// A frame, with the map's water terrain if it has one.
    /// A frame drawing `water`, the water terrain and its frame period
    /// ([`World::water_state`]), if the map has one.
    pub fn with_water(width: u32, height: u32, water: Option<(u8, u32)>) -> Frame {
        let mut frame = Frame::new(width, height);
        frame.water = water.map(|(terrain, _)| terrain);
        if let Some((_, period)) = water {
            frame.set_water_period(period);
        }
        assert_eq!(frame.water, water.map(|w| w.0));
        assert_eq!((frame.water_phase, frame.water_seconds), (0, 0.0), "the clock starts at zero");
        frame
    }

    /// Sets the milliseconds a water frame shows: the water terrain's
    /// (`World::water_period`). The engine divides by it (`UpdateWaterAnimation` 1003cca1);
    /// the port holds a period of 0 at 1.
    pub fn set_water_period(&mut self, milliseconds: u32) {
        self.water_period = milliseconds.max(1);
        assert!(self.water_period >= 1, "a period to divide by");
        assert!(self.water_period >= milliseconds.min(1), "kept");
    }

    /// Sets the water's clocks from the time since the game began: the frame phase advances
    /// every water period (`dbterrain` `water_frame_milliseconds`, 100 ms on Ocean Water), the
    /// waves by the second. The clouds scroll by the milliseconds since the last call times
    /// the drift.
    pub fn set_clock(&mut self, elapsed: std::time::Duration) {
        let period = u128::from(self.water_period);
        self.water_phase = u32::try_from(elapsed.as_millis() / period).unwrap_or(0);
        self.water_seconds = elapsed.as_secs_f32();
        self.sway_clock = sway_clock(elapsed);
        let since = elapsed.as_millis().saturating_sub(self.clock_milliseconds);
        let step = (u32::try_from(since).unwrap_or(u32::MAX), self.cloud_drift);
        self.cloud_scroll = view::clouds::scrolled(self.cloud_scroll, step);
        self.area_phase = view::area_lines::phase(self.area_phase, step.0);
        self.clock_milliseconds = elapsed.as_millis();
        assert!(self.water_seconds >= 0.0, "time runs forward");
        assert!(
            u128::from(self.water_phase) <= elapsed.as_millis() / period,
            "a phase from the clock"
        );
    }

    /// Sets the weather's drift the clouds scroll by (`game::environment::Environment::drift`,
    /// `EEEnvironmentManager +0x34`, which `PrepareRenderFrame_0050130d` reads each frame).
    pub fn set_drift(&mut self, drift: f32) {
        if drift.is_finite() {
            self.cloud_drift = drift;
        }
        assert!(self.cloud_drift.is_finite(), "a drift");
    }

    /// A frame drawn in one strip per core, up to eight.
    pub fn new(width: u32, height: u32) -> Frame {
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        assert!(cores >= 1, "at least the core running this");
        let frame = Frame::with_strips(width, height, cores);
        assert_eq!(frame.strips.len(), cores.min(STRIPS_MAX), "a strip a core, up to the most");
        frame
    }

    /// A frame drawn in `strips` strips (1 to 8).
    pub fn with_strips(width: u32, height: u32, strips: usize) -> Frame {
        let strips = strips.clamp(1, STRIPS_MAX);
        assert!((1..=STRIPS_MAX).contains(&strips), "a few strips");
        let frame = Frame {
            depth: vec![1.0; (width * height) as usize],
            strips: (0..strips).map(|_| Scratch::new()).collect(),
            bands: crate::bands::Bands::even(strips, height),
            water: None,
            water_phase: 0,
            water_period: ENGINE_WATER_PERIOD,
            water_seconds: 0.0,
            waves: None,
            sway_clock: 0,
            cloud_scroll: 0.0,
            cloud_drift: game::environment::Environment::default().drift,
            clock_milliseconds: 0,
            area_phase: 0.0,
            fog: Vec::new(),
            parts: [0; crate::timing::PART_COUNT],
            gpu: None,
            commands: Vec::with_capacity(POOL_COMMANDS),
            ground: Ground::default(),
            ground_draws: Vec::new(),
            unit_meshes: UnitMeshes::default(),
            interface: crate::quads::Batch::default(),
        };
        assert!(!frame.strips.is_empty() && frame.strips.len() <= STRIPS_MAX, "a few strips");
        assert_eq!(frame.depth.len(), (width * height) as usize, "a depth per pixel");
        assert!(frame.parts.iter().all(|p| *p == 0), "no strip timed yet");
        frame
    }

    /// Draws frames of `size` from now on (a new resolution, `crate::display`): the depth
    /// buffer and OpenGL's frame, if it draws with OpenGL, made again at that size. Nothing
    /// changes when the size is the same. False if OpenGL could not make its frame again, when
    /// the frame draws in software from then on.
    pub fn resize(&mut self, (width, height): (u32, u32)) -> bool {
        assert!(width > 0 && height > 0, "a frame with pixels");
        let pixels = (width * height) as usize;
        if pixels == self.depth.len()
            && self.gpu.as_ref().is_none_or(|d| d.size() == (width, height))
        {
            return true;
        }
        self.depth = vec![1.0; pixels];
        let resized = match self.gpu.as_mut().map(|d| d.resize((width, height))) {
            Some(Err(error)) => {
                eprintln!("{error}; drawing in software");
                self.gpu = None;
                false
            }
            _ => true,
        };
        assert_eq!(self.depth.len(), pixels, "a depth per pixel");
        assert!(resized || self.gpu.is_none(), "a failure falls back to software");
        assert!(self.gpu.as_ref().is_none_or(|d| d.size() == (width, height)), "sized");
        resized
    }

    /// Draws with a GPU from now on, through `device` (whose frame is this one's size).
    pub fn use_gpu(&mut self, device: crate::device::Device) {
        assert!(self.gpu.is_none(), "one backend");
        assert_eq!(device.size().0 as usize * device.size().1 as usize, self.depth.len(), "sized");
        self.gpu = Some(device);
        assert!(self.gpu.is_some());
    }

    /// Whether the frame is drawn with a GPU (OpenGL or Metal).
    pub fn uses_gpu(&self) -> bool {
        assert!(!self.strips.is_empty(), "a strip's scratch, which OpenGL records with too");
        assert!(self.gpu.is_none() || self.commands.capacity() > 0, "OpenGL's commands kept");
        self.gpu.is_some()
    }

    /// The GPU backend's driver, if the frame is drawn with one.
    pub fn gpu(&self) -> Option<String> {
        assert!(!self.strips.is_empty(), "a strip's scratch, which OpenGL records with too");
        let described = self.gpu.as_ref().map(crate::device::Device::describe);
        assert!(described.as_ref().is_none_or(|d| !d.is_empty()), "a driver describes itself");
        described
    }

    /// Where the interface records its quads over this frame, with a GPU (emptied of the last
    /// frame's); none for a frame drawn in software, whose interface writes the pixels.
    pub fn quads(&mut self) -> Option<&mut dyn view::interface::Quads> {
        assert!(!self.depth.is_empty(), "a frame with pixels");
        let device = self.gpu.as_ref()?;
        self.interface.begin(device.size());
        assert!(self.interface.quads.is_empty(), "a new frame's interface");
        Some(&mut self.interface)
    }

    /// Shows the frame on the window with the GPU, if the frame is drawn with one: the scene drawn
    /// by [`Frame::draw`], the interface recorded through [`Frame::quads`] over it and the
    /// `pointer`'s texture at its pixel; then, when `read_back`, the shown frame read back into
    /// `pixels`. False, doing nothing, for a frame drawn in software.
    pub fn present(
        &mut self,
        pixels: &mut [u32],
        pointer: Option<(&render::raster::Texture<'_>, (i32, i32))>,
        read_back: bool,
    ) -> bool {
        assert_eq!(pixels.len(), self.depth.len(), "the frame's pixels");
        assert!(pointer.is_none_or(|(t, _)| t.width > 0 && t.height > 0), "a pointer with texels");
        let Some(device) = self.gpu.as_mut() else { return false };
        device.draw_interface(&mut self.interface);
        device.pointer(pointer);
        if let Err(error) = device.present() {
            eprintln!("{error}");
        }
        if read_back && let Err(error) = device.read(pixels) {
            eprintln!("{error}");
        }
        assert!(!read_back || pixels.iter().all(|p| p >> 24 == 0), "a frame read back");
        true
    }

    /// Starts a frame with no scene, cleared to `colour`, on the GPU if the frame uses one (a
    /// menu's frame, whose forms are recorded through [`Frame::quads`] over it). False, doing
    /// nothing, for a frame drawn in software, whose caller fills the pixels itself.
    pub fn begin_cleared(&mut self, colour: u32) -> bool {
        assert!(colour >> 24 == 0, "targets keep no alpha");
        assert!(!self.depth.is_empty(), "a frame with pixels");
        let Some(device) = self.gpu.as_mut() else { return false };
        device.begin_cleared(colour);
        true
    }

    /// Reads what the GPU has drawn into `pixels`; false for a frame drawn in software.
    pub fn read(&mut self, pixels: &mut [u32]) -> bool {
        assert_eq!(pixels.len(), self.depth.len(), "the frame's pixels");
        let Some(device) = self.gpu.as_mut() else { return false };
        let length = u32::try_from(pixels.len()).expect("a frame under 4 GiB");
        assert_eq!(device.size().0 * device.size().1, length, "the device's frame");
        if let Err(error) = device.read(pixels) {
            eprintln!("{error}");
        }
        assert!(pixels.iter().all(|p| p >> 24 == 0), "frame pixels");
        true
    }

    /// The GPU's own time for the last frame shown, in nanoseconds, where its backend can time
    /// it (`crate::device::Device::gpu_nanoseconds`), timing from the next frame on.
    pub fn gpu_nanoseconds(&mut self) -> Option<u64> {
        assert!(!self.strips.is_empty(), "a frame");
        let nanoseconds = self.gpu.as_mut().and_then(crate::device::Device::gpu_nanoseconds);
        assert!(nanoseconds.is_none() || self.gpu.is_some(), "a GPU's time");
        nanoseconds
    }

    /// Waits until the GPU has finished what it was given, so that a frame's time includes the
    /// GPU's work; nothing for a frame drawn in software.
    pub fn wait(&mut self) {
        assert!(!self.strips.is_empty(), "a frame");
        if let Some(device) = self.gpu.as_mut() {
            device.wait();
        }
        assert!(!self.depth.is_empty(), "a frame with pixels");
    }

    /// Clears and draws the terrain, the water and the units from `camera` into `pixels`: with
    /// the GPU if the frame uses one (`Frame::use_gpu`), into the GPU's own frame, leaving
    /// `pixels` alone (the interface goes over it through [`Frame::quads`], shown by
    /// [`Frame::present`]); else as software strips drawn at once on their own threads.
    /// Returns the pixels written (OpenGL: the triangles drawn).
    pub fn draw(
        &mut self,
        map: &Map<'_>,
        (colours, tints): (&[[u8; 3]], &[[u8; 3]]),
        (sets, units): (&[Option<TextureSet<'_>>], Option<&Models<'_>>),
        camera: &Camera,
        (width, height): (u32, u32),
        pixels: &mut [u32],
    ) -> u32 {
        assert_eq!(pixels.len(), self.depth.len(), "a depth per pixel");
        let Frame {
            depth,
            strips,
            bands,
            water,
            water_phase,
            water_period: _,
            water_seconds,
            waves,
            sway_clock,
            cloud_scroll,
            cloud_drift: _,
            clock_milliseconds: _,
            area_phase,
            fog,
            parts,
            gpu,
            commands,
            ground,
            ground_draws,
            unit_meshes,
            interface: _,
        } = self;
        let shared = Shared {
            water: *water,
            water_phase: *water_phase,
            water_seconds: waves_at(waves, camera, *water_seconds),
            sway_clock: *sway_clock,
            cloud_scroll: *cloud_scroll,
            area_phase: *area_phase,
            fog: fog.as_slice(),
        };
        if let Some(device) = gpu.as_mut() {
            let inputs = (map, (colours, tints), (sets, units), camera, shared);
            let (drawn, times) = draw_gpu(
                inputs,
                (&mut strips[0], commands, (ground, ground_draws, unit_meshes)),
                device,
            );
            *parts = times;
            return drawn;
        }
        if bands.height() != height {
            *bands = crate::bands::Bands::even(strips.len(), height);
        }
        assert!((1..=STRIPS_MAX).contains(&strips.len()), "a few strips");
        assert_eq!(bands.rows().len(), strips.len(), "a band a strip");
        let written = std::thread::scope(|scope| {
            let (mut colour_rest, mut depth_rest) = (pixels, depth.as_mut_slice());
            let mut handles = Vec::with_capacity(strips.len());
            let mut top = 0u32;
            for (scratch, &band) in strips.iter_mut().zip(bands.rows()) {
                if band == 0 {
                    break;
                }
                let cut = (band * width) as usize;
                assert!(top + band <= height, "a band of the frame");
                let (colour, rest) = std::mem::take(&mut colour_rest).split_at_mut(cut);
                let (band_depth, rest_depth) = std::mem::take(&mut depth_rest).split_at_mut(cut);
                (colour_rest, depth_rest) = (rest, rest_depth);
                let inputs = (map, (colours, tints), (sets, units), camera, shared);
                handles.push(scope.spawn(move || {
                    let mut target = Target::band((width, height), (top, band), colour, band_depth);
                    draw_strip(inputs, scratch, &mut target)
                }));
                top += band;
            }
            assert_eq!(top, height, "the strips cover the frame");
            join_strips(handles, (parts, bands))
        });
        // The depths are not scanned here: that is two million reads a frame at 1080p, on the
        // one thread after the strips join; the rasterizer writes only finite depths.
        written
    }
}

#[cfg(test)]
impl Frame {
    /// [`Frame::draw`] recorded as the GPU path records it (the retained ground and units'
    /// meshes, one list for the whole frame) into `sink` rather than a device: executed by the
    /// software backend and set beside the GPU's frame it shows what the backend changes, and
    /// beside software's what the recording does. Returns what the list counted.
    pub(crate) fn record_retained(
        &mut self,
        map: &Map<'_>,
        (colours, tints): (&[[u8; 3]], &[[u8; 3]]),
        (sets, units): (&[Option<TextureSet<'_>>], Option<&Models<'_>>),
        camera: &Camera,
        (width, height): (u32, u32),
        sink: &mut dyn FnMut(&Recorded<'_, '_>) -> u64,
    ) -> u64 {
        assert!(self.gpu.is_none(), "a software frame");
        let shared = Shared {
            water: self.water,
            water_phase: self.water_phase,
            water_seconds: waves_at(&mut self.waves, camera, self.water_seconds),
            sway_clock: self.sway_clock,
            cloud_scroll: self.cloud_scroll,
            area_phase: self.area_phase,
            fog: self.fog.as_slice(),
        };
        let (scratch, ground, meshes) =
            (&mut self.strips[0], &mut self.ground, &mut self.unit_meshes);
        let textured = sets.iter().any(Option::is_some);
        if textured {
            let time = camera.time_of_day;
            ground.refresh(map, (colours, tints, time), (sets, shared.water), scratch);
            ground.refresh_light(shared.fog);
        }
        if let Some(units) = units {
            meshes.refresh(map, (units, shared.sway_clock), (camera, (width, height)), scratch);
        }
        let mut commands = fresh_commands();
        let Scratch {
            vertices,
            indices,
            entries,
            model_indices,
            pool_vertices,
            pool_indices,
            shadows,
            gauges,
            line_points,
            pool_points,
        } = scratch;
        let pools = Pools {
            commands: &mut commands,
            vertices: pool_vertices,
            indices: pool_indices,
            points: pool_points,
        };
        let mut sink = |recorded: &Recorded<'_, '_>| sink(recorded);
        let mut list = List::new(render::command::Viewport::whole(width, height), pools, &mut sink);
        let parts = (&mut vertices[..], &mut indices[..], &mut entries[..], &mut model_indices[..]);
        let gpu = Gpu {
            ground: textured.then_some(&*ground),
            draws: &mut self.ground_draws,
            units: meshes,
        };
        let inputs = (map, (colours, tints), (sets, units), camera, shared);
        let (_, dropped) = record_frame(
            inputs,
            (parts, (shadows, gauges, &mut line_points[..])),
            Some(gpu),
            &mut list,
        );
        assert_eq!(dropped, 0, "the pools hold every draw");
        list.finish()
    }
}

/// Waits for every strip, keeping each part's slowest time in `parts`, and moves the next frame's
/// `bands` toward equal times. Returns the pixels written.
fn join_strips(
    handles: Vec<std::thread::ScopedJoinHandle<'_, (u32, [u64; crate::timing::PART_COUNT])>>,
    (parts, bands): (&mut [u64; crate::timing::PART_COUNT], &mut crate::bands::Bands),
) -> u32 {
    assert!(!handles.is_empty() && handles.len() <= STRIPS_MAX, "a strip a thread, a few");
    *parts = [0; crate::timing::PART_COUNT];
    let (mut sum, mut took) = (0u32, [0u64; STRIPS_MAX]);
    for (handle, took) in handles.into_iter().zip(&mut took) {
        let (written, times) = handle.join().expect("a strip drew");
        sum += written;
        *took = times.iter().sum();
        for (slowest, time) in parts.iter_mut().zip(times) {
            *slowest = (*slowest).max(time);
        }
        assert!(parts.iter().zip(times).all(|(s, t)| *s >= t), "the slowest strip's");
    }
    assert!(parts.iter().all(|p| *p < u64::MAX), "times of a frame");
    // A strip that had no rows took no time, and leaves the bands as they are.
    bands.balance(&took[..bands.rows().len()]);
    sum
}

/// What shows where nothing is drawn: through the perspective camera, the horizon's colour at
/// the time of day, the sky dome's lowest band (`notes/rendering.md` 10.2) **[guess: a stand-in
/// for the dome, whose model and higher bands are not ported]**; from the top-down view, which
/// has no sky, a dark blue.
fn background(camera: &Camera) -> u32 {
    let sky = camera.fog().map(|f| f.colour & 0x00ff_ffff);
    assert!(sky.is_none_or(|c| c != 0), "a sky of some colour");
    let colour = sky.unwrap_or(0x0010_1018);
    assert!(colour >> 24 == 0, "a frame pixel");
    assert_eq!(sky.is_some(), camera.lens != view::scene::Lens::Orthographic);
    colour
}

/// What a strip draws from.
type StripInputs<'s, 'a> = (
    &'s Map<'a>,
    (&'s [[u8; 3]], &'s [[u8; 3]]),
    (&'s [Option<TextureSet<'a>>], Option<&'s Models<'a>>),
    &'s Camera,
    Shared<'s>,
);

/// One strip: the terrain and the ground shadows, the units, the open water, then the effects,
/// recorded as a command list for the strip's band and executed into it by the software
/// backend. Returns the pixels written and each part's time, recording and drawing, in
/// nanoseconds (`crate::timing`).
fn draw_strip(
    inputs: StripInputs<'_, '_>,
    scratch: &mut Scratch,
    target: &mut Target<'_>,
) -> (u32, [u64; crate::timing::PART_COUNT]) {
    let viewport = target.viewport();
    assert!(!viewport.is_whole() || target.rows == target.height, "a band, or the frame");
    let mut commands = fresh_commands();
    assert!(scratch.pool_indices.len() >= POOL_INDICES, "the pools to record into");
    let Scratch {
        vertices,
        indices,
        entries,
        model_indices,
        pool_vertices,
        pool_indices,
        shadows,
        gauges,
        line_points,
        pool_points,
    } = scratch;
    let pools = Pools {
        commands: &mut commands,
        vertices: pool_vertices,
        indices: pool_indices,
        points: pool_points,
    };
    let mut sink = |recorded: &Recorded<'_, '_>| render::software::execute(recorded, target);
    let mut list = List::new(viewport, pools, &mut sink);
    list.flush_above(SOFTWARE_FLUSH_VERTICES);
    let parts = (&mut vertices[..], &mut indices[..], &mut entries[..], &mut model_indices[..]);
    let parts = (parts, (shadows, gauges, &mut line_points[..]));
    let (times, dropped) = record_frame(inputs, parts, None, &mut list);
    let written = list.finish();
    assert_eq!(dropped, 0, "the pools hold every draw");
    assert_eq!(target.colour.len(), (target.width * target.rows) as usize, "the strip's pixels");
    assert!(target.top + target.rows <= target.height, "the strip is on the frame");
    (u32::try_from(written).expect("a frame's pixels"), times)
}

/// What the OpenGL path draws with beside its frame: a strip's scratch, the spare commands, and the
/// ground's retained blocks with their draws' scratch.
type Retained<'s, 't> = (
    &'s mut Scratch,
    &'s mut Vec<Command<'static>>,
    (&'t mut Ground, &'s mut Draws, &'t mut UnitMeshes),
);

/// What the OpenGL path records from retained meshes: the ground's blocks (when the terrain is
/// textured) with their draws' scratch, and the units' frames.
struct Gpu<'t, 'd> {
    ground: Option<&'t Ground>,
    draws: &'d mut Draws,
    units: &'t UnitMeshes,
}

/// The whole frame recorded as one command list (flushed as its pools fill) and executed by
/// the OpenGL backend into its own frame, which [`Frame::present`] shows. Returns the
/// triangles drawn and each part's time (recording and submitting; the GPU's own work lands in
/// the present).
fn draw_gpu<'t>(
    inputs: StripInputs<'_, 't>,
    (scratch, spare, (ground, draws, unit_meshes)): Retained<'_, 't>,
    device: &mut crate::device::Device,
) -> (u32, [u64; crate::timing::PART_COUNT]) {
    let (width, height) = device.size();
    let (map, (colours, tints), (sets, _), _, shared) = inputs;
    let textured = sets.iter().any(Option::is_some);
    if textured {
        let time = inputs.3.time_of_day;
        ground.refresh(map, (colours, tints, time), (sets, shared.water), scratch);
        ground.refresh_light(shared.fog);
    }
    if let Some(units) = inputs.2.1 {
        unit_meshes.refresh(
            map,
            (units, inputs.4.sway_clock),
            (inputs.3, (width, height)),
            scratch,
        );
    }
    assert!(!textured || !ground.terrain.is_empty(), "a textured map's blocks built");
    assert!(!textured || ground.light.len() == shared.fog.len(), "the light map in step");
    assert!(scratch.pool_vertices.len() >= POOL_VERTICES, "the pools to record into");
    device.begin();
    let mut commands = lend_commands(spare);
    let Scratch {
        vertices,
        indices,
        entries,
        model_indices,
        pool_vertices,
        pool_indices,
        shadows,
        gauges,
        line_points,
        pool_points,
    } = scratch;
    let pools = Pools {
        commands: &mut commands,
        vertices: pool_vertices,
        indices: pool_indices,
        points: pool_points,
    };
    let mut sink = |recorded: &Recorded<'_, '_>| device.execute(recorded);
    let mut list = List::new(render::command::Viewport::whole(width, height), pools, &mut sink);
    let parts = (&mut vertices[..], &mut indices[..], &mut entries[..], &mut model_indices[..]);
    let parts = (parts, (shadows, gauges, &mut line_points[..]));
    let gpu = Gpu { ground: textured.then_some(&*ground), draws, units: unit_meshes };
    let (times, dropped) = record_frame(inputs, parts, Some(gpu), &mut list);
    let drawn = list.finish();
    return_commands(commands, spare);
    assert_eq!(dropped, 0, "the pools hold every draw");
    assert!(times.iter().all(|t| *t < 3_600_000_000_000), "parts of a frame, timed");
    (u32::try_from(drawn).unwrap_or(u32::MAX), times)
}

/// The scratch a frame's recording uses beside the list: terrain vertices, indices, pass
/// entries, and a model's indices.
type Parts<'s> = (
    (&'s mut [Vertex], &'s mut [u16], &'s mut [(u32, u32, u32)], &'s mut [u16]),
    (&'s mut Vec<view::shadow::Shadow>, &'s mut Vec<view::markers::Gauge>, &'s mut [Point2]),
);

/// Records a frame (or a band's share of it) into `list` in the original's pass order (§10.1):
/// the clear, the terrain and the ground shadows, the units, the open water over the sea floor,
/// then the effects, the list flushed after each so that each part's time covers its drawing. Returns each part's time and the draws dropped.
fn record_frame<'t>(
    inputs: StripInputs<'_, 't>,
    ((vertices, indices, entries, model_indices), (shadows, gauges, line_points)): Parts<'_>,
    gpu: Option<Gpu<'t, '_>>,
    list: &mut List<'_, '_, 't>,
) -> ([u64; crate::timing::PART_COUNT], u64) {
    use crate::timing::timed;
    use view::effects::Pass;
    let (map, _, (_, units), camera, shared) = inputs;
    assert!(vertices.len() >= VERTICES_MAX && entries.len() >= PASS_ENTRIES_MAX, "scratch");
    assert!(model_indices.len() >= view::model::MODEL_INDICES_MAX, "a model's indices");
    list.clear(background(camera), 1.0);
    list.blend_levels(units.is_some_and(|u| u.trilinear));
    let wave = shared.water_seconds * view::water::WAVE_SPEED;
    let mut gpu = gpu;
    let (_, terrain_time) = timed(|| {
        // The sky, first and under everything: the original draws it after the terrain at the
        // far end of the depth range, so it shows where the terrain did not (10.2).
        view::sky::draw(camera, map.dimensions(), camera.time_of_day, list);
        // The clouds over the sky, when the option is on (`DAT_00919453`, on by default).
        let clouds = units.and_then(|u| u.cloud_picture.and_then(|p| u.images.get(p).copied()));
        view::clouds::draw(camera, map.dimensions(), shared.cloud_scroll, clouds, list);
        // Past the map's edges the ground runs on in black, over the sky.
        view::skirt::draw(map, camera, list, (&mut *vertices, &mut *indices));
        let recorded = match gpu.as_mut().and_then(|g| Some((g.ground?, &mut *g.draws))) {
            Some((ground, draws)) => {
                let (_, _, (sets, _), _, _) = inputs;
                ground.record_terrain(map, (sets, camera, wave), (draws, list))
            }
            None => draw_ground(inputs, (&mut *vertices, &mut *indices, &mut *entries), list),
        };
        // The ground highlights over the terrain, the depth off (10.2 step 3).
        if let Some(units) = units.filter(|u| !u.highlights.is_empty()) {
            let scratch = (&mut vertices[..], &mut indices[..]);
            view::highlight::draw(map, units.highlights, (camera, wave), list, scratch);
        }
        // The editor's grid and the area effect's outline at depth 0, over the ground and
        // under the units (step 4).
        if units.is_some_and(|u| u.grid) {
            view::terrain_grid::draw(map, (camera, wave), list, line_points);
        }
        let outline = units.and_then(|u| Some((u.area_lines, u.images.get(u.area_picture?)?)));
        if let Some((segments, texture)) = outline.filter(|(s, _)| !s.is_empty()) {
            let marching = (camera, shared.area_phase);
            view::area_lines::draw(map, segments, marching, texture, list, line_points);
        }
        // Each pass draws the effects of its own list last (`view::effects::Pass`).
        effects_of(units, Pass::Terrain, camera, list, (&mut *vertices, &mut *indices));
        // The ground shadows lie on the terrain, under the water and the units (10.3).
        if let Some(units) = units.filter(|u| u.shadows) {
            crate::shadows::shadows_of(map, units.placed, camera, shadows);
            let texture = |p: u32| units.images.get(p as usize).copied();
            let scratch = (&mut vertices[..], &mut indices[..]);
            view::shadow::draw(shadows, &texture, camera, list, scratch);
        }
        effects_of(units, Pass::Shadows, camera, list, (&mut *vertices, &mut *indices));
        list.flush();
        recorded
    });
    let (drawn, units_time) = timed(|| {
        // The markers on the ground first, over the terrain and under the units (10.4 step 1).
        let markers = units.filter(|u| u.in_play);
        let picture = |u: &Models<'t>, p: Option<usize>| p.and_then(|p| u.images.get(p).copied());
        if let Some(units) = markers {
            let ring = (picture(units, units.ring_picture), units.detail);
            let scratch = (&mut vertices[..], &mut indices[..]);
            view::rings::draw((units.rings, false), ring, camera, list, scratch);
            gauges_of(map, units.placed, camera, gauges);
            let texture = picture(units, units.gauge_picture);
            let scratch = (&mut vertices[..], &mut indices[..]);
            view::markers::draw(gauges, texture, camera, list, scratch);
        }
        let recorded = match (units, gpu.as_ref()) {
            (Some(u), Some(gpu)) => gpu.units.record(map, (u, camera, shared.sway_clock), list),
            (Some(u), None) => {
                draw_units(map, (u, shared.sway_clock), camera, list, &mut *model_indices)
            }
            (None, _) => 0,
        };
        // The fliers' rings after the units, in the air with them (10.4 step 4).
        if let Some(units) = markers {
            let ring = (picture(units, units.ring_picture), units.detail);
            let scratch = (&mut vertices[..], &mut indices[..]);
            view::rings::draw((units.rings, true), ring, camera, list, scratch);
        }
        effects_of(units, Pass::Units, camera, list, (&mut *vertices, &mut *indices));
        list.flush();
        recorded
    });
    // The water after the units, blended over what lies under its surface: a ship's hull
    // below the waterline shows through it (`EEROWater` 0050e1f4, `notes/rendering.md` 10.5).
    let (water, water_time) = timed(|| {
        let recorded = match gpu.as_mut().and_then(|g| Some((g.ground?, &mut *g.draws))) {
            Some((ground, draws)) => {
                let frames = water_frames(inputs);
                let clock = (shared.water_phase, wave);
                ground.record_water(map, (frames, camera, clock), (draws, list))
            }
            None => draw_open_water(inputs, (&mut *vertices, &mut *indices, &mut *entries), list),
        };
        list.flush();
        recorded
    });
    // The rest of the effects over the water, tested against the units' depth
    // (`notes/rendering.md` 10.9).
    let (effects, effects_time) = timed(|| {
        let scratch = (&mut vertices[..], &mut indices[..]);
        let recorded = effects_of(units, Pass::Water, camera, list, scratch);
        list.flush();
        recorded
    });
    assert!(shared.water.is_some() || water == 0, "water only on a map with water");
    assert!(units.is_some() || drawn == 0, "units drawn only when there are some");
    assert!(map.side() > 0, "a map with tiles");
    assert!(units.is_some_and(|u| u.effects.is_some()) || effects == 0, "effects only when fed");
    ([terrain_time, water_time, units_time, effects_time], list.dropped())
}

/// Records the effects `pass` draws, when there are any. Returns the quads recorded.
fn effects_of<'t>(
    units: Option<&Models<'t>>,
    pass: view::effects::Pass,
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    scratch: (&mut [Vertex], &mut [u16]),
) -> u32 {
    let Some((effects, models)) = units.and_then(|u| Some((u.effects?, u.models))) else {
        return 0;
    };
    assert!(scratch.0.len() >= 4 && scratch.1.len() >= 6, "room for a quad");
    let recorded = effects.draw(pass, camera, (list, models), scratch);
    assert!(recorded == 0 || pass != view::effects::Pass::Shadows, "no particle among the shadows");
    recorded
}

/// A frame's ground: the terrain, textured when the terrains have textures.
fn draw_ground<'t>(
    (map, (colours, tints), (sets, _), camera, shared): StripInputs<'_, 't>,
    (vertices, indices, entries): view::scene::Scratch<'_>,
    list: &mut List<'_, '_, 't>,
) -> u32 {
    let recorded = if sets.iter().any(Option::is_some) {
        terrain_textured(
            map,
            (colours, tints, shared.water_seconds * view::water::WAVE_SPEED),
            sets,
            camera,
            list,
            (vertices, indices, entries),
        )
    } else {
        terrain(map, colours, camera, list, vertices, indices)
    };
    assert!(list.viewport().rows > 0, "a band with rows");
    assert!(recorded == 0 || list.draws() > 0, "recorded triangles are draws");
    recorded
}

/// The water terrain's frames (its texture set's pieces), none on a map without water.
fn water_frames<'t>(
    (_, _, (sets, _), _, shared): StripInputs<'_, 't>,
) -> &'t [render::raster::Texture<'t>] {
    let set = shared.water.and_then(|w| sets.get(usize::from(w)).copied().flatten());
    let frames = set.map_or(&[][..], |s| &s.pieces[..s.pieces.len().min(view::water::FRAMES_MAX)]);
    assert!(frames.len() <= view::water::FRAMES_MAX, "a bounded set");
    assert!(shared.water.is_some() || frames.is_empty(), "frames only with water");
    frames
}

/// A frame's open water over the sea floor: the water terrain's pieces are its frames.
fn draw_open_water<'t>(
    (map, _, (sets, _), camera, shared): StripInputs<'_, 't>,
    (vertices, indices, entries): view::scene::Scratch<'_>,
    list: &mut List<'_, '_, 't>,
) -> u32 {
    assert!(list.viewport().rows > 0, "a band with rows");
    assert!(vertices.len() >= QUAD_VERTICES_MAX && indices.len() >= QUAD_INDICES_MAX, "room");
    let water_set = shared.water.and_then(|w| sets.get(usize::from(w)).copied().flatten());
    let water = match (shared.water, water_set) {
        (Some(terrain), Some(set)) if !set.pieces.is_empty() => {
            let frames =
                u32::try_from(set.pieces.len().min(view::water::FRAMES_MAX)).expect("small");
            assert!(frames >= 1, "a set of frames");
            assert!(usize::from(terrain) < sets.len(), "the water terrain has a set");
            let water = view::water::Water {
                terrain,
                frames: &set.pieces[..frames as usize],
                table: view::water::offsets(frames),
                wave: shared.water_seconds * view::water::WAVE_SPEED,
                light: if shared.fog.is_empty() { None } else { Some(shared.fog) },
            };
            let quads =
                (&mut vertices[..QUAD_VERTICES_MAX], &mut indices[..QUAD_INDICES_MAX], entries);
            view::water::draw_water(map, &water, shared.water_phase, camera, list, quads)
        }
        _ => 0,
    };
    assert!(water == 0 || shared.water.is_some(), "water only on a map with water");
    water
}

/// The orthographic half-width at the nearest zoom (the top-down view's `800 × 0.008418`) and
/// at the farthest (four times it, the view the port starts with): the zoom level runs linearly
/// between them **[guess: the original's perspective camera moves instead, `notes/rendering.md`
/// 9.5]**.
const HALF_WIDTH_NEAR: f32 = 800.0 * 0.008_418;
const HALF_WIDTH_FAR: f32 = 4.0 * HALF_WIDTH_NEAR;
const _: () = assert!(HALF_WIDTH_NEAR < HALF_WIDTH_FAR, "far shows more");

/// The camera's zoom level, 0 nearest to 1 farthest: the perspective camera's own, or the
/// top-down camera's from its half-width.
pub fn zoom_of(camera: &Camera) -> f32 {
    assert!(camera.half_width > 0.0, "a view of some width");
    let zoom = match camera.lens {
        view::scene::Lens::Perspective { zoom } => zoom,
        view::scene::Lens::Orthographic => {
            (camera.half_width - HALF_WIDTH_NEAR) / (HALF_WIDTH_FAR - HALF_WIDTH_NEAR)
        }
    }
    .clamp(0.0, 1.0);
    assert!((0.0..=1.0).contains(&zoom), "a zoom level");
    assert!(zoom.is_finite(), "a number");
    zoom
}

/// Sets the camera to zoom level `zoom`: the perspective camera's pitch and offset
/// (`Camera::zoom_to`), or the top-down camera's half-width.
pub fn set_zoom(camera: &mut Camera, zoom: f32) {
    assert!((0.0..=1.0).contains(&zoom), "a zoom level");
    if let view::scene::Lens::Perspective { .. } = camera.lens {
        camera.zoom_to(zoom);
        let taken = camera.lens == view::scene::Lens::Perspective { zoom };
        assert!(taken, "the level taken in every mode");
        let kept = camera.zoom_mode == view::scene::ZoomMode::Isometric;
        assert!(kept || camera.pitch < 0.0, "looking down at every level");
        return;
    }
    camera.half_width = HALF_WIDTH_NEAR + (HALF_WIDTH_FAR - HALF_WIDTH_NEAR) * zoom;
    assert!(camera.half_width >= HALF_WIDTH_NEAR, "no nearer than nearest");
    assert!(camera.half_width <= HALF_WIDTH_FAR + 1.0e-3, "no farther than farthest");
}

/// The zoom keys' scan codes: `]` nearer (64d35e, its event's `+0xc` 0) and `[` farther (64d390).
const ZOOM_IN: u8 = 0x1b;
const ZOOM_OUT: u8 = 0x1a;

/// Moves the camera by the held keys and the mouse, as the original's scrolls do
/// (`view::steering`): the arrows step `KEY_STEP` a frame (the main game form binds them as
/// hot keys with a pressed event, raised every keyboard update while held: `UIForm::AddHotKey`
/// 1007001c), the cursor on the window's outermost pixel steps `EDGE_STEP` in a frame its
/// 25 ms poll fires (`turns.edge`, `crate::presses::EdgePoll`), both scaled by the zoom
/// and the slider setting and turned by the camera's yaw; `]` and `[` held zoom in and out
/// (`EEUIEHotKeyZoom`, bound by the game's form and the editor's). The
/// wheel's notches zoom a twentieth each (`zoom_by_wheel`), and the cursor's travel with the middle button held moves the camera the same way, `GRAB_STEP` a pixel, as
/// `EEUIEGrabScroll` does with the mouse's own movement. A mouse at `(-1, -1)` has not been
/// seen yet and does not scroll. `settings` are the side scroll's and the grab scroll's (which
/// the keys share), each its options slider over 100 (`crate::preferences`).
pub fn steer(
    camera: &mut Camera,
    (held, mouse, (width, height)): (&[u16], (i32, i32), (u32, u32)),
    turns: crate::hand::Turns,
    (limits, (side_setting, grab_setting)): (&crate::scroll::Limits<'_, '_>, (f32, f32)),
) -> bool {
    use platform::{KEY_DOWN, KEY_LEFT, KEY_RIGHT, KEY_UP};
    use view::steering::{EDGE_STEP, KEY_STEP, scroll_step};
    assert!(limits.side > 0.0);
    assert!(turns.notches.abs() <= crate::hand::NOTCHES_MAX, "a bounded turn");
    let mut zoom = view::steering::zoom_by_wheel(zoom_of(camera), turns.notches);
    let key = scroll_step(zoom, grab_setting, KEY_STEP);
    let (mut right, mut up) = (0.0f32, 0.0f32);
    for held_key in held {
        match *held_key {
            KEY_LEFT => right -= key,
            KEY_RIGHT => right += key,
            KEY_UP => up += key,
            KEY_DOWN => up -= key,
            key => match platform::scan_code(key) {
                Some(ZOOM_IN) => zoom = view::steering::zoom_by_key(zoom, true),
                Some(ZOOM_OUT) => zoom = view::steering::zoom_by_key(zoom, false),
                _ => {}
            },
        }
    }
    let edge = if turns.edge { scroll_step(zoom, side_setting, EDGE_STEP) } else { 0.0 };
    let (w, h) =
        (i32::try_from(width).unwrap_or(i32::MAX), i32::try_from(height).unwrap_or(i32::MAX));
    if mouse != (-1, -1) && (0..w).contains(&mouse.0) && (0..h).contains(&mouse.1) {
        let (across, along) = view::steering::edge_directions(mouse, (width, height));
        right += f32::from(across) * edge;
        up += f32::from(along) * edge;
    }
    assert!(right.abs() <= 3.0 * key.max(edge) && up.abs() <= 3.0 * key.max(edge), "bounded");
    let (grab_right, grab_up) = grab_travel(zoom, turns.grab, grab_setting);
    (right, up) = (right + grab_right, up + grab_up);
    set_zoom(camera, zoom);
    // Screen right and up on the ground, held inside the map (`crate::scroll`).
    let scrolled = crate::scroll::scroll(camera, (right, up), limits, (width, height));
    assert!(camera.half_width > 0.0);
    assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "over the map");
    scrolled
}

/// The grab scroll's move (right, up) in world units for the cursor's travel `(dx, dy)` in
/// pixels, right and down, at zoom `zoom` (`EEUIEGrabScroll::ProcessEvent` 005c8f00): the camera
/// follows the mouse, `scroll_step(zoom, setting, GRAB_STEP)` a pixel, up for a move up the
/// screen.
pub fn grab_travel(zoom: f32, (dx, dy): (i32, i32), setting: f32) -> (f32, f32) {
    use view::steering::{GRAB_STEP, scroll_step};
    let step = scroll_step(zoom, setting, GRAB_STEP);
    #[allow(clippy::cast_precision_loss, reason = "pixels of travel")]
    let (right, up) = (dx as f32 * step, -(dy as f32) * step);
    assert!(dx == 0 || (right > 0.0) == (dx > 0), "the camera follows the mouse across");
    assert!(dy == 0 || (up > 0.0) == (dy < 0), "and up the screen");
    (right, up)
}

/// A picture as it is read: width, height, `0xAARRGGBB` texels.
type Picture = (u32, u32, Vec<u32>);

/// The scenario's units as the scene draws them: each placed unit's model, by position in
/// `models`, and where it stands. A copy shares the files and the pictures, which keep their
/// places in memory, so that one with more classes (`crate::late_models`) leaves every parsed
/// model, skin and texture of the first as it was.
#[derive(Clone)]
pub struct Units {
    /// Each model file's bytes, by first use.
    pub files: Vec<std::sync::Arc<Vec<u8>>>,
    /// The loaded textures, as indices into `images`: by file name, and a graphic's texture's
    /// frames as `name#frame`.
    pub by_name: std::collections::BTreeMap<String, usize>,
    /// Each model node's materials' textures, as indices into `images`, by the node's name
    /// (its address and length in its file, as `UnitMeshes` keys nodes) and the material
    /// ([`skin_of`]).
    pub skins: std::collections::BTreeMap<(usize, usize, u32), usize>,
    /// The models with a material whose named texture was not found, as `model: texture`.
    pub missing: std::collections::BTreeSet<String>,
    /// Texture pictures: width, height, `0xAARRGGBB` texels.
    pub images: Vec<std::sync::Arc<Picture>>,
    /// Each picture's smaller mip levels, largest first.
    pub image_levels: Vec<std::sync::Arc<Vec<Picture>>>,
    /// How many of the largest levels every picture was asked to lose
    /// ([`Units::drop_mip_levels`]), for those loaded after.
    pub levels_dropped: u32,
    /// The classes whose graphic names a model: those a unit shows as more than its bar.
    pub drawable: std::collections::BTreeSet<u16>,
    /// Each placed unit: its model, and its tile's centre; and the scenario's unit ids of
    /// those placed from it, in the same order.
    pub placed: Vec<Placed>,
    pub ids: Vec<u32>,
    /// Each player's colour from the scenario.
    pub colours: Vec<[f32; 3]>,
    /// Each class seen: its model and its model scale.
    pub by_class: std::collections::BTreeMap<u16, (usize, f32)>,
    /// The classes drawn by an effect rather than their model: farms (`crate::farms`).
    pub farms: std::collections::BTreeSet<u16>,
    /// Each class's selection size (`dbobjects` `selection_size`, class `+0x464`), for those
    /// with one: the selection ring's scale (`view::rings`).
    pub selection_sizes: std::collections::BTreeMap<u16, f32>,
    /// The classes whose units turn with the camera ([`turns_with_camera`]).
    pub facing_camera: std::collections::BTreeSet<u16>,
    /// The graphics whose models are not drawn ([`modelless`]).
    pub modelless: std::collections::BTreeSet<i32>,
    /// The hiding classes (`dbobjects` `hides_units`, class `+0x618`), which F5's second mode
    /// shows through (`crate::see_through`).
    pub trees_of: std::collections::BTreeSet<u16>,
    /// The models of the graphics tech effects install on the loaded classes (`game::media`),
    /// by `dbgraphics` position: a unit draws its player's current graphic.
    pub by_graphic: std::collections::BTreeMap<i32, usize>,
    /// What each class casts on the ground (`crate::shadows`).
    pub shadow_classes: crate::shadows::Classes,
    /// The tiles trees stand on, remade by each [`live`].
    pub trees: std::sync::Arc<std::sync::Mutex<crate::shadows::Trees>>,
    /// F5's mode 1 across frames: the units' render flags (`crate::see_through`).
    pub mode_one: std::sync::Arc<std::sync::Mutex<crate::see_through::ModeOne>>,
    /// The morale gauge's texture (`view::markers`), an index into `images`.
    pub gauge_picture: Option<usize>,
    /// The selection rings' texture (`view::rings`), an index into `images`.
    pub ring_picture: Option<usize>,
    /// The clouds' texture (`view::clouds`), an index into `images`.
    pub cloud_picture: Option<usize>,
    /// The area effect outline's texture (`view::area_lines`), an index into `images`.
    pub area_picture: Option<usize>,
    /// The area effect templates by id (`dbareaeffect`), for the outline's reach.
    pub area_templates: Vec<game::effects::Area>,
    /// Each loaded class's scaffolding object (`dbobjects` `scaffolding_object`, class `+0x400`),
    /// for those with one whose model is loaded: what its foundation shows while it is built.
    pub scaffolds: std::collections::BTreeMap<u16, u16>,
    /// Each model's graphic's level-of-detail scale, by model (1.0 for one no graphic names).
    pub lod_scales: Vec<f32>,
    /// Each model's textures' mip bias, by model ([`model_looks`]).
    pub mip_biases: Vec<f32>,
    /// The most mip levels each graphic's texture may lose, by its base name ([`mip_limits`]).
    pub mip_limits: std::collections::BTreeMap<String, u32>,
    /// Each model's graphic's alpha reference, by model ([`model_looks`]).
    pub alpha_references: Vec<f32>,
    /// The models a graphic's animations draw with, by the graphic's own model, for those with
    /// any of their own ([`Units::animated`]).
    pub animations: Animations,
    /// Each model's moving parts at rest (`view::parts`), by model.
    pub moving: Vec<view::parts::Moving>,
    /// Each model's file and texture names, by model.
    pub model_names: Vec<(String, String)>,
    /// The order-dependent files' models (`game::models::Shared`): by a model loaded with the
    /// table order's map, the simulation's slot for its file and its model for each map.
    pub shared_models: std::collections::BTreeMap<usize, (u8, Vec<usize>)>,
    /// The variant the simulation recorded for each slot ([`Units::follow_loads`]).
    pub chosen: std::sync::Arc<[std::sync::atomic::AtomicU8; game::models::SHARED_MAX]>,
}

/// Each loaded model file parsed (all were checked on load).
pub fn models_of(units: &Units) -> Vec<model::Model<'_>> {
    let models: Vec<model::Model<'_>> = units
        .files
        .iter()
        .map(|bytes| model::Model::parse(bytes).expect("checked on load").0)
        .collect();
    assert_eq!(models.len(), units.files.len());
    assert!(models.iter().all(|m| m.lods() >= 1));
    models
}

/// How high each loaded class's health bar stands above its feet, in tiles: the height of its
/// graphic's status-bar point, carried through its 14 animations' models in slot order, the
/// graphic's own model for a slot with none (`LoadGraphicModels_004d29bc` calling
/// `FindPlayerColorMaterials_004d2f81` for each, `view::model::status_bar_walk`), times the
/// class's model scale, as `DrawHealthBar_0050af9b` scales it by the unit's
/// (`notes/rendering.md` 10.4). The point's sideways offset is zero but for a `status_bar` tag,
/// which no installed model has, and is not kept.
pub fn bar_heights(
    units: &Units,
    models: &[model::Model<'_>],
) -> std::collections::BTreeMap<u16, f32> {
    let heights: std::collections::BTreeMap<u16, f32> = units
        .by_class
        .iter()
        .filter_map(|(class, (index, scale))| {
            let own = models.get(*index)?;
            let s = if *scale > 0.0 { *scale } else { 1.0 };
            let mut point = [0.0f32; 3];
            match units.animations.get(index) {
                Some(slots) => {
                    for slot in slots {
                        let model = models.get(*slot).unwrap_or(own);
                        view::model::status_bar_walk(model, &mut point);
                    }
                }
                // Every slot walks the graphic's own model, which a second walk leaves as the
                // first did.
                None => {
                    view::model::status_bar_walk(own, &mut point);
                }
            }
            let height = point[2] * s;
            height.is_finite().then_some((*class, height))
        })
        .collect();
    assert!(heights.len() <= units.by_class.len(), "a height for a class at most");
    assert!(heights.keys().all(|c| units.by_class.contains_key(c)), "loaded classes only");
    assert!(heights.values().all(|h| h.is_finite()), "heights are numbers");
    heights
}

/// The classes of `table` whose graphic names a model ([`Units::drawable`]).
fn drawable(
    table: &db::Table<'_>,
    model_paths: &[GraphicNames],
) -> std::collections::BTreeSet<u16> {
    let names_one = |class: &u16| {
        let row = table.record(u32::from(*class)).and_then(db::generated::dbobjects::Row::new);
        let graphic = row.and_then(|r| usize::try_from(r.graphic()).ok());
        graphic.and_then(|g| model_paths.get(g)).is_some_and(|n| !n.base.0.is_empty())
    };
    let count = u16::try_from(table.count()).unwrap_or(u16::MAX);
    let last = count.min(u16::try_from(game::classes::CLASS_COUNT_MAX).unwrap_or(u16::MAX));
    let found: std::collections::BTreeSet<u16> = (0..last).filter(names_one).collect();
    assert!(found.len() <= table.count() as usize, "a class at most once");
    assert!(found.iter().all(|c| usize::from(*c) < game::classes::CLASS_COUNT_MAX), "classes");
    found
}

/// The classes the rules themselves make from another, no table saying so: an Airport's three
/// runway pieces (`game::runway_pieces`, `PlaceAirportPieces`), and the citizen of the other sex,
/// which the draw as one is trained may choose (`game::units::FEMALE_CITIZEN`).
const NAMED: [(u16, u16); 3] = [
    (game::runway_ground::AIRPORT, game::runway_pieces::RUNWAY_PIECE),
    (game::units::CITIZEN, game::units::FEMALE_CITIZEN),
    (game::units::FEMALE_CITIZEN, game::units::CITIZEN),
];

/// What a unit of one class leaves or turns into, as pairs of classes: the debris a building
/// leaves as it dies (`dbobjects` `debris_object`, `game::debris`), what one that bursts makes
/// (`explosion_object`), the object a tech's
/// effect makes of every unit of another (`dbeffects` `target_object`: `game::research`'s
/// conversions, as a Settlement's, and the next building a full garrison makes), and what the
/// rules make by its name ([`NAMED`]). With what `dbtechtree` says is produced, the scenario's
/// own ([`waiting_classes`]) and the calamities' objects, that is every way a unit is made:
/// each caller of `World::spawn_as` and each write of `Unit::class` was read (2026-12-20).
fn led_to(db: &std::path::Path, table: &db::Table<'_>) -> Vec<(u16, u16)> {
    let pair = |from: i32, to: i32| Some((u16::try_from(from).ok()?, u16::try_from(to).ok()?));
    let rows = (0..table.count()).filter_map(|n| table.record(n).map(|record| (n, record)));
    let left = rows.filter_map(|(n, record)| {
        let row = db::generated::dbobjects::Row::new(record)?;
        let from = i32::try_from(n).ok()?;
        Some([pair(from, row.debris_object()), pair(from, row.explosion_object())])
    });
    let left = left.flatten().flatten();
    let file = std::fs::read(db.join("dbeffects.dat")).unwrap_or_default();
    let mut effects = vec![game::effects::Effect::default(); game::effects::EFFECT_COUNT_MAX];
    let count = game::effects::load_effects(&file, &mut effects).map_or(0, |c| c as usize);
    let turned = effects[..count].iter().filter_map(|e| pair(e.object, e.target_object));
    let pairs: Vec<(u16, u16)> = left
        .chain(turned)
        .chain(NAMED)
        .filter(|(from, to)| *from > 0 && *to > 0 && from != to)
        .collect();
    assert!(count <= effects.len(), "effects of the storage");
    assert!(pairs.iter().all(|(from, to)| *from > 0 && *to > 0), "classes");
    pairs
}

/// The classes a game may show that none of its units is yet, beside the `loaded` ones: what
/// the loaded classes make (each tech one of them produces, `dbtechtree` `producers`: the
/// buildings a citizen lays, the units a building trains), what those make in turn (the units
/// of a building not laid yet) and so on to the end, what else a class leads to ([`led_to`]),
/// the calamities' own objects (`dbcalamity` `calamity_object`: the storms, the Volcano), the
/// construction objects a waiting
/// foundation shows (`game::models::construction_object`, `FUN_0062c5c3`), and each such
/// building's scaffolding (`dbobjects` `scaffolding_object`, class `+0x400`), which a
/// foundation being built shows (`FillRenderRecord_00502622`). Reported in play (2026-11-28):
/// a citizen's granary in a random map had no model to draw, built or being built.
fn buildable(
    db: &std::path::Path,
    loaded: &std::collections::BTreeMap<u16, (usize, f32)>,
    table: &db::Table<'_>,
) -> Vec<u16> {
    const CONSTRUCTION: [u16; 5] = [306, 307, 310, 360, 717];
    let tree = std::fs::read(db.join("dbtechtree.dat")).unwrap_or_default();
    let mut techs = vec![game::techs::Tech::default(); game::techs::TECH_COUNT_MAX];
    let count = game::techs::load(&tree, &mut techs).map_or(0, |c| c as usize);
    let mut found: std::collections::BTreeSet<u16> = CONSTRUCTION.into_iter().collect();
    let bytes = std::fs::read(db.join("dbcalamity.dat")).unwrap_or_default();
    let storms = db::Table::parse(&bytes, db::generated::dbcalamity::RECORD_BYTES).ok();
    let rows = storms.iter().flat_map(|t| (0..t.count()).filter_map(|n| t.record(n)));
    let storms = rows.filter_map(db::generated::dbcalamity::Row::new);
    let storms = storms.filter_map(|row| u16::try_from(row.calamity_object()).ok());
    found.extend(storms.filter(|class| *class > 0));
    found.insert(game::forest_areas::EAGLE); // Made over the forests (`game::forest_areas`).
    let links = led_to(db, table);
    // Each round adds what the last round's classes make; a class joins once, so the rounds end.
    let mut makers: Vec<u16> = loaded.keys().copied().collect();
    for _ in 0..game::techs::TECH_COUNT_MAX {
        let made: std::collections::BTreeSet<u16> = techs[..count]
            .iter()
            .filter(|tech| makers.iter().any(|class| tech.produced_by(*class)))
            .filter_map(|tech| u16::try_from(tech.object).ok())
            .chain(links.iter().filter(|(from, _)| makers.contains(from)).map(|(_, to)| *to))
            .filter(|class| !found.contains(class) && !loaded.contains_key(class))
            .collect();
        if made.is_empty() {
            break;
        }
        found.extend(&made);
        makers = made.into_iter().collect();
    }
    let scaffolds: Vec<u16> = found
        .iter()
        .chain(loaded.keys())
        .filter_map(|c| table.record(u32::from(*c)).and_then(db::generated::dbobjects::Row::new))
        .filter_map(|row| u16::try_from(row.scaffolding_object()).ok().filter(|s| *s > 0))
        .collect();
    found.extend(scaffolds);
    let fits =
        |c: &u16| usize::from(*c) < game::classes::CLASS_COUNT_MAX && u32::from(*c) < table.count();
    let found: Vec<u16> =
        found.into_iter().filter(|c| !loaded.contains_key(c) && fits(c)).collect();
    assert!(count <= techs.len(), "techs of the storage");
    assert!(found.iter().all(|c| !loaded.contains_key(c)), "only classes not loaded yet");
    found
}

/// Each loaded class's model bounding box, frame 0's times the class's model scale, for picking
/// a unit by its body (`select::Selection::pick_boxes`); a model without a stored box (a legacy
/// one) or with an empty one is left out.
pub fn pick_boxes(
    units: &Units,
    models: &[model::Model<'_>],
) -> std::collections::BTreeMap<u16, [[f32; 3]; 2]> {
    let boxes: std::collections::BTreeMap<u16, [[f32; 3]; 2]> = units
        .by_class
        .iter()
        .filter_map(|(class, (index, scale))| {
            let found = models.get(*index).filter(|m| m.frames > 0)?;
            let [least, most] = found.bounds(0)?;
            let s = if *scale > 0.0 { *scale } else { 1.0 };
            let scaled = [least.map(|v| v * s), most.map(|v| v * s)];
            let finite = scaled.iter().flatten().all(|v| v.is_finite());
            let upright = (0..3).all(|k| scaled[0][k] <= scaled[1][k]);
            (finite && upright && scaled[1][2] > scaled[0][2]).then_some((*class, scaled))
        })
        .collect();
    assert!(boxes.len() <= units.by_class.len(), "a box for a class at most");
    assert!(boxes.values().all(|[l, m]| l[2] < m[2]), "boxes with a height");
    boxes
}

/// Every class's selection size (`dbobjects` `selection_size`), for the classes that have one:
/// the class's `+0x464`, which a unit's render record takes as its ring scale (`+0xec`,
/// 00502c49) and a class without one (0) draws no ring.
pub(crate) fn selection_sizes(table: &db::Table<'_>) -> std::collections::BTreeMap<u16, f32> {
    let sizes: std::collections::BTreeMap<u16, f32> = (0..table.count())
        .filter_map(|class| {
            let row = table.record(class).and_then(db::generated::dbobjects::Row::new)?;
            let size = row.selection_size();
            let class = u16::try_from(class).ok()?;
            (size.is_finite() && size > 0.0).then_some((class, size))
        })
        .collect();
    assert!(sizes.len() <= table.count() as usize, "a size a class at most");
    assert!(sizes.values().all(|s| *s > 0.0), "only classes with a ring");
    sizes
}

/// A graphic's animations (`graphic+0x274` on, fourteen).
const GRAPHIC_ANIMATIONS: usize = 14;

/// A model file's base name and its texture's; either may be empty.
type Skinned = (String, String);

/// Each `dbgraphics` graphic's model and texture, and those each animation draws with, from the
/// databases in `db`: `Units::graphic_named` loads them.
pub(crate) fn graphic_names(db: &std::path::Path) -> Result<Vec<GraphicNames>, String> {
    let graphics_bytes =
        std::fs::read(db.join("dbgraphics.dat")).map_err(|e| format!("dbgraphics: {e}"))?;
    let mut graphics: Vec<GraphicNames> = Vec::new();
    let (mut models, mut textures) = (0usize, 0usize);
    db::variable::frame("dbgraphics.dat", &graphics_bytes, &mut |piece| {
        if piece.kind == "graphic_model" {
            let base = (base(piece.record.bytes), String::new());
            graphics.push(GraphicNames { base, ..GraphicNames::default() });
            (models, textures) = (0, 0);
            return;
        }
        let Some(last) = graphics.last_mut() else { return };
        match piece.kind {
            "graphic_texture" => last.base.1 = base(piece.record.bytes),
            "graphic_animation_model" => {
                if let Some(own) = last.animations.get_mut(models) {
                    own.0 = base(piece.record.bytes);
                }
                models += 1;
            }
            "graphic_animation_texture" => {
                if let Some(own) = last.animations.get_mut(textures) {
                    own.1 = base(piece.record.bytes);
                }
                textures += 1;
            }
            _ => {}
        }
    })
    .map_err(|e| format!("dbgraphics: {e:?}"))?;
    assert!(models <= GRAPHIC_ANIMATIONS && textures <= GRAPHIC_ANIMATIONS, "an animation each");
    Ok(graphics)
}

/// One graphic's files: its model and texture, and each animation's, empty where the animation
/// draws with the graphic's own (`LoadGraphicModels_004d29bc`).
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct GraphicNames {
    base: Skinned,
    animations: [Skinned; GRAPHIC_ANIMATIONS],
}

impl GraphicNames {
    /// The model and the texture graphic animation `animation` draws, the graphic's own where it
    /// names none.
    pub(crate) fn of(&self, animation: usize) -> (&str, &str) {
        assert!(animation < GRAPHIC_ANIMATIONS, "one of the graphic's animations");
        let own = &self.animations[animation];
        let model = if own.0.is_empty() { &self.base.0 } else { &own.0 };
        let texture = if own.1.is_empty() { &self.base.1 } else { &own.1 };
        (model, texture)
    }
}

/// The models and graphics loaded while the units are placed, by name.
type Loaded = (
    std::collections::BTreeMap<Skinned, usize>,
    std::collections::BTreeMap<GraphicNames, Option<usize>>,
);

/// Each loaded class's scaffolding object (`dbobjects`), where that has a model too.
fn scaffolds_of(
    table: &db::Table<'_>,
    by_class: &std::collections::BTreeMap<u16, (usize, f32)>,
) -> std::collections::BTreeMap<u16, u16> {
    let row_of =
        |class: u16| table.record(u32::from(class)).and_then(db::generated::dbobjects::Row::new);
    let scaffolds: std::collections::BTreeMap<u16, u16> = (by_class.keys())
        .filter_map(|c| Some((*c, u16::try_from(row_of(*c)?.scaffolding_object()).ok()?)))
        .filter(|(_, scaffold)| *scaffold > 0 && by_class.contains_key(scaffold))
        .collect();
    assert!(scaffolds.len() <= by_class.len(), "a scaffold a class at most");
    assert!(scaffolds.keys().all(|c| by_class.contains_key(c)), "for loaded classes");
    scaffolds
}

/// The most mip levels each graphic's textures may lose to `MIP Levels to Drop`, by base name:
/// `LoadGraphicModels_004d29bc` drops the option's count plus the record's own (0 in every
/// record), but at most the record's `+0x2c4`: 10 to 12, or 0 for the rubble, a few ships and
/// people and the late epochs' effects, which so stay sharp. The textures are kept by name, so
/// the first graphic to name one settles it.
fn mip_limits(db: &std::path::Path) -> std::collections::BTreeMap<String, u32> {
    let bytes = std::fs::read(db.join("dbgraphics.dat")).unwrap_or_default();
    let mut limits = std::collections::BTreeMap::new();
    let mut names: Vec<String> = Vec::new();
    let framed = db::variable::frame("dbgraphics.dat", &bytes, &mut |piece| match piece.kind {
        "graphic_texture" | "graphic_animation_texture" => names.push(base(piece.record.bytes)),
        "graphic" => {
            let row = db::generated::dbgraphics_graphic::Row::new(piece.record);
            let limit = row.and_then(|r| u32::try_from(r.mip_levels_dropped_maximum()).ok());
            for name in names.drain(..).filter(|n| !n.is_empty()) {
                limits.entry(name).or_insert(limit.unwrap_or(0));
            }
        }
        _ => {}
    });
    assert!(framed.is_err() || names.is_empty(), "each graphic's block follows its names");
    assert!(limits.keys().all(|n| !n.contains(['\\', '/'])), "base names");
    limits
}

/// Each loaded model's level-of-detail scale: the `dbgraphics` `level_of_detail_scale` of the
/// first graphic that names it, through a class's graphic or an installed one (`by_graphic`);
/// 1.0 for a model no graphic names. `FUN_004d1f6a` copies it to the graphic's `+0x2fc`, which
/// the object draw `FUN_0050b4ac` scales by the model detail option. Beside them, each model's
/// textures' mip bias, likewise: that graphic's `texture_mipmap_bias`, 0 without one
/// (`view::model::sharpened`); and its alpha reference (`view::model::tested`), the graphic's
/// `alpha_test_reference_percent` over 100 (`+0x300`), 0 without one.
fn model_looks(db: &std::path::Path, units: &Units, table: &db::Table<'_>) -> Vec<(f32, f32, f32)> {
    let mut looks: Vec<(f32, f32, f32)> = Vec::new();
    if let Ok(bytes) = std::fs::read(db.join("dbgraphics.dat")) {
        let _ = db::variable::frame("dbgraphics.dat", &bytes, &mut |piece| {
            if piece.kind == "graphic"
                && let Some(row) = db::generated::dbgraphics_graphic::Row::new(piece.record)
            {
                let percent = row.alpha_test_reference_percent().clamp(0, 100);
                #[allow(clippy::cast_precision_loss, reason = "a percentage")]
                let reference = percent as f32 * 0.01;
                looks.push((row.level_of_detail_scale(), row.texture_mipmap_bias(), reference));
            }
        });
    }
    let mut found = vec![None::<(f32, f32, f32)>; units.files.len()];
    let named = units.by_class.iter().filter_map(|(class, (model, _))| {
        let row = table.record(u32::from(*class)).and_then(db::generated::dbobjects::Row::new)?;
        Some((*model, usize::try_from(row.graphic()).ok()?))
    });
    let installed =
        units.by_graphic.iter().filter_map(|(g, m)| Some((*m, usize::try_from(*g).ok()?)));
    for (model, graphic) in named.chain(installed) {
        let look = looks.get(graphic).copied();
        let look = look.filter(|(scale, bias, _)| scale.is_finite() && bias.abs() < 8.0);
        if let Some(slot) = found.get_mut(model).filter(|slot| slot.is_none()) {
            *slot = look;
        }
    }
    for (model, drawn) in &units.animations {
        for own in drawn {
            found[*own] = found[*own].or(found[*model]);
        }
    }
    let made: Vec<_> = found.into_iter().map(|s| s.unwrap_or((1.0, 0.0, 0.0))).collect();
    assert_eq!(made.len(), units.files.len(), "a look a model");
    assert!(made.iter().all(|l| l.0.is_finite() && l.1.is_finite()), "numbers");
    assert!(made.iter().all(|l| (0.0..=1.0).contains(&l.2)), "a share");
    made
}

/// Whether units of the class in `row` are drawn turned with the camera rather than by their
/// own facing (`view::scene::Camera::object_yaw`): a class that faces the camera (`dbobjects`
/// `faces_camera`, class `+0x5fa`: nearly every building, mine and ambient object), and a tree
/// (resource type 3, class `+0x619`), which the original draws among the buildings with the
/// camera's turn whatever its flag (`DrawBuildingsAndObjects_0050b235`).
pub(crate) fn turns_with_camera(row: &db::generated::dbobjects::Row<'_>) -> bool {
    let tree = row.resource_type() == 3;
    let turns = row.faces_camera() || tree;
    assert!(turns || !row.faces_camera(), "the flag turns it");
    assert!(turns || !tree, "a tree turns");
    turns
}

/// The graphics whose model is not drawn (`dbgraphics` `draws_model`, graphic `+0x4bf`, which
/// `DrawRenderRecord_0050b4ac` asks of a unit's current graphic and of its scaffold's): the two
/// storms' and the Volcano's, whose effects draw them, the Farm's, the runways' and the
/// scaffoldings' of the first epochs. Only trees are drawn without asking
/// (`DrawObjectModel_0050ae59`), and no tree's graphic is among them.
fn modelless(db: &std::path::Path) -> std::collections::BTreeSet<i32> {
    let bytes = std::fs::read(db.join("dbgraphics.dat")).unwrap_or_default();
    let mut hidden = std::collections::BTreeSet::new();
    let mut graphic = 0i32;
    let framed = db::variable::frame("dbgraphics.dat", &bytes, &mut |piece| {
        if piece.kind == "graphic" {
            let row = db::generated::dbgraphics_graphic::Row::new(piece.record);
            if row.is_some_and(|row| !row.draws_model()) {
                hidden.insert(graphic);
            }
            graphic += 1;
        }
    });
    if framed.is_err() {
        return std::collections::BTreeSet::new();
    }
    assert!(graphic > 0, "a table of graphics");
    assert!(hidden.iter().all(|g| *g >= 0), "positions count from 0");
    assert!(hidden.iter().all(|g| *g < graphic), "graphics of the table");
    assert!(i32::try_from(hidden.len()).is_ok_and(|n| n <= graphic), "each at most once");
    hidden
}

/// The classes of `table` whose units turn with the camera ([`turns_with_camera`]).
pub(crate) fn facing_camera(table: &db::Table<'_>) -> std::collections::BTreeSet<u16> {
    let classes: std::collections::BTreeSet<u16> = (0..table.count())
        .filter_map(|class| {
            let row = table.record(class).and_then(db::generated::dbobjects::Row::new)?;
            let class = u16::try_from(class).ok()?;
            turns_with_camera(&row).then_some(class)
        })
        .collect();
    assert!(classes.len() <= table.count() as usize, "a class at most once");
    classes
}

/// The classes of `table` that can hide a unit, the trees and most buildings (`dbobjects`
/// `hides_units`, copied to class `+0x618`).
pub(crate) fn trees_of(table: &db::Table<'_>) -> std::collections::BTreeSet<u16> {
    let classes: std::collections::BTreeSet<u16> = (0..table.count())
        .filter_map(|class| {
            let row = table.record(class).and_then(db::generated::dbobjects::Row::new)?;
            row.hides_units().then_some(u16::try_from(class).ok()?)
        })
        .collect();
    assert!(classes.len() <= table.count() as usize, "a class at most once");
    classes
}

/// The pictures as textures, indexed as `Units::by_name` gives them.
pub fn textures_of<'a>(
    units: &'a Units,
    levels: &'a [Vec<render::raster::Texture<'a>>],
) -> Vec<render::raster::Texture<'a>> {
    let images: Vec<render::raster::Texture<'_>> = units
        .images
        .iter()
        .enumerate()
        .map(|(n, picture)| render::raster::Texture {
            width: picture.0,
            height: picture.1,
            texels: &picture.2,
            levels: levels.get(n).map_or(&[], Vec::as_slice),
        })
        .collect();
    assert_eq!(images.len(), units.images.len());
    assert!(images.iter().all(|i| i.width > 0 && i.height > 0));
    assert!(images.iter().all(|i| i.levels.iter().all(|l| l.width <= i.width)), "levels shrink");
    images
}

/// Each picture's smaller mip levels as the renderer takes them, for [`textures_of`].
pub fn image_level_textures(units: &Units) -> Vec<Vec<render::raster::Texture<'_>>> {
    let made: Vec<Vec<render::raster::Texture<'_>>> = units
        .image_levels
        .iter()
        .map(|levels| {
            levels
                .iter()
                .map(|(width, height, texels)| render::raster::Texture {
                    width: *width,
                    height: *height,
                    texels,
                    levels: &[],
                })
                .collect()
        })
        .collect();
    assert_eq!(made.len(), units.images.len(), "levels for each picture");
    assert!(made.iter().all(|l| l.len() < 12), "at most eleven smaller levels");
    assert!(made.iter().flatten().all(|t| t.texels.len() == (t.width * t.height) as usize));
    made
}

/// An `.sst`'s first frame's smaller mip levels (from level 1), as `0xAARRGGBB` texels.
pub(crate) fn picture_levels(path: &std::path::Path) -> Vec<(u32, u32, Vec<u32>)> {
    let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
    let Ok(sst) = texture::Sst::parse(&bytes) else { return Vec::new() };
    let levels: Vec<(u32, u32, Vec<u32>)> =
        (1..sst.levels.min(12)).map(|l| pixels_of(&sst.image(0, l))).collect();
    assert!(levels.len() < 12, "a bounded list");
    assert!(levels.windows(2).all(|w| w[1].0 <= w[0].0), "each smaller than the last");
    assert!(levels.iter().all(|(w, h, t)| t.len() == (w * h) as usize), "whole levels");
    levels
}

/// The mip levels a graphic's texture loses as it loads, for the pictures read alone: the
/// option's count, held to each graphic's own limit ([`mip_limits`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drops {
    count: u32,
    limits: std::collections::BTreeMap<String, u32>,
}

impl Drops {
    /// `count` levels dropped (`MIP Levels to Drop`) from the user's files under `root`.
    pub fn new(root: &std::path::Path, count: u32) -> Drops {
        let limits = if count == 0 {
            std::collections::BTreeMap::new()
        } else {
            mip_limits(&root.join("game/data/db"))
        };
        assert!(count > 0 || limits.is_empty(), "nothing read for nothing");
        Drops { count, limits }
    }

    /// The levels the graphic texture `name` (a base name) loses.
    pub fn of(&self, name: &str) -> u32 {
        let dropped = self.limits.get(name).copied().unwrap_or(self.count).min(self.count);
        assert!(dropped <= self.count, "the option's at most");
        dropped
    }
}

/// [`picture`] with its `dropped` largest levels left out, as far as the file has smaller ones.
pub(crate) fn picture_below(path: &std::path::Path, dropped: u32) -> Option<(u32, u32, Vec<u32>)> {
    if dropped == 0 {
        return picture(path);
    }
    let bytes = std::fs::read(path).ok()?;
    let sst = texture::Sst::parse(&bytes).ok()?;
    let kept = pixels_of(&sst.image(0, dropped.min(sst.levels.saturating_sub(1))));
    assert!(kept.0 > 0 && kept.1 > 0, "a picture with texels");
    assert_eq!(kept.2.len(), (kept.0 * kept.1) as usize, "a whole picture");
    Some(kept)
}

/// Reads an `.sst`'s first frame at full size as `0xAARRGGBB` texels.
pub(crate) fn picture(path: &std::path::Path) -> Option<(u32, u32, Vec<u32>)> {
    let bytes = std::fs::read(path).ok()?;
    let sst = texture::Sst::parse(&bytes).ok()?;
    let picture = pixels_of(&sst.image(0, 0));
    assert!(picture.0 > 0 && picture.1 > 0, "parse checked the sizes");
    assert_eq!(picture.0, sst.width, "the top level");
    Some(picture)
}

/// Every frame of an `.sst` at full size, as [`picture`] reads the first (a bounded list).
pub(crate) fn pictures(path: &std::path::Path) -> Vec<(u32, u32, Vec<u32>)> {
    pictures_below(path, 0)
}

/// [`pictures`] with the `dropped` largest levels left out, as [`picture_below`].
pub(crate) fn pictures_below(path: &std::path::Path, dropped: u32) -> Vec<(u32, u32, Vec<u32>)> {
    let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
    let Ok(sst) = texture::Sst::parse(&bytes) else { return Vec::new() };
    let frames: Vec<(u32, u32, Vec<u32>)> = (0..sst.frames.min(64))
        .map(|frame| {
            let image = sst.image(frame, dropped.min(sst.levels.saturating_sub(1)));
            let texels: Vec<u32> = (0..image.height)
                .flat_map(|y| (0..image.width).map(move |x| (x, y)))
                .map(|(x, y)| u32::from_be_bytes(image.rgba(x, y)).rotate_right(8))
                .collect();
            (image.width, image.height, texels)
        })
        .collect();
    assert!(frames.len() <= 64, "a bounded list");
    assert!(frames.iter().all(|(w, h, t)| t.len() == (w * h) as usize), "whole frames");
    frames
}

/// The file name a game path names: its last part, lower case.
pub(crate) fn base(path: &[u8]) -> String {
    let text = String::from_utf8_lossy(path);
    let name = text
        .split('\0')
        .next()
        .unwrap_or("")
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    assert!(!name.contains(['\\', '/']));
    assert!(!name.contains('\0'), "names end at the first NUL");
    name
}

impl Units {
    /// The scenario's units on the map, each with its class's model (`dbobjects` graphic, then
    /// `dbgraphics` model) and that model's materials' textures, from the user's files.
    /// [`Units::load`] from the scenario file at `path`.
    pub fn from_path(root: &std::path::Path, path: &str) -> Result<Units, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        assert!(!path.is_empty(), "a path was given");
        Units::load(root, &bytes)
    }

    /// [`Units::from_path`], with the models of the classes in `extra` loaded besides (the
    /// classes the scenario editor may place).
    pub fn from_path_with(
        root: &std::path::Path,
        path: &str,
        extra: &[u16],
    ) -> Result<Units, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        assert!(!path.is_empty(), "a path was given");
        let (found_units, colours, looks) = scenario_units(&bytes)?;
        let mut units = Units::placing(root, found_units, colours, extra)?;
        units.pose(&looks);
        assert!(
            units.by_class.values().all(|(model, _)| *model < units.files.len()),
            "every class points at a loaded model"
        );
        Ok(units)
    }

    /// Loads the models of `classes` not loaded yet (`dbobjects` graphic, then `dbgraphics`
    /// model), by class.
    fn add_classes(
        &mut self,
        root: &std::path::Path,
        (table, model_paths): (&db::Table<'_>, &[GraphicNames]),
        classes: &[u16],
        loaded: &mut Loaded,
    ) {
        let before = self.by_class.len();
        for class in classes {
            if self.by_class.contains_key(class) {
                continue;
            }
            let row = table.record(u32::from(*class)).and_then(db::generated::dbobjects::Row::new);
            let name = row
                .and_then(|r| usize::try_from(r.graphic()).ok())
                .and_then(|g| model_paths.get(g))
                .filter(|n| !n.base.0.is_empty());
            let scale = row.map_or(1.0, |r| r.model_scale());
            if let Some(model) = name.and_then(|n| self.graphic_named(root, n, loaded)) {
                self.by_class.insert(*class, (model, scale));
            }
        }
        assert!(self.by_class.len() >= before, "classes are only added");
        assert!(self.by_class.len() <= before + classes.len(), "one each at most");
        assert!(
            classes.iter().all(|c| usize::from(*c) < game::classes::CLASS_COUNT_MAX),
            "classes"
        );
        assert!(self.by_class.values().all(|(m, _)| *m < self.files.len()), "loaded models");
    }

    /// Loads the models of the projectiles the loaded classes fire (`projectile_object`), for
    /// shots in flight, by projectile class.
    fn add_projectiles(
        &mut self,
        root: &std::path::Path,
        (table, model_paths): (&db::Table<'_>, &[GraphicNames]),
        loaded: &mut Loaded,
    ) {
        let row_of = |class: u32| table.record(class).and_then(db::generated::dbobjects::Row::new);
        let fired: Vec<u32> = self
            .by_class
            .keys()
            .filter_map(|c| row_of(u32::from(*c)))
            .filter_map(|r| u32::try_from(r.projectile_object()).ok().filter(|p| *p > 0))
            .collect();
        let before = self.by_class.len();
        for class in fired {
            if u16::try_from(class).is_ok_and(|c| self.by_class.contains_key(&c)) {
                continue;
            }
            let row = row_of(class);
            let name = row
                .and_then(|r| usize::try_from(r.graphic()).ok())
                .and_then(|g| model_paths.get(g))
                .filter(|n| !n.base.0.is_empty());
            let scale = row.map_or(1.0, |r| r.model_scale());
            let Some(model) = name.and_then(|n| self.graphic_named(root, n, loaded)) else {
                continue;
            };
            if let Ok(class) = u16::try_from(class) {
                self.by_class.insert(class, (model, scale));
            }
        }
        assert!(self.by_class.len() >= before, "projectiles are only added");
        assert!(self.by_class.values().all(|(m, _)| *m < self.files.len()), "loaded models");
    }

    /// Loads the models of the graphics tech effects install on the loaded classes (effect kind
    /// 6, `game::media`), by graphic, so a unit can be drawn with its player's current graphic.
    fn add_installed(
        &mut self,
        root: &std::path::Path,
        model_paths: &[GraphicNames],
        loaded: &mut Loaded,
    ) {
        let file = std::fs::read(root.join("game/data/db/dbeffects.dat")).unwrap_or_default();
        let mut effects = vec![game::effects::Effect::default(); game::effects::EFFECT_COUNT_MAX];
        if game::effects::load_effects(&file, &mut effects).is_err() {
            return;
        }
        let ours = |e: &&game::effects::Effect| {
            u16::try_from(e.object).is_ok_and(|c| self.by_class.contains_key(&c))
        };
        let installed: std::collections::BTreeSet<i32> = effects
            .iter()
            .filter(ours)
            .filter_map(|e| game::media::installed_graphics(std::slice::from_ref(e)).next())
            .collect();
        let installed: Vec<i32> =
            installed.into_iter().filter(|g| !self.by_graphic.contains_key(g)).collect();
        for graphic in installed {
            let name = usize::try_from(graphic).ok().and_then(|g| model_paths.get(g));
            let Some(name) = name.filter(|n| !n.base.0.is_empty()) else { continue };
            if let Some(model) = self.graphic_named(root, name, loaded) {
                self.by_graphic.insert(graphic, model);
            }
        }
        assert!(self.by_graphic.values().all(|m| *m < self.files.len()), "loaded models");
        assert!(self.by_graphic.keys().all(|g| *g > 0), "graphics effects name");
    }

    pub fn load(root: &std::path::Path, scenario_bytes: &[u8]) -> Result<Units, String> {
        let (found_units, colours, looks) = scenario_units(scenario_bytes)?;
        let waiting = waiting_classes(scenario_bytes)?;
        let mut units = Units::placing(root, found_units, colours, &waiting)?;
        units.pose(&looks);
        assert!(units.colours.len() == 17, "a colour per slot");
        assert!(units.placed.len() == units.ids.len(), "an id per placed unit");
        assert!(units.placed.iter().all(|p| p.model < units.files.len()), "placed with models");
        Ok(units)
    }

    /// The units of a generated game (`crate::skirmish`), facing north, with the players'
    /// colours, and the models of the classes the computer players build (`Roster`) besides.
    pub fn generated(
        root: &std::path::Path,
        skirmish: &crate::skirmish::Skirmish,
    ) -> Result<Units, String> {
        const NORTH: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let found: Vec<(u32, u8, u32, u32, [f32; 9], u32)> = (0u32..)
            .zip(&skirmish.map.units)
            .map(|(id, unit)| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "tiles")]
                let (tx, ty) = (unit.x.max(0.0) as u32, unit.y.max(0.0) as u32);
                (u32::from(unit.class), unit.owner, tx, ty, NORTH, id)
            })
            .collect();
        let mut colours = vec![[1.0f32; 3]; 17];
        for (slot, player) in colours.iter_mut().skip(1).zip(&skirmish.players) {
            *slot = player.colour;
        }
        let objects = std::fs::read(root.join("game/data/db/dbobjects.dat"))
            .map_err(|e| format!("dbobjects: {e}"))?;
        let roster = game::computer::Roster::named(&objects)?;
        let mut extra = vec![roster.citizen, roster.town_center];
        extra.extend(
            roster
                .house
                .into_iter()
                .chain(roster.barracks)
                .chain(roster.soldiers.into_iter().flatten()),
        );
        let units = Units::placing(root, found, colours, &extra)?;
        assert_eq!(units.colours.len(), 17, "a colour per slot");
        assert!(units.placed.len() <= skirmish.map.units.len(), "a placed unit per unit at most");
        assert!(
            skirmish.map.units.iter().all(|u| usize::from(u.owner) < units.colours.len()),
            "every owner has a colour"
        );
        Ok(units)
    }

    /// No units yet of the classes in `table`, in the players' `colours`.
    fn bare(root: &std::path::Path, colours: Vec<[f32; 3]>, table: &db::Table<'_>) -> Units {
        let units = Units {
            colours,
            files: Vec::new(),
            by_name: std::collections::BTreeMap::new(),
            skins: std::collections::BTreeMap::new(),
            missing: std::collections::BTreeSet::new(),
            images: Vec::new(),
            image_levels: Vec::new(),
            levels_dropped: 0,
            drawable: std::collections::BTreeSet::new(),
            placed: Vec::new(),
            ids: Vec::new(),
            by_class: std::collections::BTreeMap::new(),
            farms: crate::farms::classes(root),
            selection_sizes: selection_sizes(table),
            facing_camera: facing_camera(table),
            modelless: modelless(&root.join("game/data/db")),
            trees_of: trees_of(table),
            by_graphic: std::collections::BTreeMap::new(),
            shadow_classes: crate::shadows::Classes::default(),
            trees: std::sync::Arc::default(),
            mode_one: std::sync::Arc::default(),
            gauge_picture: None,
            ring_picture: None,
            cloud_picture: None,
            area_picture: None,
            area_templates: Vec::new(),
            scaffolds: std::collections::BTreeMap::new(),
            lod_scales: Vec::new(),
            mip_biases: Vec::new(),
            mip_limits: mip_limits(&root.join("game/data/db")),
            alpha_references: Vec::new(),
            moving: Vec::new(),
            animations: std::collections::BTreeMap::new(),
            model_names: Vec::new(),
            shared_models: std::collections::BTreeMap::new(),
            chosen: std::sync::Arc::new(std::array::from_fn(|_| {
                std::sync::atomic::AtomicU8::new(game::models::NO_SHARED)
            })),
        };
        assert!(units.placed.is_empty() && units.files.is_empty(), "nothing loaded");
        assert!(units.selection_sizes.values().all(|s| s.is_finite()), "sizes are numbers");
        units
    }

    /// The units `found` on the map with their classes' models, the players' `colours`, and the
    /// models of the `extra` classes, which no unit has yet.
    pub(crate) fn placing(
        root: &std::path::Path,
        found_units: Vec<(u32, u8, u32, u32, [f32; 9], u32)>,
        colours: Vec<[f32; 3]>,
        extra: &[u16],
    ) -> Result<Units, String> {
        let db = root.join("game/data/db");
        let objects =
            std::fs::read(db.join("dbobjects.dat")).map_err(|e| format!("dbobjects: {e}"))?;
        let table = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES)
            .map_err(|e| format!("{e:?}"))?;
        let model_paths = graphic_names(&db)?;
        let mut units = Units::bare(root, colours, &table);
        units.drawable = drawable(&table, &model_paths);
        units.load_ground_pictures(root);
        let shadow_classes =
            crate::shadows::classes(&db, &table, &mut |name| units.named_picture(root, name));
        units.shadow_classes = shadow_classes;
        let trees = scenario_trees(&table, &found_units);
        let mut loaded = Loaded::default();
        for (class, owner, x, y, rotation, id) in found_units {
            let row = table.record(class).and_then(db::generated::dbobjects::Row::new);
            let graphic = row.map(|r| r.graphic());
            let scale = row.map_or(1.0, |r| r.model_scale());
            let Some(name) = graphic
                .and_then(|g| usize::try_from(g).ok())
                .and_then(|g| model_paths.get(g))
                .filter(|n| !n.base.0.is_empty())
            else {
                continue;
            };
            let Some(model) = units.graphic_named(root, name, &mut loaded) else { continue };
            let shadow_class = u16::try_from(class).ok().and_then(|c| units.shadow_classes.get(c));
            #[allow(clippy::cast_precision_loss, reason = "small maps")]
            let centre = (x as f32 + 0.5, y as f32 + 0.5);
            let ((x, y), drawn_scale) =
                crate::shadows::scattered(shadow_class, (centre, scale), id);
            let tile = shadow_class.map_or((0, 0), |c| crate::shadows::corner(centre, c.tile_size));
            units.placed.push(Placed {
                model,
                x,
                y,
                scale: drawn_scale,
                owner,
                rotation,
                frame: 0,
                lift: row_lift(class, row),
                faces_camera: row.is_some_and(|r| turns_with_camera(&r)),
                modelless: row.is_some_and(|r| units.modelless.contains(&r.graphic())),
                shadow: crate::shadows::cast(shadow_class, tile, true, &trees),
                opacity: 1.0,
                gauge: None,
                sway: shadow_class.filter(|c| c.plain).map(|_| id),
                height: 1.0,
                tween: None,
                unit: 0,
                tint: None,
                parts: 0,
                dim: false,
                building: row.is_some_and(|r| crate::editor::building_class(r.unit_class())),
            });
            units.ids.push(id);
            if let Ok(class) = u16::try_from(class) {
                units.by_class.insert(class, (model, scale));
            }
        }
        units.add_with_what_follows(root, (&table, &model_paths), extra, &mut loaded);
        assert!(units.by_name.values().all(|i| *i < units.images.len()), "names point at pictures");
        assert!(units.image_levels.len() == units.images.len(), "levels for every picture");
        assert!(
            units.placed.iter().all(|p| p.model < units.files.len()),
            "placed units have models"
        );
        Ok(units)
    }

    /// Adds `classes` and every class they and the loaded ones lead to ([`buildable`]), their
    /// shots, the graphics techs install on them, the order-dependent files' variants, and each
    /// model's looks.
    fn add_with_what_follows(
        &mut self,
        root: &std::path::Path,
        tables: (&db::Table<'_>, &[GraphicNames]),
        classes: &[u16],
        loaded: &mut Loaded,
    ) {
        let (db, first) = (root.join("game/data/db"), self.lod_scales.len());
        self.add_classes(root, tables, classes, loaded);
        let built = buildable(&db, &self.by_class, tables.0);
        self.add_classes(root, tables, &built, loaded);
        self.scaffolds = scaffolds_of(tables.0, &self.by_class);
        self.add_projectiles(root, tables, loaded);
        self.add_installed(root, tables.1, loaded);
        self.add_shared_variants(root, first);
        let looks = model_looks(&db, self, tables.0);
        for (scale, bias, reference) in looks.into_iter().skip(first) {
            self.lod_scales.push(scale);
            self.mip_biases.push(bias);
            self.alpha_references.push(reference);
        }
        assert_eq!(self.lod_scales.len(), self.files.len(), "looks for every model");
        assert_eq!(self.mip_biases.len(), self.files.len(), "a mip bias a model");
        assert_eq!(self.alpha_references.len(), self.files.len(), "an alpha reference a model");
        assert!(self.lod_scales.len() >= first, "models are only added");
    }

    /// The same units with `classes` besides, and all they lead to: a unit of a class no load
    /// foresaw is to be drawn (`crate::late_models`). The files and pictures of these units are
    /// shared, at the same positions, so nothing drawn from them changes.
    pub fn with_classes(&self, root: &std::path::Path, classes: &[u16]) -> Result<Units, String> {
        let db = root.join("game/data/db");
        let objects =
            std::fs::read(db.join("dbobjects.dat")).map_err(|e| format!("dbobjects: {e}"))?;
        let table = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES)
            .map_err(|e| format!("{e:?}"))?;
        let model_paths = graphic_names(&db)?;
        let (mut grown, pictures) = (self.clone(), self.images.len());
        let mut loaded = Loaded::default();
        grown.add_with_what_follows(root, (&table, &model_paths), classes, &mut loaded);
        grown.drop_mip_levels_from(pictures, self.levels_dropped);
        assert!(grown.files.len() >= self.files.len(), "models are only added");
        assert!(grown.images.len() >= pictures, "pictures are only added");
        let kept = self.by_class.iter().all(|(class, at)| grown.by_class.get(class) == Some(at));
        assert!(kept, "a class loaded before keeps its model and its scale");
        Ok(grown)
    }

    /// Drops the `count` largest mip levels of every loaded picture: each becomes its next
    /// smaller level (`MIP Levels to Drop`, `DAT_00919414`, as the model textures load), but no
    /// more than its graphic allows (`Units::mip_limits`). A picture with no smaller level keeps
    /// its size.
    pub fn drop_mip_levels(&mut self, count: u32) {
        self.drop_mip_levels_from(0, count);
        assert_eq!(self.levels_dropped, count, "kept for the pictures loaded later");
        assert!(self.images.iter().all(|i| i.0 > 0 && i.1 > 0), "a level left of each picture");
    }

    /// [`Units::drop_mip_levels`] for the pictures from `first` on.
    fn drop_mip_levels_from(&mut self, first: usize, count: u32) {
        assert_eq!(self.images.len(), self.image_levels.len(), "levels for every picture");
        self.levels_dropped = count;
        let mut drops = vec![count.min(11); self.images.len()];
        for (name, image) in &self.by_name {
            // A frame's key is its file's name, `#` and the frame (`graphic_frames`).
            let file = name.split('#').next().unwrap_or(name);
            let limit = self.mip_limits.get(file).copied().unwrap_or(count);
            drops[*image] = drops[*image].min(limit);
        }
        let pictures = self.images.iter_mut().zip(&mut self.image_levels);
        for ((image, levels), drop) in pictures.zip(drops).skip(first) {
            let drop = levels.len().min(drop as usize);
            if drop > 0 {
                let smaller = std::sync::Arc::make_mut(levels).drain(..drop).next_back();
                *image = std::sync::Arc::new(smaller.expect("a level dropped to"));
            }
        }
        assert_eq!(self.images.len(), self.image_levels.len(), "still a level list a picture");
    }

    /// Graphic `names`' model, loaded on first use with its textures and with the models its
    /// animations draw instead ([`Units::animated`]); `None` when its own is missing or does not
    /// parse. A graphic with animations of its own has its own copy of its model, since they are
    /// found by it.
    fn graphic_named(
        &mut self,
        root: &std::path::Path,
        names: &GraphicNames,
        loaded: &mut Loaded,
    ) -> Option<usize> {
        if let Some(found) = loaded.1.get(names) {
            return *found;
        }
        let of = |own: &Skinned| {
            let pick =
                |own: &String, base: &String| if own.is_empty() { base } else { own }.clone();
            (pick(&own.0, &names.base.0), pick(&own.1, &names.base.1))
        };
        let different = names.animations.iter().any(|own| of(own) != names.base);
        let model = if different {
            self.model_file(root, &names.base)
        } else {
            self.model_named(root, &names.base, &mut loaded.0)
        };
        loaded.1.insert(names.clone(), model);
        let model = model?;
        if different {
            let mut drawn = [model; GRAPHIC_ANIMATIONS];
            for (slot, own) in drawn.iter_mut().zip(&names.animations) {
                let skinned = of(own);
                if skinned != names.base {
                    *slot = self.model_named(root, &skinned, &mut loaded.0).unwrap_or(model);
                }
            }
            self.animations.insert(model, drawn);
        }
        assert!(model < self.files.len(), "a loaded model");
        assert!(different == self.animations.contains_key(&model), "kept where they differ");
        Some(model)
    }

    /// The model the graphic of `model` is drawn with while the animation the simulation keeps
    /// at `animation` plays (`EEGraphicObject+0x234` on; `game::animation::GRAPHIC_INDEX`): the
    /// citizens at their work, the walls' corners, steps and posts, the gates' doors, and the
    /// dead under their own texture. Free of assertions: every unit drawn asks it.
    pub fn animated(&self, model: usize, animation: u8) -> usize {
        self.shared_shown(animated_in(&self.animations, model, animation))
    }

    /// The model `model` draws as the simulation's loads made its file: an order-dependent
    /// file's recorded variant (`game::models::Table::resolve`), else itself. Free of
    /// assertions, as [`Units::animated`].
    pub fn shared_shown(&self, model: usize) -> usize {
        let Some((slot, variants)) = self.shared_models.get(&model) else { return model };
        let chosen = self
            .chosen
            .get(usize::from(*slot))
            .map_or(game::models::NO_SHARED, |c| c.load(std::sync::atomic::Ordering::Relaxed));
        variants.get(usize::from(chosen)).copied().unwrap_or(model)
    }

    /// Takes the simulation's record of which variant each order-dependent file was loaded
    /// as (`World::loaded_variants`), for the draws that follow.
    pub fn follow_loads(&self, chosen: [u8; game::models::SHARED_MAX]) {
        for (slot, value) in self.chosen.iter().zip(chosen) {
            slot.store(value, std::sync::atomic::Ordering::Relaxed);
        }
        assert_eq!(self.chosen.len(), chosen.len(), "a slot each");
        assert!(
            self.shared_models
                .values()
                .all(|(s, v)| usize::from(*s) < chosen.len() && !v.is_empty())
        );
    }

    /// Loads each order-dependent file's other maps for every model loaded from it
    /// ([`world_builder::model_files::shared_files`]), each with the same texture, in the
    /// simulation's slot order (the files present, in that list's order).
    /// Only the models from `first` on are given them: those before have theirs.
    fn add_shared_variants(&mut self, root: &std::path::Path, first: usize) {
        let db = root.join("game/data/db");
        let graphics = std::fs::read(db.join("dbgraphics.dat")).unwrap_or_default();
        let mut slot = 0u8;
        for file in world_builder::model_files::shared_files(&graphics) {
            let path = root.join(format!("game/data/models/{}.cem", file.name));
            let Ok(raw) = std::fs::read(&path) else { continue };
            let this = slot;
            slot = slot.saturating_add(1);
            let loaded: Vec<(usize, String)> = (first..self.model_names.len())
                .filter(|m| self.model_names[*m].0 == file.name)
                .map(|m| (m, self.model_names[m].1.clone()))
                .collect();
            for (default, texture) in loaded {
                let mut variants = vec![default];
                for map in file.maps.iter().skip(1).take(game::models::VARIANTS_MAX - 1) {
                    let mut bytes = world_builder::model_files::converted(raw.clone());
                    if model::skip_frames(&mut bytes, map).is_err()
                        || model::Model::parse(&bytes).is_err()
                    {
                        continue;
                    }
                    self.add_model(root, bytes, (&file.name, &texture));
                    variants.push(self.files.len() - 1);
                }
                self.shared_models.insert(default, (this, variants));
            }
        }
        assert!(self.model_names.len() == self.files.len(), "names for every model");
        assert!(self.shared_models.keys().all(|m| *m < self.files.len()), "loaded models");
    }

    /// Stands each unit placed from a scenario on the animation and frame the file keeps for it
    /// (`looks`, by id), with that animation's model, as the game restores it
    /// (`World::restore_animation`): a wall's corners, steps and posts, a gate's doors.
    fn pose(&mut self, looks: &Stances) {
        assert_eq!(self.placed.len(), self.ids.len(), "an id per placed unit");
        for (placed, id) in self.placed.iter_mut().zip(&self.ids) {
            let Some((index, frame)) = looks.get(id).copied() else { continue };
            let Some(place) = kept_place(index) else { continue };
            (placed.model, placed.frame) =
                (animated_in(&self.animations, placed.model, place), frame);
        }
        assert!(self.placed.iter().all(|p| p.model < self.files.len()), "loaded models");
    }

    /// The model file and texture `names` names (base names under `game/data/models` and
    /// `textures`), loaded on first use.
    fn model_named(
        &mut self,
        root: &std::path::Path,
        names: &Skinned,
        by_name: &mut std::collections::BTreeMap<Skinned, usize>,
    ) -> Option<usize> {
        if let Some(found) = by_name.get(names) {
            assert!(*found < self.files.len(), "a known model is loaded");
            return Some(*found);
        }
        let at = self.model_file(root, names)?;
        by_name.insert(names.clone(), at);
        assert!(by_name.len() <= self.files.len(), "one model per name");
        Some(at)
    }

    /// Loads model `names` with its texture as a copy of its own, so that its nodes key their
    /// own textures in `skins`; `None` when it is missing or does not parse.
    fn model_file(&mut self, root: &std::path::Path, names: &Skinned) -> Option<usize> {
        assert!(!names.0.contains(['\\', '/']), "a base name");
        let bytes = world_builder::model_files::read(root, &names.0)?;
        model::Model::parse(&bytes).ok()?;
        self.add_model(root, bytes, (&names.0, &names.1));
        assert!(!self.files.is_empty(), "added");
        Some(self.files.len() - 1)
    }

    /// Adds a model's bytes and gives its materials their textures as the game does
    /// (`notes/rendering.md` 8.1.1, "Textures on unit models"): every material of the model and
    /// its children takes the graphic's `texture` (`GEModel::SetTexture`), then each material of
    /// the top-level model from the second on takes the frame of it its word names, or the
    /// first when the texture has no such frame (the unit draw, `FUN_0050b4ac`). A graphic with
    /// no texture, or whose texture is missing, keeps the names in the model. A texture named
    /// but not found is recorded in `missing`.
    fn add_model(&mut self, root: &std::path::Path, bytes: Vec<u8>, names: (&str, &str)) {
        let frames = self.graphic_frames(root, names.1);
        assert!(frames.is_empty() || !names.1.is_empty(), "frames only of a named texture");
        let (parsed, _) = model::Model::parse(&bytes).expect("checked by the caller");
        // Every part of the hierarchy, walked with an explicit stack; the root first.
        let mut stack = vec![(parsed, true)];
        for _ in 0..view::model::TREE_NODES_MAX {
            let Some((node, top)) = stack.pop() else { break };
            for which in 0..node.materials {
                let material = node.material(which);
                let frame = if top && which >= 1 { material.frame as usize } else { 0 };
                let image = match frames.first() {
                    Some(first) => Some(frames.get(frame).copied().unwrap_or(*first)),
                    None => self.named_picture(root, &base(material.texture)),
                };
                let key = (node.name.as_ptr() as usize, node.name.len(), which);
                // A material nothing names a texture for is drawn untextured by the game too.
                let named = !names.1.is_empty() || !material.texture.is_empty();
                match image {
                    Some(image) => _ = self.skins.insert(key, image),
                    None if named => {
                        let wanted = if names.1.is_empty() {
                            base(material.texture)
                        } else {
                            names.1.to_owned()
                        };
                        self.missing.insert(format!("{}: {wanted}", names.0));
                    }
                    None => {}
                }
            }
            stack.extend((0..node.children).map(|c| (node.child(c), false)));
            assert!(stack.len() <= view::model::TREE_NODES_MAX * 64, "a bounded hierarchy");
        }
        self.moving.push(view::parts::Moving::of(&parsed));
        self.files.push(std::sync::Arc::new(bytes));
        self.model_names.push((names.0.to_owned(), names.1.to_owned()));
        assert!(self.skins.values().all(|i| *i < self.images.len()), "skins are pictures");
        assert!(self.by_name.keys().all(|k| !k.contains(['\\', '/'])), "names are base names");
    }

    /// The `.sst` `name`'s frames (a graphic's texture), loaded on first use, as indices into
    /// `images`; none when the name is empty or the file is missing or does not parse.
    fn graphic_frames(&mut self, root: &std::path::Path, name: &str) -> Vec<usize> {
        let key = |frame: u32| format!("{name}#{frame}");
        assert!(!name.contains(['\\', '/', '#']), "a base name, apart from frame keys");
        if name.is_empty() {
            return Vec::new();
        }
        if !self.by_name.contains_key(&key(0)) {
            let path = root.join(format!("game/data/textures/{name}.sst"));
            let Ok(bytes) = std::fs::read(&path) else { return Vec::new() };
            let Ok(sst) = texture::Sst::parse(&bytes) else { return Vec::new() };
            for frame in 0..sst.frames.min(texture::FRAME_COUNT_MAX) {
                self.images.push(std::sync::Arc::new(pixels_of(&sst.image(frame, 0))));
                let levels = (1..sst.levels.min(12)).map(|l| pixels_of(&sst.image(frame, l)));
                self.image_levels.push(std::sync::Arc::new(levels.collect()));
                self.by_name.insert(key(frame), self.images.len() - 1);
            }
        }
        let frames: Vec<usize> = (0..texture::FRAME_COUNT_MAX)
            .map_while(|frame| self.by_name.get(&key(frame)).copied())
            .collect();
        assert!(frames.iter().all(|i| *i < self.images.len()), "frames are pictures");
        assert!(frames.len() <= texture::FRAME_COUNT_MAX as usize, "a bounded texture");
        frames
    }

    /// The pictures drawn on the ground beside the models, and the area effect templates.
    fn load_ground_pictures(&mut self, root: &std::path::Path) {
        // The morale gauge's texture, as part 025's initializer loads it for the marker.
        self.gauge_picture = self.named_picture(root, "unitareaeffectcircle");
        self.ring_picture = self.named_picture(root, "unitselection");
        // The clouds' texture, as the cloud layer's loader does (`FUN_00507029`).
        self.cloud_picture = self.named_picture(root, "fx_cloudtexture");
        // The area effects' outline texture (`LoadSkyAndAreaEffectAssets_0050750a`).
        self.area_picture = self.named_picture(root, "areaeffect");
        self.area_templates = crate::area_lines::templates(root);
        assert!(self.area_templates.is_empty() || self.area_templates.len() == 256, "by id");
    }

    /// The texture file `name` names (a base name under `game/data/textures`), loaded on first
    /// use; `None` when the name is empty or the file is missing or does not parse.
    fn named_picture(&mut self, root: &std::path::Path, name: &str) -> Option<usize> {
        assert!(!name.contains(['\\', '/']), "a base name");
        if name.is_empty() {
            return None;
        }
        if let Some(found) = self.by_name.get(name) {
            return Some(*found);
        }
        let path = root.join(format!("game/data/textures/{name}.sst"));
        let picture = picture(&path)?;
        self.images.push(std::sync::Arc::new(picture));
        self.image_levels.push(std::sync::Arc::new(picture_levels(&path)));
        self.by_name.insert(name.to_owned(), self.images.len() - 1);
        assert!(self.by_name.len() <= self.images.len(), "a picture a name at most");
        assert_eq!(self.images.len(), self.image_levels.len(), "levels for every picture");
        Some(self.images.len() - 1)
    }
}

/// Material `material` of `node`'s texture, as an index into the units' pictures
/// (`Units::skins`).
pub fn skin_of(
    skins: &std::collections::BTreeMap<(usize, usize, u32), usize>,
    node: &model::Model<'_>,
    material: u32,
) -> Option<usize> {
    assert!(material < node.materials, "a material the node has");
    let found = skins.get(&(node.name.as_ptr() as usize, node.name.len(), material)).copied();
    assert!(found.is_none_or(|i| i < 1 << 24), "a picture's index");
    found
}

/// The models of the graphics whose animations have their own ([`Units::animations`]): each of
/// a graphic's animations' model, by the graphic's own.
pub type Animations = std::collections::BTreeMap<usize, [usize; GRAPHIC_ANIMATIONS]>;

/// [`Units::animated`], from the models kept in `animations`. Free of assertions, as it is.
pub fn animated_in(animations: &Animations, model: usize, animation: u8) -> usize {
    let graphic = game::animation::GRAPHIC_INDEX.get(usize::from(animation));
    let own = graphic.and_then(|g| animations.get(&model)?.get(usize::from(*g)));
    own.copied().unwrap_or(model)
}

/// Where the animations a class keeps hold the one a file names by its graphic's index
/// (`EEComplexUnit+0x260`, `game::animation::GRAPHIC_INDEX`), if they do.
pub fn kept_place(index: u32) -> Option<u8> {
    let place = game::animation::GRAPHIC_INDEX.iter().position(|g| u32::from(*g) == index)?;
    assert!(place < game::animation::ANIMATIONS, "a place of those kept");
    u8::try_from(place).ok()
}

/// The animation (its graphic's index) and frame a scenario keeps for each of its complex
/// units, by id.
type Stances = std::collections::BTreeMap<u32, (u32, u32)>;

/// Each unit on the map: class, owner, tile, facing and id; each player's colour; and how each
/// unit stands.
type ScenarioUnits = (Vec<(u32, u8, u32, u32, [f32; 9], u32)>, Vec<[f32; 3]>, Stances);

fn scenario_units(bytes: &[u8]) -> Result<ScenarioUnits, String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let chunk = parsed
        .chunks()
        .flatten()
        .find(|c| c.kind == scenario::ChunkKind::Players)
        .ok_or("no players chunk")?;
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).map_err(|e| format!("players: {e:?}"))?;
    let (mut found, mut colours) = (Vec::new(), vec![[1.0f32; 3]; 17]);
    let mut looks = Stances::new();
    let mut player_colour = |player: scenario::players::Player<'_>| {
        if let Some(slot) = colours.get_mut(player.index as usize) {
            *slot = player.color.map(|c| if c.is_finite() { c.clamp(0.0, 1.0) } else { 1.0 });
        }
    };
    scenario::players::read(&body, &mut player_colour, &mut |unit| {
        if unit.tile_x != scenario::players::OFF_MAP {
            if let (Ok(x), Ok(y)) = (u32::try_from(unit.tile_x), u32::try_from(unit.tile_y)) {
                let m = unit.transform.unwrap_or([
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ]);
                let rotation = [m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]];
                let owner = u8::try_from(unit.owner).unwrap_or(0);
                found.push((unit.class_id, owner, x, y, rotation, unit.unit_id));
                // A frame past what a model holds is one the game would not take either.
                let shown = unit.animation.filter(|a| a.frame <= u32::from(u16::MAX));
                looks.extend(shown.map(|a| (unit.unit_id, (a.index, a.frame))));
            }
        }
    })
    .map_err(|e| format!("players: {e:?}"))?;
    assert!(found.len() < 1 << 20);
    assert!(found.iter().all(|(_, _, x, y, ..)| *x < 1 << 16 && *y < 1 << 16), "tiles on a map");
    assert!(found.iter().all(|(.., r, _)| r.iter().all(|v| v.is_finite())), "facings are numbers");
    assert_eq!(colours.len(), 17, "a colour per player slot");
    assert!(colours.iter().flatten().all(|c| (0.0..=1.0).contains(c)), "colours are fractions");
    assert!(looks.len() <= found.len(), "one a unit at most");
    Ok((found, colours, looks))
}

/// The classes a scenario's file names that stand on no tile as it opens: those of the units
/// inside others, which may come out, and those its triggers' objects ask for, which their
/// effects make (`EESMEffect`'s object to create). Without their models such a unit was a bar
/// over bare ground ("Building Up"'s Flag 1, class 237, seen in play 2026-12-20).
fn waiting_classes(bytes: &[u8]) -> Result<Vec<u16>, String> {
    let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
    let mut classes = std::collections::BTreeSet::new();
    let mut named = |class: u32| {
        let class = u16::try_from(class).ok().filter(|c| *c > 0);
        classes.extend(class.filter(|c| usize::from(*c) < game::classes::CLASS_COUNT_MAX));
    };
    for chunk in parsed.chunks().flatten() {
        let kind = chunk.kind;
        if !matches!(kind, scenario::ChunkKind::Players | scenario::ChunkKind::Scenario) {
            continue;
        }
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut body).map_err(|e| format!("{kind:?}: {e:?}"))?;
        if kind == scenario::ChunkKind::Players {
            scenario::players::read(&body, &mut |_| {}, &mut |unit| {
                if unit.tile_x == scenario::players::OFF_MAP {
                    named(unit.class_id);
                }
            })
            .map_err(|e| format!("players: {e:?}"))?;
            continue;
        }
        // Triggers the port cannot read never run (`crate::triggers`), so they make nothing.
        let read = scenario::triggers::read(&body, chunk.major, chunk.minor, &mut |record| {
            if let scenario::triggers::Record::Object(object) = record {
                named(object.unit_type);
            }
        });
        assert!(read.is_err() || !body.is_empty(), "records take bytes");
    }
    assert!(classes.len() < game::classes::CLASS_COUNT_MAX, "each class once");
    assert!(!classes.contains(&0), "0 is any class");
    Ok(classes.into_iter().collect())
}

/// Each player slot's colour for the minimap, 0 to 255 per channel, from the scenario's 0 to 1
/// colours; slots it does not give are white.
pub fn player_palette(colours: &[[f32; 3]]) -> [[u8; 3]; game::world::PLAYER_COUNT_MAX] {
    let mut palette = [[255u8; 3]; game::world::PLAYER_COUNT_MAX];
    for (slot, colour) in palette.iter_mut().zip(colours) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
        let channel = |c: f32| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        *slot = colour.map(channel);
    }
    assert!(
        colours.len() > game::world::PLAYER_COUNT_MAX
            || palette[colours.len().min(game::world::PLAYER_COUNT_MAX)..]
                .iter()
                .all(|c| *c == [255; 3])
    );
    assert_eq!(palette.len(), game::world::PLAYER_COUNT_MAX);
    palette
}

/// The running world's living units and bodies as the view draws them: each of a class whose model was
/// loaded, where it stands, turned by its yaw (0 toward +y, positive toward −x), at its
/// animation frame. Replaces `into`'s contents.
/// A grid point's whole brightness, in eighths: four tiles in sight, two each.
const FOG_WHOLE: u8 = 8;

/// Grid point `(x, y)`'s brightness under the fog of war for `player`, in eighths
/// (`GETerrainMesh::UpdateFogOfWar` 1003c9f2): each of the four tiles around it adds a quarter
/// when in sight, an eighth when only explored, and nothing unexplored or off the map. So the
/// ground darkens over a tile toward what is not in sight, and at the map's border.
#[cfg(test)]
fn fog_at(map: &Map<'_>, player: u32, (x, y): (u32, u32)) -> u8 {
    let side = map.side();
    let mut eighths = 0u8;
    for (tx, ty) in [
        (x.wrapping_sub(1), y.wrapping_sub(1)),
        (x, y.wrapping_sub(1)),
        (x.wrapping_sub(1), y),
        (x, y),
    ] {
        if tx < side && ty < side {
            eighths += match map.visibility(player, tx, ty) {
                0 => 0,
                1 => 1,
                _ => 2,
            };
        }
    }
    assert!(eighths <= FOG_WHOLE, "four tiles");
    assert!(x <= side && y <= side, "a grid point of the map");
    eighths
}

/// The terrain's tints darkened by `player`'s fog of war, into `into`: each grid point's tint
/// times its fog factor.
pub fn fog(
    world: &game::world::World<'_>,
    player: u8,
    tints: &[[u8; 3]],
    (into, light): (&mut Vec<[u8; 3]>, &mut Vec<u8>),
) {
    fog_light(world, player, tints.len(), light);
    into.clear();
    into.extend(tints.iter().zip(light.iter()).map(|(tint, bright)| {
        // The eighths the brightness was made from.
        let eighths = u16::from(*bright).div_ceil(32);
        let dim = |c: u8| u8::try_from(u16::from(c) * eighths / 8).expect("no brighter");
        [dim(tint[0]), dim(tint[1]), dim(tint[2])]
    }));
    assert_eq!(into.len(), tints.len(), "a tint per grid point");
    assert!(into.iter().zip(tints).all(|(a, b)| a[0] <= b[0]), "fog only darkens");
}

/// `player`'s fog of war alone, as each grid point's brightness into `light` (`points` of
/// them, `(side + 1)²`): 255 amid tiles in sight, 127 amid explored ones, 0 unexplored, and
/// eighths of 255 between ([`fog_at`]). A GPU backend scales the
/// terrain by it itself (`render::command::Ground`), so the tints need not be darkened.
pub fn fog_light(world: &game::world::World<'_>, player: u8, points: usize, light: &mut Vec<u8>) {
    let row = u64::from(world.map().side()) + 1;
    assert_eq!(points as u64, row * row, "a brightness for each grid point");
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player of the world");
    light.clear();
    light.resize(points, 0xff);
    let map = world.map();
    let side = map.side();
    let row = (side + 1) as usize;
    // Each tile's share is read once into its row, not once for each of its four corners
    // ([`fog_at`] reads the four tiles around one point): the rows above and below the grid
    // line being filled.
    let (mut above, mut below) = ([0u8; FOG_ROW_MAX], [0u8; FOG_ROW_MAX]);
    assert!(row <= FOG_ROW_MAX, "a map's side within the engine's");
    for y in 0..=side {
        core::mem::swap(&mut above, &mut below);
        if y < side {
            // A tile's share in each of its corners, in eighths: two in sight, one explored.
            for (share, counter) in below.iter_mut().zip(map.counters_row(u32::from(player), y)) {
                *share = u8::try_from((counter & 0xff).min(2)).expect("at most 2");
            }
        } else {
            below[..side as usize].fill(0);
        }
        assert!((y as usize + 1) * row <= light.len(), "a whole line of grid points");
        assert!(below[side as usize] == 0, "no tile past the row's last");
        for (x, bright) in light[y as usize * row..][..row].iter_mut().enumerate() {
            let left = x.checked_sub(1).map_or(0, |l| above[l] + below[l]);
            let right = if x < side as usize { above[x] + below[x] } else { 0 };
            let eighths = u32::from(left + right);
            *bright = u8::try_from(255 * eighths / u32::from(FOG_WHOLE)).expect("at most 255");
        }
    }
    assert_eq!(light.len(), points, "a brightness per grid point");
    assert!(light.first().is_none_or(|b| *b <= 63), "a corner of one tile");
}

/// The grid points of a row at most: a corner past the engine's widest map.
const FOG_ROW_MAX: usize = rts_engine::map::SIDE_MAX as usize + 1;

/// Whether `player` sees `unit`: its own always, other players' and nature's while any tile of
/// their footprint is in sight, nature's resources, buildings and animals with food once it has
/// been explored (`game::remembered::nature_shows_in_fog`), and a foundation that waits to begin
/// only its own ([`waits_unseen`]).
fn seen(world: &game::world::World<'_>, player: u8, unit: &game::units::Unit) -> bool {
    if unit.owner == player {
        return true;
    }
    let visibility = world.ground_known(player, unit);
    let fogged = unit.owner == 0 && game::remembered::nature_shows_in_fog(world, unit);
    let least = if fogged { 1 } else { 2 };
    let shown = visibility >= least && !waits_unseen(unit, player);
    assert!(!shown || visibility > 0, "nothing unexplored is shown");
    assert!(!shown || unit.owner == 0 || visibility >= 2, "others only in sight");
    shown
}

/// Whether `unit` is another player's foundation still waiting to begin (slot 22, `+0x345`):
/// nobody but its owner is shown it, in the scene (`FUN_005008b8`: it is drawn only when its
/// owner is the local player) or on the minimap (`FUN_00515d68`), until its first build step.
pub(crate) fn waits_unseen(unit: &game::units::Unit, player: u8) -> bool {
    unit.foundation && !unit.begun && unit.owner != player
}

/// What each player remembers of units it lost to the fog (`game::remembered`, the original's
/// doppelgangers), kept between frames and brought up to date before each frame's drawing.
#[derive(Debug, Default)]
pub struct Remembered {
    entries: Vec<game::remembered::Remembered>,
    slots: Vec<game::remembered::Slot>,
    count: u32,
    /// A saved game's doppelgangers, taken up at the next update (`game::remembered_saves`).
    pending: Vec<scenario::map_fields::Doppelganger>,
    /// The world as the memory last learnt from it: its tick, its map's latest sight stamp and
    /// its unit slots. The memory changes only as the world does, in its ticks, so a frame
    /// between ticks finds it current and does not walk every unit again.
    learnt_from: Option<(u32, u64, usize)>,
    /// Counts the memory's changes (an update that ran, a clear, a load), so that what is
    /// derived from it (`crate::select::Selection::remember`) is redone only when it changed.
    version: u64,
}

/// The memories kept at most, about what the user's saved games hold at their largest.
const REMEMBERED_MAX: usize = 65_536;

impl Remembered {
    pub fn new() -> Remembered {
        Remembered::default()
    }

    /// Forgets everything, as a new or loaded game starts.
    pub fn clear(&mut self) {
        self.count = 0;
        self.slots.clear();
        self.pending.clear();
        self.changed();
        assert!(self.slots.is_empty(), "no unit known");
    }

    /// Marks the memory changed: the next update learns from the world again.
    fn changed(&mut self) {
        let before = self.version;
        self.learnt_from = None;
        self.version = self.version.wrapping_add(1);
        assert!(self.learnt_from.is_none(), "learnt afresh");
        assert_ne!(self.version, before, "a new version");
    }

    /// The number of the memory's latest change.
    pub fn version(&self) -> u64 {
        assert!(self.count as usize <= REMEMBERED_MAX, "within the table");
        assert!(self.learnt_from.is_none() || self.pending.is_empty(), "restored once learnt");
        self.version
    }

    /// Remembers a saved game's doppelgangers (`Sim::saved_doppelgangers`) from the next update.
    pub fn restore(&mut self, records: Vec<scenario::map_fields::Doppelganger>) {
        self.clear();
        self.pending = records;
        assert_eq!(self.count, 0, "only the saved game's");
    }

    /// How many of a saved game's doppelgangers wait for the next update.
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.pending.len()
    }

    /// The memory the port's save kept (`game::save::load_game_remembering`): `load` reads it
    /// into the table and says how many it kept, which then stand, the units' slots learnt
    /// afresh; a load that fails (`None`, the table untouched) leaves the memory as it was.
    pub fn load(&mut self, load: impl FnOnce(&mut [game::remembered::Remembered]) -> Option<u32>) {
        if self.entries.is_empty() {
            self.entries = vec![game::remembered::Remembered::default(); REMEMBERED_MAX];
        }
        if let Some(count) = load(&mut self.entries) {
            self.clear();
            self.count = count;
        }
        self.changed();
        assert!(self.count as usize <= REMEMBERED_MAX, "within the table");
    }

    /// Learns and forgets what the world's sight changed since the last update. Nothing to do
    /// when the world has not ticked since, its map not stamped and its units the same slots:
    /// a world between ticks is as the memory last saw it. Returns whether it learnt.
    pub fn update(&mut self, world: &game::world::World<'_>) -> bool {
        let now = (world.tick(), world.map().stamps(), world.units().len());
        if self.learnt_from == Some(now) && self.pending.is_empty() {
            return false;
        }
        if self.entries.is_empty() {
            self.entries = vec![game::remembered::Remembered::default(); REMEMBERED_MAX];
        }
        let units = world.units().len();
        if self.slots.len() < units {
            self.slots.resize(units, game::remembered::Slot::default());
        }
        let mut memory =
            game::remembered::Memory::resume(&mut self.entries, &mut self.slots, self.count);
        if !self.pending.is_empty() {
            memory.restore(world, &self.pending);
            self.pending = Vec::new();
        }
        memory.update(world);
        self.count = memory.count();
        self.changed();
        self.learnt_from = Some(now);
        assert!(self.count as usize <= REMEMBERED_MAX, "within the table");
        assert!(self.pending.is_empty(), "a saved game's memory taken up");
        true
    }

    /// Everything remembered.
    pub fn all(&self) -> &[game::remembered::Remembered] {
        &self.entries[..self.count as usize]
    }
}

/// Whether `owner`'s current graphic for `class` draws no model ([`modelless`]). Free of
/// assertions, as [`current_model`] is.
pub(crate) fn hides_model(
    units: &Units,
    world: &game::world::World<'_>,
    (owner, class): (u8, u16),
) -> bool {
    units.modelless.contains(&world.kind(owner, class).graphic)
}

/// The model of `unit`'s player's current graphic for its class (`stats+0x68`, the graphic the
/// unit's slot 21 returns; `game::media`), when a tech effect has replaced the class's own and
/// its model is loaded; `None` to draw the class's. Free of assertions: every unit drawn asks
/// it every frame, and `add_installed` checks the models it loads.
pub(crate) fn current_model(
    units: &Units,
    world: &game::world::World<'_>,
    (owner, class): (u8, u16),
) -> Option<usize> {
    let graphic = world.kind(owner, class).graphic;
    let own = world.class(class).map_or(graphic, |c| c.graphic);
    (graphic != own).then(|| units.by_graphic.get(&graphic).copied()).flatten()
}

/// A foundation being built (`FillRenderRecord_00502622`, while the construction-finished
/// byte `+0x340` is clear and the site is not waiting to begin, unit slot 22): the building
/// just pushed for `unit` rises with its hit points over its owner's maximum
/// (`GETransformation::Scale(1, 1, hp / max)`, its height kept out of the scale), and its
/// class's scaffolding object (class `+0x400`) is drawn over it whole, at the building's place,
/// turn and model scale, in its owner's current graphic for that object (stats `+0x68` into
/// the record's `+0xe4`, drawn after the unit's own model). Returns whether a scaffold was
/// pushed.
fn under_construction(
    units: &Units,
    world: &game::world::World<'_>,
    unit: &game::units::Unit,
    into: &mut Vec<Placed>,
) -> bool {
    if !unit.foundation || !unit.begun {
        return false;
    }
    // The scaffold goes over the building it raises, which was pushed just before.
    assert!(into.last().is_some_and(|p| p.unit == unit.id), "its building pushed last");
    raise(units, world, (unit.owner, unit.class), unit.hit_points, into);
    scaffold(units, world, (unit.owner, unit.class), into)
}

/// A remembered site being built (`FUN_005035ad`, the doppelganger's record): the building just
/// pushed for `kept` rises as a live one does when its kept hit points are not 1, and its
/// scaffolding is drawn over it when they are above 1, both by the memory alone: hit points
/// with the [`game::remembered::AMOUNT_BIT`] clear, which only a site being built keeps
/// (`EEComplexDoppelganger::Attach` 004065dc). So a site seen half built stays half built in the
/// fog however far it has gone since. Returns whether a scaffold was pushed.
fn remembered_site(
    units: &Units,
    world: &game::world::World<'_>,
    kept: &game::remembered::Remembered,
    into: &mut Vec<Placed>,
) -> bool {
    let Some(hit_points) = kept.building() else { return false };
    assert!(hit_points < game::remembered::AMOUNT_BIT, "the word without its bit");
    if hit_points != 1 {
        raise(units, world, (kept.owner, kept.class), hit_points, into);
    }
    hit_points > 1 && scaffold(units, world, (kept.owner, kept.class), into)
}

/// How much of its height a unit is drawn with: a foundation being built rises with its hit
/// points (`FillRenderRecord_00502622`), anything else stands whole.
pub fn risen(world: &game::world::World<'_>, unit: &game::units::Unit) -> f32 {
    if !unit.foundation || !unit.begun {
        return 1.0;
    }
    finished(world, (unit.owner, unit.class), unit.hit_points)
}

/// The share `hit_points` is of `owner`'s maximum for `class`, at most the whole.
fn finished(world: &game::world::World<'_>, (owner, class): (u8, u16), hit_points: u32) -> f32 {
    let maximum = world.kind(owner, class).hit_points.max(1);
    #[allow(clippy::cast_precision_loss, reason = "hit points are small")]
    let share = (hit_points as f32 / maximum as f32).clamp(0.0, 1.0);
    assert!(maximum > 0, "a class with hit points");
    assert!((0.0..=1.0).contains(&share), "no taller than finished");
    share
}

/// Raises the building just pushed by `hit_points` over its owner's maximum for its class
/// (`GETransformation::Scale(1, 1, hp / max)`, the height kept out of the scale).
fn raise(
    units: &Units,
    world: &game::world::World<'_>,
    (owner, class): (u8, u16),
    hit_points: u32,
    into: &mut [Placed],
) {
    let Some(building) = into.last_mut() else { return };
    building.height = finished(world, (owner, class), hit_points);
    assert!(building.height <= 1.0, "a building no taller than finished");
    assert!(building.model < units.files.len(), "a loaded building");
}

/// Pushes the scaffolding of `class` (class `+0x400`) over the building just pushed, whole, at
/// its place, turn and model scale, in `owner`'s current graphic for it. Returns whether one was.
fn scaffold(
    units: &Units,
    world: &game::world::World<'_>,
    (owner, class): (u8, u16),
    into: &mut Vec<Placed>,
) -> bool {
    let Some(building) = into.last().copied() else { return false };
    let Some(scaffold) = units.scaffolds.get(&class).copied() else { return false };
    let Some((model, _)) = units.by_class.get(&scaffold).copied() else { return false };
    let model = current_model(units, world, (owner, scaffold)).unwrap_or(model);
    let shown = Placed {
        model,
        frame: 0,
        shadow: None,
        gauge: None,
        sway: None,
        tween: None,
        unit: 0,
        tint: None,
        parts: 0,
        ..building
    };
    // The scaffold's graphic is drawn only within its building's draw (0050b907).
    let modelless = building.modelless || hides_model(units, world, (owner, scaffold));
    into.push(Placed { height: 1.0, faces_camera: false, modelless, ..shown });
    assert!(model < units.files.len(), "a loaded scaffold");
    assert!(into.last().is_some_and(|p| p.height == 1.0), "a scaffold unscaled in height");
    true
}

/// The units [`live`] last placed, and what it placed them from: the world as of its tick
/// (the tick, its map's latest sight stamp, its unit slots), the models, the player, F5's
/// mode and the memory's version. Everything `live` reads changes only with those, so a frame
/// between the world's ticks copies the units it placed rather than walking the world again.
#[derive(Debug, Default)]
pub struct LiveKept {
    from: Option<(u32, u64, usize, usize, u8, u8, u64)>,
    placed: Vec<Placed>,
    /// The moving parts of the units placed, kept between ticks.
    pub parts: crate::moving_parts::Kept,
    /// The classes' looks ([`Look`]), found anew each time the units are placed.
    looks: Vec<Option<Look>>,
}

/// What placing a unit asks of the loaded tables by its class alone, found once a class each
/// time the units are placed: a late game places thousands of trees of a few classes.
#[derive(Clone, Copy, Debug)]
struct Look {
    /// The class's model and model scale ([`Units::by_class`]).
    model: Option<(usize, f32)>,
    farm: bool,
    faces_camera: bool,
    hides_units: bool,
    selection_size: f32,
    /// The model last asked for in an animation, and what draws it ([`Units::animated`]).
    animated: Option<((usize, u8), usize)>,
}

impl Look {
    fn of(units: &Units, class: u16) -> Look {
        let selection_size = units.selection_sizes.get(&class).copied().unwrap_or(0.0);
        let model = units.by_class.get(&class).copied();
        assert!(selection_size.is_finite(), "a size");
        assert!(model.is_none_or(|(at, _)| at < units.files.len()), "a loaded model");
        Look {
            model,
            farm: units.farms.contains(&class),
            faces_camera: units.facing_camera.contains(&class),
            hides_units: units.trees_of.contains(&class),
            selection_size,
            animated: None,
        }
    }

    /// [`Units::animated`], asked of the tables only when it differs from the last unit's of the
    /// class. Free of assertions, as it is.
    fn animated(&mut self, units: &Units, wanted: (usize, u8)) -> usize {
        match self.animated {
            Some((last, drawn)) if last == wanted => drawn,
            _ => {
                let drawn = units.animated(wanted.0, wanted.1);
                self.animated = Some((wanted, drawn));
                drawn
            }
        }
    }
}

/// [`live`], kept in `kept` and copied while what it reads stands as it was.
pub fn live_kept(
    kept: &mut LiveKept,
    units: &Units,
    world: &game::world::World<'_>,
    (player, remembered, see_through): (u8, &Remembered, u8),
    into: &mut Vec<Placed>,
) {
    let models = core::ptr::from_ref(units) as usize;
    let slots = world.units().len();
    let now = (world.tick(), world.map().stamps(), slots, models, player, see_through);
    let now = Some((now.0, now.1, now.2, now.3, now.4, now.5, remembered.version()));
    if kept.from != now {
        let shown = (player, remembered, see_through);
        live_moving(units, world, shown, (&mut kept.parts, &mut kept.looks), &mut kept.placed);
        kept.from = now;
    }
    into.clear();
    into.extend_from_slice(&kept.placed);
    assert_eq!(into.len(), kept.placed.len(), "every unit placed");
    assert!(kept.from.is_some(), "placed from a world");
}

/// The units to draw for `player`: those it sees (`seen`), and other players' units as it
/// remembers them where it no longer sees them (`remembered`, [`Remembered::update`]); F5's
/// see-through mode `see_through` (`crate::see_through`) fades the trees.
#[cfg(test)]
pub fn live(
    units: &Units,
    world: &game::world::World<'_>,
    shown: (u8, &Remembered, u8),
    into: &mut Vec<Placed>,
) {
    let mut parts = crate::moving_parts::Kept::default();
    live_moving(units, world, shown, (&mut parts, &mut Vec::new()), into);
    // The parts go with this call: drawn at rest.
    into.iter_mut().for_each(|p| p.parts = 0);
}

/// The units to draw ([`live`]), each with its moving parts as `parts` has kept them, stepped to
/// the world's time (`crate::moving_parts`); `looks` is room for the classes' looks.
fn live_moving(
    units: &Units,
    world: &game::world::World<'_>,
    (player, remembered, see_through): (u8, &Remembered, u8),
    (parts, looks): (&mut crate::moving_parts::Kept, &mut Vec<Option<Look>>),
    into: &mut Vec<Placed>,
) {
    into.clear();
    looks.clear();
    looks.resize(game::classes::CLASS_COUNT_MAX, None);
    parts.begin(world.now_milliseconds());
    assert!(
        units.files.len() >= units.by_class.values().map(|(m, _)| m + 1).max().unwrap_or(0),
        "classes point at loaded models"
    );
    let mut trees = units.trees.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    world_trees(world, &mut trees);
    let mut scaffolds = 0u32;
    let mut mode_one = units.mode_one.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    mode_one.frame(world, (see_through, player), &units.trees_of);
    let clock = world.now_milliseconds();
    // The living, the bodies of the dead while their death and decay play, and a felled tree
    // until its wood runs out, which stands as it did (`World::felled`).
    let shown = |u: &&game::units::Unit| {
        (u.alive || u.corpse > 0 || world.felled(u)) && seen(world, player, u)
    };
    for (at, unit) in world.units().iter().enumerate().filter(|(_, u)| shown(u)) {
        let look =
            looks[usize::from(unit.class)].get_or_insert_with(|| Look::of(units, unit.class));
        let Some((own, scale)) = look.model else { continue };
        if look.farm {
            continue; // Drawn as the farm effect (`crate::farms`).
        }
        let through = see_through == 1 && mode_one.shows_through(at, clock);
        // A foundation waiting to begin shows its construction object's graphic.
        let object = world.shown_object(unit);
        let base = if object == unit.class {
            own
        } else {
            let Some((model, _)) = units.by_class.get(&object).copied() else { continue };
            model
        };
        let graphic = current_model(units, world, (unit.owner, object)).unwrap_or(base);
        let model = look.animated(units, (graphic, unit.animation));
        let (rotation, lift) = crate::focus_points::stance(world, unit);
        let shadow_class = units.shadow_classes.get(unit.class);
        let ((x, y), scale) =
            crate::shadows::scattered(shadow_class, ((unit.x, unit.y), scale), unit.id);
        let tile =
            shadow_class.map_or((0, 0), |c| crate::shadows::corner((unit.x, unit.y), c.tile_size));
        into.push(Placed {
            model,
            x,
            y,
            scale,
            owner: unit.owner,
            rotation,
            frame: u32::from(unit.frame),
            lift,
            faces_camera: look.faces_camera,
            modelless: hides_model(units, world, (unit.owner, object)),
            shadow: crate::shadows::cast(shadow_class, tile, unit.alive, &trees),
            opacity: crate::see_through::opacity(see_through, look.hides_units, through)
                .unwrap_or_else(|| drawn_opacity(world, player, unit)),
            gauge: gauge_of(look.selection_size, unit),
            sway: shadow_class.filter(|c| c.plain).map(|_| unit.id),
            height: 1.0,
            tween: world.animation_tween(unit).map(|(next, f)| (u32::from(next), f)),
            unit: unit.id,
            tint: None,
            parts: parts.of((graphic, &units.moving[graphic]), world, unit),
            dim: unit.owner == 0 && out_of_sight(world, player, unit),
            building: world.class(unit.class).is_some_and(game::units::is_building),
        });
        scaffolds += u32::from(under_construction(units, world, unit, into));
    }
    parts.end();
    let (drawn, sites) = remembered_units(units, world, (player, remembered), &trees, into);
    scaffolds += sites;
    into.sort_by_key(pass_of);
    assert!(into.iter().all(|p| p.rotation[8].is_finite()), "an orientation");
    let most = world.units().len() + scaffolds as usize + drawn;
    assert!(into.len() <= most, "one at most per unit or memory, a scaffold a foundation");
    assert!(scaffolds as usize <= world.units().len() + drawn, "a scaffold a site at most");
    assert!(drawn <= remembered.all().len(), "each memory once");
    assert!(into.iter().all(|p| p.model < units.files.len()), "drawn units have models");
}

/// Whether `unit`'s tile is out of `player`'s sight now (its visibility under 2).
fn out_of_sight(world: &game::world::World<'_>, player: u8, unit: &game::units::Unit) -> bool {
    let (x, y) = unit.tile();
    let map = world.map();
    let on_map = x < map.side() && y < map.side();
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player of the world");
    !on_map || map.visibility(u32::from(player), x, y) < 2
}

/// Which of the units' pass's four lists a placed unit is drawn in, in their order
/// (`EEROUnits::Render` 0050d90e): the trees, the units, the units fading, the trees fading
/// (`BuildObjectRenderQueues_00503b83` picks one by `ComputeObjectDrawOpacity_005044d7`'s
/// answer). Blended edges so fall over what is drawn before them.
pub(crate) fn pass_of(placed: &Placed) -> u8 {
    let pass = match (placed.sway.is_some(), placed.opacity < 1.0) {
        (true, false) => 0,
        (false, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    };
    assert!(pass < 4, "one of the four lists");
    assert!(placed.opacity >= 0.0, "an opacity");
    pass
}

/// Other players' remembered units for `player`, drawn as kept (nature on explored tiles is
/// drawn as it is by `seen`), with their sites' scaffolds, into `into`. Returns the memories
/// drawn and the scaffolds pushed.
fn remembered_units(
    units: &Units,
    world: &game::world::World<'_>,
    (player, remembered): (u8, &Remembered),
    trees: &crate::shadows::Trees,
    into: &mut Vec<Placed>,
) -> (usize, u32) {
    let (mut drawn, mut scaffolds) = (0usize, 0u32);
    for kept in remembered.all().iter().filter(|k| k.player == player && k.owner != player) {
        if kept.owner == 0 || units.farms.contains(&kept.class) {
            continue;
        }
        let Some((model, scale)) = units.by_class.get(&kept.class).copied() else { continue };
        let own = world.class(kept.class).map_or(kept.graphic, |c| c.graphic);
        let model = if kept.graphic == own {
            model
        } else {
            units.by_graphic.get(&kept.graphic).copied().unwrap_or(model)
        };
        let model = units.animated(model, kept.animation);
        let (sine, cosine) = kept.yaw.sin_cos();
        let lift = world
            .class(kept.class)
            .map_or(0.0, |c| game::units::ground_lift(kept.class, c.unit_class, c.tile_size));
        let shadow_class = units.shadow_classes.get(kept.class);
        let tile =
            shadow_class.map_or((0, 0), |c| crate::shadows::corner((kept.x, kept.y), c.tile_size));
        into.push(Placed {
            model,
            x: kept.x,
            y: kept.y,
            scale,
            owner: kept.owner,
            rotation: [cosine, -sine, 0.0, sine, cosine, 0.0, 0.0, 0.0, 1.0],
            frame: u32::from(kept.frame),
            lift,
            faces_camera: units.facing_camera.contains(&kept.class),
            modelless: units.modelless.contains(&kept.graphic),
            shadow: crate::shadows::cast(shadow_class, tile, true, trees),
            opacity: 1.0,
            // A memory is its picture as last seen, not a unit: no gauge.
            gauge: None,
            sway: None,
            height: 1.0,
            tween: None,
            unit: 0,
            tint: None,
            parts: 0,
            dim: true,
            building: world.class(kept.class).is_some_and(game::units::is_building),
        });
        scaffolds += u32::from(remembered_site(units, world, kept, into));
        drawn += 1;
    }
    assert!(drawn <= remembered.all().len(), "each memory once");
    assert!(scaffolds as usize <= drawn, "a scaffold a memory at most");
    (drawn, scaffolds)
}

/// The morale gauges of the placed units within the camera's window (`view::markers`), each at
/// its unit's place, into `into` (`DrawGroundMarkers_00509e00`).
fn gauges_of(
    map: &Map<'_>,
    placed: &[Placed],
    camera: &Camera,
    into: &mut Vec<view::markers::Gauge>,
) {
    into.clear();
    let reach = view::scene::WINDOW as f32 / 2.0;
    for unit in placed {
        let Some((size, morale)) = unit.gauge else { continue };
        if (unit.x - camera.target.0).abs() > reach || (unit.y - camera.target.1).abs() > reach {
            continue;
        }
        // At the record's own height (its `+0x2c`): a ship's on the water, a flier's in the air.
        let height = map.height_at(unit.x, unit.y).unwrap_or(0.0) + unit.lift;
        let ground = [unit.x, unit.y, height];
        into.push(view::markers::Gauge { ground, size, morale });
    }
    assert!(into.len() <= placed.len(), "a gauge a unit at most");
    assert!(into.iter().all(|g| g.morale > 0 && g.size > 0.0), "only units with a gauge");
}

/// How opaque `unit` is drawn for `player` (`ComputeObjectDrawOpacity_005044d7`): whole but
/// for a body in UnitRotting, which fades out (`view::model::rotting_opacity`), and a cloaked
/// unit, whose fade (`game::cloak`) its owner, its allies and a defeated player
/// see as it is and anyone else fainter (`view::model::cloaked_opacity`). The original tests
/// the owner's stance toward the viewer for alliance; the port's diplomacy is war or peace, so
/// peace stands for it **[port]**.
pub(crate) fn drawn_opacity(
    world: &game::world::World<'_>,
    player: u8,
    unit: &game::units::Unit,
) -> f32 {
    if unit.action == game::death::UNIT_ROTTING {
        let whole = world.class(unit.class).map_or(0, |c| c.rot_milliseconds);
        return view::model::rotting_opacity(unit.rot, whole);
    }
    if !unit.cloaked {
        return 1.0;
    }
    let viewer_out = world.player(player).is_some_and(|p| p.defeated);
    let enemy = unit.owner != player && world.at_war(unit.owner, player) && !viewer_out;
    let opacity = view::model::cloaked_opacity(unit.opacity, enemy);
    assert!((0.0..=1.0).contains(&opacity), "an opacity: {opacity}");
    opacity
}

/// How far a body has gone under the ground or the water it stood on, as a height below it: a
/// building and a ship sink as they die (`game::death`, `game::sinking`), the living stand.
pub fn sunk(world: &game::world::World<'_>, unit: &game::units::Unit) -> f32 {
    let ground = world.map().height_at(unit.x, unit.y).unwrap_or(unit.z);
    let depth = if unit.alive { 0.0 } else { (unit.z - ground).min(0.0) };
    assert!(depth <= 0.0, "below or level");
    assert!(depth.is_finite(), "a height");
    depth
}

/// `unit`'s morale gauge (`view::markers`): its class's selection `size` and its morale, when it
/// has hit points and both are above 0 (`DrawGroundMarkers_00509e00`).
fn gauge_of(size: f32, unit: &game::units::Unit) -> Option<(f32, u8)> {
    let shows = unit.alive && unit.hit_points > 0 && view::markers::shows(unit.morale, size);
    assert!(!shows || size > 0.0, "a gauge has a size");
    shows.then_some((size, unit.morale))
}

/// Marks into `trees` the tiles of the world's living trees: plain objects of resource type 3
/// (class `+0x619`, `FUN_00502200`), each on its footprint's low corner; nothing when they
/// were marked in this tick already.
fn world_trees(world: &game::world::World<'_>, trees: &mut crate::shadows::Trees) {
    let now = (world.tick(), world.units().len());
    if trees.as_of(now.0, now.1) {
        return;
    }
    trees.clear(world.map().side(), Some(now));
    for unit in world.units().iter().filter(|u| u.alive && !u.held) {
        let Some(class) = world.class(unit.class) else { continue };
        if class.resource_type == 3 && class.unit_class <= 1 {
            let size = class.tile_size.clamp(1, view::farm::FARM_TILES_MAX);
            trees.mark(crate::shadows::corner((unit.x, unit.y), size));
        }
    }
    assert!(world.units().len() < 1 << 20, "a bounded world");
}

/// A unit found on the map, as `Units::placing` takes it: class, owner, tile, facing and id.
type FoundUnit = (u32, u8, u32, u32, [f32; 9], u32);

/// The tiles a scenario's trees stand on (`found` as `Units::placing` takes it), on a map as
/// wide as the farthest unit.
fn scenario_trees(table: &db::Table<'_>, found: &[FoundUnit]) -> crate::shadows::Trees {
    let side = found.iter().map(|f| f.2.max(f.3) + 2).max().unwrap_or(0).min(1 << 12);
    let mut trees = crate::shadows::Trees::default();
    trees.clear(side, None);
    for &(class, _, x, y, ..) in found {
        let row = table.record(class).and_then(db::generated::dbobjects::Row::new);
        if row.is_some_and(|r| r.resource_type() == 3 && (0..=1).contains(&r.unit_class())) {
            trees.mark((x, y));
        }
    }
    assert!(side <= 1 << 12, "a map's side");
    trees
}

#[cfg(test)]
mod tests {
    use super::{Frame, World};
    use view::scene::Camera;

    /// The original culls back faces for every model but a tree's (0050b9a4, 0050b235): with
    /// none culled a sail's two faces, in one place, fought for the depth.
    #[test]
    fn only_a_tree_draws_its_back_faces() {
        use render::raster::{Cull, State};
        let dress = |light| {
            let tint = None;
            super::Dress { opacity: 1.0, tint, bias: 0.0, reference: 0.0, light }
        };
        let model = State { cull: Cull::None, ..State::USUAL };
        // Lights 1 and 3 are the trees', whole and dimmed.
        for (light, cull) in [(0, Cull::Clockwise), (2, Cull::Clockwise)] {
            assert_eq!(dress(light).on(model).cull, cull, "light {light}");
        }
        for light in [1, 3] {
            assert_eq!(dress(light).on(model).cull, Cull::None, "light {light}");
        }
    }

    /// What a random map's first units can come to, with the user's tables: every class a rule
    /// makes is among what is loaded with them, whatever makes it. An Airport's runway was not
    /// (2026-12-20: a late game met class 240 with no model), which nothing but an Airport's
    /// being laid makes.
    #[test]
    fn a_games_first_units_lead_to_all_it_can_make() {
        let db = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
        let Ok(objects) = std::fs::read(db.join("dbobjects.dat")) else {
            eprintln!("no game data; skipping");
            return;
        };
        let table = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES).unwrap();
        let first = [game::units::CITIZEN, 35].map(|class| (class, (0, 1.0)));
        let first = std::collections::BTreeMap::from(first);
        let found = super::buildable(&db, &first, &table);
        for (from, to) in super::NAMED {
            assert!(found.contains(&to) || first.contains_key(&to), "{from} makes {to}");
        }
        // Of the game's own classes, what nothing makes is what only a map or a scenario places
        // (scenery, resources and animals, and by its name the Tank Obstacle) and the shots,
        // which follow the classes that fire them (`Units::add_projectiles`).
        let models = super::graphic_names(&db).unwrap();
        let mut unmade = Vec::new();
        for class in super::drawable(&table, &models) {
            let row = table.record(u32::from(class)).and_then(db::generated::dbobjects::Row::new);
            let row = row.unwrap();
            let placed = matches!(row.unit_class(), 0 | 1 | 4 | 5 | 9 | 11 | 12 | 20 | 27);
            let there = found.contains(&class) || first.contains_key(&class);
            if row.in_game() && !placed && !there {
                unmade.push(class);
            }
        }
        assert_eq!(unmade, [328], "every other building, warship, airplane and machine");
        assert!(found.contains(&game::runway_pieces::RUNWAY_PIECE), "an Airport's runway");
    }

    /// The classes only a trigger makes have their models: in "Building Up" a Flag 1 (class 237)
    /// stands nowhere as the file opens, and its trigger's was a health bar over bare ground.
    #[test]
    fn what_only_a_trigger_makes_has_its_model() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = "game/campaigns/EELearningCampaign/scenarios/een1ve1s_building up.scn";
        let Ok(bytes) = std::fs::read(root.join(path)) else {
            eprintln!("no game data; skipping");
            return;
        };
        let (found, ..) = super::scenario_units(&bytes).unwrap();
        assert!(found.iter().all(|f| f.0 != 237), "none on the map");
        assert!(super::waiting_classes(&bytes).unwrap().contains(&237), "its triggers name it");
        let units = super::Units::load(&root, &bytes).unwrap();
        let model = units.by_class.get(&237).map(|(model, _)| units.model_names[*model].0.clone());
        assert!(model.is_some_and(|name| name.contains("flag")), "a flag's model");
    }

    /// The waves stand still for a tenth of a second under a camera at rest and move with every
    /// frame of one that moves (`UpdateVisibleTerrainForFrame_00503a7f`).
    #[test]
    fn the_waves_step_by_tenths_under_a_camera_at_rest() {
        let camera = Camera::top_down((8.0, 8.0, 0.0), 1.0);
        let moved = Camera::top_down((9.0, 8.0, 0.0), 1.0);
        let mut waves = None;
        assert_eq!(super::waves_at(&mut waves, &camera, 1.0), 1.0);
        assert_eq!(super::waves_at(&mut waves, &camera, 1.05), 1.0, "at rest");
        assert_eq!(super::waves_at(&mut waves, &camera, 1.125), 1.125, "a tenth passed");
        assert_eq!(super::waves_at(&mut waves, &moved, 1.15), 1.15, "the camera moved");
        assert_eq!(super::waves_at(&mut waves, &moved, 0.0), 0.0, "a clock started again");
    }

    /// The water's frames step by the water terrain's period (`UpdateWaterAnimation`): 80 ms,
    /// the engine's own, until one is given; 100 ms, Ocean Water's; a period of 0 is held at
    /// one. With the user's data, the scene reads Ocean Water's 100 and its texture set's one
    /// tile a piece.
    #[test]
    fn the_water_steps_by_its_terrains_period() {
        let mut frame = Frame::new(4, 4);
        frame.set_clock(std::time::Duration::from_millis(2_345));
        assert_eq!(frame.water_phase, 29, "80 ms a frame");
        frame.set_water_period(100);
        frame.set_clock(std::time::Duration::from_millis(2_345));
        assert_eq!(frame.water_phase, 23, "100 ms a frame");
        frame.set_water_period(0);
        frame.set_clock(std::time::Duration::from_millis(7));
        assert_eq!(frame.water_phase, 7, "held at 1 ms");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(terrains) = super::read_terrains(&root) else { return };
        assert_eq!(terrains.water_period, 100, "Ocean Water's");
        assert!(terrains.textures.iter().all(|t| t.3 == 1), "a piece spans a tile");
    }

    /// With the user's data, the Stinger Soldier's and the Bazooka's model (one file,
    /// `men_bazooka_10`, two maps) loads a variant per map; until the simulation records a
    /// load it draws as loaded, then as the recorded variant, and back when the file is freed.
    #[test]
    fn a_shared_model_draws_as_the_simulation_loaded_it() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() {
            return;
        }
        let units =
            super::Units::from_path_with(&root, scenario.to_str().unwrap(), &[19, 92]).unwrap();
        let (&default, (slot, variants)) = units
            .shared_models
            .iter()
            .find(|(m, _)| units.model_names[**m].0 == "men_bazooka_10")
            .expect("the bazooka's model");
        assert!(variants.len() >= 2 && variants[0] == default, "a model per map");
        assert_eq!(units.shared_shown(default), default, "nothing recorded");
        let mut chosen = [game::models::NO_SHARED; game::models::SHARED_MAX];
        chosen[usize::from(*slot)] = 1;
        units.follow_loads(chosen);
        assert_eq!(units.shared_shown(default), variants[1], "the recorded variant");
        units.follow_loads([game::models::NO_SHARED; game::models::SHARED_MAX]);
        assert_eq!(units.shared_shown(default), default, "freed");
    }

    /// With the user's data present, a textured view of Waterloo drawn in eight strips on their
    /// own threads is the view drawn in one strip, pixel for pixel; it prints both times.
    #[test]
    fn strips_draw_the_same_frame() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() {
            return;
        }
        let mut world = World::load(&root, scenario.to_str().unwrap()).unwrap();
        let colours = world.colours.clone();
        let loaded = super::Textures::load(&root, &world);
        let levels = loaded.level_textures();
        let textures = loaded.textures(&levels);
        let sets = loaded.sets(&textures);
        let map = world.map().unwrap();
        #[allow(clippy::cast_precision_loss)]
        let side = map.side() as f32;
        let (width, height) = (800, 600);
        let camera = Camera::top_down((side / 2.0, side / 2.0, 0.0), 4.0);
        let draw = |strips: usize| {
            let mut frame = Frame::with_strips(width, height, strips);
            let mut pixels = vec![0u32; (width * height) as usize];
            let mut written = 0;
            let start = std::time::Instant::now();
            for _ in 0..10 {
                let size = (width, height);
                let inputs = (&sets[..], None);
                written = frame.draw(&map, (&colours, &[]), inputs, &camera, size, &mut pixels);
            }
            (pixels, written, start.elapsed() / 10)
        };
        let (one, one_written, one_time) = draw(1);
        let (eight, eight_written, eight_time) = draw(8);
        eprintln!("one strip {one_time:?}, eight strips {eight_time:?}");
        assert!(one_written > 0, "something was drawn");
        assert_eq!(one_written, eight_written, "the same pixels written");
        assert!(one == eight, "the strips are the frame");
        // However the bands are cut: cut by times that have nothing to do with the work.
        let mut frame = Frame::with_strips(width, height, 8);
        for seed in 0..12u64 {
            let mut times = [0u64; 8];
            for (at, time) in (0u64..).zip(&mut times) {
                *time = 1 + (seed * 7919 + at * 104_729) % 997;
            }
            frame.bands.balance(&times);
            let mut pixels = vec![0u32; (width * height) as usize];
            let inputs = (&sets[..], None);
            let size = (width, height);
            let written = frame.draw(&map, (&colours, &[]), inputs, &camera, size, &mut pixels);
            assert_eq!(written, one_written, "the same pixels written");
            assert!(pixels == one, "the same frame cut as {:?}", frame.bands);
        }
    }

    /// With the user's data present, the camera sweeps the Waterloo map in a grid at three zooms
    /// and every frame draws without a panic: hills that overwrite themselves on screen, the
    /// map's edges and corners, and empty views are all drawable.
    /// A benchmark, not a check: the time of a textured and a flat 800 x 600 frame of Waterloo,
    /// with the user's data. Run it with `cargo test --release -p app -- --ignored --nocapture`.
    #[test]
    #[ignore = "a benchmark"]
    fn time_a_frame() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() {
            return;
        }
        let mut world = World::load(&root, scenario.to_str().unwrap()).unwrap();
        let colours = world.colours.clone();
        let loaded = super::Textures::load(&root, &world);
        let levels = loaded.level_textures();
        let textures = loaded.textures(&levels);
        let sets = loaded.sets(&textures);
        let map = world.map().unwrap();
        #[allow(clippy::cast_precision_loss)]
        let side = map.side() as f32;
        let (width, height) = (800, 600);
        let mut pixels = vec![0u32; (width * height) as usize];
        let mut frame = Frame::new(width, height);
        let camera = Camera::top_down((side / 2.0, side / 2.0, 0.0), 4.0);
        let mut time = |sets: &[Option<super::TextureSet<'_>>]| {
            let start = std::time::Instant::now();
            for _ in 0..50 {
                frame.draw(
                    &map,
                    (&colours, &[]),
                    (sets, None),
                    &camera,
                    (width, height),
                    &mut pixels,
                );
            }
            start.elapsed() / 50
        };
        let textured = time(&sets);
        let flat = time(&[]);
        eprintln!("textured {textured:?}, flat {flat:?} a frame");
    }

    /// Orders 40 units that can move 5 tiles east, each by its owner, through the same commands
    /// lockstep carries (Waterloo's armies hold their ground for minutes). Returns each one's id
    /// and starting x.
    fn march(
        world: &mut game::world::World<'_>,
        classes: &[game::classes::Class],
    ) -> Vec<(u32, f32)> {
        let marching: Vec<(u32, f32)> = world
            .units()
            .iter()
            .filter(|u| u.alive && u.owner > 0)
            .filter(|u| classes[usize::from(u.class)].maximum_velocity > 0.0)
            .take(40)
            .map(|u| (u.id, u.x))
            .collect();
        assert!(marching.len() == 40, "Waterloo has armies");
        for (sequence, (id, x)) in (0u32..).zip(&marching) {
            let unit = *world.unit(*id).unwrap();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let goal = (*x as u16 + 5, unit.y as u16);
            let action = game::command::Action::Move { unit: *id, goal };
            let command =
                game::command::Command { tick: world.tick(), player: unit.owner, sequence, action };
            let _ = world.submit(command);
        }
        marching
    }

    /// Waterloo's terrain drawn with and without its tints (8.2.1): the tints change the frame,
    /// and darken it on average, since they multiply the light. Both frames go to `game/`
    /// (git-ignored) to look at.
    #[test]
    fn tints_shade_the_terrain() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/textures").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let mut world = World::load(&root, scenario.to_str().unwrap()).unwrap();
        let (colours, shading) = (world.colours.clone(), world.shading.clone());
        let loaded = super::Textures::load(&root, &world);
        let levels = loaded.level_textures();
        let textures = loaded.textures(&levels);
        let sets = loaded.sets(&textures);
        let map = world.map().unwrap();
        let tints = super::tints(&map, &shading);
        #[allow(clippy::cast_precision_loss)]
        let side = map.side() as f32;
        let camera = Camera::top_down((side / 2.0, side / 2.0, 0.0), 2.0);
        let (width, height) = (400u32, 300u32);
        let mut frame = Frame::new(width, height);
        let mut draw = |tinted: &[[u8; 3]], name: &str| {
            let mut pixels = vec![0u32; (width * height) as usize];
            frame.draw(
                &map,
                (&colours, tinted),
                (&sets, None),
                &camera,
                (width, height),
                &mut pixels,
            );
            let mut rgb: Vec<[u8; 3]> = pixels
                .iter()
                .map(|c| {
                    let [_, r, g, b] = c.to_be_bytes();
                    [r, g, b]
                })
                .collect();
            let image = view::Image { width, height, pixels: &mut rgb };
            let mut file = vec![0u8; view::bmp_bytes(width, height) as usize];
            view::write_bmp(&image, &mut file);
            std::fs::write(root.join(format!("game/{name}.bmp")), &file).unwrap();
            pixels
        };
        let (plain, tinted) = (draw(&[], "untinted"), draw(&tints, "tinted"));
        let brightness = |p: &[u32]| {
            p.iter()
                .map(|c| u64::from(c >> 16 & 0xff) + u64::from(c >> 8 & 0xff) + u64::from(c & 0xff))
                .sum::<u64>()
        };
        let changed = plain.iter().zip(&tinted).filter(|(a, b)| a != b).count();
        eprintln!(
            "{changed} pixels changed; brightness {} → {}",
            brightness(&plain),
            brightness(&tinted)
        );
        assert!(changed > plain.len() / 2, "the tints reach most of the frame");
        assert!(brightness(&tinted) < brightness(&plain), "multiplying by colours darkens");
    }

    /// The campaign scenario with the most tiles below the waterline: its path, that count, and
    /// its first such tile. `None` without the user's campaigns.
    fn wettest(root: &std::path::Path) -> Option<(std::path::PathBuf, usize, (u32, u32))> {
        let campaigns = std::fs::read_dir(root.join("game/campaigns")).ok()?;
        let mut paths: Vec<std::path::PathBuf> = campaigns
            .flatten()
            .flat_map(|c| {
                std::fs::read_dir(c.path().join("scenarios")).into_iter().flatten().flatten()
            })
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "scn"))
            .collect();
        paths.sort();
        let water_tiles = |path: &std::path::Path| {
            let mut world = World::load(root, path.to_str()?).ok()?;
            world.water?;
            let map = world.map().ok()?;
            let side = map.side();
            let tiles: Vec<(u32, u32)> = (0..side)
                .flat_map(|y| (0..side).map(move |x| (x, y)))
                .filter(|(x, y)| {
                    map.tile(*x, *y).is_some_and(|t| t.on_map)
                        && map.vertex_height(*x, *y).is_some_and(|h| h < 0.0)
                })
                .collect();
            Some((tiles.len(), tiles.first().copied()?))
        };
        let Some((path, (count, first))) = paths
            .iter()
            .filter_map(|p| water_tiles(p).map(|w| (p, w)))
            .max_by_key(|(_, (n, _))| *n)
        else {
            panic!("the campaigns have no open water: the water terrain is misread");
        };
        Some((path.clone(), count, first))
    }

    /// With the user's data, the GPU draws open water, its waves and a fog of war's bands as the
    /// software backend does: the water's retained blocks and the terrain's, moved and darkened
    /// by the backend (`render::command::Ground`), against the software frame drawn from the
    /// darkened tints. Skipped without the data or an OpenGL context.
    #[test]
    fn the_gpu_draws_water_and_fog_as_software_does() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Some((path, _, first)) = wettest(&root) else {
            eprintln!("no game data; skipping");
            return;
        };
        if crate::opengl::offscreen(8, 8).is_err() {
            eprintln!("no OpenGL context; skipping");
            return;
        }
        let mut world = World::load(&root, path.to_str().unwrap()).unwrap();
        let (colours, shading, water) =
            (world.colours.clone(), world.shading.clone(), world.water_state());
        let loaded = super::Textures::load(&root, &world);
        let levels = loaded.level_textures();
        let textures = loaded.textures(&levels);
        let sets = loaded.sets(&textures);
        let map = world.map().unwrap();
        let tints = super::tints(&map, &shading);
        let row = map.side() + 1;
        // A fog of war: unexplored, explored and seen bands, and one between.
        let light: Vec<u8> =
            (0..row * row).map(|at| [0u8, 95, 127, 255][(at % row / 3 % 4) as usize]).collect();
        let fogged: Vec<[u8; 3]> = tints
            .iter()
            .zip(&light)
            .map(|(tint, bright)| {
                let factor = f32::from(bright.div_ceil(32)) / 8.0;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                tint.map(|c| (f32::from(c) * factor) as u8)
            })
            .collect();
        #[allow(clippy::cast_precision_loss)]
        let camera = Camera::top_down((first.0 as f32 + 6.0, first.1 as f32 + 6.0, 0.0), 2.0);
        let (width, height) = (400u32, 300u32);
        let draw = |opengl: bool| {
            let mut frame = Frame::with_water(width, height, water);
            frame.set_clock(std::time::Duration::from_millis(2_345));
            frame.fog.clone_from(&light);
            if opengl {
                frame.use_gpu(crate::opengl::offscreen(width, height).unwrap());
            }
            let mut pixels = vec![0u32; (width * height) as usize];
            // Software darkens the tints; the GPU the light map of the unfogged ones.
            let drawn_tints = if opengl { &tints } else { &fogged };
            let looks = (&sets[..], None);
            frame.draw(&map, (&colours, drawn_tints), looks, &camera, (width, height), &mut pixels);
            assert_eq!(frame.read(&mut pixels), opengl, "OpenGL's frame read back");
            pixels
        };
        let (software, opengl) = (draw(false), draw(true));
        let (mut largest, mut sum, mut beyond) = (0u32, 0u64, 0u64);
        for (a, b) in software.iter().zip(&opengl) {
            let channels = [16, 8, 0].map(|s| (a >> s & 0xff).abs_diff(b >> s & 0xff));
            largest = largest.max(channels[0].max(channels[1]).max(channels[2]));
            sum += u64::from(channels.iter().sum::<u32>());
            beyond += u64::from(channels.iter().any(|c| *c > 16));
        }
        #[allow(clippy::cast_precision_loss)]
        let (mean, share) =
            (sum as f64 / (software.len() * 3) as f64, beyond as f64 / software.len() as f64);
        eprintln!("water and fog: max {largest}, mean {mean:.3}, {:.2}% past 16", share * 100.0);
        assert!(software.contains(&0), "the unexplored band is black");
        assert!(mean < 1.5, "close on average: {mean}");
        assert!(share < 0.02, "few pixels apart: {share}");
    }

    /// The campaign scenario with the most open water, drawn around its first water tile with
    /// and without the water layer, and at two phases: the layer changes the frame, and the
    /// water animates. The frames go to `game/` (git-ignored) to look at.
    #[test]
    fn open_water_draws_and_animates() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Some((path, count, first)) = wettest(&root) else {
            eprintln!("no game data; skipping");
            return;
        };
        eprintln!("{}: {count} water tiles", path.display());
        let mut world = World::load(&root, path.to_str().unwrap()).unwrap();
        let (colours, shading, water) = (world.colours.clone(), world.shading.clone(), world.water);
        let loaded = super::Textures::load(&root, &world);
        let levels = loaded.level_textures();
        let textures = loaded.textures(&levels);
        let sets = loaded.sets(&textures);
        let map = world.map().unwrap();
        let tints = super::tints(&map, &shading);
        // The sea floor takes the water's colour run by depth (SetWaterColorSet).
        let row = map.side() + 1;
        let floor = (0..row)
            .flat_map(|y| (0..row).map(move |x| (x, y)))
            .filter(|(x, y)| map.vertex_height(*x, *y).is_some_and(|h| h < 0.0))
            .filter(|(x, y)| tints[view::scene::point_index(&map, *x, *y)] != [255; 3])
            .count();
        eprintln!("{floor} sea-floor points tinted by depth");
        assert!(floor > 1000, "the sea floor is coloured by depth");
        #[allow(clippy::cast_precision_loss)]
        let camera = Camera::top_down((first.0 as f32 + 6.0, first.1 as f32 + 6.0, 0.0), 2.0);
        let (width, height) = (400u32, 300u32);
        let mut frame = Frame::new(width, height);
        let mut draw = |with: Option<u8>, phase: u32, name: &str| {
            (frame.water, frame.water_phase) = (with, phase);
            let mut pixels = vec![0u32; (width * height) as usize];
            frame.draw(
                &map,
                (&colours, &tints),
                (&sets, None),
                &camera,
                (width, height),
                &mut pixels,
            );
            let mut rgb: Vec<[u8; 3]> = pixels
                .iter()
                .map(|c| {
                    let [_, r, g, b] = c.to_be_bytes();
                    [r, g, b]
                })
                .collect();
            let image = view::Image { width, height, pixels: &mut rgb };
            let mut file = vec![0u8; view::bmp_bytes(width, height) as usize];
            view::write_bmp(&image, &mut file);
            std::fs::write(root.join(format!("game/{name}.bmp")), &file).unwrap();
            pixels
        };
        let (dry, wet, later) =
            (draw(None, 0, "dry"), draw(water, 0, "wet"), draw(water, 1, "wet_later"));
        let differ = |a: &[u32], b: &[u32]| a.iter().zip(b).filter(|(x, y)| x != y).count();
        eprintln!(
            "water changes {} pixels; a phase later {} change",
            differ(&dry, &wet),
            differ(&wet, &later)
        );
        assert!(differ(&dry, &wet) > 1000, "the water layer shows");
        assert!(differ(&wet, &later) > 100, "the water animates");
    }

    /// The fog's brightness read a row of tiles at a time is the four tiles around each grid
    /// point read one by one (`fog_at`), for every player of Waterloo after its armies have
    /// seen and lost ground for 30 game-seconds.
    #[test]
    fn the_fog_read_by_rows_is_the_fog_read_by_points() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let bytes = std::fs::read(&scenario).unwrap();
        let mut simulation = crate::sim::Sim::load(&root, &bytes).unwrap();
        let mut world = simulation.world().unwrap();
        for _ in 0..600 {
            world.step();
        }
        let map = world.map();
        let row = map.side() + 1;
        let mut light = Vec::new();
        let mut kinds = [false; 3];
        for player in 0..u8::try_from(map.players()).unwrap() {
            super::fog_light(&world, player, (row * row) as usize, &mut light);
            for (at, bright) in (0u32..).zip(&light) {
                let eighths = super::fog_at(map, u32::from(player), (at % row, at / row));
                assert_eq!(u32::from(*bright), 255 * u32::from(eighths) / 8, "point {at}");
                kinds[usize::from(eighths > 0) + usize::from(eighths == 8)] = true;
            }
        }
        assert_eq!(kinds, [true; 3], "dark, half lit and whole lit points all met");
    }

    /// The live view's running game: Waterloo's world built from the user's data, every slot a
    /// computer player, stepped 30 game-seconds. Units move from where the scenario put them and
    /// play animation frames other than the first, and the live list draws through the frame.
    #[test]
    fn the_running_game_moves_and_animates() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let mut drawn = World::load(&root, scenario.to_str().unwrap()).unwrap();
        let bytes = std::fs::read(&scenario).unwrap();
        let units = super::Units::load(&root, &bytes).unwrap();
        let mut simulation = crate::sim::Sim::load(&root, &bytes).unwrap();
        let (attributes, roster, _) = crate::sim::computer_data(&root).unwrap();
        let mut classes = vec![game::classes::Class::default(); game::classes::CLASS_COUNT_MAX];
        let objects = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap();
        game::classes::load(&objects, &mut classes).unwrap();
        let mut world = simulation.world().unwrap();
        let mask = crate::sim::every_player(&world);
        let mut players = game::computer::Computers::new(
            &world,
            mask,
            &attributes,
            roster,
            game::computer::Difficulty::Medium,
        );
        let marching = march(&mut world, &classes);
        let player = world.unit(marching[0].0).unwrap().owner;
        assert!(!drawn_for(&units, &world, player).is_empty(), "the owner's units are drawn");
        for _ in 0..600 {
            world.step_with(&mut |w| players.step(w));
        }
        let mut after = Vec::new();
        let mut remembered = super::Remembered::new();
        remembered.update(&world);
        let mut parts = crate::moving_parts::Kept::default();
        let kept = (&mut parts, &mut Vec::new());
        super::live_moving(&units, &world, (player, &remembered, 0), kept, &mut after);
        // A first update has seen nothing leave sight: only sites laid out of their owners'
        // sight are remembered, by their owners.
        assert!(remembered.all().iter().all(|k| k.waiting && k.player == k.owner), "sites only");
        for _ in 0..200 {
            world.step();
        }
        // Marchers now more than a tile east of where they started, drawn where they stand.
        let moved = marching
            .iter()
            .filter_map(|(id, x)| world.unit(*id).filter(|u| u.x > x + 1.0))
            .filter(|u| after.iter().any(|p| p.x == u.x && p.y == u.y))
            .count();
        let animated = after.iter().filter(|p| p.frame > 0).count();
        eprintln!("{} drawn, {moved} moving, {animated} on a later frame", after.len());
        assert!(moved > 0, "the marchers are drawn where they now stand");
        assert!(animated > 0, "units play their animations");
        let models = super::models_of(&units);
        let image_levels = super::image_level_textures(&units);
        let images = super::textures_of(&units, &image_levels);
        let shown = super::Models {
            models: &models,
            images: &images,
            skins: &units.skins,
            placed: &after,
            lod_scales: &units.lod_scales,
            mip_biases: &units.mip_biases,
            alpha_references: &units.alpha_references,
            in_play: true,
            moving: parts.shown(),
            detail: 2,
            lighting: true,
            trilinear: true,
            smooth: true,
            colours: &units.colours,
            effects: None,
            shadows: true,
            gauge_picture: units.gauge_picture,
            ring_picture: units.ring_picture,
            rings: &[],
            cloud_picture: units.cloud_picture,
            highlights: &[],
            area_lines: &[],
            grid: false,
            area_picture: units.area_picture,
        };
        let map = drawn.map().unwrap();
        let (width, height) = (160, 120);
        let mut pixels = vec![0u32; (width * height) as usize];
        let mut frame = Frame::new(width, height);
        let first = after[0];
        let camera = Camera::top_down((first.x, first.y, 0.0), 1.0);
        frame.draw(&map, (&[], &[]), (&[], Some(&shown)), &camera, (width, height), &mut pixels);
        assert!(pixels.iter().any(|p| *p != 0), "the frame is drawn");
    }

    /// The detail options reach the drawing (`DrawModelHierarchy` 100042d3): with the units of
    /// Waterloo at the play camera, the models' detail 2 draws every unit at level 0 and fewer
    /// triangles than none, while the lowest detail takes a coarser level for some unit, and the
    /// middle one half as far down; the graphics' scales are read from `dbgraphics`
    /// (`lod_scales`), and the unit lighting option turns the sun off in the units' state.
    /// Skipped without the user's files.
    #[test]
    fn model_detail_chooses_levels_of_detail() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let bytes = std::fs::read(&scenario).unwrap();
        let units = super::Units::load(&root, &bytes).unwrap();
        assert_eq!(units.lod_scales.len(), units.files.len(), "a scale a model");
        assert!(units.lod_scales.iter().any(|s| *s != 1.0), "the graphics carry their own scales");
        assert_eq!(units.mip_biases.len(), units.files.len(), "a mip bias a model");
        let sharp = units.mip_biases.iter().filter(|b| **b == -1.0).count();
        assert!(sharp * 2 > units.files.len(), "most graphics ask for a level sharper: {sharp}");
        let models = super::models_of(&units);
        let image_levels = super::image_level_textures(&units);
        let images = super::textures_of(&units, &image_levels);
        let mut world = World::load(&root, scenario.to_str().unwrap()).unwrap();
        let map = world.map().unwrap();
        // Where a model with a large scale stands, seen by the play camera (perspective; the
        // orthographic one always draws level 0).
        let first = *units.placed.iter().find(|p| units.lod_scales[p.model] > 10.0).unwrap();
        let camera = Camera::perspective((first.x, first.y), 0.0, 1.0);
        let shown = super::Models {
            models: &models,
            images: &images,
            skins: &units.skins,
            placed: &units.placed,
            lod_scales: &units.lod_scales,
            mip_biases: &units.mip_biases,
            alpha_references: &units.alpha_references,
            in_play: true,
            moving: &[],
            detail: 2,
            lighting: true,
            trilinear: true,
            smooth: true,
            colours: &units.colours,
            effects: None,
            shadows: true,
            gauge_picture: units.gauge_picture,
            ring_picture: units.ring_picture,
            rings: &[],
            cloud_picture: units.cloud_picture,
            highlights: &[],
            area_lines: &[],
            grid: false,
            area_picture: units.area_picture,
        };
        let levels = |detail: u8| -> Vec<u32> {
            let at = super::Models { detail, ..shown };
            super::shown_units(&map, (&at, 0), (&camera, (640, 480))).map(|u| u.5).collect()
        };
        let (best, middle, lowest) = (levels(2), levels(1), levels(0));
        assert!(!best.is_empty(), "units are in view");
        assert!(best.iter().all(|l| *l == 0), "the best detail draws every model whole");
        assert_eq!(best.len(), lowest.len());
        assert!(lowest.iter().zip(&middle).all(|(l, m)| l >= m), "lower detail, coarser");
        assert!(lowest.iter().any(|l| *l > 0), "the lowest detail takes a coarser level");
        // The unit lighting option: the sun is off in the units' state.
        let lit = super::units_sun(&camera, true);
        let unlit = super::units_sun(&camera, false);
        assert!(lit.direct.iter().any(|c| *c > 0.0) && unlit.direct == [0.0; 3]);
    }

    /// Hi-Res Textures off drops the largest mip level of each texture (`MIP Levels to Drop`,
    /// `Terrain MIP Levels to Drop`): each piece becomes its next smaller level, the list
    /// shortens by one, and a piece with nothing smaller keeps its picture.
    #[test]
    fn dropping_mip_levels_takes_the_largest_away() {
        let level = |side: u32| (side, side, vec![0u32; (side * side) as usize]);
        let mut textures = super::Textures {
            pieces: vec![level(8), level(4)],
            levels: vec![vec![level(4), level(2)], vec![]],
            sets: vec![Some((1, 2, 1, 0))],
        };
        textures.drop_mip_levels(0);
        assert_eq!(textures.pieces[0].0, 8, "none dropped");
        textures.drop_mip_levels(1);
        assert_eq!((textures.pieces[0].0, textures.levels[0].len()), (4, 1));
        assert_eq!((textures.pieces[1].0, textures.levels[1].len()), (4, 0), "nothing smaller");
        textures.drop_mip_levels(5);
        assert_eq!(textures.pieces[0].0, 2, "down to the smallest");
    }

    /// The graphics that clear `draws_model`: the storms' (849, 850), the Volcano's (361), the
    /// runways' (344, 364), the Farm's (592) and the first scaffolding's (500), but not a
    /// building's or a tree's.
    #[test]
    fn some_graphics_draw_no_model() {
        let db = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
        let Ok(bytes) = std::fs::read(db.join("dbobjects.dat")) else {
            eprintln!("no game data; skipping");
            return;
        };
        let hidden = super::modelless(&db);
        assert!([344, 361, 364, 500, 592, 849, 850].iter().all(|g| hidden.contains(g)));
        let table = db::Table::parse(&bytes, db::generated::dbobjects::RECORD_BYTES).unwrap();
        let graphic = |class| {
            let row = table.record(class).and_then(db::generated::dbobjects::Row::new);
            row.unwrap().graphic()
        };
        assert!([182, 660, 366].iter().all(|c| hidden.contains(&graphic(*c))), "the storms");
        assert!([34, 41, 238].iter().all(|c| !hidden.contains(&graphic(*c))), "a Barracks, a tree");
        assert!(super::modelless(std::path::Path::new("nowhere")).is_empty(), "no file, none");
    }

    /// The wolf, the rubble and the other graphics whose record allows no level dropped keep
    /// their textures whole with Hi-Res Textures off; a common one may lose ten.
    #[test]
    fn some_graphics_keep_their_textures_sharp() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let limits = super::mip_limits(&root.join("game/data/db"));
        if limits.is_empty() {
            eprintln!("no game data; skipping");
            return;
        }
        for name in ["men_caninescout_00t", "amb_rubblet", "nav_frigate_07t"] {
            assert_eq!(limits.get(name), Some(&0), "{name}");
        }
        assert!(limits.values().filter(|l| **l >= 10).count() > 100, "most may lose levels");
        assert!(super::mip_limits(std::path::Path::new("nowhere")).is_empty(), "no file, none");
        let drops = super::Drops::new(&root, 1);
        assert_eq!((drops.of("amb_rubblet"), drops.of("no graphic's")), (0, 1));
        assert_eq!(super::Drops::default().of("men_caninescout_00t"), 0, "nothing to drop");
        let path = root.join("game/data/textures/amb_rubblet.sst"); // three levels
        if let (Some(whole), Some(less)) = (super::picture(&path), super::picture_below(&path, 1)) {
            assert_eq!((less.0 * 2, less.1 * 2), (whole.0, whole.1), "the next level");
            assert_eq!(super::pictures_below(&path, 1)[0], less, "the same for every frame");
        }
        // The farms', the volcano's and the quake's own pictures are asked the same, but the
        // user's files hold one level of each, which stays.
        let sides = |d: &super::Drops| {
            let quakes = crate::quake_view::Quakes::load(&root, d).picture_sides();
            let volcanoes = crate::volcano_view::Volcanoes::load(&root, d).picture_sides();
            [crate::farms::Farms::load(&root, d).picture_sides(), volcanoes, quakes]
        };
        let whole = sides(&super::Drops::default());
        assert!(whole.iter().all(|pictures| !pictures.is_empty()), "each has pictures: {whole:?}");
        assert_eq!(sides(&drops), whole, "the last level stays");
    }

    #[test]
    fn the_camera_can_go_anywhere() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let mut world = World::load(&root, scenario.to_str().unwrap()).unwrap();
        let colours = world.colours.clone();
        let loaded = super::Textures::load(&root, &world);
        let levels = loaded.level_textures();
        let textures = loaded.textures(&levels);
        let sets = loaded.sets(&textures);
        let bytes = std::fs::read(&scenario).unwrap();
        let units = super::Units::load(&root, &bytes).unwrap();
        let models = super::models_of(&units);
        assert!(!units.placed.is_empty() && !models.is_empty(), "Waterloo's units have models");
        let image_levels = super::image_level_textures(&units);
        let images = super::textures_of(&units, &image_levels);
        let scene_models = super::Models {
            models: &models,
            images: &images,
            skins: &units.skins,
            placed: &units.placed,
            lod_scales: &units.lod_scales,
            mip_biases: &units.mip_biases,
            alpha_references: &units.alpha_references,
            in_play: true,
            moving: &[],
            detail: 2,
            lighting: true,
            trilinear: true,
            smooth: true,
            colours: &units.colours,
            effects: None,
            shadows: true,
            gauge_picture: units.gauge_picture,
            ring_picture: units.ring_picture,
            rings: &[],
            cloud_picture: units.cloud_picture,
            highlights: &[],
            area_lines: &[],
            grid: false,
            area_picture: units.area_picture,
        };
        let shading = world.shading.clone();
        let map = world.map().unwrap();
        let tints = super::tints(&map, &shading);
        assert!(tints.iter().any(|t| *t != [255; 3]), "Waterloo's terrain is tinted");
        #[allow(clippy::cast_precision_loss)]
        let side = map.side() as f32;
        let (width, height) = (160, 120);
        let mut pixels = vec![0u32; (width * height) as usize];
        let mut frame = Frame::new(width, height);
        // Every frame draws the textured terrain and the units, players' colours and all.
        let mut draw = |camera: &Camera, pixels: &mut [u32]| {
            frame.draw(
                &map,
                (&colours, &tints),
                (&sets, Some(&scene_models)),
                camera,
                (width, height),
                pixels,
            )
        };
        let mut drawn = 0u32;
        for zoom in [1.0f32, 4.0, 12.0] {
            for step_y in 0..=10 {
                for step_x in 0..=10 {
                    #[allow(clippy::cast_precision_loss)]
                    let target = (side * step_x as f32 / 10.0, side * step_y as f32 / 10.0, 0.0);
                    drawn += u32::from(draw(&Camera::top_down(target, zoom), &mut pixels) > 0);
                }
            }
        }
        assert!(drawn > 100, "most views show terrain: {drawn}");
        // The same view twice gives the same pixels.
        let camera = Camera::top_down((side / 2.0, side / 2.0, 0.0), 4.0);
        draw(&camera, &mut pixels);
        let first = pixels.clone();
        draw(&camera, &mut pixels);
        assert_eq!(pixels, first, "deterministic");
        assert!(sets.iter().any(Option::is_some), "the terrains' textures load");
    }

    /// The units drawn for `player`: all of its own, nothing to be seen on a tile it has not
    /// explored.
    fn drawn_for(
        units: &super::Units,
        world: &game::world::World<'_>,
        player: u8,
    ) -> Vec<super::Placed> {
        // Drawn for the marchers' owner: all of its own units, nothing on a tile it has not
        // explored.
        let mut before = Vec::new();
        super::live(units, world, (player, &super::Remembered::new(), 0), &mut before);
        let own = world.units().iter().filter(|u| u.alive && u.owner == player).count();
        assert!(own > 0 && before.len() >= own, "Waterloo's units are drawn: {}", before.len());
        assert!(before.iter().filter(|p| p.owner == player).count() >= own, "its own, all");
        // The original draws a unit where the tile that lists it is known
        // (`BuildObjectRenderQueues_00503b83`, `FUN_005008b8`), and a file's unit is listed on
        // the tile its record names. Two of Waterloo's camera markers (class 359) name a tile in
        // sight and stand on unexplored ground. They are cloaked, so nobody else sees them
        // (`ComputeObjectDrawOpacity_005044d7`).
        for placed in before.iter().filter(|p| p.owner != player) {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let (x, y) = (placed.x as u32, placed.y as u32);
            if world.map().visibility(u32::from(player), x, y) > 0 {
                continue;
            }
            let unit = world.unit(placed.unit).expect("a unit of the world");
            assert!(world.ground_known(player, unit) > 0, "listed on a tile it has explored");
            assert!(unit.tile() != (x, y) && unit.cloaked, "a marker away from its tile");
            assert!(placed.opacity <= 0.0, "nothing unexplored is drawn");
        }
        before
    }
}

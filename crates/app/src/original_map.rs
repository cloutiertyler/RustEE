//! The map chunk of an original's saved game (kind 4) written from the world over the file the
//! game started from, as `EEMap::Save` (005138c9) writes it (`scenario::map_fields`): each
//! tile's stored lowest corner and the players' visibility counters (`RTSTile::Save` 00519ff7),
//! the doppelgangers every player remembers (`EETile::Save` 00516d6b), and each vertex's height.
//! So what the players explored and remember, and the ground their buildings levelled, are back
//! when the game is loaded (`rts_engine::map`, `game::remembered_saves`).
//!
//! The terrain is the world's where it has the tile; its variants, the vertices' shades and the
//! words after the mesh are the file's: play changes none of them in the port. A random map has
//! no file of its own ([`Generated`]): its entries, variants, shades and words are made as the
//! original makes them. A doppelganger of a player the file records no counters for is written
//! all the same, as the original's tiles keep them.

use game::remembered::Remembered;
use game::world::World;
use scenario::map_fields::{self, Complex, Doppelganger, Header, Source};

/// The doppelgangers by the tile they lie on: `at[y * side + x]` is 0 for a tile with none, else
/// one past its entry in `held`. A save writes every tile inside a frame, so a tile is found by
/// its place and not searched for.
struct ByTile {
    side: u32,
    at: Vec<u32>,
    held: Vec<Vec<Doppelganger>>,
}

impl ByTile {
    /// What tile `(x, y)` holds, nothing off the grid.
    fn on(&self, x: u32, y: u32) -> &[Doppelganger] {
        if x >= self.side || y >= self.side {
            return &[];
        }
        assert_eq!(self.at.len(), (self.side * self.side) as usize, "an entry a tile");
        let entry = self.at[(y * self.side + x) as usize];
        assert!(entry as usize <= self.held.len(), "an entry held");
        entry.checked_sub(1).map_or(&[], |entry| &self.held[entry as usize])
    }
}

/// The cells of the file the game started from, in its own order, which is the order the chunk
/// asks for them in: each kind is read once from its front.
struct Cells {
    /// Each tile's elevation, and every tile's counters one after another, `block` bytes each.
    elevations: Vec<f32>,
    counters: Vec<u8>,
    block: usize,
    /// Each tile's terrain and variant, and each vertex's height and shade.
    terrain: Vec<(u8, u8)>,
    vertices: Vec<(f32, u8)>,
    /// How many of each were asked for: tiles, terrains, vertices.
    asked: [usize; 3],
}

/// What the chunk is written from: the world where its grid has the cell, else the file; with
/// no file (a random map), a flat blank one's zeros.
struct Played<'w, 'a> {
    world: &'w World<'a>,
    file: Option<Cells>,
    remembered: ByTile,
    /// A random map's own making, in place of the file's terrain, variants and shades, with
    /// its colour noise.
    generated: Option<(&'w Generated, &'w view::fractal::Fractal)>,
}

impl Cells {
    /// Every cell of `map`.
    fn of(map: &scenario::map::Map<'_>) -> Cells {
        let mut cells = Cells {
            elevations: Vec::new(),
            counters: Vec::new(),
            block: Header::of(map).visibility_bytes() as usize,
            terrain: Vec::new(),
            vertices: Vec::new(),
            asked: [0; 3],
        };
        map_fields::tiles(map, &mut |_, _, elevation, block| {
            cells.elevations.push(elevation);
            cells.counters.extend_from_slice(block);
        });
        map.terrain(&mut |cell| cells.terrain.push((cell.terrain, cell.variant)));
        map.vertices(&mut |vertex| cells.vertices.push((vertex.height, vertex.shade)));
        assert_eq!(cells.terrain.len(), cells.elevations.len(), "a terrain a tile");
        assert_eq!(cells.counters.len(), cells.block * cells.elevations.len(), "a block a tile");
        cells
    }

    /// How many tiles, terrains and vertices the file has.
    fn counts(&self) -> [usize; 3] {
        assert_eq!(self.terrain.len(), self.elevations.len(), "a terrain a tile");
        [self.elevations.len(), self.terrain.len(), self.vertices.len()]
    }

    /// The place of the next cell of `kind`.
    fn next(&mut self, kind: usize) -> usize {
        let at = self.asked[kind];
        assert!(at < self.counts()[kind], "a cell of the file");
        self.asked[kind] += 1;
        at
    }
}

/// What a random map's map chunk takes from its making (`world_builder::map::Map`), since the
/// file it is saved over is blank (`crate::original_saves::fresh_source`).
#[derive(Clone, Debug)]
pub struct Generated {
    /// Each mesh terrain entry's terrain, `side²` row by row (`world_builder::map::Map::shown`).
    pub shown: Vec<u8>,
    /// Each tile's terrain as the world started with it (`world_builder::map::Map::terrains`):
    /// where the world's is still that, the tile shows its entry.
    pub started: Vec<u8>,
    /// The terrain each vertex took its colour set from (`world_builder::map::Map::corners`).
    pub corners: Vec<Option<u8>>,
    /// The words after the mesh: the default terrain (`+0x181734`), the script's
    /// `MapCharacteristics` (`+0x181730`) and its cliff record (`+0x181740`, −1 for none).
    pub default_terrain: u32,
    pub characteristics: u32,
    pub cliff_record: Option<u32>,
    /// The colour noise's seed: `GETerrainMesh`'s constructor takes `TMGetTime`, so each
    /// machine has its own; the port's is the one its scene draws the map with.
    pub mesh_seed: u32,
    /// Each terrain's run of palette colours, and the water's run and depth
    /// (`crate::scene::Shading`).
    pub runs: Vec<Option<(u8, u8)>>,
    pub water: Option<((u8, u8), f32)>,
}

impl Generated {
    /// The words after the mesh as the original's random map leaves them.
    fn header(&self, header: Header) -> Header {
        let made = Header {
            mesh_seed: self.mesh_seed,
            default_terrain: self.default_terrain,
            word_181730: self.characteristics,
            cliff_set: self.cliff_record.unwrap_or(u32::MAX),
            ..header
        };
        assert!(self.default_terrain < 256, "a terrain");
        assert_eq!(self.shown.len(), self.started.len(), "an entry a tile");
        made
    }
}

/// Tile `(x, y)`'s water byte in the world as it stands (`world_builder::map::shoreline`), the
/// sea a runway strip raised still water ([`game::map::Map::is_water`]).
fn shoreline(world: &World<'_>, x: u32, y: u32) -> u8 {
    let map = world.map();
    let wet = |x: i64, y: i64| -> Option<bool> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        map.tile(x, y)?;
        Some(map.is_water(x, y))
    };
    let byte = world_builder::map::shoreline(&wet, i64::from(x), i64::from(y));
    assert!(byte == 0 || map.tile(x, y).is_some(), "water on a tile");
    byte
}

/// Vertex `(x, y)`'s colour index at `height` (`view::scene::vertex_colour`), from the terrain
/// it took its colour set from as the map was painted.
fn colour(
    (generated, fractal): (&Generated, &view::fractal::Fractal),
    (x, y, row): (u32, u32, u32),
    height: f32,
) -> u8 {
    assert_eq!(generated.corners.len(), (row * row) as usize, "a vertex a corner");
    let painted = generated.corners.get((y * row + x) as usize).copied().flatten();
    let fallback = u8::try_from(generated.default_terrain).unwrap_or(0);
    let shading = (generated.runs.as_slice(), generated.water);
    let colour = view::scene::vertex_colour((painted, fallback), height, shading, fractal.at(x, y));
    assert!(x < row && y < row, "a vertex of the mesh");
    colour
}

impl Source for Played<'_, '_> {
    fn tile(&mut self, x: u32, y: u32, visibility: &mut [u8]) -> f32 {
        let elevation = self.file.as_mut().map_or(0.0, |file| {
            let at = file.next(0);
            visibility.copy_from_slice(&file.counters[at * file.block..][..file.block]);
            file.elevations[at]
        });
        let map = self.world.map();
        if map.tile(x, y).is_none() {
            return elevation;
        }
        for (player, counter) in (0..map.players()).zip(visibility.chunks_exact_mut(2)) {
            counter.copy_from_slice(&map.visibility(player, x, y).to_le_bytes());
        }
        map.lowest(x, y)
    }

    fn doppelganger_count(&mut self, x: u32, y: u32) -> u32 {
        u32::try_from(self.remembered.on(x, y).len()).expect("a bounded memory")
    }

    fn doppelganger(&mut self, x: u32, y: u32, which: u32) -> Doppelganger {
        self.remembered.on(x, y)[which as usize]
    }

    fn terrain(&mut self, x: u32, y: u32) -> (u8, u8) {
        // The world's terrain where it has the tile; the variant is the file's. A random map
        // shows its entry where play left the tile as it started, and its water as it stands.
        let file = self.file.as_mut().map(|file| {
            let at = file.next(1);
            file.terrain[at]
        });
        let (terrain, variant) = file.unwrap_or((0, 0));
        let held = self.world.map().tile(x, y).map_or(terrain, |tile| tile.terrain);
        let Some((made, _)) = self.generated else { return (held, variant) };
        let at = (y * self.world.map().side() + x) as usize;
        let entry = if made.started.get(at) == Some(&held) { made.shown[at] } else { held };
        (entry, shoreline(self.world, x, y))
    }

    fn vertex(&mut self, x: u32, y: u32) -> (f32, u8) {
        let file = self.file.as_mut().map(|file| {
            let at = file.next(2);
            file.vertices[at]
        });
        let (height, shade) = file.unwrap_or((0.0, 0));
        let height = self.world.map().vertex_height(x, y).unwrap_or(height);
        let row = self.world.map().side() + 1;
        let shade = self.generated.map_or(shade, |made| colour(made, (x, y, row), height));
        (height, shade)
    }
}

/// `entry` as `EEComplexDoppelganger::Save` writes it, or a plain one's two words: the fields
/// `game::remembered_saves` restores it from.
fn doppelganger(entry: &Remembered) -> Doppelganger {
    let (sine, cosine) = (entry.yaw.sin(), entry.yaw.cos());
    let complex = entry.complex.then(|| Complex {
        transformation: [
            cosine, -sine, 0.0, entry.x, //
            sine, cosine, 0.0, entry.y, //
            0.0, 0.0, 1.0, entry.z, //
            0.0, 0.0, 0.0, 1.0,
        ],
        word_50: entry.graphic,
        word_5c: i32::from_ne_bytes(entry.health.to_ne_bytes()),
        word_68: u32::from(entry.animation),
        word_54: u32::from(entry.frame),
        float_58: entry.scale,
        word_60: i32::from(entry.tile.0),
        word_64: i32::from(entry.tile.1),
        byte_6c: u8::from(entry.waiting),
    });
    assert!(entry.yaw.is_finite(), "a direction");
    assert!(entry.size >= 1, "a footprint");
    Doppelganger { unit_id: entry.id, player: i32::from(entry.player), complex }
}

/// The memory laid on the tiles. A complex doppelganger lies on every tile its unit stood on, but
/// `EETile::Save` (00516d6b) writes it on one alone, the unit's own (`+4`, its low corner): the
/// load lays it on the others (`RepairPointers` 00406909). A plain one has a single tile. A unit the saved game leaves out is left
/// out here too, since nothing could turn its id back into it.
fn by_tile(world: &World<'_>, memory: &[Remembered]) -> ByTile {
    let side = world.map().side();
    let mut tiles = ByTile { side, at: vec![0; (side * side) as usize], held: Vec::new() };
    for entry in memory.iter().filter(|e| world.look_up(e.id).is_some()) {
        let record = doppelganger(entry);
        entry.tiles(&mut |x, y| {
            let written = !entry.complex || (x, y) == entry.corner();
            if written && x < side && y < side && world.map().tile(x, y).is_some() {
                let entry = &mut tiles.at[(y * side + x) as usize];
                if *entry == 0 {
                    tiles.held.push(Vec::new());
                    *entry = u32::try_from(tiles.held.len()).expect("a tile each");
                }
                let held = &mut tiles.held[*entry as usize - 1];
                if held.len() < scenario::map::TILE_OBJECTS_MAX as usize {
                    held.push(record);
                }
            }
        });
    }
    assert!(tiles.held.iter().all(|held| !held.is_empty()), "a tile with something on it");
    assert!(tiles.held.len() <= tiles.at.len(), "on the grid");
    tiles
}

/// The map chunk of the game: the file's it started from (`source`, the chunk and its version)
/// with the world's tiles and heights and the players' `memory` written over it; a random map's
/// entries, water, colours and words from its making, `generated`, which needs no source: its
/// chunk is then the one written over a flat blank map (`scenario::blank::map_chunk`).
pub fn saved_chunk(
    world: &World<'_>,
    memory: &[Remembered],
    source: Option<(&[u8], (u32, u32))>,
    generated: Option<&Generated>,
) -> Result<Vec<u8>, String> {
    let error = |e: scenario::Error| format!("map: {e:?}");
    let version = source.map_or(crate::original_saves::ORIGINAL_FORMAT, |(_, version)| version);
    let (header, file) = match (source, generated) {
        (Some((chunk, _)), _) => {
            let map = scenario::map::Map::parse_versioned(chunk, version).map_err(error)?;
            (Header::of(&map), Some(Cells::of(&map)))
        }
        (None, Some(_)) => (blank_header(world), None),
        (None, None) => return Err("map: neither a file nor a random map's making".to_string()),
    };
    let header = generated.map_or(header, |made| made.header(header));
    assert!(world.map().players() >= 1, "the world's counters");
    let noise = generated
        .map(|made| view::fractal::Fractal::new(0.0, view::fractal::ROUGHNESS, made.mesh_seed));
    let mut played = Played {
        world,
        file,
        remembered: by_tile(world, memory),
        generated: generated.zip(noise.as_ref()),
    };
    let (mut count, mut complex) = (0u32, 0u32);
    scenario::map::for_each_tile(header.side_a, header.side_b, &mut |x, y| {
        for record in played.remembered.on(x, y) {
            count += 1;
            complex += u32::from(record.complex.is_some());
        }
    })
    .map_err(error)?;
    let bytes = map_fields::bytes(&header, count, complex).map_err(error)?;
    let mut out = vec![0u8; bytes as usize];
    let length = map_fields::write(&header, &mut played, &mut out).map_err(error)?;
    assert_eq!(length, bytes, "as measured");
    let read = played.file.as_ref().is_none_or(|file| file.asked == file.counts());
    assert!(read, "every cell of the file was asked for, once");
    assert!(length as usize >= 36, "the map's own words at least");
    assert!(scenario::map::Map::parse_versioned(&out, version).is_ok(), "it reads back");
    assert!(count >= complex, "complex ones among them");
    Ok(out)
}

/// A blank map's header at the world's sides, in the original's own format.
fn blank_header(world: &World<'_>) -> Header {
    let (side_a, side_b) = world.map().sides();
    let (major, minor) = crate::original_saves::ORIGINAL_FORMAT;
    let header = Header {
        side_a,
        side_b,
        tile_players: scenario::blank::PLAYERS,
        complex_flag: major != 0 || minor >= 0xe6,
        mesh_seed: 0,
        default_terrain: 0,
        word_181730: 0,
        cliff_set: 0,
    };
    assert!(header.complex_flag, "the format's doppelgangers carry +0x6c");
    assert!(side_a >= 1 && side_b >= 1, "a map");
    header
}

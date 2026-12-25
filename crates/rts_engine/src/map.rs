//! The world map: tiles, heights, passability and visibility (see `notes/world.md`).
//!
//! An `A`×`B` map lies on an `N`×`N` grid, `N = A + B`, of which a diamond is on the map. World
//! coordinates are tile units: tile `(x, y)` covers `[x, x + 1) × [y, y + 1)`, and heights use
//! the same unit, with sea level at 0. Heights live on the `(N + 1)²` vertices.
//!
//! The map never allocates: the caller provides [`Storage`] once, sized by [`counts`].

/// The largest `A + B`; the largest campaign map is 225 + 165.
pub const SIDE_MAX: u32 = 512;
/// Tile classes, which decide passability (`dbterrain` `tile_class`, then the depth rule).
pub const TILE_CLASS_COUNT: usize = 12;
pub const TILE_CLASS_DEEP_WATER: u8 = 1;
pub const TILE_CLASS_SHALLOW_WATER: u8 = 10;
pub const TILE_CLASS_CLIFF: u8 = 9;
/// Ground is flat for building when its corners span at most this share of the map's height
/// scale (`DAT_0082c5f0`).
const FLAT_SHARE: f32 = 0.7;

/// Whether corner heights from `low` to `high` are flat ground. The original compares their
/// difference with the product on the x87 stack, neither stored (`fsub`, `fmul`, `fcompp` at
/// 005186f8 to 00518706), so both are exact to 53 bits, not rounded to `f32`.
fn span_flat(low: f32, high: f32) -> bool {
    assert!(low <= high, "a range of heights");
    let bound = f64::from(FLAT_SHARE) * f64::from(crate::cliffs::SCALE);
    assert!(bound > 0.0, "some slope is flat");
    f64::from(high) - f64::from(low) <= bound
}
/// A corner this far above its tile's lowest is raised (`DAT_00825998`, 0x3ecccccd).
const RAISED_HEIGHT: f32 = f32::from_bits(0x3ecc_cccd);
/// A tile whose lowest corner is below this is deep water: 0.75 times the map's height scale,
/// 1/√6 (`EETile::ComputeTileClass` 00516e8c). The original compares the corner with the
/// unrounded product (00516ed1 to 00516edf, −0.306186206638813 for the scale 0x3ed105eb), which
/// lies between two singles; "below it" is "below the upper one", 0xbe9cc470.
pub const DEEP_WATER_DEPTH: f32 = f32::from_bits(0xbe9c_c470);
/// The longest line of sight the game allows (`DAT_008315ec`).
pub const SIGHT_RADIUS_MAX: f32 = 32.0;
const SIGHT_TILES_MAX: u32 = 32;
const _: () = assert!(SIGHT_TILES_MAX as f32 == SIGHT_RADIUS_MAX);
/// The rows a sight disk spans at most.
const DISK_ROWS_MAX: usize = 2 * SIGHT_TILES_MAX as usize + 1;

/// The class a tile with these corner heights takes when given `class`
/// (`EETile::ComputeTileClass` 00516e8c, the tile's slot 5, which every paint goes through):
/// `class` itself on dry ground, otherwise deep or shallow water by the depth rule.
pub fn depth_class(corners: [f32; 4], class: u8) -> u8 {
    let lowest = corners.iter().fold(corners[0], |low, h| if *h < low { *h } else { low });
    assert!(corners.iter().all(|h| *h >= lowest), "the lowest");
    stored_depth_class(lowest, corners, class)
}

/// [`depth_class`] by the lowest corner the tile stores (`+0x10`), which is what the original
/// asks: it reads the four corners only to count the dry ones. The two part where heights were
/// set with the tile left as it was ([`Map::set_heights`]).
fn stored_depth_class(lowest: f32, corners: [f32; 4], class: u8) -> u8 {
    let dry = corners.iter().filter(|h| **h >= 0.0).count();
    let class = if lowest >= 0.0 {
        class
    } else if lowest < DEEP_WATER_DEPTH {
        TILE_CLASS_DEEP_WATER
    } else if dry < 3 {
        TILE_CLASS_SHALLOW_WATER
    } else {
        class
    };
    assert!(dry <= 4, "four corners");
    assert!(lowest >= 0.0 || class != TILE_CLASS_CLIFF || dry >= 3, "no cliff under water");
    class
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tile {
    /// A `dbterrain.terrain` position.
    pub terrain: u8,
    /// The tile's class, `0..TILE_CLASS_COUNT`.
    pub class: u8,
    pub on_map: bool,
    /// Objects on the tile that block movers (`notes/world.md` 3.3.1), recounted from the
    /// units each tick: trees, which some movers pass, and everything else.
    pub blockers: u8,
    pub trees: u8,
    /// Living gate parts on the tile, counted with the blockers: whether they let a mover
    /// through depends on the mover and the gate (`notes/world.md` 3.3.1), which the game
    /// asks of each.
    pub gates: u8,
    /// The land or water area the game labelled the tile with (0 for none): a derived label
    /// the game rebuilds from the tiles' classes, so it is neither hashed nor saved.
    pub area: u16,
    /// The path sub-sector the game cut the tile into (0 for none): derived like `area`, from
    /// the classes and what stands on the tiles, so it is neither hashed nor saved.
    pub sub_sector: u16,
    /// The tile's signed byte (`EETile+0x14`): on water, how near the shore it lies, negative on
    /// a shore tile and positive beside one; on land, ten for each tree in the 3 by 3 block
    /// around it. Written by the game's map analysis (`FUN_00426577`), derived like `area`.
    pub value: i8,
    /// The hill the game's map analysis put the tile in (0 for none): derived like `area`.
    pub hill: u16,
    /// The forest the game's map analysis put the tile in (0 for none), which keeps it until
    /// the last tree with wood on it is used up: derived like `area`.
    pub forest: u16,
    /// The path area whose point set holds the tile (0 for none): derived like `area`, kept as
    /// the map analysis's upkeep moves tiles between path areas.
    pub path_area: u16,
    /// The choke point the game's map analysis found the tile in (0 for none): derived like
    /// `area`, from the areas and the forests.
    pub choke: u16,
    /// The tile's stored lowest corner (`RTSTile+0x10`) as `f32` bits: what the file holds,
    /// set again from the four corners whenever a vertex changes (`FUN_00517f1d`), but by a
    /// building's levelling and a runway strip only for the tiles they cover, so a tile beside
    /// them keeps its value ([`Map::lowest`]).
    pub lowest_bits: u32,
    /// Whether the terrain mesh's entry for the tile says water (its byte `+3` is not 0): what
    /// the file holds, set again with the lowest corner whenever a vertex changes
    /// (`FUN_00517f1d`), but not by a runway strip, which leaves the water it raised marked
    /// ([`Map::is_water`]).
    pub water: bool,
}

impl Tile {
    /// What the tile is, in a word: its terrain, its class, whether it is on the map or
    /// marked water, and its stored lowest corner. With [`Tile::labels`], every field.
    pub fn ground(&self) -> u64 {
        let Tile { terrain, class, on_map, lowest_bits, water, .. } = *self;
        let flags = u64::from(on_map) | u64::from(water) << 1;
        let kind = u64::from(terrain) | u64::from(class) << 8 | flags << 16;
        assert!(kind >> 18 == 0, "below the corner");
        let word = kind | u64::from(lowest_bits) << 32;
        assert_eq!(word >> 32, u64::from(lowest_bits), "the corner above");
        word
    }

    /// What is derived on the tile, in three words: the counts of what stands on it and the map
    /// analysis's labels.
    pub fn labels(&self) -> [u64; 3] {
        let Tile {
            terrain: _,
            class: _,
            on_map: _,
            blockers,
            trees,
            gates,
            area,
            sub_sector,
            value,
            hill,
            forest,
            path_area,
            choke,
            lowest_bits: _,
            water: _,
        } = *self;
        let bytes = [blockers, trees, gates, value.to_ne_bytes()[0]];
        let counts = u64::from(u32::from_le_bytes(bytes));
        let halves =
            |a: u16, b: u16, c: u16| u64::from(a) | u64::from(b) << 16 | u64::from(c) << 32;
        let labels = [counts, halves(area, sub_sector, hill), halves(forest, path_area, choke)];
        assert!(counts >> 32 == 0, "four bytes");
        assert!(labels[1] >> 48 == 0 && labels[2] >> 48 == 0, "three halves each");
        labels
    }
}

/// Caller-provided storage, each slice exactly as long as [`counts`] says.
#[derive(Debug)]
pub struct Storage<'a> {
    pub tiles: &'a mut [Tile],
    pub heights: &'a mut [f32],
    pub visibility: &'a mut [u16],
}

/// The tiles, vertices and visibility counters a map of `side = A + B` needs for `players`.
pub fn counts(side: u32, players: u32) -> (u32, u32, u32) {
    assert!((4..=SIDE_MAX).contains(&side));
    assert!(players >= 1 && players as usize <= crate::PLAYER_COUNT_MAX);
    (side * side, (side + 1) * (side + 1), players * side * side)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    TooLarge,
    /// Storage of the wrong size.
    Storage,
    /// A tile's terrain has no class: not a `dbterrain` record the caller knows.
    UnknownTerrain(u8),
    /// A terrain class outside `0..TILE_CLASS_COUNT`.
    BadClass(u8),
    NotFinite,
    Scenario(scenario::Error),
}

#[derive(Debug)]
pub struct Map<'a> {
    side_a: u32,
    side_b: u32,
    side: u32,
    players: u32,
    tiles: &'a mut [Tile],
    heights: &'a mut [f32],
    visibility: &'a mut [u16],
    /// Stamps so far, each [`Map::stamp`] and [`Map::restamp`] one, and for each player the
    /// number of its last unseeing stamp: the only kind that lowers a counter. A source whose
    /// disk was stamped at `n`, with no unseeing for its player after, still has every tile
    /// of its disk at 2 or more ([`Map::lowered_since`]).
    stamps: u64,
    lowered: [u64; crate::PLAYER_COUNT_MAX],
    /// For each player, how many counters a sight has taken from unexplored (low byte 0) to
    /// seen, wrapping: the first sights `EEPlayer::SeeTile` (00559153) counts as tiles
    /// explored. A running count the game reads the change of around a stamp
    /// ([`Map::first_sights`]); neither hashed nor saved.
    first_sights: [u32; crate::PLAYER_COUNT_MAX],
    /// The rows of tiles holding a blocker, tree or gate count, a bit each: the counts are
    /// cleared and counted afresh every tick, and clearing only these rows leaves the rest of
    /// the map's tiles, most of them, untouched. Derived: neither hashed nor saved.
    counted_rows: [u64; ROW_WORDS],
    /// Each row's tiles on the map as one span of columns, first and end (none: equal), when
    /// every row's are one span, as a diamond's are: a sight's stamp then touches the counters
    /// of the span alone without reading the tiles, which are wide and far apart. `None`
    /// before the tiles are placed, or for a map whose rows are not spans. Derived.
    on_map_rows: Option<[(u16, u16); SIDE_MAX as usize]>,
    /// The word the map keeps from its script (`+0x181730`), as the file has it: what kind of
    /// map the game's rules take it for. 0 for a map made here, whose maker says.
    characteristics: u32,
}

/// Words of [`Map::counted_rows`]: a bit for each row of the largest map.
const ROW_WORDS: usize = (SIDE_MAX as usize).div_ceil(64);
const _: () = assert!(ROW_WORDS * 64 >= SIDE_MAX as usize, "a bit for every row");

impl<'a> Map<'a> {
    /// A scenario's map. `classes[t]` is the class of `dbterrain` position `t`.
    pub fn load(
        source: &scenario::map::Map<'_>,
        classes: &[u8],
        players: u32,
        storage: Storage<'a>,
    ) -> Result<Map<'a>, LoadError> {
        if let Some(class) = classes.iter().find(|c| usize::from(**c) >= TILE_CLASS_COUNT) {
            return Err(LoadError::BadClass(*class));
        }
        let mut map = Map::empty(source.side_a, source.side_b, players, storage)?;
        map.characteristics = source.word_181730;
        let mut failed = None;
        let side = map.side;
        let cells = source.terrain(&mut |cell| match classes.get(usize::from(cell.terrain)) {
            Some(class) if cell.x < side && cell.y < side => {
                let tile = &mut map.tiles[index(cell.y * side + cell.x)];
                *tile =
                    Tile { terrain: cell.terrain, class: *class, on_map: true, ..Tile::default() };
            }
            _ => failed = Some(LoadError::UnknownTerrain(cell.terrain)),
        });
        source.vertices(&mut |vertex| {
            if !vertex.height.is_finite() || vertex.x > side || vertex.y > side {
                failed = Some(LoadError::NotFinite);
            } else {
                map.heights[index(vertex.y * (side + 1) + vertex.x)] = vertex.height;
            }
        });
        if let Some(error) = failed {
            return Err(error);
        }
        map.derive_lowest();
        map.restore_lowest(source);
        map.restore_water(source);
        map.classify_water();
        map.seed_explored(source);
        assert!(map.tiles.iter().all(|t| usize::from(t.class) < TILE_CLASS_COUNT));
        let on_map = map.tiles.iter().filter(|t| t.on_map).count();
        assert_eq!(on_map, index(cells), "every cell the scenario holds is on the map, once");
        map.index_on_map();
        Ok(map)
    }

    /// Marks explored, for each player the file records counters for, every tile whose
    /// recorded counter has a nonzero low byte, as the game's start does for every loaded
    /// file, scenario or saved game (`CreatePlayers_0052f327` calls
    /// `RTSMap::SeedPlayerVisibilityFromTiles` 00519022 for each player whose index is below
    /// the map's stored player count, `+0x181700`, when the world's loaded flag `+0x4fc` is set,
    /// which `LoadSavedGameFile_0053dfe7` sets on every successful load). The seed sets the
    /// counter to 1 outright (`RTSTile::SetPlayerVisibilityCounter` 0051979c), before any unit
    /// lays its sight down, so what the file's units saw is explored and seen again as they
    /// take their places. Tiles are visited column by column, which changes nothing here.
    fn seed_explored(&mut self, source: &scenario::map::Map<'_>) {
        let (side, players) = (self.side, self.players.min(source.tile_players()));
        let mut seeded = 0u32;
        source.counters(&mut |x, y, player, counter| {
            if player < players && x < side && y < side && counter & 0xff != 0 {
                self.visibility[index(player * side * side + y * side + x)] = 1;
                seeded += 1;
            }
        });
        assert!(seeded <= players * side * side, "a counter a tile and player at most");
        assert!(players <= self.players, "the map's own players");
    }

    /// Every tile's stored lowest corner from its four corners (`FUN_00517f1d`), as a map
    /// built from heights alone has it, and with it whether it is water.
    fn derive_lowest(&mut self) {
        for y in 0..self.side {
            for x in 0..self.side {
                let low = self.corner_lowest(x, y);
                let tile = &mut self.tiles[index(y * self.side + x)];
                (tile.lowest_bits, tile.water) = (low.to_bits(), low < 0.0);
            }
        }
        assert!(self.tiles.iter().all(|t| f32::from_bits(t.lowest_bits).is_finite()));
        assert_eq!(self.tiles.len(), index(self.side * self.side), "a tile per cell");
    }

    /// Each tile's stored lowest corner as the file holds it (`RTSTile::Restore` 00519eb8 reads
    /// the tile's `+0x10` outright): what a saved game levelled stays levelled beside the
    /// buildings too. A value that is not finite keeps the one from the corners.
    fn restore_lowest(&mut self, source: &scenario::map::Map<'_>) {
        let side = self.side;
        let mut restored = 0u32;
        source.tiles(&mut |tile| {
            if tile.x < side && tile.y < side && tile.elevation.is_finite() {
                self.tiles[index(tile.y * side + tile.x)].lowest_bits = tile.elevation.to_bits();
                restored += 1;
            }
        });
        assert!(restored <= side * side, "a value a tile at most");
        assert!(self.tiles.iter().all(|t| f32::from_bits(t.lowest_bits).is_finite()));
    }

    /// Each tile's water mark as the file holds it: `GETerrainMesh::Load` reads the tile's second
    /// byte, which our reader calls its variant, straight into the mesh entry's `+3`.
    fn restore_water(&mut self, source: &scenario::map::Map<'_>) {
        let side = self.side;
        let mut restored = 0u32;
        source.terrain(&mut |cell| {
            if cell.x < side && cell.y < side {
                self.tiles[index(cell.y * side + cell.x)].water = cell.variant != 0;
                restored += 1;
            }
        });
        assert!(restored <= side * side, "a mark a tile at most");
        assert_eq!(self.tiles.len(), index(side * side), "a tile per cell");
    }

    /// A flat map of one terrain and class, for tests and the simulator.
    pub fn flat(
        side_a: u32,
        side_b: u32,
        players: u32,
        class: u8,
        storage: Storage<'a>,
    ) -> Result<Map<'a>, LoadError> {
        if usize::from(class) >= TILE_CLASS_COUNT {
            return Err(LoadError::BadClass(class));
        }
        let map = Map::empty(side_a, side_b, players, storage)?;
        let side = map.side;
        let walked = scenario::map::for_each_tile(side_a, side_b, &mut |x, y| {
            map.tiles[index(y * side + x)] =
                Tile { terrain: 0, class, on_map: true, ..Tile::default() };
        })
        .map_err(LoadError::Scenario)?;
        assert!(map.tiles.iter().any(|t| t.on_map));
        assert_eq!(map.tiles.iter().filter(|t| t.on_map).count(), index(walked));
        let mut map = map;
        map.index_on_map();
        Ok(map)
    }

    /// A map from generated data (a random map): each vertex's height in world units from
    /// `height(x, y)` over the `(N + 1)²` vertices, each on-map tile's terrain and class from
    /// `tile(x, y)`, then the depth rule for water.
    pub fn generated(
        side_a: u32,
        side_b: u32,
        players: u32,
        height: &mut dyn FnMut(u32, u32) -> f32,
        tile: &mut dyn FnMut(u32, u32) -> (u8, u8),
        storage: Storage<'a>,
    ) -> Result<Map<'a>, LoadError> {
        let mut map = Map::empty(side_a, side_b, players, storage)?;
        let (side, row) = (map.side, map.side + 1);
        assert_eq!(side, side_a + side_b);
        assert_eq!(map.heights.len(), index(row * row));
        for y in 0..row {
            for x in 0..row {
                let z = height(x, y);
                if !z.is_finite() {
                    return Err(LoadError::Storage);
                }
                map.heights[index(y * row + x)] = z;
            }
        }
        let mut bad = None;
        let walked = scenario::map::for_each_tile(side_a, side_b, &mut |x, y| {
            let (terrain, class) = tile(x, y);
            if usize::from(class) >= TILE_CLASS_COUNT {
                bad = Some(class);
            }
            map.tiles[index(y * side + x)] =
                Tile { terrain, class: class.min(11), on_map: true, ..Tile::default() };
        })
        .map_err(LoadError::Scenario)?;
        if let Some(class) = bad {
            return Err(LoadError::BadClass(class));
        }
        map.derive_lowest();
        map.classify_water();
        assert!(walked > 0, "a map has tiles");
        assert_eq!(map.tiles.iter().filter(|t| t.on_map).count(), index(walked));
        assert!(map.heights.iter().all(|h| h.is_finite()));
        map.index_on_map();
        Ok(map)
    }

    fn empty(
        side_a: u32,
        side_b: u32,
        players: u32,
        storage: Storage<'a>,
    ) -> Result<Map<'a>, LoadError> {
        let side = side_a.checked_add(side_b).filter(|s| (4..=SIDE_MAX).contains(s));
        let side = side.ok_or(LoadError::TooLarge)?;
        let (tiles, vertices, visibility) = counts(side, players);
        let sized = storage.tiles.len() == index(tiles)
            && storage.heights.len() == index(vertices)
            && storage.visibility.len() == index(visibility);
        if !sized {
            return Err(LoadError::Storage);
        }
        storage.tiles.fill(Tile::default());
        storage.heights.fill(0.0);
        storage.visibility.fill(0);
        let map = Map {
            side_a,
            side_b,
            side,
            players,
            tiles: storage.tiles,
            heights: storage.heights,
            visibility: storage.visibility,
            stamps: 0,
            lowered: [0; crate::PLAYER_COUNT_MAX],
            first_sights: [0; crate::PLAYER_COUNT_MAX],
            counted_rows: [0; ROW_WORDS],
            on_map_rows: None,
            characteristics: 0,
        };
        assert_eq!(map.tiles.len(), index(side * side));
        Ok(map)
    }

    /// The depth rule (`EETile::virtual_5`): a tile whose lowest corner is below sea level is
    /// deep water past [`DEEP_WATER_DEPTH`], or shallow water when fewer than three corners are
    /// at or above sea level; otherwise it keeps its terrain's class.
    fn classify_water(&mut self) {
        for y in 0..self.side {
            for x in 0..self.side {
                let tile = self.tiles[index(y * self.side + x)];
                if tile.on_map {
                    self.tiles[index(y * self.side + x)].class = self.depth_class(x, y, tile.class);
                }
            }
        }
        assert!(self.tiles.iter().all(|t| usize::from(t.class) < TILE_CLASS_COUNT));
        assert!(self.tiles.iter().all(|t| t.on_map || t.class == 0), "off-map tiles stay blank");
    }

    /// The class tile `(x, y)` takes when given `class` ([`stored_depth_class`]). A loaded map
    /// has the stored corners of its file by then (`EEMap::Restore` 0051241d reads the tiles
    /// first), so a tile of a saved game may be deep water under corners raised since.
    fn depth_class(&self, x: u32, y: u32, class: u8) -> u8 {
        assert!(usize::from(class) < TILE_CLASS_COUNT, "a class of the table");
        let taken = stored_depth_class(self.lowest(x, y), self.corners(x, y), class);
        assert!(usize::from(taken) < TILE_CLASS_COUNT, "a class of the table");
        taken
    }

    /// Gives the on-map tile `(x, y)` the class `class` as `EETile::ComputeTileClass` (00516e8c)
    /// does: through the depth rule, so a tile under water takes a water class whatever it is
    /// given. False, changing nothing, off the map or for a class outside the table.
    pub fn classify(&mut self, x: u32, y: u32, class: u8) -> bool {
        if usize::from(class) >= TILE_CLASS_COUNT || self.tile(x, y).is_none() {
            return false;
        }
        let class = self.depth_class(x, y, class);
        assert!(self.set_class(x, y, class), "an on-map tile takes a known class");
        assert!(usize::from(class) < TILE_CLASS_COUNT);
        true
    }

    /// Paints the on-map tile `(x, y)` with terrain `terrain` (a `dbterrain.terrain` position,
    /// the mesh tile record's byte 2: `EEMap::SetTileTerrain_00513941`), keeping its class.
    /// False, changing nothing, off the map.
    pub fn set_terrain(&mut self, x: u32, y: u32, terrain: u8) -> bool {
        if self.tile(x, y).is_none() {
            return false;
        }
        let tile = &mut self.tiles[index(y * self.side + x)];
        assert!(tile.on_map, "only tiles of the map are painted");
        tile.terrain = terrain;
        assert_eq!(self.tiles[index(y * self.side + x)].terrain, terrain);
        true
    }

    /// Asserts the map's shape, which the readers called for every tile and unit rely on
    /// without asking (`metrics-hot.tsv`): the world asks it once a tick.
    pub fn check_shape(&self) {
        assert_eq!(self.side, self.side_a + self.side_b, "the grid's side");
        assert!((4..=SIDE_MAX).contains(&self.side), "a bounded side");
        assert!((1..=crate::PLAYER_COUNT_MAX).contains(&index(self.players)), "players");
        assert_eq!(self.visibility.len(), index(self.players * self.side * self.side));
        assert_eq!(self.heights.len(), index((self.side + 1) * (self.side + 1)));
        assert_eq!(self.tiles.len(), index(self.side * self.side));
    }

    /// The heights at a tile's corners: `(x, y)`, `(x + 1, y)`, `(x, y + 1)`, `(x + 1, y + 1)`.
    /// The caller has the tile on the grid.
    pub fn corners(&self, x: u32, y: u32) -> [f32; 4] {
        let row = self.side + 1;
        let at = |x: u32, y: u32| self.heights[index(y * row + x)];
        [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)]
    }

    pub fn side(&self) -> u32 {
        self.side
    }

    /// The map's two sides, as a map chunk stores them; their sum is [`Map::side`].
    pub fn sides(&self) -> (u32, u32) {
        assert_eq!(self.side_a + self.side_b, self.side, "the grid is both sides across");
        assert!(self.side_a >= 1 && self.side_b >= 1, "a map");
        (self.side_a, self.side_b)
    }

    pub fn tile(&self, x: u32, y: u32) -> Option<Tile> {
        let tile = (x < self.side && y < self.side).then(|| self.tiles[index(y * self.side + x)]);
        tile.filter(|t| t.on_map)
    }

    /// The height stored at vertex `(x, y)`.
    pub fn vertex_height(&self, x: u32, y: u32) -> Option<f32> {
        let height = (x <= self.side && y <= self.side)
            .then(|| self.heights[index(y * (self.side + 1) + x)]);
        assert!(height.is_none_or(f32::is_finite));
        height
    }

    /// The ground height at a point (`GETerrainMesh::GetMeshZ` 1003b6ac, read in the
    /// disassembly of `Low-Level Engine.dll`): the tile is split along its diagonal from
    /// `(0, 0)` to `(1, 1)` (the point is on the lower triangle when `fy < fx`), and the height
    /// interpolated on the triangle holding the point in the original's own steps, on the x87
    /// at 53 bits with its stores to `f32`. With `s = f32(1 − fx)`, `a = f32(h00·s)`,
    /// `b = f32(h11·fx)` and `c = f32(h11·fx + h00·s)` (the diagonal's point at `fx`): below
    /// it, `t = fy / fx` and `(1 − t)(h10·fx + a) + t·c` (the bottom edge's point at `fx`
    /// toward the diagonal's); above it, `u = (fy − fx) / s` and `u(h01·s + b) + (1 − u)c`.
    /// `None` off the grid.
    pub fn height_at(&self, x: f32, y: f32) -> Option<f32> {
        // The caller stores the returned `st(0)` as a float.
        self.mesh_height(x, y).map(crate::scalar::X87::store)
    }

    /// [`Map::height_at`] as `GetMeshZ` returns it, unrounded on the x87 stack, for a caller
    /// that goes on computing with it before it stores.
    #[allow(clippy::many_single_char_names, reason = "the interpolation's own terms")]
    #[allow(clippy::cast_possible_truncation, reason = "the original's stores to `f32`")]
    pub fn mesh_height(&self, x: f32, y: f32) -> Option<crate::scalar::X87> {
        let (tile_x, tile_y) = (floor(x, self.side)?, floor(y, self.side)?);
        // `fsubr` of the integer from the coordinate: exact at 53 bits.
        let (fx, fy) = (f64::from(x) - f64::from(tile_x), f64::from(y) - f64::from(tile_y));
        let [h00, h10, h01, h11] = self.corners(tile_x, tile_y).map(f64::from);
        let s = f64::from((1.0 - fx) as f32);
        let low = h00 * s;
        let a = f64::from(low as f32);
        let high = h11 * fx;
        let b = f64::from(high as f32);
        let c = f64::from((high + low) as f32);
        let height = if fy < fx {
            let t = fy / fx;
            (1.0 - t) * (h10 * fx + a) + t * c
        } else {
            let u = (fy - fx) / s;
            u * (h01 * s + b) + (1.0 - u) * c
        };
        Some(crate::scalar::X87::load_double(height))
    }

    /// The map's width and height in diamond tiles (`+0x1816f8`, `+0x1816f4`;
    /// `notes/world.md` 1.2): the grid's side is their sum.
    pub fn dimensions(&self) -> (u32, u32) {
        assert_eq!(self.side, self.side_a + self.side_b, "the grid's side");
        assert!(self.side_a > 0 && self.side_b > 0, "a map has both sides");
        (self.side_a, self.side_b)
    }

    /// Whether tile `(x, y)` of the grid is flat (`RTSMap::IsTileFlat` 00518610): its corner
    /// heights within 0.7 × the map's height scale ([`span_flat`]).
    pub fn tile_flat(&self, x: u32, y: u32) -> bool {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        let corners = self.corners(x, y);
        let (mut low, mut high) = (corners[0], corners[0]);
        for height in corners {
            low = if height < low { height } else { low };
            high = if height > high { height } else { high };
        }
        assert!(low <= high, "a range of heights");
        span_flat(low, high)
    }

    /// Whether a unit whose class passes the tile classes in `passes` may stand on tile
    /// `(x, y)` (`IsTilePassable`, before objects on the tile are consulted). Tiles at the
    /// map's edge (any side neighbor off the map) never are; the original's edge test is
    /// described only as "the four edge lines", so this reading is an assumption.
    pub fn passable(&self, x: u32, y: u32, passes: &[bool; TILE_CLASS_COUNT]) -> bool {
        let Some(tile) = self.tile(x, y) else { return false };
        let inside = |dx: i32, dy: i32| {
            let (nx, ny) = (x.checked_add_signed(dx), y.checked_add_signed(dy));
            nx.zip(ny).and_then(|(nx, ny)| self.tile(nx, ny)).is_some()
        };
        let interior = inside(-1, 0) && inside(1, 0) && inside(0, -1) && inside(0, 1);
        assert!(usize::from(tile.class) < TILE_CLASS_COUNT);
        interior && passes[usize::from(tile.class)]
    }

    /// Whether a building `size` tiles square fits with its corner at `(x, y)`: every tile on
    /// the map, none of it water or cliff, and the ground flat, its corner heights within
    /// 0.7 × the map's height scale (`FUN_00518610`, `FUN_00638d2a`).
    pub fn fits(&self, x: u32, y: u32, size: u32) -> bool {
        assert!((1..=16).contains(&size));
        let (Some(end_x), Some(end_y)) = (x.checked_add(size), y.checked_add(size)) else {
            return false;
        };
        if end_x > self.side || end_y > self.side {
            return false;
        }
        assert!(end_x <= self.side && end_y <= self.side, "the footprint lies on the grid");
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for ty in y..end_y {
            for tx in x..end_x {
                let Some(tile) = self.tile(tx, ty) else { return false };
                if matches!(
                    tile.class,
                    TILE_CLASS_DEEP_WATER | TILE_CLASS_SHALLOW_WATER | TILE_CLASS_CLIFF
                ) {
                    return false;
                }
                for height in self.corners(tx, ty) {
                    low = if height < low { height } else { low };
                    high = if height > high { height } else { high };
                }
            }
        }
        assert!(low <= high);
        span_flat(low, high)
    }

    /// How many players' counters the map keeps.
    pub fn players(&self) -> u32 {
        assert!(self.players >= 1 && self.players as usize <= crate::PLAYER_COUNT_MAX);
        assert_eq!(self.visibility.len(), index(self.players * self.side * self.side));
        self.players
    }

    /// Player `player`'s counter for tile `(x, y)` as the original reads it, its low byte: 0
    /// unexplored, 1 explored, `n ≥ 2` seen by `n - 1` sources (modulo 256).
    pub fn visibility(&self, player: u32, x: u32, y: u32) -> u16 {
        assert!(player < self.players && x < self.side && y < self.side);
        // Every reader in the original takes the low byte only (`RTSTile::See`, `GetChecksum`).
        let counter = self.visibility[index(player * self.side * self.side + y * self.side + x)];
        counter & 0xff
    }

    /// Which of `players` (a bit each) see some tile of the square of side `size` from the corner
    /// `(x, y)`: a counter of 2 or more ([`Map::visibility`]) on a tile of the map. Tiles past
    /// the grid or off the map are seen by nobody. Each tile is looked up once for all the
    /// players: the fog's memory asks this of every tree each tick.
    pub fn seen_among(&self, (x, y): (u32, u32), size: u32, players: u32) -> u32 {
        let grid = index(self.side * self.side);
        let counters = self.counters();
        assert!(players >> self.players == 0, "players of the map");
        assert!(size <= self.side, "a footprint on the grid");
        let mut seen = 0u32;
        for row in y..y.saturating_add(size).min(self.side) {
            for column in x..x.saturating_add(size).min(self.side) {
                if self.tile(column, row).is_none() {
                    continue;
                }
                let at = index(row * self.side + column);
                let mut left = players & !seen;
                while left != 0 {
                    let player = left.trailing_zeros();
                    seen |= u32::from(counters[index(player) * grid + at] & 0xff >= 2) << player;
                    left &= left - 1;
                }
            }
        }
        seen
    }

    /// Player `player`'s counters for row `y` of the grid, for a walk of the whole map; a reader
    /// takes each one's low byte, as [`Map::visibility`] does.
    pub fn counters_row(&self, player: u32, y: u32) -> &[u16] {
        assert!(player < self.players, "a player of the map");
        assert!(y < self.side, "a row of the grid");
        let from = index((player * self.side + y) * self.side);
        &self.counters()[from..from + index(self.side)]
    }

    /// A source at `(center_x, center_y)` with sight `radius` starts seeing (or, with `see`
    /// false, stops seeing) its disk of tiles. First sight takes a tile from 0 to 2; losing
    /// sight never takes it below 1, so explored stays explored.
    ///
    /// The disk is the original's ring table (`FUN_005f88cf`, `StampLineOfSight_005f8554`): the
    /// radius rounds to the nearest whole tile, ties to even, and every whole offset `(a, b)`
    /// with `a² + b² ≤ R²` sees the tile `floor(center + (a, b))`.
    pub fn stamp(
        &mut self,
        player: u32,
        center_x: f32,
        center_y: f32,
        radius: f32,
        see: bool,
    ) -> u32 {
        let op = if see { Stamp::See } else { Stamp::Unsee };
        let touched = self.stamp_with(player, (center_x, center_y), radius, op);
        assert!(touched <= self.side * self.side, "tiles of the map");
        touched
    }

    /// One tile's counter for `player`, seen (`RTSTile::See` 00519f4f) or unseen
    /// (`RTSTile::Unsee` 00519e26), as a unit's footprint is seen tile by tile
    /// (`EEComplexUnit::virtual_15` 005ea210). A tile off the grid or off the map is skipped, as
    /// the original's null tile is. Returns whether a counter was touched.
    pub fn stamp_tile(&mut self, player: u32, x: u32, y: u32, see: bool) -> bool {
        assert!(player < self.players, "a player of the map");
        self.stamps += 1;
        if !see {
            self.lowered[index(player)] = self.stamps;
        }
        if self.tile(x, y).is_none() {
            return false;
        }
        let at = index(player * self.side * self.side + y * self.side + x);
        let tile = &self.tiles[index(y * self.side + x)..=index(y * self.side + x)];
        let op = if see { Stamp::See } else { Stamp::Unsee };
        let first = &mut self.first_sights[index(player)];
        let touched = stamp_row(tile, &mut self.visibility[at..=at], op, first);
        assert_eq!(touched, 1, "a tile on the map");
        assert!(self.lowered[index(player)] <= self.stamps, "stamps are numbered in turn");
        true
    }

    /// A source that stays at `(center_x, center_y)` stops seeing its disk and starts again,
    /// as a unit moving within its tile does, in one pass: exactly [`Map::stamp`] with `see`
    /// false then true. A tile above 1 keeps its count (down one, then up one); a tile at 0 or
    /// 1, which the source no longer counted on (its sight changed), becomes 2.
    pub fn restamp(&mut self, player: u32, center_x: f32, center_y: f32, radius: f32) -> u32 {
        assert!(player < self.players, "a player of the map");
        assert!(center_x.is_finite() && center_y.is_finite(), "a source on the map");
        let touched = self.stamp_with(player, (center_x, center_y), radius, Stamp::Again);
        assert!(touched <= self.side * self.side, "tiles of the map");
        touched
    }

    /// One half of a source's move by at most a tile on each axis (`MoveLineOfSight_005f8cc4`):
    /// with `see`, the source at `center` starts seeing the tiles of its outer rings `R − 1`
    /// and `R` (`SeeLineOfSightRingDelta_005f86f4`); without, the source at `center` stops
    /// seeing them (`UnseeLineOfSightRingDelta_005f8afc`). Either way only the offsets whose
    /// point `center + (a, b)` lies farther than `R` from `other`, the source's place on the
    /// other side of the move, are touched, so the two halves are exactly the new disk less the
    /// old and the old less the new. `R` is the radius rounded as [`Map::stamp`] rounds it.
    /// Returns how many counters were touched.
    pub fn stamp_ring_delta(
        &mut self,
        player: u32,
        center: (f32, f32),
        other: (f32, f32),
        radius: f32,
        see: bool,
    ) -> u32 {
        assert!(player < self.players, "a player of the map");
        assert!((center.0 - other.0).abs() <= 1.0 && (center.1 - other.1).abs() <= 1.0);
        self.stamps += 1;
        if !see {
            self.lowered[index(player)] = self.stamps;
        }
        #[allow(clippy::cast_possible_truncation, reason = "a whole number of at most 32")]
        let rings = sight_rings(radius) as i32;
        // Rings R − 1 and R: offsets with (R − 2)² < a² + b² ≤ R² (ring −1 is no ring).
        let inner = if rings >= 2 { (rings - 2) * (rings - 2) } else { -1 };
        let reach = (rings * rings) as f32;
        let base = player * self.side * self.side;
        let (mut touched, mut explored) = (0u32, 0u32);
        for a in -rings..=rings {
            for b in -rings..=rings {
                let distance = a * a + b * b;
                if distance > rings * rings || distance <= inner {
                    continue;
                }
                let (x, y) = (center.0 + a as f32, center.1 + b as f32);
                // Whole and half numbers far below 2^24: exact in f32 as on the x87.
                let far = (x - other.0) * (x - other.0) + (y - other.1) * (y - other.1);
                if reach >= far {
                    continue;
                }
                let (Ok(x), Ok(y)) = (u32::try_from(floor_whole(x)), u32::try_from(floor_whole(y)))
                else {
                    continue;
                };
                if x >= self.side || y >= self.side || !self.tiles[index(y * self.side + x)].on_map
                {
                    continue;
                }
                let counter = &mut self.visibility[index(base + y * self.side + x)];
                explored += u32::from(see && *counter & 0xff == 0);
                *counter = if see { crate::map::see(*counter) } else { unsee(*counter) };
                touched += 1;
            }
        }
        assert!(touched <= (2 * SIGHT_TILES_MAX + 1).pow(2), "an offset a tile");
        assert!(explored <= touched, "a first sight is a touch");
        let first = &mut self.first_sights[index(player)];
        *first = first.wrapping_add(explored);
        touched
    }

    /// How many of `player`'s counters a sight has taken from unexplored to seen so far,
    /// wrapping: the change across a stamp is the tiles it explored, which
    /// `EEPlayer::SeeTile` (00559153) and `AddOwnSight` (00559241) count for their player
    /// (statistic 24) and a sharer's or a raw sight does not.
    pub fn first_sights(&self, player: u32) -> u32 {
        self.first_sights[index(player)]
    }

    /// The number of the latest stamp ([`Map::stamp`], [`Map::restamp`]), 0 before any.
    pub fn stamps(&self) -> u64 {
        assert!(index(self.players) <= self.lowered.len(), "a last unseeing per player");
        assert!(self.lowered.iter().all(|at| *at <= self.stamps), "stamps are numbered in turn");
        self.stamps
    }

    /// Every tile, row by row, for a check that two worlds hold the same map.
    pub fn tiles(&self) -> &[Tile] {
        assert_eq!(self.tiles.len(), index(self.side * self.side), "a tile per cell");
        assert!(self.side >= 4);
        self.tiles
    }

    /// The word a file's map keeps from its script (`+0x181730`).
    pub fn characteristics(&self) -> u32 {
        assert!(self.side >= 4, "a map");
        self.characteristics
    }

    /// The map's shape: its two sides as the scenario gives them, the tiles of a row and the
    /// players it counts sight for. Taken apart whole, so that a new field does not compile
    /// until a digest of the map covers it here or beside its tiles, heights and counters.
    pub fn shape(&self) -> [u32; 4] {
        let Map {
            side_a,
            side_b,
            side,
            players,
            tiles: _,
            heights: _,
            visibility: _,
            // Numbers of this map's own stamps, for the sight caches alone.
            stamps: _,
            lowered: _,
            // A running count read only across a stamp.
            first_sights: _,
            // Derived from the tiles' counts and shape.
            counted_rows: _,
            on_map_rows: _,
            // Read once, by whom it is for, which keeps its own.
            characteristics: _,
        } = self;
        assert!(side_a + side_b == *side, "the sides' sum");
        assert!(*players > 0, "somebody sees");
        [*side_a, *side_b, *side, *players]
    }

    /// Each player's last unseeing stamp ([`Map::lowered_since`]), every slot.
    pub fn lowered(&self) -> &[u64; crate::PLAYER_COUNT_MAX] {
        assert!(index(self.players) <= self.lowered.len(), "a last unseeing per player");
        assert!(self.lowered.iter().all(|at| *at <= self.stamps), "stamps are numbered in turn");
        &self.lowered
    }

    /// Whether any unseeing stamp for `player` came after stamp number `at`. When none did, a
    /// source that saw or restamped its disk at `at` and stands where it stood finds every
    /// tile of it at 2 or more, so restamping it again would change nothing.
    pub fn lowered_since(&self, player: u32, at: u64) -> bool {
        assert!(player < self.players, "a player of the map");
        assert!(at <= self.stamps, "a stamp made");
        self.lowered[index(player)] > at
    }

    /// Finds each row's tiles on the map as one span ([`Map::on_map_rows`]), or none when a
    /// row's are not one span. The tiles' place on the map never changes after loading.
    fn index_on_map(&mut self) {
        let side = index(self.side);
        let mut rows = [(0u16, 0u16); SIDE_MAX as usize];
        for (y, span) in rows.iter_mut().enumerate().take(side) {
            let row = &self.tiles[y * side..(y + 1) * side];
            let first = row.iter().position(|t| t.on_map).unwrap_or(side);
            let end = row.iter().rposition(|t| t.on_map).map_or(first, |last| last + 1);
            if row[first..end].iter().any(|t| !t.on_map) {
                self.on_map_rows = None;
                return;
            }
            let narrow = |at: usize| u16::try_from(at).expect("a column of a map under 512");
            *span = (narrow(first), narrow(end));
        }
        assert!(rows.iter().all(|(first, end)| first <= end), "spans run forward");
        assert!(rows[side..].iter().all(|span| *span == (0, 0)), "no rows past the map");
        self.on_map_rows = Some(rows);
    }

    fn stamp_with(&mut self, player: u32, center: (f32, f32), radius: f32, op: Stamp) -> u32 {
        assert!(player < self.players);
        self.stamps += 1;
        if op == Stamp::Unsee {
            self.lowered[index(player)] = self.stamps;
        }
        let mut spans = [(0u32, 0u32, 0u32); DISK_ROWS_MAX];
        let rows = self.disk_spans(center, radius, &mut spans);
        assert!(rows <= DISK_ROWS_MAX, "a span a row of the disk");
        let base = player * self.side * self.side;
        let mut touched: u32 = 0;
        let explored = &mut self.first_sights[index(player)];
        for &(row, first, last) in &spans[..rows] {
            if let Some(on_map) = &self.on_map_rows {
                // The span's tiles on the map, all of them, with no tile read.
                let (low, end) = on_map[index(row / self.side)];
                let (from, to) = (first.max(u32::from(low)), (last + 1).min(u32::from(end)));
                if from < to {
                    let counters =
                        &mut self.visibility[index(base + row + from)..index(base + row + to)];
                    touched += stamp_span(counters, op, explored);
                }
                continue;
            }
            let tiles = &self.tiles[index(row + first)..=index(row + last)];
            let counters =
                &mut self.visibility[index(base + row + first)..=index(base + row + last)];
            touched += stamp_row(tiles, counters, op, explored);
        }
        assert!(touched <= (2 * SIGHT_TILES_MAX + 2).pow(2));
        touched
    }

    /// Whether every tile on the map of the disk round `center` is at 2 or more in `player`'s
    /// counters: seen, so that restamping the disk ([`Map::restamp`]) would change nothing.
    pub fn disk_seen(&self, player: u32, center: (f32, f32), radius: f32) -> bool {
        assert!(player < self.players, "a player of the map");
        let mut spans = [(0u32, 0u32, 0u32); DISK_ROWS_MAX];
        let rows = self.disk_spans(center, radius, &mut spans);
        let base = player * self.side * self.side;
        let seen = spans[..rows].iter().all(|&(row, first, last)| {
            let tiles = &self.tiles[index(row + first)..=index(row + last)];
            let counters = &self.visibility[index(base + row + first)..=index(base + row + last)];
            tiles.iter().zip(counters).all(|(tile, counter)| !tile.on_map || *counter & 0xff >= 2)
        });
        assert!(rows <= DISK_ROWS_MAX);
        seen
    }

    /// The rows of the sight disk round `center`, clamped to the map, into `spans`: each row's
    /// first tile index and its first and last columns. Returns how many rows.
    fn disk_spans(
        &self,
        (center_x, center_y): (f32, f32),
        radius: f32,
        spans: &mut [(u32, u32, u32); DISK_ROWS_MAX],
    ) -> usize {
        assert!(radius.is_finite() && (0.0..=SIGHT_RADIUS_MAX).contains(&radius));
        assert!(center_x.is_finite() && center_y.is_finite());
        let rings = sight_rings(radius);
        let side = self.side as f32;
        let (low_x, high_x) =
            (clamp_tile(center_x - rings, side), clamp_tile(center_x + rings, side));
        let (low_y, high_y) =
            (clamp_tile(center_y - rings, side), clamp_tile(center_y + rings, side));
        let floor = |value: f32| {
            let low = crate::scalar::round_ties_even(value);
            (if low as f32 > value { low - 1 } else { low }) as f32
        };
        let (origin_x, origin_y) = (floor(center_x), floor(center_y));
        // Every number in the disk test is a whole number far below 2^24, so the test is exact
        // in integers: each row's tiles are a span round the origin's column, found once a row
        // rather than tested tile by tile.
        #[allow(clippy::cast_possible_truncation, reason = "whole numbers under 2^24")]
        let (origin_x, origin_y, rings) = (origin_x as i32, origin_y as i32, rings as i32);
        let mut rows = 0usize;
        for y in low_y..=high_y {
            let dy = i32::try_from(y).expect("a tile under 512") - origin_y;
            let Some(reach) = row_reach(rings * rings - dy * dy) else { continue };
            let (from, to) = (origin_x - reach, origin_x + reach);
            let first = low_x.max(u32::try_from(from).unwrap_or(0));
            let last = u32::try_from(to).map_or(None, |to| Some(high_x.min(to)));
            let Some(last) = last.filter(|last| *last >= first) else { continue };
            spans[rows] = (y * self.side, first, last);
            rows += 1;
        }
        rows
    }

    /// Levels the dry ground under a footprint `size` tiles square whose low corner is tile
    /// `(x, y)`, as a building is placed (`FlattenGroundUnderBuilding_0061d80b`): over the
    /// `(size + 1)²` vertices from `(x, y)`, the lowest height at or above sea level (0 when
    /// there is none) becomes the height of every vertex at or above sea level. Vertices under
    /// water keep theirs, so no vertex changes side of sea level and no tile changes class.
    /// Vertices off the grid are skipped. Returns the level, or `None` for a corner off the map
    /// (the original returns without a change).
    pub fn flatten(&mut self, x: u32, y: u32, size: u32) -> Option<f32> {
        assert!((1..=16).contains(&size), "a bounded footprint");
        self.tile(x, y)?;
        let row = self.side + 1;
        let (end_x, end_y) = ((x + size).min(self.side), (y + size).min(self.side));
        let mut level = f32::MAX;
        for vy in y..=end_y {
            for vx in x..=end_x {
                let height = self.heights[index(vy * row + vx)];
                level = if height >= 0.0 && height < level { height } else { level };
            }
        }
        // `DAT_0083146c`: no dry vertex leaves the search at f32::MAX, and the level at 0.
        level = if level == f32::MAX { 0.0 } else { level };
        let mut changed: u32 = 0;
        for vy in y..=end_y {
            for vx in x..=end_x {
                let height = &mut self.heights[index(vy * row + vx)];
                if *height >= 0.0 && *height != level {
                    *height = level;
                    changed += 1;
                }
            }
        }
        // The footprint's tiles whose stored lowest corner is dry take the level; the tiles
        // beside it keep theirs, though they share a lowered vertex (0061d80b).
        for ty in y..(y + size).min(self.side) {
            for tx in x..(x + size).min(self.side) {
                let tile = &mut self.tiles[index(ty * self.side + tx)];
                if f32::from_bits(tile.lowest_bits) >= 0.0 {
                    tile.lowest_bits = level.to_bits();
                }
            }
        }
        assert!(level >= 0.0 && level.is_finite(), "a dry level");
        assert!(changed <= (size + 1) * (size + 1), "only the footprint's vertices");
        Some(level)
    }

    /// Sets every vertex from `(low_x, low_y)` to `(high_x, high_y)` (inclusive) to `height`,
    /// as a loop of `GETerrainMesh::SetZ` calls does: wet or dry, with no reclassification of
    /// the tiles around them, which keep their classes. `SetZ` checks nothing, so the original
    /// writes past the mesh for a vertex off the grid; the port skips those. Returns the
    /// vertices written.
    pub fn set_heights(
        &mut self,
        (low_x, low_y): (i32, i32),
        (high_x, high_y): (i32, i32),
        height: f32,
    ) -> u32 {
        assert!(height.is_finite(), "a height");
        assert!(low_x <= high_x && low_y <= high_y, "a rectangle");
        let row = self.side + 1;
        let grid = |v: i32| u32::try_from(v).ok().filter(|v| *v <= self.side);
        let mut written: u32 = 0;
        for y in low_y.max(0)..=high_y {
            let Some(vy) = grid(y) else { continue };
            for x in low_x.max(0)..=high_x {
                let Some(vx) = grid(x) else { continue };
                self.heights[index(vy * row + vx)] = height;
                written += 1;
            }
        }
        assert!(written <= row * row, "vertices of the grid");
        assert!(written == 0 || (high_x >= 0 && high_y >= 0), "a rectangle reaching the grid");
        written
    }

    /// The vertex heights, row by row: they change only as buildings level the ground.
    pub fn heights(&self) -> &[f32] {
        assert_eq!(self.heights.len(), index((self.side + 1) * (self.side + 1)));
        assert!(self.side >= 4);
        self.heights
    }

    /// Restores vertex `at`'s height from a saved game. Refused (false, nothing changed) when
    /// `height` is not finite or the vertex is not on the grid. Either side of sea level is
    /// taken: an airport's runway sets wet and dry vertices alike ([`Map::set_heights`]), and
    /// the tiles keep the classes they have.
    pub fn restore_height(&mut self, at: u32, height: f32) -> bool {
        if self.heights.get(index(at)).is_none() || !height.is_finite() {
            return false;
        }
        self.heights[index(at)] = height;
        // The tiles round the vertex take their lowest corner and their water mark from the mesh
        // again, as every vertex change does (`FUN_00517f1d`); a saved game then restores the
        // ones a levelling left otherwise ([`Map::set_lowest`], [`Map::set_water`]).
        let row = self.side + 1;
        let (vx, vy) = (at % row, at / row);
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (Some(x), Some(y)) = (vx.checked_sub(dx), vy.checked_sub(dy)) else { continue };
            if x < self.side && y < self.side {
                let low = self.corner_lowest(x, y);
                let tile = &mut self.tiles[index(y * self.side + x)];
                (tile.lowest_bits, tile.water) = (low.to_bits(), low < 0.0);
            }
        }
        assert!(self.heights[index(at)].is_finite());
        assert!(at < row * row, "a vertex of the grid");
        true
    }

    /// The visibility counters, every player's, row by row: with the heights, all a map
    /// changes during play.
    pub fn counters(&self) -> &[u16] {
        self.visibility
    }

    /// The counters, to restore a saved game. Any of them may go down, so this counts as a
    /// stamp that lowers every player's ([`Map::lowered_since`]).
    pub fn counters_mut(&mut self) -> &mut [u16] {
        assert_eq!(self.visibility.len(), index(self.players * self.side * self.side));
        assert!(self.players >= 1);
        self.stamps += 1;
        self.lowered.fill(self.stamps);
        assert!(self.lowered.iter().all(|at| *at == self.stamps), "every player lowered");
        self.visibility
    }

    /// Continues an FNV-1a `hash` over every tile, height and counter, in a fixed order.
    /// Forgets every tile's blockers, before they are counted afresh.
    pub fn clear_blockers(&mut self) {
        // Only the rows something was counted on: the rest hold none already.
        let side = index(self.side);
        for (word, bits) in self.counted_rows.iter_mut().enumerate() {
            for _ in 0..64 {
                if *bits == 0 {
                    break;
                }
                let row = word * 64 + bits.trailing_zeros() as usize;
                *bits &= *bits - 1;
                for tile in &mut self.tiles[row * side..(row + 1) * side] {
                    (tile.blockers, tile.trees, tile.gates) = (0, 0, 0);
                }
            }
        }
        // Run every tick over every tile: the ends are checked, not the whole map again.
        let (first, last) = (self.tiles[0], self.tiles[self.tiles.len() - 1]);
        assert!(first.blockers == 0 && first.trees == 0 && first.gates == 0, "cleared");
        assert!(last.blockers == 0 && last.trees == 0 && last.gates == 0, "to the last");
    }

    /// Counts a blocking object over the `size` × `size` tiles from `(x, y)` (its footprint's
    /// low corner), a tree or not; tiles off the map are skipped.
    pub fn add_blocker(&mut self, (x, y): (u32, u32), size: u32, tree: bool) {
        assert!(size <= 64, "a bounded footprint");
        let side = self.side;
        for ty in (y..y.saturating_add(size)).take_while(|ty| *ty < side) {
            self.counted_rows[index(ty / 64)] |= 1 << (ty % 64);
        }
        for dy in 0..size {
            for dx in 0..size {
                let (tx, ty) = (x + dx, y + dy);
                if tx >= side || ty >= side {
                    continue;
                }
                let tile = &mut self.tiles[index(ty * side + tx)];
                if tree {
                    tile.trees = tile.trees.checked_add(1).expect("255 trees a tile");
                } else {
                    tile.blockers = tile.blockers.checked_add(1).expect("255 blockers a tile");
                }
            }
        }
        assert!(side > 0, "a map has tiles");
    }

    /// Takes one blocking object, counted by [`Map::add_blocker`] with the same arguments, off
    /// its tiles again; the rest of the count stands.
    pub fn remove_blocker(&mut self, (x, y): (u32, u32), size: u32, tree: bool) {
        assert!(size <= 64, "a bounded footprint");
        let side = self.side;
        for ty in (y..y.saturating_add(size)).take_while(|ty| *ty < side) {
            for tx in (x..x.saturating_add(size)).take_while(|tx| *tx < side) {
                let tile = &mut self.tiles[index(ty * side + tx)];
                let count = if tree { &mut tile.trees } else { &mut tile.blockers };
                *count = count.saturating_sub(1);
            }
        }
        assert!(side > 0, "a map has tiles");
    }

    /// Gives the on-map tile `(x, y)` the tile class `class` (as the depth rule or a painted
    /// terrain would), keeping its terrain; false, changing nothing, for a tile off the map or a
    /// class outside `0..TILE_CLASS_COUNT`.
    pub fn set_class(&mut self, x: u32, y: u32, class: u8) -> bool {
        if usize::from(class) >= TILE_CLASS_COUNT || self.tile(x, y).is_none() {
            return false;
        }
        assert!(x < self.side && y < self.side, "a tile of the grid");
        let tile = &mut self.tiles[index(y * self.side + x)];
        assert!(tile.on_map, "only tiles of the map change class");
        tile.class = class;
        assert_eq!(self.tile(x, y).map(|t| t.class), Some(class));
        true
    }

    /// Whether tile `(x, y)` lies on one of the diamond's four edge lines (`notes/world.md`
    /// 1.2): `x + y = B − 1`, `y − x = B`, `x + y = 2A + B − 1` or `x − y = B`, for an `A`×`B`
    /// map (the original's `+0x1816ec`, `+0x1816f4`, `+0x1816f0`).
    pub fn edge_line(&self, x: u32, y: u32) -> bool {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        let (x, y) = (i64::from(x), i64::from(y));
        let (a, b) = (i64::from(self.side_a), i64::from(self.side_b));
        let edge = x + y == b - 1 || y - x == b || x + y == 2 * a + b - 1 || x - y == b;
        assert!(a + b == i64::from(self.side), "the grid's side");
        edge
    }

    /// The area label of tile `(x, y)` (`Tile::area`), 0 off the grid.
    pub fn area(&self, x: u32, y: u32) -> u16 {
        if x >= self.side || y >= self.side {
            return 0;
        }
        let area = self.tiles[index(y * self.side + x)].area;
        assert!(self.tiles.len() == index(self.side * self.side), "a tile per grid cell");
        assert!(area == 0 || self.tiles[index(y * self.side + x)].on_map, "only tiles on the map");
        area
    }

    /// Clears every tile's area label (`Tile::area`).
    pub fn clear_areas(&mut self) {
        assert!(!self.tiles.is_empty(), "a map has tiles");
        self.tiles.iter_mut().for_each(|tile| tile.area = 0);
        assert!(self.tiles.iter().all(|tile| tile.area == 0), "cleared");
    }

    /// Labels the on-map tile `(x, y)` with `area`.
    pub fn set_area(&mut self, x: u32, y: u32, area: u16) {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        let tile = &mut self.tiles[index(y * self.side + x)];
        assert!(tile.on_map, "only tiles of the map are labelled");
        tile.area = area;
    }

    /// The sub-sector label of tile `(x, y)` (`Tile::sub_sector`), 0 off the grid.
    pub fn sub_sector(&self, x: u32, y: u32) -> u16 {
        if x >= self.side || y >= self.side {
            return 0;
        }
        let tile = self.tiles[index(y * self.side + x)];
        assert!(tile.sub_sector == 0 || tile.on_map, "only tiles on the map");
        assert!(tile.sub_sector == 0 || tile.area != 0, "a sub-sector lies in an area");
        tile.sub_sector
    }

    /// Labels the on-map tile `(x, y)` with sub-sector `label` (0 clears it).
    pub fn set_sub_sector(&mut self, x: u32, y: u32, label: u16) {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        let tile = &mut self.tiles[index(y * self.side + x)];
        assert!(tile.on_map || label == 0, "only tiles of the map are labelled");
        tile.sub_sector = label;
    }

    /// The signed byte of tile `(x, y)` (`Tile::value`, `TileSignedByte_00425632`), 0 off the
    /// map.
    pub fn value(&self, x: u32, y: u32) -> i8 {
        let value = self.tile(x, y).map_or(0, |t| t.value);
        assert!(value == 0 || x < self.side, "only tiles on the map carry one");
        assert!((-120..=120).contains(&value), "the writer clamps it to 120");
        value
    }

    /// Writes the signed byte of the on-map tile `(x, y)`.
    pub fn set_value(&mut self, x: u32, y: u32, value: i8) {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        assert!((-120..=120).contains(&value), "clamped by the writer");
        let tile = &mut self.tiles[index(y * self.side + x)];
        assert!(tile.on_map, "only tiles of the map carry one");
        tile.value = value;
    }

    /// The hill label of tile `(x, y)` (`Tile::hill`), 0 off the grid.
    pub fn hill(&self, x: u32, y: u32) -> u16 {
        if x >= self.side || y >= self.side {
            return 0;
        }
        let tile = self.tiles[index(y * self.side + x)];
        assert!(tile.hill == 0 || tile.on_map, "only tiles on the map");
        assert!(tile.hill == 0 || tile.area != 0, "a hill lies in an area");
        tile.hill
    }

    /// The forest label of tile `(x, y)` (`Tile::forest`), 0 off the grid.
    pub fn forest(&self, x: u32, y: u32) -> u16 {
        if x >= self.side || y >= self.side {
            return 0;
        }
        let tile = self.tiles[index(y * self.side + x)];
        assert!(tile.forest == 0 || tile.on_map, "only tiles on the map");
        assert!(tile.forest == 0 || tile.area != 0, "a forest lies in an area");
        tile.forest
    }

    /// Labels the on-map tile `(x, y)` with forest `label` (0 takes it out of its forest).
    pub fn set_forest(&mut self, x: u32, y: u32, label: u16) {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        let tile = &mut self.tiles[index(y * self.side + x)];
        assert!(tile.on_map || label == 0, "only tiles of the map are labelled");
        tile.forest = label;
    }

    /// Clears every tile's forest label.
    pub fn clear_forests(&mut self) {
        assert!(!self.tiles.is_empty(), "a map has tiles");
        self.tiles.iter_mut().for_each(|tile| tile.forest = 0);
        assert!(self.tiles.iter().all(|tile| tile.forest == 0), "cleared");
    }

    /// The choke point label of tile `(x, y)` (`Tile::choke`), 0 off the grid.
    pub fn choke(&self, x: u32, y: u32) -> u16 {
        if x >= self.side || y >= self.side {
            return 0;
        }
        let tile = self.tiles[index(y * self.side + x)];
        assert!(tile.choke == 0 || tile.on_map, "only tiles on the map");
        assert!(tile.choke == 0 || tile.area != 0, "a choke point lies in an area");
        tile.choke
    }

    /// Labels the on-map tile `(x, y)` with choke point `label`.
    pub fn set_choke(&mut self, x: u32, y: u32, label: u16) {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        let tile = &mut self.tiles[index(y * self.side + x)];
        assert!(tile.on_map || label == 0, "only tiles of the map are labelled");
        tile.choke = label;
    }

    /// Clears every tile's choke point label.
    pub fn clear_chokes(&mut self) {
        assert!(!self.tiles.is_empty(), "a map has tiles");
        self.tiles.iter_mut().for_each(|tile| tile.choke = 0);
        assert!(self.tiles.iter().all(|tile| tile.choke == 0), "cleared");
    }

    /// The path area label of tile `(x, y)` (`Tile::path_area`), 0 off the grid.
    pub fn path_area(&self, x: u32, y: u32) -> u16 {
        if x >= self.side || y >= self.side {
            return 0;
        }
        let tile = self.tiles[index(y * self.side + x)];
        assert!(tile.path_area == 0 || tile.on_map, "only tiles on the map");
        assert!(tile.path_area == 0 || tile.area != 0, "a path area lies in an area");
        tile.path_area
    }

    /// Labels the on-map tile `(x, y)` with path area `label` (0 clears it).
    pub fn set_path_area(&mut self, x: u32, y: u32, label: u16) {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        let tile = &mut self.tiles[index(y * self.side + x)];
        assert!(tile.on_map || label == 0, "only tiles of the map are labelled");
        tile.path_area = label;
    }

    /// Clears every tile's path area label.
    pub fn clear_path_areas(&mut self) {
        assert!(!self.tiles.is_empty(), "a map has tiles");
        self.tiles.iter_mut().for_each(|tile| tile.path_area = 0);
        assert!(self.tiles.iter().all(|tile| tile.path_area == 0), "cleared");
    }

    /// Labels the on-map tile `(x, y)` with hill `label`.
    pub fn set_hill(&mut self, x: u32, y: u32, label: u16) {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        let tile = &mut self.tiles[index(y * self.side + x)];
        assert!(tile.on_map || label == 0, "only tiles of the map are labelled");
        tile.hill = label;
    }

    /// Tile `(x, y)`'s stored lowest corner (`RTSTile+0x10`): the lowest of its four corner
    /// heights as last set (`FUN_00517f1d`, the file, a levelling over the tile), which a tile
    /// beside a levelled footprint keeps though a corner it shares was lowered.
    pub fn lowest(&self, x: u32, y: u32) -> f32 {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        let lowest = f32::from_bits(self.tiles[index(y * self.side + x)].lowest_bits);
        assert!(lowest.is_finite(), "a height");
        lowest
    }

    /// Whether the terrain mesh marks tile `(x, y)` as water (its entry's byte `+3`), which it
    /// goes on doing where a runway strip raised the water ([`Map::set_heights`]).
    pub fn is_water(&self, x: u32, y: u32) -> bool {
        assert!(x < self.side && y < self.side, "a tile of the grid");
        self.tiles[index(y * self.side + x)].water
    }

    /// Marks tile `(x, y)` as water or not, as a saved game restores it. Refused (false) off the
    /// grid.
    pub fn set_water(&mut self, x: u32, y: u32, water: bool) -> bool {
        if x >= self.side || y >= self.side {
            return false;
        }
        self.tiles[index(y * self.side + x)].water = water;
        assert_eq!(self.is_water(x, y), water, "marked");
        true
    }

    /// The lowest of tile `(x, y)`'s four corner heights, from the mesh.
    pub fn corner_lowest(&self, x: u32, y: u32) -> f32 {
        let corners = self.corners(x, y);
        let lowest = corners.iter().fold(corners[0], |low, h| if *h < low { *h } else { low });
        assert!(corners.iter().all(|h| *h >= lowest), "the lowest");
        lowest
    }

    /// Sets tile `(x, y)`'s stored lowest corner, as a levelling writes `+0x10` (or a saved
    /// game restores it), its water mark left as it is. Refused (false) off the grid or for a
    /// value not finite.
    pub fn set_lowest(&mut self, x: u32, y: u32, lowest: f32) -> bool {
        if x >= self.side || y >= self.side || !lowest.is_finite() {
            return false;
        }
        self.tiles[index(y * self.side + x)].lowest_bits = lowest.to_bits();
        assert_eq!(self.lowest(x, y).to_bits(), lowest.to_bits(), "stored");
        assert!(x < self.side && y < self.side, "on the grid");
        true
    }

    /// How many of tile `(x, y)`'s four corners stand at least 0.4 above its lowest
    /// (`RTSMap::CountRaisedCorners` 00517c10), 0 to 4, or 0 for a tile off the map: what
    /// `EEShapeWall` (00638628) shapes a wall piece by, from the random map's walls
    /// (`EERandomMap::PlaceWall_0066c8ea`) and the wall line test (`006036c7`). The original
    /// finds the lowest from the four mesh heights, not the tile's `+0x10`, and compares each
    /// difference unstored on the x87 stack (`fsub`, `fcomp` at 00517dd6), so at the 53-bit
    /// precision the game runs at it is exact, not rounded to `f32`.
    pub fn raised_corners(&self, x: u32, y: u32) -> u8 {
        if self.tile(x, y).is_none() {
            return 0;
        }
        let corners = self.corners(x, y);
        let lowest = corners.iter().fold(corners[0], |low, h| if *h < low { *h } else { low });
        let above = |h: &&f32| f64::from(**h) - f64::from(lowest) >= f64::from(RAISED_HEIGHT);
        let raised = corners.iter().filter(above).count();
        assert!(raised <= 3, "the lowest corner is never raised");
        u8::try_from(raised).expect("four corners")
    }

    /// Clears every tile's hill label (the analysis labels them afresh).
    pub fn clear_hills(&mut self) {
        assert!(!self.tiles.is_empty(), "a map has tiles");
        self.tiles.iter_mut().for_each(|tile| tile.hill = 0);
        assert!(self.tiles.iter().all(|tile| tile.hill == 0), "cleared");
    }

    /// Clears every tile's signed byte (the analysis writes them afresh).
    pub fn clear_values(&mut self) {
        assert!(!self.tiles.is_empty(), "a map has tiles");
        self.tiles.iter_mut().for_each(|tile| tile.value = 0);
        assert!(self.tiles.iter().all(|tile| tile.value == 0), "cleared");
    }

    /// Clears every tile's sub-sector label.
    pub fn clear_sub_sectors(&mut self) {
        assert!(!self.tiles.is_empty(), "a map has tiles");
        self.tiles.iter_mut().for_each(|tile| tile.sub_sector = 0);
        assert!(self.tiles.iter().all(|tile| tile.sub_sector == 0), "cleared");
    }

    /// Counts a gate part standing on tile `(x, y)`; a tile off the map is skipped.
    pub fn add_gate(&mut self, (x, y): (u32, u32)) {
        if x >= self.side || y >= self.side {
            return;
        }
        self.counted_rows[index(y / 64)] |= 1 << (y % 64);
        let tile = &mut self.tiles[index(y * self.side + x)];
        tile.gates = tile.gates.checked_add(1).expect("255 gate parts a tile");
        assert!(tile.gates > 0, "counted");
        assert!(self.side > 0, "a map has tiles");
    }

    /// Whether a gate part stands on tile `(x, y)`.
    pub fn gated(&self, x: u32, y: u32) -> bool {
        assert!(x < self.side && y < self.side, "a tile of the map");
        let gates = self.tiles[index(y * self.side + x)].gates;
        assert!(self.side > 0, "a map has tiles");
        gates > 0
    }

    /// Whether an object on tile `(x, y)` blocks a mover (trees let through one that
    /// `passes_trees`).
    pub fn blocked(&self, x: u32, y: u32, passes_trees: bool) -> bool {
        assert!(x < self.side && y < self.side, "a tile of the map");
        let tile = self.tiles[index(y * self.side + x)];
        let blocked = tile.blockers > 0 || (tile.trees > 0 && !passes_trees);
        assert!(!blocked || tile.blockers > 0 || tile.trees > 0, "something stands there");
        blocked
    }

    pub fn hash(&self, mut hash: u64) -> u64 {
        let mut write =
            |byte: u8| hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        for tile in self.tiles.iter() {
            write(tile.terrain);
            write(tile.class);
            write(u8::from(tile.on_map));
        }
        for height in self.heights.iter() {
            height.to_bits().to_le_bytes().into_iter().for_each(&mut write);
        }
        for counter in self.visibility.iter() {
            counter.to_le_bytes().into_iter().for_each(&mut write);
        }
        assert!(self.tiles.len() + self.heights.len() + self.visibility.len() > 0);
        hash
    }
}

/// The tile holding coordinate `value`, if it is on the grid `0..side`.
#[allow(clippy::cast_possible_truncation, reason = "checked to lie in 0..side, side ≤ 512")]
fn floor(value: f32, side: u32) -> Option<u32> {
    if !(value >= 0.0 && value < side as f32) {
        return None;
    }
    // Truncation is the floor for non-negative values, and exact in this range.
    let tile = value as u32;
    Some(tile)
}

/// The rings of sight a `radius` reaches: the radius rounded to the nearest whole tile, ties to
/// even as the x87 rounds (`StampLineOfSight_005f8554`), and at most [`SIGHT_RADIUS_MAX`]. The
/// ring of offset `(a, b)` is `ceil(√(a² + b²))` (`FUN_005f88cf`), so ring `k` or below holds
/// exactly the offsets with `a² + b² ≤ k²`.
pub fn sight_rings(radius: f32) -> f32 {
    assert!(radius.is_finite() && radius >= 0.0, "a sight radius");
    let whole = crate::scalar::round_ties_even(radius).min(SIGHT_TILES_MAX as i32);
    assert!(whole >= 0, "a non-negative radius rounds to a non-negative count");
    // Exact: a whole number of at most 32.
    let rings = whole as f32;
    assert!((0.0..=SIGHT_RADIUS_MAX).contains(&rings));
    rings
}

/// Applies `op` to a span of counters whose tiles are all on the map ([`Map::on_map_rows`]),
/// as [`stamp_row`] does to those of its tiles on the map, and counts them.
fn stamp_span(counters: &mut [u16], op: Stamp, explored: &mut u32) -> u32 {
    let mut first = 0u32;
    match op {
        Stamp::See => {
            for counter in counters.iter_mut() {
                first += u32::from(*counter & 0xff == 0);
                *counter = see(*counter);
            }
        }
        Stamp::Unsee => {
            for counter in counters.iter_mut() {
                *counter -= u16::from(*counter & 0xff > 1);
            }
        }
        Stamp::Again => {
            for counter in counters.iter_mut() {
                let unseen = *counter - u16::from(*counter & 0xff > 1);
                first += u32::from(unseen & 0xff == 0);
                *counter = see(unseen);
            }
        }
    }
    *explored = explored.wrapping_add(first);
    u32::try_from(counters.len()).expect("a short span")
}

/// Applies `op` to the counters of a row's tiles that are on the map, and counts them. Each
/// operation has its own loop, so the choice is made once a row, not once a tile.
/// Adds to `explored` the counters seen from unexplored (low byte 0).
fn stamp_row(tiles: &[Tile], counters: &mut [u16], op: Stamp, explored: &mut u32) -> u32 {
    assert_eq!(tiles.len(), counters.len(), "a counter a tile");
    assert!(tiles.len() <= 2 * SIGHT_TILES_MAX as usize + 1, "a row of a disk");
    let mut touched: u32 = 0;
    // The original tests only a counter's low byte (`RTSTile::See` 00519f4f, `RTSTile::Unsee`
    // 00519e26) but adds and subtracts on the whole of it, so a tile seen by 255 sources at
    // once reads as unexplored, and its next sight sets it to 2. Unseeing and seeing again are
    // written without a branch a tile, so they stream.
    match op {
        Stamp::See => {
            let mut first = 0u32;
            for (tile, counter) in tiles.iter().zip(counters.iter_mut()) {
                if tile.on_map {
                    first += u32::from(*counter & 0xff == 0);
                    *counter = see(*counter);
                    touched += 1;
                }
            }
            *explored = explored.wrapping_add(first);
        }
        Stamp::Unsee => {
            for (tile, counter) in tiles.iter().zip(counters.iter_mut()) {
                *counter -= u16::from(tile.on_map && *counter & 0xff > 1);
                touched += u32::from(tile.on_map);
            }
        }
        Stamp::Again => {
            let mut first = 0u32;
            for (tile, counter) in tiles.iter().zip(counters.iter_mut()) {
                let unseen = *counter - u16::from(*counter & 0xff > 1);
                first += u32::from(tile.on_map && unseen & 0xff == 0);
                *counter = if tile.on_map { see(unseen) } else { *counter };
                touched += u32::from(tile.on_map);
            }
            *explored = explored.wrapping_add(first);
        }
    }
    assert!(touched as usize <= tiles.len(), "each tile once");
    assert!(touched as usize == tiles.len() || tiles.iter().any(|t| !t.on_map), "all on the map");
    touched
}

/// A counter after one more source sees its tile (`RTSTile::See` 00519f4f): 2 when its low
/// byte is 0 (`SetPlayerVisibilityCounter_0051979c`), otherwise one more.
fn see(counter: u16) -> u16 {
    if counter & 0xff == 0 { 2 } else { counter.wrapping_add(1) }
}

/// A counter after one source stops seeing its tile (`RTSTile::Unsee` 00519e26): one less
/// while its low byte is above 1, so explored stays explored.
fn unsee(counter: u16) -> u16 {
    let unseen = counter - u16::from(counter & 0xff > 1);
    assert!(unseen <= counter, "never raised");
    assert!(counter & 0xff <= 1 || unseen & 0xff >= 1, "explored stays explored");
    unseen
}

/// The floor of `value` as the original takes it: rounded to the nearest, then one less when
/// that is above it.
fn floor_whole(value: f32) -> i32 {
    let rounded = crate::scalar::round_ties_even(value);
    if rounded as f32 > value { rounded - 1 } else { rounded }
}

/// The largest whole `d` with `d² ≤ room`, the half width of a row of a sight disk with `room`
/// left of its squared radius; `None` for a row past the disk.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "under 33")]
fn row_reach(room: i32) -> Option<i32> {
    const MOST: i32 = SIGHT_TILES_MAX as i32;
    let most = MOST;
    if room < 0 {
        return None;
    }
    // A binary search over 0..=32: six steps.
    let (mut low, mut high) = (0i32, most);
    for _ in 0..6 {
        if low >= high {
            break;
        }
        let middle = (low + high + 1) / 2;
        if middle * middle <= room { low = middle } else { high = middle - 1 }
    }
    Some(low)
}

/// `value`'s tile, clamped onto the grid.
#[allow(clippy::cast_possible_truncation, reason = "clamped to 0..side, side ≤ 512")]
fn clamp_tile(value: f32, side: f32) -> u32 {
    let clamped = if value < 0.0 {
        0.0
    } else if value >= side {
        side - 1.0
    } else {
        value
    };
    clamped as u32
}

/// What a stamp does to each counter in a disk ([`Map::stamp`], [`Map::restamp`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stamp {
    See,
    Unsee,
    /// Unsee, then see again from the same place.
    Again,
}

pub fn index(value: u32) -> usize {
    const _: () = assert!(usize::BITS >= u32::BITS);
    value as usize
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    /// A corner at 0xbe9cc471 (−0.30618623) is deep water and one at 0xbe9cc470 (−0.30618620) is
    /// not: 0.75 times the scale 0x3ed105eb is 0.306186206638813 by hand, between the two, and
    /// the original compares with it unrounded (00516edf).
    #[test]
    fn deep_water_starts_at_the_unrounded_depth() {
        let class = |lowest: u32| depth_class([f32::from_bits(lowest), 0.0, 0.0, 0.0], 0);
        assert_eq!(class(0xbe9c_c471), TILE_CLASS_DEEP_WATER);
        assert_eq!(class(0xbe9c_c470), 0, "three dry corners keep the class");
    }

    /// A sight stamped over the rows' on-map spans, reading no tile, leaves every counter, the
    /// touches and the first sights as the tile by tile stamp does: the same stamps (seeing,
    /// unseeing and again, over the diamond's edges and corners and inside it) on two copies of
    /// a map, one with its spans forgotten.
    #[test]
    fn stamping_spans_matches_stamping_tiles() {
        let (tiles, vertices, visibility) = counts(40, 2);
        let run = |spans: bool| {
            let (mut tiles, mut heights, mut counters) = (
                vec![Tile::default(); tiles as usize],
                vec![0.0f32; vertices as usize],
                vec![0u16; visibility as usize],
            );
            let storage =
                Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
            let mut map = Map::flat(24, 16, 2, 0, storage).unwrap();
            assert!(map.on_map_rows.is_some(), "a diamond's rows are spans");
            if !spans {
                map.on_map_rows = None;
            }
            let mut touched = vec![];
            for step in 0..400u32 {
                let x = (step * 7 % 43) as f32 - 1.5 + (step % 3) as f32 * 0.25;
                let y = (step * 11 % 41) as f32 - 0.5;
                let radius = (step % 13) as f32 + 0.5;
                let player = step % 2;
                touched.push(match step % 3 {
                    0 => map.stamp(player, x, y, radius, true),
                    1 => map.restamp(player, x, y, radius),
                    _ => map.stamp(player, x, y, radius, step % 5 == 0),
                });
            }
            let sights = [map.first_sights(0), map.first_sights(1)];
            (counters, touched, sights)
        };
        let (with, without) = (run(true), run(false));
        assert!(with.1.iter().any(|t| *t > 0), "some stamps touch the map");
        assert_eq!(with, without);
    }

    /// Clearing the counts clears every tile, though it walks only the rows counted on:
    /// blockers, trees and gates are added at the map's edges and corners, footprints running
    /// off the map included, cleared, added again elsewhere and cleared, and after each clear
    /// no tile holds a count.
    #[test]
    fn clearing_the_counts_leaves_no_tile_counted() {
        let (tiles, vertices, visibility) = counts(130, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(65, 65, 1, 0, storage).unwrap();
        let counted = |map: &Map<'_>| {
            map.tiles.iter().filter(|t| t.blockers > 0 || t.trees > 0 || t.gates > 0).count()
        };
        for shift in [0u32, 61, 125] {
            map.add_blocker((shift, shift), 4, false);
            map.add_blocker((129 - shift.min(129), shift), 16, true);
            map.add_blocker((127, 127), 8, false);
            map.add_gate((shift, 129 - shift.min(129)));
            map.add_gate((63, 64));
            assert!(counted(&map) > 0, "counted");
            assert!(map.blocked(shift, shift, false), "a blocker stands there");
            map.clear_blockers();
            assert_eq!(counted(&map), 0, "every tile cleared");
            assert_eq!(map.counted_rows, [0; ROW_WORDS], "no row left counted");
        }
    }

    /// The path searches' tile test refuses the diamond's four edge lines
    /// (`DefaultIsTilePassable_0041d36a`, `EEAIPathGoalModifierSea::IsTilePassable` 004135b5:
    /// `x + y` at `+0x1816ec` or `+0x1816f0`, `y − x` or `x − y` at `+0x1816f4`). On every map
    /// shape up to 40 by 40, a tile on the map is on an edge line exactly when one of its four
    /// sides is off the map, so [`Map::passable`]'s interior test is that refusal.
    #[test]
    fn the_edge_lines_are_the_tiles_with_a_side_off_the_map() {
        for side_a in (4..=40).step_by(3) {
            for side_b in (4..=40).step_by(5) {
                let side = side_a + side_b;
                let (tiles, vertices, visibility) = counts(side, 1);
                let (mut tiles, mut heights, mut counters) = (
                    vec![Tile::default(); tiles as usize],
                    vec![0.0f32; vertices as usize],
                    vec![0u16; visibility as usize],
                );
                let storage =
                    Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
                let map = Map::flat(side_a, side_b, 1, 0, storage).unwrap();
                let passes = [true; TILE_CLASS_COUNT];
                let mut edges = 0u32;
                for y in 0..side {
                    for x in 0..side {
                        if map.tile(x, y).is_none() {
                            continue;
                        }
                        let edge = map.edge_line(x, y);
                        edges += u32::from(edge);
                        assert_eq!(
                            map.passable(x, y, &passes),
                            !edge,
                            "{side_a}x{side_b} ({x}, {y})"
                        );
                    }
                }
                assert!(edges >= 4, "a diamond has edges");
            }
        }
    }

    /// What the per-tile steps of a sight's disk asserted on every call, over all they can be
    /// given: a counter seen is never 0 and its low byte is 0 only past a full one, a row's
    /// half width is the whole square root of its room, and a clamped or floored coordinate
    /// is the tile it lies on.
    #[test]
    fn the_disk_steps_hold_over_their_whole_range() {
        for counter in 0..u16::MAX {
            let seen = see(counter);
            assert!(seen != 0, "a seen tile is explored");
            assert!(seen & 0xff != 0 || counter & 0xff == 0xff, "only a full low byte wraps");
        }
        for room in -5..=(SIGHT_TILES_MAX * SIGHT_TILES_MAX) as i32 {
            let reach = row_reach(room);
            assert_eq!(reach.is_none(), room < 0, "a row past the disk has none");
            assert!(reach.is_none_or(|r| r * r <= room && (r + 1) * (r + 1) > room));
        }
        for step in -64..=(SIDE_MAX as i32 + 2) * 16 {
            let value = step as f32 / 16.0;
            assert!(clamp_tile(value, SIDE_MAX as f32) < SIDE_MAX, "on the grid");
            let whole = floor_whole(value) as f32;
            assert!(whole <= value && value - whole < 1.0, "the floor");
            let tile = floor(value, SIDE_MAX);
            assert_eq!(tile.is_some(), value >= 0.0 && value < SIDE_MAX as f32);
            assert!(tile.is_none_or(|t| t as f32 == whole), "the floor on the grid");
        }
    }

    /// GetMeshZ (1003b6ac) on a sloped tile: the split is the `(0, 0)`–`(1, 1)` diagonal (a
    /// tile with only its `(1, 0)` corner raised by 1 is the plane `fx − fy` below it and flat
    /// above), and the height comes in the original's steps, with its stores to `f32`: two
    /// points whose plain plane formula rounds one bit away (to 0x4026dbe0 and 0x3ff8f513)
    /// give the original's 0x4026dbdf and 0x3ff8f514.
    #[test]
    fn the_mesh_height_follows_get_mesh_z() {
        let (tiles, vertices, visibility) = counts(12, 2);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(6, 6, 2, 0, storage).unwrap();
        let corners = |map: &mut Map<'_>, [h00, h10, h01, h11]: [u32; 4]| {
            map.heights[5 * 13 + 5] = f32::from_bits(h00);
            map.heights[5 * 13 + 6] = f32::from_bits(h10);
            map.heights[6 * 13 + 5] = f32::from_bits(h01);
            map.heights[6 * 13 + 6] = f32::from_bits(h11);
        };
        corners(&mut map, [0, 1.0f32.to_bits(), 0, 0]);
        assert_eq!(map.height_at(5.75, 5.25), Some(0.5), "below the diagonal, the raised corner's");
        assert_eq!(map.height_at(5.25, 5.75), Some(0.0), "above it, flat");
        corners(&mut map, [0x3f47_2f13, 0x3f33_f757, 0x403f_29ef, 0x3fb4_94c9]);
        let at = map.height_at(f32::from_bits(0x40a0_6bdf), f32::from_bits(0x40ba_cc8c));
        assert_eq!(at.map(f32::to_bits), Some(0x4026_dbdf));
        corners(&mut map, [0x4000_e938, 0x3e44_b45f, 0x4011_9488, 0x3fe2_fb74]);
        let at = map.height_at(f32::from_bits(0x40b0_bde7), f32::from_bits(0x40b7_b856));
        assert_eq!(at.map(f32::to_bits), Some(0x3ff8_f514));
    }

    /// A flat 6 by 6 map for two players, with the vertex at (6, 6) raised by 1 and the four
    /// vertices around tile (3, 3) sunk to make deep water there.
    #[test]
    fn heights_passability_and_sight() {
        let (tiles, vertices, visibility) = counts(12, 2);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        // `flat` clears its storage, so shape the ground afterwards.
        let mut map = Map::flat(6, 6, 2, 0, storage).unwrap();
        map.heights[6 * 13 + 6] = 1.0;
        for (x, y) in [(3, 3), (4, 3), (3, 4), (4, 4)] {
            map.heights[y * 13 + x] = -1.0;
        }
        map.derive_lowest();
        map.classify_water();
        // Heights: exact at vertices, linear on each triangle.
        assert_eq!(map.height_at(6.0, 6.0), Some(1.0));
        assert_eq!(map.height_at(5.5, 5.0), Some(0.0));
        // Corners 0, 0, 0, 1 (only (6, 6) raised): the upper triangle is the plane z = fx,
        // the lower one z = fy.
        assert_eq!(map.height_at(5.5, 5.75), Some(0.5));
        assert_eq!(map.height_at(5.75, 5.25), Some(0.25));
        assert_eq!(map.height_at(-0.5, 1.0), None);
        // Passability: deep water stops a land unit, and edge tiles stop everything.
        assert_eq!(map.tile(3, 3).map(|t| t.class), Some(TILE_CLASS_DEEP_WATER));
        let mut land = [true; TILE_CLASS_COUNT];
        land[usize::from(TILE_CLASS_DEEP_WATER)] = false;
        assert!(!map.passable(3, 3, &land));
        assert!(map.passable(6, 6, &land));
        assert!(!map.passable(0, 5, &[true; TILE_CLASS_COUNT]));
        // Sight: first sight is 2, a second source adds one, losing sight keeps it explored.
        assert!(map.stamp(1, 6.5, 6.5, 2.0, true) > 0);
        assert_eq!(map.visibility(1, 6, 6), 2);
        map.stamp(1, 6.5, 6.5, 2.0, true);
        assert_eq!(map.visibility(1, 6, 6), 3);
        map.stamp(1, 6.5, 6.5, 2.0, false);
        map.stamp(1, 6.5, 6.5, 2.0, false);
        assert_eq!(map.visibility(1, 6, 6), 1);
        assert_eq!(map.visibility(0, 6, 6), 0, "other players are untouched");
    }

    /// A flat 20 by 20 map for one player: sight 2.5 rounds to 2 (ties to even) and 3.5 to 4;
    /// the disk of radius 2 is the 13 whole offsets with `a² + b² ≤ 4`, around the floor of
    /// the center; radius 0.4 sees only the center's tile.
    #[test]
    fn sight_follows_the_ring_table() {
        let (tiles, vertices, visibility) = counts(40, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(20, 20, 1, 0, storage).unwrap();
        assert_eq!(sight_rings(2.5), 2.0);
        assert_eq!(sight_rings(3.5), 4.0);
        assert_eq!(sight_rings(40.0), SIGHT_RADIUS_MAX);
        assert_eq!(map.stamp(0, 20.5, 20.5, 2.5, true), 13);
        assert_eq!(map.visibility(0, 22, 20), 2, "two tiles along an axis");
        assert_eq!(map.visibility(0, 21, 21), 2, "one tile along each axis");
        assert_eq!(map.visibility(0, 22, 21), 0, "√5 is beyond two rings");
        assert_eq!(map.stamp(0, 20.5, 20.5, 2.5, false), 13);
        // The center's fraction does not move the disk off its tile.
        assert_eq!(map.stamp(0, 25.9, 25.1, 0.4, true), 1);
        assert_eq!(map.visibility(0, 25, 25), 2);
        // Radius 3.5 rounds to 4: 49 offsets have a² + b² ≤ 16.
        assert_eq!(map.stamp(0, 20.5, 20.5, 3.5, true), 49);
    }

    /// A square's readers together ([`Map::seen_among`]) are those whose [`Map::visibility`] is 2
    /// or more on one of its tiles, and a row's counters ([`Map::counters_row`]) are the ones it
    /// reads: over every corner, sides 1 to 4 and squares over the edges, for three players with
    /// disks of their own and a counter wrapped past 255.
    #[test]
    fn squares_and_rows_read_as_single_tiles_do() {
        let (tiles, vertices, visibility) = counts(12, 3);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(6, 6, 3, 0, storage).unwrap();
        map.stamp(0, 4.5, 5.5, 2.0, true);
        map.stamp(1, 8.5, 6.5, 1.0, true);
        map.stamp(2, 6.5, 6.5, 3.0, true);
        map.stamp(2, 6.5, 6.5, 3.0, false);
        (0..255).for_each(|_| {
            map.stamp(2, 6.5, 6.5, 0.0, true);
        });
        assert_eq!(map.visibility(2, 6, 6), 0, "wrapped");
        let mut found = 0u32;
        for (x, y) in (0..12).flat_map(|y| (0..12).map(move |x| (x, y))) {
            for player in 0..3 {
                let row = map.counters_row(player, y);
                assert_eq!(row[x as usize] & 0xff, map.visibility(player, x, y));
            }
            for (size, players) in (1..=4).flat_map(|s| [0b111, 0b101, 0].map(|p| (s, p))) {
                let square = (y..(y + size).min(12))
                    .flat_map(|j| (x..(x + size).min(12)).map(move |i| (i, j)));
                let mut single = 0u32;
                for (i, j) in square.filter(|t| map.tile(t.0, t.1).is_some()) {
                    (0..3).for_each(|p| single |= u32::from(map.visibility(p, i, j) >= 2) << p);
                }
                assert_eq!(map.seen_among((x, y), size, players), single & players);
                found |= single;
            }
        }
        assert_eq!(found, 0b011, "both disks were found, and the wrapped counter was not");
    }

    /// The original reads and tests only a counter's low byte (`RTSTile::See` 00519f4f,
    /// `RTSTile::Unsee` 00519e26): the 255th source on a tile takes it to 256, which reads as
    /// unexplored; unseeing then leaves it there, and the next sight sets it to 2.
    #[test]
    fn counters_are_read_by_their_low_byte() {
        let (tiles, vertices, visibility) = counts(12, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(6, 6, 1, 0, storage).unwrap();
        for _ in 0..254 {
            map.stamp(0, 6.5, 6.5, 0.0, true);
        }
        assert_eq!(map.visibility(0, 6, 6), 255, "254 sources");
        map.stamp(0, 6.5, 6.5, 0.0, true);
        assert_eq!(map.visibility(0, 6, 6), 0, "256 reads as unexplored");
        map.stamp(0, 6.5, 6.5, 0.0, false);
        assert_eq!(map.counters()[6 * 12 + 6], 256, "a low byte of 0 is not lowered");
        assert!(!map.disk_seen(0, (6.5, 6.5), 0.0), "nor counted as seen");
        map.stamp(0, 6.5, 6.5, 0.0, true);
        assert_eq!(map.visibility(0, 6, 6), 2, "the next sight starts again at 2");
    }

    /// First sights, the tiles a stamp takes from unexplored (`EEPlayer::SeeTile` 00559153
    /// counts them): a disk of 13 explores 13; seeing it again, unseeing it and restamping it
    /// explore nothing; a ring step explores only the new ring's unexplored tiles; a single
    /// tile counts once; and the 256th source, reading as unexplored, counts again.
    #[test]
    fn first_sights_count_the_tiles_explored() {
        let (tiles, vertices, visibility) = counts(24, 2);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(12, 12, 2, 0, storage).unwrap();
        assert_eq!(map.stamp(1, 12.5, 12.5, 2.5, true), 13);
        assert_eq!((map.first_sights(1), map.first_sights(0)), (13, 0));
        map.stamp(1, 12.5, 12.5, 2.5, true);
        map.stamp(1, 12.5, 12.5, 2.5, false);
        map.restamp(1, 12.5, 12.5, 2.5);
        assert_eq!(map.first_sights(1), 13, "nothing new");
        let touched = map.stamp_ring_delta(1, (13.5, 12.5), (12.5, 12.5), 2.5, true);
        let explored = map.first_sights(1) - 13;
        assert!(explored > 0 && explored <= touched, "the ring's new tiles");
        let side = 24u32;
        let seen = (0..side * side).filter(|t| map.visibility(1, t % side, t / side) > 0).count();
        assert_eq!(map.first_sights(1) as usize, seen, "every explored tile once");
        let before = map.first_sights(1);
        assert!(map.stamp_tile(1, 12, 5, true));
        assert!(map.stamp_tile(1, 12, 5, true));
        assert_eq!(map.first_sights(1), before + 1, "a tile explored once");
        for _ in 0..255 {
            map.stamp_tile(1, 12, 6, true);
        }
        assert_eq!(map.visibility(1, 12, 6), 0, "256 reads as unexplored");
        map.stamp_tile(1, 12, 6, true);
        assert_eq!(map.first_sights(1), before + 3, "and its next sight counts again");
    }

    /// The stamp walks each row's span of the disk; this checks it against the plain test of
    /// every tile of the square (`a² + b² ≤ R²` and on the map), for every radius, at centres
    /// inside, on the edges and off the corners of a diamond map: the same tiles, counted the
    /// same, by every operation, and a restamp changes nothing after a sight.
    #[test]
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, reason = "small")]
    #[allow(clippy::cast_sign_loss, reason = "positive centres")]
    fn stamps_cover_the_disk_tile_by_tile() {
        let (tiles, vertices, visibility) = counts(24, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(12, 12, 1, 0, storage).unwrap();
        for (center_x, center_y) in [(11.5, 12.5), (0.2, 0.9), (23.9, 3.0), (5.0, 23.5)] {
            for radius in 0..=SIGHT_TILES_MAX {
                let rings = radius as f32;
                let (origin_x, origin_y) = ((center_x as u32) as f32, (center_y as u32) as f32);
                let disk = |x: u32, y: u32| {
                    let (dx, dy) = (x as f32 - origin_x, y as f32 - origin_y);
                    dx * dx + dy * dy <= rings * rings
                };
                let expected: vec::Vec<(u32, u32)> = (0..24)
                    .flat_map(|y| (0..24).map(move |x| (x, y)))
                    .filter(|&(x, y)| disk(x, y) && map.tile(x, y).is_some())
                    .collect();
                let before = map.counters().to_vec();
                let count = u32::try_from(expected.len()).unwrap();
                assert_eq!(map.stamp(0, center_x, center_y, rings, true), count);
                for (at, (old, new)) in before.iter().zip(map.counters()).enumerate() {
                    let tile = (u32::try_from(at % 24).unwrap(), u32::try_from(at / 24).unwrap());
                    assert_eq!(new != old, expected.contains(&tile), "{tile:?} r {radius}");
                }
                let seen = map.counters().to_vec();
                assert_eq!(map.restamp(0, center_x, center_y, rings), count);
                assert_eq!(map.counters(), &seen[..], "a restamp after a sight changes nothing");
                assert_eq!(map.stamp(0, center_x, center_y, rings, false), count);
            }
        }
    }

    /// A source moving one tile in each of the eight directions, near the map's edge and in
    /// its middle, for every radius: its two ring deltas (`MoveLineOfSight_005f8cc4`, see then
    /// unsee) leave every counter as losing the old disk and seeing the new one does, counters
    /// that other sources hold included; a source that stays put changes nothing.
    #[test]
    #[allow(clippy::cast_precision_loss, reason = "small")]
    fn ring_deltas_move_the_disk_exactly() {
        let (tiles, vertices, visibility) = counts(24, 2);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(12, 12, 2, 0, storage).unwrap();
        // Another source the moves must not disturb.
        map.stamp(1, 12.5, 12.5, 9.0, true);
        for (x, y) in [(12.5f32, 12.5f32), (1.5, 11.5), (22.5, 12.5)] {
            for radius in [0u32, 1, 2, 3, 6, 7, 12, 32] {
                let r = radius as f32;
                for (dx, dy) in [(-1.0, -1.0), (0.0, -1.0), (1.0, 0.0), (1.0, 1.0), (0.0, 0.0)] {
                    let (to_x, to_y) = (x + dx, y + dy);
                    map.stamp(1, x, y, r, true);
                    let start = map.counters().to_vec();
                    map.stamp(1, x, y, r, false);
                    map.stamp(1, to_x, to_y, r, true);
                    let expected = map.counters().to_vec();
                    map.counters_mut().copy_from_slice(&start);
                    map.stamp_ring_delta(1, (to_x, to_y), (x, y), r, true);
                    map.stamp_ring_delta(1, (x, y), (to_x, to_y), r, false);
                    assert_eq!(map.counters(), &expected[..], "({x}, {y}) by ({dx}, {dy}) r {r}");
                    map.stamp(1, to_x, to_y, r, false);
                }
            }
        }
    }

    /// A flat 6 by 6 map with a vertex rectangle of mixed heights: flattening a 2-tile
    /// footprint lowers its dry vertices to the lowest dry one (0.5), leaves the sunk vertex
    /// and everything outside alone, and keeps every tile's class; a saved height is refused
    /// off the grid or when not finite.
    #[test]
    fn buildings_flatten_dry_ground() {
        let (tiles, vertices, visibility) = counts(12, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(6, 6, 1, 0, storage).unwrap();
        for y in 5..=7 {
            for x in 5..=7 {
                map.heights[y * 13 + x] = 0.5 + (x + y) as f32 * 0.25;
            }
        }
        map.heights[7 * 13 + 7] = -0.1;
        map.heights[4 * 13 + 4] = 9.0;
        map.derive_lowest();
        map.classify_water();
        let classes: vec::Vec<_> = map.tiles.iter().map(|t| t.class).collect();
        assert_eq!(map.flatten(5, 5, 2), Some(3.0));
        assert_eq!(map.lowest(5, 5), 3.0, "a footprint tile takes the level");
        assert_eq!(map.lowest(6, 6), -0.1, "a wet tile keeps its own");
        for y in 5..=7 {
            for x in 5..=7 {
                let expected = if (x, y) == (7, 7) { -0.1 } else { 3.0 };
                assert_eq!(map.vertex_height(x, y), Some(expected), "({x}, {y})");
            }
        }
        assert_eq!(map.vertex_height(4, 4), Some(9.0), "outside the footprint");
        assert!(map.tiles.iter().map(|t| t.class).eq(classes.iter().copied()));
        assert_eq!(map.flatten(0, 0, 2), None, "a corner off the map");
        assert!(!map.restore_height(13 * 13, 0.2), "off the grid");
        assert!(!map.restore_height(5 * 13 + 5, f32::NAN), "not a height");
        assert!(map.restore_height(5 * 13 + 5, 1.0));
        assert_eq!(map.vertex_height(5, 5), Some(1.0));
        assert!(map.restore_height(5 * 13 + 5, -1.0), "either side of sea level");
        assert_eq!(map.lowest(5, 5), -1.0, "a vertex change sets the tiles round it again");
        assert!(map.set_lowest(4, 5, 2.0) && !map.set_lowest(12, 0, 1.0), "on the grid only");
        assert!(!map.set_lowest(4, 5, f32::INFINITY), "a height");
    }

    /// Ground at 1.0 with one vertex at 0.5: levelling a 2-tile footprint from (5, 5) lowers
    /// its vertices to 0.5, and its four tiles take 0.5 as their stored lowest corner, but tile
    /// (7, 7), beside it and sharing the lowered vertex (7, 7), keeps 1.0 (0061d80b sets `+0x10`
    /// for the footprint's tiles only), though its corners now read 0.5.
    #[test]
    fn a_tile_beside_a_levelled_footprint_keeps_its_lowest_corner() {
        let (tiles, vertices, visibility) = counts(12, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![1.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(6, 6, 1, 0, storage).unwrap();
        map.heights.fill(1.0);
        map.heights[5 * 13 + 5] = 0.5;
        map.derive_lowest();
        assert_eq!(map.lowest(7, 7), 1.0, "high ground");
        assert_eq!(map.flatten(5, 5, 2), Some(0.5));
        for (x, y) in [(5, 5), (6, 5), (5, 6), (6, 6)] {
            assert_eq!(map.lowest(x, y), 0.5, "footprint tile ({x}, {y})");
        }
        assert_eq!(map.vertex_height(7, 7), Some(0.5), "the shared vertex is lowered");
        assert_eq!(map.corner_lowest(7, 7), 0.5, "the corners read the lowered vertex");
        assert_eq!(map.lowest(7, 7), 1.0, "the tile beside keeps its stored value");
    }

    /// A blank 6 by 6 chunk whose first tile records player 1's counter 0x0203 (high half of
    /// word 0) and player 2's 0x0100 (low half of word 1): loading it for three players marks
    /// that tile explored (1) for player 1 alone, as the game's start seeds a loaded file
    /// (00519022: a nonzero low byte); player 2's counter has a zero low byte, and every other
    /// tile and player starts unexplored. The word its script left, an island map's 1, comes along.
    #[test]
    fn a_loaded_file_s_counters_seed_explored_tiles() {
        let mut chunk = vec![0u8; scenario::blank::map_bytes(6, 6).unwrap() as usize];
        scenario::blank::map_chunk((6, 6), 0, 1, &|_, _| 0, &mut chunk).unwrap();
        chunk[18..20].copy_from_slice(&0x0203u16.to_le_bytes());
        chunk[20..22].copy_from_slice(&0x0100u16.to_le_bytes());
        // The chunk ends with that word and the cliff set.
        let word = chunk.len() - 8;
        chunk[word] = 1;
        let source = scenario::map::Map::parse(&chunk).unwrap();
        let mut first = None;
        assert_eq!(source.counters(&mut |x, y, p, c| first = first.or(Some((x, y, p, c)))), 2);
        let (x, y, player, counter) = first.unwrap();
        assert_eq!((player, counter), (1, 0x0203));
        let (tiles, vertices, visibility) = counts(12, 3);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let map = Map::load(&source, &[0], 3, storage).unwrap();
        assert_eq!(map.characteristics(), 1, "an island map");
        assert_eq!(map.visibility(1, x, y), 1, "explored");
        assert_eq!(map.visibility(2, x, y), 0, "a zero low byte");
        assert_eq!(map.counters().iter().filter(|c| **c != 0).count(), 1, "nothing else");
    }

    /// A file whose tile (5, 5) is dry at height 0 but carries a water byte, as a saved game's
    /// runway strip over the sea does: the tile is marked water as the file says, the one beside
    /// it is not, and lowering a corner of both marks both, as a vertex change does (00517f1d).
    #[test]
    fn a_loaded_tile_keeps_the_file_s_water_mark() {
        let mut chunk = vec![0u8; scenario::blank::map_bytes(6, 6).unwrap() as usize];
        scenario::blank::map_chunk((6, 6), 0, 1, &|_, _| 0, &mut chunk).unwrap();
        assert_eq!(scenario::map::set_terrain(&mut chunk, (5, 5), (0, 1)), Ok(true));
        let source = scenario::map::Map::parse(&chunk).unwrap();
        let (tiles, vertices, visibility) = counts(12, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::load(&source, &[0], 1, storage).unwrap();
        assert!(map.is_water(5, 5) && map.lowest(5, 5) >= 0.0, "dry, and marked");
        assert!(!map.is_water(6, 5), "beside it");
        assert!(map.set_lowest(5, 5, 1.0) && map.is_water(5, 5), "a levelling leaves the mark");
        assert!(map.restore_height(5 * 13 + 6, -1.0));
        assert!(map.is_water(5, 5) && map.is_water(6, 5), "both under water now");
        assert!(map.restore_height(5 * 13 + 6, 0.0));
        assert!(map.set_lowest(5, 5, 1.0) && !map.is_water(5, 5), "marked again by the corners");
    }

    /// Tile (5, 5) of a flat map with corners 0, 0.4, 0.39 and 1.0: two corners stand 0.4 or
    /// more above the lowest (0.4 itself counts, as `<=` compares); a tile off the map counts
    /// none, and a flat tile none.
    #[test]
    fn raised_corners_count_from_the_lowest() {
        let (tiles, vertices, visibility) = counts(12, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(6, 6, 1, 0, storage).unwrap();
        map.heights[5 * 13 + 6] = 0.4;
        map.heights[6 * 13 + 5] = 0.39;
        map.heights[6 * 13 + 6] = 1.0;
        assert_eq!(map.raised_corners(5, 5), 2);
        assert_eq!(map.raised_corners(8, 8), 0, "flat");
        assert_eq!(map.raised_corners(0, 0), 0, "off the map");
        map.heights[5 * 13 + 5] = -0.5;
        assert_eq!(map.raised_corners(5, 5), 3, "all three from a sunk corner");
        // 0.5 − 0.1f is 0.39999999851, which `f32` would round up to 0.4f: unrounded, it is
        // under, so nothing is raised.
        let (low, high) = (f32::from_bits(0x3dcc_cccd), 0.5f32);
        assert_eq!(high - low, RAISED_HEIGHT, "rounded, it would count");
        for (at, h) in [(5 * 13 + 5, low), (5 * 13 + 6, high), (6 * 13 + 5, low), (6 * 13 + 6, low)]
        {
            map.heights[at] = h;
        }
        assert_eq!(map.raised_corners(5, 5), 0, "the exact difference is under 0.4");
    }

    /// A tile is flat up to 0.7 of the height scale, compared unrounded
    /// (`RTSMap::IsTileFlat` 00518610, `fsub` to `fcompp` at 005186f8): a span between the exact
    /// bound and the `f32` above it is not flat.
    #[test]
    fn a_flat_tile_is_judged_unrounded() {
        let (tiles, vertices, visibility) = counts(12, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(6, 6, 1, 0, storage).unwrap();
        assert!(map.tile_flat(5, 5), "level ground");
        let (low, high) = (f32::from_bits(0x3dcc_cccd), f32::from_bits(0x3ec5_8425));
        for at in [5 * 13 + 5, 5 * 13 + 6, 6 * 13 + 5] {
            map.heights[at] = low;
        }
        map.heights[6 * 13 + 6] = high;
        let rounded = f32::from_bits(0x3e92_50f2);
        assert_eq!(high - low, rounded, "what the span and the bound both round up to");
        assert!(!map.tile_flat(5, 5), "the exact span is over the bound");
        map.heights[6 * 13 + 6] = f32::from_bits(0x3ec5_8424);
        assert!(map.tile_flat(5, 5), "the next height down is under it");
    }

    /// A tile stores its lowest corner, and the depth rule goes by that and not by the corners:
    /// with the vertices raised and the stored corner left deep, as a saved game may hold them,
    /// the tile is classed deep water, and as ground once the stored corner is the mesh's.
    #[test]
    fn a_tile_is_classed_by_its_stored_corner() {
        let (tiles, vertices, visibility) = counts(12, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(6, 6, 1, 0, storage).unwrap();
        let class = |map: &Map<'_>| map.tile(6, 6).map(|tile| tile.class);
        assert!(map.set_lowest(6, 6, -1.0), "deep");
        assert!(map.classify(6, 6, 0));
        assert_eq!(class(&map), Some(TILE_CLASS_DEEP_WATER), "by the stored corner");
        assert!(map.set_lowest(6, 6, map.corner_lowest(6, 6)));
        assert!(map.classify(6, 6, 0));
        assert_eq!(class(&map), Some(0), "ground again");
    }

    /// A flat 6 by 6 map with one sunk vertex: setting a rectangle reaching past the grid's
    /// low and high edges writes only the grid's vertices, wet or dry, and leaves every tile's
    /// class as it was (`GETerrainMesh::SetZ` reclassifies nothing).
    #[test]
    fn heights_set_over_a_rectangle_keep_the_classes() {
        let (tiles, vertices, visibility) = counts(12, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(6, 6, 1, 0, storage).unwrap();
        map.heights[13 + 1] = -2.0;
        map.derive_lowest();
        map.classify_water();
        let classes: vec::Vec<_> = map.tiles.iter().map(|t| t.class).collect();
        assert_eq!(map.set_heights((-3, -1), (1, 2), 0.75), 2 * 3);
        assert_eq!(map.vertex_height(1, 1), Some(0.75), "a wet vertex set too");
        assert_eq!(map.vertex_height(2, 1), Some(0.0), "outside the rectangle");
        assert!(map.tiles.iter().map(|t| t.class).eq(classes.iter().copied()));
        assert_eq!(map.set_heights((10, 11), (14, 20), 1.5), 3 * 2);
        assert_eq!(map.vertex_height(12, 12), Some(1.5));
        assert_eq!(map.set_heights((-5, -5), (-1, 3), 1.5), 0, "wholly off the grid");
    }
}

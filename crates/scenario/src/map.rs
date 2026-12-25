//! The map chunk (kind 4, `EEMap`).
//!
//! An `A`×`B` map lies on an `N`×`N` diamond grid, `N = A + B` (`FUN_005182e2`). Each row `y`
//! holds columns `low..=high`, where `low` starts at `B - 1` and `high` at `B`; `low` falls to 0
//! and `high` rises to `N - 1`, each holds at its edge for a second row, then they turn back.
//! Vertex rows (`N + 1` of them, from `GETerrainMesh::CreateFlatMesh`) do the same from
//! `B - 1` and `B + 1` to `N`, holding three rows at each edge.
//!
//! ```text
//! i32 A, i32 B, u32 K          then per tile (RTSMap::Restore): f32 elevation,
//!                              ceil(K / 2) * 4 bytes, u32 n, n doppelgangers
//! i32 A, i32 B                 then per tile (GETerrainMesh::Load): u8 terrain, u8 variant
//!                              then per vertex: f32 height, u8 shade
//! u32 mesh seed, u32 default terrain, u32, u32 cliff set   (EEMap::Restore)
//! ```
//!
//! A tile's terrain is a `dbterrain.terrain` position; water is not per tile but a global
//! plane set by the water terrain's depth.
//!
//! A tile's objects (`EETile::Restore` 00516c5a, each through `FUN_0040dff9`) are the
//! doppelgangers: what a player remembers of a unit seen there and since lost in the fog. Each
//! is a `u8` kind (0 a plain `EEDoppelganger`, otherwise an `EEComplexDoppelganger`), then
//! `EEDoppelganger::Restore` (005f3bd6): the unit's id (`u32`, `+8`) and the remembering
//! player's number (`i32`, `+0xc`). A complex one goes on (`EEComplexDoppelganger::Restore`
//! 004067a0): the transformation (16 `f32`), `i32 +0x50`, `i32 +0x5c`, `u32 +0x68`,
//! `u32 +0x54`, `f32 +0x58`, `i32 +0x60`, `i32 +0x64`, and from version 0.0xe6 a `u8 +0x6c`.
//! Scenarios hold none; saved games hold thousands.

use crate::{Cursor, Error, index};

/// No side is longer than this; the largest campaign map is 225 by 165.
pub const SIDE_MAX: u32 = 1024;
/// The most players a tile records data for; every campaign map has 17.
pub const TILE_PLAYERS_MAX: u32 = 64;
const TILE_ROW_EDGE_ROWS: u32 = 2;
const VERTEX_ROW_EDGE_ROWS: u32 = 3;

/// One row's columns, `low..=high`, advancing row by row across the diamond.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    low: u32,
    high: u32,
    last: u32,
    low_falling: bool,
    high_rising: bool,
    low_held: u32,
    high_held: u32,
    edge_rows: u32,
}

impl Bounds {
    fn new(low: u32, high: u32, last: u32, edge_rows: u32) -> Bounds {
        assert!(low < high && high <= last);
        assert!(edge_rows >= 2);
        Bounds {
            low,
            high,
            last,
            low_falling: true,
            high_rising: true,
            low_held: 0,
            high_held: 0,
            edge_rows,
        }
    }

    /// This row's columns, then moves to the next row. `None` if the row would be empty, which
    /// only degenerate dimensions produce.
    fn next_row(&mut self) -> Option<(u32, u32)> {
        let row = (self.low, self.high);
        if self.low_falling {
            if self.low == 0 {
                self.low_held += 1;
                self.low_falling = self.low_held + 1 < self.edge_rows;
            } else {
                self.low -= 1;
            }
        } else {
            self.low += 1;
        }
        if self.high_rising {
            if self.high == self.last {
                self.high_held += 1;
                self.high_rising = self.high_held + 1 < self.edge_rows;
            } else {
                self.high += 1;
            }
        } else {
            self.high = self.high.checked_sub(1)?;
        }
        assert!(self.low_held < self.edge_rows && self.high_held < self.edge_rows);
        (row.0 <= row.1 && row.1 <= self.last).then_some(row)
    }
}

/// A tile's simulation data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub x: u32,
    pub y: u32,
    pub elevation: f32,
}

/// A tile's terrain: a `dbterrain.terrain` position, and which texture variant it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terrain {
    pub x: u32,
    pub y: u32,
    pub terrain: u8,
    pub variant: u8,
}

/// A mesh vertex: its height and its shade byte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub x: u32,
    pub y: u32,
    pub height: f32,
    pub shade: u8,
}

/// A doppelganger: a player's memory of a unit seen on a tile and since hidden by the fog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Doppelganger {
    /// The tile it is recorded on.
    pub x: u32,
    pub y: u32,
    /// The remembered unit's id.
    pub unit_id: u32,
    /// The number of the player who remembers it.
    pub player: i32,
    /// Whether it is a complex unit's (with the transformation it was seen at).
    pub complex: bool,
}

/// A doppelganger record's bytes after its kind byte: the id and player, then for a complex
/// one the transformation, seven words and, from 0.0xe6, a byte.
pub(crate) const DOPPELGANGER_BYTES: u32 = 8;
pub(crate) const COMPLEX_DOPPELGANGER_BYTES: u32 = 8 + 64 + 7 * 4;
/// The most doppelgangers one tile holds: one per player and unit is far more than any file.
pub const TILE_OBJECTS_MAX: u32 = 4096;

/// A decoded map chunk, borrowing the unpacked bytes.
#[derive(Clone, Copy, Debug)]
pub struct Map<'a> {
    pub side_a: u32,
    pub side_b: u32,
    pub(crate) tile_players: u32,
    /// Whether complex doppelgangers end with the byte of version 0.0xe6.
    pub(crate) complex_flag: bool,
    /// How many doppelgangers the tiles hold.
    pub doppelganger_count: u32,
    /// Where the terrain begins in the chunk.
    pub(crate) terrain_at: u32,
    pub(crate) tiles: &'a [u8],
    pub(crate) terrain: &'a [u8],
    pub(crate) vertices: &'a [u8],
    pub mesh_seed: u32,
    pub default_terrain: u32,
    /// `EEMap+0x181730`, which `EEMap::Save` (005138c9) writes between the default terrain and
    /// the cliff set: the random map script's `MapCharacteristics` (1 an island map, 2 a
    /// waterless one), which the computer players' rules read in a saved game too.
    pub word_181730: u32,
    /// The map's cliff set (`EEMap +0x181740`, written last by `EEMap::Save` 005138c9): a
    /// `dbcliffterrain` position, whose faces the cliff painter draws.
    pub cliff_set: u32,
}

impl<'a> Map<'a> {
    /// Frames the whole chunk, which must end exactly at its last byte, at the current format
    /// (every map chunk in the user's scenarios and saved games is 0.231).
    pub fn parse(bytes: &'a [u8]) -> Result<Map<'a>, Error> {
        Map::parse_versioned(bytes, (0, 0xe7))
    }

    /// Frames the whole chunk as `RTSMap::Restore` reads one of `version`.
    pub fn parse_versioned(bytes: &'a [u8], (major, minor): (u32, u32)) -> Result<Map<'a>, Error> {
        let mut cursor = Cursor { bytes, offset: 0 };
        let (side_a, side_b) = sides(&mut cursor)?;
        let tile_players = cursor.u32()?;
        if tile_players > TILE_PLAYERS_MAX {
            return Err(Error::Malformed);
        }
        // `FUN_0040dff9` reads the old layouts below 0.0xbd; no file holds them.
        if major == 0 && minor < 0xbd {
            return Err(Error::UnsupportedVersion { major, minor });
        }
        let complex_flag = major != 0 || minor >= 0xe6;
        let tile_count = cells(side_a, side_b, false)?;
        let tiles_at = cursor.offset;
        let mut doppelganger_count = 0u32;
        for _ in 0..tile_count {
            let objects = tile_record(&mut cursor, tile_players, complex_flag, &mut |_| {})?;
            doppelganger_count = doppelganger_count.checked_add(objects).ok_or(Error::Malformed)?;
        }
        let tiles = &bytes[index(tiles_at)..index(cursor.offset)];
        if sides(&mut cursor)? != (side_a, side_b) {
            return Err(Error::Malformed);
        }
        let terrain_at = cursor.offset;
        let terrain = cursor.take(tile_count * 2)?;
        let vertices = cursor.take(cells(side_a, side_b, true)? * 5)?;
        let (mesh_seed, default_terrain) = (cursor.u32()?, cursor.u32()?);
        let word_181730 = cursor.u32()?;
        let cliff_set = cursor.u32()?;
        if !cursor.at_end() {
            return Err(Error::Malformed);
        }
        assert_eq!(terrain.len(), index(tile_count) * 2);
        assert_eq!(vertices.len() % 5, 0, "five bytes per vertex");
        assert!(vertices.len() / 5 > index(tile_count), "a mesh has more vertices than tiles");
        Ok(Map {
            side_a,
            side_b,
            tile_players,
            complex_flag,
            doppelganger_count,
            terrain_at,
            tiles,
            terrain,
            vertices,
            mesh_seed,
            default_terrain,
            word_181730,
            cliff_set,
        })
    }

    /// How many players each tile records data for.
    pub fn tile_players(&self) -> u32 {
        assert!(self.tile_players <= TILE_PLAYERS_MAX, "checked by parse");
        self.tile_players
    }

    /// Every tile, row by row.
    pub fn tiles(&self, found: &mut dyn FnMut(Tile)) -> u32 {
        let mut cursor = Cursor { bytes: self.tiles, offset: 0 };
        let (players, flag) = (self.tile_players, self.complex_flag);
        let count = walk(self.side_a, self.side_b, false, &mut |x, y| {
            let at = cursor.offset;
            tile_record(&mut cursor, players, flag, &mut |_| {}).expect("parse framed the tiles");
            let record = &self.tiles[index(at)..index(at + 4)];
            let elevation = f32::from_le_bytes([record[0], record[1], record[2], record[3]]);
            found(Tile { x, y, elevation });
        });
        assert!(cursor.at_end(), "every tile record was read");
        assert!(index(count) * 8 <= self.tiles.len(), "a height and a count at least a tile");
        count
    }

    /// Every nonzero visibility counter the tiles record, tile by tile in file order, as
    /// (x, y, player, counter): `RTSTile::Restore` (00519eb8) reads the players' counters two
    /// to a word, each player's in its half (the low half for an even player). Returns how
    /// many.
    pub fn counters(&self, found: &mut dyn FnMut(u32, u32, u32, u16)) -> u32 {
        let mut cursor = Cursor { bytes: self.tiles, offset: 0 };
        let (players, flag) = (self.tile_players, self.complex_flag);
        let mut reported = 0u32;
        walk(self.side_a, self.side_b, false, &mut |x, y| {
            let words = index(cursor.offset + 4);
            tile_record(&mut cursor, players, flag, &mut |_| {}).expect("parse framed the tiles");
            for player in 0..players {
                let at = words + index(player / 2 * 4 + player % 2 * 2);
                let counter = u16::from_le_bytes([self.tiles[at], self.tiles[at + 1]]);
                if counter != 0 {
                    found(x, y, player, counter);
                    reported += 1;
                }
            }
        });
        assert!(cursor.at_end(), "every tile record was read");
        assert!(players <= TILE_PLAYERS_MAX, "checked by parse");
        reported
    }

    /// Every doppelganger, tile by tile in file order. Returns how many.
    pub fn doppelgangers(&self, found: &mut dyn FnMut(Doppelganger)) -> u32 {
        let mut cursor = Cursor { bytes: self.tiles, offset: 0 };
        let (players, flag) = (self.tile_players, self.complex_flag);
        let mut seen = 0u32;
        walk(self.side_a, self.side_b, false, &mut |x, y| {
            let objects =
                tile_record(&mut cursor, players, flag, &mut |(unit_id, player, complex)| {
                    found(Doppelganger { x, y, unit_id, player, complex });
                });
            seen += objects.expect("parse framed the tiles");
        });
        assert!(cursor.at_end(), "every tile record was read");
        assert_eq!(seen, self.doppelganger_count, "the count parse made");
        seen
    }

    /// Every tile's terrain, row by row.
    pub fn terrain(&self, found: &mut dyn FnMut(Terrain)) -> u32 {
        let mut cells = self.terrain.chunks_exact(2);
        let count = walk(self.side_a, self.side_b, false, &mut |x, y| {
            let cell = cells.next().expect("parse sized the terrain");
            found(Terrain { x, y, terrain: cell[0], variant: cell[1] });
        });
        assert!(cells.next().is_none(), "every terrain cell was read");
        assert_eq!(index(count) * 2, self.terrain.len());
        count
    }

    /// Every mesh vertex, row by row.
    pub fn vertices(&self, found: &mut dyn FnMut(Vertex)) -> u32 {
        let mut records = self.vertices.chunks_exact(5);
        let count = walk(self.side_a, self.side_b, true, &mut |x, y| {
            let record = records.next().expect("parse sized the vertices");
            let height = f32::from_le_bytes([record[0], record[1], record[2], record[3]]);
            found(Vertex { x, y, height, shade: record[4] });
        });
        assert!(records.next().is_none(), "every vertex was read");
        assert_eq!(index(count) * 5, self.vertices.len());
        count
    }
}

/// The number of tiles and of mesh vertices in a map with these sides.
pub fn cell_counts(side_a: u32, side_b: u32) -> Result<(u32, u32), Error> {
    if !(2..=SIDE_MAX).contains(&side_a) || !(2..=SIDE_MAX).contains(&side_b) {
        return Err(Error::Malformed);
    }
    let counts = (cells(side_a, side_b, false)?, cells(side_a, side_b, true)?);
    assert!(counts.1 > counts.0);
    Ok(counts)
}

/// Calls `visit(x, y)` for every tile of a map with these sides, row by row, as the file
/// stores them. Returns how many.
pub fn for_each_tile(
    side_a: u32,
    side_b: u32,
    visit: &mut dyn FnMut(u32, u32),
) -> Result<u32, Error> {
    let (tiles, _) = cell_counts(side_a, side_b)?;
    let walked = walk(side_a, side_b, false, visit);
    assert_eq!(walked, tiles);
    assert!(walked >= side_a * side_b, "the diamond covers the whole rectangle");
    Ok(walked)
}

/// Calls `visit(x, y)` for every mesh vertex of a map with these sides, row by row, as the file
/// stores them (`GETerrainMesh::CreateFlatMesh`'s vertex rows). Returns how many.
pub fn for_each_vertex(
    side_a: u32,
    side_b: u32,
    visit: &mut dyn FnMut(u32, u32),
) -> Result<u32, Error> {
    let (tiles, vertices) = cell_counts(side_a, side_b)?;
    let walked = walk(side_a, side_b, true, visit);
    assert_eq!(walked, vertices);
    assert!(walked > tiles, "a mesh has more vertices than tiles");
    Ok(walked)
}

/// Sets the terrain and texture variant of tile `(x, y)` in an unpacked map chunk, in place.
/// Returns whether the tile is on the map; the chunk must frame as [`Map::parse`] reads it.
pub fn set_terrain(
    body: &mut [u8],
    (x, y): (u32, u32),
    (terrain, variant): (u8, u8),
) -> Result<bool, Error> {
    let (side_a, side_b, start) = {
        let map = Map::parse(body)?;
        (map.side_a, map.side_b, map.terrain_at)
    };
    let tile_count = cells(side_a, side_b, false)?;
    let (mut position, mut seen) = (None, 0u32);
    walk(side_a, side_b, false, &mut |cx, cy| {
        if (cx, cy) == (x, y) {
            position = Some(seen);
        }
        seen += 1;
    });
    let Some(position) = position else { return Ok(false) };
    let at = index(start + 2 * position);
    body[at] = terrain;
    body[at + 1] = variant;
    assert_eq!(body[at], terrain, "the terrain is set");
    assert_eq!(body[at + 1], variant, "the variant is set");
    assert!(position < tile_count, "a tile of the map");
    assert_eq!(seen, tile_count, "every tile walked");
    Ok(true)
}

/// One tile as `RTSTile::Restore` and `EETile::Restore` read it: the elevation, the players'
/// visibility words, then its doppelgangers, each reported as (unit id, player, complex).
/// Returns how many it holds.
fn tile_record(
    cursor: &mut Cursor<'_>,
    tile_players: u32,
    complex_flag: bool,
    found: &mut dyn FnMut((u32, i32, bool)),
) -> Result<u32, Error> {
    let before = cursor.offset;
    cursor.take(4 + tile_players.div_ceil(2) * 4)?;
    let count = cursor.u32()?;
    if count > TILE_OBJECTS_MAX {
        return Err(Error::Malformed);
    }
    for _ in 0..count {
        let complex = cursor.u8()? != 0;
        let unit_id = cursor.u32()?;
        let player = cursor.i32()?;
        if complex {
            cursor
                .take(COMPLEX_DOPPELGANGER_BYTES - DOPPELGANGER_BYTES + u32::from(complex_flag))?;
        }
        found((unit_id, player, complex));
    }
    assert!(cursor.offset >= before + 8 + count * (1 + DOPPELGANGER_BYTES), "the records read");
    assert!(count <= TILE_OBJECTS_MAX, "a bounded tile");
    Ok(count)
}

pub(crate) fn sides(cursor: &mut Cursor<'_>) -> Result<(u32, u32), Error> {
    let side_a = u32::try_from(cursor.i32()?).map_err(|_| Error::Malformed)?;
    let side_b = u32::try_from(cursor.i32()?).map_err(|_| Error::Malformed)?;
    if !(2..=SIDE_MAX).contains(&side_a) || !(2..=SIDE_MAX).contains(&side_b) {
        return Err(Error::Malformed);
    }
    assert!(side_a + side_b <= 2 * SIDE_MAX);
    Ok((side_a, side_b))
}

/// How many cells (tiles, or vertices) a map of these sides has; an error if its rows don't
/// form a diamond.
fn cells(side_a: u32, side_b: u32, vertices: bool) -> Result<u32, Error> {
    let (rows, mut bounds) = row_bounds(side_a, side_b, vertices);
    let mut count: u32 = 0;
    for _ in 0..rows {
        let (low, high) = bounds.next_row().ok_or(Error::Malformed)?;
        count += high - low + 1;
    }
    assert!(count >= rows);
    assert!(u64::from(count) <= u64::from(rows) * u64::from(rows), "rows are at most `rows` wide");
    Ok(count)
}

fn row_bounds(side_a: u32, side_b: u32, vertices: bool) -> (u32, Bounds) {
    let side = side_a + side_b;
    assert!(side_b >= 1 && side <= 2 * SIDE_MAX);
    if vertices {
        (side + 1, Bounds::new(side_b - 1, side_b + 1, side, VERTEX_ROW_EDGE_ROWS))
    } else {
        (side, Bounds::new(side_b - 1, side_b, side - 1, TILE_ROW_EDGE_ROWS))
    }
}

/// Calls `visit(x, y)` for every tile (or vertex) of a parsed map, row by row.
pub(crate) fn walk_cells(
    side_a: u32,
    side_b: u32,
    vertices: bool,
    visit: &mut dyn FnMut(u32, u32),
) -> u32 {
    let walked = walk(side_a, side_b, vertices, visit);
    assert!(walked >= side_a * side_b, "the diamond covers the rectangle");
    assert!(walked <= (2 * SIDE_MAX + 1) * (2 * SIDE_MAX + 1), "a bounded grid");
    walked
}

/// Calls `visit(x, y)` for every cell, row by row; `cells` has already checked the rows.
fn walk(side_a: u32, side_b: u32, vertices: bool, visit: &mut dyn FnMut(u32, u32)) -> u32 {
    let (rows, mut bounds) = row_bounds(side_a, side_b, vertices);
    let mut count: u32 = 0;
    for y in 0..rows {
        let (low, high) = bounds.next_row().expect("parse checked every row");
        for x in low..=high {
            visit(x, y);
            count += 1;
        }
    }
    assert!(count >= rows);
    count
}

/// Gives the default terrain to what an unpacked map chunk paints with a terrain the game's
/// table lacks, as `EEMap::Restore` (0051241d) does while it reads one: `known` says whether
/// `EETerrainTable::Get` (004d5d21) finds a terrain at a position. The map's own default terrain
/// falls back on `first`, the first terrain the table holds (`DAT_008d1fd0`), and every tile of
/// an unknown terrain takes the map's default. Returns how many tiles it repainted.
pub fn mend_terrains(
    bytes: &mut [u8],
    first: u8,
    known: &dyn Fn(u8) -> bool,
) -> Result<u32, Error> {
    assert!(known(first), "the fallback is in the table");
    let (terrain_at, terrain_bytes, named) = {
        let map = Map::parse(bytes)?;
        (index(map.terrain_at), map.terrain.len(), map.default_terrain)
    };
    let default = u8::try_from(named).ok().filter(|t| known(*t)).unwrap_or(first);
    // The chunk ends with the mesh seed, the default terrain, the characteristics and the set.
    let default_at = bytes.len() - 12;
    bytes[default_at..default_at + 4].copy_from_slice(&u32::from(default).to_le_bytes());
    let mut mended = 0u32;
    for tile in bytes[terrain_at..terrain_at + terrain_bytes].chunks_exact_mut(2) {
        if !known(tile[0]) {
            tile[0] = default;
            mended += 1;
        }
    }
    assert!(index(mended) * 2 <= terrain_bytes, "a tile at most each");
    assert!(known(default), "every tile's terrain is in the table now");
    Ok(mended)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map whose tiles or default name a terrain the table lacks takes the default in their
    /// place, and the table's first where the default is unknown too; the rest stays as it was.
    #[test]
    fn unknown_terrains_take_the_default() {
        let known = |t: u8| t == 2 || t == 3 || t == 7;
        let mut body = [0u8; 1 << 14];
        for (default, expected) in [(7u32, 7u8), (1, 2), (300, 2)] {
            let length = crate::blank::map_chunk((6, 6), 3, 1, &|_, _| 0, &mut body).unwrap();
            let chunk = &mut body[..index(length)];
            let at = chunk.len() - 12;
            chunk[at..at + 4].copy_from_slice(&default.to_le_bytes());
            let terrain_at = index(Map::parse(chunk).unwrap().terrain_at);
            chunk[terrain_at] = 0;
            chunk[terrain_at + 2] = 200;
            assert_eq!(mend_terrains(chunk, 2, &known), Ok(2));
            let map = Map::parse(chunk).unwrap();
            assert_eq!(map.default_terrain, u32::from(expected));
            let (mut position, mut others) = (0, 0);
            map.terrain(&mut |cell| {
                let wanted = if position < 2 { expected } else { 3 };
                assert_eq!(cell.terrain, wanted, "tile {position}");
                position += 1;
                others += u32::from(cell.terrain == 3);
            });
            assert_eq!(others, position - 2, "the known tiles stay");
            assert_eq!(mend_terrains(chunk, 2, &known), Ok(0), "nothing left to mend");
        }
    }

    /// Every row of every map up to 64 by 64 is a non-empty span inside the grid.
    #[test]
    fn rows_form_a_diamond_for_every_size() {
        for side_a in 2..=64 {
            for side_b in 2..=64 {
                let tiles = cells(side_a, side_b, false).unwrap();
                let vertices = cells(side_a, side_b, true).unwrap();
                assert!(tiles >= side_a * side_b, "{side_a}x{side_b}: {tiles}");
                assert!(vertices > tiles);
            }
        }
    }
}

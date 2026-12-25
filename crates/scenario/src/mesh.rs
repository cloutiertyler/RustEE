//! A map chunk's mesh, addressed by grid position, for the scenario editor's brushes: each
//! tile's terrain byte (the mesh tile record's byte 2, `EEMap::SetTileTerrain_00513941`), each
//! vertex's height and colour byte (`+8` of the mesh's vertex record), and the colour pass the
//! terrain brush and the cliff painter run over a rectangle (`FUN_00512dfb`,
//! `notes/scenario-editor.md` 1).
//!
//! The colour byte is an index into the terrain colour table (`textures\ColorPalette.tga`):
//! `GETerrainMesh::SetColorSet` (1003c3c2) stores the entry of a colour set (a
//! `dbterraintype`'s run of colours) that the mesh's 64 × 64 colour noise picks at the vertex
//! (`notes/rendering.md` 8.2.1). The noise is the view's, so the caller picks the byte.

use crate::map::{Map, SIDE_MAX};
use crate::{Error, index};

const ROWS_MAX: usize = 2 * SIDE_MAX as usize + 1;

/// Rows of cells: each row's first column, and the position of its first cell in the file's
/// order (one more entry, the total, closes the last row).
pub(crate) struct Rows {
    lows: [u16; ROWS_MAX],
    pub(crate) firsts: [u32; ROWS_MAX + 1],
    pub(crate) count: u32,
}

impl Rows {
    pub(crate) fn new() -> Rows {
        let rows = Rows { lows: [0; ROWS_MAX], firsts: [0; ROWS_MAX + 1], count: 0 };
        assert_eq!(rows.firsts.len(), rows.lows.len() + 1, "a closing entry");
        assert_eq!(rows.count, 0, "empty until walked");
        rows
    }

    /// The position of cell `(x, y)` in the file's order, if a row holds it.
    pub(crate) fn cell(&self, (x, y): (i64, i64)) -> Option<u32> {
        let y = usize::try_from(y).ok().filter(|y| *y < index(self.count))?;
        let (low, first) = (u32::from(self.lows[y]), self.firsts[y]);
        let width = self.firsts[y + 1] - first;
        let x = u32::try_from(x).ok().filter(|x| *x >= low && *x - low < width)?;
        assert!(width > 0, "rows are not empty");
        assert!(self.firsts[y + 1] > first, "positions rise row by row");
        Some(first + x - low)
    }
}

/// Fills `rows` with the rows of a map's tiles (or vertices); returns the cell count.
/// Refuses a map whose vertex heights are not all finite: the readers of heights (and the
/// editor's brush, which adds to them) hold finite heights as an invariant, and every map the
/// game writes has them, so a NaN or an infinity is a damaged file, caught here at the edge.
pub(crate) fn check_heights(body: &[u8], vertices_at: u32, vertices: u32) -> Result<(), Error> {
    assert!(index(vertices_at + vertices * 5) <= body.len(), "the vertices lie in the body");
    for vertex in 0..vertices {
        let at = index(vertices_at + vertex * 5);
        let bytes = [body[at], body[at + 1], body[at + 2], body[at + 3]];
        if !f32::from_le_bytes(bytes).is_finite() {
            return Err(Error::Malformed);
        }
    }
    Ok(())
}

pub(crate) fn rows_of(side_a: u32, side_b: u32, vertices: bool, rows: &mut Rows) -> u32 {
    let mut count = 0u32;
    let mut current: Option<u32> = None;
    crate::map::walk_cells(side_a, side_b, vertices, &mut |x, y| {
        if current != Some(y) {
            rows.lows[index(y)] = u16::try_from(x).expect("columns fit u16");
            rows.firsts[index(y)] = count;
            current = Some(y);
        }
        count += 1;
    });
    let walked = current.map_or(0, |y| y + 1);
    rows.firsts[index(walked)] = count;
    rows.count = walked;
    assert!(count > 0, "a map has cells");
    assert!(walked as usize <= ROWS_MAX, "rows within the table");
    assert_eq!(rows.firsts[index(walked)], count, "the closing entry is the total");
    count
}

/// An unpacked map chunk's mesh, edited in place.
#[allow(missing_debug_implementations, reason = "it borrows a whole chunk")]
pub struct Mesh<'b> {
    body: &'b mut [u8],
    tiles: Rows,
    vertices: Rows,
    terrain_at: u32,
    vertices_at: u32,
}

/// The vertices of a tile the colour pass visits, by corner: 0 is `(x, y + 1)`, 1
/// `(x + 1, y + 1)`, 2 `(x, y)`, 3 `(x + 1, y)`.
const CORNERS: [(i64, i64); 4] = [(0, 1), (1, 1), (0, 0), (1, 0)];

impl<'b> Mesh<'b> {
    /// The mesh of the map chunk `body`. Saved games' tiles hold doppelgangers, which the
    /// editor never meets: they are refused (`Error::Unsupported`).
    pub fn open(body: &'b mut [u8]) -> Result<Mesh<'b>, Error> {
        let (side_a, side_b, tile_players, doppelgangers) = {
            let map = Map::parse(body)?;
            (map.side_a, map.side_b, map.tile_players(), map.doppelganger_count)
        };
        if doppelgangers != 0 {
            return Err(Error::Unsupported);
        }
        let tile_bytes = 4 + tile_players.div_ceil(2) * 4 + 4;
        let mut mesh =
            Mesh { body, tiles: Rows::new(), vertices: Rows::new(), terrain_at: 0, vertices_at: 0 };
        let tiles = rows_of(side_a, side_b, false, &mut mesh.tiles);
        let vertices = rows_of(side_a, side_b, true, &mut mesh.vertices);
        mesh.terrain_at = 12 + tiles * tile_bytes + 8;
        mesh.vertices_at = mesh.terrain_at + tiles * 2;
        assert!(index(mesh.vertices_at + vertices * 5) <= mesh.body.len(), "vertices fit");
        check_heights(mesh.body, mesh.vertices_at, vertices)?;
        assert_eq!(mesh.vertices.count, mesh.tiles.count + 1, "a vertex row more");
        Ok(mesh)
    }

    fn tile(&self, x: i64, y: i64) -> Option<usize> {
        let found = self.tiles.cell((x, y)).map(|t| index(self.terrain_at + t * 2));
        assert!(found.is_none_or(|at| at + 2 <= index(self.vertices_at)), "in the terrain");
        found
    }

    fn vertex(&self, x: i64, y: i64) -> Option<usize> {
        let found = self.vertices.cell((x, y)).map(|v| index(self.vertices_at + v * 5));
        assert!(found.is_none_or(|at| at + 5 <= self.body.len()), "in the vertices");
        found
    }

    /// Tile `(x, y)`'s terrain, if the map has the tile.
    pub fn terrain(&self, x: u32, y: u32) -> Option<u8> {
        self.tile(i64::from(x), i64::from(y)).map(|at| self.body[at])
    }

    /// Tile `(x, y)`'s water byte (0 dry, else 1 and the shoreline bits).
    pub fn water(&self, x: u32, y: u32) -> Option<u8> {
        self.tile(i64::from(x), i64::from(y)).map(|at| self.body[at + 1])
    }

    /// Paints tile `(x, y)` with `terrain` as `EEMap::SetTileTerrain_00513941` does: the
    /// terrain byte only, the water byte kept. Whether the map has the tile.
    pub fn set_terrain(&mut self, x: u32, y: u32, terrain: u8) -> bool {
        let Some(at) = self.tile(i64::from(x), i64::from(y)) else { return false };
        let water = self.body[at + 1];
        self.body[at] = terrain;
        assert_eq!(self.body[at + 1], water, "the water byte is kept");
        assert_eq!(self.body[at], terrain, "painted");
        true
    }

    /// Writes tile `(x, y)`'s water byte, as the mesh's shoreline pass leaves a generated map's
    /// (`GETerrainMesh::ComputeShorelines` 10038e18). Whether the map has the tile.
    pub fn set_water(&mut self, x: u32, y: u32, water: u8) -> bool {
        assert!(water < 0x20, "wet and four shoreline bits");
        let Some(at) = self.tile(i64::from(x), i64::from(y)) else { return false };
        self.body[at + 1] = water;
        assert_eq!(self.water(x, y), Some(water), "written");
        true
    }

    /// The default terrain (`DAT_008d1fd0`) and the cliff set (`SetCliffTexture_00513923`) the
    /// map keeps after its mesh; -1 for a set the script did not name.
    pub fn set_defaults(&mut self, terrain: u8, cliff_set: u32) {
        let end = self.body.len();
        assert!(end >= 16, "a parsed map ends with four words");
        self.body[end - 12..end - 8].copy_from_slice(&u32::from(terrain).to_le_bytes());
        self.body[end - 4..].copy_from_slice(&cliff_set.to_le_bytes());
        assert_eq!(self.body.len(), end, "in place");
    }

    /// Vertex `(x, y)`'s height, if the mesh has the vertex.
    pub fn height(&self, x: u32, y: u32) -> Option<f32> {
        let at = self.vertex(i64::from(x), i64::from(y))?;
        let height = f32::from_le_bytes(self.body[at..at + 4].try_into().expect("four bytes"));
        assert!(height.is_finite(), "maps hold finite heights");
        Some(height)
    }

    /// Sets vertex `(x, y)`'s height (a finite one); whether the mesh has the vertex.
    pub fn set_height(&mut self, x: u32, y: u32, height: f32) -> bool {
        assert!(height.is_finite(), "maps hold finite heights");
        let Some(at) = self.vertex(i64::from(x), i64::from(y)) else { return false };
        self.body[at..at + 4].copy_from_slice(&height.to_le_bytes());
        assert_eq!(self.height(x, y), Some(height), "written");
        true
    }

    /// Vertex `(x, y)`'s colour byte, if the mesh has the vertex.
    pub fn shade(&self, x: u32, y: u32) -> Option<u8> {
        self.vertex(i64::from(x), i64::from(y)).map(|at| self.body[at + 4])
    }

    /// Sets vertex `(x, y)`'s colour byte; whether the mesh has the vertex.
    pub fn set_shade(&mut self, x: u32, y: u32, shade: u8) -> bool {
        let Some(at) = self.vertex(i64::from(x), i64::from(y)) else { return false };
        self.body[at + 4] = shade;
        assert_eq!(self.body[at + 4], shade, "written");
        assert!(at >= index(self.vertices_at), "a vertex, not a tile");
        true
    }

    /// The colour pass over tiles `left..=right` by rows `top` down to `bottom`
    /// (`FUN_00512dfb`): for each tile on the map, the vertices it owns in the rectangle get
    /// the colour byte `pick(x, y)` chooses, unless they lie more than `scale` below the sea
    /// (`−scale ≤ height`, `+0x1816d8`), whose bytes the water's colour set keeps. Which
    /// corners a tile owns (the original's order): in the bottom row its upper corners (0 and
    /// 1), only corner 1 at the left end; above it every corner, but only the right ones (1
    /// and 3) in the left column. So the pass colours the vertices `left + 1..=right + 1` by
    /// `bottom + 1..=top + 1`, those whose four tiles all lie in the rectangle, some more than
    /// once. Returns how many bytes it wrote.
    pub fn colour_rectangle(
        &mut self,
        (left, right): (i64, i64),
        (top, bottom): (i64, i64),
        scale: f32,
        pick: &mut dyn FnMut(u32, u32) -> u8,
    ) -> u32 {
        assert!(scale > 0.0, "the map's scale");
        let mut written = 0u32;
        let rows = i64::from(self.tiles.count);
        for y in (bottom.max(-1)..=top.min(rows)).rev() {
            for x in left.max(-1)..=right.min(rows) {
                if self.tile(x, y).is_none() {
                    continue;
                }
                for (corner, (dx, dy)) in CORNERS.into_iter().enumerate() {
                    let owned = match (y == bottom, x == left) {
                        (true, true) => corner == 1,
                        (true, false) => corner < 2,
                        (false, true) => corner == 1 || corner == 3,
                        (false, false) => true,
                    };
                    let (vx, vy) = (x + dx, y + dy);
                    let Some(height) = self.vertex(vx, vy).map(|_| self.height_at(vx, vy)) else {
                        continue;
                    };
                    if !owned || -scale > height {
                        continue;
                    }
                    let (vx, vy) = (u32::try_from(vx).expect("on"), u32::try_from(vy).expect("on"));
                    let shade = pick(vx, vy);
                    assert!(self.set_shade(vx, vy, shade), "a tile's corner is a vertex");
                    written += 1;
                }
            }
        }
        assert!(u64::from(written) <= 4 * u64::from(self.tiles.firsts[index(self.tiles.count)]));
        written
    }

    fn height_at(&self, x: i64, y: i64) -> f32 {
        let at = self.vertex(x, y).expect("a vertex of the mesh");
        let height = f32::from_le_bytes(self.body[at..at + 4].try_into().expect("four bytes"));
        assert!(height.is_finite(), "maps hold finite heights");
        height
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// A blank 16 by 16 map's chunk (`crate::blank`), every tile terrain 3 and every colour byte 9.
    fn chunk() -> Vec<u8> {
        let mut body = std::vec![0u8; crate::blank::map_bytes(16, 16).unwrap() as usize];
        let written = crate::blank::map_chunk((16, 16), 3, 1, &|_, _| 9, &mut body).unwrap();
        assert_eq!(written as usize, body.len());
        body
    }

    /// Painting writes the terrain byte and keeps the water byte; tiles off the diamond are
    /// refused and change nothing.
    #[test]
    fn painting_keeps_the_water_byte() {
        let mut body = chunk();
        let mut mesh = Mesh::open(&mut body).unwrap();
        let (x, y) = (16, 16);
        assert_eq!(mesh.terrain(x, y), Some(3));
        let at = mesh.tile(16, 16).unwrap();
        mesh.body[at + 1] = 0x1d;
        assert!(mesh.set_terrain(x, y, 7));
        assert_eq!((mesh.terrain(x, y), mesh.water(x, y)), (Some(7), Some(0x1d)));
        assert!(!mesh.set_terrain(0, 0, 7), "a corner of the grid is off the diamond");
        assert_eq!(mesh.terrain(0, 0), None);
    }

    /// The colour pass over tiles 10..=12 by 10..=12 writes exactly the vertices 11..=13 by
    /// 11..=13, each with its pick; a vertex deeper than the scale keeps its byte.
    #[test]
    fn the_colour_pass_colours_the_inner_vertices() {
        let mut body = chunk();
        let mut mesh = Mesh::open(&mut body).unwrap();
        let deep = mesh.vertex(12, 12).unwrap();
        mesh.body[deep..deep + 4].copy_from_slice(&(-0.5f32).to_le_bytes());
        let before: Vec<u8> = (0..33)
            .flat_map(|y| (0..33).map(move |x| (x, y)))
            .map(|(x, y)| mesh.shade(x, y).unwrap_or(0))
            .collect();
        let mut seen = Vec::new();
        let written = mesh.colour_rectangle((10, 12), (12, 10), 0.408_248_3, &mut |x, y| {
            seen.push((x, y));
            u8::try_from(x + y).unwrap()
        });
        seen.sort_unstable();
        seen.dedup();
        let inner = (11..=13).flat_map(|x| (11..=13).map(move |y| (x, y)));
        let inner: Vec<(u32, u32)> = inner.filter(|v| *v != (12, 12)).collect();
        assert_eq!(seen, inner, "the inner vertices but the deep one");
        assert!(written >= 8, "some vertices twice");
        for y in 0..33u32 {
            for x in 0..33u32 {
                let Some(shade) = mesh.shade(x, y) else { continue };
                let expected = if inner.contains(&(x, y)) {
                    u8::try_from(x + y).unwrap()
                } else {
                    before[(y * 33 + x) as usize]
                };
                assert_eq!(shade, expected, "({x}, {y})");
            }
        }
    }
}

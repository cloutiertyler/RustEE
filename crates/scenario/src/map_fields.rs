//! The map chunk (kind 4) in full: every tile as `RTSTile::Restore` (00519eb8) and
//! `EETile::Restore` (00516c5a) read it and their `Save`s (00519ff7, 00516d6b) write it, the
//! terrain mesh, and `EEMap::Save`'s (005138c9) three words. `RTSMap::Save` (00519136) writes
//! the sides and the players' count, then each tile of the diamond row by row, then
//! `GETerrainMesh::Save` (the sides again, each tile's terrain and variant, each vertex's height
//! and shade, and the mesh's seed); `EEMap::Save` then writes the default terrain (`+0x181734`),
//! `+0x181730` and the colour set (`+0x181740`).
//!
//! `crate::map` frames the chunk and reads what play needs; this module reads every field of
//! the tiles' doppelgangers and writes the whole chunk from a [`Source`], which a world can be
//! as well as a file, so a map the original wrote is written again byte for byte
//! (`notes/saved-games-format.md` 6).
//!
//! `EETile::Save` writes only the objects that `FUN_005f3b52` keeps (the doppelgangers whose
//! unit still matters); a source gives the ones to write.

use crate::{
    Cursor, Error, index,
    map::{self, COMPLEX_DOPPELGANGER_BYTES, DOPPELGANGER_BYTES, Map, TILE_OBJECTS_MAX},
    writer::Writer,
};

/// The largest visibility block a tile holds.
const VISIBILITY_BYTES_MAX: u32 = map::TILE_PLAYERS_MAX.div_ceil(2) * 4;
const _: () = assert!(VISIBILITY_BYTES_MAX == 128, "two players a word");

/// The fields of a complex unit's doppelganger after the id and the player, named by where
/// `EEComplexDoppelganger::Restore` (004067a0) puts them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Complex {
    /// The transformation the unit was seen at (`GETransformation::Load`: 16 `f32`).
    pub transformation: [f32; 16],
    /// `+0x50`, written from the graphic's `+0x304`.
    pub word_50: i32,
    pub word_5c: i32,
    pub word_68: u32,
    pub word_54: u32,
    pub float_58: f32,
    pub word_60: i32,
    pub word_64: i32,
    /// `+0x6c`, read and written from format 0.0xe6 only.
    pub byte_6c: u8,
}

/// One doppelganger as its kind byte and `Restore` give it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Doppelganger {
    /// The remembered unit's id (`+8`).
    pub unit_id: u32,
    /// The remembering player's number (`+0xc`).
    pub player: i32,
    /// A complex unit's fields; `None` for a plain `EEDoppelganger` (kind byte 0).
    pub complex: Option<Complex>,
}

/// The chunk's scalars: the sides, the players each tile records, the version's flag, and the
/// words after the mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub side_a: u32,
    pub side_b: u32,
    pub tile_players: u32,
    /// Whether complex doppelgangers carry `+0x6c` (format 0.0xe6 on).
    pub complex_flag: bool,
    pub mesh_seed: u32,
    pub default_terrain: u32,
    pub word_181730: u32,
    pub cliff_set: u32,
}

impl Header {
    /// The header of a parsed chunk.
    pub fn of(map: &Map<'_>) -> Header {
        let header = Header {
            side_a: map.side_a,
            side_b: map.side_b,
            tile_players: map.tile_players,
            complex_flag: map.complex_flag,
            mesh_seed: map.mesh_seed,
            default_terrain: map.default_terrain,
            word_181730: map.word_181730,
            cliff_set: map.cliff_set,
        };
        assert!(header.tile_players <= map::TILE_PLAYERS_MAX, "checked by parse");
        assert!(header.side_a >= 2 && header.side_b >= 2, "checked by parse");
        header
    }

    /// The bytes of a tile's visibility block: two players a word, rounded up
    /// (`RTSTile::Save` writes `((K >> 1) + (K & 1)) * 4`).
    pub fn visibility_bytes(&self) -> u32 {
        assert!(self.tile_players <= map::TILE_PLAYERS_MAX, "a bounded block");
        let bytes = self.tile_players.div_ceil(2) * 4;
        assert_eq!(bytes % 4, 0, "whole words");
        bytes
    }
}

/// What the chunk is written from, asked cell by cell in the file's order (the diamond's rows,
/// [`map::for_each_tile`]).
pub trait Source {
    /// Tile `(x, y)`'s elevation; its visibility block goes into `visibility`, which holds
    /// [`Header::visibility_bytes`].
    fn tile(&mut self, x: u32, y: u32, visibility: &mut [u8]) -> f32;
    /// How many doppelgangers tile `(x, y)` holds.
    fn doppelganger_count(&mut self, x: u32, y: u32) -> u32;
    /// Tile `(x, y)`'s `which`-th doppelganger, `which` below its count.
    fn doppelganger(&mut self, x: u32, y: u32, which: u32) -> Doppelganger;
    /// Tile `(x, y)`'s terrain and texture variant.
    fn terrain(&mut self, x: u32, y: u32) -> (u8, u8);
    /// Vertex `(x, y)`'s height and shade.
    fn vertex(&mut self, x: u32, y: u32) -> (f32, u8);
}

/// Every doppelganger of a parsed chunk with all its fields, tile by tile in file order, with
/// its tile. Returns how many.
pub fn doppelgangers(map: &Map<'_>, found: &mut dyn FnMut(u32, u32, Doppelganger)) -> u32 {
    let mut cursor = Cursor { bytes: map.tiles, offset: 0 };
    let visibility = Header::of(map).visibility_bytes();
    let mut seen = 0u32;
    map::walk_cells(map.side_a, map.side_b, false, &mut |x, y| {
        cursor.take(4 + visibility).expect("parse framed the tiles");
        let count = cursor.u32().expect("parse framed the tiles");
        assert!(count <= TILE_OBJECTS_MAX, "checked by parse");
        for _ in 0..count {
            let record = doppelganger(&mut cursor, map.complex_flag);
            found(x, y, record.expect("parse framed the tiles"));
            seen += 1;
        }
    });
    assert!(cursor.at_end(), "every tile record was read");
    assert_eq!(seen, map.doppelganger_count, "the count parse made");
    seen
}

/// What [`tiles`] calls for each tile: its place, elevation and visibility block.
pub type TileVisitor<'f> = dyn FnMut(u32, u32, f32, &[u8]) + 'f;

/// Every tile's elevation and visibility block, in file order.
pub fn tiles(map: &Map<'_>, found: &mut TileVisitor<'_>) -> u32 {
    let mut cursor = Cursor { bytes: map.tiles, offset: 0 };
    let visibility = Header::of(map).visibility_bytes();
    let count = map::walk_cells(map.side_a, map.side_b, false, &mut |x, y| {
        let elevation = cursor.f32().expect("parse framed the tiles");
        let block = cursor.take(visibility).expect("parse framed the tiles");
        found(x, y, elevation, block);
        let objects = cursor.u32().expect("parse framed the tiles");
        for _ in 0..objects {
            doppelganger(&mut cursor, map.complex_flag).expect("parse framed the tiles");
        }
    });
    assert!(cursor.at_end(), "every tile record was read");
    assert!(count >= map.side_a * map.side_b, "the diamond covers the rectangle");
    count
}

fn doppelganger(cursor: &mut Cursor<'_>, complex_flag: bool) -> Result<Doppelganger, Error> {
    let before = cursor.offset;
    let complex = cursor.u8()? != 0;
    let unit_id = cursor.u32()?;
    let player = cursor.i32()?;
    let complex = if complex {
        let mut transformation = [0.0f32; 16];
        for value in &mut transformation {
            *value = cursor.f32()?;
        }
        Some(Complex {
            transformation,
            word_50: cursor.i32()?,
            word_5c: cursor.i32()?,
            word_68: cursor.u32()?,
            word_54: cursor.u32()?,
            float_58: cursor.f32()?,
            word_60: cursor.i32()?,
            word_64: cursor.i32()?,
            byte_6c: if complex_flag { cursor.u8()? } else { 0 },
        })
    } else {
        None
    };
    let body = if complex.is_some() { COMPLEX_DOPPELGANGER_BYTES } else { DOPPELGANGER_BYTES };
    let flag = u32::from(complex.is_some() && complex_flag);
    assert_eq!(cursor.offset - before, 1 + body + flag, "the record's bytes");
    assert!(complex_flag || complex.is_none_or(|c| c.byte_6c == 0), "+0x6c only from 0.0xe6");
    Ok(Doppelganger { unit_id, player, complex })
}

/// The bytes [`write`] writes for a map of `header` whose tiles hold `doppelgangers`, of which
/// `complex` are complex.
pub fn bytes(header: &Header, doppelgangers: u32, complex: u32) -> Result<u32, Error> {
    if complex > doppelgangers {
        return Err(Error::Malformed);
    }
    let (tiles, vertices) = map::cell_counts(header.side_a, header.side_b)?;
    let tile = 4 + header.visibility_bytes() + 4;
    let plain = 1 + DOPPELGANGER_BYTES;
    let extra = COMPLEX_DOPPELGANGER_BYTES - DOPPELGANGER_BYTES + u32::from(header.complex_flag);
    let total = u64::from(12u32 + 8 + 16)
        + u64::from(tiles) * u64::from(tile + 2)
        + u64::from(vertices) * 5
        + u64::from(doppelgangers) * u64::from(plain)
        + u64::from(complex) * u64::from(extra);
    let total = u32::try_from(total).map_err(|_| Error::TooLarge)?;
    assert!(total > tiles * tile, "more than the tiles");
    Ok(total)
}

/// Writes the chunk of `header` from `source` into `output`. Returns the bytes written.
pub fn write(header: &Header, source: &mut dyn Source, output: &mut [u8]) -> Result<u32, Error> {
    map::cell_counts(header.side_a, header.side_b)?;
    if header.tile_players > map::TILE_PLAYERS_MAX {
        return Err(Error::Malformed);
    }
    let mut writer = Writer::new(output);
    sides(&mut writer, header)?;
    writer.u32(header.tile_players)?;
    let mut visibility = [0u8; VISIBILITY_BYTES_MAX as usize];
    let block = &mut visibility[..index(header.visibility_bytes())];
    let mut failure = Ok(());
    map::walk_cells(header.side_a, header.side_b, false, &mut |x, y| {
        if failure.is_ok() {
            failure = tile(&mut writer, header, source, block, (x, y));
        }
    });
    failure?;
    sides(&mut writer, header)?;
    map::walk_cells(header.side_a, header.side_b, false, &mut |x, y| {
        let (terrain, variant) = source.terrain(x, y);
        if failure.is_ok() {
            failure = writer.u8(terrain).and_then(|()| writer.u8(variant));
        }
    });
    failure?;
    map::walk_cells(header.side_a, header.side_b, true, &mut |x, y| {
        let (height, shade) = source.vertex(x, y);
        if failure.is_ok() {
            failure = writer.f32(height).and_then(|()| writer.u8(shade));
        }
    });
    failure?;
    writer.u32(header.mesh_seed)?;
    writer.u32(header.default_terrain)?;
    writer.u32(header.word_181730)?;
    writer.u32(header.cliff_set)?;
    assert!(writer.at >= 36, "the scalars at least");
    Ok(writer.at)
}

fn sides(writer: &mut Writer<'_>, header: &Header) -> Result<(), Error> {
    let side_a = i32::try_from(header.side_a).map_err(|_| Error::Malformed)?;
    let side_b = i32::try_from(header.side_b).map_err(|_| Error::Malformed)?;
    writer.i32(side_a)?;
    writer.i32(side_b)?;
    assert!(side_a >= 2 && side_b >= 2, "checked by cell_counts");
    Ok(())
}

/// One tile: `RTSTile::Save` (the elevation, the visibility block), then `EETile::Save` (the
/// count and each object: its kind byte and its `Save`).
fn tile(
    writer: &mut Writer<'_>,
    header: &Header,
    source: &mut dyn Source,
    block: &mut [u8],
    (x, y): (u32, u32),
) -> Result<(), Error> {
    let before = writer.at;
    block.fill(0);
    let elevation = source.tile(x, y, block);
    writer.f32(elevation)?;
    writer.put(block)?;
    let count = source.doppelganger_count(x, y);
    if count > TILE_OBJECTS_MAX {
        return Err(Error::Malformed);
    }
    writer.u32(count)?;
    for which in 0..count {
        let record = source.doppelganger(x, y, which);
        writer.u8(u8::from(record.complex.is_some()))?;
        writer.u32(record.unit_id)?;
        writer.i32(record.player)?;
        let Some(complex) = record.complex else { continue };
        for value in complex.transformation {
            writer.f32(value)?;
        }
        writer.i32(complex.word_50)?;
        writer.i32(complex.word_5c)?;
        writer.u32(complex.word_68)?;
        writer.u32(complex.word_54)?;
        writer.f32(complex.float_58)?;
        writer.i32(complex.word_60)?;
        writer.i32(complex.word_64)?;
        if header.complex_flag {
            writer.u8(complex.byte_6c)?;
        }
    }
    assert!(writer.at >= before + 8 + header.visibility_bytes(), "a tile's least");
    assert!(count <= TILE_OBJECTS_MAX, "a bounded tile");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A source that holds one doppelganger of each kind on the first tile and numbers the
    /// rest by position, so every field is distinct.
    struct Numbered {
        visibility: u8,
    }

    impl Source for Numbered {
        fn tile(&mut self, x: u32, y: u32, visibility: &mut [u8]) -> f32 {
            visibility.fill(self.visibility);
            (x * 1000 + y) as f32
        }
        fn doppelganger_count(&mut self, x: u32, y: u32) -> u32 {
            if (x, y) == (2, 0) { 2 } else { 0 }
        }
        fn doppelganger(&mut self, _: u32, _: u32, which: u32) -> Doppelganger {
            let complex = (which == 1).then_some(Complex {
                transformation: [0.5; 16],
                word_50: -1,
                word_5c: 2,
                word_68: 3,
                word_54: 4,
                float_58: 5.0,
                word_60: 6,
                word_64: 7,
                byte_6c: 8,
            });
            Doppelganger { unit_id: 0x0100_0000 + which, player: 1, complex }
        }
        fn terrain(&mut self, x: u32, y: u32) -> (u8, u8) {
            ((x % 7) as u8, (y % 3) as u8)
        }
        fn vertex(&mut self, x: u32, y: u32) -> (f32, u8) {
            ((x + y) as f32, (x % 5) as u8)
        }
    }

    /// A map written from a source parses back to the same scalars, tiles, doppelgangers,
    /// terrain and vertices, in exactly the bytes `bytes` measures.
    #[test]
    fn a_written_map_reads_back() {
        let header = Header {
            side_a: 4,
            side_b: 3,
            tile_players: 5,
            complex_flag: true,
            mesh_seed: 9,
            default_terrain: 2,
            word_181730: 77,
            cliff_set: 1,
        };
        let mut output = [0u8; 4096];
        let length = write(&header, &mut Numbered { visibility: 0xab }, &mut output).unwrap();
        assert_eq!(length, bytes(&header, 2, 1).unwrap());
        let parsed = Map::parse(&output[..index(length)]).unwrap();
        assert_eq!(Header::of(&parsed), header);
        let mut found = [None, None];
        let count = doppelgangers(&parsed, &mut |x, y, record| {
            assert_eq!((x, y), (2, 0), "the first row starts at column B - 1");
            found[index(record.unit_id & 1)] = Some(record);
        });
        assert_eq!(count, 2);
        assert_eq!(found[0].unwrap().complex, None);
        assert_eq!(found[1].unwrap().complex.unwrap().byte_6c, 8);
        tiles(&parsed, &mut |x, y, elevation, block| {
            assert_eq!(elevation, (x * 1000 + y) as f32);
            assert!(block.iter().all(|&b| b == 0xab) && block.len() == 12);
        });
        parsed.vertices(&mut |v| assert_eq!(v.height, (v.x + v.y) as f32));
    }
}

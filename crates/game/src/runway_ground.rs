//! The ground under an airport's runway (`notes/world.md` 5.2).
//!
//! When an Airport (object 66) is created in play, by `EEUnitClass::CreateUnit` (0061eb9d) or
//! its tile form (0061ed60), a foundation included, `PlaceAirportPieces_0061f0de` runs after
//! the airport is queued for the world: it levels a strip four footprints long along the
//! runway, then creates the three runway pieces (object 240) beyond the airport, chained to it
//! as containers. The strip is set by one of four functions, one per layout (`+0x26c`):
//! `LevelAirportStripPositiveY_0061f3b6`, `_NegativeY_0061f4a4`, `_PositiveX_0061f2c1` and
//! `_NegativeX_0061f59a`. Each takes the height of the anchor tile's lowest corner
//! (`RTSTile+0x10`, the tile at the airport's `+0x1c`, `+0x20`), sets every vertex of its
//! rectangle to it through `GETerrainMesh::SetZ`, wet or dry, and writes the same height into
//! the lowest-corner field of the tiles inside. Nothing reclassifies a tile, recomputes a
//! shoreline or tells the units standing there.
//!
//! With `n` the airport's footprint (`+0x58c`) and `(x, y)` its anchor, the vertex rectangles
//! are, inclusive: +y `x..x+n` by `y..y+4n`; −y `x..x+n` by `y−3n..y+1`; +x `x..x+4n` by
//! `y..y+n`; −x `x−3n..x+1` by `y..y+n`. The negative directions end one vertex past the
//! anchor rather than `n` past it, as the original's loops do.
//!
//! A scenario's airports are placed by the scenario loader, which flattens their ground but
//! never calls `0061f0de` (its runway pieces are units of the file), so only airports created
//! in play level a strip. The runway pieces themselves are not units in the port **[gap]**; their
//! three ids are taken after the airport's (`crate::reserved_ids`).

use crate::behavior::airports::{layout, runway_layout};
use crate::world::World;

/// The Airport (`dbobjects` 0x42), the only class whose creation calls `0061f0de`.
pub const AIRPORT: u16 = 0x42;

/// The inclusive vertex rectangle the strip for `layout` covers from anchor `(x, y)` with a
/// footprint `size` tiles square, as low and high corners.
pub(crate) fn strip(direction: u8, (x, y): (u32, u32), size: u32) -> ((i32, i32), (i32, i32)) {
    assert!((1..=16).contains(&size), "a bounded footprint");
    assert!(x < 512 && y < 512, "a tile of a map");
    let n = i32::try_from(size).expect("small");
    let (x, y) = (i32::try_from(x).expect("small"), i32::try_from(y).expect("small"));
    let rectangle = match direction {
        layout::NORTH => ((x, y), (x + n, y + 4 * n)),
        layout::SOUTH => ((x, y - 3 * n), (x + n, y + 1)),
        layout::EAST => ((x, y), (x + 4 * n, y + n)),
        _ => ((x - 3 * n, y), (x + 1, y + n)),
    };
    assert!(direction <= layout::WEST, "one of four layouts");
    assert!(rectangle.0.0 <= rectangle.1.0 && rectangle.0.1 <= rectangle.1.1, "a rectangle");
    rectangle
}

impl World<'_> {
    /// Levels the strip along the runway of an airport of `class` just created in play with
    /// its centre at `center` (`PlaceAirportPieces_0061f0de`'s ground work). Returns the
    /// airport's layout; nothing for any other class or an anchor off the map.
    pub(crate) fn level_runway(&mut self, class: u16, center: (f32, f32)) -> Option<u8> {
        if class != AIRPORT {
            return None;
        }
        let kind = self.rules.classes[usize::from(class)];
        assert!(kind.present, "a class the caller checked");
        let size = kind.tile_size.clamp(1, 16);
        let anchor = crate::units::footprint_corner(center, size);
        self.map.tile(anchor.0, anchor.1)?;
        // The layout `+0x26c` the airport took as it was built (`FacingTowardMapCentre`).
        let direction = runway_layout(self.map.side(), anchor);
        self.hold_tilts(class, center);
        let level = self.map.lowest(anchor.0, anchor.1);
        let (low, high) = strip(direction, anchor, size);
        self.keep_farm_grounds(low, high);
        let written = self.map.set_heights(low, high, level);
        self.settle_farm_grounds();
        // The rectangle's tiles, less its last row and column, take the level in their lowest
        // corner (`+0x10`); the tiles beside it keep theirs.
        let mut tiles = 0u32;
        for y in low.1.max(0)..high.1 {
            for x in low.0.max(0)..high.0 {
                let (x, y) = (x.unsigned_abs(), y.unsigned_abs());
                tiles += u32::from(self.map.set_lowest(x, y, level));
            }
        }
        assert!(tiles <= 4 * size * size, "the strip's tiles at most");
        assert!(level.is_finite(), "a height");
        assert!(written <= (4 * size + 1) * (size + 1), "the strip's vertices at most");
        Some(direction)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;

    /// The four rectangles from anchor (20, 20) with a 3-tile footprint, read off the four
    /// functions' loops: four footprints along +y and +x, and to one vertex past the anchor
    /// along −y and −x.
    #[test]
    fn the_strips_run_as_the_four_functions_loop() {
        assert_eq!(strip(layout::NORTH, (20, 20), 3), ((20, 20), (23, 32)));
        assert_eq!(strip(layout::SOUTH, (20, 20), 3), ((20, 11), (23, 21)));
        assert_eq!(strip(layout::EAST, (20, 20), 3), ((20, 20), (32, 23)));
        assert_eq!(strip(layout::WEST, (20, 20), 3), ((11, 20), (21, 23)));
    }

    /// Gives the fixture an Airport class, two tiles square, a building, on ground rising
    /// with x + y.
    fn with_airport(fixture: &mut Fixture) {
        fixture.shape(|x, y| (x + y) as f32 * 0.125);
        while fixture.classes.len() <= usize::from(AIRPORT) {
            fixture.classes.push(crate::classes::Class::default());
        }
        let airport = &mut fixture.classes[usize::from(AIRPORT)];
        *airport = crate::classes::Class { present: true, hit_points: 100, ..Default::default() };
        airport.tile_size = 2;
        airport.unit_class = 2;
    }

    /// An Airport made in play centred at (9, 13) on a 24-tile map: its anchor is tile (8, 12),
    /// whose runway runs +x toward the centre, so vertices x 8..16 by y 12..14 all take the
    /// anchor tile's lowest corner after the airport's own flattening (2.5), and the vertex
    /// past the strip keeps its height. The same class placed from a scenario (with an id)
    /// levels nothing.
    #[test]
    fn an_airport_made_in_play_levels_its_runway() {
        let mut fixture = Fixture::sized(12);
        with_airport(&mut fixture);
        let mut world = fixture.world(3);
        assert_eq!(runway_layout(24, (8, 12)), layout::EAST);
        assert_eq!(strip(layout::EAST, (8, 12), 2), ((8, 12), (16, 14)));
        let airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
        let yaw = world.unit(airport).unwrap().yaw;
        assert_eq!(yaw, -core::f32::consts::FRAC_PI_2, "turned along its runway");
        assert_eq!(world.map().lowest(8, 12), 2.5, "levelled by the airport's own footprint");
        for y in 12..=14 {
            for x in 8..=16 {
                assert_eq!(world.map().vertex_height(x, y), Some(2.5), "({x}, {y})");
            }
        }
        assert_eq!(world.map().vertex_height(17, 12), Some(29.0 * 0.125), "past the strip");
        // The strip's tiles less its last row and column take the level as their lowest
        // corner; tile (16, 12), in the last column, keeps its own (3.5) though its corners
        // now read 2.5.
        assert_eq!(world.map().lowest(15, 13), 2.5, "a tile of the strip");
        assert_eq!(world.map().lowest(16, 12), 3.5, "the last column keeps its value");
        assert_eq!(world.map().corner_lowest(16, 12), 2.5, "its corners read the strip");
        let mut fixture = Fixture::sized(12);
        with_airport(&mut fixture);
        let mut world = fixture.world(3);
        world.spawn_with_id(1, AIRPORT, (9.0, 13.0), None, 1 << 24 | 5).unwrap();
        assert_eq!(world.map().vertex_height(16, 12), Some(28.0 * 0.125), "no strip");
        assert_eq!(world.map().vertex_height(10, 14), Some(3.0), "nor the footprint levelled");
    }

    /// An Airport made in play is followed by its three runway pieces (`PlaceAirportPieces`
    /// 0061f0de), units the port does not make, so the next unit its owner makes carries an id
    /// four past the airport's (`crate::reserved_ids`); one placed from a scenario takes none.
    #[test]
    fn an_airport_made_in_play_spends_ids_on_its_pieces() {
        let mut fixture = Fixture::sized(12);
        with_airport(&mut fixture);
        let mut world = fixture.world(3);
        let airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
        let next = world.spawn(1, 1, 12.5, 16.5, None);
        assert_eq!(next, Ok(airport + 4), "three pieces between them");
        let mut fixture = Fixture::sized(12);
        with_airport(&mut fixture);
        let mut world = fixture.world(3);
        world.spawn_with_id(1, AIRPORT, (9.0, 13.0), None, 1 << 24 | 5).unwrap();
        assert_eq!(world.spawn(1, 1, 12.5, 16.5, None), Ok(1 << 24 | 6), "a file's has its own");
    }
}

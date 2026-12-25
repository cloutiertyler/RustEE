//! The free-spot search (`FUN_0062e201`, `notes/movement.md` 5.6): where a unit taken off the
//! map comes back down, ring by ring around a tile. A transport sets its passengers down with it
//! (`FUN_005eeae8`), and Teleport and Time Warp put their units back with it
//! (`PlaceCasterNearPoint_004ac2d8`, `TimeWarpPutBack_004acc75`).
//!
//! Each ring is the ring of tiles round the square of side `size − 2 + 2·ring` about the centre
//! (`EEGetRingTiles` 00635b6e): its side tiles, then its corners (a corner whose two neighbours
//! in the ring both hold a wall left out unless the search is unchecked), reordered to go round
//! when there are eight (the centre itself first) or twelve, and less the tiles off the map or on
//! its four edge lines (`FUN_00635aed`). Ring 0 is the centre alone; the search starts there only
//! when it measures room on each tile from the tile itself (`own_tile`), else at ring 1.
//!
//! A tile is a candidate when the class passes its terrain, it is off the edge lines, and its
//! area is the centre's, or touches it for a class on water or a search that allows it
//! (`related`); a search reaching past one ring that is not unchecked also refuses a tile from
//! which a wall stands in the way to the centre (`IsLineOfFireClearToLocation_00637d65`, walls
//! only). The first candidate with room for the unit at one of its offset table's points
//! (`FUN_0062bfca`, `crate::behavior::approach`) is the spot, and that point is where the unit
//! stands.
//!
//! The transformation's yaw is π (`crate::exit_spot::PLAIN_YAW`), or the angle to a point for
//! the sorted-list variant (`FUN_0062c443`); the callers that commit the whole transformation
//! turn the unit to it (`UnloadOccupant_005eed30`, `PlaceCasterNearPoint_004ac2d8`), and Time
//! Warp puts back the yaw it took (`TimeWarpPutBack_004acc75`). Not kept: the tilt the class's
//! flags `+0x5f3` and `+0x5f4` derive, which the port takes from the ground.

use crate::behavior::places::{RING_TILES_MAX, Ring};
use crate::units::Unit;
use crate::world::World;

/// The id of the stand-in a search measures room for when the original passes no unit
/// (`UpdateProduction_00624df8` passes only the class, `FUN_0062bfca`'s `param_1` null): an id
/// no unit has (ids hold the owner, below 17, in their top byte), so the stand-in is never an
/// object on the tile itself, claims nothing (no group), and every object's pass test sees no
/// mover (`World::lets_pass`).
pub(crate) const NO_MOVER: u32 = u32::MAX;

/// The rings a search walks at most (a port-only bound: the callers' reaches are a few tiles).
pub(crate) const RINGS_MAX: u32 = 64;
/// The widest footprint a search is centred on.
const SIZE_MAX: i32 = 16;
/// The longest line the wall test walks, along its major axis: past a ring tile's distance
/// from the centre.
const LINE_LENGTH_MAX: u32 = 256;
/// The order the twelve tiles of a two-tile footprint's first ring are taken in.
const TWELVE: [usize; 12] = [4, 6, 10, 1, 3, 11, 7, 5, 9, 2, 0, 8];
/// The order the eight tiles of a one-tile footprint's first ring are taken in; 8 is the centre,
/// appended to them first.
const EIGHT: [usize; 9] = [8, 2, 6, 1, 7, 3, 5, 0, 4];

const _: () = assert!(LINE_LENGTH_MAX >= RINGS_MAX + SIZE_MAX as u32, "a ring tile's line");
const _: () = assert!(RING_TILES_MAX >= 4 * (SIZE_MAX as usize - 2 + 2 * RINGS_MAX as usize) + 4);

/// One search's arguments (`FUN_0062e201`'s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Search {
    /// The tile the rings go round (`param_4`, `param_5`).
    pub(crate) center: (i32, i32),
    /// The side of the footprint the rings go round (`param_6`).
    pub(crate) size: i32,
    /// The last ring (`param_7`).
    pub(crate) rings: u32,
    /// Neither the walls' corners nor the walls' line are tested (`param_8`).
    pub(crate) unchecked: bool,
    /// Ring 0 is searched, and room is measured on each tile from the tile itself (`param_9`).
    pub(crate) own_tile: bool,
    /// An area touching the centre's will do (`param_11`).
    pub(crate) related: bool,
}

/// The tiles of one ring, in the order the search takes them.
pub(crate) struct RingTiles {
    tiles: [(i32, i32); RING_TILES_MAX + 1],
    count: usize,
}

impl RingTiles {
    pub(crate) fn new() -> RingTiles {
        let ring = RingTiles { tiles: [(0, 0); RING_TILES_MAX + 1], count: 0 };
        assert!(ring.tiles().is_empty());
        assert_eq!(ring.tiles.len(), RING_TILES_MAX + 1);
        ring
    }

    pub(crate) fn tiles(&self) -> &[(i32, i32)] {
        assert!(self.count <= self.tiles.len());
        &self.tiles[..self.count]
    }

    fn push(&mut self, tile: (i32, i32)) {
        assert!(self.count < self.tiles.len(), "a ring fits");
        self.tiles[self.count] = tile;
        self.count += 1;
    }
}

impl World<'_> {
    /// Ring `ring` round the `size`-square footprint about `center` (`EEGetRingTiles` 00635b6e,
    /// then `FUN_00635aed`), into `out`. With `walls`, a corner between two walls is left out.
    pub(crate) fn ring_tiles(
        &self,
        center: (i32, i32),
        size: i32,
        ring: u32,
        walls: bool,
        out: &mut RingTiles,
    ) {
        assert!((1..=SIZE_MAX).contains(&size), "a footprint");
        assert!(ring <= RINGS_MAX, "a bounded ring");
        out.count = 0;
        if ring == 0 {
            out.push(center);
        } else {
            let reach = i32::try_from(ring).expect("bounded");
            let corner = (center.0 - reach + 1, center.1 - reach + 1);
            let mut found = Ring::new();
            self.ring(corner, size - 2 + 2 * reach, walls, &mut found);
            let tiles = found.tiles();
            match tiles.len() {
                12 => TWELVE.iter().for_each(|&at| out.push(tiles[at])),
                8 => {
                    EIGHT.iter().for_each(|&at| out.push(if at == 8 { center } else { tiles[at] }))
                }
                _ => tiles.iter().for_each(|&tile| out.push(tile)),
            }
        }
        // `FUN_00635aed`: off the map, or on its edge lines (`RTSMap::IsTileOnDiagonalEdge`).
        let mut kept = 0;
        for at in 0..out.count {
            let tile = out.tiles[at];
            if self.map_tile(tile).is_some() && !self.map.edge_line(tile.0 as u32, tile.1 as u32) {
                out.tiles[kept] = tile;
                kept += 1;
            }
        }
        out.count = kept;
        assert!(out.tiles().iter().all(|t| t.0 >= 0 && t.1 >= 0), "on the map");
    }

    /// Whether a wall stands in the way from tile `from` to tile `to`
    /// (`IsLineOfFireClearToLocation_00637d65`, true when blocked): the tiles between them
    /// (`RasterizeTileLine` without the ends, thin) from `from`, each blocking when it holds a
    /// wall that lets nobody through and its lowest corner plus 1.0 is above `from`'s lowest
    /// corner; a diagonal step blocks only when both tiles beside it block, and so does the last
    /// step onto `to`, which is never tested itself. Nothing blocks when either end is off the
    /// map. The ends lie within [`LINE_LENGTH_MAX`] of each other.
    pub(crate) fn wall_between(&self, from: (i32, i32), to: (i32, i32)) -> bool {
        let length = (to.0 - from.0).unsigned_abs().max((to.1 - from.1).unsigned_abs());
        assert!(length <= LINE_LENGTH_MAX, "a line within the search's reach");
        let blocked = self.walls_between(from, to).blocked;
        assert!(!blocked || self.map_tile(from).is_some(), "only a line on the map is blocked");
        blocked
    }

    /// The free-spot search (`FUN_0062e201`) for `unit`: the point it may stand on, or `None`
    /// when no ring has room.
    pub(crate) fn free_spot(&self, unit: &Unit, search: Search) -> Option<(f32, f32)> {
        self.free_spot_toward(unit, search, None)
    }

    /// Ring `ring` round the `size`-square footprint about `center`, sorted nearest `toward`
    /// first (`EEGetSortedRingTiles` 0062c443, the search's `param_10` variant): ring 0 is the
    /// centre; any other is the side tiles then the corners, unordered and unfiltered, then
    /// the library's whole sort (006394e7, whose partitioning loop is 0063a8c9) by each tile's
    /// integer squared distance from the point (`LessByTileDistance_006290d7`), so tied tiles
    /// keep their order in a ring of up to sixteen and not in a longer one.
    pub(crate) fn sorted_ring_tiles(
        &self,
        (center, size): ((i32, i32), i32),
        ring: u32,
        walls: bool,
        toward: (i32, i32),
        out: &mut RingTiles,
    ) {
        assert!((1..=SIZE_MAX).contains(&size), "a footprint");
        assert!(ring <= RINGS_MAX, "a bounded ring");
        out.count = 0;
        if ring == 0 {
            out.push(center);
            return;
        }
        let reach = i32::try_from(ring).expect("bounded");
        let corner = (center.0 - reach + 1, center.1 - reach + 1);
        let mut found = Ring::new();
        self.ring(corner, size - 2 + 2 * reach, walls, &mut found);
        found.tiles().iter().for_each(|&tile| out.push(tile));
        let distance = |t: &(i32, i32)| {
            let (dx, dy) = (i64::from(t.0 - toward.0), i64::from(t.1 - toward.1));
            dx * dx + dy * dy
        };
        let count = out.count;
        crate::stl_sort::sort(&mut out.tiles[..count], &|a, b| distance(a) < distance(b));
        assert_eq!(out.count, found.tiles().len(), "every ring tile, sorted");
    }

    /// [`World::free_spot`], its rings sorted nearest `toward` when given (`FUN_0062e201` with
    /// `param_10`, which `UpdateProduction_00624df8` sets for a building with a rally goal).
    pub(crate) fn free_spot_toward(
        &self,
        unit: &Unit,
        search: Search,
        toward: Option<(i32, i32)>,
    ) -> Option<(f32, f32)> {
        assert!(search.rings <= RINGS_MAX, "the caller bounds the reach");
        assert!((1..=SIZE_MAX).contains(&search.size), "a footprint");
        let class = self.class_of(unit);
        let center_area = match (u32::try_from(search.center.0), u32::try_from(search.center.1)) {
            (Ok(x), Ok(y)) => self.area_at((x, y)),
            _ => 0,
        };
        let touches = crate::collision::on_water(class.unit_class) || search.related;
        let lines = !search.unchecked && search.rings > 1;
        let mut tiles = RingTiles::new();
        for ring in u32::from(!search.own_tile)..=search.rings {
            let walls = !search.unchecked;
            match toward {
                Some(point) => {
                    let footprint = (search.center, search.size);
                    self.sorted_ring_tiles(footprint, ring, walls, point, &mut tiles);
                }
                None => self.ring_tiles(search.center, search.size, ring, walls, &mut tiles),
            }
            for &tile in tiles.tiles() {
                let Some(found) = self.map_tile(tile) else { continue };
                let area = found.area;
                #[allow(clippy::cast_sign_loss, reason = "a tile of the map")]
                let candidate = class.passes[usize::from(found.class)]
                    && !self.map.edge_line(tile.0 as u32, tile.1 as u32)
                    && center_area != 0
                    && area != 0
                    && (area == center_area
                        || (touches && self.continents.adjacent(center_area, area)));
                if !candidate || (lines && self.wall_between(tile, search.center)) {
                    continue;
                }
                let reference = if search.own_tile { tile } else { search.center };
                let room = self.room_on(unit, (reference, search.size), tile, search.own_tile);
                if let Some(point) = room {
                    assert!(point.0 >= 0.0 && point.1 >= 0.0, "on the map");
                    return Some(point);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;

    /// A fixture on a 24-tile map whose fighters have a radius of a half, and class 5 a wall
    /// (unit set 9) that blocks.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(12);
        fixture.classes[1].inner_collision_sphere = 0.5;
        // A path obstacle, so others measure their room from it (`FUN_0062bfca`).
        fixture.classes[1].path_obstacle = true;
        let mut wall = fixture.classes[1];
        wall.blocks = true;
        wall.maximum_velocity = 0.0;
        fixture.classes.push(wall);
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[9][0] |= 1 << 5;
        fixture.sets = sets;
        fixture
    }

    /// `EEGetRingTiles` (00635b6e): ring 0 is the centre; a one-tile footprint's first ring is
    /// the centre and then its eight neighbours going round from the one below; a two-tile
    /// footprint's twelve go round the same way; any other ring keeps the side tiles then the
    /// corners. Tiles off the map are dropped.
    #[test]
    fn rings_go_round_as_the_original_lists_them() {
        let mut fixture = fixture();
        let world = fixture.world(2);
        let mut out = RingTiles::new();
        let (x, y) = (12, 12);
        world.ring_tiles((x, y), 1, 0, true, &mut out);
        assert_eq!(out.tiles(), [(x, y)]);
        world.ring_tiles((x, y), 1, 1, true, &mut out);
        let eight = [
            (x, y),
            (x, y - 1),
            (x + 1, y - 1),
            (x + 1, y),
            (x + 1, y + 1),
            (x, y + 1),
            (x - 1, y + 1),
            (x - 1, y),
            (x - 1, y - 1),
        ];
        assert_eq!(out.tiles(), eight);
        world.ring_tiles((x, y), 2, 1, true, &mut out);
        let twelve = [
            (x, y - 1),
            (x + 1, y - 1),
            (x + 2, y - 1),
            (x + 2, y),
            (x + 2, y + 1),
            (x + 2, y + 2),
            (x + 1, y + 2),
            (x, y + 2),
            (x - 1, y + 2),
            (x - 1, y + 1),
            (x - 1, y),
            (x - 1, y - 1),
        ];
        assert_eq!(out.tiles(), twelve);
        world.ring_tiles((x, y), 1, 2, true, &mut out);
        assert_eq!(out.tiles().len(), 16, "sides then corners");
        assert_eq!(out.tiles()[..2], [(x - 2, y - 1), (x + 2, y - 1)], "the rows' ends first");
        assert_eq!(
            out.tiles()[12..],
            [(x - 2, y - 2), (x - 2, y + 2), (x + 2, y - 2), (x + 2, y + 2)]
        );
        world.ring_tiles((0, 0), 1, 1, true, &mut out);
        assert!(out.tiles().iter().all(|t| world.map_tile(*t).is_some()), "only map tiles");
        assert!(out.tiles().len() < 9, "the corner of the grid is off the map");
    }

    /// `EEGetSortedRingTiles` (0062c443) sorts with 006394e7, which partitions a range longer
    /// than sixteen first (0063a8c9, 0063b521): the twenty tiles round a four-tile footprint at
    /// (10, 10), nearest (12, 12) first, in the order worked out from the machine code's steps
    /// apart from the port. (13, 14) and (12, 9) come before tiles as near that a stable sort
    /// keeps first; the sixteen round a three-tile footprint do keep their order.
    #[test]
    fn a_long_sorted_ring_leaves_ties_as_the_partition_does() {
        let mut fixture = fixture();
        let world = fixture.world(2);
        let mut out = RingTiles::new();
        world.sorted_ring_tiles(((10, 10), 4), 1, false, (12, 12), &mut out);
        let twenty = [
            (14, 12),
            (12, 14),
            (13, 14),
            (14, 11),
            (14, 13),
            (11, 14),
            (14, 14),
            (14, 10),
            (10, 14),
            (9, 12),
            (12, 9),
            (13, 9),
            (11, 9),
            (9, 13),
            (9, 11),
            (10, 9),
            (9, 14),
            (14, 9),
            (9, 10),
            (9, 9),
        ];
        assert_eq!(out.tiles(), twenty);
        world.sorted_ring_tiles(((10, 10), 3), 1, false, (11, 11), &mut out);
        assert_eq!(out.tiles()[..4], [(9, 11), (13, 11), (11, 9), (11, 13)], "ties kept");
    }

    /// `IsLineOfFireClearToLocation_00637d65` on flat ground: a wall on the line blocks; a
    /// diagonal step blocks only when walls stand on both tiles beside it; the far end is never
    /// tested; with no wall nothing blocks.
    #[test]
    fn walls_stand_in_the_way_of_the_centre() {
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        assert!(!world.wall_between((10, 12), (14, 12)), "an open line");
        let wall = world.spawn(1, 5, 12.5, 12.5, None).unwrap();
        assert!(world.wall_between((10, 12), (14, 12)), "a wall on the line");
        assert!(!world.wall_between((10, 12), (12, 12)), "the end itself is not tested");
        assert!(world.wall_between((10, 10), (14, 14)), "on the diagonal");
        world.remove(world.index_of(wall).unwrap());
        world.spawn(1, 5, 12.5, 11.5, None).unwrap();
        assert!(!world.wall_between((10, 10), (14, 14)), "one side of the step is open");
        world.spawn(1, 5, 11.5, 12.5, None).unwrap();
        assert!(world.wall_between((10, 10), (14, 14)), "both sides of the step are walls");
    }

    /// A line from a tile of the grid outside the map's diamond is clear, whatever stands on it
    /// (00637d65 finds no tile record there). The port called it blocked and stopped, in a
    /// two-hour game on small islands.
    #[test]
    fn a_line_from_off_the_diamond_is_clear() {
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        let y = 8;
        let x = (0..24).find(|x| world.map_tile((*x, y)).is_some()).expect("the row's first tile");
        assert!(x >= 1 && world.map_tile((x + 3, y)).is_some(), "the grid's corner beside it");
        world.spawn(1, 5, x as f32 + 1.5, y as f32 + 0.5, None).unwrap();
        assert!(world.wall_between((x, y), (x + 3, y)), "a wall on a line of the map");
        assert!(!world.wall_between((x - 1, y), (x + 3, y)), "the line starts off it");
        assert!(!world.wall_between((x + 3, y), (x - 1, y)), "or ends off it");
    }

    /// `FUN_0062e201` from the tile itself: the first point of the tile's table, `(r/2, r/2)`
    /// in, then, with a path obstacle standing there, the next point along the step `(0, r)`;
    /// a search from ring 1 measures the centre (its first ring's first tile) from the centre
    /// too; no ring, no spot.
    #[test]
    fn the_search_finds_room_in_the_originals_order() {
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        let unit = world.spawn(1, 1, 14.5, 14.5, None).unwrap();
        let mover = *world.unit(unit).unwrap();
        let own = Search {
            center: (12, 12),
            size: 1,
            rings: 2,
            unchecked: false,
            own_tile: true,
            related: false,
        };
        assert_eq!(world.free_spot(&mover, own), Some((12.25, 12.25)));
        world.spawn(1, 1, 12.25, 12.25, None).unwrap();
        assert_eq!(world.free_spot(&mover, own), Some((12.25, 12.75)), "room beside it");
        let ring = Search { own_tile: false, ..own };
        // The first ring of a one-tile footprint starts with the centre itself.
        assert_eq!(world.free_spot(&mover, ring), Some((12.25, 12.75)));
        assert_eq!(world.free_spot(&mover, Search { rings: 0, ..ring }), None, "no ring");
    }
}

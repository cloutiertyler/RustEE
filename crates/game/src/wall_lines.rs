//! Drawing a wall from one tile to another (`EEBuildWall` 00629ddb, `notes/scenario-editor.md` 3.6), as
//! the scenario editor's wall builder does (`EESEAPlaceWall::Execute` 00599f78, finished
//! pieces) and a player's wall command would (foundations, `EEMBuildWall::Execute` 004b420a).
//!
//! 1. The line's tiles (`ListTilesOnLine_0063580c`): the thin line with both ends
//!    (`RasterizeTileLine_0063379d`), then the corner of each step that goes up in both x and
//!    y dropped (`EEDropDiagonalCorners` 0062f9e9), then any tile repeating the one before it
//!    (`EEDropRepeatedTiles` 00637a43).
//! 2. The line joined to the player's wall of the class already standing at its ends
//!    (`FUN_00631d51`): a line of two tiles or more is extended through the pieces beyond each
//!    end, in its own direction (`EEExtendWall` 00635753); a single tile takes the one or two
//!    pieces around it.
//! 3. A shape for each tile (`FUN_00636cdc`), then for each tile in order: where the placement
//!    test lets the player build (`CanPlaceBuilding_00638d2a`, unchecked for the editor
//!    alone: a player's wall stops where the player has not explored), a piece is made and
//!    finished and shaped (`EEShapeWall` 00638628 with `WallPieceAndYaw_0063842b`: a graphic
//!    animation and a yaw); where one of the player's pieces of the class stands, it is
//!    reshaped, and kept when it stands, living, as a wall that is no gate and no junction.
//! 4. Each kept piece with more than two neighbours becomes a junction: animation 11, no turn
//!    (`FUN_0062e73b`).

use crate::world::World;

/// The most tiles a wall line holds: a map's diagonal and its two extensions.
pub const LINE_MAX: usize = 4 * 512 + 8;
/// The unit set of wall pieces (`dbunitset` 9, the classes with `class+0x612`).
const WALL_SET: i32 = 9;
/// How far apart two tiles' lowest heights may lie and the line still be level
/// (`DAT_00825998`).
const LEVEL: f32 = 0.4;
/// The junction's graphic animation (`FUN_0062e73b`, `WallPieceAndYaw`'s default).
const JUNCTION_GRAPHIC: u8 = 11;
/// A gate's unit class (`class+0x4b4` 0x19): its parts are never kept as wall.
const GATE_CLASS: i32 = 25;

const _: () = assert!(LINE_MAX >= 2 * 512 + 2, "a line across the largest map");

/// A list of tiles in order.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub tiles: [(i32, i32); LINE_MAX],
    pub count: u32,
}

impl Line {
    #[allow(clippy::large_stack_arrays, reason = "a line across the largest map, once a wall")]
    pub const EMPTY: Line = Line { tiles: [(0, 0); LINE_MAX], count: 0 };

    pub fn tiles(&self) -> &[(i32, i32)] {
        assert!(crate::map::index(self.count) <= LINE_MAX, "within the list");
        &self.tiles[..crate::map::index(self.count)]
    }

    fn push(&mut self, tile: (i32, i32)) {
        assert!(crate::map::index(self.count) < LINE_MAX, "a line fits");
        self.tiles[crate::map::index(self.count)] = tile;
        self.count += 1;
    }

    /// Takes out the tile at `at`, the ones after moving up.
    fn remove(&mut self, at: usize) {
        let count = crate::map::index(self.count);
        assert!(at < count, "a tile of the list");
        self.tiles.copy_within(at + 1..count, at);
        self.count -= 1;
        assert!(crate::map::index(self.count) == count - 1, "one fewer");
    }
}

/// Why a wall cannot be drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallError {
    /// The line is longer than the map is wide **[port]**.
    OffMap,
    /// The class is not a present wall class, or the player is not in the game.
    Class,
}

/// The tiles of a wall from `start` to `end` (`ListTilesOnLine_0063580c`): one tile when they
/// are the same; else the thin line listing both ends, its up-right corners and its repeats
/// dropped.
pub fn line_tiles(start: (i32, i32), end: (i32, i32), out: &mut Line) {
    out.count = 0;
    if start == end {
        out.push(start);
        return;
    }
    let length = (end.0 - start.0).abs().max((end.1 - start.1).abs()).unsigned_abs();
    assert!(rts_engine::tile_line::tiles_max(length) as usize <= LINE_MAX, "a line on a map");
    let count = rts_engine::tile_line::tile_line(start, end, true, true, &mut out.tiles);
    out.count = count;
    drop_diagonal_corners(out);
    drop_repeated_tiles(out);
    assert!(out.count >= 1, "a tile at least");
}

/// `EEDropDiagonalCorners` (0062f9e9): from the end back, a tile whose neighbours in the list
/// lie one up in both x and y from the one before it to the one after it is dropped, and the
/// walk goes on from the tile after it.
fn drop_diagonal_corners(line: &mut Line) {
    assert!(crate::map::index(line.count) <= line.tiles.len(), "a count within the line");
    let count = crate::map::index(line.count);
    if count < 3 {
        return;
    }
    let mut far = line.tiles[count - 1];
    let mut middle = line.tiles[count - 2];
    for at in (0..count - 2).rev() {
        let near = line.tiles[at];
        if far.0 - near.0 == 1 && far.1 - near.1 == 1 {
            line.remove(at + 1);
        } else {
            far = middle;
        }
        middle = near;
    }
    assert!(line.count >= 2, "the ends stay");
}

/// `EEDropRepeatedTiles` (00637a43): a tile the same as the one before it is dropped.
fn drop_repeated_tiles(line: &mut Line) {
    assert!(crate::map::index(line.count) <= line.tiles.len(), "a count within the line");
    let mut before = (1000, 1000);
    let mut at = 0usize;
    while at < crate::map::index(line.count) {
        let tile = line.tiles[at];
        if tile == before {
            line.remove(at);
        } else {
            before = tile;
            at += 1;
        }
    }
    assert!(line.tiles().windows(2).all(|w| w[0] != w[1]), "no repeats");
}

/// A wall shape's graphic animation and the yaw it turns the piece to, if any
/// (`WallPieceAndYaw_0063842b`, its jump table read from the disassembly): 0 and anything past
/// 12 a junction post (11); 1 and 2 straight (9), turned a quarter or kept; 3 and 4 diagonal
/// (10); 5 to 8 a step (6) and 9 to 12 a diagonal step (3), each a quarter turn apart.
pub fn piece_and_yaw(shape: u8) -> (u8, Option<f32>) {
    use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
    let piece = match shape {
        1 => (9, Some(FRAC_PI_2)),
        2 => (9, None),
        3 => (10, Some(FRAC_PI_4)),
        4 => (10, Some(2.356_194_5)),
        5 => (6, None),
        6 => (6, Some(FRAC_PI_2)),
        7 => (6, Some(PI)),
        8 => (6, Some(4.712_389)),
        9 => (3, Some(3.926_991)),
        10 => (3, Some(5.497_787_4)),
        11 => (3, Some(FRAC_PI_4)),
        12 => (3, Some(2.356_194_5)),
        _ => (JUNCTION_GRAPHIC, None),
    };
    assert!([3, 6, 9, 10, 11].contains(&piece.0), "a wall graphic");
    assert!(piece.1.is_none_or(|yaw| (0.0..7.0).contains(&yaw)), "a turn within a circle");
    piece
}

impl World<'_> {
    /// `FindPlayerUnitOfClassOnTile_006364f6`: the first unit on `tile`'s list (off the map,
    /// none) that is `player`'s, of `class`, and has hit points (or is of a tree class,
    /// `class+0x619`, which no wall class is).
    fn piece_on(&self, (x, y): (i32, i32), player: u8, class: u16) -> Option<u32> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        if x >= self.map().side() || y >= self.map().side() {
            return None;
        }
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on((x, y), &mut listed);
        let found = listed[..on].iter().copied().find(|at| {
            let unit = &self.units[crate::map::index(*at)];
            unit.hit_points >= 1 && unit.owner == player && unit.class == class
        });
        assert!(on <= listed.len(), "a bounded listing");
        assert!(found.is_none_or(|at| at < self.unit_count), "a unit of the table");
        found
    }

    /// `EEExtendWall` (00635753): from `to`, the steps of `to − from` onward while each tile
    /// holds one of `player`'s pieces of `class`, each written to `out` in the order walked.
    fn extend_wall(&self, (from, to): ((i32, i32), (i32, i32)), owner: (u8, u16), out: &mut Line) {
        out.count = 0;
        let step = (to.0 - from.0, to.1 - from.1);
        if step == (0, 0) {
            return;
        }
        let mut tile = to;
        let side = i32::try_from(self.map().side()).expect("a map under 2^31");
        for _ in 0..side {
            tile = (tile.0 + step.0, tile.1 + step.1);
            if self.piece_on(tile, owner.0, owner.1).is_none() {
                break;
            }
            out.push(tile);
        }
        assert!(out.count <= u32::try_from(side).expect("small"), "within the map");
        assert!(out.tiles().iter().all(|t| *t != to), "only tiles beyond the end");
    }
}

impl World<'_> {
    /// `FUN_00631d51`: `line` joined to `owner`'s wall of its class at its ends, into `out`. A
    /// line of two tiles or more takes, before it, the pieces beyond its first tile walked
    /// away from the second (nearest last), and after it the pieces beyond its last tile
    /// walked away from the one before (nearest first). A single tile looks at the eight
    /// around it, corners first (`EEGetCornerTiles` 00631425, then `EEGetSquareRingOfSize`
    /// 00630c3b), for every unit of the owner's of the class (`CollectPlayerUnitsOfClassOnTiles`
    /// 00636582, living or not): with one, the line is the pieces beyond it, it, and the tile;
    /// with two, the second's tile and the pieces beyond it follow; else the tile alone.
    fn join_wall(&self, line: &Line, owner: (u8, u16), out: &mut Line) {
        out.count = 0;
        let tiles = line.tiles();
        assert!(!tiles.is_empty(), "a tile at least");
        let mut beyond = Line::EMPTY;
        if tiles.len() >= 2 {
            self.extend_wall((tiles[1], tiles[0]), owner, &mut beyond);
            beyond.tiles().iter().rev().for_each(|t| out.push(*t));
            tiles.iter().for_each(|t| out.push(*t));
            self.extend_wall((tiles[tiles.len() - 2], tiles[tiles.len() - 1]), owner, &mut beyond);
            beyond.tiles().iter().for_each(|t| out.push(*t));
            assert!(out.count >= line.count, "the line inside");
            return;
        }
        let (x, y) = tiles[0];
        // The tile's ring, its corners (`EEGetCornerTiles(0, ..)` 00631425: one between two walls
        // is left out) put before its sides.
        let mut ring = crate::behavior::places::Ring::new();
        self.ring((x, y), 1, true, &mut ring);
        let (sides, corners) = ring.tiles().split_at(crate::map::index(ring.sides));
        let (mut found, mut count) = ([(0, 0); 2], 0usize);
        for &tile in corners.iter().chain(sides) {
            count += self.pieces_on(tile, owner, &mut found[count.min(2)..]);
        }
        if count == 1 || count == 2 {
            self.extend_wall((tiles[0], found[0]), owner, &mut beyond);
            beyond.tiles().iter().rev().for_each(|t| out.push(*t));
            out.push(found[0]);
        }
        out.push(tiles[0]);
        if count == 2 {
            out.push(found[1]);
            self.extend_wall((tiles[0], found[1]), owner, &mut beyond);
            beyond.tiles().iter().for_each(|t| out.push(*t));
        }
        assert!(out.tiles().contains(&tiles[0]), "the tile itself");
    }

    /// The wall `owner`'s pieces make through `tile` (`FUN_00631d51` on a line of that tile
    /// alone, as the melee free spot's side filter `FUN_00632a8b` asks it), into `out`.
    pub(crate) fn wall_through(&self, tile: (i32, i32), owner: (u8, u16), out: &mut Line) {
        let mut line = Line::EMPTY;
        line.push(tile);
        self.join_wall(&line, owner, out);
        assert!(out.count >= 1, "the tile at least");
        assert!(out.tiles().contains(&tile), "the tile itself");
    }

    /// How many of `owner`'s units of its class are listed on `tile` (none off the map),
    /// writing the tile once for each into `found` while it has room.
    fn pieces_on(&self, (x, y): (i32, i32), owner: (u8, u16), found: &mut [(i32, i32)]) -> usize {
        let (Ok(tx), Ok(ty)) = (u32::try_from(x), u32::try_from(y)) else { return 0 };
        if tx >= self.map().side() || ty >= self.map().side() {
            return 0;
        }
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on((tx, ty), &mut listed);
        let mut count = 0usize;
        for at in &listed[..on] {
            let unit = &self.units[crate::map::index(*at)];
            if unit.owner == owner.0 && unit.class == owner.1 {
                if let Some(slot) = found.get_mut(count) {
                    *slot = (x, y);
                }
                count += 1;
            }
        }
        assert!(count <= on, "units of the listing");
        count
    }

    /// The lowest corner of tile `tile` (`RTSTile+0x10`), 0 off the map.
    fn tile_low(&self, (x, y): (i32, i32)) -> f32 {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return 0.0 };
        let on = x < self.map().side() && y < self.map().side();
        let low = if on { self.map().lowest(x, y) } else { 0.0 };
        assert!(low.is_finite(), "a height");
        low
    }

    /// Vertex `(x, y)`'s height (`EEMap+0x17b594`'s rows), 0 off the mesh.
    fn vertex(&self, (x, y): (i32, i32)) -> f32 {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return 0.0 };
        let height = self.map().vertex_height(x, y).unwrap_or(0.0);
        assert!(height.is_finite(), "a height");
        height
    }

    /// The raised corners of tile `tile` (`RTSMap::CountRaisedCorners` 00517c10), 0 off the map.
    fn raised(&self, (x, y): (i32, i32)) -> u8 {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return 0 };
        let raised = self.map().raised_corners(x, y);
        assert!(raised <= 4, "four corners");
        raised
    }
}

/// Whether `a − b`, taken on the x87 stack, lies below the level step.
fn below_level(a: f32, b: f32) -> bool {
    f64::from(a) - f64::from(b) < f64::from(LEVEL)
}

/// The direction from one tile of a wall to the one before it, as `FUN_00636cdc` names them:
/// 2 along y, 4 along x, 3 diagonal with both differences of one sign, 1 the other diagonal.
fn direction((dx, dy): (i32, i32)) -> Option<u8> {
    match (dx.abs(), dy.abs()) {
        (0, 1) => Some(2),
        (1, 0) => Some(4),
        (1, 1) if (dx >= 0) == (dy >= 0) => Some(3),
        (1, 1) => Some(1),
        _ => None,
    }
}

impl World<'_> {
    /// `FUN_00636cdc`: a shape for each tile of `line` (0, a junction post, unless set). Each
    /// tile after the first is compared with the one before: when the step between them goes
    /// the way the step before did, the earlier tile (the middle of the two steps) takes the
    /// straight or diagonal shape of that way if the two tiles' lowest corners lie within 0.4
    /// and the earlier tile is not a slope (two raised corners), else a step shape read from
    /// the corners' heights, or a post. So both ends and every turn are posts.
    pub(crate) fn wall_shapes(&self, line: &Line, shapes: &mut [u8; LINE_MAX]) {
        let tiles = line.tiles();
        shapes[..tiles.len()].fill(0);
        let (mut state, mut before) = (0u8, (0i32, 0i32));
        let (mut low_before, mut raised_before) = (0.0f32, 0u8);
        for at in 1..tiles.len() {
            let tile = tiles[at];
            let step = (tiles[at - 1].0 - tile.0, tiles[at - 1].1 - tile.1);
            let (low, raised) = (self.tile_low(tile), self.raised(tile));
            let way = direction(step);
            let next = match way {
                Some(4 | 3) => way.expect("matched"),
                Some(w) if state != w => w,
                _ => state,
            };
            if way.is_some() && way == Some(state) {
                let sloped = raised_before == 2;
                let heights = Heights { before, low_before, low, raised, signs: step };
                shapes[at - 1] = self.wall_shape(state, sloped, raised_before == 1, heights);
            }
            (state, before, low_before, raised_before) = (next, tile, low, raised);
        }
        assert!(shapes[..tiles.len()].iter().all(|s| *s <= 12), "a shape of the table");
        assert!(tiles.len() < 2 || shapes[tiles.len() - 1] == 0, "the last is a post");
    }

    /// The pieces a wall preview's ghosts show (`EEPreviewWall` 00629d75: `FUN_00636cdc` shapes
    /// the line, `CreateWallPlacementGhosts_005f4a1c` poses each ghost with `EEShapeWall`'s
    /// graphic and turn, [`piece_and_yaw`]): for each of `tiles`, the animation of `class` its
    /// graphic plays (a place among those a class keeps, as a made piece's), that animation's
    /// first frame (the frame a made piece starts on) and the yaw the shape turns it to, or none
    /// for a ghost that keeps its facing. Returns how many were written to `out`, one a tile.
    pub fn wall_ghost_pieces(
        &self,
        class: u16,
        tiles: &[(i32, i32)],
        out: &mut [(u8, u16, Option<f32>)],
    ) -> usize {
        assert!(tiles.len() <= LINE_MAX, "a line on a map");
        assert!(out.len() >= tiles.len(), "room for a piece a tile");
        let Some(kind) = self.class(class) else { return 0 };
        let mut line = Line::EMPTY;
        tiles.iter().for_each(|t| line.push(*t));
        let mut shapes = [0u8; LINE_MAX];
        self.wall_shapes(&line, &mut shapes);
        for (at, slot) in out.iter_mut().take(tiles.len()).enumerate() {
            let (graphic, yaw) = piece_and_yaw(shapes[at]);
            let place = crate::animation::GRAPHIC_INDEX.iter().position(|g| *g == graphic);
            let place = place.expect("a kept animation");
            let animation = u8::try_from(place).expect("a place of thirteen");
            *slot = (animation, kind.animations[place].start, yaw);
        }
        tiles.len()
    }

    /// The shape of the middle tile of two steps the same way `way` (`FUN_00636cdc`'s cases).
    fn wall_shape(&self, way: u8, sloped: bool, one_raised: bool, h: Heights) -> u8 {
        let (px, py) = h.before;
        let corner = |dx: i32, dy: i32| self.vertex((px + dx, py + dy));
        let up = !below_level(h.low, h.low_before);
        let down = !below_level(h.low_before, h.low);
        let (sx, sy) = (h.signs.0 >= 0, h.signs.1 >= 0);
        let shape = match way {
            2 | 4 => {
                let straight = if way == 2 { 2 } else { 1 };
                // The step shapes by the sign along the line: 7 or 5 along y, 8 or 6 along x.
                let (rise, fall) = if way == 2 { (7, 5) } else { (8, 6) };
                let along = if way == 2 { sy } else { sx };
                if up {
                    if !sloped {
                        0
                    } else if along == (way == 2) {
                        rise
                    } else {
                        fall
                    }
                } else if down {
                    if !sloped {
                        0
                    } else if along == (way == 2) {
                        fall
                    } else {
                        rise
                    }
                } else if sloped {
                    // A far corner below the near one: 7 along y, 6 along x.
                    let falls = if way == 2 { (rise, fall) } else { (fall, rise) };
                    self.level_slope(way, h, (straight, falls.0, falls.1))
                } else if one_raised {
                    0
                } else {
                    straight
                }
            }
            _ => {
                let (level, high, low) = if way == 3 { (4, 12, 10) } else { (3, 9, 11) };
                let level_pair = !up && !down;
                if !sloped {
                    if level_pair { level } else { 0 }
                } else if level_pair {
                    if corner(1, 1) < corner(0, 0) { high } else { low }
                } else if corner(0, 0) <= corner(1, 1) {
                    low
                } else {
                    high
                }
            }
        };
        assert!(shape <= 12, "a shape of the table");
        assert!(way <= 4, "one of the four ways");
        shape
    }

    /// A level pair of tiles along `way` whose earlier tile is a slope: straight when every
    /// corner of the earlier tile lies within 0.4 of the later tile's same corner; else, unless
    /// the later tile has one raised corner and the earlier tile's two corners across the line
    /// differ, a step by whether its far corner lies below its near one (`below`) or not
    /// (`above`).
    fn level_slope(&self, way: u8, h: Heights, (straight, below, above): (u8, u8, u8)) -> u8 {
        let (px, py) = h.before;
        let tile = (px - h.signs.0, py - h.signs.1);
        let near = |dx: i32, dy: i32| {
            let (a, b) = (self.vertex((px + dx, py + dy)), self.vertex((tile.0 + dx, tile.1 + dy)));
            (f64::from(a) - f64::from(b)).abs() < f64::from(LEVEL)
        };
        if near(0, 0) && near(1, 0) && near(0, 1) && near(1, 1) {
            return straight;
        }
        let across = if way == 2 { self.vertex((px + 1, py)) } else { self.vertex((px, py + 1)) };
        let flat_across = self.vertex((px, py)) == across;
        let shape = if h.raised != 1 || flat_across {
            if self.vertex((px + 1, py + 1)) < self.vertex((px, py)) { below } else { above }
        } else {
            straight
        };
        assert!(shape == straight || shape == below || shape == above, "one of the three");
        assert!(way == 2 || way == 4, "along an axis");
        shape
    }
}

/// What `FUN_00636cdc` compares for one pair of steps: the earlier tile, the two tiles' lowest
/// corners, the later tile's raised corners and the step from the later tile to the earlier.
#[derive(Clone, Copy)]
struct Heights {
    before: (i32, i32),
    low_before: f32,
    low: f32,
    raised: u8,
    signs: (i32, i32),
}

/// What a wall's build did: the pieces made, in line order, and the standing pieces it
/// reshaped and kept (`FUN_0062e73b`'s list).
#[derive(Clone, Copy, Debug)]
pub struct Built {
    pub made: [u32; LINE_MAX],
    pub made_count: u32,
    pub kept: [u32; LINE_MAX],
    pub kept_count: u32,
}

impl Built {
    pub const EMPTY: Built =
        Built { made: [0; LINE_MAX], made_count: 0, kept: [0; LINE_MAX], kept_count: 0 };

    pub fn made(&self) -> &[u32] {
        &self.made[..crate::map::index(self.made_count)]
    }

    pub fn kept(&self) -> &[u32] {
        &self.kept[..crate::map::index(self.kept_count)]
    }
}

impl World<'_> {
    /// `EEBuildWall` (00629ddb) as the editor calls it (`EESEAPlaceWall::Execute` 00599f78:
    /// finished pieces, the placement test unchecked): a wall of `class` for `player` from
    /// `start` to `end`, joined to the player's wall of the class at its ends, each tile shaped;
    /// a piece made where the test lets one go and the standing pieces on the way reshaped. The
    /// ids made and kept are written to `built`.
    pub fn build_wall(
        &mut self,
        owner: (u8, u16),
        ends: ((i32, i32), (i32, i32)),
        built: &mut Built,
    ) -> Result<(), WallError> {
        self.build_wall_as(owner, ends, false, built)
    }

    /// `EEBuildWall` (00629ddb, read from the disassembly) with its foundation flag (its fifth
    /// argument, `EEMBuildWall::Execute` 004b420a passes 1): as [`World::build_wall`], but each
    /// tile first asks whether the player can pay for one piece (`EEPlayer` slot 21,
    /// `CanBuildTech`, with the class's tech `+0x4e0`, 0x20, 1, 1, 3, 0; the price through the
    /// cost hook, as `may_send_gate`), and only then the placement test. A piece laid is a
    /// foundation of one hit point, shaped, then paid for (slot 45, `PayCost`, the tech's
    /// price once, 0x20, 1.0) and put on its owner's repair sites when it is a wall and no
    /// guard tower (`AddRepairSite_005553f2` at 0062a031); its paid flag (`+0x338`) is set,
    /// which the port reads from the site. A tile the player cannot pay for is treated as one
    /// the test refuses: a standing piece there is reshaped.
    pub(crate) fn build_wall_as(
        &mut self,
        (player, class): (u8, u16),
        (start, end): ((i32, i32), (i32, i32)),
        foundation: bool,
        built: &mut Built,
    ) -> Result<(), WallError> {
        // The original draws any line, and its tiles off the map take no piece (the placement
        // test refuses them and no piece stands there). The port refuses a line longer than
        // the map is wide, so that its tiles fit [`LINE_MAX`] **[port]**: every line between
        // two tiles of the map, and every line a computer player lays, is shorter.
        let side = i32::try_from(self.map().side()).expect("a map under 2^31");
        let across = |a: i32, b: i32| (i64::from(b) - i64::from(a)).unsigned_abs();
        let length = across(start.0, end.0).max(across(start.1, end.1));
        if length >= u64::from(side.unsigned_abs()) {
            return Err(WallError::OffMap);
        }
        assert!(side <= 512, "the largest map");
        let kind = self.rules.classes.get(usize::from(class)).filter(|c| c.present);
        if self.player(player).is_none()
            || kind.is_none()
            || !self.rules.catalog.in_set(WALL_SET, class)
        {
            return Err(WallError::Class);
        }
        let (mut line, mut joined) = (Line::EMPTY, Line::EMPTY);
        line_tiles(start, end, &mut line);
        self.join_wall(&line, (player, class), &mut joined);
        let mut shapes = [0u8; LINE_MAX];
        self.wall_shapes(&joined, &mut shapes);
        *built = Built::EMPTY;
        let mut placed = Line::EMPTY;
        // Only the editor leaves the area and the explored tests out (00599ff0 passes 1 for the
        // unchecked flag, `EEMBuildWall::Execute` 0).
        let placer = self.placer(Some(player), !foundation);
        for (at, &tile) in joined.tiles().iter().enumerate() {
            let affords = !foundation || self.affords_piece(player, class);
            if affords && self.can_place(&placer, class, tile, false) {
                #[allow(clippy::cast_precision_loss, reason = "tiles of a map under 512")]
                let centre = (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
                let id = if foundation {
                    self.spawn_foundation(player, class, centre)
                } else {
                    self.spawn_made(player, class, centre)
                };
                let id = id.expect("a wall's class and a player of the game, on the map");
                placed.push(tile);
                let index = self.index_of(id).expect("just made");
                self.shape_wall(index, shapes[at]);
                if foundation {
                    self.pay_piece(player, class);
                    self.note_wall_foundation(index);
                } else {
                    // Finished at full health (`SetConstructionFinished(1, 0, 1)`), it moves the
                    // units off its tile (`crate::eviction`).
                    self.gain_finished(id);
                }
                built.made[crate::map::index(built.made_count)] = id;
                built.made_count += 1;
            } else if let Some(index) = self.piece_on(tile, player, class) {
                self.shape_wall(index, shapes[at]);
                if self.kept_as_wall(index, player) {
                    built.kept[crate::map::index(built.kept_count)] =
                        self.units[crate::map::index(index)].id;
                    built.kept_count += 1;
                }
            }
        }
        self.mark_junctions(built, &placed, player);
        assert!(built.made_count <= joined.count, "a piece a tile at most");
        assert!(built.kept_count <= joined.count, "a piece a tile at most");
        Ok(())
    }

    /// The price of one piece of wall `class` for `player`: its tech's, through the variant's
    /// and the player's cuts; `None` without a tech.
    fn piece_price(&self, player: u8, class: u16) -> Option<[i32; crate::world::STOCKPILE_SLOTS]> {
        let kind = self.rules.classes.get(usize::from(class))?;
        let tech = crate::techs::find(self.rules.techs, kind.tech_id)?;
        let price = self.price(player, class, tech);
        assert!(kind.present, "a wall class of the game");
        Some(price)
    }

    /// Whether `player` holds one piece's price through its cost hook (`CanAfford` 00556faa,
    /// from slot 21); a class with no tech cannot be laid.
    fn affords_piece(&self, player: u8, class: u16) -> bool {
        let Some(price) = self.piece_price(player, class) else { return false };
        let costs = self.adjusted(player, &price);
        let stock = self.players[usize::from(player)].stockpile;
        let affords =
            stock.iter().zip(costs).all(|(have, cost)| i64::from(*have) >= i64::from(cost));
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        affords
    }

    /// Pays one piece's price (slot 45, `PayCost` 0055be2c, [`World::pay_tech`]), which
    /// [`World::affords_piece`] found the player holds.
    fn pay_piece(&mut self, player: u8, class: u16) {
        let price = self.piece_price(player, class).expect("a piece the player affords");
        let kind = &self.rules.classes[usize::from(class)];
        let tech = *crate::techs::find(self.rules.techs, kind.tech_id).expect("a priced piece");
        let paid = self.pay_tech(player, &tech, &price);
        assert!(paid, "the price was held");
    }

    /// `EEShapeWall` (00638628): the piece's graphic animation started for `shape`, and its yaw
    /// set when the shape turns it.
    fn shape_wall(&mut self, index: u32, shape: u8) {
        let (graphic, yaw) = piece_and_yaw(shape);
        let place = crate::animation::GRAPHIC_INDEX.iter().position(|g| *g == graphic);
        let place = u8::try_from(place.expect("a kept animation")).expect("a few places");
        self.start_animation(index, place, false);
        if let Some(yaw) = yaw {
            let id = self.units[crate::map::index(index)].id;
            self.face(id, yaw);
        }
        assert!(index < self.unit_count, "a unit of the table");
        assert!(shape <= 12 || graphic == JUNCTION_GRAPHIC, "a junction past the table");
    }

    /// Whether a reshaped piece joins the junction pass (00629ddb at 0062a104): it has hit
    /// points, is `player`'s, is a wall that is no gate, and its graphic is not the junction's.
    fn kept_as_wall(&self, index: u32, player: u8) -> bool {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = &self.units[crate::map::index(index)];
        let graphic = crate::animation::GRAPHIC_INDEX.get(usize::from(unit.animation)).copied();
        let kept = unit.hit_points >= 1
            && unit.owner == player
            && self.rules.catalog.in_set(WALL_SET, unit.class)
            && self.class_of(unit).unit_class != GATE_CLASS
            && graphic != Some(JUNCTION_GRAPHIC);
        assert!(!kept || unit.owner == player, "the player's");
        kept
    }

    /// `FUN_0062e73b`: each kept piece with more than two neighbours ([`World::walls_around`] on the
    /// eight tiles around it, those loops unsigned so that none run from column or row 0; then
    /// each placed tile on its own column or the next, and its own row or the next) becomes a
    /// junction, graphic 11 with no turn. The pieces just laid are not on their tiles' lists
    /// until the tick's end, so only the placed tiles count them. A piece's look is more than a
    /// picture: a citizen working on it faces its model's tag point ([`World::face_unit`]), and
    /// sets off from there, and a post's wider model stops a passing arrow.
    fn mark_junctions(&mut self, built: &Built, placed: &Line, player: u8) {
        for &id in built.kept() {
            let Some(index) = self.index_of(id) else { continue };
            let (x, y) = self.units[crate::map::index(index)].tile();
            let mut count = 0u32;
            if x >= 1 && y >= 1 {
                for column in x - 1..=x + 1 {
                    for row in y - 1..=y + 1 {
                        if (column, row) != (x, y) {
                            count += self.walls_around((column, row), player);
                        }
                    }
                }
            }
            let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else { continue };
            // ORIGINAL BUG: a tile just laid west or north of the piece is not counted. The
            // differences are loaded as 64-bit integers with a zero high half (0062e831 to
            // 0062e849), so −1 reads as 4,294,967,295 and is not within one.
            let near = |to: i32, from: i32| (0..=1).contains(&to.wrapping_sub(from));
            let beside = placed.tiles().iter().filter(|t| near(t.0, x) && near(t.1, y));
            count += u32::try_from(beside.count()).expect("a line's tiles");
            if count > 2 {
                let place =
                    crate::animation::GRAPHIC_INDEX.iter().position(|g| *g == JUNCTION_GRAPHIC);
                self.start_animation(
                    index,
                    u8::try_from(place.expect("kept")).expect("few"),
                    false,
                );
                self.face(id, 0.0);
            }
        }
        assert!(built.kept_count <= u32::try_from(LINE_MAX).expect("small"), "bounded");
    }

    /// What `FUN_0062e73b` counts on `tile` (none off the map): one for each unit its list holds
    /// when the first of them, the newest, is a wall of `player`'s with hit points, else none.
    /// The loop walks the list but tests its first unit every time (0062e7ea goes back to
    /// 0062e7c4, past the load of the unit at 0062e7c1), so a soldier on the wall hides it and
    /// one under it counts as another. The patrol points and the projectiles are on the list too,
    /// never walls ([`World::apart_on`]).
    fn walls_around(&self, tile: (u32, u32), player: u8) -> u32 {
        if tile.0 >= self.map().side() || tile.1 >= self.map().side() {
            return 0;
        }
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on(tile, &mut listed);
        let Some(first) = listed[..on].first() else { return 0 };
        let first = &self.units[crate::map::index(*first)];
        // ORIGINAL BUG: the newest unit answers for every unit on the tile (0062e7c1).
        // A projectile is taken to have come after the wall **[port: its place in the list is
        // not kept]**.
        let newer = self.points_on(tile, first.listed) + self.projectiles_on(tile);
        let wall = newer == 0
            && first.owner == player
            && first.hit_points >= 1
            && self.rules.catalog.in_set(WALL_SET, first.class);
        let count =
            if wall { u32::try_from(on).expect("a listing") + self.apart_on(tile) } else { 0 };
        assert!(wall || count == 0, "nothing under another unit");
        assert!(!wall || count >= 1, "the wall itself");
        count
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::behavior::gates::tests::{WALL, with_gate};

    fn line_of(tiles: &[(i32, i32)]) -> Line {
        let mut line = Line::EMPTY;
        tiles.iter().for_each(|t| line.push(*t));
        line
    }

    /// `EEDropDiagonalCorners` drops the corner of a step up in both x and y, whichever way
    /// round the corner goes, and keeps the corner of a step up in x and down in y;
    /// `EEDropRepeatedTiles` drops each tile the same as the one before.
    #[test]
    fn the_line_drops_up_right_corners_and_repeats() {
        let mut line = line_of(&[(0, 0), (1, 0), (1, 1), (1, 2), (2, 3)]);
        drop_diagonal_corners(&mut line);
        assert_eq!(line.tiles(), [(0, 0), (1, 1), (1, 2), (2, 3)]);
        let mut line = line_of(&[(0, 1), (1, 1), (1, 0)]);
        drop_diagonal_corners(&mut line);
        assert_eq!(line.tiles(), [(0, 1), (1, 1), (1, 0)], "down in y: kept");
        let mut line = line_of(&[(3, 3), (3, 3), (4, 3), (4, 3), (4, 3), (5, 3)]);
        drop_repeated_tiles(&mut line);
        assert_eq!(line.tiles(), [(3, 3), (4, 3), (5, 3)]);
    }

    /// A wall between two tiles of a round map never leaves it: on maps of several shapes, every
    /// line from every tile to every other lists only tiles that exist. NeoEE reads each listed
    /// tile without asking whether it is there (`FUN_00636cdc`, at 00636e30), so a wall it is
    /// safe to order is one whose two ends are on the map.
    #[test]
    fn a_line_between_two_tiles_of_a_round_map_stays_on_it() {
        for (a, b) in [(8, 8), (5, 9), (9, 4), (2, 7), (7, 2)] {
            let (tiles, vertices, visibility) = rts_engine::map::counts(a + b, 1);
            let mut tiles = std::vec![rts_engine::map::Tile::default(); tiles as usize];
            let mut heights = std::vec![0.0f32; vertices as usize];
            let mut seen = std::vec![0u16; visibility as usize];
            let storage = rts_engine::map::Storage {
                tiles: &mut tiles,
                heights: &mut heights,
                visibility: &mut seen,
            };
            let map = rts_engine::map::Map::flat(a, b, 1, 0, storage).unwrap();
            let on = |(x, y): (i32, i32)| {
                let tile = u32::try_from(x).ok().zip(u32::try_from(y).ok());
                tile.is_some_and(|(x, y)| map.tile(x, y).is_some())
            };
            let side = i32::try_from(a + b).unwrap();
            let grid = |n: i32| (n % side, n / side);
            let ends: std::vec::Vec<_> = (0..side * side).map(grid).filter(|t| on(*t)).collect();
            assert!(ends.len() < (side * side) as usize, "a round map leaves tiles out");
            let mut line = Line::EMPTY;
            for start in &ends {
                for end in &ends {
                    line_tiles(*start, *end, &mut line);
                    let off = line.tiles().iter().find(|t| !on(**t));
                    assert!(off.is_none(), "{a} by {b}: {start:?} to {end:?} over {off:?}");
                }
            }
        }
    }

    /// A wall's line runs from its start to its end, each tile next to the one before (by an
    /// edge or a corner) and none repeated, whichever way it is drawn; one tile for a click on
    /// the same tile.
    #[test]
    fn a_line_runs_from_start_to_end() {
        for (start, end) in
            [((2, 2), (9, 2)), ((9, 2), (2, 2)), ((3, 3), (8, 11)), ((8, 1), (1, 6))]
        {
            let mut line = Line::EMPTY;
            line_tiles(start, end, &mut line);
            let tiles = line.tiles();
            assert_eq!((tiles[0], tiles[tiles.len() - 1]), (start, end));
            for pair in tiles.windows(2) {
                let (dx, dy) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
                assert!(dx.abs() <= 1 && dy.abs() <= 1 && (dx, dy) != (0, 0), "{start:?} {pair:?}");
            }
        }
        let mut line = Line::EMPTY;
        line_tiles((4, 4), (4, 4), &mut line);
        assert_eq!(line.tiles(), [(4, 4)]);
        line_tiles((9, 5), (11, 5), &mut line);
        assert_eq!(line.tiles(), [(9, 5), (10, 5), (11, 5)], "a short line");
    }

    /// A preview's ghosts take each tile's shape as a made piece does: on flat ground the ends
    /// of a line are posts (graphic 11) and the middle straight (9), turned a quarter along x
    /// and not along y, each on its graphic's first frame and with its animation.
    #[test]
    fn a_preview_poses_a_ghost_a_tile() {
        with_gate(|world| {
            let mut pieces = [(0u8, 0u16, None); 4];
            let tiles = [(2, 2), (3, 2), (4, 2), (5, 2)];
            assert_eq!(world.wall_ghost_pieces(WALL, &tiles, &mut pieces), 4);
            let posed = |graphic: u8, yaw: Option<f32>| {
                let place = crate::animation::GRAPHIC_INDEX.iter().position(|g| *g == graphic);
                let start = world.class(WALL).unwrap().animations[place.unwrap()].start;
                (u8::try_from(place.unwrap()).unwrap(), start, yaw)
            };
            assert_eq!(pieces[0], posed(11, None), "a post");
            assert_eq!(pieces[1], posed(9, Some(core::f32::consts::FRAC_PI_2)), "along x");
            assert_eq!(pieces[2], posed(9, Some(core::f32::consts::FRAC_PI_2)));
            assert_eq!(pieces[3], posed(11, None), "a post");
            let tiles = [(2, 2), (2, 3), (2, 4)];
            world.wall_ghost_pieces(WALL, &tiles, &mut pieces);
            assert_eq!(pieces[1], posed(9, None), "along y");
        });
    }

    /// `WallPieceAndYaw`'s table, read from its jump table: shapes to graphics and yaws.
    #[test]
    fn the_shapes_map_to_pieces_and_turns() {
        use core::f32::consts::{FRAC_PI_2, PI};
        assert_eq!(piece_and_yaw(0), (11, None));
        assert_eq!(piece_and_yaw(1), (9, Some(FRAC_PI_2)));
        assert_eq!(piece_and_yaw(2), (9, None));
        assert_eq!(piece_and_yaw(5), (6, None));
        assert_eq!(piece_and_yaw(7), (6, Some(PI)));
        assert_eq!(piece_and_yaw(13), (11, None));
    }

    /// On flat ground the ends and the turn of a wall are posts, the tiles between straight
    /// pieces of their way (1 along x, 2 along y, 3 and 4 the diagonals), as `FUN_00636cdc`
    /// shapes the middle of each pair of steps that go the same way.
    #[test]
    fn a_flat_wall_is_straight_between_posts() {
        with_gate(|world| {
            let mut shapes = [0u8; LINE_MAX];
            let bent = line_of(&[(2, 2), (3, 2), (4, 2), (4, 3), (4, 4), (4, 5)]);
            world.wall_shapes(&bent, &mut shapes);
            assert_eq!(shapes[..6], [0, 1, 0, 2, 2, 0]);
            let diagonal = line_of(&[(2, 2), (3, 3), (4, 4), (5, 3), (6, 2), (7, 1)]);
            world.wall_shapes(&diagonal, &mut shapes);
            assert_eq!(shapes[..6], [0, 4, 0, 3, 3, 0]);
        });
    }

    /// With the gate fixture: a wall drawn along x makes a finished piece of the class on each
    /// tile, in line order, the ends posts (graphic 11) and the middle straight (graphic 9 turned
    /// a quarter). A second wall drawn on from the first's end takes the first's pieces into
    /// its line (`EEExtendWall`): they are reshaped straight and kept, and the joint, with two
    /// walls beside it and a placed tile next to it, becomes a junction (`FUN_0062e73b`).
    #[test]
    fn a_wall_is_drawn_and_joined_to_the_one_before() {
        with_gate(|world| {
            let mut built = Built::EMPTY;
            world.build_wall((1, WALL), ((2, 5), (6, 5)), &mut built).unwrap();
            assert_eq!(built.made().len(), 5, "a piece a tile");
            let graphic = |world: &World<'_>, id: u32| {
                let unit = world.unit(id).unwrap();
                (crate::animation::GRAPHIC_INDEX[usize::from(unit.animation)], unit.tile())
            };
            let first: [u32; 5] = core::array::from_fn(|p| built.made()[p]);
            assert!(first.windows(2).all(|w| w[0] < w[1]), "ids in line order");
            assert_eq!(graphic(world, first[0]), (11, (2, 5)));
            assert_eq!(graphic(world, first[2]), (9, (4, 5)));
            assert_eq!(graphic(world, first[4]), (11, (6, 5)));
            let yaw = world.unit(first[2]).unwrap().yaw;
            assert!((yaw - core::f32::consts::FRAC_PI_2).abs() < 1.0e-6, "turned a quarter");
            world.build_wall((1, WALL), ((7, 5), (9, 5)), &mut built).unwrap();
            let mut tiles = [(0, 0); 4];
            for (t, id) in tiles.iter_mut().zip(built.made()) {
                *t = world.unit(*id).unwrap().tile();
            }
            assert_eq!((tiles, built.made().len()), ([(7, 5), (8, 5), (9, 5), (0, 0)], 3));
            assert_eq!(built.made().len(), 3, "the new tiles only");
            assert_eq!(built.kept(), &first[1..], "the old pieces but the post at the far end");
            assert_eq!(graphic(world, first[0]).0, 11, "the far end stays a post");
            assert_eq!(graphic(world, first[2]).0, 9, "two neighbours: straight");
            assert_eq!(graphic(world, first[4]).0, 11, "the joint: a junction");
            assert_eq!(world.unit(first[4]).unwrap().yaw, 0.0, "a junction is not turned");
            let off = world.build_wall((1, WALL), ((4, 5), (900, 5)), &mut built);
            assert_eq!(off, Err(WallError::OffMap));
            assert_eq!(
                world.build_wall((1, 1), ((4, 7), (6, 7)), &mut built),
                Err(WallError::Class)
            );
        });
    }

    /// A kept piece with a wall on two sides becomes a junction for a tile just laid on the next
    /// column or row, and not for one on the column or row before (0062e73b's differences lose
    /// their sign; NeoEE, powers game 908, piece 0200002e): each side of the piece in turn.
    #[test]
    fn a_tile_laid_before_a_piece_makes_no_junction() {
        let turned = |laid: (i32, i32), beside: [(f32, f32); 2]| {
            let mut junction = false;
            with_gate(|world| {
                let piece = world.spawn(1, WALL, 5.5, 5.5, None).unwrap();
                for (x, y) in beside {
                    world.spawn(1, WALL, x, y, None).unwrap();
                }
                let index = world.index_of(piece).unwrap();
                world.shape_wall(index, 1);
                let mut built = Built::EMPTY;
                (built.kept[0], built.kept_count) = (piece, 1);
                world.mark_junctions(&built, &line_of(&[laid]), 1);
                let look = usize::from(world.unit(piece).unwrap().animation);
                junction = crate::animation::GRAPHIC_INDEX[look] == JUNCTION_GRAPHIC;
            });
            junction
        };
        let (upright, across) = ([(5.5, 4.5), (5.5, 6.5)], [(4.5, 5.5), (6.5, 5.5)]);
        assert!(!turned((4, 5), upright), "the column before");
        assert!(turned((6, 5), upright), "the next column");
        assert!(!turned((5, 4), across), "the row before");
        assert!(turned((5, 6), across), "the next row");
        assert!(!turned((6, 4), upright), "the next column but the row before");
        assert!(!turned((7, 5), upright), "two away");
    }

    /// A new wall that meets a standing one from below (the placed tile one less in x) leaves the
    /// standing end straight, where one from above makes it a post: `FUN_0062e73b` reads the
    /// difference of one less as a huge number and does not count that tile (powers 901).
    #[test]
    fn a_wall_joined_from_below_makes_no_junction() {
        with_gate(|world| {
            let mut built = Built::EMPTY;
            world.build_wall((1, WALL), ((6, 5), (9, 5)), &mut built).unwrap();
            let joint = built.made()[0];
            world.build_wall((1, WALL), ((3, 5), (5, 5)), &mut built).unwrap();
            assert_eq!(built.made().len(), 3, "the new tiles only");
            assert!(built.kept().contains(&joint), "the old end is part of the line");
            let unit = world.unit(joint).unwrap();
            assert_eq!(unit.tile(), (6, 5));
            assert_eq!(crate::animation::GRAPHIC_INDEX[usize::from(unit.animation)], 9, "straight");
        });
    }

    /// A tile's walls are counted by its newest unit alone (`FUN_0062e73b`): a soldier or a
    /// patrol point come after the wall hides it, and one there before it counts as another.
    #[test]
    fn the_newest_unit_answers_for_its_tile() {
        with_gate(|world| {
            world.spawn(1, 1, 7.5, 5.5, None).unwrap();
            for x in [4.5, 5.5, 6.5, 7.5] {
                world.spawn(1, WALL, x, 5.5, None).unwrap();
            }
            world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            assert_eq!(world.walls_around((4, 5), 1), 1, "a wall alone");
            assert_eq!(world.walls_around((5, 5), 1), 0, "a soldier come later hides it");
            assert_eq!(world.walls_around((7, 5), 1), 2, "one there before counts too");
            assert_eq!(world.walls_around((4, 5), 2), 0, "another player's");
            assert_eq!(world.walls_around((4, 6), 1), 0, "nobody");
            let slot = world.patrols.iter().position(|g| !g.live).expect("a free group");
            world.patrols[slot].live = true;
            assert!(world.add_patrol_point(u8::try_from(slot).unwrap(), (6, 5), (1, None)));
            assert_eq!(world.points_on((6, 5), 0), 1, "a point on the wall");
            assert_eq!(world.walls_around((6, 5), 1), 0, "it hides the wall as a soldier does");
        });
    }

    /// A loaded game's patrol points are made after its units and listed after them
    /// (`RelistUnitsAfterRestore_005313d6`), a town's and an order's alike, so each hides the
    /// wall on its tile. The port listed the units anew and not the points, so a loaded
    /// computer player's wall with a town's point on it made a junction where NeoEE's stayed
    /// straight, and a missile aimed at it flew elsewhere (powers 905, saved at 24,000).
    #[test]
    fn a_loaded_games_points_hide_the_walls_under_them() {
        with_gate(|world| {
            for x in [4.5, 5.5, 6.5] {
                world.spawn(1, WALL, x, 5.5, None).unwrap();
            }
            world.patrols.town.points[0] =
                crate::start::TownPoint { owner: 1, tile: (4, 5), ..Default::default() };
            world.patrols.town.count = 1;
            let slot = world.patrols.iter().position(|g| !g.live).expect("a free group");
            world.patrols[slot].live = true;
            assert!(world.add_patrol_point(u8::try_from(slot).unwrap(), (6, 5), (1, None)));
            world.relist_loaded_units();
            assert_eq!(world.walls_around((4, 5), 1), 0, "a town's point");
            assert_eq!(world.walls_around((5, 5), 1), 1, "a wall alone");
            assert_eq!(world.walls_around((6, 5), 1), 0, "an order's point");
        });
    }

    /// The wall through one tile (`FUN_00631d51`) looks round it without a corner that lies
    /// between two walls (`EEGetCornerTiles(0, ..)`): pieces to the left, below and at the
    /// corner between them are two, so the line runs through both; counting the corner made
    /// three, and no line. A corner piece with no walls beside it does count.
    #[test]
    fn a_corner_between_two_walls_is_not_counted() {
        with_gate(|world| {
            for (x, y) in [(6.5, 6.5), (5.5, 6.5), (6.5, 5.5), (5.5, 5.5), (3.5, 3.5), (2.5, 4.5)] {
                world.spawn(1, WALL, x, y, None).unwrap();
            }
            let mut out = Line::EMPTY;
            world.wall_through((6, 6), (1, WALL), &mut out);
            assert_eq!(out.tiles(), [(5, 6), (6, 6), (6, 5)], "the sides in the ring's order");
            world.wall_through((3, 3), (1, WALL), &mut out);
            assert_eq!(out.tiles(), [(2, 4), (3, 3)], "a corner on its own");
        });
    }

    /// Every row of `WallPieceAndYaw`'s jump table: shapes 1 and 2 straight (9), 3 and 4
    /// diagonal (10), 5 to 8 steps (6) a quarter turn apart, 9 to 12 diagonal steps (3) an
    /// eighth-turn series; any shape from 13 on, like 0, is a junction post (11) with no turn.
    #[test]
    fn the_whole_jump_table_is_pinned() {
        use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        let table: [(u8, Option<f32>); 13] = [
            (11, None),
            (9, Some(FRAC_PI_2)),
            (9, None),
            (10, Some(FRAC_PI_4)),
            (10, Some(2.356_194_5)),
            (6, None),
            (6, Some(FRAC_PI_2)),
            (6, Some(PI)),
            (6, Some(4.712_389)),
            (3, Some(3.926_991)),
            (3, Some(5.497_787_4)),
            (3, Some(FRAC_PI_4)),
            (3, Some(2.356_194_5)),
        ];
        for (shape, expected) in (0u8..).zip(table) {
            assert_eq!(piece_and_yaw(shape), expected, "shape {shape}");
        }
        for shape in [13u8, 50, 255] {
            assert_eq!(piece_and_yaw(shape), (JUNCTION_GRAPHIC, None), "shape {shape}");
        }
    }

    /// `FUN_00636cdc`'s direction names: 2 along y, 4 along x, 3 for a diagonal whose
    /// differences share a sign (zero counts as non-negative), 1 for the other; anything but a
    /// neighbouring tile has none.
    #[test]
    fn a_step_has_one_of_four_directions() {
        assert_eq!(direction((0, 1)), Some(2));
        assert_eq!(direction((0, -1)), Some(2));
        assert_eq!(direction((1, 0)), Some(4));
        assert_eq!(direction((-1, 0)), Some(4));
        assert_eq!(direction((1, 1)), Some(3));
        assert_eq!(direction((-1, -1)), Some(3));
        assert_eq!(direction((1, -1)), Some(1));
        assert_eq!(direction((-1, 1)), Some(1));
        assert_eq!(direction((0, 0)), None, "no step");
        assert_eq!(direction((2, 0)), None, "two tiles");
        assert_eq!(direction((2, 1)), None, "a knight's");
    }

    /// Two heights are level when their difference, taken in double precision, is under 0.4
    /// (`DAT_00825998`, the single's value read as a double): the single 0.4 itself is not.
    #[test]
    fn the_level_test_is_strict_in_double_precision() {
        assert!(below_level(0.0, 0.0));
        assert!(below_level(1.0, 0.7));
        assert!(!below_level(1.0, 0.5));
        assert!(!below_level(LEVEL, 0.0), "exactly the step is not below it");
        assert!(below_level(-1.0, 0.0), "a lower first height is below");
    }

    /// A line is an ordered list: `remove` closes the gap and leaves the order, and a list
    /// built to the end of a wall across the map holds a tile for each step.
    #[test]
    fn a_line_removes_in_place() {
        let mut line = line_of(&[(0, 0), (1, 0), (2, 0), (3, 0)]);
        line.remove(1);
        assert_eq!(line.tiles(), [(0, 0), (2, 0), (3, 0)]);
        line.remove(2);
        assert_eq!(line.tiles(), [(0, 0), (2, 0)]);
        line.remove(0);
        assert_eq!(line.tiles(), [(2, 0)]);
        let mut long = Line::EMPTY;
        line_tiles((0, 0), (500, 0), &mut long);
        assert_eq!(long.tiles().len(), 501);
        assert_eq!(long.tiles()[500], (500, 0));
    }

    /// A line drawn on a pure diagonal has no corner to drop, and both orientations list the
    /// same tiles in opposite order (the original starts from the first click).
    #[test]
    fn a_diagonal_line_is_the_same_both_ways() {
        let mut there = Line::EMPTY;
        line_tiles((2, 2), (6, 6), &mut there);
        assert_eq!(there.tiles(), [(2, 2), (3, 3), (4, 4), (5, 5), (6, 6)]);
        let mut back = Line::EMPTY;
        line_tiles((6, 6), (2, 2), &mut back);
        let reversed: std::vec::Vec<_> = there.tiles().iter().rev().copied().collect();
        assert_eq!(back.tiles(), reversed);
    }
}

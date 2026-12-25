//! The ship's unload approach (`notes/movement.md` 5.4.1): where a naval transport goes to set
//! its passengers down at a point on land, and the reach test every transport's unload goal
//! asks before it unloads.
//!
//! - **Slot 57** (`EEUCNavalTransport` 00607410): the ship's own water point near the shore
//!   toward the goal's point (`FUN_00609869`, with its fallback `FUN_00609c7b`), the shore tile
//!   beside it (`PickShoreTileNear_00609523`), and the unload point: the goal's point when the
//!   water point is within the class's unloading reach of it and the first passenger could walk
//!   there from the shore, else the last tile of the line from the shore tile toward the point
//!   that stays within reach, unblocked and walkable (`RasterizeTileLine_0063379d`).
//! - **The reach test** (`FUN_006092f3`): the first passenger, set on the shore tile (or, for
//!   land transports and the Fortress, the transport's own tile), must find a path of at most 16
//!   expansions to the point (`PathTileDistanceToPoint_00635924`), its truncated length squared
//!   plus, across areas, the squared distance from the transport (or the water point) to the
//!   shore tile, below the reach squared.
//!
//! Points are whole tiles, `(x, y)`, as the original keeps them; `NONE` is its −10000.

use crate::paths::Asked;
use crate::units::Unit;
use crate::world::World;
use rts_engine::scalar::X87;

/// A search's ends: the transport's tile, the goal's point, the point distances are measured
/// from, and whether candidates must be water a ship may stand on.
type Ends = ((i32, i32), (i32, i32), (i32, i32), bool);

/// The original's "no point" (`0xffffd8f0`).
pub const NONE: (i32, i32) = (-10_000, -10_000);
/// The expansions the reach test's path may make (`FUN_006092f3` passes 16).
const REACH_EXPANSIONS: u32 = 16;
/// The most expansions `PathTileDistanceToPoint_00635924` lets a search make.
const EXPANSIONS_MAX: u32 = 0x32;
/// A water point this near the passenger's tile (squared tiles, `_DAT_00831960`) is taken
/// (`FUN_006096df`).
const NEAR_SQUARED: f32 = 25.0;
/// The naval transport's unit class (`class+0x4b4`), the only one `FUN_0060979a`'s water test
/// lets through.
const NAVAL_TRANSPORT: i32 = 0x12;
/// The land transport's and the Fortress's unit classes, which the reach test measures from the
/// transport's own tile.
const FROM_OWN_TILE: [i32; 2] = [0x10, 0x1d];
/// The terrain kinds of a tile (`MapGetTile+0x4`).
const DEEP_WATER: u8 = crate::map::TILE_CLASS_DEEP_WATER;
const SHALLOWS: u8 = crate::map::TILE_CLASS_SHALLOW_WATER;
const CLIFF: u8 = crate::map::TILE_CLASS_CLIFF;
/// Tiles a candidate list holds (port-only bound: the original's vectors grow): as many as a
/// player's list of a map's shore (`crate::computer::shore`), of which it is a part. The most
/// seen, on the largest map, were 4,770.
pub const CANDIDATES_MAX: u32 = 32_768;
/// Tiles of the line from the shore tile to the point (port-only bound).
const LINE_MAX: u32 = 1024;

const _: () = assert!(REACH_EXPANSIONS <= EXPANSIONS_MAX, "within the search's cap");
const _: () = assert!(NONE.0 < 0 && NONE.1 < 0, "off every map");

/// The three points slot 57 writes into the unload goal: the ship's water point (`+0x24`),
/// the shore tile beside it (`+0x2c`), and the unload point (`+0x34`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Approach {
    pub water: (i32, i32),
    pub shore: (i32, i32),
    pub point: (i32, i32),
}

/// An unload goal's own two approach points (`EEUGUnloadTransport` 00615a1f): the water point
/// (`+0x24`), where the transport goes, and the shore tile beside it (`+0x2c`). Each goal keeps
/// the pair its order computed, so one queued behind the goal being carried out leaves that
/// goal's as they were. Kept as 16 bits each: a point is a tile of the map or [`NONE`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnloadEnds {
    pub water: (i16, i16),
    pub shore: (i16, i16),
}

impl UnloadEnds {
    /// The pair of `water` and `shore`; a point past 16 bits, which only a damaged file holds,
    /// is held to them, as far off the map as before.
    pub(crate) fn new(water: (i32, i32), shore: (i32, i32)) -> UnloadEnds {
        let held = |v: i32| i16::try_from(v).unwrap_or(if v < 0 { i16::MIN } else { i16::MAX });
        let ends = UnloadEnds {
            water: (held(water.0), held(water.1)),
            shore: (held(shore.0), held(shore.1)),
        };
        assert!((ends.water.0 < 0) == (water.0 < 0), "the same side of the map's edge");
        assert!((ends.shore.0 < 0) == (shore.0 < 0), "the same side of the map's edge");
        ends
    }

    /// Both points at tile `(x, y)`, as a goal no class's slot 57 gave points holds them.
    pub(crate) fn both((x, y): (u16, u16)) -> UnloadEnds {
        let point = (i32::from(x), i32::from(y));
        let ends = UnloadEnds::new(point, point);
        assert_eq!(ends.water, ends.shore, "one tile for both");
        assert!(ends.water.0 >= 0 && ends.water.1 >= 0, "a tile, not off the map");
        ends
    }

    /// The water point and the shore tile, as the approach tests take them.
    pub(crate) fn points(&self) -> [(i32, i32); 2] {
        let points = [self.water, self.shore].map(|(x, y)| (i32::from(x), i32::from(y)));
        assert_eq!(points[0].0 < 0, self.water.0 < 0, "the same side of the map's edge");
        assert_eq!(points[1].0 < 0, self.shore.0 < 0, "the same side of the map's edge");
        points
    }

    /// The two points as a save's and the checksum's words, x in the low half.
    pub(crate) fn words(&self) -> [u32; 2] {
        let words = [self.water, self.shore].map(|(x, y)| {
            let ([a, b], [c, d]) = (x.to_le_bytes(), y.to_le_bytes());
            u32::from_le_bytes([a, b, c, d])
        });
        assert_eq!(words[0] & 0x8000 != 0, self.water.0 < 0, "x in the low half, its sign kept");
        assert_eq!(words[1] >> 31 != 0, self.shore.1 < 0, "y in the high half, its sign kept");
        words
    }

    /// The pair [`UnloadEnds::words`] wrote.
    pub(crate) fn from_words(words: [u32; 2]) -> UnloadEnds {
        let [water, shore] = words.map(|word| {
            let [a, b, c, d] = word.to_le_bytes();
            (i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d]))
        });
        let ends = UnloadEnds { water, shore };
        assert_eq!(ends.words(), words, "the words again");
        ends
    }
}

impl Approach {
    /// The goal's own two points ([`UnloadEnds`]).
    pub(crate) fn ends(&self) -> UnloadEnds {
        let ends = UnloadEnds::new(self.water, self.shore);
        // An approach's points are tiles of a map or `NONE`, which 16 bits hold.
        assert_eq!(ends.points()[0], self.water, "the water point kept whole");
        assert_eq!(ends.points()[1], self.shore, "the shore tile kept whole");
        ends
    }
}

/// A list of candidate tiles, as the continent records' slots fill one.
#[derive(Debug)]
pub struct Tiles {
    pub tiles: [(i32, i32); CANDIDATES_MAX as usize],
    pub count: u32,
}

impl Tiles {
    #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
    pub fn new() -> Tiles {
        Tiles { tiles: [(0, 0); CANDIDATES_MAX as usize], count: 0 }
    }

    /// Appends `tile`. The game stops when the list is full.
    pub fn push(&mut self, tile: (i32, i32)) {
        assert!(self.count <= CANDIDATES_MAX, "a bounded list");
        let most = self.tiles.len();
        let at = crate::room::place("tiles to unload at", crate::map::index(self.count), most);
        self.tiles[at] = tile;
        self.count += 1;
        assert!(self.count >= 1, "not empty after a push");
    }

    pub fn as_slice(&self) -> &[(i32, i32)] {
        assert!(self.count <= CANDIDATES_MAX, "a bounded list");
        &self.tiles[..crate::map::index(self.count)]
    }
}

impl Default for Tiles {
    fn default() -> Tiles {
        Tiles::new()
    }
}

/// `IntPointSquaredDistanceFloat_0041210d`: `dx² + dy²` in integers, loaded as a float.
fn squared(a: (i32, i32), b: (i32, i32)) -> f32 {
    let squared = rts_engine::points::squared(a, b);
    #[allow(clippy::cast_precision_loss, reason = "map distances are small")]
    let float = squared as f32;
    assert!(float >= 0.0, "a square");
    assert!(squared < 1 << 24, "exact as a float");
    float
}

impl World<'_> {
    /// The unload goals of transport `index`, just rebuilt in a new class, are asked again where
    /// they end. `EEComplexUnit::CopyFrom` (005e979b) gives each unload goal of the old unit to
    /// the new one (`FUN_00615f99`, for the same owner) and clones it (slot 4, 00615abc), and the
    /// clone's constructor (00615a1f) takes the old goal's point through slot 57 for the new unit,
    /// which holds the passengers already (`FUN_00638b72` comes first). So a ship upgraded on its
    /// way approaches from where it is now, by its new class's reach. The auto waypoints before
    /// the goal are cloned as they are and stay. Returns how many goals were asked. The queues
    /// behind the first are not **[gap: no ship keeps an unload goal there]**, and a routed goal
    /// stays routed, where the clone's constructor clears its mark (006283ab) **[port]**.
    pub(crate) fn unload_goals_copied(&mut self, index: u32) -> u32 {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "a living copy");
        // An empty one's constructor leaves the point as it is.
        if self.aboard(unit.id).0 == 0 {
            return 0;
        }
        let waiting = unit.queued.len();
        let mut asked = 0u32;
        if let Some(goal) = self.unload_goal_copied(index, unit.goal) {
            self.unit_mut(index).goal = goal;
            asked += 1;
        }
        // The goal its auto waypoints lead to is kept with them.
        if let Some(goal) = self.unload_goal_copied(index, unit.chain.order) {
            let chain = &mut self.unit_mut(index).chain;
            chain.rerouted(&unit.chain.order.target, &goal.target);
            chain.order = goal;
            asked += 1;
        }
        for at in 0..waiting {
            let goal = self.goals_queued(&unit)[crate::map::index(at)];
            if let Some(goal) = self.unload_goal_copied(index, goal) {
                self.goal_queued_set(index, at, goal);
                asked += 1;
            }
        }
        assert!(asked <= waiting + 2, "no more than its goals");
        assert_eq!(self.units()[crate::map::index(index)].queued.len(), waiting, "none lost");
        asked
    }

    /// `goal` as the clone's constructor (00615a1f) makes it for loaded transport `index`, when
    /// it is an unload goal and its new point is on the map.
    fn unload_goal_copied(
        &mut self,
        index: u32,
        mut goal: crate::behavior::Goal,
    ) -> Option<crate::behavior::Goal> {
        use crate::behavior::Target;
        let Target::Unload { x, y, .. } = goal.target else { return None };
        let approach = self.unload_point(index, (i32::from(x), i32::from(y)));
        let x = u16::try_from(approach.point.0).ok()?;
        let y = u16::try_from(approach.point.1).ok()?;
        goal.target = Target::Unload { x, y, ends: approach.ends() };
        assert!(goal.is_some(), "a goal still");
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        Some(goal)
    }

    /// The terrain kind of tile `tile`, none off the grid (`MapGetTile_004039ac`).
    fn kind_at(&self, tile: (i32, i32)) -> Option<u8> {
        let kind = self.map_tile(tile).map(|t| t.class);
        assert!(kind.is_none() || tile.0 >= 0, "a tile of the grid");
        assert!(kind.is_none() || tile.1 >= 0, "a tile of the grid");
        kind
    }

    /// `EEAIContinentManager::IsNextToArea_004264bc`: the tile lies in `area`, or its own area
    /// touches `area` and one of its eight neighbours lies in it.
    pub(crate) fn next_to_area(&self, tile: (i32, i32), area: u16) -> bool {
        let own = self.record_at(tile);
        if own == area {
            return true;
        }
        if own == 0 || area == 0 || !self.continents().adjacent(own, area) {
            return false;
        }
        let mut found = false;
        for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            found |= self.record_at((tile.0 + dx, tile.1 + dy)) == area;
        }
        assert!(own != area, "a tile outside the area");
        assert!(own != 0, "a tile in an area");
        found
    }

    /// Whether a unit standing on `tile` would stop `transport`'s class there
    /// (`GetTileBlockers_00629759` with the transport's player and object).
    pub(crate) fn blocks(&self, transport: &Unit, tile: (i32, i32)) -> bool {
        let (Ok(x), Ok(y)) = (u16::try_from(tile.0), u16::try_from(tile.1)) else { return true };
        let blocked = self.tile_blocked((x, y), (transport.owner, transport.class), false);
        assert!(self.map_tile(tile).is_some(), "a tile of the map");
        assert!(transport.alive, "a living transport");
        blocked
    }

    /// `FUN_0060979a`: `tile` becomes `out` when it is on the map, (with `water`, the transport
    /// a naval one and the tile deep water or shallows), unblocked, and no farther from `target`
    /// than the best so far (or the best is still 0): so the last of equals wins.
    fn consider(
        &self,
        transport: &Unit,
        (tile, target, water): ((i32, i32), (i32, i32), bool),
        best: &mut f32,
        out: &mut (i32, i32),
    ) {
        let Some(kind) = self.kind_at(tile) else { return };
        if water {
            let naval = self.class_of(transport).unit_class == NAVAL_TRANSPORT;
            if !naval || (kind != DEEP_WATER && kind != SHALLOWS) {
                return;
            }
        }
        if self.blocks(transport, tile) {
            return;
        }
        let distance = squared(tile, target);
        if distance <= *best || *best == 0.0 {
            *best = distance;
            *out = tile;
        }
        assert!(*best >= 0.0, "a square");
        assert!(*out == tile || distance > *best, "kept the nearer");
    }

    /// `FUN_006096df`: the same tests without the best, taking `tile` when it lies within 5
    /// tiles of `target` (squared below 25).
    fn consider_near(
        &self,
        transport: &Unit,
        (tile, target, water): ((i32, i32), (i32, i32), bool),
        out: &mut (i32, i32),
    ) {
        let Some(kind) = self.kind_at(tile) else { return };
        if water {
            let naval = self.class_of(transport).unit_class == NAVAL_TRANSPORT;
            if !naval || (kind != DEEP_WATER && kind != SHALLOWS) {
                return;
            }
        }
        if !self.blocks(transport, tile) && squared(tile, target) < NEAR_SQUARED {
            *out = tile;
        }
        assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
        assert!(transport.alive, "a living transport");
    }

    /// The loop `FUN_00609869` and `FUN_00609c7b` share: the list from the last tile down, each
    /// next to `area` considered; when the list holds `from` itself, `from` is considered within
    /// 5 tiles last.
    fn pick_from(
        &self,
        transport: &Unit,
        list: &[(i32, i32)],
        area: u16,
        (from, target, water): ((i32, i32), (i32, i32), bool),
        out: &mut (i32, i32),
    ) {
        let mut best = 0.0f32;
        let mut holds_from = false;
        for &tile in list.iter().rev() {
            if self.next_to_area(tile, area) {
                self.consider(transport, (tile, target, water), &mut best, out);
                holds_from |= tile == from;
            }
        }
        if holds_from {
            self.consider_near(transport, (from, target, water), out);
        }
        assert!(best >= 0.0, "a square");
        assert!(list.len() <= crate::map::index(CANDIDATES_MAX), "a bounded list");
    }

    /// `FUN_00609869`: the transport-side point between `from` (the transport's tile) and `to`
    /// (the goal's point), the candidate nearest `target`. From `(0, 0)`.
    pub(crate) fn passenger_side(
        &self,
        transport: &Unit,
        (from, to, target, water): Ends,
    ) -> (i32, i32) {
        let (area_to, area_from) = (self.record_at(to), self.record_at(from));
        let body = self.body_at(from, true);
        let mut out = (0, 0);
        let mut list = Tiles::new();
        let pick = (from, target, water);
        if area_from == area_to {
            if body == 0 {
                if self.next_to_area(to, area_to) {
                    out = to;
                }
            } else {
                self.tiles_of_body(area_from, body, &mut list);
                self.pick_from(transport, list.as_slice(), area_to, pick, &mut out);
            }
        } else if body == 0 {
            out = to;
        } else {
            self.tiles_of_body(area_to, body, &mut list);
            if list.count > 0 {
                return self.passenger_side_apart(transport, (from, to, target, water));
            }
            let touching = self.continents().adjacent(area_from, area_to);
            self.tiles_of_body(area_from, body, &mut list);
            let area = if touching { area_to } else { area_from };
            self.pick_from(transport, list.as_slice(), area, pick, &mut out);
        }
        assert!(list.count <= CANDIDATES_MAX, "a bounded list");
        assert!(out == (0, 0) || self.map_tile(out).is_some(), "a tile of the map");
        out
    }

    /// Whether an unload of the loaded ship `ship` at tile `(x, y)` closes the original: its
    /// class accepts the tile (slot 61), but its shore search (`FUN_00609869`) takes no water
    /// tile and leaves the point at `(0, 0)`, a corner of the grid with no tile. The shore tile
    /// stays `(0, 0)` as well, and 00607410 asks what blocks the first tile of the line from
    /// there without a look at whether there is one (`GetTileBlockers_00629759` reads through
    /// null at 0062976b). A search for a person's click, before it is sent
    /// (`app::aim_mouse`): the simulation never asks, and nothing here is changed.
    pub fn unload_finds_no_water(&self, ship: u32, (x, y): (u16, u16)) -> bool {
        let Some(index) = self.index_of(ship) else { return false };
        let transport = self.units()[crate::map::index(index)];
        let naval = self.class_of(&transport).unit_class == NAVAL_TRANSPORT;
        let tile = (u32::from(x), u32::from(y));
        if !naval || !self.loaded_transport(index) || !self.transport_unloads_at(index, tile) {
            return false;
        }
        let (own_x, own_y) = self.anchor(&transport);
        let own =
            (i32::try_from(own_x).expect("small map"), i32::try_from(own_y).expect("small map"));
        let point = (i32::from(x), i32::from(y));
        let water = self.passenger_side(&transport, (own, point, point, true));
        assert!(transport.alive, "a living ship");
        assert!(self.map_tile(point).is_some(), "an accepted point is a tile");
        assert!(self.map_tile((0, 0)).is_none(), "the grid's corner lies off the map's diamond");
        water == (0, 0)
    }

    /// `FUN_00609c7b`: the point when `from` and `to` lie in different areas and the target's
    /// area lists tiles of the transport's body. From [`NONE`]; with candidates and none taken,
    /// the list's first tile.
    pub(crate) fn passenger_side_apart(
        &self,
        transport: &Unit,
        (from, to, target, water): Ends,
    ) -> (i32, i32) {
        let (area_from, area_to) = (self.record_at(from), self.record_at(to));
        let (body_from, body_to) = (self.body_at(from, true), self.body_at(to, true));
        let kind = |area: u16| self.continents().area(area).map_or(0, |a| a.kind);
        let mut out = NONE;
        if area_from == 0 {
            return out;
        }
        let mut list = Tiles::new();
        let land = crate::continents::LAND;
        let area = if body_from != 0 && kind(area_to) == land {
            self.tiles_of_body(area_to, body_from, &mut list);
            if list.count == 0 && self.continents().adjacent(area_from, area_to) {
                self.tiles_of_body(area_from, body_from, &mut list);
            }
            area_to
        } else if body_to != 0 && kind(area_from) == land {
            self.tiles_of_body(area_to, body_to, &mut list);
            area_to
        } else if body_to == 0 && kind(area_from) == land {
            self.tiles_next_to(area_from, area_to, &mut list);
            area_to
        } else if area_to != 0 {
            self.tiles_next_to(area_to, area_from, &mut list);
            area_from
        } else {
            0
        };
        if list.count > 0 {
            self.pick_from(transport, list.as_slice(), area, (from, target, water), &mut out);
            if out == NONE {
                out = list.tiles[0];
            }
        }
        assert!(list.count <= CANDIDATES_MAX, "a bounded list");
        assert!(out == NONE || self.map_tile(out).is_some(), "a tile of the map");
        out
    }

    /// `PickShoreTileNear_00609523`: from the ship's water point `near`, the shore tile beside
    /// it nearest `toward`. Shallows: `near` itself. Deep water: of its ring
    /// (`EEUCTransport::GetRingTiles_00608fc8`: below, above, right, left, then the corners),
    /// the land tiles (not deep water, not cliff) next to `near`'s area, unblocked, with no wall
    /// between, the last of the nearest; none, `near`. A cliff gives the transport's own tile;
    /// any other kind, or no tile, keeps `out`.
    pub(crate) fn shore_tile_near(
        &self,
        transport: &Unit,
        near: (i32, i32),
        toward: (i32, i32),
        out: (i32, i32),
    ) -> (i32, i32) {
        let Some(kind) = self.kind_at(near) else { return out };
        let shore = match kind {
            SHALLOWS => near,
            DEEP_WATER => self.shore_ring(transport, near, toward).unwrap_or(near),
            CLIFF => {
                let (x, y) = self.anchor(transport);
                (i32::try_from(x).expect("small map"), i32::try_from(y).expect("small map"))
            }
            _ => out,
        };
        assert!(self.map_tile(near).is_some(), "a tile of the map");
        assert!(kind != SHALLOWS || shore == near, "the shallows are their own shore");
        shore
    }

    /// The ring of `PickShoreTileNear_00609523` round deep water `near`.
    fn shore_ring(
        &self,
        transport: &Unit,
        near: (i32, i32),
        toward: (i32, i32),
    ) -> Option<(i32, i32)> {
        let area = self.record_at(near);
        let (x, y) = near;
        let ring = [
            (x, y + 1),
            (x, y - 1),
            (x + 1, y),
            (x - 1, y),
            (x - 1, y + 1),
            (x + 1, y + 1),
            (x + 1, y - 1),
            (x - 1, y - 1),
        ];
        let (mut best, mut found) = (0.0f32, None);
        for tile in ring {
            let Some(kind) = self.kind_at(tile) else { continue };
            if kind == DEEP_WATER || kind == CLIFF || !self.next_to_area(tile, area) {
                continue;
            }
            if self.blocks(transport, tile) || self.wall_between(near, tile) {
                continue;
            }
            let distance = squared(tile, toward);
            if distance <= best || best == 0.0 {
                best = distance;
                found = Some(tile);
            }
        }
        assert!(best >= 0.0, "a square");
        assert!(found.is_none_or(|t| t.0.abs_diff(x) <= 1 && t.1.abs_diff(y) <= 1), "beside");
        found
    }
}

/// The ring a shore tile's test walks (`FUN_004282b8`) and the land side's neighbours
/// (`FUN_00422fa3`'s callers in `BuildShoreLists_004235f0`): the eight neighbours.
const RING: [(i32, i32); 8] =
    [(-1, 0), (-1, 1), (-1, -1), (1, 0), (1, 1), (1, -1), (0, -1), (0, 1)];
/// `CollectTilesNextToAreas_00421946`'s neighbour order.
const BODY_RING: [(i32, i32); 8] =
    [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)];

impl World<'_> {
    /// Whether `tile` is on the manager's shore list (`BuildShoreLists_004235f0` with
    /// `FUN_004282b8`): in an area that is not an edge area, deep water or shallows, with a
    /// neighbour on the grid of another kind than those and cliff.
    pub(crate) fn on_shore_list(&self, tile: (i32, i32)) -> bool {
        let area = self.record_at(tile);
        let edge = self.continents().area(area).is_none_or(|a| a.kind == crate::continents::EDGE);
        let Some(kind) = self.kind_at(tile) else { return false };
        if edge || (kind != DEEP_WATER && kind != SHALLOWS) {
            return false;
        }
        let dry = RING.iter().any(|(dx, dy)| {
            self.kind_at((tile.0 + dx, tile.1 + dy))
                .is_some_and(|k| k != DEEP_WATER && k != SHALLOWS && k != CLIFF)
        });
        assert!(area != 0, "a labelled tile");
        assert!(!dry || self.map_tile(tile).is_some(), "a tile of the map");
        dry
    }

    /// Whether `tile` is on either half of the manager's shore list (`+0x1c`, as
    /// `EEAIContinentManager::HasShoreTile` 00425601 reads it): the water of
    /// [`World::on_shore_list`], and the land beside a water body's part of it
    /// (`FUN_00422fa3`: of a land area, on any tile but shallows).
    pub(crate) fn on_either_shore(&self, tile: (i32, i32)) -> bool {
        if self.on_shore_list(tile) {
            return true;
        }
        let area = self.continents().area(self.record_at(tile));
        let land = area.is_some_and(|a| a.kind == crate::continents::LAND)
            && self.kind_at(tile).is_some_and(|k| k != SHALLOWS);
        let listed =
            land && RING.iter().any(|(dx, dy)| self.water_shore((tile.0 + dx, tile.1 + dy)));
        assert!(!listed || self.map_tile(tile).is_some(), "a tile of the map");
        assert!(!listed || !self.water_shore(tile), "the land half");
        listed
    }

    /// Whether `tile` is on a water body's shore list and that body is water.
    fn water_shore(&self, tile: (i32, i32)) -> bool {
        let water = self
            .continents()
            .area(self.record_at(tile))
            .is_some_and(|a| a.kind == crate::continents::WATER);
        let shore = water && self.on_shore_list(tile);
        assert!(!shore || self.map_tile(tile).is_some(), "a tile of the map");
        assert!(!shore || water, "a water body's shore");
        shore
    }

    /// Whether `tile` is on area `area`'s tile list (`EEAIContinent+0x68`, filled by
    /// `BuildShoreLists_004235f0`): a shore-list tile of the area; and, for a land area, its
    /// tiles other than shallows beside a water body's shore tile, and those shore tiles.
    pub(crate) fn on_area_list(&self, area: u16, tile: (i32, i32)) -> bool {
        let own = self.record_at(tile);
        if own == area && self.on_shore_list(tile) {
            return true;
        }
        let land = self.continents().area(area).is_some_and(|a| a.kind == crate::continents::LAND);
        if !land {
            return false;
        }
        let near = |t: (i32, i32), test: &dyn Fn((i32, i32)) -> bool| {
            RING.iter().any(|(dx, dy)| test((t.0 + dx, t.1 + dy)))
        };
        let land_side = |t: (i32, i32)| {
            self.record_at(t) == area && self.kind_at(t).is_some_and(|k| k != SHALLOWS)
        };
        let listed = (land_side(tile) && near(tile, &|w| self.water_shore(w)))
            || (self.water_shore(tile) && near(tile, &land_side));
        assert!(area != 0, "an area");
        assert!(!listed || self.map_tile(tile).is_some(), "a tile of the map");
        listed
    }

    /// Visits area `area`'s tile list (`+0x68`) from its last tile to its first. The list is
    /// sorted by `FUN_00417aa4` (`y` ascending, then `x` descending) and made unique, so the walk
    /// is `y` descending, then `x` ascending, over the area's box and one tile round it.
    fn each_listed_backward(&self, area: u16, visit: &mut dyn FnMut((i32, i32))) {
        let Some(record) = self.continents().area(area) else { return };
        let (x_min, y_min, x_max, y_max) = record.bounds;
        let (x_low, x_high) = (i32::from(x_min) - 1, i32::from(x_max) + 1);
        for y in (i32::from(y_min) - 1..=i32::from(y_max) + 1).rev() {
            for x in x_low..=x_high {
                if self.on_area_list(area, (x, y)) {
                    visit((x, y));
                }
            }
        }
        assert!(x_min <= x_max && y_min <= y_max, "a box round the area's tiles");
        assert!(record.tiles > 0, "an area with tiles");
    }

    /// `EEAIContinent::GetTilesNextToArea_004218cb` (slot 11) on area `area`: its listed tiles,
    /// last first, those next to `next_to` (all for 0), appended to `out`.
    pub(crate) fn tiles_next_to(&self, area: u16, next_to: u16, out: &mut Tiles) {
        let before = out.count;
        self.each_listed_backward(area, &mut |tile| {
            if next_to == 0 || self.next_to_area(tile, next_to) {
                out.push(tile);
            }
        });
        assert!(out.count >= before, "appended");
        assert!(out.count <= CANDIDATES_MAX, "a bounded list");
    }

    /// `004220cb` (slot 12) through `CollectTilesNextToAreas_00421946` (slot 13) on area
    /// `area` with the one body `body`: `out` cleared, then for body 0 the whole list first to
    /// last; else, last first, each listed tile whose path region's body (`+0x84`) is `body`, or
    /// that has no body, lies in a land area, and has a neighbour on the grid of that body.
    pub(crate) fn tiles_of_body(&self, area: u16, body: u16, out: &mut Tiles) {
        out.count = 0;
        if body == 0 {
            let mut all = Tiles::new();
            self.each_listed_backward(area, &mut |tile| all.push(tile));
            for &tile in all.as_slice().iter().rev() {
                out.push(tile);
            }
            return;
        }
        self.tiles_of_bodies(area, &[body], out);
        assert!(body != 0, "a body");
    }

    /// `CollectTilesNextToAreas_00421946` (slot 13) on area `area` with the bodies `bodies`, none
    /// of them 0: `out` cleared, then, last first, each listed tile whose path region's body
    /// (`+0x84`) is one of them, or that has no body, lies in a land area, and has a neighbour on
    /// the grid of one of them.
    pub(crate) fn tiles_of_bodies(&self, area: u16, bodies: &[u16], out: &mut Tiles) {
        out.count = 0;
        let side = i32::try_from(self.map().side()).expect("small map");
        let land = |t: (i32, i32)| {
            self.continents()
                .area(self.record_at(t))
                .is_some_and(|a| a.kind == crate::continents::LAND)
        };
        self.each_listed_backward(area, &mut |tile| {
            let own = self.body_at(tile, true);
            let takes = if own != 0 {
                bodies.contains(&own)
            } else {
                land(tile)
                    && BODY_RING.iter().any(|(dx, dy)| {
                        let n = (tile.0 + dx, tile.1 + dy);
                        (0..side).contains(&n.0)
                            && (0..side).contains(&n.1)
                            && bodies.contains(&self.body_at(n, true))
                    })
            };
            if takes {
                out.push(tile);
            }
        });
        assert!(out.count <= CANDIDATES_MAX, "a bounded list");
        assert!(!bodies.is_empty() && !bodies.contains(&0), "bodies to look for");
    }

    /// The bodies of water both areas hold (each record's list `+0xbc`, which the flood that
    /// numbers them fills with the number of every body a region of the area is part of, 0041b8a6
    /// → `FUN_0041c463`), into `out`, and how many. The port reads the regions as they are now,
    /// where the original keeps the lists of the game's start **[port]**. They hold the same
    /// bodies: a building on water leaves its tiles' class, and the region made for them takes the
    /// water group beside it ([`World::neighbour_group`]), so no area loses a body in play.
    pub(crate) fn shared_bodies(&self, (a, b): (u16, u16), out: &mut [u16]) -> usize {
        let regions = self.path_areas();
        let mut count = 0usize;
        for first in (1..regions.next()).filter_map(|id| regions.get(id)) {
            let body = first.groups.0;
            if first.area != a || body == 0 || out[..count].contains(&body) {
                continue;
            }
            let beside = |r: &crate::path_areas::PathArea| r.area == b && r.groups.0 == body;
            if (1..regions.next()).filter_map(|id| regions.get(id)).any(beside) {
                crate::room::push("bodies of water shared", out, &mut count, body);
            }
        }
        assert!(count <= out.len(), "a bounded list");
        assert!(!out[..count].contains(&0), "numbered bodies");
        count
    }
}

impl World<'_> {
    /// The highest occupant place among transport `transport`'s passengers, 0 with none.
    pub(crate) fn last_boarded(&self, transport: u32) -> u32 {
        let carried = crate::transport::Ferry::Carried { transport };
        let carried =
            self.marked(crate::rosters::Mark::Carried).filter(|(_, u)| u.ferry == carried);
        let last = carried.map(|(_, u)| u.boarded).max();
        assert!(last.is_none_or(|l| l >= 1), "a passenger has a place");
        assert!(crate::units::names_unit(transport), "a unit id");
        last.unwrap_or(0)
    }

    /// The first occupant of transport `transport` (`+0x6c`'s element 0): the passenger that
    /// boarded first, by index.
    pub(crate) fn first_occupant(&self, transport: u32) -> Option<u32> {
        let carried = crate::transport::Ferry::Carried { transport };
        let mut first: Option<(u32, u32)> = None;
        for (index, unit) in self.marked(crate::rosters::Mark::Carried) {
            if unit.ferry == carried && first.is_none_or(|(_, place)| unit.boarded < place) {
                first = Some((index, unit.boarded));
            }
        }
        assert!(first.is_none_or(|(i, _)| i < self.unit_count), "a unit of the table");
        assert!(crate::units::names_unit(transport), "a unit id");
        first.map(|(index, _)| index)
    }

    /// `PathTileDistanceToPoint_00635924` with 16 expansions: when passenger `index`'s class
    /// finds a path from `start` to `goal` in the box round both (widened each way by half its
    /// larger side, at least 1, held to the map), the tiles' truncated distance; else 10000.
    /// With `over_walls` the walls on the way let it by (`EEAIBPGModifierWallsDoNotBlock`);
    /// without, the search has no modifier, so a class that sails too pays no sea prices
    /// (`crate::paths::Asked`).
    pub(crate) fn path_distance(
        &mut self,
        index: u32,
        (start, goal): ((i32, i32), (i32, i32)),
        over_walls: bool,
    ) -> f32 {
        const UNREACHED: f32 = 10_000.0;
        let side = i32::try_from(self.map().side()).expect("small map");
        let on = |t: (i32, i32)| (0..side).contains(&t.0) && (0..side).contains(&t.1);
        if !on(start) || !on(goal) {
            return UNREACHED;
        }
        let (x_min, x_max) = (start.0.min(goal.0), start.0.max(goal.0));
        let (y_min, y_max) = (start.1.min(goal.1), start.1.max(goal.1));
        let larger = (x_max - x_min).max(y_max - y_min);
        let widen = if larger / 2 > 1 { larger / 2 } else { 1 };
        let low = |v: i32| if v - widen < 1 { 0 } else { v - widen };
        let high = |v: i32| (v + widen).min(side - 1);
        #[allow(clippy::cast_sign_loss, reason = "held to the map")]
        let bounds = (low(x_min) as u32, low(y_min) as u32, high(x_max) as u32, high(y_max) as u32);
        #[allow(clippy::cast_sign_loss, reason = "on the map")]
        let ends = ((start.0 as u32, start.1 as u32), (goal.0 as u32, goal.1 as u32));
        self.paths.asked = if over_walls { Asked::Walls } else { Asked::Nothing };
        let reached = self.path_reaches(index, ends, bounds, REACH_EXPANSIONS);
        assert!(self.paths.asked == Asked::Own, "taken by the search");
        #[allow(clippy::cast_precision_loss, reason = "a small whole number")]
        let distance =
            if reached { crate::routes::tile_distance(ends.1, ends.0) as f32 } else { UNREACHED };
        assert!(bounds.0 <= ends.0.0 && ends.0.0 <= bounds.2, "the start in the box");
        assert!(distance >= 0.0, "a distance");
        distance
    }

    /// A tile's centre with the ground's height there into `point`, true
    /// (`EEMap::TileCentrePosition_0051200b`: `x + 0.5`, `y + 0.5`, then the height at them);
    /// off the map, false with `point` left as the caller had it.
    pub(crate) fn tile_centre(&self, (x, y): (i32, i32), point: &mut [f32; 3]) -> bool {
        if self.map_tile((x, y)).is_none() {
            return false;
        }
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
        let z = self.map().height_at(cx, cy).unwrap_or(0.0);
        assert!(cx > 0.0 && cy > 0.0, "a centre on the map");
        assert!(z.is_finite(), "a height");
        *point = [cx, cy, z];
        true
    }

    /// [`World::tile_centre`] into a zeroed point, as `FUN_006092f3` zeroes `local_20` and
    /// `local_38` before asking: the origin off the map.
    fn centre(&self, tile: (i32, i32)) -> [f32; 3] {
        let mut point = [0.0; 3];
        let on_map = self.tile_centre(tile, &mut point);
        assert!(on_map || point == [0.0; 3], "untouched off the map");
        assert!(!on_map || point[0] > 0.0, "a centre on the map");
        point
    }

    /// The reach test (`FUN_006092f3`) of transport `host`'s class for its passenger `occupant`
    /// toward `point`: in the water point's area, the passenger set on the shore tile (on the
    /// transport's own tile for land transports and the Fortress) must path to the point with
    /// its distance squared below the reach squared; across areas, the squared distance from
    /// the transport (or, with `from_water`, from the water point's centre) to the shore tile's
    /// centre must be below it, and that plus the path's squared distance too.
    pub(crate) fn unload_reach(
        &mut self,
        (host, from_water): (u32, bool),
        occupant: u32,
        (water, shore, point): ((i32, i32), (i32, i32), (i32, i32)),
    ) -> bool {
        let transport = self.units()[crate::map::index(host)];
        let class = self.class_of(&transport);
        let (unit_class, range) = (class.unit_class, class.unload_range);
        let reach = range * range;
        let start = if self.record_at(water) == self.record_at(point) {
            if FROM_OWN_TILE.contains(&unit_class) {
                let (x, y) = self.anchor(&transport);
                (i32::try_from(x).expect("small map"), i32::try_from(y).expect("small map"))
            } else {
                shore
            }
        } else {
            shore
        };
        let across = if self.record_at(water) == self.record_at(point) {
            None
        } else {
            let to = self.centre(shore);
            let from = if from_water {
                self.centre(water)
            } else {
                [transport.x, transport.y, transport.z]
            };
            let (dx, dy, dz) = (
                X87::load(from[0]) - to[0],
                X87::load(from[1]) - to[1],
                X87::load(from[2]) - to[2],
            );
            let squared =
                if from_water { dz * dz + dy * dy + dx * dx } else { dx * dx + dy * dy + dz * dz };
            let squared = squared.store();
            if squared >= reach {
                return false;
            }
            Some(squared)
        };
        // The distance is asked twice (the walls flag passed both times), and the product stored.
        // A siege tower (objects 0x67 and 0x134) sets its passengers down past a wall.
        let over = crate::transport::SIEGE_TOWERS.contains(&transport.class);
        let first = self.path_distance(occupant, (start, point), over);
        let second = self.path_distance(occupant, (start, point), over);
        let path = (X87::load(second) * first).store();
        let total = across.map_or(X87::load(path), |a| X87::load(a) + path);
        assert!(reach >= 0.0, "a square");
        assert!(path >= 0.0, "a square");
        total < reach
    }

    /// The naval transport's slot 57 (00607410) for transport `host` unloading at `point`, the
    /// shore tile kept from before in `shore`: the water point, the shore tile and the unload
    /// point.
    pub(crate) fn naval_approach(
        &mut self,
        host: u32,
        point: (i32, i32),
        shore: (i32, i32),
    ) -> Approach {
        let transport = self.units()[crate::map::index(host)];
        let range = self.class_of(&transport).unload_range;
        let reach = range * range;
        let (x, y) = self.anchor(&transport);
        let own = (i32::try_from(x).expect("small map"), i32::try_from(y).expect("small map"));
        let water = self.passenger_side(&transport, (own, point, point, true));
        let shore = self.shore_tile_near(&transport, water, point, shore);
        let occupant = self.first_occupant(transport.id);
        let ends = (water, shore, point);
        if squared(water, point) < reach {
            let first = occupant.is_some_and(|o| self.unload_reach((host, true), o, ends));
            if first {
                // The test is asked twice, the second time of the occupant list's begin.
                let again = occupant.is_some_and(|o| self.unload_reach((host, true), o, ends));
                let point = if again { point } else { shore };
                return Approach { water, shore, point };
            }
        }
        let mut line = [(0i32, 0i32); LINE_MAX as usize];
        let length = shore.0.abs_diff(point.0).max(shore.1.abs_diff(point.1));
        let count = if rts_engine::tile_line::tiles_max(length) <= LINE_MAX {
            rts_engine::tile_line::tile_line(shore, point, true, false, &mut line)
        } else {
            0
        };
        let tiles = &line[..crate::map::index(count)];
        let mut accepted = 0u32;
        for &tile in tiles {
            if squared(water, tile) > reach || self.map_tile(tile).is_none() {
                break;
            }
            if self.blocks(&transport, tile) {
                break;
            }
            let walks =
                occupant.is_some_and(|o| self.unload_reach((host, true), o, (water, shore, tile)));
            if !walks {
                break;
            }
            accepted += 1;
        }
        // The last tile accepted; the line's first when none was.
        let at = crate::map::index(accepted.saturating_sub(1));
        let unload = if tiles.is_empty() { shore } else { tiles[at] };
        assert!(accepted <= count, "within the line");
        assert!(count <= LINE_MAX, "a bounded line");
        Approach { water, shore, point: unload }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::command::{Action, Command};
    use crate::transport::Ferry;
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec;

    /// Submits player 1's `action`; a load's passenger is selected, as its sender has it.
    fn order(world: &mut World<'_>, sequence: u32, action: Action) {
        let tick = world.tick();
        if let Action::Load { unit, .. } = action {
            world.order_select(1, unit, true);
        }
        world.submit(Command { tick, player: 1, sequence, action }).unwrap();
    }

    /// A ship (unloading within 4 tiles) on a sea west of `x = 20` carries two fighters and is
    /// ordered to unload at land tile (24, 30). Read from 00607410: the water point is the
    /// shore water tile nearest the point (`FUN_00609c7b`: (19, 30), 25 away), the shore tile
    /// the land beside it nearest the point ((20, 30)); 25 is not within the reach squared of
    /// 16, so the unload point walks the line from (20, 30) toward the point while within 16
    /// of the water point and reachable: (23, 30). Ordered again to (21, 30), whose water point is
    /// within reach, the point stays; the ship unloads its passengers round it from where it
    /// can sail, and the run is the same twice.
    #[test]
    fn a_ship_unloads_from_its_shore_approach() {
        let mut runs = vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::sized(32);
            let mut ship = fixture.classes[1];
            ship.unit_class = crate::transport::KINDS[2];
            (ship.transport_capacity, ship.load_range, ship.unload_range) = (4, 3.0, 4.0);
            (ship.attack, ship.combat_type, ship.hit_points) = (0.0, None, 100);
            ship.passes = [false; crate::map::TILE_CLASS_COUNT];
            ship.passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = true;
            fixture.classes.push(ship);
            fixture.classes[1].fits[2] = true;
            fixture.classes[1].passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
            fixture.classes[1].population = 1;
            fixture.classes[1].inner_collision_sphere = 0.5;
            fixture.classes[1].path_obstacle = true;
            let mut world = fixture.world(3);
            let side = world.map().side();
            for x in 0..20 {
                for y in 0..side {
                    world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
                }
            }
            world.analyze_map();
            let ship = world.spawn(1, 5, 12.5, 24.5, None).unwrap();
            let first = world.spawn(1, 1, 24.5, 24.5, None).unwrap();
            let second = world.spawn(1, 1, 25.5, 26.5, None).unwrap();
            order(&mut world, 0, Action::Load { unit: first, transport: ship });
            order(&mut world, 1, Action::Load { unit: second, transport: ship });
            for _ in 0..600 {
                world.step();
            }
            assert_eq!(world.aboard(ship), (2, 2), "both aboard");
            order(&mut world, 2, Action::Unload { transport: ship, x: 24, y: 30 });
            world.step();
            let carrier = *world.unit(ship).unwrap();
            let index = world.index_of(ship).unwrap();
            let approach = world.unload_point(index, (24, 30));
            assert_eq!((approach.water, approach.shore), ((19, 30), (20, 30)), "its two points");
            assert_eq!(carrier.ferry, Ferry::Unloading { x: 23, y: 30 }, "the line's last tile");
            // Two tiles from the shore the water point (19, 30) is within reach: the point stays.
            order(&mut world, 3, Action::Unload { transport: ship, x: 21, y: 30 });
            world.step();
            let carrier = *world.unit(ship).unwrap();
            let approach = world.unload_point(index, (21, 30));
            assert_eq!((approach.water, approach.shore), ((19, 30), (20, 30)), "the same two");
            assert_eq!(carrier.ferry, Ferry::Unloading { x: 21, y: 30 }, "the point itself");
            for _ in 0..900 {
                world.step();
            }
            assert_eq!(world.aboard(ship), (0, 0), "both set down");
            for rider in [first, second] {
                let unit = world.unit(rider).unwrap();
                assert!(unit.x >= 20.0, "on land");
                assert!((unit.x - 21.5).abs() <= 5.0 && (unit.y - 30.5).abs() <= 5.0, "near");
            }
            runs.push(world.checksum());
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// The question a person's click asks before an unload is sent. A loaded ship stands on a
    /// shoal, shallows in the open sea with no dry tile. Such an area lists no shore tiles
    /// (`FUN_00609869` asks its slot 12), so an unload at the shoal's own shallows, which
    /// slot 61 accepts, finds no water point and leaves (0, 0): the original stops there. With a
    /// dry tile in the shoal its shallows are listed and one is taken. Deep water is refused by
    /// slot 61, and an empty ship's order takes no point, so neither is held back. Asking
    /// changes nothing.
    #[test]
    fn an_unload_on_a_bare_shoal_finds_no_water() {
        use crate::map::{TILE_CLASS_COUNT, TILE_CLASS_DEEP_WATER};
        for dry in [false, true] {
            let mut fixture = Fixture::sized(32);
            let mut ship = fixture.classes[1];
            ship.unit_class = crate::transport::KINDS[2];
            (ship.transport_capacity, ship.load_range, ship.unload_range) = (4, 3.0, 4.0);
            (ship.attack, ship.combat_type, ship.hit_points) = (0.0, None, 100);
            ship.passes = [false; TILE_CLASS_COUNT];
            ship.passes[usize::from(TILE_CLASS_DEEP_WATER)] = true;
            ship.passes[usize::from(super::SHALLOWS)] = true;
            fixture.classes.push(ship);
            fixture.classes[1].fits[2] = true;
            fixture.classes[1].passes[usize::from(TILE_CLASS_DEEP_WATER)] = false;
            fixture.classes[1].passes[usize::from(super::SHALLOWS)] = true;
            fixture.classes[1].population = 1;
            let mut world = fixture.world(3);
            let side = world.map().side();
            for (x, y) in (0..side).flat_map(|x| (0..side).map(move |y| (x, y))) {
                let shoal = (28..36).contains(&x) && (28..36).contains(&y);
                let class = if shoal { super::SHALLOWS } else { TILE_CLASS_DEEP_WATER };
                world.map_mut().set_class(x, y, class);
            }
            if dry {
                world.map_mut().set_class(35, 35, 0);
            }
            world.analyze_map();
            let ship = world.spawn(1, 5, 31.5, 31.5, None).unwrap();
            let rider = world.spawn(1, 1, 33.5, 31.5, None).unwrap();
            assert!(!world.unload_finds_no_water(ship, (30, 30)), "an empty ship");
            order(&mut world, 0, Action::Load { unit: rider, transport: ship });
            for _ in 0..600 {
                world.step();
            }
            assert_eq!(world.aboard(ship), (1, 1), "aboard");
            let before = world.checksum();
            assert_eq!(world.unload_finds_no_water(ship, (30, 30)), !dry, "dry tile: {dry}");
            assert!(!world.unload_finds_no_water(ship, (20, 30)), "deep water is refused before");
            assert!(!world.unload_finds_no_water(rider, (30, 30)), "no ship");
            assert_eq!(world.checksum(), before, "only asked");
        }
    }

    /// A loaded ship upgraded with an unload goal behind a move or auto waypoints asks the goal's point again for
    /// its new class (`EEComplexUnit::CopyFrom` 005e979b): the goal held the line's last tile
    /// within the old class's reach of 4, (23, 30), and the new class reaches 3, so the
    /// line ends at (22, 30), at most 9 squared from the water point (19, 30). An empty ship's goal
    /// stays as it was.
    #[test]
    fn an_upgraded_ship_asks_its_unload_goal_again() {
        for (loaded, routed) in [(true, false), (true, true), (false, false)] {
            let mut fixture = Fixture::sized(32);
            let mut ship = fixture.classes[1];
            ship.unit_class = crate::transport::KINDS[2];
            (ship.transport_capacity, ship.load_range, ship.unload_range) = (4, 3.0, 4.0);
            (ship.attack, ship.combat_type, ship.hit_points) = (0.0, None, 100);
            ship.passes = [false; crate::map::TILE_CLASS_COUNT];
            ship.passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = true;
            fixture.classes.push(ship);
            ship.unload_range = 3.0;
            fixture.classes.push(ship);
            fixture.classes[1].fits[2] = true;
            fixture.classes[1].passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
            fixture.classes[1].population = 1;
            let mut world = fixture.world(3);
            let side = world.map().side();
            for (x, y) in (0..20).flat_map(|x| (0..side).map(move |y| (x, y))) {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
            world.analyze_map();
            let ship = world.spawn(1, 5, 12.5, 24.5, None).unwrap();
            if loaded {
                let rider = world.spawn(1, 1, 24.5, 24.5, None).unwrap();
                order(&mut world, 0, Action::Load { unit: rider, transport: ship });
                for _ in 0..600 {
                    world.step();
                }
                assert_eq!(world.aboard(ship), (1, 1), "aboard");
            }
            let index = world.index_of(ship).unwrap();
            let ends = super::UnloadEnds::new((19, 30), (20, 30));
            let target = crate::behavior::Target::Unload { x: 23, y: 30, ends };
            let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
            if routed {
                world.unit_mut(index).goal = goal;
                crate::routes::put_behind_waypoint(world.unit_mut(index), (12, 26));
            } else {
                // It waits behind a move.
                let there = crate::behavior::Target::location(12, 26);
                world.unit_mut(index).goal = crate::behavior::Goal { target: there, ..goal };
                world.goal_push_back(index, goal, None);
            }
            world.convert_units(1, 5, 6);
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(unit.class, 6, "upgraded");
            let kept = if routed { unit.order_goal() } else { world.goals_queued(&unit)[0] };
            let crate::behavior::Target::Unload { x, y, .. } = kept.target else {
                panic!("{kept:?}")
            };
            assert_eq!((x, y), if loaded { (22, 30) } else { (23, 30) }, "loaded: {loaded}");
            assert!(!routed || unit.chain.routed(&kept.target), "the way there is kept");
        }
    }

    /// `EEMap::TileCentrePosition_0051200b`: a tile of the map writes its centre at the
    /// ground's height and answers true; a tile off the map answers false and leaves the
    /// caller's point as it was, not the origin.
    #[test]
    fn a_tile_centre_off_the_map_leaves_the_point() {
        let mut fixture = Fixture::sized(16);
        let world = fixture.world(3);
        assert_eq!(world.map().side(), 32, "tiles 0 to 31");
        let mut point = [7.0, 8.0, 9.0];
        assert!(world.tile_centre((16, 17), &mut point));
        let height = world.map().height_at(16.5, 17.5).unwrap();
        assert_eq!(point, [16.5, 17.5, height]);
        let mut point = [7.0, 8.0, 9.0];
        assert!(!world.tile_centre((32, 4), &mut point));
        assert!(!world.tile_centre((-1, 4), &mut point));
        assert_eq!(point, [7.0, 8.0, 9.0], "untouched");
        assert_eq!(world.centre((40, 40)), [0.0; 3], "a zeroed point stays the origin");
    }

    /// `EEAIBPGModifierWallsDoNotBlock` (00413f4b): a wall (unit set 9) across the box keeps a
    /// passenger from the far side, so its distance is 10000, but not the siege towers' search,
    /// which passes wall pieces; a building there still stops it.
    #[test]
    fn a_siege_towers_search_passes_walls_only() {
        for wall in [true, false] {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            (fixture.classes[3].blocks, fixture.classes[3].unit_class) = (true, 2);
            fixture.sets = vec![[0u64; crate::effects::SET_WORDS]; 10];
            fixture.sets[9][0] = u64::from(wall) << 3;
            let mut world = fixture.world(3);
            let man = world.spawn(1, 1, 28.5, 32.5, None).unwrap();
            for y in 26u8..40 {
                world.spawn(2, 3, 32.5, f32::from(y) + 0.5, None).unwrap();
            }
            world.count_blockers();
            let man = world.index_of(man).unwrap();
            let ends = ((30, 32), (34, 32));
            assert!((world.path_distance(man, ends, false) - 10_000.0).abs() < 0.5, "no way round");
            let over = world.path_distance(man, ends, true);
            let expected = if wall { 4.0 } else { 10_000.0 };
            assert!((over - expected).abs() < 0.5, "{over} over {wall}");
        }
    }

    /// 00635924 asks whether the path's first point is the point itself: on a blocked tile a
    /// passenger already there is 0 tiles away, so a transport over it still sets him down, and
    /// one beside it, where the search ends, is as far as one with no path (10000).
    #[test]
    fn a_blocked_point_is_reached_only_from_itself() {
        for blocked in [true, false] {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            (fixture.classes[3].blocks, fixture.classes[3].unit_class) = (true, 2);
            let mut world = fixture.world(3);
            let man = world.spawn(1, 1, 28.5, 32.5, None).unwrap();
            if blocked {
                world.spawn(2, 3, 34.5, 32.5, None).unwrap();
                world.count_blockers();
            }
            let man = world.index_of(man).unwrap();
            let mut away = |x: i32| world.path_distance(man, ((x, 32), (34, 32)), false);
            assert_eq!(away(34).to_bits(), 0.0f32.to_bits(), "there already, {blocked}");
            let beside = if blocked { 10_000.0f32 } else { 1.0 };
            assert_eq!(away(33).to_bits(), beside.to_bits(), "a tile away, {blocked}");
        }
    }

    /// 00635924 asks for its path with mode 11, which gives no class the sea's prices: a
    /// passenger that also crosses deep water (a hovercraft) is two tiles from the transport
    /// standing on the point. At sea prices the transport's own tile cost so much that the 16
    /// expansions went round it and it was out of reach (seed 92034, tick 10,266).
    #[test]
    fn a_sailing_passenger_reaches_the_tile_its_transport_stands_on() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].passes = [true; rts_engine::map::TILE_CLASS_COUNT];
        (fixture.classes[3].unit_class, fixture.classes[3].path_obstacle) = (0x12, true);
        let mut world = fixture.world(3);
        let man = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        world.spawn(1, 3, 28.5, 28.5, None).unwrap();
        world.count_blockers();
        let man = world.index_of(man).unwrap();
        let away = world.path_distance(man, ((30, 30), (28, 28)), false);
        assert_eq!(away.to_bits(), 2.0f32.to_bits(), "two tiles off, its distance truncated");
    }
}

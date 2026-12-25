//! Worker places and waiting spots (`notes/citizens.md` 6.3 and 6.4).
//!
//! Each player counts, per resource, the citizens holding a worker place on it
//! (`player+0x9a8`). A resource has as many places as the tiles of the ring around its
//! footprint allow: two a side tile and one a corner, less one per object that does not let a
//! citizen pass and per tile off the map, at most the game rule's six; a Farm has one. A citizen
//! that finds no free place waits on a spot of the second ring until a citizen working there
//! gives its place up and wakes it.
//!
//! The objects on a tile are its live list's (`World::listed_on`), each asked as the original
//! asks it, not the map's blocker counts, which are taken once a tick and leave gates out.

use super::{Mode, Target, citizen};
use crate::units::Unit;
use crate::world::World;

/// Worker counts the world keeps at once: one per resource a player works, so at most one per
/// citizen holding a place. With the table full the game stops.
pub const PLACES_MAX: usize = 2048;
/// The most citizens of one player on one resource (`DAT_00917bb8+0x278`: `dbworld` row 22's
/// integer, 6 in the user's install).
pub const WORKERS_PER_RESOURCE_MAX: u32 = 6;
/// The tiles of one ring around a footprint at most: four sides of up to 16 + 2 · 64 tiles,
/// and the corners.
pub(crate) const RING_TILES_MAX: usize = 4 * (16 + 2 * 64) + 4;
/// Units on the second ring's tiles' lists that the waking search considers at most **[port: the
/// original's vector grows]**.
const WAITERS_MAX: usize = 2048;
/// What stands on a waiting tile and is no unit of the table: a projectile, a patrol's point.
const NOBODY: u32 = u32::MAX;
/// A waiting spot is only taken farther than this from the resource's centre, squared
/// (`DAT_00831b78`).
pub(crate) const NEAR_SQUARED: f32 = 36.0;
/// A citizen may wait on its own tile within this squared distance of the resource
/// (`DAT_00831b74`).
const WAIT_HERE_SQUARED: f32 = 16.0;
/// The Farm's object, which has one place, and the forest animals' family, which takes none.
const FARM: u16 = crate::units::FARM;
pub(crate) const ANIMAL_FAMILY: i32 = 17;
pub(crate) const FISH_FAMILY: i32 = 18;
/// The unit classes that never count on a tile here: citizens and fishing boats (`+0x4b4`).
const UNCOUNTED_CLASSES: [i32; 2] = [6, 22];

const _: () = assert!(WORKERS_PER_RESOURCE_MAX > 0 && WORKERS_PER_RESOURCE_MAX < 256);
const _: () = assert!(PLACES_MAX < u16::MAX as usize);

/// The count of the citizens, of every player together, holding a place on one resource.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub resource: u32,
    pub count: u16,
}

/// The worker counts of every resource, `count` entries in use: one map for the whole game
/// (`DAT_00918300+0x9a8`, whoever asks), so other players' gatherers fill a mine too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Places {
    pub(crate) entries: [Place; PLACES_MAX],
    pub(crate) count: u32,
}

impl Places {
    /// What decides later play (`crate::world::fields`): the counts as a map looked up by
    /// resource, in no particular order (a load counts them afresh in unit order).
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Places { entries, count } = self;
        let used = &entries[..crate::map::index(*count)];
        let set = crate::digest::unordered(used.iter());
        assert!(used.len() <= PLACES_MAX, "a bounded table");
        assert_eq!(set.0, *count, "every count");
        set
    }

    pub(crate) const EMPTY: Places =
        Places { entries: [Place { resource: 0, count: 0 }; PLACES_MAX], count: 0 };
}

/// The tiles of a ring around a footprint, in the original's order: the side tiles
/// (`FUN_00630b90`: left and right of each row, then above and below each column), then the
/// corners (`FUN_00631236`). Coordinates may lie off the map.
pub(crate) struct Ring {
    pub(crate) tiles: [(i32, i32); RING_TILES_MAX],
    pub(crate) sides: u32,
    pub(crate) count: u32,
}

impl Ring {
    pub(crate) fn new() -> Ring {
        let ring = Ring { tiles: [(0, 0); RING_TILES_MAX], sides: 0, count: 0 };
        assert!(ring.tiles().is_empty(), "a new ring holds no tile");
        assert_eq!(ring.sides, ring.count);
        ring
    }

    pub(crate) fn tiles(&self) -> &[(i32, i32)] {
        assert!(self.sides <= self.count);
        assert!(crate::map::index(self.count) <= RING_TILES_MAX);
        &self.tiles[..crate::map::index(self.count)]
    }

    fn push(&mut self, tile: (i32, i32)) {
        assert!(crate::map::index(self.count) < RING_TILES_MAX, "a ring fits");
        self.tiles[crate::map::index(self.count)] = tile;
        self.count += 1;
        assert!(self.count >= 1);
    }
}

/// Where a unit off the map stands in the original (`DAT_0082c730`).
const OFF_MAP: f32 = -10_000.0;

/// Where `citizen` looks for work from: where it stands, or off the map (a passenger, or one a
/// garrison takes) the far point `TakeUnitOffMap_005ef8a8` sets (005f033a) before Idle's entry
/// brings its next gather goal up, where the port leaves it at its container. So far off, any
/// waiting spot is nearer the resource than it is, and it never takes a place.
pub(crate) fn gathers_from_point(citizen: &Unit) -> (f32, f32) {
    let point = if citizen.held { (OFF_MAP, OFF_MAP) } else { (citizen.x, citizen.y) };
    assert!(citizen.held || point.0 >= 0.0, "on the map");
    assert!(citizen.held || point.1 >= 0.0, "on the map");
    point
}

/// The tile a waiting spot lies on: its point floored, as the original floors positions.
pub(crate) fn spot_tile((x, y): (f32, f32)) -> (u32, u32) {
    let tile = (super::approach::floor(x), super::approach::floor(y));
    assert!(tile.0 >= 0 && tile.1 >= 0, "a spot on the map");
    assert!(tile.0 < 1024 && tile.1 < 1024, "a spot on the map");
    (tile.0.unsigned_abs(), tile.1.unsigned_abs())
}

impl World<'_> {
    /// The ring of tiles around the `size`-square footprint whose low corner is `(x, y)`. With
    /// `walls`, a corner is left out when both ring tiles beside it hold a wall
    /// (`BothTilesHoldWalls_006310f1`, class `+0x612`).
    pub(crate) fn ring(&self, corner: (i32, i32), size: i32, walls: bool, ring: &mut Ring) {
        assert!((1..=16 + 2 * 64).contains(&size), "a bounded footprint");
        self.block_ring(corner, (size, size), walls, ring);
        assert_eq!(ring.sides, u32::try_from(4 * size).expect("small"), "four sides");
    }

    /// `EEGetBlockRing` (00630c57): the ring round the block `width` by `height` tiles whose
    /// low corner is `(x, y)`, the side tiles row by row (left and right) then column by column
    /// (below and above), then the corners, each left out with `walls` when both ring tiles
    /// beside it hold a wall.
    pub(crate) fn block_ring(
        &self,
        (x, y): (i32, i32),
        (width, height): (i32, i32),
        walls: bool,
        ring: &mut Ring,
    ) {
        assert!(width >= 1 && height >= 1, "a block");
        assert!(
            crate::map::index(u32::try_from(2 * (width + height) + 4).expect("positive"))
                <= RING_TILES_MAX,
            "a ring that fits"
        );
        assert!(x.abs() < 1 << 20 && y.abs() < 1 << 20, "a tile near the map");
        ring.count = 0;
        for row in y..y + height {
            ring.push((x - 1, row));
            ring.push((x + width, row));
        }
        for column in x..x + width {
            ring.push((column, y - 1));
            ring.push((column, y + height));
        }
        ring.sides = ring.count;
        let (left, right, low, high) = (x - 1, x + width, y - 1, y + height);
        let corners = [
            ((left, low), (left, y), (x, low)),
            // The original tests this corner's second tile at row `height + 1`, not
            // `y + height` (`EEGetBlockRing` 00630c57, `EEGetRingCorners` 00631236).
            ((left, high), (left, high - 1), (x, height + 1)),
            ((right, low), (right, y), (right - 1, low)),
            ((right, high), (right - 1, high), (right, high - 1)),
        ];
        for (corner, first, second) in corners {
            if !(walls && self.wall_at(first) && self.wall_at(second)) {
                ring.push(corner);
            }
        }
        assert_eq!(ring.sides, u32::try_from(2 * (width + height)).expect("small"), "the sides");
        assert!(ring.count <= ring.sides + 4);
    }

    /// The tiles round a unit (class slot 17, `GetSurroundingTiles`, here with the flag that
    /// keeps every corner): the ring round its footprint (`EEUnitClass` 00620a1c), but an
    /// Airport's (object 0x42, `EEUCBuilding` 00601041) round its four footprints along the
    /// runway (`FacingTowardMapCentre_00600e64`): from `y` to `y + 4n` (+y), `y − 3n` to
    /// `y + n` (−y), `x` to `x + 4n` (+x) or `x − 3n` to `x + n` (−x), `n` its side; the bounds
    /// are taken as floats and floored, which leaves whole numbers as they are. A gate's
    /// (`EEUCGate` 00602877) is the rings of its whole chain ([`World::gate_tiles`]).
    pub(crate) fn surrounding_tiles(&self, unit: &Unit, ring: &mut Ring) {
        use super::airports::layout::{EAST, NORTH, SOUTH, WEST};
        let (corner, size) = self.footprint(unit);
        if self.class_of(unit).unit_class == super::gates::GATE_CLASS {
            self.gate_tiles(unit, ring);
            return;
        }
        if unit.class != crate::runway_ground::AIRPORT {
            self.ring(corner, size, false, ring);
            return;
        }
        let ((x, y), n) = (corner, size);
        let (low, extent) = match self.runway(unit).1 {
            NORTH => ((x, y), (n, 4 * n)),
            SOUTH => ((x, y - 3 * n), (n, 4 * n)),
            EAST => ((x, y), (4 * n, n)),
            WEST => ((x - 3 * n, y), (4 * n, n)),
            _ => unreachable!("four layouts"),
        };
        self.block_ring(low, extent, false, ring);
        assert_eq!(ring.count, ring.sides + 4, "every corner");
        assert_eq!(ring.sides, u32::try_from(10 * n).expect("small"), "four footprints' ring");
    }

    /// `EEUCGate::GetSurroundingTiles` (00602877): the rings round every part of the gate's
    /// chain, from its head, that does not let a unit through, sorted by rising `y` and then
    /// falling `x` (00417aa4) with each tile once. A part lets one through (class slot 22,
    /// 00602d37) when it is no post and the head is not in Closed (15001): an open gate leaves
    /// the rings round its two posts, and a part in no chain none.
    fn gate_tiles(&self, unit: &Unit, ring: &mut Ring) {
        assert_eq!(self.class_of(unit).unit_class, super::gates::GATE_CLASS, "a gate");
        *ring = Ring::new();
        let Some(index) = self.index_of(unit.id) else { return };
        let head = self.chain_head(index);
        let closed = self.units()[crate::map::index(head)].action == super::gates::gate::CLOSED;
        let mut round = Ring::new();
        let mut part = Some(head);
        for _ in 0..crate::chains::CHAIN_MAX {
            let Some(at) = part else { break };
            if closed || self.gate_post(at) {
                let (corner, size) = self.footprint(&self.units()[crate::map::index(at)]);
                self.ring(corner, size, false, &mut round);
                for &tile in round.tiles() {
                    if !ring.tiles().contains(&tile) {
                        ring.push(tile);
                    }
                }
            }
            part = self.chain_next(at);
        }
        let count = crate::map::index(ring.count);
        ring.tiles[..count].sort_unstable_by_key(|(x, y)| (*y, -*x));
        ring.sides = ring.count;
        assert!(closed || ring.count < 1 << 8, "two posts' rings at most");
    }

    /// Whether the tile's list holds a wall (`BothTilesHoldWalls_006310f1`): a unit whose class
    /// has the wall flag (`+0x612`), anyone's, finished or not; no other building is one. It asks
    /// no hit points, so a piece replaced this tick still counts: it is killed, but on its tile
    /// until the tick's deletions, while the new one is on none yet (`crate::unit_swaps`). In a
    /// game of 2026-12-23 a Bronze wall came between a bowman's look and its corner tile so.
    fn wall_at(&self, tile: (i32, i32)) -> bool {
        let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return false };
        if self.map_tile(tile).is_none() {
            return false;
        }
        let mut listed = crate::lookup::tile_units();
        let count = self.listed_on((x, y), &mut listed);
        let units = self.units();
        let wall = listed[..count]
            .iter()
            .any(|at| self.is_wall_piece(units[crate::map::index(*at)].class));
        assert!(!wall || count > 0, "a listed unit");
        let wall = wall
            || self.unit_swaps.remaining().any(|old| {
                let ((low_x, low_y), side) = old.square;
                let covers =
                    (low_x..low_x + side).contains(&x) && (low_y..low_y + side).contains(&y);
                covers && self.is_wall_piece(old.class)
            });
        assert!(tile.0 > -(1 << 20) && tile.1 > -(1 << 20), "a tile near the map");
        wall
    }

    /// The map's tile at signed coordinates, `None` off the map.
    pub(crate) fn map_tile(&self, (x, y): (i32, i32)) -> Option<crate::map::Tile> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        let tile = self.map.tile(x, y)?;
        assert!(x < self.map.side() && y < self.map.side());
        assert!(tile.on_map, "only tiles of the map are returned");
        Some(tile)
    }

    /// The objects on `tile`'s list as it stands, citizens and fishing boats aside, that do not
    /// let `mover` pass (unit slot 18, [`World::lets_pass`]), as `OpenPositionAvailable`
    /// (00610f63..00610f96) counts them: units made, moved or killed earlier in the tick
    /// included, a gate's posts and closed doors too.
    fn obstacles(&self, tile: (i32, i32), mover: &Unit) -> u32 {
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on((tile.0.unsigned_abs(), tile.1.unsigned_abs()), &mut listed);
        let stops = |at: &&u32| {
            let unit = &self.units()[crate::map::index(**at)];
            !UNCOUNTED_CLASSES.contains(&self.class_of(unit).unit_class)
                && !self.lets_pass(unit, mover)
        };
        let count = listed[..on].iter().filter(stops).count();
        assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
        assert!(count <= on, "a part of the list");
        u32::try_from(count).expect("a bounded list")
    }

    /// Whether `tile`'s list leaves it to wait on (006367fd..006368d7): every object there but
    /// citizens and fishing boats lets `mover` pass and is no foundation still to begin (unit
    /// slot 22, byte `+0x345`), which lets a mover pass but nobody wait.
    fn waitable(&self, tile: (i32, i32), mover: &Unit) -> bool {
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on((tile.0.unsigned_abs(), tile.1.unsigned_abs()), &mut listed);
        let free = listed[..on].iter().all(|at| {
            let unit = &self.units()[crate::map::index(*at)];
            let class = self.class_of(unit);
            let begun = !crate::units::is_complex(class, unit.class)
                || !crate::sight::waiting_to_begin(unit);
            UNCOUNTED_CLASSES.contains(&class.unit_class) || (self.lets_pass(unit, mover) && begun)
        });
        assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
        assert!(free || on > 0, "something stands there");
        free
    }

    /// Where `citizen` fits on the tile (`FUN_0062bfca(u, class, x, y, 1, x, y, 1, &point)`,
    /// as `FindWaitingSpot` 0060fe7e and `CanUseThisTileAsWaitingArea` 0060fa29 call it): a tile
    /// of the map (`FUN_004039ac`) and a point of its offset table, measured from the tile
    /// itself as a footprint of one with the squared flag, that every object listed on it
    /// leaves room at (`World::room_on`). No terrain test: the waiting tiles are already those
    /// whose objects let the citizen pass.
    pub(crate) fn fits_on(&self, citizen: &Unit, tile: (i32, i32)) -> Option<(f32, f32)> {
        self.map_tile(tile)?;
        let point = self.room_on(citizen, (tile, 1), tile, true)?;
        assert!(super::approach::floor(point.0) == tile.0, "inside the tile");
        assert!(super::approach::floor(point.1) == tile.1, "inside the tile");
        Some(point)
    }

    /// The low corner and size of a unit's footprint. The corner is the tile the unit keeps
    /// (`+0x1c`, `+0x20`), which every reader asks (`EEGetSortedRingTiles` as 0062cf6a calls it,
    /// `GetSurroundingTiles` 00620a1c), so a flier off the map has the map's nearest tile
    /// (`FUN_0063854f`, `crate::off_map`), not the floor of where it is; and a unit of a file
    /// the tile written there (`Unit::kept_tile`).
    pub(crate) fn footprint(&self, unit: &Unit) -> ((i32, i32), i32) {
        let size = self.class_of(unit).tile_size.clamp(1, 16);
        let (x, y) = if unit.off_map.is_some() { unit.tile() } else { unit.corner(size) };
        let corner = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on"));
        assert!((1..=16).contains(&size));
        assert!(corner.0 >= 0 && corner.1 >= 0);
        (corner, i32::try_from(size).expect("small"))
    }

    /// The places a resource offers `citizen` (`OpenPositionAvailable` 00610e56, the part
    /// before the count): 1 on a Farm; otherwise two a side tile and one a corner of the ring
    /// around its footprint, less one per tile off the map and per object on a ring tile that
    /// stops the citizen, at most the game rule's six. The count is unsigned: less than nothing
    /// is more than six (`0061102e`, `cmp esi, [..+0x278]; jb`), so a resource with more objects
    /// about it than its ring has places offers six.
    pub(crate) fn places_on(&self, citizen: &Unit, resource: &Unit) -> u32 {
        if resource.class == FARM {
            return 1;
        }
        let (corner, size) = self.footprint(resource);
        let mut ring = Ring::new();
        self.ring(corner, size, true, &mut ring);
        let corners = ring.count - ring.sides;
        let mut places = ring.sides * 2 + corners;
        for &tile in ring.tiles() {
            places = places.wrapping_sub(match self.map_tile(tile) {
                Some(_) => self.obstacles(tile, citizen),
                None => 1,
            });
        }
        let places = places.min(WORKERS_PER_RESOURCE_MAX);
        assert!(places <= WORKERS_PER_RESOURCE_MAX);
        assert!(corners <= 4);
        places
    }

    /// Whether a worker place on `resource` is free for citizen `index`
    /// (`OpenPositionAvailable` 00610e56): every player's citizens on it, counted together, are
    /// below the places.
    pub(crate) fn open_position(&self, index: u32, resource: u32) -> bool {
        let Some(found) = self.unit(resource) else { return false };
        let citizen = self.units()[crate::map::index(index)];
        let count = self.workers(resource);
        let open = count < self.places_on(&citizen, found);
        assert!(!open || count < WORKERS_PER_RESOURCE_MAX);
        assert_eq!(found.id, resource);
        open
    }

    /// The count of citizens holding a place on `resource`, whoever's they are (`FUN_0052e5f7`,
    /// always on `DAT_00918300`).
    pub(crate) fn workers(&self, resource: u32) -> u32 {
        let used = &self.places.entries[..crate::map::index(self.places.count)];
        let count = used.iter().find(|p| p.resource == resource).map_or(0, |p| u32::from(p.count));
        assert!(crate::map::index(self.places.count) <= PLACES_MAX);
        assert!(count <= self.unit_count, "a place per citizen at most");
        count
    }

    /// Adds one to the count on the resource (`FUN_0052e772`). The game stops when the table is
    /// full and the resource has no entry yet.
    fn add_worker(&mut self, resource: u32) {
        let used = crate::map::index(self.places.count);
        if let Some(place) = self.places.entries[..used].iter_mut().find(|p| p.resource == resource)
        {
            place.count = place.count.saturating_add(1);
            assert!(place.count >= 1);
            return;
        }
        crate::room::place("resources worked at", used, PLACES_MAX);
        self.places.entries[used] = Place { resource, count: 1 };
        self.places.count += 1;
        assert!(crate::map::index(self.places.count) <= PLACES_MAX);
    }

    /// Takes one from the count on the resource, never below zero (`FUN_0052e0aa`);
    /// an entry at zero is dropped, which no reader can tell from a zero count.
    fn remove_worker(&mut self, resource: u32) {
        let used = crate::map::index(self.places.count);
        let Some(at) = self.places.entries[..used].iter().position(|p| p.resource == resource)
        else {
            return;
        };
        self.places.entries[at].count = self.places.entries[at].count.saturating_sub(1);
        if self.places.entries[at].count == 0 {
            self.places.entries[at] = self.places.entries[used - 1];
            self.places.count -= 1;
        }
        assert!(crate::map::index(self.places.count) < PLACES_MAX);
        assert!(self.places.count <= self.unit_count, "an entry per holding citizen at most");
    }

    /// Gives up citizen `index`'s place, if it holds one, without waking anyone; returns the
    /// resource it was on.
    pub(crate) fn release_place(&mut self, index: u32) -> Option<u32> {
        let unit = self.units()[crate::map::index(index)];
        let resource = unit.place?;
        self.remove_worker(resource);
        self.unit_mut(index).place = None;
        assert!(self.units()[crate::map::index(index)].place.is_none());
        assert!(self.workers(resource) < u32::from(u16::MAX), "a bounded count");
        assert_eq!(unit.place, Some(resource));
        Some(resource)
    }

    /// Takes a place on `resource` for a citizen that holds none.
    pub(crate) fn take_place(&mut self, index: u32, resource: u32) {
        assert!(self.units()[crate::map::index(index)].place.is_none(), "one place at most");
        self.add_worker(resource);
        self.unit_mut(index).place = Some(resource);
        assert!(self.workers(resource) >= 1, "counted");
    }

    /// `EEComplexUnit::SetWorkerPlace` (005f007a): give up the place held, if any, then take
    /// one on `resource`, if given. Giving one up on a resource still in the world, by a
    /// citizen in an action other than WaitForOpenPosition (`dying` stands for the Dying action
    /// the original's Kill has entered), wakes a citizen waiting on it (`FUN_00630e9c`), which
    /// draws once.
    pub(crate) fn set_worker_place(&mut self, index: u32, resource: Option<u32>, dying: bool) {
        let action = self.units()[crate::map::index(index)].action;
        assert!(index < self.unit_count, "a unit of the world");
        if let Some(old) = self.release_place(index) {
            let waking = dying || (action != 0 && action != citizen::WAIT_FOR_OPEN_POSITION);
            if waking && self.resource_listed(old) {
                self.wake_waiter(old);
            }
        }
        if let Some(resource) = resource {
            self.take_place(index, resource);
        }
        assert!(resource.is_some() || self.units()[crate::map::index(index)].place.is_none());
        assert!(self.units()[crate::map::index(index)].place.is_none_or(|p| Some(p) == resource));
    }

    /// The tiles a citizen may wait on around a resource (`FUN_00636734`): the ring around its
    /// footprint grown by one tile, corners between walls left out, the corners first (inserted
    /// before the sides, 006367da), which decides equally near tiles; keeping the tiles on the
    /// map that hold nothing but citizens, fishing boats and begun objects that let the mover
    /// pass. The mover is the resource's own complex unit (`resource+0x30`, 0063689d), not the
    /// citizen: none for a tree, a mine or a bush.
    pub(crate) fn waiting_tiles(&self, resource: &Unit, ring: &mut Ring) {
        let ((x, y), size) = self.footprint(resource);
        let mut all = Ring::new();
        self.ring((x - 1, y - 1), size + 2, true, &mut all);
        let mut mover = *resource;
        if !crate::units::is_complex(self.class_of(resource), resource.class) {
            mover.id = crate::free_spot::NO_MOVER;
        }
        ring.count = 0;
        let (sides, corners) = all.tiles().split_at(crate::map::index(all.sides));
        for &tile in corners.iter().chain(sides) {
            if self.map_tile(tile).is_some() && self.waitable(tile, &mover) {
                ring.push(tile);
            }
        }
        ring.sides = ring.count;
        assert!(ring.count <= all.count);
        assert!(ring.tiles().iter().all(|t| self.map_tile(*t).is_some()), "on the map");
    }

    /// A waiting spot for citizen `index`'s gather goal (`FindWaitingSpot` 0060fe7e, read in
    /// the disassembly): the resource's waiting tiles (`FUN_00636734`), sorted by the library's
    /// `std::sort` farthest first from the citizen's position to each tile's corner (the
    /// comparator `FUN_0060f5ea`: `FUN_005e045c`'s squared distance stored to `f32`, greater
    /// first), are taken from the back, so nearest first. A tile is tried at once when its
    /// sub-sector is the resource's (`GetSubsectorAtTile_0042c52f`), when it is the citizen's
    /// own tile, or when its sub-sector neighbours the resource's (`FUN_0041e7c3` on the
    /// resource's sub-sector's list `+0x30`) with a path kind (`+0x54`) the citizen's class
    /// allows (class slot 10, `BuildTileAllowanceTable` 0061e60c); tried, the spot is the first
    /// the citizen fits on (`FUN_0062bfca`). Every other tile waits, in that order, for a second
    /// pass that tries them all. The spot is the point `FUN_0062bfca` finds, with the tile's
    /// lowest corner (`RTSTile+0x10`) as its height. A citizen off the map looks from -10000
    /// ([`gathers_from_point`]).
    pub(crate) fn find_waiting_spot(&self, index: u32) -> Option<(f32, f32, f32)> {
        let citizen = self.units()[crate::map::index(index)];
        let Target::Gather { resource: Some(id), .. } = citizen.goal.target else { return None };
        let resource = *self.unit(id)?;
        let mut ring = Ring::new();
        self.waiting_tiles(&resource, &mut ring);
        let mut keyed = [(0.0f32, (0i32, 0i32)); RING_TILES_MAX];
        let count = crate::map::index(ring.count);
        let from = gathers_from_point(&citizen);
        for (slot, &tile) in keyed.iter_mut().zip(ring.tiles()) {
            #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
            let corner = (tile.0 as f32, tile.1 as f32);
            let dy = crate::scalar::X87::load(from.1) - corner.1;
            let dx = crate::scalar::X87::load(from.0) - corner.0;
            *slot = ((dy * dy + dx * dx).store(), tile);
        }
        let greater = |a: &(f32, (i32, i32)), b: &(f32, (i32, i32))| a.0 > b.0;
        crate::stl_sort::sort(&mut keyed[..count], &greater);
        let home = self.sub_sector_at(self.anchor(&resource));
        // Off the map it is on none of the tiles.
        let own = (super::approach::floor(from.0), super::approach::floor(from.1));
        let mut waiting = Ring::new();
        let mut spot = None;
        for &(_, tile) in keyed[..count].iter().rev() {
            if self.tried_first(&citizen, home, own, tile) {
                if let Some(point) = self.fits_on(&citizen, tile) {
                    spot = Some((tile, point));
                    break;
                }
            } else {
                waiting.push(tile);
            }
        }
        let fallback =
            || waiting.tiles().iter().find_map(|&t| self.fits_on(&citizen, t).map(|p| (t, p)));
        let (tile, point) = spot.or_else(fallback)?;
        #[allow(clippy::cast_sign_loss, reason = "a tile of the map")]
        let height = self.map.lowest(tile.0 as u32, tile.1 as u32);
        assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
        assert!(super::approach::floor(point.0) == tile.0, "the point lies on its tile");
        assert_eq!(resource.id, id);
        Some((point.0, point.1, height))
    }

    /// Whether `FindWaitingSpot`'s first pass tries waiting tile `tile` at once: in the
    /// resource's sub-sector `home`, the citizen's own tile `own`, or in a sub-sector beside
    /// `home` of a path kind the citizen may enter.
    #[allow(clippy::cast_sign_loss, reason = "a waiting tile lies on the map")]
    fn tried_first(&self, citizen: &Unit, home: u16, own: (i32, i32), tile: (i32, i32)) -> bool {
        assert!(tile.0 >= 0 && tile.1 >= 0, "a waiting tile lies on the map");
        let region = self.sub_sector_at((tile.0 as u32, tile.1 as u32));
        if region == home || tile == own {
            return true;
        }
        let Some(beside) = self.graph.get(home).filter(|h| h.neighbours().contains(&region)) else {
            return false;
        };
        let gate_family = self.rules.catalog.in_set(crate::routes::GATE_SET, citizen.class);
        let kinds = crate::routes::allowance(self.kind(citizen.owner, citizen.class), gate_family);
        let kind = self.graph.get(region).map_or(0, |r| r.kind);
        let allowed = kinds.get(usize::from(kind)).copied().unwrap_or(false);
        assert!(beside.neighbours().contains(&region), "a neighbour");
        assert!(region != home, "another sub-sector");
        allowed
    }

    /// CanUseThisTileAsWaitingArea (`FUN_0060fa29`): the resource is within four tiles
    /// (squared), the citizen's tile is one of its waiting tiles, and the citizen fits there.
    pub(crate) fn can_wait_here(&self, index: u32, resource: u32) -> bool {
        let citizen = self.units()[crate::map::index(index)];
        let Some(found) = self.unit(resource).copied() else { return false };
        // `DistanceToUnit_00489d06`: a mine or a tree is measured at its tile's corner.
        if self.distance_to_unit(&citizen, &found) > WAIT_HERE_SQUARED {
            return false;
        }
        let (x, y) = citizen.tile();
        let here = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on"));
        let mut ring = Ring::new();
        self.waiting_tiles(&found, &mut ring);
        let can = ring.tiles().contains(&here) && self.fits_on(&citizen, here).is_some();
        assert!(!can || self.map_tile(here).is_some());
        assert_eq!(found.id, resource);
        can
    }

    /// Whether resource `id` is still valid (`+0x2b`, which `SetWorkerPlace` 005f007a asks
    /// before it wakes anyone): its deletion at the end of the tick it ran out in clears it
    /// (`DeleteQueuedUnits` 0055f947, then `RTSUnit::Invalidate` 00628b8e). The citizens still
    /// holding places on it wake nobody, with no draw.
    fn resource_listed(&self, id: u32) -> bool {
        let found = self.index_of(id).map(|at| &self.units()[crate::map::index(at)]);
        let listed = found.is_some_and(|unit| !unit.deleted);
        assert!(!listed || found.is_some(), "only a unit of the table");
        assert!(found.is_none_or(|unit| unit.id == id), "the unit asked for");
        listed
    }

    /// The waking of a place on `resource` given up earlier ([`World::release_place`]) by a unit
    /// killed only now: nothing when it held none, or its resource is gone.
    pub(crate) fn wake_for(&mut self, resource: Option<u32>) {
        if let Some(old) = resource.filter(|old| self.resource_listed(*old)) {
            self.wake_waiter(old);
        }
    }

    /// Wakes a citizen waiting on `resource` ([`World::waiter_on`]): it enters MoveToResource,
    /// whose entry gives up the place it holds (`SetWorkerPlace` again), then takes one here. A
    /// waiter seldom holds one, since MoveToWaitingArea's entry gives it up (00610c6a) unless
    /// the goal is on a tree or no waiting tile is found; giving that one up wakes a citizen
    /// waiting on the old resource, and so on. Each citizen woken waits no longer, so the chain
    /// ends.
    fn wake_waiter(&mut self, resource: u32) {
        let mut open = Some(resource);
        for _ in 0..=self.unit_count {
            let Some(on) = open.take() else { break };
            let Some(waiter) = self.waiter_on(on) else { break };
            assert!(self.units()[crate::map::index(waiter)].alive, "a living waiter");
            let woken = self.unit_mut(waiter);
            // The entry ends by writing physics action 0 (006109fb): it walks from here on.
            (woken.action, woken.physics) =
                (citizen::MOVE_TO_RESOURCE, super::physics::Physics::Walk);
            if let Some(id) = self.arrive_at_resource(waiter) {
                let left = self.release_place(waiter);
                self.take_place(waiter, id);
                open = left.filter(|left| self.resource_listed(*left));
            }
        }
        assert!(open.is_none(), "each wakes once");
    }

    /// The citizen `FUN_00630e9c` finds waiting on `resource`: one draw, rounded to 0 or 1,
    /// scrambles the units standing on its waiting tiles (`FUN_0040cfc7`); the first of them in
    /// WaitForOpenPosition whose gather goal is on this resource.
    fn waiter_on(&mut self, resource: u32) -> Option<u32> {
        let drawn = self.random_fraction();
        let k = u32::try_from(crate::scalar::round_ties_even(drawn)).expect("0 or 1");
        let found = *self.unit(resource)?;
        let mut ring = Ring::new();
        self.waiting_tiles(&found, &mut ring);
        // Every unit on each tile's list, newest first (`CollectUnitsOnTiles_0063646b`): trees,
        // buildings and the dead too, one on several of the tiles once for each, as they all
        // count in the scramble. So do the projectiles and the patrols' points, which the port
        // keeps apart (`World::apart_on`): none waits, but each moves the others' places. A
        // point stands behind the units that came to its tile after it (`World::points_on`).
        // **[port]** The projectiles keep no stamp of when they came, so they stand first on
        // their tile, as the newest do.
        let mut standing = [0u32; WAITERS_MAX];
        let mut listed = crate::lookup::tile_units();
        let mut count = 0usize;
        for &tile in ring.tiles() {
            if self.map_tile(tile).is_none() {
                continue;
            }
            let at = (tile.0.unsigned_abs(), tile.1.unsigned_abs());
            let mut put = |slot: u32, times: u32| {
                let times = crate::map::index(times);
                assert!(
                    count + times <= WAITERS_MAX,
                    "the units round a resource are full: {count}, {times} more, {WAITERS_MAX} fit"
                );
                standing[count..count + times].fill(slot);
                count += times;
            };
            put(NOBODY, self.projectiles_on(at));
            let points = self.points_on(at, 0);
            let mut passed = 0u32;
            // One replaced this tick stands at its place in the list too, dead
            // ([`World::replaced_on`]): `above` counts those listed since `stamp`.
            let above = |stamp: u32| {
                let newer = self.replaced_on(at).filter(|old| old.listed > stamp).count();
                u32::try_from(newer).expect("small")
            };
            let mut replaced = 0u32;
            let on = self.listed_on(at, &mut listed);
            for &slot in &listed[..on] {
                let newer = above(self.units()[crate::map::index(slot)].listed);
                put(NOBODY, newer - replaced);
                replaced = newer;
                if passed < points {
                    let stamp = self.units()[crate::map::index(slot)].listed;
                    let newer = self.points_on(at, stamp);
                    put(NOBODY, newer - passed);
                    passed = newer;
                }
                put(slot, 1);
            }
            put(NOBODY, above(0) - replaced);
            put(NOBODY, points - passed);
        }
        crate::computer::aid::scramble(&mut standing[..count], k);
        let waiter = standing[..count].iter().copied().filter(|at| *at != NOBODY).find(|&index| {
            let unit = self.units()[crate::map::index(index)];
            unit.alive
                && unit.action == citizen::WAIT_FOR_OPEN_POSITION
                && matches!(unit.goal.target, Target::Gather { resource: Some(r), .. } if r == resource)
        });
        assert!(k <= 1, "a fraction rounds to 0 or 1");
        assert!(count <= WAITERS_MAX);
        waiter
    }

    /// MoveToResource's entry (`EEUGGather::EnterMoveToResource` 006106f9): see
    /// [`World::arrive_at_resource`]; the place is taken through `SetWorkerPlace`, which gives
    /// up the one held first.
    pub(crate) fn head_to_resource(&mut self, index: u32) {
        let before = self.units()[crate::map::index(index)].place;
        let taken = self.arrive_at_resource(index);
        if let Some(id) = taken {
            self.set_worker_place(index, Some(id), false);
        }
        let held = self.units()[crate::map::index(index)].place;
        assert!(held.is_none_or(|p| Some(p) == taken) || (taken.is_none() && held == before));
        assert!(taken.is_none() || held.is_none() || held == taken);
    }

    /// MoveToResource's entry but for the place: a load of another type is thrown away and the
    /// goal goes to resource mode; returns the resource to take a place on, unless it is a tree
    /// with no standing point (`FindResourceApproachPoint_0063286b`), which may pass the goal on
    /// to another tree of its forest (`crate::behavior::forests`), or an animal, which leave
    /// the citizen's place as it is.
    fn arrive_at_resource(&mut self, index: u32) -> Option<u32> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Gather { resource: Some(id), storage, .. } = unit.goal.target else {
            return None;
        };
        let resource = self.unit(id).copied()?;
        let (kind, family) = (self.resource_type_of(&resource), self.class_of(&resource).family);
        if unit.load > 0 && i32::from(unit.load_type) != kind {
            self.unit_mut(index).load = 0;
        }
        let blocked_tree = kind == 3 && self.resource_standing_point(&unit, &resource).is_none();
        let taken = if blocked_tree { self.retarget_blocked_tree(index, &resource) } else { None };
        let target =
            Target::Gather { resource: Some(taken.unwrap_or(id)), storage, mode: Mode::Resource };
        self.turn_gather(index, target);
        assert!(self.units()[crate::map::index(index)].goal.target == target);
        assert_eq!(resource.id, id);
        (!blocked_tree && family != ANIMAL_FAMILY).then_some(id)
    }

    /// Rebuilds the worker counts from the units' places, as a loaded game's references are
    /// resolved (`EEComplexUnit::ResolveReferences` 005e6024 takes each saved place again).
    pub(crate) fn rebuild_places(&mut self) {
        self.places.count = 0;
        for index in 0..self.unit_count {
            let unit = self.units()[crate::map::index(index)];
            if let Some(resource) = unit.place {
                self.add_worker(resource);
            }
        }
        let held = self.units().iter().filter(|u| u.place.is_some()).count();
        let counted: usize = self.places.entries[..crate::map::index(self.places.count)]
            .iter()
            .map(|p| usize::from(p.count))
            .sum();
        assert_eq!(held, counted, "a count per place held");
        assert!(crate::map::index(self.places.count) <= PLACES_MAX);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::behavior::Goal;

    /// A corner between two walls stays out of a ring in the tick a tech rebuilds both: the old
    /// pieces are dead but still on their tiles, and `BothTilesHoldWalls_006310f1` asks only
    /// their class. In a game of 2026-12-23 a bowman whose turn came after its player's Bronze
    /// walls were made took the corner behind them, and NeoEE's the tile beside it.
    #[test]
    fn a_corner_between_walls_rebuilt_this_tick_is_still_left_out() {
        const OLD: u16 = 4;
        const NEW: u16 = 5;
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[4] = fixture.classes[1];
        fixture.classes[5] = fixture.classes[1];
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[crate::repair_sites::WALL_SET as usize][0] |= 1 << OLD | 1 << NEW;
        fixture.sets = sets;
        let mut world = fixture.world(1);
        let first = world.spawn(1, OLD, 16.5, 17.5, None).unwrap();
        world.spawn(1, OLD, 17.5, 16.5, None).unwrap();
        let corners = |world: &World<'_>, walls| {
            let mut ring = Ring::new();
            world.ring((16, 16), 1, walls, &mut ring);
            ring.tiles()[4..].to_vec()
        };
        let open = [(15, 15), (15, 17), (17, 15)];
        assert_eq!(corners(&world, true), open, "between two standing walls");
        world.added.ticking = true;
        world.convert_units(1, i32::from(OLD), i32::from(NEW));
        assert!(world.index_of(first).is_none(), "rebuilt under a new id");
        assert_eq!(corners(&world, true), open, "the old ones are on their tiles yet");
        assert_eq!(corners(&world, false).len(), 4, "every corner without the walls' test");
        world.flush_additions();
        assert_eq!(corners(&world, true), open, "and then the new ones");
    }

    /// FindWaitingSpot (0060fe7e) takes the waiting tile nearest the citizen first, by the
    /// squared distance to each tile's corner: round a tree on tile (6, 6), whose waiting tiles
    /// are the ring from (4, 4) to (8, 8), a citizen at (9.2, 6.3) waits on (8, 6) (1.53 off its
    /// corner) rather than (8, 7) (1.93) or the ring's first tile.
    #[test]
    fn a_waiting_spot_is_the_nearest_waiting_tile() {
        let fixture = &mut crate::world::tests::Fixture::new();
        fixture.classes[2].inner_collision_sphere = 0.3;
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 2, 9.2, 6.3, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: Some(tree), storage: None, mode: Mode::Waiting };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        let tile = |spot: Option<(f32, f32, f32)>| spot.map(|(x, y, _)| spot_tile((x, y)));
        assert_eq!(tile(world.find_waiting_spot(index)), Some((8, 6)), "the nearest corner");
        world.unit_mut(index).x = 3.6;
        world.unit_mut(index).y = 3.7;
        assert_eq!(tile(world.find_waiting_spot(index)), Some((4, 4)), "from the other side");
    }

    /// A record's place names any unit of the world, and the one of id 0 only when it is a
    /// resource (`ResolveReferences` 005e6024); -1 is none.
    #[test]
    fn a_saved_place_of_zero_is_the_first_resource() {
        let first = |class: u16| {
            let fixture = &mut crate::world::tests::Fixture::new();
            fixture.classes[3].resource_type = 3;
            fixture.classes[2].resource_type = 0;
            let mut world = fixture.world(1);
            let id = world.spawn(0, class, 6.5, 6.5, None).unwrap();
            let other = world.spawn(0, 2, 8.5, 6.5, None).unwrap();
            (id, world.saved_place(id), world.saved_place(other), world.saved_place(u32::MAX))
        };
        let (tree, on_tree, on_other, none) = first(3);
        assert_eq!((tree, on_tree, none), (0, Some(0), None), "the first object, a tree");
        assert!(on_other.is_some(), "any unit by another id");
        assert_eq!(first(2).1, None, "the first object, no resource");
    }

    /// A scenario's idle citizen takes the place its record names, which counts among the
    /// resource's workers; one that holds a place already keeps it, and -1 names none.
    #[test]
    fn an_idle_citizen_takes_its_records_place() {
        let fixture = &mut crate::world::tests::Fixture::new();
        fixture.classes[3].resource_type = 3;
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
        let other = world.spawn(0, 3, 9.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        world.restore_place(index, u32::MAX);
        assert_eq!((world.unit(citizen).unwrap().place, world.workers(tree)), (None, 0));
        world.restore_place(index, tree);
        assert_eq!((world.unit(citizen).unwrap().place, world.workers(tree)), (Some(tree), 1));
        world.restore_place(index, other);
        assert_eq!((world.unit(citizen).unwrap().place, world.workers(other)), (Some(tree), 0));
    }

    /// Of two waiting tiles equally near, the one listed later is taken, and the corners are
    /// listed before the sides (00636734): midway between the corner (8, 4) and the side tile
    /// (7, 4) a citizen takes the side. NeoEE does so in the emulator's seed 20006, where a
    /// citizen at (62.5, 30.5) waits for the gold at (61, 43) on (62, 41), not on (63, 41).
    #[test]
    fn a_side_tile_wins_over_a_corner_as_near() {
        let fixture = &mut crate::world::tests::Fixture::new();
        fixture.classes[2].inner_collision_sphere = 0.3;
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 2, 7.5, 1.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: Some(tree), storage: None, mode: Mode::Waiting };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        let mut ring = Ring::new();
        world.waiting_tiles(world.unit(tree).unwrap(), &mut ring);
        assert_eq!(ring.tiles()[..5], [(4, 4), (4, 8), (8, 4), (8, 8), (4, 5)], "corners first");
        let spot = world.find_waiting_spot(index).expect("a spot");
        assert_eq!(spot_tile((spot.0, spot.1)), (7, 4), "the side tile");
    }

    /// A citizen beside a mine heads for a place on it; one off the map, whose next gather goal
    /// came up as it boarded, only waits (00610bb6), on the spot nearest the map's low corner.
    #[test]
    fn a_citizen_off_the_map_takes_no_place() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[3].resource_type = 5;
        let mut world = fixture.world(3);
        let mine = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
        for (held, waits) in [(false, false), (true, true)] {
            let citizen = world.spawn(1, 2, 8.5, 6.5, None).unwrap();
            let index = world.index_of(citizen).unwrap();
            world.unit_mut(index).action = super::super::action::IDLE;
            let target =
                Target::Gather { resource: Some(mine), storage: None, mode: Mode::Storage };
            world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
            world.unit_mut(index).held = held;
            let next = world.citizen_entry(index, citizen::MOVE_TO_WAITING_AREA);
            let unit = *world.unit(citizen).unwrap();
            let waiting = matches!(unit.goal.target, Target::Gather { mode: Mode::Waiting, .. });
            assert_eq!(waiting, waits, "held {held}: {next:?}");
            assert_eq!(next == Some(None), waits, "it stays where it is");
            if held {
                // The tile of the ring nearest the map's low corner, not the nearest to it.
                let (x, y) = spot_tile((unit.spot.unwrap().0, unit.spot.unwrap().1));
                assert!(x + y <= 11, "({x}, {y})");
            }
        }
    }

    /// The spot is the point `FUN_0062bfca` fits the citizen at on its tile, not the tile's
    /// centre: on an empty tile measured from itself (footprint 1, squared flag) the first
    /// point of the offset table is `(r / 2, r / 2)` from the tile's corner, here 0.15 for a
    /// citizen of radius 0.3, and the height is the tile's lowest corner (`RTSTile+0x10`).
    #[test]
    fn a_waiting_spot_is_the_fitted_point_and_the_tiles_height() {
        let fixture = &mut crate::world::tests::Fixture::new();
        fixture.classes[2].inner_collision_sphere = 0.3;
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 2, 9.2, 6.3, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: Some(tree), storage: None, mode: Mode::Waiting };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        let (x, y, z) = world.find_waiting_spot(index).unwrap();
        let half = 0.3f32 * 0.5;
        assert_eq!((x, y), (8.0 + half, 6.0 + half), "the table's first point");
        assert_eq!(z.to_bits(), world.map().lowest(8, 6).to_bits(), "the tile's lowest corner");
    }

    /// Class slot 17 for an Airport (`GetSurroundingTiles` 00601041): a two-tile Airport whose
    /// anchor is tile (8, 12) on a 24-tile map runs its runway +x, so its ring goes round the
    /// block x 8..16 by y 12..14 (16 side tiles along it, 4 across, every corner), where
    /// another building's is the ring round its own square; the tile (14, 14) beside the
    /// runway is a work tile, which a square ring would not reach.
    #[test]
    fn an_airports_surrounding_tiles_run_along_its_runway() {
        use crate::runway_ground::AIRPORT;
        let mut fixture = crate::world::tests::Fixture::sized(12);
        while fixture.classes.len() <= usize::from(AIRPORT) {
            fixture.classes.push(crate::classes::Class::default());
        }
        let class = crate::classes::Class { present: true, hit_points: 100, ..Default::default() };
        fixture.classes[usize::from(AIRPORT)] =
            crate::classes::Class { tile_size: 2, unit_class: 2, ..class };
        let mut world = fixture.world(3);
        let airport = world.spawn(1, AIRPORT, 9.0, 13.0, None).unwrap();
        let airport = *world.unit(airport).unwrap();
        assert_eq!(world.footprint(&airport), ((8, 12), 2), "anchored on (8, 12)");
        let mut ring = Ring::new();
        world.surrounding_tiles(&airport, &mut ring);
        assert_eq!((ring.sides, ring.count), (20, 24), "the block's sides and its corners");
        assert_eq!(ring.tiles()[..4], [(7, 12), (16, 12), (7, 13), (16, 13)], "rows first");
        assert!(ring.tiles().contains(&(14, 14)), "beside the runway");
        assert!(ring.tiles().contains(&(16, 14)), "the far corner");
        world.ring((8, 12), 2, false, &mut ring);
        assert!(!ring.tiles().contains(&(14, 14)), "not the square's");
    }

    /// A soldier replaced this tick is scrambled with the waiters (`FUN_0063646b` asks no life),
    /// at his place in the tile's list: of two waiters on the tile, one come before him and one
    /// after, the one woken is the first of the three scrambled.
    #[test]
    fn the_waking_search_scrambles_a_unit_replaced_this_tick() {
        let mut told = 0u32;
        for (trees, seed) in (0..32u8).map(|n| (n % 4, u32::from(n / 4) + 1)) {
            let fixture = &mut crate::world::tests::Fixture::new();
            fixture.classes.resize(6, crate::classes::Class::default());
            fixture.classes[5] = fixture.classes[1];
            let mut world = fixture.world(seed);
            let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
            for at in 0..trees {
                world.spawn(0, 3, 4.5, 4.5 + f32::from(at), None).unwrap();
            }
            let wait = |world: &mut World<'_>, x: f32, y: f32| {
                let id = world.spawn(1, 2, x, y, None).unwrap();
                let index = world.index_of(id).unwrap();
                let target =
                    Target::Gather { resource: Some(tree), storage: None, mode: Mode::Waiting };
                world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
                world.unit_mut(index).action = citizen::WAIT_FOR_OPEN_POSITION;
                index
            };
            let first = wait(&mut world, 8.3, 6.3);
            world.spawn(1, 1, 8.5, 6.5, None).unwrap();
            let waiters = [first, wait(&mut world, 8.6, 6.6)];
            world.added.ticking = true;
            world.convert_units(1, 1, 5);
            assert_eq!(world.replaced_on((8, 6)).count(), 1, "the soldier, dead");
            let found = *world.unit(tree).unwrap();
            let mut ring = Ring::new();
            world.waiting_tiles(&found, &mut ring);
            let mut expected = [0u32; WAITERS_MAX];
            let mut count = 0usize;
            let mut listed = crate::lookup::tile_units();
            for &(x, y) in ring.tiles() {
                let on = world.listed_on((x.unsigned_abs(), y.unsigned_abs()), &mut listed);
                for &at in &listed[..on] {
                    // The later waiter is the newer; the soldier stands between the two.
                    if at == waiters[0] {
                        expected[count] = NOBODY;
                        count += 1;
                    }
                    expected[count] = at;
                    count += 1;
                }
            }
            assert_eq!(count, usize::from(trees) + 3, "trees, waiters and the soldier");
            let state = world.random_state();
            let drawn = crate::scalar::round_ties_even(world.random_fraction());
            world.random = rts_engine::random::Random::with_state(state);
            let mut without = expected;
            let held = expected[..count].iter().position(|at| *at == NOBODY).unwrap();
            without.copy_within(held + 1..count, held);
            crate::computer::aid::scramble(&mut expected[..count], drawn.unsigned_abs());
            crate::computer::aid::scramble(&mut without[..count - 1], drawn.unsigned_abs());
            let picked = |list: &[u32]| list.iter().find(|at| waiters.contains(at)).copied();
            let right = picked(&expected[..count]);
            told += u32::from(right != picked(&without[..count - 1]));
            world.wake_waiter(tree);
            let woken = waiters.into_iter().find(|at| {
                world.units()[crate::map::index(*at)].action != citizen::WAIT_FOR_OPEN_POSITION
            });
            assert_eq!(woken, right, "{trees} trees, seed {seed}");
        }
        assert!(told > 0, "one left out would have woken another");
    }

    /// The waking search scrambles everything listed on the waiting tiles (`FUN_0063646b`), each
    /// tile's newest first, the trees there with the waiters: of two waiters on one tile and a
    /// tree on another, the one woken is the first of the three scrambled, not of the two. An
    /// arrow lying on the waiters' tile is on its list too (005ffd43's probe in live game q1
    /// met two), first as the newest there.
    #[test]
    fn the_waking_search_scrambles_every_unit_on_the_tiles() {
        for (trees, arrows) in (0..8u8).map(|n| (n % 4, usize::from(n / 4) * 2)) {
            let fixture = &mut crate::world::tests::Fixture::new();
            let mut world = fixture.world(1);
            let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
            for at in 0..trees {
                world.spawn(0, 3, 4.5, 4.5 + f32::from(at), None).unwrap();
            }
            let waiters = [(8.3, 6.3), (8.6, 6.6)].map(|(x, y)| {
                let id = world.spawn(1, 2, x, y, None).unwrap();
                let index = world.index_of(id).unwrap();
                let target =
                    Target::Gather { resource: Some(tree), storage: None, mode: Mode::Waiting };
                world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
                world.unit_mut(index).action = citizen::WAIT_FOR_OPEN_POSITION;
                index
            });
            let arrow = crate::remains::Remains {
                class: 1,
                tile: (8, 6),
                action: crate::death::UNIT_ROTTING,
                rot: 750,
                ..Default::default()
            };
            world.remains[..2].fill(arrow);
            world.remains_count = arrows;
            // The ring in its own order, each tile's list newest first, and the search's draw.
            let found = *world.unit(tree).unwrap();
            let mut ring = Ring::new();
            world.waiting_tiles(&found, &mut ring);
            let mut expected = [0u32; WAITERS_MAX];
            let mut count = 0usize;
            let mut listed = crate::lookup::tile_units();
            for &(x, y) in ring.tiles() {
                if (x, y) == arrow.tile {
                    expected[count..count + arrows].fill(NOBODY);
                    count += arrows;
                }
                let on = world.listed_on((x.unsigned_abs(), y.unsigned_abs()), &mut listed);
                expected[count..count + on].copy_from_slice(&listed[..on]);
                count += on;
            }
            assert_eq!(count, usize::from(trees) + arrows + 2, "trees, arrows and waiters");
            let state = world.random_state();
            let drawn = crate::scalar::round_ties_even(world.random_fraction());
            world.random = rts_engine::random::Random::with_state(state);
            crate::computer::aid::scramble(&mut expected[..count], drawn.unsigned_abs());
            let first = expected[..count].iter().find(|at| waiters.contains(at)).copied();
            world.wake_waiter(tree);
            let woken = waiters.into_iter().find(|at| {
                world.units()[crate::map::index(*at)].action != citizen::WAIT_FOR_OPEN_POSITION
            });
            assert_eq!(woken, first, "{trees} trees, {arrows} arrows");
        }
    }

    /// A patrol point keeps its place on its tile's list: a unit that comes to the tile later is
    /// prepended before it (`EEUnit::SetTile` 00616f9d). So of two waiters on a tile, with the
    /// point made between their coming, the list is the second, the point, the first; made after
    /// both, it is the point, the second, the first. The draw, 0 or 1, scrambles those three
    /// (`FUN_0040cfc7`): 0 swaps places 2 and 0, then 1 and 2, then 0 and 2, and 1 swaps 2 and 1
    /// alone. So the second wakes, but for a draw of 1 with the point first, which wakes the
    /// first: the port's 0x03000017 for NeoEE's 0x03000018 in LAN game 422, whose point is the
    /// older. The point's place comes back with a save.
    #[test]
    fn a_waiter_newer_than_a_patrol_point_stands_before_it() {
        let mut met = [[0u32; 2]; 2];
        // Seeds far apart: the first draws of small ones are all below a half.
        let seeds = (1..=16u32).map(|n| n.wrapping_mul(0x0765_4321) >> 1);
        for (seed, last) in seeds.flat_map(|seed| [(seed, false), (seed, true)]) {
            let fixture = &mut crate::world::tests::Fixture::new();
            let mut world = fixture.world(seed);
            let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
            let wait = |world: &mut World<'_>| {
                let id = world.spawn(1, 2, 8.5, 6.5, None).unwrap();
                let index = world.index_of(id).unwrap();
                let target =
                    Target::Gather { resource: Some(tree), storage: None, mode: Mode::Waiting };
                world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
                world.unit_mut(index).action = citizen::WAIT_FOR_OPEN_POSITION;
                index
            };
            let point = |world: &mut World<'_>| {
                world.patrols[0] =
                    crate::patrol::Group { owner: 1, live: true, ..crate::patrol::Group::EMPTY };
                assert!(world.add_patrol_point(0, (8, 6), (1, None)), "a point on the tile");
            };
            let first = wait(&mut world);
            if !last {
                point(&mut world);
            }
            let second = wait(&mut world);
            if last {
                point(&mut world);
            }
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let other = &mut crate::world::tests::Fixture::new();
            let mut loaded = other.world(1);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            for (name, world) in [("played", &mut world), ("loaded", &mut loaded)] {
                let stamp = |at: u32| world.units()[crate::map::index(at)].listed;
                let newer = [second, first].map(|at| world.points_on((8, 6), stamp(at)));
                assert_eq!(newer, [u32::from(last), 1], "{name}: the point's place");
                let state = world.random_state();
                let drawn = crate::scalar::round_ties_even(world.random_fraction());
                world.random = rts_engine::random::Random::with_state(state);
                world.wake_waiter(tree);
                let awake = [first, second].map(|at| {
                    world.units()[crate::map::index(at)].action != citizen::WAIT_FOR_OPEN_POSITION
                });
                let expected = if last && drawn == 1 { [true, false] } else { [false, true] };
                assert_eq!(awake, expected, "{name}, seed {seed}, last {last}, drawn {drawn}");
                met[usize::from(last)][crate::map::index(drawn.unsigned_abs())] += 1;
            }
        }
        assert!(met.iter().flatten().all(|n| *n > 0), "both draws met with both: {met:?}");
    }

    /// A waiting tile (006367fd..006368d7) holds nothing that keeps a mover off, and no
    /// foundation still to begin, though one lets every mover by: a one-tile building on
    /// (8, 6), in the second ring of a tree on (6, 6), takes the tile away waiting to begin and
    /// begun, beaten down to a hit point or not, and gives it back spent; citizens never do.
    #[test]
    fn a_foundation_still_to_begin_is_no_place_to_wait() {
        let mut fixture = crate::world::tests::Fixture::new();
        (fixture.classes[4].tile_size, fixture.classes[4].blocks) = (1, true);
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
        let tree = *world.unit(tree).unwrap();
        let citizen = world.spawn(1, 2, 8.5, 6.5, None).unwrap();
        let citizen = *world.unit(citizen).unwrap();
        let waits = |world: &World<'_>| {
            let mut ring = Ring::new();
            world.waiting_tiles(&tree, &mut ring);
            ring.tiles().contains(&(8, 6))
        };
        assert!(waits(&world), "only a citizen stands there");
        let site = world.spawn(1, 4, 8.5, 6.5, None).unwrap();
        let at = world.index_of(site).unwrap();
        for (foundation, begun, hit_points, passes, wait) in [
            (true, false, 1, true, false),
            (true, true, 1, false, false),
            (true, true, 9, false, false),
            (false, true, 600, false, false),
            (true, true, 0, true, true),
        ] {
            let unit = world.unit_mut(at);
            (unit.foundation, unit.begun, unit.hit_points) = (foundation, begun, hit_points);
            let unit = *world.unit(site).unwrap();
            assert_eq!(world.lets_pass(&unit, &citizen), passes, "{begun} at {hit_points}");
            assert_eq!(waits(&world), wait, "{begun} at {hit_points}");
        }
    }

    /// A goal pushed in place of another gives up no worker place and draws nothing
    /// (`PushUnitGoal_005f05bd`): a citizen sent off its tree keeps its place on it until its
    /// goal queue advances (`AdvanceGoalQueue` 005eae25), which gives it up and draws once for
    /// the waking.
    #[test]
    fn a_pushed_goal_keeps_the_place_until_the_queue_advances() {
        let fixture = &mut crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 2, 9.2, 6.3, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: Some(tree), storage: None, mode: Mode::Resource };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        world.unit_mut(index).action = citizen::GATHER_RESOURCE;
        world.take_place(index, tree);
        let state = world.random_state();
        let walk = Goal { target: Target::location(9, 9), player: true, attempts: 0 };
        world.push_goal(index, walk, false);
        assert_eq!(world.unit(citizen).unwrap().goal, walk, "the walk replaces the gather");
        assert_eq!(world.unit(citizen).unwrap().place, Some(tree), "the place kept");
        assert_eq!(world.workers(tree), 1, "still counted on the tree");
        assert_eq!(world.random_state(), state, "nobody is woken, nothing drawn");
        let _ = world.advance_goal(index);
        assert_eq!(world.unit(citizen).unwrap().place, None, "given up with the walk");
        assert_eq!(world.workers(tree), 0, "nobody on the tree");
        assert_ne!(world.random_state(), state, "the waking drew");
    }

    /// A mine's six places are for every player's citizens together (`FUN_0052e5f7` 00611042
    /// and `FUN_0052e772` 005f0103, both on `DAT_00918300`): with six of three players at it, a
    /// fourth player's finds none open, and one leaving opens a place again. NeoEE's 0x06000005
    /// waits so at tick 596 of the hunt's game 30005.
    #[test]
    fn every_players_gatherers_fill_a_resource_together() {
        let fixture = &mut crate::world::tests::Fixture::sized(32);
        fixture.players = 4;
        let mut world = fixture.world(4);
        let tree = world.spawn(0, 3, 32.5, 32.5, None).unwrap();
        let places = [(1, 28.5), (1, 29.5), (2, 30.5), (2, 31.5), (3, 33.5), (3, 34.5)];
        let holders = places.map(|(p, x)| {
            let id = world.spawn(p, 2, x, 35.5, None).unwrap();
            world.index_of(id).unwrap()
        });
        let late = world.spawn(1, 2, 35.5, 35.5, None).unwrap();
        let late = world.index_of(late).unwrap();
        for (held, &holder) in (0..).zip(&holders) {
            assert!(world.open_position(late, tree), "{held} at it");
            world.take_place(holder, tree);
        }
        assert_eq!(world.workers(tree), WORKERS_PER_RESOURCE_MAX, "all together");
        assert!(!world.open_position(late, tree), "full, though two of its own are there");
        let _ = world.release_place(holders[4]);
        assert!(world.open_position(late, tree), "another player's place is free to it");
    }

    /// A place given up on a resource already deleted wakes nobody and draws nothing: its
    /// `+0x2b` is clear (005f007a). Every citizen left on a tree used up gives one up so.
    #[test]
    fn a_place_on_a_deleted_resource_wakes_nobody() {
        let fixture = &mut crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 2, 9.2, 6.3, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        world.unit_mut(index).action = citizen::GATHER_RESOURCE;
        world.take_place(index, tree);
        let at = world.index_of(tree).unwrap();
        world.unit_mut(at).deleted = true;
        let state = world.random_state();
        world.set_worker_place(index, None, false);
        assert_eq!(world.unit(citizen).unwrap().place, None, "given up");
        assert_eq!(world.random_state(), state, "nothing drawn");
    }

    /// A waiter that still holds a place on another tree: woken, it gives that
    /// place up, which wakes the citizen waiting on that tree in turn (`SetWorkerPlace`
    /// 005f007a from MoveToResource's entry 006106f9).
    #[test]
    fn a_woken_waiter_hands_its_old_place_on() {
        let fixture = &mut crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let trees = [(3.5, 6.5), (8.5, 6.5)].map(|(x, y)| world.spawn(0, 3, x, y, None).unwrap());
        let waiters = [(5.3, 6.3, 0), (10.3, 6.3, 1)].map(|(x, y, on)| {
            let id = world.spawn(1, 2, x, y, None).unwrap();
            let index = world.index_of(id).unwrap();
            let target =
                Target::Gather { resource: Some(trees[on]), storage: None, mode: Mode::Waiting };
            world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
            world.unit_mut(index).action = citizen::WAIT_FOR_OPEN_POSITION;
            index
        });
        world.take_place(waiters[0], trees[1]);
        for waiter in waiters {
            world.unit_mut(waiter).physics = crate::behavior::Physics::Stop;
        }
        world.wake_waiter(trees[0]);
        let unit = |world: &World<'_>, at: usize| world.units()[crate::map::index(waiters[at])];
        for (at, tree) in trees.into_iter().enumerate() {
            assert_eq!(unit(&world, at).action, citizen::MOVE_TO_RESOURCE, "waiter {at} woken");
            // The entry's last write (006109ed..006109fb): physics action 0.
            assert_eq!(unit(&world, at).physics, crate::behavior::Physics::Walk, "walking");
            assert_eq!(unit(&world, at).place, Some(tree), "its own tree's place");
            assert_eq!(world.workers(tree), 1, "one on tree {at}");
        }
    }
}

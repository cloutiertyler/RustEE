//! A build site's two tests and its clearing (`notes/citizens.md` 3.2 and 4.4): whether
//! anything stays on the site's tiles for good (BuildSiteValid, 4023), whether the tiles are
//! clear of everything (BuildSiteClear, 4021), and, while they are not, asking the units on them
//! to step off (`ClearBuildSite` 0060d4d0, `MoveUnitsOffSite_0063892e`, unit slot 31 005ed8c3).
//!
//! **The tiles.** `ListFootprintTiles_00635629` lists the site's footprint, x outer and y inner,
//! and for a gate the tile of every part of its chain, from the head down (the middle, the doors
//! 1 and 3, the posts 0 and 4), whichever part is the site.
//! An Airport's footprint reaches four times as far along the side its runway runs
//! (`FacingTowardMapCentre_00600e64`, `crate::behavior::airports::runway_layout`).
//!
//! **The objects on a tile** are the original's tile list (`notes/world.md` 3.3.1): a building,
//! resource or ambient on every tile of its footprint, any other unit on the tile it stands
//! on, newest first (`crate::contacts`). `CollectUnitsOnTiles_0063646b` keeps a unit once for
//! each tile it covers; the tests below do not depend on how often they meet one.

use super::{Goal, Target, action, citizen};
use crate::sites::Obstacle;
use crate::units::{FARM, Unit};
use crate::world::World;

/// The Airport (object 0x42), and the piece (object 0xf0) that may stand under it.
const AIRPORT: u16 = 0x42;
const AIRPORT_PIECE: u16 = 0xf0;
/// The gate's unit class (`class+0x4b4`), whose chain lists its parts' tiles.
const GATE: i32 = 25;
/// The most tiles a footprint lists: the widest footprint squared, four times over for an
/// Airport's runway.
const TILES_MAX: usize = 4 * 16 * 16;
/// The animal family (`class+0x4c4` = 0x11): one without attack is asked to step off by anyone.
const ANIMAL_FAMILY: i32 = 0x11;
/// The ring a unit steps off to: the square at `size + 1` round the tile, its side.
const RING_SIDE_MAX: usize = 2 * 16 + 3;
const RING_MAX: usize = 4 * (RING_SIDE_MAX - 1);

const _: () = assert!(TILES_MAX == 1024, "a sixteen-tile footprint, four times along a runway");
const _: () = assert!(RING_MAX == 8 * 16 + 8, "the ring at distance n + 1 holds 8n + 8 tiles");

/// The tiles of a site, in the original's order.
struct Tiles {
    tiles: [(u32, u32); TILES_MAX],
    count: usize,
}

impl World<'_> {
    /// `ListFootprintTiles_00635629`: the site's tiles, x outer and y inner from its anchor; a
    /// gate's one a part of its chain, from the head (`+0x1cc` followed up) to the last.
    fn site_tiles(&self, site: &Unit) -> Tiles {
        let mut tiles = Tiles { tiles: [(0, 0); TILES_MAX], count: 0 };
        let stopped = self.any_footprint_tile(site, |tile| {
            tiles.tiles[tiles.count] = tile;
            tiles.count += 1;
            false
        });
        assert!(!stopped, "every tile listed");
        assert!(tiles.count >= 1 || site.class == AIRPORT, "only an airport's can be empty");
        tiles
    }

    /// Whether `test` holds for any tile `ListFootprintTiles_00635629` lists for `site`, asked
    /// in its order ([`World::site_tiles`]) until one does.
    pub(crate) fn any_footprint_tile(
        &self,
        site: &Unit,
        mut test: impl FnMut((u32, u32)) -> bool,
    ) -> bool {
        let corner = |unit: &Unit| {
            let ((x, y), size) = self.footprint(unit);
            ((x.unsigned_abs(), y.unsigned_abs()), size.unsigned_abs())
        };
        if self.class_of(site).unit_class == GATE {
            let mut part = self.index_of(site.id).map(|index| self.chain_head(index));
            for _ in 0..crate::chains::CHAIN_MAX {
                let Some(at) = part else { break };
                if test(corner(&self.units()[crate::map::index(at)]).0) {
                    return true;
                }
                part = self.chain_next(at);
            }
            assert!(part.is_none(), "a chain ends within its bound");
            return false;
        }
        let ((x, y), size) = corner(site);
        let (columns, rows) = if site.class == AIRPORT {
            airport_span((x, y), size, self.runway(site).1)
        } else {
            ((x, x + size), (y, y + size))
        };
        let listed = columns.1.saturating_sub(columns.0) * rows.1.saturating_sub(rows.0);
        assert!(crate::map::index(listed) <= TILES_MAX, "a bounded footprint");
        (columns.0..columns.1).any(|column| (rows.0..rows.1).any(|row| test((column, row))))
    }

    /// Whether unit `at` is the site `site` or, for a gate, any part of its chain (the list the
    /// site tests make from the head down, 0060d12a and 0060ced6).
    fn in_site(&self, site: &Unit, at: u32) -> bool {
        let unit = &self.units()[crate::map::index(at)];
        if unit.id == site.id {
            return true;
        }
        if self.class_of(site).unit_class != GATE || (unit.container == 0 && unit.next == 0) {
            return false;
        }
        let own = self.index_of(site.id).map(|index| self.chain_head(index));
        let within = own == Some(self.chain_head(at));
        assert!(unit.id != site.id, "the site itself was answered");
        assert!(!within || own.is_some(), "only a listed site has a chain");
        within
    }

    /// The corners of [`World::site_tiles`]' box, lowest then highest; `None` for an empty one
    /// (`crate::behavior::repath`).
    pub(super) fn footprint_corners(&self, site: &Unit) -> Option<((u32, u32), (u32, u32))> {
        let tiles = self.site_tiles(site);
        let listed = &tiles.tiles[..tiles.count];
        let low = (listed.iter().map(|t| t.0).min()?, listed.iter().map(|t| t.1).min()?);
        let high = (listed.iter().map(|t| t.0).max()?, listed.iter().map(|t| t.1).max()?);
        assert!(low.0 <= high.0, "columns in order");
        assert!(low.1 <= high.1, "rows in order");
        Some((low, high))
    }

    /// The units on `tile`'s list (`notes/world.md` 3.3.1), newest first, written to `out`;
    /// returns how many. A unit is listed on the square of its footprint side from its anchor,
    /// and one made in this tick only from its end (`World::place_queued_units`). Read from the
    /// units the tiles anchor (`crate::anchors`) and not by where they stand: a flier past the
    /// map's edge is listed on the map's nearest tile (`FUN_0063854f`, `SetTile` 00616f9d,
    /// `crate::off_map`), which may be any distance from it.
    pub(crate) fn listed_on(
        &self,
        tile: (u32, u32),
        out: &mut [u32; crate::lookup::TILE_UNITS_MAX],
    ) -> usize {
        let units = &*self.units;
        let mut count = 0usize;
        self.visit_listed_on(tile, &mut |at| {
            crate::room::push("units on a tile", out, &mut count, at);
        });
        // A chain has no order of its own (`crate::anchors`).
        let newest = |at: &u32| (u32::MAX - units[crate::map::index(*at)].listed, *at);
        out[..count].sort_unstable_by_key(newest);
        assert!(count <= out.len(), "a bounded list");
        count
    }

    /// The newest unit on `tile`'s list that `takes` takes: the first [`World::listed_on`] gives
    /// it, without the room for a whole list, for what asks many tiles a tick.
    pub(crate) fn newest_listed_on(
        &self,
        tile: (u32, u32),
        takes: &mut dyn FnMut(u32) -> bool,
    ) -> Option<u32> {
        let mut newest: Option<(u32, u32)> = None;
        self.visit_listed_on(tile, &mut |at| {
            let key = (u32::MAX - self.units[crate::map::index(at)].listed, at);
            if newest.is_none_or(|held| key < held) && takes(at) {
                newest = Some(key);
            }
        });
        assert!(newest.is_none_or(|(_, at)| at < self.unit_count), "a unit of the world");
        newest.map(|(_, at)| at)
    }

    /// Calls `visit` with each unit on `tile`'s list, in no order.
    fn visit_listed_on(&self, tile: (u32, u32), visit: &mut dyn FnMut(u32)) {
        assert!(tile.0 < 512 && tile.1 < 512, "a tile of the largest map");
        let reach = self.contacts.footprint_any_max - 1;
        let lowest = (tile.0.saturating_sub(reach), tile.1.saturating_sub(reach));
        let large = reach > 0 && self.anchors.large_in(lowest, tile);
        let (x0, y0) = if large { lowest } else { tile };
        let units = &*self.units;
        for y in y0..=tile.1 {
            for x in x0..=tile.0 {
                let mut at = self.anchors.first(y * 512 + x);
                for _ in 0..self.unit_count {
                    if at == crate::lookup::NONE {
                        break;
                    }
                    let side = u32::from(self.hot[crate::map::index(at)].footprint);
                    let unit = &units[crate::map::index(at)];
                    let covers = x + side > tile.0 && y + side > tile.1;
                    if covers && !unit.deleted && unit.listed != 0 {
                        visit(at);
                    }
                    at = self.anchors.next(at);
                }
            }
        }
        assert!(x0 <= tile.0 && y0 <= tile.1, "anchors at or below the tile");
    }

    /// BuildSiteValid (`EEUGBuildRepair::BuildSiteValid_0060d12a`), for a build goal of
    /// `player`'s: no unit on the site's tiles stays in the way of the building for good
    /// (`FUN_0062e5d2` with the ordered flag clear gives 2), and none is a foundation not yet
    /// begun with more than 1 hit point (unit slot 22, byte `+0x345`). The site itself, an
    /// Airport piece of the player's under an Airport, and the gate's own chain are passed over.
    ///
    /// A foundation begins as a build step first takes it past 1 hit point
    /// (`World::begin_site`), so a site still waiting stands at 1 and the second clause never
    /// holds.
    pub(super) fn build_site_valid(&self, player: u8, site: &Unit) -> bool {
        let tiles = self.site_tiles(site);
        let mut listed = crate::lookup::tile_units();
        for &tile in &tiles.tiles[..tiles.count] {
            let count = self.listed_on(tile, &mut listed);
            for &at in &listed[..count] {
                let unit = &self.units()[crate::map::index(at)];
                let piece = unit.class == AIRPORT_PIECE && site.class == AIRPORT;
                if self.in_site(site, at) || (piece && unit.owner == player) {
                    continue;
                }
                if self.obstacle(unit, (player, site.class), false) == Obstacle::Stays {
                    return false;
                }
            }
        }
        let placed = (player, site.class);
        for &tile in &tiles.tiles[..tiles.count] {
            if self.projectiles_in_way(tile, placed, false).0 > 0 {
                return false;
            }
        }
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(tiles.count <= TILES_MAX, "the site's tiles were tested");
        true
    }

    /// BuildSiteClear (`EEUGBuildRepair::BuildSiteClear_0060ced6`): a Farm is always clear.
    /// Otherwise each tile in turn is clear when the units staying on it (`GetTileBlockers`
    /// 00629759) are none, the site alone, or an Airport piece alone under an Airport, and no
    /// unit on it would move aside (`EEGetMovableTileUnits` 006297c1); a tile that is not is
    /// still clear when one of the units it found is part of the gate's chain. The loop has no
    /// early exit (read from the binary's own loop, 0060cf6f..0060d106), so the **last** tile's
    /// verdict is the answer. Both tile tests take the goal's player (`+0x38`, passed to
    /// `GetTileBlockers` and `EEGetMovableTileUnits`), the player whose order made the goal:
    /// the builder's owner, which the caller passes.
    pub(super) fn build_site_clear(&self, player: u8, site: &Unit) -> bool {
        if site.class == FARM {
            return true;
        }
        let tiles = self.site_tiles(site);
        let gate = self.class_of(site).unit_class == GATE;
        let mut listed = crate::lookup::tile_units();
        let mut clear = true;
        for &tile in &tiles.tiles[..tiles.count] {
            let count = self.listed_on(tile, &mut listed);
            let on_tile = &listed[..count];
            let (staying, first) = self.classed(on_tile, (player, site.class), Obstacle::Stays);
            let shots = self.projectiles_in_way(tile, (player, site.class), false);
            let staying = staying + shots.0;
            let only = first.map(|at| self.units()[crate::map::index(at)]);
            let passes = staying == 0
                || (staying == 1 && only.is_some_and(|u| u.id == site.id))
                || (staying == 1
                    && only.is_some_and(|u| u.class == AIRPORT_PIECE)
                    && site.class == AIRPORT);
            let found = if passes {
                let (moving, _) = self.classed(on_tile, (player, site.class), Obstacle::Moves);
                clear = moving + shots.1 == 0;
                if clear {
                    continue;
                }
                Obstacle::Moves
            } else {
                clear = false;
                Obstacle::Stays
            };
            // The gate check over the units the tile's test found: one of them is a part of
            // the gate's chain.
            if gate {
                clear = on_tile.iter().any(|at| {
                    let unit = &self.units()[crate::map::index(*at)];
                    self.in_site(site, *at)
                        && self.obstacle(unit, (player, site.class), false) == found
                });
            }
        }
        assert!(tiles.count <= TILES_MAX, "the site's tiles were tested");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        clear
    }

    /// `FUN_0060cdcf`, the computer player's failed-build test on a build goal's site: each tile
    /// of the footprint in turn is blocked when the units staying on it (`GetTileBlockers`
    /// 00629759 with the goal's player and class) are two or more, or one that is not the site.
    /// Like BuildSiteClear the loop has no early exit, so the **last** tile's verdict is the
    /// answer.
    pub(crate) fn build_site_blocked(&self, player: u8, site: &Unit) -> bool {
        let tiles = self.site_tiles(site);
        let mut listed = crate::lookup::tile_units();
        let mut blocked = false;
        for &tile in &tiles.tiles[..tiles.count] {
            let count = self.listed_on(tile, &mut listed);
            let (staying, first) =
                self.classed(&listed[..count], (player, site.class), Obstacle::Stays);
            let only_site =
                first.is_some_and(|at| self.units()[crate::map::index(at)].id == site.id);
            let staying = staying + self.projectiles_in_way(tile, (player, site.class), false).0;
            blocked = staying >= 2 || (staying == 1 && !only_site);
        }
        assert!(tiles.count <= TILES_MAX, "the site's tiles were tested");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        blocked
    }

    /// How many of the units `on_tile` the classifier puts in `wanted`'s class for a `placing`
    /// building of `player`'s, with the ordered flag clear, and the first of them
    /// (`GetTileBlockers_00629759` for 2, `EEGetMovableTileUnits` 006297c1 for 1).
    fn classed(
        &self,
        on_tile: &[u32],
        (player, placing): (u8, u16),
        wanted: Obstacle,
    ) -> (usize, Option<u32>) {
        let mut found = (0usize, None);
        for &at in on_tile {
            let unit = &self.units()[crate::map::index(at)];
            if self.obstacle(unit, (player, placing), false) == wanted {
                found = (found.0 + 1, found.1.or(Some(at)));
            }
        }
        assert!(found.0 <= on_tile.len());
        assert_eq!(found.0 == 0, found.1.is_none(), "a first exactly when any");
        found
    }

    /// `ClearBuildSite` (0060d4d0), when BuildSiteClear fails on a site that is not a Farm:
    /// `MoveUnitsOffSite_0063892e(site, its class, its owner, its tile, 0)`. Each tile of the
    /// site in turn, each unit on its list newest first: a complex unit that is not a foundation
    /// waiting to begin (slot 22), and, unless it is an animal without attack, the site owner's
    /// own or one it is not at war with (`owner+0x9e4`) that is Idle, WaitForOpenPosition or
    /// GatherResource, and not a flier in the air, is asked to step off (unit slot 31) round
    /// that tile. **[gap]** A flier counts as in the air whatever its height (body `+0x15c`
    /// against the ground's), as `crate::sites` takes it.
    pub(super) fn clear_build_site(&mut self, site: u32) {
        let Some(found) = self.unit(site).copied() else { return };
        let tiles = self.site_tiles(&found);
        let mut listed = crate::lookup::tile_units();
        for &tile in &tiles.tiles[..tiles.count] {
            let count = self.listed_on(tile, &mut listed);
            for &at in &listed[..count] {
                let unit = self.units()[crate::map::index(at)];
                let class = *self.class_of(&unit);
                if !crate::units::is_complex(&class, unit.class) || waiting_to_begin(&unit) {
                    continue;
                }
                let animal = class.family == ANIMAL_FAMILY && class.attack == 0.0;
                let friendly = unit.owner == found.owner || !self.at_war(found.owner, unit.owner);
                let asked =
                    [action::IDLE, citizen::WAIT_FOR_OPEN_POSITION, citizen::GATHER_RESOURCE];
                if !animal && !(friendly && asked.contains(&unit.action)) {
                    continue;
                }
                if !class.can_fly {
                    self.step_off(at, (found.owner, found.class), tile, false);
                }
            }
        }
        assert!(tiles.count <= TILES_MAX, "the site's tiles were walked");
        assert_eq!(found.id, site);
    }

    /// `MoveUnitsOffSite_0063892e(none, class, player, tile, 1)`, the volcano's pre-cast slot
    /// (`EECCVolcano::Place` 004adde3, through CalamityPreCast's `FUN_0060e3c1`): with no site,
    /// the tiles are the class's square footprint from `tile` less half its side (floored, x
    /// outer and y inner); each unit listed on each tile, newest first, that is complex and not
    /// a foundation waiting to begin is asked off (unit slot 31) forced, without the friendly
    /// and action tests, unless it flies (**[gap]** as [`World::clear_build_site`]).
    pub(crate) fn clear_footprint_at(&mut self, class: u16, player: u8, tile: (u16, u16)) {
        let Some(size) = self.class(class).map(|c| c.tile_size.clamp(1, 16)) else { return };
        // `ROUND(size × 0.5)`, one less when that rounded up: half the side, floored.
        let half = size / 2;
        let origin = (i64::from(tile.0) - i64::from(half), i64::from(tile.1) - i64::from(half));
        let side = i64::from(self.map().side());
        let mut listed = crate::lookup::tile_units();
        for column in origin.0..origin.0 + i64::from(size) {
            for row in origin.1..origin.1 + i64::from(size) {
                if column < 0 || row < 0 || column >= side || row >= side {
                    continue;
                }
                let at = (u32::try_from(column).expect("on"), u32::try_from(row).expect("on"));
                let count = self.listed_on(at, &mut listed);
                for &index in &listed[..count] {
                    let unit = self.units()[crate::map::index(index)];
                    let kind = *self.class_of(&unit);
                    let complex = crate::units::is_complex(&kind, unit.class);
                    if complex && !waiting_to_begin(&unit) && !kind.can_fly && unit.alive {
                        self.step_off(index, (player, class), at, true);
                    }
                }
            }
        }
        assert!(size >= 1, "a footprint");
        assert!(half < size, "half a side");
    }

    /// Unit slot 31 (`EEComplexUnit::virtual_31` 005ed8c3): asked off `tile` for a `placing`
    /// building of `player`'s. A unit Idle, WaitForOpenPosition or GatherResource that can move
    /// (stats `+0xac` above 0), and is the player's own, not at war with it, an animal without
    /// attack, or `forced`, does so. Waiting for an open position, it looks for another waiting
    /// spot (`FindWaitingSpot` 0060fe7e) and, finding one, enters MoveToWaitingArea. Otherwise
    /// the ring of tiles at the building's footprint plus one round `tile` (column by column,
    /// the end columns whole, the others their two ends) is shuffled (`RandomShuffle_0042f21c`:
    /// a draw for each tile after the first) and taken from the back until one the unit may
    /// stand on (`IsTilePassableForUnit_0062c7c8`); the unit is given a location goal to its
    /// centre (kept behind when it was gathering) and enters PrepareToMove. Returns whether it
    /// was sent off that way.
    pub(crate) fn step_off(
        &mut self,
        index: u32,
        (player, placing): (u8, u16),
        tile: (u32, u32),
        forced: bool,
    ) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        let animal = class.family == ANIMAL_FAMILY && class.attack == 0.0;
        let asked = [action::IDLE, citizen::WAIT_FOR_OPEN_POSITION, citizen::GATHER_RESOURCE];
        let willing = unit.owner == player || !self.at_war(unit.owner, player) || animal || forced;
        if !asked.contains(&unit.action) || class.maximum_velocity <= 0.0 || !willing {
            return false;
        }
        if unit.action == citizen::WAIT_FOR_OPEN_POSITION {
            if let Some(spot) = self.find_waiting_spot(index) {
                self.unit_mut(index).spot = Some(spot);
                self.enter(index, citizen::MOVE_TO_WAITING_AREA);
            }
            return false;
        }
        let size = self.rules.classes[usize::from(placing)].tile_size.clamp(1, 16);
        let mut ring = [(0i32, 0i32); RING_MAX];
        let count = step_off_ring(tile, size, &mut ring);
        for i in 1..count {
            let j = self.random_below(u32::try_from(i + 1).expect("a small ring"));
            ring.swap(i, crate::map::index(j));
        }
        let unit = self.units()[crate::map::index(index)];
        let found = ring[..count].iter().rev().copied().find(|(x, y)| {
            let (Ok(x), Ok(y)) = (u32::try_from(*x), u32::try_from(*y)) else { return false };
            self.may_stand(&unit, (x, y))
        });
        let Some((x, y)) = found else { return false };
        let target = Target::location(
            u16::try_from(x).expect("on the map"),
            u16::try_from(y).expect("on the map"),
        );
        let gathering = unit.action == citizen::GATHER_RESOURCE;
        self.push_goal(index, Goal { target, player: false, attempts: 0 }, gathering);
        self.enter(index, action::PREPARE_TO_MOVE);
        assert!(count >= 16, "a ring round at least one tile");
        assert_eq!(self.units()[crate::map::index(index)].id, unit.id);
        true
    }
}

/// An Airport's tiles (`ListFootprintTiles_00635629`): its footprint `size` tiles square from
/// `(x, y)`, reaching four sides along its runway's `layout`: from `y` to `y + 4n` (+y), from
/// `y − 3n` to `y + n` (−y), from `x` to `x + 4n` (+x), or from `x − 3n` to `x + n` (−x). Returns
/// the columns and rows as half-open ranges. The original counts in unsigned words, so a start
/// below 0 wraps above the end and lists nothing; the port gives the empty range.
fn airport_span((x, y): (u32, u32), size: u32, layout: u8) -> ((u32, u32), (u32, u32)) {
    use super::airports::layout::{EAST, NORTH, SOUTH};
    assert!((1..=16).contains(&size), "a footprint side");
    let back = |at: u32| at.checked_sub(3 * size).unwrap_or(at + size);
    let span = match layout {
        NORTH => ((x, x + size), (y, y + 4 * size)),
        SOUTH => ((x, x + size), (back(y), y + size)),
        EAST => ((x, x + 4 * size), (y, y + size)),
        _ => ((back(x), x + size), (y, y + size)),
    };
    let area = (span.0.1 - span.0.0) * (span.1.1 - span.1.0);
    assert!(area == 4 * size * size || area == 0, "four footprints, or none");
    assert!(area as usize <= TILES_MAX, "a bounded footprint");
    span
}

/// Whether the unit is a foundation not yet begun (unit slot 22, byte `+0x345`).
fn waiting_to_begin(unit: &Unit) -> bool {
    crate::sight::waiting_to_begin(unit)
}

/// The ring unit slot 31 steps off to: the square `size + 1` tiles out round `tile`, column by
/// column from the lowest x; the end columns whole, low y to high, and the others their low
/// end then their high end. Returns how many tiles, `8 · size + 8`.
fn step_off_ring(tile: (u32, u32), size: u32, ring: &mut [(i32, i32); RING_MAX]) -> usize {
    assert!((1..=16).contains(&size), "a footprint side");
    let reach = i32::try_from(size).expect("small") + 1;
    let (x, y) = (i32::try_from(tile.0).expect("a tile"), i32::try_from(tile.1).expect("a tile"));
    let mut count = 0;
    for column in x - reach..=x + reach {
        if column == x - reach || column == x + reach {
            for row in y - reach..=y + reach {
                ring[count] = (column, row);
                count += 1;
            }
        } else {
            ring[count] = (column, y - reach);
            ring[count + 1] = (column, y + reach);
            count += 2;
        }
    }
    assert_eq!(count, crate::map::index(8 * size + 8), "every tile of the ring once");
    assert!(count <= RING_MAX);
    count
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::citizens::tests::with_fixture;
    use super::*;

    /// The fixture's citizen (class 2) as a land citizen, a complex unit (unit class 6), and
    /// its town center (class 4) as a building (2).
    fn kinds(fixture: &mut crate::world::tests::Fixture) {
        fixture.classes[2].unit_class = 6;
        fixture.classes[4].unit_class = 2;
    }

    /// The ring unit slot 31 builds for a one-tile footprint round tile (3, 3): the square two
    /// tiles out, its end columns whole and the others their two ends, sixteen tiles in the
    /// order `005ed8c3` pushes them.
    #[test]
    fn the_step_off_ring_is_built_column_by_column() {
        let mut ring = [(0, 0); RING_MAX];
        let count = step_off_ring((3, 3), 1, &mut ring);
        assert_eq!(count, 16);
        let expected = [
            (1, 1),
            (1, 2),
            (1, 3),
            (1, 4),
            (1, 5),
            (2, 1),
            (2, 5),
            (3, 1),
            (3, 5),
            (4, 1),
            (4, 5),
            (5, 1),
            (5, 2),
            (5, 3),
            (5, 4),
            (5, 5),
        ];
        assert_eq!(ring[..count], expected);
        assert_eq!(step_off_ring((10, 10), 3, &mut ring), 32, "8 · 3 + 8");
        assert_eq!(ring[0], (6, 6), "four tiles out from the low corner");
    }

    /// A gate site lists a tile for every part of its chain, from the head (the middle of
    /// (4..8, 5), then the doors 1 and 3, then the posts 0 and 4), whichever part is asked of.
    /// So BuildSiteValid meets an enemy that stays on a post's tile; BuildSiteClear answers for
    /// the last tile, post 4's, where a part of the chain stands, whatever stands on the head's;
    /// asked of post 4 itself, whose tile is last, a unit on it that would move is in the way;
    /// and `FUN_0060cdcf` finds that last tile blocked by a part that is not the site.
    #[test]
    fn a_gate_site_lists_every_part_of_its_chain() {
        use super::super::gates::tests::{gate_at, with_gate};
        with_gate(|world| {
            let parts = gate_at(world, 1, (6, 5));
            let head = *world.unit(parts[2]).unwrap();
            let post = *world.unit(parts[4]).unwrap();
            for site in [&head, &post] {
                let tiles = world.site_tiles(site);
                assert_eq!(tiles.tiles[..tiles.count], [(6, 5), (5, 5), (7, 5), (4, 5), (8, 5)]);
            }
            assert!(world.build_site_valid(1, &head), "its own parts are passed over");
            assert!(world.build_site_blocked(1, &head), "a post is not the head");
            assert!(!world.build_site_blocked(1, &post), "the post itself");
            world.spawn(1, 2, 6.5, 5.5, None).unwrap();
            assert!(world.build_site_clear(1, &head), "the head's tile is not the last");
            assert!(world.build_site_clear(1, &post), "nor for the post");
            world.spawn(1, 2, 8.5, 5.5, None).unwrap();
            assert!(!world.build_site_clear(1, &post), "one that would move on the last tile");
            assert!(world.build_site_valid(1, &head), "they would move");
            assert!(world.at_war(1, 2), "enemies");
            world.spawn(2, 2, 4.5, 5.5, None).unwrap();
            assert!(!world.build_site_valid(1, &head), "an enemy stays on post 0's tile");
        });
    }

    /// A town center site (class 4, three tiles) of player 0's with an idle citizen of its own
    /// on its last tile (8, 7): the tile has a unit that would move, so BuildSiteClear fails,
    /// while BuildSiteValid holds (nothing stays). Clearing the site asks the citizen off: the
    /// ring four tiles round its tile (32 tiles) is shuffled with 31 draws, and the citizen gets
    /// a location goal on that ring and starts to move. The site is clear once it has gone. A
    /// world-owned citizen at war with player 0 on the same tile is not asked and draws nothing.
    #[test]
    fn an_idle_citizen_on_the_site_is_asked_off_it() {
        let mut runs = [(0u64, 0u32); 2];
        for run in &mut runs {
            with_fixture(kinds, |world| {
                let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
                let citizen = world.spawn(0, 2, 8.5, 7.5, None).unwrap();
                world.step();
                let found = *world.unit(site).unwrap();
                assert_eq!(world.unit(citizen).unwrap().action, action::IDLE);
                assert!(!world.build_site_clear(0, &found), "a mover on the last tile");
                assert!(world.build_site_valid(0, &found), "nothing stays");
                let before = world.random_state();
                world.clear_build_site(site);
                let after = world.random_state();
                let mut random = rts_engine::random::Random::with_state(before);
                for i in 1..32 {
                    random.integer_stored(0, i);
                }
                assert_eq!(random.state(), after, "31 draws for 32 tiles");
                let unit = *world.unit(citizen).unwrap();
                let Target::Location { x, y, .. } = unit.goal.target else {
                    panic!("a location goal: {:?}", unit.goal)
                };
                let (dx, dy) = (i32::from(x) - 8, i32::from(y) - 7);
                assert_eq!(dx.abs().max(dy.abs()), 4, "on the ring four tiles out");
                assert!(!unit.goal.player, "the citizen's own move");
                for _ in 0..200 {
                    world.step();
                }
                let found = *world.unit(site).unwrap();
                assert!(world.build_site_clear(0, &found), "the citizen has gone");
                *run = (world.checksum(), world.random_state());
            });
        }
        assert_eq!(runs[0], runs[1], "the same seed, the same game");
        with_fixture(kinds, |world| {
            world.set_war(0, 1, true);
            world.set_war(1, 0, true);
            let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
            let enemy = world.spawn(1, 2, 8.5, 7.5, None).unwrap();
            let before = world.random_state();
            world.clear_build_site(site);
            assert_eq!(world.random_state(), before, "not asked, nothing drawn");
            assert!(!world.unit(enemy).unwrap().goal.is_some(), "no goal given");
        });
    }

    /// BuildSiteClear answers for the last tile alone (the original's loop has no exit): a
    /// mover on the site's first tile (6, 5) leaves it clear, one on its last tile does not.
    /// A Farm (class 42) is always clear.
    #[test]
    fn only_the_last_tile_decides_whether_a_site_is_clear() {
        with_fixture(kinds, |world| {
            let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
            world.spawn(0, 2, 6.5, 5.5, None).unwrap();
            let found = *world.unit(site).unwrap();
            assert_eq!(world.site_tiles(&found).tiles[8], (8, 7), "the last tile");
            assert!(world.build_site_clear(0, &found), "only the first tile has a unit");
            world.spawn(0, 2, 8.5, 7.5, None).unwrap();
            assert!(!world.build_site_clear(0, &found), "the last tile has one");
            let mut farm = found;
            farm.class = FARM;
            assert!(world.build_site_clear(0, &farm), "a Farm is always clear");
        });
    }

    /// A shot in flight over the site's last tile holds the builder, an enemy's or the player's
    /// own, and one spent there does not (`FUN_0062e5d2`, `World::projectiles_in_way`); neither
    /// makes the site invalid. The shot is of class 2, which the test does not ask to fly.
    #[test]
    fn a_shot_in_flight_over_a_site_holds_its_builder() {
        with_fixture(kinds, |world| {
            world.set_war(0, 1, true);
            let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
            let found = *world.unit(site).unwrap();
            assert!(world.build_site_clear(0, &found), "nothing on it");
            let mut shot =
                crate::shots::Shot { projectile: 2, id: 0x0100_00e7, ..Default::default() };
            world.joined = world.joined.max(1);
            (shot.source.owner, shot.activation) = (1, world.joined);
            (shot.source.x, shot.source.y) = (8.5, 7.5);
            (world.shots[0], world.shot_count) = (shot, 1);
            assert_eq!(world.projectiles_on((8, 7)), 1, "over the last tile");
            assert!(!world.build_site_clear(0, &found), "an enemy's holds him");
            assert!(world.build_site_valid(0, &found), "but it will move");
            world.shots[0].source.owner = 0;
            assert!(!world.build_site_clear(0, &found), "so does his own side's");
            world.shot_count = 0;
            let spent = crate::remains::Remains {
                id: shot.id,
                class: 2,
                tile: (8, 7),
                action: crate::death::UNIT_ROTTING,
                ..Default::default()
            };
            (world.remains[0], world.remains_count) = (spent, 1);
            assert_eq!(world.projectiles_on((8, 7)), 1, "listed still");
            assert!(world.build_site_clear(0, &found), "a spent one is not in the way");
            // A missile keeps its hit points until it is deleted (00605e9b), and its physics
            // action is no longer 0: an enemy's stays in the way, the player's own can move.
            world.set_war(1, 0, true);
            (world.remains[0].owner, world.remains[0].hit_points) = (1, 1);
            assert!(!world.build_site_valid(0, &found), "an enemy missile that has landed");
            assert!(world.build_site_blocked(0, &found), "blocks the site");
            world.remains[0].owner = 0;
            assert!(world.build_site_valid(0, &found), "his own does not");
            assert!(!world.build_site_clear(0, &found), "but holds him");
            world.remains_count = 0;
        });
    }

    /// BuildSiteValid fails when a building that stays (a finished town center, class 4) of
    /// the world's covers one of the site's tiles, whichever tile it is.
    #[test]
    fn a_building_on_the_site_makes_it_invalid() {
        with_fixture(kinds, |world| {
            let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
            let found = *world.unit(site).unwrap();
            assert!(world.build_site_valid(0, &found));
            world.spawn(1, 4, 5.5, 4.5, None).unwrap();
            assert!(!world.build_site_valid(0, &found), "its square (4..=6, 3..=5) holds (6, 5)");
        });
    }

    /// An Airport's tiles (`ListFootprintTiles_00635629`) for a two-tile footprint at (20, 30):
    /// four footprints along its runway, from the anchor for +y and +x, ending one footprint past
    /// it for −y and −x; a start that would fall below 0 lists nothing, as the original's
    /// unsigned loop does.
    #[test]
    fn an_airports_tiles_run_along_its_runway() {
        use super::super::airports::layout::{EAST, NORTH, SOUTH, WEST};
        assert_eq!(airport_span((20, 30), 2, NORTH), ((20, 22), (30, 38)));
        assert_eq!(airport_span((20, 30), 2, SOUTH), ((20, 22), (24, 32)));
        assert_eq!(airport_span((20, 30), 2, EAST), ((20, 28), (30, 32)));
        assert_eq!(airport_span((20, 30), 2, WEST), ((14, 22), (30, 32)));
        let ((x0, x1), _) = airport_span((5, 30), 2, WEST);
        assert_eq!(x0, x1, "x − 6 below 0: no tiles");
    }
}

//! Each player's towns as the original keeps them through the game (`EETown`, the vector at
//! `player+0x7d0`; `notes/computer_players.md` 5.4.2, `notes/players.md` 9.11). A town is an AI
//! area (`EEAIArea`, 0x9c bytes) of one player's immobile buildings: a sparse point set of their
//! tiles, the hull kept over it, and counters. Computer players and triggers read the list
//! (`crate::computer::towns`); its patrol groups' points are `crate::town_patrols`'.
//!
//! **Who joins** (`CanBuildingJoinTowns_004a6e54`) **[sure]**: a unit on the map (`+0x14`), not of
//! family 35, a building (class slot 0x54) or of unit class 0x13, with no speed, a wall only for
//! a person's player (`+0x9b8`), standing on a land area (record `+0xd8` 1).
//!
//! **Who takes it** (`EETown::AcceptsBuilding_004a7295`) **[sure]**: a town of its owner that is
//! empty, or on whose continent it stands (or the town has none) and whose kept hull holds its
//! tile or comes within 16 tiles (`+0x94` 0x100, squared) by the hull's nearest point
//! (`EEAIArea::GetClosestHullPoint` 004113e2, `crate::herds::closest_on_hull`).
//!
//! **Founding, joining, merging** (`AddBuildingToTowns_00554f11`) **[sure, disassembled]**: the
//! towns are asked from the back. None takes it: a new town with the next id of the world's
//! counter (`+0xb6c`). One: it joins. Several: the keeper is the one with the most tiles
//! (`+0x1c`), a tie to the earliest in the list (the accepting list's back, then the rest from
//! its second last down, strictly more); every other merges into it (`EETown::Merge` 004a6ace:
//! counters summed, tiles inserted, the hull left as it was), its patrol points are deleted and
//! it leaves the list. Then the keeper takes the building (`BuildPatrolGroup_004a6817`).
//!
//! **Taking a building** (004a6817): the tile is added (`EETown::AddTile` 004a69e3: the town's
//! continent from its first tile; a tile outside the kept hull, or one of its vertices, rebuilds
//! the set exactly over its points and the hull, `EEAIArea::AddPoint` 00411242, and outside a
//! load the near-water flag; a tile inside the hull and not a vertex is only inserted). Outside a
//! load the patrol group is found or made and synced to the hull. Then the counters: `+0x7c`
//! walls, whose threat counts a tenth (truncated `·0.1f`), `+0x88` Docks and Navy Yards (objects
//! 0x24, 0x41), `+0x8c` Airports (0x42), `+0x84` wonders (tech kind 4), `+0x80` the others,
//! `+0x90` all, `+0x78` the summed threat values.
//!
//! **Losing a building** (`EEPlayer::OnUnitKilled` 0055c397 → `RemoveBuildingFromTowns_00559eca`
//! → `EETown::RemoveBuilding_004a6eef` → `RemoveHullTile` 004a7111) **[sure, disassembled]**: each
//! town from the back whose hull and set hold the tile drops it; a hull vertex rebuilds the hull
//! (not the set's columns) and, outside a load, the flag and the patrol group. The counters'
//! decrement is an original bug, kept: each writes back the value it read, so only the size
//! falls. An emptied town leaves the list; towns never split.
//!
//! **The sparse set** (`U2DSparseArrayPointContainer`, `rts_engine::points`): its array of
//! columns grows as tiles arrive and never shrinks; a tile at x 0 left of the array is dropped
//! (`Insert` 100602a8). The random point draws over that array (`rts_engine::points::Spanned`).
//! The centre (`+0x44/+0x48`) is the hull's centroid (`U2DPolygon::ComputeCentroid` 004161b8):
//! each vertex's `x / n` summed in single precision from the last vertex, truncated.
//!
//! **When** **[sure for the calls]**: a file's load passes every unit of each player from 1, in
//! its list's order, under the loading flag (`EEPlayer::Update` slot 8, 0055a091), so no group is
//! made; the set-up sets every town's flag (`EEPlayer::RestartTowns` 00559117); the start raises
//! the joins' switch (`DAT_00918e94`'s fourth byte, `RestartLoadedGame_0065f4c6`), after which a
//! building gained (`OnUnitGained` 00555ce7) joins and a building killed leaves.
//!
//! A unit changing hands (`ChangeUnitOwner_00638670`) joins its new owner's towns as it is gained,
//! then leaves its old owner's as the old unit is killed ([`World::town_lost_to`]; the port takes
//! it from another player's before, as neither player's towns read the other's).
//!
//! Port deviations, each marked: the start's patrol points are still `crate::start`'s, made over
//! its own rebuilt towns; a town's group is found again from its points' tiles; the port's
//! copies of a town's group follow each sync (`crate::town_patrols`), and a unit whose
//! head goal patrols a merged town's group patrols the keeper's (`World::patrols_join_keeper`);
//! the area registry's serial
//! (`DAT_00917ccc`) is not kept. A random map's buildings join as `CreatePlayers` makes each
//! player's: `World::start_agreed` lowers the joins' switch over the generator's units and raises
//! it after them (`notes/players.md` 9.13), and nothing sweeps them.

use crate::units::Unit;
use crate::world::{PLAYER_COUNT_MAX, World};

/// Towns one player keeps at most **[port]**. The original's list grows. No bound follows from
/// the map: a town lies more than sixteen tiles from the others only as it is founded, and only
/// from those of its own continent. The saved games hold up to 20, so this is six times that; a
/// further town stops the game rather than be left out, as the lists below do.
pub const TOWNS_MAX: usize = 128;
/// Tiles of one player's towns at most **[port]**, as many as its pool of units
/// (`crate::computer::personnel`), since a building brings one. The saved games hold up to 854.
/// With the vertices it is what a caller's list of both holds.
pub const TILES_MAX: usize = 4096;
/// The vertices of one player's towns' hulls at most **[port]**: eight a town. The saved games
/// hold up to 95.
pub const VERTICES_MAX: usize = 8 * TOWNS_MAX;
/// The squared distance in tiles within which a town takes a building (`+0x94`).
const REACH_SQUARED: i64 = 0x100;
/// Ambient scenery's family, which never joins (`+0x4c4`).
const AMBIENT_FAMILY: i32 = 35;
/// The unit class that joins without being a building (`+0x4b4`).
const JOINING_UNIT_CLASS: i32 = 0x13;
/// Docks and Navy Yards, then Airports (`+0x4b8`).
const DOCKS: [u16; 2] = [0x24, 0x41];
const AIRPORT: u16 = 0x42;
/// A wall's share of its threat value in its town's size (`DAT_008254f0`).
const WALL_SHARE: f32 = 0.1;

const _: () = assert!(REACH_SQUARED == 16 * 16, "sixteen tiles");
const _: () = assert!(TOWNS_MAX < u8::MAX as usize && TILES_MAX < u16::MAX as usize);

/// One town's record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Town {
    /// Its id from the world's counter (`+0x74`).
    pub id: u32,
    /// The continent of its first tile (`+0x70`).
    pub area: u16,
    /// Its point set's tiles (`+0x1c`) and its kept hull's vertices.
    pub tiles: u16,
    pub vertices: u16,
    /// Its patrol group (`+0x6c`), 0 for none: the id of the town that made it, which no other
    /// town ever has. Two towns can hold one group (`FUN_004a6cb4`).
    pub group: u32,
    /// Whether a water area beside its continent comes within ten tiles (`+0x98`).
    pub near_water: bool,
    /// `+0x78`, `+0x7c`, `+0x80`, `+0x84`, `+0x88`, `+0x8c`, `+0x90`.
    pub size: u32,
    pub walls: u32,
    pub others: u32,
    pub wonders: u32,
    pub docks: u32,
    pub airports: u32,
    pub buildings: u32,
    /// The set's array: its first column's x and its column count.
    pub span: (i32, u32),
    /// The kept hull's box, `(x_min, y_min, x_max, y_max)`, and centroid.
    pub bounds: (i32, i32, i32, i32),
    pub centre: (i32, i32),
}

/// A tile of a town's set or hull, by the town's id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Tile {
    town: u32,
    x: u16,
    y: u16,
}

impl Tile {
    fn of(town: u32, (x, y): (i32, i32)) -> Tile {
        let tile =
            Tile { town, x: u16::try_from(x).unwrap_or(0), y: u16::try_from(y).unwrap_or(0) };
        assert!(x >= 0 && y >= 0, "a tile of the map");
        assert!(i32::from(tile.x) == x && i32::from(tile.y) == y, "a tile fits");
        tile
    }

    fn point(self) -> (i32, i32) {
        let point = (i32::from(self.x), i32::from(self.y));
        assert!(point.0 >= 0 && point.1 >= 0, "a tile of the map");
        assert!(self.town != 0, "a town's tile");
        point
    }
}

/// One player's towns: the list in its order, every town's tiles sorted by town id and then
/// (x, y), and every town's hull vertices grouped by town id, each in the hull's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerTowns {
    towns: [Town; TOWNS_MAX],
    count: u8,
    tiles: [Tile; TILES_MAX],
    tile_count: u16,
    vertices: [Tile; VERTICES_MAX],
    vertex_count: u16,
}

/// Every player's towns; whether the joins are on (`DAT_00918e94`'s fourth byte), which a
/// world starts with until a game's load or a random map's set-up turns them off **[port]**;
/// and whether the list was built for the game (by a load or a start), which the readers need
/// before they take it over the towns rebuilt from the buildings (`crate::computer::towns`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TownLists {
    players: [PlayerTowns; PLAYER_COUNT_MAX],
    on: bool,
    listed: bool,
    /// Patrol points the towns' syncs made, a running count for the callers (not saved).
    pub(crate) made: u32,
    /// While a flush runs past its placements, each player's next serial as they ended; none
    /// (`u32::MAX`) otherwise, so between ticks (not saved). A point with a later id waits for the
    /// world's list until the next flush ([`World::flush_additions`]).
    pub(crate) flush_serials: [u32; PLAYER_COUNT_MAX],
    /// The town points killed in the flush that made them, which stay on the world's list and on
    /// their tiles' lists ([`World::apart_on`]); the checksum has their terms
    /// (`crate::patrol::Patrols::retired_term`). Nothing takes one off in play.
    pub(crate) dropped: [crate::start::TownPoint; DROPPED_MAX],
    pub(crate) dropped_count: u16,
    /// The town points placed before and deleted since the last flush: off the table, but on
    /// their tiles' lists until the flush's deletions (`DeleteQueuedUnits` 0055f947), so whoever
    /// walks a list in the rest of the tick meets them ([`World::apart_on`]). Empty between
    /// ticks, so nothing saves it.
    leaving: [crate::start::TownPoint; LEAVING_MAX],
    leaving_count: u16,
}

/// The dropped points kept (port-only bound). They only grow, by 101 in 19,520 ticks of the
/// party's ten-seat game of 2026-12-24, some 370 an hour, so this lasts two days of such play;
/// past it the game stops.
const DROPPED_MAX: usize = 20_480;
/// The points deleted in one tick kept to its end: those placed before it, which the towns'
/// table held.
const LEAVING_MAX: usize = crate::start::TOWN_POINTS_MAX;
/// The bit of a save's first word that says dropped points follow the players' towns.
const DROPPED_FLAG: u32 = 4;
/// The bit that says each has its listing stamp after its tile (version 303).
const STAMPED_FLAG: u32 = 8;
/// The flag that each town's patrol group follows its words, set when a town has one. Without it
/// a grouped town's group is its own (`World::name_older_groups`).
const GROUPS_FLAG: u32 = 16;

impl TownLists {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world's tables")]
    pub const EMPTY: TownLists = TownLists {
        players: [PlayerTowns::EMPTY; PLAYER_COUNT_MAX],
        on: true,
        listed: false,
        made: 0,
        flush_serials: [u32::MAX; PLAYER_COUNT_MAX],
        dropped: [crate::start::TownPoint::NONE; DROPPED_MAX],
        dropped_count: 0,
        leaving: [crate::start::TownPoint::NONE; LEAVING_MAX],
        leaving_count: 0,
    };

    /// Puts `tile` in town `t` of `player`'s set and not on its hull, as a merge does.
    #[cfg(test)]
    pub(crate) fn hold_tile(&mut self, player: u8, t: usize, tile: (i32, i32)) -> bool {
        self.players[usize::from(player)].insert(t, tile)
    }

    /// Leaves every town of `player`'s with no patrol group, as a player made afresh has them
    /// (`crate::seated`).
    pub(crate) fn ungroup(&mut self, player: u8) {
        let towns = &mut self.players[usize::from(player)];
        let count = usize::from(towns.count);
        towns.towns[..count].iter_mut().for_each(|town| town.group = 0);
        assert!(player != 0, "the world's slot is nobody's seat");
        assert!(count <= TOWNS_MAX, "a bounded table");
    }

    /// Forgets every town, as a new world starts. What lies past a count is never read.
    pub(crate) fn reset(&mut self) {
        for player in &mut self.players {
            player.towns = [Town::default(); TOWNS_MAX];
            (player.count, player.tile_count, player.vertex_count) = (0, 0, 0);
        }
        (self.on, self.listed, self.made) = (true, false, 0);
        self.flush_serials = [u32::MAX; PLAYER_COUNT_MAX];
        (self.dropped_count, self.leaving_count) = (0, 0);
        assert!(self.players.iter().all(|p| p.towns().is_empty()), "no town left");
        assert!(self.on && !self.listed, "as a world starts");
    }

    /// Keeps `point`, dropped in the flush that made it, where it stands.
    pub(crate) fn drop_point(&mut self, point: crate::start::TownPoint) {
        assert!(point.id != 0, "a point made in play");
        let at = usize::from(self.dropped_count);
        assert!(at < DROPPED_MAX, "room for a dropped point");
        self.dropped[at] = point;
        self.dropped_count += 1;
    }

    /// Whether the tick's flush runs, past its placements (`World::flush_additions`).
    pub(crate) fn flushing(&self) -> bool {
        let flushing = self.flush_serials[0] != u32::MAX;
        assert!(self.flush_serials.iter().all(|s| (*s != u32::MAX) == flushing), "all or none");
        flushing
    }

    /// Keeps `point`, listed and now deleted, on its tile until the flush.
    pub(crate) fn point_leaves(&mut self, point: crate::start::TownPoint) {
        assert!(!point.waiting, "one still waiting is on no list");
        let at = usize::from(self.leaving_count);
        assert!(at < LEAVING_MAX, "each was placed before the tick");
        self.leaving[at] = point;
        self.leaving_count += 1;
    }

    /// The points deleted since the last flush, still on their tiles.
    pub(crate) fn leaving_points(&self) -> &[crate::start::TownPoint] {
        assert!(usize::from(self.leaving_count) <= LEAVING_MAX, "a bounded table");
        let points = &self.leaving[..usize::from(self.leaving_count)];
        assert!(points.iter().all(|p| !p.waiting), "each was listed");
        points
    }

    /// The flush's deletions take the leaving points off their tiles (0055f947).
    pub(crate) fn points_left(&mut self) {
        assert!(usize::from(self.leaving_count) <= LEAVING_MAX, "a bounded table");
        self.leaving_count = 0;
        assert!(self.leaving_points().is_empty(), "none between ticks");
    }

    /// The points dropped in the flushes that made them, in the order dropped.
    pub(crate) fn dropped_points(&self) -> &[crate::start::TownPoint] {
        assert!(usize::from(self.dropped_count) <= DROPPED_MAX, "a bounded table");
        let points = &self.dropped[..usize::from(self.dropped_count)];
        assert!(points.iter().all(|p| p.id != 0), "each made in play");
        points
    }

    /// What decides later play (`crate::world::fields`): the switches, then each player's
    /// towns, tiles and vertices up to their counts. `made` counts for the callers alone, and
    /// `flush_serials` and `leaving` hold nothing between ticks.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let TownLists { players, on, listed, .. } = self;
        let lists = players.iter().map(|player| {
            let PlayerTowns { towns: _, count: _, tiles, tile_count, vertices, vertex_count } =
                player;
            let tiles = &tiles[..usize::from(*tile_count)];
            (player.towns(), tiles, &vertices[..usize::from(*vertex_count)])
        });
        assert_eq!(players.len(), PLAYER_COUNT_MAX, "every slot");
        assert!(players.iter().all(|p| usize::from(p.count) <= TOWNS_MAX), "bounded lists");
        let dropped = self.dropped_points().iter().map(|p| (p.owner, p.tile, p.id, p.listed));
        (on, listed, crate::digest::Each(lists), crate::digest::Each(dropped))
    }

    /// The words a save keeps: the switch, then each player's towns, tiles and vertices, then
    /// the dropped points when there are any (the third flag, version 297).
    pub(crate) fn words(&self, visit: &mut dyn FnMut(u32)) {
        let dropped = self.dropped_points();
        let any = u32::from(!dropped.is_empty()) * (DROPPED_FLAG | STAMPED_FLAG);
        let grouped = self.players.iter().any(|p| p.towns().iter().any(|t| t.group != 0));
        let groups = u32::from(grouped) * GROUPS_FLAG;
        visit(u32::from(self.on) | u32::from(self.listed) << 1 | any | groups);
        for player in &self.players {
            visit(u32::from(player.count));
            for town in player.towns() {
                town_words(town, visit);
                if grouped {
                    visit(town.group);
                }
            }
            for (pool, count) in [
                (&player.tiles[..], player.tile_count),
                (&player.vertices[..], player.vertex_count),
            ] {
                visit(u32::from(count));
                for tile in &pool[..usize::from(count)] {
                    visit(tile.town);
                    visit(u32::from(tile.x) | u32::from(tile.y) << 16);
                }
            }
        }
        if !dropped.is_empty() {
            visit(u32::from(self.dropped_count));
            for point in dropped {
                visit(point.id);
                visit(u32::from(point.owner));
                visit(u32::from(point.tile.0) | u32::from(point.tile.1) << 16);
                visit(point.listed);
            }
        }
        assert!(self.players.len() == PLAYER_COUNT_MAX, "every slot");
        assert!(self.players.iter().all(|p| usize::from(p.count) <= TOWNS_MAX), "bounded lists");
    }

    /// Reads the lists as [`TownLists::words`] wrote them, into `into` when given; false for
    /// words no list holds. One player is read at a time, so nothing is written past a bad one.
    #[allow(clippy::large_stack_arrays, reason = "a load's, no allocation")]
    pub(crate) fn read(
        next: &mut dyn FnMut() -> Option<u32>,
        mut into: Option<&mut TownLists>,
    ) -> bool {
        let Some(flags) = next().filter(|f| *f <= 3 + DROPPED_FLAG + STAMPED_FLAG + GROUPS_FLAG)
        else {
            return false;
        };
        let (on, listed) = (flags & 1 == 1, flags & 2 == 2);
        for slot in 0..PLAYER_COUNT_MAX {
            let mut player = PlayerTowns::EMPTY;
            if read_player(next, &mut player, flags & GROUPS_FLAG != 0).is_none()
                || !player.consistent()
            {
                return false;
            }
            if let Some(lists) = into.as_deref_mut() {
                lists.players[slot] = player;
            }
        }
        let mut dropped = [crate::start::TownPoint::NONE; DROPPED_MAX];
        let read = if flags & DROPPED_FLAG == 0 {
            Some(0)
        } else {
            read_dropped(next, &mut dropped, flags & STAMPED_FLAG != 0)
        };
        let Some(dropped_count) = read else { return false };
        if let Some(lists) = into.as_deref_mut() {
            (lists.on, lists.listed) = (on, listed);
            (lists.dropped, lists.dropped_count) = (dropped, dropped_count);
            assert!(lists.players.iter().all(PlayerTowns::consistent), "checked as read");
        }
        assert!(into.is_none_or(|l| l.on == on), "the switch as read");
        true
    }

    /// Folds the lists into `digest`.
    pub(crate) fn hash(&self, digest: u64) -> u64 {
        let mut hash = digest;
        let mut words = 0u32;
        self.words(&mut |word| {
            words += 1;
            for byte in word.to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        });
        assert!(self.players.len() == PLAYER_COUNT_MAX, "every slot");
        assert!(
            words > 3 * u32::try_from(PLAYER_COUNT_MAX).expect("small"),
            "three counts a player"
        );
        hash
    }
}

/// Reads the dropped points as [`TownLists::words`] wrote them: how many, or `None` for words
/// that hold none.
fn read_dropped(
    next: &mut dyn FnMut() -> Option<u32>,
    dropped: &mut [crate::start::TownPoint; DROPPED_MAX],
    stamped: bool,
) -> Option<u16> {
    let fits = |count: &u32| (1..=DROPPED_MAX).contains(&crate::map::index(*count));
    let count = next().filter(fits)?;
    for point in &mut dropped[..crate::map::index(count)] {
        let id = next().filter(|id| *id != 0)?;
        let owner = u8::try_from(next()?).ok().filter(|o| usize::from(*o) < PLAYER_COUNT_MAX)?;
        let word = next()?;
        let tile = ((word & 0xffff) as u16, (word >> 16) as u16);
        let listed = if stamped { next()? } else { 0 };
        let none = crate::start::TownPoint::NONE;
        let (killed, stray) = (true, true);
        *point = crate::start::TownPoint { owner, tile, id, killed, stray, listed, ..none };
    }
    assert!(count > 0, "the flag says so");
    assert!(crate::map::index(count) <= DROPPED_MAX, "a bounded table");
    u16::try_from(count).ok()
}

/// A town's fields as saved, in order.
fn town_words(town: &Town, visit: &mut dyn FnMut(u32)) {
    let flags = u32::from(town.group != 0) | u32::from(town.near_water) << 1;
    let counts = u32::from(town.tiles) | u32::from(town.vertices) << 16;
    let words = [
        town.id,
        u32::from(town.area) | flags << 16,
        counts,
        town.size,
        town.walls,
        town.others,
        town.wonders,
        town.docks,
        town.airports,
        town.buildings,
        unsigned(town.span.0),
        town.span.1,
    ];
    words.iter().for_each(|w| visit(*w));
    let bounds = [town.bounds.0, town.bounds.1, town.bounds.2, town.bounds.3];
    bounds.iter().chain(&[town.centre.0, town.centre.1]).for_each(|w| visit(unsigned(*w)));
    assert!(town.id != 0, "a town has an id");
    assert!(town.vertices <= town.tiles.max(town.vertices), "counted");
}

/// One player's towns, tiles and vertices as [`TownLists::words`] wrote them.
fn read_player(
    next: &mut dyn FnMut() -> Option<u32>,
    player: &mut PlayerTowns,
    groups: bool,
) -> Option<()> {
    let count = usize::try_from(next()?).ok().filter(|c| *c <= TOWNS_MAX)?;
    for town in &mut player.towns[..count] {
        *town = read_town(next)?;
        if groups {
            let grouped = town.group != 0;
            town.group = next().filter(|group| (*group != 0) == grouped)?;
        }
    }
    player.count = u8::try_from(count).ok()?;
    for vertices in [false, true] {
        let pool: &mut [Tile] = if vertices { &mut player.vertices } else { &mut player.tiles };
        let count = usize::try_from(next()?).ok().filter(|c| *c <= pool.len())?;
        for tile in &mut pool[..count] {
            let town = next()?;
            let [x0, x1, y0, y1] = next()?.to_le_bytes();
            *tile = Tile { town, x: u16::from_le_bytes([x0, x1]), y: u16::from_le_bytes([y0, y1]) };
        }
        let count = u16::try_from(count).ok()?;
        if vertices { player.vertex_count = count } else { player.tile_count = count }
    }
    assert!(usize::from(player.count) <= TOWNS_MAX, "a bounded list");
    assert!(usize::from(player.tile_count) <= TILES_MAX, "a bounded pool");
    assert!(usize::from(player.vertex_count) <= player.vertices.len(), "bounded hulls");
    Some(())
}

/// A town as [`town_words`] wrote it.
fn read_town(next: &mut dyn FnMut() -> Option<u32>) -> Option<Town> {
    let mut words = [0u32; 18];
    for word in &mut words {
        *word = next()?;
    }
    let flags = words[1] >> 16;
    if words[0] == 0 || flags > 3 {
        return None;
    }
    let signed = |at: usize| i32::from_ne_bytes(words[at].to_ne_bytes());
    let town = Town {
        id: words[0],
        area: (words[1] & 0xffff) as u16,
        group: if flags & 1 == 1 { words[0] } else { 0 },
        near_water: flags & 2 == 2,
        tiles: (words[2] & 0xffff) as u16,
        vertices: (words[2] >> 16) as u16,
        size: words[3],
        walls: words[4],
        others: words[5],
        wonders: words[6],
        docks: words[7],
        airports: words[8],
        buildings: words[9],
        span: (signed(10), words[11]),
        bounds: (signed(12), signed(13), signed(14), signed(15)),
        centre: (signed(16), signed(17)),
    };
    assert!(town.id != 0, "checked above");
    assert!(flags <= 3, "two flags");
    Some(town)
}

impl PlayerTowns {
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    pub const EMPTY: PlayerTowns = PlayerTowns {
        towns: [Town {
            id: 0,
            area: 0,
            tiles: 0,
            vertices: 0,
            group: 0,
            near_water: false,
            size: 0,
            walls: 0,
            others: 0,
            wonders: 0,
            docks: 0,
            airports: 0,
            buildings: 0,
            span: (0, 0),
            bounds: (0, 0, 0, 0),
            centre: (0, 0),
        }; TOWNS_MAX],
        count: 0,
        tiles: [Tile { town: 0, x: 0, y: 0 }; TILES_MAX],
        tile_count: 0,
        vertices: [Tile { town: 0, x: 0, y: 0 }; VERTICES_MAX],
        vertex_count: 0,
    };

    /// The group of the town with `tile` on its hull, else of the first with it among its tiles;
    /// 0 for none.
    pub(crate) fn group_with(&self, tile: (i32, i32)) -> u32 {
        let of = |pool: &[Tile]| {
            let holds = |t: &&Town| pool.contains(&Tile::of(t.id, tile));
            self.towns().iter().filter(|t| t.group != 0).find(holds).map(|t| t.group)
        };
        let hull = of(&self.vertices[..usize::from(self.vertex_count)]);
        let group = hull.or_else(|| of(&self.tiles[..usize::from(self.tile_count)]));
        assert!(usize::from(self.tile_count) <= TILES_MAX, "a bounded pool");
        assert!(usize::from(self.vertex_count) <= self.vertices.len(), "bounded hulls");
        assert!(group != Some(0), "a group has an id");
        group.unwrap_or(0)
    }

    /// The towns in the list's order.
    pub fn towns(&self) -> &[Town] {
        let count = usize::from(self.count);
        assert!(count <= TOWNS_MAX, "a bounded list");
        assert!(self.towns[..count].iter().all(|t| t.id != 0), "every town has an id");
        &self.towns[..count]
    }

    /// Town `id`'s tiles into `out`, sorted by (x, y); returns how many.
    pub fn points_into(&self, id: u32, out: &mut [(i32, i32)]) -> usize {
        let (start, end) = range(&self.tiles[..usize::from(self.tile_count)], id);
        for (slot, tile) in out.iter_mut().zip(&self.tiles[start..end]) {
            *slot = tile.point();
        }
        assert!(end - start <= out.len(), "room for the town's tiles");
        assert!(out[..end - start].windows(2).all(|w| w[0] < w[1]), "sorted and distinct");
        end - start
    }

    /// Town `id`'s kept hull's vertices into `out`, in the hull's order; returns how many.
    pub fn vertices_into(&self, id: u32, out: &mut [(i32, i32)]) -> usize {
        let pool = &self.vertices[..usize::from(self.vertex_count)];
        let mut count = 0usize;
        for tile in pool.iter().filter(|t| t.town == id) {
            out[count] = tile.point();
            count += 1;
        }
        assert!(count <= VERTICES_MAX, "a bounded pool");
        assert!(self.at(id).is_none_or(|t| usize::from(self.towns[t].vertices) == count));
        count
    }

    /// The list index of town `id`.
    pub(crate) fn at(&self, id: u32) -> Option<usize> {
        let at = self.towns().iter().position(|t| t.id == id);
        assert!(id != 0 || at.is_none(), "no town has id 0");
        assert!(at.is_none_or(|t| t < usize::from(self.count)), "inside the list");
        at
    }

    /// Whether the pools agree with the towns' counts and are ordered.
    fn consistent(&self) -> bool {
        let tiles = &self.tiles[..usize::from(self.tile_count)];
        let vertices = &self.vertices[..usize::from(self.vertex_count)];
        let counted = self.towns().iter().all(|t| {
            let held = tiles.iter().filter(|p| p.town == t.id).count();
            let kept = vertices.iter().filter(|p| p.town == t.id).count();
            held == usize::from(t.tiles) && kept == usize::from(t.vertices)
        });
        let total: usize = self.towns().iter().map(|t| usize::from(t.tiles)).sum();
        let ordered = tiles.windows(2).all(|w| w[0] < w[1]);
        assert!(usize::from(self.count) <= TOWNS_MAX, "a bounded list");
        assert!(usize::from(self.tile_count) <= TILES_MAX, "a bounded pool");
        counted && ordered && total == tiles.len()
    }

    /// Inserts `tile` into town `t`'s set (`U2DSparseArrayPointContainer::Insert` 100602a8): the
    /// array grows to hold it, but a tile at x 0 left of it is dropped. Returns whether the set
    /// gained it (a tile held already counts once).
    fn insert(&mut self, t: usize, tile: (i32, i32)) -> bool {
        let town = &mut self.towns[t];
        let (base, columns) = town.span;
        let dx = i64::from(tile.0) - i64::from(base);
        if dx < 0 && tile.0 < 1 {
            return false;
        }
        if columns == 0 {
            town.span = (tile.0, 1);
        } else if dx < 0 {
            town.span = (tile.0, columns + u32::try_from(-dx).expect("left of the array"));
        } else if dx >= i64::from(columns) {
            town.span = (base, u32::try_from(dx + 1).expect("right of the array"));
        }
        let entry = Tile::of(town.id, tile);
        let pool = &mut self.tiles[..usize::from(self.tile_count)];
        let Err(at) = pool.binary_search(&entry) else { return false };
        assert!(usize::from(self.tile_count) < TILES_MAX, "room for a tile of a town");
        self.tiles.copy_within(at..usize::from(self.tile_count), at + 1);
        self.tiles[at] = entry;
        self.tile_count += 1;
        self.towns[t].tiles += 1;
        assert!(self.towns[t].span.1 > 0, "a column holds it");
        assert!(usize::from(self.tile_count) <= TILES_MAX, "a bounded pool");
        true
    }

    /// Removes `tile` from town `t`'s set (`Remove` 1006039d), the array left as it is.
    fn remove(&mut self, t: usize, tile: (i32, i32)) -> bool {
        let entry = Tile::of(self.towns[t].id, tile);
        let pool = &self.tiles[..usize::from(self.tile_count)];
        let Ok(at) = pool.binary_search(&entry) else { return false };
        self.tiles.copy_within(at + 1..usize::from(self.tile_count), at);
        self.tile_count -= 1;
        self.towns[t].tiles -= 1;
        assert!(usize::from(self.tile_count) < TILES_MAX, "one fewer");
        assert!(self.towns[t].span.1 > 0, "the array stays");
        true
    }

    /// Sets town `t`'s kept hull to `vertices` (in the hull's order), its box `bounds`, and its
    /// centroid (`U2DPolygon::ComputeCentroid` 004161b8).
    fn set_hull(&mut self, t: usize, vertices: &[(i32, i32)], bounds: (i32, i32, i32, i32)) {
        let id = self.towns[t].id;
        let mut kept = 0usize;
        for at in 0..usize::from(self.vertex_count) {
            if self.vertices[at].town != id {
                self.vertices[kept] = self.vertices[at];
                kept += 1;
            }
        }
        assert!(vertices.len() <= VERTICES_MAX - kept, "room for a town's hull");
        for (slot, vertex) in self.vertices[kept..].iter_mut().zip(vertices) {
            *slot = Tile::of(id, *vertex);
        }
        self.vertex_count = u16::try_from(kept + vertices.len()).expect("bounded");
        let town = &mut self.towns[t];
        town.vertices = u16::try_from(vertices.len()).expect("bounded");
        town.bounds = bounds;
        town.centre = centroid(vertices, bounds);
        assert!(usize::from(self.vertex_count) <= VERTICES_MAX, "a bounded pool");
        assert!(usize::from(self.towns[t].vertices) == vertices.len(), "counted");
    }

    /// Takes town `t` off the list with its tiles and vertices; the rest keep their order.
    fn erase(&mut self, t: usize) {
        let id = self.towns[t].id;
        let count = usize::from(self.count);
        self.towns.copy_within(t + 1..count, t);
        self.count -= 1;
        self.towns[count - 1] = Town::default();
        let pools: [(&mut [Tile], &mut u16); 2] =
            [(&mut self.tiles, &mut self.tile_count), (&mut self.vertices, &mut self.vertex_count)];
        for (pool, length) in pools {
            let mut kept = 0usize;
            for at in 0..usize::from(*length) {
                if pool[at].town != id {
                    pool[kept] = pool[at];
                    kept += 1;
                }
            }
            *length = u16::try_from(kept).expect("bounded");
        }
        assert!(self.at(id).is_none(), "gone from the list");
        assert!(self.consistent(), "the pools follow");
    }
}

/// The range of town `id`'s entries in a pool sorted by town.
fn range(pool: &[Tile], id: u32) -> (usize, usize) {
    let start = pool.partition_point(|t| t.town < id);
    let end = pool.partition_point(|t| t.town <= id);
    assert!(start <= end, "an ordered pool");
    assert!(pool[start..end].iter().all(|t| t.town == id), "one town's");
    (start, end)
}

/// The centroid of a kept hull's `vertices` and box (`U2DPolygon::ComputeCentroid` 004161b8,
/// `rts_engine::points::Hull::centroid`); (0, 0) for none.
fn centroid(vertices: &[(i32, i32)], bounds: (i32, i32, i32, i32)) -> (i32, i32) {
    let centre = rts_engine::points::Hull::kept(vertices, bounds).centroid();
    assert!(!vertices.is_empty() || centre == (0, 0), "none, the origin");
    assert!(vertices.is_empty() || centre.1 >= bounds.1 - 1, "inside the box, give or take");
    centre
}

/// How far past its footprint a building looks for land (005ec7f9's second argument).
const TOWN_TILE_MARGIN: i32 = 1;

impl World<'_> {
    /// Whether buildings join towns as they are gained (`DAT_00918e94`'s fourth byte).
    pub fn towns_on(&self) -> bool {
        let on = self.town_lists.on;
        // Before the start only a load's pass founds towns, and it passes players from 1.
        assert!(on || self.town_lists.players[0].count == 0, "the world's towns come later");
        assert!(self.town_lists.players.len() == PLAYER_COUNT_MAX, "every slot");
        on
    }

    /// Whether the list was built for this game (a file's load or a game's start): the readers
    /// take it over the towns rebuilt from the buildings.
    pub fn towns_listed(&self) -> bool {
        let listed = self.town_lists.listed;
        // A load's pass lists the towns as it builds them, so none stands unlisted under it.
        let loading_unlisted = !listed && self.recording.loading;
        assert!(!loading_unlisted || self.town_lists.players.iter().all(|p| p.count == 0));
        assert!(self.town_lists.players.len() == PLAYER_COUNT_MAX, "every slot");
        listed
    }

    /// Turns the joins off until the start (a game being set up, `DAT_00918e94`'s fourth byte
    /// lowered as a map is left or a file loads).
    pub fn stop_towns(&mut self) {
        self.town_lists.on = false;
        assert!(!self.towns_on(), "switched off");
        assert!(self.town_lists.players.iter().all(|p| p.count == 0), "before any town");
    }

    /// `player`'s towns.
    pub fn town_list(&self, player: u8) -> &PlayerTowns {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let towns = &self.town_lists.players[usize::from(player)];
        assert!(usize::from(towns.count) <= TOWNS_MAX, "a bounded list");
        towns
    }

    /// `CanBuildingJoinTowns_004a6e54` for `unit`.
    pub(crate) fn can_join_towns(&self, unit: &Unit) -> bool {
        if unit.held || usize::from(unit.class) >= self.rules.classes.len() {
            return false;
        }
        let class = self.class_of(unit);
        let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class);
        let kind = class.family != AMBIENT_FAMILY
            && (crate::units::is_building(class) || class.unit_class == JOINING_UNIT_CLASS)
            && class.maximum_velocity == 0.0
            && (!wall || self.town_person(unit.owner));
        if !kind {
            return false;
        }
        let on_land = self.land_tile(self.town_tile(unit));
        assert!(!on_land || class.maximum_velocity == 0.0, "an immobile unit");
        on_land
    }

    /// Whether `player` is a person's to its towns (`+0x9b8` not null), whose walls join them.
    /// While a file loads, its joins off, no computer player has started, so its record's kind
    /// says ([`World::loaded_computer`]).
    fn town_person(&self, player: u8) -> bool {
        let person = self.is_human(player);
        let loading = !self.towns_on();
        assert!(player != 0 || person, "the world is no computer player");
        person && !(loading && self.loaded_computer(player))
    }

    /// Whether `tile` is on the map in a land area (`GetAreaRecordAtTile_0041c537`, the record's
    /// `+0xd8`).
    fn land_tile(&self, (x, y): (i32, i32)) -> bool {
        let side = i32::try_from(self.map().side()).expect("a bounded map");
        let on_map = (0..side).contains(&x) && (0..side).contains(&y);
        let land = on_map && {
            let area = self.map().area(unsigned(x), unsigned(y));
            self.continents().area(area).is_some_and(|a| a.kind == crate::continents::LAND)
        };
        assert!(!land || on_map, "a tile of the map");
        assert!(side <= 512, "the largest map");
        land
    }

    /// The tile a building joins its towns at (`EEComplexUnit::FindNearbyTileOfAreaKind_005ec7f9`,
    /// slot 20, with `(1, 1)`: land, a margin of 1): its own, unless it covers more than one tile
    /// and its own is not land (a Dock, on the water); then the first land tile of its footprint
    /// grown by one, column by column from the lowest, or its own when there is none.
    fn town_tile(&self, unit: &Unit) -> (i32, i32) {
        let tile = crate::original::tile_of(self, unit, true);
        assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
        assert!(!unit.held, "a unit on the map");
        let size = i32::try_from(self.class_of(unit).tile_size).expect("a footprint");
        if size <= 1 || self.land_tile(tile) {
            return tile;
        }
        let across = |from: i32| from - TOWN_TILE_MARGIN..from + size + TOWN_TILE_MARGIN;
        across(tile.0)
            .flat_map(|x| across(tile.1).map(move |y| (x, y)))
            .find(|at| self.land_tile(*at))
            .unwrap_or(tile)
    }

    /// Town `t` of `player`'s kept hull holds `tile` (`FUN_0040dda4`).
    pub(crate) fn town_hull_holds(&self, player: u8, t: usize, tile: (i32, i32)) -> bool {
        let towns = self.town_list(player);
        let town = towns.towns[t];
        let mut vertices = [(0i32, 0i32); VERTICES_MAX];
        let count = towns.vertices_into(town.id, &mut vertices);
        let held = rts_engine::points::Hull::kept(&vertices[..count], town.bounds).contains(tile);
        assert!(!held || count > 0, "an empty hull holds nothing");
        assert!(t < towns.towns().len(), "one of the towns");
        held
    }

    /// Town `t` of `player`'s area holds `tile` (`FUN_0040dd2e`): its hull and its set do.
    fn town_area_holds(&self, player: u8, t: usize, tile: (i32, i32)) -> bool {
        let towns = self.town_list(player);
        let id = towns.towns[t].id;
        let (start, end) = range(&towns.tiles[..usize::from(towns.tile_count)], id);
        let set = towns.tiles[start..end].iter().any(|p| p.point() == tile);
        let held = set && self.town_hull_holds(player, t, tile);
        assert!(!held || set, "held by the set");
        assert!(end - start == usize::from(towns.towns[t].tiles), "the town's tiles");
        held
    }

    /// `EETown::AcceptsBuilding_004a7295`: town `t` of `player` takes `unit`.
    fn town_accepts_building(&self, player: u8, t: usize, unit: &Unit) -> bool {
        if unit.owner != player || !self.can_join_towns(unit) {
            return false;
        }
        let town = self.town_list(player).towns[t];
        if town.tiles == 0 {
            return true;
        }
        let tile = self.town_tile(unit);
        let area = self.map().area(unsigned(tile.0), unsigned(tile.1));
        if area != town.area && town.area != 0 {
            return false;
        }
        if self.town_hull_holds(player, t, tile) {
            return true;
        }
        let mut vertices = [(0i32, 0i32); VERTICES_MAX];
        let count = self.town_list(player).vertices_into(town.id, &mut vertices);
        let nearest = crate::herds::closest_on_hull(&vertices[..count], tile);
        let near = rts_engine::points::squared(nearest, tile) <= REACH_SQUARED;
        assert!(town.tiles > 0, "a town with tiles");
        assert!(unit.owner == player, "its owner's town");
        near
    }

    /// Rebuilds town `t` of `player`'s set exactly over its tiles and its hull from them
    /// (`EEAIArea::AddPoint` 00411242: `Create`, the extreme points, the hull's slot 2) when
    /// `exact`, else only the hull (`RemoveHullTile`'s slot 2 call); an empty set clears the
    /// hull (`U2DConvexHull::Clear_00416a40`).
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn town_rebuild(&mut self, player: u8, t: usize, exact: bool) {
        let towns = &mut self.town_lists.players[usize::from(player)];
        let id = towns.towns[t].id;
        let mut set = [(0i32, 0i32); TILES_MAX];
        let count = towns.points_into(id, &mut set);
        if count == 0 {
            towns.set_hull(t, &[], (0, 0, 0, 0));
            return;
        }
        if exact {
            let columns = u32::try_from(set[count - 1].0 - set[0].0 + 1).expect("sorted by x");
            towns.towns[t].span = (set[0].0, columns);
        }
        let bounds = set[..count].iter().fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |b, p| {
            (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))
        });
        let mut vertices = [(0i32, 0i32); TILES_MAX + 1];
        let hull = crate::start::hull_in_order(&mut set[..count], &mut vertices);
        towns.set_hull(t, &vertices[..hull], bounds);
        assert!(hull <= count, "vertices are tiles");
        assert!(towns.towns[t].vertices > 0, "a set with tiles has a hull");
    }

    /// `EETown::UpdateNearAdjacentAreaFlag_004a6bca` for town `t` of `player`: a water area
    /// beside its continent measured against its kept hull's nearest point
    /// (`crate::computer::towns::water_near_hull`).
    fn town_near_water(&mut self, player: u8, t: usize) {
        let town = self.town_list(player).towns[t];
        let mut near = false;
        if town.area != 0 && town.tiles > 0 {
            let mut vertices = [(0i32, 0i32); VERTICES_MAX];
            let count = self.town_list(player).vertices_into(town.id, &mut vertices);
            near = crate::computer::towns::water_near_hull(self, town.area, &vertices[..count]);
        }
        self.town_lists.players[usize::from(player)].towns[t].near_water = near;
        assert!(!near || town.area != 0, "near water from a continent");
        assert!(!near || town.tiles > 0, "a town with tiles");
    }

    /// `EETown::AddTile` (004a69e3): `tile` joins town `t` of `player`.
    fn town_add_tile(&mut self, player: u8, t: usize, tile: (i32, i32)) {
        if self.town_list(player).towns[t].area == 0 {
            let area = self.map().area(unsigned(tile.0), unsigned(tile.1));
            self.town_lists.players[usize::from(player)].towns[t].area = area;
        }
        let inside = self.town_hull_holds(player, t, tile);
        let vertex = inside && {
            let towns = self.town_list(player);
            let mut vertices = [(0i32, 0i32); VERTICES_MAX];
            let count = towns.vertices_into(towns.towns[t].id, &mut vertices);
            vertices[..count].contains(&tile)
        };
        self.town_lists.players[usize::from(player)].insert(t, tile);
        if !inside || vertex {
            self.town_rebuild(player, t, true);
            if !self.recording.loading {
                self.town_near_water(player, t);
            }
        }
        assert!(t < self.town_list(player).towns().len(), "one of the towns");
        assert!(!inside || self.town_list(player).towns[t].vertices > 0, "a hull held it");
    }

    /// `EETown::BuildPatrolGroup_004a6817`: town `t` of `player` takes the building at `index`.
    /// Returns whether it did.
    fn town_take_building(&mut self, player: u8, t: usize, index: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        if self.town_list(player).towns[t].tiles == 0
            && !self.town_accepts_building(player, t, &unit)
        {
            return false;
        }
        let tile = self.town_tile(&unit);
        self.town_add_tile(player, t, tile);
        assert!(self.town_list(player).towns[t].tiles > 0, "a town that took a building has it");
        if !self.recording.loading {
            self.town_group_sync(player, t, true);
        }
        let class = *self.class_of(&unit);
        let wonder = self.is_wonder(&unit);
        let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class);
        let town = &mut self.town_lists.players[usize::from(player)].towns[t];
        let mut value = class.threat_value;
        let mut other = 1i32;
        if wall {
            town.walls += 1;
            other = 0;
            value = wall_value(value);
        }
        if DOCKS.contains(&unit.class) {
            town.docks += 1;
        } else if unit.class == AIRPORT {
            town.airports += 1;
        }
        if wonder {
            town.wonders += 1;
            other -= 1;
        }
        town.buildings += 1;
        if other > 0 {
            town.others += 1;
        }
        town.size = town.size.wrapping_add(value);
        assert!(town.buildings > 0, "counted");
        assert!(other <= 1, "one building");
        true
    }
}

/// A word's bits as unsigned (a tile coordinate never negative, a saved signed word).
fn unsigned(value: i32) -> u32 {
    let bits = u32::from_ne_bytes(value.to_ne_bytes());
    assert_eq!(i32::from_ne_bytes(bits.to_ne_bytes()), value, "the same bits");
    assert!(value < 0 || i64::from(bits) == i64::from(value), "a non-negative value kept");
    bits
}

/// A wall's share of its threat value: `_ftol(value · 0.1f)`.
fn wall_value(value: u32) -> u32 {
    #[allow(clippy::cast_precision_loss, reason = "fild of the 64-bit value, as the original")]
    let scaled = value as f32 * WALL_SHARE;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "_ftol")]
    let share = scaled as u32;
    assert!(scaled >= 0.0, "a threat value is not negative");
    assert!(share <= value, "a share");
    share
}

impl World<'_> {
    /// The patrol group of town `t` of `player`, outside a load: with none, one is found on its
    /// hull's vertex tiles (`FUN_004a6cb4`: a PathPoint of the owner there, of a patrol the
    /// player ordered too: [`World::town_group_met`]) or, when `create`
    /// and the hull has more than one vertex, made (`BuildPatrolGroup_004a6817`; `RemoveHullTile`
    /// only looks); then synced to the hull (`SyncToTiles_00552c98`, `crate::town_patrols`),
    /// which goes over the group's own points and no other's.
    #[allow(clippy::large_stack_arrays, reason = "one town's points, on the way")]
    pub(crate) fn town_group_sync(&mut self, player: u8, t: usize, create: bool) {
        // Rules with no PathPoint class (test fixtures only) make no points.
        let point_class = usize::from(crate::start::PATH_POINT);
        if !self.rules.classes.get(point_class).is_some_and(|c| c.present) {
            return;
        }
        let town = self.town_list(player).towns[t];
        let mut vertices = [(0i32, 0i32); VERTICES_MAX];
        let count = self.town_list(player).vertices_into(town.id, &mut vertices);
        let mut held = town.group;
        if held == 0 {
            let look = !create || count > 1;
            let hull = &vertices[..count];
            let found = if look { self.town_group_met(player, hull, town.id) } else { None };
            let Some(group) = found.or((create && count > 1).then_some(town.id)) else { return };
            held = group;
            self.town_lists.players[usize::from(player)].towns[t].group = group;
        }
        self.sync_town_points(player, held, &vertices[..count]);
        // The goals holding the group see it change (`crate::town_patrols`).
        let mut points = [crate::patrol::Point::FREE; VERTICES_MAX];
        let group = if count == 0 {
            // The town's last building went, and every point with it: the goals keep the group.
            Some(crate::patrol::Group::of_town(player, held, 0))
        } else {
            self.town_group_now(player, town.id, &mut points)
        };
        if let Some(group) = group {
            self.follow_town_group(group, &points[..usize::from(group.count)]);
        }
        assert!(self.town_list(player).towns[t].group == held, "synced with its group");
        assert!(held != 0, "a group has an id");
    }

    /// `EETown::Merge` (004a6ace): town `other`'s counters and tiles join town `keeper`'s; the
    /// keeper's hull stays as it was.
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn town_merge(&mut self, player: u8, keeper: usize, other: usize) {
        let towns = &mut self.town_lists.players[usize::from(player)];
        let from = towns.towns[other];
        let into = &mut towns.towns[keeper];
        into.airports = into.airports.wrapping_add(from.airports);
        into.buildings = into.buildings.wrapping_add(from.buildings);
        into.others = into.others.wrapping_add(from.others);
        into.docks = into.docks.wrapping_add(from.docks);
        into.size = into.size.wrapping_add(from.size);
        into.walls = into.walls.wrapping_add(from.walls);
        into.wonders = into.wonders.wrapping_add(from.wonders);
        let mut set = [(0i32, 0i32); TILES_MAX];
        let count = towns.points_into(from.id, &mut set);
        // Inserted from the last, as the list is walked.
        for tile in set[..count].iter().rev() {
            towns.insert(keeper, *tile);
        }
        assert!(keeper != other, "two towns");
        assert!(count == usize::from(from.tiles), "every tile of the merged town");
    }

    /// `AddBuildingToTowns_00554f11` for the unit at `index`, its owner's towns founding,
    /// taking or merging for it. Returns whether a town took it.
    pub(crate) fn add_building_to_towns(&mut self, index: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        if !self.can_join_towns(&unit) {
            return false;
        }
        let player = unit.owner;
        let count = self.town_list(player).towns().len();
        // Asked from the back, so the list runs from the last town to the first.
        let mut accepting = [0u32; TOWNS_MAX];
        let mut asked = 0usize;
        for t in (0..count).rev() {
            if self.town_accepts_building(player, t, &unit) {
                accepting[asked] = self.town_list(player).towns[t].id;
                asked += 1;
            }
        }
        let mut merged = [false; crate::patrol::GROUPS_MAX];
        let (keeper, copies) = match asked {
            0 => return self.found_town(player, index),
            1 => (accepting[0], 0),
            _ => self.merge_towns(player, &accepting[..asked], &mut merged),
        };
        let at = self.town_list(player).at(keeper).expect("the keeper stays");
        let took = self.town_take_building(player, at, index);
        if copies != 0 {
            self.patrols_join_keeper(player, keeper, &merged);
        }
        assert!(asked <= count, "towns of the list");
        assert!(self.town_list(player).at(keeper).is_some(), "the keeper is listed");
        took
    }

    /// A new town for the unit at `index` (`EETown::EETown` 004a67a5 with the next id): listed
    /// when it takes the building, deleted otherwise (the id is spent either way).
    fn found_town(&mut self, player: u8, index: u32) -> bool {
        let towns = &self.town_lists.players[usize::from(player)];
        assert!(usize::from(towns.count) < TOWNS_MAX, "room for a town");
        self.options.town_counter = self.options.town_counter.wrapping_add(1);
        let id = self.options.town_counter;
        self.serial_given(crate::record_serials::Named::Town(id));
        let towns = &mut self.town_lists.players[usize::from(player)];
        let t = usize::from(towns.count);
        towns.towns[t] = Town { id, ..Town::default() };
        towns.count += 1;
        let took = self.town_take_building(player, t, index);
        if !took {
            self.town_lists.players[usize::from(player)].erase(t);
        }
        assert!(id != 0, "ids from 1");
        assert!(took == self.town_list(player).at(id).is_some(), "listed when it took it");
        took
    }

    /// The keeper among the accepting towns (`accepting` from the last town to the first): the
    /// most tiles, a tie to the earlier town; every other merges into it, its patrol points
    /// deleted, and leaves the list. Returns the keeper's id and how many slots the merged towns'
    /// patrol groups have, marked in `merged` (`World::empty_merged_group`).
    fn merge_towns(
        &mut self,
        player: u8,
        accepting: &[u32],
        merged: &mut crate::town_patrols::Merged,
    ) -> (u32, u32) {
        let tiles = |world: &World<'_>, id: u32| {
            let towns = world.town_list(player);
            towns.at(id).map_or(0, |t| towns.towns[t].tiles)
        };
        let last = accepting.len() - 1;
        let (mut keeper, mut most) = (accepting[last], tiles(self, accepting[last]));
        for id in accepting[..last].iter().rev() {
            if tiles(self, *id) > most {
                (keeper, most) = (*id, tiles(self, *id));
            }
        }
        let mut copies = 0u32;
        for other in accepting.iter().rev().filter(|id| **id != keeper) {
            let towns = self.town_list(player);
            let (k, o) = (towns.at(keeper).expect("listed"), towns.at(*other).expect("listed"));
            let group = towns.towns[o].group;
            if group != 0 {
                copies += self.empty_merged_group(player, group, merged);
            }
            self.town_merge(player, k, o);
            self.town_lists.players[usize::from(player)].erase(o);
        }
        assert!(accepting.len() > 1, "a merge takes two towns");
        assert!(accepting.contains(&keeper), "the keeper accepted");
        (keeper, copies)
    }

    /// `EETown::RemoveHullTile` (004a7111): `tile` leaves town `t` of `player`. Returns whether
    /// its set held it.
    fn town_remove_hull_tile(&mut self, player: u8, t: usize, tile: (i32, i32)) -> bool {
        let towns = self.town_list(player);
        let mut vertices = [(0i32, 0i32); VERTICES_MAX];
        let count = towns.vertices_into(towns.towns[t].id, &mut vertices);
        let vertex = vertices[..count].contains(&tile);
        let removed = self.town_lists.players[usize::from(player)].remove(t, tile);
        if vertex {
            self.town_rebuild(player, t, false);
            let tiles = self.town_list(player).towns[t].tiles;
            if tiles > 0 && !self.recording.loading {
                self.town_near_water(player, t);
            }
            if !self.recording.loading {
                self.town_group_sync(player, t, false);
            }
        }
        assert!(removed || !vertex || count == 0, "a vertex is a tile of the set");
        assert!(t < self.town_list(player).towns().len(), "one of the towns");
        removed
    }

    /// `EETown::RemoveBuilding_004a6eef`: the unit at `index` leaves town `t` of `player` when it
    /// accepts it. Only the size falls: each counter's decrement writes back the value it read
    /// (`[esi+0x7c]` at 004a6f7c and the rest, disassembled), an original bug kept.
    fn town_remove_building(&mut self, player: u8, t: usize, unit: &Unit) {
        if !self.town_accepts_building(player, t, unit) {
            return;
        }
        let tile = self.town_tile(unit);
        self.town_remove_hull_tile(player, t, tile);
        let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class);
        let threat = self.class_of(unit).threat_value;
        let value = if wall { wall_value(threat) } else { threat };
        let town = &mut self.town_lists.players[usize::from(player)].towns[t];
        town.size = town.size.saturating_sub(value);
        assert!(value <= threat, "a wall counts less");
        assert!(t < usize::from(self.town_lists.players[usize::from(player)].count));
    }

    /// `RemoveBuildingFromTowns_00559eca`, from `EEPlayer::OnUnitKilled` (0055c397): the unit at
    /// `index` leaves every town of its owner whose area holds its tile, from the back; a town
    /// left with no tile leaves the list.
    pub(crate) fn town_lost(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        self.town_left(unit);
    }

    /// A unit that changed hands (`ChangeUnitOwner_00638670`) leaves its old owner's towns: the
    /// new unit was gained first (`ReplaceUnitForNewOwner_0062f2e5`), then the old one is killed
    /// (its slot 24 with `(0, 0, 1)`, `EEUnit::Kill` 00616c31 reaching `OnUnitKilled` 0055c397
    /// while it has hit points), so the unit at `index` leaves `previous`'s towns, even when
    /// `previous` is its owner still (a hand-over to the same player loses its tile).
    pub(crate) fn town_lost_to(&mut self, index: u32, previous: u8) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.alive, "the new unit lives");
        assert!(usize::from(previous) < PLAYER_COUNT_MAX, "a player slot");
        self.town_left(Unit { owner: previous, ..unit });
    }

    /// [`World::town_lost`] for `unit` as its owner had it.
    fn town_left(&mut self, unit: Unit) {
        if !self.can_join_towns(&unit) {
            return;
        }
        let player = unit.owner;
        let tile = self.town_tile(&unit);
        let count = self.town_list(player).towns().len();
        for t in (0..count).rev() {
            if !self.town_area_holds(player, t, tile) {
                continue;
            }
            self.town_remove_building(player, t, &unit);
            if self.town_list(player).towns[t].tiles == 0 {
                self.town_lists.players[usize::from(player)].erase(t);
            }
        }
        assert!(self.town_list(player).towns().len() <= count, "towns only go");
        assert!(self.town_list(player).towns().iter().all(|t| t.tiles > 0 || t.vertices == 0));
    }

    /// A file's load (`EEPlayer::Update` slot 8, 0055a091, under the loading flag): every unit of
    /// each player from 1, in its list's order, is offered to its towns. Nothing asks whether it
    /// lives (disassembled, 0055a14a): a building destroyed just before the save, whose remains
    /// still stand in the list, joins again, and as it has died already nothing takes its tile
    /// out when the remains go. The units a load strands die after this pass.
    /// Returns how many each player founded.
    pub(crate) fn build_towns_after_load(&mut self) -> crate::record_serials::Turns {
        let mut turns = crate::record_serials::Turns::default();
        assert!(self.recording.loading, "under the loading flag");
        self.town_lists.on = false;
        self.town_lists.listed = true;
        for player in 1..self.player_count() {
            let before = self.options.town_counter;
            self.build_player_towns(player);
            let turn = &mut turns[usize::from(player)];
            turn.towns[0] = self.options.town_counter.wrapping_sub(before);
            // A computer seat a person takes builds its towns twice (`CreatePlayers_0052f327`'s
            // second pass): the computer player's `Update` first, then, once
            // `ReplaceComputerPlayerWithHuman_0052da13` has put the human copy in, the copy's
            // own, from the same units, before the next player's. The first towns go with the
            // old player; their ids stay spent (the world's counter `+0xb6c`).
            if self.seated >> player & 1 == 1 && self.loaded_computer(player) {
                let spent = self.options.town_counter;
                for t in (0..self.town_list(player).towns().len()).rev() {
                    self.town_lists.players[usize::from(player)].erase(t);
                }
                // The copy is a person, whose walls join its towns.
                let kinds = self.computer_kinds;
                self.computer_kinds &= !(1 << player);
                self.build_player_towns(player);
                self.computer_kinds = kinds;
                assert!(self.options.town_counter >= spent, "ids are never given back");
                turn.copied = true;
                turn.towns[1] = self.options.town_counter - spent;
            }
        }
        assert!(self.town_lists.players[0].count == 0, "the world's buildings found no town here");
        turns
    }

    /// The patrol groups that the computer player on seat `player` makes before a person's copy
    /// replaces it (`crate::seated`): those of its own towns, which no wall joins. The person's
    /// towns, built already ([`World::build_towns_after_load`]), are as they were afterwards.
    pub(crate) fn refresh_replaced_groups(&mut self, player: u8) {
        assert!(self.loaded_computer(player), "still the computer player's turn");
        assert!(self.recording.loading, "under the loading flag");
        let slot = usize::from(player);
        let (person, counter) = (self.town_lists.players[slot], self.options.town_counter);
        for t in (0..self.town_list(player).towns().len()).rev() {
            self.town_lists.players[slot].erase(t);
        }
        self.build_player_towns(player);
        self.refresh_town_groups(player);
        self.town_lists.players[slot] = person;
        self.options.town_counter = counter;
    }

    /// `EEPlayer::Update` (0055a091)'s towns for `player`: each of its units, dead or not, in its
    /// list's order, offered to its towns.
    fn build_player_towns(&mut self, player: u8) {
        assert!(player > 0 && player < self.player_count(), "a player with towns");
        let length = self.owner_list(player).count();
        let mut at = self.owner_list(player).next();
        for _ in 0..length {
            let Some(index) = at else { break };
            // The projectiles of the file stand among the units (`crate::owner_lists`).
            let next = self.owner_list_after(index);
            self.add_building_to_towns(index);
            at = next;
        }
        assert!(at.is_none(), "the walk ends with the list");
        assert!(usize::from(self.town_lists.players[usize::from(player)].count) <= TOWNS_MAX);
    }

    /// The load's pass over a fixture's units, under its flag: the towns founded, no group made.
    #[cfg(test)]
    pub(crate) fn load_towns(&mut self) {
        self.set_loading(true);
        self.build_towns_after_load();
        self.set_loading(false);
    }

    /// `EEPlayer::AssignTowns` (0055618a) without its groups, on the scenario editor's way into
    /// play alone: `player`'s buildings that no town's area holds by their own tile, offered to
    /// the towns from the last collected. A Dock, whose tile on the water no town holds, is so
    /// counted by its town again.
    #[allow(clippy::large_stack_arrays, reason = "every unit there may be, once a test play")]
    #[inline(never)]
    pub(crate) fn assign_town_list(&mut self, player: u8) {
        let mut swept = [0u32; crate::units::UNIT_COUNT_MAX as usize];
        let mut count = 0usize;
        for index in self.owner_list(player) {
            let unit = self.units[crate::map::index(index)];
            if unit.held || !crate::units::is_building(self.class_of(&unit)) {
                continue;
            }
            let (x, y) = self.anchor(&unit);
            let tile = (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"));
            let towns = self.town_list(player).towns().len();
            if !(0..towns).rev().any(|t| self.town_area_holds(player, t, tile)) {
                swept[count] = index;
                count += 1;
            }
        }
        for index in swept[..count].iter().rev() {
            self.add_building_to_towns(*index);
        }
        assert!(count <= crate::map::index(self.unit_count), "each building once");
        assert!(self.town_list(player).towns().len() <= TOWNS_MAX, "a bounded list");
    }

    /// `EEPlayer::RestartTowns` (00559117) for every player from 0: each town's near-water flag,
    /// from the last.
    pub(crate) fn restart_towns(&mut self) {
        for player in 0..self.player_count() {
            let count = self.town_list(player).towns().len();
            for t in (0..count).rev() {
                self.town_near_water(player, t);
            }
        }
        assert!(self.player_count() as usize <= PLAYER_COUNT_MAX, "player slots");
        assert!(self.town_lists.players.iter().all(|p| p.consistent()), "the lists hold");
    }

    /// The start raises the joins' switch (`RestartLoadedGame_0065f4c6`); a town whose hull's
    /// vertex holds one of its owner's patrol points (the start's, `crate::start`) holds their
    /// group (`FUN_004a6cb4`).
    pub fn start_towns(&mut self) {
        self.town_lists.on = true;
        self.town_lists.listed = true;
        // Points a random map's sweep made, which wait for their ids till now; a file's have
        // theirs already.
        self.reserve_town_point_serials();
        for player in 0..self.player_count() {
            let count = self.town_list(player).towns().len();
            for t in 0..count {
                let town = self.town_list(player).towns[t];
                let mut vertices = [(0i32, 0i32); VERTICES_MAX];
                let held = self.town_list(player).vertices_into(town.id, &mut vertices);
                let found = self.town_group_on(player, &vertices[..held]).unwrap_or(0);
                let group = if town.group == 0 { found } else { town.group };
                self.town_lists.players[usize::from(player)].towns[t].group = group;
            }
        }
        assert!(self.town_lists.on, "switched on");
        assert!(self.player_count() as usize <= PLAYER_COUNT_MAX, "player slots");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{PlayerTowns, Town, TownLists, centroid};
    use crate::world::tests::Fixture;

    /// The set's array grows as tiles arrive, left and right, and keeps its columns as tiles
    /// leave; a tile at x 0 left of it is dropped (`Insert` 100602a8); a tile held already counts
    /// once.
    #[test]
    fn the_array_grows_and_never_shrinks() {
        let mut towns = PlayerTowns::EMPTY;
        towns.towns[0] = Town { id: 7, ..Town::default() };
        towns.count = 1;
        assert!(towns.insert(0, (5, 5)));
        assert_eq!(towns.towns[0].span, (5, 1));
        assert!(towns.insert(0, (8, 2)));
        assert_eq!(towns.towns[0].span, (5, 4), "right");
        assert!(towns.insert(0, (3, 1)));
        assert_eq!(towns.towns[0].span, (3, 6), "left");
        assert!(!towns.insert(0, (3, 1)), "held already");
        assert!(towns.remove(0, (8, 2)));
        assert_eq!(towns.towns[0].span, (3, 6), "kept");
        assert!(!towns.insert(0, (0, 4)), "x 0 left of the array");
        let mut points = [(0, 0); 4];
        assert_eq!(towns.points_into(7, &mut points), 2);
        assert_eq!(points[..2], [(3, 1), (5, 5)]);
        assert!(towns.consistent());
    }

    /// The points dropped as they were made are all kept past the old limit of 256, and a save's
    /// words give the same ones back; so are more deleted in one tick than the old 128.
    #[test]
    fn many_dropped_points_are_all_kept() {
        use crate::start::TownPoint;
        let mut lists = std::boxed::Box::new(TownLists::EMPTY);
        for id in 1..=1000u16 {
            let made = TownPoint { owner: 1, tile: (id % 60, 7), id: id.into(), ..TownPoint::NONE };
            lists.drop_point(TownPoint { killed: true, stray: true, listed: 3, ..made });
            lists.point_leaves(TownPoint { killed: true, ..made });
        }
        assert_eq!((lists.dropped_points().len(), lists.leaving_points().len()), (1000, 1000));
        let mut words = std::vec::Vec::new();
        lists.words(&mut |word| words.push(word));
        let mut read = std::boxed::Box::new(TownLists::EMPTY);
        let mut next = words.iter().copied();
        assert!(TownLists::read(&mut || next.next(), Some(&mut read)), "a list a save holds");
        assert!(read.dropped_points() == lists.dropped_points(), "the same points");
        lists.points_left();
        assert!(lists.leaving_points().is_empty(), "the flush takes them");
    }

    /// A dropped point past the room for them stops the game, and is never left out.
    #[test]
    #[should_panic(expected = "room for a dropped point")]
    fn a_dropped_point_past_the_room_stops() {
        let mut lists = std::boxed::Box::new(TownLists::EMPTY);
        for id in 1..=u32::try_from(super::DROPPED_MAX).unwrap() + 1 {
            lists.drop_point(crate::start::TownPoint { id, ..crate::start::TownPoint::NONE });
        }
    }

    /// The centroid of neoee-6's town hull (`notes/parity.md` 7.9): each vertex over four summed
    /// in single precision, truncated: (66.5, 60) gives (66, 60); none gives the origin.
    #[test]
    fn the_centre_is_the_truncated_centroid() {
        let hull = [(64, 55), (70, 61), (68, 63), (64, 61)];
        assert_eq!(centroid(&hull, (64, 55, 70, 63)), (66, 60));
        assert_eq!(centroid(&[(3, 4)], (3, 4, 3, 4)), (3, 4));
        assert_eq!(centroid(&[], (0, 0, 0, 0)), (0, 0));
    }

    /// A player with more towns, tiles and hull vertices than the port once kept (32, 1,536 and
    /// 512) has them all: every building far from the others founds a town, a further tile and a
    /// further corner are held, and a save's words give the same lists back.
    #[test]
    fn many_towns_are_all_kept() {
        let mut fixture = Fixture::sized(256);
        fixture.make_room(256);
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        for at in 0..49u8 {
            let (x, y) = (f32::from(at % 7 * 35) + 151.5, f32::from(at / 7 * 35) + 151.5);
            let building = world.spawn(1, 4, x, y, None).expect("room for it");
            let index = world.index_of(building).unwrap();
            world.town_gained(index);
        }
        assert_eq!(world.town_list(1).towns().len(), 49, "a town each");
        let towns = &mut world.town_lists.players[1];
        for at in 0..1600 {
            assert!(towns.insert(0, (21 + at % 40, 21 + at / 40)), "tile {at} held");
        }
        for t in 0..49 {
            let corners: std::vec::Vec<_> = (0..12).map(|x| (100 + x, 50)).collect();
            towns.set_hull(t, &corners, (100, 50, 111, 50));
        }
        assert_eq!((towns.tile_count, towns.vertex_count), (1649, 588), "all of them");
        assert!(towns.consistent());
        let mut words = std::vec::Vec::new();
        world.town_lists.words(&mut |word| words.push(word));
        let mut read = std::boxed::Box::new(TownLists::EMPTY);
        let mut next = words.iter().copied();
        assert!(TownLists::read(&mut || next.next(), Some(&mut read)), "a list a save holds");
        assert!(read.players[1] == world.town_lists.players[1], "the same towns");
    }

    /// A tile past the room for them stops the game, and is never left out.
    #[test]
    #[should_panic(expected = "room for a tile of a town")]
    fn a_tile_past_the_room_stops() {
        let mut towns = PlayerTowns::EMPTY;
        towns.towns[0] = Town { id: 7, ..Town::default() };
        towns.count = 1;
        for at in 0..=i32::try_from(super::TILES_MAX).unwrap() {
            towns.insert(0, (1 + at % 100, at / 100));
        }
    }

    /// A computer seat a person takes builds its towns twice as the file loads
    /// (`CreatePlayers_0052f327`: the computer player's `Update`, then the human copy's after
    /// `ReplaceComputerPlayerWithHuman_0052da13`), before the next player's: seat 1's two towns
    /// take ids 1 and 2 and then 3 and 4, and player 2's town takes 5. Without the seat, 1, 2
    /// and 3.
    #[test]
    fn a_seated_computer_builds_its_towns_twice() {
        for seated in [true, false] {
            let mut fixture = Fixture::sized(64);
            fixture.players = 3;
            fixture.classes[4].unit_class = 2;
            let mut world = fixture.world(1);
            if seated {
                world.seat_people(1 << 1);
            }
            world.set_computer_kinds(1 << 1);
            world.set_players_in_use(3);
            for (owner, x) in [(1u8, 40.5f32), (1, 100.5), (2, 70.5)] {
                world.spawn(owner, 4, x, 64.5, None).unwrap();
            }
            world.load_towns();
            let ids = |world: &crate::world::World<'_>, p: u8| {
                let mut ids: std::vec::Vec<u32> =
                    world.town_list(p).towns().iter().map(|t| t.id).collect();
                ids.sort_unstable();
                ids
            };
            let (first, second) = if seated { ([3, 4], 5) } else { ([1, 2], 3) };
            assert_eq!(ids(&world, 1), first, "seat 1's towns");
            assert_eq!(ids(&world, 2), [second], "player 2's after");
            assert_eq!(world.options.town_counter, second, "every id spent");
        }
    }

    /// A wall joins only a person's town (`CanBuildingJoinTowns_004a6e54`), and while a file
    /// loads its record says which players are: player 1's, a computer player's, keeps its one
    /// tile beside its wall; player 2's holds both; and player 1's too once a person has its
    /// seat.
    #[test]
    fn a_loaded_computer_player_s_walls_join_no_town() {
        for seated in [false, true] {
            let mut fixture = Fixture::sized(64);
            fixture.players = 3;
            fixture.classes[4].unit_class = 2;
            let wall = fixture.classes[4];
            fixture.classes.push(wall);
            fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
            fixture.sets[9][0] = 1 << 5;
            let mut world = fixture.world(1);
            if seated {
                world.seat_people(1 << 1);
            }
            world.set_computer_kinds(1 << 1);
            world.set_players_in_use(3);
            for (owner, y) in [(1u8, 30.5f32), (2, 90.5)] {
                world.spawn(owner, 4, 40.5, y, None).unwrap();
                world.spawn(owner, 5, 46.5, y, None).unwrap();
            }
            world.load_towns();
            let tiles = [1u8, 2].map(|p| world.town_list(p).towns()[0].tiles);
            assert_eq!(tiles, [if seated { 2 } else { 1 }, 2], "seated: {seated}");
            assert_eq!(world.computer_kinds, 1 << 1, "the kinds as they were");
        }
    }

    /// Two towns of one building each, 26 tiles apart, both take a building between them: the
    /// tie goes to the earlier town, which keeps its id and takes the other's tiles and counts;
    /// the list holds one town. Losing a building takes its tile and its value from the size,
    /// but the counters keep what they read (the original's decrement bug). The lists come back
    /// from their saved words.
    #[test]
    fn a_tie_merges_into_the_earlier_town() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].threat_value = 10;
        let mut world = fixture.world(1);
        world.start_towns();
        let spawn = |world: &mut crate::world::World<'_>, x: f32| {
            let id = world.spawn(1, 4, x, 32.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.town_gained(index);
            assert!(world.town_list(1).towns().iter().any(|t| t.tiles > 0), "a town took it");
            index
        };
        let first = spawn(&mut world, 18.5);
        spawn(&mut world, 44.5);
        assert_eq!(world.town_list(1).towns().len(), 2, "too far apart");
        let between = spawn(&mut world, 31.5);
        let towns = world.town_list(1).towns();
        assert_eq!(towns.len(), 1, "merged");
        assert_eq!((towns[0].id, towns[0].tiles, towns[0].buildings), (1, 3, 3));
        assert_eq!(towns[0].size, 30);
        assert_eq!(world.options.town_counter, 2, "two towns founded");
        world.town_lost(between);
        let town = world.town_list(1).towns()[0];
        assert_eq!((town.tiles, town.buildings, town.size), (2, 3, 20), "only the size falls");
        world.town_lost(first);
        assert_eq!(world.town_list(1).towns()[0].tiles, 1);
        let mut words = std::vec::Vec::new();
        world.town_lists.words(&mut |w| words.push(w));
        let mut at = 0usize;
        let mut read = std::boxed::Box::new(TownLists::EMPTY);
        let mut next = || {
            at += 1;
            words.get(at - 1).copied()
        };
        assert!(TownLists::read(&mut next, Some(&mut read)));
        let mut again = std::vec::Vec::new();
        read.words(&mut |w| again.push(w));
        assert_eq!(again, words, "the same lists back");
        assert_eq!(at, words.len(), "every word read");
    }

    /// A building handed to another player (`ChangeUnitOwner_00638670`, `World::set_owner`)
    /// joins the new owner's towns as it is gained, then leaves the old owner's as the old unit
    /// is killed: player 1's only town goes and player 2 founds one on its tile.
    #[test]
    fn a_building_handed_over_changes_towns() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].threat_value = 10;
        let mut world = fixture.world(1);
        world.start_towns();
        let id = world.spawn(1, 4, 18.5, 32.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.town_gained(index);
        assert_eq!(world.town_list(1).towns().len(), 1, "player 1 founds a town");
        world.set_owner(index, 2);
        assert!(world.town_list(1).towns().is_empty(), "the old owner's town is emptied");
        let towns = world.town_list(2).towns();
        assert_eq!(towns.len(), 1, "the new owner founds one");
        assert_eq!((towns[0].tiles, towns[0].size), (1, 10));
    }

    /// A building on the water (a Dock) joins the towns at the first land tile of its footprint
    /// grown by one (`FindNearbyTileOfAreaKind_005ec7f9`): beside the shore it founds a town,
    /// a tile farther out it joins none.
    #[test]
    fn a_dock_joins_at_the_shore() {
        let mut fixture = Fixture::sized(32);
        fixture.shape(|x, _| if x >= 30 { 1.0 } else { -2.0 });
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        let shore = (20..40).find(|x| world.land_tile((*x, 32))).unwrap();
        assert!(shore > 20, "water before the shore");
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let x = shore as f32 - 1.5;
        let near = world.spawn(1, 4, x, 32.5, None).unwrap();
        let far = world.spawn(1, 4, x - 1.0, 32.5, None).unwrap();
        let (near, far) = (*world.unit(near).unwrap(), *world.unit(far).unwrap());
        let tile = world.town_tile(&near);
        assert!(world.land_tile(tile) && tile.0 == shore, "the shore's column: {tile:?}");
        assert!(world.can_join_towns(&near), "beside land");
        assert!(!world.can_join_towns(&far), "a tile farther out");
        assert_eq!(world.town_tile(&far), crate::original::tile_of(&world, &far, true), "its own");
    }

    /// A building that died just before the save joins its town again at the load, as nothing in
    /// the pass asks whether it lives, and its tile is a corner of the town's hull. NeoEE's own
    /// save of a port game held a Settlement's remains, and it made that corner's patrol point,
    /// three draws, which the port left out.
    #[test]
    fn a_building_s_remains_join_a_loaded_town() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].threat_value = 175;
        let mut world = fixture.world(1);
        world.spawn(1, 4, 30.5, 32.5, None).unwrap();
        let destroyed = world.spawn(1, 4, 34.5, 32.5, None).unwrap();
        let index = world.index_of(destroyed).unwrap();
        let unit = world.unit_mut(index);
        (unit.alive, unit.hit_points) = (false, 0);
        world.set_players_in_use(2);
        world.load_towns();
        let towns = world.town_list(1).towns();
        assert_eq!(towns.len(), 1, "one town");
        assert_eq!((towns[0].buildings, towns[0].tiles), (2, 2), "the remains among them");
    }

    /// A loaded Dock counts once: it joined at the shore while the file loaded, and its own tile,
    /// on the water, is in no town's set, but the start of a loaded game offers no building a
    /// second time (`AssignTowns` 0055618a would; only the editor's way into play runs it).
    #[test]
    fn a_loaded_dock_counts_once() {
        let mut fixture = Fixture::sized(32);
        fixture.shape(|x, _| if x >= 30 { 1.0 } else { -2.0 });
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].threat_value = 175;
        let mut world = fixture.world(1);
        let shore = (20..40).find(|x| world.land_tile((*x, 32))).unwrap();
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        world.spawn(1, 4, shore as f32 - 1.5, 32.5, None).unwrap();
        world.set_players_in_use(2);
        world.load_towns();
        world.start_loaded_game(&[]);
        world.start_towns();
        let towns = world.town_list(1).towns();
        assert_eq!(towns.len(), 1, "a town at the shore");
        assert_eq!((towns[0].buildings, towns[0].size), (1, 175), "counted once");
        world.assign_town_list(1);
        let towns = world.town_list(1).towns();
        assert_eq!((towns.len(), towns[0].buildings), (1, 2), "again on the editor's way");
    }
}

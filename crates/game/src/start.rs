//! The start of a loaded game (`EEUserInterface::RestartLoadedGame_0065f4c6`, posted by the
//! loader `EESELoadThread::Handle408` once a scenario or saved game is in), as far as it
//! touches the simulation (`notes/parity.md` 7.10): every player's towns get their patrol
//! groups, whose points are units that draw from the synchronized generator as they are made.
//!
//! **Towns' patrol points** **[sure, from neoee-10's stacks]**. Each town (`EETown`) is built
//! while the file loads, by the post-load `EEPlayer::Update` (0055a091, slot 8, from
//! `CreatePlayers_0052f327`'s second pass), with no group as it takes its buildings
//! (`BuildPatrolGroup_004a6817` makes none while the loading flag `DAT_00918e98` is up). The
//! same `Update` ends by walking the player's towns from the last and calling, for each with no
//! group, `RefreshPatrolGroup` (004a7054, at 0055a48b; neoee-10's draws 41 to 52 return there):
//! when the town's hull has more than one vertex, a new group (`EEPPatrolGroup`, `+0x1d` set)
//! with a point at every vertex, in the hull's order (`SyncToTiles_00552c98` →
//! `AddPoint_00552616` → `CreatePoint_00552947`), closed into a loop. A point is a complex unit
//! of object 223 (`PathPoint`) made by `EEUnitClass::CreateUnitAtTile` (0061ed60), with no id
//! yet (0xffffffff), 1 hit point, on the vertex's tile. Making it draws three times:
//! `EEComplexUnit::Reset` (005ece5a) a facing `u · 2π`, then Idle's entry (0061ad41) the idle
//! pair (7 when `u < 0.5`, else 8) and the hold `FUN_005531c2(0, loop delay)`. It is never
//! activated, so it never updates and draws no more ([`World::refresh_loaded_town_groups`]).
//!
//! So the set-up's walk for a player with no AI (its slot 36, `EEPlayer::RefreshTownGroups`
//! 0055c7c0; `crate::set_up`) and the start's ([`World::start_loaded_game`]) find every
//! town with its group, or a town of one tile still with none, and make no point. Until
//! 2026-12-14 the port made a person's points at the set-up and a computer player's at the
//! start: the same draws, in another order when a computer player's town stood in a lower slot
//! than a person's.
//!
//! The towns are the world's list (`crate::town_list`), which the load's pass founds. The group
//! of the town a unit belongs to (`FindUnitTown_005ecb95`) is [`World::town_group_of`].
//!
//! The hull's order is the engine's Graham scan (00417bb1): counter-clockwise from the lowest
//! tile, the highest x among equals; a hull of two vertices keeps the sort order (y up, then x
//! down). The port keeps each point as a [`TownPoint`] rather than a unit (`crate::patrol`'s
//! deviation): it counts in the original's checksum (1 + its tile) and is saved and hashed.
//!
//! Stand-in, marked: the points' facing is drawn and dropped (nothing the port models reads it).

use crate::world::World;

/// Town patrol points the world keeps at most, every player's together. The original has no
/// bound: each is a unit, and one left out would be missing from the checksum. None follows from
/// the rules either, so this one is wide, and past it the game stops: the party's ten-seat game
/// of 2026-12-24 had 354.
pub const TOWN_POINTS_MAX: usize = 2048;
/// The object every patrol point is (`DAT_009418a0[223]`, `PathPoint`).
pub const PATH_POINT: u16 = crate::units::ALWAYS_COMPLEX;

/// The most physics ticks a file can owe: what one communications tick grants, in a byte.
pub const OWED_TICKS_MAX: u32 = 255;

const _: () = assert!(TOWN_POINTS_MAX <= u16::MAX as usize, "a count fits its field");
const _: () = assert!(PATH_POINT == 223, "PathPoint");

/// One town patrol point: a PathPoint unit the original made at the start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TownPoint {
    pub owner: u8,
    /// Its tile, the town hull's vertex.
    pub tile: (u16, u16),
    /// The original's animation index (7 or 8), and the milliseconds of its hold already
    /// waited (`+0x2fc`): it never updates, so both stay as made.
    pub animation: u8,
    pub carried_milliseconds: u32,
    /// The id its unit took when the first tick's drain added it (`crate::reserved_ids`), and
    /// whether it was killed since: then it has no hit points, but never being activated, it
    /// never plays its death and stays.
    pub id: u32,
    pub killed: bool,
    /// Whether it waits for the world's next flush of queued placements (`crate::unit_list`):
    /// until then it is not on the list the checksum and the dump walk. One made as a tick's
    /// players add their pending units, after that tick's placements, waits a whole tick.
    pub waiting: bool,
    /// One a file's computer player made as it loaded, left behind when a person took its seat
    /// (`crate::seated`): its town is gone, so it belongs to no town's group. So is one killed
    /// in the flush that made it, until its place ([`TownPoint::dropped`]).
    pub stray: bool,
    /// The bits of the height it was made at (`World::path_point_height`), which it keeps.
    pub height: u32,
    /// The last listing stamp given when it was listed on its tile (`crate::contacts`): a unit
    /// there with a later stamp is newer. 0 in a save of before version 303: older than all.
    pub(crate) listed: u32,
    /// Its place on the world's list (`crate::unit_list`), and 1; 0 for none.
    pub(crate) list_place: u16,
    /// The group it belongs to (`+0x1c4`), as `crate::town_list::Town::group` names it.
    pub(crate) group: u32,
}

impl TownPoint {
    /// Whether it was killed, waits for its place, and is a stray, as a save and the hash keep them.
    pub(crate) fn flags(&self) -> u8 {
        let flags = u8::from(self.killed) | u8::from(self.waiting) << 1 | u8::from(self.stray) << 2;
        assert!(flags & 1 == u8::from(self.killed), "the low bit as saves always had it");
        assert!(flags <= 7, "three flags");
        flags
    }

    /// Whether it was killed in the flush that made it and waits for the next to list it for
    /// good (`crate::town_patrols`): off its owner's list, so no id finds it.
    pub(crate) fn dropped(&self) -> bool {
        self.killed && self.waiting && self.stray
    }
}

impl TownPoint {
    /// An unused place of a table.
    pub(crate) const NONE: TownPoint = TownPoint {
        owner: 0,
        tile: (0, 0),
        animation: 0,
        carried_milliseconds: 0,
        id: 0,
        killed: false,
        waiting: false,
        stray: false,
        height: 0,
        listed: 0,
        list_place: 0,
        group: 0,
    };
}

/// The town patrol points a world holds, in the order made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TownPoints {
    pub(crate) points: [TownPoint; TOWN_POINTS_MAX],
    pub(crate) count: u16,
}

/// The projectiles a file's start list can hold: every shot and every remains.
const PLACES: usize = crate::shots::SHOTS_MAX + crate::remains::REMAINS_MAX;
impl TownPoints {
    /// None yet.
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: TownPoints =
        TownPoints { points: [TownPoint::NONE; TOWN_POINTS_MAX], count: 0 };
}

impl<'a> World<'a> {
    /// Runs the physics ticks the file owes, granted before it was saved and never run
    /// (`EEPhysics+0xb8`, read back by `EEPhysics::Restore` 0054664b): with some left, the
    /// physics runs them before `ProcessCommunicationsTick_005470b0` takes the next
    /// communications tick (`EEPhysics::Update` 00546c63), so they come after the start's draw
    /// and before the first tick a network game grants **[sure, `cargo oracle`, 2026-12-22]**.
    /// `players` is [`World::step_with`]'s. A game played alone needs no call: its first steps
    /// are these ticks, with no order before them. The count is not saved: it is spent at the
    /// start.
    pub fn run_owed_ticks(&mut self, players: &mut dyn FnMut(&mut World<'a>)) {
        let owed = self.owed_ticks.0;
        let before = self.tick();
        assert!(owed <= OWED_TICKS_MAX, "bounded");
        for _ in 0..owed {
            self.step_with(players);
        }
        assert_eq!(self.tick(), before + owed, "each a tick");
        assert_eq!(self.owed_ticks.0, 0, "spent");
    }

    /// One tick of those the file owes. It runs at the file's own rate: `EEPhysics::Restore`
    /// (0054664b) reads the step back, and only a communications tick (`SetRate` 00553663) or a
    /// change of speed (`SetTimeStep` 005476c1, which keeps the rate) writes it after. The
    /// learning campaign's two files with owed ticks hold 44 a second: the first ran for 34.09 ms
    /// at speed 1.5 and the rest for 36.36, its cinematic at 1.6, where a granted tick at rate 20
    /// is 80 **[sure, `cargo oracle`, 2026-12-25]**.
    pub(crate) fn step_owed(&mut self, players: &mut dyn FnMut(&mut World<'a>)) {
        let (owed, rate) = self.owed_ticks;
        assert!(owed > 0, "a tick is owed");
        let granted = self.time_step().rate;
        self.owed_ticks.0 = owed - 1;
        self.set_rate(rate);
        self.step_granted(players);
        self.set_rate(granted);
        assert_eq!(self.owed_ticks, (owed - 1, rate), "one run");
    }
}

impl World<'_> {
    /// The start of a loaded game (`RestartLoadedGame_0065f4c6`), once its file is loaded from
    /// `players_chunk`: every player's towns from player 1 up asked for their groups (the load
    /// made them), then every computer player's restart (`crate::computer_restart`, the second
    /// call). Runs once, before the first
    /// tick. The two draws neoee-6's dump put before the towns are the load's, a computer
    /// player's favorites drawn as `CreatePlayers` replays its starting epochs
    /// (`computer::new_epoch`, `notes/world.md` 7).
    pub fn start_loaded_game(&mut self, players_chunk: &[u8]) {
        assert!(self.town_points().iter().all(|p| p.id == 0), "the start runs once, before ids");
        // The load's `Update` made every town's group (`World::refresh_loaded_town_groups`), so
        // this finds each with its group, or, a town of one tile, still makes none. No building
        // is offered to the towns again: `AssignTowns` (0055618a) would, and count twice a Dock,
        // whose own tile no town holds, but `RestartLoadedGame` runs only on the editor's way
        // into play **[sure, `cargo oracle`, 2026-12-22]**: a test play does both, and gathers
        // the world's loose animals into herds before (`AssignHerds` 005560c3, player 0 alone;
        // the same steps in `LoadDefaultScenarioIntoWorld_0065f6cd`).
        // It asks no clock: a file saved after its first tick goes the same way.
        let from_editor = self.recording.editor_test;
        if from_editor {
            self.assign_herds(0);
        }
        // Players 1 to the players in use (`DAT_009183cc`), as `RestartLoadedGame` walks them.
        for player in 1..self.players_in_use.min(self.player_count()) {
            if from_editor {
                self.assign_town_list(player);
            }
            self.refresh_town_groups(player);
        }
        // `EEPathManager::Reset` (004a332b) between the two: every search still waiting goes.
        if from_editor {
            for index in 0..self.unit_count {
                self.remove_all_requests(self.units[crate::map::index(index)].id);
            }
        }
        self.restart_computers(players_chunk);
        // `EEWorld::SetUpGame` rebuilds the active deque from the complex-unit list, the
        // file's projectiles on it.
        let (made, count) = self.loaded_projectile_places(players_chunk);
        self.order_start_list_with(&made[..count]);
        assert!(usize::from(self.patrols.town.count) <= TOWN_POINTS_MAX, "a bounded table");
        assert!(self.town_points().iter().all(|p| p.owner >= 1), "only players have towns");
    }

    /// Each projectile record of `players_chunk` (`crate::shot_entries`) with the number of
    /// units placed before it as the file was read, sorted by id, and how many there are.
    #[allow(clippy::large_stack_arrays, reason = "a pair for each projectile, made once")]
    fn loaded_projectile_places(&self, players_chunk: &[u8]) -> ([(u32, u32); PLACES], usize) {
        let mut made = [(0u32, 0u32); PLACES];
        let (mut count, mut after) = (0usize, 0u32);
        let read = scenario::players::read(players_chunk, &mut |_| {}, &mut |unit| {
            if crate::shot_entries::is_projectile(self, unit.class_id) && unit.complex {
                if count < PLACES {
                    made[count] = (unit.unit_id, after);
                    count += 1;
                }
            } else if let Some(index) = self.index_of(unit.unit_id) {
                after = index + 1;
            }
        });
        // The chunk read once already as the file loaded.
        if read.is_err() {
            return (made, 0);
        }
        made[..count].sort_unstable_by_key(|(id, _)| *id);
        assert!(count <= PLACES, "a bounded table");
        assert!(made[..count].windows(2).all(|w| w[0].0 <= w[1].0), "by id");
        (made, count)
    }

    /// The end of the post-load `EEPlayer::Update` (0055a091, at 0055a48b) for every player
    /// from 1, in slot order: each town with no group, from the last, makes one
    /// (`RefreshPatrolGroup` 004a7054), its points drawn. Run as a file loads, once its towns
    /// are built ([`World::build_towns_after_load`]). A seat a person takes is replaced in the
    /// same pass, with draws of its own, so the players above the first such seat have their
    /// turn as [`World::replace_seated_computers`] comes to them.
    pub(crate) fn refresh_loaded_town_groups(&mut self) {
        assert!(self.recording.loading, "under the loading flag");
        let before = self.town_points().len();
        for player in 1..self.players_in_use.min(self.player_count()) {
            if self.seat_is_replaced(player) {
                self.refresh_replaced_groups(player);
                self.draw_repair(player);
                break;
            }
            self.refresh_town_groups(player);
            self.draw_repair(player);
        }
        assert!(self.town_points().len() >= before, "points are only made");
        assert!(self.town_points().iter().all(|p| p.owner >= 1), "only players have towns");
    }

    /// The client's start-of-game draw (`FUN_004b0cbe` on a 0x2d in a communications tick:
    /// `FUN_005531c2(0, 0x7fffffff)`, the value dropped), after the loaded game's start.
    pub fn draw_game_start(&mut self) {
        let before = self.random_state();
        let _ = self.random_fraction();
        assert_ne!(self.random_state(), before, "one step");
        assert_eq!(self.tick(), self.tick(), "no tick runs");
    }

    /// Keeps how many physics ticks the file this world was loaded from owes
    /// ([`World::run_owed_ticks`]) and the whole ticks a second it holds, which they run at.
    /// Said as the world is built, before any tick.
    pub fn set_owed_ticks(&mut self, (ticks, rate): (u32, u32)) {
        assert!(ticks <= OWED_TICKS_MAX, "the loader refuses more");
        assert!(self.owed_ticks.0 == 0, "said once");
        assert!((crate::time::RATE_MIN..=crate::time::RATE_MAX).contains(&rate), "the loader's");
        self.owed_ticks = (ticks, rate);
    }

    /// The town patrol points, in the order they were made.
    pub fn town_points(&self) -> &[TownPoint] {
        let count = usize::from(self.patrols.town.count);
        assert!(count <= TOWN_POINTS_MAX, "a bounded table");
        assert_eq!(self.patrols.town.points.len(), TOWN_POINTS_MAX, "the whole table");
        &self.patrols.town.points[..count]
    }

    /// `EEPlayer::RefreshTownGroups` (0055c7c0, the player's slot 36, which the set-up runs for a
    /// player with no AI, `crate::set_up`), and the last step of `AssignTowns` (0055618a): each
    /// of `player`'s towns with no group (`+0x6c`), from the last, makes one or finds it
    /// (`RefreshPatrolGroup` 004a7054), its points synced to its hull.
    pub(crate) fn refresh_town_groups(&mut self, player: u8) {
        let towns = self.town_list(player).towns().len();
        for town in (0..towns).rev() {
            if self.town_list(player).towns()[town].group == 0 {
                self.town_group_sync(player, town, true);
            }
        }
        assert!(self.town_list(player).towns().len() == towns, "no town comes or goes");
        assert!(usize::from(self.patrols.town.count) <= TOWN_POINTS_MAX, "a bounded table");
    }

    /// The patrol group of the town unit `tile` of `player`'s belongs to
    /// (`FindUnitTown_005ecb95`, [`crate::computer::towns::find_unit_town`], then the town's
    /// `+0x6c`), its points in `out`: `None` with no town, or a town with no group.
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    pub(crate) fn town_group_of(
        &self,
        player: u8,
        tile: (i32, i32),
        out: &mut [crate::patrol::Point; crate::town_list::VERTICES_MAX],
    ) -> Option<crate::patrol::Group> {
        use crate::computer::towns;
        let mut listed = [towns::Town::default(); towns::TOWNS_MAX];
        let mut points = [(0i32, 0i32); towns::POINTS_MAX];
        let count = towns::towns_with_points(self, player, &mut listed, &mut points);
        let town = towns::find_unit_town(&listed[..count], &points, tile)?;
        let id = listed[town].id;
        let at = self.town_list(player).at(id)?;
        if self.town_list(player).towns()[at].group == 0 {
            return None;
        }
        let group = self.town_group_now(player, id, out);
        assert!(town < count, "one of the player's towns");
        assert!(group.is_none_or(|g| g.town && g.owner == player), "the town's own group");
        group
    }

    /// Makes a patrol point of `owner`'s at `tile` (`CreatePoint_00552947`), with its three
    /// draws: the facing, the idle pair and the hold.
    pub(crate) fn make_town_point(&mut self, owner: u8, tile: (i32, i32)) {
        let at = usize::from(self.patrols.town.count);
        let _facing = self.random_fraction();
        let pick = self.random_quotient();
        let kind = self.kind(owner, PATH_POINT);
        let (which, index) = if pick < 0.5f32 || kind.shoots_high {
            (crate::animation::IDLE, 7u8)
        } else {
            (crate::animation::IDLE_ALTERNATE, 8u8)
        };
        let delay = kind.animations[usize::from(which)].loop_delay_milliseconds;
        let carried = self.random_integer(0, delay.min(crate::world::RANDOM_INTEGER_MAX));
        assert!(at < TOWN_POINTS_MAX, "room for a town's point");
        let tile = (u16::try_from(tile.0).unwrap_or(0), u16::try_from(tile.1).unwrap_or(0));
        // One made as the players add the tick's units has missed this flush's placements, and
        // waits for the next's ([`World::place_town_points`]).
        let missed = self.added.ticking && self.town_lists.flushing();
        let list_place = if missed { 0 } else { self.list_point(tile) };
        self.patrols.town.points[at] = TownPoint {
            owner,
            tile,
            animation: index,
            carried_milliseconds: carried,
            waiting: self.added.ticking,
            height: self.path_point_height(tile),
            listed: self.contacts.listings,
            list_place,
            ..TownPoint::default()
        };
        self.patrols.town.count += 1;
        assert!(usize::from(self.patrols.town.count) <= TOWN_POINTS_MAX, "a bounded table");
        assert!(carried <= delay, "inside the delay");
    }

    /// The town points' terms in the original's checksum: each its hit points (1, none once
    /// killed) plus its tile. One waiting for its placement is not on the list yet.
    pub(crate) fn town_points_term(&self) -> u32 {
        let mut sum = 0u32;
        for point in self.town_points().iter().filter(|p| !p.waiting) {
            let tile = (i32::from(point.tile.0), i32::from(point.tile.1));
            sum = sum.wrapping_add(crate::parity::unit_term(i32::from(!point.killed), tile));
        }
        assert!(self.town_points().len() <= TOWN_POINTS_MAX, "a bounded table");
        assert!(!self.town_points().is_empty() || sum == 0, "no point, no term");
        sum
    }

    /// Every town point waiting is on the world's list now (`FlushQueuedPlacements` 0053b8ac,
    /// which `World::place_queued_units` runs). One killed in the flush that made it is listed
    /// too, and nothing takes it off again: it leaves the table for the retired term
    /// (`crate::town_patrols`). Returns how many waited.
    pub(crate) fn place_town_points(&mut self) -> u32 {
        let count = usize::from(self.patrols.town.count);
        assert!(count <= TOWN_POINTS_MAX, "a bounded table");
        let (mut placed, mut kept) = (0u32, 0usize);
        for at in 0..count {
            let mut point = self.patrols.town.points[at];
            if point.waiting {
                placed += 1;
                point.listed = self.contacts.listings;
                if point.list_place == 0 {
                    point.list_place = self.place_missed_point(point.tile);
                }
            }
            if point.dropped() {
                let tile = (i32::from(point.tile.0), i32::from(point.tile.1));
                let term = crate::parity::unit_term(0, tile);
                self.patrols.retired_term = self.patrols.retired_term.wrapping_add(term);
                self.town_lists.drop_point(point);
                continue;
            }
            point.waiting = false;
            self.patrols.town.points[kept] = point;
            kept += 1;
        }
        self.patrols.town.points[kept..count].fill(TownPoint::default());
        self.patrols.town.count = u16::try_from(kept).expect("at most the count");
        assert!(crate::map::index(placed) <= count, "each once");
        placed
    }

    /// Places a point that missed the last flush's placements on the world's list, now that the
    /// next one runs, before the units made since; its `list_place`.
    fn place_missed_point(&mut self, tile: (u16, u16)) -> u16 {
        let ticking = core::mem::replace(&mut self.added.ticking, false);
        let list_place = self.list_point(tile);
        self.added.ticking = ticking;
        assert_eq!(self.added.ticking, ticking, "as it was");
        assert!(usize::from(list_place) <= crate::unit_list::PROJECTILE_PLACES, "a place or none");
        list_place
    }

    /// Folds the town points into `digest`.
    pub(crate) fn hash_town_points(&self, digest: u64) -> u64 {
        let mut hash = digest;
        for point in self.town_points() {
            let mut bytes = [0u8; 25];
            bytes[0] = point.owner;
            bytes[1] = point.animation;
            bytes[2..4].copy_from_slice(&point.tile.0.to_le_bytes());
            bytes[4..6].copy_from_slice(&point.tile.1.to_le_bytes());
            bytes[6..10].copy_from_slice(&point.carried_milliseconds.to_le_bytes());
            bytes[10..14].copy_from_slice(&point.id.to_le_bytes());
            bytes[14] = point.flags();
            bytes[15..19].copy_from_slice(&point.listed.to_le_bytes());
            bytes[19..21].copy_from_slice(&point.list_place.to_le_bytes());
            bytes[21..].copy_from_slice(&point.group.to_le_bytes());
            for byte in bytes {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        assert!(self.town_points().len() <= TOWN_POINTS_MAX, "a bounded table");
        assert!(!self.town_points().is_empty() || hash == digest, "none, no change");
        hash
    }
}

impl World<'_> {
    /// `CreatePlayers_0052f327` for a generated game (`notes/players.md` 9.13): player by player
    /// from the world's slot, the tree's epochs from the settings (`SetEpochsFromSettings`
    /// 005bc8f6, `epochs[slot - 1]`, the world's the first seat's: the start and the highest),
    /// then the units the generator made for it added (`AddPendingUnits(0, 1)` 00554584, each through `EEPlayer::AddUnit`
    /// 005549d1 and its slot 48, [`World::add_generated_units`]), then the tree's start
    /// (`SetUpAtGameStart` 005bc173), whose replayed epochs reach the computer players' hooks:
    /// a computer player's favorites drawn, a human's catch-ups of the computer players in the
    /// slots below. The game's start message raised the towns' joins before the load and a
    /// random map loads with the loading flag down, so the towns and herds form here, as the
    /// units come, and no start sweeps them afterwards. `computers` are the computer seats, a
    /// bit each.
    pub fn create_generated_players(&mut self, epochs: &[(u8, u8)], computers: u32) {
        assert!(!self.recording.loading, "a random map loads with the loading flag down");
        assert!(self.towns_on(), "the start message raised the joins (00660c45, 0x407)");
        assert!(epochs.len() < usize::from(self.player_count()), "a tree a seat");
        self.set_computer_kinds(computers);
        self.recording.creating_players = true;
        // The units stand on the world's list in the order the players are made, not in the
        // script's: each player's pass queues its own (`QueueUnitForWorldAdd_0053b8e7`), and the
        // points its towns make follow them.
        for index in 0..self.unit_count {
            self.unit_list.remove(index);
        }
        for player in 0..self.player_count() {
            // The world's own player has a tree too, at the settings' epochs like every other's.
            let tree = epochs.get(usize::from(player.max(1)) - 1).copied();
            self.uncount_generated_units(player);
            if let Some((start, highest)) = tree {
                self.set_epochs_from_settings(player, start, highest);
            }
            self.add_generated_units(player);
            if let Some((start, highest)) = tree {
                self.start_epochs(player, start, highest);
            }
            self.reference_citizens(player);
        }
        self.recording.creating_players = false;
        assert!(!self.recording.creating_players, "only while the players are made");
    }

    /// A building the generator made, finished as it is made (`SetConstructionFinished(1, 0, 0)`,
    /// [`World::gain_finished`]). It joins no town yet: NeoEE draws a second capitol's patrol
    /// points only in `AddPendingUnits` ([`World::add_generated_units`], **[sure, `cargo
    /// oracle`, 2026-12-22]**). Returns how many units the building moved off its footprint.
    pub fn finish_generated(&mut self, id: u32) -> u32 {
        assert!(!self.towns_on(), "the towns take buildings as the players are made");
        let before = self.town_points().len();
        let moved = self.gain_finished(id);
        assert_eq!(self.town_points().len(), before, "no point is made here");
        moved
    }

    /// The generated units of `player` count toward no epoch. Each one's `AddUnit` (005549d1,
    /// from `AddPendingUnits` in this pass) researches its class's tech through the tree's slot
    /// 4 (`ResearchTech` 005bc4b6), whose count toward the next epoch (`CountTowardAdvance`
    /// 005bd9b8) needs the epoch node's `+0x50`. A new tree's nodes hold 0 there and in their
    /// counters (`EETechTreeEpoch` 005bd54e), and only the tree's start sets the byte
    /// (`SetUpAtGameStart` 005bc173, at 005bc1da), after the units are added: so no counter has
    /// moved when the start runs. The port researched each unit's tech as it was made
    /// ([`World::spawn`]), counting toward epoch 1; those counts are taken back here, before
    /// the start. Returns how many were taken back.
    fn uncount_generated_units(&mut self, player: u8) -> u32 {
        let progress = &mut self.player_state_mut(player).epoch_progress;
        let counted = progress.iter().map(|c| u32::from(*c)).sum();
        *progress = [0; crate::techs::EPOCH_COUNT as usize];
        assert!(self.player_state(player).epoch_progress.iter().all(|c| *c == 0), "none moved");
        assert!(!self.recording.loading, "a fresh tree, not a file's");
        counted
    }

    /// `AddPendingUnits(0, 1)` for `player`'s units as the generator made them (its pending
    /// list, in the order made): each joins its owner's towns (`OnBuildingCompleted` 0055c315
    /// → `AddBuildingToTowns_00554f11`) and, an animal, its herd (`JoinOrCreateHerd_00554bfd`,
    /// at once, with its draws). A town of two buildings makes its patrol points then, units at
    /// the end of the pending list, which take their ids after the others. The rest of `AddUnit`
    /// (the active list, the sectors) the port did as each unit was made, which draws nothing.
    /// Returns how many units were added.
    fn add_generated_units(&mut self, player: u8) -> u32 {
        self.relist_player_units(player);
        let mut added = 0u32;
        for index in 0..self.unit_count {
            let unit = self.units()[crate::map::index(index)];
            if unit.owner != player || !unit.alive || unit.held {
                continue;
            }
            self.town_gained(index);
            let joining = crate::herds::Joining {
                id: unit.id,
                mother: crate::herds::NO_UNIT,
                size: crate::herds::GROWN,
                grow_at: 0,
            };
            let _ = self.join_herd(index, joining);
            added += 1;
        }
        self.reserve_town_point_serials();
        assert!(added <= self.unit_count, "each unit once");
        assert!(usize::from(self.patrols.town.count) <= TOWN_POINTS_MAX, "a bounded table");
        added
    }
}

/// Sorts `set` and moves its distinct tiles to the front, as a point set holds them: returns
/// how many there are.
fn distinct_sorted(set: &mut [(i32, i32)]) -> usize {
    set.sort_unstable();
    let mut distinct = 0usize;
    for at in 0..set.len() {
        if distinct == 0 || set[distinct - 1] != set[at] {
            set[distinct] = set[at];
            distinct += 1;
        }
    }
    assert!(distinct <= set.len(), "at most every tile");
    assert!(set[..distinct].windows(2).all(|w| w[0] < w[1]), "sorted and distinct");
    distinct
}

/// The hull of the distinct tiles in `set` (sorted in place), its vertices into `vertices` in
/// the original's order (00417bb1): counter-clockwise from the lowest tile, the highest x
/// among equals; with two vertices or fewer, the sort's order, y up and then x down. Returns
/// the vertex count.
pub(crate) fn hull_in_order(set: &mut [(i32, i32)], vertices: &mut [(i32, i32)]) -> usize {
    assert!(vertices.len() > set.len(), "room for every vertex and the scratch");
    let distinct = distinct_sorted(set);
    let sorted = rts_engine::points::Sorted::new(&set[..distinct]);
    let count = rts_engine::points::Hull::of(&sorted, vertices).vertices().len();
    let order = |p: &(i32, i32)| (p.1, -p.0);
    if count <= 2 {
        vertices[..count].sort_unstable_by_key(order);
    } else {
        let pivot = (0..count).min_by_key(|i| order(&vertices[*i])).expect("a vertex");
        vertices[..count].rotate_left(pivot);
    }
    assert!(count <= distinct, "vertices are tiles");
    assert!(count == 0 || (0..count).all(|i| order(&vertices[0]) <= order(&vertices[i])));
    count
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::hull_in_order;

    /// The ticks a file owes run once, at the file's rate whatever the game's: the world is then
    /// the one that ran them at that rate itself, and a second call runs none. The steps of a
    /// game played alone are the same ticks. The game's rate comes back after them, and a speed
    /// set during them stays.
    #[test]
    fn the_owed_ticks_run_once() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut plain_fixture = crate::world::tests::Fixture::new();
        let (mut world, mut plain) = (fixture.world(2), plain_fixture.world(2));
        world.set_owed_ticks((15, 44));
        assert_eq!(world.checksum(), plain.checksum(), "owed, not run");
        let mut thought = 0;
        world.run_owed_ticks(&mut |_| thought += 1);
        plain.set_rate(44);
        (0..15).for_each(|_| plain.step());
        assert_eq!(world.now_milliseconds(), plain.now_milliseconds(), "the file's steps");
        assert_eq!(world.time_step().rate, crate::time::RATE_STANDARD, "the game's own again");
        assert_eq!((world.tick(), world.checksum()), (15, plain.checksum()));
        assert!(thought >= 15, "the players have their turn in each");
        world.run_owed_ticks(&mut |_| ());
        assert_eq!(world.tick(), 15, "spent");
        let mut alone_fixture = crate::world::tests::Fixture::new();
        let mut alone = alone_fixture.world(2);
        alone.set_owed_ticks((2, 44));
        alone.step_with(&mut |w| w.set_speed(1.5));
        assert_eq!(alone.now_milliseconds(), 22, "1000 / 44");
        alone.step();
        assert_eq!(alone.now_milliseconds(), 56, "then 1500 / 44");
        alone.step();
        assert_eq!(alone.now_milliseconds(), 131, "then a granted 75");
    }

    /// The load's `Update` (0055a091) makes every player's town points in slot order, player
    /// 1's before player 2's whoever has an AI (neoee-10's draws 41 to 52 under it); the
    /// set-up's walk then finds the groups made and makes none.
    #[test]
    fn the_load_makes_the_town_points_in_slot_order() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        fixture.players = 3;
        let point = usize::from(super::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(3);
        world.set_computer_kinds(1 << 1);
        for (owner, x) in [(2u8, 80.5f32), (1, 40.5)] {
            world.spawn(owner, 4, x, 64.5, None).unwrap();
            world.spawn(owner, 4, x + 6.0, 64.5, None).unwrap();
        }
        world.load_towns();
        assert!(world.town_points().is_empty(), "the towns are built with no group");
        world.recording.loading = true;
        world.refresh_loaded_town_groups();
        let owners: std::vec::Vec<u8> = world.town_points().iter().map(|p| p.owner).collect();
        assert_eq!(owners, [1, 1, 2, 2], "player 1's first");
        let chunk: [u8; 0] = [];
        assert_eq!(world.set_up_players(&chunk), 0, "the set-up finds the groups");
    }

    /// A generated game's `CreatePlayers_0052f327`, player by player: computer 1's tree start
    /// draws its land favorite for epoch 0 (two draws, 0043dcbf → 00430492), then human 2's
    /// epochs 0 and 1 each catch computer 1 up (0055a569, a draw each), outside any load; the
    /// favorite waits for the computer players' start, and the computer seats are the ones
    /// given. Without the pass, the same tree starts draw nothing.
    #[test]
    fn a_generated_start_draws_player_by_player() {
        let make = || {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.players = 3;
            let epoch = |id| crate::techs::Tech { id, ..crate::techs::Tech::default() };
            fixture.techs.splice(0..0, (0..2).map(epoch));
            fixture.classes[2].unit_class = 5;
            (fixture.classes[2].unit_kind, fixture.classes[2].attack) = (2, 1.0);
            fixture
        };
        let (mut fixture, mut other) = (make(), make());
        let mut world = fixture.world(7);
        world.start_towns();
        let mut random = rts_engine::random::Random::with_state(world.random_state());
        world.create_generated_players(&[(1, 13), (1, 13)], 1 << 1);
        for _ in 0..4 {
            let _ = random.next_in_series();
        }
        assert_eq!(world.random_state(), random.state(), "two picks' draws, two catch-ups");
        let drawn = world.computer_state.drawn[1].expect("drawn");
        assert_eq!((drawn.land, drawn.epoch), (Some(2), 1), "for the epoch it stands in");
        assert!(world.computer_state.drawn[2].is_none(), "a human keeps no favorites");
        assert_eq!(world.computer_slots(), 1 << 1, "the computer seat alone");
        assert!(!world.recording.creating_players, "only while the players are made");
        let mut plain = other.world(7);
        let before = plain.random_state();
        plain.start_epochs(1, 1, 13);
        plain.start_epochs(2, 1, 13);
        assert_eq!(plain.random_state(), before, "no pass, no draw");
    }

    /// Two buildings a generator makes for one player make their town's patrol points only as the
    /// player is made, with ids after its other units' (NeoEE's `_Neo DuPlains`, two capitols a
    /// person): finishing them draws no point.
    #[test]
    fn a_generated_towns_points_come_with_its_player() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let point = usize::from(super::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.stop_towns();
        let mut last = 0;
        for x in [29.5, 33.5] {
            last = world.spawn(1, 4, x, 29.5, None).unwrap();
            let state = world.random_state();
            world.finish_generated(last);
            assert_eq!(world.random_state(), state, "no point's draws");
        }
        assert!(world.town_points().is_empty(), "none while the map is made");
        world.start_towns();
        let players = usize::from(world.player_count()) - 1;
        world.create_generated_players(&[(0, 13); 8][..players], 0);
        assert_eq!(world.town_points().len(), 2, "a point on each end");
        assert!(world.town_points().iter().all(|p| p.id > last), "after the units");
    }

    /// A generated map's units stand on the world's list in the order the players are made,
    /// whatever order the script placed them in, a later one first in its column: nature's
    /// animal, placed last, goes behind the players' units of its column (0x00000053 behind
    /// 0x02000000 and 0x02000001 in the hunt's raids 2005, at tick 0).
    #[test]
    fn a_generated_start_lists_its_units_player_by_player() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(5);
        world.start_towns();
        let mut made = |owner: u8, y: f32| {
            let id = world.spawn(owner, 1, 6.5, y, None).unwrap();
            world.index_of(id).unwrap()
        };
        let [late, early, second, nature] =
            [(2, 4.5), (1, 6.5), (1, 8.5), (0, 10.5)].map(|(owner, y)| made(owner, y));
        world.create_generated_players(&[(0, 13), (0, 13)], 0);
        let mut order = std::vec::Vec::new();
        world.unit_list.order(&mut |slot| order.push(slot));
        assert_eq!(order, [late, second, early, nature], "the world's own first, so last");
    }

    /// A generated start's units count toward no epoch (005bd9b8 needs the node's `+0x50`,
    /// which only `SetUpAtGameStart` 005bc173 sets, after `AddPendingUnits`): two units of a
    /// counting class made before the pass leave every counter of a start in epoch 0 at 0 but
    /// its own (its requirement), though their tech is researched; one made after the start
    /// counts toward epoch 1, the start's next.
    #[test]
    fn a_generated_start_counts_its_units_toward_no_epoch() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let epoch = |id| crate::techs::Tech { id, ..crate::techs::Tech::default() };
        fixture.techs.splice(0..0, (0..2).map(epoch));
        let counting = crate::techs::Tech {
            id: 9970,
            object: 1,
            counts_toward_next_epoch: true,
            ..crate::techs::Tech::default()
        };
        let at = fixture.techs.partition_point(|t| t.id < 9970);
        fixture.techs.insert(at, counting);
        fixture.classes[1].tech_id = 9970;
        let mut world = fixture.world(5);
        let position = world.techs().iter().position(|t| t.id == 9970).expect("the tech");
        let position = u16::try_from(position).unwrap();
        world.start_towns();
        world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        assert_eq!(world.player_state(1).epoch_progress[1], 2, "the port counted as it made");
        world.create_generated_players(&[(0, 13), (0, 13)], 0);
        assert!(world.researched(1, position), "the class's tech is researched");
        assert_eq!(world.player_state(1).epoch_progress, [0; 14], "no counter moved");
        world.spawn(1, 1, 8.5, 6.5, None).unwrap();
        assert_eq!(world.player_state(1).epoch_progress[1], 1, "a unit made after counts");
    }

    /// neoee-6's town of six buildings (`notes/parity.md` 7.9): the original made its points
    /// at (64,55), (70,61), (68,63) and (64,61), its hull from the lowest tile round
    /// counter-clockwise, the two tiles on edges left out.
    #[test]
    fn the_hull_runs_from_the_lowest_tile_counter_clockwise() {
        let mut set = [(70, 61), (66, 59), (64, 61), (69, 60), (68, 63), (64, 55)];
        let mut vertices = [(0, 0); 7];
        let count = hull_in_order(&mut set, &mut vertices);
        assert_eq!(&vertices[..count], &[(64, 55), (70, 61), (68, 63), (64, 61)]);
        let mut pair = [(3, 4), (5, 4)];
        let count = hull_in_order(&mut pair, &mut vertices);
        assert_eq!(&vertices[..count], &[(5, 4), (3, 4)], "y up, then x down");
    }

    /// A town's tiles are a set (`EETown::AddTile` 004a69e3): a third building raised on the
    /// first one's tile adds no tile, so the town still finds its group of two points, as the
    /// original's does, rather than handing the point set a tile twice.
    #[allow(clippy::large_stack_arrays, reason = "one town's points, on the way")]
    #[test]
    fn two_buildings_on_one_tile_give_it_once() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let point = usize::from(super::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        let spawn = |world: &mut crate::world::World<'_>, x: f32, y: f32| {
            let id = world.spawn(1, 4, x, y, None).unwrap();
            world.index_of(id).unwrap()
        };
        world.start_towns();
        let first = spawn(&mut world, 29.5, 29.5);
        world.town_gained(first);
        let second = spawn(&mut world, 33.5, 29.5);
        assert_eq!(world.town_gained(second), 2, "a point on each end");
        let third = spawn(&mut world, 29.5, 29.5);
        assert_eq!(world.town_gained(third), 0, "no point more");
        let mut points = [crate::patrol::Point::FREE; crate::town_list::VERTICES_MAX];
        let group = world.town_group_of(1, (29, 29), &mut points).expect("the town's group");
        let tiles = points[..usize::from(group.count)].iter().map(|p| p.tile);
        assert!(tiles.eq([(32, 28), (28, 28)]), "each tile once");
        assert!(group.closed && group.town);
    }
}

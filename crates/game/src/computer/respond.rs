//! The combat manager's answer to an attack (`EECPCombatManager::RespondToAttack`, slot 1,
//! 0047111d) and the hit buckets that call it (`RecordAttackOnUnit_0046fd28`;
//! `notes/computer_players.md` 5.3.1).
//!
//! **The buckets.** The combat manager keeps a map of influence-grid cells (`+0x04`, the cell a
//! tile divided by the grid's side of nine tiles, `FUN_004a028d` → `FUN_004a07c9(map, 9)`) to a
//! count. Three hooks add to it, each only for a citizen or a fishing boat (`u+0x347`, unit classes
//! 6 and 22) of a computer player still in the game, standing on the map:
//!
//! - its death (`EEComputerPlayer::OnUnitKilled` 0043f736 → `CombatHookOnUnitAttacked_00471f8e`,
//!   the class not a fighting one, `IsCombatUnitClass_00470823`, which a citizen's never is):
//!   one at the unit's own cell;
//! - a trigger's order to it (slot 19, 004301cd, which runs the same hook on the living unit):
//!   one at its own cell too;
//! - the path manager's thirty-second sweep handing it over (slot 43, 0043f4ed): five at the
//!   cell of its order's point (goal slot 10) when that point is not the origin, else one at its
//!   own cell.
//!
//! A new cell takes the count; a known one adds to it and, past 20, the manager answers at the
//! unit's tile (`RespondToAttack(player, tile, 0, 0, 1, 1, 1)`) and forgets the cell. A flare
//! sent by an ally (`EEMSendFlare` → slot 38, 0043d724) asks the same answer at its tile with
//! every flag set.
//!
//! **The answer** (read in the disassembly at 0047111d..004716b9, `notes/computer_players.md`
//! 8.y): a task of kind 10, mode 2, active, at the tile, against a hostile player drawn
//! (`PickRandomHostilePlayer`, one draw when anyone is hostile). The needed strength and the
//! units already answering are summed and then overwritten, so they decide nothing and are not
//! kept. Then by the tile's AI area (`GetAreaRecordAtTile` 0041c537):
//!
//! - none, or an edge area (kind 4): the sub-groups already answering (`FUN_004737e7` with
//!   `FUN_00473a53`: units, not aboard, active, kind 10), nearest first, each with its wait
//!   cleared and its task re-tested (slot 77, condition 1002); the first whose task ended, or
//!   that has units within 300 squared tiles, is taken. No group is made.
//! - otherwise: "near water" is the tile's class (deep or shallow water), or, on a map of more
//!   than 300 water tiles, a tile of the area's list (`EEAIContinent+0x68`) within six tiles
//!   (squared below 37); the sub-groups that may answer (`FUN_0047384b` with `FUN_0046f015`)
//!   are taken nearest first, the walk stopping after the first that is not fighting (3000 or
//!   3004). A group is wanted.
//!
//! Taken sub-groups, the last first, are handed the task (slot 5); with none taken, a group is
//! made only when the caller allowed it (a flare). The group is made as the launcher makes one
//! (`CreateAttackGroup_00450f36(task, 0)`, `computer::attack_group`), each sub-group, land, sea
//! and air, taking the active task as it is made (slots 60 and 5).
//! So a hit that finds sub-groups to send also makes a group, and one that finds none does not
//! **[sure as read; odd]**.
//!
//! **When.** The original answers inside the hook. The port notes the answer as the hook runs
//! and the world calls its players' hook at once to run it (`World::answer_now`,
//! `crate::participants`): after the command that raised a flare or killed, after the path sweep
//! (whose own answers run between two units handed over, as in the original),
//! after the area effects, after each unit's or shot's turn in the unit pass, after the
//! calamities and after the trigger pass. A hook that is no computer player leaves them for
//! [`Computers::step`].
//!
//! Stand-ins, each marked: an answer from a death in the unit pass runs after the turn in which
//! the unit died, not inside its `Kill`, so draws later in that turn come first; the port's
//! groups and sub-groups are listed in slot then movement-type order.
//!
//! A person who raised the flare hears the reply (0x3048, 0x302a, 0x300c by the first
//! sub-group's kind, or 0x3070 when none went, through `FUN_00484eb3`; `computer::chat`), and
//! the casters a made group takes join its land sub-group as every group's do.

use super::groups::{self, GROUPS_MAX, View};
use super::groups::{SUBS, store::KEPT_MAX, type_at};
use super::intelligence::{AIR, SEA};
use super::{Computer, Computers};
use crate::behavior::Target;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The influence grid's cell side in tiles (`FUN_004a028d`: `FUN_004a07c9(map, 9)`).
pub const CELL_TILES: u32 = 9;
/// Cells one player's buckets hold: every cell of the largest map, 57 a side.
pub const CELLS_MAX: usize = (rts_engine::map::SIDE_MAX.div_ceil(CELL_TILES) as usize).pow(2);
/// The cells the fixed words hold; the further ones follow them, so few cells save and hash as
/// they did when this was the limit.
const CELLS_HEAD: usize = 32;
/// Answers noted and not yet run, past which the game stops. A person's flare asks every ally at
/// once, nine in a ten-player game, and several may come in a tick.
pub const PENDING_MAX: usize = 128;
/// The answers the fixed words hold; the further ones follow the further cells.
const PENDING_HEAD: usize = 8;
/// A bucket answers once its count passes this (`0x14 < count`).
pub const RESPOND_ABOVE: u16 = 20;
/// What a death and a sweep add (`local_8`: 1, or 5 at the order's point).
pub const KILLED_WEIGHT: u16 = 1;
pub const SWEPT_WEIGHT: u16 = 5;
/// The task the answer hands over: kind 10, mode 2.
const MODE_RESPOND: u8 = 2;
/// An answering sub-group within this squared distance of the tile is re-tasked (`< 0x12d`).
const NEAR_SQUARED: i64 = 300;
/// A tile of the area's list within this squared distance makes the tile near water (`< 0x25`).
const SHORE_SQUARED: i64 = 36;
/// The water tiles a map needs before the area's list is looked at (`0x12d <= DAT_00917ce4`).
const WATER_TILES_ABOVE: u32 = 300;
/// The states a walk passes over while it takes more (`+0x1d0` 3000 or 3004).
const FIGHTING: [u16; 2] = [groups::FIGHT, groups::RETREAT];
/// The words the buckets save as before the further cells: a count and the first cells a
/// player, then the answers.
pub const HITS_WORDS: usize = PLAYER_COUNT_MAX * (1 + CELLS_HEAD) + 1 + 2 * PENDING_HEAD;
const _: () = assert!(CELLS_MAX == 57 * 57 && CELLS_MAX < 1 << 16, "a count in a half word");
const _: () = assert!(PENDING_MAX <= 255, "a count in a byte");
const _: () = assert!(512 / CELL_TILES < 256, "a cell index in a byte");
const _: () = assert!(NEAR_SQUARED == 0x12c && SHORE_SQUARED == 0x24, "as compared");

/// One bucket: a cell and its count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub x: u8,
    pub y: u8,
    pub count: u16,
}

impl Cell {
    fn word(self) -> u32 {
        u32::from(self.x) | u32::from(self.y) << 8 | u32::from(self.count) << 16
    }

    fn of(word: u32) -> Cell {
        let [x, y, low, high] = word.to_le_bytes();
        let cell = Cell { x, y, count: u16::from_le_bytes([low, high]) };
        assert_eq!(cell.word(), word, "the same word back");
        cell
    }
}

/// An answer asked of `player`'s combat manager: by `asking` (itself for a hit, the flare's
/// sender for a flare), at `tile`, and whether a group may be made when no sub-group is taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Response {
    pub player: u8,
    pub asking: u8,
    pub tile: (u16, u16),
    pub may_make: bool,
}

impl Response {
    fn words(self) -> [u32; 2] {
        assert!(usize::from(self.player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(self.asking) < PLAYER_COUNT_MAX, "a player slot");
        let flags =
            u32::from(self.player) | u32::from(self.asking) << 8 | u32::from(self.may_make) << 16;
        [flags, u32::from(self.tile.0) | u32::from(self.tile.1) << 16]
    }

    /// The answer of two words [`Response::words`] gave; `None` for others.
    fn of([flags, tile]: [u32; 2]) -> Option<Response> {
        let player = u8::try_from(flags & 0xff).expect("masked");
        let asking = u8::try_from(flags >> 8 & 0xff).expect("masked");
        let slots = [player, asking].iter().all(|slot| usize::from(*slot) < PLAYER_COUNT_MAX);
        if flags >> 16 > 1 || !slots {
            return None;
        }
        let half = |word: u32| u16::try_from(word & 0xffff).expect("masked");
        let tile = (half(tile), half(tile >> 16));
        let response = Response { player, asking, tile, may_make: flags >> 16 == 1 };
        assert_eq!(response.words()[0], flags, "the same words back");
        Some(response)
    }
}

/// Which sub-groups may answer (the last three bytes of `RespondToAttack`'s arguments, the
/// bytes at `+1`, `+3` and `+2` of `FUN_0046f015`'s record).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Answerers {
    land: bool,
    air: bool,
    sea: bool,
}

/// A hit's and a flare's: anybody.
const ANYBODY: Answerers = Answerers { land: true, air: true, sea: true };

/// Every player's buckets, and the answers noted and not yet run.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Hits {
    cells: [[Cell; CELLS_MAX]; PLAYER_COUNT_MAX],
    counts: [u16; PLAYER_COUNT_MAX],
    pending: [Response; PENDING_MAX],
    pending_count: u8,
    /// The combat manager's `+0x64` cleared: while the think's end kills the swept units
    /// (0043fb00) nothing is counted. Set only inside that step, so never saved.
    pub(crate) muted: bool,
}

/// What they hold, without the room left.
impl core::fmt::Debug for Hits {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        assert!(usize::from(self.pending_count) <= PENDING_MAX, "bounded");
        let mut hits = f.debug_struct("Hits");
        for player in (0u8..).take(PLAYER_COUNT_MAX).filter(|p| !self.cells(*p).is_empty()) {
            hits.field("player", &player).field("cells", &self.cells(player));
        }
        let pending = &self.pending[..usize::from(self.pending_count)];
        hits.field("pending", &pending).field("muted", &self.muted).finish()
    }
}

impl Hits {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world's tables")]
    pub const EMPTY: Hits = Hits {
        cells: [[Cell { x: 0, y: 0, count: 0 }; CELLS_MAX]; PLAYER_COUNT_MAX],
        counts: [0; PLAYER_COUNT_MAX],
        pending: [Response { player: 0, asking: 0, tile: (0, 0), may_make: false }; PENDING_MAX],
        pending_count: 0,
        muted: false,
    };

    /// Empties everything, in place.
    pub(crate) fn reset(&mut self) {
        self.cells.iter_mut().for_each(|cells| cells.fill(Cell::default()));
        self.counts = [0; PLAYER_COUNT_MAX];
        self.pending = [Response::default(); PENDING_MAX];
        (self.pending_count, self.muted) = (0, false);
        assert!(!self.any(), "nothing kept");
    }

    /// Whether anything is kept, which the checksum then covers.
    pub fn any(&self) -> bool {
        let any = self.pending_count > 0 || self.counts.iter().any(|c| *c > 0);
        // Each list is packed, so its first place tells for the rest.
        assert!(any || self.cells.iter().all(|c| c[0] == Cell::default()), "no cell uncounted");
        assert!(any || self.pending[0] == Response::default(), "no answer uncounted");
        any
    }

    /// Whether answers wait to be run (`World::answer_now`).
    pub(crate) fn waiting(&self) -> bool {
        assert!(usize::from(self.pending_count) <= PENDING_MAX, "bounded");
        let first = self.pending[0];
        assert!(self.pending_count > 0 || first == Response::default(), "an empty list is clear");
        self.pending_count > 0
    }

    /// `player`'s buckets from an original saved game: each a cell and its count. Off any
    /// map or without a count, one is not kept **[port]**; a file with more than [`CELLS_MAX`] is
    /// refused (`crate::load_room`).
    pub(super) fn load_cells(&mut self, player: u8, saved: impl Iterator<Item = [i32; 3]>) {
        let player = usize::from(player);
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        let mut count = 0usize;
        for [x, y, hits] in saved {
            let cell = (u8::try_from(x), u8::try_from(y), u16::try_from(hits));
            let (Ok(x), Ok(y), Ok(hits)) = cell else { continue };
            if hits > 0 {
                let cell = Cell { x, y, count: hits };
                crate::room::push("cells of a file", &mut self.cells[player], &mut count, cell);
            }
        }
        self.cells[player][count..].fill(Cell::default());
        self.counts[player] = u16::try_from(count).expect("bounded");
        assert!(count <= CELLS_MAX, "a bounded list");
    }

    /// `player`'s buckets.
    pub fn cells(&self, player: u8) -> &[Cell] {
        let player = usize::from(player);
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        let cells = &self.cells[player][..usize::from(self.counts[player])];
        assert!(cells.iter().all(|c| c.count > 0), "a bucket holds a count");
        cells
    }

    /// Its words for the save and the checksum.
    pub fn visit(&self, visit: &mut dyn FnMut(u32)) {
        let mut words = 0usize;
        let mut visit = |word: u32| {
            words += 1;
            visit(word);
        };
        for (cells, count) in self.cells.iter().zip(self.counts) {
            visit(u32::from(count));
            cells[..CELLS_HEAD].iter().for_each(|cell| visit(cell.word()));
        }
        visit(u32::from(self.pending_count));
        for response in &self.pending[..PENDING_HEAD] {
            response.words().into_iter().for_each(&mut visit);
        }
        let mut further = 0usize;
        for (cells, count) in self.cells.iter().zip(self.counts) {
            for cell in cells[..usize::from(count)].iter().skip(CELLS_HEAD) {
                visit(cell.word());
                further += 1;
            }
        }
        for response in self.pending[..usize::from(self.pending_count)].iter().skip(PENDING_HEAD) {
            response.words().into_iter().for_each(&mut visit);
            further += 2;
        }
        assert_eq!(words, HITS_WORDS + further, "a fixed layout, then the further ones");
        assert!(usize::from(self.pending_count) <= PENDING_MAX, "bounded");
        assert!(!self.muted, "muted only inside the think's end");
    }

    /// The buckets from the words [`Hits::visit`] gives, into `kept` when there is one, else only
    /// checked; `None` for words none make, `kept` then holding some of them.
    pub fn read(next: &mut dyn FnMut() -> Option<u32>, mut kept: Option<&mut Hits>) -> Option<()> {
        if let Some(hits) = &mut kept {
            hits.reset();
        }
        let mut counts = [0usize; PLAYER_COUNT_MAX];
        for (player, count) in counts.iter_mut().enumerate() {
            *count = usize::try_from(next()?).ok().filter(|c| *c <= CELLS_MAX)?;
            for at in 0..CELLS_HEAD {
                let word = next()?;
                let cell = Cell::of(word);
                if (at < *count) != (cell.count > 0) || (cell.count == 0 && word != 0) {
                    return None;
                }
                if let Some(hits) = &mut kept {
                    hits.cells[player][at] = cell;
                }
            }
            if let Some(hits) = &mut kept {
                hits.counts[player] = u16::try_from(*count).expect("bounded");
            }
        }
        let mut pending = [Response::default(); PENDING_MAX];
        let noted = usize::try_from(next()?).ok().filter(|c| *c <= PENDING_MAX)?;
        for (at, response) in pending[..PENDING_HEAD].iter_mut().enumerate() {
            *response = Response::of([next()?, next()?])?;
            if at >= noted && *response != Response::default() {
                return None;
            }
        }
        for (player, count) in counts.iter().enumerate() {
            for at in CELLS_HEAD..*count {
                let cell = Cell::of(next()?);
                if cell.count == 0 {
                    return None;
                }
                if let Some(hits) = &mut kept {
                    hits.cells[player][at] = cell;
                }
            }
        }
        for response in pending[..noted].iter_mut().skip(PENDING_HEAD) {
            *response = Response::of([next()?, next()?])?;
        }
        if let Some(hits) = &mut kept {
            hits.pending = pending;
            hits.pending_count = u8::try_from(noted).expect("bounded");
        }
        assert!(noted <= PENDING_MAX, "bounded");
        assert!(counts.iter().all(|c| *c <= CELLS_MAX), "bounded buckets");
        Some(())
    }

    /// Notes an answer for the computer players' next step. The game stops when the list is full.
    fn post(&mut self, response: Response) {
        let held = usize::from(self.pending_count);
        let at = crate::room::place("attacks to answer", held, PENDING_MAX);
        self.pending[at] = response;
        self.pending_count += 1;
        assert!(usize::from(self.pending_count) <= PENDING_MAX, "bounded");
        assert!(usize::from(response.player) < PLAYER_COUNT_MAX, "a player slot");
    }
}

/// The cell of `tile` (`tile / 9` on each axis, as `idiv` on non-negative tiles).
pub fn cell_of((x, y): (u32, u32)) -> (u8, u8) {
    let cell = (x / CELL_TILES, y / CELL_TILES);
    let cell = (u8::try_from(cell.0).unwrap_or(u8::MAX), u8::try_from(cell.1).unwrap_or(u8::MAX));
    assert!(u32::from(cell.0) * CELL_TILES <= x, "never past the tile");
    assert!(u32::from(cell.1) * CELL_TILES <= y, "never past the tile");
    cell
}

/// `IsCombatUnitClass_00470823`: a class that moves (`+0x430` above 0.0), of a unit class
/// (`+0x4b4`) that fights (3, 4, 5, 7, 8, 10, 13 to 18, 21, 23, 26 to 28; never a citizen's 6
/// or a fishing boat's 22, and not one the class constructor marks `+0x620`, 9, 11, 12 and 20,
/// none of them listed), and not class 0x182.
pub(crate) fn combat_class(class: &crate::classes::Class, id: u16) -> bool {
    const EXCLUDED_ID: u16 = 0x182;
    let fights = class.maximum_velocity > 0.0 && fighting_kind(class) && id != EXCLUDED_ID;
    assert!(!fights || class.unit_class != 6, "a citizen does not fight");
    assert!(!fights || class.unit_class != crate::units::FISHING_BOAT_CLASS, "nor a boat");
    fights
}

/// Whether a class is of a unit class that fights (`FUN_00472067`, a unit's `FUN_004720bd`): what
/// the repair of a saved request's slots and of a saved sub-group's members asks (004820f0,
/// 0045da13). Unlike [`combat_class`] it asks neither whether the class moves nor which it is.
pub(crate) fn fighting_kind(class: &crate::classes::Class) -> bool {
    const FIGHTING: [i32; 17] = [3, 4, 5, 7, 8, 10, 13, 14, 15, 16, 17, 18, 21, 23, 26, 27, 28];
    let fights = FIGHTING.contains(&class.unit_class);
    assert!(!fights || class.unit_class > 2, "neither terrain, an animal nor a building");
    assert!(!fights || class.unit_class != 6, "nor a citizen");
    fights
}

/// Whether a unit counts for the buckets (`u+0x347`: unit classes 6 and 22) and stands on the
/// map (`+0x1c` not -10000: not held, not carried).
fn bucketed(world: &World<'_>, unit: &crate::units::Unit) -> bool {
    let class = world.class_of(unit).unit_class;
    let citizen = class == 6 || class == crate::units::FISHING_BOAT_CLASS;
    let carried = matches!(unit.ferry, crate::transport::Ferry::Carried { .. });
    let counted = citizen && !unit.held && !carried;
    assert!(!counted || unit.x >= 0.0, "on the map");
    assert!(!counted || unit.y >= 0.0, "on the map");
    counted
}

impl World<'_> {
    /// `RecordAttackOnUnit_0046fd28` for `player`'s unit at `tile`, adding `weight` at `cell`:
    /// a computer player still in the game counts it, and past 20 notes the answer at `tile`
    /// and forgets the cell. Returns whether an answer was noted.
    pub(crate) fn record_attack(
        &mut self,
        player: u8,
        tile: (u16, u16),
        cell: (u8, u8),
        weight: u16,
    ) -> bool {
        let slot = usize::from(player);
        assert!(slot < PLAYER_COUNT_MAX, "a player slot");
        assert!(weight == KILLED_WEIGHT || weight == SWEPT_WEIGHT, "a death or a sweep");
        let muted = self.combat.hits.muted;
        if muted || self.computer_state.players[slot].is_none() || self.player(player).is_none() {
            return false;
        }
        if self.out(player) {
            return false;
        }
        let hits = &mut self.combat.hits;
        let count = usize::from(hits.counts[slot]);
        let cells = &mut hits.cells[slot];
        let Some(at) = cells[..count].iter().position(|c| (c.x, c.y) == cell) else {
            crate::room::place("cells a player was hit in", count, CELLS_MAX);
            cells[count] = Cell { x: cell.0, y: cell.1, count: weight };
            hits.counts[slot] += 1;
            return false;
        };
        cells[at].count = cells[at].count.saturating_add(weight);
        if cells[at].count <= RESPOND_ABOVE {
            return false;
        }
        // The cell is erased, the rest keeping their order.
        cells.copy_within(at + 1..count, at);
        cells[count - 1] = Cell::default();
        hits.counts[slot] -= 1;
        assert!(cells[count - 1] == Cell::default(), "the tail cleared");
        let response = Response { player, asking: player, tile, may_make: false };
        hits.post(response);
        assert!(usize::from(self.combat.hits.counts[slot]) < count, "the cell forgotten");
        true
    }

    /// The unit at `index` dies (`EEComputerPlayer::OnUnitKilled` 0043f736, its combat hook
    /// 00471f8e): a computer player's citizen or fishing boat on the map counts once at its
    /// cell. A same-owner replacement (`AttackPairRelation_00546478` 1) is not counted; the
    /// caller skips it (`Killed::Replaced`).
    pub(crate) fn note_lost_to_attack(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive, "told as it dies");
        if combat_class(self.class_of(&unit), unit.class) {
            // A fighting class leaves the personnel, then the attack commander, at once.
            // `EECPPersonnel::RemoveUnit_00483ccb` erases it from the pool (a multimap by object
            // id) or else from every personnel request (`FUN_0048375a` → `FUN_0048206e`, the
            // slot erased and the share recomputed); found, and no transport container
            // (`FUN_00482a7a`), the area groups (`+0x68` set) let it go (`FUN_004717e1` →
            // 00451557 → `FUN_004570e5`) and its `+0x324` becomes 0x46cd6. Then `RemoveUnit`
            // (00451684) walks every group from the last. A dying unit's `+0x324` is never read
            // again.
            // A unit the load strands leaves too, though its player takes its seat only later here:
            // `SetUpGame` 0052e7c8 raises the world's `+0xba3` (`DAT_00918ea3`) for those kills
            // alone, which lets the hook run under the loading flag.
            let stranding = self.recording.stranding == Some(unit.owner);
            if stranding || self.computer_state.players[usize::from(unit.owner)].is_some() {
                self.remove_from_personnel(unit.owner, unit.class, unit.id);
                groups::drop_member(self, unit.owner, unit.id);
            }
            return;
        }
        self.count_hit(&unit);
    }

    /// What the combat hook does with a unit that is no fighter (00471ffa to 0047202c): a
    /// citizen or a fishing boat on the map (`u+0x347`) counts one at its own cell
    /// (`RecordAttackOnUnit_0046fd28` with 0), for its death or for a trigger's order to it
    /// ([`World::hold_for_computer`]).
    pub(super) fn count_hit(&mut self, unit: &crate::units::Unit) {
        assert!(!combat_class(self.class_of(unit), unit.class), "a fighter leaves its group");
        if !bucketed(self, unit) {
            return;
        }
        let (x, y) = self.anchor(unit);
        let tile = (u16::try_from(x).expect("a map tile"), u16::try_from(y).expect("a map tile"));
        // Past 20 the combat manager answers there and then, inside the `Kill` or the order.
        if self.record_attack(unit.owner, tile, cell_of((x, y)), KILLED_WEIGHT) {
            let _ = self.answer_inside_kill();
        }
        assert!(x < self.map().side() && y < self.map().side(), "on the map");
    }

    /// A flare `sender` raised at `tile` reaches the computer player `ally` (slot 38,
    /// 0043d724): one still in the game answers it with every flag set. Returns whether noted.
    pub(crate) fn post_flare_answer(&mut self, ally: u8, sender: u8, tile: (u16, u16)) -> bool {
        assert!(usize::from(ally) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(sender) < PLAYER_COUNT_MAX, "a player slot");
        let computer = self.computer_state.players[usize::from(ally)].is_some();
        if !computer || self.player(ally).is_none() || self.out(ally) {
            return false;
        }
        self.combat.hits.post(Response { player: ally, asking: sender, tile, may_make: true });
        true
    }
}

/// The point of `unit`'s order (goal slot 10 of `+0x1ec`, which 0046fd28 asks): the first goal
/// that is not an auto waypoint, whose own points the unit keeps while it walks to it. A goal
/// that leads to a tile answers the tile's centre. An attack no search has placed yet answers
/// its target's tile as it was made (0060ad45), and a gather the tile of its resource, else its
/// storage's (0060f6a4). `None` without an order, as a dead unit is, or for a goal whose point
/// the port lacks.
fn order_point(world: &World<'_>, unit: &crate::units::Unit) -> Option<(f32, f32)> {
    // `EEComplexUnit::Kill` clears every goal queue and `+0x1ec` with them (005ed6ac, 005ed704).
    // The port leaves a dying unit the goal it had, for its script, so that goal is no order.
    if !unit.alive {
        return None;
    }
    let ordered = crate::units::Unit { goal: unit.order_goal(), ..*unit };
    let point = match ordered.goal.target {
        Target::None => None,
        Target::Unit { tile, .. } => {
            let (x, y) = crate::behavior::recorded_corner(tile);
            crate::behavior::points::raw_point(&ordered).or(Some((x + 0.5, y + 0.5)))
        }
        Target::Gather { resource, storage, .. } => {
            let (x, y, _) = world.made_gather_point(resource, storage);
            crate::behavior::points::raw_point(&ordered).or(Some((x, y)))
        }
        _ => world.turn_aim(&ordered, crate::physics::Model::Land),
    };
    assert!(point.is_none() || ordered.goal.is_some(), "only an order has a point");
    assert!(point.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "a point");
    point
}

/// The cell and weight a swept unit counts at (0043f4ed → `RecordAttackOnUnit(unit, 1)`): its
/// order's point ([`order_point`]) floored, when beyond the origin, at five; else its own tile
/// at one.
pub(crate) fn swept_cell(world: &World<'_>, unit: &crate::units::Unit) -> ((u8, u8), u16) {
    let counted = match order_point(world, unit) {
        Some((x, y)) if x > 0.0 || y > 0.0 => {
            // Floored (`ROUND` then one less when above), then divided as `idiv` does: a
            // negative coordinate above -9 lands in cell 0 as a truncation from 0 does.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "floored")]
            let tile = (x.max(0.0) as u32, y.max(0.0) as u32);
            (cell_of(tile), SWEPT_WEIGHT)
        }
        _ => (cell_of(unit.tile()), KILLED_WEIGHT),
    };
    assert!(counted.1 == KILLED_WEIGHT || unit.order_goal().is_some(), "five for an order's");
    assert!(counted.1 == SWEPT_WEIGHT || counted.1 == KILLED_WEIGHT, "a weight");
    counted
}

/// A swept unit's count: its owner, its tile, the cell and the weight.
pub(crate) type SweptHit = (u8, (u16, u16), (u8, u8), u16);

/// Whether swept unit `id` counts for the buckets, and where: a dead one still on the world too,
/// its orders gone, so at its own tile (0043f4ed and 0046fd28 ask for no hit points).
pub(crate) fn swept_hit(world: &World<'_>, id: u32) -> Option<SweptHit> {
    let unit = world.unit(id)?;
    if !bucketed(world, unit) {
        return None;
    }
    let (x, y) = unit.tile();
    let tile = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
    let (cell, weight) = swept_cell(world, unit);
    assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "a player slot");
    assert!(weight > 0, "a count");
    Some((unit.owner, tile, cell, weight))
}

/// The squared distance between two tiles.
pub(super) fn squared(a: (u16, u16), b: (u16, u16)) -> i64 {
    let (dx, dy) = (i64::from(a.0) - i64::from(b.0), i64::from(a.1) - i64::from(b.1));
    let squared = dx * dx + dy * dy;
    assert!(squared >= 0, "a square");
    assert!(squared <= 2 * 512 * 512, "within the map");
    squared
}

/// The reply to a person whose flare the sub-group at `place` in its group answers
/// (`RespondToAttack` 0047111d, by the sub-group's kind `+0x1d4`): by sea for ships and
/// submarines (1 and 6), by air for aircraft and helicopters (2 and 5), else by land, the
/// transports (3 and 4) and the storms (7 and 8) too. A group's sub-groups that split off keep
/// their type's reply.
fn reply(place: usize) -> u16 {
    let ferry = groups::is_ferry(place);
    let message = match type_at(place) {
        _ if groups::is_storm(place) => super::chat::SENT_BY_LAND,
        _ if groups::is_helicopter(place) => super::chat::SENT_BY_AIR,
        SEA if !ferry => super::chat::SENT_BY_SEA,
        AIR => super::chat::SENT_BY_AIR,
        _ => super::chat::SENT_BY_LAND,
    };
    assert!(!groups::is_submarine(place) || message == super::chat::SENT_BY_SEA, "at sea");
    assert!(message != super::chat::NONE_SENT, "somebody goes");
    message
}

/// `FUN_00473a53`: a sub-group already answering an attack (units, not aboard, active, kind 10).
fn answering(sub: &View<'_>) -> bool {
    let answering = sub.count() > 0
        && sub.state != groups::ABOARD
        && sub.active
        && sub.kind == groups::KIND_RESPOND;
    assert!(!answering || groups::holds(sub.kind), "kind 10 holds its place");
    answering
}

/// `FUN_0046f015` with the bytes (near water, `who`): a sub-group that may answer, by its
/// `place` in the group. One with no units, aboard (2006), on a region (post 2), or active in
/// mode 3 passes only in mode 3, with units, off a region and not at a wonder; then land when
/// land may, the air when the air may, helicopters when either may, the sea and submarines when
/// the sea may and the tile is near water, and the transports never.
fn may_answer(
    world: &World<'_>,
    sub: &View<'_>,
    place: usize,
    (near, who): (bool, Answerers),
) -> bool {
    let special = sub.count() == 0
        || sub.state == groups::ABOARD
        || sub.post == groups::POST_REGION
        || (sub.active && sub.mode == 3);
    if special {
        let at_wonder = sub.target.is_some_and(|t| super::wonder_response::is_wonder(world, t));
        if sub.mode != 3 || sub.count() == 0 || sub.post == groups::POST_REGION || at_wonder {
            return false;
        }
    }
    let answers = match place {
        _ if sub.carrier != 0 => false,
        _ if groups::is_storm(place) => true,
        _ if groups::is_helicopter(place) => who.land || who.air,
        _ => match type_at(place) {
            SEA => near && who.sea,
            AIR => who.air,
            _ => who.land,
        },
    };
    assert!(sub.count() > 0 || !answers || !special, "units to send");
    assert!(!answers || sub.post != groups::POST_REGION, "never from a region");
    answers
}

/// The sub-groups `keep` passes (`FUN_004737e7`, `FUN_0047384b`: of every group but the area
/// groups), nearest to `tile` first, equals in slot then type order (the
/// list from the back into a multimap, `StdMultimapIntInsert_004732a2`, which puts an equal key
/// after those it holds). Returns (slot, place in the group, squared distance) and how many.
fn nearest(
    world: &mut World<'_>,
    (player, now): (u8, u32),
    tile: (u16, u16),
    keep: &dyn Fn(&World<'_>, &View<'_>, usize) -> bool,
) -> ([(u8, u16, i64); KEPT_MAX], usize) {
    let mut found = [(0u8, 0u16, 0i64); KEPT_MAX];
    let mut count = 0usize;
    for slot in 0..GROUPS_MAX {
        let group = world.groups.group(player, slot);
        // The area groups never answer (both walks skip a group with `+0x68` set).
        if group.mission.is_none() || group.area != 0 {
            continue;
        }
        // The group's vector in order.
        for place in world.groups.fighting(player, slot) {
            let sub = world.groups.view((player, slot, place));
            if !keep(world, &sub, place) {
                continue;
            }
            // Slot 18, unforced: the sub-group's cached position.
            let distance = squared(groups::position_at(world, now, (player, slot, place)), tile);
            let (slot, place) =
                (u8::try_from(slot).expect("small"), u16::try_from(place).expect("small"));
            // Insertion after every equal key: a stable insertion sort.
            let mut at = count;
            while at > 0 && found[at - 1].2 > distance {
                found[at] = found[at - 1];
                at -= 1;
            }
            found[at] = (slot, place, distance);
            count += 1;
        }
    }
    assert!(count <= found.len(), "a sub-group each at most");
    assert!(found[..count].windows(2).all(|w| w[0].2 <= w[1].2), "nearest first");
    assert!(found[..count].iter().all(|f| usize::from(f.1) < SUBS), "places in the group");
    (found, count)
}

/// Whether `tile` is near water for the answer: deep or shallow water itself, or, on a map of
/// more than 300 water tiles, a tile of its area's list within six tiles.
fn near_water(world: &World<'_>, area: u16, tile: (u16, u16)) -> bool {
    let class = world.map_tile((i32::from(tile.0), i32::from(tile.1))).map_or(0, |t| t.class);
    if class == rts_engine::map::TILE_CLASS_DEEP_WATER
        || class == rts_engine::map::TILE_CLASS_SHALLOW_WATER
    {
        return true;
    }
    if world.continents().water_tiles <= WATER_TILES_ABOVE {
        return false;
    }
    let (x, y) = (i32::from(tile.0), i32::from(tile.1));
    for dy in -6..=6i32 {
        for dx in -6..=6i32 {
            if i64::from(dx * dx + dy * dy) <= SHORE_SQUARED
                && world.on_area_list(area, (x + dx, y + dy))
            {
                return true;
            }
        }
    }
    assert!(area != 0, "an area's list");
    assert!(class != rts_engine::map::TILE_CLASS_DEEP_WATER, "water is near itself");
    false
}

impl Computers<'_> {
    /// The answers noted since the last step, in order, each by its combat manager. Returns how
    /// many ran.
    pub(super) fn take_attack_answers(&mut self, world: &mut World<'_>) -> u32 {
        let hits = &mut world.combat.hits;
        let (pending, count) = (hits.pending, usize::from(hits.pending_count));
        (hits.pending, hits.pending_count) = ([Response::default(); PENDING_MAX], 0);
        let mut answered = 0u32;
        for response in &pending[..count] {
            if world.player(response.player).is_none() || world.out(response.player) {
                continue;
            }
            let Some(computer) = super::demand::held(world, response.player) else {
                continue;
            };
            self.load_player(world, response.player);
            self.respond_to_attack(computer, world, *response, ANYBODY);
            super::demand::put_back(world, computer);
            answered += 1;
        }
        assert_eq!(world.combat.hits.pending_count, 0, "emptied");
        assert!(answered as usize <= count, "an answer each at most");
        answered
    }

    /// `RespondToAttack` (0047111d) for `response`, as the module's documentation reads it.
    fn respond_to_attack(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        response: Response,
        who: Answerers,
    ) {
        let player = computer.player;
        let tile = response.tile;
        let area = world.record_at((i32::from(tile.0), i32::from(tile.1)));
        let record = world.continents().area(area).copied();
        let enemy = super::defense::random_hostile(world, player);
        let now = world.now_milliseconds();
        let mut taken = [(0u8, 0u16); KEPT_MAX];
        let mut count = 0usize;
        let mut make;
        if record.is_none_or(|a| a.kind == crate::continents::EDGE) {
            make = false;
            let (listed, listed_count) =
                nearest(world, (player, now), tile, &|_, sub, _| answering(sub));
            for (slot, type_, distance) in listed[..listed_count].iter().copied() {
                let (slot, type_) = (usize::from(slot), usize::from(type_));
                world.groups.head_mut((player, slot, type_)).expect("a sub-group listed").wait_ms =
                    0;
                let holding = self.retest_task(computer, world, (slot, type_), now);
                let units = world.groups.view((player, slot, type_)).count();
                if !holding || (units > 0 && distance <= NEAR_SQUARED) {
                    taken[count] =
                        (u8::try_from(slot).expect("small"), u16::try_from(type_).expect("small"));
                    count += 1;
                    break;
                }
            }
        } else {
            make = true;
            let near = near_water(world, area, tile);
            let keep = |world: &World<'_>, sub: &View<'_>, place: usize| {
                may_answer(world, sub, place, (near, who))
            };
            let (listed, listed_count) = nearest(world, (player, now), tile, &keep);
            for (slot, type_, _) in listed[..listed_count].iter().copied() {
                taken[count] = (slot, type_);
                count += 1;
                let state =
                    world.groups.view((player, usize::from(slot), usize::from(type_))).state;
                if !FIGHTING.contains(&state) {
                    break;
                }
            }
        }
        if count == 0 {
            make &= response.may_make;
        }
        // The chat byte is the "may make" byte from both callers (0 from a hit, 1 from a
        // flare); a person asking hears which sub-group went, by the first one's kind, or that
        // none did (`FUN_00484eb3` on `player + 0xb9c`, for 15 s; `computer::chat`).
        if response.may_make && world.is_human(response.asking) {
            let first = taken[..count].first();
            let message =
                first.map_or(super::chat::NONE_SENT, |(_, place)| reply(usize::from(*place)));
            world.say_to(player, response.asking, message, super::chat::ANSWER_MS);
        }
        for (slot, type_) in taken[..count].iter().rev() {
            let (slot, type_) = (usize::from(*slot), usize::from(*type_));
            let mut sub = world.groups.sub((player, slot, type_));
            let task = (groups::KIND_RESPOND, MODE_RESPOND);
            groups::take_given_task(world, &mut sub, type_at(type_), task, (tile, None, enemy));
            world.groups.put((player, slot, type_), &sub);
        }
        if make {
            let _ = self.answering_group(computer, world, enemy, tile);
        }
        assert!(count <= taken.len(), "a sub-group each at most");
        assert!(computer.player == player, "the same player");
    }

    /// `CreateAttackGroup_00450f36(task, 0)` with the answer's task, kind 10, mode 2, active, at
    /// `tile`, naming `enemy` (`computer::attack_group`): the selection sized as an attack, the
    /// sub-groups' requests, and each sub-group, the air's too, taking the task as it is made.
    /// With nobody hostile the original's task names no player; the port's names the world's
    /// slot **[port]**.
    fn answering_group(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        enemy: u8,
        tile: (u16, u16),
    ) -> bool {
        let task = super::attack_group::Task::active(
            enemy,
            (groups::KIND_RESPOND, MODE_RESPOND),
            tile,
            None,
        );
        let made = self.create_attack_group(computer, world, task, 0);
        assert!(made.is_none_or(|slot| slot < GROUPS_MAX), "a slot");
        assert!(enemy != computer.player, "not against itself");
        made.is_some()
    }
}

/// `FUN_0046ff24`: the combat manager covers a landing at `tile`: `RespondToAttack` with no
/// group allowed and nothing said, for the sub-groups that can reach it. A transport by sea asks
/// the ships and the aircraft at once; one by air asks the aircraft, then the ships, each its own
/// answer with its own draws. Land never answers itself, but the
/// group the answer makes may take units at hand, so the caller stores both sides of the
/// crossing first, as their entries left them (`crate::computer::landing`). Nothing off the map.
pub(super) fn cover_landing(
    world: &mut World<'_>,
    manager: &mut groups::Manager<'_>,
    (tile, by_air): ((u16, u16), bool),
) {
    if tile == (0, 0) || world.map().tile(tile.0.into(), tile.1.into()).is_none() {
        return;
    }
    let player = manager.computer.player;
    let response = Response { player, asking: player, tile, may_make: false };
    let sea = Answerers { land: false, air: false, sea: true };
    let calls = if by_air {
        [Some(Answerers { land: false, air: true, sea: false }), Some(sea)]
    } else {
        [Some(Answerers { air: true, ..sea }), None]
    };
    for who in calls.into_iter().flatten() {
        manager.computers.respond_to_attack(manager.computer, world, response, who);
    }
    assert!(!response.may_make, "only sub-groups already about");
    assert_eq!(manager.computer.player, player, "the same player");
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "small seeded test values"
)]
mod tests {
    extern crate std;
    use super::{
        CELLS_HEAD, CELLS_MAX, Cell, Hits, PENDING_HEAD, RESPOND_ABOVE, Response, cell_of,
    };
    use crate::computer::groups::{self, Mission};
    use crate::computer::intelligence::LAND;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    /// Every place a sub-group can have in its group has a reply (0047111d): helicopters, which
    /// run land's machine, answer by air, submarines by sea, transports and storms by land, and
    /// a sub-group that split off as its type does. Mixed game 3344's computer player sent a
    /// helicopter, whose place is past the three types.
    #[test]
    fn every_sub_group_that_answers_has_a_reply() {
        use crate::computer::chat::{SENT_BY_AIR, SENT_BY_LAND, SENT_BY_SEA};
        let own = groups::OWN.map(super::reply);
        assert_eq!(own, [SENT_BY_LAND, SENT_BY_SEA, SENT_BY_AIR, SENT_BY_AIR, SENT_BY_SEA]);
        for place in groups::SPLIT..groups::SUBS {
            let expected = match place {
                _ if groups::is_ferry(place) || groups::is_storm(place) => SENT_BY_LAND,
                _ if groups::is_submarine(place) => SENT_BY_SEA,
                _ if groups::is_helicopter(place) => SENT_BY_AIR,
                _ => super::reply(super::type_at(place)),
            };
            assert_eq!(super::reply(place), expected, "place {place}");
        }
    }

    /// A swept citizen counts five at its order's point, a tile's centre as much as an exact one,
    /// and still the order's while an auto waypoint leads to it; one with a gather at the
    /// resource's tile until it has a point to stand at (0060f6a4). One with no order, or whose
    /// gather was made with nothing there, counts one at its own tile (0046fd28).
    #[test]
    fn a_swept_citizen_counts_at_its_order() {
        use super::{KILLED_WEIGHT, SWEPT_WEIGHT, swept_cell};
        use crate::behavior::{Facing, Goal, Mode, Point, Target};
        let mut fixture = Fixture::sized(32);
        fixture.classes[2].unit_class = 6;
        let mut world = fixture.world(7);
        let id = world.spawn(1, 2, 20.5, 20.5, None).unwrap();
        let mut unit = *world.unit(id).unwrap();
        assert_eq!(swept_cell(&world, &unit), ((2, 2), KILLED_WEIGHT), "no order");
        let goal = |target| Goal { target, player: false, attempts: 0 };
        let place = |x, y| Target::Location { x, y, point: Point::Centre, facing: Facing::NONE };
        unit.goal = goal(place(20, 30));
        assert_eq!(swept_cell(&world, &unit), ((2, 3), SWEPT_WEIGHT), "a tile's centre");
        unit.chain = crate::routes::Chain::read(1, Some((1, 0, 0)));
        unit.chain.put(0, (10, 10), Point::Centre, false);
        unit.chain.order = unit.goal;
        unit.goal = goal(unit.chain.target(0));
        assert!(unit.chain.head(&unit.goal).is_some(), "walking to a waypoint");
        assert_eq!(swept_cell(&world, &unit), ((2, 3), SWEPT_WEIGHT), "not the waypoint's");
        unit.chain = crate::routes::Chain::default();
        let gather =
            |resource| goal(Target::Gather { resource, storage: None, mode: Mode::Resource });
        (unit.goal, unit.approach) = (gather(None), None);
        assert_eq!(swept_cell(&world, &unit), ((2, 2), KILLED_WEIGHT), "nothing there");
        let resource = world.spawn(1, 1, 40.5, 22.5, None).unwrap();
        unit.goal = gather(Some(resource));
        assert_eq!(swept_cell(&world, &unit), ((4, 2), SWEPT_WEIGHT), "the resource's tile");
        unit.approach = Some((28.25, 9.75));
        assert_eq!(swept_cell(&world, &unit), ((3, 1), SWEPT_WEIGHT), "where it stands to work");
    }

    /// Player 1, a computer player at war with player 2, loses 21 citizens in one cell: the
    /// first 20 deaths only count, the 21st notes an answer at the last one's tile and forgets
    /// the cell. Answered, the defence's land sub-group (the nearest, not fighting) is handed
    /// the task, kind 10 in mode 2 at the tile, and a group is made of the idle soldiers, its
    /// land sub-group taking the same task. A flare from player 1's ally is noted only for a
    /// computer player.
    #[test]
    fn citizens_lost_in_one_cell_are_answered() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        // A fighter the selector can pick (a unit kind, its tech available).
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
        fixture.classes[2].unit_class = 6;
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let soldiers: [u32; 3] =
            core::array::from_fn(|at| world.spawn(1, 1, 20.5 + at as f32, 20.5, None).unwrap());
        for x in [24.5, 25.5] {
            world.spawn(1, 1, x, 22.5, None).unwrap();
        }
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[13] = Attribute { first: 80, second: 80, third: 0.0 };
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        // The land favorite the selector fills the group with (class 1, which the candidate
        // lists leave out as the priest's id).
        world.computer_state.players[1].as_mut().expect("a computer player").favorite = Some(1);
        let defence = (Mission::Defend, 2, (20, 20), None);
        assert_eq!(computers.form_group(&mut world, 1, defence, &soldiers), Some(0));
        for at in 0..=RESPOND_ABOVE {
            let (x, y) = (28.5 + f32::from(at % 7), 28.5 + f32::from(at / 7));
            let id = world.spawn(1, 2, x, y, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            let pending = world.combat.hits.pending_count;
            assert_eq!(pending, u8::from(at == RESPOND_ABOVE), "an answer only past 20");
        }
        assert!(world.combat.hits.cells(1).is_empty(), "the cell forgotten");
        assert_eq!(world.combat.hits.pending[0].tile, (34, 30), "at the last one's tile");
        assert_eq!(computers.take_attack_answers(&mut world), 1, "answered");
        let land = world.groups.sub((1, 0, LAND));
        assert_eq!((land.kind, land.mode, land.location), (groups::KIND_RESPOND, 2, (34, 30)));
        assert!(land.active, "the task taken");
        let made = world.groups.group(1, 1);
        assert_eq!(made.mission, Some(Mission::Attack), "a group made");
        assert_eq!(world.groups.sub((1, 1, LAND)).kind, groups::KIND_RESPOND, "with the task");
        let (_, said) = world.alerts().computer_lines_since(0);
        assert_eq!(said, 0, "a hit asks with the chat byte clear: nothing said");
        assert!(!world.post_flare_answer(2, 1, (5, 5)), "player 2 is not a computer player");
        assert!(world.post_flare_answer(1, 2, (5, 5)), "player 1 is");
        assert_eq!(computers.take_attack_answers(&mut world), 1, "the flare answered");
        let (mut lines, said) = world.alerts().computer_lines_since(0);
        let line = lines.next().copied().expect("one line");
        assert_eq!(said, 1, "the person who raised it hears the answer");
        assert_eq!((line.speaker, line.viewer, line.duration_ms), (1, 2, 15_000), "for 15 s");
        let sent = [crate::computer::chat::SENT_BY_LAND, crate::computer::chat::NONE_SENT];
        assert!(sent.contains(&line.message), "which went, or none");
    }

    /// An answer's new group buys its class's improvements, and their price joins the player's
    /// demand (`PayUpgrade` 0043f565) though its state is held apart while it answers: in a
    /// recorded computer game (night 30, 860.9 s of play) six levels' demand was once dropped as
    /// the state went back, and a citizen was sent to stone 950 s later, not to gold.
    #[test]
    fn an_answer_s_improvements_join_the_demand() {
        use crate::upgrades::{ATTACK, Upgrade};
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        // The improvement's price is in iron, which nothing else here costs.
        let costs = [0, 0, 0, 0, 0, 0, 100];
        fixture.techs.push(crate::techs::Tech { id: 9990, costs, object: 1, ..Default::default() });
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9990, 1);
        fixture.classes[1].upgrade = 0;
        let mut upgrade = Upgrade { maximum: 1, ..Upgrade::default() };
        let attack = usize::from(ATTACK);
        (upgrade.increase[attack], upgrade.cost[attack]) = (0.1, 0.5);
        fixture.upgrades = std::vec![upgrade];
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.set_stockpile(1, [0, 0, 0, 0, 0, 0, 1000]);
        world.options.unit_improvements = 1;
        for at in 0..3 {
            world.spawn(1, 1, 20.5 + at as f32, 20.5, None).unwrap();
        }
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[13] = Attribute { first: 80, second: 80, third: 0.0 };
        (attributes[46].first, attributes[47].first) = (1, 1);
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let computer = world.computer_state.players[1].as_mut().expect("a computer player");
        computer.favorite = Some(1);
        computer.activities = 1 << 8;
        let before = computer.demand[4];
        assert!(world.post_flare_answer(1, 2, (24, 24)), "asked for help");
        assert_eq!(computers.take_attack_answers(&mut world), 1, "answered");
        assert_eq!(world.kind(1, 1).bought[attack], 1, "the group's class improved");
        assert_eq!(world.player(1).unwrap().stockpile[6], 950, "for 50 iron");
        let after = world.computer_state.players[1].expect("a computer player").demand[4];
        assert_eq!(after - before, 50, "which joins the demand");
    }

    /// A landing's cover (`FUN_0046ff24`): with soldiers, aircraft and a helicopter sub-group at
    /// home, a landing by sea hands the nearest that flies the task, kind 10 at the landing, and
    /// the soldiers, nearer still, and the transport keep theirs; one by air asks twice, so it
    /// draws its hostile player again for the ships, of which there are none. No landing, none;
    /// and nobody goes from an area group.
    #[test]
    fn a_landing_is_covered_by_air() {
        use crate::computer::intelligence::AIR;
        let mut draws = [0u32; 2];
        for by_air in [false, true] {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(7);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let ids: [u32; 3] =
                core::array::from_fn(|at| world.spawn(1, 1, 20.5 + at as f32, 20.5, None).unwrap());
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            computers.start(&mut world);
            let mission = (Mission::Attack, 2, (20, 20), None);
            assert_eq!(computers.form_group(&mut world, 1, mission, &ids[..1]), Some(0));
            let of = |id: u32, carrier: u8| {
                let mut sub =
                    groups::SubGroup::crew(groups::Head { carrier, ..groups::Head::EMPTY }, 1);
                sub.members[0].id = id;
                sub
            };
            world.groups.put((1, 0, AIR), &of(ids[1], 0));
            world.groups.put((1, 0, groups::FERRIES), &of(ids[2], 3));
            // The group is against another than the one player hostile, whom the answer names.
            world.groups.group_mut(1, 0).enemy = 0;
            let before = world.groups.subs(1, 0);
            let mut computer = world.computer_state.players[1].expect("a computer player");
            let mut manager = groups::Manager { computers: &computers, computer: &mut computer };
            let start = world.random_state();
            super::cover_landing(&mut world, &mut manager, ((0, 0), by_air));
            assert_eq!(world.random_state(), start, "no landing, no draw");
            super::cover_landing(&mut world, &mut manager, ((24, 22), by_air));
            let after = world.groups.subs(1, 0);
            let air = &after[AIR];
            assert_eq!((air.kind, air.location), (groups::KIND_RESPOND, (24, 22)), "covers it");
            assert!(air.active, "the task taken");
            assert_eq!(air.enemy, Some(2), "against the player drawn, not the group's");
            assert_eq!(world.groups.group(1, 0).enemy, 0, "which stays");
            assert_eq!(after[LAND], before[LAND], "land stays");
            assert_eq!(after[groups::FERRIES], before[groups::FERRIES], "so do the ships");
            draws[usize::from(by_air)] = world.random_state();
            // An area group never answers (`FUN_0047384b` skips `+0x68` set).
            world.groups.group_mut(1, 0).area = 1;
            super::cover_landing(&mut world, &mut manager, ((26, 22), by_air));
            assert_eq!(world.groups.view((1, 0, AIR)).location, (24, 22), "it stays");
        }
        assert_ne!(draws[0], draws[1], "an answer more by air");
    }

    /// A flare is answered as its command runs, inside the world's step (slot 38, 0043d724 →
    /// `RespondToAttack`), not at the computer players' step after the units: the world calls
    /// its hook once while answering, before the units' pass, and the hook's own call later in
    /// the tick finds nothing waiting. Answering runs no think, so the scheduler is untouched.
    #[test]
    fn a_flare_is_answered_as_its_command_runs() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        (fixture.classes[1].unit_class, fixture.classes[1].maximum_velocity) = (5, 1.0);
        let mut world = fixture.world(7);
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        let soldiers: [u32; 3] =
            core::array::from_fn(|at| world.spawn(1, 1, 20.5 + at as f32, 20.5, None).unwrap());
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let defence = (Mission::Defend, 0, (20, 20), None);
        assert_eq!(computers.form_group(&mut world, 1, defence, &soldiers), Some(0));
        let next_ms = world.computer_state.next_ms;
        let action = crate::command::Action::Flare { tile: (24, 24) };
        let command = crate::command::Command { tick: 0, player: 2, sequence: 0, action };
        world.submit(command).unwrap();
        let mut calls = std::vec::Vec::new();
        world.step_with(&mut |w| {
            let answering = w.asked() == crate::participants::Asked::Answers;
            calls.push((answering, w.combat.hits.waiting()));
            if answering {
                assert_eq!(w.computer_state.next_ms, next_ms, "no think while answering");
            }
            computers.step(w);
        });
        assert_eq!(calls, [(true, true), (false, false)], "answered inside, then the step");
        assert!(!world.combat.hits.any(), "nothing left waiting");
        let (_, said) = world.alerts().computer_lines_since(0);
        assert_eq!(said, 1, "the sender hears the answer in the same tick");
    }

    /// The sweep's answer runs inside the hand-over (0043f4ed, 0046fd28), not after it: of two
    /// stuck citizens ordered into a cell that already counts 16, the first handed adds five there
    /// and passes 20, and when the sweep is over its answer has run (the generator moved: the
    /// answer draws its hostile player) with none left waiting for the computer players' step.
    /// The second then opens the cell anew with five of its own.
    #[test]
    fn a_swept_citizen_is_answered_inside_the_sweep() {
        use crate::behavior::{Facing, Goal, Point, Target};
        const NOWHERE: Facing = Facing::NONE;
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[2].unit_class = 6;
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let stuck: [u32; 2] =
            core::array::from_fn(|at| world.spawn(1, 2, 28.5 + at as f32, 28.5, None).unwrap());
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        for id in stuck {
            let index = world.index_of(id).unwrap();
            let target = Target::Location { x: 5, y: 14, point: Point::Centre, facing: NOWHERE };
            world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        }
        let cell = cell_of((5, 14));
        world.combat.hits.cells[1][0] = Cell { x: cell.0, y: cell.1, count: 16 };
        world.combat.hits.counts[1] = 1;
        let before = world.random_state();
        world.hand_for_test(&stuck);
        computers.take_swept_for_test(&mut world);
        assert!(!world.combat.hits.waiting(), "answered inside the sweep");
        assert_ne!(world.random_state(), before, "the answer drew its hostile player");
        let left = world.combat.hits.cells(1);
        assert_eq!(left.len(), 1, "opened anew by the second");
        assert_eq!((left[0].x, left[0].y, left[0].count), (cell.0, cell.1, 5), "at its order");
        assert!(computers.swept_for_test(&world, 1).eq(stuck), "both listed, in order");
    }

    /// A stuck citizen the think killed is handed over once more while its body lies there
    /// (004a3e19). `EEComplexUnit::Kill` (005ed43f) had cleared its goals and `+0x1ec`, so
    /// `RecordAttackOnUnit` (0046fd28) counts it one at its own cell, not five at the place it
    /// was sent to, though the port leaves the dying unit its goal. A game with NeoEE parted
    /// here: four such citizens at five each passed 20, and an attack was answered.
    #[test]
    fn a_dead_citizen_counts_at_its_own_cell_though_its_goal_is_left() {
        use crate::behavior::{Facing, Goal, Point, Target};
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[2].unit_class = 6;
        let mut world = fixture.world(7);
        let id = world.spawn(1, 2, 28.5, 28.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let target = Target::Location { x: 5, y: 14, point: Point::Centre, facing: Facing::NONE };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        let living = super::swept_hit(&world, id).expect("a citizen counts");
        assert_eq!(living, (1, (28, 28), cell_of((5, 14)), 5), "alive, five at its order's");
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        let dead = *world.unit(id).expect("its body lies there");
        assert!(!dead.alive && dead.goal.is_some(), "dead, its goal left to it");
        let hit = super::swept_hit(&world, id).expect("a dead one counts too");
        assert_eq!(hit, (1, (28, 28), cell_of((28, 28)), 1), "one, where it lies");
    }

    /// A computer player's fighter leaves its sub-group as it dies (`CombatHookOnUnitAttacked_
    /// 00471f8e` → `RemoveUnit` 00451684), not at the sub-group's next update: of a defence of
    /// three, the middle one's death leaves the other two in order, and once all three are dead
    /// the land sub-group is freed. A citizen (unit class 6) is no fighting class.
    #[test]
    fn fighters_leave_their_groups_as_they_die() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        (fixture.classes[1].unit_class, fixture.classes[1].maximum_velocity) = (5, 1.0);
        fixture.classes[2].unit_class = 6;
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        let soldiers: [u32; 3] =
            core::array::from_fn(|at| world.spawn(1, 1, 20.5 + at as f32, 20.5, None).unwrap());
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let defence = (Mission::Defend, 2, (20, 20), None);
        assert_eq!(computers.form_group(&mut world, 1, defence, &soldiers), Some(0));
        assert!(super::combat_class(world.class(1).unwrap(), 1), "a moving land unit fights");
        assert!(!super::combat_class(world.class(2).unwrap(), 2), "a citizen does not");
        for (at, id) in [soldiers[1], soldiers[0], soldiers[2]].into_iter().enumerate() {
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            let land = world.groups.sub((1, 0, LAND));
            if at == 0 {
                let ids: std::vec::Vec<u32> = land.members[..2].iter().map(|m| m.id).collect();
                assert_eq!(ids, [soldiers[0], soldiers[2]], "the others kept in order");
            }
            assert_eq!(land.members.len(), 2 - at, "gone at its death");
        }
        let land = world.groups.sub((1, 0, LAND));
        assert!(land.count() == 0 && land.view().occupied(), "it stands until the next update");
        let remove = [(1, groups::Posted::Remove)];
        assert!(world.groups.posted(1, 0).eq(remove), "its removal posted once");
    }

    /// The buckets `next`'s words make, checked alike when they are not kept.
    fn read_hits(next: &mut dyn FnMut() -> Option<u32>) -> Option<Hits> {
        let words: std::vec::Vec<u32> = core::iter::from_fn(next).collect();
        let (mut checked, mut left) = (words.iter().copied(), words.iter().copied());
        let mut hits = Hits::EMPTY;
        hits.counts[5] = 3;
        let read = Hits::read(&mut || left.next(), Some(&mut hits));
        assert_eq!(Hits::read(&mut || checked.next(), None), read, "checked alike");
        read.map(|()| hits)
    }

    /// The buckets' words round-trip, and words no buckets make are refused: a cell past the
    /// count, an answer past its count, a player off the slots.
    #[test]
    fn the_buckets_round_trip() {
        let mut hits = Hits::EMPTY;
        hits.cells[2][0] = Cell { x: 3, y: 4, count: 7 };
        hits.cells[2][1] = Cell { x: 5, y: 1, count: 20 };
        hits.counts[2] = 2;
        hits.pending[0] = Response { player: 2, asking: 3, tile: (40, 50), may_make: true };
        hits.pending_count = 1;
        let mut words = [0u32; super::HITS_WORDS];
        let mut at = 0usize;
        hits.visit(&mut |w| {
            words[at] = w;
            at += 1;
        });
        assert_eq!(at, super::HITS_WORDS);
        let mut read = words.iter().copied();
        assert_eq!(read_hits(&mut || read.next()), Some(hits));
        let mut bad = words;
        bad[1 + 2 * (1 + CELLS_HEAD) + 2] = 0x0001_0101;
        let mut read = bad.iter().copied();
        assert_eq!(read_hits(&mut || read.next()), None, "a cell past the count");
        let mut bad = words;
        let answers = crate::world::PLAYER_COUNT_MAX * (1 + CELLS_HEAD);
        bad[answers + 1 + 2 * (PENDING_HEAD - 1)] = 1;
        let mut read = bad.iter().copied();
        assert_eq!(read_hits(&mut || read.next()), None, "an answer past the count");
        assert!(hits.any() && !Hits::EMPTY.any());
        // The original's map of cells grows (0046fd28): those past the fixed words follow them.
        // Every cell of the largest map.
        assert_eq!(cell_of((511, 511)), (56, 56), "the last of 57 a side");
        for (at, cell) in (0u16..).zip(&mut hits.cells[3]) {
            let place = [at % 57, at / 57].map(|v| u8::try_from(v).unwrap());
            *cell = Cell { x: place[0], y: place[1], count: 1 + at % 20 };
        }
        hits.counts[3] = u16::try_from(CELLS_MAX).unwrap();
        let mut words = std::vec::Vec::new();
        hits.visit(&mut |w| words.push(w));
        assert_eq!(words.len(), super::HITS_WORDS + CELLS_MAX - CELLS_HEAD, "only what is held");
        let read = |words: &[u32]| {
            let mut words = words.iter().copied();
            read_hits(&mut || words.next())
        };
        assert_eq!(read(&words), Some(hits), "every cell back");
        assert_eq!(read(&words[..words.len() - 1]), None, "a word short");
    }

    /// A tile's cell is its coordinates divided by nine, truncated.
    #[test]
    fn cells_are_nine_tiles_a_side() {
        assert_eq!(cell_of((0, 0)), (0, 0));
        assert_eq!(cell_of((8, 9)), (0, 1));
        assert_eq!(cell_of((511, 17)), (56, 1));
    }

    /// Seeded hits (deaths of weight 1, sweeps of weight 5) over 80 cells, against a plain model
    /// of `RecordAttackOnUnit_0046fd28`: a new cell takes the weight and never answers, a known
    /// one adds and past 20 is forgotten with its answer noted at the tile (kept in order, more
    /// than the fixed words hold); the table holds [`CELLS_MAX`] cells, more than are hit.
    /// A player that is no computer player, or a muted manager, counts nothing, and the words
    /// of the buckets round-trip at the end.
    #[test]
    fn seeded_hits_match_a_model_of_the_buckets() {
        for seed in 0..8u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 600);
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(7);
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            computers.start(&mut world);
            let mut model: std::vec::Vec<((u8, u8), u16)> = std::vec::Vec::new();
            let mut answers: std::vec::Vec<(u16, u16)> = std::vec::Vec::new();
            for step in 0..400 {
                let cell = (rng.below(9) as u8, rng.below(9) as u8);
                let tile = (u16::from(cell.0) * 9 + 1, u16::from(cell.1) * 9 + 2);
                let weight = if rng.below(4) == 0 { 5 } else { 1 };
                assert!(!world.record_attack(2, tile, cell, weight), "no computer player");
                world.combat.hits.muted = rng.below(16) == 0;
                let posted = world.record_attack(1, tile, cell, weight);
                if world.combat.hits.muted {
                    assert!(!posted);
                    world.combat.hits.muted = false;
                    continue;
                }
                let mut expect_posted = false;
                match model.iter().position(|(c, _)| *c == cell) {
                    Some(at) => {
                        model[at].1 += weight;
                        if model[at].1 > RESPOND_ABOVE {
                            model.remove(at);
                            answers.push(tile);
                            expect_posted = true;
                        }
                    }
                    None => model.push((cell, weight)),
                }
                assert_eq!(posted, expect_posted, "seed {seed} step {step}");
                let kept: std::vec::Vec<_> =
                    world.combat.hits.cells(1).iter().map(|c| ((c.x, c.y), c.count)).collect();
                assert_eq!(kept, model, "seed {seed} step {step}");
            }
            assert!(world.combat.hits.cells(2).is_empty(), "nothing for the person");
            let hits = world.combat.hits;
            let posted: std::vec::Vec<_> =
                hits.pending[..usize::from(hits.pending_count)].iter().map(|r| r.tile).collect();
            assert_eq!(posted, answers, "seed {seed}: the answers in order");
            let mut words = std::vec::Vec::new();
            hits.visit(&mut |w| words.push(w));
            let mut read = words.iter().copied();
            assert_eq!(read_hits(&mut || read.next()), Some(hits), "seed {seed}: the words");
        }
    }

    /// A flare asks each of nine allies of a ten-player game, more than the fixed words hold:
    /// every answer is noted, survives its words, and is told from words cut short.
    #[test]
    fn a_flare_asks_every_ally() {
        let mut hits = Hits::EMPTY;
        for player in 1..10u8 {
            hits.post(Response { player, asking: 10, tile: (40, 50), may_make: true });
        }
        assert_eq!(hits.pending_count, 9, "nine allies");
        let mut words = std::vec::Vec::new();
        hits.visit(&mut |word| words.push(word));
        assert_eq!(words.len(), super::HITS_WORDS + 2 * (9 - PENDING_HEAD));
        let mut read = words.iter().copied();
        assert_eq!(read_hits(&mut || read.next()), Some(hits), "every one back");
        let mut short = words[..words.len() - 1].iter().copied();
        assert_eq!(read_hits(&mut || short.next()), None, "cut short");
    }

    /// One answer more than the list holds stops the game.
    #[test]
    #[should_panic(expected = "the attacks to answer are full: 128, 128 fit")]
    fn an_answer_past_the_room_stops_the_game() {
        let mut hits = Hits::EMPTY;
        for _ in 0..=super::PENDING_MAX {
            hits.post(Response { player: 1, asking: 2, tile: (4, 5), may_make: true });
        }
    }
}

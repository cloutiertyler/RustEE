//! The original's game messages as the port's actions (`notes/network_messages.md` 3).
//!
//! The original orders the sender's current selection: selecting units is itself a lockstep
//! message, and an order such as attack applies to every selected unit. The port's actions
//! name one unit each, so [`Selections`] keeps each slot's selection and turns an order into one
//! action per selected unit. Messages that name their own unit (a rally point, research, a
//! calamity) become one action. Messages the port has no action for yet give none.
//!
//! An attack, gather, repair, move or return to base with its shift flag set (`shift_at`)
//! becomes `Action::Queue` for each selected unit: the order appended behind the unit's goal
//! (for return to base, the airplane's flight time kept). A rally with its append byte (21)
//! becomes `Queued::Rally` on the building. Smart farmers (0x8f) carries a flag its `Execute`
//! never reads; its members' actions mark the first, which lists the free farms.
//!
//! Select unit (0x48) keeps the unit only when the player may select it ([`single_selectable`],
//! `EEPlayer::SelectUnit` 0055b2e2), and each slot keeps its twenty saved groups (0x82 add, 0x83
//! create, 0x84 select, 0x93 clear; [`Selections::saved`]). A [`Judge`] answers for the world.
//!
//! The packed selections (0x4e select, 0x4f add) are read by `original_selection`, and their
//! `Execute` keeps only the selectable units ([`Selections::apply_with`], [`packed_selectable`]):
//! a unit the world finds, finished, and not a path point (object 0xdf). The third
//! (0x50, `EEMAddAndRemoveUnitsFromSelectedGroup`, vtable 00824ce8, a Control box) toggles: its
//! `Execute` (004b2ee6, read from the disassembly) runs `SelectUnitsByIds_00554640` on the ids,
//! which takes each found unit out when it is selected or cannot be (unfinished, the path
//! point), and puts it in otherwise.
//!
//! A building placed (0x56) and the train-or-research message (0x52) are one action each,
//! which the world runs on the selection it keeps (`game::build_order`,
//! `game::produce_order`). Select patrol group (0x74) is a selection too, of every point of a
//! patrol point's group (`game::path_points`), which an add patrol point (0x72) after it puts
//! its point behind. Not mapped yet: the orders the port lacks. A wall
//! (0x59) is one `Action::BuildWall` per selected unit, the first and last marked.
//! A move (0x4d) is the original's move on the selection (`game::group_move`): one
//! `Action::GroupMove` per selected unit, carrying the point, the yaw, the slot's formation
//! (0x78) and the flags, the first and last marked.

use game::command::{Action, Queued};

mod decode;
mod swaps;

pub(crate) use decode::CLICKS;
pub use decode::chat;
use decode::*;

/// The slots a selection is kept for: the world and sixteen players.
pub const SLOTS: u32 = 17;
/// The most units one slot may have selected.
pub const SELECTED_MAX: u32 = 20 * super::original_selection::PACKED_IDS_MAX;
const _: () = assert!(SELECTED_MAX as usize == game::group_move::MEMBERS_MAX, "the world's");
/// The most actions one message gives: a selection replaced by another, every old unit's
/// removal and every new unit's add (select group, 0x84, sends its formation change, which
/// empties the world's selection, in place of the removals); an order, a sort and an action
/// per selected unit.
pub const ACTIONS_MAX: u32 = 2 * SELECTED_MAX;

/// An empty buffer of them, for [`Selections::apply`].
#[allow(clippy::large_stack_arrays, reason = "one message's buffer, no allocation")]
pub static NO_ACTIONS: [Action; ACTIONS_MAX as usize] = [Action::Resign; ACTIONS_MAX as usize];

const _: () = assert!(ACTIONS_MAX > SELECTED_MAX + 2, "an order's sort and its members fit");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Shorter than its type's layout.
    Truncated,
    /// A slot past the sixteen players.
    Slot,
    /// A point or tile that is not a map coordinate, or a move's yaw that is not finite.
    Point,
    /// A packed selection (0x4e, 0x4f) whose groups do not end on its byte count.
    Packed,
    /// A saved group past the twenty.
    Group,
}

/// The saved groups each player keeps (`player+0x964 + 4·n`, `n` below 0x14: the bound of
/// `FUN_005f93b0`'s search).
pub const SAVED_GROUPS: u32 = 20;
/// No saved group the selection came from.
const NO_SAVED: u8 = u8::MAX;

/// Each slot's selected units, in the order they were selected, and its saved groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selections {
    units: [[u32; SELECTED_MAX as usize]; SLOTS as usize],
    counts: [u16; SLOTS as usize],
    groups: [[[u32; SELECTED_MAX as usize]; SAVED_GROUPS as usize]; SLOTS as usize],
    group_counts: [[u16; SAVED_GROUPS as usize]; SLOTS as usize],
    /// Each slot's formation (`EEMChangeFormation`, 0x78; the selection's `+0x34`): a short
    /// line (0) until changed.
    formations: [u8; SLOTS as usize],
    /// Each slot's saved groups' formations (`crate::formation_objects` in the world: each
    /// group's own short line until it shares the selection's), and the saved group its
    /// selection came from last ([`NO_SAVED`] for none), so a move's formation is always its
    /// selection's object's.
    saved_formations: [[u8; SAVED_GROUPS as usize]; SLOTS as usize],
    last_saved: [u8; SLOTS as usize],
    /// The formation object's change the message being applied makes, sent after its
    /// selection's changes ([`Action::GroupFormation`]).
    formation_change: Option<Action>,
    /// Whether the message being applied emptied the selection (`EESelectedGroup::Clear`
    /// 005f94e4) before its adds: its changes then go as the old units' removals and every
    /// unit's add, so the world's vector takes the new order.
    cleared: bool,
    /// Whether the saved groups of the file the world was loaded from were taken up
    /// (`swaps::take_loaded`).
    loaded_taken: bool,
    /// How many of the world's logged unit swaps the selections have followed (`swaps`).
    swaps_seen: u32,
    /// The unit each slot views ([`game::viewed`]), [`game::viewed::NONE`] for none.
    viewed: [u32; SLOTS as usize],
    /// Whether the message being applied made the slot view nothing, or a unit: sent around the
    /// selection's changes.
    view_dropped: bool,
    view_taken: Option<u32>,
    /// Each slot's selection stamp: byte 4 of its last selection message
    /// (`ExecuteSelectionMessage_004b18c5` keeps it at `comm+0xe2 + slot`), 0 at first.
    stamps: [u8; SLOTS as usize],
    /// Whether this peer hosts: the host tests 0x7c's stamp too (`ExecuteSelectionMessage_004b1a29`'s
    /// branch for the server, its table at `comm+0x338`).
    pub hosting: bool,
}

impl Default for Selections {
    #[allow(
        clippy::large_stack_arrays,
        reason = "built once per decoded game; the callers box it (about 1.8 MiB)"
    )]
    fn default() -> Self {
        let selections = Selections {
            units: [[0; SELECTED_MAX as usize]; SLOTS as usize],
            counts: [0; SLOTS as usize],
            groups: [[[0; SELECTED_MAX as usize]; SAVED_GROUPS as usize]; SLOTS as usize],
            group_counts: [[0; SAVED_GROUPS as usize]; SLOTS as usize],
            formations: [0; SLOTS as usize],
            saved_formations: [[0; SAVED_GROUPS as usize]; SLOTS as usize],
            last_saved: [NO_SAVED; SLOTS as usize],
            formation_change: None,
            cleared: false,
            loaded_taken: false,
            swaps_seen: 0,
            viewed: [game::viewed::NONE; SLOTS as usize],
            view_dropped: false,
            view_taken: None,
            stamps: [0; SLOTS as usize],
            hosting: false,
        };
        assert!(selections.counts.iter().all(|c| *c == 0), "nothing selected at first");
        assert!(selections.group_counts.iter().flatten().all(|c| *c == 0), "no groups at first");
        assert_eq!(selections.units.len(), SLOTS as usize, "a selection per slot");
        selections
    }
}

/// What a selection message's `Execute` asks of the world before it keeps a unit.
pub trait Judge {
    /// A packed selection (0x4e, 0x4f) keeps unit `id` ([`packed_selectable`]).
    fn packed(&self, id: u32) -> bool;
    /// Select unit (0x48) from slot `slot` puts unit `id` in the selection
    /// ([`single_selectable`]).
    fn single(&self, slot: u8, id: u32) -> bool;
    /// A saved group's copy keeps unit `id`: in the world (`+0x2b`) and on a tile, not held
    /// (`FUN_005f652a`).
    fn placed(&self, id: u32) -> bool;
    /// Whether the world finds unit `id` (`FindUnitById_0055fafb`). The default finds it.
    fn found(&self, id: u32) -> bool {
        let _ = id;
        true
    }
    /// Whether adding unit `id` from slot `slot` keeps the selection (`FUN_0055480e` with its
    /// flag): no such unit (the `Execute` returns first), or the unit is the slot's player's
    /// and the selection's leader `leader` (`GetGroupLeader_004039d7`) has the same owner.
    /// The default keeps it, as a stream decoded without its world does.
    fn keeps_selection(&self, slot: u8, id: u32, leader: Option<u32>) -> bool {
        let _ = (slot, id, leader);
        true
    }
    /// Calls `visit` with each point of the patrol group that holds patrol point `id`, in the
    /// group's order, and whether it is the slot's own ([`patrol_group_points`]). The default
    /// knows no points.
    fn patrol_group(&self, slot: u8, id: u32, visit: &mut dyn FnMut(u32, bool)) {
        let _ = (slot, id, visit);
    }
    /// Whether select unit from slot `slot`, whose selection is empty, makes unit `id` the one
    /// it views ([`game::world::World::viewable`]). The default views nothing.
    fn views(&self, slot: u8, id: u32) -> bool {
        let _ = (slot, id);
        false
    }
    /// Puts slot `slot`'s selection `units` in the order a saved group made of it keeps
    /// ([`game::world::World::saved_group_order`]). The default leaves it.
    fn sort_saved(&self, slot: u8, units: &mut [u32]) {
        let _ = (slot, units);
    }
    /// Whether unit `id` is a simple unit, whose removal (0x4a) drops the viewed unit
    /// (`RemoveUnitFromSelection_00559e80`). The default has none.
    fn simple(&self, id: u32) -> bool {
        let _ = id;
        false
    }
}

/// The judge of a stream decoded without its world: every unit is kept.
#[derive(Clone, Copy, Debug, Default)]
pub struct Everything;

impl Judge for Everything {
    fn packed(&self, _: u32) -> bool {
        true
    }
    fn single(&self, _: u8, _: u32) -> bool {
        true
    }
    fn placed(&self, _: u32) -> bool {
        true
    }
}

/// The judge of the world the messages apply to; `players` names each slot's world player
/// (`EEWorld::FindPlayerByNumber_0052e6ef`), [`NO_PLAYER`] for a slot nobody holds.
#[derive(Clone, Copy, Debug)]
pub struct InWorld<'w, 'a> {
    pub world: &'w game::world::World<'a>,
    pub players: [u8; SLOTS as usize],
}

impl<'w, 'a> InWorld<'w, 'a> {
    /// The judge for selections kept by world player, each slot its own player's.
    pub fn by_player(world: &'w game::world::World<'a>) -> InWorld<'w, 'a> {
        let mut players = [NO_PLAYER; SLOTS as usize];
        for (slot, player) in (0u8..).zip(&mut players) {
            *player = slot;
        }
        assert_eq!(players[0], 0, "the world's");
        assert_eq!(u32::from(players[players.len() - 1]), SLOTS - 1, "the last player's");
        InWorld { world, players }
    }
}

/// A slot with no world player.
pub const NO_PLAYER: u8 = 0xff;

impl Judge for InWorld<'_, '_> {
    fn packed(&self, id: u32) -> bool {
        packed_selectable(self.world, id)
    }
    fn single(&self, slot: u8, id: u32) -> bool {
        let player = self.players.get(usize::from(slot)).copied().unwrap_or(NO_PLAYER);
        player != NO_PLAYER && single_selectable(self.world, player, id)
    }
    fn placed(&self, id: u32) -> bool {
        self.world.unit(id).is_some_and(|u| u.alive && !u.held)
    }
    fn found(&self, id: u32) -> bool {
        // Not a deleted unit, which the world's table still holds: it left its player's list.
        self.world.look_up(id).is_some() || self.world.path_point(id).is_some()
    }
    fn keeps_selection(&self, slot: u8, id: u32, leader: Option<u32>) -> bool {
        let player = self.players.get(usize::from(slot)).copied().unwrap_or(NO_PLAYER);
        let Some(unit) = self.world.unit(id) else { return true };
        let leader = leader.and_then(|l| self.world.unit(l));
        unit.owner == player && leader.is_some_and(|l| l.owner == unit.owner)
    }
    fn patrol_group(&self, slot: u8, id: u32, visit: &mut dyn FnMut(u32, bool)) {
        let player = self.players.get(usize::from(slot)).copied().unwrap_or(NO_PLAYER);
        patrol_group_points(self.world, player, id, visit);
    }
    fn views(&self, slot: u8, id: u32) -> bool {
        let player = self.players.get(usize::from(slot)).copied().unwrap_or(NO_PLAYER);
        player != NO_PLAYER && self.world.viewable(player, id)
    }
    fn sort_saved(&self, slot: u8, units: &mut [u32]) {
        let player = self.players.get(usize::from(slot)).copied().unwrap_or(NO_PLAYER);
        if player != NO_PLAYER {
            self.world.saved_group_order(player, units);
        }
    }
    fn simple(&self, id: u32) -> bool {
        self.world.is_simple_unit(id)
    }
}

/// Calls `visit` with each point of the patrol group that holds point `id` of `world`, in order,
/// and whether it is `player`'s; returns how many, 0 when `id` is no patrol point
/// (`EEMSelectPatrolGroup::Execute` 004bcb72's cast).
pub fn patrol_group_points(
    world: &game::world::World<'_>,
    player: u8,
    id: u32,
    visit: &mut dyn FnMut(u32, bool),
) -> usize {
    let mut asked = false;
    let count = world.path_point_group(id, &mut |point| {
        asked |= point == id;
        visit(point, world.path_point(point).is_some_and(|p| p.owner == player));
    });
    assert!(count <= game::patrol::POINTS_MAX, "a bounded group");
    assert_eq!(asked, count > 0, "the group of the point asked for");
    count
}

/// A little-endian `u32` at `at`.
fn word(message: &[u8], at: usize) -> Result<u32, Error> {
    assert!(at >= 5, "fields follow the header");
    let field = message.get(at..at + 4).ok_or(Error::Truncated)?;
    assert_eq!(field.len(), 4, "a whole word");
    assert!(at + 4 <= message.len(), "within the message");
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

/// A byte at `at`.
fn byte(message: &[u8], at: usize) -> Result<u8, Error> {
    let value = *message.get(at).ok_or(Error::Truncated)?;
    assert!(at < message.len(), "within the message");
    assert!(message.len() >= super::original_game::HEADER_BYTES as usize || at < 5, "a header");
    Ok(value)
}

/// A tile from a map coordinate: the original sends the point (a tile plus a half) as `f32`.
fn tile_of(value: f32) -> Result<u16, Error> {
    if !value.is_finite() || !(0.0..65_536.0).contains(&value) {
        return Err(Error::Point);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked range")]
    let tile = value as u16;
    assert!(value >= 0.0, "a coordinate on the map");
    assert!(f32::from(tile) <= value, "truncated toward zero");
    assert!(value - f32::from(tile) < 1.0, "the tile the point is in");
    Ok(tile)
}

/// A whole tile coordinate sent as a `u32` at `at` (calamities, unloads).
fn half(message: &[u8], at: usize) -> Result<u16, Error> {
    let value = word(message, at)?;
    let tile = u16::try_from(value).map_err(|_| Error::Point)?;
    assert_eq!(u32::from(tile), value, "the coordinate as sent");
    assert!(at >= 9, "a coordinate follows a field");
    assert!(at + 4 <= message.len(), "within the message");
    Ok(tile)
}

/// The point (two `f32`) at `at` as a tile.
fn point(message: &[u8], at: usize) -> Result<(u16, u16), Error> {
    assert!(at >= 5, "points follow the header");
    let x = f32::from_bits(word(message, at)?);
    let y = f32::from_bits(word(message, at + 4)?);
    let tile = (tile_of(x)?, tile_of(y)?);
    assert!(f32::from(tile.0) <= x, "x within its tile");
    assert!(f32::from(tile.1) <= y, "y within its tile");
    Ok(tile)
}

impl Selections {
    /// The units slot `slot` has selected.
    pub fn selected(&self, slot: u8) -> &[u32] {
        let index = usize::from(slot).min(SLOTS as usize - 1);
        let count = usize::from(self.counts[index]);
        assert!(count <= SELECTED_MAX as usize, "a bounded selection");
        assert!(index < SLOTS as usize, "a slot, slots past the players read as the last");
        assert!(self.units[index].len() >= count, "the count within the slot's array");
        &self.units[index][..count]
    }

    fn selected_count(&self, index: usize) -> usize {
        let count = usize::from(self.counts[index]);
        assert!(count <= SELECTED_MAX as usize, "a bounded selection");
        assert!(index < SLOTS as usize, "a slot");
        count
    }

    /// Adds `unit` to a slot's selection unless it is there. The original's vector has no
    /// bound (`EEGroup::AddUnit` 005f62fd appends without a test); past the port's the game stops:
    /// with the unit left out, its orders would move one unit fewer here than in the original.
    fn add(&mut self, index: usize, unit: u32) {
        let count = self.selected_count(index);
        if self.units[index][..count].contains(&unit) {
            return;
        }
        game::room::place("units a player selected", count, SELECTED_MAX as usize);
        self.units[index][count] = unit;
        self.counts[index] += 1;
        self.last_saved[index] = NO_SAVED; // `game::formation_objects`: 005f9383.
        assert_eq!(self.selected_count(index), count + 1, "one more selected");
        assert_eq!(self.units[index][count], unit, "at the end");
    }

    /// Empties a slot's selection (`EESelectedGroup::Clear` 005f94e4).
    fn clear(&mut self, index: usize) {
        self.counts[index] = 0;
        self.cleared = true;
        assert_eq!(self.selected_count(index), 0, "emptied");
    }

    /// The changes from `before` (a slot's selection before a message) to the slot's
    /// selection now, as the world's actions into `out` (`game::selection_order`): after a
    /// clear, every old unit's removal and every unit's add, in order; else the units taken
    /// out, then the units added, which the selection appended in order. Returns how many.
    fn changes(&self, index: usize, before: &[u32], out: &mut [Action]) -> u32 {
        let now = self.selected(u8::try_from(index).expect("a slot"));
        let mut count = 0;
        let cleared = self.cleared;
        for unit in before.iter().filter(|u| cleared || !now.contains(u)) {
            out[count] = Action::Unselect { unit: *unit };
            count += 1;
        }
        for unit in now.iter().filter(|u| cleared || !before.contains(u)) {
            out[count] = Action::Select { unit: *unit };
            count += 1;
        }
        assert!(count <= before.len() + now.len(), "a change per unit at most");
        assert!(count <= out.len(), "room for every change");
        u32::try_from(count).expect("a bounded selection")
    }

    /// A selection message's actions into `out`: the view dropped, the changes of the selection
    /// since `before`, and the unit viewed. A slot that viewed a unit had nothing selected but by
    /// a saved group's recall, so there is room for the drop unless a full
    /// selection recalled over a view is replaced by a full one of others: then the view outlasts the message **[port]**. Returns
    /// how many.
    fn selection_changes(&mut self, index: usize, before: &[u32], out: &mut [Action]) -> u32 {
        let mut start = 0;
        if self.view_dropped && before.len() + self.selected_count(index) < out.len() {
            out[0] = Action::Unselect { unit: game::viewed::NONE };
            start = 1;
        }
        let mut count = self.changes(index, before, &mut out[start..]);
        count += u32::try_from(start).expect("one");
        if let Some(unit) = self.view_taken {
            out[crate::index(count)] = Action::Select { unit };
            count += 1;
        }
        count += self.still_from(index, count, out);
        self.cleared = false;
        assert!(count <= ACTIONS_MAX, "within the actions a message gives");
        assert!(self.view_taken.is_none() || self.selected_count(index) == 0, "a look alone");
        count
    }

    /// After the `count` actions in `out`, whose adds and removals make the world forget the saved
    /// group the selection came from: that it still comes from it, when it does (a select group,
    /// or a selection only emptied; `game::formation_objects`). Returns how many were added.
    fn still_from(&self, index: usize, count: u32, out: &mut [Action]) -> u32 {
        let (value, at) = (self.last_saved[index], crate::index(count));
        assert!(value == NO_SAVED || u32::from(value) < SAVED_GROUPS, "one of the twenty");
        if count == 0 || value == NO_SAVED {
            return 0;
        }
        assert!(at < out.len(), "a selection emptied or recalled leaves room");
        let message = game::formation_objects::STILL_FROM;
        out[at] = Action::GroupFormation { message, value };
        1
    }

    /// Control's box (`EEMAddAndRemoveUnitsFromSelectedGroup::Execute` 004b2ee6, once in the
    /// lockstep run as 0x49's, `notes/movement.md` 4.1.8): `SelectUnitsByIds_00554640` walks
    /// the ids in order; each the world finds leaves the selection when it is in it or may not
    /// join it ([`packed_selectable`]: unfinished, the path point), and joins it otherwise.
    /// The sound is the interface's.
    fn toggle(&mut self, index: usize, ids: &[u32], judge: &dyn Judge) {
        for &id in ids.iter().filter(|id| judge.found(**id)) {
            let held = self.units[index][..self.selected_count(index)].contains(&id);
            if !held && judge.packed(id) {
                self.add(index, id);
            } else {
                self.remove(index, id);
            }
        }
        assert!(self.selected_count(index) <= SELECTED_MAX as usize, "a bounded selection");
        assert!(index < SLOTS as usize, "a slot");
    }

    /// Select patrol group (`EEMSelectPatrolGroup::Execute` 004bcb72 → `EEPPatrolGroup::Select`
    /// 00552c5f): each point of the group of patrol point `id` in order, while
    /// `AddUnitToSelection` (00554e85 with the flag 1) answers true: an own point joins the
    /// selection, which is not emptied first; another player's is only viewed, and only while
    /// nothing is selected, else the walk stops.
    fn select_patrol_group(&mut self, index: usize, id: u32, judge: &dyn Judge) {
        let mut stopped = false;
        judge.patrol_group(u8::try_from(index).expect("a slot"), id, &mut |point, own| {
            stopped |= !own && self.selected_count(index) > 0;
            if stopped {
                return;
            }
            self.view_nothing(index);
            if own {
                self.add(index, point);
            }
        });
        assert!(self.selected_count(index) <= SELECTED_MAX as usize, "a bounded selection");
    }

    /// The slot views nothing (`SetViewedUnit(0, 1)` 0055bb9f).
    fn view_nothing(&mut self, index: usize) {
        self.view_dropped |= self.viewed[index] != game::viewed::NONE;
        self.viewed[index] = game::viewed::NONE;
        assert!(index < SLOTS as usize, "a slot");
        assert_eq!(self.viewed[index], game::viewed::NONE, "nothing viewed");
    }

    /// `EEPlayer::SelectUnit` (0055b2e2) once the viewed unit and, when it is to be, the
    /// selection are cleared: the unit joins the selection, or is viewed when it is another
    /// player's and nothing is selected (`AddUnitToSelection` 00554e85).
    fn select_unit(&mut self, index: usize, unit: u32, judge: &dyn Judge) {
        let slot = u8::try_from(index).expect("a slot");
        if judge.single(slot, unit) {
            self.add(index, unit);
        } else if self.selected_count(index) == 0 && judge.views(slot, unit) {
            self.viewed[index] = unit;
            self.view_taken = Some(unit);
        }
        assert!(self.view_taken.is_none() || self.selected_count(index) == 0, "one or the other");
        assert!(self.selected_count(index) <= SELECTED_MAX as usize, "a bounded selection");
    }

    /// Removes `unit` from a slot's selection, keeping the others' order.
    fn remove(&mut self, index: usize, unit: u32) {
        self.last_saved[index] = NO_SAVED; // Slot 10 (005f9502), held or not.
        let count = self.selected_count(index);
        let Some(at) = self.units[index][..count].iter().position(|u| *u == unit) else { return };
        assert!(at < count, "found among the selected");
        self.units[index].copy_within(at + 1..count, at);
        self.counts[index] -= 1;
        assert_eq!(self.selected_count(index), count - 1, "one fewer selected");
        assert!(!self.units[index][..count - 1].contains(&unit), "gone");
    }

    /// The units in slot `slot`'s saved group `group`.
    pub fn saved(&self, slot: u8, group: u8) -> &[u32] {
        let index = usize::from(slot).min(SLOTS as usize - 1);
        let group = usize::from(group).min(SAVED_GROUPS as usize - 1);
        let count = usize::from(self.group_counts[index][group]);
        assert!(count <= SELECTED_MAX as usize, "a bounded group");
        assert!(index < SLOTS as usize, "a slot");
        &self.groups[index][group][..count]
    }

    /// A create (0x83) or select (0x84) of saved group `group`: the selection came from it
    /// (`+0x3c`), and the world's formation objects change as they do.
    fn remember(&mut self, index: usize, kind: u8, group: usize) {
        assert!(group < SAVED_GROUPS as usize, "one of the twenty");
        assert!(matches!(kind, 0x83 | 0x84), "create or select");
        let value = u8::try_from(group).expect("below twenty");
        self.last_saved[index] = value;
        self.formation_change = Some(Action::GroupFormation { message: kind, value });
    }

    /// Applies a saved group message (`notes/interface.md` 7.2); false when `message` is not
    /// one. The group number is the byte at 5; one past the twenty is refused (the original
    /// would read past the player's table).
    fn saved_group(
        &mut self,
        index: usize,
        message: &[u8],
        judge: &dyn Judge,
    ) -> Result<bool, Error> {
        let kind = byte(message, 1)?;
        if !matches!(kind, 0x82 | 0x83 | 0x84 | 0x93) {
            return Ok(false);
        }
        let group = usize::from(byte(message, 5)?);
        if group >= SAVED_GROUPS as usize {
            return Err(Error::Group);
        }
        let selected = self.selected_count(index);
        let held = usize::from(self.group_counts[index][group]);
        match kind {
            // Create (004bc51a): with something selected, the group becomes the selected units
            // in the world and on a tile (`FUN_005f9097` → `FUN_005f652a`).
            0x83 if selected > 0 => {
                // Sorted first (`SortGroupUnitsIfDirty_005f95d3`), in the selection too.
                let slot = u8::try_from(index).expect("a slot");
                judge.sort_saved(slot, &mut self.units[index][..selected]);
                let mut count = 0;
                for at in 0..selected {
                    let unit = self.units[index][at];
                    if judge.placed(unit) {
                        self.groups[index][group][count] = unit;
                        count += 1;
                    }
                }
                self.group_counts[index][group] =
                    u16::try_from(count).expect("a bounded selection");
                // The group shares the selection's formation object (`FUN_005f652a`).
                self.saved_formations[index][group] = self.formations[index];
                self.remember(index, kind, group);
            }
            // Select (004bc636 → `FUN_005f93b0` → `FUN_005f652a`): the selection becomes the
            // group's units in the world and on a tile; the camera byte is the local peer's.
            0x84 => {
                // The selection takes the group's formation object (`FUN_005f652a`).
                self.formations[index] = self.saved_formations[index][group];
                self.clear(index);
                for at in 0..held {
                    let unit = self.groups[index][group][at];
                    if judge.placed(unit) {
                        self.add(index, unit);
                    }
                }
                self.remember(index, kind, group);
            }
            // Add selection (004bc2bd): each of the group's units the selection lacks.
            0x82 => {
                for at in 0..held {
                    self.add(index, self.groups[index][group][at]);
                }
            }
            // Clear (004bc403 → `EEPlayer::ClearSavedGroup` 00555c79): a group with units is
            // emptied.
            0x93 => self.group_counts[index][group] = 0,
            _ => {}
        }
        assert!(usize::from(self.group_counts[index][group]) <= SELECTED_MAX as usize, "bounded");
        assert!(kind != 0x93 || self.group_counts[index][group] == 0, "a cleared group is empty");
        Ok(true)
    }

    /// Applies a selection message; false when `message` is not one. `judge` says which units
    /// the original's `Execute` keeps.
    fn select(&mut self, index: usize, message: &[u8], judge: &dyn Judge) -> Result<bool, Error> {
        match byte(message, 1)? {
            // Select unit (`EEMSelectUnit::Execute` 004bcf73 → `EEPlayer::SelectUnit` 0055b2e2):
            // the selection is emptied, then the unit joins it when it may.
            0x48 => {
                let unit = word(message, 5)?;
                self.view_nothing(index);
                self.clear(index);
                self.select_unit(index, unit, judge);
            }
            // Toggle (`EEMAddUnitToSelectedGroup::Execute` 004b3395): a held unit leaves; else,
            // as always-add (0x76, 004b356c), `FUN_0055480e(unit, 1)`: the selection emptied
            // unless the unit is the player's own with a leader of its owner, then
            // `EEPlayer::SelectUnit` (0055b2e2) adds it when it may. 0x49's second toggle
            // runs only in the sender's immediate pass on its interface selection, never in
            // the lockstep run (`notes/movement.md` 4.1.8). A unit deleted since is not found,
            // and stays selected.
            0x49 | 0x76 => {
                let unit = word(message, 5)?;
                let held = self.units[index][..self.selected_count(index)].contains(&unit);
                let slot = u8::try_from(index).expect("a slot");
                if message[1] == 0x49 && held {
                    if judge.found(unit) {
                        self.remove(index, unit);
                    }
                } else if judge.found(unit) {
                    let leader = self.selected(slot).first().copied();
                    self.view_nothing(index);
                    if !judge.keeps_selection(slot, unit, leader) {
                        self.clear(index);
                    }
                    self.select_unit(index, unit, judge);
                }
            }
            // Remove unit (004bb181 → `RemoveUnitFromSelectionById_005598b4` 005598b4 →
            // 00559e80): the viewed unit, or any simple one, drops the view instead.
            0x4a => {
                let unit = word(message, 5)?;
                if self.viewed[index] == unit || judge.simple(unit) {
                    self.view_nothing(index);
                } else if judge.found(unit) {
                    self.remove(index, unit);
                }
            }
            // Select units and add units (`EEMSelectUnits::Execute` 004bd35e through
            // `EEPlayer::SelectUnits_0055b3fb`, `EEMAddUnitsToSelectedGroup::Execute` 004b353e
            // through `AddUnitsToSelection_00554887`): the packed ids after a byte count.
            0x4e..=0x50 => {
                let length = usize::from(byte(message, 5)?);
                let payload = message.get(6..6 + length).ok_or(Error::Truncated)?;
                let mut ids = [0u32; super::original_selection::DECODED_IDS_MAX as usize];
                let count = super::original_selection::decode(payload, &mut ids)
                    .map_err(|_| Error::Packed)?;
                self.view_nothing(index);
                if message[1] == 0x4e {
                    self.clear(index);
                }
                if message[1] == 0x50 {
                    self.toggle(index, &ids[..crate::index(count)], judge);
                } else {
                    for id in ids[..crate::index(count)].iter().filter(|id| judge.packed(**id)) {
                        self.add(index, *id);
                    }
                }
            }
            // Unselect all (004bf9c7 → `EEPlayer::UnselectAll` 0055c618).
            0x4b => {
                self.view_nothing(index);
                self.clear(index);
            }
            0x74 => self.select_patrol_group(index, word(message, 5)?, judge),
            // Change formation (`EEMChangeFormation::Execute` 004b49bc): the selection takes a new
            // formation of the type at 5 (`CreateFormation_004d7cfc`); a type past 7 makes none,
            // which the port leaves as it was.
            0x78 => {
                let formation = word(message, 5)?;
                if formation < 8 {
                    let formation = u8::try_from(formation).expect("below 8");
                    self.formations[index] = formation;
                    // The saved group the selection came from takes the new object too.
                    let last = usize::from(self.last_saved[index]);
                    if let Some(saved) = self.saved_formations[index].get_mut(last) {
                        *saved = formation;
                    }
                    let change = Action::GroupFormation { message: 0x78, value: formation };
                    self.formation_change = Some(change);
                }
            }
            0x96 => {
                let count = word(message, 5)?;
                self.clear(index);
                // A count past the message's ids ends at the first one missing.
                for at in 0..crate::index(count).min(message.len()) {
                    self.add(index, word(message, 9 + 4 * at)?);
                }
            }
            _ => return self.saved_group(index, message, judge),
        }
        assert!(self.selected_count(index) <= SELECTED_MAX as usize, "bounded");
        let selected = &self.units[index][..self.selected_count(index)];
        let unique = selected.iter().enumerate().all(|(i, u)| !selected[..i].contains(u));
        assert!(unique, "a unit is selected once");
        assert!(index < SLOTS as usize, "a slot");
        Ok(true)
    }

    /// Whether a game message of type `kind` runs whatever its stamp (`ExecuteSelectionMessage_004b1a29`):
    /// restarting always; 0x7c on a client, not on the host.
    fn stampless(&self, kind: u8) -> bool {
        let stampless = kind == STAMPLESS[0] || (kind == STAMPLESS[1] && !self.hosting);
        assert!(!stampless || STAMPLESS.contains(&kind), "one of the two");
        stampless
    }

    /// Whether a game message from `slot` that is no selection carries the stamp of the slot's
    /// last selection (or runs whatever it carries): `ExecuteSelectionMessage_004b1a29`'s test,
    /// for the messages the caller hands on without [`Selections::apply`] (the in-game chat).
    pub fn stamp_agrees(&self, slot: u8, message: &[u8]) -> bool {
        let (Some(&kind), Some(&stamp)) = (message.get(1), message.get(4)) else { return true };
        let Some(&kept) = self.stamps.get(usize::from(slot)) else { return true };
        assert!(!SELECTION_MESSAGES.contains(&kind), "a selection keeps its stamp");
        self.stampless(kind) || stamp == kept
    }

    /// Applies one game message from `slot` (an opened, split message): a selection changes the
    /// slot's selection, an order fills `out` with an action per unit it applies to. Returns
    /// how many actions it wrote.
    pub fn apply(
        &mut self,
        slot: u8,
        message: &[u8],
        out: &mut [Action; ACTIONS_MAX as usize],
    ) -> Result<u32, Error> {
        let written = self.apply_with(slot, message, out, &Everything)?;
        assert!(written <= ACTIONS_MAX, "within the actions a message gives");
        assert!(usize::from(slot) < SLOTS as usize, "a slot, or refused above");
        Ok(written)
    }

    /// [`Selections::apply`], keeping of each selection only the units `judge` accepts, as the
    /// original's `Execute`s do ([`InWorld`] on the world the message is applied to).
    pub fn apply_with(
        &mut self,
        slot: u8,
        message: &[u8],
        out: &mut [Action; ACTIONS_MAX as usize],
        judge: &dyn Judge,
    ) -> Result<u32, Error> {
        let index = usize::from(slot);
        if index >= SLOTS as usize {
            return Err(Error::Slot);
        }
        assert!(index < SLOTS as usize, "a slot checked above");
        let before = self.units[index];
        let before = &before[..self.selected_count(index)];
        self.cleared = false;
        self.formation_change = None;
        (self.view_dropped, self.view_taken) = (false, None);
        let (kind, stamp) = (byte(message, 1)?, byte(message, 4)?);
        if SELECTION_MESSAGES.contains(&kind) {
            self.stamps[index] = stamp;
        } else if !self.stampless(kind) && stamp != self.stamps[index] {
            // `ExecuteSelectionMessage_004b1a29`: a message stamped with another selection than
            // the sender's last runs not; the sender's selection is emptied instead
            // (`EEPlayer::UnselectAll` 0055c618, as unselect all 0x4b).
            self.view_nothing(index);
            self.clear(index);
            return Ok(self.selection_changes(index, before, out));
        }
        if self.select(index, message, judge)? {
            let change = self.formation_change.take();
            if change.is_none() {
                return Ok(self.selection_changes(index, before, out));
            }
            let mut count = if let Some(Action::GroupFormation { message: 0x84, .. }) = change {
                // Select group empties the world's selection itself, then the adds.
                self.changes(index, &[], &mut out[1..]) + 1
            } else {
                self.changes(index, before, out)
            };
            self.cleared = false;
            match change {
                Some(select @ Action::GroupFormation { message: 0x84, .. }) => {
                    out[0] = select;
                    if count > 1 {
                        count += self.still_from(index, count, out);
                    }
                }
                Some(change) => {
                    out[crate::index(count)] = change;
                    count += 1;
                }
                None => {}
            }
            assert!(count <= ACTIONS_MAX, "the changes and the formation's");
            return Ok(count);
        }
        // The diplomacy form's messages and resigning name players, not the selection.
        if crate::original_diplomacy::is_player_message(byte(message, 1)?) {
            return crate::original_diplomacy::decode(message, out);
        }
        // The click's own point goes ahead of the order that names its tile.
        let click = click_point(message)?;
        out[0] = click.unwrap_or(out[0]);
        let start = usize::from(click.is_some());
        let written = if let Some(action) = single(message)? {
            out[start] = action;
            1
        } else {
            self.each_selected(index, message, &mut out[start..])?
        };
        let selected = u32::from(self.counts[index]);
        assert!(written < ACTIONS_MAX, "an action per selected unit at most, and a sort");
        assert!(written <= 1 || written == selected || written == selected + 1, "all or one");
        // A click nobody takes tells nothing.
        Ok(if written == 0 { 0 } else { written + u32::from(click.is_some()) })
    }

    /// An order on the selection: one action per selected unit, none for an order the port
    /// lacks. An order whose `Execute` sorts the selection (`game::selection_order`), but the
    /// move, which sorts in its own run, goes first as `Action::SortSelection` with its target,
    /// whether the port has the order or not.
    fn each_selected(
        &self,
        index: usize,
        message: &[u8],
        out: &mut [Action],
    ) -> Result<u32, Error> {
        let kind = byte(message, 1)?;
        let count = self.selected_count(index);
        let mut start = 0;
        // With nothing selected an add patrol point still makes its point, in a group of its
        // own (`EEMAddPatrolPoint::Execute` 004b2f61): its one member names no unit.
        if count == 0 && kind == 0x72 {
            let (x, y) = point(message, 5)?;
            let (a, b) = (u32::from(x), u32::from(y));
            let marks = game::group_move::FIRST | game::group_move::LAST;
            out[0] = Action::Member { order: 0x72, unit: u32::MAX, a, b, marks };
            return Ok(1);
        }
        if count > 0 && kind != 0x4d && game::selection_order::SORTING_ORDERS.contains(&kind) {
            let aimed = matches!(kind, 0x51 | 0x57 | 0x61 | 0x73 | 0x8f);
            let target = if aimed { word(message, 5)? } else { u32::MAX };
            out[0] = Action::SortSelection { order: kind, target };
            start = 1;
        }
        if order(kind, 0, message)?.is_none() {
            return Ok(u32::try_from(start).expect("one"));
        }
        assert!(start + count <= out.len(), "room for every selected unit");
        let actions = &mut out[start..start + count];
        for (slot, unit) in actions.iter_mut().zip(&self.units[index][..count]) {
            *slot = order(kind, *unit, message)?.expect("an order the port has");
        }
        // A move runs on its whole list: its formation, the first and the last marked.
        if kind == 0x4d {
            // The world applied change formation itself, so no move is marked fresh.
            mark_group_move(actions, (self.formations[index], false));
        }
        // An order acknowledged per group goes as its members, first and last marked.
        mark_members(actions);
        assert_ne!(kind, 0x48, "selections are applied before orders");
        assert!(actions.iter().all(|a| !matches!(a, Action::Resign)), "an action per unit");
        Ok(u32::try_from(start + count).expect("at most 121"))
    }
}

/// The selection messages, whose stamp the receiver keeps (`FUN_005470b0` runs them through
/// `ExecuteSelectionMessage_004b18c5`).
const SELECTION_MESSAGES: [u8; 11] = crate::original_guest_orders::SELECTION_MESSAGES;

/// The game messages `ExecuteSelectionMessage_004b1a29` runs whatever their stamp: restarting
/// (0x91) on every peer, and 0x7c on a client only ([`Selections::hosting`]).
const STAMPLESS: [u8; 2] = [0x91, 0x7c];

/// The path point's object id (`PathPoint`, 223), which no packed selection keeps.
const PATH_POINT: u16 = 0xdf;

/// Whether a packed selection keeps unit `id` (`EEPlayer::SelectUnits_0055b3fb` for 0x4e,
/// `EEPlayer::AddUnitsToSelection_00554887` for 0x4f): the world finds it
/// (`FindUnitById_0055fafb`), its construction is finished (`+0x340`; the port's foundation
/// flag), and its object (`class+0x4b8`) is not the path point. A unit already selected is
/// skipped by the selection itself.
pub fn packed_selectable(world: &game::world::World<'_>, id: u32) -> bool {
    let unit = world.look_up(id);
    let keep = unit.is_some_and(|u| !u.foundation && u.class != PATH_POINT);
    assert!(!keep || unit.is_some(), "a kept unit exists");
    assert!(unit.is_none_or(|u| u.id == id), "the unit asked for");
    keep
}

/// Whether select unit (0x48) from world player `player` puts unit `id` in its selection
/// (`EEPlayer::SelectUnit` 0055b2e2 called with the flag 1, through
/// `EEPlayer::AddUnitToSelection` 00554e85). The unit must be found (`FindUnitById_0053b889`);
/// its class's slot 25 answers true for every unit class (00832118: `mov al, 1; ret 4`). The path
/// point (0xdf) goes straight to the add; the volcano is never taken; any other unit is taken
/// with hit points, or, with none, with a resource left when its object is not 0x2a and the
/// player keeps no fog image of it ([`game::world::World::select_unit_takes`]). The add itself
/// puts only the player's own complex units in the selection: another player's unit becomes the
/// viewed unit ([`Judge::views`]), and a simple unit is left out.
pub fn single_selectable(world: &game::world::World<'_>, player: u8, id: u32) -> bool {
    let Some(unit) = world.unit(id) else {
        // The port's patrol points are no units of its table (`game::path_points`); the path
        // point goes straight to the add, which keeps the player's own.
        return world.path_point(id).is_some_and(|p| p.owner == player);
    };
    let Some(class) = world.class(unit.class) else { return false };
    let own_complex = unit.owner == player && game::units::is_complex(class, unit.class);
    let selected = own_complex && world.select_unit_takes(player, id);
    assert!(!selected || unit.owner == player, "only the player's own units");
    assert!(!selected || unit.id == id, "the unit asked for");
    selected
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// `plains`, one per selected unit, as the decoder gives an order run on its list: its
    /// members, the first and last marked (`game::group_move::member_of`).
    fn marked(plains: &[Action]) -> std::vec::Vec<Action> {
        use game::group_move::{FIRST, LAST};
        let last = plains.len().saturating_sub(1);
        let marks = |at: usize| if at == 0 { FIRST } else { 0 } | if at == last { LAST } else { 0 };
        let members = plains.iter().enumerate().map(|(at, plain)| {
            game::group_move::member_of(*plain, marks(at)).expect("an order run on its list")
        });
        members.collect()
    }

    fn message(kind: u8, fields: &[u8]) -> [u8; 32] {
        let mut bytes = [0u8; 32];
        bytes[1] = kind;
        bytes[5..5 + fields.len()].copy_from_slice(fields);
        bytes
    }

    /// `ExecuteSelectionMessage_004b1a29`: an order runs when it carries the stamp of its
    /// sender's last selection message (byte 4), and otherwise empties the sender's selection
    /// and gives no order; another slot's stamp is its own, and restarting (0x91) runs always.
    #[test]
    fn an_order_with_another_selections_stamp_runs_not() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let stamped = |kind, fields: &[u8], stamp| {
            let mut bytes = message(kind, fields);
            bytes[4] = stamp;
            bytes
        };
        let select = stamped(0x48, &[7, 0, 0, 0], 5);
        assert_eq!(selections.apply(1, &select, &mut out), Ok(1));
        let attack = |stamp| stamped(0x4c, &[9, 0, 0, 0, 0], stamp);
        assert_eq!(selections.apply(1, &attack(5), &mut out), Ok(1));
        let both = game::group_move::FIRST | game::group_move::LAST;
        let attacks = |unit| game::group_move::member_of(Action::Attack { unit, target: 9 }, both);
        assert_eq!(Some(out[0]), attacks(7), "the stamps agree");
        assert_eq!(selections.apply(1, &attack(4), &mut out), Ok(1), "no attack");
        assert_eq!(out[0], Action::Unselect { unit: 7 }, "the selection emptied instead");
        assert_eq!(selections.apply(1, &attack(5), &mut out), Ok(0), "nobody left to attack");
        // Slot 2 has sent no selection: its stamp is still 0.
        assert_eq!(selections.apply(2, &stamped(0x48, &[8, 0, 0, 0], 0), &mut out), Ok(1));
        assert_eq!(selections.apply(2, &attack(0), &mut out), Ok(1));
        assert_eq!(Some(out[0]), attacks(8));
        assert!(selections.stampless(0x91) && selections.stampless(0x7c), "on a client");
        selections.hosting = true;
        assert!(selections.stampless(0x91) && !selections.stampless(0x7c), "the host tests 0x7c");
    }

    /// A judge that refuses one unit everywhere.
    struct Picky {
        refused: u32,
    }

    impl Judge for Picky {
        fn packed(&self, id: u32) -> bool {
            id != self.refused
        }
        fn single(&self, _: u8, id: u32) -> bool {
            id != self.refused
        }
        fn placed(&self, id: u32) -> bool {
            id != self.refused
        }
    }

    /// Select unit (0x48) empties the selection, then takes the unit only when the judge
    /// (`EEPlayer::SelectUnit`'s tests) lets it: a refused unit leaves the selection empty.
    #[test]
    fn select_unit_keeps_only_what_the_player_may_select() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let picky = Picky { refused: 9 };
        let these = message(0x96, &[2, 0, 0, 0, 7, 0, 0, 0, 8, 0, 0, 0]);
        selections.apply_with(1, &these[..17], &mut out, &picky).unwrap();
        let select = |id: u8| message(0x48, &[id, 0, 0, 0]);
        assert!(selections.apply_with(1, &select(5)[..9], &mut out, &picky).is_ok());
        assert_eq!(selections.selected(1), [5]);
        let emptied = selections.apply_with(1, &select(9)[..9], &mut out, &picky);
        assert_eq!((emptied, out[0]), (Ok(1), Action::Unselect { unit: 5 }), "5 out");
        assert_eq!(selections.selected(1), [] as [u32; 0], "emptied, the unit not taken");
        assert_eq!(selections.apply(1, &select(9)[..9], &mut out), Ok(1));
        assert_eq!(selections.selected(1), [9], "without a world every unit is taken");
    }

    /// A judge for which no added unit keeps the selection (another player's unit, or a
    /// leader of another owner, `FUN_0055480e`).
    struct Clearing;

    impl Judge for Clearing {
        fn packed(&self, _: u32) -> bool {
            true
        }
        fn single(&self, _: u8, _: u32) -> bool {
            true
        }
        fn placed(&self, _: u32) -> bool {
            true
        }
        fn keeps_selection(&self, _: u8, _: u32, _: Option<u32>) -> bool {
            false
        }
    }

    /// A judge of a player whose own units are below 100: the rest are others', viewed but the
    /// one refused.
    struct Viewing;

    impl Judge for Viewing {
        fn packed(&self, _: u32) -> bool {
            true
        }
        fn single(&self, _: u8, id: u32) -> bool {
            id < 100
        }
        fn placed(&self, _: u32) -> bool {
            true
        }
        fn views(&self, _: u8, id: u32) -> bool {
            id >= 100 && id != 999
        }
        fn simple(&self, id: u32) -> bool {
            id == 300
        }
    }

    /// Select unit (0x48) on another player's unit: the selection empties and the unit is viewed
    /// (00554e85 → `SetViewedUnit` 0055bb9f), every later selection message dropping the view
    /// first; remove unit (0x4a) drops it on the viewed unit or a simple one, and not on any
    /// other; a saved group's select leaves it.
    #[test]
    fn select_unit_views_anothers_unit() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let (view, drop) =
            (Action::Select { unit: 200 }, Action::Unselect { unit: game::viewed::NONE });
        let mut send = |kind: u8, unit: u8, out: &mut [Action; ACTIONS_MAX as usize]| {
            let sent = message(kind, &[unit, 0, 0, 0]);
            let count = selections.apply_with(1, &sent[..9], out, &Viewing).unwrap();
            out[..count as usize].to_vec()
        };
        assert_eq!(send(0x48, 7, &mut out), [Action::Select { unit: 7 }]);
        assert_eq!(send(0x48, 200, &mut out), [Action::Unselect { unit: 7 }, view]);
        assert_eq!(send(0x4a, 7, &mut out), [], "not the viewed unit");
        assert_eq!(send(0x4a, 200, &mut out), [drop], "the viewed unit");
        assert_eq!(send(0x48, 200, &mut out), [view]);
        assert_eq!(send(0x48, 201, &mut out), [drop, Action::Select { unit: 201 }]);
        assert_eq!(send(0x76, 8, &mut out), [drop, Action::Select { unit: 8 }]);
        assert_eq!(send(0x83, 0, &mut out), [Action::GroupFormation { message: 0x83, value: 0 }]);
        assert_eq!(send(0x49, 200, &mut out), [], "nothing viewed with a selection");
        let message = game::formation_objects::STILL_FROM;
        let still = Action::GroupFormation { message, value: 0 };
        let only_emptied = [Action::Unselect { unit: 8 }, view, still];
        assert_eq!(send(0x48, 200, &mut out), only_emptied, "it still comes from the group");
        let group =
            [Action::GroupFormation { message: 0x84, value: 0 }, Action::Select { unit: 8 }, still];
        assert_eq!(send(0x84, 0, &mut out), group, "the view stays");
        assert_eq!(send(0x4b, 0, &mut out), [drop, Action::Unselect { unit: 8 }, still]);
        assert_eq!(send(0x4b, 0, &mut out), [], "nothing left to empty");
    }

    /// Add unit (0x49, 004b3395) toggles: a unit not held joins at the end, a held one
    /// leaves. Always add (0x76, 004b356c) never takes one out. Either empties the selection
    /// first when the unit may not join the player's own (`FUN_0055480e`).
    #[test]
    fn add_unit_toggles_and_clears_for_a_stranger() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let unit = |kind: u8, id: u8| message(kind, &[id, 0, 0, 0]);
        for (kind, id, after) in [(0x48, 7, &[7][..]), (0x49, 8, &[7, 8]), (0x49, 7, &[8])] {
            selections.apply(1, &unit(kind, id)[..9], &mut out).unwrap();
            assert_eq!(selections.selected(1), after, "{kind:#x} {id}");
        }
        selections.apply(1, &unit(0x76, 8)[..9], &mut out).unwrap();
        assert_eq!(selections.selected(1), [8], "always add keeps a held unit");
        selections.apply_with(1, &unit(0x49, 9)[..9], &mut out, &Clearing).unwrap();
        assert_eq!(selections.selected(1), [9], "a stranger empties the selection first");
        selections.apply_with(1, &unit(0x76, 10)[..9], &mut out, &Clearing).unwrap();
        assert_eq!(selections.selected(1), [10], "always add empties it too");
    }

    /// A judge whose world has deleted unit 7: no message finds it any more.
    struct Deleted;

    impl Judge for Deleted {
        fn packed(&self, id: u32) -> bool {
            id != 7
        }
        fn single(&self, _: u8, id: u32) -> bool {
            id != 7
        }
        fn placed(&self, id: u32) -> bool {
            id != 7
        }
        fn found(&self, id: u32) -> bool {
            id != 7
        }
    }

    /// Neither add unit (0x49) nor remove unit (0x4a) takes out a unit deleted since it was
    /// selected, as neither finds it (`FindUnitById_0053b889` at 004b33bb and in 005598b4): it
    /// stays, as in NeoEE, until a message empties the selection.
    #[test]
    fn a_deleted_unit_is_taken_out_only_by_emptying() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let unit = |kind: u8, id: u8| message(kind, &[id, 0, 0, 0]);
        selections.apply(1, &unit(0x48, 7)[..9], &mut out).unwrap();
        selections.apply(1, &unit(0x76, 8)[..9], &mut out).unwrap();
        for kind in [0x49, 0x4a] {
            let changes = selections.apply_with(1, &unit(kind, 7)[..9], &mut out, &Deleted);
            assert_eq!((changes, selections.selected(1)), (Ok(0), &[7, 8][..]), "{kind:#x}");
        }
        selections.apply_with(1, &unit(0x49, 8)[..9], &mut out, &Deleted).unwrap();
        assert_eq!(selections.selected(1), [7], "one still there is taken out");
        let emptied = selections.apply_with(1, &message(0x4b, &[])[..5], &mut out, &Deleted);
        assert_eq!((emptied, out[0]), (Ok(1), Action::Unselect { unit: 7 }), "emptied");
    }

    /// Change formation (0x78) reaches a saved group only while the selection is what that group
    /// gave (`game::formation_objects`): straight after its create or select, not once a unit
    /// joined or left, and still after the selection was only emptied.
    #[test]
    fn a_changed_selection_leaves_its_saved_groups_formation() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let mut send = |kind: u8, value: u8| {
            let sent = message(kind, &[value, 0, 0, 0]);
            let size = if matches!(kind, 0x82..=0x84) { 7 } else { 9 };
            selections.apply(2, &sent[..size], &mut out).unwrap();
            (selections.saved_formations[2][4], selections.last_saved[2])
        };
        send(0x48, 7);
        assert_eq!(send(0x83, 4), (0, 4), "made of the selection");
        assert_eq!(send(0x78, 5), (5, 4), "the group's too");
        assert_eq!(send(0x48, 8), (5, NO_SAVED), "another unit selected");
        assert_eq!(send(0x78, 1), (5, NO_SAVED), "the selection's alone");
        assert_eq!(send(0x84, 4), (5, 4), "recalled");
        assert_eq!(send(0x4b, 0), (5, 4), "emptied");
        assert_eq!(send(0x78, 2), (2, 4), "still the group's");
        send(0x84, 4);
        assert_eq!(send(0x49, 7), (2, NO_SAVED), "taken out");
        assert_eq!(send(0x78, 3), (2, NO_SAVED), "the selection's alone");
    }

    /// Saved groups (`notes/interface.md` 7.2): create copies the selection's placed units,
    /// and nothing when nothing is selected; select replaces the selection with the group's
    /// placed units; add selection adds the group's units not yet selected; clear empties the
    /// group. Each slot has its own twenty; a group past them is refused.
    #[test]
    fn saved_groups_create_select_add_and_clear() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let picky = Picky { refused: 8 };
        let these = message(0x96, &[3, 0, 0, 0, 7, 0, 0, 0, 8, 0, 0, 0, 9, 0, 0, 0]);
        selections.apply_with(2, &these[..21], &mut out, &picky).unwrap();
        let group = |kind: u8, n: u8| message(kind, &[n, 0]);
        assert_eq!(selections.apply_with(2, &group(0x83, 4)[..6], &mut out, &picky), Ok(1));
        assert_eq!(out[0], Action::GroupFormation { message: 0x83, value: 4 }, "shares");
        assert_eq!(selections.saved(2, 4), [7, 9], "the unplaced unit left out");
        assert_eq!(selections.saved(3, 4), [] as [u32; 0], "the slot's own groups");
        let one = message(0x48, &[5, 0, 0, 0]);
        selections.apply(2, &one[..9], &mut out).unwrap();
        assert_eq!(selections.apply(2, &group(0x82, 4)[..6], &mut out), Ok(2), "two adds");
        assert_eq!(selections.selected(2), [5, 7, 9], "the group's units added");
        let changes = selections.apply(2, &group(0x84, 4)[..7], &mut out);
        assert_eq!(changes, Ok(4), "the group's formation, which empties, two in, and the group");
        assert_eq!(out[0], Action::GroupFormation { message: 0x84, value: 4 });
        assert_eq!(selections.selected(2), [7, 9], "the group selected");
        let attack = message(0x4c, &[42, 0, 0, 0, 0]);
        assert_eq!(selections.apply(2, &attack[..10], &mut out), Ok(2), "and ordered");
        let picky_nine = Picky { refused: 9 };
        selections.apply_with(2, &group(0x84, 4)[..7], &mut out, &picky_nine).unwrap();
        assert_eq!(selections.selected(2), [7], "a unit gone from the world is not selected");
        selections.apply(2, &message(0x4b, &[])[..5], &mut out).unwrap();
        assert_eq!(selections.apply(2, &group(0x83, 4)[..6], &mut out), Ok(0));
        assert_eq!(selections.saved(2, 4), [7, 9], "nothing selected: the group kept");
        assert_eq!(selections.apply(2, &group(0x93, 4)[..6], &mut out), Ok(0));
        assert_eq!(selections.saved(2, 4), [] as [u32; 0], "cleared");
        assert_eq!(selections.apply(2, &group(0x83, 20)[..6], &mut out), Err(Error::Group));
    }

    /// Selecting two units and ordering an attack gives an attack for each; the selection
    /// changes with later selection messages and belongs to its slot alone.
    #[test]
    fn orders_apply_to_the_senders_selection() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let mut these = message(0x96, &[2, 0, 0, 0, 7, 0, 0, 0, 9, 0, 0, 0]);
        assert_eq!(selections.apply(3, &these[..17], &mut out), Ok(2), "two adds");
        let attack = message(0x4c, &[42, 0, 0, 0, 0]);
        assert_eq!(selections.apply(3, &attack[..10], &mut out), Ok(2));
        let attacks =
            [Action::Attack { unit: 7, target: 42 }, Action::Attack { unit: 9, target: 42 }];
        assert_eq!(out[..2], marked(&attacks)[..], "the selection's members");
        assert_eq!(
            selections.apply(4, &attack[..10], &mut out),
            Ok(0),
            "slot 4 has nothing selected"
        );
        let taken = selections.apply(3, &message(0x4a, &[7, 0, 0, 0])[..9], &mut out);
        assert_eq!((taken, out[0]), (Ok(1), Action::Unselect { unit: 7 }));
        assert_eq!(selections.selected(3), [9]);
        these[1] = 0x4b;
        assert_eq!(selections.apply(3, &these[..5], &mut out), Ok(1));
        assert_eq!(selections.selected(3), [] as [u32; 0]);
        assert_eq!(selections.apply(17, &attack[..10], &mut out), Err(Error::Slot));
    }

    /// The load (0x67): with −1 at 9 it loads the selection, so each selected unit, the
    /// transport too, becomes a member of one load, the first and last marked, which the world
    /// runs once on the list (`game::group_load`); a named passenger is one plain load.
    #[test]
    fn the_selections_load_is_one_list() {
        use game::group_load::LOAD;
        use game::group_move::{FIRST, LAST};
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let these = message(0x96, &[3, 0, 0, 0, 7, 0, 0, 0, 9, 0, 0, 0, 5, 0, 0, 0]);
        assert_eq!(selections.apply(3, &these[..21], &mut out), Ok(3), "three adds");
        let load = message(0x67, &[9, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0]);
        assert_eq!(selections.apply(3, &load[..14], &mut out), Ok(3));
        let member = |unit, marks| Action::Member { order: LOAD, unit, a: 9, b: 0, marks };
        assert_eq!(out[..3], [member(7, FIRST), member(9, 0), member(5, LAST)]);
        let named = message(0x67, &[9, 0, 0, 0, 5, 0, 0, 0, 0]);
        assert_eq!(selections.apply(3, &named[..14], &mut out), Ok(1));
        assert_eq!(out[0], Action::Load { unit: 5, transport: 9 }, "a named passenger");
    }

    /// The packed selections: 0x4e replaces the slot's selection with its ids (the owner byte
    /// on top, the group's middle bits, each low byte), 0x4f adds those not yet selected, 0x50
    /// toggles each; a payload that overruns its count is refused.
    #[test]
    fn packed_selections_select_and_add() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let owner = 2u32 << 24;
        let mut bytes = [0u8; 64];
        bytes[1] = 0x4e;
        let mut payload = [0u8; 256];
        let length =
            crate::original_selection::encode(2, &[owner | 0x0105, owner | 3], &mut payload)
                .unwrap();
        bytes[5] = length;
        bytes[6..6 + usize::from(length)].copy_from_slice(&payload[..usize::from(length)]);
        let size = 6 + usize::from(length);
        assert_eq!(crate::original_game::size(&bytes), Ok(u32::try_from(size).unwrap()));
        assert_eq!(selections.apply(2, &bytes[..size], &mut out), Ok(2), "two adds");
        assert_eq!(selections.selected(2), [owner | 3, owner | 0x0105], "by middle bits");
        bytes[1] = 0x4f;
        bytes[6 + 2] = 9; // the first group's id: 3 becomes 9
        assert_eq!(selections.apply(2, &bytes[..size], &mut out), Ok(1), "one new");
        assert_eq!(selections.selected(2), [owner | 3, owner | 0x0105, owner | 9]);
        // Only selectable units are kept: here, not the id 0x0105.
        bytes[1] = 0x4e;
        let picky = Picky { refused: owner | 0x0105 };
        let changes = selections.apply_with(2, &bytes[..size], &mut out, &picky);
        assert_eq!(changes, Ok(4), "three out, one in");
        assert_eq!(selections.selected(2), [owner | 9], "the unselectable one left out");
        // Control's box toggles: 9 was in and leaves, 0x0105 joins (refused by `picky` only).
        bytes[1] = 0x50;
        assert_eq!(selections.apply(2, &bytes[..size], &mut out), Ok(2), "one out, one in");
        assert_eq!(selections.selected(2), [owner | 0x0105], "toggled");
        assert_eq!(
            out[..2],
            [Action::Unselect { unit: owner | 9 }, Action::Select { unit: owner | 0x0105 }]
        );
        let changes = selections.apply_with(2, &bytes[..size], &mut out, &picky);
        assert_eq!(changes, Ok(2), "9 joins again, 0x0105 leaves");
        assert_eq!(selections.selected(2), [owner | 9]);
        let changes = selections.apply_with(2, &bytes[..size], &mut out, &picky);
        assert_eq!(changes, Ok(1), "9 leaves, and 0x0105 may not join");
        assert!(selections.selected(2).is_empty(), "both out");
        bytes[1] = 0x4e;
        bytes[5] = 2; // the owner and a header for one id, but no id
        assert_eq!(selections.apply(2, &bytes[..8], &mut out), Err(Error::Packed));
    }

    /// Boxes held with Shift: select units (0x4e) of 63, then additions (0x4f) of 63 more, as
    /// the original's client sends them, give a selection of them all, whom a move names
    /// (`AddUnitsToSelection_00554887` tests no count).
    #[test]
    fn twenty_boxes_select_every_unit_they_name() {
        let mut out = NO_ACTIONS;
        let mut selections = boxes_selected(20);
        assert_eq!(selections.selected(2).len(), SELECTED_MAX as usize, "twenty boxes' units");
        let mut path = [0u8; 16];
        path[4..8].copy_from_slice(&10.5f32.to_bits().to_le_bytes());
        path[8..12].copy_from_slice(&20.5f32.to_bits().to_le_bytes());
        let path = message(0x4d, &path);
        assert_eq!(selections.apply(2, &path[..21], &mut out), Ok(SELECTED_MAX), "all move");
    }

    /// A twenty-first box finds the port's room taken, and the game stops.
    #[test]
    #[should_panic(expected = "the units a player selected are full: 1260, 1260 fit")]
    fn one_box_more_than_a_selection_holds_stops_the_game() {
        boxes_selected(21);
    }

    /// Player 2's selections after `boxes` boxes of 63 units each, held with Shift.
    fn boxes_selected(boxes: u32) -> Selections {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        for part in 0..boxes {
            let mut ids = [0u32; 63];
            for (id, at) in ids.iter_mut().zip(0..) {
                *id = 2 << 24 | (1 + part * 63 + at);
            }
            let mut payload = [0u8; 256];
            let length = crate::original_selection::encode(2, &ids, &mut payload).unwrap();
            let mut bytes = [0u8; 264];
            bytes[1] = if part == 0 { 0x4e } else { 0x4f };
            bytes[5] = length;
            bytes[6..6 + usize::from(length)].copy_from_slice(&payload[..usize::from(length)]);
            let read = selections.apply(2, &bytes[..6 + usize::from(length)], &mut out);
            assert_eq!(read, Ok(63), "box {part}");
        }
        assert!(boxes > 0, "a selection");
        selections
    }

    /// The subset case as the original's messages give it: select units (0x4e) of four, a
    /// move, then select units of two of them. The world learns each change as the decoder
    /// gives it (`game::selection_order`): the four adds, then the four removals and the two
    /// adds, which set the selection's flag, so the next move sorts again as the original's
    /// does. A gather goes after its sort, aimed at its target; a move carries none.
    #[test]
    fn selection_changes_reach_the_world() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let owner = 2u32 << 24;
        let [a, b, c, d] = [owner | 7, owner | 4, owner | 9, owner | 5];
        let select = |ids: &[u32]| {
            let mut bytes = [0u8; 64];
            bytes[1] = 0x4e;
            let mut payload = [0u8; 256];
            let length = crate::original_selection::encode(2, ids, &mut payload).unwrap();
            bytes[5] = length;
            bytes[6..6 + usize::from(length)].copy_from_slice(&payload[..usize::from(length)]);
            (bytes, 6 + usize::from(length))
        };
        let (bytes, size) = select(&[c, a, d, b]);
        assert_eq!(selections.apply(2, &bytes[..size], &mut out), Ok(4));
        assert_eq!(out[..4], [c, a, d, b].map(|unit| Action::Select { unit }));
        let mut path = [0u8; 16];
        path[4..8].copy_from_slice(&10.5f32.to_bits().to_le_bytes());
        path[8..12].copy_from_slice(&20.5f32.to_bits().to_le_bytes());
        let path = message(0x4d, &path);
        assert_eq!(selections.apply(2, &path[..21], &mut out), Ok(4), "a move, no sort");
        assert!(out[..4].iter().all(|a| matches!(a, Action::GroupMove { .. })));
        let (bytes, size) = select(&[b, a]);
        assert_eq!(selections.apply(2, &bytes[..size], &mut out), Ok(6));
        let mut changes = [c, a, d, b].map(|unit| Action::Unselect { unit }).to_vec();
        changes.extend([b, a].map(|unit| Action::Select { unit }));
        assert_eq!(out[..6], changes[..], "the old out, the new in, in order");
        let gather = message(0x51, &[42, 0, 0, 0, 0]);
        assert_eq!(selections.apply(2, &gather[..10], &mut out), Ok(3));
        assert_eq!(out[0], Action::SortSelection { order: 0x51, target: 42 }, "the sort first");
        assert_eq!(out[1..3], marked(&[b, a].map(|unit| Action::Gather { unit, target: 42 }))[..]);
        // A build (0x56) is one action, which sorts the world's selection itself, whatever
        // is selected here; a point that is not finite is refused.
        let mut fields = [0u8; 13];
        fields[..4].copy_from_slice(&7.0f32.to_bits().to_le_bytes());
        fields[4..8].copy_from_slice(&9.5f32.to_bits().to_le_bytes());
        fields[8..12].copy_from_slice(&9200i32.to_le_bytes());
        fields[12] = 1;
        let build = message(0x56, &fields);
        let (x, y) = (7.0f32.to_bits(), 9.5f32.to_bits());
        let placed = Action::PlaceBuilding { x, y, tech: 9200, shift: true };
        assert_eq!(selections.apply(2, &build[..18], &mut out), Ok(1));
        assert_eq!(out[0], placed);
        assert_eq!(selections.apply(2, &message(0x4b, &[])[..5], &mut out), Ok(2));
        assert_eq!(selections.apply(2, &build[..18], &mut out), Ok(1), "an empty selection");
        fields[..4].copy_from_slice(&f32::NAN.to_bits().to_le_bytes());
        let refused = message(0x56, &fields);
        assert_eq!(selections.apply(2, &refused[..18], &mut out), Err(Error::Point));
    }

    /// A move order carries its point's and yaw's bits, its one unit first and last; orders naming
    /// their own unit give one action whatever is selected; a calamity on â1 is on a tile.
    #[test]
    fn points_and_single_orders() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        selections.apply(1, &message(0x48, &[5, 0, 0, 0])[..9], &mut out).unwrap();
        let mut path = [0u8; 16];
        path[4..8].copy_from_slice(&12.5f32.to_le_bytes());
        path[8..12].copy_from_slice(&30.5f32.to_le_bytes());
        assert_eq!(selections.apply(1, &message(0x4d, &path)[..21], &mut out), Ok(1));
        let (x, y) = (12.5f32.to_bits(), 30.5f32.to_bits());
        let both = game::group_move::FIRST | game::group_move::LAST;
        // Byte 17 at 0: the no-engage byte clear, so the move may fight on the way.
        let settings = u16::from(both) | game::group_move::ENGAGE;
        assert_eq!(out[0], Action::GroupMove { unit: 5, x, y, yaw: 0, settings });
        let research = message(0x52, &[8, 0, 0, 0, 0x2c, 1, 0, 0, 0]);
        assert_eq!(selections.apply(1, &research[..14], &mut out), Ok(1));
        assert_eq!(out[0], Action::Produce { named: 8, tech: 300, five: false });
        let mut fields = [0u8; 20];
        fields[0] = 6;
        fields[4..8].fill(0xff);
        fields[8] = 10;
        fields[12] = 11;
        fields[16] = 77;
        assert_eq!(selections.apply(1, &message(0x75, &fields)[..25], &mut out), Ok(1));
        assert_eq!(out[0], Action::Cast { unit: 6, tech: 77, tile: (10, 11) });
        // A facing of many turns is the original's to turn back; one past counting is refused.
        for (yaw, taken) in [(1e3f32, true), (-4e5, true), (1e30, false), (f32::NAN, false)] {
            path[..4].copy_from_slice(&yaw.to_le_bytes());
            let applied = selections.apply(1, &message(0x4d, &path)[..21], &mut out);
            assert_eq!(applied, if taken { Ok(1) } else { Err(Error::Point) }, "{yaw}");
            let yaw = yaw.to_bits();
            assert!(!taken || out[0] == Action::GroupMove { unit: 5, x, y, yaw, settings });
        }
        path[..4].fill(0);
        path[4..8].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(selections.apply(1, &message(0x4d, &path)[..21], &mut out), Err(Error::Point));
    }

    /// A judge that knows one patrol group: points 100 and 101, slot 1's own, and 102 of another.
    struct Patrolled;
    impl Judge for Patrolled {
        fn packed(&self, _: u32) -> bool {
            true
        }
        fn single(&self, _: u8, _: u32) -> bool {
            true
        }
        fn placed(&self, _: u32) -> bool {
            true
        }
        fn patrol_group(&self, slot: u8, id: u32, visit: &mut dyn FnMut(u32, bool)) {
            if (100..=102).contains(&id) {
                let points = [(100, slot == 1), (101, slot == 1), (102, false)];
                points.iter().for_each(|(id, own)| visit(*id, *own));
            }
        }
    }

    /// Select patrol group (0x74, 004bcb72): the player's own points join what is selected, in
    /// the group's order; a stranger's are only viewed; any other unit changes nothing.
    #[test]
    fn a_patrol_group_is_selected_whole() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let group = |id: u8| message(0x74, &[id, 0, 0, 0]);
        selections.apply(1, &message(0x48, &[5, 0, 0, 0])[..9], &mut out).unwrap();
        selections.apply_with(1, &group(7)[..9], &mut out, &Patrolled).unwrap();
        assert_eq!(selections.selected(1), [5], "no patrol point");
        selections.apply_with(1, &group(101)[..9], &mut out, &Patrolled).unwrap();
        assert_eq!(selections.selected(1), [5, 100, 101]);
        selections.apply_with(2, &group(101)[..9], &mut out, &Patrolled).unwrap();
        assert_eq!(selections.selected(2), [] as [u32; 0], "another player's points");
    }

    /// An add patrol point (0x72) with nothing selected still makes its point: one member that
    /// names no unit, first and last. With a unit selected the unit is the member.
    #[test]
    fn a_patrol_point_needs_no_selection() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let mut tile = [0u8; 8];
        tile[..4].copy_from_slice(&12.0f32.to_le_bytes());
        tile[4..].copy_from_slice(&30.0f32.to_le_bytes());
        let add = message(0x72, &tile);
        let marks = game::group_move::FIRST | game::group_move::LAST;
        let member = |unit| Action::Member { order: 0x72, unit, a: 12, b: 30, marks };
        assert_eq!(selections.apply(1, &add[..13], &mut out), Ok(1));
        assert_eq!(out[0], member(u32::MAX));
        selections.apply(1, &message(0x48, &[5, 0, 0, 0])[..9], &mut out).unwrap();
        assert_eq!(selections.apply(1, &add[..13], &mut out), Ok(2));
        assert_eq!(out[0], Action::SortSelection { order: 0x72, target: u32::MAX });
        assert_eq!(out[1], member(5));
    }

    /// A passenger set down (0x95, 14 bytes) names its holder at 5 and its passenger at 9,
    /// whatever the sender has selected, and leaves the selection alone; the byte at 13 is never
    /// read; a message cut before the passenger is an error.
    #[test]
    fn a_passenger_set_down_names_both_units() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        selections.apply(2, &message(0x48, &[5, 0, 0, 0])[..9], &mut out).unwrap();
        let mut unload = message(0x95, &[9, 0, 0, 1, 7, 0, 0, 1, 0]);
        let action = Action::UnloadPassenger { transport: 0x0100_0009, unit: 0x0100_0007 };
        assert_eq!(selections.apply(2, &unload[..14], &mut out), Ok(1));
        assert_eq!(out[0], action);
        unload[13] = 0xff;
        assert_eq!(selections.apply(2, &unload[..14], &mut out), Ok(1));
        assert_eq!(out[0], action, "the last byte is not read");
        assert_eq!(selections.selected(2), [5], "the selection is untouched");
        assert_eq!(selections.apply(2, &unload[..12], &mut out), Err(Error::Truncated));
    }

    /// The shift flag: byte 9 of an attack, gather or repair and byte 19 of a move; any byte but
    /// 0 makes each selected unit's order `Action::Queue`, 0 leaves it plain, and the move's
    /// other flag bytes (17, 18, 20) do not queue. Orders without a flag never queue.
    #[test]
    fn shift_flags_queue_orders() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let these = message(0x96, &[2, 0, 0, 0, 7, 0, 0, 0, 9, 0, 0, 0]);
        selections.apply(3, &these[..17], &mut out).unwrap();
        for (kind, order) in [
            (0x4c, Queued::Attack { target: 42 }),
            (0x51, Queued::Gather { target: 42 }),
            (0x57, Queued::Construct { target: 42 }),
        ] {
            // Gather and repair sort the selection first (`game::selection_order`).
            let sorts = usize::from(kind != 0x4c);
            let mut bytes = message(kind, &[42, 0, 0, 0, 1]);
            let count = selections.apply(3, &bytes[..10], &mut out);
            assert_eq!(count, Ok(2 + u32::from(kind != 0x4c)));
            let queued = [Action::Queue { unit: 7, order }, Action::Queue { unit: 9, order }];
            assert_eq!(out[sorts..sorts + 2], marked(&queued)[..]);
            bytes[9] = 0xff;
            selections.apply(3, &bytes[..10], &mut out).unwrap();
            assert_eq!(out[sorts + 1], marked(&queued)[1], "any byte but 0");
            bytes[9] = 0;
            selections.apply(3, &bytes[..10], &mut out).unwrap();
            assert_eq!(out[sorts], marked(&[order.plain(7), order.plain(9)])[0], "0 is plain");
            assert_eq!(selections.apply(3, &bytes[..9], &mut out), Err(Error::Truncated));
        }
        let mut path = [0u8; 16];
        path[4..8].copy_from_slice(&12.5f32.to_le_bytes());
        path[8..12].copy_from_slice(&30.5f32.to_le_bytes());
        path[12] = 1;
        path[13] = 1;
        path[15] = 1;
        // A move's facing (18), shift (19) and formation byte (20) go into its settings, with
        // the slot's formation (0x78) and the first and last marked; 17 is not carried.
        use game::group_move::{FACING_REQUIRED, FIRST, KEEP_FORMATION, LAST, QUEUED};
        let (x, y) = (12.5f32.to_bits(), 30.5f32.to_bits());
        let member = |unit, settings: u8| {
            let settings = FACING_REQUIRED | u16::from(settings);
            Action::GroupMove { unit, x, y, yaw: 0, settings }
        };
        selections.apply(3, &message(0x4d, &path)[..21], &mut out).unwrap();
        assert_eq!(out[..2], [member(7, KEEP_FORMATION | FIRST), member(9, KEEP_FORMATION | LAST)]);
        path[14] = 1;
        let formation = message(0x78, &[4, 0, 0, 0, 1]);
        assert_eq!(selections.apply(3, &formation[..10], &mut out), Ok(1), "a deep wedge");
        assert_eq!(out[0], Action::GroupFormation { message: 0x78, value: 4 }, "the world's");
        let moved = selections.apply(3, &message(0x4d, &path)[..21], &mut out);
        assert_eq!(moved, Ok(2));
        // The moves carry the selection's formation; the world made the object at 0x78.
        let both = KEEP_FORMATION | QUEUED | 4;
        assert_eq!(out[..2], [member(7, both | FIRST), member(9, both | LAST)]);
        selections.apply(3, &message(0x4d, &path)[..21], &mut out).unwrap();
        assert_eq!(out[..2], [member(7, both | FIRST), member(9, both | LAST)]);
        let heal = message(0x92, &[42, 0, 0, 0, 1]);
        selections.apply(3, &heal[..10], &mut out).unwrap();
        let heals = [7, 9].map(|unit| Action::Heal { unit, target: 42 });
        assert_eq!(out[0], marked(&heals)[0], "a heal has no flag");
    }

    /// A delete (0x5c) in mode 0, the bare Delete key, is the simulation's delete of the
    /// selection's leader, whatever the decoder's list holds; mode 1, Shift with Delete, kills
    /// every member (`EEMKillUnit::Execute` 004b7ed0).
    #[test]
    fn a_bare_delete_kills_the_leader_and_shift_every_member() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let these = message(0x96, &[2, 0, 0, 0, 7, 0, 0, 0, 9, 0, 0, 0]);
        selections.apply(3, &these[..17], &mut out).unwrap();
        let mut delete = message(0x5c, &[0]);
        assert_eq!(selections.apply(3, &delete[..6], &mut out), Ok(1), "the leader alone");
        assert_eq!(out[0], Action::DeleteLeader, "taken from the kept selection");
        delete[5] = 1;
        assert_eq!(selections.apply(3, &delete[..6], &mut out), Ok(2), "every member");
        assert_eq!(out[..2], [Action::Delete { unit: 7 }, Action::Delete { unit: 9 }]);
    }

    /// Return to base's flag (byte 9) keeps the flight time, as `Queued::ReturnToBase`; smart
    /// farmers' flag is never read, and only the selection's first member lists the farms; a
    /// rally's append byte (21) makes `Queued::Rally` on the building it names, with the unit
    /// clicked on (13).
    #[test]
    fn return_to_base_smart_farmers_and_rally_appends() {
        let mut selections = Selections::default();
        let mut out = NO_ACTIONS;
        let these = message(0x96, &[2, 0, 0, 0, 7, 0, 0, 0, 9, 0, 0, 0]);
        selections.apply(3, &these[..17], &mut out).unwrap();
        let mut back = message(0x90, &[42, 0, 0, 0, 0]);
        assert_eq!(selections.apply(3, &back[..10], &mut out), Ok(2));
        // One message on the selection: its members (`game::group_move::RETURN_TO_BASE`).
        let plain = [7, 9].map(|unit| Action::ReturnToBase { unit, airport: 42 });
        assert_eq!(out[..2], marked(&plain)[..], "every member");
        back[9] = 1;
        selections.apply(3, &back[..10], &mut out).unwrap();
        let order = Queued::ReturnToBase { airport: 42 };
        let queued = [Action::Queue { unit: 7, order }, Action::Queue { unit: 9, order }];
        assert_eq!(out[..2], marked(&queued)[..], "appended");
        for flag in [0, 1] {
            let farmers = message(0x8f, &[42, 0, 0, 0, flag]);
            assert_eq!(selections.apply(3, &farmers[..10], &mut out), Ok(3), "a sort, two");
            assert_eq!(out[0], Action::SortSelection { order: 0x8f, target: 42 });
            let farmers =
                [7, 9].map(|unit| Action::SmartFarmers { unit, granary: 42, first: false });
            assert_eq!(out[1..3], marked(&farmers)[..], "the flag is not read");
        }
        let mut rally = [0u8; 17];
        rally[..4].copy_from_slice(&12.5f32.to_le_bytes());
        rally[4..8].copy_from_slice(&30.5f32.to_le_bytes());
        rally[8..12].fill(0xff);
        rally[12] = 5;
        rally[16] = 1;
        assert_eq!(selections.apply(3, &message(0x66, &rally)[..22], &mut out), Ok(1));
        let order = Queued::Rally { tile: (12, 30), target: u32::MAX };
        assert_eq!(out[0], Action::Queue { unit: 5, order }, "appended");
        rally[16] = 0;
        rally[8..12].copy_from_slice(&77u32.to_le_bytes());
        selections.apply(3, &message(0x66, &rally)[..22], &mut out).unwrap();
        let replaced = Action::SetRally { building: 5, tile: (12, 30), target: 77 };
        assert_eq!(out[0], replaced, "replaced, on the unit clicked");
    }

    mod fuzz_inputs;
}

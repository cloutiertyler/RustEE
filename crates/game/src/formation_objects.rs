//! The formation objects (`EEFormation`, `notes/movement.md` 4.1.8): every group of the
//! original holds one by a counted reference (`EEGroup+0x34`, `EEGroup::SetFormation`
//! 005f707b), and several groups may hold the same one.
//!
//! - Every `EEGroup` is made with a short line of its own (`EEGroup::EEGroup` 005f61a4,
//!   `CreateFormation_004d7cfc(0)`): the selection and each of a player's twenty saved groups.
//! - Change formation (0x78, `EEMChangeFormation::Execute` 004b49bc) makes a fresh object of the
//!   message's type for the selection and, when the selection came from a saved group (its
//!   `+0x3c`), for that group too.
//! - Create group (0x83, 004bc51a → `FUN_005f9097` → `FUN_005f652a`), with something selected,
//!   gives the saved group the selection's object; select group (0x84, 004bc636 →
//!   `FUN_005f93b0` → `FUN_005f652a`) gives the selection the group's. Both remember the
//!   group as the selection's last (`+0x3c`).
//! - The selection forgets that group when a unit it lacked joins it (`EESelectedGroup`'s
//!   `FUN_005f9383`, which every add runs, and the `FUN_005f652a` of a select group too, before
//!   it is remembered) and at every removal (slot 10, 005f9502), of a unit it does not hold too:
//!   `RemoveUnitFromSelection_00559e80` asks it of the owner of any unit that boards, rots or
//!   changes hands. So another formation reaches a saved group only while the selection is still
//!   just what that group gave. Emptying the selection (slot 9, 005f94e4) keeps the group.
//! - Each kind's active group of a move (`BuildFromSelection_005dd18b`) takes the selection's
//!   object; its layouts, the move's and its route's (`crate::cluster_paths`), use that object
//!   for as long as the group lasts, with the facing the last move gave it.
//!
//! Only a wedge's arms change in an object (`EEFWedge::LayoutPositions` 004d8079 scales and
//! divides them back in place), so they drift for every group sharing it. The centre each
//! layout sets is set again before every use, so it is not kept.
//!
//! The objects are saved; the original's checksum reads none of them, nor does the port's. An
//! object no group holds is freed when the next one is made: the references are counted
//! afresh then rather than kept, so a loaded game frees the same ones.

use crate::world::PLAYER_COUNT_MAX;

/// The most objects at once: each player's selection and saved groups, and every active
/// group, hold one each at most.
pub const OBJECTS_MAX: usize = 2048;
/// A player's saved groups (`player+0x964`, twenty).
pub const SAVED_GROUPS: usize = 20;
/// No object yet: the holder's own short line, made when first used.
pub const NO_OBJECT: u16 = u16::MAX;
/// No saved group the selection came from (`+0x3c` null).
pub const NO_SAVED_GROUP: u8 = u8::MAX;
/// `Action::GroupFormation`'s message for the group the selection still comes from **[port]**:
/// after changes that the original makes without forgetting it (a select group's adds, an
/// emptied selection), which reach the world as adds and removals that do.
pub const STILL_FROM: u8 = 0;
/// A free entry's formation.
const FREE: u8 = u8::MAX;
/// The most formation types (`CreateFormation_004d7cfc` 0 to 7).
const FORMATIONS: u8 = 8;

const _: () = assert!(
    PLAYER_COUNT_MAX * (1 + SAVED_GROUPS) + crate::active_groups::GROUPS_MAX < OBJECTS_MAX,
    "room for every holder's own"
);
const _: () = assert!(OBJECTS_MAX < NO_OBJECT as usize, "an index fits below the mark");

/// One formation object: its type (`CreateFormation_004d7cfc`'s argument), a wedge's arms
/// (`EEFWedge+0x60`, `+0x64`, `+0x6c`, `+0x70`), and the facing the last move turned it to
/// (`SetOrientationYPR` in `IssueMoveGoals_005db641`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Object {
    pub(crate) formation: u8,
    pub(crate) arms: [f32; 4],
    pub(crate) yaw: f32,
}

impl Object {
    const UNUSED: Object = Object { formation: FREE, arms: [0.0; 4], yaw: 0.0 };

    /// A fresh object of `formation` as its constructor makes it: a wedge's arms from its
    /// shape, facing 0 (a default transformation).
    fn made(formation: u8) -> Object {
        assert!(formation < FORMATIONS, "one of the eight");
        let arms = if matches!(formation, 4 | 5) {
            let (left, right) = crate::group_move::wedge_arms(formation);
            [left[0], left[1], right[0], right[1]]
        } else {
            [0.0; 4]
        };
        let object = Object { formation, arms, yaw: 0.0 };
        assert!(object.arms.iter().all(|a| a.is_finite()), "finite arms");
        object
    }

    /// Whether the entry holds an object.
    pub(crate) fn used(&self) -> bool {
        self.formation != FREE
    }
}

/// The objects and their holders.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Objects {
    pub(crate) objects: [Object; OBJECTS_MAX],
    /// Each player's selection's object.
    pub(crate) selection: [u16; PLAYER_COUNT_MAX],
    /// Each player's saved groups' objects.
    pub(crate) saved: [[u16; SAVED_GROUPS]; PLAYER_COUNT_MAX],
    /// The saved group each player's selection came from last (`EESelectedGroup+0x3c`).
    pub(crate) last_saved: [u8; PLAYER_COUNT_MAX],
    /// Each active group's object (a slot of `crate::active_groups`).
    pub(crate) groups: [u16; crate::active_groups::GROUPS_MAX],
}

impl Objects {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub const EMPTY: Objects = Objects {
        objects: [Object::UNUSED; OBJECTS_MAX],
        selection: [NO_OBJECT; PLAYER_COUNT_MAX],
        saved: [[NO_OBJECT; SAVED_GROUPS]; PLAYER_COUNT_MAX],
        last_saved: [NO_SAVED_GROUP; PLAYER_COUNT_MAX],
        groups: [NO_OBJECT; crate::active_groups::GROUPS_MAX],
    };

    /// Every holder's reference, `NO_OBJECT` for none.
    fn holders(&self) -> impl Iterator<Item = u16> + '_ {
        let saved = self.saved.iter().flatten().copied();
        self.selection.iter().copied().chain(saved).chain(self.groups.iter().copied())
    }

    /// A fresh object of `formation`: the entries no holder names are freed first, then the
    /// first free one is taken.
    fn make(&mut self, formation: u8) -> u16 {
        assert!(formation < FORMATIONS, "one of the eight");
        let mut held = [false; OBJECTS_MAX];
        for object in self.holders().filter(|o| *o != NO_OBJECT) {
            held[usize::from(object)] = true;
        }
        for (object, held) in self.objects.iter_mut().zip(held) {
            if !held {
                *object = Object::UNUSED;
            }
        }
        let free = self.objects.iter().position(|o| !o.used()).expect("room by the bound");
        assert!(held.iter().filter(|h| **h).count() < OBJECTS_MAX, "a free entry by the bound");
        self.objects[free] = Object::made(formation);
        assert!(self.objects[free].used(), "made");
        u16::try_from(free).expect("an index below the mark")
    }

    /// A fresh short line for a new active group that takes no selection's object: an
    /// `EEGroup` is made with its own (`EEGroup::EEGroup` 005f61a4), as a trigger's group is
    /// (`EEActiveGroup::EEActiveGroup` 005db37c in `ObjectToObject_005b32cb`).
    pub(crate) fn own_line(&mut self) -> u16 {
        let object = self.make(0);
        assert!(self.objects[usize::from(object)].used(), "a live object");
        assert_eq!(self.objects[usize::from(object)].formation, 0, "a short line");
        object
    }

    /// Player `player`'s selection's object, its own short line made when it has none yet.
    pub(crate) fn of_selection(&mut self, player: usize) -> u16 {
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        if self.selection[player] == NO_OBJECT {
            self.selection[player] = self.make(0);
        }
        let object = self.selection[player];
        assert!(self.objects[usize::from(object)].used(), "a live object");
        object
    }

    /// Change formation (0x78, 004b49bc): a fresh object of `formation` for the selection and
    /// for the saved group it came from.
    pub(crate) fn change(&mut self, player: usize, formation: u8) {
        assert!(formation < FORMATIONS, "one of the eight");
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        let object = self.make(formation);
        self.selection[player] = object;
        if let Some(saved) = self.saved[player].get_mut(usize::from(self.last_saved[player])) {
            *saved = object;
        }
        assert_eq!(self.objects[usize::from(object)].formation, formation, "the type asked");
        assert_eq!(self.selection[player], object, "the selection holds it");
    }

    /// Create group (0x83, `FUN_005f9097`) on saved group `group`, the selection not empty:
    /// the group takes the selection's object.
    pub(crate) fn create_saved(&mut self, player: usize, group: usize) {
        assert!(group < SAVED_GROUPS, "one of the twenty");
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        let object = self.of_selection(player);
        self.saved[player][group] = object;
        self.last_saved[player] = u8::try_from(group).expect("below twenty");
        assert_eq!(self.saved[player][group], self.selection[player], "shared");
    }

    /// Select group (0x84, `FUN_005f93b0`) on saved group `group`: the selection takes the
    /// group's object, its own short line made when it has none yet.
    pub(crate) fn select_saved(&mut self, player: usize, group: usize) {
        assert!(group < SAVED_GROUPS, "one of the twenty");
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        if self.saved[player][group] == NO_OBJECT {
            self.saved[player][group] = self.make(0);
        }
        self.selection[player] = self.saved[player][group];
        self.last_saved[player] = u8::try_from(group).expect("below twenty");
        assert_eq!(self.saved[player][group], self.selection[player], "shared");
        assert!(self.objects[usize::from(self.selection[player])].used(), "a live object");
    }

    /// `player`'s selection forgets the saved group it came from (`+0x3c` null).
    pub(crate) fn forget_saved(&mut self, player: usize) {
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        self.last_saved[player] = NO_SAVED_GROUP;
        assert_eq!(self.last_saved[player], NO_SAVED_GROUP, "none");
    }

    /// The object a move of `player` in `formation` lays out with: the selection's, made
    /// afresh as change formation makes it when `fresh` (a move decoded after 0x78 before the
    /// world applied 0x78 itself) or when the selection's is of another type (the port's own
    /// moves, which carry the type).
    pub(crate) fn take(&mut self, player: usize, formation: u8, fresh: bool) -> u16 {
        assert!(formation < FORMATIONS, "one of the eight");
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        let object = self.of_selection(player);
        if fresh || self.objects[usize::from(object)].formation != formation {
            self.change(player, formation);
        }
        let object = self.selection[player];
        assert_eq!(self.objects[usize::from(object)].formation, formation, "the move's");
        object
    }

    /// Whether every holder names a live object and every object is a formation with finite
    /// arms and facing (a loaded game's test).
    pub(crate) fn valid(&self) -> bool {
        let objects = self.objects.iter().all(|o| {
            let finite = o.arms.iter().all(|a| a.is_finite()) && o.yaw.is_finite();
            *o == Object::UNUSED || (o.formation < FORMATIONS && finite)
        });
        let holders = self
            .holders()
            .all(|o| o == NO_OBJECT || self.objects.get(usize::from(o)).is_some_and(Object::used));
        let last = self.last_saved.iter().all(|g| *g == NO_SAVED_GROUP || usize::from(*g) < 20);
        objects && holders && last
    }
}

impl crate::world::World<'_> {
    /// A player's groups' formations from its record (`EEGroup::Load` 005f667d): the selected
    /// group's and the saved groups' types, and the saved group the selection came from
    /// (`EESelectedGroup::Load` 005f94b3). A type past 7 leaves the group the short line its
    /// constructor gave it; one is made only for another type, as a holder without an object
    /// takes a short line when it is first used.
    pub(crate) fn restore_group_formations(
        &mut self,
        player: u8,
        (selected, last): (u32, u32),
        saved: &[u32; SAVED_GROUPS],
    ) {
        let at = usize::from(player);
        assert!(at < PLAYER_COUNT_MAX, "a player slot");
        let objects = &mut self.moves.formations;
        let typed = |word: u32| u8::try_from(word).ok().filter(|f| (1..FORMATIONS).contains(f));
        if let Some(formation) = typed(selected) {
            objects.selection[at] = objects.make(formation);
        }
        for (group, word) in saved.iter().enumerate() {
            if let Some(formation) = typed(*word) {
                objects.saved[at][group] = objects.make(formation);
            }
        }
        if let Some(last) = u8::try_from(last).ok().filter(|g| usize::from(*g) < SAVED_GROUPS) {
            objects.last_saved[at] = last;
        }
        assert!(objects.valid(), "live objects");
    }

    /// `player`'s groups' formation types as its record keeps them (`EEGroup::Save` 005f6fea):
    /// the selected group's, then the saved groups'; and the saved group the selection came
    /// from, `u32::MAX` for none (`EESelectedGroup::Save` 005f9583). A group with no object yet
    /// is a short line (0).
    pub fn group_formations(&self, player: u8) -> ([u32; 1 + SAVED_GROUPS], u32) {
        let at = usize::from(player);
        assert!(at < PLAYER_COUNT_MAX, "a player slot");
        let objects = &self.moves.formations;
        let kind = |object: u16| {
            objects.objects.get(usize::from(object)).map_or(0, |o| u32::from(o.formation))
        };
        let mut kinds = [0u32; 1 + SAVED_GROUPS];
        kinds[0] = kind(objects.selection[at]);
        for (word, object) in kinds[1..].iter_mut().zip(&objects.saved[at]) {
            *word = kind(*object);
        }
        let last = objects.last_saved[at];
        assert!(kinds.iter().all(|k| *k < u32::from(FORMATIONS)), "live objects' types");
        (kinds, if last == NO_SAVED_GROUP { u32::MAX } else { u32::from(last) })
    }

    /// The saved group `player`'s selection still comes from, [`NO_SAVED_GROUP`] for none.
    pub fn selection_group(&self, player: u8) -> u8 {
        let group = self.moves.formations.last_saved[usize::from(player)];
        assert!(group == NO_SAVED_GROUP || usize::from(group) < SAVED_GROUPS, "one of them");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        group
    }

    /// Whether unit `id` stays in a saved group of `player` through the upkeep's sweep
    /// (`EESavedGroup::RemoveInvalidUnits` 005f912f): not deleted (`+0x2b`), with hit points
    /// (`+0x3c`), and still the player's (`+0x18`). A unit held off the map stays.
    pub fn stays_in_saved_group(&self, player: u8, id: u32) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let stays = self.path_point(id).is_some()
            || self.look_up(id).is_some_and(|u| u.hit_points > 0 && u.owner == player);
        assert!(!stays || self.look_up(id).is_none_or(|u| !u.deleted), "in the world");
        stays
    }

    /// `Action::GroupFormation` from `player`: change formation (0x78) to type `value`,
    /// create (0x83) or select (0x84) saved group `value`, or still come from it
    /// ([`STILL_FROM`]). Anything else, a type past 7 or a
    /// group past the twenty, changes nothing, as the decoder never sends them.
    pub(crate) fn order_group_formation(&mut self, player: u8, message: u8, value: u8) {
        let player = usize::from(player);
        if player >= PLAYER_COUNT_MAX {
            return;
        }
        // Select group empties the selection first (`FUN_005f652a` clears it), which the
        // decoder sends this action in place of every unit's removal for; its adds follow.
        if message == 0x84 && usize::from(value) < SAVED_GROUPS {
            self.clear_selection(u8::try_from(player).expect("a slot"));
            assert!(self.moves.selected.of(player).is_empty(), "emptied");
        }
        // Create group sorts the selection it copies (`SaveSelectionAsGroup_005f9097`).
        if message == 0x83 && usize::from(value) < SAVED_GROUPS {
            self.sort_if_dirty(u8::try_from(player).expect("a slot"));
        }
        let objects = &mut self.moves.formations;
        match message {
            0x78 if value < FORMATIONS => objects.change(player, value),
            0x83 if usize::from(value) < SAVED_GROUPS => objects.create_saved(player, value.into()),
            0x84 if usize::from(value) < SAVED_GROUPS => objects.select_saved(player, value.into()),
            STILL_FROM if usize::from(value) < SAVED_GROUPS => objects.last_saved[player] = value,
            _ => {}
        }
        assert!(player < PLAYER_COUNT_MAX, "a player's");
        assert!(
            self.moves.formations.selection[player] == NO_OBJECT || {
                let object = self.moves.formations.selection[player];
                self.moves.formations.objects[usize::from(object)].used()
            }
        );
    }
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
    use super::*;

    /// Change formation reaches the saved group the selection came from (004b49bc), create
    /// shares the selection's object with the group and select brings it back (`FUN_005f652a`),
    /// and an object nobody holds is freed for the next.
    #[test]
    fn saved_groups_share_and_bring_back_their_objects() {
        let mut objects = Objects::EMPTY;
        let wedge = objects.take(1, 4, false);
        objects.objects[usize::from(wedge)].arms[0] = 0.25;
        objects.create_saved(1, 3);
        assert_eq!(objects.saved[1][3], wedge, "the group holds the selection's wedge");
        objects.change(1, 0);
        let line = objects.selection[1];
        assert_eq!(objects.saved[1][3], line, "the group came last: it changes too");
        objects.select_saved(1, 5);
        // Nobody held the drifted wedge, so its entry was freed and holds group 5's line.
        assert_eq!(objects.saved[1][5], wedge, "the freed entry taken again");
        assert_eq!(objects.objects[usize::from(wedge)].formation, 0, "now a line");
        objects.change(1, 4);
        assert_eq!(objects.saved[1][3], line, "another group came last");
        objects.select_saved(1, 3);
        assert_eq!(objects.selection[1], line, "group 3's line comes back");
        assert!(objects.valid(), "consistent");
    }

    /// A record's formation types come back as written: the selection a wedge, group 4 a
    /// column, "none" (8) and the rest short lines, and the group the selection came from.
    #[test]
    fn a_records_formations_round_trip() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        assert_eq!(world.group_formations(1), ([0; 1 + SAVED_GROUPS], u32::MAX), "fresh");
        let mut saved = [0u32; SAVED_GROUPS];
        (saved[4], saved[5]) = (2, 8);
        world.restore_group_formations(1, (4, 4), &saved);
        let (kinds, last) = world.group_formations(1);
        assert_eq!((kinds[0], kinds[5], kinds[6], last), (4, 2, 0, 4));
        assert_eq!(world.group_formations(2).0, [0; 1 + SAVED_GROUPS], "another's own");
    }

    /// A move in the selection's own type keeps its object, and with it a wedge's drifted
    /// arms; another type, or a fresh mark, makes a new one.
    #[test]
    fn a_move_keeps_the_selections_object() {
        let mut objects = Objects::EMPTY;
        let first = objects.take(2, 5, false);
        objects.objects[usize::from(first)].arms[1] = -0.5;
        assert_eq!(objects.take(2, 5, false), first, "the same object");
        assert_eq!(objects.objects[usize::from(first)].arms[1], -0.5, "its arms kept");
        let fresh = objects.take(2, 5, true);
        assert_ne!(objects.objects[usize::from(fresh)].arms[1], -0.5, "made anew");
        let line = objects.take(2, 0, false);
        assert_eq!(objects.objects[usize::from(line)].formation, 0, "a line");
    }

    /// Seeded orders of three players (change formation, create and select a saved group, and
    /// moves in a type) with wedge arms drifted by hand: every holder names a live object
    /// throughout; after an order that makes an object, the objects in use are those some holder
    /// names and the two at most the order let go (the rest freed, as `make` counts afresh); change formation
    /// leaves the selection and the saved group it came from on one object of the type asked;
    /// create and select leave the selection and the group sharing one and name it the last.
    #[test]
    fn seeded_orders_keep_every_holder_on_a_live_object() {
        for seed in 0..10u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 1100);
            let mut objects = Objects::EMPTY;
            for step in 0..300 {
                let player = rng.below(3) as usize;
                let group = rng.below(SAVED_GROUPS as u32) as usize;
                let made = match rng.below(5) {
                    0 => {
                        let formation = rng.below(8) as u8;
                        objects.change(player, formation);
                        let object = objects.selection[player];
                        assert_eq!(objects.objects[usize::from(object)].formation, formation);
                        let last = usize::from(objects.last_saved[player]);
                        if last < SAVED_GROUPS {
                            assert_eq!(objects.saved[player][last], object, "seed {seed}");
                        }
                        true
                    }
                    1 => {
                        objects.create_saved(player, group);
                        assert_eq!(objects.saved[player][group], objects.selection[player]);
                        assert_eq!(usize::from(objects.last_saved[player]), group);
                        false
                    }
                    2 => {
                        let had = objects.saved[player][group] == NO_OBJECT;
                        objects.select_saved(player, group);
                        assert_eq!(objects.saved[player][group], objects.selection[player]);
                        assert_eq!(usize::from(objects.last_saved[player]), group);
                        had
                    }
                    3 => {
                        let formation = rng.below(8) as u8;
                        let before = objects.selection[player];
                        let fresh = rng.below(2) == 0;
                        let object = objects.take(player, formation, fresh);
                        assert_eq!(objects.objects[usize::from(object)].formation, formation);
                        assert!(
                            fresh || before == NO_OBJECT || before == object || {
                                // Another type made a fresh one.
                                objects.objects[usize::from(object)].formation == formation
                            }
                        );
                        true
                    }
                    _ => {
                        let object = objects.of_selection(player);
                        let arms = &mut objects.objects[usize::from(object)].arms;
                        arms[rng.below(4) as usize] = rng.float(-2.0, 2.0);
                        false
                    }
                };
                assert!(objects.valid(), "seed {seed} step {step}");
                if made {
                    let mut held: std::vec::Vec<u16> =
                        objects.holders().filter(|o| *o != NO_OBJECT).collect();
                    held.sort_unstable();
                    held.dedup();
                    let used = objects.objects.iter().filter(|o| o.used()).count();
                    assert!(used >= held.len(), "seed {seed} step {step}: every holder's live");
                    // `make` freed what nobody held; the order then dropped at most the
                    // selection's and the saved group's, freed by the next one.
                    assert!(used <= held.len() + 2, "seed {seed} step {step}: {used} used");
                }
            }
        }
    }
}

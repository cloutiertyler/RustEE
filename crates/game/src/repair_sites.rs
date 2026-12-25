//! Each player's repair sites (`EEPlayer+0x8a4`, a unit vector with its own find, saved with the
//! player): the unfinished wall pieces a person's citizen moves on to after finishing one
//! (`notes/citizens.md` 6.7, `notes/players.md` 9.7).
//!
//! Read from the disassembly, since Ghidra drops the `this` of every call that touches it: the
//! list is filled only by `AddRepairSite_005553f2` (append once, with a reference), which two
//! places call:
//!
//! - the wall builder `EEBuildWall_00629ddb` (from `EEMBuildWall::Execute` 004b420a), for each
//!   piece it lays as a foundation (one hit point) whose class is a wall (`+0x612`) and not a
//!   guard tower (`+0x61e`), on the piece's owner (`unit+0x18`, at 0062a031);
//! - `EEPlayer::ReplaceUnitsInGroups` (00558fa5), for a replacement that is a wall and
//!   unfinished (`+0x340` clear).
//!
//! It is emptied of a unit only by `RemoveRepairSite_00559fa6` (`SetEraseIfContains_0055ceef`:
//! find, then erase, which keeps the others' order), from `EEPlayer::OnUnitGained` (00555ce7)
//! for any wall, so a piece leaves when it is finished (`SetConstructionFinished_005eff65`
//! calls it), and from `EEPlayer::OnUnitKilled` (0055c397) for a wall that dies unfinished.
//! `EEPlayer::NearestRepairSite_00556490` reads it.
//!
//! The port's own wall laying (`computer::walls`, standing in for `EEMBuildWall`) lays its
//! pieces through build orders, which add them here as the wall builder does. A unit that
//! changes hands leaves its first owner's list as the original's old unit does when it is
//! killed. The replacement joins at the tick's end: `EEPhysics::ApplyUnitReplacements_00547025`
//! runs slot 39 (`ReplaceUnitsInGroups`, the computer's override 0043d7cc ends in it) on every
//! player from slot 1 to the player count (`DAT_009183cc`) with every pair, and each adds a new
//! unit that is a wall and unfinished to its *own* list (`mov ecx, edi` at 005590d6, `edi` the
//! player): every player's list, not only the new owner's ([`World::list_replacement`]).
//! **[port: the old unit stays on the lists of the players other than its owner, dead, where
//! `NearestRepairSite` still measures it; the port finds no unit by a replaced id and passes it
//! over.]**

use crate::world::{PLAYER_COUNT_MAX, World};

/// Sites all players' lists hold together at most **[port: each of the original's vectors is
/// unbounded]**: a computer player lays one line of at most 41 pieces at a time
/// (`computer::walls`), and a person's wall order a piece a tile of its line
/// (`crate::wall_orders`); and an unfinished piece a tech rebuilds joins every player's list
/// ([`World::list_replacement`]) and, once finished, leaves its owner's alone, so with eight
/// players each keeps seven places for good. The lists share one pool, each player's entries in
/// its own order. A recorded game held 229, and one of an hour with eight computers 103.
pub const REPAIR_SITES_MAX: usize = 8192;
/// The squared tile distance a repair site must be under (`local_8 = 100` in 00556490).
const NEAREST_SQUARED_MAX: i64 = 100;
/// The walls' unit set (class `+0x612`, `notes/world.md` 3.3).
pub(crate) const WALL_SET: i32 = 9;
/// Guard towers, which are wall pieces the wall builder does not list (class `+0x61e`, set by
/// `EEUnitClass::EEUnitClass` 0061c35b for objects 47 and 461 to 466).
pub(crate) const GUARD_TOWERS: [u16; 7] = [47, 461, 462, 463, 464, 465, 466];

const _: () = assert!(REPAIR_SITES_MAX >= 2 * 41 && REPAIR_SITES_MAX < u16::MAX as usize);
const _: () = assert!(NEAREST_SQUARED_MAX == 10 * 10);

/// Every player's repair sites: owner and unit id pairs, each player's in the order they were
/// added (an erase keeps the rest in order, so filtering by owner gives each player's vector).
/// It lies in the world's tables (`crate::world_tables`) and is no `Copy`: 40 KB passed by value
/// would go through the stack of whoever makes, saves or loads a world.
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(Clone))]
pub struct RepairSites {
    pub(crate) owners: [u8; REPAIR_SITES_MAX],
    pub(crate) ids: [u32; REPAIR_SITES_MAX],
    pub(crate) count: u16,
}

impl RepairSites {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub const EMPTY: RepairSites =
        RepairSites { owners: [0; REPAIR_SITES_MAX], ids: [0; REPAIR_SITES_MAX], count: 0 };

    /// Forgets every site, in place.
    pub(crate) fn clear(&mut self) {
        self.owners.fill(0);
        self.ids.fill(0);
        self.count = 0;
        assert_eq!(self.entries().count(), 0, "none left");
    }

    /// Holds `entries`, a save's, in place of its own; they are at most [`REPAIR_SITES_MAX`].
    pub(crate) fn refill(&mut self, entries: impl Iterator<Item = (u8, u32)>) {
        self.clear();
        for (owner, id) in entries {
            let at = usize::from(self.count);
            assert!(at < REPAIR_SITES_MAX, "the load's edge counted them");
            (self.owners[at], self.ids[at]) = (owner, id);
            self.count += 1;
        }
        assert!(self.valid(), "the load's edge checked them");
    }

    /// Every entry, owner and id, in the order they were added.
    pub fn entries(&self) -> impl Iterator<Item = (u8, u32)> + '_ {
        let count = usize::from(self.count);
        assert!(count <= self.owners.len(), "a count within the list");
        assert!(count <= REPAIR_SITES_MAX);
        self.owners[..count].iter().copied().zip(self.ids[..count].iter().copied())
    }

    /// `player`'s sites, in the order they were added.
    pub fn listed(&self, player: u8) -> impl Iterator<Item = u32> + '_ {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.entries().filter(move |(owner, _)| *owner == player).map(|(_, id)| id)
    }

    /// `AddRepairSite_005553f2`: appends `id` to `player`'s list unless it holds it already (the
    /// find `FUN_00664fda`). The game stops when the pool is full.
    pub(crate) fn add(&mut self, player: u8, id: u32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let held = self.listed(player).any(|s| s == id);
        if held {
            return;
        }
        let at = crate::room::place("repair sites", usize::from(self.count), REPAIR_SITES_MAX);
        (self.owners[at], self.ids[at]) = (player, id);
        self.count += 1;
        assert!(self.listed(player).last() == Some(id), "appended at the end");
    }

    /// `RemoveRepairSite_00559fa6`: erases `id` from `player`'s list when it holds it, the later
    /// sites moving down in order (the vector's erase). Returns whether it was held.
    pub(crate) fn remove(&mut self, player: u8, id: u32) -> bool {
        assert!(usize::from(self.count) <= REPAIR_SITES_MAX, "a count within the list");
        let count = usize::from(self.count);
        let Some(at) = self.entries().position(|entry| entry == (player, id)) else {
            return false;
        };
        self.owners.copy_within(at + 1..count, at);
        self.ids.copy_within(at + 1..count, at);
        self.count -= 1;
        (self.owners[count - 1], self.ids[count - 1]) = (0, 0);
        assert!(!self.listed(player).any(|s| s == id), "held once at most");
        true
    }

    /// Whether a loaded pool is one play makes: players in the game's slots, and no player
    /// holding an id twice.
    pub(crate) fn valid(&self) -> bool {
        let count = usize::from(self.count);
        if count > REPAIR_SITES_MAX {
            return false;
        }
        let entries = |end: usize| self.owners[..end].iter().zip(&self.ids[..end]);
        let unique = (0..count).all(|at| {
            let entry = (&self.owners[at], &self.ids[at]);
            entries(at).all(|other| other != entry)
        });
        let slots = self.owners[..count].iter().all(|o| usize::from(*o) < PLAYER_COUNT_MAX);
        unique && slots
    }
}

impl World<'_> {
    /// The player's repair sites, in the order they were added.
    pub fn repair_sites(&self, player: u8) -> impl Iterator<Item = u32> + '_ {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.repair_sites.listed(player)
    }

    /// Whether a class is listed when it is laid as a foundation: a wall, not a guard tower.
    pub(crate) fn listed_as_repair_site(&self, class: u16) -> bool {
        let listed = self.rules.catalog.in_set(WALL_SET, class) && !GUARD_TOWERS.contains(&class);
        assert!(!listed || !GUARD_TOWERS.contains(&class), "towers are passed over");
        listed
    }

    /// Player `player`'s repair sites as a saved game lists them (`EEPlayer::Load` step 19, the
    /// ids `EEPlayer::Save` 0055aaa8 writes from `+0x8ac`), in their order; an id the world has
    /// no unit for is passed over, as the load's look-up finds none (0055a091). A list may name
    /// other players' walls, which a tech rebuilt unfinished ([`World::list_replacement`]), and
    /// finished ones, since a piece leaves its owner's list alone: `NearestRepairSite` (00556490)
    /// asks neither, so a citizen goes on to an ally's.
    pub(crate) fn restore_repair_sites(&mut self, player: u8, ids: impl Iterator<Item = u32>) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        for id in ids {
            if self.unit(id).is_some() {
                self.repair_sites.add(player, id);
            }
        }
        assert!(self.repair_sites.valid(), "a pool play could make");
    }

    /// The wall builder's step for a piece laid as a foundation at `index` (`EEBuildWall_00629ddb`
    /// at 0062a018): a wall that is no guard tower goes on its owner's list.
    pub(crate) fn note_wall_foundation(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "a piece just laid");
        if unit.foundation && self.listed_as_repair_site(unit.class) {
            self.repair_sites.add(unit.owner, unit.id);
        }
    }

    /// What `OnUnitGained` (00555ce7) and `OnUnitKilled` (0055c397) do to the list for the unit
    /// at `index`: a wall leaves its owner's list when it is gained (finished), or when it dies
    /// unfinished. Any unit may be passed: one that is no wall (`class+0x612`) is left where it
    /// is, as both ask for a wall first.
    pub(crate) fn drop_repair_site(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "a player slot");
        if self.rules.catalog.in_set(WALL_SET, unit.class) {
            self.repair_sites.remove(unit.owner, unit.id);
            assert!(!self.repair_sites(unit.owner).any(|s| s == unit.id), "a wall is off it");
        }
    }

    /// A unit at `index` about to go from its owner to another: it leaves the first owner's
    /// list (the old unit's `OnUnitKilled`). The replacement joins the lists at the tick's end
    /// ([`World::list_replacement`]).
    pub(crate) fn hand_over_repair_site(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "a player slot");
        if !self.rules.catalog.in_set(WALL_SET, unit.class) {
            return;
        }
        self.repair_sites.remove(unit.owner, unit.id);
        assert!(!self.repair_sites(unit.owner).any(|s| s == unit.id), "gone from its owner's");
    }

    /// `ReplaceUnitsInGroups` (00558fa5, at 005590c7) for the replacement `new` of a swap, on
    /// every player from slot 1 up (`ApplyUnitReplacements_00547025`): a wall (`class+0x612`,
    /// guard towers included) still unfinished (`+0x340` clear) is added to each player's own
    /// list, once. Returns the lists it joined.
    pub(crate) fn list_replacement(&mut self, new: u32) -> u8 {
        let Some(unit) = self.unit(new).copied() else { return 0 };
        if !unit.foundation || !self.rules.catalog.in_set(WALL_SET, unit.class) {
            return 0;
        }
        let count = self.player_count();
        for player in 1..count {
            self.repair_sites.add(player, new);
        }
        let joined = count - 1;
        assert!(usize::from(joined) < PLAYER_COUNT_MAX, "players but the world's");
        assert!(
            (1..count).all(|p| self.repair_sites(p).any(|s| s == new)),
            "on every player's list"
        );
        joined
    }

    /// `EEPlayer::NearestRepairSite_00556490` on `player`'s list from `tile` (the citizen's
    /// `+0x1c/+0x20`): the site whose tile (a building's footprint corner) is nearest by squared
    /// integer distance (`FUN_00409914`), under 100; the first of equals. Ids no longer found
    /// are passed over **[port: the original's list never holds one]**.
    pub(crate) fn nearest_repair_site(&self, player: u8, tile: (u32, u32)) -> Option<u32> {
        let mut best = None;
        let mut nearest = NEAREST_SQUARED_MAX;
        for id in self.repair_sites(player) {
            let Some(site) = self.unit(id) else { continue };
            let ((x, y), _) = self.footprint(site);
            let (dx, dy) = (i64::from(x) - i64::from(tile.0), i64::from(y) - i64::from(tile.1));
            let distance = dx * dx + dy * dy;
            if distance < nearest {
                best = Some(id);
                nearest = distance;
            }
        }
        assert!(nearest <= NEAREST_SQUARED_MAX);
        assert!(best.is_none() || nearest < NEAREST_SQUARED_MAX, "under 100 when found");
        best
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// The list keeps the order of adding, holds a unit once, and erasing keeps the rest in
    /// order (`AddRepairSite_005553f2`, `SetEraseIfContains_0055ceef`).
    #[test]
    fn the_list_adds_once_and_erases_in_order() {
        let mut sites = RepairSites::EMPTY;
        for (player, id) in [(1, 5), (2, 6), (1, 7), (1, 5), (1, 9), (2, 5)] {
            sites.add(player, id);
        }
        let listed = |sites: &RepairSites, player| std::vec::Vec::from_iter(sites.listed(player));
        assert_eq!(listed(&sites, 1), [5, 7, 9]);
        assert_eq!(listed(&sites, 2), [6, 5], "each player's own");
        assert!(sites.remove(1, 7));
        assert!(!sites.remove(1, 7), "held no more");
        assert!(sites.remove(1, 5));
        assert_eq!(listed(&sites, 1), [9]);
        assert_eq!(listed(&sites, 2), [6, 5], "another's untouched");
        assert!(sites.valid());
    }

    /// Unfinished pieces rebuilt with eight players until the pool is full: each is on every
    /// list, a site one holds already still adds nothing, a site gone makes room for another, and
    /// one site more stops the game.
    #[test]
    #[should_panic(expected = "the repair sites are full: 8192, 8192 fit")]
    fn eight_players_fill_the_pool() {
        let mut sites = std::boxed::Box::new(RepairSites::EMPTY);
        let pieces = u32::try_from(REPAIR_SITES_MAX / 8).unwrap();
        for id in 0..pieces {
            (1..=8).for_each(|player| sites.add(player, id));
        }
        assert_eq!(usize::from(sites.count), REPAIR_SITES_MAX, "none left out");
        for player in 1..=8 {
            assert!(sites.listed(player).eq(0..pieces), "each on every list, in order");
        }
        let full = sites.clone();
        sites.add(3, 0);
        assert_eq!(sites, full, "held already");
        assert!(sites.remove(5, 0), "a site finished");
        sites.add(3, pieces);
        assert_eq!(sites.listed(3).last(), Some(pieces), "room again");
        assert_eq!(usize::from(sites.count), REPAIR_SITES_MAX);
        assert!(sites.valid());
        sites.add(4, pieces);
    }

    /// An unfinished wall piece given away in play (`ChangeUnitOwner_00638670`) leaves its
    /// owner's list at once, as the old unit's kill takes it out, and at the tick's end its
    /// replacement joins the list of every player from slot 1 up, the first owner's and a
    /// bystander's too (`ApplyUnitReplacements_00547025` runs `ReplaceUnitsInGroups` 00558fa5
    /// on each, which adds to its own list), but not the world's. A finished piece joins none.
    #[test]
    fn a_wall_given_away_joins_every_players_list() {
        const WALL: u16 = 1;
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 4;
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[WALL_SET as usize][0] |= 1 << WALL;
        fixture.sets = sets;
        let mut world = fixture.world(2);
        let piece = world.spawn(1, WALL, 3.5, 3.5, Some(1)).unwrap();
        let finished = world.spawn(1, WALL, 6.5, 3.5, None).unwrap();
        let at = world.index_of(piece).unwrap();
        world.unit_mut(at).foundation = true;
        world.note_wall_foundation(at);
        let listed = |world: &World<'_>, p| std::vec::Vec::from_iter(world.repair_sites(p));
        assert_eq!(listed(&world, 1), [piece]);
        world.added.ticking = true;
        world.set_owner(at, 2);
        let new = world.units()[crate::map::index(at)].id;
        assert_ne!(new, piece, "the new owner's id");
        assert!((0..4).all(|p| listed(&world, p).is_empty()), "none until the tick's end");
        world.apply_unit_swaps();
        for player in 1..4 {
            assert_eq!(listed(&world, player), [new], "player {player}'s own list");
        }
        assert!(listed(&world, 0).is_empty(), "not the world's");
        world.set_owner(world.index_of(finished).unwrap(), 3);
        world.apply_unit_swaps();
        assert!((1..4).all(|p| listed(&world, p) == [new]), "a finished piece joins none");
    }

    /// A finished wall leaves its owner's list, and no other unit does (00555ce7 asks for
    /// `class+0x612` before 00559fa6), should a file name one.
    #[test]
    fn a_wall_alone_is_dropped() {
        const WALL: u16 = 1;
        let mut fixture = crate::world::tests::Fixture::new();
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[WALL_SET as usize][0] |= 1 << WALL;
        fixture.sets = sets;
        let mut world = fixture.world(2);
        let wall = world.spawn(1, WALL, 9.5, 3.5, None).unwrap();
        let other = world.spawn(1, 2, 6.5, 3.5, None).unwrap();
        world.restore_repair_sites(1, [other, wall].into_iter());
        for id in [other, wall] {
            let index = world.index_of(id).unwrap();
            world.drop_repair_site(index);
        }
        assert!(world.repair_sites(1).eq([other]), "the wall gone, the other left");
    }

    /// A saved game's list is taken as it is but for units gone: an ally's walls, finished ones
    /// among them, stay on it in the file's order, and the nearest is the citizen's next site
    /// (00556490 asks nothing of a site but its tile). NeoEE's player 2 went on to player 1's
    /// wall so (a user's game saved at tick 142,597), where the port's citizen went Idle.
    #[test]
    fn a_loaded_list_keeps_an_allys_walls() {
        const WALL: u16 = 1;
        let mut fixture = crate::world::tests::Fixture::new();
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[WALL_SET as usize][0] |= 1 << WALL;
        fixture.sets = sets;
        let mut world = fixture.world(2);
        let far = world.spawn(1, WALL, 9.5, 3.5, None).unwrap();
        let near = world.spawn(1, WALL, 6.5, 3.5, None).unwrap();
        let gone = 1 << 24 | 9999;
        world.restore_repair_sites(2, [far, gone, near].into_iter());
        assert!(world.repair_sites(2).eq([far, near]), "the file's order");
        assert_eq!(world.nearest_repair_site(2, (4, 3)), Some(near));
        assert_eq!(world.nearest_repair_site(1, (4, 3)), None, "each player's own list");
    }
}

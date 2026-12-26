//! The resource manager's gatherer lists (`EECPResourceManager` `+0xa4`, seven deques of 20
//! bytes) and its food lists (`+0x84` the hunts, `+0x94` the fish), with the list upkeep that
//! moves citizens between them (`notes/computer_players.md` 3.2.2).
//!
//! List 0 holds the citizens and fishing boats nobody has set to work; list `t` (2 to 6) those
//! gathering resource `t`. A new citizen or fishing boat (unit class 6 or 22) goes to list 0
//! (`OnUnitCreated_0048b344` from `EEComputerPlayer::OnUnitCreated` 0043f7cd), the gather
//! order (`OrderGather_0048c81c`) moves it to its site's list, and every 15 s the idle return
//! (`ReturnIdleCitizensToWork_0048b705`) puts idle citizens back in list 0. A deque keeps its
//! order: the port keeps every list in one array of `(id, list)` entries in the order they
//! were appended, which leaves each list's own order as the deque's.
//!
//! The food lists are made at the resource manager's first update (`FUN_0048b778`): the
//! world's harmless animals (family 17, attack 0) with food left, sorted by squared distance to
//! the base (`StdSort_0048d5cd`), and the fish (family 18, attack 0), sorted only when a boat
//! looks for one (`FUN_0048bd93`). Every 15 s the entries gone or emptied are dropped (in
//! `Update_0048d263`).
//!
//! A Citizen or Female Citizen leaves every list at its death (`FUN_0048b2d5`); a fishing boat
//! is never taken out, so a sunk one counts among its resource's gatherers from then on, a bug
//! of the original's the port keeps ([`World::citizen_unlisted`]). A citizen converted away at
//! work keeps its place under its new self for good, another ([`World::replace_gatherers`]).
//!
//! Stand-ins, each marked: a unit replaced is followed at
//! the tick's swaps (`FUN_0048c760`). The lists are bounded ([`LISTED_MAX`], [`FOOD_SITES_MAX`])
//! where the original's grow **[port]**. The forests' list (`+0x74`) is `computer::forests`.

use super::centers::{object_tile, squared};
use super::{Computer, Computers};
use crate::world::World;

/// Citizens and fishing boats one player's lists hold (port-only bound).
pub const LISTED_MAX: usize = 2048;
/// Hunts and fish one player lists (port-only bound).
pub const FOOD_SITES_MAX: usize = 512;
/// The gatherer lists: unassigned, then one per stockpile slot (slot 1 is never used).
pub const LISTS: u8 = 7;
/// Words one player's lists save as: a header, two a listed unit, then the hunts and the fish.
const HEADER_WORDS: usize = 4;
pub const GATHERER_WORDS_MAX: usize = HEADER_WORDS + 2 * LISTED_MAX + 2 * FOOD_SITES_MAX;
/// The unit classes the lists take (`class+0x4b4`): citizens and fishing boats.
pub const CITIZEN_CLASS: i32 = 6;
pub const FISHING_BOAT_CLASS: i32 = 22;
/// The families (`class+0x4c4`) of the hunts and of the fish.
const ANIMAL_FAMILY: i32 = 17;
const FISH_FAMILY: i32 = 18;
/// Food's stockpile slot.
const FOOD: i32 = 2;
const _: () = assert!(FOOD_SITES_MAX <= u16::MAX as usize, "a count fits a half word");
/// [`LISTED_MAX`] as a count of units.
pub const LISTED_LIMIT: u32 = 2048;
const _: () = assert!(LISTED_MAX == LISTED_LIMIT as usize, "one bound");
const FOOD_SITES_LIMIT: u16 = 512;
const _: () = assert!(FOOD_SITES_MAX == FOOD_SITES_LIMIT as usize, "one bound");

/// One computer player's gatherer and food lists, and the resource manager's timers that go
/// with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gatherers {
    ids: [u32; LISTED_MAX],
    lists: [u8; LISTED_MAX],
    count: u16,
    hunts: [u32; FOOD_SITES_MAX],
    hunt_count: u16,
    fish: [u32; FOOD_SITES_MAX],
    fish_count: u16,
    /// The resource manager's first update has run (`+0x187`).
    pub built: bool,
    /// The player fishes (`EEComputerPlayer+0xefa`): set when the centers are picked on an
    /// island map with ten fish or more (`PickResourceCenters` 004307a7 with the count
    /// `CollectResourceCenterSites` 004312e3 makes of object 315).
    pub fishing: bool,
    /// When a fishing boat may next be asked for (`+0x16c`, 30 s apart).
    pub boat_ms: u32,
    /// When the idle return next runs (`+0x17c`, every 15 s).
    pub return_ms: u32,
    /// The forests by distance from the base (`+0x74`, `computer::forests`): derived, neither
    /// saved nor hashed.
    pub forests: super::forests::Forests,
}

impl Default for Gatherers {
    fn default() -> Gatherers {
        let gatherers = Gatherers {
            ids: [0; LISTED_MAX],
            lists: [0; LISTED_MAX],
            count: 0,
            hunts: [0; FOOD_SITES_MAX],
            hunt_count: 0,
            fish: [0; FOOD_SITES_MAX],
            fish_count: 0,
            built: false,
            fishing: false,
            boat_ms: 0,
            return_ms: 0,
            forests: super::forests::Forests::default(),
        };
        assert!(gatherers.count == 0, "nobody listed");
        assert!(!gatherers.built, "not built");
        gatherers
    }
}

impl Gatherers {
    /// What decides later play (`crate::world::fields`): the listed units, the hunts and the
    /// fish up to their counts, the timers and the marks, and the forests derived beside them.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Gatherers {
            ids,
            lists,
            count,
            hunts: _,
            hunt_count: _,
            fish: _,
            fish_count: _,
            built,
            fishing,
            boat_ms,
            return_ms,
            forests,
        } = self;
        let listed = usize::from(*count);
        assert!(listed <= LISTED_MAX, "bounded");
        assert!(!*fishing || ids.len() == lists.len(), "a list each");
        let units = (&ids[..listed], &lists[..listed]);
        (
            (built, fishing, boat_ms, return_ms),
            units,
            (self.hunts(), self.fish()),
            forests.decides(),
        )
    }

    /// How many list `list` holds (the deque's size).
    pub fn len(&self, list: u8) -> u32 {
        assert!(list < LISTS, "a list");
        let count = self.lists[..usize::from(self.count)].iter().filter(|l| **l == list).count();
        let count = u32::try_from(count).expect("bounded");
        assert!(count <= u32::from(self.count), "within the entries");
        count
    }

    /// The members of list `list`, from its front, into `out`; returns how many.
    pub fn members(&self, list: u8, out: &mut [u32; LISTED_MAX]) -> usize {
        assert!(list < LISTS, "a list");
        let mut found = 0;
        for (id, l) in self.ids.iter().zip(&self.lists).take(usize::from(self.count)) {
            if *l == list {
                out[found] = *id;
                found += 1;
            }
        }
        assert!(found <= usize::from(self.count), "within the entries");
        found
    }

    /// Takes `id` out of every list (`FUN_0048b662`).
    pub fn remove(&mut self, id: u32) {
        let count = usize::from(self.count);
        let mut kept = 0;
        for at in 0..count {
            if self.ids[at] != id {
                self.ids[kept] = self.ids[at];
                self.lists[kept] = self.lists[at];
                kept += 1;
            }
        }
        self.count = u16::try_from(kept).expect("bounded");
        assert!(kept <= count, "only removed");
        assert!(!self.ids[..kept].contains(&id), "gone");
    }

    /// Appends `id` to list `list` unless that list holds it (`FUN_0048a4ec`). The game stops
    /// when the port's array is full.
    pub fn add(&mut self, id: u32, list: u8) {
        assert!(list < LISTS, "a list");
        let count = usize::from(self.count);
        let listed = self.ids[..count].iter().zip(&self.lists).any(|(i, l)| *i == id && *l == list);
        if listed {
            return;
        }
        crate::room::place("gatherers of a player", count, LISTED_MAX);
        self.ids[count] = id;
        self.lists[count] = list;
        self.count += 1;
        assert!(usize::from(self.count) <= LISTED_MAX, "bounded");
    }

    /// Moves `id` to list `list` alone: out of every list, then appended to it.
    pub fn moved(&mut self, id: u32, list: u8) {
        self.remove(id);
        self.add(id, list);
        assert!(self.ids[..usize::from(self.count)].iter().filter(|i| **i == id).count() <= 1);
        assert!(list < LISTS, "a list");
    }

    /// The hunts, nearest the base first.
    pub fn hunts(&self) -> &[u32] {
        assert!(usize::from(self.hunt_count) <= FOOD_SITES_MAX, "bounded");
        &self.hunts[..usize::from(self.hunt_count)]
    }

    /// The fish, in their last sorted order.
    pub fn fish(&self) -> &[u32] {
        assert!(usize::from(self.fish_count) <= FOOD_SITES_MAX, "bounded");
        &self.fish[..usize::from(self.fish_count)]
    }

    /// The fish, to sort in place.
    pub fn fish_mut(&mut self) -> &mut [u32] {
        assert!(usize::from(self.fish_count) <= FOOD_SITES_MAX, "bounded");
        &mut self.fish[..usize::from(self.fish_count)]
    }

    /// Drops the hunts and fish that left the world or have nothing left (`Update_0048d263`:
    /// `+0x2b` clear or `+0x40` 0), keeping the order of the rest. One killed or caught stays
    /// while its body has food: a boat may be sent to a caught fish (0048be69 asks its food
    /// alone), but no citizen to a carcass (0048bb3b asks its hit points).
    pub fn prune_food(&mut self, world: &World<'_>) {
        let keep = |id: &u32| world.unit(*id).is_some_and(|u| !u.held && u.amount > 0);
        let mut kept = 0;
        for at in 0..usize::from(self.hunt_count) {
            if keep(&self.hunts[at]) {
                self.hunts[kept] = self.hunts[at];
                kept += 1;
            }
        }
        self.hunt_count = u16::try_from(kept).expect("bounded");
        let mut kept = 0;
        for at in 0..usize::from(self.fish_count) {
            if keep(&self.fish[at]) {
                self.fish[kept] = self.fish[at];
                kept += 1;
            }
        }
        self.fish_count = u16::try_from(kept).expect("bounded");
        assert!(self.hunts().iter().all(keep), "only hunts with food");
        assert!(self.fish().iter().all(keep), "only fish with food");
    }

    /// Makes the food lists (`FUN_0048b778`): the world's harmless animals and fish with food
    /// left, in the world player's list order, the animals then sorted by squared distance to `base`.
    pub fn list_food(&mut self, world: &World<'_>, base: Option<(i32, i32)>) {
        (self.hunt_count, self.fish_count) = (0, 0);
        // The world player's list from its head (`DAT_00918374 → +0x450`, 0048b8c4).
        for at in world.owner_list(0) {
            let unit = &world.units()[crate::map::index(at)];
            let class = world.class_of(unit);
            let food = unit.alive
                && unit.owner == 0
                && unit.hit_points > 0
                && world.resource_type_of(unit) == FOOD
                && unit.amount > 0
                && class.attack == 0.0;
            if food && class.family == ANIMAL_FAMILY {
                crate::room::place("animals to hunt", self.hunt_count.into(), FOOD_SITES_MAX);
                self.hunts[usize::from(self.hunt_count)] = unit.id;
                self.hunt_count += 1;
            } else if food && class.family == FISH_FAMILY {
                crate::room::place("fish to catch", self.fish_count.into(), FOOD_SITES_MAX);
                self.fish[usize::from(self.fish_count)] = unit.id;
                self.fish_count += 1;
            }
        }
        if let Some(base) = base {
            let tile = |id: &u32| world.unit(*id).map_or((0, 0), |u| object_tile(world, u));
            let count = usize::from(self.hunt_count);
            crate::stl_sort::sort(&mut self.hunts[..count], &|a, b| {
                squared(tile(a), base) < squared(tile(b), base)
            });
        }
        assert!(usize::from(self.hunt_count) <= FOOD_SITES_MAX, "bounded");
        assert!(usize::from(self.fish_count) <= FOOD_SITES_MAX, "bounded");
    }

    /// How many words it saves as: a header of four, two a listed unit, one a hunt or fish.
    pub fn word_count(&self) -> usize {
        let count = HEADER_WORDS
            + 2 * usize::from(self.count)
            + usize::from(self.hunt_count)
            + usize::from(self.fish_count);
        assert!(count >= HEADER_WORDS, "a header");
        assert!(count <= GATHERER_WORDS_MAX, "bounded");
        count
    }

    /// Hands `visit` its words in order, for the save and the checksum: the header (the count
    /// and two flags, the food counts, the two timers), each listed unit's id and list, the
    /// hunts, the fish.
    pub fn visit(&self, visit: &mut impl FnMut(u32)) {
        visit(u32::from(self.count) | u32::from(self.built) << 16 | u32::from(self.fishing) << 17);
        visit(u32::from(self.hunt_count) | u32::from(self.fish_count) << 16);
        visit(self.boat_ms);
        visit(self.return_ms);
        for (id, list) in self.ids.iter().zip(&self.lists).take(usize::from(self.count)) {
            visit(*id);
            visit(u32::from(*list));
        }
        self.hunts().iter().for_each(|id| visit(*id));
        self.fish().iter().for_each(|id| visit(*id));
        assert!(usize::from(self.count) <= LISTED_MAX, "bounded");
        assert!(usize::from(self.fish_count) <= FOOD_SITES_MAX, "bounded");
    }

    /// The lists from the words [`Gatherers::visit`] gives, read by `next`; `None` for counts,
    /// flags or lists no game makes, or words that run out.
    pub fn read(next: &mut impl FnMut() -> Option<u32>) -> Option<Gatherers> {
        let mut gatherers = Gatherers::default();
        let header = next()?;
        let counts = next()?;
        (gatherers.boat_ms, gatherers.return_ms) = (next()?, next()?);
        if header >> 18 != 0 {
            return None;
        }
        gatherers.count = u16::try_from(header & 0xffff).expect("masked");
        (gatherers.built, gatherers.fishing) = (header >> 16 & 1 == 1, header >> 17 & 1 == 1);
        gatherers.hunt_count = u16::try_from(counts & 0xffff).expect("masked");
        gatherers.fish_count = u16::try_from(counts >> 16).expect("shifted");
        let listed = usize::from(gatherers.count) > LISTED_MAX;
        if listed || usize::from(gatherers.hunt_count.max(gatherers.fish_count)) > FOOD_SITES_MAX {
            return None;
        }
        for at in 0..usize::from(gatherers.count) {
            gatherers.ids[at] = next()?;
            gatherers.lists[at] = u8::try_from(next()?).ok().filter(|l| *l < LISTS)?;
        }
        for at in 0..usize::from(gatherers.hunt_count) {
            gatherers.hunts[at] = next()?;
        }
        for at in 0..usize::from(gatherers.fish_count) {
            gatherers.fish[at] = next()?;
        }
        assert!(usize::from(gatherers.count) <= LISTED_MAX, "checked");
        assert!(gatherers.lists.iter().all(|l| *l < LISTS), "checked");
        Some(gatherers)
    }
}

impl Computers<'_> {
    /// The resource manager's first update (`Update_0048d263` with `+0x187` clear): the food
    /// lists, the player's citizens and fishing boats in list 0, and the timers armed: a boat
    /// 30 s on, the idle return 15 s on. List 0 stands already: a load's or a scenario's from the
    /// player's registering (`RegisterAllPlayerUnits` 0048fab5, `World::register_all`), a new
    /// random map's from each unit's making (slot 50, 0043f7cd), and the idles since. Found
    /// empty, it is made here **[port]**: a game the port saved in its first ticks before
    /// 2026-12-25 has none yet.
    pub(super) fn gatherers_first(&self, computer: &Computer, world: &mut World<'_>, now: u32) {
        let player = computer.player;
        let base = super::expansion::on_map(world, base_point(world, computer));
        let mut gatherers = world.gatherers[usize::from(player)];
        // `RefreshResourceSites_0048b778`: the forests first, then the food.
        gatherers.forests.list(world, base.map(|_| base_point(world, computer)));
        gatherers.list_food(world, base.map(|_| base_point(world, computer)));
        let unlisted = gatherers.count == 0;
        for slot in world.owner_list(player).filter(|_| unlisted) {
            let unit = &world.units()[crate::map::index(slot)];
            let class = world.class_of(unit).unit_class;
            let listed = class == CITIZEN_CLASS || class == FISHING_BOAT_CLASS;
            if unit.alive && listed && unit.hit_points > 0 && unit.build_count == 0 {
                gatherers.moved(unit.id, 0);
            }
        }
        gatherers.built = true;
        gatherers.boat_ms = now + 30_000;
        gatherers.return_ms = now + 15_000;
        world.gatherers[usize::from(player)] = gatherers;
        assert!(world.gatherers[usize::from(player)].built, "built once");
        assert!(player != 0, "the world gathers nothing");
    }

    /// The resource manager's first update over lists a load kept (`Update_0048d263` with
    /// `+0x187` clear after `FUN_0048c977`): the sites listed again (`RefreshResourceSites_0048b778`)
    /// and the boat and idle-return timers armed, the gatherer lists left as they are.
    pub(super) fn gatherers_relisted(&self, computer: &Computer, world: &mut World<'_>, now: u32) {
        let player = computer.player;
        let base = super::expansion::on_map(world, base_point(world, computer));
        let mut gatherers = world.gatherers[usize::from(player)];
        let listed = gatherers.count;
        gatherers.forests.list(world, base.map(|_| base_point(world, computer)));
        gatherers.list_food(world, base.map(|_| base_point(world, computer)));
        gatherers.built = true;
        gatherers.boat_ms = now + 30_000;
        gatherers.return_ms = now + 15_000;
        world.gatherers[usize::from(player)] = gatherers;
        assert_eq!(world.gatherers[usize::from(player)].count, listed, "the lists kept");
        assert!(world.gatherers[usize::from(player)].built, "listed again");
    }

    /// Every 15 s with the Explore toggle and without whole-map sight (`Update_0048d263`,
    /// `+0x465` clear and `+0xefd` set): the food lists pruned, then each of the player's idle
    /// citizens with nothing in its build queue (`u+0x68`) in list 0 alone
    /// (`ReturnIdleCitizensToWork_0048b705`).
    pub(super) fn return_idle(&self, computer: &Computer, world: &mut World<'_>, now: u32) {
        let player = computer.player;
        let mut gatherers = world.gatherers[usize::from(player)];
        let due = gatherers.return_ms <= now;
        if world.sees_all(player) || !world.ai_toggle(player, crate::world::AI_EXPLORE) || !due {
            return;
        }
        gatherers.prune_food(world);
        // The unit manager's citizens in `CollectCitizens`' order (0048f725), not the table's.
        for unit in self.filed_citizens(world, player) {
            let idle = unit.action == crate::behavior::action::IDLE;
            let free = idle && unit.build_count == 0;
            if unit.alive && unit.owner == player && self.citizen(unit) && free {
                gatherers.moved(unit.id, 0);
            }
        }
        gatherers.return_ms = now + 15_000;
        world.gatherers[usize::from(player)] = gatherers;
        assert!(world.gatherers[usize::from(player)].return_ms > now, "re-armed");
        assert!(player != 0, "the world gathers nothing");
    }
}

/// The base's tile as a point (`+0x3c` of the build manager, `+300` and `+0x130`), -10000 both
/// while it is unset ([`World::base_set`]), which its readers test.
pub(super) fn base_point(world: &World<'_>, computer: &Computer) -> (i32, i32) {
    if !world.base_set(computer.player) {
        return (-10_000, -10_000);
    }
    let base = computer.base;
    let point =
        (i32::try_from(base.0).unwrap_or(-10_000), i32::try_from(base.1).unwrap_or(-10_000));
    assert!(point.0 >= -10_000, "a tile or none");
    assert!(point.1 >= -10_000, "a tile or none");
    point
}

impl World<'_> {
    /// The resource manager's part of the unit swaps (`ReplaceGatherers_0048c760`) for `player`:
    /// each pair's old unit, a citizen or fishing boat of the player's, leaves every list; its
    /// new unit, a citizen or boat whose order is a gather goal with a site, is appended to the
    /// list of the site's resource. The player is asked of the old unit for both, so a citizen
    /// converted away at its work is listed too, and nothing takes it out again: its deaths and
    /// idles are told to its new owner's lists.
    pub(crate) fn replace_gatherers(&mut self, player: u8, pairs: &[(u32, u32)]) {
        let slot = usize::from(player);
        assert!(slot < crate::world::PLAYER_COUNT_MAX, "a player slot");
        for &(old, new) in pairs {
            // A unit made anew in its own slot answers to its old id no more: its owner was the
            // id's top byte, and its new self stands for what it was.
            let before = match self.unit(old).copied() {
                Some(unit) => Some(unit).filter(|u| u.owner == player),
                None => self.unit(new).copied().filter(|_| old >> 24 == u32::from(player)),
            };
            let Some(before) = before else { continue };
            let gatherer = |world: &World<'_>, unit: &crate::units::Unit| {
                let class = world.class_of(unit).unit_class;
                class == CITIZEN_CLASS || class == FISHING_BOAT_CLASS
            };
            if gatherer(self, &before) {
                self.gatherers[slot].remove(old);
            }
            let Some(after) = self.unit(new).copied().filter(|u| gatherer(self, u)) else {
                continue;
            };
            let crate::behavior::Target::Gather { resource: Some(site), .. } =
                after.order_goal().target
            else {
                continue;
            };
            let kind = self.unit(site).map(|s| self.resource_type_of(s));
            if let Some(list) = kind.and_then(|k| u8::try_from(k).ok()).filter(|k| *k < LISTS) {
                // ORIGINAL BUG: a citizen converted away stays on its old owner's gatherer list
                // (0048c7ca asks the old unit's player), so it fills a gatherer's place for good
                // and is sent to the old owner's sites whenever it stands idle.
                self.gatherers[slot].add(new, list);
            }
        }
        assert!(pairs.len() <= crate::unit_swaps::SWAPS_MAX, "a tick's swaps");
    }

    /// A Citizen or Female Citizen of a computer player that dies leaves every list
    /// (`FUN_0048b2d5` from `CivManagerOnUnitAttacked_0046e246`, whose two object types these
    /// are); a fishing boat stays listed, even once deleted, and its deque's length is all the
    /// targets read of lists 2 to 6 (0048a857).
    pub(crate) fn citizen_unlisted(&mut self, unit: &crate::units::Unit) {
        let lists = &mut self.gatherers[usize::from(unit.owner)];
        let before = lists.count;
        // ORIGINAL BUG: a sunk fishing boat is never taken off its gatherer list (0048b662's
        // callers), so it fills a food gatherer's place for good.
        if unit.class == crate::units::CITIZEN || unit.class == crate::units::FEMALE_CITIZEN {
            lists.remove(unit.id);
        }
        assert!(lists.count <= before, "only taken out");
        assert!(usize::from(unit.owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    }

    /// A citizen or fishing boat of a computer player joins its list 0 alone, out of every list
    /// with a site in its build queue (`+0x68`): `OnUnitCreated_0048b344` from slot 50, as it
    /// goes idle (`computer::idle_hook`), and as it is made, its first idle.
    pub(crate) fn gatherers_gained(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        self.gatherers_listed(index, unit.build_count == 0);
        assert!(index < self.unit_count, "a unit of the table");
        assert_eq!(self.units[crate::map::index(index)].id, unit.id, "the same unit");
    }

    /// [`World::gatherers_gained`] with the build queue asked by the caller: a unit rebuilt in
    /// its own slot is a new one to the original, whose queue is empty (`crate::rebuilt`).
    pub(crate) fn gatherers_listed(&mut self, index: u32, unqueued: bool) {
        let unit = self.units[crate::map::index(index)];
        let player = usize::from(unit.owner);
        if player == 0 || player >= crate::world::PLAYER_COUNT_MAX {
            return;
        }
        // A computer player's lists stand before the first tick, so a unit that goes idle or is
        // made before the resource manager's first update goes to the back of list 0 already. A
        // load or a scenario registers every unit at hand (0048fab5 from 0048ffa8). In a new
        // random map the player is built active and neither runs: slot 50 alone (0043f7cd,
        // 0048b344) lists each unit as it is made.
        if !self.gatherers[player].built && !self.registers(player) {
            return;
        }
        let class = self.class_of(&unit).unit_class;
        if class != CITIZEN_CLASS && class != FISHING_BOAT_CLASS {
            return;
        }
        self.gatherers[player].remove(unit.id);
        if unqueued {
            self.gatherers[player].add(unit.id, 0);
        }
        assert!(unit.owner != 0, "a player's unit");
        assert!(self.gatherers[player].len(0) <= LISTED_LIMIT, "bounded");
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use super::{Gatherers, LISTED_MAX, LISTS};
    use crate::world::tests::Fixture;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// A computer player's citizen made in a tick is in its gatherer list 0 at once, in making
    /// order and before the tick's end adds it to the player: `InitializeUnit` (0062113b)
    /// enters Idle, whose entry (0061ad41) calls slot 50. Listed only when it next went idle,
    /// a citizen trained at tick 582 of lan14 missed the assignment at 601, and NeoEE's
    /// generator went one draw ahead as its own walked off at 605. One rebuilt for a new owner
    /// is a new unit too, whatever the old one's build queue held, under its new id.
    #[test]
    fn a_citizen_made_in_a_tick_is_listed_at_once() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = super::CITIZEN_CLASS;
        let mut world = fixture.world(7);
        let mut members = [0u32; LISTED_MAX];
        world.added.ticking = true;
        world.spawn_made(1, 2, (9.5, 5.5)).unwrap();
        assert_eq!(world.gatherers[1].len(0), 0, "a person's has no lists to join");
        world.gatherers[1].built = true;
        let first = world.spawn_made(1, 2, (5.5, 5.5)).unwrap();
        let second = world.spawn_made(1, 2, (7.5, 5.5)).unwrap();
        assert_eq!(world.gatherers[1].members(0, &mut members), 2, "both, in their tick");
        assert_eq!(members[..2], [first, second], "in making order");
        let index = world.index_of(first).unwrap();
        world.unit_mut(index).build_count = 1;
        world.rebuild_as_new(index, 1, 2);
        let rebuilt = world.units[crate::map::index(index)].id;
        assert_ne!(rebuilt, first, "a new id");
        let count = world.gatherers[1].members(0, &mut members);
        assert_eq!(members[..count].last(), Some(&rebuilt), "listed as made, by its new id");
    }

    /// The lists stand from a player's registering, before its resource manager's first update:
    /// each citizen in its list's order, then one that goes idle to the back, and one made there
    /// at its end. That first update leaves them as they are. In The Peloponnesian War the men go
    /// idle on the first tick and the women do not, so NeoEE gives the finished Farms to the
    /// women; and NeoEE's own save of a port game made a Female Citizen at its sixth tick and
    /// sent her for wood at tick 142, where the port left her idle.
    #[test]
    fn the_lists_stand_from_the_registering() {
        use crate::units::{CITIZEN, FEMALE_CITIZEN};
        let mut fixture = Fixture::new();
        let kind = fixture.classes[2];
        fixture.classes.resize(usize::from(FEMALE_CITIZEN) + 1, kind);
        for class in [CITIZEN, FEMALE_CITIZEN] {
            fixture.classes[usize::from(class)] =
                crate::classes::Class { unit_class: super::CITIZEN_CLASS, ..kind };
        }
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut world = fixture.world(3);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let man = world.spawn(1, CITIZEN, 3.5, 3.5, None).unwrap();
        let woman = world.spawn(1, FEMALE_CITIZEN, 5.5, 3.5, None).unwrap();
        assert_eq!(world.gatherers[1].len(0), 0, "nobody registered yet");
        computers.start(&mut world);
        let mut members = [0u32; LISTED_MAX];
        assert!(!world.gatherers[1].built, "its first update to come");
        assert_eq!(world.gatherers[1].members(0, &mut members), 2, "both registered");
        assert_eq!(members[..2], [man, woman], "in the player's list's order");
        let index = world.index_of(man).unwrap();
        world.enter(index, crate::behavior::action::IDLE);
        let late = world.spawn(1, FEMALE_CITIZEN, 7.5, 3.5, None).unwrap();
        world.gatherers_gained(world.index_of(late).unwrap());
        let computer = computers.computer(&world, 1);
        computers.gatherers_first(&computer, &mut world, 275);
        assert!(world.gatherers[1].built, "the first update made");
        assert_eq!(world.gatherers[1].members(0, &mut members), 3, "all three");
        assert_eq!(members[..3], [woman, man, late], "the man behind her, then the one made");
    }

    /// A citizen that dies leaves its list at once; a fishing boat that sinks stays in its own,
    /// counted among food's gatherers.
    #[test]
    fn a_sunk_boat_stays_listed() {
        let mut fixture = Fixture::new();
        let kind = fixture.classes[2];
        fixture.classes.resize(33, crate::classes::Class::default());
        fixture.classes[32] = crate::classes::Class { unit_class: super::CITIZEN_CLASS, ..kind };
        let boat_class = super::FISHING_BOAT_CLASS;
        fixture.classes[5] = crate::classes::Class { unit_class: boat_class, ..kind };
        let mut world = fixture.world(3);
        let citizen = world.spawn(1, 32, 3.5, 3.5, None).unwrap();
        let boat = world.spawn(1, 5, 5.5, 3.5, None).unwrap();
        for id in [citizen, boat] {
            world.gatherers[1].add(id, 2);
        }
        for id in [citizen, boat] {
            let index = world.index_of(id).unwrap();
            world.computer_lost(index);
            let unit = world.unit_mut(index);
            (unit.alive, unit.hit_points) = (false, 0);
        }
        let mut members = [0u32; LISTED_MAX];
        let count = world.gatherers[1].members(2, &mut members);
        assert_eq!(&members[..count], &[boat], "the citizen went at its death, the boat stayed");
    }

    /// A computer player lists every citizen of the largest economy in the user's original
    /// saves, 350, with each in list 0 and its resource's list as a load's first update leaves
    /// them: none is left out, so none stands idle unseen (the port once held 256 entries).
    #[test]
    fn a_large_economy_is_listed_whole() {
        let mut gatherers = Gatherers::default();
        for id in 1..=350u32 {
            let list = u8::try_from(2 + id % 5).unwrap();
            assert!(list < LISTS, "a resource's list");
            gatherers.add(id, 0);
            gatherers.add(id, list);
        }
        assert_eq!(gatherers.len(0), 350, "every one in list 0");
        assert_eq!((2..LISTS).map(|list| gatherers.len(list)).sum::<u32>(), 350);
        let mut members = [0u32; LISTED_MAX];
        assert_eq!(gatherers.members(0, &mut members), 350);
        assert_eq!((members[0], members[349]), (1, 350), "in the order they joined");
        gatherers.moved(350, 2);
        assert_eq!(gatherers.len(0), 349, "moved to one list alone");
    }
}

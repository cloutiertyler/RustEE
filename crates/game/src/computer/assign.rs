//! The citizens' assignment (`EECPResourceManager::AssignGatherers` 0048a554, every 10 s with
//! the Gather toggle; `notes/computer_players.md` 3.2.2), read in the decompilation and, for
//! which deque each unit goes to, the disassembly.
//!
//! 1. List 0's units that are in fact gathering (a gather goal on a resource, or a goal on an
//!    animal) move to the list of the type they last worked (`u+0x38`).
//! 2. The free: from every list in order, each unit neither frozen nor held by a manager: a fishing boat of list 0 is a
//!    free boat; a citizen not held, with hit points, nothing in its build queue, and no goal
//!    or a gather goal at its waiting spot while it stands, is a free citizen (both deques, front first).
//! 3. With a free citizen, each resource from food to iron below its target takes the deficit,
//!    held to the free boats and citizens: food by the passes below, wood all at one site
//!    (`FindWoodGatherSite` 0048c060), stone, gold and iron at the mineral sites
//!    (`FindMineralSite` 0048c204, newest center first) while each has room. Citizens left over
//!    and idle take gold, iron, stone or wood (`FUN_0048a1ae`).
//! 4. Free boats left over and idle fish (`FUN_0048a2b9`).
//!
//! Food, in order, while a deficit lasts: forage bushes at a center with a drop site near the
//! base (`FindFoodGatherSite_0048bba8(1, 1, ..)`); finished Farms nobody works
//! (`FUN_0048bfd0`); harmless animals near a town (`FUN_0048ba3b(.., 1)`); bushes near the
//! base; bushes anywhere; animals farther out; without fishing, the player's unfinished Farms
//! built (`FUN_0048bf4f`); with fishing, a fishing boat asked for and the free boats sent to
//! the fish (`FUN_0048c424`, `FUN_0048bd93`).
//!
//! The threat test (`IsResourceSiteThreatened` 004660b9) is `computer::keep_outs`', and the
//! island expansion the mineral pass hands its citizens to (`FUN_0048a382`)
//! `computer::island`'s. A unit's physics action (`+0x264`) is the port's
//! (`Unit::physics`).

use super::centers::{object_tile, squared};
use super::gatherers::{FISHING_BOAT_CLASS, LISTED_LIMIT, LISTED_MAX, LISTS};
use super::{Computer, Computers};
use crate::behavior::Target;
use crate::world::World;

/// The Dock (object 0x24).
const DOCK: u16 = 36;
/// The town buildings a hunt is carried to (`FUN_0048c4d0`): Settlement, Town Center, Capitol.
const TOWNS: [u16; 3] = [43, 35, 41];
/// The animal family (`class+0x4c4`).
const ANIMAL_FAMILY: i32 = 17;
/// Free boats below which another is asked for, and how long apart (`+0x16c`).
const BOATS_FEW: u32 = 8;
const BOAT_WAIT_MS: u32 = 30_000;
/// The squared distance within which a Dock of the player's passes a fish over (0x42800000).
const DOCK_NEAR: f32 = 64.0;
/// Stockpile slots.
const FOOD: u8 = 2;
const WOOD: u8 = 3;

/// A site search for the first free citizen.
pub(super) type Search<'s> = dyn Fn(&World<'_>, Option<u32>) -> Option<u32> + 's;

/// A deque of unit ids taken from the front.
pub(super) struct Queue {
    ids: [u32; LISTED_MAX],
    front: usize,
    back: usize,
}

impl Queue {
    pub(super) fn new() -> Queue {
        let queue = Queue { ids: [0; LISTED_MAX], front: 0, back: 0 };
        assert!(queue.is_empty(), "empty");
        assert!(queue.ids.len() == LISTED_MAX, "bounded");
        queue
    }

    pub(super) fn len(&self) -> u32 {
        assert!(self.front <= self.back, "an ordered deque");
        u32::try_from(self.back - self.front).expect("bounded")
    }

    pub(super) fn is_empty(&self) -> bool {
        assert!(self.back <= LISTED_MAX, "bounded");
        self.front == self.back
    }

    pub(super) fn push(&mut self, id: u32) {
        crate::room::push("citizens to give work", &mut self.ids, &mut self.back, id);
        assert!(self.back <= LISTED_MAX, "bounded");
    }

    pub(super) fn first(&self) -> Option<u32> {
        let first = (!self.is_empty()).then(|| self.ids[self.front]);
        assert!(first.is_none() || self.front < self.back, "one waiting");
        first
    }

    pub(super) fn pop(&mut self) -> u32 {
        assert!(!self.is_empty(), "one to take");
        let id = self.ids[self.front];
        self.front += 1;
        id
    }

    /// The ids queued, in order.
    fn listed(&self) -> &[u32] {
        assert!(self.front <= self.back, "an ordered deque");
        assert!(self.back <= LISTED_MAX, "bounded");
        &self.ids[self.front..self.back]
    }

    /// Keeps only the ids `keep` passes, in order (`FUN_0048d440`, the deque's erase).
    fn retain(&mut self, keep: impl Fn(u32) -> bool) {
        let mut kept = self.front;
        for at in self.front..self.back {
            if keep(self.ids[at]) {
                self.ids[kept] = self.ids[at];
                kept += 1;
            }
        }
        self.back = kept;
        assert!(self.front <= self.back, "an ordered deque");
    }
}

/// The free citizens and boats, and what a pass needs to know.
pub(super) struct Free {
    pub(super) citizens: Queue,
    pub(super) boats: Queue,
    /// The deficit left for the resource being assigned (`local_8`).
    pub(super) need: u32,
    /// The citizens taken for the island expansion (`ebp-0x94`), kept from one mineral to the
    /// next.
    pub(super) settlers: Queue,
}

impl Free {
    /// Nobody listed yet.
    pub(super) fn new() -> Free {
        let (citizens, boats, settlers) = (Queue::new(), Queue::new(), Queue::new());
        let free = Free { citizens, boats, need: 0, settlers };
        assert!(free.citizens.is_empty() && free.boats.is_empty(), "nobody free");
        assert!(free.settlers.is_empty(), "nobody taken");
        free
    }
}

impl Computers<'_> {
    /// `AssignGatherers` (0048a554) for `computer` at `now`.
    pub(super) fn assign_gatherers(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        now: u32,
    ) {
        let player = computer.player;
        self.list_gathering(world, player);
        let mut free = self.free_units(world, player);
        if !free.citizens.is_empty() {
            for slot in FOOD..LISTS {
                self.assign_resource(computer, world, &mut free, (slot, now));
            }
            if !free.citizens.is_empty() {
                self.leftover_citizens(computer, world, &mut free.citizens);
            }
        }
        if !free.boats.is_empty() {
            self.leftover_boats(computer, world, &mut free.boats);
        }
        assert!(free.citizens.len() <= LISTED_LIMIT, "bounded");
        assert!(player != 0, "the world gathers nothing");
    }

    /// Step 1: list 0's units that gather leave it (`FUN_0048b662`) for the list of their own
    /// resource type (`FUN_0048a4ec` with `u+0x38`), which is that of the last resource they
    /// worked or were sent to, not yet that of the one a person has just pointed them at; a unit
    /// that never worked has type 0 and goes to the back of list 0.
    fn list_gathering(&self, world: &mut World<'_>, player: u8) {
        let mut members = [0u32; LISTED_MAX];
        let listed = world.gatherers[usize::from(player)].members(0, &mut members);
        let mut filed = [(0u32, 0u8); LISTED_MAX];
        let mut count = 0usize;
        for id in members[..listed].iter().copied() {
            // The dead hold no goal: a kill empties the queue.
            let Some(unit) = world.unit(id).filter(|u| u.alive) else { continue };
            let gathers = match unit.order_goal().target {
                Target::Gather { resource, .. } => resource.is_some(),
                Target::Unit { id: prey, .. } => {
                    world.unit(prey).is_some_and(|p| world.class_of(p).family == ANIMAL_FAMILY)
                }
                _ => false,
            };
            if gathers {
                filed[count] = (id, unit.load_type);
                count += 1;
            }
        }
        // Filed after the walk, in its order (0048a6e1..0048a74d).
        for (id, list) in filed[..count].iter().copied() {
            assert!(list < LISTS, "a load's type is a list");
            world.gatherers[usize::from(player)].moved(id, list);
        }
        assert!(count <= listed, "from the list");
        assert!(player != 0, "the world gathers nothing");
    }

    /// Step 2: the free boats and citizens, from every list in order (disassembled at
    /// 0048a74f: a boat of list 0 to the boats' deque `ebp-0x6c`, a citizen to `ebp-0x28`).
    fn free_units(&self, world: &World<'_>, player: u8) -> Free {
        let mut free = Free::new();
        let mut members = [0u32; LISTED_MAX];
        for list in 0..LISTS {
            let count = world.gatherers[usize::from(player)].members(list, &mut members);
            for id in members[..count].iter().copied() {
                let Some(unit) = world.unit(id) else {
                    // A sunk boat's entry stands after its body is deleted (`citizen_unlisted`),
                    // and the walk asks nothing of it that its death changes.
                    if list == 0 {
                        free.boats.push(id);
                    }
                    continue;
                };
                // `u+0x33b` and a manager's hold, `u+0x341`, for boats and citizens alike.
                if unit.frozen || unit.computer_hold {
                    continue;
                }
                if world.class_of(unit).unit_class == FISHING_BOAT_CLASS {
                    if list == 0 {
                        free.boats.push(id);
                    }
                } else if unit.build_count == 0
                    && !unit.held
                    && unit.hit_points > 0
                    && free_goal(unit)
                {
                    free.citizens.push(id);
                }
            }
        }
        assert!(free.need == 0, "no deficit yet");
        assert!(free.boats.len() <= LISTED_LIMIT, "bounded");
        free
    }

    /// Step 3 for one resource: its deficit, held to the free units, and the pass for it.
    fn assign_resource(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        free: &mut Free,
        (slot, now): (u8, u32),
    ) {
        let player = computer.player;
        let count = world.gatherers[usize::from(player)].len(slot);
        let target = computer.targets[usize::from(slot)];
        if count >= target {
            return;
        }
        let deficit = target - count;
        if slot == FOOD {
            self.ask_for_boat(computer, world, free.boats.len(), now);
        }
        free.need = deficit.min(free.boats.len() + free.citizens.len());
        let island_due = self.island_map() && computer.island_ms <= now;
        if free.need == 0 && !(island_due && slot > WOOD) {
            return;
        }
        match slot {
            FOOD => self.assign_food(computer, world, free, now),
            WOOD => {
                // `FindWoodGatherSite(deficit, first)` (0048c060), the first free citizen's land.
                let requested = free.need;
                let first = free.citizens.first();
                let site = super::forests::wood_site(world, computer, (requested, first));
                let Some(site) = site else { return };
                for _ in 0..free.need.min(free.citizens.len()) {
                    let citizen = free.citizens.pop();
                    self.order_gatherer(world, player, (citizen, site));
                }
            }
            _ => self.assign_mineral(computer, world, free, (slot, island_due)),
        }
        assert!(deficit > 0, "a deficit");
        assert!(slot < LISTS, "a list");
    }

    /// With fishing and a food deficit, a fishing boat is asked for while fewer than eight are
    /// free, at most every 30 s (`RequestFishingBoat_0048fb05`).
    fn ask_for_boat(&self, computer: &mut Computer, world: &mut World<'_>, boats: u32, now: u32) {
        let p = usize::from(computer.player);
        let lists = world.gatherers[p];
        if !lists.fishing || boats >= BOATS_FEW || lists.boat_ms > now {
            return;
        }
        self.request_fishing_boat(computer, world);
        world.gatherers[p].boat_ms = now + BOAT_WAIT_MS;
        assert!(world.gatherers[p].boat_ms > now, "re-armed");
        assert!(lists.fishing, "only a player that fishes");
    }

    /// `RequestFishingBoat_0048fb05`: the epoch's fishing boat (`FUN_0046d209`: 108 before
    /// epoch 3, 109 before 9, 211 before 14) is asked for once, unless a request or a
    /// production queue of the player's already holds one (`GatherUnits` with the screen
    /// 00827aa8).
    pub(super) fn request_fishing_boat(&self, computer: &mut Computer, world: &World<'_>) {
        let epoch = world.player(computer.player).map_or(0, |p| p.epoch);
        let class = super::training::fishing_boat(epoch.min(crate::techs::EPOCH_COUNT - 1));
        let requested = computer.requests[..usize::from(computer.request_count)]
            .iter()
            .any(|r| !r.building && r.class == class)
            && super::defense::walked(world, computer.player, class);
        let training =
            world.items_coming(computer.player).any(|i| i == crate::units::Item::Unit(class));
        if !requested && !training && usize::from(class) < world.rules.classes.len() {
            self.request_units(computer, world, (class, 1));
        }
        assert!(class > 0, "a boat");
        assert!(computer.player != 0, "the world asks for nothing");
    }

    /// Stone, gold or iron: the mineral sites while each has room, newest center first; then,
    /// on an island map with the deficit left or the island expansion due and a site of the
    /// type anywhere, every free citizen is taken for the island expansion, those on the
    /// base's area (every one when the base's tile has no area) handed to it
    /// (`FUN_0048a382`, `computer::island`) with those a mineral before it handed over.
    pub(super) fn assign_mineral(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        free: &mut Free,
        (slot, island_due): (u8, bool),
    ) {
        let kind = i32::from(slot);
        let search = |world: &World<'_>, citizen: Option<u32>| {
            self.mineral_site(computer, world, (kind, citizen), true)
        };
        self.fill_sites(computer, world, free, &search);
        let wanted = free.need != 0 || island_due;
        let site = (wanted && self.island_map())
            .then(|| self.mineral_site(computer, world, (kind, None), true))
            .flatten();
        if let Some(site) = site {
            // The base's area, 0 while the base is unset (0048a554 at its -10000 test).
            let base =
                if world.base_set(computer.player) { world.area_at(computer.base) } else { 0 };
            while !free.citizens.is_empty() {
                let citizen = free.citizens.pop();
                let area = world.unit(citizen).map_or(0, |u| world.area_under(u));
                if base == 0 || area == base {
                    free.settlers.push(citizen);
                }
            }
            // ORIGINAL BUG: the list is never emptied between the minerals (0048aa96), so those
            // taken for one mineral's island are handed over again for the next mineral's.
            if !free.settlers.is_empty() {
                self.expand_to_island(computer, world, free.settlers.listed(), site);
            }
        }
        assert!(slot > WOOD, "a mineral");
        assert!(slot < LISTS, "a list");
    }

    /// The pass the bushes and minerals share: the site found for the first free citizen
    /// takes free citizens while the deficit lasts and the site has room, then the search runs
    /// again, until no site is found or `min(deficit, free)` citizens are sent.
    pub(super) fn fill_sites(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        free: &mut Free,
        search: &Search<'_>,
    ) {
        let Some(mut site) = search(world, free.citizens.first()) else { return };
        let mut left = free.need.min(free.citizens.len());
        let rounds = left + 1;
        for _ in 0..rounds {
            while left > 0 && world.workers(site) < world.rules.combat.gatherers_per_site {
                let citizen = free.citizens.pop();
                self.order_gatherer(world, computer.player, (citizen, site));
                free.need -= 1;
                left -= 1;
            }
            if left == 0 {
                return;
            }
            let Some(next) = search(world, free.citizens.first()) else { return };
            site = next;
        }
        assert!(left <= free.need, "within the deficit");
        assert!(rounds >= 1, "a search at least");
    }

    /// `OrderGather_0048c81c` (disassembled): a citizen on the site's area, idle or gathering,
    /// is set to gather it, heads for it (MoveToWaitingArea 4023) and moves to the site's list
    /// alone; otherwise nothing changes.
    ///
    /// The idle one drops a load of another type (`u+0x38`, `+0x40`) and takes a new gather
    /// goal, a player's, alone in its queue. One already gathering keeps its goal, its attempts,
    /// its mode and the goals behind it: the worker place is given up and the goal's resource
    /// and storage are changed (`SetResource` 0061133c, `SetStorage` 0061135d). Its load goes
    /// whatever its type when the goal heads the queue (`HasGatherGoal` 005ecab9), and only when
    /// of another type when auto waypoints still lead to it (`+0x1ec`). The load's type is the
    /// site's in every case before the action is entered. Whose the citizen is, nobody asks: one
    /// converted away is still listed and ordered ([`World::replace_gatherers`]).
    ///
    /// The dead are left as they are: `EEComplexUnit::Kill` (005ed43f) empties their goal queues
    /// and clears `+0x1ec` and `+0x1f0`, so one is neither idle nor gathering here and the order
    /// returns before anything changes (the port keeps a dying unit's goal for its script). A
    /// sunk boat is never taken out of its list ([`World::citizen_unlisted`]), so one in list 0
    /// is ordered at every assignment that sends the boats, and stays there.
    pub(super) fn order_gatherer(&self, world: &mut World<'_>, player: u8, (id, site): (u32, u32)) {
        let (Some(index), Some(unit)) = (world.index_of(id), world.unit(id).copied()) else {
            return;
        };
        let Some(resource) = world.unit(site).copied() else { return };
        let area = super::upgrades::anchor_area;
        if !unit.alive || area(world, &unit) != area(world, &resource) {
            return;
        }
        let Ok(kind) = u8::try_from(world.resource_type_of(&resource)) else { return };
        let other = unit.load_type != kind;
        if unit.action == crate::behavior::action::IDLE {
            if other {
                world.unit_mut(index).load = 0;
            }
            let mode = crate::behavior::Mode::Resource;
            let target = Target::Gather { resource: Some(site), storage: None, mode };
            let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
            world.give_order(index, goal, false);
        } else if matches!(unit.order_goal().target, Target::Gather { .. }) {
            let heads = matches!(unit.goal.target, Target::Gather { .. });
            if heads || other {
                world.unit_mut(index).load = 0;
            }
            world.set_worker_place(index, None, false);
            world.retarget_gather(index, site);
        } else {
            return;
        }
        world.unit_mut(index).load_type = kind;
        world.enter(index, crate::behavior::citizen::MOVE_TO_WAITING_AREA);
        if let Some(list) = resource_list(world, site) {
            world.gatherers[usize::from(player)].moved(id, list);
        }
        assert!(resource.id == site, "the site");
        assert!(id != site, "never itself");
    }

    /// `FUN_0048a1ae`: the free citizens left that are idle take gold, iron or stone at the
    /// oldest center first, else wood.
    fn leftover_citizens(&self, computer: &Computer, world: &mut World<'_>, free: &mut Queue) {
        let idle =
            |id: u32| world.unit(id).is_some_and(|u| u.action == crate::behavior::action::IDLE);
        free.retain(idle);
        while !free.is_empty() {
            let citizen = free.pop();
            let site = [5, 6, 4]
                .iter()
                .find_map(|kind| self.mineral_site(computer, world, (*kind, Some(citizen)), false))
                .or_else(|| super::forests::wood_site(world, computer, (1, Some(citizen))));
            if let Some(site) = site {
                self.order_gatherer(world, computer.player, (citizen, site));
            }
        }
        assert!(free.is_empty(), "every one looked at");
        assert!(computer.player != 0, "the world gathers nothing");
    }

    /// `FUN_0048a2b9`: the free boats left that are idle each fish from their nearest Dock.
    fn leftover_boats(&self, computer: &Computer, world: &mut World<'_>, boats: &mut Queue) {
        let idle =
            |id: u32| world.unit(id).is_some_and(|u| u.action == crate::behavior::action::IDLE);
        boats.retain(idle);
        while !boats.is_empty() {
            let boat = boats.pop();
            let Some(dock) = nearest_dock(world, computer.player, boat) else { continue };
            if let Some(fish) = self.fish_for(world, computer.player, dock) {
                self.order_gatherer(world, computer.player, (boat, fish));
            }
        }
        assert!(boats.is_empty(), "every one looked at");
        assert!(computer.player != 0, "the world fishes nothing");
    }
}

/// Whether a citizen's goal leaves it free: none, or a gather goal at its waiting spot
/// (`+0x41`) while it stands (physics action `+0x264` not 0).
fn free_goal(unit: &crate::units::Unit) -> bool {
    let free = match unit.order_goal().target {
        Target::None => true,
        Target::Gather { mode, .. } => {
            let standing = unit.physics != crate::behavior::Physics::Walk;
            mode == crate::behavior::Mode::Waiting && standing
        }
        _ => false,
    };
    assert!(unit.alive, "a living unit");
    assert!(!free || !unit.frozen, "a frozen unit was passed over");
    free
}

/// The list a resource's gatherers go to: its resource type, food to iron.
pub(super) fn resource_list(world: &World<'_>, resource: u32) -> Option<u8> {
    let kind = world.unit(resource).map(|r| world.resource_type_of(r))?;
    let list = u8::try_from(kind).ok().filter(|k| (FOOD..LISTS).contains(k));
    assert!(list.is_none_or(|l| l >= FOOD), "a resource");
    assert!(list.is_none_or(|l| l < LISTS), "a list");
    list
}

/// Objects of its classes [`nearest_of`] sorts (port-only bound).
const NEAREST_MAX: usize = 1024;

/// The nearest of `player`'s objects of `classes` to `point`: for each class in order, the
/// player's list from its head (`CountPlayerObjectsOfClass_006363cd`, which walks
/// `player+0x450` testing only the class, so a dead unit still listed counts), then the
/// library sort (`StdSort_0048d6b1` with `FUN_0042f51a`, disassembled: the squared distance
/// from `point` to each object's tile, `+0x1c`/`+0x20`, by `<`) **[sure]**: `FUN_0048c4d0`
/// with the towns, `FUN_0048c424` with the Docks.
pub(super) fn nearest_of(
    world: &World<'_>,
    player: u8,
    classes: &[u16],
    point: (i32, i32),
) -> Option<u32> {
    let mut found = [(0i64, 0u32); NEAREST_MAX];
    let mut count = 0usize;
    for class in classes {
        for (listed, unit) in world.listed_classes(player) {
            if listed == *class {
                let entry = (squared(object_tile(world, unit), point), unit.id);
                crate::room::push("buildings of a kind", &mut found, &mut count, entry);
            }
        }
    }
    crate::stl_sort::sort(&mut found[..count], &|a, b| a.0 < b.0);
    assert!(count <= NEAREST_MAX, "bounded");
    assert!(classes.len() <= 3, "a short list of classes");
    (count > 0).then_some(found[0].1)
}

/// `FUN_0048c424`: the player's Dock nearest the boat.
pub(super) fn nearest_dock(world: &World<'_>, player: u8, boat: u32) -> Option<u32> {
    let tile = world.unit(boat).map(|u| object_tile(world, u))?;
    let dock = nearest_of(world, player, &[DOCK], tile);
    assert!(dock.is_none_or(|d| d != boat), "a Dock, not the boat");
    assert!(player != 0, "the world keeps no Docks");
    dock
}

/// `FUN_0048c4d0`: the player's Settlement, Town Center or Capitol nearest the unit.
pub(super) fn nearest_town(world: &World<'_>, player: u8, unit: u32) -> Option<u32> {
    let tile = world.unit(unit).map(|u| object_tile(world, u))?;
    let town = nearest_of(world, player, &TOWNS, tile);
    assert!(town.is_none_or(|t| t != unit), "a town, not the unit");
    assert!(player != 0, "the world keeps no towns");
    town
}

#[allow(clippy::cast_precision_loss, reason = "the original's fild of the squared distance")]
pub(super) fn near_dock(world: &World<'_>, player: u8, fish: (i32, i32)) -> bool {
    let near = world.listed_classes(player).any(|(class, u)| {
        class == DOCK && squared(object_tile(world, u), fish) as f32 <= DOCK_NEAR
    });
    assert!(player != 0, "the world keeps no Docks");
    assert!(fish.0 >= 0 && fish.1 >= 0, "a tile");
    near
}

impl Computers<'_> {
    /// `FUN_0048bd93`: the fish list sorted in place by squared distance to the Dock, then the
    /// first fish with food and room that no Dock of the player's lies within 8 tiles of, else
    /// the first with food and room.
    pub(super) fn fish_for(&self, world: &mut World<'_>, player: u8, dock: u32) -> Option<u32> {
        let at = world.unit(dock).map(|d| object_tile(world, d))?;
        let mut lists = world.gatherers[usize::from(player)];
        {
            let view: &World<'_> = world;
            let tile = |id: &u32| view.unit(*id).map_or((0, 0), |u| object_tile(view, u));
            crate::stl_sort::sort(lists.fish_mut(), &|a, b| {
                squared(tile(a), at) < squared(tile(b), at)
            });
        }
        world.gatherers[usize::from(player)] = lists;
        let world: &World<'_> = world;
        let tile = |id: &u32| world.unit(*id).map_or((0, 0), |u| object_tile(world, u));
        let room = |id: &u32| {
            world.unit(*id).is_some_and(|f| f.amount > 0)
                && world.workers(*id) < world.rules.combat.gatherers_per_site
        };
        let fish = lists.fish();
        let found = fish
            .iter()
            .find(|f| room(f) && !near_dock(world, player, tile(f)))
            .or_else(|| fish.iter().find(|f| room(f)))
            .copied();
        assert!(found.is_none_or(|f| fish.contains(&f)), "a listed fish");
        assert!(player != 0, "the world fishes nothing");
        found
    }
}

#[cfg(test)]
mod tests {
    use super::super::gatherers::Gatherers;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::behavior::Target;
    use crate::world::tests::Fixture;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// The gatherer lists keep each list in the order its units were appended
    /// (`FUN_0048a4ec`), a move takes a unit out of every list first (`FUN_0048b662`), a unit
    /// already in a list is not listed twice there, and the words round trip.
    #[test]
    fn each_list_keeps_its_order() {
        let mut lists = Gatherers::default();
        for id in [10, 11, 12, 13] {
            lists.add(id, 0);
        }
        lists.moved(11, 2);
        lists.moved(13, 2);
        lists.add(10, 0);
        let mut members = [0u32; super::LISTED_MAX];
        let count = lists.members(0, &mut members);
        assert_eq!(&members[..count], &[10, 12], "list 0 in its order, 10 once");
        let count = lists.members(2, &mut members);
        assert_eq!(&members[..count], &[11, 13], "list 2 in the order moved");
        lists.moved(10, 2);
        let count = lists.members(2, &mut members);
        assert_eq!(&members[..count], &[11, 13, 10], "appended at the back");
        assert_eq!((lists.len(0), lists.len(2)), (1, 3));
        #[allow(clippy::large_stack_arrays, reason = "a test's copy of the words")]
        let mut words = [0u32; super::super::gatherers::GATHERER_WORDS_MAX];
        let mut count = 0;
        lists.visit(&mut |word| {
            words[count] = word;
            count += 1;
        });
        assert_eq!(count, lists.word_count(), "every word");
        let mut at = 0;
        let read = Gatherers::read(&mut || {
            at += 1;
            words[..count].get(at - 1).copied()
        });
        assert_eq!(read, Some(lists), "the words round trip");
    }

    /// The first food pass (`FindFoodGatherSite_0048bba8(1, 1, ..)` with the loop in
    /// `AssignGatherers` 0048a554): a food target of 2 with three free citizens in list 0 sends
    /// the first two in list order to the center's Forage Bush, which has a drop site and lies
    /// within two drop-off distances of the base, and moves them to list 2; the third stays in
    /// list 0 with no order. With the bush unexplored the search ends with none.
    #[test]
    fn the_first_free_citizens_go_to_the_bush() {
        let prepare = |fixture: &mut Fixture| {
            *fixture = Fixture::sized(24);
            fixture.classes[2].unit_class = super::super::gatherers::CITIZEN_CLASS;
            fixture.classes[2].gather_milliseconds[5] = 1000;
            fixture.classes[2].inner_collision_sphere = 0.3;
            fixture.classes[4].unit_class = 2;
            fixture.classes.resize(56, crate::classes::Class::default());
            let tree = fixture.classes[3];
            fixture.classes[55] = crate::classes::Class { resource_type: 2, ..tree };
        };
        crate::behavior::citizens::tests::with_fixture(prepare, first_free_to_the_bush);
    }

    /// [`the_first_free_citizens_go_to_the_bush`] on its world, whose citizens run the script.
    fn first_free_to_the_bush(world: &mut crate::world::World<'_>) {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        world.analyze_map();
        let town = world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let bush = world.spawn(0, 55, 27.5, 24.5, None).unwrap();
        let citizens = [23.5, 24.5, 25.5].map(|y| world.spawn(1, 2, 22.5, y, None).unwrap());
        let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(world, 1);
        computer.base = (24, 24);
        let mut center = super::super::centers::Center::founded(bush, 2);
        center.drop = town;
        center.enabled = true;
        world.centers[1].count = 1;
        world.centers[1].distance = 6;
        world.centers[1].centers[0] = center;
        computers.gatherers_first(&computer, world, 0);
        let near = (true, true);
        assert_eq!(computers.food_site(&computer, world, near, Some(citizens[0])), None, "unseen");
        world.sees_all = 1 << 1;
        assert_eq!(computers.food_site(&computer, world, near, Some(citizens[0])), Some(bush));
        computer.targets[2] = 2;
        computers.assign_gatherers(&mut computer, world, 20_000);
        let lists = world.gatherers[1];
        assert_eq!((lists.len(0), lists.len(2)), (1, 2), "two moved to food");
        for citizen in &citizens[..2] {
            let goal = world.unit(*citizen).unwrap().order_goal().target;
            let sent = matches!(goal, Target::Gather { resource: Some(r), .. } if r == bush);
            assert!(sent, "sent to the bush: {goal:?}");
        }
        let last = world.unit(citizens[2]).unwrap().order_goal().target;
        assert_eq!(last, Target::None, "the third waits");
    }

    /// The boats' fish (`FUN_0048bd93`): the fish list is sorted in place by squared distance
    /// to the Dock, and the first fish with food and room that has no Dock of the player's
    /// within 8 tiles (squared 64) is taken, so the fish beside the Dock is passed over for the
    /// one 9 tiles out. With every fish beside a Dock, the nearest is taken.
    #[test]
    fn a_boat_fishes_away_from_the_docks() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::sized(24);
        fixture.classes.resize(37, crate::classes::Class::default());
        let tree = fixture.classes[3];
        fixture.classes[5] =
            crate::classes::Class { resource_type: 2, family: 18, resource_amount: 100, ..tree };
        fixture.classes[36] = fixture.classes[4];
        let mut world = fixture.world(3);
        let dock = world.spawn(1, 36, 22.5, 22.5, None).unwrap();
        let far = world.spawn(0, 5, 31.5, 21.5, None).unwrap();
        let beside = world.spawn(0, 5, 24.5, 21.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.base = (22, 22);
        computers.gatherers_first(&computer, &mut world, 0);
        assert_eq!(world.gatherers[1].fish(), &[far, beside], "listed in the world's order");
        assert_eq!(computers.fish_for(&mut world, 1, dock), Some(far), "away from the Dock");
        assert_eq!(world.gatherers[1].fish(), &[beside, far], "sorted nearest the Dock first");
        let index = world.index_of(far).unwrap();
        world.unit_mut(index).amount = 0;
        assert_eq!(computers.fish_for(&mut world, 1, dock), Some(beside), "else the nearest");
    }

    /// A fish another boat has caught stays in the list while food is left on it
    /// (`Update_0048d263`, 0048d3f6: only one out of the world or empty is dropped), and the
    /// next boat is sent to it (0048be69 asks its food, not its hit points). In hunted game 003
    /// (tick 3810) the port's boat went to a farther fish.
    #[test]
    fn a_caught_fish_stays_listed_while_it_has_food() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::sized(24);
        fixture.classes.resize(37, crate::classes::Class::default());
        let tree = fixture.classes[3];
        fixture.classes[5] =
            crate::classes::Class { resource_type: 2, family: 18, resource_amount: 100, ..tree };
        fixture.classes[36] = fixture.classes[4];
        let mut world = fixture.world(3);
        let dock = world.spawn(1, 36, 22.5, 22.5, None).unwrap();
        let near = world.spawn(0, 5, 31.5, 21.5, None).unwrap();
        let far = world.spawn(0, 5, 34.5, 21.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.base = (22, 22);
        computers.gatherers_first(&computer, &mut world, 0);
        let index = world.index_of(near).unwrap();
        let caught = world.unit_mut(index);
        (caught.alive, caught.hit_points) = (false, 0);
        let mut lists = world.gatherers[1];
        lists.prune_food(&world);
        assert_eq!(lists.fish().len(), 2, "the caught one stays");
        world.gatherers[1] = lists;
        assert_eq!(computers.fish_for(&mut world, 1, dock), Some(near), "and is fished");
        world.unit_mut(index).amount = 0;
        let mut lists = world.gatherers[1];
        lists.prune_food(&world);
        assert_eq!(lists.fish(), &[far], "an empty one goes");
    }

    /// A boat that sank idle is counted among the free boats, its body deleted or not
    /// (`AssignGatherers` 0048a554 asks list 0's boats only for `+0x33b` and `+0x341`), so it
    /// holds back the ask for another boat while the free ones are fewer than the deficit. It
    /// is passed over when the boats are sent, staying in list 0.
    #[test]
    fn a_boat_sunk_idle_is_still_a_free_boat() {
        crate::behavior::citizens::tests::with_fixture(two_resources, |world| {
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let citizen = world.spawn(1, 2, 22.5, 22.5, None).unwrap();
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let mut computer = computers.computer(world, 1);
            let sunk = 0x0100_7777;
            assert!(world.unit(sunk).is_none(), "deleted");
            world.gatherers[1] = Gatherers::default();
            world.gatherers[1].add(sunk, 0);
            world.gatherers[1].add(citizen, 0);
            let mut free = computers.free_units(world, 1);
            assert_eq!((free.boats.len(), free.citizens.len()), (1, 1), "one of each");
            assert_eq!(free.boats.first(), Some(sunk), "the sunk one");
            computers.send_boats(&mut computer, world, &mut free, 0);
            assert_eq!(free.boats.len(), 0, "its turn is over");
            assert_eq!(world.gatherers[1].len(0), 2, "still in list 0");
            world.gatherers[1].moved(sunk, 2);
            assert_eq!(computers.free_units(world, 1).boats.len(), 0, "of list 0 alone");
        });
    }

    /// A citizen converted away as it gathers keeps its place among its old owner's gatherers
    /// under its new self (`ReplaceGatherers_0048c760` asks the old unit's player), through
    /// every later assignment, so the targets count it (NeoEE, powers 908: tick 31320, seen at
    /// 37136). Standing idle it is one of the old owner's free citizens and is sent to its site,
    /// for neither the walk (0048a74f) nor the order (0048c81c) asks whose it is.
    #[test]
    fn a_citizen_converted_away_is_still_its_old_owners_gatherer() {
        let three = |fixture: &mut Fixture| {
            two_resources(fixture);
            fixture.players = 3;
        };
        crate::behavior::citizens::tests::with_fixture(three, |world| {
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let tree = world.spawn(0, 3, 20.5, 20.5, None).unwrap();
            let old = world.spawn(1, 2, 22.5, 22.5, None).unwrap();
            let new = world.spawn(2, 2, 23.5, 22.5, None).unwrap();
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let mut computer = computers.computer(world, 1);
            world.gatherers[1] = Gatherers::default();
            world.gatherers[1].add(old, 3);
            let index = world.index_of(new).unwrap();
            let idle = world.units()[crate::map::index(index)];
            let mode = crate::behavior::Mode::Resource;
            let target = Target::Gather { resource: Some(tree), storage: None, mode };
            let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
            world.give_order(index, goal, false);
            world.replace_gatherers(1, &[(old, new)]);
            world.replace_gatherers(2, &[(old, new)]);
            assert_eq!(world.gatherers[2].len(3), 0, "the new owner's lists get nothing here");
            computers.assign_gatherers(&mut computer, world, 0);
            let mut members = [0u32; super::super::gatherers::LISTED_MAX];
            let count = world.gatherers[1].members(3, &mut members);
            assert_eq!(&members[..count], &[new], "the new self in the old one's place");
            *world.unit_mut(index) = idle;
            let free = computers.free_units(world, 1);
            assert_eq!(free.citizens.first(), Some(new), "free to its old owner");
            computers.order_gatherer(world, 1, (new, tree));
            let sent = world.unit(new).unwrap().order_goal().target;
            assert!(matches!(sent, Target::Gather { resource: Some(r), .. } if r == tree));
        });
    }

    /// The fixture of the next tests: a citizen (class 2) of the citizens' class, two kinds of
    /// resource, the Forage Bush (55, food) and the tree (3, wood).
    fn two_resources(fixture: &mut Fixture) {
        *fixture = Fixture::sized(24);
        fixture.classes[2].unit_class = super::super::gatherers::CITIZEN_CLASS;
        fixture.classes[2].gather_milliseconds[5] = 1000;
        fixture.classes[2].inner_collision_sphere = 0.3;
        fixture.classes[4].unit_class = 2;
        fixture.classes.resize(56, crate::classes::Class::default());
        fixture.classes[3].resource_type = 3;
        let tree = fixture.classes[3];
        fixture.classes[55] = crate::classes::Class { resource_type: 2, ..tree };
    }

    /// The free citizens of step 2 (`AssignGatherers` 0048a554, disassembled at 0048a7ac): one
    /// with a site waiting in its build queue (`u+0x68`) or held by a manager (`u+0x341`) is
    /// not free, and the idle one with a queue is not sent back to list 0 either
    /// (`ReturnIdleCitizensToWork_0048b705`).
    #[test]
    fn a_citizen_with_a_site_to_build_is_not_free() {
        crate::behavior::citizens::tests::with_fixture(two_resources, |world| {
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            world.analyze_map();
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let ids = [23.5, 24.5, 25.5].map(|y| world.spawn(1, 2, 22.5, y, None).unwrap());
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let computer = computers.computer(world, 1);
            computers.start(world);
            computers.gatherers_first(&computer, world, 0);
            assert_eq!(computers.free_units(world, 1).citizens.len(), 3, "three idle");
            let at = ids.map(|id| world.index_of(id).unwrap());
            world.unit_mut(at[0]).build_count = 1;
            world.unit_mut(at[1]).computer_hold = true;
            let free = computers.free_units(world, 1).citizens;
            assert_eq!((free.len(), free.first()), (1, Some(ids[2])), "the third alone");
            ids.iter().for_each(|id| world.gatherers[1].moved(*id, 3));
            assert_eq!(world.gatherers[1].len(0), 0, "all in the wood list");
            world.gatherers[1].return_ms = 0;
            computers.return_idle(&computer, world, 20_000);
            assert_eq!(world.gatherers[1].len(0), 2, "the one with a site stays");
            assert_eq!(world.gatherers[1].len(3), 1, "where it was");
        });
    }

    /// `OrderGather_0048c81c` on an idle citizen: its wood is dropped as it is sent to the bush
    /// (`+0x38` differs), its type becomes food at once, and it takes a player's gather goal; a
    /// food load would be kept.
    #[test]
    fn an_idle_citizen_drops_another_type_s_load() {
        for (kind, kept) in [(3u8, 0u32), (2, 4)] {
            crate::behavior::citizens::tests::with_fixture(two_resources, |world| {
                let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
                world.analyze_map();
                world.spawn(1, 4, 24.5, 24.5, None).unwrap();
                let bush = world.spawn(0, 55, 30.5, 24.5, None).unwrap();
                let id = world.spawn(1, 2, 22.5, 24.5, None).unwrap();
                let index = world.index_of(id).unwrap();
                (world.unit_mut(index).load, world.unit_mut(index).load_type) = (4, kind);
                let computers =
                    Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
                computers.order_gatherer(world, 1, (id, bush));
                let unit = *world.unit(id).unwrap();
                assert_eq!((unit.load, unit.load_type), (kept, 2), "the load from {kind}");
                assert!(unit.goal.player, "made with 1");
                assert!(matches!(unit.goal.target, Target::Gather { resource: Some(r), .. }
                    if r == bush));
                assert_eq!(world.gatherers[1].len(2), 1, "in the food list");
            });
        }
    }

    /// `OrderGather_0048c81c` on a citizen already gathering: its goal is changed, not made
    /// again (`SetResource` 0061133c, `SetStorage` 0061135d), so its attempts and the goal
    /// waiting behind it stay, its storage goes, and its load goes although it is of the new
    /// site's type. A citizen doing anything else is left alone.
    #[test]
    fn a_gathering_citizen_keeps_its_goal() {
        crate::behavior::citizens::tests::with_fixture(two_resources, |world| {
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            world.analyze_map();
            let town = world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let tree = world.spawn(0, 3, 30.5, 20.5, None).unwrap();
            let bush = world.spawn(0, 55, 30.5, 24.5, None).unwrap();
            let id = world.spawn(1, 2, 22.5, 24.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.order_gather(1, id, tree);
            let goal = world.unit(id).unwrap().goal;
            world.push_goal(index, goal, true);
            let unit = world.unit_mut(index);
            unit.goal.attempts = 2;
            if let Target::Gather { storage, .. } = &mut unit.goal.target {
                *storage = Some(town);
            }
            (unit.load, unit.load_type) = (4, 2);
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.order_gatherer(world, 1, (id, bush));
            let unit = *world.unit(id).unwrap();
            assert_eq!(unit.queued.len(), 1, "the goal behind it stays");
            assert_eq!(unit.goal.attempts, 2, "the same goal");
            let Target::Gather { resource, storage, .. } = unit.goal.target else {
                panic!("a gather goal")
            };
            assert_eq!((resource, storage), (Some(bush), None));
            assert_eq!((unit.load, unit.load_type), (0, 2), "the load dropped all the same");
            world.unit_mut(index).goal.target = Target::explore((20, 20));
            computers.order_gatherer(world, 1, (id, tree));
            assert_eq!(world.unit(id).unwrap().goal.target, Target::explore((20, 20)), "left");
            assert_eq!(world.gatherers[1].len(3), 0, "in no other list");
        });
    }

    /// `OrderGather_0048c81c` on a fishing boat that sank at its work, listed twice as one rebuilt
    /// there is (`OnUnitCreated_0048b344` puts it in list 0, `ReplaceGatherers_0048c760` in its
    /// resource's): `Kill` (005ed43f) left it no goal, so nothing changes and both entries go on
    /// counting for the targets (`ComputeGathererTargets_0048d0a2`). The port once sent it to the
    /// fish and counted it once from then on (seed 174, NeoEE: 32 where the port had 31).
    #[test]
    fn a_boat_sunk_at_its_work_is_ordered_in_vain() {
        crate::behavior::citizens::tests::with_fixture(two_resources, |world| {
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            world.analyze_map();
            world.spawn(1, 4, 24.5, 24.5, None).unwrap();
            let fish = [28.5, 30.5].map(|x| world.spawn(0, 55, x, 24.5, None).unwrap());
            let id = world.spawn(1, 2, 22.5, 24.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let mode = crate::behavior::Mode::Resource;
            let target = Target::Gather { resource: Some(fish[0]), storage: None, mode };
            let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
            world.give_order(index, goal, false);
            world.gatherers[1].add(id, 0);
            world.gatherers[1].add(id, 2);
            let sunk = world.unit_mut(index);
            (sunk.alive, sunk.hit_points, sunk.action) = (false, 0, crate::death::UNIT_ROTTING);
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.order_gatherer(world, 1, (id, fish[1]));
            let unit = *world.unit(id).unwrap();
            assert_eq!(unit.action, crate::death::UNIT_ROTTING, "rotting still");
            assert!(matches!(unit.goal.target, Target::Gather { resource: Some(r), .. }
                if r == fish[0]));
            let lists = [0u8, 2].map(|list| world.gatherers[1].len(list));
            assert_eq!(lists, [1, 1], "in both lists still");
        });
    }

    /// Step 1 of `AssignGatherers` (0048a6f7) files a gatherer of list 0 under its own type
    /// (`u+0x38`), not its goal's resource's: one a person has just sent from wood to the bush
    /// goes to the wood list, and one that never worked to the back of list 0.
    #[test]
    fn list_0_files_a_gatherer_under_its_last_type() {
        crate::behavior::citizens::tests::with_fixture(two_resources, |world| {
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            world.analyze_map();
            let bush = world.spawn(0, 55, 30.5, 24.5, None).unwrap();
            let ids = [22.5, 24.5, 26.5].map(|y| world.spawn(1, 2, 22.5, y, None).unwrap());
            for id in ids {
                world.gatherers[1].add(id, 0);
            }
            for (id, kind) in [(ids[0], 0), (ids[1], 3)] {
                world.order_gather(1, id, bush);
                let index = world.index_of(id).unwrap();
                world.unit_mut(index).load_type = kind;
            }
            let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.list_gathering(world, 1);
            let mut members = [0u32; super::LISTED_MAX];
            let count = world.gatherers[1].members(0, &mut members);
            assert_eq!(&members[..count], &[ids[2], ids[0]], "type 0 at the back of list 0");
            let count = world.gatherers[1].members(3, &mut members);
            assert_eq!(&members[..count], &[ids[1]], "the wood it last worked");
        });
    }
}

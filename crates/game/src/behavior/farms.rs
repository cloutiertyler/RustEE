//! Farmers finding a free farm (`notes/citizens.md` 6.5).
//!
//! A Farm holds one farmer (`places`). A farmer that finds its farm taken waits for a place
//! (WaitForOpenPosition), and, being a farmer (ImAFarmer), looks for another farm (FindFarm,
//! `EEUGGather::EnterFindFarm` 0060fd4b): around each granary of its owner's next to its
//! farm, the eight farm squares are tried in turn (`FindFarmInRings_0062fc5f`) for a living
//! Farm of the granary's owner that is finished and worked by nobody, or unfinished with
//! nobody building it. The first found becomes the farmer's: a build goal on it when it is
//! unfinished or damaged, else a gather goal (`AssignFarmGoal_00629ce5`). With none,
//! FarmNotFound sends the farmer back to wait, and the two actions alternate.
//!
//! Laying a granary queues the first free farm around it behind it in the builder's build
//! queue (`EEMBuildUnit::Execute` 004b3d85), so replanted farms (`EEMReplantFarms`) next to a
//! new granary are built by its builder, and farms are otherwise built by the farmers waiting
//! at their granary.
//!
//! A granary's anchor tile (`+0x1c/+0x20`) is the corner of its footprint, as the replant reads
//! it; a farm's builders are the build goals counted on it (`site+0x274`,
//! `World::builders_counted`).

use super::{Goal, Mode, Target, citizen};
use crate::units::{FARM, GRANARIES};
use crate::world::World;

/// The farm squares around a granary, by the search's step (`FUN_00636c0e`): two tiles from
/// its anchor in each of the eight directions, the top row first. Steps past the eighth stand
/// on the anchor itself.
pub(crate) const FARM_SQUARES: [(i32, i32); 8] =
    [(-2, 2), (0, 2), (2, 2), (-2, 0), (2, 0), (-2, -2), (0, -2), (2, -2)];
/// The granaries next to a farm that the search visits at most: one a square of the three by
/// three around it.
pub(super) const GRANARIES_MAX: usize = 9;
/// The most steps a search takes: `max(granary size, 3)² − 1` (`FUN_00635ac6`) for a granary
/// of at most 16 tiles.
const STEPS_MAX: u32 = 16 * 16 - 1;
/// The most free farms a smart-farmers order lists: one a farm square, with room for a square
/// listed twice by a large farm **[port: the original's vector has no bound]**.
pub const SMART_FARMS_MAX: usize = 16;

/// The free farms around a granary that one smart-farmers order shares out among its members
/// (`EEMSmartFarmers::Execute` 004be8b4), as the original keeps them: listed once for the
/// message, re-sorted for each member and the last taken. It lives from the order's first
/// member to its last, all applied in one tick, so it is keyed by the tick, the player and the
/// granary and never saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmartFarms {
    tick: u32,
    player: u8,
    granary: u32,
    farms: [u32; SMART_FARMS_MAX],
    count: u8,
}

impl SmartFarms {
    pub const EMPTY: SmartFarms = SmartFarms {
        tick: u32::MAX,
        player: u8::MAX,
        granary: 0,
        farms: [0; SMART_FARMS_MAX],
        count: 0,
    };

    /// What decides later play (`crate::world::fields`) at tick `now`: the farms of an order
    /// given in it. An earlier tick's are spent, and the next order lists its own.
    pub(crate) fn decides(&self, now: u32) -> impl core::fmt::Debug + PartialEq + '_ {
        let SmartFarms { tick, player, granary, farms, count } = self;
        assert!(usize::from(*count) <= SMART_FARMS_MAX, "a bounded list");
        assert!(*tick == u32::MAX || *tick <= now, "no list of a later tick");
        (*tick == now).then_some((player, granary, &farms[..usize::from(*count)]))
    }
}

const _: () = assert!(SMART_FARMS_MAX < u8::MAX as usize, "a count in a byte");

/// The smart-farmers sort's order on ranks (finished, paid, squared distance): see
/// `World::farm_before`.
fn ranks_before(a: (bool, bool, i64), b: (bool, bool, i64)) -> bool {
    let before = if a.0 != b.0 {
        !a.0
    } else if a.1 != b.1 {
        !a.1
    } else {
        b.2 < a.2
    };
    assert!(a.2 >= 0 && b.2 >= 0, "squared distances");
    assert!(!before || a != b, "nothing comes before its equal");
    before
}

impl World<'_> {
    /// FindFarm's entry (`EEUGGather::EnterFindFarm` 0060fd4b): the granaries next to the
    /// gather goal's farm are searched in turn, one step counter shared between them from 1,
    /// and the first free farm found is assigned; returns the action that leads to it, or
    /// `None` to stay (FarmNotFound then holds).
    pub(super) fn find_farm(&mut self, index: u32) -> Option<u16> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Gather { resource: Some(id), .. } = unit.goal.target else { return None };
        let farm = self.index_of(id)?;
        assert_eq!(self.units()[crate::map::index(farm)].id, id);
        let mut granaries = [0u32; GRANARIES_MAX];
        let count = self.adjacent_granaries(farm, &mut granaries);
        let mut step = 1u32;
        let mut found = None;
        for &granary in &granaries[..count] {
            found = self.find_farm_in_rings(granary, true, &mut step);
            if found.is_some() {
                break;
            }
        }
        assert!(count <= GRANARIES_MAX);
        assert!(step >= 1, "the steps count from 1");
        // The farmer's own farm may come back: its worker gives the place up to deliver.
        assert!(found.is_none_or(|f| self.units()[crate::map::index(f)].class == FARM));
        found.map(|farm| self.assign_farm_goal(index, farm))
    }

    /// The granaries of the farm's owner on the tiles at `{−s, 0, s}²` from its anchor, `s` its
    /// size, the anchor itself only for a granary (`FindAdjacentGranaries_0062fb49`), in tile
    /// order (columns outer); returns how many were written into `out`.
    pub(super) fn adjacent_granaries(&self, farm: u32, out: &mut [u32; GRANARIES_MAX]) -> usize {
        let found = self.units()[crate::map::index(farm)];
        let ((x, y), size) = self.footprint(&found);
        let own = GRANARIES.contains(&found.class);
        let mut count = 0usize;
        for dx in [-size, 0, size] {
            for dy in [-size, 0, size] {
                if (dx, dy) == (0, 0) && !own {
                    continue;
                }
                let granary = self.object_on((x + dx, y + dy), |u| {
                    GRANARIES.contains(&u.class) && u.owner == found.owner
                });
                if let Some(granary) = granary.filter(|_| count < GRANARIES_MAX) {
                    out[count] = granary;
                    count += 1;
                }
            }
        }
        assert!(count <= GRANARIES_MAX);
        assert!(out[..count].iter().all(|g| *g < self.unit_count), "units of the world");
        assert!(
            out[..count].iter().all(|g| self.units()[crate::map::index(*g)].owner == found.owner)
        );
        count
    }

    /// The one granary beside farm `farm` when it has exactly one (`FindAdjacentGranaries_0062fb49`
    /// listing a single entry), by id: the right click's smart farmers on a farm
    /// (`EEAMouseClick::IssueRightClickOrder` 00403cf1) asks it. `None` for none, for two or
    /// more, or when `farm` is gone or no Farm. It reads the world and changes nothing.
    pub fn lone_granary_beside(&self, farm: u32) -> Option<u32> {
        let at =
            self.index_of(farm).filter(|f| self.units()[crate::map::index(*f)].class == FARM)?;
        let mut granaries = [0u32; GRANARIES_MAX];
        let count = self.adjacent_granaries(at, &mut granaries);
        let lone = (count == 1).then(|| self.units()[crate::map::index(granaries[0])].id);
        assert!(count <= GRANARIES_MAX);
        assert!(lone.is_none_or(|g| self.unit(g).is_some_and(|u| GRANARIES.contains(&u.class))));
        lone
    }

    /// `FindFarmInRings_0062fc5f`: from step `*step`, the farm squares around the granary in
    /// turn, each the first Farm on its tile that is alive, of the granary's owner and, with
    /// `free`, finished and worked by nobody or unfinished and built by nobody. Stops at the
    /// first step that finds one; `*step` is left past the last step searched.
    pub(crate) fn find_farm_in_rings(
        &self,
        granary: u32,
        free: bool,
        step: &mut u32,
    ) -> Option<u32> {
        let found = self.units()[crate::map::index(granary)];
        let ((x, y), _) = self.footprint(&found);
        let size = self
            .rules
            .classes
            .get(usize::from(GRANARIES[0]))
            .map_or(2, |c| c.tile_size.clamp(1, 16));
        let last = size.max(3) * size.max(3) - 1;
        let mut farm = None;
        for _ in 0..=STEPS_MAX {
            if *step > last || farm.is_some() {
                break;
            }
            let (dx, dy) =
                FARM_SQUARES.get(crate::map::index(*step - 1)).copied().unwrap_or((0, 0));
            farm = self.object_on((x + dx, y + dy), |u| {
                u.class == FARM
                    && u.hit_points > 0
                    && u.owner == found.owner
                    && (!free || self.farm_free(u))
            });
            *step += 1;
        }
        assert!(last <= STEPS_MAX, "a bounded search");
        assert!(farm.is_none_or(|f| self.units()[crate::map::index(f)].class == FARM));
        assert!(farm.is_none() || *step >= 2, "a find advances the counter");
        farm
    }

    /// Whether nobody works or builds the farm: finished with no worker place held on it by anyone, or
    /// unfinished with no builder.
    fn farm_free(&self, farm: &crate::units::Unit) -> bool {
        let free = if farm.foundation {
            self.builders_counted(farm.id) == 0
        } else {
            self.workers(farm.id) == 0
        };
        assert_eq!(farm.class, FARM, "only farms are tested");
        assert!(farm.alive || farm.hit_points == 0);
        assert!(!free || farm.foundation || self.workers(farm.id) == 0);
        free
    }

    /// The first unit on `tile`'s list, newest first (`CollectUnitsOnTiles_0063646b`), that
    /// `wanted` accepts: the dead too, until their deletion takes them off it.
    fn object_on(
        &self,
        tile: (i32, i32),
        wanted: impl Fn(&crate::units::Unit) -> bool,
    ) -> Option<u32> {
        self.map_tile(tile)?;
        assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
        let tile = (tile.0.unsigned_abs(), tile.1.unsigned_abs());
        let mut listed = crate::lookup::tile_units();
        let count = self.listed_on(tile, &mut listed);
        let found = listed[..count].iter().copied().find(|at| {
            let unit = &self.units()[crate::map::index(*at)];
            !unit.held && wanted(unit)
        });
        assert!(found.is_none_or(|f| f < self.unit_count));
        found
    }

    /// `AssignFarmGoal_00629ce5`: an unfinished or damaged farm gets a build goal, anything
    /// else a gather goal with no storage, neither the player's, replacing the citizen's
    /// goals; returns MoveToRepairSite or MoveToResource, which the caller enters.
    fn assign_farm_goal(&mut self, index: u32, farm: u32) -> u16 {
        let found = self.units()[crate::map::index(farm)];
        let full = self.kind(found.owner, found.class).hit_points;
        let (target, next) = if found.foundation || found.hit_points != full {
            (self.build_target(found.id), citizen::MOVE_TO_REPAIR_SITE)
        } else {
            let target =
                Target::Gather { resource: Some(found.id), storage: None, mode: Mode::Resource };
            (target, citizen::MOVE_TO_RESOURCE)
        };
        self.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
        assert_eq!(found.class, FARM, "a farm is assigned");
        assert!(!self.units()[crate::map::index(index)].goal.player, "the citizen's own idea");
        assert!(next == citizen::MOVE_TO_RESOURCE || next == citizen::MOVE_TO_REPAIR_SITE);
        next
    }

    /// Player `player`'s smart-farmers order for its unit `unit` on the granary `granary`
    /// (`EEMSmartFarmers::Execute` 004be8b4; `notes/citizens.md` 6.5). The order's `first`
    /// member lists the free farms around the granary afresh (`FindFarmInRings_0062fc5f`, the
    /// step counter carried from 1); every member then, if it is a citizen or fishing boat with
    /// hit points (`FUN_005de807`'s filter):
    ///
    /// - farming a farm (its goal a gather goal on object 42) with granaries beside it
    ///   (`FindAdjacentGranaries_0062fb49`): when this granary is one of them and takes its
    ///   load's type, it gives its place up and enters MoveToStorage under the same goal;
    ///   otherwise it is assigned its own farm afresh (`AssignFarmGoal_00629ce5`);
    /// - anyone else takes the best farm of the list, re-sorted for it and taken from the back
    ///   ([`farm_before`]), assigned as above; with none left, a member carrying a load the
    ///   granary takes is sent to deliver it there (a gather goal on the granary as storage,
    ///   MoveToStorage), and any other walks to the granary's tile (PrepareToMove).
    ///
    /// A granary that has just fallen serves until its deletion: `Execute` looks it up
    /// (`FindUnitById_0055fafb`, 004be906) and asks nothing of its hit points.
    ///
    /// The message's flag byte is never read. The order's acknowledgement draw (`EEPlayer`
    /// slot 35 with a member drawn by `FUN_005531c2`) is the list's run's, after every member
    /// (`crate::selection_orders`).
    pub(crate) fn order_smart_farmers(&mut self, player: u8, unit: u32, granary: u32, first: bool) {
        let Some(at) = self.index_of(granary).filter(|g| {
            let found = self.units()[crate::map::index(*g)];
            !found.deleted && GRANARIES.contains(&found.class)
        }) else {
            return;
        };
        if first {
            self.list_smart_farms(player, at);
        }
        let Some(index) = self.owned(player, unit) else { return };
        let member = self.units()[crate::map::index(index)];
        let kind = self.class_of(&member).unit_class;
        if member.action == 0 || member.hit_points < 1 || !matches!(kind, 6 | 22) {
            return;
        }
        let keyed = (self.moves.farms.tick, self.moves.farms.player, self.moves.farms.granary)
            == (self.tick(), player, granary);
        if !keyed {
            self.moves.farms.count = 0;
        }
        if let Some(farm) = self.farmed_farm(&member) {
            self.keep_farming(index, farm, at);
        } else {
            self.take_smart_farm(index, at);
        }
        assert!(self.units()[crate::map::index(index)].alive, "a member lives on");
        assert!(usize::from(self.moves.farms.count) <= SMART_FARMS_MAX);
    }

    /// The order's list: every free farm around the granary at `at`, in step order.
    fn list_smart_farms(&mut self, player: u8, at: u32) {
        let mut list = SmartFarms {
            tick: self.tick(),
            player,
            granary: self.units()[crate::map::index(at)].id,
            ..SmartFarms::EMPTY
        };
        let mut step = 1u32;
        for _ in 0..=STEPS_MAX {
            let Some(farm) = self.find_farm_in_rings(at, true, &mut step) else { break };
            let held = usize::from(list.count);
            let at = crate::room::place("farms round a granary", held, SMART_FARMS_MAX);
            list.farms[at] = self.units()[crate::map::index(farm)].id;
            list.count += 1;
        }
        assert!(step >= 1, "the steps count from 1");
        assert!(usize::from(list.count) <= SMART_FARMS_MAX);
        self.moves.farms = list;
    }

    /// The farm a member farms: its order (`+0x1ec`, behind any auto waypoints it walks) a
    /// gather goal on a living Farm.
    fn farmed_farm(&self, member: &crate::units::Unit) -> Option<u32> {
        let Target::Gather { resource: Some(id), .. } = member.order_goal().target else {
            return None;
        };
        let farm = self.index_of(id).filter(|f| self.units()[crate::map::index(*f)].class == FARM);
        assert!(farm.is_none_or(|f| f < self.unit_count));
        assert!(farm.is_none() || member.order_goal().is_some(), "a goal names the farm");
        farm
    }

    /// A farmer on `farm`: with this granary beside its farm and taking its load, it carries to
    /// it under its own goal; otherwise its farm is assigned to it afresh. A farm with no
    /// granary beside it sends the farmer to the list like anyone else.
    fn keep_farming(&mut self, index: u32, farm: u32, at: u32) {
        let mut granaries = [0u32; GRANARIES_MAX];
        let count = self.adjacent_granaries(farm, &mut granaries);
        if count == 0 {
            self.take_smart_farm(index, at);
            return;
        }
        let member = self.units()[crate::map::index(index)];
        if granaries[..count].contains(&at) && self.takes_load(at, &member) {
            self.set_worker_place(index, None, false);
            self.enter(index, citizen::MOVE_TO_STORAGE);
        } else {
            let next = self.assign_farm_goal(index, farm);
            self.enter(index, next);
        }
        assert!(count <= GRANARIES_MAX);
        assert_eq!(self.units()[crate::map::index(farm)].class, FARM, "a farm");
    }

    /// Whether the granary at `at` takes the member's load type (`BuildingAcceptsResource`).
    fn takes_load(&self, at: u32, member: &crate::units::Unit) -> bool {
        let kind = self.resource_type_of(&self.units()[crate::map::index(at)]);
        let takes = kind == 1 || kind == i32::from(member.load_type);
        assert!(at < self.unit_count, "a unit of the world");
        assert!(GRANARIES.contains(&self.units()[crate::map::index(at)].class), "a granary");
        takes
    }

    /// A member with no farm of its own: the list's best farm for it, else its load to the
    /// granary, else a walk there.
    fn take_smart_farm(&mut self, index: u32, at: u32) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let member = self.units()[crate::map::index(index)];
        if let Some(farm) = self.pop_smart_farm(member.tile()) {
            let next = self.assign_farm_goal(index, farm);
            self.enter(index, next);
            return;
        }
        let granary = self.units()[crate::map::index(at)];
        let (target, next) = if member.load >= 1 && self.takes_load(at, &member) {
            let target =
                Target::Gather { resource: None, storage: Some(granary.id), mode: Mode::Storage };
            (target, citizen::MOVE_TO_STORAGE)
        } else {
            let ((x, y), _) = self.footprint(&granary);
            let x = u16::try_from(x).expect("a tile of the map");
            let y = u16::try_from(y).expect("a tile of the map");
            // The tile's whole numbers as floats (004beb7b): its low corner.
            let point = super::Point::exact(f32::from(x), f32::from(y), 0.0);
            let facing = super::Facing::NONE;
            (Target::Location { x, y, point, facing }, super::action::PREPARE_TO_MOVE)
        };
        self.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
        self.enter(index, next);
        assert!(self.units()[crate::map::index(index)].alive, "a member lives on");
    }

    /// Sorts the list for a member standing on `tile` ([`farm_before`], the library's
    /// insertion sort for so few, which keeps equals in order) and takes the last, by index;
    /// `None` when the list is empty (`EEMSmartFarmers::Execute` 004be8b4 sorts with
    /// `StdSort_004c1219`, reads the back and pops it). The original makes and empties the list
    /// in one `Execute`, its members in turn, and nothing there kills a farm, so every farm
    /// listed is still standing when taken; the port's split of the order by member within the
    /// tick keeps that, and its test of a farm gone is never met.
    fn pop_smart_farm(&mut self, tile: (u32, u32)) -> Option<u32> {
        let count = usize::from(self.moves.farms.count);
        let mut farms = self.moves.farms.farms;
        for i in 1..count {
            let mut j = i;
            while j > 0 && self.farm_before(farms[j], farms[j - 1], tile) {
                farms.swap(j, j - 1);
                j -= 1;
            }
        }
        self.moves.farms.farms = farms;
        if count == 0 {
            return None;
        }
        self.moves.farms.count -= 1;
        let taken = farms[count - 1];
        self.moves.farms.farms[count - 1] = 0;
        assert_eq!(usize::from(self.moves.farms.count), count - 1, "one taken");
        self.index_of(taken).filter(|f| self.units()[crate::map::index(*f)].alive)
    }

    /// The sort's order (`CompareUnitsForTargeting_004be721`, its point the member's tile):
    /// unfinished farms (`+0x340` clear) before finished ones, then unpaid (`+0x338` clear)
    /// before paid, then the farther before the nearer by squared tile distance; so the last,
    /// which a member takes, is the nearest finished, paid farm.
    fn farm_before(&self, a: u32, b: u32, (x, y): (u32, u32)) -> bool {
        let rank = |id: u32| {
            let farm = self.unit(id).copied().unwrap_or_default();
            let ((fx, fy), _) = self.footprint(&farm);
            let (dx, dy) = (i64::from(fx) - i64::from(x), i64::from(fy) - i64::from(y));
            (!farm.foundation, self.site_paid(&farm), dx * dx + dy * dy)
        };
        let (a, b) = (rank(a), rank(b));
        let before = ranks_before(a, b);
        assert!(a.2 >= 0 && b.2 >= 0, "squared distances");
        assert!(!(before && ranks_before(b, a)), "a strict order");
        before
    }

    /// Sorts the free farms round a granary just ordered, `farms` by id, for the builders whose
    /// leader is unit `leader` (`StdSort_004c1114` in `EEMBuildUnit::Execute`, 004b3f89, which
    /// keeps equals in order): finished farms (`+0x340`) before unfinished ones, then among the
    /// unfinished the paid (`+0x338`) before the unpaid, then the nearer by squared distance
    /// between the leader's tile and the farm's corner (`LessUnitByFlagsThenDistance_004c16c5`).
    pub(crate) fn sort_granary_farms(&self, leader: u32, farms: &mut [u32]) {
        assert!(farms.len() <= 16, "the farm squares, few enough for the insertion sort");
        let (x, y) = self.units()[crate::map::index(leader)].tile();
        let rank = |id: &u32| {
            let farm = self.unit(*id).copied().unwrap_or_default();
            let ((fx, fy), _) = self.footprint(&farm);
            let (dx, dy) = (i64::from(fx) - i64::from(x), i64::from(fy) - i64::from(y));
            let unpaid = farm.foundation && !self.site_paid(&farm);
            (farm.foundation, unpaid, dx * dx + dy * dy)
        };
        crate::stl_sort::sort(farms, &|a: &u32, b: &u32| rank(a) < rank(b));
        assert!(farms.windows(2).all(|w| rank(&w[0]) <= rank(&w[1])), "sorted");
    }

    /// `EEUGBuildRepair::TendNextFarm` (0060c52e), for citizen `index` beside the building at
    /// `at` (a granary it built, or a farm it built that another works): every free farm
    /// around each granary next to the building (the building itself when it is a granary),
    /// the step counter carried from one granary to the next and never reset, so a later
    /// granary is searched only from where the first left off. The list is sorted by
    /// squared tile distance from the citizen, farther first (`FUN_0060ba70`, the library's
    /// insertion sort, which keeps equals in order; the counter lists at most eight), and the
    /// last, the nearest, is assigned (`AssignFarmGoal_00629ce5`). Returns the action that
    /// leads to it, `None` when there is no free farm.
    pub(super) fn tend_next_farm(&mut self, index: u32, at: u32) -> Option<u16> {
        let mut granaries = [0u32; GRANARIES_MAX];
        let count = self.adjacent_granaries(at, &mut granaries);
        let mut farms = [0u32; SMART_FARMS_MAX];
        let mut listed = 0usize;
        let mut step = 1u32;
        for &granary in &granaries[..count] {
            for _ in 0..=STEPS_MAX {
                let Some(farm) = self.find_farm_in_rings(granary, true, &mut step) else { break };
                crate::room::push("farms round a granary", &mut farms, &mut listed, farm);
            }
        }
        let tile = self.units()[crate::map::index(index)].tile();
        let distance = |world: &Self, farm: u32| {
            let ((x, y), _) = world.footprint(&world.units()[crate::map::index(farm)]);
            let (dx, dy) = (i64::from(x) - i64::from(tile.0), i64::from(y) - i64::from(tile.1));
            dx * dx + dy * dy
        };
        for i in 1..listed {
            let mut j = i;
            while j > 0 && distance(self, farms[j - 1]) < distance(self, farms[j]) {
                farms.swap(j, j - 1);
                j -= 1;
            }
        }
        assert!(listed <= SMART_FARMS_MAX);
        assert!(farms[..listed].windows(2).all(|w| distance(self, w[0]) >= distance(self, w[1])));
        let nearest = farms[..listed].last().copied()?;
        Some(self.assign_farm_goal(index, nearest))
    }

    /// A new granary's farms (`EEMBuildUnit::Execute` 004b3d85): every free farm around it
    /// in step order, the step counter carried from one search to the next; the builder (the
    /// order's only member) appends the first to its build queue. With more members than farms
    /// the original draws a farm for each extra member; one member never draws.
    pub(crate) fn queue_granary_farms(&mut self, index: u32, granary: u32) {
        let Some(at) = self.index_of(granary) else { return };
        if !GRANARIES.contains(&self.units()[crate::map::index(at)].class) {
            return;
        }
        let mut step = 1u32;
        let mut first = None;
        for _ in 0..=STEPS_MAX {
            let Some(farm) = self.find_farm_in_rings(at, true, &mut step) else { break };
            first = first.or(Some(self.units()[crate::map::index(farm)].id));
        }
        if let Some(farm) = first {
            self.append_site(index, farm);
        }
        assert!(step >= 1);
        assert!(first.is_none_or(|f| self.unit(f).is_some_and(|u| u.class == FARM)));
        assert!(self.units()[crate::map::index(index)].build_count >= 1, "the granary first");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::super::citizens::tests::{order, with_fixture};
    use super::*;
    use crate::command::Action;
    use crate::world::tests::Fixture;

    /// The Granary's tech: 10 wood, two seconds, laid by citizens.
    const GRANARY_TECH: i32 = 9700;

    /// Farms (object 42: a two-tile building of 100 hit points holding 1000 food, laid for 5
    /// wood) and granaries (object 52: two tiles, taking food), added to the fixture; the
    /// fixture's citizen farms in half a second (the building food slot, 6).
    pub(crate) fn with_farms(fixture: &mut Fixture) {
        fixture.classes[2].gather_milliseconds[6] = 500;
        // The game's citizens are 0.3 wide (`class+0x474`), so a builder on the ring round a
        // farm reaches it (RepairSiteInRange, `FUN_00631537`).
        fixture.classes[2].inner_collision_sphere = 0.3;
        let farm = crate::classes::Class {
            present: true,
            hit_points: 100,
            resource_type: 2,
            resource_amount: 1000,
            tile_size: 2,
            unit_class: 2,
            tech_id: 9600,
            // The game's farms and granaries are two tiles square with radius 2, which the
            // drop-off test (StorageInRange) reads.
            inner_collision_sphere: 2.0,
            // Laid on any ground (the placement test, `crate::placement_test`).
            passes: [true; crate::map::TILE_CLASS_COUNT],
            ..crate::classes::Class::default()
        };
        let granary = crate::classes::Class {
            resource_type: 2,
            resource_amount: 0,
            hit_points: 300,
            tech_id: GRANARY_TECH,
            // Built on any ground (the Build command's tile test).
            passes: [true; crate::map::TILE_CLASS_COUNT],
            // A path obstacle, as the game's are: its builders stand round it.
            path_obstacle: true,
            ..farm
        };
        fixture.classes.resize(usize::from(GRANARIES[0]) + 1, crate::classes::Class::default());
        fixture.classes[usize::from(FARM)] = farm;
        fixture.classes[usize::from(GRANARIES[0])] = granary;
        for (id, wood, object) in [(9600, 5, FARM), (GRANARY_TECH, 10, GRANARIES[0])] {
            fixture.techs.push(crate::techs::Tech {
                id,
                costs: [0, 0, 0, wood, 0, 0, 0],
                build_milliseconds: 2000,
                object: i32::from(object),
                producers: [2, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            });
        }
    }

    /// As [`with_farms`], with the game's citizen radius, 0.3: these builders walk from afar to
    /// a corner of the farm's ring, and their path's end is snapped to the standing point on
    /// it (`SnapLastWaypoint` 005ee3d2 replaces the last waypoint, `notes/movement.md` 1.7), so
    /// they stand within RepairSiteInRange's reach of a radius-2 farm (`FUN_00631537`,
    /// `0.71 × (0.071 + 0.3 + 2) × 1.5`), which the corner tile's centre (2.12) is not.
    fn with_game_radii(fixture: &mut Fixture) {
        with_farms(fixture);
        fixture.classes[2].inner_collision_sphere = 0.3;
    }

    /// A finished granary with its corner at (5, 5), farm A finished at (7, 5) (east), and
    /// two citizens of player 0 sent to farm A; returns the farm's and the citizens' ids.
    fn two_farmers_on_one_farm(world: &mut World<'_>) -> (u32, [u32; 2]) {
        world.set_stockpile(0, [0, 0, 0, 100, 0, 0, 0]);
        world.spawn(0, GRANARIES[0], 6.0, 6.0, None).unwrap();
        let farm = world.spawn(0, FARM, 8.0, 6.0, None).unwrap();
        let first = world.spawn(0, 2, 9.5, 7.5, None).unwrap();
        let second = world.spawn(0, 2, 8.5, 8.5, None).unwrap();
        for unit in [first, second] {
            order(world, Action::Gather { unit, target: farm });
            world.step();
        }
        (farm, [first, second])
    }

    /// Submits `actions` for this tick, in order.
    fn orders(world: &mut World<'_>, actions: &[Action]) {
        for (sequence, action) in (0u32..).zip(actions) {
            let tick = world.tick();
            let command = crate::command::Command { tick, player: 0, sequence, action: *action };
            world.submit(command).unwrap();
        }
    }

    /// The farm a citizen's goal gathers from, if any.
    fn farmed(world: &World<'_>, citizen: u32) -> Option<u32> {
        match world.unit(citizen).unwrap().goal.target {
            Target::Gather { resource, .. } => resource,
            _ => None,
        }
    }

    /// Reported in play (2026-11-28): a citizen's granary was built, but with no farms around
    /// it. A citizen lays a granary with the Build command at (5, 5) and builds it: laying it
    /// sends its replant as the local player's input (`CreateBuildingFoundation_0062ef8a`,
    /// `crate::local_input`) and lays nothing itself; that replant, sent as the edge sends it
    /// (by player 0, and once more as a second peer would), lays the eight unpaid farm
    /// foundations around it (the first finds every square free, the second none). The
    /// granary finishes, its builder's queue carrying none of the farms it saw none of, and
    /// finishing sends one more replant (`SetConstructionFinished_005eff65`).
    #[test]
    fn a_granary_is_built_and_its_farms_laid_by_its_replant() {
        let prepare = |fixture: &mut Fixture| {
            with_farms(fixture);
            fixture.techs.sort_by_key(|t| t.id);
        };
        with_fixture(prepare, |world| {
            world.set_stockpile(0, [0, 0, 0, 100, 0, 0, 0]);
            let citizen = world.spawn(0, 2, 6.5, 9.5, None).unwrap();
            order(world, Action::Build { unit: citizen, class: GRANARIES[0], tile: (5, 5) });
            world.step();
            let granary = *world.units().iter().find(|u| u.class == GRANARIES[0]).unwrap();
            assert!(granary.foundation && granary.hit_points == 1, "laid");
            assert_eq!(world.units().iter().filter(|u| u.class == FARM).count(), 0, "no farm yet");
            let sent = world.take_local_inputs();
            let replant = Action::Replant { granary: granary.id };
            assert_eq!(
                sent.actions().collect::<std::vec::Vec<_>>(),
                [replant],
                "its replant is sent"
            );
            assert!(world.take_local_inputs().is_empty(), "and taken once");
            orders(world, &[replant, replant]);
            world.step();
            let farms: std::vec::Vec<(u32, u32)> = (world.units().iter())
                .filter(|u| u.class == FARM)
                .inspect(|u| assert!(u.foundation && u.hit_points == 1 && u.owner == 0))
                .map(|u| u.corner(2))
                .collect();
            let expected = [(3, 7), (5, 7), (7, 7), (3, 5), (7, 5), (3, 3), (5, 3), (7, 3)];
            assert_eq!(farms, expected, "the eight squares around, rows from the top");
            for _ in 0..2000 {
                world.step();
                if !world.unit(granary.id).unwrap().foundation {
                    break;
                }
            }
            let built = world.unit(granary.id).unwrap();
            assert!(!built.foundation && built.hit_points == 300, "the granary finishes");
            let sent = world.take_local_inputs();
            assert_eq!(
                sent.actions().collect::<std::vec::Vec<_>>(),
                [replant],
                "and replants again"
            );
        });
    }

    /// Smart farmers (`EEMSmartFarmers::Execute`): three idle citizens on a granary with two
    /// free, finished farms. The first member lists both; each member re-sorts what is left
    /// by its own tile and takes the nearest, so the citizen by the east farm takes it and the
    /// one by the west farm the west; the third, with none left and nothing carried, walks to
    /// the granary's corner tile. Gather goals are not the player's (`AssignFarmGoal`), the
    /// walk is. Two runs end alike.
    #[test]
    fn smart_farmers_share_out_the_free_farms() {
        let mut runs = [(0u64, 0u32); 2];
        for run in &mut runs {
            let prepare = |fixture: &mut Fixture| {
                with_farms(fixture);
                fixture.classes[2].unit_class = 6;
            };
            with_fixture(prepare, |world| {
                let granary = world.spawn(0, GRANARIES[0], 6.0, 6.0, None).unwrap();
                let east = world.spawn(0, FARM, 8.0, 6.0, None).unwrap();
                let west = world.spawn(0, FARM, 4.0, 6.0, None).unwrap();
                let by_east = world.spawn(0, 2, 9.5, 7.5, None).unwrap();
                let by_west = world.spawn(0, 2, 3.5, 7.5, None).unwrap();
                let third = world.spawn(0, 2, 6.5, 9.5, None).unwrap();
                world.step();
                orders(
                    world,
                    &[
                        Action::SmartFarmers { unit: by_east, granary, first: true },
                        Action::SmartFarmers { unit: by_west, granary, first: false },
                        Action::SmartFarmers { unit: third, granary, first: false },
                    ],
                );
                world.step();
                assert_eq!(farmed(world, by_east), Some(east), "the nearest for it");
                assert_eq!(farmed(world, by_west), Some(west), "what is left");
                assert!(!world.unit(by_east).unwrap().goal.player, "AssignFarmGoal's own");
                let walker = *world.unit(third).unwrap();
                let Target::Location { x: 5, y: 5, point, .. } = walker.goal.target else {
                    panic!("to the granary");
                };
                assert_eq!(point, crate::behavior::Point::exact(5.0, 5.0, 0.0), "its corner");
                assert!(walker.goal.player, "the player's walk");
                for _ in 0..400 {
                    world.step();
                }
                *run = (world.checksum(), world.random_state());
            });
        }
        assert_eq!(runs[0], runs[1], "the same seed, the same game");
    }

    /// The list lives only from the order's first member on: a later member with no first
    /// before it in the tick finds no list and walks to the granary, and the message's flag
    /// is not read (smart farmers has no queued form). A farmer already on a farm beside this
    /// granary keeps its farm and heads for the granary (MoveToStorage), its place given up.
    #[test]
    fn smart_farmers_list_is_the_first_members() {
        let prepare = |fixture: &mut Fixture| {
            with_farms(fixture);
            fixture.classes[2].unit_class = 6;
        };
        with_fixture(prepare, |world| {
            let (farm, [farmer, _]) = two_farmers_on_one_farm(world);
            let granary = world.units().iter().find(|u| u.class == GRANARIES[0]).unwrap().id;
            world.spawn(0, FARM, 4.0, 6.0, None).unwrap();
            let idle = world.spawn(0, 2, 3.5, 9.5, None).unwrap();
            // Beside its granary, the farmer drops off from the farm (StorageInRange holds within
            // the granary's radius 2), so it gives up its place for a tick now and then.
            for tick in 0..400 {
                world.step();
                if tick >= 200 && world.unit(farmer).unwrap().place == Some(farm) {
                    break;
                }
            }
            assert_eq!(world.unit(farmer).unwrap().place, Some(farm), "it farms");
            orders(world, &[Action::SmartFarmers { unit: idle, granary, first: false }]);
            world.step();
            assert!(matches!(world.unit(idle).unwrap().goal.target, Target::Location { .. }));
            // Walking an auto waypoint toward it changes nothing.
            let at = world.index_of(farmer).unwrap();
            let before = world.units()[crate::map::index(at)];
            crate::routes::put_behind_waypoint(world.unit_mut(at), (8, 8));
            let walker = world.units()[crate::map::index(at)];
            assert_eq!(world.farmed_farm(&walker), world.index_of(farm), "its order's farm");
            *world.unit_mut(at) = before;
            orders(world, &[Action::SmartFarmers { unit: farmer, granary, first: true }]);
            world.step();
            let kept = *world.unit(farmer).unwrap();
            assert_eq!(farmed(world, farmer), Some(farm), "its own farm");
            assert_ne!(kept.place, Some(farm), "its place given up");
        });
    }

    /// The farm each citizen holds a worker place on, if any.
    fn places(world: &World<'_>, citizens: [u32; 2]) -> [Option<u32>; 2] {
        citizens.map(|c| world.unit(c).unwrap().place)
    }

    /// FindFarm (`EnterFindFarm`, `FindFarmInRings`, `AssignFarmGoal`): a farm holds one
    /// farmer, so the second of two sent to farm A waits, is a farmer (ImAFarmer), and finds
    /// farm B, finished and free, on the granary's west square; it is given a gather goal on
    /// it. Both farm, neither farm is struck, and food reaches the granary. Two runs from one
    /// seed end in the same state.
    #[test]
    fn a_waiting_farmer_finds_a_free_farm() {
        let mut runs = [(0u64, 0u32); 2];
        for run in &mut runs {
            with_fixture(with_farms, |world| {
                let west = world.spawn(0, FARM, 4.0, 6.0, None).unwrap();
                let (east, citizens) = two_farmers_on_one_farm(world);
                for _ in 0..1200 {
                    world.step();
                    let held = places(world, citizens);
                    assert!(held[0].is_none() || held[0] != held[1], "one farmer a farm");
                }
                let mut farmed = citizens.map(|c| match world.unit(c).unwrap().goal.target {
                    Target::Gather { resource, .. } => resource,
                    _ => None,
                });
                farmed.sort_unstable();
                let mut both = [Some(east), Some(west)];
                both.sort_unstable();
                assert_eq!(farmed, both, "each farms its own");
                for farm in [east, west] {
                    let found = world.unit(farm).unwrap();
                    assert_eq!(found.hit_points, 100, "a farm is never struck");
                    assert!(found.amount < 1000, "food was taken from it");
                }
                assert!(world.player(0).unwrap().stockpile[2] > 0, "food was delivered");
                *run = (world.checksum(), world.random_state());
            });
        }
        assert_eq!(runs[0], runs[1], "the same seed, the same game");
    }

    /// With no farm free, the waiting farmer alternates between WaitForOpenPosition and
    /// FindFarm (FarmNotFound always holds), drawing once on every WaitForOpenPosition entry,
    /// and holds no place while the first farms. When the first leaves with its load,
    /// NotifyWaitingCitizen (`FUN_00610e1a`) gives its place up, a farm's too, and wakes the
    /// waiter (`FUN_005f007a`, `notes/citizens.md` 6.4), which takes the place: the two take
    /// turns, never both holding it.
    #[test]
    fn a_farmer_with_no_free_farm_keeps_waiting() {
        with_fixture(with_farms, |world| {
            let (farm, citizens) = two_farmers_on_one_farm(world);
            let (mut waited, mut searched, mut handed) = (0u32, 0u32, false);
            for _ in 0..1200 {
                world.step();
                let held = places(world, citizens);
                assert!(held[0].is_none() || held[1].is_none(), "one farmer a farm: {held:?}");
                // Whichever farmer is without the place while the other farms.
                for (waiter, farmer) in [(1, 0), (0, 1)] {
                    if held[farmer] == Some(farm) {
                        let action = world.unit(citizens[waiter]).unwrap().action;
                        waited += u32::from(action == citizen::WAIT_FOR_OPEN_POSITION);
                        searched += u32::from(action == citizen::FIND_FARM);
                    }
                }
                handed |= held[1] == Some(farm);
            }
            assert!(waited > 10 && searched > 10, "it alternates: {waited} {searched}");
            assert!(handed, "the place passes to the waiter when the first leaves to deliver");
        });
    }

    /// Replanting (`EEMReplantFarms`) lays unpaid farms around the granary; the waiting
    /// farmer finds the first in step order (north-west, corner (3, 7)) unfinished with no
    /// builder, is given a build goal on it, pays its 5 wood at the first action and builds
    /// it to full health.
    #[test]
    fn a_waiting_farmer_builds_a_replanted_farm() {
        with_fixture(with_game_radii, |world| {
            let (_, citizens) = two_farmers_on_one_farm(world);
            let granary = world.units().iter().find(|u| u.class == GRANARIES[0]).unwrap().id;
            order(world, Action::Replant { granary });
            world.step();
            let laid = world.units().iter().filter(|u| u.class == FARM && u.foundation).count();
            assert_eq!(laid, 7, "the eight squares but farm A's");
            let first = world.units().iter().find(|u| u.class == FARM && u.tile() == (4, 8));
            let first = first.unwrap().id;
            for _ in 0..1500 {
                world.step();
            }
            let built = *world.unit(first).unwrap();
            assert!(!built.foundation && built.hit_points == 100, "built: {built:?}");
            assert_eq!(world.player(0).unwrap().stockpile[3], 95, "paid at its first action");
            let unfinished = world.units().iter().filter(|u| u.class == FARM && u.foundation);
            assert_eq!(unfinished.count(), 6, "only that one");
            assert!(world.unit(citizens[1]).unwrap().place.is_none_or(|p| p == first));
        });
    }

    /// Laying a granary (`EEMBuildUnit`) queues behind it the first free farm around it, in
    /// step order: of two unpaid farm foundations, the north-west one (step 1), not the east
    /// (step 5). The builder builds the granary, then that farm.
    #[test]
    fn a_new_granary_queues_its_first_free_farm() {
        with_fixture(with_game_radii, |world| {
            world.set_stockpile(0, [0, 0, 0, 100, 0, 0, 0]);
            let east = world.spawn(0, FARM, 8.0, 6.0, Some(1)).unwrap();
            let north_west = world.spawn(0, FARM, 4.0, 8.0, Some(1)).unwrap();
            for farm in [east, north_west] {
                let at = world.index_of(farm).unwrap();
                (world.unit_mut(at).foundation, world.unit_mut(at).unpaid) = (true, true);
            }
            let builder = world.spawn(0, 2, 6.5, 3.5, None).unwrap();
            order(world, Action::Build { unit: builder, class: GRANARIES[0], tile: (5, 5) });
            world.step();
            let granary = world.units().iter().find(|u| u.class == GRANARIES[0]).unwrap().id;
            let unit = *world.unit(builder).unwrap();
            assert!(matches!(unit.goal.target, Target::Build { site, .. } if site == granary));
            assert_eq!(unit.builds[..usize::from(unit.build_count)], [north_west], "queued");
            for _ in 0..2000 {
                world.step();
            }
            assert!(!world.unit(granary).unwrap().foundation, "the granary was built");
            assert!(!world.unit(north_west).unwrap().foundation, "then the farm");
            assert!(world.unit(east).unwrap().foundation, "the other farm waits");
        });
    }

    /// The right click's smart farmers on a farm asks for the farm's one granary
    /// (`FindAdjacentGranaries_0062fb49`, whose list must hold exactly one entry,
    /// `IssueRightClickOrder` 00403cf1): none, two, another player's, or a farm that is not one
    /// give none.
    #[test]
    fn the_right_click_finds_a_farms_lone_granary() {
        with_fixture(with_farms, |world| {
            let farm = world.spawn(0, FARM, 8.0, 6.0, None).unwrap();
            assert_eq!(world.lone_granary_beside(farm), None, "no granary");
            let strange = world.spawn(1, GRANARIES[0], 6.0, 6.0, None).unwrap();
            assert_ne!(strange, farm);
            assert_eq!(world.lone_granary_beside(farm), None, "another player's");
            let granary = world.spawn(0, GRANARIES[0], 10.0, 6.0, None).unwrap();
            assert_eq!(world.lone_granary_beside(farm), Some(granary), "one of the person's own");
            world.spawn(0, GRANARIES[0], 8.0, 8.0, None).unwrap();
            assert_eq!(world.lone_granary_beside(farm), None, "two are not one");
            assert_eq!(world.lone_granary_beside(granary), None, "a granary is no farm");
        });
    }

    /// `FindAdjacentGranaries_0062fb49` asks a unit on the tiles for its object and its owner and
    /// nothing else (0062fbdc..0062fc0c), so a granary that has just fallen still counts beside a
    /// farm until its deletion takes it off the tiles.
    #[test]
    fn a_fallen_granary_counts_until_it_is_deleted() {
        with_fixture(with_farms, |world| {
            let farm = world.spawn(0, FARM, 8.0, 6.0, None).unwrap();
            let granary = world.spawn(0, GRANARIES[0], 10.0, 6.0, None).unwrap();
            let at = world.index_of(granary).unwrap();
            world.remove(at);
            assert!(!world.units()[crate::map::index(at)].alive, "fallen");
            assert_eq!(world.lone_granary_beside(farm), Some(granary), "still on its tiles");
        });
    }

    /// `EEMSmartFarmers::Execute` (004be8b4) finds its granary by id and tests only that it is
    /// there (004be931), so an order that comes as the granary falls still sends a citizen with
    /// no farm to its tile.
    #[test]
    fn smart_farmers_go_to_a_granary_that_has_just_fallen() {
        let citizens = |fixture: &mut Fixture| {
            with_farms(fixture);
            fixture.classes[2].unit_class = 6;
        };
        with_fixture(citizens, |world| {
            let granary = world.spawn(0, GRANARIES[0], 6.0, 6.0, None).unwrap();
            let citizen = world.spawn(0, 2, 6.5, 9.5, None).unwrap();
            world.step();
            world.remove(world.index_of(granary).unwrap());
            assert!(world.look_up(granary).is_some_and(|u| !u.alive), "fallen, not yet deleted");
            world.order_smart_farmers(0, citizen, granary, true);
            let goal = world.unit(citizen).unwrap().goal;
            assert!(matches!(goal.target, Target::Location { x: 5, y: 5, .. }), "to its corner");
        });
    }

    /// A granary's builders are handed the finished farms first, nearest the leader first, then
    /// the paid sites, then the unpaid ones however near (`LessUnitByFlagsThenDistance_004c16c5`).
    #[test]
    fn a_new_granary_s_farms_are_handed_out_from_the_nearest_finished() {
        with_fixture(with_farms, |world| {
            let leader = world.spawn(1, 2, 2.5, 5.5, None).unwrap();
            let far = world.spawn(1, FARM, 9.0, 6.0, None).unwrap();
            let site = |world: &mut World<'_>, (x, y), unpaid| {
                let id = world.spawn(1, FARM, x, y, Some(1)).unwrap();
                let at = world.index_of(id).unwrap();
                (world.unit_mut(at).foundation, world.unit_mut(at).unpaid) = (true, unpaid);
                id
            };
            let unpaid = site(world, (4.0, 4.0), true);
            let paid = site(world, (6.0, 8.0), false);
            let near = world.spawn(1, FARM, 5.0, 6.0, None).unwrap();
            let mut farms = [far, unpaid, paid, near];
            world.sort_granary_farms(world.index_of(leader).unwrap(), &mut farms);
            assert_eq!(farms, [near, far, paid, unpaid]);
        });
    }
}

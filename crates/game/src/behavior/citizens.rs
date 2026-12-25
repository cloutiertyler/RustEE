//! Citizens' part of the scripts (`notes/citizens.md`): gather and build goals, the conditions
//! the citizen script adds, the entries of its actions, and the work done each tick while
//! gathering or building.
//!
//! Worker places and waiting spots are in `places`, the search for the next resource in
//! `search`, the build queue and the build goal's hooks in `builds`, and the search for a free
//! farm in `farms`. Simplifications, each named here: a resource is in range at the legacy
//! gatherer's reach.

use super::{Goal, Target, action};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// Citizen action ids (`FUN_00619030`).
pub mod citizen {
    pub const REPAIR_BUILDING: u16 = 4002;
    pub const WAIT_FOR_BUILD_SITE_TO_CLEAR: u16 = 4012;
    pub const TASK_SMART_CITIZEN: u16 = 4028;
    pub const FIND_FARM: u16 = 4029;
    pub const INSUFFICIENT_RESOURCES: u16 = 4030;
    pub const GATHER_RESOURCE: u16 = 4004;
    pub const ADD_RESOURCE_TO_STORAGE: u16 = 4005;
    pub const FIND_NEW_RESOURCE: u16 = 4006;
    pub const FIND_NEW_STORAGE: u16 = 4007;
    pub const FIND_STORAGE: u16 = 4021;
    pub const MOVE_TO_WAITING_AREA: u16 = 4023;
    pub const NOTIFY_WAITING_CITIZEN: u16 = 4024;
    pub const WAIT_FOR_OPEN_POSITION: u16 = 4026;
    pub const CONVERT_TO_LOCATION_GOAL: u16 = 4019;
    pub const MOVE_TO_RESOURCE: u16 = 8008;
    pub const MOVE_TO_STORAGE: u16 = 8009;
    pub const MOVE_TO_REPAIR_SITE: u16 = 8017;
    pub const FLEE_DANGER: u16 = 8019;
}

/// Every action of the citizen script the port runs.
pub(super) const CITIZEN_ACTIONS: [u16; 30] = [
    4002, 4004, 4005, 4006, 4007, 4010, 4012, 4013, 4014, 4016, 4017, 4019, 4020, 4021, 4022, 4023,
    4024, 4025, 4026, 4027, 4028, 4029, 4030, 4031, 5003, 8008, 8009, 8017, 8019, 4000,
];

/// The actions whose entries the citizen hands to its head goal (005fec13's goal cases):
/// RepairBuilding, GatherResource, AddResourceToStorage, FindNewResource,
/// WaitForBuildSiteToClear, ConvertToLocationGoal, MoveToWaitingArea, NotifyWaitingCitizen,
/// CheckForOpenPosition, WaitForOpenPosition, FindFarm, MoveToResource, MoveToStorage and
/// MoveToRepairSite.
const GOAL_ENTRIES: [u16; 14] =
    [4002, 4004, 4005, 4006, 4012, 4019, 4023, 4024, 4025, 4026, 4029, 8008, 8009, 8017];

const _: () = assert!(GOAL_ENTRIES.len() < CITIZEN_ACTIONS.len(), "a part of the citizen's");

/// A gather goal's mode (`EEUGGather+0x40/+0x41`): walking to or working the resource
/// (`+0x40`), going to or standing at the waiting spot for a worker place (`+0x41`), or
/// carrying to the storage (neither byte).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Resource,
    Storage,
    Waiting,
}

/// Whether a gather or build goal, or the base switch for a citizen, may answer condition `id`
/// ([`World::citizen_condition`] and `World::build_condition`). Asked of every condition of
/// every unit, so it asserts nothing.
fn asks_citizen(id: u16) -> bool {
    matches!(
        id,
        2001 | 2042
            | 4001
            | 4003..=4006
            | 4008..=4011
            | 4014
            | 4020..=4024
            | 4026..=4038
            | 5007
            | 5008
            | 5011
            | 5013
            | 5014
            | 5019
            | 8011
    )
}

impl World<'_> {
    /// Answers a citizen condition, or `None` when the id is not one of the citizen's
    /// (`EEUCBasicCitizen::virtual_39`).
    pub(crate) fn citizen_condition(&mut self, index: u32, id: u16) -> Option<bool> {
        // Asked for every condition of every scripted unit: the units are copied only for these.
        if !asks_citizen(id) {
            return None;
        }
        let unit = self.units()[crate::map::index(index)];
        let (resource, storage, mode) = match unit.goal.target {
            Target::Gather { resource, storage, mode } => (resource, storage, Some(mode)),
            _ => (None, None, None),
        };
        // Found: a pointer; present: one still in the world (`behavior::gather_conditions`).
        let found = |id: Option<u32>| id.and_then(|id| self.unit(id).copied());
        // A storage rebuilt this tick is read as the dead unit it was until the tick's end.
        let sto_found = storage.and_then(|id| self.unit_or_replaced(id));
        let res_found = found(resource);
        let present = |unit: Option<Unit>| unit.filter(|u| !u.deleted);
        let (res, sto) = (present(res_found), present(sto_found));
        assert!(res_found.is_none() || resource.is_some());
        let holds = match id {
            // Only a gather goal's hook answers ResourceCapacityFilled (005ffb75 asks the head
            // goal alone), and FarmNotFound (the base asks the hook first).
            4003 => mode.is_some() && self.capacity_filled(&unit),
            4005 => mode.is_some() && unit.load == 0,
            4006 => mode.is_some() && res_found.is_some(),
            4008 => mode.is_some() && res.is_none_or(|r| r.amount == 0),
            4009 => res.is_some_and(|r| self.resource_in_range(index, &r)),
            4010 => sto.is_some_and(|s| self.unit_in_storage_reach(&unit, &s)),
            4011 => sto_found.is_some(),
            4020 => mode.is_some() && sto.is_none_or(|s| s.hit_points == 0),
            4026 => res_found.is_some_and(|r| self.resource_accessible(&unit, &r)),
            4027 => mode.is_some() && self.waiting_area_in_range(&unit),
            // Only the gather goal's hook answers these; under another goal they go on.
            2042 if mode.is_some() => self.gather_blocked_by_wall(&unit, (res_found, sto_found)),
            8011 if mode.is_some() => self.gather_cannot_path(index, (res_found, sto_found)),
            4029 => res_found.is_some_and(|r| self.open_position(index, r.id)),
            4038 => res_found.is_some_and(|r| self.can_wait_here(index, r.id)),
            4028 => res_found.is_some_and(|r| self.resource_type_of(&r) == 3),
            4034 => res_found.is_some_and(|r| r.class == crate::units::FARM),
            4035 => mode.is_some(),
            5007 => mode == Some(Mode::Resource),
            5008 => mode == Some(Mode::Storage),
            5019 => mode == Some(Mode::Waiting),
            // The base switch's OwnerIsHuman (`owner+0x9b8`, the `EEHumanPlayer`) and
            // OwnerIsComputer (`owner+0x9b4`, the `EEComputerPlayer`): neither for nature.
            5013 => self.is_human(unit.owner),
            5014 => self.is_computer(unit.owner),
            4024 => self.building_in_queue(index),
            4032 => unit.build_count == 0,
            // SmartTaskNotAssigned: a goal still in front (TaskSmartCitizen's entry,
            // `super::smart`, leaves the action when it assigns a task, so only the build goal
            // it did not replace is left here).
            4033 => unit.goal.is_some(),
            5011 => matches!(unit.goal.target, Target::Build { .. }),
            _ => return self.build_condition(index, id, &unit),
        };
        assert!(unit.alive);
        assert!(sto.is_none() || sto_found.is_some(), "present only when found");
        Some(holds)
    }

    /// BuildingRepaired (`EEUGBuildRepair::BuildingRepaired` 0060bd19) for citizen `index`: a
    /// site at full health is finished, once, by [`World::finish_construction`] (its class's
    /// tech researched for the citizen's owner first), and the condition holds. The site is the
    /// head of the goal's site's chain (`+0x1cc` walked up), and the parts after it are brought
    /// to full health each time, a repaired chain's as a built one's
    /// ([`World::heal_parts`]).
    ///
    /// Asked of an order behind auto waypoints it finishes the site and no more: the goal is not
    /// the citizen's head (`u+0x1f0`, 0060be48), so the condition does not hold, and a citizen
    /// on a long walk to a site others finish walks on until it sees it. That is asked after the
    /// finish, whose gaining moves the units on the ground off it (`crate::eviction`): a builder
    /// that stood there went through Idle and has lost its goal, so the condition does not hold
    /// for it and the parts wait for the next builder to ask (deathmatch 1123, tick 990: an
    /// Airport's runway pieces stay at 2 hit points; until 2026-12-22 the port asked before).
    pub(crate) fn finish_site(&mut self, index: u32, site: u32) -> bool {
        let Some(at) = self.index_of(site) else { return true };
        let unit = self.units()[crate::map::index(at)];
        assert_eq!(unit.id, site);
        let at = self.chain_head(at);
        let unit = self.units()[crate::map::index(at)];
        let full = unit.hit_points >= self.kind(unit.owner, unit.class).hit_points;
        let citizen = &self.units()[crate::map::index(index)];
        let chain = &citizen.chain;
        // The order stands in the head's place while it is asked (`super::order_answers`).
        let heads = chain.count == 0 || chain.behind || citizen.goal != chain.order;
        let asked = citizen.goal.target.build_site();
        if full {
            let builder = citizen.owner;
            self.finish_construction(at, builder);
        }
        let kept = self.units()[crate::map::index(index)].goal.target.build_site() == asked;
        let heads = heads && kept;
        if full && heads {
            self.heal_parts(at);
            // The head goal, which this is, stops counting itself (`+0x58` cleared, the
            // site's `+0x274` lowered).
            let lowered = match self.unit_mut(index).goal.target {
                Target::Build { ref mut work, .. } => core::mem::take(&mut work.counted),
                _ => false,
            };
            // Here it is the head's count that goes down, whichever part the goal names.
            let head = self.units()[crate::map::index(at)].id;
            if lowered && site != head && self.builders_counted(head) > 0 {
                let kept = &mut self.unit_mut(at).builders_kept;
                *kept = kept.saturating_sub(1);
            }
        }
        assert!(!full || !self.units()[crate::map::index(at)].foundation);
        assert!(unit.alive || !full || unit.hit_points > 0);
        full && heads
    }

    /// The citizen actions' entries (`EEUCBasicCitizen::EnterAction` 005fec13); returns the
    /// action an entry switches to, or `None`. Returns `Some(None)` when the action is a
    /// citizen's and its entry stays.
    ///
    /// The citizen hands the actions of its goals ([`GOAL_ENTRIES`], and TaskSmartCitizen for a
    /// human owner) to its head goal's entry (slot 16) and does nothing without one: a gather
    /// goal's are the gather entries below, a build goal's [`World::build_entry`], every other
    /// goal's none. FindNewStorage and FindStorage go to the head the same way; without one, a
    /// citizen carrying a load looks for a drop site (`FindDropSite_005ff597`, a new one for
    /// FindNewStorage) and, when one is found, takes a gather goal to it, its entry not run.
    /// Every other action goes to the base entry: Idle's clearing of the build-time display
    /// (`u+0x27c`) is the interface's, and the dying actions' (6000, 6001) emptying of the load
    /// is done by the kill before them (`EEUnit::Kill` 00616c31).
    pub(super) fn citizen_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        let unit = self.units()[crate::map::index(index)];
        let head = unit.goal.is_some();
        let storage = [citizen::FIND_NEW_STORAGE, citizen::FIND_STORAGE].contains(&entered);
        let goal_entry = GOAL_ENTRIES.contains(&entered) || storage;
        if entered == citizen::TASK_SMART_CITIZEN && !(head && self.is_human(unit.owner)) {
            return Some(None);
        }
        if goal_entry && !head {
            if storage && unit.load > 0 {
                if let Some(found) = self.storage_for(index, entered == citizen::FIND_NEW_STORAGE) {
                    let target = Target::Gather {
                        resource: None,
                        storage: Some(found),
                        mode: Mode::Storage,
                    };
                    self.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
                }
            }
            return Some(None);
        }
        if let Some(next) = self.build_entry(index, entered) {
            return Some(next);
        }
        let gathering = matches!(unit.goal.target, Target::Gather { .. });
        if goal_entry && !gathering {
            return Some(None);
        }
        let next = match entered {
            citizen::GATHER_RESOURCE => {
                self.start_gathering(index);
                None
            }
            // The load is credited, then the goal's attempts count from 0 again (goal slot 23;
            // `notes/citizens.md` 5.1), so the trip back starts with its own.
            citizen::ADD_RESOURCE_TO_STORAGE => {
                self.credit_load(index);
                self.unit_mut(index).goal.start_over();
                None
            }
            citizen::FIND_NEW_RESOURCE => {
                let found = self.find_new_resource(index);
                self.set_gather(index, |_, storage| (found, storage));
                None
            }
            // A computer player's citizen first tries to plant a Settlement (0060fdca).
            citizen::FIND_STORAGE | citizen::FIND_NEW_STORAGE if self.plant_settlement(index) => {
                Some(citizen::MOVE_TO_REPAIR_SITE)
            }
            citizen::FIND_STORAGE | citizen::FIND_NEW_STORAGE => {
                let found = self.storage_for(index, entered == citizen::FIND_NEW_STORAGE);
                // The storage is cleared first (`SetStorage(0)`, 0060fe5e), so with none found the
                // goal is left without one and StorageFound answers no.
                self.set_gather(index, |resource, _| (resource, found));
                None
            }
            citizen::MOVE_TO_WAITING_AREA => self.head_for_resource(index, &unit),
            citizen::MOVE_TO_RESOURCE => {
                self.head_to_resource(index);
                None
            }
            citizen::MOVE_TO_STORAGE => {
                self.enter_move_to_storage(index);
                None
            }
            citizen::NOTIFY_WAITING_CITIZEN => {
                self.notify_waiting(index);
                None
            }
            citizen::WAIT_FOR_OPEN_POSITION => self.wait_for_position(index),
            citizen::FIND_FARM => self.find_farm(index),
            citizen::FLEE_DANGER => Some(self.flee_danger(index)),
            id if CITIZEN_ACTIONS.contains(&id) => None,
            _ => return None,
        };
        assert!(self.units()[crate::map::index(index)].alive);
        assert!(!goal_entry || gathering, "a goal's action runs under its goal");
        assert!(CITIZEN_ACTIONS.contains(&entered), "only citizen actions come here");
        Some(next)
    }

    /// MoveToWaitingArea's entry (`EEUGGather::EnterMoveToWaitingArea` 00610bb6,
    /// `notes/citizens.md` 4.4): a tree waits for the next evaluation; a living animal or fish
    /// is hunted first when the citizen can attack (an attack goal, the gather goal kept);
    /// otherwise MoveToResource. Anything else needs a waiting spot (Idle without one); the
    /// citizen gives up its place and waits (waiting mode) when no place is free, or when it is
    /// more than six tiles from the resource's centre and the spot is no farther; else it goes
    /// to MoveToResource.
    fn head_for_resource(&mut self, index: u32, unit: &Unit) -> Option<u16> {
        let Target::Gather { resource: Some(id), storage, .. } = unit.goal.target else {
            return Some(action::IDLE);
        };
        let Some(resource) = self.unit(id).copied() else { return Some(action::IDLE) };
        let class = *self.class_of(&resource);
        assert_eq!(resource.id, id);
        if class.resource_type == 3 {
            return None;
        }
        if [super::places::ANIMAL_FAMILY, super::places::FISH_FAMILY].contains(&class.family) {
            let attacks =
                self.table(unit).is_some_and(|t| t.action(action::INITIAL_ATTACK_STATE).is_some());
            if resource.alive && resource.hit_points > 0 && attacks {
                let (x, y) = resource.tile();
                let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on"));
                let target = Target::Unit { id, tile };
                self.push_goal(index, Goal { target, player: unit.goal.player, attempts: 0 }, true);
                return Some(action::INITIAL_ATTACK_STATE);
            }
            return Some(citizen::MOVE_TO_RESOURCE);
        }
        let Some(spot) = self.find_waiting_spot(index) else { return Some(action::IDLE) };
        self.unit_mut(index).spot = Some(spot);
        assert!(spot.0 >= 0.0 && spot.1 >= 0.0, "a point of the map");
        let ((x, y), size) = self.footprint(&resource);
        #[allow(clippy::cast_precision_loss, reason = "tiles of a map under 1024")]
        let center = (x as f32 + size as f32 * 0.5, y as f32 + size as f32 * 0.5);
        self.set_worker_place(index, None, false);
        let from = super::places::gathers_from_point(unit);
        let nearer = spot_is_no_farther(from, (spot.0, spot.1), center);
        let wait = !self.open_position(index, id) || nearer;
        assert!(self.units()[crate::map::index(index)].place.is_none(), "the place was given up");
        if wait {
            let target = Target::Gather { resource: Some(id), storage, mode: Mode::Waiting };
            self.unit_mut(index).goal.target = target;
            return None;
        }
        Some(citizen::MOVE_TO_RESOURCE)
    }

    /// NotifyWaitingCitizen's entry (`EEUGGather::EnterNotifyWaitingCitizen` 00610e1a): the
    /// place is given up (waking a waiter) unless the resource is a tree or an animal, the
    /// goal's path attempts start again, and resource mode ends.
    fn notify_waiting(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Target::Gather { resource: Some(id), storage, mode } = unit.goal.target else { return };
        let keeps = self.unit(id).is_some_and(|r| {
            let class = self.class_of(r);
            self.resource_type_of(r) == 3 || class.family == super::places::ANIMAL_FAMILY
        });
        if !keeps {
            self.set_worker_place(index, None, false);
        }
        let mode = if mode == Mode::Resource { Mode::Storage } else { mode };
        let goal = &mut self.unit_mut(index).goal;
        goal.target = Target::Gather { resource: Some(id), storage, mode };
        goal.start_over();
        assert!(keeps || self.units()[crate::map::index(index)].place.is_none());
        assert_ne!(mode, Mode::Resource, "resource mode ends");
    }

    /// GatherResource's entry: the load takes the resource's type, and the first action comes
    /// one gather period on (`FUN_0061029e`).
    /// The animation GatherResource starts (`EEUGGather::EnterGatherResource` 0061029e): a
    /// fishing boat hunts (11); a living animal or unit (unit classes 5 and 6) is hunted, a dead
    /// one gathered (10); food from a Farm is farmed (6), other food gathered (10); wood is
    /// chopped (3); stone, gold and iron are mined (9). Any other resource starts nothing.
    fn gather_animation(&self, unit: &Unit, resource: &Unit) -> Option<u8> {
        use crate::animation::{CHOP, FARM, FORAGE, HUNT, MINE};
        let kind = self.class_of(resource);
        let which = if self.class_of(unit).unit_class == crate::units::FISHING_BOAT_CLASS {
            Some(HUNT)
        } else if kind.unit_class == 5 || kind.unit_class == 6 {
            Some(if resource.hit_points > 0 { HUNT } else { FORAGE })
        } else {
            match self.resource_type_of(resource) {
                2 if resource.class == crate::units::FARM => Some(FARM),
                2 => Some(FORAGE),
                3 => Some(CHOP),
                4..=6 => Some(MINE),
                _ => None,
            }
        };
        assert!(which.is_none_or(|w| usize::from(w) < crate::animation::ANIMATIONS));
        assert_ne!(unit.id, resource.id, "a citizen does not gather itself");
        which
    }

    /// After each gather action on resource `id` (`EEUGGather::GatherOnce_00611801`): when the
    /// resource is of unit class 5 or 6 (an animal or a unit), the gatherer hunts (11) while it
    /// still has hit points after the strike and gathers (10) once it has none, starting the
    /// animation only when another plays (`StartAnimation_005efd6d(n, -1, 0)`).
    fn gather_animation_switch(&mut self, index: u32, id: u32) {
        use crate::animation::{FORAGE, HUNT};
        let Some(resource) = self.unit(id).copied() else { return };
        let kind = self.class_of(&resource).unit_class;
        if kind != 5 && kind != 6 {
            return;
        }
        let which = if resource.hit_points > 0 { HUNT } else { FORAGE };
        if self.units()[crate::map::index(index)].animation != which {
            self.start_animation(index, which, false);
        }
        assert_eq!(self.units()[crate::map::index(index)].animation, which);
        assert!(which != HUNT || resource.hit_points > 0, "a living resource is hunted");
    }

    fn start_gathering(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Target::Gather { resource: Some(id), .. } = unit.goal.target else { return };
        let Some(resource) = self.unit(id).copied() else { return };
        let kind = self.resource_type_of(&resource);
        let class = self.class_of(&unit);
        assert!(resource.id != unit.id, "a citizen does not gather itself");
        let fishing = class.unit_class == crate::units::FISHING_BOAT_CLASS;
        let made = (self.class_of(&resource), resource.class);
        let period = crate::units::gather_slot(made, kind, class)
            .map_or(1000, |slot| self.gather_period(class.gather_milliseconds[slot], kind));
        if let Some(which) = self.gather_animation(&unit, &resource) {
            self.start_animation(index, which, false);
        }
        self.stop(index);
        let gatherer = self.unit_mut(index);
        // The goal's attempts count from 0 again (slot 23) and the turn rates stop
        // (`+0x17c..+0x184`), so a long trip's re-plans do not spend the next one's attempts.
        // `SetSpeed(0)` (0054a55b) stops it where it is.
        gatherer.goal.start_over();
        (gatherer.yaw_rate, gatherer.speed) = (0.0, 0.0);
        // The load takes the resource's type and is kept (`EnterGatherResource` 0061029e
        // writes `u+0x38` only): a load of another type is thrown away by MoveToResource's
        // entry (`super::places`), so one kept here comes by another way, a hunt among them,
        // and is counted as the new type, as `FUN_0061624b` adds to it.
        if let Ok(kind) = u8::try_from(kind) {
            gatherer.load_type = kind;
        }
        gatherer.timer_milliseconds = i32::try_from(period).unwrap_or(i32::MAX).max(1);
        // Any gatherer but a fishing boat turns to its resource (`EnterGatherResource` 0061029e).
        if !fishing {
            if let Some(at) = self.index_of(id).filter(|at| *at != index) {
                self.face_unit(index, at);
            }
        }
        assert!(self.units()[crate::map::index(index)].timer_milliseconds >= 1);
        assert_eq!(
            self.units()[crate::map::index(index)].waypoints_left(),
            0,
            "gathering stands still"
        );
    }

    /// The work of a gathering or building citizen each tick (`EEUGGather::virtual_29`,
    /// `EEUGBuildRepair::virtual_29`): the action countdown, and one action when it runs out.
    pub(crate) fn citizen_work(&mut self, index: u32) {
        let unit = &self.units()[crate::map::index(index)];
        assert!(unit.alive);
        let kind = self.class_of(unit).unit_class;
        if !matches!(kind, crate::units::CITIZEN_CLASS | crate::units::FISHING_BOAT_CLASS) {
            return;
        }
        // What is left runs out whatever the citizen does, at least a millisecond a tick; the
        // time it went past the end shortens the next period.
        let tick = self.step_milliseconds_signed().max(1);
        let before = unit.timer_milliseconds;
        let left = if before > 0 { before - tick } else { 0 };
        self.unit_mut(index).timer_milliseconds = left;
        if left <= 0 {
            self.citizen_works(index);
            let after = self.unit_mut(index);
            after.timer_milliseconds = after.timer_milliseconds.max(0);
        }
        assert!(self.units()[crate::map::index(index)].timer_milliseconds >= 0, "none owed");
    }

    /// A citizen's gather or build action, its countdown run out (slot 29 of its head goal).
    fn citizen_works(&mut self, index: u32) {
        let unit = &self.units()[crate::map::index(index)];
        assert!(unit.timer_milliseconds <= 0, "the countdown over");
        match (unit.action, unit.goal.target) {
            (citizen::GATHER_RESOURCE, Target::Gather { resource: Some(id), .. }) => {
                let Some(at) = self.index_of(id) else { return };
                let full = unit.load as f32 >= self.class_of(unit).carry_capacity.max(1.0);
                if full || self.units()[crate::map::index(at)].amount == 0 {
                    return;
                }
                self.gather_once(index, at);
                self.gather_animation_switch(index, id);
            }
            (citizen::REPAIR_BUILDING, Target::Build { site, .. }) => self.build_tick(index, site),
            _ => {}
        }
        assert!(self.units()[crate::map::index(index)].alive);
    }

    /// One tick of building or repairing: RepairBuilding's entry armed the countdown, so the
    /// first action lands a period after it, and each adds the site's share of hit points;
    /// then the countdown re-arms, 1000 ms for a finished site, else the work period.
    pub(super) fn build_tick(&mut self, index: u32, site: u32) {
        let Some(at) = self.index_of(site) else { return };
        // The work is on the head of the site's chain (0060d7a5 follows `+0x1cc` up), so a
        // citizen sent to an open gate's post works on the gate.
        let at = self.chain_head(at);
        let target = self.units()[crate::map::index(at)];
        if !target.alive {
            return;
        }
        let period = self.class_of(&self.units()[crate::map::index(index)]).work_rate;
        let rearm = self.build_period(index, &target);
        let maximum = self.kind(target.owner, target.class).hit_points;
        // While a cinematic plays (`DAT_00918ea0`) the action does no work at all.
        if target.hit_points < maximum && !self.cinematic {
            // The goal counts itself first, then the action's share, corrected at the second
            // action (`virtual_29` 0060d7a5, `ComputeBuildProgress` 0060bf56).
            let before = self.count_builder(index);
            let owner = self.units()[crate::map::index(index)].owner;
            let share = if let Some(missing) = self.instant_share(owner, at) {
                missing
            } else if target.foundation {
                self.build_step(at, period)
            } else {
                self.repair_step(at, index, false)
            };
            let share = self.smooth_share(index, before, share);
            // A Farm (the goal's kept object, `+0x4c`) at one hit point with its paid byte
            // clear is paid now (`virtual_29` 0060d7a5), once: the byte is set, then the
            // builder's owner's `PayCost` (slot 45, 0055be2c) takes the price, affordable or
            // not.
            let kept = self.units()[crate::map::index(index)].goal.target.build_class();
            let unpaid_farm = kept.unwrap_or(target.class) == crate::units::FARM
                && target.hit_points == 1
                && target.foundation
                && target.unpaid;
            if unpaid_farm {
                self.pay_for_farm(owner, at, &target);
            }
            // Only a goal made as a repair (`+0x5a`) pays: a step the builder's owner cannot
            // afford does nothing, and any other is paid by the site's owner.
            let goal = self.units()[crate::map::index(index)].goal.target;
            let repair = matches!(goal, Target::Build { repair: true, .. });
            let gained = if !repair {
                share
            } else if self.affords_repair(owner, &target, share) {
                self.pay_for_repair(&target, share);
                share
            } else {
                0
            };
            self.set_repaired(at, (target.signed_hit_points() + gained).min(i64::from(maximum)));
        }
        // A step to 2 hit points or more begins a waiting foundation (`crate::sight`), and a
        // Wonder's beginning shows its line to the other players (`crate::alerts`).
        if self.begin_site(at) {
            self.note_begun(at);
        }
        let builder = self.unit_mut(index);
        builder.timer_milliseconds = (builder.timer_milliseconds + rearm).max(1);
        // A step never raises a site past its maximum, but a site can stand above it already (a
        // trigger's attribute effect, or a maximum lowered since), and the step leaves it so.
        let after = self.units()[crate::map::index(at)].hit_points;
        assert!(after <= maximum.max(target.hit_points), "no step past the maximum");
        assert!(self.units()[crate::map::index(index)].timer_milliseconds >= 1);
    }

    /// The builders' step leaves the site at `at` with `health` hit points
    /// (`SetHitPoints_00616f30`, which stores the signed number and kills nothing): a negative
    /// second step may leave any building, begun or finished, standing at 0 or below
    /// ([`Unit::spent`]), and a later one raises it again.
    /// Its tiles let everyone through while it has none (005ec317), at once.
    fn set_repaired(&mut self, at: u32, health: i64) {
        let blocked = self.blocker_of(at);
        let site = self.unit_mut(at);
        assert!(site.alive, "a standing site");
        site.set_health(health);
        self.blocking_changed(at, blocked);
        assert!(self.sound(&self.units()[crate::map::index(at)]), "only a building has none");
    }

    /// What a repair step of `share` of `building`'s maximum comes to: the Citizen's whole
    /// price of each resource (`GetCost` with 1.0, so already truncated) times the step's share,
    /// a float, truncated after adding `nudge`. The test adds 0.0001
    /// (`CanAfford_00556faa`, 00556fec) and the payment nothing (`PayCost` 0055be2c, 0055bf1e),
    /// so a share that falls just under a whole amount is asked for and not taken. An amount
    /// past `i32` wraps, as `_ftol` leaves it. `None` for a building with no tech.
    /// The price is `payer`'s: the test asks with the node of the builder's player (00556872),
    /// the payment with the building's owner's, so a civilization's cut is each one's own.
    fn repair_costs(
        &self,
        payer: u8,
        building: &Unit,
        share: f32,
        nudge: f32,
    ) -> Option<[i32; crate::world::STOCKPILE_SLOTS]> {
        let kind = self.kind(building.owner, building.class);
        let tech = crate::techs::find(self.rules.techs, kind.tech_id)?;
        assert!(share.is_finite(), "a share of the building");
        assert!(nudge >= 0.0, "asked for more, never less");
        let full = self.price_at(payer, building.class, tech, Some(crate::units::CITIZEN));
        // `fild`, `fmul`, the test's `fadd`, then `_ftol`, all on the stack.
        let costs = full.map(|c| (X87::load_double(f64::from(c)) * share + nudge).truncate());
        Some(costs)
    }

    /// Whether `player`, the builder's owner, can pay for a step of `gained` hit points of
    /// `building` (`CanAffordRepair_00556854`). It reads the step unsigned (00556881 clears the
    /// high word, 00556888 is `fild qword`), so a second action's negative correction asks for
    /// thousands of times the price: it is refused and does nothing, unless the amount wraps
    /// below 0 in every resource the building costs, when it passes.
    pub(super) fn affords_repair(&self, player: u8, building: &Unit, gained: i64) -> bool {
        let asked = i32::try_from(gained).expect("a step is a share of 32 bits");
        let asked = u32::from_ne_bytes(asked.to_ne_bytes());
        let maximum = self.kind(building.owner, building.class).hit_points.max(1);
        let share = X87::load_double(f64::from(asked)) / X87::load_double(f64::from(maximum));
        let nudge = crate::variant::PRICE_NUDGE;
        let Some(costs) = self.repair_costs(player, building, share.store(), nudge) else {
            return true;
        };
        let stockpile = self.player_state(player).stockpile;
        let holds = (2..costs.len()).all(|r| self.adjust_cost(player, costs[r]) <= stockpile[r]);
        assert!(costs[..2].iter().all(|c| *c == 0), "slots 0 and 1 hold no resource");
        assert!(building.hit_points > 0 || building.spent(), "a standing building");
        holds
    }

    /// The owner of `building` pays for a step of `gained` hit points (`PayCost` 0055be2c with
    /// the step's share, signed: 0060d7a5's `(float)step / (float)maximum`).
    fn pay_for_repair(&mut self, building: &Unit, gained: i64) {
        let maximum = self.kind(building.owner, building.class).hit_points.max(1);
        #[allow(clippy::cast_precision_loss, reason = "hit points")]
        let share = gained as f32 / maximum as f32;
        assert!(share.is_finite(), "a share of a whole that is not 0");
        let Some(costs) = self.repair_costs(building.owner, building, share, 0.0) else { return };
        self.pay_unchecked(building.owner, &costs);
        assert!(!building.foundation, "a finished building");
    }

    /// `player`, the first builder's owner, pays for an unfinished farm at that builder's first
    /// action; the farm is marked paid. `PayCost` (0055be2c) asks what is affordable only to
    /// choose a tech's other payment, so a price the player no longer holds leaves the
    /// stockpile below 0 (`SubtractResource` 0055be18 has no floor).
    fn pay_for_farm(&mut self, player: u8, at: u32, farm: &Unit) {
        self.unit_mut(at).unpaid = false;
        assert_eq!(farm.class, crate::units::FARM, "only farms are paid late");
        assert_eq!(farm.hit_points, 1, "at the first action, before any progress");
        let kind = self.kind(farm.owner, farm.class);
        let Some(tech) = crate::techs::find(self.rules.techs, kind.tech_id) else { return };
        let price = self.price_at(farm.owner, farm.class, tech, Some(crate::units::CITIZEN));
        let adjusted = self.adjusted(player, &price);
        if self.affords_otherwise(player, tech, &adjusted, 1) {
            let _ = self.pay_tech(player, tech, &price);
        } else {
            self.pay_unchecked(player, &price);
        }
    }

    /// `PayCost`'s plain branch (0055befc to 0055bf41): each amount, through the player's cost
    /// hook, off the stockpile with no test.
    fn pay_unchecked(&mut self, player: u8, costs: &[i32; crate::world::STOCKPILE_SLOTS]) {
        assert!(costs[..2].iter().all(|c| *c == 0), "slots 0 and 1 hold no resource");
        for (resource, cost) in costs.iter().enumerate().skip(2) {
            let taken = self.adjust_cost(player, *cost);
            let slot = &mut self.player_state_mut(player).stockpile[resource];
            *slot = slot.wrapping_sub(taken);
        }
    }

    /// Changes a gather goal's resource and storage; `change` gets the current ones and the
    /// mode, and returns the new resource and the new storage with its mode, if any.
    #[allow(clippy::type_complexity)]
    fn set_gather(
        &mut self,
        index: u32,
        change: impl FnOnce(Option<u32>, Option<u32>) -> (Option<u32>, Option<u32>),
    ) {
        let goal = self.units()[crate::map::index(index)].goal;
        if let Target::Gather { resource, storage, mode } = goal.target {
            let (resource, storage) = change(resource, storage);
            self.turn_gather(index, Target::Gather { resource, storage, mode });
        }
        assert!(self.units()[crate::map::index(index)].alive);
    }

    /// AddResourceToStorage's entry: the load is credited to the owner (`FUN_0062f4d3`).
    fn credit_load(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let load = i32::try_from(unit.load).expect("bounded by carry capacity");
        if load > 0 && (2..=6).contains(&unit.load_type) {
            let storage = match unit.goal.target {
                Target::Gather { storage, .. } => storage,
                _ => None,
            };
            let building = storage.and_then(|s| self.unit_or_replaced(s));
            // The bonus reads the resource last taken from (`u+0x1f4`), not the goal's.
            let source = unit.last_gathered.and_then(|r| self.unit(r)).copied();
            // The load scaled by the game variant's factor, then the bonus (`FUN_0062f4d3`).
            let base = self.delivered(load);
            let amount = building.map_or(base, |b| {
                self.with_garrison_bonus((&b, source.as_ref()), (unit.load_type, base))
            });
            assert!(amount >= base, "a bonus only adds");
            // To the building's owner (0062f6de, `[ebp + 0xc]`'s `+0x18`), who is another
            // player when it changed hands while the citizen gathered.
            let owner = building.map_or(unit.owner, |b| b.owner);
            self.credit_delivery(owner, unit.load_type, amount);
        }
        self.unit_mut(index).load = 0;
        assert_eq!(self.units()[crate::map::index(index)].load, 0);
        assert!(load >= 0);
    }

    /// Delivers citizen `index`'s load to the building at `at` (`DeliverResources`
    /// `FUN_0062f4d3`), as RepairBuilding's entry does at a finished site that accepts it, with
    /// the garrison bonus of the resource it last took from (`u+0x1f4`).
    pub(super) fn deliver_to(&mut self, index: u32, at: u32) {
        let unit = self.units()[crate::map::index(index)];
        let building = self.units()[crate::map::index(at)];
        let load = i32::try_from(unit.load).expect("bounded by carry capacity");
        if load > 0 && (2..=6).contains(&unit.load_type) {
            let source = unit.last_gathered.and_then(|r| self.unit(r)).copied();
            let base = self.delivered(load);
            let amount =
                self.with_garrison_bonus((&building, source.as_ref()), (unit.load_type, base));
            assert!(amount >= base, "a bonus only adds");
            self.credit_delivery(building.owner, unit.load_type, amount);
        }
        self.unit_mut(index).load = 0;
        assert_eq!(self.units()[crate::map::index(index)].load, 0);
        assert!(index != at, "a citizen is not a building");
    }

    /// The drop site for unit `index`'s load, by id (`FindDropSite_005ff597(u, new)`,
    /// `crate::behavior::drop_sites`), `new` for FindNewStorage (`FUN_0060fdca`: action 4007).
    fn storage_for(&mut self, index: u32, new: bool) -> Option<u32> {
        let site = self.find_drop_site(index, new).map(|at| self.units()[crate::map::index(at)].id);
        // The storage kept and a granary beside a Farm may be another's by now (005ff60a and
        // 005ff62a ask no owner).
        assert!(site.is_none_or(|s| s != self.units()[crate::map::index(index)].id));
        assert!(site.is_none_or(|s| self.unit(s).is_some_and(|b| b.hit_points > 0)), "standing");
        site
    }
}

/// Whether a citizen at `from` lies more than six tiles from its resource's `centre` and `spot`
/// no farther (`EEUGGather::EnterMoveToWaitingArea` 00610c75 to 00610cd8): the citizen's squared
/// distance is summed on the stack and stored before both comparisons, the spot's is compared
/// unrounded.
fn spot_is_no_farther(from: (f32, f32), spot: (f32, f32), centre: (f32, f32)) -> bool {
    let squared = |point: (f32, f32)| {
        let (dy, dx) = (X87::load(point.1) - centre.1, X87::load(point.0) - centre.0);
        dx * dx + dy * dy
    };
    let distance = squared(from).store();
    assert!(distance >= 0.0, "a square");
    assert!(distance.is_finite(), "a distance on the map");
    distance > super::places::NEAR_SQUARED && squared(spot) <= distance
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::super::{Behaviors, Physics, Stance};
    use super::*;
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;
    use std::vec;

    /// The waiting spot's comparison (00610c97, 00610cd3): these citizens stand about as far from
    /// a resource centred on (10, 10) as the spot, and the squares summed by hand in doubles, the
    /// citizen's then rounded once, put the first three nearer than the spot and the next two
    /// not, where squares rounded one by one say the opposite. Within six tiles it never holds.
    #[test]
    fn a_waiting_spot_is_compared_on_the_stack() {
        for ((x, y), spot, no_farther) in [
            ((0x41c7_3ca3u32, 0x4168_2ea9u32), (20.5f32, 21.5f32), false),
            ((0x4184_6867, 0x41ae_844b), (20.5, 18.5), false),
            ((0x4182_b408, 0x415c_91ea), (16.5, 13.5), false),
            ((0x4131_7d7d, 0x4187_05df), (16.5, 12.5), true),
            ((0x41a5_4a1c, 0x4149_d7bb), (19.5, 15.5), true),
        ] {
            let from = (f32::from_bits(x), f32::from_bits(y));
            assert_eq!(spot_is_no_farther(from, spot, (10.0, 10.0)), no_farther);
        }
        assert!(!spot_is_no_farther((16.0, 10.0), (10.5, 10.5), (10.0, 10.0)), "six tiles");
    }

    /// A citizen's script in the shape of the game's (gather, carry, deliver, find more; build),
    /// written for these tests.
    const SCRIPT: &[u8] = b"
        Idle { BuildingInBuildQueue true(MoveToRepairSite) TakingLightDamage true(FleeDanger) }
        MoveToWaitingArea { ResourceCapacityFilled true(MoveToStorage) ResourceTargetIsTree true(MoveToResource) WaitingAreaInRange true(CheckForOpenPosition) false(PrepareToMove) }
        CheckForOpenPosition { WaitingAreaInRange false(MoveToWaitingArea) OpenPositionAvailable true(MoveToResource) false(WaitForOpenPosition) }
        WaitForOpenPosition { ImAFarmer true(FindFarm) ResourceDepleted true(CheckResourceCapacity) WaitingAreaInRange false(MoveToWaitingArea) }
        FindFarm { FarmNotFound true(WaitForOpenPosition) }
        MoveToResource { ResourceInRange true(GatherResource) false(PrepareToMove) }
        GatherResource { ResourceDepleted true(CheckResourceCapacity) ResourceCapacityFilled true(NotifyWaitingCitizen) ResourceInRange false(PrepareToMove) }
        NotifyWaitingCitizen { StorageDestroyed true(FindNewStorage) false(FindStorage) }
        FindStorage { ResourceCapacityEmpty true(Idle) StorageFound true(MoveToStorage) false(Idle) }
        FindNewStorage { ResourceCapacityEmpty true(Idle) StorageFound true(MoveToStorage) false(Idle) }
        MoveToStorage { StorageDestroyed true(FindNewStorage) StorageInRange true(AddResourceToStorage) false(PrepareToMove) }
        AddResourceToStorage { StorageDestroyed true(FindNewStorage) ResourceCapacityEmpty true(CheckPreviousResource) }
        CheckPreviousResource { ResourceDepleted true(FindNewResource) false(MoveToWaitingArea) }
        CheckResourceCapacity { ResourceCapacityEmpty true(FindNewResource) false(FindStorage) }
        FindNewResource { NewResourceFound true(MoveToWaitingArea) false(FindStorage) }
        PrepareToMove { NoMoreWaypoints true(TurnToUnitFacing) MovePreparationComplete true(Advance) }
        Advance { ArrivedAtMoveWaypoint true(GetNextMoveWaypoint) }
        GetNextMoveWaypoint {
            allof(GoalIsResource,ResourceTargetIsTree,ResourceInRange) true(GatherResource)
            allof(GoalIsStorage,StorageInRange) true(AddResourceToStorage)
            allof(GoalIsWaitingArea,CanUseThisTileAsWaitingArea) true(MoveToWaitingArea)
            NextWaypointRetrieved true(Advance) false(TurnToUnitFacing)
        }
        TurnToUnitFacing { UnitFacingNotRequired true(ReacquireGoal) }
        ReacquireGoal {
            GoalIsWaitingArea true(CheckForOpenPosition)
            GoalIsStorage true(CheckStorageAccessibility) GoalIsResource true(HasResourceGoal)
            GoalIsRepairSite true(CheckRepairSiteAccessibility) GoalIsLocation true(Idle) UnitHasGoal false(Idle)
        }
        CheckStorageAccessibility { StorageDestroyed true(FindNewStorage) StorageInRange true(AddResourceToStorage) false(FindNewStorage) }
        HasResourceGoal { ResourceDepleted true(FindNewResource) ResourceInRange true(GatherResource) false(MoveToWaitingArea) }
        MoveToRepairSite { allof(BuildingRepaired,GoalIsBuild,BuildQueueEmpty) true(TaskSmartCitizen) anyof(BuildingDestroyed,BuildingRepaired) true(Idle) RepairSiteInRange true(RepairBuilding) false(PrepareToMove) }
        CheckRepairSiteAccessibility { allof(BuildingRepaired,GoalIsBuild,BuildQueueEmpty) true(TaskSmartCitizen) anyof(BuildingDestroyed,BuildingRepaired) true(Idle) RepairSiteInRange true(RepairBuilding) false(Idle) }
        CheckBuildSiteVisibility { allof(BuildingRepaired,GoalIsBuild,BuildQueueEmpty) true(TaskSmartCitizen) anyof(BuildingDestroyed,BuildingRepaired) true(Idle) BuildSiteVisible true(Advance) false(Advance) }
        RepairBuilding { allof(BuildingRepaired,GoalIsBuild,BuildQueueEmpty) true(TaskSmartCitizen) anyof(BuildingDestroyed,BuildingRepaired) true(Idle) anyof(CannotAffordRepair,BuildingNotPaidFor) true(InsufficientResources) }
        InsufficientResources { AlwaysTrue true(Idle) }
        TaskSmartCitizen { SmartTaskNotAssigned true(Idle) }
    ";

    /// The citizen's dispatch (005ffb75, 005fec13): ResourceCapacityFilled and FarmNotFound
    /// hold only under a gather goal; OwnerIsHuman and OwnerIsComputer read the owner; the base
    /// switch's TakingLightDamage holds for hit points lost since the last update, which the update
    /// then sees. A goal's action entered with no goal does nothing, and FindStorage with no
    /// goal and no drop site leaves the citizen without one.
    #[test]
    fn the_citizen_hands_its_goals_actions_to_its_goal() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
        let tree = world.spawn(0, 3, 4.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        world.unit_mut(index).load = 1000;
        assert_eq!(world.citizen_condition(index, 4003), Some(false), "no gather goal");
        assert_eq!(world.citizen_condition(index, 4035), Some(false), "no gather goal");
        let target = Target::Gather { resource: Some(tree), storage: None, mode: Mode::Resource };
        world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
        assert_eq!(world.citizen_condition(index, 4003), Some(true), "full");
        assert_eq!(world.citizen_condition(index, 5013), Some(true), "a person's");
        assert_eq!(world.citizen_condition(index, 5014), Some(false), "no computer's");
        let hit_points = world.units()[index as usize].hit_points;
        world.unit_mut(index).seen_hit_points = hit_points;
        assert!(!world.condition(index, 5000), "not hit");
        world.unit_mut(index).hit_points = hit_points - 1;
        assert!(world.condition(index, 5000), "hit since");
        world.clear_goals(index);
        assert_eq!(world.citizen_entry(index, citizen::MOVE_TO_WAITING_AREA), Some(None));
        assert_eq!(world.citizen_entry(index, citizen::FIND_STORAGE), Some(None));
        assert!(!world.units()[index as usize].goal.is_some(), "no drop site, no goal");
    }

    /// GatherOnce's animation switch (00611801): a living animal (unit class 5) is hunted
    /// after the strike, a dead one gathered; a tree (unit class 0) changes nothing.
    #[test]
    fn a_hunter_switches_to_gathering_when_its_animal_dies() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
        let animal = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
        let tree = world.spawn(0, 3, 4.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let animation = |world: &World<'_>| world.units()[crate::map::index(index)].animation;
        world.gather_animation_switch(index, animal);
        assert_eq!(animation(&world), crate::animation::HUNT, "alive: hunted");
        let at = world.index_of(animal).unwrap();
        world.unit_mut(at).hit_points = 0;
        world.gather_animation_switch(index, animal);
        assert_eq!(animation(&world), crate::animation::FORAGE, "dead: gathered");
        world.gather_animation_switch(index, tree);
        assert_eq!(animation(&world), crate::animation::FORAGE, "a tree leaves it");
    }

    fn with_script(body: impl FnOnce(&mut World<'_>)) {
        with_fixture(|_| {}, body);
    }

    /// As `with_script`, with the fixture adjusted by `prepare` first.
    pub(crate) fn with_fixture(
        prepare: impl FnOnce(&mut Fixture),
        body: impl FnOnce(&mut World<'_>),
    ) {
        let (mut actions, mut transitions, mut conditions) = (
            vec![tai::Action::default(); 64],
            vec![tai::Transition::default(); 128],
            vec![0u16; 256],
        );
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let table = tai::load(SCRIPT, &mut |_| None, storage).unwrap();
        assert!(super::super::scriptable(&table));
        let tables = [table];
        let stances = [Stance::default()];
        let mut fixture = Fixture::new();
        // The game's citizens' radius, which their standing points need (`behavior::approach`).
        fixture.classes[2].inner_collision_sphere = 0.3;
        // The citizen is of the citizens' unit class and the town center a building, as a
        // drop site must be (`FindDropSite_005ff597`, `IsDropSiteClass_00404aee`).
        (fixture.classes[2].unit_class, fixture.classes[4].unit_class) = (6, 2);
        prepare(&mut fixture);
        let mut world = fixture.world(3);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        body(&mut world);
    }

    /// `fixture`'s world seeded `seed`, its citizens (class 2) on the script as
    /// [`with_fixture`] sets them up (the citizens' unit class unless given, their radius, the
    /// town center a building), for a test whose fixture is made elsewhere.
    pub(crate) fn on_script(mut fixture: Fixture, seed: u32, body: impl FnOnce(&mut World<'_>)) {
        let (mut actions, mut transitions, mut conditions) = (
            vec![tai::Action::default(); 64],
            vec![tai::Transition::default(); 128],
            vec![0u16; 256],
        );
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let tables = [tai::load(SCRIPT, &mut |_| None, storage).unwrap()];
        let stances = [Stance::default()];
        fixture.classes[2].inner_collision_sphere = 0.3;
        fixture.classes[4].unit_class = 2;
        // A class the test gave a unit class of its own keeps it.
        if fixture.classes[2].unit_class == 0 {
            fixture.classes[2].unit_class = 6;
        }
        let mut world = fixture.world(seed);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        body(&mut world);
    }

    /// Two worlds on the script, each from a fresh fixture adjusted by `prepare`: one seeded 3
    /// to play, one seeded 1 to load a save into.
    pub(crate) fn with_two_worlds(
        prepare: impl Fn(&mut Fixture),
        body: impl FnOnce(&mut World<'_>, &mut World<'_>),
    ) {
        let (mut actions, mut transitions, mut conditions) = (
            vec![tai::Action::default(); 64],
            vec![tai::Transition::default(); 128],
            vec![0u16; 256],
        );
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let tables = [tai::load(SCRIPT, &mut |_| None, storage).unwrap()];
        let stances = [Stance::default()];
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        for fixture in [&mut first, &mut second] {
            fixture.classes[2].inner_collision_sphere = 0.3;
            // As `with_fixture`: a citizen and a building to deliver to.
            (fixture.classes[2].unit_class, fixture.classes[4].unit_class) = (6, 2);
        }
        prepare(&mut first);
        prepare(&mut second);
        let mut played = first.world(3);
        played.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let mut loaded = second.world(1);
        loaded.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        body(&mut played, &mut loaded);
    }

    pub(in crate::behavior) fn order(world: &mut World<'_>, action: Action) {
        let command = Command { tick: world.tick(), player: 0, sequence: world.tick(), action };
        world.submit(command).unwrap();
    }

    /// A scripted citizen fells a tree and delivers all its wood to the town center, counted as
    /// wood gathered, ending with nothing carried.
    #[test]
    fn a_scripted_citizen_gathers_and_delivers() {
        with_script(|world| {
            let citizen = world.spawn(0, 2, 4.5, 6.5, None).unwrap();
            let tree = world.spawn(1, 3, 7.5, 6.5, None).unwrap();
            world.spawn(0, 4, 2.5, 6.5, None).unwrap();
            assert_ne!(world.unit(citizen).unwrap().action, 0, "the citizen is scripted");
            order(world, Action::Gather { unit: citizen, target: tree });
            for _ in 0..3000 {
                world.step();
            }
            assert_eq!(
                world.player(0).unwrap().stockpile[3],
                20,
                "every unit of wood was delivered"
            );
            let wood = world.player(0).unwrap().statistics.last(crate::statistics::GATHERED[1]);
            assert_eq!(wood, 20, "and counted as wood gathered");
            assert_eq!(world.unit(tree).unwrap().amount, 0);
            assert_eq!(world.unit(citizen).unwrap().load, 0);
        });
    }

    /// The delivered load is scaled by the game variant's factor before the stockpile takes it
    /// (`FUN_0062f4d3`: `round(load × variant+0x2c)`): at 1.5 the tree's 20 wood, delivered in
    /// four loads of 5, credit 8 each (7.5 rounded to even), 32 in all where unscaled gives 20.
    #[test]
    fn a_delivery_is_scaled_by_the_variant() {
        with_script(|world| {
            let factor = crate::variant::Variant { delivered_factor: 1.5, ..world.variant() };
            world.set_variant(factor);
            let citizen = world.spawn(0, 2, 4.5, 6.5, None).unwrap();
            let tree = world.spawn(1, 3, 7.5, 6.5, None).unwrap();
            world.spawn(0, 4, 2.5, 6.5, None).unwrap();
            order(world, Action::Gather { unit: citizen, target: tree });
            for _ in 0..3000 {
                world.step();
            }
            assert_eq!(world.player(0).unwrap().stockpile[3], 32, "four loads of 7.5, rounded");
            assert_eq!(world.unit(tree).unwrap().amount, 0);
        });
    }

    /// A citizen's action timer runs at the end of its update, after the transitions
    /// (`EEUCBasicCitizen::UpdateUnit` 005ffd95, last in `EEUCLandCitizen::UpdateUnit`
    /// 006054d6): the tick that enters RepairBuilding arms 1000 ms and already counts this
    /// tick's 50 off, so the first build action lands in the twentieth tick counted from the
    /// entry's, one before the next tick's transitions see it, and the site's hit points (which
    /// the checksum adds) rise in that tick.
    #[test]
    fn a_build_action_lands_in_the_tick_its_timer_runs_out() {
        with_fixture(
            |fixture| fixture.classes[2].work_rate = 1000.0,
            |world| {
                world.set_stockpile(0, [0, 0, 0, 15, 0, 0, 0]);
                let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                order(world, Action::Build { unit: citizen, class: 4, tile: (5, 5) });
                let mut entered = None;
                let mut risen = None;
                let mut laid = 0;
                for _ in 0..2000 {
                    world.step();
                    let unit = *world.unit(citizen).unwrap();
                    let site = world.units().iter().find(|u| u.class == 4).copied();
                    if entered.is_none() && unit.action == citizen::REPAIR_BUILDING {
                        entered = Some(world.tick());
                        laid = site.map_or(0, |s| s.hit_points);
                        assert_eq!(unit.timer_milliseconds, 950, "armed, and this tick counted");
                    } else if entered.is_some() && site.is_some_and(|s| s.hit_points > laid) {
                        risen = Some(world.tick());
                        break;
                    }
                }
                let (entered, risen) = (entered.unwrap(), risen.unwrap());
                assert_eq!(risen - entered, 19, "entered in tick {entered}, built in {risen}");
            },
        );
    }

    /// What is left of a citizen's period runs out whatever it does (`EEUCCitizen::UpdateUnit`
    /// 005ffd95), and stops at 0; a soldier's stays.
    #[test]
    fn a_citizens_period_runs_out_as_it_walks() {
        with_fixture(
            |_| {},
            |world| {
                let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                let soldier = world.spawn(0, 1, 7.5, 4.5, None).unwrap();
                for id in [citizen, soldier] {
                    let index = world.index_of(id).unwrap();
                    world.unit_mut(index).timer_milliseconds = 120;
                }
                world.order_move(0, citizen, (6, 6));
                let mut seen = [0i32; 4];
                for left in &mut seen {
                    world.step();
                    *left = world.unit(citizen).unwrap().timer_milliseconds;
                }
                assert_eq!(seen, [70, 20, 0, 0], "a tick at a time, never owed");
                assert_eq!(
                    world.unit(soldier).unwrap().timer_milliseconds,
                    120,
                    "not a land unit's"
                );
            },
        );
    }

    /// A scripted citizen lays a foundation and builds it to full health.
    #[test]
    fn a_scripted_citizen_builds() {
        with_script(|world| {
            world.set_stockpile(0, [0, 0, 0, 15, 0, 0, 0]);
            let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
            order(world, Action::Build { unit: citizen, class: 4, tile: (5, 5) });
            for _ in 0..2000 {
                world.step();
            }
            let site = world.units().iter().find(|u| u.class == 4).copied().unwrap();
            assert!(!site.foundation, "finished");
            assert_eq!(site.hit_points, 600);
            assert_eq!(world.unit(citizen).unwrap().action, action::IDLE);
        });
    }

    /// Under the instant-build cheat (`+0xb41`, `crate::cheats`) the builder's first action
    /// restores every missing hit point (`ComputeBuildProgress` 0060bf56): the site goes from
    /// its laying straight to full health, long before the plain build's last action.
    #[test]
    fn the_instant_build_cheat_finishes_a_site_in_one_action() {
        let finish = |instant: bool| {
            let mut done = (0u32, 0u32);
            with_script(|world| {
                world.players[0].instant_build = instant;
                world.set_stockpile(0, [0, 0, 0, 15, 0, 0, 0]);
                let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                order(world, Action::Build { unit: citizen, class: 4, tile: (5, 5) });
                for _ in 0..2000 {
                    world.step();
                    let Some(site) = world.units().iter().find(|u| u.class == 4) else { continue };
                    if site.hit_points >= 600 {
                        done.0 = world.tick();
                        break;
                    }
                    done.1 = done.1.max(site.hit_points);
                }
            });
            done
        };
        let (instant, before) = finish(true);
        let (plain, plain_before) = finish(false);
        assert!(instant > 0 && plain > 0, "both finish");
        assert!(before <= 1, "nothing between laying and full health: {before}");
        assert!(plain_before > 1, "the plain build climbs");
        assert!(instant < plain, "sooner: {instant} against {plain}");
    }

    /// A farm (here a town center under the Farm's object 42) is not paid at placement but at
    /// its builder's first action, which then makes progress; with nothing to pay with, the
    /// farm stays at 1 hit point, and BuildingNotPaidFor sends the builder through
    /// InsufficientResources to Idle, its goal dropped.
    #[test]
    fn farms_are_paid_when_work_starts() {
        let farm = crate::units::FARM;
        let prepare = |fixture: &mut Fixture| {
            let mut class = fixture.classes[4];
            class.tech_id = 9600;
            fixture.classes.resize(usize::from(farm) + 1, crate::classes::Class::default());
            fixture.classes[usize::from(farm)] = class;
            fixture.techs.push(crate::techs::Tech {
                id: 9600,
                costs: [0, 0, 0, 10, 0, 0, 0],
                build_milliseconds: 9000,
                object: i32::from(farm),
                producers: [2, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            });
        };
        for (wood, paid) in [(10, true), (0, false)] {
            with_fixture(prepare, |world| {
                world.set_stockpile(0, [0, 0, 0, wood, 0, 0, 0]);
                let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                order(world, Action::Build { unit: citizen, class: farm, tile: (5, 5) });
                world.step();
                let site = world.units().iter().find(|u| u.class == farm).copied().unwrap();
                assert_eq!(world.player(0).unwrap().stockpile[3], wood, "not paid at placement");
                for _ in 0..200 {
                    world.step();
                }
                let site = *world.unit(site.id).unwrap();
                assert_eq!(world.player(0).unwrap().stockpile[3], 0, "paid at the first action");
                assert_eq!(site.hit_points > 1, paid, "progress only once paid");
                let builder = *world.unit(citizen).unwrap();
                if !paid {
                    assert_eq!(builder.action, action::IDLE, "insufficient resources");
                    assert_eq!(builder.goal, Goal::default(), "the build goal dropped");
                }
            });
        }
    }

    /// The repair rate is the builder's, not the building's (`FUN_0060bf56` reads the builder's
    /// stats `+0x140`), and an action restores at least 1. As in the user's data, the town
    /// center's own rate is 0: a citizen of rate 1 restores ceil(0.01 x 600) = 6 an action, and
    /// one of rate 0 still 1. Before, the port read the building's 0 and nothing was repaired,
    /// so a computer player's repairers stood at a damaged building for good and it ran out of
    /// free citizens to build with. The same twice.
    #[test]
    fn the_builder_s_rate_repairs_at_least_one() {
        let mut runs = std::vec![];
        for (rate, each) in [(1.0, 6), (0.0, 1), (1.0, 6)] {
            with_fixture(
                |fixture| {
                    fixture.classes[4].repair_rate = 0.0;
                    fixture.classes[2].repair_rate = rate;
                },
                |world| {
                    world.set_stockpile(0, [0, 0, 0, 10, 0, 0, 0]);
                    let hall = world.spawn(0, 4, 5.5, 5.5, Some(300)).unwrap();
                    let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                    let at = world.index_of(hall).unwrap();
                    let by = world.index_of(citizen).unwrap();
                    assert_eq!(world.repair_step(at, by, true), each, "one builder's action");
                    order(world, Action::Construct { unit: citizen, target: hall });
                    for _ in 0..200 {
                        world.step();
                    }
                    let health = world.unit(hall).unwrap().hit_points;
                    assert!(
                        health > 300 && (health - 300) % each == 0,
                        "{each} an action: {health}"
                    );
                    runs.push(world.checksum());
                },
            );
        }
        assert_eq!(runs[0], runs[2], "the same game twice");
    }

    /// A repair asks for more than it takes: at 3 of 600 hit points an action the share of 200
    /// wood is a float just under 0.005, so the payment (`PayCost`, 0055bf1e) truncates
    /// 0.99999998 to 0 while the test (`CanAfford`, 00556fec) adds 0.0001 and asks for 1. With 1
    /// wood the town center is repaired for nothing; with none, not at all.
    #[test]
    fn a_repair_takes_the_truncated_share_and_asks_for_the_nudged_one() {
        for (wood, repaired) in [(1, true), (0, false)] {
            with_fixture(
                |fixture| {
                    fixture.classes[2].repair_rate = 0.5;
                    let hall = fixture.classes[4].tech_id;
                    let tech = fixture.techs.iter_mut().find(|t| t.id == hall).expect("its tech");
                    tech.costs[3] = 200;
                },
                |world| {
                    world.set_stockpile(0, [0, 0, 0, wood, 0, 0, 0]);
                    let hall = world.spawn(0, 4, 5.5, 5.5, Some(300)).unwrap();
                    let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                    order(world, Action::Construct { unit: citizen, target: hall });
                    for _ in 0..200 {
                        world.step();
                    }
                    assert_eq!(world.unit(hall).unwrap().hit_points > 300, repaired);
                    assert_eq!(world.player(0).unwrap().stockpile[3], wood, "nothing taken");
                },
            );
        }
    }

    /// Repairing another player's building asks for the price the builder's player pays
    /// (`CanAffordRepair` reads its own tech tree, 00556872) and takes the owner's from the
    /// owner: with the hall half price for the builder, 50 wood covers a whole repair of a hall
    /// of 100, and 49 does not, whatever the owner holds; the owner pays 100.
    #[test]
    fn a_repair_is_asked_at_the_builders_price_and_paid_at_the_owners() {
        with_fixture(
            |fixture| {
                let hall = fixture.classes[4].tech_id;
                let tech = fixture.techs.iter_mut().find(|t| t.id == hall).expect("its tech");
                tech.costs[3] = 100;
            },
            |world| {
                let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let hall = *world.unit(hall).unwrap();
                world.stats_mut(0, 4).cost_cut = 0.5;
                for (wood, affords) in [(50, true), (49, false)] {
                    world.set_stockpile(0, [0, 0, 0, wood, 0, 0, 0]);
                    assert_eq!(world.affords_repair(0, &hall, 600), affords, "{wood} wood");
                }
                world.set_stockpile(1, [0, 0, 0, 120, 0, 0, 0]);
                world.pay_for_repair(&hall, 600);
                assert_eq!(world.player(1).unwrap().stockpile[3], 20, "its own price");
                assert_eq!(world.player(0).unwrap().stockpile[3], 49, "the builder's keeps its");
            },
        );
    }

    /// A repair's second action is twice its share less its first (`ComputeBuildProgress`
    /// 0060bf56): 12 hit points short, at 10 an action, it is 2·2 − 10 = −6. `CanAffordRepair`
    /// reads that unsigned (00556881), so a hall of 600 hit points and 200 wood is asked
    /// 1,431,655,763 wood and nothing happens; one of 400 wood is asked twice that, which wraps
    /// below 0, so the step is taken: 6 hit points go, and 3 wood come back (the float -0.01 times
    /// 400, truncated).
    #[test]
    fn a_negative_repair_step_is_asked_for_unsigned() {
        for (price, steps) in [
            (200, &[(588, 20), (598, 17), (600, 17)][..]),
            (400, &[(588, 20), (598, 14), (592, 17), (600, 12)][..]),
        ] {
            with_fixture(
                |fixture| {
                    fixture.classes[2].repair_rate = 1.6;
                    let hall = fixture.classes[4].tech_id;
                    let tech = fixture.techs.iter_mut().find(|t| t.id == hall).expect("its tech");
                    tech.costs[3] = price;
                },
                |world| {
                    world.set_stockpile(0, [0, 0, 0, 20, 0, 0, 0]);
                    let hall = world.spawn(0, 4, 5.5, 5.5, Some(588)).unwrap();
                    let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                    order(world, Action::Construct { unit: citizen, target: hall });
                    let mut seen = vec![(588, 20)];
                    for _ in 0..400 {
                        world.step();
                        let health = world.unit(hall).unwrap().hit_points;
                        let now = (health, world.player(0).unwrap().stockpile[3]);
                        if seen.last() != Some(&now) {
                            seen.push(now);
                        }
                    }
                    assert_eq!(seen, steps, "a price of {price}");
                },
            );
        }
    }

    /// A farm's price is taken whether or not its player still holds it (`PayCost` 0055befc):
    /// the stockpile goes below 0, by the builder's owner.
    #[test]
    fn a_farm_is_paid_for_below_nothing() {
        let farm = crate::units::FARM;
        let prepare = |fixture: &mut Fixture| {
            let class = fixture.classes[4];
            fixture.classes.resize(usize::from(farm) + 1, crate::classes::Class::default());
            fixture.classes[usize::from(farm)] = class;
        };
        with_fixture(prepare, |world| {
            world.set_stockpile(0, [0, 0, 0, 4, 0, 0, 0]);
            let site = world.spawn(1, farm, 5.5, 5.5, Some(1)).unwrap();
            let at = world.index_of(site).unwrap();
            world.unit_mut(at).unpaid = true;
            let laid = *world.unit(site).unwrap();
            world.pay_for_farm(0, at, &laid);
            assert_eq!(world.player(0).unwrap().stockpile[3], 4 - 10, "10 wood all the same");
            assert!(!world.unit(site).unwrap().unpaid, "paid");
        });
    }

    /// A citizen repairs a finished town center at half health: with its repair rate of 10, each
    /// action restores 60 of its 600 hit points and costs a tenth of its 10 wood, 1; with no
    /// wood, nothing is repaired.
    #[test]
    fn repairs_cost_their_share() {
        for (wood, repaired) in [(10, true), (0, false)] {
            with_fixture(
                |fixture| fixture.classes[2].repair_rate = 10.0,
                |world| {
                    world.set_stockpile(0, [0, 0, 0, wood, 0, 0, 0]);
                    let hall = world.spawn(0, 4, 5.5, 5.5, Some(300)).unwrap();
                    let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                    order(world, Action::Construct { unit: citizen, target: hall });
                    for _ in 0..200 {
                        world.step();
                    }
                    let health = world.unit(hall).unwrap().hit_points;
                    let spent = wood - world.player(0).unwrap().stockpile[3];
                    if repaired {
                        assert!(health > 300 && (health - 300) % 60 == 0, "60 an action: {health}");
                        assert_eq!(
                            spent,
                            i32::try_from((health - 300) / 60).unwrap(),
                            "1 wood each"
                        );
                    } else {
                        assert_eq!((health, spent), (300, 0), "no wood, no repair");
                    }
                },
            );
        }
    }

    /// The hit points of a town center of 600 that `citizens` citizens repair from 592, each
    /// change in order, with its price `wood` and the player's 500 wood; 6 an action alone.
    fn repairs_seen(wood: i32, citizens: u16) -> vec::Vec<(u32, i32)> {
        let mut seen = vec::Vec::new();
        with_fixture(
            |fixture| {
                fixture.classes[2].repair_rate = 1.0;
                let hall = fixture.classes[4].tech_id;
                let tech = fixture.techs.iter_mut().find(|t| t.id == hall).unwrap();
                tech.costs[3] = wood;
            },
            |world| {
                world.set_stockpile(0, [0, 0, 0, 500, 0, 0, 0]);
                let hall = world.spawn(0, 4, 5.5, 5.5, Some(592)).unwrap();
                for at in 0..citizens {
                    let x = 4.5 + f32::from(at);
                    let citizen = world.spawn(0, 2, x, 3.5, None).unwrap();
                    order(world, Action::Construct { unit: citizen, target: hall });
                    // One order a tick: the helper numbers each the same.
                    world.step();
                }
                for _ in 0..400 {
                    world.step();
                    let wood = world.player(0).unwrap().stockpile[3];
                    let now = (world.unit(hall).unwrap().hit_points, wood);
                    if seen.last() != Some(&now) {
                        seen.push(now);
                    }
                }
            },
        );
        seen
    }

    /// A lightly damaged building's second repair action is negative: 8 missing, 6 restored,
    /// then 2·2 − 6 = −2. The original asks what the step costs as if it were unsigned
    /// (00556881): with a price it is refused and nothing changes, no hit points lost and no
    /// wood given back; with none, as a gate has, the hit points go (0060d7a5).
    #[test]
    fn a_negative_repair_step_is_taken_only_where_it_is_free() {
        let priced: vec::Vec<u32> = repairs_seen(10, 1).iter().map(|s| s.0).collect();
        assert_eq!(priced, [592, 598, 600], "the second action did nothing");
        assert!(repairs_seen(10, 1).windows(2).all(|w| w[1].1 <= w[0].1), "no wood back");
        let free: vec::Vec<(u32, i32)> = repairs_seen(0, 1);
        assert_eq!(free[..3], [(592, 500), (598, 500), (596, 500)], "two taken back");
        assert_eq!(free.last(), Some(&(600, 500)), "and repaired in the end");
    }

    /// Each citizen's goal has its own second action (`+0x54`, `+0x59` of the goal), so two
    /// citizens each take their correction once.
    #[test]
    fn each_repairer_takes_its_own_negative_step() {
        let lost =
            |citizens| repairs_seen(0, citizens).windows(2).filter(|w| w[1].0 < w[0].0).count();
        assert_eq!((lost(1), repairs_seen(0, 2).last()), (1, Some(&(600, 500))));
        assert!(lost(2) <= 2, "once for each at most");
    }

    /// The step is made on the head of the site's chain (0060d7a5 walks `+0x1cc` up from the
    /// goal's unit): a citizen whose goal is a post of an open gate restores the gate's head.
    #[test]
    fn a_step_on_a_post_restores_the_gates_head() {
        crate::behavior::gates::tests::with_gate(|world| {
            let parts = crate::behavior::gates::tests::gate_at(world, 1, (6, 5));
            let (post, head) = (parts[4], world.index_of(parts[2]).unwrap());
            assert_eq!(world.chain_head(world.index_of(post).unwrap()), head, "the gate heads it");
            let maximum = world.unit(parts[2]).unwrap().hit_points;
            world.unit_mut(head).hit_points = maximum - 1;
            let whole = world.unit(post).unwrap().hit_points;
            let citizen = world.spawn(1, 2, 9.5, 6.5, None).unwrap();
            let index = world.index_of(citizen).unwrap();
            world.unit_mut(index).goal =
                Goal { target: Target::build(post, true, 4), player: true, attempts: 0 };
            world.unit_mut(index).timer_milliseconds = 1;
            world.build_tick(index, post);
            assert_eq!(world.unit(parts[2]).unwrap().hit_points, maximum, "the head restored");
            assert_eq!(world.unit(post).unwrap().hit_points, whole, "the post as it was");
        });
    }

    /// A negative step never ends a building (`SetHitPoints_00616f30`): at 5 hit points, a large
    /// one leaves it standing below 0, a site as well as a finished one (0060bf56 asks neither),
    /// where a later step raises it from. Meanwhile it lets everyone through (005ec317), a save
    /// keeps it, a save written from the world alone gives its signed share (00616eec), and the
    /// game goes on.
    #[test]
    fn a_negative_step_leaves_a_building_standing() {
        for finished in [true, false] {
            left_below_nothing(finished);
        }
    }

    /// [`a_negative_step_leaves_a_building_standing`] for a building `finished` or a site.
    fn left_below_nothing(finished: bool) {
        with_fixture(
            |fixture| {
                fixture.classes[4].blocks = true;
                fixture.classes[2].repair_rate = 1.0;
                let hall = fixture.classes[4].tech_id;
                fixture.techs.iter_mut().find(|t| t.id == hall).unwrap().costs[3] = 0;
            },
            |world| {
                let hall = world.spawn(0, 4, 5.5, 5.5, Some(5)).unwrap();
                let at = world.index_of(hall).unwrap();
                (world.unit_mut(at).foundation, world.unit_mut(at).begun) = (!finished, true);
                world.count_blockers();
                let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                assert!(world.map().blocked(5, 5, false), "it blocks");
                let work = crate::behavior::Work { counted: true, smoothed: false, first: 5000 };
                let target = Target::Build { site: hall, repair: finished, work, class: 4 };
                world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
                world.unit_mut(index).timer_milliseconds = 1;
                world.build_tick(index, hall);
                let left = *world.unit(hall).unwrap();
                assert!(left.spent() && left.sunk > 0, "{}", left.signed_hit_points());
                assert_eq!(left.foundation, !finished);
                assert!(!world.map().blocked(5, 5, false), "it lets everyone through");
                let full = world.kind(0, 4).hit_points;
                let share = crate::save_record::signed_ratio(&left, full);
                assert_eq!(i64::from(left.sunk), -crate::conversion::loaded_health(full, share));
                let mut bytes = std::vec![0u8; 1 << 22];
                let length = crate::save::save(world, &mut bytes).unwrap() as usize;
                crate::save::load(world, &bytes[..length]).unwrap();
                assert_eq!(world.unit(hall).unwrap().sunk, left.sunk, "a save keeps it");
                world.unit_mut(index).goal = Goal::default();
                for _ in 0..20 {
                    world.step();
                }
                assert!(world.unit(hall).unwrap().spent(), "it stands on");
                let target = Target::build(hall, finished, 4);
                world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
                world.unit_mut(index).timer_milliseconds = 1;
                world.build_tick(index, hall);
                let raised = world.unit(hall).unwrap();
                assert!(raised.signed_hit_points() > left.signed_hit_points(), "raised again");
            },
        );
    }

    /// A fishing boat (the citizen made unit class 22) fishes out a fish and carries every
    /// catch to the Dock (36), never to the town center nearer the fish; with the fish gone it
    /// takes the other fish (unit class 4), not the berry bush nearer the dock.
    #[test]
    fn fishing_boats_fish_and_deliver_to_docks() {
        let prepare = |fixture: &mut Fixture| {
            let boat = &mut fixture.classes[2];
            boat.unit_class = crate::units::FISHING_BOAT_CLASS;
            boat.gather_milliseconds = [0, 0, 0, 0, 500, 0, 0];
            let fish = crate::classes::Class {
                unit_class: crate::units::BOAT_RESOURCE_CLASS,
                resource_type: 2,
                resource_amount: 10,
                ..fixture.classes[3]
            };
            let bush = crate::classes::Class { unit_class: 0, ..fish };
            let dock =
                crate::classes::Class { resource_type: 2, tile_size: 1, ..fixture.classes[4] };
            fixture.classes.resize(66, crate::classes::Class::default());
            (fixture.classes[5], fixture.classes[6], fixture.classes[36]) = (fish, bush, dock);
        };
        with_fixture(prepare, |world| {
            // The boat's player sees: the world's sight is off in a new game.
            world.set_sight(0, true);
            let boat = world.spawn(0, 2, 5.5, 6.5, None).unwrap();
            let first = world.spawn(1, 5, 7.5, 6.5, None).unwrap();
            let second = world.spawn(1, 5, 4.5, 8.5, None).unwrap();
            let bush = world.spawn(1, 6, 6.5, 8.5, None).unwrap();
            let hall = world.spawn(0, 4, 3.5, 6.5, None).unwrap();
            world.spawn(0, 36, 8.5, 2.5, None).unwrap();
            order(world, Action::Gather { unit: boat, target: first });
            for _ in 0..6000 {
                world.step();
                if let Target::Gather { storage: Some(s), .. } =
                    world.unit(boat).unwrap().goal.target
                {
                    assert_ne!(s, hall, "a boat never delivers to the town center");
                }
            }
            assert_eq!(world.player(0).unwrap().stockpile[2], 20, "both fish delivered");
            assert_eq!(world.unit(first).unwrap().amount, 0);
            assert_eq!(world.unit(second).unwrap().amount, 0, "the second fish was taken");
            assert_eq!(world.unit(bush).unwrap().amount, 10, "the bush was left alone");
        });
    }

    /// A fishing boat whose Dock lies past the bounded search's reach (`LOCAL_REACH`, 50
    /// tiles) still delivers: the bounded path it is given first ends short of the Dock, and
    /// only a delivered full path is judged (`CheckPathReachesTarget_00611065`, called by
    /// `InstallDeliveredPath_004a2b29` and not by `DeliverPath`'s plain branch 004a32c0), so it
    /// does not go Idle on the way (the food campaign's boat at fish 362,
    /// `notes/private/campaigns.md`).
    #[test]
    fn a_boat_carries_its_catch_to_a_far_dock() {
        let prepare = |fixture: &mut Fixture| {
            let classes = fixture.classes.clone();
            *fixture = Fixture::sized(40);
            fixture.classes = classes;
            let boat = &mut fixture.classes[2];
            boat.unit_class = crate::units::FISHING_BOAT_CLASS;
            boat.gather_milliseconds = [0, 0, 0, 0, 500, 0, 0];
            let fish = crate::classes::Class {
                unit_class: crate::units::BOAT_RESOURCE_CLASS,
                resource_type: 2,
                resource_amount: 10,
                ..fixture.classes[3]
            };
            let dock =
                crate::classes::Class { resource_type: 2, tile_size: 1, ..fixture.classes[4] };
            fixture.classes.resize(66, crate::classes::Class::default());
            (fixture.classes[5], fixture.classes[36]) = (fish, dock);
        };
        with_fixture(prepare, |world| {
            // Along the middle row: the map's corners are off the map.
            let boat = world.spawn(0, 2, 12.5, 40.5, None).unwrap();
            let fish = world.spawn(1, 5, 14.5, 40.5, None).unwrap();
            let dock = world.spawn(0, 36, 70.5, 40.5, None).unwrap();
            order(world, Action::Gather { unit: boat, target: fish });
            let mut carried = false;
            for _ in 0..20_000 {
                world.step();
                let unit = *world.unit(boat).unwrap();
                if let Target::Gather { storage: Some(s), .. } = unit.goal.target {
                    assert_eq!(s, dock, "the only Dock");
                    carried |= unit.x > 40.0;
                }
                if world.player(0).unwrap().stockpile[2] == 10 {
                    break;
                }
            }
            assert!(carried, "the boat sailed most of the way with its catch");
            assert_eq!(world.player(0).unwrap().stockpile[2], 10, "the catch delivered");
            assert_eq!(world.unit(fish).unwrap().amount, 0, "the fish taken");
        });
    }

    /// Food's gather slot follows its source (`FUN_00636c96`): a forage bush (a simple
    /// resource, unit class 1) takes the unowned slot, a farm (a building, unit class 2) the
    /// other slot, and an animal (complex, not a building) the owned one; object 0xdf is complex
    /// whatever its class. Wood keeps its own slot, and a gatherer without a slot's time can't.
    #[test]
    fn food_slots_follow_their_source() {
        let citizen = crate::classes::Class {
            gather_milliseconds: [4400, 0, 0, 0, 3500, 5200, 4600],
            ..crate::classes::Class::default()
        };
        let food = |unit_class| crate::classes::Class {
            unit_class,
            resource_type: 2,
            ..crate::classes::Class::default()
        };
        let slot = |class: crate::classes::Class, object| {
            crate::units::gather_slot((&class, object), class.resource_type, &citizen)
        };
        assert_eq!(slot(food(1), 7), Some(5), "a bush");
        assert_eq!(slot(food(2), crate::units::FARM), Some(6), "a farm");
        assert_eq!(slot(food(5), 7), Some(4), "an animal");
        assert_eq!(slot(food(1), 0xdf), Some(4), "object 0xdf is complex");
        let wood = crate::classes::Class { resource_type: 3, ..food(1) };
        assert_eq!(slot(wood, 7), Some(0), "wood");
        let stone = crate::classes::Class { resource_type: 4, ..food(1) };
        assert_eq!(slot(stone, 7), None, "no stone time, no stone");
    }

    /// A blocking two-by-two building stands between a citizen and where it is sent: the
    /// citizen walks around it, never setting foot on its tiles, and gets there.
    #[test]
    fn walkers_go_around_buildings() {
        with_fixture(
            |fixture| {
                fixture.classes[4].blocks = true;
                fixture.classes[4].tile_size = 2;
                // A walker of no radius: the port's waypoint arrival reads the radius
                // (`crate::motion`), and this test is about the path, not the arrival.
                fixture.classes[2].inner_collision_sphere = 0.0;
            },
            |world| {
                world.spawn(0, 4, 6.0, 6.0, None).unwrap();
                let walker = world.spawn(0, 2, 3.5, 6.5, None).unwrap();
                order(world, Action::Move { unit: walker, goal: (8, 6) });
                for _ in 0..600 {
                    world.step();
                    let (x, y) = world.unit(walker).unwrap().tile();
                    assert!(
                        !((5..=6).contains(&x) && (5..=6).contains(&y)),
                        "on the building at {x}, {y}"
                    );
                }
                assert_eq!(world.unit(walker).unwrap().tile(), (8, 6), "it got there");
            },
        );
    }

    /// A forage bush (object 55, a simple food resource) with plenty of food, and a citizen
    /// that gathers it in half a second; both added to the fixture.
    fn with_bush(fixture: &mut Fixture) {
        fixture.classes[2].gather_milliseconds[5] = 500;
        // A citizen's radius and a bush's as the game's are, so that the standing point a
        // path ends on (`SnapLastWaypoint` 005ee3d2) lies within the gather reach.
        fixture.classes[2].inner_collision_sphere = 0.3;
        let bush = crate::classes::Class {
            resource_type: 2,
            resource_amount: 400,
            inner_collision_sphere: 0.5,
            unit_class: 1,
            ..fixture.classes[3]
        };
        fixture.classes.resize(56, crate::classes::Class::default());
        fixture.classes[55] = bush;
    }

    /// Eight citizens sent to one forage bush; returns the world's checksum and generator state
    /// after `ticks`, checking every tick that player 0 never holds more than six places on it
    /// (`dbworld` row 22), that its count is the citizens holding a place, and that some
    /// citizen waited for a place.
    fn eight_on_a_bush(world: &mut World<'_>, ticks: u32) -> (u64, u32) {
        let bush = world.spawn(1, 55, 6.5, 7.5, None).unwrap();
        world.spawn(0, 4, 3.5, 6.5, None).unwrap();
        let mut citizens = [0u32; 8];
        for (slot, at) in citizens.iter_mut().zip(0u8..) {
            let (x, y) = (4.5 + f32::from(at % 4), 3.5 + f32::from(at / 4));
            *slot = world.spawn(0, 2, x, y, None).unwrap();
        }
        for unit in citizens {
            order(world, Action::Gather { unit, target: bush });
            world.step();
        }
        let (mut waited, mut woken) = (false, false);
        let mut waiting = [false; 8];
        for _ in 0..ticks {
            world.step();
            for (was, id) in waiting.iter_mut().zip(citizens) {
                let unit = *world.unit(id).unwrap();
                woken |= *was && unit.place == Some(bush);
                *was = unit.action == citizen::WAIT_FOR_OPEN_POSITION;
            }
            let holding = world.units().iter().filter(|u| u.place == Some(bush)).count();
            assert!(holding <= 6, "six places at most: {holding}");
            assert_eq!(world.workers(bush) as usize, holding, "the count is the holders");
            waited |= world.units().iter().any(|u| u.action == citizen::WAIT_FOR_OPEN_POSITION);
        }
        assert!(waited, "two of the eight waited for a place");
        assert!(woken, "a waiter was woken into a freed place");
        assert!(world.player(0).unwrap().stockpile[2] > 0, "food was delivered");
        (world.checksum(), world.random_state())
    }

    /// Worker places (`OpenPositionAvailable`, `SetWorkerPlace`): eight citizens on a bush with
    /// six places; the two left over wait, and each place given up wakes one. Two runs from
    /// the same seed end in the same state, waking draws included.
    #[test]
    fn a_bush_takes_six_workers_and_the_rest_wait() {
        let mut runs = [(0u64, 0u32); 2];
        for run in &mut runs {
            with_fixture(with_bush, |world| *run = eight_on_a_bush(world, 1500));
        }
        assert_eq!(runs[0], runs[1], "the same seed, the same game");
    }

    /// The places formula: a one-tile resource has twelve ring places (eight side, four
    /// corner), capped at six; a blocking building over its ring takes them away one object
    /// a tile. A corner between two walls (unit set 9, `BothTilesHoldWalls_006310f1`) is no
    /// place at all; one between two other buildings still is.
    #[test]
    fn places_follow_the_ring() {
        places_between(false, 3);
        places_between(true, 5);
    }

    /// The places of a bush with three buildings round it, walls when `walls`, the last of
    /// which leaves `left`.
    fn places_between(walls: bool, left: u32) {
        let prepare = |fixture: &mut Fixture| {
            with_bush(fixture);
            fixture.classes[4].blocks = true;
            fixture.classes[4].tile_size = 3;
            if walls {
                let set = usize::try_from(crate::repair_sites::WALL_SET).unwrap();
                let sets = fixture.sets.len().max(set + 1);
                fixture.sets.resize(sets, [0; crate::effects::SET_WORDS]);
                fixture.sets[set][0] |= 1 << 4;
            }
        };
        with_fixture(prepare, |world| {
            let citizen = world.spawn(0, 2, 4.5, 3.5, None).unwrap();
            let index = world.index_of(citizen).unwrap();
            let bush = world.spawn(1, 55, 6.5, 6.5, None).unwrap();
            assert!(world.open_position(index, bush), "free");
            let citizen_unit = *world.unit(citizen).unwrap();
            let found = *world.unit(bush).unwrap();
            assert_eq!(world.places_on(&citizen_unit, &found), 6, "twelve, capped at six");
            // Town centers over the ring's left and right columns: a side tile and two
            // corners each, six objects, six places.
            world.spawn(0, 4, 4.5, 6.5, None).unwrap();
            world.spawn(0, 4, 8.5, 6.5, None).unwrap();
            assert_eq!(world.places_on(&citizen_unit, &found), 6, "twelve less six");
            // A third over the top row has the two top corners between two buildings. They
            // stay: twelve less the nine objects. Between walls they drop out: eight side
            // places and two corners, less the five objects on those tiles.
            world.spawn(0, 4, 6.5, 4.5, None).unwrap();
            assert_eq!(world.places_on(&citizen_unit, &found), left, "walls {walls}");
        });
    }

    /// The places are counted from the tiles' lists as they stand and unsigned (00610f90
    /// `dec`, 0061102e `cmp; jb`): each of these buildings covers three ring tiles, so four
    /// leave twelve less twelve, none, and a fifth less than none, which reads as more than six.
    /// A building with no hit points left lets the citizen through (005ec317) at once.
    #[test]
    fn places_below_none_wrap_to_six() {
        let prepare = |fixture: &mut Fixture| {
            with_bush(fixture);
            (fixture.classes[4].blocks, fixture.classes[4].tile_size) = (true, 3);
        };
        with_fixture(prepare, |world| {
            let citizen = world.spawn(0, 2, 6.5, 3.5, None).unwrap();
            let bush = world.spawn(1, 55, 6.5, 6.5, None).unwrap();
            let citizen = *world.unit(citizen).unwrap();
            let bush = *world.unit(bush).unwrap();
            let mut last = 0;
            for (buildings, places) in [(1u32, 6), (2, 6), (3, 3), (4, 0), (5, 6)] {
                last = world.spawn(0, 4, 4.5, 6.5, None).unwrap();
                assert_eq!(world.places_on(&citizen, &bush), places, "{buildings} buildings");
            }
            let at = world.index_of(last).unwrap();
            world.unit_mut(at).hit_points = 0;
            assert_eq!(world.places_on(&citizen, &bush), 0, "the spent one does not count");
        });
    }

    /// BuildingRepaired (0060bd19) of a finished site answers yes only under the head goal
    /// (0060be48, `cmp [ebx + 0x1f0], ebp`): behind an auto waypoint the order does not hold it,
    /// though it finishes the site, and the citizen keeps walking its waypoints.
    #[test]
    fn a_site_finished_during_the_walk_does_not_stop_it() {
        for walking in [false, true] {
            with_fixture(
                |_| {},
                |world| {
                    let citizen = world.spawn(0, 2, 6.5, 3.5, None).unwrap();
                    let town = world.spawn(0, 4, 6.5, 7.5, None).unwrap();
                    let at = world.index_of(town).unwrap();
                    (world.unit_mut(at).foundation, world.unit_mut(at).begun) = (true, true);
                    let index = world.index_of(citizen).unwrap();
                    let target = world.build_target(town);
                    world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
                    if walking {
                        crate::routes::put_behind_waypoint(world.unit_mut(index), (4, 4));
                    }
                    assert_eq!(world.condition(index, 4001), !walking, "walking: {walking}");
                    assert!(!world.unit(town).unwrap().foundation, "finished either way");
                    assert_eq!(world.unit(citizen).unwrap().order_goal().target, target, "kept");
                },
            );
        }
    }

    /// The head goal is asked for after the finish (0060be48 follows 0060bdb8): a builder on the
    /// building's ground is moved off it as it is gained, through Idle, which drops its goal, so
    /// the condition does not hold for it; one standing beside keeps its goal, and it does.
    #[test]
    fn a_builder_moved_off_by_the_finish_has_repaired_nothing() {
        for (tile, holds) in [((6.5, 7.5), false), ((6.5, 3.5), true)] {
            with_fixture(
                |_| {},
                |world| {
                    let citizen = world.spawn(0, 2, tile.0, tile.1, None).unwrap();
                    let town = world.spawn(0, 4, 6.5, 7.5, None).unwrap();
                    let at = world.index_of(town).unwrap();
                    (world.unit_mut(at).foundation, world.unit_mut(at).begun) = (true, true);
                    let index = world.index_of(citizen).unwrap();
                    let target = world.build_target(town);
                    world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
                    assert_eq!(world.condition(index, 4001), holds, "standing on {tile:?}");
                    assert!(!world.unit(town).unwrap().foundation, "finished either way");
                    let builder = *world.unit(citizen).unwrap();
                    assert_eq!(builder.goal.is_some(), holds, "its goal");
                    assert_eq!((builder.x, builder.y) == tile, holds, "where it stood");
                },
            );
        }
    }

    /// A load goes to the owner of the building it is carried to (0062f6de), and FindStorage
    /// keeps the storage it had while it stands, whoever's it is (005ff60a): when a town center
    /// changes hands behind its gatherer's back, the new owner is paid.
    #[test]
    fn a_drop_site_that_changed_hands_pays_its_new_owner() {
        with_fixture(
            |_| {},
            |world| {
                let citizen = world.spawn(0, 2, 5.5, 6.5, None).unwrap();
                let town = world.spawn(1, 4, 8.5, 6.5, None).unwrap();
                let tree = world.spawn(1, 3, 3.5, 6.5, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                let target = Target::Gather {
                    resource: Some(tree),
                    storage: Some(town),
                    mode: Mode::Storage,
                };
                world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
                (world.unit_mut(index).load, world.unit_mut(index).load_type) = (3, 3);
                assert_eq!(world.citizen_entry(index, citizen::FIND_STORAGE), Some(None));
                assert_eq!(world.unit(citizen).unwrap().goal.target, target, "the storage kept");
                let wood = |world: &World<'_>, player: usize| world.players[player].stockpile[3];
                let before = (wood(world, 0), wood(world, 1));
                assert_eq!(
                    world.citizen_entry(index, citizen::ADD_RESOURCE_TO_STORAGE),
                    Some(None)
                );
                assert_eq!((wood(world, 0), wood(world, 1)), (before.0, before.1 + 3));
            },
        );
    }

    /// FindNewStorage with no drop site standing leaves the goal without a storage: 0060fe5e
    /// calls `SetStorage(0)` before it sets the one found, so StorageFound (4011) answers no
    /// and the citizen goes Idle, rather than walking to the storage it had.
    #[test]
    fn a_storage_not_found_leaves_none() {
        with_fixture(
            |_| {},
            |world| {
                let citizen = world.spawn(0, 2, 5.5, 6.5, None).unwrap();
                let town = world.spawn(0, 4, 8.5, 6.5, None).unwrap();
                let tree = world.spawn(1, 3, 3.5, 6.5, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                let target = Target::Gather {
                    resource: Some(tree),
                    storage: Some(town),
                    mode: Mode::Storage,
                };
                world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
                (world.unit_mut(index).load, world.unit_mut(index).load_type) = (3, 3);
                let at = world.index_of(town).unwrap();
                world.unit_mut(at).hit_points = 0;
                assert_eq!(world.citizen_entry(index, citizen::FIND_NEW_STORAGE), Some(None));
                let unit = *world.unit(citizen).unwrap();
                let target =
                    Target::Gather { resource: Some(tree), storage: None, mode: Mode::Storage };
                assert_eq!(unit.goal.target, target, "none found, none kept");
                assert_eq!(world.citizen_condition(index, 4011), Some(false), "StorageFound");
            },
        );
    }

    /// WaitForOpenPosition at the fish object with no other fish about returns having written
    /// nothing (00611a10, `je 0x611a67`): the citizen's physics action goes on, where any other
    /// resource stops it (4).
    #[test]
    fn a_lone_fish_waiter_keeps_its_physics() {
        for (object, physics) in [(super::super::search::FISH, Physics::Walk), (3, Physics::Stop)] {
            let mut fixture = Fixture::new();
            let tree = fixture.classes[3];
            fixture.classes.resize(316, crate::classes::Class::default());
            fixture.classes[usize::from(super::super::search::FISH)] =
                crate::classes::Class { resource_type: 2, unit_class: 1, ..tree };
            let mut world = fixture.world(1);
            let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
            let resource = world.spawn(0, object, 6.5, 6.5, None).unwrap();
            let index = world.index_of(citizen).unwrap();
            let target =
                Target::Gather { resource: Some(resource), storage: None, mode: Mode::Waiting };
            world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
            world.unit_mut(index).physics = Physics::Walk;
            world.enter(index, citizen::WAIT_FOR_OPEN_POSITION);
            assert_eq!(world.unit(citizen).unwrap().physics, physics, "object {object}");
        }
    }

    /// The ring search (`FindNearestResource`): a felled tree's citizen takes the nearer of two
    /// trees, never the nearer forage bush, and the search shuffles every ring of fifteen
    /// (`round(3 × 5)`), drawing once per tile after each ring's first: 945 draws.
    #[test]
    fn the_ring_search_takes_like_resources_and_draws_per_tile() {
        with_fixture(with_bush, |world| {
            let citizen = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
            let felled = world.spawn(1, 3, 6.5, 5.5, None).unwrap();
            world.spawn(1, 55, 7.5, 5.5, None).unwrap();
            let near = world.spawn(1, 3, 8.5, 5.5, None).unwrap();
            world.spawn(1, 3, 10.5, 5.5, None).unwrap();
            let index = world.index_of(citizen).unwrap();
            let target =
                Target::Gather { resource: Some(felled), storage: None, mode: Mode::Resource };
            world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
            world.set_sees_all(0, true);
            world.set_war(0, 1, true);
            let before = world.random_state();
            assert_eq!(world.find_new_resource(index), Some(near), "the nearer like tree");
            let mut expected = crate::random::Random::with_state(before);
            let draws: u32 = (1..=15).map(|d| 4 * (2 * d - 1) + 4 - 1).sum();
            assert_eq!(draws, 945);
            for _ in 0..draws {
                expected.next_in_series();
            }
            assert_eq!(world.random_state(), expected.state(), "one draw a shuffled tile");
        });
    }

    /// The ring search's region penalty (`FindNearestResource` 005ff2e9..005ff366): around the
    /// felled tree, the nearer tree (score 4) loses to the farther (16) once its approach tile
    /// lies in another path area than the citizen's tile, scoring 404, still under the limit of
    /// 450. The tile's objects are walked newest first: of two like trees on
    /// one tile, at one score, the later spawned wins.
    #[test]
    fn the_ring_search_pays_400_for_another_region_and_walks_tiles_newest_first() {
        let prepare = |fixture: &mut Fixture| {
            with_bush(fixture);
            fixture.classes[4].blocks = true;
        };
        with_fixture(prepare, |world| {
            world.step();
            // A building raised after the analysis gets path areas of its own (kind 12).
            let spots = [(5.5, 9.5), (9.5, 9.5), (9.5, 1.5), (13.5, 5.5)];
            let building =
                spots.iter().find_map(|&(x, y)| world.spawn(1, 4, x, y, None).ok()).unwrap();
            for _ in 0..201 {
                world.step();
            }
            let at = world.units()[crate::map::index(world.index_of(building).unwrap())].tile();
            let other = world.path_area_at(at);
            let citizen = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
            let felled = world.spawn(1, 3, 6.5, 5.5, None).unwrap();
            let near = world.spawn(1, 3, 8.5, 5.5, None).unwrap();
            let far = world.spawn(1, 3, 10.5, 5.5, None).unwrap();
            let index = world.index_of(citizen).unwrap();
            let target =
                Target::Gather { resource: Some(felled), storage: None, mode: Mode::Resource };
            world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
            world.set_sees_all(0, true);
            let land = world.path_area_at((5, 5));
            assert!(land != 0 && other != 0 && other != land, "two path areas");
            assert_eq!(world.find_new_resource(index), Some(near), "the nearer, same region");
            let unit = *world.unit(citizen).unwrap();
            let tree = *world.unit(near).unwrap();
            let point = world.resource_approach(&unit, &tree).expect("a free tile beside it");
            // The column between the citizen and the nearer tree, where its approach point lies
            // (the farther tree's is at x = 9), is taken out of its sub-sector, so the region
            // asked is the one the tiles' own label names (`path_area_at`).
            let ring: vec::Vec<(u32, u32)> = (4..=6).map(|y| (7, y)).collect();
            let serials: vec::Vec<u16> =
                ring.iter().map(|&(x, y)| world.map.sub_sector(x, y)).collect();
            for &(x, y) in &ring {
                world.map.set_sub_sector(x, y, 0);
                world.map.set_path_area(x, y, other);
            }
            assert_eq!(world.region_penalty(&unit, &tree, point), 400, "another region");
            assert_eq!(world.find_new_resource(index), Some(far), "404 loses to 16");
            for (&(x, y), &serial) in ring.iter().zip(&serials) {
                world.map.set_path_area(x, y, land);
                world.map.set_sub_sector(x, y, serial);
            }
            let twin = world.spawn(1, 3, 8.5, 5.5, None).unwrap();
            assert_eq!(world.find_new_resource(index), Some(twin), "newest first on a tile");
        });
    }

    /// Worker places and waiting spots survive a save: a game saved while citizens hold places
    /// and wait loads into a fresh world with the same checksum and counts, and both go on to
    /// the same end.
    #[test]
    fn places_survive_a_save() {
        with_two_worlds(with_bush, |played, loaded| {
            eight_on_a_bush(played, 600);
            let bush = played.units().iter().find(|u| u.class == 55).unwrap().id;
            assert!(played.workers(bush) > 0, "places are held");
            let mut bytes = vec![0u8; 1 << 20];
            let length = crate::save::save(played, &mut bytes).unwrap() as usize;
            crate::save::load(loaded, &bytes[..length]).unwrap();
            crate::digest::assert_alike(loaded, played);
            assert_eq!(loaded.workers(bush), played.workers(bush), "counts rebuilt");
            for _ in 0..600 {
                played.step();
                loaded.step();
            }
            crate::digest::assert_alike(loaded, played);
        });
    }
}

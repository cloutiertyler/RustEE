//! A garrison building's side of its script (`Land Garrison.tai` over `Load Container.tai`;
//! `notes/garrisons.md` 3): ordered to take citizens in, the building holds a load-garrison goal
//! (`EEUGLoadGarrison`, type 12) and waits in PickedUpLoadableUnits (12003) while they enter;
//! once full it bumps whoever is still on the way (BumpExtraLoadableUnits 12006), turns to its
//! facing (9006), takes up its goal again (ReacquireGoal 5001) and, its count met, becomes its
//! next tier (GarrisonUpgrade 12007), or waits for the count (WaitForGarrisonCost 12008).
//!
//! The goal's conditions are its hooks (`EEUGLoadGarrison::EvaluateCondition` 00614615 over
//! `EEUGLoadContainer::EvaluateCondition` 00613b1a), asked before the class's, and its entries
//! its hook (`EEUGLoadGarrison::EnterAction` 00614408 over `EEUGLoadContainer::EnterAction`
//! 006136fc), which the base entry calls for actions 12000 to 12008 and 12010 to 12012
//! (0061ad41). The goal's room is the building's (`class+0x550` less `+0x284`, slot 34), its
//! shortfall the count less `+0x284` (slot 33).
//!
//! The citizens' side: a citizen whose script has the passenger actions holds the goal's clone
//! and runs them (`crate::behavior::loads`); any other walks the port's way (`crate::garrison`)
//! **[port]**, and the bump releases it at once.

use super::loads::First;
use super::{Goal, Target, action};
use crate::world::World;

/// The container actions (`FUN_00619030`).
pub mod container {
    pub const UNLOAD_TRANSPORT: u16 = 12001;
    pub const PICKED_UP_LOADABLE_UNITS: u16 = 12003;
    pub const BUMP_EXTRA_LOADABLE_UNITS: u16 = 12006;
    pub const GARRISON_UPGRADE: u16 = 12007;
    pub const WAIT_FOR_GARRISON_COST: u16 = 12008;
    pub const WAIT_FOR_PASSENGERS: u16 = 12010;
}

/// The container actions a garrison building's script names, for
/// [`super::scriptable_action`].
pub(super) const GARRISON_ACTIONS: [u16; 5] = [
    container::PICKED_UP_LOADABLE_UNITS,
    container::BUMP_EXTRA_LOADABLE_UNITS,
    container::GARRISON_UPGRADE,
    container::WAIT_FOR_GARRISON_COST,
    container::WAIT_FOR_PASSENGERS,
];

// The container conditions (`FUN_00617cfc`).
const GOAL_IS_LOAD_CONTAINER: u16 = 12000;
const CONTAINER_IS_FULL: u16 = 12003;
const NO_MORE_LOADABLE_UNITS_TO_PICK_UP: u16 = 12006;
const EXTRA_LOADABLE_UNITS_BUMPED: u16 = 12008;
const GARRISON_COST_MET: u16 = 12009;
const GOAL_IS_LOAD_GARRISON: u16 = 12010;
const MORE_LOADABLE_UNITS_TO_PICK_UP: u16 = 12013;
/// NoMoreWaypoints, which the garrison goal answers false (case 0x232e).
/// UnitFacingNotRequired and CompletedUnitFacing, which it answers true (0x2336, 0x2337).
const UNIT_FACING_NOT_REQUIRED: u16 = 9014;
const COMPLETED_UNIT_FACING: u16 = 9015;

impl World<'_> {
    /// The garrison goal's conditions for the building holding it; `None` for any other unit or
    /// condition, which the class answers.
    pub(super) fn garrison_condition(&self, index: u32, id: u16) -> Option<bool> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Garrison { count, .. } = unit.goal.target else { return None };
        // The room (slot 34) and the shortfall (slot 33), signed as the original's integers, of
        // the building the goal names.
        let (capacity, garrison) = self.garrison_named(&unit);
        let room = i64::from(capacity) - i64::from(garrison);
        let short = i64::from(count) - i64::from(garrison);
        let holds = match id {
            GOAL_IS_LOAD_CONTAINER | GOAL_IS_LOAD_GARRISON => true,
            CONTAINER_IS_FULL => room < 1,
            NO_MORE_LOADABLE_UNITS_TO_PICK_UP => room == 0 || self.bound_for(unit.id) == 0,
            MORE_LOADABLE_UNITS_TO_PICK_UP => room >= 1 && self.bound_for(unit.id) != 0,
            EXTRA_LOADABLE_UNITS_BUMPED => short == 0,
            GARRISON_COST_MET => count == garrison,
            UNIT_FACING_NOT_REQUIRED | COMPLETED_UNIT_FACING => true,
            _ => return None,
        };
        assert!(unit.alive, "a living building asks");
        assert!(crate::conversion::holds(capacity, garrison), "a count it can hold");
        Some(holds)
    }

    /// The room and the count of the building that the load-garrison goal of `unit` names
    /// (`+0x50`): its own, or those of the one it was made in place of ([`Target::Garrison`]).
    /// That one's kill cleared its count (005eb0c4), and its object, which the goal keeps, still
    /// has its class: once the port has it no more, any room there is answers alike.
    fn garrison_named(&self, unit: &crate::units::Unit) -> (u32, u32) {
        let Target::Garrison { other, .. } = unit.goal.target else {
            unreachable!("a garrison's goal")
        };
        let of = |on: &crate::units::Unit| {
            (self.kind(on.owner, on.class).garrison_capacity, on.garrison)
        };
        let named = other.map_or(Some(*unit), |id| self.body_named(id));
        let (capacity, garrison) = named.as_ref().map_or((1, 0), of);
        assert!(other != Some(unit.id), "another building");
        assert!(named.is_some() || garrison == 0, "nobody in one that is gone");
        (capacity, garrison)
    }

    /// Unit `index`, made in place of `old`, holds the clones of its load-garrison goals
    /// (`CopyFrom` 005e979b), which go on naming the old one (`Clone` 006142e8 copies `+0x50`).
    pub(crate) fn load_goals_name(&mut self, index: u32, old: u32) {
        let unit = self.unit_mut(index);
        assert!(unit.id != old, "a new id");
        name_old(&mut unit.goal, old);
        name_old(&mut unit.chain.order, old);
        for goal in self.goals_queued_mut(index) {
            name_old(goal, old);
        }
        assert!(index < self.unit_count, "a unit of the table");
    }

    /// `UpgradeContainer_006147b0` for building `index`, whose goal names it or the building
    /// `other`: that one becomes class `next`. A ruin is raised (once more, when it was before),
    /// and one replaced since makes another beside its successor ([`World::raise_gone`]); for one
    /// that fell to its death action since, nothing is made **[port: the original makes a building
    /// of the object its goal keeps, whatever it is in]**.
    fn upgrade_named(&mut self, (index, other): (u32, Option<u32>), next: u16) {
        let named = other.map_or(Some(index), |id| self.index_of(id));
        let Some(at) = named else {
            if let Some(body) = other.and_then(|id| self.body_named(id)).filter(|b| !b.held) {
                self.raise_gone(index, &body, next);
            }
            return;
        };
        let building = self.units()[crate::map::index(at)];
        assert!(other != Some(self.units()[crate::map::index(index)].id), "another building");
        assert!(usize::from(next) < self.rules.classes.len(), "a class of the rules");
        if building.alive {
            self.upgrade_garrison(at, next);
        } else if building.corpse > 0 && !crate::death::in_family(building.action) {
            self.raise_fallen(at, next);
        }
    }

    /// A second building is made of `body`, a building replaced in an earlier tick that the goal of
    /// unit `asker` still names (`UpgradeContainer_006147b0`, `ReplaceUnitWithClass_0062f192`).
    ///
    /// ORIGINAL BUG (kept): nothing there asks whether the building is in the game still. A new one
    /// of class `next` is made on its tile for its owner, with the factory's draw, and its share of
    /// the old one's hit points, none, is held to 1. `CopyFrom` (005e979b) copies what its kill
    /// left (005ed43f): no goals, no rally, no garrison, and the action Dead (6003, set at once,
    /// not entered), in which no script has a building do anything until it is told to. Nor is it
    /// deleted, since only the entry of that action deletes (0061ad41).
    ///
    /// The heading, the tilt, the height, the stance and the kills are the asker's, which was made
    /// of the same building and stands in its place **[port: the old one's own are not kept]**.
    fn raise_gone(&mut self, asker: u32, body: &crate::units::Unit, next: u16) {
        assert!(!body.alive && self.index_of(body.id).is_none(), "gone from the table");
        let like = self.units()[crate::map::index(asker)];
        let size = self.rules.classes[usize::from(next)].tile_size.clamp(1, 16);
        let corner = self.kept_tile(body);
        #[allow(clippy::cast_precision_loss, reason = "a tile under 512 and half a footprint")]
        let middle = |low: u32| low as f32 + size as f32 * 0.5;
        // With the table full nothing is made **[port: the original's grows]**.
        let Ok(id) = self.spawn_made(body.owner, next, (middle(corner.0), middle(corner.1))) else {
            return;
        };
        let index = self.index_of(id).expect("just made");
        self.sight(index, false);
        let raised = self.unit_mut(index);
        (raised.x, raised.y, raised.yaw) = (body.x, body.y, like.yaw);
        raised.attitude.pitch = like.attitude.pitch;
        raised.file_axes = like.file_axes;
        (raised.stance, raised.kills) = (like.stance, like.kills);
        (raised.action, raised.copied) = (crate::death::DEAD, true);
        raised.physics = super::Physics::Stand;
        self.moved(index);
        self.unit_mut(index).z = like.z;
        self.sight(index, true);
        self.gain_finished(id);
        self.unit_mut(index).set_health(1);
        self.queue_swap_from((body.owner, body.class), body.id, id);
        let made = &self.units()[crate::map::index(index)];
        assert!(made.alive && made.hit_points == 1, "it stands");
        assert!(!made.goal.is_some() && made.garrison == 0, "with nothing to do");
    }

    /// How many citizens are bound for garrison `id`: the goal's set.
    fn bound_for(&self, id: u32) -> u32 {
        let bound =
            self.kept_units().filter(|(_, u)| self.waited_for(u) && Self::member(u, id, true));
        let count = u32::try_from(bound.count()).expect("a unit count");
        assert!(count <= self.unit_count, "at most every unit");
        assert!(crate::units::names_unit(id), "a unit id");
        // Its dead stay in the set ([`World::dead_still_awaited`]).
        count + self.unit(id).map_or(0, |host| u32::from(host.awaited_dead.0))
    }

    /// The garrison goal's entries (its hook, which the base entry calls for 12000 to 12008 and
    /// 12010 to 12012); `None` for any other unit or action.
    pub(super) fn garrison_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Garrison { upgrade, other, .. } = unit.goal.target else { return None };
        let (capacity, garrison) = self.garrison_named(&unit);
        let next = match entered {
            // `FUN_0061329c`: with no room left, the set is emptied (`FUN_00613419`).
            container::BUMP_EXTRA_LOADABLE_UNITS => {
                if garrison == capacity {
                    self.bump_bound_for(unit.id);
                }
                None
            }
            // `UpgradeContainer_006147b0`: the building becomes the next tier, a new unit in
            // the original, whose `CopyFrom` (005e979b) carries the old one's action and goals
            // to it: it stays in this action with the goal until its next update finds the goal
            // a container's, which leads to Idle, whose entry empties the queue **[port: the
            // port changes the class in place]**. The building is the one the goal names, which
            // for one raised from a ruin is that ruin until its goal goes.
            container::GARRISON_UPGRADE => {
                if let Some(next) = upgrade {
                    self.upgrade_named((index, other), next);
                }
                None
            }
            // The wait of `EEUGLoadContainer::EnterAction`'s last branch: stand, and play an
            // idle animation unless one plays, one synchronized draw choosing it.
            container::WAIT_FOR_PASSENGERS => {
                self.container_wait_animation(index);
                None
            }
            container::PICKED_UP_LOADABLE_UNITS | container::WAIT_FOR_GARRISON_COST => None,
            _ => return None,
        };
        assert!(self.units()[crate::map::index(index)].alive, "a building takes its entry");
        assert!(next.is_none() || entered == container::GARRISON_UPGRADE, "only the upgrade");
        Some(next)
    }

    /// The idle animation a container's waits play (`EEUGLoadContainer::EnterAction` 006136fc,
    /// its last branch): unless the unit already plays 7 or 8, 7 below a half of one draw (or
    /// for a high shooter), else 8.
    pub(super) fn container_wait_animation(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let playing =
            matches!(unit.animation, crate::animation::IDLE | crate::animation::IDLE_ALTERNATE);
        if !playing {
            let which = self.idle_pick(index);
            self.start_animation(index, which, false);
        }
        let after = self.units()[crate::map::index(index)].animation;
        assert!(after == crate::animation::IDLE || after == crate::animation::IDLE_ALTERNATE);
        assert!(self.units()[crate::map::index(index)].alive, "the living wait");
    }

    /// The citizens on their way to garrison `id` are let go (`FUN_00613419`).
    pub(super) fn bump_bound_for(&mut self, id: u32) {
        if let Some(host) = self.index_of(id) {
            self.unit_mut(host).awaited_dead = (0, 0);
        }
        for at in 0..self.unit_count {
            if self.units()[crate::map::index(at)].garrison_into == Some(id) {
                self.unit_mut(at).garrison_into = None;
            }
            if self.units()[crate::map::index(at)].awaited_by.holds(id) {
                self.unit_mut(at).awaited_by.remove(id);
            }
        }
        assert_eq!(self.bound_for(id), 0, "nobody is bound for it now");
        assert!(crate::units::names_unit(id), "a unit id");
    }

    /// A scripted garrison building `host` takes in a citizen of `player`'s
    /// (`EEMLoadGarrison::Execute` 004b8fef, for its loaders): unless it already holds a
    /// load-garrison goal, a new one (`FUN_00614203`: the next tier when the building has a
    /// garrison tech; the count its room when it takes citizens, else 0) heads its goal queue
    /// and it enters PickedUpLoadableUnits. A trigger's order ([`First::Advance`], 005b1f5b)
    /// makes the goal the player's, advances the building's queue first and enters PrepareToMove
    /// (005b2a85); a computer player's ([`First::Clear`], 0046cbe6, 0046e19f) makes it the
    /// player's too and enters WaitForGarrisonCost (0x2ee8). A goal that takes no citizens
    /// (`+0x70` 0) is deleted unpushed, the building left as it was, but for the computer
    /// player's, which never asks. Returns whether the citizen is sent.
    pub(crate) fn garrison_goal(&mut self, host: u32, first: First) -> bool {
        let building = self.units()[crate::map::index(host)];
        assert!(building.action != 0, "a scripted building");
        if let Target::Garrison { accepting, .. } = building.goal.target {
            return accepting || first == First::Clear;
        }
        let target = self.garrison_target(&building);
        let accepting = matches!(target, Target::Garrison { accepting: true, .. });
        if !accepting && first != First::Clear {
            return false;
        }
        if first == First::Advance {
            self.before_boarding(host, first);
        }
        let player = first != First::Push;
        self.push_goal(host, Goal { target, player, attempts: 0 }, false);
        let start = match first {
            First::Push | First::Anew => container::PICKED_UP_LOADABLE_UNITS,
            First::Advance => action::PREPARE_TO_MOVE,
            First::Clear => container::WAIT_FOR_GARRISON_COST,
        };
        self.enter(host, start);
        assert!(self.units()[crate::map::index(host)].alive, "a living building");
        true
    }

    /// `ChooseRally` (0046e0b9) for a held building `held` that has died since: it asks
    /// neither the hold nor the building whether it stands, so the new citizen `citizen` is sent
    /// there all the same, its goals cleared and the building's clone pushed.
    ///
    /// ORIGINAL BUG (kept): a body still lying takes a load-garrison goal too and
    /// WaitForGarrisonCost (12008), since `SetAction` (005efcf0) keeps only units that are no
    /// buildings in the death family. Its count was cleared by its death (005eb0c4) and nobody
    /// enters a building without hit points, so its cost is never met: the body leaves that
    /// action no more, goes on sinking with its two draws a tick, and is never deleted (NeoEE,
    /// mixed game 1116, tick 10303). One whose next tier its player may not have needs nobody,
    /// and is raised as that tier at its next turn ([`World::fallen_garrison_turn`]).
    pub(crate) fn rally_to_fallen(&mut self, citizen: u32, held: u32) {
        let (Some(index), Some(host)) = (self.index_of(citizen), self.index_of(held)) else {
            return;
        };
        let (unit, building) =
            (self.units()[crate::map::index(index)], self.units()[crate::map::index(host)]);
        assert!(!building.alive, "a building that fell while held");
        if !unit.alive || !self.has_passenger_actions(&unit) {
            return;
        }
        // One already deleted is kept by the hold's reference alone: it has no turn to wait in.
        if building.corpse > 0 && building.action != container::WAIT_FOR_GARRISON_COST {
            let target = self.garrison_target(&building);
            self.lay_waiting(host, Goal { target, player: true, attempts: 0 }, false);
        }
        let (x, y) = self.kept_tile(&building);
        let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        self.board_goal(index, (building.id, true), tile, First::Clear);
        assert!(!self.units()[crate::map::index(host)].alive, "nothing raises it before its turn");
    }

    /// The body of building `host` takes the load-garrison `goal` and WaitForGarrisonCost (12008):
    /// in place of the one it has ([`World::rally_to_fallen`]), or `behind` it (attribute 9 of
    /// `SetUnitAttribute_005b8823`, which asks for no hit points). Its kill had emptied its goals
    /// (005ed43f), which the port kept. The action's entry leaves the physics action: a body that
    /// was sinking sinks on, and any other lies still ([`crate::death::sinks_on`]).
    pub(crate) fn lay_waiting(&mut self, host: u32, goal: Goal, behind: bool) {
        use super::Physics;
        let building = self.units()[crate::map::index(host)];
        assert!(!building.alive && building.corpse > 0, "a body");
        assert!(matches!(goal.target, Target::Garrison { other: None, .. }), "its own goal");
        let fallen = crate::death::in_family(building.action);
        if fallen {
            self.dead_goals_go(host);
            self.unit_mut(host).goal = Goal::default();
        }
        let behind = behind && self.units()[crate::map::index(host)].goal.is_some();
        if behind {
            self.goal_push_back(host, goal, None);
        }
        let now = self.now_milliseconds();
        let body = self.unit_mut(host);
        if !behind {
            (body.goal, body.goal_stamp) = (goal, now);
        }
        body.physics = match building.action {
            crate::death::DYING if body.physics == Physics::Hold => Physics::Stand,
            crate::death::DYING => body.physics,
            action if crate::death::collapses_in(action) => body.physics,
            _ => Physics::Hold,
        };
        body.action = container::WAIT_FOR_GARRISON_COST;
        assert!(crate::death::lies_in(body.action), "and lies on");
    }

    /// The transitions of the body `host` that holds a load-garrison goal ([`World::lay_waiting`]),
    /// which `TickUnit_00547e0e` runs for it as for any unit, its hit points unasked:
    ///
    /// - WaitForGarrisonCost (12008): its cost is met when its goal's count is that of the
    ///   building the goal names (`GarrisonCostMet` 12009), 0 since its death. A goal that takes
    ///   citizens counts the building's room, so it waits for good, unless a trigger fills it
    ///   (attribute 9), which raises it as one filled. One that takes none (`SetUpAcceptance_00614203`: the
    ///   next tier's tech is not to be had, as when a scenario disables it) counts 0, and the body
    ///   enters GarrisonUpgrade (12007), which raises it ([`World::raise_fallen`]).
    /// - GarrisonUpgrade: Idle, whose entry stops the sinking (physics action 3) and takes the
    ///   goal off the queue. The body lies there for the rest of the game, a goal behind the first
    ///   at its head and not begun (`Activate` 0061459e asks for hit points).
    pub(crate) fn fallen_garrison_turn(&mut self, host: u32) {
        let body = self.units()[crate::map::index(host)];
        assert!(!body.alive && body.corpse > 0, "a body");
        assert!(!body.frozen, "a frozen unit runs no script");
        let Target::Garrison { count, upgrade, other, .. } = body.goal.target else { return };
        match body.action {
            container::WAIT_FOR_GARRISON_COST if count == self.garrison_named(&body).1 => {
                self.unit_mut(host).action = container::GARRISON_UPGRADE;
                if let Some(next) = upgrade {
                    self.upgrade_named((host, other), next);
                }
            }
            container::GARRISON_UPGRADE => {
                let (next, _) = self.goal_pop_front(host);
                let body = self.unit_mut(host);
                (body.action, body.goal) = (action::IDLE, next);
                body.physics = crate::behavior::Physics::Stand;
            }
            _ => {}
        }
        let after = &self.units()[crate::map::index(host)];
        assert!(crate::death::lies_in(after.action), "a body still");
        assert!(!after.alive && after.id == body.id, "never raised itself");
    }

    /// The fallen building `host` is raised as a building of class `next`
    /// (`UpgradeContainer_006147b0`, `ReplaceUnitWithClass_0062f192`).
    ///
    /// ORIGINAL BUG (kept): nothing there asks whether the building stands. A new one is made on
    /// its tile, with the class factory's draw and the ground levelled, and takes its whole
    /// transformation (`CopyFrom` 005e97fe): it stands as deep and as tilted as the ruin lay. Its
    /// share of the ruin's hit points is nothing, held to 1. The ruin's kill does nothing, for it
    /// has no hit points left, so it stays as well, beside the new one; the pair is queued as any
    /// other (`QueueUnitSwap` 0054770c), which ends its player's hold at the tick's end
    /// (0046d6ad).
    ///
    /// `CopyFrom` copies the ruin's action, its goals and its physics action too (005e979b,
    /// `+0x264`): 2 while the ruin sinks, under which a building's update sinks it with two draws
    /// (00601c1f, 0054bf34). Its first turn as a rule leads to Idle before its update, whose entry
    /// stands it (3, 0061ad41), and so does what may freeze it before that turn (a trigger
    /// 005af0bb, a Time Warp 005f0c73).
    ///
    /// ORIGINAL BUG (kept): the goal it copies goes on naming the ruin ([`Target::Garrison`]). So
    /// one whose garrison a trigger fills before its first turn (`World::change_garrison`) waits
    /// in WaitForGarrisonCost with that goal at its head, whose count of 0 is the ruin's: its cost
    /// is met, and the ruin is raised again, a second building on the same tile. The first sinks
    /// that turn once, then goes Idle and stands.
    fn raise_fallen(&mut self, host: u32, next: u16) {
        let body = self.units()[crate::map::index(host)];
        let size = self.rules.classes[usize::from(next)].tile_size.clamp(1, 16);
        let corner = self.kept_tile(&body);
        #[allow(clippy::cast_precision_loss, reason = "a tile under 512 and half a footprint")]
        let middle = |low: u32| low as f32 + size as f32 * 0.5;
        // Only a class the rules lack makes nothing: with the units full the game stops.
        let Ok(id) = self.spawn_made(body.owner, next, (middle(corner.0), middle(corner.1))) else {
            return;
        };
        let index = self.index_of(id).expect("just made");
        self.sight(index, false);
        let (stance, rally) =
            (self.carry_stance(&body, (body.owner, next)), self.rally_cloned(body.rally));
        let now = self.now_milliseconds();
        let raised = self.unit_mut(index);
        (raised.x, raised.y, raised.yaw) = (body.x, body.y, body.yaw);
        raised.attitude.pitch = body.attitude.pitch;
        raised.file_axes = body.file_axes;
        // It keeps the tile it was made on, wherever the shaking took the ruin.
        let narrow = |v: u32| u16::try_from(v).expect("a map's tiles");
        raised.kept_tile = Some(crate::units::KeptTile {
            tile: (narrow(corner.0), narrow(corner.1)),
            single: size == 1,
        });
        (raised.stance, raised.rally, raised.kills) = (stance, rally, body.kills);
        (raised.goal, raised.goal_stamp) = (body.goal, now);
        name_old(&mut raised.goal, body.id);
        raised.action = body.action;
        raised.physics = if crate::death::sinks_on(&body) {
            super::Physics::Crash
        } else {
            super::Physics::Stand
        };
        // The count goes over as well: none, unless a trigger filled the ruin.
        (raised.garrison, raised.copied) = (body.garrison, true);
        raised.reload_milliseconds = body.reload_milliseconds;
        for at in 0..self.goals_queued(&body).len() {
            let mut goal = self.goals_queued(&body)[at];
            name_old(&mut goal, body.id);
            self.goal_push_back(index, goal, None);
        }
        self.moved(index);
        self.unit_mut(index).z = body.z;
        // What it saw last goes as a share too: no building's update writes it (00601c1f).
        self.carry_shares(index, &body, (body.owner, next));
        self.carry_reload(index, (body.owner, body.class), (body.owner, next));
        self.sight(index, true);
        // Finished, as the ruin was, it is gained as any new building is, then takes its hit
        // points.
        self.gain_finished(id);
        let maxima =
            (self.kind(body.owner, body.class).hit_points, self.kind(body.owner, next).hit_points);
        let held = body.signed_hit_points();
        let share = crate::chains::replaced_health(held, maxima.0, maxima.1);
        self.unit_mut(index).set_health(i64::from(share));
        self.queue_unit_swap(body.id, id);
        assert_eq!(share, 1, "a share of nothing, held to 1");
        assert_ne!(body.id, id, "a building of its own, beside the ruin");
        assert!(self.units()[crate::map::index(index)].alive, "it stands");
        assert_eq!(self.kept_tile(&self.units()[crate::map::index(index)]), corner, "its tile");
        assert!(!self.units()[crate::map::index(host)].alive, "the ruin stays a ruin");
    }

    /// A trigger's order 5 (`OrderObjectToObject_005b1f5b`): the workers `members` (indices)
    /// garrison in their owner's building `host`. Unless it holds a load-garrison goal already,
    /// the new goal's set sorts them by unit id (00613080); then each, its queue advanced, takes
    /// the goal's clone and PrepareToMove. Nobody goes to a building that takes no citizens.
    /// Like the original's, this asks neither the citizens' class nor whether the building is
    /// finished or frozen; the goal's own conditions do.
    pub(crate) fn garrison_toward(&mut self, host: u32, members: &mut [u32]) {
        let building = self.units()[crate::map::index(host)];
        let holds = matches!(building.goal.target, Target::Garrison { .. });
        if members.is_empty() || building.action == 0 || !self.garrison_goal(host, First::Advance) {
            return;
        }
        if !holds {
            members.sort_unstable_by_key(|index| self.units()[crate::map::index(*index)].id);
        }
        let (x, y) = self.kept_tile(&building);
        let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        for &index in members.iter() {
            let unit = self.units()[crate::map::index(index)];
            assert_eq!(unit.owner, building.owner, "the building's owner's");
            if unit.alive && self.has_passenger_actions(&unit) {
                self.board_goal(index, (building.id, true), tile, First::Advance);
            }
        }
        assert!(!building.held, "a building on the map");
    }

    /// A rally click on container `host` (`EEMSetRallyGoal::Execute` 004be00d's container
    /// branch): unless its head goal is already a load-garrison goal (type 12 at `+5`), a new
    /// one (`EEUGLoadGarrison` 00614120, player-initiated) is made; one that takes no citizens
    /// (`+0x70` 0) is deleted, and the rally keeps nothing (false). Else it heads the
    /// container's own goals (`PushUnitGoal_005f05bd`) and the container's action becomes
    /// PickedUpLoadableUnits when its speed (stats `+0xac`) is at most 0, else PrepareToMove,
    /// entered at once (class slot 29). An unscripted container takes no goal; its rally is
    /// kept **[port]**.
    pub(crate) fn rally_garrison_goal(&mut self, host: u32) -> bool {
        let building = self.units()[crate::map::index(host)];
        if matches!(building.goal.target, Target::Garrison { .. }) || building.action == 0 {
            return true;
        }
        let target = self.garrison_target(&building);
        let accepting = matches!(target, Target::Garrison { accepting: true, .. });
        if !accepting {
            return false;
        }
        let kind = self.kind(building.owner, building.class);
        let (capacity, stands) = (kind.garrison_capacity, kind.maximum_velocity <= 0.0);
        self.push_goal(host, Goal { target, player: true, attempts: 0 }, false);
        let next =
            if stands { container::PICKED_UP_LOADABLE_UNITS } else { action::PREPARE_TO_MOVE };
        self.enter(host, next);
        assert!(capacity > 0, "a container with room");
        assert!(accepting, "only a goal that takes citizens is kept");
        true
    }
}

/// `goal`, cloned into a building made in place of `old` or beside it, names `old`, unless it named
/// another building already.
fn name_old(goal: &mut Goal, old: u32) {
    let Target::Garrison { other, .. } = &mut goal.target else { return };
    *other = other.or(Some(old));
    assert!(other.is_some(), "a building named");
    assert!(crate::units::names_unit(old), "a unit id");
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::container;
    use crate::behavior::{Behaviors, Stance, Target, action};
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;
    use std::vec;
    use std::vec::Vec;

    /// `Land Garrison.tai` over `Load Container.tai`, without the death actions.
    pub(crate) const SCRIPT: &[u8] = b"GarrisonUpgrade { GoalIsLoadContainer true(Idle) }
PrepareToMove { GoalIsLoadGarrison true(PickedUpLoadableUnits) }
ReacquireGoal { allof(GoalIsLoadGarrison,GarrisonCostMet) true(GarrisonUpgrade) false(WaitForGarrisonCost) }
WaitForGarrisonCost { GarrisonCostMet true(GarrisonUpgrade) }
BumpExtraLoadableUnits { ExtraLoadableUnitsBumped true(TurnToUnitFacing) }
PickedUpLoadableUnits {
  ContainerIsFull true(BumpExtraLoadableUnits)
  allof(CanIMove,NoMoreWaypoints) true(TurnToUnitFacing)
  allof(CanIMove,NoMoreLoadableUnitsToPickUp) true(TurnToUnitFacing)
  CanIMove true(Advance)
}
PrepareToMove { allof(GoalIsLoadContainer,NoMoreLoadableUnitsToPickUp) true(TurnToUnitFacing) }
TurnToUnitFacing {
  anyof(UnitFacingNotRequired,CompletedUnitFacing) true(ReacquireGoal)
  GoalIsLocation false(ReacquireGoal)
}
ReacquireGoal {
  allof(GoalIsLoadContainer,HaveNotReachedRendezvousPoint,MoreLoadableUnitsToPickUp) true(PrepareToMove)
  allof(GoalIsLoadContainer,HaveReachedRendezvousPoint,MoreLoadableUnitsToPickUp) true(WaitForPassengers)
  GoalIsLoadContainer true(Idle)
}
WaitForPassengers { NoMoreLoadableUnitsToPickUp true(Idle) }
";

    /// Two citizens ordered into a scripted garrison with room for two enter it; it waits in
    /// PickedUpLoadableUnits until full, then steps a tick at a time through the bump, the turn
    /// and ReacquireGoal to GarrisonUpgrade, which makes it its next tier, and a tick later
    /// goes Idle with no goal; the goal is saved on the way.
    #[test]
    fn a_full_scripted_garrison_steps_to_its_upgrade() {
        let (mut actions, mut transitions, mut conditions) =
            (vec![tai::Action::default(); 32], vec![tai::Transition::default(); 64], vec![0; 128]);
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let table = tai::load(SCRIPT, &mut |_| None, storage).unwrap();
        assert!(crate::behavior::scriptable(&table), "the container actions are ported");
        let mut fixture = Fixture::new();
        // A Capitol (41), a last tier that takes citizens with no garrison tech.
        fixture.classes.resize(42, fixture.classes[4]);
        fixture.classes[41].garrison_capacity = 2;
        fixture.classes[41].garrison_tech = -1;
        fixture.classes[41].behavior_group = 1;
        let mut next = fixture.classes[41];
        next.garrison_capacity = 5;
        fixture.classes.push(next);
        fixture.classes[2].can_garrison = true;
        fixture.classes[2].population = 1;
        let (mut idle_actions, mut idle_transitions, mut idle_conditions) =
            (vec![tai::Action::default(); 4], vec![tai::Transition::default(); 4], vec![0; 4]);
        let idle = tai::Storage {
            actions: &mut idle_actions,
            transitions: &mut idle_transitions,
            conditions: &mut idle_conditions,
        };
        let tables = [tai::load(b"", &mut |_| None, idle).unwrap(), table];
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let building = world.spawn(1, 41, 6.5, 6.5, None).unwrap();
        let citizens: [u32; 2] =
            core::array::from_fn(|i| world.spawn(1, 2, 2.5 + i as f32, 3.5, None).unwrap());
        let host = world.index_of(building).unwrap();
        assert_eq!(world.units()[host as usize].action, action::IDLE, "scripted");
        for (sequence, unit) in (0u32..).zip(citizens) {
            let action = Action::Garrison { unit, container: building };
            world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
        }
        world.step();
        let unit = world.units()[host as usize];
        let made = Target::Garrison { count: 2, upgrade: None, accepting: true, other: None };
        assert_eq!(unit.goal.target, made, "the last tier's goal: its room, no next class");
        assert_eq!(unit.action, container::PICKED_UP_LOADABLE_UNITS, "waiting for citizens");
        // The tier a garrison tech would name.
        world.unit_mut(host).goal.target =
            Target::Garrison { count: 2, upgrade: Some(42), accepting: true, other: None };
        // The goal is saved (tag 13).
        let mut bytes = vec![0u8; 1 << 20];
        assert!(crate::save::save(&world, &mut bytes).unwrap() > 0, "saved");
        // A citizen in training goes on in the new building, which counts nothing down in the
        // tick it is made: the rest of that turn is the old one's, dead (NeoEE, hunt game 40005:
        // upgraded at 38555 with 17400 ms to go, the citizen out at 38729).
        world.queue_insert(host, 0, crate::units::Item::Unit(2));
        world.unit_mut(host).production_milliseconds = 100_000;
        let step = world.step_milliseconds_signed();
        let mut seen = Vec::new();
        for _ in 0..400 {
            let left = world.units()[host as usize].production_milliseconds;
            world.step();
            let unit = world.units()[host as usize];
            let counted = left - unit.production_milliseconds;
            assert_eq!(counted, if unit.class == 42 { 0 } else { step }, "the time to go");
            if seen.last() != Some(&unit.action) {
                seen.push(unit.action);
            }
            if unit.class == 42 {
                break;
            }
        }
        assert_eq!(world.units()[host as usize].class, 42, "the next tier: {seen:?}");
        assert_eq!(world.units()[host as usize].garrison, 2, "the count kept");
        assert!(citizens.iter().all(|c| !world.unit(*c).unwrap().alive), "both went in");
        let expected = [
            container::PICKED_UP_LOADABLE_UNITS,
            container::BUMP_EXTRA_LOADABLE_UNITS,
            action::TURN_TO_UNIT_FACING,
            action::REACQUIRE_GOAL,
            container::GARRISON_UPGRADE,
        ];
        assert_eq!(seen, expected, "the steps to the upgrade");
        // `CopyFrom` (005e979b) carried the action and the goal to the new building: they go at
        // its next update, as NeoEE's dumps of an upgraded Settlement show.
        use scenario::persist::{Field, List};
        use scenario::players_fields as fields;
        let upgraded = world.units()[host as usize].goal.target;
        assert!(matches!(upgraded, Target::Garrison { .. }), "the goal kept a tick");
        // A save on this very tick: the new tier's goal still names its own class, and a
        // citizen's clone of it is written with those words and read back (it ended the game,
        // "a tier is not its own next": desync 7's recording, tick 1947).
        let carried = Target::Garrison {
            count: 2,
            upgrade: Some(42),
            accepting: true,
            other: Some(building),
        };
        assert_eq!(upgraded, carried, "the class it became");
        let made = world.units()[host as usize].id;
        assert_eq!(world.garrison_words(made), ([2, 42], 1), "the carried words");
        let late = world.spawn(1, 2, 2.5, 5.5, None).unwrap();
        let late = world.units()[world.index_of(late).unwrap() as usize];
        let own = crate::behavior::OwnSet::LISTED;
        let clone = Target::Board { container: made, x: 6, y: 6, garrison: true, own };
        let written = world.container_fields(&late, clone).unwrap();
        let mut record =
            fields::Goal { kind: 12, base: fields::GoalBase::blank(), fields: written };
        record.base.flag_1c = 1;
        let read = world.begun_goal(&late, &record, &List::EMPTY).unwrap();
        assert!(
            matches!(read.target, Target::Board { container, garrison: true, .. }
                if container == made),
            "read back: {:?}",
            read.target
        );
        let length = crate::save::save(&world, &mut bytes).unwrap();
        world.unit_mut(host).goal.target = Target::None;
        crate::save::load(&mut world, &bytes[..length as usize]).unwrap();
        let goal = world.units()[host as usize].goal.target;
        assert_eq!(goal, carried, "the port's own save keeps it too");
        let left = world.units()[host as usize].production_milliseconds;
        world.step();
        let after = world.units()[host as usize];
        assert_eq!(after.production_milliseconds, left - step, "counted from its first turn");
        assert_eq!((after.action, after.goal.target), (action::IDLE, Target::None), "afresh");
    }

    /// A rally click on a scripted garrison (`EEMSetRallyGoal::Execute` 004be00d's container
    /// branch; here the building's own, as a click on itself is): the building takes a
    /// player-initiated load-garrison goal and waits in PickedUpLoadableUnits, and the rally
    /// keeps the garrison; a second click finds the goal already there and makes no other.
    #[test]
    fn a_rally_on_a_garrison_gives_it_the_load_garrison_goal() {
        let (mut actions, mut transitions, mut conditions) =
            (vec![tai::Action::default(); 32], vec![tai::Transition::default(); 64], vec![0; 128]);
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let table = tai::load(SCRIPT, &mut |_| None, storage).unwrap();
        let mut fixture = Fixture::new();
        // A Capitol (41), a last tier that takes citizens with no garrison tech, in a
        // building's unit class, so that it is complex and the click takes it as a container.
        fixture.classes.resize(42, fixture.classes[4]);
        fixture.classes[41].garrison_capacity = 2;
        fixture.classes[41].garrison_tech = -1;
        fixture.classes[41].behavior_group = 1;
        fixture.classes[41].unit_class = 2;
        let (mut idle_actions, mut idle_transitions, mut idle_conditions) =
            (vec![tai::Action::default(); 4], vec![tai::Transition::default(); 4], vec![0; 4]);
        let idle = tai::Storage {
            actions: &mut idle_actions,
            transitions: &mut idle_transitions,
            conditions: &mut idle_conditions,
        };
        let tables = [tai::load(b"", &mut |_| None, idle).unwrap(), table];
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let building = world.spawn(1, 41, 6.5, 6.5, None).unwrap();
        let host = world.index_of(building).unwrap();
        world.step();
        world.selection_add(1, building);
        for _ in 0..2 {
            world.order_rally(1, building, ((6, 6), building), false);
            let unit = world.units()[host as usize];
            let made = Target::Garrison { count: 2, upgrade: None, accepting: true, other: None };
            assert_eq!(unit.goal.target, made, "the container's own goal");
            assert!(unit.goal.player, "player-initiated");
            assert_eq!(unit.queued.len(), 0, "one goal, made once");
            assert_eq!(unit.action, container::PICKED_UP_LOADABLE_UNITS, "a building waits");
            let kept = crate::rally::Rally::Garrison {
                container: building,
                at: None,
                lost: 0,
                count: Some(2),
            };
            assert_eq!(unit.rally.first(), Some(kept), "the rally keeps the garrison");
        }
        // Another click clones the goal as it is by then (004be00d): its count, and the building
        // it names, which for one made from a ruin is another.
        let ruin = world.spawn(1, 41, 3.5, 3.5, None).unwrap();
        for (other, named) in [(None, building), (Some(ruin), ruin)] {
            let goal = Target::Garrison { count: 1, upgrade: None, accepting: true, other };
            world.unit_mut(host).goal.target = goal;
            world.order_rally(1, building, ((6, 6), building), false);
            let rally = world.units()[host as usize].rally.first().expect("a rally");
            assert_eq!((rally.unit(), rally.counted()), (Some(named), Some(1)), "the clone's");
        }
    }
}

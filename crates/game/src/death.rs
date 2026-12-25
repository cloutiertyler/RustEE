//! The death sequence (`notes/units.md` 5.2, `notes/actions.md` 3.4): a complex unit killed
//! with its animation (`EEComplexUnit::Kill` 005ed43f) keeps its body on its tile, in the death
//! actions its script names, until it is deleted:
//!
//! - **Dying (6000)**: the entry (`EEUnitClass::PlayDeathEffects_00620122`, class slot 48)
//!   starts the death animation (graphic 4) unless the class is a wall, and sets physics action
//!   2, under which a building sinks (`EEPMBuilding::UpdateCollapse` 0054bf34, with two
//!   synchronized draws a tick). It lasts until `DyingAnimationFinished`.
//! - **ResourcesRotting (6001)**: the decay animation (graphic 5) unless a wall, the rot timer
//!   at 0. A unit on the gaia branch of its class's update (`FUN_006256fb`) and an air animal
//!   lose one unit of their resource every 4000 ms here; the rest keep it. It lasts until
//!   `ResourcesRottedAway`, the resource word (`u+0x40`) at 0.
//! - **UnitRotting (6002)**: the rot timer (`u+0x2a8`) starts at the class's rot time
//!   (`class+0x548`) and every class's update counts it down. It lasts until `UnitRottedAway`.
//! - **Dead (6003)**: queued for delete (`RTSPlayer::QueueUnitForDelete` 0055fd76); the body
//!   leaves its player's list at the end of the tick (`World::delete_queued`).
//!
//! A unit killed without its animation (stranded, converted, disbanded, garrisoned, drowned aboard) enters
//! Dead at once ([`World::dead_at_once`]). Each tick a body first takes at most one transition
//! of its script's death actions (`FUN_005f0f7e`, skipped while frozen), then its class's update
//! ([`World::body_turn`]). The scripts: Generic Death (6000 → 6001 → 6002 → 6003), Farm (Dying
//! straight to Dead) and Stationary Naval Resource (Dying → ResourcesDepleting 6004 →
//! UnitRotting → Dead).
//!
//! A dying ship sinks (`crate::sinking`, `EEPMNaval::UpdateSinking` 0054f49b), and a naval
//! priest's, fishing boat's or aircraft carrier's `DyingAnimationFinished` is its model under
//! the water, a submarine's or sea animal's its body below the sea floor (00608ac7); other ships
//! end by their death animation. Fish (object 0x13b) take `EEUCNaval::UpdateUnit`'s other
//! update (0060686f to `FUN_006067a4`), which would rot their resource in ResourcesRotting, but
//! their script never enters it; their rot timer counts down as every class's. A building tips
//! as it sinks ([`World::collapse_pitch`]), and a shot is tested against it so.
//!
//! A building of 64 classes leaves debris as it enters Dying (`crate::debris`), and a chain's
//! parts die with its head (`crate::chains`).

use crate::units::Unit;
use crate::world::World;

/// Dying (`FUN_00619030` registers the death actions 6000 to 6005).
pub const DYING: u16 = 6000;
/// ResourcesRotting.
pub const RESOURCES_ROTTING: u16 = 6001;
/// UnitRotting.
pub const UNIT_ROTTING: u16 = 6002;
/// Dead.
pub const DEAD: u16 = 6003;
/// ResourcesDepleting: a fish's death action, whose entry sets physics action 3 and nothing else.
pub const RESOURCES_DEPLETING: u16 = 6004;
/// The death family, which `EEComplexUnit::SetAction` (005efcf0) keeps a unit in.
pub const FAMILY: core::ops::RangeInclusive<u16> = 6000..=6005;

/// The conditions the death scripts test (`FUN_00617cfc` registers them).
const DYING_ANIMATION_FINISHED: u16 = 6000;
const RESOURCES_ROTTED_AWAY: u16 = 6001;
const UNIT_ROTTED_AWAY: u16 = 6002;
const RESOURCE_DEPLETED: u16 = 4008;
const ALWAYS_TRUE: u16 = 5018;

/// Generic Death's actions, for a class with no table or a table without the action: the
/// action, its one condition and where it leads.
const GENERIC_DEATH: [(u16, u16, u16); 3] = [
    (DYING, DYING_ANIMATION_FINISHED, RESOURCES_ROTTING),
    (RESOURCES_ROTTING, RESOURCES_ROTTED_AWAY, UNIT_ROTTING),
    (UNIT_ROTTING, UNIT_ROTTED_AWAY, DEAD),
];

/// What a body's `corpse` holds while it remains.
pub const BODY: u32 = 1;
/// What it holds once a load queued the body for delete (`QueueUnitForDelete` 0055fd76 marks it
/// `+0x28` whatever its action): it lies there for the first tick, takes its turn, and goes at
/// the tick's end.
pub const LAST_TICK: u32 = u32::MAX;
/// The unit classes whose update is `EEUCLand::UpdateUnit` (00605347).
const LAND_UPDATE: [i32; 4] = [5, 8, 15, 23];

/// How long a rotting resource keeps each unit of it (`FUN_006256fb`: `4000 < timer`).
const ROT_PERIOD_MILLISECONDS: i32 = 4000;
/// A building has sunk once its body is below this height (`DAT_0083166c`,
/// `EEUCBuilding::EvaluateCondition` 00601a4b).
const SUNK_BELOW: f32 = -2.0;
/// How fast a dying building sinks, in tiles a game second (`DAT_008254e4`).
const SINK_RATE: f32 = 0.13;
/// How fast it tips back, in radians a game second (`DAT_0082c67c`).
const TIP_RATE: f32 = 0.07;
/// The Airport (object 0x42), whose body stays level (0054bf94).
const AIRPORT: u16 = 0x42;
/// How far a dying building shakes on each axis, about its place (`DAT_0082780c`, centred on
/// `DAT_00824ad0`, 0.5, so the shake is `(0.5 − u) × 0.01`).
const SHAKE: f32 = 0.01;
const SHAKE_CENTRE: f32 = 0.5;
/// The most transitions one death action tries (the scripts give one each).
const TRANSITIONS_MAX: usize = 8;

const _: () = assert!(SUNK_BELOW < 0.0 && SINK_RATE > 0.0, "a body sinks below the ground");
const _: () = assert!(ROT_PERIOD_MILLISECONDS > 0);

/// Whether `action` is one of the death family's.
pub fn in_family(action: u16) -> bool {
    FAMILY.contains(&action)
}

/// Whether `action` is one a body lies in: the death family's; WaitForGarrisonCost (12008), in
/// which `ChooseRally` leaves a dying building ([`World::rally_to_fallen`]), and GarrisonUpgrade
/// (12007), in which it is raised as its next tier; or Idle, where that leaves it, and in which a
/// file can hold a building at no hit points ([`World::restore_body`]).
pub fn lies_in(action: u16) -> bool {
    in_family(action) || collapses_in(action) || action == crate::behavior::action::IDLE
}

/// Whether a building's body in `action` sinks: in Dying, whose entry gives physics action 2, and
/// in WaitForGarrisonCost and GarrisonUpgrade, which leave it so
/// ([`World::fallen_garrison_turn`]). One in Idle lies still for good.
pub(crate) fn collapses_in(action: u16) -> bool {
    use crate::behavior::garrisons::container::{GARRISON_UPGRADE, WAIT_FOR_GARRISON_COST};
    matches!(action, DYING | WAIT_FOR_GARRISON_COST | GARRISON_UPGRADE)
}

/// Whether the building's body `body` goes on sinking (physics action 2, which Dying's entry gives):
/// one told to wait for its garrison (12008) out of an action that had ended its sinking (Idle's
/// physics action 3) lies still in it, which the port tells by [`Physics::Hold`] **[port]**.
///
/// [`Physics::Hold`]: crate::behavior::Physics::Hold
pub(crate) fn sinks_on(body: &Unit) -> bool {
    let held = body.action != DYING && body.physics == crate::behavior::Physics::Hold;
    let sinks = collapses_in(body.action) && !held;
    assert!(!sinks || lies_in(body.action), "an action a body lies in");
    assert!(sinks || body.action != DYING, "the dying sink");
    sinks
}

/// Whether `unit` of `class` is a building whose transformation holds the tilt a collapse gave it
/// (`EEPMBuilding::UpdateCollapse` 0054bf34): any fallen one but the Airport, and one raised from
/// such a ruin, which copies its transformation ([`World::fallen_garrison_turn`]).
pub(crate) fn tips(unit: &Unit, class: &crate::classes::Class) -> bool {
    let raised = unit.attitude.pitch != 0.0 && class.garrison_capacity > 0;
    let tips = (!unit.alive || raised) && crate::units::is_building(class) && unit.class != AIRPORT;
    assert!(!tips || !unit.alive || raised, "a body, or one raised from it");
    assert!(!tips || unit.class != AIRPORT, "the Airport stays level");
    tips
}

/// The unit's resource word (`u+0x40`): a resource's amount, or a carrier's load (one word in
/// the original, two in the port).
fn resource_word(unit: &Unit) -> u32 {
    let word = if unit.load > 0 { unit.load } else { unit.amount };
    assert!(word == unit.load || word == unit.amount, "one of the two");
    assert!(unit.load == 0 || word == unit.load, "a load comes first");
    word
}

impl World<'_> {
    /// Kill's Dying (`EEComplexUnit::Kill` 005ed43f with its animation): unit `index`, already
    /// dead, keeps a body and enters Dying. A building's resource word is cleared first
    /// (`EEUCBuilding::EnterAction` 00601204); then the class's death entry
    /// (`PlayDeathEffects_00620122`) starts the death animation, unless the class is a wall
    /// (`class+0x612`), and stops it. Its decal, effect and sound are presentation.
    pub(crate) fn fall(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive, "only the dead fall");
        let building = crate::units::is_building(self.class_of(&unit));
        let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class);
        let body = &mut self.units[crate::map::index(index)];
        (body.corpse, body.action) = (BODY, DYING);
        if building {
            body.amount = 0;
        }
        (body.waypoint_count, body.waypoint_next, body.blocked_ms) = (0, 0, 0.0);
        if !wall {
            self.start_animation(index, crate::animation::DIE, false);
            self.farm_falls(index);
        }
        let body = &self.units[crate::map::index(index)];
        assert!(body.corpse == BODY && body.action == DYING, "a body starts dying");
        assert!(wall || body.animation == crate::animation::DIE, "and plays its death");
    }

    /// The body of unit `index` is told to go idle, as only an order that asks for no life does:
    /// `SetAction` (005efcf0) keeps it in its death action, and the class's slot 29
    /// (`EnterAction` 0061ad41) then runs that action's entry once more, which starts its
    /// animation or its rot timer again.
    pub(crate) fn body_told_to_idle(&mut self, index: u32) {
        let action = self.units[crate::map::index(index)].action;
        assert!(!self.units[crate::map::index(index)].alive, "a body");
        assert!(in_family(action), "in the death family");
        if action == DYING {
            self.fall(index);
        } else {
            self.enter_death(index, action);
        }
        assert_eq!(self.units[crate::map::index(index)].action, action, "kept in it");
    }

    /// Kill without the animation (`EEComplexUnit::Kill` 005ed43f sets Dead, 6003, at once):
    /// no body; the unit is deleted at the end of the tick. Dead's entry (0061ad41) queues every
    /// unit after it in its chain for delete with it, so a part already dying goes too: a site's
    /// last runway piece, deleted by its owner before the site itself was taken away (mixed game
    /// 5035 at tick 650). A part still living is killed in its own turn ([`World::kill_as`]).
    pub(crate) fn dead_at_once(&mut self, index: u32) {
        let unit = &mut self.units[crate::map::index(index)];
        assert!(!unit.alive, "only the dead");
        (unit.corpse, unit.action) = (0, DEAD);
        (unit.waypoint_count, unit.waypoint_next, unit.blocked_ms) = (0, 0, 0.0);
        assert_eq!(unit.hit_points, 0, "with nothing left");
        assert_eq!(unit.action, DEAD);
        let mut at = index;
        for _ in 0..crate::chains::CHAIN_MAX {
            let Some(next) = self.chain_next(at) else { break };
            at = next;
            let part = self.units[crate::map::index(at)];
            if !part.alive && part.corpse > 0 {
                self.enter_death_alone(at, DEAD);
                assert_eq!(self.units[crate::map::index(at)].corpse, 0, "no body left");
            }
        }
    }

    /// Whether unit `id` died with its animation, whose entry makes the class's death effect
    /// and sound (`PlayDeathEffects_00620122`), and its body still lies there: the views ask as
    /// they find a unit dead since their last frame.
    pub fn died_playing(&self, id: u32) -> bool {
        let Some(unit) = self.unit(id) else { return false };
        let playing = !unit.alive && unit.corpse > 0;
        assert!(!playing || lies_in(unit.action), "a body is in the death family");
        assert_eq!(unit.id, id, "the unit asked");
        playing
    }

    /// One tick of a body (`TickUnit_00547e0e`): unless it is frozen, its death action's
    /// transitions (`FUN_005f0f7e`, at most one), then its class's update.
    pub(crate) fn body_turn(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive && unit.corpse > 0, "a body");
        assert!(lies_in(unit.action), "in the death family");
        // What waits for its garrison's cost waits for good: no transition of its is met. Nor
        // has a plain building's Idle any. One that looks for targets would find some in the
        // original, which asks no hit points of it (0061ac11, 00601c74), but none stands so: a
        // killed one is in Dying, and the buildings that the game's scenarios hold at 0 are walls,
        // houses and churches, none armed (every campaign's read, 2026-12-25). A tower that an
        // edited file held so would look for none **[port]**.
        if !unit.frozen && in_family(unit.action) {
            self.body_transition(index);
        } else if !unit.frozen {
            self.fallen_garrison_turn(index);
        }
        self.body_update(index);
        let after = &self.units[crate::map::index(index)];
        assert!(lies_in(after.action), "the death family keeps it");
        assert!(after.corpse == 0 || after.action != DEAD, "Dead leaves no body");
    }

    /// The first of the current death action's transitions whose outcome has a target moves
    /// the body there (`FUN_00619ff5`), from its class's table, or Generic Death's.
    fn body_transition(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        let mut tried = [(ALWAYS_TRUE, 0u16, 0u16); TRANSITIONS_MAX];
        let mut count = 0;
        if let Some(action) = self.table(&unit).and_then(|t| t.action(unit.action).map(|a| (t, a)))
        {
            let (table, action) = action;
            for transition in table.transitions(action).iter().take(TRANSITIONS_MAX) {
                // The death scripts test one condition a transition; a longer expression is
                // answered by its first.
                let condition = table.conditions(transition)[0];
                tried[count] = (condition, transition.on_true, transition.on_false);
                count += 1;
            }
        } else if let Some(&(_, condition, next)) =
            GENERIC_DEATH.iter().find(|(action, _, _)| *action == unit.action)
        {
            tried[0] = (condition, next, 0);
            count = 1;
        }
        assert!(count <= TRANSITIONS_MAX);
        for &(condition, on_true, on_false) in &tried[..count] {
            let next = if self.death_condition(index, condition) { on_true } else { on_false };
            if next != 0 {
                self.enter_death(index, next);
                return;
            }
        }
    }

    /// A death script's condition on a body (`EEUnitClass::EvaluateCondition` 0061b677 and the
    /// overrides). Any other condition is false.
    fn death_condition(&self, index: u32, condition: u16) -> bool {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive && unit.corpse > 0, "a body's condition");
        let holds = match condition {
            DYING_ANIMATION_FINISHED => self.dying_finished(&unit),
            RESOURCES_ROTTED_AWAY | RESOURCE_DEPLETED => resource_word(&unit) == 0,
            UNIT_ROTTED_AWAY => unit.rot == 0,
            ALWAYS_TRUE => true,
            _ => false,
        };
        assert!(holds || condition != ALWAYS_TRUE, "AlwaysTrue holds");
        holds
    }

    /// `DyingAnimationFinished`: a building has sunk below [`SUNK_BELOW`]
    /// (`EEUCBuilding::EvaluateCondition` 00601a4b); any other unit's animation is held (a
    /// death that does not loop stopped on its last frame), or has a single frame
    /// (`model+0x468`, the frame count, is 1; 0061b677).
    fn dying_finished(&self, unit: &Unit) -> bool {
        let class = self.class_of(unit);
        if crate::units::is_building(class) {
            return unit.z < SUNK_BELOW;
        }
        // An airplane's is done once its crash has stopped it (`crate::airplane_crash`).
        if crate::airplane_crash::crashes_as_airplane(self, unit) {
            assert!(unit.speed >= 0.0, "a speed");
            assert!(!unit.alive, "only the dead are dying");
            return unit.speed == 0.0;
        }
        // A helicopter is done once below the lowest corner of its tile (`crate::crash`).
        if crate::physics::model(class.unit_class) == crate::physics::Model::Helicopter {
            return self.below_ground(unit);
        }
        // A submarine or sea animal is done once below the sea floor (`crate::sinking`).
        if crate::submerged::submerged(class.unit_class) {
            return self.below_floor(unit);
        }
        // A ship or aircraft carrier is done once under the water (`crate::sinking`).
        if let Some(under) = self.under_water(unit) {
            return under;
        }
        let playing = class.animations[usize::from(unit.animation)];
        let frames = u32::from(playing.end).wrapping_sub(u32::from(playing.start)).wrapping_add(1);
        unit.animation_held || frames == 1
    }

    /// A death action's entry (`EEUnitClass::EnterAction` 0061ad41, `EEUCBuilding::EnterAction`
    /// 00601204), and down the chain: ResourcesRotting and UnitRotting set the action of the
    /// unit at `+0x1d0` and run its entry, which does the same for the next, and Dead queues
    /// every unit after it for delete. So the first of a chain's bodies to finish dying takes
    /// those after it along, whatever action they were in; those before it go on alone.
    pub(crate) fn enter_death(&mut self, index: u32, action: u16) {
        assert!(in_family(action), "SetAction keeps a body in the death family");
        self.enter_death_alone(index, action);
        if !matches!(action, RESOURCES_ROTTING | UNIT_ROTTING | DEAD) {
            return;
        }
        let mut at = index;
        for _ in 0..crate::chains::CHAIN_MAX {
            let next = self.chain_next(at).filter(|n| self.units[crate::map::index(*n)].corpse > 0);
            let Some(next) = next else { break };
            at = next;
            self.enter_death_alone(at, action);
        }
        assert_eq!(self.units[crate::map::index(at)].action, action, "the chain's last too");
    }

    /// One body's entry into death action `action` ([`World::enter_death`]).
    fn enter_death_alone(&mut self, index: u32, action: u16) {
        assert!(!self.units[crate::map::index(index)].alive, "a body's entry");
        let unit = self.units[crate::map::index(index)];
        let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class);
        let building = crate::units::is_building(self.class_of(&unit));
        self.units[crate::map::index(index)].action = action;
        match action {
            RESOURCES_ROTTING => {
                // Its entry sets physics action 6 (0061ad41), which ends an airplane's crash. A
                // body saved as it turned to a target it no longer has would crash the original.
                self.units[crate::map::index(index)].physics =
                    crate::behavior::physics::Physics::Hold;
                if !wall {
                    self.start_animation(index, crate::animation::DECAY, false);
                }
                let body = &mut self.units[crate::map::index(index)];
                body.rot = 0;
                if building {
                    body.amount = 0;
                }
            }
            UNIT_ROTTING => {
                // `RemoveUnitFromSelection_00559e80` (0061b25e), then the class's rot time.
                self.rotting_leaves_selection(index);
                let rot = self.rules.classes[usize::from(unit.class)].rot_milliseconds;
                self.units[crate::map::index(index)].rot = rot;
            }
            DEAD => self.units[crate::map::index(index)].corpse = 0,
            // A depleting resource stands (physics action 3, 0061ad41 case 6004).
            RESOURCES_DEPLETING => {
                self.units[crate::map::index(index)].physics = crate::behavior::Physics::Stand;
            }
            _ => {}
        }
        assert_eq!(self.units[crate::map::index(index)].action, action, "entered");
    }

    /// What is left of the turn of unit `index` when its own actions killed it: the class's
    /// update, now a body's (`TickUnit_00547e0e`; [`World::body_turn`] is the next turns').
    pub(crate) fn dying_update(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive && unit.corpse > 0, "killed in its own turn, leaving a body");
        assert!(lies_in(unit.action), "in the death family");
        self.body_update(index);
        let after = &mut self.units[crate::map::index(index)];
        after.garrison_into = None;
        assert!(after.corpse > 0, "an update alone deletes no body");
    }

    /// The animation of unit `index`, killed this tick with no body, in the turn it still takes
    /// or was taking: Dead's entry only queues it for the tick's end, and until then
    /// `TickUnit_00547e0e` runs its class's update (slot 45) as for any other. Dead changed no
    /// animation, so an idle whose loop delay ends in this step picks the next one, with its
    /// draw (0062462b): a citizen a priest converted before its turn (NeoEE, game 451, tick
    /// 23184), or one that went into a garrison in its own turn, whose transitions run before
    /// the update (game 30004, tick 9086). Either steps once: a second step there parted mixed
    /// game 1120 after tick 3044. One deleted, or in a class whose update steps no animation,
    /// does nothing. The rest of that update reaches no other unit (`notes/units.md` 5.2).
    pub(crate) fn gone_animation(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let gone = !unit.alive && unit.corpse == 0 && unit.action == DEAD && !unit.deleted;
        let class = self.class_of(&unit);
        let steps =
            !crate::tick::only_produces(class) && !crate::tick::fish_update(class, unit.class);
        if gone && steps {
            assert!(!unit.rebuilt, "a rebuilt one's old self has its own (`crate::rebuilt`)");
            self.advance_animation(index, self.step_milliseconds());
        }
        assert_eq!(self.units[crate::map::index(index)].action, unit.action, "as dead as it was");
    }

    /// A body's class update (`EEUCLand::UpdateUnit` 00605347 and its kin): a building sinks
    /// while Dying; the animation steps, except a building's with no attack, whose update is
    /// its production (`EEUCBuilding::UpdateUnit` 00601c1f); a resource rots in
    /// ResourcesRotting on the classes that rot it; the rot timer counts down in UnitRotting.
    fn body_update(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let class = *self.class_of(&unit);
        let building = crate::units::is_building(&class);
        let tick = self.step_milliseconds_signed();
        // Physics action 2 is the Dying entry's, which WaitForGarrisonCost's leaves as it is
        // ([`sinks_on`]).
        if building && sinks_on(&unit) && !unit.held {
            self.collapse(index);
            self.collapse_posts(index);
        } else if unit.action == DYING && self.sinks(&unit) {
            // A ship's physics action 2 (`crate::sinking`).
            self.sink_bodies(index);
        } else if unit.physics == crate::behavior::physics::Physics::Crash
            && crate::airplane_crash::crashes_as_airplane(self, &unit)
        {
            // An airplane's physics action 2 (`crate::airplane_crash`).
            self.airplane_crash_step(index);
        } else if unit.physics == crate::behavior::physics::Physics::Crash
            && crate::physics::model(class.unit_class) == crate::physics::Model::Helicopter
        {
            // A helicopter's (`EEUCHelicopter::UpdateUnit` 006048ae; `crate::crash`).
            self.crash_step(index);
        } else if crate::physics::model(class.unit_class) == crate::physics::Model::Land
            && !crate::physics::airborne(class.unit_class)
            && !crate::submerged::submerged(class.unit_class)
            && !(building || unit.held)
            && !matches!(unit.action, RESOURCES_ROTTING | UNIT_ROTTING)
        {
            // A land body's physics action 2 only stops it (`EEPMLand`'s slot 12, 0054ddff),
            // the world's and the herds' too (006256fb runs it at 0062573a): an attacker asking
            // its way later in the tick finds it standing (0060af05). A body whose death has a
            // single frame is in ResourcesRotting before its first update, whose entry sets
            // physics action 6 (0061ad41), which runs no step (00549f82): it keeps its speed,
            // and an attacker goes on taking it for a moving target.
            // The rates of its turn (`+0x17c` to `+0x184`) go with the speed (0054de13).
            let body = &mut self.units[crate::map::index(index)];
            (body.speed, body.yaw_rate, body.attitude.pitch_rate) = (0.0, 0.0, 0.0);
        }
        // The reload goes on counting down after the physics, as a living unit's does
        // (`CountDownAttackTimer_005fe95c`: the update tests no hit points before it).
        if crate::tick::counts_down_attack(&class) {
            self.count_down_reload(index);
        }
        let produces = crate::tick::only_produces(&class);
        if !produces {
            self.advance_animation(index, self.step_milliseconds());
        }
        if unit.action == RESOURCES_ROTTING && self.rots_resources(&unit) {
            self.rot_resources(index, tick);
        } else if unit.action == UNIT_ROTTING {
            let body = &mut self.units[crate::map::index(index)];
            body.rot = body.rot.saturating_sub(tick).max(0);
            // A building's update writes its timer down its chain (`UpdateProduction_00624df8`,
            // 006256b0 on), which a building with an attack does not run.
            if building && produces {
                self.chain_rots_alike(index);
            }
        }
        let after = &self.units[crate::map::index(index)];
        assert!(after.action != UNIT_ROTTING || after.rot >= 0, "the timer stops at 0");
        assert_eq!(after.id, unit.id, "the same body");
    }

    /// Every body after `index` in its chain takes its rot timer (`UpdateProduction_00624df8`).
    fn chain_rots_alike(&mut self, index: u32) {
        let rot = self.units[crate::map::index(index)].rot;
        let mut at = index;
        for _ in 0..crate::chains::CHAIN_MAX {
            let Some(next) = self.chain_next(at) else { break };
            at = next;
            self.units[crate::map::index(at)].rot = rot;
        }
        assert!(rot >= 0, "a timer stops at 0");
        assert_eq!(self.units[crate::map::index(at)].rot, rot, "the chain's last too");
    }

    /// A dying gate's head sinks its posts with it, after itself: `UpdateCollapse` (0054bf34,
    /// 0054c0f7..0054c187), for a unit of class 25 with none before it and one after it, calls
    /// itself on part 0 (`FUN_006030ea`, the one before the chain's last) and on part 4
    /// (`FUN_0060310e`, the last). The posts have no turns of their own (they are on no active
    /// list, `World::joins_when_placed`), so they sink here alone, as fast as the head, and a
    /// dying gate draws six times a tick. A chain of other than five parts sinks no posts
    /// **[port]**: the original's gates always have five.
    fn collapse_posts(&mut self, index: u32) {
        let head = self.units[crate::map::index(index)];
        let gate = self.class_of(&head).unit_class == crate::behavior::gates::GATE_CLASS;
        if !gate || head.container != 0 {
            return;
        }
        let (mut last, mut parts) = (index, 1usize);
        for _ in 0..crate::chains::CHAIN_MAX {
            let Some(next) = self.chain_next(last) else { break };
            (last, parts) = (next, parts + 1);
        }
        if parts != crate::chains::GATE_PARTS {
            return;
        }
        // A last post deleted before the head fell names none before it: the original would call
        // itself on nothing and crash **[port: no post sinks]**.
        let Some(post) = self.chain_container(last) else { return };
        self.collapse(post);
        self.collapse(last);
        assert!(post != index && last != index, "the posts are not the head");
    }

    /// Whether a body's class rots its resource in ResourcesRotting: an air animal (unit class
    /// 28, `EEUCAirAnimal::UpdateUnit` 005fb0fd), or a unit of `EEUCLand`'s classes (5, 8, 15
    /// and 23) on its update's other branch (`FUN_006256fb`): the world's, in a herd
    /// (`u+0x200`), or a herd animal on the map (`IsHerdAnimal_0049e237`); or a fish (object
    /// 315), whose whole update is that rot (`EEUCNaval`'s 0060686f through `FUN_006067a4`),
    /// though its own script never takes it there.
    fn rots_resources(&self, unit: &Unit) -> bool {
        let unit_class = self.class_of(unit).unit_class;
        let land = LAND_UPDATE.contains(&unit_class);
        let fish = unit.class == crate::struck::UNSTRUCK_OBJECT;
        let rots = unit_class == 28
            || fish
            || land && (self.gaia_update(unit) || self.herd_of(unit.id).is_some());
        assert!(!rots || unit_class == 28 || fish || land, "the classes whose update rots");
        rots
    }

    /// Whether `unit` takes the other branch of its class's update (`EEUCLand::UpdateUnit`
    /// 00605347 tests `+0x200`, the owner's `+0x45c` and `IsHerdAnimal_0049e237` first, and on
    /// failing runs `FUN_006256fb`): a unit of `EEUCLand`'s classes that is the world's or a
    /// herd animal on the map. That branch has the physics step, the reload, the scan, the
    /// animation, the shot and the rot, but no turret, cloak, healing or regeneration. A unit
    /// in a herd (`+0x200`) is a herd animal; [`World::herd_of`]'s walk over the herds is left
    /// to the bodies' rot.
    pub(crate) fn gaia_update(&self, unit: &Unit) -> bool {
        let land = LAND_UPDATE.contains(&self.class_of(unit).unit_class);
        let gaia = land && (unit.owner == 0 || self.herd_animal(unit).is_some());
        assert!(!gaia || land, "only the land update has the branch");
        gaia
    }

    /// ResourcesRotting's rot (`FUN_006256fb`): the timer gathers the tick's milliseconds, and
    /// past 4000 the resource loses one unit for each whole 4000, at least 0, and the timer
    /// keeps the rest.
    fn rot_resources(&mut self, index: u32, tick: i32) {
        let body = &mut self.units[crate::map::index(index)];
        let mut timer = tick.saturating_add(body.rot);
        if timer > ROT_PERIOD_MILLISECONDS {
            let lost = u32::try_from(timer / ROT_PERIOD_MILLISECONDS).unwrap_or(0);
            if body.load > 0 {
                body.load = body.load.saturating_sub(lost);
            } else {
                body.amount = body.amount.saturating_sub(lost);
            }
            timer %= ROT_PERIOD_MILLISECONDS;
        }
        body.rot = timer;
        assert!(body.rot <= ROT_PERIOD_MILLISECONDS || tick > ROT_PERIOD_MILLISECONDS);
        assert!(body.rot >= 0 || tick < 0, "a timer counting up");
    }

    /// How far a fallen building has tipped back, in radians ([`tips`]): what its collapse has
    /// added up ([`World::collapse`]); 0 for what still stands and for what is no building.
    pub fn collapse_pitch(&self, unit: &Unit) -> f32 {
        let pitch = if tips(unit, self.class_of(unit)) { unit.attitude.pitch } else { 0.0 };
        assert!(pitch.is_finite(), "an angle");
        let raises = self.class_of(unit).garrison_capacity > 0;
        assert!(!unit.alive || pitch == 0.0 || raises, "what stands is level, unless raised");
        pitch
    }

    /// A dying building's physics (`EEPMBuilding::UpdateCollapse` 0054bf34): two synchronized
    /// draws shake its place, `(0.5 − u) × 0.01` on x then y, and it sinks by the tick's game
    /// seconds times 0.13; the new place, height included, is taken only when it stays on the
    /// same tile on both axes. First, whether or not it then stays, all but the Airport tip back:
    /// the yaw and pitch are read off the held transformation's forward axis, the pitch gains the
    /// seconds times 0.07, and the transformation is made again from the two (0054bf9d to
    /// 0054bffc). A building two tiles wide stands on a tile's corner, where about three shakes in
    /// four are refused, so its height does not tell its tilt; and shots are tested against the
    /// tilted body (`crate::struck`).
    pub(crate) fn collapse(&mut self, index: u32) {
        use crate::scalar::X87;
        let seconds = self.step.seconds;
        // Each draw is used as `URandom::Generate` leaves it on the stack, unstored
        // (`fsubr` at 0054c00d and 0054c02a, right after the call).
        let (x_draw, y_draw) = (self.random_quotient(), self.random_quotient());
        let body = &mut self.units[crate::map::index(index)];
        if body.class != AIRPORT {
            let made = crate::models::oriented(body.yaw, body.attitude.pitch, 0.0, [0.0; 3]);
            let held = body.file_rows().unwrap_or(made);
            body.file_axes = None;
            let pitch = rts_engine::trig::arc_cos(-held[9]) - crate::scalar::HALF_PI;
            body.yaw = crate::scalar::atan2(-held[1], held[5]);
            body.attitude.pitch = (X87::load(seconds) * TIP_RATE + pitch).store();
            assert!(body.attitude.pitch.is_finite(), "a pitch");
        }
        let x = (X87::load(SHAKE_CENTRE) - x_draw) * SHAKE + body.x;
        let y = body.y + (X87::load(SHAKE_CENTRE) - y_draw) * SHAKE;
        let z = X87::load(body.z) - X87::load(seconds) * SINK_RATE;
        let (x, y, z) = (x.store(), y.store(), z.store());
        let floor = |v: f32| {
            let r = X87::load(v).round();
            #[allow(clippy::cast_precision_loss, reason = "a tile coordinate")]
            if v < r as f32 { r - 1 } else { r }
        };
        let stays = floor(x) == floor(body.x) && floor(y) == floor(body.y);
        if stays {
            (body.x, body.y, body.z) = (x, y, z);
        }
        assert!(body.x.is_finite() && body.y.is_finite(), "a place on the map");
        assert!(body.z.is_finite(), "a height");
        if stays {
            // The lookups follow the place; the height is the body's own, not the ground's.
            self.moved(index);
            self.units[crate::map::index(index)].z = z;
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;

    /// A tick's milliseconds in the fixtures.
    const TICK: u32 = 50;

    /// A unit killed on the move keeps its speed and its turn until its body's first update, whose
    /// physics action 2 stores 0 (`EEPMLand`'s slot 12, 0054ddff): till then an attacker takes
    /// it for a moving target (0060af05). So does the world's (006256fb at 0062573a).
    #[test]
    fn a_body_stops_on_its_own_turn() {
        for owner in [0, 1] {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(3);
            let id = world.spawn(owner, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).speed = 0.5;
            world.unit_mut(index).yaw_rate = 1.5;
            kill(&mut world, index);
            let speed = |world: &World<'_>| world.units()[crate::map::index(index)].speed;
            assert_eq!(speed(&world).to_bits(), 0.5f32.to_bits(), "as it fell");
            world.body_update(index);
            assert_eq!(speed(&world).to_bits(), 0, "stopped, player {owner}");
            let rate = world.units()[crate::map::index(index)].yaw_rate;
            assert_eq!(rate.to_bits(), 0, "its turn too, player {owner}");
        }
    }

    /// A unit killed on the move whose death has a single frame (the fixtures' classes) leaves
    /// Dying on its first turn, before its update: its physics action is 6 by then (0061ad41),
    /// not the 2 that stops a body, so it keeps its speed for as long as it lies there, as
    /// NeoEE's tank did in deathmatch game 1100 after tick 9136.
    #[test]
    fn a_body_past_dying_before_its_first_update_keeps_its_speed() {
        let mut fixture = Fixture::new();
        fixture.classes[1].rot_milliseconds = 5000;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).speed = 0.5;
        kill(&mut world, index);
        for action in [RESOURCES_ROTTING, UNIT_ROTTING, UNIT_ROTTING] {
            world.body_turn(index);
            let body = world.units()[crate::map::index(index)];
            assert_eq!(body.action, action, "the turn's transition");
            assert_eq!(body.speed.to_bits(), 0.5f32.to_bits(), "never stopped");
        }
    }

    /// A body's reload goes on down each tick, held at 0, frozen or not: 005fe95c is called before
    /// anything in the update asks for hit points. NeoEE's saves show it part way down.
    #[test]
    fn a_body_s_reload_counts_down() {
        let mut fixture = Fixture::new();
        fixture.classes[1].rot_milliseconds = 5000;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        kill(&mut world, index);
        world.unit_mut(index).reload_milliseconds = 2 * TICK.cast_signed() + 20;
        let mut left = [0i32; 4];
        for held in &mut left {
            world.body_turn(index);
            *held = world.units()[crate::map::index(index)].reload_milliseconds;
        }
        assert_eq!(left, [70, 20, 0, 0], "a tick's milliseconds a turn");
    }

    /// Kills the unit at `index` the way a shot does.
    fn kill(world: &mut World<'_>, index: u32) {
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
    }

    /// Generic Death with no table (the fixtures have none), on a land unit whose death
    /// animation has one frame: Dying is finished at its first turn (a single frame,
    /// `model+0x468 == 1`), ResourcesRotting at the next (nothing to rot), and UnitRotting
    /// counts the class's rot time down by the tick before Dead queues the body for delete.
    /// The rot timer reads the class's time on entering UnitRotting, less a tick each update.
    #[test]
    fn a_body_dies_rots_and_is_deleted() {
        let mut fixture = Fixture::new();
        fixture.classes[1].rot_milliseconds = 200;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        kill(&mut world, index);
        let body = world.units()[crate::map::index(index)];
        assert_eq!((body.alive, body.corpse, body.action), (false, BODY, DYING));
        let mut seen = std::vec::Vec::new();
        for _ in 0..10 {
            world.body_turn(index);
            let body = world.units()[crate::map::index(index)];
            seen.push((body.action, body.rot));
            if body.corpse == 0 {
                break;
            }
        }
        assert_eq!(
            seen,
            [
                (RESOURCES_ROTTING, 0),
                (UNIT_ROTTING, 150),
                (UNIT_ROTTING, 100),
                (UNIT_ROTTING, 50),
                (UNIT_ROTTING, 0),
                (DEAD, 0),
            ]
        );
    }

    /// `KillStrandedUnits` (00557585) queues a body for delete too, though nothing kills it: it
    /// lies there, takes its turn as any body in the first tick, and goes at that tick's end,
    /// long before it has rotted.
    #[test]
    fn a_stranded_body_goes_at_the_tick_s_end() {
        let mut fixture = Fixture::new();
        fixture.classes[1].rot_milliseconds = 100_000;
        let mut world = fixture.world(1);
        let [body, other] = [3.5, 5.5].map(|x| world.spawn(1, 1, x, 3.5, None).unwrap());
        for id in [body, other] {
            let index = world.index_of(id).unwrap();
            kill(&mut world, index);
        }
        assert!(!world.strand_loaded(body, true), "dead already");
        assert_eq!(world.unit(body).unwrap().corpse, LAST_TICK, "queued");
        world.body_turn(world.index_of(body).unwrap());
        assert_eq!(world.unit(body).unwrap().action, RESOURCES_ROTTING, "its turn taken");
        world.delete_queued();
        assert!(world.unit(body).is_none_or(|u| u.deleted), "gone");
        assert_eq!(world.unit(other).unwrap().corpse, BODY, "the other lies on");
    }

    /// A unit killed without its animation is Dead at once, with no body; a frozen body takes
    /// no transition but its timer still runs (the class's update is not the action's).
    #[test]
    fn dead_at_once_and_frozen_bodies() {
        let mut fixture = Fixture::new();
        fixture.classes[1].rot_milliseconds = 1000;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.remove_as(index, crate::units::Killed::Gone);
        let gone = world.units()[crate::map::index(index)];
        assert_eq!((gone.corpse, gone.action), (0, DEAD));
        let other = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let other = world.index_of(other).unwrap();
        kill(&mut world, other);
        world.body_turn(other);
        world.body_turn(other);
        assert_eq!(world.units()[crate::map::index(other)].action, UNIT_ROTTING);
        world.unit_mut(other).frozen = true;
        world.body_turn(other);
        let body = world.units()[crate::map::index(other)];
        assert_eq!((body.action, body.rot), (UNIT_ROTTING, 900), "the timer runs, frozen");
    }

    /// A unit converted, or gone with no body, before its turn in the tick still takes that turn:
    /// an idle whose loop delay ends in the tick's step draws once for the next one (0062462b in
    /// 006054d6; NeoEE, game 451, tick 23184). One with time left draws nothing, and one deleted
    /// at a tick's end has no turn to draw in.
    #[test]
    fn a_unit_gone_before_its_turn_still_picks_its_next_idle() {
        use crate::animation::{Animation, IDLE};
        let idle = Animation {
            start: 16,
            end: 30,
            frame_milliseconds: 100,
            loop_delay_milliseconds: 1000,
            looping: true,
            ..Animation::default()
        };
        for converted in [true, false] {
            for (waited, deleted, draws) in
                [(950, false, true), (949, false, false), (950, true, false)]
            {
                let mut fixture = Fixture::new();
                fixture.classes[1].animations[usize::from(IDLE)] = idle;
                fixture.players = 3;
                let mut world = fixture.world(1);
                let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
                world.step();
                let index = world.index_of(id).unwrap();
                world.start_animation(index, IDLE, true);
                world.unit_mut(index).frame_milliseconds = waited;
                assert_eq!(world.step_milliseconds(), TICK, "a tick at the defaults");
                world.added.ticking = true;
                if converted {
                    world.convert(index, 2).expect("room for it");
                } else {
                    world.remove_as(index, crate::units::Killed::Gone);
                }
                world.unit_mut(index).deleted = deleted;
                let before = world.random_state();
                world.unit_turn(index, 1);
                let drew = world.random_state() != before;
                assert_eq!(drew, draws, "converted {converted}, {waited} ms, deleted {deleted}");
                let after = world.random_state();
                world.unit_mut(index).deleted = true;
                world.gone_animation(index);
                assert_eq!(world.random_state(), after, "no other turn");
            }
        }
    }

    /// The mixed game 5035 at tick 650: a chain whose last part is already dying is removed
    /// outright, and the dying part goes with it, its body too (0061ad41's Dead). Killed with
    /// their animation instead, the others leave it to its own death.
    #[test]
    fn a_dying_part_goes_with_a_chain_removed_at_once() {
        use crate::behavior::gates::tests::{gate_at, with_gate};
        for how in [crate::units::Killed::Gone, crate::units::Killed::Dying] {
            with_gate(|world| {
                let parts = gate_at(world, 1, (6, 5));
                let slots = parts.map(|part| world.index_of(part).unwrap());
                let last = (0..5).map(|p| slots[p]).find(|p| world.chain_next(*p).is_none());
                let (head, last) = (world.chain_head(slots[0]), last.unwrap());
                kill(world, last);
                let body = |world: &World<'_>, at: u32| world.units()[crate::map::index(at)].corpse;
                assert!(body(world, last) > 0, "it leaves a body");
                world.unit_mut(head).hit_points = 0;
                world.kill_as(head, how);
                assert!(slots.iter().all(|p| !world.units()[crate::map::index(*p)].alive));
                assert_eq!(body(world, last) == 0, how == crate::units::Killed::Gone);
            });
        }
    }

    /// A rotting resource on the gaia branch (owner 0) loses a unit for every whole 4000 ms,
    /// counted strictly past 4000 (`4000 < timer`), the timer keeping the rest; a player's
    /// unit of another class keeps its resource, so its body stays in ResourcesRotting.
    #[test]
    fn resources_rot_on_the_gaia_branch() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(1);
        assert_eq!(world.step_milliseconds(), TICK);
        let id = world.spawn(0, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).amount = 3;
        kill(&mut world, index);
        world.body_turn(index);
        assert_eq!(world.units()[crate::map::index(index)].action, RESOURCES_ROTTING);
        let mut amounts = std::vec::Vec::new();
        for _ in 0..90 {
            world.body_turn(index);
            let body = world.units()[crate::map::index(index)];
            if body.action != RESOURCES_ROTTING {
                break;
            }
            amounts.push(body.amount);
        }
        // The entry's tick and 79 more reach 4000 without passing it; the next loses a unit.
        assert_eq!(amounts.iter().filter(|a| **a == 3).count(), 79);
        assert_eq!(amounts[79], 2);
        let kept = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let kept = world.index_of(kept).unwrap();
        world.unit_mut(kept).amount = 3;
        kill(&mut world, kept);
        for _ in 0..100 {
            world.body_turn(kept);
        }
        let body = world.units()[crate::map::index(kept)];
        assert_eq!((body.action, body.amount), (RESOURCES_ROTTING, 3), "a player's keeps it");
    }

    /// A dying building sinks: two draws a tick, `0.13 × 0.05` lower each tick its shake stays
    /// on its tile, and it is finished once below -2.0, when it enters ResourcesRotting with
    /// its resource word cleared.
    #[test]
    fn a_building_sinks_before_it_rots() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 2;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        kill(&mut world, index);
        let mut turns = 0;
        for _ in 0..1000 {
            let before = world.random_state();
            let z = world.units()[crate::map::index(index)].z;
            world.body_turn(index);
            turns += 1;
            let body = world.units()[crate::map::index(index)];
            if body.action != DYING {
                assert!(z < SUNK_BELOW, "it left Dying once sunk");
                break;
            }
            assert_ne!(world.random_state(), before, "a sinking tick draws");
            assert!(body.z <= z, "never rises");
            // It tips back by 0.07 a second, every tick, sunk or not, to within a step of the
            // original's sine table (π / 16384) a tick, through which each tick reads it back.
            let pitch = world.collapse_pitch(&body);
            let tipped = 0.07 * 0.05 * f32::from(i16::try_from(turns).unwrap());
            let slack = crate::scalar::PI / 16384.0 * f32::from(i16::try_from(turns).unwrap());
            assert!((pitch - tipped).abs() < slack, "{pitch} after {turns} at {}", body.z);
            assert_eq!(world.collapse_pitch(&Unit { alive: true, ..body }), 0.0, "it stands");
            assert_eq!(body.tile(), (3, 3), "the shake keeps its tile");
        }
        // 2.0 / 0.0065 is 308 ticks, more when a shake leaves the tile and is refused.
        assert!(turns > 300, "{turns}");
        assert_eq!(world.units()[crate::map::index(index)].amount, 0);
    }

    /// The collapse writes the body's transformation alone (0054bf34 ends in the one setter at
    /// 0054c0f1), so wherever in its middle's tile the shaking takes a body, it counts for the
    /// tile the building was placed by: two tiles wide about (6, 6), three about (6.5, 6.5).
    /// Half a tile of drift is what the rounding of a live unit's corner would have moved.
    #[test]
    fn a_shaken_body_keeps_the_tile_of_its_building() {
        for (size, middle, corner) in [(2, 6.0, 5), (3, 6.5, 5)] {
            let mut fixture = Fixture::new();
            fixture.classes[1].unit_class = 2;
            fixture.classes[1].tile_size = size;
            let mut world = fixture.world(1);
            let id = world.spawn(1, 1, middle, middle, None).unwrap();
            let index = world.index_of(id).unwrap();
            let tile = |world: &World<'_>| {
                let unit = &world.units()[crate::map::index(index)];
                (crate::original::tile_of(world, unit, true), world.anchor(unit))
            };
            assert_eq!(tile(&world), ((corner, corner), (5, 5)), "as placed");
            kill(&mut world, index);
            for (x, y) in [(6.01, 6.503), (6.99, 6.01), (6.44, 6.99)] {
                (world.unit_mut(index).x, world.unit_mut(index).y) = (x, y);
                assert_eq!(tile(&world), ((corner, corner), (5, 5)), "at ({x}, {y})");
            }
        }
    }

    /// A building two tiles wide stands on a tile's corner, so a shake toward it leaves the tile
    /// and is refused: the body keeps its place and height, and tips back all the same (0054bffc
    /// comes before the tile's test). The transformation shots meet shows the tilt (0061f8c4 on
    /// `+0x130`; party game 7007, tick 20,468: level in place, its forward axis 0.0052 down).
    /// The Airport stays level.
    #[test]
    fn a_body_that_keeps_its_place_tips_all_the_same() {
        let mut fixture = Fixture::new();
        while fixture.classes.len() <= usize::from(AIRPORT) {
            fixture.classes.push(fixture.classes[1]);
        }
        for class in [1, usize::from(AIRPORT)] {
            fixture.classes[class].unit_class = 2;
            fixture.classes[class].tile_size = 2;
        }
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 6.0, 6.0, None).unwrap();
        let index = world.index_of(id).unwrap();
        kill(&mut world, index);
        let mut refused = 0;
        for _ in 0..40 {
            let before = world.units()[crate::map::index(index)];
            world.body_turn(index);
            let after = world.units()[crate::map::index(index)];
            refused += u32::from(after.z.to_bits() == before.z.to_bits());
            let gained = world.collapse_pitch(&after) - world.collapse_pitch(&before);
            assert!((gained - 0.07 * 0.05).abs() < crate::scalar::PI / 16384.0, "{gained}");
            let rows = world.placement(&after);
            assert_eq!(rows[9], crate::scalar::sin(after.attitude.pitch), "tilted for a shot");
            assert_eq!([rows[3], rows[7], rows[11]], [after.x, after.y, after.z], "in place");
        }
        assert!(refused > 0, "some shake was refused");
        // NeoEE's own numbers for building 02000008 after one collapse of 75 ms (7007).
        world.unit_mut(index).attitude.pitch = 0.0;
        world.step.seconds = 0.075;
        world.collapse(index);
        let rows = world.placement(&world.units()[crate::map::index(index)]);
        let read = [rows[5], rows[6], rows[9], rows[10]].map(f32::to_bits);
        assert_eq!(read, [0x3f7f_ff26, 0xbba9_a3d3, 0x3ba9_a3d3, 0x3f7f_ff26], "as probed");
        let airport = world.unit_mut(index);
        (airport.class, airport.attitude.pitch) = (AIRPORT, 0.0);
        world.collapse(index);
        let body = world.units()[crate::map::index(index)];
        assert_eq!((world.collapse_pitch(&body), body.attitude.pitch), (0.0, 0.0), "level");
    }

    /// A collapse's shake uses each draw unstored, as `URandom::Generate` leaves it on the
    /// stack (0054c00d, 0054c02a): `(0.5 − u)·0.01 + x`, one store, from a twin's draws.
    #[test]
    fn a_collapse_shakes_by_the_unstored_draws() {
        use crate::scalar::X87;
        let build = |fixture: &mut Fixture| fixture.classes[1].unit_class = 2;
        let (mut fixture, mut twin_fixture) = (Fixture::new(), Fixture::new());
        build(&mut fixture);
        build(&mut twin_fixture);
        let mut world = fixture.world(1);
        let mut twin = twin_fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        twin.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        assert_eq!(world.random_state(), twin.random_state(), "the same generator");
        world.collapse(index);
        let (u, v) = (twin.random_quotient(), twin.random_quotient());
        let x = ((X87::load(SHAKE_CENTRE) - u) * SHAKE + 3.5).store();
        let y = (3.5 + (X87::load(SHAKE_CENTRE) - v) * SHAKE).store();
        let body = world.units()[crate::map::index(index)];
        assert_eq!((body.x, body.y), (x, y), "shaken by the draws as drawn");
        assert_eq!(world.random_state(), twin.random_state(), "two draws");
    }

    /// The death family is the six actions 6000 to 6005 `FUN_00619030` registers, and no
    /// neighbour: 5999 and 6006 are other actions' ids.
    #[test]
    fn the_death_family_is_six_actions() {
        assert!(in_family(DYING) && in_family(DEAD) && in_family(RESOURCES_DEPLETING));
        assert!(in_family(6005), "the last registered");
        assert!(!in_family(5999) && !in_family(6006));
        assert_eq!(FAMILY.clone().count(), 6);
        assert_eq!([DYING, RESOURCES_ROTTING, UNIT_ROTTING, DEAD], [6000, 6001, 6002, 6003]);
    }

    /// `EEComplexUnit::Kill` (005ed43f) with its animation: the body is made, its travel is
    /// cleared (no waypoints, not blocked), a building's resource word is zeroed first
    /// (`EEUCBuilding::EnterAction` 00601204) but a land unit's is kept, and Dying starts the
    /// death animation.
    #[test]
    fn a_fall_clears_travel_and_a_buildings_resource_word() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 2;
        let mut world = fixture.world(1);
        let walker = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let walker = world.index_of(walker).unwrap();
        let house = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
        let house = world.index_of(house).unwrap();
        for index in [walker, house] {
            let unit = world.unit_mut(index);
            (unit.amount, unit.waypoint_count, unit.waypoint_next, unit.blocked_ms) =
                (5, 3, 1, 9.0);
            kill(&mut world, index);
        }
        let walker = world.units()[crate::map::index(walker)];
        let house = world.units()[crate::map::index(house)];
        for body in [walker, house] {
            assert_eq!((body.corpse, body.action), (BODY, DYING));
            assert_eq!((body.waypoint_count, body.waypoint_next, body.blocked_ms), (0, 0, 0.0));
            assert_eq!(body.animation, crate::animation::DIE, "the death animation");
        }
        assert_eq!(walker.amount, 5, "a land unit keeps its resource");
        assert_eq!(house.amount, 0, "a building's is cleared");
    }

    /// A carrier's load rots before its amount does: `FUN_006256fb` takes a unit a whole
    /// 4000 ms from the load when it holds some, and the timer keeps the remainder; one tick
    /// short of 4000 takes none.
    #[test]
    fn a_rotting_load_loses_its_units_and_keeps_the_remainder() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(1);
        let id = world.spawn(0, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = world.unit_mut(index);
        (unit.load, unit.amount, unit.rot) = (4, 9, 3950);
        world.rot_resources(index, 50);
        let body = world.units()[crate::map::index(index)];
        assert_eq!((body.load, body.amount, body.rot), (4, 9, 4000), "4000 is not past 4000");
        world.rot_resources(index, 50);
        let body = world.units()[crate::map::index(index)];
        assert_eq!((body.load, body.amount, body.rot), (3, 9, 50), "one whole period");
        world.unit_mut(index).rot = 0;
        world.rot_resources(index, 12_100);
        let body = world.units()[crate::map::index(index)];
        assert_eq!((body.load, body.rot), (0, 100), "three periods, saturating at 0");
    }

    /// Which classes rot their resources (`EEUCAirAnimal::UpdateUnit` 005fb0fd, `FUN_006256fb`):
    /// an air animal (28) always; the land classes (5, 8, 15, 23) only in the world's hands or
    /// a herd; any other class never.
    #[test]
    fn only_some_classes_rot_their_resources() {
        let mut fixture = Fixture::new();
        for (class, kind) in [(1, 28), (2, 5), (3, 8), (4, 3)] {
            fixture.classes[class].unit_class = kind;
        }
        let mut world = fixture.world(1);
        let mut rots = |owner: u8, class: u16| {
            let id = world.spawn(owner, class, 3.5 + f32::from(class), 3.5, None).unwrap();
            let unit = world.units()[crate::map::index(world.index_of(id).unwrap())];
            world.rots_resources(&unit)
        };
        assert!(rots(1, 1), "an air animal, a player's too");
        assert!(rots(0, 2), "the world's land class");
        assert!(rots(0, 3), "the world's other land class");
        assert!(!rots(1, 2), "a player's is not");
        assert!(!rots(0, 4), "another class never");
    }
}

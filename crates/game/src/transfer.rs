//! What a unit the original builds anew from another keeps of it, and how one that changes hands
//! starts again **[sure, read in the decompilation and the disassembly]**.
//!
//! `ReplaceUnitForNewOwner_0062f2e5` makes a new unit and has it copy the old one (slot 2,
//! `EEComplexUnit::CopyFrom` 005e979b). The port plays both on one unit where it rebuilds it in
//! place (`crate::rebuilt`: `World::set_owner`, a tech's conversion, a full garrison's upgrade),
//! so what the copy carries over is there already, and this module gives what it does *not*
//! carry; a priest's conversion makes the new unit in a slot of its own, and takes it all here.
//!
//! **Carried** ([`World::copy_old_unit`]): the position, facing and turning rates (`+0x130` to
//! `+0x190`), the flier's attitude (`+0x210`, `+0x220`), the contact point and yaw (`+0x118`,
//! `+0x214`), the triggers' marks (`+0xcc`), the turrets' angles (between two of one object only,
//! 005e9954: an upgraded unit's turrets start at rest), the speed and opacity, the
//! crowding count (`+0x318`), the conversion clock (`+0x300`), the exit angle (`+0x224`), a
//! gate's opening (`+0x228`), where it stood (`+0xdc`), the frozen, hidden and startled bytes,
//! the goal queues behind queue 0 (a building's rally goals, an airport's commands), the airport
//! it belongs to, the garrison count (`CopyGarrisonCountToReplacement_00638bee`) and whether it
//! is finished and paid for (`+0x340`, `+0x338`).
//!
//! **As shares** of the new unit's own maxima, stored and rounded one by one: the last-seen hit
//! points (`+0x29c`), the mana (`+0x2d0`) and the flight time (`+0x28c`); the attack timer is
//! `World::carry_reload`'s.
//!
//! **The stance** (`+0x208`, [`World::carry_stance`]) is the old unit's, the class's own
//! included; but a unit passing to a person (player slot 29, `IsHuman`) with `dbunitbehavior`
//! position 3 or 4, which only the computer players give, takes its class's own again, and
//! position 5 when its class has none.
//!
//! **The passengers** (`FUN_00638b72`, [`World::passengers_handed`]), the last aboard first:
//! each is let out (`UnloadOccupant_005eed30`, off the map as it is, Idle entered unless it is a
//! computer player's flier), changes hands too when its holder does (`ChangeUnitOwner_00638670`
//! with its statistics), and boards the new holder, entering Idle again if a goal is left
//! (`TakeUnitOffMap_005ef8a8`). So the list comes out reversed, and each may lose two goals.
//!
//! **Left behind**, as `Reset` (005ecd26) made the new unit: the group (`+0x1c8`), the attacker
//! (`+0x1dc`), the last resource gathered (`+0x1f4`), the worker place (`+0x1f8`), high mode
//! (`+0x342`), the weapon mount (`+0x2e8`), the place in the air traffic control, the waypoint's
//! blocker; and ([`World::rebuilt_afresh`]) the formation lane and slot, the blocked times, the
//! push, the head-on wait, the order code, the tiles avoided, the targets given up on (at the
//! tick's end, `World::rebuilt_marks_go`), the area effects received, the citizen's build queue,
//! the flag an airport's script sets, its place on the tiles' lists and its contacts, and the progress of its animation. The goals are cloned
//! (goal slot 4), each starting its attempts again.
//!
//! **Changing hands** ([`World::starts_for_new_owner`], the end of `ChangeUnitOwner_00638670`):
//! goal queue 0, the citizen's build queue and the production are emptied, and the unit enters
//! an action, with that entry's draws: Circle (1008) for an airplane, its own action again for a
//! finished gate, Idle for the rest. A finished wall that is no guard tower keeps its action and
//! restarts its animation, and no wall enters anything (`class+0x612`). What the old unit's
//! buildings had queued is refunded to its old owner by its kill (`ClearProductionQueue`
//! 005e94c1).

use crate::behavior::{Goal, Target};
use crate::rally::{Rallies, Rally};
use crate::repair_sites::{GUARD_TOWERS, WALL_SET};
use crate::transport::Ferry;
use crate::units::{Item, Unit};
use crate::world::World;

/// The `dbunitbehavior` positions a person's unit does not keep (`VectorElementAt(3)` and `(4)`
/// at 005e98c1 and 005e98d7), and the one a unit of a class with none takes (005e9916).
const COMPUTER_STANCES: [u8; 2] = [3, 4];
const FALLBACK_STANCE: u8 = 5;
/// Airplanes' unit class, whose first action for a new owner is Circle.
const AIRPLANE_CLASS: i32 = 3;

impl World<'_> {
    /// Unit `index` is about to be given away in place: what its old unit's kill
    /// (`EEComplexUnit::Kill` 005ed43f) undoes for its old owner, while it is still that
    /// player's: the group and the air traffic left, the worker place given up, goal queue 0
    /// emptied, and the waiting production refunded. Returns the resource of that place: its
    /// waiter is woken only by the kill itself ([`World::given_away`]).
    pub(crate) fn leaves_old_owner(&mut self, index: u32) -> Option<u32> {
        let old = self.units[crate::map::index(index)];
        assert!(old.alive, "a standing unit changes hands");
        // In a tick the new unit takes a number of its own, and the group's path request names
        // the old one until its owner's next upkeep.
        if self.added.ticking {
            self.group_leave_replaced(index);
        } else {
            self.group_leave(index);
        }
        self.leave_traffic(index);
        let place = self.release_place(index);
        self.clear_goals(index);
        if old.queue_length > 0 {
            self.note_lost_producer(index);
            self.clear_production_queue(index);
        }
        let unit = &self.units[crate::map::index(index)];
        assert_eq!(unit.queue_length, 0, "nothing in production");
        assert!(!unit.goal.is_some(), "no goal");
        place
    }

    /// What unit `index`, rebuilt in place from `old` as `class` for its owner, does not keep of
    /// it, and what it keeps as a share of its own maxima (see the module's note). Only in play:
    /// outside a tick the port rebuilds the units a file restores, which keep their state
    /// (`crate::rebuilt`).
    pub(crate) fn rebuilt_from(&mut self, index: u32, old: &Unit, class: u16) {
        // A tilt it holds is one its new class may have: a class leaning another way stands
        // with the ground **[port: the new unit's transformation is not traced]**.
        let leans = |class: u16| crate::models::leans(&self.rules.classes[usize::from(class)]);
        if leans(old.class) != leans(class) {
            self.units[crate::map::index(index)].held_tilt = None;
        }
        if !self.added.ticking {
            return;
        }
        // `EEComplexUnit::CopyFrom` (005e979b) marks the unit it fills in (`+0x343`).
        self.units[crate::map::index(index)].copied = true;
        let owner = self.units[crate::map::index(index)].owner;
        self.carry_shares(index, old, (owner, class));
        let stance = self.carry_stance(old, (owner, class));
        self.group_leave_replaced(index);
        self.set_worker_place(index, None, true);
        self.rebuilt_leaves_loads(index);
        let unit = &mut self.units[crate::map::index(index)];
        unit.stance = stance;
        (unit.attacker, unit.last_gathered, unit.blocker) = (None, None, None);
        (unit.high, unit.weapon_mount) = (false, 0);
        self.uncount_production(index);
        let unit = &self.units[crate::map::index(index)];
        assert!(unit.alive, "the new unit stands");
        assert!(unit.place.is_none(), "no worker place");
    }

    /// The old unit's kill (005ed43f) empties its goal queues, and the clone of a load goal takes
    /// it out of the set of the load its container holds (slot 19, 00613992). `CopyFrom` puts the
    /// new unit in no set, though it has a clone of the clone: so the container no longer waits
    /// for it. One still awaited while at another goal has no clone to take it out, and the
    /// tick's end puts the new unit in its place (the load goal's slot 27, 00613d0b), as the
    /// port's stands already.
    fn rebuilt_leaves_loads(&mut self, index: u32) {
        self.garrison_goals_leave(index);
        let unit = self.units[crate::map::index(index)];
        if let Ferry::Boarding { transport } = unit.ferry {
            if self.holds_load(transport) {
                self.units[crate::map::index(index)].ferry = Ferry::None;
            }
        }
        let after = &self.units[crate::map::index(index)];
        assert_eq!(after.goal, unit.goal, "the clone stays its goal");
        assert_eq!(after.held, unit.held, "one aboard stays aboard");
    }

    /// The rest of what unit `index`, rebuilt in place from `old` and already of its new class,
    /// does not keep (see the module's note): `EEComplexUnit::CopyFrom` (005e979b) copies none
    /// of it, so it stands as `Reset` (005ecd26) and `Initialize_005ed24b` left the new unit.
    /// The old unit's path request, graph search and contacts go with its kill (005ed43f), and
    /// the new one is on no tile's list and in no region's cell until the tick's end
    /// (`World::place_queued_units`). Only in play, as [`World::rebuilt_from`].
    pub(crate) fn rebuilt_afresh(&mut self, index: u32, old: &Unit) {
        // `CopyFrom` marks the copy (`+0x343`), in play or not, and copies the old unit's whole
        // transformation (005e97fe to 005e980b): it stands at the very height the old one had, a
        // building the hundredth above its levelled ground that `World::moved` does not know.
        assert!(old.z.is_finite(), "a height");
        let unit = &mut self.units[crate::map::index(index)];
        (unit.copied, unit.z) = (true, old.z);
        // Its turrets are at rest unless it is the very object it was (005e994e to 005e99b7).
        if unit.class != old.class {
            unit.turret_angles = [0.0; crate::turrets::TURRETS_MAX];
        }
        if !self.added.ticking {
            return;
        }
        assert!(self.units[crate::map::index(index)].id != old.id, "a new unit");
        self.rebuilt_target_gone(old);
        self.remove_path_requests(old.id);
        self.cancel_routes(old.id);
        self.build_spill.clear(old.id);
        self.clear_builds(index);
        let class = self.rules.classes[usize::from(self.units[crate::map::index(index)].class)];
        let made = Unit::default();
        let unit = self.unit_mut(index);
        (unit.lane, unit.formation_slot, unit.order_code) = (0, None, 0);
        (unit.blocked_ms, unit.blocked_before_ms, unit.push) = (0.0, 0.0, (0.0, 0.0));
        (unit.head_on_until, unit.arrived, unit.launch) = (0, false, None);
        unit.avoid = made.avoid;
        // The targets given up on are the old unit's until the tick's end
        // (`World::rebuilt_marks_go`).
        if !unit.rebuilt {
            self.rebuilt_marks_go(index);
        }
        let unit = self.unit_mut(index);
        (unit.heartened, unit.shaken) = (0, 0);
        unit.water_mode = crate::water::class_mode(&class);
        // The area effects it receives come with their next beat (`crate::areas`).
        unit.cloaked = class.cloaked;
        // Those of the old unit listed at the last beat stay listed until it.
        (unit.morale, unit.shielded, unit.cloak_range) = (0, 0, 0);
        (unit.healing, unit.houses, unit.morale_from) = (made.healing, made.houses, 0);
        (unit.houses_placed, unit.houses_held) = (made.houses_placed, made.houses_held);
        self.goals_cloned(index);
        self.old_idle_noted(index, old);
        self.rebuilt_animation(index);
        self.clear_contacts(index);
        // A simple unit waits for no placement (`World::rebuild_as_new`), so nothing would list
        // it again: it keeps its place **[port]**.
        if self.unit_list.waiting().any(|waiting| waiting == index) {
            let unit = &mut self.units[crate::map::index(index)];
            let stamp = unit.regioned;
            (unit.listed, unit.regioned) = (0, 0);
            self.region_chain_moved(index, stamp);
            assert_eq!(self.units[crate::map::index(index)].listed, 0, "until the tick's end");
        }
        let unit = &self.units[crate::map::index(index)];
        assert!(!unit.arrived && unit.lane == 0 && unit.build_count == 0, "as made");
    }

    /// Unit `index`'s goals as their clones (goal slot 4) for the new unit: the base's
    /// constructor (006283ab) starts the attempts (`+0x18`), the sub-sector route's mark
    /// (`+0x1d`), the stamp (`+0x0c`) and the path's short end (`+0x04`) again. An attack goal's
    /// (0060ad45) is aimed at its target's tile as it stands now and has taken no sidestep; a
    /// patrol's (00615588) goes forward from the point before its own (`patrol::Table::clone_point`);
    /// an explorer's (0060ed7f) has no place, window, mode or tried tile; and a healer's
    /// (00612b14) is made at its patient's place now, with no time gathered. A location
    /// goal's (00614df4) keeps its auto waypoint byte (`+0x32`), so a waypoint waiting in the queue
    /// is one still and is never routed. A build goal's (0060c22b, 0060bad0) names its site's
    /// chain's head, whichever part the old goal named, with no standing point, and has done no
    /// work: the old goal, destroyed as the old unit is killed (0062f192, 005ed43f), counted
    /// itself off (0060bc04), and the clone counts itself, and corrects its first action by its
    /// second again, when it next works (0060d7a5, 0060bf56).
    fn goals_cloned(&mut self, index: u32) {
        let clone = |world: &Self, goal: Goal| {
            let target = match goal.target {
                Target::Unit { id, tile } => {
                    let aimed = world.unit(id).map_or(tile, |unit| world.attack_tile(unit));
                    Target::Unit { id, tile: aimed }
                }
                Target::Patrol { group, point, lost, unset, .. } => {
                    let (point, lost, unset) =
                        world.patrols.clone_point(group, point, (lost, unset));
                    Target::Patrol { group, point, forward: true, lost, unset }
                }
                Target::Explore { .. } => Target::explore((0, 0)),
                Target::Heal { id, .. } => world.unit(id).map_or(goal.target, Target::heal),
                Target::Build { site, repair, class, .. } => {
                    let at = world.index_of(site);
                    let head = at.map(|at| world.units[crate::map::index(world.chain_head(at))].id);
                    let work = crate::behavior::Work::default();
                    Target::Build { site: head.unwrap_or(site), repair, work, class }
                }
                other => other,
            };
            let fresh = Goal { target, attempts: 0, ..goal };
            if goal.auto() { fresh.as_auto() } else { fresh }
        };
        let unit = self.units[crate::map::index(index)];
        let (goal, order) = (clone(self, unit.goal), clone(self, unit.chain.order));
        for at in 0..self.goals_queued(&unit).len() {
            let queued = clone(self, self.goals_queued(&unit)[at]);
            self.goals_queued_mut(index)[at] = queued;
        }
        let attacks = matches!(unit.goal.target, Target::Unit { .. });
        let rally = self.rally_cloned(unit.rally);
        let unit = self.unit_mut(index);
        (unit.goal, unit.chain.order) = (goal, order);
        (unit.goal_stamp, unit.short_path) = (0, None);
        (unit.rally, unit.loaded_commands) = (rally, [0; 3]);
        (0..4).for_each(|queue| self.goal_made(index, queue));
        let unit = self.unit_mut(index);
        if attacks {
            (unit.approach, unit.lead_height, unit.sidesteps) = (None, None, (0, 0));
        }
        if matches!(goal.target, Target::Build { .. }) {
            unit.approach = None;
        }
        assert_eq!(unit.goal.attempts, 0, "its attempts begin again");
        assert_eq!(unit.goal.is_some(), goal.is_some(), "a goal for a goal");
    }

    /// `rallies` as their clones for a building made from another (005e9f92, goal slot 4): an
    /// attack is made anew (0060b017), so its point is its target's tile now, even where a load
    /// had lost it, and so is a garrison (006142e8), at its building's corner.
    pub(crate) fn rally_cloned(&self, rallies: Rallies) -> Rallies {
        let mut cloned = Rallies::default();
        for &rally in rallies.goals() {
            let clone = match rally {
                Rally::Attack { target, tile, .. } => {
                    let tile = self.unit(target).map_or(tile, |on| self.attack_tile(on));
                    Rally::Attack { target, tile, loaded: false }
                }
                // One that names a container killed since keeps its corner, where that one lies.
                Rally::Garrison { container, lost: 0, count, .. } => {
                    Rally::Garrison { container, at: None, lost: 0, count }
                }
                other => other,
            };
            assert!(cloned.push(clone), "as many as before");
        }
        assert_eq!(cloned.goals().len(), rallies.goals().len(), "a goal for a goal");
        cloned
    }

    /// Unit `index`'s animation as `CopyFrom` starts it on the new unit's own graphic
    /// (005efd6d with the old one's number, −1 and 0): from its first frame, a walk too, since
    /// the new unit was playing nothing.
    fn rebuilt_animation(&mut self, index: u32) {
        let which = self.units[crate::map::index(index)].animation;
        assert!(usize::from(which) < crate::animation::ANIMATIONS, "one the class keeps");
        self.unit_mut(index).animation = crate::animation::IDLE;
        self.start_animation(index, which, false);
        assert_eq!(self.units[crate::map::index(index)].animation, which, "the same one");
    }

    /// What the old unit's kill does about the queue of building `index`, rebuilt from `old`
    /// for the same owner: `CopyFrom` gives the new building a copy of the queue (`+0x48`), the
    /// item in production (`+0x25c`) and its timer (`+0x27c`), and the kill (005ed43f) still
    /// clears the old one's. So its owner is refunded for every item waiting there, at the old
    /// class's prices (`ClearProductionQueue` 005e94c1), and a computer player asks again for
    /// every unit in it (`RequeueDeadUnit` 00490866), though the new building makes them all.
    /// Every research in it, the one in production too, may be queued a second time
    /// (`World::research_reopened`).
    /// After the towns and records let the old one go. Returns how many items it refunded.
    pub(crate) fn rebuilt_old_refunds(&mut self, index: u32, old: &Unit) -> usize {
        let new = self.units[crate::map::index(index)];
        if !self.added.ticking || !old.alive || old.queue_length == 0 {
            return 0;
        }
        // What the new building was given as it was gained (`World::distribute_training`) waits
        // behind the copies and was never the old one's.
        assert!(old.queue_length <= new.queue_length, "the copies at the front");
        self.unit_mut(index).queue_length = old.queue_length;
        assert_eq!(new.owner, old.owner, "an owner change refunds its old owner itself");
        self.note_lost_producer(index);
        let refunded = self.refund_waiting(index, old.class);
        self.unit_mut(index).queue_length = new.queue_length;
        for at in 0..usize::from(old.queue_length) {
            if let Item::Research(position) = self.queue(&new)[at] {
                self.research_reopened(new.owner, position);
            }
        }
        assert!(refunded <= usize::from(old.queue_length), "the old one's alone");
        refunded
    }

    /// The last-seen hit points, mana and flight time of `old` as shares of the maxima of
    /// `class` for `owner` (005e9ab5 to 005e9c90).
    pub(crate) fn carry_shares(&mut self, index: u32, old: &Unit, (owner, class): (u8, u16)) {
        use crate::conversion::carried_share;
        let (before, after) = (*self.kind(old.owner, old.class), *self.kind(owner, class));
        let unit = &mut self.units[crate::map::index(index)];
        unit.seen_hit_points =
            carried_share(old.seen_hit_points, before.hit_points, after.hit_points);
        unit.mana = carried_share(old.mana, before.mana_maximum, after.mana_maximum);
        let flight = (before.flight_milliseconds, after.flight_milliseconds);
        unit.flight_milliseconds = carried_share(old.flight_milliseconds, flight.0, flight.1);
        assert!(old.mana != 0 || unit.mana == 0, "no mana from none");
        assert!(old.flight_milliseconds != 0 || unit.flight_milliseconds == 0, "nor time");
    }

    /// The stance a unit of `class` made for `owner` takes from `old` (005e98af to 005e9924), as
    /// [`Unit::stance`] keeps it: `None` for the class's own.
    pub(crate) fn carry_stance(&self, old: &Unit, (owner, class): (u8, u16)) -> Option<u8> {
        let own =
            |class: u16| u8::try_from(self.rules.classes[usize::from(class)].unit_behavior).ok();
        let held = old.stance.or(own(old.class));
        let refused = self.is_human(owner) && held.is_some_and(|s| COMPUTER_STANCES.contains(&s));
        let kept = held.filter(|_| !refused).or(own(class)).unwrap_or(FALLBACK_STANCE);
        let stance = (Some(kept) != own(class)).then_some(kept);
        assert!(stance.is_none() || stance != own(class), "the class's own is none");
        assert!(!refused || stance.is_none() || kept == FALLBACK_STANCE, "its class's again");
        stance
    }

    /// What `new`, made of `old`'s class for another owner in a slot of its own, takes over as
    /// it is (see the module's note). Its counters and shares are `World::copy_from`'s.
    pub(crate) fn copy_old_unit(&mut self, new: u32, old: &Unit) {
        let owner = self.units[crate::map::index(new)].owner;
        let stance = self.carry_stance(old, (owner, old.class));
        let rally = self.rally_cloned(old.rally);
        self.sight(new, false);
        let unit = &mut self.units[crate::map::index(new)];
        unit.copied = true;
        (unit.yaw, unit.yaw_rate, unit.z) = (old.yaw, old.yaw_rate, old.z);
        // With the orientation it keeps apart from the one it shows (`+0x188`, 005e9844).
        (unit.held_tilt, unit.kept_yaw) = (old.held_tilt, old.kept_yaw);
        // Its transformation is copied whole (005e980b).
        unit.file_axes = old.file_axes;
        (unit.attitude, unit.speed, unit.bank) = (old.attitude, old.speed, old.bank);
        (unit.contact, unit.contact_yaw) = (old.contact, old.contact_yaw);
        (unit.contact_point, unit.contact_height) = (old.contact_point, old.contact_height);
        (unit.marks, unit.turret_angles, unit.stance) = (old.marks, old.turret_angles, stance);
        (unit.opacity, unit.crowding) = (old.opacity, old.crowding);
        (unit.conversion_start, unit.exit_angle) = (old.conversion_start, old.exit_angle);
        (unit.gate_open, unit.stood, unit.physics) = (old.gate_open, old.stood, old.physics);
        (unit.frozen, unit.hidden, unit.startled) = (old.frozen, old.hidden, old.startled);
        // `+0x335` (005e9d1f), whether it takes commands.
        unit.deaf = old.deaf;
        (unit.rally, unit.queue_one) = (rally, old.queue_one);
        (unit.airport, unit.garrison) = (old.airport, old.garrison);
        (unit.foundation, unit.unpaid, unit.begun) = (old.foundation, old.unpaid, old.begun);
        assert!(unit.alive && unit.class == old.class, "the same kind of unit");
        assert!(unit.id != old.id, "another unit");
        for (kind, goal) in old.sorties.into_iter().enumerate() {
            self.set_sortie(new, kind, goal);
        }
        // Then what waits behind them, queue by queue (`crate::queue_tails`).
        for queue in 1..=3u8 {
            for at in 0..crate::queue_tails::TAILS_MAX {
                let Some(goal) = self.tail_goals(old.id, queue).nth(at) else { break };
                self.tail_push(new, queue, goal);
            }
        }
        self.sight(new, true);
    }

    /// The occupants of the holder that was unit `old` pass to unit `holder`, the new one made
    /// from it, the last aboard first (`FUN_00638b72`); to its owner too, counted as converted,
    /// when it has another than `old`. One left with no hit points by that (`crate::unit_copy`)
    /// is not taken aboard (`LoadOccupant_005e8715` asks for 1 at least) and stays off the map
    /// for good, in nobody. Returns how many passed.
    pub(crate) fn passengers_handed(&mut self, old: &Unit, holder: u32) -> u32 {
        let new = self.units[crate::map::index(holder)];
        if self.class_of(&new).transport_capacity == 0 || new.id == old.id {
            return 0;
        }
        let (occupants, count) = self.occupants(old.id);
        let mut passed = 0u32;
        for &(_, at) in occupants[..count].iter().rev() {
            let unit = self.units[crate::map::index(at)];
            self.let_out_aside(at, old);
            if new.owner != unit.owner {
                self.count_converted(&unit, new.owner);
                let place = self.give_to(at, new.owner);
                self.given_away(at, &unit, place);
            }
            let aboard = &mut self.units[crate::map::index(at)];
            if aboard.hit_points == 0 {
                (aboard.ferry, aboard.boarded) = (Ferry::None, 0);
                assert!(aboard.held && aboard.copied, "made anew off the map");
                continue;
            }
            passed += 1;
            (aboard.ferry, aboard.boarded) = (Ferry::Carried { transport: new.id }, passed);
            assert!(aboard.held, "still off the map");
            self.rosters.mark(crate::rosters::Mark::Carried, at);
            self.taken_aboard_again(at);
        }
        assert_eq!(self.aboard(old.id).0, 0, "nobody left in the old one");
        passed
    }

    /// Passenger `index` is let out of holder `old`, which was made anew, to stand off the map
    /// (`UnloadOccupant_005eed30`): it enters Idle, which takes the goal at its head off the
    /// queue and activates the next, unless it is a computer player's flier. A computer player's
    /// citizen or fishing boat is let go by its holder (`+0x1d8`) first, so it loses its head
    /// too; a person's keeps all its goals (`World::idle_keeps_goals`).
    ///
    /// When the head it loses so is its clone of the holder's own load, slot 19 (00613992) finds
    /// it in nobody and takes it out of the set of the load the old holder still has. The new
    /// holder's goals are copied after that (005e9eac, then 005e9ec1), so it doesn't wait for a
    /// passenger that was in the set aboard (NeoEE, fleet game 515, tick 24,078). Any other
    /// passenger is in the old holder all through its Idle entry, and stays in the set.
    fn let_out_aside(&mut self, index: u32, old: &Unit) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.held, "aboard until now");
        assert!(matches!(unit.ferry, Ferry::Carried { .. }), "in a holder");
        let unit_class = self.class_of(&unit).unit_class;
        let human = self.is_human(unit.owner);
        let worker = unit_class == crate::units::CITIZEN_CLASS
            || unit_class == crate::units::FISHING_BOAT_CLASS;
        if !human && worker {
            let loads = matches!(old.order_goal().target, Target::Load { .. });
            let clone = matches!(unit.goal.target,
                Target::Board { container, garrison: false, .. } if container == old.id);
            let aside = &mut self.units[crate::map::index(index)];
            aside.ferry = Ferry::None;
            if loads && clone {
                aside.awaited_by.remove(old.id);
            }
        }
        if human || !crate::animation::AIR_CLASSES.contains(&unit_class) {
            self.go_idle(index);
        }
    }

    /// Passenger `index` has boarded the new holder (`LoadOccupant_005e8715`, whose
    /// `TakeUnitOffMap_005ef8a8` runs again): with a goal it enters Idle a second time, now
    /// held, so a citizen left with one goal loses that too, and one with more keeps them.
    fn taken_aboard_again(&mut self, index: u32) {
        assert!(self.units[crate::map::index(index)].held, "off the map all along");
        self.stop(index);
        self.mark_off_map(index);
        if self.units[crate::map::index(index)].goal.is_some() {
            self.go_idle(index);
        }
        self.units[crate::map::index(index)].speed = 0.0;
        assert_eq!(self.units[crate::map::index(index)].waypoints_left(), 0, "no path aboard");
    }

    /// The statistics of `ChangeUnitOwner_00638670` with its third argument (00638860 to
    /// 006388da): one converted by `owner`, `old`'s kind's row lowered for its old owner and
    /// raised for the new, and one unit or building lost by the old owner.
    pub(crate) fn count_converted(&mut self, old: &Unit, owner: u8) {
        use crate::statistics::{BUILDINGS_LOST, CONVERTED, UNITS_LOST};
        assert_ne!(old.owner, owner, "another player's now");
        self.raise_statistic(owner, CONVERTED, 1);
        // The new unit's `AddUnit` has raised the row once already, so the converter counts it
        // twice: `EEPlayer::AddUnit` (005549d1) skips its count only for a unit `FUN_00546478`
        // finds as the new half of a queued swap between units of one owner (state 3); a
        // converted unit is either not queued yet (0) or the new half of a swap between two
        // owners (4).
        if let Some(row) = self.kind_row(old) {
            self.lower_statistic(old.owner, row, 1);
            self.raise_statistic(owner, row, 1);
        }
        if old.class != crate::units::ALWAYS_COMPLEX {
            let building = matches!(self.class_of(old).unit_class, 2 | 19 | 24 | 25 | 29);
            self.raise_statistic(old.owner, if building { BUILDINGS_LOST } else { UNITS_LOST }, 1);
        }
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player's");
    }

    /// Unit `index`, made for a new owner from `old`, starts again for it (0063871c to
    /// 00638841): goal queue 0, the build queue and the production empty, then an action entered,
    /// or a wall's animation played again. Returns the action entered, if any.
    pub(crate) fn starts_for_new_owner(&mut self, index: u32, old: &Unit) -> Option<u16> {
        use crate::behavior::action::IDLE;
        let unit = self.units[crate::map::index(index)];
        assert!(unit.alive, "a standing unit");
        let class = *self.class_of(&unit);
        let wall = self.rules.catalog.in_set(WALL_SET, unit.class);
        let built = crate::units::is_building(&class) && !unit.foundation;
        let gate = class.unit_class == crate::behavior::gates::GATE_CLASS;
        self.clear_goals(index);
        self.clear_builds(index);
        let next = if built && gate {
            old.action
        } else if !built && class.unit_class == AIRPLANE_CLASS {
            crate::behavior::aircraft::flight::CIRCLE
        } else if built && wall && !GUARD_TOWERS.contains(&unit.class) {
            unit.action
        } else {
            IDLE
        };
        if built && wall && !gate {
            self.start_animation(index, old.animation, false);
        }
        if !self.scripted(index) || next == 0 {
            self.idle(index);
            return None;
        }
        if wall {
            self.units[crate::map::index(index)].action = next;
            return None;
        }
        // A holder takes its passenger off the map again (`TakeUnitOffMap_005ef8a8`), which
        // leaves one with no goal in the action it has and runs its script no more: an airplane
        // circles (1008) inside its airport or carrier until it is launched, as NeoEE's do in
        // the battles of carriers and priests.
        self.enter(index, next);
        assert!(self.units[crate::map::index(index)].id == unit.id, "the same unit");
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::behavior::Goal;
    use crate::statistics::{CONVERTED, UNITS_LOST};
    use crate::transport::tests::{loaded, with_transport};
    use crate::world::tests::Fixture;

    /// The stance is kept, the class's own spelled `None`; positions 3 and 4 give way to the
    /// class's own for a person, and to 5 for a class that has none (005e98af to 005e9924).
    #[test]
    fn a_person_does_not_keep_the_computers_stances() {
        let mut fixture = Fixture::new();
        (fixture.classes[1].unit_behavior, fixture.classes[2].unit_behavior) = (1, -1);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let mut old = *world.unit(id).unwrap();
        assert!(world.is_human(1) && world.is_human(0), "a person, and the world");
        for (stance, class, person) in [
            (None, 1, None),
            (Some(2), 1, Some(2)),
            (Some(3), 1, None),
            (Some(4), 1, None),
            (Some(3), 2, Some(FALLBACK_STANCE)),
            (None, 2, Some(1)),
        ] {
            old.stance = stance;
            assert_eq!(world.carry_stance(&old, (1, class)), person, "{stance:?} as {class}");
            assert_eq!(world.carry_stance(&old, (0, class)), person, "{stance:?} as {class}");
        }
    }

    /// A unit given away in place keeps its crowding and stance, and leaves its attacker, its
    /// goal and the last resource behind.
    #[test]
    fn a_unit_given_away_starts_again() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let at = world.index_of(id).unwrap();
        world.push_goal(at, Goal { target: Target::location(3, 3), ..Goal::default() }, false);
        let unit = world.unit_mut(at);
        (unit.crowding, unit.stance, unit.attacker) = (4, Some(2), Some(77));
        unit.last_gathered = Some(78);
        world.added.ticking = true;
        world.set_owner(at, 2);
        world.added.ticking = false;
        let unit = world.units()[crate::map::index(at)];
        assert_eq!((unit.owner, unit.crowding, unit.stance), (2, 4, Some(2)), "carried");
        assert_eq!((unit.attacker, unit.last_gathered), (None, None), "left behind");
        assert!(!unit.goal.is_some(), "no goal");
    }

    /// A converted transport's passengers pass to the new one, the last aboard first, and to its
    /// player: the old owner loses the transport and both, the new one converts three, and
    /// nobody drowns with the old one.
    #[test]
    fn passengers_change_hands_with_their_transport() {
        let mut fixture = with_transport();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let (transport, _) = loaded(&mut world);
        let (before, count) = world.occupants(transport);
        assert_eq!(count, 2, "two aboard");
        let last = |world: &World<'_>, p: u8, id: u8| world.player_state(p).statistics.last(id);
        let lost = last(&world, 1, UNITS_LOST);
        let at = world.index_of(transport).unwrap();
        let new = world.convert(at, 2).unwrap();
        let (after, count) = world.occupants(new);
        assert_eq!(count, 2, "both passed");
        assert_eq!([after[0].1, after[1].1], [before[1].1, before[0].1], "the last first");
        for (_, rider) in &after[..count] {
            let rider = world.units()[crate::map::index(*rider)];
            assert!(rider.alive && rider.held && rider.owner == 2, "aboard, its player's");
        }
        assert_eq!(last(&world, 2, CONVERTED), 3, "the transport and its two");
        assert_eq!(last(&world, 1, UNITS_LOST) - lost, 3);
    }

    /// A passenger at 1 hit point whose transport passes to a player with half the maximum is left
    /// with none, and so is not taken aboard the new one (005e8715): it stays off the map, in
    /// nobody, and doesn't drown with it.
    #[test]
    fn a_passenger_left_with_no_hit_points_is_not_taken_aboard() {
        let mut fixture = with_transport();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let (transport, _) = loaded(&mut world);
        let (before, _) = world.occupants(transport);
        let weak = before[0].1;
        let class = world.units()[crate::map::index(weak)].class;
        world.units[crate::map::index(weak)].hit_points = 1;
        world.stats_mut(2, class).hit_points = world.kind(1, class).hit_points / 2;
        let at = world.index_of(transport).unwrap();
        world.added.ticking = true;
        let new = world.convert(at, 2).unwrap();
        world.add_pending_units();
        world.added.ticking = false;
        world.apply_unit_swaps();
        let left = world.units()[crate::map::index(weak)];
        assert!(left.spent() && left.held && left.owner == 2, "off the map, its new owner's");
        assert_eq!(left.ferry, Ferry::None, "in nobody");
        assert_eq!(world.occupants(new).1, 1, "the other alone is aboard");
        world.remove(world.index_of(new).unwrap());
        for _ in 0..5 {
            world.step();
        }
        assert!(world.units()[crate::map::index(weak)].spent(), "it stands on");
    }

    /// The goals waiting behind an airport's commands go to the new unit, whether it is made in a
    /// slot of its own (a conversion) or in place, and none are left to the old one.
    #[test]
    fn waiting_commands_follow_the_new_unit() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let goal = |x| Goal { target: Target::location(x, 3), ..Goal::default() };
        let first = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let at = world.index_of(first).unwrap();
        for x in 1..4 {
            world.append_sortie(at, 0, goal(x));
        }
        let held = |w: &World<'_>, id| w.tail_goals(id, 1).collect::<std::vec::Vec<_>>();
        let second = world.convert(at, 2).unwrap();
        assert_eq!(world.unit(second).unwrap().sorties[0], goal(1), "the head");
        assert_eq!(held(&world, second), [goal(2), goal(3)], "and behind it, in order");
        assert!(held(&world, first).is_empty(), "the old one's died with it");
        let at = world.index_of(second).unwrap();
        world.added.ticking = true;
        world.set_owner(at, 1);
        world.added.ticking = false;
        let third = world.units()[crate::map::index(at)].id;
        assert_ne!(third, second, "a new unit");
        assert_eq!(held(&world, third), [goal(2), goal(3)], "in place too");
        assert!(held(&world, second).is_empty(), "nothing left behind");
    }

    /// What a building given away had waiting is refunded to its old owner and no longer made
    /// (`ClearProductionQueue` 005e94c1 from the old unit's kill): of two citizens at 10 food,
    /// the one in production is lost.
    #[test]
    fn a_building_given_away_refunds_its_old_owner() {
        use crate::command::{Action, Command};
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 40, 0, 0, 0, 0]);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        for tick in 0..2 {
            let action = Action::Train { building: hall, class: 2 };
            world.submit(Command { tick, player: 1, sequence: tick, action }).unwrap();
            world.step();
        }
        let at = world.index_of(hall).unwrap();
        assert_eq!(world.units()[crate::map::index(at)].queue_length, 2, "two queued");
        let other = world.player(2).unwrap().stockpile;
        world.set_owner(at, 2);
        assert_eq!(world.units()[crate::map::index(at)].queue_length, 0, "nothing waits");
        assert_eq!(world.player(1).unwrap().stockpile[2], 30, "one refunded");
        assert_eq!(world.player(2).unwrap().stockpile, other, "nothing to the new owner");
    }

    /// A unit hidden by a cloak it only received, converted, keeps the hidden byte without the
    /// cloak until the next beat (`CopyFrom` copies `+0x33a`, not `+0x339`). Nobody is kept
    /// from seeing it, and a save taken then reads back.
    #[test]
    fn a_unit_converted_under_a_received_cloak_is_seen_and_saved() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        (first.players, second.players) = (3, 3);
        let mut world = first.world(3);
        world.set_war(1, 2, true);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let at = world.index_of(id).unwrap();
        (world.unit_mut(at).cloaked, world.unit_mut(at).hidden) = (true, true);
        let new = world.convert(at, 2).unwrap();
        world.step();
        let unit = *world.unit(new).unwrap();
        assert!(unit.hidden && !unit.cloaked, "the byte without the cloak");
        assert!(!world.hidden_from(&unit, 1), "seen by the enemy it left");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &world);
    }

    /// A fighter upgraded in play is a new unit (`ReplaceUnitWithClass_0062f192`, whose
    /// `CopyFrom` 005e979b copies neither its lane, its blocked time, its push nor its
    /// contacts): it starts them and its goal's attempts again, its animation from the first
    /// frame, its path request gone with the old unit; it keeps its goal and its way, and is
    /// listed on its tile again at the tick's end.
    #[test]
    fn an_upgraded_unit_starts_its_movement_state_again() {
        // A wall down x = 32, open only at y = 58, so that the full search waits its turn.
        let mut fixture = Fixture::sized(32);
        let water = crate::map::TILE_CLASS_DEEP_WATER;
        fixture.classes[1].passes[usize::from(water)] = false;
        let mut world = fixture.world(5);
        for y in (2..62).filter(|y| *y != 58) {
            assert!(world.map.set_class(32, y, water), "a tile on the map");
        }
        let id = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
        world.spawn(1, 1, 20.7, 30.5, None).unwrap();
        let at = world.index_of(id).unwrap();
        world.request_path(at, (44, 30));
        let unit = world.unit_mut(at);
        unit.goal = Goal { target: Target::location(44, 30), attempts: 3, ..Goal::default() };
        (unit.lane, unit.formation_slot, unit.order_code) = (2, Some(3), 2);
        (unit.blocked_ms, unit.blocked_before_ms, unit.push) = (70.0, 50.0, (0.5, 0.5));
        (unit.animation, unit.frame, unit.arrived) = (crate::animation::WALK, 3, true);
        (unit.waypoints[0], unit.waypoint_count, unit.waypoint_next) = ((22, 30), 1, 0);
        (unit.heartened, unit.morale, unit.goal_stamp) = (4, 5, 12);
        assert!(world.path_queued(id), "a path asked for");
        assert!(world.units()[crate::map::index(at)].listed != 0, "on its tile");
        world.added.ticking = true;
        world.convert_units(1, 1, 2);
        let unit = world.units()[crate::map::index(at)];
        assert_eq!((unit.class, unit.lane, unit.formation_slot, unit.order_code), (2, 0, None, 0));
        assert_eq!((unit.blocked_ms, unit.blocked_before_ms, unit.push), (0.0, 0.0, (0.0, 0.0)));
        assert_eq!((unit.goal.target, unit.goal.attempts), (Target::location(44, 30), 0));
        assert_eq!((unit.waypoint_count, unit.waypoints[0]), (1, (22, 30)), "its way kept");
        assert_eq!((unit.animation, unit.frame), (crate::animation::WALK, 0), "walking anew");
        assert_eq!((unit.arrived, unit.heartened, unit.morale, unit.goal_stamp), (false, 0, 0, 0));
        assert!(!world.path_queued(id) && !world.path_queued(unit.id), "nothing asked for");
        assert_eq!((unit.listed, unit.regioned), (0, 0), "on no list");
        world.place_queued_units();
        let unit = world.units()[crate::map::index(at)];
        assert!(unit.listed != 0 && unit.regioned != 0, "listed at the tick's end");
        world.check_region_cells();
    }

    /// A mech upgraded while its turret bears on a target has it at rest again: `CopyFrom` copies
    /// the turrets' angles only when both units are of one object (`class+0x4b8`, 005e9954), and
    /// the new unit's were sized to its graphic as zeros (005ea12d). One given to another player
    /// is of the same object and keeps its aim. Hunt game 30005 parted after tick 54,383.
    #[test]
    fn an_upgraded_units_turrets_start_at_rest() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(5);
        let given = world.spawn(1, 1, 28.5, 30.5, None).unwrap();
        let kept = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let [given, kept] = [given, kept].map(|id| world.index_of(id).unwrap());
        for at in [given, kept] {
            world.unit_mut(at).turret_angles[0] = 2.25;
        }
        world.set_owner(given, 2);
        let unit = world.units()[crate::map::index(given)];
        assert_eq!((unit.owner, unit.class, unit.turret_angles[0]), (2, 1, 2.25), "given away");
        world.convert_units(1, 1, 2);
        let unit = world.units()[crate::map::index(kept)];
        assert_eq!((unit.class, unit.turret_angles), (2, [0.0; crate::turrets::TURRETS_MAX]));
    }

    /// A unit upgraded on its patrol has a clone of its goal (`EEUGPatrol::Clone` 00615588),
    /// whose current point is the one before (`PreviousPoint` 00552879), so that it goes to its
    /// point once more (NeoEE, work game 97006, tick 6552); one that goes back along the chain
    /// goes forward again; one whose point is deleted has the one before the nearest left. An
    /// explorer's clone has no place, window or mode (`EEUGExplore::Clone` 0060ed7f).
    #[test]
    fn an_upgraded_unit_patrols_and_explores_from_a_clone() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let slot = world.new_patrol_group(1).unwrap();
        for tile in [(2, 2), (6, 2), (6, 6)] {
            assert!(world.patrols.add(slot, tile), "a point");
        }
        let patrol = |point, forward, lost| Target::Patrol {
            group: slot,
            point,
            forward,
            lost,
            unset: false,
        };
        // An open chain's first point has none before it.
        let none = Target::Patrol { group: slot, point: 0, forward: true, lost: None, unset: true };
        let gone = Some(crate::patrol::LostPoint { tile: (6, 7), height: 0 });
        let explored = Target::Explore { x: 9, y: 3, window: 5, modes: 1, tried: 0 };
        let cases = [
            (patrol(2, true, None), patrol(1, true, None)),
            (patrol(1, false, None), patrol(0, true, None)),
            (patrol(0, true, gone), patrol(1, true, None)),
            (patrol(0, true, None), none),
            (none, patrol(0, true, None)),
            (explored, Target::explore((0, 0))),
        ];
        for (target, cloned) in cases {
            let id = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
            let at = world.index_of(id).unwrap();
            world.unit_mut(at).goal = Goal { target, player: true, attempts: 2 };
            world.goals_cloned(at);
            let goal = world.units()[crate::map::index(at)].goal;
            assert_eq!(goal, Goal { target: cloned, player: true, attempts: 0 });
        }
        world.patrols[usize::from(slot)].closed = true;
        let looped = world.patrols.clone_point(slot, 0, (None, false));
        assert_eq!(looped, (2, None, false), "a loop's last point is before its first");
    }

    /// A builder upgraded at work: its goal's clone (0060c22b) is made as a new goal
    /// (0060bad0), so the site counts it no more until its next action, which counts it again
    /// and is a first action again.
    #[test]
    fn an_upgraded_builders_goal_begins_its_work_again() {
        let mut fixture = Fixture::new();
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(2);
        let site = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let id = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        let at = world.index_of(id).unwrap();
        world.unit_mut(at).goal =
            Goal { target: Target::build(site, true, 4), player: true, attempts: 1 };
        world.unit_mut(at).approach = Some((5.5, 5.5));
        let before = world.count_builder(at);
        assert_eq!(world.smooth_share(at, before, 7), 7, "a first action");
        assert_eq!(world.builders_counted(site), 1, "at work");
        world.goals_cloned(at);
        let unit = world.units()[crate::map::index(at)];
        let fresh = Goal { target: Target::build(site, true, 4), player: true, attempts: 0 };
        assert_eq!((unit.goal, unit.approach), (fresh, None), "a new goal");
        assert_eq!(world.builders_counted(site), 0, "counted off");
        for (share, gained) in [(5, 5), (4, 3), (4, 4)] {
            let before = world.count_builder(at);
            assert_eq!(world.smooth_share(at, before, share), gained, "corrected by its second");
            assert_eq!(world.builders_counted(site), 1, "counted again, once");
        }
    }

    /// A ship upgraded while another walk's auto waypoints wait in its queue keeps them as auto
    /// waypoints: a location goal's clone (`EEUGLocation::Clone` 00614df4) is made with the old
    /// one's `+0x32`, though its attempts and route mark (`+0x18`, `+0x1d`) start again. LAN game
    /// 491 parted after tick 36,304: the port routed such a waypoint once more.
    #[test]
    fn an_upgraded_units_waiting_waypoints_are_waypoints_still() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let id = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let at = world.index_of(id).unwrap();
        let to = |x, attempts| Goal { target: Target::location(x, 4), player: true, attempts };
        world.unit_mut(at).goal = to(5, 2);
        let mut routed = to(7, 1);
        routed.mark_routed();
        for goal in [to(6, 0).as_auto(), routed] {
            world.goal_push_back(at, goal, None);
        }
        world.goals_cloned(at);
        let unit = world.units()[crate::map::index(at)];
        assert_eq!(unit.goal, to(5, 0), "the head's attempts start again");
        assert_eq!(world.goals_queued(&unit), [to(6, 0).as_auto(), to(7, 0)]);
    }

    /// A building upgraded in play keeps its queue while the old one's kill refunds what waits
    /// in it (`CopyFrom` 005e979b copies `+0x48` and `+0x25c`; `ClearProductionQueue` 005e94c1
    /// from `EEComplexUnit::Kill` 005ed43f): of three citizens at 10 food the two waiting are
    /// paid back and all three are still made.
    #[test]
    fn an_upgraded_building_keeps_the_queue_it_is_refunded_for() {
        use crate::command::{Action, Command};
        let mut fixture = Fixture::new();
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[4];
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 40, 0, 0, 0, 0]);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        for tick in 0..3 {
            let action = Action::Train { building: hall, class: 2 };
            world.submit(Command { tick, player: 1, sequence: tick, action }).unwrap();
            world.step();
        }
        let at = world.index_of(hall).unwrap();
        assert_eq!(world.units()[crate::map::index(at)].queue_length, 3, "three queued");
        assert_eq!(world.player(1).unwrap().stockpile[2], 10, "and paid for");
        world.added.ticking = true;
        world.upgrade_garrison(at, 5);
        world.added.ticking = false;
        let unit = world.units()[crate::map::index(at)];
        assert_eq!((unit.class, unit.queue_length), (5, 3), "still making three");
        assert_eq!(world.player(1).unwrap().stockpile[2], 30, "two refunded");
    }

    /// The old building's kill opens what it was researching (`ClearProductionQueue` 005e94c1
    /// sets the node's `+0x1d`), which the new one works on still: the player may pay for it a
    /// second time, once, since queueing it shuts the node again (005e8908). When the first is
    /// done the second is no longer available (005bef72) and is dropped: refunded with a citizen
    /// waiting behind it, lost when it was the last (005ef9ff).
    #[test]
    fn an_upgraded_building_may_queue_its_research_again() {
        for behind in [false, true] {
            let mut fixture = Fixture::new();
            fixture.classes.resize(6, crate::classes::Class::default());
            fixture.classes[5] = fixture.classes[4];
            fixture.techs[1].costs = [0, 0, 0, 20, 0, 0, 0];
            let mut world = fixture.world(5);
            world.set_stockpile(1, [500; crate::world::STOCKPILE_SLOTS]);
            let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let position = world.rules.techs.iter().position(|t| t.id == 9100).unwrap();
            let position = u16::try_from(position).unwrap();
            let start = world.player(1).unwrap().stockpile;
            world.order_research(1, hall, 9100);
            let paid = world.player(1).unwrap().stockpile;
            assert_ne!(paid, start, "it costs something");
            world.step();
            let at = world.index_of(hall).unwrap();
            let length = |world: &World<'_>| world.units()[crate::map::index(at)].queue_length;
            world.order_research(1, hall, 9100);
            assert_eq!(length(&world), 1, "its node is shut");
            world.added.ticking = true;
            world.upgrade_garrison(at, 5);
            world.added.ticking = false;
            let hall = world.units()[crate::map::index(at)].id;
            assert_eq!(world.player(1).unwrap().stockpile, paid, "nothing waited");
            world.order_research(1, hall, 9100);
            world.order_research(1, hall, 9100);
            assert_eq!(length(&world), 2, "queued a second time, and shut again");
            let twice = world.player(1).unwrap().stockpile;
            assert_ne!(twice, paid, "and paid for");
            if behind {
                world.order_train(1, hall, 2);
            }
            let before = world.player(1).unwrap().stockpile;
            for _ in 0..2000 {
                if world.researched(1, position) {
                    break;
                }
                world.step();
            }
            assert!(world.researched(1, position), "the first is done");
            assert_eq!(length(&world), u16::from(behind), "the second dropped at once");
            let after = world.player(1).unwrap().stockpile;
            let refund = (0..after.len()).all(|i| after[i] - before[i] == paid[i] - twice[i]);
            assert_eq!(refund, behind, "refunded only with one behind it");
            assert_eq!(after == before, !behind, "else lost");
            world.order_research(1, hall, 9100);
            assert_eq!(length(&world), u16::from(behind), "done, and its node shut");
        }
    }
}

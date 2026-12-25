//! A move's groups as objects that last after the order (`EEActiveGroup`, `notes/movement.md`
//! 4.1.4): their members and the rates they share.
//!
//! `EEMPathTo::Execute` (004b9d7b) builds one group a movement kind
//! (`BuildFromSelection_005dd18b`) and keeps each with members in its player's waiting list
//! (`+0x844`, `PointerVectorPushBack_004c210e`), as every order that makes one does; the tick's
//! end moves them to the player's list (`+0x834`, `EEPlayer::AddPendingUnits` 00554584, its only
//! addition), whose groups the upkeep walks. So a group passes over the upkeep of the tick it is
//! made in: a route its request finds in that tick is handed on in the next
//! ([`Group::waiting`]). A unit belongs to one group at a time (`u+0x1c8`, a
//! counted reference, `SetCountedReference_005e15a6`): joining one takes it out of the last
//! (that group's slot 10, `EEActiveGroup::RemoveUnit` 005df0fc).
//!
//! **The rates** (`EEActiveGroup::ComputeGroupSpeed` 005dce49, slot 19): the members' stats
//! (`u+0x34`) top speed `+0xac`, acceleration `+0xa8`, turn rate `+0xb4` and turn acceleration
//! `+0xb0`, each summed in the members' order and stored at each step, divided by the count,
//! and held to the slowest's times `dbworld` row 49 when that is lower (the turn
//! acceleration's test against its quotient unstored). The group runs it on every member
//! joining or leaving, so the rates follow the members. The five rate getters
//! (`GetMaxSpeed_0046123f`, `GetAcceleration_0054a4ca`, `GetMaxAngularVelocity_0054a4e7`,
//! `GetAngularAcceleration_0054a504` and the inverses) answer the group's rates for a unit in
//! a group whose goal is a move keeping formation (`+0xb6`, `SetGoal_005dd436`: a location
//! goal with `+0x33`), else the unit's own; a reciprocal is `1/x` stored (0 for no rate), the
//! same as the stats' own.
//!
//! **Leaving**: a member leaves when it joins another group, when the move drops it (it
//! cannot move, `FUN_005dee09`; a held airplane, launched; a shifted move's member given a
//! fresh goal, or an Airport, after the goals), when it enters Idle with at most one goal in
//! queue 0 and no build site queued (`EEPlayer::OnUnitCreated` 0055c567, from Idle's entry
//! 0061ad41 before the queue advances), and in its owner's upkeep when it died or left the
//! world (`EEActiveGroup::RemoveInvalidUnits` 005df36c, from `EEPlayer::UpdateUpkeep`
//! 0055c802). A group with no member ends (`EEActiveGroup::Finish` 005dd2aa).
//!
//! **Ending** (`EEPlayer::FinishActiveGroups` 00559515, the player's slot 13, last in its
//! `DeleteQueuedUnits` 0055f947 at the tick's end): each group of the player's list `+0x838`
//! with no member (`EEActiveGroup` slot 6) not yet on the finished list `+0x854` is finished
//! (`Finish` 005dd2aa: its goal `+0x68` deleted, pushed on that list with a reference, `+0xb4`
//! set); then each finished group is cleared (slot 9, `EEActiveGroup::Clear` 005de3fe: every
//! member's `u+0x1c8` let go), let go twice (the finished list's and the player's list's
//! references, `UReferenceCounter::Dereference`) and erased from `+0x838`, and the finished
//! list is emptied. The last reference gone, `EEGroup::~EEGroup` (005f622b) cancels each
//! request still in its map (`EEPathManager::CancelAutoPathRequest` 004a351e, the waiting
//! search dropped) and frees it. The upkeep's `RemoveInvalidUnits` finishes an empty group
//! only with no request waiting (`+0x10`), so an emptied group's requests run on until the
//! tick's end and no later. The port's slot is free as its last member leaves
//! ([`World::group_leave`], the formation object let go with it), its requests kept without a
//! group until [`World::finish_groups`] at the tick's end. No order was found that gives a group
//! the action 7001 (Disband), which `DispatchGoal` (005dd463) would finish with its members
//! still in it, so the port has no such step. The trigger order `OrderObjectToObject_005b1f5b`
//! makes a group for each target as any order does (`triggers::toward`).
//! `EEMSmartFarmers::Execute` (004be8b4) finishes its own as it ends (004bec4d), and its members
//! stay in it until the tick's end lets them go ([`World::group_finish`]).
//!
//! **The other orders** on a selection build groups too ([`World::order_group`]): attack, gather,
//! repair, build, build wall, drop off, explore, heal, patrol and attack ground. Such a group
//! keeps no formation, so its members walk at their own rates; what it changes is where they
//! stand, since members claim their points in it (`crate::group_claims`, a lone member its own
//! too), which of them count as one company to the path costs (`crate::move_costs`), and how
//! far an explorer's search goes (`crate::behavior::explore`). Smart farmers' group is finished
//! as the order ends, but its members ask for their paths in it. The group's own route
//! (`RequestClusterPaths` 005db4b8, slot 17 at the end of `IssueMoveGoals_005db641`) is
//! [`crate::cluster_paths`]'s; the upkeep hands its found paths on after the members leave.

use crate::formation_objects::NO_OBJECT;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The most groups the world holds at once **[port]**: the original's lists have no bound.
/// A move finding none free leaves its members with their own rates, so there are far more than
/// the groups every player's armies move in.
pub const GROUPS_MAX: usize = 1024;
/// The most members of a group: a selection's.
pub const MEMBERS_MAX: usize = crate::group_move::MEMBERS_MAX;
/// No group (`u+0x1c8` null): [`Unit::group`] holds a slot plus one.
pub const NO_GROUP: u16 = 0;
/// An object that never joins a group (`MoveUnitIntoGroup_005db455` refuses class 0x182).
pub(crate) const NEVER_GROUPED: u16 = 0x182;
/// A location goal's type (`EEUGLocation`, goal `+5`), the one `SetGoal_005dd436` tests.
pub(crate) const LOCATION_GOAL: u8 = 1;

const _: () = assert!(GROUPS_MAX < u16::MAX as usize, "a slot plus one fits");
const _: () = assert!(MEMBERS_MAX < u16::MAX as usize, "a count fits two bytes");

/// The rates a group's members share (`+0x70`, `+0x7c`, `+0x88`, `+0x94`), or a unit's own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rates {
    pub max_velocity: f32,
    pub acceleration: f32,
    pub max_angular_velocity: f32,
    pub angular_acceleration: f32,
}

/// One active group: its player, whether its goal keeps formation (`+0xb6`), how many
/// members it has, the rank the next to join takes, their shared rates, whether it waits for the
/// end of the tick it was made in to join its player's list, whether a member replaced in the tick
/// still counts in its rates ([`World::groups_let_replaced_go`]), and whether it is finished with its
/// members in it (`+0xb4`), which that end lets go. The members are
/// the units naming it ([`Unit::group`]), in the order of their ranks ([`Unit::group_rank`]):
/// the order they joined (`EEGroup+0x24`), kept on the units so the table stays small.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Group {
    pub(crate) player: u8,
    pub(crate) keep: bool,
    pub(crate) count: u16,
    pub(crate) next_rank: u16,
    pub(crate) rates: Rates,
    pub(crate) waiting: bool,
    pub(crate) replaced: bool,
    pub(crate) finished: bool,
}

impl Group {
    pub const EMPTY: Group = Group {
        player: 0,
        keep: false,
        count: 0,
        next_rank: 0,
        rates: Rates::ZERO,
        waiting: false,
        replaced: false,
        finished: false,
    };
}

impl Rates {
    pub const ZERO: Rates = Rates {
        max_velocity: 0.0,
        acceleration: 0.0,
        max_angular_velocity: 0.0,
        angular_acceleration: 0.0,
    };

    /// What the turn and pitch controllers take (`GetAngularAcceleration_0054a504`,
    /// `GetMaxAngularVelocity_0054a4e7`): the angular acceleration and the top angular speed.
    pub(crate) fn turning(&self) -> (f32, f32) {
        assert!(self.valid(), "rates from 0 up");
        (self.angular_acceleration, self.max_angular_velocity)
    }

    /// Whether every rate is a number at or above 0 (a loaded game's test).
    pub(crate) fn valid(&self) -> bool {
        let all = [
            self.max_velocity,
            self.acceleration,
            self.max_angular_velocity,
            self.angular_acceleration,
        ];
        all.iter().all(|r| r.is_finite() && *r >= 0.0)
    }
}

/// The world's groups: a slot with no member is free.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Groups {
    pub(crate) slots: [Group; GROUPS_MAX],
}

impl Groups {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub const EMPTY: Groups = Groups { slots: [Group::EMPTY; GROUPS_MAX] };

    /// The slots in use.
    pub(crate) fn live(&self) -> usize {
        let live = self.slots.iter().filter(|g| g.count > 0).count();
        assert!(live <= self.slots.len(), "no more slots in use than slots");
        assert!(live == 0 || self.slots.iter().any(|g| g.count > 0), "one in use for each counted");
        live
    }
}

/// The ComputeGroupSpeed sums and extremes of one rate.
#[derive(Clone, Copy)]
struct Tally {
    sum: f32,
    highest: f32,
    lowest: f32,
}

impl Tally {
    /// The constructor's start (005dce6b): sum and highest 0, lowest `FLT_MAX` (`0083146c`).
    const START: Tally = Tally { sum: 0.0, highest: 0.0, lowest: f32::MAX };

    /// One member's stat: the sum stored, the highest and lowest by strict tests.
    fn add(&mut self, stat: f32) {
        self.sum += stat;
        if self.highest < stat {
            self.highest = stat;
        }
        if stat < self.lowest {
            self.lowest = stat;
        }
    }
}

impl World<'_> {
    /// Unit `unit`'s rates as the getters answer them: its group's when the group keeps
    /// formation, else its own stats, the top speed held to its pace ([`crate::motion::paced`],
    /// the port's group speed for `Action::MoveAt`).
    pub(crate) fn rates_of(&self, unit: &Unit) -> Rates {
        if unit.group != NO_GROUP {
            let group = &self.moves.groups.slots[usize::from(unit.group - 1)];
            if group.keep {
                return group.rates;
            }
        }
        let class = self.class_of(unit);
        Rates {
            max_velocity: crate::motion::paced(class.maximum_velocity, unit.pace),
            acceleration: class.acceleration,
            max_angular_velocity: class.maximum_angular_velocity,
            angular_acceleration: class.angular_acceleration,
        }
    }

    /// The fastest `unit` may be turning after a tick of its turn controller: its top rate, its
    /// group's while the group keeps formation (which may pass its class's), or the rate it
    /// holds when that is more, left from such a group and braked down a tick at a time.
    pub(crate) fn most_turn_rate(&self, unit: &Unit) -> f32 {
        let most = self.rates_of(unit).max_angular_velocity.max(unit.yaw_rate.abs());
        assert!(most.is_finite(), "a rate");
        assert!(most >= unit.yaw_rate, "no less than it holds");
        most
    }

    /// The top speed the getter answers (`GetMaxSpeed_0046123f`).
    pub(crate) fn top_speed_of(&self, unit: &Unit) -> f32 {
        self.rates_of(unit).max_velocity
    }

    /// `unit`'s speed as a share of its top speed: the speed times the inverse its group or its
    /// stats keep (`EEComplexUnit::GetInverseMaxVelocity` 00626391, `EEActiveGroup`'s 005dd3d3),
    /// for the view's ripples (00624d47). None for a class that does not move.
    pub fn share_of_top_speed(&self, unit: &Unit) -> f32 {
        let top = self.top_speed_of(unit);
        assert!(unit.speed.is_finite(), "a speed");
        let share = if top > 0.0 { unit.speed * (1.0 / top) } else { 0.0 };
        assert!(share.is_finite(), "a share");
        share
    }

    /// A new group of `player`'s units `members` (indices, in the selection's order), each
    /// taken out of the group it was in (`BuildFromSelection_005dd18b`), with its rates; none
    /// when no unit joins. The game stops when every slot is taken. Its goal keeps no formation yet.
    pub(crate) fn group_build(&mut self, player: u8, members: &[u32]) -> Option<u16> {
        let mut joining = [0u32; MEMBERS_MAX];
        let mut count = 0;
        for &index in members {
            let unit = self.units()[crate::map::index(index)];
            if unit.hit_points < 1 || unit.class == NEVER_GROUPED {
                continue;
            }
            self.group_leave(index);
            crate::room::push("members of a group", &mut joining, &mut count, index);
        }
        if count == 0 {
            return None;
        }
        // Every member has left its last group, whose slot this one may take.
        let slots = &self.moves.groups.slots;
        let taken = slots.iter().position(|g| g.count == 0).unwrap_or(GROUPS_MAX);
        let free = crate::room::place("active groups", taken, GROUPS_MAX);
        let slot = u16::try_from(free + 1).expect("a bounded table");
        self.unit_swaps.group_made(slot);
        for (rank, &index) in joining[..count].iter().enumerate() {
            let unit = self.unit_mut(index);
            unit.group = slot;
            unit.group_rank = u16::try_from(rank).expect("a bounded group");
            self.rosters.mark(crate::rosters::Mark::Grouped, index);
        }
        let count = u16::try_from(count).expect("a bounded group");
        self.moves.groups.slots[free] =
            Group { player, count, next_rank: count, waiting: true, ..Group::EMPTY };
        self.group_rates(slot);
        assert!(usize::from(count) <= members.len(), "only the given units");
        assert_eq!(self.group_members(slot).1, usize::from(count), "every member joined");
        Some(slot)
    }

    /// An order's `members` back in its group after their turns: those that left it meanwhile
    /// (a site put first in a build queue enters Idle before it is queued,
    /// [`World::group_leave_idle`]), or every one with `all` (a repair puts each back), join at
    /// the end in their order (`MoveUnitIntoGroup_005db455` with 1), without a claim.
    #[allow(clippy::large_stack_arrays, reason = "a selection's at most, no allocation")]
    pub(crate) fn group_restore(&mut self, player: u8, members: &[u32], all: bool) {
        assert!(members.len() <= MEMBERS_MAX, "a bounded group");
        let grouped = |world: &Self, index: u32| {
            !all && world.units()[crate::map::index(index)].group != NO_GROUP
        };
        if members.iter().all(|index| grouped(self, *index)) {
            return;
        }
        let mut joining = [0u32; MEMBERS_MAX];
        let mut claims = [None; MEMBERS_MAX];
        let mut count = 0;
        for stays in [true, false] {
            for &index in members.iter().filter(|index| grouped(self, **index) == stays) {
                joining[count] = index;
                claims[count] = self.units()[crate::map::index(index)].claim.filter(|_| stays);
                count += 1;
            }
        }
        self.order_group(player, &joining[..count]);
        for (&index, claim) in joining[..count].iter().zip(claims) {
            let unit = self.unit_mut(index);
            unit.claim = claim.filter(|_| unit.group != NO_GROUP);
        }
        assert_eq!(count, members.len(), "every member once");
    }

    /// Group `slot`'s members' indices in the order they joined, and how many.
    pub(crate) fn group_members(&self, slot: u16) -> ([u32; MEMBERS_MAX], usize) {
        let mut ranked = [(0u16, 0u32); MEMBERS_MAX];
        let mut count = 0;
        for (index, unit) in self.units().iter().enumerate() {
            if unit.group == slot {
                let member = (unit.group_rank, u32::try_from(index).expect("a bounded table"));
                crate::room::push("members of a group", &mut ranked, &mut count, member);
            }
        }
        // By rank, an insertion sort: ranks are distinct within a group.
        for at in 1..count {
            let entry = ranked[at];
            let mut to = at;
            while to > 0 && ranked[to - 1].0 > entry.0 {
                ranked[to] = ranked[to - 1];
                to -= 1;
            }
            ranked[to] = entry;
        }
        let mut members = [0u32; MEMBERS_MAX];
        for (member, entry) in members.iter_mut().zip(&ranked[..count]) {
            *member = entry.1;
        }
        assert!(count <= MEMBERS_MAX, "a bounded group");
        assert!(ranked[..count].windows(2).all(|w| w[0].0 < w[1].0), "distinct ranks");
        (members, count)
    }

    /// `EEActiveGroup::SetGoal_005dd436` on group `slot`, for a goal of type `goal_type`
    /// (`+5`) whose formation byte (`+0x33`) is `formation`: the group keeps formation
    /// (`+0xb6`) exactly when the goal is a location ([`LOCATION_GOAL`]) with the byte set.
    /// Returns the flag.
    ///
    /// The goal itself (`+0x68`) and the shift flag (`+0xb5`) are read only while the order
    /// runs (by `DispatchGoal` 005dd463, `IssueMoveGoals_005db641` and its
    /// `RequestClusterPaths_005db4b8`) and deleted by `Finish` (005dd2aa); no code outside the
    /// group reads them through a unit's group (`u+0x1c8`, every load of it in the binary
    /// checked), so the port passes them to the order's functions and keeps only `+0xb6`,
    /// which the rate getters (005dd355..005dd415) read as long as the group lasts. Every
    /// location goal's constructor (00614c86, 00614ce6, 00614d47) clears `+0x33`, and only
    /// `EEMPathTo::Execute` (004b9d7b) sets it, from its message: so only a player's move keeps
    /// formation, and `DispatchGoal`'s unload (12001) sets the flag itself
    /// ([`World::group_keep`]).
    pub(crate) fn group_set_goal(&mut self, slot: u16, goal_type: u8, formation: bool) -> bool {
        let keep = goal_type == LOCATION_GOAL && formation;
        self.group_keep(slot, keep);
        assert!(!keep || formation, "only a formation byte keeps formation");
        assert!(!keep || goal_type == LOCATION_GOAL, "only a location keeps formation");
        keep
    }

    /// Whether group `slot`'s goal keeps formation (`SetGoal_005dd436`'s `+0xb6`).
    pub(crate) fn group_keep(&mut self, slot: u16, keep: bool) {
        let group = &mut self.moves.groups.slots[usize::from(slot - 1)];
        assert!(group.count > 0, "a live group");
        group.keep = keep;
        assert_eq!(group.keep, keep);
    }

    /// Takes unit `index` out of its group (`EEActiveGroup::RemoveUnit` 005df0fc): its
    /// reference cleared, and the rates computed again over the rest. An emptied group ends.
    pub(crate) fn group_leave(&mut self, index: u32) {
        let unit = &self.units()[crate::map::index(index)];
        let (slot, id) = (unit.group, unit.id);
        if slot != NO_GROUP {
            // Its place in the group's path request too, the last one's leaving cancelling it.
            self.leave_cluster_request(slot, id);
            self.group_leave_replaced(index);
            // The rates over the rest at once, a member replaced this tick still among them.
            let group = self.moves.groups.slots[usize::from(slot - 1)];
            if group.count > 0 {
                self.group_rates(slot);
                self.moves.groups.slots[usize::from(slot - 1)].replaced = group.replaced;
            }
        }
        assert_eq!(self.units()[crate::map::index(index)].group, NO_GROUP, "out of it");
    }

    /// [`World::group_leave`] for a unit replaced in the tick, as its old one is killed: that one
    /// is still named by the group's path request until its owner's next upkeep
    /// ([`World::replaced_leave_cluster_requests`]), and the group keeps its rates until then
    /// ([`World::groups_let_replaced_go`]).
    pub(crate) fn group_leave_replaced(&mut self, index: u32) {
        let slot = self.units()[crate::map::index(index)].group;
        if slot == NO_GROUP {
            return;
        }
        // Its claim goes with it (`FUN_005df46c`, the map's entries for its id erased).
        let unit = self.unit_mut(index);
        (unit.group, unit.claim) = (NO_GROUP, None);
        self.rosters.unmark(crate::rosters::Mark::Grouped, index);
        let group = &mut self.moves.groups.slots[usize::from(slot - 1)];
        assert!(group.count > 0, "a member's group has members");
        group.count -= 1;
        if group.count == 0 {
            *group = Group::EMPTY;
            // Its formation object goes with it (the counted reference released).
            self.moves.formations.groups[usize::from(slot - 1)] = NO_OBJECT;
            self.orphan_cluster_requests(slot);
        } else {
            group.replaced = true;
        }
        assert_eq!(self.units()[crate::map::index(index)].group, NO_GROUP, "out of it");
    }

    /// The groups of `player`, or of everyone, whose rates still count a member replaced since
    /// they were last worked out have them over the members left. The original's old unit, killed
    /// as its new one is made, stays in its group until its owner's upkeep
    /// (`RemoveInvalidUnits` 005df36c), whose `RemoveUnit` 005df0fc works the rates out again
    /// (slot 19, `ComputeGroupSpeed` 005dce49): so for the rest of a tick in which a tech
    /// replaces its slowest member, a group goes on at that member's speed. No unit moves
    /// between a tick's end and the next upkeep, so the port lets them go at the end too and no
    /// save holds the mark.
    fn groups_let_replaced_go(&mut self, player: Option<u8>) {
        for at in 0..GROUPS_MAX {
            let group = self.moves.groups.slots[at];
            let asked = player.is_none_or(|player| player == group.player && !group.waiting);
            if group.replaced && asked {
                assert!(group.count > 0, "an emptied group is free");
                self.group_rates(u16::try_from(at + 1).expect("a table"));
                assert!(!self.moves.groups.slots[at].replaced, "its rates are the rest's");
            }
        }
    }

    /// `EEActiveGroup::ComputeGroupSpeed` (005dce49) on group `slot`, as the module's notes
    /// say, a member replaced in the tick and not let go yet counted with the class it had,
    /// at its own rank: the sums are stored as floats, so their order can be read in them.
    pub(crate) fn group_rates(&mut self, slot: u16) {
        let group = self.moves.groups.slots[usize::from(slot - 1)];
        assert!(group.count > 0, "rates of members");
        let (members, count) = self.group_members(slot);
        assert_eq!(count, usize::from(group.count), "the units name their group");
        let (mut top, mut accel) = (Tally::START, Tally::START);
        let (mut turn, mut turn_accel) = (Tally::START, Tally::START);
        let living = members[..count].iter().map(|at| self.units()[crate::map::index(*at)]);
        let living = living.map(|unit| (unit.group_rank, unit.owner, unit.class));
        let gone = self.unit_swaps.remaining().filter(|old| group.replaced && old.group == slot);
        let gone = gone.map(|old| (old.rank, old.owner, old.class));
        let mut ranked = [(0u16, 0u8, 0u16); MEMBERS_MAX];
        let mut counted = 0u16;
        for (at, member) in ranked.iter_mut().zip(living.chain(gone)) {
            *at = member;
            counted += 1;
        }
        let ranked = &mut ranked[..usize::from(counted)];
        if usize::from(counted) > count {
            ranked.sort_unstable_by_key(|member| member.0);
        }
        assert!(ranked.windows(2).all(|pair| pair[0].0 < pair[1].0), "distinct ranks");
        for &(_, owner, class) in ranked.iter() {
            let class = self.kind(owner, class);
            top.add(class.maximum_velocity);
            accel.add(class.acceleration);
            turn.add(class.maximum_angular_velocity);
            turn_accel.add(class.angular_acceleration);
        }
        let count = f32::from(counted);
        let factor = crate::formation::GROUP_SPEED_FACTOR;
        // `if (lowest · factor < average) average = lowest · factor`, the product on the stack.
        let held = |tally: Tally, average: X87| {
            let product = X87::load(tally.lowest) * factor;
            if product < average.store() { product.store() } else { average.store() }
        };
        let max_velocity = held(top, X87::load(top.sum) / count);
        let acceleration = held(accel, X87::load(accel.sum) / count);
        let max_angular_velocity = held(turn, X87::load(turn.sum) / count);
        // The turn acceleration is tested against its quotient on the stack (005dd0a6).
        let quotient = X87::load(turn_accel.sum) / count;
        let product = X87::load(turn_accel.lowest) * factor;
        let angular_acceleration =
            if product.double() < quotient.double() { product.store() } else { quotient.store() };
        let rates =
            Rates { max_velocity, acceleration, max_angular_velocity, angular_acceleration };
        let group = &mut self.moves.groups.slots[usize::from(slot - 1)];
        (group.rates, group.replaced) = (rates, false);
        assert!(top.highest >= top.lowest, "a member's speed bounds it");
        // Not "at most the fastest": the stored sum can round up past `count` times the highest,
        // so the average can pass it by an ulp (a 36-unit army in Specialized Buildings). The
        // speed is at most the held product, which is exact, and rounding keeps the order.
        assert!(rates.max_velocity <= top.lowest * factor, "held to the slowest's pace");
    }

    #[cfg(test)]
    /// Every player's groups in its upkeep (`EEActiveGroup::RemoveInvalidUnits` 005df36c):
    /// members dead or gone leave, each recomputing its group's rates. The original walks each
    /// group's members in order; the rates after the last leave are the same either way.
    pub(crate) fn update_groups(&mut self) {
        for player in 0..u8::try_from(crate::world::PLAYER_COUNT_MAX).expect("a few slots") {
            self.update_groups_of(player);
        }
        assert!(self.moves.groups.live() <= GROUPS_MAX, "a bounded table");
        assert!(self.moves.groups.slots.iter().all(|g| g.count > 0 || *g == Group::EMPTY));
    }

    /// Player `player`'s groups in its upkeep: members of its groups dead or gone leave, then
    /// each of its groups hands its found paths on (`MoveAlongFoundPaths_005f7699`). A group made
    /// in this tick waits for the next.
    pub(crate) fn update_groups_of(&mut self, player: u8) {
        let mut at = 0;
        while let Some(index) = self.marked_from(crate::rosters::Mark::Grouped, at) {
            at = index + 1;
            let unit = &self.units()[crate::map::index(index)];
            if unit.group == NO_GROUP || (unit.alive && unit.hit_points > 0) {
                continue;
            }
            let group = &self.moves.groups.slots[usize::from(unit.group - 1)];
            if group.player == player && !group.waiting {
                self.group_leave(index);
            }
        }
        // Those replaced this tick, dead in the original, among them (`crate::unit_swaps`).
        self.unit_swaps.leave_groups_of(player);
        self.replaced_leave_cluster_requests(player);
        self.groups_let_replaced_go(Some(player));
        self.hand_found_cluster_paths_of(usize::from(player));
        assert!(self.moves.groups.live() <= GROUPS_MAX, "a bounded table");
    }

    /// Finishes group `slot` with its members in it (`EEActiveGroup::Finish` 005dd2aa): they stay
    /// in it (`u+0x1c8`) until the tick's end clears it (`EEActiveGroup::Clear` 005de3fe).
    pub(crate) fn group_finish(&mut self, slot: u16) {
        assert!(slot != NO_GROUP, "a group");
        let group = &mut self.moves.groups.slots[usize::from(slot - 1)];
        assert!(group.count > 0, "a live group");
        group.finished = true;
    }

    /// The tick's end for groups: those made in the tick join their players' lists
    /// (`EEPlayer::AddPendingUnits` 00554584), then the emptied ones end (`EEPlayer::FinishActiveGroups` 00559515, every player's last
    /// step of `DeleteQueuedUnits` 0055f947): the requests of the groups that ended since the
    /// last tick's end go, each waiting search cancelled (`EEGroup::~EEGroup` 005f622b →
    /// `CancelAutoPathRequest` 004a351e), as the module's notes say. The searches leave the
    /// path manager's queue in place, so the players' order does not matter.
    pub(crate) fn finish_groups(&mut self) {
        self.groups_let_replaced_go(None);
        for at in 0..GROUPS_MAX {
            if !self.moves.groups.slots[at].finished {
                continue;
            }
            let (members, count) = self.group_members(u16::try_from(at + 1).expect("a table"));
            members[..count].iter().for_each(|index| self.group_leave(*index));
            assert_eq!(self.moves.groups.slots[at], Group::EMPTY, "ended with its members");
        }
        self.moves.groups.slots.iter_mut().for_each(|group| group.waiting = false);
        for at in 0..self.moves.requests.held().len() {
            let request = &self.moves.requests.held()[at];
            // One that names a unit replaced in the tick waits for its owner's next upkeep.
            if request.id == 0 || request.group != NO_GROUP || self.names_replaced(request) {
                continue;
            }
            let id = request.id;
            self.cancel_group_route(id);
            self.moves.requests.held_mut()[at] = crate::cluster_paths::Request::FREE;
        }
        self.moves.requests.trim();
        let requests = self.moves.requests.held();
        assert!(
            requests.iter().all(|r| { r.id == 0 || r.group != NO_GROUP || self.names_replaced(r) }),
            "no request orphaned"
        );
        assert!(
            requests.iter().all(|r| {
                r.id == 0
                    || r.group == NO_GROUP
                    || self.moves.groups.slots[usize::from(r.group - 1)].count > 0
            }),
            "every request's group has members"
        );
    }

    /// Idle's entry (0061ad41 calling the owner's slot 50 with the unit, read from the
    /// disassembly at 0061b14f): a unit with at most one goal in queue 0 leaves its group. A
    /// person's (`EEPlayer::OnUnitCreated` 0055c567, which also clears the computer's hold
    /// `+0x341`, never set on a person's unit) asks too that no build site is queued
    /// (`+0x68`); a computer player's override (`EEComputerPlayer::OnUnitCreated` 0043f7cd,
    /// which does not call it) does not.
    pub(crate) fn group_leave_idle(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        if unit.group == NO_GROUP {
            return;
        }
        let ahead = if unit.chain.head(&unit.goal).is_some() {
            crate::computer::idle_hook::waypoints(&unit)
        } else {
            0
        };
        let goals = u32::from(unit.goal.is_some()) + ahead + unit.queued.len();
        let computer = self.computer_state.players[usize::from(unit.owner)].is_some();
        let free = computer || unit.build_count == 0;
        if goals < 2 && free {
            self.group_leave(index);
        }
        assert!(goals >= 2 || !free || self.units()[crate::map::index(index)].group == NO_GROUP);
        assert!(computer || free == (unit.build_count == 0), "a person's asks for no site");
    }

    /// A player's order to its unit that builds the order's groups in the original
    /// (`BuildFromSelection_005dd18b` from add patrol point, attack ground, attack, build, build
    /// wall, drop off, explore, gather, heal, patrol, repair, smart farmers and unload, and the
    /// port's own moves): the unit leaves the move's group. Stop, garrison, board, return to
    /// base and rallies build none, so their units stay; a cast's casters, who need not be the
    /// unit it names, join the cast's own group (`World::casters_join`).
    pub(crate) fn group_leave_for(&mut self, player: u8, action: crate::command::Action) {
        use crate::command::Action;
        let builds = matches!(
            action,
            Action::Move { .. }
                | Action::MoveAt { .. }
                | Action::Attack { .. }
                | Action::AttackGround { .. }
                | Action::Build { .. }
                | Action::Construct { .. }
                | Action::Gather { .. }
                | Action::Explore { .. }
                | Action::Heal { .. }
                | Action::Patrol { .. }
                | Action::SmartFarmers { .. }
                | Action::DropOff { .. }
                | Action::Unload { .. }
        );
        let Some(unit) = action.ordered_unit().filter(|_| builds) else { return };
        let Some(index) = self.index_of(unit) else { return };
        let found = self.units()[crate::map::index(index)];
        if found.owner == player && found.id == unit && found.alive {
            self.group_leave(index);
        }
        assert!(!builds || action.ordered_unit().is_some(), "an order to a unit");
    }

    /// After a load, each group's members counted from the units naming it: a group no unit
    /// names ends, and a unit naming a group not saved names none.
    pub(crate) fn group_references(&mut self) {
        let mut counts = [0u16; GROUPS_MAX];
        for index in 0..self.unit_count {
            let slot = self.units()[crate::map::index(index)].group;
            let live = slot != NO_GROUP && self.moves.groups.slots[usize::from(slot - 1)].count > 0;
            if live && usize::from(counts[usize::from(slot - 1)]) < MEMBERS_MAX {
                counts[usize::from(slot - 1)] += 1;
            } else if slot != NO_GROUP {
                let unit = self.unit_mut(index);
                (unit.group, unit.claim) = (NO_GROUP, None);
            }
        }
        for (at, count) in counts.iter().enumerate() {
            if *count == 0 {
                self.moves.formations.groups[at] = NO_OBJECT;
                self.orphan_cluster_requests(u16::try_from(at + 1).expect("a bounded table"));
            }
        }
        for (group, count) in self.moves.groups.slots.iter_mut().zip(counts) {
            *group = if count == 0 { Group::EMPTY } else { Group { count, ..*group } };
        }
        assert!(self.moves.groups.live() <= GROUPS_MAX, "a bounded table");
        assert!(self.moves.groups.slots.iter().all(|g| g.count > 0 || *g == Group::EMPTY));
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::classes::Class;
    use crate::group_move::{FIRST, KEEP_FORMATION, LAST};
    use crate::world::tests::Fixture;
    use std::vec;

    /// A fixture with class 1 and a slower copy of it (top speed 0.5, acceleration 0.25, turn
    /// rate 1 and turn acceleration 2) as its last class.
    fn with_slow_class(fixture: &mut Fixture) -> u16 {
        let base = fixture.classes[1];
        let class = Class { acceleration: 1.0, maximum_angular_velocity: 3.0, ..base };
        let class = Class { angular_acceleration: 6.0, ..class };
        fixture.classes[1] = class;
        let slow = Class { maximum_velocity: 0.5, acceleration: 0.25, ..class };
        let slow = Class { maximum_angular_velocity: 1.0, angular_acceleration: 2.0, ..slow };
        fixture.classes.push(slow);
        u16::try_from(fixture.classes.len() - 1).unwrap()
    }

    /// `SetGoal_005dd436`: the group keeps formation only for a location goal (type 1) with its
    /// formation byte; any other goal type, or a location without the byte, clears the flag
    /// again, so the members fall back to their own rates.
    #[test]
    fn only_a_location_with_its_formation_byte_keeps_formation() {
        let mut fixture = Fixture::new();
        let slow = with_slow_class(&mut fixture);
        let mut world = fixture.world(3);
        let ids =
            [(1, 4.5), (slow, 6.5)].map(|(class, x)| world.spawn(0, class, x, 6.5, None).unwrap());
        let indices = ids.map(|id| world.index_of(id).unwrap());
        let own = world.rates_of(&world.units()[crate::map::index(indices[0])]);
        let slot = world.group_build(0, &indices).unwrap();
        assert!(world.group_set_goal(slot, LOCATION_GOAL, true), "a move in formation");
        let unit = world.units()[crate::map::index(indices[0])];
        assert_eq!(world.rates_of(&unit).max_velocity, 1.0, "held to twice the slowest");
        for (goal_type, formation) in [(LOCATION_GOAL, false), (9, true), (2, false)] {
            assert!(!world.group_set_goal(slot, goal_type, formation), "{goal_type} {formation}");
            assert_eq!(world.rates_of(&unit), own, "its own rates again");
        }
    }

    /// `ComputeGroupSpeed` (005dce49): each rate the members' mean, held to twice the slowest's
    /// (the user's `dbworld` row 49), and the getters answer it only while the goal keeps
    /// formation. Two of class 1 (2, 1, 3, 6) and one slow (0.5, 0.25, 1, 2): the means 1.5,
    /// 0.75, 7/3 and 14/3, held to 1, 0.5, 2 and 4.
    #[test]
    fn a_group_shares_its_mean_held_to_twice_the_slowest() {
        let mut fixture = Fixture::new();
        let slow = with_slow_class(&mut fixture);
        let mut world = fixture.world(3);
        let ids = [(1, 4.5), (1, 5.5), (slow, 6.5)]
            .map(|(class, x)| world.spawn(0, class, x, 6.5, None).unwrap());
        let indices = ids.map(|id| world.index_of(id).unwrap());
        let own = world.rates_of(&world.units()[crate::map::index(indices[0])]);
        let slot = world.group_build(0, &indices).unwrap();
        let unit = world.units()[crate::map::index(indices[0])];
        assert_eq!(world.rates_of(&unit), own, "no formation: its own rates");
        world.group_keep(slot, true);
        let shared = Rates {
            max_velocity: 1.0,
            acceleration: 0.5,
            max_angular_velocity: 2.0,
            angular_acceleration: 4.0,
        };
        for index in indices {
            assert_eq!(world.rates_of(&world.units()[crate::map::index(index)]), shared);
        }
        // The slow member leaves: the rest's own (2, 1, 3, 6), each its mean.
        world.group_leave(indices[2]);
        let unit = world.units()[crate::map::index(indices[0])];
        assert_eq!(world.rates_of(&unit), Rates { max_velocity: 2.0, ..own }, "the rest's");
        let gone = world.units()[crate::map::index(indices[2])];
        assert_eq!(gone.group, NO_GROUP, "out of it");
        assert_eq!(world.rates_of(&gone).max_velocity, 0.5, "its own again");
        // The last two leave and the group ends.
        world.group_leave(indices[0]);
        world.group_leave(indices[1]);
        assert_eq!(world.moves.groups.live(), 0, "an empty group ends");
    }

    /// A tech replaces a group's slowest unit on the march: the others go on at the group's speed
    /// with it for the rest of that tick (005df36c lets the old unit go in its owner's next
    /// upkeep), whether another member leaves in the tick or not, and at their own mean from the
    /// next. One changing hands holds them so too.
    #[test]
    fn a_group_keeps_its_speed_until_the_upkeep_after_a_member_is_replaced() {
        for (given, leaver) in [(false, false), (false, true), (true, false)] {
            let mut fixture = Fixture::new();
            let slow = with_slow_class(&mut fixture);
            let mut world = fixture.world(3);
            let ids = [(1, 4.5), (1, 5.5), (slow, 6.5), (1, 7.5)]
                .map(|(class, x)| world.spawn(1, class, x, 6.5, None).unwrap());
            // The new owner has a unit already, so that the one given takes a number past 0.
            world.spawn(0, 1, 4.5, 3.5, None).unwrap();
            let indices = ids.map(|id| world.index_of(id).unwrap());
            let slot = world.group_build(1, &indices).unwrap();
            world.group_keep(slot, true);
            world.finish_groups();
            let speed = |world: &World<'_>| {
                world.top_speed_of(&world.units()[crate::map::index(indices[0])])
            };
            assert_eq!(speed(&world), 1.0, "held to the slow one's");
            world.added.ticking = true;
            if given {
                world.set_owner(indices[2], 0);
            } else {
                world.convert_units(1, i32::from(slow), 2);
            }
            if leaver {
                world.group_leave(indices[3]);
            }
            let new = world.units()[crate::map::index(indices[2])];
            assert!(new.id != ids[2] && new.group == NO_GROUP, "replaced, out of the group");
            assert_eq!(speed(&world), 1.0, "still the slow one's, leaver {leaver}");
            let mut next = std::boxed::Box::new(world.moves.groups);
            world.update_groups_of(1);
            assert_eq!(speed(&world), 2.0, "the rest's from the upkeep");
            // The tick's end leaves the same, so that no save holds the mark.
            core::mem::swap(&mut world.moves.groups, &mut next);
            assert_eq!(speed(&world), 1.0);
            world.unit_swaps.clear();
            world.added.ticking = false;
            world.finish_groups();
            assert_eq!(speed(&world), 2.0, "the rest's");
            assert!(world.moves.groups.slots.iter().all(|g| !g.replaced), "no mark between ticks");
        }
    }

    /// A member leaves in the tick another was replaced in: the speed is worked out at once over
    /// the rest with the old unit where it stood among them. 1.1 + 1.3 + 1.4 summed as floats in
    /// the members' order differs from the same with the 1.3 last, and its mean by a
    /// last place, 0x3fa22223 against 0x3fa22222.
    #[test]
    fn a_member_replaced_counts_at_its_own_rank() {
        for replaced in [true, false] {
            let mut fixture = Fixture::new();
            let base = fixture.classes[1];
            let first = u16::try_from(fixture.classes.len()).unwrap();
            for speed in [1.1, 1.3, 1.4, 1.5] {
                fixture.classes.push(Class { maximum_velocity: speed, ..base });
            }
            let mut world = fixture.world(3);
            let ids = [0u16, 1, 2, 3]
                .map(|n| world.spawn(1, first + n, 4.5 + f32::from(n), 6.5, None).unwrap());
            let indices = ids.map(|id| world.index_of(id).unwrap());
            let slot = world.group_build(1, &indices).unwrap();
            world.group_keep(slot, true);
            world.finish_groups();
            world.added.ticking = true;
            if replaced {
                world.convert_units(1, i32::from(first + 1), 2);
                assert_ne!(world.units()[crate::map::index(indices[1])].id, ids[1], "replaced");
            }
            world.group_leave(indices[3]);
            let speed = world.top_speed_of(&world.units()[crate::map::index(indices[0])]);
            assert_eq!(speed.to_bits(), 0x3fa2_2223, "in the members' order, {replaced}");
            assert_eq!(((1.1f32 + 1.4 + 1.3) / 3.0).to_bits(), 0x3fa2_2222, "in another");
        }
    }

    /// A move keeping formation leaves its members in a group after the order, at the
    /// group's speed; a member that cannot move leaves first, so the speed is the movers'
    /// (`FUN_005dee09` through slot 10). Another order builds groups and takes its unit out;
    /// a member that died leaves in its owner's upkeep (`RemoveInvalidUnits` 005df36c).
    #[test]
    fn a_formation_move_lasts_after_the_order() {
        let mut fixture = Fixture::new();
        let slow = with_slow_class(&mut fixture);
        let mut world = fixture.world(3);
        let ids = [(1, 4.5), (1, 5.5), (slow, 6.5)]
            .map(|(class, x)| world.spawn(0, class, x, 6.5, None).unwrap());
        let point = (5.5f32.to_bits(), 9.5f32.to_bits(), 0);
        world.order_group_member(0, ids[0], point, FIRST | KEEP_FORMATION);
        world.order_group_member(0, ids[1], point, KEEP_FORMATION);
        world.order_group_member(0, ids[2], point, LAST | KEEP_FORMATION);
        let groups = ids.map(|id| world.unit(id).unwrap().group);
        assert!(groups.iter().all(|g| *g == groups[0] && *g != NO_GROUP), "one group");
        let unit = *world.unit(ids[0]).unwrap();
        assert_eq!(world.top_speed_of(&unit), 1.0, "the group's speed");
        assert_eq!(unit.pace, 0, "no pace beside a lasting group");
        assert_eq!(unit.formation_slot.map(|s| s < 3), Some(true), "a slot of three");
        let explore = crate::command::Action::Explore { unit: ids[2] };
        world.group_leave_for(0, explore);
        assert_eq!(world.unit(ids[2]).unwrap().group, NO_GROUP, "another order's group");
        let unit = *world.unit(ids[0]).unwrap();
        assert_eq!(world.top_speed_of(&unit), 2.0, "the fast pair's mean");
        let index = world.index_of(ids[1]).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.update_groups();
        assert_eq!(world.moves.groups.slots[usize::from(groups[0] - 1)].count, 2, "a new group");
        world.finish_groups();
        world.update_groups();
        assert_eq!(world.unit(ids[1]).unwrap().group, NO_GROUP, "the dead leave");
        assert_eq!(world.moves.groups.live(), 1, "one member left");
        // A plain move keeps no formation: the group lasts with the members' own rates.
        world.order_group_member(0, ids[0], point, FIRST | LAST);
        let unit = *world.unit(ids[0]).unwrap();
        assert_ne!(unit.group, NO_GROUP, "a group still");
        assert_eq!(world.top_speed_of(&unit), 2.0, "its own");
        assert_eq!(world.moves.groups.live(), 1, "the old group ended as its member left");
    }

    /// `FinishActiveGroups` (00559515) at the tick's end: a group emptied in the tick keeps its
    /// request (and its search) until then, the request left with no group; the tick's end
    /// lets it go and cancels its search, while a live group's request stays.
    #[test]
    fn an_emptied_groups_requests_go_at_the_ticks_end() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let ids = [4.5, 6.5, 8.5].map(|x| world.spawn(0, 1, x, 6.5, None).unwrap());
        let indices = ids.map(|id| world.index_of(id).unwrap());
        let emptied = world.group_build(0, &indices[..2]).unwrap();
        let live = world.group_build(0, &indices[2..]).unwrap();
        let request = |id, group| crate::cluster_paths::Request {
            id,
            player: 0,
            group,
            ..crate::cluster_paths::Request::FREE
        };
        assert_eq!(world.moves.requests.put(request(7, emptied), &[]), 0);
        assert_eq!(world.moves.requests.put(request(8, live), &[]), 1);
        for index in &indices[..2] {
            world.group_leave(*index);
        }
        let entries = world.moves.requests.held();
        assert_eq!((entries[0].id, entries[0].group), (7, NO_GROUP), "runs on without a group");
        assert_eq!(entries[1].group, live, "the live group's");
        world.finish_groups();
        assert_eq!(world.moves.requests.held()[0], crate::cluster_paths::Request::FREE);
        assert!(!world.group_route_queued(7), "no search waits for it");
        assert_eq!(world.moves.requests.held()[1], request(8, live), "the live group's stays");
        // A tick ends the same way.
        world.group_leave(indices[2]);
        assert_eq!(world.moves.requests.held()[1].group, NO_GROUP);
        world.step();
        assert!(world.moves.requests.held().iter().all(|r| r.id == 0), "gone at the tick's end");
        assert_eq!(world.moves.groups.live(), 0, "no group left");
    }

    /// A saved game keeps the groups, their rates and the members' references.
    #[test]
    fn groups_are_saved() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let slow = with_slow_class(&mut first);
        with_slow_class(&mut second);
        let mut played = first.world(3);
        let ids =
            [(1, 4.5), (slow, 6.5)].map(|(class, x)| played.spawn(0, class, x, 6.5, None).unwrap());
        let point = (5.5f32.to_bits(), 9.5f32.to_bits(), 0);
        played.order_group_member(0, ids[0], point, FIRST | KEEP_FORMATION);
        played.order_group_member(0, ids[1], point, LAST | KEEP_FORMATION);
        // Games are saved between ticks, the groups in their players' lists.
        played.finish_groups();
        let mut bytes = vec![0u8; 1 << 20];
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(3);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.moves.groups, played.moves.groups, "the same groups");
        for id in ids {
            let (a, b) = (loaded.unit(id).unwrap(), played.unit(id).unwrap());
            let (a, b) = (
                (a.group, a.group_rank, a.formation_slot),
                (b.group, b.group_rank, b.formation_slot),
            );
            assert_eq!(a, b, "unit {id}");
        }
        // The group (its header and four rates), then the selections: player 0's two ids and
        // every player's count and flag, before the players' records. A group of a player past the
        // slots is refused.
        let records = crate::world::PLAYER_COUNT_MAX * crate::save::PLAYER_RECORD_BYTES_UNNAMED;
        let tail = length - records - (2 * crate::world::PLAYER_COUNT_MAX + 8) - 16 - 4;
        bytes[tail + 1] = 0xff;
        let mut refused = Fixture::new();
        with_slow_class(&mut refused);
        let mut refused = refused.world(3);
        let refusal = crate::save::load(&mut refused, &bytes[..length]);
        assert_eq!(refusal, Err(crate::save::LoadError::Malformed));
    }

    /// Five Shift boxes' units (315) move as one: `BuildFromSelection_005dd18b` walks the whole
    /// selection, so every one is a member, in one group, with a rank and a slot of its own past
    /// what a byte counts; and a saved game keeps the selection, the ranks and the slots.
    #[test]
    fn three_hundred_units_move_as_one_and_are_saved() {
        const UNITS: u16 = 5 * 63;
        let (mut first, mut second) = (Fixture::sized(64), Fixture::sized(64));
        first.make_room(512);
        second.make_room(512);
        let mut played = first.world(3);
        let ids: vec::Vec<u32> = (0..UNITS)
            .map(|n| {
                let (x, y) = (f32::from(n % 20) + 35.5, f32::from(n / 20) + 55.5);
                played.spawn(0, 1, x, y, None).unwrap()
            })
            .collect();
        let point = (64.5f32.to_bits(), 90.5f32.to_bits(), 0);
        for (at, id) in ids.iter().enumerate() {
            let first = if at == 0 { FIRST } else { 0 };
            let last = if at + 1 == ids.len() { LAST } else { 0 };
            played.order_group_member(0, *id, point, first | last);
        }
        assert_eq!(played.selection(0).len(), ids.len(), "every one selected");
        let (group, mut ranks, mut slots) =
            (played.unit(ids[0]).unwrap().group, vec::Vec::new(), vec::Vec::new());
        for id in &ids {
            let unit = played.unit(*id).unwrap();
            assert!(unit.group == group && group != NO_GROUP, "unit {id} goes with the rest");
            ranks.push(unit.group_rank);
            slots.push(unit.formation_slot.unwrap());
        }
        ranks.sort_unstable();
        slots.sort_unstable();
        assert!(ranks.iter().copied().eq(0..UNITS), "a rank each");
        assert!(slots.iter().copied().eq(0..UNITS), "a slot each");
        played.finish_groups();
        let mut bytes = vec![0u8; 1 << 22];
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(3);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.moves.groups, played.moves.groups, "the same group");
        assert_eq!(loaded.selection(0), played.selection(0), "the same selection");
        for id in &ids {
            let (a, b) = (loaded.unit(*id).unwrap(), played.unit(*id).unwrap());
            assert_eq!((a.group_rank, a.formation_slot), (b.group_rank, b.formation_slot));
        }
    }

    /// Seeded groups over five classes of different speeds: each rate is the members' mean held
    /// to the slowest's times the factor, never above the fastest, whichever members stay
    /// as they leave one by one; a unit named by one group alone, its rank distinct among its
    /// group's; a unit joining a second group leaves the first; a group no unit names ends
    /// when the references are counted again, which changes nothing else.
    #[test]
    fn seeded_groups_keep_their_members_and_their_rates() {
        for seed in 0..10u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 7);
            let mut fixture = Fixture::sized(16);
            let base = fixture.classes[1];
            let mut first = 0;
            for n in 0..5u32 {
                let speed = 0.5 + rng.below(8) as f32 * 0.5;
                let class = Class {
                    maximum_velocity: speed,
                    acceleration: 0.25 + n as f32 * 0.25,
                    maximum_angular_velocity: 1.0 + rng.below(4) as f32,
                    angular_acceleration: 2.0 + rng.below(4) as f32,
                    ..base
                };
                fixture.classes.push(class);
                first = fixture.classes.len() - 5;
            }
            let mut world = fixture.world(3);
            let ids: vec::Vec<u32> = (0..10)
                .map(|n| {
                    let class = u16::try_from(first + rng.below(5) as usize).unwrap();
                    world
                        .spawn(0, class, 14.5 + (n % 5) as f32, 15.5 + (n / 5) as f32, None)
                        .unwrap()
                })
                .collect();
            let indices: vec::Vec<u32> =
                ids.iter().map(|id| world.index_of(*id).unwrap()).collect();
            let low = rng.below(4) as usize + 2;
            let slots = [
                world.group_build(0, &indices[..low]).unwrap(),
                world.group_build(0, &indices[low - 1..8]).unwrap(),
            ];
            let old = world.units()[crate::map::index(indices[low - 1])].group;
            assert_eq!(old, slots[1], "seed {seed}: the shared unit joined the second group");
            assert_eq!(world.group_members(slots[0]).1, low - 1, "seed {seed}: and left the first");
            assert_ne!(slots[0], slots[1]);
            for _ in 0..8 {
                for slot in slots {
                    let group = world.moves.groups.slots[usize::from(slot - 1)];
                    if group.count == 0 {
                        continue;
                    }
                    let (members, count) = world.group_members(slot);
                    assert_eq!(count, usize::from(group.count), "seed {seed}");
                    let stats: vec::Vec<Class> = members[..count]
                        .iter()
                        .map(|m| *world.class_of(&world.units()[crate::map::index(*m)]))
                        .collect();
                    let check = |name: &str, rate: f32, each: &dyn Fn(&Class) -> f32| {
                        let values: vec::Vec<f32> = stats.iter().map(each).collect();
                        let mean = values.iter().sum::<f32>() / values.len() as f32;
                        let lowest = values.iter().copied().fold(f32::MAX, f32::min);
                        let highest = values.iter().copied().fold(0.0, f32::max);
                        let expected = mean.min(lowest * crate::formation::GROUP_SPEED_FACTOR);
                        assert!((rate - expected).abs() < 1.0e-4, "seed {seed} {name}: {rate}");
                        assert!(rate <= highest + 1.0e-4, "{name}: never above the fastest");
                    };
                    let rates = group.rates;
                    check("speed", rates.max_velocity, &|c| c.maximum_velocity);
                    check("acceleration", rates.acceleration, &|c| c.acceleration);
                    check("turn", rates.max_angular_velocity, &|c| c.maximum_angular_velocity);
                    check("turn acceleration", rates.angular_acceleration, &|c| {
                        c.angular_acceleration
                    });
                }
                let leaver = indices[rng.below(8) as usize];
                world.group_leave(leaver);
                assert_eq!(world.units()[crate::map::index(leaver)].group, NO_GROUP);
            }
            let before = world.moves.groups;
            world.group_references();
            assert_eq!(world.moves.groups, before, "seed {seed}: counting again changes nothing");
            for &index in &indices {
                world.group_leave(index);
            }
            assert_eq!(world.moves.groups.live(), 0, "seed {seed}: every group ended");
        }
    }

    /// A group of units that cannot join (no hit points, or the object that never groups) is
    /// none; one with such a unit among others takes the rest.
    #[test]
    fn groups_take_only_units_that_can_join() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let ids: vec::Vec<u32> =
            (0..3).map(|n| world.spawn(0, 1, 4.5 + n as f32, 6.5, None).unwrap()).collect();
        let indices: vec::Vec<u32> = ids.iter().map(|id| world.index_of(*id).unwrap()).collect();
        world.unit_mut(indices[0]).hit_points = 0;
        assert_eq!(world.group_build(0, &indices[..1]), None, "no hit points, no group");
        let slot = world.group_build(0, &indices).unwrap();
        assert_eq!(world.group_members(slot).1, 2, "the dead one stays out");
        assert_eq!(world.units()[crate::map::index(indices[0])].group, NO_GROUP);
    }

    /// With every slot taken, a unit alone in its group makes a new one in the slot it leaves,
    /// and a unit that shares its group stops the game, which has no slot for a group more.
    #[test]
    #[should_panic(expected = "the active groups are full: 1024, 1024 fit")]
    fn one_group_more_than_fit_stops_the_game() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let indices: vec::Vec<u32> = (0..3)
            .map(|n| {
                let id = world.spawn(0, 1, 4.5 + n as f32, 6.5, None).unwrap();
                world.index_of(id).unwrap()
            })
            .collect();
        world.group_build(0, &indices[..2]).unwrap();
        let alone = world.group_build(0, &indices[2..]).unwrap();
        for slot in &mut world.moves.groups.slots {
            if slot.count == 0 {
                *slot = Group { count: 1, ..Group::EMPTY };
            }
        }
        assert_eq!(world.group_build(0, &indices[2..]), Some(alone), "its own slot again");
        world.group_build(0, &indices[1..2]);
    }
}

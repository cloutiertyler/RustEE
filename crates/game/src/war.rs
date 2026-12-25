//! A player's war state (`player+0xa28`) and the count of its units' attack goals
//! (`player+0xab4`), which every player keeps, humans too, and only computer players read
//! (`ComputeActivityPlan` 0042f912 picks its activity lists by the state; `Think` 0043f91a cools
//! it down).
//!
//! The state is 0 with no contact, 1 with contact, 2 at war. It moves only where the original
//! moves it:
//!
//! - `EEUGAttackUnit`'s constructor (0060ad45): an attack goal made for a unit on a target whose
//!   family (`class+0x4c4`) is not 0x11 (the herd animals') raises the owner's count, and the
//!   first raise (from 0) puts it at war. Unlike the crowding count (`crate::crowding`), a
//!   human's goals count too, and so do a projectile class's.
//! - Its destructor (0060ae77): the goal destroyed lowers the count of the attacker's owner
//!   then, under the same family test on the goal's target then, and the count reaching 0 puts
//!   the state back to contact. The count is not held at 0: a goal whose target changed in place
//!   from an animal to another unit lowers what it never raised, and the count goes below 0, as
//!   in the original.
//! - A projectile's attack goals (`crate::shots`): the one its launch makes on a unit
//!   (`LaunchProjectile_0062028b`), and the one a projectile pushes on a unit it crosses
//!   (`EEUCProjectile::EvaluateCondition` 00607f80 and `EEUCMissile`'s 0060619b, 14000) raise
//!   the count as any goal does. Every goal given to a projectile takes the place of the one it
//!   has (`PushUnitGoal_005f05bd` with `keep` 0), so the launch's ends as a crossing's is made,
//!   or as a ground goal is (its target dead, or the ground or the water met); the last ends
//!   with the projectile, in the deletions of the tick it strikes or dies in
//!   (`EEPlayer::DeleteQueuedUnits` 0055f947), after the computer players' turns: one that plans
//!   in that tick (`ComputeActivityPlan` 0042f912) still counts it, and is still at war.
//! - A goal whose target was replaced by its upgrade while it was held counts until it ends, as
//!   any other ([`World::war_goal_on_replaced`]).
//! - A unit that changes hands while it attacks: its goals' clones raise its old owner's count
//!   and lower its new owner's (`World::cloned_goals_end`).
//! - `EEPlayer::MarkContact` (0055609b): a unit that finds a target by itself (`ScanForEnemy`
//!   0061ac11, after the attack goal it gives itself) marks contact for its owner when the state
//!   is 0 and the target is not the world's.
//! - `EEPlayer::OnUnitLost` (00557147, the hit hook): a hit from another player it is at war
//!   with puts the player at war (`World::note_hit`).
//! - The computer's cool-down in `Think`: at war, no attack goal counted, and over 60 s since its
//!   units were last hit, back to contact (vtable `+0xa8(1)`, `Computers::war`).
//!
//! - An order to a group ([`World::group_attack_goal_made`]): the group's own goal, which its
//!   members copy, raises the count and never lowers it, since `DispatchGoal` takes its attacker
//!   from it (005ddd9d). So once a person has ordered an attack, or a trigger ordered a
//!   player's units to one, that player's count stays above 0 and it stays at war: a computer
//!   player's cool-down never comes.
//! - A game loaded from the original's file ([`World::restore_wars`]): the player's state is
//!   the file's (`+0xa28`, `EEPlayer::Load` step 14) and its count starts at 0 (the
//!   constructor's, 0052f3c6; the count is not saved). Then each unit's goals are resolved
//!   (`EEComplexUnit::ResolveReferences` 005e6024), queue by queue: an attack goal whose target
//!   (`+0x30`) and attacker (`+0x2c`, a complex unit) are found raises the attacker's owner's
//!   count, a herd animal's target too (`EEUGAttackUnit::RepairPointers` 0060b3ee), the first
//!   raise putting it at war; a queue in which any goal failed is then cleared
//!   (`EEGoalQueueContainer::Clear_005f5ac9`), each of those goals lowering the count by the
//!   destructor's rule. The port's orders and restored goals raised the count by their own
//!   rule, so the file's is put in their place. **[gap]** A goal the port could not keep stays
//!   counted, as the original keeps it, but is never destroyed to lower it.

use crate::world::{PLAYER_COUNT_MAX, World};

/// The herd animals' family (`class+0x4c4`), whose attack goals are hunting, not war.
const HERD_FAMILY: i32 = 0x11;
/// The war states (`player+0xa28`).
pub(crate) const NO_CONTACT: u8 = 0;
pub(crate) const CONTACT: u8 = 1;
pub(crate) const AT_WAR: u8 = 2;
/// The projectiles, flying or fallen, that can go in one tick.
#[allow(clippy::cast_possible_truncation, reason = "two small tables")]
const GONE_MAX: u32 = (crate::shots::SHOTS_MAX + crate::remains::REMAINS_MAX) as u32;

/// One player's war state and attack goal count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct War {
    /// `+0xa28`: [`NO_CONTACT`], [`CONTACT`] or [`AT_WAR`].
    pub(crate) state: u8,
    /// `+0xab4`: the player's units' attack goals on targets other than herd animals.
    pub(crate) attack_goals: i32,
    /// `+0xa70`: the damage the player's units have taken from each player's (by its number,
    /// the world's and its own too), summed on every hit by `EEPlayer::OnUnitLost` (00557147);
    /// the combat manager's revenge pick reads it (`LaunchAttacks` 0046f4ff). The original's
    /// save does not keep it, so a loaded game starts it at 0.
    pub(crate) damage_by: [i32; PLAYER_COUNT_MAX],
    /// The counted goals of projectiles that struck or died in this tick, still in
    /// `attack_goals` until its deletions ([`World::end_projectile_goals`]). None between ticks.
    pub(crate) ending: u32,
}

impl War {
    /// The two words a save keeps.
    pub(crate) fn words(self) -> [u32; 2] {
        assert!(self.state <= AT_WAR, "three states");
        assert_eq!(self.ending, 0, "saved between ticks");
        let words = [u32::from(self.state), u32::from_ne_bytes(self.attack_goals.to_ne_bytes())];
        assert!(words[0] <= u32::from(AT_WAR));
        words
    }

    /// The state from a save's words; `None` for a state no game makes.
    pub(crate) fn from_words(words: [u32; 2]) -> Option<War> {
        let state = u8::try_from(words[0]).ok().filter(|s| *s <= AT_WAR)?;
        let attack_goals = i32::from_ne_bytes(words[1].to_ne_bytes());
        let war = War { state, attack_goals, ..War::default() };
        assert_eq!(war.words(), words, "the same words back");
        Some(war)
    }
}

impl World<'_> {
    /// Whether an attack goal on unit `target` counts toward its attacker's war: the target is
    /// not a herd animal (0060ad45 and 0060ae77, `class+0x4c4 != 0x11`).
    pub(crate) fn counts_for_war(&self, target: u32) -> bool {
        assert!(target < self.unit_count, "a unit of the table");
        self.unit_counts_for_war(&self.units[crate::map::index(target)])
    }

    /// [`World::counts_for_war`] of `unit`, which may be one replaced this tick.
    pub(crate) fn unit_counts_for_war(&self, unit: &crate::units::Unit) -> bool {
        let family = self.class_of(unit).family;
        assert!(crate::units::names_unit(unit.id), "a unit");
        family != HERD_FAMILY
    }

    /// The constructor's raise (0060ad45): an attack goal of a unit of `owner` made on unit
    /// `target`.
    pub(crate) fn war_goal_made(&mut self, owner: u8, target: u32) {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        if !self.counts_for_war(target) {
            return;
        }
        self.war_goal_raised(owner);
    }

    /// The raise itself, the target's family already asked.
    pub(crate) fn war_goal_raised(&mut self, owner: u8) {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        let war = &mut self.wars[usize::from(owner)];
        if war.attack_goals == 0 {
            war.state = AT_WAR;
        }
        war.attack_goals = war.attack_goals.wrapping_add(1);
        assert!(war.state <= AT_WAR, "three states");
    }

    /// The destructor's lowering (0060ae77): an attack goal of a unit of `owner` on unit
    /// `target` destroyed; the count reaching 0 is contact again.
    pub(crate) fn war_goal_dropped(&mut self, owner: u8, target: u32) {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        let counted = self.counts_for_war(target);
        self.war_goal_ended(owner, counted);
    }

    /// The destructor's lowering (0060ae77) with its family test already taken: `counted`
    /// when the goal's target, as the goal ends, is not a herd animal. A projectile's goals end
    /// with it, when the target it held may be gone (`crate::shots`).
    pub(crate) fn war_goal_ended(&mut self, owner: u8, counted: bool) {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        if !counted {
            return;
        }
        let war = &mut self.wars[usize::from(owner)];
        war.attack_goals = war.attack_goals.wrapping_sub(1);
        if war.attack_goals == 0 {
            war.state = CONTACT;
        }
        assert!(war.state <= AT_WAR, "three states");
    }

    /// An attack goal of a unit of `owner` made (`made`) or destroyed whose target `id` was
    /// replaced by its upgrade or given to another player (`crate::rebuilt`), so that the id
    /// names nothing here. The original's goal holds a counted reference to the old unit, whose
    /// class both 0060ad45 and 0060ae77 still read, so it counts as before: NeoEE's computer was
    /// back at contact once its frigate had let go of an upgraded ship, where the port stayed at
    /// war for good (sea game 831, tick 27,203). The crowding is the old unit's, which nothing
    /// reads. An id its player never gave out was no unit. A herd animal is never replaced.
    pub(crate) fn war_goal_on_replaced(&mut self, owner: u8, id: u32, made: bool) {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(self.index_of(id).is_none(), "named no longer");
        let theirs = crate::map::index(id >> 24);
        if theirs >= PLAYER_COUNT_MAX || id & 0x00ff_ffff >= self.serials[theirs] {
            return;
        }
        if !made {
            self.war_goal_ended(owner, true);
            return;
        }
        let war = &mut self.wars[usize::from(owner)];
        if war.attack_goals == 0 {
            war.state = AT_WAR;
        }
        war.attack_goals = war.attack_goals.wrapping_add(1);
    }

    /// The attack goals in `war` (a [`crate::shots::Shot::war`]) of a projectile of `owner` that
    /// struck or died end with it, at the tick's deletions ([`World::end_projectile_goals`]).
    pub(crate) fn projectile_goals_queued(&mut self, owner: u8, war: u8) {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(war <= crate::shots::WAR_LAUNCHED | crate::shots::WAR_CROSSED, "two at most");
        self.wars[usize::from(owner)].ending += war.count_ones();
        let ending = self.wars[usize::from(owner)].ending;
        assert!(ending <= 2 * GONE_MAX, "no more than a tick's projectiles hold");
    }

    /// The goals of the projectiles deleted now are destroyed (0060ae77, from
    /// `DeleteQueuedUnits` 0055f947): each lowers its owner's count.
    pub(crate) fn end_projectile_goals(&mut self) {
        for owner in 0..u8::try_from(PLAYER_COUNT_MAX).expect("a few slots") {
            let ending = core::mem::take(&mut self.wars[usize::from(owner)].ending);
            assert!(ending <= 2 * GONE_MAX, "two goals a projectile at most");
            for _ in 0..ending {
                self.war_goal_ended(owner, true);
            }
        }
        assert!(self.wars.iter().all(|war| war.ending == 0), "every one ended");
    }

    /// `EEPlayer::MarkContact` (0055609b): `owner`'s unit found `target` by itself; with no
    /// contact yet and a target of a player other than the world, contact.
    pub(crate) fn mark_contact(&mut self, owner: u8, target: u32) {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        let target_owner = self.units[crate::map::index(target)].owner;
        let war = &mut self.wars[usize::from(owner)];
        if war.state == NO_CONTACT && target_owner != 0 {
            war.state = CONTACT;
        }
        assert!(war.state != NO_CONTACT || target_owner == 0, "contact with a player");
    }

    /// The owner's tally of a hit (`EEPlayer::OnUnitLost` 00557147, slot 33): `damage` taken by
    /// a unit of `owner` from player `by`'s, added to `+0xa70[by]` whoever `by` is, as a
    /// wrapping 32-bit sum.
    pub(crate) fn tally_damage(&mut self, owner: u8, by: u8, damage: u32) {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(by) < PLAYER_COUNT_MAX, "an attacking player's slot");
        let damage = i32::from_ne_bytes(damage.to_ne_bytes());
        let tally = &mut self.wars[usize::from(owner)].damage_by[usize::from(by)];
        *tally = tally.wrapping_add(damage);
    }

    /// The damage `owner`'s units have taken from `by`'s (`+0xa70[by]`), as the tally holds it.
    pub fn damage_dealt(&self, owner: u8, by: u8) -> i32 {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(by) < PLAYER_COUNT_MAX, "an attacking player's slot");
        self.wars[usize::from(owner)].damage_by[usize::from(by)]
    }

    /// `player`'s war state (`+0xa28`) set outright: an enemy's hit (00557147), the cool-down
    /// (vtable `+0xa8`).
    pub(crate) fn set_war_state(&mut self, player: u8, state: u8) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(state <= AT_WAR, "three states");
        self.wars[usize::from(player)].state = state;
    }

    /// The war state and attack goal count of every player of a game loaded from the
    /// original's players chunk `chunk`, as the load leaves them (the module's notes), in the
    /// place of what the port's orders raised.
    pub(crate) fn restore_wars(&mut self, chunk: &[u8]) -> Result<(), scenario::Error> {
        use scenario::players_fields as fields;
        let read = fields::read(chunk)?;
        for (slot, player) in read.players.iter().enumerate().take(PLAYER_COUNT_MAX) {
            let state = u8::try_from(player.player.word_a28).ok().filter(|s| *s <= AT_WAR);
            self.wars[slot] =
                War { state: state.unwrap_or(NO_CONTACT), attack_goals: 0, ..self.wars[slot] };
        }
        // The file's computer players, who take their seats only after this.
        let with_ai = crate::computer_restart::players_with_ai(chunk);
        for player in read.players.iter() {
            let groups = player.player.groups;
            for bucket in player.player.roster.buckets.iter() {
                for record in bucket.iter() {
                    let Some(saved) = record.complex_unit else { continue };
                    if self.unit(record.rts.unit_id).is_none() {
                        continue;
                    }
                    for queue in saved.goal_queues.iter() {
                        self.resolve_attack_goals(&queue, &groups, &with_ai);
                    }
                }
            }
        }
        // The projectiles' attack goals, each resolved when it was put back
        // (`crate::shot_entries`): `RepairPointers` raises their owners' counts as any unit's.
        for at in 0..self.shot_count {
            let shot = self.shots[at];
            if shot.target == crate::shots::GROUND || self.index_of(shot.target).is_none() {
                continue;
            }
            let war = &mut self.wars[usize::from(shot.source.owner)];
            if war.attack_goals == 0 {
                war.state = AT_WAR;
            }
            war.attack_goals = war.attack_goals.wrapping_add(1);
        }
        assert!(self.wars.iter().all(|w| w.state <= AT_WAR), "three states");
        assert!(read.players.count() > 0 || self.wars.iter().all(|w| w.attack_goals == 0));
        Ok(())
    }

    /// One goal queue's attack goals resolved (0060b3ee), then, when any goal of the queue
    /// failed to resolve, the queue cleared and its resolved attack goals destroyed (0060ae77).
    /// A unit the load strands dies with its goals resolved (`EEPlayer::KillStrandedUnits`
    /// 00557585, once every reference is), which clears its queues too (005ed43f); it dies
    /// after this (`crate::original`, `World::strand`). A unit dead in the file left its goals
    /// as it was killed.
    fn resolve_attack_goals(
        &mut self,
        queue: &scenario::players_fields::GoalQueue<'_>,
        groups: &crate::restore_goals::Groups<'_>,
        with_ai: &[bool; PLAYER_COUNT_MAX],
    ) {
        use scenario::players_fields::GoalFields;
        let found = |world: &World<'_>, id: u32| {
            scenario::players::Links::names(id).then(|| world.index_of(id)).flatten()
        };
        let mut failed = false;
        for goal in queue.goals.iter() {
            failed |= crate::restore_goals::fails(self, &goal, groups);
            let GoalFields::AttackUnit { target, group: attacker, .. } = goal.fields else {
                continue;
            };
            let (Some(_), Some(by)) = (found(self, target), found(self, attacker)) else {
                continue;
            };
            let unit = self.units[crate::map::index(by)];
            assert_eq!(unit.id, attacker, "the attacker the goal names");
            if !crate::units::is_complex(self.class_of(&unit), unit.class) {
                continue;
            }
            let war = &mut self.wars[usize::from(unit.owner)];
            if war.attack_goals == 0 {
                war.state = AT_WAR;
            }
            war.attack_goals = war.attack_goals.wrapping_add(1);
            failed |= !unit.alive;
        }
        if !failed {
            return;
        }
        for goal in queue.goals.iter() {
            let GoalFields::AttackUnit { target, group: attacker, .. } = goal.fields else {
                continue;
            };
            let (Some(aimed), Some(by)) = (found(self, target), found(self, attacker)) else {
                continue;
            };
            let unit = self.units[crate::map::index(by)];
            assert_eq!(self.units[crate::map::index(aimed)].id, target, "the target it names");
            if crate::units::is_complex(self.class_of(&unit), unit.class) {
                self.war_goal_dropped(unit.owner, aimed);
                // The same destructor lowers the target's crowding, as the record gave it back.
                let human = !with_ai[usize::from(unit.owner)];
                self.crowding_lowered((&unit, human), aimed);
            }
        }
        assert!(failed, "only a failed or a dead unit's queue is cleared");
    }

    /// `player`'s war state (`+0xa28`): 0 with no contact, 1 with contact, 2 at war.
    pub fn war_state(&self, player: u8) -> u8 {
        let state = self.war(player).state;
        assert!(state <= AT_WAR, "three states");
        state
    }

    /// `player`'s war state and attack goal count.
    pub(crate) fn war(&self, player: u8) -> War {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let war = self.wars[usize::from(player)];
        assert!(war.state <= AT_WAR, "three states");
        war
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
    use crate::behavior::{Goal, Target};
    use std::vec::Vec;

    /// The count follows the attack goals of every player, a human's too, on anything but a herd
    /// animal: the first goal puts the owner at war, the last goal's end back to contact; a goal
    /// on an animal moves nothing. Contact comes from a self-found target of another player, and
    /// never undoes war.
    #[test]
    fn attack_goals_make_war_and_their_end_contact() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[3].family = 0x11;
        let mut world = fixture.world(3);
        let human = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let enemy = world.spawn(2, 1, 7.5, 5.5, None).unwrap();
        let other = world.spawn(2, 1, 5.5, 7.5, None).unwrap();
        let deer = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
        let at = |world: &crate::world::World<'_>, id| world.index_of(id).unwrap();
        let attack = |id| Goal { target: Target::Unit { id, tile: (7, 5) }, ..Goal::default() };
        let index = at(&world, human);
        world.push_goal(index, attack(deer), false);
        assert_eq!(world.war(1), super::War::default(), "hunting is not war");
        world.mark_contact(1, at(&world, deer));
        assert_eq!(world.war(1).state, super::NO_CONTACT, "the world's animal is no contact");
        world.push_goal(index, attack(enemy), false);
        assert_eq!((world.war(1).state, world.war(1).attack_goals), (2, 1), "made");
        world.push_goal(index, attack(other), true);
        assert_eq!(world.war(1).attack_goals, 2, "one behind the other");
        world.clear_goals(index);
        assert_eq!((world.war(1).state, world.war(1).attack_goals), (1, 0), "ended");
        world.set_war_state(1, 0);
        world.mark_contact(1, at(&world, enemy));
        assert_eq!(world.war(1).state, super::CONTACT, "met");
        world.set_war_state(1, 2);
        world.mark_contact(1, at(&world, enemy));
        assert_eq!(world.war(1).state, super::AT_WAR, "contact never undoes war");
        assert_eq!(world.war(2), super::War::default(), "the target's owner moves nothing");
    }

    /// A target replaced by its upgrade while a goal is held on it: the goal's end still takes
    /// it off the owner's count and brings the owner back to contact, as the original's goal
    /// reads the old unit it holds; a goal on an id never given out moves nothing (sea game 831).
    #[test]
    fn a_goal_on_a_replaced_target_still_ends() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let attacker = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let enemy = world.spawn(2, 1, 7.5, 5.5, None).unwrap();
        world.step();
        let index = world.index_of(attacker).unwrap();
        let attack = |id| Goal { target: Target::Unit { id, tile: (7, 5) }, ..Goal::default() };
        world.push_goal(index, attack(enemy), false);
        assert_eq!((world.war(1).state, world.war(1).attack_goals), (2, 1), "made");
        world.added.ticking = true;
        let target = world.index_of(enemy).unwrap();
        world.rebuild_as_new(target, 2, 1);
        assert!(world.index_of(enemy).is_none(), "the old id gone");
        assert_eq!(world.war(1).attack_goals, 1, "still held");
        world.clear_goals(index);
        assert_eq!((world.war(1).state, world.war(1).attack_goals), (1, 0), "ended");
        world.war_goal_on_replaced(1, 2 << 24 | 0x00ff_fffe, true);
        assert_eq!((world.war(1).state, world.war(1).attack_goals), (1, 0), "no such unit");
    }

    /// A shot launched at a unit replaced the same tick: its attack goal is made on the old unit
    /// all the same (0060ad45 asks the target's family alone), so the owner is at war, and the
    /// goal's end takes it off again.
    #[test]
    fn a_shot_at_a_unit_replaced_this_tick_makes_war() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[1];
        let mut world = fixture.world(3);
        let enemy = world.spawn(2, 1, 7.5, 5.5, None).unwrap();
        world.step();
        world.added.ticking = true;
        world.convert_units(2, 1, 5);
        assert!(world.index_of(enemy).is_none(), "the old id gone");
        assert_eq!(world.launch_goal(1, enemy), crate::shots::WAR_LAUNCHED, "counted");
        assert_eq!((world.war(1).state, world.war(1).attack_goals), (2, 1), "at war");
        world.war_goal_on_replaced(1, enemy, false);
        assert_eq!((world.war(1).state, world.war(1).attack_goals), (1, 0), "ended");
    }

    /// A computer's saved goal queue with an attack on a unit that is gone: `ResolveReferences`
    /// (005e6024) empties the whole queue, and the attack resolved beside the lost one lowers
    /// its target's crowding as it is destroyed (0060aee3), the war count having gone up and
    /// down again. With every target there, the queue stays and lowers nothing.
    #[test]
    fn an_emptied_saved_queue_lowers_the_crowding() {
        use scenario::persist::{Field, List, measure};
        use scenario::players_fields::{Goal, GoalBase, GoalFields, GoalQueue};
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let with_ai = core::array::from_fn(|player| player == 1);
        let attacker = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let enemy = world.spawn(2, 1, 7.5, 5.5, None).unwrap();
        let aimed = world.index_of(enemy).unwrap();
        let lost = 2 << 24 | 0x99;
        for (second, left) in [(lost, 1), (enemy, 2)] {
            world.unit_mut(aimed).crowding = 2;
            let goals = [enemy, second].map(|target| Goal {
                kind: 2,
                base: GoalBase::blank(),
                fields: GoalFields::AttackUnit { target, group: attacker, tile: [7, 5] },
            });
            let length: u32 = goals.iter().map(|goal| measure(goal).unwrap()).sum();
            let mut storage = std::vec![0u8; length as usize];
            let mut queue = GoalQueue::blank();
            queue.goals = List::encode(&goals, &mut storage).unwrap();
            world.wars[1] = super::War::default();
            world.resolve_attack_goals(&queue, &List::EMPTY, &with_ai);
            assert_eq!(world.unit(enemy).unwrap().crowding, left, "beside {second:08x}");
            assert_eq!(world.war(1).attack_goals, if second == lost { 0 } else { 2 });
        }
    }

    /// A computer's unit the load strands dies after its goals are resolved (00557585), before
    /// its player is seated in the port, so its attack goal ends with it as a computer's does:
    /// the target's crowding, back from its record, goes down by one, and the owner's attack
    /// goals are none again. A person's stranded unit leaves the crowding alone.
    #[test]
    fn a_stranded_unit_s_saved_attack_ends_with_it() {
        for (computer, left) in [(true, 1), (false, 2)] {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.players = 3;
            let mut world = fixture.world(3);
            let attacker = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let enemy = world.spawn(2, 1, 7.5, 5.5, None).unwrap();
            let index = world.index_of(attacker).unwrap();
            let aimed = world.index_of(enemy).unwrap();
            let target = Target::Unit { id: enemy, tile: (7, 5) };
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
            world.unit_mut(aimed).crowding = 2;
            world.wars[1] = super::War { state: super::AT_WAR, attack_goals: 1, ..world.wars[1] };
            assert!(world.strand_loaded(attacker, computer), "killed by the load");
            assert_eq!(world.unit(enemy).unwrap().crowding, left, "computer {computer}");
            assert_eq!((world.war(1).state, world.war(1).attack_goals), (super::CONTACT, 0));
        }
    }

    /// Every hit adds its damage to the owner's tally under the attacking player's number
    /// (`EEPlayer::OnUnitLost` 00557147, `+0xa70`): an enemy's, its own; only the enemy's hit
    /// at war puts the owner at war. The tallies survive a save and load.
    #[test]
    fn hits_tally_the_damage_by_attacking_player() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let target = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let enemy = world.spawn(2, 1, 7.5, 5.5, None).unwrap();
        let own = world.spawn(1, 1, 5.5, 7.5, None).unwrap();
        let index = world.index_of(target).unwrap();
        world.set_war_state(1, super::CONTACT);
        world.harm(index, 1, own);
        assert_eq!(world.war(1).state, super::CONTACT, "its own hit is no war");
        world.harm(index, 2, enemy);
        world.harm(index, 3, enemy);
        let tally = world.war(1).damage_by;
        assert_eq!((tally[1], tally[2]), (1, 5), "by the attacking player's number");
        assert_eq!(world.war(1).state, super::AT_WAR, "an enemy's hit is war");
        assert_eq!(world.war(2).damage_by, [0; crate::world::PLAYER_COUNT_MAX], "the owner's");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other = crate::world::tests::Fixture::new();
        other.players = 3;
        let mut loaded = other.world(3);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.war(1).damage_by, tally, "saved");
    }

    /// A save's two words give the state back, a count below 0 too; a state past war is refused.
    #[test]
    fn the_words_round_trip() {
        let war = super::War { state: 2, attack_goals: -3, ..super::War::default() };
        assert_eq!(super::War::from_words(war.words()), Some(war));
        assert_eq!(super::War::from_words([3, 0]), None, "no fourth state");
    }

    /// The count's edges, as 0060ad45 and 0060ae77 leave them: only a raise from exactly 0
    /// makes war, only a lowering that lands on exactly 0 makes contact, so a count taken below
    /// 0 by a goal that never raised it neither makes war on its way back up through 0 nor
    /// contact on its way down; the counts wrap rather than stop.
    #[test]
    fn only_zero_is_an_edge() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let target = world.spawn(1, 1, 7.5, 5.5, None).unwrap();
        let target = world.index_of(target).unwrap();
        world.war_goal_dropped(0, target);
        assert_eq!((world.war(0).state, world.war(0).attack_goals), (0, -1), "below 0");
        world.war_goal_made(0, target);
        assert_eq!((world.war(0).state, world.war(0).attack_goals), (0, 0), "no war from -1");
        world.war_goal_made(0, target);
        assert_eq!((world.war(0).state, world.war(0).attack_goals), (2, 1), "war from 0");
        world.war_goal_made(0, target);
        world.war_goal_dropped(0, target);
        assert_eq!(world.war(0).state, super::AT_WAR, "one goal left");
        world.war_goal_dropped(0, target);
        assert_eq!((world.war(0).state, world.war(0).attack_goals), (1, 0), "contact at 0");
        world.wars[1].attack_goals = i32::MAX;
        world.war_goal_made(1, target);
        assert_eq!(world.war(1).attack_goals, i32::MIN, "wraps");
    }

    /// Seeded orders, queued orders and clears over human and computer attackers, with an
    /// animal among the targets: each player's count is the attack goals alive (heads and queue)
    /// aimed at a target that is not a herd animal, its state at war whenever the count is
    /// above 0 and some goal was made, and the words of a save give every player's war back.
    #[test]
    fn the_count_is_the_goals_alive() {
        for seed in 0..10u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 90);
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.players = 3;
            fixture.classes[3].family = 0x11;
            let mut world = fixture.world(3);
            let attackers: Vec<(u8, u32)> = (0..4u32)
                .map(|n| {
                    let owner = 1 + (n % 2) as u8;
                    (owner, world.spawn(owner, 1, 4.5 + n as f32, 4.5, None).unwrap())
                })
                .collect();
            let targets: Vec<u32> = [(0, 1), (0, 1), (0, 3), (0, 3)]
                .iter()
                .enumerate()
                .map(|(n, (owner, class))| {
                    world.spawn(*owner, *class, 4.5 + n as f32, 9.5, None).unwrap()
                })
                .collect();
            let alive = |world: &crate::world::World<'_>, owner: u8| {
                let mut goals = 0i32;
                for (mine, id) in &attackers {
                    if *mine != owner {
                        continue;
                    }
                    let unit = world.unit(*id).unwrap();
                    let counted = |g: &Goal| {
                        matches!(g.target, Target::Unit { id, .. }
                            if world.unit(id).is_some_and(|t| world.class_of(t).family != 0x11))
                    };
                    goals += i32::from(counted(&unit.goal));
                    goals += world.goals_queued(unit).iter().filter(|g| counted(g)).count() as i32;
                }
                goals
            };
            for step in 0..60 {
                let (_, id) = attackers[rng.below(4) as usize];
                let index = world.index_of(id).unwrap();
                let target = targets[rng.below(4) as usize];
                let goal = if rng.below(4) == 0 {
                    Goal { target: Target::location(3, 3), ..Goal::default() }
                } else {
                    Goal { target: Target::Unit { id: target, tile: (5, 9) }, ..Goal::default() }
                };
                match rng.below(4) {
                    0 => {
                        world.give_order(index, goal, false);
                    }
                    1 => {
                        world.give_order(index, goal, true);
                    }
                    2 => world.push_goal(index, goal, rng.below(2) == 0),
                    _ => world.clear_goals(index),
                }
                for owner in 1..3u8 {
                    let war = world.war(owner);
                    assert_eq!(war.attack_goals, alive(&world, owner), "seed {seed} step {step}");
                    assert!(war.attack_goals == 0 || war.state == super::AT_WAR, "seed {seed}");
                }
            }
            for player in 0..3u8 {
                let war = world.war(player);
                assert_eq!(super::War::from_words(war.words()), Some(war));
            }
        }
    }
}

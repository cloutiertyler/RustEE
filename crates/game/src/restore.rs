//! The rest of a complex unit's saved record into a loaded unit (`EEComplexUnit::Restore`
//! 005e191d, `notes/scenario-players-format.md` 3, `notes/saved-games-format.md` 4).
//!
//! `crate::original` places each unit, then makes its current goal the port's order. The
//! original does not order anything: its loader reads every field of the record into the unit
//! and resolves the ids once every unit exists (`EEComplexUnit::ResolveReferences` 005e6024).
//! This module puts back what the port's unit keeps of the rest, after the orders, so the
//! file's word is the last:
//!
//! - references by id, which `ResolveReferences` looks up: the last attacker (`+0x1dc`), kept
//!   when the world holds that unit, living or lying dead (`LookUpObjectById_0053b889`);
//! - counters and timers: the kills (`+0x332`), the clock as it first stood a finished wonder
//!   (`+0x31c`), the hit-point regeneration countdown (`+0x290`, for a regenerating class or a
//!   building), a healer's search countdown (`+0x22c`), an airplane's flight time (`+0x28c`, a
//!   ratio of the stats' that `ConvertLoadedRatios` 005e5e7a turns back), a ship's water mode
//!   (`+0x2e0`);
//! - the path: the waypoints with the order code and arrival (`crate::restore_path`);
//! - the stance (`+0x208`) and the reload countdown (`+0x2a0`, milliseconds in the file, ticks
//!   in the port);
//! - flags: locked (`+0x33c`); a site's paid byte (`+0x338`, step 7); a gate's opening
//!   (`+0x228`), and a gate's or an airplane's action (the word `FUN_005efcf0` sets, step 3),
//!   any its script has;
//! - goal queue 0 behind its head (the port's `Unit::queued`, each goal as
//!   `crate::restore_goals` reads it), and whether the head is a player's (`EEUnitGoal+0x1c`);
//! - a head the orders could not give: a patrol, on the group `crate::restore_goals` makes
//!   from the owner's, or a cast;
//! - what a building was making (`+0x25c`, `+0x27c` and the vector `+0x4c`) and the weapon
//!   mount the next shot leaves from (`+0x2e8`, both `crate::restore_production`);
//! - a building's rally goals (goal queue 1: its location, attack, gather and build goals),
//!   and an airport's commands
//!   for the airplanes it launches (the first goal of goal queues 1 to 3);
//! - each queue's failure to resolve (`ResolveReferences` empties it, and idles the unit for
//!   queue 0).
//!
//! [`mismatches`] checks a world against a file field by field for every one of these.

use crate::behavior::{Goal, Target};
use crate::command::NO_TARGET;
use crate::goal_queues::{QUEUED_MAX, Spot, Standing};
use crate::rally::{Rallies, Rally};
use crate::restore_goals::{Groups, target_of};
use crate::units::Unit;
use crate::world::World;
use scenario::players::Links;
use scenario::players_fields::{self as fields, ComplexUnit, GoalFields};

/// What [`restore`] put back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    /// Complex units the world holds alive and whose records were applied.
    pub units: u32,
    /// Goals put behind a head, and those the port could not keep: a type it has no queued
    /// form for (a transport's) or a target the world lacks; the dropped by goal
    /// type.
    pub queued: u32,
    pub queued_dropped: u32,
    pub dropped_by_type: [u32; 16],
    /// Goals kept behind a head the unit does not hold: an unscripted unit's (the transports'),
    /// which follows orders and keeps no goal queue, or one whose head the orders could not
    /// give.
    pub unheaded: u32,
    /// The longest queue 0 behind a head.
    pub longest: u32,
    /// Heads the orders gave no form of, given here: patrols and casts.
    pub heads: u32,
    /// Units whose goal queue 0 failed to resolve, emptied and idle.
    pub failed: u32,
    /// Patrol groups made from the players' records.
    pub groups: u32,
    /// Units whose saved patrol goal did not resolve, and those given their town's patrol
    /// (`CreatePatrolGroupsForUnits_0055c631`, `crate::set_up`).
    pub unresolved_patrols: u32,
    pub town_patrols: u32,
    /// Buildings given their rally points back.
    pub rallies: u32,
    /// Airports given a command for the airplanes they launch.
    pub sorties: u32,
    /// Bodies given their death action (`crate::restore_state`).
    pub bodies: u32,
    /// Units given the file's path.
    pub paths: u32,
    /// Items put back in buildings' queues, and the waiting researches lost
    /// (`crate::restore_production`).
    pub produced: u32,
    pub researches_lost: u32,
}

/// Fields of the world that differ from what the file's records say, counted by field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mismatches {
    pub compared: u32,
    /// The first unit that differs in any field, by id; 0 when none does.
    pub first: u32,
    pub attacker: u32,
    pub kills: u32,
    pub wonder_since: u32,
    pub unpaid: u32,
    pub locked: u32,
    pub regeneration: u32,
    pub heal_search: u32,
    pub flight: u32,
    pub water_mode: u32,
    pub gate: u32,
    /// Gates and airplanes in another action than their record's, an airplane only while it
    /// holds no goal (one whose order resumes takes the order's action).
    pub action: u32,
    pub stance: u32,
    pub reload: u32,
    pub ammunition: u32,
    pub queued: u32,
    pub rallies: u32,
    pub sorties: u32,
    /// Units whose goal queue 0 failed to resolve but that hold a goal.
    pub failed: u32,
    pub path: u32,
    /// Units built or unbuilt otherwise than their construction byte (`+0x340`) says.
    pub foundation: u32,
    /// Units that go on from their record with another field or head goal than it holds
    /// (`crate::restore_state`).
    pub state: u32,
    pub head: u32,
    /// Buildings whose queue or timer is not their record's, or units firing from another mount
    /// next (`crate::restore_production`).
    pub production: u32,
}

impl Mismatches {
    /// Every field's count but `compared`.
    pub fn total(&self) -> u32 {
        let counts = [
            self.attacker,
            self.kills,
            self.wonder_since,
            self.unpaid,
            self.locked,
            self.regeneration,
            self.heal_search,
            self.flight,
            self.water_mode,
            self.gate,
            self.action,
            self.stance,
            self.reload,
            self.ammunition,
            self.queued,
            self.rallies,
            self.sorties,
            self.failed,
            self.path,
            self.foundation,
            self.production,
            self.state,
            self.head,
        ];
        let total = counts.iter().sum::<u32>();
        assert!(counts.iter().all(|c| *c <= self.compared), "a field per unit at most");
        assert!(total <= 23 * self.compared, "each field once a unit");
        total
    }
}

/// The longest regeneration countdown the port keeps (`REGENERATION_MILLISECONDS`).
const REGENERATION_MAX: i32 = 1000;

/// The set-up's `CreatePatrolGroupsForUnits_0055c631`, before the start (`crate::set_up`): the
/// units whose saved patrol goal did not resolve, in the order the records come, those whose
/// goal queue 0 failed idled (as `ResolveReferences` 005e6024 left them at the load) and then
/// given their town's patrol, each player's list from the back, the players in slot order. It
/// asks no player for an AI: every town's group was made as the file loaded (0055a48b). Returns
/// how many were given one.
#[inline(never)]
#[allow(clippy::large_stack_arrays, reason = "every unit there may be, once a load")]
pub(crate) fn patrols_at_set_up(
    world: &mut World<'_>,
    chunk: &[u8],
) -> Result<u32, scenario::Error> {
    let read = fields::read(chunk)?;
    // A unit's slot, with a bit on top for a queue that failed: a megabyte, which the main thread
    // of the game still spares under a load.
    let mut unresolved = [0u32; UNRESOLVED_MAX];
    let mut count = 0usize;
    for player in read.players.iter() {
        let groups = player.player.groups;
        for bucket in player.player.roster.buckets.iter() {
            for unit in bucket.iter() {
                let Some(saved) = unit.complex_unit else { continue };
                let Some(index) = live_index(world, unit.rts.unit_id) else { continue };
                if patrol_fails(world, &saved, &groups) {
                    // A file that names one unit over and over is refused.
                    let listed = unresolved.get_mut(count).ok_or(scenario::Error::TooLarge)?;
                    let failed = queue_fails(world, &saved, &groups);
                    *listed = index | if failed { QUEUE_FAILED } else { 0 };
                    count += 1;
                }
            }
        }
    }
    let mut given = 0u32;
    for owner in 0..world.player_count() {
        for listed in &unresolved[..count] {
            let index = listed & !QUEUE_FAILED;
            let own = world.units()[crate::map::index(index)].owner == owner;
            if own && listed & QUEUE_FAILED != 0 {
                idle(world, index);
            }
        }
        // The owner's list, from its back (`World::give_town_patrol`).
        for listed in unresolved[..count].iter().rev() {
            let index = listed & !QUEUE_FAILED;
            if world.units()[crate::map::index(index)].owner == owner {
                given += u32::from(world.give_town_patrol(index));
            }
        }
    }
    assert!(given as usize <= count, "a patrol a listed unit");
    assert!(count <= UNRESOLVED_MAX, "bounded");
    Ok(given)
}

/// Applies every complex unit's record in `chunk` (an unpacked players chunk) to the unit of
/// the same id in `world`, once every unit is placed and its order given.
/// The set-up comes after (`crate::original`), its orders over the records.
pub(crate) fn restore(world: &mut World<'_>, chunk: &[u8]) -> Result<Restored, scenario::Error> {
    let read = fields::read(chunk)?;
    let mut restored =
        Restored { groups: crate::restore_goals::make_groups(world, &read), ..Restored::default() };
    let mut waiting = Waiting::default();
    for player in read.players.iter() {
        let groups = player.player.groups;
        for bucket in player.player.roster.buckets.iter() {
            for unit in bucket.iter() {
                let Some(saved) = unit.complex_unit else { continue };
                if let Some(index) = world.index_of(unit.rts.unit_id) {
                    world.restore_kept(index, &saved);
                    world.restore_axes(index, &saved);
                }
                let Some(index) = live_index(world, unit.rts.unit_id) else {
                    restored.bodies += u32::from(body(world, unit.rts.unit_id, &saved));
                    if let Some(index) = world.index_of(unit.rts.unit_id) {
                        world.keep_file_axes(index, &saved.transformation);
                    }
                    continue;
                };
                // The players' lists of units whose patrol goal did not resolve (`+0x898`),
                // which the set-up gives their towns' patrols ([`patrols_at_set_up`]).
                restored.unresolved_patrols += u32::from(patrol_fails(world, &saved, &groups));
                if queue_fails(world, &saved, &groups) {
                    idle(world, index);
                    restored.failed += 1;
                } else if world.resumes(&world.units()[crate::map::index(index)]) {
                    restored.heads += u32::from(world.resume_goal_head(index, &saved, &groups));
                } else {
                    restored.heads += u32::from(resume_head(world, index, &saved, &groups));
                }
                restore_unit(world, index, &saved, &groups, (&mut waiting, &mut restored));
                world.keep_file_axes(index, &saved.transformation);
                restore_explorations(world, index, &saved, &groups);
                restored.units += 1;
            }
        }
    }
    crate::load_sets::restore(world, &read)?;
    assert!(restored.units <= world.unit_count, "each unit once");
    assert!(restored.rallies <= restored.units, "a building's points once");
    Ok(restored)
}

/// Gives the body with `id`, if the world holds one, its record's death action
/// (`World::restore_body`); true when it did.
fn body(world: &mut World<'_>, id: u32, saved: &ComplexUnit<'_>) -> bool {
    let found = world.index_of(id);
    let lies = |index: u32| {
        let unit = world.units()[crate::map::index(index)];
        !unit.alive && unit.corpse > 0
    };
    let Some(index) = found.filter(|index| lies(*index)) else { return false };
    world.restore_body(index, saved);
    world.restore_ruin_production(index, saved);
    assert!(!world.units()[crate::map::index(index)].alive, "still a body");
    assert!(index < world.unit_count, "a unit of the world");
    true
}

/// The fields of a unit's explore goals the orders do not give: the head's place, window and
/// modes, and every explore goal's tiles tried (`EEUGExplore::Restore` 0060f3fd), the head's and
/// then the waiting ones' in their order.
fn restore_explorations(
    world: &mut World<'_>,
    index: u32,
    saved: &ComplexUnit<'_>,
    groups: &Groups<'_>,
) {
    let unit = world.units()[crate::map::index(index)];
    let Some(queue) = saved.goal_queues.iter().next() else { return };
    let mut waiting = 0usize;
    for (at, goal) in queue.goals.iter().enumerate() {
        let GoalFields::Explore { points, .. } = goal.fields else { continue };
        let mut number = 0;
        let on_map = |t: &[i32; 2]| t.iter().all(|v| (0..512).contains(v));
        if at == 0 {
            let head = matches!(unit.goal.target, Target::Explore { .. });
            let target = target_of(world, &unit, &goal, Some(groups));
            let Some(target) = target.filter(|_| head) else { continue };
            world.unit_mut(index).goal.target = target;
        } else {
            let goals = world.goals_queued(&unit);
            let explores = |g: &Goal| matches!(g.target, Target::Explore { .. });
            let Some(found) = goals.iter().skip(waiting).position(explores) else { return };
            waiting += found + 1;
        }
        for [x, y] in points.iter().filter(on_map) {
            let tile = (u16::try_from(x).expect("on"), u16::try_from(y).expect("on"));
            number = world.mark_tried(number, tile);
        }
        let target = if at == 0 {
            &mut world.unit_mut(index).goal.target
        } else {
            &mut world.goals_queued_mut(index)[waiting - 1].target
        };
        if let Target::Explore { tried, .. } = target {
            *tried = number;
        }
    }
    assert!(waiting <= world.goals_queued(&unit).len(), "each waiting goal once");
}

/// Units the players' lists of unresolved patrols hold at most: every unit there may be, since
/// the original's vectors grow (`FUN_0055495e`).
const UNRESOLVED_MAX: usize = crate::units::UNIT_COUNT_MAX as usize;
/// The bit of a listed unit whose goal queue 0 failed, above any slot.
const QUEUE_FAILED: u32 = 1 << 31;
const _: () = assert!(UNRESOLVED_MAX < QUEUE_FAILED as usize);

/// Whether a patrol goal in any of the unit's goal queues fails to resolve
/// (`ResolveReferences` 005e6024: a goal of type 9 whose `RepairPointers`, 00615867, answers
/// 3 puts the unit on its owner's list, `FUN_0055495e`).
fn patrol_fails(world: &World<'_>, saved: &ComplexUnit<'_>, groups: &Groups<'_>) -> bool {
    let mut failed = false;
    for queue in saved.goal_queues.iter().take(4) {
        for goal in queue.goals.iter() {
            let patrol = matches!(goal.fields, GoalFields::Patrol { .. });
            failed |= patrol && crate::restore_goals::fails(world, &goal, groups);
        }
    }
    assert!(!failed || saved.goal_queues.iter().next().is_some(), "a failed goal is queued");
    failed
}

/// Whether a goal of goal queue 0 fails to resolve (`crate::restore_goals::fails`), which
/// empties the queue.
fn queue_fails(world: &World<'_>, saved: &ComplexUnit<'_>, groups: &Groups<'_>) -> bool {
    let failed = queue_k_fails(world, saved, groups, 0);
    assert!(!failed || saved.goal_queues.iter().next().is_some(), "a failure needs a queue");
    failed
}

/// Whether a goal of goal queue `k` fails to resolve: `ResolveReferences` (005e6024) walks
/// every queue of the unit (`u+0x94`, `0x28` bytes each) and empties each one in which a goal's
/// `RepairPointers` fails (`EEGoalQueueContainer::Clear_005f5ac9`); only queue 0's failure
/// also idles the unit.
fn queue_k_fails(
    world: &World<'_>,
    saved: &ComplexUnit<'_>,
    groups: &Groups<'_>,
    k: usize,
) -> bool {
    let Some(queue) = saved.goal_queues.iter().nth(k) else { return false };
    let failed = queue.goals.iter().any(|goal| crate::restore_goals::fails(world, &goal, groups));
    assert!(!failed || queue.goals.count() > 0, "a goal failed");
    assert!(k < 4, "a unit's four goal queues");
    failed
}

/// A unit whose goal queue 0 failed: the queue emptied, whatever the orders gave it, and a
/// scripted unit (class `+0x2c`) in Idle (`FUN_005efcf0(5000)`, which sets the action without
/// its entry) with physics action 3, standing (`+0x264`).
fn idle(world: &mut World<'_>, index: u32) {
    world.clear_goals(index);
    let unit = world.unit_mut(index);
    if unit.action != 0 {
        unit.action = crate::behavior::action::IDLE;
        unit.physics = crate::behavior::Physics::Stand;
    }
    let unit = world.units()[crate::map::index(index)];
    assert!(!unit.goal.is_some() && unit.queued.is_empty(), "the queue emptied");
    assert!(unit.action == 0 || unit.action == crate::behavior::action::IDLE, "idle");
}

/// The index of the living unit with `id`, if the world holds one.
fn live_index(world: &World<'_>, id: u32) -> Option<u32> {
    let index = world.index_of(id)?;
    let alive = world.units()[crate::map::index(index)].alive;
    assert!(index < world.unit_count, "a spawned unit");
    assert_eq!(world.units()[crate::map::index(index)].id, id, "the unit asked for");
    alive.then_some(index)
}

/// What the port's unit keeps of one record, derived from the file alone but for the world's
/// lookups (which ids live, the class's stats).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Expected {
    attacker: Option<u32>,
    kills: u16,
    wonder_since: u32,
    unpaid: bool,
    locked: bool,
    regeneration: Option<i32>,
    heal_search: Option<f32>,
    flight: Option<u32>,
    water_mode: Option<u8>,
    gate: Option<f32>,
    action: Option<u16>,
    stance: Option<Option<u8>>,
    reload: i32,
    ammunition: u32,
}

fn expected(world: &World<'_>, unit: &Unit, saved: &ComplexUnit<'_>) -> Expected {
    let class = *world.kind(unit.owner, unit.class);
    let words = &saved.words_210;
    // Only a complex unit is an attacker (005e6024's cast).
    let there = |id: u32| {
        let unit = world.unit(id).filter(|u| Links::names(id) && !u.deleted);
        unit.is_some_and(|u| crate::units::is_complex(world.class_of(u), u.class))
    };
    let attacker = Some(saved.attacker.word_1dc).filter(|id| there(*id) && *id != unit.id);
    let countdown = i32::from_ne_bytes(words[ComplexUnit::REGENERATION_AT].to_ne_bytes());
    // A building's counts down to its healing what it holds (`World::heal_occupants`).
    let regenerates = (class.hit_point_regeneration > 0 || crate::units::heals_occupants(&class))
        && (0..=REGENERATION_MAX).contains(&countdown);
    let search = f32::from_bits(words[ComplexUnit::HEAL_SEARCH_AT]);
    let heal_search = Some(search).filter(|s| s.is_finite() && *s >= 0.0);
    let flies = class.flight_milliseconds > 0;
    let ratio = f32::from_bits(words[ComplexUnit::FLIGHT_AT]);
    let flight = (flies && ratio.is_finite() && ratio >= 0.0)
        .then(|| crate::conversion::loaded_ratio(class.flight_milliseconds, ratio));
    let water = crate::collision::on_water(class.unit_class);
    let mode = u8::try_from(saved.words_13[1]).ok().filter(|m| {
        [crate::water::ANYWHERE, crate::water::OFF_SHORE, crate::water::OFF_COAST].contains(m)
    });
    let expected = Expected {
        attacker,
        kills: saved.motion.half,
        wonder_since: saved.word_13,
        // Only a site's byte is read: finishing sets it.
        unpaid: unit.foundation && saved.attacker.flag == 0,
        locked: saved.appearance.flags[1] != 0,
        regeneration: regenerates.then_some(countdown),
        heal_search,
        flight,
        water_mode: mode.filter(|_| water),
        gate: gate_of(world, unit, saved),
        action: action_of(world, unit, saved),
        stance: stance_of(world, unit, saved.motion.word_c),
        // The timer and the rounds are kept as the file has them (`EEComplexUnit::Restore`
        // reads both words whole; `crate::ammunition`).
        reload: i32::from_ne_bytes(words[ComplexUnit::RELOAD_AT].to_ne_bytes()),
        ammunition: words[ComplexUnit::AMMUNITION_AT],
    };
    assert!(expected.attacker != Some(unit.id), "no unit is its own attacker");
    assert!(expected.water_mode.is_none() || water, "only a class on water keeps a mode");
    expected
}

/// Where the unit stood as a trigger took it off the map (step 8's two floats, `+0xdc` and
/// `+0xe0`, `FUN_005e7b7d`; `crate::stood`), the unset mark for a point that is not finite
/// **[port: the original keeps any bits]**.
fn stood_of(saved: &ComplexUnit<'_>) -> crate::stood::Stood {
    let [x, y] = saved.appearance.floats;
    let stood = if x.is_finite() && y.is_finite() {
        crate::stood::Stood(x, y)
    } else {
        crate::stood::Stood::NONE
    };
    assert!(stood.0.is_finite() && stood.1.is_finite(), "a finite point or the mark");
    assert!(stood == crate::stood::Stood::NONE || stood.0 == x, "the file's own when finite");
    stood
}

/// The stances a load never gives back (`dbunitbehavior` positions Harass and Cautious), and the
/// one a unit takes when its class has none (Aggressive).
const STANCES_LOST: [u8; 2] = [3, 4];
const STANCE_LAST: u8 = 5;
const _: () = assert!(STANCES_LOST[0] < STANCES_LOST[1] && STANCES_LOST[1] < STANCE_LAST);

/// The stance `+0x208` (step 12, after the float `+0x214`) as the port keeps it: `None` for the
/// class's own (`unit_behavior`, which a unit takes when made), else the `dbunitbehavior`
/// position; `None` outside, in a world without stances (the unit then keeps its own).
///
/// ORIGINAL BUG: `Save` (005e6c29) writes any stance's position, but the end of
/// `ResolveReferences` (005e6024) clears positions 3 and 4, as it does a word that names no
/// stance, and gives the unit its class's (`class+0x414`), or position 5 when the class has
/// none. So a hard computer player's explorers, which take position 3 (0047b395), are back in
/// their class's stance once a saved game is loaded. The port's own saves keep every stance.
fn stance_of(world: &World<'_>, unit: &Unit, word: u32) -> Option<Option<u8>> {
    let stances = world.behaviors.map_or(0, |b| b.stances.len());
    let known = |position: &u8| usize::from(*position) < stances && *position != u8::MAX;
    if stances == 0 {
        return None;
    }
    let own = world.rules.classes[usize::from(unit.class)].unit_behavior;
    let kept = u8::try_from(word).ok().filter(|p| known(p) && !STANCES_LOST.contains(p));
    let position = kept.or_else(|| Some(STANCE_LAST).filter(|p| own < 0 && known(p)));
    let stance = position.filter(|p| i32::from(*p) != own);
    assert!(stance.is_none_or(|p| known(&p)), "a stance of the rules");
    assert!(stance.is_none_or(|p| !STANCES_LOST.contains(&p)), "no stance a load loses");
    Some(stance)
}

/// A gate's opening as its record has it (`+0x228`, 0.0 to 1.0); `None` for a unit that is not
/// a gate. A number no gate has is held to that range, and a broken one is shut.
fn gate_of(world: &World<'_>, unit: &Unit, saved: &ComplexUnit<'_>) -> Option<f32> {
    use crate::behavior::gates::{GATE_CLASS, OPEN};
    if world.class_of(unit).unit_class != GATE_CLASS {
        return None;
    }
    let open = saved.appearance.float;
    let held = if open.is_finite() && open > 0.0 { open.min(OPEN) } else { 0.0 };
    assert!((0.0..=OPEN).contains(&held), "between closed and open");
    assert!(open.is_finite() || held.to_bits() == 0, "a broken float is shut");
    Some(held)
}

/// The action (`+0x1dc`) a gate or an airplane takes back from its record: any its script has,
/// as `EEComplexUnit::Restore` (005e191d) puts the saved word back for every unit, whatever
/// the unit's first action was (`crate::behavior::World::initial_action`: Closed or Idle for a
/// gate's parts, Circle or Idle for an airplane). So a gate dying keeps Generic Death's action
/// (save 15 holds one) and an airplane its circling, landing or idling. Other units' actions
/// come from the orders their goals resume (`resume_head`). `None` for any other unit, and for
/// an action the script lacks, which keeps the one the load gave **[port: the original would
/// run a missing action as none]**.
fn action_of(world: &World<'_>, unit: &Unit, saved: &ComplexUnit<'_>) -> Option<u16> {
    let kind = world.class_of(unit).unit_class;
    let gate = kind == crate::behavior::gates::GATE_CLASS;
    let airplane = crate::physics::model(kind) == crate::physics::Model::Airplane;
    if !gate && !airplane {
        return None;
    }
    let action = u16::try_from(saved.word_1dc_before)
        .ok()
        .filter(|action| world.table(unit).is_some_and(|t| t.action(*action).is_some()));
    assert!(action.is_none_or(|a| a != 0), "a script's action has an id");
    assert!(!(gate && airplane), "a gate does not fly");
    action
}

/// The marks a record gives every unit back as they were: frozen (`+0x33b`), where it stood as
/// a trigger took it off the map (step 8's two floats), its computer player's hold (`+0x341`,
/// step 8's flag after them, `SetFlag341_005553de`) and an eagle's startle (`+0x344`, step
/// 12's second byte, `crate::herds`).
fn restore_marks(next: &mut Unit, saved: &ComplexUnit<'_>) {
    next.stood = stood_of(saved);
    (next.computer_hold, next.startled) =
        (saved.appearance.flag != 0, saved.motion.flags_a[1] != 0);
    // Frozen (`+0x33b`, step 6's first byte), for every unit, as the original reads it.
    next.frozen = saved.state.flags[0] != 0;
    assert_eq!(next.computer_hold, saved.appearance.flag != 0, "the hold as saved");
    assert_eq!(next.startled, saved.motion.flags_a[1] != 0, "the startle as saved");
}

fn restore_unit(
    world: &mut World<'_>,
    index: u32,
    saved: &ComplexUnit<'_>,
    groups: &Groups<'_>,
    (queued, done): (&mut Waiting, &mut Restored),
) {
    let unit = world.units()[crate::map::index(index)];
    let want = expected(world, &unit, saved);
    let mut next = unit;
    next.attacker = want.attacker;
    next.kills = want.kills;
    next.wonder_since = want.wonder_since;
    next.unpaid = want.unpaid;
    // Step 6's second flag is `+0x334`, whether it may be deleted (`crate::deletion`).
    next.undeletable = saved.state.flags[1] == 0;
    next.locked = want.locked;
    // Its third is `+0x335`: an airplane landing or bombing, and a unit a trigger froze, take no
    // commands.
    next.deaf = unit.hit_points >= 1 && saved.state.flags[2] == 0;
    restore_marks(&mut next, saved);
    if let Some(countdown) = want.regeneration {
        next.regeneration_milliseconds = countdown;
    }
    if let Some(search) = want.heal_search {
        next.heal_search = search;
    }
    if let Some(flight) = want.flight {
        next.flight_milliseconds = flight;
    }
    if let Some(mode) = want.water_mode {
        next.water_mode = mode;
    }
    if let Some(stance) = want.stance {
        next.stance = stance;
    }
    next.reload_milliseconds = want.reload;
    next.ammunition = want.ammunition;
    if let Some(open) = want.gate {
        next.gate_open = open;
    }
    let failed = queue_fails(world, saved, groups);
    // One whose goals failed stays in Idle.
    if let Some(action) = want.action.filter(|_| !failed) {
        next.action = action;
        let physics = saved.words_210[ComplexUnit::PHYSICS_AT];
        let building = crate::units::is_building(world.class_of(&unit));
        next.physics =
            crate::behavior::Physics::of_living(physics, building).unwrap_or(next.physics);
    }
    queued.count = 0;
    let dropped = if failed {
        0
    } else {
        queue_of(world, &unit, saved, groups, (queued, &mut done.dropped_by_type))
    };
    if let Some(first) = saved.goal_queues.iter().next() {
        done.longest = done.longest.max(first.goals.count().saturating_sub(1));
    }
    if let Some(head) = head_goal(saved) {
        if next.goal.is_some() {
            next.goal.player = head.base.flag_1c != 0;
        }
        // A gather head keeps the point its record holds (`+0x20..+0x28`, the first point
        // `EEUGGather::Restore` 00610679 reads), not the one the order made it with.
        if let (Target::Gather { .. }, Some(point)) = (next.goal.target, saved_spot(&head)) {
            next.spot = Some(point);
        }
    }
    if !next.goal.is_some() {
        done.unheaded += u32::try_from(queued.goals().len()).expect("a bounded queue");
    }
    if !next.goal.is_some() {
        queued.count = 0;
    }
    done.queued_dropped += dropped;
    let path = crate::restore_path::path_of(world, &unit, saved);
    if let Some(path) = path {
        crate::restore_path::apply(&mut next, &path);
        done.paths += 1;
    }
    if let Some(rallies) = rallies_of(world, &unit, saved, groups) {
        next.rally = rallies;
        done.rallies += 1;
    }
    if let Some(sorties) = sorties_of(world, &unit, saved, groups) {
        done.sorties += u32::from(sorties.iter().any(Goal::is_some));
        next.sorties = sorties;
        next.rally_timers = rally_timers_of(saved);
    }
    world.units[crate::map::index(index)] = next;
    if path.is_some() {
        crate::restore_path::restore_beyond(world, index, saved);
    }
    restore_launch_goals(world, index, saved, groups);
    restore_rally_tail(world, index, saved);
    // The file's queue replaces whatever the orders left behind the head ([`crate::load_room`]).
    world.goals_clear(index);
    let standing = queued.standing[..queued.count].iter().copied();
    for ((goal, spot), standing) in queued.goals().iter().zip(queued.spots()).zip(standing) {
        world.goal_push_back(index, *goal, spot.or_else(|| world.made_spot(goal)));
        let last = world.units()[crate::map::index(index)].queued.len();
        if let Some(standing) = standing {
            world.goal_stands(index, last - 1, Some(standing));
        }
        done.queued += 1;
    }
    if world.resumes(&world.units()[crate::map::index(index)]) {
        world.restore_state(index, saved, failed);
    } else {
        if world.tick() > 0 && !unit.held {
            // A unit no script drives (a missile under way) keeps its heading too.
            world.restore_heading(index, saved);
        }
        world.restore_motion(index, saved);
        world.restore_tilt(index, saved);
        world.restore_hover(index, saved);
        world.restore_read_heading(index, saved);
        world.restore_begun(index, saved.motion.flag_c != 0);
        // A scenario's citizen holds the place its record names too, idle or not.
        world.restore_place(index, saved.state.word_1f8);
        if world.held_in_play(&world.units()[crate::map::index(index)]) {
            world.restore_held(index, saved, failed);
        }
    }
    let given = world.restore_production(index, saved);
    done.produced += given.items;
    done.researches_lost += given.shut;
    // The file's stack is the path: a search or route the order asked for would lay another.
    if path.is_some() {
        world.remove_path_requests(unit.id);
        world.cancel_routes(unit.id);
    }
    assert_eq!(world.units()[crate::map::index(index)].id, unit.id, "the same unit");
    let placed = world.units()[crate::map::index(index)];
    assert!(placed.queued.is_empty() || placed.goal.is_some(), "nothing waits behind no head");
}

/// Gives a scripted unit left without a goal by the orders the head its record names, when that
/// is one no order makes (`crate::original` gives the rest): a patrol on its restored group,
/// which becomes current as a patrol goal does (`World::activate_patrol`), a cast
/// (`World::order_cast_goal`), or a build. A Construct order puts its site in the citizen's
/// build queue and sends it Idle to take it up later (`World::order_construct`), which loses the
/// goals behind it; the record's build goal is the head itself, with the work it has done
/// (`EEUGBuildRepair::Restore` 0060ca61: counted `+0x58`, smoothed `+0x59`, the first action's
/// hit points `+0x54`), so it heads the queue as BuildingInBuildQueue makes it, the site out of
/// the build queue, in MoveToRepairSite. True when it was given.
fn resume_head(
    world: &mut World<'_>,
    index: u32,
    saved: &ComplexUnit<'_>,
    groups: &Groups<'_>,
) -> bool {
    let unit = world.units()[crate::map::index(index)];
    let Some(head) = head_goal(saved) else { return false };
    let kinds = matches!(
        head.fields,
        GoalFields::Patrol { .. }
            | GoalFields::CastCalamity { .. }
            | GoalFields::BuildRepair { .. }
            | GoalFields::LoadTransport { .. }
    );
    if unit.goal.is_some() || unit.action == 0 {
        return false;
    }
    if matches!(unit.ferry, crate::transport::Ferry::Carried { .. }) {
        return resume_aboard(world, index, (saved, &head), groups);
    }
    if !kinds {
        return false;
    }
    let Some(target) = target_of(world, &unit, &head, Some(groups)) else { return false };
    let given = match target {
        Target::Patrol { .. } => {
            let goal = Goal { target, player: head.base.flag_1c != 0, attempts: 0 };
            world.push_goal(index, goal, false);
            let start = world.activate_patrol(index);
            world.enter(index, start);
            true
        }
        Target::Cast { target, x, y, power } => world.order_cast_goal(index, target, (x, y), power),
        Target::Build { site, repair, .. } => {
            let work = World::work_of(&head.fields);
            let class = world.unit(site).map_or(0, |s| s.class);
            let target = Target::Build { site, repair, work, class };
            world.remove_build(index, site);
            let goal = Goal { target, player: head.base.flag_1c != 0, attempts: 0 };
            world.push_goal(index, goal, false);
            world.enter(index, crate::behavior::citizen::MOVE_TO_REPAIR_SITE);
            true
        }
        // A passenger's load the Load or Garrison order refused heads the queue as the clone the
        // record holds, toward its rendezvous tile (`crate::boarding`).
        Target::Board { .. } => {
            let goal = Goal { target, player: head.base.flag_1c != 0, attempts: 0 };
            world.push_goal(index, goal, false);
            match world.activate_boarding(index) {
                Some(start) => {
                    world.enter(index, start);
                    true
                }
                None => {
                    world.clear_goals(index);
                    false
                }
            }
        }
        // A transport's own load, which no order gives (the Load order boards a passenger): the
        // goal heads its queue as `EEMLoadTransport::Execute` (004b9446) leaves it, the transport
        // in PrepareToMove, or PickedUpLoadableUnits when it cannot move. Its set is the
        // passengers bound for it (`crate::behavior::loads`).
        Target::Load { .. } => {
            let goal = Goal { target, player: head.base.flag_1c != 0, attempts: 0 };
            world.clear_builds(index);
            world.push_goal(index, goal, false);
            let mobile = world.kind(unit.owner, unit.class).maximum_velocity > 0.0;
            let start = if mobile {
                crate::behavior::action::PREPARE_TO_MOVE
            } else {
                crate::behavior::garrisons::container::PICKED_UP_LOADABLE_UNITS
            };
            world.enter(index, start);
            true
        }
        _ => unreachable!("a patrol's, a cast's, a build's or a load's target"),
    };
    assert!(!given || world.units()[crate::map::index(index)].goal.is_some(), "a head");
    assert!(world.units()[crate::map::index(index)].id == unit.id, "the same unit");
    given
}

/// `target` without the number an exploration keeps its tiles under, which is the world's and
/// not the file's.
fn numberless(target: Target) -> Target {
    let plain = match target {
        Target::Explore { x, y, window, modes, .. } => {
            Target::Explore { x, y, window, modes, tried: 0 }
        }
        other => other,
    };
    let explores = matches!(target, Target::Explore { .. });
    assert!(explores || plain == target, "only an exploration changes");
    assert!(!matches!(plain, Target::Explore { tried: 1.., .. }), "no number left");
    plain
}

/// Whether a unit that goes on from its record heads its queue with the record's head, or with
/// the first of its auto waypoints; a passenger's load, which becomes a walk, is not judged.
fn head_matches(
    world: &World<'_>,
    unit: &Unit,
    saved: &ComplexUnit<'_>,
    groups: &Groups<'_>,
) -> bool {
    let head = head_goal(saved).filter(|_| !queue_fails(world, saved, groups));
    let want = head.and_then(|head| world.begun_goal(unit, &head, groups));
    let walking = unit.chain.head(&unit.goal).is_some();
    let matches = match want.map(|goal| goal.target) {
        None | Some(Target::Board { .. }) => true,
        Some(Target::Location { x, y, .. }) if walking => {
            matches!(unit.goal.target, Target::Location { x: a, y: b, .. } if (a, b) == (x, y))
        }
        Some(target) => numberless(unit.goal.target) == numberless(target),
    };
    assert!(matches || want.is_some(), "only a head can differ");
    assert!(!walking || unit.chain.count > 0, "a chain walked");
    matches
}

/// Whether `unit` is a passenger of a game saved in play, an airplane inside its airport among
/// them: the goals of its record come back aboard (`resume_aboard`).
fn rides(world: &World<'_>, unit: &Unit) -> bool {
    let carried = matches!(unit.ferry, crate::transport::Ferry::Carried { .. });
    let rides = world.held_in_play(unit) && carried;
    assert!(!rides || unit.held, "a passenger is off the map");
    assert!(!rides || unit.alive, "a living passenger");
    rides
}

/// The head of a passenger aboard: the goal its record holds, as it is, with the progress it
/// had and the action it was saved in, neither activated nor entered (`EEComplexUnit::Restore`
/// 005e191d puts both back; its other words come after, `World::restore_held`).
/// A citizen with goals queued behind the load it has completed keeps that load at the head
/// (`World::idle_keeps_goals`); another passenger's is the goal that came up behind its load
/// as it boarded, and an airport's airplane's the order it waits to fly out on. True when it
/// was given.
fn resume_aboard(
    world: &mut World<'_>,
    index: u32,
    (saved, head): (&ComplexUnit<'_>, &fields::Goal<'_>),
    groups: &Groups<'_>,
) -> bool {
    let unit = world.units()[crate::map::index(index)];
    assert!(unit.held, "a passenger is off the map");
    let model = crate::physics::model(world.class_of(&unit).unit_class);
    if model == crate::physics::Model::Airplane {
        // An airport's airplane takes the order it waits to fly out on, not yet begun.
        let Some(target) = target_of(world, &unit, head, Some(groups)) else { return false };
        let goal = Goal { target, player: head.base.flag_1c != 0, attempts: 0 };
        world.push_goal(index, goal, false);
    } else {
        let Some(goal) = world.begun_goal(&unit, head, groups) else { return false };
        // Pushed as a new goal is, then marked routed (`+0x1d`) and stamped as the record has it.
        world.push_goal(index, Goal { attempts: 0, ..goal }, false);
        let aboard = world.unit_mut(index);
        (aboard.goal, aboard.goal_stamp) = (goal, head.base.word_c);
        if head.base.flag_1d != 0 {
            aboard.chain.routed = Some(crate::routes::route_key(&goal.target));
        }
    }
    let action = u16::try_from(saved.word_1dc_before)
        .ok()
        .filter(|action| world.table(&unit).is_some_and(|t| t.action(*action).is_some()));
    if let Some(action) = action {
        world.unit_mut(index).action = action;
    }
    let after = world.units()[crate::map::index(index)];
    assert!(after.goal.is_some() && after.held, "its goal kept aboard");
    assert_eq!(after.ferry, unit.ferry, "still aboard");
    true
}

/// The front of goal queue 0, the goal the unit pursues.
fn head_goal<'a>(saved: &ComplexUnit<'a>) -> Option<fields::Goal<'a>> {
    let queue = saved.goal_queues.iter().next()?;
    let head = queue.goals.iter().next();
    assert!(head.is_none() || queue.goals.count() > 0, "a head in a queue that holds goals");
    assert!(head.is_some() || queue.goals.count() == 0, "a queue that holds goals has a head");
    head
}

/// A gather goal's point as its record holds it (`+0x20..+0x28`, read by `GE3DPoint::Load`
/// into `+0x20` at 006106d4), when it is a point of the map; `None` for every other goal.
pub(crate) fn saved_spot(goal: &fields::Goal<'_>) -> Spot {
    let GoalFields::Gather { point_a, .. } = goal.fields else { return None };
    let on_map = point_a.iter().all(|v| v.is_finite()) && point_a[0] >= 0.0 && point_a[1] >= 0.0;
    let spot = on_map.then_some((point_a[0], point_a[1], point_a[2]));
    assert!(spot.is_none_or(|(x, y, _)| x >= 0.0 && y >= 0.0), "a point of the map");
    assert!(spot.is_none() || goal.kind == 6, "a gather goal's");
    spot
}

/// The standing point a saved goal begins with: a gather's as its record holds it (`+0x2c`,
/// `+0x30`), when it lies on the map; an attack's the map's origin, for its record has no point
/// and the goal a load makes starts with zeros (`EEUGAttackUnit` 00628755, `+0x20..+0x28`),
/// where one made in play starts on its target's tile (0060ad45). It stays so until its
/// GetDestination (0060af05) stores one, and the melee slide reads it (`crate::pair_rules`).
pub(crate) fn saved_standing(goal: &fields::Goal<'_>) -> Standing {
    let [x, y, _] = match goal.fields {
        GoalFields::Gather { point_b, .. } => point_b,
        GoalFields::AttackUnit { .. } => return Some((0.0, 0.0)),
        _ => return None,
    };
    let on_map = x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0;
    let standing = on_map.then_some((x, y));
    assert!(goal.kind == 6, "a gather goal's");
    assert!(standing.is_none_or(|(x, y)| x >= 0.0 && y >= 0.0), "a point of the map");
    standing
}

/// The goals a file's queue 0 keeps behind its head, nearest first: room for one, which the
/// units take in turn, since a queue may be long.
#[derive(Debug)]
struct Waiting {
    goals: [Goal; QUEUED_MAX],
    /// Each gather goal's point as its record holds it (`+0x20..+0x28`).
    spots: [Spot; QUEUED_MAX],
    /// The standing point each begins with ([`saved_standing`]).
    standing: [Standing; QUEUED_MAX],
    count: usize,
}

impl Default for Waiting {
    #[allow(clippy::large_stack_arrays, reason = "one queue's, for a whole load")]
    fn default() -> Waiting {
        Waiting {
            goals: [Goal::default(); QUEUED_MAX],
            spots: [None; QUEUED_MAX],
            standing: [None; QUEUED_MAX],
            count: 0,
        }
    }
}

impl Waiting {
    fn goals(&self) -> &[Goal] {
        let goals = &self.goals[..self.count];
        assert!(goals.len() <= QUEUED_MAX, "a bounded queue");
        assert!(goals.iter().all(Goal::is_some), "only goals wait");
        goals
    }

    fn spots(&self) -> &[Spot] {
        let spots = &self.spots[..self.count];
        assert_eq!(spots.len(), self.goals().len(), "a point beside each goal");
        assert!(spots.iter().all(|s| s.is_none_or(|(x, y, _)| x.is_finite() && y.is_finite())));
        spots
    }

    /// Puts `goal` last with its saved points; the load refused a longer queue ([`crate::load_room`]).
    fn push(&mut self, goal: Goal, (spot, standing): (Spot, Standing)) {
        assert!(goal.is_some(), "only a goal waits");
        assert!(self.count < QUEUED_MAX, "room for it");
        self.goals[self.count] = goal;
        self.spots[self.count] = spot;
        self.standing[self.count] = standing;
        self.count += 1;
    }
}

/// How many goals `ResolveReferences` (005e6024, its last loop) pops off the back of goal queue
/// 0, the head aside: when the last goal of the unit's last queue that holds any is an auto
/// waypoint (a location goal with `+0x32`, which only leads to the goal behind it), queue 0's
/// auto waypoints at its back lead nowhere and go, up to the first other goal. The port leaves
/// the head itself to its order **[port: no file holds such a queue]**.
fn leading_nowhere(saved: &ComplexUnit<'_>) -> u32 {
    let auto = |goal: &fields::Goal<'_>| match goal.fields {
        GoalFields::Location { flags, .. } => flags[1] != 0,
        _ => false,
    };
    let last = saved.goal_queues.iter().filter_map(|queue| queue.goals.iter().last()).last();
    if !last.is_some_and(|goal| auto(&goal)) {
        return 0;
    }
    let Some(first) = saved.goal_queues.iter().next() else { return 0 };
    let mut popped = 0u32;
    for goal in first.goals.iter().skip(1) {
        popped = if auto(&goal) { popped + 1 } else { 0 };
    }
    assert!(popped <= first.goals.count().saturating_sub(1), "behind the head");
    popped
}

/// The goals behind the head of goal queue 0 as the port keeps them, nearest first, into
/// `queue`; how many it could not keep.
fn queue_of(
    world: &World<'_>,
    unit: &Unit,
    saved: &ComplexUnit<'_>,
    groups: &Groups<'_>,
    (queue, by_type): (&mut Waiting, &mut [u32; 16]),
) -> u32 {
    queue.count = 0;
    let mut dropped = 0u32;
    let Some(first) = saved.goal_queues.iter().next() else { return 0 };
    let resumes = world.resumes(unit);
    let end = first.goals.count() - leading_nowhere(saved);
    let parts = if resumes {
        crate::restore_state::parts_of(saved)
    } else {
        crate::restore_state::Parts::default()
    };
    let waiting = (0u32..end).zip(first.goals.iter()).skip(1);
    for (at, goal) in waiting.filter(|(at, _)| parts.waits(*at)) {
        // A goal that waited part done keeps what it did in a game that goes on.
        let begun = resumes.then(|| world.begun_goal(unit, &goal, groups)).flatten();
        let target = if resumes {
            begun.map(|goal| goal.target)
        } else {
            target_of(world, unit, &goal, Some(groups))
        };
        // The first waypoint of an interrupted walk lies with the points of the gather it leads
        // to, which is the chain's order (`crate::goal_queues`).
        let ahead = parts.autos > 0 && parts.first == 1 && !parts.behind && at == 1;
        let leads_to = crate::map::index(parts.first + parts.autos);
        let order = if ahead { first.goals.iter().nth(leads_to) } else { None };
        let pointed = order.unwrap_or(goal);
        let spot = saved_spot(&pointed);
        let kept = target
            .map(|target| {
                let mut made = Goal { target, player: goal.base.flag_1c != 0, attempts: 0 };
                if resumes && goal.base.flag_1d != 0 {
                    made.mark_routed();
                }
                // An auto waypoint past the chain's own waits for its walk to be taken up
                // again (`crate::laid_waypoints`).
                let laid = at > 1 && at >= parts.first + parts.autos;
                let laid = resumes && laid && crate::restore_state::is_auto(&goal);
                if laid { made.as_auto() } else { made }
            })
            .map(|made| {
                let gather = ahead || matches!(made.target, Target::Gather { .. });
                queue.push(made, (spot.filter(|_| gather), saved_standing(&pointed)))
            });
        dropped += u32::from(kept.is_none());
        if target.is_none() {
            by_type[usize::from(goal.kind & 15)] += 1;
        }
    }
    assert!(queue.goals().len() <= QUEUED_MAX, "a bounded queue");
    assert!(dropped <= first.goals.count(), "each goal once");
    dropped
}

/// A building's rally goals: the goals of its goal queue 1 the port keeps as rally goals
/// (location, attack, gather, build and garrison goals, `crate::rally`), up to the first it does not
/// (`EEMSetRallyGoal::Execute` 004be00d); `None` for a unit that moves, or whose queue 1 is
/// empty, leads with another goal or failed to resolve. An airport has none either: its queues 1
/// to 3 are its commands ([`sorties_of`]), and a rally clicked on one that held both ended the
/// game (the oracle's game mixed 1202, loaded from NeoEE's save).
fn rallies_of(
    world: &World<'_>,
    unit: &Unit,
    saved: &ComplexUnit<'_>,
    groups: &Groups<'_>,
) -> Option<Rallies> {
    if world.kind(unit.owner, unit.class).maximum_velocity > 0.0 || world.class_of(unit).airport {
        return None;
    }
    if queue_k_fails(world, saved, groups, 1) {
        return None;
    }
    let queue = saved.goal_queues.iter().nth(1)?;
    let mut rallies = Rallies::default();
    for goal in queue.goals.iter().take(crate::units::RALLIES_MAX) {
        let Some(rally) = rally_of(world, unit, &goal) else { break };
        assert!(rallies.push(rally), "within the bound taken");
    }
    assert!(rallies.goals().len() <= crate::units::RALLIES_MAX, "a bounded rally");
    (!rallies.is_empty()).then_some(rallies)
}

/// The rally goal a building's saved goal is; `None` for a goal the port keeps as no rally. A
/// gather's tile is its point's, where its resource stood at the click (0060f6a4); an attack's
/// record has no point, so the goal is one a load made. A gather whose resource had left the
/// world as the game was saved names none (`EEUGGather::Save` 00611268 writes -1), loads without
/// failing (`RepairPointers` 00611117) and keeps its point.
pub(crate) fn rally_of(world: &World<'_>, unit: &Unit, goal: &fields::Goal<'_>) -> Option<Rally> {
    // A garrison building may rally into itself (004be00d's container branch comes before its
    // test for the building itself), and its container is found by its id as any other
    // (006139e8), so its trained citizens go on walking in after a load.
    if let GoalFields::LoadGarrison { container, words, .. } = goal.fields {
        if container.container == unit.id {
            return Some(garrison_rally(&container, words[0]));
        }
    }
    let rally = match target_of(world, unit, goal, None)? {
        Target::Location { x, y, point, .. } => Rally::Place { tile: (x, y), point },
        Target::Unit { id, tile } => Rally::Attack { target: id, tile, loaded: true },
        Target::Gather { resource: Some(resource), .. } => {
            let at = saved_spot(goal)
                .and_then(|(x, y, _)| crate::clicked_point::tile_of((x.to_bits(), y.to_bits())));
            at.map_or_else(|| world.rally_gather(resource), |tile| Rally::Gather { resource, tile })
        }
        Target::Gather { resource: None, .. } => {
            let (x, y, _) = saved_spot(goal)?;
            let tile = crate::clicked_point::tile_of((x.to_bits(), y.to_bits()))?;
            Rally::Gather { resource: NO_TARGET, tile }
        }
        // `RepairPointers` makes the point again from the site (0060cc3a).
        Target::Build { site, repair, .. } => world.rally_build(site, repair),
        Target::Board { garrison: true, .. } => {
            let GoalFields::LoadGarrison { container, words, .. } = goal.fields else {
                return None;
            };
            garrison_rally(&container, words[0])
        }
        _ => return None,
    };
    let there = |id| id == NO_TARGET || world.unit(id).is_some();
    assert!(rally.unit().is_none_or(there), "a unit of the world, or a gather's lost one");
    assert!(rally.unit().is_some() || rally.place().is_some(), "on a unit or a place");
    Some(rally)
}

/// The rally into the building a saved garrison goal names, at the goal's own point (0061382c
/// reads it after the reach): a new unit comes out toward it, a file of the port's from before
/// the point was written, which holds zeros, included, as NeoEE does with the same file.
/// Its `count` is the file's (`+0x6c`, 00614437); one below 0, which no goal has, is none.
fn garrison_rally(goal: &fields::ContainerGoal<'_>, count: i32) -> Rally {
    let [x, y, _] = goal.point;
    let on_map = [x, y].iter().all(|v| v.is_finite() && *v >= 0.0);
    let rally = Rally::Garrison {
        container: goal.container,
        at: on_map.then_some((x.to_bits(), y.to_bits())),
        lost: 0,
        count: u32::try_from(count).ok(),
    };
    assert_eq!(rally.unit(), Some(goal.container), "into the building named");
    assert!(rally.place().is_none(), "on a unit");
    rally
}

/// Gives building `index` the rally goals behind those its record holds (`rallies_of`), up to
/// the first the port keeps as no rally (`crate::queue_tails`).
pub(crate) fn restore_rally_tail(world: &mut World<'_>, index: u32, saved: &ComplexUnit<'_>) {
    let unit = world.units()[crate::map::index(index)];
    let held = unit.rally.goals().len();
    let Some(queue) = saved.goal_queues.iter().nth(1) else { return };
    if held < crate::units::RALLIES_MAX {
        return;
    }
    world.tail_clear(index, 1);
    for goal in queue.goals.iter().skip(held).take(crate::queue_tails::TAILS_MAX) {
        let Some(rally) = rally_of(world, &unit, &goal) else { break };
        world.tail_push(index, 1, world.rally_goal(rally));
    }
    let count = held + world.tail_goals(unit.id, 1).count();
    world.commands_loaded(index, 1, count);
    assert_eq!(held, crate::units::RALLIES_MAX, "a full rally first");
    assert_eq!(world.units()[crate::map::index(index)].id, unit.id, "the same unit");
}

/// The timers of an airport's goal queues 1 to 3 (`LoadGoalQueues_005f5bad`: the start, the
/// duration, whether it runs; `crate::rally_timers`).
fn rally_timers_of(
    saved: &ComplexUnit<'_>,
) -> [Option<crate::rally_timers::Timer>; crate::rally_timers::TIMERS] {
    let mut timers = [None; crate::rally_timers::TIMERS];
    for (timer, queue) in timers.iter_mut().zip(saved.goal_queues.iter().skip(1)) {
        *timer = (queue.flag != 0).then_some((queue.words[0], queue.words[1]));
    }
    assert!(timers.len() == 3, "fighters, bombers and the rest");
    assert!(saved.goal_queues.iter().nth(1).is_some() || timers[0].is_none(), "no queue, no timer");
    timers
}

/// The goals of the record's goal queue `k` (1 to 3) of a kind a command queue holds (a
/// location, an attack, an attack on the ground or an exploration), in order; none for a queue
/// that failed to resolve.
fn launch_goals<'a>(
    world: &'a World<'_>,
    unit: &'a Unit,
    saved: &ComplexUnit<'a>,
    groups: &'a Groups<'a>,
    k: usize,
) -> impl Iterator<Item = Goal> + 'a {
    assert!((1..=3).contains(&k), "a queue of commands");
    assert!(unit.alive, "a living unit's");
    let failed = queue_k_fails(world, saved, groups, k);
    let queue = saved.goal_queues.iter().nth(k).filter(|_| !failed);
    queue.into_iter().flat_map(|queue| queue.goals.iter()).filter_map(move |saved| {
        let target = target_of(world, unit, &saved, Some(groups))?;
        let kept = matches!(
            target,
            Target::Location { .. }
                | Target::Unit { .. }
                | Target::Ground { .. }
                | Target::Explore { .. }
        );
        kept.then_some(Goal { target, player: saved.base.flag_1c != 0, attempts: 0 })
    })
}

/// Gives unit `index` what its record's goal queues 1 to 3 hold behind the heads
/// [`sorties_of`] read (`crate::queue_tails`), and an airplane its whole queue 1 with its timer
/// (`crate::queue_one`; the container's `+0x1c`, `+0x20` and `+0x24`).
fn restore_launch_goals(
    world: &mut World<'_>,
    index: u32,
    saved: &ComplexUnit<'_>,
    groups: &Groups<'_>,
) {
    let unit = world.units()[crate::map::index(index)];
    let class = world.class_of(&unit);
    let (airport, airplane) = (class.airport, class.unit_class == crate::air_dispatch::AIRPLANE);
    if !airport && !airplane {
        return;
    }
    let queues = if airplane { 1..=1usize } else { 1..=3 };
    for k in queues {
        let queue = u8::try_from(k).expect("at most 3");
        world.tail_clear(index, queue);
        for at in 0..crate::queue_tails::TAILS_MAX {
            let goal = launch_goals(world, &unit, saved, groups, k).nth(at);
            let Some(goal) = goal else { break };
            if airplane && at == 0 {
                world.unit_mut(index).queue_one = goal;
            } else if at > 0 {
                world.tail_push(index, queue, goal);
            }
        }
        if airport {
            let head = world.units()[crate::map::index(index)].sorties[k - 1].is_some();
            let count = usize::from(head) + world.tail_goals(unit.id, queue).count();
            world.commands_loaded(index, queue, count);
        }
    }
    if airport {
        // When each queue's last goal was made (`crate::order_markers`); a command queue none of
        // whose goals the port keeps rings nothing, so it has no time.
        let mut made = [0; 4];
        for ((at, queue), number) in made.iter_mut().zip(saved.goal_queues.iter()).zip(0u8..) {
            if number == 0 || world.queue_back(index, number).is_some() {
                *at = queue.goals.iter().last().map_or(0, |goal| goal.base.word_10);
            }
        }
        world.unit_mut(index).goals_made = made;
    }
    if airplane && let Some(queue) = saved.goal_queues.iter().nth(1) {
        let timer = (queue.flag != 0).then_some((queue.words[0], queue.words[1]));
        world.unit_mut(index).queue_one_timer = timer;
    }
    assert_eq!(world.units()[crate::map::index(index)].id, unit.id, "the same unit");
    assert!(!(airport && airplane), "an airport does not fly");
}

/// An airport's commands for the airplanes it launches (`Unit::sorties`): the first goal of its
/// goal queues 1 to 3, for fighters, bombers and the rest (`EEMSetAirportCommand::Execute`
/// 004bd8c9 gives each an attack or a move), none for a queue that is empty or failed to
/// resolve; [`restore_launch_goals`] gives the rest. `None` for a unit that is not an airport.
fn sorties_of(
    world: &World<'_>,
    unit: &Unit,
    saved: &ComplexUnit<'_>,
    groups: &Groups<'_>,
) -> Option<[Goal; 3]> {
    if !world.class_of(unit).airport {
        return None;
    }
    let mut sorties = [Goal::default(); 3];
    for (k, sortie) in (1..4).zip(sorties.iter_mut()) {
        *sortie = launch_goals(world, unit, saved, groups, k).next().unwrap_or_default();
    }
    assert!(world.class_of(unit).airport, "an airport's commands");
    assert!(sorties.iter().all(|s| s.attempts == 0), "not yet tried");
    Some(sorties)
}

/// Compares every living complex unit of `world` with its record in `chunk` (the unpacked
/// players chunk it was loaded from) for each field [`restore`] puts back.
pub fn mismatches(world: &World<'_>, chunk: &[u8]) -> Result<Mismatches, scenario::Error> {
    let read = fields::read(chunk)?;
    let mut found = Mismatches::default();
    let mut waiting = Waiting::default();
    for player in read.players.iter() {
        let groups = player.player.groups;
        for bucket in player.player.roster.buckets.iter() {
            for record in bucket.iter() {
                let Some(saved) = record.complex_unit else { continue };
                let Some(index) = live_index(world, record.rts.unit_id) else { continue };
                let unit = &world.units()[crate::map::index(index)];
                compare(world, unit, &saved, &groups, (&mut waiting, &mut found));
            }
        }
    }
    assert!(found.compared <= world.unit_count, "each unit once");
    assert!(found.total() <= found.compared.saturating_mul(23), "a count per field");
    Ok(found)
}

fn compare(
    world: &World<'_>,
    unit: &Unit,
    saved: &ComplexUnit<'_>,
    groups: &Groups<'_>,
    (queue, found): (&mut Waiting, &mut Mismatches),
) {
    // One whose path search waited asked for it again, which may have moved it on already.
    if world.path_waited(unit, saved).is_some() {
        return;
    }
    let want = expected(world, unit, saved);
    let failed = queue_fails(world, saved, groups);
    let before = found.total();
    found.compared += 1;
    if world.resumes(unit) || world.held_in_play(unit) {
        let state = world.state_of(unit, saved);
        let state = if failed { state.idled() } else { state };
        found.state += u32::from(state != crate::restore_state::State::held(unit));
    }
    // Of the units held off the map only a passenger has its goals here (`resume_aboard`).
    if world.resumes(unit) || rides(world, unit) {
        found.head += u32::from(!head_matches(world, unit, saved, groups));
    }
    found.attacker += u32::from(unit.attacker != want.attacker);
    found.kills += u32::from(unit.kills != want.kills);
    found.wonder_since += u32::from(unit.wonder_since != want.wonder_since);
    found.unpaid += u32::from(unit.unpaid != want.unpaid);
    found.locked += u32::from(unit.locked != want.locked);
    found.regeneration +=
        u32::from(want.regeneration.is_some_and(|r| r != unit.regeneration_milliseconds));
    found.heal_search +=
        u32::from(want.heal_search.is_some_and(|s| s.to_bits() != unit.heal_search.to_bits()));
    found.flight += u32::from(want.flight.is_some_and(|f| f != unit.flight_milliseconds));
    found.water_mode += u32::from(want.water_mode.is_some_and(|m| m != unit.water_mode));
    found.gate +=
        u32::from(want.gate.is_some_and(|open| open.to_bits() != unit.gate_open.to_bits()));
    let ordered = unit.goal.is_some() && want.gate.is_none();
    found.action += u32::from(want.action.is_some_and(|a| a != unit.action && !ordered && !failed));
    found.stance += u32::from(want.stance.is_some_and(|s| s != unit.stance));
    found.reload += u32::from(want.reload != unit.reload_milliseconds);
    found.ammunition += u32::from(want.ammunition != unit.ammunition);
    // The construction byte is step 6's last flag (`ComplexState::flags`).
    found.foundation += u32::from(unit.foundation != (saved.state.flags[7] == 0));
    let production = world.production_of(world.class_of(unit).unit_class, saved, &mut |_| {});
    let made = production.items() == world.queue(unit);
    let timer = production.milliseconds == unit.production_milliseconds;
    let mount = world.mount_of(unit, saved) == unit.weapon_mount;
    found.production += u32::from(!(made && timer && mount));
    queue_of(world, unit, saved, groups, (queue, &mut [0; 16]));
    let kept = unit.goal.is_some() && !failed;
    let queued = if kept { queue.goals() } else { &[] };
    let held = world
        .goals_queued(unit)
        .iter()
        .map(|goal| Goal { target: numberless(goal.target), ..*goal });
    found.queued += u32::from(!queued.iter().copied().eq(held));
    // A unit whose queue failed holds a goal only when the set-up gave it its town's patrol
    // (`CreatePatrolGroupsForUnits_0055c631`).
    let town_patrol = matches!(unit.goal.target,
        Target::Patrol { group, .. } if world.patrols[usize::from(group)].town);
    found.failed += u32::from(failed && unit.goal.is_some() && !town_patrol);
    let path = crate::restore_path::path_of(world, unit, saved);
    found.path += u32::from(path.is_some_and(|p| !crate::restore_path::matches(unit, &p)));
    let rallies = rallies_of(world, unit, saved, groups);
    let sorties = sorties_of(world, unit, saved, groups);
    let timers = rally_timers_of(saved);
    let held = |s: [Goal; 3]| s == unit.sorties && timers == unit.rally_timers;
    found.sorties += u32::from(sorties.is_some_and(|s| !held(s)));
    found.rallies += u32::from(rallies.is_some_and(|r| unit.rally != r));
    if found.first == 0 && found.total() > before {
        found.first = unit.id;
    }
    assert!(found.compared > 0, "a unit compared");
    assert!(found.total() - before <= 21, "a unit differs in each field once at most");
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::behavior::gates::gate;
    use crate::behavior::gates::tests::{SCRIPT, gate_at, with_gate_script};
    use scenario::persist::Field;
    use scenario::players_fields::ComplexUnit;
    use std::vec::Vec;

    /// What an airport's record holds in goal queue 1 comes back as its command for its fighters
    /// alone, and the same record on another building as its rally alone.
    #[test]
    fn an_airports_commands_are_no_rally() {
        use scenario::persist::{List, measure};
        use scenario::players_fields::{Goal, GoalBase, GoalFields, GoalQueue};
        for airport in [false, true] {
            let mut fixture = crate::world::tests::Fixture::new();
            let hall = &mut fixture.classes[4];
            (hall.maximum_velocity, hall.unit_class, hall.airport) = (0.0, 2, airport);
            let mut world = fixture.world(3);
            let id = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let point = [8.5, 6.5, 0.0];
            let fields = GoalFields::Location { point, flag: 1, float: 0.0, flags: [0; 3] };
            let goals = [Goal { kind: 1, base: GoalBase::blank(), fields }];
            let mut storage = [0u8; 128];
            let length = crate::map::index(measure(&goals[0]).unwrap());
            let mut queues = [GoalQueue::blank(); 4];
            queues[1].goals = List::encode(&goals, &mut storage[..length]).unwrap();
            let mut storage = [0u8; 256];
            let length = crate::map::index(queues.iter().map(|q| measure(q).unwrap()).sum());
            let mut saved = ComplexUnit::blank();
            saved.goal_queues = List::encode(&queues, &mut storage[..length]).unwrap();
            let unit = *world.unit(id).unwrap();
            let rally = super::rallies_of(&world, &unit, &saved, &List::EMPTY);
            let sorties = super::sorties_of(&world, &unit, &saved, &List::EMPTY);
            assert_eq!(rally.is_some(), !airport, "a rally, airport {airport}");
            assert_eq!(sorties.is_some_and(|s| s[0].is_some()), airport, "a command");
        }
    }

    /// Checks that a gate takes back whatever action its record holds when its script has it
    /// (`EEComplexUnit::Restore` restores `+0x1dc` for every unit): one of the gate's four, and
    /// Generic Death's Dying, which the game's gate script includes; an action the script
    /// lacks gives none.
    #[test]
    fn a_gate_takes_back_any_action_its_script_has() {
        let death = b" Dying { DyingAnimationFinished true(Closed) } ";
        let script: Vec<u8> = SCRIPT.iter().chain(death.iter()).copied().collect();
        let dying = tai::names::action(b"Dying");
        assert_eq!(dying, 6000, "Generic Death's first action");
        with_gate_script(&script, |world| {
            let parts = gate_at(world, 1, (6, 5));
            let head = world.index_of(parts[2]).unwrap();
            let unit = world.units()[crate::map::index(head)];
            let mut saved = ComplexUnit::blank();
            for (word, want) in
                [(u32::from(gate::OPENING), Some(gate::OPENING)), (6000, Some(dying)), (6100, None)]
            {
                saved.word_1dc_before = word;
                let action = super::action_of(world, &unit, &saved);
                assert_eq!(action, want, "word {word}");
            }
        });
    }

    /// Auto waypoints at the back of goal queue 0 are popped when the last queue's last goal is
    /// one, up to the first other goal; a goal of another queue after them keeps them.
    #[test]
    fn auto_waypoints_that_lead_nowhere_are_popped() {
        use scenario::persist::{List, measure};
        use scenario::players_fields::{Goal, GoalFields, GoalQueue};
        let walk = |auto: u8| {
            let mut goal = Goal::blank();
            goal.kind = 1;
            goal.fields = GoalFields::Location {
                point: [3.5, 3.5, 0.0],
                flag: 0,
                float: 0.0,
                flags: [0, auto, 0],
            };
            goal
        };
        for (autos, second, want) in [
            (&[0u8, 1, 0, 1, 1][..], None, 2),
            (&[1, 1, 1], None, 2),
            (&[0, 1, 0], None, 0),
            (&[0, 1, 1], Some(0), 0),
            (&[], None, 0),
        ] {
            let goals: Vec<Goal<'_>> = autos.iter().map(|auto| walk(*auto)).collect();
            let other: Vec<Goal<'_>> = second.iter().map(|auto| walk(*auto)).collect();
            let size =
                |goals: &[Goal<'_>]| goals.iter().map(|g| measure(g).unwrap() as usize).sum();
            let (mut a, mut b) = (std::vec![0u8; size(&goals)], std::vec![0u8; size(&other)]);
            let mut queues = [GoalQueue::blank(), GoalQueue::blank()];
            queues[0].goals = List::encode(&goals, &mut a).unwrap();
            queues[1].goals = List::encode(&other, &mut b).unwrap();
            let mut bytes =
                std::vec![0u8; queues.iter().map(|q| measure(q).unwrap() as usize).sum::<usize>()];
            let mut saved = ComplexUnit::blank();
            saved.goal_queues = List::encode(&queues, &mut bytes).unwrap();
            assert_eq!(super::leading_nowhere(&saved), want, "{autos:?}");
        }
    }

    /// Checks that an airplane takes back the action its record holds when its script has it,
    /// whatever its first action, and that a unit neither a gate nor an airplane takes
    /// none from its record: its goal's order gives it.
    #[test]
    fn an_airplane_takes_back_its_saved_action() {
        use crate::behavior::aircraft::flight;
        crate::behavior::aircraft::tests::with_airfield(|world| {
            let plane = world.spawn(1, 5, 2.5, 8.5, None).unwrap();
            let fighter = world.spawn(1, 1, 4.5, 8.5, None).unwrap();
            let plane = world.units()[crate::map::index(world.index_of(plane).unwrap())];
            let fighter = world.units()[crate::map::index(world.index_of(fighter).unwrap())];
            assert_eq!(plane.action, world.initial_action(&plane), "in its first action");
            let mut saved = ComplexUnit::blank();
            saved.word_1dc_before = u32::from(flight::HOLDING_PATTERN);
            assert_eq!(super::action_of(world, &plane, &saved), Some(flight::HOLDING_PATTERN));
            assert_eq!(super::action_of(world, &fighter, &saved), None, "not an airplane");
            saved.word_1dc_before = 6100;
            assert_eq!(super::action_of(world, &plane, &saved), None, "not in its script");
        });
    }
    /// Checks that a record's `+0x341` (step 8's flag after its two floats, the computer
    /// player's hold) and `+0x344` (step 12's second byte, an eagle startled from a forest)
    /// come back as the unit's, set and then clear (`EEComplexUnit::Restore` 005e191d reads
    /// both straight into the unit).
    #[test]
    fn a_unit_takes_back_its_hold_and_its_startle() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        for set in [true, false] {
            let mut saved = ComplexUnit::blank();
            saved.appearance.flag = u8::from(set);
            saved.motion.flags_a = [u8::from(!set), u8::from(set)];
            let mut done = super::Restored::default();
            let groups = scenario::persist::List::EMPTY;
            let room = &mut super::Waiting::default();
            super::restore_unit(&mut world, index, &saved, &groups, (room, &mut done));
            let unit = world.units()[crate::map::index(index)];
            assert_eq!((unit.computer_hold, unit.startled), (set, set), "as saved");
        }
    }

    /// Checks what `ResolveReferences` (005e6024) makes of a record's stance: each comes back as
    /// saved but positions 3 and 4 and a word that names none, which give the class's own, or
    /// position 5 for a class without one. Each unit first holds another stance, so that keeping
    /// it shows.
    #[test]
    fn a_load_gives_back_every_stance_but_two() {
        use crate::behavior::{Behaviors, Stance};
        const OWN: u8 = 1;
        let stances = [Stance::default(); 8];
        for own in [i32::from(OWN), -1] {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.classes[1].unit_behavior = own;
            let mut world = fixture.world(1);
            world.set_behaviors(Behaviors { tables: &[], stances: &stances });
            let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let lost = if own < 0 { Some(5) } else { None };
            for word in 0..=8u32 {
                world.unit_mut(index).stance = Some(7);
                let mut saved = ComplexUnit::blank();
                saved.motion.word_c = word;
                let mut done = super::Restored::default();
                let groups = scenario::persist::List::EMPTY;
                let room = &mut super::Waiting::default();
                super::restore_unit(&mut world, index, &saved, &groups, (room, &mut done));
                let want = match word {
                    3 | 4 | 8 => lost,
                    kept => u8::try_from(kept).ok().filter(|p| i32::from(*p) != own),
                };
                let stance = world.units()[crate::map::index(index)].stance;
                assert_eq!(stance, want, "saved {word}, the class's {own}");
            }
        }
    }

    /// A soldier aboard a transport of a game saved in play takes back its countdowns (the target
    /// scan `+0x2ac`, the action timer `+0x2b8`) and its lane, as one on the map does: `Restore`
    /// (005e191d) reads the words of every unit. Until it has them the save check finds it out.
    #[test]
    fn a_passenger_takes_back_its_countdowns() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut transport = fixture.classes[1];
        transport.transport_capacity = 2;
        fixture.classes.push(transport);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(3);
        let ship = world.spawn(1, class, 5.5, 5.5, None).unwrap();
        let rider = world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        world.step();
        let (host, index) = (world.index_of(ship).unwrap(), world.index_of(rider).unwrap());
        world.board(index, host);
        let aboard = world.unit_mut(index);
        aboard.action = crate::behavior::action::IDLE;
        (aboard.scan_milliseconds, aboard.timer_milliseconds, aboard.lane) = (0, 0, 0);
        let mut saved = ComplexUnit::blank();
        saved.words_210[ComplexUnit::SCAN_AT] = 340;
        saved.words_210[ComplexUnit::ACTION_TIMER_AT] = 120;
        saved.words_13[0] = 3;
        let groups = scenario::persist::List::EMPTY;
        let room = &mut super::Waiting::default();
        for (restored, lost) in [(false, 1), (true, 0)] {
            if restored {
                let mut done = super::Restored::default();
                super::restore_unit(&mut world, index, &saved, &groups, (&mut *room, &mut done));
            }
            let unit = *world.unit(rider).unwrap();
            let mut found = super::Mismatches::default();
            super::compare(&world, &unit, &saved, &groups, (&mut *room, &mut found));
            assert_eq!(found.state, lost, "restored {restored}");
        }
        let unit = *world.unit(rider).unwrap();
        assert_eq!((unit.scan_milliseconds, unit.timer_milliseconds, unit.lane), (340, 120, 3));
        assert_eq!(unit.ferry, crate::transport::Ferry::Carried { transport: ship });
        assert!(unit.held, "still aboard");
    }

    /// The save check sees that a unit off the map lost its order, a soldier aboard a ship or an
    /// airplane inside its airport alike, and is content once it has it back: a file holds the
    /// goal queues of every unit (`Save` 005e6c29, `Restore` 005e191d).
    #[test]
    fn a_lost_order_of_a_unit_off_the_map_is_seen() {
        use scenario::persist::List;
        use scenario::players_fields as fields;
        for class in [None, Some(crate::air_dispatch::AIRPLANE)] {
            let mut fixture = crate::world::tests::Fixture::new();
            if let Some(class) = class {
                fixture.classes[1].unit_class = class;
            }
            let mut world = fixture.world(3);
            let holder = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let rider = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
            world.step();
            let index = world.index_of(rider).unwrap();
            let aboard = world.unit_mut(index);
            (aboard.held, aboard.action) = (true, crate::behavior::action::IDLE);
            aboard.ferry = crate::transport::Ferry::Carried { transport: holder };
            let place = fields::GoalFields::Location {
                point: [3.5, 4.5, 0.0],
                flag: 1,
                float: 0.0,
                flags: [0; 3],
            };
            let mut base = fields::Goal::blank().base;
            base.flag_1c = 1;
            let goals = [fields::Goal { kind: place.kind(), base, fields: place }];
            let (mut goal_room, mut queue_room) = ([0u8; 128], [0u8; 256]);
            let length = scenario::persist::measure(&goals[0]).unwrap();
            let goals = List::encode(&goals, &mut goal_room[..crate::map::index(length)]).unwrap();
            let queue = fields::GoalQueue { goals, ..fields::GoalQueue::blank() };
            let length = scenario::persist::measure(&queue).unwrap();
            let queues = &mut queue_room[..crate::map::index(length)];
            let mut saved = ComplexUnit::blank();
            saved.word_1dc_before = u32::from(crate::behavior::action::IDLE);
            saved.goal_queues = List::encode(&[queue], queues).unwrap();
            let room = &mut super::Waiting::default();
            for (restored, lost) in [(false, 1), (true, 0)] {
                if restored {
                    let head = super::head_goal(&saved).unwrap();
                    assert!(super::resume_aboard(&mut world, index, (&saved, &head), &List::EMPTY));
                }
                let unit = *world.unit(rider).unwrap();
                let mut found = super::Mismatches::default();
                super::compare(&world, &unit, &saved, &List::EMPTY, (&mut *room, &mut found));
                assert_eq!(found.head, lost, "restored {restored}, class {class:?}");
            }
        }
    }
}

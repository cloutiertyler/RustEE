//! The computer players' defense commander (`EECPDefenseCommander`, 00476428;
//! `notes/computer_players.md` 5.4): every 8 s until activity 6 is on, then at the soonest
//! aid package re-send, at most every 30 s (`aid`). Each update refreshes the files, walks the
//! packages and gives aid to an ally (`aid`); when the replenish timer is due, one draw against
//! the town guard percentage (attribute 90) chooses between a raid on a random hostile player
//! and defending the most threatened town.
//!
//! Simplifications, each a stand-in until its part is ported: towns are rebuilt when wanted
//! (`towns`); the threat is the hostile armies' strength within the difficulty's radius of it
//! (`intelligence`). The town guard (`DefendTown` 004746ad, `aid::defend_town`) and a raid make
//! their groups as the original does (`CreateGroupFromStrategy`, `computer::attack_group`).

use super::{Computer, Computers};
use crate::world::World;

/// How often the commander looks, in milliseconds (`FUN_00476428` re-arms 8 s).
const LOOK_MS: u32 = 8000;
const _: () = assert!(LOOK_MS > 0);
/// The water tiles a map needs for the naval top-up (`ReplenishShips`: `0x32 < DAT_00917ce4`).
const SHIP_WATER_MIN: u32 = 50;
/// Units one kill list holds (port-only bound; the original's map grows).
const KILLS_MAX: usize = 8192;
/// The kill screen's scores (`EEAIFOUnitsToKillScoringBase` slot 1, 0042ce80, [`kill_score`]).
const SCORE_IDLE: u32 = 0x2756;
const SCORE_BUSY: u32 = 10_000;
const SCORE_BUILDER: u32 = 0x26de;
const SCORE_WAITING: u32 = 0x274c;
/// What a gatherer's score gains by its resource's kind (`+0x38`): food, wood, stone, gold, iron.
const SCORE_RESOURCES: [u32; 7] = [0, 0, 10, 40, 30, 15, 20];
/// The action that scores [`SCORE_WAITING`] under a gather goal (`0xfba`, WaitForOpenPosition).
const WAITING: u16 = 0xfba;
/// The unit classes whose units carry the citizen flag `u+0x347`: Citizens and fishing boats.
const CITIZEN_UNIT_CLASSES: [i32; 2] = [6, 22];
const _: () = assert!(SCORE_IDLE > SCORE_BUSY && KILLS_MAX > 0);

/// The population of the player's fighting units, held or to come, as the unit manager counts
/// it for the military room (`CountMilitaryUnits` 0048f84e: the screen
/// `EECPUGatherMilitaryUnitsCount` built by 0042dd51 with `+0xc` and `+0xd` set, `+0xe` clear
/// and `+0x14` set, its vtable 00826430, passed to `GatherUnits` 0048f18f; the two sums
/// added). Each method takes only a fighting class (`IsCombatUnitClass_00470823`,
/// [`super::respond::combat_class`]) and, with `+0x14`, weighs by its population (class slot
/// 27, `+0x558`):
/// - each record of the manager's map, its size (0042de19, into `+4`);
/// - each request of the request lists, its count (0042dd83, into `+8`);
/// - each of the player's buildings' item in production and waiting items, one each (0042dd83).
///
/// As for [`gathered_citizens`], the port's request lists are one list and a building's item in
/// production is the front of its queue.
fn military_units(world: &World<'_>, computer: &Computer) -> u32 {
    let player = computer.player;
    let weight = |class: u16| match world.class(class) {
        Some(c) if super::respond::combat_class(c, class) => world.kind(player, class).population,
        _ => 0,
    };
    assert!(player != 0, "the world has no army");
    gathered(world, computer, weight)
}

/// `GatherUnits` (0048f18f) with a screen taking the manager's map (`+0xc`) and the requests and
/// production (`+0xd`), not the units one by one (`+0xe`), each weighed by `weight` of its class:
/// the records' sizes (`+4`), then each request's count and each item in production or waiting
/// (`+8`).
pub(super) fn held_and_coming(
    world: &World<'_>,
    computer: &Computer,
    weight: impl Fn(u16) -> u32,
) -> (u32, u32) {
    let player = computer.player;
    let mut held = 0u32;
    for index in 0..world.rules.classes.len() {
        let class = u16::try_from(index).expect("a bounded table");
        let size = world.record_size(player, class);
        if size > 0 {
            held = held.saturating_add(size.saturating_mul(weight(class)));
        }
    }
    let requested: u32 = computer.requests[..usize::from(computer.request_count)]
        .iter()
        .filter(|r| !r.building && walked(world, computer.player, r.class))
        .map(|r| u32::from(r.count).saturating_mul(weight(r.class)))
        .fold(0, u32::saturating_add);
    let mut training = 0u32;
    for item in world.items_coming(player) {
        if let crate::units::Item::Unit(class) = item {
            training = training.saturating_add(weight(class));
        }
    }
    assert!(usize::from(computer.request_count) <= super::REQUESTS_MAX, "a bounded list");
    assert!(u16::try_from(world.rules.classes.len()).is_ok(), "classes by u16");
    (held, requested.saturating_add(training))
}

/// The two sums of [`held_and_coming`] together.
pub(super) fn gathered(world: &World<'_>, computer: &Computer, weight: impl Fn(u16) -> u32) -> u32 {
    let (held, coming) = held_and_coming(world, computer, weight);
    let count = held.saturating_add(coming);
    assert!(count >= held, "both sums");
    assert!(count >= coming, "both sums");
    count
}

/// Whether `GatherUnits` (0048f18f) meets `player`'s requests for `class`. A request is filed in
/// the list of its class's tech epoch (0048fb70), and the walk (0048f213 to 0048f294) takes only
/// the lists from the tree's starting epoch (`+0x4e8`) to its highest (`+0x4ec`): in a game that
/// starts late, what is asked for of an earlier epoch is in no count, though it is trained all
/// the same. Items in production are counted whatever their epoch.
pub(super) fn walked(world: &World<'_>, player: u8, class: u16) -> bool {
    assert!(player != 0, "the world asks for nothing");
    let epoch = super::build::tech_of(world, class).and_then(|t| crate::epochs::node_epoch(t.id));
    let epochs = world.starting_epoch(player)..=world.highest_epoch(player);
    let met = epoch.is_some_and(|e| epochs.contains(&e));
    assert!(!met || epoch.is_some(), "a tech's list");
    met
}

/// The citizens the unit manager holds or will hold, as `FUN_0042d017` gathers them
/// (`EECPUnitManager::GatherUnits` 0048f18f with the screen at 008263c8, disassembled: flags
/// `+0xc` and `+0xd` set, `+0xe` clear). Every screen method counts only a class of unit class
/// 6 or 22 (`+0x4b4`: citizens and fishing boats), of every epoch:
/// - each record of the manager's map, its whole size (0042d126, into `+4`);
/// - each request of the request lists it walks ([`walked`]), its count (0042cfee, into `+8`);
/// - each of the player's buildings' item in production (`+0x25c`) and waiting items, one each
///   (0042cfee with a count of 1).
///
/// The two sums are added. The port keeps the request lists of every epoch as one list and a
/// building's item in production at the front of its queue.
pub(super) fn gathered_citizens(world: &World<'_>, computer: &Computer) -> u32 {
    let citizen = |class: u16| {
        world.class(class).is_some_and(|c| CITIZEN_UNIT_CLASSES.contains(&c.unit_class))
    };
    let count = gathered(world, computer, |class| u32::from(citizen(class)));
    assert!(computer.player != 0, "the world has no citizens to count");
    count
}

/// The ships the naval top-up counts (`ReplenishShips` 004779fa: `GatherUnits` 0048f18f with
/// the screen at 008279b0, built by 0047a55c with `+0xc` and `+0xd` set, `+0xe` clear; the two
/// sums added): each method takes a class on water (`+0x5d4` bit 2,
/// [`crate::collision::on_water`]) that is not of the air (`FUN_00404b37`: unit classes 16,
/// 17, 18 and 29) nor a citizen's or a fishing boat's (6, 22), counted one each, records by
/// their size (00474373), requests by their count (004742f3) and production one an item.
fn gathered_ships(world: &World<'_>, computer: &Computer) -> u32 {
    const AIR_CLASSES: [i32; 4] = [0x10, 0x11, 0x12, 0x1d];
    let ship = |class: u16| {
        world.class(class).is_some_and(|c| {
            crate::collision::on_water(c.unit_class)
                && !AIR_CLASSES.contains(&c.unit_class)
                && !CITIZEN_UNIT_CLASSES.contains(&c.unit_class)
        })
    };
    let count = gathered(world, computer, |class| u32::from(ship(class)));
    assert!(computer.player != 0, "the world has no fleet");
    count
}

/// The score of `unit` for the kill screens (`EEAIFOUnitsToKillScoringBase` slot 1, 0042ce80):
/// idle (action `+0x24` 5000) 0x2756; under a gather goal 10000, or 0x274c in action 4026, plus
/// its resource's kind's share; under a build goal (kind 4) 0x26de; anything else 10000. The
/// highest go first: the idle, then gatherers, of stone before gold, iron, wood and food, then the
/// busy, and builders last.
/// The goal is the order's (`+0x1ec`), whatever auto waypoint the unit is walking to.
fn kill_score(world: &World<'_>, unit: &crate::units::Unit) -> u32 {
    use crate::behavior::Target;
    if unit.action == crate::behavior::action::IDLE {
        return SCORE_IDLE;
    }
    let score = match unit.order_goal().target {
        Target::Gather { resource, .. } => {
            let base = if unit.action == WAITING { SCORE_WAITING } else { SCORE_BUSY };
            let kind = resource.and_then(|r| world.unit(r)).map(|r| world.resource_type_of(r));
            let kind = kind.and_then(|k| usize::try_from(k).ok());
            base + kind.and_then(|k| SCORE_RESOURCES.get(k)).copied().unwrap_or(0)
        }
        Target::Build { .. } => SCORE_BUILDER,
        _ => SCORE_BUSY,
    };
    assert!(score >= SCORE_BUILDER, "a builder goes first");
    assert!(score <= SCORE_WAITING + 40, "a woodcutter waiting, at most");
    score
}

/// What a kill screen may take (its `+4`, `+8` and `+0x10`): the population to free, how many
/// citizens, and whether others (above 0). The transports' count (`+0xc`) is 0 in every caller.
#[derive(Clone, Copy, Debug)]
pub(super) struct Quota {
    pub population: i64,
    pub citizens: i64,
    pub military: i64,
}

/// Whether a kill screen accepts `unit` ([`Computers::let_units_go`]).
fn accepted(world: &World<'_>, unit: &crate::units::Unit, quota: &Quota, boats: bool) -> bool {
    let class = world.class_of(unit);
    let citizen = CITIZEN_UNIT_CLASSES.contains(&class.unit_class);
    let living = unit.alive && unit.hit_points > 0 && !crate::can_path::carried(unit);
    // Off for every airplane, so none is let go (0042cf5e tests it for all).
    let collides = crate::collision::collisions_on(class, unit.class);
    if !living || !collides || world.kind(unit.owner, unit.class).population == 0 {
        return false;
    }
    let naval = crate::physics::model(class.unit_class) == crate::physics::Model::Naval;
    let taken = if citizen {
        quota.citizens > 0 && (boats || !naval)
    } else {
        let transport = crate::transport::KINDS.contains(&class.unit_class);
        quota.military > 0 && !transport
    };
    assert!(!taken || quota.citizens > 0 || quota.military > 0, "room for one");
    assert!(!taken || unit.owner != 0, "a player's unit");
    taken
}

/// The score of a unit that is no citizen (`EEAIFOUnitsToKillScoringBase::ScoreByTechNode`
/// 0042cd06, disassembled): its class's threat value (`+0x540`) below zero, so the weakest go
/// first, raised by parts of itself, each stored as `f32`: half for an explorer (the goal's type
/// 10), 0.65 for a class gone obsolete (its node's slot 2), and 0.35 under half its hit points,
/// 0.7 under a fifth; rounded up.
fn military_score(world: &World<'_>, unit: &crate::units::Unit) -> i32 {
    use crate::scalar::X87;
    let threat = i32::try_from(world.class_of(unit).threat_value).unwrap_or(i32::MAX);
    let mut score = (-X87::load_double(f64::from(threat))).store();
    let raised = |score: f32, part: f32| ((X87::load(score) * part).abs() + score).store();
    // The order's goal (`+0x1ec`), whatever auto waypoint the explorer is walking to.
    if matches!(unit.order_goal().target, crate::behavior::Target::Explore { .. }) {
        score = raised(score, 0.5);
    }
    let tech = super::build::tech_of(world, unit.class);
    if score < 0.0 && tech.is_some_and(|t| world.tech_obsolete(unit.owner, t.id)) {
        score = raised(score, 0.65);
    }
    let most = world.kind(unit.owner, unit.class).hit_points;
    if most > 0 {
        let left = X87::load_double(f64::from(unit.hit_points)) / X87::load_double(f64::from(most));
        if left < 0.5 {
            score = raised(score, if left < 0.2 { 0.7 } else { 0.35 });
        }
    }
    assert!(score <= 0.0, "never above nothing");
    assert!(score.is_finite(), "a class's threat");
    i32::try_from(ceil(score)).expect("a threat value")
}

/// `FUN_0047049e`'s arithmetic: `(share − military / cap) × cap`, every operand on the x87
/// (`fild`, `fdiv`, `fsub`, `fmul`), stored as `f32` once and rounded up.
fn room_of(share: crate::scalar::X87, cap: i64, military: i64) -> i64 {
    use crate::scalar::X87;
    assert!(cap > 0, "a cap to share");
    #[allow(clippy::cast_precision_loss, reason = "populations, exact in a double")]
    let (cap_x, military_x) = (X87::load_double(cap as f64), X87::load_double(military as f64));
    let room = ceil(((share - military_x / cap_x) * cap_x).store());
    assert!(military < 0 || room <= cap, "no more room than the cap");
    room
}

/// The military's share of the cap while an enemy team holds the wonders to win
/// (`DAT_00827944`, the bytes `33 33 73 3f`).
const WINNING_MILITARY_SHARE: f32 = 0.95;

/// `f32` rounded up as the original does it (`ROUND`, then one more when below).
fn ceil(value: f32) -> i64 {
    let rounded = crate::scalar::round_ties_even(value);
    #[allow(clippy::cast_precision_loss, reason = "small counts")]
    let up = if (rounded as f32) < value { rounded + 1 } else { rounded };
    assert!(value.is_finite(), "a count");
    assert!(up - 1 <= rounded, "one step at most");
    i64::from(up)
}

impl Computers<'_> {
    /// The defense commander's update, run from each think.
    pub(super) fn defense(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        assert!(computer.player != 0, "the world does not defend");
        if now < computer.defense_ms {
            return;
        }
        // The look re-arms 8 s on whether or not the Defend toggle (`+0xf00`) and activity 6
        // (`+0x48`) let it act (00476428), so a toggle turned back on waits for the next look.
        computer.defense_ms = now + LOOK_MS;
        if !world.ai_toggle(computer.player, crate::world::AI_DEFEND) || !Self::on(computer, 6) {
            return;
        }
        self.refresh_files(computer.player, world, now);
        // With the commander active, its next look is the soonest package re-send, at most
        // 30 s away (`FUN_0047793a`), not the 8 s it waits otherwise.
        let look = self.update_packages(computer, world, now);
        computer.defense_ms = now.saturating_add(look);
        self.own_towns(computer, world, now);
        self.aid(computer, world, now);
        // A computer player CreateGame made drew its first replenish as it was constructed
        // (`crate::create_game`); one that came another way draws it at its first look.
        if computer.replenish_ms == u32::MAX {
            computer.replenish_ms =
                self.minutes_after(world, now, (89, true), (crate::scalar::X87::load(1.0), None));
        }
        if now >= computer.replenish_ms {
            self.replenish(computer, world, now);
            computer.replenish_ms = now.saturating_add(self.replenish_interval());
        }
        self.bonzai(computer, world, now);
        self.replenish_ships(computer, world, now);
        assert!(computer.defense_ms > now, "the next look is ahead");
        assert!(computer.replenish_ms != u32::MAX, "the replenish timer is armed");
    }

    /// Milliseconds from one replenish to the next (`SetNextReplenishTime` 004775f3): attribute
    /// 88's minutes by difficulty (`+0xeb0..+0xeb8`), or in a deathmatch attribute 116's
    /// (`+0xebc..+0xec4`). Set AI Variable writes either field with the minutes themselves
    /// (cases 88 and 116).
    fn replenish_interval(&self) -> u32 {
        let (id, direct) = if self.deathmatch {
            (116, self.direct.replenish_deathmatch_ms)
        } else {
            (88, self.direct.replenish_ms)
        };
        // The loader multiplies the whole minutes (`imul 0xea60`, 00431f5e..00431fca).
        let table = self.whole_by_difficulty(id).wrapping_mul(60_000).max(0);
        let slot = super::variables::slot(self.difficulty);
        let milliseconds = direct.map_or(table, |ms| ms[slot].max(0));
        assert!(milliseconds >= 0, "held at 0");
        assert!(direct.is_some() || milliseconds == table, "the table's own");
        u32::try_from(milliseconds).unwrap_or(u32::MAX)
    }

    /// The update's intelligence (`FUN_004747c6`): every player in the game from slot 1, itself
    /// and allies included, with clustering, forced when the file holds no armies. Returns how
    /// many files were refreshed.
    fn refresh_files(&self, player: u8, world: &mut World<'_>, now: u32) -> u32 {
        let weights = self.weights();
        let mut refreshed = 0u32;
        for other in 1..u8::try_from(crate::world::PLAYER_COUNT_MAX).expect("few") {
            if world.player(other).is_none() {
                continue;
            }
            let empty = super::intelligence::file(world, player, other).armies == 0;
            let at = (player, other);
            if super::intelligence::refresh(world, weights, at, now, (empty, true)) {
                refreshed += 1;
            }
        }
        assert!(refreshed < u32::from(world.player_count()), "players from slot 1");
        assert!(super::intelligence::file(world, player, player).next_ms >= now, "its own held");
        refreshed
    }

    /// The military's share of the population cap (`FUN_0047049e`, `FUN_0047051f`): `1 −`
    /// attribute 3's third (`fld +0xbdc`, `fsubr 1.0`), or 0.95 (`DAT_00827944`) while an enemy
    /// team holds the wonders to win (the combat manager's `+0x61`,
    /// `computer::wonder_response`), on the stack.
    fn military_share(&self, world: &World<'_>, player: u8) -> crate::scalar::X87 {
        use crate::scalar::X87;
        let winning = world.combat.wonders.flags[usize::from(player)].winning;
        let share = if winning {
            X87::load(WINNING_MILITARY_SHARE)
        } else {
            X87::load(1.0) - X87::load(self.attributes[3].third)
        };
        assert!(share.double().is_finite(), "a share");
        assert!(!winning || share == WINNING_MILITARY_SHARE, "0.95 while an enemy wins");
        share
    }

    /// One replenish (`FUN_00474cc8`): with room for a group, one draw picks a raid (at or
    /// above attribute 90, [`Self::raid`]) or the town guard: the most threatened of the
    /// player's towns (`FindMostThreatenedTown` 004761b8, none when no town's threat is above
    /// 0) defended by `DefendTown(player, town, 1)` (004746ad, `aid::defend_town`), which never
    /// re-tasks an existing group. Returns how many units the group made holds or asks for.
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn replenish(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) -> u32 {
        let room = self.room(computer, world);
        if room == 0 {
            return 0;
        }
        let guard = self.attributes[90].third;
        let u = world.random_quotient();
        assert!((0.0..1.0).contains(&u.double()), "a fraction");
        let player = computer.player;
        if u >= guard {
            let made = self.raid(computer, world);
            return made.map_or(0, |slot| world.groups.members(player, slot));
        }
        let mut towns = [super::towns::Town::default(); super::towns::TOWNS_MAX];
        let mut points = [(0i32, 0i32); super::towns::POINTS_MAX];
        // Our own town, so the easy radius is a computer owner's.
        let squared = super::town_threat::radius_squared(self.difficulty, false);
        let at = (0, squared);
        let (_, chosen) = super::threatened::most_threatened_town(
            world,
            (player, player),
            at,
            &mut towns,
            &mut points,
        );
        let Some(chosen) = chosen else { return 0 };
        assert!(chosen.threat > 0.0, "a threatened town");
        let town = towns[chosen.index];
        let Some(slot) = self.defend_town(computer, world, (&town, &points), false, now) else {
            return 0;
        };
        let group = world.groups.group(player, usize::from(slot));
        assert!(
            group.mission == Some(super::groups::Mission::Defend),
            "a group made, not re-tasked"
        );
        world.groups.members(player, usize::from(slot))
    }

    /// A raid (`Raid_0047462a`): a hostile player drawn (`PickRandomHostilePlayer` 0047d99a, one
    /// draw when any; with none, the world's player), and, with room for defenders still, a group
    /// made of a task naming it, kind 1, mode 1, inactive and at no location, through
    /// `CreateAttackGroup(task, 1)` (`computer::attack_group`: sized as a defence). Each of its
    /// sub-groups' `+0x1d8` is then set to 1, the area post mission 1 already gave them, so after
    /// their rally they take a guard post (`groups::region`). Returns the group's slot.
    fn raid(&self, computer: &mut Computer, world: &mut World<'_>) -> Option<usize> {
        // With nobody hostile the pick names the world's player (`DAT_00918374`), never none.
        let enemy = random_hostile(world, computer.player);
        if self.room(computer, world) == 0 {
            return None;
        }
        let task = super::attack_group::Task {
            enemy,
            point: (0, 0),
            kind: super::groups::KIND_DEFEND,
            mode: 1,
            active: false,
            target: None,
            object: super::location_object::LocationObject::None,
        };
        let made = self.create_attack_group(computer, world, task, 1);
        let mut subs = world.groups.views(computer.player);
        let posted =
            |sub: super::groups::View<'_>| !sub.occupied() || sub.post == super::groups::POST_AREA;
        assert!(
            made.is_none_or(|slot| subs.all(|((of, _), sub)| of != slot || posted(sub))),
            "every sub-group posted to an area"
        );
        assert!(enemy != computer.player, "a raid on another player");
        made
    }

    /// The naval top-up (`ReplenishShips` 004779fa), at each look once its timer has strictly
    /// passed: on a map of more than 50 water tiles (`DAT_00917ce4`), the player's ships are
    /// counted against attribute 5 by difficulty (attribute 44 in a deathmatch), and the
    /// shortfall is asked for with a hostile player drawn as the target
    /// (`PickRandomHostilePlayer` 0047d99a); the timer is then attribute 118's minutes on.
    /// Returns how many units the group made holds or asks for.
    ///
    /// Short of military room (`FUN_0047049e`) surplus citizens are let go first
    /// (`EEAIFOUnitsToKillForNavalMaintenance`). The group is made from a strategy of mission
    /// kind 5 sized by the shortfall, all of it the sea's, with the counter picks and the
    /// favorites (`Strategy::of_ships`), under an inactive task naming the player drawn; its
    /// request orders the ships one by one. With nobody hostile the task names the world's
    /// player, which has no region to attack, so no group is made, after its selection's draws.
    /// The ships counted are [`gathered_ships`]'s: held, asked for and in production.
    pub(super) fn replenish_ships(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        now: u32,
    ) -> u32 {
        if computer.ships_ms >= now {
            return 0;
        }
        let mut asked = 0u32;
        let (water, _) = super::selector::tiles(world);
        if water > SHIP_WATER_MIN {
            let player = computer.player;
            let ships = gathered_ships(world, computer);
            let wanted =
                if self.deathmatch { self.by_difficulty(44) } else { self.by_difficulty(5) };
            #[allow(clippy::cast_possible_truncation, reason = "a few ships")]
            let wanted = wanted.max(0.0) as u32;
            if ships < wanted {
                // Short of military room for the ships, surplus citizens make way (004779fa).
                let room = self.military_room(computer, world);
                let shortfall = i64::from(wanted - ships);
                if room < shortfall {
                    self.make_way_for_ships(computer, world, shortfall - room);
                }
                // With nobody hostile, the world's player (`DAT_00918374`).
                let enemy = random_hostile(world, player);
                let strategy = super::selector::Strategy::of_ships(wanted - ships);
                let task = super::epoch_attack::constructed(computer, enemy);
                let made = self.create_group_from_strategy(computer, world, task, strategy);
                asked = made.map_or(0, |slot| world.groups.members(player, slot));
            }
        }
        let minutes = u32::try_from(self.attributes[118].first.max(0)).unwrap_or(0);
        computer.ships_ms = now.saturating_add(minutes.saturating_mul(60_000));
        assert!(computer.ships_ms >= now, "the next top-up is not earlier");
        assert!(asked == 0 || water > SHIP_WATER_MIN, "ships need water");
        asked
    }

    /// The military room (`FUN_0047049e`): with `cap` the player's population cap (slot 31, its
    /// target) and `military` its fighting units (`CountMilitaryUnits` 0048f84e), the share
    /// left to fighters ([`Self::military_share`]) less `military / cap`, times `cap`, on the
    /// x87 (004704d5..004704f8) and stored as `f32` once, rounded up; 0 with no cap. Negative
    /// when the fighters already overfill their share.
    pub(super) fn military_room(&self, computer: &Computer, world: &World<'_>) -> i64 {
        let cap = Self::training_cap(world, computer.player);
        if cap <= 0 {
            return 0;
        }
        let military = military_units(world, computer);
        let room = room_of(self.military_share(world, computer.player), cap, i64::from(military));
        assert!(cap > 0, "a cap to share");
        assert!(room <= cap, "no more room than the cap");
        room
    }

    /// `EEAIFOUnitsToKillForNavalMaintenance` (00477bdd) run through `FUN_00430d40` with its
    /// kill flag clear, and the think's kill list (`+0xb7c`, killed at the end of `Think`
    /// 0043f91a): the player's units the screen accepts (slot 4, 00477c0c, disassembled:
    /// living, a citizen by `u+0x347`, not of a naval class, of some population, with its collisions
    /// on (`u+0x2d8`, `crate::collision::collisions_on`), and only while the citizens exceed their share), keyed by their
    /// score (slot 5 → the base's slot 1, 0042ce80, [`kill_score`]) and walked highest first
    /// (`FUN_00430d40` walks its multimap from the leftmost node by `StdTreeIteratorIncrement`
    /// 00458842, and its insert 00440075 sends a greater key left (`setg` at 00440098) and an
    /// equal one right, after its equals): each one taken lowers
    /// the surplus and adds its population, until `population` is reached or the surplus is
    /// spent. Under the Ignore toggle (`+0xf02`) nothing is taken. ReplenishShips is the think's
    /// last step, so the port deletes them here (a kill with its first flag, `order_delete`).
    /// Returns how many.
    fn make_way_for_ships(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        population: i64,
    ) -> u32 {
        let surplus = self.surplus_citizens(computer, world);
        let freed = self.let_citizens_go(computer, world, (population, surplus), false);
        assert!(population > 0 || freed == 0, "nobody for nothing");
        assert!(i64::from(freed) <= surplus.max(0), "only the surplus");
        freed
    }

    /// [`Self::let_units_go`] for citizens alone: up to `surplus` of them, until `population` is
    /// freed.
    pub(super) fn let_citizens_go(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (population, surplus): (i64, i64),
        boats: bool,
    ) -> u32 {
        let quota = Quota { population, citizens: surplus, military: 0 };
        let killed = self.let_units_go(computer, world, quota, boats);
        assert!(population > 0 || killed == 0, "nobody for nothing");
        assert!(i64::from(killed) <= surplus.max(0), "only the surplus");
        killed
    }

    /// `FUN_00430d40` with a kill screen: the units it accepts, the highest score first, until
    /// `population` is freed. The naval maintenance's (008279c4) takes citizens that are no boat;
    /// the military's (008263ac: accept 0042cf5e, score 0042cfb5, both disassembled), with
    /// `boats`, a unit with hit points, of some population, that collides (`u+0x2d8`) and is in
    /// nothing (`u+0x1d8`): a citizen or a fishing boat (`u+0x347`) while `citizens` of them may
    /// go, each taking one off, and any other that is no transport when `military` is above 0,
    /// as many as the population asks for. Citizens score by what they do ([`kill_score`]), the
    /// others by their threat ([`military_score`]).
    ///
    /// Nobody dies here: all three callers (004779fa, 00482e8a, 00495569) pass 0 for the flag
    /// that would kill at once, so each unit goes on the player's list (`+0xb7c`, 00430ea5),
    /// which the think kills at its end ([`Self::kill_swept`]). Until then it counts
    /// and works as before, and its death's draws come after the rest of the think's. Returns
    /// how many were listed.
    pub(super) fn let_units_go(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        mut quota: Quota,
        boats: bool,
    ) -> u32 {
        let player = computer.player;
        if quota.population <= 0 || world.ai_toggle(player, crate::world::AI_IGNORE) {
            return 0;
        }
        #[allow(clippy::large_stack_arrays, reason = "128 KB with the order, given back here")]
        let mut listed = [(0i32, 0u32); KILLS_MAX];
        let mut count = 0usize;
        // The player's unit list from its head (`+0x450`), so among equal scores the earlier goes.
        for slot in world.owner_list(player) {
            let unit = &world.units()[crate::map::index(slot)];
            if accepted(world, unit, &quota, boats) {
                let citizen = CITIZEN_UNIT_CLASSES.contains(&world.class_of(unit).unit_class);
                let score = if citizen {
                    i32::try_from(kill_score(world, unit)).expect("a small score")
                } else {
                    military_score(world, unit)
                };
                crate::room::push("units to give up", &mut listed, &mut count, (score, unit.id));
            }
        }
        // Highest score first, the list's order kept among equal scores as the multimap's inserts
        // (00440075) keep it: positions sorted by score, then by place.
        let mut order: [usize; KILLS_MAX] = core::array::from_fn(|at| at);
        order[..count].sort_unstable_by_key(|at| (core::cmp::Reverse(listed[*at].0), *at));
        let mut freed = 0i64;
        let mut listed_now = 0u32;
        for at in &order[..count] {
            let (_, id) = listed[*at];
            if freed >= quota.population {
                break;
            }
            let Some(unit) = world.unit(id).copied() else { continue };
            if CITIZEN_UNIT_CLASSES.contains(&world.class_of(&unit).unit_class) {
                if quota.citizens <= 0 {
                    continue;
                }
                quota.citizens -= 1;
            }
            // One on the sweep's list already (`+0xb7c`) has used its place but frees nothing.
            if world.swept.holds(computer.player, id) {
                continue;
            }
            freed += i64::from(world.kind(player, unit.class).population);
            world.swept.push(player, id);
            listed_now += 1;
        }
        assert!(count <= KILLS_MAX, "a bounded list");
        assert!(listed_now as usize <= count, "only those scored");
        listed_now
    }

    /// The citizens above their share (`FUN_0042d0de` → `FUN_0042d017`, disassembled): with
    /// `cap` the population cap, `ceil(cap × citizens / cap) − ceil(cap × attribute 3)`, the
    /// share and both products stored as `f32`; 0 with no cap. The citizens are those the
    /// gather screen at 008263c8 counts ([`gathered_citizens`]).
    pub(super) fn surplus_citizens(&self, computer: &Computer, world: &World<'_>) -> i64 {
        let cap = Self::training_cap(world, computer.player);
        if cap <= 0 {
            return 0;
        }
        #[allow(clippy::cast_precision_loss, reason = "a population")]
        let share = cap as f32 * self.attributes[3].third;
        let citizens = Self::rounded_citizens(computer, world);
        let surplus = citizens - ceil(share);
        assert!(cap > 0, "a cap to share");
        assert!(surplus <= citizens, "no more than the citizens");
        surplus
    }

    /// The citizens as `FUN_0042d017` gives them back (its third argument): their share of the
    /// cap times the cap, rounded up, which `f32` may leave one above their count; 0 with no cap.
    pub(super) fn rounded_citizens(computer: &Computer, world: &World<'_>) -> i64 {
        let cap = Self::training_cap(world, computer.player);
        if cap <= 0 {
            return 0;
        }
        let citizens = gathered_citizens(world, computer);
        #[allow(clippy::cast_precision_loss, reason = "populations")]
        let (cap_f, citizens_f) = (cap as f32, citizens as f32);
        let rounded = ceil(cap_f * (citizens_f / cap_f));
        assert!(rounded >= i64::from(citizens) - 1, "near the count");
        assert!(rounded <= i64::from(citizens) + 1, "near the count");
        rounded
    }

    /// Room for defenders (`ComputeDefenseRoom` 00475fe1, disassembled): of the military's share
    /// of the population cap (`FUN_0047051f`: `1 −` attribute 3's third, times the cap, on the
    /// stack, `_ftol`; 0.95 while an enemy team holds the wonders to win,
    /// [`Self::military_share`]), attribute 20's share less what defends already, times it,
    /// `_ftol`; 0 once that share is reached. What defends is the population of the sub-groups
    /// `CollectRetaskableGroups` (00478c09) lists with `FUN_0042d33c` asking for no area: of every
    /// group made for no area, those with units whose task is inactive or of mode 0 or 1 and not at
    /// an enemy region, the transports' apart (the types asked for are 0, 1, 2, 5 and 6, 00476030
    /// to 00476099); of one with a request, every slot of it, a unit's or, still open, its class's
    /// (`FUN_00481c10`), else its members. With no cap the original returns that population itself.
    pub(super) fn room(&self, computer: &Computer, world: &World<'_>) -> u32 {
        use crate::scalar::X87;
        let cap = i32::try_from(Self::training_cap(world, computer.player)).unwrap_or(i32::MAX);
        let military = if cap > 0 {
            let share = self.military_share(world, computer.player);
            (X87::load_double(f64::from(cap)) * share).truncate()
        } else {
            0
        };
        let population =
            |id: &u32| world.unit(*id).map_or(0, |u| world.kind(u.owner, u.class).population);
        let mut defending = 0u32;
        let groups = world.groups.of(computer.player);
        let groups = groups.iter().enumerate();
        for (slot, _) in groups.filter(|(_, g)| g.mission.is_some() && g.area == 0) {
            let places = world.groups.fighting(computer.player, slot);
            let fighting = places.map(|at| world.groups.view((computer.player, slot, at)));
            for sub in fighting.filter(|s| super::retask::may_leave(*s)) {
                defending += if sub.requested {
                    let open = sub.open().map(|c| world.kind(computer.player, c));
                    sub.held().map(|id| population(&id)).sum::<u32>()
                        + open.map(|kind| kind.population).sum::<u32>()
                } else {
                    let members = sub.members;
                    members.iter().map(|m| population(&m.id)).sum::<u32>()
                };
            }
        }
        if military <= 0 {
            return defending;
        }
        let share = self.attributes[20].third;
        let whole = X87::load_double(f64::from(military));
        let held = X87::load_double(f64::from(defending)) / whole;
        assert!(share.is_finite(), "a share");
        if held >= share {
            return 0;
        }
        let room = ((X87::load(share) - held) * whole).truncate();
        assert!(room >= 0, "a share not yet reached");
        u32::try_from(room).expect("not negative")
    }
}

/// A hostile player drawn at random (`PickRandomHostilePlayer` 0047d99a): the players from
/// slot 1 below the players in use (`DAT_009183cc`) toward whom `player`'s stance is hostile
/// (`+0x9e4`), in slot order, defeated or not (the original makes no defeat test), one drawn when
/// there are any. A scenario's file is at war with its empty slots past that count, so counting
/// them drew where NeoEE draws nothing, and could name a player nobody plays.
/// With none it draws nothing and answers the world's player, slot 0 (`DAT_00918374`, never
/// null), which every caller takes as it takes any other; only those that test the slot's
/// index (the bonzai rush 00475120, the town defence 004746ad) pass it over.
pub(super) fn random_hostile(world: &mut World<'_>, player: u8) -> u8 {
    let mut hostile = [0u8; crate::world::PLAYER_COUNT_MAX];
    let mut count = 0u32;
    for slot in 1..world.players_in_use() {
        if slot != player && world.player(slot).is_some() && world.at_war(player, slot) {
            hostile[count as usize] = slot;
            count += 1;
        }
    }
    if count == 0 {
        return 0;
    }
    let enemy = hostile[world.random_below(count) as usize];
    assert!(enemy != 0 && enemy != player, "another player");
    assert!(world.at_war(player, enemy), "a hostile one");
    enemy
}

#[cfg(test)]
mod tests {
    use crate::computer::groups::Head;
    extern crate std;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// The enemy drawn is one of the players in use: with a slot past them at war too, it is
    /// always the one in use, and with nobody else hostile there is no draw.
    #[test]
    fn the_enemy_drawn_is_a_player_in_use() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        world.set_players_in_use(3);
        world.set_war(1, 2, true);
        world.set_war(1, 3, true);
        assert!((0..20).all(|_| super::random_hostile(&mut world, 1) == 2), "the one in use");
        world.set_war(1, 2, false);
        let before = world.random_state();
        assert_eq!(super::random_hostile(&mut world, 1), 0, "the world's player");
        assert_eq!(world.random_state(), before, "nothing drawn");
    }

    /// A beaten player is still one in use, as NeoEE sets the count at a game's start alone
    /// (`SetUpGame_0052e7c8`, `SetPlayerCount_0053ba28`), and a game saved with a slot nobody
    /// plays draws the same enemies when it is loaded.
    #[test]
    fn a_beaten_player_or_a_load_leaves_the_players_in_use() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        world.set_players_in_use(3);
        (2..4).for_each(|slot| world.set_war(1, slot, true));
        let beaten = world.player_state_mut(2);
        (beaten.lost, beaten.defeated, beaten.resigned) = (true, true, true);
        assert_eq!(world.players_in_use(), 3, "beaten, not gone");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let drawn: Vec<u8> = (0..60).map(|_| super::random_hostile(&mut world, 1)).collect();
        let mut loaded = fixture.world(9);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.players_in_use(), 3, "the empty slot stays out");
        assert!(drawn.iter().all(|enemy| super::random_hostile(&mut loaded, 1) == *enemy));
        assert!(drawn.iter().all(|enemy| *enemy == 2), "the beaten one, never the empty slot");
    }

    /// The military room (`FUN_0047049e`) is worked on the x87 and stored once: with a third of
    /// 0.1, a cap of 30 and 29 fighters it is −2, where rounding each step to `f32` gave −1;
    /// and while an enemy team holds the wonders to win the share is 0.95 (`DAT_00827944`).
    #[test]
    fn the_military_room_is_worked_on_the_stack() {
        use crate::scalar::X87;
        let share = X87::load(1.0) - X87::load(0.1);
        assert_eq!(super::room_of(share, 30, 29), -2, "unrounded until the store");
        assert_eq!(super::room_of(share, 30, 0), 27, "the share of the cap");
        let mut fixture = Fixture::new();
        let world = fixture.world(1);
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[3].third = 0.1;
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        assert_eq!(computers.military_share(&world, 1), share, "1 less attribute 3's third");
        world.combat.wonders.flags[1].winning = true;
        assert_eq!(computers.military_share(&world, 1), X87::load(0.95), "an enemy winning");
    }
    /// A warship (`unit_class` 4, unit kind 11) trained at the town center.
    const SHIP: u16 = 5;

    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        // People collide, as the game's do, so a kill screen takes them (0042cf5e).
        fixture.classes[1..=2].iter_mut().for_each(|class| class.path_obstacle = true);
        let fighter = fixture.classes[1];
        fixture.classes.push(crate::classes::Class {
            unit_class: 4,
            unit_kind: 11,
            tech_id: 9060,
            ..fighter
        });
        let tech = crate::techs::Tech {
            id: 9060,
            build_milliseconds: 1000,
            object: i32::from(SHIP),
            producers: [4, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        };
        fixture.techs.insert(1, tech);
        fixture
    }

    /// `SetNextReplenishTime` (004775f3) takes attribute 88 in a plain game and attribute 116
    /// in a deathmatch, with the shipped table's minutes.
    #[test]
    fn a_deathmatch_replenishes_by_its_own_minutes() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[88] = Attribute { first: 35, second: 35, third: 20.0 };
        attributes[116] = Attribute { first: 10, second: 6, third: 4.0 };
        let mut fixture = fixture();
        let world = fixture.world(9);
        for (difficulty, plain, deathmatch) in
            [(Difficulty::Easy, 35, 10), (Difficulty::Medium, 35, 6), (Difficulty::Hard, 20, 4)]
        {
            let mut computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, difficulty);
            assert_eq!(computers.replenish_interval(), plain * 60_000);
            computers.set_deathmatch(true);
            assert_eq!(computers.replenish_interval(), deathmatch * 60_000);
        }
        // The loader keeps hard's whole minutes (`_ftol`, 00431f80): 2.9 is two, not 174 s.
        attributes[88].third = 2.9;
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Hard);
        assert_eq!(computers.replenish_interval(), 120_000, "truncated before multiplying");
    }

    /// The naval top-up (`ReplenishShips` 004779fa): on a map with more than 50 water tiles, a
    /// medium computer player with no ships asks for attribute 5's second value, two, of its
    /// sea favorite at its first look, then waits attribute 118's four minutes; with two ships
    /// afloat it asks for none. On a dry map it asks for nothing but still waits. The same
    /// twice, draws and all.
    #[test]
    fn computer_players_keep_their_ships() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[5] = Attribute { first: 0, second: 2, third: 3.0 };
        attributes[118] = Attribute { first: 4, second: 0, third: 0.0 };
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = fixture();
            let mut world = fixture.world(9);
            for x in 20..32 {
                for y in 0..32 {
                    world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
                }
            }
            world.analyze_map();
            world.set_war(1, 2, true);
            world.spawn(1, 4, 8.5, 8.5, None).unwrap();
            world.spawn(2, 4, 12.5, 20.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let mut computer = computers.computer(&world, 1);
            computer.sea_favorite = Some(SHIP);
            let asked = computers.replenish_ships(&mut computer, &mut world, 1);
            assert_eq!(asked, 2, "two ships asked for");
            let live = usize::from(computer.request_count);
            assert!(computer.requests[..live].iter().any(|r| r.class == SHIP && r.count == 2));
            assert_eq!(computer.ships_ms, 1 + 240_000, "four minutes on");
            assert_eq!(computers.replenish_ships(&mut computer, &mut world, 1000), 0, "waits");
            world.spawn(1, SHIP, 24.5, 20.5, None).unwrap();
            world.spawn(1, SHIP, 24.5, 22.5, None).unwrap();
            assert_eq!(computers.replenish_ships(&mut computer, &mut world, 240_002), 0, "afloat");
            runs.push((computer.words(), world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
        let mut fixture = fixture();
        let mut world = fixture.world(9);
        world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.sea_favorite = Some(SHIP);
        assert_eq!(computers.replenish_ships(&mut computer, &mut world, 1), 0, "a dry map");
        assert_eq!(computer.ships_ms, 1 + 240_000, "the timer still re-arms");
    }

    /// The commander's look (00476428) re-arms 8 s on even with the Defend toggle (`+0xf00`)
    /// off, so a trigger turning it back on is answered at the next look, not the next think.
    #[test]
    fn a_look_with_defend_off_still_waits_eight_seconds() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        let mut world = fixture.world(9);
        world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.activities = 1 << 6;
        world.set_ai_toggle(1, crate::world::AI_DEFEND, false);
        computers.defense(&mut computer, &mut world, 1000);
        assert_eq!(computer.defense_ms, 9000, "re-armed with the toggle off");
        world.set_ai_toggle(1, crate::world::AI_DEFEND, true);
        let replenish = computer.replenish_ms;
        computers.defense(&mut computer, &mut world, 2000);
        assert_eq!(computer.defense_ms, 9000, "not before the look");
        assert_eq!(computer.replenish_ms, replenish, "the commander did not act");
    }

    /// The gather screen at 008263c8 through `FUN_0042d017`: with a cap of 10 and attribute 3 at
    /// 0.4, four living citizens are at their share; a request for two more and one queued at
    /// the town center (its item in production) make seven, three above. A soldier's request
    /// and a queued soldier count nothing.
    #[test]
    fn surplus_citizens_count_requests_and_training() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[3] = Attribute { first: 0, second: 0, third: 0.4 };
        let mut fixture = fixture();
        (fixture.classes[2].unit_class, fixture.classes[2].population) = (6, 1);
        (fixture.classes[1].unit_class, fixture.classes[1].population) = (5, 1);
        let mut world = fixture.world(9);
        world.set_population_limit(20);
        world.set_population_target(1, Some(10));
        let center = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        for at in 0..4u8 {
            world.spawn(1, 2, 10.5 + f32::from(at), 12.5, None).unwrap();
        }
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        assert_eq!(computers.surplus_citizens(&computer, &world), 0, "at their share");
        computer.requests[0] = super::super::Request { class: 1, count: 3, ..Default::default() };
        computer.requests[1] = super::super::Request { class: 2, count: 2, ..Default::default() };
        computer.request_count = 2;
        assert_eq!(computers.surplus_citizens(&computer, &world), 2, "the request counted");
        let index = world.index_of(center).unwrap();
        world.queue_insert(index, 0, crate::units::Item::Unit(2));
        world.queue_insert(index, 1, crate::units::Item::Unit(1));
        assert_eq!(computers.surplus_citizens(&computer, &world), 3, "the training counted");
    }

    /// The unit manager's two counts through `GatherUnits`: the military screen
    /// (`CountMilitaryUnits` 0048f84e) weighs fighting classes by population, two soldiers of
    /// population 2 making 4, a request for three more 10, and a requested and a queued ship of
    /// population 1 two more; the ship screen (008279b0) counts the ships one each, held,
    /// asked for and queued, and never a soldier.
    #[test]
    fn the_unit_manager_counts_what_it_holds_asks_for_and_trains() {
        let mut fixture = fixture();
        (fixture.classes[1].unit_class, fixture.classes[1].population) = (5, 2);
        fixture.classes[usize::from(SHIP)].population = 1;
        fixture.give_tech(1);
        assert!(fixture.classes[1].maximum_velocity > 0.0, "soldiers move");
        let mut world = fixture.world(9);
        let center = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        world.spawn(1, 1, 10.5, 12.5, None).unwrap();
        world.spawn(1, 1, 11.5, 12.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        assert_eq!(super::military_units(&world, &computer), 4, "two soldiers of 2");
        assert_eq!(super::gathered_ships(&world, &computer), 0, "no ships");
        computer.requests[0] = super::super::Request { class: 1, count: 3, ..Default::default() };
        computer.request_count = 1;
        assert_eq!(super::military_units(&world, &computer), 10, "three more asked for");
        computer.requests[1] =
            super::super::Request { class: SHIP, count: 1, ..Default::default() };
        computer.request_count = 2;
        let index = world.index_of(center).unwrap();
        world.queue_insert(index, 0, crate::units::Item::Unit(SHIP));
        assert_eq!(super::military_units(&world, &computer), 12, "a ship asked for, one queued");
        assert_eq!(super::gathered_ships(&world, &computer), 2, "the two ships to come");
    }

    /// A town center with one soldier in production and one waiting is destroyed: both are
    /// asked for again, and `GatherUnits` (0048f2d8) still meets the one in production at its
    /// ruin until the body is deleted (sea game 836, tick 6,849: three such ruins left computer
    /// 6 six fewer places). The one waiting is refunded and gone at once.
    #[test]
    fn a_ruin_still_counts_the_unit_it_was_making() {
        let mut fixture = fixture();
        (fixture.classes[1].unit_class, fixture.classes[1].population) = (5, 2);
        fixture.give_tech(1);
        let mut world = fixture.world(9);
        let center = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let index = world.index_of(center).unwrap();
        for at in 0..2 {
            world.queue_insert(index, at, crate::units::Item::Unit(1));
        }
        world.unit_mut(index).production_milliseconds = 500;
        let coming = |world: &crate::world::World<'_>| {
            let computer = computers.computer(world, 1);
            let asked = &computer.requests[..usize::from(computer.request_count)];
            let asked = asked.iter().filter(|r| r.class == 1).map(|r| u32::from(r.count)).sum();
            let asked: u32 = asked;
            (asked, super::military_units(world, &computer))
        };
        assert_eq!(coming(&world), (0, 4), "two of population 2 in the queue");
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        let ruin = world.units()[crate::map::index(index)];
        assert_eq!((ruin.queue_length, ruin.production_milliseconds), (1, 500), "it stands");
        assert_eq!(coming(&world), (2, 6), "two asked for again, and the ruin's");
        world.unit_mut(index).corpse = 0;
        world.delete_queued();
        assert!(world.units()[crate::map::index(index)].deleted, "the body gone");
        assert_eq!(coming(&world), (2, 4), "the ruin's gone with it");
        assert_eq!(world.queued_items(), 0, "nothing left behind");
    }

    /// A town center with one soldier in production and one waiting is given to another player:
    /// until the tick's end its old owner's `GatherUnits` (0048f2ad) still meets the one in
    /// production at the old building, killed and on its list; the new owner's meets nothing.
    #[test]
    fn a_producer_given_away_counts_for_its_old_owner_to_the_tick_s_end() {
        let mut fixture = fixture();
        (fixture.classes[1].unit_class, fixture.classes[1].population) = (5, 2);
        fixture.give_tech(1);
        let mut world = fixture.world(9);
        let center = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let index = world.index_of(center).unwrap();
        for at in 0..2 {
            world.queue_insert(index, at, crate::units::Item::Unit(1));
        }
        world.unit_mut(index).production_milliseconds = 500;
        world.added.ticking = true;
        assert_eq!([1, 2].map(|p| world.items_coming(p).count()), [2, 0], "both in the queue");
        world.set_owner(index, 2);
        assert_eq!([1, 2].map(|p| world.items_coming(p).count()), [1, 0], "the one begun");
        world.added.ticking = false;
        world.flush_additions();
        assert_eq!([1, 2].map(|p| world.items_coming(p).count()), [0, 0], "gone with it");
    }

    /// `GatherUnits` (0048f213 to 0048f294) walks the request lists from the tree's starting
    /// epoch on: with a start after the soldier's own epoch, three soldiers asked for leave the
    /// military count as it was, and one in production still counts.
    #[test]
    fn requests_of_epochs_before_the_start_are_not_counted() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for (later, counted) in [(false, 8), (true, 2)] {
            let mut fixture = fixture();
            (fixture.classes[1].unit_class, fixture.classes[1].population) = (5, 2);
            fixture.give_tech(1);
            let mut world = fixture.world(9);
            let center = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world);
            let id = world.rules.techs.iter().find(|t| t.object == 1).unwrap().id;
            let epoch = crate::epochs::node_epoch(id).expect("an epoch's tech");
            world.starting_epochs[1] = if later { epoch + 1 } else { epoch };
            let mut computer = computers.computer(&world, 1);
            computer.requests[0] =
                super::super::Request { class: 1, count: 3, ..Default::default() };
            computer.request_count = 1;
            assert_eq!(super::walked(&world, 1, 1), !later, "the list of its epoch");
            let index = world.index_of(center).unwrap();
            world.queue_insert(index, 0, crate::units::Item::Unit(1));
            assert_eq!(super::military_units(&world, &computer), counted, "later: {later}");
        }
    }

    /// `EEAIFOUnitsToKillForNavalMaintenance` through `ReplenishShips`: with a cap of 10, the
    /// citizens' share 0.4 and six fighters, the military room is `ceil((0.6 − 6 / 10) × 10)`,
    /// 0, short of the two ships wanted; seven citizens are three above their four, so the
    /// idle one goes first, a busy one with it for the ships' room and a third as the group's size
    /// is set (`computer::reuse`). With the citizens at their share nobody goes. The same twice.
    #[test]
    fn surplus_citizens_make_way_for_ships() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[3] = Attribute { first: 0, second: 0, third: 0.4 };
        attributes[5] = Attribute { first: 0, second: 2, third: 3.0 };
        attributes[118] = Attribute { first: 4, second: 0, third: 0.0 };
        let mut runs = Vec::new();
        for citizens in [7u8, 4, 7] {
            let mut fixture = fixture();
            (fixture.classes[2].unit_class, fixture.classes[2].population) = (6, 1);
            (fixture.classes[1].unit_class, fixture.classes[1].population) = (5, 1);
            let mut world = fixture.world(9);
            world.set_population_limit(20);
            world.set_population_target(1, Some(10));
            for x in 20..32 {
                for y in 0..32 {
                    world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
                }
            }
            world.analyze_map();
            world.set_war(1, 2, true);
            world.spawn(1, 4, 8.5, 8.5, None).unwrap();
            world.spawn(2, 4, 12.5, 16.5, None).unwrap();
            for at in 0..6u8 {
                world.spawn(1, 1, 10.5 + f32::from(at), 16.5, None).unwrap();
            }
            let people: Vec<u32> = (0..citizens)
                .map(|at| world.spawn(1, 2, 10.5 + f32::from(at), 12.5, None).unwrap())
                .collect();
            let idle = world.index_of(people[0]).unwrap();
            world.units[crate::map::index(idle)].action = crate::behavior::action::IDLE;
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            let mut computer = computers.computer(&world, 1);
            computer.sea_favorite = Some(SHIP);
            assert_eq!(computers.military_room(&computer, &world), 0, "no room for ships");
            computers.replenish_ships(&mut computer, &mut world, 1);
            Computers::kill_swept(&mut computer, &mut world);
            let alive = people.iter().filter(|p| world.unit(**p).is_some_and(|u| u.alive));
            assert_eq!(alive.count(), 4, "the citizens' share");
            let idle_left = world.unit(people[0]).is_some_and(|u| u.alive);
            assert_eq!(idle_left, citizens == 4, "the idle one goes first");
            runs.push(world.checksum());
        }
        assert_eq!(runs[0], runs[2], "the same twice");
    }

    /// The military's kill screen takes only a unit whose collisions are on (0042cf5e tests
    /// `u+0x2d8`): a soldier goes, an airplane (class 3) never, whatever its class says of paths.
    #[test]
    fn an_airplane_is_never_let_go() {
        for (unit_class, taken) in [(7, true), (3, false)] {
            let mut fixture = fixture();
            fixture.classes[1].unit_class = unit_class;
            (fixture.classes[1].population, fixture.classes[1].path_obstacle) = (1, true);
            let mut world = fixture.world(9);
            let id = world.spawn(1, 1, 10.5, 12.5, None).unwrap();
            let quota = super::Quota { population: 1, citizens: 0, military: 1 };
            let unit = world.unit(id).unwrap();
            assert_eq!(super::accepted(&world, unit, &quota, true), taken, "class {unit_class}");
        }
    }

    /// Among equal scores the units go in the order of the player's list (`+0x450`), not of the
    /// table (00430d40, 00440075): the third made shares the first's bucket, so it stands second.
    /// The population freed is counted, not the heads; and one the path sweep listed uses a
    /// citizen's place without freeing anything.
    #[test]
    fn equal_scores_go_in_the_lists_order() {
        let gone = |swept: bool, (population, citizens): (i64, i64), places: u32| {
            let mut fixture = fixture();
            (fixture.classes[2].unit_class, fixture.classes[2].population) = (6, places);
            let mut world = fixture.world(9);
            let people = [(0, 10.5), (1, 12.5), (128, 14.5)]
                .map(|(serial, x)| world.spawn_with_id(1, 2, (x, 12.5), None, 1 << 24 | serial))
                .map(|made| made.expect("room"));
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world);
            let mut computer = computers.computer(&world, 1);
            if swept {
                world.swept.push(1, people[0]);
            }
            let quota = super::Quota { population, citizens, military: 0 };
            computers.let_units_go(&mut computer, &mut world, quota, true);
            assert!(people.iter().all(|id| world.unit(*id).is_some_and(|u| u.alive)), "for now");
            let given = world.swept.entries()[usize::from(swept)..].to_vec();
            people.map(|id| given.contains(&(1, id)))
        };
        assert_eq!(gone(false, (2, 3), 1), [true, false, true], "the list's order");
        assert_eq!(gone(false, (2, 3), 2), [true, false, false], "by population, not by head");
        assert_eq!(gone(false, (3, 1), 1), [true, false, false], "the citizens' quota");
        assert_eq!(gone(true, (3, 2), 1), [false, false, true], "a swept one uses its place");
    }

    /// A builder on its way to its site by an auto waypoint is still a builder to the kill
    /// screen (0042ce80 reads the order goal `+0x1ec`, not the waypoint's at `+0x1f0`): it
    /// scores the same walking to the waypoint as at the site, under the busy.
    #[test]
    fn a_builder_on_a_waypoint_scores_as_a_builder() {
        use crate::behavior::{Goal, Target, Work};
        let mut fixture = fixture();
        let mut world = fixture.world(9);
        let id = world.spawn(1, 2, 10.5, 12.5, None).unwrap();
        let target = Target::Build { site: 1, repair: false, work: Work::default(), class: 4 };
        let mut unit = *world.unit(id).unwrap();
        (unit.action, unit.goal) =
            (crate::behavior::action::PREPARE_TO_MOVE, Goal { target, ..unit.goal });
        assert_eq!(super::kill_score(&world, &unit), super::SCORE_BUILDER, "at the site");
        unit.chain.order = unit.goal;
        (unit.chain.tiles[0], unit.chain.count) = ((4, 4), 1);
        unit.chain.routed = Some((0, 0, 0));
        unit.goal = Goal { target: unit.chain.target(0), ..Goal::default() };
        assert!(unit.chain.head(&unit.goal).is_some(), "walking to the waypoint");
        assert_eq!(super::kill_score(&world, &unit), super::SCORE_BUILDER, "and on the way");
    }

    /// An explorer on its way to its place by an auto waypoint still scores half as much again
    /// (0042cd06 reads the order goal `+0x1ec`, 0042cd1e).
    #[test]
    fn an_explorer_on_a_waypoint_scores_as_an_explorer() {
        use crate::behavior::{Goal, Target};
        let mut fixture = fixture();
        fixture.classes[1].threat_value = 40;
        let mut world = fixture.world(9);
        let id = world.spawn(1, 1, 10.5, 12.5, None).unwrap();
        let mut unit = *world.unit(id).unwrap();
        assert_eq!(super::military_score(&world, &unit), -40, "its threat alone");
        let target = Target::Explore { x: 20, y: 12, window: 0, modes: 0, tried: 0 };
        unit.goal = Goal { target, ..unit.goal };
        assert_eq!(super::military_score(&world, &unit), -20, "half of it back");
        unit.chain.order = unit.goal;
        (unit.chain.tiles[0], unit.chain.count) = ((14, 12), 1);
        unit.chain.routed = Some((0, 0, 0));
        unit.goal = Goal { target: unit.chain.target(0), ..Goal::default() };
        assert!(unit.chain.head(&unit.goal).is_some(), "walking to the waypoint");
        assert_eq!(super::military_score(&world, &unit), -20, "and on the way");
    }

    /// `PickRandomHostilePlayer` (0047d99a) makes no defeat test: a defeated player we are at
    /// war with stays in the draw. With players 2 and 3 hostile and player 2 defeated, the
    /// draw is over both, so it takes the generator's step and can answer 2; with nobody
    /// hostile there is no draw.
    #[test]
    fn the_hostile_pick_keeps_defeated_players() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        world.set_war(1, 3, true);
        world.player_state_mut(2).defeated = true;
        let mut picks = [0u32; 4];
        for _ in 0..64 {
            let before = world.random_state();
            let enemy = super::random_hostile(&mut world, 1);
            assert_ne!(world.random_state(), before, "one draw");
            picks[usize::from(enemy)] += 1;
        }
        assert!(picks[2] > 0 && picks[3] > 0, "both drawn: {picks:?}");
        assert_eq!(picks[0] + picks[1], 0, "never the world or ourselves");
        world.set_war(1, 2, false);
        world.set_war(1, 3, false);
        let before = world.random_state();
        assert_eq!(super::random_hostile(&mut world, 1), 0, "nobody hostile: the world's player");
        assert_eq!(world.random_state(), before, "no draw");
    }

    /// A raid (`Raid_0047462a`): with room for defenders (attribute 20's half of four
    /// soldiers), player 1 draws its one hostile player, 2, and makes a group through
    /// `CreateAttackGroup(task, 1)`: the port's defence (mission kind 1) naming player 2, its
    /// land sub-group's request held by fighters at hand, taking no task (the raid's kind 1 is
    /// inactive) and posted to an area, so that its rally ends at a guard post. With nobody
    /// hostile the group is made against the world's player (0047d99a returns
    /// `DAT_00918374`).
    #[test]
    fn a_raid_makes_a_defence_group() {
        raid_against(true);
        raid_against(false);
    }

    fn raid_against(hostile: bool) {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[20] = Attribute { first: 0, second: 0, third: 0.5 };
        attributes[87] = Attribute { first: 100, second: 100, third: 0.0 };
        let roster = Roster { soldiers: [Some(1), None, None, None], ..ROSTER };
        let mut fixture = fixture();
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
        let mut world = fixture.world(9);
        // Four fighters the personnel holds (`computer::personnel`).
        for x in [8.5, 9.5, 10.5, 11.5] {
            let id = world.spawn(1, 1, x, 8.5, None).unwrap();
            world.personnel[1].insert(1, id);
        }
        world.spawn(2, 1, 20.5, 20.5, None).unwrap();
        world.set_war(1, 2, hostile);
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.favorite = Some(1);
        if !hostile {
            // The world's player when nobody is hostile (`DAT_00918374`, 0047d99a).
            let slot = computers.raid(&mut computer, &mut world).expect("a group");
            assert_eq!(world.groups.group(1, slot).enemy, 0, "naming the world's player");
            return;
        }
        let cap = u32::try_from(Computers::training_cap(&world, 1)).unwrap();
        assert_eq!(computers.room(&computer, &world), cap / 2, "half of the cap");
        let slot = computers.raid(&mut computer, &mut world).expect("a group");
        let group = world.groups.group(1, slot);
        let mission = Some(crate::computer::groups::Mission::Defend);
        assert_eq!((group.mission, group.enemy), (mission, 2), "a defence naming player 2");
        let land = world.groups.sub((1, slot, crate::computer::intelligence::LAND));
        assert!(land.held_count() > 0 && land.requested, "fighters at hand in its request");
        assert_eq!((land.kind, land.active), (0, false), "no task");
        assert_eq!(land.post, crate::computer::groups::POST_AREA, "posted to an area");
    }

    /// What defends already, as the room counts it (00475fe1, 00478c09, 00481c10): a sub-group
    /// of fighters by its members, one with a request by every slot of it, open or filled, and
    /// no transport. Half of a cap's military part of 40 is 20 places: three members leave 17, a
    /// request of one unit held and four still to come leaves 12, and a ferry takes nothing.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn the_room_counts_open_slots_and_no_transport() {
        use crate::computer::groups::{Group, Member, Mission, SubGroup};
        use crate::computer::intelligence::LAND;
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[20] = Attribute { first: 0, second: 0, third: 0.5 };
        let mut fixture = fixture();
        fixture.classes[1].population = 1;
        let mut world = fixture.world(9);
        world.set_population_limit(80);
        world.set_population_target(1, Some(40));
        let ids = [8.5, 9.5, 10.5, 11.5].map(|x| world.spawn(1, 1, x, 8.5, None).unwrap());
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let computer = computers.computer(&world, 1);
        assert_eq!(computers.room(&computer, &world), 20, "nobody defends");
        let mut sub = SubGroup::from(Head { id: 1, ..Head::EMPTY });
        for id in &ids[..3] {
            sub.members.push(Member { id: *id, ..Member::default() });
        }
        let guards = Group { mission: Some(Mission::Defend), ..Group::default() };
        world.groups.make((1, 0), guards, &[(LAND, sub.clone())]);
        assert_eq!(computers.room(&computer, &world), 17, "three of them");
        let ferries = (0..crate::computer::groups::SUBS)
            .find(|at| crate::computer::groups::is_ferry(*at))
            .expect("a transport's place");
        (sub.id, sub.carrier) = (2, 1);
        world.groups.make((1, 1), guards, &[(ferries, sub)]);
        assert_eq!(computers.room(&computer, &world), 17, "a transport does not defend");
        let head = Head { id: 3, ..Head::EMPTY };
        let mut asked = SubGroup::asking(head, &ids[3..], &[1; 4]);
        asked.members.push(Member { id: ids[3], ..Member::default() });
        world.groups.make((1, 2), guards, &[(LAND, asked)]);
        assert_eq!(computers.room(&computer, &world), 12, "one held and four to come");
    }

    /// The military's kill screen: with six citizens or fewer and four transports asked for at a
    /// full cap of ten, `population + 5 - cap` of population goes, the least threat first
    /// (0042cd06 gives the threat below zero, 00440075 puts the highest first), a unit under a
    /// fifth of its hit points before a sound one of its class, then the earlier on the player's
    /// list, and no citizen.
    #[test]
    fn the_weakest_go_when_citizens_are_few() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        (fixture.classes[2].unit_class, fixture.classes[2].population) = (6, 1);
        for (class, threat) in [(1, 10), (3, 40)] {
            fixture.classes[class].unit_class = 7; // fighters, whose collisions are on
            (fixture.classes[class].population, fixture.classes[class].threat_value) = (1, threat);
            fixture.classes[class].path_obstacle = true;
            fixture.classes[class].hit_points = 100;
        }
        let ferry =
            crate::classes::Class { unit_class: crate::transport::KINDS[0], ..fixture.classes[1] };
        fixture.classes.push(ferry);
        let ferry = u16::try_from(fixture.classes.len() - 1).expect("few classes");
        fixture.give_tech(ferry);
        let mut world = fixture.world(9);
        world.set_population_limit(20);
        world.set_population_target(1, Some(10));
        let mut spawn = |class, at: u8| {
            let (x, y) = (f32::from(at % 5), f32::from(at / 5));
            world.spawn(1, class, 14.5 + x * 2.0, 18.5 + y * 2.0, None).expect("room")
        };
        let citizens: Vec<u32> = (0..4).map(|at| spawn(2, at)).collect();
        let weak: Vec<u32> = (4..7).map(|at| spawn(1, at)).collect();
        let strong: Vec<u32> = (7..10).map(|at| spawn(3, at)).collect();
        let hurt = world.index_of(strong[0]).expect("made");
        world.unit_mut(hurt).hit_points = 1;
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[3].third = 0.4;
        let computers =
            Computers::new(&world, 1 << 1, &attributes, Roster::default(), Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        let wanted = super::super::Request { class: ferry, count: 4, ..Default::default() };
        (computer.requests[0], computer.request_count) = (wanted, 1);
        let score = |id| super::military_score(&world, world.unit(id).expect("alive"));
        assert_eq!((score(strong[1]), score(weak[0])), (-40, -10), "the threat below zero");
        assert_eq!(score(strong[0]), -12, "0.7 of it back");
        assert_eq!(computers.personnel_let_go(&mut computer, &mut world), 5, "10 + 5 - 10");
        assert_eq!(Computers::kill_swept(&mut computer, &mut world), 5, "at the think's end");
        let alive = |id: &&u32| world.unit(**id).is_some_and(|u| u.alive);
        assert_eq!(citizens.iter().filter(alive).count(), 4, "no citizen");
        assert_eq!(weak.iter().filter(alive).count(), 0, "the weak ones");
        let left: Vec<_> = strong.iter().filter(alive).collect();
        assert_eq!(left, [&strong[2]], "then the hurt one and the first of the sound");
    }
}

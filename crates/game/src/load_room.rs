//! Whether a file of the original's fits the port's stores.
//!
//! The original loads lists of any length (`EEComplexUnit::Restore` 005e191d,
//! `LoadGoalQueues_005f5bad`, whose count is a whole word), and the port's have bounds
//! **[port]**. In play an entry past one stops the game, since to go on without it would part the
//! game from the original's; a file with too many is refused here, before anything of it is
//! loaded. What is counted is what the load puts in the store, or more.
//!
//! The path of a unit off the map is not counted, for the load keeps none
//! (`crate::restore_path::path_of`): the port has such a unit follow its carrier. The original
//! stands it at (-10000, -10000) (`TakeUnitOffMap_005ef8a8`) and lays an airplane's path from
//! there as it waits in its Airport, thousands of waypoints to its goal: 2,468 of a P51's in
//! ten-seat game 1306, saved at tick 24,000.

use crate::computer::tasks::{TASKS_MAX, Task};
use crate::goal_queues::{GOALS_MAX, QUEUED_MAX};
use crate::patrol::GROUPS_MAX;
use crate::player_events::EVENTS_MAX;
use crate::queues::{ITEMS_MAX, QUEUE_MAX};
use crate::repair_sites::REPAIR_SITES_MAX;
use crate::unit_paths::{PATHS_MAX, POINTS_MAX};
use scenario::Error;
use scenario::computer_fields::GroupTask;
use scenario::persist::{List, SignedList};
use scenario::players::OFF_MAP;
use scenario::players_fields::{self as fields, ComplexUnit, GoalFields};

/// What a file's units hold of each store so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Held {
    /// Goals behind the heads of queue 0 (`crate::goal_queues`).
    goals: u64,
    /// Goals behind the heads of queues 1 to 3 (`crate::queue_tails`).
    tails: u64,
    /// Paths longer than a unit's own waypoints, and their points past those
    /// (`crate::unit_paths`).
    paths: u64,
    points: u64,
    /// Items in production queues (`crate::queues`).
    items: u64,
    /// Sites past a citizen's own (`crate::build_spill`).
    sites: u64,
    /// Airplanes in airports' queues (`crate::air_queues`).
    places: u64,
}

/// The lengths of one unit's lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Lists {
    goals: [u32; 4],
    waypoints: u32,
    items: u32,
    sites: u32,
}

impl Lists {
    /// The lists of `saved`, whose entry stands it on `tile`.
    fn of(tile: [i32; 2], saved: &ComplexUnit<'_>) -> Lists {
        let mut goals = [0u32; 4];
        for (count, queue) in goals.iter_mut().zip(saved.goal_queues.iter()) {
            *count = queue.goals.count();
        }
        // The item in production is beside the list of those that wait.
        let items = saved.production.count().saturating_add(1);
        // As the load asks whether it is held (`crate::original`).
        let held = tile.contains(&OFF_MAP);
        let waypoints = if held { 0 } else { saved.waypoints.count() };
        let sites = saved.list_2.count();
        assert!(items >= 1, "the one in production");
        Lists { goals, waypoints, items, sites }
    }

    /// Whether each list fits what one unit may have.
    fn fit(&self) -> bool {
        let within = |count: u32, most: usize| crate::map::index(count) <= most;
        within(self.goals[0].saturating_sub(1), QUEUED_MAX)
            && within(self.waypoints, crate::paths::PATH_TILES)
            && within(self.items, QUEUE_MAX)
    }
}

impl Held {
    fn add(&mut self, lists: &Lists) {
        let before = *self;
        let past = |count: u32, own: usize| u64::from(count).saturating_sub(own as u64);
        self.goals += past(lists.goals[0], 1);
        self.tails += lists.goals[1..].iter().map(|count| past(*count, 1)).sum::<u64>();
        let points = past(lists.waypoints, crate::units::WAYPOINTS_MAX);
        self.paths += u64::from(points > 0);
        self.points += points;
        // One with nothing waiting may have one in production, which all units would be too many
        // to count: a building with one alone is far below the room left ([`ITEMS_MAX`]).
        self.items += if lists.items > 1 { u64::from(lists.items) } else { 0 };
        self.sites += past(lists.sites, crate::behavior::BUILD_QUEUE_MAX);
        assert!(self.goals >= before.goals, "counted");
        assert!(self.points >= before.points, "counted");
    }

    fn fit(&self) -> bool {
        self.goals <= GOALS_MAX as u64
            && self.tails <= crate::queue_tails::TAILS_MAX as u64
            && self.paths <= PATHS_MAX as u64
            && self.points <= POINTS_MAX as u64
            && self.items <= ITEMS_MAX as u64
            && self.sites <= crate::build_spill::BUILD_SPILL_MAX as u64
            && self.places <= crate::air_queues::PLACES_MAX as u64
    }
}

/// The patrol groups the units' goals name, each once by its owner's slot and id: the load makes
/// one of `crate::patrol`'s for each, or fewer (`crate::restore_goals::make_groups`).
struct Named {
    groups: [(u32, u32); GROUPS_MAX],
    count: usize,
    /// The points of them all.
    points: usize,
}

impl Named {
    const NONE: Named = Named { groups: [(0, 0); GROUPS_MAX], count: 0, points: 0 };

    /// Counts the groups of `player`, in `slot`, that the goals of `saved` name; refused when they
    /// are more than the port's table holds, or have more points together than it has room for.
    fn add(
        &mut self,
        (slot, player): (u32, &fields::Player<'_>),
        saved: &ComplexUnit<'_>,
    ) -> Result<(), Error> {
        let before = self.count;
        for goal in saved.goal_queues.iter().flat_map(|queue| queue.goals.iter()) {
            let GoalFields::Patrol { first, .. } = goal.fields else { continue };
            if self.groups[..self.count].contains(&(slot, first)) {
                continue;
            }
            // A group the player lacks fails the goal, as the original's does.
            let Some(group) = player.player.groups.iter().find(|g| g.word == first) else {
                continue;
            };
            let points = self.points + crate::map::index(group.units.count());
            if points > crate::patrol::POINTS_MAX || self.count == GROUPS_MAX {
                return Err(Error::TooLarge);
            }
            self.groups[self.count] = (slot, first);
            self.count += 1;
            self.points = points;
        }
        assert!(self.count >= before, "counted");
        assert!(self.count <= GROUPS_MAX, "a bounded table");
        Ok(())
    }
}

/// Refuses a computer player's attack groups when they, its requests, or the route or the refused
/// landings of one of their sub-groups are more than the port keeps (`crate::computer::groups`).
fn groups_fit(combat: &scenario::computer_fields::CombatManager<'_>) -> Result<(), Error> {
    use crate::computer::groups::{GROUPS_MAX, USED_MAX, store::KEPT_MAX};
    let within = |count: u32, most: usize| crate::map::index(count) <= most;
    let lists = |sub: &scenario::computer_fields::SubGroup<'_>| {
        within(sub.common.spots.count(), crate::computer::land_route::LEGS_MAX)
            && sub.land.is_none_or(|land| within(land.spots.count(), USED_MAX))
    };
    let fits = within(combat.requests.count(), KEPT_MAX)
        && within(combat.groups.count(), GROUPS_MAX)
        && combat.groups.iter().all(|group| group.subgroups.iter().all(|sub| lists(&sub)));
    assert!(fits || combat.requests.count() + combat.groups.count() > 0, "none fit");
    if fits { Ok(()) } else { Err(Error::TooLarge) }
}

/// Refuses a computer player's task list (`crate::computer::tasks`) that has no room beside the
/// `total` tasks of the players before it, or with a task of a kind or a mode the original never
/// lists; counts it into `total`.
fn tasks_fit(tasks: &SignedList<'_, GroupTask>, total: &mut u64) -> Result<(), Error> {
    *total += u64::from(tasks.count());
    if *total > TASKS_MAX as u64 {
        return Err(Error::TooLarge);
    }
    let known = tasks.iter().all(|task| Task::listed_kind(&task));
    assert!(tasks.count() > 0 || known, "an empty list fits");
    if known { Ok(()) } else { Err(Error::Unsupported) }
}

/// Refuses a player's herds (`crate::herds`) that have no room beside the `total` of the players
/// before it, or one with more members than a herd holds; counts them into `total`.
fn herds_fit(herds: &List<'_, fields::Objective<'_>>, total: &mut u64) -> Result<(), Error> {
    use crate::herds::{HERDS_MAX, MEMBERS_MAX};
    *total += u64::from(herds.count());
    let within = herds.iter().all(|herd| crate::map::index(herd.units.count()) <= MEMBERS_MAX);
    assert!(herds.count() > 0 || within, "none fit");
    if *total <= HERDS_MAX as u64 && within { Ok(()) } else { Err(Error::TooLarge) }
}

/// Refuses a computer player's explorers, or its requests for some (`crate::computer::explore`),
/// more than the port keeps.
fn explorers_fit(explorers: u32, requests: u32) -> Result<(), Error> {
    use crate::computer::explore::EXPLORERS_MAX;
    use crate::computer::personnel::EXPLORE_REQUESTS_LOADED_MAX;
    const { assert!(EXPLORE_REQUESTS_LOADED_MAX < EXPLORERS_MAX, "a request makes one") };
    let within = |count: u32, most: usize| crate::map::index(count) <= most;
    if within(explorers, EXPLORERS_MAX) && within(requests, EXPLORE_REQUESTS_LOADED_MAX) {
        return Ok(());
    }
    assert!(explorers > 0 || requests > 0, "none fit");
    Err(Error::TooLarge)
}

/// Refuses a computer player whose lists are longer than the port keeps. Every entry counts, those
/// that the load would leave out too.
fn computer_fits(computer: &scenario::computer_fields::Computer<'_>) -> Result<(), Error> {
    use crate::computer::{REQUESTS_MAX, aid, centers, personnel, research, respond, walls};
    let civilization = &computer.civilization;
    let requests = civilization.places.iter().map(|queue| u64::from(queue.count())).sum::<u64>()
        + civilization.classes.iter().map(|list| u64::from(list.count())).sum::<u64>();
    let queued = civilization.lists_c.iter().map(|queue| u64::from(queue.count())).sum::<u64>();
    let within = |count: u32, most: usize| crate::map::index(count) <= most;
    let mut packages = computer.combat.packages.iter().filter_map(|saved| saved.package);
    let fits = requests <= REQUESTS_MAX as u64
        && queued <= research::QUEUED_MAX as u64
        && within(civilization.list_c.count(), research::CANDIDATES_MAX)
        && within(civilization.pairs_g.count(), walls::PAIRS_MAX)
        && within(civilization.list_g.count(), walls::PIECES_MAX)
        && within(computer.groups.count(), centers::CENTERS_MAX)
        && computer.groups.iter().all(|center| within(center.units.count(), centers::SITES_MAX))
        && within(computer.combat.pairs.count(), personnel::POOL_MAX)
        && within(computer.combat.list_b.count(), respond::CELLS_MAX)
        && within(computer.combat.packages.count(), aid::PACKAGES_MAX)
        && packages.all(|(ids, _)| within(ids.count(), aid::PACKAGE_IDS_MAX));
    assert!(requests >= u64::from(civilization.places.iter().any(|q| q.count() > 0)), "counted");
    if fits { Ok(()) } else { Err(Error::TooLarge) }
}

/// Refuses `chunk` (an unpacked players chunk) when it holds more than the port has room for.
pub(crate) fn check(chunk: &[u8]) -> Result<(), Error> {
    let read = fields::read(chunk)?;
    let (mut held, mut patrols) = (Held::default(), Named::NONE);
    let (mut tasks, mut sites, mut herds) = (0u64, 0u64, 0u64);
    for (slot, player) in (0u32..).zip(read.players.iter()) {
        // Every building of a player's brings its towns a tile at most (`crate::town_list`); the
        // world's own, the first, has none.
        let buckets = player.player.roster.buckets.iter();
        let units = buckets.map(|bucket| u64::from(bucket.count())).sum::<u64>();
        if slot > 0 && units > crate::town_list::TILES_MAX as u64 {
            return Err(Error::TooLarge);
        }
        for bucket in player.player.roster.buckets.iter() {
            for unit in bucket.iter() {
                let Some(saved) = unit.complex_unit else { continue };
                let lists = Lists::of(unit.rts.tile, &saved);
                if !lists.fit() {
                    return Err(Error::TooLarge);
                }
                held.add(&lists);
                patrols.add((slot, &player), &saved)?;
            }
        }
        herds_fit(&player.player.objectives, &mut herds)?;
        // Its attack events and its repair sites (`EEPlayer::Load` steps 23 and 19).
        sites += u64::from(player.player.list_19.count());
        if u64::from(player.player.events.count()) > EVENTS_MAX as u64
            || sites > REPAIR_SITES_MAX as u64
        {
            return Err(Error::TooLarge);
        }
        if let Some(computer) = &player.computer {
            groups_fit(&computer.combat)?;
            tasks_fit(&computer.combat.tasks, &mut tasks)?;
            explorers_fit(computer.explored.count(), computer.exploration_list.count())?;
            computer_fits(computer)?;
        }
        for control in player.player.air_traffic.iter() {
            held.places += control.keys.iter().map(|k| u64::from(k.pairs.count())).sum::<u64>();
        }
    }
    if held.fit() { Ok(()) } else { Err(Error::TooLarge) }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use scenario::persist::{Field, List, SignedList, measure};
    use scenario::players_fields::Waypoint;

    /// The patrol groups the goals name are counted once each, whoever's goal it is, one of each
    /// owner's: as many as the port's table holds fit and one more does not. Groups with as many
    /// points together as the port has room for fit, one of 65 among them, and with a point more
    /// do not, unless no goal names it.
    #[test]
    fn a_files_patrol_groups_fit_to_the_bound() {
        let bytes = |measured: Result<u32, Error>| crate::map::index(measured.unwrap());
        // The groups' ids are 0 on; the last has `points` points and the others none.
        let refused = |(count, goals): (usize, usize), points: usize| {
            let (ids, mut units) = (std::vec![7u32; points], std::vec![0u8; 4 * points]);
            let units = List::encode(&ids, &mut units).unwrap();
            let group = |at: usize| fields::Group {
                word: u32::try_from(at).unwrap(),
                units: if at + 1 == count { units } else { List::EMPTY },
                flag: 0,
            };
            let groups: std::vec::Vec<_> = (0..count).map(group).collect();
            let mut room = std::vec![0u8; 9 * count + 4 * points];
            let mut player = fields::Player::blank();
            player.player.groups = List::encode(&groups, &mut room).unwrap();
            let mut patrols = Named::NONE;
            let mut result = Ok(());
            for (slot, at) in (1..3).flat_map(|slot| (0..goals).map(move |at| (slot, at))) {
                let mut goal = fields::Goal { kind: 9, ..fields::Goal::blank() };
                let first = u32::try_from(at / 2).unwrap();
                goal.fields = GoalFields::Patrol { first, second: 7, flag: 1 };
                let mut buffer = std::vec![0u8; bytes(measure(&goal))];
                let mut queue = fields::GoalQueue::blank();
                queue.goals = List::encode(&[goal], &mut buffer).unwrap();
                let mut queues = std::vec![0u8; bytes(measure(&queue))];
                let mut saved = ComplexUnit::blank();
                saved.goal_queues = List::encode(&[queue], &mut queues).unwrap();
                result = result.and_then(|()| patrols.add((slot, &player), &saved));
            }
            result == Err(Error::TooLarge)
        };
        let (most, half) = (crate::patrol::POINTS_MAX, GROUPS_MAX / 2);
        assert!(!refused((half, 2 * half), 1), "a full table, each named twice");
        assert!(refused((half + 1, 2 * half + 2), 1), "one more");
        assert!(!refused((2, 4), 65), "a point past the port's old bound");
        assert!(!refused((2, 4), most / 2), "two owners' groups, all the points");
        assert!(refused((2, 4), most / 2 + 1), "a point more");
        assert!(!refused((2, 2), most + 1), "which no goal names");
    }

    /// The players' herds are counted together: as many as the port keeps fit and one more does
    /// not, nor does one with more members than a herd holds.
    #[test]
    fn a_files_herds_fit_to_the_bound() {
        use crate::herds::{HERDS_MAX, MEMBERS_MAX};
        let fits = |herds: usize, members: usize| {
            let (ids, mut units) = (std::vec![7u32; members], std::vec![0u8; 4 * members]);
            let units = List::encode(&ids, &mut units).unwrap();
            let herd = fields::Objective { units, ..fields::Objective::blank() };
            let size = crate::map::index(measure(&herd).unwrap());
            let mut room = std::vec![0u8; size * herds];
            let listed = List::encode(&std::vec![herd; herds], &mut room).unwrap();
            let mut total = 0;
            herds_fit(&listed, &mut total).and_then(|()| herds_fit(&listed, &mut total))
        };
        assert_eq!(fits(HERDS_MAX / 2, MEMBERS_MAX), Ok(()), "two players' full tables");
        assert_eq!(fits(HERDS_MAX / 2 + 1, 1), Err(Error::TooLarge), "two herds more");
        assert_eq!(fits(1, MEMBERS_MAX + 1), Err(Error::TooLarge), "a member more");
    }

    /// An airplane aboard an Airport, off the map, with the 2,468 waypoints NeoEE saved of one
    /// (ten-seat game 1306, tick 24,000) fits, since the load keeps no path of it; standing on
    /// the map, one with a waypoint past a path's most does not, and with the most it does.
    #[test]
    fn a_path_from_off_the_map_is_not_counted() {
        let most = crate::paths::PATH_TILES;
        let on_map = [40, 41];
        for (tile, count, fits) in [
            ([OFF_MAP; 2], 2468, true),
            (on_map, 2468, false),
            (on_map, most + 1, false),
            (on_map, most, true),
        ] {
            let waypoints = std::vec![Waypoint::blank(); count];
            let mut buffer = std::vec![0u8; 20 * count];
            let mut saved = ComplexUnit::blank();
            saved.waypoints = SignedList::encode(&waypoints, &mut buffer).expect("a list");
            assert_eq!(crate::map::index(saved.waypoints.count()), count, "as written");
            assert_eq!(Lists::of(tile, &saved).fit(), fits, "{count} from {tile:?}");
        }
    }

    /// A unit's lists fit up to its own most and not one past it.
    #[test]
    fn one_units_lists_fit_to_the_bound() {
        let most = |count: usize| u32::try_from(count).unwrap();
        let goals = |count| Lists { goals: [count, 0, 0, 0], ..Lists::default() };
        assert!(goals(most(QUEUED_MAX) + 1).fit(), "the head and a whole queue behind it");
        assert!(!goals(most(QUEUED_MAX) + 2).fit(), "one more");
        let waypoints = |count| Lists { waypoints: count, ..Lists::default() };
        assert!(waypoints(most(crate::paths::PATH_TILES)).fit());
        assert!(!waypoints(most(crate::paths::PATH_TILES) + 1).fit());
        let items = |count| Lists { items: count, ..Lists::default() };
        assert!(items(most(QUEUE_MAX)).fit());
        assert!(!items(most(QUEUE_MAX) + 1).fit());
    }

    /// All the units' together fit each store up to its bound and not one past it, whatever a
    /// unit keeps itself left out: the head of a queue, sixteen waypoints, eight sites.
    #[test]
    fn a_files_lists_fit_to_the_bound() {
        type Field = fn(&mut Held) -> &mut u64;
        let bounds: [(Field, usize); 7] = [
            (|h| &mut h.goals, GOALS_MAX),
            (|h| &mut h.tails, crate::queue_tails::TAILS_MAX),
            (|h| &mut h.paths, PATHS_MAX),
            (|h| &mut h.points, POINTS_MAX),
            (|h| &mut h.items, ITEMS_MAX),
            (|h| &mut h.sites, crate::build_spill::BUILD_SPILL_MAX),
            (|h| &mut h.places, crate::air_queues::PLACES_MAX),
        ];
        for (field, most) in bounds {
            let mut held = Held::default();
            *field(&mut held) = most as u64;
            assert!(held.fit(), "{most} fit");
            *field(&mut held) += 1;
            assert!(!held.fit(), "{most} and one more do not");
        }
        let mut held = Held::default();
        held.add(&Lists { goals: [5, 3, 0, 1], waypoints: 20, items: 4, sites: 10 });
        let expected =
            Held { goals: 4, tails: 2, paths: 1, points: 4, items: 4, sites: 2, places: 0 };
        assert_eq!(held, expected);
        held.add(&Lists { goals: [1, 1, 1, 1], waypoints: 16, items: 1, sites: 8 });
        assert_eq!(held, expected, "all of it the unit's own, and nothing in production");
    }

    /// The explorers and their requests fit up to the port's bounds, and one more of either does
    /// not.
    #[test]
    fn explorers_fit_to_the_bound() {
        use crate::computer::{explore, personnel};
        let explorers = u32::try_from(explore::EXPLORERS_MAX).unwrap();
        let requests = u32::try_from(personnel::EXPLORE_REQUESTS_LOADED_MAX).unwrap();
        assert_eq!(explorers_fit(0, 0), Ok(()));
        assert_eq!(explorers_fit(explorers, requests), Ok(()));
        assert_eq!(explorers_fit(explorers + 1, 0), Err(Error::TooLarge));
        assert_eq!(explorers_fit(0, requests + 1), Err(Error::TooLarge));
    }

    /// A computer player's attack groups fit with as many requests, legs of a route and refused
    /// landings as the port keeps, and one more of any does not.
    #[test]
    fn attack_groups_fit_to_the_bound() {
        use crate::computer::groups::{USED_MAX, store::KEPT_MAX};
        use crate::computer::land_route::LEGS_MAX;
        use scenario::computer_fields::{
            AttackGroup, CombatManager, LandPart, Request, Spot, SubGroup, SubGroupCommon,
        };
        const { assert!(LEGS_MAX < USED_MAX && KEPT_MAX < USED_MAX, "one array holds each") };
        let spots = std::vec![Spot::blank(); USED_MAX + 1];
        let requests = std::vec![Request::blank(); KEPT_MAX + 1];
        for (legs, landings, asked, fits) in [
            (LEGS_MAX, USED_MAX, KEPT_MAX, true),
            (LEGS_MAX + 1, 0, 0, false),
            (0, USED_MAX + 1, 0, false),
            (0, 0, KEPT_MAX + 1, false),
        ] {
            // An encoded list fills its buffer exactly.
            fn room<'a, T: Field<'a>>(items: &[T]) -> std::vec::Vec<u8> {
                let bytes = items.iter().map(|item| measure(item).unwrap()).sum::<u32>();
                std::vec![0u8; crate::map::index(bytes)]
            }
            let (mut route, mut used) = (room(&spots[..legs]), room(&spots[..landings]));
            let common = SubGroupCommon {
                spots: List::encode(&spots[..legs], &mut route).expect("a route"),
                ..SubGroupCommon::blank()
            };
            let landed = List::encode(&spots[..landings], &mut used).expect("landings");
            let land = Some(LandPart { spots: landed, ..LandPart::blank() });
            let sub = SubGroup { kind: 0, common, land, transport: None };
            let mut subs = room(&[sub]);
            let subgroups = List::encode(&[sub], &mut subs).expect("a sub-group");
            let group = AttackGroup { subgroups, ..AttackGroup::blank() };
            let (mut groups, mut rest) = (room(&[group]), room(&requests[..asked]));
            let combat = CombatManager {
                groups: List::encode(&[group], &mut groups).expect("a group"),
                requests: List::encode(&requests[..asked], &mut rest).expect("requests"),
                ..CombatManager::blank()
            };
            let expected = if fits { Ok(()) } else { Err(Error::TooLarge) };
            assert_eq!(groups_fit(&combat), expected, "{legs} legs, {landings}, {asked}");
        }
    }

    /// A task list fits beside the other players' up to the port's bound, and a task of another kind or mode does not.
    #[test]
    fn a_task_list_fits_to_the_bound() {
        let blank = GroupTask::blank();
        let task = GroupTask { signed: [1, 2], ..blank };
        for (task, others, fits) in [
            (task, TASKS_MAX - 2, Ok(())),
            (task, TASKS_MAX - 1, Err(Error::TooLarge)),
            (GroupTask { signed: [7, 2], ..blank }, 0, Ok(())),
            (GroupTask { signed: [2, 2], ..blank }, 0, Err(Error::Unsupported)),
            (GroupTask { signed: [1, 1], ..blank }, 0, Err(Error::Unsupported)),
        ] {
            let mut buffer = [0u8; 42 * 2];
            let list = SignedList::encode(&[task; 2], &mut buffer).expect("a list");
            let mut total = others as u64;
            assert_eq!(tasks_fit(&list, &mut total), fits, "beside {others}: {:?}", task.signed);
        }
    }

    /// A computer player's lists fit up to the port's bounds and not one past them: its cells hit,
    /// its centers, and one center's sites.
    #[test]
    fn a_computer_players_lists_fit_to_the_bound() {
        use crate::computer::{centers, respond};
        use scenario::computer_fields::{Computer, ComputerGroup};
        let refused = |cells: usize, groups: usize, sites: usize| {
            let (ids, mut site_bytes) = (std::vec![7u32; sites], std::vec![0u8; 4 * sites]);
            let units = List::encode(&ids, &mut site_bytes).unwrap();
            let center = ComputerGroup { units, ..ComputerGroup::blank() };
            let mut group_bytes = std::vec![0u8; bytes(measure(&center)) * groups];
            let mut cell_bytes = std::vec![0u8; 12 * cells];
            let mut computer = Computer::blank();
            let listed = std::vec![center; groups];
            computer.groups = List::encode(&listed, &mut group_bytes).unwrap();
            computer.combat.list_b =
                SignedList::encode(&std::vec![[1i32; 3]; cells], &mut cell_bytes).unwrap();
            computer_fits(&computer) == Err(Error::TooLarge)
        };
        fn bytes(measured: Result<u32, Error>) -> usize {
            crate::map::index(measured.unwrap())
        }
        assert!(!refused(0, 0, 0), "none");
        assert!(!refused(respond::CELLS_MAX, 0, 0) && refused(respond::CELLS_MAX + 1, 0, 0));
        assert!(!refused(0, centers::CENTERS_MAX, 1) && refused(0, centers::CENTERS_MAX + 1, 1));
        assert!(!refused(0, 1, centers::SITES_MAX) && refused(0, 1, centers::SITES_MAX + 1));
    }
}

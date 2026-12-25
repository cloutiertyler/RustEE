//! Pieces of the game's set-up (`EEWorld::SetUpGame_0052e7c8`, `notes/world.md` 7) that stand
//! apart from the start's own modules (`crate::start`, `crate::computer_restart`).
//!
//! - **The players' passes** ([`World::set_up_players`]): in slot order, a player with no AI
//!   asks its towns for their groups (the load made them, so only a test's towns make points
//!   here), and a computer player's restart sends its pool off (neoee-10's draws 53 to 79
//!   return to `SetUpGame`, `crate::computer_restart`).
//! - **The options' range** (`FUN_00524b8f`, as the options are assigned): a population limit
//!   above `dbworld` row 26's second integer is put back to its first, not capped
//!   ([`options_population_limit`], with NeoEE's row); so is every other word out of its range
//!   ([`assign_checked`]).
//! - **The revealed map** (the game-state record's `+0x501`, which the lobby's options set from
//!   their reveal flag `+0x403`, 005259xx at part-027 3936): after the players and their units
//!   are made, every tile of the grid that has a tile (`+0x1816d4`), row by row, is seen and
//!   then unseen by every player from 1 (`EEPlayer::AddOwnSight` 00559241, then
//!   `UnseeTileAndCreateDoppelgangers_00555f97`), so a tile no one saw becomes explored and
//!   counts as explored in statistic 24, and a tile in sight keeps its count
//!   ([`World::reveal_map`]). The renderer's own counter is raised and lowered the same way.

use crate::world::World;

/// `dbworld` row 26 as NeoEE's data has it (200 and 4000, where the base game's is 50 and
/// 1200): the population limit's range, its first integer the value a limit past the second
/// takes. NeoEE's stands for both games, since a base game writes and sends no limit past 1200,
/// its own check having put it back already, while NeoEE's games hold 1500 to 4000 (every one
/// of the user's saves).
const POPULATION_LIMIT_RESET: u32 = 200;
const POPULATION_LIMIT_MAX: u32 = 4000;
const _: () = assert!(POPULATION_LIMIT_RESET < POPULATION_LIMIT_MAX, "a range");

/// The population limit the options keep of `limit` (`FUN_00524b8f`: above the range's top it
/// becomes the range's first value).
pub fn options_population_limit(limit: u32) -> u32 {
    let kept = if limit > POPULATION_LIMIT_MAX { POPULATION_LIMIT_RESET } else { limit };
    assert!(kept <= POPULATION_LIMIT_MAX, "within the range");
    assert!(kept == limit || kept == POPULATION_LIMIT_RESET, "kept or put back");
    kept
}

/// The most wonders a victory asks for (`dbworld` row 77, the world's constants `+0x87c`), as
/// NeoEE's data has it.
const WONDERS_LIMIT: u32 = crate::victory::WONDERS_MAX as u32;
/// The last epoch, and the starting epoch that stands for a random one.
const EPOCH_LAST: i32 = 13;
const EPOCH_RANDOM: i32 = 14;

/// The options' ten words, in the header's order (`notes/players.md` 6), as a game takes them
/// (`EEGameOptions::AssignChecked_00524b8f`): a word out of its range goes back to a value of
/// its own. The map's kind (word 1, below 5), the variant (word 2, below `variants`), the
/// starting resources (word 6, below `resources`), the wonders (word 8, at most 30), the
/// difficulty (word 9, below 3) and the starting epoch (word 4, below 15, signed) go to 0; the
/// speed (word 0, below 4) and the map's size (word 3, below 6) to 1; the population limit
/// (word 7) as [`options_population_limit`]; and an ending epoch (word 5) past 13, or before a
/// starting one that is not the random one, to the starting epoch kept.
/// `EEGameOptions::Load_0052501a` makes the variant's and the resources' tests as it reads.
pub fn assign_checked(words: [u32; 10], resources: u32, variants: u32) -> [u32; 10] {
    let below = |word: u32, limit: u32, other: u32| if word < limit { word } else { other };
    #[allow(clippy::cast_possible_wrap, reason = "the original compares them signed")]
    let (start, end) = (words[4] as i32, words[5] as i32);
    let kept_start = if start <= EPOCH_RANDOM { words[4] } else { 0 };
    let moved = end > EPOCH_LAST || (start != EPOCH_RANDOM && end < start);
    let kept = [
        below(words[0], 4, 1),
        below(words[1], 5, 0),
        below(words[2], variants, 0),
        below(words[3], 6, 1),
        kept_start,
        if moved { kept_start } else { words[5] },
        below(words[6], resources, 0),
        options_population_limit(words[7]),
        below(words[8], WONDERS_LIMIT + 1, 0),
        below(words[9], 3, 0),
    ];
    assert!(kept[8] <= WONDERS_LIMIT, "within the range");
    assert!(kept[2] == 0 || kept[2] < variants, "a variant of the list");
    assert!(kept[6] == 0 || kept[6] < resources, "a preset of the list");
    kept
}

impl World<'_> {
    /// The set-up's passes over the players (`SetUpGame_0052e7c8`), for a file loaded,
    /// before the start (`crate::start`):
    ///
    /// 1. after the pending paths are reissued, each player from 1: one with no AI
    ///    (`+0x9b4`) refreshes its towns' patrol groups (its slot 36,
    ///    `EEPlayer::RefreshTownGroups` 0055c7c0, [`World::refresh_town_groups`]), each new point
    ///    with its three draws; a computer player runs its AI's slot 55, which sends no one
    ///    while the game's start flag is down (`World::restart_computers`) and draws nothing;
    /// 2. after `NotifyPlayersLoaded`, each player from 0: `EEPlayer::RestartTowns` (00559117:
    ///    every town from the last, `EETown::UpdateNearAdjacentAreaFlag_004a6bca`, the town's
    ///    near-water flag `+0x98`, no draw) and `CreatePatrolGroupsForUnits_0055c631` (the
    ///    units of `+0x898`, from the back: a patrol of the town's group from its point nearest
    ///    the unit). The port derives the flag with the towns it rebuilds
    ///    (`computer::towns::water_within_reach`). `+0x898` holds the units whose saved patrol
    ///    goal, in any goal queue, did not resolve (`ResolveReferences` 005e6024: `EEUGPatrol`'s
    ///    slot 20, 00615867, answers 3, and `FUN_0055495e` appends the unit once); the port
    ///    finds them in the records (`crate::restore::patrols_at_set_up`);
    /// 3. then `KillStrandedUnits` (00557585), which the port runs with the load
    ///    (`game::original`); it draws nothing and kills no building, so no town sees it.
    ///
    /// Returns the town points the set-up made.
    pub(crate) fn set_up_players(&mut self, players_chunk: &[u8]) -> u32 {
        let before = self.town_points().len();
        let with_ai = self.loaded_with_ai(players_chunk);
        // Players 1 to the players in use (`DAT_009183cc`), in slot order: a player with no AI
        // its slot 36, a computer player its AI's slot 55, whose pool is sent off now (the
        // start flag stands raised through the load, `crate::computer_restart`).
        let players = self.players_in_use.min(self.player_count());
        for player in 1..players {
            if with_ai[usize::from(player)] {
                self.restart_computer(players_chunk, player);
            } else {
                self.refresh_town_groups(player);
            }
        }
        let made = self.town_points().len() - before;
        assert!(self.town_points()[before..].iter().all(|p| !with_ai[usize::from(p.owner)]));
        assert!(made <= crate::start::TOWN_POINTS_MAX, "a bounded table");
        u32::try_from(made).expect("a bounded table")
    }

    /// One unit's turn in `CreatePatrolGroupsForUnits_0055c631`, which walks each player's list
    /// of units (`+0x898`, in the order appended) from the back and then empties it: a living
    /// unit not frozen (`+0x33b`) whose town (`World::town_group_of`) has a patrol group gets a
    /// patrol of that group from its point nearest the unit (`NearestPatrolPoint_005526e3`,
    /// `EEUGPatrol(group, point, 1)`, a one-unit active group with action 8013, as the Patrol
    /// order gives it). Two units of one town share the town's group. A unit the port runs
    /// without a script (action 0) keeps no goal and gets none: the original has no such unit,
    /// and with the user's data every class's script runs (`notes/world.md` 7). Returns whether
    /// it got one.
    pub(crate) fn give_town_patrol(&mut self, index: u32) -> bool {
        assert!(index < self.unit_count, "a unit of the world");
        let unit = self.units()[crate::map::index(index)];
        let given = unit.alive && !unit.frozen && unit.action != 0 && self.patrol_town(index);
        assert!(!given || unit.alive, "the living patrol");
        given
    }

    /// The revealed map's set-up (`SetUpGame_0052e7c8` with the record's `+0x501`): every
    /// tile on the map, row by row and along each row, seen and then unseen by each player
    /// from 1, its first sights counted as tiles explored. Returns the tiles revealed.
    pub fn reveal_map(&mut self) -> u32 {
        let side = self.map.side();
        let players = self.player_count();
        let mut revealed = 0u32;
        for y in 0..side {
            for x in 0..side {
                if self.map.tile(x, y).is_none() {
                    continue;
                }
                revealed += 1;
                for player in 1..players {
                    let before = self.map.first_sights(u32::from(player));
                    self.map.stamp_tile(u32::from(player), x, y, true);
                    self.count_explored(player, before);
                    self.map.stamp_tile(u32::from(player), x, y, false);
                }
            }
        }
        // The unseeing leaves an image of every building out of sight (0052edc7).
        self.assume_fog_images();
        assert!(revealed <= side * side, "tiles of the map");
        assert!(players <= u8::try_from(crate::world::PLAYER_COUNT_MAX).unwrap_or(u8::MAX));
        revealed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// The options keep a limit within NeoEE's range and put one past 4000 back to 200.
    #[test]
    fn a_limit_past_the_range_goes_back_to_its_first() {
        assert_eq!(options_population_limit(334), 334);
        assert_eq!(options_population_limit(3500), 3500, "the user's own games");
        assert_eq!(options_population_limit(4000), 4000);
        assert_eq!(options_population_limit(4001), 200);
        assert_eq!(options_population_limit(0), 0);
    }

    /// `AssignChecked_00524b8f`: words in range stay; each one out of it goes to its own value,
    /// the ending epoch to the starting one, which the random start (14) does not hold back.
    #[test]
    fn options_out_of_range_go_back_to_their_defaults() {
        let good = [3, 4, 2, 5, 14, 2, 5, 4000, 30, 2];
        assert_eq!(assign_checked(good, 6, 3), good, "every word at its limit");
        let bad = [4, 5, 3, 6, 15, 14, 6, 4001, 31, 3];
        assert_eq!(assign_checked(bad, 6, 3), [1, 0, 0, 1, 0, 0, 0, 200, 0, 0]);
        let early = [1, 1, 0, 1, 9, 4, 0, 50, 3, 1];
        assert_eq!(assign_checked(early, 6, 3)[4..6], [9, 9], "no end before the start");
    }

    /// A player with no AI gives its town its patrol points at the set-up (`RefreshTownGroups`,
    /// three draws a point), and the start then makes none for it (it finds the
    /// group): a town of two Town Centers six tiles apart has two points, made once, and the
    /// start draws nothing more. Checked by the table and the generator's steps.
    #[test]
    fn a_player_with_no_ai_makes_its_town_points_at_the_set_up() {
        let with_points = |fixture: &mut Fixture| {
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            fixture.classes[point].present = true;
            fixture.classes[point].hit_points = 1;
            // The Town Center stands as a building (unit class 2).
            fixture.classes[4].unit_class = 2;
        };
        let mut fixture = Fixture::new();
        with_points(&mut fixture);
        let mut world = fixture.world(3);
        world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        world.spawn(1, 4, 11.5, 5.5, None).unwrap();
        world.load_towns();
        // No chunk reads, so no player has an AI.
        let chunk: [u8; 0] = [];
        let start = world.random_state();
        assert_eq!(world.set_up_players(&chunk), 2, "a point on each end of the hull");
        let owners: [u8; 2] = core::array::from_fn(|p| world.town_points()[p].owner);
        assert_eq!(owners, [1, 1], "the player's own");
        let after_set_up = world.random_state();
        assert_ne!(after_set_up, start, "the points drew");
        world.start_loaded_game(&chunk);
        assert_eq!(world.town_points().len(), 2, "the start makes none for it");
        assert_eq!(world.random_state(), after_set_up, "and draws nothing");
    }

    /// `CreatePatrolGroupsForUnits_0055c631`: a soldier of player 1 standing near its town of
    /// two Town Centers, whose points the set-up made, patrols the town's group, walking
    /// first to the point nearest it; a second soldier shares the group; a frozen one gets
    /// nothing. The town's
    /// group adds nothing to the original's checksum: its points are the town points.
    #[test]
    fn units_whose_patrol_did_not_resolve_patrol_their_town() {
        let tweak = |fixture: &mut Fixture| {
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            fixture.classes[point].present = true;
            fixture.classes[point].hit_points = 1;
            fixture.classes[4].unit_class = 2;
        };
        crate::behavior::tests::with_script_and(0, tweak, |world| {
            world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            world.spawn(1, 4, 11.5, 5.5, None).unwrap();
            world.load_towns();
            let chunk: [u8; 0] = [];
            assert_eq!(world.set_up_players(&chunk), 2, "two points");
            let term = world.patrol_points_term();
            let near = world.spawn(1, 1, 10.5, 7.5, None).unwrap();
            let other = world.spawn(1, 1, 6.5, 7.5, None).unwrap();
            let frozen = world.spawn(1, 1, 7.5, 7.5, None).unwrap();
            let index = |world: &World<'_>, id| world.index_of(id).unwrap();
            let frozen_index = index(world, frozen);
            world.freeze(frozen_index, true);
            let units = [index(world, near), index(world, other), frozen_index];
            let given = units.iter().rev().filter(|at| world.give_town_patrol(**at)).count();
            assert_eq!(given, 2, "the frozen one waits");
            assert!(world.patrols.iter().all(|g| g.live || g.count == 0), "free slots are empty");
            // The order: a patrol already walking holds an auto waypoint at its head.
            let target = |world: &World<'_>, id| world.unit(id).unwrap().order_goal().target;
            let crate::behavior::Target::Patrol { group, point, .. } = target(world, near) else {
                panic!("a patrol: {:?}", world.unit(near).unwrap().order_goal());
            };
            let crate::behavior::Target::Patrol { group: shared, .. } = target(world, other) else {
                panic!("a patrol");
            };
            assert_eq!(group, shared, "one town, one group");
            let chain = world.patrols[usize::from(group)];
            assert!(chain.town && chain.closed && chain.count == 2, "the town's loop");
            let distance =
                |p: (u16, u16)| (i32::from(p.0) - 10).pow(2) + (i32::from(p.1) - 7).pow(2);
            // The goal starts at the point nearest the unit, the eastern Town Center's
            // (`CreatePatrolGroupsForUnits_0055c631` by `NearestPatrolPoint_005526e3`).
            // Why the nearest and not the one after it: `DispatchGoal` (005dd463, its 0x1f4d branch)
            // pushes the goal's clone (its slot 4) and enters 8020, 0x1f54. The clone
            // (`EEUGPatrol::Clone` 00615588) is made at `PreviousPoint` (00552879) of the goal's
            // point, round the closed loop the western one, and 8020 takes `NextPoint` (0055274c)
            // of that: the goal's own point, the eastern.
            let nearest = crate::patrol::nearest(world.patrols.points(group), (10, 7));
            assert!(
                world.patrols.points(group)[usize::from(nearest)].tile.0 > 8,
                "the eastern is the nearest"
            );
            assert_eq!(point, nearest, "walks to the nearest first");
            assert!(
                distance(world.patrols.points(group)[usize::from(point)].tile) > 0,
                "a point away"
            );
            assert!(!world.unit(frozen).unwrap().goal.is_some(), "frozen");
            assert_eq!(world.patrol_points_term(), term, "counted once, as town points");
        });
    }

    /// Revealing the map explores every tile for every player but nature, each counted once
    /// in the explored statistic, and leaves a tile in sight with its count: a unit's tile
    /// stays seen, a far tile reads explored.
    #[test]
    fn revealing_explores_every_tile_and_keeps_sight() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let seen = world.map().visibility(1, 5, 5);
        assert!(seen >= 2, "the unit sees its tile");
        let side = world.map().side();
        let on_map = (0..side * side).filter(|t| world.map().tile(t % side, t / side).is_some());
        let tiles = u32::try_from(on_map.count()).unwrap();
        let unexplored = (0..side * side)
            .filter(|t| world.map().tile(t % side, t / side).is_some())
            .filter(|t| world.map().visibility(1, t % side, t / side) == 0)
            .count();
        assert_eq!(world.reveal_map(), tiles);
        assert_eq!(world.map().visibility(1, 5, 5), seen, "a seen tile keeps its count");
        for t in 0..side * side {
            let (x, y) = (t % side, t / side);
            if world.map().tile(x, y).is_some() {
                assert!(world.map().visibility(1, x, y) >= 1, "explored");
            }
        }
        assert!(unexplored > 0, "the fixture had fog to clear");
    }
}

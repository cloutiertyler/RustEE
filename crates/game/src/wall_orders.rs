//! A player's wall order (`EEMBuildWall`, message 0x59; `notes/citizens.md` 7.6): the
//! selection's citizens lay a wall's foundations from one tile to another and share them out.
//!
//! The person's interface sends it from wall placement (`QueueBuildWallMessage_00401934`, when
//! the player can pay for one piece: slot 21 with the class's tech, 0x20, 1, 1, 3, 0): the two
//! ends as points, the wall class's tech and the player. `Execute` (004b420a, read from the
//! disassembly) on the player the message names:
//!
//! 1. With the player's selection empty (`GetGroupLeader_004039d7` on `+0x9bc`), nothing.
//! 2. A new active group of the player's (`EEActiveGroup::EEActiveGroup` 005db37c) is built
//!    from the selection (`BuildFromSelection_005dd18b(selection, 0, 0)`: the selection sorted
//!    first when a unit joined since its last sort, `crate::selection_order`, then every
//!    selected unit in the world with hit points, in that order) and kept on the player's list of
//!    groups (`+0x844`); then `KeepOnlyWorkerUnitsInGroup_005de807` keeps the members that
//!    take commands (`+0x335`, the port's scripted units), have hit points and are citizens or
//!    fishing boats (unit class 6 or 22). With none left, nothing more.
//! 3. The wall class is the object of the tech's node in the player's tree
//!    (`GetTechTreeNode`, node `+8` then `+0x6c`, the class table `DAT_009418a0`), and the
//!    wall builder (`EEBuildWall_00629ddb`) runs from the first point to the second, each
//!    truncated to its tile (`_ftol` in `FUN_006357bf`), laying foundations
//!    where the player has explored (`World::build_wall_as`) and listing the pieces it made, in line order.
//! 4. One member is drawn for the acknowledgement (`FUN_005531c2(0, n − 1)`, a synchronized
//!    draw, then the player's slot 35 with that member: the voice, presentation).
//! 5. With pieces made, the members are set to build them (`FUN_00629859`, [`World::share_wall`]).
//!
//! The command arrives as one [`Action::BuildWall`](crate::command::Action::BuildWall) per
//! selected unit, in the selection's order, first and last marked (`group_move::FIRST`,
//! `LAST`), as the moves do; the last runs the order. The port builds for the sender, as it
//! does a gate, and finds the class through the tech table (`World::wall_class_of`). With an
//! end off the map the line's tiles on the map are laid, as the original lays them; a line
//! longer than the map is wide, which neither the interface nor a computer player sends, lays
//! nothing **[port]** (`World::build_wall_as`). A computer player's wall manager executes the
//! same order on the builders it picks (`BuildWallLine` 00497c3f, `crate::computer::walls`).

use crate::group_move::MEMBERS_MAX;
use crate::wall_lines::{Built, LINE_MAX};
use crate::world::World;

/// The citizens' unit classes (`KeepOnlyWorkerUnitsInGroup_005de807`): land citizens and
/// fishing boats.
const WORKER_CLASSES: [i32; 2] = [6, 22];

impl World<'_> {
    /// One member of a player's wall order (`Action::BuildWall`): listed, and with the last
    /// mark the order runs on the list.
    pub(crate) fn order_wall_member(
        &mut self,
        player: u8,
        unit: u32,
        (start, end, tech): ((u16, u16), (u16, u16), i32),
        marks: u8,
    ) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let Some(members) = self.list_member(player, unit, marks) else { return };
        let ends = ((i32::from(start.0), i32::from(start.1)), (i32::from(end.0), i32::from(end.1)));
        self.order_build_wall(player, members.units(), ends, tech, &mut []);
        assert_eq!(members.units().last(), Some(&unit), "this member is the last listed");
    }

    /// The wall class of tech `tech`: the tech's object when it is a wall class of the game.
    pub fn wall_class_of(&self, tech: i32) -> Option<u16> {
        let found = crate::techs::find(self.rules.techs, tech)?;
        let class = u16::try_from(found.object).ok()?;
        let kind = self.rules.classes.get(usize::from(class)).filter(|c| c.present)?;
        let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, class);
        assert!(!wall || kind.present, "a present class");
        assert_eq!(found.id, tech, "the tech asked for");
        wall.then_some(class)
    }

    /// `EEMBuildWall::Execute` (004b420a) on `units`, the selection as picked, sorted here: see the
    /// module.
    /// The ids of the pieces it made, in line order, go to `made` as far as it reaches; returns
    /// how many went.
    pub(crate) fn order_build_wall(
        &mut self,
        player: u8,
        units: &[u32],
        ends: ((i32, i32), (i32, i32)),
        tech: i32,
        made: &mut [u32],
    ) -> usize {
        // `BuildFromSelection_005dd18b(selection, 0, 0)` sorts the selection first when dirty,
        // whoever picked it: a computer player's builders too.
        let mut ordered = [0u32; MEMBERS_MAX];
        let (listed, _) = self.selection_order(player, units, &mut ordered);
        let mut workers = [0u32; MEMBERS_MAX];
        let mut count = 0usize;
        for &id in &ordered[..listed] {
            let Some(index) = self.owned(player, id) else { continue };
            let unit = self.units()[crate::map::index(index)];
            let kind = self.class_of(&unit).unit_class;
            // The whole selection leaves its old groups before the filter keeps the workers
            // (`BuildFromSelection_005dd18b`, then `KeepOnlyWorkerUnitsInGroup_005de807`).
            if unit.hit_points >= 1 {
                self.group_leave(index);
            }
            if unit.hit_points >= 1 && unit.action != 0 && WORKER_CLASSES.contains(&kind) {
                workers[count] = index;
                count += 1;
            }
        }
        if count == 0 {
            return 0;
        }
        let workers = &workers[..count];
        self.order_group(player, workers);
        #[allow(clippy::large_stack_arrays, reason = "a wall's pieces, once an order")]
        let mut built = Built::EMPTY;
        if let Some(class) = self.wall_class_of(tech) {
            let _ = self.build_wall_as((player, class), ends, true, &mut built);
        }
        let drawn = self.random_integer(0, u32::try_from(count - 1).expect("a few members"));
        assert!((drawn as usize) < count, "a member is drawn");
        if built.made_count > 0 {
            self.share_wall(workers, built.made());
        }
        let listed = built.made().len().min(made.len());
        made[..listed].copy_from_slice(&built.made()[..listed]);
        assert!(built.made().len() <= LINE_MAX, "a piece a tile at most");
        assert!(listed <= made.len(), "within the caller's list");
        listed
    }

    /// `FUN_00629859` (read from the disassembly): the wall's `pieces`, in line order, shared
    /// among the `builders` (indexes, in the group's order), each appending its pieces to its
    /// build queue (`AppendToBuildQueue_005e8b19`, which skips one already queued).
    ///
    /// With `n` pieces and `m` builders, the step is `⌈(n − 2) / (m − 1)⌉` (an `f32` quotient
    /// rounded and raised while below it) for two builders or more, else 0. Each builder takes
    /// a first piece: the first builder the first piece, the last the last, and each between
    /// the running sum of the steps, back to 0 when it reaches `n`. Then, while some piece has
    /// no builder (`EEHasZeroCount` 00629829), every builder in turn takes one more: the first
    /// the piece after its last, the last the one before, and each between its last piece plus
    /// the count it has taken when that count is even, less it when odd, so it zigzags out;
    /// each wraps once round the line.
    ///
    /// A builder whose current goal is not a build (`+0x1f0`'s type `+5` not 4, and one with a
    /// goal at all) is noted, by id, whenever it takes a piece; last, each noted builder in id
    /// order (a `std::map` on the id) drops its goal (`AdvanceGoalQueue(0)`) and enters Idle
    /// (`SetAction(5000)` and the class's entry), whose BuildingInBuildQueue takes its queue up.
    /// A builder already building carries on and comes to its queue after.
    pub(crate) fn share_wall(&mut self, builders: &[u32], pieces: &[u32]) {
        let (n, m) = (pieces.len(), builders.len());
        assert!(n >= 1 && m >= 1, "pieces and builders");
        assert!(m <= MEMBERS_MAX, "a selection's members");
        let (n, m) = (i64::try_from(n).expect("a line"), i64::try_from(m).expect("a group"));
        let step = if m > 1 { ceiling(n - 2, m - 1) } else { 0 };
        let mut current = [0i64; MEMBERS_MAX];
        let mut taken = [0i64; MEMBERS_MAX];
        let mut covered = [0u32; LINE_MAX];
        let mut noted = [0u32; MEMBERS_MAX];
        let mut noted_count = 0usize;
        let mut sum = 0i64;
        for (at, &index) in builders.iter().enumerate() {
            let piece = if at == 0 {
                0
            } else if at == builders.len() - 1 {
                n - 1
            } else {
                sum += step;
                if sum >= n {
                    sum = 0;
                }
                sum
            };
            current[at] = piece;
            self.take_piece(index, pieces, piece, (&mut noted, &mut noted_count));
            taken[at] += 1;
            covered[crate::map::index(u32::try_from(piece).expect("a piece"))] += 1;
        }
        // Builder 0 walks the line one piece a round, so every piece is covered within n rounds.
        for _ in 0..n {
            if covered[..pieces.len()].iter().all(|c| *c > 0) {
                break;
            }
            for (at, &index) in builders.iter().enumerate() {
                let last = current[at];
                let mut piece = if at == 0 {
                    last + 1
                } else if at == builders.len() - 1 {
                    last - 1
                } else if taken[at] % 2 == 0 {
                    last + taken[at]
                } else {
                    last - taken[at]
                };
                if piece < 0 {
                    piece += n;
                }
                if piece >= n {
                    piece -= n;
                }
                // The original reads past its list here **[port: wrapped]**.
                let piece = piece.rem_euclid(n);
                current[at] = piece;
                self.take_piece(index, pieces, piece, (&mut noted, &mut noted_count));
                taken[at] += 1;
                covered[crate::map::index(u32::try_from(piece).expect("a piece"))] += 1;
            }
        }
        assert!(covered[..pieces.len()].iter().all(|c| *c > 0), "every piece has a builder");
        self.restart_noted(&mut noted[..noted_count]);
    }

    /// Builder `index` takes piece `piece` of `pieces`: noted when its goal is not a build,
    /// then the piece appended to its queue.
    fn take_piece(
        &mut self,
        index: u32,
        pieces: &[u32],
        piece: i64,
        (noted, count): (&mut [u32; MEMBERS_MAX], &mut usize),
    ) {
        let unit = self.units()[crate::map::index(index)];
        let building = matches!(unit.goal.target, crate::behavior::Target::Build { .. });
        if unit.goal.is_some() && !building && !noted[..*count].contains(&unit.id) {
            noted[*count] = unit.id;
            *count += 1;
        }
        let site = pieces[usize::try_from(piece).expect("a piece of the line")];
        self.append_site(index, site);
        assert!(*count <= MEMBERS_MAX, "a builder noted once");
    }

    /// The noted builders, by id: each drops its goal and enters Idle, as
    /// `PutSiteFirstInBuildQueue` does (`AdvanceGoalQueue(0)`, then `SetAction(5000)` and the
    /// class's entry, 00629859), its auto waypoints not skipped first: one goes with the
    /// advance and one with Idle's.
    fn restart_noted(&mut self, noted: &mut [u32]) {
        noted.sort_unstable();
        for &id in noted.iter() {
            let Some(index) = self.index_of(id) else { continue };
            self.advance_and_activate(index);
            self.enter(index, crate::behavior::action::IDLE);
        }
        assert!(noted.windows(2).all(|w| w[0] < w[1]), "each id once, in order");
    }
}

/// `⌈a / b⌉` for `b` above 0, as the original's `f32` quotient rounded and raised is for the
/// small counts of a wall.
fn ceiling(a: i64, b: i64) -> i64 {
    assert!(b > 0, "a positive divisor");
    let up = a.div_euclid(b) + i64::from(a.rem_euclid(b) != 0);
    assert!(up * b >= a && (up - 1) * b < a, "the least multiple at or above");
    up
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "test counts and seeds are small"
    )]
    extern crate std;
    use super::*;
    use crate::command::{Action, Command};
    use crate::group_move::{FIRST, LAST};
    use crate::world::tests::Fixture;
    use std::format;
    use std::vec::Vec;

    /// The fixture's wall class, in unit set 9, laid by tech [`WALL_TECH`] for two stone.
    const WALL: u16 = 5;
    const WALL_TECH: i32 = 9900;
    const STONE: usize = 4;

    /// The citizens' fixture with its citizen (class 2) of unit class 6 and a wall class.
    fn walls(fixture: &mut Fixture) {
        fixture.classes[2].unit_class = 6;
        let wall = crate::classes::Class {
            present: true,
            hit_points: 100,
            tile_size: 1,
            tech_id: WALL_TECH,
            unit_class: 2,
            passes: [true; crate::map::TILE_CLASS_COUNT],
            ..crate::classes::Class::default()
        };
        fixture.classes.push(wall);
        assert_eq!(fixture.classes.len(), usize::from(WALL) + 1, "the wall at 5");
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        fixture.sets[9][0] = 1 << WALL;
        let mut costs = [0; crate::world::STOCKPILE_SLOTS];
        costs[STONE] = 2;
        fixture.techs.push(crate::techs::Tech {
            id: WALL_TECH,
            costs,
            build_milliseconds: 1000,
            object: i32::from(WALL),
            producers: [2, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        });
        assert!(fixture.techs.windows(2).all(|w| w[0].id < w[1].id), "sorted by id");
    }

    /// The wall pieces laid, by id (line order).
    fn pieces(world: &World<'_>) -> Vec<u32> {
        world.units().iter().filter(|u| u.alive && u.class == WALL).map(|u| u.id).collect()
    }

    /// A citizen's whole build queue, its own sites then the spill's.
    fn queue(world: &World<'_>, citizen: u32) -> Vec<u32> {
        let unit = world.unit(citizen).unwrap();
        let mut sites = unit.builds[..usize::from(unit.build_count)].to_vec();
        sites.extend(world.build_spill.listed(citizen));
        sites
    }

    /// The step between the builders' first pieces is the quotient rounded up, a line of one
    /// piece giving two builders a step back (−1) and more builders none.
    #[test]
    fn the_step_is_the_quotient_rounded_up() {
        assert_eq!(ceiling(8, 2), 4);
        assert_eq!(ceiling(9, 2), 5);
        assert_eq!(ceiling(-1, 1), -1);
        assert_eq!(ceiling(-1, 2), 0);
        assert_eq!(ceiling(0, 3), 0);
    }

    /// `EEMBuildWall::Execute` on three citizens and a line of seven tiles: seven foundations
    /// of one hit point in line order, each paid for (two stone) and on the player's repair
    /// sites; the acknowledgement's synchronized draw, made after the pieces' own; and the pieces shared as
    /// `FUN_00629859` shares them. The step is ⌈5 / 2⌉ = 3, so the first pieces are 0, 3 and
    /// 6; then each builder takes one more until every piece has one: the first walks on (1,
    /// 2), the last walks back (5, 4), the middle one zigzags (3 − 1 = 2, then 2 + 2 = 4).
    #[test]
    fn a_wall_order_lays_draws_and_shares_in_the_original_order() {
        crate::behavior::with_citizen_script(walls, |world| {
            let mut stockpile = [0; crate::world::STOCKPILE_SLOTS];
            stockpile[STONE] = 20;
            world.set_stockpile(0, stockpile);
            let citizens: Vec<u32> = (0..3u8)
                .map(|i| world.spawn(0, 2, 4.5 + f32::from(i), 3.5, None).unwrap())
                .collect();
            world.trace_draws(true);
            let none = crate::draws::Draw { tick: 0, file: "", line: 0, count: 0, state: 0 };
            let mut draws = [none; 8];
            world.take_draws(&mut draws);
            world.order_build_wall(0, &citizens, ((2, 5), (8, 5)), WALL_TECH, &mut []);
            let (count, dropped) = world.take_draws(&mut draws);
            // Each piece made draws its bob phase as the factory makes it
            // (`EEComplexUnit::Reset`); the acknowledgement's draw comes after them all.
            assert_eq!((count, dropped), (8, 0), "a draw a piece, then the acknowledgement");
            assert!(draws[..7].iter().all(|d| d.file.ends_with("flight.rs")), "the pieces'");
            assert!(draws[7].file.ends_with("wall_orders.rs"), "{}", draws[7].file);
            let laid = pieces(world);
            let tiles: Vec<(u32, u32)> =
                laid.iter().map(|p| world.unit(*p).unwrap().tile()).collect();
            assert_eq!(tiles, (2..=8).map(|x| (x, 5)).collect::<Vec<_>>(), "a piece a tile");
            for &piece in &laid {
                let unit = world.unit(piece).unwrap();
                assert!(unit.foundation && unit.hit_points == 1, "a foundation of one point");
            }
            assert_eq!(world.player(0).unwrap().stockpile[STONE], 20 - 7 * 2, "each paid");
            assert_eq!(world.repair_sites(0).collect::<Vec<_>>(), laid, "listed in line order");
            let expected = [[0, 1, 2], [3, 2, 4], [6, 5, 4]];
            for (citizen, order) in citizens.iter().zip(expected) {
                let sites: Vec<u32> = order.iter().map(|p| laid[*p]).collect();
                assert_eq!(queue(world, *citizen), sites, "citizen {citizen:#x}");
            }
        });
    }

    /// The selection is sorted before the wall is shared (004b420a calls 005dd18b with 0 for its
    /// second argument, which sorts through 005f95d3): of a man and a woman citizen of one
    /// range, the smaller scale comes first (005f91bc), so the woman, picked last, starts at the
    /// line's first piece and the man at its last. In NeoEE a computer player's wall builders
    /// 05000008 (class 32) and 05000009 (class 480), picked in that order, were shared so.
    #[test]
    fn a_walls_builders_are_sorted_before_they_share_it() {
        const WOMAN: u16 = WALL + 1;
        let with_woman = |fixture: &mut Fixture| {
            walls(fixture);
            fixture.classes[2].model_scale = 1.0;
            let woman = crate::classes::Class { model_scale: 0.9, ..fixture.classes[2] };
            fixture.classes.push(woman);
        };
        crate::behavior::with_citizen_script(with_woman, |world| {
            let mut stockpile = [0; crate::world::STOCKPILE_SLOTS];
            stockpile[STONE] = 20;
            world.set_stockpile(0, stockpile);
            let man = world.spawn(0, 2, 4.5, 3.5, None).unwrap();
            let woman = world.spawn(0, WOMAN, 5.5, 3.5, None).unwrap();
            let ends = ((2, 5), (8, 5));
            world.order_build_wall(0, &[man, woman], ends, WALL_TECH, &mut []);
            let laid = pieces(world);
            assert_eq!(queue(world, woman), laid[..4], "from the first piece on");
            let back: Vec<u32> = laid[3..].iter().rev().copied().collect();
            assert_eq!(queue(world, man), back, "from the last piece back");
        });
    }

    /// With stone for three pieces, the wall builder asks for one piece's price before each
    /// tile's placement test: the first three tiles are laid and the rest are not.
    #[test]
    fn a_wall_stops_where_the_stone_runs_out() {
        crate::behavior::with_citizen_script(walls, |world| {
            let mut stockpile = [0; crate::world::STOCKPILE_SLOTS];
            stockpile[STONE] = 7;
            world.set_stockpile(0, stockpile);
            let citizen = world.spawn(0, 2, 5.5, 3.5, None).unwrap();
            world.order_build_wall(0, &[citizen], ((2, 5), (8, 5)), WALL_TECH, &mut []);
            let laid = pieces(world);
            let tiles: Vec<(u32, u32)> =
                laid.iter().map(|p| world.unit(*p).unwrap().tile()).collect();
            assert_eq!(tiles, [(2, 5), (3, 5), (4, 5)], "the first three");
            assert_eq!(world.player(0).unwrap().stockpile[STONE], 1, "three paid");
            assert_eq!(queue(world, citizen), laid, "one builder walks the line");
        });
    }

    /// A player's wall is laid only where the player has explored: `EEMBuildWall::Execute` passes
    /// the placement test's unchecked flag as 0 (004b42b4), and the test then refuses a tile
    /// never seen. In NeoEE two citizens' lines of eleven tiles across the edge of what their
    /// player had explored took one piece and seven.
    #[test]
    fn a_wall_is_laid_only_where_its_player_has_explored() {
        crate::behavior::with_citizen_script(walls, |world| {
            let mut stockpile = [0; crate::world::STOCKPILE_SLOTS];
            stockpile[STONE] = 100;
            world.set_stockpile(1, stockpile);
            let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
            world.step();
            let side = world.map().side();
            let seen: Vec<(u32, u32)> =
                (1..side - 1).map(|x| (x, 5)).filter(|tile| world.explored(1, *tile)).collect();
            assert!(!seen.is_empty(), "the citizen sees some of the line");
            assert!(seen.len() < crate::map::index(side) - 2, "and not all of it");
            let end = i32::try_from(side).unwrap() - 2;
            world.order_build_wall(1, &[citizen], ((1, 5), (end, 5)), WALL_TECH, &mut []);
            let laid = pieces(world);
            let tiles: Vec<(u32, u32)> =
                laid.iter().map(|p| world.unit(*p).unwrap().tile()).collect();
            assert_eq!(tiles, seen, "the explored tiles alone");
        });
    }

    /// A wall whose end lies three tiles past the map's west edge: the placement test refuses
    /// the tiles off the map and the edge column, whose neighbour is off it, so the pieces are
    /// the line's tiles from column 1 to 4, paid one by one and shared as any wall's. A line
    /// longer than the map is wide lays nothing **[port]**.
    #[test]
    fn a_wall_off_the_map_lays_its_tiles_on_the_map() {
        crate::behavior::with_citizen_script(walls, |world| {
            let mut stockpile = [0; crate::world::STOCKPILE_SLOTS];
            stockpile[STONE] = 40;
            world.set_stockpile(0, stockpile);
            let citizen = world.spawn(0, 2, 5.5, 3.5, None).unwrap();
            world.order_build_wall(0, &[citizen], ((-3, 5), (4, 5)), WALL_TECH, &mut []);
            let laid = pieces(world);
            let tiles: Vec<(u32, u32)> =
                laid.iter().map(|p| world.unit(*p).unwrap().tile()).collect();
            assert_eq!(tiles, (1..=4).map(|x| (x, 5)).collect::<Vec<_>>(), "the tiles on it");
            assert_eq!(world.player(0).unwrap().stockpile[STONE], 40 - 4 * 2, "four paid");
            assert_eq!(queue(world, citizen), laid, "one builder walks the line");
            let side = i32::try_from(world.map().side()).unwrap();
            world.order_build_wall(0, &[citizen], ((-side, 6), (1, 6)), WALL_TECH, &mut []);
            assert_eq!(pieces(world), laid, "too long a line lays nothing");
        });
    }

    /// The order as the network brings it: a member per selected unit, the last running it;
    /// the soldier among them is no builder. One citizen takes a wall of ten pieces, more than its own queue holds, so the rest
    /// wait in the spill (`crate::build_spill`); it builds every piece in line order, each
    /// leaving the repair sites when finished, and the spill empties. Two runs end alike.
    #[test]
    fn a_long_wall_is_built_piece_by_piece_through_the_spill() {
        let mut runs = [(0u64, 0u32); 2];
        for run in &mut runs {
            crate::behavior::with_citizen_script(walls, |world| {
                let mut stockpile = [0; crate::world::STOCKPILE_SLOTS];
                stockpile[STONE] = 100;
                world.set_stockpile(0, stockpile);
                let citizen = world.spawn(0, 2, 2.5, 7.5, None).unwrap();
                let helper = world.spawn(0, 1, 6.5, 3.5, None).unwrap();
                let wall = |unit, marks| Action::BuildWall {
                    unit,
                    start: (1, 6),
                    end: (10, 6),
                    tech: WALL_TECH,
                    marks,
                };
                for (sequence, (unit, marks)) in
                    [(citizen, FIRST), (helper, LAST)].into_iter().enumerate()
                {
                    let sequence = u32::try_from(sequence).unwrap();
                    let command = Command {
                        tick: world.tick(),
                        player: 0,
                        sequence,
                        action: wall(unit, marks),
                    };
                    world.submit(command).unwrap();
                }
                world.step();
                let laid = pieces(world);
                assert_eq!(laid.len(), 10, "a piece a tile");
                assert!(world.build_spill.count > 0, "the queue's back in the spill");
                let mut finished = Vec::new();
                for _ in 0..6000 {
                    world.step();
                    for &piece in &laid {
                        if !world.unit(piece).unwrap().foundation && !finished.contains(&piece) {
                            finished.push(piece);
                        }
                    }
                }
                assert_eq!(finished, laid, "built in line order");
                assert_eq!(world.build_spill.count, 0, "the spill empties");
                assert_eq!(world.repair_sites(0).count(), 0, "every site finished");
                *run = (world.checksum(), world.random_state());
            });
        }
        assert_eq!(runs[0], runs[1], "the same seed, the same game");
    }

    /// The sharing, over lines of 1 to 12 pieces and 1 to 8 builders: every piece has a
    /// builder, none is queued twice for one (`AppendToBuildQueue` skips a repeat), the first
    /// builder starts on the first piece and, with another, the last on the last, and one
    /// builder alone walks the whole line in order.
    #[test]
    fn the_sharing_covers_every_piece_for_every_line_and_group() {
        for pieces_count in [1usize, 2, 3, 4, 5, 7, 9, 12] {
            for builders in [1usize, 2, 3, 5, 8] {
                crate::behavior::with_citizen_script(
                    |fixture| {
                        let classes = fixture.classes.clone();
                        *fixture = Fixture::sized(12);
                        fixture.classes = classes;
                        fixture.classes[2].inner_collision_sphere = 0.3;
                        walls(fixture);
                    },
                    |world| {
                        let mut stockpile = [0; crate::world::STOCKPILE_SLOTS];
                        stockpile[STONE] = 200;
                        world.set_stockpile(0, stockpile);
                        let citizens: Vec<u32> = (0..builders)
                            .map(|i| world.spawn(0, 2, 6.5 + i as f32, 12.5, None).unwrap())
                            .collect();
                        let end = 6 + pieces_count as i32 - 1;
                        world.order_build_wall(
                            0,
                            &citizens,
                            ((6, 14), (end, 14)),
                            WALL_TECH,
                            &mut [],
                        );
                        let laid = pieces(world);
                        let name = format!("{pieces_count} pieces, {builders} builders");
                        assert_eq!(laid.len(), pieces_count, "{name}");
                        let mut covered = std::collections::BTreeSet::new();
                        for citizen in &citizens {
                            let sites = queue(world, *citizen);
                            let mut seen = sites.clone();
                            seen.sort_unstable();
                            seen.dedup();
                            assert_eq!(seen.len(), sites.len(), "{name}: a piece once");
                            assert!(sites.iter().all(|s| laid.contains(s)), "{name}");
                            covered.extend(sites);
                        }
                        assert_eq!(covered.len(), pieces_count, "{name}: every piece built");
                        assert_eq!(queue(world, citizens[0])[0], laid[0], "{name}: the first");
                        if builders > 1 {
                            let last = queue(world, citizens[builders - 1])[0];
                            assert_eq!(last, laid[pieces_count - 1], "{name}: the last");
                        } else {
                            assert_eq!(queue(world, citizens[0]), laid, "{name}: the whole line");
                        }
                    },
                );
            }
        }
    }
}

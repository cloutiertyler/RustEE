//! Exploring (`EEUGExplore`, goal type 10; `notes/actions.md` 5.3): the Explore command gives a
//! scripted unit an explore goal, and FindUnexploredArea (11002) picks the next place to walk to
//! (`EEUGExplore::EnterAction` 0060f34e, `PickTarget_0060eda9`, both read in the decompilation
//! and the disassembly).
//!
//! **The modes.** A ship (family 9) whose owner has the Lighthouse (object 59) is set to
//! re-scout (`+0x48`) and to skip the search (`+0x49`), while the first is clear. A player that
//! is not human sets re-scout, and one who sees the whole map sets the skip. With either mode
//! set the picker goes straight to its fallback.
//!
//! **The search** goes round the unit's own tile (its holder's, for a held one). The place the
//! goal last held joins the tiles tried (`crate::explore_tried`) unless it is that tile. The
//! window (`+0x44`) grows by 5, held to what the cap leaves past the sight: the diagonal of the
//! box of the path area the unit stands in, or 30 for a unit of a group of five or more or in
//! no path area. The rings from the sight plus the window less 5 up to, not including, the sight
//! plus the window are each listed (`ListSquareRingTiles_00633338`), shuffled whole with
//! synchronized draws (`RandomShuffle_0042f21c`: `std::random_shuffle`, one draw for every tile
//! but the first), and walked from the last tile back. Each tile becomes the goal's place as it
//! is looked at, and is taken when it is on the map off its edge, unexplored, the unit does not
//! fly (a flyer refuses every tile, after the draws), not tried, not claimed near by the unit's
//! group (`IsPointClaimed_005df23d`), passable to the unit, and reached: a route query from the
//! centre (ten expansions, run to its end, `QueueRouteQuery_004a15e7(player, centre, tile,
//! allowance, 1, 10, 0, 1)`) ends in the tile's sub-sector or in one linked to it that the unit
//! may cross (`AreAIAreasLinked_0042eae8`), or the tile and the centre lie in one path area. A
//! tile not passable or not reached joins the tiles tried.
//!
//! **After.** A tile found closes the window. Rings left below the cap keep it open
//! (SearchingForAreaToExplore, 11003), so the action is entered again for the next five. Past
//! the cap the fallback picks a random point of the unit's area (a flyer's: of a random area),
//! and, unless the unit is of a group of five or more, sets re-scout, so that goal never
//! searches rings again. With a place picked, an enemy in the box round the unit is contact for
//! its owner (`MarkContact` 0055609b), and the place is claimed in the unit's group.
//! NoUnexploredAreasLeft (8009) is never true.
//!
//! The goal is routed once (`+0x1d`, set with its first route by
//! `CreateAutoWaypointGoals_004a26e3`): its slot 23 (004c2085) clears the attempts alone, so the
//! places it picks later are asked for as tile paths only and no auto waypoint leads to them.
//!
//! **[port]** An order to explore builds no group (`crate::active_groups`), so the group's rules
//! are met only by a unit still in one.

use super::{Goal, Target};
use crate::units::Unit;
use crate::world::World;

/// The action that picks the next place to explore.
pub const FIND_UNEXPLORED_AREA: u16 = 11002;
/// The conditions explore goals answer.
pub const GOAL_IS_EXPLORE: u16 = 5017;
pub const SEARCHING_FOR_AREA_TO_EXPLORE: u16 = 11003;
/// How much the search window grows each try, in tiles.
const WINDOW_STEP: i32 = 5;
/// An explore goal's modes: re-scout (`+0x48`) and skip the search (`+0x49`).
pub const RESCOUT: u8 = 1;
pub const SKIP_SEARCH: u8 = 2;
/// The group size from which a unit's search is capped at [`GROUP_CAP`] and its fallback does
/// not end its searches.
const LARGE_GROUP: u16 = 5;
const GROUP_CAP: i32 = 30;
/// The ships' family (`class+0x4c4`) and the Lighthouse at Alexandria.
const SHIP_FAMILY: i32 = 9;
const LIGHTHOUSE: u16 = 0x3b;
/// The expansions of the search's route query.
const ROUTE_CAP: u32 = 10;
/// The widest ring: the cap is at most the diagonal of the largest map's box.
const RADIUS_MAX: usize = 725;
const RING_MAX: usize = 8 * RADIUS_MAX;
const _: () = assert!(
    RADIUS_MAX * RADIUS_MAX > 2 * (crate::map::SIDE_MAX * crate::map::SIDE_MAX) as usize,
    "no diagonal is longer"
);

/// One ring's tiles, some off the grid.
struct Ring {
    tiles: [(i16, i16); RING_MAX],
    count: usize,
}

impl Ring {
    /// The square ring of Chebyshev radius `radius` round `(cx, cy)` as
    /// `ListSquareRingTiles_00633338` lists it: the row above (`y + radius`) by rising x, the
    /// two sides row by row from the top, left then right, and the row below by rising x. A
    /// radius of 0 lists the centre twice.
    #[allow(clippy::large_stack_arrays, reason = "one ring at a time, 23 KB")]
    fn round((cx, cy): (i16, i16), radius: i16) -> Ring {
        assert!((0..=RADIUS_MAX).contains(&usize::try_from(radius).expect("not negative")));
        let mut ring = Ring { tiles: [(0, 0); RING_MAX], count: 0 };
        let mut push = |tile: (i16, i16)| {
            ring.tiles[ring.count] = tile;
            ring.count += 1;
        };
        for x in cx - radius..=cx + radius {
            push((x, cy + radius));
        }
        for y in (cy - radius + 1..cy + radius).rev() {
            push((cx - radius, y));
            push((cx + radius, y));
        }
        for x in cx - radius..=cx + radius {
            push((x, cy - radius));
        }
        assert_eq!(ring.count, if radius == 0 { 2 } else { 8 * radius.unsigned_abs() as usize });
        ring
    }

    fn tiles(&self) -> &[(i16, i16)] {
        assert!(self.count >= 2, "a ring lists two tiles at least");
        &self.tiles[..self.count]
    }
}

/// An explore goal's fields while the picker works on them.
struct Explored {
    place: (u16, u16),
    window: u16,
    modes: u8,
    tried: u16,
}

/// How a search of one band of rings ended: with a place, with rings left below the cap, or
/// with none.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Searched {
    Found,
    Open,
    Exhausted,
}

/// What a search looks for tiles with: the unit's slot, the search's centre, its goal's number
/// as it began, and its class's allowance of sub-sector kinds.
struct Search {
    index: u32,
    centre: (u16, u16),
    tried: u16,
    kinds: [bool; crate::subsectors::KINDS],
}

impl World<'_> {
    /// A command from `player` for its unit `unit` to explore (the Explore button); only a
    /// scripted unit can. The goal counts as a player's order (`+0x1c`, `initiated`) only from a
    /// trigger (`EESMEffect::SetObjectBehaviour` 005b1b11 pushes 1); the Explore command
    /// (`EEMExplore::Execute` 004b6297) and the computer player (0047bba6) push 0, so a person's
    /// explorer too answers an attacker.
    pub(crate) fn order_explore(&mut self, player: u8, unit: u32, initiated: bool) {
        // One aboard a transport explores too: `DispatchGoal` (005dd463) asks no member where it
        // is, and the picker goes round its holder's tile.
        let Some(index) = self.reached(player, unit) else { return };
        assert_eq!(self.units()[crate::map::index(index)].id, unit, "the unit named");
        self.explore_from(index, initiated);
    }

    /// The explore goal given to unit `index` wherever it is: the computer player's scout takes
    /// it so (0047bba6 pushes the goal and sets the action itself, with no group to ask), an
    /// airplane parked in its Airport included, which then launches it on the goal.
    pub(crate) fn explore_from(&mut self, index: u32, initiated: bool) {
        let found = self.units()[crate::map::index(index)];
        if found.action == 0 {
            return;
        }
        let (x, y) = found.tile();
        let home = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        let target = Target::explore(home);
        // Group action 11002 (`DispatchGoal`) advances goal queue 0 first, so the head goes
        // and the next valid goal comes up, then the explore goal replaces that one; the goals
        // farther back stay behind it.
        self.advance_and_push(index, Goal { target, player: initiated, attempts: 0 });
        self.enter(index, FIND_UNEXPLORED_AREA);
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.action != 0, "a scripted unit explores");
        assert!(matches!(unit.goal.target, Target::Explore { .. }), "an explore goal");
        assert_eq!(unit.goal.player, initiated, "whose order it is");
        assert!(unit.alive, "the living explore");
    }

    /// FindUnexploredArea's entry (0060f34e): the goal's modes, the picker, and the goal's
    /// attempts set back to 0 (slot 23).
    pub(crate) fn find_unexplored(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Target::Explore { x, y, window, modes, tried } = unit.goal.target else { return };
        let modes = self.explore_modes(&unit, modes);
        let mut goal = Explored { place: (x, y), window, modes, tried };
        let searched =
            if modes == 0 { self.search_rings(index, &mut goal) } else { Searched::Exhausted };
        if searched == Searched::Exhausted {
            if !self.in_large_group(&unit) {
                goal.modes |= RESCOUT;
            }
            // With no area to draw from the goal keeps its place: the last tile its search
            // looked at, which may lie off the grid (0060f1b4..0060f28f).
            if let Some(place) = self.explore_fallback(&unit) {
                goal.place = place;
            }
        }
        if searched != Searched::Open {
            goal.window = 0;
            self.place_picked(index, goal.place);
        }
        let Explored { place: (x, y), window, modes, tried } = goal;
        let kept = &mut self.unit_mut(index).goal;
        kept.target = Target::Explore { x, y, window, modes, tried };
        // Only the attempts: a goal once routed stays so (`+0x1d`), whatever place it holds now,
        // so every place after the first is walked to without a route or auto waypoints.
        kept.start_over();
        assert!(searched != Searched::Open || window > 0, "an open window searches on");
        assert!(modes <= RESCOUT | SKIP_SEARCH, "two modes");
    }

    /// Airplane `index` as it plans its flight past the climb (`PlanFlightToGoalTarget_005fb8e7`,
    /// [`World::takeoff_aim`]): an exploration launched from an airport is still at the map's
    /// corner, where `EEUGExplore::Clone` (0060ed7f) leaves it, its point (slot 31, 0060f318)
    /// at most half a tile along each side, as one off the grid past its corner is too: then FindUnexploredArea is entered for it, with its
    /// synchronized draws, and the action set back to Takeoff, or
    /// ContinueToTaxi (1003) for one of a carrier.
    pub(super) fn pick_takeoff(&mut self, index: u32) -> Unit {
        let plane = self.units()[crate::map::index(index)];
        let unpicked = match plane.goal.target {
            Target::Explore { x, y, .. } => signed(x) <= 0 && signed(y) <= 0,
            _ => false,
        };
        if unpicked {
            self.unit_mut(index).action = FIND_UNEXPLORED_AREA;
            self.find_unexplored(index);
            self.unit_mut(index).action = if self.carrier_based(&plane) {
                super::aircraft::flight::CONTINUE_TO_TAXI
            } else {
                super::aircraft::flight::TAKEOFF
            };
        }
        let plane = self.units()[crate::map::index(index)];
        assert!(plane.alive, "a living airplane takes off");
        assert_ne!(plane.action, FIND_UNEXPLORED_AREA, "it flies on");
        plane
    }

    /// The modes `unit`'s explore goal enters its picker with, `modes` the goal's so far.
    fn explore_modes(&self, unit: &Unit, modes: u8) -> u8 {
        assert!(modes <= RESCOUT | SKIP_SEARCH, "two modes");
        let mut modes = modes;
        if modes & RESCOUT == 0 && self.class_of(unit).family == SHIP_FAMILY {
            // The owner's list, the dead whose bodies remain included
            // (`CountPlayerObjectsOfClass_006363cd`).
            let mut own = self.owned_units(unit.owner);
            modes = if own.any(|(_, u)| u.class == LIGHTHOUSE) { RESCOUT | SKIP_SEARCH } else { 0 };
        }
        if !self.is_human(unit.owner) {
            modes |= RESCOUT;
        }
        if self.sees_all(unit.owner) {
            modes |= SKIP_SEARCH;
        }
        assert!(self.is_human(unit.owner) || modes & RESCOUT != 0, "no computer searches");
        modes
    }

    /// Whether `unit` is in a group of [`LARGE_GROUP`] or more (`u+0x1c8`, its slot 6's count).
    fn in_large_group(&self, unit: &Unit) -> bool {
        if unit.group == crate::active_groups::NO_GROUP {
            return false;
        }
        let count = self.moves.groups.slots[usize::from(unit.group - 1)].count;
        assert!(count > 0, "a member's group has members");
        count >= LARGE_GROUP
    }

    /// The picker's search (0060ee1c..0060f1ac): the next band of rings round the unit's tile.
    fn search_rings(&mut self, index: u32, goal: &mut Explored) -> Searched {
        let unit = self.units()[crate::map::index(index)];
        assert!(goal.modes == 0, "a goal that searches");
        let centre = self.explorer_tile(&unit);
        // One off the grid says nothing among the tiles tried, whose walk never asks for it.
        if centre != goal.place && on_grid(self.map().side(), goal.place) {
            goal.tried = self.mark_tried(goal.tried, goal.place);
        }
        let cap = self.explore_cap(&unit);
        let sight = crate::scalar::round_ties_even(self.class_of(&unit).line_of_sight).max(0);
        let window = (i32::from(goal.window) + WINDOW_STEP).min(cap - sight);
        let gate = self.rules.catalog.in_set(crate::routes::GATE_SET, unit.class);
        let search = Search {
            index,
            centre,
            tried: goal.tried,
            kinds: crate::routes::allowance(self.class_of(&unit), gate),
        };
        let end = sight + window;
        let mut found = false;
        // Below 0 the original's unsigned radius is past every band: nothing is searched.
        let mut radius = end - WINDOW_STEP;
        while !found && (0..end).contains(&radius) {
            found = self.search_ring(&search, i16::try_from(radius).expect("a ring"), goal);
            radius += 1;
        }
        assert!(end <= cap, "held to the cap");
        assert!(!found || goal.place != centre || sight == 0, "a place off its own tile");
        if found {
            Searched::Found
        } else if (0..cap).contains(&radius) {
            goal.window = u16::try_from(window).expect("a band from 0 up");
            Searched::Open
        } else {
            Searched::Exhausted
        }
    }

    /// The tile a search goes round: the unit's, or, held, its holder's.
    fn explorer_tile(&self, unit: &Unit) -> (u16, u16) {
        let holder = match unit.ferry {
            crate::transport::Ferry::Carried { transport } if unit.held => self.unit(transport),
            _ => None,
        };
        let (x, y) = self.anchor(holder.unwrap_or(unit));
        let tile = (to_half(x), to_half(y));
        assert!(x < self.map().side() && y < self.map().side(), "a tile of the grid");
        tile
    }

    /// How far a search may go: [`GROUP_CAP`], or the rounded diagonal of the box of the path
    /// area at the unit's tile (`GetAIAreaAtObjectTile_00492948`, its `+0x34..+0x40`) for a
    /// unit of no large group that stands in one.
    fn explore_cap(&self, unit: &Unit) -> i32 {
        let kept = !unit.held && !self.in_large_group(unit);
        let area = if kept { self.path_area_at(self.anchor(unit)) } else { 0 };
        let Some((x0, y0, x1, y1)) = self.path_area_box(area) else { return GROUP_CAP };
        let (dx, dy) = (u32::from(x1 - x0), u32::from(y1 - y0));
        let cap = rounded_root(dx * dx + dy * dy);
        assert!(crate::map::index(cap) < RADIUS_MAX, "a diagonal of the grid");
        assert!(cap >= dx.max(dy), "no shorter than a side");
        i32::try_from(cap).expect("small")
    }

    /// One ring of a search: shuffled, then walked from its last tile back until one is taken,
    /// which the goal then holds; a tile that cannot be reached joins the tiles tried.
    fn search_ring(&mut self, search: &Search, radius: i16, goal: &mut Explored) -> bool {
        let centre = (to_signed(search.centre.0), to_signed(search.centre.1));
        let mut ring = Ring::round(centre, radius);
        let count = ring.tiles().len();
        for at in 1..count {
            let bound = u32::try_from(at + 1).expect("a ring");
            let other = crate::map::index(self.random_below(bound));
            ring.tiles.swap(at, other);
        }
        let side = self.map().side();
        for (x, y) in ring.tiles().iter().rev().copied() {
            // The goal's place is the tile last looked at, taken or not, off the grid or on
            // it: until the next band an airplane flies toward it (0060f318).
            let (x, y) = kept((x, y));
            goal.place = (x, y);
            if !on_grid(side, (x, y)) {
                continue;
            }
            if !self.worth_exploring(search, goal.tried, (x, y)) {
                continue;
            }
            let unit = self.units()[crate::map::index(search.index)];
            if self.may_stand(&unit, (u32::from(x), u32::from(y)))
                && self.explorer_reaches(search, unit.owner, (x, y))
            {
                return true;
            }
            goal.tried = self.mark_tried(goal.tried, (x, y));
        }
        assert!(count <= RING_MAX, "a bounded ring");
        assert!(goal.tried == search.tried || goal.tried != 0, "a number once a tile is tried");
        false
    }

    /// Whether `tile` is one a search asks the way to: on the map off its edge lines,
    /// unexplored, for a unit that does not fly, not tried (`tried`, the goal's number) and
    /// claimed by none of the unit's group.
    fn worth_exploring(&self, search: &Search, tried: u16, (x, y): (u16, u16)) -> bool {
        let unit = &self.units()[crate::map::index(search.index)];
        let at = (u32::from(x), u32::from(y));
        let worth = self.map().tile(at.0, at.1).is_some_and(|t| t.on_map)
            && !self.map().edge_line(at.0, at.1)
            && self.map().visibility(u32::from(unit.owner), at.0, at.1) == 0
            && !crate::flight::flies(self.class_of(unit).unit_class)
            && !self.explore_tried.contains(tried, (x, y))
            && !self.claimed_near(unit, (x, y));
        assert!(!self.sees_all(unit.owner), "a player who sees all searches nothing");
        assert!(!worth || at.0 < self.map().side(), "a tile of the grid");
        worth
    }

    /// Whether the route query from the search's centre gets to `tile`, or the two lie in one
    /// path area (`GetRegionAtPoint_00425f16`, its number `+0x7a`; none counts as one).
    fn explorer_reaches(&mut self, search: &Search, owner: u8, (x, y): (u16, u16)) -> bool {
        let centre = (u32::from(search.centre.0), u32::from(search.centre.1));
        let tile = (u32::from(x), u32::from(y));
        self.number_route_query();
        // The start, then at most a step an expansion and the goal's.
        let mut route = [(0u16, 0u16); 2 * ROUTE_CAP as usize];
        let given = (search.kinds, None);
        let count = self.bounded_route((owner, ROUTE_CAP), (centre, tile), given, &mut route);
        let reached = count.filter(|n| *n > 0).is_some_and(|n| {
            let (end_x, end_y) = route[n - 1];
            let end = self.sub_sector_at((u32::from(end_x), u32::from(end_y)));
            let goal = self.sub_sector_at(tile);
            end == goal || self.sub_sectors_linked(&search.kinds, (end, goal))
        });
        assert!(count.is_none_or(|n| n <= route.len()), "a bounded route");
        assert!(search.centre != (x, y) || reached || count.is_none(), "it stands there");
        reached || self.path_area_at(tile) == self.path_area_at(centre)
    }

    /// Whether sub-sector `end` lists `goal` as a neighbour and a unit of allowance `kinds`
    /// may cross between them (`AreAIAreasLinked_0042eae8` after `PointerListContains_0041e7c3`):
    /// no corner record from `end` on `goal`'s side, or one with a side of an allowed kind.
    pub(crate) fn sub_sectors_linked(
        &self,
        kinds: &[bool; crate::subsectors::KINDS],
        (end, goal): (u16, u16),
    ) -> bool {
        let (Some(from), Some(into)) = (self.graph.get(end), self.graph.get(goal)) else {
            return false;
        };
        if !from.neighbours().contains(&goal) {
            return false;
        }
        let allowed =
            |serial: u16| self.graph.get(serial).is_some_and(|s| kinds[usize::from(s.kind)]);
        let mut links = into.corners().iter().filter(|c| c.neighbour == end).peekable();
        let free = links.peek().is_none();
        assert!(end != goal, "two sub-sectors");
        assert!(end != 0 && goal != 0, "live ones");
        free || links.any(|c| allowed(c.sides.0) || allowed(c.sides.1))
    }

    /// Whether a member of `unit`'s group claims the centre of `tile` at height 0, or a point in
    /// its region cell of 3 tiles a side (`IsPointClaimed_005df23d`).
    fn claimed_near(&self, unit: &Unit, (x, y): (u16, u16)) -> bool {
        if unit.group == crate::active_groups::NO_GROUP {
            return false;
        }
        let cell = |at: f32| crate::scalar::X87::load(at).truncate() / crate::regions::REGION_TILES;
        let own = (
            i32::from(x) / crate::regions::REGION_TILES,
            i32::from(y) / crate::regions::REGION_TILES,
        );
        let mut claims =
            self.units().iter().filter(|u| u.group == unit.group).filter_map(|u| u.claim);
        // A claim of the same point lies in the same cell.
        let claimed = claims.any(|(x, y, _)| (cell(x), cell(y)) == own);
        assert!(own.0 >= 0 && own.1 >= 0, "a cell of the grid");
        claimed
    }

    /// A place picked (0060f298..0060f2dd): contact for the owner when an enemy stands in the
    /// box round the unit, and the centre of the place, off the grid too, claimed in its group.
    fn place_picked(&mut self, index: u32, (x, y): (u16, u16)) {
        let owner = self.units()[crate::map::index(index)].owner;
        // Looked for whether or not the owner has contact already: the search marks the targets
        // it finds no path to (`crate::behavior::unreachable`).
        if let Some(target) = self.target_in_box(index) {
            self.mark_contact(owner, target);
        }
        let centre = place_centre((x, y));
        self.claim_point(index, (centre.0, centre.1, 0.0));
        assert!(near_grid((x, y)), "no farther off than a search or draw goes");
        assert!(self.units()[crate::map::index(index)].owner == owner, "the unit's own claim");
    }

    /// The target unit `index` would pick in the box round its own tile
    /// (`FindTargetInBoxAroundUnit_0062ebd2`, `crate::behavior::target_scan`); none for a unit
    /// that does no damage or is held.
    fn target_in_box(&mut self, index: u32) -> Option<u32> {
        if self.units()[crate::map::index(index)].held {
            return None;
        }
        let found = self.find_target(index, self.region_tile(index), 1.0);
        assert!(found.is_none_or(|at| at != index), "nobody is at war with itself");
        assert!(found.is_none_or(|at| self.units()[crate::map::index(at)].alive), "the living");
        found
    }

    /// The picker's fallback (`FUN_0060eda9` at 0060f1b4, read in the decompilation): with the
    /// unit's tile on the grid, a unit that does not fly (`class+0x5d4` bit 0 clear, read at
    /// 0060f1f5; [`crate::flight::flies`]: airplanes, helicopters and air animals) takes a random
    /// point (slot 8,
    /// `EEAIArea::GetRandomPoint` 004115b4, its draws) of the area record it stands in
    /// (`GetAIAreaOfUnit_0042c49a`), and a flyer one of a random area: the areas whose kind is
    /// not the edge (`+0xd8 != 4`), listed from the last id down (`FUN_00426168`), one drawn
    /// (`FUN_0063323f(0, n - 1)`), then its random point. No area leaves the target as it was.
    /// Off the grid (a held unit), two draws `a = U(0, W - 1)` and `b = U(0, H - 1)` over the
    /// map's diamond dimensions give the tile `(a + b, b + H - a)`.
    fn explore_fallback(&mut self, unit: &Unit) -> Option<(u16, u16)> {
        let side = self.map().side();
        let (x, y) = self.anchor(unit);
        if unit.held || x >= side || y >= side {
            let (w, h) = self.map().dimensions();
            let a = self.random_integer(0, w - 1);
            let b = self.random_integer(0, h - 1);
            return Some(kept(diamond_tile((w, h), (a, b))));
        }
        let flies = crate::flight::flies(self.class_of(unit).unit_class);
        let area = if flies {
            let count = self.continents().count();
            let mut listed = 0u32;
            for id in (1..=count).rev() {
                let kind = self.continents().area(id).map_or(crate::continents::EDGE, |a| a.kind);
                listed += u32::from(kind != crate::continents::EDGE);
            }
            if listed == 0 {
                return None;
            }
            let k = self.random_below(listed);
            // The `k`-th area from the last id down that is not the edge.
            let mut seen = 0u32;
            let mut chosen = 0u16;
            for id in (1..=count).rev() {
                let kind = self.continents().area(id).map_or(crate::continents::EDGE, |a| a.kind);
                if kind != crate::continents::EDGE {
                    if seen == k {
                        chosen = id;
                        break;
                    }
                    seen += 1;
                }
            }
            chosen
        } else {
            self.area_at((x, y))
        };
        if area == 0 {
            return None;
        }
        let (px, py) = crate::computer::towns::area_random_point(self, area);
        let tile = (u32::try_from(px).unwrap_or(0), u32::try_from(py).unwrap_or(0));
        assert!(tile.0 < side && tile.1 < side, "a tile of the area");
        assert!(area <= self.continents().count(), "a labelled area");
        Some((to_half(tile.0), to_half(tile.1)))
    }

    /// The conditions an explore goal answers, `None` for the others.
    pub(crate) fn explore_condition(&self, unit: &Unit, id: u16) -> Option<bool> {
        let answer = match (id, unit.goal.target) {
            (GOAL_IS_EXPLORE, target) => matches!(target, Target::Explore { .. }),
            (SEARCHING_FOR_AREA_TO_EXPLORE, Target::Explore { window, .. }) => window != 0,
            (SEARCHING_FOR_AREA_TO_EXPLORE, _) => false,
            _ => return None,
        };
        assert!(!answer || matches!(unit.goal.target, Target::Explore { .. }), "an explorer's");
        assert!(id == GOAL_IS_EXPLORE || id == SEARCHING_FOR_AREA_TO_EXPLORE, "its own conditions");
        Some(answer)
    }
}

/// The tile `(a + b, b + H - a)` the picker's fallback makes of its two draws (0060eda9), signed
/// as the original keeps it: with the diamond wider than it is high, a large `a` takes the second
/// number below zero, off the grid.
fn diamond_tile((w, h): (u32, u32), (a, b): (u32, u32)) -> (i16, i16) {
    assert!(a < w, "drawn in the width");
    assert!(b < h, "drawn in the height");
    let short = |v: u32| i16::try_from(v).expect("a map's dimension");
    (short(a + b), short(b + h) - short(a))
}

/// `value`'s square root rounded to the nearest whole number, as the picker rounds the `f32` of
/// the `double` root: no root of a whole number lies near enough a half for either to matter.
fn rounded_root(value: u32) -> u32 {
    assert!(value <= 2 * crate::map::SIDE_MAX * crate::map::SIDE_MAX, "a diagonal's square");
    let root = value.isqrt();
    let rounded = if value - root * root > root { root + 1 } else { root };
    assert!(rounded <= root + 1, "the nearest");
    rounded
}

/// A tile coordinate with a sign, for the rings, which run off the grid.
fn to_signed(value: u16) -> i16 {
    let signed = i16::try_from(value).expect("map sides are at most 512");
    assert!(signed >= 0, "a tile of the grid");
    signed
}

/// A tile as an explore goal keeps its place.
pub(crate) fn kept((x, y): (i16, i16)) -> (u16, u16) {
    let bits = |at: i16| u16::from_ne_bytes(at.to_ne_bytes());
    let place = (bits(x), bits(y));
    assert_eq!(signed(place.0), x, "nothing lost");
    assert_eq!(signed(place.1), y, "nothing lost");
    place
}

/// A coordinate of an explore goal's place, below 0 for one off the grid that way.
pub(crate) fn signed(at: u16) -> i16 {
    i16::from_ne_bytes(at.to_ne_bytes())
}

/// Whether an explore goal's place is on a grid of side `side`. A search still open may hold the
/// last tile it looked at off it: a coordinate below 0 is kept as its two's complement, which
/// is past every side too.
pub(crate) fn on_grid(side: u32, (x, y): (u16, u16)) -> bool {
    assert!(side <= crate::map::SIDE_MAX, "a map's side");
    let on = u32::from(x) < side && u32::from(y) < side;
    assert!(!on || (signed(x) >= 0 && signed(y) >= 0), "tiles count from 0");
    on
}

/// Whether an explore goal's place lies no farther off the largest map's grid than a place picked
/// can: a ring's radius past a side, or the fallback's draws below 0. A file with one farther
/// off is refused.
pub(crate) fn near_grid((x, y): (u16, u16)) -> bool {
    let reach = i32::try_from(RADIUS_MAX).expect("a small radius");
    let side = i32::try_from(crate::map::SIDE_MAX).expect("a map's side");
    let near = |at: u16| (-reach..side + reach).contains(&i32::from(signed(at)));
    assert!(near(0), "the map's corner");
    assert!(!near(0x8000), "a tile no map has near it");
    near(x) && near(y)
}

/// The centre of an explore goal's place, off the grid too (`0060f318`: `fild` of `+0x3c` and
/// `+0x40`, plus 0.5).
pub(crate) fn place_centre((x, y): (u16, u16)) -> (f32, f32) {
    let centre = (f32::from(signed(x)) + 0.5, f32::from(signed(y)) + 0.5);
    assert_eq!(centre.0 < 0.0, signed(x) < 0, "off the grid that way");
    assert_eq!(centre.1 < 0.0, signed(y) < 0, "off the grid that way");
    centre
}

/// A tile coordinate as a goal keeps it.
fn to_half(value: u32) -> u16 {
    let half = u16::try_from(value).expect("map sides are at most 512");
    assert!(u32::from(half) == value, "lossless");
    half
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::{RESCOUT, Ring, SKIP_SEARCH, diamond_tile, rounded_root};
    use super::{kept, near_grid, on_grid, place_centre};
    use crate::behavior::Target;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// The fallback's tile on the grid, past its far side, and below zero on a wide diamond.
    #[test]
    fn the_fallback_tile_can_lie_off_the_grid() {
        assert_eq!(diamond_tile((10, 10), (3, 4)), (7, 11));
        assert_eq!(diamond_tile((30, 10), (14, 4)), (18, 0), "the edge");
        assert_eq!(diamond_tile((30, 10), (29, 0)), (29, -19), "below zero, and kept");
    }

    /// An explorer whose search is over and who stands in no area keeps the last tile its search
    /// looked at, off the grid too (`cargo edges` seed 6, tick 10359): its group's claim is that
    /// place's centre (0060f2c2), and it is led to the map's corner, for
    /// `TileCentrePosition_0051200b` leaves PrepareToMove's zeroed point for a tile off the map.
    /// An airplane that takes off steers for the centre itself (0060f318), but picks again for
    /// one at most half a tile along both sides (005fb8e7). The place outlives a save.
    #[test]
    fn a_place_off_the_grid_is_kept_when_there_is_no_area() {
        let mut fixture = Fixture::sized(12);
        let mut world = fixture.world(5);
        let index = explorer(&mut world, 1, 12.5);
        world.group_build(1, &[index]).unwrap();
        let unit = world.units()[crate::map::index(index)];
        let (x, y) = unit.tile();
        world.map_mut().set_area(x, y, 0);
        assert_eq!(world.area_at(unit.tile()), 0, "it stands in no area");
        let off = kept((-3, 27));
        world.unit_mut(index).goal.target =
            Target::Explore { x: off.0, y: off.1, window: 0, modes: SKIP_SEARCH, tried: 0 };
        let before = world.random_state();
        world.find_unexplored(index);
        assert_eq!(goal(&world, index), (off, 0, SKIP_SEARCH | RESCOUT, 0), "the place it had");
        assert_eq!(draws(before, world.random_state()), Some(0), "nothing drawn");
        let claim = |world: &World<'_>| world.units()[crate::map::index(index)].claim;
        assert_eq!(claim(&world), Some((-2.5, 27.5, 0.0)), "the centre, signed");
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(world.takeoff_aim(&unit).map(|p| (p[0], p[1])), Some((-2.5, 27.5)));
        assert_eq!(world.goal_destination(index), Some((0, 0)), "the map's corner");
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(world.destination_point(&unit, (0, 0)), ((0.0, 0.0), Some(0.0)));
        assert_eq!(claim(&world), Some((0.0, 0.0, 0.0)), "claimed as it is asked");
        assert!(near_grid(off) && !near_grid(kept((-726, 0))) && !near_grid(kept((0, 1237))));
        let sum = world.checksum();
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        crate::save::load(&mut world, &bytes[..length]).unwrap();
        assert_eq!((goal(&world, index).0, world.checksum()), (off, sum), "after a save");
    }

    /// `ListSquareRingTiles_00633338`'s order: the row above by rising x, the sides from the top
    /// down, left then right, the row below by rising x; a ring of 0 lists its centre twice.
    #[test]
    fn rings_list_rows_then_sides() {
        let ring = Ring::round((10, 20), 1);
        let expected =
            [(9, 21), (10, 21), (11, 21), (9, 20), (11, 20), (9, 19), (10, 19), (11, 19)];
        assert_eq!(ring.tiles(), expected);
        assert_eq!(Ring::round((4, 5), 0).tiles(), [(4, 5), (4, 5)]);
        let wide = Ring::round((3, 3), 40);
        assert_eq!(wide.tiles().len(), 320, "8 a tile of radius");
        assert_eq!(wide.tiles()[81..85], [(-37, 42), (43, 42), (-37, 41), (43, 41)]);
    }

    /// The cap's root is the nearest whole number to the true one, for every box of a map.
    #[test]
    fn the_cap_is_the_rounded_diagonal() {
        for side in 0..512u32 {
            for other in [0, 1, side / 2, side] {
                let square = side * side + other * other;
                let root = f64::from(square).sqrt();
                #[allow(clippy::cast_possible_truncation, reason = "the original's store")]
                let stored = f64::from(root as f32).round_ties_even();
                assert_eq!(f64::from(rounded_root(square)), stored, "{side} by {other}");
            }
        }
    }

    /// An explorer of `player` at `(at, at)` with an explore goal, made but not entered.
    fn explorer(world: &mut World<'_>, player: u8, at: f32) -> u32 {
        let id = world.spawn(player, 1, at, at, None).unwrap();
        let index = world.owned(player, id).unwrap();
        let (x, y) = world.units()[crate::map::index(index)].tile();
        let tile = (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
        world.unit_mut(index).goal.target = Target::explore(tile);
        index
    }

    /// The goal of explorer `index`: its place, window, modes and number.
    fn goal(world: &World<'_>, index: u32) -> ((u16, u16), u16, u8, u16) {
        let unit = world.units()[crate::map::index(index)];
        let Target::Explore { x, y, window, modes, tried } = unit.goal.target else {
            panic!("still exploring")
        };
        ((x, y), window, modes, tried)
    }

    /// How many draws lead from generator state `before` to `after`.
    fn draws(before: u32, after: u32) -> Option<usize> {
        let mut probe = rts_engine::random::Random::with_state(before);
        (0..20_000).find(|_| {
            let reached = probe.state() == after;
            probe.next_in_series();
            reached
        })
    }

    /// A goal once routed stays routed through every later pick (slot 23, 004c2085, clears the
    /// attempts alone), so no second route is asked for.
    #[test]
    fn a_routed_goal_picks_its_next_place_routed() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let index = explorer(&mut world, 1, 6.5);
        world.find_unexplored(index);
        assert!(!world.units()[crate::map::index(index)].goal.routed(), "a fresh goal");
        world.unit_mut(index).goal.mark_routed();
        world.find_unexplored(index);
        let goal = world.units()[crate::map::index(index)].goal;
        assert!(goal.routed(), "still routed");
        assert_eq!(goal.tried(), 0, "its attempts from 0");
    }

    /// A human's explorer searches rings: each ring it looks at is shuffled whole, a draw for
    /// every tile but the first, the tile taken is the last unexplored one of the shuffled ring
    /// (replayed here from the generator's state), and the search closes, with no mode set.
    #[test]
    fn a_person_s_explorer_takes_a_shuffled_ring_s_tile() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let index = explorer(&mut world, 1, 6.5);
        let sight = 3i16;
        assert_eq!(world.class_of(&world.units()[0]).line_of_sight.to_bits(), 3.0f32.to_bits());
        let mut replay = rts_engine::random::Random::with_state(world.random_state());
        let before = world.random_state();
        world.find_unexplored(index);
        let (place, window, modes, tried) = goal(&world, index);
        assert_eq!((window, modes, tried), (0, 0, 0), "found at once, nothing tried");
        assert_eq!(world.map().visibility(1, place.0.into(), place.1.into()), 0, "unexplored");
        let distance = place.0.abs_diff(6).max(place.1.abs_diff(6));
        let mut expected = None;
        let mut spent = 0;
        // The first band: the rings from the sight to the sight and four.
        for radius in sight..sight + 5 {
            let mut ring = Ring::round((6, 6), radius);
            let count = ring.tiles().len();
            for at in 1..count {
                let high = i32::try_from(at).unwrap();
                let other = usize::try_from(replay.integer_stored(0, high)).unwrap();
                ring.tiles.swap(at, other);
                spent += 1;
            }
            let open = ring.tiles().iter().rev().copied().find(|&(x, y)| {
                let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return false };
                let map = world.map();
                x < map.side()
                    && y < map.side()
                    && map.tile(x, y).is_some_and(|t| t.on_map)
                    && !map.edge_line(x, y)
                    && map.visibility(1, x, y) == 0
                    && world.may_stand(&world.units()[0], (x, y))
            });
            if let Some((x, y)) = open {
                expected = Some((x.unsigned_abs(), y.unsigned_abs(), radius.unsigned_abs()));
                break;
            }
        }
        assert_eq!(Some((place.0, place.1, distance)), expected, "the replayed pick");
        assert_eq!(draws(before, world.random_state()), Some(spent), "a draw a tile but one");
    }

    /// A soldier aboard a transport told to explore (emulator game 332, tick 7793): NeoEE gives
    /// it the explore goal and enters FindUnexploredArea (11002) there, drawing for the rings
    /// round its transport, though nothing moves it until it is let out.
    #[test]
    fn a_soldier_aboard_picks_a_place_round_its_transport() {
        use crate::transport::Ferry;
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let transport = world.spawn(1, 3, 8.5, 8.5, None).unwrap();
                let rider = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
                let index = world.index_of(rider).unwrap();
                let unit = world.unit_mut(index);
                (unit.held, unit.ferry) = (true, Ferry::Carried { transport });
                let before = world.random_state();
                world.order_explore(1, rider, false);
                let unit = *world.unit(rider).unwrap();
                assert_eq!((unit.action, unit.held), (super::FIND_UNEXPLORED_AREA, true));
                let sight = world.class_of(&unit).line_of_sight;
                let (place, window, _, _) = goal(world, index);
                let distance = place.0.abs_diff(8).max(place.1.abs_diff(8));
                assert!(window > 0 || f32::from(distance) >= sight, "a ring round the transport");
                let spent = draws(before, world.random_state()).unwrap();
                assert!(spent >= 23, "a ring of radius 3 shuffled at least, {spent}");
            },
        );
    }

    /// Everything explored, the rings refuse every tile: the window opens by 5 until it meets
    /// the cap, the diagonal of the unit's path area's box, then the fallback picks a point of
    /// the area and sets re-scout, so the next entry makes no search. Each entry's draws are
    /// its rings' alone until then.
    #[test]
    fn rings_run_to_the_cap_then_the_fallback_ends_them() {
        let mut fixture = Fixture::sized(12);
        let mut world = fixture.world(5);
        world.step(); // The path areas are cut as the first tick runs.
        let index = explorer(&mut world, 1, 12.5);
        crate::computer::mark_all_explored(&mut world, 1);
        let unit = world.units()[crate::map::index(index)];
        let (x0, y0, x1, y1) = world.path_area_box(world.path_area_at(unit.tile())).unwrap();
        let (dx, dy) = (u32::from(x1 - x0), u32::from(y1 - y0));
        let cap = rounded_root(dx * dx + dy * dy);
        let (mut window, mut entries) = (0u32, 0);
        let mut held_on_grid = false;
        loop {
            let before = world.random_state();
            world.find_unexplored(index);
            let (place, open, modes, tried) = goal(&world, index);
            entries += 1;
            let grown = (window + 5).min(cap - 3);
            let rings = grown.saturating_sub(5) + 3..grown + 3;
            let shuffles: u32 = rings.map(|r| 8 * r - 1).sum();
            let made = draws(before, world.random_state()).unwrap();
            if grown + 3 < cap {
                assert_eq!((u32::from(open), modes), (grown, 0), "the search stays open");
                assert_eq!(made, shuffles as usize, "its rings' draws");
                // An explored tile is passed over, not tried; but the last one looked at is
                // the goal's place, which the next entry adds when it is on the grid.
                assert!(tried != 0 || !held_on_grid, "the place last held is tried");
                held_on_grid = on_grid(world.map().side(), place);
                window = grown;
            } else {
                assert_eq!((open, modes), (0, RESCOUT), "the fallback closes it");
                assert!(made > shuffles as usize, "and draws its point");
                break;
            }
        }
        assert!(entries > 1, "more than one band on the fixture's map");
        let before = world.random_state();
        world.find_unexplored(index);
        assert!(draws(before, world.random_state()).unwrap() < 20, "no ring is shuffled again");
        assert_eq!(goal(&world, index).2, RESCOUT);
    }

    /// A flyer's search, which refuses every tile, leaves the goal at the last tile it looked at,
    /// the first of the shuffled ring, off the grid too, and an airplane flies toward its centre
    /// until the next band (0060f318): NeoEE's bomber in fleet game 313 (tick 7900) turned toward
    /// (-15, 137). The next entry's tried tiles pass such a place over.
    #[test]
    fn a_flyer_s_search_holds_the_last_tile_it_looked_at() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 3;
        let mut world = fixture.world(5);
        let index = explorer(&mut world, 1, 6.5);
        let side = world.map().side();
        let (mut off, mut open) = (0, 0);
        for _ in 0..40 {
            world.unit_mut(index).goal.target = Target::explore((6, 6));
            let mut replay = rts_engine::random::Random::with_state(world.random_state());
            world.find_unexplored(index);
            let mut last = (0, 0);
            for radius in 3..8 {
                let mut ring = Ring::round((6, 6), radius);
                for at in 1..ring.tiles().len() {
                    let high = i32::try_from(at).unwrap();
                    let other = usize::try_from(replay.integer_stored(0, high)).unwrap();
                    ring.tiles.swap(at, other);
                }
                last = ring.tiles()[0];
            }
            let (place, window, _, _) = goal(&world, index);
            if window == 0 {
                continue;
            }
            open += 1;
            assert_eq!(place, kept(last), "the last ring's first tile");
            let centre = (f32::from(last.0) + 0.5, f32::from(last.1) + 0.5);
            assert_eq!(place_centre(place), centre, "aimed at there");
            off += u32::from(!on_grid(side, place));
            world.find_unexplored(index);
        }
        assert!(open > 0 && off > 0, "some off the grid: {off} of {open}");
    }

    /// A place already tried is never picked again, though it is still unexplored: entered over
    /// and over without moving, the explorer is given a new place each time, the last one
    /// joining the tiles tried. A world saved and loaded between goes on alike.
    #[test]
    fn a_place_is_picked_once() {
        let mut fixture = Fixture::sized(12);
        let mut world = fixture.world(9);
        let index = explorer(&mut world, 1, 12.5);
        let mut seen = std::vec::Vec::new();
        for _ in 0..6 {
            world.find_unexplored(index);
            let (place, window, modes, tried) = goal(&world, index);
            if window != 0 || modes != 0 {
                continue;
            }
            assert!(!seen.contains(&place), "{place:?} again");
            assert!(seen.iter().all(|tile| world.explore_tried.contains(tried, *tile)));
            seen.push(place);
        }
        assert!(seen.len() >= 3, "several places");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other = Fixture::sized(12);
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut world);
        for world in [&mut world, &mut loaded] {
            world.find_unexplored(index);
        }
        assert_eq!(goal(&world, index), goal(&loaded, index), "the same next place");
        crate::digest::assert_alike(&loaded, &world);
    }

    /// A place picked, the box round the explorer is searched for a target whether or not its
    /// owner has contact already (`PickTarget_0060eda9`, 0060f298: `FindTargetInBoxAroundUnit`
    /// is asked first, `MarkContact` reads the state): an enemy across water, in sight with no
    /// way to it, is marked unreachable either way.
    #[test]
    fn an_explorer_looks_for_targets_with_contact_made() {
        for state in [crate::war::NO_CONTACT, crate::war::CONTACT] {
            let mut fixture = Fixture::sized(24);
            fixture.players = 3;
            fixture.classes[1].line_of_sight = 12.0;
            fixture.classes[1].range = 1.0;
            fixture.classes[1].passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
            let mut world = fixture.world(3);
            for x in 20..23 {
                for y in 0..world.map().side() {
                    world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
                }
            }
            world.analyze_map();
            world.build_sub_sectors();
            let index = world.spawn(1, 1, 25.5, 24.5, None).unwrap();
            let index = world.index_of(index).unwrap();
            let across = world.spawn(2, 1, 18.5, 24.5, None).unwrap();
            world.set_war_state(1, state);
            world.unit_mut(index).goal.target = Target::explore((25, 24));
            world.find_unexplored(index);
            let unit = world.units()[crate::map::index(index)];
            assert!(unit.unreachable.find(across).is_some(), "given up in war state {state}");
            assert_eq!(world.wars[1].state, state, "no target found, no contact made");
        }
    }

    /// The Lighthouse (object 59) of its owner sends a ship's explorer straight to the fallback
    /// with both modes set; without it, or for a unit of another family, the rings are searched.
    #[test]
    fn the_lighthouse_s_ships_skip_the_search() {
        for (family, lighthouse, modes) in
            [(9, true, RESCOUT | SKIP_SEARCH), (9, false, 0), (8, true, 0)]
        {
            let mut fixture = Fixture::new();
            fixture.classes[1].family = family;
            let mut world = fixture.world(5);
            let index = explorer(&mut world, 1, 6.5);
            let wonder = world.spawn(1, 2, 5.5, 7.5, None).unwrap();
            if lighthouse {
                let wonder = world.owned(1, wonder).unwrap();
                world.unit_mut(wonder).class = super::LIGHTHOUSE;
            }
            // The class table of the fixture ends before 59: only the goal's modes are read.
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(world.explore_modes(&unit, 0), modes, "family {family}");
        }
    }

    /// The picker (`FUN_0060eda9`): computer player 1's explorer is in re-scout mode, so it
    /// skips the rings and takes a random point of the area it stands in, drawn, closing the
    /// search; human player 2's searches its first band and finds an unexplored tile.
    #[test]
    fn a_computer_s_explorer_takes_a_point_of_its_area() {
        use crate::behavior::Target;
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.step(&mut world);
        assert!(!world.is_human(1) && world.is_human(2), "1 a computer, 2 a human");
        let explore = |world: &mut World<'_>, player: u8, at: f32| {
            let id = world.spawn(player, 1, at, at, None).unwrap();
            let index = world.owned(player, id).unwrap();
            let (x, y) = world.units()[crate::map::index(index)].tile();
            let home = (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
            world.unit_mut(index).goal.target = Target::explore(home);
            let before = world.random_state();
            world.find_unexplored(index);
            let unit = world.units()[crate::map::index(index)];
            let Target::Explore { x, y, window, .. } = unit.goal.target else { panic!() };
            (before != world.random_state(), (u32::from(x), u32::from(y)), window, unit.tile())
        };
        let (drew, target, window, tile) = explore(&mut world, 1, 6.5);
        assert!(drew, "the area's point is drawn");
        assert_eq!(window, 0, "the search closes");
        assert_eq!(world.area_at(target), world.area_at(tile), "a point of its own area");
        let (drew, target, window, _) = explore(&mut world, 2, 5.5);
        assert!(drew, "the rings are shuffled");
        assert_eq!(window, 0, "found in the first band");
        assert_eq!(world.map().visibility(2, target.0, target.1), 0, "unexplored");
    }

    /// The fallback tells fliers by the class's flying bit (`class+0x5d4 & 1`, 0060f1f5), which
    /// helicopters carry too: a computer's helicopter explorer (unit class 7) draws one of the
    /// map's areas first, one draw more than the same unit walking, which takes its own area.
    #[test]
    fn a_helicopter_explorer_draws_an_area() {
        use crate::behavior::Target;
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let draws = |unit_class: i32| {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].unit_class = unit_class;
            let mut world = fixture.world(5);
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let mut computers =
                Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            computers.step(&mut world);
            let id = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            let index = world.owned(1, id).unwrap();
            world.unit_mut(index).goal.target = Target::explore((6, 6));
            let before = world.random_state();
            world.find_unexplored(index);
            let mut probe = rts_engine::random::Random::with_state(before);
            let count = (0..64).find(|_| {
                let reached = probe.state() == world.random_state();
                probe.next_in_series();
                reached
            });
            count.expect("a few draws")
        };
        let (walking, flying) = (draws(0), draws(7));
        assert!(walking >= 1, "the area's point is drawn");
        assert_eq!(flying, walking + 1, "the helicopter draws its area first");
    }

    /// Who asks for the exploring is on the goal (`EEUGExplore` 0060ec79's argument, `+0x1c`): a
    /// trigger's (005b1b11) is a player's order; the Explore button's (004b6297) and a computer
    /// player's scout's (0047bba6) are not.
    #[test]
    fn a_scout_s_goal_is_no_order() {
        use crate::behavior::Target;
        super::super::citizens::tests::with_fixture(
            |_| {},
            |world| {
                let id = world.spawn(1, 2, 8.5, 8.5, None).unwrap();
                for ordered in [false, true] {
                    world.order_explore(1, id, ordered);
                    let goal = world.unit(id).unwrap().goal;
                    assert!(matches!(goal.target, Target::Explore { .. }), "it explores");
                    assert_eq!(goal.player, ordered);
                }
            },
        );
    }
}

//! The world's largest fixed-capacity tables, which the caller provides with the unit table
//! ([`crate::units::Storage::tables`]) rather than the world holding them by value.
//!
//! A world held inline these, some 1.1 MB of its 1.5 MB; a debug build copies a value that
//! size through every frame that builds, moves or returns it, so making a world took about
//! 7 MB of the main thread's 8 MB stack. Held by reference, the world is a few hundred
//! kilobytes, and its constructor resets these in place ([`Tables::reset`]), field by field.
//! Nothing about them changes but where they live: the world reads and writes them as before,
//! and saves and hashes them as before.

use crate::calamity::{CALAMITIES_MAX, Calamity};
use crate::computer::gatherers::Gatherers;
use crate::computer::groups;
/// The room of the computer players' listed tasks (`crate::units::Storage::tasks`), which is not
/// built here: 6 MB, a slice the caller makes on the heap.
pub use crate::computer::tasks::{TASKS_MAX, Task};
use crate::world::PLAYER_COUNT_MAX;

/// The tables a world borrows (see the module's note). Make one with [`Tables::new`] on the
/// heap, once, and hand it to every world built after: each resets it.
#[derive(Debug)]
pub struct Tables {
    pub(crate) goal_queues: crate::goal_queues::GoalQueues,
    pub(crate) far_waypoints: crate::far_waypoints::FarWaypoints,
    pub(crate) repair_sites: crate::repair_sites::RepairSites,
    pub(crate) queue_tails: crate::queue_tails::Tails,
    pub(crate) path_areas: crate::path_areas::PathAreas,
    pub(crate) continents: crate::continents::Continents,
    pub(crate) computer_state: crate::computer::State,
    pub(crate) choke_points: crate::choke_points::ChokePoints,
    pub(crate) rectangles: crate::rectangle_areas::Rectangles,
    pub(crate) gatherers: [Gatherers; PLAYER_COUNT_MAX],
    pub(crate) moves: crate::group_move::Moves,
    pub(crate) forests: crate::forest_areas::Forests,
    pub(crate) events: [crate::player_events::Events; PLAYER_COUNT_MAX],
    pub(crate) tech_nodes: [crate::tech_nodes::TechNodes; PLAYER_COUNT_MAX],
    pub(crate) records: crate::computer::records::Records,
    pub(crate) unit_list: crate::unit_list::UnitList,
    pub(crate) added: crate::active::Added,
    pub(crate) owner_lists: crate::owner_lists::OwnerLists,
    pub(crate) region_cells: crate::region_cells::Cells,
    pub(crate) given_up: crate::given_up::Spill,
    pub(crate) standing: crate::computer::standing::Standing,
    pub(crate) unit_paths: crate::unit_paths::UnitPaths,
    pub(crate) unit_swaps: crate::unit_swaps::UnitSwaps,
    pub(crate) gone_bodies: crate::gone_bodies::GoneBodies,
    pub(crate) routes: crate::routes::Queue,
    pub(crate) shots: [crate::shots::Shot; crate::shots::SHOTS_MAX],
    pub(crate) remains: [crate::remains::Remains; crate::remains::REMAINS_MAX],
    pub(crate) farm_grounds: crate::farm_ground::FarmGrounds,
    pub(crate) calamities: [Calamity; CALAMITIES_MAX],
    pub(crate) town_lists: crate::town_list::TownLists,
    pub(crate) personnel: [crate::computer::personnel::Pool; PLAYER_COUNT_MAX],
    pub(crate) centers: [crate::computer::expansion::Centers; PLAYER_COUNT_MAX],
    pub(crate) walls: [crate::computer::walls::Walls; PLAYER_COUNT_MAX],
    pub(crate) aid: [Packages; PLAYER_COUNT_MAX],
    pub(crate) combat: crate::computer::tasks::Combat,
    /// Scratch: the points of the armies being told apart (`crate::computer::intelligence`).
    pub(crate) muster: crate::computer::intelligence::Points,
    /// Scratch: the state of the computer player that thinks (`crate::computer`).
    pub(crate) spare: crate::computer::Computer,
}

/// One player's aid packages (`crate::computer::aid`).
pub(crate) type Packages = [crate::computer::aid::Package; crate::computer::aid::PACKAGES_MAX];

impl Tables {
    /// Tables as a new world starts them.
    #[allow(clippy::large_stack_arrays, reason = "built once, by the caller, for every world")]
    pub fn new() -> Tables {
        let tables = Tables {
            goal_queues: crate::goal_queues::GoalQueues::EMPTY,
            far_waypoints: crate::far_waypoints::FarWaypoints::EMPTY,
            repair_sites: crate::repair_sites::RepairSites::EMPTY,
            queue_tails: crate::queue_tails::Tails::EMPTY,
            path_areas: crate::path_areas::PathAreas::EMPTY,
            continents: crate::continents::Continents::EMPTY,
            computer_state: crate::computer::State::default(),
            choke_points: crate::choke_points::ChokePoints::EMPTY,
            rectangles: crate::rectangle_areas::Rectangles::EMPTY,
            gatherers: [Gatherers::default(); PLAYER_COUNT_MAX],
            moves: crate::group_move::Moves::EMPTY,
            forests: crate::forest_areas::Forests::EMPTY,
            events: [const { crate::player_events::Events::EMPTY }; PLAYER_COUNT_MAX],
            tech_nodes: [crate::tech_nodes::TechNodes::EMPTY; PLAYER_COUNT_MAX],
            records: crate::computer::records::Records::EMPTY,
            unit_list: crate::unit_list::UnitList::EMPTY,
            added: crate::active::Added::EMPTY,
            owner_lists: crate::owner_lists::OwnerLists::EMPTY,
            region_cells: crate::region_cells::Cells::EMPTY,
            given_up: crate::given_up::Spill::EMPTY,
            standing: crate::computer::standing::Standing::EMPTY,
            unit_paths: crate::unit_paths::UnitPaths::EMPTY,
            unit_swaps: crate::unit_swaps::UnitSwaps::EMPTY,
            gone_bodies: crate::gone_bodies::GoneBodies::EMPTY,
            routes: crate::routes::Queue::default(),
            shots: [crate::shots::Shot::default(); crate::shots::SHOTS_MAX],
            remains: [crate::remains::Remains::default(); crate::remains::REMAINS_MAX],
            farm_grounds: crate::farm_ground::FarmGrounds::new(),
            calamities: [Calamity::default(); CALAMITIES_MAX],
            town_lists: crate::town_list::TownLists::EMPTY,
            personnel: [crate::computer::personnel::Pool::EMPTY; PLAYER_COUNT_MAX],
            centers: [crate::computer::expansion::Centers::default(); PLAYER_COUNT_MAX],
            walls: [crate::computer::walls::Walls::default(); PLAYER_COUNT_MAX],
            aid: [[Default::default(); crate::computer::aid::PACKAGES_MAX]; PLAYER_COUNT_MAX],
            combat: crate::computer::tasks::Combat::EMPTY,
            muster: crate::computer::intelligence::Points::EMPTY,
            spare: crate::computer::Computer::BLANK,
        };
        assert_eq!(tables.events.len(), PLAYER_COUNT_MAX, "a player's events each");
        tables
    }

    /// Puts every table back as [`Tables::new`] makes it, in place, a field at a time, so no
    /// copy of the whole passes through the stack.
    pub(crate) fn reset(&mut self) {
        self.goal_queues.reset();
        self.far_waypoints.clear();
        self.repair_sites.clear();
        self.queue_tails.clear();
        self.path_areas = crate::path_areas::PathAreas::EMPTY;
        self.continents = crate::continents::Continents::EMPTY;
        self.computer_state.reset();
        self.choke_points.reset();
        self.rectangles.reset();
        self.gatherers.fill(Gatherers::default());
        self.moves = crate::group_move::Moves::EMPTY;
        self.forests = crate::forest_areas::Forests::EMPTY;
        self.events.iter_mut().for_each(crate::player_events::Events::clear);
        self.tech_nodes.fill(crate::tech_nodes::TechNodes::EMPTY);
        self.records.reset();
        self.unit_list.reset();
        self.added = crate::active::Added::EMPTY;
        self.owner_lists = crate::owner_lists::OwnerLists::EMPTY;
        self.region_cells.reset();
        self.given_up.reset();
        self.unit_paths.clear();
        self.unit_swaps.clear();
        self.gone_bodies.clear();
        self.standing.reset();
        self.routes.reset();
        self.shots.fill(crate::shots::Shot::default());
        self.remains.fill(crate::remains::Remains::default());
        self.farm_grounds.clear();
        self.calamities.fill(Calamity::default());
        self.town_lists.reset();
        self.personnel.fill(crate::computer::personnel::Pool::EMPTY);
        self.centers.fill(crate::computer::expansion::Centers::default());
        self.walls.fill(crate::computer::walls::Walls::default());
        self.aid.iter_mut().for_each(|packages| packages.fill(Default::default()));
        self.combat.reset();
        assert!(self.events.iter().all(|e| e.all().is_empty()));
        assert!(self.centers.iter().all(|c| c.count == 0), "no center of the world before");
    }
}

impl Default for Tables {
    fn default() -> Tables {
        Tables::new()
    }
}

/// The path manager's tables, which the caller provides beside [`Tables`] (`Storage::paths`):
/// together they would be more than a thread building them can hold on its stack, so each is
/// built and boxed apart. The path manager (`crate::paths`), whose queue holds a request for
/// every unit at most, and the computer players' lists of the units it gave up on
/// (`crate::computer::swept`).
#[derive(Debug)]
pub struct PathTables {
    pub(crate) paths: crate::paths::Manager,
    pub(crate) swept: crate::computer::swept::Listed,
    /// The slices' memo of the tiles' step terms (`crate::move_costs::Memo`): scratch.
    pub(crate) memo: crate::move_costs::Memo,
    /// The units each tile anchors (`crate::anchors`), derived.
    pub(crate) anchors: crate::anchors::Anchors,
    /// The slots of each owner's units, the kept and the queued (`crate::rosters`), derived.
    pub(crate) rosters: crate::rosters::Rosters,
    /// What one gatherer's searches found of the trees beside it: scratch.
    pub(crate) passes: crate::behavior::passes::Passes,
}

impl PathTables {
    /// The path tables as a new world starts them.
    #[allow(clippy::large_stack_arrays, reason = "built once, by the caller, for every world")]
    pub fn new() -> PathTables {
        let tables = PathTables {
            paths: crate::paths::Manager::default(),
            swept: crate::computer::swept::Listed::EMPTY,
            memo: crate::move_costs::Memo::new(),
            anchors: crate::anchors::Anchors::EMPTY,
            rosters: crate::rosters::Rosters::EMPTY,
            passes: crate::behavior::passes::Passes::new(),
        };
        assert!(tables.paths.queue().is_empty(), "nothing waits");
        assert!(tables.swept.entries().is_empty(), "nothing listed");
        tables
    }

    /// Puts the path tables back as [`PathTables::new`] makes them, in place.
    pub(crate) fn reset(&mut self) {
        self.paths.reset();
        self.swept.reset();
        self.anchors.reset();
        self.rosters.reset();
        assert!(self.paths.queue().is_empty(), "nothing waits");
        assert!(self.swept.entries().is_empty(), "nothing listed");
    }
}

impl Default for PathTables {
    fn default() -> PathTables {
        PathTables::new()
    }
}

/// The attack groups' pools (`crate::computer::groups`), which the caller provides beside
/// [`Tables`] and [`PathTables`], built and boxed apart as they are: with room for the longest
/// request a game makes and a place for every sub-group of each group, some 25 MB, the largest
/// single table.
#[derive(Debug)]
pub struct GroupTables {
    pub(crate) groups: groups::store::Groups,
}

impl GroupTables {
    /// The groups as a new world starts them: none.
    pub fn new() -> GroupTables {
        GroupTables { groups: groups::store::Groups::new() }
    }

    /// Puts them back as [`GroupTables::new`] makes them, in place.
    pub(crate) fn reset(&mut self) {
        self.groups.reset();
    }
}

impl Default for GroupTables {
    fn default() -> GroupTables {
        GroupTables::new()
    }
}

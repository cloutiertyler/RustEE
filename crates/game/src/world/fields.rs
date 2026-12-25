//! Every field of [`World`], classed by whether it decides later play, and the walk over those
//! that do, which the diagnostic digest (`crate::digest`) and the comparison of a loaded save
//! with unbroken play (`crate::save::compare`) share.
//!
//! A field is one of:
//!
//! - **decides**: two worlds that differ in it may play on differently. It is digested and
//!   compared, whether a save keeps it or a load works it out again;
//! - **given**: what the world is built with and play does not change: the rules, the data, the
//!   session's settings. A save does not keep it, since it loads into a world given the same;
//! - **scratch**: written before it is read, within a tick or a call;
//! - **shown**: kept for the view, the session or a tool, and read by no rule.
//!
//! The table below takes `World` apart without `..`, and the types with fields of their own to
//! leave out do the same in their `decides` (a queue's entries past its length, where a run lies
//! in an arena). Every other type is digested and compared by its derived `Debug` and
//! `PartialEq`. So a new field anywhere is covered, or does not compile until it is classed.

use super::World;
use crate::digest::{Each, Packed, Part};
use crate::map::index;
use crate::units::Unit;
use core::fmt::Debug;

/// Where a value comes from: its part, its field's name, and the unit's or the player's slot
/// for a field kept for each (0 for the others).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    pub part: Part,
    pub name: &'static str,
    pub slot: u32,
}

/// What walks the fields that decide, of `WORLDS` worlds at once: one to digest, two to compare.
pub(crate) trait See<const WORLDS: usize> {
    /// The value of `field` in each world.
    fn field<T: Debug + PartialEq>(&mut self, field: Field, values: [T; WORLDS]);
}

/// Whether and how a field decides later play (see the module's note).
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    Decides,
    Given,
    Scratch,
    Shown,
}

/// Classes every field of [`World`]. A field that decides names its part, and may say what of it
/// to read; one `walked` is seen by the function named, entry by entry.
macro_rules! world_fields {
    (
        decides { $($field:ident: $part:ident $(= $read:expr)?;)* }
        walked { $($slotted:ident: $walk:ident;)* }
        given { $($given:ident;)* }
        scratch { $($scratch:ident;)* }
        shown { $($shown:ident;)* }
    ) => {
        /// Every field of [`World`] with its class.
        #[cfg(test)]
        pub(crate) const FIELDS: &[(&str, Class)] = &[
            $((stringify!($field), Class::Decides),)*
            $((stringify!($slotted), Class::Decides),)*
            $((stringify!($given), Class::Given),)*
            $((stringify!($scratch), Class::Scratch),)*
            $((stringify!($shown), Class::Shown),)*
        ];

        /// Shows `see` every field that decides later play, in `worlds`.
        pub(crate) fn see<const WORLDS: usize>(
            worlds: [&World<'_>; WORLDS],
            see: &mut impl See<WORLDS>,
        ) {
            assert!(WORLDS > 0, "a world to see");
            // Every field, so that a new one does not compile until it is classed above.
            let World {
                $($field: _,)*
                $($slotted: _,)*
                $($given: _,)*
                $($scratch: _,)*
                $($shown: _,)*
            } = worlds[0];
            $(
                let field = Field { part: Part::$part, name: stringify!($field), slot: 0 };
                see.field(field, worlds.map(world_fields!(@read $field $(, $read)?)));
            )*
            $($walk(worlds, see);)*
        }
    };
    (@read $field:ident) => { |world| &world.$field };
    (@read $field:ident, $read:expr) => { $read };
}

world_fields! {
    decides {
        tick: Clock;
        step: Clock;
        clock: Clock;
        area_beat: Clock;
        sun: Clock;
        day_cycle: Clock;
        environment: Clock;
        random: Random;
        pending: Commands = |world| world.pending_commands();
        clicks: Commands;
        commanded: Commands;
        unit_swaps: Commands = |world| world.unit_swaps.decides();
        gone_bodies: Commands = |world| world.gone_bodies.all();
        serials: Players;
        keep_alive: Players;
        population_apart: Players;
        population_bonus: Players;
        population_tech_bonus: Players;
        disabled: Players;
        editor_techs: Players;
        obsolete: Players;
        opened: Players;
        shut: Players;
        tech_nodes: Players;
        starting_epochs: Players;
        highest_epochs: Players;
        wonder_gaps: Players;
        conversion_susceptibility: Players;
        elevation_bonus: Players;
        wonder_powers: Players;
        wars: Players;
        teams: Players;
        players_in_use: Players;
        left_before_load: Players;
        computer_kinds: Players;
        replaced: Players;
        civilization_points: Players;
        civilizations: Players = |world| world.civilizations.decides(world.tick);
        events: Players = |world| Each(world.events.iter().map(|events| events.all()));
        conquest: Rules;
        wonders_needed: Rules;
        population_limit: Rules;
        game_epochs: Rules;
        options: Rules;
        scenario_game: Rules;
        handicap_level: Rules;
        gather_factor: Rules;
        variant: Rules;
        over: Rules;
        retaliation_range_squared: Rules;
        media_references: Rules;
        // Which variant of each shared file the loads chose; the models themselves are given.
        models: Rules = |world| world.loaded_variants();
        // Each player's copy of a class where it is no longer the rules'.
        stats: Rules = |world| {
            let base = world.rules.classes.iter().cycle();
            let copies = world.stats.iter().zip(base).enumerate();
            Each(copies.filter(|(_, (copy, base))| copy != base).map(|(at, (copy, _))| (at, copy)))
        };
        sees_all: Map;
        sight_off: Map;
        continents: Analysis = |world| world.continents.decides();
        graph: Analysis = |world| world.graph.decides();
        forests: Analysis = |world| world.forests.decides();
        path_areas: Analysis = |world| world.path_areas.decides();
        choke_points: Analysis = |world| world.choke_points.decides();
        rectangles: Analysis = |world| world.rectangles.decides();
        rectangle_base: Analysis;
        activations: Lists;
        joined: Lists;
        active_back: Lists;
        active_count: Lists;
        leaving_count: Lists;
        added: Lists = |world| world.added.decides();
        owner_lists: Lists = |world| world.owner_lists.decides();
        unit_list: Lists = |world| world.unit_list.decides();
        patrols: Groups;
        herds: Groups = |world| world.herds.decides();
        town_lists: Groups = |world| world.town_lists.decides();
        repair_sites: Groups;
        build_spill: Groups;
        explore_tried: Groups = |world| world.explore_tried.decides();
        given_up: Groups = |world| world.older_marks_decide();
        queue_tails: Groups = |world| world.queue_tails.decides();
        unit_paths: Paths = |world| world.unit_paths_decide();
        searches: Paths;
        paths: Paths = |world| world.paths.decides();
        routes: Paths = |world| world.routes.decides();
        swept: Paths = |world| world.swept.decides();
        land_found: Paths;
        shots: Shots = |world| &world.shots[..world.shot_count];
        shot_count: Shots;
        remains: Shots = |world| world.remains();
        remains_count: Shots;
        farm_grounds: Map = |world| world.farm_grounds.all();
        air_queues: Lists = |world| world.air_queues.all();
        air_loaded: Lists;
        calamities: Shots = |world| world.calamities();
        calamity_count: Shots;
        calamity_serial: Shots;
        computer_state: Computers;
        personnel: Computers = |world| Each(world.personnel.iter().map(|pool| pool.decides()));
        intelligence: Computers;
        standing: Computers = |world| world.standing.decides();
        // A free slot holds nothing.
        groups: Computers = |world| {
            let words = |(player, slot)| world.groups.words(player, slot);
            Each(world.groups.live().flat_map(words))
        };
        aid: Computers;
        research: Computers;
        centers: Computers;
        walls: Computers;
        gatherers: Computers = |world| Each(world.gatherers.iter().map(|lists| lists.decides()));
        records: Computers = |world| world.records.decides();
        tasks: Computers = |world| world.tasks.decides();
        combat: Computers;
        ai_toggles: Computers;
        population_target: Computers;
        ai_variables: Triggers = |world| world.ai_variables.decides();
        scenario_orders: Triggers = |world| world.scenario_orders.decides();
        variables: Triggers;
        chat: Triggers;
        cinematic: Triggers;
        cinematic_end_due: Triggers;
        cell_heads: Indexes = |world| Packed(world.cell_heads, |head| [u64::from(*head)]);
        lookups: Indexes = |world| world.lookups.decides();
        anchors: Indexes = |world| world.anchors.decides();
        region_cells: Indexes = |world| world.region_cells.decides();
        contacts: Indexes = |world| world.contacts.decides();
        places: Indexes = |world| world.places.decides();
        queues: Indexes = |world| world.queues.decides();
        goal_queues: Indexes = |world| world.goal_queues.decides();
    }
    walked {
        players: see_players;
        map: see_map;
        units: see_units;
        unit_count: see_unit_count;
        hot: see_hot;
        path: see_parked;
        route_nodes: see_route_nodes;
        moves: see_moves;
    }
    given {
        // The room for units: whether a game has taken its larger table changes nothing it computes.
        more_units;
        rules;
        behaviors;
        turrets;
        animals;
        civilization_categories;
        // How a game is being set up or loaded, all spent before its first tick, but for the
        // editor's test play, which the session sets for the whole game.
        recording;
        seated;
        cliff_strandings_off;
        as_saved;
    }
    scratch {
        // Every tick draws it before anything reads it.
        tick_draw;
        // Spent at the start, before anything is saved.
        owed_ticks;
        // Counted and spent within one load, under the loading flag.
        repair_draws;
        // Blocks of waypoints, which each unit's chain says where to find: those it leads to are
        // compared with the unit (`World::far_targets`).
        far_waypoints;
        // The points of the armies being told apart, cleared before each use.
        muster;
        // The state of the computer player that thinks, taken over from the world's own.
        spare;
        // The slices' memo of the tiles' step terms.
        memo;
        // Sets of slots that may hold more than they are read for, never less
        // (`World::check_rosters`): what a walk over them gives is the units' own.
        rosters;
        // What one gatherer's searches found, for the length of a call.
        passes;
        // Where `step_with` stands inside a tick: what it is asking its players (`crate::participants`).
        asked;
        hooked;
        thinking;
        gained_thinking;
        // What the units' walk ended, until the same tick's deletions.
        leaving;
        unanswered;
        swept_taken;
        // What the computer players lend, from what they are given (`Computers::hash`): again in
        // the first tick after a load.
        answer_kit;
    }
    shown {
        // The host's own: it runs on no other peer, and what it says reaches every world, the
        // host's too, as a message. A save keeps its flags for the host that loads it.
        civilization_timer;
        wind_yaw;
        swap_log;
        local_inputs;
        local_player;
        cheats_listed;
        tech_sounds;
        flares;
        alerts;
        order_markers;
        strikes;
        shown_graphics;
        probe;
        draws;
    }
}

/// Each player's own record.
fn see_players<const WORLDS: usize>(worlds: [&World<'_>; WORLDS], see: &mut impl See<WORLDS>) {
    for (slot, at) in (0u32..).zip(0..super::PLAYER_COUNT_MAX) {
        let field = Field { part: Part::Players, name: "players", slot };
        see.field(field, worlds.map(|world| &world.players[at]));
    }
    assert!(worlds.iter().all(|world| world.players[0].present), "the world's slot plays");
}

/// The map's shape, what its tiles are, their heights and the sight counters; then the labels
/// and counts the analysis and the units standing on them leave on the tiles.
fn see_map<const WORLDS: usize>(worlds: [&World<'_>; WORLDS], see: &mut impl See<WORLDS>) {
    let at = |part, name| Field { part, name, slot: 0 };
    see.field(at(Part::Map, "map shape"), worlds.map(|world| world.map.shape()));
    let tiles = worlds.map(|world| Packed(world.map.tiles(), |tile| [tile.ground()]));
    see.field(at(Part::Map, "map tiles"), tiles);
    let heights = worlds.map(|world| world.map.heights());
    let bits = |height: &f32| [u64::from(height.to_bits())];
    see.field(at(Part::Map, "map heights"), heights.map(|heights| Packed(heights, bits)));
    let counters = worlds.map(|world| Packed(world.map.counters(), |seen| [u64::from(*seen)]));
    see.field(at(Part::Map, "map visibility counters"), counters);
    let labels = worlds.map(|world| Packed(world.map.tiles(), |tile| tile.labels()));
    see.field(at(Part::Analysis, "map tile labels"), labels);
    assert!(worlds.iter().all(|w| w.map.side() == worlds[0].map.side()), "one map");
}

/// How many slots every one of `worlds` has in use.
fn slots_in_all<const WORLDS: usize>(worlds: [&World<'_>; WORLDS]) -> u32 {
    let fewest = worlds.iter().map(|world| world.unit_count).min().expect("a world to see");
    assert!(worlds.iter().all(|world| index(world.unit_count) <= world.units.len()), "a slot each");
    assert!(worlds.iter().all(|world| fewest <= world.unit_count), "the fewest");
    fewest
}

fn see_unit_count<const WORLDS: usize>(worlds: [&World<'_>; WORLDS], see: &mut impl See<WORLDS>) {
    let field = Field { part: Part::Units, name: "unit count", slot: 0 };
    see.field(field, worlds.map(|world| world.unit_count));
    assert!(worlds.iter().all(|world| index(world.unit_count) <= world.units.len()), "in bounds");
}

/// Each unit with the goals and items it has waiting and its contacts, newest first; then the
/// slots past the count, which must be empty or a later unit would start from leftovers.
fn see_units<const WORLDS: usize>(worlds: [&World<'_>; WORLDS], see: &mut impl See<WORLDS>) {
    let count = slots_in_all(worlds);
    for slot in 0..count {
        let at = |name| Field { part: Part::Units, name, slot };
        let units = worlds.map(|world| (world, &world.units[index(slot)]));
        see.field(at("unit"), units.map(|(_, unit)| decides(unit)));
        see.field(at("production queue"), units.map(|(world, unit)| world.queue(unit)));
        see.field(at("goal queue"), units.map(|(world, unit)| world.goals_queued(unit)));
        see.field(at("goal queue points"), units.map(|(world, unit)| world.spots_queued(unit)));
        let standing = units.map(|(world, unit)| world.standing_queued(unit));
        see.field(at("goal queue standing points"), standing);
        see.field(at("far waypoints"), units.map(|(world, unit)| Each(world.far_targets(unit))));
        see.field(at("contacts"), worlds.map(|world| Each(world.contacts_listed(slot))));
    }
    let rest = worlds.map(|world| {
        let rest = world.units[index(count)..].iter().zip(index(count)..);
        Each(rest.filter(|(unit, _)| **unit != Unit::default()))
    });
    see.field(Field { part: Part::Units, name: "units past the count", slot: 0 }, rest);
    assert!(worlds.iter().all(|world| count <= world.unit_count), "slots of each");
}

/// `unit` with what decides nothing blanked: where its queues, its far waypoints and the rest of
/// its path lie in their tables, which no rule reads, what a path dropped or walked to its end
/// left of itself, and points no waypoint has.
fn decides(unit: &Unit) -> Unit {
    let queued = unit.queued.placeless();
    let beyond = unit.beyond();
    // A flier's points lie in the slots of the waypoints it has; any other's are unread.
    let flies = unit.exact && unit.waypoints_left() > 0;
    let (mut points, kept) = (unit.waypoint_points, usize::from(unit.waypoint_count));
    points[if flies { kept } else { 0 }..].fill((0.0, 0.0));
    let mut chain = unit.chain;
    chain.far = chain.far.placeless();
    let unit = Unit {
        exact: flies,
        waypoint_points: points,
        queue_at: 0,
        queued,
        chain,
        beyond_place: 0,
        waypoints_beyond: beyond,
        length_beyond: if beyond > 0 { unit.length_beyond } else { 0.0 },
        path_cut: unit.path_cut && unit.waypoint_count > 0,
        ..*unit
    };
    assert_eq!(unit.queued.len(), queued.len(), "as many goals");
    assert_eq!(unit.queue_at, 0, "blanked");
    unit
}

/// The units' hot records, derived from the units, in step with them.
fn see_hot<const WORLDS: usize>(worlds: [&World<'_>; WORLDS], see: &mut impl See<WORLDS>) {
    let count = slots_in_all(worlds);
    for slot in 0..count {
        let field = Field { part: Part::Indexes, name: "hot record", slot };
        see.field(field, worlds.map(|world| &world.hot[index(slot)]));
    }
    assert!(worlds.iter().all(|world| index(count) <= world.hot.len()), "a record a slot");
}

/// The path storage: the tiles the waiting searches hold. The rest is scratch, since a search
/// writes every tile it reads: the stamps that mark them are only compared with its own.
fn see_parked<const WORLDS: usize>(worlds: [&World<'_>; WORLDS], see: &mut impl See<WORLDS>) {
    let parked = worlds.map(|world| {
        let crate::path::Storage { stamp: _, cost: _, parent: _, state: _, heap: _, parked } =
            &world.path;
        &parked[..index(world.paths.parked_used())]
    });
    assert!(parked.iter().all(|held| held.len() <= worlds[0].path.parked.len()), "in storage");
    assert!(worlds.iter().all(|w| !w.paths.queue().is_empty() || w.paths.parked_used() == 0));
    see.field(Field { part: Part::Paths, name: "parked path tiles", slot: 0 }, parked);
}

/// The graph searches' nodes, while a search waits: with none waiting they are scratch the next
/// search writes before it reads.
fn see_route_nodes<const WORLDS: usize>(worlds: [&World<'_>; WORLDS], see: &mut impl See<WORLDS>) {
    let nodes = worlds.map(|world| {
        let waiting = !world.routes.searches().is_empty();
        waiting.then_some(&*world.route_nodes)
    });
    assert!(worlds.iter().all(|w| w.route_nodes.len() == worlds[0].route_nodes.len()), "a shape");
    assert_eq!(nodes[0].is_some(), !worlds[0].routes.searches().is_empty(), "while one waits");
    see.field(Field { part: Part::Paths, name: "graph search nodes", slot: 0 }, nodes);
}

/// The players' orders on selections, table by table.
fn see_moves<const WORLDS: usize>(worlds: [&World<'_>; WORLDS], see: &mut impl See<WORLDS>) {
    let crate::group_move::Moves {
        listed: _,
        formations: _,
        groups: _,
        requests: _,
        selected: _,
        viewed: _,
        farms: _,
        // Read once, by the messages' decoder at the start; a world played there has none.
        loaded_groups: _,
    } = worlds[0].moves;
    let at = |part, name| Field { part, name, slot: 0 };
    let listed = worlds.map(|world| world.moves.listed.decides(world.tick));
    see.field(at(Part::Commands, "move members listed"), listed);
    let farms = worlds.map(|world| world.moves.farms.decides(world.tick));
    see.field(at(Part::Commands, "smart farms"), farms);
    see.field(at(Part::Groups, "formation objects"), worlds.map(|w| &w.moves.formations));
    see.field(at(Part::Groups, "active groups"), worlds.map(|world| &world.moves.groups));
    see.field(at(Part::Groups, "selections"), worlds.map(|world| world.moves.selected.decides()));
    see.field(at(Part::Groups, "viewed units"), worlds.map(|world| &world.moves.viewed));
    let requests = worlds.map(|world| world.moves.requests.decides());
    see.field(at(Part::Paths, "group route requests"), requests);
    assert!(worlds.iter().all(|w| w.moves.groups.live() <= crate::active_groups::GROUPS_MAX));
}

#[cfg(test)]
mod tests;

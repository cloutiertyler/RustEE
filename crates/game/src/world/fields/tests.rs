//! Each field that decides later play, changed alone, is noticed by the digest and by the
//! comparison, in its own part; and a save keeps the change, unless a load works the field out
//! again.

extern crate std;
use super::{Class, FIELDS};
use crate::computer::{Computers, Difficulty, Roster};
use crate::digest::{Digest, Part};
use crate::save::compare::{differences, tests::attributes};
use crate::world::World;
use crate::world::tests::Fixture;
use std::vec::Vec;

/// What becomes of a changed field across a save and a load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    /// The save keeps it: the loaded world equals the changed one.
    Kept,
    /// The load works it out from the rest, or it is empty between two ticks, or the change is
    /// one no game makes and the reader may refuse: nothing is asked of the save.
    Free,
}
use After::{Free, Kept};

/// A change to one field: its name in [`World`], the part it shows in, what a save does with
/// it, and the change, which must leave the rest alone.
type Change = (&'static str, Part, After, fn(&mut World<'_>));

/// A change for every field of `World` that decides, and for each of the larger records
/// several: a field added to the table without one fails
/// `every_field_that_decides_has_a_change`.
#[rustfmt::skip]
const CHANGES: &[Change] = &[
    ("tick", Part::Clock, Kept, |w| w.tick += 1),
    ("step", Part::Clock, Kept, |w| w.step = crate::time::Step::new(w.step.rate, 0.5)),
    ("step", Part::Clock, Kept, |w| w.step = crate::time::Step::new(w.step.rate + 1, w.step.speed)),
    ("clock", Part::Clock, Kept, |w| {
        w.clock = crate::time::Clock::at(w.clock.milliseconds() + 8.0);
    }),
    ("area_beat", Part::Clock, Kept, |w| w.area_beat += 1.0),
    ("sun", Part::Clock, Kept, |w| w.sun += 0.125),
    ("day_cycle", Part::Clock, Kept, |w| w.day_cycle = !w.day_cycle),
    ("environment", Part::Clock, Kept, |w| w.environment.next += 1),
    ("random", Part::Random, Kept, |w| {
        w.random = crate::random::Random::with_state(w.random.state() + 1);
    }),
    ("pending", Part::Commands, Kept, |w| {
        let action = crate::command::Action::Resign;
        let command = crate::command::Command { tick: w.tick + 5, player: 1, sequence: 1, action };
        w.submit(command).unwrap();
    }),
    ("clicks", Part::Commands, Free, |w| w.clicks[1] = Some((3, 4))),
    ("commanded", Part::Commands, Free, |w| w.commanded = true),
    ("gone_bodies", Part::Commands, Kept, |w| {
        let words = [1 << 20, 1, 3.5f32.to_bits(), 4.5f32.to_bits()];
        let body = crate::gone_bodies::Body::from_words(words, 2).unwrap();
        assert!(w.gone_bodies.push(body));
    }),
    ("unit_swaps", Part::Commands, Free, |w| {
        let (old, new) = (w.units[0].id, w.units[1].id);
        w.queue_unit_swap(old, new);
    }),
    ("players", Part::Players, Kept, |w| w.players[1].stockpile[3] += 1),
    ("players", Part::Players, Kept, |w| w.players[2].researched[0] ^= 1),
    ("players", Part::Players, Kept, |w| w.players[2].enemies ^= 1),
    ("players", Part::Players, Kept, |w| w.players[1].epoch += 1),
    ("players", Part::Players, Kept, |w| w.players[1].epoch_progress[1] += 1),
    ("players", Part::Players, Kept, |w| {
        w.players[1].statistics.highest[2] += 1;
        w.players[1].statistics.last[2] = w.players[1].statistics.highest[2];
    }),
    ("players", Part::Players, Kept, |w| w.players[1].statistics.highest[2] += 1),
    ("players", Part::Players, Kept, |w| w.players[1].statistics.increases[1] += 1),
    ("players", Part::Players, Kept, |w| w.players[1].tributes[0][2] += 1),
    ("players", Part::Players, Kept, |w| w.players[1].shared_sight = false),
    ("players", Part::Players, Kept, |w| w.players[1].shift_mode = true),
    ("players", Part::Players, Kept, |w| w.players[1].instant_build = true),
    ("players", Part::Players, Kept, |w| w.players[1].out_milliseconds = 7),
    ("players", Part::Players, Kept, |w| w.players[1].interface_graphic = 3),
    ("players", Part::Players, Kept, |w| w.players[1].lost = true),
    ("serials", Part::Players, Kept, |w| w.serials[1] += 1),
    ("keep_alive", Part::Players, Kept, |w| w.keep_alive[1] += 1),
    ("population_apart", Part::Players, Kept, |w| w.population_apart[1] += 1),
    ("population_bonus", Part::Players, Kept, |w| w.population_bonus[1] += 1),
    ("population_tech_bonus", Part::Players, Kept, |w| w.population_tech_bonus[1] += 1),
    ("disabled", Part::Players, Kept, |w| w.disabled[1][0] ^= 2),
    ("editor_techs", Part::Players, Kept, |w| w.editor_techs[1] = !w.editor_techs[1]),
    ("obsolete", Part::Players, Kept, |w| w.obsolete[1][0] ^= 2),
    ("opened", Part::Players, Kept, |w| w.opened[1][0] ^= 2),
    ("shut", Part::Players, Kept, |w| w.shut[1][0] ^= 2),
    ("tech_nodes", Part::Players, Kept, |w| {
        let mut words = [0u64; crate::tech_nodes::TechNodes::WORDS];
        words.iter_mut().zip(w.tech_nodes[1].words()).for_each(|(word, held)| *word = held);
        words[0] ^= 1;
        w.tech_nodes[1] = crate::tech_nodes::TechNodes::from_words(&words);
    }),
    ("starting_epochs", Part::Players, Kept, |w| w.starting_epochs[1] += 1),
    ("highest_epochs", Part::Players, Kept, |w| w.highest_epochs[1] -= 1),
    ("wonder_gaps", Part::Players, Kept, |w| w.wonder_gaps[1] += 1),
    ("conversion_susceptibility", Part::Players, Kept, |w| w.conversion_susceptibility[1] = 0.5),
    ("elevation_bonus", Part::Players, Kept, |w| w.elevation_bonus[1] = 0.5),
    ("wonder_powers", Part::Players, Kept, |w| w.wonder_powers[1].spread = true),
    ("wonder_powers", Part::Players, Kept, |w| w.wonder_powers[1].listed[0] += 1),
    ("wars", Part::Players, Kept, |w| w.wars[1].attack_goals += 1),
    ("wars", Part::Players, Kept, |w| w.wars[1].damage_by[2] += 1),
    ("teams", Part::Players, Kept, |w| {
        let mut team = crate::teams::Team::EMPTY;
        team.add(1);
        w.teams.push(team);
    }),
    ("players_in_use", Part::Players, Kept, |w| w.players_in_use -= 1),
    ("left_before_load", Part::Players, Free, |w| w.left_before_load ^= 2),
    ("computer_kinds", Part::Players, Kept, |w| w.computer_kinds ^= 4),
    // A seat a person took is no computer's any more, and the reader holds a save to that.
    ("replaced", Part::Players, Kept, |w| {
        w.computer_kinds ^= 4;
        w.replaced ^= 4;
    }),
    ("civilization_points", Part::Players, Kept, |w| w.civilization_points[1] += 1),
    ("civilizations", Part::Players, Kept, |w| {
        w.keep_civilization(1, &crate::civilization_record::Record::premade(&[], b"", &[5]));
    }),
    ("events", Part::Players, Kept, |w| {
        w.events[1].push_back(crate::player_events::Event::BLANK);
    }),
    ("conquest", Part::Rules, Kept, |w| w.conquest = !w.conquest),
    ("wonders_needed", Part::Rules, Kept, |w| w.wonders_needed += 1),
    ("population_limit", Part::Rules, Kept, |w| w.population_limit += 1),
    ("game_epochs", Part::Rules, Kept, |w| w.game_epochs = Some((1, 2))),
    ("options", Part::Rules, Kept, |w| w.options.town_counter += 1),
    ("options", Part::Rules, Kept, |w| w.options.teams_locked ^= 1),
    ("scenario_game", Part::Rules, Kept, |w| w.scenario_game = !w.scenario_game),
    ("handicap_level", Part::Rules, Kept, |w| w.handicap_level = 2),
    ("gather_factor", Part::Rules, Kept, |w| w.gather_factor = 1.66),
    ("variant", Part::Rules, Kept, |w| w.variant.epoch_factor += 0.5),
    ("over", Part::Rules, Kept, |w| w.over = !w.over),
    // The edge gives it again to the world a save loads into.
    ("retaliation_range_squared", Part::Rules, Free, |w| w.retaliation_range_squared += 1.0),
    ("media_references", Part::Rules, Kept, |w| w.media_references[0] ^= 2),
    // Kept too, for a world given the models; this one has none.
    ("models", Part::Rules, Free, |w| {
        let mut table = crate::models::Table::new(&[], &[], &[]);
        table.chosen[0] = 0;
        w.models = Some(table);
    }),
    ("stats", Part::Rules, Kept, |w| w.stats[w.rules.classes.len() + 1].attack += 1.0),
    ("stats", Part::Rules, Kept, |w| w.stats[w.rules.classes.len() + 1].mana_maximum += 1),
    ("map", Part::Map, Free, |w| {
        let ground = w.map.lowest(1, 1);
        assert!(w.map.set_lowest(1, 1, ground + 1.0));
    }),
    ("map", Part::Map, Free, |w| assert!(w.map.restore_height(5, 2.0))),
    ("map", Part::Map, Kept, |w| w.map.counters_mut()[9] ^= 1),
    ("farm_grounds", Part::Map, Kept, |w| {
        let mut words = [0u32; crate::farm_ground::WORDS];
        words[0] = w.units[0].id;
        assert!(w.farm_grounds.restore(&words));
    }),
    ("air_queues", Part::Lists, Kept, |w| {
        let airplane = w.units[0].id;
        assert!(w.air_queues.push(crate::air_queues::Place { airport: 7, airplane, queue: 2 }));
    }),
    ("air_loaded", Part::Lists, Kept, |w| {
        let mut words = [0u32; crate::traffic_load::LOADED_WORDS];
        words[5] = 15;
        w.air_loaded = crate::traffic_load::AirLoaded::from_words(&words);
    }),
    ("sees_all", Part::Map, Kept, |w| w.sees_all ^= 2),
    ("sight_off", Part::Map, Kept, |w| w.sight_off ^= 2),
    ("continents", Part::Analysis, Free, |w| w.continents.water_tiles += 1),
    ("graph", Part::Analysis, Free, |w| w.graph.upkeep_at += 1),
    ("forests", Part::Analysis, Free, |w| w.forests.mark_one()),
    ("path_areas", Part::Analysis, Free, |w| w.path_areas.mark_one()),
    ("choke_points", Part::Analysis, Free, |w| w.choke_points.mark_one()),
    ("rectangles", Part::Analysis, Free, |w| w.rectangles.mark_one()),
    ("rectangle_base", Part::Analysis, Kept, |w| w.rectangle_base += 1),
    ("units", Part::Units, Kept, |w| w.units[0].hit_points += 1),
    ("units", Part::Units, Kept, |w| w.units[0].goal_stamp += 1),
    ("units", Part::Units, Kept, |w| w.units[0].crowding += 1),
    ("units", Part::Units, Kept, |w| {
        w.units[0].stalks =
            crate::farm_mesh::Sway { progress: 0.5, back: 63, forward: 1, ..Default::default() };
    }),
    ("units", Part::Units, Kept, |w| w.units[0].stalks.moved = true),
    ("units", Part::Units, Kept, |w| w.units[0].stalks.taken = true),
    ("units", Part::Units, Kept, |w| w.units[0].stalks.ended = true),
    // Only a Farm whose effect has ended can be one that never had it.
    ("units", Part::Units, Kept, |w| {
        let stalks = &mut w.units[0].stalks;
        (stalks.ended, stalks.bare) = (true, true);
    }),
    ("units", Part::Units, Free, |w| w.units[0].healing = Some(1)),
    ("unit_count", Part::Units, Free, |w| w.unit_count -= 1),
    ("activations", Part::Lists, Kept, |w| w.activations += 1),
    ("joined", Part::Lists, Free, |w| w.joined -= 1),
    ("active_back", Part::Lists, Free, |w| w.active_back = crate::active::NONE),
    ("active_count", Part::Lists, Free, |w| w.active_count += 1),
    ("leaving_count", Part::Lists, Free, |w| w.leaving_count += 1),
    ("added", Part::Lists, Free, |w| w.added.ticking = true),
    ("owner_lists", Part::Lists, Free, |w| {
        (w.owner_lists.points[0].used, w.owner_lists.points_end) = (true, 1);
    }),
    ("unit_list", Part::Lists, Free, |w| w.unit_list.reset()),
    ("patrols", Part::Groups, Free, |w| w.patrols.retired_term += 1),
    ("patrols", Part::Groups, Kept, |w| {
        let group = crate::patrol::Group { owner: 1, closed: true, live: true, ..w.patrols[0] };
        let point = |tile| crate::patrol::Point { tile, ..crate::patrol::Point::FREE };
        w.patrols.put(0, group, &[point((3, 3)), point((5, 5))]);
    }),
    ("herds", Part::Groups, Kept, |w| w.herds.last_id += 1),
    ("town_lists", Part::Groups, Kept, |w| w.stop_towns()),
    ("repair_sites", Part::Groups, Kept, |w| {
        let at = usize::from(w.repair_sites.count);
        (w.repair_sites.owners[at], w.repair_sites.ids[at]) = (1, 77);
        w.repair_sites.count += 1;
    }),
    ("build_spill", Part::Groups, Kept, |w| {
        let at = usize::from(w.build_spill.count);
        (w.build_spill.units[at], w.build_spill.sites[at]) = (w.units[0].id, 77);
        w.build_spill.count += 1;
    }),
    ("explore_tried", Part::Groups, Kept, |w| {
        let (next, _) = w.explore_tried.counters();
        w.explore_tried.set_next(next + 1);
    }),
    ("given_up", Part::Groups, Kept, |w| {
        // The unit's own marks full, as they are while any wait in the pool.
        let target = w.units[1].id;
        for id in 0..9 {
            w.mark_for_test(0, target + 100 + id);
        }
    }),
    ("queue_tails", Part::Groups, Kept, |w| {
        let goal = crate::behavior::Goal {
            target: crate::behavior::Target::Unit { id: w.units[1].id, tile: (3, 3) },
            player: true,
            attempts: 0,
        };
        w.queue_tails.push(crate::queue_tails::Tail { unit: w.units[0].id, queue: 1, goal });
    }),
    ("moves", Part::Groups, Kept, |w| w.moves.formations.last_saved[1] = 0),
    ("moves", Part::Groups, Free, |w| w.moves.groups.slots[3].next_rank += 1),
    ("moves", Part::Groups, Kept, |w| w.moves.selected.dirty[1] = true),
    ("moves", Part::Groups, Kept, |w| w.moves.viewed.0[1] = w.units[0].id),
    ("moves", Part::Paths, Free, |w| w.moves.requests.next_id += 1),
    ("searches", Part::Paths, Kept, |w| w.searches += 1),
    ("paths", Part::Paths, Kept, |w| w.paths.scan_at += 1),
    ("paths", Part::Paths, Kept, |w| w.paths.sweep_at += 1),
    ("paths", Part::Paths, Free, |w| w.paths.fixed_cap = Some(15)),
    ("routes", Part::Paths, Free, |w| w.routes.routing = true),
    ("unit_paths", Part::Paths, Kept, |w| w.unit_paths.nudge(w.units[0].beyond_place)),
    ("swept", Part::Paths, Kept, |w| w.swept.push(1, 77)),
    ("land_found", Part::Paths, Free, |w| w.land_found.id += 1),
    ("shots", Part::Shots, Free, |w| w.shot_count += 1),
    ("shot_count", Part::Shots, Free, |w| w.shot_count += 1),
    ("remains", Part::Shots, Free, |w| {
        w.remains[w.remains_count].action = crate::death::DYING;
        w.remains_count += 1;
    }),
    ("remains_count", Part::Shots, Free, |w| {
        w.remains[w.remains_count].action = crate::death::DYING;
        w.remains_count += 1;
    }),
    ("calamities", Part::Shots, Free, |w| w.calamity_count += 1),
    ("calamity_count", Part::Shots, Free, |w| w.calamity_count += 1),
    ("calamity_serial", Part::Shots, Kept, |w| w.calamity_serial += 1),
    ("computer_state", Part::Computers, Kept, |w| w.computer_state.next_ms += 1),
    ("personnel", Part::Computers, Kept, |w| w.personnel[1].pend(7)),
    ("computer_state", Part::Computers, Kept, |w| w.computer_state.hits[1].taken ^= true),
    ("computer_state", Part::Computers, Free, |w| w.computer_state.rebuild[1] ^= true),
    ("intelligence", Part::Computers, Kept, |w| w.intelligence[1][2].next_ms += 1),
    ("standing", Part::Computers, Free, |w| {
        w.standing.load((1, 2), 0, crate::computer::standing::Stood { centre: (3, 3), strength: 9 });
    }),
    ("groups", Part::Computers, Kept, |w| {
        let free = w.groups.of(1).iter().position(|group| group.mission.is_none()).unwrap();
        w.groups.group_mut(1, free).mission = Some(crate::computer::groups::Mission::Attack);
    }),
    ("aid", Part::Computers, Kept, |w| w.aid[1][0].next_ms += 1),
    ("research", Part::Computers, Free, |w| w.research[1].epoch ^= 1),
    ("centers", Part::Computers, Kept, |w| w.centers[1].expansion_ms += 1),
    ("walls", Part::Computers, Kept, |w| w.walls[1].next_ms += 1),
    ("gatherers", Part::Computers, Kept, |w| w.gatherers[1].boat_ms += 1),
    ("gatherers", Part::Computers, Kept, |w| w.gatherers[1].fishing ^= true),
    ("records", Part::Computers, Free, |w| w.records.reset()),
    ("tasks", Part::Computers, Free, |w| w.tasks.mark_one()),
    ("combat", Part::Computers, Kept, |w| w.combat.wonders.flags[1].pending ^= true),
    ("ai_toggles", Part::Computers, Kept, |w| w.ai_toggles[1] ^= 2),
    ("population_target", Part::Computers, Kept, |w| w.population_target[1] = Some(5)),
    ("ai_variables", Part::Triggers, Kept, |w| {
        let values = crate::computer::variables::Values { first: 3, second: 4, float: 0.0 };
        assert!(w.ai_variables.set(1, 7, values, (1, 0)));
    }),
    ("scenario_orders", Part::Triggers, Kept, |w| {
        let mut order = crate::computer::scenario_ai::Order::EMPTY;
        (order.player, order.enemy, order.unit_count) = (1, 2, 1);
        order.units[0] = w.units[0].id;
        w.scenario_orders.post(order);
    }),
    ("variables", Part::Triggers, Kept, |w| w.variables[1][0] += 1),
    ("chat", Part::Triggers, Kept, |w| w.chat = crate::chat::Line::new(b"a line").unwrap()),
    ("cinematic", Part::Triggers, Kept, |w| w.cinematic = !w.cinematic),
    ("cinematic_end_due", Part::Triggers, Kept, |w| w.cinematic_end_due = !w.cinematic_end_due),
    ("hot", Part::Indexes, Free, |w| w.hot[0].radius += 1.0),
    ("cell_heads", Part::Indexes, Free, |w| w.cell_heads.fill(crate::lookup::NONE)),
    ("lookups", Part::Indexes, Free, |w| w.lookups.id_heads.fill(crate::lookup::NONE)),
    ("anchors", Part::Indexes, Free, |w| w.anchors.reset()),
    ("region_cells", Part::Indexes, Free, |w| w.region_cells.reset()),
    ("contacts", Part::Indexes, Kept, |w| w.contacts.listings += 1),
    ("contacts", Part::Indexes, Kept, |w| w.contacts.regions += 1),
    ("places", Part::Indexes, Free, |w| w.places.count += 1),
    ("queues", Part::Indexes, Free, |w| w.queues.miscount()),
    ("goal_queues", Part::Indexes, Free, |w| w.goal_queues.miscount()),
];

/// Fields seen only while a search waits on them, which
/// `a_waiting_searchs_tiles_and_nodes_are_seen` changes.
const WHILE_SEARCHING: [&str; 2] = ["path", "route_nodes"];

const ROSTER: Roster = Roster {
    citizen: 2,
    town_center: 4,
    house: None,
    barracks: None,
    soldiers: [Some(1), None, None, None],
};

/// Two computer players at war, some seconds into their game, with citizens at work, soldiers
/// fighting, an item in production and goals waiting; `body` is given the world.
fn played<T>(body: impl FnOnce(&mut World<'_>) -> T) -> T {
    let attributes = attributes();
    let mut fixture = Fixture::sized(16);
    fixture.players = 3;
    let mut world = fixture.world(23);
    world.set_war(1, 2, true);
    world.set_war(2, 1, true);
    for (player, x, toward) in [(1u8, 9.5f32, 2.0f32), (2, 22.5, -2.0)] {
        world.spawn(player, 4, x, 16.5, None).unwrap();
        world.spawn(player, 2, x - toward, 16.5, None).unwrap();
        for y in [13.5f32, 14.5, 18.5, 19.5] {
            world.spawn(player, 1, x + toward, y, None).unwrap();
        }
        world.set_stockpile(player, [0, 0, 1000, 1000, 1000, 1000, 1000]);
    }
    for y in [14.5f32, 15.5, 17.5] {
        world.spawn(0, 3, 16.5, y, None).unwrap();
    }
    let mut computers = Computers::new(&world, 0b110, &attributes, ROSTER, Difficulty::Medium);
    let settled = |world: &World<'_>| world.tick() > 600 && world.paths().queue().is_empty();
    for _ in 0..3000 {
        if settled(&world) {
            break;
        }
        world.step_with(&mut |w| computers.step(w));
    }
    assert!(settled(&world), "no search waits");
    // An item in production and a goal waiting, whatever the players were doing.
    let hall = world.units().iter().position(|u| u.alive && u.class == 4).unwrap();
    if world.queue(&world.units[hall]).is_empty() {
        world.queue_restore(u32::try_from(hall).unwrap(), &[crate::units::Item::Unit(2)]);
    }
    let target = crate::behavior::Target::Unit { id: world.units[1].id, tile: (3, 3) };
    let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
    world.units[0].goal = goal;
    world.goals_restore(0, &[goal], &[None]);
    // A path longer than its unit's own waypoints.
    world.lay_path(0, &[(3, 3); 20], &[0.0; 20]);
    // A computer player's population target stands only under a limit.
    world.population_limit = 100;
    crate::save::rebuild_derived(&mut world);
    body(&mut world)
}

/// The fields two worlds differ in.
fn apart(a: &World<'_>, b: &World<'_>) -> Vec<&'static str> {
    let mut fields = Vec::new();
    differences(a, b, &mut |field, _| fields.push(field));
    fields
}

/// The table and the changes name the same fields, so that a field newly classed as deciding
/// needs a change here too; and no field is classed twice.
#[test]
fn every_field_that_decides_has_a_change() {
    let mut named: Vec<&str> = CHANGES.iter().map(|change| change.0).collect();
    named.extend(WHILE_SEARCHING);
    for (field, class) in FIELDS {
        assert_eq!(named.contains(field), *class == Class::Decides, "{field} is {class:?}");
    }
    assert!(named.iter().all(|name| FIELDS.iter().any(|(field, _)| field == name)), "all known");
    let mut fields: Vec<&str> = FIELDS.iter().map(|(field, _)| *field).collect();
    fields.sort_unstable();
    assert!(fields.windows(2).all(|pair| pair[0] != pair[1]), "once each");
}

/// Two worlds played alike have one digest and no field apart; each change alone is noticed by
/// the digest, in its part and in no other, and by the comparison, while the checksum's value
/// is no part of it.
#[test]
fn each_field_changed_alone_is_noticed() {
    played(|same| {
        let digest = Digest::of(same);
        played(|twin| {
            assert_eq!(Digest::of(twin), digest, "played alike");
            assert_eq!(apart(twin, same), [""; 0], "played alike");
        });
        let mut unnoticed = Vec::new();
        for (name, part, _, change) in CHANGES {
            played(|changed| {
                change(changed);
                let parts: Vec<Part> = Digest::of(changed).differing(&digest).collect();
                let fields = apart(changed, same);
                // One unit fewer leaves its hot record, which is an index, behind too.
                let only = parts == [*part]
                    || *name == "unit_count" && parts == [Part::Units, Part::Indexes]
                    // The pool holds marks only past the unit's own, which fill first.
                    || *name == "given_up" && parts == [Part::Units, Part::Groups];
                if !only || fields.is_empty() {
                    unnoticed.push((*name, parts, fields));
                }
            });
        }
        assert!(unnoticed.is_empty(), "{unnoticed:#?}");
    });
}

/// Each change a save keeps: the changed world saved and loaded into a fresh one equals it.
#[test]
fn a_save_keeps_each_field_that_decides() {
    let mut lost = Vec::new();
    for (at, (name, _, after, change)) in CHANGES.iter().enumerate() {
        if *after != Kept {
            continue;
        }
        played(|changed| {
            change(changed);
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(changed, &mut bytes).unwrap() as usize;
            let mut fixture = Fixture::sized(16);
            fixture.players = 3;
            let mut loaded = fixture.world(1);
            let read = crate::save::load(&mut loaded, &bytes[..length]);
            let fields = apart(changed, &loaded);
            if read.is_err() || !fields.is_empty() {
                lost.push((at, *name, read, fields));
            }
        });
    }
    assert!(lost.is_empty(), "{lost:#?}");
}

/// What the checksum leaves out, and the digest is for: the step, the clock, the area effects'
/// beat and the waiting commands.
#[test]
fn the_digest_sees_what_the_checksum_does_not() {
    let (checksum, digest) = played(|world| (world.checksum(), Digest::of(world)));
    for field in ["step", "clock", "area_beat", "pending"] {
        let (_, part, _, change) = CHANGES.iter().find(|change| change.0 == field).unwrap();
        played(|world| {
            change(world);
            assert_eq!(world.checksum(), checksum, "{field} is not in the checksum");
            assert!(Digest::of(world).differing(&digest).eq([*part]), "{field} is in the digest");
        });
    }
}

/// The path storage's parked tiles and the graph searches' nodes decide later play only while a
/// search waits on them: changed then, they are noticed; with none waiting the nodes are scratch.
#[test]
fn a_waiting_searchs_tiles_and_nodes_are_seen() {
    let mut fixture = Fixture::sized(32);
    fixture.classes[1].passes[1] = false;
    let mut world = fixture.world(5);
    for y in (2..62).filter(|y| *y != 58) {
        assert!(world.map.set_class(32, y, 1), "a wall with one gap");
    }
    let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
    let index = world.index_of(fighter).unwrap();
    world.request_path(index, (44, 30));
    assert!(world.paths.parked_used() > 0, "a search across the wall waits");
    let mut digest = Digest::of(&world);
    let mut noticed = |world: &World<'_>, changed: bool| {
        let (before, after) = (digest, Digest::of(world));
        digest = after;
        let parts: Vec<Part> = after.differing(&before).collect();
        assert_eq!(parts, if changed { std::vec![Part::Paths] } else { Vec::new() });
    };
    world.path.parked[0].g ^= 1;
    noticed(&world, true);
    world.route_nodes[0] = crate::routes::Node::numbered(1);
    noticed(&world, false);
    world.routes.wait();
    noticed(&world, true);
    world.route_nodes[0] = crate::routes::Node::numbered(2);
    noticed(&world, true);
    assert!(world.paths.queue().len() == 1, "the search still waits");
}

/// A save loaded over a game that played on, as Restart and a reload do, gives the world it
/// gives a fresh one: nothing of the game left behind stays, not even in what a save does not
/// keep.
#[test]
fn a_load_leaves_nothing_of_the_game_it_replaces() {
    let mut bytes = std::vec![0u8; 1 << 22];
    let length = played(|world| crate::save::save(world, &mut bytes).unwrap()) as usize;
    let mut fixture = Fixture::sized(16);
    fixture.players = 3;
    let mut fresh = fixture.world(1);
    crate::save::load(&mut fresh, &bytes[..length]).unwrap();
    let digest = Digest::of(&fresh);
    let mut left = Vec::new();
    for (at, (name, _, _, change)) in CHANGES.iter().enumerate() {
        played(|world| {
            change(world);
            // The waiting commands are the caller's to drop, two more are the edge's to give, and
            // the areas follow from the ground, and the rectangles from the scenario's file, which
            // play never changes.
            let theirs = ["pending", "retaliation_range_squared", "models"];
            if theirs.contains(name) || ["continents", "rectangles"].contains(name) {
                return;
            }
            crate::save::load(world, &bytes[..length]).unwrap();
            let fields = apart(world, &fresh);
            if !fields.is_empty() || Digest::of(world) != digest {
                left.push((at, *name, fields));
            }
        });
    }
    assert!(left.is_empty(), "{left:#?}");
}

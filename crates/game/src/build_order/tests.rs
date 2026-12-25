extern crate std;
use super::*;
use crate::command::{Action, Command};
use std::vec::Vec;

/// The fixture's town center (class 4), and a house (class 5) laid by citizens through tech
/// 9300 for five wood.
const CENTER: u16 = 4;
const CENTER_TECH: i32 = 9200;
const HOUSE: u16 = 5;
const HOUSE_TECH: i32 = 9300;
const WOOD: usize = 3;

fn with_house(fixture: &mut crate::world::tests::Fixture) {
    let house = crate::classes::Class {
        present: true,
        hit_points: 100,
        tile_size: 2,
        tech_id: HOUSE_TECH,
        unit_class: 2,
        path_obstacle: true,
        passes: [true; crate::map::TILE_CLASS_COUNT],
        ..crate::classes::Class::default()
    };
    fixture.classes.push(house);
    assert_eq!(fixture.classes.len(), usize::from(HOUSE) + 1, "the house at 5");
    let mut costs = [0; crate::world::STOCKPILE_SLOTS];
    costs[WOOD] = 5;
    fixture.techs.push(crate::techs::Tech {
        id: HOUSE_TECH,
        costs,
        build_milliseconds: 1000,
        object: i32::from(HOUSE),
        producers: [2, 0, 0, 0],
        producer_count: 1,
        ..crate::techs::Tech::default()
    });
    assert!(fixture.techs.windows(2).all(|w| w[0].id < w[1].id), "sorted by id");
}

/// Submits `actions` from player 1 at the current tick and steps once.
fn run(world: &mut World<'_>, actions: &[Action]) {
    let tick = world.tick();
    for (sequence, action) in (0u32..).zip(actions) {
        world.submit(Command { tick, player: 1, sequence, action: *action }).unwrap();
    }
    world.step();
}

/// Two citizens of player 1, near the diamond map's middle, with wood for four houses, both selected.
fn two_citizens(world: &mut World<'_>) -> [u32; 2] {
    let mut stockpile = [0; crate::world::STOCKPILE_SLOTS];
    stockpile[WOOD] = 20;
    world.set_stockpile(1, stockpile);
    let citizens = [(6.5, 6.5), (7.5, 6.5)].map(|(x, y)| world.spawn(1, 2, x, y, None).unwrap());
    run(world, &citizens.map(|unit| Action::Select { unit }));
    citizens
}

fn placed(x: f32, y: f32, tech: i32, shift: bool) -> Action {
    Action::PlaceBuilding { x: x.to_bits(), y: y.to_bits(), tech, shift }
}

fn sites(world: &World<'_>, class: u16) -> Vec<u32> {
    world.units().iter().filter(|u| u.alive && u.class == class).map(|u| u.id).collect()
}

/// The sites a citizen will build, in order: its build goal's, which Idle took from the front
/// of its queue, then the queue.
fn queue(world: &World<'_>, citizen: u32) -> Vec<u32> {
    let unit = world.unit(citizen).unwrap();
    let mut sites = Vec::new();
    if let crate::behavior::Target::Build { site, .. } = unit.goal.target {
        sites.push(site);
    }
    sites.extend_from_slice(&unit.builds[..usize::from(unit.build_count)]);
    sites
}

/// A placement lays one paid foundation at the point's truncated tile for the whole
/// selection, each citizen queueing its site first, and draws the acknowledgement last.
#[test]
fn a_placement_lays_one_site_for_the_selection() {
    crate::behavior::with_citizen_script(with_house, |world| {
        let citizens = two_citizens(world);
        world.trace_draws(true);
        let none = crate::draws::Draw { tick: 0, file: "", line: 0, count: 0, state: 0 };
        let mut draws = [none; 16];
        world.take_draws(&mut draws);
        run(world, &[placed(5.9, 5.2, HOUSE_TECH, false)]);
        let laid = sites(world, HOUSE);
        assert_eq!(laid.len(), 1, "one site for both");
        let site = *world.unit(laid[0]).unwrap();
        assert!(site.foundation && site.owner == 1, "the player's foundation");
        assert_eq!(world.player(1).unwrap().stockpile[WOOD], 15, "paid once");
        assert_eq!(world.footprint(&site).0, (5, 5), "the corner at the truncated point");
        for citizen in citizens {
            assert_eq!(queue(world, citizen).first(), Some(&site.id), "queued first");
        }
        let (count, _) = world.take_draws(&mut draws);
        let count = usize::try_from(count).unwrap().min(draws.len());
        let ours = draws[..count].iter().filter(|d| d.file.ends_with("build_order.rs"));
        assert_eq!(ours.count(), 1, "the acknowledgement's one draw");
    });
}

/// With Shift the second site goes behind the first in every citizen's queue.
#[test]
fn a_shifted_placement_goes_to_the_back() {
    crate::behavior::with_citizen_script(with_house, |world| {
        let citizens = two_citizens(world);
        run(world, &[placed(4.0, 6.0, HOUSE_TECH, false)]);
        run(world, &[placed(7.0, 4.0, HOUSE_TECH, true)]);
        let laid = sites(world, HOUSE);
        assert_eq!(laid.len(), 2, "both laid");
        for citizen in citizens {
            assert_eq!(queue(world, citizen)[..2], laid[..], "the shifted one second");
        }
    });
}

/// The clicks that put a site twice in a citizen's queue (`PutSiteFirstInBuildQueue` 005e8a3b
/// pushes the current goal's without looking): a house laid from the panel, right-clicked with
/// Shift while it is being built, then right-clicked without, alone and with another house laid
/// with Shift between. Each right click goes as the app sends it, `EEMRepairUnit` (0x57)
/// on the list. Each time the queue holds what the original's does, and play goes on until it
/// is empty and every house built.
#[test]
fn a_site_clicked_again_is_built_and_the_queue_empties() {
    use crate::group_move::{FIRST, LAST};
    // The reach to a site grows with its radius (`FUN_00631537`); the game's buildings have one.
    let prepare = |fixture: &mut crate::world::tests::Fixture| {
        with_house(fixture);
        fixture.classes[usize::from(HOUSE)].inner_collision_sphere = 1.4;
    };
    for between in [false, true] {
        crate::behavior::with_citizen_script(prepare, |world| {
            let citizens = two_citizens(world);
            let click = |target: u32, shift: bool| {
                citizens.map(|unit| {
                    let marks = if unit == citizens[0] { FIRST } else { LAST };
                    let order = crate::selection_orders::REPAIR;
                    Action::Member { order, unit, a: target, b: u32::from(shift), marks }
                })
            };
            run(world, &[placed(4.0, 6.0, HOUSE_TECH, false)]);
            let site = sites(world, HOUSE)[0];
            if between {
                run(world, &[placed(7.0, 4.0, HOUSE_TECH, true)]);
            }
            // A click before a citizen takes the site from its queue as its goal finds it still
            // queued and adds nothing, so play until both have.
            let taken = |world: &World<'_>| {
                citizens.iter().all(|c| {
                    let target = world.unit(*c).unwrap().goal.target;
                    matches!(target, crate::behavior::Target::Build { .. })
                })
            };
            for _ in 0..20 {
                if !taken(world) {
                    world.step();
                }
            }
            assert!(taken(world), "both are building it");
            run(world, &click(site, true));
            let laid = sites(world, HOUSE);
            let mut waiting = laid.clone();
            waiting.push(site);
            for citizen in citizens {
                assert_eq!(queue(world, citizen), waiting, "building it, and it waits last");
            }
            run(world, &click(site, false));
            for citizen in citizens {
                assert_eq!(queue(world, citizen), waiting, "first again, the later copy kept");
            }
            let busy = |world: &World<'_>| citizens.iter().any(|c| !queue(world, *c).is_empty());
            for _ in 0..4000 {
                if !busy(world) {
                    break;
                }
                world.step();
            }
            assert!(!busy(world), "nothing waits: between {between}");
            let built = |site: &u32| !world.unit(*site).unwrap().foundation;
            assert!(laid.iter().all(built), "every house stands");
        });
    }
}

/// With nothing selected, or a price the player cannot pay, nothing is laid; a town center is
/// refused while the player has one.
#[test]
fn a_placement_needs_a_selection_the_price_and_no_town() {
    crate::behavior::with_citizen_script(with_house, |world| {
        run(world, &[placed(5.0, 5.0, HOUSE_TECH, false)]);
        assert!(sites(world, HOUSE).is_empty(), "nobody selected");
        let citizens = two_citizens(world);
        world.spawn(1, CENTER, 6.5, 9.5, None).unwrap();
        run(world, &[placed(3.0, 4.0, CENTER_TECH, false)]);
        assert_eq!(sites(world, CENTER).len(), 1, "refused while a town center stands");
        world.set_stockpile(1, [0; crate::world::STOCKPILE_SLOTS]);
        run(world, &[placed(5.0, 4.0, HOUSE_TECH, false)]);
        assert!(sites(world, HOUSE).is_empty(), "not affordable");
        assert!(citizens.iter().all(|c| queue(world, *c).is_empty()), "nothing queued");
    });
}

/// `_ftol`'s truncation for the tiles a point names, and none for what no tile is.
#[test]
fn points_truncate_to_their_tiles() {
    assert_eq!(truncated(3.99f32.to_bits()), Some(3));
    assert_eq!(truncated(0.0f32.to_bits()), Some(0));
    assert_eq!(truncated((-0.5f32).to_bits()), None);
    assert_eq!(truncated(f32::NAN.to_bits()), None);
    assert_eq!(truncated(f32::INFINITY.to_bits()), None);
}

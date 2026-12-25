extern crate std;
use super::*;
use crate::command::{Action, Command};
use crate::world::tests::Fixture;

/// The fixture's Citizen tech (kind 1, a unit) and its research at the town center (kind 0).
const CITIZEN_TECH: i32 = 9000;
const RESEARCH_TECH: i32 = 9100;

/// A world whose player 1 has three town centers (class 4) on the diamond map, the first two
/// selected, and room to pay for everything. The fixture's Citizen tech is made a unit's (kind 1).
fn three_centers(fixture: &mut Fixture) -> (World<'_>, [u32; 3]) {
    fixture.techs[0].kind = 1;
    // A building (unit class 2), so complex, as the game's town centers are.
    fixture.classes[4].unit_class = 2;
    assert_eq!(fixture.techs[0].id, CITIZEN_TECH, "the Citizen's tech first");
    let mut world = fixture.world(5);
    world.set_stockpile(1, [0, 0, 10_000, 10_000, 10_000, 10_000, 10_000]);
    let centers =
        [(4.5, 6.5), (7.5, 6.5), (6.5, 3.5)].map(|(x, y)| world.spawn(1, 4, x, y, None).unwrap());
    run(&mut world, &[Action::Select { unit: centers[0] }, Action::Select { unit: centers[1] }]);
    (world, centers)
}

/// Submits `actions` from player 1 at the current tick and steps once.
fn run(world: &mut World<'_>, actions: &[Action]) {
    let tick = world.tick();
    for (sequence, action) in (0u32..).zip(actions) {
        world.submit(Command { tick, player: 1, sequence, action: *action }).unwrap();
    }
    world.step();
}

fn queued(world: &World<'_>, id: u32) -> u16 {
    world.unit(id).unwrap().queue_length
}

/// A unit's tech starts at every selected building like the named one, five times each with
/// Shift, and not at the building left out of the selection, even when it is the one named.
#[test]
fn a_unit_trains_at_every_selected_building() {
    let mut fixture = Fixture::new();
    let (mut world, centers) = three_centers(&mut fixture);
    run(&mut world, &[Action::Produce { named: centers[2], tech: CITIZEN_TECH, five: true }]);
    assert_eq!(queued(&world, centers[0]), 5, "five at the first");
    assert_eq!(queued(&world, centers[1]), 5, "five at the second");
    assert_eq!(queued(&world, centers[2]), 0, "named, but not selected");
    run(&mut world, &[Action::Produce { named: centers[0], tech: CITIZEN_TECH, five: false }]);
    assert_eq!(queued(&world, centers[0]), 6, "one more without Shift");
    assert_eq!(queued(&world, centers[1]), 6);
}

/// A research starts once, at the first selected building with nothing in production, Shift
/// or not; with every one busy, at the first.
#[test]
fn a_research_starts_at_the_first_idle_building() {
    let mut fixture = Fixture::new();
    let (mut world, centers) = three_centers(&mut fixture);
    run(&mut world, &[Action::Train { building: centers[0], class: 2 }]);
    assert_eq!(queued(&world, centers[0]), 1, "the first busy");
    run(&mut world, &[Action::Produce { named: centers[0], tech: RESEARCH_TECH, five: true }]);
    assert_eq!(queued(&world, centers[0]), 1, "not at the busy one");
    assert_eq!(queued(&world, centers[1]), 1, "once at the idle one");
}

/// `EEMRemoveTechnology::Execute` (004bbbb1): every selected building of the named unit's
/// object drops one, or five with Shift, and the one left out keeps its items; each is paid
/// back.
#[test]
fn a_cancel_drops_at_every_selected_building() {
    let mut fixture = Fixture::new();
    let (mut world, centers) = three_centers(&mut fixture);
    let paid = world.player(1).unwrap().stockpile;
    let produce = Action::Produce { named: centers[0], tech: CITIZEN_TECH, five: true };
    run(&mut world, &[produce, produce]);
    run(&mut world, &[Action::Train { building: centers[2], class: 2 }]);
    let left = world.player(1).unwrap().stockpile;
    assert_ne!(left, paid, "paid for");
    run(&mut world, &[Action::Unproduce { named: centers[2], tech: CITIZEN_TECH, five: false }]);
    assert_eq!(centers.map(|c| queued(&world, c)), [9, 9, 1], "one each, not the one named");
    run(&mut world, &[Action::Unproduce { named: centers[0], tech: CITIZEN_TECH, five: true }]);
    assert_eq!(centers.map(|c| queued(&world, c)), [4, 4, 1], "five each");
    run(&mut world, &[Action::Unproduce { named: centers[0], tech: CITIZEN_TECH, five: true }]);
    assert_eq!(centers.map(|c| queued(&world, c)), [0, 0, 1], "those waiting, then the begun");
    run(&mut world, &[Action::Dequeue { building: centers[2], tech: CITIZEN_TECH }]);
    assert_eq!(world.player(1).unwrap().stockpile, paid, "all paid back");
}

/// `RemoveQueuedProduction` (005ef738) searches the items waiting from the front, and a front
/// item not begun is one of them: of Citizen, research, Citizen the first Citizen goes when
/// nothing has begun, the last when the first is in production.
#[test]
fn an_item_not_begun_is_the_first_dropped() {
    use crate::units::Item;
    for begun in [false, true] {
        let mut fixture = Fixture::new();
        let (mut world, centers) = three_centers(&mut fixture);
        let index = world.index_of(centers[0]).unwrap();
        for (at, item) in [Item::Unit(2), Item::Research(1), Item::Unit(2)].iter().enumerate() {
            world.queue_insert(index, at, *item);
        }
        world.unit_mut(index).production_milliseconds = i32::from(begun) * 500;
        world.order_dequeue(1, centers[0], CITIZEN_TECH);
        let left = world.queue(world.unit(centers[0]).unwrap()).to_vec();
        let kept = [Item::Unit(2), Item::Research(1)];
        let wanted = if begun { kept } else { [kept[1], kept[0]] };
        assert_eq!(left, wanted, "begun {begun}");
    }
}

/// A named unit missing starts nothing, and nor does an unknown tech.
#[test]
fn a_missing_named_unit_starts_nothing() {
    let mut fixture = Fixture::new();
    let (mut world, centers) = three_centers(&mut fixture);
    run(&mut world, &[Action::Produce { named: 999_999, tech: CITIZEN_TECH, five: false }]);
    run(&mut world, &[Action::Produce { named: centers[0], tech: 4242, five: false }]);
    assert!(centers[..2].iter().all(|c| queued(&world, *c) == 0), "nothing queued");
}

/// The Town Center and the Capitol pick each other; no other two objects do.
#[test]
fn the_town_center_and_the_capitol_stand_in_for_each_other() {
    assert!(same_building(TOWN_CENTER, CAPITOL));
    assert!(same_building(CAPITOL, TOWN_CENTER));
    assert!(same_building(7, 7));
    assert!(!same_building(TOWN_CENTER, 7));
    assert!(!same_building(7, CAPITOL));
}

/// `StartTrainingOrResearch_005e8908` asks only the price, the node's `+0x1d` and the limited
/// units: a unit's tech whose epoch the player has not reached, at a town center the tech does
/// not list as a producer, is paid for and queued, as an order sent before the tech closed
/// would be; production then drops it as it would start (`StartNextProduction` 005ef9ff).
#[test]
fn an_order_is_queued_without_asking_the_tech_tree() {
    let mut fixture = Fixture::new();
    fixture.techs[0].epoch = 9;
    fixture.techs[0].producer_count = 0;
    let (mut world, centers) = three_centers(&mut fixture);
    let tech = crate::techs::find(world.rules.techs, CITIZEN_TECH).copied().unwrap();
    assert!(!world.available(1, &tech), "not yet available");
    assert!(!tech.produced_by(4), "no producer listed");
    let full = world.player(1).unwrap().stockpile;
    world.order_produce(1, centers[0], CITIZEN_TECH, false);
    assert_eq!(centers.map(|c| queued(&world, c)), [1, 1, 0], "queued at the selected two");
    assert_ne!(world.player(1).unwrap().stockpile, full, "paid for");
    world.step();
    assert_eq!(centers.map(|c| queued(&world, c)), [0, 0, 0], "dropped as it would start");
}

/// A message naming tech 0, the first epoch in the game's own table, is answered as any other
/// (004bbe02 tests no id; `cargo edges` seeds 31, 117 and 134).
#[test]
fn tech_0_is_a_tech() {
    let mut fixture = Fixture::new();
    let first = &mut fixture.techs[0];
    (first.id, first.kind, first.object) = (0, 0, -1);
    fixture.classes[4].unit_class = 2;
    let mut world = fixture.world(5);
    world.set_stockpile(1, [0, 0, 10_000, 10_000, 10_000, 10_000, 10_000]);
    let center = world.spawn(1, 4, 4.5, 6.5, None).unwrap();
    run(&mut world, &[Action::Select { unit: center }]);
    let had = world.researched(1, 0);
    world.order_produce(1, center, 0, false);
    assert_eq!(queued(&world, center), u16::from(!had), "refused only as a tech one has");
}

extern crate std;
use crate::statistics::TECHS_AVAILABLE;
use crate::techs::Tech;
use crate::world::World;
use crate::world::tests::Fixture;

/// Epochs 0 to 3 (two counting techs to open each), tech 2100 of epoch 1 needing nothing,
/// 2200 needing 2100 and 2300 needing 2100 and 2200; 2100's event satisfies 2200 and 2300
/// (kind 8), and 2200's satisfies 2300.
fn fixture() -> Fixture {
    let mut fixture = Fixture::new();
    let epoch = |id| Tech { id, advance_required: 2, ..Tech::default() };
    fixture.techs.splice(0..0, (0..4).map(epoch));
    let mut event_of = |targets: &[i32]| {
        let first = u16::try_from(fixture.event_effects.len()).unwrap();
        for target in targets {
            let effect = crate::effects::Effect { kind: 8, tech_id: *target, ..Default::default() };
            fixture.effects.push(effect);
            fixture.event_effects.push(u16::try_from(fixture.effects.len() - 1).unwrap());
        }
        let count = u16::try_from(targets.len()).unwrap();
        fixture.events.push(crate::effects::Event { first, count });
        i32::try_from(fixture.events.len() - 1).unwrap()
    };
    let (first, second) = (event_of(&[2200, 2300]), event_of(&[2300]));
    let tech = |id, prerequisites, research_event| Tech {
        id,
        epoch: 1,
        prerequisites,
        research_event,
        ..Tech::default()
    };
    for added in [
        tech(2100, [0; 4], first),
        tech(2200, [2100, 0, 0, 0], second),
        tech(2300, [0, 2200, 0, 2100], -1),
    ] {
        let at = fixture.techs.partition_point(|t| t.id < added.id);
        fixture.techs.insert(at, added);
    }
    fixture
}

fn position(world: &World<'_>, id: i32) -> u16 {
    u16::try_from(world.techs().iter().position(|t| t.id == id).unwrap()).unwrap()
}

fn made_available(world: &World<'_>) -> u32 {
    world.player(1).unwrap().statistics.last(TECHS_AVAILABLE)
}

/// From a start in epoch 0 nothing of epoch 1 is available. Researching epoch 1 sets its
/// nodes' epoch bit (`Research` 005bde0f): 2100, whose slots are all 0 (`Build` 005bec77),
/// is made available and counted. Researching 2100 satisfies 2200 (kind 8) and the second/// slot of 2300's four only after 2200 is researched too: one count each, in that order. A
/// save carries the bits.
#[test]
fn the_fifth_bit_counts_a_node_once() {
    let (mut fixture, mut copy) = (fixture(), fixture());
    let mut world = fixture.world(5);
    world.start_epochs(1, 0, 13);
    assert_eq!(made_available(&world), 0, "the start opens nothing of epoch 1");
    let nodes = |w: &World<'_>, id| {
        let at = position(w, id);
        let tech = w.techs()[usize::from(at)];
        let nodes = w.tech_nodes[1];
        (nodes.bits(at, &tech), nodes.available(at))
    };
    assert_eq!(nodes(&world, 2100), (0x1e, false), "every slot 0, the epoch's bit clear");
    assert_eq!(nodes(&world, 2300), (0x0a, false), "its first and third slots hold 0");
    assert!(world.grant(1, 1));
    assert_eq!(made_available(&world), 1, "2100 alone");
    assert_eq!(nodes(&world, 2100), (0x1f, true));
    assert!(world.grant(1, 2100));
    assert_eq!(made_available(&world), 2, "2200 by its one slot");
    assert_eq!(nodes(&world, 2300), (0x1b, false), "2300 still waits on 2200");
    assert!(world.grant(1, 2200));
    assert_eq!(made_available(&world), 3, "2300 by its last slot");
    assert_eq!(
        world.tech_nodes[0],
        crate::tech_nodes::TechNodes::EMPTY,
        "another slot's untouched"
    );
    let mut bytes = std::vec![0u8; 1 << 21];
    let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
    let mut other = copy.world(5);
    crate::save::load(&mut other, &bytes[..length]).unwrap();
    assert_eq!(other.tech_nodes, world.tech_nodes, "the bits as saved");
}

/// The game start's refresh (`RefreshAvailability` 005bdcfe): a stored counter at epoch 1's
/// requirement sets its nodes' epoch bit before the epoch is researched, so 2100 is counted
/// then, and researching epoch 1 later counts nothing more. A late start resets the epochs it
/// replays (`ResetState` 005bf31e): all bits, available, counted nowhere.
#[test]
fn a_reached_counter_opens_the_epoch_bit_and_a_reset_counts_nothing() {
    let (mut fixture, mut copy) = (fixture(), fixture());
    let mut world = fixture.world(5);
    world.start_epochs(1, 0, 13);
    world.restore_advance_counters(1, &[2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(made_available(&world), 1, "2100 on the counter");
    assert!(world.grant(1, 1));
    assert_eq!(made_available(&world), 1, "already available");
    let mut late = copy.world(5);
    late.start_epochs(1, 2, 13);
    assert_eq!(made_available(&late), 0, "a reset counts nothing");
    let at = position(&late, 2300);
    assert!(late.tech_nodes[1].available(at), "epoch 1's nodes reset");
    assert_eq!(late.tech_nodes[1].bits(at, &late.techs()[usize::from(at)]), 0x1f);
}

/// `SatisfyPrerequisite` (005bf283) on a node already available does nothing, so the count
/// of statistic 22 never rises twice for one node; an id that is no epoch and sits in none
/// of the node's slots sets no bit.
#[test]
fn an_available_node_counts_once_and_a_stranger_sets_nothing() {
    let mut fixture = fixture();
    let mut world = fixture.world(5);
    world.start_epochs(1, 0, 13);
    let at = position(&world, 2200);
    let bits = |w: &World<'_>| w.tech_nodes[1].bits(at, &w.techs()[usize::from(at)]);
    let before = bits(&world);
    world.satisfy_prerequisite(1, at, 2999);
    assert_eq!(bits(&world), before, "2999 is in no slot of 2200");
    world.satisfy_prerequisite(1, at, 2100);
    world.satisfy_prerequisite(1, at, 1);
    assert!(world.tech_nodes[1].available(at), "its slot and its epoch");
    assert_eq!(made_available(&world), 1);
    world.satisfy_prerequisite(1, at, 2100);
    world.satisfy_prerequisite(1, at, 1);
    assert_eq!(made_available(&world), 1, "an available node counts no more");
}

/// A node's bits come from its record's zero slots (`Build` 005bec77): 2300 holds two zero
/// slots, so only the bits of its two named prerequisites and the epoch's wait for
/// satisfaction; an epoch id outside 0 to 13 never sets the epoch's bit.
#[test]
fn only_an_epoch_id_sets_the_epoch_bit() {
    let mut fixture = fixture();
    let mut world = fixture.world(5);
    world.start_epochs(1, 0, 13);
    let at = position(&world, 2300);
    let tech = world.techs()[usize::from(at)];
    assert_eq!(world.tech_nodes[1].bits(at, &tech) & 1, 0, "the epoch's bit starts clear");
    world.satisfy_prerequisite(1, at, 14);
    assert_eq!(world.tech_nodes[1].bits(at, &tech) & 1, 0, "14 is no epoch");
    world.satisfy_prerequisite(1, at, -1);
    assert_eq!(world.tech_nodes[1].bits(at, &tech) & 1, 0, "-1 is no epoch");
    world.satisfy_prerequisite(1, at, 13);
    assert_eq!(world.tech_nodes[1].bits(at, &tech) & 1, 1, "13 is the last epoch");
}

/// An epoch's node list is the techs with ids in its thousand (`1000 × (e + 1)`), in id order
/// and sorted; `satisfy_named` finds the node an effect names only in its own epoch's list,
/// and an id under 1000 (an epoch's own) names none.
#[test]
fn an_epoch_s_nodes_are_its_thousand_ids() {
    let mut fixture = fixture();
    let mut world = fixture.world(5);
    world.start_epochs(1, 0, 13);
    let range = world.epoch_nodes(1);
    let ids: std::vec::Vec<i32> = world.techs()[range].iter().map(|t| t.id).collect();
    assert_eq!(ids, [2100, 2200, 2300]);
    assert!(world.epoch_nodes(0).is_empty(), "no tech of epoch 0 in the fixture's ids");
    let count = made_available(&world);
    world.satisfy_named(1, 2, 1);
    assert_eq!(made_available(&world), count, "an epoch's own id names no node");
    world.satisfy_named(1, 2100, 1);
    assert_eq!(made_available(&world), count + 1, "2100 by its epoch bit");
}

/// `mark_tech_node_available` (`FUN_005bb8c5`) sets only the available flag: no bits, and no
/// count; the words round-trip every plane.
#[test]
fn marking_available_sets_no_bits_and_counts_nothing() {
    let mut fixture = fixture();
    let mut world = fixture.world(5);
    world.start_epochs(1, 0, 13);
    let at = position(&world, 2300);
    let tech = world.techs()[usize::from(at)];
    let before = world.tech_nodes[1].bits(at, &tech);
    world.mark_tech_node_available(1, at);
    assert!(world.tech_nodes[1].available(at));
    assert_eq!(world.tech_nodes[1].bits(at, &tech), before, "no bit set");
    assert_eq!(made_available(&world), 0, "no count");
    let words: std::vec::Vec<u64> = world.tech_nodes[1].words().collect();
    assert_eq!(words.len(), crate::tech_nodes::TechNodes::WORDS);
    let array: [u64; crate::tech_nodes::TechNodes::WORDS] = words.try_into().unwrap();
    assert_eq!(crate::tech_nodes::TechNodes::from_words(&array), world.tech_nodes[1]);
}

/// `EEPlayer::AddUnit` (005549d1) marks the added unit's class tech node available
/// (`FUN_005bc927(tech, 1)`), a foundation's too, which researches nothing: so a foundation
/// of a class whose tech is 2300 leaves the node available unresearched, and satisfying all
/// of 2300's prerequisites afterwards counts nothing for statistic 22 (`SatisfyPrerequisite`
/// 005bf283 passes over an available node). A class whose tech id is an epoch's (the tree's
/// 0) marks nothing.
#[test]
fn an_added_unit_marks_its_class_tech_node_available() {
    let mut fixture = fixture();
    fixture.classes[2].tech_id = 2300;
    let mut world = fixture.world(5);
    world.start_epochs(1, 0, 13);
    let at = position(&world, 2300);
    assert!(!world.tech_nodes[1].available(at), "not yet");
    world.spawn_foundation(1, 2, (6.5, 6.5)).unwrap();
    assert!(world.tech_nodes[1].available(at), "marked by the add");
    assert!(!world.researched(1, at), "a foundation researches nothing");
    assert!(world.grant(1, 1));
    assert!(world.grant(1, 2100));
    assert!(world.grant(1, 2200));
    assert_eq!(made_available(&world), 2, "2100 and 2200, not 2300");
    assert!(!world.mark_class_tech_node(1, 3), "the tree's 0 is an epoch's id");
    assert!(world.mark_class_tech_node(1, 2), "the citizen's 2300");
}

/// An epoch's blank records are nodes too (`FUN_005bd6a8`): researching the epoch
/// (`Research_005bde0f`) makes each available and counts it (`SatisfyPrerequisite` 005bf283),
/// once; a counter that opened the epoch first has counted them; and a reset
/// (`ResetNodes_005bdcaa`) makes them available uncounted.
#[test]
fn an_epoch_s_blank_nodes_count_once_with_it() {
    let blank = || {
        let mut fixture = fixture();
        fixture.techs.iter_mut().find(|t| t.id == 1).unwrap().blank_nodes = 42;
        fixture
    };
    let (mut fixture, mut refreshed, mut late) = (blank(), blank(), blank());
    let mut world = fixture.world(5);
    world.start_epochs(1, 0, 13);
    assert_eq!(made_available(&world), 0);
    assert!(world.grant(1, 1));
    assert_eq!(made_available(&world), 1 + 42, "2100 and the blanks");
    world.satisfy_epoch_nodes(1, 1);
    assert_eq!(made_available(&world), 1 + 42, "once");

    let mut world = refreshed.world(5);
    world.start_epochs(1, 0, 13);
    world.restore_advance_counters(1, &[2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(made_available(&world), 1 + 42, "on the counter");
    assert!(world.grant(1, 1));
    assert_eq!(made_available(&world), 1 + 42, "available already");

    let mut world = late.world(5);
    world.start_epochs(1, 2, 13);
    assert_eq!(made_available(&world), 0, "a reset counts nothing");
}

extern crate std;

use super::walk_order;
use crate::techs::{TECH_COUNT_MAX, Tech};
use crate::world::World;
use crate::world::tests::Fixture;
use std::vec::Vec;

/// The fixture's techs and four more: 1030 and 1040 after the fixture's in the file, 1020 last,
/// 1050 needing 1040 and 1060 needing 1050, and the Prehistoric epoch (id 0).
fn fixture() -> Fixture {
    let mut fixture = Fixture::new();
    let tech = |id, file_order, prerequisite| Tech {
        id,
        file_order,
        prerequisites: [prerequisite, 0, 0, 0],
        ..Tech::default()
    };
    for added in [
        tech(1030, 3, 0),
        tech(1040, 4, 0),
        tech(1020, 5, 0),
        tech(1050, 6, 1040),
        tech(1060, 7, 1050),
        Tech::default(),
    ] {
        let at = fixture.techs.partition_point(|t| t.id < added.id);
        fixture.techs.insert(at, added);
    }
    fixture
}

fn order_of(world: &World<'_>) -> Vec<i32> {
    let mut order = [0u16; TECH_COUNT_MAX];
    let count = walk_order(world.techs(), &mut order);
    let ids = order[..crate::map::index(count)].iter();
    ids.map(|at| world.techs()[usize::from(*at)].id).collect()
}

/// `AddChecksum` (005bbb15) walks the nodes above id 14 in file order, then the epochs, and
/// sums id × (researched + 2 × obsolete) × weight, weights from 14 up. With 1030 researched and
/// 1020 made obsolete (the epoch's id is 0), the sum is 1030 × 1 × w + 1020 × 2 × w', the
/// weights read from each one's place in the walk.
#[test]
fn the_checksum_weighs_each_node_by_its_place() {
    let mut fixture = fixture();
    let mut world = fixture.world(5);
    let order = order_of(&world);
    let place = |id| order.iter().position(|o| *o == id).unwrap();
    assert!(place(1030) < place(1040) && place(1040) < place(1020), "file order");
    assert_eq!(order.last(), Some(&0), "the epochs come last");
    assert_eq!(world.tech_tree_checksum(1), 0, "nothing researched or obsolete");
    assert!(world.grant(1, 1030));
    world.apply_obsolete_techs(1, [1020].into_iter());
    let weight = |id| 14 + u32::try_from(place(id)).unwrap();
    let expected = 1030 * weight(1030) + 1020 * 2 * weight(1020);
    assert_eq!(world.tech_tree_checksum(1), expected);
    assert_eq!(world.tech_tree_checksum(2), 0, "each player's own tree");
}

/// `SetDisabled` (005bf3b3): disabling 1040 disables 1050 and 1060, which need it in a chain;
/// enabling 1060 enables 1050 and 1040, which it needs. A node already enabled stops the walk:
/// with 1050 enabled alone, enabling 1060 leaves 1040 disabled.
#[test]
fn enabling_a_tech_enables_what_it_needs() {
    let mut fixture = fixture();
    let mut world = fixture.world(5);
    world.set_tech_disabled(1, 1040, true, true);
    assert!([1040, 1050, 1060].iter().all(|id| world.tech_disabled(1, *id)), "the chain");
    world.set_tech_disabled(1, 1060, false, true);
    assert!([1040, 1050, 1060].iter().all(|id| !world.tech_disabled(1, *id)), "and back");
    world.set_tech_disabled(1, 1040, true, true);
    world.set_tech_disabled(1, 1050, false, false);
    assert!(world.tech_disabled(1, 1040) && world.tech_disabled(1, 1060), "alone");
    world.set_tech_disabled(1, 1060, false, true);
    assert!(!world.tech_disabled(1, 1060), "enabled");
    assert!(world.tech_disabled(1, 1040), "the walk stopped at 1050");
}

/// `SaveState` (005bc632): 14, the wonder gap and the entry count; the entries with a state
/// in walk order (1030 researched, 1040 disabled, 1020 obsolete, the reached epoch 0); the
/// current, starting and highest epochs; 14 counters. A tech researched in an epoch below the
/// start is left out: with the start at 1, 1030 (epoch 1030 / 1000 − 1 = 0) goes.
#[test]
fn the_tree_saves_as_the_original_stores_it() {
    let mut fixture = fixture();
    let mut world = fixture.world(5);
    assert!(world.grant(1, 1030));
    world.set_tech_disabled(1, 1040, true, false);
    world.apply_obsolete_techs(1, [1020].into_iter());
    let mut out = [0u8; 256];
    let length = world.saved_tree(1, &mut out).unwrap();
    let mut expected = Vec::new();
    let word = |v: &mut Vec<u8>, w: i32| v.extend_from_slice(&w.to_le_bytes());
    for w in [14, 1, 4] {
        word(&mut expected, w);
    }
    for (id, flags) in [(1030, [1, 0, 0]), (1040, [0, 0, 1]), (1020, [0, 1, 0]), (0, [1, 0, 0])] {
        word(&mut expected, id);
        expected.extend_from_slice(&flags);
    }
    let highest = i32::from(world.highest_epoch(1));
    for w in [0, 0, highest].into_iter().chain([0; 14]) {
        word(&mut expected, w);
    }
    assert_eq!(&out[..crate::map::index(length)], &expected[..]);
    assert_eq!(world.saved_tree(1, &mut out[..10]), None, "too short");
    world.starting_epochs[1] = 1;
    let shorter = world.saved_tree(1, &mut out).unwrap();
    assert_eq!(shorter, length - 2 * 7, "1030 and the epoch below the start go");
}

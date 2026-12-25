extern crate std;

use super::{moves_by_path, search_box};
use crate::world::tests::Fixture;

/// `class+0x5d4` bits 1 and 2 (`EEUnitClass::EEUnitClass` 0061c35b): the walking classes, the
/// ships, and among class 2 only the guard towers and object 67; fliers and the rest have
/// neither, and need no search.
#[test]
fn the_classes_that_need_a_path_are_those_with_bit_1_or_2() {
    assert!(moves_by_path(5, 1) && moves_by_path(23, 1), "walking classes");
    assert!(moves_by_path(4, 1) && moves_by_path(22, 1), "ships and fishing boats");
    assert!(moves_by_path(2, 47) && moves_by_path(2, 461) && moves_by_path(2, 67));
    assert!(!moves_by_path(2, 3) && !moves_by_path(0, 1) && !moves_by_path(1, 1));
    assert!(!moves_by_path(3, 1) && !moves_by_path(7, 1), "fliers");
}

/// The box takes both tiles (`FUN_004164ef`), then `2r` each way held to the map; a box with
/// equal sides would be rebuilt round the start at the cap plus one.
#[test]
fn the_box_holds_both_tiles_widened_and_held_to_the_map() {
    assert_eq!(search_box(((40, 40), (40, 46)), 6, 35, 128), (34, 34, 46, 52));
    assert_eq!(search_box(((2, 120), (5, 126)), 6, 35, 128), (0, 114, 11, 127));
    assert_eq!(search_box(((3, 3), (3, 3)), 0, 4, 128), (0, 0, 8, 8), "rebuilt");
}

/// `CanPathToUnit_0062d696` between two fighters (range 1, so `R` held at 2; sight 3, so a
/// box widened by 6 and a cap of 35): in range without a search; across open ground the search
/// ends on the target's tile; with the target ringed by tiles the fighter may not enter, it
/// ends on a nearest tile outside the ring, three tiles off, and the answer is no.
#[test]
fn a_target_is_reachable_when_the_search_ends_within_range() {
    let mut fixture = Fixture::sized(32);
    fixture.classes[1].passes[1] = false;
    fixture.players = 3;
    let mut world = fixture.world(3);
    let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
    let beside = world.spawn(2, 1, 20.5, 31.5, None).unwrap();
    let far = world.spawn(2, 1, 20.5, 36.5, None).unwrap();
    let index = |world: &crate::world::World<'_>, id| world.index_of(id).unwrap();
    let (at, near, away) = (index(&world, fighter), index(&world, beside), index(&world, far));
    assert_eq!(world.can_path_to_unit(at, near), (true, (0, 0)), "in range, no search");
    assert_eq!(world.can_path_to_unit(at, away), (true, (20, 36)), "the target's tile");
    for x in 18..=22u32 {
        for y in 34..=38u32 {
            if x == 18 || x == 22 || y == 34 || y == 38 {
                assert!(world.map.set_class(x, y, 1), "a tile on the map");
            }
        }
    }
    let (reached, end) = world.can_path_to_unit(at, away);
    assert!(!reached, "ringed off: {end:?}");
    // Of the tiles three off the target outside the ring, (17, 36) and (23, 36) among them, the
    // one closed last: the bounded machine keeps its closed nodes on one list, the newest first.
    assert_eq!(end, (23, 36), "the nearest tile outside the ring");
    // A carried target is out of reach whatever the distance.
    world.units[crate::map::index(away)].ferry = crate::transport::Ferry::Carried { transport: 1 };
    assert_eq!(world.can_path_to_unit(at, away), (false, (0, 0)));
}

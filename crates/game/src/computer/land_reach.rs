//! Whether a land attack sub-group can reach a place (`EECPASGLand::CanReachLocation` 004482be,
//! its slot 50), read in the decompilation and the disassembly of the user's `Empire Earth.exe`.
//! `BestInfluenceRegionToAttack_00455ecf` asks it of each of the target player's regions.
//!
//! The place's area record (`GetAreaRecordAtTile_0041c537`) decides, with the units' most common
//! area (slot 46): the same area is reached; no area, or a cliff (kind 3), is not. Another area
//! takes a transport: some unit must fit a helicopter (`class+0x601`) or a ship (`+0x603`), and
//! only a helicopter where every area touching the place's is a cliff
//! (`AllAdjacentAreasHaveKind_004264fc`). Water (kind 2) also needs a unit that may enter deep
//! water (`+0x5d7`). Last, a place closed in by cliffs needs a helicopter transport (unit class
//! 17) among the classes the player can build now
//! (`CollectBuildableClassesOfFamily_00431269`).

use super::groups::{self, SubGroup};
use crate::continents::{CLIFF, WATER};
use crate::world::World;

/// The helicopter transports' unit class (`+0x4b4` 0x11).
const HELICOPTERS: i32 = 17;
/// The transport kinds' places in a class's fits (`crate::transport::KINDS`).
const HELICOPTER: usize = 1;
const _: () = assert!(crate::transport::KINDS[HELICOPTER] == HELICOPTERS);
const _: () = assert!(crate::transport::KINDS[groups::NAVAL] == 18, "ships");

/// Whether `player`'s land sub-group `sub` can reach `tile`.
pub(super) fn reaches(world: &World<'_>, player: u8, sub: &SubGroup, tile: (u16, u16)) -> bool {
    let members = &sub.members[..];
    if members.is_empty() {
        return true;
    }
    let place = world.area_at((u32::from(tile.0), u32::from(tile.1)));
    let Some(area) = world.continents().area(place).copied() else { return false };
    if groups::most_common_area(world, &sub.members) == place {
        return true;
    }
    if area.kind == CLIFF {
        return false;
    }
    let closed = closed_in(world, place);
    let some = |test: &dyn Fn(&crate::classes::Class) -> bool| {
        members.iter().filter_map(|m| world.unit(m.id)).any(|u| test(world.class_of(u)))
    };
    let carried = some(&|c| c.fits[HELICOPTER] || !closed && c.fits[groups::NAVAL]);
    let deep = usize::from(rts_engine::map::TILE_CLASS_DEEP_WATER);
    let lands = carried && (area.kind != WATER || some(&|c| c.passes[deep]));
    let found = lands && (!closed || builds_helicopters(world, player));
    assert!(!found || carried, "another area takes a transport");
    assert!(place != 0, "the place has an area");
    found
}

/// Whether every area touching area `id`, itself aside, is a cliff (`FUN_004264fc` with 3): true
/// with none.
fn closed_in(world: &World<'_>, id: u16) -> bool {
    let continents = world.continents();
    assert!(id != 0 && id <= continents.count(), "a labelled area");
    (1..=continents.count())
        .filter(|other| *other != id && continents.adjacent(id, *other))
        .all(|other| continents.area(other).is_none_or(|a| a.kind == CLIFF))
}

/// Whether some helicopter transport is among the classes `player` can ask for now.
fn builds_helicopters(world: &World<'_>, player: u8) -> bool {
    assert!(player != 0, "the world has no computer player");
    (0..world.rules.classes.len())
        .filter(|id| world.rules.classes[*id].unit_class == HELICOPTERS)
        .filter_map(|id| u16::try_from(id).ok())
        .any(|id| super::selector::buildable(world, player, id, false).is_some())
}

#[cfg(test)]
mod tests {
    use super::reaches;
    use crate::computer::groups::{Member, SubGroup};
    use crate::world::tests::Fixture;
    use rts_engine::map::TILE_CLASS_DEEP_WATER;

    /// A soldier west of a river: its own bank is always reached; the far bank only by a unit
    /// that fits a ship or a helicopter, the river only by one that may also enter deep water;
    /// nothing off the map is, and a sub-group of nobody reaches everything.
    #[test]
    fn another_area_takes_a_transport() {
        let cases = [(false, false, false), (true, false, false), (false, true, true)];
        for (ship, helicopter, deep) in cases {
            let mut fixture = Fixture::sized(16);
            fixture.players = 3;
            fixture.classes[1].fits = [false, helicopter, ship, false];
            fixture.classes[1].passes[usize::from(TILE_CLASS_DEEP_WATER)] = deep;
            let mut world = fixture.world(1);
            for y in 0..32 {
                if world.map().tile(16, y).is_some() {
                    assert!(world.map_mut().set_class(16, y, TILE_CLASS_DEEP_WATER));
                }
            }
            world.analyze_map();
            let soldier = world.spawn(1, 1, 10.5, 16.5, None).unwrap();
            let mut sub = SubGroup::default();
            assert!(reaches(&world, 1, &sub, (99, 99)), "nobody to hold back");
            sub.members.push(Member { id: soldier, ..Member::default() });
            let carried = ship || helicopter;
            assert!(reaches(&world, 1, &sub, (12, 16)), "its own bank");
            assert_eq!(reaches(&world, 1, &sub, (22, 16)), carried, "the far bank");
            assert_eq!(reaches(&world, 1, &sub, (16, 16)), carried && deep, "the river");
            assert!(!reaches(&world, 1, &sub, (99, 99)), "off the map");
        }
    }
}

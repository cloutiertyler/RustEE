//! The classes' kind masks and the selection's (`notes/interface.md` 7.5): the bits the
//! interface steers by. `EEUnitClass::EEUnitClass` (0061c35b, a switch on the unit class) sets
//! each class's mask (`class+0x4dc`) from its unit class (`class+0x4b4`) and object
//! (`class+0x4b8`, the port's class id); a selected group's mask (`+0x38`) is every member's
//! or-ed in as it is added (`EEGroup::AddUnit` 005f62fd) and or-ed afresh from the members left
//! when the last of a class leaves (`EEGroup` slot 8, 005f6dca, from `RemoveUnitAt` 005f6ec9),
//! so it is always the or of the members', as [`of_selection`] takes it. The hover pointer
//! (`crate::pointer`) reads them.

use game::classes::Class;
use game::world::World;

/// Citizens (unit class 6).
pub const CITIZEN: u32 = 0x1;
/// Fighters: land, air and sea units, towers and the buildings that fight.
pub const SOLDIER: u32 = 0x2;
/// Priests and healers (unit classes 13, 14 and 26, but object 216).
pub const PRIEST: u32 = 0x4;
/// Resources (unit class 1).
pub const RESOURCE: u32 = 0x8;
/// Buildings that do not fight.
pub const BUILDING: u32 = 0x10;
/// The path point (object 223), the patrol's marker.
pub const PATH_POINT: u32 = 0x20;
/// Fishing boats (unit class 22).
pub const FISHER: u32 = 0x40;
/// The helicopter, land and naval transports and the Fortress (unit classes 17, 16, 18, 29).
pub const HELICOPTER_TRANSPORT: u32 = 0x80;
pub const LAND_TRANSPORT: u32 = 0x100;
pub const NAVAL_TRANSPORT: u32 = 0x200;
pub const FORTRESS: u32 = 0x4000;
/// What the class fits in (`class+0x601` to `+0x604`, `dbobjects` 0x1e9, 0x1e8, 0x1ea, 0x2e3).
pub const FITS_HELICOPTER: u32 = 0x400;
pub const FITS_LAND: u32 = 0x800;
pub const FITS_NAVAL: u32 = 0x1000;
pub const FITS_FORTRESS: u32 = 0x2000;
/// A fighter that sees less far than it shoots (`class+0x460` below `+0x420`).
pub const SHORT_SIGHTED: u32 = 0x8000;

/// The guard towers (`class+0x61e`, set by the constructor for objects 47 and 461 to 466).
fn guard_tower(object: u16) -> bool {
    object == 47 || (461..=466).contains(&object)
}

/// Class `object`'s kind mask (`class+0x4dc`).
pub fn of_class(class: &Class, object: u16) -> u32 {
    let fighting_building =
        guard_tower(object) || [0x43, 0x7e, 0x7f, 0x42, 0x25e].contains(&object);
    let mut mask = match class.unit_class {
        0 if object == 0xdf => PATH_POINT,
        1 => RESOURCE,
        2 | 0x13 | 0x15 | 0x18 | 0x19 if !fighting_building => BUILDING,
        2 | 0x13 | 0x15 | 0x18 | 0x19 => SOLDIER,
        3 | 4 | 5 | 7 | 8 | 10 | 0xf | 0x17 if class.line_of_sight < class.range => {
            SOLDIER | SHORT_SIGHTED
        }
        3 | 4 | 5 | 7 | 8 | 10 | 0xf | 0x17 => SOLDIER,
        6 => CITIZEN,
        0xd | 0xe | 0x1a if object != 0xd8 => PRIEST,
        0xd | 0xe | 0x1a => SOLDIER,
        0x10 => LAND_TRANSPORT,
        0x11 => HELICOPTER_TRANSPORT,
        0x12 => NAVAL_TRANSPORT,
        0x16 => FISHER,
        0x1d => FORTRESS,
        _ => 0,
    };
    // `fits` is land, helicopter, naval, Fortress (`game::transport`'s kinds).
    let fits = [FITS_LAND, FITS_HELICOPTER, FITS_NAVAL, FITS_FORTRESS];
    for (bit, fit) in fits.iter().zip(class.fits) {
        if fit {
            mask |= bit;
        }
    }
    assert!(mask & SHORT_SIGHTED == 0 || mask & SOLDIER != 0, "only fighters are short-sighted");
    assert!(mask & (BUILDING | SOLDIER) != (BUILDING | SOLDIER), "a building or a fighter");
    mask
}

/// Unit `id`'s class's mask, set once from the class's record (the constructor reads no
/// player's stats); 0 when it is gone.
pub fn of_unit(world: &World<'_>, id: u32) -> u32 {
    let Some(unit) = world.unit(id) else { return 0 };
    let Some(class) = world.class(unit.class) else { return 0 };
    let mask = of_class(class, unit.class);
    assert!(mask <= 0xffff, "sixteen bits");
    mask
}

/// The selection's mask: its members' or-ed.
pub fn of_selection(world: &World<'_>, selected: &[u32]) -> u32 {
    let mask = selected.iter().fold(0, |mask, id| mask | of_unit(world, *id));
    assert!(mask <= 0xffff, "sixteen bits");
    assert!(!selected.is_empty() || mask == 0, "nothing from nothing");
    mask
}

/// Whether the selection (its mask `selection`) holds a unit that fits the transport whose
/// mask is `target` (`FUN_0062a7b6`): a helicopter transport and a unit that fits one, a land
/// transport and a land passenger, a naval one and a naval passenger, or the Fortress.
pub fn boards(selection: u32, target: u32) -> bool {
    let pairs = [
        (HELICOPTER_TRANSPORT, FITS_HELICOPTER),
        (LAND_TRANSPORT, FITS_LAND),
        (NAVAL_TRANSPORT, FITS_NAVAL),
        (FORTRESS, FITS_FORTRESS),
    ];
    let boards = pairs.iter().any(|(holder, fits)| target & holder != 0 && selection & fits != 0);
    assert!(
        !boards
            || target & (HELICOPTER_TRANSPORT | LAND_TRANSPORT | NAVAL_TRANSPORT | FORTRESS) != 0
    );
    assert!(!boards || selection & (FITS_HELICOPTER | FITS_LAND | FITS_NAVAL | FITS_FORTRESS) != 0);
    boards
}

/// Whether the class may be the target of a mouse order (`IsTargetableClass_00631a09`): not of
/// unit classes 9, 11, 12 or 20, and not objects 182, 260, 328, 366, 476, 477 or 660.
pub fn targetable(class: &Class, object: u16) -> bool {
    let barred_class = [9, 11, 12, 20].contains(&class.unit_class);
    let barred_object = [0xb6, 0x104, 0x148, 0x16e, 0x1dc, 0x1dd, 0x294].contains(&object);
    let targetable = !barred_class && !barred_object;
    assert!(!targetable || !barred_class, "never a barred class");
    targetable
}

/// Whether a unit of the class goes on the picker's list at all (`AddUnitToPickList_0050f6e2`,
/// outside the scenario editor): not the path point (object 223), not an ambient object (unit
/// class 0), and not of unit classes 9, 11, 12 or 20 (`class+0x620`, set by the constructor).
pub fn pickable(class: &Class, object: u16) -> bool {
    let pickable =
        object != 0xdf && class.unit_class != 0 && ![9, 11, 12, 20].contains(&class.unit_class);
    assert!(!pickable || object != 0xdf, "never the path point");
    assert!(!pickable || class.unit_class != 0, "never an ambient object");
    pickable
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(unit_class: i32) -> Class {
        Class { unit_class, ..Class::default() }
    }

    /// The constructor's switch (0061c35b): citizens 1, buildings 0x10 but towers, missile
    /// bases, airports and carriers 2, fighters 2 (0x8002 when they see less far than they
    /// shoot), priests 4 but object 216, transports, fishers, the Fortress and the path point
    /// their bits, and the fits flags 0x400 to 0x2000 on top.
    #[test]
    fn classes_take_the_constructors_masks() {
        assert_eq!(of_class(&class(6), 82), CITIZEN);
        assert_eq!(of_class(&class(2), 34), BUILDING);
        assert_eq!(of_class(&class(2), 47), SOLDIER, "a guard tower fights");
        assert_eq!(of_class(&class(2), 0x42), SOLDIER, "an airport");
        assert_eq!(of_class(&class(0), 0xdf), PATH_POINT);
        assert_eq!(of_class(&class(0), 5), 0);
        assert_eq!(of_class(&class(1), 5), RESOURCE);
        let mut archer = class(5);
        (archer.range, archer.line_of_sight) = (7.0, 6.0);
        assert_eq!(of_class(&archer, 9), SOLDIER | SHORT_SIGHTED);
        archer.line_of_sight = 7.0;
        assert_eq!(of_class(&archer, 9), SOLDIER, "seeing as far as it shoots");
        assert_eq!(of_class(&class(13), 100), PRIEST);
        assert_eq!(of_class(&class(13), 0xd8), SOLDIER);
        assert_eq!(of_class(&class(16), 1), LAND_TRANSPORT);
        assert_eq!(of_class(&class(17), 1), HELICOPTER_TRANSPORT);
        assert_eq!(of_class(&class(18), 1), NAVAL_TRANSPORT);
        assert_eq!(of_class(&class(22), 1), FISHER);
        assert_eq!(of_class(&class(29), 1), FORTRESS);
        let mut walker = class(5);
        walker.fits = [true, false, true, false];
        assert_eq!(of_class(&walker, 9), SOLDIER | FITS_LAND | FITS_NAVAL);
    }

    /// `FUN_0062a7b6` pairs each transport with the passengers that fit it, and nothing else.
    #[test]
    fn transports_take_the_passengers_that_fit() {
        assert!(boards(SOLDIER | FITS_NAVAL, NAVAL_TRANSPORT));
        assert!(!boards(SOLDIER | FITS_NAVAL, LAND_TRANSPORT));
        assert!(boards(FITS_FORTRESS, FORTRESS | SOLDIER));
        assert!(!boards(SOLDIER, BUILDING));
    }

    /// The picker keeps no path point, ambient object or barred class; mouse orders take no
    /// barred class or object.
    #[test]
    fn the_picker_and_the_targets_bar_their_classes() {
        assert!(pickable(&class(5), 9));
        assert!(!pickable(&class(0), 9));
        assert!(!pickable(&class(5), 0xdf));
        assert!(!pickable(&class(11), 9));
        assert!(targetable(&class(5), 9));
        assert!(!targetable(&class(20), 9));
        assert!(!targetable(&class(5), 0x16e), "the volcano");
    }

    /// The guard towers are objects 47 and 461 to 466 (`class+0x61e`), and the fighting
    /// buildings objects 0x43, 0x7e, 0x7f, 0x42 and 0x25e: each of those, whatever its unit
    /// class among the building ones, is a fighter and not a building.
    #[test]
    fn fighting_buildings_are_fighters() {
        for object in [47, 461, 462, 463, 464, 465, 466, 0x43, 0x7e, 0x7f, 0x42, 0x25e] {
            for unit_class in [2, 0x13, 0x15, 0x18, 0x19] {
                assert_eq!(of_class(&class(unit_class), object), SOLDIER, "{object} {unit_class}");
            }
        }
        for object in [46, 48, 460, 467, 0x44] {
            assert_eq!(of_class(&class(2), object), BUILDING, "{object} is a plain building");
        }
    }

    /// All five building unit classes are buildings, and no other class is a building or a
    /// citizen by that route.
    #[test]
    fn the_five_building_classes() {
        for unit_class in [2, 0x13, 0x15, 0x18, 0x19] {
            assert_eq!(of_class(&class(unit_class), 1), BUILDING);
        }
        assert_eq!(of_class(&class(0x1b), 1), 0, "an unlisted class has no kind");
        assert_eq!(of_class(&class(-1), 1), 0);
    }

    /// Land, air and sea fighters (unit classes 3, 4, 5, 7, 8, 10, 15, 23) are short-sighted
    /// exactly when they see less far than they shoot; equal or longer sight is not.
    #[test]
    fn short_sight_is_less_than_range() {
        for unit_class in [3, 4, 5, 7, 8, 10, 15, 23] {
            let mut fighter = class(unit_class);
            (fighter.range, fighter.line_of_sight) = (8.0, 7.9);
            assert_eq!(of_class(&fighter, 9), SOLDIER | SHORT_SIGHTED, "class {unit_class}");
            fighter.line_of_sight = 8.0;
            assert_eq!(of_class(&fighter, 9), SOLDIER);
            fighter.line_of_sight = 20.0;
            assert_eq!(of_class(&fighter, 9), SOLDIER);
        }
        let mut priest = class(13);
        (priest.range, priest.line_of_sight) = (8.0, 1.0);
        assert_eq!(of_class(&priest, 9), PRIEST, "sight does not matter for a priest");
    }

    /// Priests are unit classes 13, 14 and 26, but object 216 is a fighter; the fits flags map
    /// to the bits in the order land, helicopter, naval, Fortress, and combine with any kind.
    #[test]
    fn priests_and_the_fits_flags() {
        for unit_class in [13, 14, 26] {
            assert_eq!(of_class(&class(unit_class), 1), PRIEST);
            assert_eq!(of_class(&class(unit_class), 0xd8), SOLDIER);
        }
        let mut citizen = class(6);
        citizen.fits = [false, true, false, true];
        assert_eq!(of_class(&citizen, 1), CITIZEN | FITS_HELICOPTER | FITS_FORTRESS);
        citizen.fits = [true; 4];
        assert_eq!(
            of_class(&citizen, 1),
            CITIZEN | FITS_LAND | FITS_HELICOPTER | FITS_NAVAL | FITS_FORTRESS
        );
    }

    /// The kind bits are distinct single bits and fit sixteen.
    #[test]
    fn the_bits_are_distinct() {
        let bits = [
            CITIZEN,
            SOLDIER,
            PRIEST,
            RESOURCE,
            BUILDING,
            PATH_POINT,
            FISHER,
            HELICOPTER_TRANSPORT,
            LAND_TRANSPORT,
            NAVAL_TRANSPORT,
            FITS_HELICOPTER,
            FITS_LAND,
            FITS_NAVAL,
            FITS_FORTRESS,
            FORTRESS,
            SHORT_SIGHTED,
        ];
        let mut all = 0u32;
        for bit in bits {
            assert_eq!(bit.count_ones(), 1);
            assert_eq!(all & bit, 0, "no bit twice");
            all |= bit;
        }
        assert_eq!(all, 0xffff, "all sixteen bits are used");
    }

    /// Every transport boards only its own passengers: the four pairs, crossed, give exactly
    /// the four true answers, and an empty selection or target boards nothing.
    #[test]
    fn each_transport_takes_only_its_passengers() {
        let holders = [HELICOPTER_TRANSPORT, LAND_TRANSPORT, NAVAL_TRANSPORT, FORTRESS];
        let fits = [FITS_HELICOPTER, FITS_LAND, FITS_NAVAL, FITS_FORTRESS];
        for (h, holder) in holders.iter().enumerate() {
            for (f, fit) in fits.iter().enumerate() {
                assert_eq!(boards(*fit, *holder), h == f, "holder {h} passenger {f}");
            }
        }
        assert!(!boards(0, LAND_TRANSPORT));
        assert!(!boards(FITS_LAND, 0));
        assert!(boards(FITS_LAND | FITS_NAVAL, NAVAL_TRANSPORT | BUILDING));
    }

    /// Each barred object and each barred class is no mouse target; each of the picker's
    /// bars (class 0, the path point) keeps a unit off its list, and a citizen is both.
    #[test]
    fn every_bar_bars() {
        for object in [0xb6, 0x104, 0x148, 0x16e, 0x1dc, 0x1dd, 0x294] {
            assert!(!targetable(&class(5), object), "object {object}");
        }
        for unit_class in [9, 11, 12, 20] {
            assert!(!targetable(&class(unit_class), 1), "class {unit_class}");
            assert!(!pickable(&class(unit_class), 1), "class {unit_class}");
        }
        assert!(targetable(&class(0), 0xdf), "the path point is a target but not pickable");
        assert!(!pickable(&class(0), 0xdf));
        assert!(pickable(&class(1), 5), "a resource is pickable");
        assert!(targetable(&class(6), 1) && pickable(&class(6), 1));
    }
}

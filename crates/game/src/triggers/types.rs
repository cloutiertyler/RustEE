//! Which classes a trigger object takes: its unit type and its type filter
//! (`EESMObject::UnitQualifies` 005b58a3), and the class a filter draws when an effect needs
//! one class (`EESMObject::PickUnitClass` 005b636a; `notes/triggers.md` 5.1).
//!
//! A type filter (`+0x2c`) is 0 for any class, 1 to 14 for a class of epoch `filter − 1`
//! (`class+0x508`), 15 to 71 for one of family `filter − 15` (`class+0x4c4`), 72 to 112 for one
//! of unit kind `filter − 72` (`class+0x4cc`), and 113 on for one in unit set `filter − 113`
//! (`dbunitset`, through `FamilySetContains_0052bfa4`); a set past the table holds nothing.

use super::Object;
use crate::classes::Class;
use crate::world::World;

/// The unit classes (`class+0x4b4`) no object ever takes and no filter draws.
pub(super) const NEVER_TAKEN: [i32; 4] = [9, 11, 12, 20];

/// The unit set `UnitQualifies` refuses (`0x79`). The original passes the class's unit class
/// (`class+0x4b4`), not its id, as the object tested against the set (005b5916 pushes `eax`,
/// just loaded from `+0x4b4`), so the class whose id equals that unit class is what is asked.
const REFUSED_SET: i32 = 0x79;

/// The first filter of each kind, and the epochs' count.
const FAMILY_FIRST: u32 = 15;
const KIND_FIRST: u32 = 72;
const SET_FIRST: u32 = 113;

const _: () = assert!(FAMILY_FIRST == 1 + 14, "fourteen epochs before the families");
const _: () = assert!(KIND_FIRST < SET_FIRST, "kinds before the sets");

/// Whether the object takes class `class` (`EESMObject::UnitQualifies` 005b58a3): its unit
/// type, or with none a class the editor lists (`class+0x5f8`); then not of a never-taken unit
/// class, not refused by unit set 0x79 (asked as above), and matching the type filter.
pub(super) fn qualifies(world: &World<'_>, object: &Object, class: u16) -> bool {
    let Some(kind) = world.rules.classes.get(usize::from(class)).filter(|c| c.present) else {
        return false;
    };
    let typed = if object.unit_type == 0 {
        kind.editor_listed
    } else {
        object.unit_type == u32::from(class)
    };
    if !typed || NEVER_TAKEN.contains(&kind.unit_class) {
        return false;
    }
    let refused = u16::try_from(kind.unit_class).is_ok_and(|asked| refused_by_set(world, asked));
    let taken = !refused && filter_matches(world, object.type_filter, class);
    assert!(!taken || kind.present, "only a class in use is taken");
    assert!(!taken || !NEVER_TAKEN.contains(&kind.unit_class));
    taken
}

/// Whether unit set 0x79 holds `asked` (`UnitSetContains_004a7618`).
fn refused_by_set(world: &World<'_>, asked: u16) -> bool {
    usize::from(asked) < crate::classes::CLASS_COUNT_MAX
        && world.rules.catalog.in_set(REFUSED_SET, asked)
}

/// Whether class `class` matches type filter `filter` (the filter's half of 005b58a3 and of
/// 005b636a's loop, which share it).
pub(super) fn filter_matches(world: &World<'_>, filter: u32, class: u16) -> bool {
    let kind = &world.rules.classes[usize::from(class)];
    let signed = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
    let matches = match filter {
        0 => true,
        1..FAMILY_FIRST => class_epoch(world, kind).checked_add(1) == Some(signed(filter)),
        FAMILY_FIRST..KIND_FIRST => signed(filter - FAMILY_FIRST) == kind.family,
        KIND_FIRST..SET_FIRST => signed(filter - KIND_FIRST) == kind.unit_kind,
        set => {
            let set = signed(set - SET_FIRST);
            usize::from(class) < crate::classes::CLASS_COUNT_MAX
                && world.rules.catalog.in_set(set, class)
        }
    };
    assert!(filter != 0 || matches, "no filter takes every class");
    assert!(usize::from(class) < world.rules.classes.len());
    matches
}

/// A class's epoch (`class+0x508`, set by `EEUnitClass::EEUnitClass` 0061c35b): its tech's
/// epoch when `FUN_004019a1` finds the tech (an epoch's id is the epoch, any other tech's is
/// `id / 1000 − 1`, as the tech loader 005bec77 derives it), else the record's own epoch.
pub(super) fn class_epoch(world: &World<'_>, kind: &Class) -> i32 {
    let id = kind.tech_id;
    let epoch = if (0..=13).contains(&id) { id } else { id / 1000 - 1 };
    let found = (0..14).contains(&epoch) && crate::techs::find(world.rules.techs, id).is_some();
    let class_epoch = if found { epoch } else { kind.record_epoch };
    assert!(!found || (0..14).contains(&class_epoch), "a tech's epoch is one of the fourteen");
    assert!(found || class_epoch == kind.record_epoch);
    class_epoch
}

/// The classes a type filter admits for a draw (005b636a's loop): every class in use, not of a
/// never-taken unit class, matching the filter, in id order. `PickUnitClass` asks neither the
/// editor's listing nor the refused set.
pub(super) fn admitted(world: &World<'_>, filter: u32, class: u16) -> bool {
    let kind = &world.rules.classes[usize::from(class)];
    let admitted = kind.present
        && !NEVER_TAKEN.contains(&kind.unit_class)
        && filter_matches(world, filter, class);
    assert!(!admitted || kind.present);
    assert!(!admitted || filter_matches(world, filter, class));
    admitted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// A fixture of six classes: 1 a listed epoch-3 (tech 4001) family-2 kind-5 land unit, 2 an
    /// unlisted one, 3 a class of the never-taken unit class 11, 4 a listed class whose tech is
    /// missing (its record's epoch 6 counts), 5 a listed class of unit class 5, which unit set
    /// 0x79 holds as an object id. Set 0 holds classes 1 and 4.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::new();
        let listed = |tech_id, record_epoch, unit_class| Class {
            present: true,
            editor_listed: true,
            tech_id,
            record_epoch,
            family: 2,
            unit_kind: 5,
            unit_class,
            ..Class::default()
        };
        fixture.classes = std::vec![
            Class::default(),
            listed(4001, 9, 0),
            Class { editor_listed: false, ..listed(4001, 9, 0) },
            listed(4001, 9, 11),
            listed(77_777, 6, 0),
            listed(4001, 9, 5),
        ];
        fixture.techs = std::vec![crate::techs::Tech { id: 4001, ..crate::techs::Tech::default() }];
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 0x7a];
        sets[0][0] = 1 << 1 | 1 << 4;
        sets[0x79][0] = 1 << 5;
        fixture.sets = sets;
        fixture
    }

    extern crate std;

    /// Each filter range reads its own field (`UnitQualifies` 005b5932..005b5986): epoch + 1,
    /// family + 15, unit kind + 72, unit set + 113; the class epoch comes from the tech's id
    /// when the tech tree has it and from the record otherwise.
    #[test]
    fn filters_read_epoch_family_kind_and_set() {
        let mut fixture = fixture();
        let world = fixture.world(1);
        assert_eq!(class_epoch(&world, &world.rules.classes[1]), 3, "4001 / 1000 − 1");
        assert_eq!(class_epoch(&world, &world.rules.classes[4]), 6, "the record's epoch");
        for (filter, one, four) in [
            (0, true, true),
            (4, true, false),
            (7, false, true),
            (15 + 2, true, true),
            (15 + 3, false, false),
            (72 + 5, true, true),
            (113, true, true),
            (114, false, false),
            (113 + 500, false, false),
        ] {
            assert_eq!(filter_matches(&world, filter, 1), one, "filter {filter}, class 1");
            assert_eq!(filter_matches(&world, filter, 4), four, "filter {filter}, class 4");
        }
    }

    /// With no unit type only listed classes qualify; never-taken unit classes and a class
    /// whose unit class set 0x79 holds (as an object id) never do; a unit type takes its class
    /// even unlisted, still through the filter.
    #[test]
    fn objects_take_listed_classes_of_their_type() {
        let mut fixture = fixture();
        let world = fixture.world(1);
        let any = Object::default();
        let taken: std::vec::Vec<u16> = (0..6).filter(|c| qualifies(&world, &any, *c)).collect();
        assert_eq!(taken, [1, 4], "listed, not never-taken, not refused by unit class");
        let typed = Object { unit_type: 2, ..Object::default() };
        assert!(qualifies(&world, &typed, 2), "a unit type need not be listed");
        assert!(!qualifies(&world, &typed, 1), "only its own class");
        let filtered = Object { unit_type: 2, type_filter: 7, ..Object::default() };
        assert!(!qualifies(&world, &filtered, 2), "the filter still applies");
    }

    /// The draw's candidates skip only absent and never-taken classes (005b636a's loop asks
    /// neither the listing nor set 0x79), so unlisted class 2 and class 5 are admitted.
    #[test]
    fn draws_admit_unlisted_classes() {
        let mut fixture = fixture();
        let world = fixture.world(1);
        let drawn: std::vec::Vec<u16> = (0..6).filter(|c| admitted(&world, 0, *c)).collect();
        assert_eq!(drawn, [1, 2, 4, 5]);
        let epoch: std::vec::Vec<u16> = (0..6).filter(|c| admitted(&world, 4, *c)).collect();
        assert_eq!(epoch, [1, 2, 5], "epoch 3's classes");
    }
}

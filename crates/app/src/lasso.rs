//! The original's rules for selecting with the mouse (`notes/interface.md` 7.1): what a click
//! sends by its modifiers (`EEAMouseClick::SelectAtMouse` 00403c1e), which units a box or a
//! double click picks (`CollectUnitsInFrustum_0050e5ba` through `EEUnitPicker::PickUnits`
//! 0050f589), the 63 of them the selection message carries (`FUN_004bd15a`) and what its
//! `Execute` does with them (0x4e `EEPlayer::SelectUnits_0055b3fb`, 0x4f
//! `AddUnitsToSelection_00554887`). The key state is the engine's (`ISKeyboard`'s `+0x28`, from
//! `ISKeyboard::ComputeModifierState`): bit 0 Shift, bit 1 Control, bit 2 Alt.

use game::world::World;

/// The most ids one selection message carries (`lockstep::original_selection`).
const PACKED_IDS_MAX: usize = lockstep::original_selection::PACKED_IDS_MAX as usize;

/// What a box or a double click does with the units it picks (`QueueSelectUnitsMessage_0040337d`,
/// which tests Control first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// No Shift or Control: the units become the selection (`EEMSelectUnits`, 0x4e).
    Select,
    /// Shift: the units the selection lacks join it (`EEMAddUnitsToSelectedGroup`, 0x4f).
    Add,
    /// Control: each unit picked goes in or out (`EEMAddAndRemoveUnitsFromSelectedGroup`, 0x50,
    /// whose `Execute` 004b2ee6 Ghidra did not decompile; read from its disassembly, [`apply`]).
    Toggle,
}

impl Rule {
    /// The rule the modifiers held give.
    pub fn of(shift: bool, control: bool) -> Rule {
        let rule = if control {
            Rule::Toggle
        } else if shift {
            Rule::Add
        } else {
            Rule::Select
        };
        assert!(rule != Rule::Toggle || control, "Control toggles");
        assert!(rule != Rule::Add || shift, "Shift adds");
        rule
    }
}

/// A click on `picked` (`SelectAtMouse` 00403c1e): with Shift it joins the selection, never
/// leaving it (`EEMAlwaysAddUnitToSelectedGroup`, 0x76); with Control it goes in or out
/// (`EEMAddUnitToSelectedGroup`, 0x49, whose `Execute` 004b3395 removes a member); alone it
/// becomes the selection (`EEMSelectUnit`, 0x48). A click on nothing empties the selection
/// (`EEMUnselectAllUnits`, 0x4b) only with no modifier held.
pub fn click(selected: &mut Vec<u32>, picked: Option<u32>, shift: bool, control: bool) {
    let before = selected.len();
    match picked {
        None if !shift && !control => selected.clear(),
        None => {}
        Some(id) if shift => {
            if !selected.contains(&id) && selected.len() < crate::select::SELECTED_MAX {
                selected.push(id);
            }
        }
        Some(id) if control => {
            if let Some(at) = selected.iter().position(|s| *s == id) {
                selected.remove(at);
            } else if selected.len() < crate::select::SELECTED_MAX {
                selected.push(id);
            }
        }
        Some(id) => {
            selected.clear();
            selected.push(id);
        }
    }
    assert!(!shift || selected.len() >= before, "Shift never takes a unit out");
    assert!(shift || control || selected.len() <= 1, "a plain click picks one at most");
    assert!(selected.len() <= crate::select::SELECTED_MAX, "a bounded selection");
}

/// Of the units a box or a double click found, in the picker's order, each with whether its
/// class is a building (class slot 21 **[likely]**): with no object asked for, the units that
/// are not buildings, or with none of those the first building alone; with an object asked for
/// (a double click), the others first and then the buildings
/// (`CollectUnitsInFrustum_0050e5ba`'s two lists).
pub fn picks(found: &[(u32, bool)], object_asked: bool) -> Vec<u32> {
    let others = found.iter().filter(|(_, building)| !building).map(|(id, _)| *id);
    let mut buildings = found.iter().filter(|(_, building)| *building).map(|(id, _)| *id);
    let picked: Vec<u32> = if object_asked {
        others.chain(buildings).collect()
    } else {
        let others: Vec<u32> = others.collect();
        if others.is_empty() { buildings.next().into_iter().collect() } else { others }
    };
    assert!(picked.len() <= found.len(), "a pick from what was found");
    assert!(found.is_empty() || !picked.is_empty(), "something from something");
    picked
}

/// The units the message carries of `picked`, in the order the receiver adds them
/// (`FUN_004bd15a`): grouped by the ids' middle sixteen bits in ascending order, each group in
/// pick order, and 63 in all at most.
pub fn carried(picked: &[u32]) -> Vec<u32> {
    let middle = |id: &u32| (id >> 8) & 0xffff;
    let mut ordered = picked.to_vec();
    // A stable sort, as the writer's map keeps each key's ids in insertion order.
    ordered.sort_by_key(middle);
    ordered.truncate(PACKED_IDS_MAX);
    assert!(ordered.len() <= PACKED_IDS_MAX, "63 ids at most");
    assert!(ordered.windows(2).all(|w| middle(&w[0]) <= middle(&w[1])), "by middle bits");
    ordered
}

/// The selection after the message for `carried` under `rule` runs: only units it may take
/// count (their construction finished, `+0x340`; never the path point, object 223), and 0x4e
/// empties the selection first.
///
/// Control's message (0x50, `Execute` 004b2ee6 through `EEPlayer::SelectUnitsByIds_00554640`)
/// tests each unit the other way round: one not selected, finished and not the path point goes
/// in, and every other unit found goes out (the group's slot 10, `+0x28`), so an unfinished
/// member leaves. The viewed unit is cleared first (`SetViewedUnit(0, 1)`), as the caller's
/// release already does.
pub fn apply(world: &World<'_>, selected: &mut Vec<u32>, rule: Rule, carried: &[u32]) {
    let found = |id: u32| world.unit(id).map(|u| !u.foundation && u.class != 0xdf);
    applied(selected, rule, carried, found);
}

/// [`apply`] over `found`: for each id, whether a unit with it exists and, if so, whether the
/// message may take it.
fn applied(
    selected: &mut Vec<u32>,
    rule: Rule,
    carried: &[u32],
    found: impl Fn(u32) -> Option<bool>,
) {
    let takes = |id: &u32| found(*id) == Some(true);
    if rule == Rule::Toggle {
        for id in carried.iter().filter(|id| found(**id).is_some()) {
            let held = selected.iter().position(|s| s == id);
            match held {
                None if takes(id) && selected.len() < crate::select::SELECTED_MAX => {
                    selected.push(*id);
                }
                Some(at) => {
                    selected.remove(at);
                }
                None => {}
            }
        }
        assert!(selected.len() <= crate::select::SELECTED_MAX, "a bounded selection");
        assert!(carried.iter().all(|id| takes(id) || !selected.contains(id)), "taken only");
        return;
    }
    if rule == Rule::Select {
        selected.clear();
    }
    for id in carried.iter().filter(|id| takes(id)) {
        let held = selected.iter().position(|s| s == id);
        if held.is_none() && selected.len() < crate::select::SELECTED_MAX {
            selected.push(*id);
        }
    }
    assert!(selected.len() <= crate::select::SELECTED_MAX, "a bounded selection");
    assert!(rule != Rule::Select || selected.iter().all(|id| carried.contains(id)));
}

/// Whether a class of unit class `unit_class` is a building (the class's slot 21): the
/// building unit classes 2, 19, 24, 25 and 29 (`game::units::BUILDING_CLASSES`).
pub fn building(unit_class: i32) -> bool {
    let building = [2, 19, 24, 25, 29].contains(&unit_class);
    assert!(!building || unit_class >= 2, "never a resource or an ambient object");
    building
}

/// The objects a double click on a unit of `object` asks for (`EEUnitPicker::PickUnits`
/// 0050f589): objects 32 and 480 are taken together, 32's first.
pub fn objects_asked(object: u16) -> [Option<u16>; 2] {
    let asked = if object == 0x20 || object == 0x1e0 {
        [Some(0x20), Some(0x1e0)]
    } else {
        [Some(object), None]
    };
    assert!(asked[0].is_some(), "one object at least");
    asked
}

#[cfg(test)]
mod tests {
    use super::{Rule, applied, carried, click, objects_asked, picks};

    /// Control's box (0x50, `SelectUnitsByIds_00554640`): a finished unit not selected goes
    /// in, a member goes out even unfinished, an unfinished unit not selected and the path
    /// point stay out, and an id no unit has does nothing. Shift's box takes only finished
    /// units and keeps the members; a plain box starts again.
    #[test]
    fn controls_box_takes_unfinished_members_out() {
        // 1 to 3 finished, 4 unfinished, 5 the path point, 6 no unit.
        let found = |id: u32| match id {
            1..=3 => Some(true),
            4 | 5 => Some(false),
            _ => None,
        };
        let mut selected = vec![1, 4];
        applied(&mut selected, Rule::Toggle, &[1, 2, 4, 5, 6], found);
        assert_eq!(selected, [2], "1 and unfinished 4 out, 2 in, 5 and 6 nothing");
        let mut selected = vec![1, 4];
        applied(&mut selected, Rule::Add, &[2, 4, 5], found);
        assert_eq!(selected, [1, 4, 2], "Shift adds the finished and keeps the members");
        applied(&mut selected, Rule::Select, &[3, 4], found);
        assert_eq!(selected, [3], "a plain box: the finished picks alone");
    }

    /// `SelectAtMouse`'s branches: alone a click selects the unit, Shift adds it and never
    /// takes it out, Control toggles it, and a click on nothing empties the selection only with
    /// no modifier.
    #[test]
    fn clicks_follow_the_key_state() {
        let mut selected = vec![1, 2];
        click(&mut selected, Some(3), false, false);
        assert_eq!(selected, [3]);
        click(&mut selected, Some(4), true, false);
        click(&mut selected, Some(4), true, false);
        assert_eq!(selected, [3, 4], "Shift adds once and keeps it");
        click(&mut selected, Some(3), false, true);
        assert_eq!(selected, [4], "Control takes a member out");
        click(&mut selected, Some(5), false, true);
        assert_eq!(selected, [4, 5], "and puts another in");
        click(&mut selected, None, true, false);
        assert_eq!(selected, [4, 5], "Shift on nothing leaves it");
        click(&mut selected, None, false, false);
        assert!(selected.is_empty(), "a bare click on nothing empties it");
    }

    /// The modifiers' rules test Control first (`QueueSelectUnitsMessage_0040337d`).
    #[test]
    fn control_comes_before_shift() {
        assert_eq!(Rule::of(false, false), Rule::Select);
        assert_eq!(Rule::of(true, false), Rule::Add);
        assert_eq!(Rule::of(true, true), Rule::Toggle);
    }

    /// A box keeps the units that are not buildings, or one building when it holds nothing
    /// else; a double click keeps both lists, the others first.
    #[test]
    fn boxes_prefer_units_and_take_one_building() {
        let mixed = [(1, true), (2, false), (3, true), (4, false)];
        assert_eq!(picks(&mixed, false), [2, 4]);
        assert_eq!(picks(&[(5, true), (6, true)], false), [5], "the first building alone");
        assert_eq!(picks(&mixed, true), [2, 4, 1, 3], "a double click takes them all");
        assert!(picks(&[], false).is_empty());
    }

    /// The message carries 63 ids, grouped by their middle bits in ascending order, each group
    /// in pick order.
    #[test]
    fn the_message_carries_63_by_middle_bits() {
        let ids = [0x0100_0201, 0x0100_0105, 0x0100_0202, 0x0100_0101];
        assert_eq!(carried(&ids), [0x0100_0105, 0x0100_0101, 0x0100_0201, 0x0100_0202]);
        let many: Vec<u32> = (0..100).collect();
        assert_eq!(carried(&many), (0..63).collect::<Vec<u32>>(), "the first 63");
    }

    /// Objects 32 and 480 go together.
    #[test]
    fn paired_objects() {
        assert_eq!(objects_asked(0x1e0), [Some(0x20), Some(0x1e0)]);
        assert_eq!(objects_asked(5), [Some(5), None]);
    }

    /// The selection never grows past `SELECTED_MAX`: a Shift click or a Control click on a
    /// unit with the selection full leaves it as it was (`SelectAtMouse` 00403c1e through the
    /// group's bound), though Control may still take a member out.
    #[test]
    fn a_full_selection_takes_no_more() {
        let full: Vec<u32> = (0..u32::try_from(crate::select::SELECTED_MAX).unwrap()).collect();
        let mut selected = full.clone();
        click(&mut selected, Some(10_000), true, false);
        assert_eq!(selected, full, "Shift on a full selection");
        click(&mut selected, Some(10_000), false, true);
        assert_eq!(selected, full, "Control on a full selection");
        click(&mut selected, Some(3), false, true);
        assert_eq!(selected.len(), full.len() - 1, "Control still takes one out");
        assert!(!selected.contains(&3));
    }

    /// A click on a unit already alone in the selection keeps it alone (`EEMSelectUnit`, 0x48),
    /// and Control on the only member empties the selection.
    #[test]
    fn a_plain_click_on_the_member_keeps_it_alone() {
        let mut selected = vec![7];
        click(&mut selected, Some(7), false, false);
        assert_eq!(selected, [7]);
        click(&mut selected, Some(7), false, true);
        assert!(selected.is_empty(), "Control took it out");
        click(&mut selected, None, false, true);
        assert!(selected.is_empty(), "Control on nothing leaves it");
    }

    /// The building unit classes are 2, 19, 24, 25 and 29 and no others
    /// (`game::units::BUILDING_CLASSES`).
    #[test]
    fn buildings_are_five_unit_classes() {
        let buildings: Vec<i32> = (0..40).filter(|c| super::building(*c)).collect();
        assert_eq!(buildings, [2, 19, 24, 25, 29]);
    }

    /// The pick lists keep the picker's order inside each list, and a lone building box with
    /// buildings only takes the first, while a double click on only buildings takes them all.
    #[test]
    fn picks_keep_the_pickers_order() {
        let found = [(9, false), (4, false), (7, false)];
        assert_eq!(picks(&found, false), [9, 4, 7], "not sorted by id");
        assert_eq!(picks(&[(2, true), (1, true)], true), [2, 1]);
        assert_eq!(picks(&[(2, true), (1, true)], false), [2], "the first building alone");
    }

    /// The carried list is bounded at 63 whatever order, keeps a group's pick order when the
    /// middle bits are equal (the stable sort), and 63 exactly is not cut.
    #[test]
    fn the_message_cut_is_at_63_and_stable() {
        let same: Vec<u32> = (0..63).rev().collect();
        assert_eq!(carried(&same), same, "ids with one middle value keep their order");
        let sixty_four: Vec<u32> = (0..64).map(|i| i + 0x100).collect();
        let sent = carried(&sixty_four);
        assert_eq!(sent.len(), 63);
        assert_eq!(sent[..], sixty_four[..63]);
        assert!(carried(&[]).is_empty());
    }

    /// Shift's box over a full selection adds nothing, and an id already held is not added
    /// twice (`AddUnitsToSelection_00554887`).
    #[test]
    fn add_skips_members_and_respects_the_bound() {
        let found = |_: u32| Some(true);
        let mut selected = vec![1, 2];
        applied(&mut selected, Rule::Add, &[2, 3, 3], found);
        assert_eq!(selected, [1, 2, 3], "no duplicate");
        let mut full: Vec<u32> = (0..u32::try_from(crate::select::SELECTED_MAX).unwrap()).collect();
        applied(&mut full, Rule::Add, &[u32::MAX], found);
        assert_eq!(full.len(), crate::select::SELECTED_MAX);
        assert!(!full.contains(&u32::MAX));
    }

    /// Objects 32 and 480 pair in either direction, 32 first; the rest ask for themselves.
    #[test]
    fn the_pair_is_the_same_from_either_end() {
        assert_eq!(objects_asked(0x20), objects_asked(0x1e0));
        assert_eq!(objects_asked(0x21), [Some(0x21), None]);
    }
}

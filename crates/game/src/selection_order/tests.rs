#![allow(clippy::cast_possible_truncation, reason = "test counts and seeds are small")]
extern crate std;
use super::*;
use crate::classes::Class;
use crate::command::{Action, Command};
use crate::world::tests::Fixture;
use std::vec::Vec;

/// Adds two copies of class 1 to `fixture`: a longer-ranged one and a smaller one. Returns
/// the classes' count.
fn add_classes(fixture: &mut Fixture) -> usize {
    let base = fixture.classes[1];
    fixture.classes.push(Class { range: 4.0, ..base });
    fixture.classes.push(Class { model_scale: 0.25, ..base });
    let count = fixture.classes.len();
    assert!(count >= 4, "the copies added");
    count
}

/// Spawns four units of player 1 into `world`: `a` and `b` of class 1, `c` of the
/// longer-ranged copy, `d` of the smaller ([`add_classes`]); `a` wounded to 5 of its 50.
fn spawn_four(world: &mut World<'_>, classes: usize) -> [u32; 4] {
    let (ranged, small) =
        (u16::try_from(classes - 2).unwrap(), u16::try_from(classes - 1).unwrap());
    let a = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
    let b = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
    let c = world.spawn(1, ranged, 6.5, 4.5, None).unwrap();
    let d = world.spawn(1, small, 7.5, 4.5, None).unwrap();
    set_hit_points(world, a, 5);
    [a, b, c, d]
}

fn set_hit_points(world: &mut World<'_>, id: u32, hit_points: u32) {
    let index = world.index_of(id).unwrap();
    world.unit_mut(index).hit_points = hit_points;
}

/// Submits `actions` from player 1 at the current tick and steps once.
fn run(world: &mut World<'_>, actions: &[Action]) {
    let tick = world.tick();
    for (sequence, action) in (0u32..).zip(actions) {
        world.submit(Command { tick, player: 1, sequence, action: *action }).unwrap();
    }
    world.step();
}

/// `FUN_005f91bc`: of one class the healthy (ratio above 0.1) first, then by id; of two, the
/// shorter range first, then the smaller scale, or for a melee class the stronger attack, then
/// the lower object id. A move reads its leader, the selection's first, before the sort.
#[test]
fn the_selection_sorts_by_class_health_and_id() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, c, d] = spawn_four(&mut world, classes);
    for id in [c, a, d, b] {
        world.selection_add(1, id);
    }
    assert!(world.moves.selected.dirty[1], "units joined");
    let mut out = [0u32; MEMBERS_MAX];
    let (count, leader) = world.selection_order(1, &[c, a, d, b], &mut out);
    assert_eq!(leader, Some(c), "the first before the sort");
    assert_eq!(out[..count], [d, b, a, c], "scale, health and id, then range");
    assert!(!world.moves.selected.dirty[1], "the flag cleared");
    // With no unit added, the order stays, though `a` healed.
    set_hit_points(&mut world, a, 50);
    let (count, leader) = world.selection_order(1, &[d, b, a, c], &mut out);
    assert_eq!((&out[..count], leader), (&[d, b, a, c][..], Some(d)), "the kept order");
}

/// A unit that dies stays selected while it is dying (`+0x2b` is clear only once it is
/// deleted, 005f960d): it still leads, and a message may select it anew. Deleted where it stood
/// it keeps its tile (`+0x14`), so the sweep leaves it, though no message can select it again;
/// deleted off the map it goes.
#[test]
fn a_body_leads_the_selection_and_stays_when_deleted_on_its_tile() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, ..] = spawn_four(&mut world, classes);
    run(&mut world, &[Action::Select { unit: a }, Action::Select { unit: b }]);
    let body = world.index_of(a).unwrap();
    let unit = world.unit_mut(body);
    (unit.hit_points, unit.alive) = (0, false);
    world.sweep_selections();
    assert_eq!(world.selection_leader(1), Some(a), "the body leads");
    world.order_select(1, a, false);
    assert_eq!(world.selection_leader(1), Some(b), "taken out");
    world.order_select(1, a, true);
    assert_eq!(world.moves.selected.of(1), [b, a], "and selected again");
    world.unit_mut(body).deleted = true;
    world.sweep_selections();
    assert_eq!(world.moves.selected.of(1), [b, a], "deleted on its tile, it stays");
    world.order_select(1, b, false);
    assert_eq!(world.selection_leader(1), Some(a), "and leads");
    world.order_select(1, a, false);
    world.order_select(1, a, true);
    assert_eq!(world.selection_leader(1), None, "no message selects it again");
    world.order_select(1, b, true);
    let other = world.index_of(b).unwrap();
    let unit = world.unit_mut(other);
    (unit.hit_points, unit.alive, unit.held, unit.deleted) = (0, false, true, true);
    world.sweep_selections();
    assert!(world.moves.selected.of(1).is_empty(), "deleted off the map, it leaves");
}

/// A body leaves its owner's selection as it enters UnitRotting (0061b25e), not before, whether
/// its own script takes it there or the chain's; so a load its player then orders, with nothing
/// else selected, does nothing (004b94d0), as NeoEE left the unit on its way in mixed game 5002
/// at tick 11,207. A message may still select the rotting body.
#[test]
fn a_rotting_body_leaves_the_selection() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, ..] = spawn_four(&mut world, classes);
    run(&mut world, &[Action::Select { unit: a }, Action::Select { unit: b }]);
    let body = world.index_of(a).unwrap();
    let unit = world.unit_mut(body);
    (unit.hit_points, unit.alive, unit.corpse) = (0, false, crate::death::BODY);
    world.enter_death(body, crate::death::DYING);
    world.enter_death(body, crate::death::RESOURCES_ROTTING);
    assert_eq!(world.selection_leader(1), Some(a), "it leads while it dies");
    world.enter_death(body, crate::death::UNIT_ROTTING);
    assert_eq!(world.moves.selected.of(1), [b], "gone as it rots");
    world.order_select(1, b, false);
    assert_eq!(world.selection_leader(1), None, "nobody leads, so no load runs");
    world.order_select(1, a, true);
    assert_eq!(world.selection_leader(1), Some(a), "a message takes a rotting body");
}

/// The subset case, as the original's messages give it: select units (0x4e) of four, a move
/// (sorted), then select units of two of them (0x4e again), which the decoder gives as every
/// old unit's removal and the two adds. The adds set the flag (`EESelectedGroup::AddUnit`
/// 005f9329), so the next move sorts them afresh, with `a` healed meanwhile: `a` before `b`.
/// Taking a unit out (0x4a) leaves the flag clear and the order as it was.
#[test]
fn a_selection_replaced_by_part_of_itself_sorts_again() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, c, d] = spawn_four(&mut world, classes);
    let selects = [c, a, d, b].map(|unit| Action::Select { unit });
    run(&mut world, &selects);
    assert_eq!(world.moves.selected.of(1), [c, a, d, b], "in the order added");
    let mut out = [0u32; MEMBERS_MAX];
    let (count, _) = world.selection_order(1, &[c, a, d, b], &mut out);
    assert_eq!(out[..count], [d, b, a, c], "sorted, `a` wounded");
    set_hit_points(&mut world, a, 50);
    // 0x4e of `b` and `a`: the old four out, then the two in.
    let mut replace = [c, a, d, b].map(|unit| Action::Unselect { unit }).to_vec();
    replace.extend([b, a].map(|unit| Action::Select { unit }));
    run(&mut world, &replace);
    assert_eq!(world.moves.selected.of(1), [b, a], "the packed order");
    assert!(world.moves.selected.dirty[1], "an add sets the flag");
    let (count, leader) = world.selection_order(1, &[b, a], &mut out);
    assert_eq!((&out[..count], leader), (&[a, b][..], Some(b)), "sorted afresh");
    // Add `c` and `d` back, sort; take `b` out and wound `a`: the order stays.
    run(&mut world, &[Action::Select { unit: c }, Action::Select { unit: d }]);
    let (count, _) = world.selection_order(1, &[a, b, c, d], &mut out);
    assert_eq!(out[..count], [d, a, b, c], "sorted, `a` healed");
    run(&mut world, &[Action::Unselect { unit: b }]);
    set_hit_points(&mut world, a, 5);
    assert!(!world.moves.selected.dirty[1], "a removal leaves the flag");
    let (count, _) = world.selection_order(1, &[d, a, c], &mut out);
    assert_eq!(out[..count], [d, a, c], "not sorted again");
}

/// Create group (0x83, `SaveSelectionAsGroup_005f9097`) sorts the selection when a unit was
/// added since its last sort, and the group takes its units in that order: the world's own
/// when it has them sorted (though `a` healed since), else sorted afresh.
#[test]
fn a_saved_group_takes_the_selection_sorted() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, c, d] = spawn_four(&mut world, classes);
    let selects = [c, a, d, b].map(|unit| Action::Select { unit });
    run(&mut world, &selects);
    let mut units = [c, a, d, b];
    world.saved_group_order(1, &mut units);
    assert_eq!(units, [d, b, a, c], "sorted for the group");
    assert!(world.moves.selected.dirty[1], "the world sorts at the message");
    run(&mut world, &[Action::GroupFormation { message: 0x83, value: 2 }]);
    assert_eq!(world.moves.selected.of(1), [d, b, a, c], "sorted");
    assert!(!world.moves.selected.dirty[1], "the flag cleared");
    set_hit_points(&mut world, a, 50);
    let mut units = [a, b, c, d];
    world.saved_group_order(1, &mut units);
    assert_eq!(units, [d, b, a, c], "the world's order, not sorted again");
    let mut part = [b, a];
    world.saved_group_order(1, &mut part);
    assert_eq!(part, [a, b], "other units, sorted as they are");
}

/// An order other than the move sorts only past its `Execute`'s tests: gather (004b6cbe)
/// needs a target with a resource left, so a gather at an exhausted one leaves the flag set
/// for the move after; one at a live target sorts and clears it.
#[test]
fn a_gather_sorts_only_at_a_resource_left() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, c, d] = spawn_four(&mut world, classes);
    let tree = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
    let index = world.index_of(tree).unwrap();
    world.unit_mut(index).amount = 0;
    let selects = [c, a, d, b].map(|unit| Action::Select { unit });
    run(&mut world, &selects);
    run(&mut world, &[Action::SortSelection { order: 0x51, target: tree }]);
    assert!(world.moves.selected.dirty[1], "an exhausted target sorts nothing");
    assert_eq!(world.moves.selected.of(1), [c, a, d, b], "as added");
    world.unit_mut(index).amount = 100;
    run(&mut world, &[Action::SortSelection { order: 0x51, target: tree }]);
    assert!(!world.moves.selected.dirty[1], "sorted");
    assert_eq!(world.moves.selected.of(1), [d, b, a, c], "the comparator's order");
    // A build sorts with nothing more than a leader; nothing was added, so nothing moves.
    set_hit_points(&mut world, a, 50);
    run(&mut world, &[Action::SortSelection { order: 0x56, target: u32::MAX }]);
    assert_eq!(world.moves.selected.of(1), [d, b, a, c], "clean, not sorted");
}

/// The upkeep's sweep (005f960d) drops a deleted unit; the rest keep their order and the flag.
/// Another player's unit never joins.
#[test]
fn the_upkeep_sweeps_the_selection() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, c, d] = spawn_four(&mut world, classes);
    for id in [a, b, c, d] {
        world.selection_add(1, id);
    }
    // Another player's unit never joins.
    let other = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
    world.selection_add(1, other);
    assert_eq!(world.moves.selected.of(1), [a, b, c, d], "only the player's own");
    let index = world.index_of(b).unwrap();
    world.unit_mut(index).held = true;
    world.unit_mut(index).deleted = true;
    world.sweep_selections();
    assert_eq!(world.moves.selected.of(1), [a, c, d], "the one deleted off the map left");
    assert!(world.moves.selected.dirty[1], "the flag stays");
}

/// `RemoveInvalidUnits` (005f960d) keeps a member whose `+0x2b` is 1, wherever it is (005f9625
/// jumps past the other tests), and a unit aboard keeps `+0x2b`. So one that boards leaves the
/// selection as it is taken off the map (`TakeUnitOffMap_005ef8a8`), and an order's list that
/// still names it does not bring it back; but one selected aboard stays through the sweeps, and
/// the next order on the selection reaches it (landing game s4, tick 16,905: NeoEE draws for an
/// attack by nine soldiers aboard, selected there 350 ticks before).
#[test]
fn a_unit_selected_aboard_stays_selected() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, ..] = spawn_four(&mut world, classes);
    run(&mut world, &[Action::Select { unit: a }, Action::Select { unit: b }]);
    let index = world.index_of(b).unwrap();
    world.take_off_map(index, (5.5, 5.5));
    assert_eq!(world.moves.selected.of(1), [a], "boarding unselects it");
    let mut out = [0u32; MEMBERS_MAX];
    let (count, _) = world.selection_listed(1, &[a, b], &mut out, false);
    assert_eq!(out[..count], [a], "a list that still names it does not");
    run(&mut world, &[Action::Select { unit: b }]);
    world.sweep_selections();
    assert_eq!(world.moves.selected.of(1), [a, b], "selected aboard, it stays");
    let (count, _) = world.selection_listed(1, &[a, b], &mut out, false);
    assert_eq!(out[..count], [a, b], "and the next order reaches it");
}

/// Three classes of one range: `a` fights hand to hand with attack 5 and scale 1, `b` and `c`
/// do not, with attacks 1 and 9 and scales 2 and 3. Two classes compare by scale when neither
/// fights hand to hand, else by attack (`FUN_005f91bc`), so `a` goes before `b` (the attack),
/// `b` before `c` (the scale) and `c` before `a` (the attack): no order of the three satisfies
/// all of them, and the library sort leaves what its steps leave (the sort reads only the
/// pairs it asks about). Returns the three units' ids.
fn cycle(fixture: &mut Fixture) -> [u16; 3] {
    let base = fixture.classes[1];
    let first = u16::try_from(fixture.classes.len()).unwrap();
    for (melee, attack, scale) in [(true, 5.0, 1.0), (false, 1.0, 2.0), (false, 9.0, 3.0)] {
        fixture.classes.push(Class { melee, attack, model_scale: scale, ..base });
    }
    [first, first + 1, first + 2]
}

/// With a cycle among three units the port's sort must not trip an assertion for any order
/// they were selected in, and leaves what `_Insertion_sort` leaves: each next element goes to
/// the front when it is before the first, else back past those it is before. Selected as
/// `a b c` the third is before the first (`c` before `a`), so the result is `c a b`; as
/// `c a b`, `b` is before `c`, the first, so it goes to the front: `b c a`.
#[test]
fn a_cycle_of_three_sorts_as_the_library_sorts_it() {
    for (picks, expected) in [
        ([0, 1, 2], [2, 0, 1]),
        ([1, 0, 2], [2, 0, 1]),
        ([2, 0, 1], [1, 2, 0]),
        ([0, 2, 1], [1, 2, 0]),
        ([1, 2, 0], [0, 1, 2]),
        ([2, 1, 0], [0, 1, 2]),
    ] {
        let mut fixture = Fixture::new();
        let classes = cycle(&mut fixture);
        let mut world = fixture.world(3);
        let mut at = 0.0f32;
        let ids = classes.map(|class| {
            at += 1.0;
            world.spawn(1, class, 3.5 + at, 6.5, None).unwrap()
        });
        let listed = picks.map(|at| ids[at]);
        for id in listed {
            world.selection_add(1, id);
        }
        let mut out = [0u32; MEMBERS_MAX];
        let (count, _) = world.selection_order(1, &listed, &mut out);
        assert_eq!(count, 3);
        assert_eq!(out[..3], expected.map(|at| ids[at]), "selected as {picks:?}");
    }
}

/// With every class of one kind (all hand to hand, or none) the comparator is a strict total
/// order over any units: irreflexive, one way only for two, transitive for three, and the
/// sort gives one result whatever order the selection was made in. Seeded classes of few
/// ranges, scales and attacks, so ties in the keys fall to the object ids, and seeded wounds.
#[test]
fn the_comparator_is_a_total_order_for_one_kind_of_class() {
    for (seed, melee) in [(1u64, false), (2, true), (3, false), (4, true)] {
        let mut rng = crate::seeded::Seeded::new(seed);
        let mut fixture = Fixture::new();
        let base = fixture.classes[1];
        let first = u16::try_from(fixture.classes.len()).unwrap();
        for _ in 0..4 {
            fixture.classes.push(Class {
                melee,
                range: rng.below(3) as f32,
                attack: rng.below(3) as f32,
                model_scale: 0.5 + rng.below(3) as f32,
                ..base
            });
        }
        let mut world = fixture.world(3);
        let ids: Vec<u32> = (0..9)
            .map(|n| {
                let class = first + u16::try_from(rng.below(4)).unwrap();
                world.spawn(1, class, 3.5 + (n % 5) as f32, 4.5 + (n / 5) as f32, None).unwrap()
            })
            .collect();
        for &id in &ids {
            set_hit_points(&mut world, id, 1 + rng.below(50));
        }
        for &a in &ids {
            assert!(!world.selection_before(a, a), "irreflexive");
            for &b in &ids {
                assert!(!(world.selection_before(a, b) && world.selection_before(b, a)));
                assert!(a == b || world.selection_before(a, b) || world.selection_before(b, a));
                for &c in &ids {
                    if world.selection_before(a, b) && world.selection_before(b, c) {
                        assert!(world.selection_before(a, c), "seed {seed}: transitive");
                    }
                }
            }
        }
        let mut results = Vec::new();
        for _ in 0..6 {
            let mut shuffled = ids.clone();
            for at in (1..shuffled.len()).rev() {
                shuffled.swap(at, rng.below(at as u32 + 1) as usize);
            }
            let mut world_ids = shuffled.clone();
            world.sort_selection(&mut world_ids);
            results.push(world_ids);
        }
        assert!(results.windows(2).all(|w| w[0] == w[1]), "seed {seed}: one order");
    }
}

/// The bare Delete key's delete (`EEMKillUnit` mode 0, `Execute` 004b7ed0) takes the group's
/// leader: the selection's first as kept, so after a sort the sorted first (`d`), not the first
/// selected (`c`); the others stay alive.
#[test]
fn the_bare_delete_takes_the_sorted_leader() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, c, d] = spawn_four(&mut world, classes);
    run(&mut world, &[c, a, d, b].map(|unit| Action::Select { unit }));
    let mut out = [0u32; MEMBERS_MAX];
    let (count, _) = world.selection_order(1, &[c, a, d, b], &mut out);
    assert_eq!(out[..count], [d, b, a, c], "sorted");
    assert_eq!(world.selection_leader(1), Some(d), "the sorted first leads");
    run(&mut world, &[Action::DeleteLeader]);
    for _ in 0..40 {
        world.step();
    }
    assert!(world.unit(d).is_none_or(|u| !u.alive), "the leader deleted");
    for id in [a, b, c] {
        assert!(world.unit(id).is_some_and(|u| u.alive), "the others stay");
    }
}

/// The selection forgets the saved group it came from when a unit joins it (005f9383), and at
/// any removal (005f9502): of a unit it holds, and of one it does not that boards or changes
/// hands (00559e80). Then another formation is the selection's alone (004b49bc), and the group
/// keeps its own. Emptying the selection forgets nothing, and neither does a select group.
#[test]
fn a_changed_selection_no_longer_comes_from_its_saved_group() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, c, d] = spawn_four(&mut world, classes);
    let formation = |world: &World<'_>| world.group_formations(1).0[1 + 2];
    let tell = |message: u8, value: u8| Action::GroupFormation { message, value };
    run(&mut world, &[Action::Select { unit: a }, Action::Select { unit: b }, tell(0x83, 2)]);
    assert_eq!(world.selection_group(1), 2, "it came from the group");
    run(&mut world, &[tell(0x78, 4)]);
    assert_eq!(formation(&world), 4, "the group takes the wedge too");
    run(&mut world, &[Action::Select { unit: a }]);
    assert_eq!(world.selection_group(1), 2, "a unit it holds does not join again");
    run(&mut world, &[Action::Select { unit: c }, tell(0x78, 1)]);
    assert_eq!(formation(&world), 4, "a unit joined: the group keeps its wedge");
    let still = tell(crate::formation_objects::STILL_FROM, 2);
    let recall = [tell(0x84, 2), Action::Select { unit: a }, Action::Select { unit: b }, still];
    run(&mut world, &recall);
    assert_eq!((world.selection(1), world.selection_group(1)), (&[a, b][..], 2), "recalled");
    world.clear_selection(1);
    assert_eq!(world.selection_group(1), 2, "emptied, it still comes from the group");
    run(&mut world, &recall);
    run(&mut world, &[Action::Unselect { unit: b }, tell(0x78, 2)]);
    assert_eq!(formation(&world), 4, "a unit left: the group keeps its wedge");
    run(&mut world, &recall);
    let index = world.index_of(d).unwrap();
    world.leaves_selections(index);
    assert_eq!(world.selection(1), [a, b], "another unit off the map");
    assert_eq!(world.selection_group(1), crate::formation_objects::NO_SAVED_GROUP, "forgotten");
}

/// A saved group keeps its player's living units (005f912f), held ones too, and no body.
#[test]
fn a_saved_group_keeps_the_players_living_units() {
    let mut fixture = Fixture::new();
    let classes = add_classes(&mut fixture);
    let mut world = fixture.world(3);
    let [a, b, c, _] = spawn_four(&mut world, classes);
    set_hit_points(&mut world, b, 0);
    let index = world.index_of(c).unwrap();
    world.unit_mut(index).held = true;
    assert!(world.stays_in_saved_group(1, a), "living");
    assert!(!world.stays_in_saved_group(1, b), "a body");
    assert!(world.stays_in_saved_group(1, c), "aboard");
    assert!(!world.stays_in_saved_group(2, a), "another player's");
    assert!(!world.stays_in_saved_group(1, 0x0100_ffff), "no such unit");
}

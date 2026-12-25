extern crate std;
use super::*;
use crate::command::{Action, Command};
use crate::world::tests::Fixture;
use std::vec::Vec;

/// Submits `actions` from player 1 at the current tick and steps once.
fn run(world: &mut World<'_>, actions: &[Action]) {
    let tick = world.tick();
    for (sequence, action) in (0u32..).zip(actions) {
        world.submit(Command { tick, player: 1, sequence, action: *action }).unwrap();
    }
    world.step();
}

/// Player 1's own unit and another of its own, and one of player 2's beside them.
fn spawn_three(world: &mut World<'_>) -> [u32; 3] {
    let own = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
    let other = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
    let theirs = world.spawn(2, 1, 6.5, 4.5, None).unwrap();
    [own, other, theirs]
}

/// `AddUnitToSelection` (00554e85) with another player's unit: the selection empties and the
/// unit is viewed, which the triggers' test counts as selected and the player's orders do not.
/// The player's own unit joining leaves the view until `SetViewedUnit(0, 1)`, which leaves the
/// selection.
#[test]
fn anothers_unit_is_viewed_in_place_of_the_selection() {
    let mut fixture = Fixture::new();
    fixture.players = 4;
    let mut world = fixture.world(3);
    let [own, _, theirs] = spawn_three(&mut world);
    run(&mut world, &[Action::Select { unit: own }]);
    let unseen = world.checksum();
    run(&mut world, &[Action::Select { unit: theirs }]);
    assert_eq!(world.viewed_unit(1), Some(theirs), "viewed");
    assert!(world.selection(1).is_empty(), "the selection emptied");
    assert!(!world.selected_by(1, own), "with its bit");
    assert!(world.selects_or_views(1, theirs), "selected, to a trigger");
    assert!(!world.selected_by(1, theirs), "not in the group");
    assert!(!world.selects_or_views(2, theirs), "nor for its owner");
    assert_ne!(world.checksum(), unseen, "lockstep state");
    run(&mut world, &[Action::Select { unit: own }]);
    assert_eq!(world.viewed_unit(1), Some(theirs), "a saved group's add leaves the view");
    run(&mut world, &[Action::Unselect { unit: NONE }]);
    assert_eq!(world.viewed_unit(1), None, "nothing viewed");
    assert_eq!(world.selection(1), [own], "the selection left");
}

/// Remove unit (0x4a) on the viewed unit drops the view alone (00559e80).
#[test]
fn taking_out_the_viewed_unit_drops_the_view() {
    let mut fixture = Fixture::new();
    fixture.players = 4;
    let mut world = fixture.world(3);
    let [_, _, theirs] = spawn_three(&mut world);
    run(&mut world, &[Action::Select { unit: theirs }]);
    run(&mut world, &[Action::Unselect { unit: theirs }]);
    assert_eq!(world.viewed_unit(1), None, "dropped");
    run(&mut world, &[Action::Select { unit: theirs }, Action::Select { unit: 0x00ff_ffff }]);
    assert_eq!(world.viewed_unit(1), Some(theirs), "a unit that is not there changes nothing");
}

/// `TakeUnitOffMap` (005ef8a8): a unit lifted off the map leaves its owner's selection at once
/// and everybody's view; the others stay selected.
#[test]
fn a_unit_off_the_map_is_neither_selected_nor_viewed() {
    let mut fixture = Fixture::new();
    fixture.players = 4;
    let mut world = fixture.world(3);
    let [own, other, theirs] = spawn_three(&mut world);
    run(&mut world, &[Action::Select { unit: theirs }]);
    world.order_select(2, theirs, true);
    let index = world.index_of(theirs).unwrap();
    world.lift(index);
    assert_eq!(world.viewed_unit(1), None, "the viewer's");
    assert!(world.selection(2).is_empty() && !world.selected_by(2, theirs), "the owner's");
    run(&mut world, &[Action::Select { unit: own }, Action::Select { unit: other }]);
    let index = world.index_of(own).unwrap();
    world.lift(index);
    assert_eq!(world.selection(1), [other], "the other stays");
}

/// 0055b8e1: going to war from a peace both kept drops a view of the new enemy's unit; a war
/// declared on a third player, or on one already at war with the player, leaves it.
#[test]
fn war_from_mutual_peace_drops_the_view() {
    let mut fixture = Fixture::new();
    fixture.players = 4;
    let mut world = fixture.world(3);
    let [_, _, theirs] = spawn_three(&mut world);
    for (player, other) in [(1, 2), (2, 1), (1, 3), (3, 1)] {
        world.change_stance(player, other, false);
    }
    run(&mut world, &[Action::Select { unit: theirs }]);
    world.change_stance(1, 3, true);
    assert_eq!(world.viewed_unit(1), Some(theirs), "a third player's war");
    world.change_stance(1, 2, true);
    assert_eq!(world.viewed_unit(1), None, "the new enemy's unit");
    world.change_stance(1, 2, false);
    world.change_stance(2, 1, true);
    run(&mut world, &[Action::Select { unit: theirs }]);
    world.change_stance(1, 2, true);
    assert_eq!(world.viewed_unit(1), Some(theirs), "already at war with the player");
}

/// A cinematic's `UnselectAll` (0055c618) empties the selection's vector as well as its bits,
/// and the view, for players 1 up.
#[test]
fn unselect_all_empties_the_group_and_the_view() {
    let mut fixture = Fixture::new();
    fixture.players = 4;
    let mut world = fixture.world(3);
    let [own, _, theirs] = spawn_three(&mut world);
    run(&mut world, &[Action::Select { unit: own }]);
    world.order_select(2, own, true);
    assert_eq!(world.viewed_unit(2), Some(own), "player 2 looks");
    world.unselect_all();
    assert!(world.selection(1).is_empty() && !world.selected_by(1, own), "nothing selected");
    assert_eq!((world.viewed_unit(1), world.viewed_unit(2)), (None, None), "nothing viewed");
    assert!(world.unit(theirs).is_some(), "the units stand");
}

/// A host's election (0040529a) empties every player's selection through its slot 9 alone: the
/// vector and the bits go, and the unit a player views stays viewed.
#[test]
fn an_election_empties_the_selections_and_keeps_the_view() {
    let mut fixture = Fixture::new();
    fixture.players = 4;
    let mut world = fixture.world(3);
    let [own, _, _] = spawn_three(&mut world);
    run(&mut world, &[Action::Select { unit: own }]);
    world.order_select(2, own, true);
    world.empty_selections();
    assert!(world.selection(1).is_empty() && !world.selected_by(1, own), "nothing selected");
    assert_eq!(world.viewed_unit(2), Some(own), "player 2 still looks");
}

/// `SelectUnit` (0055b2e2): the volcano is never taken; a unit without hit points only with a
/// resource left. The viewed unit survives a save, and one that leaves the table is dropped by
/// the upkeep.
#[test]
fn a_view_is_saved_and_swept() {
    let mut fixture = Fixture::new();
    fixture.players = 4;
    let mut world = fixture.world(3);
    let [_, _, theirs] = spawn_three(&mut world);
    let index = world.index_of(theirs).unwrap();
    world.unit_mut(index).hit_points = 0;
    assert!(!world.viewable(1, theirs), "no hit points, nothing left");
    world.unit_mut(index).amount = 5;
    assert!(world.viewable(1, theirs), "a resource left");
    world.unit_mut(index).hit_points = 9;
    run(&mut world, &[Action::Select { unit: theirs }]);
    let mut bytes: Vec<u8> = std::vec![0; 1 << 20];
    let written = crate::save::save(&world, &mut bytes).unwrap() as usize;
    let mut other = Fixture::new();
    other.players = 4;
    let mut loaded = other.world(3);
    crate::save::load(&mut loaded, &bytes[..written]).unwrap();
    assert_eq!(loaded.viewed_unit(1), Some(theirs), "saved");
    crate::digest::assert_alike(&loaded, &world);
    world.moves.viewed.0[1] = 0x0200_0fff;
    world.sweep_viewed();
    assert_eq!(world.viewed_unit(1), None, "a unit gone is dropped");
}

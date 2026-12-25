//! Saves taken while units walk long paths, loaded and played on: the waypoints past a unit's
//! own (`crate::unit_paths`) against the searches a load asks for again
//! (`World::reissue_paths`).
extern crate std;
use crate::command::{Action, Command};
use crate::world::World;
use crate::world::tests::Fixture;
use std::vec::Vec;

/// Open ground 200 tiles across.
fn field() -> Fixture {
    let mut fixture = Fixture::sized(100);
    fixture.parked = std::vec![rts_engine::path::Parked::default(); 1 << 18];
    fixture
}

/// `count` units of player 1 in a column down from row `top`, each ordered `reach` tiles east.
fn ordered(world: &mut World<'_>, (top, count, reach): (u16, u16, u16)) -> Vec<u32> {
    let mut ids = Vec::new();
    for (sequence, y) in (0u32..).zip(top..top + count) {
        let unit = world.spawn(1, 1, 40.5, f32::from(y) + 0.5, None).unwrap();
        let action = Action::Move { unit, goal: (40 + reach, y) };
        let tick = world.tick();
        world.submit(Command { tick, player: 1, sequence, action }).unwrap();
        ids.push(unit);
    }
    ids
}

fn saved(world: &World<'_>) -> Vec<u8> {
    let mut bytes = std::vec![0u8; 1 << 23];
    let length = super::save(world, &mut bytes).unwrap() as usize;
    bytes.truncate(length);
    bytes
}

/// The units among `ids` with waypoints past their own, every one of them read.
fn long(world: &World<'_>, ids: &[u32]) -> Vec<u32> {
    let units = ids.iter().map(|id| world.unit(*id).unwrap());
    units.filter(|u| !world.path_beyond(u).is_empty()).map(|u| u.id).collect()
}

/// A world of its own takes the save `bytes`.
// In a frame of its own: a test's would otherwise hold this world beside its others.
#[inline(never)]
fn loads(bytes: &[u8]) {
    let mut again = field();
    super::load(&mut again.world(3), bytes).unwrap();
}

/// Twenty units waiting for a path, those with a long one already, and the save of them.
// In a frame of its own, as above.
#[inline(never)]
fn waiting() -> (Vec<u32>, Vec<u32>, Vec<u8>) {
    let mut first = field();
    let mut world = first.world(7);
    let mut ids = ordered(&mut world, (90, 8, 145));
    world.step();
    ids.extend(ordered(&mut world, (98, 12, 145)));
    world.step();
    assert!(ids.iter().all(|id| world.path_queued(*id)), "every search waits");
    let (before, bytes) = (long(&world, &ids), saved(&world));
    (ids, before, bytes)
}

/// The checksum after each of the 300 ticks that another machine plays on from the save `bytes`.
// In a frame of its own, as above.
#[inline(never)]
fn elsewhere(bytes: &[u8]) -> Vec<u64> {
    let mut field = field();
    let mut world = field.world(2);
    super::load(&mut world, bytes).unwrap();
    let mut sums = Vec::new();
    for _ in 0..300 {
        world.step();
        sums.push(world.checksum());
    }
    sums
}

/// Eight units are ordered 145 tiles east, twelve more a tick later, and the game is saved with
/// every search waiting. The first asked while few waited and were given no more than their own
/// sixteen waypoints to set out on; loaded, they ask again behind the others, and are given
/// more. Every unit then arrives, saves taken on the way load too, and two machines that load
/// the save play one game.
#[test]
fn units_waiting_for_a_path_walk_on_after_a_load() {
    let (ids, before, bytes) = waiting();
    let other = elsewhere(&bytes);
    let mut second = field();
    let mut loaded = second.world(1);
    super::load(&mut loaded, &bytes).unwrap();
    let far = |id: &u32| loaded.unit(*id).unwrap().waypoints_left() > 16;
    assert!(ids.iter().any(|id| !before.contains(id) && far(id)), "the load laid a long path");
    for (tick, sum) in other.iter().enumerate() {
        loaded.step();
        assert_eq!(loaded.checksum(), *sum, "one game, tick {tick}");
        if tick % 50 == 0 {
            loads(&saved(&loaded));
        }
    }
    for _ in 0..2600 {
        loaded.step();
    }
    for (id, y) in ids.iter().zip(90..) {
        assert_eq!(loaded.unit(*id).unwrap().tile(), (185, y), "arrived");
    }
}

/// Saved once every search is answered, with paths longer than sixteen waypoints still to
/// walk: the loaded game is the one played on, for 300 ticks and to the end.
#[test]
fn long_paths_loaded_are_walked_as_unbroken() {
    let mut first = field();
    let mut world = first.world(7);
    let ids = ordered(&mut world, (90, 12, 60));
    for _ in 0..200 {
        world.step();
        if world.paths().queue().is_empty() {
            break;
        }
    }
    assert!(world.paths().queue().is_empty(), "every search answered");
    assert!(long(&world, &ids).len() >= 6, "long paths to walk");
    let bytes = saved(&world);
    let mut second = field();
    let mut loaded = second.world(1);
    super::load(&mut loaded, &bytes).unwrap();
    crate::digest::assert_loaded(&loaded, &mut world);
    for _ in 0..300 {
        world.step();
        loaded.step();
        crate::digest::assert_alike(&loaded, &world);
    }
}

/// Saved with searches waiting and, among those units, some already on paths longer than
/// sixteen waypoints: each stops and asks again, so nothing of its saved path is put behind the
/// new one, as the same requests made in the game that was saved give.
#[test]
fn a_unit_asking_again_leaves_its_saved_path() {
    let mut first = field();
    let mut world = first.world(7);
    let ids = ordered(&mut world, (90, 14, 60));
    world.step();
    let mut on_long = 0;
    for id in &ids {
        if world.path_queued(*id) {
            let index = world.index_of(*id).unwrap();
            let (x, y) = world.unit(*id).unwrap().tile();
            let tile = |v: u32| u16::try_from(v).unwrap();
            let path: Vec<(u16, u16)> = (1..=24).map(|at| (tile(x) + at, tile(y))).collect();
            world.lay_path(index, &path, &[0.0; 24]);
            on_long += 1;
        }
    }
    assert!(on_long >= 8, "units waiting on long paths");
    let bytes = saved(&world);
    let mut second = field();
    let mut loaded = second.world(1);
    super::load(&mut loaded, &bytes).unwrap();
    // What the load does, done to the game it was saved from.
    let mut pending = Vec::new();
    world.pending_paths(&mut |id, goal| pending.push((id, goal)));
    for (id, _) in &pending {
        world.remove_path_requests(*id);
    }
    super::rebuild_derived(&mut world);
    world.paths.loaded[..pending.len()].copy_from_slice(&pending);
    world.reissue_paths(pending.len());
    for id in &ids {
        let (a, b) = (*world.unit(*id).unwrap(), *loaded.unit(*id).unwrap());
        assert_eq!(a.waypoints_left(), b.waypoints_left(), "as long a path");
        assert_eq!(world.last_tile(&a), loaded.last_tile(&b), "to the same end");
        assert_eq!(a.remaining_path_length(), b.remaining_path_length(), "as far to go");
    }
    for _ in 0..300 {
        world.step();
        loaded.step();
        assert_eq!(world.checksum(), loaded.checksum(), "one game, tick {}", world.tick());
    }
}

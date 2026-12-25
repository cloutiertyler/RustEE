//! The world's first unit, nature's, has id 0: a tree, a rock or an animal of the map. Anything
//! that takes a unit's id must take it. The assertions that called 0 no unit ended the game.

extern crate std;

use crate::behavior::citizens::tests::on_script;
use crate::command::{Action, Command, Queued};
use crate::computer::groups::{Group, Head, Mission, SubGroup};
use crate::world::World;
use crate::world::tests::Fixture;
use std::vec::Vec;

/// Every order that names another unit, given to `unit` with the first object as that unit.
fn orders(unit: u32) -> Vec<Action> {
    let (target, tile) = (0, (20, 20));
    let mut orders = std::vec![
        Action::Attack { unit, target },
        Action::Construct { unit, target },
        Action::Gather { unit, target },
        Action::CastOn { unit, tech: 1, target, tile },
        Action::SetRally { building: unit, tile, target },
        Action::Garrison { unit, container: target },
        Action::Load { unit, transport: target },
        Action::Load { unit: target, transport: unit },
        Action::Unload { transport: target, x: 20, y: 20 },
        Action::UnloadPassenger { transport: target, unit },
        Action::Heal { unit, target },
        Action::ReturnToBase { unit, airport: target },
        Action::SmartFarmers { unit, granary: target, first: true },
        Action::DropOff { unit, building: target },
        Action::Stop { unit: target },
        Action::Delete { unit: target },
    ];
    let queued = [
        Queued::Attack { target },
        Queued::Gather { target },
        Queued::Construct { target },
        Queued::ReturnToBase { airport: target },
        Queued::Rally { tile, target },
    ];
    orders.extend(queued.map(|order| Action::Queue { unit, order }));
    orders
}

/// A map whose first object is of `class`, a citizen, a fighter and a building of player 1's by
/// it: each is given every order on it, one every ten ticks.
fn ordered(class: u16) {
    let mut fixture = Fixture::sized(24);
    fixture.players = 3;
    on_script(fixture, 3, |world| {
        assert_eq!(world.spawn(0, class, 20.5, 20.5, Some(10)), Ok(0), "the first object");
        world.set_war(1, 0, true);
        let own = [(2, 22.5, 20.5), (1, 20.5, 22.5), (4, 26.5, 26.5)];
        let own = own.map(|(class, x, y)| world.spawn(1, class, x, y, None).unwrap());
        for unit in own {
            for action in orders(unit) {
                let sequence = world.tick();
                let command = Command { tick: world.tick(), player: 1, sequence, action };
                let _ = world.submit(command);
                (0..10).for_each(|_| world.step());
            }
        }
        assert!(own.iter().any(|id| world.unit(*id).is_some_and(|u| u.alive)), "played on");
    });
}

/// Orders of every kind on a tree, an animal's stand-in (a unit that can be killed) and a
/// building of nature's, each the first object, end no game.
#[test]
fn every_order_takes_the_first_object() {
    [3, 1, 4].into_iter().for_each(ordered);
}

/// A citizen gathers the first object, a tree, to its end.
#[test]
fn the_first_tree_is_gathered_to_its_end() {
    on_script(Fixture::sized(24), 3, |world| {
        assert_eq!(world.spawn(0, 3, 20.5, 20.5, Some(10)), Ok(0), "the first object");
        world.spawn(1, 4, 26.5, 20.5, None).unwrap();
        let unit = world.spawn(1, 2, 22.5, 20.5, None).unwrap();
        let action = Action::Gather { unit, target: 0 };
        world.submit(Command { tick: world.tick(), player: 1, sequence: 0, action }).unwrap();
        let mut ticks = 0;
        while world.unit(0).is_some_and(|tree| tree.alive) && ticks < 4000 {
            world.step();
            ticks += 1;
        }
        assert!(world.unit(0).is_none_or(|tree| !tree.alive), "felled and used up");
    });
}

/// A computer player's group whose task aims at the first object keeps where it stood as it is
/// deleted, as with any other target (0045ec4e).
#[test]
fn a_task_at_the_first_object_outlives_it() {
    let mut fixture = Fixture::new();
    fixture.players = 3;
    let mut world = fixture.world(5);
    assert_eq!(world.spawn(0, 1, 5.5, 4.5, None), Ok(0), "the first object");
    let soldier = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
    let at = (1, 0, crate::computer::intelligence::LAND);
    let group = Group { mission: Some(Mission::Attack), ..Group::default() };
    world.groups.begin(1, 0, group);
    let mut sub = SubGroup::manned(Head::EMPTY, &[soldier]);
    sub.target = Some(0);
    world.groups.put(at, &sub);
    world.unit_mut(0).hit_points = 0;
    world.kill(0);
    let gone = |world: &World<'_>| world.groups.view(at).head.gone;
    for _ in 0..2000 {
        world.step();
        if gone(&world).is_some() {
            break;
        }
    }
    let gone = gone(&world).expect("deleted, and kept");
    assert_eq!((gone.id, gone.tile, gone.lives), (0, (5, 4), false));
}

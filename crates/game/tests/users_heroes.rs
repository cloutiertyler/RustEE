//! Hierakles (heal), object 501 of the user's data (`game/data/db`, git-ignored), if present,
//! fights: its class is a land priest (unit class 13) with a melee weapon (attack 14, combat type
//! 5, range 0.6, a hit every 2 s), and its script, "Military Healer Prophet", includes Generic
//! Attack ("Attacks like a regular unit. Heals too."). Ordered to attack a Clubman next to it on
//! a blank map, at war both ways, it strikes 18 a hit, the first once the reload it is made with
//! has run (`EEComplexUnit::Reset` starts the timer full), and kills it well within 400 ticks.

use game::command::{Action, Command};

#[path = "orders_support/mod.rs"]
mod orders_support;

const HIERAKLES_HEAL: u16 = 501;
const CLUBMAN: u16 = 20;

#[test]
fn the_healing_hierakles_fights() {
    let Some(data) = orders_support::data() else { return };
    orders_support::with_blank_world(&data, 32, &mut |world| {
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let hero = world.spawn(1, HIERAKLES_HEAL, 32.5, 32.5, None).unwrap();
        let club = world.spawn(2, CLUBMAN, 33.3, 32.5, None).unwrap();
        let full = world.unit(club).unwrap().hit_points;
        let attack = Action::Attack { unit: hero, target: club };
        world
            .submit(Command { tick: world.tick(), player: 1, sequence: 0, action: attack })
            .unwrap();
        for _ in 0..80 {
            world.step();
        }
        assert!(world.unit(club).unwrap().hit_points < full, "struck within four seconds");
        for _ in 80..400 {
            world.step();
        }
        assert!(world.unit(club).is_none_or(|c| !c.alive), "the clubman is dead");
        assert!(world.unit(hero).is_some_and(|h| h.alive), "the hero stands");
    });
}

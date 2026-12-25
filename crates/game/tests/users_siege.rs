//! A Clubman (object 20 of the user's data, `game/data/db`, git-ignored, if present) against an
//! empty Town Center (object 35, 4000 hit points) on a blank map, at war both ways, with no
//! handicap: every blow takes 3 hit points, about one every 2 s, so one clubman takes about 87
//! hit points a minute (`notes/private/campaigns.md` 5.2).
//!
//! The 3 is the tables' (`notes/combat.md` 1.4): the Clubman's attack 8, combat type 0 (Shock)
//! and ammo type 48; the Town Center's combat type 3 (Gun), its armour 0 against Shock and its
//! family 3 (Building). `dbweapontohit` row Gun, column Shock is 100 % and `dbfamily` row
//! Building, column 48 is 33 %, so `0.33 × 1.0 × 8 − 0 = 2.64`, rounded to 3.

use game::command::{Action, Command};

#[path = "orders_support/mod.rs"]
mod orders_support;

const CLUBMAN: u16 = 20;
const TOWN_CENTER: u16 = 35;
const TICKS: u32 = 1200;

/// A clubman beside an enemy Town Center strikes it once every reload for a minute. The Town
/// Center stands wholly on the map: before a hand-to-hand unit goes on it asks whether it is in
/// its target's zone (`EnemyUnitReachable_0060b1ea`, `InSameZone_005ecad0`), and a building's zone
/// is that of the tile it keeps, its low corner (`+0x1c`, `+0x20`; `FUN_0042c49a`). One whose
/// corner hangs off the map's edge, which no game places, has no area and shares no zone, so the
/// clubman gives it up.
#[test]
fn a_clubman_takes_three_points_a_blow_from_a_town_center() {
    let Some(data) = orders_support::data() else { return };
    orders_support::with_blank_world(&data, 32, &mut |world| {
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let town = world.spawn(2, TOWN_CENTER, 32.0, 32.0, None).unwrap();
        let club = world.spawn(1, CLUBMAN, 35.5, 32.0, None).unwrap();
        assert!(world.map().tile(30, 30).is_some(), "the low corner is on the map");
        assert!(world.map().tile(14, 14).is_none(), "centred on (16, 16) it would not be");
        let full = world.unit(town).unwrap().hit_points;
        assert_eq!(full, 4000, "the Town Center's hit points in dbobjects");
        let attack = Action::Attack { unit: club, target: town };
        world
            .submit(Command { tick: world.tick(), player: 1, sequence: 0, action: attack })
            .unwrap();
        let (mut last, mut blows) = (full, 0);
        for _ in 0..TICKS {
            world.step();
            let now = world.unit(town).unwrap().hit_points;
            if now != last {
                assert_eq!(last - now, 3, "every blow takes 3");
                blows += 1;
                last = now;
            }
        }
        assert!(world.unit(club).is_some_and(|c| c.alive), "nothing fights back");
        // A blow about every 2 s (reload 2 s), after the walk to the wall.
        assert!((27..=31).contains(&blows), "{blows} blows in a minute");
    });
}

/// Fifteen clubmen walk 13 tiles to the same Town Center and strike it together. The first ones
/// block the way, and the last walk round behind them for over a minute (a unit walks on through
/// the actions of its last leg, `World::set_physics`), but then nearly all stand at the wall, and
/// each strikes at the single clubman's rate, 3 every 41 ticks: about 22 hit points a second.
/// The Warriors from the Sea run lost only 185 in a minute because its clubmen fought the
/// defenders and then stood idle (`notes/private/campaigns.md` 5.2), not because of the damage.
#[test]
fn clubmen_at_a_town_centers_wall_each_strike_at_the_single_rate() {
    let Some(data) = orders_support::data() else { return };
    orders_support::with_blank_world(&data, 32, &mut |world| {
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let town = world.spawn(2, TOWN_CENTER, 24.0, 32.0, None).unwrap();
        let mut clubs = Vec::new();
        for i in 0..15u16 {
            let (x, y) = (37.5 + f32::from(i % 3), 30.5 + f32::from(i / 3));
            clubs.push(world.spawn(1, CLUBMAN, x, y, None).unwrap());
        }
        for (sequence, &club) in clubs.iter().enumerate() {
            let attack = Action::Attack { unit: club, target: town };
            let sequence = u32::try_from(sequence).unwrap();
            world
                .submit(Command { tick: world.tick(), player: 1, sequence, action: attack })
                .unwrap();
        }
        let mut half = 0;
        for tick in 0..TICKS * 2 {
            world.step();
            if tick == TICKS * 3 / 2 {
                half = world.unit(town).unwrap().hit_points;
            }
        }
        let last = world.unit(town).unwrap().hit_points;
        let standing = clubs.iter().filter(|c| world.unit(**c).unwrap().waypoints_left() == 0);
        let strikers = i64::try_from(standing.count()).unwrap();
        assert!((13..=15).contains(&strikers), "{strikers} at the wall");
        // 3 a blow, a blow every 41 ticks, within a blow each and a twentieth.
        let full = strikers * 3 * 600 / 41;
        let slack = strikers * 3 + full / 20;
        // Over the last half minute.
        let lost = i64::from(half) - i64::from(last);
        assert!((lost - full).abs() <= slack, "{lost} by {strikers}, not {full}");
        assert!(clubs.iter().all(|c| world.unit(*c).is_some_and(|u| u.alive)));
    });
}

//! Units standing with no hit points (`Unit::spent`, `crate::unit_copy`), left so by a change of
//! hands, among everything a game does to a unit, by seed: whatever is done to one, no assertion
//! takes the living to have hit points. This world is a small one of the port's own classes with
//! no unit scripts; `tests/users_orders.rs` does the same with the user's data, whose scripts
//! run every action, and with every order there is.

extern crate std;
use crate::calamity::Class as Power;
use crate::command::{Action, Command};
use crate::seeded::Seeded;
use crate::transport::tests::with_transport;
use crate::world::World;
use crate::world::tests::Fixture;
use std::vec;
use std::vec::Vec;

/// The classes of the world: soldier, citizen, town center, carrier, priest, ship, airplane.
const KINDS: [u16; 7] = [1, 2, 4, 5, 6, 7, 8];
/// What the test counts a passenger as, beside the classes.
const PASSENGER: u16 = u16::MAX;
/// The powers the port runs, as `dbcalamity` positions 0 to 10 of the fixture.
const POWERS: [i32; 11] = [
    crate::calamity::KIND_EARTHQUAKE,
    crate::calamity::KIND_FAMINE,
    crate::calamity::KIND_PLAGUE,
    crate::calamity::KIND_FIRE,
    crate::calamity::KIND_HURRICANE,
    crate::calamity::KIND_MORALE,
    crate::calamity::KIND_EXTRA_DAMAGE,
    crate::calamity::KIND_VOLCANO,
    crate::calamity::KIND_AREA_EFFECT,
    crate::calamity::KIND_TIME_WARP,
    crate::calamity::KIND_TELEPORT,
];

fn fixture() -> Fixture {
    let carried = with_transport().classes;
    let mut fixture = Fixture::sized(24);
    fixture.players = 3;
    fixture.classes = carried;
    fixture.make_room(400);
    let soldier = fixture.classes[1];
    let priest = crate::classes::Class { attack: 0.0, population: 1, ..soldier };
    let ship = crate::classes::Class { unit_class: 4, ..soldier };
    let plane = crate::classes::Class { unit_class: 3, can_fly: true, population: 2, ..soldier };
    fixture.classes.extend([priest, ship, plane]);
    fixture.classes[2].population = 1;
    fixture.sets = vec![[u64::MAX; crate::effects::SET_WORDS]];
    fixture.calamities = POWERS
        .iter()
        .map(|kind| Power {
            kind: *kind,
            range: 3.0,
            damage: 4.0,
            damage_factor: 1.0,
            pulse_milliseconds: 200,
            cracks: 2,
            radius: 3.0,
            growth_milliseconds: 500,
            travel_lifetime: 100,
            duration_milliseconds: 4000,
            wait_milliseconds: 200,
            spread_radius: 2.0,
            spread_chance: 0.5,
            spread_milliseconds: 400,
            infection_percent: 50,
            object: -1,
            hit_point_share: 0.5,
            // As the game's own: one that does not strikes with morale, and a famine may kill.
            respects_immunity: true,
            ..Power::default()
        })
        .collect();
    fixture
}

/// A living unit of the world, one with no hit points as likely as eight others.
fn pick(world: &World<'_>, rng: &mut Seeded) -> Option<u32> {
    let mut all = Vec::new();
    for unit in world.units().iter().filter(|unit| unit.alive) {
        all.extend(core::iter::repeat_n(unit.id, if unit.spent() { 8 } else { 1 }));
    }
    (!all.is_empty()).then(|| all[rng.below(u32::try_from(all.len()).unwrap()) as usize])
}

/// Something done to a unit from within a tick: given away nearly dead, struck, or a calamity.
fn harm(world: &mut World<'_>, rng: &mut Seeded, left: &mut Vec<u16>) {
    let Some(id) = pick(world, rng) else { return };
    let attacker = pick(world, rng).unwrap();
    let index = world.index_of(id).unwrap();
    let unit = world.units()[crate::map::index(index)];
    match rng.below(4) {
        0 => {
            let owner = 1 + u8::try_from(rng.below(2)).unwrap();
            let aboard = world.occupants(id).1;
            if let Some(new) = world.give_nearly_dead(id, owner) {
                // `LoadOccupant` (005e8715) refuses them: they are left in nobody.
                assert_eq!(world.occupants(new).1, 0, "nobody with none is aboard");
                left.extend((0..aboard).map(|_| PASSENGER));
                assert!(world.unit(new).unwrap().spent(), "left with none");
                left.push(unit.class);
            }
        }
        1 => world.wound(index, rng.below(30), attacker),
        2 => world.harm(index, rng.below(30), attacker),
        _ => {
            let power = u8::try_from(rng.below(11)).unwrap();
            let tile = (12 + rng.below(24), 12 + rng.below(24));
            world.trigger_calamity(power, tile, Some(id));
        }
    }
    let after = world.units()[crate::map::index(index)];
    let gone = after.id != unit.id || !after.alive;
    assert!(!unit.spent() || !gone, "nothing kills one with none: {unit:?}");
}

/// An order a player may give about any two units.
fn order(world: &World<'_>, rng: &mut Seeded, player: u8) -> Option<Action> {
    let (unit, target) = (pick(world, rng)?, pick(world, rng)?);
    let tile =
        (12u16..36).nth(rng.below(24) as usize).zip((12u16..36).nth(rng.below(24) as usize))?;
    assert!(player == 1 || player == 2, "a person's order");
    Some(match rng.below(15) {
        0 => Action::Move { unit, goal: tile },
        1 => Action::Attack { unit, target },
        2 => Action::Heal { unit, target },
        3 => Action::Load { unit, transport: target },
        4 => Action::Unload { transport: unit, x: tile.0, y: tile.1 },
        5 => Action::Select { unit },
        6 => Action::Stop { unit },
        7 => Action::Garrison { unit, container: target },
        8 => Action::Construct { unit, target },
        9 => Action::Research { building: unit, tech: 9100 },
        10 => Action::Train { building: unit, class: 2 },
        11 => Action::Delete { unit },
        12 => Action::AttackGround { unit, tile },
        13 => Action::Explore { unit },
        _ => Action::Gather { unit, target },
    })
}

/// Forty seeds of a battle of 300 ticks, in which units are given away nearly dead, struck, beset
/// by every calamity and ordered about: it runs, every living unit's hit points stay as they may
/// be (`World::sound`), and the port's save taken with such units there reads back to the same
/// checksums, the port's and the original's.
#[test]
fn whatever_happens_to_units_at_none_the_game_goes_on() {
    let (mut left, mut saves) = (Vec::new(), 0);
    for seed in 0..40u64 {
        let mut fixture = fixture();
        let mut world = fixture.world(u32::try_from(seed).unwrap());
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let mut rng = Seeded::new(seed);
        for at in 0..60 {
            let class = KINDS[rng.below(7) as usize];
            let (x, y) = (rng.float(20.0, 28.0), rng.float(20.0, 28.0));
            world.spawn(1 + at % 2, class, x, y, None).unwrap();
        }
        // A carrier of each player's takes two soldiers aboard before anything else happens.
        for player in [1u8, 2] {
            let (x, y) = (24.5, f32::from(player) * 3.0 + 19.5);
            let transport = world.spawn(player, 5, x, y, None).unwrap();
            for sequence in 0..2u8 {
                let at = (x - 2.0 + f32::from(sequence), y - 1.0);
                let unit = world.spawn(player, 1, at.0, at.1, None).unwrap();
                world.order_select(player, unit, true);
                let action = Action::Load { unit, transport };
                let command = Command { tick: 0, player, sequence: sequence.into(), action };
                world.submit(command).unwrap();
            }
        }
        for _ in 0..60 {
            world.step();
        }
        for tick in 60..360u32 {
            for player in [1u8, 2] {
                let Some(action) = order(&world, &mut rng, player) else { continue };
                let _ = world.submit(Command { tick, player, sequence: 0, action });
            }
            let mut harmed = false;
            world.step_with(&mut |world| {
                if !core::mem::replace(&mut harmed, true) {
                    harm(world, &mut rng, &mut left);
                }
            });
            assert!(world.units().iter().all(|u| !u.alive || world.sound(u)), "seed {seed}");
        }
        // A path search still waiting is asked for again by a load, so the save is taken with none.
        if !world.paths().queue().is_empty() {
            continue;
        }
        saves += 1;
        let counters = crate::parity::OriginalCounters::default;
        let mut bytes = vec![0u8; 1 << 23];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        crate::save::rebuild_derived(&mut world);
        let sums = |world: &World<'_>| (world.checksum(), world.original_checksum(counters()));
        let mut expected = Vec::new();
        for _ in 0..20 {
            world.step();
            expected.push(sums(&world));
        }
        crate::save::load(&mut world, &bytes[..length]).unwrap();
        for sum in expected {
            world.step();
            assert_eq!(sums(&world), sum, "seed {seed}: read back at {}", world.tick());
        }
    }
    assert!(saves > 20, "{saves} saves read back");
    for kind in KINDS.into_iter().chain([PASSENGER]) {
        assert!(left.contains(&kind), "class {kind} was left with none");
    }
}

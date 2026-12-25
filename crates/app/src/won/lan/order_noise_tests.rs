//! Orders no honest game gives, run by a real world: any machine of a LAN game can send them,
//! every machine runs them, so one that stops the world stops everybody's game. The world is
//! the one the app builds for a LAN game; the messages are the original's, well formed, with
//! units that are dead, another's or nobody's, places off the map, and classes, techs and
//! counts that do not exist, among orders a player does give. Each is run or refused.
//! `EE_PARTY_SEED` and `EE_PARTY_TICKS` play other and longer games than the suite does. The
//! fleets' game also takes its map type, epoch and number of players from its seed.

use super::party_tests::{Machine, Table, asked, data, draw, length, meet, order};
use game::command::Action;
use game::world::World;
use lockstep::original_engine::{EVERYONE, FROM_HOST};
use lockstep::original_feed::{Feed, Turn};
use lockstep::original_game;
use lockstep::original_room as room;

/// Physics ticks a communications tick grants, and the messages before it.
const GRANT: u8 = 7;
const MESSAGES: usize = 6;

/// The messages that take a player out: a removal, a lost player's slot, resigning.
const ENDINGS: [u8; 3] = [original_game::ENGINE_REMOVE_PLAYER, 0x7c, 0xa3];

/// Says which message the world was given last, when the test ends in a panic.
#[derive(Default)]
struct Last(Vec<u8>, u32);

impl Drop for Last {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the last message, at tick {}: {:02x?}", self.1, self.0);
        }
    }
}

/// A field's four bytes: a unit's id, a map point, a class or tech, a count or just an edge.
fn field(world: &World<'_>, state: &mut u64) -> [u8; 4] {
    let units = world.units();
    let side = world.map().side();
    let small = |state: &mut u64, bound: usize| u32::try_from(draw(state, bound)).unwrap();
    let any = match draw(state, 12) {
        0..=3 => units[draw(state, units.len())].id,
        4 => units[draw(state, units.len())].id ^ (1 << draw(state, 32)),
        5 | 6 => (small(state, 4 * side as usize) as f32 / 4.0).to_bits(),
        7 => {
            let odd = [-1.0, -0.5, side as f32, side as f32 - 0.01, 65_535.5, 1e30];
            let rare = [f32::NAN, f32::INFINITY, f32::MIN_POSITIVE, -0.0];
            if draw(state, 2) == 0 { odd[draw(state, 6)] } else { rare[draw(state, 4)] }.to_bits()
        }
        8 => small(state, 20),
        9 => small(state, 12_000),
        10 => [0, 1, 0x7fff_ffff, 0x8000_0000, u32::MAX, u32::MAX - 1, 0xffff][draw(state, 7)],
        _ => u32::try_from(draw(state, 1 << 32)).unwrap(),
    };
    any.to_le_bytes()
}

/// One message of type `kind` from `slot`, its fields odd: whole words after the header, or
/// after a byte or two, since that is how the original's messages are laid out. None for a type
/// no tick carries.
fn odd(world: &World<'_>, (kind, slot): (u8, u8), state: &mut u64) -> Option<Vec<u8>> {
    let mut message = vec![0, kind, EVERYONE, slot, 0];
    for _ in 0..draw(state, 3) {
        message.push(u8::try_from(draw(state, 20)).unwrap());
    }
    while message.len() < 300 {
        message.extend(field(world, state));
    }
    match kind {
        // The variable ones: a count that fits, of bytes or of words.
        0x4e..=0x50 => message[5] = u8::try_from(4 * draw(state, 60)).unwrap(),
        0x96 => {
            message[5..9].copy_from_slice(&u32::try_from(draw(state, 60)).unwrap().to_le_bytes());
        }
        original_game::IN_GAME_CHAT => {
            message[5..9].copy_from_slice(&u32::try_from(draw(state, 99)).unwrap().to_le_bytes());
        }
        _ => {}
    }
    let size = usize::try_from(original_game::size(&message).ok()?).unwrap();
    message.get(..size).map(<[u8]>::to_vec)
}

/// A selection of some of `player`'s units, so that the order after it has somebody to take it.
fn selection(world: &World<'_>, (player, slot): (u8, u8), state: &mut u64) -> Vec<u8> {
    let own: Vec<u32> =
        world.units().iter().filter(|u| u.alive && u.owner == player).map(|u| u.id).collect();
    let count = draw(state, 8).min(own.len());
    let mut message = vec![0, 0x96, EVERYONE, slot, 0];
    message.extend(u32::try_from(count).unwrap().to_le_bytes());
    for _ in 0..count {
        message.extend(own[draw(state, own.len())].to_le_bytes());
    }
    message
}

/// Units each person of a fleets' game starts with, beside the map's.
const FLEET: usize = 40;
/// Projectiles' unit classes, which are shots and never units.
const PROJECTILES: [i32; 4] = [9, 11, 12, 20];
/// The room's map types.
const MAP_TYPES: i32 = 7;
/// Resources' unit class.
const RESOURCE: i32 = 1;

/// Puts [`FLEET`] units of `player`'s on the map where their classes may stand: ships, aircraft
/// and carriers mostly, with anything else that has hit points among them.
fn fleet(world: &mut World<'_>, player: u8, state: &mut u64) {
    let kinds = |world: &World<'_>, wanted: &dyn Fn(&game::classes::Class) -> bool| {
        let classes = (0..u16::MAX).map_while(|c| world.class(c).map(|k| (c, k)));
        let fit = |(_, k): &(u16, &game::classes::Class)| {
            k.present
                && k.hit_points > 0
                && k.unit_class != RESOURCE
                && !PROJECTILES.contains(&k.unit_class)
                && wanted(k)
        };
        classes.filter(fit).map(|(c, _)| c).collect::<Vec<u16>>()
    };
    let deep = usize::from(rts_engine::map::TILE_CLASS_DEEP_WATER);
    let lists = [
        kinds(world, &|k| k.maximum_velocity > 0.0 && k.passes[deep]),
        kinds(world, &|k| game::flight::flies(k.unit_class)),
        kinds(world, &|k| k.airport || k.transport_capacity > 0 || k.garrison_capacity > 0),
        kinds(world, &|k| k.maximum_velocity > 0.0 && !k.passes[deep]),
        kinds(world, &|_| true),
    ];
    let side = world.map().side() as usize;
    assert!(side > 0, "a map to stand on");
    assert!(lists.iter().all(|l| !l.is_empty()), "the game has ships, aircraft and carriers");
    for _ in 0..FLEET {
        let list = &lists[draw(state, lists.len())];
        let class = list[draw(state, list.len())];
        let passes = world.class(class).expect("listed").passes;
        // A tile it may stand on, by chance; none found, it goes without.
        for _ in 0..60 {
            let mut tile = || u32::try_from(draw(state, side)).expect("a tile of the map");
            let (x, y) = (tile(), tile());
            if world.map().tile(x, y).is_some() && world.map().passable(x, y, &passes) {
                let _ = world.spawn(player, class, x as f32 + 0.5, y as f32 + 0.5, None);
                break;
            }
        }
    }
}

/// An order `player` might give a fleet or an airport: any unit of its own, with a target, a
/// container or a class that may fit it or not.
fn naval(world: &World<'_>, player: u8, state: &mut u64) -> Option<Action> {
    let units = world.units();
    let own = |fit: &dyn Fn(&game::classes::Class) -> bool| {
        let mine = units.iter().filter(|u| u.alive && u.owner == player);
        let fits = mine.filter(|u| world.class(u.class).is_some_and(fit));
        fits.map(|u| u.id).collect::<Vec<u32>>()
    };
    let one =
        |state: &mut u64, list: &[u32]| (!list.is_empty()).then(|| list[draw(state, list.len())]);
    let unit = one(state, &own(&|_| true))?;
    let side = world.map().side() as usize;
    assert!(side <= usize::from(u16::MAX), "a tile of the map fits");
    assert!(world.unit(unit).is_some_and(|u| u.owner == player), "a unit of its own");
    let mut tile = || u16::try_from(draw(state, side)).unwrap();
    let (tile, goal) = ((tile(), tile()), (tile(), tile()));
    let target = units[draw(state, units.len())].id;
    let holds = own(&|k| k.transport_capacity > 0 || k.garrison_capacity > 0);
    let flying = own(&|k| game::flight::flies(k.unit_class));
    let airports = own(&|k| k.airport);
    let still = own(&|k| k.maximum_velocity <= 0.0 || k.airport);
    let class = u16::try_from(draw(state, 900)).unwrap();
    let small = u8::try_from(draw(state, 9)).unwrap();
    Some(match draw(state, 24) {
        0 | 1 => Action::Load { unit, transport: one(state, &holds)? },
        2 | 3 => Action::Unload { transport: one(state, &holds)?, x: tile.0, y: tile.1 },
        4 => Action::UnloadPassenger { transport: one(state, &holds)?, unit },
        5 => Action::Garrison { unit, container: one(state, &holds)? },
        6 => Action::Patrol { unit, x: tile.0, y: tile.1 },
        7 => Action::AttackGround { unit, tile },
        8..=10 => Action::AirportCommand {
            airport: one(state, &airports)?,
            command: small,
            tile,
            target: (draw(state, 2) == 0).then_some(target),
            append: draw(state, 2) == 0,
        },
        11 => Action::Scramble { unit: one(state, &flying)?, tile },
        12 => Action::ReturnToBase { unit: one(state, &flying)?, airport: one(state, &airports)? },
        13..=16 => Action::Train { building: one(state, &still)?, class },
        17 => Action::SetRally { building: one(state, &still)?, tile, target },
        18 => Action::Explore { unit },
        19 => Action::ClearAirport { airport: one(state, &airports)? },
        20 => Action::Attack { unit, target },
        21 => Action::SelfDestruct { unit },
        22 => Action::Heal { unit, target },
        _ => Action::Move { unit, goal },
    })
}

/// `action` from `slot` as the original's messages, one a message; none for what it has none of.
fn wired(world: &World<'_>, action: Action, slot: u8) -> Vec<Vec<u8>> {
    use lockstep::original_encode::{ACTION_BYTES_MAX, as_original, encode, encode_on};
    let mut bytes = [0u8; ACTION_BYTES_MAX as usize + 9];
    let (select, original) = as_original(world, action);
    let length = match select {
        Some(unit) => encode_on(unit, &original, slot, &mut bytes),
        None => encode(&original, slot, &mut bytes),
    };
    let mut rest = &bytes[..length.unwrap_or(0) as usize];
    let mut messages = Vec::new();
    while !rest.is_empty() {
        let (first, after) = original_game::next(rest).expect("its own messages");
        messages.push(first.to_vec());
        assert!(after.len() < rest.len(), "each message takes some bytes");
        rest = after;
    }
    messages
}

/// Plays a game of the table's people and computer players for `ticks` ticks of such messages,
/// with a fleet each when `fleets`; how many messages were run and how many refused.
fn play_odd(table: &Table, seed: u64, ticks: u32, fleets: bool) -> Option<(u32, u32)> {
    let mut started = meet(table)?;
    // The room's map comes from the clock; the test's comes from its seed, to play it again.
    let map_seed = u32::try_from(seed).unwrap();
    started[0].seed = map_seed;
    if let crate::won::game::Build::Random(settings) = &mut started[0].build {
        settings.seed = map_seed;
    }
    let slot = |at: usize| if at == 0 { FROM_HOST } else { u8::try_from(at).unwrap() };
    let seats: Vec<(u8, u8)> =
        started.iter().enumerate().map(|(at, peer)| (slot(at), peer.own)).collect();
    let Machine { options, mut sim, data, mut script } = Machine::of(&started[0]);
    let people = started[0].people;
    drop(started);
    let setup = crate::computer_setup(&sim);
    let mut world = sim.world().unwrap();
    let beside = (Some(&mut *world), data.as_ref(), Some(setup));
    let (mut computers, mut running) =
        crate::scenario_players(beside, script.as_mut(), &options).unwrap();
    let mut feed = Box::<Feed>::default();
    (feed.own, feed.people, feed.hosting) = (seats[0].1, people, true);
    for &(slot, player) in &seats {
        feed.seat(slot, player);
    }
    world.set_hosting(true);
    let (mut state, mut last, mut ran, mut refused) = (seed, Last::default(), 0, 0);
    for &(_, player) in seats.iter().filter(|_| fleets) {
        fleet(&mut world, player, &mut state);
    }
    let mut rate = 20;
    while world.tick() < ticks {
        // A host slows the game for a slow machine, and the original's own runs at 120.
        if draw(&mut state, 20) == 0 {
            rate = [1, 2, 5, 10, 20, 40, 120, 255][draw(&mut state, 8)];
        }
        let (slot, player) = seats[draw(&mut state, seats.len())];
        assert!(rate > 0, "a rate that plays");
        let mut messages = vec![selection(&world, (player, slot), &mut state)];
        while messages.len() < MESSAGES {
            if fleets && draw(&mut state, 3) > 0 {
                let action = naval(&world, player, &mut state);
                messages.extend(action.into_iter().flat_map(|a| wired(&world, a, slot)));
                continue;
            }
            let kind = u8::try_from(draw(&mut state, 256)).unwrap();
            // A sender that resigned or was removed is heard no more, so that comes late.
            if ENDINGS.contains(&kind) && world.tick() < ticks / 4 * 3 {
                continue;
            }
            if draw(&mut state, 50) == 0 {
                // The game's speed, from a crawl to past a cinematic's fastest.
                let speed = [0.1f32, 0.5, 1.0, 2.5, 25.6, 32.0][draw(&mut state, 6)];
                let mut message = vec![0, 0x5f, EVERYONE, slot, 0];
                message.extend(speed.to_le_bytes());
                messages.push(message);
            } else if draw(&mut state, 30) == 0 {
                // A walk on the map that ends with a facing of any number of turns.
                let yaw = [7.0f32, -7.0, 99.0, -1e3, 3e5, -4e5][draw(&mut state, 6)];
                let side = world.map().side() as usize;
                let mut message = vec![0, 0x4d, EVERYONE, slot, 0];
                message.extend(yaw.to_le_bytes());
                message.extend((draw(&mut state, side) as f32).to_le_bytes());
                message.extend((draw(&mut state, side) as f32).to_le_bytes());
                message.extend([0, 1, 0, u8::from(draw(&mut state, 2) == 0)]);
                messages.push(message);
            } else if draw(&mut state, 4) > 0 {
                messages.extend(odd(&world, (kind, slot), &mut state));
            } else if let Some(action) = order(&world, player, &mut state) {
                let mut bytes = [0u8; lockstep::original_encode::ACTION_BYTES_MAX as usize];
                let length = lockstep::original_encode::encode(&action, slot, &mut bytes).unwrap();
                let (first, rest) = original_game::next(&bytes[..length as usize]).unwrap();
                messages.push(first.to_vec());
                messages.extend((!rest.is_empty()).then(|| rest.to_vec()));
            }
        }
        for (at, message) in messages.iter().enumerate() {
            (last.0, last.1) = (message.clone(), world.tick());
            let grant = if at + 1 == messages.len() { GRANT } else { 0 };
            let turn =
                Turn { rate, grant, checksum: at == 0, dump: false, count: 1, inputs: message };
            let mut beside = lockstep::Scenario {
                computers: computers.as_mut(),
                triggers: running.as_mut().map(|r| &mut r.triggers),
                events: None,
            };
            feed.run(&turn, (&mut world, &mut beside), &mut |_, event| {
                if let lockstep::original_feed::Event::Ran { actions, .. } = event {
                    ran += u32::from(actions.is_ok_and(|count| count > 0));
                    refused += u32::from(actions.is_err());
                }
            });
        }
    }
    assert!(world.tick() >= ticks, "played to its end");
    assert!(ran > 0, "some of the messages were orders the game takes");
    eprintln!("seed {seed}: {ran} messages ran, {refused} refused, {} units", world.units().len());
    Some((ran, refused))
}

/// Odd orders over a random map from its first minutes, then over one that starts late and
/// rich, whose buildings, techs and units are many more.
#[test]
fn odd_orders_never_stop_the_world() {
    if !data() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    let late = vec![(room::STARTING_EPOCH, 12), (room::RESOURCES, 4)];
    let seed = u64::from(asked("EE_PARTY_SEED", 1));
    for (seed, options) in [(seed, Vec::new()), (seed + 1_000, late)] {
        let table = Table { people: 2, computers: 2, options, ..Table::default() };
        let Some((ran, refused)) = play_odd(&table, seed, length(1_400), false) else { return };
        assert!(ran > 200, "{ran} messages ran");
        assert!(refused > 20, "{refused} messages refused");
    }
}

/// The same over a map, an epoch and a number of players the seed picks, each person with a
/// fleet: ships, submarines, carriers, transports and aircraft beside the map's citizens, and
/// two of three orders ones such units take (loads, landings, airports' commands).
#[test]
fn odd_orders_to_fleets_never_stop_the_world() {
    if !data() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    // Each has stopped the world once: an exploring airplane that took off from no runway, a
    // first tick shorter than half a millisecond, a wonder ordered many epochs early at a price
    // below 0, and an iceberg in a formation.
    match asked("EE_PARTY_SEED", 0) {
        0 => [1, 3, 4, 70].map(fleet_game).iter().for_each(|ran| assert!(*ran > 100, "{ran} ran")),
        seed => assert!(fleet_game(seed) > 100, "enough messages ran"),
    }
}

/// Plays the fleets' game of `seed`, its table drawn from it, and says how many messages ran.
fn fleet_game(seed: u32) -> u32 {
    let seed = 5_000 + u64::from(seed);
    let mut state = seed;
    let mut pick = |count: i32| i32::try_from(draw(&mut state, count as usize)).unwrap();
    let options = vec![
        (room::MAP_TYPE, pick(MAP_TYPES)),
        (room::MAP_SIZE, pick(3)),
        (room::STARTING_EPOCH, pick(14)),
        (room::RESOURCES, pick(5)),
    ];
    let (people, computers) = (2 + pick(3) as usize, pick(5) as usize);
    assert!(people + computers <= 8, "a room's seats");
    eprintln!("seed {seed}: {people} people, {computers} computers, options {options:?}");
    let table = Table { people, computers, options, ..Table::default() };
    play_odd(&table, seed, length(1_000), true).map_or(u32::MAX, |(ran, _)| ran)
}

/// A tick that asks for the dump has it written, with no checksum, though its checksum flag is
/// clear, as `Tick` and the guest's tick give it: a peer that waited for both wrote none.
#[test]
fn a_tick_that_asks_for_the_dump_gets_it() {
    if !data() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    let Some(started) = meet(&Table { people: 2, ..Table::default() }) else { return };
    let Machine { mut sim, .. } = Machine::of(&started[0]);
    let mut world = sim.world().unwrap();
    let mut feed = Box::<Feed>::default();
    for (checksum, dump) in [(true, false), (false, true), (true, true), (false, false)] {
        let turn = Turn { rate: 20, grant: 0, checksum, dump, count: 0, inputs: &[] };
        let (mut sums, mut dumps) = (0, 0);
        feed.run(&turn, (&mut world, &mut ()), &mut |_, event| match event {
            lockstep::original_feed::Event::Checksum(_) => sums += 1,
            lockstep::original_feed::Event::Dump(_) => dumps += 1,
            _ => {}
        });
        assert_eq!((sums, dumps), (u8::from(checksum && !dump), u8::from(dump)));
    }
}

/// The election of a new host empties every player's selection in the world and in the feed, and
/// the stamps start again (`EEAServerMigration::Execute` 0040529a, `EEClient::ResetFastSelection`
/// 004b0fe7): an order still stamped as before is dropped, one after a new selection runs.
#[test]
fn an_election_empties_every_selection() {
    if !data() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    let Some(started) = meet(&Table { people: 2, ..Table::default() }) else { return };
    let own = started[0].own;
    let Machine { mut sim, .. } = Machine::of(&started[0]);
    let mut world = sim.world().unwrap();
    let mut feed = Box::<Feed>::default();
    feed.own = own;
    feed.seat(1, own);
    let unit = world.units().iter().find(|u| u.alive && u.owner == own).expect("a start");
    let unit = unit.id.to_le_bytes();
    let select = |stamp| [&[0, 0x48, EVERYONE, 1, stamp][..], &unit].concat();
    let audience = |stamp| vec![0, 0xa1, EVERYONE, 1, stamp, 1, 0, 0, 0];
    let run = |feed: &mut Feed, world: &mut World<'_>, message: &[u8]| {
        let (rate, checksum, dump) = (20, false, false);
        let turn = Turn { rate, grant: 0, checksum, dump, count: 1, inputs: message };
        let mut said = false;
        feed.run(&turn, (world, &mut ()), &mut |_, event| {
            said |= matches!(event, lockstep::original_feed::Event::Said { .. });
        });
        said
    };
    assert!(!run(&mut feed, &mut world, &select(7)), "a selection says nothing");
    assert_eq!(world.selection(own).len(), 1, "selected");
    assert!(run(&mut feed, &mut world, &audience(7)), "the stamps agree");
    feed.migrated(&mut world);
    assert!(world.selection(own).is_empty(), "emptied");
    assert!(!run(&mut feed, &mut world, &audience(7)), "the old stamp");
    assert!(run(&mut feed, &mut world, &audience(0)), "the new one");
}

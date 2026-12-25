//! The port as a client of an original host, beyond the modules' own tests: the silence that
//! loses the host (`NESynchronousClient::Receive` lle:10052d3f), the way from losing it to
//! reconnecting (`EEClient::HandleConnectionLost` 004b0b74), the random map's inputs from the
//! options and blocks (`CreateGame` 00525fe1, `EEMStartLoading::Execute` 004bee57), and the
//! orders' queue and rate limit (`NESynchronousClient::ProcessUserInputMessage` lle:10052903).
//! Every refusal is an `Err` or a held message, never a panic.

extern crate std;

use crate::original_guest_map::{self as map, agreed, world_player};
use crate::original_guest_migration::{LOST_MS, Lost, Outcome, Quiet, SLICE_MS, Silence, Step};
use crate::original_guest_orders::{
    Error, Limiter, ORDERS_MAX, Orders, WINDOW_MORE_MAX, WINDOW_MS,
};
use crate::original_lobby::{
    BLOCK_CLOSED, BLOCK_COMPUTER, BLOCK_HUMAN, BLOCK_OBSERVER, BLOCK_OPEN, GAME_RANDOM_MAP,
    GAME_SCENARIO, GameOptions, PlayerInformation,
};
use game::command::Action;
use game::create_game::{BLOCKS, Block};
use game::group_move::{FIRST, LAST};
use std::vec::Vec;

/// A long silence in one call ends at the first loss and not past it; a count of silence under
/// the limit never loses; zero time and the largest time do nothing odd; a datagram in the middle
/// of a slice starts the slice again.
#[test]
fn silence_is_bounded_whatever_the_elapsed_time() {
    let mut silence = Silence::default();
    assert_eq!(silence.elapse(0, true), Quiet::Waiting);
    assert_eq!(silence.elapse(u32::MAX, true), Quiet::Lost, "a long stretch ends at the loss");
    for ticking in [false, true] {
        let mut silence = Silence::default();
        let quiet = silence.elapse(u32::MAX, ticking);
        assert_eq!(quiet == Quiet::Lost, ticking, "ticking {ticking}");
    }
    let mut silence = Silence::default();
    assert_eq!(silence.elapse(LOST_MS - 1, true), Quiet::Warn { left_ms: 5_000 }, "74.999 s");
    silence.heard();
    assert_eq!(silence.elapse(LOST_MS - 1, true), Quiet::Warn { left_ms: 5_000 }, "starts again");
    silence.heard();
    assert_eq!(silence.elapse(SLICE_MS / 2, true), Quiet::Waiting);
    silence.heard();
    assert_eq!(silence.elapse(SLICE_MS / 2, true), Quiet::Waiting, "half a slice, forgotten");
}

/// A client that is not ticking is never lost however long the silence, and its count starts
/// again at the limit, so a later tick makes the loss only after the next whole count.
#[test]
fn a_client_not_ticking_only_counts_and_wraps() {
    let mut silence = Silence::default();
    for _ in 0..8 {
        assert_ne!(silence.elapse(SLICE_MS, false), Quiet::Lost);
    }
    assert_eq!(silence.elapse(SLICE_MS, true), Quiet::Warn { left_ms: 65_000 }, "wrapped at 80 s");
    for _ in 0..6 {
        silence.elapse(SLICE_MS, true);
    }
    assert_eq!(silence.elapse(SLICE_MS, true), Quiet::Lost);
}

/// The way from the loss: the pause before the election is 500 ms and the election is asked
/// once the pause is over (and again while it is not answered); a client's 7 s wait ends in one
/// connection to the chosen player and no more; a new host waits for no one; the largest elapsed
/// time saturates.
#[test]
fn losing_the_host_elects_then_connects_once() {
    let mut lost = Lost::start();
    assert_eq!(lost.elapse(0), Step::Wait);
    assert_eq!(lost.elapse(u32::MAX), Step::Elect, "saturating");
    assert_eq!(lost.elapse(1), Step::Elect, "asked again until it is answered");
    lost.elected(Outcome::Join { player: 2 });
    assert!(matches!(lost, Lost::Waiting { player: 2, waited_ms: 0 }));
    assert_eq!(lost.elapse(3_000), Step::Wait);
    assert_eq!(lost.elapse(3_999), Step::Wait, "6.999 s");
    assert_eq!(lost.elapse(1), Step::Connect { player: 2 });
    assert!(matches!(lost, Lost::Connecting { player: 2, .. }));
    assert_eq!(lost.elapse(2_999), Step::Wait, "its request is answered");
    assert_eq!(lost.elapse(1), Step::Connect { player: 2 }, "or lost: asked again");
    assert_eq!(lost.elapse(u32::MAX), Step::GiveUp, "a chosen player that never answers");
    let mut host = Lost::start();
    host.elapse(500);
    host.elected(Outcome::Host { reconnects: 3 });
    assert_eq!(host.elapse(100_000), Step::Wait, "the new host waits for the others itself");
    assert_eq!(host, Lost::Hosting { reconnects: 3 });
}

fn options(map: &'static [u8]) -> GameOptions<'static> {
    GameOptions {
        custom_civilizations: 0,
        unapplied: 0,
        cheats: 0,
        difficulty: 1,
        ending_epoch: 13,
        speed: 0,
        game_type: GAME_RANDOM_MAP,
        variant: 0,
        lock_speed: 0,
        lock_teams: 0,
        map_size: 2,
        record: 0,
        resources: 4,
        reveal: 0,
        starting_epoch: 4,
        unit_limit: 200,
        victory: 1,
        wonders: 0,
        map,
    }
}

/// Blocks of the kinds in `list`, as 0x5b sends them, the rest not sent.
fn blocks(list: &[u32]) -> [Block; BLOCKS] {
    let mut made = [map::NOT_SENT; BLOCKS];
    for ((index, kind), block) in (0u32..).zip(list).zip(&mut made) {
        let sent = PlayerInformation {
            index,
            kind: *kind,
            saved_kind: BLOCK_OPEN,
            name: b"",
            unread: 0,
            colour: 0,
            team: 0,
            citizens: 5,
            ready: 0,
            local: 0,
            last: 0,
        };
        *block = map::block(&sent);
    }
    made
}

/// The script's `.rmv` is dropped in any case, only at the end and only once; a name of under
/// four bytes is kept; the seed, the resources preset and the epoch and size pass through, also
/// where the generator cannot take them (the terms refuse those, `game::agreed`); a scenario's
/// options are no random map.
#[test]
fn the_script_name_loses_one_trailing_rmv() {
    let two = blocks(&[BLOCK_HUMAN, BLOCK_COMPUTER]);
    let cases: [(&'static [u8], &[u8]); 7] = [
        (b"Continents.rmv", b"Continents"),
        (b"Continents.RMV", b"Continents"),
        (b"Continents.Rmv", b"Continents"),
        (b"a.rmv.rmv", b"a.rmv"),
        (b"rmv", b"rmv"),
        (b".rmv", b""),
        (b"x.rmvx", b"x.rmvx"),
    ];
    for (given, wanted) in cases {
        assert_eq!(agreed(&options(given), &two, 0xdead_beef).unwrap().map, wanted);
    }
    let found = agreed(&options(b"x"), &two, 0xdead_beef).unwrap();
    assert_eq!((found.seed, found.resources), (0xdead_beef, 4));
    assert_eq!((found.starting_epoch, found.map_size), (4, 2));
    for size in [6, 255, 256, u32::MAX] {
        let sized = GameOptions { map_size: size, ..options(b"x") };
        assert_eq!(agreed(&sized, &two, 1).unwrap().map_size, size, "as sent");
    }
    let scenario = GameOptions { game_type: GAME_SCENARIO, ..options(b"x.rmv") };
    assert_eq!(agreed(&scenario, &two, 1), None);
}

/// Players are the person, computer and observer blocks, numbered from 1 in block order
/// whatever lies between them, as CreateGame's seats are; sixteen blocks make sixteen players.
#[test]
fn players_are_numbered_in_block_order_skipping_other_blocks() {
    let some = blocks(&[
        BLOCK_HUMAN,
        BLOCK_CLOSED,
        BLOCK_COMPUTER,
        BLOCK_CLOSED,
        BLOCK_OPEN,
        BLOCK_OBSERVER,
        BLOCK_COMPUTER,
    ]);
    let players = |blocks: &[Block; BLOCKS]| -> [u8; BLOCKS] {
        core::array::from_fn(|at| world_player(blocks, u8::try_from(at).unwrap()).unwrap_or(0))
    };
    assert_eq!(players(&some)[..8], [1, 0, 2, 0, 0, 3, 4, 0]);
    let seats = game::create_game::seats(&some);
    for (slot, seat) in (1u8..).zip(seats.seats()) {
        assert_eq!(world_player(&some, seat.block), Some(slot), "the same seat");
    }
    assert_eq!(seats.seats().len(), 4);
    let all = blocks(&[BLOCK_COMPUTER; BLOCKS]);
    assert_eq!(players(&all)[15], 16);
}

/// The window opens at the first message; the eleven after it that fall inside `WINDOW_MS` are
/// the first and ten more; a clock that runs backwards counts as inside; at u64's far end the
/// arithmetic does not overflow.
#[test]
fn the_limiter_handles_a_backwards_clock_and_huge_times() {
    let mut limiter = Limiter::default();
    assert!(limiter.admit(10_000));
    for _ in 0..WINDOW_MORE_MAX {
        assert!(limiter.admit(9_000), "before the window's start is inside it");
    }
    assert!(!limiter.admit(10_000 + WINDOW_MS - 1), "the limit is reached");
    assert!(limiter.admit(10_000 + WINDOW_MS), "the window is over");
    let mut limiter = Limiter::default();
    assert!(limiter.admit(u64::MAX));
    assert!(limiter.admit(u64::MAX));
    assert!(limiter.admit(0));
}

/// The queue holds what its bytes allow and refuses the rest with `Full`, unchanged; what a flush
/// sends makes room again; a flush of at most 0 sends nothing; the order of sending is the order
/// of queueing.
#[test]
fn the_queue_fills_refuses_and_drains_in_order() {
    let mut orders = Orders::default();
    let mut pushed = 0u32;
    while orders.push(&Action::Concede, 1) == Ok(1) {
        pushed += 1;
        assert!(pushed <= 20_000, "bounded");
    }
    assert!(pushed >= ORDERS_MAX, "room for at least the actions it promises: {pushed}");
    assert_eq!(orders.push(&Action::Concede, 1), Err(Error::Full));
    assert_eq!(orders.waiting(), pushed, "a refusal changes nothing");
    let mut limiter = Limiter::default();
    let mut sent: Vec<Vec<u8>> = Vec::new();
    assert_eq!(orders.flush(&mut limiter, 0, 0, &mut |m| sent.push(m.to_vec())), 0);
    assert!(sent.is_empty());
    assert_eq!(orders.flush(&mut limiter, 0, 3, &mut |m| sent.push(m.to_vec())), 3);
    assert_eq!(orders.waiting(), pushed - 3);
    assert_eq!(orders.push(&Action::Concede, 1), Ok(1), "room again");
    // A window lets 1 + 10 through; the clock moving on lets the rest.
    let mut at = 1_000u64;
    while orders.waiting() > 0 {
        orders.flush(&mut limiter, at, u32::MAX, &mut |m| sent.push(m.to_vec()));
        at += WINDOW_MS;
        assert!(at < 1_000 + WINDOW_MS * 400, "drains");
    }
    assert_eq!(u32::try_from(sent.len()).unwrap(), pushed + 1);
    assert!(sent.iter().all(|m| m[1] == sent[0][1]), "the same message each time");
}

/// A move's members wait for the last: no message before it; a member listed twice counts once;
/// the last queues the selection and the move, which go out in that order; another order's
/// members the same; an order the group-move table does not map is `Unmapped`.
#[test]
fn a_moves_members_wait_for_the_last_and_go_selection_first() {
    let mut orders = Orders::default();
    let member = |unit: u32, settings: u8| Action::GroupMove {
        unit,
        x: 40,
        y: 50,
        yaw: 0,
        settings: u16::from(settings),
    };
    assert_eq!(orders.push(&member(7, FIRST), 1), Ok(0));
    assert_eq!(orders.push(&member(7, 0), 1), Ok(0), "the same unit again");
    assert_eq!(orders.push(&member(8, LAST), 1), Ok(2), "a selection and the move");
    assert_eq!(orders.waiting(), 2);
    let mut sent: Vec<Vec<u8>> = Vec::new();
    orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
    let order: Vec<u8> = sent.iter().map(|m| m[1]).collect();
    assert_eq!(order, [0x4e, 0x4d], "packed selection, then the move");
    assert_eq!(sent[0][5], 4, "two units' ids of two bytes, the repeat not counted");
    let unmapped = Action::Member { order: 0x01, unit: 1, a: 0, b: 0, marks: FIRST | LAST };
    assert_eq!(
        orders.push(&unmapped, 1),
        Err(Error::Encode(crate::original_encode::Error::Unmapped))
    );
    assert_eq!(orders.waiting(), 0, "nothing queued for it");
}

/// A right click's gather goes as the selection's sort and its members: the sort is no
/// message of the original's and queues nothing, and the members go as one packed selection and
/// one gather (0x51), as the original's client sends a right click (00403cf1).
#[test]
fn a_right_clicks_sort_sends_nothing_and_its_members_one_order() {
    let mut orders = Orders::default();
    let sort = Action::SortSelection { order: 0x51, target: 42 };
    assert_eq!(orders.push(&sort, 1), Ok(0), "no message");
    assert_eq!(orders.waiting(), 0);
    let member = |unit, marks| Action::Member { order: 0x51, unit, a: 42, b: 0, marks };
    assert_eq!(orders.push(&member(7, FIRST), 1), Ok(0));
    assert_eq!(orders.push(&member(8, LAST), 1), Ok(2), "a selection and the gather");
    let mut sent: Vec<Vec<u8>> = Vec::new();
    orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
    let kinds: Vec<u8> = sent.iter().map(|m| m[1]).collect();
    assert_eq!(kinds, [0x4e, 0x51], "packed selection, then the gather");
}

/// As the original's client sends them (`game/parity/neoee-6.log` 197.036 to 198.674): the
/// selection once, then each move on it alone; every message carries the selection stamp at
/// byte 4, which each selection raises (`EEClient::HandleUserInput` 004b0aa3: 0x4e with 1, the
/// moves after it with 1). A unit selected alone for another order (0x48) is the host's
/// selection after it, so a move on that unit sends no selection again, stamped 2.
#[test]
fn a_selection_goes_once_and_every_message_carries_its_stamp() {
    let mut orders = Orders::default();
    let member = |unit: u32, settings: u8| Action::GroupMove {
        unit,
        x: 67f32.to_bits(),
        y: 60f32.to_bits(),
        yaw: 0,
        settings: u16::from(settings),
    };
    let unit = 0x0100_0005;
    assert_eq!(orders.push(&member(unit, FIRST | LAST), 1), Ok(2), "a selection and the move");
    assert_eq!(orders.push(&member(unit, FIRST | LAST), 1), Ok(1), "the move alone");
    assert_eq!(orders.push(&Action::Explore { unit }, 1), Ok(2), "0x48 and the order");
    // The 0x48 left the unit alone selected on the host: the move on it sends no selection.
    assert_eq!(orders.push(&member(unit, FIRST | LAST), 1), Ok(1), "the move alone");
    let mut sent: Vec<Vec<u8>> = Vec::new();
    orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
    let kinds: Vec<(u8, u8)> = sent.iter().map(|m| (m[1], m[4])).collect();
    assert_eq!(
        kinds,
        [(0x4e, 1), (0x4d, 1), (0x4d, 1), (0x48, 2), (0x79, 2), (0x4d, 2)],
        "the selections once each, the stamps raised by them"
    );
}

/// A rally never leaves without a selection holding its building, which the original's
/// `Execute` (004be5fc) reads without a check: with two buildings selected, an order on one
/// leaves it alone selected on the host, so the rally sends the person's selection again; one
/// building selected is not selected again for its order, nor for the rally after it; a rally on
/// a building the host does not hold selects it; so does one after a look at another player's
/// unit or after a migration; and one waiting for a building that died is dropped.
#[test]
fn a_rally_always_has_its_building_selected() {
    let mut orders = Orders::default();
    orders.set_player(1);
    let unit = |n: u32| 0x0100_0000 | n;
    let rally = |n: u32| Action::SetRally { building: unit(n), tile: (3, 4), target: u32::MAX };
    let train = |n: u32| Action::Produce { named: unit(n), tech: 9000, five: false };
    let select = |n: u32| Action::Select { unit: unit(n) };
    let flush = |orders: &mut Orders| {
        let mut kinds: Vec<u8> = Vec::new();
        orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| kinds.push(m[1]));
        kinds
    };
    let push = |orders: &mut Orders, actions: &[Action]| {
        for action in actions {
            orders.push(action, 1).unwrap();
        }
    };
    push(&mut orders, &[select(3), select(4), train(3), rally(3), Action::DeleteLeader]);
    assert_eq!(flush(&mut orders), [0x4e, 0x52, 0x66, 0x5c], "both stay");
    push(&mut orders, &[Action::Unselect { unit: unit(4) }, train(3), rally(3)]);
    assert_eq!(flush(&mut orders), [0x49, 0x52, 0x66], "one selected once");
    push(&mut orders, &[rally(9)]);
    assert_eq!(flush(&mut orders), [0x48, 0x66], "a building the host does not hold");
    push(&mut orders, &[Action::Select { unit: 0x0200_0001 }, rally(3)]);
    assert_eq!(flush(&mut orders), [0x48, 0x48, 0x66], "after a look");
    orders.migrated();
    push(&mut orders, &[rally(3), rally(3)]);
    assert_eq!(flush(&mut orders), [0x48, 0x66, 0x66], "after a migration");
    let queued = game::command::Queued::Rally { tile: (3, 4), target: u32::MAX };
    push(&mut orders, &[rally(3), Action::Queue { unit: unit(3), order: queued }, train(3)]);
    assert_eq!(orders.forget_gone(&|_| true), 0, "a building that stands keeps them");
    assert_eq!(orders.forget_gone(&|id| id != unit(3)), 2, "both rallies of a dead one");
    assert_eq!(flush(&mut orders), [0x48, 0x52], "the rest still goes whole");
}

/// A cast's `Execute` (004b455d) asks only the selection as it stands, so a cast after an order
/// that left another unit selected on the host sends the person's selection again, one that finds
/// it as told sends the cast alone, and one naming a caster never selected selects it.
#[test]
fn a_cast_always_has_its_caster_selected() {
    let mut orders = Orders::default();
    orders.set_player(1);
    let unit = |n: u32| 0x0100_0000 | n;
    let cast = |n: u32| Action::Cast { unit: unit(n), tech: 1018, tile: (3, 4) };
    let on = |n: u32| Action::CastOn { unit: unit(n), tech: 1019, target: 9, tile: (3, 4) };
    let train = Action::Produce { named: unit(4), tech: 9000, five: false };
    let mut sent = |actions: &[Action]| {
        for action in actions {
            orders.push(action, 1).unwrap();
        }
        let mut kinds: Vec<u8> = Vec::new();
        orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| kinds.push(m[1]));
        kinds
    };
    let select = |n: u32| Action::Select { unit: unit(n) };
    assert_eq!(sent(&[cast(3), on(3)]), [0x48, 0x75, 0x75], "the named caster selected once");
    assert_eq!(
        sent(&[select(3), select(4), train, cast(3)]),
        [0x76, 0x52, 0x75],
        "one added, both stay"
    );
    let build = Action::Construct { unit: unit(4), target: 7 };
    let kinds = sent(&[build, on(3)]);
    assert_eq!(kinds.last(), Some(&0x75), "the cast last");
    assert_eq!(kinds[kinds.len() - 2], 0x4e, "the person's selection again before it");
}

/// Orders the original's interface sends once for the whole selection (`ExecuteCommand`
/// 00658176, `ButtonUp` 006573d3, `PlaceBuildingAtPoint` 004017e3) go once, with no selection
/// of their own, and read back as the same order to every selected unit; to some of the
/// selection, each goes on its own; and the person's selection is told again after that.
#[test]
fn an_order_to_the_whole_selection_is_one_message() {
    use crate::original_orders::{NO_ACTIONS, Selections};
    let unit = |n: u32| 0x0100_0000 | n;
    let kinds: [fn(u32) -> Action; 9] = [
        |unit| Action::Stop { unit },
        |unit| Action::Delete { unit },
        |unit| Action::SetBehavior { unit, stance: 2 },
        |unit| Action::Lock { unit, locked: true },
        |unit| Action::Disband { unit },
        |unit| Action::SelfDestruct { unit },
        |airport| Action::ClearAirport { airport },
        |airport| Action::IncrementRallyTimer { airport, queue: 2 },
        |airport| Action::AirportCommand {
            airport,
            command: 8,
            tile: (12, 30),
            target: None,
            append: false,
        },
    ];
    for kind in kinds {
        let mut orders = Orders::default();
        orders.set_player(1);
        for n in [3, 4, 5] {
            orders.push(&Action::Select { unit: unit(n) }, 1).unwrap();
        }
        let run = [3, 4, 5].map(|n| kind(unit(n)));
        assert_eq!(orders.push_run(&run, 1), (3, Ok(2)), "{:?}", run[0]);
        let mut sent: Vec<Vec<u8>> = Vec::new();
        orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
        assert_eq!(sent.len(), 2, "the selection and the order");
        let (mut selections, mut read) = (Selections::default(), Vec::new());
        for message in &sent {
            let mut actions = NO_ACTIONS;
            let count = selections.apply(1, message, &mut actions).unwrap();
            read.extend_from_slice(&actions[..count as usize]);
        }
        assert_eq!(read[read.len() - 3..], run, "every selected unit");
        // Two of the three: each alone, and then all three are selected again.
        assert_eq!(orders.push_run(&run[..2], 1).0, 1, "not the whole selection");
        assert_eq!(orders.push_run(&run[1..2], 1).0, 1, "nor this");
        assert_eq!(orders.push_run(&run, 1).0, 3, "the whole again");
        sent.clear();
        orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
        let types: Vec<u8> = sent.iter().map(|m| m[1]).collect();
        let order = types[types.len() - 1];
        assert_eq!(types[..4], [0x48, order, 0x48, order], "each selected for its own");
        assert!(types.len() > 5, "the person's selection again: {types:x?}");
    }
}

/// The tributes the diplomacy form's OK gives one player go as one message, food, gold, iron,
/// stone and wood at 5 to 21 and the receiver at 25 (`EEMPayTribute` 005c5e67), another
/// player's as another; a stance after them goes on its own.
#[test]
fn a_row_of_tributes_is_one_message() {
    let give = |to, resource, amount| Action::Tribute { to, resource, amount };
    let run = [
        give(2, 2, 100),
        give(2, 3, 200),
        give(2, 6, 300),
        give(3, 5, 400),
        Action::SetStance { other: 3, war: false },
    ];
    let mut orders = Orders::default();
    orders.set_player(1);
    let (mut rest, mut taken) = (&run[..], Vec::new());
    while !rest.is_empty() {
        let (count, queued) = orders.push_run(rest, 1);
        assert_eq!(queued, Ok(1), "one message");
        taken.push(count);
        rest = &rest[count..];
    }
    assert_eq!(taken, [3, 1, 1]);
    let mut sent: Vec<Vec<u8>> = Vec::new();
    orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
    let row = |message: &[u8]| {
        let word = |at: usize| u32::from_le_bytes(message[at..at + 4].try_into().unwrap());
        ([5, 9, 13, 17, 21].map(word), message[25])
    };
    assert_eq!((sent[0][1], sent[0].len(), row(&sent[0])), (0x44, 26, ([100, 0, 300, 0, 200], 2)));
    assert_eq!((sent[1][1], sent[1].len(), row(&sent[1])), (0x44, 26, ([0, 400, 0, 0, 0], 3)));
    assert_eq!((sent.len(), sent[2][1]), (3, 0x99));
    // The same resource twice is two tributes.
    assert_eq!(orders.push_run(&[give(2, 2, 1), give(2, 2, 1)], 1).0, 1);
}

/// A placement goes bare on the person's selection, a unit trained or dropped at one of the
/// selected buildings too, each after an order that left the host another selection; a building
/// outside the selection is selected alone, as is one an order is for alone (`push_on`).
#[test]
fn placements_and_production_keep_the_selection() {
    let mut orders = Orders::default();
    orders.set_player(1);
    let unit = |n: u32| 0x0100_0000 | n;
    let flush = |orders: &mut Orders| {
        let mut kinds: Vec<u8> = Vec::new();
        orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| kinds.push(m[1]));
        kinds
    };
    let place = Action::PlaceBuilding { x: 0, y: 0, tech: 5007, shift: false };
    let train = |n: u32| Action::Produce { named: unit(n), tech: 9000, five: true };
    let cancel = Action::Unproduce { named: unit(4), tech: 9000, five: false };
    for n in [3, 4] {
        orders.push(&Action::Select { unit: unit(n) }, 1).unwrap();
    }
    for action in [place, train(3), cancel] {
        orders.push(&action, 1).unwrap();
    }
    assert_eq!(flush(&mut orders), [0x4e, 0x56, 0x52, 0x53], "one message each");
    orders.push(&train(9), 1).unwrap();
    assert_eq!(flush(&mut orders), [0x48, 0x52], "a building not selected, alone");
    orders.push(&place, 1).unwrap();
    let again = flush(&mut orders);
    assert_eq!(again.last(), Some(&0x56), "the placement");
    assert!(again.len() > 1, "after the person's selection");
    orders.push_on(unit(3), &train(3), 1).unwrap();
    assert_eq!(flush(&mut orders), [0x48, 0x52], "for that building alone");
}

/// A load waiting for its turn is dropped when the passenger it names is gone, which the
/// original's `Execute` would read through a null; one of the whole selection stays.
#[test]
fn a_load_naming_a_gone_passenger_is_not_sent() {
    let mut orders = Orders::default();
    orders.set_player(1);
    orders.push(&Action::Load { unit: 7, transport: 9 }, 1).unwrap();
    assert_eq!(orders.forget_gone(&|_| true), 0, "both stand");
    assert_eq!(orders.forget_gone(&|id| id != 7), 1, "the passenger went");
    let mut kinds: Vec<u8> = Vec::new();
    orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| kinds.push(m[1]));
    assert!(!kinds.contains(&0x67), "no load: {kinds:x?}");
}

/// Smart farmers with Shift carries the Shift byte at 9, as the original's right click copies
/// it (00403cf1), though `Execute` never reads it; without Shift the byte is 0.
#[test]
fn smart_farmers_carry_shifts_byte() {
    for shift in [0u8, 1] {
        let mut orders = Orders::default();
        let member = Action::Member {
            order: 0x8f,
            unit: 7,
            a: 42,
            b: u32::from(shift),
            marks: FIRST | LAST,
        };
        assert_eq!(orders.push(&member, 1), Ok(2), "a selection and the order");
        let mut sent: Vec<Vec<u8>> = Vec::new();
        orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
        assert_eq!(sent[1][1], 0x8f, "smart farmers");
        assert_eq!(sent[1][5..10], [42, 0, 0, 0, shift], "the granary and Shift's byte");
    }
}

/// Each selection change goes when the frame's orders go, as the original's interface sends it
/// (`game/parity/neoee-6.log`: a box's 0x4e, the moves alone after it, 0x4b, 0x48 for a click):
/// a box of several, select units (0x4e); nothing, unselect all (0x4b); one, select unit
/// (0x48); one more, always add (0x76); one taken out, add unit (0x49); another player's unit,
/// a look, select unit at once; and an order after a change sends the change first.
#[test]
fn each_selection_change_goes_as_the_originals_interface_sends_it() {
    let mut orders = Orders::default();
    orders.set_player(1);
    let unit = |n: u32| 0x0100_0000 | n;
    let mut sent: Vec<Vec<u8>> = Vec::new();
    let mut flush = |orders: &mut Orders| {
        sent.clear();
        orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
        sent.iter().map(|m| m[1]).collect::<Vec<u8>>()
    };
    for n in [3, 4, 5] {
        assert_eq!(orders.push(&Action::Select { unit: unit(n) }, 1), Ok(0), "gathered");
    }
    assert_eq!(flush(&mut orders), [0x4e], "a box");
    let walk = |n: u32, marks: u8| Action::GroupMove {
        unit: unit(n),
        x: 0,
        y: 0,
        yaw: 0,
        settings: u16::from(marks),
    };
    for (n, marks) in [(3, FIRST), (4, 0), (5, LAST)] {
        orders.push(&walk(n, marks), 1).unwrap();
    }
    assert_eq!(flush(&mut orders), [0x4d], "the move alone on the selection told");
    for n in [3, 4, 5] {
        orders.push(&Action::Unselect { unit: unit(n) }, 1).unwrap();
    }
    assert_eq!(flush(&mut orders), [0x4b], "nothing left");
    orders.push(&Action::Select { unit: unit(7) }, 1).unwrap();
    assert_eq!(flush(&mut orders), [0x48], "a click");
    orders.push(&Action::Select { unit: unit(8) }, 1).unwrap();
    assert_eq!(flush(&mut orders), [0x76], "Shift and a click");
    orders.push(&Action::Unselect { unit: unit(8) }, 1).unwrap();
    assert_eq!(flush(&mut orders), [0x49], "Control and a click on a selected unit");
    orders.push(&Action::Select { unit: unit(9) }, 1).unwrap();
    assert_eq!(orders.push(&Action::Explore { unit: unit(9) }, 1), Ok(3), "the change first");
    assert_eq!(flush(&mut orders), [0x76, 0x48, 0x79]);
    assert_eq!(orders.push(&Action::Select { unit: 0x0200_0001 }, 1), Ok(1), "a look at once");
    assert_eq!(flush(&mut orders), [0x48]);
}

/// With the person's gesture (`Action::Gesture`) the change goes as the original's own message:
/// a box over nothing as the empty select units (0x4e, the owner and 0xff, as neoee-6 207.609
/// shows: `0201ff`), a Shift box as add units (0x4f) with the box's units, a saved group's
/// create (0x83) and select with the camera flag (0x84), and a Shift-click into an empty
/// selection as always add (0x76).
#[test]
fn a_gesture_sends_the_originals_own_message() {
    let mut orders = Orders::default();
    orders.set_player(1);
    let unit = |n: u32| 0x0100_0000 | n;
    let mut sent: Vec<Vec<u8>> = Vec::new();
    let mut flush = |orders: &mut Orders| {
        sent.clear();
        orders.flush(&mut Limiter::default(), 0, u32::MAX, &mut |m| sent.push(m.to_vec()));
        sent.clone()
    };
    let gesture = |message, value| Action::Gesture { message, value };
    orders.push(&gesture(0x4e, u32::MAX), 1).unwrap();
    let boxed = flush(&mut orders);
    assert_eq!(boxed.len(), 1, "one message");
    assert_eq!(boxed[0][1..], [0x4e, EVERYONE_SLOT, 1, 1, 2, 1, 0xff], "the empty box, stamped 1");
    orders.push(&gesture(0x76, unit(5)), 1).unwrap();
    orders.push(&Action::Select { unit: unit(5) }, 1).unwrap();
    let shifted = flush(&mut orders);
    assert_eq!((shifted[0][1], shifted[0][5]), (0x76, 5), "Shift and a click into nothing");
    for n in [6, 7] {
        orders.push(&gesture(0x4f, unit(n)), 1).unwrap();
        orders.push(&Action::Select { unit: unit(n) }, 1).unwrap();
    }
    let added = flush(&mut orders);
    assert_eq!((added.len(), added[0][1], added[0][5]), (1, 0x4f, 4), "the box's two units");
    orders.push(&gesture(0x83, 3), 1).unwrap();
    assert_eq!(flush(&mut orders)[0][1..6], [0x83, EVERYONE_SLOT, 1, 3, 3], "create group 3");
    orders.push(&gesture(0x84, 3 | 1 << 8), 1).unwrap();
    let select = flush(&mut orders);
    assert_eq!(select[0][1], 0x84, "select group 3");
    assert_eq!(select[0][5..7], [3, 1], "the group and the camera flag");
}

/// The broadcast slot's byte in a header (`EVERYONE`).
const EVERYONE_SLOT: u8 = 0xff;

fn host_bytes(message: &crate::original_engine::Engine<'_>) -> Vec<u8> {
    use crate::original_engine::{self as engine, EVERYONE, FROM_HOST, Route};
    let mut bytes = [0u8; 600];
    let route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };
    let length = engine::encode(route, message, &mut bytes).unwrap();
    bytes[..length as usize].to_vec()
}

/// Whatever a host (or anyone on its port) sends, the guest returns an `Err` or hears nothing,
/// and never panics: every type byte at several lengths with several fills, to a guest that has
/// not been admitted, one admitted as slot 3, one that ran a pre-game tick, and one that has sent
/// its reconnection request, then asked the way a caller does after (elapse, election, input).
#[test]
fn a_hosts_malformed_datagrams_never_panic() {
    use crate::original_engine::Engine;
    use crate::original_guest::{Config, Guest, Outbox};
    let config = Config {
        name: b"Alice",
        version: b"v2.00.3750",
        content: 1,
        behind_firewall: false,
        attempts: 3,
        neoee: false,
    };
    let welcome = Engine::ConnectionResponse {
        result: 1,
        unread: 2,
        slot: 3,
        tick: 9,
        version: b"v2.00.3750",
    };
    let welcome = host_bytes(&welcome);
    let pre_game = Engine::Tick {
        number: 9,
        ticks: 0xff,
        unread: 20,
        checksum: false,
        dump: false,
        count: 0,
        messages: &[],
    };
    let pre_game = host_bytes(&pre_game);
    let mut fill = 0x1357_2468u32;
    for state in 0..4 {
        for kind in 0..=255u8 {
            for length in [0usize, 1, 3, 4, 5, 8, 9, 12, 16, 22, 40, 90, 576, 700] {
                for pattern in 0..3 {
                    let mut bytes = std::vec![0u8; length];
                    for byte in &mut bytes {
                        fill = fill.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        *byte = match pattern {
                            0 => 0,
                            1 => 0xff,
                            _ => u8::try_from((fill >> 20) & 0xff).unwrap(),
                        };
                    }
                    if length > 1 {
                        bytes[1] = kind;
                    }
                    let mut guest = Guest::new(config);
                    let mut out = Outbox::default();
                    if state >= 1 {
                        guest.receive(&welcome, &mut out).unwrap();
                    }
                    if state >= 2 {
                        guest.receive(&pre_game, &mut Outbox::default()).unwrap();
                    }
                    if state == 3 {
                        guest.reconnect(&mut Outbox::default());
                    }
                    let _ = guest.receive(&bytes, &mut Outbox::default());
                    let _ = guest.elapse(1_000, &mut Outbox::default());
                    let _ = guest.elect(&|_| false);
                    let _ = guest.input(&bytes, &mut Outbox::default());
                }
            }
        }
    }
}

//! The host's running game (`original_server_game`) one message at a time, with the original's
//! bytes built by hand (`notes/neoee_host.md` 3 to 6) instead of through the port's own
//! client
//! as `original_server_tests` does: the tick grants and the keep-alive (`SendCommunicationsTick`
//! lle:10054ab8, `TuneForSlowNetwork` lle:100551b1), the checksum vote (`LogChecksumResponse`
//! lle:10054154), pauses (`PauseGame` lle:1005449f, `UnpauseGame` lle:10055789, `Main`'s wait
//! lle:1005581d), leaving and booting (`RemovePlayerFromGameInProgress` lle:1005499e,
//! `BootAllLaggers` lle:10053ea0, `EEServer::RemovePlayer` 004c2ff7), the room's options and
//! seats sent to a joiner (`EEHost::HandleClientConnectionRequest` 004c26ff), and malformed or
//! oversized datagrams, which must be an `Err` or dropped and never a panic. No sockets: the
//! datagrams go in and out of memory.

extern crate std;

use crate::original_engine::{self as engine, EVERYONE, Engine, FROM_HOST, Route};
use crate::original_game;
use crate::original_join;
use crate::original_lobby::{self as lobby, GameOptions, Lobby, PlayerInformation};
use crate::original_server::{
    CHECKSUM_FIRST, CLIENT_SLOTS, Client, Config, DATAGRAM_BYTES_MAX, Heard, INPUT_BYTES_MAX,
    Outbox, PAUSE, PAUSE_RESPONSE, Phase, QUEUE_BYTES, Removal, SEND_INTERVAL_MS, Server,
    TICK_BYTES_MAX, TICK_HEADER_BYTES, To, UNPAUSE, UNPAUSE_RESPONSE, Vote, WAIT_RETRIES_MAX,
    WAIT_RETRY_MS, WAITING_INTERVAL_MS,
};
use crate::original_server_game::{INTERVAL_MAX_MS, PARTING_PERIOD_MS, PARTING_REPEATS, slot_bit};
use std::boxed::Box;
use std::vec::Vec;

const VERSION: &[u8] = b"v2.00.3750";
const CONTENT: u32 = 0x140f_4ea6;
const NAMES: [&[u8]; 5] = [b"Host", b"Alice", b"Bob", b"Carol", b"Erin"];
/// StopActiveGroup (0x8a), five bytes: a fixed-size order.
const STOP: [u8; 5] = [0, 0x8a, EVERYONE, 0, 0];
const RATE: u8 = 20;
const GRANT: u8 = 7;

const OPTIONS: GameOptions<'static> = GameOptions {
    custom_civilizations: 0,
    unapplied: 0,
    cheats: 0,
    difficulty: 1,
    ending_epoch: 14,
    speed: 0,
    game_type: lobby::GAME_SCENARIO,
    variant: 1,
    lock_speed: 1,
    lock_teams: 0,
    map_size: 0,
    record: 0,
    resources: 0,
    reveal: 0,
    starting_epoch: 0,
    unit_limit: 200,
    victory: 1,
    wonders: 0,
    map: b"probe.scn",
};

fn blocks(people: usize) -> [PlayerInformation<'static>; 16] {
    core::array::from_fn(|index| {
        let human = index < people;
        PlayerInformation {
            index: u32::try_from(index).unwrap(),
            kind: if human { lobby::BLOCK_HUMAN } else { lobby::BLOCK_CLOSED },
            saved_kind: lobby::BLOCK_OPEN,
            name: if human { NAMES[index] } else { b"" },
            unread: 0,
            colour: u32::try_from(index).unwrap(),
            team: 0,
            citizens: 5,
            ready: u8::from(index == 0),
            local: 0,
            last: u8::from(!human),
        }
    })
}

fn config(people: usize) -> Config<'static> {
    Config {
        options: OPTIONS,
        blocks: blocks(people),
        seed: 77,
        host_address: b"10.0.0.1",
        version: VERSION,
        content: CONTENT,
        rate: RATE,
        grant: GRANT,
        interval_ms: SEND_INTERVAL_MS,
        first_number: 5,
    }
}

/// The peer a test gives network slot `slot`.
fn peer_of(slot: u8) -> u32 {
    100 + u32::from(slot)
}

/// A host in a running game with `people` people (the host and `people - 1` clients in slots 1
/// up, playing world players 2 up), as the start leaves it once everyone has acknowledged.
fn running(people: usize) -> Box<Server<'static>> {
    let mut server = Box::new(Server::new(config(people)));
    for slot in 1..people {
        let slot = u8::try_from(slot).unwrap();
        server.clients[usize::from(slot)] = Some(Client {
            peer: peer_of(slot),
            block: slot,
            name: [0; 64],
            name_length: 0,
            version: [0; engine::TEXT_BYTES_MAX as usize],
            version_length: 0,
            address: [0; 64],
            address_length: 0,
            firewalled: false,
            player: slot + 1,
            on_screen: true,
            completing: None,
            answering: true,
            lacking: 0,
        });
    }
    server.phase = Phase::Running;
    server.start_number = Some(0);
    server.own_player = 1;
    server.players = u8::try_from(people).unwrap();
    server.more_than_one = people > 1;
    server
}

fn bytes_of(route: Route, message: &Engine<'_>) -> Vec<u8> {
    let mut bytes = [0u8; 600];
    let length = engine::encode(route, message, &mut bytes).unwrap();
    bytes[..length as usize].to_vec()
}

/// A client's 0x27 for tick `number`.
fn tick_response(slot: u8, number: u32) -> Vec<u8> {
    let route = Route { for_slot: FROM_HOST, from_slot: slot };
    let message =
        Engine::TickResponse { first: number + 1, number, second: 1, count: 0, messages: &[] };
    bytes_of(route, &message)
}

/// A client's 0x32 for tick `number`.
fn checksum_report(slot: u8, number: u32, value: u32) -> Vec<u8> {
    let route = Route { for_slot: FROM_HOST, from_slot: slot };
    bytes_of(route, &Engine::WorldChecksumResponse { first: number, second: value })
}

/// A client's answer to a pause or unpause with id `id`: the kind, then the id.
fn wait_answer(kind: u8, slot: u8, id: u32) -> Vec<u8> {
    let mut bytes = [0u8; 12];
    bytes[1..4].copy_from_slice(&[kind, FROM_HOST, slot]);
    bytes[4..8].copy_from_slice(&id.to_le_bytes());
    bytes[8..12].copy_from_slice(&id.to_le_bytes());
    bytes.to_vec()
}

/// Delivers `bytes` from the client in `slot`.
fn deliver(server: &mut Server<'static>, slot: u8, bytes: &[u8]) -> (Heard, Outbox) {
    let mut out = Outbox::default();
    let heard = server.receive(peer_of(slot), bytes, b"10.0.0.9", &mut out).unwrap();
    (heard, out)
}

/// One send period: the tick, the keep-alive or whatever the host sends.
fn period(server: &mut Server<'static>) -> (Heard, Outbox) {
    let mut out = Outbox::default();
    let heard = server.elapse(SEND_INTERVAL_MS, &mut out);
    (heard, out)
}

/// The kind bytes of what `out` holds, in order.
fn kinds(out: &Outbox) -> Vec<u8> {
    out.iter().map(|(_, bytes)| bytes[1]).collect()
}

/// The first datagram of `kind` in `out`.
fn find(out: &Outbox, kind: u8) -> Option<(To, Vec<u8>)> {
    out.iter().find(|(_, bytes)| bytes[1] == kind).map(|(to, bytes)| (to, bytes.to_vec()))
}

/// Every client slot acknowledges the tick `out` holds, if any, and the one that may go at once
/// when the last of them answers.
fn acknowledge_all(server: &mut Server<'static>, out: &Outbox) {
    let mut tick = find(out, engine::TICK);
    for _ in 0..4 {
        let Some((_, bytes)) = tick.take() else { return };
        let (_, Engine::Tick { number, .. }) = engine::decode(&bytes).unwrap() else { panic!() };
        for slot in 1..=CLIENT_SLOTS {
            if server.peer(slot).is_some() {
                let (_, next) = deliver(server, slot, &tick_response(slot, number));
                tick = tick.or(find(&next, engine::TICK));
            }
        }
    }
    panic!("a tick goes at once for each answer");
}

/// The queue's inputs, back to back, as lobby or game messages: `(kind, for, from)`.
fn queued(server: &Server<'static>) -> Vec<(u8, u8, u8)> {
    let mut rest = &server.queue[..server.queued as usize];
    let mut found = Vec::new();
    while !rest.is_empty() {
        let (message, after) = original_game::next(rest).unwrap();
        found.push((message[1], message[2], message[3]));
        rest = after;
    }
    found
}

/// A period before the interval is up sends nothing; at the interval the tick goes to every
/// slot with the grant and the rate, numbered from the config's first number; the next tick
/// waits for every acknowledgement, with a keep-alive (0x3a) meanwhile; and from tick 40 on a
/// tick asks for a checksum, only when more than one person plays.
#[test]
fn ticks_go_each_period_with_the_grant_and_wait_for_acknowledgements() {
    let mut server = running(3);
    let mut out = Outbox::default();
    let heard = server.elapse(SEND_INTERVAL_MS - 1, &mut out);
    assert_eq!((out.count, heard.tick), (0, None), "not yet");
    let heard = server.elapse(1, &mut out);
    assert_eq!(out.count, 1);
    let (to, bytes) = out.iter().next().unwrap();
    assert_eq!(to, To::Slots(slot_bit(1) | slot_bit(2)));
    let (route, tick) = engine::decode(bytes).unwrap();
    assert_eq!(route, Route { for_slot: EVERYONE, from_slot: FROM_HOST });
    let expected = Engine::Tick {
        number: 5,
        ticks: GRANT,
        unread: RATE,
        checksum: false,
        dump: false,
        count: 0,
        messages: &[],
    };
    assert_eq!(tick, expected);
    assert_eq!(heard.tick.map(|t| (t.number, t.ticks, t.count)), Some((5, GRANT, 0)));
    // No acknowledgement: the next two periods are keep-alives.
    for _ in 0..2 {
        let (heard, out) = period(&mut server);
        assert_eq!(kinds(&out), [engine::SERVER_IS_ALIVE]);
        assert_eq!(heard.tick, None, "no tick runs");
    }
    // One of two acknowledging is still late.
    deliver(&mut server, 1, &tick_response(1, 5));
    let (_, out) = period(&mut server);
    assert_ne!(kinds(&out), [engine::TICK], "slot 2 is late");
    let (heard, _) = deliver(&mut server, 2, &tick_response(2, 5));
    assert_eq!(heard.tick.map(|t| t.number), Some(6), "the next at once, once all answered");
}

/// The checksum flag: off before tick 40, on from it with more than one person, never alone;
/// the tick after a vote's dump grants nothing.
#[test]
fn checksums_are_asked_from_tick_forty_and_only_among_several() {
    for (people, asked) in [(3usize, true), (1, false)] {
        let mut server = running(people);
        server.next_number = CHECKSUM_FIRST - 1;
        let (heard, _) = period(&mut server);
        assert!(!heard.tick.unwrap().checksum, "tick 39 does not ask");
        for slot in 1..people {
            let slot = u8::try_from(slot).unwrap();
            deliver(&mut server, slot, &tick_response(slot, CHECKSUM_FIRST - 1));
        }
        let (heard, _) = period(&mut server);
        let tick = heard.tick.unwrap();
        assert_eq!((tick.number, tick.checksum, tick.dump), (CHECKSUM_FIRST, asked, false));
    }
}

/// Three people: reports that all agree close the ballot with no removal.
#[test]
fn a_vote_where_everyone_agrees_marks_no_one() {
    let mut server = running(3);
    assert_eq!(server.checksummed(41, 0xabcd).agreed, None, "one report");
    let (heard, _) = deliver(&mut server, 1, &checksum_report(1, 41, 0xabcd));
    assert_eq!((heard.agreed, heard.vote), (None, None), "two reports of three");
    let (heard, _) = deliver(&mut server, 2, &checksum_report(2, 41, 0xabcd));
    assert_eq!((heard.agreed, heard.vote), (Some(41), None));
    assert_eq!(server.out_of_sync, None);
    assert!(server.ballots.iter().all(Option::is_none), "the ballot is closed");
}

/// One value differing from two that agree marks its reporter, and the next period sends the
/// dump tick (0x26 asking for a checksum and the dump, granting no physics ticks); the marked
/// client is then removed (booted and out of sync) with a 0x2b for its world player in the
/// following tick.
#[test]
fn the_minority_is_marked_dumped_and_removed() {
    let mut server = running(3);
    server.next_number = 50;
    server.checksummed(49, 1);
    deliver(&mut server, 1, &checksum_report(1, 49, 1));
    let (heard, _) = deliver(&mut server, 2, &checksum_report(2, 49, 2));
    assert_eq!(heard.vote, Some(Vote { number: 49, out_of_sync: slot_bit(2) }));
    assert_eq!(server.out_of_sync, Some(slot_bit(2)));
    let (heard, out) = period(&mut server);
    let (_, bytes) = find(&out, engine::TICK).unwrap();
    let (_, tick) = engine::decode(&bytes).unwrap();
    let Engine::Tick { number, ticks, checksum, dump, .. } = tick else { panic!() };
    assert_eq!((number, ticks, checksum, dump), (50, 0, true, true), "the dump tick");
    let tick = heard.tick.unwrap();
    assert_eq!((tick.checksum, tick.dump), (false, true), "the host dumps, not reports");
    let gone = Removal { slot: 2, out_of_sync: true, exiting: false, booted: true };
    assert_eq!(heard.removed, Some(gone));
    assert_eq!(server.peer(2), None);
    assert_eq!(server.players, 2);
    assert_eq!(queued(&server), [(engine::REMOVE_PLAYER, EVERYONE, FROM_HOST)]);
    let (_, Engine::RemovePlayer { slot, out_of_sync, exiting, booted }) =
        engine::decode(&server.queue[..server.queued as usize]).unwrap()
    else {
        panic!("a 0x2b")
    };
    assert_eq!((slot, out_of_sync, exiting, booted), (3, true, false, true), "world player 3");
    assert_eq!(server.out_of_sync, None, "the vote is spent");
}

/// A client a vote removes still gets the dump's tick, by its peer as its slot is gone, so that it
/// writes its dump: again each period until it answers, or a bounded number of times, and with
/// the tick before when it had not acknowledged that one.
#[test]
fn a_removed_client_is_sent_the_dumps_tick() {
    for (answers, behind) in [(true, false), (false, false), (true, true)] {
        let mut server = running(2);
        server.next_number = 48;
        let (_, out) = period(&mut server);
        let number = server.sent.unwrap().number;
        if !behind {
            acknowledge_all(&mut server, &out);
        }
        let last = server.sent.unwrap().number;
        server.checksummed(number, 1);
        let (heard, _) = deliver(&mut server, 1, &checksum_report(1, number, 2));
        assert!(heard.vote.is_some(), "out of sync");
        let numbers = |out: &Outbox| -> Vec<(u32, bool)> {
            out.iter()
                .filter(|(to, bytes)| *to == To::Peer(peer_of(1)) && bytes[1] == engine::TICK)
                .map(|(_, bytes)| match engine::decode(bytes).unwrap().1 {
                    Engine::Tick { number, dump, .. } => (number, dump),
                    _ => panic!("a tick"),
                })
                .collect()
        };
        let (heard, out) = period(&mut server);
        assert!(heard.removed.is_some() && server.peer(1).is_none(), "in no slot any more");
        let mut wanted = std::vec![(last + 1, true)];
        if behind {
            wanted.insert(0, (last, false));
        }
        assert_eq!(numbers(&out), wanted, "the dump's tick all the same");
        let mut again = 0;
        for at in 0..u32::from(PARTING_REPEATS) + 5 {
            if answers && at == 3 {
                let (heard, _) = deliver(&mut server, 1, &tick_response(1, last + 1));
                assert_eq!(heard, Heard::default(), "nobody's answer");
            }
            let mut out = Outbox::default();
            server.elapse(PARTING_PERIOD_MS, &mut out);
            again += u8::from(numbers(&out) == wanted);
        }
        assert_eq!(again, if answers { 3 } else { PARTING_REPEATS });
        assert!(server.parting.is_none(), "done with");
    }
}

/// An edict vote (`EEServer::FilterPlayerInput` 004c3b92): the proposal goes on to everyone and
/// opens the vote; the votes stop at the host, each slot's once; and when every person has voted
/// the result goes to everyone from the host, passed when the weight for it is the greater.
#[test]
fn an_edict_is_voted_on() {
    let mut server = running(3);
    let before = server.queued;
    deliver(&mut server, 1, &[0, 0x41, 0xff, 1, 0, 7, 0]);
    assert_eq!(queued(&server).last(), Some(&(0x41, 0xff, 1)), "the proposal for everyone");
    let proposed = server.queued;
    assert_eq!(proposed, before + 7);
    deliver(&mut server, 1, &[0, 0x42, 0xff, 1, 0, 7, 0, 1, 2]);
    deliver(&mut server, 1, &[0, 0x42, 0xff, 1, 0, 7, 0, 1, 9]);
    deliver(&mut server, 2, &[0, 0x42, 0xff, 2, 0, 7, 0, 0, 1]);
    assert_eq!(server.queued, proposed, "no vote goes on");
    assert_eq!(server.vote.open(), Some(7), "the host has not voted");
    // A second proposal completes the first with the silent slots, for and weightless.
    deliver(&mut server, 2, &[0, 0x41, 0xff, 2, 0, 9, 0]);
    let enacted = &server.queue[proposed as usize..proposed as usize + 12];
    assert_eq!(enacted, [0, 0x43, 0xff, 0xfe, 0, 7, 0, 2, 0, 1, 0, 1], "2 for, 1 against: passed");
    assert_eq!(server.vote.open(), Some(9), "the next vote");
    assert_eq!(queued(&server).last(), Some(&(0x41, 0xff, 2)));
}

/// A client's order that arrives after the start went out (the 0x2d in a tick) but before
/// every client acknowledged it is queued for everyone with its slot, as `FilterPlayerInput`
/// (004c3b92) queues it whatever the state; before the start it is not taken.
#[test]
fn an_order_during_the_start_is_queued() {
    let mut server = running(2);
    server.phase = Phase::Starting;
    let before = server.queued;
    let mut order = STOP;
    order[3] = 1;
    deliver(&mut server, 1, &order);
    assert_eq!(server.queued, before + 5, "queued");
    assert_eq!(queued(&server).last(), Some(&(0x8a, EVERYONE, 1)), "from its slot");
    server.phase = Phase::MainScreen;
    deliver(&mut server, 1, &order);
    assert_eq!(server.queued, before + 5, "not before the start");
}

/// With computer players the world holds more players than people (`DAT_009183cc`, 7 here:
/// nature, three people, three computers): a second proposal fills the open vote with default
/// votes up to the world's count less one (`StartVote` 004c4503), so after the first result the
/// slots counted on reach the people's number again and a second result goes out, the cleared
/// edict with nothing for or against, failed.
#[test]
fn an_edict_closed_with_computers_counts_on_to_the_worlds_players() {
    let mut server = running(3);
    server.set_world_players(7);
    deliver(&mut server, 1, &[0, 0x41, 0xff, 1, 0, 7, 0]);
    let proposed = server.queued;
    deliver(&mut server, 1, &[0, 0x42, 0xff, 1, 0, 7, 0, 1, 2]);
    deliver(&mut server, 2, &[0, 0x42, 0xff, 2, 0, 7, 0, 0, 1]);
    deliver(&mut server, 2, &[0, 0x41, 0xff, 2, 0, 9, 0]);
    let at = proposed as usize;
    let first = &server.queue[at..at + 12];
    assert_eq!(first, [0, 0x43, 0xff, 0xfe, 0, 7, 0, 2, 0, 1, 0, 1], "2 for, 1 against: passed");
    let second = &server.queue[at + 12..at + 24];
    assert_eq!(second, [0, 0x43, 0xff, 0xfe, 0, 0, 0, 0, 0, 0, 0, 0], "the counted-on slots");
    assert_eq!(server.vote.open(), Some(9), "the next vote");
}

/// A scenario may hold a player for each of the sixteen blocks (the basics tutorial does), so
/// with nature seventeen: hosting one stopped the host while it loaded (2026-12-20).
#[test]
fn a_scenario_of_sixteen_players_is_hosted() {
    let mut server = running(2);
    server.set_world_players(17);
    assert_eq!(server.world_players, 17, "sixteen and nature");
    deliver(&mut server, 1, &[0, 0x41, 0xff, 1, 0, 7, 0]);
    assert_eq!(server.vote.open(), Some(7), "votes still open");
}

/// Ties: with the host among the tied values its value wins (so the others are marked), else
/// the lowest of them does; a lone different value is the minority whatever its size.
#[test]
fn ties_go_to_the_hosts_value_then_the_lowest() {
    // Four people: host 9 and slot 1 report 9, slots 2 and 3 report 5.
    let mut server = running(4);
    server.checksummed(44, 9);
    deliver(&mut server, 1, &checksum_report(1, 44, 9));
    deliver(&mut server, 2, &checksum_report(2, 44, 5));
    let (heard, _) = deliver(&mut server, 3, &checksum_report(3, 44, 5));
    assert_eq!(heard.vote.unwrap().out_of_sync, slot_bit(2) | slot_bit(3), "the host's wins");
    // Five people: the host alone with 1, slots 1 and 2 with 2, slots 3 and 4 with 3.
    let mut server = running(5);
    server.checksummed(44, 1);
    for (slot, value) in [(1, 2), (2, 2), (3, 3)] {
        deliver(&mut server, slot, &checksum_report(slot, 44, value));
    }
    let (heard, _) = deliver(&mut server, 4, &checksum_report(4, 44, 3));
    let marked = slot_bit(FROM_HOST) | slot_bit(3) | slot_bit(4);
    assert_eq!(heard.vote.unwrap().out_of_sync, marked, "the lowest of the tied non-host values");
}

/// With two people the client is out of sync, whatever it reports; the host never is.
#[test]
fn with_two_people_only_the_client_is_ever_marked() {
    let mut server = running(2);
    deliver(&mut server, 1, &checksum_report(1, 41, 3));
    let heard = server.checksummed(41, 4);
    assert_eq!(heard.vote, Some(Vote { number: 41, out_of_sync: slot_bit(1) }));
}

/// A slot reporting twice counts once, tick 0 and a single-person game are not voted, and a
/// full table of ballots lets a new tick take the oldest's entry.
#[test]
fn votes_ignore_repeats_tick_zero_and_alone_and_keep_sixteen_ballots() {
    let mut server = running(3);
    deliver(&mut server, 1, &checksum_report(1, 41, 8));
    deliver(&mut server, 1, &checksum_report(1, 41, 9));
    let at = server.ballots.iter().position(|b| b.is_some_and(|b| b.number == 41)).unwrap();
    assert_eq!(server.ballots[at].unwrap().count, 1, "once a slot");
    assert_eq!(server.ballots[at].unwrap().values[0], 8, "the first stands");
    deliver(&mut server, 1, &checksum_report(1, 0, 8));
    assert!(server.ballots.iter().flatten().all(|b| b.number != 0), "tick 0 is not voted");
    for number in 100..116 {
        deliver(&mut server, 1, &checksum_report(1, number, 1));
    }
    let numbers: Vec<u32> = server.ballots.iter().flatten().map(|b| b.number).collect();
    assert_eq!(numbers.len(), 16, "bounded");
    assert!(!numbers.contains(&41), "the oldest made room");
    let mut alone = running(1);
    assert_eq!(alone.checksummed(41, 1).agreed, None);
    assert!(alone.ballots.iter().all(Option::is_none), "one person has no vote");
}

/// A pause: the host's request goes out with the tick's number as its id in `[kind, 0xff,
/// 0xfe, id, id]`, the tick beside it packs nothing and grants nothing, the interval slows to
/// 3 s, and the game holds once every client answers with the same id; an answer with another
/// id or of the other kind does not count.
#[test]
fn a_pause_takes_effect_when_everyone_answers_its_id() {
    let mut server = running(3);
    let (_, out) = period(&mut server);
    acknowledge_all(&mut server, &out);
    server.pause();
    server.pause();
    let (_, out) = period(&mut server);
    assert_eq!(kinds(&out), [PAUSE, engine::TICK], "the pause, then a tick granting none");
    let (to, bytes) = find(&out, PAUSE).unwrap();
    assert_eq!(to, To::Slots(slot_bit(1) | slot_bit(2)));
    assert_eq!(bytes, [0, PAUSE, EVERYONE, FROM_HOST, 6, 0, 0, 0, 6, 0, 0, 0], "id 6, twice");
    let binding = find(&out, engine::TICK).unwrap();
    let (_, tick) = engine::decode(&binding.1).unwrap();
    assert!(matches!(tick, Engine::Tick { ticks: 0, count: 0, .. }));
    assert_eq!(server.interval_ms, WAITING_INTERVAL_MS, "slow while waiting");
    deliver(&mut server, 1, &wait_answer(PAUSE_RESPONSE, 1, 5));
    deliver(&mut server, 1, &wait_answer(UNPAUSE_RESPONSE, 1, 6));
    assert_eq!(server.phase(), Phase::Running, "the wrong id and the wrong kind");
    let (heard, _) = deliver(&mut server, 1, &wait_answer(PAUSE_RESPONSE, 1, 6));
    assert_eq!((heard.paused, server.phase()), (None, Phase::Running), "slot 2 has not");
    let (heard, _) = deliver(&mut server, 2, &wait_answer(PAUSE_RESPONSE, 2, 6));
    assert_eq!((heard.paused, server.phase()), (Some(true), Phase::Paused));
    assert_eq!(server.interval_ms, SEND_INTERVAL_MS, "the interval returns");
    // The unpause is the mirror of the pause, and only a running game pauses.
    for slot in [1, 2] {
        deliver(&mut server, slot, &tick_response(slot, 6));
    }
    server.pause();
    assert_eq!(server.pending, None, "only a running game pauses");
    server.unpause();
    let mut sent = None;
    for _ in 0..8 {
        let (_, out) = period(&mut server);
        acknowledge_all(&mut server, &out);
        if let Some((_, bytes)) = find(&out, UNPAUSE) {
            sent = Some(bytes);
            break;
        }
    }
    let id = u32::from_le_bytes(sent.expect("an unpause")[4..8].try_into().unwrap());
    deliver(&mut server, 1, &wait_answer(UNPAUSE_RESPONSE, 1, id));
    let (heard, _) = deliver(&mut server, 2, &wait_answer(UNPAUSE_RESPONSE, 2, id));
    assert_eq!((heard.paused, server.phase()), (Some(false), Phase::Running));
}

/// A client that never answers a pause is asked again every 3 s, 39 times, and on the 40th
/// is booted, which lets the pause take effect for the others.
#[test]
fn a_silent_client_is_asked_39_times_then_booted_and_the_pause_goes_through() {
    let mut server = running(3);
    let (_, out) = period(&mut server);
    acknowledge_all(&mut server, &out);
    server.pause();
    let (_, out) = period(&mut server);
    acknowledge_all(&mut server, &out);
    let id = 6;
    deliver(&mut server, 1, &wait_answer(PAUSE_RESPONSE, 1, id));
    let (mut resent, mut removal, mut paused) = (0, None, None);
    for _ in 0..(WAIT_RETRIES_MAX + 5) {
        let mut out = Outbox::default();
        let heard = server.elapse(WAIT_RETRY_MS + 1, &mut out);
        for (to, bytes) in out.iter().filter(|(_, b)| b[1] == PAUSE) {
            assert_eq!(to, To::Slots(slot_bit(2)), "only the one who has not answered");
            assert_eq!(&bytes[4..8], &id.to_le_bytes(), "the same id");
            resent += 1;
        }
        acknowledge_all(&mut server, &out);
        removal = removal.or(heard.removed);
        paused = paused.or(heard.paused);
        if paused.is_some() {
            break;
        }
    }
    assert_eq!(resent, WAIT_RETRIES_MAX - 1);
    assert_eq!(
        removal,
        Some(Removal { slot: 2, out_of_sync: false, exiting: false, booted: true })
    );
    assert_eq!(paused, Some(true));
    assert_eq!(server.phase(), Phase::Paused);
}

/// A client's 0x24 is not answered (the original builds no 0x25 to send: `Server::left`), its
/// slot is freed, the others are told by a 0x2b (exiting, not booted) for its world player, and
/// the player count drops, never below one.
#[test]
fn a_client_leaving_is_removed_for_everyone() {
    let mut server = running(3);
    let leave = bytes_of(
        Route { for_slot: FROM_HOST, from_slot: 1 },
        &Engine::Disconnection { exiting: true },
    );
    let (heard, out) = deliver(&mut server, 1, &leave);
    assert!(out.iter().all(|(_, bytes)| bytes.get(1) != Some(&0x25)), "no 0x25");
    assert_eq!(
        heard.removed,
        Some(Removal { slot: 1, out_of_sync: false, exiting: true, booted: false })
    );
    assert_eq!((server.peer(1), server.players), (None, 2));
    let (_, Engine::RemovePlayer { slot, out_of_sync, exiting, booted }) =
        engine::decode(&server.queue[..server.queued as usize]).unwrap()
    else {
        panic!("a 0x2b")
    };
    assert_eq!((slot, out_of_sync, exiting, booted), (2, false, true, false));
    // A second 0x24 from the same peer comes from no slot and is dropped.
    let mut out = Outbox::default();
    let queued = server.queued;
    let heard = server.receive(peer_of(1), &leave, b"", &mut out).unwrap();
    assert_eq!((heard.removed, out.count, server.queued), (None, 0, queued));
    deliver(&mut server, 2, &leave);
    assert_eq!(server.players, 1, "the host is left");
    // Before the game a leaving client is freed and its block opens: no 0x2b, but its block
    // (0x5b, open) for everyone (`EEServer::RemovePlayer` 004c2ff7, `original_kick`).
    let mut lobby = running(2);
    lobby.phase = Phase::Joining;
    deliver(&mut lobby, 1, &leave);
    assert_eq!(lobby.peer(1), None);
    let (route, message) = lobby::decode(&lobby.queue[..lobby.queued as usize]).unwrap();
    let Lobby::PlayerInformation(block) = message else { panic!("a 0x5b") };
    assert_eq!((route.for_slot, route.from_slot), (EVERYONE, FROM_HOST));
    assert_eq!((block.index, block.kind), (1, lobby::BLOCK_OPEN), "the leaver's block, open");
}

/// What a game with client slot 2 silent from its first tick on looks like, slot 1 answering at
/// once, in steps of 10 ms until slot 2 is booted or answers after `answers_ms`: when the late
/// tick went again, and when slot 2 was booted, in milliseconds from its first sending.
fn silent(server: &mut Server<'static>, answers_ms: Option<u32>) -> (Vec<u32>, Option<u32>) {
    let (mut resent, mut first, mut now) = (Vec::new(), None::<(u32, Vec<u8>)>, 0);
    while now < 120_000 {
        now += 10;
        let mut out = Outbox::default();
        let heard = server.elapse(10, &mut out);
        for (to, bytes) in out.iter().filter(|(_, b)| b[1] == engine::TICK) {
            match &first {
                None => first = Some((now, bytes.to_vec())),
                Some((at, tick)) => {
                    resent.push(now - at);
                    assert_eq!(bytes, tick, "the same tick again");
                    assert_eq!(to, To::Slots(slot_bit(2)), "to the late one alone");
                }
            }
        }
        let Some((at, tick)) = &first else { continue };
        let (_, Engine::Tick { number, .. }) = engine::decode(tick).unwrap() else { panic!() };
        if now == *at {
            deliver(server, 1, &tick_response(1, number));
        }
        if let Some(removal) = heard.removed {
            let booted = Removal { slot: 2, out_of_sync: false, exiting: false, booted: true };
            assert_eq!(removal, booted);
            return (resent, Some(now - at));
        }
        if answers_ms == Some(now - at) {
            return (resent, None);
        }
    }
    (resent, None)
}

/// A client that never acknowledges is resent the last tick from the fourth period on, the
/// interval growing to 2250 ms as it goes again, and booted at the end of the second round of
/// waiting in a game and of the first before one (`TuneForSlowNetwork`'s state machine,
/// lle:100551b1): the times follow from the machine code's intervals.
#[test]
fn a_client_that_never_acknowledges_is_booted_after_a_minute() {
    let mut server = running(3);
    let (resent, booted) = silent(&mut server, None);
    assert_eq!(booted, Some(57_600), "in a game");
    assert_eq!(resent, [1050, 5850, 12_600, 19_350, 32_850, 39_600, 46_350, 53_100]);
    assert_eq!((server.players, server.interval_ms), (2, SEND_INTERVAL_MS), "the others go on");
    let mut server = running(3);
    server.phase = Phase::MainScreen;
    let (resent, booted) = silent(&mut server, None);
    assert_eq!(booted, Some(23_850), "before the game");
    assert_eq!(resent, [1050, 5850, 12_600, 19_350]);
}

/// A client silent for 10, 30 or 50 s is kept: the next tick goes as soon as it answers, without
/// a checksum, granting what 2250 ms cover (45 at 20 a second); then the interval shrinks, grows
/// once more when the stall comes into the average of ten answers, and is back near 350 ms in
/// the end, each tick granting `trunc(rate / (1000 / interval))`.
#[test]
fn a_client_back_after_a_while_is_kept_and_the_interval_shrinks_again() {
    for stall in [10_000, 30_000, 50_000] {
        let mut server = running(3);
        server.next_number = CHECKSUM_FIRST + 10;
        server.next_checksum = server.next_number;
        assert_eq!(silent(&mut server, Some(stall)).1, None, "kept");
        assert_eq!(server.interval_ms, INTERVAL_MAX_MS);
        let number = server.next_number - 1;
        let (heard, out) = deliver(&mut server, 2, &tick_response(2, number));
        let tick = heard.tick.expect("at once");
        // An answer in state 1 (30 s) steps the interval down before that tick: 2150 ms, 43.
        let grant = if stall == 30_000 { 43 } else { 45 };
        assert_eq!((tick.ticks, tick.checksum), (grant, false), "{stall}");
        acknowledge_all(&mut server, &out);
        let (mut passed, mut grants) = (0, Vec::new());
        while server.interval_ms > SEND_INTERVAL_MS + 10 && passed < 400_000 {
            let mut out = Outbox::default();
            let heard = server.elapse(10, &mut out);
            passed += 10;
            if let Some(tick) = heard.tick {
                assert!(tick.checksum, "asked for again");
                assert!(server.interval_ms <= INTERVAL_MAX_MS, "the most");
                grants.push((server.interval_ms, tick.ticks));
            }
            acknowledge_all(&mut server, &out);
            assert_eq!(heard.removed, None, "kept");
        }
        assert!(grants.contains(&(1450, 28)), "the double's 28.99 is cut: {grants:?}");
        for (interval, grant) in &grants {
            let covered = interval * u32::from(RATE) / 1000;
            assert!((covered - 1..=covered).contains(&u32::from(*grant)), "{grants:?}");
        }
        assert!(passed < 400_000, "it shrinks again: {grants:?}");
        assert_eq!(server.clients.iter().flatten().count(), 2);
    }
}

/// A client back within the second round's first three periods (26 to 33 s) is answered for in
/// state 1, which leaves the rounds counted (lle:10055484; only states 2 and 3 clear them), so a
/// second silence is the last round's: it is removed after some 24 s, not 58, as the original's
/// host does.
#[test]
fn a_second_silence_after_one_of_thirty_seconds_is_shorter() {
    for (stall, rounds) in [(10_000, 0), (30_000, 2), (50_000, 0)] {
        let mut server = running(3);
        silent(&mut server, Some(stall));
        let number = server.next_number - 1;
        let (_, out) = deliver(&mut server, 2, &tick_response(2, number));
        assert_eq!(server.lag.rounds, rounds, "{stall}");
        acknowledge_all(&mut server, &out);
        for _ in 0..4000 {
            let mut out = Outbox::default();
            server.elapse(50, &mut out);
            acknowledge_all(&mut server, &out);
        }
        assert!(server.interval_ms <= SEND_INTERVAL_MS + 10, "{}", server.interval_ms);
        let booted = silent(&mut server, None).1.expect("booted");
        let expected = if rounds == 2 { 22_000..25_000 } else { 56_000..59_000 };
        assert!(expected.contains(&booted), "{stall}: {booted}");
    }
}

/// The interval follows the slowest average answer: ten answers of 600 ms raise it to 725, and
/// answers quicker than it lower it 20 ms a tick, then 10.
#[test]
fn the_interval_follows_the_slowest_answer() {
    let mut server = running(2);
    let mut out = Outbox::default();
    let (mut sent, mut late, mut longest) = (None, 600, 0);
    for now in (0..120_000u32).step_by(10) {
        out.count = 0;
        server.elapse(10, &mut out);
        if let Some((_, bytes)) = find(&out, engine::TICK) {
            let (_, Engine::Tick { number, .. }) = engine::decode(&bytes).unwrap() else {
                panic!()
            };
            sent.get_or_insert((now, number));
        }
        if let Some((at, number)) = sent.filter(|(at, _)| now - at >= late) {
            assert!(now >= at, "answered");
            sent = None;
            let (_, out) = deliver(&mut server, 1, &tick_response(1, number));
            if let Some((_, bytes)) = find(&out, engine::TICK) {
                let (_, Engine::Tick { number, .. }) = engine::decode(&bytes).unwrap() else {
                    panic!()
                };
                sent = Some((now, number));
            }
        }
        longest = longest.max(server.interval_ms);
        if now == 60_000 {
            assert!((600..=750).contains(&server.interval_ms), "{}", server.interval_ms);
            late = 20;
        }
    }
    assert!((600..=850).contains(&longest), "{longest}");
    assert!((351..=360).contains(&server.interval_ms), "a step above the least");
}

/// A keep-alive and a tick are the only things a quiet period sends, and the keep-alive is the
/// four header bytes `[0, 0x3a, 0xff, 0xfe]`.
#[test]
fn the_keep_alive_is_four_bytes() {
    let mut server = running(2);
    period(&mut server);
    let (_, out) = period(&mut server);
    let (to, bytes) = out.iter().next().unwrap();
    assert_eq!((to, bytes), (To::Slots(slot_bit(1)), &[0, 0x3a, EVERYONE, FROM_HOST][..]));
}

/// Inputs queue from clients with the sender's slot (whatever they wrote there), from the host
/// as its own; a tick takes only the whole inputs that fit under 0x23f less its 0x1c slack, and
/// the rest wait for the next tick, in order.
#[test]
fn a_tick_packs_the_whole_inputs_that_fit_and_the_rest_wait() {
    let mut server = running(2);
    let mut forged = STOP;
    forged[3] = 9;
    deliver(&mut server, 1, &forged);
    assert_eq!(queued(&server), [(0x8a, EVERYONE, 1)], "the slot is the sender's");
    let fit = (TICK_BYTES_MAX - 0x1c - TICK_HEADER_BYTES) / 5;
    for _ in 0..(fit + 10) {
        server.input(&STOP).unwrap();
    }
    let (heard, out) = period(&mut server);
    let (_, bytes) = find(&out, engine::TICK).unwrap();
    let (_, Engine::Tick { count, messages, .. }) = engine::decode(&bytes).unwrap() else {
        panic!()
    };
    assert_eq!(u32::from(count), fit);
    assert_eq!(u32::try_from(messages.len()).unwrap(), fit * 5);
    assert!(u32::try_from(bytes.len()).unwrap() <= TICK_BYTES_MAX, "within the original's bound");
    assert_eq!(heard.tick.unwrap().inputs(), messages, "the host runs the same bytes");
    assert_eq!(u32::try_from(queued(&server).len()).unwrap(), 11, "the rest, in order");
    assert_eq!(server.queued, 11 * 5);
}

/// A queue that is full drops what no longer fits instead of growing, and one that cannot hold
/// even a whole input is left as it was.
#[test]
fn a_flood_of_inputs_never_overfills_the_queue() {
    let mut server = running(2);
    for _ in 0..(QUEUE_BYTES / 5 + 100) {
        server.input(&STOP).unwrap();
        deliver(&mut server, 1, &STOP);
    }
    let most = QUEUE_BYTES - crate::original_server::QUEUE_RESERVED_BYTES;
    assert!(server.queued <= most);
    assert!(most - server.queued < 5, "filled to the last whole input");
    let before = server.queued;
    server.left(1, false, &mut Heard::default());
    assert!(server.queued > before, "a removal still finds room");
}

/// A host that leaves with more orders waiting than a tick holds, after a wait that brought the
/// interval to its maximum, still says so in its next tick, within the game's own interval.
#[test]
fn a_leaving_host_says_so_at_once_however_much_waits() {
    let mut server = running(3);
    silent(&mut server, Some(10_000));
    assert_eq!(server.interval_ms, INTERVAL_MAX_MS);
    (0..2000).for_each(|_| server.input(&STOP).unwrap());
    server.left(1, true, &mut Heard::default());
    let number = server.next_number - 1;
    server.host_leaves(&mut Heard::default());
    deliver(&mut server, 2, &tick_response(2, number));
    let (mut told, mut removals) = (false, 0);
    for _ in 0..(SEND_INTERVAL_MS / 10 + 1) {
        let mut out = Outbox::default();
        server.elapse(10, &mut out);
        if let Some((_, bytes)) = find(&out, engine::TICK) {
            removals = bytes.windows(2).filter(|w| w[1] == engine::REMOVE_PLAYER).count();
        }
        acknowledge_all(&mut server, &out);
        told |= server.told_gone();
    }
    assert!(told, "everyone knows");
    assert!(removals >= 2, "and who went before: {removals}");
    assert_eq!(server.queued, 0, "nothing follows");
}

/// A whole in-game chat message (0x7d) of exactly `length` bytes.
fn chat_of(length: usize) -> Vec<u8> {
    let mut message = std::vec![b'a'; length];
    message[..5].copy_from_slice(&[0, original_game::IN_GAME_CHAT, EVERYONE, 1, 0]);
    let text = u32::try_from(length - 9).unwrap();
    message[5..9].copy_from_slice(&text.to_le_bytes());
    message[length - 2..].fill(0);
    assert_eq!(original_game::size(&message), Ok(u32::try_from(length).unwrap()), "one message");
    message
}

/// A chat message past the 512 bytes the original's host reads (`ProcessPendingPlayerInputs`
/// lle:10054652, whose read Winsock fails) is dropped and the game goes on: the port's host
/// used to stop on one past 576, a socket's reader here taking up to 2,048. One of 512 bytes
/// reaches everyone. The host's own is refused past what a tick carries, since it would hold
/// back everything queued after it.
#[test]
fn a_chat_message_too_long_is_dropped_and_the_game_goes_on() {
    let mut server = running(2);
    for length in [513, 576, 577, 1000, 2048] {
        let mut out = Outbox::default();
        let heard = server.receive(peer_of(1), &chat_of(length), b"", &mut out);
        assert!(heard.is_err(), "{length} bytes are not read");
        assert_eq!(server.queued, 0, "nothing queued");
    }
    deliver(&mut server, 1, &chat_of(512));
    assert_eq!(server.queued, 512, "the longest the host reads");
    let (_, out) = period(&mut server);
    assert!(find(&out, engine::TICK).unwrap().1.len() > 512, "told to everyone");
    assert_eq!(server.queued, 0, "sent");
    acknowledge_all(&mut server, &out);
    let most = usize::try_from(INPUT_BYTES_MAX).unwrap();
    for length in [most + 1, 577, 2048] {
        assert_eq!(server.input(&chat_of(length)), Err(original_game::Error::Count));
    }
    server.input(&chat_of(most)).unwrap();
    server.input(&STOP).unwrap();
    let (_, out) = period(&mut server);
    assert!(find(&out, engine::TICK).is_some());
    assert_eq!(server.queued, 5, "the longest goes alone, the order after it next");
}

/// The host's own input is checked: a wrong length is `Err(Count)`, an unknown type an error;
/// outside a running game it is dropped, but while paused a message whose class may be sent
/// then passes (the in-game chat 0x7d, `EEMInGameChat`'s slot 2), and the lobby's chat 0x5a,
/// which keeps `NEMessage`'s answer, does not.
#[test]
fn the_hosts_input_is_checked_and_gated_by_phase() {
    let mut server = running(2);
    assert_eq!(server.input(&[0, 0x8a, 0xff, 0, 0, 0]), Err(original_game::Error::Count));
    assert!(server.input(&[0, 0x8a, 0xff]).is_err(), "cut short");
    assert!(server.input(&[]).is_err(), "no header");
    assert_eq!(server.queued, 0, "nothing queued");
    server.phase = Phase::Paused;
    assert_eq!(server.input(&STOP), Ok(()));
    assert_eq!(server.queued, 0, "a paused game takes no orders");
    assert!(crate::original_server::SENT_WHILE_PAUSED.contains(&original_game::IN_GAME_CHAT));
    assert!(
        !crate::original_server::SENT_WHILE_PAUSED.contains(&original_game::CHAT),
        "the lobby's chat"
    );
    assert!(!crate::original_server::SENT_WHILE_PAUSED.contains(&STOP[1]), "an order");
    server.phase = Phase::Joining;
    assert_eq!(server.input(&STOP), Ok(()));
    assert_eq!(server.queued, 0);
}

/// A joiner is seated by its name, ASCII case ignored, and gets the options and the sixteen
/// blocks addressed to its slot with its own block ready, then its block for every slot, then
/// the 0x23 with result 0, as the original's request handler queues them; a name no human block
/// has, or one already held, is refused with no room (3), a different version (4) or data (8)
/// first.
#[test]
fn a_joiner_gets_the_options_the_blocks_and_the_completing_response() {
    let mut server = Box::new(Server::new(config(3)));
    let request = |player: &[u8]| {
        let message = Engine::ConnectionRequest {
            behind_firewall: false,
            version: VERSION,
            player,
            content: CONTENT,
        };
        bytes_of(Route { for_slot: EVERYONE, from_slot: EVERYONE }, &message)
    };
    let mut out = Outbox::default();
    let heard = server.receive(7, &request(b"BOB"), b"1.2.3.4", &mut out).unwrap();
    assert_eq!(heard.joined, Some((7, 1, 2)), "slot 1 takes block 2 by name");
    let (to, bytes) = out.iter().next().unwrap();
    assert_eq!(to, To::Slots(slot_bit(1)));
    let (_, response) = engine::decode(bytes).unwrap();
    let Engine::ConnectionResponse { result, unread, slot, tick, version } = response else {
        panic!()
    };
    assert_eq!((result, unread, slot, tick, version), (original_join::ACCEPTED, 2, 1, 5, VERSION));
    let mut rest = &server.queue[..server.queued as usize];
    let mut seen = Vec::new();
    while !rest.is_empty() {
        let (message, after) = original_game::next(rest).unwrap();
        seen.push((message[1], message[2]));
        rest = after;
    }
    assert_eq!(seen.len(), 1 + 16 + 1 + 1, "options, blocks, its own block for it, the 0x23");
    assert_eq!(seen[0].1, 1, "for its slot");
    assert!(seen[1..17].iter().all(|(_, to)| *to == 1));
    let mut rest = &server.queue[..server.queued as usize];
    let (first, after) = original_game::next(rest).unwrap();
    assert!(
        matches!(lobby::decode(first), Ok((_, Lobby::GameOptions(o))) if o.map == b"probe.scn")
    );
    rest = after;
    let mut ready = Vec::new();
    for _ in 0..16 {
        let (message, after) = original_game::next(rest).unwrap();
        rest = after;
        let Ok((_, Lobby::PlayerInformation(block))) = lobby::decode(message) else { panic!() };
        ready.push((block.index, block.ready));
    }
    let expected: Vec<(u32, u8)> = (0..16).map(|i| (i, u8::from(i == 0 || i == 2))).collect();
    assert_eq!(ready, expected, "the host's and the joiner's blocks are ready");
    // The same name again, a bad name and a second request from the seated peer.
    let mut out = Outbox::default();
    let heard = server.receive(8, &request(b"bob"), b"", &mut out).unwrap();
    assert_eq!(heard.refused, Some((8, original_join::NO_ROOM)), "the block is held");
    let heard = server.receive(9, &request(b"Dave"), b"", &mut out).unwrap();
    assert_eq!(heard.refused, Some((9, original_join::NO_ROOM)));
    let mut out = Outbox::default();
    let queued = server.queued;
    let heard = server.receive(7, &request(b"BOB"), b"", &mut out).unwrap();
    assert_eq!((heard.joined, heard.refused, server.queued), (None, None, queued));
    let (to, _) = out.iter().next().unwrap();
    assert_eq!(to, To::Slots(slot_bit(1)), "a repeated request is answered again");
}

/// Malformed datagrams from a seated client and from a stranger are an `Err` or dropped, never
/// a panic and never a change to the game: every kind byte at every length up to the wire's
/// limit, with several fills, and datagrams over the limit.
#[test]
fn malformed_and_oversized_datagrams_never_panic() {
    let mut state = 0x2545_f491u32;
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        u8::try_from((state >> 16) & 0xff).unwrap()
    };
    let sizes: [usize; 8] = [0, 1, 3, 4, 5, 12, 40, 70];
    let extra = [DATAGRAM_BYTES_MAX as usize, DATAGRAM_BYTES_MAX as usize + 1, 2000];
    for fill in 0..3 {
        for kind in 0..=255u8 {
            for length in sizes.iter().chain(&extra) {
                let mut bytes = std::vec![0u8; *length];
                for byte in &mut bytes {
                    *byte = match fill {
                        0 => 0,
                        1 => 0xff,
                        _ => next(),
                    };
                }
                if *length > 1 {
                    bytes[1] = kind;
                }
                for phase in [Phase::Joining, Phase::Running, Phase::Paused, Phase::Reconnecting] {
                    for from in [1u8, 2, 9] {
                        let mut server = running(3);
                        server.phase = phase;
                        let mut out = Outbox::default();
                        let result = server.receive(peer_of(from), &bytes, b"10.9.9.9", &mut out);
                        assert!(out.count <= 8);
                        assert!(result.is_ok() || result.is_err());
                        let mut out = Outbox::default();
                        server.elapse(SEND_INTERVAL_MS, &mut out);
                    }
                }
            }
        }
    }
}

/// A datagram shorter than the four header bytes is `Truncated`, from anyone; a kind byte
/// missing entirely too.
#[test]
fn a_datagram_without_a_header_is_truncated() {
    let mut server = running(2);
    let mut out = Outbox::default();
    for length in 0..4 {
        let bytes = std::vec![0x27u8; length];
        let result = server.receive(peer_of(1), &bytes, b"", &mut out);
        assert_eq!(result.unwrap_err(), engine::Error::Truncated, "seated, {length}");
        let result = server.receive(5, &bytes, b"", &mut out);
        assert_eq!(result.unwrap_err(), engine::Error::Truncated, "stranger, {length}");
    }
    // A 0x27 cut inside its fields from a seated client is an error, not a panic.
    let mut cut = tick_response(1, 5);
    cut.truncate(9);
    assert!(server.receive(peer_of(1), &cut, b"", &mut out).is_err());
    // Bytes after a message's fields are left unread, as the original leaves them.
    let mut long = checksum_report(1, 41, 1);
    long.push(0);
    assert!(server.receive(peer_of(1), &long, b"", &mut out).is_ok());
}

/// A client's 0x27 for tick `number` carrying its 0x9a answer to save `wait_id`.
fn save_answer(slot: u8, number: u32, wait_id: u32) -> Vec<u8> {
    let mut answer = [0u8; 9];
    let size = crate::original_save::answer(wait_id, slot, &mut answer).unwrap();
    let route = Route { for_slot: FROM_HOST, from_slot: slot };
    let message = Engine::TickResponse {
        first: number + 1,
        number,
        second: 1,
        count: 1,
        messages: &answer[..size as usize],
    };
    bytes_of(route, &message)
}

/// The network save's wait (`notes/neoee_host.md` 12): the host's request goes on its own
/// before the next tick, stamped with that tick's number (`SendCommunicationsTick`), and the
/// host's own game hears it too; the tick grants no physics tick and carries no input; no tick
/// grants any until every client's 0x9a carries the request's wait id (another id does not
/// count), the request resent to the silent every 15 s; then the grant and the interval
/// return. A client that never answers is booted after twelve waits.
#[test]
fn a_save_holds_the_ticks_until_everyone_has_saved() {
    let mut server = running(3);
    let (_, out) = period(&mut server);
    acknowledge_all(&mut server, &out);
    let request = crate::original_save::Request {
        from_slot: FROM_HOST,
        load: false,
        quiet: 1,
        clock: 77,
        wait_id: 4,
        autosave: false,
        word_10: 0,
        name: b"Evening.ees",
    };
    let mut message = [0u8; 128];
    let size = crate::original_save::write(&request, &mut message).unwrap() as usize;
    assert!(server.save(&message[..size], 4), "queued");
    assert!(!server.save(&message[..size], 4), "one save at a time");
    // An order queued meanwhile waits behind the save.
    server.input(&STOP).unwrap();
    let (heard, out) = period(&mut server);
    let tick = heard.tick.unwrap();
    assert_eq!((tick.ticks, tick.count), (0, 0), "no input, and no physics tick");
    assert_eq!(kinds(&out), [crate::original_save::LOAD_OR_SAVE, engine::TICK], "on its own");
    let sent = out.iter().next().unwrap().1.to_vec();
    let stamped = crate::original_save::read(&sent).unwrap();
    assert_eq!((stamped.word_10, stamped.wait_id), (tick.number, 4), "the tick it precedes");
    assert_eq!(heard.save_request.map(|r| r.message().to_vec()), Some(sent.clone()), "own copy");
    assert_eq!(server.interval_ms, WAITING_INTERVAL_MS, "slow while waiting");
    assert_eq!(server.queued, 5, "the order still queued");
    acknowledge_all(&mut server, &out);
    let number = tick.number;
    deliver(&mut server, 1, &save_answer(1, number, 3));
    deliver(&mut server, 1, &save_answer(1, number, 4));
    let mut out = Outbox::default();
    let heard = server.elapse(WAITING_INTERVAL_MS, &mut out);
    assert_eq!(heard.tick.map(|t| t.ticks), Some(0), "slot 2 has not saved");
    assert!(heard.save_request.is_none(), "heard once");
    let mut resent = Outbox::default();
    server.elapse(crate::original_server::SAVE_RETRY_MS + 1, &mut resent);
    let again = resent.iter().find(|(_, b)| b[1] == crate::original_save::LOAD_OR_SAVE);
    assert_eq!(again.map(|(to, b)| (to, b.to_vec())), Some((To::Slots(1 << 2), sent)), "resent");
    acknowledge_all(&mut server, &resent);
    acknowledge_all(&mut server, &out);
    deliver(&mut server, 2, &save_answer(2, number + 1, 4));
    assert_eq!(server.interval_ms, SEND_INTERVAL_MS, "the interval returns");
    let (heard, out) = period(&mut server);
    assert!(heard.tick.is_some_and(|t| t.ticks > 0), "the game goes on");
    acknowledge_all(&mut server, &out);
    // A client that never answers is booted after twelve waits.
    assert!(server.save(&message[..size], 4));
    let (heard, out) = period(&mut server);
    assert_eq!(heard.tick.map(|t| t.ticks), Some(0), "the second request's tick");
    acknowledge_all(&mut server, &out);
    deliver(&mut server, 1, &save_answer(1, number + 3, 4));
    for _ in 0..12 {
        let mut out = Outbox::default();
        server.elapse(crate::original_server::SAVE_RETRY_MS + 1, &mut out);
        acknowledge_all(&mut server, &out);
    }
    assert!(server.peer(2).is_none(), "the silent client is booted");
    assert!(server.peer(1).is_some(), "the one that saved stays");
    assert!(server.waiting.is_none(), "the wait is over");
}

/// A paused game saves (the save screen pauses it as it opens), and the unpause asked while the
/// others are still writing their copies goes out once they have. The save was refused while
/// paused, so the screen's Save did nothing (2026-12-22).
#[test]
fn a_paused_game_saves_and_then_goes_on() {
    let mut server = running(3);
    let (_, out) = period(&mut server);
    acknowledge_all(&mut server, &out);
    server.pause();
    let (heard, out) = period(&mut server);
    acknowledge_all(&mut server, &out);
    let number = heard.tick.unwrap().number;
    for slot in [1, 2] {
        deliver(&mut server, slot, &wait_answer(PAUSE_RESPONSE, slot, number));
    }
    assert_eq!(server.phase(), Phase::Paused);
    let request = crate::original_save::Request {
        from_slot: FROM_HOST,
        load: false,
        quiet: 0,
        clock: 77,
        wait_id: 1,
        autosave: false,
        word_10: 0,
        name: b"Evening.ees",
    };
    let mut message = [0u8; 128];
    let size = crate::original_save::write(&request, &mut message).unwrap() as usize;
    assert!(server.save(&message[..size], 1), "taken while paused");
    let (heard, out) = period(&mut server);
    assert!(heard.save_request.is_some(), "the host's own copy");
    assert!(find(&out, crate::original_save::LOAD_OR_SAVE).is_some(), "and everyone's");
    acknowledge_all(&mut server, &out);
    let number = heard.tick.unwrap().number;
    server.unpause();
    deliver(&mut server, 1, &save_answer(1, number, 1));
    assert!(server.waiting.is_some(), "slot 2 is still writing");
    deliver(&mut server, 2, &save_answer(2, number, 1));
    assert_eq!((server.waiting.is_none(), server.phase()), (true, Phase::Paused), "saved");
    let (heard, out) = period(&mut server);
    assert!(find(&out, UNPAUSE).is_some(), "the unpause follows");
    acknowledge_all(&mut server, &out);
    let number = heard.tick.unwrap().number;
    for slot in [1, 2] {
        deliver(&mut server, slot, &wait_answer(UNPAUSE_RESPONSE, slot, number));
    }
    assert_eq!(server.phase(), Phase::Running, "and the game goes on");
}

/// A host that leaves sends one last tick, with the 0x2b of 0xfe in it, and is done only once
/// every client has answered that one: until then whoever lacks it gets the same bytes again,
/// and nobody who has it does.
#[test]
fn a_leaving_host_repeats_its_last_tick_until_all_have_it() {
    let mut server = running(3);
    server.host_leaves(&mut Heard::default());
    assert!(!server.told_gone(), "nothing sent yet");
    let mut out = Outbox::default();
    server.elapse(1, &mut out);
    let (number, last) = out
        .iter()
        .find_map(|(to, bytes)| match engine::decode(bytes) {
            Ok((_, Engine::Tick { number, messages, .. })) => {
                assert_eq!(to, To::Slots(slot_bit(1) | slot_bit(2)));
                assert!(
                    messages.windows(2).any(|w| w == [0x2b, 0xff]),
                    "the goodbye: {messages:?}"
                );
                Some((number, bytes.to_vec()))
            }
            _ => None,
        })
        .expect("the last tick");
    deliver(&mut server, 1, &tick_response(1, number));
    assert!(!server.told_gone(), "the second client has not answered");
    let mut out = Outbox::default();
    server.repeat_farewell(&mut out);
    let again: Vec<(To, Vec<u8>)> = out.iter().map(|(to, b)| (to, b.to_vec())).collect();
    assert_eq!(again, [(To::Slots(slot_bit(2)), last)], "the same tick, to the one without it");
    deliver(&mut server, 2, &tick_response(2, number));
    assert!(server.told_gone(), "everyone has it");
    let mut out = Outbox::default();
    server.repeat_farewell(&mut out);
    assert_eq!(out.count, 0, "and nothing more goes out");
}

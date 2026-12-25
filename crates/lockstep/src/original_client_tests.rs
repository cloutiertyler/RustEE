//! The synthetic original client (`original_client`) against messages built by hand, as the
//! original's host writes them (`notes/network_messages.md` 6; `notes/neoee_join.md`): the
//! connection request (0x22) and its answer (0x23, `EEHost::HandleClientConnectionRequest`
//! 004c26ff), the ticks it accepts, repeats and drops (0x26, 0x27), the pre-game inputs it runs
//! (0x5d, 0x97, 0x2d), the checksum it reports (0x32), and malformed input, which is an `Err`
//! or ignored and never a panic.

extern crate std;

use crate::original_client::{Heard, Synthetic, Tick};
use crate::original_engine::{self as engine, EVERYONE, Engine, FROM_HOST, Route};
use crate::original_host::{Outbox, PRE_GAME};
use crate::original_join;
use crate::original_lobby::{self as lobby, Lobby};
use std::vec::Vec;

const VERSION: &[u8] = b"v2.00.3750";
const CONTENT: u32 = 0x140f_4ea6;
const FROM_ALL: Route = Route { for_slot: EVERYONE, from_slot: FROM_HOST };

fn bytes_of(route: Route, message: &Engine<'_>) -> Vec<u8> {
    let mut bytes = [0u8; 600];
    let length = engine::encode(route, message, &mut bytes).unwrap();
    bytes[..length as usize].to_vec()
}

fn lobby_bytes(route: Route, message: &Lobby<'_>) -> Vec<u8> {
    let mut bytes = [0u8; 600];
    let length = lobby::encode(route, message, &mut bytes).unwrap();
    bytes[..length as usize].to_vec()
}

fn welcome(result: i32, slot: u8, block: u8, tick: u32) -> Vec<u8> {
    let message =
        Engine::ConnectionResponse { result, unread: block, slot, tick, version: VERSION };
    bytes_of(FROM_ALL, &message)
}

fn tick(number: u32, ticks: u8, checksum: bool, dump: bool, inputs: &[&[u8]]) -> Vec<u8> {
    let joined: Vec<u8> = inputs.iter().flat_map(|i| i.iter().copied()).collect();
    let message = Engine::Tick {
        number,
        ticks,
        unread: 20,
        checksum,
        dump,
        count: u8::try_from(inputs.len()).unwrap(),
        messages: &joined,
    };
    bytes_of(FROM_ALL, &message)
}

fn client() -> Synthetic<'static> {
    Synthetic::new(b"Alice", VERSION, CONTENT)
}

/// A client admitted as slot 3, block 2, to start at tick 9 (so its counter is 8).
fn joined() -> Synthetic<'static> {
    let mut client = client();
    let heard = client.receive(&welcome(original_join::ACCEPTED, 3, 2, 9), &mut Outbox::default());
    assert!(heard.unwrap().joined);
    client
}

fn only(out: &Outbox) -> Vec<u8> {
    assert_eq!(out.count, 1, "one datagram");
    out.iter().next().unwrap().to_vec()
}

/// The request is a 0x22 for everyone from slot 0 with the version, the name and the content
/// checksum, and not behind a firewall; it round-trips through the engine's decoder.
#[test]
fn the_connection_request_carries_the_version_name_and_content() {
    let mut out = Outbox::default();
    client().connect(&mut out);
    let bytes = only(&out);
    assert_eq!(bytes[1], engine::CONNECTION_REQUEST);
    let (route, message) = engine::decode(&bytes).unwrap();
    assert_eq!(route, Route { for_slot: EVERYONE, from_slot: 0 });
    let expected = Engine::ConnectionRequest {
        behind_firewall: false,
        version: VERSION,
        player: b"Alice",
        content: CONTENT,
    };
    assert_eq!(message, expected);
}

/// Only an accepted 0x23 admits, and only once: a refusal leaves the client waiting, and a
/// second answer cannot move it to another slot. Ticks before admission are dropped unanswered.
#[test]
fn only_the_first_accepted_answer_admits() {
    let mut client = client();
    let mut out = Outbox::default();
    let before = client.receive(&tick(9, 7, false, false, &[]), &mut out).unwrap();
    assert_eq!((before, out.count), (Heard::default(), 0), "dropped before admission");
    for result in
        [original_join::WRONG_VERSION, original_join::DIFFERENT_DATA, original_join::NO_ROOM]
    {
        let heard = client.receive(&welcome(result, 0xff, 0, 9), &mut out).unwrap();
        assert!(!heard.joined, "refused with {result}");
    }
    let heard = client.receive(&welcome(original_join::ACCEPTED, 3, 2, 9), &mut out).unwrap();
    assert!(heard.joined);
    let again = client.receive(&welcome(original_join::ACCEPTED, 5, 4, 50), &mut out).unwrap();
    assert!(!again.joined, "admitted already");
    // Its slot is still 3: its answer to the first tick says so.
    client.receive(&tick(9, 7, false, false, &[]), &mut out).unwrap();
    let (route, _) = engine::decode(&only(&out)).unwrap();
    assert_eq!(route, Route { for_slot: FROM_HOST, from_slot: 3 });
}

/// A game tick is handed to the caller with the client's own counter before it, answered with
/// the 15-byte 0x27 (counter after, the tick's number, one, no inputs); the same number again
/// is answered with the same bytes and not run; an older number too; a newer is run.
#[test]
fn a_game_tick_is_run_once_and_answered_every_time() {
    let mut client = joined();
    let mut out = Outbox::default();
    let heard = client.receive(&tick(9, 7, false, false, &[]), &mut out).unwrap();
    let ran = Tick { number: 9, ticks: 7, rate: 20, checksum: false, dump: false };
    assert_eq!(heard.tick, Some(ran));
    let answer = only(&out);
    assert_eq!(answer.len(), 15);
    let (route, message) = engine::decode(&answer).unwrap();
    assert_eq!(route, Route { for_slot: FROM_HOST, from_slot: 3 });
    let expected =
        Engine::TickResponse { first: 10, number: 9, second: 1, count: 0, messages: &[] };
    assert_eq!(message, expected);
    for number in [9, 8, 5] {
        let mut out = Outbox::default();
        let heard = client.receive(&tick(number, 7, false, false, &[]), &mut out).unwrap();
        assert_eq!((heard.tick, only(&out)), (None, answer.clone()), "a repeat of {number}");
    }
    let mut out = Outbox::default();
    let heard = client.receive(&tick(10, 7, false, false, &[]), &mut out).unwrap();
    assert_eq!(heard.tick.map(|t| t.number), Some(10), "the counter moved on");
    let binding = only(&out);
    let (_, message) = engine::decode(&binding).unwrap();
    assert!(matches!(message, Engine::TickResponse { first: 11, number: 10, .. }));
}

/// A tick that asks for a checksum is handed over with the flag; one that also asks for the
/// dump is not (the dump replaces the checksum); the answer is a 0x32 from the client's slot
/// with the tick's counter and the value, 12 bytes.
#[test]
fn a_checksum_is_asked_unless_the_dump_is() {
    let mut client = joined();
    let mut out = Outbox::default();
    let heard = client.receive(&tick(9, 7, true, false, &[]), &mut out).unwrap();
    let asked = heard.tick.unwrap();
    assert!(asked.checksum);
    let heard = client.receive(&tick(10, 0, true, true, &[]), &mut out).unwrap();
    assert!(heard.tick.is_some_and(|t| t.dump && !t.checksum));
    let mut out = Outbox::default();
    client.checksummed(asked.number, 0xdead_beef, &mut out);
    let bytes = only(&out);
    assert_eq!(bytes.len(), 12);
    let (route, message) = engine::decode(&bytes).unwrap();
    assert_eq!(route, Route { for_slot: FROM_HOST, from_slot: 3 });
    assert_eq!(message, Engine::WorldChecksumResponse { first: 9, second: 0xdead_beef });
}

/// A pre-game tick counts one and runs the inputs for everyone or for this client at once: 0x5d
/// asks to load with the players and the seed, 0x97 is answered with a 0x98 holding its slot and
/// block, 0x2d starts the game; inputs for another slot are skipped; the loaded answer is a 0x5e
/// with the slot and the game player.
#[test]
fn pre_game_inputs_load_show_the_screen_and_start() {
    let mut client = joined();
    let load = lobby_bytes(FROM_ALL, &Lobby::StartLoading { players: 3, seed: 0x1234_5678 });
    let other = lobby_bytes(
        Route { for_slot: 4, from_slot: FROM_HOST },
        &Lobby::StartLoading { players: 9, seed: 1 },
    );
    let mine = Route { for_slot: 3, from_slot: FROM_HOST };
    let screen = lobby_bytes(mine, &Lobby::LoadMainScreen { mode: 0 });
    let resumed = lobby_bytes(mine, &Lobby::LoadMainScreen { mode: 1 });
    let start = bytes_of(FROM_ALL, &Engine::StartGame { value: 0 });
    let mut out = Outbox::default();
    let heard = client
        .receive(&tick(9, PRE_GAME, false, false, &[&other, &load, &resumed]), &mut out)
        .unwrap();
    assert_eq!(heard.load, Some((3, 0x1234_5678)), "another slot's input is skipped");
    assert!(!heard.main_screen, "0x97 in another mode asks for nothing");
    assert_eq!((heard.tick, heard.start, out.count), (None, false, 1), "only the ack");
    let mut out = Outbox::default();
    let heard = client.receive(&tick(10, PRE_GAME, false, false, &[&screen]), &mut out).unwrap();
    assert_eq!(heard.load, None);
    let datagrams: Vec<Vec<u8>> = out.iter().map(<[u8]>::to_vec).collect();
    assert_eq!(datagrams.len(), 2, "the 0x98 and the acknowledgement");
    let (_, message) = lobby::decode(&datagrams[0]).unwrap();
    assert_eq!(message, Lobby::LoadMainScreenResponse { slot: 3, index: 2 });
    let mut out = Outbox::default();
    let heard = client.receive(&tick(11, PRE_GAME, false, false, &[&start]), &mut out).unwrap();
    assert!(heard.start);
    let mut out = Outbox::default();
    client.loaded(4, &mut out);
    let binding = only(&out);
    let (_, message) = lobby::decode(&binding).unwrap();
    assert_eq!(message, Lobby::StartLoadingResponse { slot: 3, player: 4, unread: 0 });
    // Pre-game ticks count one each, so the first game tick's counter is 12.
    let heard = client.receive(&tick(12, 7, false, false, &[]), &mut Outbox::default()).unwrap();
    assert_eq!(heard.tick.map(|t| t.number), Some(12));
}

/// Bad input is an `Err`, not a panic: a datagram cut short or of a type the engine's decoder
/// does not read; a pre-game tick cut inside its input and one with an unknown input type.
#[test]
fn malformed_datagrams_and_inputs_are_errors() {
    let mut client = joined();
    let mut out = Outbox::default();
    for length in 0..4 {
        assert!(client.receive(&std::vec![0x26u8; length], &mut out).is_err(), "{length}");
    }
    let good = tick(9, PRE_GAME, false, false, &[&[0, 0x2d, 0xff, 0xfe, 0, 0, 0, 0]]);
    let mut cut = good.clone();
    cut.truncate(good.len() - 3);
    assert!(client.receive(&cut, &mut out).is_err(), "a tick cut inside its input");
    let unknown = [0, 0x41, 0xff, 0xfe];
    let result = client.receive(&tick(10, PRE_GAME, false, false, &[&unknown]), &mut out);
    assert!(result.is_err(), "an input of a type the game does not size");
    // Every kind at several lengths, admitted or not: an error or nothing, never a panic.
    let mut fill = 0x9e37_79b9u32;
    for admitted in [false, true] {
        for kind in 0..=255u8 {
            for length in [4usize, 5, 8, 12, 16, 30, 70, 576, 700] {
                let mut bytes = std::vec![0u8; length];
                for byte in &mut bytes {
                    fill = fill.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    *byte = u8::try_from((fill >> 20) & 0xff).unwrap();
                }
                bytes[1] = kind;
                let mut client = if admitted { joined() } else { self::client() };
                let _ = client.receive(&bytes, &mut Outbox::default());
            }
        }
    }
}

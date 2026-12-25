//! The room taking a saved game as `EELobbyLoadSavedGame` and `EELobbySetupSavedGame` do: the
//! seated people keep their own saved blocks, found by name; the other slots take the rest in
//! order (a computer, an absent person under its name, open and closed); the options come from
//! the header within their limits; a seated stranger refuses the file; and afterwards only the
//! absent person's name is admitted to their slot.

extern crate std;
use super::*;
use crate::original_room::{
    DIFFICULTY, Event, GAME_STATE, GAME_TYPE, JOIN_NOT_IN_SAVED_GAME, MAP_SIZE, SPEED, To,
    UNIT_LIMIT, VARIANT, VICTORY,
};
use std::vec::Vec;

#[derive(Default)]
struct Record {
    sent: Vec<(To, Vec<u8>)>,
}

impl Sink for Record {
    fn send(&mut self, to: To, body: &[u8]) {
        self.sent.push((to, body.to_vec()));
    }
    fn event(&mut self, _: Event) {}
}

const VERSION: (&[u8], u32) = (b"1.13", 0x113);

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn player(kind: u32, name: &[u8], colour: u32, team: u32) -> SavedPlayer<'_> {
    SavedPlayer { kind, name, colour, team, citizens: 3 }
}

/// Bob, a computer, Ann, Cara (not here), an observer and three closed blocks.
fn saved() -> SavedGame<'static> {
    let closed = player(SAVED_CLOSED, b"", 0, 0);
    SavedGame {
        players: [
            player(SAVED_HUMAN, b"Bob", 3, 1),
            player(SAVED_COMPUTER, b"", 0, 2),
            player(SAVED_HUMAN, b"Ann", 7, 1),
            player(SAVED_HUMAN, b"Cara", 2, 2),
            player(SAVED_OBSERVER, b"Eve", 9, 4),
            closed,
            player(SAVED_OPEN, b"", 0, 0),
            closed,
        ],
        map_size: 4,
        resources: 3,
        starting_epoch: 6,
        ending_epoch: 9,
        variant: 2,
        difficulty: 2,
        speed: 3,
        unit_limit: 2700,
        wonders: 0,
        reveal: false,
        custom_civilizations: true,
        lock_teams: true,
        lock_speed: false,
        victory: true,
    }
}

/// The host Ann in slot 0 and Bob seated in slot 1, a random-map room.
fn room() -> Room {
    let mut room = Room::new(true, 20);
    room.seat_host(1);
    assert_eq!(room.admit(2, &wide("Bob"), VERSION, VERSION), Ok(1));
    room
}

fn file() -> GameFile {
    GameFile::new(&wide("a.ees"), 9000, 0xe7, 33335).unwrap()
}

#[test]
fn the_room_takes_the_saved_games_players_and_options() {
    let mut room = room();
    let (ann, bob) = (wide("Ann"), wide("Bob"));
    let seated: [&[u8]; 8] = [&ann, &bob, b"", b"", b"", b"", b"", b""];
    let mut record = Record::default();
    assert_eq!(room.load_saved_game(&saved(), &seated, file(), &mut record), Ok(()));
    // Each person keeps their seat with their own saved colour and team.
    let slot = |i: u8| *room.slot(i).unwrap();
    assert_eq!((slot(0).options, slot(0).client), ([HUMAN, 1, 7, 3, 0, 100], 1));
    assert_eq!((slot(1).options, slot(1).client), ([HUMAN, 1, 3, 3, 0, 100], 2));
    // Slots 2.. take saved blocks 1, 3, 4, 5, 6, 7 in order.
    assert_eq!(slot(2).options[..4], [COMPUTER, 2, 0, 3], "the computer, colour left alone");
    assert_eq!(slot(3).options[..4], [ABSENT, 2, 2, 3], "Cara kept for her return");
    assert_eq!(room.absent_name(3), wide("Cara").as_slice());
    assert_eq!(slot(4).options[0], ABSENT, "the observer too");
    assert_eq!((slot(4).options[1], slot(4).options[2], slot(4).options[4]), (0, 0, 1));
    assert_eq!(
        [slot(5).options[0], slot(6).options[0], slot(7).options[0]],
        [CLOSED, OPEN, CLOSED]
    );
    // The options, each within its limit: 2700 units is a NeoEE game's, kept.
    assert_eq!(room.option(GAME_TYPE), ROOM_SAVED_GAME);
    assert_eq!((room.option(MAP_SIZE), room.option(VARIANT), room.option(DIFFICULTY)), (4, 1, 2));
    assert_eq!((room.option(SPEED), room.option(UNIT_LIMIT), room.option(VICTORY)), (3, 2700, 1));
    assert_eq!(room.file(), Some(&file()), "the file kept for the joiners");
    assert!(room.file_here, "the host has it");
    // The whole state went out once.
    let states: Vec<_> = record.sent.iter().filter(|(_, b)| b[0] == GAME_STATE).collect();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].0, To::All);
}

#[test]
fn a_seated_stranger_refuses_the_saved_game() {
    let mut room = room();
    let before = room.clone();
    let (ann, dan) = (wide("Ann"), wide("Dan"));
    let seated: [&[u8]; 8] = [&ann, &dan, b"", b"", b"", b"", b"", b""];
    let mut record = Record::default();
    let refused = room.load_saved_game(&saved(), &seated, file(), &mut record);
    assert_eq!(refused, Err(NotInSavedGame { slot: 1 }));
    assert!(record.sent.is_empty(), "nothing went out");
    assert_eq!(room.slot(1), before.slot(1), "nothing changed");
    assert!(!room.plays_file(), "still a random map");
}

#[test]
fn only_an_absent_players_name_takes_their_slot() {
    let mut room = room();
    let (ann, bob) = (wide("Ann"), wide("Bob"));
    let seated: [&[u8]; 8] = [&ann, &bob, b"", b"", b"", b"", b"", b""];
    room.load_saved_game(&saved(), &seated, file(), &mut Record::default()).unwrap();
    assert_eq!(room.admit(3, &wide("Dan"), VERSION, VERSION), Err(JOIN_NOT_IN_SAVED_GAME));
    assert_eq!(room.admit(3, &wide("Cara"), VERSION, VERSION), Ok(3), "Cara's own slot");
    assert_eq!(room.slot(3).unwrap().options[..3], [HUMAN, 2, 2], "with her saved team");
    assert_eq!(room.admit(4, &wide("Eve"), VERSION, VERSION), Ok(4), "the observer's");
    assert_eq!(room.slot(4).unwrap().options[4], 1, "still observing");
}

/// The last saved person of a name is the one found, and a name longer than the room keeps
/// is cut to its first 32 characters.
#[test]
fn names_find_the_last_of_their_kind_and_are_cut_to_fit() {
    let mut game = saved();
    game.players[3] = player(SAVED_HUMAN, b"Bob", 12, 3);
    static LONG: [u8; 40] = [b'x'; 40];
    game.players[6] = player(SAVED_HUMAN, &LONG, 4, 1);
    assert_eq!(saved_index(&game, &wide("Bob")), Some(3));
    assert_eq!(saved_index(&game, &wide("Nobody")), None);
    let mut room = room();
    let (ann, bob) = (wide("Ann"), wide("Bob"));
    let seated: [&[u8]; 8] = [&ann, &bob, b"", b"", b"", b"", b"", b""];
    room.load_saved_game(&game, &seated, file(), &mut Record::default()).unwrap();
    assert_eq!(room.slot(1).unwrap().options[..3], [HUMAN, 3, 12], "the second Bob's block");
    // Slots 2.. take blocks 0, 1, 4, 5, 6, 7: the first Bob is absent in slot 2.
    assert_eq!(room.slot(2).unwrap().options[0], ABSENT);
    assert_eq!(room.absent_name(6).len(), usize::try_from(NAME_BYTES_MAX).unwrap());
}

/// A saved name's bytes widen through code page 1252, the English game's: ASCII and 0xa0 to
/// 0xff are themselves, 0x80 is the euro sign, 0x99 the trade mark and the undefined 0x81
/// itself; a name longer than the room's buffer is cut to it.
#[test]
fn a_saved_name_widens_through_code_page_1252() {
    let mut out = [0u8; NAME_BYTES_MAX as usize];
    let length = widen(&[b'A', 0x80, 0x99, 0x81, 0xe9], &mut out);
    let wide: Vec<u16> =
        out[..length].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    assert_eq!(wide, [0x41, 0x20ac, 0x2122, 0x81, 0xe9]);
    for byte in 1..=u8::MAX {
        let wide = char::from_u32(u32::from(character(byte))).unwrap();
        assert_eq!(narrowed(wide), byte, "there and back");
    }
    assert_eq!(narrowed('\u{4e2d}'), b'?', "not in the code page");
    let long = [b'x'; 200];
    assert_eq!(widen(&long, &mut out), NAME_BYTES_MAX as usize);
}

/// A scenario shows its own header's options to everyone in one state, with Reveal Map off
/// though the header has it on, and leaves the people and the open seats as they were.
#[test]
fn a_scenario_shows_its_own_options_and_keeps_the_seats() {
    let mut room = room();
    let before = room.clone();
    let mut record = Record::default();
    let of_file = SavedGame { reveal: true, ..saved() };
    room.choose_scenario(&of_file, file(), &mut record);
    assert_eq!(room.option(GAME_TYPE), crate::original_room::ROOM_SCENARIO);
    assert_eq!(room.option(crate::original_room::REVEAL_MAP), 0, "off whatever the header says");
    assert_eq!((room.option(DIFFICULTY), room.option(UNIT_LIMIT)), (2, 2700));
    assert_eq!(room.option(crate::original_room::LOCK_TEAMS), 1);
    assert!((0..8).all(|at| room.slot(at) == before.slot(at)), "the seats kept");
    let states = record.sent.iter().filter(|(_, b)| b[0] == GAME_STATE).count();
    assert_eq!(states, 1, "one state");
}

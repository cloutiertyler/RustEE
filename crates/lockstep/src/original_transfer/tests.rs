//! The transfer's decisions as `EELobbyFileTransfer` and `EELobbyGame` make them: a joiner
//! whose copy matches the room's size and checksum word says 100 at once, one whose copy
//! differs says 0 and downloads, its progress reaching the host as 0x66 at most once a second
//! with the room's truncated percent, and a finished download says 100 and lets it be ready.

extern crate std;
use super::*;
use crate::original_room::{Context, Event, GameFile, PLAYER_OPTION, PLAYER_OPTION_REQUEST, To};
use std::vec::Vec;

/// Records what the room sends.
#[derive(Default)]
struct Record {
    sent: Vec<(To, Vec<u8>)>,
    events: Vec<Event>,
}

impl Sink for Record {
    fn send(&mut self, to: To, body: &[u8]) {
        self.sent.push((to, body.to_vec()));
    }
    fn event(&mut self, event: Event) {
        self.events.push(event);
    }
}

const FILE: FileInfo = FileInfo { size: 50_000, checksum: 0x1234_5678 };
const VERSION: (&[u8], u32) = (b"1.13", 0x113);

/// A joiner seated in slot 1 of a room whose host plays a scenario of `FILE`'s size and word.
fn joiner() -> Room {
    let mut host = Room::new(true, 20);
    host.seat_host(1);
    assert_eq!(host.admit(2, b"Two", VERSION, VERSION), Ok(1));
    let name: Vec<u8> = "a.scn".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let file = GameFile::new(&name, FILE.size, FILE.checksum, 33335).unwrap();
    host.choose_file(true, file, &mut Record::default());
    let mut state = [0u8; 700];
    let length = host.write_state(false, &mut state).unwrap();
    let mut joiner = Room::new(false, 20);
    let fetch = joiner.accept_reply(&state[..crate::index(length)], &[(1, 0), (2, 1)], 1);
    assert_eq!(fetch, Ok(true), "a file game");
    assert_eq!(joiner.own(), Some(1));
    joiner
}

fn request(percent: u8) -> (To, Vec<u8>) {
    (To::Host, std::vec![PLAYER_OPTION_REQUEST, DOWNLOAD, percent])
}

/// The host grants each request sent since the last call: its 0x65 for the joiner's slot 1
/// comes back and sets the row, as the room's round trip does (00679ec1, 00679ffc).
fn grant(room: &mut Room, sink: &mut Record, from: &mut usize) {
    let ctx = Context { seated: &|_| true, dialog: false };
    for (_, body) in &sink.sent[*from..] {
        let grant = [PLAYER_OPTION, 1, body[1], body[2]];
        room.receive((1, 0), &grant, ctx, &mut Record::default()).unwrap();
    }
    *from = sink.sent.len();
}

/// The same size and word is here (00678232): row 100, nothing fetched, Ready allowed; a
/// differing word, or no copy at all, is fetched from 0.
#[test]
fn a_matching_copy_is_here_and_any_other_is_fetched() {
    let mut room = joiner();
    let mut sink = Record::default();
    let mut transfer = Transfer::new(FILE);
    assert_eq!(transfer.start(&mut room, FILE, 0, &mut sink), Start::Here);
    assert!(room.may_be_ready() && room.file_here && !transfer.downloading());
    assert!(sink.sent.is_empty(), "a fresh row already says 100");

    for local in [FileInfo { checksum: 1, ..FILE }, FileInfo::default()] {
        let mut room = joiner();
        let mut sink = Record::default();
        assert_eq!(transfer.start(&mut room, local, 0, &mut sink), Start::Download);
        assert!(!room.may_be_ready(), "Ready waits for the file (0067908f)");
        assert!(transfer.downloading());
        assert_eq!(sink.sent, [request(0)]);
    }
}

/// Progress goes out only when more than 999 ms have passed since the last report or the
/// start (00678377), as the room's truncated percent (00678f88); the end says 100 (006783b5).
#[test]
fn progress_is_reported_once_a_second_and_the_end_says_100() {
    let mut room = joiner();
    let mut sink = Record::default();
    let mut transfer = Transfer::new(FILE);
    let mut from = 0;
    assert_eq!(transfer.start(&mut room, FileInfo::default(), 5_000, &mut sink), Start::Download);
    grant(&mut room, &mut sink, &mut from);
    assert_eq!(transfer.progress(&mut room, 8192, 5_999, &mut sink), None, "999 ms is not enough");
    assert_eq!(
        transfer.progress(&mut room, 14_500, 6_000, &mut sink),
        Some(28),
        "29 % rounds to 28"
    );
    grant(&mut room, &mut sink, &mut from);
    assert_eq!(transfer.progress(&mut room, 40_000, 6_500, &mut sink), None);
    assert_eq!(transfer.progress(&mut room, 40_000, 7_000, &mut sink), Some(80));
    grant(&mut room, &mut sink, &mut from);
    assert!(transfer.finished(&mut room, true, &mut sink));
    assert_eq!(sink.sent, [request(0), request(28), request(80), request(100)]);
    assert!(room.may_be_ready() && room.file_here && transfer.is_file_here());
    assert!(!transfer.finished(&mut room, true, &mut sink), "nothing runs any more");
}

/// A failed download leaves the row where it was and the joiner unready; a new state naming
/// the file starts it again from a fresh look at the local copy.
#[test]
fn a_failed_download_is_started_again_by_the_next_state() {
    let mut room = joiner();
    let mut sink = Record::default();
    let mut transfer = Transfer::new(FILE);
    let mut from = 0;
    transfer.start(&mut room, FileInfo::default(), 0, &mut sink);
    grant(&mut room, &mut sink, &mut from);
    assert_eq!(transfer.progress(&mut room, 25_000, 1_000, &mut sink), Some(50));
    grant(&mut room, &mut sink, &mut from);
    assert!(!transfer.finished(&mut room, false, &mut sink));
    assert!(!room.may_be_ready() && !transfer.downloading());
    assert_eq!(transfer.progress(&mut room, 30_000, 9_000, &mut sink), None, "no download runs");
    assert_eq!(transfer.start(&mut room, FILE, 9_000, &mut sink), Start::Here);
    assert_eq!(sink.sent, [request(0), request(50), request(100)]);
}

/// The host serves and never fetches; its room, which chose the file, may be ready.
#[test]
fn the_host_never_fetches() {
    let mut host = Room::new(true, 20);
    host.seat_host(1);
    let file = GameFile::new(&[b'a', 0], FILE.size, FILE.checksum, 33335).unwrap();
    host.choose_file(false, file, &mut Record::default());
    let mut sink = Record::default();
    let mut transfer = Transfer::new(FILE);
    assert_eq!(transfer.start(&mut host, FileInfo::default(), 0, &mut sink), Start::Host);
    assert!(sink.sent.is_empty() && host.may_be_ready());
    // A random map plays no file: anyone may be ready.
    assert!(Room::new(false, 20).may_be_ready());
}

/// A state the host sends for a file game names the file at the joiner (`Event::FileNamed`),
/// which is what starts the transfer there.
#[test]
fn a_state_naming_a_file_is_what_starts_it() {
    let mut host = Room::new(true, 20);
    host.seat_host(1);
    let file = GameFile::new(&[b'a', 0], FILE.size, FILE.checksum, 33335).unwrap();
    let mut sent = Record::default();
    host.choose_file(true, file, &mut sent);
    let mut joiner = Room::new(false, 20);
    let ctx = Context { seated: &|_| true, dialog: false };
    let mut seen = Record::default();
    joiner.receive((1, 0), &sent.sent[0].1, ctx, &mut seen).unwrap();
    assert_eq!(seen.events[0], Event::FileNamed);
    assert_eq!(joiner.file().map(|f| (f.size, f.checksum)), Some((FILE.size, FILE.checksum)));
}

/// The host's chunks: 0x2000 bytes at a time, the last one short, none for an empty file.
#[test]
fn files_go_in_chunks_of_8_kib() {
    assert_eq!(chunks(0), 0);
    assert_eq!(chunks(1), 1);
    assert_eq!(chunks(0x2000), 1);
    assert_eq!(chunks(0x2001), 2);
    assert_eq!(chunks(u32::MAX), 0x8_0000);
}

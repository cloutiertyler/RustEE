//! The lobby's game file: the messages' bytes and their refusals, a guest whose copy is the
//! file (here at once, 100), one whose copy differs (fetched a window at a time, the percent as
//! the original's room computes it at most once a second, 100 at once when whole), and the
//! checks a download fails: a chunk out of order or past the size, and a whole file whose hash
//! is not the offer's.

extern crate std;

use super::*;
use crate::original_room::Room;
use std::vec::Vec;

fn offer_of(file: &[u8]) -> (FileInfo, u64) {
    let info = FileInfo { size: u32::try_from(file.len()).unwrap(), checksum: 0x1234_5678 };
    (info, hash(file))
}

/// The offer is the kind, the size, the word, the hash, the name's length and the name; the
/// fetch the kind and the offset; a chunk the kind, the offset, a `u16` length and the bytes.
/// A short, long, empty or oversized message is refused.
#[test]
fn the_messages_are_their_fields_in_order() {
    let offer = Offer { name: b"duel.ees", info: FileInfo { size: 300, checksum: 7 }, hash: 9 };
    let mut bytes = [0u8; 128];
    let length = encode_offer(&offer, &mut bytes).unwrap() as usize;
    assert_eq!(length, 18 + 8);
    assert_eq!(bytes[..18], [17, 44, 1, 0, 0, 7, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0, 8]);
    assert_eq!(decode_offer(&bytes[..length]), Ok(offer));
    assert_eq!(decode_offer(&bytes[..length - 1]), Err(Error::Truncated));
    assert_eq!(encode_offer(&Offer { name: &[b'a'; 65], ..offer }, &mut bytes), None);
    let mut fetch = [0u8; 8];
    assert_eq!(encode_fetch(4096, &mut fetch), Some(5));
    assert_eq!(fetch[..5], [18, 0, 16, 0, 0]);
    assert_eq!(decode_fetch(&fetch[..5]), Ok(4096));
    assert_eq!(decode_fetch(&fetch[..6]), Err(Error::Trailing));
    let mut chunk = [0u8; 16];
    let length = encode_chunk(8, b"abc", &mut chunk).unwrap() as usize;
    assert_eq!(chunk[..length], [19, 8, 0, 0, 0, 3, 0, b'a', b'b', b'c']);
    assert_eq!(decode_chunk(&chunk[..length]), Ok((8, &b"abc"[..])));
    assert_eq!(decode_chunk(&[19, 0, 0, 0, 0, 0, 0]), Err(Error::Range), "an empty chunk");
    assert_eq!(decode_chunk(&chunk[..length - 1]), Err(Error::Truncated));
}

/// The percent is the original room's (00678f88): 29 of 100 is 28, through the double's
/// rounding; equal is 100; the rest stays below.
#[test]
fn the_percent_is_the_rooms() {
    let mut room = Room::new(false, 1);
    for (received, total) in [(29, 100), (0, 100), (99, 100), (1, 3), (5000, 10_000), (7, 7)] {
        assert_eq!(percent(received, total), room.transfer_progress(received, total));
    }
    assert_eq!(percent(29, 100), 28);
    assert_eq!(percent(7, 7), 100);
}

/// A guest whose copy has the size, word and hash offered has the file at once and reports
/// 100 once; a guest with another copy fetches it a window of 16 chunks at a time, reporting 0
/// at once and then the percent at most once a second, and 100 the moment the last byte lands
/// with the offered hash.
#[test]
fn a_guest_fetches_a_window_at_a_time_and_reports_as_the_original() {
    let file: Vec<u8> = (0..150_000u32).map(|i| u8::try_from(i % 251).unwrap()).collect();
    let (info, file_hash) = offer_of(&file);
    let offer = Offer { name: b"big.ees", info, hash: file_hash };
    let mut here = Fetch::new(&offer, info, file_hash, 0);
    assert!(here.here());
    assert_eq!((here.report(0), here.report(5000)), (Some(100), None), "once");
    assert_eq!(here.next_fetch(), None, "nothing to fetch");
    let stale = FileInfo { size: info.size, checksum: info.checksum };
    let mut fetch = Fetch::new(&offer, stale, file_hash ^ 1, 0);
    assert!(!fetch.here());
    assert_eq!(fetch.report(0), Some(0), "the row starts at 0");
    let mut written = Vec::new();
    let mut now = 0;
    let mut reports = Vec::new();
    for _ in 0..8 {
        let Some(offset) = fetch.next_fetch() else { break };
        assert_eq!(fetch.next_fetch(), None, "one window at a time");
        let mut chunks = Vec::new();
        let sent = serve(&file, offset, &mut |m| chunks.push(m.to_vec()));
        assert!(sent <= WINDOW_CHUNKS);
        for message in &chunks {
            let (at, bytes) = decode_chunk(message).unwrap();
            written.extend_from_slice(fetch.chunk(at, bytes).unwrap());
            now += 300;
            reports.extend(fetch.report(now));
        }
    }
    assert!(fetch.here(), "whole");
    assert_eq!(written, file, "every byte in order");
    assert_eq!(reports.last(), Some(&100), "100 at once");
    assert!(reports.windows(2).all(|w| w[0] < w[1]), "rising, never the same twice");
    assert_eq!(reports[0], percent(4 * CHUNK_BYTES, info.size), "after a second of chunks");
}

/// A chunk not at the next offset or past the size fails the download; a whole file with
/// another hash fails it as the wrong file, and nothing is fetched after a failure.
#[test]
fn a_bad_chunk_or_hash_fails_the_download() {
    let file = [7u8; 10];
    let (info, file_hash) = offer_of(&file);
    let offer = Offer { name: b"a.scn", info, hash: file_hash };
    let mut skipped = Fetch::new(&offer, FileInfo::default(), 0, 0);
    assert_eq!(skipped.next_fetch(), Some(0));
    assert_eq!(skipped.chunk(4, &file[4..]), Err(FileError::Order), "a gap");
    assert_eq!((skipped.failed(), skipped.next_fetch()), (Some(FileError::Order), None));
    let mut long = Fetch::new(&offer, FileInfo::default(), 0, 0);
    assert_eq!(long.chunk(0, &[7u8; 11]), Err(FileError::Order), "past the size");
    let lying = Offer { hash: file_hash ^ 1, ..offer };
    let mut wrong = Fetch::new(&lying, FileInfo::default(), 0, 0);
    assert_eq!(wrong.chunk(0, &file[..6]), Ok(&file[..6]));
    assert_eq!(wrong.chunk(6, &file[6..]), Err(FileError::Hash), "not the file offered");
    assert!(!wrong.here());
    assert_eq!(wrong.percent(), 99, "never done");
}

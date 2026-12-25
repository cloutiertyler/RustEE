//! The host's edict vote (`original_vote`) beyond its own tests: the result message's bytes
//! (0x43 from slot 0xfe, built by `FUN_004c515f`), the open vote completed by a new proposal
//! (`StartVote` 004c4503), counts that wrap as the original's byte and word fields do
//! (`CastVote` 004c4adb), and arbitrary sequences, which never panic.

extern crate std;

use crate::original_vote::{ENACTED_BYTES, Enacted, NEW_EDICT_ENACTED, Vote};
use std::vec::Vec;

/// The result is twelve bytes: the header (type 0x43, for everyone, from the server), a zero
/// byte, then the edict, the yes total and the no total as little-endian words and the result byte, with the
/// totals and the edict at their widest.
#[test]
fn the_result_message_is_twelve_bytes_in_the_originals_order() {
    let passed = Enacted { edict: 0xabcd, yes: 0x1234, no: 0x00ff, passed: true };
    assert_eq!(
        passed.encode(),
        [0, NEW_EDICT_ENACTED, 0xff, 0xfe, 0, 0xcd, 0xab, 0x34, 0x12, 0xff, 0x00, 1]
    );
    let failed = Enacted { edict: 0xffff, yes: 0, no: 0xffff, passed: false };
    assert_eq!(u32::try_from(failed.encode().len()).unwrap(), ENACTED_BYTES);
    assert_eq!(failed.encode()[5..12], [0xff, 0xff, 0, 0, 0xff, 0xff, 0]);
}

/// A vote answered with a choice other than 1 counts against, however the byte reads (0, 2,
/// 0xff), and the weight is a byte added to a word, so it can reach past 255 in a total.
#[test]
fn any_choice_but_one_counts_against_and_weights_add_into_words() {
    let mut vote = Vote::default();
    let mut results = Vec::new();
    vote.start(3, 9, 6, &mut |e| results.push(e));
    for (slot, choice) in [(1u8, 0u8), (2, 2), (3, 0xff)] {
        vote.cast(slot, choice, 200, 6, &mut |e| results.push(e));
    }
    vote.cast(4, 1, 255, 6, &mut |e| results.push(e));
    vote.cast(5, 1, 255, 6, &mut |e| results.push(e));
    assert!(results.is_empty(), "five of six");
    vote.cast(6, 1, 0, 6, &mut |e| results.push(e));
    assert_eq!(results, [Enacted { edict: 3, yes: 510, no: 600, passed: false }]);
}

/// A new proposal while a vote is open counts the silent slots in from slot 1, skipping those
/// that voted, until the cast count reaches the players less one; when that closes the old vote
/// it announces once, and the new vote starts clean.
#[test]
fn a_proposal_counts_the_silent_slots_in_skipping_the_voters() {
    let mut vote = Vote::default();
    let mut results = Vec::new();
    vote.start(5, 5, 4, &mut |e| results.push(e));
    vote.cast(2, 0, 4, 4, &mut |e| results.push(e));
    vote.start(6, 5, 4, &mut |e| results.push(e));
    // Counted in: slots 1, 3 and 4 as votes for with no weight; the fourth cast closes it.
    assert_eq!(results, [Enacted { edict: 5, yes: 0, no: 4, passed: false }]);
    assert_eq!(vote.open(), Some(6));
    // The new vote starts with nothing counted and nobody marked: slot 2 may vote on it.
    vote.cast(2, 1, 3, 4, &mut |e| results.push(e));
    assert_eq!(results.len(), 1);
    // A vote with no one open starts without completing anything.
    let mut quiet = Vote::default();
    quiet.start(1, 8, 2, &mut |e| results.push(e));
    assert_eq!((results.len(), quiet.open()), (1, Some(1)));
}

/// With one player (or none) nothing is counted in, and a vote for a nonexistent expected
/// count (0) is never announced by a cast, as the count only rises.
#[test]
fn a_lone_player_counts_nobody_in() {
    for players in [0u32, 1] {
        let mut vote = Vote::default();
        let mut results = Vec::new();
        vote.start(1, players, 3, &mut |e| results.push(e));
        vote.cast(1, 1, 1, 3, &mut |e| results.push(e));
        vote.start(2, players, 3, &mut |e| results.push(e));
        assert!(results.is_empty(), "players {players}");
        assert_eq!(vote.open(), Some(2));
    }
    let mut vote = Vote::default();
    let mut results = Vec::new();
    vote.start(1, 4, 0, &mut |e| results.push(e));
    vote.cast(1, 1, 1, 0, &mut |e| results.push(e));
    assert!(results.is_empty(), "the count is 1, never 0, until it wraps");
}

fn low(word: u32) -> u8 {
    u8::try_from(word & 0xff).unwrap()
}

/// Every slot voting, at 255 slots, wraps the byte count to 0 and stops the completion's search;
/// arbitrary proposals, votes, slots, weights and expectations in any order never panic and
/// never announce a pass without weight for it.
#[test]
fn arbitrary_sequences_never_panic() {
    let mut state = 0x1357_9bdfu32;
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 16
    };
    for _ in 0..40 {
        let mut vote = Vote::default();
        let mut results = Vec::new();
        for _ in 0..600 {
            let word = next();
            let (voters, players) = ((next() % 8) as u8, next() % 300);
            if word % 5 == 0 {
                vote.start((next() % 5) as u16, players, voters, &mut |e| results.push(e));
            } else {
                let (slot, choice, weight) = (low(next()), low(next() % 3), low(next()));
                vote.cast(slot, choice, weight, voters, &mut |e| results.push(e));
            }
            let _ = vote.open();
        }
        assert!(results.iter().all(|e| !e.passed || e.yes > e.no), "a pass has more yes");
        assert!(results.iter().all(|e| e.encode()[1] == NEW_EDICT_ENACTED));
    }
    // All 255 slots voting once each: the byte count wraps and nothing announces at 256.
    let mut vote = Vote::default();
    let mut results = Vec::new();
    vote.start(1, 300, 0, &mut |e| results.push(e));
    for slot in 0..=255u8 {
        vote.cast(slot, 1, 1, 0, &mut |e| results.push(e));
    }
    assert_eq!(results.len(), 1, "announced when the wrapped count reaches 0");
    assert_eq!(results[0], Enacted { edict: 1, yes: 256, no: 0, passed: true });
}

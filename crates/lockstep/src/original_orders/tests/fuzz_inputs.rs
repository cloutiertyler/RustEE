//! Malformed game messages to the orders reader (`Selections::apply`, the selection and
//! order `Execute`s from 004b78c7 on): a message of any type, of any length, from any slot
//! must come back as `Ok` or `Err`, never a panic, and the selections must stay within
//! their bounds: at most `SELECTED_MAX` units each, no unit twice. Seeded: a failure
//! replays from its seed.

extern crate std;
use super::*;
use crate::fuzz::{Rng, mutate};
use std::vec::Vec;

/// A message of `kind` with random fields, up to `length_max` bytes in all, the header's
/// fifth byte onward being the fields.
fn random_message(rng: &mut Rng, kind: u8, length_max: u32) -> Vec<u8> {
    let mut message = rng.bytes(length_max);
    if message.len() < 2 {
        message.resize(2, 0);
    }
    message[1] = kind;
    for byte in message.iter_mut().skip(5) {
        if rng.below(3) == 0 {
            *byte = rng.edge_byte();
        }
    }
    message
}

/// Selections stay within their bounds whatever was applied.
fn within_bounds(selections: &Selections) {
    for slot in 0..u8::try_from(SLOTS).unwrap() {
        let selected = selections.selected(slot);
        assert!(selected.len() <= SELECTED_MAX as usize, "slot {slot} selected too many");
        for (i, unit) in selected.iter().enumerate() {
            assert!(!selected[..i].contains(unit), "slot {slot} selected unit {unit} twice");
        }
        for group in 0..u8::try_from(SAVED_GROUPS).unwrap() {
            assert!(selections.saved(slot, group).len() <= SELECTED_MAX as usize);
        }
    }
}

/// Every message type, every slot byte, random fields and lengths, accumulating into one
/// set of selections so groups and selections that exist get changed.
#[test]
fn random_messages_never_panic() {
    let mut out = NO_ACTIONS;
    for seed in 0..40 {
        let mut rng = Rng::new(seed);
        let mut selections = Selections::default();
        for kind in 0..=255u8 {
            for _ in 0..8 {
                let message = random_message(&mut rng, kind, 70);
                let slot = if rng.below(4) == 0 { rng.byte() } else { rng.byte() % 16 };
                if let Ok(written) = selections.apply(slot, &message, &mut out) {
                    assert!(written <= SELECTED_MAX);
                }
                let _ = chat(&message);
            }
        }
        within_bounds(&selections);
    }
}

/// Every prefix of a message of each type, with sensible fields, is read or refused: a
/// short message is `Truncated` (or another error), not a read past its end.
#[test]
fn every_truncation_is_read_or_refused() {
    let mut out = NO_ACTIONS;
    for seed in 0..20 {
        let mut rng = Rng::new(100 + seed);
        for kind in 0..=255u8 {
            let mut message = random_message(&mut rng, kind, 40);
            message.resize(40, 0);
            let mut selections = Selections::default();
            for length in 0..message.len() {
                let _ = selections.apply(rng.byte() % 16, &message[..length], &mut out);
                let _ = chat(&message[..length]);
            }
            within_bounds(&selections);
        }
    }
}

/// Selections built by real messages, then hit with mutants of them: a packed selection with
/// a wrong count, a group number past the twenty, a unit listed twice.
#[test]
fn mutated_selections_keep_the_bounds() {
    let mut out = NO_ACTIONS;
    let picky = Picky { refused: 8 };
    let these = message(0x96, &[3, 0, 0, 0, 7, 0, 0, 0, 8, 0, 0, 0, 9, 0, 0, 0]);
    let corpus: [Vec<u8>; 5] = [
        these[..21].to_vec(),
        message(0x48, &[5, 0, 0, 0])[..9].to_vec(),
        message(0x83, &[4, 0])[..6].to_vec(),
        message(0x82, &[4, 0])[..6].to_vec(),
        message(0x84, &[4, 0])[..7].to_vec(),
    ];
    for seed in 0..1500 {
        let mut rng = Rng::new(7000 + seed);
        let mut selections = Selections::default();
        for _ in 0..30 {
            let base = &corpus[rng.below(5) as usize];
            let mutant = if rng.below(3) == 0 { base.clone() } else { mutate(&mut rng, base) };
            let slot = rng.byte() % 18;
            let _ = selections.apply_with(slot, &mutant, &mut out, &picky);
        }
        within_bounds(&selections);
    }
}

/// A chat message of any length is cut to the line the port carries and never read past its
/// end; a message that is not chat is `None`.
#[test]
fn chat_is_cut_or_refused() {
    let mut rng = Rng::new(31);
    for _ in 0..2000 {
        let mut message = random_message(&mut rng, 0x7d, 300);
        if rng.below(4) == 0 {
            message[1] = rng.byte();
        }
        match chat(&message) {
            Ok(Some(Action::Chat { line })) => {
                assert_eq!(message[1], 0x7d);
                assert!(line.bytes().len() <= game::chat::LINE_BYTES_MAX);
            }
            Ok(Some(other)) => panic!("{other:?}"),
            Ok(None) => assert_ne!(message[1], 0x7d),
            Err(error) => assert_eq!(message[1], 0x7d, "{error:?}"),
        }
    }
    assert_eq!(chat(&[]), Ok(None));
    assert_eq!(chat(&[0]), Ok(None));
}

//! The original's player messages as the port's actions: the diplomacy form's stance, tribute
//! and stockpile changes, resigning, and the cheats (`notes/network_messages.md` 3,
//! `notes/players.md` 5 and 15).
//!
//! They name players rather than units, so they bypass the sender's selection. The layouts are
//! the ones `original_encode` writes:
//!
//! - 0x99 `EEMSetDiplomaticStance` (`Execute` 004bddcc): the other player at 5 and the stance at
//!   9, which `EEWorld::SetDiplomaticStance_0052d5d7` takes as 0 for peace and anything else as
//!   war (its alliance test is the stance against 0).
//! - 0x44 `EEMPayTribute` (`Execute` 004ba6be): five amounts, food at 5, gold at 9, iron at 13,
//!   stone at 17 and wood at 21, and the receiver at 25. `Execute` pays each amount that is not
//!   0 in that order; each becomes one `Action::Tribute`, in the same order.
//! - 0x9b `EEMAddRemoveResources` (`Execute` 004b3357): the amount at 5, the player at 9 (the
//!   message's own, not the sender), the resource at 13 and whether it adds at 17.
//! - 0xa3 `EEMResign` (`Execute` 004bb906): no fields.
//! - 0x85 `EEMCheatCode` (`Execute` 004b4e6a): the code at 5 and its argument at 9, for the
//!   sender's player (`ApplyCheatCode_00520339`, `game::cheats`).
//! - 0x6c `EEMIncrementEpic` (`Execute` 004b7c49) and 0x55 `EEMMakeWorldVisible` (004b99db): no
//!   fields, for the sender's player.
//! - 0xa7 `EEMCivTimerExpired` (`Execute` 004b4f9c): the byte at 5, 1 a warning and 0 the end;
//!   the host's civilization timer sends it, for the game rather than a player
//!   (`game::civilization_timer`).
//! - 0x7f `EEMCivUpgradesPurchased` (`Execute` 004b538b; import 004b52bb): the player slot at
//!   5 (`+0x38`), a string id at 6 (`+0x34`), the count at 10 and that many `u16` codes from
//!   11, then the name; the host's answer to a request (0x7e), for the player it names. The
//!   codes go in parts of `game::civilization_purchase::CODES_PER_PART`, first and last
//!   marked (one empty part for none); the name is the interface's. Codes past
//!   `game::civilization::POWERS_MAX` are dropped **[port]**.

use game::command::Action;

use crate::original_orders::Error;

/// The most actions one player message gives: a tribute's five resources.
pub const ACTIONS_MAX: u32 = 5;

/// The tribute message's amounts in the order `Execute` reads them, with the port's resource
/// slot of each: food (2), gold (5), iron (6), stone (4), wood (3).
const TRIBUTE_FIELDS: [(usize, u8); 5] = [(5, 2), (9, 5), (13, 6), (17, 4), (21, 3)];
/// The tribute's receiver.
const TRIBUTE_RECEIVER: usize = 25;
/// The players a message may name: the world's slot and sixteen.
const PLAYERS: u32 = 17;
/// The stockpile's slots (`game::world::STOCKPILE_SLOTS`), the most a resource field names.
const RESOURCES: u32 = 7;

const _: () = assert!(TRIBUTE_FIELDS.len() == ACTIONS_MAX as usize);
const _: () = assert!(game::civilization_purchase::PARTS_MAX <= ACTIONS_MAX as usize);
const _: () = assert!(TRIBUTE_RECEIVER == 21 + 4, "the receiver after the five amounts");

/// Whether `kind` is one of the player messages [`decode`] reads.
pub fn is_player_message(kind: u8) -> bool {
    matches!(kind, 0x44 | 0x99 | 0x9b | 0xa3 | 0x85 | 0x6c | 0x55 | 0xa7 | 0x7f)
}

/// The actions player message `message` (an opened, split message) gives into `out`: their
/// count, 0 for any other message, or for a tribute of nothing.
pub fn decode(message: &[u8], out: &mut [Action]) -> Result<u32, Error> {
    assert!(out.len() >= ACTIONS_MAX as usize, "room for a tribute's five");
    let kind = byte(message, 1)?;
    let written = match kind {
        0x99 => {
            let other = player(word(message, 5)?)?;
            out[0] = Action::SetStance { other, war: word(message, 9)? != 0 };
            1
        }
        0x9b => {
            let resource = u8::try_from(word(message, 13)?)
                .ok()
                .filter(|r| u32::from(*r) < RESOURCES)
                .ok_or(Error::Point)?;
            out[0] = Action::AddRemoveResources {
                player: player(word(message, 9)?)?,
                resource,
                amount: word(message, 5)?,
                add: byte(message, 17)? != 0,
            };
            1
        }
        0x44 => tribute(message, out)?,
        // `EEMResign::Execute` (004bb906): the options form's resignation, defeat for a player
        // still in, not a leaving (`Action::Resign`, the removal 0x2b's).
        0xa3 => {
            out[0] = Action::Concede;
            1
        }
        0x85 => {
            out[0] = Action::Cheat { code: word(message, 5)?, argument: word(message, 9)? };
            1
        }
        0x6c | 0x55 => {
            let epoch = kind == 0x6c;
            out[0] = if epoch { Action::IncrementEpoch } else { Action::ToggleWorldVisible };
            1
        }
        0xa7 => {
            out[0] = Action::CivilizationTimerExpired { warning: byte(message, 5)? != 0 };
            1
        }
        0x7f => purchase(message, out)?,
        _ => return Ok(0),
    };
    assert!(written <= ACTIONS_MAX, "a tribute's five at most");
    assert!(written == 0 || is_player_message(kind), "only the player messages give actions");
    Ok(written)
}

/// A tribute: one action per amount that is not 0, in `Execute`'s order.
fn tribute(message: &[u8], out: &mut [Action]) -> Result<u32, Error> {
    let to = player(u32::from(byte(message, TRIBUTE_RECEIVER)?))?;
    let mut written = 0u32;
    for (at, resource) in TRIBUTE_FIELDS {
        let amount = word(message, at)?;
        if amount == 0 {
            continue;
        }
        out[written as usize] = Action::Tribute { to, resource, amount };
        written += 1;
    }
    assert!(written <= ACTIONS_MAX, "five amounts");
    assert!(message.len() > TRIBUTE_RECEIVER, "the receiver read");
    Ok(written)
}

/// A civilization purchase: its codes in parts, first and last marked.
fn purchase(message: &[u8], out: &mut [Action]) -> Result<u32, Error> {
    use game::civilization_purchase::{CODES_PER_PART, PARTS_MAX};
    let buyer = player(u32::from(byte(message, 5)?))?;
    let listed = usize::from(byte(message, 10)?);
    let count = listed.min(game::civilization::POWERS_MAX);
    let mut codes = [0u16; game::civilization::POWERS_MAX];
    for (at, code) in codes[..count].iter_mut().enumerate() {
        let low = byte(message, 11 + 2 * at)?;
        *code = u16::from_le_bytes([low, byte(message, 12 + 2 * at)?]);
    }
    let parts = count.div_ceil(CODES_PER_PART).max(1);
    for (at, action) in out[..parts].iter_mut().enumerate() {
        let start = at * CODES_PER_PART;
        let taken = (count - start.min(count)).min(CODES_PER_PART);
        let mut part = [0u16; CODES_PER_PART];
        part[..taken].copy_from_slice(&codes[start..start + taken]);
        *action = Action::CivilizationPurchase {
            player: buyer,
            codes: part,
            count: u8::try_from(taken).expect("a part's codes"),
            first: at == 0,
            last: at + 1 == parts,
        };
    }
    assert!(parts <= PARTS_MAX, "four parts at most");
    assert!(count <= listed, "the codes listed, cut at the most kept");
    Ok(u32::try_from(parts).expect("a few parts"))
}

/// A player slot from a field: the world's or one of sixteen.
fn player(value: u32) -> Result<u8, Error> {
    let slot = u8::try_from(value).ok().filter(|p| u32::from(*p) < PLAYERS).ok_or(Error::Slot)?;
    assert!(u32::from(slot) < PLAYERS, "a slot");
    Ok(slot)
}

fn word(message: &[u8], at: usize) -> Result<u32, Error> {
    assert!(at >= 5, "fields follow the header");
    let field = message.get(at..at + 4).ok_or(Error::Truncated)?;
    assert_eq!(field.len(), 4, "a whole word");
    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

fn byte(message: &[u8], at: usize) -> Result<u8, Error> {
    let value = *message.get(at).ok_or(Error::Truncated)?;
    assert!(at < message.len(), "within the message");
    Ok(value)
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "small seeded test values"
)]
mod tests {
    extern crate std;
    use super::*;
    use crate::original_encode::encode;

    /// A civilization purchase (0x7f) for player 3: seventeen codes go in two parts, the
    /// first sixteen and the last one, marked; an empty list is one empty part; a list longer
    /// than the port keeps is cut at sixty-four, in four parts.
    #[test]
    fn a_civilization_purchase_comes_in_parts() {
        let message = |count: u8| {
            let mut bytes = std::vec![0u8, 0x7f, 0xff, 1, 0, 3, 0, 0, 0, 0, count];
            for code in 0..u16::from(count) {
                bytes.extend_from_slice(&(0x40 + code).to_le_bytes());
            }
            bytes.extend_from_slice(&[0, 0, 0, 0]);
            bytes
        };
        let (out, count) = decoded(&message(17));
        assert_eq!(count, 2, "two parts");
        let Action::CivilizationPurchase { player, codes, count, first, last } = out[0] else {
            panic!("a purchase")
        };
        assert_eq!((player, count, first, last), (3, 16, true, false));
        assert_eq!((codes[0], codes[15]), (0x40, 0x4f), "the first sixteen codes");
        let Action::CivilizationPurchase { codes, count, first, last, .. } = out[1] else {
            panic!("a purchase")
        };
        assert_eq!((codes[0], count, first, last), (0x50, 1, false, true), "the seventeenth");
        let (out, count) = decoded(&message(0));
        assert_eq!(count, 1, "one empty part");
        assert!(matches!(
            out[0],
            Action::CivilizationPurchase { count: 0, first: true, last: true, .. }
        ));
        assert_eq!(decoded(&message(70)).1, 4, "cut at sixty-four codes");
        assert_eq!(decode(&message(5)[..12], &mut [Action::Resign; 5]), Err(Error::Truncated));
    }

    /// The actions `bytes` gives, and how many.
    fn decoded(bytes: &[u8]) -> ([Action; ACTIONS_MAX as usize], usize) {
        let mut out = [Action::Resign; ACTIONS_MAX as usize];
        let written = decode(bytes, &mut out).unwrap();
        (out, written as usize)
    }

    fn given(bytes: &[u8], expected: &[Action]) {
        let (out, count) = decoded(bytes);
        assert_eq!(&out[..count], expected);
    }

    /// Every player action the port sends comes back from the original's bytes as it went:
    /// a stance either way, a stockpile change either way, a resignation, and a tribute of one
    /// resource of each kind (`original_encode` writes the same layouts the original sends).
    #[test]
    fn the_ports_own_messages_read_back() {
        let sent = [
            Action::SetStance { other: 3, war: true },
            Action::SetStance { other: 16, war: false },
            Action::AddRemoveResources { player: 1, resource: 5, amount: 300, add: false },
            Action::AddRemoveResources { player: 4, resource: 2, amount: 1 << 31, add: true },
            Action::Concede,
        ];
        for action in sent {
            let mut out = [0u8; 64];
            let length = encode(&action, 2, &mut out).unwrap() as usize;
            given(&out[..length], &[action]);
        }
        // The options form's resignation as the original sends it (`FUN_005d125d`: kind 0xa3,
        // for everyone, five bytes) is a concession, not a leaving.
        given(&[0, 0xa3, 0xff, 2, 0], &[Action::Concede]);
        for resource in 2..=6 {
            let action = Action::Tribute { to: 4, resource, amount: 100 };
            let mut out = [0u8; 64];
            let length = encode(&action, 2, &mut out).unwrap() as usize;
            given(&out[..length], &[action]);
        }
    }

    /// A tribute of several resources, as the original's form sends a row at once, pays each
    /// amount in `Execute`'s order, food, gold, iron, stone, wood; one of nothing pays none.
    /// Any stance but 0 is war; a player past sixteen or a resource past the stockpile is
    /// refused; other messages give nothing.
    #[test]
    fn a_whole_row_and_the_refusals() {
        let mut row = [0u8; 26];
        row[1] = 0x44;
        for (at, amount) in [(5, 10u32), (9, 20), (13, 30), (17, 40), (21, 50)] {
            row[at..at + 4].copy_from_slice(&amount.to_le_bytes());
        }
        row[25] = 3;
        let expected = [(2, 10), (5, 20), (6, 30), (4, 40), (3, 50)]
            .map(|(resource, amount)| Action::Tribute { to: 3, resource, amount });
        given(&row, &expected);
        let mut nothing = row;
        nothing[5..25].fill(0);
        assert_eq!(decoded(&nothing).1, 0, "a tribute of nothing");
        let mut stance = [0u8; 13];
        stance[1] = 0x99;
        stance[5] = 2;
        stance[9] = 7;
        given(&stance, &[Action::SetStance { other: 2, war: true }]);
        stance[5] = 17;
        let mut out = [Action::Resign; ACTIONS_MAX as usize];
        assert_eq!(decode(&stance, &mut out), Err(Error::Slot));
        let mut change = [0u8; 18];
        change[1] = 0x9b;
        change[13] = 7;
        assert_eq!(decode(&change, &mut out), Err(Error::Point));
        assert_eq!(decode(&[0, 0x4c, 0xff, 1, 0], &mut out), Ok(0), "an order is not one");
        assert_eq!(decode(&row[..20], &mut out), Err(Error::Truncated), "cut short");
    }

    /// Messages of random bytes, of every kind this module reads and of others, cut to any
    /// length and with edge values in the fields, decode to actions or to an error, never a
    /// panic; every tribute names a player in range and an amount that was not 0.
    #[test]
    fn damaged_messages_are_refused_not_fatal() {
        use crate::fuzz::{Rng, mutate};
        let mut rng = Rng::new(0xd1b1_0001);
        let mut valid = [0u8; 26];
        valid[1] = 0x44;
        valid[5] = 9;
        valid[25] = 2;
        for round in 0..4000u32 {
            let kind = [0x44u8, 0x99, 0x9b, 0xa3, 0x00, 0x4c, 0xff][(round % 7) as usize];
            let mut message = mutate(&mut rng, &valid);
            if message.len() > 1 {
                message[1] = kind;
            }
            let mut out = [Action::Resign; ACTIONS_MAX as usize];
            match decode(&message, &mut out) {
                Ok(count) => {
                    assert!(count <= ACTIONS_MAX);
                    assert!(count == 0 || is_player_message(kind), "round {round}");
                    for action in &out[..count as usize] {
                        if let Action::Tribute { to, amount, .. } = action {
                            assert!(u32::from(*to) < PLAYERS && *amount != 0);
                        }
                    }
                }
                Err(error) => {
                    assert!(matches!(error, Error::Truncated | Error::Slot | Error::Point));
                }
            }
        }
    }

    /// Every cut of a valid message of each kind short of its last field is `Truncated`,
    /// never an action: a tribute reads its receiver first, so any cut short of byte 25 is
    /// refused, and a stance, a stockpile change are refused short of their last field.
    #[test]
    fn every_short_cut_is_truncated() {
        let mut tribute = [0u8; 26];
        tribute[1] = 0x44;
        tribute[5] = 1;
        let mut stance = [0u8; 13];
        stance[1] = 0x99;
        let mut change = [0u8; 18];
        change[1] = 0x9b;
        for message in [&tribute[..], &stance[..], &change[..]] {
            for cut in 0..message.len() {
                let mut out = [Action::Resign; ACTIONS_MAX as usize];
                assert_eq!(decode(&message[..cut], &mut out), Err(Error::Truncated), "{cut}");
            }
        }
        let mut out = [Action::Resign; ACTIONS_MAX as usize];
        assert_eq!(decode(&[0, 0xa3], &mut out), Ok(1), "a resignation has no fields");
    }

    /// Seeded tributes with any subset of the five amounts set: exactly the amounts that are
    /// not 0 come out, one action each, in `Execute`'s order (food, gold, iron, stone, wood)
    /// and all to the receiver; and any nonzero byte in a stockpile change's flag adds, any
    /// nonzero word in a stance's field is war.
    #[test]
    fn seeded_tributes_pay_the_amounts_that_are_not_zero_in_order() {
        use crate::fuzz::Rng;
        let mut rng = Rng::new(0xd1b1_0002);
        let resources = [2u8, 5, 6, 4, 3];
        for round in 0..300u32 {
            let mut row = [0u8; 26];
            row[1] = 0x44;
            let mut expected = std::vec::Vec::new();
            for (n, at) in [5usize, 9, 13, 17, 21].into_iter().enumerate() {
                let amount = if rng.below(2) == 0 { 0 } else { rng.below(1000) + 1 };
                row[at..at + 4].copy_from_slice(&amount.to_le_bytes());
                if amount != 0 {
                    let to = 5;
                    expected.push(Action::Tribute { to, resource: resources[n], amount });
                }
            }
            row[25] = 5;
            let (out, count) = decoded(&row);
            assert_eq!(&out[..count], &expected[..], "round {round}");
            let mut change = [0u8; 18];
            change[1] = 0x9b;
            change[9] = 2;
            change[13] = (rng.below(7)) as u8;
            change[17] = rng.below(256) as u8;
            let (out, _) = decoded(&change);
            let Action::AddRemoveResources { add, .. } = out[0] else { panic!("a change") };
            assert_eq!(add, change[17] != 0, "round {round}: any nonzero byte adds");
            let mut stance = [0u8; 13];
            stance[1] = 0x99;
            stance[5] = 1;
            stance[9..13].copy_from_slice(&rng.below(3).to_le_bytes());
            let (out, _) = decoded(&stance);
            assert_eq!(out[0], Action::SetStance { other: 1, war: stance[9] != 0 });
        }
    }

    /// The cheat code (0x85) reads its code at 5 and its argument at 9, as the chat's
    /// `EEMCheatCode` (005c29fb) writes them at `+0x10` and `+0x14`, and a cut short of the
    /// argument is refused; the epoch (0x6c) and the whole map's sight (0x55) carry nothing.
    #[test]
    fn the_cheats_read_their_code_and_argument() {
        let mut cheat = [0u8; 13];
        cheat[1] = 0x85;
        cheat[5] = 0x0c;
        cheat[9..13].copy_from_slice(&6u32.to_le_bytes());
        let mut out = [Action::Resign; ACTIONS_MAX as usize];
        assert_eq!(decode(&cheat, &mut out), Ok(1));
        assert_eq!(out[0], Action::Cheat { code: 0x0c, argument: 6 });
        assert_eq!(decode(&cheat[..12], &mut out), Err(Error::Truncated), "the argument cut");
        assert_eq!(decode(&[0, 0x6c, 0xff, 1, 0], &mut out), Ok(1));
        assert_eq!(out[0], Action::IncrementEpoch);
        assert_eq!(decode(&[0, 0x55, 0xff, 1, 0], &mut out), Ok(1));
        assert_eq!(out[0], Action::ToggleWorldVisible);
    }
}

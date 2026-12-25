//! The civilization request (`EEMCivUpgradesRequested`, 0x7e) as the host reads it, and its
//! answer (`EEMCivUpgradesPurchased`, 0x7f; `notes/network_messages.md` 8.3,
//! `game::civilization_request`).
//!
//! The request (import 004b52bb) is the header, the player slot at 5 (`+0x38`), a string id at
//! 6 (`+0x34`, 0 from both senders, 005d5b00 and 006651d9), the count at 10 and that many `u16`
//! codes from 11, then the civilization's name as a string. A client sends it for the host
//! alone (slot 0xfe), so only the host runs it, in the tick that carries it. Its premade check
//! (`ComputePremadeCivsChecksum_0066987e`) needs the name, which no action carries, so this
//! reader makes it ([`Request::actions`]) and keeps the request until the world's answer comes
//! out ([`Request::answer`]): a 0x7f from the host (0xfe) for everyone with the request's
//! player, codes and name and the premade record's string id.

use game::civilization_purchase::{CODES_PER_PART, PARTS_MAX};
use game::civilization_record::NAME_BYTES_MAX;
use game::civilization_request::PremadeTable;
use game::command::Action;

use crate::original_engine::FROM_HOST;
use crate::original_messages::{self as messages, ENTRIES_MAX, Error, Fields};

/// The request's type and the answer's.
pub const REQUESTED: u8 = 0x7e;
pub const PURCHASED: u8 = 0x7f;
/// A person's request as `EECBEditableCivilization::Apply` (006651d9) makes it: a 0x7e from
/// `from_slot` for the host alone (slot 0xfe), the person's `player` slot, string id 0, the
/// `codes` and the civilization's `name`. Its length.
pub fn encode_request(
    (from_slot, player): (u8, u8),
    codes: &[u16],
    name: &[u8],
    out: &mut [u8],
) -> Result<u32, Error> {
    if u32::from(player) >= PLAYERS || name.len() > NAME_BYTES_MAX {
        return Err(Error::Range);
    }
    let mut fields = Fields::new(REQUESTED, from_slot, &[u32::from(player), 0])?;
    fields.for_slot = FROM_HOST;
    let length = messages::encode_text(&fields, codes, name, out)?;
    assert_eq!(out[1], REQUESTED, "a request");
    assert_eq!(out[2], FROM_HOST, "for the host alone");
    Ok(length)
}

/// The longest answer: the header, the player, the string id, the count, 255 codes, the
/// string's count, a kept name and its two zeros.
pub const ANSWER_BYTES_MAX: usize = 5 + 1 + 4 + 1 + 2 * ENTRIES_MAX + 4 + NAME_BYTES_MAX + 2;
/// The players a request may name: the world's slot and sixteen.
const PLAYERS: u32 = 17;

const _: () = assert!(ENTRIES_MAX <= u8::MAX as usize, "a count in a byte");
const _: () = assert!(PARTS_MAX * CODES_PER_PART == game::civilization::POWERS_MAX);

/// One request as `ImportMessage` (004b52bb) reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub player: u8,
    codes: [u16; ENTRIES_MAX],
    count: u8,
    name: [u8; NAME_BYTES_MAX],
    name_length: u16,
    /// The premade record's string id the check found (`FUN_0066987e`'s fourth argument).
    pub string_id: u32,
    /// Whether the premade table's check passed.
    pub premade: bool,
}

impl Request {
    /// A request from `message`, checked against `premades`. A name past
    /// `game::civilization_record::NAME_BYTES_MAX` is refused **[port]**.
    pub fn read(message: &[u8], premades: &PremadeTable) -> Result<Request, Error> {
        let text = messages::decode_text(message)?;
        if text.fields.kind != REQUESTED || text.text.len() > NAME_BYTES_MAX {
            return Err(Error::Range);
        }
        let player = u8::try_from(text.fields.values[0]).map_err(|_| Error::Range)?;
        if u32::from(player) >= PLAYERS {
            return Err(Error::Range);
        }
        let mut request = Request {
            player,
            codes: [0; ENTRIES_MAX],
            count: u8::try_from(text.entries.len() / 2).map_err(|_| Error::Range)?,
            name: [0; NAME_BYTES_MAX],
            name_length: u16::try_from(text.text.len()).expect("a bounded name"),
            string_id: 0,
            premade: false,
        };
        for (at, code) in request.codes[..usize::from(request.count)].iter_mut().enumerate() {
            *code = text.entry(at).ok_or(Error::Truncated)?;
        }
        request.name[..text.text.len()].copy_from_slice(text.text);
        (request.premade, request.string_id) = premades.check(request.name(), request.codes());
        assert!(u32::from(request.player) < PLAYERS, "a player slot");
        assert_eq!(request.codes().len() * 2, text.entries.len(), "every code read");
        Ok(request)
    }

    /// The codes asked for, all of them.
    pub fn codes(&self) -> &[u16] {
        let count = usize::from(self.count);
        assert!(count <= ENTRIES_MAX, "a bounded list");
        &self.codes[..count]
    }

    /// The civilization's name.
    pub fn name(&self) -> &[u8] {
        let length = usize::from(self.name_length);
        assert!(length <= NAME_BYTES_MAX, "a bounded name");
        &self.name[..length]
    }

    /// The request as the world's actions into `out`, one per
    /// `game::civilization_purchase::CODES_PER_PART` codes (one empty for none), first and
    /// last marked; codes past `game::civilization::POWERS_MAX` are dropped **[port]**. Their
    /// count.
    pub fn actions(&self, out: &mut [Action]) -> u32 {
        assert!(out.len() >= PARTS_MAX, "room for every part");
        let count = self.codes().len().min(game::civilization::POWERS_MAX);
        let parts = count.div_ceil(CODES_PER_PART).max(1);
        for (at, action) in out[..parts].iter_mut().enumerate() {
            let start = at * CODES_PER_PART;
            let taken = (count - start.min(count)).min(CODES_PER_PART);
            let mut codes = [0u16; CODES_PER_PART];
            codes[..taken].copy_from_slice(&self.codes[start..start + taken]);
            *action = Action::CivilizationRequest {
                player: self.player,
                codes,
                count: u8::try_from(taken).expect("a part's codes"),
                first: at == 0,
                last: at + 1 == parts,
                premade: self.premade,
            };
        }
        assert!(parts <= PARTS_MAX, "four parts at most");
        u32::try_from(parts).expect("a few parts")
    }

    /// The granted request's answer into `out`, as the host makes it (`FUN_005d5c7f(0x7f,
    /// player, codes, name, string id)`): from the host's slot, for everyone. Its length.
    pub fn answer(&self, out: &mut [u8]) -> Result<u32, Error> {
        let values = [u32::from(self.player), self.string_id];
        let fields = Fields::new(PURCHASED, FROM_HOST, &values)?;
        let length = messages::encode_text(&fields, self.codes(), self.name(), out)?;
        assert_eq!(out[1], PURCHASED, "an answer");
        assert!(crate::index(length) <= ANSWER_BYTES_MAX, "within the longest");
        Ok(length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request as a client sends it: player 2, two codes, the name.
    fn request(codes: &[u16], name: &[u8]) -> ([u8; ANSWER_BYTES_MAX], usize) {
        let mut fields = Fields::new(REQUESTED, 3, &[2, 0]).unwrap();
        fields.for_slot = FROM_HOST;
        let mut out = [0u8; ANSWER_BYTES_MAX];
        let length = messages::encode_text(&fields, codes, name, &mut out).unwrap();
        (out, length as usize)
    }

    /// The host reads a request whatever the premade table says, the check's result rides on
    /// every part, and the answer is a 0x7f from the host for everyone with the same player,
    /// codes and name, which the purchase's reader reads back as the same codes.
    #[test]
    fn a_request_becomes_parts_and_an_answer() {
        let codes: [u16; 18] = core::array::from_fn(|at| 0x40 + u16::try_from(at).unwrap());
        let (message, length) = request(&codes, b"Rome");
        let premades = PremadeTable::default();
        let read = Request::read(&message[..length], &premades).unwrap();
        assert_eq!((read.player, read.codes(), read.name()), (2, &codes[..], &b"Rome"[..]));
        assert!(!read.premade, "no premade civilization of that name");
        let mut actions = [Action::Resign; PARTS_MAX];
        assert_eq!(read.actions(&mut actions), 2, "sixteen, then two");
        let Action::CivilizationRequest { count, first, last, premade, .. } = actions[1] else {
            panic!("a request's part");
        };
        assert_eq!((count, first, last, premade), (2, false, true, false));
        let mut answer = [0u8; ANSWER_BYTES_MAX];
        let written = read.answer(&mut answer).unwrap() as usize;
        assert_eq!(answer[..5], [0, PURCHASED, 0xff, FROM_HOST, 0], "the host's, for everyone");
        assert_eq!(answer[5..11], [2, 0, 0, 0, 0, 18], "the player, no string id, the count");
        let mut bought = [Action::Resign; 5];
        let parts = crate::original_diplomacy::decode(&answer[..written], &mut bought).unwrap();
        assert_eq!(parts, 2, "the purchase's parts");
        let Action::CivilizationPurchase { player, codes: part, .. } = bought[0] else {
            panic!("a purchase's part");
        };
        assert_eq!((player, &part[..]), (2, &codes[..16]), "the codes asked for");
    }

    /// The request a client's Apply makes is the one the host reads: for the host alone, the
    /// person's slot and string id 0, the codes and the name, and out of range slots and names
    /// are refused before they are written.
    #[test]
    fn apply_writes_what_the_host_reads() {
        let codes = [0x41u16, 0x52, 0x63];
        let mut out = [0u8; ANSWER_BYTES_MAX];
        let length = encode_request((3, 2), &codes, b"Rome", &mut out).unwrap() as usize;
        assert_eq!(out[..5], [0, REQUESTED, FROM_HOST, 3, 0], "for the host alone, from slot 3");
        let read = Request::read(&out[..length], &PremadeTable::default()).unwrap();
        assert_eq!((read.player, read.codes(), read.name()), (2, &codes[..], &b"Rome"[..]));
        assert_eq!(encode_request((3, 17), &codes, b"x", &mut out), Err(Error::Range));
        let long = [b'x'; NAME_BYTES_MAX + 1];
        assert_eq!(encode_request((3, 2), &codes, &long, &mut out), Err(Error::Range));
    }

    /// A request with no codes is one empty part, and a request naming a slot past the
    /// sixteen players is refused at the edge.
    #[test]
    fn edges_of_a_request() {
        let (message, length) = request(&[], b"");
        let read = Request::read(&message[..length], &PremadeTable::default()).unwrap();
        let mut actions = [Action::Resign; PARTS_MAX];
        assert_eq!(read.actions(&mut actions), 1, "one empty part");
        let mut fields = Fields::new(REQUESTED, 3, &[17, 0]).unwrap();
        fields.for_slot = FROM_HOST;
        let mut out = [0u8; 64];
        let written = messages::encode_text(&fields, &[], b"x", &mut out).unwrap() as usize;
        let refused = Request::read(&out[..written], &PremadeTable::default());
        assert_eq!(refused, Err(Error::Range), "no player 17");
    }
}

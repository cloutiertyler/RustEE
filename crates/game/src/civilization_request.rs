//! The host's answer to a civilization request (`EEMCivUpgradesRequested`, 0x7e, `Execute`
//! 004b5447 calling `SendCivUpgradesPurchased_00668783`; `notes/network_messages.md` 8.3).
//!
//! A person who picks a civilization in the first five minutes (`EEUIEPDCSOk` 005d5b00, the
//! builder's 006651d9) sends 0x7e for the host alone (slot 0xfe): its player slot, the codes
//! and the civilization's name. Only the host runs it, in the tick that carries it (`EEServer`
//! executes an input for 0xff or 0xfe, 004c3839's loops, a client one for 0xff or its own
//! slot), and the host's messages counter does not count it (`DAT_00919b68` counts inputs for
//! everyone, 005470b0). The handler, for the player the message names:
//!
//! 1. it may still buy while `CanBuyCivilization` (00524ebb) is false or the player's
//!    `+0xb47` ("bought") is clear;
//! 2. the name and codes must match the premade table ([`PremadeTable::check`],
//!    `ComputePremadeCivsChecksum_0066987e`), unless the options' custom civilizations
//!    (`+0x406`, `DAT_00918816`), their `+0x409` (`crate::scenario_game`) or the editor's test
//!    play (`EEUIManager+0x13c`) is set; the premade record's string id goes in the answer;
//! 3. the player's record (`+0x468`) must afford every code (`EECivilization::CanAffordAll`
//!    00521a57, read from the disassembly: `lea ecx, [esi + 0x468]`), each against the points
//!    available alone, which limit only with custom civilizations (`DAT_00918c22`).
//!
//! Then it makes the answer, a 0x7f with the request's player, codes and name and that string
//! id, and sends it to everyone as the host's own input (`vcall 0x18` with 0xff), so it runs on
//! every peer in a later tick (`crate::civilization_purchase`); without a network game
//! (`+0x2e` clear) it would run at once. Otherwise it puts string 0x7c63 on the chat log of
//! every peer (a 0xa1 chat type 0 and a 0x7d line, both to everyone) and draws once from the
//! synchronized generator (`RandomIntInRange_005531c2(0, 1)` on the physics, 0066890b) **[sure]**.
//! That draw is the host's alone, so a refused request leaves the host's generator one draw
//! ahead of every client's: the original's own desynchronization, which the port keeps.
//!
//! **The port**: the reader (`lockstep::original_civilization`) computes the premade check
//! from the name, which no action carries, and gives one `Action::CivilizationRequest` per
//! [`CODES_PER_PART`] codes, first and last marked. The first makes the tests of steps 1 and
//! 2, the parts gather the codes, and the last makes step 3 and, refused, the draw. The
//! outcome waits in [`World::take_civilization_answers`] for the host's caller, which keeps the
//! name and string id and sends the messages. A request naming no player of the game would
//! read a null player in the original; the port ignores it **[port]**.

use crate::civilization::POWERS_MAX;
use crate::civilization_purchase::CODES_PER_PART;
use crate::world::World;

/// The answers one step can leave: a request for every player.
pub const ANSWERS_MAX: usize = crate::world::PLAYER_COUNT_MAX;
/// The premade civilizations a table holds at most (the user's data has 21).
pub const PREMADES_MAX: usize = 64;
/// The bytes of a premade civilization's name (`dbpremadecivs` `+0x8`, `text:100`).
pub const PREMADE_NAME_BYTES: usize = 100;
/// The chat log's string for a refused request (0x7c63).
pub const REFUSED_STRING: u32 = 0x7c63;

/// The host's answer to one request: the player it names and whether it is granted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub player: u8,
    pub granted: bool,
}

/// A request in progress between its parts, and the answers not yet taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Requests {
    /// The request being read: its tick, its player, whether steps 1 and 2 passed, and the
    /// codes so far. Never saved: a message's parts run in one tick.
    pending: Option<(u32, u8, bool)>,
    codes: [u16; POWERS_MAX],
    code_count: u8,
    answers: [Answer; ANSWERS_MAX],
    answer_count: u8,
}

impl Requests {
    /// How many answers wait for [`World::take_civilization_answers`].
    pub(crate) fn answers_waiting(&self) -> usize {
        let count = usize::from(self.answer_count);
        assert!(count <= ANSWERS_MAX, "a bounded outbox");
        assert!(self.code_count as usize <= POWERS_MAX, "a request's codes");
        count
    }
}

impl Default for Requests {
    fn default() -> Requests {
        let made = Requests {
            pending: None,
            codes: [0; POWERS_MAX],
            code_count: 0,
            answers: [Answer::default(); ANSWERS_MAX],
            answer_count: 0,
        };
        assert_eq!(made.answer_count, 0, "no answers");
        assert!(made.pending.is_none(), "nothing in progress");
        made
    }
}

impl Requests {
    /// What decides later play (`crate::world::fields`) at tick `now`: the request between its
    /// parts, one of an earlier tick being ignored. The answers wait for the host's caller.
    pub(crate) fn decides(&self, now: u32) -> impl core::fmt::Debug + PartialEq + '_ {
        let Requests { pending, codes, code_count, answers: _, answer_count } = self;
        let codes = &codes[..usize::from(*code_count)];
        assert!(usize::from(*answer_count) <= ANSWERS_MAX, "bounded answers");
        assert!(codes.len() <= POWERS_MAX, "bounded codes");
        pending.filter(|(tick, _, _)| *tick == now).map(|pending| (pending, codes))
    }
}

/// The premade civilizations (`dbpremadecivs`, the manager's `DAT_009174c0`): each one's name,
/// checksum (`+0x6c`) and display string id (`+0x70`), in the table's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PremadeTable {
    names: [[u8; PREMADE_NAME_BYTES]; PREMADES_MAX],
    name_lengths: [u8; PREMADES_MAX],
    checksums: [i32; PREMADES_MAX],
    string_ids: [u32; PREMADES_MAX],
    count: u8,
}

impl Default for PremadeTable {
    fn default() -> PremadeTable {
        PremadeTable {
            names: [[0; PREMADE_NAME_BYTES]; PREMADES_MAX],
            name_lengths: [0; PREMADES_MAX],
            checksums: [0; PREMADES_MAX],
            string_ids: [0; PREMADES_MAX],
            count: 0,
        }
    }
}

const _: () = assert!(PREMADES_MAX <= u8::MAX as usize, "a count in a byte");
const _: () = assert!(PREMADE_NAME_BYTES <= u8::MAX as usize, "a length in a byte");
const _: () = assert!(POWERS_MAX <= u8::MAX as usize, "a code count in a byte");

impl PremadeTable {
    /// The table from `dbpremadecivs.dat`'s bytes; records past [`PREMADES_MAX`] are not kept
    /// **[port]**.
    pub fn load(bytes: &[u8]) -> Result<PremadeTable, db::Error> {
        use db::generated::dbpremadecivs::{RECORD_BYTES, Row};
        let table = db::Table::parse(bytes, RECORD_BYTES)?;
        let mut made = PremadeTable::default();
        for position in 0..table.count() {
            let Some(row) = table.record(position).and_then(Row::new) else { continue };
            if usize::from(made.count) == PREMADES_MAX {
                break;
            }
            let at = usize::from(made.count);
            let name = row.name();
            let length = name.iter().position(|b| *b == 0).unwrap_or(name.len());
            let length = length.min(PREMADE_NAME_BYTES);
            made.names[at][..length].copy_from_slice(&name[..length]);
            made.name_lengths[at] = u8::try_from(length).expect("a bounded name");
            made.checksums[at] = row.checksum();
            made.string_ids[at] = u32::from_ne_bytes(row.display_string_id().to_ne_bytes());
            made.count += 1;
        }
        assert!(usize::from(made.count) <= PREMADES_MAX, "a bounded table");
        assert!(made.count == 0 || made.name_lengths[0] as usize <= PREMADE_NAME_BYTES);
        Ok(made)
    }

    /// How many premade civilizations the table holds.
    pub fn len(&self) -> usize {
        let count = usize::from(self.count);
        assert!(count <= PREMADES_MAX, "a bounded table");
        count
    }

    /// Whether the table holds none.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `ComputePremadeCivsChecksum_0066987e`: the first premade civilization whose name is
    /// `name` (`_mbscmp`, equal bytes) gives its string id, and the request passes when its
    /// checksum equals the request's: the count of codes, plus each byte of the name as a
    /// signed `char`, plus each code, in `int`. A name no premade civilization has fails, with
    /// string id 0.
    pub fn check(&self, name: &[u8], codes: &[u16]) -> (bool, u32) {
        let sum = premade_checksum(name, codes);
        for at in 0..self.len() {
            let length = usize::from(self.name_lengths[at]);
            if self.names[at][..length] == *name {
                assert!(length <= PREMADE_NAME_BYTES, "a kept name");
                return (self.checksums[at] == sum, self.string_ids[at]);
            }
        }
        assert!(self.len() <= PREMADES_MAX, "every record looked at");
        (false, 0)
    }
}

/// The request's side of `ComputePremadeCivsChecksum_0066987e`: the count of codes, each name
/// byte as a signed `char` (`UWideString::operator[]`) and each code, summed in `int`.
pub fn premade_checksum(name: &[u8], codes: &[u16]) -> i32 {
    let count = i32::try_from(codes.len()).unwrap_or(i32::MAX);
    let mut sum = count;
    for byte in name {
        sum = sum.wrapping_add(i32::from(i8::from_ne_bytes([*byte])));
    }
    for code in codes {
        sum = sum.wrapping_add(i32::from(*code));
    }
    assert!(codes.len() <= usize::from(u8::MAX), "a message's count is a byte");
    sum
}

impl World<'_> {
    /// One part of `SendCivUpgradesPurchased_00668783` for player `player`: its `codes`,
    /// `first` and `last` of the message's parts, and whether the premade table's check
    /// passed (see the module's documentation).
    pub(crate) fn civilization_request(
        &mut self,
        player: u8,
        codes: &[u16],
        (first, last): (bool, bool),
        premade: bool,
    ) {
        assert!(codes.len() <= CODES_PER_PART, "a part's codes");
        if self.player(player).is_none() {
            return;
        }
        let tick = self.tick();
        let can_buy = self.can_buy_civilization();
        let custom = self.civilizations.points_limited();
        // The options' `+0x406` is the custom civilizations option, as `DAT_00918c22` is.
        let may_buy = !can_buy || !self.civilizations.bought(player);
        let requests = &mut self.civilizations.requests;
        if first {
            let checked = premade || custom || !can_buy;
            requests.pending = Some((tick, player, may_buy && checked));
            requests.code_count = 0;
        }
        let Some((_, asker, passed)) = requests.pending.filter(|p| (p.0, p.1) == (tick, player))
        else {
            return;
        };
        for code in codes {
            let at = usize::from(requests.code_count);
            if at < POWERS_MAX {
                requests.codes[at] = *code;
                requests.code_count += 1;
            }
        }
        if last {
            self.answer_civilization_request(asker, passed);
        }
        assert!(asker == player, "the parts of one player's request");
        assert!(usize::from(self.civilizations.requests.code_count) <= POWERS_MAX, "bounded");
    }

    /// The request's end: `CanAffordAll` on the player's record with the points available,
    /// then the answer, or the refusal's draw.
    fn answer_civilization_request(&mut self, player: u8, passed: bool) {
        let requests = self.civilizations.requests;
        let list = &requests.codes[..usize::from(requests.code_count)];
        let mut record = *self.civilizations.record(player);
        record.available = self.civilization_points[usize::from(player)];
        let limited = self.civilizations.points_limited();
        let granted = passed && record.can_afford_all(self.civilization_categories, list, limited);
        if !granted {
            // `RandomIntInRange_005531c2(0, 1)` on the physics, after the refusal's chat.
            self.random_integer(0, 1);
        }
        let requests = &mut self.civilizations.requests;
        requests.pending = None;
        let at = usize::from(requests.answer_count);
        if at < ANSWERS_MAX {
            requests.answers[at] = Answer { player, granted };
            requests.answer_count += 1;
        }
        assert!(passed || !granted, "a failed test is never granted");
        assert!(usize::from(requests.answer_count) <= ANSWERS_MAX, "a bounded outbox");
    }

    /// The answers the requests run since the last call made, oldest first, for the host's
    /// caller to send: a granted one as a 0x7f to everyone, a refused one as string 0x7c63 on
    /// every chat log.
    pub fn take_civilization_answers(&mut self) -> ([Answer; ANSWERS_MAX], usize) {
        let requests = &mut self.civilizations.requests;
        let count = usize::from(requests.answer_count);
        let answers = requests.answers;
        requests.answer_count = 0;
        assert!(count <= ANSWERS_MAX, "a bounded outbox");
        assert_eq!(self.civilizations.requests.answer_count, 0, "taken");
        (answers, count)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::civilization::Category;
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;

    /// Category 0: slot 2 costs 12 points and each pick already made in it adds 3.
    fn categories() -> [Category; 1] {
        let mut category =
            Category { unit_set: 1, cost_increase_per_pick: 3, ..Category::default() };
        category.costs[1] = 0.125;
        [category]
    }

    /// One part of a request for `player`, as the reader makes it.
    fn part(world: &mut World<'_>, player: u8, list: &[u16], marks: (bool, bool), premade: bool) {
        let mut codes = [0u16; CODES_PER_PART];
        codes[..list.len()].copy_from_slice(list);
        let count = u8::try_from(list.len()).unwrap();
        let (first, last) = marks;
        let action = Action::CivilizationRequest { player, codes, count, first, last, premade };
        world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action });
    }

    /// `ComputePremadeCivsChecksum_0066987e`'s sum: the count, the name's bytes as signed
    /// `char`s and the codes; the first record of that name decides, and an unknown name
    /// fails with no string id.
    #[test]
    fn the_premade_check_sums_the_name_and_codes() {
        let name = b"Rome\xe9";
        let codes = [0x15u16, 0x60c];
        let expected = 2 + (82 + 111 + 109 + 101 - 23) + 0x15 + 0x60c;
        assert_eq!(premade_checksum(name, &codes), expected, "0xe9 is -23 as a char");
        let mut table = PremadeTable::default();
        table.names[0][..5].copy_from_slice(name);
        (table.name_lengths[0], table.checksums[0], table.string_ids[0]) = (5, expected, 31_820);
        table.names[1][..5].copy_from_slice(name);
        (table.name_lengths[1], table.checksums[1], table.string_ids[1]) = (5, 0, 31_821);
        table.count = 2;
        assert_eq!(table.check(name, &codes), (true, 31_820), "the first of the name");
        assert_eq!(table.check(name, &codes[..1]), (false, 31_820), "the codes differ");
        assert_eq!(table.check(b"Rom", &codes), (false, 0), "no such civilization");
        assert!(!table.is_empty() && table.len() == 2);
    }

    /// A request the host may grant is answered, and draws nothing; a refused one (a name
    /// that fails the premade check, or codes past the points with custom civilizations)
    /// draws once (0066890b), and a player who has bought is refused too.
    #[test]
    fn a_refused_request_draws_once() {
        let categories = categories();
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_civilization_rules(&categories, false);
        let code = crate::civilization_record::pack(0, 2);
        let mut other = Fixture::new();
        other.players = 3;
        let mut twin = other.world(5);
        part(&mut world, 2, &[code], (true, true), true);
        let (answers, count) = world.take_civilization_answers();
        assert_eq!(answers[..count], [Answer { player: 2, granted: true }], "granted");
        assert_eq!(world.random_integer(0, 1_000), twin.random_integer(0, 1_000), "no draw");
        part(&mut world, 2, &[code], (true, true), false);
        let (answers, count) = world.take_civilization_answers();
        assert_eq!(answers[..count], [Answer { player: 2, granted: false }], "refused");
        twin.random_integer(0, 1);
        assert_eq!(world.random_integer(0, 1_000), twin.random_integer(0, 1_000), "one draw");
        // With custom civilizations the premade check is skipped and the points limit: 12
        // points buy slot 2 alone, not two of it (12, then 15, each against 12).
        world.set_civilization_rules(&categories, true);
        world.add_civilization_points(2, 12);
        part(&mut world, 2, &[code], (true, false), false);
        part(&mut world, 2, &[code], (false, true), false);
        assert!(!world.take_civilization_answers().0[0].granted, "15 past 12");
        part(&mut world, 2, &[code], (true, true), false);
        assert!(world.take_civilization_answers().0[0].granted, "12 within 12");
        // A player who has bought may not again.
        let purchase = Action::CivilizationPurchase {
            player: 2,
            codes: [0; CODES_PER_PART],
            count: 0,
            first: true,
            last: true,
        };
        world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action: purchase });
        part(&mut world, 2, &[code], (true, true), true);
        assert!(!world.take_civilization_answers().0[0].granted, "bought already");
        assert_eq!(world.take_civilization_answers().1, 0, "all taken");
    }

    /// A lone last part from no first of this tick is ignored, as is a request for a player
    /// the game does not have.
    #[test]
    fn a_stray_part_is_ignored() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        part(&mut world, 2, &[], (false, true), true);
        part(&mut world, 9, &[], (true, true), true);
        assert_eq!(world.take_civilization_answers().1, 0, "nothing answered");
        part(&mut world, 1, &[], (true, true), true);
        assert_eq!(world.take_civilization_answers().1, 1, "an empty list is granted");
    }
}

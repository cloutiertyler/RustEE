//! The host's vote on an edict, as the original's server counts it (`notes/network_messages.md`
//! 3.4): a proposal (0x41) opens a vote, each peer's vote (0x42) is counted once, and when the
//! expected number of votes is in the host announces the result to everyone (0x43, new edict
//! enacted, from the server's slot 0xfe).
//!
//! The host's input handler (`EEServer` 004c3c97..004c3d7e) sends a proposal's `u16` edict to
//! `StartVote` (004c4503) and a vote to `CastVote` (004c4adb) with the sender's slot, the vote's
//! choice byte (7) and its weight byte (8).
//!
//! `StartVote`: when a vote is still open, the slots that have not voted are counted in, from
//! slot 1 up, as votes for with no weight, until the votes cast reach the game's player count
//! less one (`DAT_009183cc`); then the new vote opens with nothing counted and no slot voted.
//! The original searches the slots without end when none is left; the port stops.
//!
//! `CastVote`: a slot that has voted is ignored; otherwise the count rises, the slot is marked,
//! and the weight is added to the yes total when the choice is 1, else to the no total. When the
//! count reaches the number of voters the server expects (`+0x1fd`), the edict passes if the
//! yes total exceeds the no total (both zero, equal or fewer: it fails), the result goes out,
//! and the edict, totals and count are cleared (the marks stay until the next proposal).

use super::original_messages::{Fields, encode};

/// The new-edict-enacted message's type and its size.
pub const NEW_EDICT_ENACTED: u8 = 0x43;
pub const ENACTED_BYTES: u32 = 12;
/// The slot the host's own messages come from.
const FROM_SERVER: u8 = 0xfe;

/// A vote's outcome, announced to everyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Enacted {
    pub edict: u16,
    pub yes: u16,
    pub no: u16,
    pub passed: bool,
}

impl Enacted {
    /// The new-edict-enacted message (0x43: `u16` edict, `u16` yes, `u16` no, `u8` result;
    /// built by `FUN_004c515f`).
    pub fn encode(&self) -> [u8; ENACTED_BYTES as usize] {
        let values = [
            u32::from(self.edict),
            u32::from(self.yes),
            u32::from(self.no),
            u32::from(self.passed),
        ];
        let mut fields = Fields::new(NEW_EDICT_ENACTED, FROM_SERVER, &values).expect("four fields");
        fields.for_slot = 0xff;
        let mut out = [0u8; ENACTED_BYTES as usize];
        let size = encode(&fields, &mut out).expect("the layout's twelve bytes");
        assert_eq!(size, ENACTED_BYTES, "the size table's");
        assert_eq!(out[3], FROM_SERVER, "from the server");
        out
    }
}

/// The host's vote in progress (`EEServer+0x22c..+0x334`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vote {
    /// The edict voted on; 0 when no vote is open.
    edict: u16,
    yes: u16,
    no: u16,
    /// Votes cast (a byte).
    cast: u8,
    /// Which slots have voted.
    voted: [bool; 256],
}

impl Default for Vote {
    fn default() -> Vote {
        let vote = Vote { edict: 0, yes: 0, no: 0, cast: 0, voted: [false; 256] };
        assert_eq!(vote.edict, 0, "no vote open");
        assert!(vote.voted.iter().all(|v| !v), "nobody has voted");
        vote
    }
}

impl Vote {
    /// The edict being voted on, if a vote is open.
    pub fn open(&self) -> Option<u16> {
        // A vote cast with no proposal open still counts, as the original's does, so totals
        // without an edict are no invariant.
        assert!(self.voted.len() == 256, "a mark a slot");
        (self.edict != 0).then_some(self.edict)
    }

    /// A proposal of `edict` (`StartVote`): an open vote is first completed with the slots
    /// that have not voted, which may announce its result through `announce`. `players` is the
    /// game's player count, `voters` the number of votes the server waits for.
    pub fn start(
        &mut self,
        edict: u16,
        players: u32,
        voters: u8,
        announce: &mut dyn FnMut(Enacted),
    ) {
        if self.edict != 0 {
            let mut counted = self.cast;
            let mut last = 0u8;
            while u32::from(counted) < players.saturating_sub(1) {
                let first = u16::from(last.wrapping_add(1));
                let Some(slot) = (first..0x100).find(|s| !self.voted[usize::from(*s)]) else {
                    break;
                };
                last = u8::try_from(slot).expect("below 0x100");
                self.cast(last, 1, 0, voters, announce);
                counted = counted.wrapping_add(1);
            }
        }
        self.cast = 0;
        self.edict = edict;
        self.yes = 0;
        self.no = 0;
        self.voted = [false; 256];
        assert_eq!(self.cast, 0, "nothing counted");
        assert!(self.voted.iter().all(|v| !v), "nobody has voted");
    }

    /// Slot `slot`'s vote (`CastVote`): `choice` 1 adds `weight` to the yes total, any other to
    /// the no total. When the count reaches `voters` the result goes to `announce`.
    pub fn cast(
        &mut self,
        slot: u8,
        choice: u8,
        weight: u8,
        voters: u8,
        announce: &mut dyn FnMut(Enacted),
    ) {
        if self.voted[usize::from(slot)] {
            return;
        }
        self.cast = self.cast.wrapping_add(1);
        self.voted[usize::from(slot)] = true;
        if choice == 1 {
            self.yes = self.yes.wrapping_add(u16::from(weight));
        } else {
            self.no = self.no.wrapping_add(u16::from(weight));
        }
        if self.cast != voters {
            return;
        }
        let enacted =
            Enacted { edict: self.edict, yes: self.yes, no: self.no, passed: self.yes > self.no };
        announce(enacted);
        self.cast = 0;
        self.yes = 0;
        self.edict = 0;
        self.no = 0;
        assert!(self.voted[usize::from(slot)], "the slot stays marked");
        assert!(!enacted.passed || enacted.yes > 0, "a passed edict had votes for it");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The announcements heard, in order.
    #[derive(Default)]
    struct Heard {
        results: [Option<Enacted>; 4],
        count: usize,
    }

    impl Heard {
        fn push(&mut self, enacted: Enacted) {
            self.results[self.count] = Some(enacted);
            self.count += 1;
        }
    }

    /// Three voters: two weighted votes for and one against pass the edict, announced once all
    /// three are in; a slot's second vote is ignored; equal totals, or none, fail.
    #[test]
    fn votes_are_counted_once_and_the_majority_of_weight_decides() {
        let mut vote = Vote::default();
        let mut heard = Heard::default();
        vote.start(7, 4, 3, &mut |e| heard.push(e));
        assert_eq!(vote.open(), Some(7));
        vote.cast(1, 1, 2, 3, &mut |e| heard.push(e));
        vote.cast(1, 0, 9, 3, &mut |e| heard.push(e));
        vote.cast(2, 0, 3, 3, &mut |e| heard.push(e));
        vote.cast(3, 1, 2, 3, &mut |e| heard.push(e));
        assert_eq!(heard.results[0], Some(Enacted { edict: 7, yes: 4, no: 3, passed: true }));
        assert_eq!(vote.open(), None, "cleared after the result");
        vote.start(8, 4, 2, &mut |e| heard.push(e));
        vote.cast(1, 1, 1, 2, &mut |e| heard.push(e));
        vote.cast(2, 5, 1, 2, &mut |e| heard.push(e));
        vote.start(9, 4, 1, &mut |e| heard.push(e));
        vote.cast(4, 1, 0, 1, &mut |e| heard.push(e));
        let tie = Enacted { edict: 8, yes: 1, no: 1, passed: false };
        assert_eq!(heard.results[1], Some(tie), "a tie fails");
        let none = Enacted { edict: 9, yes: 0, no: 0, passed: false };
        assert_eq!(heard.results[2], Some(none), "no weight");
        assert_eq!(heard.count, 3, "one announcement a vote");
    }

    /// A proposal while a vote is open counts the silent slots in from slot 1, as votes for
    /// with no weight, up to the player count less one, which can close the old vote.
    #[test]
    fn a_new_proposal_completes_the_open_vote() {
        let mut vote = Vote::default();
        let mut heard = Heard::default();
        vote.start(5, 4, 3, &mut |e| heard.push(e));
        vote.cast(2, 0, 1, 3, &mut |e| heard.push(e));
        vote.start(6, 4, 3, &mut |e| heard.push(e));
        let closed = Enacted { edict: 5, yes: 0, no: 1, passed: false };
        assert_eq!((heard.results[0], heard.count), (Some(closed), 1));
        assert_eq!(vote.open(), Some(6));
        let message = closed.encode();
        assert_eq!(message, [0, 0x43, 0xff, 0xfe, 0, 5, 0, 0, 0, 1, 0, 0]);
    }
}

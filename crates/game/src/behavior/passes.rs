//! What the searches of one gatherer found of the trees beside it (`super::search`), kept while
//! it passes over one after another.
//!
//! A gatherer whose tree has no standing point searches again without it, hundreds of times in one
//! tick (`World::resource_destination`), and every search asks the same trees whether a tile
//! beside them is free and in whose region it lies: the worst ticks of a late game were these.
//! Between those searches nothing moves, so an answer once found is the answer until the next
//! gatherer begins. The room one search lists its trees in is here too, so that a search need not
//! clear it. Scratch: never saved, compared or checksummed.

use super::search::{CANDIDATES_MAX, Candidate};
use crate::units::UNIT_COUNT_MAX;
use core::cell::Cell;

/// The least bits of an entry tell the answer, the rest the pass that found it.
const ANSWER_BITS: u32 = 2;
const PASS_MAX: u32 = u32::MAX >> ANSWER_BITS;

const _: () = assert!(PASS_MAX > UNIT_COUNT_MAX, "passes enough between two clearings");

/// Whether a tile beside a resource is free to the gatherer, and in which region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Beside {
    /// No tile beside it is free.
    Full,
    /// The free tile lies in the gatherer's region, or costs nothing more.
    Near,
    /// It lies in another region.
    Apart,
}

/// The answers of the pass at hand, by the resource's slot.
#[derive(Debug)]
pub(crate) struct Passes {
    pass: Cell<u32>,
    answers: [Cell<u32>; UNIT_COUNT_MAX as usize],
    /// The resources the search at hand considers, and those of them its ring reaches.
    pub(super) candidates: [Cell<Candidate>; CANDIDATES_MAX],
    pub(super) on_ring: [Cell<u16>; CANDIDATES_MAX],
}

impl Passes {
    /// No answer known: pass 0 is never the one at hand once a search runs.
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the path tables")]
    pub(crate) fn new() -> Passes {
        let passes = Passes {
            pass: Cell::new(0),
            answers: [const { Cell::new(0) }; UNIT_COUNT_MAX as usize],
            candidates: [const { Cell::new(Candidate::NONE) }; CANDIDATES_MAX],
            on_ring: [const { Cell::new(0) }; CANDIDATES_MAX],
        };
        assert_eq!(passes.pass.get(), 0, "no pass yet");
        assert!(passes.answers.iter().all(|answer| answer.get() == 0), "nothing found");
        passes
    }

    /// Another gatherer begins, or the same one after something may have moved.
    pub(crate) fn begin(&self) {
        if self.pass.get() == PASS_MAX {
            self.answers.iter().for_each(|answer| answer.set(0));
            self.pass.set(0);
        }
        self.pass.set(self.pass.get() + 1);
        assert!((1..=PASS_MAX).contains(&self.pass.get()), "a pass an entry holds");
    }

    /// The pass at hand, by which a gatherer that searches on tells that none began since.
    pub(crate) fn at_hand(&self) -> u32 {
        let pass = self.pass.get();
        assert!(pass > 0, "one began");
        assert!(pass <= PASS_MAX, "a pass an entry holds");
        pass
    }

    /// The answer this pass has for `slot`, if any. Asked for every tree a ring reaches, so it
    /// asserts nothing.
    pub(crate) fn known(&self, slot: u32) -> Option<Beside> {
        let entry = self.answers[crate::map::index(slot)].get();
        if entry >> ANSWER_BITS != self.pass.get() {
            return None;
        }
        Some(match entry & 3 {
            0 => Beside::Full,
            1 => Beside::Near,
            _ => Beside::Apart,
        })
    }

    /// Keeps `answer` for `slot` until the pass ends.
    pub(crate) fn keep(&self, slot: u32, answer: Beside) {
        assert!(self.pass.get() > 0, "a pass is at hand");
        self.answers[crate::map::index(slot)].set(self.pass.get() << ANSWER_BITS | answer as u32);
        assert_eq!(self.known(slot), Some(answer), "kept");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Beside, PASS_MAX, Passes};

    /// An answer lasts its pass and no longer, also when the passes' count starts over.
    #[test]
    fn an_answer_lasts_its_pass() {
        let passes = std::boxed::Box::new(Passes::new());
        passes.begin();
        for (slot, answer) in [(0, Beside::Full), (9, Beside::Near), (65_535, Beside::Apart)] {
            assert_eq!(passes.known(slot), None);
            passes.keep(slot, answer);
            assert_eq!(passes.known(slot), Some(answer));
        }
        passes.begin();
        assert_eq!(passes.known(9), None, "another gatherer asks again");
        passes.pass.set(1);
        passes.keep(9, Beside::Near);
        passes.pass.set(PASS_MAX);
        passes.begin();
        assert_eq!(
            (passes.pass.get(), passes.known(9)),
            (1, None),
            "cleared as the count starts over"
        );
    }
}

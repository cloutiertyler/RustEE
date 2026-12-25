//! A record of the synchronized generator's draws, for the parity harness (`notes/parity.md`
//! 7.12): each draw with the place in the port's source that made it, so that a tick whose
//! generator ends elsewhere than the original's can be read draw by draw. Off by default; when
//! off a draw costs one test. The record is a fixed buffer in the world, filled in draw order
//! and never read by the simulation, so tracing changes no state.
//!
//! The world's draw helpers are `#[track_caller]`, so a draw's place is the line that called
//! the helper. Draws made through [`crate::world::World::map_and_random`] (the engine's point
//! sets) do not pass a helper: they are found by the state moving more than the helpers
//! account for, and charged to the place that asked for the generator.

use core::panic::Location;

/// The draws kept; later ones are counted, not kept. Normal ticks draw a handful, the loading of
/// a game saved late with several computer players a few hundred.
pub const DRAWS_MAX: usize = 512;

/// Steps searched to attribute untracked draws, at most.
const UNTRACKED_MAX: u32 = 4096;

/// One draw, or a run of untracked draws, and where it came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draw {
    /// The world's clock when it was drawn (commands draw on the previous tick's clock).
    pub tick: u32,
    /// The source file and line that drew.
    pub file: &'static str,
    pub line: u32,
    /// How many draws this entry stands for: 1 for a helper, more for an untracked run.
    pub count: u32,
    /// The generator's state after the draw.
    pub state: u32,
}

const EMPTY: Draw = Draw { tick: 0, file: "", line: 0, count: 0, state: 0 };

/// The record: off, or on with the draws since it was last cleared.
#[derive(Debug)]
pub struct Trace {
    on: bool,
    entries: [Draw; DRAWS_MAX],
    count: u32,
    /// Draws past the buffer's end.
    dropped: u32,
    /// The state after the last draw accounted for.
    state: u32,
    /// Where the generator was last handed out whole, for untracked draws.
    lent: Option<&'static Location<'static>>,
}

impl Trace {
    pub const OFF: Trace = Trace {
        on: false,
        entries: [EMPTY; DRAWS_MAX],
        count: 0,
        dropped: 0,
        state: 0,
        lent: None,
    };

    pub fn on(&self) -> bool {
        self.on
    }

    /// Turns the record on or off and clears it; `state` is the generator's now.
    pub(crate) fn set(&mut self, on: bool, state: u32) {
        self.on = on;
        self.clear(state);
        assert_eq!(self.on, on);
        assert_eq!(self.count, 0, "cleared");
    }

    /// Forgets the draws kept, from the generator's `state`.
    pub(crate) fn clear(&mut self, state: u32) {
        self.count = 0;
        self.dropped = 0;
        self.state = state;
        assert!(self.kept().is_empty());
    }

    /// Follows the generator as a file puts it back to `state`: the draws after the one that left
    /// it there are forgotten, be it kept or only counted, or, with none that did, all of them.
    pub(crate) fn rewind(&mut self, state: u32) {
        if !self.on {
            return;
        }
        match self.kept().iter().rposition(|draw| draw.state == state) {
            Some(last) => {
                self.count = u32::try_from(last + 1).expect("bounded by DRAWS_MAX");
                self.dropped = 0;
                self.state = state;
            }
            None => {
                // Past the buffer's end the draws are counted, so the state may be among them.
                let last = self.kept().last().map_or(state, |draw| draw.state);
                let past = if self.dropped == 0 { 0 } else { steps(last, state) };
                if (1..=self.dropped).contains(&past) && past < UNTRACKED_MAX {
                    (self.dropped, self.state) = (past, state);
                    return;
                }
                self.clear(state);
            }
        }
        assert_eq!(self.state, state, "followed");
        assert!(self.kept().last().is_none_or(|draw| draw.state == state), "nothing after it");
    }

    /// The draws kept, in order.
    pub fn kept(&self) -> &[Draw] {
        let count = self.count as usize;
        assert!(count <= DRAWS_MAX);
        &self.entries[..count]
    }

    /// Draws made past the buffer's end.
    pub fn dropped(&self) -> u32 {
        self.dropped
    }

    /// Remembers who asked for the whole generator, for draws it makes without a helper.
    pub(crate) fn lend(&mut self, location: &'static Location<'static>, state: u32) {
        if !self.on {
            return;
        }
        self.settle(state);
        self.lent = Some(location);
        assert_eq!(self.state, state, "settled");
    }

    /// Records one helper's draw at `location`, which left the generator at `state`.
    pub(crate) fn record(&mut self, location: &'static Location<'static>, tick: u32, state: u32) {
        if !self.on {
            return;
        }
        let before = previous(state);
        self.settle_at(before, tick);
        self.push(Draw { tick, file: location.file(), line: location.line(), count: 1, state });
        assert_eq!(self.state, state, "accounted for");
    }

    /// Accounts for draws made since the last record without a helper, up to `state`.
    pub(crate) fn settle(&mut self, state: u32) {
        let tick = self.kept().last().map_or(0, |d| d.tick);
        self.settle_at(state, tick);
    }

    fn settle_at(&mut self, state: u32, tick: u32) {
        if self.state == state {
            return;
        }
        let count = steps(self.state, state);
        let (file, line) = match self.lent {
            Some(location) => (location.file(), location.line()),
            None => ("untracked", 0),
        };
        self.push(Draw { tick, file, line, count, state });
        assert_eq!(self.state, state);
    }

    fn push(&mut self, draw: Draw) {
        assert!(draw.count > 0, "an entry stands for a draw");
        let index = self.count as usize;
        if index < DRAWS_MAX {
            self.entries[index] = draw;
            self.count += 1;
        } else {
            self.dropped = self.dropped.saturating_add(draw.count);
        }
        self.state = draw.state;
        assert!(self.count as usize <= DRAWS_MAX);
    }
}

/// The state one draw before `state`: the generator's step inverted, subtracting the increment
/// and multiplying by the multiplier's inverse.
fn previous(state: u32) -> u32 {
    const MODULUS: u32 = 1 << 31;
    const INVERSE: u32 = inverse(214_013);
    let back = state.wrapping_sub(2_531_011).wrapping_mul(INVERSE) % MODULUS;
    assert!(back < MODULUS);
    back
}

/// The multiplicative inverse of an odd `value` modulo 2^32 (Newton's iteration), which is also
/// its inverse modulo 2^31.
const fn inverse(value: u32) -> u32 {
    let mut x = value;
    let mut round = 0;
    while round < 5 {
        x = x.wrapping_mul(2u32.wrapping_sub(value.wrapping_mul(x)));
        round += 1;
    }
    x
}

const _: () = assert!(inverse(214_013).wrapping_mul(214_013) == 1);

/// Draws from `from` to `to`, searched up to [`UNTRACKED_MAX`]; the bound if not reached.
fn steps(from: u32, to: u32) -> u32 {
    let mut random = rts_engine::random::Random::with_state(from);
    for count in 1..=UNTRACKED_MAX {
        if random.next_in_series() == to {
            return count;
        }
    }
    UNTRACKED_MAX
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One step back undoes one step forward, for a few states.
    #[test]
    fn previous_undoes_a_draw() {
        for seed in [1u32, 2, 12345, 0x455a_e566, (1 << 31) - 1] {
            let mut random = rts_engine::random::Random::with_state(seed);
            let next = random.next_in_series();
            assert_eq!(previous(next), seed % (1 << 31));
        }
    }

    /// Helper draws are kept one by one; a lent generator's draws become one entry.
    #[test]
    fn records_helpers_and_untracked_runs() {
        let mut trace = Trace::OFF;
        let mut random = rts_engine::random::Random::with_state(7);
        trace.record(Location::caller(), 0, random.next_in_series());
        assert!(trace.kept().is_empty(), "off records nothing");
        trace.set(true, random.state());
        trace.record(Location::caller(), 1, random.next_in_series());
        trace.lend(Location::caller(), random.state());
        random.next_in_series();
        random.next_in_series();
        trace.record(Location::caller(), 1, random.next_in_series());
        let counts: [u32; 3] = core::array::from_fn(|i| trace.kept()[i].count);
        assert_eq!(counts, [1, 2, 1]);
        assert_eq!(trace.kept()[2].state, random.state());
    }
    /// A generator put back to the state a draw left it in loses the later draws from the record;
    /// put to a state no draw left, it loses them all.
    #[test]
    fn a_generator_put_back_forgets_the_later_draws() {
        let mut trace = Trace::OFF;
        let mut random = rts_engine::random::Random::with_state(7);
        trace.set(true, random.state());
        let states = [0; 3].map(|_| random.next_in_series());
        for state in states {
            trace.record(Location::caller(), 1, state);
        }
        trace.rewind(states[1]);
        assert_eq!(trace.kept().last().map(|d| d.state), Some(states[1]));
        assert_eq!(trace.kept().len(), 2, "the third is forgotten");
        trace.record(Location::caller(), 1, states[2]);
        assert_eq!(trace.kept().len(), 3, "and the record goes on from there");
        for _ in 0..DRAWS_MAX {
            trace.record(Location::caller(), 1, random.next_in_series());
        }
        assert_eq!((trace.kept().len(), trace.dropped()), (DRAWS_MAX, 3), "three only counted");
        let mut again = rts_engine::random::Random::with_state(trace.kept()[DRAWS_MAX - 1].state);
        trace.rewind(again.next_in_series());
        assert_eq!((trace.kept().len(), trace.dropped()), (DRAWS_MAX, 1), "back to the first");
        trace.rewind(99);
        assert!(trace.kept().is_empty(), "a new word, a new record");
    }
}

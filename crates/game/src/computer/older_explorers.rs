//! The computer players' state in a save older than version 272, so a game saved before still
//! loads.
//!
//! Until then the explorers a computer player had asked for stood with its explorers, and at the
//! end of the state an original saved game left held; they are the personnel's requests now
//! (`computer::personnel`, `ExploreRequest`). And a wall manager had room for eight pairs. The
//! pool's and the walls' readers here give the old words in the layout of now, for the reader of
//! now; `computer::older` reads the two states, and puts the explorers asked for in [`Asked`].

use super::personnel::{EXPLORE_HEAD, ExploreRequest, POOL_WORDS, Pool};
use super::walls::{PAIRS_AT, PAIRS_HEAD, WALL_WORDS};
use crate::world::PLAYER_COUNT_MAX;

/// The first version with the layout of now.
pub(crate) const VERSION: u32 = 272;
/// Explorers a computer player could ask for, two words each.
pub(crate) const ASKED_MAX: usize = 3;
/// The pairs a wall manager had room for.
pub(crate) const OLD_PAIRS: usize = 8;
/// A pool's old words: all before the explorers' requests.
pub(crate) const OLD_POOL_WORDS: usize = POOL_WORDS - 1 - 3 * EXPLORE_HEAD;
const _: () = assert!(ASKED_MAX <= EXPLORE_HEAD, "room for each");
const _: () = assert!(OLD_PAIRS <= PAIRS_HEAD, "room for each");

/// What reads the next word, `None` past the last.
type Next<'a> = &'a mut dyn FnMut() -> Option<u32>;

/// The explorers each player had asked for: the class and when it is given up, oldest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Asked {
    entries: [[(u16, u32); ASKED_MAX]; PLAYER_COUNT_MAX],
    counts: [usize; PLAYER_COUNT_MAX],
}

impl Asked {
    /// Player `slot`'s `count` requests, read from the words each took: the class with its kind
    /// above it, and the time.
    pub(super) fn read(
        &mut self,
        slot: usize,
        count: usize,
        words: [u32; 2 * ASKED_MAX],
    ) -> Option<()> {
        assert!(slot < PLAYER_COUNT_MAX, "a player slot");
        let entries = self.entries[slot].get_mut(..count)?;
        for (entry, pair) in entries.iter_mut().zip(words.chunks_exact(2)) {
            let class = u16::try_from(pair[0] & 0xffff).expect("masked");
            if class == 0 {
                return None;
            }
            *entry = (class, pair[1]);
        }
        self.counts[slot] = count;
        assert!(count <= ASKED_MAX, "a bounded list");
        Some(())
    }

    /// Player `slot`'s requests join those of its personnel `pool`, after every other, none of
    /// them filled: which unit a request waited for was not kept.
    pub(crate) fn join(&self, slot: usize, pool: &mut Pool) {
        let before = pool.explore_requests().len();
        for &(class, until_ms) in &self.entries[slot][..self.counts[slot]] {
            let request =
                ExploreRequest { class, sequence: pool.next_request(), unit: 0, until_ms };
            let joined = pool.ask_explorer(request);
            assert!(joined, "a few beside a few");
        }
        assert!(pool.explore_requests().len() >= before, "none lost");
        assert!(self.counts[slot] <= ASKED_MAX, "a bounded list");
    }
}

/// `N` words of `next`.
fn taken<const N: usize>(next: Next<'_>) -> Option<[u32; N]> {
    const { assert!(N > 0, "some words") };
    let mut words = [0u32; N];
    for word in &mut words {
        *word = next()?;
    }
    Some(words)
}

/// A personnel pool's words, with no explorer asked for.
pub(crate) fn pool(next: Next<'_>) -> Option<[u32; POOL_WORDS]> {
    let old: [u32; OLD_POOL_WORDS] = taken(next)?;
    let mut words = [0u32; POOL_WORDS];
    words[..OLD_POOL_WORDS].copy_from_slice(&old);
    assert!(words[OLD_POOL_WORDS..].iter().all(|w| *w == 0), "no request");
    const { assert!(OLD_POOL_WORDS < POOL_WORDS, "the requests follow") };
    Some(words)
}

/// A wall manager's words, the fixed pairs past the eight it had room for empty.
pub(crate) fn walls(next: Next<'_>) -> Option<[u32; WALL_WORDS]> {
    let mut words = [0u32; WALL_WORDS];
    let (kept, rest) = (PAIRS_AT + 2 * OLD_PAIRS, PAIRS_AT + 2 * PAIRS_HEAD);
    for word in words[..kept].iter_mut() {
        *word = next()?;
    }
    for word in words[rest..].iter_mut() {
        *word = next()?;
    }
    assert!(words[kept..rest].iter().all(|w| *w == 0), "no pair past them");
    assert!(kept < rest && rest < WALL_WORDS, "the pieces follow");
    Some(words)
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec::Vec;

    /// A reader of `words`, which ends with them.
    fn reader(words: &[u32]) -> impl FnMut() -> Option<u32> + '_ {
        let mut left = words.iter();
        move || left.next().copied()
    }

    /// The explorers asked for join a pool open, oldest first; a fourth, and one for no class, are
    /// refused.
    #[test]
    fn explorers_asked_for_join_the_pool() {
        let mut asked = Asked::default();
        assert!(asked.read(3, 2, [1 << 16 | 7, 70, 2 << 16 | 9, 80, 0, 0]).is_some());
        let mut pool = Pool::default();
        asked.join(3, &mut pool);
        let of = |r: &ExploreRequest| (r.class, r.sequence, r.unit, r.until_ms);
        let requests: Vec<_> = pool.explore_requests().iter().map(of).collect();
        assert_eq!(requests, [(7, 0, 0, 70), (9, 1, 0, 80)], "open, oldest first");
        asked.join(4, &mut pool);
        assert_eq!(pool.explore_requests().len(), 2, "the others asked for none");
        assert!(asked.read(3, 4, [7; 6]).is_none(), "a fourth");
        assert!(asked.read(3, 1, [0; 6]).is_none(), "no class");
    }

    /// A pool and a wall manager put as the old layout had them are read back.
    #[test]
    fn the_old_pool_and_walls_are_read_as_now() {
        let now = Pool::default().words();
        assert_eq!(pool(&mut reader(&now[..OLD_POOL_WORDS])), Some(now));
        assert!(pool(&mut reader(&now[..OLD_POOL_WORDS - 1])).is_none(), "cut short");

        let mut now = [0u32; WALL_WORDS];
        let empty = PAIRS_AT + 2 * OLD_PAIRS..PAIRS_AT + 2 * PAIRS_HEAD;
        for (at, word) in now.iter_mut().enumerate().filter(|(at, _)| !empty.contains(at)) {
            *word = u32::try_from(at).unwrap() + 1;
        }
        let old: Vec<u32> = [&now[..empty.start], &now[empty.end..]].concat();
        assert_eq!(walls(&mut reader(&old)), Some(now));
    }
}

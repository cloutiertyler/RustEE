//! The computer players' state in a save older than version 273, so a game saved before still
//! loads.
//!
//! Until then a computer player's thirty-two requests and thirty-two resource centers were
//! written whole, used or not, and a request's count was a byte. Each reader here takes the old
//! words from the save and hands them on as the version after writes them, to that version's own
//! reader. Before version 272 the explorers asked for lay among them (`super::older_explorers`).

use super::loaded::{self, Held};
use super::older_explorers::Asked;
use super::{COMPUTER_WORDS, DEMAND_AT, Present, State, TARGETS_AT, centers::Centers};
use crate::world::PLAYER_COUNT_MAX;

/// The first version with the layout of now.
pub(crate) const VERSION: u32 = 273;
/// The version that added a held state's defense timers (`computer::loaded`).
pub(crate) const DEFENSE_VERSION: u32 = 279;
/// The requests and the centers a computer player had, and the sites of a center.
const OLD_REQUESTS: usize = 32;
/// The explorers it kept at most, all in the fixed words.
const OLD_EXPLORERS: u32 = 3;
pub(crate) const OLD_CENTERS: usize = 32;
pub(crate) const OLD_SITES: usize = 32;
/// One computer player's old words: the state of now, its requests' words before the base and
/// their spots before the demand. The explorers asked for are apart.
pub(crate) const OLD_COMPUTER: usize = COMPUTER_WORDS + 2 * OLD_REQUESTS;
/// A held state's old words: the requests after their count. The explorers asked for are apart.
pub(crate) const OLD_LOADED: usize = loaded::WORDS + 2 * OLD_REQUESTS;
/// The most words a reader hands on at once.
const FEED_MAX: usize = 2 + OLD_CENTERS * (2 + OLD_SITES);
const _: () = assert!(OLD_COMPUTER < FEED_MAX && OLD_LOADED < FEED_MAX, "room");

/// What reads the next word, `None` past the last.
type Next<'a> = &'a mut dyn FnMut() -> Option<u32>;

/// Words waiting to be handed on.
struct Feed {
    words: [u32; FEED_MAX],
    at: usize,
    count: usize,
}

impl Feed {
    const EMPTY: Feed = Feed { words: [0; FEED_MAX], at: 0, count: 0 };

    fn push(&mut self, words: &[u32]) {
        let end = self.count + words.len();
        assert!(end <= FEED_MAX, "within the room asked for");
        self.words[self.count..end].copy_from_slice(words);
        self.count = end;
        assert!(self.at <= self.count, "in order");
    }

    /// The next word, after `fill` has refilled an empty feed.
    fn next(&mut self, fill: impl FnOnce(&mut Feed) -> Option<()>) -> Option<u32> {
        if self.at == self.count {
            (self.at, self.count) = (0, 0);
            fill(self)?;
        }
        assert!(self.at < self.count, "a word at least");
        self.at += 1;
        Some(self.words[self.at - 1])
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

/// An old request's word as it is now: the building flag at the top, above the wider count.
fn request_word(old: u32) -> Option<u32> {
    if old >> 25 != 0 {
        return None;
    }
    let word = old & 0x00ff_ffff | old >> 24 << 31;
    assert_eq!(word & 0xffff, old & 0xffff, "the class");
    assert_eq!(word >> 16 & 0x7fff, old >> 16 & 0xff, "the count");
    Some(word)
}

/// One slot's presence word and old computer player, put in `feed` as they are now; the
/// explorers it asked for, when they lay after its own, to `asked`.
fn computer(next: Next<'_>, feed: &mut Feed, asked: Option<(&mut Asked, usize)>) -> Option<()> {
    const { assert!(super::BASE_AT < DEMAND_AT, "the base before the demand") };
    let present = next()?;
    let mut old = [0u32; OLD_COMPUTER];
    let (first, rest) = old.split_at_mut(TARGETS_AT);
    for word in first.iter_mut() {
        *word = next()?;
    }
    if let Some((asked, slot)) = asked {
        let count = &mut first[super::EXPLORER_AT];
        asked.read(slot, (*count >> 8) as usize, taken(next)?)?;
        *count &= 0xff;
    }
    for word in rest {
        *word = next()?;
    }
    feed.push(&[present]);
    if present == 0 {
        return old.iter().all(|w| *w == 0).then_some(());
    }
    let count = (old[1] >> 16) as usize;
    if count > OLD_REQUESTS || old[super::EXPLORER_AT] > OLD_EXPLORERS {
        return None;
    }
    let (requests, after) = (super::BASE_AT, super::BASE_AT + OLD_REQUESTS);
    let spots = DEMAND_AT + OLD_REQUESTS;
    feed.push(&old[..requests]);
    feed.push(&old[after..spots]);
    feed.push(&old[spots + OLD_REQUESTS..]);
    for at in 0..count {
        feed.push(&[request_word(old[requests + at])?, old[spots + at]]);
    }
    assert_eq!(feed.count, 1 + COMPUTER_WORDS + 2 * count, "as many as now");
    Some(())
}

/// [`State::read`] of the old words, with the explorers asked for, which lay among them `before`
/// version 272.
pub(crate) fn state(
    next: Next<'_>,
    before: bool,
    into: Option<&mut State>,
) -> Option<(Present, Asked)> {
    let mut feed = Feed::EMPTY;
    let (mut asked, mut slot) = (Asked::default(), 0);
    feed.push(&taken::<2>(next)?);
    let mut words = || {
        feed.next(|feed| {
            let read = computer(next, feed, before.then_some((&mut asked, slot)));
            slot += 1;
            read
        })
    };
    let present = State::read(&mut words, into)?;
    assert_eq!(feed.at, feed.count, "every word handed on");
    assert_eq!(slot, PLAYER_COUNT_MAX, "every slot");
    Some((present, asked))
}

/// [`Centers::read`] of the old words into `kept`: every center's, used or not, with room for every site.
pub(crate) fn centers(next: Next<'_>, kept: Option<&mut Centers>) -> Option<u16> {
    let header: [u32; 2] = taken(next)?;
    let count = (header[0] & 0xff) as usize;
    let mut feed = Feed::EMPTY;
    feed.push(&header);
    for at in 0..OLD_CENTERS {
        let [fields, drop] = taken(next)?;
        let sites: [u32; OLD_SITES] = taken(next)?;
        let listed = (fields & 0xff) as usize;
        let rest = sites.get(listed..)?;
        if rest.iter().any(|w| *w != 0) || at >= count && [fields, drop] != [0; 2] {
            return None;
        }
        if at < count {
            feed.push(&[fields, drop]);
            feed.push(&sites[..listed]);
        }
    }
    let read = Centers::read(&mut || feed.next(|_| None), kept)?;
    assert_eq!(usize::from(read), count, "every center");
    assert_eq!(feed.at, feed.count, "every word handed on");
    Some(read)
}

/// One slot's presence word and old held state, put in `feed` as they are now; the explorers
/// asked for, when they ended it, to `asked`.
fn held(next: Next<'_>, feed: &mut Feed, asked: Option<(&mut Asked, usize)>) -> Option<()> {
    let present = next()?;
    let old: [u32; OLD_LOADED] = taken(next)?;
    if let Some((asked, slot)) = asked {
        let count = next()? as usize;
        asked.read(slot, count, taken(next)?)?;
    }
    feed.push(&[present]);
    if present == 0 {
        return old.iter().all(|w| *w == 0).then_some(());
    }
    let (own, requests) = old.split_at(loaded::WORDS);
    let count = own[loaded::WORDS - 1] as usize;
    if count > OLD_REQUESTS || own[loaded::EXPLORERS_AT] > OLD_EXPLORERS {
        return None;
    }
    feed.push(own);
    for pair in requests.chunks_exact(2).take(count) {
        feed.push(&[request_word(pair[0])?, pair[1]]);
    }
    assert_eq!(feed.count, 1 + loaded::WORDS + 2 * count, "as many as now");
    Some(())
}

/// [`loaded::read_loaded`] of the old words, with the explorers asked for, which lay among them
/// `before` version 272.
pub(crate) fn held_states(
    next: Next<'_>,
    before: bool,
    into: Option<&mut Held>,
) -> Option<(u32, Asked)> {
    let mut feed = Feed::EMPTY;
    let (mut asked, mut slot) = (Asked::default(), 0);
    let mut next = || {
        feed.next(|feed| {
            let read = held(next, feed, before.then_some((&mut asked, slot)));
            slot += 1;
            read
        })
    };
    let present = loaded::read_loaded(&mut next, true, into)?;
    assert_eq!(feed.at, feed.count, "every word handed on");
    assert!(present & 1 == 0, "the world is no computer player");
    Some((present, asked))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::older_explorers::ASKED_MAX;
    use super::super::{Attribute, Computers, Difficulty, Request, Roster};
    use super::*;
    use crate::computer::centers::Center;
    use std::vec::Vec;

    /// [`state`] into a state of its own.
    fn whole(next: Next<'_>, before: bool) -> Option<(State, Asked)> {
        let mut read = State::default();
        let (present, asked) = state(next, before, Some(&mut read))?;
        assert_eq!((present.started, present.slots), (true, 1 << 1), "player 1's alone");
        Some((read, asked))
    }

    /// The old words of a request's two of now.
    fn old_request(pair: &[u32]) -> [u32; 2] {
        [pair[0] & 0x00ff_ffff | pair[0] >> 31 << 24, pair[1]]
    }

    /// `words` of now (a state, then its requests' pairs) with the requests put where `at` says
    /// they lay, their words and their spots apart or together, and zeros for those unused.
    fn padded(pairs: &[u32]) -> [[u32; 2]; OLD_REQUESTS] {
        let mut old = [[0u32; 2]; OLD_REQUESTS];
        for (old, pair) in old.iter_mut().zip(pairs.chunks_exact(2)) {
            *old = old_request(pair);
        }
        old
    }

    /// A computer player with requests and a game's state, as version 272 wrote them and as
    /// version 271 did with the explorers asked for, read back the same; cut short, or with a
    /// request no player makes, they are refused.
    #[test]
    fn an_old_computer_player_reads_back() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = fixture.world(3);
        let attributes = [Attribute::default(); super::super::ATTRIBUTE_COUNT];
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut player = computers.computer(&world, 1);
        player.requests[0] = Request { class: 4, count: 1, building: true, spot: (3, 5), list: 0 };
        player.requests[1] =
            Request { class: 2, count: 250, building: false, spot: (0, 7), list: 0 };
        player.request_count = 2;
        let mut kept = State { started: true, cursor: 1, next_ms: 400, ..State::default() };
        kept.players[1] = Some(player);
        let mut new = Vec::new();
        player.visit(&mut |word| new.push(word));
        let requests = padded(&new[COMPUTER_WORDS..]);
        let written = |before: bool| {
            let mut old = std::vec![1 | 1 << 8, 400];
            for slot in 0..PLAYER_COUNT_MAX {
                old.push(u32::from(slot == 1));
                if slot != 1 {
                    old.extend([0; OLD_COMPUTER]);
                    old.extend([0; 2 * ASKED_MAX].iter().filter(|_| before));
                    continue;
                }
                old.extend(&new[..TARGETS_AT]);
                if before {
                    let at = old.len() - TARGETS_AT + crate::computer::EXPLORER_AT;
                    old[at] |= 1 << 8;
                    old.extend([7, 70, 0, 0, 0, 0]);
                }
                old.extend(&new[TARGETS_AT..crate::computer::BASE_AT]);
                old.extend(requests.map(|r| r[0]));
                old.extend(&new[crate::computer::BASE_AT..DEMAND_AT]);
                old.extend(requests.map(|r| r[1]));
                old.extend(&new[DEMAND_AT..COMPUTER_WORDS]);
            }
            old
        };
        let mut old = written(false);
        let read = |words: &[u32]| {
            let mut words = words.iter().copied();
            let read = whole(&mut || words.next(), false).filter(|_| words.next().is_none());
            read.map(|(state, asked)| {
                assert_eq!(asked, Asked::default(), "asked for with the personnel");
                state
            })
        };
        let mut words = written(true).into_iter();
        let (first, asked) = whole(&mut || words.next(), true).expect("version 271's");
        assert!(words.next().is_none() && first.players == kept.players, "the same player");
        let mut pool = crate::computer::personnel::Pool::default();
        asked.join(1, &mut pool);
        let request = pool.explore_requests()[0];
        assert_eq!((request.class, request.until_ms), (7, 70), "the explorer asked for");
        assert!(read(&old).is_some_and(|read| read.players == kept.players), "the same player");
        assert!(read(&old).is_some_and(|read| read.next_ms == 400 && read.started), "and state");
        assert!(read(&old[..old.len() - 1]).is_none(), "cut short");
        let request = 2 + 1 + OLD_COMPUTER + 1 + crate::computer::BASE_AT;
        old[request] |= 1 << 25;
        assert!(read(&old).is_none(), "an unknown mark");
    }

    /// The resource centers and the states held from an original's save, as version 271 wrote
    /// them, read back the same.
    #[test]
    fn old_centers_and_held_states_read_back() {
        let mut kept = Centers { distance: 6, expansion_ms: 4000, ..Centers::default() };
        assert!(kept.push(Center::founded(17, 5)), "room");
        kept.centers[0].push(18, 4);
        assert!(kept.push(Center::founded(30, 6)), "room");
        let mut old = std::vec![2 | 6 << 8, 4000];
        for center in &kept.centers[..OLD_CENTERS] {
            old.extend([u32::from(center.site_count) | u32::from(center.enabled) << 8]);
            old.push(center.drop);
            old.extend(&center.sites[..OLD_SITES]);
        }
        let mut words = old.iter().copied();
        let mut read = Centers::default();
        assert_eq!(centers(&mut || words.next(), Some(&mut read)), Some(2), "both");
        assert_eq!(read, kept, "the same centers");
        assert!(words.next().is_none(), "every word");
        assert_eq!(centers(&mut || None, None), None, "no words");

        let (held, new) = loaded::tests::held_state();
        let mut old = Vec::new();
        for slot in 0..PLAYER_COUNT_MAX {
            old.push(u32::from(slot == 3));
            if slot != 3 {
                old.extend([0; OLD_LOADED + 1 + 2 * ASKED_MAX]);
                continue;
            }
            old.extend(&new[..loaded::WORDS]);
            old.extend(padded(&new[loaded::WORDS..][..4]).as_flattened());
            old.extend([1, 7, 70, 0, 0, 0, 0]);
        }
        let mut words = old.into_iter();
        #[allow(clippy::large_stack_arrays, reason = "a test's copy of the records")]
        let mut read = [None; PLAYER_COUNT_MAX];
        let (present, asked) =
            held_states(&mut || words.next(), true, Some(&mut read)).expect("held states");
        assert!(asked != Asked::default(), "the explorer asked for");
        assert!(words.next().is_none(), "every word");
        assert!(read[3] == Some(held), "the same held state");
        assert_eq!((read.iter().flatten().count(), present), (1, 1 << 3), "one slot's");
    }
}

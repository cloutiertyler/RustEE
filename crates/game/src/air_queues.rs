//! The airplanes queued at the airports to land and to take off (`EEAirTrafficControl`,
//! `notes/actions.md` 11.1).
//!
//! In the original a queue belongs to its airport's entry in the control, which holds two deques
//! of (airplane, request): landings at `+0`, takeoffs at `+0x14`. The airplane's own airport
//! (`u+0x1d4`) is another thing: `EEMReturnToBase` (004bc180) changes it and touches no queue. So
//! an airplane sent to another base as it climbs still stands in the takeoff queue it left by,
//! and holds up the airplane behind it until it is off that runway (NeoEE, battle 9 of carriers
//! and airports, ticks 2643 to 2645); and one airplane may stand in several airports' queues at
//! once, each of which it leaves by that queue's own rule.
//!
//! The places are kept in one list in the order they were taken, so that each queue, read
//! through it, is front to back.
//!
//! **[port]** At most [`PLACES_MAX`] places, where the original's deques have no bound: a
//! request past them stops the game. The most seen is 63.

/// The most places taken at once.
pub(crate) const PLACES_MAX: usize = 1024;
/// Words of a saved place.
pub(crate) const WORDS: usize = 3;

/// An airplane's place in one queue of one airport: both ids, and the queue
/// (`crate::behavior::airports::traffic`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) airport: u32,
    pub(crate) airplane: u32,
    pub(crate) queue: u8,
}

impl Place {
    /// The place as the save and the checksum write it.
    pub(crate) fn words(&self) -> [u32; WORDS] {
        assert!(self.queue == 1 || self.queue == 2, "landing or takeoff");
        assert_ne!(self.airport, self.airplane, "an airplane at an airport");
        [self.airport, self.airplane, u32::from(self.queue)]
    }

    /// The place `words` give; none for a queue there is not.
    pub(crate) fn from_words([airport, airplane, queue]: [u32; WORDS]) -> Option<Place> {
        let queue = u8::try_from(queue).ok().filter(|q| (1..=2).contains(q))?;
        if airport == airplane {
            return None;
        }
        let place = Place { airport, airplane, queue };
        assert_eq!(place.words(), [airport, airplane, u32::from(queue)], "the words as read");
        assert!(place != Place::default(), "a place taken");
        Some(place)
    }
}

/// Every place taken, in the order they were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AirQueues {
    places: [Place; PLACES_MAX],
    count: u32,
    /// The airport leaving its control now, while its landings are sent on
    /// (`World::unregister_airport`); none between, so never saved or hashed.
    pub(crate) leaving: Option<u32>,
}

impl AirQueues {
    pub(crate) const EMPTY: AirQueues = AirQueues {
        places: [Place { airport: 0, airplane: 0, queue: 0 }; PLACES_MAX],
        count: 0,
        leaving: None,
    };

    /// Every place, in the order they were taken.
    pub(crate) fn all(&self) -> &[Place] {
        assert!(crate::map::index(self.count) <= PLACES_MAX, "bounded");
        &self.places[..crate::map::index(self.count)]
    }

    /// Takes `place`, behind every other; refused for an airplane already in that queue, which
    /// only a damaged file could ask: a request leaves the airport's queues first (00542d4e).
    pub(crate) fn push(&mut self, place: Place) -> bool {
        assert!(place.queue == 1 || place.queue == 2, "landing or takeoff");
        let at = crate::map::index(self.count);
        if self.all().contains(&place) {
            return false;
        }
        assert!(at < PLACES_MAX, "the airports' queues are full: {at}, {PLACES_MAX} fit");
        self.places[at] = place;
        self.count += 1;
        assert_eq!(self.all().last(), Some(&place), "at the back");
        assert!(!self.all()[..at].contains(&place), "in the queue once");
        true
    }

    /// Puts `place` in as the `at`th, before those that joined after it; false for one there.
    pub(crate) fn insert(&mut self, at: usize, place: Place) -> bool {
        let count = self.all().len();
        assert!(at <= count, "among them or at the back");
        if !self.push(place) {
            return false;
        }
        self.places[at..=count].rotate_right(1);
        assert_eq!(self.places[at], place, "where asked");
        true
    }

    /// Leaves only the places `keep` answers yes to, in their order; how many went.
    pub(crate) fn retain(&mut self, keep: impl Fn(&Place) -> bool) -> u32 {
        let before = self.count;
        let mut left = 0usize;
        for at in 0..crate::map::index(before) {
            if keep(&self.places[at]) {
                self.places[left] = self.places[at];
                left += 1;
            }
        }
        self.places[left..crate::map::index(before)].fill(Place::default());
        self.count = u32::try_from(left).expect("bounded");
        assert!(self.count <= before, "none added");
        before - self.count
    }

    /// The airplanes in queue `queue` of airport `airport`, front first.
    pub(crate) fn queue(&self, airport: u32, queue: u8) -> impl Iterator<Item = u32> {
        assert!(queue == 1 || queue == 2, "landing or takeoff");
        assert!(self.count > 0 || self.places[0] == Place::default(), "an empty list is blank");
        let there = move |p: &&Place| p.airport == airport && p.queue == queue;
        self.all().iter().filter(there).map(|p| p.airplane)
    }

    /// Takes the airplane at place `n` out of queue `queue` of airport `airport`.
    pub(crate) fn erase(&mut self, airport: u32, queue: u8, n: usize) {
        let there = |p: &Place| p.airport == airport && p.queue == queue;
        let found = (0..self.all().len()).filter(|at| there(&self.places[*at])).nth(n);
        let at = found.expect("a place in the queue");
        let count = crate::map::index(self.count);
        assert!(at < count, "among those taken");
        assert_eq!(self.places[at].airport, airport, "the airport's own");
        self.places.copy_within(at + 1..count, at);
        self.places[count - 1] = Place::default();
        self.count -= 1;
        assert!(self.all().len() + 1 == count, "one fewer");
    }

    /// The places of airplane `old` are `new`'s from now on (`ReplaceUnits_00543710`).
    pub(crate) fn rename(&mut self, old: u32, new: u32) {
        assert_ne!(old, new, "a replacement is another unit");
        let count = crate::map::index(self.count);
        for place in self.places[..count].iter_mut().filter(|p| p.airplane == old) {
            place.airplane = new;
        }
        assert!(self.all().iter().all(|p| p.airplane != old), "none left");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec;
    use std::vec::Vec;

    use super::{AirQueues, PLACES_MAX, Place};

    /// Each queue is read front to back through the one list, whatever joined between; a place
    /// erased or put in moves nobody else's; and the list fills to its last place.
    #[test]
    fn each_queue_keeps_its_own_order() {
        let mut queues = AirQueues::EMPTY;
        for (airport, airplane, queue) in [(1, 10, 1), (2, 10, 2), (1, 11, 1), (1, 12, 2)] {
            assert!(queues.push(Place { airport, airplane, queue }));
        }
        let read = |q: &AirQueues, a, k| q.queue(a, k).collect::<Vec<_>>();
        assert_eq!(read(&queues, 1, 1), [10, 11], "in two airports' queues at once");
        assert_eq!((read(&queues, 2, 2), read(&queues, 1, 2)), (vec![10], vec![12]));
        assert!(queues.insert(2, Place { airport: 1, airplane: 13, queue: 1 }));
        assert_eq!(read(&queues, 1, 1), [10, 13, 11], "between them");
        queues.erase(1, 1, 1);
        assert_eq!(read(&queues, 1, 1), [10, 11]);
        queues.rename(10, 20);
        assert_eq!((read(&queues, 1, 1), read(&queues, 2, 2)), (vec![20, 11], vec![20]));
        assert_eq!(queues.retain(|p| p.airplane != 20), 2, "out of both");
        assert!(!queues.push(Place { airport: 1, airplane: 11, queue: 1 }), "there already");
        let more = Place { airport: 3, airplane: 4, queue: 2 };
        let others = 2..u32::try_from(PLACES_MAX).unwrap();
        let mut filled = others.map(|n| Place { airplane: 100 + n, ..more });
        assert!(filled.all(|place| queues.push(place)), "all fit");
        assert_eq!(queues.all().len(), PLACES_MAX, "full");
        let words = more.words();
        assert_eq!(Place::from_words(words), Some(more));
        assert_eq!(Place::from_words([words[0], words[1], 3]), None, "no such queue");
    }

    /// An airplane past a full list stops the game: the original's deque takes it.
    #[test]
    #[should_panic(expected = "the airports' queues are full: 1024, 1024 fit")]
    fn an_airplane_past_a_full_list_stops_the_game() {
        let mut queues = AirQueues::EMPTY;
        for airplane in 1..=u32::try_from(PLACES_MAX).unwrap() + 1 {
            queues.push(Place { airport: 3, airplane, queue: 2 });
        }
    }
}

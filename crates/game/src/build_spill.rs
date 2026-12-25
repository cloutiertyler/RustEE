//! The rest of the citizens' build queues **[port]**: the sites past the
//! [`BUILD_QUEUE_MAX`](crate::behavior::BUILD_QUEUE_MAX) each unit holds itself.
//!
//! The original's build queue (`u+0x58..+0x6c`) is a deque with no bound, and a player's wall
//! order (`EEMBuildWall`, `crate::wall_orders`) appends every piece of a long wall to one
//! citizen's queue (`FUN_00629859`). The port keeps each unit's first sites in the unit, where
//! the citizens' hot loops read them, and the rest here: one pool shared by every unit, each
//! unit's entries in its own order, so that filtering the pool by unit gives the back of its
//! queue. A unit has entries here only while its own sites are full, and the build queue's
//! operations (`behavior::builds`) keep that so: the front of a queue is always in the unit.
//! A site past a full pool stops the game.
//!
//! **Order (checked 2026-11-28 against `PutSiteFirstInBuildQueue` 005e8a3b,
//! `AppendToBuildQueue` 005e8b19, `PopBuildQueue` 005ede39 and `FUN_005e95d2`).** Each unit's
//! queue is its own sites followed by its entries here, and every operation keeps that one
//! sequence as the original's deque holds it: an append goes to the back (here once the unit's
//! eight are full), a site put first pushes the unit's eighth to the front of its entries here,
//! a site taken from the unit's own moves its first entry here up into them, a pop takes the
//! unit's first, and emptying the queue drops its entries. Whether a site is queued is asked of
//! both parts, as the original asks the whole deque. So every site is taken in the original's
//! order, and the queue's emptiness (BuildingInBuildQueue's `+0x68`) is the unit's own count,
//! as entries wait here only behind a full eight. The pool's interleaving of different units'
//! entries is the port's own and reaches only its save and `World::checksum`, never
//! `World::original_checksum`. The entries of dead units go once the pool is full
//! (`World::hold_site`). The bound holds the longest wall a single order lays
//! (`wall_lines::LINE_MAX` pieces), every piece in the queues of four builders; the most seen
//! is 89.

/// Sites the pool holds for every unit together.
pub const BUILD_SPILL_MAX: usize = 4 * crate::wall_lines::LINE_MAX;

const _: () = assert!(BUILD_SPILL_MAX < u16::MAX as usize, "a count in a u16");

/// The pool: each entry a unit's id and a site's, in the order of the unit's queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildSpill {
    pub(crate) units: [u32; BUILD_SPILL_MAX],
    pub(crate) sites: [u32; BUILD_SPILL_MAX],
    pub(crate) count: u16,
}

impl BuildSpill {
    #[allow(clippy::large_stack_arrays, reason = "the world's one pool, made once")]
    pub const EMPTY: BuildSpill =
        BuildSpill { units: [0; BUILD_SPILL_MAX], sites: [0; BUILD_SPILL_MAX], count: 0 };

    /// Every entry, unit and site, in pool order.
    pub fn entries(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let count = usize::from(self.count);
        assert!(count <= self.units.len(), "a count within the list");
        assert!(count <= BUILD_SPILL_MAX, "within the pool");
        self.units[..count].iter().copied().zip(self.sites[..count].iter().copied())
    }

    /// Unit `unit`'s sites here, in queue order.
    pub fn listed(&self, unit: u32) -> impl Iterator<Item = u32> + '_ {
        self.entries().filter(move |(u, _)| *u == unit).map(|(_, site)| site)
    }

    /// Whether the pool holds `site` for `unit`.
    pub(crate) fn holds(&self, unit: u32, site: u32) -> bool {
        let held = self.entries().any(|entry| entry == (unit, site));
        assert!(!held || self.count > 0, "an entry is held");
        held
    }

    /// Whether every place is taken.
    pub(crate) fn full(&self) -> bool {
        assert!(usize::from(self.count) <= BUILD_SPILL_MAX, "a count within the list");
        usize::from(self.count) == BUILD_SPILL_MAX
    }

    /// Puts `site` at the back of `unit`'s entries.
    pub(crate) fn push_back(&mut self, unit: u32, site: u32) {
        let at = usize::from(self.count);
        assert!(!self.full(), "the sites past the citizens' own are full: {at}");
        (self.units[at], self.sites[at]) = (unit, site);
        self.count += 1;
        assert_eq!(self.listed(unit).last(), Some(site), "at the back");
    }

    /// Puts `site` before `unit`'s other entries.
    pub(crate) fn push_front(&mut self, unit: u32, site: u32) {
        let count = usize::from(self.count);
        assert!(!self.full(), "the sites past the citizens' own are full: {count}");
        let at = self.units[..count].iter().position(|u| *u == unit).unwrap_or(count);
        self.units.copy_within(at..count, at + 1);
        self.sites.copy_within(at..count, at + 1);
        (self.units[at], self.sites[at]) = (unit, site);
        self.count += 1;
        assert_eq!(self.listed(unit).next(), Some(site), "at the front");
    }

    /// Takes the entry at `at` out, the later ones moving down in order.
    fn take(&mut self, at: usize) -> u32 {
        let count = usize::from(self.count);
        assert!(at < count, "an entry of the pool");
        let site = self.sites[at];
        self.units.copy_within(at + 1..count, at);
        self.sites.copy_within(at + 1..count, at);
        self.count -= 1;
        (self.units[count - 1], self.sites[count - 1]) = (0, 0);
        site
    }

    /// Takes `unit`'s first entry out, if it has one.
    pub(crate) fn pop_front(&mut self, unit: u32) -> Option<u32> {
        let count = usize::from(self.count);
        assert!(count <= self.units.len(), "a count within the list");
        let at = self.units[..count].iter().position(|u| *u == unit)?;
        let site = self.take(at);
        assert_eq!(usize::from(self.count), count - 1, "one fewer");
        Some(site)
    }

    /// Takes the first copy of `site` out of `unit`'s entries; whether it was there.
    pub(crate) fn remove(&mut self, unit: u32, site: u32) -> bool {
        let Some(at) = self.entries().position(|entry| entry == (unit, site)) else {
            return false;
        };
        let taken = self.take(at);
        assert_eq!(taken, site, "the entry found");
        true
    }

    /// Takes every entry of `unit` out.
    pub(crate) fn clear(&mut self, unit: u32) {
        assert!(usize::from(self.count) <= BUILD_SPILL_MAX, "a count within the list");
        let count = usize::from(self.count);
        let mut kept = 0usize;
        for at in 0..count {
            if self.units[at] != unit {
                (self.units[kept], self.sites[kept]) = (self.units[at], self.sites[at]);
                kept += 1;
            }
        }
        self.units[kept..count].fill(0);
        self.sites[kept..count].fill(0);
        self.count = u16::try_from(kept).expect("within the pool");
        assert!(self.listed(unit).next().is_none(), "none left");
    }

    /// Keeps only the entries whose unit `keep` accepts, in order.
    pub(crate) fn retain(&mut self, keep: impl Fn(u32) -> bool) {
        assert!(usize::from(self.count) <= BUILD_SPILL_MAX, "a count within the list");
        let count = usize::from(self.count);
        let mut kept = 0usize;
        for at in 0..count {
            if keep(self.units[at]) {
                (self.units[kept], self.sites[kept]) = (self.units[at], self.sites[at]);
                kept += 1;
            }
        }
        self.units[kept..count].fill(0);
        self.sites[kept..count].fill(0);
        self.count = u16::try_from(kept).expect("within the pool");
        assert!(kept <= count, "only drops");
    }

    /// Whether a loaded pool is one play makes: within its bound. A site may wait twice for a
    /// unit (`World::put_site_first`).
    pub(crate) fn valid(&self) -> bool {
        usize::from(self.count) <= BUILD_SPILL_MAX
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// A site past a full pool stops the game: the original's deque takes it.
    #[test]
    #[should_panic(expected = "the sites past the citizens' own are full: 8224")]
    fn a_site_past_a_full_pool_stops_the_game() {
        let mut spill = BuildSpill::EMPTY;
        spill.count = u16::try_from(BUILD_SPILL_MAX).unwrap();
        spill.push_front(1, 10);
    }

    /// Each unit's entries keep their order through pushes at either end, pops and removals,
    /// whatever the other units hold between them.
    #[test]
    fn each_unit_keeps_its_own_order() {
        let mut spill = BuildSpill::EMPTY;
        spill.push_back(1, 10);
        spill.push_back(2, 20);
        spill.push_back(1, 11);
        spill.push_front(1, 9);
        spill.push_front(3, 30);
        assert_eq!(spill.listed(1).collect::<Vec<_>>(), [9, 10, 11]);
        assert_eq!(spill.pop_front(1), Some(9));
        assert!(spill.remove(1, 11));
        assert!(!spill.remove(1, 11), "taken once");
        assert_eq!(spill.listed(1).collect::<Vec<_>>(), [10]);
        spill.clear(2);
        assert_eq!(spill.entries().collect::<Vec<_>>(), [(1, 10), (3, 30)]);
        spill.retain(|unit| unit != 3);
        assert_eq!(spill.entries().collect::<Vec<_>>(), [(1, 10)]);
        assert!(spill.valid());
        spill.push_back(1, 12);
        spill.push_back(1, 10);
        assert!(spill.valid(), "a site may wait twice");
        assert!(spill.remove(1, 10));
        assert_eq!(spill.listed(1).collect::<Vec<_>>(), [12, 10], "the first copy goes");
    }
}

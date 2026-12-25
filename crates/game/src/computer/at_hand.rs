//! The classes at hand a selection asks before it draws (`EECPUnitSelectionGroup` `+0x64`), read
//! in the disassembly.
//!
//! `BuildBuildableMap_00495adb` opens every selection by walking the personnel's pool
//! (`computer::personnel`) and counting its units by class (`AddMapEntriesToClassCounts_00496748`,
//! `UnitClassCountMapIncrement_0042d155`). A reader takes one unit of a class off the count, and
//! the class goes with its last. It hands out classes, not units: the request made from the
//! selection finds the units themselves in the pool.
//!
//! - The counter picks (0049352a) ask for the general list's first class before each draw over
//!   the list: 0049392e, 00493bf8, 00493f61.
//! - The casters (0049400d) ask for the priest and the prophet by class (00494173, 0049445f), the
//!   heroes and the carriers by unit kind (00494767, 00494a0d).
//! - A named criterion (004929ab) asks for its unit kind, its unit class or whether its class is
//!   there (00495d5b, which takes nothing).

use crate::classes::CLASS_COUNT_MAX;
use crate::world::World;

/// How many pooled units of each class are left to a selection, by ascending class as the
/// original's map walks them.
#[derive(Clone, Copy, Debug)]
pub(super) struct AtHand {
    classes: [(u16, u32); CLASS_COUNT_MAX],
    count: usize,
}

impl AtHand {
    /// The count of `player`'s pool: every entry, a unit pooled twice counted twice and a dead one
    /// too (`notes/computer_players.md` 1.6), as the fill takes them
    /// (`World::take_from_personnel`).
    pub(super) fn of(world: &World<'_>, player: u8) -> Self {
        assert!(player != 0, "the world has no personnel");
        let mut found = Self { classes: [(0, 0); CLASS_COUNT_MAX], count: 0 };
        for (class, _) in world.personnel[usize::from(player)].entries() {
            match found.classes[..found.count].last_mut() {
                Some((last, units)) if last == class => *units += 1,
                _ => {
                    found.classes[found.count] = (*class, 1);
                    found.count += 1;
                }
            }
        }
        assert!(found.classes[..found.count].windows(2).all(|w| w[0].0 < w[1].0), "by class");
        found
    }

    /// Whether a unit of `class` is left.
    pub(super) fn holds(&self, class: u16) -> bool {
        assert!(self.count <= CLASS_COUNT_MAX, "bounded");
        let held = self.classes[..self.count].iter().any(|(c, _)| *c == class);
        assert!(!held || self.count > 0, "one of them");
        held
    }

    /// Takes one unit of `class` (`TakeFromUnitPool_0042d1a8`). Returns whether there was one.
    pub(super) fn take(&mut self, class: u16) -> bool {
        self.take_first(|c| c == class).is_some()
    }

    /// Takes one unit of the first class that `wanted` accepts (`TakeFromUnitPoolByKind_0042d24d`
    /// for a unit kind, 0042d1ed for a unit class).
    pub(super) fn take_first(&mut self, wanted: impl Fn(u16) -> bool) -> Option<u16> {
        assert!(self.count <= CLASS_COUNT_MAX, "bounded");
        let at = self.classes[..self.count].iter().position(|(c, _)| wanted(*c))?;
        let (class, units) = &mut self.classes[at];
        let class = *class;
        *units -= 1;
        if *units == 0 {
            self.classes.copy_within(at + 1..self.count, at);
            self.count -= 1;
        }
        assert!(wanted(class), "the class asked for");
        Some(class)
    }
}

#[cfg(test)]
mod tests {
    use super::AtHand;
    use crate::world::tests::Fixture;

    /// Two pooled units of class 2 and one of class 1 are counted by class (00496748). Asked for
    /// any class, the lowest goes first; class 2 is there twice and gone at the third asking
    /// (0042d1a8). The pool itself keeps its three units.
    #[test]
    fn the_pool_is_counted_by_class() {
        let mut fixture = Fixture::new();
        fixture.players = 2;
        let mut world = fixture.world(3);
        for (class, x) in [(2, 5.5), (1, 7.5), (2, 9.5)] {
            let id = world.spawn(1, class, x, 5.5, None).unwrap();
            world.personnel[1].insert(class, id);
        }
        let mut hand = AtHand::of(&world, 1);
        assert!(hand.holds(1) && hand.holds(2) && !hand.holds(3));
        assert_eq!(hand.take_first(|_| true), Some(1), "the lowest class");
        assert!(!hand.holds(1), "gone with its last");
        assert!(hand.take(2) && hand.take(2) && !hand.take(2), "two of class 2");
        assert_eq!(world.personnel[1].entries().len(), 3, "classes, not units");
    }
}

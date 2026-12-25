//! The armies each intelligence file lists (`EECPIntelligencePlayerFile+0x4`, a vector of
//! `EECPIArmy`), kept from one refresh to the next as the original keeps them.
//!
//! Only a refresh with clustering musters them (`FUN_0047cbcc`'s last argument, the defence's
//! refresh 004747c6, at most every 30 s); every other refresh deletes them first
//! (`ResetCounts` 0047d06b) and makes none. So a town's threat (004759ce, 00475270), whoever asks
//! for it, is measured against the armies as they stood at the defence's last refresh, or
//! against none. Of an army its readers take the position (`+0x44`) and the strength (`+0x78`)
//! alone; the file counts them ([`super::intelligence::File::armies`]).

use super::intelligence::{ARMIES_MAX, Army};
use crate::map::SIDE_MAX;
use crate::world::PLAYER_COUNT_MAX;

/// One army as its readers see it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stood {
    /// Its position (`+0x44`), a tile of the map.
    pub centre: (u16, u16),
    /// Its units' threat values' sum (`+0x78`).
    pub strength: u32,
}

/// Words one army saves as.
pub const STOOD_WORDS: usize = 2;

impl Stood {
    pub fn words(&self) -> [u32; STOOD_WORDS] {
        let words = [u32::from(self.centre.0) << 16 | u32::from(self.centre.1), self.strength];
        assert_eq!(words[0] & 0xffff, u32::from(self.centre.1), "y below");
        assert_eq!(words[0] >> 16, u32::from(self.centre.0), "x above");
        words
    }

    /// An army from its words; `None` off the largest map.
    pub fn from_words(words: [u32; STOOD_WORDS]) -> Option<Stood> {
        let half = |bits: u32| u16::try_from(bits & 0xffff).expect("sixteen bits");
        let centre = (half(words[0] >> 16), half(words[0]));
        if u32::from(centre.0.max(centre.1)) >= SIDE_MAX {
            return None;
        }
        let stood = Stood { centre, strength: words[1] };
        assert_eq!(stood.words(), words, "the same words back");
        assert!(u32::from(stood.centre.0) < SIDE_MAX, "on a map");
        Some(stood)
    }
}

const _: () = assert!(SIDE_MAX > 0 && SIDE_MAX <= 1 << 15, "a tile fits sixteen bits");

/// Every file's armies, by observer then observed, in the order they were mustered; the places
/// past a file's count are empty.
#[derive(Debug, PartialEq, Eq)]
pub struct Standing {
    armies: [[[Stood; ARMIES_MAX]; PLAYER_COUNT_MAX]; PLAYER_COUNT_MAX],
}

impl Standing {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world's tables")]
    pub(crate) const EMPTY: Standing = Standing {
        armies: [[[Stood { centre: (0, 0), strength: 0 }; ARMIES_MAX]; PLAYER_COUNT_MAX];
            PLAYER_COUNT_MAX],
    };

    /// What decides later play (`crate::world::fields`): every file's armies, the places past a
    /// file's count empty.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Standing { armies } = self;
        let files = armies.as_flattened().as_flattened();
        assert_eq!(armies.len(), PLAYER_COUNT_MAX, "an observer each");
        assert_eq!(files.len() % ARMIES_MAX, 0, "whole files");
        crate::digest::Packed(files, |army: &Stood| army.words().map(u64::from))
    }

    /// Forgets every army, as a new world starts.
    pub(crate) fn reset(&mut self) {
        for file in self.armies.iter_mut().flatten() {
            file.fill(Stood::default());
        }
        assert_eq!(self.armies.len(), PLAYER_COUNT_MAX, "an observer each");
        assert!(self.armies[0][0][0] == Stood::default(), "emptied");
    }

    /// The first `count` armies `observer` has on file of `observed`, oldest first.
    pub(crate) fn of(&self, (observer, observed): (u8, u8), count: u32) -> &[Stood] {
        let count = crate::map::index(count);
        assert!(count <= ARMIES_MAX, "a bounded list");
        let file = &self.armies[usize::from(observer)][usize::from(observed)];
        assert!(file[count..].iter().all(|a| *a == Stood::default()), "nothing past the count");
        &file[..count]
    }

    /// Files `armies` as `observer`'s of `observed`, in place of those there.
    pub(crate) fn keep(&mut self, (observer, observed): (u8, u8), armies: &[Army]) {
        assert!(armies.len() <= ARMIES_MAX, "a bounded list");
        let file = &mut self.armies[usize::from(observer)][usize::from(observed)];
        file.fill(Stood::default());
        for (stood, army) in file.iter_mut().zip(armies) {
            let tile = |v: i32| u16::try_from(v).expect("a tile of the map");
            let centre = (tile(army.centre.0), tile(army.centre.1));
            *stood = Stood { centre, strength: army.strength };
        }
        assert!(file[armies.len()..].iter().all(|a| *a == Stood::default()), "and no others");
    }

    /// Files one army of a save at its place.
    pub(crate) fn load(&mut self, (observer, observed): (usize, usize), at: usize, stood: Stood) {
        assert!(observer < PLAYER_COUNT_MAX && observed < PLAYER_COUNT_MAX, "player slots");
        assert!(at < ARMIES_MAX, "a place of the list");
        self.armies[observer][observed][at] = stood;
    }
}

#[cfg(test)]
mod tests {
    use super::Stood;
    use crate::computer::intelligence::{file, refresh};
    use crate::world::tests::Fixture;

    /// The armies a file keeps: mustered by a clustering refresh, they stay where they stood as
    /// their units move on; a plain forced refresh deletes them (0047d06b) and makes none; and
    /// an army's words read back, but not off the largest map.
    #[test]
    fn armies_stand_until_the_next_refresh() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].unit_class = 5;
        fixture.classes[1].threat_value = 4;
        let mut world = fixture.world(7);
        for x in [30.5, 32.5] {
            world.spawn(2, 1, x, 34.5, None).unwrap();
        }
        assert!(refresh(&mut world, (1.0, 1.0), (1, 2), 0, (true, true)), "mustered");
        let stood = [Stood { centre: (31, 34), strength: 8 }];
        assert_eq!(world.standing.of((1, 2), 1), stood, "one army");
        world.spawn(2, 1, 34.5, 34.5, None).unwrap();
        assert!(!refresh(&mut world, (1.0, 1.0), (1, 2), 9000, (false, true)), "held for 30 s");
        assert_eq!(world.standing.of((1, 2), 1), stood, "as it stood");
        assert!(refresh(&mut world, (1.0, 1.0), (1, 2), 9000, (true, false)), "a plain one");
        assert_eq!(file(&world, 1, 2).armies, 0, "none counted");
        assert!(world.standing.of((1, 2), 0).is_empty(), "nor kept");
        assert_eq!(Stood::from_words(stood[0].words()), Some(stood[0]), "saved whole");
        assert_eq!(Stood::from_words([u32::MAX, 1]), None, "off every map");
    }
}

//! The nation a computer player takes on its first think in a random-map game
//! (`EEComputerPlayer` 0043d3ab, `notes/computer_players.md` 1.4.1).
//!
//! The think (`FUN_0043f91a`) calls it once, after the resource centers and before the extra
//! resources, when the game's kind (`DAT_00918bf4`) is 0, a random map. It lists the nations
//! that suit the player's epoch (its tech tree's `+0x4e4`), leaving out the seafaring ones on a
//! waterless map (`+0x181730` bit 1), draws one with `U(0, n − 1)` (`FUN_005531c2`) and applies
//! that nation's civilization file to the player (`EEApplyCivilizationFile` 00668465): every
//! power of the file is bought on top of what the player already has, the points set to cover
//! each (`EECivilization::Buy` 00521c4b through `FUN_00669ade`, the port's
//! `World::apply_civilization`). The nation's name becomes the player's (`+0x7ac`), which the
//! port does not keep **[gap: a label only]**.

use super::{Computer, Computers};
use crate::civilization::{Category, Power};
use crate::civilization_record::Record;
use crate::world::World;

/// How many nations the pick knows.
pub const NATION_COUNT: usize = 21;

/// One nation of the pick: its civilization file's name, the epochs it suits (the tech tree's
/// `+0x4e4`, both ends included) and whether it is left out on a waterless map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nation {
    pub name: &'static str,
    pub first_epoch: u8,
    pub last_epoch: u8,
    pub seafaring: bool,
}

const fn nation(
    name: &'static str,
    (first_epoch, last_epoch): (u8, u8),
    seafaring: bool,
) -> Nation {
    Nation { name, first_epoch, last_epoch, seafaring }
}

/// The nations in the order the pick lists them, read from the comparisons in 0043d3ab's
/// disassembly: the ancient ones up to epoch 3, 4 or 5, the medieval from 4 to 8, the modern
/// from 8 to 13, then three of the late modern epochs.
pub const NATIONS: [Nation; NATION_COUNT] = [
    nation("Babylon", (0, 3), false),
    nation("Classical Greece", (0, 4), true),
    nation("Carthage", (0, 4), true),
    nation("Kingdom of Israel", (0, 4), false),
    nation("Assyrian Empire", (0, 4), false),
    nation("Byzantine Rome", (0, 5), false),
    nation("England", (4, 8), true),
    nation("Franks", (4, 8), false),
    nation("Spain", (4, 8), true),
    nation("Kingdom of Italy", (4, 8), false),
    nation("Austria", (4, 8), false),
    nation("Ottoman Empire", (4, 8), false),
    nation("United States", (8, 13), true),
    nation("Germany", (8, 13), false),
    nation("Russia", (8, 13), false),
    nation("Great Britain", (8, 13), true),
    nation("Italy", (8, 13), false),
    nation("France", (8, 13), false),
    nation("Rebel Forces", (11, 13), false),
    nation("China", (11, 13), false),
    nation("Novaya Russia", (12, 13), false),
];

const _: () = assert!(NATION_COUNT < 32, "a candidate list fits a small array");

/// What a random-map game gives its computer players for the pick: the civilization
/// categories, every nation's powers end to end, and each nation's span of them (start and
/// count) by position in [`NATIONS`]; `None` for a nation whose file the game's folder lacks,
/// which the original's loader fails on and applies nothing for. Borrowed as three slices, so
/// the computer players stay small.
#[derive(Clone, Copy, Debug)]
pub struct Nations<'a> {
    pub categories: &'a [Category],
    pub powers: &'a [Power],
    pub spans: &'a [Option<(u16, u16)>],
}

impl<'a> Nations<'a> {
    /// The powers of the nation at `at` in [`NATIONS`], when its file was found.
    pub fn of(&self, at: usize) -> Option<&'a [Power]> {
        let (start, count) = (*self.spans.get(at)?)?;
        let range = usize::from(start)..usize::from(start) + usize::from(count);
        let powers = self.powers.get(range);
        assert!(at < NATION_COUNT, "a nation of the pick");
        assert!(powers.is_none_or(|p| p.len() == usize::from(count)), "the whole span");
        powers
    }
}

/// The nations that suit `epoch`, in the pick's order, without the seafaring ones when
/// `waterless`: their positions in [`NATIONS`] and how many.
pub fn candidates(epoch: u8, waterless: bool) -> ([u8; NATION_COUNT], u8) {
    let mut listed = [0u8; NATION_COUNT];
    let mut count = 0u8;
    for (at, nation) in (0u8..).zip(NATIONS.iter()) {
        let suits = (nation.first_epoch..=nation.last_epoch).contains(&epoch);
        if suits && !(waterless && nation.seafaring) {
            listed[usize::from(count)] = at;
            count += 1;
        }
    }
    assert!(usize::from(count) <= NATION_COUNT, "each nation once");
    assert!(listed[..usize::from(count)].windows(2).all(|w| w[0] < w[1]), "in the pick's order");
    (listed, count)
}

impl<'a> Computers<'a> {
    /// Plays a random-map game: each computer player picks a nation on its first think and
    /// takes its civilization (`EEComputerPlayer` 0043d3ab). A scenario or a saved game makes
    /// no pick (the game's kind is 1 or 2), so its callers leave this unset.
    pub fn set_nations(&mut self, nations: Nations<'a>) {
        assert!(nations.spans.len() <= NATION_COUNT, "a span a nation at most");
        assert!(!nations.categories.is_empty() || nations.powers.is_empty());
        self.nations = Some(nations);
        assert!(self.nations.is_some(), "a random-map game");
    }

    /// The first think's pick (0043d3ab): nothing outside a random-map game; else one draw over
    /// the nations that suit the player's epoch, when there is any, and the drawn nation's
    /// powers applied. Returns the nation's position in [`NATIONS`].
    pub(super) fn pick_nation(&self, computer: &Computer, world: &mut World<'_>) -> Option<u8> {
        let nations = self.nations?;
        let epoch = world.player(computer.player).map_or(0, |p| p.epoch);
        let waterless = self.map_characteristics >> 1 & 1 == 1;
        let (listed, count) = candidates(epoch, waterless);
        if count == 0 {
            return None;
        }
        let drawn = world.random_integer(0, u32::from(count) - 1);
        let at = listed[usize::try_from(drawn).expect("under the count")];
        if let Some(powers) = nations.of(usize::from(at)) {
            world.apply_civilization(computer.player, powers.iter().copied(), nations.categories);
            // `FUN_00668465` loads the nation into the player's record too (`+0x468`): its name, its
            // codes and their total price earned, none available (`Record::premade`).
            let mut codes = [0u16; crate::civilization::POWERS_MAX];
            let count = powers.len().min(codes.len());
            for (code, power) in codes.iter_mut().zip(powers) {
                *code = crate::civilization_record::pack(power.category, power.slot);
            }
            let name = NATIONS[usize::from(at)].name.as_bytes();
            let record = Record::premade(nations.categories, name, &codes[..count]);
            world.keep_loaded_civilization(computer.player, &record);
        }
        assert!(drawn < u32::from(count), "a listed nation");
        assert!(!(waterless && NATIONS[usize::from(at)].seafaring), "no fleet on a dry map");
        Some(at)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// The lists by epoch, read from 0043d3ab's comparisons: epoch 4 holds the last four
    /// ancient nations, Byzantium and the medieval; epoch 8 the medieval and the modern; a
    /// waterless map drops Greece, Carthage, England, Spain, the United States and Britain.
    #[test]
    fn the_lists_follow_the_epoch_and_the_water() {
        let names = |epoch: u8, waterless: bool| -> Vec<&str> {
            let (listed, count) = candidates(epoch, waterless);
            listed[..usize::from(count)].iter().map(|at| NATIONS[usize::from(*at)].name).collect()
        };
        assert_eq!(names(1, false).len(), 6);
        assert_eq!(names(3, false)[0], "Babylon");
        assert!(!names(4, false).contains(&"Babylon"));
        assert_eq!(names(4, false).len(), 11);
        let medieval = ["England", "Franks", "Spain", "Kingdom of Italy", "Austria"];
        let fifth: Vec<&str> =
            ["Byzantine Rome"].into_iter().chain(medieval).chain(["Ottoman Empire"]).collect();
        assert_eq!(names(5, false), fifth);
        assert_eq!(names(6, false).len(), 6);
        assert_eq!(names(8, false).len(), 12);
        assert_eq!(names(11, false).len(), 8);
        assert_eq!(names(12, false).last(), Some(&"Novaya Russia"));
        assert_eq!(names(13, true).len(), 7);
        assert!(names(14, false).is_empty(), "no nation past epoch 13");
        assert_eq!(
            names(1, true),
            ["Babylon", "Kingdom of Israel", "Assyrian Empire", "Byzantine Rome"]
        );
    }
}

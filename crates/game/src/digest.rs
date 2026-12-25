//! A diagnostic digest of a world, part by part, for finding where two worlds that should be
//! one are not.
//!
//! [`World::checksum`] is what the port's peers, replays and benchmarks compare. Its value is
//! kept from one version to the next, so it leaves out what it has always left out: the
//! physics step and the game's clock, the area effects' beat, the waiting commands and more.
//! Two worlds with one checksum may already be bound to part. This digest covers everything
//! that decides later play, as `crate::world::fields` lists it, and gives a value for each
//! [`Part`], so that a difference says where it lies; `crate::save::compare` walks the same
//! list and names the field. It costs far more than a checksum (a table's text is hashed), so
//! it belongs in tests and tools, not in a tick of a game.
//!
//! The values mean something only between two digests of one [`VERSION`] made by one build:
//! they hash the fields' names and values as `Debug` writes them, so a renamed field changes
//! them. They are never stored or sent. What a world is given rather than plays (its rules,
//! the models, the scripts) is not covered, nor what the computer players are given
//! (`Computers::hash`). A scenario's triggers, kept beside the world, join through
//! [`Digest::with_triggers`].

use crate::world::World;
use crate::world::fields::{Field, See, see};
use core::fmt::{self, Debug, Write};

/// The digest's version, folded into every part: one more whenever a part covers something new.
pub const VERSION: u32 = 1;

/// The parts of a world's state, by the subsystem that keeps them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The tick, the physics step, the clock, the beat and the hour of the day.
    Clock,
    /// The synchronized generator, and what is drawn from it ahead of its use.
    Random,
    /// The commands waiting, and what lives from one command of a tick to the next.
    Commands,
    /// The players: stockpiles, techs, epochs, stances, teams, events, civilizations.
    Players,
    /// The rules a game is set to and the classes as research changed them.
    Rules,
    /// The tiles, the heights and who sees what.
    Map,
    /// What is worked out from the map and what stands on it: the areas, the path areas, the
    /// sub-sectors, the forests, the choke points.
    Analysis,
    /// Each unit, with the goals, items and contacts it holds.
    Units,
    /// The lists of units: the active list, the owners', the world's.
    Lists,
    /// Selections, groups, formations, patrols, herds and towns.
    Groups,
    /// The path manager, the graph's searches and the groups' route requests.
    Paths,
    /// Shots, remains and calamities.
    Shots,
    /// What the computer players keep.
    Computers,
    /// What triggers leave on the world.
    Triggers,
    /// The indexes derived from the units.
    Indexes,
}

impl Part {
    /// Every part, in order.
    pub const ALL: [Part; 15] = [
        Part::Clock,
        Part::Random,
        Part::Commands,
        Part::Players,
        Part::Rules,
        Part::Map,
        Part::Analysis,
        Part::Units,
        Part::Lists,
        Part::Groups,
        Part::Paths,
        Part::Shots,
        Part::Computers,
        Part::Triggers,
        Part::Indexes,
    ];
}

const _: () = {
    let mut at = 0;
    while at < Part::ALL.len() {
        assert!(Part::ALL[at] as usize == at, "each part at its own place");
        at += 1;
    }
};

/// A world's digest: a value for each part ([`Digest::of`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Digest {
    parts: [u64; Part::ALL.len()],
}

impl Digest {
    /// The digest of `world` as it stands between two ticks.
    pub fn of(world: &World<'_>) -> Digest {
        let start = fold(&VERSION);
        let mut digest = Digest { parts: [start; Part::ALL.len()] };
        see([world], &mut digest);
        assert!(digest.parts.iter().all(|part| *part != start), "every part holds something");
        assert_ne!(digest.total(), 0, "a digest of real state");
        digest
    }

    /// The digest with `triggers`, which live beside the world, folded into
    /// [`Part::Triggers`].
    pub fn with_triggers(mut self, triggers: &crate::triggers::Triggers<'_>) -> Digest {
        let part = &mut self.parts[Part::Triggers as usize];
        let before = *part;
        *part = fold(&(before, triggers.decides()));
        assert_ne!(*part, before, "the triggers fold in");
        assert!(triggers.clock_ms() >= 0.0, "a scenario's clock");
        self
    }

    /// The value of `part`.
    pub fn part(&self, part: Part) -> u64 {
        self.parts[part as usize]
    }

    /// One value for every part together.
    pub fn total(&self) -> u64 {
        let total = fold(&self.parts);
        assert_eq!(self.parts.len(), Part::ALL.len(), "a value a part");
        total
    }

    /// The parts in which two digests differ, in order; none for worlds that will play alike.
    pub fn differing<'d>(&'d self, other: &'d Digest) -> impl Iterator<Item = Part> + 'd {
        assert_eq!(self.parts.len(), other.parts.len(), "one shape");
        Part::ALL.into_iter().filter(|part| self.part(*part) != other.part(*part))
    }
}

/// Each part by name with its value.
impl Debug for Digest {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts = Part::ALL.iter().map(|part| (part, self.part(*part)));
        out.debug_map().entries(parts.map(|(part, value)| (part, Hex(value)))).finish()
    }
}

struct Hex(u64);

impl Debug for Hex {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{:016x}", self.0)
    }
}

impl See<1> for Digest {
    fn field<T: Debug + PartialEq>(&mut self, field: Field, values: [T; 1]) {
        let [value] = values;
        let part = &mut self.parts[field.part as usize];
        let before = *part;
        *part = fold(&(before, field.name, field.slot, value));
        assert_ne!(*part, before, "{} folds in", field.name);
    }
}

/// Tells `tell` each field that decides `world`'s later play, by name and slot, with its value
/// as it prints: a tool's way to write a whole state out.
pub fn tell_fields(world: &World<'_>, tell: &mut dyn FnMut(&'static str, u32, &dyn Debug)) {
    struct Told<'t>(&'t mut dyn FnMut(&'static str, u32, &dyn Debug), u32);
    impl See<1> for Told<'_> {
        fn field<T: Debug + PartialEq>(&mut self, field: Field, values: [T; 1]) {
            assert!(!field.name.is_empty(), "a field with a name");
            (self.0)(field.name, field.slot, &values[0]);
            self.1 += 1;
            assert!(self.1 > 0, "counted");
        }
    }
    let mut told = Told(tell, 0);
    see([world], &mut told);
    assert!(told.1 as usize > Part::ALL.len(), "more fields than parts");
    assert!(told.1 < u32::MAX, "a bounded count");
}

/// The FNV-1a hash of what is written to it.
struct Fold(u64);

impl Write for Fold {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
        Ok(())
    }
}

/// The hash of `value` as `Debug` writes it: every field of a type that derives it, a float
/// told from every other by the shortest decimal that gives it back.
fn fold(value: &dyn Debug) -> u64 {
    let mut hash = Fold(0xcbf2_9ce4_8422_2325);
    write!(hash, "{value:?}").expect("the fold takes any text");
    hash.0
}

/// How many `items` there are and a value for them all that does not depend on their order:
/// for a table looked up by key, whose order is an accident.
pub(crate) fn unordered<T: Debug>(items: impl Iterator<Item = T>) -> (u32, u64) {
    items.fold((0, 0), |(count, sum): (u32, u64), item| {
        // Spread, or the sums of likely pairs would meet.
        let value = fold(&item);
        let spread = (value ^ value >> 32).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (count + 1, sum.wrapping_add(spread ^ spread >> 29))
    })
}

/// What an iterator gives, as one value that prints and compares as the list of it would.
pub(crate) struct Each<I>(pub I);

impl<I: Iterator<Item: Debug> + Clone> Debug for Each<I> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_list().entries(self.0.clone()).finish()
    }
}

impl<I: Iterator<Item: PartialEq> + Clone> PartialEq for Each<I> {
    fn eq(&self, other: &Each<I>) -> bool {
        self.0.clone().eq(other.0.clone())
    }
}

/// A large table whose entries pack into a few words: it prints as its length and one hash, so
/// that a digest of it does not spell out every number, and compares entry by entry, bit for
/// bit.
pub(crate) struct Packed<'t, T, const WORDS: usize>(pub &'t [T], pub fn(&T) -> [u64; WORDS]);

impl<T, const WORDS: usize> Debug for Packed<'_, T, WORDS> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words = self.0.iter().flat_map(self.1);
        let hash = words.fold(0xcbf2_9ce4_8422_2325u64, |hash, word| {
            let mixed = (hash ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            mixed ^ mixed >> 29
        });
        write!(out, "{} packed {hash:016x}", self.0.len())
    }
}

impl<T, const WORDS: usize> PartialEq for Packed<'_, T, WORDS> {
    fn eq(&self, other: &Self) -> bool {
        let mut pairs = self.0.iter().zip(other.0);
        self.0.len() == other.0.len() && pairs.all(|(a, b)| (self.1)(a) == (other.1)(b))
    }
}

/// Holds two worlds that should be one to one checksum and one digest, for the tests that play
/// peers or a loaded save beside unbroken play.
#[cfg(test)]
#[track_caller]
pub(crate) fn assert_alike(a: &World<'_>, b: &World<'_>) {
    assert_eq!(a.checksum(), b.checksum(), "one checksum at tick {}", a.tick());
    let (first, second) = (Digest::of(a), Digest::of(b));
    let mut parts = first.differing(&second);
    if let Some(part) = parts.next() {
        let mut named = None;
        crate::save::compare::differences(a, b, &mut |field, slot| {
            named = named.or(Some((field, slot)));
        });
        panic!("apart at tick {} in {part:?}, first in {named:?}", a.tick());
    }
}

/// Holds `loaded`, just loaded from a save of `world`, to `world`, in which what a load works
/// out afresh by design is worked out again first (`crate::save::rebuild_derived`).
#[cfg(test)]
#[track_caller]
pub(crate) fn assert_loaded(loaded: &World<'_>, world: &mut World<'_>) {
    crate::save::rebuild_derived(world);
    assert_alike(loaded, world);
}

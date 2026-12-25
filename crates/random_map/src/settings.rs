//! The generator's settings from a script (`EERMPIMSetRandomMapValues`, `FUN_1000c268`;
//! `notes/random_maps.md` 4 and 5.1).
//!
//! Reading draws in source order: `PERCENT` from R1 while choosing branches, and each
//! `Between(a, b)` as its statement is read, from R1 for an integer keyword and R0 for a float
//! one. Every statement is kept in order for the stages that read lists (resources, herds,
//! units, terrains); a keyword with one value also keeps its latest value for direct lookup.

use crate::keywords::{self, KEYWORDS, Kind};
use crate::random::Random;
use crate::script::{self, ARGUMENTS_MAX, Define, Error, Inputs, Statement, Value};

/// Statements one reading keeps.
pub const ENTRIES_MAX: usize = 1024;

/// An integer argument the reader could not resolve: its sentinel `0xBAADF00D` as an `i32`.
pub const UNRESOLVED_INTEGER: f64 = -1_163_005_939.0;
/// A float argument the reader could not resolve: the same sentinel stored as an `f32`
/// (`0xCE8AA420`).
pub const UNRESOLVED_FLOAT: f64 = -1_163_005_952.0;
#[allow(
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    reason = "the sentinel's bits as the DLL reads them"
)]
const _: () = assert!(UNRESOLVED_INTEGER as i32 == 0xBAAD_F00D_u32 as i32);
#[allow(clippy::cast_possible_truncation, reason = "the f32 the DLL stores")]
const _: () = assert!(UNRESOLVED_INTEGER as f32 as f64 == UNRESOLVED_FLOAT);

/// An argument once drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Resolved<'s> {
    Number(f64),
    Name(&'s [u8]),
}

/// One statement, its keyword found and its draws made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry<'s> {
    /// Position in [`KEYWORDS`].
    pub keyword: u8,
    pub values: [Resolved<'s>; ARGUMENTS_MAX],
    pub count: u8,
}

impl<'s> Entry<'s> {
    pub fn values(&self) -> &[Resolved<'s>] {
        assert!(usize::from(self.count) <= ARGUMENTS_MAX);
        assert!(usize::from(self.keyword) < KEYWORDS.len());
        &self.values[..usize::from(self.count)]
    }
}

/// The two generators that run through reading and the stages (R0 and R1; the fractal's is
/// seeded afresh where it is used).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generators {
    pub floats: Random,
    pub integers: Random,
}

impl Generators {
    /// Both seeded with the map seed (`EERandomMap_cpp_0066dc35`).
    pub fn new(seed: u32) -> Generators {
        let generators = Generators { floats: Random::new(seed), integers: Random::new(seed) };
        assert_eq!(generators.floats, generators.integers);
        assert_eq!(generators.integers, Random::new(seed), "R1 starts where R0 does");
        assert_ne!(generators.floats.state(), 0, "seed 0 starts at 1, as URandom::URandom does");
        generators
    }
}

/// What a script set.
#[derive(Debug)]
pub struct Settings<'s, 'b> {
    /// Each keyword's latest single value, by position in [`KEYWORDS`].
    scalars: [Option<Resolved<'s>>; KEYWORDS.len()],
    entries: &'b mut [Entry<'s>],
    entry_count: usize,
}

impl<'s, 'b> Settings<'s, 'b> {
    pub fn new(entries: &'b mut [Entry<'s>]) -> Settings<'s, 'b> {
        assert!(entries.len() <= ENTRIES_MAX, "the caller bounds its storage");
        let settings = Settings { scalars: [None; KEYWORDS.len()], entries, entry_count: 0 };
        assert_eq!(settings.entry_count, 0);
        assert!(settings.scalars.iter().all(Option::is_none));
        settings
    }

    /// The latest value of a one-value keyword.
    pub fn value(&self, name: &str) -> Option<Resolved<'s>> {
        let position = KEYWORDS.iter().position(|k| k.name == name)?;
        assert!(position < KEYWORDS.len());
        assert_eq!(KEYWORDS[position].name, name);
        assert!(
            self.scalars[position].is_none() || self.all(name).next().is_some(),
            "set by a statement"
        );
        self.scalars[position]
    }

    /// The latest value of a one-value numeric keyword. `true` and `false` are 1 and 0. Any
    /// other name in a numeric keyword names nothing the reader knows (an undefined `#define`,
    /// as in Plains Gigantic for 9 players and up): the DLL logs it and leaves its argument at
    /// its sentinel `0xBAADF00D` (`FUN_1000b94e`, `FUN_1000c15f`, `FUN_1000bbce`), which the
    /// keyword then takes as its value ([`UNRESOLVED_INTEGER`], [`UNRESOLVED_FLOAT`]).
    pub fn number(&self, name: &str) -> Option<f64> {
        let value = match self.value(name)? {
            Resolved::Number(number) => Some(number),
            Resolved::Name(b"true") => Some(1.0),
            Resolved::Name(b"false") => Some(0.0),
            Resolved::Name(_) => match keywords::find(name.as_bytes()).map(|k| k.kind) {
                Some(Kind::Integer) => Some(UNRESOLVED_INTEGER),
                Some(Kind::Float) => Some(UNRESOLVED_FLOAT),
                _ => None,
            },
        };
        assert!(value.is_none_or(f64::is_finite));
        assert!(value.is_none() || KEYWORDS.iter().any(|k| k.name == name));
        value
    }

    /// Every statement, in the order read.
    pub fn entries(&self) -> &[Entry<'s>] {
        assert!(self.entry_count <= self.entries.len());
        assert!(self.entry_count <= ENTRIES_MAX);
        &self.entries[..self.entry_count]
    }

    /// The statements of one keyword, in order.
    pub fn all(&self, name: &str) -> impl Iterator<Item = &Entry<'s>> {
        let position = KEYWORDS.iter().position(|k| k.name == name);
        assert!(position.is_some(), "a registered keyword");
        assert!(self.entry_count <= self.entries.len());
        self.entries().iter().filter(move |e| Some(usize::from(e.keyword)) == position)
    }

    /// Adds one statement, drawing its `Between`s.
    fn add(&mut self, statement: &Statement<'s>, generators: &mut Generators) -> Result<(), Error> {
        let keyword = keywords::find(statement.keyword).ok_or(Error::BadStatement)?;
        let position = KEYWORDS.iter().position(|k| k == keyword).expect("found above");
        assert!(statement.arguments().len() == usize::from(statement.count));
        let mut entry = Entry {
            keyword: u8::try_from(position).expect("under 256 keywords"),
            values: [Resolved::Number(0.0); ARGUMENTS_MAX],
            count: statement.count,
        };
        for (at, argument) in statement.arguments().iter().enumerate() {
            entry.values[at] = draw(*argument, keyword.kind, generators)?;
        }
        assert!(usize::from(entry.count) <= ARGUMENTS_MAX);
        if statement.count == 1 {
            self.scalars[position] = Some(entry.values[0]);
        }
        if self.entry_count == self.entries.len() {
            return Err(Error::TooLarge);
        }
        self.entries[self.entry_count] = entry;
        self.entry_count += 1;
        assert!(self.entry_count <= self.entries.len());
        Ok(())
    }
}

/// The largest number a statement may hold, either way. The shipped scripts' largest is 27,005;
/// the stages scale their values by the map's size and round them as small integers, so a
/// number far past this (from a damaged script) is refused where it is read.
pub const NUMBER_MAX: f64 = 32_768.0;

/// `number` without its fraction, never the negative zero.
fn toward_zero(number: f64) -> f64 {
    assert!(number.abs() < NUMBER_MAX, "checked where it was read");
    #[allow(clippy::cast_possible_truncation, reason = "under 32,768 either way")]
    let whole = f64::from(number as i32);
    assert!((whole - number).abs() < 1.0, "only the fraction goes");
    whole
}

/// An argument's value: a `Between` drawn by the keyword's kind.
fn draw<'s>(
    argument: Value<'s>,
    kind: Kind,
    generators: &mut Generators,
) -> Result<Resolved<'s>, Error> {
    let (low, high) = match argument {
        Value::Name(b"") => return Err(Error::BadStatement),
        Value::Number(number) if number.abs() >= NUMBER_MAX => return Err(Error::BadStatement),
        // An integer keyword's number is read by `sscanf("%d")` (`FUN_1000baed`), which stops at
        // the point: NeoEE's `kMinIntElevation -0.5` is 0.
        Value::Number(number) if kind == Kind::Integer => {
            return Ok(Resolved::Number(toward_zero(number)));
        }
        Value::Number(number) => return Ok(Resolved::Number(number)),
        Value::Name(name) => return Ok(Resolved::Name(name)),
        Value::Between(low, high) => (low, high),
    };
    if low.abs() >= NUMBER_MAX || high.abs() >= NUMBER_MAX {
        return Err(Error::BadStatement);
    }
    if high < low {
        return Err(Error::BadStatement);
    }
    let value = match kind {
        Kind::Integer => {
            #[allow(clippy::cast_possible_truncation, reason = "under 32,768 either way")]
            let (first, last) = (low as i32, high as i32);
            let value = f64::from(generators.integers.integer(first, last));
            assert!(value >= f64::from(first) && value <= f64::from(last), "in the whole range");
            return Ok(Resolved::Number(value));
        }
        Kind::Float => low + (high - low) * generators.floats.fraction(),
        Kind::Text => return Err(Error::BadStatement),
    };
    assert!(value.is_finite());
    assert!(value >= low && value <= high, "draws stay in their range");
    Ok(Resolved::Number(value))
}

/// Reads a script into `settings`, drawing as the original does, and returns the generators as
/// the stages continue them.
pub fn read<'s>(
    root: &'s [u8],
    include: &mut dyn FnMut(&[u8]) -> Option<&'s [u8]>,
    inputs: Inputs,
    seed: u32,
    defines: &mut [Define<'s>],
    settings: &mut Settings<'s, '_>,
) -> Result<Generators, Error> {
    let mut generators = Generators::new(seed);
    let mut floats = generators.floats;
    let mut visit = |statement: &Statement<'s>, integers: &mut Random| {
        let mut both = Generators { floats, integers: *integers };
        let added = settings.add(statement, &mut both);
        (floats, *integers) = (both.floats, both.integers);
        added
    };
    script::read(root, include, inputs, &mut generators.integers, defines, &mut visit)?;
    assert!(settings.entry_count <= settings.entries.len(), "add bounds the entries");
    assert_eq!(generators.floats, Random::new(seed), "R0 is lent to the visitor, not drawn here");
    generators.floats = floats;
    // A script of only comments and blank lines is a script that says nothing: no entries.
    assert!(settings.entry_count == 0 || !root.is_empty(), "entries come from text");
    Ok(generators)
}

/// The script's `MapCharacteristics` among the reading's statements: `IslandMap` is 1 and
/// `WaterlessMap` 2 (`Default.dll`'s predefined symbols, `FUN_1000d40c`), a number itself, and
/// a map that says nothing 0. The app's skirmish and `cargo randommap` both hand it to the
/// computer players (`game::computer::Computers::set_map_characteristics`), which space their
/// towers by it on island maps.
pub fn map_characteristics(entries: &[Entry<'_>]) -> u32 {
    let position = KEYWORDS
        .iter()
        .position(|k| k.name == "MapCharacteristics")
        .and_then(|p| u8::try_from(p).ok());
    assert!(position.is_some(), "MapCharacteristics is a keyword");
    let found = entries.iter().rev().find(|e| Some(e.keyword) == position && e.count >= 1);
    let characteristics = match found.map(|e| e.values[0]) {
        Some(Resolved::Name(b"IslandMap")) => 1,
        Some(Resolved::Name(b"WaterlessMap")) => 2,
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "small flags")]
        Some(Resolved::Number(n)) if (0.0..65536.0).contains(&n) => n as u32,
        _ => 0,
    };
    assert!(characteristics < 1 << 16, "small flags");
    characteristics
}

#[cfg(test)]
mod tests {
    use super::{Entry, Error, Generators, Resolved, Settings, map_characteristics, read};

    /// `MapCharacteristics` reads `IslandMap` as 1, `WaterlessMap` as 2 and a number as itself;
    /// the latest statement wins, and a script without one is 0.
    #[test]
    fn map_characteristics_name_the_map() {
        let keyword = super::KEYWORDS.iter().position(|k| k.name == "MapCharacteristics");
        let keyword = u8::try_from(keyword.expect("a keyword")).expect("a small index");
        let entry = |value| {
            let mut values = [Resolved::Number(0.0); 16];
            values[0] = value;
            Entry { keyword, values, count: 1 }
        };
        let other = Entry { keyword: keyword.wrapping_add(1), ..entry(Resolved::Number(1.0)) };
        assert_eq!(map_characteristics(&[]), 0, "no statement");
        assert_eq!(map_characteristics(&[other]), 0, "another keyword");
        assert_eq!(map_characteristics(&[entry(Resolved::Name(b"IslandMap"))]), 1);
        assert_eq!(map_characteristics(&[entry(Resolved::Name(b"WaterlessMap"))]), 2);
        assert_eq!(map_characteristics(&[entry(Resolved::Number(3.0))]), 3);
        let both = [entry(Resolved::Name(b"WaterlessMap")), entry(Resolved::Name(b"IslandMap"))];
        assert_eq!(map_characteristics(&both), 1, "the latest wins");
    }
    use crate::script::{Define, Inputs};

    /// Integer keywords draw from R1, float keywords from R0, in order; the latest value wins.
    #[test]
    fn draws_follow_the_keyword_kind() {
        let root =
            b"PlayerLandClumps Between(2, 5)\nPercentLand Between(0.25, 0.75)\nPercentLand 0.5\n";
        let mut entries = [Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 8];
        let mut settings = Settings::new(&mut entries);
        let mut defines = [Define::default(); 4];
        let inputs = Inputs { player_count: 2, size: 0, epoch: 0 };
        let after = read(root, &mut |_| None, inputs, 99, &mut defines, &mut settings).unwrap();
        let mut expected = Generators::new(99);
        let clumps = f64::from(expected.integers.integer(2, 5));
        let land = 0.25 + 0.5 * expected.floats.fraction();
        assert_eq!(after, expected, "one draw from each");
        assert_eq!(settings.entries().len(), 3);
        assert_eq!(settings.entries()[0].values(), &[Resolved::Number(clumps)]);
        assert_eq!(settings.entries()[1].values(), &[Resolved::Number(land)]);
        assert_eq!(settings.number("PercentLand"), Some(0.5));
        assert_eq!(settings.all("PercentLand").count(), 2);
    }

    /// An integer keyword reads a number up to its point and a float keyword all of it, and a line
    /// whose keyword is unknown says nothing.
    #[test]
    fn integers_stop_at_the_point_and_unknown_lines_are_skipped() {
        let root = b"My maps:\n1. Neo Plains\n#define (kLow, -0.5)\nMinIntElevation kLow\n\
            MaxIntElevation 6.9\nPercentLand 0.5\nPlayerLandClumps,\tBetween(2.5, 2.9)\n";
        let mut entries = [Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 8];
        let mut settings = Settings::new(&mut entries);
        let mut defines = [Define::default(); 4];
        let inputs = Inputs { player_count: 2, size: 0, epoch: 0 };
        read(root, &mut |_| None, inputs, 1, &mut defines, &mut settings).unwrap();
        assert_eq!(settings.number("MinIntElevation"), Some(0.0));
        assert_eq!(settings.number("MaxIntElevation"), Some(6.0));
        assert_eq!(settings.number("PercentLand"), Some(0.5));
        assert_eq!(settings.number("PlayerLandClumps"), Some(2.0));
        assert_eq!(settings.entries().len(), 4, "the four known lines");
        let nameless = b"MapCharacteristics \"\"\n";
        let refused = read(nameless, &mut |_| None, inputs, 1, &mut defines, &mut settings);
        assert_eq!(refused.err(), Some(Error::BadStatement), "a name of nothing");
    }

    /// A numeric keyword naming nothing takes the reader's sentinel, as an integer or as a
    /// float by the keyword's kind; `true` and `false` are 1 and 0.
    #[test]
    fn unresolved_names_take_the_sentinel() {
        let root = b"OuterPushFromMapCenter kMissing\nPercentLand kMissing\nTeamGrowth true\n\
            FilterHeightMap false\n";
        let mut entries = [Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 8];
        let mut settings = Settings::new(&mut entries);
        let mut defines = [Define::default(); 4];
        let inputs = Inputs { player_count: 2, size: 0, epoch: 0 };
        read(root, &mut |_| None, inputs, 1, &mut defines, &mut settings).unwrap();
        assert_eq!(settings.number("OuterPushFromMapCenter"), Some(super::UNRESOLVED_INTEGER));
        assert_eq!(settings.number("PercentLand"), Some(super::UNRESOLVED_FLOAT));
        assert_eq!(settings.number("TeamGrowth"), Some(1.0));
        assert_eq!(settings.number("FilterHeightMap"), Some(0.0));
        assert_eq!(settings.number("RiverWidth"), None, "unset stays unset");
    }
}

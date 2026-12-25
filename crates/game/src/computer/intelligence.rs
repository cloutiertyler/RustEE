//! What a computer player knows of each player's forces (`EECPIntelligence`,
//! `notes/computer_players.md` 5.4.1): armed, mobile units clustered into armies, each with a
//! strength (the sum of its units' threat values), and the threat they make against a town.
//!
//! Clustering follows `FUN_0047c94a`: a unit joins every army that accepts it (an army is empty,
//! holds the unit's tile in its box, or lies within 12 tiles of it, `ARMY_REACH_SQUARED`); with
//! none it starts an army; with several, a keeper is chosen from the oldest, switching to a later
//! one whose point count exceeds the keeper's strength, as the original compares them, and the
//! rest merge into it without widening its box. The units come in their player's list order
//! (`+0x450`, 0047cc14), and an army's points are its units' tiles, each once
//! (`U2DSparseArrayPointContainer::Insert`).
//!
//! Each computer player keeps a file on every player (`File`, in the world): citizens, armed
//! units' threat values and counts by movement type, anti-aircraft units, and the strength,
//! refreshed at most every 30 s unless forced (`refresh`), as `FUN_0047cbcc` does. The defense
//! refreshes every file with clustering (forced when it holds no armies), the attack launcher
//! forces its enemies' files, and the unit selector refreshes the target's and its own.
//!
//! What a unit counts for (`CountUnit` 0047d7ed): its kind; then citizens (classes 6 and 22)
//! only as citizens; the rest by family ([`fields`]), and the armed of those ([`armed`]) by
//! movement type ([`movement`]). Of the records per object (`+0x18`) only the classes are kept,
//! all `SelectCounterUnits` (0049352a) reads. Not kept **[gap]**: the count per unit kind
//! (`+0x28`) but for the anti-aircraft kind, and family 3's (`+0x6c`). The original makes
//! a file with its first refresh (`CreatePlayerFile_0047d90b`, unclustered and unforced on a
//! timer of 0); the port's table holds an empty one whose timer of 0 lets the first refresh run.
//!
//! The armies themselves stand in [`super::standing`] until the next refresh.

use crate::scalar::X87;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The movement types a file splits forces by, as indices: sea (`+0x50`, count `+0x74`), land
/// (`+0x54`, `+0x7c`) and air (`+0x58`, `+0x78`).
pub const SEA: usize = 0;
pub const LAND: usize = 1;
pub const AIR: usize = 2;
pub const MOVEMENTS: usize = 3;
/// How long a refreshed file holds, in milliseconds (`FUN_0047cbcc` sets now + 30 000).
pub const REFRESH_MS: u32 = 30_000;
/// The unit kind of anti-aircraft units and guns (`dbobjects` unit kind 13: the Stinger
/// Soldier, the 88mm gun, the AA tank), whose count the selector's air share compares.
pub const ANTI_AIR_KIND: i32 = 13;
/// Unit classes that are citizens to the intelligence (`class+0x4b4` 6 and 22).
const CITIZEN_CLASSES: [i32; 2] = [6, 22];
const _: () = assert!(SEA != LAND && LAND != AIR && AIR < MOVEMENTS, "three types");

/// What one player knows of another (`EECPIntelligencePlayerFile`, 0xac bytes), kept in the
/// world so it is saved and checksummed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct File {
    /// When it may next refresh (`+0x5c`); 0 for a file never refreshed.
    pub next_ms: u32,
    /// Citizens (`+0x70`).
    pub citizens: u32,
    /// Armed non-citizens' threat values, summed by movement type (`+0x50`, `+0x54`, `+0x58`).
    pub threat: [u32; MOVEMENTS],
    /// And their counts (`+0x74`, `+0x7c`, `+0x78`).
    pub counts: [u32; MOVEMENTS],
    /// Units of the anti-aircraft kind (the kind counts at `+0x28`, key 13).
    pub anti_air: u32,
    /// Armies found by the last refresh that clustered; 0 after one that did not.
    pub armies: u32,
    /// The sites the player's citizens gather, by resource type 2 to 6 (food, wood, stone,
    /// gold, iron; `+0x94..+0xa4`): each resource counted once however many gather it.
    pub sites: [u32; SITE_TYPES],
    /// The box of the player's units in tiles, as the last refresh left it (`+0x34` top, `+0x38`
    /// left, `+0x3c` right, `+0x40` bottom; all 0 at first, `FUN_0047c8de`, and with no unit,
    /// 0047d06b; `computer::attack_choice`).
    pub bounds: [i32; 4],
    /// The share of the wonder countdown the player's team has left, in percent (`+0x80`,
    /// [`crate::world::World::wonder_share_left`]); 0 with no countdown running.
    pub wonder_share: i32,
    /// The classes it fields, a bit each (the per-object records at `+0x18`, of which only the
    /// classes are read, by the selector's scores: `SelectCounterUnits` 0049352a).
    pub classes: [u32; CLASS_WORDS],
    /// The strength (`+0x4c`).
    pub strength: f32,
}

/// Words of a file's classes.
const CLASS_WORDS: usize = crate::classes::CLASS_COUNT_MAX / 32;
const _: () = assert!(crate::classes::CLASS_COUNT_MAX % 32 == 0, "whole words");

/// The resource types a file counts sites of (2 to 6), from the first.
pub const SITE_TYPES: usize = 5;
pub const SITE_TYPE_FIRST: i32 = 2;
/// A citizen's class (`class+0x4b4`) whose gather goal names a site the file counts.
const SITE_GATHERER_CLASS: i32 = 6;

impl File {
    /// Whether the last refresh counted a unit of `class` (a record at `+0x18`).
    pub fn fields_class(&self, class: u16) -> bool {
        let (word, bit) = (usize::from(class) / 32, class % 32);
        assert!(word < CLASS_WORDS, "a class");
        assert!(bit < 32, "a bit of the word");
        self.classes[word] & (1 << bit) != 0
    }

    /// Counts a unit of `class` (`CountUnitFamily` 0047d6d9's record).
    fn field_class(&mut self, class: u16) {
        self.classes[usize::from(class) / 32] |= 1 << (class % 32);
        assert!(self.fields_class(class), "counted");
        assert!(usize::from(class) < crate::classes::CLASS_COUNT_MAX, "a class");
    }

    /// Its fields as words, in the order the save and the checksum take them.
    pub fn words(&self) -> [u32; FILE_WORDS] {
        let [sea, land, air] = self.threat;
        let [sea_count, land_count, air_count] = self.counts;
        let mut all = [0u32; FILE_WORDS];
        let words: [u32; FILE_WORDS - CLASS_WORDS] = [
            self.next_ms,
            self.citizens,
            sea,
            land,
            air,
            sea_count,
            land_count,
            air_count,
            self.anti_air,
            self.armies,
            self.sites[0],
            self.sites[1],
            self.sites[2],
            self.sites[3],
            self.sites[4],
            u32::from_ne_bytes(self.bounds[0].to_ne_bytes()),
            u32::from_ne_bytes(self.bounds[1].to_ne_bytes()),
            u32::from_ne_bytes(self.bounds[2].to_ne_bytes()),
            u32::from_ne_bytes(self.bounds[3].to_ne_bytes()),
            u32::from_ne_bytes(self.wonder_share.to_ne_bytes()),
            self.strength.to_bits(),
        ];
        all[..FILE_WORDS - CLASS_WORDS].copy_from_slice(&words);
        all[FILE_WORDS - CLASS_WORDS..].copy_from_slice(&self.classes);
        assert_eq!(all[STRENGTH_WORD], self.strength.to_bits(), "the strength before the classes");
        assert_eq!(all[0], self.next_ms, "the time first");
        all
    }

    /// A file from its words; `None` for a strength no file holds.
    pub fn from_words(words: [u32; FILE_WORDS]) -> Option<File> {
        let strength = f32::from_bits(words[STRENGTH_WORD]);
        if !strength.is_finite() || strength < 0.0 {
            return None;
        }
        if i32::from_ne_bytes(words[19].to_ne_bytes()) > 100
            || i32::from_ne_bytes(words[19].to_ne_bytes()) < 0
        {
            return None;
        }
        if crate::map::index(words[9]) > ARMIES_MAX {
            return None;
        }
        let mut classes = [0u32; CLASS_WORDS];
        classes.copy_from_slice(&words[FILE_WORDS - CLASS_WORDS..]);
        let file = File {
            classes,
            next_ms: words[0],
            citizens: words[1],
            threat: [words[2], words[3], words[4]],
            counts: [words[5], words[6], words[7]],
            anti_air: words[8],
            armies: words[9],
            sites: [words[10], words[11], words[12], words[13], words[14]],
            bounds: [words[15], words[16], words[17], words[18]]
                .map(|w| i32::from_ne_bytes(w.to_ne_bytes())),
            wonder_share: i32::from_ne_bytes(words[19].to_ne_bytes()),
            strength,
        };
        assert_eq!(file.words(), words, "the same words back");
        assert!(file.strength >= 0.0, "a strength");
        Some(file)
    }
}

/// Words a file saves as.
pub const FILE_WORDS: usize = STRENGTH_WORD + 1 + CLASS_WORDS;
/// The strength's, after which the classes come.
const STRENGTH_WORD: usize = 20;

/// Armies one player's forces make at most (port-only bound: the original's vector grows); units
/// past it are not clustered. They stand over twelve tiles apart, and a save keeps only those
/// there are.
pub const ARMIES_MAX: usize = 256;
/// The squared distance in tiles within which an army accepts a unit (`FUN_0047bdb2`: 0x90).
const ARMY_REACH_SQUARED: i64 = 0x90;
const _: () = assert!(ARMY_REACH_SQUARED == 12 * 12, "twelve tiles");

/// One army (`EECPIArmy`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Army {
    /// Its box in tiles: least and greatest x and y.
    pub low: (i32, i32),
    pub high: (i32, i32),
    /// The sum of its units' threat values (`+0x78`).
    pub strength: u32,
    /// Its points (`+0x1c`): its units' tiles, each once. 0 is the army of nobody.
    pub points: u32,
    /// Its position (`+0x44`): its points' convex hull's vertex mean, set when every unit is in
    /// (`RebuildEdgePoints` 0041166f, at the refresh's end 0047d026).
    pub centre: (i32, i32),
}

/// The points the armies of one player hold at most, past which the game stops (port-only bound;
/// the original's sets grow). A unit brings one at most, and 446 were seen.
const POINTS_MAX: usize = 16_384;
const _: () = assert!(ARMIES_MAX <= 256, "an army's place fits a byte");

/// Every army's points while they are mustered: the tiles, `x` above `y`, and whose each is.
/// Scratch, lent by the world for its size: written before it is read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Points {
    tiles: [u32; POINTS_MAX],
    army: [u8; POINTS_MAX],
    count: usize,
    /// The tiles any army was given, a bit each by the low eight bits of both coordinates: a
    /// tile whose bit is clear is new, without a search.
    seen: [u64; SEEN_WORDS],
    /// One army's points in order, as pairs, and their hull.
    ordered: [u32; POINTS_MAX],
    pairs: [(i32, i32); POINTS_MAX],
    vertices: [(i32, i32); POINTS_MAX + 1],
}

/// A bit for each tile of a square of 256, which a larger map's tiles share by fours.
const SEEN_WORDS: usize = 256 * 256 / 64;

impl Points {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world's tables")]
    pub(crate) const EMPTY: Points = Points {
        tiles: [0; POINTS_MAX],
        army: [0; POINTS_MAX],
        count: 0,
        seen: [0; SEEN_WORDS],
        ordered: [0; POINTS_MAX],
        pairs: [(0, 0); POINTS_MAX],
        vertices: [(0, 0); POINTS_MAX + 1],
    };

    /// No points; what the rest holds is written before it is read.
    fn clear(&mut self) {
        (self.count, self.seen) = (0, [0; SEEN_WORDS]);
        assert!(self.count == 0, "none");
        assert!(self.seen[0] == 0, "none seen");
    }

    /// `Insert` (LLE 100602a8): whether `army` did not hold `tile` yet, and holds it now.
    fn insert(&mut self, army: usize, tile: u32) -> bool {
        let army = u8::try_from(army).expect("an army's place");
        let (column, row) = (tile >> 16 & 255, tile & 255);
        let (word, bit) = (crate::map::index(column * 4 + row / 64), 1u64 << (row % 64));
        let (tiles, armies) = (&self.tiles[..self.count], &self.army[..self.count]);
        let held = self.seen[word] & bit != 0
            && tiles.iter().zip(armies).any(|(t, a)| *t == tile && *a == army);
        self.seen[word] |= bit;
        if held {
            return false;
        }
        crate::room::place("points of the armies", self.count, POINTS_MAX);
        (self.tiles[self.count], self.army[self.count]) = (tile, army);
        self.count += 1;
        assert!(self.count <= POINTS_MAX, "a bounded set");
        true
    }

    /// `MergeFrom` (0047be74): `other`'s points go to `keeper`, which holds each once. Returns
    /// how many are new to it.
    fn merge(&mut self, keeper: usize, other: usize) -> u32 {
        assert!(keeper != other, "two armies");
        let mut new = 0u32;
        let held = self.count;
        self.count = 0;
        let other = u8::try_from(other).expect("an army's place");
        for at in 0..held {
            let (tile, army) = (self.tiles[at], self.army[at]);
            if army != other {
                (self.tiles[self.count], self.army[self.count]) = (tile, army);
                self.count += 1;
                continue;
            }
            // The keeper's points still ahead in the list count too.
            let held_twice =
                self.owns(keeper, tile, 0..self.count) || self.owns(keeper, tile, at + 1..held);
            if !held_twice {
                self.tiles[self.count] = tile;
                self.army[self.count] = u8::try_from(keeper).expect("an army's place");
                self.count += 1;
                new += 1;
            }
        }
        assert!(self.count <= held, "points only go");
        new
    }

    /// Whether `army` holds `tile` at one of `places`.
    fn owns(&self, army: usize, tile: u32, mut places: core::ops::Range<usize>) -> bool {
        assert!(places.end <= POINTS_MAX, "places of the list");
        assert!(army < ARMIES_MAX, "an army's place");
        places.any(|at| self.tiles[at] == tile && usize::from(self.army[at]) == army)
    }

    /// The vertex mean of the convex hull of `army`'s points.
    fn centre(&mut self, army: usize) -> (i32, i32) {
        let (tiles, points, vertices) = (&mut self.ordered, &mut self.pairs, &mut self.vertices);
        let mut count = 0usize;
        for (tile, of) in self.tiles[..self.count].iter().zip(&self.army[..self.count]) {
            if usize::from(*of) == army {
                tiles[count] = *tile;
                count += 1;
            }
        }
        tiles[..count].sort_unstable();
        for (point, tile) in points.iter_mut().zip(&tiles[..count]) {
            let part = |v: u32| i32::try_from(v).expect("sixteen bits");
            *point = (part(tile >> 16), part(tile & 0xffff));
        }
        let set = rts_engine::points::Sorted::new(&points[..count]);
        let centre = rts_engine::points::Hull::of(&set, vertices).centroid();
        assert!(count > 0 || centre == (0, 0), "nobody stands nowhere");
        assert!(centre.0 >= 0 && centre.1 >= 0, "on the map");
        centre
    }
}

/// The squared distance in tiles between two.
fn squared_between(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0) - i64::from(b.0), i64::from(a.1) - i64::from(b.1));
    dx * dx + dy * dy
}

/// The squared distance from `tile`, outside the box from `low` to `high`, to the box's closest
/// tile as `ClosestPointOnRect` (0047bf9a) finds it: the nearest corner (0047c047: the low x's
/// two first, low y before high, the first of equals), then the nearer of the closest tiles on
/// its two sides ([`closest_on_side`]).
fn closest_squared((low, high): ((i32, i32), (i32, i32)), tile: (i32, i32)) -> i64 {
    assert!(low.0 <= high.0 && low.1 <= high.1, "an ordered box");
    let mut corner = low;
    for other in [(low.0, high.1), (high.0, low.1), high] {
        if squared_between(tile, other) < squared_between(tile, corner) {
            corner = other;
        }
    }
    let along_x = (low.0 + high.0 - corner.0, corner.1);
    let along_y = (corner.0, low.1 + high.1 - corner.1);
    let squared = [along_x, along_y]
        .map(|end| squared_between(tile, closest_on_side(tile, corner, end)))
        .into_iter()
        .min()
        .expect("two sides");
    assert!(squared <= squared_between(tile, corner), "no farther than the corner");
    squared
}

/// The closest tile to `tile` on the side from `corner` to `end` (`ClosestPointOnSegment`
/// 0047c252 and `PointAlongSegment` 0047c383): the cosine between the two directions, each
/// normalized as `f32`s (`GEVector::Normalize`), times the distance from the corner, walked
/// along the side and truncated, so it can fall a tile short of the projection. A cosine below
/// zero leaves the corner, the nearer of the ends.
fn closest_on_side(tile: (i32, i32), corner: (i32, i32), end: (i32, i32)) -> (i32, i32) {
    if tile == corner || tile == end || corner == end {
        return if tile == end { end } else { corner };
    }
    let single = |value: i32| X87::load_double(f64::from(value)).store();
    let direction = |to: (i32, i32)| {
        crate::turrets::normalized(single(to.0 - corner.0), single(to.1 - corner.1))
    };
    let (unit, side) = (direction(tile), direction(end));
    let cosine = X87::load(side.1) * unit.1 + X87::load(side.0) * unit.0;
    if cosine < 0.0f32 {
        return corner;
    }
    #[allow(clippy::cast_precision_loss, reason = "a map's squared distances are small")]
    let distance = X87::load_double(squared_between(tile, corner) as f64).sqrt();
    let walked = distance * cosine.store();
    let place = |along: f32, from: i32| {
        (X87::load(along) * walked + X87::load_double(f64::from(from))).truncate()
    };
    let closest = (place(side.0, corner.0), place(side.1, corner.1));
    assert!(closest.0 == corner.0 || closest.1 == corner.1, "on the side");
    assert!(walked.double() >= 0.0, "toward its end");
    closest
}

impl Army {
    /// Whether the army takes a unit at `tile` (`AcceptsUnit` 0047bee9, whose test of the army's
    /// area never refuses: the area at `+0x70` is 0, "any", from the constructor 0047bdb2 and is
    /// written nowhere): in its box, or within reach of the box's closest tile as
    /// [`closest_squared`] finds it. An army of no points takes any ([`armies`]).
    fn accepts(&self, tile: (i32, i32)) -> bool {
        if self.points == 0 {
            return true;
        }
        let across = (self.low.0..=self.high.0).contains(&tile.0);
        let inside = across && (self.low.1..=self.high.1).contains(&tile.1);
        assert!(self.low.0 <= self.high.0 && self.low.1 <= self.high.1, "an ordered box");
        let taken = inside || closest_squared((self.low, self.high), tile) <= ARMY_REACH_SQUARED;
        assert!(taken || !inside, "its own tiles");
        taken
    }

    /// Adds a unit at `tile` worth `threat` (`FUN_0047bdf0`), `new` when no other of the army's
    /// stands there.
    fn add(&mut self, tile: (i32, i32), threat: u32, new: bool) {
        if self.points == 0 {
            (self.low, self.high) = (tile, tile);
        }
        self.low = (self.low.0.min(tile.0), self.low.1.min(tile.1));
        self.high = (self.high.0.max(tile.0), self.high.1.max(tile.1));
        // One whose first tile found the table full still holds its unit (port-only).
        self.points = (self.points + u32::from(new)).max(1);
        self.strength = self.strength.saturating_add(threat);
        assert!(self.low.0 <= self.high.0 && self.low.1 <= self.high.1, "an ordered box");
        assert!(self.strength >= threat, "strength is only added");
    }

    /// Takes `other`'s strength and its `new` points, keeping this box (`FUN_0047be74`).
    fn merge(&mut self, other: &Army, new: u32) {
        self.points += new;
        self.strength = self.strength.saturating_add(other.strength);
        assert!(new <= other.points, "some of its points");
        assert!(self.strength >= other.strength, "strength is only added");
    }
}

/// The unit classes with the walking bit (`class+0x5d4` bit 1, 0061ccec).
const WALKING_CLASSES: [i32; 5] = [5, 6, 13, 16, 23];

/// Whether a class is clustered (`ClusterUnit_0047c94a`): one that walks, no citizen, with an
/// attack (`+0x510`) and a speed (`+0x430`). A tower (class 13) has the bit too, but no speed.
fn clustered(class: &crate::classes::Class) -> bool {
    let taken = WALKING_CLASSES.contains(&class.unit_class)
        && !citizen(class)
        && class.attack != 0.0
        && class.maximum_velocity != 0.0;
    assert!(!taken || class.attack != 0.0, "armed");
    assert!(!taken || class.maximum_velocity != 0.0, "and mobile");
    taken
}

/// Clusters `observed`'s living units into `armies` (`FUN_0047cbcc` with clustering on), in the
/// order of its unit list from the head; returns how many armies there are.
///
/// A unit held (`+0x1d8`) stands for its holder, which an army takes only if it walks, so in a
/// building or a ship it makes an army of its own; but a held unit is off the map (its tile
/// `+0x1c` is -10000, 00628f47), and `FUN_0047bdf0` adds nothing for it. One in a land transport
/// (class 16, the Siege Tower, which walks) still brings together the armies that take the
/// transport's tile. That army of nobody
/// takes the next unit afield, whoever else does, and goes with it; one still there at the end
/// has no strength and no reader but the count. One stands for any number of them here.
pub(crate) fn armies(
    world: &World<'_>,
    observed: u8,
    armies: &mut [Army; ARMIES_MAX],
    points: &mut Points,
) -> usize {
    let mut count = 0usize;
    points.clear();
    for at in world.owner_list(observed) {
        let unit = &world.units()[crate::map::index(at)];
        let class = world.class_of(unit);
        if !unit.alive || !clustered(class) {
            continue;
        }
        if let Some(tower) = walking_holder(world, unit) {
            count = muster(armies, (count, points), tower, None);
            continue;
        }
        if unit.held {
            if armies[..count].last().is_none_or(|a| a.points > 0) {
                crate::room::push("armies", &mut armies[..], &mut count, Army::default());
            }
            continue;
        }
        count = muster(armies, (count, points), unit.tile(), Some(class.threat_value));
    }
    for (place, army) in armies[..count].iter_mut().enumerate() {
        army.centre = points.centre(place);
    }
    assert!(count <= ARMIES_MAX, "a bounded list");
    let mustered = count.saturating_sub(1);
    assert!(armies[..mustered].iter().all(|a| a.points > 0), "only the newest is of nobody");
    count
}

/// [`armies`] with the world's own room for their points.
fn mustered(world: &mut World<'_>, observed: u8, found: &mut [Army; ARMIES_MAX]) -> usize {
    let lent = core::mem::take(&mut world.muster);
    let count = armies(world, observed, found, &mut lent[0]);
    world.muster = lent;
    assert!(count <= ARMIES_MAX, "a bounded list");
    assert!(world.muster.len() == 1, "the room given back");
    count
}

/// The tile of the land transport that holds `unit`, which walks (`class+0x5d4` bit 1) and so
/// answers for it in `AcceptsUnit` (0047bee9).
fn walking_holder(world: &World<'_>, unit: &crate::units::Unit) -> Option<(u32, u32)> {
    let crate::transport::Ferry::Carried { transport } = unit.ferry else { return None };
    let holder = world.unit(transport).filter(|h| h.alive)?;
    let walks = WALKING_CLASSES.contains(&world.class_of(holder).unit_class);
    assert!(holder.id == transport, "the holder itself");
    assert!(holder.id != unit.id, "no unit holds itself");
    (walks && unit.held).then(|| holder.tile())
}

/// `ClusterUnit` (0047c94a) for a unit at tile `(x, y)`, worth `threat` afield or `None` in a
/// land transport there (nothing is added for it); returns how many armies there are now.
fn muster(
    armies: &mut [Army; ARMIES_MAX],
    (mut count, points): (usize, &mut Points),
    (x, y): (u32, u32),
    threat: Option<u32>,
) -> usize {
    assert!(x < 1 << 15 && y < 1 << 15, "a tile of the map");
    let tile = (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"));
    let mut accepting = [0usize; ARMIES_MAX];
    let mut found = 0usize;
    for (index, army) in armies[..count].iter().enumerate() {
        if army.accepts(tile) {
            accepting[found] = index;
            found += 1;
        }
    }
    if found == 0 {
        crate::room::place("armies", count, ARMIES_MAX);
        armies[count] = Army::default();
        if let Some(threat) = threat {
            armies[count].add(tile, threat, points.insert(count, x << 16 | y));
        }
        return count + 1;
    }
    if found == 1 && threat.is_none() {
        return count;
    }
    // The army of nobody, the newest, is dropped for any other.
    if found > 1 && armies[accepting[found - 1]].points == 0 {
        count -= 1;
        found -= 1;
    }
    let keeper = keep(armies, &accepting[..found]);
    // The others are merged in before the unit is added.
    for other in accepting[..found].iter().filter(|a| **a != keeper) {
        let taken = armies[*other];
        armies[keeper].merge(&taken, points.merge(keeper, *other));
        armies[*other].points = 0;
    }
    if let Some(threat) = threat {
        armies[keeper].add(tile, threat, points.insert(keeper, x << 16 | y));
    }
    assert!(armies[keeper].points > 0, "the keeper stands");
    close_gaps(armies, count, points)
}

/// The keeper among the accepting armies (indices in creation order): the oldest, then any
/// later one whose point count exceeds the keeper's strength.
fn keep(armies: &[Army; ARMIES_MAX], accepting: &[usize]) -> usize {
    assert!(!accepting.is_empty(), "someone accepts");
    let mut keeper = accepting[0];
    for candidate in &accepting[1..] {
        if armies[*candidate].points > armies[keeper].strength {
            keeper = *candidate;
        }
    }
    assert!(accepting.contains(&keeper), "the keeper accepted");
    keeper
}

/// Closes the gaps the merged armies left, their points' places with them; returns the count.
fn close_gaps(armies: &mut [Army; ARMIES_MAX], count: usize, points: &mut Points) -> usize {
    let mut kept = 0usize;
    for index in 0..count {
        if armies[index].points == 0 {
            continue;
        }
        if kept != index {
            armies[kept] = armies[index];
            let (from, to) = (u8::try_from(index), u8::try_from(kept));
            let (from, to) = (from.expect("a place"), to.expect("a place"));
            for army in points.army[..points.count].iter_mut().filter(|a| **a == from) {
                *army = to;
            }
        }
        kept += 1;
    }
    assert!(kept <= count, "merging only removes");
    assert!(points.army[..points.count].iter().all(|a| usize::from(*a) < kept), "kept armies'");
    kept
}

/// Whether a class is a citizen to the intelligence: unit classes 6 and 22 (land and sea
/// citizens, `class+0x4b4`).
fn citizen(class: &crate::classes::Class) -> bool {
    let citizen = CITIZEN_CLASSES.contains(&class.unit_class);
    assert!(!citizen || class.unit_class > 0, "a positive unit class");
    assert!(CITIZEN_CLASSES.len() == 2, "on land and at sea");
    citizen
}

/// Whether a unit of `family` goes on to the force counts (`CountUnit` 0047d7ed): families 2 to
/// 56 but 3 (buildings, counted apart), 17, 18, 22, 24, 35 and 51.
fn fields(family: i32) -> bool {
    let fields = (2..=56).contains(&family) && !matches!(family, 3 | 17 | 18 | 22 | 24 | 35 | 51);
    assert!(!fields || family > 1, "a fighting family");
    assert!(!fields || family != 3, "no building");
    fields
}

/// Whether a class counts as armed (`CountUnitFamily` 0047d6d9): an attack, powers (`+0x61f`),
/// healing (`+0x624`, set [`HEALERS`]) or conversion (`+0x484`).
fn armed(world: &World<'_>, unit: &crate::units::Unit) -> bool {
    let class = &world.rules.classes[usize::from(unit.class)];
    let armed = class.attack > 0.0
        || class.casts_powers
        || world.rules.catalog.in_set(HEALERS, unit.class)
        || class.conversion_chance != 0.0;
    assert!(class.attack >= 0.0, "an attack");
    assert!(armed || class.attack <= 0.0, "an attack is arms");
    armed
}

/// The unit set whose classes heal (`class+0x624`).
const HEALERS: i32 = 129;

/// The movement type a class is counted under (`class+0x5d4`: bit 0 air, helicopters included,
/// else bit 2 sea, else land).
pub fn movement(class: &crate::classes::Class) -> usize {
    let movement = if crate::flight::flies(class.unit_class) {
        AIR
    } else if crate::collision::on_water(class.unit_class) {
        SEA
    } else {
        LAND
    };
    assert!(movement < MOVEMENTS, "one of three");
    assert!(movement == LAND || class.unit_class > 0, "a unit class");
    movement
}

/// The units of `observed` a refresh counts (0047cc14, 0047cc4a): those of its list (`+0x450`)
/// with hit points. One made this tick isn't on it yet, nor is one rebuilt this tick, for which
/// the list still has the old, dead unit.
fn walked<'a>(world: &'a World<'_>, observed: u8) -> impl Iterator<Item = &'a crate::units::Unit> {
    assert!(usize::from(observed) < PLAYER_COUNT_MAX, "a player slot");
    world.listed_units(observed).filter(|unit| unit.hit_points > 0 && !unit.rebuilt)
}

/// What `observed` fields now, counted as `FUN_0047cbcc` counts it (`FUN_0047d7ed`,
/// `FUN_0047d675`, `FUN_0047d6d9`): every unit of its list with hit points by unit
/// kind (kept for anti-aircraft, the one kind read, only), citizens apart, the rest's classes, and
/// each armed non-citizen's threat value summed, with a count, under its movement type; strength is
/// attribute 12's second weight times the citizens plus its first times the armed counts.
/// Garrisoned units count. The timer and armies are the caller's.
fn counted(world: &World<'_>, weights: (f32, f32), observed: u8) -> File {
    let (military_weight, citizen_weight) = weights;
    let mut file = File::default();
    for unit in walked(world, observed) {
        let class = world.class_of(unit);
        if class.unit_kind == ANTI_AIR_KIND {
            file.anti_air += 1;
        }
        if citizen(class) {
            file.citizens += 1;
        } else if fields(class.family) {
            file.field_class(unit.class);
            if armed(world, unit) {
                let type_ = movement(class);
                file.threat[type_] = file.threat[type_].saturating_add(class.threat_value);
                file.counts[type_] += 1;
            }
        }
    }
    file.sites = sites(world, observed);
    file.wonder_share = world.wonder_share_left(observed);
    let armed: u32 = file.counts.iter().sum();
    // Both counts loaded and both products kept on the stack, stored once (0047cfd7..0047cff6).
    let weighted = |count: u32, weight: f32| X87::load_double(f64::from(count)) * X87::load(weight);
    let strength = weighted(armed, military_weight) + weighted(file.citizens, citizen_weight);
    file.strength = strength.store().max(0.0);
    assert!(
        file.anti_air <= u32::try_from(world.units().len()).unwrap_or(u32::MAX),
        "counted units"
    );
    assert!(file.strength.is_finite(), "a strength");
    assert!(file.citizens + armed <= u32::try_from(world.units().len()).unwrap_or(u32::MAX));
    file
}

/// The sites `observed`'s citizens gather (`FUN_0047cbcc`, read in the disassembly at
/// 0047cd3c..0047cfc6): each living unit of the list with hit points whose class is the land
/// citizen (`+0x4b4` 6) and whose current goal is a gather (`EEUGGather`) pushes the goal's
/// resource (`+0x38`); the list is sorted, its repeats dropped, and each resource left counts
/// under its type (the resource's `+0x38`, `file + 0x8c + 4 type`). Types 2 to 6 are kept, the
/// ones the launcher reads. The port's units ordered to gather without a goal (the fixtures'
/// plain gather order) count as gathering too.
fn sites(world: &World<'_>, observed: u8) -> [u32; SITE_TYPES] {
    const WORDS: usize = (crate::units::UNIT_COUNT_MAX / 64) as usize;
    #[allow(clippy::large_stack_arrays, reason = "32 KB, a bit a unit, in no deep call")]
    let mut seen = [0u64; WORDS];
    let mut sites = [0u32; SITE_TYPES];
    for unit in walked(world, observed) {
        if world.class_of(unit).unit_class != SITE_GATHERER_CLASS {
            continue;
        }
        let resource = match unit.goal.target {
            crate::behavior::Target::Gather { resource: Some(id), .. } => id,
            _ => continue,
        };
        let Some(index) = world.index_of(resource) else { continue };
        let Some(site) = world.unit(resource) else { continue };
        let (word, bit) = (crate::map::index(index / 64), index % 64);
        if seen[word] >> bit & 1 == 1 {
            continue;
        }
        seen[word] |= 1 << bit;
        let type_ = world.resource_type_of(site) - SITE_TYPE_FIRST;
        if let Some(count) = usize::try_from(type_).ok().and_then(|t| sites.get_mut(t)) {
            *count += 1;
        }
    }
    let counted: u32 = seen.iter().map(|w| w.count_ones()).sum();
    assert!(sites.iter().sum::<u32>() <= counted, "each site once");
    assert!(counted <= crate::units::UNIT_COUNT_MAX, "bounded");
    sites
}

/// Refreshes `observer`'s file on `observed` (`FUN_0047cbcc`) when `forced` or when `now` is
/// strictly past its time, then holds it for 30 s. With `cluster` the armies are counted (the
/// defense's refresh); without, the refresh leaves none, as the original deletes them, so the
/// defense's next refresh is forced. No draws. True when it refreshed.
pub fn refresh(
    world: &mut World<'_>,
    weights: (f32, f32),
    (observer, observed): (u8, u8),
    now: u32,
    (forced, cluster): (bool, bool),
) -> bool {
    let at = (usize::from(observer), usize::from(observed));
    assert!(at.0 < PLAYER_COUNT_MAX && at.1 < PLAYER_COUNT_MAX, "player slots");
    if !forced && now <= world.intelligence[at.0][at.1].next_ms {
        return false;
    }
    let mut file = counted(world, weights, observed);
    file.bounds = super::attack_choice::measured_bounds(world, observed);
    let mut found = [Army::default(); ARMIES_MAX];
    let count = if cluster { mustered(world, observed, &mut found) } else { 0 };
    file.armies = u32::try_from(count).expect("bounded");
    world.standing.keep((observer, observed), &found[..count]);
    file.next_ms = now.saturating_add(REFRESH_MS);
    world.intelligence[at.0][at.1] = file;
    assert_eq!(world.intelligence[at.0][at.1], file, "the file kept");
    assert!(file.next_ms > now || now == u32::MAX, "held for a while");
    assert!(cluster || file.armies == 0, "a plain refresh leaves no armies");
    true
}

/// `observer`'s file on `observed`, as last refreshed.
pub fn file(world: &World<'_>, observer: u8, observed: u8) -> File {
    let file = world.intelligence[usize::from(observer)][usize::from(observed)];
    assert!(file.strength.is_finite() && file.strength >= 0.0, "a strength");
    assert!(file.anti_air <= u32::try_from(world.units().len()).unwrap_or(u32::MAX));
    file
}

/// Files the armies of every player as they stand now with every other, for a test that asks
/// for a town's threat without the defence's refresh; the rest of each file is left alone.
#[cfg(test)]
pub(crate) fn muster_all(world: &mut World<'_>) {
    for observer in 1..world.player_count() {
        for observed in 1..world.player_count() {
            let mut found = [Army::default(); ARMIES_MAX];
            let count = mustered(world, observed, &mut found);
            let at = (usize::from(observer), usize::from(observed));
            world.intelligence[at.0][at.1].armies = u32::try_from(count).expect("bounded");
            world.standing.keep((observer, observed), &found[..count]);
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{ARMIES_MAX, Army, Points, keep, muster};

    /// `FUN_0047cbcc` counts the units of the observed player's list (`+0x450`) with hit points:
    /// a citizen made in the running tick is not among them until its end.
    #[test]
    fn a_unit_made_this_tick_is_not_counted() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.classes[2].unit_class = super::SITE_GATHERER_CLASS;
        let mut world = fixture.world(3);
        let count = |world: &crate::world::World<'_>| super::counted(world, (1.0, 1.0), 1).citizens;
        world.spawn(1, 2, 16.5, 16.5, None).unwrap();
        assert_eq!(count(&world), 1);
        world.added.ticking = true;
        world.spawn(1, 2, 18.5, 16.5, None).unwrap();
        assert_eq!(count(&world), 1, "not yet");
        world.list_pending();
        world.added.ticking = false;
        assert_eq!(count(&world), 2, "at the tick's end");
    }

    /// A unit a tech's conversion rebuilds in the tick is off its player's list until the end of
    /// it, the old one there without hit points (0062f192, 0055f8bb, 0055f947): a file refreshed
    /// in between counts neither.
    #[test]
    fn a_unit_rebuilt_this_tick_is_not_counted() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        for class in [1, 2] {
            fixture.classes[class].unit_class = super::SITE_GATHERER_CLASS;
        }
        let mut world = fixture.world(3);
        let count = |world: &crate::world::World<'_>| super::counted(world, (1.0, 1.0), 1).citizens;
        world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        world.spawn(1, 2, 18.5, 16.5, None).unwrap();
        world.added.ticking = true;
        world.convert_units(1, 1, 2);
        assert_eq!(count(&world), 1, "the one no tech touched");
        world.add_pending_units();
        world.added.ticking = false;
        assert_eq!(count(&world), 2, "at the tick's end");
    }

    /// An army takes a unit within 12 tiles of its box and refuses one beyond; a unit two
    /// armies both take merges them, into the oldest unless a later one has more points than
    /// the keeper has strength, as the original compares them, and the keeper's box grows by
    /// that unit alone.
    #[test]
    fn armies_take_merge_and_keep() {
        let mut points = Points::EMPTY;
        let mut armies = [Army::default(); ARMIES_MAX];
        assert_eq!(muster(&mut armies, (0, &mut points), (10, 10), Some(3)), 1);
        assert!(armies[0].accepts((22, 10)), "twelve tiles away is within reach");
        assert!(!armies[0].accepts((23, 10)), "thirteen is not");
        assert!(armies[0].accepts((18, 18)), "8² + 8² = 128 is within 144");
        assert_eq!(muster(&mut armies, (1, &mut points), (30, 10), Some(1)), 2);
        assert_eq!(muster(&mut armies, (2, &mut points), (31, 10), Some(1)), 2);
        // The first army's strength (3) is above the second's points (2): the oldest keeps.
        assert_eq!(keep(&armies, &[0, 1]), 0);
        armies[0].strength = 1;
        assert_eq!(keep(&armies, &[0, 1]), 1, "two points outweigh a strength of 1");
        armies[0].strength = 3;
        assert_eq!(muster(&mut armies, (2, &mut points), (20, 10), Some(1)), 1, "one army remains");
        assert_eq!((armies[0].points, armies[0].strength), (4, 6), "points and strength summed");
        assert_eq!(armies[0].high, (20, 10), "not widened to the one merged in");
        assert_eq!(points.centre(0), (20, 10), "between the ends, (10, 10) and (31, 10)");
    }

    /// A unit in a land transport answers with its transport, which walks (0047bee9): two
    /// armies that both take the transport's tile become one, with nothing added for the unit;
    /// where none takes it, it makes the army of nobody, which no second one doubles.
    #[test]
    fn a_siege_tower_s_passenger_brings_armies_together() {
        let mut points = Points::EMPTY;
        let mut armies = [Army::default(); ARMIES_MAX];
        let mut count = muster(&mut armies, (0, &mut points), (10, 10), Some(3));
        count = muster(&mut armies, (count, &mut points), (30, 10), Some(1));
        assert_eq!(count, 2, "twenty tiles apart");
        count = muster(&mut armies, (count, &mut points), (60, 10), None);
        count = muster(&mut armies, (count, &mut points), (60, 10), None);
        assert_eq!((count, armies[2].points), (3, 0), "one army of nobody");
        count = muster(&mut armies, (count, &mut points), (20, 10), None);
        assert_eq!(count, 1, "brought together");
        assert_eq!((armies[0].points, armies[0].strength), (2, 4), "nothing added");
        assert_eq!(armies[0].high, (10, 10), "nor the box widened");
    }

    /// The closest tile of a box is the corner, a tile of the side facing the unit or, where
    /// the truncation falls short, the one before it toward the corner (0047c383), so a unit's
    /// distance is the plain one or that of one tile along: over every place round a box. Some
    /// do fall short, or the original's walk would not matter.
    #[test]
    fn a_box_s_closest_tile_may_fall_one_short() {
        let (low, high) = ((20, 30), (33, 41));
        let mut short = 0u32;
        for x in 0..60 {
            for y in 0..70 {
                let dx = i64::from((low.0 - x).max(0).max(x - high.0));
                let dy = i64::from((low.1 - y).max(0).max(y - high.1));
                if dx == 0 && dy == 0 {
                    continue;
                }
                let plain = dx * dx + dy * dy;
                let found = super::closest_squared((low, high), (x, y));
                assert!(found == plain || found == plain + 1, "({x}, {y}): {found}, {plain}");
                short += u32::from(found != plain);
            }
        }
        assert!(short > 0, "never short");
    }

    /// An army of more tiles than the port once had room for counts every one, and stands in the
    /// middle of them.
    #[test]
    fn an_army_may_hold_thousands_of_tiles() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        fixture.make_room(4096);
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(7);
        for (x, y) in (40..88u8).flat_map(|x| (40..88u8).map(move |y| (x, y))) {
            world.spawn(1, 1, f32::from(x) + 0.5, f32::from(y) + 0.5, None).unwrap();
        }
        let mut armies = [Army::default(); ARMIES_MAX];
        assert_eq!(super::mustered(&mut world, 1, &mut armies), 1, "one army");
        assert_eq!(armies[0].points, 48 * 48, "a point a tile");
        assert_eq!((armies[0].low, armies[0].high), ((40, 40), (87, 87)), "all of them");
    }

    /// An army's points are its units' tiles, each once (`Insert`), so units sharing a tile
    /// count one point, and its position is the hull's vertex mean, not the units': five on one
    /// tile and one on each of two others stand at the triangle's middle.
    #[test]
    fn an_army_stands_at_its_hull_s_middle() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(7);
        for (x, y) in [(30.5, 30.5); 5].into_iter().chain([(36.5, 30.5), (30.5, 36.5)]) {
            world.spawn(1, 1, x, y, None).unwrap();
        }
        let mut armies = [Army::default(); ARMIES_MAX];
        assert_eq!(super::mustered(&mut world, 1, &mut armies), 1, "one army");
        assert_eq!((armies[0].points, armies[0].centre), (3, (32, 32)), "three points");
    }

    /// The armies' list grows past the sixty-four an earlier bound held (`PointerVectorPushBack`
    /// 0047da4c appends without one): a hundred units thirteen tiles apart are a hundred armies.
    #[test]
    fn a_hundred_scattered_units_are_a_hundred_armies() {
        let mut points = Points::EMPTY;
        #[allow(clippy::large_stack_arrays, reason = "a player's armies")]
        let mut armies = [Army::default(); ARMIES_MAX];
        let mut count = 0usize;
        for at in 0..100u32 {
            count =
                muster(&mut armies, (count, &mut points), (at % 10 * 13, at / 10 * 13), Some(1));
        }
        assert_eq!(count, 100, "an army each");
        assert!(armies[..count].iter().all(|a| a.points == 1 && a.strength == 1), "of one unit");
    }

    /// The units are clustered in their player's list order (`+0x450` from its head, 0047cc14),
    /// not by slot: a unit in the head's bucket stands right behind it, and so does its army.
    #[test]
    fn armies_muster_in_the_players_list_order() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(7);
        for (serial, x) in [(0, 16.5), (1, 31.5), (128, 46.5)] {
            world.spawn_with_id(1, 1, (x, 30.5), None, 1 << 24 | serial).unwrap();
        }
        let mut armies = [Army::default(); ARMIES_MAX];
        assert_eq!(super::mustered(&mut world, 1, &mut armies), 3, "fifteen tiles apart");
        let listed = world.owner_list(1).map(|at| world.units()[crate::map::index(at)].tile().0);
        let mustered = armies[..3].iter().map(|a| u32::try_from(a.centre.0).unwrap());
        let mustered = mustered.collect::<std::vec::Vec<_>>();
        assert!(mustered.iter().copied().eq(listed), "the head's army first");
        assert_eq!(mustered, [16, 46, 31], "128 is in 0's bucket, right behind it");
    }

    /// The sites (0047cd3c..0047cfc6): three land citizens (unit class 6) of player 1, two
    /// sent to one tree and one to another, count two wood sites, each tree once; a citizen of
    /// another unit class gathering a third tree, and player 2's, are not counted. The file
    /// keeps them through its words.
    #[test]
    fn sites_count_each_gathered_resource_once() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[2].unit_class = super::SITE_GATHERER_CLASS;
        let mut other = fixture.classes[2];
        other.unit_class = 5;
        fixture.classes.push(other);
        crate::behavior::citizens::tests::on_script(fixture, 7, sites_counted);
    }

    /// [`sites_count_each_gathered_resource_once`] on its world, whose gatherers run the script
    /// (their gather goals are what the file reads).
    fn sites_counted(world: &mut crate::world::World<'_>) {
        let trees = [(30.5, 30.5), (34.5, 30.5), (38.5, 30.5)]
            .map(|(x, y)| world.spawn(0, 3, x, y, None).unwrap());
        for (x, tree) in [(30.5, trees[0]), (31.5, trees[0]), (34.5, trees[1])] {
            let citizen = world.spawn(1, 2, x, 32.5, None).unwrap();
            world.order_gather(1, citizen, tree);
        }
        let outsider = world.spawn(1, 5, 38.5, 32.5, None).unwrap();
        world.order_gather(1, outsider, trees[2]);
        let theirs = world.spawn(2, 2, 38.5, 33.5, None).unwrap();
        world.order_gather(2, theirs, trees[2]);
        assert!(super::refresh(world, (1.0, 1.0), (1, 1), 0, (true, false)));
        let file = super::file(world, 1, 1);
        assert_eq!(file.sites, [0, 2, 0, 0, 0], "two wood sites");
        assert_eq!(super::File::from_words(file.words()), Some(file), "saved whole");
    }

    /// A held unit (`ClusterUnit` 0047c94a over `+0x1d8`): alone it leaves one army of nobody,
    /// with no points; with units afield they join it, first or last, as if it were not
    /// there. And the file's classes: the fighter's, not the citizen's nor the building's.
    #[test]
    fn garrisoned_units_muster_an_army_of_nobody() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].unit_class = 5;
        (fixture.classes[1].family, fixture.classes[2].family) = (2, 2);
        (fixture.classes[2].unit_class, fixture.classes[4].family) = (6, 3);
        let mut world = fixture.world(7);
        world.spawn(1, 4, 30.5, 22.5, None).unwrap();
        world.spawn(1, 2, 34.5, 22.5, None).unwrap();
        let inside = world.spawn(1, 1, 36.5, 22.5, None).unwrap();
        let index = world.index_of(inside).unwrap();
        world.unit_mut(index).held = true;
        let mut armies = [Army::default(); ARMIES_MAX];
        assert_eq!(super::mustered(&mut world, 1, &mut armies), 1, "an army of nobody");
        assert_eq!((armies[0].points, armies[0].strength), (0, 0), "no one in it");
        for x in [30.5, 32.5] {
            world.spawn(1, 1, x, 34.5, None).unwrap();
        }
        assert_eq!(super::mustered(&mut world, 1, &mut armies), 1, "joined");
        assert_eq!((armies[0].points, armies[0].low), (2, (30, 34)), "the two afield");
        assert!(super::refresh(&mut world, (1.0, 1.0), (2, 1), 0, (true, true)));
        let file = super::file(&world, 2, 1);
        assert_eq!([1, 2, 4].map(|c| file.fields_class(c)), [true, false, false]);
        assert_eq!(super::File::from_words(file.words()), Some(file), "saved whole");
    }
}

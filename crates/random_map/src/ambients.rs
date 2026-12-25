//! The terrains' ambient object offers (`notes/random_maps.md` 5.10), read from `dbterrain`:
//! each terrain's chance in percent and its object list, as the terrain loader builds it
//! (`FUN_004d54a0`): each of the three `dbobjects` ranges whose ends are both set and in order,
//! appended in turn. The generator asks for a painted terrain's offer by name
//! ([`crate::pipeline::Ambients`]); a placed object's pick indexes its terrain's list.
//!
//! Fixed capacity, no allocation: a terrain is indexed by a byte, so at most 256 offers.

use crate::paint::{Ambient, Placed};

/// Terrains are indexed by a byte.
pub const TERRAINS_MAX: usize = 256;
/// The bytes of a `dbterrain` name (its text field at `+0x0`).
pub const NAME_BYTES_MAX: usize = 104;
/// The object ranges a terrain lists.
pub const RANGES: usize = 3;

/// One terrain's offer: its normalized name, its chance, and its object ranges, each inclusive
/// and clamped to `dbobjects` positions a `u16` holds (an empty range has `first > last`).
/// Callers provide storage for [`TERRAINS_MAX`] of them to [`Offers::read`].
#[derive(Clone, Copy, Debug)]
pub struct Offer {
    name: [u8; NAME_BYTES_MAX],
    name_length: u8,
    chance_percent: i32,
    ranges: [(i32, i32); RANGES],
}

impl Offer {
    /// An unread slot.
    pub const EMPTY: Offer =
        Offer { name: [0; NAME_BYTES_MAX], name_length: 0, chance_percent: 0, ranges: [(1, 0); 3] };

    fn name(&self) -> &[u8] {
        assert!(usize::from(self.name_length) <= NAME_BYTES_MAX, "the name fits its buffer");
        let name = &self.name[..usize::from(self.name_length)];
        assert!(name.iter().all(|b| !kept_out(*b)), "stored normalized");
        assert!(name.iter().all(|b| !b.is_ascii_uppercase()), "stored lower case");
        name
    }

    /// How many objects the list holds: the three ranges' lengths.
    fn count(&self) -> u32 {
        let mut count = 0u32;
        for (first, last) in self.ranges {
            assert!(first >= 0 && last <= i32::from(u16::MAX), "clamped to u16 positions");
            if first <= last {
                count += u32::try_from(last - first + 1).expect("an ordered range");
            }
        }
        assert!(count <= 3 << 16, "three ranges of u16 positions");
        assert!(count > 0 || self.ranges.iter().all(|(f, l)| f > l), "empty only if no range");
        count
    }

    /// The list's `pick`th object: the ranges appended in turn.
    fn object(&self, pick: u32) -> Option<u16> {
        let mut left = pick;
        for (first, last) in self.ranges.iter().filter(|(first, last)| first <= last) {
            let length = u32::try_from(last - first + 1).expect("an ordered range");
            assert!(length >= 1, "a non-empty range");
            if left < length {
                let position = i64::from(*first) + i64::from(left);
                assert!(position <= i64::from(*last), "inside the range");
                return u16::try_from(position).ok();
            }
            left -= length;
        }
        assert!(pick >= self.count(), "only a pick past the list finds nothing");
        None
    }
}

/// Every `dbterrain` terrain's ambient offer, by record order, in caller-provided storage.
#[derive(Clone, Copy, Debug)]
pub struct Offers<'a> {
    offers: &'a [Offer],
    count: u16,
}

/// Why `dbterrain` gave no offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file does not frame.
    Database(db::Error),
    /// More terrains than a byte indexes.
    TooManyTerrains,
}

impl<'a> Offers<'a> {
    /// Reads the offers from the bytes of `dbterrain.dat` into `storage`, which holds
    /// [`TERRAINS_MAX`] offers.
    pub fn read(dbterrain: &[u8], storage: &'a mut [Offer]) -> Result<Offers<'a>, Error> {
        assert_eq!(storage.len(), TERRAINS_MAX, "room for every terrain a byte indexes");
        let (mut count, mut overflow) = (0u16, false);
        db::variable::frame("dbterrain.dat", dbterrain, &mut |piece| {
            if piece.kind != "terrain" {
                return;
            }
            let Some(row) = db::generated::dbterrain_terrain::Row::new(piece.record) else {
                return;
            };
            if usize::from(count) == TERRAINS_MAX {
                overflow = true;
                return;
            }
            storage[usize::from(count)] = offer(&row);
            count += 1;
        })
        .map_err(Error::Database)?;
        if overflow {
            return Err(Error::TooManyTerrains);
        }
        assert!(usize::from(count) <= TERRAINS_MAX, "terrains are indexed by a byte");
        let offers = Offers { offers: &storage[..usize::from(count)], count };
        assert!(offers.terrains().iter().all(|o| o.chance_percent <= 100), "a percentage");
        assert!(offers.terrains().iter().all(|o| o.count() <= 3 << 16), "u16 ranges only");
        Ok(offers)
    }

    fn terrains(&self) -> &[Offer] {
        assert!(usize::from(self.count) <= TERRAINS_MAX);
        assert_eq!(self.offers.len(), usize::from(self.count), "exactly the terrains read");
        let terrains = &self.offers[..usize::from(self.count)];
        assert_eq!(terrains.len(), usize::from(self.count));
        terrains
    }

    /// The record of the terrain `name`, by position.
    fn find(&self, name: &[u8]) -> Option<(u8, &Offer)> {
        assert!(name.len() <= 256, "names are short");
        let found = self.terrains().iter().position(|o| same_name(name, o.name()))?;
        let offer = &self.terrains()[found];
        assert!(same_name(name, offer.name()), "the name matched");
        Some((u8::try_from(found).expect("terrains are indexed by a byte"), offer))
    }

    /// A painted terrain's offer, its name matched with case, spaces, dashes and underscores
    /// ignored; `None` for a terrain `dbterrain` lacks.
    pub fn offer(&self, name: &[u8]) -> Option<Ambient> {
        let (terrain, found) = self.find(name)?;
        let (chance_percent, objects) = (found.chance_percent, found.count());
        let ambient = Ambient { chance_percent, objects, terrain };
        assert!(ambient.chance_percent <= 100, "a percentage");
        assert!(ambient.objects <= 3 << 16, "three ranges of u16 positions");
        assert!(
            ambient.objects > 0 || found.ranges.iter().all(|(first, last)| first > last),
            "an empty list has no ordered range"
        );
        Some(ambient)
    }

    /// A placed ambient object's `dbobjects` class: its pick in the list of the terrain its tile
    /// was painted with when it was placed.
    pub fn class(&self, placed: Placed) -> Option<u16> {
        let offer = self.terrains().get(usize::from(placed.terrain))?;
        let class = offer.object(placed.pick)?;
        assert!(placed.pick < offer.count(), "a pick inside the list");
        let listed = |(first, last): &(i32, i32)| (*first..=*last).contains(&i32::from(class));
        assert!(offer.ranges.iter().any(listed), "a class from its terrain's list");
        Some(class)
    }
}

/// A `dbterrain` row's offer.
fn offer(row: &db::generated::dbterrain_terrain::Row<'_>) -> Offer {
    let mut made = Offer::EMPTY;
    let text = row.name().split(|b| *b == 0).next().unwrap_or(&[]);
    for byte in text.iter().copied().filter(|b| !kept_out(*b)).take(NAME_BYTES_MAX) {
        made.name[usize::from(made.name_length)] = byte.to_ascii_lowercase();
        made.name_length += 1;
    }
    made.chance_percent = row.object_chance_percent();
    let ranges = [
        (row.object_first_0(), row.object_last_0()),
        (row.object_first_1(), row.object_last_1()),
        (row.object_first_2(), row.object_last_2()),
    ];
    for (slot, (first, last)) in made.ranges.iter_mut().zip(ranges) {
        // Both ends set and in order; positions past a `u16` are not classes.
        if first != 0 && last != 0 && first <= last {
            *slot = (first.max(0), last.min(i32::from(u16::MAX)));
        }
    }
    assert!(usize::from(made.name_length) <= text.len(), "normalizing only drops bytes");
    assert!(made.name().iter().all(|b| !b.is_ascii_uppercase()), "lower case");
    assert_eq!(made.chance_percent, row.object_chance_percent(), "the chance as stored");
    assert!(
        made.ranges.iter().all(|(f, l)| f > l || (*f >= 0 && *l <= i32::from(u16::MAX))),
        "each range empty or within u16 positions"
    );
    made
}

/// The bytes names are matched without.
fn kept_out(byte: u8) -> bool {
    let out = matches!(byte, b' ' | b'-' | b'_');
    assert!(!out || !byte.is_ascii_alphanumeric(), "letters and digits always count");
    out
}

/// Whether two terrain names match: up to a NUL, with case, spaces, dashes and underscores
/// ignored.
pub fn same_name(left: &[u8], right: &[u8]) -> bool {
    assert!(left.len() <= 256 && right.len() <= 256, "names are short");
    let text = |name: &[u8]| -> usize { name.iter().position(|b| *b == 0).unwrap_or(name.len()) };
    let (left, right) = (&left[..text(left)], &right[..text(right)]);
    assert!(!left.contains(&0) && !right.contains(&0), "cut at the NUL");
    let mut a = left.iter().filter(|b| !kept_out(**b)).map(u8::to_ascii_lowercase);
    let mut b = right.iter().filter(|b| !kept_out(**b)).map(u8::to_ascii_lowercase);
    for _ in 0..=left.len() + right.len() {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (x, y) if x != y => return false,
            _ => {}
        }
    }
    unreachable!("both names end within their lengths")
}

#[cfg(test)]
mod tests {
    use super::{Offer, Offers, Placed, same_name};

    /// Names match with case, spaces, dashes and underscores ignored, and only up to a NUL.
    #[test]
    fn names_match_as_the_game_matches_them() {
        assert!(same_name(b"Grass 1", b"grass1"));
        assert!(same_name(b"Dirt-Grass_2\0junk", b"dirtgrass2"));
        assert!(!same_name(b"Grass 1", b"grass2"));
        assert!(!same_name(b"Grass", b"grass1"));
    }

    /// A list is its ranges appended in turn: picks walk the first range, then the next set
    /// one, skipping empty ranges; a pick past the end finds nothing.
    #[test]
    fn picks_index_the_ranges_in_turn() {
        let mut offer = Offer::EMPTY;
        offer.ranges = [(10, 12), (1, 0), (40, 41)];
        assert_eq!(offer.count(), 5);
        let picks = [0, 1, 2, 3, 4, 5].map(|p| offer.object(p));
        assert_eq!(picks, [Some(10), Some(11), Some(12), Some(40), Some(41), None]);
    }

    /// An object keeps the terrain it was placed on: its class is its pick in that record's
    /// list, and a record the table lacks gives none.
    #[test]
    fn a_placed_object_keeps_its_terrain() {
        let mut storage = [Offer::EMPTY; 2];
        storage[1].ranges[0] = (10, 12);
        let offers = Offers { offers: &storage, count: 2 };
        let placed = |terrain| Placed { x: 1, y: 2, pick: 1, terrain };
        assert_eq!(offers.class(placed(1)), Some(11));
        assert_eq!(offers.class(placed(0)), None, "an empty list");
        assert_eq!(offers.class(placed(2)), None, "no such record");
    }
}

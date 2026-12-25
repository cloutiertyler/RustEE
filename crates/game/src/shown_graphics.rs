//! The graphic effects a scenario's triggers showed lately, for the view (`notes/triggers.md`,
//! game kind 3; `notes/weather.md` 6): `EESMEffect::Execute`'s case makes a `dbgfxeffects`
//! record over an area's tiles (rain and snow, `FUN_004fbd2a`), at its first shuffled tile
//! (`CreateEffectAtPoint_004fb842`) or on each unit of an object (`CreateEffect_004fae07`,
//! `CreateEffectBetweenUnits_004fb4df`). The simulation only draws for the shuffle
//! (`crate::triggers`) and never reads what it showed, so the world keeps the last few as it
//! keeps the strikes (`crate::strikes`): never saved or hashed.

use crate::world::World;

/// The effects kept for the view: more than a frame's ticks of any campaign's triggers make.
pub const SHOWN_MAX: usize = 128;

/// Where an effect was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Over an area's listed tiles, whose box is `least` to `greatest`, `tiles` of them (the
    /// original's list holds a rectangle again for each time it was built, and a storm's drops
    /// go by the list's length). **[port]** A region's own outline is not kept, only its box.
    Tiles { least: (u16, u16), greatest: (u16, u16), tiles: u32 },
    /// At the middle of a tile.
    Tile { x: u16, y: u16 },
    /// On a unit, with the next unit of the object, if there is one: the beams, tracers and
    /// muzzle smoke run between the two.
    Unit { id: u32, next: Option<u32> },
}

/// One effect shown: the record (a `dbgfxeffects` position) and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub record: u32,
    pub place: Place,
}

/// The last [`SHOWN_MAX`] effects, oldest overwritten first, and how many were ever made.
#[derive(Clone, Copy, Debug)]
pub struct ShownGraphics {
    list: [Shown; SHOWN_MAX],
    made: u32,
}

impl Default for ShownGraphics {
    fn default() -> ShownGraphics {
        let none = Shown { record: 0, place: Place::Tile { x: 0, y: 0 } };
        let shown = ShownGraphics { list: [none; SHOWN_MAX], made: 0 };
        assert_eq!(shown.made, 0, "none made");
        assert!(shown.list.iter().all(|s| s.record == 0), "none kept");
        shown
    }
}

impl World<'_> {
    /// The effects shown lately, oldest first, and how many were ever shown: a view that keeps
    /// the count it last saw takes the ones after it.
    pub fn shown_graphics(&self) -> (impl Iterator<Item = &Shown>, u32) {
        let made = self.shown_graphics.made;
        let kept = crate::map::index(made).min(SHOWN_MAX);
        let start = if kept < SHOWN_MAX { 0 } else { crate::map::index(made) % SHOWN_MAX };
        assert!(kept <= SHOWN_MAX, "a bounded ring");
        assert!(start < SHOWN_MAX, "a slot of the ring");
        let list = &self.shown_graphics.list;
        ((0..kept).map(move |i| &list[(start + i) % SHOWN_MAX]), made)
    }

    /// Whether unit class `class` is in unit set `set` (`UnitSetContains_004a7618`), for the
    /// view's breath.
    pub fn in_unit_set(&self, set: i32, class: u16) -> bool {
        assert!(set >= 0, "a set");
        assert!(crate::map::index(u32::from(class)) < usize::from(u16::MAX), "a class");
        self.rules.catalog.in_set(set, class)
    }

    /// Keeps that a trigger showed record `record` at `place`.
    pub(crate) fn show_graphic(&mut self, record: u32, place: Place) {
        if let Place::Tiles { least, greatest, tiles } = place {
            assert!(least.0 <= greatest.0 && least.1 <= greatest.1, "a box of tiles");
            assert!(tiles > 0, "listed tiles");
        }
        let kept = &mut self.shown_graphics;
        let at = crate::map::index(kept.made) % SHOWN_MAX;
        kept.list[at] = Shown { record, place };
        kept.made = kept.made.wrapping_add(1);
        assert!(at < SHOWN_MAX, "within the ring");
        assert_eq!(kept.list[at].record, record, "kept");
    }
}

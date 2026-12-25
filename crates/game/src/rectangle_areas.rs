//! The rectangle areas (`EEAIRectangleArea`, location kind 8): the continent manager's records of
//! a scenario's trigger areas, which the AI effects and the tasks they list are placed by
//! (`crate::triggers`, `crate::computer::tasks`, `notes/computer_players.md` 6.3).
//!
//! **Built** last of the map analysis (`FUN_00424a53`, from `FUN_00427d42` as
//! `EEWorld::SetUpGame` runs it): the scenario manager's areas (`+0x128`) are walked from the
//! last to the first, and each with a width and a height above 0 gets a record, whatever its
//! kind. A record takes the next id of the vector (`+0x86`, from 1) and the next serial of the
//! map's records (`+0x60`, `crate::record_serials`), and keeps the scenario area's own id
//! (`+0x78`). Its points are every tile from the low bounds to the high ones, both included and
//! the ones off the map too.
//!
//! **Measured** as it is filed (`FUN_0042ee4c`): its land tiles (`+0x7c`) and water tiles
//! (`+0x80`), a cliff or the map's edge being neither, and its main body (`+0x84`). The original
//! counts the tiles of each area in a map ordered by id and then keeps the last id with any, so
//! the main body is the greatest area id in the rectangle, not the one with the most tiles.
//!
//! ORIGINAL BUG: the vector (00917c74) is sized by the areas whose anchor is set, but one whose
//! anchor is the unset mark (-10000) is filed all the same, past the vector's end, where the
//! searches do not look. Here such a record keeps its serial and is not searched. Where no area
//! of a size has its anchor set the walk is never made (00424b6b, 00424b6d), so none is filed and
//! no serial is taken.
//!
//! **Asked**: the record of a scenario area (005ab8be and 005ac03f, the vector from its end), the
//! record holding a tile (`GetRectangleAreaAt` 00426254, the same way) and a random point
//! (slot 8, `GetRandomPoint` 0042ef94).
//!
//! The bounds are the file's and never change, so none of this is saved: the caller lists a
//! file's areas in each world it makes of it ([`World::list_rectangle_areas`]).

use crate::continents::{LAND, WATER};
use crate::world::World;

/// Rectangle areas a world holds, ids `1..=RECTANGLES_MAX` (port-only bound: the campaigns'
/// files have 60 areas at most).
pub const RECTANGLES_MAX: usize = 512;
/// The farthest a bound may lie from 0 (port-only: past it a file is refused, not clamped).
const BOUND_MAX: f32 = 65_536.0;
/// The mark of an anchor not set (`IsPointUnset_005aa1aa`).
const UNSET: f32 = -10_000.0;
const _: () = assert!(RECTANGLES_MAX < u16::MAX as usize, "ids are 16 bits");

/// One rectangle area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rectangle {
    /// The scenario area it stands for (`+0x78`, the area's `+0x64`).
    pub scenario_area: u32,
    /// Its first and last column and row (`+0x6c`, `+0x70`, `+0x74`, `+0x68`).
    pub x: (i32, i32),
    pub y: (i32, i32),
    /// Its tiles of land and of water, and its main body.
    pub land: u32,
    pub water: u32,
    pub body: u16,
}

/// A scenario area's words the records are made of.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScenarioArea {
    pub id: u32,
    pub anchor: (f32, f32),
    pub x: (f32, f32),
    pub y: (f32, f32),
}

impl ScenarioArea {
    /// Whether both sides are above 0 (00424b0f..00424b2f, the differences as `f32`s).
    fn has_size(&self) -> bool {
        let sized = self.y.1 - self.y.0 > 0.0 && self.x.1 - self.x.0 > 0.0;
        assert!(!sized || self.x.1 > self.x.0, "ordered columns");
        assert!(!sized || self.y.1 > self.y.0, "ordered rows");
        sized
    }

    fn unset(&self) -> bool {
        let unset = self.anchor.0 == UNSET || self.anchor.1 == UNSET;
        assert!(!unset || self.anchor.0.min(self.anchor.1) < 0.0, "a mark below 0");
        unset
    }

    /// The record's bounds, truncated (`_ftol`); `None` for one past [`BOUND_MAX`].
    fn rectangle(&self) -> Option<Rectangle> {
        let bounds = [self.x.0, self.x.1, self.y.0, self.y.1];
        if !bounds.iter().all(|b| b.abs() <= BOUND_MAX) {
            return None;
        }
        let [x_min, x_max, y_min, y_max] = bounds.map(|b| crate::scalar::X87::load(b).truncate());
        assert!(x_min <= x_max, "a column at least");
        assert!(y_min <= y_max, "a row at least");
        let sides = Rectangle { x: (x_min, x_max), y: (y_min, y_max), ..Rectangle::default() };
        Some(Rectangle { scenario_area: self.id, ..sides })
    }
}

/// The records by id, id 0 none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rectangles {
    records: [Rectangle; RECTANGLES_MAX + 1],
    /// How many were made, and how many of them the vector holds.
    count: u16,
    searched: u16,
}

impl Rectangles {
    #[allow(clippy::large_stack_arrays, reason = "the world's one table, made once")]
    pub const EMPTY: Rectangles = Rectangles {
        records: [Rectangle { scenario_area: 0, x: (0, 0), y: (0, 0), land: 0, water: 0, body: 0 };
            RECTANGLES_MAX + 1],
        count: 0,
        searched: 0,
    };

    /// What decides later play (`crate::world::fields`).
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Rectangles { records, count, searched } = self;
        assert!(searched <= count, "some of the records");
        assert!(usize::from(*count) < records.len(), "ids of the table");
        (&records[..=usize::from(*count)], searched)
    }

    /// One record more, for the test that every field of the world decides something.
    #[cfg(test)]
    pub(crate) fn mark_one(&mut self) {
        self.count += 1;
    }

    /// Puts the table back as [`Rectangles::EMPTY`], in place.
    pub(crate) fn reset(&mut self) {
        self.records.fill(Rectangle::default());
        (self.count, self.searched) = (0, 0);
        assert!(self.get(1).is_none(), "cleared");
    }

    pub fn count(&self) -> u16 {
        assert!(usize::from(self.count) <= RECTANGLES_MAX, "bounded");
        assert!(self.searched <= self.count, "some of the records");
        self.count
    }

    /// Record `id`, whether or not the searches see it.
    pub fn get(&self, id: u16) -> Option<&Rectangle> {
        let found = self.records.get(usize::from(id)).filter(|_| id != 0 && id <= self.count);
        assert!(found.is_none() || id != 0, "id 0 is none");
        assert!(found.is_none_or(|r| r.x.0 <= r.x.1), "a record has columns");
        found
    }

    /// The last record the vector holds for which `asked` answers yes.
    fn last(&self, asked: impl Fn(&Rectangle) -> bool) -> Option<u16> {
        let found = (1..=self.searched).rev().find(|id| asked(&self.records[usize::from(*id)]));
        assert!(found != Some(0), "ids from 1");
        assert!(found.is_none_or(|id| id <= self.count), "a record made");
        found
    }

    /// The record made for the scenario area `id`.
    pub fn of_scenario_area(&self, id: u32) -> Option<u16> {
        let found = self.last(|r| r.scenario_area == id);
        assert!(found.is_none() || self.count > 0, "one of the records");
        assert!(found.and_then(|f| self.get(f)).is_none_or(|r| r.scenario_area == id), "its own");
        found
    }

    /// `GetRectangleAreaAt` (00426254): the record holding `tile`.
    pub fn holding(&self, tile: (i32, i32)) -> Option<u16> {
        let held =
            |r: &Rectangle| (r.x.0..=r.x.1).contains(&tile.0) && (r.y.0..=r.y.1).contains(&tile.1);
        let found = self.last(held);
        assert!(found.and_then(|f| self.get(f)).is_none_or(held), "holds the tile");
        assert!(found.is_none() || self.count > 0, "one of the records");
        found
    }
}

/// A rectangle's points as its sparse set holds them (`Create` of every tile, 00424d6a): one
/// run a column.
struct Whole(Rectangle);

impl rts_engine::points::Columns for Whole {
    fn span(&self) -> (i32, u32) {
        let (first, last) = self.0.x;
        assert!(first <= last, "a column at least");
        assert!(last - first < 1 << 20, "bounded sides");
        (first, (last - first).unsigned_abs() + 1)
    }

    fn run_count(&self, x: i32) -> u32 {
        assert!((self.0.x.0..=self.0.x.1).contains(&x), "a column of the rectangle");
        assert!(self.0.y.0 <= self.0.y.1, "a row at least");
        1
    }

    fn run(&self, x: i32, k: u32) -> (i32, i32) {
        assert_eq!(k, 0, "one run");
        assert!((self.0.x.0..=self.0.x.1).contains(&x), "a column of the rectangle");
        self.0.y
    }
}

impl World<'_> {
    pub fn rectangle_areas(&self) -> &Rectangles {
        assert!(self.rectangles.searched <= self.rectangles.count, "some of the records");
        assert!(usize::from(self.rectangles.count) <= RECTANGLES_MAX, "bounded");
        self.rectangles
    }

    /// Lists the rectangle areas of a scenario chunk's trigger areas, before the file is loaded.
    /// Refused past [`RECTANGLES_MAX`] and with a bound past [`BOUND_MAX`].
    pub fn list_rectangle_areas(
        &mut self,
        chunk: &[u8],
        (major, minor): (u32, u32),
    ) -> Result<u32, scenario::Error> {
        self.rectangles.reset();
        let mut refused = None;
        let read = scenario::triggers::read(chunk, major, minor, &mut |record| {
            let scenario::triggers::Record::Area(area) = record else { return };
            let words = ScenarioArea {
                id: area.id,
                anchor: (area.anchor_x, area.anchor_y),
                x: (area.x_min, area.x_max),
                y: (area.y_min, area.y_max),
            };
            if let Err(error) = self.push_rectangle(&words) {
                refused = Some(error);
            }
        });
        read?;
        if let Some(error) = refused {
            self.rectangles.reset();
            return Err(error);
        }
        self.file_rectangles();
        assert!(usize::from(self.rectangles.count) <= RECTANGLES_MAX, "bounded");
        assert!(self.rectangles.searched <= self.rectangles.count, "some of the records");
        Ok(u32::from(self.rectangles.count))
    }

    /// Adds a scenario area's record, in the areas' own order.
    fn push_rectangle(&mut self, area: &ScenarioArea) -> Result<(), scenario::Error> {
        if !area.has_size() {
            return Ok(());
        }
        let record = area.rectangle().ok_or(scenario::Error::Malformed)?;
        if usize::from(self.rectangles.count) >= RECTANGLES_MAX {
            return Err(scenario::Error::TooLarge);
        }
        self.rectangles.count += 1;
        self.rectangles.searched += u16::from(!area.unset());
        self.rectangles.records[usize::from(self.rectangles.count)] = record;
        assert!(self.rectangles.count > 0, "added");
        assert!(self.rectangles.searched <= self.rectangles.count, "some of the records");
        Ok(())
    }

    /// Numbers the records as the original's walk from the last area does, and measures them.
    fn file_rectangles(&mut self) {
        if self.rectangles.searched == 0 {
            // The original leaves before its second walk (00424b6d).
            self.rectangles.reset();
            return;
        }
        let count = usize::from(self.rectangles.count);
        self.rectangles.records[1..=count].reverse();
        self.measure_rectangles();
        assert!(self.rectangles.records[0] == Rectangle::default(), "id 0 is none");
        assert!(count <= RECTANGLES_MAX, "bounded");
    }

    /// The list as a test gives it, without a file.
    #[cfg(test)]
    pub(crate) fn list_rectangles_of(&mut self, areas: &[ScenarioArea]) {
        self.rectangles.reset();
        for area in areas {
            self.push_rectangle(area).expect("a few areas");
        }
        self.file_rectangles();
    }

    /// `FUN_0042ee4c` for every record: its land and water tiles and its main body.
    pub(crate) fn measure_rectangles(&mut self) {
        for id in 1..=self.rectangles.count {
            let record = self.rectangles.records[usize::from(id)];
            let (mut land, mut water, mut body) = (0u32, 0u32, 0u16);
            self.each_rectangle_tile(&record, &mut |world, tile| {
                let area = world.record_at(tile);
                body = body.max(area);
                let kind = world.continents.area(area).map_or(0, |a| a.kind);
                land += u32::from(kind == LAND);
                water += u32::from(kind == WATER);
            });
            let held = &mut self.rectangles.records[usize::from(id)];
            (held.land, held.water, held.body) = (land, water, body);
            assert!(body != 0 || (land == 0 && water == 0), "a tile's area counts it");
        }
        assert!(usize::from(self.rectangles.count) <= RECTANGLES_MAX, "bounded");
    }

    /// Calls `each` for every tile of `record` on the map, the columns rising and each column's
    /// tiles from the greatest down.
    fn each_rectangle_tile(
        &self,
        record: &Rectangle,
        each: &mut dyn FnMut(&World<'_>, (i32, i32)),
    ) {
        let last = i32::try_from(self.map.side()).expect("a map's side") - 1;
        for x in record.x.0.max(0)..=record.x.1.min(last) {
            for y in (record.y.0.max(0)..=record.y.1.min(last)).rev() {
                if self.map_tile((x, y)).is_some() {
                    each(self, (x, y));
                }
            }
        }
        assert!(last > 0, "a map");
        assert!(record.x.0 <= record.x.1, "a record has columns");
    }

    /// The tiles of rectangle `id` in area `area` (00470160's walk for a rectangle whose main
    /// body is another).
    pub(crate) fn rectangle_tiles_in(&self, id: u16, area: u16) -> u32 {
        let Some(record) = self.rectangles.get(id).copied() else { return 0 };
        let mut count = 0u32;
        self.each_rectangle_tile(&record, &mut |world, tile| {
            count += u32::from(world.record_at(tile) == area);
        });
        assert!(area != 0, "an area's id");
        assert!(count == 0 || record.body >= area, "no area past the greatest");
        count
    }

    /// `EEAIRectangleArea::GetRandomPoint` (0042ef94): a draw over all its points
    /// (`EEAIArea::GetRandomPoint` 004115b4). Where that lies off the map, its points on the map
    /// are listed, the list built by the set from the last column down with each column rising
    /// (`BuildPointList` 1005fc87) and walked from its end, shuffled (`std::random_shuffle`
    /// 0042f21c: for each after the first a draw among it and those before), and the first
    /// taken; with none on the map the point stands as drawn.
    pub(crate) fn rectangle_random_point(&mut self, id: u16) -> Option<(i32, i32)> {
        let record = *self.rectangles.get(id)?;
        let (_, random) = self.map_and_random();
        let point = rts_engine::points::random_point(&Whole(record), random);
        assert!((record.x.0..=record.x.1).contains(&point.0), "a column of the rectangle");
        assert!((record.y.0..=record.y.1).contains(&point.1), "a row of the rectangle");
        if self.map_tile(point).is_some() {
            return Some(point);
        }
        let mut count = 0u32;
        self.each_rectangle_tile(&record, &mut |_, _| count += 1);
        // Only the first place matters: it holds the last point a draw of 0 swapped into it.
        let mut first = 0u32;
        for at in 1..count {
            if self.random_below(at + 1) == 0 {
                first = at;
            }
        }
        let (mut at, mut taken) = (0u32, point);
        self.each_rectangle_tile(&record, &mut |_, tile| {
            if at == first {
                taken = tile;
            }
            at += 1;
        });
        assert!(count == 0 || self.map_tile(taken).is_some(), "one on the map");
        Some(taken)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{RECTANGLES_MAX, Rectangle, ScenarioArea};
    use crate::world::tests::Fixture;

    /// A scenario area over the tiles `x` and `y`, both ends included, its anchor at 0.
    pub(crate) fn area(id: u32, x: (f32, f32), y: (f32, f32)) -> ScenarioArea {
        ScenarioArea { id, anchor: (0.0, 0.0), x, y }
    }

    /// The records are made from the last area to the first, only of those with a width and a
    /// height; the search by scenario area and by tile goes from the last record, so the first
    /// area of a file wins; and one with no anchor has a record the searches do not see.
    #[test]
    fn records_are_made_from_the_last_area() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(5);
        let unset = ScenarioArea { anchor: (-10_000.0, 3.0), ..area(9, (1.0, 2.0), (1.0, 2.0)) };
        world.list_rectangles_of(&[
            area(4, (28.0, 36.0), (28.0, 36.0)),
            area(5, (20.0, 20.0), (3.0, 9.0)),
            area(6, (30.0, 40.0), (30.0, 40.0)),
            unset,
        ]);
        let made = world.rectangle_areas();
        assert_eq!((made.count(), made.searched), (3, 2), "the line has no width");
        assert_eq!(made.get(1).unwrap().scenario_area, 9);
        assert_eq!(made.of_scenario_area(6), Some(2));
        assert_eq!(made.of_scenario_area(4), None, "past the vector's end, as the original's");
        assert_eq!(made.of_scenario_area(5), None);
        assert_eq!(made.holding((40, 40)), Some(2), "both ends");
        assert_eq!(made.holding((41, 40)), None);
        world.list_rectangles_of(&[area(5, (20.0, 20.0), (3.0, 9.0)), unset]);
        assert_eq!(world.rectangle_areas().count(), 0, "none is filed with no anchor set");
        world.list_rectangles_of(&[
            area(4, (28.0, 36.0), (28.0, 36.0)),
            area(6, (30.0, 40.0), (30.0, 40.0)),
        ]);
        assert_eq!(world.rectangle_areas().holding((32, 32)), Some(2), "the first of the file");
    }

    /// The measure: land and water tiles, and the greatest area id as the main body, though it
    /// has the fewest tiles.
    #[test]
    fn the_main_body_is_the_greatest_id() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(5);
        for y in 30..34 {
            for x in 34..38 {
                let deep = crate::map::TILE_CLASS_DEEP_WATER;
                assert!(world.map_mut().set_class(x, y, deep), "on the map");
            }
        }
        world.analyze_map();
        world.build_sub_sectors();
        world.list_rectangles_of(&[area(1, (28.0, 34.0), (30.0, 33.0))]);
        let record = *world.rectangle_areas().get(1).unwrap();
        let (land, lake) = (world.record_at((28, 30)), world.record_at((34, 30)));
        assert_ne!(land, lake, "two bodies");
        assert_eq!((record.land, record.water), (24, 4));
        assert_eq!(record.body, land.max(lake), "the greatest id");
        assert_eq!(world.rectangle_tiles_in(1, land), 24);
        assert_eq!(world.rectangle_tiles_in(1, lake), 4);
    }

    /// A random point is a column, a run and a row drawn; one that falls off the map draws once
    /// more for every point on the map but the first, and is one of them; a rectangle with no
    /// tile on the map keeps the point off it.
    #[test]
    fn a_point_off_the_map_draws_again() {
        let (mut on, mut off) = (0u32, 0u32);
        for seed in 0..64u32 {
            let mut fixture = Fixture::sized(32);
            // Spread out: near seeds draw near columns first.
            let mut world = fixture.world(seed.wrapping_mul(0x3b9a_ca07) >> 1);
            // The diamond's top corner: some of the box is off the map.
            let sides = ((0.0, 40.0), (0.0, 12.0));
            world.list_rectangles_of(&[area(1, sides.0, sides.1), area(2, (-9.0, -5.0), sides.1)]);
            let record = *world.rectangle_areas().get(2).unwrap();
            assert_eq!(record.x, (0, 40));
            let mut inside = std::vec::Vec::new();
            world.each_rectangle_tile(&record, &mut |_, tile| inside.push(tile));
            assert!(inside.len() > 1 && inside.len() < 41 * 13, "some on, some off");
            let mut expected = rts_engine::random::Random::with_state(world.random_state());
            let x = expected.integer_truncated(0, 40);
            let _ = expected.integer_truncated(0, 0);
            let y = expected.integer_truncated(0, 12);
            let point = world.rectangle_random_point(2).unwrap();
            if world.map_tile((x, y)).is_some() {
                assert_eq!(point, (x, y), "the point drawn");
                on += 1;
            } else {
                // `std::random_shuffle` itself, over the list walked from its end.
                for at in 1..inside.len() {
                    let high = i32::try_from(at).unwrap();
                    let with = usize::try_from(expected.integer_stored(0, high)).unwrap();
                    inside.swap(at, with);
                }
                assert_eq!(point, inside[0], "the shuffled list's first");
                off += 1;
            }
            assert_eq!(world.random_state(), expected.state(), "every draw and no other");
            let away = world.rectangle_random_point(1).unwrap();
            assert!((-9..=-5).contains(&away.0), "off the map with nowhere on it");
        }
        assert!(on > 5 && off > 5, "both: {on} on, {off} off");
    }

    /// Bounds are truncated, and a file past the port's bounds is refused.
    #[test]
    fn bounds_are_truncated_and_bounded() {
        let made = area(3, (1.9, 4.2), (-0.5, 0.75)).rectangle().unwrap();
        assert_eq!(made, Rectangle { scenario_area: 3, x: (1, 4), y: (0, 0), ..made });
        assert!(area(3, (0.0, 1.0e9), (0.0, 1.0)).rectangle().is_none());
        assert!(area(3, (0.0, f32::NAN), (0.0, 1.0)).rectangle().is_none());
        assert!(!area(3, (0.0, f32::NAN), (0.0, 1.0)).has_size());
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(5);
        for _ in 0..RECTANGLES_MAX {
            world.push_rectangle(&area(1, (0.0, 1.0), (0.0, 1.0))).unwrap();
        }
        let more = world.push_rectangle(&area(1, (0.0, 1.0), (0.0, 1.0)));
        assert_eq!(more, Err(scenario::Error::TooLarge));
    }
}

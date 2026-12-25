//! The guard post's three list posts (`EECPDefenseCommander::ChooseGuardPost_004769f7` at
//! 476c52..477177, read in the disassembly; `notes/computer_players.md` 5.2.20): a forest, a
//! touching area or a hill near the sub-group, each one of the continent manager's area objects
//! (`EEAIForest`, `EEAIContinent`, `EEAIHill`, all `EEAIArea` with its slots 6 and 8).
//!
//! The sub-group's most common area's record (`DAT_00917c08`, through 0x917c04) gives the list:
//!
//! - **Forests** (post 3): the record's `+0x88` list of forest ids, filed ascending as the map
//!   analysis makes each forest on its area (`FUN_004240d3` → `FUN_0042c361`) and dropped when a
//!   forest loses its last tile, looked up in the forests (0x917c34);
//! - **Touching areas** (post 10): `FUN_0042559f` on the touching matrix for the record's id
//!   (`+0xda`), every other id from the highest down, looked up in the area records (0x917c04);
//! - **Hills** (post 7): the record's `+0xa8` list of hill ids (`BuildHills` 00423c9d files each
//!   on its area, ascending), looked up in the hills (0x917c54).
//!
//! Each list is walked from its last entry: an object is kept when its hull holds the
//! sub-group's position (`FUN_0040dda4` on `+0x20`) or the hull's nearest point
//! (`GetClosestHullPoint` 004113e2, slot 6) lies within 35 tiles (`IntPointSquaredDistance`
//! 00409914 at most 0x4c9). With any kept, `U(0, n − 1)` (`FUN_005531c2`) picks one, and its
//! point is a random tile of the object (`EEAIArea::GetRandomPoint` 004115b4, slot 8: the sparse
//! set's draws). Every area class's vtable holds 004113e2 in slot 6 and 004115b4 in slot 8
//! (`EEAIArea` 00825dac, `EEAIContinent` 008261c0, `EEAIForest` 0082637c, `EEAIHill`
//! 00825f24).
//!
//! The objects are the map analysis's (`crate::continents`, `crate::forest_areas`): their tiles
//! are the map's labels, their hulls the Graham scan over each column's lowest and highest tile
//! (`GetOnlyExtremeEdgePoints`), and a forest's tiles shrink as its trees are used up. The
//! hull's nearest point is slot 6's own (`crate::herds::closest_on_hull`: 004113e2 through
//! 0041553f, read in the disassembly), as for the forests' sort (`computer::forests`).

use crate::choke_points::CHOKE_POINTS_MAX;
use crate::world::World;

/// Within this squared distance in tiles of an object's hull the object is kept (0x4c9, 35²).
pub const NEAR_SQUARED: i64 = 0x4c9;
/// Columns one hull is built from: two tiles each (port-only bound, the largest map's side).
const COLUMNS_MAX: usize = 512;
/// Objects one list holds (port-only bound: the forests' table, the largest of the three).
const LISTED_MAX: usize = crate::forest_areas::FORESTS_MAX;
/// The choke points an area group's task is drawn among (`3 < iVar3`).
const NEAR_CHOKES_MAX: usize = 4;

const _: () = assert!(NEAR_SQUARED == 35 * 35, "35 tiles");
const _: () = assert!(LISTED_MAX >= crate::continents::AREAS_MAX);
const _: () = assert!(LISTED_MAX >= crate::continents::HILLS_MAX);

/// The three lists, in the order the guard post tries them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// The area's forests (tag 4, every member walks forests).
    Forests,
    /// The areas touching it (tag 3, every member walks cliffs).
    Touching,
    /// The area's hills (a fraction against 0.35).
    Hills,
    /// The choke points ([`choke_post`]).
    Chokes,
}

/// One object's tiles: the map's labels of one kind equal to its id, within its box
/// `(x_min, y_min, x_max, y_max)`.
#[derive(Clone, Copy)]
struct Object<'m, 'a> {
    map: &'m crate::map::Map<'a>,
    list: List,
    id: u16,
    bounds: (u16, u16, u16, u16),
}

impl Object<'_, '_> {
    /// Whether tile `(x, y)` is the object's.
    fn holds(&self, x: u32, y: u32) -> bool {
        let label = match self.list {
            List::Forests => self.map.forest(x, y),
            List::Touching => self.map.area(x, y),
            List::Hills => self.map.hill(x, y),
            List::Chokes => self.map.choke(x, y),
        };
        label == self.id
    }

    /// Run `k` of column `x`, or the run count when `k` is past them.
    fn walk(&self, x: i32, k: u32) -> Result<(i32, i32), u32> {
        let (_, y_min, _, y_max) = self.bounds;
        let x = u32::try_from(x).expect("a column of the box");
        let (mut runs, mut first) = (0u32, None);
        for y in u32::from(y_min)..=u32::from(y_max) + 1 {
            let held = y <= u32::from(y_max) && self.holds(x, y);
            match (held, first) {
                (true, None) => first = Some(y),
                (false, Some(start)) => {
                    if runs == k {
                        let last = i32::try_from(y - 1).expect("a tile");
                        return Ok((i32::try_from(start).expect("a tile"), last));
                    }
                    runs += 1;
                    first = None;
                }
                _ => {}
            }
        }
        assert!(y_min <= y_max, "a box");
        Err(runs)
    }

    /// `GetClosestHullPoint` (slot 6, 004113e2): `point` when the hull holds it, else the
    /// hull's nearest boundary point.
    fn hull_point(&self, point: (i32, i32)) -> (i32, i32) {
        let (x_min, y_min, x_max, y_max) = self.bounds;
        let mut extremes = [(0i32, 0i32); 2 * COLUMNS_MAX];
        let mut count = 0usize;
        let last = u16::try_from(COLUMNS_MAX - 1).expect("a column");
        for x in x_min..=x_max.min(last) {
            let mut low_high: Option<(u16, u16)> = None;
            for y in y_min..=y_max {
                if self.holds(u32::from(x), u32::from(y)) {
                    low_high = Some(low_high.map_or((y, y), |(low, _)| (low, y)));
                }
            }
            let Some((low, high)) = low_high else { continue };
            extremes[count] = (i32::from(x), i32::from(low));
            count += 1;
            if high != low {
                extremes[count] = (i32::from(x), i32::from(high));
                count += 1;
            }
        }
        let set = rts_engine::points::Sorted::new(&extremes[..count]);
        let mut vertices = [(0i32, 0i32); 2 * COLUMNS_MAX + 1];
        let hull = rts_engine::points::Hull::of(&set, &mut vertices);
        let nearest = if hull.contains(point) {
            point
        } else {
            crate::herds::closest_on_hull(hull.vertices(), point)
        };
        assert!(count <= 2 * COLUMNS_MAX, "two a column");
        assert!(count > 0 || nearest == point, "an empty hull answers the point");
        nearest
    }
}

impl rts_engine::points::Columns for Object<'_, '_> {
    fn span(&self) -> (i32, u32) {
        let (x_min, _, x_max, _) = self.bounds;
        assert!(x_min <= x_max, "a box");
        (i32::from(x_min), u32::from(x_max - x_min) + 1)
    }

    fn run_count(&self, x: i32) -> u32 {
        let runs = self.walk(x, u32::MAX).expect_err("no run that far");
        assert!(runs <= u32::from(self.bounds.3 - self.bounds.1) / 2 + 1, "runs are apart");
        runs
    }

    fn run(&self, x: i32, k: u32) -> (i32, i32) {
        let run = self.walk(x, k).expect("a run of the column");
        assert!(run.0 <= run.1, "a run holds a tile");
        run
    }
}

/// The ids of `list` for area `area`, in the list's own order (the walk runs from its last).
fn listed(world: &World<'_>, list: List, area: u16, ids: &mut [u16; LISTED_MAX]) -> usize {
    let mut count = 0usize;
    match list {
        List::Forests => {
            let forests = world.forests();
            for id in 1..=forests.count() {
                if forests.get(id).is_some_and(|f| f.area == area) {
                    crate::room::push("objects of a list", ids, &mut count, id);
                }
            }
        }
        List::Touching => {
            let continents = world.continents();
            for id in (1..=continents.count()).rev() {
                if id != area && continents.adjacent(area, id) {
                    crate::room::push("objects of a list", ids, &mut count, id);
                }
            }
        }
        List::Chokes => count = chokes(world, Some(area), ids),
        List::Hills => {
            let continents = world.continents();
            for id in 1..=continents.hill_count() {
                if continents.hill(id).is_some_and(|h| h.area == area) {
                    crate::room::push("objects of a list", ids, &mut count, id);
                }
            }
        }
    }
    assert!(count <= LISTED_MAX, "bounded");
    assert!(ids[..count].iter().all(|id| *id != 0), "ids from 1");
    count
}

/// Object `id` of `list`, `None` when the table holds none by that id.
fn object<'m, 'a>(world: &'m World<'a>, list: List, id: u16) -> Option<Object<'m, 'a>> {
    let bounds = match list {
        List::Forests => {
            let [x_min, y_min, x_max, y_max] = world.forests().get(id)?.bounds;
            (x_min, y_min, x_max, y_max)
        }
        List::Touching => world.continents().area(id)?.bounds,
        List::Hills => world.continents().hill(id)?.bounds,
        List::Chokes => {
            let [x_min, y_min, x_max, y_max] = world.choke_points().get(id)?.bounds;
            (x_min, y_min, x_max, y_max)
        }
    };
    assert!(bounds.0 <= bounds.2 && bounds.1 <= bounds.3, "a box");
    assert!(id != 0, "ids from 1");
    Some(Object { map: world.map(), list, id, bounds })
}

/// Choke point `choke`'s `GetClosestHullPoint` (slot 6) for `point`; `None` without the record.
pub(super) fn choke_hull_point(
    world: &World<'_>,
    choke: u16,
    point: (i32, i32),
) -> Option<(i32, i32)> {
    assert!(choke != 0, "ids from 1");
    let found = object(world, List::Chokes, choke).map(|o| o.hull_point(point));
    assert!(found.is_none() || world.choke_points().get(choke).is_some(), "a live one");
    found
}

/// A random tile of choke point `choke` (slot 8, `GetRandomPoint`), which draws; `None`, and no
/// draw, without the record.
pub(super) fn choke_random_point(world: &mut World<'_>, choke: u16) -> Option<(i32, i32)> {
    random_tile(world, List::Chokes, choke)
}

/// Whether `list`'s object `id` still stands.
pub(super) fn stands(world: &World<'_>, list: List, id: u16) -> bool {
    object(world, list, id).is_some()
}

/// A random tile of `list`'s object `id` (slot 8, `GetRandomPoint`), which draws; `None`, and
/// no draw, without the record.
pub(super) fn random_tile(world: &mut World<'_>, list: List, id: u16) -> Option<(i32, i32)> {
    assert!(id != 0, "ids from 1");
    let bounds = object(world, list, id)?.bounds;
    let (map, random) = world.map_and_random();
    let object = Object { map, list, id, bounds };
    let point = rts_engine::points::random_point(&object, random);
    assert!(point.0 >= 0 && point.1 >= 0, "a tile");
    Some(point)
}

/// One list post (see the module's notes) for a sub-group whose most common area is `area`,
/// standing at `position`: the random tile of the object picked and the object's id, `None` with
/// no record for the area or no object near (and then no draw).
pub(super) fn post(
    world: &mut World<'_>,
    list: List,
    area: u16,
    position: (i32, i32),
) -> Option<((i32, i32), u16)> {
    world.continents().area(area)?;
    let mut ids = [0u16; LISTED_MAX];
    let count = listed(world, list, area, &mut ids);
    let mut kept = [0u16; LISTED_MAX];
    let mut near = 0usize;
    for id in ids[..count].iter().rev() {
        let Some(object) = object(world, list, *id) else { continue };
        let nearest = object.hull_point(position);
        if rts_engine::points::squared(nearest, position) <= NEAR_SQUARED {
            kept[near] = *id;
            near += 1;
        }
    }
    if near == 0 {
        return None;
    }
    let last = u32::try_from(near - 1).expect("bounded");
    let at = world.random_integer(0, last);
    let id = kept[crate::map::index(at)];
    let object = object(world, list, id).expect("kept, so held");
    let bounds = object.bounds;
    let (map, random) = world.map_and_random();
    let object = Object { map, list, id, bounds };
    let point = rts_engine::points::random_point(&object, random);
    assert!(at <= last, "one of the kept");
    assert!(near <= count, "kept from the list");
    Some((point, id))
}

/// The choke points `FUN_00425834` lists (into an emptied list): with `area`, the live ones of
/// that area's record (its `+0x7c` ids from the last, through the manager's table `+0xa0`),
/// none when the area has no record but is not 0; with area 0 or `None` (the flag set), every
/// live one of the table from the last. So the highest id first.
fn chokes(world: &World<'_>, area: Option<u16>, ids: &mut [u16; LISTED_MAX]) -> usize {
    let area = area.filter(|a| *a != 0);
    if area.is_some_and(|a| world.continents().area(a).is_none()) {
        return 0;
    }
    let table = world.choke_points();
    let mut count = 0usize;
    for id in (1..=table.count()).rev() {
        let kept = table.get(id).is_some_and(|c| area.is_none_or(|a| c.area == a));
        if kept {
            crate::room::push("objects of a list", ids, &mut count, id);
        }
    }
    assert!(count <= usize::from(table.count()), "each id once");
    assert!(ids[..count].windows(2).all(|w| w[0] > w[1]), "the highest id first");
    count
}

/// A choke point of `area` for an area group's task (`FUN_00453e10` at 00454190..004542e0): the
/// area's ([`chokes`]) keyed by the squared distance from `point` to each one's nearest tile
/// ([`closest_tile`]) in a `std::multimap`, the list walked from its back, so among equals the
/// last listed comes first; the four nearest shuffled ([`super::selector::shuffle`], a draw
/// past the first) and the first of them taken. `None`, and no draw, with none.
pub(super) fn near_choke(world: &mut World<'_>, area: u16, point: (i32, i32)) -> Option<u16> {
    assert!(area != 0, "an area record's id");
    let mut ids = [0u16; LISTED_MAX];
    let count = chokes(world, Some(area), &mut ids);
    let mut nearest = [(i64::MAX, 0u16); NEAR_CHOKES_MAX];
    let mut kept = 0usize;
    for id in ids[..count].iter().rev() {
        let squared = rts_engine::points::squared(closest_tile(world, *id, point), point);
        let at = nearest[..kept].iter().position(|(s, _)| squared < *s).unwrap_or(kept);
        if at == NEAR_CHOKES_MAX {
            continue;
        }
        kept = (kept + 1).min(NEAR_CHOKES_MAX);
        nearest[at..kept].rotate_right(1);
        nearest[at] = (squared, *id);
    }
    super::selector::shuffle(world, &mut nearest[..kept]);
    let found = nearest[..kept].first().map(|(_, id)| *id);
    assert!(found.is_some() == (count > 0), "one whenever any is listed");
    assert!(found.is_none_or(|id| world.choke_points().get(id).is_some()), "a live one");
    found
}

/// The tile of choke point `id` nearest `point` (slot 5, 00411423: `GetClosestPoint` of its
/// points, the import 00823378): the point itself when the choke point holds it, else the least
/// squared distance, the points walked from the highest column down and each column's rows up,
/// the first of equals kept.
pub(super) fn closest_tile(world: &World<'_>, id: u16, point: (i32, i32)) -> (i32, i32) {
    let Some(record) = world.choke_points().get(id) else { return point };
    let [x_low, y_low, x_high, y_high] = record.bounds.map(i32::from);
    let mut best: Option<((i32, i32), i64)> = None;
    for x in (x_low..=x_high).rev() {
        for y in y_low..=y_high {
            let tile = (u32::try_from(x).unwrap_or(0), u32::try_from(y).unwrap_or(0));
            if world.map().choke(tile.0, tile.1) != id {
                continue;
            }
            let squared = rts_engine::points::squared((x, y), point);
            if best.is_none_or(|(_, b)| squared < b) {
                best = Some(((x, y), squared));
            }
        }
    }
    let (nearest, squared) = best.expect("a live choke point has tiles");
    assert!(x_low <= nearest.0 && nearest.0 <= x_high, "a tile of its box");
    assert!(squared > 0 || nearest == point, "the point itself when held");
    nearest
}

/// Orders `ids` by their `squares`, nearest first, as `ChooseGuardPost_004769f7` refills its
/// list: taken from the list's back (`FUN_0055ce7d`) into a multimap whose insert
/// (`FUN_004732a2`) puts an equal key after those it holds, so equals come last listed first.
fn nearest_first(ids: &mut [u16], squares: &[i64]) {
    assert_eq!(ids.len(), squares.len(), "a square an id");
    assert!(ids.len() <= CHOKE_POINTS_MAX, "a bounded list");
    let count = ids.len();
    let mut keyed = [(0i64, 0u32, 0u16); CHOKE_POINTS_MAX];
    for (at, (id, square)) in ids.iter().zip(squares).enumerate() {
        let from_back = u32::try_from(count - 1 - at).expect("a bounded list");
        keyed[at] = (*square, from_back, *id);
    }
    keyed[..count].sort_unstable();
    for (slot, key) in ids.iter_mut().zip(&keyed[..count]) {
        *slot = key.2;
    }
}

/// The choke point post (`ChooseGuardPost_004769f7` at 4771bd..4773f1, disassembled), once its
/// draw passed and the map has choke points, for a sub-group whose most common area is `area`,
/// standing at `position`. `grouped` is the group's area word (`+0x68` not 0), `ignore_area` the
/// first draw's outcome, `trim` the player's `+0xd94` (attribute 86's first).
///
/// The area's choke points ([`chokes`]); none, and the group has an area, every choke point of
/// the map. Some, and the group has an area: at most `trim` of them with `ignore_area` gives
/// every choke point of the map too; else, with the position on the map, they are ordered by
/// the squared distance from each one's nearest tile ([`closest_tile`]) to the position (a
/// `std::multimap` filled from the list's back, so equals come last listed first) and the first
/// `trim` kept. Then
/// `U(0, n − 1)` (`FUN_005531c2`) picks one, and its point is a random tile of it (slot 8,
/// `EEAIArea::GetRandomPoint` 004115b4), given with its id. `None` with nothing listed (no draw).
pub(super) fn choke_post(
    world: &mut World<'_>,
    area: u16,
    position: (i32, i32),
    (grouped, ignore_area, trim): (bool, bool, i32),
) -> Option<((i32, i32), u16)> {
    let mut ids = [0u16; LISTED_MAX];
    let mut count = chokes(world, Some(area), &mut ids);
    let few = u32::try_from(count).expect("bounded") <= u32::try_from(trim).unwrap_or(u32::MAX);
    if grouped && (count == 0 || (few && ignore_area)) {
        count = chokes(world, None, &mut ids);
    } else if grouped && on_map(world, position) {
        let count_listed = count.min(CHOKE_POINTS_MAX);
        let mut squares = [0i64; CHOKE_POINTS_MAX];
        for (square, id) in squares.iter_mut().zip(&ids[..count_listed]) {
            *square = rts_engine::points::squared(closest_tile(world, *id, position), position);
        }
        nearest_first(&mut ids[..count_listed], &squares[..count_listed]);
        count = count_listed.min(usize::try_from(trim.max(0)).unwrap_or(0));
        if count == 0 {
            // A trim of 0, which only a script's Set AI Variable 86 gives: the original draws
            // `U(0, -1)` all the same, for the index -1, and reads the word before the emptied
            // vector **[port: the draw made, and no post taken]**.
            let _ = world.random_fraction();
            return None;
        }
    }
    if count == 0 {
        return None;
    }
    let last = u32::try_from(count - 1).expect("bounded");
    let at = world.random_integer(0, last);
    let id = ids[crate::map::index(at)];
    let object = object(world, List::Chokes, id).expect("listed, so live");
    let bounds = object.bounds;
    let (map, random) = world.map_and_random();
    let object = Object { map, list: List::Chokes, id, bounds };
    let point = rts_engine::points::random_point(&object, random);
    assert!(at <= last, "one of the listed");
    let (x_min, y_min, x_max, y_max) = bounds;
    let inside = |v: i32, low: u16, high: u16| i32::from(low) <= v && v <= i32::from(high);
    assert!(inside(point.0, x_min, x_max) && inside(point.1, y_min, y_max), "in its box");
    Some((point, id))
}

/// Whether `point` is a tile of the map (`FUN_0044e547`: the map's record there is not null, so a
/// point in the grid's corners, off the diamond, is not one, nor the (0, 0) of a point never set).
fn on_map(world: &World<'_>, point: (i32, i32)) -> bool {
    let on = world.map_tile(point).is_some();
    assert!(!on || point.0 >= 0, "a column of the map");
    assert!(!on || point.1 >= 0, "a row of the map");
    on
}

#[cfg(test)]
mod tests {
    use super::{List, NEAR_SQUARED};
    use crate::world::tests::Fixture;

    /// A 64-tile map with a lake of deep water, x 30 to 39 and y 26 to 37, in one land area.
    /// From the land at (25, 32) the lake touches and lies within 35 tiles: the one kept is
    /// picked with one draw and its point is a tile of the lake, drawn from its columns. From
    /// (0, 0) the lake's hull lies about 40 tiles off, so nothing is kept and nothing drawn; the
    /// land has no forest or hill either, and an area with no record draws nothing.
    #[test]
    fn objects_within_35_tiles_of_the_position_are_kept() {
        assert_eq!(NEAR_SQUARED, 1225);
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(7);
        for y in 26..38 {
            for x in 30..40 {
                let deep = crate::map::TILE_CLASS_DEEP_WATER;
                assert!(world.map_mut().set_class(x, y, deep), "on the map");
            }
        }
        world.analyze_map();
        let (water, land) = (world.area_at((35, 32)), world.area_at((20, 32)));
        assert!(water != 0 && land != 0 && water != land, "two areas");
        let before = world.random_state();
        assert_eq!(super::post(&mut world, List::Touching, 0, (25, 32)), None);
        assert_eq!(super::post(&mut world, List::Touching, land, (0, 0)), None);
        assert_eq!(super::post(&mut world, List::Forests, land, (25, 32)), None);
        assert_eq!(super::post(&mut world, List::Hills, land, (25, 32)), None);
        assert_eq!(world.random_state(), before, "none near, no draw");
        let near = super::post(&mut world, List::Touching, land, (25, 32));
        let (point, id) = near.expect("the lake");
        assert_eq!(id, water, "the object picked");
        let tile = (u32::try_from(point.0).unwrap(), u32::try_from(point.1).unwrap());
        assert_eq!(world.area_at(tile), water, "a tile of the lake");
        assert_ne!(world.random_state(), before, "drawn");
        // From the water, the land is the touching area and holds the position.
        let (point, _) =
            super::post(&mut world, List::Touching, water, (35, 32)).expect("the land");
        let tile = (u32::try_from(point.0).unwrap(), u32::try_from(point.1).unwrap());
        assert_eq!(world.area_at(tile), land, "a tile of the land");
    }

    /// The choke point post (4771bd..4773f1): two forests three columns apart make a choke
    /// point of the gap; from its own area a sub-group picks it with one draw and its point is
    /// a tile of it. An area with no record lists nothing, so nothing is drawn unless the group
    /// has an area, when every choke point of the map is listed; the trim keeps the nearest.
    #[test]
    #[allow(clippy::cast_precision_loss, reason = "small test tiles")]
    fn the_choke_point_post_picks_a_tile_of_the_gap() {
        let mut fixture = Fixture::sized(16);
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].resource_type = 3;
        fixture.classes[3].blocks = true;
        fixture.classes[3].resource_amount = 5;
        let mut world = fixture.world(1);
        for x in (12..=14).chain(18..=20) {
            for y in 13..=17 {
                world.spawn(0, 3, x as f32 + 0.5, y as f32 + 0.5, None).unwrap();
            }
        }
        world.analyze_map();
        world.build_sub_sectors();
        let id = world.choke_point_at((15, 15));
        assert_ne!(id, 0, "the gap is a choke point");
        let area = world.area_at((15, 15));
        let chosen = super::choke_post(&mut world, area, (16, 25), (false, false, 3));
        let ((x, y), named) = chosen.expect("the area's choke point");
        assert_eq!(named, id, "its id with it");
        let tile = (u32::try_from(x).unwrap(), u32::try_from(y).unwrap());
        assert_eq!(world.choke_point_at(tile), id, "a tile of the gap");
        assert_eq!(super::choke_post(&mut world, 999, (16, 25), (false, false, 3)), None);
        // An area group's pick: one of the area's; none, and no draw, for another area.
        let near = super::near_choke(&mut world, area, (16, 25)).expect("one of the area's");
        let mut listed = [0u16; super::LISTED_MAX];
        let count = super::chokes(&world, Some(area), &mut listed);
        assert!(listed[..count].contains(&near), "listed for the area");
        let before = world.random_state();
        assert_eq!(super::near_choke(&mut world, 999, (16, 25)), None);
        assert_eq!(world.random_state(), before, "none to shuffle, no draw");
        let any = super::choke_post(&mut world, 999, (16, 25), (true, false, 3));
        assert!(any.is_some(), "a group with an area takes the map's");
        assert_eq!(super::closest_tile(&world, id, (15, 15)), (15, 15), "a held point");
        // Trimmed to nothing (attribute 86 at 0) it still draws, and takes no post.
        let before = world.random_state();
        assert_eq!(super::choke_post(&mut world, area, (16, 25), (true, false, 0)), None);
        assert_ne!(world.random_state(), before, "U(0, -1) drawn");
        // Standing at (0, 0), in the grid but off the diamond, nothing is trimmed (0044e547).
        assert!(world.map().tile(0, 0).is_none(), "no tile there");
        let whole = super::choke_post(&mut world, area, (0, 0), (true, false, 0));
        assert!(whole.is_some(), "the area's choke points, untrimmed");
    }

    /// The guard post's trim order (004769f7): nearest first, and of equal distances the one
    /// listed last first, as the list is emptied from its back into the multimap.
    #[test]
    fn equal_distances_come_last_listed_first() {
        let mut ids = [4u16, 7, 9, 2];
        super::nearest_first(&mut ids, &[25, 9, 25, 9]);
        assert_eq!(ids, [2, 7, 9, 4]);
    }
}

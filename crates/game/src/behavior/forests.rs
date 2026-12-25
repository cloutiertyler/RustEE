//! A woodcutter whose tree has no free tile beside it picks another tree of the same forest,
//! the first along the line from its drop site (`EEUGGather::EnterMoveToResource` 006106f9,
//! read in the disassembly; `notes/citizens.md` 4.2).
//!
//! The branch runs when MoveToResource is entered with a tree (resource type 3) that offers no
//! standing point. Its forest is the tree tile's forest path area (`GetLinkedAreaIdAtPoint`
//! 006129b1: `FindLinkedAreaContainingPoint` 00425cc3's record `+0x82`), and only a forest of
//! more than one tile (the area's point count, `+0x1c`) is searched. The line starts at the
//! citizen's owner's last drop site taking wood (type 1 or 3, `BuildingAcceptsResource`
//! 005e911a; `IsDropSiteClass_00404aee`) among the units within the citizen's line of sight of
//! the tree's tile (`FUN_00636262`, visited last to first), or at the citizen's own tile, and
//! ends on the tree's tile (`TraceTilesAlongLine_004ea51e`). On its tiles in order, the first
//! tree the citizen may gather (`CanGatherTarget` 00616255), with a free tile beside it
//! (`HasFreeApproachPoint_005ffe43`) and on a tile of the same forest becomes the gather goal's
//! resource (`EEUGGather::SetResource` 0061133c). Whether one is found or not, no worker place
//! is taken.
//!
//! **The forests** **[sure as read]**: the path areas of kind 4 and their `EEAIForest`
//! records (`crate::forest_areas`): made with the path areas, they keep their tiles until the
//! trees on them are used up, so a forest stays one even where its middle has been cut.

use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// Resource type 3, wood.
const WOOD: i32 = 3;
/// Resource type 1: a drop site taking every type.
const EVERY_TYPE: i32 = 1;
/// The most tiles a traced line lists: one a unit step along the diagonal of the largest map
/// (725), its end, and slack.
pub(crate) const LINE_TILES_MAX: usize = 1024;

const _: () = assert!(LINE_TILES_MAX > (crate::map::SIDE_MAX * 3 / 2 + 2) as usize);

/// The tiles on the line from `from` to `to` as `TraceTilesAlongLine_004ea51e` lists them into
/// `tiles`; returns how many. A `GE3DLine` from the first tile's corner, its direction the
/// difference normalized (`GEVector::Normalize`) times the step 1, is walked one unit at a time
/// from 0 while below the parameter where it reaches the last tile's x (`SolveForX`: the
/// difference over the direction's x, unless that is 0, then `SolveForY`). Each point's tile
/// (`_ftol` of each coordinate) is listed when it differs from the one before (the first
/// always), and the last tile is listed at the end whatever came before. A line of one tile
/// lists only it.
pub(crate) fn trace_tiles(
    from: (u32, u32),
    to: (u32, u32),
    tiles: &mut [(u32, u32); LINE_TILES_MAX],
) -> usize {
    assert!(from.0 < crate::map::SIDE_MAX && from.1 < crate::map::SIDE_MAX, "on a map");
    assert!(to.0 < crate::map::SIDE_MAX && to.1 < crate::map::SIDE_MAX, "on a map");
    #[allow(clippy::cast_precision_loss, reason = "tiles under 512 are exact")]
    let corner = |(x, y): (u32, u32)| (x as f32, y as f32);
    let ((sx, sy), (ex, ey)) = (corner(from), corner(to));
    let mut count = 0usize;
    if from != to {
        let delta = ((X87::load(ex) - sx).store(), (X87::load(ey) - sy).store());
        let (ux, uy) = crate::turrets::normalized(delta.0, delta.1);
        let line = crate::physical::Line { start: [sx, sy, 0.0], direction: [ux, uy, 0.0] };
        let end = if ux != 0.0 {
            ((X87::load(ex) - sx) / ux).store()
        } else {
            ((X87::load(ey) - sy) / uy).store()
        };
        let (mut step, mut previous) = (0.0f32, (0i32, 0i32));
        for _ in 0..LINE_TILES_MAX - 1 {
            if step >= end {
                break;
            }
            let point = line.point_at(step);
            let tile = (X87::load(point[0]).truncate(), X87::load(point[1]).truncate());
            if tile != previous || count == 0 {
                let x = u32::try_from(tile.0).expect("a point between two tiles of the map");
                let y = u32::try_from(tile.1).expect("a point between two tiles of the map");
                tiles[count] = (x, y);
                count += 1;
            }
            previous = tile;
            step = (X87::load(step) + 1.0).store();
        }
    }
    tiles[count] = to;
    count += 1;
    assert!(count <= LINE_TILES_MAX, "the buffer bounds the line");
    assert_eq!(tiles[count - 1], to, "the line ends on its last tile");
    count
}

impl World<'_> {
    /// The blocked tree's search for citizen `index`, whose gather goal names `tree`: the tree
    /// it takes instead, or `None` when it keeps its own (see the module's notes).
    pub(super) fn retarget_blocked_tree(&mut self, index: u32, tree: &Unit) -> Option<u32> {
        let citizen = self.units()[crate::map::index(index)];
        self.ensure_sub_sectors();
        let own = tree.tile();
        let forest = self.forest_at(own)?;
        if self.forests().get(forest).map_or(0, |f| f.tiles) <= 1 {
            return None;
        }
        let from =
            self.wood_drop_site(&citizen, own).map_or(citizen.tile(), |site| self.anchor(&site));
        if from == own {
            return None;
        }
        let mut line = [(0u32, 0u32); LINE_TILES_MAX];
        let count = trace_tiles(from, own, &mut line);
        for &tile in &line[..count] {
            if tile.0 >= self.map().side() || tile.1 >= self.map().side() {
                continue;
            }
            let mut slots = [0u32; crate::lookup::NEAR_MAX];
            let found = self.trees_to_take(&citizen, tile, &mut slots);
            for &slot in &slots[..found] {
                if self.forest_at(tile) == Some(forest) {
                    // The tree itself may come back: the entry asked for a standing point
                    // (`FUN_0063286b`), the line asks for a free tile (`FUN_005ffe43`).
                    let id = self.units()[crate::map::index(slot)].id;
                    assert!(self.unit(id).is_some(), "a tree on the map");
                    return Some(id);
                }
            }
        }
        assert!(count >= 1, "the line holds the tree's tile");
        None
    }

    /// The trees on `tile` the citizen may gather with a free tile beside them, newest first
    /// as the tile's object list holds them (the classes' adds push at the head, the tile's
    /// slot 6 00516bc1), written to `slots`; how many. The later slot stands for the newer:
    /// a tree never moves, so it is listed once, when it is placed, and placements are made in
    /// the order the units were made (`FlushQueuedPlacements` 0053b8ac runs
    /// `RelistUnitsAfterRestore_005313d6` over the world's queue in order, a file's units and a
    /// tick's alike; `notes/movement.md` 3.2), while the port's units take their slots in that
    /// order and never reuse one ([`World::spawn`]).
    fn trees_to_take(
        &self,
        citizen: &Unit,
        tile: (u32, u32),
        slots: &mut [u32; crate::lookup::NEAR_MAX],
    ) -> usize {
        #[allow(clippy::cast_precision_loss, reason = "tiles under 512 are exact")]
        let centre = (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
        let rectangle = crate::lookup::around(centre, 1.0);
        let mut near = [0u32; crate::lookup::NEAR_MAX];
        let all = self.unit_count;
        let count = self.near((rectangle, rectangle), &mut near, |_, _| true);
        let mut taken = 0;
        // A crowd too large for the grid's buffer: the whole table, as the grid would give it.
        let mut visit = |slot: u32| {
            let candidate = self.units()[crate::map::index(slot)];
            let takes = self.tree_on(&candidate, tile)
                && self.gatherable(citizen, &candidate)
                && self.approachable(citizen, &candidate);
            if takes {
                crate::room::push("trees on a tile", slots, &mut taken, slot);
            }
        };
        match count {
            Some(count) => near[..count].iter().rev().for_each(|slot| visit(*slot)),
            None => (0..all).rev().for_each(visit),
        }
        assert!(taken <= slots.len(), "the buffer bounds the trees");
        taken
    }

    /// Whether a tree stands on `tile`, listed there as the tile's objects list it: a unit whose
    /// own resource type (`+0x38`, 006106f9) is 3 and whose footprint covers the tile, on the map.
    fn tree_on(&self, unit: &Unit, (x, y): (u32, u32)) -> bool {
        if unit.listed == 0 || unit.deleted || self.resource_type_of(unit) != WOOD {
            return false;
        }
        let ((cx, cy), size) = self.footprint(unit);
        let (x, y) = (i64::from(x), i64::from(y));
        let (cx, cy, size) = (i64::from(cx), i64::from(cy), i64::from(size));
        let covers = (cx..cx + size).contains(&x) && (cy..cy + size).contains(&y);
        assert!(size >= 1, "a footprint");
        covers
    }

    /// The citizen's owner's drop site taking wood that the woodcutter walks from: the units
    /// whose footprint corner lies within its line of sight (rounded to nearest) of the tree's
    /// tile, `tile − r ..= tile + r − 1` each way (`FUN_00636262` with a whole-tile point),
    /// visited last to first; the first of its owner, of a drop site's class (`IsDropSiteClass`
    /// 00404aee), whose own resource type (`+0x38`, `BuildingAcceptsResource` 005e911a) is 1 or 3
    /// (00610858..00610878). Its life is not asked: a building destroyed starts the line until it
    /// is deleted, and so does one replaced this tick (a Settlement filled up, a Granary's tech),
    /// in the region's cells until the tick's end while the new one is in none
    /// ([`World::replaced_still_filed`]). A drop site is wider than a tile, so with one replaced
    /// there the search's list is in the order of the units' ids (00411bd1).
    fn wood_drop_site(&self, citizen: &Unit, (x, y): (u32, u32)) -> Option<Unit> {
        let sight = self.kind(citizen.owner, citizen.class).line_of_sight;
        #[allow(clippy::cast_precision_loss, reason = "tiles under 512 are exact")]
        let point = (x as f32, y as f32);
        let mut listed = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_around_point(point, sight, &mut listed);
        let mut near = listed[..count].iter().rev().map(|at| &self.units()[crate::map::index(*at)]);
        let takes = |other: &Unit| {
            let takes = matches!(self.resource_type_of(other), EVERY_TYPE | WOOD);
            !other.held && other.owner == citizen.owner && self.drop_site_class(other) && takes
        };
        let corners = crate::regions::around_point_tiles(point, sight);
        let within = |(x, y): (i32, i32)| {
            corners.is_some_and(|(low, high)| {
                (low.0..=high.0).contains(&x) && (low.1..=high.1).contains(&y)
            })
        };
        let replaced = self
            .replaced_still_filed()
            .filter(|(old, anchor, _)| within(*anchor) && takes(old))
            .max_by_key(|(old, ..)| old.id);
        let Some((old, ..)) = replaced else { return near.find(|other| takes(other)).copied() };
        let last = near.filter(|other| takes(other)).max_by_key(|other| other.id);
        let site = last.filter(|other| other.id > old.id).copied().unwrap_or(old);
        assert_eq!(site.owner, citizen.owner, "the citizen's owner's");
        Some(site)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::cast_possible_truncation, reason = "test counts and seeds are small")]
    use super::*;
    use crate::behavior::{Goal, Mode, Target};
    use crate::world::tests::Fixture;

    fn line(from: (u32, u32), to: (u32, u32)) -> ([(u32, u32); LINE_TILES_MAX], usize) {
        let mut tiles = [(0, 0); LINE_TILES_MAX];
        let count = trace_tiles(from, to, &mut tiles);
        (tiles, count)
    }

    /// `TraceTilesAlongLine_004ea51e`: a level line lists each tile it crosses then its end; a
    /// diagonal one, walked a unit at a time from the first tile's corner, lists the tiles its
    /// points truncate to, each once, and the end; a line of one tile lists it alone.
    #[test]
    fn a_traced_line_lists_the_tiles_of_its_unit_steps_and_its_end() {
        let (tiles, count) = line((2, 5), (6, 5));
        assert_eq!(&tiles[..count], &[(2, 5), (3, 5), (4, 5), (5, 5), (6, 5)]);
        let (tiles, count) = line((6, 5), (2, 5));
        assert_eq!(&tiles[..count], &[(6, 5), (5, 5), (4, 5), (3, 5), (2, 5)], "the other way");
        let (tiles, count) = line((0, 0), (3, 3));
        // Steps 0 to 4 at 0.7071 a unit: 0, 0.71, 1.41, 2.12, 2.83.
        assert_eq!(&tiles[..count], &[(0, 0), (1, 1), (2, 2), (3, 3)]);
        let (tiles, count) = line((4, 4), (4, 4));
        assert_eq!(&tiles[..count], &[(4, 4)]);
    }

    /// A 32-tile world with a 3 × 3 wood round (10, 10) whose middle tree has no free side
    /// tile, a citizen east of it with sight 6 that sees the whole map, and a second wood
    /// tree two tiles east of the block, apart from it. Returns the world's ids: the citizen,
    /// the blocked tree, the eastern edge tree (11, 10) and the lone tree (13, 10).
    fn wood(fixture: &mut Fixture) -> World<'_> {
        *fixture = Fixture::sized(16);
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].blocks = true;
        fixture.classes[2].line_of_sight = 6.0;
        fixture.classes[4].unit_class = 2;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[4];
        fixture.world(1)
    }

    fn plant(world: &mut World<'_>) -> (u32, u32, u32, u32) {
        world.set_sees_all(1, true);
        world.set_war(1, 0, true);
        let mut ids = [0u32; 9];
        for (at, id) in ids.iter_mut().enumerate() {
            let (dx, dy) = (u32::try_from(at % 3).unwrap(), u32::try_from(at / 3).unwrap());
            #[allow(clippy::cast_precision_loss, reason = "small tiles")]
            let (x, y) = ((9 + dx) as f32 + 0.5, (9 + dy) as f32 + 0.5);
            *id = world.spawn(0, 3, x, y, None).unwrap();
        }
        let lone = world.spawn(0, 3, 13.5, 10.5, None).unwrap();
        let citizen = world.spawn(1, 2, 15.5, 10.5, None).unwrap();
        world.build_sub_sectors();
        (citizen, ids[4], ids[5], lone)
    }

    /// Gathering the blocked middle tree, the citizen walks the line from its own tile (no drop
    /// site): the lone tree at (13, 10) has a free tile but is another forest, so the first tree
    /// of the block's forest on the line, (11, 10), becomes the goal's resource, and no place
    /// is taken. A Town Center of its owner taking wood within its sight of the tree starts
    /// the line instead, at the tile it keeps, its low corner (9, 14): down to the block, the
    /// corner tree (9, 11).
    #[test]
    fn a_blocked_tree_is_passed_on_along_the_line_from_the_drop_site() {
        let mut fixture = Fixture::new();
        let mut world = wood(&mut fixture);
        let (citizen, blocked, east, _) = plant(&mut world);
        let index = world.index_of(citizen).unwrap();
        let tree = *world.unit(blocked).unwrap();
        let unit = *world.unit(citizen).unwrap();
        assert!(!world.approachable(&unit, &tree), "the middle tree is walled in");
        let target = Target::Gather { resource: Some(blocked), storage: None, mode: Mode::Waiting };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        world.head_to_resource(index);
        let after = *world.unit(citizen).unwrap();
        let resource = Target::Gather { resource: Some(east), storage: None, mode: Mode::Resource };
        assert_eq!(after.goal.target, resource, "the block's edge tree on the line");
        assert_eq!(after.place, None, "no place taken");
        let site = world.spawn(1, 4, 10.5, 15.5, None).unwrap();
        world.unit_mut(index).goal.target = target;
        world.head_to_resource(index);
        assert_eq!(world.anchor(world.unit(site).unwrap()), (9, 14), "the tile it keeps");
        let corner = world.units().iter().find(|u| u.tile() == (9, 11)).unwrap().id;
        let after = *world.unit(citizen).unwrap();
        let Target::Gather { resource, .. } = after.goal.target else { panic!("a gather goal") };
        assert_eq!(resource, Some(corner), "from the Town Center at {site}");
    }

    /// A forest is the trees joined side by side or corner to corner on land: the block's
    /// middle tile shares its corners' forest, of nine tiles, and not the lone tree's, of one.
    #[test]
    fn a_forest_joins_its_trees_by_sides_and_corners() {
        let mut fixture = Fixture::new();
        let mut world = wood(&mut fixture);
        plant(&mut world);
        let block = world.forest_at((10, 10)).unwrap();
        assert_eq!(world.forests().get(block).unwrap().tiles, 9);
        assert_eq!(world.forest_at((9, 9)), Some(block), "a corner");
        assert_eq!(world.forest_at((11, 11)), Some(block), "a corner");
        let lone = world.forest_at((13, 10)).unwrap();
        assert_ne!(lone, block, "apart");
        assert_eq!(world.forests().get(lone).unwrap().tiles, 1, "a lone tree");
        assert_eq!(world.forest_at((12, 10)), None, "no tree there");
    }

    /// A vertical line, the one with no x to solve for, steps down the column (`SolveForY`).
    #[test]
    fn a_vertical_line_is_walked_by_its_y() {
        let (tiles, count) = line((2, 1), (2, 4));
        assert_eq!(&tiles[..count], &[(2, 1), (2, 2), (2, 3), (2, 4)]);
        let (tiles, count) = line((2, 4), (2, 1));
        assert_eq!(&tiles[..count], &[(2, 4), (2, 3), (2, 2), (2, 1)], "upward");
    }

    /// Any line over a 64-tile map, seeded: it starts on its first tile and ends on its last,
    /// no tile but the last repeats the one before it, every tile lies on the map's bounding
    /// box of the two ends, each axis moves toward the end and never back, a unit step moves
    /// a tile at most one each way (but for the jump to the end), and the line is bounded by
    /// the walk's length.
    #[test]
    fn a_traced_line_is_monotone_and_bounded() {
        let mut rng = crate::seeded::Seeded::new(3);
        for _ in 0..500 {
            let from = (rng.below(64), rng.below(64));
            let to = (rng.below(64), rng.below(64));
            let (tiles, count) = line(from, to);
            let tiles = &tiles[..count];
            assert_eq!(tiles[0], from, "{from:?} to {to:?}");
            assert_eq!(tiles[count - 1], to, "{from:?} to {to:?}");
            let (low, high) =
                ((from.0.min(to.0), from.1.min(to.1)), (from.0.max(to.0), from.1.max(to.1)));
            let far = from.0.abs_diff(to.0).max(from.1.abs_diff(to.1));
            let long = from.0.abs_diff(to.0) + from.1.abs_diff(to.1);
            assert!(count as u32 <= long + 2, "{from:?} to {to:?}: {count} tiles");
            for pair in tiles.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                assert!(a != b || b == to, "a tile once: {a:?}");
                for (one, two, start, end) in [(a.0, b.0, from.0, to.0), (a.1, b.1, from.1, to.1)] {
                    assert!(if start <= end { two >= one } else { two <= one }, "{from:?}");
                }
                assert!(a.0.abs_diff(b.0) <= 2 && a.1.abs_diff(b.1) <= 2, "{a:?} to {b:?}: {far}");
            }
            assert!(
                tiles
                    .iter()
                    .all(|t| (low.0..=high.0).contains(&t.0) && (low.1..=high.1).contains(&t.1))
            );
        }
    }

    /// The line's drop site is the last of the region search's order round the tree: Town Centers
    /// are wider than a tile, so the search lists them by unit id (00411bd1) and the last is the
    /// last made.
    #[test]
    fn the_wood_drop_site_is_the_search_s_last() {
        let mut fixture = Fixture::new();
        let mut world = wood(&mut fixture);
        let (citizen, ..) = plant(&mut world);
        world.spawn(1, 4, 13.5, 13.5, None).unwrap();
        let last = world.spawn(1, 4, 10.5, 14.5, None).unwrap();
        let citizen = *world.unit(citizen).unwrap();
        let site = world.wood_drop_site(&citizen, (10, 10)).unwrap();
        assert_eq!(site.id, last);
    }

    /// A drop site destroyed still starts the line while its body stands, for the entry asks its
    /// owner, class and type alone (00610858..00610878; mixed game 1119, tick 24,280), and no
    /// longer once it is deleted.
    #[test]
    fn a_destroyed_drop_site_starts_the_line_until_it_is_deleted() {
        let mut fixture = Fixture::new();
        let mut world = wood(&mut fixture);
        let (citizen, ..) = plant(&mut world);
        let id = world.spawn(1, 4, 10.5, 14.5, None).unwrap();
        let citizen = *world.unit(citizen).unwrap();
        let slot = world.index_of(id).unwrap();
        world.unit_mut(slot).hit_points = 0;
        world.kill(slot);
        assert!(!world.unit(id).is_some_and(|u| u.alive), "destroyed");
        let site = world.wood_drop_site(&citizen, (10, 10));
        assert_eq!(site.map(|s| s.id), Some(id), "its body stands");
        for _ in 0..2000 {
            world.step();
        }
        assert!(world.wood_drop_site(&citizen, (10, 10)).is_none(), "deleted");
    }

    /// A drop site replaced this tick starts the line until the tick's end, when the new one
    /// takes its place in the region's cells: the entry asks no hit points (00610858..00610878),
    /// and the old one is there, killed, until `DeleteQueuedUnits` (0055f947).
    #[test]
    fn a_drop_site_replaced_this_tick_still_starts_the_line() {
        let mut fixture = Fixture::new();
        let mut world = wood(&mut fixture);
        let (citizen, ..) = plant(&mut world);
        let id = world.spawn(1, 4, 10.5, 14.5, None).unwrap();
        let citizen = *world.unit(citizen).unwrap();
        world.added.ticking = true;
        world.convert_units(1, 4, 5);
        assert!(world.index_of(id).is_none(), "rebuilt under a new id");
        let site = world.wood_drop_site(&citizen, (10, 10)).expect("the old one, still there");
        assert_eq!((site.id, site.class, site.alive), (id, 4, false));
        world.flush_additions();
        world.added.ticking = false;
        let site = world.wood_drop_site(&citizen, (10, 10)).expect("the new one");
        assert!(site.class == 5 && site.alive && site.id != id, "listed at the tick's end");
    }
}

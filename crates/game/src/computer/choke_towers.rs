//! The tower search's fourth pass, over the base continent's choke points (`FindTowerSite`
//! 00466ed4, disassembled at 004675fb..00467964; `notes/computer_players.md` 3.3.12).
//!
//! When the earlier passes found nothing **[sure, disassembled]**:
//!
//! - The continent at the base (`FUN_0041c537` on the build manager's `+0x12c`, `+0x130`) lists
//!   its choke points (`FUN_00425834` with its id `+0xda` and 1: the continent's `+0x7c` ids
//!   from the last, each through the manager's table `+0xa0`, one the pruning took out passed
//!   over), so the live ones of the continent, the highest id first.
//! - They are sorted (`StdSort_Stride4_0046988a` with `FUN_00465082`, the base in ECX) by the
//!   squared distance (`IntPointSquaredDistance` 00409914, an `int`, `setl`) from the base to
//!   each one's hull centroid (`+0x44`).
//! - For each in that order: unless one of the player's towns (`player+0x7cc`, counted by
//!   `FUN_0040dcce`; none skips every choke point) has its centroid (`town+0x44`) at a squared
//!   distance under 50 (`cmp eax, 0x32; setl`) from the choke point's, it is passed over.
//! - Its box (`+0x34..+0x40`: y high, x low, x high, y low) is grown (`FUN_0041da0d` with 1) by
//!   `round(2 × range)` (`+0x9c` of the player's kind of the type, `fadd st, st`, stored as
//!   `f32`, `fistp`), its low sides held at 0; the units of the map's region cells over it
//!   (`FUN_0046996e`, the `+0x181724` table) whose tile (`+0x1c`, `+0x20`) lies in the grown box
//!   are listed, and one with hit points (`+0x3c` above 0) of the type's object (`+0x2c →
//!   +0x4b8`), whoever owns it, passes the choke point over. ORIGINAL BUG: the list (`ebp−0xbc`)
//!   is never emptied between choke points, `FUN_0046996e` only adds to it, so the unit that
//!   guards one stays on it and guards every later one near a town: the pass finds nothing more
//!   (seen in NeoEE: mixed game 1106, tick 3341).
//! - Otherwise its points (`U2DSparseArrayPointContainer::BuildPointList` on `+4` with step 1:
//!   x from the greatest down, each column's y upward) are sorted (`StdSort_Stride8_0046935a`)
//!   by squared distance from the base, and the first whose square of the type's size passes
//!   `CanPlaceBuildingOnRect` (0062e940, last argument 0) is the site.
//!
//! The choke points are `crate::choke_points`'s; a choke point's points are the tiles that
//! carry its id (`Tile::choke`), which stand for its point set. The towns are
//! `computer::towns`'. A choke point of more than [`POINTS_MAX`] tiles is passed over **[port
//! bound]**: the narrow strips the analysis finds are far smaller.

use super::Computer;
use super::towns::{TOWNS_MAX, Town};
use crate::choke_points::CHOKE_POINTS_MAX;
use crate::world::World;
use rts_engine::points::squared;

/// The squared distance under which a town is near a choke point (`0x32`).
const TOWN_SQUARED_MAX: i64 = 50;

impl super::Computers<'_> {
    /// The fourth pass of `FindTowerSite` (00466ed4) for a `class` building (see the module's
    /// notes): `None` when no choke point near a town is free of the type and has room.
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    pub(super) fn choke_tower_site(
        computer: &Computer,
        world: &World<'_>,
        class: u16,
    ) -> Option<(u16, u16)> {
        let player = computer.player;
        let side = world.map().side();
        let base = computer.base;
        if base.0 >= side || base.1 >= side {
            return None;
        }
        let continent = world.area_at(base);
        let base = (i32::try_from(base.0).ok()?, i32::try_from(base.1).ok()?);
        let mut listed = [(0u16, (0i32, 0i32)); CHOKE_POINTS_MAX];
        let mut count = 0usize;
        for id in (1..=world.choke_points().count()).rev() {
            let live = world.choke_points().get(id).is_some_and(|c| c.area == continent);
            if let Some(centroid) = world.choke_point_centroid(id).filter(|_| live) {
                listed[count] = (id, centroid);
                count += 1;
            }
        }
        if count == 0 || continent == 0 {
            return None;
        }
        crate::stl_sort::sort(&mut listed[..count], &|a, b| {
            distance(base, a.1) < distance(base, b.1)
        });
        let mut towns = [Town::default(); TOWNS_MAX];
        let mut points = [(0i32, 0i32); super::towns::POINTS_MAX];
        let town_count = super::towns::towns_with_points(world, player, &mut towns, &mut points);
        let mut centroids = [(0i32, 0i32); TOWNS_MAX];
        for (at, town) in towns[..town_count].iter().enumerate() {
            centroids[at] = super::towns::hull(town, &points).centroid();
        }
        let size = world.rules.classes.get(usize::from(class))?.tile_size.clamp(1, 16);
        let grow = grown_reach(world.kind(player, class).range);
        for &(id, centroid) in &listed[..count] {
            let near = centroids[..town_count]
                .iter()
                .any(|town| distance(*town, centroid) < TOWN_SQUARED_MAX);
            if !near {
                continue;
            }
            // ORIGINAL BUG: the units found stay listed for the choke points after this one.
            if guarded(world, id, class, grow) {
                return None;
            }
            if let Some(site) = choke_site(world, (player, class), id, (base, size)) {
                return Some(site);
            }
        }
        assert!(count <= CHOKE_POINTS_MAX, "each choke point once");
        assert!(town_count <= TOWNS_MAX, "a bounded town list");
        None
    }
}

/// `IntPointSquaredDistance` (00409914): an `int`, as the comparisons read it.
fn distance(a: (i32, i32), b: (i32, i32)) -> i64 {
    let squared = squared(a, b);
    assert!(squared >= 0, "a square");
    assert!(squared > 0 || a == b, "zero only at the point");
    i64::from(i32::try_from(squared).unwrap_or(i32::MAX))
}

/// `round(2 × range)`: the sum stored as `f32`, then `fistp` (to nearest, ties to even).
fn grown_reach(range: f32) -> i32 {
    let doubled = range + range;
    let reach = crate::scalar::round_ties_even(doubled);
    assert!(doubled.is_finite() || reach == 0, "a finite range");
    assert!(reach >= 0 || range < 0.0, "a range grows the box");
    reach
}

/// Whether a unit with hit points of `class`, whoever owns it, stands with its tile in choke
/// point `id`'s box grown by `grow` (`FUN_0041da0d`, `FUN_0046996e`). The walk is over the region
/// cells' lists, so one laid in this tick is not met until its end (`World::place_queued_units`).
fn guarded(world: &World<'_>, id: u16, class: u16, grow: i32) -> bool {
    let Some(record) = world.choke_points().get(id) else { return false };
    let [x_low, y_low, x_high, y_high] = record.bounds.map(i32::from);
    // `FUN_0041da0d` with 1: a low side under 1 is held at 0.
    let held = |low: i32| if low - grow < 1 { 0 } else { low - grow };
    let (x_low, y_low, x_high, y_high) = (held(x_low), held(y_low), x_high + grow, y_high + grow);
    let guarded = world.kept_units().any(|(_, unit)| {
        if unit.class != class || unit.hit_points < 1 || unit.regioned == 0 {
            return false;
        }
        let tile = super::centers::object_tile(world, unit);
        (x_low..=x_high).contains(&tile.0) && (y_low..=y_high).contains(&tile.1)
    });
    assert!(x_low >= 0 && y_low >= 0, "the low sides held at 0");
    assert!(x_low <= x_high && y_low <= y_high, "a box");
    guarded
}

/// Choke point `id`'s points (`BuildPointList`: x from the greatest down, each column's y
/// upward) sorted nearest `base` first, the first whose `size` square `CanPlaceBuildingOnRect`
/// passes.
fn choke_site(
    world: &World<'_>,
    (player, class): (u8, u16),
    id: u16,
    (base, size): ((i32, i32), u32),
) -> Option<(u16, u16)> {
    let record = *world.choke_points().get(id)?;
    let mut tiles = crate::unload_approach::Tiles::new();
    let [x_low, y_low, x_high, y_high] = record.bounds.map(u32::from);
    let mut count = 0usize;
    for x in (x_low..=x_high).rev() {
        for y in y_low..=y_high {
            if world.map().choke(x, y) == id {
                let tile = (i32::try_from(x).ok()?, i32::try_from(y).ok()?);
                crate::room::push("tiles of a choke point", &mut tiles.tiles, &mut count, tile);
            }
        }
    }
    crate::stl_sort::sort(&mut tiles.tiles[..count], &|a, b| {
        distance(base, *a) < distance(base, *b)
    });
    let fits = tiles.tiles[..count].iter().find(|&&(x, y)| {
        let corner = (u32::try_from(x).unwrap_or(u32::MAX), u32::try_from(y).unwrap_or(u32::MAX));
        super::tower_sites::rect_placeable(world, (player, class), corner, size)
    });
    assert!(u32::try_from(count) == Ok(record.tiles), "every tile of the choke point listed");
    assert!(size >= 1, "a footprint");
    fits.map(|&(x, y)| (u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0)))
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, reason = "small test tiles")]
mod tests {
    extern crate std;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    const TOWN_CENTER: u16 = 0x23;
    const TOWER: u16 = 0x2f;
    const ROSTER: Roster = Roster {
        citizen: 2,
        town_center: TOWN_CENTER,
        house: None,
        barracks: None,
        soldiers: [None; 4],
    };

    /// The fourth pass (004675fb..00467964): two forests three columns apart make a choke point
    /// of the gap (`crate::choke_points`); with player 1's Town Center just below it, the
    /// Tower goes on the gap's tile nearest the base. Another player's Tower within twice the
    /// range of the gap's box passes the choke point over, whoever owns it; a player with no
    /// town near the gap gets nothing, and so does one whose base lies on no continent's
    /// choke point.
    #[test]
    fn a_tower_guards_the_choke_point_near_a_town() {
        let mut fixture = Fixture::sized(16);
        fixture.players = 4;
        fixture.classes.resize(0x30, crate::classes::Class::default());
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].resource_type = 3;
        fixture.classes[3].blocks = true;
        fixture.classes[3].resource_amount = 5;
        let hall = fixture.classes[4];
        fixture.classes[usize::from(TOWN_CENTER)] = hall;
        fixture.classes[usize::from(TOWER)] =
            crate::classes::Class { tile_size: 1, range: 4.0, ..hall };
        let mut world = fixture.world(3);
        (1..4).for_each(|p| world.set_sees_all(p, true));
        for x in (12..=14).chain(18..=20) {
            for y in 13..=17 {
                world.spawn(0, 3, x as f32 + 0.5, y as f32 + 0.5, None).unwrap();
            }
        }
        world.analyze_map();
        world.build_sub_sectors();
        let id = world.choke_point_at((15, 15));
        assert_ne!(id, 0, "the gap is a choke point");
        world.spawn(1, TOWN_CENTER, 16.5, 21.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 0b1110, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.base = (16, 21);
        let side = world.map().side();
        let nearest = (0..side)
            .flat_map(|x| (0..side).map(move |y| (x, y)))
            .filter(|t| world.choke_point_at(*t) == id)
            .min_by_key(|&(x, y)| {
                let (dx, dy) = (i64::from(x) - 16, i64::from(y) - 21);
                (dx * dx + dy * dy, core::cmp::Reverse(x))
            })
            .unwrap();
        let site = Computers::choke_tower_site(&computer, &world, TOWER).expect("the gap");
        let site = (u32::from(site.0), u32::from(site.1));
        assert_eq!(world.choke_point_at(site), id, "on the choke point");
        assert_eq!(site, nearest, "its tile nearest the base");
        let mut other = computers.computer(&world, 2);
        other.base = (16, 21);
        assert_eq!(Computers::choke_tower_site(&other, &world, TOWER), None, "no town near");
        world.added.ticking = true;
        world.spawn(2, TOWER, 8.5, 8.5, None).unwrap();
        let laid = Computers::choke_tower_site(&computer, &world, TOWER);
        assert!(laid.is_some(), "one laid in this tick is in no region's cell yet");
        assert_eq!(world.place_queued_units(), 1);
        world.added.ticking = false;
        let guarded = Computers::choke_tower_site(&computer, &world, TOWER);
        assert_eq!(guarded, None, "a Tower of any player within twice the range");
    }

    /// The units listed about one choke point stay listed for the next (`ebp-0xbc`, emptied only
    /// after the loop, 00467993). Two gaps north and south of player 1's Town Center, a Tower
    /// within twice the range of the north one only: with the base nearer the south gap the
    /// Tower goes there; with it nearer the north one, whose guard is then listed first, the
    /// free south gap is passed over as well.
    #[test]
    fn a_guarded_choke_point_guards_those_after_it() {
        let mut fixture = Fixture::sized(20);
        fixture.players = 4;
        fixture.classes.resize(0x30, crate::classes::Class::default());
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].resource_type = 3;
        fixture.classes[3].blocks = true;
        fixture.classes[3].resource_amount = 5;
        let hall = fixture.classes[4];
        fixture.classes[usize::from(TOWN_CENTER)] = hall;
        fixture.classes[usize::from(TOWER)] =
            crate::classes::Class { tile_size: 1, range: 4.0, ..hall };
        let mut world = fixture.world(3);
        (1..4).for_each(|p| world.set_sees_all(p, true));
        for x in (16..=18).chain(22..=24) {
            for y in (11..=15).chain(23..=27) {
                world.spawn(0, 3, x as f32 + 0.5, y as f32 + 0.5, None).unwrap();
            }
        }
        world.analyze_map();
        world.build_sub_sectors();
        let (north, south) = (world.choke_point_at((20, 13)), world.choke_point_at((20, 25)));
        assert!(north != 0 && south != 0 && north != south, "two choke points");
        world.spawn(1, TOWN_CENTER, 20.5, 19.5, None).unwrap();
        world.spawn(2, TOWER, 20.5, 6.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 0b1110, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let near = [north, south].map(|id| world.choke_point_centroid(id).expect("live"));
        assert!(near.iter().all(|c| super::distance((20, 19), *c) < 40), "both near: {near:?}");
        computer.base = (20, 21);
        let site = Computers::choke_tower_site(&computer, &world, TOWER).expect("the south gap");
        let site = (u32::from(site.0), u32::from(site.1));
        assert_eq!(world.choke_point_at(site), south, "free, and asked first");
        computer.base = (20, 17);
        let after = Computers::choke_tower_site(&computer, &world, TOWER);
        assert_eq!(after, None, "asked after the guarded one");
    }

    /// `round(2 × range)` rounds the doubled `f32` to nearest, ties to even.
    #[test]
    fn the_box_grows_by_the_doubled_range_rounded() {
        assert_eq!([4.0f32, 1.25, 1.75, 0.25, 0.75].map(super::grown_reach), [8, 2, 4, 0, 2]);
    }
}

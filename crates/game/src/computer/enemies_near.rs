//! A sub-group's enemy search (`FindEnemiesNear`, slot 86: land `EECPASGLand` 00448011, sea
//! `EECPASGSea` 0044e959, air `EECPASGAir` 0044281d; read in the decompilation and disassembly,
//! `notes/computer_players.md` 5.2.20), which the scan (`ScanForEnemies` 0045be53) runs after
//! emptying both lists.
//!
//! **The query** (`CollectEnemiesInRect` 0044d85c, the sea's 0044f490 and the air's 0044445c,
//! one body each): the map's region table (`map+0x181724`, `crate::regions`) over the box of
//! the members' tiles (`+0x74..+0x80`, the position's last recompute) grown by the scan radius
//! (`+0x198`, at most 20; `FUN_0041da0d` with its low sides held at 0): cells x outer and y
//! inner, each from its last entry, a unit tested when its anchor tile lies in the box; when a
//! class covering several tiles was taken the list is sorted and made unique
//! (`VectorSortUniqueErase_00411bd1`, by unit id, `regions::sort_by_id`).
//!
//! **The test** (land `IsHostileTargetInRange` 00445c85 through 0044e5bd; sea 00446124 through
//! 0044f654; air 00446026 through 00444803): not the player's own, with hit points
//! (`+0x3c` above 0), not frozen (`+0x33b`); of the task's player (`+0x11c`'s id), or of
//! another player the player is at war with (the scan passes 1 for "any enemy", `+0x14`); of a
//! targetable class (`IsTargetableClass_00631a09`). Buildings (class slot 21) by movement:
//!
//! - land: object 0xf0 or a foundation not begun (unit slot 22) is refused; a wall piece other
//!   than a tower, or a gate, near the land sub-group's point `+0x234` is taken only on its
//!   sub-sector (the flags `+0x15`, `+0x16` set, `+0x17` the point's being on the map and seen);
//! - sea: a foundation not begun goes on, a non-wall building but object 0xf0 goes on, a wall
//!   piece only with `+0x1e1` set (slot 83's, [`super::member_order`]): a tower, or above easy
//!   one on its area record's tile list;
//! - air: a non-wall building or a tower, not object 0xf0, not a foundation not begun.
//!
//! Then a class the editor lets the world place (`class+0x609`: animals, resources) is taken
//! only when its class attacks (`+0x510`) and its order is an attack (`+0x1f0`'s type 2); and
//! the unit must be seen (`IsUnitVisibleToPlayer_00631b64` with whole-map sight), which on hard
//! is skipped for all but a cloaked and hidden unit. Land boarding its transport (`+0x240` 1,
//! the transport's request filled) then measures the two sub-groups' positions (slot 28,
//! `SquaredDistanceToSubGroup` 0045b7bc) and, within ten tiles, keeps only a unit at 15% of its
//! hit points or less. Land alone then, in mode 3 with a target
//! unit (`+0x118`, the wonder tasks), keeps only what [`wonder_task_keeps`] says: the target, and
//! about a wonder its player's friends and what stands within 6 tiles of it.
//!
//! **The lists** (`NewEnemyEntry` 0045b4a7 per unit, from the query's last): land and sea put a
//! wall piece that is not a tower (`class+0x612`, `+0x61e` clear) in the second list (`+0x40`),
//! and anything else in the first (`+0x30`), and also in the second when a tower, a gate (unit
//! class 0x19) or a wonder; land in state 2002 also lists such a wall piece in the first when
//! within 3 tiles of `+0x234` or on its sub-sector. The air puts every unit in the first.
//!
//! Two sub-classes search for themselves, one body each with every hit in the first list alone,
//! as the air's: the helicopters (`EECPASGHelicopter` 004465f4, its test 004463a6: the air's
//! buildings, then the mode 3 part without the 6 tiles) and the submarines
//! (`EECPASGSubmarine` 00450ad1, 004462ad: a building, walls too, only with `+0x1e4`, when a
//! member damages the buildings' family; not a foundation not begun nor object 0xf0).
//!
//! The land's point is the breach point (`super::breach`, kept until state 2003's entry clears
//! it); with it on the map and seen, a wall piece farther than the square root of 8 (a gate, of
//! 9) from it is taken only on its sub-sector (`GetTileSubsectorId_0042c557` of the point,
//! `GetUnitTileSubsectorId_0044650d` of the unit, compared as shorts).
//!
//! Stand-ins, each marked: a search hands back at most [`crate::regions::FOUND_MAX`] units, all
//! of which a list holds ([`super::groups::ENEMIES_MAX`]). One that fills it may have stopped
//! short, and stops the game **[port]**.

use super::intelligence::{AIR, LAND, SEA};
use crate::units::Unit;
use crate::world::World;

/// The scan radius's cap in tiles (`0x13 < r` gives 0x14).
pub const RADIUS_MAX: i32 = 20;
/// The object the building branches refuse (`class+0x4b8` 0xf0).
const REFUSED_OBJECT: u16 = 0xf0;
/// The gates' unit class (`+0x4b4` 0x19).
const GATE_CLASS: i32 = 0x19;
/// The wonder task's mode (`+0x128` 3), and how near the target, squared, another wonder is
/// taken (`DAT_0082599c`, 36.0).
const WONDER_MODE: u8 = 3;
const WONDER_NEAR_SQUARED: f64 = 36.0;

const _: () = assert!(RADIUS_MAX == 0x14, "the cap");

/// Which of slot 86's bodies searches: the movement type's own (land 00448011, sea 0044e959, air
/// 0044281d), the helicopters' (004465f4) or the submarines' (00450ad1) with their flag
/// `+0x1e4`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Search {
    Movement,
    Helicopter,
    Submarine { buildings: bool },
}

/// What one search asks: the sub-group's player, the task's player, its movement type, the
/// difficulty (hard skips the sight test), and its task's mode and target unit.
#[derive(Clone, Copy, Debug)]
pub struct Query {
    pub player: u8,
    pub enemy: u8,
    pub type_: usize,
    pub search: Search,
    pub hard: bool,
    pub mode: u8,
    pub target: Option<u32>,
    /// The sea's flag (`+0x1e1`, slot 83's, [`super::member_order::hits_walls`]) and whether
    /// the difficulty is above easy (`+0xba4`), which its wall test reads.
    pub walls: bool,
    pub above_easy: bool,
    /// The land's breach point (`+0x234`, (0, 0) for none) and whether the sub-group is in
    /// state 2002.
    pub point: (u16, u16),
    pub breaching: bool,
    /// Land boarding its transport ([`Boarding`]), `None` otherwise.
    pub boarding: Option<Boarding>,
}

/// A land sub-group boarding (`+0x240` 1) the transport it names (`+0x23c`) whose request is
/// filled (its slot 4): whether the two stand within ten tiles (slot 28,
/// `SquaredDistanceToSubGroup` 0045b7bc, below 100.0, `DAT_00825238`), each by its position
/// (slot 16, unforced: its arguments are 1 and 0, the force flag the second), which only an
/// enemy reaching that test makes the original ask.
#[derive(Clone, Copy, Debug)]
pub struct Boarding {
    pub near: bool,
}

/// The share of its hit points at or under which an enemy is still listed by a land sub-group
/// boarding near its transport (`DAT_00825504`, 0.15).
const BOARDING_WOUNDED: f32 = 0.15;

/// The land test's view of the breach point (`FindEnemiesNear` 00448011): its sub-sector (0
/// for none or no point), and whether it is on the map and seen (`+0x17`).
#[derive(Clone, Copy, Debug)]
struct Point {
    tile: (u32, u32),
    serial: u16,
    seen: bool,
}

impl Point {
    fn of(world: &World<'_>, query: &Query) -> Point {
        let tile = (u32::from(query.point.0), u32::from(query.point.1));
        let side = world.map().side();
        let set = query.point != (0, 0);
        let on_map = set && tile.0 < side && tile.1 < side;
        let serial = if set && on_map { world.sub_sector_at(tile) } else { 0 };
        let seen = on_map
            && (world.sees_all(query.player)
                || world.map().visibility(u32::from(query.player), tile.0, tile.1) >= 2);
        assert!(!seen || set, "a point to see");
        assert!(serial == 0 || on_map, "a sub-sector on the map");
        Point { tile, serial, seen }
    }

    /// Whether `unit` stands within `reach` squared of the point or on its sub-sector.
    fn near(&self, world: &World<'_>, unit: &Unit, reach: u64) -> bool {
        let (x, y) = world.anchor(unit);
        let side = world.map().side();
        let own = if x < side && y < side { world.sub_sector_at((x, y)) } else { 0 };
        assert!(reach <= 9, "within three tiles");
        self.within(world, unit, reach) || own == self.serial
    }

    /// Whether `unit` stands within `reach` squared of the point.
    fn within(&self, world: &World<'_>, unit: &Unit, reach: u64) -> bool {
        // The object's tile (`+0x1c`, `+0x20`): a footprint's low corner.
        let (x, y) = world.anchor(unit);
        let (dx, dy) = (u64::from(x.abs_diff(self.tile.0)), u64::from(y.abs_diff(self.tile.1)));
        assert!(reach <= 9, "within three tiles");
        dx * dx + dy * dy <= reach
    }
}

/// The two lists one search fills: the first (`+0x30`) and the second (`+0x40`).
pub struct Lists<'l> {
    pub first: &'l mut [u32],
    pub second: &'l mut [u32],
}

/// Runs the search over the members' box `low..=high` grown by `radius` (see the module's
/// notes), filling both lists; returns their counts, and whether an enemy reached the boarding
/// test's distance (so the original recomputed both sub-groups' positions).
pub fn find(
    world: &World<'_>,
    query: Query,
    (low, high, radius): ((u16, u16), (u16, u16), i32),
    lists: Lists<'_>,
) -> (usize, usize, bool) {
    let radius = radius.min(RADIUS_MAX);
    let x = ((i32::from(low.0) - radius).max(0), i32::from(high.0) + radius);
    let y = ((i32::from(low.1) - radius).max(0), i32::from(high.1) + radius);
    let mut found = [0u32; crate::regions::FOUND_MAX];
    let point = if query.type_ == LAND { Some(Point::of(world, &query)) } else { None };
    let measured = core::cell::Cell::new(false);
    let mut accept = |_: u32, unit: &Unit| passes(world, (query, point), unit, &measured);
    let count = world.units_in_box(x, y, &mut accept, &mut found);
    let (mut first, mut second) = (0usize, 0usize);
    let push = |list: &mut [u32], at: &mut usize, id: u32| {
        crate::room::push("enemies near", list, at, id);
    };
    for index in found[..count].iter().rev() {
        let unit = &world.units()[crate::map::index(*index)];
        if query.type_ == AIR || query.search != Search::Movement {
            push(lists.first, &mut first, unit.id);
            continue;
        }
        let wall = super::targeting::wall(world, unit) && !super::targeting::flagged(unit);
        if wall {
            push(lists.second, &mut second, unit.id);
            // Land in 2002 also lists a wall piece within three tiles of the point or on its
            // sub-sector in the first.
            if query.breaching && point.is_some_and(|p| p.near(world, unit, 9)) {
                push(lists.first, &mut first, unit.id);
            }
            continue;
        }
        push(lists.first, &mut first, unit.id);
        let gate = world.class_of(unit).unit_class == GATE_CLASS;
        if super::targeting::flagged(unit) || gate || world.is_wonder(unit) {
            push(lists.second, &mut second, unit.id);
        }
    }
    assert!(first <= lists.first.len() && second <= lists.second.len(), "bounded lists");
    assert!(radius <= RADIUS_MAX, "the cap");
    assert!(!measured.get() || query.boarding.is_some(), "only boarding measures");
    (first, second, measured.get())
}

/// The search's test for `unit` (see the module's notes). `measured` records that the boarding
/// test asked for the distance.
fn passes(
    world: &World<'_>,
    (query, point): (Query, Option<Point>),
    unit: &Unit,
    measured: &core::cell::Cell<bool>,
) -> bool {
    if unit.owner == query.player || unit.hit_points < 1 || unit.frozen {
        return false;
    }
    if unit.owner != query.enemy && !world.at_war(query.player, unit.owner) {
        return false;
    }
    let class = world.class_of(unit);
    if !crate::struck::targetable(class.unit_class, unit.class) {
        return false;
    }
    if crate::units::is_building(class) && !building_passes(world, (query, point), unit) {
        return false;
    }
    // The head goal (`+0x1f0`, type 2): an animal on an auto waypoint toward its prey attacks
    // nobody yet.
    let attacking = matches!(unit.goal.target, crate::behavior::Target::Unit { .. })
        && unit.chain.head(&unit.goal).is_none();
    if class.world_placeable && !(class.attack != 0.0 && attacking) {
        return false;
    }
    let cloaked_hidden = unit.cloaked && unit.hidden;
    let seen = (query.hard && !cloaked_hidden)
        || crate::triggers::conditions::visible_to(world, unit, query.player, true);
    if !seen {
        return false;
    }
    // Land boarding near its transport takes only an enemy at 15% of its hit points or less
    // (00445c85).
    if let Some(Boarding { near }) = query.boarding {
        measured.set(true);
        if near {
            let maximum = world.class_of(unit).hit_points;
            // `fild`, `fidiv` of the counts, compared unrounded with the constant.
            let share = f64::from(unit.hit_points) / f64::from(maximum);
            // An unordered share (no maximum) is refused, as the `fcomp` falls through.
            let wounded = share.partial_cmp(&f64::from(BOARDING_WOUNDED));
            if !matches!(wounded, Some(core::cmp::Ordering::Less | core::cmp::Ordering::Equal)) {
                return false;
            }
        }
    }
    let asks = match query.search {
        Search::Movement => query.type_ == LAND,
        Search::Helicopter => true,
        Search::Submarine { .. } => false,
    };
    let kept = !asks || wonder_task_keeps(world, (query, point), unit);
    assert!(unit.owner != query.player, "never the player's own");
    assert!(!kept || unit.hit_points > 0, "a living unit");
    kept
}

/// The building branch of the test by movement type (see the module's notes). The sea's wall
/// piece (00446124, disassembled at 004461d2): a tower with the flag `+0x1e1`; or, with the flag
/// and a difficulty above easy, one whose tile is on the tile list of the area record it stands
/// in (`FUN_0042c49a`, the binary search `FUN_0042c810`, `World::on_area_list`).
fn building_passes(world: &World<'_>, (query, point): (Query, Option<Point>), unit: &Unit) -> bool {
    let type_ = match query.search {
        Search::Movement => query.type_,
        // The helicopters' test (004463a6) is the air's here.
        Search::Helicopter => AIR,
        // The submarines' (004462ad): any building begun, walls too, when a member damages
        // buildings.
        Search::Submarine { buildings } => {
            return buildings && unit.class != REFUSED_OBJECT && !(unit.foundation && !unit.begun);
        }
    };
    let unbegun = unit.foundation && !unit.begun;
    let tower = super::targeting::flagged(unit);
    let wall = super::targeting::wall(world, unit);
    let passes = match type_ {
        // With the point seen (`+0x17`), a wall piece other than a tower farther than 8 squared
        // (a gate, 9) from it goes on only on its sub-sector.
        LAND if unit.class == REFUSED_OBJECT || unbegun => false,
        LAND if wall && !tower => point.is_none_or(|p| {
            let gate = world.class_of(unit).unit_class == GATE_CLASS;
            !p.seen || p.near(world, unit, if gate { 9 } else { 8 })
        }),
        LAND => true,
        SEA if unbegun => true,
        SEA if !wall => unit.class != REFUSED_OBJECT,
        SEA => {
            let tile = world.anchor(unit);
            let tile =
                (i32::try_from(tile.0).expect("a tile"), i32::try_from(tile.1).expect("a tile"));
            let listed = || {
                let area = world.record_at(tile);
                area != 0 && world.on_area_list(area, tile)
            };
            query.walls && (tower || (query.above_easy && listed()))
        }
        _ => (!wall || tower) && unit.class != REFUSED_OBJECT && !unbegun,
    };
    assert!(type_ <= AIR, "a movement type");
    assert!(!passes || type_ != SEA || !wall || unbegun || query.walls, "a wall needs the flag");
    passes
}

/// The mode 3 part of the land's test (00445ee5) and the helicopters' (0044649c): with a wonder
/// task's target, the target itself; every unit when the target's class has a tech node
/// (`GetUnitTypeTechNode_0040dce7`, asked of the target, still in ECX at 00445f1e) of another
/// kind than a wonder's (4), and no other unit when it has none. With a wonder as the target, a
/// building, or a unit whose player is at war with the wonder's, is kept only by the land and
/// near: within 6 tiles of the wonder (`UnitSquaredDistance2D_00406d5e`, unrounded, not above
/// 36), or a wall piece or gate near the breach point, or either when that point is not seen
/// (00445fa5). What is left, a friend of the wonder's player or a unit near it, is kept by the
/// land unless it is a worker (`u+0x347`) that is not building (goal type 4).
fn wonder_task_keeps(
    world: &World<'_>,
    (query, point): (Query, Option<Point>),
    unit: &Unit,
) -> bool {
    use rts_engine::scalar::X87;
    if query.mode != WONDER_MODE {
        return true;
    }
    let Some(target) = query.target.and_then(|id| world.unit(id)) else { return true };
    if target.id == unit.id {
        return true;
    }
    let tech_id = world.class_of(target).tech_id;
    let Some(node) = crate::techs::find(world.rules.techs, tech_id) else { return false };
    if node.kind != crate::epochs::WONDER_KIND {
        return true;
    }
    let class = world.class_of(unit);
    let against = world.at_war(unit.owner, target.owner) || crate::units::is_building(class);
    if query.search == Search::Helicopter {
        return !against;
    }
    if against {
        let (dy, dx) = (X87::load(unit.y) - target.y, X87::load(unit.x) - target.x);
        let squared = dy * dy + dx * dx;
        if squared.double() > WONDER_NEAR_SQUARED {
            let wall = super::targeting::wall(world, unit) && !super::targeting::flagged(unit);
            let reach = if class.unit_class == GATE_CLASS { 9 } else { 8 };
            return wall && point.is_none_or(|p| !p.seen || p.within(world, unit, reach));
        }
    }
    let worker = crate::pair_rules::WORKERS.contains(&class.unit_class);
    let building = matches!(unit.goal.target, crate::behavior::Target::Build { .. })
        && unit.chain.head(&unit.goal).is_none();
    assert!(query.type_ == LAND, "the land's test");
    assert!(world.is_wonder(target), "a wonder's task");
    !worker || building
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Lists, Query, find};
    use crate::computer::intelligence::{AIR, LAND};

    /// Player 1's land sub-group stands at (20, 20); player 2 is at war with it, player 3 is not.
    /// Within the box grown by 13 tiles the search keeps player 2's fighter and, as the task's
    /// player, player 3's, met in the region table's order (cells x outer, each newest first,
    /// listed from the query's last); a fighter 14 tiles out, an animal class the world places
    /// that is not attacking, and the player's own unit are passed over. Without the task naming
    /// player 3 its unit is not hostile. The air lists every hit in the first list as well.
    #[test]
    fn the_search_keeps_hostile_units_in_the_grown_box() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.make_room(512);
        fixture.players = 4;
        let animal = crate::classes::Class { world_placeable: true, ..fixture.classes[1] };
        fixture.classes.push(animal);
        let animal = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.set_war(1, 3, false);
        world.set_war(3, 1, false);
        let near = world.spawn(2, 1, 30.5, 20.5, None).unwrap();
        let other = world.spawn(3, 1, 25.5, 22.5, None).unwrap();
        let _far = world.spawn(2, 1, 34.5, 20.5, None).unwrap();
        let _wild = world.spawn(2, animal, 22.5, 20.5, None).unwrap();
        let _own = world.spawn(1, 1, 21.5, 20.5, None).unwrap();
        let query = |enemy, type_| Query {
            player: 1,
            enemy,
            type_,
            search: super::Search::Movement,
            hard: true,
            mode: 0,
            target: None,
            walls: false,
            above_easy: true,
            point: (0, 0),
            breaching: false,
            boarding: None,
        };
        let (mut first, mut second) = ([0u32; 8], [0u32; 8]);
        let lists = Lists { first: &mut first, second: &mut second };
        let (found, structures, _) = find(&world, query(3, LAND), ((20, 20), (20, 20), 13), lists);
        let counts = (found, structures);
        assert_eq!(counts, (2, 0), "two fighters, no structure");
        assert_eq!(first[..2], [near, other], "the query's last first: x outer, then listed back");
        let lists = Lists { first: &mut first, second: &mut second };
        let (found, structures, _) = find(&world, query(2, LAND), ((20, 20), (20, 20), 13), lists);
        let counts = (found, structures);
        assert_eq!((counts, first[0]), ((1, 0), near), "player 3 is no enemy");
        let lists = Lists { first: &mut first, second: &mut second };
        let (found, structures, _) = find(&world, query(2, AIR), ((20, 20), (20, 20), 30), lists);
        let counts = (found, structures);
        assert_eq!(counts, (2, 0), "the radius held at 20 reaches the far one");
        // A crowd is listed whole: the original sizes its list for the query (00448011).
        // Three hundred are more than a byte counts.
        for at in 0..300u16 {
            let x = 20.5 + f32::from(at % 12);
            world.spawn(2, 1, x, 21.5 + f32::from(at / 12 % 12), None).unwrap();
        }
        let mut first = [0u32; crate::computer::groups::ENEMIES_MAX];
        let lists = Lists { first: &mut first, second: &mut second };
        let (found, _, _) = find(&world, query(2, LAND), ((20, 20), (20, 20), 13), lists);
        assert_eq!(found, 301, "the three hundred and the one before them");
        assert!(first[..301].contains(&near), "and it is still there");
    }

    /// The land's point measures a building from the tile it keeps, its footprint's low corner
    /// (`+0x1c`, `+0x20`): one of three tiles centred on (30, 20) is two tiles from (27, 19) and
    /// not from (32, 20), though its middle is.
    #[test]
    fn a_building_is_near_by_its_low_corner() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        assert_eq!(fixture.classes[4].tile_size, 3, "three tiles");
        let mut world = fixture.world(3);
        let hall = world.spawn(2, 4, 30.5, 20.5, None).unwrap();
        let hall = *world.unit(hall).unwrap();
        assert_eq!((hall.tile(), world.anchor(&hall)), ((30, 20), (29, 19)));
        // On no sub-sector of the point's, so the distance alone decides.
        let point = |tile| super::Point { tile, serial: u16::MAX, seen: true };
        assert!(point((27, 19)).near(&world, &hall, 4), "from its corner");
        assert!(!point((32, 20)).near(&world, &hall, 4), "not from its middle");
    }

    /// Land boarding near its transport (00445c85's slot 28 branch) lists only an enemy at 15%
    /// of its hit points or less, and says it measured; boarding but not near, it lists both
    /// as before and still measured; not boarding, it never measures.
    #[test]
    fn boarding_near_its_transport_lists_only_the_wounded() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let healthy = world.spawn(2, 1, 22.5, 20.5, None).unwrap();
        let wounded = world.spawn(2, 1, 23.5, 20.5, None).unwrap();
        let maximum = world.unit(wounded).unwrap().hit_points;
        let index = world.index_of(wounded).unwrap();
        world.unit_mut(index).hit_points = (maximum * 15 / 100).max(1);
        let query = |boarding| Query {
            player: 1,
            enemy: 2,
            type_: LAND,
            search: super::Search::Movement,
            hard: true,
            mode: 0,
            target: None,
            walls: false,
            above_easy: true,
            point: (0, 0),
            breaching: false,
            boarding,
        };
        let run = |boarding| {
            let (mut first, mut second) = ([0u32; 8], [0u32; 8]);
            let lists = Lists { first: &mut first, second: &mut second };
            let (found, _, measured) =
                find(&world, query(boarding), ((20, 20), (20, 20), 13), lists);
            (first[..found].to_vec(), measured)
        };
        let near = run(Some(super::Boarding { near: true }));
        assert_eq!(near, (std::vec![wounded], true), "only the wounded, measured");
        let far = run(Some(super::Boarding { near: false }));
        assert_eq!(far.0.len(), 2, "both, far from the ships");
        assert!(far.0.contains(&healthy) && far.1, "measured all the same");
        assert!(!run(None).1, "not boarding, nothing measured");
    }

    /// An animal that attacks is an enemy only while its head goal (`+0x1f0`) is the attack: on
    /// an auto waypoint toward its prey the search passes it over (004462ad, 004463a6 and the
    /// three movements' own tests alike).
    #[test]
    fn a_stalking_animal_counts_once_its_attack_heads_its_queue() {
        use crate::behavior::{Goal, Target};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let animal = crate::classes::Class { world_placeable: true, ..fixture.classes[1] };
        fixture.classes.push(animal);
        let animal = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let own = world.spawn(1, 1, 21.5, 20.5, None).unwrap();
        let wild = world.spawn(2, animal, 24.5, 20.5, None).unwrap();
        let mut unit = *world.unit(wild).unwrap();
        unit.goal = Goal { target: Target::Unit { id: own, tile: (21, 20) }, ..Goal::default() };
        let query = Query {
            player: 1,
            enemy: 2,
            type_: LAND,
            search: super::Search::Movement,
            hard: true,
            mode: 0,
            target: None,
            walls: false,
            above_easy: true,
            point: (0, 0),
            breaching: false,
            boarding: None,
        };
        assert!(
            super::passes(&world, (query, None), &unit, &core::cell::Cell::new(false)),
            "attacking"
        );
        unit.chain.order = unit.goal;
        (unit.chain.tiles[0], unit.chain.count) = ((22, 20), 1);
        unit.chain.routed = Some((0, 0, 0));
        unit.goal = Goal { target: unit.chain.target(0), ..Goal::default() };
        assert!(unit.chain.head(&unit.goal).is_some(), "walking to the waypoint");
        assert!(
            !super::passes(&world, (query, None), &unit, &core::cell::Cell::new(false)),
            "on the way"
        );
    }

    /// The two sub-classes' own tests (00450ad1's 004462ad and 004465f4's 004463a6) on a fighter
    /// and a town center: the submarines list the building only with the flag `+0x1e4`, the
    /// helicopters always, and either way every hit is in the first list, where the land keeps
    /// its structures in the second.
    #[test]
    fn submarines_and_helicopters_fill_the_first_list() {
        use super::Search;
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.spawn(2, 1, 30.5, 20.5, None).unwrap();
        world.spawn(2, 4, 25.5, 25.5, None).unwrap();
        let count = |type_, search| {
            let query = Query {
                player: 1,
                enemy: 2,
                type_,
                search,
                hard: true,
                mode: 0,
                target: None,
                walls: false,
                above_easy: true,
                point: (0, 0),
                breaching: false,
                boarding: None,
            };
            let (mut first, mut second) = ([0u32; 8], [0u32; 8]);
            let lists = Lists { first: &mut first, second: &mut second };
            let (found, structures, _) = find(&world, query, ((20, 20), (20, 20), 13), lists);
            (found, structures)
        };
        let sea = crate::computer::intelligence::SEA;
        assert_eq!(count(sea, Search::Submarine { buildings: false }), (1, 0), "no building");
        assert_eq!(count(sea, Search::Submarine { buildings: true }), (2, 0), "both");
        assert_eq!(count(LAND, Search::Helicopter), (2, 0), "both in the first");
        let land = count(LAND, Search::Movement);
        assert_eq!(land.0 + land.1, 2, "land finds both");
    }

    /// A wonder's task (mode 3 at a target) asks the target's class, not the unit's, whether it
    /// is a wonder (00445f1e). Player 1 goes for player 2's wonder. Player 3, at war with player
    /// 2, is listed only within six tiles of it, and player 2's own fighter wherever it stands;
    /// its citizen only while it builds; a building of player 2's only near. The helicopters
    /// (004463a6) keep neither the building nor player 3's fighter, near or not. At a target of
    /// another tech every one is kept, and at one with no tech the target alone.
    #[test]
    fn a_wonders_task_lists_its_owners_friends_and_what_is_near() {
        use super::{Search, WONDER_MODE};
        use crate::behavior::{Goal, Target};
        let mut fixture = crate::world::tests::Fixture::sized(48);
        fixture.players = 4;
        let tech = |id, kind| crate::techs::Tech { id, kind, object: 1, ..Default::default() };
        let (wonder, other) = (tech(9991, crate::epochs::WONDER_KIND), tech(9992, 1));
        fixture.techs.extend([wonder, other]);
        let hall = fixture.classes[4];
        let worker = crate::classes::Class { unit_class: 6, ..fixture.classes[1] };
        let of = |tech_id| crate::classes::Class { tech_id, ..hall };
        fixture.classes.extend([of(9991), of(9992), of(0), worker]);
        let base = u16::try_from(fixture.classes.len() - 4).unwrap();
        let mut world = fixture.world(3);
        for (one, two) in [(1, 2), (2, 1), (1, 3), (3, 1), (2, 3), (3, 2)] {
            world.set_war(one, two, true);
        }
        let mut put = |owner, class, x: f32| world.spawn(owner, class, x, 48.5, None).unwrap();
        let targets = [put(2, base, 20.5), put(2, base + 1, 40.5), put(2, base + 2, 44.5)];
        let far = [put(3, 1, 30.5), put(2, 1, 31.5), put(2, base + 3, 32.5), put(2, 4, 35.5)];
        let near = put(3, 1, 24.5);
        let keeps = |search, target, unit: &crate::units::Unit| {
            let query = Query {
                player: 1,
                enemy: 2,
                type_: LAND,
                search,
                hard: true,
                mode: WONDER_MODE,
                target: Some(target),
                walls: false,
                above_easy: true,
                point: (0, 0),
                breaching: false,
                boarding: None,
            };
            super::wonder_task_keeps(&world, (query, None), unit)
        };
        let kept = |search, target| {
            [far[0], far[1], far[2], far[3], near, target]
                .map(|id| keeps(search, target, world.unit(id).unwrap()))
        };
        let land = kept(Search::Movement, targets[0]);
        assert_eq!(land, [false, true, false, false, true, true], "about the wonder");
        let air = kept(Search::Helicopter, targets[0]);
        assert_eq!(air[..2], [false, true], "the wonder's player's friends");
        assert_eq!(air[3..], [false, false, true], "nothing against it, near or not");
        assert_eq!(kept(Search::Movement, targets[1]), [true; 6], "another tech's");
        let alone = [false, false, false, false, false, true];
        assert_eq!(kept(Search::Movement, targets[2]), alone, "no tech: the target alone");
        let mut citizen = *world.unit(far[2]).unwrap();
        let work = crate::behavior::Work::default();
        let target = Target::Build { site: targets[0], repair: false, work, class: base };
        citizen.goal = Goal { target, ..Goal::default() };
        assert!(keeps(Search::Movement, targets[0], &citizen), "building");
    }
}

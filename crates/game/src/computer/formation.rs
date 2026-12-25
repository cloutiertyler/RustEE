//! The attack sub-groups' formation (`EECPAttackFormation`, made with every sub-group at
//! `+0x184`, `FUN_00451d3c`; `notes/computer_players.md` 5.2.23), read in the decompilation and
//! the disassembly. It places the units wherever a land or sea sub-group is sent somewhere as a
//! body: slot 92 (`ClampLocationToMap` 0045d347, run by state 2001's entry and by slot 63,
//! `MoveToLocation` 0045d53b) calls slot 84 (`FaceTile`, base 0045bcea, sea 004507aa).
//!
//! - **`FaceTile`.** The position (slot 53, `GetPositionPoint` 0045c904: slot 16 unforced, so
//!   the cache may be refreshed; the sea's and the sea transport's 0044f958 call slot 16 forced,
//!   so theirs always is) and the angle to the tile (`FUN_0062d563`), which only the
//!   nodes' slot 5 takes (`DoNothing_00474e82`); the formation is rebuilt (slot 2, `Rebuild`
//!   0045206d), its byte `+0x18` set (land 0, sea 1, the sea transport 0; the last two also
//!   write 2.0 into every node's unread `+0x6c`), and the nodes placed on the tile (slot 3, `PlaceAt` 00452c88).
//! - **The analysis** (slot 1, `AnalyzeUnits` 00451db0, disassembled): each member in order goes
//!   into one of five multimaps, keyed by its class's object (`class+0x4b8`, unsigned) unless
//!   said: the *kept* (`+0x34`) are unit classes 13, 14 and 26, the limited kind (`+0x4cc`
//!   0x1b), and a member slot 83 marked (`+0x80`) whose hit points divided by its maximum, as
//!   integers, are below 0.45 (any wound); the *quick* (`+0x10`) are of set 110 (`class+0x61d`,
//!   `EEUnitClass_cpp_0062188d` 00621ed4) with a top speed (`stats+0xac`) above 1.0 and not of
//!   kind 0x18; the *ranged* (range `stats+0x9c` above 1.0) are kind 6 (`+0x4`) or keyed by the
//!   range itself (`+0x28`); the rest are *close* (`+0x1c`). Equal keys go after those held.
//!   Then a lone quick member moves to the close, and a lone ranged one of kind 6 is copied
//!   into the range-keyed map **and kept where it was**: it is placed twice, the second order
//!   standing.
//! - **The layout** (slot 7 → slot 11, `LayoutPreset_00452361`): one coin `U(0, 1)`, drawn
//!   whatever the members; then rings, each a node of formation type 7 (a circle facing
//!   outward): the kept (slot 15), the range-keyed re-keyed by class (slot 14,
//!   `PlaceUnitsByClass_004524d5`), and the kind 6, close and quick together by class (slot 15).
//!   With the coin each ring's flags take 8, so its arc is π/2 instead of π.
//! - **A ring** (slot 15, `PlaceUnitsByRows_0045257a`, disassembled): the multimap's units are
//!   sorted (`StdSort_00452e74` with `FUN_00453125`: the longer range first, then the fewer hit
//!   points; the library's sort, `crate::stl_sort`) and the node takes them all, from
//!   the back. Its radius `+0x78` is the 1.0 the walk starts with, since the one node takes every
//!   unit; the radii the walk and the preset go on to compute are read by nothing.
//! - **The goals** (`CreateFormationGoals_0045379a`, disassembled; `PlaceAt` first sets each
//!   node's point `+0x28` to the tile's centre, height 0): a fresh circle (`CreateFormation_
//!   004d7cfc(7)`, `EEFCircle` mode 2) with the node's radius as its least (`+0x6c`) and π/2 as
//!   its arc with flag 8 lays the node's units out round the point (`EEFCircle::LayoutPositions`
//!   004d7235, [`crate::stalking::circle_over`]): from the node's last, which is the sorted
//!   first, each facing away from the centre; a lone unit stands on the centre facing 0. The
//!   commander's order count (`+0x2c`) is raised by the units placed; then each, in that order,
//!   gets its lane (`u+0x2dc`, `_ftol(j / n · 4)`, only when the sub-group's movement mask lets
//!   it on water, `+0x166`), and an exact location goal (`EEUGLocation` 00614d47: the player's,
//!   facing required, engaging only for the sea's byte) through slot 57 (`OrderUnit` 0045cbea:
//!   a living unit on the map and not frozen, counted again, the goal at its head replaced, action
//!   8000).
//!
//! The formation keeps nothing between calls that anything reads: the nodes are rebuilt each
//! time and only their own goals read them.

use super::groups::{MEMBERS_MAX, SubGroup, made_anew, recorded};
use crate::behavior::{Facing, Goal, Point, Target, action};
use crate::world::World;

/// The kept ring's unit classes (`class+0x4b4` 13, 14 and 26) and kind (`+0x4cc` 0x1b).
const KEPT_CLASSES: [i32; 3] = [0xd, 0xe, 0x1a];
const LIMITED_KIND: i32 = 0x1b;
/// A marked member is kept below this share of its hit points (`DAT_008254d8`, 0.45), taken
/// of their integer quotient.
const WOUNDED: f32 = f32::from_bits(0x3ee6_6666);
/// The quick: set 110 (`class+0x61d`), faster than 1.0 (`DAT_008254dc`), not kind 0x18.
const QUICK_SET: i32 = 0x6e;
const QUICK_EXCLUDED_KIND: i32 = 0x18;
/// Ranged above this (`DAT_008254dc`, 1.0); kind 6 of them apart.
const ONE: f32 = 1.0;
const ARCHER_KIND: i32 = 6;
/// The circle's arcs (`FUN_004d71f3`'s π, and `0x3fc90fdb` with flag 8) and its least radius,
/// the node's `+0x78` (1.0, `fld1` at 004525a9).
const HALF_TURN: f32 = f32::from_bits(0x4049_0fdb);
const QUARTER_TURN: f32 = f32::from_bits(0x3fc9_0fdb);
const LEAST_RADIUS: f32 = 1.0;
/// The largest sphere starts here (`DAT_0082ab20`, 0.5).
const SPHERE_FLOOR: f32 = 0.5;
/// Rings made: the kept, the range-keyed, and the rest.
const RINGS: usize = 3;
/// The orders a ring can count: each unit twice, the copied archer's ring included.
#[allow(clippy::cast_possible_truncation, reason = "a few hundred")]
const ORDERS_MAX: u32 = 4 * MEMBERS_MAX as u32;
const _: () = assert!(MEMBERS_MAX <= u16::MAX as usize, "a member's index in a half word");
const _: () = assert!(QUARTER_TURN < HALF_TURN, "the narrower arc");
const _: () = assert!(WOUNDED < ONE, "a share below whole");

/// One multimap of the analysis: member indexes in key order, equals in insertion order.
#[derive(Clone, Copy)]
struct Bucket {
    at: [u16; MEMBERS_MAX],
    keys: [u32; MEMBERS_MAX],
    count: usize,
}

impl Bucket {
    const EMPTY: Bucket = Bucket { at: [0; MEMBERS_MAX], keys: [0; MEMBERS_MAX], count: 0 };

    /// The multimap's insert (`FUN_0044f431` on an unsigned key, `FUN_004647b4` on an `f32`
    /// compared as `f32`): after every held key not above it. `ordered` tells the keys' order.
    fn insert(&mut self, at: u16, key: u32, ordered: fn(u32, u32) -> bool) {
        assert!(self.count < MEMBERS_MAX, "a member a bucket at most once");
        let mut to = self.count;
        while to > 0 && !ordered(self.keys[to - 1], key) {
            self.at[to] = self.at[to - 1];
            self.keys[to] = self.keys[to - 1];
            to -= 1;
        }
        (self.at[to], self.keys[to]) = (at, key);
        self.count += 1;
        assert!(self.count <= MEMBERS_MAX, "bounded");
    }

    fn members(&self) -> &[u16] {
        &self.at[..self.count]
    }
}

/// Whether held key `held` stays before a new `key` (not above it), as unsigned integers.
fn by_object(held: u32, key: u32) -> bool {
    held <= key
}

/// The same for ranges, the keys' bits as `f32`.
fn by_range(held: u32, key: u32) -> bool {
    f32::from_bits(held) <= f32::from_bits(key)
}

/// The five multimaps of `AnalyzeUnits`.
struct Analysis {
    kept: Bucket,
    quick: Bucket,
    close: Bucket,
    archers: Bucket,
    ranged: Bucket,
}

/// The class that a sub-group's record of member `id` answers with ([`recorded`]).
fn recorded_class<'w>(world: &'w World<'_>, id: u32) -> &'w crate::classes::Class {
    let (class, _) = recorded(world, id).expect("a member's unit");
    let unit = world.unit(id).expect("a member's unit");
    assert!(usize::from(class) < world.rules.classes.len(), "a class of the rules");
    assert!(unit.id == id, "found by its id");
    world.kind(unit.owner, class)
}

/// `AnalyzeUnits` (00451db0) over `sub`'s members, each as its record has it: one made anew this
/// tick with the old unit's class and no hit points.
fn analyze(world: &World<'_>, sub: &SubGroup) -> Analysis {
    let mut analysis = Analysis {
        kept: Bucket::EMPTY,
        quick: Bucket::EMPTY,
        close: Bucket::EMPTY,
        archers: Bucket::EMPTY,
        ranged: Bucket::EMPTY,
    };
    let count = sub.members.len();
    for (at, member) in sub.members[..count].iter().enumerate() {
        let Some((kind, hit_points)) = recorded(world, member.id) else { continue };
        let class = recorded_class(world, member.id);
        let at = u16::try_from(at).expect("a bounded sub-group");
        let object = u32::from(kind);
        // The quotient of two integers (`idiv`), loaded and compared with 0.45.
        let share = hit_points.checked_div(class.hit_points).unwrap_or(0);
        #[allow(clippy::cast_precision_loss, reason = "0 or 1 for a unit not over its maximum")]
        let wounded = member.marked && (share as f32) < WOUNDED;
        if KEPT_CLASSES.contains(&class.unit_class) || class.unit_kind == LIMITED_KIND || wounded {
            analysis.kept.insert(at, object, by_object);
        } else if world.rules.catalog.in_set(QUICK_SET, kind)
            && class.maximum_velocity > ONE
            && class.unit_kind != QUICK_EXCLUDED_KIND
        {
            analysis.quick.insert(at, object, by_object);
        } else if class.range <= ONE {
            analysis.close.insert(at, object, by_object);
        } else if class.unit_kind == ARCHER_KIND {
            analysis.archers.insert(at, object, by_object);
        } else {
            analysis.ranged.insert(at, class.range.to_bits(), by_range);
        }
    }
    // A lone quick member joins the close, its map cleared (`TreeClear_00452d56`).
    if analysis.quick.count == 1 {
        let (at, key) = (analysis.quick.at[0], analysis.quick.keys[0]);
        analysis.close.insert(at, key, by_object);
        analysis.quick = Bucket::EMPTY;
    }
    // A lone archer is copied into the ranged by its range and left where it was.
    if analysis.archers.count == 1 {
        let at = analysis.archers.at[0];
        let range = recorded_class(world, sub.members[usize::from(at)].id).range;
        analysis.ranged.insert(at, range.to_bits(), by_range);
    }
    let placed = analysis.kept.count + analysis.quick.count + analysis.close.count;
    assert!(placed + analysis.archers.count <= count, "each member once but the copy");
    assert!(analysis.quick.count != 1, "a lone quick member moved");
    analysis
}

/// The rings of `LayoutPreset_00452361`, each its members in the order `PlaceUnitsByRows`
/// sorts them (the sorted first is placed first).
#[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
fn rings(world: &World<'_>, sub: &SubGroup, analysis: &Analysis) -> [Bucket; RINGS] {
    let object = |at: u16| {
        let id = sub.members[usize::from(at)].id;
        u32::from(recorded(world, id).expect("a unit").0)
    };
    let mut by_class = Bucket::EMPTY;
    for &at in analysis.ranged.members() {
        by_class.insert(at, object(at), by_object);
    }
    let mut rest = Bucket::EMPTY;
    let sources = [&analysis.archers, &analysis.close, &analysis.quick];
    for &at in sources.iter().flat_map(|bucket| bucket.members()) {
        rest.insert(at, object(at), by_object);
    }
    let mut rings = [analysis.kept, by_class, rest];
    for ring in &mut rings {
        sort(world, sub, ring);
    }
    assert!(rings[0].count == analysis.kept.count, "the kept ring");
    assert!(rings[1].count == analysis.ranged.count, "every ranged member");
    rings
}

/// `StdSort_00452e74` with `FUN_00453125` (the library's sort, `crate::stl_sort`): a unit going
/// before another when its range (`stats+0x9c`) is longer, or equal with fewer hit points
/// (`+0x3c`, signed); equals keep their order in a ring of sixteen or fewer.
#[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
fn sort(world: &World<'_>, sub: &SubGroup, ring: &mut Bucket) {
    let count = ring.count;
    let mut keyed = [((0.0f32, 0u32), 0u16); MEMBERS_MAX];
    for (entry, &at) in keyed.iter_mut().zip(ring.members()) {
        let id = sub.members[usize::from(at)].id;
        let hit_points = recorded(world, id).expect("a ring's unit").1;
        *entry = ((recorded_class(world, id).range, hit_points), at);
    }
    let before = |a: (f32, u32), b: (f32, u32)| a.0 > b.0 || (a.0 == b.0 && a.1 < b.1);
    crate::stl_sort::sort(&mut keyed[..count], &|a, b| before(a.0, b.0));
    for (at, entry) in ring.at.iter_mut().zip(&keyed[..count]) {
        *at = entry.1;
    }
    assert!(count <= MEMBERS_MAX, "a bounded ring");
    assert!(keyed[..count].windows(2).all(|w| !before(w[1].0, w[0].0)), "in order");
}

/// Whose slot 84 (`FaceTile`) places the units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placing {
    /// The base's (0045bcea): the cached position, goals that do not engage.
    Land,
    /// The sea's (004507aa): the position taken afresh, goals that engage.
    Sea,
    /// The sea transport's (0044f958): the position taken afresh, goals that do not engage.
    Ferry,
}

/// Slot 92 (`ClampLocationToMap` 0045d347, the sea transport's 0044fedb alike) then slot 84
/// (`FaceTile`): the leg's point (`+0xd0`)
/// taken from the task's location when it is (0, 0) and from the point `+0xe8` when off the
/// map, and the sub-group placed on it as `placing` says. Returns the orders counted.
pub(super) fn face_leg(
    world: &mut World<'_>,
    (player, now): (u8, u32),
    sub: &mut SubGroup,
    placing: Placing,
) -> u32 {
    let on_map = |tile: (u16, u16)| world.map().tile(tile.0.into(), tile.1.into()).is_some();
    if sub.leg == (0, 0) {
        sub.leg = sub.location;
    }
    if !on_map(sub.leg) {
        sub.leg = sub.point;
    }
    // A point off the map still takes the map's nearest tile, if that is one
    // (`RTSMap::TileAtPosition_005185ca` on the tile's corner, no half added).
    let tile = if on_map(sub.leg) {
        sub.leg
    } else {
        let corner = (f32::from(sub.leg.0), f32::from(sub.leg.1));
        let nearest = crate::closest_tile::closest_tile(world.map(), corner);
        crate::closest_tile::tile_of(world.map(), nearest)
            .and_then(|(x, y)| u16::try_from(x).ok().zip(u16::try_from(y).ok()))
            .unwrap_or(sub.leg)
    };
    let orders = face_tile(world, (player, now), sub, (tile, placing));
    assert!(orders <= ORDERS_MAX, "two counts a unit, a copy at most");
    orders
}

/// Slot 84 (`FaceTile`) on `tile`, as `placing` says.
fn face_tile(
    world: &mut World<'_>,
    (player, now): (u8, u32),
    sub: &mut SubGroup,
    (tile, placing): ((u16, u16), Placing),
) -> u32 {
    // The position, whose angle to the tile is read by nothing; its cache is.
    let _ = super::groups::position(world, now, sub, placing != Placing::Land);
    let sea = placing == Placing::Sea;
    let analysis = analyze(world, sub);
    let narrow = world.random_integer(0, 1) != 0;
    let rings = rings(world, sub, &analysis);
    let centre = [f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5, 0.0];
    let water = super::land_route::mask(world, sub)[usize::from(crate::subsectors::kind::WATER)];
    let mut orders = 0u32;
    for ring in rings.iter().filter(|ring| ring.count > 0) {
        let mut ids = [0u32; MEMBERS_MAX];
        for (id, &at) in ids.iter_mut().zip(ring.members()) {
            *id = sub.members[usize::from(at)].id;
        }
        let arc = if narrow { QUARTER_TURN } else { HALF_TURN };
        orders += place(world, player, &ids[..ring.count], (centre, arc), (water, sea));
    }
    assert!(sub.members.len() <= MEMBERS_MAX, "a bounded sub-group");
    assert!(centre[0] > 0.0 && centre[1] > 0.0, "a tile's centre");
    orders
}

/// `CreateFormationGoals_0045379a` for one ring of `ids` (the sorted order) round `centre`.
#[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
fn place(
    world: &mut World<'_>,
    player: u8,
    ids: &[u32],
    (centre, arc): ([f32; 3], f32),
    (water, sea): (bool, bool),
) -> u32 {
    let count = ids.len();
    let mut points = [[0.0f32; 3]; MEMBERS_MAX];
    let mut facings = [0.0f32; MEMBERS_MAX];
    if count == 1 {
        points[0] = centre;
    } else {
        let mut largest = SPHERE_FLOOR;
        for id in ids.iter().rev() {
            let sphere = recorded_class(world, *id).outer_collision_sphere;
            if sphere > largest {
                largest = sphere;
            }
        }
        let placed =
            crate::stalking::circle_over(centre, (count, largest, LEAST_RADIUS), arc, &mut points);
        assert_eq!(placed.len(), count, "a point a unit");
        for (facing, point) in facings.iter_mut().zip(&points[..count]) {
            // Mode 2 (`FUN_0062d528(centre, point)`): away from the centre.
            *facing =
                rts_engine::trig::arc_tan2(-(point[0] - centre[0]), point[1] - centre[1]).store();
        }
    }
    let mut orders = u32::try_from(count).expect("a bounded ring");
    for (at, &id) in ids.iter().enumerate() {
        // The record of one made anew this tick names the old, dead unit until the swaps: the
        // lane is written on that one, and `OrderUnit` refuses it, so the new unit goes on with
        // what it was doing (sea game 842, tick 4,782).
        if made_anew(world, id) {
            continue;
        }
        if water && let Some(index) = world.index_of(id) {
            world.unit_mut(index).lane = crate::group_move::lane(at, count);
        }
        orders += u32::from(order(world, player, id, (points[at], facings[at]), sea));
    }
    assert!(count <= MEMBERS_MAX, "a bounded ring");
    assert!(orders <= 2 * u32::try_from(count).expect("bounded"), "two counts a unit at most");
    orders
}

/// Slot 57 (`OrderUnit` 0045cbea) with an exact location goal at `point` facing `yaw`: a unit
/// alive, on the map and not frozen takes it over the goal at the head of its queue
/// ([`super::order_unit`]), and enters action 8000.
/// A unit no script drives takes the move to the goal's tile **[port]**.
fn order(
    world: &mut World<'_>,
    player: u8,
    id: u32,
    (point, yaw): ([f32; 3], f32),
    sea: bool,
) -> bool {
    order_point(world, player, id, (point, Facing::new(yaw, true).with_engage(sea)))
}

/// Slot 57 (`OrderUnit` 0045cbea) with a location goal at exactly `point` and `facing`, as
/// [`order`] gives it.
pub(super) fn order_point(
    world: &mut World<'_>,
    player: u8,
    id: u32,
    (point, facing): ([f32; 3], Facing),
) -> bool {
    let Some(index) = world.owned_unfrozen(player, id) else { return false };
    let tile = crate::group_move::goal_tile(world.map(), point);
    if world.units()[crate::map::index(index)].action == 0 {
        world.order_move(player, id, tile);
        return true;
    }
    let exact = Point::exact(point[0], point[1], point[2]);
    let target = Target::Location { x: tile.0, y: tile.1, point: exact, facing };
    let goal = Goal { target, player: true, attempts: 0 };
    super::order_unit::push(world, index, (goal, action::PREPARE_TO_MOVE), false);
    let unit = world.units()[crate::map::index(index)];
    assert!(unit.id == id, "the unit ordered");
    assert!(!unit.alive || unit.goal.is_some() || unit.action != action::PREPARE_TO_MOVE);
    true
}

#[cfg(test)]
mod tests {
    use super::{Placing, analyze, face_leg, rings};
    use crate::computer::groups::Head;
    use crate::computer::groups::{Member, SubGroup};
    use crate::units::Order;
    use crate::world::tests::Fixture;

    /// Classes 1 (range 4), 2 (range 1, close), 3 (the limited kind 0x1b, kept) and 4 (range 4,
    /// kind 6: an archer), with hit points 50.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::new();
        fixture.players = 2;
        let fighter = fixture.classes[1];
        fixture.classes[1].range = 4.0;
        fixture.classes[2] = fighter;
        fixture.classes[3] = crate::classes::Class { unit_kind: 0x1b, ..fighter };
        fixture.classes[4] = crate::classes::Class { range: 4.0, unit_kind: 6, ..fighter };
        fixture
    }

    /// `AnalyzeUnits` and the preset's rings (00451db0, 00452361, 0045257a, disassembled): units
    /// of classes 2, 1, 3, 4, 1 joined in that order, the last with 20 hit points. The kept
    /// ring is the limited unit; the ranged ring holds both of class 1 and, the archer being
    /// alone, a copy of it, by class and then the fewer hit points first; the rest is the
    /// archer and the close unit, the longer range first. A marked member that is hurt is kept.
    #[test]
    fn members_go_into_rings_by_kind_and_range() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let ids: [u32; 5] = core::array::from_fn(|at| {
            let class = [2u16, 1, 3, 4, 1][at];
            #[allow(clippy::cast_precision_loss, reason = "a small index")]
            let x = 4.5 + at as f32;
            world.spawn(1, class, x, 4.5, None).unwrap()
        });
        let last = world.index_of(ids[4]).unwrap();
        world.unit_mut(last).hit_points = 20;
        let mut sub = SubGroup::default();
        for id in ids {
            sub.members.push(Member { id, ..Member::default() });
        }
        let analysis = analyze(&world, &sub);
        assert_eq!(analysis.kept.members(), [2]);
        assert_eq!(analysis.close.members(), [0]);
        assert_eq!(analysis.archers.members(), [3], "kept where it was");
        assert_eq!(analysis.ranged.members(), [1, 4, 3], "equal ranges in the order met");
        let [kept, ranged, rest] = rings(&world, &sub, &analysis);
        assert_eq!(kept.members(), [2]);
        assert_eq!(ranged.members(), [4, 1, 3], "the wounded first among equal ranges");
        assert_eq!(rest.members(), [3, 0], "the longer range first");
        // A marked member below its full hit points is kept with the limited unit.
        sub.members[1].marked = true;
        let one = world.index_of(ids[1]).unwrap();
        world.unit_mut(one).hit_points = 49;
        let analysis = analyze(&world, &sub);
        assert_eq!(analysis.kept.members(), [1, 2], "by class: 1 before 3");
    }

    /// `FaceTile` (0045bcea) on tile (6, 6) for two close units: one coin drawn whatever the
    /// members, as a second world drawing it by hand shows; the order count raised by the two
    /// placed and again by the two ordered; each unit sent to its tile on the ring of least
    /// radius 1.0 round (6.5, 6.5), the arc π so the two stand opposite. A location in the grid's
    /// corner, where the map's diamond has no tile, gives way to the point (0045d347).
    #[test]
    fn a_sub_group_is_placed_in_a_ring_after_one_draw() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let ids = [2u16, 2].map(|class| world.spawn(1, class, 4.5, 4.5, None).unwrap());
        let mut sub = SubGroup::from(Head { location: (6, 6), ..Head::EMPTY });
        for id in ids {
            sub.members.push(Member { id, ..Member::default() });
        }
        let orders = face_leg(&mut world, (1, 0), &mut sub, Placing::Land);
        assert_eq!(orders, 4, "two placed, two ordered");
        assert_eq!(sub.leg, (6, 6), "the leg taken from the location");
        let goals = ids.map(|id| match world.unit(id).unwrap().order {
            Order::Move { goal } => goal,
            other => panic!("a move, not {other:?}"),
        });
        // Step π: the first at (−sin π, cos π) = (0, −1) from the centre, the second at (0, 1).
        assert_eq!(goals, [(6, 5), (6, 7)]);
        let next = world.random_integer(0, 1_000);
        assert_eq!(next_after_one_coin(), next, "exactly one draw");
        assert!(world.map().tile(10, 10).is_none(), "a corner of the grid");
        let mut off = SubGroup::from(Head { location: (10, 10), point: (5, 6), ..Head::EMPTY });
        let _ = face_leg(&mut world, (1, 0), &mut off, Placing::Land);
        assert_eq!(off.leg, (5, 6), "the point for a leg off the map");
    }

    /// Two marked close units, the first made anew this tick from one of class 1: the records
    /// still name the old, dead units (`AnalyzeUnits` 00451db0 reads the hit points of the unit
    /// at `+0x44`), so the first is of the kept, under its old class, and the ring of the other
    /// is a lone unit's, on the centre. `OrderUnit` (0045cbea) refuses a unit without hit
    /// points: only the other is sent, though both count as placed. NeoEE, sea game 842, tick
    /// 4,782: two bowmen upgraded that tick kept the goals they had.
    #[test]
    fn a_member_made_anew_this_tick_is_placed_as_the_old_unit_and_sent_nowhere() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let ids = [2u16, 2].map(|class| world.spawn(1, class, 4.5, 4.5, None).unwrap());
        let mut sub = SubGroup::from(Head { location: (6, 6), ..Head::EMPTY });
        for id in ids {
            sub.members.push(Member { id, marked: true, ..Member::default() });
        }
        let index = world.index_of(ids[0]).unwrap();
        world.queue_swap_from((1, 1), ids[0] + 90, ids[0]);
        world.unit_mut(index).rebuilt = true;
        let before = world.units()[crate::map::index(index)].order;
        let analysis = analyze(&world, &sub);
        assert_eq!(analysis.kept.members(), [0], "no hit points left");
        assert_eq!(analysis.kept.keys[0], 1, "its old class");
        assert_eq!(analysis.close.members(), [1], "the other as it is");
        let orders = face_leg(&mut world, (1, 0), &mut sub, Placing::Land);
        assert_eq!(orders, 3, "two placed, one ordered");
        assert_eq!(world.unit(ids[0]).unwrap().order, before, "the new unit goes on");
        let Order::Move { goal } = world.unit(ids[1]).unwrap().order else { panic!("a move") };
        assert_eq!(goal, (6, 6), "alone in its ring");
    }

    /// A second fixture's world that draws the coin by hand: its next draw.
    fn next_after_one_coin() -> u32 {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let _ = [2u16, 2].map(|class| world.spawn(1, class, 4.5, 4.5, None).unwrap());
        let _ = world.random_integer(0, 1);
        world.random_integer(0, 1_000)
    }
}

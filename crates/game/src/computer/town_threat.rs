//! The threat against a town (`EECPDefenseCommander::ComputeTownThreat` 004759ce, with the
//! hostile-army list `ListHostileArmiesNearTown` 00475270 that reads its records;
//! `notes/computer_players.md` 5.4.5), read in the disassembly.
//!
//! **The radius** **[sure]**: by the commander's difficulty (`player+0xba4`), its square 3025.0
//! (55 tiles) on easy for a human owner (slot 0x74 of the town's owner) and 225.0 (15) for a
//! computer one, 900.0 (30) on medium, 3025.0 on hard.
//!
//! **The hostile armies** **[sure: 00475a59..00475d72]**. Every player in slots 1 to the last
//! but the owner whose entry in the owner's war table (`+0x9e4`) is set is pushed, from the last
//! slot down, with a sum of 0. Each one's armies (the observer's file on it, from the last) add
//! their strength (`+0x78`) to its sum wherever they are. An army with strength inside the
//! town's hull (`FUN_0040dda4` on the town's `+0x20`) counts twice its strength (`fild`,
//! `fadd st, st`, `_ftol`); otherwise the squared distance `d²` from the hull's nearest
//! boundary point (slot 5) to the army's position (`FUN_0041210d`, integers summed by `fild` and
//! `fiadd`) must be below the radius², and the army counts `s + _ftol(d² / r² · s)` on the
//! stack, its strength and the distance's share of it.
//!
//! **Our own armies** **[sure: 00475d7b..00475ef0]**: the owner's, from the last. Inside the
//! hull one takes its strength away; outside, closer than 225.0 (`DAT_008279a8`), it takes away
//! `_ftol(d² · (1/225)f32 · s)` (`DAT_008279a4`), so a near army offsets little.
//!
//! **The threat** **[sure: 00475ef6..00475f4a]**: a sum below 1 is 0; else over the observer's
//! file on the owner, its threat totals `+0x50 + +0x54 + +0x58` (`fidiv`): 1.0 when they are 0
//! or the quotient is not below 1.0, else the quotient stored as `f32`.
//!
//! **The leader** **[sure: 00475f4d..00475fa4, the sort 00478b49 with 00479aac and 00479caf]**:
//! the pushed players sorted by their sums, greatest first, by insertion, so equal sums keep
//! the push order and the highest slot leads; the first's slot, written only when a player was
//! pushed (0 otherwise).
//!
//! **The records** (only when asked, as 00475270 asks) **[sure]**: a map from a point to a
//! record (`StdMapPointInsertUnique_00477f67`, keys ordered by y and then by x **descending**,
//! `FUN_00417aa4`). A counted army's key is the hull vertex nearest the point last held in the
//! function's point variable (slot 7, `GetNearestVertex` 00415dcf: the last vertex, then any
//! strictly nearer from the back): after a slot 5 call that is the army's boundary point, but an
//! army inside the hull makes no slot 5 call, so its key comes from the point the previous
//! army left (the key itself, or (0, 0) at first). A hostile army outside adds its
//! `_ftol(d² / r² · s)` to the record's hostile weight (`+0x28` of the node), one inside adds
//! `_ftol(1.5 s)` (`DAT_00827584`); our own outside army adds its offset to the own weight
//! (`+0x2c`); our own inside army makes none. A new record is built in the same stack slots each
//! time, so its other weight is whatever the last new record of the other kind left there: a
//! hostile record starts with an own weight of 0 (the own loop comes later), and an own record
//! with the hostile weight of the last hostile record made. Every record then takes the
//! leader's slot. `ListHostileArmiesNearTown` copies the records to a vector, sorts it, keeps the
//! first three and sorts it again: first by the hostile weight (00479604's `jg` at 004795fb and
//! 004797fc), then by the hostile weight less the own (00479859, 00479a8f), each greatest first
//! and by the library's sort. Its callers read the vector's count
//! (`EECPMilitaryAidPackage::Reinforce` 0048098a), its points in order
//! (`PositionGroupsAtGuardPosts` 00480eff, [`TownThreat::armies`]) and the map's records
//! (`RetaskExistingDefenseGroup` 00474835, the last; `Reinforce`, the sum). Past 16 records the
//! library's sort first partitions them ([`crate::stl_sort`]), so equals need not keep theirs.
//!
//! The hull is the Graham scan of the original (`rts_engine::points::Hull`), its nearest boundary
//! point slot 5's own (`herds::closest_on_hull`, 0041553f), and the armies those the observer's
//! file holds (`computer::intelligence`), kept between its updates as the original keeps them.
//! **[port]** The original's map of records grows; here one past [`RECORDS_MAX`] stops the game
//! rather than be left out. There is one at most for each corner of the town's hull.

use super::Difficulty;
use super::towns::Town;
use crate::scalar::X87;
use crate::world::{PLAYER_COUNT_MAX, World};

/// Records one threat keeps at most: distinct hull vertices near armies, 6 seen. A hull across the
/// widest town has some fifty corners.
pub const RECORDS_MAX: usize = 128;
/// The records `ListHostileArmiesNearTown` keeps after its first sort.
pub const LISTED_MAX: usize = 3;
/// Our own armies closer than this, squared, offset the threat (`DAT_008279a8`).
const OWN_REACH_SQUARED: f32 = 225.0;
/// The own offset's scale (`DAT_008279a4`, 1/225 as an `f32`).
const OWN_SCALE: f32 = f32::from_bits(0x3b91_a2b4);
/// An inside army's hostile weight in its record (`DAT_00827584`).
const INSIDE_WEIGHT: f32 = 1.5;
const _: () = assert!(LISTED_MAX < RECORDS_MAX, "the list keeps fewer than the map");
const _: () = assert!(OWN_SCALE > 0.004_444 && OWN_SCALE < 0.004_445, "about 1/225");

/// One record (0x1c bytes): its key, the hull vertex, and the weights summed under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub key: (i32, i32),
    /// The hostile weight (`+0x14`, the node's `+0x28`).
    pub hostile: i32,
    /// Our own armies' offset (`+0x18`, the node's `+0x2c`).
    pub own: i32,
}

/// A town's threat, its leading hostile player, and its records in key order.
#[derive(Clone, Copy, Debug)]
pub struct TownThreat {
    pub threat: f32,
    /// The leader's slot; 0 when nobody is hostile.
    pub leader: u8,
    records: [Record; RECORDS_MAX],
    count: usize,
}

impl TownThreat {
    /// The records, in the map's order: y up, then x down.
    pub fn records(&self) -> &[Record] {
        let records = &self.records[..self.count];
        assert!(records.windows(2).all(|w| before(w[0].key, w[1].key)), "in key order");
        assert!(self.count <= RECORDS_MAX, "bounded");
        records
    }

    /// The count of `ListHostileArmiesNearTown`'s vector: at most three.
    pub fn listed(&self) -> u32 {
        let listed = self.count.min(LISTED_MAX);
        assert!(listed <= self.count, "a part of the records");
        assert!(listed <= LISTED_MAX, "three at most");
        u32::try_from(listed).expect("three at most")
    }

    /// The points of `ListHostileArmiesNearTown`'s vector, in its order, and their count.
    pub fn armies(&self) -> ([(i32, i32); LISTED_MAX], usize) {
        let mut sorted = self.records;
        let sorted = &mut sorted[..self.count];
        greatest_first(sorted, |r| r.hostile);
        let count = self.count.min(LISTED_MAX);
        greatest_first(&mut sorted[..count], |r| r.hostile.wrapping_sub(r.own));
        let mut points = [(0, 0); LISTED_MAX];
        for (point, record) in points.iter_mut().zip(&sorted[..count]) {
            *point = record.key;
        }
        assert!(count <= LISTED_MAX, "three at most");
        assert!(count == self.listed() as usize, "the vector's count");
        (points, count)
    }

    /// The last record's hostile weight less its own (0 with none), as the re-task reads it.
    pub fn last_value(&self) -> i32 {
        let value = self.records().last().map_or(0, |r| r.hostile.wrapping_sub(r.own));
        assert!(self.count > 0 || value == 0, "no record, no value");
        value
    }

    /// Every record's hostile weight less its own, summed, as `Reinforce` sums them.
    pub fn net(&self) -> i32 {
        let net = self.records().iter().fold(0i32, |a, r| a.wrapping_add(r.hostile - r.own));
        assert!(self.count > 0 || net == 0, "no record, no sum");
        net
    }

    /// Adds `hostile` and `own` to the record at `key`, or makes one with `fresh`'s weights;
    /// returns whether it made one.
    fn add(&mut self, key: (i32, i32), (hostile, own): (i32, i32), fresh: Record) -> bool {
        let at = self.records[..self.count].iter().position(|r| !before(r.key, key));
        if let Some(at) = at.filter(|a| self.records[*a].key == key) {
            let record = &mut self.records[at];
            record.hostile = record.hostile.wrapping_add(hostile);
            record.own = record.own.wrapping_add(own);
            return false;
        }
        crate::room::place("threats to the towns", self.count, RECORDS_MAX);
        let at = at.unwrap_or(self.count);
        self.records.copy_within(at..self.count, at + 1);
        self.records[at] = Record { key, ..fresh };
        self.count += 1;
        assert!(self.count <= RECORDS_MAX, "bounded");
        assert_eq!(self.records[at].key, key, "the new record at its place");
        true
    }
}

/// The library's sort by `weight`, greatest first (004789d3 and 00478a8e, with 004795c4 and
/// 0047981a): up to sixteen records inserted, equals keeping their order, more partitioned.
fn greatest_first(records: &mut [Record], weight: fn(&Record) -> i32) {
    crate::stl_sort::sort(records, &|a: &Record, b: &Record| weight(a) > weight(b));
    assert!(records.len() <= RECORDS_MAX, "bounded");
    assert!(records.windows(2).all(|w| weight(&w[0]) >= weight(&w[1])), "greatest first");
}

/// The map's order (`FUN_00417aa4`): `a` before `b` when its y is less, or equal with its x
/// greater.
fn before(a: (i32, i32), b: (i32, i32)) -> bool {
    let less = a.1 < b.1 || (a.1 == b.1 && a.0 > b.0);
    assert!(!less || a != b, "a strict order");
    assert!(!less || a.1 <= b.1, "y first");
    less
}

/// The radius squared (`FUN_004759ce`'s first lines): by the commander's difficulty, and on
/// easy by whether the town's owner is a human.
pub fn radius_squared(difficulty: Difficulty, human_owner: bool) -> f32 {
    let squared = match difficulty {
        Difficulty::Easy if human_owner => 3025.0,
        Difficulty::Easy => 225.0,
        Difficulty::Medium => 900.0,
        Difficulty::Hard | Difficulty::Other => 3025.0,
    };
    assert!(squared >= 225.0, "at least 15 tiles");
    assert!(squared <= 3025.0, "at most 55 tiles");
    squared
}

/// `GetNearestVertex` (slot 7, 00415dcf): the last vertex, replaced from the back by any
/// strictly nearer; (0, 0) for an empty hull.
fn nearest_vertex(vertices: &[(i32, i32)], point: (i32, i32)) -> (i32, i32) {
    let Some(&last) = vertices.last() else { return (0, 0) };
    let squared = |v: (i32, i32)| rts_engine::points::squared(v, point);
    let mut best = last;
    for &vertex in vertices.iter().rev().skip(1) {
        if squared(vertex) < squared(best) {
            best = vertex;
        }
    }
    assert!(vertices.contains(&best), "a vertex");
    assert!(vertices.iter().all(|v| squared(*v) >= squared(best)), "none nearer");
    best
}

/// The vertex of `town`'s hull nearest `point` (slot 7).
pub(super) fn town_vertex(town: &Town, points: &[(i32, i32)], point: (i32, i32)) -> (i32, i32) {
    let (first, count) = (usize::from(town.hull_first), usize::from(town.hull_points));
    let vertex = nearest_vertex(&points[first..first + count], point);
    assert!(count > 0 || vertex == (0, 0), "an empty hull has none");
    assert!(first + count <= points.len(), "inside the points");
    vertex
}

/// The town's shape for the walk: its hull's vertices and box.
struct Shape<'a> {
    hull: rts_engine::points::Hull<'a>,
}

impl Shape<'_> {
    /// Whether the hull holds `point`, else the squared distance from its nearest boundary
    /// point, which becomes the function's point variable (`last`).
    fn measure(&self, point: (i32, i32), last: &mut (i32, i32)) -> Option<f64> {
        if self.hull.contains(point) {
            return None;
        }
        let boundary = crate::herds::closest_on_hull(self.hull.vertices(), point);
        *last = boundary;
        #[allow(clippy::cast_precision_loss, reason = "map distances are far below 2^53")]
        let squared = rts_engine::points::squared(boundary, point) as f64;
        assert!(squared >= 0.0, "a square");
        assert!(*last == boundary, "the point variable moved");
        Some(squared)
    }
}

/// `ComputeTownThreat` (004759ce) for `owner`'s `town` (its point set in `points`) as
/// `observer`'s commander sees it, with `radius_squared` from [`radius_squared`]; the records
/// are kept when `records` is set (`ListHostileArmiesNearTown`'s call).
pub fn town_threat(
    world: &World<'_>,
    (observer, owner): (u8, u8),
    (town, points): (&Town, &[(i32, i32)]),
    radius_squared: f32,
    records: bool,
) -> TownThreat {
    let shape = Shape { hull: super::towns::hull(town, points) };
    let mut found =
        TownThreat { threat: 0.0, leader: 0, records: [Record::default(); RECORDS_MAX], count: 0 };
    // The function's point variable and the last new record's weights (`[ebp-8]`,
    // `[ebp-0x50]`, `[ebp-0x4c]`).
    let mut last = (0i32, 0i32);
    let mut stale = (0i32, 0i32);
    let mut sum = 0i32;
    let mut hostiles = [(0u8, 0u32); PLAYER_COUNT_MAX];
    let mut pushed = 0usize;
    // The players in use alone (`DAT_009183cc`): a file is at war with its empty slots too, and
    // the last of them would lead where no army is on file.
    for other in (1..world.players_in_use()).rev() {
        if other != owner && world.player(other).is_some() && world.at_war(owner, other) {
            hostiles[pushed] = (other, 0);
            pushed += 1;
        }
    }
    // The armies as the observer's files keep them (`GetIntelligencePlayerFile` 0044471f).
    let on_file = |other: u8| {
        let count = super::intelligence::file(world, observer, other).armies;
        world.standing.of((observer, other), count).iter().rev()
    };
    for index in (0..pushed).rev() {
        for army in on_file(hostiles[index].0) {
            hostiles[index].1 = hostiles[index].1.wrapping_add(army.strength);
            if army.strength == 0 {
                continue;
            }
            let point = (i32::from(army.centre.0), i32::from(army.centre.1));
            let strength = X87::load_double(f64::from(army.strength));
            let (counted, weight) = match shape.measure(point, &mut last) {
                None => {
                    let inside = (strength * X87::load(INSIDE_WEIGHT)).truncate();
                    ((strength + strength).truncate(), inside)
                }
                Some(squared) if squared < f64::from(radius_squared) => {
                    let share = X87::load_double(squared) / X87::load(radius_squared) * strength;
                    let share = share.truncate();
                    (share.wrapping_add(signed(army.strength)), share)
                }
                Some(_) => continue,
            };
            sum = sum.wrapping_add(counted);
            if records {
                last = nearest_vertex(shape.hull.vertices(), last);
                let fresh = Record { key: last, hostile: weight, own: stale.1 };
                if found.add(last, (weight, 0), fresh) {
                    stale.0 = weight;
                }
            }
        }
    }
    for army in on_file(owner) {
        if army.strength == 0 {
            continue;
        }
        let point = (i32::from(army.centre.0), i32::from(army.centre.1));
        let Some(squared) = shape.measure(point, &mut last) else {
            sum = sum.wrapping_sub_unsigned(army.strength);
            continue;
        };
        if squared >= f64::from(OWN_REACH_SQUARED) {
            continue;
        }
        let strength = X87::load_double(f64::from(army.strength));
        let offset = (X87::load_double(squared) * X87::load(OWN_SCALE) * strength).truncate();
        sum = sum.wrapping_sub(offset);
        if records {
            last = nearest_vertex(shape.hull.vertices(), last);
            let fresh = Record { key: last, hostile: stale.0, own: offset };
            if found.add(last, (0, offset), fresh) {
                stale.1 = offset;
            }
        }
    }
    found.threat = ratio(world, (observer, owner), sum);
    found.leader = leader(&mut hostiles[..pushed]);
    assert!((0.0..=1.0).contains(&found.threat), "a capped threat");
    assert!(found.leader != owner || found.leader == 0, "nobody threatens itself");
    found
}

/// The threat from the sum (00475ef6..00475f4a): 0 below 1; else the sum over the observer's
/// file's threat totals, 1.0 when they are 0 or the quotient is not below 1.
fn ratio(world: &World<'_>, (observer, owner): (u8, u8), sum: i32) -> f32 {
    if sum < 1 {
        return 0.0;
    }
    let file = super::intelligence::file(world, observer, owner);
    let total = file.threat.iter().fold(0u32, |a, t| a.wrapping_add(*t));
    if total == 0 {
        return 1.0;
    }
    // `fidiv dword`: the total read as a signed integer.
    let total = f64::from(signed(total));
    let quotient = X87::load_double(f64::from(sum)) / X87::load_double(total);
    let threat = if quotient < X87::load(1.0) { quotient.store() } else { 1.0 };
    assert!(sum >= 1, "a positive sum");
    assert!(threat <= 1.0, "capped");
    threat
}

/// A `u32` read as the `i32` the original's integer instructions see.
#[allow(clippy::cast_possible_wrap, reason = "the same bits, as the original reads them")]
fn signed(value: u32) -> i32 {
    let signed = value as i32;
    assert_eq!(signed.to_ne_bytes(), value.to_ne_bytes(), "the same bits");
    assert!(signed >= 0 || value > 0x7fff_ffff, "negative only from the top half");
    signed
}

/// The leader (00478b49 over the pushed players): sorted by sum, greatest first, ties keeping
/// the push order (the highest slot first); the first's slot, 0 with nobody pushed.
fn leader(hostiles: &mut [(u8, u32)]) -> u8 {
    for i in 1..hostiles.len() {
        let mut j = i;
        while j > 0 && hostiles[j].1 > hostiles[j - 1].1 {
            hostiles.swap(j - 1, j);
            j -= 1;
        }
    }
    let leader = hostiles.first().map_or(0, |h| h.0);
    assert!(hostiles.windows(2).all(|w| w[0].1 >= w[1].1), "greatest first");
    assert!(hostiles.is_empty() || leader != 0, "a player leads");
    leader
}

#[cfg(test)]
mod sort_tests {
    use super::{Record, greatest_first};

    /// Past sixteen records the library partitions (004795c4), so equals change places, and the
    /// three armies kept of many equal ones are not the first three; up to sixteen they stay.
    #[test]
    fn equal_weights_are_partitioned_past_sixteen() {
        let order = |count: i32| {
            let mut records = [Record::default(); 17];
            for (record, at) in records.iter_mut().zip(0..) {
                record.key = (at, 0);
            }
            let count = usize::try_from(count).unwrap();
            greatest_first(&mut records[..count], |_| 5);
            records[..3].iter().map(|r| r.key.0).sum::<i32>()
        };
        assert_eq!(order(16), 3, "the first three");
        assert_ne!(order(17), 3, "others");
    }
}

#[cfg(test)]
mod tests {
    use super::{RECORDS_MAX, Record, TownThreat, radius_squared, town_threat};
    use crate::computer::Difficulty;
    use crate::computer::towns::{POINTS_MAX, TOWNS_MAX, Town, towns_with_points};
    use crate::world::tests::Fixture;

    /// Player 1's town is one building at (30, 30). Player 2, at war with it, has three
    /// soldiers (threat 4 each, strength 12) centred on (35, 58): 809 tiles squared from the
    /// town, so on medium (900) they count 12 + ⌊809 / 900 · 12⌋ = 22, and their record under
    /// the town's one vertex weighs 10. Player 3, also at war, has four soldiers just beyond the
    /// radius (901 tiles squared, strength 16), so they count nothing but it leads. Player 1's
    /// soldier on the town's tile takes its 4 away; one at (43, 30), beyond the first's army but
    /// 169 tiles squared off, takes ⌊169 · (1/225)f32 · 4⌋ = 3 and adds an own weight of 3 to
    /// the record. Over a file total of 30 the threat is 15 / 30 = 0.5.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn a_town_threat_weighs_distance_inside_and_own_armies() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        fixture.classes[1].threat_value = 4;
        let mut world = fixture.world(5);
        for other in [2, 3] {
            world.set_war(1, other, true);
            world.set_war(other, 1, true);
        }
        world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        for x in [34.5, 35.5, 36.5] {
            world.spawn(2, 1, x, 58.5, None).unwrap();
        }
        for y in [59.5, 60.5, 61.5, 62.5] {
            world.spawn(3, 1, 31.5, y, None).unwrap();
        }
        world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        world.spawn(1, 1, 43.5, 30.5, None).unwrap();
        world.intelligence[1][1].threat = [0, 26, 4];
        crate::computer::intelligence::muster_all(&mut world);
        let mut towns = [Town::default(); TOWNS_MAX];
        let mut points = [(0i32, 0i32); POINTS_MAX];
        assert_eq!(towns_with_points(&world, 1, &mut towns, &mut points), 1, "one town");
        let squared = radius_squared(Difficulty::Medium, false);
        let found = town_threat(&world, (1, 1), (&towns[0], &points), squared, true);
        assert_eq!(found.threat, 0.5);
        assert_eq!(found.leader, 3, "the strongest anywhere leads");
        assert_eq!(found.records(), &[Record { key: (30, 30), hostile: 10, own: 3 }]);
        assert_eq!((found.listed(), found.last_value(), found.net()), (1, 7, 7));
        let plain = town_threat(&world, (1, 1), (&towns[0], &points), squared, false);
        assert_eq!((plain.threat, plain.leader, plain.listed()), (0.5, 3, 0), "no records");
    }

    /// With nobody hostile there is no threat and no leader; equal sums lead from the highest
    /// slot, as the players are pushed from the last slot down and sorted stably.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn the_leader_is_the_highest_slot_of_equals() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        let mut world = fixture.world(5);
        world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        let mut towns = [Town::default(); TOWNS_MAX];
        let mut points = [(0i32, 0i32); POINTS_MAX];
        for other in [2, 3] {
            world.set_war(1, other, false);
        }
        towns_with_points(&world, 1, &mut towns, &mut points);
        let squared = radius_squared(Difficulty::Hard, false);
        let calm = town_threat(&world, (1, 1), (&towns[0], &points), squared, false);
        assert_eq!((calm.threat, calm.leader), (0.0, 0));
        for other in [2, 3] {
            world.set_war(1, other, true);
        }
        let tied = town_threat(&world, (1, 1), (&towns[0], &points), squared, false);
        assert_eq!((tied.threat, tied.leader), (0.0, 3), "no armies, the last slot leads");
    }

    /// The radius squared by difficulty: easy is 55 tiles for a human's town and 15 for a
    /// computer's, medium 30, hard 55.
    #[test]
    fn the_radius_follows_difficulty_and_owner() {
        assert_eq!(radius_squared(Difficulty::Easy, true), 3025.0);
        assert_eq!(radius_squared(Difficulty::Easy, false), 225.0);
        assert_eq!(radius_squared(Difficulty::Medium, true), 900.0);
        assert_eq!(radius_squared(Difficulty::Hard, false), 3025.0);
        assert_eq!(radius_squared(Difficulty::Other, false), 3025.0, "any other number");
    }

    /// `ListHostileArmiesNearTown`'s two sorts: the three of most hostile weight, then those by
    /// the weight less our own, equals in key order.
    #[test]
    fn the_listed_armies_are_sorted_twice() {
        let mut records = [Record::default(); RECORDS_MAX];
        for (at, (hostile, own)) in [(5, 0), (9, 8), (9, 0), (7, 0), (7, 0)].into_iter().enumerate()
        {
            records[at] = Record { key: (0, i32::try_from(at).unwrap()), hostile, own };
        }
        let threat = TownThreat { threat: 0.5, leader: 2, records, count: 5 };
        assert_eq!(threat.armies(), ([(0, 2), (0, 3), (0, 1)], 3), "9, 7 and 9 less 8");
        let few = TownThreat { count: 1, ..threat };
        assert_eq!(few.armies(), ([(0, 0), (0, 0), (0, 0)], 1), "one listed");
    }
}

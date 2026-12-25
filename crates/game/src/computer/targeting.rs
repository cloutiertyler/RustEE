//! How a unit of an attack sub-group picks its enemy (`EECPAttackSubGroupUnit`: `FindBestTarget`
//! slot 4 at 004620df, its score slot 2 at 00461854, `ScoreTarget` slot 9 at 00463173 and the
//! small slots 24 to 26; `notes/computer_players.md` 5.3), read in the decompilation and the
//! disassembly of the user's `Empire Earth.exe`.
//!
//! Every listed enemy the unit can hurt gets a score (slot 2) that weighs the family factor, the
//! integer `dbaiunittargeting` score, nearness, threat, damage, attack, counters and range. The
//! scores go into a multimap, highest first, the fighters' list before the rest; the best is
//! taken unless it beats the current target by less than 28, and a building that cannot move
//! or fight gives way to the first candidate that can.
//!
//! The candidate's kill counter (`Unit::kills`, `u+0x332`) counts as the original's does.
//!
//! The candidate's occupants (`u+0x70`, units carried in it), the class flags `+0x612` (walls,
//! dbunitset 9), `+0x61e` (objects 0x2f and 0x1cd..0x1d2) and `+0x5d4` bit 2 (by unit class)
//! are read as the class loader sets them (0061c35b).
//!
//! The last factor spreads a sub-group over its enemies: the candidate's crowding count
//! (`u+0x318`, `crate::crowding`) times 0.068, at most 0.98, takes its share off a positive
//! score (and adds it to a negative one), halved for an attacker of kind 10 or 20 in range.
//!
//! The candidates given up in the last 30 s are passed over, and the choice must pass the path
//! tests of `crate::computer::reach` (sub-sector, line of fire, route and firing spot), or the
//! next is taken.
//!
//! A task at a wonder weighs the candidates by whose they are ([`wonder_task`]).

use crate::units::Unit;
use crate::world::World;

/// The three `dbaiunittargeting` records: melee, short range and long range.
pub const ROWS: usize = 3;
/// A new target must beat the current one by this much (`DAT_008278f0`).
const SWITCH_MARGIN: f32 = 28.0;
/// The unit kind (`class+0x4cc`) that looks at buildings first and gains on `+0x61e` targets.
const KIND_SIEGE: i32 = 20;
/// The unit kind whose in-range targets score × 6.75 and whose retarget wait is shorter.
pub(super) const KIND_QUICK: i32 = 10;
/// The unit kind a target of which adds 8 (`+0x4cc == 3`).
const KIND_BONUS: i32 = 3;
/// The distance scale by row (`DAT_00827834`, `DAT_00827838`, `DAT_0082783c`).
const DISTANCE_SCALE: [f64; ROWS] = [256.0, 400.0, 576.0];
const _: () = assert!(ROWS == 3 && DISTANCE_SCALE[0] < DISTANCE_SCALE[2]);
const _: () = assert!(SWITCH_MARGIN > 0.0 && KIND_SIEGE != KIND_QUICK);

/// One `dbaiunittargeting` record as `FUN_004cef72` keeps it: words 0 and 2 to 9.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// Word 0: the candidate is attacking this unit.
    pub attacking_self: i32,
    /// Word 2: the candidate is within range.
    pub in_range: i32,
    /// Word 3: the candidate is faster (stats `+0xac`; the schema calls it hit points).
    pub faster: i32,
    /// Word 4: the candidate's attack is greater.
    pub stronger: i32,
    /// Word 5: the object the target scan takes at once (`crate::behavior`'s
    /// `target_scan`; 0, no object, as shipped).
    pub object: i32,
    /// Word 6: times the family factor.
    pub family: i32,
    /// Word 7: over the squared distance, for a candidate that is not a building.
    pub proximity: i32,
    /// Word 8: the candidate cannot move (speed 0; the schema calls it a dead target).
    pub stationary: i32,
    /// Word 9: the score that counts as a full commitment.
    pub commit: i32,
}

/// The three records of the 1.13 data, used until a caller loads the user's table.
pub const SHIPPED: [Row; ROWS] = [
    Row {
        attacking_self: 2,
        in_range: 50,
        faster: 1,
        stronger: 1,
        object: 0,
        family: 1,
        proximity: 50,
        stationary: -500,
        commit: 50,
    },
    Row {
        attacking_self: 15,
        in_range: 30,
        faster: 6,
        stronger: 6,
        object: 0,
        family: 1,
        proximity: 2,
        stationary: -500,
        commit: 15,
    },
    Row {
        attacking_self: 10,
        in_range: 50,
        faster: 4,
        stronger: 4,
        object: 0,
        family: 1,
        proximity: 0,
        stationary: -500,
        commit: 15,
    },
];

/// Reads `dbaiunittargeting`, which must hold exactly the three records (`FUN_004cef72`).
pub fn load(table: &[u8]) -> Result<[Row; ROWS], &'static str> {
    use db::generated::dbaiunittargeting::{RECORD_BYTES, Row as Record};
    let table = db::Table::parse(table, RECORD_BYTES).map_err(|_| "malformed")?;
    if table.count() != 3 {
        return Err("not three records");
    }
    let mut rows = [Row::default(); ROWS];
    for (position, row) in (0u32..).zip(rows.iter_mut()) {
        let record = table.record(position).and_then(Record::new).ok_or("a short record")?;
        if record.commit_score_threshold() == 0 {
            // Slot 2 divides by it.
            return Err("a zero commitment");
        }
        *row = Row {
            attacking_self: record.target_attacking_self_score(),
            in_range: record.target_in_range_score(),
            faster: record.target_hit_points_score(),
            stronger: record.target_attack_score(),
            object: record.priority_object_type(),
            family: record.family_multiplier_score(),
            proximity: record.proximity_score(),
            stationary: record.dead_target_score(),
            commit: record.commit_score_threshold(),
        };
    }
    assert!(rows.iter().all(|r| r.commit != 0), "every row divides");
    assert_eq!(rows.len(), ROWS, "three rows");
    Ok(rows)
}

/// What a score needs to know besides the two units: the rows, the task's player (the player
/// whose units score 10 more, `+0x11c`), and the sub-group's units (`+0x54`) and listed enemy
/// fighters (`+0x34`), whose ratio the crowding factor compares with the count.
#[derive(Clone, Copy)]
pub(super) struct Scorer<'r> {
    pub rows: &'r [Row; ROWS],
    pub enemy: Option<u8>,
    pub members: u32,
    pub fighters: u32,
    /// The land sub-group's breach point while it is in state 2002 (`+0x234`).
    pub breach: Option<(u16, u16)>,
    /// Whether the sub-group's active task is at a wonder (`+0x12c`, and `+0x118`'s tech node of
    /// kind 4).
    pub wonder: bool,
}

/// The attacker's row for `ScoreTarget`: melee when its range is at most 2, short when its range
/// is within its sight plus half a tile, long beyond.
fn score_row(world: &World<'_>, attacker: &Unit) -> usize {
    let stats = world.class_of(attacker);
    let row = if stats.range <= 2.0 {
        0
    } else if stats.range <= stats.line_of_sight + 0.5 {
        1
    } else {
        2
    };
    assert!(row < ROWS, "a row");
    assert!(row != 0 || stats.range <= 2.0, "melee by range");
    row
}

/// The attacker's row for slot 2: melee by the class flag (`+0x61a`), otherwise long when its
/// range passes its sight plus half a tile.
fn evaluate_row(world: &World<'_>, attacker: &Unit) -> usize {
    let stats = world.class_of(attacker);
    let row = if base(world, attacker).melee {
        0
    } else if stats.line_of_sight + 0.5 < stats.range {
        2
    } else {
        1
    };
    assert!(row < ROWS, "a row");
    assert!(row == 0 || !base(world, attacker).melee, "the flag decides melee");
    row
}

/// A unit's class as every player has it (`u+0x2c`): flags, kinds and counters.
fn base<'w>(world: &'w World<'_>, unit: &Unit) -> &'w crate::classes::Class {
    let class = &world.rules.classes[usize::from(unit.class)];
    assert!(usize::from(unit.class) < world.rules.classes.len(), "a class");
    assert_eq!(class.unit_class, world.class_of(unit).unit_class, "the same kind of class");
    class
}

/// The unit set of walls (`class+0x612`, set at 00621eb4 when the class is in dbunitset 9).
pub(crate) const WALL_SET: i32 = 9;
/// The classes whose `+0x61e` flag is set (0061ccc3): object 0x2f and objects 0x1cd to 0x1d2.
const FLAGGED_OBJECT: u16 = 0x2f;
const FLAGGED_OBJECTS: core::ops::RangeInclusive<u16> = 0x1cd..=0x1d2;
/// The unit classes (`+0x4b4`) whose class flag `+0x5d4` has bit 2 (0061ccec..0061cd84).
const BIT_TWO_CLASSES: [i32; 8] = [4, 8, 10, 14, 18, 21, 22, 27];
const _: () = assert!(FLAGGED_OBJECT < 0x1cd && BIT_TWO_CLASSES.len() == 8);

/// Whether a unit's class is a wall (`class+0x612`).
pub(crate) fn wall(world: &World<'_>, unit: &Unit) -> bool {
    let wall = world.rules.catalog.in_set(WALL_SET, unit.class);
    assert!(usize::from(unit.class) < world.rules.classes.len(), "a class");
    assert!(!wall || world.rules.catalog.in_set(WALL_SET, unit.class), "the same answer");
    wall
}

/// The class flag `+0x61e` (object 0x2f or 0x1cd..0x1d2, the class index standing for the
/// object id as the unit sets take it).
pub(crate) fn flagged(unit: &Unit) -> bool {
    let flagged = unit.class == FLAGGED_OBJECT || FLAGGED_OBJECTS.contains(&unit.class);
    assert!(!flagged || unit.class >= FLAGGED_OBJECT, "one of the flagged objects");
    assert!(!flagged || unit.class <= *FLAGGED_OBJECTS.end(), "one of the flagged objects");
    flagged
}

/// Units carried in `unit` (`u+0x70`, the occupant vector `LoadOccupant` 005e8715 fills): a
/// transport's passengers, and the airplanes an Airport or a carrier holds (their landing,
/// `FUN_00543b07`, loads them the same way). A class with no room holds nobody.
fn occupants(world: &World<'_>, unit: &Unit) -> u32 {
    if world.class_of(unit).transport_capacity == 0 {
        return 0;
    }
    let (count, _) = world.aboard(unit.id);
    assert!(count <= world.unit_count, "a passenger is a unit");
    assert!(world.unit(unit.id).is_some(), "a unit carries them");
    count
}

/// The family factor of `attacker`'s ammunition against `family`, with the handicap between the
/// owners (`FamilyDamageFactor_004d5f2c`): 0 against a class that takes no damage.
pub(crate) fn family_factor(world: &World<'_>, attacker: &Unit, family: i32, target: &Unit) -> f32 {
    if !world.damageable(target.class) {
        return 0.0;
    }
    let ammo = base(world, attacker).ammo_type;
    let handicap = world.handicap(attacker.owner, target.owner);
    let factor = world.rules.combat.family_fraction(family, ammo, handicap);
    assert!(factor.is_finite(), "a finite table");
    assert!(factor >= 0.0, "percentages are not negative");
    factor
}

/// The family factor `ScoreTarget` weighs (00463173): `a`'s ammunition against `a`'s own class, as
/// read, with the handicap between `a`'s owner and `t`'s, whose slots are the last arguments.
fn own_family_factor(world: &World<'_>, a: &Unit, t: &Unit) -> f32 {
    if !world.damageable(a.class) {
        return 0.0;
    }
    let class = base(world, a);
    let handicap = world.handicap(a.owner, t.owner);
    let factor = world.rules.combat.family_fraction(class.family, class.ammo_type, handicap);
    assert!(factor.is_finite(), "a finite table");
    assert!(factor >= 0.0, "percentages are not negative");
    factor
}

/// The integer score (`ScoreTarget`, slot 9, 00463173): 5, or the "attacking me" word plus 5;
/// then the words for in range, a stronger and a faster candidate, one that cannot move, the
/// proximity word over the squared tile distance to its footprint (not for buildings) and the
/// family word times the family factor of the attacker's ammunition against the attacker's own
/// family ([`own_family_factor`]).
pub(super) fn score_target(world: &World<'_>, rows: &[Row; ROWS], a: &Unit, t: &Unit) -> i32 {
    let row = rows[score_row(world, a)];
    let (mine, theirs) = (world.class_of(a), world.class_of(t));
    let factor = own_family_factor(world, a, t);
    let tile = nearest_footprint_tile(world, t, a.tile());
    let (ax, ay) = a.tile();
    let (dx, dy) = (i64::from(ax) - tile.0, i64::from(ay) - tile.1);
    #[allow(clippy::cast_precision_loss, reason = "a squared distance on a map, exact in f32")]
    let squared = (dx * dx + dy * dy) as f32;
    let squared = if squared <= 0.0 { 1.0 } else { squared };
    let mut score = if super::groups::aims_at(t, a.id) { row.attacking_self + 5 } else { 5 };
    if squared <= mine.range * mine.range {
        score += row.in_range;
    }
    if mine.attack < theirs.attack {
        score += row.stronger;
    }
    if mine.maximum_velocity < theirs.maximum_velocity {
        score += row.faster;
    }
    if theirs.maximum_velocity == 0.0 {
        score += row.stationary;
    }
    if !crate::units::is_building(base(world, t)) {
        score += truncate(f64::from(row.proximity) / f64::from(squared));
    }
    score += truncate(f64::from(row.family) * f64::from(factor));
    assert!(squared >= 1.0, "never a zero distance");
    assert!(factor >= 0.0, "a factor");
    score
}

/// `_ftol`: towards zero, saturating outside `i32`.
#[allow(clippy::cast_possible_truncation, reason = "the original's truncation")]
fn truncate(value: f64) -> i32 {
    assert!(!value.is_nan(), "a number");
    let whole = value as i32;
    assert!(value.abs() >= f64::from(whole.unsigned_abs()) || value.abs() > 2.0e9, "towards 0");
    whole
}

/// The tile of `unit`'s footprint nearest `from` (`NearestFootprintTile_0061680d`): its tile for
/// a one-tile object, else the anchor unless an edge tile, column by column, is strictly nearer.
pub(crate) fn nearest_footprint_tile(
    world: &World<'_>,
    unit: &Unit,
    from: (u32, u32),
) -> (i64, i64) {
    let size = world.class_of(unit).tile_size.clamp(1, 16);
    if size == 1 {
        let (x, y) = unit.tile();
        return (i64::from(x), i64::from(y));
    }
    let anchor = unit.corner(size);
    let anchor = (i64::from(anchor.0), i64::from(anchor.1));
    let from = (i64::from(from.0), i64::from(from.1));
    let side = i64::from(size);
    let distance = |(x, y): (i64, i64)| (from.0 - x).pow(2) + (from.1 - y).pow(2);
    let mut best = (anchor, distance(anchor));
    for x in anchor.0..anchor.0 + side {
        let edge = x == anchor.0 || x == anchor.0 + side - 1;
        for y in anchor.1..anchor.1 + side {
            if (edge || y == anchor.1 || y == anchor.1 + side - 1) && distance((x, y)) < best.1 {
                best = ((x, y), distance((x, y)));
            }
        }
    }
    assert!(best.1 <= distance(anchor), "never farther than the anchor");
    assert!((anchor.0..anchor.0 + side).contains(&best.0.0), "on the footprint");
    best.0
}

/// Squared distance between two units' positions (`UnitSquaredDistance2D_00406d5e`), which its
/// callers here divide or compare on the stack before any store.
fn squared_distance(a: &Unit, b: &Unit) -> f64 {
    let squared = super::analyzers::squared(b, a).double();
    assert!(squared >= 0.0, "a square");
    assert!(a.x.is_finite() && b.x.is_finite(), "placed units");
    squared
}

/// Slot 24 (00461768): 0 when the candidate's kind counters the attacker, 1 when the attacker's
/// kind counters the candidate, else 0.5 (`FUN_00409835` on each class's three counter kinds).
fn counter_value(world: &World<'_>, a: &Unit, t: &Unit) -> f64 {
    let counters = |class: &crate::classes::Class, other: &Unit| {
        let kind = base(world, other).unit_kind;
        kind != 0 && class.counter_kinds.contains(&kind)
    };
    let value = if counters(base(world, a), t) {
        0.0
    } else if counters(base(world, t), a) {
        1.0
    } else {
        0.5
    };
    assert!((0.0..=1.0).contains(&value), "a share");
    assert!(value == 0.0 || !counters(base(world, a), t), "the attacker's counters first");
    value
}

/// The base's action on an enemy (`AttackEnemyUnit`, 0x7e0).
const ATTACK_ACTION: u16 = 2016;
/// A Priest's action on an enemy (`ConvertEnemyUnit`, 0x7d4).
const CONVERT_ACTION: u16 = crate::behavior::priest::CONVERT_ENEMY_UNIT;

/// Whether `unit`'s record is a Priest's (`EECPASGUPriest`, vtable 00825708, with which the
/// MechPriest's 00825458 shares its overrides): the factory's kinds 6 and 7
/// ([`super::prophets::record_kind`]). A priest's unit class is not enough (004553e2..0045540c):
/// the object must be the Priest or a cyber (`+0x4b8` 1, `+0x622`). A Mech Tempest is of the
/// priest's unit class (13) and neither, so its record is the plain one and it is sent at an
/// enemy like any fighter.
pub(super) fn priest(world: &World<'_>, unit: &Unit) -> bool {
    let kind = super::prophets::record_kind(world, unit);
    let priest = matches!(kind, 6 | 7);
    assert!(!priest || crate::conversion::PRIEST_KINDS.contains(&world.class_of(unit).unit_class));
    assert!(unit.id != u32::MAX, "a real unit");
    priest
}

/// Whether `unit`'s record keeps the target its `FindBestTarget` chose and orders an attack on
/// it: any but a Priest's does when its class has action 2016 (0046286f); a Priest's keeps one
/// the Priest may convert (slot 4, 00409acd, disassembled: `FUN_0062d65d`, the class's slot 55)
/// and orders only with action 2004 in its
/// class's table (slot 5, 00409afe, where the base asks for 2016).
pub(super) fn priest_takes(world: &World<'_>, unit: &Unit, target: u32) -> bool {
    assert!(target != unit.id, "nobody aims at itself");
    if !priest(world, unit) {
        return world.table(unit).is_none_or(|t| t.action(ATTACK_ACTION).is_some());
    }
    let allowed = world.unit(target).is_some_and(|t| world.convertible(unit, t));
    // A unit no script drives has no table to ask **[port]**.
    let scripted = world.table(unit).is_none_or(|t| t.action(CONVERT_ACTION).is_some());
    assert!(!allowed || world.unit(target).is_some(), "a target there");
    allowed && scripted
}

/// Slots 25 and 26 (004617c3, 004617ec): the share of the candidate's hit points lost, and its
/// threat value over the attacker's (0 unless both are positive). A Priest's slot 25 (00409aaa,
/// disassembled) is the share left instead, so a Priest favors the whole.
fn damage_and_threat(world: &World<'_>, a: &Unit, t: &Unit) -> (f64, f64) {
    let full = world.class_of(t).hit_points;
    let left = if full == 0 { 1.0 } else { f64::from(t.hit_points) / f64::from(full) };
    let left = if 1.0 >= left { left } else { 1.0 };
    let damage = if priest(world, a) { left } else { 1.0 - left };
    let (mine, theirs) = (base(world, a).threat_value, base(world, t).threat_value);
    let threat = if mine > 0 && theirs > 0 { f64::from(theirs) / f64::from(mine) } else { 0.0 };
    assert!((0.0..=1.0).contains(&damage), "a share");
    assert!(threat >= 0.0, "a ratio");
    (damage, threat)
}

/// The score a candidate sorts by (slot 2, 00461854), 0 for one the attacker cannot hurt. Each
/// step rounds to `f32` where the original stores it; the steps between are kept in `f64`, the
/// nearest the port comes to the x87's extended precision.
pub(super) fn evaluate(world: &World<'_>, scorer: Scorer<'_>, a: &Unit, t: &Unit) -> f32 {
    let factor = family_factor(world, a, base(world, t).family, t);
    if factor <= 0.0 {
        return 0.0;
    }
    let row = evaluate_row(world, a);
    let mut p = store(f64::from(factor) * 9.0);
    let score = f64::from(score_target(world, scorer.rows, a, t));
    let commit = f64::from(scorer.rows[row].commit) * 3.0;
    let share = score / commit * 20.0;
    let share = if 20.0 >= share { share } else { 20.0 };
    p = store(share + f64::from(p));
    let far = squared_distance(a, t) / DISTANCE_SCALE[row];
    let far = if far >= 1.0 { 1.0 } else { far };
    p = store((1.0 - far) * 20.0 + f64::from(p));
    let (damage, threat) = damage_and_threat(world, a, t);
    let threat = threat * 0.5;
    let threat = if 1.0 >= threat { threat } else { 1.0 };
    p = store(threat * 8.0 + f64::from(p));
    p = store(damage * 8.0 + f64::from(p));
    p = attack_ratio(world, a, t, p);
    let counter = counter_value(world, a, t);
    // The candidate's kill counter (`u+0x332`) times 1/12 (`DAT_008278dc`), at most 1, is
    // added last, to the unstored sum (00461a28).
    let kills = f64::from(t.kills) * f64::from(1.0f32 / 12.0);
    let kills = if kills >= 1.0 { 1.0 } else { kills };
    p = store(kills + (counter * 12.0 + f64::from(p) + counter * 9.0));
    let p = bonuses(world, scorer, a, t, p);
    let p = multipliers(world, a, t, p);
    let p = if scorer.wonder { wonder_task(world, scorer, t, p) } else { p };
    let p = crowding(world, scorer, a, t, p);
    assert!(p.is_finite(), "a finite score");
    assert!(factor > 0.0, "a candidate the attacker hurts");
    p
}

/// The attack ratio's term: the candidate's attack over the attacker's, held to [0.01, 1.5],
/// times 9, when both are armed.
fn attack_ratio(world: &World<'_>, a: &Unit, t: &Unit, p: f32) -> f32 {
    let (mine, theirs) = (world.class_of(a).attack, world.class_of(t).attack);
    if mine == 0.0 || theirs == 0.0 {
        return p;
    }
    let ratio = f64::from(theirs) / f64::from(mine);
    let ratio = if ratio > 1.5 {
        1.5
    } else if ratio < f64::from(0.01f32) {
        f64::from(0.01f32)
    } else {
        ratio
    };
    let sum = store(ratio * 9.0 + f64::from(p));
    assert!(ratio > 0.0 && ratio <= 1.5, "held");
    assert!(sum.is_finite(), "finite");
    sum
}

/// The flat additions: area effects (5 for the candidate's, 10 for the attacker's), a target of
/// kind 3 (8), and one of the task's player or a player not hostile to it (10).
fn bonuses(world: &World<'_>, scorer: Scorer<'_>, a: &Unit, t: &Unit, mut p: f32) -> f32 {
    if world.class_of(t).area_effect > 1.0 {
        p += 5.0;
    }
    if world.class_of(a).area_effect > 1.0 {
        p += 10.0;
    }
    // A wall piece on the breach point of a land sub-group in 2002 (00461a8a): times 1.75, or
    // 0.25 when the score is below 0.
    if let Some(point) = scorer.breach.filter(|_| wall(world, t)) {
        let (x, y) = t.tile();
        if (x, y) == (u32::from(point.0), u32::from(point.1)) {
            p *= if p < 0.0 { 0.25 } else { 1.75 };
        }
    }
    if base(world, a).unit_kind == KIND_SIEGE && flagged(t) {
        p = store(f64::from(p) + 40.0);
    }
    let carried = occupants(world, t);
    if carried > 0 {
        p = store(f64::from(carried) * 5.0 + f64::from(p));
    }
    if base(world, t).unit_kind == KIND_BONUS {
        p += 8.0;
    }
    // The world's player counts as any other (00461b5a..00461ba0): with nobody hostile the
    // task names it (`PickRandomHostilePlayer` 0047d99a), and its own units score the 10.
    if let Some(enemy) = scorer.enemy {
        if t.owner == enemy || !world.at_war(t.owner, enemy) {
            p += 10.0;
        }
    }
    assert!(p.is_finite(), "finite");
    assert!(t.id != a.id, "two units");
    p
}

/// The factors: a building that cannot move and that the attacker does not counter scores × 0.4
/// (× 1.4 when negative); a candidate within range × 1.1 for melee, else, when positive, × 6.75
/// for kind 10 and × 1.4 for the rest.
fn multipliers(world: &World<'_>, a: &Unit, t: &Unit, mut p: f32) -> f32 {
    let target = base(world, t);
    let countered = {
        let kind = base(world, a).unit_kind;
        kind != 0 && target.counter_kinds.contains(&kind)
    };
    if crate::units::is_building(target) && target.maximum_velocity == 0.0 && !countered {
        p *= match (p >= 0.0, wall(world, t)) {
            (true, _) => 0.4,
            (false, true) => 2.1,
            (false, false) => 1.4,
        };
    }
    let range = world.class_of(a).range;
    if squared_distance(a, t) <= f64::from(range) * f64::from(range) {
        let bit_two = BIT_TWO_CLASSES.contains(&base(world, a).unit_class);
        if base(world, a).melee {
            p *= 1.1;
        } else if p > 0.0 || bit_two {
            p *= if base(world, a).unit_kind == KIND_QUICK { 6.75 } else { 1.4 };
        }
    }
    assert!(p.is_finite(), "finite");
    assert!(range >= 0.0, "a range");
    p
}

/// The factors of a task at a wonder (00461cc7..00461d66, read in the disassembly): another
/// wonder's score is tripled and made positive; then a unit of the task's player, or of one not
/// at war with it, scores 5 times as much (a tenth when not above 0), and anyone else's a quarter
/// (1.25 times when not above 0). One store, at the end.
fn wonder_task(world: &World<'_>, scorer: Scorer<'_>, t: &Unit, p: f32) -> f32 {
    let mut score = f64::from(p);
    if world.is_wonder(t) {
        score *= 3.0;
        score = if score < 0.0 { -score } else { score };
    }
    let theirs = scorer.enemy.is_some_and(|e| t.owner == e || !world.at_war(t.owner, e));
    let factor = match (theirs, score > 0.0) {
        (true, true) => 5.0f32,
        (true, false) => 0.1,
        (false, true) => 0.25,
        (false, false) => 1.25,
    };
    let scaled = store(score * f64::from(factor));
    assert!(scorer.wonder, "only for a task at a wonder");
    assert!(scaled.is_finite(), "finite");
    scaled
}

/// The share of the score a crowded candidate loses (`DAT_008278c4`) for each attack goal on it.
const CROWDING_SHARE: f32 = 0.068;
/// The most it loses (`DAT_008278c0`).
const CROWDING_MAX: f32 = 0.98;
const _: () = assert!(CROWDING_SHARE > 0.0 && CROWDING_SHARE < CROWDING_MAX && CROWDING_MAX < 1.0);

/// The crowding factor, last in slot 2 (00461d7a..00461ea5, disassembled): with a nonzero score
/// and a candidate whose count `c` (`u+0x318`) is positive, the share is `c × 0.068`; when the
/// sub-group's units per listed fighter `q` is below `c` the x87 takes `((c − q) + q) × 0.068`,
/// the same up to its rounding. An attacker of kind 10 or 20 reloads the share as stored to an
/// `f32` and, with the candidate in range, halves it. Held to 0.98, it scales a positive score
/// by `1 − share` and any other by `1 + share`; a score that comes to 0 becomes 1.
fn crowding(world: &World<'_>, scorer: Scorer<'_>, a: &Unit, t: &Unit, p: f32) -> f32 {
    if p == 0.0 || t.crowding == 0 {
        return p;
    }
    #[allow(clippy::cast_precision_loss, reason = "the count as the original stores it, an f32")]
    let count = f64::from(t.crowding as f32);
    let share = f64::from(CROWDING_SHARE);
    let mut crowd = if scorer.fighters == 0 {
        count * share
    } else {
        let per = f64::from(scorer.members) / f64::from(scorer.fighters);
        if per >= count { count * share } else { ((count - per) + per) * share }
    };
    let kind = base(world, a).unit_kind;
    if kind == KIND_QUICK || kind == KIND_SIEGE {
        let range = world.class_of(a).range;
        let stored = f64::from(store(crowd));
        let near = squared_distance(a, t) <= f64::from(range) * f64::from(range);
        crowd = if near { stored * 0.5 } else { stored };
    }
    if crowd >= f64::from(CROWDING_MAX) {
        crowd = f64::from(CROWDING_MAX);
    }
    let factor = if p > 0.0 { 1.0 - crowd } else { crowd + 1.0 };
    let scaled = store(factor * f64::from(p));
    let scaled = if scaled == 0.0 { 1.0 } else { scaled };
    assert!(crowd > 0.0 && crowd <= f64::from(CROWDING_MAX), "a share");
    assert!(scaled.is_finite(), "finite");
    scaled
}

/// A target that cannot move or fight (`FindBestTarget`'s test: a building whose class has
/// speed 0 and attack 0).
fn stationary(world: &World<'_>, unit: &Unit) -> bool {
    let class = base(world, unit);
    let still =
        crate::units::is_building(class) && class.maximum_velocity == 0.0 && class.attack == 0.0;
    assert!(!still || class.maximum_velocity == 0.0, "it cannot move");
    assert!(!still || class.unit_class >= 2, "a building");
    still
}

/// Entries the multimap can hold: every enemy of one list once.
const ENTRIES_MAX: usize = super::groups::ENEMIES_MAX;

/// One list's candidates as `FindBestTarget`'s multimap holds them, highest score first, and the
/// current target's entry when it is among them.
pub(super) struct Candidates {
    entries: [(f32, u32); ENTRIES_MAX],
    count: usize,
    held: Option<(f32, u32)>,
}

impl Candidates {
    /// Scores the enemies of `listed` for unit `unit` (its index and record) from the list's
    /// back: one given up (`IsTargetMarkedUnreachable_005ec9bb`, while neither has left its
    /// tile) or scoring 0 is passed over.
    pub(super) fn of(
        world: &mut World<'_>,
        scorer: Scorer<'_>,
        listed: &[u32],
        (index, unit): (u32, &Unit),
        current: Option<u32>,
    ) -> Candidates {
        #[allow(clippy::large_stack_arrays, reason = "a bounded list, no allocation")]
        let mut made = Candidates { entries: [(0.0, 0); ENTRIES_MAX], count: 0, held: None };
        assert!(listed.len() <= ENTRIES_MAX, "a bounded list");
        for id in listed.iter().rev() {
            let Some(at) = world.index_of(*id) else { continue };
            if world.marked_unreachable(index, at, true) {
                continue;
            }
            let target = world.units()[crate::map::index(at)];
            let score = evaluate(world, scorer, unit, &target);
            if score == 0.0 {
                continue;
            }
            if current == Some(*id) {
                made.held = Some((score, *id));
            }
            // Highest first, an equal score after those already in.
            let count = made.count;
            let place = made.entries[..count].iter().position(|(s, _)| score > *s);
            let place = place.unwrap_or(count);
            made.entries.copy_within(place..count, place + 1);
            made.entries[place] = (score, *id);
            made.count += 1;
        }
        assert!(made.count <= listed.len(), "an entry an enemy at most");
        made
    }

    /// The choice among those left ([`choose`]), and whether it is the current target; none
    /// with nothing left.
    pub(super) fn best(&self, world: &World<'_>) -> Option<(u32, bool)> {
        if self.count == 0 {
            return None;
        }
        let chosen = choose(world, &self.entries[..self.count], self.held);
        assert!(self.entries[..self.count].iter().any(|e| e.1 == chosen), "a candidate");
        Some((chosen, self.held.is_some_and(|h| h.1 == chosen)))
    }

    /// Takes `target` out (`TreeEraseAt`), its path test failed.
    pub(super) fn erase(&mut self, target: u32) {
        let count = self.count;
        let at = self.entries[..count].iter().position(|e| e.1 == target).expect("a candidate");
        self.entries.copy_within(at + 1..count, at);
        self.count -= 1;
        assert!(!self.entries[..self.count].iter().any(|e| e.1 == target), "listed once");
        assert!(self.held.is_none_or(|h| h.1 != target), "the current target is never tested");
    }
}

/// Whether a unit looks at its second list first (kind 20, 004620df's two passes).
pub(super) fn siege(world: &World<'_>, unit: &Unit) -> bool {
    let siege = base(world, unit).unit_kind == KIND_SIEGE;
    assert!(unit.alive, "a living unit looks");
    assert!(!siege || base(world, unit).unit_kind != KIND_QUICK, "one kind");
    siege
}

/// The choice among the sorted candidates (004620df's walk), given the current target's score.
fn choose(world: &World<'_>, entries: &[(f32, u32)], held: Option<(f32, u32)>) -> u32 {
    let (best_score, best) = entries[0];
    let still = |id: u32| world.unit(id).is_some_and(|u| stationary(world, u));
    let held_still = held.is_some_and(|(_, id)| still(id));
    let keep = |(score, id): (f32, u32)| {
        if best_score < score + SWITCH_MARGIN { id } else { best }
    };
    let chosen = match held {
        Some(current) if !still(best) && !held_still => keep(current),
        Some(current) if still(best) && held_still => {
            // Only a wall current giving way to a non-wall best compares scores (0046247c).
            let walls = |id: u32| world.unit(id).is_some_and(|u| wall(world, u));
            if !walls(best) && walls(current.1) { keep(current) } else { current.1 }
        }
        _ if still(best) => entries.iter().find(|(_, id)| !still(*id)).map_or(best, |e| e.1),
        _ => best,
    };
    assert!(entries.iter().any(|(_, id)| *id == chosen), "a candidate");
    assert!(entries.windows(2).all(|w| w[0].0 >= w[1].0), "highest first");
    chosen
}

/// A value stored to a 32-bit float (`fstp dword`), rounded to nearest.
#[allow(clippy::cast_possible_truncation, reason = "the original's store to f32")]
fn store(value: f64) -> f32 {
    let stored = value as f32;
    assert!(value.is_nan() == stored.is_nan(), "a number stays one");
    assert!(stored.is_finite() || !value.is_finite() || value.abs() > 3.0e38, "in range");
    stored
}

#[cfg(test)]
mod score_tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// A task at a wonder (00461cc7..00461d66): the wonder's score is tripled, made positive and,
    /// its owner being the task's, taken 5 times; another unit of that player 5 times, or a tenth
    /// when below 0; one of a player at war with the task's a quarter, or 1.25 times.
    #[test]
    fn a_wonder_task_weighs_by_owner() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let town = fixture.classes[4].tech_id;
        let tech = fixture.techs.iter_mut().find(|t| t.id == town).expect("the town's tech");
        tech.kind = crate::epochs::WONDER_KIND;
        let mut world = fixture.world(1);
        world.set_war(3, 2, true);
        let wonder = world.spawn(2, 4, 3.5, 8.5, None).unwrap();
        let guard = world.spawn(2, 1, 6.5, 3.5, None).unwrap();
        let other = world.spawn(3, 1, 8.5, 3.5, None).unwrap();
        let scorer = Scorer {
            rows: &SHIPPED,
            enemy: Some(2),
            members: 0,
            fighters: 0,
            breach: None,
            wonder: true,
        };
        let weighed = |id: u32, p: f32| wonder_task(&world, scorer, world.unit(id).unwrap(), p);
        assert_eq!([weighed(wonder, 2.0), weighed(wonder, -2.0)], [30.0, 30.0], "3 x 5");
        assert_eq!([weighed(guard, 2.0), weighed(guard, -2.0)], [10.0, -0.2], "5 or a tenth");
        assert_eq!([weighed(other, 2.0), weighed(other, -2.0)], [0.5, -2.5], "0.25 or 1.25");
    }

    /// `ScoreTarget`'s family word (00463173) takes the handicap between the two owners: with
    /// the target a human's, a computer's unit scores it lower on easy and higher on hard than
    /// on medium, though the percentage is its own class's.
    #[test]
    fn the_family_word_takes_the_owners_handicap() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        let mine = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let theirs = world.spawn(2, 1, 8.5, 3.5, None).unwrap();
        crate::crowding::tests::played_by_computer(&mut world, 1);
        let factors = [0u32, 1, 2].map(|level| {
            world.set_handicap_level(level);
            own_family_factor(&world, world.unit(mine).unwrap(), world.unit(theirs).unwrap())
        });
        assert!(factors[0] < factors[1], "weaker on easy: {factors:?}");
        assert!(factors[1] < factors[2], "stronger on hard: {factors:?}");
    }

    /// The squared distance is summed on the stack (00406d5e) and compared unrounded: one tile
    /// along and 1/8192 across is past a range of 1, though a single would hold exactly 1.
    #[test]
    fn a_distance_just_past_the_range_is_past_it() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        let a = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let b = world.spawn(2, 1, 4.5, 3.5 + 1.0 / 8192.0, None).unwrap();
        let squared = squared_distance(world.unit(a).unwrap(), world.unit(b).unwrap());
        assert!(squared > 1.0, "{squared}");
        #[allow(clippy::cast_possible_truncation, reason = "the rounding the test is about")]
        let single = squared as f32;
        assert!(single <= 1.0, "lost in a single");
    }

    /// An Airport's airplanes are on its occupant vector as a transport's passengers are
    /// (`LoadOccupant` 005e8715), and count for the score; a class with no room holds nobody.
    #[test]
    fn an_airports_airplanes_count_as_occupants() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[4].transport_capacity = 5;
        let mut world = fixture.world(1);
        let airport = world.spawn(2, 4, 3.5, 8.5, None).unwrap();
        let plane = world.spawn(2, 1, 8.5, 3.5, None).unwrap();
        let index = world.index_of(plane).unwrap();
        let aboard = world.unit_mut(index);
        (aboard.held, aboard.ferry) =
            (true, crate::transport::Ferry::Carried { transport: airport });
        world.moved(index);
        assert_eq!(occupants(&world, world.unit(airport).unwrap()), 1, "the airplane inside");
        assert_eq!(occupants(&world, world.unit(plane).unwrap()), 0, "no room");
    }
}

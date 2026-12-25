//! The calamity analyzers (`EECPASGUProphetCalamityAnalyzer*`, `notes/computer_players.md`
//! 5.6.1): how a computer player's prophet scores each power it could cast and what it would
//! cast it on. One analyzer stands for one power of the caster's class; the prophet's record
//! (`computer::prophets`) asks them in the class's own order and casts the best.
//!
//! Each analyzer has a precondition (slot 6), an evaluation (slot 5), whose first act is one
//! ranged draw, and a target search (slot 4, or 8 and 9 for the powers that score each target).
//! They read the sub-group's first enemy list (`+0x34`), each entry with its crowding count
//! (`+0xc`, the listed enemies within `sqrt(1.8)` tiles at the scan, `CountEnemyCrowding`
//! 0045eae7), and the list's makeup (`+0x130`, `TallyEnemyComposition` 00459a68): both are taken
//! at the scan and kept until the next, while enemies drop out of the list between them.
//!
//! | `dbcalamity` position | Analyzer | Evaluate | Target search | Precondition |
//! | --- | --- | --- | --- | --- |
//! | 3 | Earthquake | 0040a8e3 | 0040a48e | 0040bd68 |
//! | 4 | Hurricane | 0040b7a0 | 00408206 | 0040be06 |
//! | 7 | Plague | 0040b050 | 0040ad45 | 0040bdb7 |
//! | 8 | Famine | 0040b575 | 0040b2b8 | 0040bdb7 |
//! | 9 | Volcano | 0040a2fc | 0040a0c0 | 0040a260 |
//! | 10 | Fire | 0040ac26 | 0040a973 | 0040bd68 |
//! | 14, 20, 21, 22 | Morale | 0040b96b | 0040b850, 0040ba0d | 0040be89 |
//! | 13, cybers | Shield Battery | 004087ef | 004085ac, 004086c6 | 004b129c (always) |
//! | 15, cybers | Time Warp | 004072cd | 0040b850, 0040736f | 00408c1a |
//! | 16, cybers | Teleport | 00407810 | 004074c4, 004075de | 00408c1a |
//! | 17, cybers | Inferno | 00408052 | 00407ba7 | 00408cd7 |
//! | 18, cybers | Anti-matter storm | 004084a8 | 00408206 | 00408ce8 |
//! | 19, cybers | Nano virus | 00407ed7 | 00407ba7 | 00408cc6 |
//!
//! The scores' factors are applied one function at a time, each taking its argument as an `f32`
//! (stored by the caller) and computing on the stack.

use super::groups::{ENEMIES_MAX, MEMBERS_MAX, Member, SubGroup};
use crate::calamity::Class as Power;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// How near two listed enemies crowd each other, squared (`DAT_00827818`).
const CROWD_SQUARED: f32 = 1.8;

/// The kinds of enemy a sub-group's scan counts (`TallyUnitComposition_00459373`, the record at
/// `+0x130`): buildings, those with a wonder's tech, soldiers on foot (citizens, and units of
/// sets 113 and 110), cybers, ships, aircraft, bombers and fighters' kinds, nuclear bombers.
pub(super) const MAKEUP: usize = 8;
const BUILDINGS: usize = 0;
const WONDERS: usize = 1;
const FOOT: usize = 2;
const CYBERS: usize = 3;
const SHIPS: usize = 4;
const AIRCRAFT: usize = 5;
const BOMBERS: usize = 6;
const NUCLEAR: usize = 7;

/// The unit sets the tally's class flags copy (`+0x622`, `+0x61c`, `+0x61d`).
pub(super) const CYBER_SET: i32 = 56;
const FOOT_SETS: [i32; 2] = [113, 110];

/// Classes `+0x4b4` of citizens.
const CITIZEN_CLASSES: [i32; 2] = [6, 22];
/// The class of infantry the morale powers favour and the fighters Teleport does.
const MORALE_CLASS: i32 = 21;
const FIGHTER_CLASSES: [i32; 3] = [13, 14, 26];
/// The unit kind (`+0x4cc`) the scores favour, and the limited kind.
const FAVOURED_KIND: i32 = 3;
const LIMITED_KIND: i32 = 27;
/// The building class (`+0x4b4`) the tally counts.
const BUILDING_CLASS: i32 = 2;

/// One analyzer by the calamity it judges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Earthquake,
    Hurricane,
    Plague,
    Famine,
    Volcano,
    Fire,
    Morale,
    Shield,
    TimeWarp,
    Teleport,
    Inferno,
    AntiMatter,
    NanoVirus,
}

/// `CreateCalamityAnalyzer` (0040bc19; a cyber's 00408af5 adds its own six) for the power at
/// `dbcalamity` position `position`; `None` for a power no analyzer judges.
pub(super) fn kind_of(position: i32, cyber: bool) -> Option<Kind> {
    let kind = match position {
        13 if cyber => Kind::Shield,
        15 if cyber => Kind::TimeWarp,
        16 if cyber => Kind::Teleport,
        17 if cyber => Kind::Inferno,
        18 if cyber => Kind::AntiMatter,
        19 if cyber => Kind::NanoVirus,
        3 => Kind::Earthquake,
        4 => Kind::Hurricane,
        7 => Kind::Plague,
        8 => Kind::Famine,
        9 => Kind::Volcano,
        10 => Kind::Fire,
        14 | 20..=22 => Kind::Morale,
        _ => return None,
    };
    assert!((3..=22).contains(&position), "a power's position");
    assert!(cyber || !(15..=19).contains(&position), "the cybers' own");
    Some(kind)
}

/// `CountEnemyCrowding` (0045eae7): for each listed enemy, how many others stand within
/// `sqrt(1.8)` tiles of it.
pub(super) fn crowds(world: &World<'_>, listed: &[u32]) -> [u16; ENEMIES_MAX] {
    let mut counts = [0u16; ENEMIES_MAX];
    for (first, id) in listed.iter().enumerate() {
        let Some(one) = world.unit(*id) else { continue };
        for (second, other) in listed.iter().enumerate().skip(first + 1) {
            let Some(two) = world.unit(*other) else { continue };
            if squared(two, one) <= CROWD_SQUARED {
                counts[first] += 1;
                counts[second] += 1;
            }
        }
    }
    assert!(listed.len() <= ENEMIES_MAX, "a bounded list");
    assert!(counts.iter().all(|c| usize::from(*c) <= listed.len()), "each other once");
    counts
}

/// `TallyEnemyComposition` (00459a68): the makeup of the listed enemies.
pub(super) fn makeup(world: &World<'_>, listed: &[u32]) -> [u16; MAKEUP] {
    let mut counts = [0u16; MAKEUP];
    for unit in listed.iter().filter_map(|id| world.unit(*id)) {
        let class = world.class_of(unit);
        let set = |set: i32| world.rules.catalog.in_set(set, unit.class);
        if crate::flight::flies(class.unit_class) {
            counts[AIRCRAFT] += 1;
            counts[BOMBERS] += u16::from(matches!(class.unit_kind, 14 | 33));
            counts[NUCLEAR] += u16::from(class.unit_kind == 33);
        } else if crate::collision::on_water(class.unit_class) {
            counts[SHIPS] += 1;
        } else if class.unit_class == BUILDING_CLASS {
            counts[BUILDINGS] += 1;
            counts[WONDERS] += u16::from(world.is_wonder(unit));
        } else if CITIZEN_CLASSES.contains(&class.unit_class) {
            counts[FOOT] += 1;
        } else if set(CYBER_SET) {
            counts[CYBERS] += 1;
        } else if FOOT_SETS.iter().any(|s| set(*s)) {
            counts[FOOT] += 1;
        }
    }
    assert!(counts.iter().all(|c| usize::from(*c) <= listed.len()), "each enemy once");
    assert!(counts[WONDERS] <= counts[BUILDINGS], "a wonder is a building");
    counts
}

/// `UnitSquaredDistance2D_00406d5e` between two units, left on the stack.
pub(super) fn squared(unit: &Unit, other: &Unit) -> X87 {
    let (dy, dx) = (X87::load(unit.y) - other.y, X87::load(unit.x) - other.x);
    let sum = dy * dy + dx * dx;
    assert!(sum >= 0.0, "a square");
    assert!(sum.double().is_finite(), "on a map");
    sum
}

/// Whether `attacker` can hurt `target`: the target's class can be damaged (its slot 26) and
/// the family table as read (`DAT_008d200c`) is not 0 for the attacker's ammunition.
pub(super) fn hurts(world: &World<'_>, attacker: &Unit, target: &Unit) -> bool {
    let theirs = world.class_of(target);
    let fraction = world.rules.combat.family_fraction(
        theirs.family,
        world.class_of(attacker).ammo_type,
        crate::combat::Handicap::None,
    );
    let hurt = world.damageable(target.class) && fraction != 0.0;
    assert!(fraction.is_finite(), "a table entry");
    assert!(!hurt || fraction != 0.0, "the table lets it");
    hurt
}

/// Whether `class` counts the unit kind of `other` among its counter kinds
/// (`HasCounterKind_00409835`).
pub(super) fn counters(world: &World<'_>, class: u16, other: u16) -> bool {
    let kind = world.rules.classes[usize::from(other)].unit_kind;
    let listed = world.rules.classes[usize::from(class)].counter_kinds.contains(&kind);
    let countered = kind != 0 && listed;
    assert!(!countered || kind != 0, "kind 0 counters nothing");
    assert!(!countered || listed, "one of the three");
    countered
}

/// A unit's tile as the original keeps it (`+0x1c`, `+0x20`): its footprint's corner.
fn corner(world: &World<'_>, unit: &Unit) -> (i32, i32) {
    let size = world.class_of(unit).tile_size.clamp(1, 16);
    let (x, y) = unit.corner(size);
    let tile = (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"));
    assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
    assert!(size >= 1, "a footprint");
    tile
}

/// `IsUnitInOwnTown_00556a8c`: the last of its owner's towns whose hull holds `unit`'s tile.
fn own_town(world: &World<'_>, unit: &Unit) -> Option<usize> {
    let tile = corner(world, unit);
    let towns = world.town_list(unit.owner).towns().len();
    let found = (0..towns).rev().find(|t| world.town_hull_holds(unit.owner, *t, tile));
    assert!(found.is_none_or(|t| t < towns), "one of the towns");
    assert!(towns > 0 || found.is_none(), "no town, none holds it");
    found
}

/// *Castable*: the calamity class's slot 15 (`CanCastAtPoint_004afb76`, `CanCastOnUnit_004afd31`)
/// for the caster at `tile` and `target`, a unit's id: a living caster with the cost, a tile of
/// the map its player has explored, no immunity the class respects (`CanCast` 004a8952), and
/// the class's own slot 19: of the place (`World::calamity_place_fits`), or of the unit, which a
/// power cast on units refuses without one.
pub(super) fn castable(
    world: &World<'_>,
    caster: &Unit,
    power: &Power,
    (tile, target): ((i32, i32), Option<u32>),
) -> bool {
    let (Ok(x), Ok(y)) = (u16::try_from(tile.0), u16::try_from(tile.1)) else { return false };
    let on_map = world.map().tile(u32::from(x), u32::from(y)).is_some();
    let ready = caster.alive && caster.hit_points > 0 && caster.mana >= power.cost;
    let allowed = ready && on_map && world.cast_allowed(caster.owner, power, (x, y));
    let castable = allowed
        && if power.on_unit() {
            // Found by its id, a body too until it is deleted (0053b889); the class's slot 19
            // asks only its set.
            let target = target.and_then(|id| world.unit(id)).filter(|unit| !unit.deleted);
            target.is_some_and(|unit| world.unit_power_takes(power, caster.id, unit))
        } else {
            world.calamity_place_fits(caster.owner, power, (x, y))
        };
    assert!(!castable || on_map, "a tile of the map");
    assert!(!castable || caster.mana >= power.cost, "the cost held");
    castable
}

/// What the prophet's record hands its analyzers: the caster, its record's `+0x64` (the
/// volcano's factor), whether it is in danger (slot 12), and its sub-group.
#[derive(Clone, Copy)]
pub(super) struct Scene<'s> {
    pub caster: Unit,
    pub boldness: f32,
    pub danger: bool,
    pub sub: &'s SubGroup,
}

/// What an evaluation found: its score, and the unit and tile it would cast at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Choice {
    pub score: f32,
    pub target: u32,
    pub tile: (u16, u16),
}

/// One entry of a candidate list: the enemy, its crowding and its tile.
#[derive(Clone, Copy, Debug, Default)]
struct Candidate {
    id: u32,
    crowd: u16,
    tile: (i32, i32),
}

impl Candidate {
    /// Where a cast at it aims: its tile and the unit itself.
    fn aim(&self) -> ((i32, i32), Option<u32>) {
        assert!(self.id != u32::MAX, "a listed enemy");
        assert!(self.tile.0 >= 0 && self.tile.1 >= 0, "on the map");
        (self.tile, Some(self.id))
    }
}

/// A candidate list, consumed from its back.
#[derive(Clone, Copy)]
struct Candidates {
    list: [Candidate; ENEMIES_MAX],
    count: usize,
}

impl Candidates {
    fn all(&self) -> &[Candidate] {
        assert!(self.count <= ENEMIES_MAX, "a bounded list");
        assert_eq!(self.list.len(), ENEMIES_MAX, "a full array behind");
        &self.list[..self.count]
    }
}

/// The candidates' filters (the screens `CollectCandidates` takes).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    /// Every listed enemy (the screen 00409c5b without its set test).
    All,
    /// In the power's set (00409c5b).
    Affected,
    /// Crowded and in the set (00407e64).
    Crowded,
    /// A building in the set (0040a209).
    Building,
    /// A wonder in the set (0040a89d).
    Wonder,
    /// Reaching past a tile and in the set (0040b00c).
    Ranged,
    /// Of the favoured kind or reaching past a tile, and in the set (00407e8a).
    Marksman,
}

/// One analyzer at work: its kind and its power.
#[derive(Clone, Copy)]
pub(super) struct Analyzer {
    pub kind: Kind,
    pub power: Power,
}

impl Analyzer {
    /// Whether the power affects `unit`: the class's set (slot 7) holds its object
    /// (`FamilySetContains_0052bfa4`).
    pub(super) fn affects(&self, world: &World<'_>, unit: &Unit) -> bool {
        let held = world.rules.catalog.in_set(self.power.unit_set, unit.class);
        assert!(self.power.unit_set >= 0 || !held, "a set of the table");
        assert!(self.power.range >= 0.0, "a power's reach");
        held
    }

    /// [`castable`] for this analyzer's power.
    fn castable(
        &self,
        world: &World<'_>,
        caster: &Unit,
        (tile, target): ((i32, i32), Option<u32>),
    ) -> bool {
        let castable = castable(world, caster, &self.power, (tile, target));
        assert!(!castable || caster.alive, "a living caster");
        assert!(!castable || tile.0 >= 0 && tile.1 >= 0, "a tile");
        castable
    }

    /// `CollectCandidates` (00409e5f): the listed enemies from the last to the first that
    /// `filter` takes.
    fn collect(&self, world: &World<'_>, sub: &SubGroup, filter: Filter) -> Candidates {
        #[allow(clippy::large_stack_arrays, reason = "a bounded list, no allocation")]
        let mut found = Candidates { list: [Candidate::default(); ENEMIES_MAX], count: 0 };
        for at in (0..usize::from(sub.enemy_count)).rev() {
            let Some(unit) = world.unit(sub.enemies[at]) else { continue };
            let range = || world.kind(unit.owner, unit.class).range > 1.0;
            let class = world.class_of(unit);
            let taken = match filter {
                Filter::All | Filter::Affected => true,
                Filter::Crowded => sub.crowds[at] > 0,
                Filter::Building => crate::units::is_building(class),
                Filter::Wonder => world.is_wonder(unit),
                Filter::Ranged => range(),
                Filter::Marksman => class.unit_kind == FAVOURED_KIND || range(),
            };
            if taken && (filter == Filter::All || self.affects(world, unit)) {
                let tile = corner(world, unit);
                found.list[found.count] = Candidate { id: unit.id, crowd: sub.crowds[at], tile };
                found.count += 1;
            }
        }
        assert!(found.count <= usize::from(sub.enemy_count), "taken from the list");
        assert!(found.all().iter().all(|c| sub.listed().contains(&c.id)), "listed enemies");
        found
    }

    /// Consumes `list` from its back: the last candidate the power can be cast at.
    fn last_castable(
        &self,
        world: &World<'_>,
        caster: &Unit,
        list: &Candidates,
    ) -> Option<Candidate> {
        let found = list.all().iter().rev().find(|c| self.castable(world, caster, c.aim()));
        assert!(found.is_none() || list.count > 0, "found in the list");
        assert!(found.is_none_or(|c| c.tile.0 >= 0 && c.tile.1 >= 0), "a tile of the map");
        found.copied()
    }

    /// The two lists of the engaged searches, each sorted and consumed from its back: plague and
    /// famine (0040ad45, 0040b2b8) the crowded then the ranged, fire (0040a973) the crowded
    /// then the affected, inferno and nano virus (00407ba7) the crowded then the marksmen. The
    /// sort (`SortCandidatesByEngagement_0040d189`, and its copy 00409201) puts the most crowded
    /// first and, of equals, the farthest from the caster's tile.
    fn engaged(&self, world: &World<'_>, scene: &Scene<'_>, second: Filter) -> Option<Candidate> {
        let here = corner(world, &scene.caster);
        let away = |c: &Candidate| rts_engine::points::squared(c.tile, here);
        for filter in [Filter::Crowded, second] {
            let mut list = self.collect(world, scene.sub, filter);
            let count = list.count;
            crate::stl_sort::sort(&mut list.list[..count], &|a: &Candidate, b: &Candidate| {
                a.crowd > b.crowd || (a.crowd == b.crowd && away(a) > away(b))
            });
            if let Some(found) = self.last_castable(world, &scene.caster, &list) {
                assert!(filter == second || found.crowd > 0, "crowded");
                return Some(found);
            }
        }
        assert!(second != Filter::Crowded, "two lists");
        None
    }

    /// The cluster searches (the earthquake's second step 0040a48e, the hurricane's 00408206):
    /// the candidate standing on the cluster point, the last of them, when castable; else the
    /// unsorted list from its back.
    fn clustered(&self, world: &World<'_>, scene: &Scene<'_>, filter: Filter) -> Option<Candidate> {
        let list = self.collect(world, scene.sub, filter);
        if list.count == 0 {
            return None;
        }
        let point = cluster(list.all(), true);
        let standing = list.all().iter().rev().find(|c| c.tile == point).copied();
        assert!(standing.is_some(), "the snapped point is a candidate's tile");
        assert!(list.count <= ENEMIES_MAX, "a bounded list");
        standing
            .filter(|c| self.castable(world, &scene.caster, c.aim()))
            .or_else(|| self.last_castable(world, &scene.caster, &list))
    }

    /// The earthquake's search (0040a48e): with a wonder listed, the wonders by distance, the
    /// nearest first (`SortCandidatesByDistance_0040cee3`), from the back; else the cluster of
    /// buildings.
    fn shaken(&self, world: &World<'_>, scene: &Scene<'_>) -> Option<Candidate> {
        if scene.sub.makeup[WONDERS] > 0 {
            let here = corner(world, &scene.caster);
            let away = |c: &Candidate| rts_engine::points::squared(c.tile, here);
            let mut list = self.collect(world, scene.sub, Filter::Wonder);
            let count = list.count;
            crate::stl_sort::sort(&mut list.list[..count], &|a: &Candidate, b: &Candidate| {
                away(a) < away(b)
            });
            if let Some(found) = self.last_castable(world, &scene.caster, &list) {
                return Some(found);
            }
        }
        assert!(self.kind == Kind::Earthquake, "the earthquake's own");
        assert!(scene.sub.makeup[WONDERS] <= scene.sub.makeup[BUILDINGS], "wonders are buildings");
        self.clustered(world, scene, Filter::Building)
    }

    /// The volcano's search (0040a0c0): the buildings, scrambled by one draw when there are any,
    /// from the back.
    fn erupting(&self, world: &mut World<'_>, scene: &Scene<'_>) -> Option<Candidate> {
        let mut list = self.collect(world, scene.sub, Filter::Building);
        if list.count == 0 {
            return None;
        }
        let drawn = world.random_quotient().store();
        let start = crate::scalar::round_ties_even(drawn);
        let (count, before) = (list.count, list.list);
        let place = |at: usize| u32::try_from(at).expect("a bounded list");
        let mut order: [u32; ENEMIES_MAX] = core::array::from_fn(place);
        // `ScrambleCandidates_0040cfc7`.
        super::aid::scramble(&mut order[..count], u32::try_from(start).expect("0 or 1"));
        for (place, from) in list.list.iter_mut().zip(&order[..count]) {
            *place = before[crate::map::index(*from)];
        }
        assert!((0..=1).contains(&start), "a rounded fraction");
        assert_eq!(list.count, count, "the same buildings");
        self.last_castable(world, &scene.caster, &list)
    }

    /// Whether the analyzer may be evaluated (slot 2, the power's cost held, then slot 6).
    pub(super) fn ready(&self, world: &World<'_>, scene: &Scene<'_>) -> bool {
        if scene.caster.mana < self.power.cost {
            return false;
        }
        let (listed, units) = (usize::from(scene.sub.enemy_count), scene.sub.members.len());
        let makeup = &scene.sub.makeup;
        // *Crowded*: too few enemies for the sub-group's size, unless the caster is in danger.
        let enough = listed >= units || listed >= 5 || scene.danger;
        let ready = match self.kind {
            Kind::Earthquake | Kind::Fire => enough && makeup[BUILDINGS] > 0,
            Kind::Plague | Kind::Famine => enough && makeup[FOOT] > 0,
            Kind::Hurricane => enough && makeup[SHIPS] > 0,
            Kind::Volcano => {
                let last = scene.sub.listed().last().and_then(|id| world.unit(*id));
                enough
                    && (listed >= 9
                        || makeup[BUILDINGS] > 0
                        || choke_at(world, &scene.caster) != 0
                        || last.is_some_and(|u| own_town(world, u).is_some()))
            }
            Kind::Morale => listed > 1 || listed >= units || scene.danger,
            Kind::Shield => true,
            Kind::TimeWarp | Kind::Teleport => listed >= 3 || listed >= units,
            Kind::Inferno => makeup[FOOT] > 0,
            Kind::AntiMatter => makeup[AIRCRAFT] > 0,
            Kind::NanoVirus => makeup[CYBERS] > 0,
        };
        assert!(!ready || scene.caster.mana >= self.power.cost, "the cost held");
        assert!(units <= MEMBERS_MAX && listed <= ENEMIES_MAX, "bounded lists");
        ready
    }

    /// The evaluation (slot 5): the score and target, `None` for a score of 0. `skip` is the
    /// analyzer's flag `+0x34`, cleared first by the powers that use it and set when one finds
    /// its score too low: the next retreat test passes the analyzer over once.
    pub(super) fn evaluate(
        &self,
        world: &mut World<'_>,
        scene: &Scene<'_>,
        skip: &mut bool,
    ) -> Option<Choice> {
        let floor = match self.kind {
            Kind::NanoVirus => Some(0.35f32),
            Kind::Inferno => Some(0.45),
            Kind::AntiMatter => Some(0.5),
            _ => None,
        };
        let (score, found) = match self.kind {
            Kind::Morale | Kind::TimeWarp => return self.weigh(world, scene, skip),
            Kind::Shield | Kind::Teleport => return self.escort(world, scene, skip),
            Kind::Earthquake => {
                let drawn = world.random_range(0.35, 0.7);
                let mut score = X87::load(self.largest_town(
                    world,
                    scene,
                    self.homely(world, scene, drawn, 0.05),
                ));
                if scene.sub.makeup[WONDERS] > 0 {
                    score = score * 1.45;
                }
                (score.store(), self.shaken(world, scene))
            }
            Kind::Hurricane => {
                let score = world.random_range(0.6, 1.0);
                let score = fleet(scene.sub, score);
                let score = self.kills(world, scene, score, SHIPS);
                (score, self.clustered(world, scene, Filter::Affected))
            }
            Kind::Plague => {
                let drawn = world.random_range(0.45, 0.9);
                let score = self.homely(world, scene, drawn, 0.02);
                let score = citizens(world, scene.sub, score, 0.055);
                let score = self.crowded(world, scene.sub, score, 0.15);
                (score, self.engaged(world, scene, Filter::Ranged))
            }
            Kind::Famine => {
                let drawn = world.random_range(0.45, 0.9);
                let score = self.homely(world, scene, drawn, 0.05);
                let score = citizens(world, scene.sub, score, 0.035);
                let score = self.crowded(world, scene.sub, score, 0.25);
                (score, self.engaged(world, scene, Filter::Ranged))
            }
            Kind::Fire => {
                let drawn = world.random_range(0.75, 0.95);
                let score = self.homely(world, scene, drawn, 0.05);
                let score = self.crowded(world, scene.sub, score, 0.75);
                (score, self.engaged(world, scene, Filter::Affected))
            }
            Kind::Volcano => {
                let drawn = world.random_range_unrounded(0.45, 0.95);
                let score = (drawn * (X87::load(scene.boldness) + 0.65)).store();
                let score = self.homely(world, scene, score, 0.25);
                let score = self.choke(world, scene, score);
                let found = (score != 0.0).then(|| self.erupting(world, scene)).flatten();
                (score, found)
            }
            Kind::NanoVirus | Kind::Inferno => {
                let high = if self.kind == Kind::Inferno { 0.9 } else { 1.0 };
                let score = (world.random_range_unrounded(0.35, high) * 0.35f32).store();
                let mut score = self.homely(world, scene, score, 0.05);
                if self.kind == Kind::Inferno {
                    score = citizens(world, scene.sub, score, 0.025);
                }
                let score = self.crowded(world, scene.sub, score, 0.15);
                (score, self.engaged(world, scene, Filter::Marksman))
            }
            Kind::AntiMatter => {
                let score = (world.random_range_unrounded(0.25, 0.7) * 0.35f32).store();
                let score = aircraft(scene.sub, score);
                let score = self.kills(world, scene, score, AIRCRAFT);
                (score, self.clustered(world, scene, Filter::Affected))
            }
        };
        let low = floor.is_some_and(|floor| found.is_none() || score < floor);
        if floor.is_some() {
            *skip = low;
        }
        assert!(score.is_finite() && score >= 0.0, "a score");
        assert!(!low || floor.is_some(), "only some have a floor");
        found.filter(|_| !low && score > 0.0).map(|c| choice(score, c.id, c.tile))
    }

    /// `ScaleScoreInOwnTown` (0040a3a0, 00407f7b, 0040b0c0): times `factor` when the caster
    /// stands in one of its own towns.
    fn homely(&self, world: &World<'_>, scene: &Scene<'_>, score: f32, factor: f32) -> f32 {
        let home = own_town(world, &scene.caster).is_some();
        let scaled = if home { score * factor } else { score };
        assert!(factor > 0.0 && factor < 1.0, "a smaller score at home");
        assert!(home || scaled.to_bits() == score.to_bits(), "kept away from home");
        scaled
    }

    /// The earthquake's town factor (`FUN_0040a3cf`): times 1.35 when the first building
    /// candidate, the list's last building, stands in a town of its owner no other town of
    /// that owner outgrows (`+0x78`).
    fn largest_town(&self, world: &World<'_>, scene: &Scene<'_>, score: f32) -> f32 {
        let list = self.collect(world, scene.sub, Filter::Building);
        let largest = list.all().first().and_then(|c| world.unit(c.id)).is_some_and(|unit| {
            let towns = world.town_list(unit.owner).towns();
            own_town(world, unit)
                .is_some_and(|held| towns.iter().all(|town| town.size <= towns[held].size))
        });
        let scaled = if largest { score * 1.35 } else { score };
        assert!(!largest || list.count > 0, "a building stands there");
        assert!(scaled >= score, "never less");
        scaled
    }

    /// The most crowded affected enemy's count `c` (0040ac9d, 0040b186, 0040b668, 00407faa):
    /// times `c × factor + 1` when above 0.
    fn crowded(&self, world: &World<'_>, sub: &SubGroup, score: f32, factor: f32) -> f32 {
        let most = self.collect(world, sub, Filter::Crowded).all().iter().map(|c| c.crowd).max();
        let Some(most) = most else { return score };
        let scaled = ((X87::load(f32::from(most)) * factor + 1.0) * score).store();
        assert!(most > 0, "crowded");
        assert!(scaled >= score, "never less");
        scaled
    }

    /// The kill counters (`+0x332`) of the affected enemies, the candidates' last first, each
    /// added and stored (`FUN_0040b710`, `FUN_00408176`), when the scan counted any of `part`.
    fn kills(&self, world: &World<'_>, scene: &Scene<'_>, score: f32, part: usize) -> f32 {
        if scene.sub.makeup[part] == 0 {
            return score;
        }
        let list = self.collect(world, scene.sub, Filter::Affected);
        let kills = list.all().iter().rev().filter_map(|c| world.unit(c.id)).map(|u| u.kills);
        let sum = kills.fold(score, |sum, kills| f32::from(kills) + sum);
        assert!(sum >= score, "never less");
        assert!(part < MAKEUP, "a kind of enemy");
        sum
    }

    /// The volcano's choke point factor (`ApplyZoneFactor_00409ec0`): a caster in a choke point
    /// scores 1.75 times as much, and aims at the mean of the listed enemies' tiles, moved to
    /// the choke point's hull when outside it, and when that cannot be cast at, to a random
    /// tile of the choke point (one draw); 0 when that cannot either. The point is overwritten by
    /// the search that follows, so only the draw and the 0 are kept.
    fn choke(&self, world: &mut World<'_>, scene: &Scene<'_>, score: f32) -> f32 {
        let choke = choke_at(world, &scene.caster);
        if choke == 0 {
            return score;
        }
        let listed = self.collect(world, scene.sub, Filter::All);
        let mut tiles = listed;
        // The points are the list's own order; `collect` took it from the back.
        tiles.list[..listed.count].reverse();
        let aim = cluster(tiles.all(), false);
        let aim = super::guard_lists::choke_hull_point(world, choke, aim).unwrap_or(aim);
        if !self.castable(world, &scene.caster, (aim, None)) {
            let point = super::guard_lists::choke_random_point(world, choke);
            if !point.is_some_and(|p| self.castable(world, &scene.caster, (p, None))) {
                return 0.0;
            }
        }
        assert!(self.kind == Kind::Volcano, "the volcano's own");
        assert!(listed.count == usize::from(scene.sub.enemy_count), "every listed enemy");
        score * 1.75
    }

    /// The morale powers (0040b96b) and Time Warp (004072cd): one draw, then the best affected
    /// enemy by `worth` (0040b850; equal worths keep the first found, the list walked from the
    /// candidates' last). `draw × part + worth`, 0 and passed over when under the floor.
    fn weigh(&self, world: &mut World<'_>, scene: &Scene<'_>, skip: &mut bool) -> Option<Choice> {
        let drawn = world.random_range(0.45, 1.0);
        let list = self.collect(world, scene.sub, Filter::Affected);
        let mut best: Option<(f32, Candidate)> = None;
        for candidate in list.all().iter().rev() {
            let worth = self.worth(world, scene, candidate).store();
            if worth != 0.0 && best.is_none_or(|(held, _)| worth > held) {
                best = Some((worth, *candidate));
            }
        }
        let (part, floor) =
            if self.kind == Kind::Morale { (0.45f32, 0.12f32) } else { (0.35, 0.5) };
        let total = best.map_or(X87::load(0.0), |(w, _)| X87::load(drawn) * part + w);
        *skip = total < floor;
        assert!(total >= 0.0, "a score");
        assert!(best.is_none_or(|(w, _)| w != 0.0), "a worth");
        let (_, found) = best.filter(|_| !*skip)?;
        Some(choice(total.store(), found.id, found.tile))
    }

    /// A target's worth to the morale powers (0040ba0d) or Time Warp (0040736f): 0 when not
    /// castable; else its kills held to 27 (25) times 0.06 (0.04), plus shares for its kind,
    /// class and powers, one for kind 0 (the sub-group's `+0xb8`, which nothing sets, equals
    /// it), one for an enemy whose attack order is at a unit of the sub-group
    /// ([`attacked_by`]), more or less by whether that is the caster itself or a marked member,
    /// and its attack held to a share.
    fn worth(&self, world: &World<'_>, scene: &Scene<'_>, candidate: &Candidate) -> X87 {
        let Some(unit) = world
            .unit(candidate.id)
            .filter(|_| self.castable(world, &scene.caster, candidate.aim()))
        else {
            return X87::load(0.0);
        };
        let morale = self.kind == Kind::Morale;
        let class = world.class_of(unit);
        let (most, each) = if morale { (27, 0.06f32) } else { (25, 0.04) };
        let (powers, plain, own, marked) =
            if morale { (0.23f32, 0.33f32, 0.18f32, 0.23f32) } else { (0.2, 0.3, 0.13, 0.2) };
        let mut worth = f32::from(unit.kills.min(most)) * each;
        if class.unit_kind == FAVOURED_KIND {
            worth += 0.18;
        }
        if class.unit_class == MORALE_CLASS {
            worth += 0.1;
        }
        if class.casts_powers {
            worth += powers;
        }
        if class.unit_kind == 0 {
            worth += plain;
        }
        let share = match attacked_by(scene.sub, unit) {
            Some(m) if m.id == scene.caster.id => own,
            Some(m) if m.marked => marked,
            _ => 0.0,
        };
        let (scale, part) = if morale {
            (f32::from_bits(0x3b53_680d), 0.32f32)
        } else {
            (f32::from_bits(0x3b5a_740e), 0.3)
        };
        let attack = world.kind(unit.owner, unit.class).attack;
        assert!(worth >= 0.0, "shares only add");
        assert!(attack >= 0.0, "an attack");
        capped(X87::load(attack) * scale) * part + (X87::load(worth) + share)
    }

    /// Teleport (00407810) and the Shield Battery (004087ef): one draw, the enemy most worth it
    /// (004074c4, 004085ac: every listed enemy, whatever its class), then the sub-group's unit
    /// to send or shield (004075de, 004086c6), which becomes the target at the enemy's tile.
    fn escort(&self, world: &mut World<'_>, scene: &Scene<'_>, skip: &mut bool) -> Option<Choice> {
        let teleport = self.kind == Kind::Teleport;
        let drawn =
            if teleport { world.random_range(0.65, 1.0) } else { world.random_range(0.25, 0.7) };
        let list = self.collect(world, scene.sub, Filter::All);
        let mut enemy: Option<(f32, Candidate)> = None;
        for candidate in list.all().iter().rev() {
            let Some(unit) = world.unit(candidate.id).copied() else { continue };
            let worth = if !self.castable(world, &scene.caster, candidate.aim()) {
                0.0
            } else if teleport {
                teleport_worth(world, &scene.caster, &unit)
            } else {
                shield_worth(world, scene.sub, &unit).store()
            };
            if worth != 0.0 && enemy.is_none_or(|(held, _)| worth > held) {
                enemy = Some((worth, *candidate));
            }
        }
        let mut sent: Option<(f32, u32)> = None;
        if let Some((_, aimed)) = enemy {
            let target = world.unit(aimed.id).copied().expect("listed");
            for member in scene.sub.members.iter().rev() {
                let worth = if teleport {
                    self.teleported(world, scene, member, (&target, aimed.tile))
                } else {
                    self.shielded(world, scene, member, &target)
                };
                if worth != 0.0 && sent.is_none_or(|(held, _)| worth > held) {
                    sent = Some((worth, member.id));
                }
            }
        }
        let (share, floor) = if teleport { (0.35f32, 0.8f32) } else { (0.45, 0.05) };
        let total = enemy.zip(sent).map_or(X87::load(0.0), |((worth, _), (unit, _))| {
            let half = (X87::load(worth) * 0.35f32 + X87::load(drawn) * 0.35f32).store();
            X87::load(unit) * share + half
        });
        *skip = total < floor;
        assert!(sent.is_none() || enemy.is_some(), "sent at an enemy");
        assert!(total >= 0.0, "a score");
        let ((_, aimed), (_, unit)) = enemy.zip(sent).filter(|_| !*skip)?;
        Some(choice(total.store(), unit, aimed.tile))
    }

    /// Teleport's worth of a sub-group's unit (`IsUsableGroupUnit_0040772a`, then 00407a99): 0
    /// unless it stands, can hurt the enemy from beyond its range, is of the braver half
    /// (`+0x60`), casts no powers, is not of the limited kind, attacks, and can stand at the
    /// enemy's tile (004076b0).
    fn teleported(
        &self,
        world: &World<'_>,
        scene: &Scene<'_>,
        member: &Member,
        (target, tile): (&Unit, (i32, i32)),
    ) -> f32 {
        let Some(unit) = world.unit(member.id).filter(|u| stands(u)) else { return 0.0 };
        let class = world.class_of(unit);
        let stats = world.kind(unit.owner, unit.class);
        let away = squared(unit, target);
        let usable = hurts(world, unit, target)
            && X87::load(stats.range) * stats.range <= away
            && member.courage.value() >= 0.5
            && !class.casts_powers
            && class.unit_kind != LIMITED_KIND
            && class.attack != 0.0
            && self.lands(world, unit, target, tile);
        if !usable || unit.id == scene.caster.id {
            return 0.0;
        }
        let mut worth = X87::load(if class.unit_kind == FAVOURED_KIND { 0.0 } else { 0.2 });
        if class.melee {
            worth = X87::load((worth + 0.15f32).store());
        }
        worth = X87::load(farther(worth.store(), stats.range, away));
        if counters(world, target.class, unit.class) {
            worth = worth + 0.3f32;
        }
        assert!(stats.attack >= 0.0, "an attack");
        assert!(away >= 0.0, "a square");
        (capped(X87::load(stats.attack) * f32::from_bits(0x3b5a_740e)) * 0.35f32 + worth).store()
    }

    /// `CanPlaceUnitAt_004076b0`: the enemy's tile is passable to `unit`, or a place for it lies
    /// within the power's radius (`+0x3c`) of it (`FUN_0062e201`).
    fn lands(&self, world: &World<'_>, unit: &Unit, target: &Unit, tile: (i32, i32)) -> bool {
        let passes = world.class_of(unit).passes;
        let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return false };
        let passable = world.map().passable(x, y, &passes);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let rings = self.power.radius.clamp(0.0, 16.0) as u32;
        let search = crate::free_spot::Search {
            center: tile,
            size: i32::try_from(world.class_of(target).tile_size.clamp(1, 16)).expect("small"),
            rings,
            unchecked: true,
            own_tile: true,
            related: false,
        };
        let lands = passable || world.free_spot(unit, search).is_some();
        assert!(!passable || lands, "a passable tile is a place");
        assert!(self.kind == Kind::Teleport, "Teleport's own");
        lands
    }

    /// The Shield Battery's worth of a sub-group's unit (`FUN_004087bb`, then 004089f2): 0
    /// unless it stands and the power affects it; the caster itself only in danger. More for the
    /// favoured kind, for family 27 and, most, for the unit the enemy attacks.
    fn shielded(
        &self,
        world: &World<'_>,
        scene: &Scene<'_>,
        member: &Member,
        target: &Unit,
    ) -> f32 {
        let Some(unit) = world.unit(member.id).filter(|u| stands(u)) else { return 0.0 };
        if !self.affects(world, unit) || (unit.id == scene.caster.id && !scene.danger) {
            return 0.0;
        }
        let class = world.class_of(unit);
        let mut worth = if class.unit_kind == FAVOURED_KIND { 0.1f32 } else { 0.0 };
        if class.family == 27 {
            worth += 0.15;
        }
        if ordered_at(target) == Some(unit.id) {
            worth += 0.5;
        }
        assert!((0.0..1.0).contains(&worth), "three shares");
        assert!(self.kind == Kind::Shield, "the battery's own");
        worth
    }
}

/// A unit the sub-group may send: alive, on the map and not frozen (`+0x3c`, `+0x33b`, `+0x1c`).
fn stands(unit: &Unit) -> bool {
    let stands = unit.alive && unit.hit_points > 0 && !unit.held && !unit.frozen;
    assert!(!stands || unit.alive, "the living");
    assert!(!stands || !unit.held, "on the map");
    stands
}

/// The unit an attack order is at (`+0x1ec`'s `+0x30`, an `EEUGAttackUnit`).
fn ordered_at(unit: &Unit) -> Option<u32> {
    let at = match unit.order_goal().target {
        crate::behavior::Target::Unit { id, .. } => Some(id),
        _ => None,
    };
    assert!(at != Some(u32::MAX), "a real id");
    assert!(at.is_none() || unit.order_goal().target != crate::behavior::Target::None);
    at
}

/// `FindMemberByUnit`: the sub-group's record of unit `id`.
fn member_of(sub: &SubGroup, id: u32) -> Option<&Member> {
    let found = sub.members.iter().find(|m| m.id == id);
    assert!(sub.members.len() <= MEMBERS_MAX, "a bounded sub-group");
    assert!(found.is_none_or(|m| m.id == id), "its own record");
    found
}

/// The sub-group's record of the unit that `unit`'s order (`+0x1ec`) attacks (0045cf87, the
/// sub-group's slot 61): none for an order that is no attack, or at a unit of another group.
fn attacked_by<'s>(sub: &'s SubGroup, unit: &Unit) -> Option<&'s Member> {
    let aimed = ordered_at(unit);
    let found = aimed.and_then(|id| member_of(sub, id));
    assert!(found.is_none() || aimed.is_some(), "an attack");
    assert!(found.is_none_or(|m| Some(m.id) == aimed), "the one attacked");
    found
}

/// A value held to 1 as the scores do: 1.0 or more becomes 1.
fn capped(value: X87) -> X87 {
    let held = if value >= 1.0 { X87::load(1.0) } else { value };
    assert!(held <= 1.0, "at most 1");
    assert!(value >= 1.0 || held == value, "kept under it");
    held
}

/// The distance share of 00407901 and 00407a99: with twice `range` (not 0) at most the squared
/// distance `away`, `0.35 × (1 − 2 range ÷ away)`, the share held between 0.1 and 1, is added to
/// `worth`.
fn farther(worth: f32, range: f32, away: X87) -> f32 {
    let twice = X87::load(range) + range;
    if !(twice <= away && twice != 0.0) {
        return worth;
    }
    let share = capped(X87::load(1.0) - twice / away);
    let share = if share <= 0.1f32 { X87::load(0.1) } else { share };
    let sum = (share * 0.35f32 + worth).store();
    assert!(sum >= worth, "never less");
    assert!(share <= 1.0, "a share");
    sum
}

/// Teleport's worth of an enemy (00407901), castable already: its kills held to 25 times 0.05,
/// shares for the favoured kind, for powers, for the fighting classes and for splash (`+0xa0`
/// above 1), the distance share by the caster's range, and one when it reaches the caster.
fn teleport_worth(world: &World<'_>, caster: &Unit, unit: &Unit) -> f32 {
    let class = world.class_of(unit);
    let stats = world.kind(unit.owner, unit.class);
    let mut worth = f32::from(unit.kills.min(25)) * 0.05;
    if class.unit_kind == FAVOURED_KIND {
        worth += 0.2;
    }
    if class.casts_powers {
        worth += 0.25;
    }
    if FIGHTER_CLASSES.contains(&class.unit_class) {
        worth += 0.15;
    }
    if stats.area_effect > 1.0 {
        worth += 0.18;
    }
    let away = squared(caster, unit);
    worth = farther(worth, world.kind(caster.owner, caster.class).range, away);
    if away <= X87::load(stats.range) * stats.range {
        worth += 0.15;
    }
    assert!(worth >= 0.0, "shares only add");
    assert!(unit.id != caster.id, "an enemy");
    worth
}

/// The Shield Battery's worth of an enemy (004088e4), castable already: its kills held to 15
/// times 0.05, and while it attacks a unit of the sub-group 0.05 more, and 0.3 for a marked one.
/// Without a current goal (`+0x1f0`) or such an attack, the kills alone.
fn shield_worth(world: &World<'_>, sub: &SubGroup, unit: &Unit) -> X87 {
    let kills = X87::load(f32::from(unit.kills.min(15))) * 0.05f32;
    if !unit.goal.is_some() {
        return kills;
    }
    // Stored before the rest is added.
    let worth = X87::load(kills.store());
    let aimed = ordered_at(unit).filter(|id| world.unit(*id).is_some());
    let worth = match aimed.and_then(|id| member_of(sub, id)) {
        Some(member) if member.marked => worth + 0.05f32 + 0.3f32,
        Some(_) => worth + 0.05f32,
        None => worth,
    };
    assert!(worth >= 0.0, "shares only add");
    assert!(aimed.is_none_or(|id| id != unit.id), "nobody attacks itself");
    worth
}

/// The hurricane's tally factor (`ApplyTallyFactor` 0040b813): times `0.28 × ships` when the
/// scan counted any and enemies are still listed.
fn fleet(sub: &SubGroup, score: f32) -> f32 {
    let ships = sub.makeup[SHIPS];
    if ships == 0 || sub.enemy_count == 0 {
        return score;
    }
    let scaled = (X87::load(f32::from(ships)) * 0.28f32 * score).store();
    assert!(scaled.is_finite(), "a score");
    assert!(usize::from(ships) <= ENEMIES_MAX, "a tally of the list");
    scaled
}

/// The anti-matter storm's tally (`FUN_00408550`): with aircraft listed, 0.05 for each, 0.1 for
/// each bomber and 0.3 for each nuclear one, added on the stack.
fn aircraft(sub: &SubGroup, score: f32) -> f32 {
    let count = |part: usize| X87::load(f32::from(sub.makeup[part]));
    if sub.makeup[AIRCRAFT] == 0 {
        return score;
    }
    let mut sum = count(AIRCRAFT) * 0.05f32 + score;
    if sub.makeup[BOMBERS] > 0 {
        sum = count(BOMBERS) * 0.1f32 + sum;
    }
    if sub.makeup[NUCLEAR] > 0 {
        sum = count(NUCLEAR) * 0.3f32 + sum;
    }
    assert!(sub.makeup[NUCLEAR] <= sub.makeup[BOMBERS], "nuclear bombers bomb");
    assert!(sum >= score, "never less");
    sum.store()
}

/// The citizens' factor (`FUN_0040b115`, `FUN_0040b5f7`, `FUN_00408105`): times `t × factor + 1`
/// with `t` listed citizens, when any.
fn citizens(world: &World<'_>, sub: &SubGroup, score: f32, factor: f32) -> f32 {
    let count = sub
        .listed()
        .iter()
        .filter_map(|id| world.unit(*id))
        .filter(|u| CITIZEN_CLASSES.contains(&world.class_of(u).unit_class))
        .count();
    if count == 0 {
        return score;
    }
    let count = f32::from(u16::try_from(count).expect("a bounded list"));
    let scaled = ((X87::load(count) * factor + 1.0) * score).store();
    assert!(scaled >= score, "never less");
    assert!(factor > 0.0, "a share each");
    scaled
}

/// The choke point at `unit`'s tile (`GetZoneAtObjectPoint_0040dd52`), 0 for none.
fn choke_at(world: &World<'_>, unit: &Unit) -> u16 {
    let (x, y) = corner(world, unit);
    let tile = (u32::try_from(x).expect("a tile"), u32::try_from(y).expect("a tile"));
    let choke = world.choke_point_at(tile);
    assert!(choke <= world.choke_points().count(), "one of the table");
    assert!(tile.0 < world.map().side() && tile.1 < world.map().side(), "a tile of the map");
    choke
}

/// `FindCalamityClusterPoint_00409065`: the mean of the tiles, `x ÷ n` added from the last to
/// the first and stored each time, then truncated; with `snap`, the candidate tile nearest it,
/// the scan running down with `<=`.
fn cluster(list: &[Candidate], snap: bool) -> (i32, i32) {
    assert!(!list.is_empty(), "tiles to average");
    assert!(list.len() <= ENEMIES_MAX, "a bounded list");
    let count = f32::from(u16::try_from(list.len()).expect("a bounded list"));
    let (mut x, mut y) = (0.0f32, 0.0f32);
    #[allow(clippy::cast_precision_loss, reason = "tiles under 512")]
    for candidate in list.iter().rev() {
        x = (X87::load(candidate.tile.0 as f32) / count + x).store();
        y = (X87::load(candidate.tile.1 as f32) / count + y).store();
    }
    let mean = (X87::load(x).truncate(), X87::load(y).truncate());
    if !snap || list.iter().any(|c| c.tile == mean) {
        return mean;
    }
    let mut best = (i64::MAX, mean);
    for candidate in list.iter().rev() {
        let away = rts_engine::points::squared(candidate.tile, mean);
        if away <= best.0 {
            best = (away, candidate.tile);
        }
    }
    best.1
}

/// A found target as a choice.
fn choice(score: f32, target: u32, tile: (i32, i32)) -> Choice {
    let tile = (u16::try_from(tile.0).expect("on the map"), u16::try_from(tile.1).expect("on it"));
    assert!(score > 0.0, "a score above 0");
    assert!(target != u32::MAX, "a unit");
    Choice { score, target, tile }
}

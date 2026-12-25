//! The unit selector (`EECPUnitSelector`, `SelectUnits` 00494f0d; `notes/computer_players.md`
//! 4.4): how a batch of units splits across air, sea and land, and which classes fill it.
//!
//! In the original's order: the target's file and its own are refreshed; the shares are drawn
//! (`FUN_00495033`: air from epoch 9, sea on maps with water, land the rest) and split into
//! counts against the population target (`FUN_00473ce2`); a count no class can fill moves to
//! one shuffled eligible type (`FUN_00494b46`); counter picks answer what the target fields, air
//! then sea then land (`FUN_0049352a`); the air and sea counts left go to the player's air and
//! sea favorites or a random candidate (`FUN_00492faa`), and the land count is left for the land
//! soldier.
//!
//! An attack group's size is held to the military room, and the units its defending groups hold
//! make up what is over it (`computer::reuse`).
//!
//! The target's classes are those its file counted at its last refresh. The pool's classes at
//! hand (`+0x64`, `computer::at_hand`) are asked before a draw. A stand-in, marked: the
//! buildable map's heroes and transports score no counter kind.

use super::at_hand::AtHand;
use super::intelligence::{AIR, File, LAND, MOVEMENTS, SEA};
use super::{Computer, Computers};
use crate::classes::CLASS_COUNT_MAX;
use crate::scalar::X87;
use crate::world::World;

/// Unit kinds the scores cover; kinds beyond are never scored.
const KINDS: usize = 64;
/// The kind whose classes go to the specialized list (submarines, flame throwers and the like).
const SPECIALIZED_KIND: i32 = 3;
/// Siege and artillery kinds, held to attribute 119's share of the land count.
const SIEGE_KINDS: [i32; 2] = [20, 16];
/// Classes never selected: the priest and the prophet (class ids).
pub(super) const NEVER_IDS: [u16; 2] = [1, 216];
/// Limited units' kind, and the good-counter set that keeps classes of older epochs.
const LIMITED_KIND: i32 = 27;
const GOOD_COUNTERS: i32 = 128;
/// The unit classes with the land flag (`class+0x5d4` bit 1) that move: the land units, the
/// citizens, the priests and prophets, and the heroes.
const WALKERS: [i32; 4] = [5, 6, 13, 23];
/// The unit classes the buildable screen lists (`class+0x4b4`, 0042db13..0042db51).
const BUILDABLE_CLASSES: [i32; 14] = [3, 4, 5, 7, 8, 10, 13, 14, 15, 16, 17, 18, 21, 23];
/// The family the screens refuse (`+0x4c4` 0x16, the mines').
const MINE_FAMILY: i32 = 0x16;
/// The aircraft carriers (objects 0x7e and 0x7f), which train their own airplanes.
const CARRIERS: [u16; 2] = [0x7e, 0x7f];
/// The most picks one request makes of a movement type (port-only bound): more than the picks
/// a group of every unit a sub-group holds asks for.
pub(super) const PICKS_MAX: usize = super::groups::SLOTS_MAX;
const _: () = assert!(PICKS_MAX >= super::groups::MEMBERS_MAX, "a pick for every place");
/// The runs of a general list: the classes taken, six at most, and the medics met.
const RUNS_MAX: usize = PICKS_MAX + 6;
/// The medics' unit set (`class+0x624`) and the cybers' (`+0x622`), which do not count as them.
const HEALER_SET: i32 = 129;
const CYBER_SET: i32 = crate::conversion::CYBER_SET;
/// Classes and counts one selection hands back at most.
pub(super) const SELECTED_MAX: usize = PICKS_MAX * MOVEMENTS + 9;
/// The population a player without a cap is sized against (as the economy plans).
const POPULATION_DEFAULT: u32 = 75;
/// Water tiles above which the sea can take a moved count (`FUN_00494b46`: `100 <` the count).
const SEA_WATER_MIN: u32 = 100;
/// The sum of a strategy's shares that says they are preset (00825238).
const SHARES_PRESET: f32 = 100.0;
const _: () = assert!(SELECTED_MAX > PICKS_MAX && SEA_WATER_MIN > 0);

/// The list a class is a candidate in (`CollectCandidates_00494d39`, disassembled, on the class
/// flags `+0x5d4` and slot 23): a flier that is no helicopter is the air's; else a class on water
/// the sea's; else a walker or a helicopter the land's. A transport (`IsTransportContainerKind_
/// 00404b37`) is in none.
pub(super) fn type_of(class: &crate::classes::Class) -> Option<usize> {
    let helicopter = super::claim::HELICOPTER_CLASSES.contains(&class.unit_class);
    let type_ = if crate::transport::KINDS.contains(&class.unit_class) {
        None
    } else if crate::flight::flies(class.unit_class) && !helicopter {
        Some(AIR)
    } else if crate::collision::on_water(class.unit_class) {
        Some(SEA)
    } else if helicopter || WALKERS.contains(&class.unit_class) {
        Some(LAND)
    } else {
        None
    };
    assert!(type_.is_none_or(|t| t < MOVEMENTS), "one of three");
    assert!(!helicopter || type_ == Some(LAND), "a helicopter is the land's");
    type_
}

/// The favorites' type of a class, by its flags alone (`EEAIFOFavoriteUnitScreener` 0042d4a1,
/// and `SelectFavoriteUnits` 00492faa on a usable favorite): as [`type_of`], but a helicopter
/// flies, so it is an air favorite.
pub(super) fn flag_type(class: &crate::classes::Class) -> Option<usize> {
    let flies = crate::flight::flies(class.unit_class);
    let type_ = type_of(class).map(|t| if flies { AIR } else { t });
    assert!(type_.is_none_or(|t| t < MOVEMENTS), "one of three");
    assert!(!flies || type_ != Some(LAND), "a flier is no land favorite");
    type_
}

/// Whether the buildable map holds `class` for `player`
/// (`EEAIFOCurrentlyBuildableUnitScreener::IsAcceptable` 0042d99d, read in the decompilation and
/// the disassembly): of the player's epoch or an earlier one, moving, for the AI's attacks or
/// raids (`+0x615`, `+0x616`; a transport needs neither), its tech and its first producer's
/// neither obsolete nor disabled ([`super::military::favorite_open`]: whether the tech can be had
/// now is not asked), an airplane of the carriers only with a carrier at hand or asked for
/// (`carriers`), of the unit classes the screen lists and not of family 0x16; and of a unit kind
/// (`ScreenUnitClasses_00430205` drops kind 0).
pub(super) fn buildable(world: &World<'_>, player: u8, id: u16, carriers: bool) -> Option<u8> {
    let class = &world.rules.classes[usize::from(id)];
    let tech = crate::techs::find(world.rules.techs, class.tech_id)?;
    let transport = crate::transport::KINDS.contains(&class.unit_class);
    let wanted = class.ai_attack_use || class.ai_raid_use || transport;
    let listed = BUILDABLE_CLASSES.contains(&class.unit_class) && class.family != MINE_FAMILY;
    if !class.present || class.maximum_velocity == 0.0 || class.unit_kind <= 0 {
        return None;
    }
    if !wanted || !listed || tech.epoch > world.player_state(player).epoch {
        return None;
    }
    if !super::military::favorite_open(world, player, tech) {
        return None;
    }
    let carried = crate::flight::flies(class.unit_class)
        && tech.producers[..usize::from(tech.producer_count)]
            .first()
            .is_some_and(|p| CARRIERS.iter().any(|c| i32::from(*c) == *p));
    assert!(usize::from(id) < world.rules.classes.len(), "a class of the rules");
    assert!(tech.epoch <= world.player_state(player).epoch, "of an epoch reached");
    (!carried || carriers).then_some(tech.epoch)
}

/// Whether `computer` has an aircraft carrier or asked for one (the count 0042d99d gathers
/// through `EECPUnitManager::GatherUnits` 0048f18f with the screen at 008263e4: units held,
/// units asked for, and each building's item in production and waiting ones, 0042cfee).
pub(super) fn carriers(world: &World<'_>, computer: &Computer) -> bool {
    let player = computer.player;
    let held = world.gained_units(player).any(|u| CARRIERS.contains(&u.class));
    let requests = &computer.requests[..usize::from(computer.request_count)];
    let asked = requests.iter().any(|r| {
        !r.building && CARRIERS.contains(&r.class) && super::defense::walked(world, player, r.class)
    });
    let training = || {
        let carrier = |item| matches!(item, crate::units::Item::Unit(c) if CARRIERS.contains(&c));
        world.items_coming(player).any(carrier)
    };
    assert!(player != 0, "the world has no computer player");
    assert!(usize::from(computer.request_count) <= computer.requests.len(), "bounded requests");
    held || asked || training()
}

/// The buildable map (`+0x24`, `BuildBuildableMap` 00495adb): the classes `player` can ask for
/// now ([`buildable`] over the classes in order) grouped by unit kind, ascending, each kind's as
/// its vector holds them. `KeepNewestEpochClasses` (00495dbc) sorts a kind by epoch from the
/// newest (the library's sort), keeps the newest epoch's and moves the classes of unit set 128
/// (the good counters) and the transports among the rest to the back.
#[derive(Clone, Copy, Debug)]
pub(super) struct Buildable {
    classes: [(i32, u16); CLASS_COUNT_MAX],
    count: usize,
}

impl Buildable {
    pub(super) fn of(world: &World<'_>, (player, carriers): (u8, bool)) -> Self {
        let mut map = [(0i32, 0u16, 0u8); CLASS_COUNT_MAX];
        let mut count = 0usize;
        for index in 0..world.rules.classes.len().min(CLASS_COUNT_MAX) {
            let id = u16::try_from(index).expect("under CLASS_COUNT_MAX");
            if let Some(epoch) = buildable(world, player, id, carriers) {
                map[count] = (world.rules.classes[index].unit_kind, id, epoch);
                count += 1;
            }
        }
        map[..count].sort_unstable_by_key(|(kind, id, _)| (*kind, *id));
        let mut found = Self { classes: [(0, 0); CLASS_COUNT_MAX], count: 0 };
        for kind in map[..count].chunk_by_mut(|a, b| a.0 == b.0) {
            crate::stl_sort::sort(kind, &|a, b| a.2 > b.2);
            let newest = kind[0].2;
            let current = kind.iter().take_while(|c| c.2 == newest).count();
            let stays = |c: &&(i32, u16, u8)| {
                let class = &world.rules.classes[usize::from(c.1)];
                world.rules.catalog.in_set(GOOD_COUNTERS, c.1)
                    || crate::transport::KINDS.contains(&class.unit_class)
            };
            for (kind, id, _) in kind[..current].iter().chain(kind[current..].iter().filter(stays))
            {
                found.classes[found.count] = (*kind, *id);
                found.count += 1;
            }
        }
        assert!(found.count <= count, "only filtered");
        assert!(count <= world.rules.classes.len(), "of the rules' classes");
        found
    }

    /// What the map keeps for a group of mission kind `mission` (`PruneClassCandidateLists`
    /// 00496134, its test 00496b51): for an attack (0) the classes for attacks (`+0x615`), for a
    /// defence or raid (1) those for raids (`+0x616`), transports whatever the mission; the
    /// other missions drop nothing. A kind left without classes is gone.
    fn pruned(mut self, world: &World<'_>, mission: u8) -> Self {
        let before = self.count;
        let kept = |id: u16| {
            let class = &world.rules.classes[usize::from(id)];
            let transport = crate::transport::KINDS.contains(&class.unit_class);
            transport
                || match mission {
                    0 => class.ai_attack_use,
                    1 => class.ai_raid_use,
                    _ => true,
                }
        };
        let mut count = 0usize;
        for at in 0..before {
            let entry = self.classes[at];
            if kept(entry.1) {
                self.classes[count] = entry;
                count += 1;
            }
        }
        self.count = count;
        assert!(self.count <= before, "only filtered");
        assert!(mission <= 1 || self.count == before, "attacks and raids alone prune");
        self
    }

    fn all(&self) -> &[(i32, u16)] {
        assert!(self.count <= CLASS_COUNT_MAX, "bounded");
        let classes = &self.classes[..self.count];
        assert!(classes.iter().all(|(kind, _)| *kind > 0), "each of a kind");
        classes
    }

    /// Whether the map holds `class`.
    pub(super) fn holds(&self, class: u16) -> bool {
        let held = self.all().iter().any(|(_, id)| *id == class);
        assert!(!held || self.count > 0, "one of them");
        assert!(!held || usize::from(class) < CLASS_COUNT_MAX, "a class");
        held
    }

    /// One class of `kind` by a draw `U(0, n - 1)` over its vector
    /// (`UnitSelectorPickRandomInGroup_00496002`); none, and no draw, without the kind.
    pub(super) fn pick(&self, world: &mut World<'_>, kind: i32) -> Option<u16> {
        let first = self.all().iter().position(|(k, _)| *k == kind)?;
        let length = self.all()[first..].iter().take_while(|(k, _)| *k == kind).count();
        let picked = self.all()[first + below(world, length)];
        assert!(length > 0, "a kind with classes");
        assert_eq!(picked.0, kind, "of the kind");
        Some(picked.1)
    }

    /// One class of unit class `unit_class` by a draw `U(0, n - 1)` over the map's, the kinds
    /// ascending and each from its back (`UnitSelectorPick_00496056`); none, and no draw,
    /// without one.
    pub(super) fn pick_class(&self, world: &mut World<'_>, unit_class: i32) -> Option<u16> {
        let mut found = [0u16; CLASS_COUNT_MAX];
        let mut count = 0usize;
        for kind in self.all().chunk_by(|a, b| a.0 == b.0) {
            for (_, id) in kind.iter().rev() {
                if world.rules.classes[usize::from(*id)].unit_class == unit_class {
                    found[count] = *id;
                    count += 1;
                }
            }
        }
        assert!(count <= self.count, "only filtered");
        if count == 0 {
            return None;
        }
        let picked = found[below(world, count)];
        assert!(self.holds(picked), "of the map");
        Some(picked)
    }
}

/// The candidates of one movement type, in the original's order: `CollectCandidates` (00494d39)
/// takes each kind's classes of the map from the last.
fn candidates(world: &World<'_>, map: &Buildable, type_: usize) -> ([u16; CLASS_COUNT_MAX], usize) {
    let mut found = [0u16; CLASS_COUNT_MAX];
    let mut kept = 0usize;
    for kind in map.all().chunk_by(|a, b| a.0 == b.0) {
        for (_, id) in kind.iter().rev() {
            let class = &world.rules.classes[usize::from(*id)];
            let never = NEVER_IDS.contains(id) || class.unit_kind == LIMITED_KIND;
            if !never && type_of(class) == Some(type_) {
                found[kept] = *id;
                kept += 1;
            }
        }
    }
    assert!(kept <= map.count, "only filtered");
    assert!(found[..kept].iter().all(|c| usize::from(*c) < world.rules.classes.len()));
    (found, kept)
}

/// The scores of the unit kinds against what `file`, the target's, fields
/// (`AddCounterScores_00495b40`): for each class of its records, 3, 2 and 1 to the class's three
/// counter kinds when the player can train that kind.
fn scores(world: &World<'_>, file: &File, buildable: &Buildable) -> [u32; KINDS] {
    let mut scores = [0u32; KINDS];
    let classes = (0u16..).zip(world.rules.classes).take(CLASS_COUNT_MAX);
    for (_, class) in classes.filter(|(id, _)| file.fields_class(*id)) {
        let counters = class.counter_kinds;
        for (kind, points) in counters.iter().zip([3u32, 2, 1]) {
            let index = usize::try_from(*kind).ok().filter(|k| *k > 0 && *k < KINDS);
            if let Some(index) = index.filter(|_| buildable.all().iter().any(|c| c.0 == *kind)) {
                scores[index] = scores[index].saturating_add(points);
            }
        }
    }
    assert!(scores[0] == 0, "kind 0 is never scored");
    let trainable = |kind: usize| buildable.all().iter().any(|c| usize::try_from(c.0) == Ok(kind));
    assert!(
        scores.iter().enumerate().all(|(kind, s)| *s == 0 || trainable(kind)),
        "only kinds the player can train are scored"
    );
    scores
}

/// A uniform float in `low..=high` (`FUN_005531a8`).
fn range(world: &mut World<'_>, low: f32, high: f32) -> f32 {
    assert!(low <= high, "an ordered range");
    let drawn = world.random_range(low, high);
    assert!(drawn >= low && drawn <= high, "inside the range");
    drawn
}

/// A draw in `0..length`.
fn below(world: &mut World<'_>, length: usize) -> usize {
    assert!(length > 0, "something to draw from");
    let drawn = world.random_below(u32::try_from(length).expect("bounded")) as usize;
    assert!(drawn < length, "in range");
    drawn
}

/// `std::random_shuffle` as the original's (`FUN_00486c58`): for `i` from 1, swap `i` with a
/// draw in `0..=i`. One element draws nothing.
pub(super) fn shuffle<T: Copy>(world: &mut World<'_>, list: &mut [T]) {
    let length = list.len();
    for i in 1..length {
        let j = below(world, i + 1);
        list.swap(i, j);
    }
    assert_eq!(list.len(), length, "a permutation");
    assert!(length <= CLASS_COUNT_MAX, "bounded");
}

/// The map's water tiles and its other tiles (`DAT_00917ce4`, `DAT_00917ce8`: the AI map's
/// `+0x11c` and `+0x120`, the summed sizes of its water areas and of the others).
pub(super) fn tiles(world: &World<'_>) -> (u32, u32) {
    let areas = world.continents();
    let (water, other) = (areas.water_tiles, areas.other_tiles);
    assert!(water.checked_add(other).is_some(), "a map's tiles");
    assert!(water + other > 0, "a map");
    (water, other)
}

/// The sum of a file's threat totals.
fn threat_total(file: &File) -> u32 {
    let total = file.threat.iter().fold(0u32, |a, t| a.saturating_add(*t));
    assert!(total >= file.threat[SEA], "at least the sea's");
    assert!(total >= file.threat[AIR], "at least the air's");
    total
}

/// The steps of a selection: classes with counts, and the land count left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Selection {
    pub classes: [(u16, u32); SELECTED_MAX],
    pub count: usize,
    /// Land places left for the land soldier.
    pub land: u32,
    /// The units at hand reused, by id (`computer::reuse`).
    pub units: super::reuse::Units,
}

/// What the criteria fill: the buildable map and its candidates by movement, the places each
/// movement has, the strategy's size (`+0x28`) and count left (`+0x2c`), the units at hand, and
/// the selection.
pub(super) struct Places<'a> {
    pub map: &'a Buildable,
    lists: &'a [([u16; CLASS_COUNT_MAX], usize); MOVEMENTS],
    pub counts: &'a mut [u32; MOVEMENTS],
    pub size: u32,
    left: u32,
    pub defending: &'a mut super::reuse::Units,
    /// The pool's classes at hand (`+0x64`).
    pub hand: &'a mut AtHand,
    pub selection: &'a mut Selection,
}

impl Selection {
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    pub(super) const NONE: Self = Self {
        classes: [(0, 0); SELECTED_MAX],
        count: 0,
        land: 0,
        units: super::reuse::Units::NONE,
    };

    pub(super) fn add(&mut self, class: u16, count: u32) {
        if count > 0 {
            assert!(self.count < SELECTED_MAX, "room for every class");
            self.classes[self.count] = (class, count);
            self.count += 1;
        }
        assert!(self.count <= SELECTED_MAX, "bounded");
        assert!(count == 0 || self.count > 0, "something added");
    }

    /// Appends one unit of `class`, in the last entry when that is of the class too.
    fn append(&mut self, class: u16) {
        match self.classes[..self.count].last_mut() {
            Some((last, count)) if *last == class => *count += 1,
            _ => self.add(class, 1),
        }
        assert!(self.count > 0, "something appended");
        assert!(self.classes[..self.count].iter().all(|(_, n)| *n > 0), "each asked for");
    }
}

/// The mission kinds the ported callers pass: an attack and a defence, and the scenario
/// effects' own of each (`computer::scenario_ai`).
const MISSIONS: [u8; 4] = [0, 1, 4, 5];

/// What a caller hands the selection beside its strategy: units already chosen, which go before
/// those reused (`GatherUnits` 00456077's second argument), and the tile of the task's location
/// (`+0x88`), where a building its criterion names goes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Given<'a> {
    pub units: &'a [u32],
    pub point: (u16, u16),
}

/// The criteria a strategy lists (`+0x08`, 0x28 bytes each, the kind at `+0x24`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Criteria {
    /// Kind 2 (priests, prophets and heroes) then kind 0 (counter picks).
    Picks,
    /// One of kind 3 naming a class (`+0x18`).
    Class(u16),
    /// One of kind 3 naming a unit kind (`+0x20`): a class of it is drawn for every place.
    Kind(i32),
    /// One of kind 3 whose names give nothing: its places are passed over.
    Nobody,
    /// None at all: the favorites alone, when the strategy has them on.
    Empty,
}

impl Criteria {
    /// Whether the first is of kind 3, under which a preset size stands (00495820).
    pub(super) fn named(self) -> bool {
        let named = matches!(self, Self::Class(_) | Self::Kind(_) | Self::Nobody);
        assert!(!named || self != Self::Picks, "the picks name nobody");
        assert!(named || matches!(self, Self::Picks | Self::Empty), "the rest");
        named
    }
}

/// The strategy a group is selected by (`EECPCombatStrategy`, 0x44 bytes, reset by 00473ca7;
/// `notes/computer_players.md` 4.4): its mission kind (`+0x3c`: 0 an attack, 1 a defence or
/// raid, 4 and 5 the same two of a scenario's group, 5 the defence commander's ships and
/// deathmatch forces too), whether the favorites fill what the
/// criteria leave (`+0x40`), a preset size (`+0x28`, 0 for none), and its criteria. Of several
/// of kind 3 only the first counts: it walks every place left (`+0x2c`), each taken off whether
/// its name gives a unit or not (004929ab, `FUN_00497401`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Strategy {
    pub mission: u8,
    pub favorites: bool,
    pub size: u32,
    pub criteria: Criteria,
    /// Whether the picks' criterion of kind 2 (priests, prophets and heroes) comes before kind
    /// 0's.
    pub casters: bool,
    /// Whether the sea's share is preset to the whole (`+0x18` at 100.0, the sum of the three
    /// shares `ComputeMovementShares` 00495033 tests before it draws any), so none is drawn.
    pub ships: bool,
    /// Where the units its requests order are made: the id of a town (`+0x20`), else an area
    /// (`+0x24`), 0 for none.
    pub town: u32,
    pub area: u16,
}

impl Strategy {
    /// `CreateAttackGroup`'s (00450f36) for mission kind 0 or 1: favorites on, criteria of kind
    /// 2 (priests, prophets and heroes) then kind 0 (counter picks), the size drawn.
    pub(super) const fn of_mission(mission: u8) -> Self {
        assert!(mission <= 1, "an attack or a defence");
        let strategy = Self {
            mission,
            favorites: true,
            size: 0,
            criteria: Criteria::Picks,
            casters: true,
            ships: false,
            town: 0,
            area: 0,
        };
        assert!(strategy.size == 0, "the size is drawn");
        strategy
    }

    /// The naval top-up's (`ReplenishShips` 004779fa) for `size` ships: mission kind 5, the
    /// whole of it the sea's, favorites on and the counter picks (kind 0) alone.
    pub(super) const fn of_ships(size: u32) -> Self {
        assert!(size > 0, "a shortfall");
        let strategy =
            Self { mission: 5, size, casters: false, ships: true, ..Self::of_mission(1) };
        assert!(strategy.favorites, "the favorites fill the rest");
        strategy
    }

    /// The deathmatch forces' (00474a6f) for `size` of `class`: mission kind 5, no favorites and
    /// one criterion of kind 3.
    pub(super) const fn of_class(class: u16, size: u32) -> Self {
        assert!(size > 0, "a force");
        let strategy = Self {
            mission: 5,
            size,
            criteria: Criteria::Class(class),
            favorites: false,
            ..Self::of_mission(1)
        };
        assert!(!strategy.ships, "the shares drawn");
        strategy
    }
}

/// The places one kind 3 criterion walks at most (port-only bound: a scenario's range is any
/// number).
const NAMED_MAX: u32 = 4096;

/// A kind 3 criterion (`AllocateAlreadyDefinedUnits` 004929ab) for each of `size` places: the
/// class named (`+0x18`) when `player` can have its tech now (`FUN_00495d5b`: the node's
/// `IsAvailable` 005bef72, else the pool at hand, which keeps it) or the buildable map holds it
/// (`FUN_00495cec`); or a class of the unit kind named (`+0x20`), from the pool at hand
/// (0042d24d) or, with none there, drawn over the map's (`UnitSelectorPickRandomInGroup_00496002`). One that moves and attacks, raids or carries is
/// appended and takes a place of its movement, floored at 0; a building is filed with the build
/// manager for the tile of the task (`QueueBuildingAt` 00468189) instead; any other is thrown
/// away. A unit class (`+0x14`) is `computer::transport_group`'s.
fn allocate_named(
    world: &mut World<'_>,
    computer: &mut Computer,
    (criteria, point): (Criteria, (u16, u16)),
    places: &mut Places<'_>,
) {
    assert!(criteria.named(), "a kind 3 criterion");
    let before = places.selection.count;
    for _ in 0..places.left.min(NAMED_MAX) {
        let class = match criteria {
            Criteria::Class(class) => {
                let tech = super::build::tech_of(world, class);
                let ready = tech.is_some_and(|t| world.available(computer.player, t));
                let held = places.hand.holds(class) || places.map.holds(class);
                (ready || held).then_some(class)
            }
            Criteria::Kind(kind) => {
                let of = |id| world.class(id).is_some_and(|c| c.unit_kind == kind);
                let pooled = places.hand.take_first(of);
                pooled.or_else(|| places.map.pick(world, kind))
            }
            _ => None,
        };
        let Some(id) = class else { continue };
        let Some(class) = world.class(id) else { continue };
        let carries = crate::transport::KINDS.contains(&class.unit_class);
        if class.maximum_velocity > 0.0 && (class.ai_attack_use || class.ai_raid_use || carries) {
            let place = super::reuse::movement(class);
            places.counts[place] = places.counts[place].saturating_sub(1);
            places.selection.append(id);
        } else if crate::units::is_building(class) {
            let _ = Computers::queue_building_at(computer, world, id, point);
        }
    }
    assert!(places.selection.count >= before, "only appended to");
    assert!(computer.player != 0, "a computer player's");
}

impl Computers<'_> {
    /// The air share (`FUN_00495033`, from epoch 9): a draw when the target's last town stands
    /// on another continent than our last, one when the target has as many towns
    /// as we do or fewer and its last is over half again our last's size, one when it fields
    /// more anti-aircraft units than we do (0.05 to 0.2, 0049523a), a base draw when neither, all
    /// scaled by a draw and moved toward the target's air fraction by attribute 111.
    fn air_share(&self, world: &mut World<'_>, (player, target): (u8, u8)) -> f32 {
        let (theirs, ours) = (super::intelligence::file(world, player, target), {
            super::intelligence::file(world, player, player)
        });
        let mut towns = [super::towns::Town::default(); super::towns::TOWNS_MAX];
        let their_count = super::towns::towns(world, target, &mut towns);
        let (their_last, their_area) =
            towns.get(their_count.saturating_sub(1)).map_or((0, 0), |t| (t.size, t.area));
        let our_count = super::towns::towns(world, player, &mut towns);
        let (our_last, our_area) =
            towns.get(our_count.saturating_sub(1)).map_or((0, 0), |t| (t.size, t.area));
        let mut share = 0.0f32;
        // Both last towns, on another continent each (`+0x70`, 004950db to 00495127).
        if their_count > 0 && our_count > 0 && their_area != our_area {
            share = range(world, 0.1, 0.3);
        }
        #[allow(clippy::cast_precision_loss, reason = "town sizes")]
        let larger = our_last as f32 * 1.5 < their_last as f32;
        if their_count > 0 && their_count <= our_count && larger {
            share = (world.random_range_unrounded(0.2, 0.4) + share).store();
        }
        if theirs.anti_air > ours.anti_air {
            share = (world.random_range_unrounded(0.05, 0.2) + share).store();
        }
        if share <= 0.0 {
            share = range(world, 0.2, 0.35);
        }
        // From the scaling draw to its store as the air share the value stays on the x87
        // stack, and so does the target's air fraction (disassembly 004952a9..0049535c).
        let mut scaled = world.random_range_unrounded(0.9, 1.35) * share;
        if scaled > 1.0f32 {
            scaled = X87::load(0.95);
        } else if scaled < 0.001f32 {
            scaled = X87::load(0.0);
        }
        let total = threat_total(&theirs);
        let fraction = if total == 0 {
            X87::load(0.0)
        } else {
            X87::load_double(f64::from(theirs.threat[AIR])) / X87::load_double(f64::from(total))
        };
        if fraction > 0.0f32 && scaled > 0.0f32 {
            scaled = X87::load(self.attributes[111].third) * (fraction - scaled) + scaled;
            if scaled >= 1.0f32 {
                scaled = X87::load(1.0);
            }
            if scaled < 0.0f32 {
                scaled = X87::load(0.0);
            }
        }
        let share = scaled.store();
        assert!((0.0..=1.0).contains(&share), "a share");
        assert!(their_count <= super::towns::TOWNS_MAX, "bounded towns");
        assert!((0.0..=1.0).contains(&fraction.double()), "the target's air fraction");
        assert!(our_count <= super::towns::TOWNS_MAX, "bounded towns");
        share
    }

    /// The sea share (`FUN_00495033`): on a map with water, a draw times the water fraction,
    /// held down by how our ships compare with the target's, then moved toward the target's sea
    /// fraction by attribute 112.
    fn sea_share(&self, world: &mut World<'_>, (player, target): (u8, u8)) -> X87 {
        let (water, other) = tiles(world);
        if water == 0 {
            return X87::load(0.0);
        }
        let (theirs, ours) = (super::intelligence::file(world, player, target), {
            super::intelligence::file(world, player, player)
        });
        let total = threat_total(&theirs);
        #[allow(clippy::cast_precision_loss, reason = "threat totals and counts")]
        let (fraction, ratio) = {
            let fraction = if total == 0 { 0.0 } else { theirs.threat[SEA] as f32 / total as f32 };
            let ratio = if theirs.threat[SEA] == 0 {
                ours.counts[SEA] as f32 + 2.0
            } else if ours.threat[SEA] == 0 {
                1.0 - fraction
            } else {
                ours.threat[SEA] as f32 / theirs.threat[SEA] as f32
            };
            (fraction, ratio)
        };
        let (wet, worth_ships) = wet_share(other, water + other);
        // The share stays on the x87 stack from the draw to its store as the sea share
        // (disassembly 00495444..0049552f): `stored` is its copy at `ebp-4`, which only the
        // last branch reads.
        let mut share = X87::load(0.0);
        if worth_ships {
            share = world.random_range_unrounded(0.85, 1.15) * wet;
            if share > 1.0f32 {
                share = X87::load(wet);
            }
            let stored = share.store();
            if share > 0.01f32 {
                share = if ratio > 1.0 {
                    share / ratio
                } else if ratio > 0.01 {
                    (X87::load(1.0) - ratio) * share
                } else {
                    world.random_quotient() * stored
                };
            }
        }
        if fraction > 0.0 && share > 0.0f32 {
            share = X87::load(self.attributes[112].third) * (X87::load(fraction) - share) + share;
            if share >= 1.0f32 {
                share = X87::load(1.0);
            }
            if share < 0.0f32 {
                share = X87::load(0.0);
            }
        }
        assert!(share >= 0.0f32 && share.double().is_finite(), "a share");
        assert!((0.0..=1.0).contains(&wet), "a fraction of the map");
        assert!(ratio >= 0.0 && ratio.is_finite(), "a ratio of fleets");
        assert!((0.0..=1.0).contains(&fraction), "the target's sea fraction");
        share
    }

    /// The shares by movement type (`FUN_00495033`): air from epoch 9, then sea, held to what
    /// air leaves, and land the rest (none below 0.0001).
    pub(super) fn shares(
        &self,
        world: &mut World<'_>,
        (player, target): (u8, u8),
    ) -> [f32; MOVEMENTS] {
        let mut shares = [0.0f32; MOVEMENTS];
        let mut rest = 1.0f32;
        if world.player(player).is_some_and(|p| p.epoch > 8) {
            shares[AIR] = self.air_share(world, (player, target));
            rest = 1.0 - shares[AIR];
        }
        let sea = self.sea_share(world, (player, target));
        let sea = if sea > rest { X87::load(rest) } else { sea };
        shares[SEA] = sea.store();
        // Land takes what the sea share leaves before that share is rounded (0049552f).
        let land = X87::load(rest) - sea;
        shares[LAND] = if land < 0.0001f32 { 0.0 } else { land.store() };
        assert!(shares.iter().all(|s| (0.0..=1.0).contains(s)), "shares");
        assert!(shares.iter().sum::<f32>() <= 1.0 + 1.0e-5, "at most the whole");
        shares
    }
}

/// The counts (`FUN_00473ce2`, read in the disassembly): a type weighs its share when that share
/// of the population target truncates to at least one (the original's discount for units at hand
/// divides integers, so it never applies); each count is the truncated share of `size` among the
/// weights, and land takes the remainder.
fn split(world: &World<'_>, player: u8, shares: [f32; MOVEMENTS], size: u32) -> [u32; MOVEMENTS] {
    let population = world.population_cap(player).unwrap_or(POPULATION_DEFAULT);
    let mut weights = [0.0f32; MOVEMENTS];
    for type_ in [AIR, SEA, LAND] {
        let places = X87::load_double(f64::from(population)) * shares[type_];
        if shares[type_] > 0.0 && places.truncate() >= 1 {
            weights[type_] = shares[type_];
        }
    }
    let total = weights[AIR] + weights[SEA] + weights[LAND];
    let mut counts = [0u32; MOVEMENTS];
    if total > 0.0 {
        for type_ in [AIR, SEA, LAND] {
            // The quotient and product stay on the stack until `_ftol` (00473e23 to 00473e2b).
            let count = X87::load(weights[type_]) / total * X87::load_double(f64::from(size));
            counts[type_] = u32::try_from(count.truncate()).unwrap_or(0);
        }
    }
    let given: u32 = counts.iter().sum();
    counts[LAND] += size.saturating_sub(given);
    assert_eq!(counts.iter().sum::<u32>(), size.max(given), "the whole group");
    assert!(given <= size, "shares of the group");
    assert!(counts[AIR] <= size && counts[SEA] <= size, "within the group");
    assert!(weights.iter().all(|w| *w >= 0.0), "no negative weight");
    counts
}

/// Moves counts no candidate can fill (`FUN_00494b46`): land, sea and air counts with empty
/// lists are taken; the types with candidates and a share (sea also with over 100 water tiles)
/// are shuffled, and the list's back (`FUN_0055ce7d`, its end less four, at 00494ce4), air or
/// sea, gets them on top of its own count; otherwise land does, its own count added again, as the
/// original adds it (`moved + land`).
fn move_unfillable(
    world: &mut World<'_>,
    counts: &mut [u32; MOVEMENTS],
    shares: [f32; MOVEMENTS],
    lengths: [usize; MOVEMENTS],
) {
    let before = *counts;
    let mut moved = 0u32;
    for type_ in [LAND, SEA, AIR] {
        if counts[type_] > 0 && lengths[type_] == 0 {
            moved += before[type_];
            counts[type_] = 0;
        }
    }
    if moved == 0 {
        return;
    }
    let water = tiles(world).0;
    let mut eligible = [0usize; MOVEMENTS];
    let mut found = 0usize;
    for type_ in [AIR, SEA, LAND] {
        let watered = type_ != SEA || water > SEA_WATER_MIN;
        if lengths[type_] > 0 && shares[type_] > 0.0 && watered {
            eligible[found] = type_;
            found += 1;
        }
    }
    shuffle(world, &mut eligible[..found]);
    let taker = eligible[..found].last().copied().filter(|t| *t != LAND).unwrap_or(LAND);
    counts[taker] = moved + before[taker];
    assert!(counts.iter().sum::<u32>() >= before.iter().sum::<u32>(), "nothing lost");
    assert!(found <= MOVEMENTS, "three types at most");
    assert!(lengths[SEA] > 0 || counts[SEA] == 0, "no ships asked for without a ship");
    assert!(lengths[AIR] > 0 || counts[AIR] == 0, "no aircraft asked for without one");
}

impl Computers<'_> {
    /// The selection for `size` units of `computer`'s player against `target`, without the units
    /// at hand, the room or the casters: what [`Computers::select_group`] does besides, in the
    /// original's order, for tests of the picks alone.
    #[cfg(test)]
    pub(super) fn select(
        &self,
        world: &mut World<'_>,
        computer: &Computer,
        target: u8,
        (size, now): (u32, u32),
    ) -> Selection {
        let player = computer.player;
        self.refresh_selector_files(world, (player, target), now);
        let shares = self.shares(world, (player, target));
        let mut counts = split(world, player, shares, size);
        let map = Buildable::of(world, (player, carriers(world, computer)));
        let lists = [SEA, LAND, AIR].map(|t| candidates(world, &map, t));
        let lengths = [lists[0].1, lists[1].1, lists[2].1];
        move_unfillable(world, &mut counts, shares, lengths);
        let mut selection = Selection::NONE;
        let mut hand = AtHand::of(world, player);
        let filled = (&mut counts, &mut selection);
        self.counter_fill(world, ((player, target), &map), &lists, &mut hand, filled);
        self.favorites(world, computer, (&lists, &mut counts), &mut selection);
        selection.land = counts[LAND];
        assert!(selection.count <= SELECTED_MAX, "bounded");
        assert!(lengths.iter().all(|l| *l <= CLASS_COUNT_MAX), "bounded lists");
        let rules = world.rules.classes.len();
        assert!(
            selection.classes[..selection.count]
                .iter()
                .all(|(c, n)| *n > 0 && usize::from(*c) < rules),
            "classes of the rules, each asked for"
        );
        selection
    }

    /// The selection `GatherUnits` (00456077) makes for a group: `SelectUnits` (00494f0d) with
    /// `strategy` (`notes/computer_players.md` 5.2.15), against `wonder` when its active task
    /// names one. In the original's order: the units at hand of an attack (`computer::reuse`);
    /// the files' refresh and the size against `target` (`group_size`, the draw made even when
    /// the strategy presets the size, which then stands), held to the military room; the shares,
    /// the split and the moves; then the criteria: the units at hand the room asks for (kind 1),
    /// the casters (kind 2, `FUN_0049400d`) taking land places and the counter picks (kind 0), or
    /// a named class (kind 3); then, when the strategy says so, the favorites of air, sea and
    /// land (`FUN_00492faa`). With no room at all only the units at hand go. The classes come
    /// back in the order the original appends them; `land` is 0, the land favorite's places
    /// being in the list.
    pub(super) fn select_group(
        &self,
        world: &mut World<'_>,
        computer: &mut Computer,
        (target, wonder): (u8, Option<u32>),
        (strategy, now): (Strategy, u32),
        given: &Given<'_>,
    ) -> Selection {
        let player = computer.player;
        assert!(MISSIONS.contains(&strategy.mission), "a mission kind the callers pass");
        // Counted before anything else (00495af8).
        let mut hand = AtHand::of(world, player);
        let attack = matches!(strategy.mission, 0 | 4);
        let mut defending =
            if attack { super::reuse::defending(world, player) } else { super::reuse::Units::NONE };
        defending.drop_given(given.units);
        let drawn = self.group_size(world, (player, target), attack, now);
        let size = if strategy.size > 0 { strategy.size } else { drawn };
        let asked = (size, strategy.size == 0, &defending);
        let held = self.size_to_room(computer, world, asked, (&strategy, wonder));
        let shares = if strategy.ships {
            let mut whole = [0.0; MOVEMENTS];
            whole[SEA] = SHARES_PRESET;
            whole
        } else {
            self.shares(world, (player, target))
        };
        let mut counts = split(world, player, shares, held.size);
        let map = Buildable::of(world, (player, carriers(world, computer)));
        let map = map.pruned(world, strategy.mission);
        let lists = [SEA, LAND, AIR].map(|t| candidates(world, &map, t));
        let lengths = [lists[0].1, lists[1].1, lists[2].1];
        move_unfillable(world, &mut counts, shares, lengths);
        let mut selection = Selection::NONE;
        for id in given.units {
            selection.units.push(*id);
        }
        if held.reused > 0 {
            let reused = super::reuse::reuse(world, &mut defending, held.reused, &mut counts);
            for id in reused.all() {
                selection.units.push(*id);
            }
        }
        if held.open {
            self.criteria(
                world,
                computer,
                (strategy, target, given.point),
                &mut Places {
                    map: &map,
                    lists: &lists,
                    counts: &mut counts,
                    size: held.size,
                    // One off for each unit reused, and what the reuse could not name at its
                    // end.
                    left: held.size - held.reused,
                    defending: &mut defending,
                    hand: &mut hand,
                    selection: &mut selection,
                },
            );
        }
        assert!(selection.count <= SELECTED_MAX, "bounded");
        assert!(selection.land == 0, "every place in the list");
        selection
    }

    /// The strategy's own criteria and favorites (`ApplyCriteria_00493494`), over the places the
    /// units at hand left.
    fn criteria(
        &self,
        world: &mut World<'_>,
        computer: &mut Computer,
        (strategy, target, point): (Strategy, u8, (u16, u16)),
        places: &mut Places<'_>,
    ) {
        let before = places.selection.count;
        if strategy.criteria.named() {
            allocate_named(world, computer, (strategy.criteria, point), places);
        } else if strategy.criteria == Criteria::Picks {
            if strategy.casters {
                self.join_casters(world, computer, strategy.mission, places);
            }
            let Places { map, lists, counts, hand, selection, .. } = places;
            let filled = (&mut **counts, &mut **selection);
            self.counter_fill(world, ((computer.player, target), map), lists, hand, filled);
        }
        let Places { lists, counts, selection, .. } = places;
        if strategy.favorites {
            self.favorites(world, computer, (lists, counts), selection);
            self.land_favorite(world, computer, &lists[LAND], selection, counts[LAND]);
        }
        assert!(selection.count >= before, "only added to");
        assert!(MISSIONS.contains(&strategy.mission), "a mission kind the callers pass");
        assert!(!strategy.criteria.named() || !strategy.ships, "ships by their counters");
    }

    /// The counter picks of every type (`FUN_0049352a`): the scores once, from the target's
    /// classes against the whole buildable map; with any, air, sea and land in turn, each pick
    /// added and taken off its type's count.
    fn counter_fill(
        &self,
        world: &mut World<'_>,
        ((player, target), map): ((u8, u8), &Buildable),
        lists: &[([u16; CLASS_COUNT_MAX], usize); MOVEMENTS],
        hand: &mut AtHand,
        (counts, selection): (&mut [u32; MOVEMENTS], &mut Selection),
    ) {
        let before: u32 = counts.iter().sum();
        let file = super::intelligence::file(world, player, target);
        let mut scores = scores(world, &file, map);
        if scores.iter().any(|s| *s > 0) {
            for type_ in [AIR, SEA, LAND] {
                let (list, count) = &lists[type_];
                let listed = (&list[..*count], type_);
                let (picks, picked) =
                    self.picks(world, listed, &mut scores, (counts[type_], &mut *hand));
                for class in &picks[..picked] {
                    selection.add(*class, 1);
                }
                counts[type_] -= u32::try_from(picked).expect("few").min(counts[type_]);
            }
        }
        assert!(counts.iter().sum::<u32>() <= before, "picks only fill places");
        assert!(map.count <= CLASS_COUNT_MAX, "a bounded map");
    }

    /// The land favorite (`FUN_00492faa`'s third type) for the `count` land places left: the
    /// player's when it is a land
    /// class it can train, else one draw over the land candidates the favorite screen passes,
    /// none (and no draw) when none passes. The class is added `count` times.
    fn land_favorite(
        &self,
        world: &mut World<'_>,
        computer: &Computer,
        (list, length): &([u16; CLASS_COUNT_MAX], usize),
        selection: &mut Selection,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        let player = computer.player;
        let usable = computer.favorite.filter(|f| {
            super::military::trainable(world, player, *f)
                && flag_type(&world.rules.classes[usize::from(*f)]) == Some(LAND)
        });
        let before = selection.count;
        if let Some(favorite) = usable {
            selection.add(favorite, count);
        } else {
            let mut screened = [0u16; CLASS_COUNT_MAX];
            let mut passing = 0usize;
            let open = |c: &&u16| {
                super::military::trainable(world, player, **c)
                    && super::military::screened(world, **c, LAND)
            };
            for class in list[..*length].iter().filter(open) {
                screened[passing] = *class;
                passing += 1;
            }
            if passing > 0 {
                selection.add(screened[below(world, passing)], count);
            }
        }
        assert!(selection.count <= before + 1, "one class at most");
        assert!(*length <= CLASS_COUNT_MAX, "a bounded list");
    }

    /// The favorites (`FUN_00492faa`): for air then sea with a count left, the player's favorite
    /// of that type when it can train it, else a draw over the candidates the favorite screen
    /// passes. The count then moves to land, zeroed first only after a drawn class, so a usable
    /// favorite also adds its count to land, as the disassembly reads (0049317b).
    fn favorites(
        &self,
        world: &mut World<'_>,
        computer: &Computer,
        (lists, counts): (&[([u16; CLASS_COUNT_MAX], usize); MOVEMENTS], &mut [u32; MOVEMENTS]),
        selection: &mut Selection,
    ) {
        let before: u32 = counts.iter().sum();
        for (type_, favorite) in [(AIR, computer.air_favorite), (SEA, computer.sea_favorite)] {
            if counts[type_] == 0 {
                continue;
            }
            let player = computer.player;
            let usable = favorite.filter(|f| {
                super::military::trainable(world, player, *f)
                    && flag_type(&world.rules.classes[usize::from(*f)]) == Some(type_)
            });
            if let Some(favorite) = usable {
                selection.add(favorite, counts[type_]);
            } else {
                let (list, length) = &lists[type_];
                let mut screened = [0u16; CLASS_COUNT_MAX];
                let mut passing = 0usize;
                let open = |c: &&u16| {
                    super::military::trainable(world, player, **c)
                        && super::military::screened(world, **c, type_)
                };
                for class in list[..*length].iter().filter(open) {
                    screened[passing] = *class;
                    passing += 1;
                }
                if passing > 0 {
                    selection.add(screened[below(world, passing)], counts[type_]);
                    counts[type_] = 0;
                }
            }
            counts[LAND] += counts[type_];
            counts[type_] = 0;
        }
        assert!(counts.iter().sum::<u32>() <= before, "counts only move or are filled");
        assert!(counts[AIR] == 0 && counts[SEA] == 0, "only land is left");
    }

    /// Counter picks for `count` units of one type (`FUN_0049352a`): `n = U(3, 5)` for air and
    /// sea, `U(2, 6)` for land after its siege cap; the candidates shuffled; walking them from
    /// the back, kind 3 classes go to the specialized list and others, while fewer than `n` were
    /// taken and their kind has a score, are put `score` times at the back of the general list,
    /// land's siege and artillery held to attribute 119's share and its medics put once,
    /// uncounted; then `ceil(count × attribute 53, or 110 on an island map)` picks, each
    /// from the specialized list when it is not empty and a draw is at most attribute 54, else
    /// the general list's first class while the pool at `hand` holds one, with no draw
    /// (0049392e, 00493bf8, 00493f61), else a draw over the general list. Nothing, and no draws, for a count of 0.
    fn picks(
        &self,
        world: &mut World<'_>,
        (candidates, type_): (&[u16], usize),
        scores: &mut [u32; KINDS],
        (count, hand): (u32, &mut AtHand),
    ) -> ([u16; PICKS_MAX], usize) {
        let mut picks = [0u16; PICKS_MAX];
        if count == 0 {
            return (picks, 0);
        }
        let (cap, wanted) = if type_ == LAND {
            // Attribute 119 is a percentage in its third slot (35).
            // Set AI Variable writes the share itself, not its percentage (case 119).
            let siege_share = self.direct.siege_share.unwrap_or(self.attributes[119].third * 0.01);
            let siege_share = siege_share.clamp(0.0, 1.0);
            #[allow(clippy::cast_precision_loss, reason = "small counts")]
            let cap = u32::try_from(crate::scalar::ceiling(count as f32 * siege_share).max(0))
                .expect("not negative");
            (cap, world.random_integer(2, 6))
        } else {
            (u32::MAX, world.random_integer(3, 5))
        };
        assert!((2..=6).contains(&wanted), "U(2, 6) or U(3, 5)");
        let mut list = [0u16; CLASS_COUNT_MAX];
        let length = candidates.len();
        list[..length].copy_from_slice(candidates);
        shuffle(world, &mut list[..length]);
        let (general, specialized, specialized_length) =
            walk(world, &list[..length], scores, (wanted, cap));
        // Attribute 110 (`+0xbd0`) on an island map, else attribute 53 (`+0xbcc`).
        let share = if self.island_map() { 110 } else { 53 };
        let share = self.attributes[share].third.clamp(0.0, 1.0);
        #[allow(clippy::cast_precision_loss, reason = "small counts")]
        let made = usize::try_from(crate::scalar::ceiling(count as f32 * share).max(0))
            .expect("not negative");
        assert!(made <= PICKS_MAX, "room for every pick");
        let chance = self.attributes[54].third;
        let mut picked = 0usize;
        while picked < made && general.length > 0 {
            picks[picked] = if specialized_length > 0 && world.random_quotient() <= chance {
                specialized[below(world, specialized_length)]
            } else if hand.take(general.at(0)) {
                general.at(0)
            } else {
                general.at(below(world, general.length))
            };
            picked += 1;
        }
        assert!(picked <= PICKS_MAX, "bounded picks");
        assert!(general.length == 0 || picked == made, "every pick made when there is a choice");
        assert!(picks[..picked].iter().all(|c| usize::from(*c) < world.rules.classes.len()));
        (picks, picked)
    }

    /// The joins of a group of `size` land units with nobody at hand, alone: the selection and
    /// the land places left. For tests of the joins themselves.
    #[cfg(test)]
    pub(super) fn casters_for_test(
        &self,
        world: &mut World<'_>,
        computer: &Computer,
        mission: u8,
        size: u32,
    ) -> (Selection, u32) {
        let map = Buildable::of(world, (computer.player, false));
        let lists = [SEA, LAND, AIR].map(|t| candidates(world, &map, t));
        let (mut counts, mut defending) = ([0u32; MOVEMENTS], super::reuse::Units::NONE);
        counts[LAND] = size;
        let mut selection = Selection::NONE;
        let mut hand = AtHand::of(world, computer.player);
        let mut places = Places {
            map: &map,
            lists: &lists,
            counts: &mut counts,
            size,
            left: size,
            defending: &mut defending,
            hand: &mut hand,
            selection: &mut selection,
        };
        self.join_casters(world, computer, mission, &mut places);
        (selection, counts[LAND])
    }

    /// Counter picks for `count` land units of `player` against `target`, alone: the scores
    /// from the land candidates, then the land picks. For tests of the picks themselves.
    #[cfg(test)]
    pub(super) fn counter_picks(
        &self,
        world: &mut World<'_>,
        (player, target): (u8, u8),
        count: u32,
    ) -> ([u16; PICKS_MAX], usize) {
        let map = Buildable::of(world, (player, false));
        let (list, length) = candidates(world, &map, LAND);
        let at = (player, target);
        super::intelligence::refresh(world, (1.0, 1.0), at, 0, (true, false));
        let file = super::intelligence::file(world, player, target);
        let mut scores = scores(world, &file, &map);
        if scores.iter().all(|s| *s == 0) {
            return ([0; PICKS_MAX], 0);
        }
        let mut hand = AtHand::of(world, player);
        self.picks(world, (&list[..length], LAND), &mut scores, (count, &mut hand))
    }
}

/// The general list a pick draws from. The original's vector holds a class once for each point
/// of its kind's score, which grows with every class the target fields, so the port keeps each
/// class with how many times it stands there.
#[derive(Clone, Copy, Debug)]
struct General {
    runs: [(u16, u32); RUNS_MAX],
    count: usize,
    /// The entries of the original's vector.
    length: usize,
}

impl General {
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    const EMPTY: Self = Self { runs: [(0, 0); RUNS_MAX], count: 0, length: 0 };

    fn push(&mut self, class: u16, times: u32) {
        assert!(times > 0, "a class in the list");
        assert!(self.count < RUNS_MAX, "bounded runs");
        self.runs[self.count] = (class, times);
        (self.count, self.length) = (self.count + 1, self.length + times as usize);
    }

    /// The vector's entry `at`.
    fn at(&self, at: usize) -> u16 {
        assert!(at < self.length, "an entry of the list");
        let mut left = at;
        for (class, times) in &self.runs[..self.count] {
            if left < *times as usize {
                return *class;
            }
            left -= *times as usize;
        }
        unreachable!("the runs make up the length")
    }
}

/// The walk from the back of the shuffled candidates: the general list, in the order met (each
/// taken class `score` times, inserted at the vector's end, which `FUN_0041e290` gives; a medic
/// once: 00493d95's test of the class flags `+0x624`, unit set 129, and `+0x622`, set 56;
/// `+0x60f`, the editor's own classes, is never on one that can be trained) and the specialized
/// list. Until 2026-12-22 the port put each class at the front, so its first was the last met.
fn walk(
    world: &World<'_>,
    shuffled: &[u16],
    scores: &mut [u32; KINDS],
    (wanted, cap): (u32, u32),
) -> (General, [u16; PICKS_MAX], usize) {
    let mut general = General::EMPTY;
    let (mut taken_count, mut specialized_count, mut siege) = (0usize, 0usize, 0u32);
    let mut specialized = [0u16; PICKS_MAX];
    let mut medic_count = 0usize;
    for id in shuffled.iter().rev() {
        let kind = world.rules.classes[usize::from(*id)].unit_kind;
        let Some(index) = usize::try_from(kind).ok().filter(|k| *k < KINDS) else { continue };
        if kind == SPECIALIZED_KIND {
            let count = &mut specialized_count;
            crate::room::push("specialized picks", &mut specialized, count, *id);
            continue;
        }
        let under = u32::try_from(taken_count).expect("small") < wanted;
        let catalog = &world.rules.catalog;
        let medic = catalog.in_set(HEALER_SET, *id) && !catalog.in_set(CYBER_SET, *id);
        if under && scores[index] > 0 && medic {
            crate::room::place("medics picked", medic_count, PICKS_MAX);
            general.push(*id, 1);
            medic_count += 1;
        } else if under && scores[index] > 0 {
            crate::room::place("classes picked", taken_count, PICKS_MAX);
            general.push(*id, scores[index]);
            taken_count += 1;
            if SIEGE_KINDS.contains(&kind) {
                siege += 1;
                if siege >= cap {
                    scores[index] = 0;
                }
            }
        }
    }
    assert!(u32::try_from(taken_count).expect("small") <= wanted, "at most n taken");
    assert!(general.count == taken_count + medic_count, "a run for each class");
    assert!(specialized_count <= PICKS_MAX, "bounded");
    (general, specialized, specialized_count)
}

/// The water's share of a map of `total` tiles with `other` not water, and whether it is past a
/// hundredth: divided and taken from one on the stack, stored once, and compared before it is
/// rounded (00495426 to 0049543b).
fn wet_share(other: u32, total: u32) -> (f32, bool) {
    assert!(total > 0, "a map with tiles");
    assert!(other <= total, "a part of them");
    let dry = X87::load_double(f64::from(other)) / X87::load_double(f64::from(total));
    let wet = X87::load(1.0) - dry;
    (wet.store(), wet > 0.01f32)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{AIR, KINDS, LAND, SEA, move_unfillable, split, walk};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// The original compares the water's share unrounded with the single 0.01, whose value is
    /// 0.00999999977648: a map one hundredth water is past it, though its share stored is that
    /// single itself (00495432 to 0049543b).
    #[test]
    fn a_hundredth_of_water_is_worth_ships() {
        assert_eq!(super::wet_share(99, 100), (0.01, true));
        assert_eq!(super::wet_share(9_900, 10_000), (0.01, true));
        assert!(!super::wet_share(991, 1000).1, "nine thousandths are not");
        assert_eq!(super::wet_share(1, 2), (0.5, true));
    }

    /// The counts keep the quotient and product on the x87 stack until `_ftol` (00473e23): an
    /// air share of 0.95, under it as an `f32`, of a group of 20 is 18 and land's two, where
    /// rounding to `f32` on the way gives 19 (the port's count before this was found).
    #[test]
    fn counts_truncate_the_unrounded_share() {
        let mut fixture = Fixture::new();
        let world = fixture.world(3);
        let mut shares = [0.0f32; 3];
        (shares[AIR], shares[LAND]) = (0.95, 1.0 - 0.95);
        let counts = split(&world, 1, shares, 20);
        assert_eq!((counts[AIR], counts[LAND], counts[SEA]), (18, 2, 0));
    }

    /// Slot 31 (004311b9) answers a computer player's `+0xccc`, 0 until its first think: a group
    /// made before then (an ally's flare in the game's first tick, mixed game 5003) finds no
    /// type with a place in the population (00473d3c, 00473d8a, 00473dd9), so land is asked
    /// for them all. With the target of 40 the same shares give two aircraft and eight ships.
    #[test]
    fn a_group_before_the_first_think_is_all_land() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.set_population_limit(500);
        world.computer_state.constructed[1] =
            Some(crate::create_game::Constructed { look_ms: 0, replenish_ms: 0 });
        let mut shares = [0.0f32; super::MOVEMENTS];
        (shares[AIR], shares[SEA], shares[LAND]) = (0.125, 0.5, 0.375);
        let mut counts = [0u32; super::MOVEMENTS];
        counts[LAND] = 16;
        assert_eq!(world.population_cap(1), Some(0), "no target yet");
        assert_eq!(split(&world, 1, shares, 16), counts, "all land");
        world.set_population_target(1, Some(40));
        (counts[AIR], counts[SEA], counts[LAND]) = (2, 8, 6);
        assert_eq!(split(&world, 1, shares, 16), counts, "the shares");
        world.set_population_target(1, None);
        world.set_ai_toggle(1, crate::world::AI_IGNORE, true);
        assert_eq!(world.population_cap(1), world.base_population_cap(1), "its own cap");
        assert_eq!(split(&world, 1, shares, 16), counts, "shared at once");
    }

    /// The draw for a target with more anti-aircraft units than ours is 0.05 to 0.2
    /// (0049523a), then scaled by 0.9 to 1.35: over many draws the share goes under the 0.135
    /// that a draw from 0.15 could never reach, and never out of the whole range.
    #[test]
    fn anti_aircraft_units_raise_the_air_share_from_a_twentieth() {
        use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.spawn(2, 1, 5.5, 5.5, None).unwrap();
        world.intelligence[1][2].anti_air = 1;
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut least = 1.0f32;
        for _ in 0..64 {
            let share = computers.air_share(&mut world, (1, 2));
            assert!((0.044..0.271).contains(&share), "a scaled draw: {share}");
            least = least.min(share);
        }
        assert!(least < 0.13, "under the old range: {least}");
    }

    /// Counts no candidate can fill: a land count with no land class moves to air when air has
    /// candidates and a share (one eligible type, so no draw), on top of air's own; with nothing
    /// eligible it goes back to land with land's own count added again, as the original adds it.
    #[test]
    fn unfillable_counts_move() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let before = world.checksum();
        let mut counts = [0u32; 3];
        (counts[LAND], counts[AIR]) = (4, 1);
        let mut shares = [0.0f32; 3];
        (shares[LAND], shares[AIR]) = (0.8, 0.2);
        let mut lengths = [0usize; 3];
        lengths[AIR] = 2;
        move_unfillable(&mut world, &mut counts, shares, lengths);
        assert_eq!((counts[LAND], counts[AIR], counts[SEA]), (0, 5, 0), "to air");
        assert_eq!(world.checksum(), before, "one eligible type, no draw");
        let mut counts = [0u32; 3];
        counts[LAND] = 4;
        move_unfillable(&mut world, &mut counts, shares, [0; 3]);
        assert_eq!(counts[LAND], 8, "back to land, counted twice");
    }

    /// With two types that could take what the ships leave, the shuffled list's back takes it
    /// (`FUN_0055ce7d` at 00494ce4): air is listed first, so the draw of 0 that swaps the two
    /// puts air at the back, and a draw of 1 leaves land there.
    #[test]
    fn the_back_of_the_shuffled_types_takes_the_unfillable() {
        let mut taken = [false; 2];
        // Small seeds all draw low first.
        for seed in (1..16_001).step_by(1000) {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(seed);
            let drawn = fixture_draw(seed);
            let mut counts = [0u32; 3];
            (counts[SEA], counts[LAND], counts[AIR]) = (4, 2, 1);
            let mut lengths = [1usize; 3];
            lengths[SEA] = 0;
            move_unfillable(&mut world, &mut counts, [0.4; 3], lengths);
            let expected = if drawn == 0 { (2, 5) } else { (6, 1) };
            assert_eq!((counts[LAND], counts[AIR]), expected, "seed {seed}, draw {drawn}");
            taken[drawn as usize] = true;
        }
        assert_eq!(taken, [true; 2], "both draws seen");
    }

    /// The first draw below two of a world of `seed`.
    fn fixture_draw(seed: u32) -> u32 {
        let mut fixture = Fixture::new();
        let drawn = fixture.world(seed).random_below(2);
        assert!(drawn < 2, "below two");
        drawn
    }

    /// The lists a class is a candidate in (00494d39) against its type as a favorite (by flags
    /// alone): a helicopter (unit class 7) is the land's but an air favorite, an airplane (3)
    /// the air's for both, a ship (4) the sea's, a hero (23) the land's, a transport none.
    #[test]
    fn helicopters_are_land_candidates_and_air_favorites() {
        use super::{SEA, flag_type, type_of};
        let of = |unit_class| {
            let class = crate::classes::Class { unit_class, ..Default::default() };
            (type_of(&class), flag_type(&class))
        };
        assert_eq!(of(7), (Some(LAND), Some(AIR)));
        assert_eq!(of(3), (Some(AIR), Some(AIR)));
        assert_eq!(of(4), (Some(SEA), Some(SEA)));
        assert_eq!(of(23), (Some(LAND), Some(LAND)));
        assert_eq!(of(0x11), (None, None));
    }

    /// The map a mission chooses from (00496134): an attack keeps the attacker, a raid the
    /// raider, both the transport that is neither, and a naval top-up (5) every class.
    #[test]
    fn a_mission_keeps_its_classes() {
        let mut fixture = Fixture::new();
        fixture.classes.truncate(3);
        for class in &mut fixture.classes {
            (class.ai_attack_use, class.ai_raid_use, class.unit_class) = (false, false, 5);
        }
        fixture.classes[0].ai_attack_use = true;
        fixture.classes[1].ai_raid_use = true;
        fixture.classes[2].unit_class = crate::transport::KINDS[0];
        let world = fixture.world(3);
        let mut map = super::Buildable { classes: [(0, 0); super::CLASS_COUNT_MAX], count: 3 };
        map.classes[..3].copy_from_slice(&[(1, 0), (2, 1), (3, 2)]);
        let kept = |mission: u8| -> Vec<u16> {
            map.pruned(&world, mission).all().iter().map(|c| c.1).collect()
        };
        assert_eq!(kept(0), [0, 2], "an attack");
        assert_eq!(kept(1), [1, 2], "a raid");
        assert_eq!(kept(5), [0, 1, 2], "a naval top-up");
    }

    /// The entries of a general list, as the original's vector holds them.
    fn entries(general: &super::General) -> Vec<u16> {
        (0..general.length).map(|at| general.at(at)).collect()
    }

    /// A kind that counters three of the target's classes first scores 9, and its class stands
    /// in the general list nine times, as the original's vector takes it: no count is cut.
    #[test]
    fn a_class_stands_in_the_list_once_a_point() {
        let mut fixture = Fixture::new();
        (fixture.classes[2].unit_kind, fixture.classes[3].unit_kind) = (4, 5);
        let mut scores = [0u32; KINDS];
        (scores[4], scores[5]) = (9, 300);
        let world = fixture.world(3);
        let (general, _, _) = walk(&world, &[2, 3], &mut scores, (2, 9));
        let list = entries(&general);
        assert_eq!(list.len(), 309, "a place a point");
        assert_eq!(list.iter().filter(|c| **c == 2).count(), 9, "nine of the first");
        assert_eq!((list[299], list[300]), (3, 2), "the class met first in front");
    }

    /// Computer 3's walk at tick 449 of the live game 921 (`notes/computer_players.md` 4.4), its
    /// classes renumbered: NeoEE's list held the classes in the order met from the back.
    #[test]
    fn classes_stand_in_the_order_met() {
        let mut fixture = Fixture::new();
        for (class, kind) in [(1, 4), (2, 7), (3, 7), (4, 7)] {
            fixture.classes[class].unit_kind = kind;
        }
        let mut scores = [0u32; KINDS];
        (scores[4], scores[7]) = (1, 2);
        let world = fixture.world(3);
        let (general, _, _) = walk(&world, &[1, 2, 3, 4], &mut scores, (4, 1));
        assert_eq!(entries(&general), [4, 4, 3, 3, 2, 2, 1], "as NeoEE's vector");
        assert_eq!(general.at(0), 4, "the class asked of the pool is the first met");
    }

    /// The walk over three scored land classes, one taken at most: the medic (unit set 129), met
    /// first, goes once to the general list and leaves the one place to the next class met,
    /// which follows it `score` times; the last class finds no place left. A medic that is
    /// also a cyber (set 56) is an ordinary class.
    #[test]
    fn medics_go_once_uncounted() {
        let mut fixture = Fixture::new();
        for (class, kind) in [(2, 4), (3, 5), (4, 7)] {
            fixture.classes[class].unit_kind = kind;
        }
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 130];
        sets[129][0] = 1 << 4;
        fixture.sets = sets.clone();
        let mut scores = [0u32; KINDS];
        (scores[4], scores[5], scores[7]) = (2, 3, 3);
        let world = fixture.world(3);
        let walked = walk(&world, &[2, 3, 4], &mut scores.clone(), (1, 9));
        assert_eq!(entries(&walked.0), [4, 3, 3, 3], "the medic once, where it was met");
        assert_eq!(walked.2, 0, "nothing specialized");
        let mut fixture = Fixture::new();
        for (class, kind) in [(2, 4), (3, 5), (4, 7)] {
            fixture.classes[class].unit_kind = kind;
        }
        sets[56][0] = 1 << 4;
        fixture.sets = sets;
        let world = fixture.world(3);
        let walked = walk(&world, &[2, 3, 4], &mut scores, (1, 9));
        assert_eq!(entries(&walked.0), [4, 4, 4], "a cyber takes the one place");
    }
}

//! The computer players' scouting (`EECPExplorationManager::Update` 0047b395;
//! `notes/computer_players.md` 5.5.1): every 30 s, with the Explore toggle and activity 7 on and
//! the whole map not in sight, the manager counts its land, sea and air explorers, each those
//! it keeps (not of an obsolete epoch) plus those it has asked for, and asks for one more of a
//! kind below its attribute (8 land, 9 sea, 10 air, any number a scenario sets, compared unsigned,
//! so a negative one asks at every look; `FUN_0047ac74`): the fastest class of the
//! kind the player can build now. A sea explorer needs the Dock's tech researched and not
//! obsolete and water on the map; an air explorer the later attack timer (`+0xf05`) and the
//! Airport's tech. A unit trained for a request becomes an explorer, retiring one of an epoch
//! two behind, and every explorer that is not exploring is sent to (`EEUGExplore`, 11002).
//!
//! The manager's requests (`+0x18`) are the personnel's (`EECPPersonnelRequest`, one slot;
//! `computer::personnel` `ExploreRequest`). As one is made (`FUN_00482f68` → `FUN_0048260c`) the
//! pool's first unit of the class fills it, and the same look makes it the explorer; with none
//! pooled one is ordered from the unit manager, and whichever unit of the class the player gains
//! next, the older requests served first, fills it (`FUN_00482aba`). A request whose slot is gone
//! (its unit lost, or closed ten minutes on by the personnel's update) is erased at the next look.
//!
//! An explorer leaves the list as it dies ([`World::explorer_lost`]), not at the next look, so a
//! save made in between lists no dead one. The look itself asks only whether an id is still a
//! unit, which a body is: a dead explorer that a file lists is counted until its body is gone,
//! and none is asked for in its place before that.

use super::personnel::{EXPLORE_REQUESTS_MAX, ExploreRequest};
use super::{Computer, Computers};
use crate::world::World;

/// How often the manager looks.
const EXPLORE_MS: u32 = 30_000;
/// The exploring activity.
const EXPLORING: u8 = 7;
/// Explorers a computer player keeps (port-only bound; the original's vector grows). The shipped
/// attributes ask for one of each of the three kinds, but a scenario may set them to any number,
/// and one of an epoch gone by makes room for another. One a kind joins at a look at most, so
/// this many take close to three hours of play with none lost. Past it the game stops, and a file
/// with more is refused (`crate::load_room`).
pub(crate) const EXPLORERS_MAX: usize = 1024;
/// The explorers the fixed words hold; the further ones follow ([`Explorers::further`]), so a
/// short list saves and hashes as it did when this was the limit.
const EXPLORERS_HEAD: usize = 3;
/// Words the explorers take in a save and in the checksum before the further ones: the count and
/// the units.
pub(crate) const EXPLORER_WORDS: usize = 1 + EXPLORERS_HEAD;
/// The kinds, in the order the manager counts them (`FUN_0047ac74`'s argument).
pub(crate) const LAND: u8 = 0;
pub(crate) const SEA: u8 = 1;
pub(crate) const AIR: u8 = 2;
/// How long a request is kept (`FUN_00482f68`: `+0x34 = now + 600000`).
const ASKED_MS: u32 = 600_000;
/// The Dock's tech (2023, `0x7e7`) and the Airport's (10008, `0x2718`), which the sea and the
/// air explorers need researched and not obsolete (`GetTechStates`).
const DOCK_TECH: i32 = 0x7e7;
const AIRPORT_TECH: i32 = 0x2718;
/// The fishing boats' unit class, never an explorer (`+0x4b4 != 0x16`).
const FISHING_BOATS: i32 = 0x16;
/// The unit kinds (`class+0x4cc`) the explorers' screen refuses (0042dbeb to 0042dc1a).
const NEVER_KINDS: [i32; 11] = [1, 3, 10, 13, 14, 15, 16, 20, 25, 26, 27];

const _: () = assert!(EXPLORERS_MAX <= u16::MAX as usize, "a count in a half word");
const _: () = assert!(EXPLORERS_HEAD < EXPLORERS_MAX, "room past the fixed words");

/// The explorers a computer player keeps (`+0x08`, by id). Those it has asked for (`+0x18`) are
/// with the personnel (`Pool::explore_requests`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Explorers {
    units: [u32; EXPLORERS_MAX],
    count: u16,
}

impl Explorers {
    /// No explorer kept.
    pub(super) const NONE: Explorers = Explorers { units: [0; EXPLORERS_MAX], count: 0 };
}

impl Default for Explorers {
    fn default() -> Self {
        Self::NONE
    }
}

impl Explorers {
    /// Its fixed words, for the save and the checksum, which [`Explorers::further`] follows.
    pub(crate) fn words(&self) -> [u32; EXPLORER_WORDS] {
        let mut words = [0u32; EXPLORER_WORDS];
        words[0] = u32::from(self.count);
        words[1..].copy_from_slice(&self.units[..EXPLORERS_HEAD]);
        assert!(usize::from(self.count) <= EXPLORERS_MAX, "a bounded list");
        assert!(self.units[usize::from(self.count)..].iter().all(|u| *u == 0), "none past it");
        words
    }

    /// The explorers past the fixed words'.
    pub(crate) fn further(&self) -> &[u32] {
        let further = self.units().get(EXPLORERS_HEAD..).unwrap_or_default();
        assert!(further.len() <= EXPLORERS_MAX - EXPLORERS_HEAD, "a bounded list");
        assert!(further.is_empty() || self.units().len() > EXPLORERS_HEAD, "after the first");
        further
    }

    /// The explorers from their fixed words and the further ones, read by `next`; `None` for a
    /// count no game makes, a unit past it, or words that run out.
    pub(crate) fn read(words: &[u32], next: &mut dyn FnMut() -> Option<u32>) -> Option<Explorers> {
        assert_eq!(words.len(), EXPLORER_WORDS, "the explorers' words");
        let count = u16::try_from(words[0]).ok().filter(|c| usize::from(*c) <= EXPLORERS_MAX)?;
        let mut explorers = Explorers { count, ..Explorers::default() };
        explorers.units[..EXPLORERS_HEAD].copy_from_slice(&words[1..]);
        for unit in explorers.units[..usize::from(count)].iter_mut().skip(EXPLORERS_HEAD) {
            *unit = next()?;
        }
        if explorers.units[usize::from(count)..].iter().any(|u| *u != 0) {
            return None;
        }
        assert_eq!(explorers.words()[..], words[..], "the same words back");
        Some(explorers)
    }

    /// Explorers kept, in order, for tests.
    #[cfg(test)]
    pub(crate) fn kept(units: &[u32]) -> Explorers {
        assert!(units.len() <= EXPLORERS_MAX, "a bounded list");
        let mut explorers = Explorers::default();
        explorers.units[..units.len()].copy_from_slice(units);
        explorers.count = u16::try_from(units.len()).expect("bounded");
        assert_eq!(explorers.units(), units, "kept in order");
        explorers
    }

    /// The explorers kept, by id.
    pub(crate) fn units(&self) -> &[u32] {
        assert!(usize::from(self.count) <= EXPLORERS_MAX, "a bounded list");
        &self.units[..usize::from(self.count)]
    }

    /// Takes the list the world holds for `player`, which hears of deaths and swaps while the
    /// player's state is held apart from it. The list changes elsewhere only in the update,
    /// which hands its own back to the world.
    pub(super) fn follow(&mut self, world: &World<'_>, player: u8) {
        let Some(copy) = &world.computer_state.players[usize::from(player)] else { return };
        assert_eq!(copy.player, player, "the same player");
        *self = copy.explorers;
        assert!(usize::from(self.count) <= EXPLORERS_MAX, "a bounded list");
    }

    /// Adds `unit`, after the others.
    pub(super) fn push(&mut self, unit: u32) {
        let count = usize::from(self.count);
        assert!(count < EXPLORERS_MAX, "room for every explorer");
        self.units[count] = unit;
        self.count += 1;
        assert_eq!(self.units().last(), Some(&unit), "the last");
    }

    fn erase_unit(&mut self, at: usize) {
        assert!(at < usize::from(self.count), "a kept explorer");
        self.units.copy_within(at + 1..usize::from(self.count), at);
        self.count -= 1;
        self.units[usize::from(self.count)] = 0;
    }
}

/// The id of the water area of the most tiles, the last of equals (`FindLargestAreaOfKind(2)`
/// 00425db0, from the back); 0 with none.
fn largest_water(world: &World<'_>) -> u16 {
    let areas = world.continents();
    let water = (1..=areas.count()).filter_map(|id| Some((areas.area(id)?, id)));
    let largest = water
        .filter(|(area, _)| area.kind == crate::continents::WATER)
        .max_by_key(|(area, id)| (area.tiles, *id))
        .map_or(0, |(_, id)| id);
    assert!(largest <= areas.count(), "an area of the list");
    assert!(largest != u16::MAX, "a record");
    largest
}

/// The area an explorer of `class` is asked for in: the largest water for a ship
/// (`FindLargestAreaOfKind(2)` 00425db0, in `FUN_0047ac74`), else none.
pub(super) fn request_area(world: &World<'_>, class: u16) -> u16 {
    let area = if kind_of(world, class) == Some(SEA) { largest_water(world) } else { 0 };
    assert!(usize::from(class) < world.rules.classes.len(), "a class of the rules");
    assert!(area <= world.continents().count(), "an area of the list");
    area
}

/// The kind of explorer `class` makes: land (neither flying nor naval), sea (naval) or air
/// (flying) (`class+0x5d4` bits 0 and 2); `None` for a fishing boat.
pub(super) fn kind_of(world: &World<'_>, class: u16) -> Option<u8> {
    let kind = world.rules.classes.get(usize::from(class))?;
    if kind.unit_class == FISHING_BOATS {
        return None;
    }
    let explorer = match super::intelligence::movement(kind) {
        super::intelligence::SEA => SEA,
        super::intelligence::AIR => AIR,
        _ => LAND,
    };
    assert!(explorer <= AIR, "three kinds");
    assert!(usize::from(class) < world.rules.classes.len(), "a class of the rules");
    Some(explorer)
}

/// Whether `player` has researched the tech `id` and it is not obsolete (`GetTechStates`).
fn researched(world: &World<'_>, player: u8, id: i32) -> bool {
    let Ok(at) = world.rules.techs.binary_search_by_key(&id, |t| t.id) else { return false };
    let at = u16::try_from(at).expect("under TECH_COUNT_MAX");
    let open = world.researched(player, at) && !world.tech_obsolete(player, id);
    assert!(!open || world.researched(player, at), "researched");
    assert!(player != 0, "the world researches nothing");
    open
}

impl World<'_> {
    /// The exploration manager's part of a computer player's `OnUnitKilled` (0043f736 to
    /// `FUN_0047b2f9`): the unit at `index` leaves its owner's explorers as it dies or goes over
    /// to another player. One replaced by a unit of the same player's
    /// (`AttackPairRelation_00546478` 1) stays for the swap ([`World::replace_explorers`]); the
    /// caller skips it.
    pub(crate) fn explorer_lost(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(usize::from(unit.owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let slot = usize::from(unit.owner);
        let seated = self.computer_state.players[slot].as_mut().map(|c| &mut c.explorers);
        // One the load strands leaves the file's list, which its player takes with its seat.
        let stranding = self.recording.stranding == Some(unit.owner);
        let held = self.computer_state.loaded[slot].as_mut().filter(|_| stranding);
        let Some(explorers) = seated.or(held.map(super::loaded::Loaded::explorers)) else { return };
        // The first of its entries alone (`FUN_0044041c`, `PointerVectorErase`): a file may list
        // a unit twice.
        let listed = explorers.units().len();
        if let Some(at) = explorers.units().iter().position(|id| *id == unit.id) {
            explorers.erase_unit(at);
        }
        assert!(explorers.units().len() + 1 >= listed, "one entry at most");
    }

    /// The exploration manager's part of the unit swaps (`FUN_0047b072`, from the computer
    /// player's slot 39 0043d7cc): from the last pair to the first, with the old or the new
    /// unit `player`'s, an explorer kept by the old unit's id (`+0x24`) is kept by the new's.
    pub(crate) fn replace_explorers(&mut self, player: u8, pairs: &[(u32, u32)]) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        for &(old, new) in pairs.iter().rev() {
            let theirs = |id: u32| self.unit(id).is_some_and(|u| u.owner == player);
            if old == 0 || new == 0 || !(theirs(old) || theirs(new)) {
                continue;
            }
            let Some(computer) = self.computer_state.players[usize::from(player)].as_mut() else {
                return;
            };
            let count = usize::from(computer.explorers.count);
            if let Some(slot) = computer.explorers.units[..count].iter_mut().find(|i| **i == old) {
                *slot = new;
            }
            assert!(count <= EXPLORERS_MAX, "a bounded list");
        }
    }
}

impl Computers<'_> {
    /// The exploration manager's update (`EECPExplorationManager::Update` 0047b395).
    pub(super) fn explore(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        let player = computer.player;
        assert!(player != 0, "the world does not explore");
        let toggled = world.ai_toggle(player, crate::world::AI_EXPLORE);
        if !toggled || now < computer.explore_ms || !Self::on(computer, EXPLORING) {
            return;
        }
        // A player who sees the whole map has nothing to explore (`player+0x465`); the timer
        // is then left as it is.
        if world.sees_all(player) {
            return;
        }
        // A death or a swap earlier in this think is told to the world's copy.
        computer.explorers.follow(world, player);
        Self::forget_explorers(computer, world);
        // Compared unsigned (`jae` in 0047b395): one below zero is more than any count.
        let wanted = |id: usize| u32::from_ne_bytes(self.attributes[id].first.to_ne_bytes());
        let (water, _) = super::selector::tiles(world);
        let sea_open = water > 0 && researched(world, player, DOCK_TECH);
        let air_open = computer.attacked_once && researched(world, player, AIRPORT_TECH);
        for (kind, wanted, open) in
            [(LAND, wanted(8), true), (SEA, wanted(9), sea_open), (AIR, wanted(10), air_open)]
        {
            if open && Self::explorers_of(computer, world, kind) < wanted {
                self.ask_for_explorer(computer, world, kind, now);
            }
        }
        Self::take_explorers(computer, world);
        self.send_explorers(computer, world);
        if let Some(copy) = world.computer_state.players[usize::from(player)].as_mut() {
            copy.explorers = computer.explorers;
        }
        computer.explore_ms = now + EXPLORE_MS;
        assert!(computer.explore_ms > now, "the next look is later");
        assert!(usize::from(computer.explorers.count) <= EXPLORERS_MAX, "bounded");
    }

    /// The explorers no longer in the game ([`World::look_up`]: a body is until deleted), and the
    /// requests whose slot is gone, are erased.
    fn forget_explorers(computer: &mut Computer, world: &mut World<'_>) {
        let player = computer.player;
        let explorers = &mut computer.explorers;
        for at in (0..usize::from(explorers.count)).rev() {
            let id = explorers.units[at];
            if world.look_up(id).is_none() {
                explorers.erase_unit(at);
            }
        }
        let pool = &mut world.personnel[usize::from(player)];
        for at in (0..pool.explore_requests().len()).rev() {
            if pool.explore_requests()[at].class == 0 {
                pool.erase_explore_request(at);
            }
        }
        assert!(pool.explore_requests().iter().all(|r| r.class != 0), "each with its slot");
        assert!(explorers.units().iter().all(|id| world.look_up(*id).is_some()), "units");
    }

    /// The explorers of `kind` counted: those kept whose class's epoch is at least one below
    /// the player's (`+0x508 >= epoch - 1`), and those asked for, by their slot's class.
    fn explorers_of(computer: &Computer, world: &World<'_>, kind: u8) -> u32 {
        let epoch = i32::from(world.player(computer.player).map_or(0, |p| p.epoch));
        let explorers = &computer.explorers;
        let kept = explorers.units().iter().filter_map(|id| world.unit(*id)).filter(|u| {
            let current = super::build::class_epoch(world, u.class)
                .is_some_and(|e| i32::from(e) >= epoch - 1);
            kind_of(world, u.class) == Some(kind) && current
        });
        let requests = world.personnel[usize::from(computer.player)].explore_requests();
        let asked = requests.iter().filter(|r| kind_of(world, r.class) == Some(kind));
        let count = u32::try_from(kept.count() + asked.count()).expect("bounded lists");
        let most = EXPLORERS_MAX + EXPLORE_REQUESTS_MAX;
        assert!(crate::map::index(count) <= most, "within the lists");
        assert!(kind <= AIR, "one of three kinds");
        count
    }

    /// `FUN_0047ac74(kind)`: the fastest class of `kind` the player can build is asked for,
    /// one unit, when its speed is above 0. The request is filled as it is made
    /// (`FUN_0048260c`): by the personnel pool's first unit of the class, or else by one ordered
    /// from the unit manager.
    fn ask_for_explorer(&self, computer: &mut Computer, world: &mut World<'_>, kind: u8, now: u32) {
        let Some(class) = self.fastest(world, computer, kind) else { return };
        let player = computer.player;
        let sequence = world.personnel[usize::from(player)].next_request();
        let unit = world.take_from_personnel(player, class).unwrap_or(0);
        if unit == 0 {
            let area = request_area(world, class);
            self.request_units_at(computer, world, (class, 1), (0, area));
        }
        let request = ExploreRequest { class, sequence, unit, until_ms: now + ASKED_MS };
        let asked = world.personnel[usize::from(player)].ask_explorer(request);
        assert!(asked, "room for every request open at once");
        assert!(kind_of(world, class) == Some(kind), "a class of the kind");
    }

    /// The class `FUN_0047ac74` asks for: of the classes the explorers' screen takes
    /// ([`Self::explores`]), by unit kind and then by id as `ScreenUnitClasses_00430205`'s map
    /// holds them, the first of the fastest of `kind` by the player's own top speed (stats
    /// `+0xac`), when it moves at all.
    fn fastest(&self, world: &World<'_>, computer: &Computer, kind: u8) -> Option<u16> {
        let player = computer.player;
        let carriers = super::selector::carriers(world, computer);
        let mut best: Option<(f32, i32, u16)> = None;
        for id in (0..world.rules.classes.len()).filter_map(|i| u16::try_from(i).ok()) {
            if kind_of(world, id) != Some(kind) || !Self::explores(world, (player, carriers), id) {
                continue;
            }
            let speed = world.kind(player, id).maximum_velocity;
            let unit_kind = world.rules.classes[usize::from(id)].unit_kind;
            let better = best.is_none_or(|(most, held_kind, _)| {
                speed > most || (speed == most && unit_kind < held_kind)
            });
            if speed > 0.0 && better {
                best = Some((speed, unit_kind, id));
            }
        }
        assert!(best.is_none_or(|(speed, _, _)| speed.is_finite()), "a speed");
        assert!(best.is_none_or(|(_, kind, _)| kind > 0), "of a unit kind");
        best.map(|(_, _, class)| class)
    }

    /// The explorers' screen (`EEAIFOAcceptableComputerPlayerExplorerUnitScreener` 0042db66,
    /// disassembled): a class the player can ask for now (0042d99d, `selector::buildable`), no
    /// citizen's or fishing boat's, of the epoch before the player's or later (`+0x508`), of one
    /// population at most, whose script has FindUnexploredArea (`GetActionEntry_00622017`
    /// 0x2afa; not asked in a world without scripts **[port]**), casting no power (`+0x61f`),
    /// never healed (`+0x49c` 0), no healer (`+0x624`), and not of the unit kinds 1, 3, 10, 13 to
    /// 16, 20 and 25 to 27.
    fn explores(world: &World<'_>, (player, carriers): (u8, bool), id: u16) -> bool {
        let Some(epoch) = super::selector::buildable(world, player, id, carriers) else {
            return false;
        };
        let class = &world.rules.classes[usize::from(id)];
        let finds = world.class_table(id).is_none_or(|table| {
            table.action(crate::behavior::explore::FIND_UNEXPLORED_AREA).is_some()
        });
        let current = epoch + 1 >= world.player_state(player).epoch;
        let plain = !class.casts_powers
            && class.heal_threshold == 0.0
            && !world.rules.catalog.in_set(crate::behavior::healers::HEALERS, id);
        let worker = [6, FISHING_BOATS].contains(&class.unit_class);
        let single = world.rules.classes[usize::from(id)].population <= 1;
        assert!(class.unit_kind > 0, "the map drops kind 0");
        assert!(epoch <= world.player_state(player).epoch, "of an epoch reached");
        current && single && plain && !worker && finds && !NEVER_KINDS.contains(&class.unit_kind)
    }

    /// The units that fill the requests (share 1.0) become explorers, the last request first:
    /// the first explorer whose class's epoch is two or more behind the player's is let go
    /// first (stopped, `AdvanceGoalQueue` and Idle), and then the request gives its unit up,
    /// which leaves its area group (`FUN_00482028` → `FUN_004717e1`), and is deleted
    /// (`FUN_00482908`).
    fn take_explorers(computer: &mut Computer, world: &mut World<'_>) {
        let player = computer.player;
        let slot = usize::from(player);
        for at in (0..world.personnel[slot].explore_requests().len()).rev() {
            let request = world.personnel[slot].explore_requests()[at];
            if request.unit == 0 && request.class != 0 {
                continue;
            }
            if request.unit != 0 {
                Self::retire_explorer(computer, world);
                let transport = super::personnel::TRANSPORT_KINDS
                    .contains(&world.kind(player, request.class).unit_class);
                if !transport {
                    super::groups::leave_area(world, player, request.unit);
                }
                computer.explorers.push(request.unit);
            }
            world.personnel[slot].erase_explore_request(at);
        }
        // A unit let go above may fill a request the walk had passed (`FUN_00482aba` offers it
        // to the explorers' requests first), so a filled one can stand at the end; the next
        // update takes it.
        assert!(usize::from(computer.explorers.count) <= EXPLORERS_MAX, "bounded");
    }

    /// Lets go of the first explorer of an epoch two behind the player's, if any, back to the
    /// personnel (`EECPExplorationManager::Update` 0047b395 → `FUN_00483a4d`).
    fn retire_explorer(computer: &mut Computer, world: &mut World<'_>) {
        let player = computer.player;
        let epoch = i32::from(world.player(player).map_or(0, |p| p.epoch));
        let old = computer.explorers.units().iter().position(|id| {
            world.unit(*id).is_some_and(|u| {
                super::build::class_epoch(world, u.class).is_some_and(|e| i32::from(e) < epoch - 1)
            })
        });
        let Some(at) = old else { return };
        let unit = computer.explorers.units[at];
        // A dead one takes no order: a file's request can name a body (0047b395 lists it).
        world.order_stop(player, unit);
        // It goes back to the personnel (`FUN_00483a4d`), its stance its class's again
        // (`u+0x208` from class `+0x414`).
        if let Some(index) = world.index_of(unit) {
            world.unit_mut(index).stance = None;
        }
        world.return_to_personnel(player, unit);
        computer.explorers.erase_unit(at);
        assert!(!computer.explorers.units().contains(&unit), "let go");
        assert!(epoch >= 2, "only an epoch two behind is let go");
    }

    /// Every explorer standing with no goal (`+0x1f0`, its queue 0's head), in no container
    /// (`+0x1d8`) unless it is of an air traffic kind (class `+0x28`: an airplane in its
    /// airport), takes the difficulty's stance, the first of `dbunitbehavior` on easy and the
    /// fourth on hard (`DAT_008d2044`; medium leaves it), and a fresh explore goal
    /// (`EEUGExplore` made with 0, so not a player's order; action 11002). Both are set on the
    /// unit itself, not through a group's order, so an airplane parked in its Airport takes them
    /// (mixed game 5105 at tick 11,101). The last explorer first.
    fn send_explorers(&self, computer: &Computer, world: &mut World<'_>) {
        let player = computer.player;
        let stance = match self.difficulty {
            super::Difficulty::Easy => Some(0),
            super::Difficulty::Medium | super::Difficulty::Other => None,
            super::Difficulty::Hard => Some(3),
        };
        for id in computer.explorers.units().iter().rev() {
            let Some(unit) = world.unit(*id).copied() else { continue };
            let free = !unit.held || world.class_of(&unit).air_traffic_kind != 0;
            if unit.hit_points > 0 && free && unit.action != 0 && !unit.order_goal().is_some() {
                let index = world.index_of(unit.id).expect("a unit of the table");
                if let Some(stance) = stance {
                    world.take_stance(index, stance);
                }
                world.explore_from(index, false);
            }
        }
        assert!(player != 0, "the world does not explore");
        assert!(computer.explorers.units().len() <= EXPLORERS_MAX, "bounded");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use super::{EXPLORER_WORDS, Explorers};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// The fixture's fighter (1) trained at the town center (4) for nothing.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        fixture.classes[1].tech_id = 9050;
        (fixture.classes[1].unit_class, fixture.classes[1].unit_kind) = (5, 2);
        (fixture.classes[1].ai_attack_use, fixture.classes[1].population) = (true, 1);
        let tech = crate::techs::Tech {
            id: 9050,
            build_milliseconds: 1000,
            object: 1,
            producers: [4, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        };
        fixture.techs.insert(1, tech);
        fixture
    }

    /// A computer player that explores (activity 7), its town center standing, and an attribute
    /// of one explorer of each kind.
    fn explorer(world: &crate::world::World<'_>) -> super::super::Computer {
        let computers = Computers::new(world, 1 << 1, &ONE_EACH, ROSTER, Difficulty::Medium);
        super::super::Computer { activities: 1 << 7, ..computers.computer(world, 1) }
    }

    const ONE_EACH: [Attribute; ATTRIBUTE_COUNT] = {
        let mut attributes = [Attribute { first: 0, second: 0, third: 0.0 }; ATTRIBUTE_COUNT];
        (attributes[8].first, attributes[9].first, attributes[10].first) = (1, 1, 1);
        attributes
    };

    /// Fighters asked of the unit manager.
    fn asked(computer: &super::super::Computer) -> u16 {
        let live = usize::from(computer.request_count);
        computer.requests[..live].iter().filter(|r| r.class == 1).map(|r| r.count).sum()
    }

    /// The land explorer (attribute 8, one; `EECPExplorationManager::Update` 0047b395) with
    /// nobody in the personnel: one unit of the fastest land class the player can train, the
    /// fighter, is ordered, and no more while that request is outstanding; the fighter the
    /// player gains next fills it and becomes the explorer at the next look, and the request is
    /// erased, so the look after asks for none. No sea explorer is asked for without the Dock's
    /// tech. The state comes back from its words, and the same twice.
    #[test]
    fn a_land_explorer_is_asked_for_once_and_kept() {
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = fixture();
            let mut world = fixture.world(5);
            world.spawn(1, 4, 8.5, 8.5, None).unwrap();
            let computers = Computers::new(&world, 1 << 1, &ONE_EACH, ROSTER, Difficulty::Medium);
            let mut computer = explorer(&world);
            computers.explore(&mut computer, &mut world, 0);
            assert_eq!(asked(&computer), 1, "one fighter ordered");
            let request = world.personnel[1].explore_requests()[0];
            assert_eq!((request.class, request.unit, request.until_ms), (1, 0, 600_000), "open");
            let words = world.personnel[1].words();
            let mut words = words.into_iter();
            let back = super::super::personnel::Pool::read(&mut || words.next());
            assert_eq!(back, Some(world.personnel[1]), "the same back");
            computers.explore(&mut computer, &mut world, 30_000);
            assert_eq!(asked(&computer), 1, "not again while it is outstanding");
            let fighter = world.spawn(1, 1, 12.5, 8.5, None).unwrap();
            assert!(world.add_to_personnel(1, fighter), "taken by the request");
            assert!(world.personnel[1].entries().is_empty(), "so not pooled");
            assert!(computer.explorers.units().is_empty(), "no explorer before the next look");
            computers.explore(&mut computer, &mut world, 60_000);
            assert_eq!(computer.explorers.units(), &[fighter], "the fighter explores");
            assert!(world.personnel[1].explore_requests().is_empty(), "met");
            computers.explore(&mut computer, &mut world, 90_000);
            assert!(world.personnel[1].explore_requests().is_empty(), "one is enough");
            let words = computer.explorers.words();
            assert_eq!(words.len(), EXPLORER_WORDS, "the explorers' words");
            let back = Explorers::read(&words, &mut || None);
            assert_eq!(back, Some(computer.explorers), "the same back");
            runs.push((words, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// A scenario's own numbers of explorers, five and one below zero, which compared unsigned is
    /// no limit: one more is asked for at each look, past the third, and each fighter gained
    /// joins them; at five the asking stops, and below zero it goes on. The list and the open
    /// requests come back from their words, the further ones after the fixed.
    #[test]
    fn a_scenario_s_number_of_explorers_is_the_limit() {
        for (first, most) in [(5, 5u32), (-1, 12), (0, 0)] {
            let mut fixture = fixture();
            let mut world = fixture.world(5);
            world.spawn(1, 4, 8.5, 8.5, None).unwrap();
            let mut attributes = ONE_EACH;
            attributes[8].first = first;
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let mut computer = explorer(&world);
            for look in 0..12u32 {
                computers.explore(&mut computer, &mut world, look * 30_000);
                let open = u32::try_from(world.personnel[1].explore_requests().len()).unwrap();
                assert_eq!(open, most.min(look + 1), "{first} at look {look}");
            }
            let pool = world.personnel[1];
            let words: Vec<u32> = pool.words().into_iter().chain(pool.further()).collect();
            let mut left = words.iter().copied();
            let back = super::super::personnel::Pool::read(&mut || left.next());
            assert_eq!((back, left.next()), (Some(pool), None), "the requests back");
            for at in 0..most {
                let fighter = world.spawn(1, 1, 10.5 + at as f32, 12.5, None).unwrap();
                assert!(world.add_to_personnel(1, fighter), "taken by a request");
            }
            computers.explore(&mut computer, &mut world, 12 * 30_000);
            let explorers = computer.explorers;
            assert_eq!(u32::from(explorers.count), most, "each explores");
            let asked = world.personnel[1].explore_requests().len();
            assert_eq!(asked, usize::from(first < 0), "and one more without a limit");
            let mut further = explorers.further().iter().copied();
            let back = Explorers::read(&explorers.words(), &mut || further.next());
            assert_eq!((back, further.next()), (Some(explorers), None), "the explorers back");
            if most > 3 {
                assert_eq!(Explorers::read(&explorers.words(), &mut || None), None, "cut short");
            }
            let past = [u32::try_from(super::EXPLORERS_MAX).unwrap() + 1, 1, 1, 1];
            assert_eq!(Explorers::read(&past, &mut || Some(1)), None, "past the bound");
        }
    }

    /// An explorer the load strands leaves the file's list in its kill (0047b2f9), before its
    /// player has taken its seat and the list with it.
    #[test]
    fn a_stranded_explorer_leaves_the_file_s_list() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let ids = [8.5, 12.5].map(|x| world.spawn(1, 1, x, 8.5, None).unwrap());
        let mut loaded = super::super::loaded::Loaded::default();
        [ids[0], ids[0], ids[1]].into_iter().for_each(|id| loaded.explorers().push(id));
        world.computer_state.loaded[1] = Some(loaded);
        assert!(world.strand_loaded(ids[0], true), "killed");
        let left = world.computer_state.loaded[1].as_mut().unwrap().explorers();
        assert_eq!(left.units(), &ids, "its first entry gone, as the original erases one");
    }

    /// The explorers' requests of a save (`RepairPointers` 004820f0): one with no unit (-1) is
    /// open, one whose unit the save lacks loses its slot (00482166) and so goes at the next
    /// update, and one whose unit is a body is still filled, so the body is listed as the
    /// explorer (0047b395) and, given no orders, keeps another from being asked for.
    #[test]
    fn a_loaded_request_keeps_a_body_and_loses_a_gone_unit() {
        use scenario::computer_fields::{Request, RequestItem};
        use scenario::persist::{Field, List};
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let fighter = world.spawn(1, 1, 12.5, 8.5, None).unwrap();
        let index = world.index_of(fighter).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        assert!(!world.unit(fighter).unwrap().alive, "a body");
        let mut bytes = [[0u8; 13]; 3];
        let units = [u32::MAX, 0x0100_0999, fighter];
        let mut requests = [Request::blank(); 3];
        for (key, (request, room)) in (0..).zip(requests.iter_mut().zip(bytes.iter_mut())) {
            let item = RequestItem { words: [units[key as usize], 1, u32::MAX], flag: 1 };
            request.items = List::encode(&[item], room).unwrap();
            (request.key, request.tail) = (key, [0, 600_000]);
        }
        let mut encoded = [0u8; 512];
        let size: u32 = requests.iter().map(|r| scenario::persist::measure(r).unwrap()).sum();
        let size = usize::try_from(size).unwrap();
        let mut keys = [0u8; 12];
        let mut saved = scenario::computer_fields::Computer::blank();
        saved.combat.requests = List::encode(&requests, &mut encoded[..size]).unwrap();
        saved.exploration_list = List::encode(&[0, 1, 2], &mut keys).unwrap();
        world.load_explore_requests(1, &saved);
        let kept = world.personnel[1].explore_requests().iter().map(|r| (r.class, r.unit));
        assert!(kept.eq([(1, 0), (1, fighter)]), "the open one and the body's");
        world.personnel[1].erase_explore_request(0);
        let computers = Computers::new(&world, 1 << 1, &ONE_EACH, ROSTER, Difficulty::Medium);
        let mut computer = explorer(&world);
        computers.explore(&mut computer, &mut world, 0);
        assert_eq!(computer.explorers.units(), &[fighter], "the body listed");
        assert_eq!(asked(&computer), 0, "and nobody else asked for");
    }

    /// The personnel's repair lets a unit stand in one request, the first made that holds it
    /// (0048379f, its walk of the requests), an attack group's among them: an explorer's made
    /// later that holds it too loses its slot, so the explorers' next update drops it. One of a
    /// unit no earlier request holds is kept.
    #[test]
    fn a_loaded_request_loses_a_unit_an_earlier_one_holds() {
        use scenario::computer_fields::{Request, RequestItem};
        use scenario::persist::{Field, List};
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let [first, second] = [10.5, 12.5].map(|x| world.spawn(1, 1, x, 8.5, None).unwrap());
        let mut bytes = [[0u8; 13]; 3];
        let mut requests = [Request::blank(); 3];
        let units = [first, first, second];
        for (key, (request, room)) in (0..).zip(requests.iter_mut().zip(bytes.iter_mut())) {
            let item = RequestItem { words: [units[key as usize], 1, u32::MAX], flag: 0 };
            request.items = List::encode(&[item], room).unwrap();
            (request.key, request.tail) = (key, [0, 600_000]);
        }
        let mut encoded = [0u8; 512];
        let size: u32 = requests.iter().map(|r| scenario::persist::measure(r).unwrap()).sum();
        let size = usize::try_from(size).unwrap();
        let mut keys = [0u8; 8];
        let mut saved = scenario::computer_fields::Computer::blank();
        saved.combat.requests = List::encode(&requests, &mut encoded[..size]).unwrap();
        // The first is an attack group's: the explorers' list names the other two.
        saved.exploration_list = List::encode(&[1, 2], &mut keys).unwrap();
        world.load_explore_requests(1, &saved);
        let kept = world.personnel[1].explore_requests().iter().map(|r| (r.sequence, r.unit));
        assert!(kept.eq([(2, second)]), "the later one of the first unit dropped");
    }

    /// A unit already in the personnel is taken before one is ordered (`FUN_0048260c` from
    /// `FUN_00482f68`): the pool's first of the class, not the newest, becomes the explorer in
    /// the same look, and nothing is asked of the unit manager.
    #[test]
    fn a_pooled_fighter_explores_at_once() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &ONE_EACH, ROSTER, Difficulty::Medium);
        let [first, second] = [10.5, 12.5].map(|x| world.spawn(1, 1, x, 8.5, None).unwrap());
        for id in [first, second] {
            assert!(!world.add_to_personnel(1, id), "pooled");
        }
        let mut computer = explorer(&world);
        computers.explore(&mut computer, &mut world, 0);
        assert_eq!(computer.explorers.units(), &[first], "the first pooled");
        assert_eq!(asked(&computer), 0, "none ordered");
        assert_eq!(world.personnel[1].entries(), &[(1, second)], "the other stays");
        assert!(world.personnel[1].explore_requests().is_empty(), "met at once");
    }

    /// A unit that fills a request and is lost before the next look takes the request with it
    /// (`RemoveUnit_00483ccb` → `ReleaseUnit_0048206e` erases the slot), so the look asks again.
    #[test]
    fn a_lost_unit_takes_its_request_along() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &ONE_EACH, ROSTER, Difficulty::Medium);
        let mut computer = explorer(&world);
        computers.explore(&mut computer, &mut world, 0);
        let fighter = world.spawn(1, 1, 12.5, 8.5, None).unwrap();
        assert!(world.add_to_personnel(1, fighter), "taken by the request");
        world.remove_from_personnel(1, 1, fighter);
        let request = world.personnel[1].explore_requests()[0];
        assert_eq!((request.class, request.unit), (0, 0), "its slot gone");
        computers.explore(&mut computer, &mut world, 30_000);
        let requests = world.personnel[1].explore_requests();
        assert_eq!(requests.len(), 1, "the empty one erased, another made");
        assert_eq!((requests[0].class, requests[0].sequence), (1, 1), "the second request");
    }

    /// A computer player at `now` 0 whose one land explorer is a fighter, kept in the world.
    fn with_an_explorer(world: &mut crate::world::World<'_>) -> u32 {
        world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let fighter = world.spawn(1, 1, 12.5, 8.5, None).unwrap();
        let mut computer = explorer(world);
        computer.explorers = Explorers::kept(&[fighter]);
        world.computer_state.players[1] = Some(computer);
        fighter
    }

    /// An explorer leaves the list as it dies (`FUN_0047b2f9` from `OnUnitKilled` 0043f736), not
    /// at the next look, so a save made between the two lists none; also while its player's
    /// state is held apart for a think, which goes on with the world's list. One converted
    /// leaves as it goes over; one replaced by its own player's unit stays for the swap.
    #[test]
    fn an_explorer_leaves_as_it_dies() {
        use crate::units::Killed;
        for (how, stays) in
            [(Killed::Dying, false), (Killed::Gone, false), (Killed::Replaced, true)]
        {
            let mut fixture = fixture();
            let mut world = fixture.world(5);
            let fighter = with_an_explorer(&mut world);
            let mut thinking = world.computer_state.players[1].expect("a computer player");
            let index = world.index_of(fighter).expect("standing");
            world.unit_mut(index).hit_points = 0;
            world.kill_alone_as(index, how);
            let kept = world.computer_state.players[1].expect("a computer player").explorers;
            assert_eq!(kept.units().contains(&fighter), stays, "{how:?}");
            assert_eq!(thinking.explorers.units(), &[fighter], "a copy hears nothing");
            thinking.explorers.follow(&world, 1);
            assert_eq!(thinking.explorers, kept, "until it follows the world's");
        }
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let fighter = with_an_explorer(&mut world);
        let index = world.index_of(fighter).expect("standing");
        world.explorer_lost(index);
        let kept = world.computer_state.players[1].expect("a computer player").explorers;
        assert!(kept.units().is_empty(), "gone over to another");
    }

    /// A dead explorer that a file lists is counted while its body lies, as `Update` 0047b395
    /// asks only whether the id is a unit: none is asked for in its place. In hunt 3002's files
    /// the port asked at once and paid for a Machine Gun at tick 15 where NeoEE did not. Once the
    /// body is gone the look erases it and asks.
    #[test]
    fn a_listed_body_counts_until_it_is_gone() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let fighter = with_an_explorer(&mut world);
        let computers = Computers::new(&world, 1 << 1, &ONE_EACH, ROSTER, Difficulty::Medium);
        let index = world.index_of(fighter).expect("standing");
        world.unit_mut(index).hit_points = 0;
        world.kill_alone_as(index, crate::units::Killed::Dying);
        assert!(world.unit(fighter).is_some_and(|u| !u.alive), "its body lies");
        let mut computer = explorer(&world);
        computer.explorers = Explorers::kept(&[fighter]);
        world.computer_state.players[1] = Some(computer);
        computers.explore(&mut computer, &mut world, 0);
        assert_eq!(asked(&computer), 0, "the body is the land explorer");
        assert_eq!(computer.explorers.units(), &[fighter], "still listed");
        world.unit_mut(index).deleted = true;
        assert!(world.unit(fighter).is_some(), "the port's slot stands");
        computers.explore(&mut computer, &mut world, 30_000);
        assert!(computer.explorers.units().is_empty(), "erased");
        assert_eq!(asked(&computer), 1, "and one asked for");
    }

    /// A request not met in ten minutes (`+0x34`) has its slot closed by the personnel's update
    /// (`Update_0048294d` → `CloseUnfilledSlots` 0048199a), which takes the unit ordered off the
    /// unit manager, and the manager's next look asks again.
    #[test]
    fn an_unmet_request_is_given_up_after_ten_minutes() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &ONE_EACH, ROSTER, Difficulty::Medium);
        let mut computer = explorer(&world);
        computers.explore(&mut computer, &mut world, 0);
        computers.lapse_requests(&mut computer, &mut world, 599_999);
        assert_eq!(asked(&computer), 1, "not yet");
        computers.lapse_requests(&mut computer, &mut world, 600_000);
        assert_eq!(asked(&computer), 0, "taken off the unit manager");
        assert_eq!(world.personnel[1].explore_requests()[0].class, 0, "closed");
        computers.explore(&mut computer, &mut world, 600_000);
        let requests = world.personnel[1].explore_requests();
        assert_eq!((requests.len(), requests[0].until_ms), (1, 1_200_000), "asked again");
    }
}

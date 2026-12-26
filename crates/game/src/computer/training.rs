//! The unit manager's update (`EECPUnitManager::Update_00490ad6`) and its training
//! (`TrainRequest_0049014f`), `notes/computer_players.md` 3.4.
//!
//! Each think, with population room (the cap less the units in training less the population),
//! the manager asks for citizens; it then trains one unit of the epoch's transport if one is
//! asked for, and walks its requests list by list, from epoch 0 to the player's, while room
//! remains: a request whose units all fit and are paid for is trained whole, round robin over
//! its producers; one that does not fit, or cannot all be paid for, trains a single unit.
//! What is trained counts against the room until it is born.

use super::build::{class_epoch, remove, tech_of};
use super::{Computer, Computers, POPULATION_LIMIT, REQUESTS_MAX};
use crate::techs::{EPOCH_COUNT, Tech};
use crate::units::{CITIZEN, FEMALE_CITIZEN, Item};
use crate::world::World;

/// The Dock and the Airport (`dbobjects` 36 and 66), whose presence picks the preferred type.
const DOCK: u16 = 0x24;
const AIRPORT: u16 = 0x42;
/// Citizens asked for at once (`Update_00490ad6`): 10, or 5 on an island map (the map's
/// characteristics, bit 0).
const CITIZENS_ASKED_MAX: i64 = 10;
const ISLAND_CITIZENS_ASKED_MAX: i64 = 5;
/// The Airport search's first wait (`TryPreferredTypeRequests` 0046d0ef): 120 s, and 17 s
/// more for each player slot; then 120 s between searches.
const AIRPORT_SEARCH_MS: u32 = 120_000;
const AIRPORT_SLOT_MS: u32 = 17_000;
/// Producers one request is trained over (port-only bound, as `computer::cancel`'s).
const PRODUCERS_MAX: usize = 4096;

const _: () = assert!(PRODUCERS_MAX <= crate::units::UNIT_COUNT_MAX as usize);
const _: () = assert!(EPOCH_COUNT == 14, "fourteen request lists");

/// The epoch's transport for the sea and air flags (`FUN_0046d327`): from epoch 11 with the
/// air flag, the Chinook; else with the sea flag the epoch's sea transport.
pub(super) fn transport_for(epoch: u8, (sea, air): (bool, bool)) -> Option<u16> {
    let class = match epoch {
        11..=13 if air => Some(0x178),
        _ => sea_transport(epoch).filter(|_| sea),
    };
    assert!(epoch < EPOCH_COUNT || class.is_none(), "an epoch");
    assert!(class.is_none_or(|c| c > 0), "never class 0");
    class
}

/// The epoch's sea transport (`FUN_0046d327(1, 0)`, the sea half of `preferred_transport`).
pub(super) fn sea_transport(epoch: u8) -> Option<u16> {
    let class = match epoch {
        0 | 1 => Some(0x139),
        2 => Some(0x6e),
        3..=6 => Some(0x6f),
        7 | 8 => Some(0x70),
        9..=12 => Some(0x71),
        13 => Some(0x72),
        _ => None,
    };
    assert!(epoch < EPOCH_COUNT || class.is_none(), "an epoch");
    assert!(class.is_none_or(|c| c > 0), "never class 0");
    class
}

/// The epoch's fishing boat (`FUN_0046d209`).
pub(super) fn fishing_boat(epoch: u8) -> u16 {
    let boat = match epoch {
        0..=2 => 0x6c,
        3..=8 => 0x6d,
        _ => 0xd3,
    };
    assert!(epoch < EPOCH_COUNT, "an epoch");
    assert!(boat != CITIZEN, "a boat");
    boat
}

/// Whether `player` can pay for `count` of `tech` at `producer` (slot 32, 00431502 →
/// `CheckCanAfford` 00557115): an epoch always; otherwise each resource's price, with the
/// player's cuts and through the cost hook, times `count`, is within the stockpile
/// ([`World::affords`]). The unit manager's update asks it with the request's own class for a
/// producer (00490ad6), which no tech lists, so at the record's costs: `None` here.
pub(super) fn affordable(
    world: &World<'_>,
    player: u8,
    (tech, producer): (&Tech, Option<u16>),
    count: u32,
) -> bool {
    if (0..i32::from(EPOCH_COUNT)).contains(&tech.id) {
        return true;
    }
    let paid = world.affords(player, (tech, producer), count);
    assert!(count > 0, "a count to pay for");
    assert!(player != 0, "the world pays for nothing");
    paid
}

impl Computers<'_> {
    /// The epoch's transport the unit manager trains first (`TryPreferredTypeRequests`
    /// 0046d0ef → `FUN_0046d327`), by the unit manager's records of Docks and Airports
    /// (`FUN_0048f885`): with a Dock, the sea transport, and from epoch 11 with an Airport too,
    /// the Chinook; with an Airport alone, the Chinook. With neither, once the Airport's epoch
    /// is reached and the search's timer (`+0x70`) is 0 or strictly passed, an Airport site is
    /// looked for (`FindBuildingSite(0x42)` 00467b1e) and the timer set: the player's slot times
    /// 17 s past 120 s on the first time, 120 s after; a site found picks the Chinook, none (or
    /// no search) the sea transport. `RequestUnits` (0048fb70) asks it too, on an island map.
    pub(super) fn preferred_transport(
        &self,
        computer: &mut Computer,
        world: &World<'_>,
    ) -> Option<u16> {
        let player = computer.player;
        let epoch = world.player(player).map_or(0, |p| p.epoch).min(EPOCH_COUNT - 1);
        let dock = world.record_size(player, DOCK) > 0;
        let mut air = world.record_size(player, AIRPORT) > 0;
        let mut sea = dock;
        if !dock && !air {
            let now = world.now_milliseconds();
            let open = tech_of(world, AIRPORT).is_some_and(|t| t.epoch <= epoch);
            if open && (computer.airport_ms == 0 || computer.airport_ms < now) {
                // `FindBuildingSite(0x42)`'s Airport case (`computer::air_sites`).
                air = self.airport_site(computer, world).is_some();
                let wait = if computer.airport_ms == 0 {
                    u32::from(player) * AIRPORT_SLOT_MS + AIRPORT_SEARCH_MS
                } else {
                    AIRPORT_SEARCH_MS
                };
                computer.airport_ms = now.wrapping_add(wait);
            }
            sea = !air;
        }
        assert!(sea || air, "a transport by sea or by air");
        assert!(!dock || sea, "a Dock's sea transport");
        transport_for(epoch, (sea, air))
    }

    /// Whether `class` is a Citizen (0x20, or the roster's) or a Female Citizen (0x1e0).
    fn citizen_class(&self, class: u16) -> bool {
        let citizen = class == CITIZEN || class == FEMALE_CITIZEN || class == self.roster.citizen;
        assert!(!citizen || class != self.roster.town_center, "never the town center");
        assert!(self.roster.citizen != self.roster.town_center, "two classes");
        citizen
    }

    /// The citizens the unit manager counts (`FUN_0048f819`): the sizes of its records of
    /// Citizens, Female Citizens and the epoch's fishing boat.
    pub(super) fn citizens_and_boats(&self, world: &World<'_>, player: u8, epoch: u8) -> u32 {
        // The sizes of the unit manager's records (`computer::records`), held units counted.
        let boat = fishing_boat(epoch);
        let roster = self.roster.citizen;
        let other = (roster != CITIZEN && roster != FEMALE_CITIZEN).then_some(roster);
        let classes = other.into_iter().chain([CITIZEN, FEMALE_CITIZEN, boat]);
        let count: u32 = classes.map(|class| world.record_size(player, class)).sum();
        assert!(count <= crate::units::UNIT_COUNT_MAX, "units of the table");
        assert!(player != 0, "the world has no citizens");
        count
    }

    /// The population cap the unit manager trains against (slot 31, the computer player's
    /// target), or the economy's stand-in in a game without a limit **[port]**.
    pub(super) fn training_cap(world: &World<'_>, player: u8) -> i64 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "75")]
        let stand_in = POPULATION_LIMIT as u32;
        let cap = world.population_cap(player).unwrap_or(stand_in);
        assert!(stand_in > 0, "a stand-in with room");
        assert!(player != 0, "the world trains nothing");
        i64::from(cap)
    }

    /// The unit manager's update (`Update_00490ad6`), each think from the civilization manager.
    pub(super) fn unit_manager(&self, computer: &mut Computer, world: &mut World<'_>) {
        let player = computer.player;
        super::demand::settle(computer, world);
        let epoch = world.player(player).map_or(0, |p| p.epoch).min(EPOCH_COUNT - 1);
        let preferred = self.preferred_transport(computer, world);
        // `CountPopulation(1, 0)` (00556e11): the units made this tick that wait for its end (the
        // vector at `+0x18`) count too.
        let used = i64::from(world.count_population(player, true, false));
        let mut room = Self::training_cap(world, player) - i64::from(computer.in_training) - used;
        let citizen = |class: u16| self.citizen_class(class);
        let live = usize::from(computer.request_count);
        let asked = computer.requests[..live].iter().any(|r| !r.building && citizen(r.class));
        let making = self.citizens_in_production(world, player);
        if room > 0 && Self::on(computer, 3) && !asked && !making {
            let have = i64::from(self.citizens_and_boats(world, player, epoch));
            let wanted = i64::from(self.wanted_citizens(world, player)) - have;
            if wanted > 0 {
                let most =
                    if self.island_map() { ISLAND_CITIZENS_ASKED_MAX } else { CITIZENS_ASKED_MAX };
                let count = u8::try_from(wanted.min(most)).expect("at most 10");
                self.request_units(computer, world, (self.roster.citizen, count));
            }
        }
        if let Some(preferred) = preferred {
            Self::train_preferred(computer, world, preferred);
        }
        if room < 1 {
            return;
        }
        for list in 0..=epoch {
            if room < 1 {
                break;
            }
            self.train_list(computer, world, (list, asked), &mut room);
        }
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        assert!(epoch < EPOCH_COUNT, "an epoch");
    }

    /// Whether a Citizen or a Female Citizen is in production or waiting at a producer in its
    /// record (`FUN_0048ea2e`, asked for 0x20 and then 0x1e0 at 00490b83). Nothing asks whether
    /// the producer lives: a Town Center's body that a load registered, given citizens it never
    /// makes ([`Self::train_request`]), keeps the unit manager from asking for more.
    fn citizens_in_production(&self, world: &World<'_>, player: u8) -> bool {
        let roster = self.roster.citizen;
        let mut classes = [CITIZEN, FEMALE_CITIZEN, roster].into_iter();
        assert!(self.citizen_class(roster), "a citizen");
        assert!(player != 0, "the world trains nothing");
        classes.any(|class| super::island::in_production(world, player, class))
    }

    /// The citizens wanted (`GetWantedCitizenCount` 0048eddb): attribute 3's third times the
    /// cap, the product stored as `f32` and the stored value rounded to nearest, ties to even.
    pub(super) fn wanted_citizens(&self, world: &World<'_>, player: u8) -> u32 {
        #[allow(clippy::cast_precision_loss, reason = "a population")]
        let cap = world.population_cap(player).map_or(POPULATION_LIMIT, |c| c as f32);
        assert!(cap.is_finite() && cap >= 0.0, "a population to plan against");
        let wanted = crate::scalar::round_ties_even(self.attributes[3].third * cap).max(0);
        let wanted = u32::try_from(wanted).unwrap_or(0);
        assert!(player != 0, "the world wants no citizens");
        wanted
    }

    /// The first pass: the first request of the preferred type, in list order, that one unit
    /// of can be paid for trains one, whatever the room.
    fn train_preferred(computer: &mut Computer, world: &mut World<'_>, preferred: u16) {
        let player = computer.player;
        for list in 0..EPOCH_COUNT {
            for at in 0..usize::from(computer.request_count) {
                let request = computer.requests[at];
                let listed = !request.building && class_epoch(world, request.class) == Some(list);
                if !listed || request.class != preferred {
                    continue;
                }
                let Some(tech) = tech_of(world, request.class).copied() else { continue };
                if !affordable(world, player, (&tech, None), 1) {
                    continue;
                }
                if let Some(trained) =
                    Self::train_request(computer, world, (request.class, 1), request.spot)
                {
                    computer.requests[at].count =
                        request.count.saturating_sub(u16::try_from(trained).unwrap_or(u16::MAX));
                    if computer.requests[at].count == 0 {
                        remove(computer, at);
                    }
                    return;
                }
            }
        }
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        assert!(preferred > 0, "a class");
    }

    /// The second pass over one epoch's list while room remains (`Update_00490ad6`). `asked`
    /// is whether citizens were asked for when the update began.
    fn train_list(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (list, asked): (u8, bool),
        room: &mut i64,
    ) {
        let player = computer.player;
        let mut at = 0usize;
        // Each pass either moves on or removes a request, so the list bounds it.
        for _ in 0..2 * REQUESTS_MAX {
            if at >= usize::from(computer.request_count) || *room < 1 {
                break;
            }
            let request = computer.requests[at];
            if request.building || class_epoch(world, request.class) != Some(list) {
                at += 1;
                continue;
            }
            let Some(tech) = tech_of(world, request.class).copied() else {
                at += 1;
                continue;
            };
            // An obsolete unit's request, or one trained out, is erased (node slot 2).
            if world.tech_obsolete(player, tech.id) || request.count == 0 {
                remove(computer, at);
                continue;
            }
            let each = i64::from(world.kind(player, request.class).population);
            let count = u32::from(request.count);
            let fits = *room >= i64::from(count) * each;
            if fits && affordable(world, player, (&tech, None), count) {
                let Some(trained) =
                    Self::train_request(computer, world, (request.class, count), request.spot)
                else {
                    at += 1;
                    continue;
                };
                *room -= each * i64::from(trained);
                computer.requests[at].count =
                    request.count.saturating_sub(u16::try_from(trained).unwrap_or(u16::MAX));
                assert_eq!(computer.requests[at].count, 0, "a whole request trains");
                remove(computer, at);
                continue;
            }
            // Short of room by more than one unit's population, or able to pay for one only.
            let one = if fits { true } else { each < *room };
            let military = !self.citizen_class(request.class);
            let starved = fits && military && asked && self.starved(world, player);
            if one && !starved && affordable(world, player, (&tech, None), 1) {
                if let Some(trained) =
                    Self::train_request(computer, world, (request.class, 1), request.spot)
                {
                    *room -= each * i64::from(trained);
                    computer.requests[at].count =
                        request.count.saturating_sub(u16::try_from(trained).unwrap_or(u16::MAX));
                }
            }
            at += 1;
        }
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        assert!(list < EPOCH_COUNT, "one of the fourteen lists");
    }

    /// Whether the citizens are fewer than the rest of the population (`Update_00490ad6`:
    /// `FUN_0048f819` against `CountPopulation(0, 0)` less it, unsigned), which with citizens
    /// asked for holds back a soldier that cannot be paid for whole.
    fn starved(&self, world: &World<'_>, player: u8) -> bool {
        let epoch = world.player(player).map_or(0, |p| p.epoch).min(EPOCH_COUNT - 1);
        let citizens = self.citizens_and_boats(world, player, epoch);
        // Unsigned (`jbe` at 00490eee): with a population below the citizens it is so.
        let population = world.population_added(player);
        let population = u32::from_ne_bytes(population.to_ne_bytes());
        let starved = citizens < population.wrapping_sub(citizens);
        assert!(citizens <= crate::units::UNIT_COUNT_MAX, "units of the table");
        assert!(player != 0, "the world has no population");
        starved
    }

    /// `TrainRequest` (0049014f): the player's finished producers of the class, those of the
    /// request's town or area, else of the area holding the most of them (the first by area id
    /// on a tie); sorted by the items waiting in their queues, fewest first; `count` units
    /// started round robin over them (`StartTrainingOrResearch` 005e8908, its answer not
    /// asked). The units count as in training. `None` with no producer. `town` is the request's
    /// town by id, each producer's being the one it stands in or nearest (`FindUnitTown`
    /// 005ecb95); `region` its area, looked at with no town; 0 for none.
    pub(super) fn train_request(
        computer: &mut Computer,
        world: &mut World<'_>,
        (class, count): (u16, u32),
        (town, region): (u16, u16),
    ) -> Option<u32> {
        let player = computer.player;
        let tech = tech_of(world, class).copied()?;
        #[allow(clippy::large_stack_arrays, reason = "a bounded list, no allocation")]
        let mut producers = [(0u32, 0u16, 0u16); PRODUCERS_MAX];
        let mut found = 0usize;
        let classes = tech.producers[..usize::from(tech.producer_count)].iter();
        for producer in classes.filter_map(|p| u16::try_from(*p).ok()) {
            // The producer's class must be a building's or a carrier's (class slot 0x48).
            let kind = world.rules.classes.get(usize::from(producer));
            if !kind.is_some_and(crate::units::may_train) {
                continue;
            }
            // The class's record, in its order: buildings nearest the base first
            // (`computer::records`), those finished (`+0x340`) taken.
            for unit in world.record(player, producer).filter_map(|id| world.unit(id)) {
                if !unit.foundation {
                    let area = world.area_at(world.anchor(unit));
                    let entry = (unit.id, area, still_waiting(unit));
                    crate::room::push("producers of a class", &mut producers, &mut found, entry);
                }
            }
        }
        #[allow(clippy::large_stack_arrays, reason = "a bounded list, no allocation")]
        let mut chosen = [(0u32, 0u16); PRODUCERS_MAX];
        let mut taken = 0usize;
        if town != 0 {
            for (id, _, waiting) in &producers[..found] {
                let tile = world.anchor(world.unit(*id).expect("a producer just found"));
                if super::towns::unit_town_id(world, player, tile) == u32::from(town) {
                    chosen[taken] = (*id, *waiting);
                    taken += 1;
                }
            }
        }
        if taken == 0 {
            let there =
                town == 0 && region != 0 && producers[..found].iter().any(|p| p.1 == region);
            let area = if there { region } else { most_held_area(&producers[..found])? };
            for (id, _, waiting) in producers[..found].iter().filter(|p| p.1 == area) {
                chosen[taken] = (*id, *waiting);
                taken += 1;
            }
        }
        crate::stl_sort::sort(&mut chosen[..taken], &|a, b| a.1 < b.1);
        // A limited unit (a hero, class kind 27) is refused by every producer: the start asks
        // the computer's own count of them (slot 20, `GetLimitedUnitCount` 0043074c over the
        // unit manager's `GatherUnits` 0048f18f, both flags), which adds the count of every
        // request in its lists, this one still among them, to those alive and in production.
        // A scenario's game has no limit.
        let limited = world.kind(player, class).unit_kind == crate::units::LIMITED_UNIT_KIND
            && !world.scenario_game();
        for started in 0..count {
            let (id, _) = chosen[usize::try_from(started).expect("small") % taken];
            // A body left in its record (`computer::records`) is paid for and queued at as
            // the living are (`World::train_at`).
            let index = world.index_of(id).expect("a producer just found");
            if !limited && world.units()[crate::map::index(index)].alive {
                world.order_train(player, id, class);
            } else if !limited {
                world.train_at(player, index, class);
            }
        }
        let trained = i32::try_from(count).expect("a request's count");
        computer.in_training = computer.in_training.saturating_add(trained);
        assert!(taken > 0, "a producer");
        assert!(taken <= found, "of those found");
        Some(count)
    }
}

/// The items `unit` holds that have not started, the key the producers are sorted by (0049290c:
/// the size of the queue `+0x48`): an item leaves that queue as it starts
/// (`StartNextProduction` 005efc57..005efc72), not before, so one just asked for at an idle
/// building still waits. The port's queue keeps the item under way in front.
fn still_waiting(unit: &crate::units::Unit) -> u16 {
    let started = u16::from(unit.production_milliseconds != 0 && unit.queue_length > 0);
    let waiting = unit.queue_length - started;
    assert!(waiting <= unit.queue_length, "of those held");
    assert!(usize::from(waiting) <= crate::units::QUEUE_MAX, "a bounded queue");
    waiting
}

/// The area holding the most of `producers` (id, area, waiting), the first by area id on a
/// tie; area 0 (none) is not counted. `None` when none has an area.
fn most_held_area(producers: &[(u32, u16, u16)]) -> Option<u16> {
    let mut best: Option<(u16, usize)> = None;
    for (_, area, _) in producers.iter().filter(|p| p.1 != 0) {
        let held = producers.iter().filter(|p| p.1 == *area).count();
        let better = best.is_none_or(|(a, h)| held > h || (held == h && *area < a));
        if better {
            best = Some((*area, held));
        }
    }
    assert!(producers.len() <= PRODUCERS_MAX, "bounded");
    assert!(best.is_none_or(|(a, h)| a != 0 && h > 0), "an area held");
    best.map(|(area, _)| area)
}

impl World<'_> {
    /// A finished producer of a computer player's is lost (`RequeueDeadUnit` 00490866): each
    /// unit in its queue, waiting first and then the one in production, is asked for again,
    /// one at a time, and leaves the units in training, with no floor. An epoch in production
    /// lost ends the advance and marks the epoch to be timed again (`+0x78` cleared, `+0x79`
    /// set), its time now (`SetNextEpochAdvanceTime(now, 1)`, no draw); one waiting is lost with
    /// the advance still standing. The units asked again carry the building's town
    /// (`FindUnitTown` 005ecb95) and its tile's area. Called before the queue is cleared.
    pub(crate) fn note_lost_producer(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        if self.computer_state.players[usize::from(unit.owner)].is_none()
            || !crate::units::is_building(self.class_of(&unit))
            || unit.foundation
            || unit.queue_length == 0
        {
            return;
        }
        self.ask_queue_again(unit);
    }

    /// [`World::note_lost_producer`] for a producer with something in its queue, apart from it:
    /// every loss asks that one, and only this holds a copy of the player's state.
    #[inline(never)]
    fn ask_queue_again(&mut self, unit: crate::units::Unit) {
        let held = self.computer_state.players[usize::from(unit.owner)];
        let mut computer = held.expect("a computer player's");
        // The kit the computer players lent (`computer::kill_answer`) tells an island map.
        let kit = self.answer_kit;
        let computers = kit.as_ref().map(|kit| {
            let mut computers = kit.computers();
            computers.load_player(self, unit.owner);
            computers
        });
        let length = usize::from(unit.queue_length);
        let started = usize::from(unit.production_milliseconds > 0);
        let mut items = [Item::Empty; crate::units::QUEUE_MAX];
        items[..length].copy_from_slice(self.queue(&unit));
        // Waiting first (from the second item once one is in production), then the one in
        // production.
        let town = super::towns::unit_town_id(self, unit.owner, self.anchor(&unit));
        let place = (super::build::town_word(town), self.area_at(self.anchor(&unit)));
        let order = (started..length).chain(0..started);
        for item in order.map(|at| items[at]) {
            if let Item::Unit(class) = item {
                let before = usize::from(computer.request_count);
                Computers::request_units_of(&mut computer, self, (class, 1), computers.as_ref());
                super::build::keep_place(&mut computer, (before, class), place);
                computer.in_training -= 1;
            }
        }
        if let (1, Item::Research(at)) = (started, items[0]) {
            if self.rules.techs[usize::from(at)].is_epoch() {
                (computer.advancing, computer.retime) = (false, true);
                computer.epoch_ms = self.loss_milliseconds();
            }
        }
        assert!(length <= crate::units::QUEUE_MAX, "a bounded queue");
        assert!(computer.player == unit.owner, "its own slot");
        self.computer_state.players[usize::from(unit.owner)] = Some(computer);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::{
        ATTRIBUTE_COUNT, Attribute, Computer, Computers, Difficulty, Request, Roster,
    };
    use super::{fishing_boat, most_held_area};
    use crate::units::Item;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// A citizen (2) of population 1 trained at town centers (4), which are buildings, for 10
    /// food, filed in the first epoch's list; three players, the world included.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        fixture.classes[2].population = 1;
        fixture.classes[4].unit_class = 2;
        // In epoch 1's list (tech ids 1000 to 1999), which a player in epoch 0 walks.
        fixture.techs[0].id = 1000;
        fixture.classes[2].tech_id = 1000;
        fixture
    }

    fn roster() -> Roster {
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] }
    }

    /// Runs `think` passes of the unit manager for player 1 and returns its state and the two
    /// town centers' queue lengths.
    fn run(
        computers: &Computers<'_>,
        world: &mut crate::world::World<'_>,
        passes: u32,
    ) -> Computer {
        let mut computer = computers.computer(world, 1);
        for _ in 0..passes {
            computers.unit_manager(&mut computer, world);
        }
        computers.put(world, computer);
        computer
    }

    /// A unit made this tick takes the unit manager's room (`CountPopulation(1, 0)`) but not a
    /// side in whether the citizens are fewer than the rest (`CountPopulation(0, 0)`): a citizen
    /// and a soldier stand even until the tick's end adds the second soldier.
    #[test]
    fn units_made_this_tick_do_not_starve_the_citizens() {
        let mut fixture = fixture();
        fixture.classes[1].population = 1;
        let mut world = fixture.world(3);
        world.set_population_limit(100);
        world.spawn(1, 2, 12.5, 16.5, None).unwrap();
        world.spawn(1, 1, 12.5, 14.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
        computers.start(&mut world); // the records the citizens are counted from
        world.added.ticking = true;
        world.spawn(1, 1, 14.5, 14.5, None).unwrap();
        assert_eq!(world.count_population(1, true, false), 3, "the room counts it");
        assert!(!computers.starved(&world, 1), "one citizen, one soldier added");
        world.add_pending_units();
        world.added.ticking = false;
        assert!(computers.starved(&world, 1), "one citizen, two soldiers");
    }

    /// A Town Center lost (`RequeueDeadUnit` 00490866) with the epoch in production ends the
    /// advance and times the epoch anew from now; with the epoch only waiting behind a citizen,
    /// the advance stands and the citizen is asked for again.
    #[test]
    fn an_epoch_lost_in_production_ends_the_advance() {
        for started in [true, false] {
            let mut fixture = fixture();
            fixture.techs.insert(0, crate::techs::Tech { id: 1, ..Default::default() });
            let mut world = fixture.world(3);
            let hall = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
            world.spawn(1, 4, 20.5, 8.5, None).unwrap();
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let computers =
                Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
            computers.start(&mut world);
            let mut computer = computers.computer(&world, 1);
            (computer.advancing, computer.epoch_ms) = (true, 77);
            world.computer_state.players[1] = Some(computer);
            let index = world.index_of(hall).unwrap();
            let epoch_at = usize::from(!started);
            world.queue_insert(index, 0, Item::Unit(2));
            world.queue_insert(index, epoch_at, Item::Research(0));
            world.unit_mut(index).production_milliseconds = 1;
            world.note_lost_producer(index);
            let after = world.computer_state.players[1].unwrap();
            assert_eq!((after.advancing, after.retime), (!started, started), "{started}");
            let due = if started { world.now_milliseconds() } else { 77 };
            assert_eq!(after.epoch_ms, due, "timed from now only when it was being made");
            assert_eq!(after.requests[0].count, 1, "the citizen asked for again");
        }
    }

    /// The population room (`Update_00490ad6`): with a cap of 10 and twenty citizens asked
    /// for, which do not fit, one is trained a pass while a unit's population is under the
    /// room, so nine are trained in all, however many passes run; the units in training hold
    /// the room until born. A request of five that fits is trained whole in one pass, round
    /// robin over two town centers, the shorter queue first. A unit born takes one off the
    /// units in training; a town center lost with units queued asks for them again and takes
    /// them off. The same twice, words and all.
    #[test]
    fn computer_players_train_within_their_population_room() {
        let attributes = [Attribute { first: 0, second: 0, third: 0.45 }; ATTRIBUTE_COUNT];
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = fixture();
            let mut world = fixture.world(5);
            world.set_population_limit(20);
            // The first think works the target out, without which there is no room (004311b9).
            world.set_population_target(1, Some(10));
            let first = world.spawn(1, 4, 12.5, 16.5, None).unwrap();
            world.set_stockpile(1, [0, 0, 10_000, 0, 0, 0, 0]);
            let computers =
                Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
            assert_eq!(world.population_cap(1), Some(10), "20 shared by two players");
            let mut computer = computers.computer(&world, 1);
            let asked = Request { class: 2, count: 20, building: false, spot: (0, 0), list: 0 };
            super::super::economy::push(&mut computer, asked);
            computers.put(&mut world, computer);
            let computer = run(&computers, &mut world, 30);
            let queued = world.unit(first).unwrap().queue_length;
            assert_eq!(queued, 9, "one a pass until a unit's population is the room");
            assert_eq!(computer.in_training, 9, "nine in training");
            assert_eq!(computer.requests[0].count, 11, "eleven still asked for");
            // A second town center, the first's queue emptied before it stands so that it
            // takes over nothing (`computer::records`); the request emptied and five asked
            // for, which fit.
            world.queue_clear(world.index_of(first).unwrap());
            let second = world.spawn(1, 4, 20.5, 16.5, None).unwrap();
            let mut computer = computers.computer(&world, 1);
            computer.requests[0].count = 0;
            computer.in_training = 0;
            computers.put(&mut world, computer);
            for _ in 0..2 {
                world.order_train(1, first, 2);
            }
            let mut computer = run(&computers, &mut world, 1);
            assert_eq!(computer.request_count, 0, "the emptied request is erased");
            computer.requests[0] =
                Request { class: 2, count: 5, building: false, spot: (0, 0), list: 0 };
            computer.request_count = 1;
            computers.put(&mut world, computer);
            let computer = run(&computers, &mut world, 1);
            let lengths =
                (world.unit(first).unwrap().queue_length, world.unit(second).unwrap().queue_length);
            assert_eq!(lengths, (4, 3), "the idle center first, then turn about");
            assert_eq!((computer.request_count, computer.in_training), (0, 5), "trained whole");
            world.spawn(1, 2, 16.5, 12.5, None).unwrap();
            assert_eq!(computers.computer(&world, 1).in_training, 4, "one born");
            world.remove(world.index_of(second).unwrap());
            let computer = computers.computer(&world, 1);
            assert_eq!(computer.in_training, 1, "three lost with the center");
            assert_eq!(
                computer.requests[0],
                Request {
                    class: 2,
                    count: 3,
                    building: false,
                    spot: (0, world.area_at((20, 16))),
                    list: 0
                }
            );
            assert!(world.queue(world.unit(first).unwrap()).iter().all(|i| *i == Item::Unit(2)));
            runs.push((computer.words(), world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// `TryPreferredTypeRequests` (0046d0ef) reads the unit manager's records: a Dock
    /// standing gives the sea transport; lost, its record is empty and counts as none, so with
    /// the Airport's epoch reached the Airport site search runs and arms its timer 120 s past
    /// the player's slot times 17 s; before the timer passes nothing is searched, and after, a
    /// search re-arms it 120 s on. No site found (the fixture has no runway) leaves the sea
    /// transport. On an island map a request's producers queued first ask for it too
    /// (`RequestUnits` 0048fb70), so the search runs from there; on another map it does not.
    #[test]
    fn the_transport_follows_the_records_and_the_airport_search() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        fixture.classes.resize(0x140, crate::classes::Class::default());
        let building = crate::classes::Class {
            present: true,
            unit_class: 2,
            tile_size: 2,
            hit_points: 100,
            ..fixture.classes[4]
        };
        fixture.classes[usize::from(super::DOCK)] =
            crate::classes::Class { tech_id: 2023, ..building };
        fixture.classes[usize::from(super::AIRPORT)] =
            crate::classes::Class { tech_id: 2066, ..building };
        let tech = |id: i32, object: u16| crate::techs::Tech {
            id,
            object: i32::from(object),
            producers: [2, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        };
        fixture.techs.push(tech(2023, super::DOCK));
        fixture.techs.push(tech(2066, super::AIRPORT));
        fixture.techs.sort_by_key(|t| t.id);
        let mut world = fixture.world(5);
        let dock = world.spawn(1, super::DOCK, 8.5, 8.5, None).unwrap();
        let mut computers =
            Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        assert_eq!(computers.preferred_transport(&mut computer, &world), Some(0x139), "a Dock");
        assert_eq!(computer.airport_ms, 0, "no search with a Dock");
        world.remove(world.index_of(dock).unwrap());
        assert!(world.record_made(1, super::DOCK), "the record stays, empty");
        assert_eq!(computers.preferred_transport(&mut computer, &world), Some(0x139), "no site");
        assert_eq!(computer.airport_ms, 137_000, "the first search: slot 1, 17 s past 120 s");
        computer.airport_ms = 5;
        computers.preferred_transport(&mut computer, &world);
        assert_eq!(computer.airport_ms, 5, "not yet passed: no search");
        for _ in 0..4 {
            world.step();
        }
        let now = world.now_milliseconds();
        assert!(now > 5, "time passed");
        computers.preferred_transport(&mut computer, &world);
        assert_eq!(computer.airport_ms, now + 120_000, "searched again, 120 s on");
        // A request whose producer (the town center, 4, for the citizen) has no unit: on an
        // island map the producer's queueing asks for the transport, and the search runs.
        computer.airport_ms = 1;
        assert!(Computers::request_units_of(&mut computer, &world, (2, 1), Some(&computers)));
        assert_eq!(computer.airport_ms, 1, "not an island map");
        computers.set_map_characteristics(1);
        computer.request_count = 0;
        assert!(Computers::request_units_of(&mut computer, &world, (2, 1), Some(&computers)));
        assert_eq!(computer.airport_ms, now + 120_000, "an island map's ask searches");
    }

    /// Producers are taken by what still waits in their queues (0049290c, the size of `+0x48`,
    /// which an item leaves as it starts, 005efc72): a second unit asked for in the same think
    /// goes to the other town center, since the first's has not started; once it has, the two
    /// queues' waiting items are 0 and 1, and the third goes to the first again.
    #[test]
    fn a_unit_not_yet_started_still_waits_in_its_queue() {
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.set_population_limit(100);
        world.set_stockpile(1, [0, 0, 10_000, 0, 0, 0, 0]);
        let halls = [(12.5, 16.5), (20.5, 16.5)]
            .map(|(x, y): (f32, f32)| world.spawn(1, 4, x, y, None).unwrap());
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        let lengths =
            |world: &crate::world::World<'_>| halls.map(|id| world.unit(id).unwrap().queue_length);
        for _ in 0..2 {
            let trained = Computers::train_request(&mut computer, &mut world, (2, 1), (0, 0));
            assert_eq!(trained, Some(1), "trained");
        }
        assert_eq!(lengths(&world), [1, 1], "one each");
        let started = world.index_of(halls[1]).unwrap();
        world.unit_mut(started).production_milliseconds = 500;
        let _ = Computers::train_request(&mut computer, &mut world, (2, 1), (0, 0));
        assert_eq!(lengths(&world), [1, 2], "the one whose item is under way");
    }

    /// A citizen waiting at a Town Center's body, which its record holds again after a load or a
    /// switch-on, is in production to the unit manager (0048ea2e walks the record and asks for no
    /// life), so no more are asked for, though none will come. With the body's queue empty they
    /// are.
    #[test]
    fn a_citizen_waiting_at_a_body_is_in_production() {
        let attributes = [Attribute { first: 0, second: 0, third: 0.45 }; ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.set_population_limit(20);
        world.set_population_target(1, Some(10));
        world.spawn(1, 4, 12.5, 16.5, None).unwrap();
        let body = world.spawn(1, 4, 20.5, 16.5, None).unwrap();
        let computers = Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
        computers.start(&mut world);
        let index = world.index_of(body).unwrap();
        world.remove_as(index, crate::units::Killed::Gone);
        world.set_computer_active(1, false);
        world.set_computer_active(1, true);
        assert_eq!(world.record_size(1, 4), 2, "registered again, dead");
        world.set_stockpile(1, [0, 0, 10, 0, 0, 0, 0]);
        world.train_at(1, index, 2);
        assert_eq!(world.unit(body).unwrap().queue_length, 1, "paid for, never made");
        // With nothing to pay with, what is asked for stays asked for.
        world.set_stockpile(1, [0; 7]);
        let mut computer = computers.computer(&world, 1);
        // The plan's citizens (0042f912), without which none are asked for.
        computer.activities = 1 << 3;
        computers.put(&mut world, computer);
        let computer = run(&computers, &mut world, 1);
        assert_eq!(computer.request_count, 0, "one in production is enough");
        world.queue_clear(index);
        let computer = run(&computers, &mut world, 1);
        assert!(computer.request_count > 0, "asked for with none in production");
        assert_eq!(computer.requests[0].class, 2, "citizens");
    }

    /// The area with the most producers wins, the lower id on a tie, and area 0 never.
    #[test]
    fn the_most_held_area_picks_producers() {
        assert_eq!(most_held_area(&[]), None);
        assert_eq!(most_held_area(&[(1, 0, 0), (2, 0, 3)]), None);
        assert_eq!(most_held_area(&[(1, 5, 0), (2, 3, 0), (3, 5, 2)]), Some(5));
        assert_eq!(most_held_area(&[(1, 5, 0), (2, 3, 0)]), Some(3));
    }

    /// The fishing boat follows the epoch as `FUN_0046d209` switches it.
    #[test]
    fn the_fishing_boat_follows_the_epoch() {
        assert_eq!(fishing_boat(0), 0x6c);
        assert_eq!(fishing_boat(2), 0x6c);
        assert_eq!(fishing_boat(3), 0x6d);
        assert_eq!(fishing_boat(8), 0x6d);
        assert_eq!(fishing_boat(9), 0xd3);
        assert_eq!(fishing_boat(13), 0xd3);
    }

    /// A limited unit (a hero) asked for is never queued: the start counts the request itself
    /// (`GetLimitedUnitCount` 0043074c), so every producer refuses, and the request is taken
    /// for trained all the same (`TrainRequest` 0049014f asks no answer).
    #[test]
    fn a_computer_player_never_trains_a_limited_unit() {
        let attributes = [Attribute { first: 0, second: 0, third: 0.45 }; ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        fixture.classes[2].unit_kind = crate::units::LIMITED_UNIT_KIND;
        let mut world = fixture.world(5);
        world.set_population_limit(20);
        world.set_population_target(1, Some(10));
        let town = world.spawn(1, 4, 12.5, 16.5, None).unwrap();
        world.set_stockpile(1, [0, 0, 10_000, 0, 0, 0, 0]);
        let computers = Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let asked = Request { class: 2, count: 1, building: false, spot: (0, 0), list: 0 };
        super::super::economy::push(&mut computer, asked);
        computers.put(&mut world, computer);
        let computer = run(&computers, &mut world, 1);
        assert_eq!(world.unit(town).unwrap().queue_length, 0, "refused");
        assert_eq!((computer.request_count, computer.in_training), (0, 1), "taken for trained");
        assert_eq!(world.player(1).unwrap().stockpile[2], 10_000, "nothing paid");
    }

    /// The unit manager pays the player's own price (`CanAfford` 00556faa through `GetCost`
    /// 005be8b4): with the class's cost cut at a half, a citizen of 10 food is trained with 5 in
    /// stock and not with 4; without the cut 5 is too little.
    #[test]
    fn the_price_asked_takes_the_players_cut() {
        for (cut, food, trained) in [(0.5, 5, true), (0.5, 4, false), (0.0, 5, false)] {
            let attributes = [Attribute { first: 0, second: 0, third: 0.45 }; ATTRIBUTE_COUNT];
            let mut fixture = fixture();
            fixture.classes[2].cost_cut = cut;
            let mut world = fixture.world(5);
            let town = world.spawn(1, 4, 12.5, 16.5, None).unwrap();
            world.set_stockpile(1, [0, 0, food, 0, 0, 0, 0]);
            let computers =
                Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
            computers.start(&mut world);
            let mut computer = computers.computer(&world, 1);
            let asked = Request { class: 2, count: 1, building: false, spot: (0, 0), list: 0 };
            super::super::economy::push(&mut computer, asked);
            computers.put(&mut world, computer);
            run(&computers, &mut world, 1);
            let queued = world.unit(town).unwrap().queue_length == 1;
            assert_eq!(queued, trained, "a cut of {cut} with {food} food");
        }
    }

    /// A computer player asks for the price it pays, not the record's (slot 32 00431502,
    /// slot 21 004302e9, `CanAfford` 00556faa, `GetCost` 005be8b4): with a fifth cut off,
    /// five of a class costing 100 food are within 400 and not within 399, and one within 80,
    /// trained or built; with no cut, 100 are needed. Wall lines ask the same.
    #[test]
    fn a_computer_player_asks_for_the_cut_price() {
        let attributes = [Attribute { first: 0, second: 0, third: 0.45 }; ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        fixture.techs[0].costs = [0, 0, 100, 0, 0, 0, 0];
        let tech = fixture.techs[0];
        let mut world = fixture.world(5);
        world.stats_mut(1, 2).cost_cut = 0.2;
        let computers = Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
        let mut asks = |player: u8, food: i32, count: u32| {
            world.set_stockpile(player, [0, 0, food, 0, 0, 0, 0]);
            let line = usize::try_from(count).unwrap();
            let walls = computers.affordable(&world, player, 2, line);
            assert_eq!(
                super::affordable(&world, player, (&tech, None), count),
                walls,
                "the same price"
            );
            assert!(count != 1 || Computers::can_build(&world, player, 2) == walls, "as built");
            walls
        };
        assert_eq!([asks(1, 399, 5), asks(1, 400, 5)], [false, true], "five at 80");
        assert_eq!([asks(1, 79, 1), asks(1, 80, 1)], [false, true], "one at 80");
        assert_eq!([asks(2, 99, 1), asks(2, 100, 1)], [false, true], "no cut, in full");
    }

    /// `TrainRequest` (0049014f) at a town: the producer whose own town has the request's id
    /// trains, whatever the area holding the most; an id of no town falls back to that area,
    /// shortest queue first. A lost producer's units are asked for again at its town.
    #[test]
    fn a_request_is_trained_at_its_town() {
        let mut fixture = Fixture::sized(64);
        fixture.players = 3;
        (fixture.classes[2].population, fixture.classes[4].unit_class) = (1, 2);
        (fixture.techs[0].id, fixture.classes[2].tech_id) = (1000, 1000);
        let mut world = fixture.world(3);
        world.start_towns();
        let halls = [44.5, 84.5].map(|x| {
            let hall = world.spawn(1, 4, x, 64.5, None).unwrap();
            world.town_gained(world.index_of(hall).unwrap());
            hall
        });
        let tile = |world: &crate::world::World<'_>, id| world.unit(id).unwrap().tile();
        let towns = halls.map(|id| super::super::towns::unit_town_id(&world, 1, tile(&world, id)));
        assert!(towns[0] != 0 && towns[1] != 0 && towns[0] != towns[1], "two towns: {towns:?}");
        world.set_stockpile(1, [0, 0, 10_000, 0, 0, 0, 0]);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        let queued =
            |world: &crate::world::World<'_>| halls.map(|id| world.unit(id).unwrap().queue_length);
        let at = |town: u32| (super::super::build::town_word(town), 0);
        Computers::train_request(&mut computer, &mut world, (2, 2), at(towns[1]));
        assert_eq!(queued(&world), [0, 2], "both at the second town");
        Computers::train_request(&mut computer, &mut world, (2, 2), at(999));
        assert_eq!(queued(&world).iter().sum::<u16>(), 4, "no such town: any producer");
        computer.request_count = 0;
        world.computer_state.players[1] = Some(computer);
        world.note_lost_producer(world.index_of(halls[1]).unwrap());
        let asked = world.computer_state.players[1].unwrap().requests[0];
        assert_eq!((asked.class, asked.spot.0), (2, at(towns[1]).0), "at its town");
    }

    /// A finished building the load strands dies before its player has a seat, so its queue waits
    /// for it: the unit waiting and the one in production are asked for again as the player
    /// starts, each leaving the units in training, and the ruin keeps only what it was making.
    #[test]
    fn a_stranded_building_s_units_are_asked_for_again() {
        for active in [true, false] {
            let mut fixture = Fixture::sized(64);
            (fixture.players, fixture.classes[2].population) = (3, 1);
            fixture.classes[4].unit_class = 2;
            (fixture.techs[0].id, fixture.classes[2].tech_id) = (1000, 1000);
            let mut world = fixture.world(3);
            let hall = world.spawn(1, 4, 44.5, 64.5, None).unwrap();
            world.spawn(1, 4, 84.5, 64.5, None).unwrap();
            let index = world.index_of(hall).unwrap();
            world.queue_insert(index, 0, Item::Unit(2));
            world.queue_insert(index, 1, Item::Unit(2));
            world.unit_mut(index).production_milliseconds = 1;
            assert!(world.strand_loaded(hall, true), "it dies");
            assert_eq!(world.unit(hall).unwrap().queue_length, 2, "kept for its player");
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let computers =
                Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
            world.set_ai_toggle(1, crate::world::AI_ACTIVE, active);
            computers.start(&mut world);
            let computer = computers.computer(&world, 1);
            let requests = &computer.requests[..usize::from(computer.request_count)];
            let asked: i32 = requests.iter().map(|r| i32::from(r.count)).sum();
            assert_eq!(asked, if active { 2 } else { 0 }, "asked for again, {active}");
            assert_eq!(world.unit(hall).unwrap().queue_length, 1, "the one in production");
        }
    }

    /// A building killed leaves its towns before its owner's unit manager asks again for what
    /// it was making (`EEComputerPlayer::OnUnitKilled` 0043f736: `EEPlayer`'s own at 0043f745,
    /// the civilization manager's hook at 0043f75e), and so does one given away
    /// (`ChangeUnitOwner_00638670` kills the old unit). The second Town Center was its town's
    /// only building, so the town is gone and the citizen is asked for at the first one's.
    #[test]
    fn a_unit_lost_with_a_town_s_last_building_is_asked_for_at_the_nearest_town() {
        for given in [false, true] {
            let mut fixture = Fixture::sized(64);
            (fixture.players, fixture.classes[2].population) = (3, 1);
            fixture.classes[4].unit_class = 2;
            (fixture.techs[0].id, fixture.classes[2].tech_id) = (1000, 1000);
            let mut world = fixture.world(3);
            world.start_towns();
            let halls = [44.5, 84.5].map(|x| {
                let hall = world.spawn(1, 4, x, 64.5, None).unwrap();
                world.town_gained(world.index_of(hall).unwrap());
                hall
            });
            let towns = halls.map(|id| {
                let tile = world.unit(id).unwrap().tile();
                super::super::towns::unit_town_id(&world, 1, tile)
            });
            assert!(towns[0] != 0 && towns[1] != 0 && towns[0] != towns[1], "two: {towns:?}");
            world.set_stockpile(1, [0, 0, 10_000, 0, 0, 0, 0]);
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let computers =
                Computers::new(&world, 1 << 1, &attributes, roster(), Difficulty::Medium);
            computers.start(&mut world);
            let index = world.index_of(halls[1]).unwrap();
            world.queue_insert(index, 0, Item::Unit(2));
            if given {
                world.set_owner(index, 2);
            } else {
                world.unit_mut(index).hit_points = 0;
                world.kill(index);
            }
            let asked = world.computer_state.players[1].unwrap().requests[0];
            assert_eq!((asked.class, asked.count), (2, 1), "asked for again");
            let town = super::super::build::town_word(towns[0]);
            assert_eq!(asked.spot.0, town, "at the town that is left, given {given}");
        }
    }
}

//! Whether a player may build a tech now: `EEPlayer::CanBuildTech` (0055574d, the players'
//! slot 21), its population allowance (slot 30) and the population test a finished unit meets
//! before it is placed (`FUN_00624df8`), `notes/players.md` 9.8.
//!
//! `CanBuildTech(tech, producer, count, afford, mode, message)`, read with the disassembly:
//!
//! 1. The tech's node must exist and be available (node slot 1; the port's
//!    [`World::available`]).
//! 2. For a tech that makes a unit (`tech+0x7c`) of a class that takes population (`+0x558`):
//!    the population the player's added units take (`+0xb10`) plus the class's must not exceed
//!    slot 30 of the class plus slot 31 (the cap), else message 0x274b. (A second test when
//!    `+0xb10` is the cap less one repeats the first with the same values.)
//! 3. Then, for a limited class (unit kind 27) unless the options flag `+0x409` is set, by
//!    `mode`: 3 the living and those in production, 1 those in production, 2 the living, each
//!    below the limit `+0xae8`, else message 23000; mode 0 skips it.
//! 4. With `afford`, the price at the producer (its second argument) `count` times
//!    (`CheckCanAfford`, slot 32), else 0x274d, or 0x273a for a unit's tech.
//! 5. Last, the tech must list a producer (`tech+0x10`). The loop after it, over the producers'
//!    own nodes, runs only while its answer is still false, which it is only when the list is
//!    empty: so it never runs (00555901: `seta` on the count, the loop's `jne` on that answer).
//!
//! Slot 30 is 1 for every class in `EEPlayer` and `EEHumanPlayer` (004a0230: `push 1; pop eax`),
//! so a player's units may take one more than its cap. `EEComputerPlayer`'s (00431401) gives
//! 50 instead for the Citizen (0x20) and the Female Citizen (0x1e0) while its civilization
//! manager holds a Settlement (`+0x50`) or has armed its Capitol timer (`+0x68`, from its first
//! update with the Build toggle on). Slot 31 is the cap (`GetPopulationCap` 00556ebc), a
//! computer's population target unless it ignores the others (`World::population_cap`).
//!
//! The command that queues (`StartTrainingOrResearch` 005e8908) asks none of this but the price
//! and the limited units; the interface asks `CanBuildTech` before it sends (mode 3, with the
//! price), production asks it as the front item starts (`StartNextProduction` 005ef9ff, mode 2,
//! no price), and the finished unit asks the population again with the units made this tick
//! counted (`FUN_00624df8`, `CountPopulation(1, 0)` 00556e11).

use crate::techs::Tech;
use crate::world::World;

/// The population slot 30 allows over the cap for any class.
const ALLOWANCE: u32 = 1;
/// What a computer player's slot 30 allows its citizens while it fills or plans a town.
const CITIZEN_ALLOWANCE: u32 = 50;
/// The messages `CanBuildTech` shows when asked to (its last argument).
pub const POPULATION_FULL: u32 = 0x274b;
pub const LIMITED_FULL: u32 = 23000;
pub const UNAFFORDABLE: u32 = 0x274d;
pub const UNAFFORDABLE_UNIT: u32 = 0x273a;

const _: () = assert!(ALLOWANCE < CITIZEN_ALLOWANCE, "the citizens' allowance is the wider");

/// What `CanBuildTech` tests of the limited units (its mode argument).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limited {
    /// Mode 0: not at all.
    Skip,
    /// Mode 1: those in production.
    Production,
    /// Mode 2: the living, as production starts.
    Living,
    /// Mode 3: both, as the interface queues.
    Both,
}

/// Why `CanBuildTech` answers no.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The node is missing or not available.
    Unavailable,
    /// The population is full (message 0x274b).
    Population,
    /// The limited units are at their limit (message 23000).
    Limited,
    /// The price cannot be paid (0x274d, or 0x273a for a unit's tech).
    Unaffordable,
    /// The tech lists no producer.
    NoProducer,
}

impl Refusal {
    /// The message `CanBuildTech` shows for it, when it shows one.
    pub fn message(self, tech: &Tech) -> Option<u32> {
        let message = match self {
            Refusal::Population => Some(POPULATION_FULL),
            Refusal::Limited => Some(LIMITED_FULL),
            Refusal::Unaffordable if tech.object >= 0 => Some(UNAFFORDABLE_UNIT),
            Refusal::Unaffordable => Some(UNAFFORDABLE),
            Refusal::Unavailable | Refusal::NoProducer => None,
        };
        assert!(message.is_none_or(|m| m >= UNAFFORDABLE_UNIT), "a string id");
        assert!(message.is_some() || matches!(self, Refusal::Unavailable | Refusal::NoProducer));
        message
    }
}

impl World<'_> {
    /// `CanBuildTech` (0055574d) for `player`'s `tech` at `producer` (an object, its second
    /// argument), `count` times when `afford` asks for the price.
    pub fn can_build_tech(
        &self,
        player: u8,
        (tech, producer): (&Tech, Option<u16>),
        count: u32,
        afford: bool,
        limited: Limited,
    ) -> Result<(), Refusal> {
        if self.player(player).is_none() || !self.available(player, tech) {
            return Err(Refusal::Unavailable);
        }
        let answer = self.build_terms(player, (tech, producer), count, afford, limited);
        assert!(count >= 1 || !afford, "a price is asked for one at least");
        assert!(self.player(player).is_some(), "a player of the game");
        answer
    }

    /// `CanBuildTech` past its node's availability: the population, the limited units, the
    /// price and the producer list, in that order.
    pub(crate) fn build_terms(
        &self,
        player: u8,
        (tech, producer): (&Tech, Option<u16>),
        count: u32,
        afford: bool,
        limited: Limited,
    ) -> Result<(), Refusal> {
        let class = u16::try_from(tech.object)
            .ok()
            .filter(|c| self.rules.classes.get(usize::from(*c)).is_some_and(|k| k.present));
        if let Some(class) = class {
            if !self.population_allows(player, class) {
                return Err(Refusal::Population);
            }
            if !self.limited_allows(player, class, limited) {
                return Err(Refusal::Limited);
            }
        }
        if afford && !self.affords(player, (tech, producer), count) {
            return Err(Refusal::Unaffordable);
        }
        if tech.producer_count == 0 {
            return Err(Refusal::NoProducer);
        }
        assert!(usize::from(tech.producer_count) <= crate::techs::PRODUCERS_MAX, "bounded");
        assert!(class.is_none_or(|c| usize::from(c) < self.rules.classes.len()), "a class");
        Ok(())
    }

    /// Slot 30 (`EEPlayer` 004a0230, `EEComputerPlayer` 00431401): what `player`'s units of
    /// `class` may take over its cap.
    pub fn population_allowance(&self, player: u8, class: u16) -> u32 {
        let citizen = class == crate::units::CITIZEN || class == crate::units::FEMALE_CITIZEN;
        let computer =
            self.computer_state.players.get(usize::from(player)).and_then(Option::as_ref);
        let wide = citizen && computer.is_some_and(|c| c.citizen_allowance());
        let allowance = if wide { CITIZEN_ALLOWANCE } else { ALLOWANCE };
        assert!(!wide || computer.is_some(), "only a computer widens it");
        assert!(allowance >= ALLOWANCE, "one at least");
        allowance
    }

    /// The population of `player`'s units made or rebuilt this tick that wait for its end to be
    /// added (the pending vector `player+0x14`, which `CountPopulation`'s first flag adds and
    /// `+0xb10` does not hold yet: a rebuilt unit's old one is killed at once, 0062f192, and
    /// `OnUnitKilled` 0055c397 takes its population off).
    pub(crate) fn pending_population(&self, player: u8) -> u32 {
        let mut pending = 0u32;
        for index in self.units_to_add() {
            let unit = self.units[crate::map::index(index)];
            if unit.alive && unit.owner == player {
                pending = pending.saturating_add(self.kind(unit.owner, unit.class).population);
            }
        }
        // Not held to `+0xb10`, which may be below it: one rebuilt aboard a Fortress waits here,
        // while its old self's kill has taken off what the Fortress had already.
        assert!(u64::from(pending) <= u64::from(self.unit_count) * 1000, "at most 1000 a unit");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        pending
    }

    /// `EEPlayer::CountPopulation` (00556e11): the population `player`'s added units take
    /// (`+0xb10`, [`World::population_added`]); with `pending`, also the units made this tick
    /// that wait for its end (the vector at `+0x18`); with `fortress`, also the units of its
    /// list held in a Fortress (a holder of unit class 0x1d), which `+0xb10` leaves out. Each
    /// term is a class's population (slot 27), summed in 32 bits, signed as `+0xb10` is.
    pub fn count_population(&self, player: u8, pending: bool, fortress: bool) -> i32 {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let mut count = self.population_added(player);
        if pending {
            count = count.wrapping_add_unsigned(self.pending_population(player));
        }
        if fortress {
            let waiting = |index: u32| self.waits_to_be_added(index);
            let held = self.units().iter().enumerate().filter(|(index, u)| {
                let index = u32::try_from(*index).expect("a bounded table");
                u.alive && u.owner == player && self.in_fortress(u) && !waiting(index)
            });
            let population = held.map(|(_, u)| self.kind(u.owner, u.class).population);
            count = population.fold(count, i32::wrapping_add_unsigned);
        }
        assert!(pending || fortress || count == self.population_added(player), "+0xb10 alone");
        count
    }

    /// The population `player`'s added units take (`+0xb10`): every living unit's but those
    /// waiting for the tick's end. Signed, and below 0 at times ([`World::population_used`]).
    pub fn population_added(&self, player: u8) -> i32 {
        let (used, pending) = (self.population_used(player), self.pending_population(player));
        let added = used.wrapping_sub_unsigned(pending);
        assert_eq!(added.wrapping_add_unsigned(pending), used, "a part of the population");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        added
    }

    /// Step 2 of `CanBuildTech`: whether `class`'s population fits the added units', the
    /// allowance and the cap; always, with no population limit or for a class taking none.
    fn population_allows(&self, player: u8, class: u16) -> bool {
        let takes = self.kind(player, class).population;
        let Some(cap) = self.population_cap(player) else { return true };
        if takes == 0 {
            return true;
        }
        // Signed (`jg` at 00555810): a word below 0 leaves more room.
        let used = i64::from(self.population_added(player)) + i64::from(takes);
        let room = i64::from(self.population_allowance(player, class)) + i64::from(cap);
        assert!(takes > 0, "a class that takes population");
        assert!(room >= i64::from(ALLOWANCE), "the allowance at least");
        used <= room
    }

    /// The population test of a finished unit before it is placed (`FUN_00624df8`, 00624f1b
    /// to 00624f49): the units made this tick counted too (`CountPopulation(1, 0)`), against
    /// slot 30 plus slot 31; else it retries in five seconds. Every class is asked, those
    /// taking no population passing.
    pub(crate) fn finished_unit_fits(&self, player: u8, class: u16) -> bool {
        let Some(cap) = self.population_cap(player) else { return true };
        let takes = self.kind(player, class).population;
        let used = i64::from(self.population_used(player)) + i64::from(takes);
        let room = i64::from(self.population_allowance(player, class)) + i64::from(cap);
        assert!(room >= i64::from(cap), "the allowance only widens");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        used <= room
    }

    /// Step 3 of `CanBuildTech`: the limited units by `mode`, for a class of the limited kind.
    pub(crate) fn limited_allows(&self, player: u8, class: u16, mode: Limited) -> bool {
        let kind = self.kind(player, class).unit_kind;
        if kind != crate::units::LIMITED_UNIT_KIND {
            return true;
        }
        let (alive, production) = match mode {
            Limited::Skip => return true,
            Limited::Production => (false, true),
            Limited::Living => (true, false),
            Limited::Both => (true, true),
        };
        assert!(alive || production, "one count asked at least");
        assert_eq!(kind, crate::units::LIMITED_UNIT_KIND, "a limited class");
        !self.limited_units_full(player, alive, production)
    }

    /// Step 4 (`CheckCanAfford` 00557115 → `CanAfford` 00556faa): every resource of the price
    /// at `producer` (`GetCost(slot, producer, 1.0)`, node slot 3, truncated by `_ftol`) through
    /// the player's cost hook (slot 27), `count` times, within the stockpile, resources 2 to 6.
    /// The producer is `CanBuildTech`'s second argument: the panel's square passes its
    /// building's object (`class+0x4b8`, the button's `+0x130`), `EEABuild::BuildGate` the
    /// Citizen; a producer the tech does not list takes the record's costs
    /// ([`crate::techs::Tech::costs_at`]). Short of one, `CheckCanAfford` falls back on the
    /// tech's alternative payment ([`World::affords_otherwise`]).
    pub(crate) fn affords(
        &self,
        player: u8,
        (tech, producer): (&Tech, Option<u16>),
        count: u32,
    ) -> bool {
        let Some(stockpile) = self.player(player).map(|p| p.stockpile) else { return false };
        let price = match u16::try_from(tech.object) {
            Ok(class) if usize::from(class) < self.rules.classes.len() => {
                self.price_at(player, class, tech, producer)
            }
            _ => self.research_price_at(player, tech, producer),
        };
        let price = self.adjusted(player, &price);
        let paid = price
            .iter()
            .zip(&stockpile)
            .skip(2)
            .all(|(cost, have)| i64::from(*cost) * i64::from(count) <= i64::from(*have));
        assert!(count >= 1, "one at least");
        paid || self.affords_otherwise(player, tech, &price, count)
    }

    /// `CanAffordCostEntry` (00556ed1), what `CheckCanAfford` tries when the whole price is
    /// not in the stockpile: nothing without an alternative resource type (node `+0x38`) or a
    /// required value (`+0x70`). Else one resource must cover its own price `count` times: the
    /// alternative type first (not for type 1), then types 2 to 6 in order, the first that
    /// covers ending the walk; and the player's statistic row `+0x3c`
    /// (`EEPlayerStatistics::GetLastValue` 0055dcd3) must have reached the required value,
    /// compared unsigned. Every shipped record leaves the required value 0, so it never pays.
    /// The alternative type past the stockpile's slots covers nothing **[port: the original
    /// reads past the stockpile]**; a row past the statistics reads 0 **[port]**.
    pub(crate) fn affords_otherwise(
        &self,
        player: u8,
        tech: &Tech,
        price: &[i32; crate::world::STOCKPILE_SLOTS],
        count: u32,
    ) -> bool {
        let [kind, statistic, required] = tech.alternative;
        if kind == 0 || required == 0 {
            return false;
        }
        let stockpile = self.player_state(player).stockpile;
        let covers =
            |slot: usize| i64::from(price[slot]) * i64::from(count) <= i64::from(stockpile[slot]);
        let alternative = usize::try_from(kind).ok().filter(|k| (2..price.len()).contains(k));
        let paid = (kind != 1 && alternative.is_some_and(covers)) || (2..price.len()).any(covers);
        if !paid {
            return false;
        }
        let row = u8::try_from(statistic)
            .ok()
            .filter(|r| usize::from(*r) < crate::statistics::STATISTIC_COUNT);
        let statistics = &self.player_state(player).statistics;
        let reached = row.map_or(0, |row| statistics.last(row));
        assert!(count >= 1, "one at least");
        assert!(required != 0, "a payment switched on");
        u32::from_ne_bytes(required.to_ne_bytes()) <= reached
    }

    /// `EEPlayer::PayCost` (0055be2c) for `tech` at `price` (its price at the producer, before
    /// the cost hook): the alternative payment first, whenever `CanAffordCostEntry` allows it for
    /// one (even when the whole price is in the stockpile), else the whole price
    /// ([`World::pay`], which the port refuses short of it). The alternative pays one resource
    /// through the cost hook: for type 1 the first of types 2 to 6 whose stockpile is at or
    /// below its price (`jle` at 0055be95, so the stockpile can go below 0; none of them, none),
    /// else the alternative type's; then the statistic row is lowered by the required value
    /// (`EEPlayerStatistics::Lower` 0055db8e). A type past the stockpile's slots pays nothing
    /// and a row past the statistics is not lowered **[port]**. A computer player pays nothing
    /// for an epoch: its slot 45 (0043f53d) calls `PayCost` for the other techs alone.
    pub(crate) fn pay_tech(
        &mut self,
        player: u8,
        tech: &Tech,
        price: &[i32; crate::world::STOCKPILE_SLOTS],
    ) -> bool {
        // The cost cut is lent for each computer player, during its own think as well.
        let cuts = &self.computer_state.cost_reduction;
        if tech.is_epoch() && cuts.get(usize::from(player)).is_some_and(Option::is_some) {
            return true;
        }
        let adjusted = self.adjusted(player, price);
        if !self.affords_otherwise(player, tech, &adjusted, 1) {
            return self.pay(player, price);
        }
        let [kind, statistic, required] = tech.alternative;
        let stockpile = self.player_state(player).stockpile;
        let resource = if kind == 1 {
            (2..adjusted.len()).find(|r| stockpile[*r] <= adjusted[*r])
        } else {
            usize::try_from(kind).ok().filter(|k| (2..adjusted.len()).contains(k))
        };
        if let Some(resource) = resource {
            let slot = &mut self.player_state_mut(player).stockpile[resource];
            *slot = slot.wrapping_sub(adjusted[resource]);
        }
        let row = u8::try_from(statistic).ok().filter(|r| {
            crate::statistics::KEPT & 1u32.checked_shl(u32::from(*r)).unwrap_or(0) != 0
        });
        if let Some(row) = row {
            self.lower_statistic(player, row, u32::from_ne_bytes(required.to_ne_bytes()));
        }
        assert!(required != 0, "a payment switched on");
        assert!(resource.is_none_or(|r| (2..adjusted.len()).contains(&r)), "a stockpiled type");
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Limited, Refusal, Tech};
    use crate::scalar::X87;
    use crate::world::tests::Fixture;

    /// The fixture's citizen tech (9000, made at the town center).
    fn citizen_tech(world: &crate::world::World<'_>) -> Tech {
        *crate::techs::find(world.rules.techs, 9000).unwrap()
    }

    /// Under a limit of 2 (one player's cap), a citizen taking 1 may be built while two stand
    /// (2 + 1 is within slot 30's 1 plus the cap) and not while three do, with message 0x274b;
    /// a class taking none is never refused, and with no limit nothing is.
    #[test]
    fn the_population_allows_one_over_the_cap() {
        let mut fixture = Fixture::new();
        fixture.classes[2].population = 1;
        let mut world = fixture.world(5);
        world.set_population_limit(2);
        let tech = citizen_tech(&world);
        world.spawn(1, 2, 3.5, 6.5, None).unwrap();
        world.spawn(1, 2, 3.5, 5.5, None).unwrap();
        assert_eq!(world.population_allowance(1, 2), 1, "a person's allowance");
        assert_eq!(world.can_build_tech(1, (&tech, None), 1, false, Limited::Both), Ok(()));
        world.spawn(1, 2, 4.5, 5.5, None).unwrap();
        let full = world.can_build_tech(1, (&tech, None), 1, false, Limited::Both);
        assert_eq!(full, Err(Refusal::Population), "three stand");
        assert_eq!(Refusal::Population.message(&tech), Some(0x274b));
        assert!(!world.finished_unit_fits(1, 2), "nor is a finished one placed");
        world.set_population_limit(0);
        let none = world.can_build_tech(1, (&tech, None), 1, false, Limited::Both);
        assert_eq!(none, Err(Refusal::Population), "a limit of 0 lets nobody train");
        assert_eq!(world.population_cap(1), Some(0), "a cap of 0, not none");
        world.population_limit = crate::units::NO_LIMIT;
        let free = world.can_build_tech(1, (&tech, None), 1, false, Limited::Both);
        assert_eq!(free, Ok(()), "no limit");
    }

    /// A tech listing no producer is refused last, after its price; one listing one passes.
    #[test]
    fn a_tech_needs_a_producer() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let mut tech = citizen_tech(&world);
        world.set_stockpile(1, [0, 0, 10, 0, 0, 0, 0]);
        assert_eq!(world.can_build_tech(1, (&tech, None), 1, true, Limited::Both), Ok(()));
        tech.producer_count = 0;
        let none = world.can_build_tech(1, (&tech, None), 1, true, Limited::Both);
        assert_eq!(none, Err(Refusal::NoProducer), "no producer listed");
        world.set_stockpile(1, [0; crate::world::STOCKPILE_SLOTS]);
        let unpaid = world.can_build_tech(1, (&tech, None), 1, true, Limited::Both);
        assert_eq!(unpaid, Err(Refusal::Unaffordable), "the price comes first");
        assert_eq!(Refusal::Unaffordable.message(&tech), Some(0x273a), "a unit's tech");
    }

    /// Two citizens' price, 20 food, is refused with 10 in stock, one's passes; without the
    /// price asked neither is refused.
    #[test]
    fn the_price_is_asked_count_times() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let tech = citizen_tech(&world);
        world.set_stockpile(1, [0, 0, 10, 0, 0, 0, 0]);
        assert_eq!(world.can_build_tech(1, (&tech, None), 1, true, Limited::Both), Ok(()));
        let two = world.can_build_tech(1, (&tech, None), 2, true, Limited::Both);
        assert_eq!(two, Err(Refusal::Unaffordable), "two cost 20");
        assert_eq!(
            world.can_build_tech(1, (&tech, None), 2, false, Limited::Both),
            Ok(()),
            "unasked"
        );
    }

    /// `CanAffordCostEntry` (00556ed1) behind a price the stockpile does not hold whole: with
    /// an alternative type (wood, short) and a required value for the gathered food's row, the
    /// food covering its own price pays once the row has reached the value, not one short;
    /// with either field 0 nothing pays, nor with no resource covering its own price.
    #[test]
    fn the_alternative_payment() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let row = crate::statistics::GATHERED_FOOD;
        let mut tech = citizen_tech(&world);
        tech.costs = [0, 0, 50, 40, 30, 20, 10];
        world.set_stockpile(1, [0, 0, 50, 0, 0, 0, 0]);
        let at = |world: &crate::world::World<'_>, tech| {
            world.can_build_tech(1, (&tech, None), 1, true, Limited::Both)
        };
        assert_eq!(at(&world, tech), Err(Refusal::Unaffordable), "no alternative");
        tech.alternative = [3, i32::from(row), 10];
        world.report_statistic(1, row, 9);
        assert_eq!(at(&world, tech), Err(Refusal::Unaffordable), "the row one short");
        world.report_statistic(1, row, 10);
        assert_eq!(at(&world, tech), Ok(()), "the food covers, the row reached");
        for off in [[0, i32::from(row), 10], [3, i32::from(row), 0]] {
            assert_eq!(at(&world, Tech { alternative: off, ..tech }), Err(Refusal::Unaffordable));
        }
        world.set_stockpile(1, [0, 0, 49, 0, 0, 0, 0]);
        assert_eq!(at(&world, tech), Err(Refusal::Unaffordable), "nothing covers");
        assert!(!world.affords_otherwise(1, &tech, &tech.costs, 1), "the same asked directly");
    }

    /// `PayCost` (0055be2c) with the alternative payment on: type 1 pays the first resource whose
    /// stockpile is at or below its price (the food, 50 of 50; then, the food at 60, the wood at
    /// 0 of 40, which goes below 0), type 3 pays the wood however much there is, and each lowers
    /// the row by the required value; switched off, the whole price is paid.
    #[test]
    fn the_alternative_payment_pays_one_resource() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let row = crate::statistics::GATHERED_FOOD;
        let mut tech = citizen_tech(&world);
        tech.costs = [0, 0, 50, 40, 30, 20, 10];
        let stockpile = |world: &crate::world::World<'_>| world.player(1).unwrap().stockpile;
        let last = |world: &crate::world::World<'_>| world.player(1).unwrap().statistics.last(row);
        world.set_stockpile(1, [0, 0, 50, 0, 0, 0, 0]);
        world.report_statistic(1, row, 25);
        tech.alternative = [1, i32::from(row), 10];
        assert!(world.pay_tech(1, &tech, &tech.costs));
        assert_eq!((stockpile(&world), last(&world)), ([0, 0, 0, 0, 0, 0, 0], 15));
        world.set_stockpile(1, [0, 0, 60, 0, 0, 0, 0]);
        assert!(world.pay_tech(1, &tech, &tech.costs));
        assert_eq!((stockpile(&world), last(&world)), ([0, 0, 60, -40, 0, 0, 0], 5));
        world.set_stockpile(1, [0, 0, 50, 100, 0, 0, 0]);
        world.report_statistic(1, row, 10);
        tech.alternative = [3, i32::from(row), 10];
        assert!(world.pay_tech(1, &tech, &tech.costs));
        assert_eq!((stockpile(&world), last(&world)), ([0, 0, 50, 60, 0, 0, 0], 0));
        tech.alternative = [0; 3];
        world.set_stockpile(1, [0, 0, 60, 50, 40, 30, 20]);
        assert!(world.pay_tech(1, &tech, &tech.costs));
        assert_eq!(stockpile(&world), [0, 0, 10, 10, 10, 10, 10], "the whole price");
    }

    /// A computer player's slot 45 (0043f53d) passes only techs outside 0 to 13 on to `PayCost`:
    /// it takes an epoch without paying, even with nothing in stock, and pays for a plain tech;
    /// a person pays for both.
    #[test]
    fn a_computer_player_pays_nothing_for_an_epoch() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let costs = [0, 0, 750, 0, 0, 400, 400];
        let epoch = Tech { id: 2, costs, ..Tech::default() };
        let plain = Tech { id: 9700, costs, ..Tech::default() };
        let stockpile = |world: &crate::world::World<'_>| world.player(1).unwrap().stockpile;
        world.set_stockpile(1, [0, 0, 1000, 0, 0, 1000, 1000]);
        assert!(world.pay_tech(1, &epoch, &costs), "a person pays");
        assert_eq!(stockpile(&world), [0, 0, 250, 0, 0, 600, 600]);
        world.computer_state.cost_reduction[1] = Some(X87::load(1.0));
        assert!(world.pay_tech(1, &epoch, &costs), "short, and not asked");
        assert_eq!(stockpile(&world), [0, 0, 250, 0, 0, 600, 600], "nothing taken");
        assert!(!world.pay_tech(1, &plain, &costs), "short of a plain tech's");
        world.set_stockpile(1, [0, 0, 1000, 0, 0, 1000, 1000]);
        assert!(world.pay_tech(1, &plain, &costs), "a plain tech is paid");
        assert_eq!(stockpile(&world), [0, 0, 250, 0, 0, 600, 600]);
    }

    /// With citizens made limited and one alive: modes 3 and 2 refuse (message 23000), mode 1
    /// (those in production) and mode 0 pass.
    #[test]
    fn the_limited_units_by_mode() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_kind = crate::units::LIMITED_UNIT_KIND;
        let mut world = fixture.world(5);
        let tech = citizen_tech(&world);
        world.spawn(1, 2, 3.5, 6.5, None).unwrap();
        let answer = |mode| world.can_build_tech(1, (&tech, None), 1, false, mode);
        assert_eq!(answer(Limited::Both), Err(Refusal::Limited));
        assert_eq!(answer(Limited::Living), Err(Refusal::Limited));
        assert_eq!(answer(Limited::Production), Ok(()), "none in production");
        assert_eq!(answer(Limited::Skip), Ok(()), "not asked");
        assert_eq!(Refusal::Limited.message(&tech), Some(23000));
    }

    /// A unit made while a tick runs waits for its end: its population is pending, not yet in
    /// the added units' (`+0xb10`), so production's start does not see it while the finished
    /// unit's test does; at the tick's end it is added.
    #[test]
    fn units_made_in_a_tick_are_pending() {
        let mut fixture = Fixture::new();
        fixture.classes[2].population = 1;
        let mut world = fixture.world(5);
        world.set_population_limit(2);
        world.spawn(1, 2, 3.5, 6.5, None).unwrap();
        world.spawn(1, 2, 3.5, 5.5, None).unwrap();
        world.added.ticking = true;
        world.spawn(1, 2, 4.5, 5.5, None).unwrap();
        assert_eq!(world.pending_population(1), 1, "the third waits");
        assert_eq!((world.population_used(1), world.population_added(1)), (3, 2));
        let counts = [false, true].map(|pending| world.count_population(1, pending, true));
        assert_eq!(counts, [2, 3], "CountPopulation's first flag adds the pending");
        let tech = citizen_tech(&world);
        assert_eq!(
            world.can_build_tech(1, (&tech, None), 1, false, Limited::Both),
            Ok(()),
            "unseen"
        );
        assert!(!world.finished_unit_fits(1, 2), "counted with the pending");
        world.add_pending_units();
        world.added.ticking = false;
        assert_eq!(world.pending_population(1), 0, "added at the tick's end");
        assert_eq!(world.population_added(1), 3);
    }

    /// A unit rebuilt while a tick runs is a new one that waits for its end, and the old one's
    /// death has taken its population off at once (`OnUnitKilled` 0055c397): until then the
    /// player has that much more room, though `CountPopulation`'s first flag still finds it.
    /// Rebuilt twice, it is counted once.
    #[test]
    fn units_rebuilt_in_a_tick_are_pending() {
        let mut fixture = Fixture::new();
        (fixture.classes[1].population, fixture.classes[2].population) = (1, 2);
        let mut world = fixture.world(5);
        world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        world.spawn(1, 2, 3.5, 5.5, None).unwrap();
        assert_eq!(world.population_added(1), 3);
        world.added.ticking = true;
        world.convert_units(1, 1, 2);
        let counts = [false, true].map(|pending| world.count_population(1, pending, false));
        assert_eq!(counts, [2, 4], "the old one is off, the new one waits");
        let index = (0..2).find(|at| world.units()[*at].rebuilt).expect("the rebuilt unit");
        world.set_owner(u32::try_from(index).unwrap(), 1);
        assert_eq!(world.pending_population(1), 2, "once");
        world.add_pending_units();
        world.added.ticking = false;
        assert_eq!(world.population_added(1), 4, "added at the tick's end");
    }

    /// One standing with no hit points at a load is left out of the population for good
    /// (005554fb). Given hit points and killed, it is taken off all the same (0055c397): the word
    /// goes below 0, and everything that reads it goes on, signed where the original is. The
    /// port's own save keeps it, one made then waits and is added to it, and the next count
    /// afresh ends it.
    #[test]
    fn the_population_goes_below_none() {
        extern crate std;
        let mut fixture = Fixture::new();
        fixture.classes[2].population = 2;
        let mut world = fixture.world(5);
        world.set_population_limit(4);
        world.spawn(1, 1, 7.5, 7.5, None).unwrap();
        let left = world.spawn(1, 2, 3.5, 6.5, None).unwrap();
        let at = world.index_of(left).unwrap();
        let whole = world.units()[crate::map::index(at)].hit_points;
        let unit = world.unit_mut(at);
        (unit.hit_points, unit.copied) = (0, true);
        world.recount_population();
        assert_eq!(world.population_used(1), 0, "left out");
        let before = world.player_saved_checksum(1, b"");
        world.unit_mut(at).hit_points = whole;
        assert_eq!(world.population_used(1), 0, "still left out with hit points");
        world.remove_as(at, crate::units::Killed::Dying);
        assert!(!world.units()[crate::map::index(at)].alive, "killed");
        assert_eq!((world.population_used(1), world.population_added(1)), (-2, -2));
        assert_eq!(world.count_population(1, true, true), -2, "nothing waits or is held");
        let units = world.player_unit_count(1);
        let after = world.player_saved_checksum(1, b"");
        assert_eq!(units, 2, "the body stays listed, so the word alone changed");
        assert_eq!(after, before.wrapping_sub(2), "summed as the word stands");

        let mut own = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut own).unwrap() as usize;
        world.population_apart = [0; crate::world::PLAYER_COUNT_MAX];
        crate::save::load(&mut world, &own[..length]).unwrap();
        assert_eq!(world.population_used(1), -2, "the port's save keeps it");

        let tech = citizen_tech(&world);
        let build = |world: &crate::world::World<'_>| {
            world.can_build_tech(1, (&tech, None), 1, false, Limited::Both).is_ok()
        };
        world.set_population_limit(0);
        assert!(build(&world), "-2 + 2 is within the allowance of 1");
        world.added.ticking = true;
        world.spawn(1, 2, 3.5, 5.5, None).unwrap();
        assert_eq!((world.pending_population(1), world.population_used(1)), (2, 0));
        assert_eq!(world.population_added(1), -2, "until the tick's end");
        assert!(build(&world), "production's start does not see it");
        assert!(!world.finished_unit_fits(1, 2), "the finished unit's test does");
        world.add_pending_units();
        world.added.ticking = false;
        assert_eq!(world.population_added(1), 0, "added");
        world.recount_population();
        assert_eq!(world.population_used(1), 2, "a load counts afresh");
    }

    /// A unit upgraded aboard a Fortress takes its old self's place there without the Fortress
    /// being told (005e979b, 005f09bb), while the old one's kill takes off a population the
    /// Fortress had off already (0055c397): until the tick's end `+0xb10` is below what waits,
    /// and below 0 with nothing else there. Its adding evens that out, but for what the two
    /// classes' populations differ by.
    #[test]
    fn one_rebuilt_in_a_fortress_is_taken_off_twice() {
        for (takes, after) in [(2, 0), (1, -1), (3, 1)] {
            let mut fixture = Fixture::new();
            (fixture.classes[1].population, fixture.classes[2].population) = (2, takes);
            fixture.classes[4].unit_class = crate::units::FORTRESS_UNIT_CLASS;
            let mut world = fixture.world(5);
            let fortress = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
            let held = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
            let at = world.index_of(held).unwrap();
            let unit = world.unit_mut(at);
            (unit.held, unit.ferry) =
                (true, crate::transport::Ferry::Carried { transport: fortress });
            assert_eq!(world.population_added(1), 0, "the Fortress has it off");
            world.added.ticking = true;
            world.convert_units(1, 1, 2);
            assert_eq!(world.units()[crate::map::index(at)].class, 2, "upgraded aboard");
            assert_eq!(world.population_added(1), -2, "the old one off again");
            assert_eq!(world.count_population(1, true, false), after, "and the new one waits");
            world.add_pending_units();
            world.added.ticking = false;
            assert_eq!(world.population_added(1), after, "added");
            let aboard = i32::try_from(takes).unwrap();
            assert_eq!(world.count_population(1, false, true), after + aboard, "with those held");
        }
    }
}

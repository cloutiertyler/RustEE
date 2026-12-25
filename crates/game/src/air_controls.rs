//! A player's two air traffic controls (`EEAirTrafficControl`, `EEPlayer+0x9cc` and `+0x9d0`),
//! told apart by the class's `air_traffic_kind` (`class+0x28`, which indexes `player+0x9c8`):
//! 1 the Airport's and its airplanes', 2 the carriers' and theirs (`notes/actions.md` 11.1).
//!
//! **What each keeps**: the airports that joined it, in the order they did
//! (`RegisterAirport` 005428b2 pushes at the back: as an airport is finished,
//! `SetConstructionFinished_005eff65`, or thawed, `SetUnitFrozen_005f01cf`), and the sums of
//! their room and of its airplanes' sizes. So an airplane asks, counts against and is sent to
//! the airports of its own kind only: a carrier's fighter never lands at an Airport, and a
//! full carrier never holds an Airport's airplane off.
//!
//! **Each tick** (`EEPlayer::UpdateAirTrafficControls` 0055c0c5, in each player's upkeep) both
//! controls update (`EEAirTrafficControl::Update` 0054401a), kind 1 first, each walking its
//! airports in that order.
//!
//! An airport found with less than 1 hit point there leaves its control: a carrier that sank,
//! or one of either kind that a change of owner left standing with none (`crate::unit_copy`),
//! which had joined as it was made. Nothing puts that one back, whatever raises it, but a thaw
//! ([`LEFT`]).
//!
//! **The port** stamps an airport's place on the airport ([`Unit::registered`]) and derives the
//! rest: [`World::register_airports`] stamps the airports that began to serve since the last
//! tick before the controls update, those of one tick in table order **[port]**, and forgets
//! those that stopped. One not yet stamped counts as the newest. Every player's controls update
//! before any player's other upkeep **[port]**, which the controls, reading only their own
//! player's units, cannot tell apart from the original's player by player.

use crate::units::Unit;
use crate::world::World;

/// An airport's place in the controls' order: its stamp, or behind every stamped one, and its
/// slot for those that share that.
pub(crate) type Place = (u32, u32);

/// The stamp of an airport its control let go for having no hit points, which stands on.
pub(crate) const LEFT: u32 = 1 << 30;

impl World<'_> {
    /// Stamps each of `player`'s airports that began to serve with the next place and forgets
    /// each that stopped, so that one finished or thawed again joins at the back.
    pub(crate) fn register_airports_of(&mut self, player: u8) {
        let mut at = 0;
        while let Some(index) = self.marked_from(crate::rosters::Mark::Airport, at) {
            at = index + 1;
            let unit = &self.units[crate::map::index(index)];
            if unit.owner != player {
                continue;
            }
            if unit.registered == LEFT && unit.alive {
                continue;
            }
            let stamped = unit.registered != 0;
            if !stamped && !self.class_of(unit).airport {
                continue;
            }
            let serves = self.serves_air_traffic(unit);
            // A sunk carrier with airplanes queued leaves in its turn of the update that follows;
            // one with none leaves here, ahead of its turn **[port]**.
            let queued = || self.air_queues.all().iter().any(|p| p.airport == unit.id);
            if stamped && !unit.alive && self.in_air_control(unit) && queued() {
                continue;
            }
            // So does one that stands with none, stamped or not.
            if serves && unit.spent() && !queued() {
                self.units[crate::map::index(index)].registered = LEFT;
                continue;
            }
            if serves != stamped {
                let place = if serves { self.next_registration() } else { 0 };
                self.units[crate::map::index(index)].registered = place;
            }
            // Checked for each airport as it is settled, never over every unit again: this runs
            // for every player every tick ([`World::check_air_controls`] is the whole check).
            let unit = &self.units[crate::map::index(index)];
            assert!(unit.registered == 0 || unit.alive, "only the living serve");
            assert!(unit.registered == 0 || self.class_of(unit).airport, "only airports register");
        }
    }

    /// Every unit's place in the air traffic controls holds together: those of `player` that
    /// serve are its living airports, and every place taken is in a queue there is. For tests: it walks every unit. Each player's upkeep registers its
    /// own airports in turn (0055c802), so another player's airport that died this tick keeps
    /// its stamp until that player's turn.
    #[cfg(test)]
    pub(crate) fn check_air_controls(&self, player: u8) {
        use crate::behavior::airports::traffic;
        for unit in self.units() {
            let served = unit.owner == player && unit.registered != 0;
            assert!(!served || unit.alive, "only the living serve");
            assert!(!served || self.class_of(unit).airport, "only airports register");
        }
        for place in self.air_queues.all() {
            assert!((traffic::LANDING..=traffic::TAKEOFF).contains(&place.queue), "a known queue");
            assert_ne!(place.airport, place.airplane, "an airplane at an airport");
        }
    }

    /// The stamp of the next airport to join: one past the newest.
    pub(crate) fn next_registration(&self) -> u32 {
        let newest =
            self.airports().map(|(_, u)| u.registered).filter(|r| *r < LEFT).max().unwrap_or(0);
        assert!(newest < LEFT - 1, "stamps never run out");
        newest + 1
    }

    /// Where `unit`, in slot `index`, stands in its control's order.
    pub(crate) fn joined_place((index, unit): (u32, &Unit)) -> Place {
        let stamp = if unit.registered == 0 { u32::MAX } else { unit.registered };
        assert!(stamp > 0, "a place");
        assert!(unit.id != u32::MAX, "a unit");
        (stamp, index)
    }

    /// The first airport of `owner`'s control of `kind` (its entry 0), by slot; none when the
    /// control has no airport.
    pub(crate) fn first_airport(&self, owner: u8, kind: i32) -> Option<u32> {
        let first = self.airport_after(owner, kind, None).map(|(_, index)| index);
        assert!(first.is_none_or(|at| self.units()[crate::map::index(at)].owner == owner));
        assert!(first.is_none_or(|at| at < self.unit_count), "a slot of the table");
        first
    }

    /// The place (its stamp and slot) of the airport behind the place `last` in `owner`'s
    /// control of `kind`, the first one's without one: walking the control's list.
    pub(crate) fn airport_after(&self, owner: u8, kind: i32, last: Option<Place>) -> Option<Place> {
        let serving = self.airports().filter(|(_, u)| {
            u.owner == owner
                && self.class_of(u).airport
                && self.class_of(u).air_traffic_kind == kind
                && self.in_air_control(u)
        });
        let places = serving.map(World::joined_place);
        let next = places.filter(|place| last.is_none_or(|last| *place > last)).min();
        assert!(next.is_none_or(|(_, at)| at < self.unit_count), "a slot of the table");
        assert!(last.is_none() || next > last || next.is_none(), "behind the last");
        next
    }

    /// Whether `airport` serves in the control `unit` asks: its owner's, of its class's kind.
    pub(crate) fn same_control(&self, unit: &Unit, airport: &Unit) -> bool {
        let same = unit.owner == airport.owner
            && self.class_of(unit).air_traffic_kind == self.class_of(airport).air_traffic_kind;
        assert!(!same || unit.owner == airport.owner, "one player's");
        assert!(usize::from(unit.owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        same
    }

    /// The next airport to update after `last`, over the airports with an airplane queued: the
    /// players in order, each player's kinds in order, each kind's airports in order. `last`
    /// is what this returned before, with its sort key.
    pub(crate) fn next_control(
        &self,
        last: Option<(u8, i32, Place)>,
    ) -> Option<((u8, i32, Place), u32)> {
        let next = self
            .air_queues
            .all()
            .iter()
            .filter_map(|place| self.airport_index(Some(place.airport)))
            .map(|at| {
                let airport = &self.units()[crate::map::index(at)];
                let kind = self.class_of(airport).air_traffic_kind;
                ((airport.owner, kind, World::joined_place((at, airport))), at)
            })
            .filter(|(key, _)| last.is_none_or(|l| *key > l))
            .min();
        assert!(next.is_none_or(|(key, at)| key.2.1 == at), "the airport's own key");
        assert!(next.is_none_or(|(_, at)| at < self.unit_count), "a slot of the table");
        next
    }
}

#[cfg(test)]
mod tests;

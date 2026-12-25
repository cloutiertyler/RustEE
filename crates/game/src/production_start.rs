//! The two tests `StartNextProduction` (005ef9ff) makes of a building's front item besides
//! `CanBuildTech` (`crate::can_build`), `notes/players.md` 9.8 and `notes/economy.md` 4.2,
//! read with the code **[sure unless marked]**:
//!
//! - **An item no longer available** (its node's slot 1 false: researched elsewhere, obsolete,
//!   disabled by a trigger) is dropped from the front. While the new front is unavailable too
//!   it goes on: each dropped item is refunded in full (slot 17, `RefundCost` 005546f5, with
//!   the factor 1.0) only when the queue still holds an item after it, so the **last** item
//!   dropped from a queue it empties is not refunded (the loop's `break` comes before the
//!   refund). Then the new front is tried from the start.
//! - **The air traffic room**: a unit whose class has an air traffic kind (`+0x28`, `dbobjects`
//!   0x344) and is not of unit class 21 starts only while its population (`+0x558`) is within
//!   the room its owner's control of that kind has left (`ATC+0x18 − ATC+0x1c`, signed): the
//!   kind's airports' and carriers' transport capacities less its airplanes' populations
//!   (`notes/actions.md` 11.1). Otherwise it waits at the front, as the population does.
//! - **An item with no build time** is lost as it starts ([`World::lose_untimed`]).

use crate::units::Item;
use crate::world::World;

/// The unit class the air traffic room never holds back (`+0x4b4` = 0x15).
const ROOMLESS_UNIT_CLASS: i32 = 0x15;
/// Queued items a drop passes at most: the longest queue.
const DROPS_MAX: usize = crate::queues::QUEUE_MAX + 1;

impl World<'_> {
    /// `StartNextProduction`'s drop for the building at `index`: the unavailable items at the
    /// front are dropped, each refunded while an item is left behind it. Returns whether an
    /// item is left to start.
    pub(crate) fn drop_unavailable(&mut self, index: u32) -> bool {
        assert!(index < self.unit_count, "a slot in use");
        let owner = self.units[crate::map::index(index)].owner;
        for _ in 0..DROPS_MAX {
            let building = self.units[crate::map::index(index)];
            if building.queue_length == 0 {
                return false;
            }
            let item = self.queue(&building)[0];
            if self.item_available(owner, item) {
                return true;
            }
            if let Item::Research(position) = self.queue_remove(index, 0) {
                self.research_stays_shut(owner, position);
            }
            if self.units[crate::map::index(index)].queue_length == 0 {
                return false;
            }
            self.refund_item((owner, building.class), item);
        }
        unreachable!("a queue is at most {} long", crate::queues::QUEUE_MAX)
    }

    /// Tech `position` left one of `owner`'s queues with no refund: dropped, or done
    /// ([`World::finish_research`]). Queueing it cleared its node's
    /// "may be queued" byte (`+0x1d`, 005e8908), and neither the drop nor `RefundCost` (005546f5)
    /// sets it again, as cancelling or losing the building does: so the player can never queue it
    /// again. An epoch ordered before its buildings stand is lost so, unlike what a player would
    /// expect; the interface never offers it, but an order may come late. If a cancel at another
    /// building had opened the node ([`World::research_open_again`]), it stays open.
    ///
    /// A research a new building's sharing takes off its queue is lost so too
    /// (`World::distribute_training`).
    pub(crate) fn research_stays_shut(&mut self, owner: u8, position: u16) {
        assert!(usize::from(position) < self.rules.techs.len(), "a tech of the rules");
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        self.shut[usize::from(owner)][usize::from(position) / 64] |= 1 << (position % 64);
        assert!(self.tech_shut(owner, position), "shut");
    }

    /// The front item of building `index` starts with no build time (the garrison upgrades'
    /// techs 1307 to 1309, which a computer player researches at random), and so is lost.
    /// `StartNextProduction` (005ef9ff) takes it off the waiting items and sets the timer
    /// (`+0x27c`) to its time, 0, by which `UpdateProduction` (00624df8, `< 1`) has nothing to
    /// count down and `StartNextProductionIfIdle` (006055bb) starts the next item over it. It is
    /// never researched, and its node stays shut as a dropped one's does.
    ///
    /// Not kept **[port]**: it stays the item in production (`+0x25c`) until another starts, so
    /// a building killed or cancelled before that opens the node again (005e94c1, 005ef6a7).
    pub(crate) fn lose_untimed(&mut self, index: u32) {
        let building = self.units[crate::map::index(index)];
        assert!(building.queue_length > 0, "an item that starts");
        assert_eq!(building.production_milliseconds, 0, "nothing under way");
        if let Item::Research(position) = self.queue_remove(index, 0) {
            self.research_stays_shut(building.owner, position);
        }
    }

    /// Whether the node of `item` is available to `owner` (node slot 1); an empty item or one
    /// whose tech is missing passes.
    fn item_available(&self, owner: u8, item: Item) -> bool {
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let tech = match item {
            Item::Unit(class) => {
                crate::techs::find(self.rules.techs, self.kind(owner, class).tech_id).copied()
            }
            Item::Research(at) => self.rules.techs.get(usize::from(at)).copied(),
            Item::Empty => None,
        };
        // `EETechTreeNode::IsAvailable` (005bef72) and an epoch's (005bd994) refuse a tech that
        // makes nothing (the record's `+0x7c` clear) once it is researched (node `+4`): one
        // queued twice is dropped here when its turn comes.
        let done = matches!(item, Item::Research(at) if self.researched(owner, at));
        let available = tech.is_none_or(|t| self.available(owner, &t) && !done);
        assert!(available || tech.is_some(), "only a tech can be unavailable");
        available
    }

    /// `RefundCost(node, producer, 1.0)`: `item`'s price at the building's object `producer`
    /// back to `owner` through its cost hook.
    fn refund_item(&mut self, (owner, producer): (u8, u16), item: Item) {
        let price = match item {
            Item::Unit(class) => {
                let tech_id = self.kind(owner, class).tech_id;
                let Some(tech) = crate::techs::find(self.rules.techs, tech_id).copied() else {
                    return;
                };
                self.price_at(owner, class, &tech, Some(producer))
            }
            Item::Research(at) => {
                let Some(tech) = self.rules.techs.get(usize::from(at)).copied() else { return };
                self.research_price_at(owner, &tech, Some(producer))
            }
            Item::Empty => return,
        };
        let price = self.adjusted(owner, &price);
        self.give_back(owner, &price);
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    }

    /// Whether `item` fits its owner's air traffic room, as production starts: always for a
    /// research, a class with no air traffic kind, or one of unit class 21.
    pub(crate) fn air_room_allows(&self, owner: u8, item: Item) -> bool {
        let Item::Unit(class) = item else { return true };
        let kind = *self.kind(owner, class);
        if kind.air_traffic_kind == 0 || kind.unit_class == ROOMLESS_UNIT_CLASS {
            return true;
        }
        let (room, used) = self.air_traffic_totals(owner, kind.air_traffic_kind);
        let allows = i64::from(kind.population) <= room - used;
        assert!(kind.air_traffic_kind != 0, "a class that asks");
        assert!(!allows || room - used >= i64::from(kind.population), "room left when it fits");
        allows
    }

    /// `owner`'s air traffic control of `kind`: its finished airports and carriers' transport
    /// capacity (`ATC+0x18`, `FUN_005428b2`; a sunk carrier's until its owner's upkeep,
    /// [`World::in_air_control`]) and its airplanes' population (`ATC+0x1c`), each with what its
    /// file's word had besides (`crate::traffic_load`), so either can be below 0.
    pub(crate) fn air_traffic_totals(&self, owner: u8, kind: i32) -> (i64, i64) {
        let (room, used) = self.air_traffic_derived(owner, kind);
        let [more_room, more_used] = self.air_loaded.of(owner, kind);
        assert!(room <= 1_000_000 && used <= 1_000_000, "bounded by the unit count");
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        (i64::from(room) + i64::from(more_room), i64::from(used) + i64::from(more_used))
    }

    /// The totals of `owner`'s control of `kind` as its airports and living airplanes make them.
    pub(crate) fn air_traffic_derived(&self, owner: u8, kind: i32) -> (u32, u32) {
        let (mut room, mut used) = (0u32, 0u32);
        for (_, unit) in self.owned_units(owner) {
            let class = self.kind(unit.owner, unit.class);
            if class.air_traffic_kind != kind {
                continue;
            }
            if self.air_queues.leaving == Some(unit.id) {
                // Its room is off the total before its landings are sent on (0054401a).
                continue;
            }
            if self.in_air_control(unit) {
                room = room.saturating_add(class.transport_capacity);
            } else if unit.alive
                && crate::physics::model(class.unit_class) == crate::physics::Model::Airplane
            {
                used = used.saturating_add(class.population);
            }
        }
        assert!(used == 0 || self.units().iter().any(|u| u.owner == owner), "its airplanes");
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        (room, used)
    }
}

#[cfg(test)]
mod tests {
    use crate::units::Item;
    use crate::world::tests::Fixture;

    /// Two items queued, the front one's tech obsolete: it is dropped and refunded, as an item
    /// is left behind it; then the second, made obsolete too, is dropped from the queue it
    /// empties and not refunded.
    #[test]
    fn an_unavailable_front_item_is_dropped_and_refunded_unless_last() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let class = 2u16;
        let tech = *crate::techs::find(world.rules.techs, world.kind(0, class).tech_id).unwrap();
        let town = world.spawn(0, 4, 7.5, 6.5, None).unwrap();
        let index = world.index_of(town).unwrap();
        world.queue_insert(index, 0, Item::Unit(class));
        world.queue_insert(index, 1, Item::Unit(class));
        assert!(world.drop_unavailable(index), "an available front stays");
        assert_eq!(world.units[crate::map::index(index)].queue_length, 2);
        world.obsolete_tech(0, tech.id);
        let before = world.players[0].stockpile;
        let price = world.adjusted(0, &world.price(0, class, &tech));
        assert!(!world.drop_unavailable(index), "both dropped");
        assert_eq!(world.units[crate::map::index(index)].queue_length, 0);
        let after = world.players[0].stockpile;
        for slot in 0..after.len() {
            assert_eq!(after[slot], before[slot] + price[slot], "one refund, not two");
        }
    }

    /// A research ordered while its node is not available waits its turn, is dropped then, and is
    /// refused ever after, unpaid, as NeoEE refused an epoch
    /// ordered before its buildings stood in a live game (Land5, tick 4650).
    #[test]
    fn a_research_dropped_at_its_turn_is_never_queued_again() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let town = world.spawn(0, 4, 7.5, 6.5, None).unwrap();
        let index = world.index_of(town).unwrap();
        let researched = |t: &crate::techs::Tech| t.object < 0 && t.produced_by(4);
        let position = world.rules.techs.iter().position(researched).unwrap();
        let tech = world.rules.techs[position];
        let position = u16::try_from(position).unwrap();
        world.players[0].stockpile = [1_000_000; crate::world::STOCKPILE_SLOTS];
        world.obsolete_tech(0, tech.id);
        world.research_at(0, index, tech.id);
        assert_eq!(world.units[crate::map::index(index)].queue_length, 1, "taken unasked");
        assert!(!world.drop_unavailable(index), "dropped");
        assert!(world.research_queued(0, position), "still shut");
        let before = world.players[0].stockpile;
        world.research_at(0, index, tech.id);
        assert_eq!(world.units[crate::map::index(index)].queue_length, 0, "refused");
        assert_eq!(world.players[0].stockpile, before, "nothing paid");
        assert!(!world.research_queued(1, position), "another player's is open");
    }

    /// A research with no build time, a citizen behind it: the building's first turn takes the
    /// research off the queue without researching it, the second starts the citizen, and the
    /// research is refused from then on (NeoEE lost tech 1308 so in a computer player's Town
    /// Center, which left it among the candidates of the next epoch).
    #[test]
    fn a_research_with_no_build_time_is_lost_as_it_starts() {
        let mut fixture = Fixture::new();
        let researched = |t: &crate::techs::Tech| t.object < 0 && t.produced_by(4);
        let at = fixture.techs.iter().position(researched).unwrap();
        fixture.techs[at].build_milliseconds = 0;
        let mut world = fixture.world(3);
        world.players[0].stockpile = [1_000_000; crate::world::STOCKPILE_SLOTS];
        let town = world.spawn(0, 4, 7.5, 6.5, None).unwrap();
        let index = world.index_of(town).unwrap();
        let tech = world.rules.techs[at];
        let position = u16::try_from(at).unwrap();
        world.research_at(0, index, tech.id);
        world.train_at(0, index, 2);
        assert_eq!(world.units[crate::map::index(index)].queue_length, 2, "both queued");
        world.produce(index);
        let building = world.units[crate::map::index(index)];
        assert_eq!((building.queue_length, building.production_milliseconds), (1, 0), "lost");
        world.produce(index);
        assert!(world.units[crate::map::index(index)].production_milliseconds > 0, "the next");
        assert!(!world.researched(0, position), "never researched");
        world.research_at(0, index, tech.id);
        assert_eq!(world.units[crate::map::index(index)].queue_length, 1, "refused");
    }

    /// An airplane class of air traffic kind 1 waits without an airport of that kind, and a
    /// class of unit class 21 never does.
    #[test]
    fn an_airplane_waits_for_air_traffic_room() {
        let mut fixture = Fixture::new();
        fixture.classes[2].air_traffic_kind = 1;
        fixture.classes[2].population = 1;
        let world = fixture.world(3);
        assert_eq!(world.air_traffic_totals(0, 1), (0, 0));
        assert!(!world.air_room_allows(0, Item::Unit(2)), "no airport: no room");
        assert!(world.air_room_allows(0, Item::Unit(4)), "no kind: no test");
        assert!(world.air_room_allows(0, Item::Research(0)), "research asks nothing");
        let mut fixture = Fixture::new();
        fixture.classes[2].air_traffic_kind = 1;
        fixture.classes[2].unit_class = 0x15;
        let world = fixture.world(3);
        assert!(world.air_room_allows(0, Item::Unit(2)), "unit class 21 is never held");
    }
}

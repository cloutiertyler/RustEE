//! A saved building's production into a loaded one (`EEComplexUnit::Restore` 005e191d steps 1
//! and 5, then `ResolveReferences` 005e6024, 005e6640 to 005e673e, read from the disassembly)
//! **[sure]**.
//!
//! The record holds the waiting items' tech ids (the vector `+0x4c`, step 1's first list), the
//! item in production (`+0x25c`, 100000 for none) and its milliseconds left (`+0x27c`).
//! Resolving them against the owner's tree:
//!
//! - an item in production whose id the tree lacks becomes none, and with none the timer is 0;
//! - **an item in production with no time left is never finished**: `UpdateProduction`
//!   (00624df8) counts down only a timer of 1 or more, and the next item starts over it. A tech
//!   with no build time (the garrison upgrades' 1307 to 1309, which computer players research at
//!   random) stays so in `+0x25c` until the building makes something else, and a save holds it.
//!   The port lets go of it, its node shut, as in play (`World::lose_untimed`);
//! - an item in production that makes no object clears its node's "may be queued" byte
//!   (`+0x1d`), as queueing it did;
//! - **a waiting item stays only when it makes an object.** One that makes none (a research, an
//!   epoch) clears its node's `+0x1d` and is *not* put back in the new vector, and an id the
//!   tree lacks goes too. So a game the original loads has lost its waiting researches, what
//!   they cost, and the right to queue them: nothing sets the byte again but a refund, and a
//!   tech in no queue is never refunded. (The byte is not saved, so saving and loading once
//!   more opens them again.)
//!
//! The port keeps the byte as [`World::shut`] for those techs alone; for a tech in a queue it
//! is the queue itself (`World::research_queued`).
//!
//! The weapon mount the next shot leaves from (`+0x2e8`, step 5's word 28) is sorted out there
//! too: one past the mounts its animation has (the list `graphic+0x114`) becomes the first.
//!
//! A citizen's `+0x25c` holds what its build goal raises (`ResolveReferences` copies the goal's
//! `+0x48` there), which is no production, so citizens are passed over.

use crate::queues::QUEUE_MAX;
use crate::units::{CITIZEN_CLASS, FISHING_BOAT_CLASS, Item, Unit};
use crate::world::World;
use scenario::players_fields::ComplexUnit;

/// The word `+0x25c` holds with nothing in production (`SetCurrentProduction` 005f077c).
const NOTHING: u32 = 100_000;

/// A unit's production as the port keeps it, read from its record.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Production {
    items: [Item; QUEUE_MAX],
    count: usize,
    /// The milliseconds left on the first item, 0 when none is in production.
    pub(crate) milliseconds: i32,
}

impl Production {
    pub(crate) fn items(&self) -> &[Item] {
        let items = &self.items[..self.count];
        assert!(items.iter().all(|item| *item != Item::Empty), "only items wait");
        assert!(self.milliseconds == 0 || !items.is_empty(), "a timer runs on an item");
        items
    }

    fn push(&mut self, item: Item) {
        assert!(item != Item::Empty, "an item");
        assert!(self.count < QUEUE_MAX, "the load refuses a longer queue (`crate::load_room`)");
        self.items[self.count] = item;
        self.count += 1;
        assert!(self.count <= QUEUE_MAX, "the bound kept");
    }
}

/// What [`World::restore_production`] put back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Given {
    pub(crate) items: u32,
    /// Waiting researches the load lost, as the original's does.
    pub(crate) shut: u32,
}

impl World<'_> {
    /// The item of the tech `id` in the rules: the unit it makes, or the research itself;
    /// `None` for an id the rules lack or whose class they lack.
    fn item_of_tech(&self, id: u32) -> Option<Item> {
        let id = i32::try_from(id).ok()?;
        let position = self.rules.techs.binary_search_by_key(&id, |t| t.id).ok()?;
        let object = self.rules.techs[position].object;
        let item = if object < 0 {
            Item::Research(u16::try_from(position).expect("under TECH_COUNT_MAX"))
        } else {
            let class = u16::try_from(object).ok()?;
            let present = self.rules.classes.get(usize::from(class)).is_some_and(|c| c.present);
            present.then_some(Item::Unit(class))?
        };
        assert!(item != Item::Empty, "an item for a tech");
        assert_eq!(self.rules.techs[position].id, id, "the tech asked for");
        Some(item)
    }

    /// The production a record of one of `unit_class`'s units leaves after its references
    /// resolve, each waiting research it loses handed to `lost` by its place in the rules.
    pub(crate) fn production_of(
        &self,
        unit_class: i32,
        saved: &ComplexUnit<'_>,
        lost: &mut dyn FnMut(u16),
    ) -> Production {
        let mut production =
            Production { items: [Item::Empty; QUEUE_MAX], count: 0, milliseconds: 0 };
        if [CITIZEN_CLASS, FISHING_BOAT_CLASS].contains(&unit_class) {
            return production;
        }
        let current = saved.words_210[ComplexUnit::PRODUCTION_AT];
        if let Some(item) = (current != NOTHING).then(|| self.item_of_tech(current)).flatten() {
            let milliseconds =
                i32::from_ne_bytes(saved.words_210[ComplexUnit::PRODUCTION_TIMER_AT].to_ne_bytes());
            if milliseconds > 0 {
                production.push(item);
                production.milliseconds = milliseconds;
            } else if let Item::Research(position) = item {
                lost(position);
            }
        }
        for id in saved.production.iter() {
            match self.item_of_tech(id) {
                Some(item @ Item::Unit(_)) => production.push(item),
                Some(Item::Research(position)) => lost(position),
                _ => {}
            }
        }
        assert!(production.count <= QUEUE_MAX, "a bounded queue");
        assert!(production.milliseconds >= 0, "a timer that runs down");
        production
    }

    /// The weapon mount `unit` fires from next by its record: the first for one past those its
    /// animation has.
    pub(crate) fn mount_of(&self, unit: &Unit, saved: &ComplexUnit<'_>) -> u8 {
        let count = self.mount_count(unit);
        let mount = Some(saved.words_210[ComplexUnit::MOUNT_AT]).filter(|mount| *mount < count);
        let mount = mount.and_then(|mount| u8::try_from(mount).ok()).unwrap_or(0);
        assert!(mount == 0 || u32::from(mount) < count, "a mount of the animation");
        mount
    }

    /// Gives unit `index` its record's production in place of whatever it holds, and the mount
    /// it fires from next.
    pub(crate) fn restore_production(&mut self, index: u32, saved: &ComplexUnit<'_>) -> Given {
        let at = crate::map::index(index);
        self.units[at].weapon_mount = self.mount_of(&self.units[at], saved);
        let (owner, unit_class) = (self.units[at].owner, self.class_of(&self.units[at]).unit_class);
        let mut given = Given::default();
        let mut shut = self.shut[usize::from(owner)];
        let production = self.production_of(unit_class, saved, &mut |position| {
            shut[usize::from(position) / 64] |= 1 << (position % 64);
            given.shut += 1;
        });
        self.shut[usize::from(owner)] = shut;
        self.queue_clear(index);
        for (place, item) in production.items().iter().enumerate() {
            self.queue_insert(index, place, *item);
            given.items += 1;
        }
        let begun = self.units[at].queue_length > 0;
        self.units[at].production_milliseconds = if begun { production.milliseconds } else { 0 };
        assert_eq!(usize::from(self.units[at].queue_length), crate::map::index(given.items));
        assert!(given.items == 0 || self.units[at].alive, "a living unit's queue");
        given
    }

    /// Gives body `index` the unit its record has in production, which stands there until the
    /// body is deleted (`World::ruin_keeps_production`). Returns whether it had one.
    pub(crate) fn restore_ruin_production(&mut self, index: u32, saved: &ComplexUnit<'_>) -> bool {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive, "a body");
        let production = self.production_of(self.class_of(&unit).unit_class, saved, &mut |_| {});
        let front = production.items().first().copied();
        let begun = production.milliseconds > 0 && unit.queue_length == 0;
        let Some(item @ Item::Unit(_)) = front.filter(|_| begun) else { return false };
        self.queue_insert(index, 0, item);
        self.units[crate::map::index(index)].production_milliseconds = production.milliseconds;
        assert_eq!(self.units[crate::map::index(index)].queue_length, 1, "it alone");
        true
    }

    /// Whether the load shut tech `position`'s queueing for `player` ([`World::shut`]).
    pub(crate) fn tech_shut(&self, player: u8, position: u16) -> bool {
        assert!(usize::from(position) < self.rules.techs.len(), "a tech of the rules");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        self.shut[usize::from(player)][usize::from(position) / 64] >> (position % 64) & 1 == 1
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::NOTHING;
    use crate::units::Item;
    use crate::world::tests::Fixture;
    use scenario::persist::{Field, List};
    use scenario::players_fields::ComplexUnit;

    /// A town centre's record with a unit in production, then a research, two units and an
    /// unknown id waiting: the units come back behind the one in production with its timer, the
    /// research is lost and can be queued no more, and the unknown id is gone
    /// (`ResolveReferences` 005e6024). The same record with nothing in production leaves the
    /// first unit waiting with no timer.
    #[test]
    fn a_building_takes_back_its_units_and_loses_its_waiting_researches() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let town = world.spawn(1, 4, 7.5, 6.5, None).unwrap();
        let index = world.index_of(town).unwrap();
        let unit = world.kind(1, 2).tech_id;
        let research = world
            .rules
            .techs
            .iter()
            .position(|t| t.object < 0 && !t.is_epoch() && t.produced_by(4))
            .expect("the fixture's town centre researches");
        let tech = world.rules.techs[research].id;
        let position = u16::try_from(research).unwrap();
        let word = |id: i32| u32::try_from(id).unwrap();
        let mut bytes = [0u8; 16];
        let mut saved = ComplexUnit::blank();
        let waiting = [word(tech), word(unit), word(unit), 99_999];
        saved.production = List::encode(&waiting, &mut bytes).unwrap();
        saved.words_210[ComplexUnit::PRODUCTION_AT] = word(unit);
        saved.words_210[ComplexUnit::PRODUCTION_TIMER_AT] = 1234;
        assert!(!world.research_queued(1, position), "open before");
        let given = world.restore_production(index, &saved);
        assert_eq!((given.items, given.shut), (3, 1));
        let building = *world.unit(town).unwrap();
        assert_eq!(world.queue(&building), &[Item::Unit(2); 3]);
        assert_eq!(building.production_milliseconds, 1234);
        assert!(world.research_queued(1, position), "shut");
        // The same record on a body: only the unit it was making stands there.
        let other = world.spawn(1, 4, 9.5, 9.5, None).unwrap();
        let ruin = world.index_of(other).unwrap();
        world.unit_mut(ruin).hit_points = 0;
        world.kill(ruin);
        assert!(world.restore_ruin_production(ruin, &saved), "it was making one");
        let body = world.units()[crate::map::index(ruin)];
        assert_eq!(
            (world.queue(&body), body.production_milliseconds),
            (&[Item::Unit(2)][..], 1234)
        );
        assert!(!world.research_queued(0, position), "for its owner alone");
        world.set_stockpile(1, [0, 0, 9999, 9999, 9999, 9999, 9999]);
        world.order_research(1, town, tech);
        assert_eq!(world.unit(town).unwrap().queue_length, 3, "refused");

        saved.words_210[ComplexUnit::PRODUCTION_AT] = NOTHING;
        let given = world.restore_production(index, &saved);
        assert_eq!(given.items, 2);
        assert_eq!(world.unit(town).unwrap().production_milliseconds, 0, "none begun");
    }

    /// A tech done through a queue is refused; one given free, as a starting epoch's are and
    /// every tech a file says is done (no save holds `+0x1d`), is paid for and waits (005e8908),
    /// once, as NeoEE took upgrades a player had from the start in the party's game of
    /// 2026-12-23. Its turn comes with a citizen behind it: it is dropped and refunded (005ef9ff),
    /// and never taken again.
    #[test]
    fn a_tech_given_free_is_queued_once_more() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let town = world.spawn(1, 4, 7.5, 6.5, None).unwrap();
        let done = |t: &crate::techs::Tech| t.object < 0 && !t.is_epoch() && t.produced_by(4);
        let at = world.rules.techs.iter().position(done).expect("a research of the town centre's");
        let (tech, position) = (world.rules.techs[at], u16::try_from(at).unwrap());
        let rich = [0, 0, 9999, 9999, 9999, 9999, 9999];
        world.set_stockpile(1, rich);
        world.finish_research(1, position);
        assert!(world.researched(1, position));
        world.order_research(1, town, tech.id);
        assert_eq!(world.unit(town).unwrap().queue_length, 0, "done in a queue: refused");
        assert_eq!(world.players[1].stockpile, rich, "and nothing paid");
        let mut fixture = Fixture::new();
        fixture.techs[at].costs = [0, 0, 25, 0, 0, 25, 0];
        let mut world = fixture.world(3);
        let tech = world.rules.techs[at];
        world.set_stockpile(0, rich);
        let town = world.spawn(0, 4, 7.5, 6.5, None).unwrap();
        let index = world.index_of(town).unwrap();
        assert!(world.grant(0, tech.id), "given free");
        world.order_research(0, town, tech.id);
        assert_eq!(world.unit(town).unwrap().queue_length, 1, "taken");
        let price = world.research_price_at(0, &tech, Some(4));
        assert!(price.iter().any(|p| *p > 0), "a price");
        let paid: [i32; 7] = core::array::from_fn(|r| rich[r] - price[r]);
        assert_eq!(world.players[0].stockpile, paid, "paid for");
        world.order_research(0, town, tech.id);
        assert_eq!(world.unit(town).unwrap().queue_length, 1, "its order shut the node");
        world.train_at(0, index, 2);
        let before = world.players[0].stockpile;
        assert!(world.drop_unavailable(index), "the citizen is left");
        let back: [i32; 7] = core::array::from_fn(|r| before[r] + price[r]);
        assert_eq!(world.players[0].stockpile, back, "refunded");
        world.order_research(0, town, tech.id);
        assert_eq!(world.unit(town).unwrap().queue_length, 1, "refused for good");
        assert_eq!(world.players[0].stockpile, back, "and nothing paid");
    }

    /// A building's record of `current` with `left` milliseconds and the `waiting` items,
    /// restored to the fixture's town centre; `then` sees the world and its slot.
    fn restored(
        current: u32,
        left: u32,
        waiting: &[u32],
        then: &mut dyn FnMut(&mut crate::world::World<'_>, u32),
    ) {
        let mut bytes = [0u8; 64];
        let mut saved = ComplexUnit::blank();
        saved.production = List::encode(waiting, &mut bytes[..4 * waiting.len()]).unwrap();
        (
            saved.words_210[ComplexUnit::PRODUCTION_AT],
            saved.words_210[ComplexUnit::PRODUCTION_TIMER_AT],
        ) = (current, left);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let center = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let index = world.index_of(center).unwrap();
        world.restore_production(index, &saved);
        then(&mut world, index);
    }

    /// A citizen in production with 250 ms left and two waiting: the queue holds the three, and
    /// the first stands beside the building once its time is up, not a whole build time later.
    #[test]
    fn a_saved_queue_goes_on_where_it_was() {
        restored(9000, 250, &[9000, 9000], &mut |world, index| {
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(world.queue(&unit), &[Item::Unit(2); 3]);
            assert_eq!(unit.production_milliseconds, 250);
            let before = world.unit_count;
            for _ in 0..6 {
                world.step();
            }
            assert_eq!(world.unit_count, before + 1, "made");
            assert_eq!(world.units()[crate::map::index(index)].queue_length, 2, "two left");
        });
    }

    /// A technology in production goes on, and is not queued twice; one with no time left is
    /// never researched (00624df8), can be queued no more, and leaves the citizen behind it to
    /// start. A tech the tree lacks in production is none.
    #[test]
    fn a_technology_in_production_goes_on() {
        restored(9100, 50, &[9000], &mut |world, index| {
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(world.queue(&unit).len(), 2);
            assert_eq!(unit.production_milliseconds, 50);
            let Item::Research(position) = world.queue(&unit)[0] else { panic!("a research") };
            assert!(world.research_queued(1, position), "queued");
            world.step();
            assert!(world.researched(1, position), "done");
        });
        restored(9100, 0, &[9000], &mut |world, index| {
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(world.queue(&unit), &[Item::Unit(2)], "the citizen alone");
            assert_eq!(unit.production_milliseconds, 0, "not begun");
            let at = world.rules.techs.iter().position(|t| t.id == 9100).unwrap();
            let position = u16::try_from(at).unwrap();
            assert!(world.research_queued(1, position), "shut");
            world.step();
            assert!(!world.researched(1, position), "never researched");
            let unit = world.units()[crate::map::index(index)];
            assert!(unit.production_milliseconds > 0, "the citizen starts");
        });
        restored(1234, 700, &[], &mut |world, index| {
            let unit = world.units()[crate::map::index(index)];
            assert!(world.queue(&unit).is_empty(), "nothing the tree lacks");
            assert_eq!(unit.production_milliseconds, 0);
        });
    }
}

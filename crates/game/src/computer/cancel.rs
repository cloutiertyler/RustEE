//! Taking unit requests back (`EECPUnitManager::CancelUnitRequests` 0048eb80, from
//! `EECPPersonnelRequest::CloseUnfilledSlots` 0048199a; `notes/computer_players.md` 3.4.2),
//! read in the decompilation and the disassembly (0048eb80..0048edd8).
//!
//! `CancelUnitRequests(object, count, group, region)` takes `count` units of `object` back:
//!
//! 1. Off the fourteen request lists, each from its front: an entry of the object, the group
//!    and the region shrinks by the **argument** count when its own is above it, which comes
//!    off the count left and off the units in training (`+0x13c`), else is erased, its whole
//!    count coming off both. The walk stops once nothing is left.
//! 2. With some left, off the producers' queues: for each producer class of the object's tech
//!    (node `+8 → +0x10`), each unit of its record in turn takes the tech off its waiting items
//!    while it holds one (`FUN_004928b7`, the item in production apart), one at a time
//!    (`FUN_005ef738(tech, 0)`: the first waiting copy, its price given back), each one less
//!    left and one less in training.
//! 3. What is still left comes off the demand (`RemoveDemand` 0048d050, `computer::demand`).
//!
//! The units in training are then held at 0 or more, and the cancel answers whether nothing is
//! left. Note that the requests' counts come off the units in training though `RequestUnits`
//! (0048fb70) added them to the requested (`+0x138`), and that an erased or shrunk request's
//! cost stays in the demand.
//!
//! `CloseUnfilledSlots` asks it once a slot of a personnel request that no unit filled: with
//! the request's group and region, then, when that leaves some, with the group and region of
//! the last request of the object the requests' walk finds (`GatherUnits` 0048f18f with the
//! screen at 00827a68, whose slot 1, 0048159d, keeps them): the group is the town a request
//! was filed for (`RequestUnits`' third word, the port's `spot`), the personnel request's
//! `+0x2c`. The original's lists are one per epoch, deques whose erase moves the nearer end;
//! `RequestUnits` merges a request into the first of its object in its list, so a list holds
//! one entry of an object and the walk's step over the entry after an erase never meets
//! another; the port's one list keeps the same entries.

use super::{Computer, Computers, REQUESTS_MAX};
use crate::units::Item;
use crate::world::World;

/// Units of a producer's record the queue pass looks at (port-only bound: the original walks the
/// record). Buildings take no population, so a player may have hundreds; 17 were seen.
const PRODUCERS_LISTED_MAX: usize = 4096;

impl Computers<'_> {
    /// `CancelUnitRequests` (0048eb80) for `count` units of `class` asked for by `group` in
    /// `region`. Returns whether all of them were taken back.
    pub(super) fn cancel_unit_requests(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (class, count): (u16, u32),
        (group, region): (u32, u16),
    ) -> bool {
        super::demand::settle(computer, world);
        // The entries' group is the town they were filed for (`RequestUnits`' third word), which
        // the port keeps as a word: a larger id names none of them.
        let mut left = count;
        if let Ok(town) = u16::try_from(group) {
            left = take_off_requests(computer, (class, count), (town, region), left);
        }
        if left != 0 {
            let Some(tech) = super::build::tech_of(world, class).copied() else {
                computer.in_training = computer.in_training.max(0);
                return false;
            };
            left = take_off_queues(computer, world, (class, &tech), left);
            super::demand::remove(computer, world, &tech, i32::try_from(left).unwrap_or(i32::MAX));
        }
        computer.in_training = computer.in_training.max(0);
        assert!(computer.in_training >= 0, "held at 0 or more");
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
        left == 0
    }

    /// `CloseUnfilledSlots` (0048199a) for a personnel request's one open slot of `class`: the
    /// cancel with the request's group and region (the island expansion's, 0 and 0), then, when
    /// that leaves some, with those of the last request of the class the walk meets, each
    /// epoch's list from its end, so the first entry: a list holds one of a class.
    pub(super) fn close_unfilled_slot(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        class: u16,
    ) {
        self.close_unfilled_slot_in(computer, world, (class, (0, 0)));
        assert!(computer.player != 0, "the world asks for nothing");
        assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
    }

    /// [`Self::close_unfilled_slot`] for a request made for town `group` (its `+0x2c`) in
    /// `region` (its `+0x28`).
    pub(super) fn close_unfilled_slot_in(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (class, (group, region)): (u16, (u32, u16)),
    ) {
        if !self.cancel_unit_requests(computer, world, (class, 1), (group, region)) {
            let (town, region) = gathered_place(computer, world, class);
            self.cancel_unit_requests(computer, world, (class, 1), (u32::from(town), region));
        }
        assert!(computer.in_training >= 0, "held at 0 or more");
        assert!(computer.player != 0, "the world asks for nothing");
    }
}

/// The town and region `CloseUnfilledSlots` asks with again: those of the request of `class`
/// that `GatherUnits` (0048f18f) meets, (0, 0) for none. It walks only the lists of the epochs
/// from the tree's starting one to its highest (0048f21f, `+0x4e8` to `+0x4ec`), so a request
/// for a class of an epoch before the start is not met. It then walks what every building of
/// the player's has in production and waiting (0048f296..0048f39c), each shown to the same
/// screen as an entry with no town and no region: one of the class there leaves (0, 0) for the
/// place, whatever the lists said.
fn gathered_place(computer: &Computer, world: &World<'_>, class: u16) -> (u16, u16) {
    let live = &computer.requests[..usize::from(computer.request_count)];
    let walked = super::defense::walked(world, computer.player, class);
    let met = live.iter().find(|r| walked && !r.building && r.class == class);
    let coming = world.items_coming(computer.player).any(|item| item == Item::Unit(class));
    let place = met.filter(|_| !coming).map_or((0, 0), |r| r.spot);
    assert!(walked || place == (0, 0), "a list of the walk");
    assert!(!coming || place == (0, 0), "the production is walked last");
    assert!(met.is_some() || place == (0, 0), "a request's place");
    place
}

/// Step 1: the request entries of `class` filed at `spot` (the town and the region), from the
/// front; the count left.
fn take_off_requests(
    computer: &mut Computer,
    (class, count): (u16, u32),
    spot: (u16, u16),
    mut left: u32,
) -> u32 {
    let mut at = 0usize;
    for _ in 0..REQUESTS_MAX {
        if left == 0 || at >= usize::from(computer.request_count) {
            break;
        }
        let request = computer.requests[at];
        if request.building || request.class != class || request.spot != spot {
            at += 1;
            continue;
        }
        let own = u32::from(request.count);
        if count < own {
            computer.requests[at].count = u16::try_from(own - count).expect("smaller");
            left = left.wrapping_sub(count);
            computer.in_training = computer.in_training.wrapping_sub(count_word(count));
            at += 1;
        } else {
            left = left.wrapping_sub(own);
            computer.in_training = computer.in_training.wrapping_sub(count_word(own));
            super::build::remove(computer, at);
        }
    }
    assert!(at <= REQUESTS_MAX, "within the list");
    assert!(usize::from(computer.request_count) <= REQUESTS_MAX, "a bounded list");
    left
}

/// A count as the original's signed word.
fn count_word(count: u32) -> i32 {
    let word = i32::from_ne_bytes(count.to_ne_bytes());
    assert_eq!(word.to_ne_bytes(), count.to_ne_bytes(), "the same bits");
    word
}

/// Step 2: the waiting items of the producers' records, one at a time; the count left.
fn take_off_queues(
    computer: &mut Computer,
    world: &mut World<'_>,
    (class, tech): (u16, &crate::techs::Tech),
    mut left: u32,
) -> u32 {
    let player = computer.player;
    for producer in tech.producers[..usize::from(tech.producer_count)].iter().copied() {
        let Ok(producer) = u16::try_from(producer) else { continue };
        if left == 0 {
            break;
        }
        let mut listed = [0u32; PRODUCERS_LISTED_MAX];
        let mut count = 0usize;
        for id in world.record(player, producer) {
            crate::room::push("producers of a class", &mut listed, &mut count, id);
        }
        for id in listed[..count].iter().copied() {
            if left == 0 {
                break;
            }
            for _ in 0..crate::queues::ITEMS_MAX {
                if !world.dequeue_waiting(id, class) {
                    break;
                }
                left -= 1;
                computer.in_training = computer.in_training.wrapping_sub(1);
                if left == 0 {
                    break;
                }
            }
        }
    }
    assert!(usize::from(tech.producer_count) <= crate::techs::PRODUCERS_MAX, "bounded");
    assert!(player != 0, "the world trains nothing");
    left
}

impl World<'_> {
    /// `FUN_005ef738(tech, 0)` where `FUN_004928b7` found the tech among unit `id`'s waiting
    /// items: the first waiting copy of `class` leaves the queue (the item in production, a
    /// started front, stays), its price at the building's own, through the player's cost hook,
    /// given back (`RefundCost`). Returns whether one was there.
    pub(crate) fn dequeue_waiting(&mut self, id: u32, class: u16) -> bool {
        let Some(index) = self.index_of(id) else { return false };
        let unit = self.units()[crate::map::index(index)];
        let started = usize::from(unit.production_milliseconds != 0 && unit.queue_length > 0);
        let queued = self.queue(&unit);
        let Some(at) = (started..queued.len()).find(|i| queued[*i] == Item::Unit(class)) else {
            return false;
        };
        let Some(tech) = super::build::tech_of(self, class).copied() else { return false };
        let length = queued.len();
        let price = self.price_at(unit.owner, class, &tech, Some(unit.class));
        let refund = self.adjusted(unit.owner, &price);
        self.queue_remove(index, at);
        self.give_back(unit.owner, &refund);
        assert!(at >= started, "a waiting item");
        assert_eq!(
            usize::from(self.units()[crate::map::index(index)].queue_length),
            length - 1,
            "one fewer"
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::units::Item;
    use crate::world::tests::Fixture;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// `CancelUnitRequests` (0048eb80): a request of three citizens shrinks by the count asked
    /// when its own is above it, and is erased when not, each taking its count off the units in
    /// training; the citizen's cost stays in the demand. With no request left, the town
    /// center's two waiting citizens are taken off its queue one at a time, their price given
    /// back, and the one still left comes off the demand; the units in training are held at 0.
    #[test]
    fn a_cancel_takes_requests_then_queues_then_demand() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        fixture.classes[2].population = 1;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(5);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let town = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let mut computer = computers.computer(&world, 1);
        let food = world.rules.techs.iter().find(|t| t.object == 2).unwrap().costs[2];
        assert!(food > 0, "the citizen costs food");
        assert!(computers.request_units(&mut computer, &world, (2, 3)), "a town center records");
        assert_eq!(computer.demand[0], 3 * food, "three asked for");
        computer.in_training = 5;
        let cancel = |computer: &mut super::Computer, world: &mut crate::world::World<'_>, n| {
            computers.cancel_unit_requests(computer, world, (2, n), (0, 0))
        };
        assert!(cancel(&mut computer, &mut world, 1), "shrunk");
        assert_eq!((computer.request_count, computer.requests[0].count), (1, 2));
        assert_eq!(computer.in_training, 4, "one less in training");
        assert!(cancel(&mut computer, &mut world, 2), "erased");
        assert_eq!(computer.request_count, 0, "none left");
        assert_eq!(computer.in_training, 2, "its whole count off");
        assert_eq!(computer.demand[0], 3 * food, "the requests' cost stays");
        world.player_state_mut(1).stockpile[2] = 100;
        world.order_train(1, town, 2);
        world.order_train(1, town, 2);
        let paid = world.player(1).unwrap().stockpile[2];
        assert_eq!(world.queue(world.unit(town).unwrap()), &[Item::Unit(2), Item::Unit(2)]);
        assert!(!cancel(&mut computer, &mut world, 3), "one left over");
        assert!(world.queue(world.unit(town).unwrap()).is_empty(), "both taken off");
        assert_eq!(world.player(1).unwrap().stockpile[2], paid + 2 * food, "given back");
        assert_eq!(computer.in_training, 0, "two off");
        assert_eq!(computer.demand[0], 2 * food, "the one left off the demand");
        computer.in_training = 0;
        assert!(!cancel(&mut computer, &mut world, 1), "nothing to take");
        assert_eq!(computer.in_training, 0, "held at 0");
    }

    /// The request lists' step matches an entry's group too (0048eb80 compares `+8` with its
    /// third argument): an entry filed for town 7 is not taken by a cancel for no town, which
    /// goes on to the queues and the demand, and is by a cancel for town 7.
    #[test]
    fn a_cancel_takes_only_the_requests_of_its_town() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        fixture.classes[2].population = 1;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(5);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let mut computer = computers.computer(&world, 1);
        assert!(computers.request_units_at(&mut computer, &world, (2, 3), (7, 0)), "filed");
        assert_eq!(computer.requests[0].spot, (7, 0), "for town 7");
        computers.cancel_unit_requests(&mut computer, &mut world, (2, 1), (0, 0));
        assert_eq!((computer.request_count, computer.requests[0].count), (1, 3), "untouched");
        assert!(computers.cancel_unit_requests(&mut computer, &mut world, (2, 1), (7, 0)));
        assert_eq!((computer.request_count, computer.requests[0].count), (1, 2), "shrunk");
    }

    /// `CloseUnfilledSlots` (0048199a) for a place no request was filed for asks again with the
    /// town and region of the request `GatherUnits` (0048f18f) meets, which walks the epochs
    /// from the tree's starting one (`+0x4e8`): with the class's own epoch among them the
    /// request for town 7 gives one unit up, and with a later start it is not met.
    #[test]
    fn a_close_asks_again_where_the_request_was_filed() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for (later, left) in [(false, 2), (true, 3)] {
            let mut fixture = Fixture::sized(16);
            fixture.players = 3;
            fixture.classes[2].population = 1;
            fixture.classes[4].unit_class = 2;
            let mut world = fixture.world(5);
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world);
            world.spawn(1, 4, 8.5, 8.5, None).unwrap();
            let id = world.rules.techs.iter().find(|t| t.object == 2).unwrap().id;
            let epoch = crate::epochs::node_epoch(id).expect("an epoch's tech");
            world.starting_epochs[1] = if later { epoch + 1 } else { epoch };
            let mut computer = computers.computer(&world, 1);
            assert!(computers.request_units_at(&mut computer, &world, (2, 3), (7, 0)), "filed");
            computers.close_unfilled_slot_in(&mut computer, &mut world, (2, (9, 0)));
            assert_eq!(computer.requests[0].count, left, "a later start: {later}");
        }
    }

    /// The walk `CloseUnfilledSlots` (0048199a) takes the second place from goes on, after the
    /// request lists, through what the buildings have in production (0048f296), which has no
    /// town: with a unit of the class under way, the request for town 7 is not found again and
    /// keeps its count, as LAN game 442 showed for a ship at tick 8,921.
    #[test]
    fn a_unit_in_production_hides_where_the_request_was_filed() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for (under_way, left) in [(false, 2), (true, 3)] {
            let mut fixture = Fixture::sized(16);
            fixture.players = 3;
            fixture.classes[2].population = 1;
            fixture.classes[4].unit_class = 2;
            let mut world = fixture.world(5);
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            computers.start(&mut world);
            let town = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
            if under_way {
                world.player_state_mut(1).stockpile[2] = 100;
                world.order_train(1, town, 2);
                let index = world.index_of(town).unwrap();
                world.unit_mut(index).production_milliseconds = 500;
            }
            let mut computer = computers.computer(&world, 1);
            assert!(computers.request_units_at(&mut computer, &world, (2, 3), (7, 0)), "filed");
            computers.close_unfilled_slot_in(&mut computer, &mut world, (2, (9, 0)));
            assert_eq!(computer.requests[0].count, left, "one under way: {under_way}");
            let queued = world.queue(world.unit(town).unwrap()).len();
            assert_eq!(queued, usize::from(under_way), "the one under way stays");
        }
    }
}

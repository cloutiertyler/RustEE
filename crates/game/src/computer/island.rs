//! Island expansion (`EECPResourceManager` 0048a382, from `AssignGatherers`' mineral pass at
//! 0048aa03; `notes/computer_players.md` 3.3.8): on an island map, the free citizens on the
//! base's land are ferried to a mineral site elsewhere.
//!
//! The mineral pass, with a deficit left or the island timer due (`FUN_0043123a`: the map's
//! characteristics bit 0 and `+0xef0` passed) and a site of the type anywhere
//! (`FindMineralSite(type, 0, 1)`), takes every free citizen; those on the base's area
//! (`GetTileAreaId_00412f4c` of the base, every citizen when that is 0; `FUN_0041e111` of the
//! citizen) are listed, and with any listed the expansion runs:
//!
//! 1. The preferred transport (`TryPreferredTypeRequests` 0046d0ef); with none, nothing.
//! 2. A personnel request for one of it (`FUN_00482f68`, group 0, region 0), which its fill
//!    (`FUN_0048260c`) meets from the personnel's pool (the multimap by object id, the first of
//!    the class) or else asks the unit manager for (`OrderRequestedUnits`, `RequestUnits(class,
//!    1, 0, 0)`).
//! 3. Filled (`+0x38` 1): its unit is tagged (`+0x324` 0x46cd7), released from the request
//!    (`FUN_00482028`), and held by the player (slot 19, `+0x341` set, which the
//!    transport's next idle entry with at most one goal clears, `computer::idle_hook`, pooling
//!    it again), then loaded (`FUN_0048cc10`), which always answers yes, so the island
//!    timer is re-armed (`SetNextIslandExpansionTime` 0043deb4).
//!    Not filled: its open slot is closed (`CloseUnfilledSlots` 0048199a, `computer::cancel`).
//! 4. The request is deleted (`FUN_00482908`). Unfilled, with the transport's record under four
//!    units and none of it asked for (`FUN_0048e9d8`) or in a producer's queue
//!    (`FUN_0048ea2e`), one transport is asked for (`RequestUnits(class, 1, 0, 0)`).
//!
//! The load (`FUN_0048cc10`): an unload goal for the transport at the site's point
//! (`EEUGUnloadTransport(transport, x, y, 1)`, its point as given while nobody is aboard, else
//! asked at once: `unload_for_site`); a class refusing the point (`CanUnloadAtPoint_00615cbc`)
//! ends it there. Else the transport's goals are cleared and the unload goal queued; as many of
//! the listed citizens as its capacity holds (`+0x54c` over the first citizen's population,
//! `+0x558`) are listed in a load goal (`EEUGLoadTransport`) put in front, and each of them has
//! its goals cleared, a gather goal on the site queued (`EEUGGather(site, 0, 1)`) and the
//! load goal's clone put in front.
//! When the unload goal comes up, its activation (00615e6a) asks the point again for a
//! computer player's transport whose first occupant is a citizen or a fishing boat
//! ([`World::unload_reapproached`]).
//!
//! The personnel's pool is `computer::personnel`'s, which a held transport has left; the hold
//! is `Unit::computer_hold`. Stand-ins, each marked: the load is the
//! port's (`World::order_load`), and a boarding passenger's queued goals are the port's
//! boarding's (`World::board`).

use super::{Computer, Computers};
use crate::world::World;

/// The record size below which another transport is asked for.
const TRANSPORTS_FEW: u32 = 4;

impl Computers<'_> {
    /// The expansion (0048a382) of `citizens`, listed on the base's area, to mineral `site`.
    pub(super) fn expand_to_island(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        citizens: &[u32],
        site: u32,
    ) {
        assert!(!citizens.is_empty(), "somebody to ferry");
        let Some(class) = self.preferred_transport(computer, world) else { return };
        let player = computer.player;
        let record = world.record_size(player, class);
        let mut unfilled = true;
        if let Some(transport) = world.take_from_personnel(player, class) {
            world.hold_for_computer(transport);
            unfilled = false;
            load_for_island(world, player, citizens, transport, site);
            computer.island_ms = self.island_expansion_ms(world.now_milliseconds());
        } else {
            // The request's fill asks the unit manager for it, and its deletion takes it back.
            self.request_units(computer, world, (class, 1));
            self.close_unfilled_slot(computer, world, class);
        }
        if unfilled
            && record < TRANSPORTS_FEW
            && !requested(computer, class)
            && !in_production(world, player, class)
        {
            self.request_units(computer, world, (class, 1));
        }
        assert!(player != 0, "the world expands nowhere");
        assert!(unfilled || computer.island_ms != 0, "re-armed with a transport loaded");
    }
}

/// `FUN_0048e9d8`: whether a unit request of `class` is outstanding.
fn requested(computer: &Computer, class: u16) -> bool {
    let live = &computer.requests[..usize::from(computer.request_count)];
    let found = live.iter().any(|r| !r.building && r.class == class);
    assert!(live.len() <= super::REQUESTS_MAX, "a bounded list");
    assert!(!found || class != 0, "a class asked for");
    found
}

/// `FUN_0048ea2e`: whether a unit of a producer of `class`'s tech, in its record, has the
/// tech in production (`+0x25c`) or waiting.
pub(super) fn in_production(world: &World<'_>, player: u8, class: u16) -> bool {
    let Some(tech) = super::build::tech_of(world, class).copied() else { return false };
    let wanted = crate::units::Item::Unit(class);
    let producers = &tech.producers[..usize::from(tech.producer_count)];
    let found = producers.iter().filter_map(|p| u16::try_from(*p).ok()).any(|producer| {
        world
            .record(player, producer)
            .any(|id| world.unit(id).is_some_and(|u| world.queue(u).contains(&wanted)))
    });
    assert!(usize::from(tech.producer_count) <= crate::techs::PRODUCERS_MAX, "bounded");
    assert!(player != 0, "the world trains nothing");
    found
}

/// The load (`FUN_0048cc10`) of `citizens` onto `transport` for `site`.
fn load_for_island(world: &mut World<'_>, player: u8, citizens: &[u32], transport: u32, site: u32) {
    let (Some(host), Some(resource)) = (world.index_of(transport), world.unit(site).copied())
    else {
        return;
    };
    // The goal is made before the transport's queue is emptied, from where it stands.
    let Some(unload) = unload_for_site(world, host, world.anchor(&resource)) else { return };
    let Some(places) = places(world, transport, citizens[0]) else { return };
    let taken = usize::try_from(places).unwrap_or(0).min(citizens.len());
    world.clear_goals(host);
    // One load goal for them all, met from the set's first; each citizen's queue is cleared for
    // its clone, the gather goal behind it whatever island the site is on. The orders plan their
    // paths at once (PrepareToMove 8000 in the call, 005efcf0), so the head may already be a
    // waypoint: the load is asked of the order behind it. The original queues what follows
    // before the load, whatever becomes of it.
    let first = crate::behavior::loads::First::Clear;
    let _ = world.load_list(player, &citizens[..taken], transport, first);
    for citizen in citizens[..taken].iter().copied() {
        let Some(index) = world.index_of(citizen) else { continue };
        let order = world.units()[crate::map::index(index)].order_goal().target;
        let boards = matches!(order, crate::behavior::Target::Board { .. });
        if boards {
            let mode = crate::behavior::Mode::Resource;
            let target =
                crate::behavior::Target::Gather { resource: Some(site), storage: None, mode };
            let gather = crate::behavior::Goal { target, player: true, attempts: 0 };
            world.append_goal(index, gather);
        }
    }
    let order = world.units()[crate::map::index(host)].order_goal().target;
    let loading = matches!(order, crate::behavior::Target::Load { .. });
    if loading {
        let goal = crate::behavior::Goal { target: unload, player: true, attempts: 0 };
        world.goal_push_back(host, goal, None);
    }
    assert!(taken <= citizens.len(), "no more than listed");
    assert!(world.unit(transport).is_some(), "the transport stands");
}

/// The unload goal the load makes for transport `host` at the site's tile (0048cc58, the
/// constructor 00615a1f): with somebody aboard already, from a load that ended early, the site
/// goes through the class's slot 57 at once and the goal holds the point that gives; its
/// activation (00615e6a) then asks again from that point, not from the site. With nobody aboard
/// the site stays and both approach points are 0, 0: until the activation asks, or for good when
/// it refuses the site, the goal leads to the map's corner (00615aa4). `None` when the class
/// refuses the point the goal holds (`CanUnloadAtPoint_00615cbc`, 0048cc71).
fn unload_for_site(
    world: &mut World<'_>,
    host: u32,
    site: (u32, u32),
) -> Option<crate::behavior::Target> {
    let signed = |v: u32| i32::try_from(v).expect("a small map");
    let transport = world.units()[crate::map::index(host)].id;
    let (point, ends) = if world.aboard(transport).0 == 0 {
        ((signed(site.0), signed(site.1)), crate::unload_approach::UnloadEnds::default())
    } else {
        let approach = world.unload_point(host, (signed(site.0), signed(site.1)));
        (approach.point, approach.ends())
    };
    if !world.accepts(host, point) {
        return None;
    }
    let x = u16::try_from(point.0).expect("accepted, so on the map");
    let y = u16::try_from(point.1).expect("accepted, so on the map");
    assert!(u32::from(x) < world.map().side(), "on the map");
    assert!(u32::from(y) < world.map().side(), "on the map");
    Some(crate::behavior::Target::Unload { x, y, ends })
}

/// How many like `citizen` the load lists for `transport` (`FUN_0048cc10`): the transport's
/// class's own capacity (`+0x54c` through `u+0x2c`) over the citizen's class's population
/// (`+0x558`), in whole numbers. An upgrade raises its player's figure (`stats+0x14c`), which is
/// not read here. `None` for a citizen that takes no room, which the original would divide by.
fn places(world: &World<'_>, transport: u32, citizen: u32) -> Option<u32> {
    let capacity = world.class(world.unit(transport)?.class)?.transport_capacity;
    let population = world.class(world.unit(citizen)?.class)?.population;
    let places = capacity.checked_div(population)?;
    assert!(places <= capacity, "a place takes room");
    assert!(transport != citizen, "a transport and its passenger");
    Some(places)
}

impl World<'_> {
    /// Whether `player`'s computer holds unit `id` for itself (`u+0x341`,
    /// [`crate::units::Unit::computer_hold`]); a person's units are never held.
    pub(crate) fn held_by_computer(&self, player: u8, id: u32) -> bool {
        let held = self.unit(id).is_some_and(|u| u.computer_hold && u.owner == player);
        assert!(id != 0 || !held, "only a unit is held");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        held
    }

    /// The player's slot 19 (`SetFlag341_005553de`; a computer player's own is 004301cd): unit
    /// `id` is kept busy for its computer. The computer player's runs the combat hook of a loss
    /// (00471f8e) on it too, so a fighting class, as every ship and helicopter transport is,
    /// leaves the pool or its request (`RemoveUnit_00483ccb`) and then the attack commander's
    /// sub-groups (`RemoveUnit` 00451684), until it is idle again; and a citizen or a fishing
    /// boat on the map, which a trigger's order holds (`crate::triggers::to_area::take_over`),
    /// counts one more hit at its cell as though it had died there (00471ffa to 0047202c), the
    /// answer past 20 running at once.
    pub(crate) fn hold_for_computer(&mut self, id: u32) {
        let index = self.index_of(id).expect("a unit of the table");
        self.unit_mut(index).computer_hold = true;
        let unit = self.units()[crate::map::index(index)];
        let computer = self.computer_state.players[usize::from(unit.owner)].is_some();
        if computer && super::respond::combat_class(self.class_of(&unit), unit.class) {
            self.remove_from_personnel(unit.owner, unit.class, id);
            super::groups::drop_member(self, unit.owner, id);
        } else if computer {
            self.count_hit(&unit);
        }
        assert!(self.unit(id).is_some_and(|u| u.computer_hold), "held");
        assert!(id != 0, "a unit id");
    }

    /// The unload goal's activation (00615e6a) for transport `index`, as a queued one comes up:
    /// with somebody aboard, for a player that is not human whose first occupant is a citizen
    /// or a fishing boat (unit class 6 or 22), the point is asked again
    /// ([`World::approach_from`], `ComputeApproachPoints_00615cf5`).
    pub(crate) fn unload_reapproached(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let crate::behavior::Target::Unload { x, y, ends } = unit.goal.target else { return };
        if self.is_human(unit.owner) {
            return;
        }
        let first = self
            .units()
            .iter()
            .filter(|u| {
                u.alive && u.ferry == crate::transport::Ferry::Carried { transport: unit.id }
            })
            .min_by_key(|u| u.boarded);
        let Some(first) = first.copied() else { return };
        let kind = self.class_of(&first).unit_class;
        if kind != 6 && kind != crate::units::FISHING_BOAT_CLASS {
            return;
        }
        // Refused, the goal stays as it was; the shore tile it holds is the one asked from.
        if !self.transport_unloads_at(index, (u32::from(x), u32::from(y))) {
            return;
        }
        let approach = self.approach_from(index, (i32::from(x), i32::from(y)), ends.points()[1]);
        let side = i32::try_from(self.map().side()).expect("small map");
        let (px, py) = approach.point;
        if (0..side).contains(&px) && (0..side).contains(&py) {
            let target = crate::behavior::Target::Unload {
                x: u16::try_from(px).expect("on the map"),
                y: u16::try_from(py).expect("on the map"),
                ends: approach.ends(),
            };
            self.unit_mut(index).goal.target = target;
        }
        assert!(first.held, "an occupant is off the map");
        assert!(unit.alive, "a living transport");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
    const DOCK: u16 = 0x24;
    const TRANSPORT: u16 = 0x139;

    /// The fixture of the expansion's tests: a Dock, a transport it makes for 40 of resource 1's
    /// slot, and mines of stone and gold (classes 3 and 5).
    fn island_fixture() -> Fixture {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        fixture.classes[2].population = 1;
        fixture.classes[4].unit_class = 2;
        fixture.classes.resize(usize::from(TRANSPORT) + 1, crate::classes::Class::default());
        let building = crate::classes::Class {
            present: true,
            unit_class: 2,
            tile_size: 2,
            hit_points: 100,
            ..fixture.classes[4]
        };
        fixture.classes[usize::from(DOCK)] = crate::classes::Class { tech_id: 2023, ..building };
        fixture.classes[usize::from(TRANSPORT)] = crate::classes::Class {
            tech_id: 2100,
            unit_class: 18,
            transport_capacity: 10,
            ..fixture.classes[2]
        };
        let tech = |id: i32, object: u16, producer: i32| crate::techs::Tech {
            id,
            object: i32::from(object),
            costs: [0, 0, 0, 40, 0, 0, 0],
            producers: [producer, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        };
        fixture.techs.push(tech(2023, DOCK, 2));
        fixture.techs.push(tech(2100, TRANSPORT, i32::from(DOCK)));
        fixture.techs.sort_by_key(|t| t.id);
        fixture.classes[3].resource_type = 4;
        fixture.classes[5] = crate::classes::Class { resource_type: 5, ..fixture.classes[3] };
        fixture
    }

    /// The expansion (0048a382) on an island map with a Dock: with no transport in the pool,
    /// the request's fill asks for one and its closing takes it back (one less in training),
    /// and then one is asked for, being neither asked for nor queued: one request, the cost in
    /// the demand twice. Again: the ask merges into that request, the closing shrinks it back,
    /// and nothing more is asked. With a transport in the pool, it fills the request: the
    /// transport is held, the island timer re-armed, and nothing is asked; it is not taken
    /// again.
    #[test]
    fn the_expansion_takes_a_transport_or_asks_for_one() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[121] = Attribute { first: 5, second: 6, third: 7.0 };
        let mut fixture = island_fixture();
        let mut world = fixture.world(5);
        let mut computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.set_map_characteristics(1);
        computers.start(&mut world);
        world.spawn(1, DOCK, 8.5, 8.5, None).unwrap();
        let citizen = world.spawn(1, 2, 10.5, 12.5, None).unwrap();
        let site = world.spawn(0, 3, 20.5, 16.5, None).unwrap();
        let mut computer = computers.computer(&world, 1);
        computer.in_training = 3;
        computers.expand_to_island(&mut computer, &mut world, &[citizen], site);
        let live =
            |c: &super::Computer| (c.request_count, c.requests[0].class, c.requests[0].count);
        assert_eq!(live(&computer), (1, TRANSPORT, 1), "one transport asked for");
        assert_eq!(computer.in_training, 2, "the closing took one off");
        assert_eq!(computer.demand[1], 80, "asked for twice");
        assert_eq!(computer.island_ms, 0, "not re-armed");
        computers.expand_to_island(&mut computer, &mut world, &[citizen], site);
        assert_eq!(live(&computer), (1, TRANSPORT, 1), "merged and shrunk back");
        assert_eq!(computer.in_training, 1, "one more off");
        assert_eq!(computer.demand[1], 120, "the merge's cost stays");
        let transport = world.spawn(1, TRANSPORT, 12.5, 10.5, None).unwrap();
        // Made, it is offered to the requests and, taken by none, pooled (the computer
        // player's slot 48 → `FUN_00471f29` → `AddNewUnitToPool`).
        let pool = &world.personnel[1];
        // (The fixture's citizen class fights, so the citizen made above is pooled first.)
        assert_eq!(pool.first(TRANSPORT).map(|(_, id)| id), Some(transport), "the personnel's");
        computers.expand_to_island(&mut computer, &mut world, &[citizen], site);
        assert!(world.held_by_computer(1, transport), "held");
        assert_eq!(live(&computer), (1, TRANSPORT, 1), "nothing more asked");
        let now = world.now_milliseconds();
        assert_eq!(computer.island_ms, now + 6 * 60_000, "re-armed: attribute 121, medium");
        assert_eq!(world.personnel[1].first(TRANSPORT), None, "out of the pool");
        // An upgrade raises the player's figure, not the class's, which the load divides.
        world.stats_mut(1, TRANSPORT).transport_capacity = 16;
        assert_eq!(super::places(&world, transport, citizen), Some(10), "0048cc10");
    }

    /// The mineral passes of `AssignGatherers` (0048a554) with the island timer due: the free
    /// citizen taken at the stone's pass is handed to the expansion, and handed over again at
    /// the gold's, since the list (`ebp-0x94`) is made once for all the resources. With no
    /// transport standing, the first asks for one twice and the second once more: three costs
    /// in the demand.
    #[test]
    fn the_citizens_taken_for_one_mineral_are_handed_over_for_the_next() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = island_fixture();
        let mut world = fixture.world(5);
        let mut computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.set_map_characteristics(1);
        computers.start(&mut world);
        world.spawn(1, DOCK, 8.5, 8.5, None).unwrap();
        let citizen = world.spawn(1, 2, 10.5, 12.5, None).unwrap();
        let stone = world.spawn(0, 3, 20.5, 16.5, None).unwrap();
        let gold = world.spawn(0, 5, 24.5, 16.5, None).unwrap();
        let mut center = crate::computer::centers::Center::founded(stone, 4);
        assert!(center.push(gold, 5), "room for it");
        center.enabled = true;
        world.centers[1].count = 1;
        world.centers[1].centers[0] = center;
        world.sees_all = 1 << 1;
        let mut computer = computers.computer(&world, 1);
        computer.in_training = 3;
        let mut free = crate::computer::assign::Free::new();
        free.citizens.push(citizen);
        computers.assign_mineral(&mut computer, &mut world, &mut free, (4, true));
        assert!(free.citizens.is_empty(), "taken");
        assert_eq!(computer.demand[1], 80, "the stone's: asked for twice");
        computers.assign_mineral(&mut computer, &mut world, &mut free, (5, true));
        assert_eq!(computer.demand[1], 120, "the gold's: asked for again");
        assert_eq!((computer.request_count, computer.requests[0].count), (1, 1), "one asked for");
    }

    /// The load (0048cc10) queues the citizen's gather goal and the transport's unload goal
    /// behind the load whether the way to it is straight or, round a wall of water, already
    /// planned with waypoints ahead of the load when the order returns (seed 40009 of the
    /// emulator, tick 4546). The unload goal's water point and shore tile are 0, 0 while
    /// nobody is aboard (00615a1f; NeoEE's own save of deathmatch 1202 at tick 13,000,
    /// transport 0x050000a8), and a goal come up with them leads to the map's corner.
    #[test]
    fn an_island_load_queues_its_unload_behind_waypoints() {
        use crate::behavior::loads::tests::{PASSENGER, TRANSPORT, storage, table};
        use crate::behavior::{Behaviors, Stance, Target};
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let stances = [Stance::default()];
        for walled in [false, true] {
            let mut fixture = Fixture::sized(16);
            let mut carrier = fixture.classes[1];
            carrier.unit_class = crate::transport::KINDS[0];
            (carrier.transport_capacity, carrier.load_range) = (4, 1.5);
            (carrier.attack, carrier.combat_type, carrier.behavior_group) = (0.0, None, 1);
            fixture.classes.push(carrier);
            let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
            (fixture.classes[1].fits[0], fixture.classes[1].population) = (true, 1);
            fixture.classes[1].behavior_group = 2;
            let mut world = fixture.world(2);
            for y in 10..if walled { 21 } else { 10 } {
                let deep = crate::map::TILE_CLASS_DEEP_WATER;
                for x in [13, 19] {
                    assert!(world.map_mut().set_class(x, y, deep), "on the map");
                }
            }
            world.analyze_map();
            world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
            let transport = world.spawn(1, transport_class, 22.5, 16.5, None).unwrap();
            let citizen = world.spawn(1, 1, 10.5, 16.5, None).unwrap();
            let site = world.spawn(0, 3, 18.5, 23.5, None).unwrap();
            super::load_for_island(&mut world, 1, &[citizen], transport, site);
            let [host, rider] = [transport, citizen].map(|id| *world.unit(id).unwrap());
            assert!(matches!(host.order_goal().target, Target::Load { .. }), "a load");
            assert!(matches!(rider.order_goal().target, Target::Board { .. }), "its clone");
            let ahead = [host, rider].map(|u| u.chain.head(&u.goal).is_some());
            assert_eq!(ahead, [walled; 2], "waypoints round the water");
            let last = |unit| world.goals_queued(unit).last().map(|g| g.target);
            let Some(Target::Unload { x, y, ends }) = last(&host) else {
                panic!("then the unload: {:?}", last(&host));
            };
            assert_eq!((x, y), (18, 23), "at the site");
            assert_eq!(ends.points(), [(0, 0); 2], "no approach yet");
            let mut come_up = host;
            come_up.goal.target = Target::Unload { x, y, ends };
            assert_eq!(world.destination(&come_up), Some((0, 0)), "the map's corner");
            let Some(Target::Gather { resource, .. }) = last(&rider) else {
                panic!("then the site: {:?}", last(&rider));
            };
            assert_eq!(resource, Some(site), "the site");
        }
    }

    /// The load's unload goal for a ship (unloading within 4 tiles, on a sea west of `x = 20`)
    /// at a site at (24, 30). With somebody aboard the constructor (00615a1f) sends the site
    /// through 00607410: the goal holds the water point (19, 30), the shore tile (20, 30) and the
    /// line's last tile in reach, (23, 30). Its activation (00615e6a) asks from that point: the
    /// ship, by then at (19, 29), is 17 squared from it, under the 25 of 006096df, so its own
    /// tile is the water point; from the site, 26 away, it would not be (NeoEE, air game 9220,
    /// tick 20,225). Empty, the goal keeps the site and both points 0, 0.
    #[test]
    fn a_laden_ships_island_goal_is_asked_when_made() {
        use crate::behavior::Target;
        use crate::unload_approach::UnloadEnds;
        let deep = crate::map::TILE_CLASS_DEEP_WATER;
        for laden in [true, false] {
            let mut fixture = Fixture::sized(32);
            let mut ship = fixture.classes[1];
            ship.unit_class = crate::transport::KINDS[2];
            (ship.transport_capacity, ship.load_range, ship.unload_range) = (4, 3.0, 4.0);
            (ship.attack, ship.combat_type, ship.hit_points) = (0.0, None, 100);
            ship.passes = [false; crate::map::TILE_CLASS_COUNT];
            ship.passes[usize::from(deep)] = true;
            fixture.classes.push(ship);
            let rider = &mut fixture.classes[1];
            (rider.unit_class, rider.population, rider.fits[2]) = (6, 1, true);
            rider.passes[usize::from(deep)] = false;
            let mut world = fixture.world(3);
            let side = world.map().side();
            for (x, y) in (0..20).flat_map(|x| (0..side).map(move |y| (x, y))) {
                let _ = world.map_mut().set_class(x, y, deep);
            }
            world.analyze_map();
            // The bodies of water are laid with the path areas, which a game's first tick builds.
            world.ensure_sub_sectors();
            let ship = world.spawn(1, 5, 12.5, 24.5, None).unwrap();
            let host = world.index_of(ship).unwrap();
            if laden {
                let rider = world.spawn(1, 1, 24.5, 24.5, None).unwrap();
                let rider = world.index_of(rider).unwrap();
                world.board(rider, host);
                assert_eq!(world.aboard(ship), (1, 1), "aboard");
            }
            let goal = super::unload_for_site(&mut world, host, (24, 30)).expect("accepted");
            if !laden {
                let ends = UnloadEnds::default();
                assert_eq!(goal, Target::Unload { x: 24, y: 30, ends }, "the site as it is");
                continue;
            }
            let ends = UnloadEnds::new((19, 30), (20, 30));
            assert_eq!(goal, Target::Unload { x: 23, y: 30, ends }, "asked as it is made");
            // Only a computer player's goal is asked again.
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            world.computer_state.players[1] = Some(computers.computer(&world, 1));
            let unit = world.unit_mut(host);
            (unit.x, unit.y, unit.goal.target) = (19.5, 29.5, goal);
            world.moved(host);
            world.unload_reapproached(host);
            let Target::Unload { ends, .. } = world.units()[crate::map::index(host)].goal.target
            else {
                panic!("an unload goal still");
            };
            assert_eq!(ends.points()[0], (19, 29), "the ship's own tile");
        }
    }

    /// `RequestUnitPath_004a1aff` remembers a computer player's request only for a unit its
    /// computer does not hold (004a1c3a: `cmp byte ptr [esi+0x341], 0`): of two of a computer's
    /// units asking for one goal, the held one is not in the history; a person's never is.
    #[test]
    fn a_held_units_request_is_not_remembered() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(5);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        world.computer_state.players[1] = Some(computers.computer(&world, 1));
        let free = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let held = world.spawn(1, 1, 30.5, 33.5, None).unwrap();
        let person = world.spawn(2, 1, 33.5, 30.5, None).unwrap();
        world.hold_for_computer(held);
        assert!(world.held_by_computer(1, held) && !world.held_by_computer(1, free));
        for id in [free, held, person] {
            let index = world.index_of(id).unwrap();
            let _ = world.request_path(index, (36, 36));
        }
        let asked: std::vec::Vec<u32> = world.paths().history().iter().map(|e| e.unit).collect();
        assert_eq!(asked, [free], "only the free computer unit's request");
    }
}

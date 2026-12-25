//! The set of units a container waits for, in the original's records.
//!
//! A container's load goal (`EEUGLoadContainer`) holds the units it waits for in a set
//! (`+0x20`). `Save` (00613a5c) writes the id of every unit of it (`unit+0x24`), and
//! `RepairPointers` (006139e8), run once every unit is made, puts each back that the game has
//! (`AddUnitToSetIfAbsent` 0061321d). Whether a passenger is still waited for is asked of the
//! goal its container holds (`ContainerHasLostGoal` 00613b44, on the container's `+0x1ec`), so
//! this set is who is bound, whatever goal the passenger itself is at.
//!
//! In the port the set is its members' `Unit::garrison_into`, `Unit::ferry` and
//! `Unit::awaited_by` (`crate::behavior::loads`). It used to be made again from the passengers'
//! clones as each was restored, so a passenger whose record comes before its container's was
//! left out: the container had no goal yet. Now the lists say, after every record.
//!
//! A clone has a copy of the set of its own (`Clone` 006142e8), as it was when the clone was
//! made. Only whether its passenger is in it is ever asked (00613666), which the port keeps
//! (`crate::behavior::OwnSet`); a record it writes lists that passenger alone **[port]**.

use crate::behavior::Target;
use crate::transport::Ferry;
use crate::units::Unit;
use crate::world::World;
use scenario::persist::List;
use scenario::players_fields::{self as fields, ComplexUnit, GoalFields};

/// Units one set writes at most, since the original's set grows (`AddUnitToSetIfAbsent` 0061321d
/// bounds nothing): far more than live at once. Past them the game stops.
pub(crate) const SET_MAX: usize = 1 << 16;

/// The most containers that wait for one unit after it left them **[port]**. Not a bound of the
/// original's, where each load goal has a set of its own (`+0x20`, 0061321d) and a unit may be in
/// any number: it takes a unit ordered aboard one container after another, each still holding its
/// load goal. None may be forgotten: a container asks its own set whether anybody is still to come
/// (`EvaluateCondition` 00613b1a), so one whose only passenger was forgotten would go Idle where the
/// original's waits on. Those that are gone make room first ([`World::awaited_add`]); past
/// that many still there the game stops rather than part from the original's. Kept with the unit
/// and not with the container because every question is asked of a unit at hand, and a container's
/// set may be as large as an army.
const AWAITING_MAX: usize = 32;
const _: () = assert!(AWAITING_MAX > 1, "a transport left for another waits still");
/// No container.
const NOBODY: u32 = u32::MAX;

/// The containers whose load goals still hold a unit in their sets after another goal was pushed
/// over its clone (`PushUnitGoal_005f05bd` calls no slot 19), by id, the first left first. Each
/// goal's set is its own (`+0x20`, `AddUnitToSetIfAbsent` 0061321d), so a passenger ordered from
/// one transport to a second and a third is waited for by all three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Awaiting([u32; AWAITING_MAX]);

impl Default for Awaiting {
    fn default() -> Awaiting {
        Awaiting([NOBODY; AWAITING_MAX])
    }
}

impl Awaiting {
    /// The containers, the first left first.
    pub(crate) fn iter(self) -> impl Iterator<Item = u32> {
        self.0.into_iter().take_while(|id| *id != NOBODY)
    }

    /// Whether container `id` still waits for the unit.
    pub(crate) fn holds(self, id: u32) -> bool {
        id != NOBODY && self.0.contains(&id)
    }

    /// Whether there is no room for container `id`, which does not wait for the unit yet.
    pub(crate) fn full_for(self, id: u32) -> bool {
        !self.holds(id) && self.0[AWAITING_MAX - 1] != NOBODY
    }

    /// Container `id` waits for the unit, once.
    pub(crate) fn add(&mut self, id: u32) {
        assert!(id != NOBODY, "a container");
        assert!(!self.full_for(id), "none that waits is forgotten");
        if self.holds(id) {
            return;
        }
        let at = self.iter().count();
        self.0[at] = id;
        assert!(self.holds(id), "waited for");
    }

    /// Container `id` waits for the unit no longer.
    pub(crate) fn remove(&mut self, id: u32) {
        assert!(id != NOBODY, "a container");
        if let Some(at) = self.iter().position(|held| held == id) {
            self.0.copy_within(at + 1.., at);
            self.0[AWAITING_MAX - 1] = NOBODY;
        }
        assert!(!self.holds(id), "out of its set");
    }
}

#[cfg(test)]
impl From<Option<u32>> for Awaiting {
    fn from(id: Option<u32>) -> Awaiting {
        let mut awaiting = Awaiting::default();
        if let Some(id) = id {
            awaiting.add(id);
        }
        awaiting
    }
}

/// Whether `unit`'s order is a load it waits at: a transport's (false) or a garrison's (true).
fn waits_at(unit: &Unit) -> Option<bool> {
    let waits = match unit.order_goal().target {
        Target::Load { .. } => Some(false),
        Target::Garrison { .. } => Some(true),
        _ => None,
    };
    assert!(waits.is_none() || unit.order_goal().is_some(), "a goal it holds");
    assert!(unit.id != u32::MAX, "a unit of the world");
    waits
}

impl World<'_> {
    /// Container `id` waits for the unit at `index` (`Awaiting::add`). With no room for it, the
    /// containers that are gone, whose sets went with them, are forgotten first.
    pub(crate) fn awaited_add(&mut self, index: u32, id: u32) {
        let mut awaiting = self.units()[crate::map::index(index)].awaited_by;
        if awaiting.full_for(id) {
            for held in awaiting.iter() {
                let there = self.container_or_new(held);
                if !there.is_some_and(|at| self.units()[crate::map::index(at)].alive) {
                    awaiting.remove(held);
                }
            }
        }
        awaiting.add(id);
        self.unit_mut(index).awaited_by = awaiting;
        assert!(crate::units::names_unit(id), "a unit id");
        assert!(self.units()[crate::map::index(index)].awaited_by.holds(id), "waited for");
    }

    /// The units container `unit` waits for, in slot order, its dead whose bodies still lie there
    /// among them (`Save` 00613a5c writes every unit of the set): none when it holds no load of
    /// its own.
    pub(crate) fn units_awaited(&self, unit: &Unit) -> impl Iterator<Item = &Unit> {
        let (id, waits) = (unit.id, waits_at(unit));
        assert!(waits.is_none() || crate::units::names_unit(id), "a container of the world");
        let set = waits.map(|garrison| {
            self.kept_units().map(|(_, other)| other).filter(move |other| {
                (other.alive || other.corpse > 0) && Self::member(other, id, garrison)
            })
        });
        set.into_iter().flatten()
    }

    /// The ids of the units container `unit` waits for into `out`, the least first: how many
    /// (`World::units_awaited`).
    pub(crate) fn load_set_ids(&self, unit: &Unit, out: &mut [u32; SET_MAX]) -> usize {
        let mut count = 0usize;
        for other in self.units_awaited(unit) {
            (out[count], count) = (other.id, count + 1);
        }
        out[..count].sort_unstable();
        assert!(count <= SET_MAX, "within the room");
        assert!(out[..count].windows(2).all(|pair| pair[0] < pair[1]), "each once");
        count
    }

    /// Unit `id` is in the set of the load container `host` (an id) holds, if it lives on the
    /// map. A transport's passenger that is at another goal is still awaited
    /// (`World::still_awaited`).
    fn join_load_set(&mut self, id: u32, host: u32, garrison: bool) {
        let Some(index) = self.index_of(id) else { return };
        let unit = self.units()[crate::map::index(index)];
        if !unit.alive && id != host {
            // A dead unit whose body the game still has is put back (006139e8).
            let population = self.kind(unit.owner, unit.class).population;
            if let Some(at) = self.index_of(host) {
                self.dead_joins(at, u16::try_from(population).unwrap_or(u16::MAX));
                self.awaited_add(index, host);
            }
        }
        if !unit.alive || id == host {
            return;
        }
        // One aboard another container is in this set all the same (0061321d asks nothing of the
        // unit), and is no more bound for it than it was.
        if unit.held {
            self.awaited_add(index, host);
            return;
        }
        // Bound for it only when its own order is this set's load. One sent elsewhere since is in
        // both sets, since the second order's push (005f05bd) takes it out of neither.
        let boards = matches!(
            unit.order_goal().target,
            Target::Board { container, garrison: into, .. } if container == host && into == garrison
        );
        if !boards {
            self.awaited_add(index, host);
        } else if garrison {
            self.unit_mut(index).garrison_into = Some(host);
        } else {
            self.unit_mut(index).ferry = Ferry::Boarding { transport: host };
        }
        let after = &self.units()[crate::map::index(index)];
        assert!(Self::member(after, host, garrison), "waited for");
        assert!(after.alive, "a living passenger");
    }
}

/// The load goal container `id` holds in goal queue 0 of its record: the ids of its set. A
/// `garrison`'s may name the building it was made in place of (`Target::Garrison`).
fn listed<'a>(id: u32, garrison: bool, saved: &ComplexUnit<'a>) -> Option<List<'a, u32>> {
    let queue = saved.goal_queues.iter().next()?;
    let found = queue.goals.iter().find_map(|goal| match goal.fields {
        GoalFields::LoadTransport { container } | GoalFields::LoadGarrison { container, .. } => {
            (container.container == id || garrison).then_some(container.passengers)
        }
        _ => None,
    });
    assert!(found.is_none() || queue.goals.count() > 0, "a goal of the queue");
    found
}

/// Every passenger with a live clone out of the sets, as it was put in them while the records
/// were restored one by one: the lists say who is in.
fn leave_all(world: &mut World<'_>) {
    for index in 0..world.unit_count {
        let unit = world.units()[crate::map::index(index)];
        let clone = matches!(unit.order_goal().target, Target::Board { .. });
        if !clone || !world.resumes(&unit) || !world.has_passenger_actions(&unit) {
            continue;
        }
        let member = world.unit_mut(index);
        member.garrison_into = None;
        if matches!(member.ferry, Ferry::Boarding { .. }) {
            member.ferry = Ferry::None;
        }
        // One its own Teleport lifted keeps its load off the map (`World::activate_boarding`).
        assert!(!unit.held || unit.frozen, "on the map, or lifted by a calamity");
    }
    assert!(world.unit_count as usize <= world.units().len(), "the units there are");
}

/// The set of the load that container `id` holds, as its record `saved` lists it. An error when
/// more containers wait for one unit than there is room for.
fn join_listed(
    world: &mut World<'_>,
    id: u32,
    saved: &ComplexUnit<'_>,
) -> Result<(), scenario::Error> {
    let Some(host) = world.unit(id).filter(|host| world.resumes(host)) else { return Ok(()) };
    let Some(garrison) = waits_at(host) else { return Ok(()) };
    assert!(host.alive, "a living container");
    assert!(world.tick() > 0, "a game in play");
    for passenger in listed(id, garrison, saved).iter().flat_map(|list| list.iter()) {
        if world.unit(passenger).is_some_and(|unit| unit.awaited_by.full_for(id)) {
            return Err(scenario::Error::Malformed);
        }
        world.join_load_set(passenger, id, garrison);
    }
    Ok(())
}

/// Makes the sets of every container's load goal as the records list them, once every unit of
/// `read` is restored.
pub(crate) fn restore(
    world: &mut World<'_>,
    read: &fields::Chunk<'_>,
) -> Result<(), scenario::Error> {
    leave_all(world);
    for player in read.players.iter() {
        for unit in player.player.roster.buckets.iter().flat_map(|bucket| bucket.iter()) {
            if let Some(saved) = unit.complex_unit {
                join_listed(world, unit.rts.unit_id, &saved)?;
            }
        }
    }
    assert!(world.unit_count as usize <= world.units().len(), "the units there were");
    assert!(read.players.count() > 0 || world.unit_count == 0, "a player a unit");
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::behavior::loads::tests::{PASSENGER, TRANSPORT, storage, table};
    use crate::behavior::{Behaviors, Goal, Stance};
    use scenario::persist::{Field as _, measure};

    /// A unit is waited for by each container once, in the order they were left, until one lets
    /// it go; there is room until thirty-two wait, and none is forgotten.
    #[test]
    fn a_unit_is_waited_for_by_several() {
        let mut awaiting = Awaiting::default();
        assert!(awaiting.iter().next().is_none(), "by nobody");
        for id in [7u32, 9, 7, 11] {
            awaiting.add(id);
        }
        assert!(awaiting.iter().eq([7, 9, 11]), "each once");
        awaiting.remove(9);
        awaiting.remove(9);
        assert!(awaiting.iter().eq([7, 11]) && !awaiting.holds(9), "one lets it go");
        for id in 20..50u32 {
            assert!(!awaiting.full_for(id), "room");
            awaiting.add(id);
        }
        assert!(awaiting.iter().eq([7, 11].into_iter().chain(20..50)), "all thirty-two");
        assert!(awaiting.full_for(50) && !awaiting.full_for(7), "no room but for one of them");
    }

    /// A transport's record lists everybody it waits for, however many: eleven hundred.
    #[test]
    fn a_record_lists_eleven_hundred() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.make_room(1200);
        fixture.classes[1].population = 0;
        let mut world = fixture.world(2);
        let mut spawned = |_| world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let host = spawned(0);
        let waiting: std::vec::Vec<u32> = (0..1100).map(&mut spawned).collect();
        let index = world.index_of(host).unwrap();
        let load = Target::Load { x: 6, y: 6, passenger: (6, 6), reach: 2 };
        world.unit_mut(index).goal = Goal { target: load, player: true, attempts: 0 };
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        for id in &waiting {
            let at = world.index_of(*id).unwrap();
            world.unit_mut(at).ferry = Ferry::Boarding { transport: host };
        }
        let mut entry = fields::Unit::blank();
        entry.rts.unit_id = host;
        let queues = [fields::GoalQueue::blank()];
        let mut storage = [0u8; 64];
        let length = crate::map::index(measure(&queues[0]).unwrap());
        let mut record = ComplexUnit::blank();
        record.goal_queues = List::encode(&queues, &mut storage[..length]).unwrap();
        entry.complex_unit = Some(record);
        let mut written = std::vec::Vec::new();
        let mut see = |made: &fields::Unit<'_>| {
            let list = listed(host, false, &made.complex_unit.unwrap()).expect("its load goal");
            written.extend(list.iter());
            Ok(())
        };
        let groups = crate::restore_goals::Groups::EMPTY;
        let mut room = crate::save_record::tests::room();
        world.save_record(index, &entry, (&groups, &mut room), &mut see).unwrap();
        assert_eq!(written, waiting, "every one of them");
    }

    /// A container's record lists whom it waits for (`EEUGLoadContainer::Save` 00613a5c) and
    /// the list alone makes the set again (`RepairPointers` 006139e8): the passenger at its
    /// clone and the one at no goal are in, a passenger with a clone that is not listed is out,
    /// and a listed unit the world lacks is passed over. For a transport and for a garrison.
    #[test]
    fn a_set_is_who_the_containers_record_lists() {
        for garrison in [false, true] {
            let (mut idle, mut carrier, mut rider) = (storage(4), storage(32), storage(32));
            let tables = [
                table(b"", &mut idle),
                table(TRANSPORT, &mut carrier),
                table(PASSENGER, &mut rider),
            ];
            let mut fixture = crate::world::tests::Fixture::new();
            let mut class = fixture.classes[1];
            (class.unit_class, class.behavior_group) = (crate::transport::KINDS[0], 1);
            (class.transport_capacity, class.garrison_capacity) = (4, 4);
            (class.attack, class.combat_type) = (0.0, None);
            fixture.classes.push(class);
            let carrier = u16::try_from(fixture.classes.len() - 1).unwrap();
            let rider = &mut fixture.classes[1];
            (rider.fits[0], rider.population, rider.behavior_group) = (true, 1, 2);
            rider.can_garrison = true;
            let stances = [Stance::default()];
            let mut world = fixture.world(2);
            world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
            let host = world.spawn(1, carrier, 9.5, 6.5, None).unwrap();
            let [bound, waited, stray] =
                [4.5, 5.5, 6.5].map(|y| world.spawn(1, 1, 3.5, y, None).unwrap());
            world.step();
            let goal = |target| Goal { target, player: true, attempts: 0 };
            let load = if garrison {
                Target::Garrison { count: 4, upgrade: None, accepting: true, other: None }
            } else {
                Target::Load { x: 9, y: 6, passenger: (9, 5), reach: 2 }
            };
            let at = |world: &World<'_>, id: u32| world.index_of(id).unwrap();
            let index = at(&world, host);
            world.unit_mut(index).goal = goal(load);
            for id in [bound, stray] {
                let board = Target::Board {
                    container: host,
                    x: 9,
                    y: 5,
                    garrison,
                    own: crate::behavior::OwnSet::LISTED,
                };
                let index = at(&world, id);
                world.unit_mut(index).goal = goal(board);
                // The load puts its passengers in the set as it is made; activation adds none.
                world.join_load_set(id, host, garrison);
                assert!(world.activate_boarding(index).is_some(), "a load that comes up");
            }
            world.join_load_set(waited, host, garrison);
            let room = std::vec![0u32; SET_MAX].into_boxed_slice();
            let mut ids: std::boxed::Box<[u32; SET_MAX]> = room.try_into().unwrap();
            let unit = *world.unit(host).unwrap();
            assert_eq!(world.load_set_ids(&unit, &mut ids), 3, "all three before");

            let mut storage = [0u8; 12];
            let passengers = List::encode(&[waited, bound, 0x7fff_fff0], &mut storage).unwrap();
            let container = fields::ContainerGoal {
                container: host,
                passengers,
                float: 2.0,
                point: [0.0; 3],
                tiles: [[9, 6], [9, 5]],
            };
            let fields = if garrison {
                GoalFields::LoadGarrison { container, words: [-1, 4], flag: 1 }
            } else {
                GoalFields::LoadTransport { container }
            };
            let made =
                fields::Goal { kind: fields.kind(), base: fields::GoalBase::blank(), fields };
            let mut storage = [0u8; 256];
            let length = crate::map::index(measure(&made).unwrap());
            let mut queue = fields::GoalQueue::blank();
            queue.goals = List::encode(&[made], &mut storage[..length]).unwrap();
            let mut storage = [0u8; 512];
            let length = crate::map::index(measure(&queue).unwrap());
            let mut saved = ComplexUnit::blank();
            saved.goal_queues = List::encode(&[queue], &mut storage[..length]).unwrap();
            leave_all(&mut world);
            join_listed(&mut world, host, &saved).unwrap();
            let count = world.load_set_ids(&unit, &mut ids);
            assert_eq!(&ids[..count], &[bound, waited], "those listed, garrison {garrison}");
            // Killed at another goal, one stays in the set, and its body is listed (00613a5c); read
            // back, it is counted there and still listed.
            let fallen = at(&world, waited);
            let index = at(&world, host);
            world.unit_mut(fallen).hit_points = 0;
            world.kill(fallen);
            for loaded in [false, true] {
                if loaded {
                    world.unit_mut(index).awaited_dead = (0, 0);
                    world.unit_mut(fallen).awaited_by = Awaiting::default();
                    leave_all(&mut world);
                    join_listed(&mut world, host, &saved).unwrap();
                }
                let unit = *world.unit(host).unwrap();
                assert_eq!(unit.awaited_dead, (1, 1), "loaded {loaded}, garrison {garrison}");
                let count = world.load_set_ids(&unit, &mut ids);
                assert_eq!(&ids[..count], &[bound, waited], "loaded {loaded}, {garrison}");
            }
        }
    }

    /// A person sends a citizen to one hall and, before it arrives, to another: both records list
    /// it, since the second order only pushes its goal. Read back in either order it is bound for
    /// the second and waited for by the first as well (006139e8, 0061321d). Before, the hall read
    /// last had it alone, and the citizen of a game resumed went Idle at its next look.
    #[test]
    fn a_citizen_sent_on_is_in_both_halls_sets() {
        crate::behavior::loads::tests::with_building(
            (1000, 41),
            |_| {},
            |world, first, [citizen, ..]| {
                let second = world.spawn(1, 41, 9.5, 6.5, None).unwrap();
                world.step();
                world.order_garrison(1, citizen, first);
                world.order_garrison(1, citizen, second);
                let index = world.index_of(citizen).unwrap();
                let sets = |world: &World<'_>| {
                    let unit = world.unit_at(index);
                    (unit.garrison_into, unit.awaited_by.iter().collect::<std::vec::Vec<_>>())
                };
                let played = sets(world);
                assert_eq!(played, (Some(second), std::vec![first]), "as ordered");
                let mut bytes = [0u8; 4];
                let passengers = List::encode(&[citizen], &mut bytes).unwrap();
                for halls in [[first, second], [second, first]] {
                    leave_all(world);
                    world.unit_mut(index).awaited_by = Awaiting::default();
                    for hall in halls {
                        let container = fields::ContainerGoal {
                            container: hall,
                            passengers,
                            ..fields::ContainerGoal::blank()
                        };
                        let fields = GoalFields::LoadGarrison { container, words: [2, 0], flag: 1 };
                        let base = fields::GoalBase::blank();
                        let made = fields::Goal { kind: fields.kind(), base, fields };
                        let mut storage = [0u8; 256];
                        let length = crate::map::index(measure(&made).unwrap());
                        let mut queue = fields::GoalQueue::blank();
                        queue.goals = List::encode(&[made], &mut storage[..length]).unwrap();
                        let mut storage = [0u8; 512];
                        let length = crate::map::index(measure(&queue).unwrap());
                        let mut saved = ComplexUnit::blank();
                        saved.goal_queues = List::encode(&[queue], &mut storage[..length]).unwrap();
                        join_listed(world, hall, &saved).unwrap();
                    }
                    assert_eq!(sets(world), played, "read in the order {halls:08x?}");
                }
                let entered = (0..600).any(|_| {
                    world.step();
                    world.unit(citizen).is_none_or(|unit| !unit.alive)
                });
                assert!(entered, "it goes on into the second");
                assert_eq!(world.unit(second).unwrap().garrison, 1, "and is counted there");
            },
        );
    }
}

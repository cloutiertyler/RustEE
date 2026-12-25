//! Births in herds (`notes/herds.md` 4.1) and animals joining herds in play: a breeding herd
//! under its size gives birth once its time has come (`FUN_0049eb14`), its mother chosen by
//! chance and by how many calves each member already keeps (`FUN_0049da90`); the calf is made
//! on its mother's tile and waits, like any animal added in play, until its owner adds it at the
//! tick's end (`RTSPlayer::AddPendingUnits` 0055f8bb), where the unit-added hook (0055c315) has
//! it join a herd in the same call (`JoinOrCreateHerd_00554bfd`, [`World::join_herd`]).

use crate::herds::{GROWN, Joining, NO_UNIT, PENDING_MAX};
use crate::world::World;

/// The chance a birth first looks for a mother that already keeps one or two calves
/// (`DAT_00827b38`, read from the user's `Empire Earth.exe`).
const MOTHER_OF_FEW: f32 = 0.065;
/// The most calves a mother may keep and still give birth.
const CALVES_MAX: u32 = 2;
/// Milliseconds before a newborn's first growth (`FUN_0049eb14`: `now + 4000`).
const FIRST_GROWTH: u32 = 4000;

/// The most calves a save lists for a mother: a herd's, and those waiting.
const KEPT_MAX: usize = crate::herds::MEMBERS_MAX + PENDING_MAX;
const _: () = assert!(CALVES_MAX > 0, "a mother keeps calves");
const _: () = assert!(MOTHER_OF_FEW > 0.0 && MOTHER_OF_FEW < 1.0, "a chance");

impl World<'_> {
    /// The calves `mother` keeps (the length of the unit's `+0xb8` vector, which `FUN_005e85f1`
    /// fills and growing up empties): every herd member and waiting animal whose mother it is.
    pub(crate) fn calves_of(&self, mother: u32) -> u32 {
        let herds = self.herds();
        let members = herds.all().iter().flat_map(|h| h.members()).filter(|m| m.mother == mother);
        let waiting = herds.pending().iter().filter(|j| j.mother == mother);
        let count = members.count() + waiting.count();
        assert!(mother != NO_UNIT, "a unit's calves");
        assert!(count <= crate::herds::HERDS_MAX * crate::herds::MEMBERS_MAX + PENDING_MAX);
        u32::try_from(count).expect("bounded")
    }

    /// The living calves `mother` keeps, in the order of her `+0xb8` vector, and how many. It is
    /// sorted by rising size (`FUN_005e85f1`), so the last born comes first: the herd's order,
    /// from its last. `EEComplexUnit::Save` (005e6c29) writes it, and a load reads it back
    /// (005e191d) and takes it from nothing else, the calves' own `+0x1e4` included: a mother
    /// saved without it has no calf when the next birth picks one.
    pub(crate) fn calves_listed(&self, mother: u32) -> ([u32; KEPT_MAX], usize) {
        let mut calves = [0u32; KEPT_MAX];
        let mut count = 0usize;
        let herds = self.herds();
        let waiting = herds.pending().iter().rev().map(|j| (j.id, j.mother));
        let members = herds.all().iter().flat_map(|h| h.members().iter().rev());
        for (id, of) in waiting.chain(members.map(|m| (m.id, m.mother))) {
            let kept = of == mother && self.unit(id).is_some_and(|u| u.alive);
            if kept {
                crate::room::push("calves of a mother", &mut calves, &mut count, id);
            }
        }
        assert!(count == 0 || mother != NO_UNIT, "a unit's calves");
        assert!(!calves[..count].contains(&mother), "none its own mother");
        (calves, count)
    }

    /// `FUN_0049da90`: the member of herd `at` that gives birth, if any. One fraction is drawn;
    /// at or under [`MOTHER_OF_FEW`], the last member on the map and not frozen that keeps one
    /// or two calves is the mother. Otherwise, from the last member on: a grown member on the map
    /// and not frozen with no calf is the mother at once; failing that, the front-most such
    /// member keeping calves is, unless every one keeps more than two. The original takes each
    /// candidate before it compares its calves with the fewest seen (`local_10` is stored before
    /// the `cmp` at 0049dd35, whose `jl` skips only the fewest's update), so the front-most
    /// wins, not the one with fewest.
    pub(crate) fn choose_mother(&mut self, at: usize) -> Option<u32> {
        let fraction = self.random_quotient();
        let members = self.herds().all()[at].members();
        let able = |id: u32| self.unit(id).is_some_and(|u| !u.held && !u.frozen);
        if fraction <= MOTHER_OF_FEW {
            for member in members.iter().rev().filter(|m| able(m.id)) {
                let calves = self.calves_of(member.id);
                if (1..=CALVES_MAX).contains(&calves) {
                    return Some(member.id);
                }
            }
        }
        let mut fewest: Option<u32> = None;
        let mut chosen = None;
        for member in members.iter().rev().filter(|m| m.size == GROWN && able(m.id)) {
            let calves = self.calves_of(member.id);
            if calves == 0 {
                return Some(member.id);
            }
            chosen = Some(member.id);
            if fewest.is_none_or(|f| calves <= f) {
                fewest = Some(calves);
            }
        }
        assert!(chosen.is_none() || fewest.is_some(), "a count with a candidate");
        assert!(members.len() <= crate::herds::MEMBERS_MAX, "a bounded herd");
        chosen.filter(|_| fewest.is_some_and(|f| f <= CALVES_MAX))
    }

    /// `FUN_0049eb14`: herd `at` gives birth at game milliseconds `now`. When a mother is found
    /// ([`World::choose_mother`]), a calf of the herd's kind is made at the centre of her tile
    /// for her owner (`EEUnitClass::CreateUnitAtTile` 0061ed60, whose `EEComplexUnit::Reset`
    /// draws its bob phase, `crate::flight`, and whose Idle draws twice), at the newborn's size, its first growth 4 s away and its scan
    /// countdown its class's (`+0x2ac` from `class+0x564`); she keeps it (`FUN_005e85f1`), and
    /// it waits to join a herd. Either way the next birth is drawn from now. Returns whether a
    /// calf was born.
    pub(crate) fn give_birth(&mut self, at: usize, now: u32) -> bool {
        let herd = self.herds().all()[at];
        let animal = *self.animals.of_index(herd.kind).expect("a herd's kind is a record");
        let mother = self.choose_mother(at);
        let born = mother.is_some_and(|mother| self.make_calf(mother, animal, now));
        let wait = self.random_integer(
            animal.breed_minimum.unsigned_abs(),
            animal.breed_maximum.unsigned_abs(),
        );
        self.herds.herds[at].birth_at = now.wrapping_add(wait);
        assert!(!born || mother.is_some(), "a calf has a mother");
        assert!(at < usize::from(self.herds.count), "the herd stays");
        born
    }

    /// Makes the calf of `mother`, of the record `animal`'s object, at game milliseconds
    /// `now` (the body of `FUN_0049eb14`). With the unit table full the game stops
    /// (`World::spawn_as`).
    fn make_calf(&mut self, mother: u32, animal: crate::herds::Animal, now: u32) -> bool {
        let Some(parent) = self.unit(mother).copied() else { return false };
        let (x, y) = parent.tile();
        #[allow(clippy::cast_precision_loss, reason = "tiles are small")]
        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
        let class = u16::try_from(animal.object).expect("a sound record's object");
        let Ok(id) = self.spawn_made(parent.owner, class, (cx, cy)) else { return false };
        let index = self.index_of(id).expect("just made");
        let scan = self.class_of(&self.units()[crate::map::index(index)]).scan_milliseconds;
        self.unit_mut(index).scan_milliseconds = i32::try_from(scan).unwrap_or(i32::MAX);
        // `FUN_0049eb14` gives the calf its newborn size (`SetSizeFactor` 005f0133) as it makes it.
        self.set_size_factor(index, GROWN, animal.newborn_size);
        let joining = Joining {
            id,
            mother,
            size: animal.newborn_size,
            grow_at: now.wrapping_add(FIRST_GROWTH),
        };
        // Made during a tick, the calf waits for its owner to add it at the tick's end
        // (`crate::active`), but its mother keeps it at once (`FUN_005e85f1`), so it waits for
        // its herd now, as a newborn, and its owner's adding finds it waiting
        // ([`World::join_added_animal`]).
        let queued = self.queue_joining(index, joining, true);
        assert!(self.unit(id).is_some_and(|u| u.owner == parent.owner), "the mother's owner's");
        assert!(!queued || self.calves_of(mother) > 0, "she keeps it");
        true
    }

    /// The unit-added hook's half (`EEPlayer::OnBuildingCompleted` 0055c315 from
    /// `EEPlayer::AddUnit`): an animal placed in play (a calf, a trigger's) is put down to join
    /// a herd once the tick's units are added. Units a builder or a
    /// loader places before the first tick do not, and neither does a unit that is no herd
    /// animal. A calf already waiting keeps its place and what its birth gave it.
    pub(crate) fn queue_herd_join(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let id = self.units()[crate::map::index(index)].id;
        let joining = Joining { id, mother: NO_UNIT, size: GROWN, grow_at: 0 };
        let _ = self.queue_joining(index, joining, false);
    }

    /// Unit `index` waits to join a herd as `joining` says, when herds are live and it is a
    /// herd animal; one already waiting takes `joining` in its place when `replace`, and is
    /// otherwise left as it is. Returns whether it waits.
    fn queue_joining(&mut self, index: u32, joining: Joining, replace: bool) -> bool {
        let unit = self.units()[crate::map::index(index)];
        assert_eq!(joining.id, unit.id, "the unit's own");
        if !self.herds.live || self.herd_animal(&unit).is_none() {
            return false;
        }
        if let Some(waiting) = self.herds.pending().iter().position(|j| j.id == unit.id) {
            if replace {
                self.herds.pending[waiting] = joining;
            }
            return true;
        }
        let count = usize::from(self.herds.pending_count);
        crate::room::place("animals waiting for a herd", count, PENDING_MAX);
        self.herds.pending[count] = joining;
        self.herds.pending_count += 1;
        assert!(usize::from(self.herds.pending_count) <= PENDING_MAX, "a bounded list");
        assert_eq!(self.herds.pending()[count], joining, "at the back");
        true
    }

    /// Unit `index`, as its owner adds it (`EEPlayer::OnBuildingCompleted` 0055c315 from
    /// `EEPlayer::AddUnit`): a herd animal joins or founds its herd at once
    /// ([`World::join_herd`]), as a newborn when it waits as one.
    pub(crate) fn join_added_animal(&mut self, index: u32) {
        self.queue_herd_join(index);
        let id = self.units()[crate::map::index(index)].id;
        let Some(at) = self.herds.pending().iter().position(|j| j.id == id) else { return };
        let joining = self.herds.pending[at];
        let count = usize::from(self.herds.pending_count);
        self.herds.pending.copy_within(at + 1..count, at);
        self.herds.pending_count -= 1;
        let _ = self.join_herd(index, joining);
        assert!(self.herds.pending().iter().all(|j| j.id != id), "it waits no more");
        assert!(usize::from(self.herds.pending_count) < count, "one fewer waits");
    }

    /// The game is under way (`DAT_00918e94`'s byte 3): from the first tick on, animals added
    /// join herds.
    pub(crate) fn start_herds(&mut self) {
        self.herds.live = true;
    }

    /// The tick's end has added its units, each animal among them in its herd by now
    /// ([`World::join_added_animal`]): any still waiting, put down between ticks, joins or founds
    /// a herd ([`World::join_herd`]) when it stands as a herd animal; one that died in the tick
    /// is passed over.
    pub(crate) fn join_waiting_animals(&mut self) {
        let count = usize::from(self.herds.pending_count);
        let waiting = self.herds.pending;
        self.herds.pending_count = 0;
        for joining in &waiting[..count] {
            let Some(index) = self.index_of(joining.id) else { continue };
            if !self.units()[crate::map::index(index)].alive {
                continue;
            }
            let _ = self.join_herd(index, *joining);
        }
        assert_eq!(self.herds.pending_count, 0, "joining queues nothing");
        assert!(self.herds.live, "the game is under way");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::herds::{Animal, HERDS_MAX, Herd, Member};
    use crate::world::World;
    use crate::world::tests::Fixture;
    use rts_engine::random::Random;

    use super::*;

    /// The deer's class, family 17, added to the fixture's as object 5.
    const DEER: u16 = 5;

    fn deer() -> Animal {
        Animal {
            index: 0,
            object: i32::from(DEER),
            size_minimum: 8,
            size_maximum: 8,
            breeds: true,
            breed_minimum: 120_000,
            breed_maximum: 130_000,
            roam_minimum: 2,
            roam_maximum: 2,
            wander_minimum: 50_000,
            wander_maximum: 180_000,
            newborn_size: 0.45,
            growth: 0.005,
            growth_milliseconds: 4000,
            join_distance: 20,
            ..Animal::default()
        }
    }

    fn with_deer(body: impl FnOnce(&mut World<'_>)) {
        let mut fixture = Fixture::new();
        let mut class = fixture.classes[1];
        class.family = 0x11;
        class.attack = 0.0;
        class.scan_milliseconds = 1500;
        fixture.classes.push(class);
        let mut storage = std::vec![Herd::EMPTY; HERDS_MAX];
        let records = [deer()];
        let mut world = fixture.world(11);
        world.set_animals(&records, &mut storage);
        body(&mut world);
    }

    /// A herd of two whose birth time has passed gives birth at its next update: the mother's
    /// chance, the calf's bob phase (`Reset`) and Idle's two draws (`InitializeUnit`), then the
    /// next birth from now (`FUN_0049da90`, `FUN_0049eb14`). The calf stands on its mother's tile, waits, and at the next tick's
    /// start joins her herd as a growing member with her as its mother, drawing its next wander
    /// (`FUN_0049c882`); the rectangle is not small, so no margin is drawn.
    #[test]
    fn a_herd_gives_birth_and_the_calf_joins_as_it_is_added() {
        with_deer(|world| {
            let first = world.spawn(0, DEER, 3.5, 3.5, None).unwrap();
            let _second = world.spawn(0, DEER, 4.5, 3.5, None).unwrap();
            world.assign_herds(0);
            world.step();
            world.herds.herds[0].birth_at = 0;
            world.herds.herds[0].due = 0;
            let units = world.units().len();
            let mut expected = Random::with_state(world.random_state());
            world.update_herds();
            let chance = expected.generate();
            assert!(chance > MOTHER_OF_FEW, "this seed takes the second pass");
            let _bob_phase = expected.generate();
            let _idle = (expected.generate(), expected.generate());
            let wait = expected.integer_stored(120_000, 130_000);
            assert_eq!(world.random_state(), expected.state(), "five draws in order");
            assert_eq!(world.units().len(), units + 1, "a calf");
            let calf = world.units()[units];
            assert_eq!(calf.tile(), (3, 3), "on the mother's tile: the front-most grown member");
            assert_eq!((calf.x, calf.y), (3.5, 3.5), "at its centre");
            assert_eq!(calf.scan_milliseconds, 1500, "its class's scan countdown");
            // No facing is drawn (the draw is the bob phase): `CreateUnitAtTile` turns it to π.
            assert_eq!(calf.yaw, core::f32::consts::PI, "made facing π");
            assert_eq!(world.herds().all()[0].birth_at, 50 + u32::try_from(wait).unwrap());
            let waiting = world.herds().pending()[0];
            assert_eq!((waiting.id, waiting.mother, waiting.size), (calf.id, first, 0.45));
            assert_eq!(waiting.grow_at, 50 + FIRST_GROWTH, "4 s from now");
            assert_eq!(world.calves_of(first), 1, "she keeps it");
            let listed = |world: &World<'_>| {
                let (calves, count) = world.calves_listed(first);
                calves[..count].to_vec()
            };
            assert_eq!(listed(world), [calf.id], "and a save lists it");
            let mut expected = Random::with_state(world.random_state());
            world.join_waiting_animals();
            let _ = expected.integer_stored(50_000, 180_000);
            assert_eq!(world.random_state(), expected.state(), "the member's next wander only");
            let herd = world.herds().all()[0];
            let member = herd.members()[herd.position(calf.id).unwrap()];
            assert_eq!((member.mother, member.size, member.grow_at), (first, 0.45, 4050));
            assert_eq!(herd.growing, 1, "a growing member");
            assert!(world.herds().pending().is_empty(), "nothing waits");
            // Her next, smaller, is sorted before it.
            let next = Joining { id: 0, mother: first, size: 0.45, grow_at: 0 };
            let second = world.spawn(0, DEER, 3.5, 3.5, None).unwrap();
            world.herds.pending[0] = Joining { id: second, ..next };
            world.herds.pending_count = 1;
            assert_eq!(listed(world), [second, calf.id], "by rising size");
        });
    }

    /// `EEPlayer::AddUnit` calls slot 48 and with it `AssignAnimalToHerd` (00554bfd at 0055c361)
    /// before the next unit is added, so an animal made in a tick is in its herd, its draws
    /// made, once its owner has added it, and nothing of it waits for the players after.
    #[test]
    fn an_added_animal_joins_its_herd_before_the_next_player_adds() {
        with_deer(|world| {
            world.step();
            world.added.ticking = true;
            let deer = world.spawn(0, DEER, 3.5, 3.5, None).unwrap();
            assert_eq!(world.herds().all().len(), 0, "no herd before it is added");
            world.place_queued_units();
            let before = world.random_state();
            world.add_pending_units();
            assert_ne!(world.random_state(), before, "the herd's draws, as it is added");
            assert_eq!(world.herd_of(deer), Some(0), "founded");
            assert!(world.herds().pending().is_empty(), "nothing waits");
            let after = world.random_state();
            world.join_waiting_animals();
            assert_eq!(world.random_state(), after, "no draw is left for the tick's end");
            world.added.ticking = false;
        });
    }

    /// A bird is born with the tilt of the ground under it, held until it flies and kept as the
    /// pitch its first step climbs from (0061ed60 at 0061ee95 and 0061ef33). A land animal's is
    /// read from the ground, so it keeps none, and a class without the flags is born level.
    #[test]
    fn a_bird_is_born_tilted_as_its_ground() {
        let born = |unit_class: i32, tilts: (bool, bool)| {
            let mut fixture = Fixture::new();
            (fixture.classes[1].unit_class, fixture.classes[1].tilts) = (unit_class, tilts);
            let mut world = fixture.world(7);
            let side = world.map().side();
            for y in 5..=side {
                for x in 0..=side {
                    assert!(world.map_mut().restore_height(y * (side + 1) + x, 1.0));
                }
            }
            let id = world.spawn_made(0, 1, (4.5, 4.5)).unwrap();
            *world.unit(id).unwrap()
        };
        let bird = born(crate::physics::AIR_ANIMAL, (true, true));
        assert!(bird.attitude.pitch < -0.1, "made facing pi, down the slope");
        assert_eq!(bird.held_tilt.map(|t| t.0), Some(bird.attitude.pitch), "it stands so");
        let level = born(crate::physics::AIR_ANIMAL, (false, false));
        assert_eq!((level.attitude.pitch, level.held_tilt), (0.0, None), "no flags");
        let goat = born(fixture_class(), (true, true));
        assert_eq!((goat.attitude.pitch, goat.held_tilt), (0.0, None), "the ground gives it");
    }

    /// The fixture's own unit class of object 1, a land unit's.
    fn fixture_class() -> i32 {
        Fixture::new().classes[1].unit_class
    }

    /// An animal made during a tick is in a herd when the tick ends (`EEPlayer::AddUnit`
    /// 005549d1 at `AddPendingUnits` 0055f8bb), not at the next one's start.
    #[test]
    fn an_animal_made_in_a_tick_joins_a_herd_by_its_end() {
        with_deer(|world| {
            world.step();
            assert_eq!(world.herds().all().len(), 0, "no animal, no herd");
            let mut made = None;
            world.step_with(&mut |world| {
                if made.is_none() {
                    made = Some(world.spawn_made(0, DEER, (3.5, 3.5)).unwrap());
                    assert_eq!(world.herds().all().len(), 0, "it waits for the tick's end");
                }
            });
            let herds = world.herds();
            assert_eq!(herds.all().len(), 1, "it founded a herd");
            assert!(herds.all()[0].position(made.unwrap()).is_some(), "its own");
            assert!(herds.pending().is_empty(), "nothing waits between ticks");
        });
    }

    /// The mother: a member keeping one or two calves when the chance is won; otherwise a grown
    /// member with none at once, or the front-most grown member keeping calves while some
    /// member keeps at most two; none when every grown member keeps three.
    #[test]
    fn the_mother_is_chosen_by_her_calves() {
        with_deer(|world| {
            let ids = [(3.5, 3.5), (4.5, 3.5), (5.5, 3.5)]
                .map(|(x, y)| world.spawn(0, DEER, x, y, None).unwrap());
            let herd = &mut world.herds.herds[0];
            (herd.member_count, herd.size_maximum) = (3, 8);
            for (m, id) in ids.iter().enumerate() {
                herd.members[m] =
                    Member { id: *id, size: 1.0, mother: NO_UNIT, ..Member::default() };
            }
            world.herds.count = 1;
            let keep = |world: &mut World<'_>, mother: u32, calves: usize| {
                for slot in 0..calves {
                    world.herds.pending[slot] =
                        Joining { id: 100 + mother, mother, size: 0.5, grow_at: 0 };
                }
                world.herds.pending_count = u16::try_from(calves).unwrap();
            };
            // Draws until the next is past the chance, so each choice takes the second pass.
            let draw = |world: &mut World<'_>| {
                for _ in 0..64 {
                    let next = Random::with_state(world.random_state()).generate();
                    if next > MOTHER_OF_FEW {
                        return next;
                    }
                    let _ = world.random_fraction();
                }
                unreachable!("a draw past the chance comes soon")
            };
            // Grown with no calf: the last member at once.
            assert!(draw(world) > MOTHER_OF_FEW);
            assert_eq!(world.choose_mother(0), Some(ids[2]));
            // Every member keeps three: none.
            world.herds.herds[0].member_count = 1;
            keep(world, ids[0], 3);
            assert!(draw(world) > MOTHER_OF_FEW);
            assert_eq!(world.choose_mother(0), None, "three calves are too many");
            keep(world, ids[0], 2);
            assert!(draw(world) > MOTHER_OF_FEW);
            assert_eq!(world.choose_mother(0), Some(ids[0]), "two are not");
            assert_eq!(world.calves_of(ids[0]), 2);
        });
    }
}

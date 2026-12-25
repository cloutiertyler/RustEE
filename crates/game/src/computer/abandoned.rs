//! A site its builder leaves before any work is done on it (`AIHandleUnfinishedSiteRemoved`
//! 00468218, read in the decompilation and the disassembly; `notes/computer_players.md` 3.3.18).
//!
//! A build goal's slot 19 (0060cace) is called on every goal of the queue by `ClearGoalQueue`
//! (005e9664, for queue 0) before any is destroyed, and on the head by `AdvanceGoalQueue`
//! (005eae25) before it is popped. For a computer player's unit, a goal whose site is unfinished
//! (`+0x340` clear) hands it to the build manager:
//!
//! - a site with no hit points left, or with a builder still counted on it (`+0x274`: the
//!   goal's own count is taken off only when the goal is destroyed, 0060bc04, so a builder that
//!   has worked leaves the site as it is), is left alone;
//! - the free citizen nearest the site's point on its land (`FindNearestCitizen` 0048f41c,
//!   [`super::Computers::nearest_builder`]) puts the site first in its build queue
//!   (`PutSiteFirstInBuildQueue` 005e8a3b);
//! - with no such citizen the site goes, unless it is a Town Center, a Capitol or a Civic Center
//!   ([`KEPT`]): removed (slot 24 with 0, 0, 0), its price given back for resources 2 to 6 (tech
//!   slot 3 for producer 0x20, then player slots 0x6c and 0x48), and its class filed again
//!   (`QueueBuilding` 0046802d, forced, at the back, without its tile).
//!
//! A builder that dies brings both the loss hook (`computer::site_handoff`) and this: `Kill`
//! (005ed43f) tells its player first and clears the goals after, when the citizen the hook sent
//! has not counted itself yet, so a second one is sent, or the site goes.
//!
//! A builder that changes hands brings it twice (`ChangeUnitOwner_00638670`): the new unit's
//! copy of the goal is cleared first, and the new owner's manager sends a citizen of its own to
//! the old owner's site, or removes it and takes its price; then the old unit's kill clears its
//! own, for the old owner (seen in NeoEE: oracle seed 40005, tick 8820).
//!
//! The search and the removal read and change only the world. The class to file waits in the
//! world's mailbox while its player's state is out thinking (`super::site_handoff`), so it joins
//! the queue a little later in that think **[port]**.

use crate::behavior::{Goal, Target};
use crate::world::{STOCKPILE_SLOTS, World};

/// The classes whose sites are never removed (00468279..0046828e).
const KEPT: [u16; 3] = [0x2b, 0x23, 0x29];
/// The producer the price is asked at (004682e3, `push 0x20`).
const PRICED_AT: u16 = 0x20;

impl World<'_> {
    /// Slot 19 of the head goal of unit `index`, about to be popped (`AdvanceGoalQueue`).
    pub(crate) fn head_goal_leaves(&mut self, index: u32) {
        let goal = self.units()[crate::map::index(index)].goal;
        self.build_goal_leaves(index, &goal);
    }

    /// Slot 19 of every goal of unit `index`'s queue, about to be emptied (`ClearGoalQueue`):
    /// the head, the order its auto waypoints lead to, and those behind, each read as its turn
    /// comes, for an answer before it may have changed the queue.
    pub(crate) fn goals_leave(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        if self.computer_state.players[usize::from(unit.owner)].is_none() {
            return;
        }
        self.build_goal_leaves(index, &unit.goal);
        if unit.chain.head(&unit.goal).is_some() {
            self.build_goal_leaves(index, &unit.chain.order);
        }
        for at in 0..crate::goal_queues::QUEUED_MAX {
            let unit = &self.units()[crate::map::index(index)];
            let Some(goal) = self.goals_queued(unit).get(at).copied() else { break };
            self.build_goal_leaves(index, &goal);
        }
        assert!(unit.owner != 0, "the world keeps no computer player");
        assert!(unit.owner == self.units()[crate::map::index(index)].owner, "its own still");
    }

    /// `FUN_0060cace` for `goal`, one of unit `index`'s, and the manager's answer (00468218).
    fn build_goal_leaves(&mut self, index: u32, goal: &Goal) {
        let owner = self.units()[crate::map::index(index)].owner;
        self.site_left(owner, goal, &[]);
    }

    /// The build goal `goal` of a unit of `owner` leaves; `held` are the units not free for it.
    /// A converted builder's cloned goal leaves as its *new* owner's (`World::cloned_goals_end`),
    /// so that player's manager answers for a site that is still the old owner's.
    pub(crate) fn site_left(&mut self, owner: u8, goal: &Goal, held: &[u32]) {
        let Target::Build { site, work, .. } = goal.target else { return };
        if work.counted || self.computer_state.players[usize::from(owner)].is_none() {
            return;
        }
        let Some(at) = self.index_of(site).map(|at| self.chain_head(at)) else { return };
        let found = self.units()[crate::map::index(at)];
        let standing = found.alive && found.hit_points > 0 && found.foundation;
        if !standing || self.builders_counted(found.id) > 0 {
            return;
        }
        let Some(kit) = self.answer_kit else { return };
        let (x, y) = self.anchor(&found);
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else { return };
        match kit.computers().nearest_builder_but(self, owner, ((x, y), found.class), held) {
            Some(builder) => {
                let index = self.index_of(builder).expect("a free citizen stands");
                if self.strands_later(builder) {
                    // It dies before it takes a step: no goal, and the site first in its queue,
                    // which its death empties and tells nobody of.
                    let body = self.unit_mut(index);
                    (body.goal, body.chain) = (Goal::default(), crate::routes::Chain::default());
                    (body.builds[0], body.build_count) = (found.id, 1);
                } else if self.scripted(index) {
                    self.put_site_first(index, found.id);
                } else {
                    self.order_construct(owner, builder, found.id);
                }
            }
            None if KEPT.contains(&found.class) => {}
            None => self.take_site_away(owner, at),
        }
        assert!(owner != 0, "the world keeps no computer player");
        assert!(!work.counted, "a goal that never worked");
    }

    /// The branch with nobody free: the site at `at` removed, paid back and its class filed.
    fn take_site_away(&mut self, owner: u8, at: u32) {
        let class = self.units()[crate::map::index(at)].class;
        assert!(!KEPT.contains(&class), "a center stays");
        let back = super::build::tech_of(self, class)
            .map(|tech| self.price_at(owner, class, tech, Some(PRICED_AT)))
            .map_or([0; STOCKPILE_SLOTS], |price| self.adjusted(owner, &price));
        self.unit_mut(at).hit_points = 0;
        self.kill_as(at, crate::units::Killed::Gone);
        for (resource, amount) in back.iter().enumerate().skip(2) {
            self.credit(owner, resource, *amount);
        }
        self.file_class_again(owner, class);
        assert!(!self.units()[crate::map::index(at)].alive, "the site is gone");
    }
}

#[cfg(test)]
mod tests {
    use crate::behavior::{Goal, Target};
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// A site of `class` at (20, 20) of a computer player's, its price 5 wood, and the citizen
    /// going to build it, whose goals are then cleared: (the site stands, the helper at (24, 20)
    /// was sent, the classes filed, the wood given back).
    fn left(class: u16, (helper, counted): (bool, bool)) -> (bool, bool, u16, i32) {
        let mut result = (false, false, 0, 0);
        crate::behavior::citizens::tests::with_fixture(priced(class), |world| {
            result = left_in(world, class, (helper, counted));
        });
        result
    }

    /// A map of 24 tiles whose class 2 builds `class`, a building of two tiles for 5 wood.
    fn priced(class: u16) -> impl FnOnce(&mut Fixture) {
        move |fixture: &mut Fixture| {
            *fixture = Fixture::sized(24);
            fixture.classes.resize(44, crate::classes::Class::default());
            fixture.classes[2].unit_class = 6;
            fixture.classes[2].work_rate = 1.0;
            fixture.classes[2].inner_collision_sphere = 0.3;
            fixture.classes[4].unit_class = 2;
            fixture.classes[usize::from(class)] = crate::classes::Class {
                tech_id: 1034,
                tile_size: 2,
                unit_class: 2,
                hit_points: 100,
                ..fixture.classes[4]
            };
            let mut costs = [0; crate::world::STOCKPILE_SLOTS];
            costs[3] = 5;
            let object = i32::from(class);
            let tech = crate::techs::Tech { id: 1034, object, costs, ..Default::default() };
            let at = fixture.techs.partition_point(|t| t.id < 1034);
            fixture.techs.insert(at, tech);
        }
    }

    /// [`left`] on its world, whose citizens run the script.
    fn left_in(
        world: &mut crate::world::World<'_>,
        class: u16,
        (helper, counted): (bool, bool),
    ) -> (bool, bool, u16, i32) {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let site = world.spawn_foundation(1, class, (20.5, 20.5)).unwrap();
        let builder = world.spawn(1, 2, 19.5, 19.5, None).unwrap();
        let free = helper.then(|| world.spawn(1, 2, 24.5, 20.5, None).unwrap());
        let computers = Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(world);
        let at = world.index_of(builder).unwrap();
        let mut target = world.build_target(site);
        if let Target::Build { work, .. } = &mut target {
            work.counted = counted;
        }
        world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
        let wood = world.player(1).unwrap().stockpile[3];
        world.clear_goals(at);
        assert!(!world.units()[crate::map::index(at)].goal.is_some(), "its goals are gone");
        // Sent: the site first in its build queue (`order_site`), which Idle makes its goal.
        let sent = free.is_some_and(|f| {
            let u = world.unit(f).unwrap();
            u.build_count > 0 && u.builds[0] == site
        });
        (
            world.unit(site).is_some_and(|s| s.alive),
            sent,
            computers.computer(world, 1).request_count,
            world.player(1).unwrap().stockpile[3] - wood,
        )
    }

    /// 00468218, each way out: a free citizen is sent; with none a Barracks' site (34) goes, its
    /// 5 wood back and the class filed again, and a Capitol's (0x29) stays; a builder that has
    /// counted itself leaves everything as it is.
    #[test]
    fn a_site_left_before_any_work_is_handed_on_or_taken_away() {
        assert_eq!(left(34, (true, false)), (true, true, 0, 0), "the free citizen takes it");
        assert_eq!(left(34, (false, false)), (false, false, 1, 5), "gone, paid back, filed");
        assert_eq!(left(0x29, (false, false)), (true, false, 0, 0), "a center stays");
        assert_eq!(left(34, (false, true)), (true, false, 0, 0), "worked on: left alone");
        assert_eq!(left(34, (true, true)), (true, false, 0, 0), "and nobody is sent");
    }

    /// A trigger moves a computer player's Airport site and the citizen on its way to build it,
    /// as one group (005b32cb, `IssueMoveGoals_005db641`): the citizen's new goal drops the build
    /// goal and, nobody being free, the site is taken away while the order is carried out. The
    /// loop goes on past the dead member. The formation's slots decide who takes its goal first,
    /// so the pair is sent several ways, the builder on either side of the site.
    #[test]
    fn a_site_taken_away_inside_a_group_move_ends_nothing_else() {
        const AIRPORT: u16 = crate::runway_ground::AIRPORT;
        let airport = |fixture: &mut Fixture| {
            priced(43)(fixture);
            fixture.classes.resize(1 + usize::from(AIRPORT), crate::classes::Class::default());
            fixture.classes[usize::from(AIRPORT)] =
                crate::classes::Class { tech_id: -1, ..fixture.classes[43] };
        };
        for (from, to) in [17.5f32, 21.5].iter().flat_map(|from| {
            [(6.0f32, 6.0f32), (6.0, 18.0), (18.0, 6.0), (12.0, 18.0)].map(|to| (*from, to))
        }) {
            crate::behavior::citizens::tests::with_fixture(airport, |world| {
                let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
                let site = world.spawn_foundation(1, AIRPORT, (20.5, 20.5)).unwrap();
                let builder = world.spawn(1, 2, from, from, None).unwrap();
                let computers =
                    Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
                computers.start(world);
                let (at, of) = (world.index_of(builder).unwrap(), world.index_of(site).unwrap());
                let target = world.build_target(site);
                world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
                let mut group = [at, of];
                crate::triggers::to_area::walk(world, 1, &mut group, [to.0, to.1, 0.0], true);
                assert!(world.unit(site).is_none_or(|s| !s.alive), "the site is gone");
                let citizen = world.unit(builder).unwrap();
                assert!(citizen.alive, "the citizen goes on");
                assert!(
                    matches!(citizen.goal.target, Target::Location { .. }),
                    "where it was sent"
                );
                world.step();
                assert!(world.unit(builder).is_some_and(|u| u.alive), "and the game goes on");
            });
        }
    }

    /// A builder that passes to a computer player as it makes for its old owner's site, given
    /// away or converted: the goal's clone leaves as the new owner's (0060cace), whose free
    /// citizen is sent to the site that is not its own; with none free the site is taken away
    /// and the new owner paid for it.
    #[test]
    fn a_converted_builder_brings_its_new_owner_to_the_old_ones_site() {
        for (helper, converted) in [(true, false), (true, true), (false, false), (false, true)] {
            let two = |fixture: &mut Fixture| {
                priced(34)(fixture);
                fixture.players = fixture.players.max(3);
            };
            crate::behavior::citizens::tests::with_fixture(two, |world| {
                let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
                let site = world.spawn_foundation(2, 34, (20.5, 20.5)).unwrap();
                let builder = world.spawn(2, 2, 19.5, 19.5, None).unwrap();
                let free = helper.then(|| world.spawn(1, 2, 24.5, 20.5, None).unwrap());
                let computers =
                    Computers::new(world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
                computers.start(world);
                let at = world.index_of(builder).unwrap();
                let target = world.build_target(site);
                world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
                let wood = world.player(1).unwrap().stockpile[3];
                if converted {
                    world.convert(at, 1).expect("room for it");
                } else {
                    world.set_owner(at, 1);
                }
                let paid = world.player(1).unwrap().stockpile[3] - wood;
                let stands = world.unit(site).is_some_and(|s| s.alive);
                assert_eq!((stands, paid), (helper, if helper { 0 } else { 5 }), "{converted}");
                if let Some(free) = free {
                    let sent = world.unit(free).unwrap();
                    assert!(sent.build_count > 0, "the new owner's citizen is sent");
                    assert_eq!(sent.builds[0], site, "to the old owner's site");
                }
            });
        }
    }
}

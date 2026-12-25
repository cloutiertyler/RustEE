//! Auto waypoints that wait in the goal queue while the unit's one chain leads elsewhere.
//!
//! The original keeps every auto waypoint (`EEUGLocation+0x32`) as a goal of queue 0, so any
//! number of walks can wait there, each with its waypoints and the goal they lead to. An
//! order given to a unit that fights replaces the attack at the head alone
//! (`PushUnitGoal_005f05bd` without keep), and the walk the attack interrupted stays behind it
//! and is taken up again when the new order is done. The port keeps the waypoints of one walk
//! in [`Chain`]: when another route needs it while a walk's waypoints still wait, they are laid
//! down in the queue as goals marked [`Goal::auto`], the goal they lead to behind them, and a
//! marked goal that comes to the head takes its run up into the chain again. So a waiting goal
//! may be marked and the head never is.

use crate::behavior::{Goal, Point, Target};
use crate::far_waypoints::WAYPOINTS_MAX;
use crate::goal_queues::Spot;
use crate::routes::{Chain, route_key};
use crate::world::World;

impl World<'_> {
    /// Lays unit `index`'s waiting waypoints ([`World::chain_waits`], or those behind the attack
    /// at its head) down in its goal queue and empties the chain, for another route to take it
    /// or another goal the attack's place.
    pub(crate) fn lay_waypoints_down(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let chain = unit.chain;
        let behind_head = chain.waits_behind(&unit.goal, &self.goal_front(&unit));
        if !behind_head && !self.chain_waits(&unit) {
            return;
        }
        let leads = |goal: &Goal| chain.leads_from(goal);
        let goals = self.goals_queued(&unit);
        // The place in the queue the first of them not in it yet takes.
        let at = goals.iter().position(leads).filter(|_| !behind_head);
        let place = at.map_or(0, |at| at + 1);
        assert!(at.is_some() || behind_head, "the chain waits somewhere");
        let count = chain.waypoints();
        // Behind an attack no waypoint is a goal of the queue yet, but the goal they lead to is;
        // an interrupted walk's first waypoint is, and the goal it leads to is not.
        let (laid, first) =
            if chain.behind { (count, None) } else { (count - 1, Some(goals[place - 1])) };
        if chain.behind && place == goals.len() {
            return;
        }
        if let Some(first) = first {
            let at = u32::try_from(place - 1).expect("bounded");
            self.goal_queued_set(index, at, first.as_auto());
        }
        // The goal an interrupted walk leads to takes its points from beside the first waypoint.
        let points = first.map_or((None, None), |_| self.goal_points_taken(index, place - 1));
        let mut next = place;
        let player = !chain.behind && chain.order.player;
        // Room for all of them is made at once: a queue may be thousands long.
        let blank = Goal { target: Target::location(0, 0), player, attempts: 0 }.as_auto();
        if laid > 0 {
            self.goals_open(index, place, blank, laid);
        }
        for from_nearest in count - laid..count {
            // Those past the interrupted walk's first, nearest first.
            let target = self.waypoint_target(&chain, from_nearest);
            let goal = Goal { target, player, attempts: 0 }.as_auto();
            self.goal_queued_set(index, u32::try_from(next).expect("bounded"), goal);
            next += 1;
        }
        if !chain.behind {
            self.goal_insert(index, next, chain.order, points.0);
            self.goal_stands(index, u32::try_from(next).expect("bounded"), points.1);
        }
        let chain = &mut self.unit_mut(index).chain;
        chain.behind = false;
        chain.clear_waypoints();
        let unit = self.units()[crate::map::index(index)];
        assert!(next >= place, "they follow the goal they waited at");
        assert!(!self.chain_waits(&unit), "none in the chain");
    }

    /// A marked goal that came to the head of unit `index`'s queue: its run of waypoints becomes
    /// the unit's chain, the goal behind them its order, which keeps its point while they head
    /// the queue. A run that leads to nothing is walked as plain location goals **[port]**.
    pub(crate) fn take_waypoints_up(&mut self, index: u32) {
        let head = self.units()[crate::map::index(index)].goal;
        if !head.auto() {
            return;
        }
        self.lay_waypoints_down(index);
        let unit = self.units()[crate::map::index(index)];
        let queued = self.goals_queued(&unit).iter();
        // The nearest a chain holds with the head; the next of a longer run is its order, and
        // takes up the rest when it comes to the head.
        let run = queued.take_while(|goal| goal.auto()).take(WAYPOINTS_MAX - 1).count();
        let mut chain = self.chain_of_run(index, run);
        self.waypoint_push(&mut chain, waypoint(&head));
        let (order, spot): (Goal, Spot) = self.goal_pop_front(index);
        let unit = self.unit_mut(index);
        if order.is_some() {
            (chain.order, chain.routed) = (order, Some(route_key(&order.target)));
            (unit.chain, unit.spot) = (chain, spot);
        }
        unit.goal = Goal { target: head.target, player: head.player, attempts: 0 };
        let unit = self.units()[crate::map::index(index)];
        assert!(!order.is_some() || unit.chain.head(&unit.goal).is_some(), "the waypoint leads");
        assert!(!unit.goal.auto(), "the head is not marked");
    }

    /// With an attack at the head of unit `index`'s queue and a laid run right behind it, the
    /// run becomes the chain's waypoints waiting behind the attack, for new ones to go in front
    /// of them. Whether there was one.
    pub(crate) fn laid_wait_behind(&mut self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.goal.is_some(), "an attack at the head");
        if !self.goals_queued(&unit).first().is_some_and(Goal::auto) {
            return false;
        }
        self.lay_waypoints_down(index);
        let queued = self.goals_queued(&unit).iter();
        let run = queued.take_while(|goal| goal.auto()).take(WAYPOINTS_MAX).count();
        if run == self.goals_queued(&unit).len() {
            return false;
        }
        let mut chain = self.chain_of_run(index, run);
        (chain.behind, chain.routed) = (true, Some(route_key(&unit.goal.target)));
        self.unit_mut(index).chain = chain;
        assert!(run > 0, "at least the first");
        true
    }

    /// The first `run` goals behind unit `index`'s head, laid waypoints, taken out of its queue
    /// as a chain leading nowhere yet.
    fn chain_of_run(&mut self, index: u32, run: usize) -> Chain {
        let mut chain = Chain::default();
        for place in (0..run).rev() {
            let goal = self.goals_queued(&self.units()[crate::map::index(index)])[place];
            self.waypoint_push(&mut chain, waypoint(&goal));
        }
        self.goals_cut(index, run);
        assert_eq!(chain.waypoints(), run, "the whole run");
        assert!(!chain.behind && !chain.order.is_some(), "leading nowhere");
        chain
    }
}

/// The laid goal `goal` as a chain keeps a waypoint: its tile, its point, whether it engages.
fn waypoint(goal: &Goal) -> ((u16, u16), Point, bool) {
    assert!(goal.auto(), "a laid waypoint");
    let Target::Location { x, y, point, facing } = goal.target else {
        unreachable!("an auto waypoint is a location goal")
    };
    assert!(goal.is_some(), "a goal");
    ((x, y), point, facing.engage)
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "small values")]
mod tests {
    use super::*;
    extern crate std;
    use crate::behavior::action;

    /// Goal queue 0 as the original holds it, the head first: each goal's place, or `None` for
    /// an attack, and whether it is an auto waypoint.
    type Model = std::vec::Vec<(Option<(u16, u16)>, bool)>;

    fn entry(goal: &Goal, auto: bool) -> (Option<(u16, u16)>, bool) {
        match goal.target {
            Target::Location { x, y, .. } => (Some((x, y)), auto),
            _ => (None, auto),
        }
    }

    /// The port's queue written out as the original's: the chain's waypoints where they wait.
    fn held(world: &World<'_>, index: u32) -> Model {
        let unit = world.units()[crate::map::index(index)];
        let chain = unit.chain;
        let mut model = Model::new();
        let whole = |model: &mut Model| {
            for at in (0..usize::from(chain.count)).rev() {
                model.push((Some(chain.tiles[at]), true));
            }
            if !chain.behind {
                model.push(entry(&chain.order, chain.order.auto()));
            }
        };
        let walking = chain.head(&unit.goal).is_some();
        let mut written = walking;
        if walking {
            whole(&mut model)
        } else {
            model.push(entry(&unit.goal, false))
        }
        if !walking && chain.waits_behind(&unit.goal, &world.goal_front(&unit)) {
            whole(&mut model);
            written = true;
        }
        for goal in world.goals_queued(&unit) {
            if !written && !goal.auto() && chain.head(goal).is_some() {
                whole(&mut model);
                written = true;
            } else {
                model.push(entry(goal, goal.auto()));
                if !written && chain.behind && chain.count > 0 && chain.routed(&goal.target) {
                    whole(&mut model);
                    written = true;
                }
            }
        }
        model
    }

    /// Each auto waypoint that comes up is activated (`AdvanceGoalQueue` 005eae25, slot 21): one
    /// that lets the unit fight makes its target scan due at once (`EEUGLocation::Activate`
    /// 0061529e, `+0x2ac`), as NeoEE's 0x0500001f shows at tick 3198 of the hunt's game 10004;
    /// one that does not leaves the count as it was.
    #[test]
    fn a_waypoint_that_comes_up_makes_the_scan_due() {
        use crate::behavior::Facing;
        for engages in [true, false] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let mut world = fixture.world(3);
            let walker = world.spawn(1, 1, 24.5, 32.5, None).unwrap();
            let index = world.index_of(walker).unwrap();
            world.unit_mut(index).action = action::IDLE;
            let facing = Facing::NONE.with_engage(engages);
            let target = Target::Location { x: 40, y: 32, point: Point::Centre, facing };
            world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
            world.push_group_waypoints(index, &[[28.5, 32.5, 0.0], [32.5, 32.5, 0.0]], false);
            world.unit_mut(index).scan_milliseconds = 1600;
            assert_eq!(world.advance_goal(index), Some(action::PREPARE_TO_MOVE));
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(unit.chain.head(&unit.goal), Some((32, 32)), "the second waypoint");
            assert_eq!(unit.scan_milliseconds, if engages { 0 } else { 1600 });
        }
    }

    /// A run of more laid waypoints than a chain holds is walked in its order to the goal it
    /// leads to: the chain takes the nearest, and the rest when they are done.
    #[test]
    fn a_run_longer_than_a_chain_is_walked_in_order() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(3);
        let walker = world.spawn(1, 1, 24.5, 32.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        world.unit_mut(index).action = action::IDLE;
        let walk = |x, y| Goal { target: Target::location(x, y), player: false, attempts: 0 };
        world.push_goal(index, walk(20, 20), false);
        let long = u16::try_from(WAYPOINTS_MAX + 9).unwrap();
        // Neighbours differ, so one passed over or done twice shows.
        let place = |at: u16| (16 + at % 31, 16 + at % 29);
        for at in 0..long {
            let (x, y) = place(at);
            world.goal_push_back(index, walk(x, y).as_auto(), None);
        }
        world.goal_push_back(index, walk(50, 50), None);
        for at in 0..long {
            assert!(world.advance_goal(index).is_some(), "the next goal starts");
            let head = world.units()[crate::map::index(index)].goal;
            assert_eq!(entry(&head, false).0, Some(place(at)), "waypoint {at}");
        }
        assert!(world.advance_goal(index).is_some(), "the goal they lead to");
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(entry(&unit.goal, false).0, Some((50, 50)), "the last");
        assert!(unit.queued.is_empty(), "nothing waits");
    }

    /// The gather an interrupted walk leads to is a goal of the queue in the original, with its
    /// point (`+0x20`) and standing point (`+0x2c`): both come back with it, whether its
    /// waypoints waited in the chain or were laid down for another walk, and through a save.
    #[test]
    fn an_interrupted_walk_to_a_gather_keeps_its_points() {
        use crate::behavior::Mode;
        for (laid, saved) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(3);
            let tree = world.spawn(0, 3, 40.5, 32.5, None).unwrap();
            let enemy = world.spawn(2, 1, 24.5, 36.5, None).unwrap();
            let citizen = world.spawn(1, 2, 24.5, 32.5, None).unwrap();
            let index = world.index_of(citizen).unwrap();
            world.unit_mut(index).action = action::IDLE;
            let target =
                Target::Gather { resource: Some(tree), storage: None, mode: Mode::Resource };
            let gather = Goal { target, player: true, attempts: 0 };
            world.push_goal(index, gather, false);
            let points = (Some((39.25, 32.75, 0.0)), Some((39.5, 31.5)));
            (world.unit_mut(index).spot, world.unit_mut(index).approach) = points;
            world.push_group_waypoints(index, &[[28.5, 32.5, 0.0], [32.5, 32.5, 0.0]], false);
            let attack = Target::Unit { id: enemy, tile: (24, 36) };
            world.push_goal(index, Goal { target: attack, player: false, attempts: 0 }, true);
            // The attack stands somewhere of its own.
            world.unit_mut(index).approach = Some((24.5, 35.5));
            if laid {
                world.lay_waypoints_down(index);
                assert_eq!(world.units()[crate::map::index(index)].queued.len(), 3, "laid");
            }
            let mut other = crate::world::tests::Fixture::sized(32);
            other.players = 3;
            let mut loaded = other.world(9);
            if saved {
                let mut bytes = std::vec![0u8; 1 << 22];
                let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
                crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            }
            let world = if saved { &mut loaded } else { &mut world };
            for _ in 0..3 {
                assert!(world.advance_goal(index).is_some(), "the next goal starts");
            }
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(unit.goal.target, target, "the gather heads the queue");
            assert_eq!((unit.spot, unit.approach), points, "laid {laid}, saved {saved}");
        }
    }

    /// An attack goal keeps the point GetDestination stored in it (`EEUGAttackUnit+0x20`, slot 31
    /// 0060b9e8) while another attack goes before it, and has it when it comes back, through its
    /// waypoints too; one that stored none has none of the other's (NeoEE's sea game 840: the
    /// attack of 0x07000043 back at tick 7738 still stands at (23.25, 65.75), where the port left
    /// the finished attack's (27.65, 70.78), and gave way to a comrade beside that at 7762). Here
    /// the same, 40 tiles up.
    #[test]
    fn an_interrupted_attack_keeps_its_point() {
        for (walks, laid) in [(false, false), (true, false), (true, true)] {
            for point in [Some((23.25, 25.75)), None] {
                let mut fixture = crate::world::tests::Fixture::sized(32);
                fixture.players = 3;
                let mut world = fixture.world(3);
                let soldier = world.spawn(1, 1, 27.0, 28.5, None).unwrap();
                let first = world.spawn(2, 1, 23.5, 26.5, None).unwrap();
                let second = world.spawn(2, 1, 26.5, 30.5, None).unwrap();
                let index = world.index_of(soldier).unwrap();
                world.unit_mut(index).action = action::IDLE;
                let attack = |id, tile| Goal {
                    target: Target::Unit { id, tile },
                    player: true,
                    attempts: 0,
                };
                world.push_goal(index, attack(first, (23, 26)), false);
                world.unit_mut(index).approach = point;
                if walks {
                    world.push_group_waypoints(index, &[[22.5, 28.5, 0.0]], false);
                }
                world.push_goal(index, attack(second, (26, 30)), true);
                let unit = world.units()[crate::map::index(index)];
                assert_eq!(unit.approach, None, "the new attack's is its own");
                world.unit_mut(index).approach = Some((27.650_076, 30.778_984));
                if laid {
                    world.lay_waypoints_down(index);
                }
                for _ in 0..=u32::from(walks) {
                    assert!(world.advance_goal(index).is_some(), "the next goal starts");
                }
                let unit = world.units()[crate::map::index(index)];
                assert_eq!(unit.goal.target, attack(first, (23, 26)).target, "back");
                assert_eq!(unit.approach, point, "walks {walks}, laid {laid}");
            }
        }
    }

    /// A computer's attack with a firing spot (00459ca3), given to a unit whose attack
    /// interrupted a walk, when the spot is the place of the walk's first waypoint: the spot
    /// and the attack go before the walk, which waits whole, and is taken up after them (oracle
    /// seed 40004, tick 4502, where the port put the walk first).
    #[test]
    fn a_firing_spot_on_a_waiting_waypoint_goes_before_the_walk() {
        use crate::behavior::Facing;
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        let walker = world.spawn(1, 1, 24.5, 32.5, None).unwrap();
        let first = world.spawn(2, 1, 24.5, 36.5, None).unwrap();
        let second = world.spawn(2, 1, 28.5, 36.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        world.unit_mut(index).action = action::IDLE;
        let walk = |x| Goal {
            target: Target::Location { x, y: 32, point: Point::Centre, facing: Facing::NONE },
            player: true,
            attempts: 0,
        };
        let attack =
            |id, x| Goal { target: Target::Unit { id, tile: (x, 36) }, player: true, attempts: 0 };
        world.push_goal(index, walk(40), false);
        world.push_group_waypoints(index, &[[28.5, 32.5, 0.0], [32.5, 32.5, 0.0]], false);
        world.push_goal(index, attack(first, 24), true);
        world.push_goal(index, attack(second, 28), false);
        world.push_goal(index, walk(28), true);
        let place = |x| Some((x, 32));
        let walked = [(place(28), true), (place(32), true), (place(40), false)];
        let mut whole = std::vec![(place(28), false), (None, false)];
        whole.extend(walked);
        assert_eq!(held(&world, index), whole, "the spot, the attack, then the walk");
        for _ in 0..2 {
            assert!(world.advance_goal(index).is_some(), "the next goal starts");
        }
        assert_eq!(held(&world, index), walked, "the walk taken up again");
    }

    /// Waypoints wait behind an attack, an order interrupts it, and a second attack on the same
    /// unit goes before both: the waypoints stay behind the attack they were made for.
    #[test]
    fn a_second_attack_on_the_same_unit_takes_no_waypoints() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        let walker = world.spawn(1, 1, 24.5, 32.5, None).unwrap();
        let enemy = world.spawn(2, 1, 24.5, 36.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        world.unit_mut(index).action = action::IDLE;
        let walk = |x| Goal { target: Target::location(x, 32), player: true, attempts: 0 };
        let target = Target::Unit { id: enemy, tile: (24, 36) };
        let attack = Goal { target, player: false, attempts: 0 };
        world.push_goal(index, walk(40), false);
        world.push_goal(index, attack, true);
        world.push_group_waypoints(index, &[[28.5, 32.5, 0.0], [32.5, 32.5, 0.0]], true);
        world.push_goal(index, walk(21), true);
        world.push_goal(index, attack, true);
        let place = |x| Some((x, 32));
        let follow = [(place(28), true), (place(32), true), (place(40), false)];
        let mut whole = std::vec![(None, false), (place(21), false), (None, false)];
        whole.extend(follow);
        assert_eq!(held(&world, index), whole, "behind the first attack");
        for _ in 0..3 {
            assert!(world.advance_goal(index).is_some(), "the next goal starts");
        }
        assert_eq!(held(&world, index), follow, "taken up after it");
    }

    /// Any run of orders (`PushUnitGoal_005f05bd` without keep), attacks met on the way (with
    /// it), firing spots (a walk with it), routes (in front of the head, 004a26e3, or at place 1
    /// behind a computer's attack) and goals done (005eae25) leaves the port's queue goal for
    /// goal what the original's deque of plain goals is, however many walks wait in it.
    #[test]
    fn any_number_of_walks_wait_in_the_queue() {
        let mut deepest = 0;
        for seed in 1..40u32 {
            let mut random = crate::random::Random::new(seed);
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(seed);
            world.set_war(1, 2, true);
            let walker = world.spawn(1, 1, 24.5, 32.5, None).unwrap();
            let enemy = world.spawn(2, 1, 40.5, 32.5, None).unwrap();
            let index = world.index_of(walker).unwrap();
            world.unit_mut(index).action = action::IDLE;
            // A few places come up again and again, as a group's do when it is sent back.
            let mut place = 0u16;
            let mut fresh = || {
                place += 1;
                (20 + place % 7, 30)
            };
            let order = |(x, y)| Goal { target: Target::location(x, y), player: true, attempts: 0 };
            let first = fresh();
            world.push_goal(index, order(first), false);
            let mut model: Model = std::vec![(Some(first), false)];
            for _ in 0..60 {
                match random.integer_stored(0, 4) {
                    0 => {
                        let to = fresh();
                        world.push_goal(index, order(to), false);
                        while model[0].1 {
                            model.remove(0);
                        }
                        model[0] = (Some(to), false);
                    }
                    1 if model[0].0.is_some() && model.len() < 60 => {
                        let target = Target::Unit { id: enemy, tile: (40, 32) };
                        let goal = Goal { target, player: false, attempts: 0 };
                        world.push_goal(index, goal, true);
                        model.insert(0, (None, false));
                    }
                    2 if (model[0].0.is_some() || model.len() > 1) && model.len() < 60 => {
                        let tiles = [fresh(), fresh()];
                        let points =
                            tiles.map(|(x, y)| [f32::from(x) + 0.5, f32::from(y) + 0.5, 0.0]);
                        let behind = model[0].0.is_none();
                        world.push_group_waypoints(index, &points, behind);
                        for tile in tiles.iter().rev() {
                            model.insert(usize::from(behind), (Some(*tile), true));
                        }
                    }
                    3 if model.len() > 1 => {
                        assert!(world.advance_goal(index).is_some(), "the next goal starts");
                        model.remove(0);
                    }
                    4 if model.len() < 60 => {
                        let to = fresh();
                        world.push_goal(index, order(to), true);
                        model.insert(0, (Some(to), false));
                    }
                    _ => {}
                }
                assert_eq!(held(&world, index), model, "seed {seed}");
                deepest = deepest.max(model.iter().filter(|goal| goal.1).count());
            }
        }
        assert!(deepest > 6, "several walks waited at once: {deepest}");
    }
}

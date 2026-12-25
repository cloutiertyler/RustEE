//! What a launched airplane flies to (`LaunchNextAirplane_0060147b`): copies of the goals its
//! orders left in its goal queue 1, else of its airport's or carrier's commands for its kind,
//! each whole queue in order **[sure, read from the code]**.
//!
//! - **Queue 1 holds a goal** (00601881..): each of its goals is copied behind what goal queue
//!   0 still holds (an Airport's choice emptied it, `AirplaneAvailableToLaunch_00600a5c`; a
//!   carrier's did not).
//! - **Queue 1 is empty:** the host's queue for the airplane's kind (fighters, family 5, queue
//!   1; bombers, 20, queue 2; the rest 3), or queue 1 for every airplane of the carrier that is
//!   object 0x7e. A person's airplane drops its own goals and takes the queue, even an empty
//!   one; a computer's keeps its own goals and takes the queue only with none, and never while
//!   its computer holds it (`u+0x341`). An airplane left with neither a goal of its own nor a
//!   command goes back inside, out of the takeoff queue.
//!
//! An attack is copied while the airplane may still attack the target (goal slot 28, 0060b96b)
//! and the target has hit points (`+0x3c` at least 1), the copy keeping the tile the target
//! stands on at the launch (0060b017, 0060ad45); otherwise the airplane flies to the
//! target's tile instead, a location at the tile's low corner that is not the player's own and
//! engages nothing on the way (`EEUGLocation_00614ce6(tile, 0, 1, …)`). One indoors, an airplane
//! in its own airport among them, has the tile (-10000, -10000), so it flies off that way. Any
//! other goal the
//! airplane can take (slot 28: an attack on the ground asks a class that has a projectile,
//! 004c209f; a gather and a build or repair, 0060e247, a citizen or a fishing boat, which no
//! airplane is; the rest nothing) is copied, and one it cannot becomes a location at the goal's
//! point, nobody's order. So an airport rallied to a mine sends its airplanes to fly there
//! looking for enemies on the way, as `Fly` does under a goal no player gave. Taking the host's commands, the original asks that of the goal it copied last (of the
//! queue's first, at first), not of the one it comes to, and takes that one's point: its local
//! still holds it (0060179c and 006017b1 read `local_c`). The port does the same.

use crate::behavior::{Facing, Goal, Point, Target};
use crate::units::Unit;
use crate::world::World;

/// The carrier whose every airplane takes the commands of its goal queue 1 (`class+0x4b8 ==
/// 0x7e`).
const CARRIER: u16 = 126;

/// The unit classes (`class+0x4b4`) that take a gather or a build goal (0060e247): citizens and
/// fishing boats.
const WORKER_CLASSES: [i32; 2] = [6, 22];

/// The goal queue (1 to 3) of `host` an airplane of `family` is launched on.
fn command_queue(host: &Unit, family: i32) -> u8 {
    let kind = if host.class == CARRIER { 0 } else { super::airports::sortie_kind(family) };
    let queue = u8::try_from(kind + 1).expect("at most 3");
    assert!((1..=3).contains(&queue), "a command queue");
    assert!(host.class != CARRIER || queue == 1, "a carrier's only one");
    queue
}

impl World<'_> {
    /// Whether `unit` can take a gather or a build goal (goal slot 28, 0060e247): a citizen or a
    /// fishing boat, whatever has become of the resource or the site.
    pub(super) fn takes_work(&self, unit: &Unit) -> bool {
        let class = self.class_of(unit).unit_class;
        let takes = WORKER_CLASSES.contains(&class);
        assert!(!takes || !crate::flight::flies(class), "no airplane works");
        assert!(!takes || class > 0, "a unit class");
        takes
    }

    /// Gives airplane `index`, launched by `host`, the goals it flies to (see the module);
    /// false, and nothing changes, when it has none and goes back inside.
    pub(super) fn take_launch_goals(&mut self, index: u32, host: &Unit) -> bool {
        let plane = self.units()[crate::map::index(index)];
        assert!(plane.id != host.id, "an airport launches no itself");
        assert!(host.alive, "a standing airport");
        if self.queue_one_held(&plane) {
            let (first, count) = self.queue_one_goals(&plane);
            for &goal in &first[..count] {
                let copy = self.launch_copy(&plane, &goal, &goal);
                self.append_goal(index, copy);
            }
            self.copy_tails(index, (plane.id, 1), None);
            return true;
        }
        let queue = command_queue(host, self.class_of(&plane).family);
        let head = host.sorties[usize::from(queue) - 1];
        let person = self.is_human(plane.owner);
        if !plane.goal.is_some() && !head.is_some() {
            return false;
        }
        let held = self.held_by_computer(plane.owner, plane.id);
        if !held && (person || !plane.goal.is_some()) {
            self.clear_goals(index);
            if head.is_some() {
                let copy = self.launch_copy(&plane, &head, &head);
                self.append_goal(index, copy);
                self.copy_tails(index, (host.id, queue), Some(copy));
            }
        }
        true
    }

    /// Copies what waits behind the first of unit `from`'s goal queue to airplane `index`'s
    /// goal queue 0. `last` is the goal the original still holds as it copies a host's commands
    /// (see the module), none where it asks each goal itself.
    fn copy_tails(&mut self, index: u32, from: (u32, u8), last: Option<Goal>) {
        let plane = self.units()[crate::map::index(index)];
        let mut last = last;
        for at in 0..crate::queue_tails::TAILS_MAX {
            let Some(goal) = self.tail_goals(from.0, from.1).nth(at) else { break };
            let copy = self.launch_copy(&plane, &goal, &last.unwrap_or(goal));
            self.append_goal(index, copy);
            last = last.map(|_| copy);
        }
        assert!((1..=3).contains(&from.1), "a queue of commands");
        assert!(plane.alive, "a living airplane");
    }

    /// The goal airplane `plane` takes for `goal`, `asked` the goal its fitness is read from
    /// when `goal` is no attack.
    fn launch_copy(&self, plane: &Unit, goal: &Goal, asked: &Goal) -> Goal {
        assert!(goal.is_some() && asked.is_some(), "a goal to copy");
        let away = |point: (f32, f32, f32)| {
            let exact = Point::exact(point.0, point.1, point.2);
            let tile = crate::group_move::goal_tile(self.map(), [point.0, point.1, point.2]);
            let target =
                Target::Location { x: tile.0, y: tile.1, point: exact, facing: Facing::NONE };
            Goal { target, player: false, attempts: 0 }
        };
        let copy = if let Target::Unit { id, tile } = goal.target {
            let found = self.index_of(id).map(|at| self.units()[crate::map::index(at)]);
            let living = found.filter(|t| t.hit_points >= 1 && self.attack_valid(plane, id));
            if let Some(target) = living {
                // The clone is made anew (0060b017, 0060ad45): on a gate at the part the
                // constructor picks for the airplane, and with the tile the target stands on
                // now, which EnemyUnitMoved compares, not the one its host's goal recorded.
                let part = self.attacked_part(plane.id, &target);
                let tile = if target.held {
                    super::INDOORS
                } else {
                    self.attack_tile(self.unit(part).unwrap_or(&target))
                };
                Goal { target: Target::Unit { id: part, tile }, player: goal.player, attempts: 0 }
            } else if found.is_some_and(|t| t.held) {
                away((crate::missiles::OFF_MAP, crate::missiles::OFF_MAP, 0.0))
            } else {
                // The target's tile (`+0x1c`, `+0x20`, whole numbers), where it was last known
                // once it is gone.
                let size = found.map_or(1, |t| self.class_of(&t).tile_size.clamp(1, 16));
                let (x, y) =
                    found.map_or((u32::from(tile.0), u32::from(tile.1)), |t| t.corner(size));
                #[allow(clippy::cast_precision_loss, reason = "a tile of a map 512 wide")]
                away((x as f32, y as f32, 0.0))
            }
        } else if self.flies_to(plane, asked) {
            match goal.target {
                // `EEUGExplore::Clone` 0060ed7f keeps only whose order it is: its place is the
                // map's corner, and the takeoff picks one (`World::pick_takeoff`).
                Target::Explore { .. } => {
                    Goal { target: Target::explore((0, 0)), attempts: 0, ..*goal }
                }
                _ => Goal { attempts: 0, ..*goal },
            }
        } else {
            away(self.launch_point(asked))
        };
        assert!(copy.is_some(), "somewhere to fly");
        assert_eq!(copy.attempts, 0, "not yet tried");
        copy
    }

    /// Whether `plane` can take `goal` (goal slot 28), no attack on a unit: one on the ground
    /// asks a class that has a projectile (`class+0x3fc`), a gather or a build a citizen's or a
    /// fishing boat's unit class (0060e247), any other nothing.
    fn flies_to(&self, plane: &Unit, goal: &Goal) -> bool {
        let fits = match goal.target {
            Target::Ground { .. } => self.class_of(plane).has_projectile(),
            Target::Unit { id, .. } => self.attack_valid(plane, id),
            Target::Gather { .. } | Target::Build { .. } => self.takes_work(plane),
            _ => true,
        };
        assert!(goal.is_some(), "a goal to ask");
        assert!(fits || !matches!(goal.target, Target::Location { .. } | Target::Explore { .. }));
        fits
    }

    /// The point of `goal`, which the airplane cannot take (slot 10): an attack's (0060aaf0: its
    /// `+0x20..+0x28`, the clicked point or the tile's centre its constructor takes), a gather's
    /// (00610545, the centre of its resource's tile it is made with) or a build's (0060aaf0
    /// again, its site's). A gather's is where its resource stands now, the click's tile not
    /// being kept **[port]**.
    fn launch_point(&self, goal: &Goal) -> (f32, f32, f32) {
        let (tile, point) = match goal.target {
            Target::Ground { x, y, point } => ((x, y), point),
            Target::Unit { tile, .. } => (tile, Point::Centre),
            Target::Gather { resource, storage, .. } => {
                return self.made_gather_point(resource, storage);
            }
            Target::Build { site, .. } => {
                return self.unit(site).map_or((0.0, 0.0, 0.0), |s| (s.x, s.y, 0.0));
            }
            _ => unreachable!("every other goal is taken"),
        };
        assert!(u32::from(tile.0) < self.map().side(), "on the map");
        assert!(u32::from(tile.1) < self.map().side(), "on the map");
        let (x, y) = point.plane(tile);
        (x, y, point.height().unwrap_or(0.0))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::behavior::aircraft::tests::{land_one, with_airfield_and};
    use std::vec::Vec;

    const SCRIPT: &[u8] = b"Idle { AirplaneAvailableToLaunch false(Idle) }\n";

    fn place(x: u16) -> Goal {
        Goal { target: Target::location(x, 3), player: true, attempts: 0 }
    }

    fn held(world: &World<'_>, id: u32) -> Vec<Goal> {
        let unit = world.unit(id).unwrap();
        let mut goals = std::vec![unit.goal];
        goals.extend(world.goals_queued(unit));
        goals
    }

    /// An airport's whole command queue is copied in order to the airplane it launches, its
    /// queue left as it was; an attack whose target is dead becomes a flight to the target's
    /// tile corner, not the player's own.
    #[test]
    fn a_launch_copies_every_command_in_order() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, airport) = land_one(world);
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let (index, host) = (world.index_of(plane).unwrap(), world.index_of(airport).unwrap());
            let family = world.class_of(world.unit(plane).unwrap()).family;
            let kind = super::super::airports::sortie_kind(family);
            let attack = Goal { target: Target::Unit { id: enemy, tile: (8, 6) }, ..place(0) };
            for goal in [place(1), attack, place(4)] {
                let _ = world.append_sortie(host, kind, goal);
            }
            let airport_now = *world.unit(airport).unwrap();
            world.unit_mut(index).goal = place(9);
            assert!(world.take_launch_goals(index, &airport_now), "launched");
            let fits = world.attack_valid(world.unit(plane).unwrap(), enemy);
            let want = if fits { attack } else { held(world, plane)[1] };
            assert_eq!(held(world, plane), [place(1), want, place(4)], "each in order");
            let queue = u8::try_from(kind + 1).unwrap();
            assert_eq!(world.tail_goals(airport, queue).count(), 2, "the airport keeps them");
            let target = world.index_of(enemy).unwrap();
            world.unit_mut(target).hit_points = 0;
            assert!(world.take_launch_goals(index, &airport_now), "again");
            let flown = held(world, plane)[1];
            let Target::Location { x, y, point, .. } = flown.target else { panic!("{flown:?}") };
            assert_eq!((x, y), (8, 6), "the target's tile");
            assert_eq!(point.at((x, y)), (8.0, 6.0), "its corner");
            assert!(!flown.player, "not the player's own");
        });
    }

    /// An airplane launched on an attack it cannot make (0060b96b: here with the war over, and a
    /// bomber's on an airplane) flies to the target's tile, which is (-10000, -10000) while the
    /// target is indoors (`TakeUnitOffMap_005ef8a8`). Helicopter battle 24 parted after tick
    /// 10,856: a bomber launched at tick 10,717 on an airplane that was in its airport flew to
    /// that airport in the port, off the map in NeoEE.
    #[test]
    fn a_launch_at_a_target_indoors_flies_off_the_map() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, airport) = land_one(world);
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let (index, host) = (world.index_of(plane).unwrap(), world.index_of(airport).unwrap());
            let attack = Goal { target: Target::Unit { id: enemy, tile: (8, 6) }, ..place(0) };
            for kind in 0..3 {
                world.replace_sorties(host, kind, attack);
            }
            let target = world.index_of(enemy).unwrap();
            world.unit_mut(target).held = true;
            world.set_war(world.unit(plane).unwrap().owner, 2, false);
            let host_now = *world.unit(airport).unwrap();
            assert!(world.take_launch_goals(index, &host_now), "launched");
            let flown = held(world, plane)[0];
            let Target::Location { x, y, point, .. } = flown.target else { panic!("{flown:?}") };
            assert_eq!(point.at((x, y)), (-10_000.0, -10_000.0), "where the taken off stand");
            assert!(!flown.player, "not the player's own");
        });
    }

    /// An attack's copy is made anew from its target (`EEUGAttackUnit::Clone` 0060b017, whose
    /// constructor 0060ad45 reads the target's tile): the tile it stands on at the launch, not
    /// the one it had when the order was given. So a target that walked while the airplane
    /// waited for the runway, and stands since, has not moved for EnemyUnitMoved.
    #[test]
    fn an_attacks_copy_takes_the_targets_tile_at_the_launch() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, airport) = land_one(world);
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let (index, host) = (world.index_of(plane).unwrap(), world.index_of(airport).unwrap());
            assert!(world.attack_valid(world.unit(plane).unwrap(), enemy), "one it may attack");
            let attack = Goal { target: Target::Unit { id: enemy, tile: (4, 9) }, ..place(0) };
            for kind in 0..3 {
                world.replace_sorties(host, kind, attack);
            }
            let host_now = *world.unit(airport).unwrap();
            world.clear_goals(index);
            assert!(world.take_launch_goals(index, &host_now), "launched");
            let copy = Goal { target: Target::Unit { id: enemy, tile: (8, 6) }, ..attack };
            assert_eq!(held(world, plane), [copy], "where it stands now");
            assert_eq!(world.unit(airport).unwrap().sorties[0], attack, "the airport's own");
        });
    }

    /// A target indoors that the airplane may still attack (0060b96b asks nothing of where it
    /// is) keeps the attack, its copy recording the tile (-10000, -10000) the target has there
    /// (0060ad45, `TakeUnitOffMap_005ef8a8`). While it stays in it has not moved for
    /// EnemyUnitMoved (0060b827) and counts as destroyed (0060b60f); out again, it has moved.
    #[test]
    fn an_attack_on_a_target_indoors_records_no_tile_of_the_map() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, airport) = land_one(world);
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let (index, host) = (world.index_of(plane).unwrap(), world.index_of(airport).unwrap());
            let attack = Goal { target: Target::Unit { id: enemy, tile: (8, 6) }, ..place(0) };
            for kind in 0..3 {
                world.replace_sorties(host, kind, attack);
            }
            let target = world.index_of(enemy).unwrap();
            world.unit_mut(target).held = true;
            assert!(world.attack_valid(world.unit(plane).unwrap(), enemy), "one it may attack");
            let host_now = *world.unit(airport).unwrap();
            world.clear_goals(index);
            assert!(world.take_launch_goals(index, &host_now), "launched");
            let recorded = Target::Unit { id: enemy, tile: crate::behavior::INDOORS };
            assert_eq!(held(world, plane), [Goal { target: recorded, ..attack }], "the attack");
            let [moved, destroyed] = [2034, 2003];
            assert!(!world.condition(index, moved), "indoors as it was");
            assert!(world.condition(index, destroyed), "off the map");
            let point = world.head_point(world.unit(plane).unwrap());
            assert_eq!((point.0, point.1), (-9_999.5, -9_999.5), "the point it is made with");
            world.unit_mut(target).held = false;
            assert!(world.condition(index, moved), "out again");
        });
    }

    /// An airport rallied to a resource or to a site commands a gather or a build, which no
    /// airplane can take: the one launched flies to its point, by nobody's order, so it looks
    /// for enemies on the way (the emulated NeoEE's people's game 1023, a fighter that kept
    /// scanning on its way to a rallied mine). The airport's own goal stays.
    #[test]
    fn an_airplane_flies_to_a_rallied_resource_by_nobodys_order() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, airport) = land_one(world);
            let mine = world.spawn(1, 2, 8.5, 6.5, Some(10)).unwrap();
            let (index, host) = (world.index_of(plane).unwrap(), world.index_of(airport).unwrap());
            let gather = Target::Gather {
                resource: Some(mine),
                storage: None,
                mode: crate::behavior::Mode::Resource,
            };
            for target in [gather, world.build_target(mine)] {
                let goal = Goal { target, ..place(0) };
                for kind in 0..3 {
                    world.replace_sorties(host, kind, goal);
                }
                let host_now = *world.unit(airport).unwrap();
                assert!(world.take_launch_goals(index, &host_now), "launched");
                let flown = held(world, plane);
                assert_eq!(flown.len(), 1, "one command");
                let Target::Location { x, y, point, facing } = flown[0].target else {
                    panic!("{flown:?}")
                };
                assert_eq!(((x, y), point.at((x, y))), ((8, 6), (8.5, 6.5)), "its point");
                assert!(!flown[0].player && !facing.engage, "nobody's, and no attack move");
                assert_eq!(world.unit(airport).unwrap().sorties[0], goal, "the airport's own");
            }
        });
    }

    /// An attack on the ground is taken only by an airplane whose class fires a projectile
    /// (004c209f), its record naming one above 0: with -1, as with 0, it only flies there.
    #[test]
    fn a_ground_attack_asks_for_a_projectile() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, _) = land_one(world);
            let unit = *world.unit(plane).unwrap();
            let ground = Target::Ground { x: 8, y: 6, point: Point::Centre };
            let goal = Goal { target: ground, ..place(0) };
            for (projectile, takes) in [(-1, false), (0, false), (3, true)] {
                world.stats_mut(unit.owner, unit.class).projectile = projectile;
                assert_eq!(world.flies_to(&unit, &goal), takes, "projectile {projectile}");
            }
        });
    }

    /// Queue 1's goals go behind what queue 0 holds, whatever the airport commands; with
    /// neither, the airplane has nowhere to go and nothing changes.
    #[test]
    fn queue_one_goes_before_the_commands() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, airport) = land_one(world);
            let (index, host) = (world.index_of(plane).unwrap(), world.index_of(airport).unwrap());
            world.clear_goals(index);
            let host_now = *world.unit(airport).unwrap();
            assert!(!world.take_launch_goals(index, &host_now), "nowhere to go");
            for kind in 0..3 {
                let _ = world.append_sortie(host, kind, place(7));
            }
            let host_now = *world.unit(airport).unwrap();
            world.unit_mut(index).goal = place(1);
            world.unit_mut(index).queue_one = place(2);
            world.tail_push(index, 1, place(3));
            assert!(world.take_launch_goals(index, &host_now), "launched");
            assert_eq!(held(world, plane), [place(1), place(2), place(3)], "queue 1's");
        });
    }
}

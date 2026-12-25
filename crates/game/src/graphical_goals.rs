//! The goals a player's selection shows (`EEGraphicalGoalManager`, `notes/rendering.md` 10.6.1):
//! the rally flags over buildings' rally points, the airports' three flags, and, while the
//! player holds Shift (the shift mode, `EEPlayer+0xb49`), the marching lines and waypoint marks
//! along their units' goals. Read from the world for the view: nothing here is saved, hashed or
//! read by the simulation.
//!
//! **Each frame** (`EEGraphicalGoalManager::Update` 004fd6c5 runs `FUN_004fcdf9` for the viewer,
//! then hands each goal's points to its effect, `FUN_004fcc29`) the manager walks the viewer's
//! selection (`EEPlayer+0x9c0`, in its order) and sorts each member, by its class: an airplane
//! (unit class 3), the Airport (object 0x42), a carrier (objects 0x7e, 0x7f), another building
//! (unit class 2), or anything else. A member counts only while it stands on a tile (`+0x14`)
//! or in a container (`+0x1d8`), and, unless it is an Airport, a carrier or a building, only in
//! the shift mode. For each of its goal queues (the queue 0 that its orders fill, and the
//! queues 1 to 3 that hold a building's rally), for each goal of it, the manager asks six
//! marks in turn (0 to 5) and adds those the member's sort and queue call for:
//!
//! - 0, the marching line (`dbgfxeffects` 0x60, an `EEE3DMarchingLine`), from the goal before it
//!   (the member itself for the first) to it: for any other member in queue 0, an airplane in
//!   any queue, a carrier in the shift mode, an Airport in queues 1, 2 and (from epoch 10) 3,
//!   and a building in queue 1 once the manager holds two rally flags or more (its count of
//!   them so far, which starts the frame at the last frame's: a building's single rally point
//!   has no line, and the line to the first of two appears a frame after the second flag);
//! - 1, the waypoint (0x62, an `EEE3DIcon`): any other member in queue 0, a carrier in queue 0
//!   in the shift mode, an airplane in any queue;
//! - 2, the rally flag (0xd2): a building in queue 1;
//! - 3, 4, 5, the fighters', bombers' and atomic bombers' flags (0xd4, 0xd5, 0xd6): queue 1 of an
//!   Airport, an airplane or a carrier; queue 2 of an Airport; queue 3 of an Airport from epoch
//!   10 (the tech tree's epoch `+0x4e4` above 9).
//!
//! A mark's points (`FUN_004fcdf9`): its end is the goal's point (goal slot 10) on the ground
//! (`PointWithTerrainHeight_004c0201`, on the map only); an attack (goal type 2) or a garrison's
//! load (12) on a building ends at the building's corner, `x + size / 2 − 0.25`,
//! `y − size / 2 + 0.25` (class `+0x58c`; `DAT_00825450`), of the building's outermost container.
//! Its start is the goal before's point on the ground, or for the first goal the member's place
//! as it stands. Each is then moved by `(dx, 0, 0.02)` (`DAT_0082c23c`; the start only after
//! the first goal), `dx` the Airport's flags' spread, −0.4, 0 and 0.4 in queues 1 to 3
//! (`DAT_0082c238`), and held at height 0 from below. A flag stands at its end, the line runs
//! from start to end.
//!
//! **The port.** The Airport's queues 1 to 3 and a carrier's queue 1 are their commands
//! (`Unit::sorties` and the goals behind them, `crate::queue_tails`): a rally puts one goal in
//! each of the Airport's (`EEMSetRallyGoal::Execute` 004be00d), and its Fighter and Bomber
//! Rally Points one in their own (`EEMSetAirportCommand::Execute` 004bd8c9). Another building's
//! queue 1 is its rally list. An airplane's queue 1 (its
//! rally, which the port keeps in queue 0) and the rally goals the port ignores (infantry's) mark
//! nothing **[port]**. A member held in a container marks nothing **[port: the original starts
//! from the container]**. A goal whose point the port does not keep marks nothing, and a
//! location goal's byte `+0x32` (which skips it) is not kept **[port]**; a gather's or a build's
//! rally ends at its unit **[likely]**.

use crate::behavior::Target;
use crate::rally::Rally;
use crate::units::Unit;
use crate::world::World;

/// The records of the six marks (`EEGraphicalGoal::EEGraphicalGoal` 004fcb50).
pub const RECORDS: [u16; MARKS] = [0x60, 0x62, 0xd2, 0xd4, 0xd5, 0xd6];
/// The marks of a kind.
pub const MARKS: usize = 6;
/// The marks one frame keeps at most **[port]**: past what a selection's goals reach.
pub const GOALS_MAX: usize = 512;
/// The Airport's flags stand this far apart along x (`DAT_0082c238`).
const AIRPORT_SPREAD: f32 = 0.4;
/// Every mark stands this far above its point (`DAT_0082c23c`).
const LIFT: f32 = 0.02;
/// A building goal ends this far in from its footprint's corner (`DAT_00825450`).
const CORNER_IN: f32 = 0.25;
/// The epoch from which the Airport shows its third flag (`+0x4e4 > 9`).
const ATOMIC_EPOCH: u8 = 10;
/// The objects the manager sorts by (`class+0x4b8`): the Airport and the two carriers.
const AIRPORT: u16 = 0x42;
pub(crate) const CARRIERS: [u16; 2] = [0x7e, 0x7f];
/// The unit classes it sorts by (`class+0x4b4`).
const AIRPLANE_CLASS: i32 = 3;
const BUILDING_CLASS: i32 = 2;

const _: () = assert!(RECORDS[0] == 0x60 && RECORDS[5] == 0xd6 && GOALS_MAX > 64);
const _: () = assert!(AIRPORT_SPREAD > 0.0 && LIFT > 0.0 && CORNER_IN > 0.0);

/// What a mark is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// The marching line (0).
    #[default]
    Line,
    /// The waypoint (1).
    Waypoint,
    /// A building's rally flag (2).
    Rally,
    /// The Airport's (and airplanes' and carriers') fighters' flag (3).
    Fighters,
    /// The Airport's bombers' flag (4).
    Bombers,
    /// The Airport's atomic bombers' flag (5).
    Atomic,
}

impl Mark {
    const ALL: [Mark; MARKS] =
        [Mark::Line, Mark::Waypoint, Mark::Rally, Mark::Fighters, Mark::Bombers, Mark::Atomic];

    /// Its place in the manager's lists, 0 to 5.
    pub fn index(self) -> usize {
        let index = Mark::ALL.iter().position(|m| *m == self).expect("one of the six");
        assert!(index < MARKS, "a list");
        assert_eq!(Mark::ALL[index], self, "the same mark");
        index
    }
}

/// One mark: its kind, and where it runs from and to (a flag stands at `end`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Goal {
    pub mark: Mark,
    pub start: [f32; 3],
    pub end: [f32; 3],
}

/// A frame's marks, in the order the manager makes them, and how many of each.
#[derive(Clone, Copy, Debug)]
pub struct Goals {
    goals: [Goal; GOALS_MAX],
    count: u16,
    per_mark: [u16; MARKS],
}

impl Goals {
    pub const EMPTY: Goals = Goals {
        goals: [Goal { mark: Mark::Line, start: [0.0; 3], end: [0.0; 3] }; GOALS_MAX],
        count: 0,
        per_mark: [0; MARKS],
    };

    /// The marks, in order.
    pub fn goals(&self) -> &[Goal] {
        let goals = &self.goals[..usize::from(self.count)];
        assert!(goals.len() <= GOALS_MAX, "a bounded list");
        assert_eq!(
            self.per_mark.iter().map(|c| usize::from(*c)).sum::<usize>(),
            goals.len(),
            "each counted once"
        );
        goals
    }

    /// How many marks of `mark` the frame made.
    pub fn count(&self, mark: Mark) -> u32 {
        let count = u32::from(self.per_mark[mark.index()]);
        assert!(count <= u32::from(self.count), "within the list");
        assert!(usize::from(self.count) <= GOALS_MAX, "a bounded list");
        count
    }

    fn push(&mut self, goal: Goal) {
        assert!(goal.start.iter().chain(&goal.end).all(|v| v.is_finite()), "placed");
        if usize::from(self.count) == GOALS_MAX {
            return;
        }
        self.goals[usize::from(self.count)] = goal;
        self.count += 1;
        self.per_mark[goal.mark.index()] += 1;
        assert!(usize::from(self.count) <= GOALS_MAX, "a bounded list");
    }
}

/// How the manager sorts a selected member (`FUN_004fcdf9`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Airplane,
    Airport,
    Carrier,
    Building,
    Other,
}

/// What decides one member's marks: its sort, the shift mode, the epoch's third flag and the
/// rally flags the manager holds so far (kept and made).
#[derive(Clone, Copy, Debug)]
struct Context {
    sort: Sort,
    shift: bool,
    atomic: bool,
    rally_flags: u32,
}

impl Context {
    /// Whether mark `mark` is made for a goal of queue `queue`, and the spread along x it
    /// stands at (`FUN_004fcdf9`'s six cases).
    fn wants(&self, mark: Mark, queue: u8) -> Option<f32> {
        assert!(queue <= 3, "the four queues");
        let airport_spread = f32::from(queue) - 2.0;
        let wanted = match mark {
            Mark::Line => match self.sort {
                Sort::Other => (queue == 0).then_some(0.0),
                Sort::Airport => {
                    (queue != 0 && (queue != 3 || self.atomic)).then_some(airport_spread)
                }
                Sort::Building => (queue == 1 && self.rally_flags >= 2).then_some(0.0),
                Sort::Airplane => Some(0.0),
                Sort::Carrier => self.shift.then_some(0.0),
            },
            Mark::Waypoint => match self.sort {
                Sort::Other => (queue == 0).then_some(0.0),
                Sort::Carrier => (self.shift && queue == 0).then_some(0.0),
                Sort::Airplane => Some(0.0),
                Sort::Airport | Sort::Building => None,
            },
            Mark::Rally => (self.sort == Sort::Building && queue == 1).then_some(0.0),
            Mark::Fighters => match self.sort {
                Sort::Airport => (queue == 1).then_some(-1.0),
                Sort::Airplane | Sort::Carrier => (queue == 1).then_some(0.0),
                Sort::Building | Sort::Other => None,
            },
            Mark::Bombers => (self.sort == Sort::Airport && queue == 2).then_some(0.0),
            Mark::Atomic => {
                (self.sort == Sort::Airport && self.atomic && queue == 3).then_some(1.0)
            }
        };
        let spread = wanted.map(|s| s * AIRPORT_SPREAD);
        assert!(spread.is_none_or(|s| s.abs() <= AIRPORT_SPREAD), "at most one spread over");
        assert!(spread.is_none_or(|s| s == 0.0 || self.sort == Sort::Airport), "the Airport's");
        spread
    }
}

impl World<'_> {
    /// The marks `viewer`'s selection shows this frame. `rally_flags_kept` is how many rally
    /// flags (mark 2) the viewer's manager held after the last frame, which the buildings'
    /// lines wait on.
    pub fn graphical_goals(&self, viewer: u8, rally_flags_kept: u32, goals: &mut Goals) {
        assert!(usize::from(viewer) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        *goals = Goals::EMPTY;
        let Some(player) = self.player(viewer) else { return };
        let (shift, atomic) = (player.shift_mode, player.epoch >= ATOMIC_EPOCH);
        for &id in self.moves.selected.of(usize::from(viewer)) {
            let Some(unit) = self.unit(id).filter(|u| u.alive && !u.held) else { continue };
            let sort = self.goal_sort(unit);
            if !shift && matches!(sort, Sort::Airplane | Sort::Other) {
                continue;
            }
            for queue in 0..=3u8 {
                let ends = self.queue_ends(unit, queue);
                let mut before = None;
                for end in ends.iter().take(usize::from(ends.len)).copied() {
                    let rally_flags = rally_flags_kept.max(goals.count(Mark::Rally));
                    let context = Context { sort, shift, atomic, rally_flags };
                    self.mark_goal(unit, (before, end), (&context, queue), goals);
                    // A goal without a point (the port's) leaves the next to start from the
                    // last that had one **[port]**.
                    if end.is_some() {
                        before = Some(end);
                    }
                }
            }
        }
        assert!(goals.goals().len() <= GOALS_MAX, "a bounded list");
        assert!(shift || goals.count(Mark::Waypoint) == 0, "waypoints only in the shift mode");
    }

    /// How the manager sorts `unit`.
    fn goal_sort(&self, unit: &Unit) -> Sort {
        let class = self.class_of(unit);
        let sort = if class.unit_class == AIRPLANE_CLASS {
            Sort::Airplane
        } else if unit.class == AIRPORT {
            Sort::Airport
        } else if CARRIERS.contains(&unit.class) {
            Sort::Carrier
        } else if class.unit_class == BUILDING_CLASS {
            Sort::Building
        } else {
            Sort::Other
        };
        assert!(sort != Sort::Airport || unit.class == AIRPORT, "object 0x42");
        assert!(sort != Sort::Building || class.unit_class == BUILDING_CLASS, "a building");
        sort
    }

    /// The goal points of `unit`'s queue `queue`, in order: queue 0's goals (its head, then
    /// those waiting), the commands of an Airport (queues 1 to 3) or a carrier (queue 1), or
    /// another's rally (queue 1). A goal the port keeps no point for is left out.
    fn queue_ends(&self, unit: &Unit, queue: u8) -> Ends {
        assert!(queue <= 3, "the four queues");
        let mut ends = Ends::default();
        let commanded = unit.class == AIRPORT || (CARRIERS.contains(&unit.class) && queue == 1);
        if queue == 0 {
            let head = unit.goal.is_some().then_some(unit.goal);
            for goal in head.iter().chain(self.goals_queued(unit)) {
                ends.push(self.goal_end(goal.target));
            }
        } else if commanded {
            assert!(unit.rally.is_empty(), "no rally beside its commands");
            let head = unit.sorties[usize::from(queue) - 1];
            let head = head.is_some().then_some(head);
            for goal in head.into_iter().chain(self.tail_goals(unit.id, queue)) {
                ends.push(self.goal_end(goal.target));
            }
        } else if queue == 1 {
            for rally in unit.rally.goals() {
                ends.push(self.rally_end(*rally));
            }
            // A building's past the unit's own room (`crate::rally::RALLIES_MAX`).
            let rallied = !unit.rally.is_empty();
            for goal in self.tail_goals(unit.id, 1).filter(|_| rallied) {
                ends.push(match goal.target {
                    Target::Board { container, .. } => self.rally_end(Rally::Garrison {
                        container,
                        at: None,
                        lost: 0,
                        count: None,
                    }),
                    target => self.goal_end(target),
                });
            }
        }
        assert!(usize::from(ends.len) <= ENDS_MAX, "a bounded queue");
        let rallied = commanded || !unit.rally.is_empty();
        assert!(queue == 0 || ends.len == 0 || rallied, "a rally's goals");
        ends
    }

    /// A queue 0 goal's end: its point (goal slot 10), or an attacked building's corner.
    fn goal_end(&self, target: Target) -> Option<[f32; 3]> {
        let end = match target {
            Target::Unit { id, .. } => self.corner_of(id),
            _ => self.goal_point(crate::behavior::Goal { target, player: true, attempts: 0 }),
        };
        assert!(end.is_none_or(|p| p.iter().all(|v| v.is_finite())), "a point");
        assert!(end.is_some() || target != Target::None || end.is_none(), "an end or none");
        end
    }

    /// A rally goal's end: a place's point, an attacked or loaded building's corner, a gathered
    /// or built unit's place.
    fn rally_end(&self, rally: Rally) -> Option<[f32; 3]> {
        let end = match rally {
            Rally::Place { tile, point } => {
                let (x, y) = point.plane(tile);
                Some([x, y, 0.0])
            }
            Rally::Attack { target, .. } => self.corner_of(target),
            Rally::Garrison { container, .. } => self.corner_of(container),
            Rally::Gather { resource: id, .. } | Rally::Build { site: id, .. } => {
                self.unit(id).map(|u| [u.x, u.y, u.z])
            }
        };
        assert!(end.is_none_or(|p| p.iter().all(|v| v.is_finite())), "a point");
        assert!(rally.place().is_none() || end.is_some(), "a place always ends");
        end
    }

    /// Unit `id`'s place, at its footprint's corner when it is a building (`FUN_004fcdf9`).
    fn corner_of(&self, id: u32) -> Option<[f32; 3]> {
        let unit = self.unit(id)?;
        let class = self.class_of(unit);
        let mut point = [unit.x, unit.y, unit.z];
        if crate::units::is_building(class) {
            #[allow(clippy::cast_precision_loss, reason = "a footprint of a few tiles")]
            let half = class.tile_size as f32 * 0.5;
            point[0] = (half + point[0]) - CORNER_IN;
            point[1] = (point[1] - half) + CORNER_IN;
        }
        assert!(point.iter().all(|v| v.is_finite()), "a point");
        assert!(class.tile_size < 1 << 16, "a footprint");
        Some(point)
    }

    /// Makes the marks `context` asks of one goal of `unit` in queue `queue`, from `before` (the
    /// goal before's end, `None` for the first) to `end`.
    fn mark_goal(
        &self,
        unit: &Unit,
        (before, end): (Option<Option<[f32; 3]>>, Option<[f32; 3]>),
        (context, queue): (&Context, u8),
        goals: &mut Goals,
    ) {
        let Some(end) = end else { return };
        let start = match before {
            None => Some([unit.x, unit.y, unit.z]),
            Some(point) => point.map(|p| self.ground_point(p)),
        };
        let Some(start) = start else { return };
        let end = self.ground_point(end);
        let made = goals.goals().len();
        for mark in Mark::ALL {
            let context = Context {
                rally_flags: context.rally_flags.max(goals.count(Mark::Rally)),
                ..*context
            };
            let Some(spread) = context.wants(mark, queue) else { continue };
            let lift = |p: [f32; 3]| [p[0] + spread, p[1], (p[2] + LIFT).max(0.0)];
            let start = if before.is_some() {
                lift(start)
            } else {
                [start[0], start[1], start[2].max(0.0)]
            };
            goals.push(Goal { mark, start, end: lift(end) });
        }
        assert!(goals.goals().len() <= made + MARKS, "at most each mark once");
        assert!(usize::from(goals.count) <= GOALS_MAX, "a bounded list");
    }

    /// `point` on the ground where it lies on the map (`PointWithTerrainHeight_004c0201` after
    /// `MapGetTile`), else as it is.
    fn ground_point(&self, point: [f32; 3]) -> [f32; 3] {
        let z = self.map().height_at(point[0], point[1]).unwrap_or(point[2]);
        let grounded = [point[0], point[1], z];
        assert!(grounded.iter().all(|v| v.is_finite()), "a point");
        assert!(grounded[0] == point[0] && grounded[1] == point[1], "only the height moves");
        grounded
    }
}

/// The most goals one queue lends the marks **[port]**: past the rally's bound and the goals a
/// unit's orders queue in play.
const ENDS_MAX: usize = 64;

/// One queue's goal ends, in order.
#[derive(Clone, Copy, Debug)]
struct Ends {
    ends: [Option<[f32; 3]>; ENDS_MAX],
    len: u8,
}

impl Default for Ends {
    fn default() -> Ends {
        Ends { ends: [None; ENDS_MAX], len: 0 }
    }
}

impl Ends {
    fn push(&mut self, end: Option<[f32; 3]>) {
        assert!(usize::from(self.len) <= ENDS_MAX, "a bounded queue");
        if usize::from(self.len) < ENDS_MAX {
            self.ends[usize::from(self.len)] = end;
            self.len += 1;
        }
        assert!(self.len > 0 || ENDS_MAX == 0, "one more, or full");
    }

    fn iter(&self) -> core::slice::Iter<'_, Option<[f32; 3]>> {
        assert!(usize::from(self.len) <= ENDS_MAX, "a bounded queue");
        assert!(ENDS_MAX <= u8::MAX as usize, "a length in a byte");
        self.ends.iter()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::command::{Action, Command, NO_TARGET, Queued};
    use crate::world::tests::Fixture;

    /// The six cases of `FUN_004fcdf9`: a building's queue 1 flags, and lines only with two
    /// flags held; the Airport's three queues spread along x, the third from epoch 10; other
    /// units' queue 0 lines and waypoints; a carrier's waypoints only in the shift mode.
    #[test]
    fn each_sort_asks_its_marks() {
        let at = |sort, shift, atomic, rally_flags| Context { sort, shift, atomic, rally_flags };
        let building = at(Sort::Building, false, false, 1);
        assert_eq!(building.wants(Mark::Rally, 1), Some(0.0));
        assert_eq!(building.wants(Mark::Line, 1), None, "one flag: no line");
        assert_eq!(at(Sort::Building, false, false, 2).wants(Mark::Line, 1), Some(0.0));
        assert_eq!(building.wants(Mark::Rally, 0), None, "queue 0 shows nothing");
        let airport = at(Sort::Airport, false, false, 0);
        assert_eq!(airport.wants(Mark::Fighters, 1), Some(-0.4));
        assert_eq!(airport.wants(Mark::Bombers, 2), Some(0.0));
        assert_eq!(airport.wants(Mark::Atomic, 3), None, "before the atomic epoch");
        assert_eq!(airport.wants(Mark::Line, 3), None);
        let atomic = at(Sort::Airport, false, true, 0);
        assert_eq!(
            (atomic.wants(Mark::Atomic, 3), atomic.wants(Mark::Line, 3)),
            (Some(0.4), Some(0.4))
        );
        assert_eq!(airport.wants(Mark::Line, 0), None, "the Airport's queue 0");
        let other = at(Sort::Other, true, false, 0);
        assert_eq!(
            (other.wants(Mark::Line, 0), other.wants(Mark::Waypoint, 0)),
            (Some(0.0), Some(0.0))
        );
        assert_eq!(other.wants(Mark::Line, 1), None);
        let carrier = at(Sort::Carrier, false, false, 0);
        assert_eq!(
            (carrier.wants(Mark::Waypoint, 0), carrier.wants(Mark::Fighters, 1)),
            (None, Some(0.0))
        );
        assert_eq!(at(Sort::Carrier, true, false, 0).wants(Mark::Waypoint, 0), Some(0.0));
    }

    /// A selected building with two rally places shows a flag at each, a fiftieth of a tile
    /// above the ground at the tile's centre, and, only once the manager holds two flags (a
    /// frame later), a line from the building to the first and from the first to the second; unselected, nothing.
    #[test]
    fn a_selected_building_shows_its_rally_flags() {
        let mut fixture = Fixture::new();
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let mut sequence = 0;
        let mut send = |world: &mut World<'_>, action| {
            let tick = world.tick();
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
            sequence += 1;
            world.step();
        };
        // A rally reaches only a selected building (004be00d walks the selection).
        send(&mut world, Action::Select { unit: hall });
        send(&mut world, Action::SetRally { building: hall, tile: (3, 4), target: NO_TARGET });
        let rally = Queued::Rally { tile: (7, 8), target: NO_TARGET };
        send(&mut world, Action::Queue { unit: hall, order: rally });
        send(&mut world, Action::Unselect { unit: hall });
        let mut goals = Goals::EMPTY;
        world.graphical_goals(1, 0, &mut goals);
        assert!(goals.goals().is_empty(), "nothing selected");
        send(&mut world, Action::Select { unit: hall });
        world.graphical_goals(1, 0, &mut goals);
        let marks: [Mark; 2] = [Mark::Rally, Mark::Rally];
        assert_eq!(goals.goals().iter().map(|g| g.mark).collect::<std::vec::Vec<_>>(), marks);
        let first = goals.goals()[0].end;
        assert_eq!((first[0], first[1]), (3.5, 4.5));
        assert!(first[2] >= LIFT, "above the ground");
        world.graphical_goals(1, 2, &mut goals);
        assert_eq!(goals.count(Mark::Line), 2, "two flags held: both lines");
        let line = *goals.goals().iter().find(|g| g.mark == Mark::Line).unwrap();
        assert_eq!((line.mark, line.start[0], line.start[1]), (Mark::Line, 5.5, 5.5));
    }

    /// A selected Airport shows a flag of its own for each kind of airplane (`FUN_004fcdf9`,
    /// marks 3 to 5): its Fighter and Bomber Rally Points (commands 8 and 9) one each at their
    /// own place, given again each moves, and a plain rally moves both to its one place, 0.4
    /// tile apart. None is the other buildings' rally flag.
    #[test]
    fn a_selected_airport_shows_a_flag_for_each_kind() {
        let mut fixture = Fixture::new();
        let hall = fixture.classes[4];
        fixture.classes.resize(67, crate::classes::Class::default());
        fixture.classes[66] = hall;
        fixture.classes[66].airport = true;
        fixture.classes[66].unit_class = 2;
        let mut world = fixture.world(5);
        let airport = world.spawn(1, 66, 8.5, 8.5, None).unwrap();
        let mut sequence = 0;
        let mut flags = |world: &mut World<'_>, action| {
            let tick = world.tick();
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
            sequence += 1;
            world.step();
            let mut goals = Goals::EMPTY;
            world.graphical_goals(1, 0, &mut goals);
            assert_eq!(goals.count(Mark::Rally), 0, "not a building's flag");
            let flags = goals.goals().iter().filter(|g| g.mark != Mark::Line);
            flags.map(|g| (g.mark, g.end[0], g.end[1])).collect::<std::vec::Vec<_>>()
        };
        let command = |command, tile| Action::AirportCommand {
            airport,
            command,
            tile,
            target: None,
            append: false,
        };
        assert!(flags(&mut world, Action::Select { unit: airport }).is_empty(), "no command");
        let fighters = flags(&mut world, command(8, (3, 4)));
        assert_eq!(fighters, [(Mark::Fighters, 3.5 - 0.4, 4.5)]);
        let both = flags(&mut world, command(9, (5, 6)));
        assert_eq!(both, [(Mark::Fighters, 3.5 - 0.4, 4.5), (Mark::Bombers, 5.5, 6.5)]);
        let moved = flags(&mut world, command(8, (2, 7)));
        assert_eq!(moved, [(Mark::Fighters, 2.5 - 0.4, 7.5), (Mark::Bombers, 5.5, 6.5)]);
        let rally = Action::SetRally { building: airport, tile: (4, 3), target: NO_TARGET };
        let rallied = flags(&mut world, rally);
        assert_eq!(rallied, [(Mark::Fighters, 4.5 - 0.4, 3.5), (Mark::Bombers, 4.5, 3.5)]);
        assert!(flags(&mut world, Action::ClearAirport { airport }).is_empty(), "cancelled");
    }
}

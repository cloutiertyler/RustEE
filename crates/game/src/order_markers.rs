//! The rings an order on a group leaves at its members' goals (`ShowOrderMarkerEffects_004b12a2`,
//! `notes/rendering.md` 10.9): the command confirmations of records 184 to 186 that the
//! original makes inside the order's execution, for the view.
//!
//! **Which members** (read from the code): with the selection's formation (the group's
//! formation object `+0x58`) a short line (0) rings the members whose formation slot (`u+0x298`,
//! [`crate::units::Unit::formation_slot`]) is below 15, the other lines and the wedges (1 to 5)
//! those below 20, and the circles (6, 7) every `k`-th member in the group's order, `k` the
//! group's size times 0.05 (`DAT_00828574`) rounded up, at least 1. A carrier (unit kind 15)
//! or an Airport (object 0x42) rings the goal queue whose back goal was made last (goal slot 14,
//! 004a8a2c, which every goal class shares: the game time `+0x10` its constructor 006283ab
//! writes, [`crate::units::Unit::goals_made`]), of several made at once the last queue, and
//! only of those no older than the ones the members before it chose, else the queue of the
//! member before; every other member the queue the caller names (0, or 1 for a rally). An
//! Airport's three commands are given together, so it rings its queue 3; a carrier rings the
//! queue its order went to, 1 on land and 0 at sea.
//!
//! **What each rings**, by the goal at the back of that queue (the last goal it will reach):
//!
//! - none: nothing, but the member counts as answered;
//! - a move (0xb8) to a place (`EEUGLocation`) on the map (`MapGetTile`): record 184 on the
//!   member at the place, its height the ground's there (`PointWithTerrainHeight_004c0201`),
//!   then the member's class slot 1 (`World::class_point`, read from the binary), held at 0 from
//!   below; and on to the next member;
//! - an attack (0xb9) whose member attacks a unit (`EEUGAttackUnit`): nothing more is rung in
//!   this pass; one that attacks the ground (`EEUGAttackGround`): record 185 at the goal's point,
//!   on no unit, and the call ends;
//! - otherwise (a move to no place, an attack of another kind, any other order, 0xba): record
//!   186 at the goal's point on no unit when the order names no unit, and on the unit it names
//!   unless the goal builds, gathers or loads into a garrison; then the pass ends. A goal whose
//!   point the port does not keep rings nothing **[port]**.
//!
//! When no member answered, an attack or another order rings record 184 on the first member
//! whose back goal is a place, at that place on the ground (no clamp), and ends.
//!
//! A ring of record 184 on a unit takes its colour from that goal as the confirmation's
//! `Initialize` (004e2855) does: red when the place's tile is one the unit may not stand on
//! (`IsTilePassableForUnit_0062c7c8`) and its owner has explored it, else green when the
//! goal's byte `+0x30` is set (the message's no-engage byte `+0x1c`, carried as
//! `Facing::engage` clear: a plain right click's move), else orange (a Control right click's); with no place, yellow when the unit's order is an unload.
//!
//! The rings are shown only to the order's player (the effect's `+0x2d` and `+0x20`). The
//! original makes none while the communications object's byte `+0x2d` is set: the network
//! game's pause (`NESynchronousCommunications::SetIsGamePaused`, `lle` 1000a0c1, set by
//! `NESynchronousServer::PauseGame` and by a joiner as it answers; `notes/interface.md` 9.3).
//! An order is executed only in a tick, and a paused game grants none, so the port, whose
//! world knows no pause, never meets that case. The world keeps the last few for the view, as it keeps
//! the flares (`crate::flares`): never saved, hashed or read by the simulation, and no draw.
//! The callers ported: the group move (`EEMPathTo::Execute` 004b9d7b, 0xb8, after each kind's
//! group has its goals), attack ground (`EEMAttackGround::Execute` 004b35b1, 0xb9), and the
//! rally (`EEMSetRallyGoal::Execute` 004be00d: the player's selection, queue 1, the rally's last
//! goal standing for its back, `crate::rally`; renderer 13), and the unload: its refused
//! branch and its splitter (`FUN_005dee6a`) ring as moves through `issue_move_goals`, and
//! IssueMoveGoals' unload goal (0xbb, renderer 14, [`World::show_unload_markers`]).
//!
//! **What the other callers ring, read from the code (renderer 14).** The attack on a unit
//! (004b3958, 0xb9 with the target) rings the members its filter `FUN_005de545` keeps, every one
//! of which holds the attack (`EEUGAttackUnit`): the first ringing member ends the pass, and the
//! second pass finds no place, so nothing. The gather (004b6cbe, 0xba with the resource) rings
//! the gatherers `FUN_005de859` keeps, each holding its gather: a working goal on the order's
//! unit ends the pass, and again nothing. Their rings come from their splitters: `FUN_005de545`
//! sends the members that cannot attack to the target's tile as a move group of their own
//! (0xb8), `FUN_005de859` the hunters at an animal to attack it (0xb9, nothing) and the rest to
//! the resource's tile (0xb8), and `FUN_005deb70` (repair and explore) likewise. Those groups are
//! `crate::selection_orders`'s (`World::move_split_off`), which ring through
//! `issue_move_goals`. The patrol button (`EEMPatrol` 004ba255, 0xba, record 186 at the patrol
//! goal's current point, the first ringing member's) has no message in the port; its
//! `Action::Patrol` is `EEMAddPatrolPoint` (004b2f61), which rings nothing.

use crate::behavior::{Goal, Point, Target};
use crate::world::World;

/// The records the orders ring with (`GetGraphicEffect_00404c83`).
pub const MOVE: u16 = 0xb8;
pub const ATTACK: u16 = 0xb9;
pub const OTHER: u16 = 0xba;
/// The markers kept for the view, more than a frame's orders make.
pub const MARKERS_MAX: usize = 64;
/// The short line's slots that ring, and the other lines' and wedges' (`0xf`, `0x14`).
const SHORT_LINE_SLOTS: u32 = 15;
const LINE_SLOTS: u32 = 20;
/// A circle rings every this share of its members, rounded up (`DAT_00828574`, 0.05f).
const CIRCLE_SHARE: f32 = 0.05;

/// The unload's rings stop at the tenth (`local_1c == 10`).
pub const UNLOAD_RINGS_MAX: u32 = 10;
/// The unit class whose unload rings at the transport (`+0x4b4` 0x1d).
const UNLOADING_CLASS: i32 = 29;

const _: () = assert!(MOVE + 1 == ATTACK && ATTACK + 1 == OTHER, "records 184 to 186");
const _: () = assert!(SHORT_LINE_SLOTS < LINE_SLOTS && MARKERS_MAX >= 20);

/// What a ring of record 184 on a unit says of its goal (`Initialize`, mode 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum End {
    /// A ring on no unit, or of a record that is not 184.
    #[default]
    None,
    /// The back goal is a place: `blocked` its tile one the unit may not stand on that its
    /// owner has explored, `forced` the goal's byte `+0x30`.
    Place { blocked: bool, forced: bool },
    /// No place: `unloading` when the unit's order is an unload (goal type 8).
    Other { unloading: bool },
}

/// One ring an order made: the tick, the order's player (the only one shown it), the record,
/// the unit it is on, the point, the goal queue it names (`+0x88`) and its goal's account.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Marker {
    pub tick: u32,
    pub player: u8,
    pub record: u16,
    pub unit: Option<u32>,
    pub point: [f32; 3],
    pub queue: u8,
    pub end: End,
}

/// The last [`MARKERS_MAX`] markers, and how many were ever made.
#[derive(Clone, Copy, Debug)]
pub struct Markers {
    markers: [Marker; MARKERS_MAX],
    made: u32,
}

impl Default for Markers {
    fn default() -> Self {
        let markers = Markers { markers: [Marker::default(); MARKERS_MAX], made: 0 };
        assert_eq!(markers.made, 0, "none made");
        assert!(markers.markers.iter().all(|m| m.unit.is_none()), "none on a unit");
        markers
    }
}

impl Markers {
    fn push(&mut self, marker: Marker) {
        let at = crate::map::index(self.made) % MARKERS_MAX;
        self.markers[at] = marker;
        self.made = self.made.wrapping_add(1);
        assert_eq!(self.markers[at], marker, "kept");
        assert!(marker.point.iter().all(|v| v.is_finite()), "a point");
    }
}

/// An order's account for [`World::show_order_markers`]: its record (one of [`MOVE`],
/// [`ATTACK`], [`OTHER`]), the unit it names, its player and the goal queue it rings.
#[derive(Clone, Copy, Debug)]
pub struct Order {
    pub record: u16,
    pub target: Option<u32>,
    pub player: u8,
    pub queue: u8,
}

/// Whether member `at` of a group of `count` in formation `formation` rings, its slot `slot`.
pub fn rings(formation: u8, slot: u32, (at, count): (u32, u32)) -> bool {
    assert!(at < count, "a member of the group");
    // 1 to 5 count as 1; the rest as themselves.
    let kind = if (1..=5).contains(&formation) { 1 } else { formation };
    let rung = match kind {
        0 => slot < SHORT_LINE_SLOTS,
        1 => slot < LINE_SLOTS,
        6 | 7 => at % circle_step(count) == 0,
        _ => false,
    };
    assert!(kind <= 1 || kind >= 6 || !rung, "only lines, wedges and circles ring");
    rung
}

/// A circle's step: `ceil(count · 0.05)`, at least 1. The x87 multiplies the count by the
/// single 0.05 in extended precision, which a double holds exactly here, so 20 members step 2.
pub fn circle_step(count: u32) -> u32 {
    let product = f64::from(count) * f64::from(CIRCLE_SHARE);
    // `ROUND` then up by one when below the product: the ceiling, as truncation then up is.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small count")]
    let mut step = product as u32;
    if f64::from(step) < product {
        step += 1;
    }
    assert!(f64::from(step) >= product, "rounded up");
    assert!(f64::from(step) < product + 1.0, "by less than one");
    assert!(count < u32::MAX, "a group's size");
    step.max(1)
}

impl World<'_> {
    /// The markers made lately for the view, oldest first, and how many were ever made.
    pub fn order_markers(&self) -> (impl Iterator<Item = &Marker>, u32) {
        let made = self.order_markers.made;
        let kept = crate::map::index(made).min(MARKERS_MAX);
        let start = if kept < MARKERS_MAX { 0 } else { crate::map::index(made) % MARKERS_MAX };
        assert!(kept <= MARKERS_MAX, "a bounded ring");
        assert!(start < MARKERS_MAX, "a slot of the ring");
        assert!(kept <= crate::map::index(made), "no more kept than made");
        let list = &self.order_markers.markers;
        ((0..kept).map(move |i| &list[(start + i) % MARKERS_MAX]), made)
    }

    /// The back of unit `index`'s goal queue 0: its last waiting goal, or its head.
    fn back_goal(&self, index: u32) -> Goal {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = &self.units()[crate::map::index(index)];
        let back = self.goals_queued(unit).last().copied().unwrap_or(unit.goal);
        assert!(back.is_some() || !unit.goal.is_some(), "a unit with a goal has a back");
        back
    }

    /// The back of the goal queue `queue` of unit `index`: queue 0's ([`Self::back_goal`]), or
    /// for a rally (queue 1, the building's rally goals, `crate::rally`) its last goal, as the
    /// goal it would give: a place, an attack, a gather, a build or a garrison's load.
    pub(crate) fn queue_back(&self, index: u32, queue: u8) -> Goal {
        assert!(index < self.unit_count, "a unit of the table");
        if queue == 0 {
            return self.back_goal(index);
        }
        let unit = &self.units()[crate::map::index(index)];
        if self.class_of(unit).airport {
            // Its queues 1 to 3 are its airplanes' commands (`crate::queue_tails`).
            let head = unit.sorties[usize::from(queue) - 1];
            return self.tail_goals(unit.id, queue).last().unwrap_or(head);
        }
        if queue > 1 {
            return Goal::default();
        }
        let Some(&last) = unit.rally.goals().last() else { return Goal::default() };
        // Past the unit's own room the last goal waits in the tail (`crate::queue_tails`).
        let last = match self.tail_goals(unit.id, queue).last().map(|goal| goal.target) {
            Some(Target::Board { container, .. }) => {
                crate::rally::Rally::Garrison { container, at: None, lost: 0, count: None }
            }
            Some(target) => return Goal { target, player: true, attempts: 0 },
            None => last,
        };
        let target = match last {
            crate::rally::Rally::Garrison { .. } => {
                Target::Garrison { count: 0, upgrade: None, accepting: false, other: None }
            }
            rally => self.rally_target(rally),
        };
        let goal = Goal { target, player: true, attempts: 0 };
        assert!(goal.is_some(), "a rally is a goal");
        assert_eq!(queue, 1, "the rally's queue");
        goal
    }

    /// The queue member `index` of an order that names queue `named` rings, `before` the queue
    /// the member before it rang and the latest time chosen so far (`local_10` and `local_2c`
    /// of 004b12a2): the named one, or an Airport's or a carrier's of the last goal made.
    fn ringing_queue(&self, index: u32, named: u8, before: &mut (u8, u32)) -> u8 {
        assert!(named <= 1, "an order's queue or a rally's");
        let unit = &self.units()[crate::map::index(index)];
        if !self.class_of(unit).airport {
            before.0 = named;
            return named;
        }
        for (queue, made) in (0u8..).zip(unit.goals_made) {
            if self.queue_back(index, queue).is_some() && made >= before.1 {
                *before = (queue, made);
            }
        }
        assert!(before.0 <= 3, "four goal queues");
        before.0
    }

    /// The point goal slot 10 gives (`+0x28`): a place's, the ground's tile centre, an attacked
    /// or healed unit's position; none for the goals whose point the port does not keep.
    pub(crate) fn goal_point(&self, goal: Goal) -> Option<[f32; 3]> {
        assert!(goal.is_some(), "a goal");
        let centre = |x: u16, y: u16| [f32::from(x) + 0.5, f32::from(y) + 0.5, 0.0];
        let point = match goal.target {
            Target::Location { point: Point::Exact { x, y, z }, .. }
            | Target::Ground { point: Point::Exact { x, y, z }, .. } => {
                [f32::from_bits(x), f32::from_bits(y), f32::from_bits(z)]
            }
            Target::Location { x, y, point: Point::Centre, .. }
            | Target::Ground { x, y, point: Point::Centre } => centre(x, y),
            Target::Unit { id, .. } => {
                let unit = self.unit(id)?;
                [unit.x, unit.y, unit.z]
            }
            // Off the map, a healee stands at -10000 (00612c20), where its healer turns to.
            Target::Heal { id, .. } => self.unit(id)?.place_seen(),
            _ => return None,
        };
        assert!(point.iter().all(|v| v.is_finite()), "a point");
        assert!(goal.is_some(), "only a goal has a point");
        Some(point)
    }

    /// `point` on the ground (`PointWithTerrainHeight_004c0201`): the mesh's height there, or
    /// its own off the mesh.
    fn on_ground(&self, point: [f32; 3]) -> [f32; 3] {
        assert!(point[2].is_finite(), "a height to keep off the mesh");
        assert!(point[0].is_finite() && point[1].is_finite(), "a point");
        let z = self.map().height_at(point[0], point[1]).unwrap_or(point[2]);
        assert!(z.is_finite(), "a height");
        [point[0], point[1], z]
    }

    /// `point` as `unit`'s class sets a goal point's height (the unit class's slot 1, read from
    /// the binary's vtables, by the factory `EEUnitClass_cpp_0062188d`'s `unit_class`):
    /// buildings (`EEUCBuilding` 00600a31, unit classes 2, 19, 24 and 25) lift it by 0.001, the
    /// Dock and the Navy Yard (objects 0x24, 0x41) put it at 0; ships (`EEUCNaval` 006072b2,
    /// classes 4, 18 and 22) hold it at 0 from below; carriers (`EEUCNavalBuilding` 00606972,
    /// class 21) put it at 0; submarines and sea animals (`EEUCSubmergedNaval` 0060860e, classes
    /// 10 and 27) raise it to the ground's height there; ambient object 0x234 (`EEUCAmbient`
    /// 005fe9d6) puts it at 0, the other ambient objects leave it; every other class leaves it
    /// (`ret 4`, 0054a4c7).
    fn class_point(&self, unit: &crate::units::Unit, point: [f32; 3]) -> [f32; 3] {
        const DOCKS: [u16; 2] = [0x24, 0x41];
        const LIFT: f32 = 0.001;
        assert!(point.iter().all(|v| v.is_finite()), "a point");
        let [x, y, z] = point;
        let z = match self.class_of(unit).unit_class {
            2 | 19 | 24 | 25 if DOCKS.contains(&unit.class) => 0.0,
            2 | 19 | 24 | 25 => z + LIFT,
            4 | 18 | 22 if z < 0.0 => 0.0,
            21 => 0.0,
            // `fcompp` of the ground's height against the point's: the ground's when not below.
            10 | 27 => self.map().height_at(x, y).map_or(z, |ground| ground.max(z)),
            0 if unit.class == 0x234 => 0.0,
            _ => z,
        };
        assert!(z.is_finite(), "a height");
        [x, y, z]
    }

    /// What a ring of record 184 on unit `index` says (`EEE3DCommandConfirmation::Initialize`
    /// 004e2855, mode 0), its point `point`.
    fn path_end(&self, (index, queue): (u32, u8), point: [f32; 3]) -> End {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units()[crate::map::index(index)];
        if !matches!(self.queue_back(index, queue).target, Target::Location { .. }) {
            let unloading = matches!(unit.order_goal().target, Target::Unload { .. });
            return End::Other { unloading };
        }
        // The point floored to its tile (`ROUND`, down by one when above).
        let tile = (crate::closest_tile::floor(point[0]), crate::closest_tile::floor(point[1]));
        let side = i64::from(self.map().side());
        let on_map = (0..side).contains(&tile.0) && (0..side).contains(&tile.1);
        let blocked = on_map && {
            let tile = (u32::try_from(tile.0).unwrap_or(0), u32::try_from(tile.1).unwrap_or(0));
            let owner = usize::from(unit.owner) < crate::world::PLAYER_COUNT_MAX;
            !self.may_stand(&unit, tile) && owner && self.explored(unit.owner, tile)
        };
        assert!(!blocked || on_map, "a blocked tile is on the map");
        assert!(side > 0, "a map with tiles");
        // The goal's byte `+0x30` is its no-engage byte: set, the ring is green.
        let forced = match self.queue_back(index, queue).target {
            Target::Location { facing, .. } => !facing.engage,
            _ => false,
        };
        End::Place { blocked, forced }
    }

    fn push_marker(&mut self, order: Order, (unit, point): (Option<u32>, [f32; 3]), record: u16) {
        assert!(unit.is_none_or(|index| index < self.unit_count), "a unit of the table");
        assert!(usize::from(order.player) < crate::world::PLAYER_COUNT_MAX, "a player's order");
        let end = match unit.filter(|_| record == MOVE) {
            Some(index) => self.path_end((index, order.queue), point),
            None => End::None,
        };
        let id = unit.map(|index| self.units()[crate::map::index(index)].id);
        let tick = self.tick();
        let (player, queue) = (order.player, order.queue);
        self.order_markers.push(Marker { tick, player, record, unit: id, point, queue, end });
        assert!((MOVE..=OTHER).contains(&record), "one of the three records");
        assert!(record == MOVE || end == End::None, "only a path's ring reads its goal");
    }

    /// `ShowOrderMarkerEffects_004b12a2` on the group `members` (unit indices, in the group's
    /// order) in formation `formation`, after `order` gave them their goals.
    pub(crate) fn show_order_markers(&mut self, members: &[u32], formation: u8, order: Order) {
        assert!((MOVE..=OTHER).contains(&order.record), "one of the three records");
        assert!(members.len() <= crate::group_move::MEMBERS_MAX, "a bounded group");
        let count = u32::try_from(members.len()).expect("a bounded group");
        let mut answered = false;
        let mut chosen = (order.queue, 0);
        for (at, &index) in (0u32..).zip(members) {
            let unit = self.units()[crate::map::index(index)];
            let slot = unit.formation_slot.map_or(1, u32::from);
            if !rings(formation, slot, (at, count)) {
                continue;
            }
            let queue = self.ringing_queue(index, order.queue, &mut chosen);
            let order = Order { queue, ..order };
            let goal = self.queue_back(index, queue);
            if !goal.is_some() {
                answered = true;
                continue;
            }
            let place = matches!(goal.target, Target::Location { .. });
            match (order.record, goal.target) {
                (MOVE, _) if place => {
                    let Some(point) = self.goal_point(goal) else { continue };
                    let side = i64::from(self.map().side());
                    // `_ftol`, toward 0; the unsigned test leaves the negative off the map.
                    #[allow(clippy::cast_possible_truncation, reason = "saturating, off the map")]
                    let tile = (i64::from(point[0] as i32), i64::from(point[1] as i32));
                    let on_map = (0..side).contains(&tile.0) && (0..side).contains(&tile.1);
                    if on_map {
                        let mut point = self.class_point(&unit, self.on_ground(point));
                        point[2] = point[2].max(0.0);
                        self.push_marker(order, (Some(index), point), MOVE);
                        answered = true;
                    }
                }
                (ATTACK, Target::Unit { .. }) => break,
                (ATTACK, Target::Ground { .. }) => {
                    // The port's goal keeps a tile: its centre, on the ground there.
                    if let Some(point) = self.goal_point(goal).map(|p| self.on_ground(p)) {
                        self.push_marker(
                            order,
                            (None, [point[0], point[1], point[2].max(0.0)]),
                            ATTACK,
                        );
                    }
                    return;
                }
                _ => {
                    self.mark_other(order, goal);
                    answered = true;
                    break;
                }
            }
        }
        if answered || order.record == MOVE {
            return;
        }
        // The second pass asks every member the queue the first ended with.
        let order = Order { queue: chosen.0, ..order };
        for &index in members {
            let goal = self.queue_back(index, order.queue);
            if !matches!(goal.target, Target::Location { .. }) {
                continue;
            }
            let Some(point) = self.goal_point(goal) else { continue };
            let unit = self.units()[crate::map::index(index)];
            let point = self.class_point(&unit, self.on_ground(point));
            self.push_marker(order, (Some(index), point), MOVE);
            return;
        }
        assert!(!answered, "the second pass only when no member answered");
    }

    /// `ShowOrderMarkerEffects_004b12a2` with 0xbb, which `IssueMoveGoals_005db641` passes after
    /// an unload goal (type 8) when a member took its own unload goal (005dd5f5): on each member
    /// that rings by the formation (as [`rings`]) and has a back goal, record 184 at the goal's
    /// point (slot 10), or, when the goal is an unload whose transport (`+0x20`, the member
    /// itself) is of unit class 29, at the transport's own position (its slot `0x5c`); at most
    /// [`UNLOAD_RINGS_MAX`] rings, and no second pass. Neither clamped nor tested against the map.
    pub(crate) fn show_unload_markers(&mut self, members: &[u32], formation: u8, player: u8) {
        assert!(members.len() <= crate::group_move::MEMBERS_MAX, "a bounded group");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player's order");
        let count = u32::try_from(members.len()).expect("a bounded group");
        let order = Order { record: MOVE, target: None, player, queue: 0 };
        let mut rung = 0;
        let mut chosen = (order.queue, 0);
        for (at, &index) in (0u32..).zip(members) {
            let unit = self.units()[crate::map::index(index)];
            let slot = unit.formation_slot.map_or(1, u32::from);
            if !rings(formation, slot, (at, count)) {
                continue;
            }
            let queue = self.ringing_queue(index, order.queue, &mut chosen);
            let order = Order { queue, ..order };
            let goal = self.queue_back(index, queue);
            if !goal.is_some() {
                continue;
            }
            let point = match goal.target {
                Target::Unload { .. } if self.class_of(&unit).unit_class == UNLOADING_CLASS => {
                    Some([unit.x, unit.y, unit.z])
                }
                Target::Unload { x, y, .. } => {
                    // `GetDestination` (00615c6f): the tile's centre at the ground's height.
                    let centre = [f32::from(x) + 0.5, f32::from(y) + 0.5, 0.0];
                    Some(self.on_ground(centre))
                }
                _ => self.goal_point(goal),
            };
            // A goal whose point the port does not keep rings nothing **[port]**.
            let Some(point) = point else { continue };
            self.push_marker(order, (Some(index), point), MOVE);
            rung += 1;
            if rung == UNLOAD_RINGS_MAX {
                return;
            }
        }
        assert!(rung < UNLOAD_RINGS_MAX, "the tenth ring ends the call");
    }

    /// The pass's end for a goal of another kind (004b16db): record 186 at the goal's point on
    /// no unit, or on the order's unit unless the goal builds, gathers or loads a garrison.
    fn mark_other(&mut self, order: Order, goal: Goal) {
        assert!(goal.is_some(), "a member's goal");
        assert!(order.record != MOVE || order.target.is_none(), "a move names no unit");
        let Some(target) = order.target else {
            if let Some(point) = self.goal_point(goal) {
                self.push_marker(order, (None, point), OTHER);
            }
            return;
        };
        let working = matches!(
            goal.target,
            Target::Build { .. } | Target::Gather { .. } | Target::Garrison { .. }
        );
        let Some(index) = self.index_of(target).filter(|_| !working) else { return };
        let unit = self.units()[crate::map::index(index)];
        self.push_marker(order, (Some(index), [unit.x, unit.y, unit.z]), OTHER);
        assert!(!working, "a working goal rings nothing");
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "small seeded test values"
)]
mod tests {
    extern crate std;
    use super::*;
    use crate::unload_approach::UnloadEnds;
    use std::vec::Vec;

    /// The short line rings slots below 15, the other lines and wedges below 20, the circles
    /// every `ceil(n · 0.05)`-th member, which the single 0.05's excess makes 2 at 20 members.
    #[test]
    fn which_members_ring() {
        assert!(rings(0, 14, (0, 30)) && !rings(0, 15, (0, 30)));
        assert!(rings(3, 19, (0, 30)) && !rings(5, 20, (0, 30)));
        assert_eq!(circle_step(1), 1);
        assert_eq!(circle_step(19), 1);
        assert_eq!(circle_step(20), 2, "0.05f is a little above a twentieth");
        assert_eq!(circle_step(40), 3);
        assert!(rings(6, 99, (0, 20)) && !rings(7, 0, (1, 20)) && rings(7, 0, (2, 20)));
        assert!(!rings(8, 0, (0, 1)), "no ninth formation");
    }

    /// The circle's step for every group size up to 200 is the least whole number not below
    /// `count · 0.05f` (the single's excess included), at least 1, never falling as the group
    /// grows; the first member always rings, and the members ringing number the group's size
    /// over the step rounded up. Lines and wedges ring by slot alone, whatever the member's
    /// place, and slots below the short line's 15 ring in every line.
    #[test]
    fn the_circle_step_is_a_ceiling_and_the_lines_ring_by_slot() {
        let share = f64::from(CIRCLE_SHARE);
        let mut before = 1;
        for count in 1..=200u32 {
            let step = circle_step(count);
            let product = f64::from(count) * share;
            assert!(f64::from(step) >= product && f64::from(step - 1) < product.max(1.0));
            assert!(step >= before, "{count}: the step never falls");
            before = step;
            let ringing = (0..count).filter(|at| rings(6, 0, (*at, count))).count() as u32;
            assert_eq!(ringing, count.div_ceil(step), "{count}");
            assert!(rings(7, 0, (0, count)), "the first member rings");
        }
        for formation in 0..8u8 {
            for slot in 0..40u32 {
                let rung = rings(formation, slot, (3, 10));
                let expected = match formation {
                    0 => slot < 15,
                    1..=5 => slot < 20,
                    _ => rings(formation, 0, (3, 10)),
                };
                assert_eq!(rung, expected, "formation {formation} slot {slot}");
            }
        }
    }

    /// The unload's rings (0xbb, 004b17a0..004b1816): a member with an unload goal rings record
    /// 184 on itself at the goal's tile centre on the ground, or at its own position when its
    /// class is unit class 29; a member with a place rings at the place; one with no goal rings
    /// nothing; and the tenth ring ends the call, with no second pass.
    #[test]
    fn the_unload_rings_each_member_at_its_goal_and_stops_at_ten() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].unit_class = UNLOADING_CLASS;
        let mut world = fixture.world(1);
        let spawn = |world: &mut World<'_>, class, x: f32| {
            let id = world
                .spawn(1, class, x, 3.5, None)
                .unwrap_or_else(|e| panic!("{class} at {x}: {e:?} on {}", world.map().side()));
            world.index_of(id).unwrap()
        };
        let set = |world: &mut World<'_>, index, target| {
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        };
        let (boat, copter, walker, idle) =
            (spawn(&mut world, 1, 2.5), spawn(&mut world, 2, 4.5), spawn(&mut world, 1, 6.5), 0);
        set(&mut world, boat, Target::Unload { x: 9, y: 7, ends: UnloadEnds::both((9, 7)) });
        set(&mut world, copter, Target::Unload { x: 9, y: 9, ends: UnloadEnds::both((9, 9)) });
        let place = Point::Exact { x: 8.25f32.to_bits(), y: 2.5f32.to_bits(), z: 0 };
        set(
            &mut world,
            walker,
            Target::Location { x: 8, y: 2, point: place, facing: crate::behavior::Facing::NONE },
        );
        let quiet = spawn(&mut world, 1, 8.5);
        world.show_unload_markers(&[quiet, boat, copter, walker], 0, 1);
        let (kept, made) = world.order_markers();
        let rings: Vec<Marker> = kept.copied().collect();
        assert_eq!(made, 3, "the member with no goal rings nothing: {idle}");
        let id = |index: u32| Some(world.units()[index as usize].id);
        assert_eq!((rings[0].unit, rings[0].record), (id(boat), MOVE));
        let ground = world.map().height_at(9.5, 7.5).unwrap();
        assert_eq!(rings[0].point, [9.5, 7.5, ground], "the tile's centre on the ground");
        assert_eq!(rings[0].end, End::Other { unloading: true }, "yellow: an unload");
        assert_eq!(rings[1].point, [4.5, 3.5, world.units()[copter as usize].z], "at itself");
        assert_eq!((rings[2].point[0], rings[2].point[1]), (8.25, 2.5), "at its place");
        assert!(matches!(rings[2].end, End::Place { .. }), "a place's ring");
        let many: Vec<u32> =
            (0..12).map(|at| spawn(&mut world, 1, 2.5 + (at % 7) as f32)).collect();
        for &index in &many {
            set(&mut world, index, Target::Unload { x: 5, y: 5, ends: UnloadEnds::both((5, 5)) });
        }
        world.show_unload_markers(&many, 0, 1);
        assert_eq!(world.order_markers().1, 3 + UNLOAD_RINGS_MAX, "ten at most");
    }

    /// A move's ring (0xb8, 004b1600..004b1691) is green when its goal keeps the no-engage byte
    /// (`+0x30`) and orange for a move that may fight on the way; its height is the ground's
    /// passed through the member's class slot 1 (read from the binary): a building's lifted by
    /// 0.001, a Dock's and a carrier's at 0, a ship's held at 0 from below, a land unit's kept.
    #[test]
    fn a_move_ring_takes_its_colour_and_height_from_the_goal_and_class() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].unit_class = 2;
        fixture.classes[3].unit_class = 21;
        fixture.classes[4].unit_class = 4;
        let mut world = fixture.world(1);
        let walker = world.spawn(1, 1, 2.5, 3.5, None).unwrap();
        let walker = world.index_of(walker).unwrap();
        for engage in [false, true] {
            let facing = crate::behavior::Facing::NONE.with_engage(engage);
            let target = Target::Location { x: 6, y: 4, point: Point::Centre, facing };
            world.unit_mut(walker).goal = Goal { target, player: true, attempts: 0 };
            let order = Order { record: MOVE, target: None, player: 1, queue: 0 };
            world.show_order_markers(&[walker], 0, order);
            let (kept, _) = world.order_markers();
            let ring = *kept.last().unwrap();
            assert!(
                matches!(ring.end, End::Place { forced, .. } if forced == !engage),
                "engage {engage}: {:?}",
                ring.end
            );
            let ground = world.map().height_at(6.5, 4.5).unwrap().max(0.0);
            assert_eq!(ring.point, [6.5, 4.5, ground], "a land unit's ring on the ground");
        }
        let unit = |class| crate::units::Unit { class, ..world.units()[walker as usize] };
        let at = |z: f32| [1.5, 1.5, z];
        assert_eq!(world.class_point(&unit(1), at(0.25)), at(0.25), "a land unit: kept");
        assert_eq!(world.class_point(&unit(2), at(0.25)), at(0.25 + 0.001), "a building: lifted");
        assert_eq!(world.class_point(&unit(3), at(0.25)), at(0.0), "a carrier: at 0");
        assert_eq!(world.class_point(&unit(4), at(-0.5)), at(0.0), "a ship: held at 0");
        assert_eq!(world.class_point(&unit(4), at(0.5)), at(0.5), "a ship above 0: kept");
    }

    /// An Airport or a carrier rings the queue whose last goal was made last, the last such
    /// queue of several made at once, whatever queue the order names (004b12a2, goal slot 14);
    /// one whose goals are all older than those chosen before it rings the queue chosen then;
    /// another member rings the order's own.
    #[test]
    fn a_carrier_rings_the_queue_of_its_last_goal() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[4].airport = true;
        let mut world = fixture.world(1);
        let mut spawn = |class, x: f32| {
            let id = world.spawn(1, class, x, 3.5, None).unwrap();
            world.index_of(id).unwrap()
        };
        let (carrier, older, walker) = (spawn(4, 2.5), spawn(4, 4.5), spawn(1, 6.5));
        let place = |x| Goal { target: Target::location(x, 5), player: true, attempts: 0 };
        let mut give = |index: u32, queue: u8, x, made| {
            if queue == 0 {
                world.unit_mut(index).goal = place(x);
            } else {
                let _ = world.append_sortie(index, usize::from(queue) - 1, place(x));
            }
            assert_eq!(world.units()[index as usize].goals_made[1..], [0; 3], "at the start");
            (index, queue, made)
        };
        let given = [
            give(carrier, 0, 1, 50),
            give(carrier, 1, 2, 70),
            give(carrier, 1, 3, 90),
            give(carrier, 2, 4, 90),
            give(carrier, 3, 6, 80),
            give(older, 2, 7, 40),
            give(older, 3, 8, 10),
            give(walker, 0, 9, 0),
        ];
        for (index, queue, made) in given {
            world.unit_mut(index).goals_made[usize::from(queue)] = made;
        }
        let rung = |world: &mut World<'_>, members: &[u32]| -> Vec<(u8, f32)> {
            let before = world.order_markers().1;
            let order = Order { record: MOVE, target: None, player: 1, queue: 0 };
            world.show_order_markers(members, 0, order);
            let (kept, made) = world.order_markers();
            let kept: Vec<_> = kept.map(|m| (m.queue, m.point[0])).collect();
            kept[kept.len() - (made - before) as usize..].to_vec()
        };
        assert_eq!(rung(&mut world, &[carrier]), [(2, 4.5)], "the last of the two made at 90");
        assert_eq!(rung(&mut world, &[older]), [(2, 7.5)], "the later of its own");
        // Its own are older than the carrier's: it keeps queue 2, and the walker the order's.
        assert_eq!(
            rung(&mut world, &[carrier, older, walker]),
            [(2, 4.5), (2, 7.5), (0, 9.5)],
            "each its queue"
        );
        world.unit_mut(carrier).goals_made[1] = 95;
        assert_eq!(rung(&mut world, &[carrier]), [(1, 3.5)], "behind the queue's head");
    }

    /// The markers kept for the view are the last 64, oldest first, and the count made keeps
    /// rising past them.
    #[test]
    fn the_ring_keeps_the_last_markers_oldest_first() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        for made in 0..150u32 {
            world.order_markers.push(Marker { tick: made, ..Marker::default() });
            let (kept, count) = world.order_markers();
            let ticks: Vec<u32> = kept.map(|m| m.tick).collect();
            assert_eq!(count, made + 1);
            let first = (made + 1).saturating_sub(MARKERS_MAX as u32);
            assert_eq!(ticks, (first..=made).collect::<Vec<_>>(), "after {made}");
        }
    }
}

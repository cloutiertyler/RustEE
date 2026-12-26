//! Object kind 6, object to area (`ObjectToObject_005b32cb`; the editor's
//! `EESETSETObjectToArea` edits its area `+0x164` and order `+0x160`), read from the code and
//! the disassembly of 005b32cb..005b40ef (`notes/triggers.md` 4.1).
//!
//! 1. **The tile.** With an area whose anchor is neither unset (−10000, `IsPointUnset_005aa1aa`)
//!    nor negative (`IsPointNegative_005aa1bf`), one draw picks a tile of its list (`GetTiles`).
//!    Its corner, as floats, is the point every order below goes to.
//! 2. **Each unit.** The object is resolved; each listed unit with hit points that is not dying
//!    (actions 6001 to 6004) and takes commands or is frozen is taken over ([`take_over`]): its
//!    computer player lets it go, it is unfrozen and back on its class's deletable byte
//!    (`+0x334`, `crate::deletion`). Then by the area:
//!    - **unset**: the unit remembers where it stands (`crate::stood`), and every unit that is
//!      not a building, whose class's slot 21 is false, leaves the map
//!      (`TakeUnitOffMap_005ef8a8`); an airport or carrier leaves its air traffic control
//!      either way (`UnregisterAirport` 00543a92);
//!    - **negative** (the built-in area 1): a unit off the map comes back to where it stood,
//!      unless that is the unset mark; no order is given;
//!    - **placed**: a unit off the map is placed in the area by the object's own placement with
//!      the area lent to it as an "in area" test and no proximity test
//!      (`PickTargetPoint_005b65a5`, its draws); a unit on the map joins its owner's list.
//!
//!    A unit coming back that a transport carries (`+0x1d8`) is unloaded from it there
//!    (`UnloadOccupantById_005ef068`, `UnloadOccupant_005eed30`: back on the map, idle, its room
//!    given back), any other set down there (`CommitTransformation_005f043b`). Then it circles
//!    (1008) when it is an airplane (unit class 3) with flight time left (`+0x28c`) or a home
//!    airport (`+0x1d4`), else it idles (5000). An airplane held by an airport or carrier is not
//!    placed: it joins its owner's list.
//! 3. **The groups.** For an area placed, owner by owner (players 0 to 15), the owner's listed
//!    units make a new active group (`EEActiveGroup::EEActiveGroup` 005db37c, with its own short
//!    line, `crate::formation_objects`), which keeps the members that can move (`FUN_005dee09`).
//!    With any left, by the order:
//!    - **0 and 2** walk to the point: the group's goal is the player's location goal at the
//!      point at height 0, facing 0 not required, its no-engage byte set for order 0 and clear
//!      for 2 (`EEUGLocation` 00614ce6 with `order == 0`), keeping no formation
//!      (`SetGoal_005dd436(goal, 0)`), action 8000, dispatched (`DispatchGoal` 005dd463), which
//!      lays the group out round the point (`IssueMoveGoals_005db641`, `crate::group_move`). When
//!      the group's first member is an airplane (unit class 3) in Idle, each member instead
//!      takes that goal itself, its queue advanced (`World::advance_and_push`), and one not held by an airport or carrier
//!      takes off (action 1000);
//!    - **1** patrols: a new patrol group (`EEUGPatrol(1)` 00615446) takes the first member's
//!      tile when it is on the map, then the point's (`EEPPatrolGroup::AddPoint` 00552616,
//!      each a PathPoint with its draws), and every member patrols it (action 8013);
//!    - **4** unloads: each member takes an unload goal at the point's tile when it is a
//!      loaded transport that may unload there, else walks to it (action 8000), what it had
//!      queued farther back than the next goal kept (`World::trigger_unload`);
//!    - **3, 5 and 6** do nothing more;
//!    - **7 on** cast the power at `dbcalamity` position `order − 6` on the point's tile
//!      (005b3b4c..005b3dc6). Before the group is made, the owner's tech tree is walked in its
//!      own order (`CollectAllEpochTechIds_005bbad8`) for the techs granting that power (the
//!      record's `+0x44`) that the owner may research now (node slot 1); the power's class must
//!      be one cast on a place (slot 5 answering 2, `EELocationCalamityClass`). Each member the
//!      class's slot 19 lets cast there (the place test alone: not `CanCast`, so neither the
//!      power nor the explored test) takes the cast goal of the first of those techs it may
//!      cast (`UnitMayCast_005befcb`), `EEUGCastCalamity(member, none, x, y, tech, 1)`: its queue
//!      advanced, the goal pushed, PrepareToMove (8000) entered. No group goal is dispatched.
//!      The port's goal names the power rather than the tech (`behavior::Target::Cast`), so any
//!      such tech will do.
//!
//! 4. **The active list.** Last, whatever came before, the pending joiners and leavers are
//!    applied at once (`FlushPendingUnitQueues_0053066a`, 005b32cb's last call) rather than at the
//!    next tick's start. So a unit one effect takes off the map and the trigger's next effect
//!    puts back has left the list by then and joins it again. Left to the tick's flush, its
//!    joining would be passed over, since it is still listed, and its leaving would stand: on
//!    the map, but never updated again.
//!
//! A group holds at most [`crate::group_move::MEMBERS_MAX`] members **[port]**.

use super::placement::Placed;
use super::{Effect, Triggers};
use crate::behavior::casts::NO_TARGET;
use crate::behavior::{Facing, Goal, Point, Target, action};
use crate::group_move::{ENGAGE, MEMBERS_MAX};
use crate::world::World;

/// The orders (`+0x160`) the groups tell apart.
const WALK: u32 = 0;
const PATROL: u32 = 1;
const ATTACK_WALK: u32 = 2;
const UNLOAD: u32 = 4;
/// The last order that is not a cast.
const LAST_ORDER: u32 = 6;
/// The dying actions a unit is passed by in (`0x1771` to `0x1774`).
const DYING: core::ops::RangeInclusive<u16> = 6001..=6004;
/// Unit class 3: airplanes (`class+0x4b4`).
const AIRPLANE: i32 = 3;
/// The players whose groups are walked (`DAT_00918374`'s sixteen).
const OWNERS: u8 = 16;

/// The pitch and roll the effect starts from, before any unit's (005b33aa to 005b33b1).
const LEVEL: (f32, f32) = (0.0, 0.0);

const _: () = assert!(LAST_ORDER > UNLOAD && UNLOAD > ATTACK_WALK, "the orders in order");
const _: () = assert!(OWNERS as usize <= crate::world::PLAYER_COUNT_MAX, "player slots");

impl Triggers<'_> {
    /// Object kind 6 (the module's notes).
    pub(super) fn object_to_area(&mut self, effect: &Effect, world: &mut World<'_>) {
        assert!(effect.category == 1 && effect.kind == 6, "the object effect to an area");
        self.send_to_area(effect, world);
        world.flush_activations();
        assert!(world.units().iter().all(|u| !u.leaving), "every leaver left the list");
    }

    /// The effect but for its last step, the flush (the module's notes, 1 to 3).
    fn send_to_area(&mut self, effect: &Effect, world: &mut World<'_>) {
        let Some(object) = self.storage.objects.get(crate::map::index(effect.object)).copied()
        else {
            return;
        };
        let Some(area) = self.storage.areas.get(crate::map::index(effect.to_area)).copied() else {
            return;
        };
        let placed = !area.unset() && !area.negative();
        let goal = if placed { self.area_tile_drawn(effect.to_area, world) } else { None };
        let (_, listed) = self.resolve(effect.object, world);
        let lent =
            super::Object { area_test: 1, area: effect.to_area, proximity_test: 0, ..object };
        let mut walkers = 0usize;
        let mut lean = LEVEL;
        for at in 0..listed {
            let position = self.storage.scratch[crate::map::index(at)];
            let unit = world.units()[crate::map::index(position)];
            if !unit.alive || unit.hit_points == 0 || DYING.contains(&unit.action) {
                continue;
            }
            if !take_over(world, position) {
                continue;
            }
            if area.unset() {
                take_off(world, position);
            } else if !unit.held || held_airplane(world, position) {
                // The groups are walked after every unit is placed; the scratch keeps them.
                self.storage.scratch[walkers] = position;
                walkers += 1;
            } else if area.negative() {
                if let Some(point) = stood_point(world, position) {
                    lean = come_back(world, position, point, (false, lean));
                }
            } else if let Some(Placed::Tile((x, y))) =
                self.pick_target_point(&lent, unit.class, true, world)
            {
                if world.map_tile((x, y)).is_some() {
                    let (x, y) = (super::effects::unsigned(x), super::effects::unsigned(y));
                    #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
                    let point = (x as f32 + 0.5, y as f32 + 0.5);
                    lean = come_back(world, position, point, (true, lean));
                }
            }
        }
        if let Some(goal) = goal {
            for owner in 0..OWNERS {
                self.order_group(effect.order, (owner, walkers), goal, world);
            }
        }
        assert!(walkers <= crate::map::index(listed), "walkers are listed units");
        assert!(goal.is_none() || placed, "a goal only in a placed area");
    }

    /// Owner `owner`'s group among the first `walkers` units of the scratch, ordered toward
    /// tile `goal` (the module's notes, 3).
    fn order_group(
        &self,
        order: u32,
        (owner, walkers): (u8, usize),
        goal: (u16, u16),
        world: &mut World<'_>,
    ) {
        let mut members = [0u32; MEMBERS_MAX];
        let mut count = 0;
        for &position in &self.storage.scratch[..walkers] {
            let unit = world.units()[crate::map::index(position)];
            if unit.owner == owner && unit.alive {
                crate::room::push("units a trigger orders", &mut members, &mut count, position);
            }
        }
        if count == 0 {
            return;
        }
        if let Some(slot) = world.group_build(owner, &members[..count]) {
            let line = world.moves.formations.own_line();
            world.moves.formations.groups[usize::from(slot - 1)] = line;
        }
        let count = world.keep_mobile(&mut members[..count]);
        let group = &mut members[..count];
        if group.is_empty() {
            return;
        }
        let point = [f32::from(goal.0), f32::from(goal.1), 0.0];
        match order {
            WALK | ATTACK_WALK => walk(world, owner, group, point, order == ATTACK_WALK),
            PATROL => patrol(world, owner, group, goal),
            UNLOAD => {
                for &index in group.iter() {
                    world.trigger_unload(index, goal);
                }
            }
            _ if order > LAST_ORDER => cast(world, group, goal, order - LAST_ORDER),
            _ => {}
        }
        assert!(count <= MEMBERS_MAX, "a bounded group");
        assert!(usize::from(owner) < usize::from(OWNERS), "one of the sixteen");
    }
}

/// The two orders' first step on a living unit (005b3564..005b35b5 here, the same in
/// `OrderObjectToObject_005b1f5b`). One that takes no command (`+0x335` clear) is passed over
/// unless it is frozen (`+0x33b`): an airplane landing or bombing goes on with it. Any other has
/// its player's slot 19 called on it (vtable `+0x4c`, 005b3580: `World::hold_for_computer`), so a
/// computer player's fighter leaves the personnel and the attack groups before it is ordered; and
/// it is unfrozen and back on its class's deletable byte. A simple object (no `+0x30`: a mine, a
/// tree, a lamp) is none of the movers (005b1f5b and 005b32cb both ask for it first). Returns
/// whether it was taken.
pub(super) fn take_over(world: &mut World<'_>, index: u32) -> bool {
    let unit = world.units()[crate::map::index(index)];
    assert!(unit.alive, "a living unit");
    if !world.made_complex(unit.class) || unit.deaf && !unit.frozen {
        return false;
    }
    world.hold_for_computer(unit.id);
    world.freeze(index, false);
    world.hold_from_deletion(index, false);
    let now = world.units()[crate::map::index(index)];
    assert!(!now.frozen && !now.deaf, "it takes commands");
    true
}

/// An airplane held by an airport or carrier (`+0x1d8` set, unit class 3): it joins the group
/// rather than being placed.
fn held_airplane(world: &World<'_>, index: u32) -> bool {
    let unit = world.units()[crate::map::index(index)];
    let carried = matches!(unit.ferry, crate::transport::Ferry::Carried { .. });
    let held = carried && world.class_of(&unit).unit_class == AIRPLANE;
    assert!(!carried || unit.held, "a passenger is off the map");
    assert!(!held || unit.alive, "a listed unit lives");
    held
}

/// The unset area's unit (005b35c1..005b3731): it remembers where it stands (its transform's
/// translation, the port's position); an airport or carrier leaves its air traffic control;
/// a unit that is not a building leaves the map.
fn take_off(world: &mut World<'_>, index: u32) {
    let unit = world.units()[crate::map::index(index)];
    world.unit_mut(index).stood = crate::stood::Stood(unit.x, unit.y);
    if world.serves_air_traffic(&unit) {
        world.unregister_airport(unit.id, world.anchor(&unit));
    }
    let building = crate::units::is_building(world.class_of(&unit));
    if !building {
        world.lift(index);
    }
    let now = world.units()[crate::map::index(index)];
    assert!(building || now.held, "off the map unless a building");
    assert!(now.stood.0 == unit.x, "it remembers where it stood");
}

/// Where the negative area's unit off the map comes back (005b3401..005b3474): the point where
/// it stood, unless that is the unset mark; also none off the map **[port: the original
/// commits the transform wherever it is]**.
fn stood_point(world: &World<'_>, index: u32) -> Option<(f32, f32)> {
    let unit = world.units()[crate::map::index(index)];
    assert!(unit.held, "only a unit off the map comes back");
    if !unit.stood.returns() || unit.stood.0 < 0.0 || unit.stood.1 < 0.0 {
        return None;
    }
    // Not below zero, so truncation is the floor.
    #[allow(clippy::cast_possible_truncation, reason = "a tile of the map, checked below")]
    let tile = (unit.stood.0 as i32, unit.stood.1 as i32);
    world.map_tile(tile)?;
    assert!(unit.stood.0 >= 0.0 && unit.stood.1 >= 0.0, "a point of the map");
    Some((unit.stood.0, unit.stood.1))
}

/// What a unit coming back is given besides its point: the angles and the height of the
/// transformation the original commits (005b3929 to 005b39fc).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PutBack {
    yaw: f32,
    tilt: (f32, f32),
    z: f32,
    /// The tile it stands on, where its place gives another: a class wider than one tile
    /// ([`come_back`]).
    tile: Option<crate::units::KeptTile>,
}

impl World<'_> {
    /// What unit `index`, off the map, is given as it comes back at `point`, `drawn` in a placed
    /// area or where it stood **[sure: the disassembly of 005b383e..005b39e1]**:
    ///
    /// - the yaw read back from the axes it left with (`UMArcTan2(+0x140, +0x130)`), which a
    ///   lean both ways turns from the one it faced;
    /// - the ground's pitch and roll at the point, sampled along an identity matrix
    ///   (0051216a at 005b3988, 00512257 at 005b39ac), so as one facing 0 would lean, whichever
    ///   way it faces; each by its class's flag alone (`+0x5f3`, `+0x5f4`), an airplane's too.
    ///   Without the flag it takes the angle of `lean`, the one the effect wrote last: the two
    ///   are cleared once, before its first unit (005b33aa to 005b33b1), written only with the
    ///   flag (005b398d, 005b39b1) and passed for every unit (005b39c7 to 005b39d1). So a soldier
    ///   put back after a tank leans as the ground tilts the tank;
    /// - the height it left with; in a placed area its tile's lowest corner (`+0x10`), but for a
    ///   class that flies, which only where that corner is above it takes its class's flight
    ///   height (`+0x418`), as it is and not over the ground.
    fn put_back_as(
        &self,
        index: u32,
        point: (f32, f32),
        (drawn, lean): (bool, (f32, f32)),
    ) -> PutBack {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.held, "off the map until now");
        let class = self.class_of(&unit);
        let yaw = crate::exit_spot::facing_back(&self.placement(&unit));
        let level = rts_engine::transformation::IDENTITY;
        let (_, pitch, roll) = self.aligned(&level, point, class.tilts);
        let tilt =
            (if class.tilts.0 { pitch } else { lean.0 }, if class.tilts.1 { roll } else { lean.1 });
        let mut z = unit.z;
        #[allow(clippy::cast_possible_truncation, reason = "a tile of the map")]
        let tile = (point.0 as i32, point.1 as i32);
        if drawn && self.map_tile(tile).is_some() {
            let lowest = self.map.lowest(tile.0.unsigned_abs(), tile.1.unsigned_abs());
            if !crate::animation::AIR_CLASSES.contains(&class.unit_class) {
                z = lowest;
            } else if lowest > z {
                z = class.flight.height;
            }
        }
        assert!(z.is_finite(), "a height");
        PutBack { yaw, tilt, z, tile: None }
    }

    /// Unit `index`, just set down, has `back` in its transformation.
    pub(crate) fn put_back(&mut self, index: u32, back: PutBack) {
        assert!(!self.units()[crate::map::index(index)].held, "on the map");
        if back.tile.is_some() {
            self.sight(index, false);
            self.unit_mut(index).kept_tile = back.tile;
            self.moved(index);
            self.sight(index, true);
        }
        self.orientation_written(index, back.yaw, back.tilt);
        self.unit_mut(index).z = back.z;
        assert!(back.z.is_finite(), "a height");
    }
}

/// Unit `index`, off the map, comes back at `point` (005b3474..005b3731), `drawn` in a placed
/// area: unloaded there from the transport carrying it (`UnloadOccupantById_005ef068`), else set
/// down there, with what [`World::put_back_as`] says; then it circles (1008) if it is a scripted
/// airplane with flight time left or a home airport, else it idles (5000).
///
/// A class more than a tile wide (`+0x58c`; some scenery, never a building) ends half its width
/// past the point on both axes, on the tile it was set down on (005b3a26 to 005b3a56, which
/// writes the unit's own transformation) **[port: not where that is off the map]**.
///
/// `lean` is the pitch and roll the effect wrote last; returns those it has written now.
fn come_back(
    world: &mut World<'_>,
    index: u32,
    point: (f32, f32),
    (drawn, lean): (bool, (f32, f32)),
) -> (f32, f32) {
    let unit = world.units()[crate::map::index(index)];
    assert!(unit.held, "only a unit off the map comes back");
    let mut back = world.put_back_as(index, point, (drawn, lean));
    let place = past(world, world.class_of(&unit).tile_size, point);
    if place != point {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let tile = (point.0 as u16, point.1 as u16);
        back.tile = Some(crate::units::KeptTile { tile, single: false });
    }
    let point = place;
    if matches!(unit.ferry, crate::transport::Ferry::Carried { .. }) {
        world.unload_occupant(index, point, back);
    } else {
        world.set_down_at(index, point);
        world.put_back(index, back);
    }
    let airplane = world.class_of(&unit).unit_class == AIRPLANE;
    let flying = airplane && (unit.flight_milliseconds != 0 || unit.airport.is_some());
    if flying && unit.action != 0 {
        world.enter(index, crate::behavior::aircraft::flight::CIRCLE);
    } else {
        world.idle(index);
    }
    let now = world.units()[crate::map::index(index)];
    assert!(!now.held, "back on the map");
    assert!((now.x, now.y) == point, "at the point");
    back.tilt
}

/// `point` moved half of `size` tiles on both axes, for a class wider than one.
fn past(world: &World<'_>, size: u32, point: (f32, f32)) -> (f32, f32) {
    if size <= 1 {
        return point;
    }
    #[allow(clippy::cast_precision_loss, reason = "a footprint of a few tiles")]
    let half = size as f32 * 0.5;
    let moved = (point.0 + half, point.1 + half);
    #[allow(clippy::cast_possible_truncation, reason = "a tile of the map, or none")]
    let on = world.map_tile((moved.0 as i32, moved.1 as i32)).is_some();
    assert!(half >= 1.0, "wider than a tile");
    assert!(moved.0 > point.0 && moved.1 > point.1, "past it");
    if on { moved } else { point }
}

/// Orders 7 on for the group `group` (the module's notes, 3): each member that may cast power
/// `power` (a `dbcalamity` position) on tile `goal` takes the cast goal.
fn cast(world: &mut World<'_>, group: &[u32], goal: (u16, u16), power: u32) {
    let Ok(power) = u8::try_from(power) else { return };
    let Some(class) = world.calamity_class(power).copied() else { return };
    // A class the port does not run is one of the records with no class object (slot 5 not
    // answering 2 either way); a unit class fails the cast to `EELocationCalamityClass`.
    if class.kind == 0 || class.on_unit() {
        return;
    }
    let mut ordered = 0usize;
    for &index in group {
        let unit = world.units()[crate::map::index(index)];
        // An unscripted member keeps no goal **[port]**.
        if unit.action == 0 || !world.calamity_place_fits(unit.owner, &class, goal) {
            continue;
        }
        // The goal names the power, not the tech, so which of the techs comes first in the
        // walk does not matter: only that one does.
        let granting = world.techs().iter().any(|tech| {
            tech.calamity == i32::from(power)
                && world.available(unit.owner, tech)
                && tech.produced_by(unit.class)
        });
        if !granting {
            continue;
        }
        let target = Target::Cast { target: NO_TARGET, x: goal.0, y: goal.1, power };
        world.advance_and_push(index, Goal { target, player: true, attempts: 0 });
        world.enter(index, action::PREPARE_TO_MOVE);
        ordered += 1;
    }
    assert!(ordered <= group.len(), "only members are ordered");
    assert!(class.kind != 0 && !class.on_unit(), "a place power the port runs");
}

/// Orders 0 and 2 for the group `group` of `owner` (005b3f76..005b4065): the location goal at
/// `point`, its no-engage byte clear when `engage`.
pub(crate) fn walk(
    world: &mut World<'_>,
    owner: u8,
    group: &mut [u32],
    point: [f32; 3],
    engage: bool,
) {
    let leader = world.units()[crate::map::index(group[0])];
    let flying = world.class_of(&leader).unit_class == AIRPLANE;
    if flying && leader.action == action::IDLE {
        for &index in group.iter() {
            take_off_toward(world, index, point, engage);
        }
        return;
    }
    let settings = if engage { ENGAGE } else { 0 };
    let left = world.issue_move_goals(owner, group, point, (0.0, settings));
    assert!(left <= group.len(), "only members are left");
    assert!(point[2] == 0.0, "at height 0");
}

/// One member of a group led by an idle airplane (005b3f9e..005b4006): its queue advanced
/// (`AdvanceGoalQueue_005eae25(0)`), the location goal pushed in place of the next head, the
/// goals behind it kept (`PushUnitGoal_005f05bd`), and, unless an
/// airport or carrier holds it, Takeoff (1000) entered. An unscripted member is ordered to
/// the point's tile **[port]**.
pub(super) fn take_off_toward(world: &mut World<'_>, index: u32, point: [f32; 3], engage: bool) {
    let unit = world.units()[crate::map::index(index)];
    let tile = crate::group_move::goal_tile(world.map(), point);
    if unit.action == 0 {
        world.order_move(unit.owner, unit.id, tile);
        return;
    }
    let facing = Facing::new(0.0, false).with_engage(engage);
    let exact = Point::exact(point[0], point[1], point[2]);
    let target = Target::Location { x: tile.0, y: tile.1, point: exact, facing };
    world.advance_and_push(index, Goal { target, player: true, attempts: 0 });
    let carried = matches!(unit.ferry, crate::transport::Ferry::Carried { .. });
    if !carried {
        world.enter(index, crate::behavior::aircraft::flight::TAKEOFF);
    }
    let now = world.units()[crate::map::index(index)];
    assert!(!now.alive || now.goal.is_some(), "the member holds the goal");
    assert!(carried || !now.held, "only a passenger is off the map");
}

/// Order 1 for the group `group` of `owner` (005b3ff1..005b4083): a new patrol group with the
/// first member's tile, when it is on the map, and the goal's tile, which every scripted
/// member patrols, walking to the goal first (`World::dispatch_patrol` with no current point).
pub(super) fn patrol(world: &mut World<'_>, owner: u8, group: &[u32], goal: (u16, u16)) {
    let Some(patrol) = world.new_patrol_group(owner) else { return };
    let leader = world.units()[crate::map::index(group[0])];
    if !leader.held {
        let (x, y) = world.anchor_tile(&leader);
        if let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) {
            let _ = world.add_patrol_point(patrol, (x, y), (owner, None));
        }
    }
    let _ = world.add_patrol_point(patrol, goal, (owner, None));
    for &index in group {
        if world.units()[crate::map::index(index)].action == 0 {
            continue;
        }
        // A new `EEUGPatrol(1)` with no current point (005b3ef7), given by `DispatchGoal`.
        world.dispatch_patrol(index, patrol, None);
    }
    assert!(world.patrols[usize::from(patrol)].live, "the group lives");
    assert!(world.patrols[usize::from(patrol)].count >= 1, "the goal's point at least");
}

#[cfg(test)]
pub(super) mod tests {
    extern crate std;
    use super::{LEVEL, come_back};
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// A fixture on a slope that rises 0.25 a tile one way and 0.5 the other, its fighters
    /// (class 1) of `unit_class` and leaning both ways.
    pub(in crate::triggers) fn on_a_slope(unit_class: i32) -> Fixture {
        let mut fixture = Fixture::new();
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        fixture.shape(|x, y| (x + 2 * y) as f32 * 0.25);
        (fixture.classes[1].tilts, fixture.classes[1].unit_class) = ((true, true), unit_class);
        fixture
    }

    /// Runs the effect with the negative area on `ids`, in that order, as one object's units.
    fn put_back_together(world: &mut World<'_>, ids: [u32; 2]) {
        let effect = crate::triggers::Effect {
            category: 1,
            kind: 6,
            object: 1,
            to_area: 1,
            ..Default::default()
        };
        with_members(ids, |triggers| triggers.object_to_area(&effect, world));
        assert!(ids.iter().all(|id| !world.unit(*id).unwrap().held), "both back");
    }

    /// Runs `run` on triggers whose object 1 is the units `ids`, in that order, and whose area 1
    /// is the negative one.
    pub(in crate::triggers) fn with_members<const COUNT: usize>(
        ids: [u32; COUNT],
        run: impl FnOnce(&mut crate::triggers::Triggers<'_>),
    ) {
        use crate::triggers::*;
        let mut members = ids;
        let count = u32::try_from(COUNT).unwrap();
        let object =
            Object { frozen: true, members: Span { first: 0, count }, ..Object::default() };
        let mut objects = [Object { frozen: true, ..Object::default() }, object];
        let mut areas = [Area::default(), Area { anchor_x: -1, anchor_y: -1, ..Area::default() }];
        let (mut scratch, mut nearby, mut deeper) = ([0; 8], [0; 8], [0; 8]);
        let mut triggers = Triggers {
            storage: Storage {
                triggers: &mut [],
                condition_references: &mut [],
                effect_references: &mut [],
                conditions: &mut [],
                effects: &mut [],
                objects: &mut objects,
                areas: &mut areas,
                members: &mut members,
                pending: &mut [],
                scratch: &mut scratch,
                nearby: &mut nearby,
                deeper: &mut deeper,
                tiles: &mut [],
                town_tiles: &mut [],
                names: &mut [],
                extras: &mut [],
                dialogs: &mut [],
            },
            triggers: 0,
            members_used: count,
            town_tiles_used: 0,
            names: 0,
            extras: 0,
            reapplying: false,
            pending: 0,
            clock_ms: 0.0,
            pass_ms: PASS_MILLISECONDS,
            cinematic: false,
            scene: Scene::default(),
            setup: Setup { humans: 1 << 1, difficulty: 1 },
            outcomes: [Outcome::Playing; PLAYER_COUNT_MAX],
            report: Report::default(),
            dialogs: dialogs::Dialogs::default(),
        };
        run(&mut triggers);
        assert_eq!(triggers.members_used, count, "the same units");
    }

    /// What unit `id`, lying at yaw 2 on the slope, comes back with at `point`: checks its
    /// facing and its lean, and returns its height.
    fn stands_as_written(world: &World<'_>, id: u32, left: f32, point: (f32, f32)) -> f32 {
        let unit = *world.unit(id).unwrap();
        assert!(!unit.held && (unit.x, unit.y) == point, "back at the point");
        assert_eq!(unit.yaw, left, "facing as its axes read when it left");
        assert!((left - 2.0).abs() > 0.01, "not as it faced: it leaned both ways");
        let along_zero = world.ground_tilt_at(point, 0.0, (true, true));
        let own = world.ground_tilt_at(point, left, (true, true));
        let rows = world.placement(&unit);
        let made = |(pitch, roll): (f32, f32)| {
            crate::models::oriented(left, pitch, roll, [unit.x, unit.y, unit.z])
        };
        let close = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1.0e-5);
        assert!(close(&rows, &made(along_zero)), "leaning as one facing 0 would");
        assert!(!close(&rows, &made(own)), "not along its own facing");
        unit.z
    }

    /// A tank taken off a slope and put back faces the yaw read back from its lean, and leans as
    /// the ground tilts one that faces 0 (005b3988, 005b39ac), until it turns: then the ground's
    /// along its own facing. Where it stood it has the height it left with; in a placed area its
    /// tile's lowest corner. A save keeps it.
    #[test]
    fn a_unit_put_back_leans_as_if_it_faced_0() {
        for drawn in [false, true] {
            let mut fixture = on_a_slope(5);
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).yaw = 2.0;
            let before = *world.unit(id).unwrap();
            let left = crate::exit_spot::facing_back(&world.placement(&before));
            super::take_off(&mut world, index);
            let point = if drawn { (6.5, 4.5) } else { (5.5, 5.5) };
            come_back(&mut world, index, point, (drawn, LEVEL));
            let z = stands_as_written(&world, id, left, point);
            assert_eq!(z, if drawn { world.map.lowest(6, 4) } else { before.z });
            let sum = world.checksum();
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut again = on_a_slope(5);
            let mut again = again.world(3);
            crate::save::load(&mut again, &bytes[..length]).unwrap();
            assert_eq!(again.checksum(), sum, "saved so");
            (0..20).for_each(|_| world.step());
            let rests = *world.unit(id).unwrap();
            assert_eq!(rests.yaw, left, "facing the same");
            assert!(rests.held_tilt.is_some(), "at rest it stands so");
            assert!(world.face(id, 1.0), "it turns");
            let turned = *world.unit(id).unwrap();
            let ground = world.ground_tilt(&turned, (true, true));
            assert_eq!(world.land_tilt(&turned), ground, "with the ground again");
        }
    }

    /// One that a transport carries keeps the lean it boarded with, though the transport stands
    /// on other ground, so the yaw read back is of that; it is let out standing as any other.
    #[test]
    fn a_passenger_put_back_reads_the_axes_it_boarded_with() {
        let mut fixture = crate::transport::tests::with_transport();
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        fixture.shape(|x, y| if x < 7 { (x + 2 * y) as f32 * 0.25 } else { 0.0 });
        (fixture.classes[1].tilts, fixture.classes[1].unit_class) = ((true, true), 5);
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 5, 8.5, 5.5, None).unwrap();
        let rider = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
        let (host, index) = (world.index_of(transport).unwrap(), world.index_of(rider).unwrap());
        world.unit_mut(index).yaw = 2.0;
        let left = crate::exit_spot::facing_back(&world.placement(world.unit(rider).unwrap()));
        world.board(index, host);
        let aboard = *world.unit(rider).unwrap();
        assert_eq!((aboard.x, aboard.y), (8.5, 5.5), "where its holder is");
        assert_eq!(crate::exit_spot::facing_back(&world.placement(&aboard)), left, "as it was");
        come_back(&mut world, index, (4.5, 4.5), (true, LEVEL));
        let z = stands_as_written(&world, rider, left, (4.5, 4.5));
        assert_eq!(z, world.map.lowest(4, 4), "its tile's lowest corner");
        assert_eq!(world.aboard(transport).0, 0, "let out");
    }

    /// An airplane's class has the flags, and nothing here asks for its unit class: it too stands
    /// tilted by the ground, facing what its axes read, and steers on by its own orientation. In
    /// a placed area it keeps its height over lower ground, and under higher takes its class's
    /// flight height as it is.
    #[test]
    fn an_airplane_put_back_leans_with_the_ground() {
        for (height, expected) in [(9.0f32, 9.0f32), (0.5, 3.0)] {
            let mut fixture = on_a_slope(3);
            fixture.classes[1].flight.height = 3.0;
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let plane = world.unit_mut(index);
            (plane.yaw, plane.held_tilt, plane.z) = (2.0, Some((0.3, 0.3)), height);
            let left = crate::exit_spot::facing_back(&world.placement(world.unit(id).unwrap()));
            super::take_off(&mut world, index);
            come_back(&mut world, index, (6.5, 4.5), (true, LEVEL));
            assert_eq!(stands_as_written(&world, id, left, (6.5, 4.5)), expected);
            assert_eq!(world.unit(id).unwrap().kept_yaw, Some(2.0), "steering as before");
        }
    }

    /// The effect's two angles are cleared once and kept from unit to unit (005b33aa, 005b39c7): a
    /// soldier, whose class leans no way, comes back level when it is the first, and after a tank
    /// leans as the ground tilts the tank, whatever the ground at its own place; one whose class
    /// has a single flag takes the other angle. It stands so through a save, and its next step
    /// levels it.
    #[test]
    fn a_unit_without_the_flags_takes_the_lean_of_the_one_before() {
        for (flags, tank_first) in
            [((false, false), true), ((false, false), false), ((true, false), true)]
        {
            let make = || {
                let mut fixture = on_a_slope(5);
                #[allow(clippy::cast_precision_loss, reason = "a small map")]
                fixture.shape(|x, y| if x < 8 { (x + 2 * y) as f32 * 0.25 } else { 0.0 });
                fixture.classes[2] = fixture.classes[1];
                fixture.classes[2].tilts = flags;
                fixture
            };
            let mut fixture = make();
            let mut world = fixture.world(3);
            let places = if tank_first { [(1, 5.5), (2, 10.5)] } else { [(2, 10.5), (1, 5.5)] };
            let ids = places.map(|(class, x)| world.spawn(1, class, x, 5.5, None).unwrap());
            for id in ids {
                let index = world.index_of(id).unwrap();
                super::take_off(&mut world, index);
            }
            put_back_together(&mut world, ids);
            let tank = world.ground_tilt_at((5.5, 5.5), 0.0, (true, true));
            assert!(tank.0 != 0.0 && tank.1 != 0.0, "a slope both ways");
            let soldier = ids[usize::from(tank_first)];
            let unit = *world.unit(soldier).unwrap();
            let own = if flags.0 { 0.0 } else { tank.0 };
            let expected = if tank_first { (own, tank.1) } else { LEVEL };
            let rows =
                crate::models::oriented(unit.yaw, expected.0, expected.1, [unit.x, unit.y, unit.z]);
            assert_eq!(world.placement(&unit), rows, "{flags:?} {tank_first}: its axes");
            assert_eq!(unit.file_axes.is_some(), tank_first, "only what its class cannot make");
            let read = crate::motion::pitched_heading(unit.yaw, expected.0);
            assert_eq!(world.held_heading(&unit), read, "the heading a step reads");
            let _ = world.land_tilt(&unit);
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut again = make();
            let mut again = again.world(3);
            crate::save::load(&mut again, &bytes[..length]).unwrap();
            assert_eq!(again.checksum(), world.checksum(), "saved so");
            assert_eq!(again.placement(again.unit(soldier).unwrap()), rows, "through a save");
            (0..20).for_each(|_| world.step());
            assert_eq!(world.placement(world.unit(soldier).unwrap()), rows, "at rest it stays");
            assert!(world.face(soldier, 1.0), "it turns");
            let turned = *world.unit(soldier).unwrap();
            assert_eq!(turned.file_axes, None, "its own again");
        }
    }

    /// Scenery two tiles wide ends a tile past the point on both axes (005b3a56), standing on
    /// the tile it was set down on, but not off the map; one of a single tile stays.
    #[test]
    fn wide_scenery_ends_half_its_width_past_the_point() {
        for (size, expected) in [(1, (5.5, 5.5)), (2, (6.5, 6.5))] {
            let mut fixture = Fixture::new();
            (fixture.classes[1].unit_class, fixture.classes[1].tile_size) = (0, size);
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.lift(index);
            come_back(&mut world, index, (5.5, 5.5), (false, LEVEL));
            let back = *world.unit(id).unwrap();
            assert_eq!((back.x, back.y), expected);
            assert_eq!(world.anchor(&back), (5, 5), "its tile");
        }
        let mut fixture = Fixture::new();
        let world = fixture.world(3);
        assert_eq!(super::past(&world, 40, (5.5, 5.5)), (5.5, 5.5), "off the map");
    }
}

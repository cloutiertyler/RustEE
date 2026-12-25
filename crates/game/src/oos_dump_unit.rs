//! A unit's state in the out-of-sync dump (`EEComplexUnit::virtual_17` 005eb579, after the lines
//! `crate::oos_dump` writes): its goals, each by its own slot 5; its physics, animation, flight
//! and production; its class's and its stats' values; its transformation; and its waypoints. The
//! lines are the original's, in its order.
//!
//! The values come from the record a saved game holds of the unit (`World::with_entry`), the one
//! place the port's state is turned into the original's fields. It is made here only when a dump
//! is asked for, and the world is not changed.
//!
//! **[port]** Lines left out, for a reader to pass over rather than take for a difference: the
//! destination of an attack, the place and type of a building's site, the name of an attacker's
//! class, and the class values the port keeps no field of (priest and building conversion rates,
//! the room for objects carried, the missile's delay, the reaction to combat, fire on the move,
//! gravity); a group's action; and the area effects after their heading.

use crate::oos_dump::PREFIX;
use crate::restore_goals::Groups;
use crate::world::World;
use core::fmt::{Error, Result, Write};
use scenario::players_fields::{ComplexUnit, ContainerGoal, Goal, GoalFields};

/// A word as the original's `%d` prints it: signed.
fn signed(value: u32) -> i32 {
    i32::from_ne_bytes(value.to_ne_bytes())
}

/// A whole class value from the port's float of it.
#[allow(clippy::cast_possible_truncation, reason = "a small whole number")]
fn whole(value: f32) -> i32 {
    value as i32
}

/// One line of a float, `label` with its spaces, as `%6.6f` prints it.
fn float(out: &mut dyn Write, label: &str, value: f32) -> Result {
    writeln!(out, "{PREFIX}  {label}{:6.6}", f64::from(value))
}

/// One line of a number, `label` with its spaces, as `%6d` prints it.
fn number(out: &mut dyn Write, label: &str, value: i32) -> Result {
    writeln!(out, "{PREFIX}  {label}{value:6}")
}

/// One line of a flag or a small number, `label` with its spaces, as `%2d` prints it.
fn small(out: &mut dyn Write, label: &str, value: i32) -> Result {
    writeln!(out, "{PREFIX}  {label}{value:2}")
}

impl World<'_> {
    /// The rest of unit `index`'s lines. A unit that leaves nothing to save (deleted, or dead
    /// with nothing left) has none. `room` is for its lists.
    pub(crate) fn dump_unit_state(
        &self,
        index: u32,
        room: &mut [u8],
        out: &mut dyn Write,
    ) -> Result {
        let unit = &self.units()[crate::map::index(index)];
        if self.leaves_no_entry(unit) {
            return Ok(());
        }
        let mut lines = Ok(());
        let made = self.with_entry(index, (&Groups::EMPTY, room), &mut |entry| {
            if let Some(record) = &entry.complex_unit {
                lines = self.dump_record(index, record, out);
            }
            Ok(())
        });
        assert_eq!(unit.id, self.units()[crate::map::index(index)].id, "the world as it was");
        assert!(made.is_ok() || lines.is_ok(), "one failure at a time");
        made.map_err(|_| Error)?;
        lines
    }

    /// The lines of `record`, unit `index`'s.
    fn dump_record(&self, index: u32, record: &ComplexUnit<'_>, out: &mut dyn Write) -> Result {
        let banner = "**************";
        writeln!(out, "{PREFIX}  {banner}    GOALS        *************")?;
        let mut current = None;
        for (at, queue) in record.goal_queues.iter().enumerate() {
            let count = queue.goals.count();
            write!(out, "{PREFIX}  {banner} GOAL Queue({at:6}) Number Of Goals({count:6}) ")?;
            writeln!(out, "*************")?;
            for (place, goal) in queue.goals.iter().enumerate() {
                writeln!(out, "{PREFIX}  Goal Number({place:6}) Has a type of:\t{:6}", goal.kind)?;
                dump_goal(&goal, out)?;
                self.dump_goal_location(&goal, out)?;
                if let GoalFields::Location { flags, .. } = goal.fields {
                    let word = if flags[1] == 1 { "An" } else { "Not An" };
                    writeln!(out, "{PREFIX}  Location Goal Is {word} AutoWaypoint")?;
                }
                dump_goal(&goal, out)?;
                if at == 0 && place == 0 {
                    current = Some(goal);
                }
            }
        }
        if let Some(goal) = current {
            writeln!(out, "{PREFIX}  Current Goal:\t{:6}", goal.kind)?;
            self.dump_goal_location(&goal, out)?;
        }
        self.dump_motion(index, record, out)?;
        self.dump_class(index, record, out)?;
        for (label, at) in [("(x)", 3), ("(y)", 7), ("(z)", 11)] {
            let value = f64::from(record.transformation[at]);
            writeln!(out, "{PREFIX}  Model Location {label}: {value:6.6}")?;
        }
        for (at, value) in record.transformation.iter().enumerate() {
            let (row, column) = (at / 4, at % 4);
            writeln!(out, "{PREFIX}  Trans ({row},{column}):        {:6.6}", f64::from(*value))?;
        }
        writeln!(out, "{PREFIX}  Waypoint Size:{}", record.waypoints.count())?;
        for (at, waypoint) in record.waypoints.iter().enumerate() {
            let [x, y, z] = waypoint.point.map(f64::from);
            writeln!(out, "{PREFIX}  Waypoint[{at}]: X:{x:.6}, Y:{y:.6}, Z:{z:.6}")?;
        }
        let stars = "****************************";
        writeln!(out, "{PREFIX}  {stars} Unit Area Effects ********************")?;
        writeln!(out)?;
        assert!(record.goal_queues.count() <= scenario::fresh::QUEUES_MAX, "a class's queues");
        assert_eq!(record.transformation.len(), 16, "four by four");
        Ok(())
    }

    /// Where `goal` leads (the goal's slot 10), for the types whose place the port keeps. A
    /// gatherer waiting for its resource names its waiting place only without a storage
    /// (00610545, `crate::behavior::points`).
    fn dump_goal_location(&self, goal: &Goal<'_>, out: &mut dyn Write) -> Result {
        let mut point = match goal.fields {
            GoalFields::Location { point, .. } | GoalFields::AttackGround { point } => point,
            GoalFields::Gather { flag_b: 1, point_a, site, .. }
                if !scenario::players::Links::names(site) =>
            {
                point_a
            }
            GoalFields::Gather { point_b, .. } => point_b,
            GoalFields::Explore { .. } => [0.0; 3],
            _ => return Ok(()),
        };
        if let GoalFields::Explore { tile, .. } = goal.fields {
            self.tile_centre((tile[0], tile[1]), &mut point);
        }
        for (axis, value) in ["x", "y", "z"].iter().zip(point) {
            writeln!(out, "{PREFIX}  Goal Location ({axis}): {:6.6}", f64::from(value))?;
        }
        assert!(point.iter().all(|v| v.is_finite()), "a place");
        assert!(goal.kind != 0, "a goal of a type");
        Ok(())
    }

    /// The unit's own state: its physics, animation, production, collision and flight.
    fn dump_motion(&self, index: u32, record: &ComplexUnit<'_>, out: &mut dyn Write) -> Result {
        let unit = &self.units()[crate::map::index(index)];
        let words = &record.words_210;
        let word = |at: usize| signed(words[at]);
        let count = |count: u32| i32::try_from(count).unwrap_or(i32::MAX);
        small(out, "CurrentPhysicsAction: ", word(ComplexUnit::PHYSICS_AT))?;
        small(out, "CurrentPhysicsOrder:  ", word(ComplexUnit::BANK_AT))?;
        small(out, "Queued for delete:  ", i32::from(unit.deleted || self.queued_dead(unit)))?;
        number(out, "Ammunition:         ", word(ComplexUnit::AMMUNITION_AT))?;
        number(out, "Animation:          ", word(ComplexUnit::ANIMATION_AT))?;
        let turning = record.orientations[0];
        float(out, "Yaw Velocity:       ", turning[0])?;
        float(out, "Pitch Velocity:     ", turning[1])?;
        float(out, "Roll Velocity:      ", turning[2])?;
        number(out, "Blg Queue Count:    ", count(record.production.count()))?;
        number(out, "Cit Build Que Size: ", count(record.list_2.count()))?;
        small(out, "Clearance granted:  ", i32::from(record.state.flags[6]))?;
        float(out, "Coll Resolut Cnt:   ", f32::from_bits(words[ComplexUnit::SLIDING_AT]))?;
        number(out, "Collision State:    ", i32::from(record.state.half_330))?;
        number(out, "Collision Tile (x): ", record.signed[0])?;
        number(out, "Collision Tile (y): ", record.signed[1])?;
        number(out, "Crew Hit Points:    ", word(ComplexUnit::WORD_278_AT))?;
        number(out, "Current Frame:      ", signed(record.frame))?;
        number(out, "Flight Time:        ", signed(unit.flight_milliseconds))?;
        for (axis, value) in ["X", "Y", "Z"].iter().zip(record.position) {
            writeln!(out, "{PREFIX}  ProjectileStart {axis}:  {:6.6}", f64::from(value))?;
        }
        number(out, "Rotting Away Time:  ", word(ComplexUnit::ROT_AT))?;
        float(out, "Velocity:           ", f32::from_bits(words[ComplexUnit::SPEED_AT]))?;
        assert_eq!(record.frame, u32::from(unit.frame), "the unit's own record");
        assert_eq!(words[ComplexUnit::SPEED_AT], unit.speed.to_bits(), "its speed");
        Ok(())
    }

    /// The values of the unit's class (`+0x2c`, as the tables have them) and of its stats
    /// (`+0x34`, as its player's techs have raised them), and the altitude it cruises at.
    fn dump_class(&self, index: u32, record: &ComplexUnit<'_>, out: &mut dyn Write) -> Result {
        let unit = &self.units()[crate::map::index(index)];
        let class = &self.rules.classes[usize::from(unit.class)];
        let stats = self.kind(unit.owner, unit.class);
        number(out, "Ammunition:         ", signed(class.ammunition))?;
        number(out, "Ammo Type:          ", class.ammo_type)?;
        float(out, "Base Accel:         ", class.acceleration)?;
        float(out, "Ang Accel:\t\t\t", stats.angular_acceleration)?;
        float(out, "Base Area Effect:   ", class.area_effect)?;
        number(out, "Base Attack         ", whole(class.attack))?;
        small(out, "Base Build On Elev: ", i32::from(class.build_on_elevation))?;
        small(out, "Base Convert Blg:   ", i32::from(class.converts_buildings))?;
        small(out, "Base Conver Priest: ", i32::from(class.converts_priests))?;
        number(out, "Base Carry Ammt:    ", whole(class.carry_capacity))?;
        number(out, "Base Flight Time:   ", signed(class.flight_milliseconds))?;
        number(out, "Base Healing Pts:   ", signed(class.healing_points))?;
        number(out, "Base Hit Points:    ", signed(class.hit_points))?;
        float(out, "LOS:\t\t\t\t", stats.line_of_sight)?;
        float(out, "Max Ang Vel:\t\t", stats.maximum_angular_velocity)?;
        float(out, "Max Vel:\t\t\t", stats.maximum_velocity)?;
        float(out, "Base Range:         ", class.range)?;
        number(out, "Base Reload Time:   ", signed(class.reload_milliseconds))?;
        number(out, "Base Repair Rate:   ", whole(class.repair_rate))?;
        float(out, "Base Turret MaxAV:  ", class.turret_speed)?;
        number(out, "Base Work Rate:     ", whole(class.work_rate))?;
        let altitude = f32::from_bits(record.words_210[ComplexUnit::ALTITUDE_AT]);
        float(out, "Cruise Altitude:    ", altitude)?;
        float(out, "Inner Coll Sphere:  ", class.inner_collision_sphere)?;
        float(out, "Min Range:          ", class.minimum_range)?;
        number(out, "Missle Delay Time:  ", class.missile_boost_milliseconds)?;
        float(out, "Outer Coll Sphere:  ", class.outer_collision_sphere)?;
        small(out, "Shoots High:        ", i32::from(class.ignores_line_of_fire))?;
        assert_eq!(class.unit_class, stats.unit_class, "stats of the class");
        assert!(altitude.is_finite(), "an altitude");
        Ok(())
    }
}

/// A goal's own lines (its slot 5).
fn dump_goal(goal: &Goal<'_>, out: &mut dyn Write) -> Result {
    assert_eq!(goal.kind, goal.fields.kind(), "the type's own fields");
    match &goal.fields {
        GoalFields::Location { point, flag, float, flags } => {
            let name = "EEUGLocation -";
            let [x, y, z] = point.map(f64::from);
            writeln!(out, "{PREFIX}  {name} Location is ({x:6.6}, {y:6.6}, {z:6.6})")?;
            writeln!(out, "{PREFIX}  {name} Yaw is {:6.6}", f64::from(*float))?;
            writeln!(out, "{PREFIX}  {name} Forced Move Flag is {flag}")?;
            writeln!(out, "{PREFIX}  {name} Should Face Flag is {}", flags[0])?;
            writeln!(out, "{PREFIX}  {name} Is Auto Waypoint Flag is {}", flags[1])?;
            writeln!(out, "{PREFIX}  {name} Use Group Movement Flag is {}", flags[2])
        }
        GoalFields::AttackUnit { target, tile, .. } => {
            let name = "EEUGAttackUnit::DumpOOSInformation - The";
            writeln!(out, "{name} target unit #{target:08x}")?;
            writeln!(out, "{name} last known target X,Y({}, {})", tile[0], tile[1])
        }
        GoalFields::AttackGround { point } => {
            let [x, y, z] = point.map(f64::from);
            writeln!(out, "{PREFIX}  Attack Ground Location({x:6.6}, {y:6.6}, {z:6.6})")
        }
        GoalFields::BuildRepair { target, flags, word, flag } => {
            let name = "EEUGBuildRepair";
            writeln!(out, "{PREFIX}  {name} Target Unit ID #{target:08x}")?;
            writeln!(out, "{PREFIX}  {name} Amount added to First Tick {word}")?;
            write!(out, "{PREFIX}  {name} Construction Worker Count Incremented Flag Value")?;
            writeln!(out, " {}", flags[0])?;
            writeln!(out, "{PREFIX}  {name} First Tick Adjustment Made Flag Value {}", flags[1])?;
            writeln!(out, "{PREFIX}  {name} Is Repair Flag Value {flag}")
        }
        GoalFields::Gather { target, site, flag_a, point_a, flag_b, point_b } => {
            let name = "EEUGGather -";
            for (label, point) in [("Waiting Area", point_a), ("Actual Destination", point_b)] {
                for (axis, value) in ["X", "Y", "Z"].iter().zip(point) {
                    writeln!(out, "{PREFIX}  {name} {label} {axis}: {:6.6}", f64::from(*value))?;
                }
            }
            writeln!(out, "{PREFIX}  {name} Resource Target ID: #{target:08x}")?;
            writeln!(out, "{PREFIX}  {name} Storage Target ID: #{site:08x}")?;
            writeln!(out, "{PREFIX}  {name} Gathering Flag {flag_a}")?;
            writeln!(out, "{PREFIX}  {name} Waiting Flag {flag_b}")
        }
        GoalFields::LoadTransport { container } => dump_container(container, out),
        GoalFields::LoadGarrison { container, words, flag } => {
            let name = "EEUGLoadGarrison -";
            dump_container(container, out)?;
            writeln!(out, "{PREFIX}  {name} Garrison upgrade is {}", words[1])?;
            writeln!(out, "{PREFIX}  {name} Garrison Cost is {}", words[0])?;
            writeln!(out, "{PREFIX}  {name} Is Valid is {flag}")
        }
        GoalFields::UnloadTransport { transport, tile, tiles } => {
            let name = "EEUGUnloadTransport -";
            writeln!(out, "{PREFIX}  {name} Transport ID #{transport:08x}")?;
            let [shore, water] = *tiles;
            let labels = [("Transport Destination", water), ("First Cargo Tile", shore)];
            for (label, [x, y]) in labels.into_iter().chain([("Unload Tile", *tile)]) {
                writeln!(out, "{PREFIX}  {name} {label} ({x}, {y})")?;
            }
            Ok(())
        }
        GoalFields::Patrol { second, flag, .. } => {
            let name = "EEUGPatrol -";
            writeln!(out, "{PREFIX}  {name} Current Patrol Point #{second:08x}")?;
            writeln!(out, "{PREFIX}  {name} Going Forward Flag is {flag}")
        }
        GoalFields::Explore { points, tile, flags, word } => {
            let name = "EEUGExplore";
            writeln!(out, "{PREFIX}  {name} Bad Tile Array Size {}", points.count())?;
            writeln!(out, "{PREFIX}  {name} Tile Location X: {}", tile[0])?;
            writeln!(out, "{PREFIX}  {name} Tile Location Y: {}", tile[1])?;
            writeln!(out, "{PREFIX}  {name} Search Radius {word}")?;
            writeln!(out, "{PREFIX}  {name} No UnExplored Areas flag {}", flags[0])?;
            writeln!(out, "{PREFIX}  {name} No NonVisible Areas flag {}", flags[1])
        }
        GoalFields::CastCalamity { unit, object, words } => {
            let name = "EEUGCastCalamity";
            writeln!(out, "{PREFIX}  {name} Source Unit ID #{unit:08x}")?;
            writeln!(out, "{PREFIX}  {name} Target Unit ID #{object:08x}")?;
            writeln!(out, "{PREFIX}  {name} Tile X: {}", words[0])?;
            writeln!(out, "{PREFIX}  {name} Tile Y: {}", words[1])?;
            writeln!(out, "{PREFIX}  {name} Calamity Type: {}", words[2])
        }
        GoalFields::HealUnit { target, .. } => {
            let name = "EEUGHealUnit -";
            let (id, elapsed) = target.unwrap_or((u32::MAX, 0));
            writeln!(out, "{PREFIX}  {name} Healee unit id is #{id:08x}")?;
            writeln!(out, "{PREFIX}  {name} Elasped Time in Milliseconds {elapsed}")
        }
    }
}

/// The lines a load into a transport and a garrison share (`EEUGLoadContainer` 0061342e).
fn dump_container(goal: &ContainerGoal<'_>, out: &mut dyn Write) -> Result {
    let name = "EEUGLoadContainer -";
    for (axis, value) in ["X", "Y", "Z"].iter().zip(goal.point) {
        writeln!(out, "{PREFIX}  {name} Actual Destination {axis}: {:6.6}", f64::from(value))?;
    }
    let size = goal.passengers.count();
    writeln!(out, "{PREFIX}  {name} Loadable Unit List Size is {size}")?;
    writeln!(out, "{PREFIX}  {name} Container Unit ID is #{:08x}", goal.container)?;
    for (who, tile) in ["Container", "Loadable Unit"].iter().zip(goal.tiles) {
        writeln!(out, "{PREFIX}  {name} {who} Rendevous Tile X is {}", tile[0])?;
        writeln!(out, "{PREFIX}  {name} {who} Rendevous Tile Y is {}", tile[1])?;
    }
    assert!(goal.float >= 0.0, "a squared distance");
    let reach = f64::from(goal.float);
    writeln!(out, "{PREFIX}  {name} Minimum Loading Distance Squared is {reach:6.6}")
}

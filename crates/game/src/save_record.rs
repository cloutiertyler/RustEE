//! A complex unit's record written from the world (`EEComplexUnit::Save` 005e6c29,
//! `notes/saved-games-format.md` 4 and 5), over the one the file it was loaded from holds: the
//! inverse of `crate::restore` and `crate::restore_state`, so that a game saved in the
//! original's format goes on where it stopped when it is loaded again.
//!
//! What the port does not keep (a model's colour, the creation times of goals, an explorer's
//! list of places) stays as the file had it, or blank in a goal made since. A goal the format
//! has no words for in the port's form (a patrol on a group the file does not list) is left out.

use crate::behavior::casts::NO_TARGET;
use crate::behavior::{Goal, Mode, Point, Target};
use crate::goal_queues::Spot;

use crate::goal_queues::QUEUED_MAX;
use crate::rally::Rally;
use crate::restore_goals::Groups;
use crate::transport::OCCUPANTS_MAX;
use crate::units::{Item, Unit};
use crate::world::World;
use scenario::Error;
use scenario::persist::{Field, List, measure};
use scenario::players_fields::{self as fields, ComplexUnit, ContainerGoal, GoalFields, GoalQueue};

/// The goals a unit's queue 0 holds at most: the head, its auto waypoints, what they lead to and
/// those that wait. The file's own count is a whole word (`LoadGoalQueues_005f5bad`).
const GOALS_MAX: usize = 2 + crate::far_waypoints::WAYPOINTS_MAX + QUEUED_MAX;
/// Room enough for the lists of any one record. The caller lends it, since it is far too much for
/// a stack: nearly every record needs a few hundred bytes of it.
pub(crate) const ROOM_BYTES: usize = 3 << 21;
// The goals are the most, under 90 bytes each; a container's set is written into its goal, the
// goal into its queue and the queue into the record.
const _: () = assert!(GOALS_MAX * 90 * 2 + crate::load_sets::SET_MAX * 4 * 3 < ROOM_BYTES);
/// The word `+0x25c` holds with nothing in production (`SetCurrentProduction` 005f077c).
const NOTHING: u32 = 100_000;
/// Sites one citizen's build queue holds at most, the pool's included.
const SITES_MAX: usize = crate::behavior::BUILD_QUEUE_MAX + crate::build_spill::BUILD_SPILL_MAX;
/// The mark of no contact (`+0x214`).
const NO_CONTACT: f32 = -10_000.0;

/// Goal ids set aside for one record, more than its queues hold.
const RECORD_GOALS_MAX: u32 = 1 << 15;
const _: () = assert!(GOALS_MAX < 1 << 15, "queue 0 has its ids");

/// The id (`+0x14`) of goal `at` of the record `place`th in the world: the units by their index,
/// then the projectiles. The original numbers goals from a counter of the whole process
/// (`DAT_009424d8`, raised by the constructor 006283ab), which no world holds; what a file needs
/// is an id no other goal has, below the counter it restores **[port]**.
pub(crate) fn goal_id(place: u32, at: u32) -> u32 {
    assert!(at < RECORD_GOALS_MAX, "within the record's ids");
    assert!(place < u32::MAX / RECORD_GOALS_MAX, "a bounded world");
    1 + place * RECORD_GOALS_MAX + at
}

/// Memory the lists of one record are written into, piece by piece, and the id its next goal
/// takes.
struct Pieces<'a> {
    rest: &'a mut [u8],
    place: u32,
    goals: u32,
}

impl<'a> Pieces<'a> {
    /// `elements` as a list in the next piece.
    fn list<T: Field<'a>, const SIGNED: bool>(
        &mut self,
        elements: &[T],
    ) -> Result<List<'a, T, SIGNED>, Error> {
        let mut bytes = 0usize;
        for element in elements {
            bytes += crate::map::index(measure(element)?);
        }
        let rest = core::mem::take(&mut self.rest);
        if bytes > rest.len() {
            return Err(Error::OutputSmall);
        }
        let (piece, rest) = rest.split_at_mut(bytes);
        self.rest = rest;
        let list = List::encode(elements, piece)?;
        assert_eq!(list.count() as usize, elements.len(), "every element");
        Ok(list)
    }

    /// The goals `visit` hands over as a queue's list in the next piece, each with the next id,
    /// the last with the stamp `made` of when the queue last took one. They are written as they
    /// come, never held together: a long queue's are megabytes. So `visit` runs twice, first to
    /// count them, and must hand over the same both times.
    fn goals(&mut self, made: Option<u32>, visit: &mut Visit<'_, 'a>) -> Result<Goals<'a>, Error> {
        let mut count = 0u32;
        visit(&mut |_| count += 1);
        if count > RECORD_GOALS_MAX - self.goals {
            return Err(Error::TooLarge);
        }
        let (place, first, mut at) = (self.place, self.goals, 0u32);
        let rest = core::mem::take(&mut self.rest);
        let (list, rest) = List::filled(rest, &mut |write| {
            visit(&mut |mut goal: fields::Goal<'a>| {
                assert!(at < count, "as many as were counted");
                goal.base.id = goal_id(place, first + at);
                at += 1;
                if let Some(made) = made.filter(|_| at == count) {
                    goal.base.word_10 = made;
                }
                write(goal);
            });
        })?;
        (self.rest, self.goals) = (rest, first + count);
        assert_eq!(list.count(), count, "every goal counted is written");
        assert!(self.goals <= RECORD_GOALS_MAX, "within the record's ids");
        Ok(list)
    }
}

/// A queue's goals as a record lists them.
type Goals<'a> = List<'a, fields::Goal<'a>>;
/// What hands a queue's goals over one at a time, in order.
type Visit<'v, 'a> = scenario::persist::Fill<'v, fields::Goal<'a>>;

/// A count as a ratio of its most, the plain quotient the original writes. Where it rounds below
/// the count the load (`conversion::loaded_ratio`) floors to one less, there as here: every
/// machine of a network game resumes from its own copy, so ours must lose the same point.
/// The division is the x87's, of whole numbers: a replaced seat's count (`conversion::holds`) is
/// past what an `f32` holds whole.
pub(crate) fn ratio(count: u32, most: u32) -> f32 {
    use crate::scalar::X87;
    let whole = |number: u32| X87::load_double(f64::from(number));
    let ratio = if most == 0 { 0.0 } else { (whole(count) / whole(most)).store() };
    assert!(ratio.is_finite() && ratio >= 0.0, "a share");
    assert!(count > 0 || ratio == 0.0, "none of it");
    ratio
}

/// `unit`'s hit points over its class's maximum `full`, the signed word's share (`EEUnit::Save`
/// 00616eec): below 0 for a building its builders left so ([`Unit::spent`]).
pub(crate) fn signed_ratio(unit: &Unit, full: u32) -> f32 {
    let share = if unit.sunk > 0 { -ratio(unit.sunk, full) } else { ratio(unit.hit_points, full) };
    assert!(share >= 0.0 || unit.spent(), "below 0 only while it stands with none");
    assert!(share.is_finite(), "a share");
    share
}

/// `+0x21c`, which `SetSpeed` (0054a55b) sets with the speed: the speed, or the stats' floor
/// (`+0xbc`, the least of the maximum velocity and the acceleration) when the speed is at or
/// below it. `Reset` (005ecd26) starts it at the floor (`SetSpeed(0)`). The floor is set once,
/// from the class, as the stats are made (`FUN_00627942`), and no tech changes it after, so
/// `class` is the plain class: the user's saves hold 0.5 for every citizen whose speed techs
/// raised.
pub(crate) fn speed_floor(speed: f32, class: &crate::classes::Class) -> f32 {
    let floor = class.maximum_velocity.min(class.acceleration);
    let word = if speed <= floor { floor } else { speed };
    assert!(word >= speed || speed.is_nan(), "at least the speed");
    assert!(word >= floor || floor.is_nan(), "at least the floor");
    word
}

/// Whether a unit of `unit_class` flies: an airplane, an air animal or a helicopter.
fn flies(unit_class: i32) -> bool {
    let helicopter = crate::physics::model(unit_class) == crate::physics::Model::Helicopter;
    let flies = crate::physics::airborne(unit_class) || helicopter;
    assert!(!flies || unit_class != crate::units::CITIZEN_CLASS, "a citizen walks");
    assert!(!flies || !crate::swimming::swims(unit_class), "the air or the sea");
    flies
}

/// The id a record names a unit by, -1 for none.
fn named(id: Option<u32>) -> u32 {
    let word = id.unwrap_or(u32::MAX);
    assert!(id.is_none() || word != u32::MAX, "an id");
    assert!(id.is_some() || word == u32::MAX, "the mark of none");
    word
}

/// A goal's point on tile `(x, y)`: its own, or the tile's centre on the ground.
fn exact((x, y): (u16, u16), point: Point) -> [f32; 3] {
    let at = match point {
        Point::Centre => [f32::from(x) + 0.5, f32::from(y) + 0.5, 0.0],
        Point::Exact { x, y, z } => [x, y, z].map(f32::from_bits),
    };
    assert!(at[0].is_finite() && at[1].is_finite(), "a point of the map");
    assert!(at[2].is_finite(), "a height");
    at
}

/// Turns `matrix`'s axes about the map's vertical by the hair that makes them read `heading`
/// back ([`crate::original::facing`]): the tables' sine and cosine are off by up to a step, so a
/// turn by what is missing, a few times over, gets there. Axes that never do stay as near.
pub(crate) fn turn_to_read(matrix: &mut [f32; 16], heading: f32) {
    assert!(heading.is_finite(), "a heading");
    for _ in 0..8 {
        let Some(back) = crate::original::facing(matrix) else { return };
        let missing = crate::motion::wrap(heading - back);
        if back.to_bits() == heading.to_bits() || missing == 0.0 {
            return;
        }
        for column in 0..3 {
            let (x, y) = (matrix[column], matrix[column + 4]);
            (matrix[column], matrix[column + 4]) = (x - missing * y, y + missing * x);
        }
    }
    assert!(matrix[1].is_finite() && matrix[5].is_finite(), "axes");
}

impl World<'_> {
    /// Hands `emit` unit `index`'s record over `entry`, the one the file holds; `groups` are its
    /// owner's patrol groups there. The entry's simple part (tile, hit points, resource) is the
    /// caller's. The record's lists are written into `room`: [`ROOM_BYTES`] hold any, and
    /// `Error::OutputSmall` says that less was too little.
    pub(crate) fn save_record(
        &self,
        index: u32,
        entry: &fields::Unit<'_>,
        (groups, room): (&Groups<'_>, &mut [u8]),
        emit: &mut scenario::rewrite::Emit<'_>,
    ) -> Result<(), Error> {
        let unit = &self.units()[crate::map::index(index)];
        assert_eq!(unit.id, entry.rts.unit_id, "the entry's unit");
        let Some(file) = entry.complex_unit else { return Ok(()) };
        let mut pieces = Pieces { rest: room, place: index, goals: 0 };
        let mut record = file;
        self.save_words(unit, &mut record);
        self.save_pose(unit, &mut record);
        self.save_flags(unit, &mut record);
        self.save_member(unit.id, &mut record);
        self.save_lists(unit, &mut record, &mut pieces)?;
        // A passenger keeps its goals aboard (`World::take_off_map`), an airport's airplane too:
        // one ordered out while it heals inside waits there with its order, and a file without it
        // would leave it in. The original writes every unit's queues, on the map or off it. The
        // garrisoned for good have none.
        let aboard = matches!(unit.ferry, crate::transport::Ferry::Carried { .. });
        if unit.alive && unit.action != 0 && (!unit.held || aboard) {
            self.save_goal_queues(unit, (&mut record, groups), &mut pieces)?;
        }
        self.save_aboard(index, &mut record, &mut pieces)?;
        let mut rts = entry.rts;
        rts.flag_28 = u8::from(self.queued_dead(unit));
        emit(&fields::Unit { complex_unit: Some(record), rts, ..*entry })?;
        assert!(self.farm_body_scale(unit).is_some() || record.scale == unit.scale, "its own");
        assert_eq!(record.goal_queues.count(), file.goal_queues.count(), "its class's queues");
        Ok(())
    }

    /// The reference `+0x1e0` as a record takes it: none once its unit has no entry in the file.
    /// A unit or a projectile whose reference the file lacks dies as the game loads
    /// (`original::load`), and the original lets the reference go when that unit dies.
    pub(crate) fn reference_written(&self, reference: u32) -> u32 {
        let flying = || self.projectile_ids().any(|id| id == reference);
        let kept = match self.unit(reference) {
            Some(unit) => !self.leaves_no_entry(unit) && !self.queued_dead(unit),
            None => !scenario::players::Links::refers(reference) || flying(),
        };
        let written = if kept { reference } else { u32::MAX };
        assert!(written == reference || written == u32::MAX, "itself or none");
        assert!(kept || scenario::players::Links::refers(reference), "one lost was a unit's");
        written
    }

    /// Step 5's words (`+0x210` on) and the numbers among steps 6 and 7.
    fn save_words(&self, unit: &Unit, record: &mut ComplexUnit<'_>) {
        let class = *self.kind(unit.owner, unit.class);
        let signed = |value: i32| u32::from_ne_bytes(value.to_ne_bytes());
        let mut words = record.words_210;
        let held = unit.attitude;
        // Only a flier's and a sea animal's models write their orientation (`+0x188`) and its
        // rate (`+0x17c`) as well as the transformation (`World::restore_heading`).
        if flies(class.unit_class) || crate::swimming::swims(class.unit_class) {
            record.orientations[0][1] = held.pitch_rate;
            record.orientations[1][1] = held.pitch;
        } else if crate::sinking::shown(unit, &class).is_some() {
            // A sinking hull's rate goes on from here (0054f6c8).
            record.orientations[0][1] = held.pitch_rate;
        }
        if crate::sinking::shown(unit, &class).is_some() || crate::death::tips(unit, &class) {
            // The tilt is read back from the transformation, but the port's own load may need the
            // angle that made it **[port]**.
            let forward = crate::scalar::sin(held.pitch);
            if crate::scalar::sin(crate::sinking::pitch_read(forward)) != forward {
                record.orientations[1][1] = held.pitch;
            }
        }
        if crate::physics::airborne(class.unit_class)
            || crate::physics::model(class.unit_class) != crate::physics::Model::Land
        {
            words[ComplexUnit::ALTITUDE_AT] = held.altitude.to_bits();
        }
        words[ComplexUnit::BOB_AT] = held.bob_phase.to_bits();
        if let Some((roll, rate)) = crate::airplane_crash::roll_words(self, unit) {
            // The crash rolls by the same word, from its own rate (0054b540).
            words[ComplexUnit::BOB_AT] = roll.to_bits();
            record.orientations[0][2] = rate;
        }
        words[ComplexUnit::SPEED_AT] = unit.speed.to_bits();
        let base = &self.rules.classes[usize::from(unit.class)];
        words[ComplexUnit::SPEED_FLOOR_AT] = speed_floor(unit.speed, base).to_bits();
        let graphic = crate::animation::GRAPHIC_INDEX[usize::from(unit.animation)];
        (words[ComplexUnit::ANIMATION_AT], words[ComplexUnit::CARRIED_AT]) =
            (u32::from(graphic), unit.frame_milliseconds);
        // The Dying entry leaves every class action 2 (`PlayDeathEffects_00620122`): a ship sinks
        // by it and a land unit stands still (0054ddff); `Physics::Crash` is the fliers' alone.
        // A building left in WaitForGarrisonCost as it died keeps it (`crate::death::lies_in`).
        let dying = !unit.alive
            && (unit.action == crate::death::DYING
                || unit.corpse > 0 && crate::death::sinks_on(unit));
        // One that waits so after its sinking had ended stands (`crate::death::sinks_on`).
        let still = !dying && !unit.alive && crate::death::collapses_in(unit.action);
        let physics = match (dying, still) {
            (true, _) => crate::behavior::Physics::Crash,
            (false, true) => crate::behavior::Physics::Stand,
            (false, false) => unit.physics,
        };
        // Dead's entry holds it still as it queues it for delete (0061b343).
        let physics = if self.queued_dead(unit) { crate::behavior::Physics::Hold } else { physics };
        words[ComplexUnit::PHYSICS_AT] = u32::from(physics.code());
        // The order a flier steers by (`+0x268`); another unit's word is the file's.
        if crate::physics::airborne(class.unit_class) {
            words[ComplexUnit::BANK_AT] = crate::restore_state::bank_word(unit.bank);
        }
        // An airport the file already holds, too: one saved before 2026-12-22 holds 0.
        if unit.class == crate::runway_ground::AIRPORT
            || unit.class == crate::runway_pieces::RUNWAY_PIECE
        {
            words[ComplexUnit::RUNWAY_AT] = self.saved_runway(unit);
        }
        words[ComplexUnit::EXIT_ANGLE_AT] = unit.exit_angle.to_bits();
        // A body's update sees its hit points, now none, while the port leaves what it saw as it
        // was at the death.
        let seen = if unit.alive { unit.seen_hit_points } else { 0 };
        words[ComplexUnit::SEEN_AT] = ratio(seen, class.hit_points).to_bits();
        words[ComplexUnit::LAUNCH_AT] = named(unit.launch);
        if class.flight_milliseconds > 0 {
            words[ComplexUnit::FLIGHT_AT] =
                ratio(unit.flight_milliseconds, class.flight_milliseconds).to_bits();
        }
        words[ComplexUnit::RELOAD_AT] = signed(unit.reload_milliseconds);
        words[ComplexUnit::ROT_AT] = signed(unit.rot);
        (words[ComplexUnit::SCAN_AT], words[ComplexUnit::ACTION_TIMER_AT]) =
            (signed(unit.scan_milliseconds), signed(unit.timer_milliseconds));
        if class.hit_point_regeneration > 0 || crate::units::heals_occupants(&class) {
            words[ComplexUnit::REGENERATION_AT] = signed(unit.regeneration_milliseconds);
        }
        words[ComplexUnit::HEAL_SEARCH_AT] = unit.heal_search.to_bits();
        (words[ComplexUnit::SLIDING_AT], words[ComplexUnit::AMMUNITION_AT]) =
            (unit.blocked_ms.to_bits(), unit.ammunition);
        words[ComplexUnit::MOUNT_AT] = u32::from(unit.weapon_mount);
        record.words_210 = words;
        record.attacker.float = ratio(unit.garrison, class.garrison_capacity);
        record.attacker.word_1dc = if unit.alive { named(unit.attacker) } else { u32::MAX };
        record.attacker.word_1e0 = self.reference_written(record.attacker.word_1e0);
        record.motion.float_b = ratio(unit.mana, class.mana_maximum);
        record.motion.word_b = unit.mana_milliseconds;
        let sliding = record.words_210[ComplexUnit::SLIDING_AT];
        assert_eq!(sliding, unit.blocked_ms.to_bits(), "the words written");
        assert!(record.motion.float_b.is_finite(), "a ratio");
    }

    /// A unit's pose and words as its record takes them, for the loaders' tests.
    #[cfg(test)]
    pub(crate) fn save_pose_for_test(&self, unit: &Unit, record: &mut ComplexUnit<'_>) {
        self.save_words(unit, record);
        self.save_pose(unit, record);
        assert_eq!(record.word_1dc_before, u32::from(unit.action), "its action");
    }

    /// Step 3: the action, the frame, the scale, the heading and its rate, and the
    /// transformation ([`World::placement`]), turned only when the unit has turned from the
    /// file's, or holds a tilt the file's has not.
    fn save_pose(&self, unit: &Unit, record: &mut ComplexUnit<'_>) {
        if unit.action != 0 {
            record.word_1dc_before = u32::from(unit.action);
        }
        // A Farm's is what its effect's last update set (`SetModel` 005f010d).
        let scale = self.farm_body_scale(unit).unwrap_or(unit.scale);
        (record.frame, record.scale) = (u32::from(unit.frame), scale);
        record.high = u8::from(unit.high);
        record.orientations[0][0] = unit.yaw_rate;
        let kind = self.class_of(unit).unit_class;
        let own = flies(kind) || crate::swimming::swims(kind);
        let matrix = &mut record.transformation;
        // Compared as numbers: a unit never turned keeps the identity it was made with, whose
        // facing reads back as −0 for a yaw of +0, and whose zeros are +0 where turning to 0
        // would make them −0 (neoee-30's Town Centers at tick 40).
        let shown = unit.kept_yaw.filter(|_| self.reads_back(unit)).unwrap_or(unit.yaw);
        let turned = crate::original::facing(matrix) != Some(shown);
        let bobs = crate::physics::model(kind) == crate::physics::Model::Naval;
        // A unit that leans changes its tilt without turning, so its axes are compared whole.
        let leans = crate::models::leans(self.class_of(unit)) != (false, false);
        let rows = self.placement(unit);
        let tilted = leans && !unit.held && !crate::models::same_axes(&rows, matrix);
        let held = unit.held && unit.held_tilt.is_some();
        // Several axes read back as one heading (`World::restore_axes`): a unit that has since
        // turned to just that heading holds its own, not the file's, and NeoEE writes what it
        // holds. One that stands by the file's axes (`crate::file_axes`) has them in `rows`. A
        // body's, where no yaw of the tables makes them, are still the file's.
        let apart = !turned && self.reads_back(unit) && unit.kept_yaw.is_none();
        let parted = apart
            && !crate::models::same_axes(&rows, matrix)
            && (unit.alive || self.yaw_of_axes(unit, matrix).is_some());
        if turned || own || bobs || tilted || held || parted {
            for at in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
                matrix[at] = rows[at];
            }
            // The heading a file's axes gave, which the tables' never read back.
            if let Some(heading) = unit.kept_yaw.filter(|_| self.reads_back(unit)) {
                turn_to_read(matrix, heading);
            }
        }
        // The heading a flier's or a sea animal's transformation was made from, unless they part
        // (`Unit::kept_yaw`). Any other's the original never writes: a walker's step reads its
        // heading back from the transformation, and through the tables that is seldom the yaw
        // that made it, so the port keeps that yaw there, where no walker's model reads, for its
        // own load to take back (`World::restore_heading`) **[port]**.
        let read_back = crate::original::facing(matrix).map(f32::to_bits);
        if own {
            record.orientations[1][0] = unit.kept_yaw.unwrap_or(unit.yaw);
        } else if !bobs && read_back != Some(unit.yaw.to_bits()) {
            record.orientations[1][0] = unit.yaw;
        }
        if !unit.held {
            (matrix[3], matrix[7], matrix[11]) = (unit.x, unit.y, unit.z);
        }
        if unit.airport.is_some() || kind == crate::air_dispatch::AIRPLANE {
            record.words_1cc[2] = named(unit.airport);
        }
        assert!(record.transformation.iter().all(|v| v.is_finite()), "a transformation");
        assert!(record.orientations[0][0].is_finite(), "a rate");
    }

    /// The builders `unit` counts (`+0x274`), which only the first part of a chain holds. A
    /// build goal that has counted itself never does again, so a site saved with none would go
    /// on at one hit point an action, its share divided by 0 (0060bf56).
    fn builders_held(&self, unit: &Unit) -> u32 {
        if !crate::units::is_building(self.class_of(unit)) {
            return 0;
        }
        let head = self.index_of(unit.id).is_some_and(|index| self.chain_head(index) == index);
        let count = if head { self.builders_counted(unit.id) } else { 0 };
        assert!(count == 0 || head, "a part leaves them to its gate");
        assert!(count == 0 || self.unit_count > 1, "its builders are other units");
        count
    }

    /// Steps 6 to 8 and 12 to 13: the flags, the counters and the references.
    fn save_flags(&self, unit: &Unit, record: &mut ComplexUnit<'_>) {
        let state = &mut record.state;
        (state.word_300, state.half_330) = (unit.conversion_start, u16::from(unit.order_code));
        state.flags[0] = u8::from(unit.frozen);
        state.flags[1] = u8::from(!unit.undeletable);
        // `+0x335`, whether it takes commands (005e6c29): no for an airplane landing or bombing,
        // for a unit a trigger froze (005af0bb), and for the dead, whose death clears it
        // (`PlayDeathEffects_00620122`).
        state.flags[2] = u8::from(unit.alive && !unit.deaf);
        state.flags[3] = u8::from(unit.animation_held);
        state.flags[4] = u8::from(unit.arrived);
        state.flags[6] = u8::from(unit.cleared);
        state.flags[7] = u8::from(!unit.foundation);
        (state.float_218, state.flag_33a) = (unit.opacity, u8::from(unit.hidden));
        state.word_1f8 = named(unit.place);
        record.attacker.flag = u8::from(!unit.unpaid);
        record.attacker.tail = self.builders_held(unit);
        record.appearance.floats = [unit.stood.0, unit.stood.1];
        record.appearance.flags[1] = u8::from(unit.locked);
        record.appearance.flag = u8::from(unit.computer_hold);
        record.motion.flags_a = [u8::from(unit.copied), u8::from(unit.startled)];
        record.appearance.float = unit.gate_open;
        // A gate's parts each keep the gate's orientation (`+0x270`, step 8's word), which its
        // build and `EEUCGate::virtual_8` 00601fc5 set on every part: the port reads it from its
        // posts' tiles.
        let gate = self.class_of(unit).unit_class == crate::behavior::gates::GATE_CLASS;
        if let Some(index) = self.index_of(unit.id).filter(|_| gate) {
            let head = self.chain_head(index);
            record.appearance.word = self.gate_orientation(head).map_or(0, u32::from);
        }
        assert!(record.appearance.word <= 4 || !gate, "one of the four orientations");
        let motion = &mut record.motion;
        motion.words_a[0] = unit.crowding;
        let waiting = self.path_goal(unit.id);
        motion.flag = u8::from(waiting.is_none());
        motion.point = waiting.map_or([0; 2], |(x, y)| [i32::from(x), i32::from(y)]);
        motion.signed = [i32::from(unit.heartened), i32::from(unit.shaken)];
        motion.flag_b = u8::from(unit.cloaked);
        // A contact held is its own point; one ended leaves the last.
        let (x, y) = unit.contact.unwrap_or(unit.contact_point);
        motion.point3 = [x, y, unit.contact_height];
        motion.float_c = if unit.contact.is_some() { unit.contact_yaw } else { NO_CONTACT };
        let own = self.rules.classes[usize::from(unit.class)].unit_behavior;
        motion.word_c = match (unit.stance, u32::try_from(own)) {
            (Some(stance), _) => u32::from(stance),
            (None, Ok(own)) => own,
            (None, Err(_)) => motion.word_c,
        };
        (motion.half, motion.word_d) = (unit.kills, named(unit.last_gathered));
        motion.flag_c = u8::from(crate::sight::waiting_to_begin(unit));
        record.words_13 = [u32::from(unit.lane), u32::from(unit.water_mode)];
        record.word_13 = unit.wonder_since;
        assert!(record.motion.flag == 1 || self.path_queued(unit.id), "a search waits");
        assert_eq!(record.motion.half, unit.kills, "the kills");
    }

    /// The lists: production, the sites to build, the path, the turrets, the marks and the
    /// calves.
    #[allow(clippy::large_stack_arrays, reason = "one record's lists, made as a game saves")]
    fn save_lists<'a>(
        &self,
        unit: &Unit,
        record: &mut ComplexUnit<'a>,
        pieces: &mut Pieces<'a>,
    ) -> Result<(), Error> {
        let mut ids = [0u32; crate::queues::QUEUE_MAX];
        let mut count = 0usize;
        for item in self.queue(unit) {
            if let Some(id) = self.tech_of_item(*item) {
                (ids[count], count) = (id, count + 1);
            }
        }
        let first = usize::from(unit.production_milliseconds > 0 && count > 0);
        let made = record.production.count() > 0
            || record.words_210[ComplexUnit::PRODUCTION_AT] != NOTHING;
        if !self.queue(unit).is_empty() || made {
            record.words_210[ComplexUnit::PRODUCTION_AT] =
                if first == 1 { ids[0] } else { NOTHING };
            record.words_210[ComplexUnit::PRODUCTION_TIMER_AT] =
                u32::try_from(unit.production_milliseconds).unwrap_or(0);
            record.production = pieces.list(&ids[first..count])?;
        }
        // The sites past the unit's own are in the world's pool (`crate::build_spill`). A site
        // out of the world (`+0x2b` clear) is neither counted nor written (`EEComplexUnit::Save`
        // 005e6c29): `ResolveReferences` (005e6024) looks each up and reads what it finds without
        // a test, so the original crashes at 005e62c4 on one that is gone.
        let own = unit.builds[..usize::from(unit.build_count)].iter().copied();
        let queued = own.chain(self.build_spill.listed(unit.id));
        let standing = queued.filter(|site| self.unit(*site).is_some_and(|s| !s.deleted));
        let mut sites = [0u32; SITES_MAX];
        let mut listed = 0usize;
        for (slot, site) in sites.iter_mut().zip(standing) {
            *slot = site;
            listed += 1;
        }
        record.list_2 = pieces.list(&sites[..listed])?;
        let empty = fields::Waypoint { point: [0.0; 3], floats: [0.0; 2] };
        let mut path = [empty; crate::paths::PATH_TILES];
        let mut length = 0usize;
        for at in usize::from(unit.waypoint_next)..usize::from(unit.waypoint_count) {
            let (x, y) = unit.waypoint_point(at);
            let before = if at == 0 { unit.waypoint_base } else { unit.waypoint_lengths[at - 1] };
            path[length] = fields::Waypoint {
                point: [x, y, unit.waypoint_heights[at]],
                floats: [unit.waypoint_lengths[at], before],
            };
            length += 1;
        }
        // Those past the unit's own (`crate::unit_paths`), each after the one before it.
        for waypoint in self.path_beyond(unit) {
            let before = if length == 0 { 0.0 } else { path[length - 1].floats[0] };
            path[length] =
                fields::Waypoint { point: waypoint.point, floats: [waypoint.length, before] };
            length += 1;
        }
        record.waypoints = pieces.list(&path[..length])?;
        let turrets = self.turrets_of(unit).len();
        if turrets > 0 && record.floats.count() as usize >= turrets {
            record.floats = pieces.list(&unit.turret_angles[..turrets])?;
        }
        record.list_13 = pieces.list(&unit.marks)?;
        if self.herd_animal(unit).is_some() {
            let (calves, kept) = self.calves_listed(unit.id);
            record.list_11 = pieces.list(&calves[..kept])?;
        }
        assert!(length <= crate::paths::PATH_TILES, "a path that fits");
        assert!(first <= count, "an item in production is in the queue");
        Ok(())
    }

    /// Who holds the unit (`+0x1d8`), and whom it holds (`+0x6c`) in the order they boarded,
    /// with the room they leave (`+0x2a4`): a passenger its holder does not list is killed as
    /// the game loads (`crate::carried_load`). A unit held with no link (garrisoned for good)
    /// keeps the holder the file names.
    fn save_aboard<'a>(
        &self,
        index: u32,
        record: &mut ComplexUnit<'a>,
        pieces: &mut Pieces<'a>,
    ) -> Result<(), Error> {
        use crate::transport::Ferry;
        let unit = &self.units()[crate::map::index(index)];
        if let Ferry::Carried { transport } = unit.ferry {
            record.holder = transport;
        } else if !unit.held && scenario::players::Links::names(record.holder) {
            record.holder = u32::MAX;
        }
        let (carried, _) = self.aboard(unit.id);
        let holds = self.class_of(unit).transport_capacity >= 1;
        if !holds || (carried == 0 && record.occupants.count() == 0) {
            return Ok(());
        }
        let (aboard, count) = self.occupants(unit.id);
        let ids = aboard.map(|(_, at)| self.units()[crate::map::index(at)].id);
        record.occupants = pieces.list(&ids[..count])?;
        record.words_210[ComplexUnit::ROOM_AT] = self.room(index);
        assert_eq!(record.occupants.count() as usize, count, "each once");
        assert!(count <= OCCUPANTS_MAX, "a bounded hold");
        Ok(())
    }

    /// Step 9's queues: the unit's goals in queue 0, then a building's rally goals, an airport's
    /// commands or what an airplane took from them, with its timer; any other queue is the
    /// file's.
    fn save_goal_queues<'a>(
        &self,
        unit: &Unit,
        (record, groups): (&mut ComplexUnit<'a>, &Groups<'_>),
        pieces: &mut Pieces<'a>,
    ) -> Result<(), Error> {
        let mut queues = [GoalQueue::blank(); scenario::fresh::QUEUES_MAX as usize];
        let mut count = 0usize;
        for (slot, queue) in queues.iter_mut().zip(record.goal_queues.iter()) {
            *slot = queue;
            count += 1;
        }
        if count == 0 {
            return Ok(());
        }
        queues[0].goals = self.first_queue(unit, groups, pieces)?;
        let still = self.kind(unit.owner, unit.class).maximum_velocity <= 0.0;
        let class = self.class_of(unit);
        if class.airport {
            for ((number, queue), head) in (1..).zip(&mut queues[1..count]).zip(unit.sorties) {
                queue.goals = self.launch_list(unit, (number, &head), groups, pieces)?;
            }
        } else if class.unit_class == crate::air_dispatch::AIRPLANE && count > 1 {
            queues[1].goals = self.launch_list(unit, (1, &unit.queue_one), groups, pieces)?;
            queues[1].flag = u8::from(unit.queue_one_timer.is_some());
            if let Some((start, duration)) = unit.queue_one_timer {
                queues[1].words = [start, duration];
            }
        } else if still && count > 1 {
            queues[1].goals = pieces.goals(None, &mut |put| {
                let first = unit.rally.goals().iter();
                let first =
                    first.map(|rally| (self.rally_goal(*rally), self.rally_gather_at(*rally)));
                let behind = self.tail_goals(unit.id, 1).map(|goal| (goal, self.made_spot(&goal)));
                for (goal, spot) in first.chain(behind) {
                    // The goal is made with its second point on its first (0060f6a4).
                    let points = (spot, spot.map(|(x, y, _)| (x, y)));
                    if let Some(mut goal) = self.goal_record(unit, &goal, points, groups) {
                        garrison_point(&mut goal, spot);
                        put(goal);
                    }
                }
            })?;
        }
        record.goal_queues = pieces.list(&queues[..count])?;
        assert!(count <= queues.len(), "a class's queues");
        assert_eq!(record.goal_queues.count() as usize, count, "as many queues");
        Ok(())
    }

    /// Goal queue 0 as a list, each load goal in it with its passengers.
    fn first_queue<'a>(
        &self,
        unit: &Unit,
        groups: &Groups<'_>,
        pieces: &mut Pieces<'a>,
    ) -> Result<Goals<'a>, Error> {
        // The lists its load goals name, written before the goals that name them: the units a
        // container's own goal waits for, and the unit alone for a passenger's.
        let (mut own, mut other) = (false, false);
        // A garrison building's own goal may name the one it was made in place of (006142e8).
        let garrison = self.kind(unit.owner, unit.class).garrison_capacity > 0;
        self.queue_goals(unit, groups, &mut |goal| {
            if let Some(container) = loaded(&goal) {
                own |= container == unit.id || garrison;
                other |= !(container == unit.id || garrison);
            }
        });
        let awaited = if own { self.load_set_list(unit, pieces)? } else { List::EMPTY };
        let alone = if other { pieces.list(&[unit.id])? } else { List::EMPTY };
        // A passenger's clone lists it, unless it gave up (CannotReachContainer, 006137c0). The
        // others that the container waited for with it, whom nothing asks it about, are left out
        // **[port]**. The original boards nobody whose own list lacks it (00613666).
        let left = match unit.order_goal().target {
            Target::Board { container, own, .. } => own.left.then_some(container),
            _ => None,
        };
        let list = pieces.goals(Some(unit.goals_made[0]), &mut |put| {
            let mut gave_up = left;
            self.queue_goals(unit, groups, &mut |mut goal| {
                if let GoalFields::LoadTransport { container }
                | GoalFields::LoadGarrison { container, .. } = &mut goal.fields
                {
                    if container.container == unit.id || garrison {
                        container.passengers = awaited;
                    } else if gave_up == Some(container.container) {
                        gave_up = None;
                    } else {
                        container.passengers = alone;
                    }
                }
                put(goal);
            });
        })?;
        assert!(list.count() as usize <= GOALS_MAX, "a bounded queue");
        assert!(own || awaited.count() == 0, "only its own goal waits for them");
        assert_eq!(alone.count(), u32::from(other), "a passenger alone");
        Ok(list)
    }

    /// Whom container `unit`'s own load goal waits for (`EEUGLoadContainer::Save` 00613a5c), all
    /// of them. On its own, so that only a container's record takes the room for as many as there
    /// are units.
    #[inline(never)]
    #[allow(clippy::large_stack_arrays, reason = "one container's list, made as a game saves")]
    fn load_set_list<'a>(
        &self,
        unit: &Unit,
        pieces: &mut Pieces<'a>,
    ) -> Result<List<'a, u32>, Error> {
        let mut set = [0u32; crate::load_sets::SET_MAX];
        let awaited = self.load_set_ids(unit, &mut set);
        let list = pieces.list(&set[..awaited])?;
        assert_eq!(list.count() as usize, awaited, "every unit waited for");
        assert!(awaited <= self.units().len(), "units of the world");
        Ok(list)
    }

    /// Goal queue `number` of an airport or an airplane: its `head`, then the goals that wait
    /// behind it (`crate::queue_tails`). None is begun, so a gather among them has its points
    /// where it was made and neither flag set, as in a building's rally (0060f6a4).
    fn launch_list<'a>(
        &self,
        unit: &Unit,
        (number, head): (u8, &Goal),
        groups: &Groups<'_>,
        pieces: &mut Pieces<'a>,
    ) -> Result<Goals<'a>, Error> {
        assert!((1..=3).contains(&number), "a queue of commands");
        let made = unit.goals_made[usize::from(number)];
        let list = pieces.goals(Some(made), &mut |put| {
            for mut goal in core::iter::once(*head).chain(self.tail_goals(unit.id, number)) {
                if let Target::Gather { mode, .. } = &mut goal.target {
                    *mode = Mode::Storage;
                }
                let spot = self.made_spot(&goal);
                let points = (spot, spot.map(|(x, y, _)| (x, y)));
                if let Some(mut made) = self.goal_record(unit, &goal, points, groups) {
                    garrison_point(&mut made, None);
                    put(made);
                }
            }
        })?;
        assert!(list.count() <= RECORD_GOALS_MAX, "a bounded queue");
        Ok(list)
    }

    /// Hands `write` goal queue 0 as the original keeps it: the auto waypoints in the queue,
    /// before the goal they lead to or behind the attack they were routed for.
    fn queue_goals<'g>(
        &self,
        unit: &Unit,
        groups: &Groups<'_>,
        write: &mut dyn FnMut(fields::Goal<'g>),
    ) {
        let chain = &unit.chain;
        let mut used = 0usize;
        let mut put = |goal: Option<fields::Goal<'g>>| {
            if let Some(mut goal) = goal {
                assert!(goal.kind != 0, "a goal of a type");
                if used == 0 {
                    (goal.base.word_c, goal.base.flag_1c) =
                        (unit.goal_stamp, u8::from(unit.goal.player));
                }
                used += 1;
                write(goal);
            }
        };
        let routed = |mut made: fields::Goal<'g>, goal: &Goal| {
            made.base.flag_1d = u8::from(goal.routed());
            made
        };
        let walking = chain.head(&unit.goal).is_some();
        let front = self.goals_queued(unit).first().copied().unwrap_or_default();
        let behind = chain.waits_behind(&unit.goal, &front);
        if !walking && unit.goal.is_some() {
            let head = boarding(self, unit, unit.goal);
            let made = self.goal_record(unit, &head, (unit.spot, unit.approach), groups);
            put(made.map(|made| routed(made, &unit.goal)));
        }
        // The chain's waypoints, and the order they lead to, where the head or a waiting goal
        // (whose player flag the nearest keeps) is the first of them.
        let waypoints = |nearest: bool,
                         held: (Spot, Option<(f32, f32)>),
                         put: &mut dyn FnMut(Option<fields::Goal<'g>>)| {
            for at in 0..chain.waypoints() {
                let player = nearest && at == 0;
                let goal = Goal { target: self.waypoint_target(chain, at), player, attempts: 0 };
                put(self.goal_record(unit, &goal, (None, None), groups).map(auto));
            }
            if !chain.behind {
                let order = boarding(self, unit, chain.order);
                let order = self.goal_record(unit, &order, held, groups);
                let order = order.map(|made| routed(made, &chain.order));
                // The next waypoint of a run longer than the chain (`crate::laid_waypoints`).
                put(if chain.order.auto() { order.map(auto) } else { order });
            }
        };
        if walking || behind {
            waypoints(false, (unit.spot, unit.approach), &mut put);
        }
        // Each waypoint once, though another waiting goal has the same place.
        let mut written = walking || behind;
        let points = self.spots_queued(unit).iter().zip(self.standing_queued(unit));
        for (goal, (spot, standing)) in self.goals_queued(unit).iter().zip(points) {
            let waits = !written && chain.leads_from(goal);
            written |= waits;
            if waits && !chain.behind {
                // Its order's points lie beside it (`crate::goal_queues`).
                waypoints(goal.player, (*spot, *standing), &mut put);
            } else {
                let made = self.goal_record(unit, goal, (*spot, *standing), groups);
                let made = made.map(|made| routed(made, goal));
                put(if goal.auto() { made.map(auto) } else { made });
                if waits {
                    // Behind the waiting attack they were routed for.
                    waypoints(false, (None, None), &mut put);
                }
            }
        }
        assert!(used <= GOALS_MAX, "a bounded queue");
    }

    /// A port goal as the record of the original's, `None` for none or one the format cannot
    /// name.
    fn goal_record<'g>(
        &self,
        unit: &Unit,
        goal: &Goal,
        (spot, approach): (Spot, Option<(f32, f32)>),
        groups: &Groups<'_>,
    ) -> Option<fields::Goal<'g>> {
        let fields = match goal.target {
            Target::None => return None,
            Target::Location { x, y, point, facing } => {
                let flags = [u8::from(facing.required), 0, 0];
                let flag = u8::from(!facing.engage);
                // A centre's height is 0 (`World::destination_point`).
                let place = exact((x, y), point);
                GoalFields::Location { point: place, flag, float: facing.yaw(), flags }
            }
            // A target with no hit points left is written -1 (`EEUGAttackUnit::Save` 0060b4b6),
            // on which the load empties the queue.
            // Every queue's attack goal was made for the unit: `EEUGAttackUnit`'s constructor
            // (0060ad45) keeps the attacker at `+0x2c`, a building for its rally (004be1f0) and
            // its commands alike, and an airplane's queue 1 copies its queue 0. The load looks it
            // up to count the owner's attack goals (0060b3ee); left out, the goal has none.
            Target::Unit { id, tile } => {
                let target = self.unit(id).filter(|u| u.hit_points >= 1).map(|u| u.id);
                GoalFields::AttackUnit {
                    target: named(target),
                    group: unit.id,
                    tile: recorded(tile),
                }
            }
            Target::Ground { x, y, point } => {
                GoalFields::AttackGround { point: exact((x, y), point) }
            }
            // A site since deleted keeps its id here (`EEUGBuildRepair::Save` 0060cd59), which
            // the load does not find.
            Target::Build { site, repair, work, .. } => GoalFields::BuildRepair {
                target: site,
                flags: [u8::from(work.counted), u8::from(work.smoothed)],
                word: i32::try_from(work.first).unwrap_or(i32::MAX),
                flag: u8::from(repair),
            },
            Target::Gather { resource, storage, mode } => {
                // A point the port has not made yet is none of the map's.
                let (x, y, z) = spot.unwrap_or((-1.0, -1.0, 0.0));
                let (to_x, to_y) = approach.unwrap_or((-1.0, -1.0));
                // Either is written -1 once out of the world (`RTSUnit+0x2b` clear), and
                // without its resource the goal has no mode (`EEUGGather::Save` 00611268).
                let kept =
                    |id: Option<u32>| id.filter(|id| self.unit(*id).is_some_and(|u| !u.deleted));
                let resource = kept(resource);
                let mode = if resource.is_some() { mode } else { Mode::Storage };
                GoalFields::Gather {
                    target: named(resource),
                    site: named(kept(storage)),
                    flag_a: u8::from(mode == Mode::Resource),
                    point_a: [x, y, z],
                    flag_b: u8::from(mode == Mode::Waiting),
                    point_b: [to_x, to_y, 0.0],
                }
            }
            // `EEUGExplore::Save` (0060f4be) copies the tiles tried and writes a count of 0
            // (0060f501, `and` with a register at 0): a game loaded tries them again.
            Target::Explore { x, y, window, modes, .. } => GoalFields::Explore {
                points: List::EMPTY,
                tile: [x, y].map(|at| i32::from(crate::behavior::explore::signed(at))),
                flags: [crate::behavior::explore::RESCOUT, crate::behavior::explore::SKIP_SEARCH]
                    .map(|mode| u8::from(modes & mode != 0)),
                word: u32::from(window),
            },
            Target::Heal { id, elapsed, .. } => {
                GoalFields::HealUnit { flag: 1, target: Some((id, elapsed)) }
            }
            // A lost point is in no file: the goal names the group's nearest to it **[port]**.
            // A group with no point left is written as none (00615948), and a deleted point too
            // (00615979).
            Target::Patrol { group, forward, .. }
                if self.patrols[usize::from(group)].count == 0 =>
            {
                GoalFields::Patrol { first: u32::MAX, second: u32::MAX, flag: u8::from(forward) }
            }
            Target::Patrol { group, point, forward, unset, .. } => {
                let named = self.patrols.points(group)[usize::from(point)].id;
                // A goal with no current point is written with none (00615965).
                let second = if unset { u32::MAX } else { named };
                let file = groups.iter().find(|g| g.units.iter().any(|id| id == named));
                // A town's group is in no file (`EEPlayer::Save` skips it): the goal still
                // names it, and a load that finds none empties the queue (00615867).
                let first = file.map_or(u32::from(group) + 1, |file| file.word);
                GoalFields::Patrol { first, second, flag: u8::from(forward) }
            }
            Target::Cast { target, x, y, power } => {
                let tech = self.rules.techs.iter().find(|t| t.calamity == i32::from(power))?;
                let object = if target == NO_TARGET { u32::MAX } else { target };
                let unset = (x, y) == crate::behavior::casts::NO_TILE;
                let tile = if unset { [-10_000; 2] } else { [i32::from(x), i32::from(y)] };
                let words = [tile[0], tile[1], tech.id];
                GoalFields::CastCalamity { unit: unit.id, object, words }
            }
            target => self.container_fields(unit, target)?,
        };
        let base = fields::GoalBase {
            word_8: u32::from(crate::behavior::action::IDLE),
            flag_1c: u8::from(goal.player),
            ..fields::GoalBase::blank()
        };
        assert!(goal.is_some(), "a goal");
        let record = fields::Goal { kind: fields.kind(), base, fields };
        assert!(record.kind != 0, "a goal type");
        Some(record)
    }

    /// The loads' and unloads' fields (types 7, 8 and 12).
    pub(crate) fn container_fields<'g>(
        &self,
        unit: &Unit,
        target: Target,
    ) -> Option<GoalFields<'g>> {
        let of = |container: u32, tiles: [[i32; 2]; 2], float: f32| ContainerGoal {
            container,
            passengers: List::EMPTY,
            float,
            point: [0.0; 3],
            tiles,
        };
        let fields = match target {
            Target::Board { container: held, x, y, garrison, own } => {
                let reach = self.own_reach(unit, (held, garrison), own);
                let container = of(held, [pair((x, y)); 2], reach);
                if garrison {
                    let (mut words, flag) = self.garrison_words(held);
                    // Its own count, whatever the building's goal has by now (006142e8).
                    if let Some(count) = own.count {
                        words[0] = i32::try_from(count).unwrap_or(i32::MAX);
                    }
                    GoalFields::LoadGarrison { container, words, flag }
                } else {
                    GoalFields::LoadTransport { container }
                }
            }
            Target::Load { x, y, passenger, reach } => GoalFields::LoadTransport {
                container: of(unit.id, [pair((x, y)), pair(passenger)], f32::from(reach)),
            },
            Target::Garrison { count, upgrade, accepting, other } => {
                let (x, y) = self.anchor(unit);
                let tile = [i32::try_from(x).ok()?, i32::try_from(y).ok()?];
                let words = [i32::try_from(count).ok()?, upgrade.map_or(0, i32::from)];
                let reach = crate::garrison::load_reach_squared(self.kind(unit.owner, unit.class));
                let container = of(other.unwrap_or(unit.id), [tile; 2], reach);
                GoalFields::LoadGarrison { container, words, flag: u8::from(accepting) }
            }
            Target::Unload { x, y, ends } => {
                // The shore tile goes first (`EEUGUnloadTransport::Save` 00615f7f).
                let [water, shore] = ends.points().map(|(x, y)| [x, y]);
                let (tile, tiles) = (pair((x, y)), [shore, water]);
                GoalFields::UnloadTransport { transport: unit.id, tile, tiles }
            }
            _ => return None,
        };
        assert!(matches!(fields.kind(), 7 | 8 | 12), "a container's goal");
        assert!(self.unit(unit.id).is_some(), "a goal of a unit of the world");
        Some(fields)
    }

    /// The count (`+0x6c`), the class to become (`+0x68`) and whether citizens are taken
    /// (`+0x70`) that a passenger's clone of garrison `held`'s goal keeps, in the file's order
    /// (`EEUGLoadGarrison::Save` 006145c2): the building's own goal's while it holds one, else
    /// what one is made with. `TryLoadUnit` (00614484) compares the clone's own count with the
    /// building's, so a clone written with none would be turned away.
    ///
    /// On the tick a garrison upgrades, the new building still holds the old tier's goal, whose
    /// class to become is its own (`CopyFrom` 005e979b, until its next update): the original
    /// writes those words as they are.
    pub(crate) fn garrison_words(&self, held: u32) -> ([i32; 2], u8) {
        let Some(building) = self.unit(held) else { return ([0, 0], 1) };
        let carried = matches!(building.goal.target, Target::Garrison { .. });
        let (count, upgrade, accepting) = match building.goal.target {
            Target::Garrison { count, upgrade, accepting, .. } => (count, upgrade, accepting),
            _ => {
                let (upgrade, accepting) = self.garrison_upgrade(building.owner, building.class);
                let capacity = self.kind(building.owner, building.class).garrison_capacity;
                (if accepting { capacity } else { 0 }, upgrade, accepting)
            }
        };
        // Only a carried goal can name the building's own class, and only one whose full count
        // made the building what it is.
        let own = upgrade == Some(building.class);
        assert!(carried || !own, "a tier is not its own next");
        assert!(!own || building.garrison >= count, "a carried goal's count was met");
        assert!(building.id == held, "the building itself");
        let count = i32::try_from(count).unwrap_or(i32::MAX);
        ([count, upgrade.map_or(0, i32::from)], u8::from(accepting))
    }

    /// The reach the clone of container `held`'s load goal keeps for passenger `unit` (`+0x64`):
    /// what it holds, a garrison's by its class (0061416e), else the passenger's own.
    fn own_reach(
        &self,
        unit: &Unit,
        (held, garrison): (u32, bool),
        own: crate::behavior::OwnSet,
    ) -> f32 {
        let reach = match self.index_of(held) {
            _ if own.reach != 0 => f32::from(own.reach),
            Some(host) if garrison => {
                let building = self.units()[crate::map::index(host)];
                crate::garrison::load_reach_squared(self.kind(building.owner, building.class))
            }
            Some(host) => {
                let index = self.index_of(unit.id);
                index.map_or(0.0, |index| self.boarding_reach_squared(host, index))
            }
            None => 0.0,
        };
        assert!(reach.is_finite(), "a reach");
        assert!(reach >= 0.0, "a square");
        reach
    }

    /// The point rally goal `rally` was made with when it gathers: the centre of the tile its
    /// resource stood on at the click (0060f6a4), on the ground.
    fn rally_gather_at(&self, rally: Rally) -> Spot {
        if let Rally::Garrison { at: Some((x, y)), .. } = rally {
            return Some((f32::from_bits(x), f32::from_bits(y), 0.0));
        }
        let Rally::Gather { resource, tile } = rally else { return None };
        if tile == (0, 0) {
            // From a save before the tile was kept.
            return Some(self.made_gather_point(Some(resource), None));
        }
        let mut point = [0.0f32; 3];
        self.tile_centre((i32::from(tile.0), i32::from(tile.1)), &mut point);
        assert!(point.iter().all(|v| v.is_finite()), "a point");
        assert!(point[0] >= 0.0 && point[1] >= 0.0, "of the map");
        Some((point[0], point[1], point[2]))
    }

    /// A rally goal as `EEMSetRallyGoal::Execute` (004be00d) makes it, a player's: a gather goal
    /// that no unit has started, so neither of its flags is set (0060f6a4).
    pub(crate) fn rally_goal(&self, rally: Rally) -> Goal {
        let target = match rally {
            Rally::Place { tile: (x, y), point } => {
                Target::Location { x, y, point, facing: crate::behavior::Facing::NONE }
            }
            Rally::Attack { target, tile, .. } => Target::Unit { id: target, tile },
            Rally::Gather { resource, .. } => {
                let resource = (resource != NO_TARGET).then_some(resource);
                Target::Gather { resource, storage: None, mode: Mode::Storage }
            }
            Rally::Build { site, repair, .. } => {
                Target::build(site, repair, self.unit(site).map_or(0, |s| s.class))
            }
            Rally::Garrison { container, count, .. } => {
                let tile = self.unit(container).map_or((0, 0), |host| self.anchor(host));
                let half = |v: u32| u16::try_from(v).unwrap_or(0);
                Target::Board {
                    container,
                    x: half(tile.0),
                    y: half(tile.1),
                    garrison: true,
                    own: crate::behavior::OwnSet { count, ..crate::behavior::OwnSet::LISTED },
                }
            }
        };
        let goal = Goal { target, player: true, attempts: 0 };
        assert!(goal.is_some(), "a goal");
        assert_eq!(goal.attempts, 0, "not yet tried");
        goal
    }

    /// The id of the tech that makes `item` (the inverse of `World::item_of_tech`).
    fn tech_of_item(&self, item: Item) -> Option<u32> {
        let id = match item {
            Item::Empty => return None,
            Item::Research(position) => self.rules.techs.get(usize::from(position))?.id,
            Item::Unit(class) => self.rules.classes.get(usize::from(class))?.tech_id,
        };
        assert!(item != Item::Empty, "an item");
        let id = u32::try_from(id).ok();
        assert!(id != Some(NOTHING), "a tech of the rules");
        id
    }
}

/// `goal`, the one `unit` is at, or the load it is the walk of (`World::activate_boarding`). A
/// citizen given another order stays in its building's set (`World::garrison_turn`), so its walk
/// is the load's only when it leads onto the building (its own tile, 006141b6), and never when
/// both run their loads by script: the clone is then the goal itself, and a walk is a walk, such
/// as a move ordered onto the Granary it once set out for (NeoEE's save of gates 972 at 7,000).
pub(crate) fn boarding(world: &World<'_>, unit: &Unit, goal: Goal) -> Goal {
    let Target::Location { x, y, .. } = goal.target else { return goal };
    let by_script = |id: u32| {
        world.has_passenger_actions(unit) && world.unit(id).is_some_and(|host| host.action != 0)
    };
    let entering = unit.garrison_into.filter(|id| {
        world.unit(*id).filter(|_| !by_script(*id)).is_some_and(|building| {
            let (low, size) = world.footprint(building);
            let (x, y) = (i32::from(x), i32::from(y));
            (low.0..low.0 + size).contains(&x) && (low.1..low.1 + size).contains(&y)
        })
    });
    let target = match (entering, unit.ferry) {
        (Some(container), _) => {
            Target::Board { container, x, y, garrison: true, own: crate::behavior::OwnSet::LISTED }
        }
        (None, crate::transport::Ferry::Boarding { transport }) if !by_script(transport) => {
            Target::Board {
                container: transport,
                x,
                y,
                garrison: false,
                own: crate::behavior::OwnSet::LISTED,
            }
        }
        _ => goal.target,
    };
    assert!(target != Target::None, "a goal still");
    assert!(matches!(target, Target::Location { .. } | Target::Board { .. }), "a walk or a load");
    Goal { target, ..goal }
}

/// The tile an attack goal records of its target: (-10000, -10000) for one indoors then.
fn recorded(tile: (u16, u16)) -> [i32; 2] {
    if tile == crate::behavior::INDOORS {
        return [scenario::players::OFF_MAP; 2];
    }
    pair(tile)
}

/// A tile as a record's two words.
fn pair((x, y): (u16, u16)) -> [i32; 2] {
    let pair = [i32::from(x), i32::from(y)];
    assert!(pair[0] >= 0 && pair[1] >= 0, "a tile");
    assert_eq!(pair[0], i32::from(x));
    pair
}

/// The container a load goal of the file boards; `None` for any other goal.
fn loaded(goal: &fields::Goal<'_>) -> Option<u32> {
    let container = match goal.fields {
        GoalFields::LoadTransport { container } | GoalFields::LoadGarrison { container, .. } => {
            Some(container.container)
        }
        _ => None,
    };
    assert!(container.is_none() || goal.kind != 0, "a goal of a type");
    container
}

/// Gives a garrison goal that waits in a queue nobody runs the point `EEUGLoadContainer::Save`
/// (00613a5c) writes: the one it holds (`spot`), else its building's corner, the first tile as
/// the click made it (006140af). A new unit comes out toward it (`crate::exit_spot`).
fn garrison_point(goal: &mut fields::Goal<'_>, spot: Spot) {
    let GoalFields::LoadGarrison { container, .. } = &mut goal.fields else { return };
    #[allow(clippy::cast_precision_loss, reason = "a tile")]
    let corner = container.tiles[0].map(|tile| tile as f32);
    let (x, y) = spot.map_or((corner[0], corner[1]), |(x, y, _)| (x, y));
    container.point = [x, y, 0.0];
    assert!(x.is_finite() && y.is_finite(), "a point");
    assert_eq!(goal.kind, 12, "a garrison goal");
}

/// The auto waypoint of a location goal (`+0x32` set).
fn auto(goal: fields::Goal<'_>) -> fields::Goal<'_> {
    let mut made = goal;
    if let GoalFields::Location { flags, .. } = &mut made.fields {
        flags[1] = 1;
    }
    assert_eq!(made.kind, 1, "a location goal");
    assert_eq!(made.base, goal.base, "only its own flag");
    made
}

#[cfg(test)]
pub(crate) mod tests {
    //! A unit's record written from a fixture world holds what the unit does.
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;

    /// Room for any record.
    pub(crate) fn room() -> std::vec::Vec<u8> {
        std::vec![0; ROOM_BYTES]
    }

    /// A garrison goal that waits in a queue is written with the point it holds, or its
    /// building's corner, as NeoEE's own saves hold one ((171, 108) for a Capitol on that tile).
    #[test]
    fn a_waiting_garrison_goal_is_written_with_its_point() {
        let container = ContainerGoal { tiles: [[171, 108]; 2], ..ContainerGoal::blank() };
        let fields = GoalFields::LoadGarrison { container, words: [50, 0], flag: 1 };
        let made = fields::Goal { kind: 12, base: fields::GoalBase::blank(), fields };
        for (spot, point) in [(None, [171.0, 108.0, 0.0]), (Some((3.0, 4.0, 0.0)), [3.0, 4.0, 0.0])]
        {
            let mut goal = made;
            garrison_point(&mut goal, spot);
            let GoalFields::LoadGarrison { container, .. } = goal.fields else { unreachable!() };
            assert_eq!(container.point, point);
            assert_eq!(container.tiles, [[171, 108]; 2], "only the point");
        }
    }

    /// A building's rally, longer than its own room, is written whole into queue 1, each goal a
    /// player's as `EEMSetRallyGoal::Execute` (004be00d) makes it and the gather at the centre of
    /// the tile its resource stood on at the click, neither flag set (0060f6a4); read back, it is
    /// the same rally.
    #[test]
    fn a_rally_is_written_as_the_click_made_it() {
        use crate::behavior::Point;
        use crate::units::{RALLIES_MAX, Rallies};
        let (mut fixture, mut second) = (Fixture::new(), Fixture::new());
        for fixture in [&mut fixture, &mut second] {
            let hall = &mut fixture.classes[4];
            (hall.maximum_velocity, hall.unit_class, hall.airport) = (0.0, 2, false);
        }
        let mut world = fixture.world(3);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        // The world's first unit has id 0, which a record reads as none.
        let _first = world.spawn(0, 3, 8.5, 6.5, None).unwrap();
        let tree = world.spawn(0, 3, 8.5, 8.5, None).unwrap();
        let index = world.index_of(hall).unwrap();
        let mut rallies = [Rally::Gather { resource: tree, tile: (2, 3) }; RALLIES_MAX];
        for (x, rally) in (2..).zip(&mut rallies[1..]) {
            *rally = Rally::Place { tile: (x, 6), point: Point::Centre };
        }
        let behind = Rally::Place { tile: (4, 5), point: Point::Centre };
        world.unit_mut(index).rally = Rallies::from_goals(&rallies).unwrap();
        // Only a unit in an action has goals to write.
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        world.tail_push(index, 1, world.rally_goal(behind));
        let mut entry = fields::Unit::blank();
        entry.rts.unit_id = hall;
        let queues = [GoalQueue::blank(); 2];
        let mut bytes = [0u8; 128];
        let length = crate::map::index(queues.iter().map(|q| measure(q).unwrap()).sum());
        let mut record = ComplexUnit::blank();
        record.goal_queues = List::encode(&queues, &mut bytes[..length]).unwrap();
        entry.complex_unit = Some(record);
        let mut kept = std::vec::Vec::new();
        let mut read = second.world(3);
        assert_eq!(read.spawn(1, 4, 5.5, 5.5, None).unwrap(), hall, "the same building");
        let _first = read.spawn(0, 3, 8.5, 6.5, None).unwrap();
        assert_eq!(read.spawn(0, 3, 8.5, 8.5, None).unwrap(), tree, "the same tree");
        read.unit_mut(index).rally = Rallies::from_goals(&rallies).unwrap();
        let mut see = |made: &fields::Unit<'_>| {
            let made = made.complex_unit.unwrap();
            let queue = made.goal_queues.iter().nth(1).unwrap();
            assert!(queue.goals.iter().all(|goal| goal.base.flag_1c == 1), "a player's");
            let GoalFields::Gather { point_a, point_b, flag_a, flag_b, .. } =
                queue.goals.iter().next().unwrap().fields
            else {
                unreachable!("the gather first")
            };
            assert_eq!((point_a[0], point_a[1]), (2.5, 3.5), "where it stood");
            assert_eq!((point_b[0], point_b[1], flag_a, flag_b), (2.5, 3.5, 0, 0), "not begun");
            let unit = *read.unit(hall).unwrap();
            for goal in queue.goals.iter() {
                kept.push(crate::restore::rally_of(&read, &unit, &goal).unwrap());
            }
            crate::restore::restore_rally_tail(&mut read, index, &made);
            Ok(())
        };
        world.save_record(index, &entry, (&List::EMPTY, &mut room()), &mut see).unwrap();
        assert_eq!(kept[..RALLIES_MAX], rallies, "the building's own");
        assert_eq!(kept[RALLIES_MAX..], [behind], "and the one behind");
        assert!(read.tail_goals(hall, 1).eq(world.tail_goals(hall, 1)), "behind it again");
    }

    /// A building's rally on a unit and an airport's command to strike one are written with the
    /// building as their attacker, as its own orders are (`EEUGAttackUnit::Save` 0060b4b6 of
    /// `+0x2c`): NeoEE's own saves hold a building's id there. They were written with none, and
    /// NeoEE loaded goals without an attacker, uncounted among their owner's (0060b3ee).
    #[test]
    fn a_buildings_attack_goals_name_it_as_attacker() {
        use crate::units::Rallies;
        for airport in [false, true] {
            let mut fixture = Fixture::new();
            let hall = &mut fixture.classes[4];
            (hall.maximum_velocity, hall.unit_class, hall.airport) = (0.0, 2, airport);
            let mut world = fixture.world(3);
            let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let struck = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
            let index = world.index_of(hall).unwrap();
            let building = world.unit_mut(index);
            building.action = crate::behavior::action::IDLE;
            if airport {
                let target = Target::Unit { id: struck, tile: (8, 8) };
                building.sorties[1] = Goal { target, player: true, attempts: 0 };
            } else {
                let rally = Rally::Attack { target: struck, tile: (8, 8), loaded: false };
                building.rally = Rallies::from_goals(&[rally]).unwrap();
            }
            let mut entry = fields::Unit::blank();
            entry.rts.unit_id = hall;
            let queues = [GoalQueue::blank(); 4];
            let mut bytes = [0u8; 256];
            let length = crate::map::index(queues.iter().map(|q| measure(q).unwrap()).sum());
            let mut record = ComplexUnit::blank();
            record.goal_queues = List::encode(&queues, &mut bytes[..length]).unwrap();
            entry.complex_unit = Some(record);
            let attack = GoalFields::AttackUnit { target: struck, group: hall, tile: [8, 8] };
            let mut attacks = 0;
            let mut see = |made: &fields::Unit<'_>| {
                let made = made.complex_unit.unwrap();
                for queue in made.goal_queues.iter() {
                    for goal in queue.goals.iter() {
                        assert_eq!(goal.fields, attack, "the building its attacker");
                        attacks += 1;
                    }
                }
                Ok(())
            };
            world.save_record(index, &entry, (&List::EMPTY, &mut room()), &mut see).unwrap();
            assert_eq!(attacks, 1, "one goal");
        }
    }

    /// The longest queue 0 a unit may have is written on half a megabyte of stack, each goal with
    /// its own id and the last with the queue's stamp: the app saves on its main thread, which
    /// has eight, and every goal held at once took two and a half.
    #[test]
    fn the_longest_queue_is_written_as_it_comes() {
        let small = std::thread::Builder::new().stack_size(1 << 19);
        let writing = small.spawn(|| {
            let mut room = room();
            let mut pieces = Pieces { rest: &mut room, place: 2, goals: 5 };
            let goal = fields::Goal { kind: 1, ..fields::Goal::blank() };
            let goals = pieces.goals(Some(77), &mut |put| (0..GOALS_MAX).for_each(|_| put(goal)));
            let goals = goals.unwrap();
            assert_eq!(goals.count() as usize, GOALS_MAX, "every one");
            for (at, goal) in (5..).zip(goals.iter()) {
                assert_eq!(goal.base.id, goal_id(2, at), "the next id");
                let last = at as usize == GOALS_MAX + 4;
                assert_eq!(goal.base.word_10, if last { 77 } else { 0 }, "the last alone");
            }
            let over = pieces.goals(None, &mut |put| (0..GOALS_MAX).for_each(|_| put(goal)));
            assert_eq!(over.err(), Some(Error::TooLarge), "more than a record has ids for");
        });
        writing.unwrap().join().unwrap();
    }

    /// A walker's auto waypoints are goals of its queue in the original's file, however many: one
    /// with 8,000 has a record with each of them, the nearest first, and its order behind them.
    #[test]
    fn a_very_long_walk_has_a_record() {
        const WAYPOINTS: u16 = 8_000;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let walker = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        let order = Goal { target: Target::location(9, 9), player: true, attempts: 0 };
        let mut chain = crate::routes::Chain::default();
        let routed = Some(crate::routes::route_key(&order.target));
        (chain.routed, chain.order) = (routed, order);
        let place = |n: u16| (n % 11, n % 7);
        for n in 0..WAYPOINTS {
            world.waypoint_push(&mut chain, (place(n), Point::Centre, false));
        }
        let head = Goal { target: world.waypoint_target(&chain, 0), player: true, attempts: 0 };
        let unit = world.unit_mut(index);
        unit.action = crate::behavior::action::IDLE;
        (unit.chain, unit.goal) = (chain, head);
        let mut entry = fields::Unit::blank();
        entry.rts.unit_id = walker;
        let queues = [GoalQueue::blank()];
        let mut bytes = [0u8; 64];
        let length = crate::map::index(measure(&queues[0]).unwrap());
        let mut record = ComplexUnit::blank();
        record.goal_queues = List::encode(&queues, &mut bytes[..length]).unwrap();
        entry.complex_unit = Some(record);
        let mut seen = 0;
        let mut see = |made: &fields::Unit<'_>| {
            let queue = made.complex_unit.unwrap().goal_queues.iter().next().expect("queue 0");
            let unit = *world.unit(walker).unwrap();
            let expected = (0..WAYPOINTS).rev().map(place).chain([(9, 9)]);
            for (goal, tile) in queue.goals.iter().zip(expected) {
                let read = crate::restore_goals::target_of(&world, &unit, &goal, None);
                let at = matches!(read, Some(Target::Location { x, y, .. }) if (x, y) == tile);
                assert!(at, "goal {seen}: {read:?}, not {tile:?}");
                seen += 1;
            }
            assert_eq!(queue.goals.iter().count(), seen, "and no more");
            Ok(())
        };
        let given = (&List::EMPTY, &mut room()[..]);
        world.save_record(index, &entry, given, &mut see).unwrap();
        assert_eq!(seen, usize::from(WAYPOINTS) + 1, "each waypoint and the order");
    }

    /// An airplane ordered out while it heals in its airport waits there with its order, which its
    /// record holds in queue 0 and its launch goal in queue 1: `EEComplexUnit::Save` (005e6c29)
    /// writes every unit's queues, on the map or off it, as NeoEE's save of generated game 865
    /// does at tick 33,000. The record left both out, so a game saved then and resumed kept the
    /// airplane in.
    #[test]
    fn an_airplane_waiting_in_its_airport_keeps_its_order() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = crate::air_dispatch::AIRPLANE;
        let mut world = fixture.world(3);
        let airport = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let plane = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
        let index = world.index_of(plane).unwrap();
        let target = Target::Unit { id: airport, tile: (5, 5) };
        let goal = Goal { target, player: true, attempts: 0 };
        let unit = world.unit_mut(index);
        unit.action = crate::behavior::action::PREPARE_TO_MOVE;
        (unit.goal, unit.queue_one) = (goal, goal);
        unit.held = true;
        unit.ferry = crate::transport::Ferry::Carried { transport: airport };
        let mut entry = fields::Unit::blank();
        entry.rts.unit_id = plane;
        let queues = [GoalQueue::blank(), GoalQueue::blank()];
        let mut bytes = [0u8; 128];
        let length = 2 * crate::map::index(measure(&queues[0]).unwrap());
        let mut record = ComplexUnit::blank();
        record.goal_queues = List::encode(&queues, &mut bytes[..length]).unwrap();
        entry.complex_unit = Some(record);
        let mut seen = 0;
        let mut see = |made: &fields::Unit<'_>| {
            for queue in made.complex_unit.unwrap().goal_queues.iter() {
                let written = queue.goals.iter().next().expect("the order");
                let unit = *world.unit(plane).unwrap();
                let read = crate::restore_goals::target_of(&world, &unit, &written, None);
                assert!(
                    matches!(read, Some(Target::Unit { id, .. }) if id == airport),
                    "as it was"
                );
                seen += 1;
            }
            Ok(())
        };
        world.save_record(index, &entry, (&List::EMPTY, &mut room()), &mut see).unwrap();
        assert_eq!(seen, 2, "both queues");
    }

    /// A passenger's clone is written with the passenger in its own set and the reach it copied,
    /// without which the original, reading the file, lets it aboard nowhere (00613666); one that
    /// gave up (006137c0) with an empty set. Read back, each is as it was. A clone with no reach
    /// kept is written with the passenger's own, a garrison's with its building's (0061416e).
    #[test]
    fn a_passenger_s_clone_is_written_with_its_own_set() {
        use crate::behavior::OwnSet;
        let mut fixture = Fixture::new();
        fixture.classes[4].garrison_capacity = 4;
        fixture.classes[4].tile_size = 5;
        fixture.classes[4].load_range = 2.0;
        let mut world = fixture.world(3);
        let host = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let rider = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
        let index = world.index_of(rider).unwrap();
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        for (garrison, reach, left) in
            [(false, 12, false), (false, 12, true), (false, 0, false), (true, 0, false)]
        {
            let own = OwnSet { reach, left, count: garrison.then_some(3) };
            let target = Target::Board { container: host, x: 5, y: 5, garrison, own };
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
            let mut entry = fields::Unit::blank();
            entry.rts.unit_id = rider;
            let queues = [GoalQueue::blank()];
            let mut bytes = [0u8; 64];
            let length = crate::map::index(measure(&queues[0]).unwrap());
            let mut record = ComplexUnit::blank();
            record.goal_queues = List::encode(&queues, &mut bytes[..length]).unwrap();
            entry.complex_unit = Some(record);
            let mut seen = 0;
            let mut see = |made: &fields::Unit<'_>| {
                let made = made.complex_unit.unwrap();
                let queue = made.goal_queues.iter().next().unwrap();
                let goal = queue.goals.iter().next().unwrap();
                let (GoalFields::LoadTransport { container }
                | GoalFields::LoadGarrison { container, .. }) = goal.fields
                else {
                    unreachable!("a load")
                };
                assert!(container.passengers.iter().eq((!left).then_some(rider)), "its own set");
                match (garrison, reach) {
                    (true, _) => assert!((container.float - 36.0).abs() < 0.01, "5 tiles by 1.2"),
                    (false, 0) => assert!(container.float > 0.0, "the passenger's own"),
                    (false, kept) => assert_eq!(container.float, f32::from(kept), "copied"),
                }
                let unit = *world.unit(rider).unwrap();
                let read = crate::restore_goals::target_of(&world, &unit, &goal, None).unwrap();
                let Target::Board { own: back, .. } = read else {
                    unreachable!("a passenger's load")
                };
                assert_eq!(back.left, left, "as it was");
                assert_eq!(back.count, own.count, "the count it was made with");
                assert!(garrison || reach == 0 || back.reach == reach, "its reach");
                seen += 1;
                Ok(())
            };
            world.save_record(index, &entry, (&List::EMPTY, &mut room()), &mut see).unwrap();
            assert_eq!(seen, 1, "one record");
        }
    }

    /// A garrison's own goal is written with its count before the class it becomes, as
    /// `EEUGLoadGarrison::Save` (006145c2) writes them and `Load` (00614437) reads them, and so is
    /// the clone a citizen on its way in carries, whose count `TryLoadUnit` (00614484) compares.
    /// Checked by reading both records' words, and the building's goal back.
    #[test]
    fn a_garrison_s_count_is_written_before_its_next_class() {
        let mut fixture = Fixture::new();
        fixture.classes[4].garrison_capacity = 4;
        fixture.classes[4].tile_size = 5;
        let mut world = fixture.world(3);
        let host = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let rider = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
        let [hall, citizen] = [host, rider].map(|id| world.index_of(id).unwrap());
        let load = Target::Garrison { count: 4, upgrade: Some(3), accepting: true, other: None };
        world.unit_mut(hall).goal = Goal { target: load, player: true, attempts: 0 };
        let own = crate::behavior::OwnSet::LISTED;
        let clone = Target::Board { container: host, x: 5, y: 5, garrison: true, own };
        for (unit, target) in [(hall, load), (citizen, clone)] {
            let held = world.units()[crate::map::index(unit)];
            let written = world.container_fields(&held, target).unwrap();
            let GoalFields::LoadGarrison { words, flag, .. } = written else {
                unreachable!("a garrison's load")
            };
            assert_eq!((words, flag), ([4, 3], 1), "the count, then the class");
            let mut saved =
                fields::Goal { kind: 12, base: fields::GoalBase::blank(), fields: written };
            saved.base.flag_1c = 1;
            let groups = List::EMPTY;
            let read = world.begun_goal(&held, &saved, &groups).unwrap();
            assert_eq!(read.target == load, unit == hall, "the building's goal as it was");
        }
        // The goal of a building made in another's place names that one (006142e8).
        let made = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let held = *world.unit(made).unwrap();
        let cloned =
            Target::Garrison { count: 4, upgrade: Some(3), accepting: true, other: Some(host) };
        let written = world.container_fields(&held, cloned).unwrap();
        assert_eq!(
            loaded(&fields::Goal { kind: 12, base: fields::GoalBase::blank(), fields: written }),
            Some(host)
        );
        let saved = fields::Goal { kind: 12, base: fields::GoalBase::blank(), fields: written };
        let read = world.begun_goal(&held, &saved, &List::EMPTY).unwrap();
        assert_eq!(read.target, cloned, "and is read as the building's own goal");
        // The last tier becomes nothing, which NeoEE keeps as 0 (00614203), not as -1.
        let last = Target::Garrison { count: 4, upgrade: None, accepting: true, other: None };
        world.unit_mut(hall).goal = Goal { target: last, player: true, attempts: 0 };
        let held = world.units()[crate::map::index(hall)];
        let written = world.container_fields(&held, last).unwrap();
        let GoalFields::LoadGarrison { words, .. } = written else {
            unreachable!("a garrison's load")
        };
        assert_eq!(words, [4, 0], "no class");
        assert_eq!(world.garrison_words(host), ([4, 0], 1), "nor in a clone");
    }

    /// An Airport's rally at a resource is written into each of its three queues with both points
    /// at the centre of the resource's tile and neither flag set, as `EEUGGather`'s constructor
    /// (0060f6a4) makes it and NeoEE saves it: checked by reading the record of an airport whose
    /// three commands gather from a tree.
    #[test]
    fn an_airport_s_rally_is_written_where_its_resource_stands() {
        let mut fixture = Fixture::new();
        let hall = &mut fixture.classes[4];
        (hall.maximum_velocity, hall.unit_class, hall.airport) = (0.0, 2, true);
        let mut world = fixture.world(3);
        let airport = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        // The world's first unit has id 0, which a record reads as none.
        let _first = world.spawn(0, 3, 8.5, 6.5, None).unwrap();
        let tree = world.spawn(0, 3, 8.5, 8.5, None).unwrap();
        let index = world.index_of(airport).unwrap();
        let gather = Target::Gather { resource: Some(tree), storage: None, mode: Mode::Resource };
        world.unit_mut(index).sorties = [Goal { target: gather, player: true, attempts: 0 }; 3];
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        world.unit_mut(index).goals_made = [0, 300, 200, 100];
        let mut entry = fields::Unit::blank();
        entry.rts.unit_id = airport;
        let queues = [GoalQueue::blank(); 4];
        let mut bytes = [0u8; 256];
        let length = crate::map::index(queues.iter().map(|q| measure(q).unwrap()).sum());
        let mut record = ComplexUnit::blank();
        record.goal_queues = List::encode(&queues, &mut bytes[..length]).unwrap();
        entry.complex_unit = Some(record);
        let mut seen = 0;
        let mut see = |made: &fields::Unit<'_>| {
            for queue in made.complex_unit.unwrap().goal_queues.iter().skip(1) {
                let goal = queue.goals.iter().next().unwrap();
                let GoalFields::Gather { target, point_a, point_b, flag_a, flag_b, .. } =
                    goal.fields
                else {
                    unreachable!("a gather")
                };
                assert_eq!((target, point_a[0], point_a[1]), (tree, 8.5, 8.5), "the tree's tile");
                assert_eq!((point_b[0], point_b[1], flag_a, flag_b), (8.5, 8.5, 0, 0));
                assert_eq!(goal.base.word_10, 300 - 100 * seen, "when it was made");
                seen += 1;
            }
            Ok(())
        };
        world.save_record(index, &entry, (&List::EMPTY, &mut room()), &mut see).unwrap();
        assert_eq!(seen, 3, "every kind's command");
    }

    /// A walker on its auto waypoints, with a goal behind, writes them as queue 0 keeps them:
    /// the nearest waypoint, the next, the order they lead to (routed), then the goal that
    /// waits; its action, its crowding count and its bound-for site list go along, the sites
    /// past its own from the pool, but those gone from the world, which the original's save
    /// leaves out and its load crashes on.
    #[test]
    fn a_walker_writes_its_waypoints_then_its_order() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let goal = |x, y| Goal { target: Target::location(x, y), player: true, attempts: 0 };
        let unit = world.unit_mut(index);
        (unit.action, unit.crowding) = (crate::behavior::action::IDLE, 3);
        unit.chain.tiles[..2].copy_from_slice(&[(4, 4), (2, 2)]);
        (unit.chain.count, unit.chain.order) = (2, goal(9, 9));
        unit.chain.order.mark_routed();
        unit.chain.routed = Some(crate::routes::route_key(&Target::location(9, 9)));
        unit.goal = Goal { target: unit.chain.target(1), player: true, attempts: 0 };
        world.goal_push_back(index, goal(1, 1), None);
        let sites: [u32; 12] = core::array::from_fn(|at| {
            let site = world.spawn(1, 1, at as f32 * 0.25 + 4.5, 4.5, None).unwrap();
            world.append_site(index, site);
            site
        });
        // One of the unit's own and one of the pool's are deleted.
        for gone in [sites[3], sites[10]] {
            let at = world.index_of(gone).unwrap();
            world.unit_mut(at).deleted = true;
        }
        let mut entry = fields::Unit::blank();
        entry.rts.unit_id = id;
        let queues = [GoalQueue::blank()];
        let mut bytes = [0u8; 64];
        let length = crate::map::index(measure(&queues[0]).unwrap());
        let mut record = ComplexUnit::blank();
        record.goal_queues = List::encode(&queues, &mut bytes[..length]).unwrap();
        entry.complex_unit = Some(record);
        let mut written = 0;
        let mut see = |made: &fields::Unit<'_>| {
            let made = made.complex_unit.unwrap();
            assert_eq!(made.word_1dc_before, u32::from(crate::behavior::action::IDLE));
            assert_eq!((made.motion.words_a[0], made.motion.flag), (3, 1), "no search waits");
            let standing = sites.iter().filter(|site| ![sites[3], sites[10]].contains(site));
            assert!(made.list_2.iter().eq(standing.copied()), "every site that stands, in order");
            let queue = made.goal_queues.iter().next().unwrap();
            let goals = queue.goals.iter().map(|goal| match goal.fields {
                GoalFields::Location { point: [x, y, _], flags, .. } => {
                    (x, y, flags[1], goal.base.flag_1d)
                }
                _ => unreachable!("locations"),
            });
            let expected = [(2.5, 2.5, 1, 0), (4.5, 4.5, 1, 0), (9.5, 9.5, 0, 1), (1.5, 1.5, 0, 0)];
            assert!(goals.eq(expected), "in the queue's order");
            assert_eq!(queue.goals.iter().next().unwrap().base.flag_1c, 1, "a player's");
            written += 1;
            Ok(())
        };
        world.save_record(index, &entry, (&List::EMPTY, &mut room()), &mut see).unwrap();
        assert_eq!(written, 1, "once");
    }

    /// What a goal's record names once its unit is gone, as the original's saves write it: an
    /// attack's target -1 as soon as it has no hit points, body or not; a gather's resource and
    /// storage -1 only once deleted, with no mode left without the resource; a build's site its
    /// own id still.
    #[test]
    fn a_goal_on_a_unit_that_is_gone_names_what_the_original_writes() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let other = world.spawn(0, 1, 8.5, 3.5, None).unwrap();
        let at = world.index_of(other).unwrap();
        let written = |world: &World<'_>, target: Target| {
            let goal = Goal { target, player: true, attempts: 0 };
            let unit = world.unit(id).unwrap();
            let groups = List::EMPTY;
            world.goal_record(unit, &goal, (None, None), &groups).unwrap().fields
        };
        let names = |world: &World<'_>| {
            let attack = written(world, Target::Unit { id: other, tile: (8, 3) });
            let gather = Target::Gather {
                resource: Some(other),
                storage: Some(other),
                mode: Mode::Resource,
            };
            let (gather, build) =
                (written(world, gather), written(world, Target::build(other, false, 1)));
            let GoalFields::AttackUnit { target, .. } = attack else { unreachable!("an attack") };
            let GoalFields::Gather { target: resource, site, flag_a, flag_b, .. } = gather else {
                unreachable!("a gather")
            };
            let GoalFields::BuildRepair { target: built, .. } = build else {
                unreachable!("a build")
            };
            assert_eq!(flag_b, 0, "never waiting");
            (target, (resource, site, flag_a), built)
        };
        assert_eq!(names(&world), (other, (other, other, 1), other), "living");
        let body = world.unit_mut(at);
        (body.alive, body.hit_points) = (false, 0);
        assert_eq!(names(&world), (u32::MAX, (other, other, 1), other), "dead");
        world.unit_mut(at).deleted = true;
        assert_eq!(names(&world), (u32::MAX, (u32::MAX, u32::MAX, 0), other), "deleted");
    }

    /// An unload goal is written with its shore tile before its water point, as the original
    /// writes them (00615f7f, 00615f88). Written the other way round, NeoEE's ship made for the
    /// shore tile and landed its passengers from other water.
    #[test]
    fn an_unload_goal_writes_its_shore_tile_first() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let ends = crate::unload_approach::UnloadEnds::new((7, 8), (7, 7));
        let goal = Goal { target: Target::Unload { x: 7, y: 6, ends }, player: true, attempts: 0 };
        let unit = world.unit(id).unwrap();
        let written = world.goal_record(unit, &goal, (None, None), &List::EMPTY).unwrap().fields;
        let tiles = [[7, 7], [7, 8]];
        assert_eq!(written, GoalFields::UnloadTransport { transport: id, tile: [7, 6], tiles });
    }

    /// An Airport the file already holds is written with the way its runway runs (`+0x26c`),
    /// whatever the file had: +y south of the map's centre and -y north of it. A soldier's word
    /// stays the file's.
    #[test]
    fn an_airport_of_the_file_gets_its_runway_s_layout() {
        use crate::behavior::airports::layout;
        use crate::runway_ground::AIRPORT;
        for (y, runs) in [(3.0, layout::NORTH), (21.0, layout::SOUTH)] {
            let mut fixture = Fixture::sized(12);
            while fixture.classes.len() <= usize::from(AIRPORT) {
                fixture.classes.push(crate::classes::Class::default());
            }
            fixture.classes[usize::from(AIRPORT)] = crate::classes::Class {
                present: true,
                hit_points: 100,
                tile_size: 2,
                unit_class: 2,
                ..Default::default()
            };
            let mut world = fixture.world(2);
            let airport = world.spawn(1, AIRPORT, 13.0, y, None).unwrap();
            let soldier = world.spawn(1, 1, 5.5, 12.5, None).unwrap();
            let word = |id: u32| {
                let mut record = ComplexUnit::blank();
                record.words_210[ComplexUnit::RUNWAY_AT] = 9;
                world.save_words(world.unit(id).unwrap(), &mut record);
                record.words_210[ComplexUnit::RUNWAY_AT]
            };
            assert_eq!((word(airport), word(soldier)), (u32::from(runs), 9), "at {y}");
        }
    }

    /// A dying body's physics action is written as the Dying entry left it, 2, whatever its
    /// class (`PlayDeathEffects_00620122`): a warship's, a soldier's and a helicopter's. A
    /// living unit's is its own, and a body holds still (6) once it rots, however it last moved
    /// (0061ad41): the original turns a body with action 1 to a target it no longer has, and
    /// crashes.
    #[test]
    fn a_dying_body_writes_action_two() {
        for unit_class in [4, 5, 7] {
            let mut fixture = Fixture::new();
            fixture.classes[1].unit_class = unit_class;
            let mut world = fixture.world(1);
            let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let word = |world: &World<'_>| {
                let mut record = ComplexUnit::blank();
                world.save_words(world.unit(id).unwrap(), &mut record);
                record.words_210[ComplexUnit::PHYSICS_AT]
            };
            world.unit_mut(index).physics = crate::behavior::Physics::Turn;
            assert_eq!(word(&world), 1, "alive");
            world.lay_loaded_dead(id);
            assert_eq!(word(&world), 2, "unit class {unit_class} dying");
            world.enter_death(index, crate::death::RESOURCES_ROTTING);
            assert_eq!(word(&world), 6, "rotting");
        }
    }

    /// A body's record names no attacker and holds no hit points seen, as NeoEE's own saves have
    /// it, though the port keeps both as they were at the death. Its reload is written as it is.
    #[test]
    fn a_body_writes_no_attacker_or_hit_points_seen() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let foe = world.spawn(2, 1, 8.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = world.unit_mut(index);
        (unit.attacker, unit.reload_milliseconds) = (Some(foe), 400);
        unit.seen_hit_points = unit.hit_points;
        let words = |world: &World<'_>| {
            let mut record = ComplexUnit::blank();
            world.save_words(world.unit(id).unwrap(), &mut record);
            let held = record.words_210;
            (
                record.attacker.word_1dc,
                held[ComplexUnit::RELOAD_AT],
                f32::from_bits(held[ComplexUnit::SEEN_AT]),
            )
        };
        assert_eq!(words(&world), (foe, 400, 1.0), "alive");
        world.lay_loaded_dead(id);
        let unit = world.unit_mut(index);
        (unit.attacker, unit.reload_milliseconds) = (Some(foe), 400);
        assert_eq!(words(&world), (u32::MAX, 400, 0.0), "dead");
    }

    /// A site's record counts the builders whose goals have counted themselves (`+0x274`),
    /// whatever it held before; a builder yet to act is not among them, and a citizen counts
    /// none.
    #[test]
    fn a_site_s_record_counts_its_builders() {
        use crate::behavior::{Goal, Target};
        let mut fixture = Fixture::new();
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        let site = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let builders = [4.5f32, 5.5, 7.5].map(|x| {
            let id = world.spawn(1, 2, x, 3.5, None).unwrap();
            let at = world.index_of(id).unwrap();
            let target = Target::build(site, false, 4);
            world.unit_mut(at).goal = Goal { target, player: true, attempts: 0 };
            at
        });
        let held = |world: &World<'_>, id: u32| {
            let mut record = ComplexUnit::blank();
            record.attacker.tail = 9;
            world.save_flags(world.unit(id).unwrap(), &mut record);
            record.attacker.tail
        };
        assert_eq!(held(&world, site), 0, "nobody has acted");
        let _ = (world.count_builder(builders[0]), world.count_builder(builders[1]));
        assert_eq!(held(&world, site), 2, "the third has not");
        assert_eq!(held(&world, world.units()[builders[0] as usize].id), 0, "a citizen's");
    }

    /// A unit's record says whether it takes commands (`+0x335`): no for an airplane landing or
    /// bombing or a unit a trigger froze and for a dead one, yes for one only a calamity froze,
    /// whatever the record held before.
    #[test]
    fn the_record_says_who_takes_commands() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        for (deaf, frozen, alive, held, written) in [
            (true, false, true, 1, 0),
            (false, true, true, 0, 1),
            (false, false, true, 0, 1),
            (false, false, false, 1, 0),
        ] {
            let unit = world.unit_mut(index);
            (unit.deaf, unit.frozen, unit.alive) = (deaf, frozen, alive);
            let mut record = ComplexUnit::blank();
            record.state.flags[2] = held;
            let unit = world.units()[crate::map::index(index)];
            world.save_flags(&unit, &mut record);
            assert_eq!(record.state.flags[2], written, "{deaf} {frozen} {alive}");
        }
    }

    /// A count comes back from its ratio as it was or, where the quotient rounded below it, one
    /// less, as the original's own saves do (2011 of 3000, seen in one); never as nothing.
    #[test]
    fn a_ratio_reads_back_its_count_or_one_less() {
        for most in [1, 7, 30, 693, 3000, 5143] {
            for count in 0..=most {
                let back = crate::conversion::loaded_ratio(most, ratio(count, most));
                assert!(back == count || back + 1 == count, "{count} of {most}: {back}");
                assert!(count == 0 || back > 0, "{count} of {most} leaves something");
            }
        }
        assert_eq!(ratio(2011, 3000).to_bits(), 1_059_822_327, "the original's own word");
        assert_eq!(ratio(0, 0).to_bits(), 0, "nothing of nothing");
    }
}

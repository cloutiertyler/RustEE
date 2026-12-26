//! A unit of a game saved in play put back in the middle of what it was doing
//! (`EEComplexUnit::Restore` 005e191d, `EEComplexUnit::ResolveReferences` 005e6024).
//!
//! The original orders nothing as it loads: the saved action is the unit's action again (the
//! word after `+0x1d8`, through `FUN_005efcf0`, which runs no entry), with its physics action
//! (`+0x264`), its speed, its timers and its goals where they stood. So the first tick after
//! the load goes on from the last before the save. [`World::resumes`] says which units come
//! back so in the port: a scripted unit on the map of a game saved in play. The others (a
//! file at time 0, whose start gives its units their first actions, and the units no script
//! drives) still take their goals as orders (`crate::original`).
//!
//! - [`State`] is the plain fields: what the record holds of them ([`World::state_of`]) and
//!   what a unit holds, one comparable to the other.
//! - [`parts_of`] splits goal queue 0 as the port keeps it: the head, the auto waypoints
//!   (location goals with `+0x32` set) and the goal they lead to, which are the unit's
//!   `crate::routes::Chain`, and the goals that wait.
//! - [`World::resume_goal_head`] gives the head with its progress, and activates nothing.
//! - [`World::lay_loaded_dead`] and [`World::restore_body`]: a complex unit saved at no hit
//!   points is a body in its death action (`crate::death`), and a tree at none is felled; the
//!   hit points come back as a ratio, which leaves 0 only for 0 (00616e4d).
//!
//! A unit whose path search waited saved its goal instead (step 12's flag clear and the tile,
//! `GetPathGoal` 004a156e); the start asks for each again, the last first
//! (`ReissuePendingPaths_004a3136`, [`World::reissue_loaded_paths`]).

use crate::behavior::{Goal, Physics, Target, Work};
use crate::far_waypoints::WAYPOINTS_MAX;
use crate::routes::{CHAIN_MAX, Chain};
use crate::units::{MARKS, Unit};
use crate::world::World;
use core::f32::consts::PI;
use scenario::players::Links;
use scenario::players_fields::{self as fields, ComplexUnit, GoalFields};

/// The fields that come back as they are. The floats are kept as their bits, so that two
/// states compare exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct State {
    /// The action and the physics action (`+0x264`).
    pub(crate) action: u16,
    physics: Physics,
    speed: u32,
    yaw_rate: u32,
    /// Pitch, pitch rate, cruise altitude and bob phase, for a flier or a ship.
    attitude: [u32; 4],
    /// The countdowns to the next look for targets (`+0x2ac`) and the next load or build action
    /// (`+0x2b8`), the time spent sliding (`+0x248`), and the clock at the first conversion
    /// attempt (`+0x300`).
    scan: i32,
    timer: i32,
    sliding: u32,
    conversion: u32,
    /// Where its fight or move began (`+0x118`) and the yaw it held there (`+0x214`).
    contact: Option<(u32, u32)>,
    /// The point and height of the last contact, which outlive it (`+0x118`, `+0x120`).
    contact_point: (u32, u32),
    contact_yaw: u32,
    contact_height: u32,
    /// The hit points at its last update (`+0x29c`, a ratio of the most in the file).
    seen: u32,
    exit_angle: u32,
    launch: Option<u32>,
    mount: u8,
    turrets: [u32; crate::turrets::TURRETS_MAX],
    marks: [u32; MARKS],
    lane: u8,
    garrison: u32,
    /// Frozen (`+0x33b`), cloaked (`+0x339`), hidden (`+0x33a`), cleared to land or take off
    /// (`+0x336`).
    flags: [bool; 4],
    /// Reached the waypoint it walks to (`+0x33f`), and the path's order code (`+0x330`).
    arrived: bool,
    order_code: u8,
    opacity: u32,
    last_gathered: Option<u32>,
    /// The order a flier steers by (`+0x268`), as `Unit::bank` keeps it.
    bank: u8,
}

impl State {
    /// What `unit` holds.
    pub(crate) fn held(unit: &Unit) -> State {
        let attitude = unit.attitude;
        let state = State {
            action: unit.action,
            physics: unit.physics,
            speed: unit.speed.to_bits(),
            yaw_rate: unit.yaw_rate.to_bits(),
            attitude: [
                attitude.pitch.to_bits(),
                attitude.pitch_rate.to_bits(),
                attitude.altitude.to_bits(),
                attitude.bob_phase.to_bits(),
            ],
            scan: unit.scan_milliseconds,
            timer: unit.timer_milliseconds,
            sliding: unit.blocked_ms.to_bits(),
            conversion: unit.conversion_start,
            contact: unit.contact.map(|(x, y)| (x.to_bits(), y.to_bits())),
            contact_point: (unit.contact_point.0.to_bits(), unit.contact_point.1.to_bits()),
            contact_yaw: unit.contact_yaw.to_bits(),
            contact_height: unit.contact_height.to_bits(),
            seen: unit.seen_hit_points,
            exit_angle: unit.exit_angle.to_bits(),
            launch: unit.launch,
            mount: unit.weapon_mount,
            turrets: unit.turret_angles.map(f32::to_bits),
            marks: unit.marks,
            lane: unit.lane,
            garrison: unit.garrison,
            flags: [unit.frozen, unit.cloaked, unit.hidden, unit.cleared],
            arrived: unit.arrived,
            order_code: unit.order_code,
            opacity: unit.opacity.to_bits(),
            last_gathered: unit.last_gathered,
            bank: unit.bank,
        };
        assert_eq!(state.action, unit.action, "the unit's own");
        assert!(state.marks == unit.marks, "its marks with it");
        state
    }

    /// These fields for a unit whose goal queue 0 failed to resolve: in Idle, its physics
    /// action 3 (005e64db on).
    pub(crate) fn idled(self) -> State {
        let action = crate::behavior::action::IDLE;
        let idled = State { action, physics: Physics::Stand, ..self };
        assert_eq!(idled.speed, self.speed, "the rest as it was");
        assert_eq!(idled.marks, self.marks, "its marks with it");
        idled
    }

    /// Gives `unit` these fields.
    pub(crate) fn give(&self, unit: &mut Unit) {
        (unit.action, unit.physics) = (self.action, self.physics);
        unit.speed = f32::from_bits(self.speed);
        unit.yaw_rate = f32::from_bits(self.yaw_rate);
        let [pitch, pitch_rate, altitude, bob_phase] = self.attitude.map(f32::from_bits);
        unit.attitude = crate::flight::Attitude { pitch, pitch_rate, altitude, bob_phase };
        (unit.scan_milliseconds, unit.timer_milliseconds) = (self.scan, self.timer);
        unit.blocked_ms = f32::from_bits(self.sliding);
        unit.conversion_start = self.conversion;
        unit.contact = self.contact.map(|(x, y)| (f32::from_bits(x), f32::from_bits(y)));
        unit.contact_point =
            (f32::from_bits(self.contact_point.0), f32::from_bits(self.contact_point.1));
        unit.contact_yaw = f32::from_bits(self.contact_yaw);
        unit.contact_height = f32::from_bits(self.contact_height);
        unit.seen_hit_points = self.seen;
        unit.exit_angle = f32::from_bits(self.exit_angle);
        (unit.launch, unit.weapon_mount) = (self.launch, self.mount);
        unit.turret_angles = self.turrets.map(f32::from_bits);
        (unit.marks, unit.lane, unit.garrison) = (self.marks, self.lane, self.garrison);
        [unit.frozen, unit.cloaked, unit.hidden, unit.cleared] = self.flags;
        (unit.arrived, unit.order_code) = (self.arrived, self.order_code);
        unit.opacity = f32::from_bits(self.opacity);
        unit.last_gathered = self.last_gathered;
        unit.bank = self.bank;
        assert!(State::held(unit) == *self, "the unit holds them");
        assert!(unit.speed.is_finite() && unit.yaw_rate.is_finite(), "numbers");
    }
}

/// The order word `+0x268` (step 5's eighth word) as `Unit::bank` keeps it, for a flier: 0 a
/// turn right, 1 a turn left, 5 toward (`crate::flight_order`); `None` for a unit that does not
/// fly, whose word no steering reads, and for any other word **[port: the original keeps it and
/// its steering would read it as neither turn]**.
pub(crate) fn bank_of(unit_class: i32, word: u32) -> Option<u8> {
    use crate::physics::Bank;
    if !crate::physics::airborne(unit_class) {
        return None;
    }
    let order = match word {
        0 => Bank::Right,
        1 => Bank::Left,
        5 => Bank::Toward,
        _ => return None,
    };
    let bank = crate::flight_order::kept(order);
    assert!(bank <= 2, "none, right or left");
    assert!((bank == 0) == (word == 5), "order 5 is toward");
    Some(bank)
}

/// The word `+0x268` holds for `bank`, the inverse of [`bank_of`].
pub(crate) fn bank_word(bank: u8) -> u32 {
    use crate::physics::Bank;
    let word = match crate::flight_order::stored(bank) {
        Bank::Right => 0,
        Bank::Left => 1,
        Bank::Toward => 5,
    };
    assert!(word == 5 || word <= 1, "an order the steering gives");
    word
}

/// `bits` as a float's when it is a number, else `kept`'s.
fn number(bits: u32, kept: f32) -> u32 {
    let finite = f32::from_bits(bits).is_finite();
    let taken = if finite { bits } else { kept.to_bits() };
    assert!(!finite || taken == bits, "the file's own");
    assert!(finite || taken == kept.to_bits(), "or the unit's");
    taken
}

/// Goal queue 0 as the port keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Parts {
    /// The place of the first auto waypoint and how many follow on one another.
    pub(crate) first: u32,
    pub(crate) autos: u32,
    /// They wait behind the attack they were routed for (`Chain::behind`).
    pub(crate) behind: bool,
}

impl Parts {
    /// The places of the goals the port's queue holds behind the head, for a queue of `count`:
    /// not the auto waypoints, which are the chain's, nor the goal they lead to once the chain
    /// keeps it as its order. An attack pushed over a unit walking an auto-path (the waypoints
    /// after it, but not its own) keeps the first waypoint in the queue, from which the chain
    /// leads again.
    pub(crate) fn waits(&self, at: u32) -> bool {
        assert!(at > 0, "the head does not wait");
        let end = self.first + self.autos;
        let waits = if self.autos == 0 {
            true
        } else if self.behind {
            at >= end
        } else {
            at > end || (self.first == 1 && at == 1)
        };
        assert!(waits || self.autos > 0, "only a chain's goals are elsewhere");
        waits
    }
}

/// Whether a goal is an auto waypoint (`EEUGLocation+0x32`).
pub(crate) fn is_auto(goal: &fields::Goal<'_>) -> bool {
    let auto = matches!(goal.fields, GoalFields::Location { flags, .. } if flags[1] != 0);
    assert!(!auto || goal.kind == 1, "a location goal's");
    auto
}

/// The half steps of the cosine table (π/32768) either way of a heading read back within which
/// the yaw that made it lies: a step of the arc cosine's table is 1/32768 of a cosine, at most
/// 0.00097 below 0.9995, where its series begins, and half of that is 5 of them.
const AXES_STEPS: u8 = 12;

/// The angles about each halfway point between two entries that are asked, either way.
const TIE_ANGLES: i8 = 12;

/// The angles within [`AXES_STEPS`] of `angle`, itself first; itself alone when not `near`. Half
/// steps meet nearly every pair of a sine's entry and a cosine's. The rest are those of an angle
/// so close to halfway between two entries that the two round apart, a few of its last places
/// wide, so the angles about each such point come after.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "a few turns")]
fn angles_by(angle: f32, near: bool) -> impl Iterator<Item = f32> + Clone {
    const STEP: f32 = PI / 32_768.0;
    assert!(angle.is_finite(), "an angle");
    let most = if near { AXES_STEPS } else { 0 };
    let steps = (0u8..=most).flat_map(move |steps| {
        let away = f32::from(steps) * STEP;
        [angle - away, angle + away]
    });
    // The halfway points are the odd half steps from 0.
    let first = 2.0 * ((angle / (2.0 * STEP)) as i32 as f32) + 1.0;
    let points = (0..if near { AXES_STEPS / 2 } else { 0 }).flat_map(move |away| {
        let away = 2.0 * f32::from(away);
        [(first - away) * STEP, (first + away) * STEP]
    });
    let ties = points
        .flat_map(|point| (-TIE_ANGLES..=TIE_ANGLES).map(move |at| point + f32::from(at) * 2.5e-8));
    steps.chain(ties)
}

/// The pitch and roll near `read`, those read back from `matrix`, that make the very third row of
/// `matrix` (`m20 = sr·cp`, `m21 = sp`, `m22 = cr·cp`, which no yaw enters), as a yaw's are
/// found ([`World::yaw_of_axes`]); of a class without a flag of `tilts` that angle stays. The arc
/// tangent's table is too coarse to give the angle back: a soldier standing on a slope in a
/// user's save had its roll read one step of the cosine's table off, and so its aim point 0.00003 tiles
/// aside, for which an airplane sent at it 276 ticks after the load turned otherwise than NeoEE's.
fn tilt_of_axes(matrix: &[f32; 16], read: (f32, f32), tilts: (bool, bool)) -> Option<(f32, f32)> {
    #[allow(clippy::float_cmp, reason = "the very numbers")]
    let makes = |pitch: f32, roll: f32, columns: core::ops::RangeInclusive<usize>| {
        let rows = crate::models::oriented(0.0, pitch, roll, [0.0; 3]);
        columns.into_iter().all(|at| rows[at] == matrix[at])
    };
    let pitches = angles_by(read.0, tilts.0).filter(|pitch| makes(*pitch, 0.0, 9..=9));
    let mut tilted = pitches.flat_map(|pitch| angles_by(read.1, tilts.1).map(move |r| (pitch, r)));
    let found = tilted.find(|(pitch, roll)| makes(*pitch, *roll, 8..=10));
    assert!(found.is_none_or(|(pitch, _)| (pitch - read.0).abs() < 0.002), "near its own");
    assert!(found.is_none_or(|(_, roll)| (roll - read.1).abs() < 0.002), "near its own");
    found
}

/// The heading a transformation turned to `yaw` shows (`crate::original::facing`), as the
/// saves write one.
fn turned(yaw: f32) -> Option<f32> {
    let mut matrix = [0.0f32; 16];
    let (sine, cosine) = (crate::scalar::sin(yaw), crate::scalar::cos(yaw));
    (matrix[1], matrix[5]) = (-sine, cosine);
    let shown = crate::original::facing(&matrix);
    assert!(yaw.is_finite(), "an angle");
    assert!(shown.is_none_or(f32::is_finite), "a heading");
    shown
}

/// The waypoints of a run that are the chain's: of a longer one the rest wait in the queue, the
/// next of them as the goal the chain's lead to (`crate::laid_waypoints`).
#[allow(clippy::cast_possible_truncation, reason = "a chain's bound")]
const AUTOS_MAX: u32 = WAYPOINTS_MAX as u32 - 1;

/// How goal queue 0 splits: the run of auto waypoints at its head or right behind it, when a
/// goal follows them. Waypoints with nothing behind lead nowhere and are the queue's own
/// goals (`ResolveReferences` pops such a tail, which no file seen holds).
pub(crate) fn parts_of(saved: &ComplexUnit<'_>) -> Parts {
    let Some(queue) = saved.goal_queues.iter().next() else { return Parts::default() };
    let mut parts = Parts::default();
    let mut routed = false;
    let mut follows = false;
    for (at, goal) in (0u32..).zip(queue.goals.iter()) {
        let auto = is_auto(&goal);
        if auto && parts.autos == 0 && at <= 1 {
            (parts.first, parts.autos) = (at, 1);
        } else if auto && parts.autos > 0 && parts.autos < AUTOS_MAX {
            parts.autos += 1;
        } else if parts.autos > 0 {
            follows = true;
            break;
        } else if at == 0 {
            let attack = matches!(goal.fields, GoalFields::AttackUnit { .. });
            routed = attack && goal.base.flag_1c == 0 && goal.base.flag_1d != 0;
        }
    }
    parts.behind = parts.first == 1 && routed;
    if !follows {
        parts = Parts::default();
    }
    assert!(parts.first <= 1, "at the head or right behind it");
    assert!(!parts.behind || parts.autos > 0, "waypoints wait");
    parts
}

/// Whether a unit of `unit_class` keeps an orientation apart from its transformation: as a flier,
/// and as a sea animal.
fn keeps_orientation(unit_class: i32) -> (bool, bool) {
    let helicopter = crate::physics::model(unit_class) == crate::physics::Model::Helicopter;
    let flies = crate::physics::airborne(unit_class) || helicopter;
    let swims = crate::swimming::swims(unit_class);
    assert!(!(flies && swims), "one element");
    (flies, swims)
}

impl World<'_> {
    /// Whether unit `unit` goes on from its record: a scripted unit on the map, of a scenario and
    /// of a game saved in play alike. The original orders nothing as it loads: `Restore` (005e191d)
    /// reads the action, which `SetAction_005efcf0` only stores, and the physics (`+0x264`), and
    /// `ResolveReferences` (005e6024) sets the goals.
    pub(crate) fn resumes(&self, unit: &Unit) -> bool {
        let resumes = unit.action != 0 && unit.alive && !unit.held;
        assert!(!resumes || unit.action != 0, "a script to go on with");
        assert!(!resumes || !unit.held, "on the map");
        resumes
    }

    /// Unit `unit`'s plain fields as its record has them; a field its class has no use for, or
    /// that is no number, stays the unit's. An action the script lacks stays too **[port: the
    /// original runs a missing action as none]**; 0 is Idle (005e191d).
    pub(crate) fn state_of(&self, unit: &Unit, saved: &ComplexUnit<'_>) -> State {
        let held = State::held(unit);
        let words = &saved.words_210;
        let class = *self.kind(unit.owner, unit.class);
        let signed = |at: usize| i32::from_ne_bytes(words[at].to_ne_bytes());
        let action = match u16::try_from(saved.word_1dc_before) {
            Ok(0) => crate::behavior::action::IDLE,
            Ok(action) => action,
            Err(_) => unit.action,
        };
        // Entered by code, whatever the script has (a struck animal's UnderAttack).
        let coded = action == crate::behavior::action::UNDER_ATTACK;
        let known = coded || self.table(unit).is_some_and(|t| t.action(action).is_some());
        let physics = Physics::of_living(
            words[ComplexUnit::PHYSICS_AT],
            crate::units::is_building(self.class_of(unit)),
        );
        let seen = f32::from_bits(words[ComplexUnit::SEEN_AT]);
        let sliding = f32::from_bits(words[ComplexUnit::SLIDING_AT]);
        let ratio = saved.attacker.float;
        let usable = |value: f32| value.is_finite() && value >= 0.0;
        let [x, y, height] = saved.motion.point3;
        let began = saved.motion.float_c;
        let contact = began.is_finite() && began > -10_000.0 && x.is_finite() && y.is_finite();
        let living = |id: u32| Links::names(id) && self.unit(id).is_some();
        let mut marks = held.marks;
        marks.iter_mut().zip(saved.list_13.iter()).for_each(|(mark, word)| *mark = word);
        // The original reads the angles, then `CreatePlayers_0052f327` gives every unit its
        // foundation state again (slot 25, 005ed737), which makes them anew at 0: a loaded
        // unit's turrets are at rest whatever its record says.
        let mut turrets = [0; crate::turrets::TURRETS_MAX];
        if self.as_saved {
            turrets = held.turrets;
            let angles = saved.floats.iter().take(self.turrets_of(unit).len());
            turrets.iter_mut().zip(angles).for_each(|(angle, float)| {
                *angle = number(float.to_bits(), f32::from_bits(*angle));
            });
        }
        let state = State {
            action: if known { action } else { unit.action },
            physics: physics.unwrap_or(unit.physics),
            speed: number(words[ComplexUnit::SPEED_AT], unit.speed),
            yaw_rate: number(saved.orientations[0][0].to_bits(), unit.yaw_rate),
            attitude: self.attitude_of(unit, saved),
            scan: signed(ComplexUnit::SCAN_AT),
            timer: signed(ComplexUnit::ACTION_TIMER_AT),
            sliding: if usable(sliding) { sliding.to_bits() } else { 0 },
            conversion: saved.state.word_300,
            contact: contact.then_some((x.to_bits(), y.to_bits())),
            contact_point: if x.is_finite() && y.is_finite() {
                (x.to_bits(), y.to_bits())
            } else {
                held.contact_point
            },
            contact_yaw: if contact { began.to_bits() } else { held.contact_yaw },
            contact_height: if height.is_finite() { height.to_bits() } else { 0 },
            seen: crate::conversion::recorded_seen(class.hit_points, seen)
                .unwrap_or(unit.seen_hit_points),
            exit_angle: number(words[ComplexUnit::EXIT_ANGLE_AT], unit.exit_angle),
            // `ResolveReferences` does not look this one up; a 0 is taken for none **[port]**.
            launch: Some(words[ComplexUnit::LAUNCH_AT])
                .filter(|id| *id != 0 && class.airport && living(*id)),
            mount: self.mount_of(unit, saved),
            turrets,
            marks,
            lane: u8::try_from(saved.words_13[0]).unwrap_or(0),
            garrison: crate::conversion::recorded_count(class.garrison_capacity, ratio)
                .unwrap_or(0),
            flags: [
                saved.state.flags[0] != 0,
                saved.motion.flag_b != 0,
                saved.motion.flag_b != 0 && saved.state.flag_33a != 0,
                saved.state.flags[6] != 0,
            ],
            arrived: saved.state.flags[4] != 0,
            order_code: u8::try_from(saved.state.half_330).unwrap_or(0),
            opacity: if (0.0..=crate::cloak::SEEN_OPACITY).contains(&saved.state.float_218) {
                saved.state.float_218.to_bits()
            } else {
                held.opacity
            },
            last_gathered: Some(saved.motion.word_d).filter(|id| living(*id)),
            bank: bank_of(class.unit_class, words[ComplexUnit::BANK_AT]).unwrap_or(held.bank),
        };
        assert!(state.action != 0, "a script's action");
        assert!(f32::from_bits(state.speed).is_finite(), "a speed");
        state
    }

    /// A ship's pitch as its record shows it: its bob `phase`'s, unless the transformation
    /// (`saved`) is level where the phase would pitch it.
    fn naval_pitch(&self, unit: &Unit, phase: f32, saved: &ComplexUnit<'_>) -> f32 {
        assert!(phase.is_finite(), "a phase");
        assert!(unit.alive || unit.hit_points == 0, "a body has none");
        let swing = self.class_of(unit).flight.bob_pitch;
        // A class that does not pitch bobs to a zero of either sign, as its step does.
        let bobbed = if phase.abs() > 2.0 * PI + 1.0e-3 {
            0.0
        } else {
            crate::hull::bobbed_pitch(crate::hull::bob_moved(phase, 0.0).1, swing).1
        };
        // Only a ship whose transformation holds its pitch shows it level: a class that tilts
        // with the ground shows the ground's (`World::placement`), and a pitch whose sine the
        // table gives as zero shows none.
        let shown = crate::models::leans(self.class_of(unit)) == (false, false);
        let pitched = crate::scalar::sin(bobbed) != 0.0;
        let level = shown && pitched && saved.transformation[9] == 0.0;
        let pitch = if level { 0.0 } else { bobbed };
        assert!(pitch.is_finite(), "a pitch");
        pitch
    }

    /// The attitude of a unit whose model keeps one: the pitch (`+0x18c`) and its rate
    /// (`+0x180`), the cruise altitude (`+0x210`) and the bob phase (`+0x220`). A ship's model
    /// writes neither of the first two (`EEPMNaval::ApplyHullBob` 0054ecf5 pitches its
    /// transformation alone), so its pitch is its phase's where the transformation shows one; a
    /// sea animal keeps the first two (`EEPMSeaAnimal::UpdateMovement` 00550ab2).
    fn attitude_of(&self, unit: &Unit, saved: &ComplexUnit<'_>) -> [u32; 4] {
        let kind = self.class_of(unit).unit_class;
        let model = crate::physics::model(kind);
        let keeps = model != crate::physics::Model::Land || crate::physics::airborne(kind);
        let swims = crate::swimming::swims(kind);
        let kept = unit.attitude;
        let held = [kept.pitch, kept.pitch_rate, kept.altitude, kept.bob_phase];
        let [rates, angles] = saved.orientations;
        let words = &saved.words_210;
        let file = [
            angles[1].to_bits(),
            rates[1].to_bits(),
            words[ComplexUnit::ALTITUDE_AT],
            words[ComplexUnit::BOB_AT],
        ];
        let mut attitude = held.map(f32::to_bits);
        let taken = if keeps { file.len() } else { 2 * usize::from(swims) };
        for (at, bits) in file.iter().enumerate().take(taken) {
            attitude[at] = number(*bits, held[at]);
        }
        // Every unit keeps `Reset`'s bob phase (`+0x220`), read or not.
        attitude[3] = number(file[3], held[3]);
        if model == crate::physics::Model::Naval {
            let pitch = self.naval_pitch(unit, f32::from_bits(attitude[3]), saved);
            (attitude[0], attitude[1]) = (pitch.to_bits(), 0);
        }
        // A sinking hull goes on from the tip and the rate it was saved with.
        let tip = (angles[1], saved.transformation[9]);
        let sunk = crate::sinking::pitch_saved(unit, self.class_of(unit), tip);
        if let Some(pitch) = sunk {
            attitude[0] = pitch.to_bits();
            attitude[1] = number(rates[1].to_bits(), 0.0);
        }
        assert!(attitude.iter().all(|bits| f32::from_bits(*bits).is_finite()), "numbers");
        let own = held.map(f32::to_bits);
        let own_kind = keeps || swims || sunk.is_some();
        assert!(own_kind || attitude[..3] == own[..3], "a land unit keeps its own");
        attitude
    }

    /// The goal a saved goal is, with the progress a head keeps that [`crate::restore_goals`]
    /// leaves out: a build's own actions, a heal's milliseconds, and a garrison's load on the
    /// building itself (its count `+0x6c`, its class to become `+0x68`, whether it takes
    /// citizens `+0x70`), and whether it was routed (`+0x1d`).
    pub(crate) fn begun_goal(
        &self,
        unit: &Unit,
        saved: &fields::Goal<'_>,
        groups: &crate::restore_goals::Groups<'_>,
    ) -> Option<Goal> {
        let target = match self.own_garrison(unit, &saved.fields) {
            // `RepairPointers` (006139e8) fails without the building named.
            Some(Target::Garrison { other: Some(other), .. }) if self.unit(other).is_none() => {
                return None;
            }
            Some(target) => target,
            None => crate::restore_goals::target_of(self, unit, saved, Some(groups))?,
        };
        let target = match (target, saved.fields) {
            (
                Target::Heal { id, place, .. },
                GoalFields::HealUnit { target: Some((_, elapsed)), .. },
            ) => Target::Heal { id, elapsed, place },
            (Target::Build { site, repair, class, .. }, fields) => {
                Target::Build { site, repair, class, work: Self::work_of(&fields) }
            }
            // The port's auto waypoints keep no heading (`Chain::target`).
            (Target::Location { x, y, point, facing }, _) if is_auto(saved) => {
                let facing = crate::behavior::Facing::NONE.with_engage(facing.engage);
                Target::Location { x, y, point, facing }
            }
            (other, _) => other,
        };
        assert!(target != Target::None, "a goal");
        let player = saved.base.flag_1c != 0;
        assert!(matches!(saved.kind, 1..=15), "a goal type");
        let mut goal = Goal { target, player, attempts: 0 };
        if saved.base.flag_1d != 0 {
            goal.mark_routed();
        }
        Some(goal)
    }

    /// The load-garrison goal that garrison building `unit` holds itself, as its record has it: on
    /// the building, or on the one it was made in place of ([`Target::Garrison`]). `None` for any
    /// other goal, a citizen's clone among them.
    fn own_garrison(&self, unit: &Unit, saved: &GoalFields<'_>) -> Option<Target> {
        let GoalFields::LoadGarrison { container, words, flag } = *saved else { return None };
        let other = (container.container != unit.id).then_some(container.container);
        if other.is_some() && self.kind(unit.owner, unit.class).garrison_capacity == 0 {
            return None;
        }
        let [count, upgrade] = words;
        let upgrade = u16::try_from(upgrade).ok();
        let upgrade = upgrade.filter(|c| self.class(*c).is_some_and(|c| c.present));
        let count = u32::try_from(count).unwrap_or(0);
        assert!(other != Some(unit.id), "another building");
        assert!(upgrade.is_none_or(|c| self.class(c).is_some()), "a class of the rules");
        Some(Target::Garrison { count, upgrade, accepting: flag != 0, other })
    }

    /// What a saved build goal has done (`EEUGBuildRepair::Restore` 0060ca61: counted `+0x58`,
    /// smoothed `+0x59`, the first action's hit points `+0x54`), as the file has it: one that
    /// counted itself and is not smoothed corrects its first action with its next, whatever the
    /// site's hit points are now (`ComputeBuildProgress` 0060bf56).
    pub(crate) fn work_of(saved: &GoalFields<'_>) -> Work {
        let GoalFields::BuildRepair { flags, word, .. } = *saved else {
            unreachable!("a build goal's target")
        };
        let first = u32::try_from(word).unwrap_or(0).min(crate::behavior::WORK_FIRST_MAX);
        // Its first action clears the second flag of one that has not counted itself.
        let counted = flags[0] != 0;
        let work = Work { counted, smoothed: counted && flags[1] != 0, first };
        assert!(work.first <= crate::behavior::WORK_FIRST_MAX, "a building's hit points");
        assert!(work.counted || !work.smoothed, "smoothed only once counted");
        work
    }

    /// Gives unit `index` ([`World::resumes`]) the head of its goal queue 0 as its record holds
    /// it, with its auto waypoints, the clock of its last entry (`+0x0c`) and whether it was
    /// routed (`+0x1d`), and no action: the record's comes after ([`World::state_of`]).
    /// Returns whether it has one. A passenger's load still binds it to its container
    /// (`World::activate_boarding`), without which it has no goal.
    pub(crate) fn resume_goal_head(
        &mut self,
        index: u32,
        saved: &ComplexUnit<'_>,
        groups: &crate::restore_goals::Groups<'_>,
    ) -> bool {
        let unit = self.units()[crate::map::index(index)];
        assert!(self.resumes(&unit), "a unit that goes on");
        let Some(queue) = saved.goal_queues.iter().next() else { return false };
        let parts = parts_of(saved);
        let Some(first) = queue.goals.iter().next() else { return false };
        let Some(goal) = self.begun_goal(&unit, &first, groups) else { return false };
        let mut chain = Chain::default();
        if first.base.flag_1d != 0 {
            chain.routed = Some(crate::routes::route_key(&goal.target));
        }
        if parts.autos > 0 && !self.chain_of(&unit, saved, (parts, groups), &mut chain) {
            return false;
        }
        let walking = parts.autos > 0 && parts.first == 0;
        let head = if walking {
            let target = chain.target(usize::from(chain.count) - 1);
            Goal { target, player: goal.player, attempts: 0 }
        } else {
            goal
        };
        // A repair of a ship is given the ship's place now (`RepairPointers` 0060cc3a).
        let order = if walking { chain.order.target } else { head.target };
        let place = self.moving_site_point(&order);
        let unit = self.unit_mut(index);
        (unit.goal, unit.chain, unit.goal_stamp) = (head, chain, first.base.word_c);
        (unit.spot, unit.approach) = (None, place);
        // A gather's points or an attack's, its own or those of the order its auto waypoints
        // lead to.
        let at = if walking { crate::map::index(parts.autos) } else { 0 };
        let order = queue.goals.iter().nth(at);
        let pointed = |fields: &GoalFields<'_>| {
            matches!(fields, GoalFields::Gather { .. } | GoalFields::AttackUnit { .. })
        };
        if let Some(order) = order.filter(|o| pointed(&o.fields)) {
            unit.approach = crate::restore::saved_standing(&order);
            unit.spot = crate::restore::saved_spot(&order);
        }
        if matches!(head.target, Target::Board { .. }) && self.activate_boarding(index).is_none() {
            self.clear_goals(index);
            return false;
        }
        if matches!(head.target, Target::Board { .. }) {
            // The walk is the load's, routed as the load was.
            let unit = self.unit_mut(index);
            let key = crate::routes::route_key(&unit.goal.target);
            unit.chain.routed = unit.chain.routed.map(|_| key);
        }
        if walking && matches!(chain.order.target, Target::Board { .. }) {
            // The load its auto waypoints lead to binds it too.
            self.unit_mut(index).goal = chain.order;
            if self.activate_boarding(index).is_none() {
                self.clear_goals(index);
                return false;
            }
            let bound = self.units()[crate::map::index(index)].goal;
            let unit = self.unit_mut(index);
            (unit.goal, unit.chain.order) = (head, bound);
            unit.chain.routed = Some(crate::routes::route_key(&bound.target));
        }
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.goal.is_some(), "a head");
        assert!(!walking || unit.chain.head(&unit.goal).is_some(), "walking its auto waypoints");
        true
    }

    /// The auto waypoints of `saved`'s queue into `chain`, the nearest last, with the goal they
    /// lead to; false when one is off the map or the goal is none the port keeps.
    fn chain_of(
        &mut self,
        unit: &Unit,
        saved: &ComplexUnit<'_>,
        (parts, groups): (Parts, &crate::restore_goals::Groups<'_>),
        chain: &mut Chain,
    ) -> bool {
        assert!(parts.autos > 0, "waypoints to keep");
        let Some(queue) = saved.goal_queues.iter().next() else { return false };
        let kept = crate::map::index(parts.autos);
        assert!(kept < WAYPOINTS_MAX, "a chain holds them");
        let from = crate::map::index(parts.first);
        // From the farthest: each goes in front of the one it leads to.
        for at in (from..from + kept).rev() {
            let Some(goal) = queue.goals.iter().nth(at) else { return false };
            let target = crate::restore_goals::target_of(self, unit, &goal, None);
            let Some(Target::Location { x, y, point, facing }) = target else { return false };
            // A waypoint's height goes with an exact point, as any location's.
            self.waypoint_push(chain, ((x, y), point, facing.engage));
        }
        chain.behind = parts.behind;
        if !parts.behind {
            let Some(order) = queue.goals.iter().nth(from + crate::map::index(parts.autos)) else {
                return false;
            };
            let next = is_auto(&order);
            let Some(order) = self.begun_goal(unit, &order, groups) else { return false };
            let order = if next { order.as_auto() } else { order };
            (chain.routed, chain.order) = (Some(crate::routes::route_key(&order.target)), order);
        }
        assert!(usize::from(chain.count) <= CHAIN_MAX, "a bounded chain");
        assert!(chain.behind || chain.order.is_some(), "the waypoints lead somewhere");
        true
    }

    /// The rest of a unit that goes on from its record, once its goals are back: its plain
    /// fields, its heading (`+0x188`) and height, the sites it builds next (`+0x58`), a site's
    /// begun construction (`+0x345`), its crowding count (`+0x318`) and the place it holds on a
    /// resource (`+0x1f8`, `FUN_005f007a`). `failed` is whether its goal queue 0 did, which
    /// leaves it in Idle.
    pub(crate) fn restore_state(&mut self, index: u32, saved: &ComplexUnit<'_>, failed: bool) {
        let unit = self.units()[crate::map::index(index)];
        assert!(self.resumes(&unit), "a unit that goes on");
        let state = self.state_of(&unit, saved);
        let state = if failed { state.idled() } else { state };
        self.restore_heading(index, saved);
        self.restore_read_heading(index, saved);
        state.give(self.unit_mut(index));
        self.restore_flown_tilt(index, &saved.transformation);
        self.restore_begun(index, saved.motion.flag_c != 0);
        self.restore_waiting_sites(index, saved);
        self.restore_place(index, saved.state.word_1f8);
        let after = &self.units()[crate::map::index(index)];
        assert!(State::held(after) == state, "every field as the record has it");
    }

    /// Whether `unit` is held off the map: aboard a holder, taken off by a
    /// trigger, or lifted. No script turns it meanwhile, but it keeps its words for its return.
    pub(crate) fn held_in_play(&self, unit: &Unit) -> bool {
        let held = unit.action != 0 && unit.alive && unit.held;
        assert!(!held || !self.resumes(unit), "one or the other");
        assert!(!held || unit.held, "off the map");
        held
    }

    /// The plain fields of a unit held off the map ([`World::held_in_play`]) and the sites it
    /// builds next (`+0x58`): `EEComplexUnit::Restore` (005e191d) reads every word of a record
    /// whatever the unit, and nothing of boarding (005ef8a8) or landing (005eed30) sets them
    /// anew. So a soldier set down looks for enemies when the countdown it boarded with
    /// (`+0x2ac`), which only a unit on the map runs down (005fe985), says so. `failed` is
    /// whether its goal queue 0 did, which leaves it in Idle.
    pub(crate) fn restore_held(&mut self, index: u32, saved: &ComplexUnit<'_>, failed: bool) {
        let unit = self.units()[crate::map::index(index)];
        assert!(self.held_in_play(&unit), "a unit held");
        let state = self.state_of(&unit, saved);
        let state = if failed { state.idled() } else { state };
        state.give(self.unit_mut(index));
        self.restore_waiting_sites(index, saved);
        let after = &self.units()[crate::map::index(index)];
        assert!(State::held(after) == state, "every field as the record has it");
        assert!(after.held && after.ferry == unit.ferry, "where it was");
    }

    /// The sites unit `index` builds next, as its record lists them (`+0x58`).
    fn restore_waiting_sites(&mut self, index: u32, saved: &ComplexUnit<'_>) {
        self.clear_builds(index);
        for site in saved.list_2.iter().filter(|id| Links::names(*id)) {
            if self.unit(site).is_some() {
                self.hold_site(index, site);
            }
        }
        let count = usize::from(self.units()[crate::map::index(index)].build_count);
        assert!(count <= crate::map::index(saved.list_2.count()), "none it does not list");
        assert!(count <= self.units()[crate::map::index(index)].builds.len(), "a bounded queue");
    }

    /// The place a record holds on a resource taken again (`EEComplexUnit::ResolveReferences`
    /// 005e6024, for a game saved in play and a scenario alike), unless the unit's order has
    /// taken one. An idle citizen may hold one, which its next order gives up with a draw
    /// (`SetWorkerPlace` 005f007a).
    pub(crate) fn restore_place(&mut self, index: u32, named: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "a living unit's record");
        if let (None, Some(resource)) = (unit.place, self.saved_place(named)) {
            self.take_place(index, resource);
        }
        assert!(unit.place.is_none() || self.units()[crate::map::index(index)].place == unit.place);
    }

    /// The resource on which a record holds a place (`+0x1f8`), as `ResolveReferences`
    /// (005e6024) looks it up: any unit in the world, but one of id 0 only when it is a
    /// resource. So a 0 there names the world's first object, and only -1 is no place: in
    /// `liveprep-two` a citizen that our own tool added holds such a 0, and NeoEE gave it a
    /// place on object 0 (2026-12-22).
    pub(crate) fn saved_place(&self, id: u32) -> Option<u32> {
        let unit = self.unit(id).filter(|_| id != u32::MAX)?;
        assert_eq!(unit.id, id, "the unit asked for");
        assert!(!unit.deleted || !unit.alive, "a unit a load made");
        (id != 0 || self.resource_type_of(unit) != 0).then_some(id)
    }

    /// A site's waiting byte (`+0x345`) as its record has it, in a game saved in play and in a
    /// scenario alike (`EEComplexUnit::Restore` 005e191d, every copy of its body): a site whose
    /// byte is clear has begun, and sees its footprint from the first tick. For a scenario of
    /// version 200 or less `ConvertLoadedRatios` (005e5e7a) sets the byte again, for a building
    /// at 1 hit point; but it compares `+0x3c` before `EEUnit::ConvertLoadedRatios` (00616e4d)
    /// turns the ratio there into hit points, and no ratio's bits are 1, so it only clears it.
    /// Those files' records have no such byte, and the port reads none of them.
    pub(crate) fn restore_begun(&mut self, index: u32, waiting: bool) {
        let unit = self.units()[crate::map::index(index)];
        if unit.foundation && !unit.begun && !waiting {
            self.unit_mut(index).begun = true;
            self.sight(index, true);
        }
        let after = &self.units()[crate::map::index(index)];
        assert!(!after.foundation || waiting || after.begun, "a begun site");
        assert_eq!(after.foundation, unit.foundation, "still a site, or none");
    }

    /// A placed scenario helicopter's height (its transformation's, `+0x15c`) and cruise
    /// altitude (`+0x210`), as its record holds them. `EEPlayer::RestoreUnit` (00558cdd) takes a
    /// blank unit and has `EEComplexUnit::Restore` read the transformation (005e1b48) and the
    /// altitude (005e1d94) into it. The lift a new helicopter gets is its class's
    /// `InitializeUnit` (006047ce), slot 30, which only the four functions that create a unit
    /// call (0061e96b, 0061eb6c, 0061eccb, 0061ef29), and resolving the references (005e6024)
    /// writes neither. The two differ from the lift the port gives it only where the
    /// ground changed under it, or the file was written with it lower. Its first flight's points
    /// are spaced by them (`PlanStraightFlight_00621277`).
    pub(crate) fn restore_hover(&mut self, index: u32, saved: &ComplexUnit<'_>) {
        let unit = self.units()[crate::map::index(index)];
        let model = crate::physics::model(self.class_of(&unit).unit_class);
        if unit.held || model != crate::physics::Model::Helicopter {
            return;
        }
        let altitude = number(saved.words_210[ComplexUnit::ALTITUDE_AT], unit.attitude.altitude);
        let hovering = self.unit_mut(index);
        hovering.z = f32::from_bits(number(saved.transformation[11].to_bits(), unit.z));
        hovering.attitude.altitude = f32::from_bits(altitude);
        assert!(hovering.z.is_finite(), "a height");
        assert!(hovering.attitude.altitude.is_finite(), "an altitude");
    }

    /// The heading a walker's or a ship's next turn starts from is read back from its
    /// transformation (`UpdateYaw` 005484d9). A file's may be one the tables' sine and cosine
    /// never made: then no yaw of the port's reads it back, and it is kept as it is until the
    /// transformation is written again ([`World::held_heading`]).
    pub(crate) fn restore_read_heading(&mut self, index: u32, saved: &ComplexUnit<'_>) {
        let unit = self.units()[crate::map::index(index)];
        if unit.held || !self.reads_back(&unit) {
            return;
        }
        let Some(back) = crate::original::facing(&saved.transformation) else { return };
        assert!(unit.kept_yaw.is_none(), "nothing kept yet");
        // As numbers: +0 and −0 are one heading.
        let apart = self.held_heading(&unit) != back;
        self.unit_mut(index).kept_yaw = apart.then_some(back);
        let after = &self.units()[crate::map::index(index)];
        assert_eq!(self.held_heading(after), back, "the file's heading");
    }

    /// A complex unit's heading (`+0x188`) with its rate (`+0x17c`), its height, and the place
    /// of a flier off the map (`crate::off_map`), which the load set on its tile.
    pub(crate) fn restore_heading(&mut self, index: u32, saved: &ComplexUnit<'_>) {
        let unit = self.units()[crate::map::index(index)];
        let [yaw, ..] = saved.orientations[1];
        let matrix = &saved.transformation;
        let (x, y, height) = (matrix[3], matrix[7], matrix[11]);
        let unit_class = self.class_of(&unit).unit_class;
        let (flies, swims) = keeps_orientation(unit_class);
        // A walker's step starts from the heading its transformation reads back, which the
        // port gets from its yaw ([`World::held_heading`]). The yaw the port wrote beside a
        // walker's transformation (`World::save_pose`) is the one that reads back that heading;
        // a yaw that does not is not the port's, and the transformation's own stands.
        let walks =
            !flies && !swims && crate::physics::model(unit_class) == crate::physics::Model::Land;
        let back = crate::original::facing(matrix).map(f32::to_bits);
        let walked = (walks && yaw.is_finite() && yaw.to_bits() != unit.yaw.to_bits())
            .then_some(Unit { yaw, ..unit })
            .filter(|walker| Some(self.held_heading(walker).to_bits()) == back);
        let leaning = (walks && !unit.held).then(|| self.leaning(&unit, matrix, yaw)).flatten();
        let next = self.unit_mut(index);
        if let Some((yaw, tilt)) = leaning {
            (next.yaw, next.held_tilt) = (yaw, tilt);
        } else if let Some(walker) = walked {
            next.yaw = walker.yaw;
        }
        next.yaw_rate = f32::from_bits(number(saved.orientations[0][0].to_bits(), next.yaw_rate));
        self.restore_orientation(index, saved);
        let next = self.unit_mut(index);
        if height.is_finite() {
            next.z = height;
        }
        let place = (x.is_finite() && y.is_finite()).then_some((x, y));
        if place.is_some_and(|place| self.off_map_tile(index, place).is_some()) {
            // It stands on the tile its record names, where the load placed it.
            let (column, row) = unit.tile();
            let narrow = |v: u32| u16::try_from(v).expect("a map's tiles");
            let flier = self.unit_mut(index);
            (flier.x, flier.y, flier.off_map) = (x, y, Some((narrow(column), narrow(row))));
            // One place keeps that tile.
            flier.kept_tile = None;
            self.moved(index);
        }
        // Again, now that the tilt is the file's too.
        self.restore_axes(index, saved);
        let after = &self.units()[crate::map::index(index)];
        assert!(after.yaw.is_finite() && after.yaw_rate.is_finite(), "a heading");
        assert!(after.z.is_finite(), "a height");
    }

    /// The orientation a flier or a sea animal keeps apart from its transformation (`+0x188`,
    /// which `EEComplexUnit::Restore` 005e191d reads in a scenario and a saved game alike). The
    /// editor turns only the transformation and leaves this one 0, so a scenario's bird, already
    /// in the air, flies its first step from heading 0, however it stands (Supply and Demand's
    /// against NeoEE's own code, 2026-12-25). An airplane that takes off does not: the takeoff
    /// reads the transformation back into this one (`World::takeoff_ahead`, 005fa4ac).
    pub(crate) fn restore_orientation(&mut self, index: u32, saved: &ComplexUnit<'_>) {
        let unit = self.units()[crate::map::index(index)];
        let [yaw, ..] = saved.orientations[1];
        let matrix = &saved.transformation;
        let (flies, swims) = keeps_orientation(self.class_of(&unit).unit_class);
        let next = self.unit_mut(index);
        // The orientation is the heading a flier's or a sea animal's transformation was made
        // from, and its next step starts from it (`Unit::kept_yaw`,
        // `crate::flight::kept_heading`). A walker's, a ship's and a submarine's models never
        // write it: it stays 0 from `Reset` (005ecd26), and their steps read the
        // transformation's heading back (`UpdateYaw` 005484d9).
        // A helicopter's stop can turn the two a hair apart (`crate::hover`), less than the
        // tables' sine and cosine lose: they are one when the orientation makes the very
        // transformation's heading, and, for a sea animal, its pitch, which a stop or a turn
        // levels (`crate::submerged`).
        let pitch = saved.orientations[1][1];
        let shown = |yaw: f32| {
            if swims && pitch.is_finite() {
                let same = crate::scalar::sin(pitch).to_bits() == matrix[9].to_bits();
                same.then(|| crate::motion::pitched_heading(yaw, pitch))
            } else {
                turned(yaw)
            }
        };
        let keeps = (flies || swims) && yaw.is_finite();
        if keeps && shown(yaw).is_some_and(|shown| shown.to_bits() == next.yaw.to_bits()) {
            next.yaw = yaw;
        } else if keeps {
            next.kept_yaw = Some(yaw);
        }
        let after = &self.units()[crate::map::index(index)];
        assert!(after.yaw.is_finite(), "a heading");
        assert!(after.kept_yaw.is_none_or(f32::is_finite), "an orientation");
    }

    /// The turning and walking a unit's record holds before the first tick (the rates `+0x17c`
    /// and `+0x180`, the speed `+0x238`): `EEComplexUnit::Restore` (005e191d) reads them alike
    /// in a scenario and in a saved game, and a standing unit then turns until its rate has
    /// run down. Of the user's campaign scenarios eight have such units, most with rates of 1.0
    /// and up to 120 in a file; NeoEE turned those of `liveprep-two` so (0.389 after the first
    /// tick, 0 after the second, 2026-12-22).
    pub(crate) fn restore_motion(&mut self, index: u32, saved: &ComplexUnit<'_>) {
        let unit = self.units()[crate::map::index(index)];
        if self.tick() > 0 {
            return;
        }
        let [rates, _] = saved.orientations;
        let kind = self.class_of(&unit).unit_class;
        let model = crate::physics::model(kind);
        let pitches = crate::physics::airborne(kind)
            || crate::swimming::swims(kind)
            || model == crate::physics::Model::Helicopter;
        let next = self.unit_mut(index);
        next.yaw_rate = f32::from_bits(number(rates[0].to_bits(), unit.yaw_rate));
        next.speed = f32::from_bits(number(saved.words_210[ComplexUnit::SPEED_AT], unit.speed));
        if pitches {
            let rate = number(rates[1].to_bits(), unit.attitude.pitch_rate);
            next.attitude.pitch_rate = f32::from_bits(rate);
        }
        assert!(next.yaw_rate.is_finite() && next.speed.is_finite(), "numbers");
        assert!(next.attitude.pitch_rate.is_finite(), "a rate");
    }

    /// A placed scenario unit's tilt, as its record's transformation holds it
    /// ([`World::leaning`]): `EEComplexUnit::Restore` reads one the same way before the first
    /// tick as in a saved game.
    pub(crate) fn restore_tilt(&mut self, index: u32, saved: &ComplexUnit<'_>) {
        let unit = self.units()[crate::map::index(index)];
        let kind = self.class_of(&unit).unit_class;
        let land = crate::physics::model(kind) == crate::physics::Model::Land;
        if unit.held || !land || crate::physics::airborne(kind) {
            return;
        }
        if let Some((yaw, tilt)) = self.leaning(&unit, &saved.transformation, unit.yaw) {
            let placed = self.unit_mut(index);
            (placed.yaw, placed.held_tilt) = (yaw, tilt);
        }
        let after = &self.units()[crate::map::index(index)];
        assert!(after.yaw.to_bits() == unit.yaw.to_bits(), "the facing the load read");
        assert!(after.held_tilt.is_none_or(|(p, r)| p.is_finite() && r.is_finite()), "a tilt");
    }

    /// An aircraft whose file's transformation is not the one its record's rates give it, saved
    /// after a tech changed its class's speed and before its next step, shows the file's pitch
    /// and roll until that step (`World::hold_class_attitudes`): `EEComplexUnit::Restore` reads
    /// the transformation as it is (005e1b48), and it steers by it (005fd12f).
    pub(crate) fn restore_flown_tilt(&mut self, index: u32, matrix: &[f32; 16]) {
        let unit = self.units()[crate::map::index(index)];
        let kind = self.class_of(&unit).unit_class;
        let flies = crate::physics::airborne(kind)
            || crate::physics::model(kind) == crate::physics::Model::Helicopter;
        if !flies || !unit.alive || unit.held || unit.held_tilt.is_some() {
            return;
        }
        if crate::models::same_axes(&self.placement(&unit), matrix) {
            return;
        }
        let across = crate::scalar::sqrt(matrix[8] * matrix[8] + matrix[10] * matrix[10]);
        let pitch = crate::scalar::atan2(matrix[9], across);
        let roll = crate::scalar::atan2(matrix[8], matrix[10]);
        if pitch.is_finite() && roll.is_finite() {
            // It steers by the axes, so the angles are those that make them.
            let (pitch, roll) =
                tilt_of_axes(matrix, (pitch, roll), (true, true)).unwrap_or((pitch, roll));
            // Level is held as +0.0 whichever zero the file has, so that a game written again
            // reads back the same.
            self.unit_mut(index).held_tilt = Some((pitch + 0.0, roll));
        }
        let after = &self.units()[crate::map::index(index)];
        assert!(after.held_tilt.is_none_or(|(p, r)| p.is_finite() && r.is_finite()), "a tilt");
        assert_eq!(after.yaw.to_bits(), unit.yaw.to_bits(), "its heading stays");
    }

    /// The yaw and held tilt ([`Unit::held_tilt`]) that make the transformation `matrix` a file
    /// gives `unit`, of a class that leans with the ground; `None` for any other class.
    /// `EEComplexUnit::Restore` reads the transformation as it is (005e1b48), and only the
    /// unit's first step, stop or turn takes the ground's tilt, so a unit a file stands level on
    /// a slope stays level until then: the side a neighbour stands on (`FUN_00548a3c`) reads its
    /// tilted axis. `kept` is the yaw the port's own save wrote beside it (the original's
    /// writes 0 there for a walker, 005ecd26): tables turn more than one yaw to the same
    /// axes, so where it makes the file's it stands, and the one read back from them only
    /// where it does not.
    fn leaning(
        &self,
        unit: &Unit,
        matrix: &[f32; 16],
        kept: f32,
    ) -> Option<(f32, Option<(f32, f32)>)> {
        let tilts = crate::models::leans(self.class_of(unit));
        if tilts == (false, false) {
            return None;
        }
        let across = crate::scalar::sqrt(matrix[8] * matrix[8] + matrix[10] * matrix[10]);
        let pitch = crate::scalar::atan2(matrix[9], across);
        let roll = crate::scalar::atan2(matrix[8], matrix[10]);
        let whole = pitch.is_finite() && roll.is_finite();
        let read =
            (if tilts.0 && whole { pitch } else { 0.0 }, if tilts.1 && whole { roll } else { 0.0 });
        let tilt = tilt_of_axes(matrix, read, tilts).unwrap_or(read);
        let yaws = [if kept.is_finite() { kept } else { unit.yaw }, unit.yaw];
        for yaw in yaws {
            for held_tilt in [None, Some(tilt)] {
                let showing = Unit { yaw, held_tilt, ..*unit };
                if crate::models::same_axes(&self.placement(&showing), matrix) {
                    return Some((yaw, held_tilt));
                }
            }
        }
        assert!(tilts.0 || tilts.1, "a class that leans");
        assert!(tilt.0.is_finite() && tilt.1.is_finite(), "a tilt");
        // The tilt can still lose a bit of the axes; the kept yaw then still stands where a
        // step would read the file's heading from it.
        let back = crate::original::facing(matrix).map(f32::to_bits);
        let walker = Unit { yaw: yaws[0], held_tilt: Some(tilt), ..*unit };
        let reads = Some(self.held_heading(&walker).to_bits()) == back;
        let yaw = if reads { yaws[0] } else { unit.yaw };
        // The ground's tilt where it makes the same axes: a save writes the axes alone, so
        // the unit must load from them as it was.
        let stands = |held_tilt| self.placement(&Unit { yaw, held_tilt, ..*unit });
        let grounds = stands(None) == stands(Some(tilt));
        whole.then_some((yaw, (!grounds).then_some(tilt)))
    }

    /// Whether the record of a unit that goes on keeps the goal of a path search that waited.
    pub(crate) fn path_waited(&self, unit: &Unit, saved: &ComplexUnit<'_>) -> Option<(u16, u16)> {
        let side = self.map().side();
        let on = |v: i32| u16::try_from(v).ok().filter(|v| u32::from(*v) < side);
        let [x, y] = saved.motion.point;
        let goal = on(x).zip(on(y)).filter(|_| saved.motion.flag == 0 && self.resumes(unit));
        assert!(goal.is_none() || saved.motion.flag == 0, "a search waited");
        assert!(goal.is_none_or(|(x, y)| u32::from(x.max(y)) < side), "on the map");
        goal
    }

    /// `ReissuePendingPaths_004a3136`: each unit whose search waited stops and asks again from
    /// its tile, the last loaded first; one with a goal that is no auto waypoint asks for its
    /// route first (the sixth argument of `RequestUnitPath_004a1aff`). The sub-sector graph is
    /// cut before (`EEWorld::SetUpGame` 0052e7c8), and the blockers counted, for the searches
    /// the rest of the set-up makes too.
    pub(crate) fn reissue_loaded_paths(
        &mut self,
        chunk: &fields::Chunk<'_>,
        players: &crate::record_serials::Turns,
    ) -> Result<u32, scenario::Error> {
        // Gathered in the path manager's scratch: too many to hold on the stack.
        let mut count = 0usize;
        for player in chunk.players.iter() {
            for bucket in player.player.roster.buckets.iter() {
                for record in bucket.iter() {
                    let Some(saved) = record.complex_unit else { continue };
                    let Some(index) = self.index_of(record.rts.unit_id) else { continue };
                    let unit = self.units()[crate::map::index(index)];
                    let Some(goal) = self.path_waited(&unit, &saved) else { continue };
                    let slot = self.paths.loaded.get_mut(count);
                    *slot.ok_or(scenario::Error::Malformed)? = (index, goal);
                    count += 1;
                }
            }
        }
        // Whether or not any search waited: the set-up's own orders search next
        // (`CreatePatrolGroupsForUnits_0055c631`, whose patrol finishes its path at once), and
        // NeoEE's searches ask the objects on each tile, which every unit is listed on by now.
        self.count_blockers();
        self.build_sub_sectors();
        let herd = |player: u8, at: u32| {
            let listed = chunk.players.iter().nth(usize::from(player));
            let record = listed.and_then(|p| p.player.objectives.iter().nth(crate::map::index(at)));
            record.expect("a herd counted in this file").half_a
        };
        self.settle_serials(players, &herd);
        for at in (0..count).rev() {
            let (index, (x, y)) = self.paths.loaded[at];
            self.stop_waypoints(index);
            let unit = self.units()[crate::map::index(index)];
            self.routes.routing = unit.goal.is_some() && unit.chain.head(&unit.goal).is_none();
            self.request_path(index, (u32::from(x), u32::from(y)));
            self.routes.routing = false;
        }
        assert!(count <= crate::paths::REQUESTS_MAX, "one a unit");
        assert!(!self.routes.routing, "every request made");
        Ok(u32::try_from(count).expect("bounded"))
    }

    /// Unit `id`, just placed, as a unit saved at no hit points: a complex unit is a body, in
    /// Dying until its record gives its action ([`World::restore_body`]); a simple resource is
    /// felled, with what it has left (`World::fell`). Any other is left standing.
    pub(crate) fn lay_loaded_dead(&mut self, id: u32) {
        let Some(index) = self.index_of(id) else { return };
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        let complex = crate::units::is_complex(class, unit.class);
        if !unit.alive || !(complex || class.unit_class == 1) {
            return;
        }
        self.sight(index, false);
        // It was placed as the living are, among its neighbours' contacts, which hold no body.
        self.clear_contacts(index);
        let body = self.unit_mut(index);
        (body.alive, body.hit_points, body.sunk, body.selected) = (false, 0, 0, 0);
        if complex {
            (body.corpse, body.action) = (crate::death::BODY, crate::death::DYING);
            self.farm_falls(index);
        }
        // A building's body counts for the tile it was placed by, not the one its shaken place
        // rounds to (`Unit::kept_corner`), as it was placed here: the lookups follow.
        self.moved(index);
        self.sight(index, true);
        let body = &self.units()[crate::map::index(index)];
        assert!(!body.alive && body.hit_points == 0, "gone");
        assert!(complex == (body.corpse > 0), "a simple object keeps no body");
    }

    /// The yaw whose axes are the very ones unit `index`'s file holds, when the one read back from
    /// them (`crate::original::facing`) makes others. `UMArcTan2`'s table is coarser than
    /// `UMCos`'s away from a right angle (32,768 steps of the cosine against 16,384 of the half
    /// turn), so several yaws read back as one. NeoEE keeps the file's axes whole (`Restore`
    /// 005e1b48) and turns points by them: a citizen went to a horse's body through a sine of
    /// 0.060172, the port through 0.059981, 0.00007 tiles apart where it stood, and 500 ticks
    /// later the two took different turns.
    pub(crate) fn restore_axes(&mut self, index: u32, saved: &ComplexUnit<'_>) {
        let unit = self.units()[crate::map::index(index)];
        let matrix = &saved.transformation;
        let made = crate::models::same_axes(&self.placement(&unit), matrix);
        if unit.held || !self.reads_back(&unit) || made {
            return;
        }
        let Some(yaw) = self.yaw_of_axes(&unit, matrix) else { return };
        let turned = self.unit_mut(index);
        (turned.yaw, turned.kept_yaw) = (yaw, None);
        assert!((yaw - unit.yaw).abs() < 0.002, "the heading read back, or near it");
        let after = &self.units()[crate::map::index(index)];
        assert!(crate::models::same_axes(&self.placement(after), matrix), "the file's axes");
    }

    /// The yaw near `unit`'s own whose axes, with the tilt it has, are the very ones of `matrix`:
    /// `None` where the tables make no such axes there, as for those the editor writes.
    pub(crate) fn yaw_of_axes(&self, unit: &Unit, matrix: &[f32; 16]) -> Option<f32> {
        assert!(unit.yaw.is_finite(), "a heading");
        // A copy with its yaw set, not `Unit { yaw, ..*unit }`: rustc 1.90 stops with an internal
        // error on a closure that takes the unit field by field.
        let makes = |yaw: f32| {
            let mut turned = *unit;
            turned.yaw = yaw;
            crate::models::same_axes(&self.placement(&turned), matrix)
        };
        // A yaw's sine and cosine round to their entries apart.
        let found = angles_by(unit.yaw, true).find(|yaw| makes(*yaw));
        assert!(found.is_none_or(|yaw| (yaw - unit.yaw).abs() < 0.002), "near its own");
        found
    }

    /// The words of unit `index`'s record that no step of play reads but the saved game writes
    /// again, put back for every unit the record names, held, dead or in a game at time 0 alike
    /// (`EEComplexUnit::Restore` 005e191d reads every word whatever the unit): the bob phase
    /// `Reset` drew (`+0x220`, with a ship's pitch, which follows it), and the point and height of the last contact (`+0x118`,
    /// `+0x120`), which ending the contact leaves, whether it was made a copy (`+0x343`), and a
    /// body's reload, target scan and action countdowns (`+0x2a0`, `+0x2ac`, `+0x2b8`).
    pub(crate) fn restore_kept(&mut self, index: u32, saved: &ComplexUnit<'_>) {
        let phase = f32::from_bits(saved.words_210[ComplexUnit::BOB_AT]);
        let [x, y, height] = saved.motion.point3;
        let read = self.units()[crate::map::index(index)];
        let naval =
            crate::physics::model(self.class_of(&read).unit_class) == crate::physics::Model::Naval;
        // A ship's pitch follows its phase, as `attitude_of` reads it.
        // A body's is its sinking's, which `World::restore_body` has read.
        let bobs = naval && read.alive && phase.is_finite();
        let pitch = bobs.then(|| self.naval_pitch(&read, phase, saved));
        let unit = self.unit_mut(index);
        if phase.is_finite() {
            unit.attitude.bob_phase = phase;
        }
        if let Some(pitch) = pitch {
            (unit.attitude.pitch, unit.attitude.pitch_rate) = (pitch, 0.0);
        }
        unit.copied = saved.motion.flags_a[0] != 0;
        // The whole count (`+0x274`) until every goal is back ([`World::hold_builders`]).
        unit.builders_kept = crate::rebuilt::kept_count(saved.attacker.tail);
        // A body's countdowns as they were at its death; a living unit's come with the rest of
        // its record (`crate::restore`). The computer players' threat test (004660b9) reads a
        // body's target scan: an armed one above 60,000 ms, as an animal's is, threatens no tile.
        if !read.alive {
            let signed = |at: usize| i32::from_ne_bytes(saved.words_210[at].to_ne_bytes());
            unit.reload_milliseconds = signed(ComplexUnit::RELOAD_AT);
            unit.scan_milliseconds = signed(ComplexUnit::SCAN_AT);
            unit.timer_milliseconds = signed(ComplexUnit::ACTION_TIMER_AT);
        }
        if x.is_finite() && y.is_finite() && height.is_finite() {
            (unit.contact_point, unit.contact_height) = ((x, y), height);
        }
        let after = &self.units()[crate::map::index(index)];
        assert!(after.attitude.bob_phase.is_finite(), "a phase");
        assert!(after.contact_height.is_finite(), "a height");
    }

    /// Every building's count of builders, read whole by [`World::restore_kept`], becomes what it
    /// holds past the goals that count themselves, now that all are back
    /// ([`crate::units::Unit::builders_kept`]).
    pub(crate) fn hold_builders(&mut self) {
        for index in 0..self.unit_count {
            let unit = self.units()[crate::map::index(index)];
            if unit.builders_kept == 0 {
                continue;
            }
            if crate::units::is_building(self.class_of(&unit)) && self.chain_head(index) == index {
                self.settle_builders(unit.id);
            } else {
                self.unit_mut(index).builders_kept = 0;
            }
        }
        assert!(self.unit_count <= crate::units::UNIT_COUNT_MAX, "a bounded table");
        assert!(self.units().iter().all(|u| u.builders_kept > i16::MIN), "no overflow");
    }

    /// Every unit holding a contact has its point as the contact's: the original keeps the two
    /// in one place (`+0x118`), and the set-up's orders can give a contact after the record's
    /// point was read.
    pub(crate) fn hold_contact_points(&mut self) {
        for index in 0..self.unit_count {
            let unit = self.unit_mut(index);
            if let Some(point) = unit.contact {
                unit.contact_point = point;
            }
        }
        let units = self.units();
        assert!(units.iter().all(|u| u.contact.is_none_or(|c| c == u.contact_point)), "held");
        assert!(units.len() == crate::map::index(self.unit_count), "every unit");
    }

    /// The body `index` in the death action its record holds, with its physics action, its
    /// speed and its height: one at Dead is deleted at the end of the first tick.
    pub(crate) fn restore_body(&mut self, index: u32, saved: &ComplexUnit<'_>) {
        let action = u16::try_from(saved.word_1dc_before).ok();
        let physics = u8::try_from(saved.words_210[ComplexUnit::PHYSICS_AT])
            .ok()
            .and_then(Physics::from_code);
        // The Dying entry gives every class physics action 2 (`PlayDeathEffects_00620122`): the
        // fliers' models crash by it, a ship's sinks (`crate::sinking`) and the others' do nothing.
        // Here `Physics::Crash` is the fliers' alone, as in play (`World::begin_crash`).
        let unit = self.units()[crate::map::index(index)];
        let model = crate::physics::model(self.class_of(&unit).unit_class);
        let falls = model == crate::physics::Model::Helicopter
            || crate::airplane_crash::crashes_as_airplane(self, &unit);
        // A body saved in an action of the living takes no physics word of it. A building's
        // 12008 (in one of the user's saves) is how `ChooseRally` left it as it died, and it lies
        // in that action for good (`World::rally_to_fallen`). One a map holds in Idle, scenery at
        // no hit points, stands in it for good (005e191d takes the record's action whatever the
        // hit points, 0 as Idle; `cargo oracle`, NeoEE's "Changing of the Guard" has 23). Any
        // other is laid in Dying **[port]**.
        let idle = matches!(action, Some(0 | crate::behavior::action::IDLE))
            && crate::units::is_building(self.class_of(&unit));
        let dying = action.is_some_and(crate::death::in_family);
        let kept = dying || idle;
        let physics = physics.filter(|action| falls || (kept && *action != Physics::Crash));
        let body = self.unit_mut(index);
        assert!(!body.alive, "only a body");
        if let Some(action) = action.filter(|a| crate::death::in_family(*a)) {
            body.action = action;
        } else if idle {
            body.action = crate::behavior::action::IDLE;
        }
        body.physics = physics.unwrap_or(body.physics);
        body.speed = f32::from_bits(number(saved.words_210[ComplexUnit::SPEED_AT], body.speed));
        body.yaw_rate = f32::from_bits(number(saved.orientations[0][0].to_bits(), body.yaw_rate));
        body.z = f32::from_bits(number(saved.transformation[11].to_bits(), body.z));
        body.corpse = u32::from(body.action != crate::death::DEAD);
        let attitude = self.attitude_of(&self.units()[crate::map::index(index)], saved);
        let [pitch, pitch_rate, altitude, bob_phase] = attitude.map(f32::from_bits);
        let body = self.unit_mut(index);
        body.attitude = crate::flight::Attitude { pitch, pitch_rate, altitude, bob_phase };
        if model == crate::physics::Model::Helicopter {
            body.take_fallen(&saved.transformation);
        }
        let rolling = (bob_phase, saved.orientations[0][2]);
        self.restore_airplane_crash(index, &saved.transformation, rolling);
        let body = &self.units()[crate::map::index(index)];
        assert!(crate::death::lies_in(body.action), "an action a body lies in");
        // One it raised as its next tier in the tick before the save is in GarrisonUpgrade, its
        // goal still held (`World::fallen_garrison_turn`).
        use crate::behavior::garrisons::container::{GARRISON_UPGRADE, WAIT_FOR_GARRISON_COST};
        let waits = matches!(action, Some(WAIT_FOR_GARRISON_COST | GARRISON_UPGRADE));
        if waits && crate::units::is_building(self.class_of(&unit)) {
            let goal = Goal { target: self.garrison_target(&unit), player: true, attempts: 0 };
            self.lay_waiting(index, goal, false);
            let queue = saved.goal_queues.iter().next();
            let mut goals = queue.iter().flat_map(|queue| queue.goals.iter());
            let head = goals.next().and_then(|head| {
                let target = self.own_garrison(&unit, &head.fields)?;
                Some(Goal { target, player: head.base.flag_1c != 0, attempts: 0 })
            });
            // Those behind it, as attribute 9 of a trigger puts them (005b8823).
            for waiting in goals.take(crate::goal_queues::QUEUED_MAX) {
                if let Some(target) = self.own_garrison(&unit, &waiting.fields) {
                    let player = waiting.base.flag_1c != 0;
                    self.goal_push_back(index, Goal { target, player, attempts: 0 }, None);
                }
            }
            let sinks = saved.words_210[ComplexUnit::PHYSICS_AT] == 2;
            let body = self.unit_mut(index);
            body.goal = head.unwrap_or(body.goal);
            body.action = action.expect("one of the two");
            // Whether it still sank (`crate::death::sinks_on`).
            if !sinks {
                body.physics = Physics::Hold;
            }
        }
        // A site that had begun when it fell sees its footprint still, as in play (005ea210).
        self.restore_begun(index, saved.motion.flag_c != 0);
        let body = &self.units()[crate::map::index(index)];
        assert!(body.speed.is_finite() && body.z.is_finite(), "numbers");
    }
}

/// Each complex unit's crowding count as its record holds it (`+0x318`, the first word of
/// step 12's four): the goals a load makes raise none (the plain constructor 00628755), and
/// those that counted before the save still do (`crate::crowding`).
pub(crate) fn restore_crowding(
    world: &mut World<'_>,
    chunk: &[u8],
) -> Result<u32, scenario::Error> {
    let read = fields::read(chunk)?;
    let mut given = 0u32;
    for index in 0..world.unit_count {
        world.crowding_reset(index);
    }
    for player in read.players.iter() {
        for bucket in player.player.roster.buckets.iter() {
            for record in bucket.iter() {
                let Some(saved) = record.complex_unit else { continue };
                let Some(index) = world.index_of(record.rts.unit_id) else { continue };
                world.unit_mut(index).crowding = saved.motion.words_a[0];
                given += 1;
            }
        }
    }
    assert!(given <= world.unit_count, "each unit once");
    assert!(read.players.count() > 0 || given == 0, "a player's units");
    Ok(given)
}

#[cfg(test)]
mod tests {
    //! Records as `EEComplexUnit::Save` (005e6c29) writes them, on fixture worlds.
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use scenario::persist::{Field, List, measure};
    use std::{vec, vec::Vec};

    fn goal(fields: GoalFields<'static>, routed: u8) -> fields::Goal<'static> {
        let base = fields::GoalBase { flag_1d: routed, word_c: 70, ..fields::GoalBase::blank() };
        fields::Goal { kind: fields.kind(), base, fields }
    }

    fn place(x: f32, y: f32, auto: u8) -> fields::Goal<'static> {
        let flags = [0, auto, 0];
        goal(GoalFields::Location { point: [x, y, 0.0], flag: 1, float: 0.0, flags }, 1)
    }

    fn attack(target: u32) -> fields::Goal<'static> {
        goal(GoalFields::AttackUnit { target, group: u32::MAX, tile: [0; 2] }, 1)
    }

    fn encoded<'a, T: Field<'a>>(elements: &[T]) -> Vec<u8> {
        vec![0; elements.iter().map(|e| measure(e).unwrap() as usize).sum()]
    }

    /// The tilt a file's axes were made of is found from them, where the tilt read back makes others:
    /// on a grid of tilts with angles between the table's entries, and for a soldier of a user's
    /// save, whose roll read back one entry off.
    #[test]
    fn a_tilt_is_found_from_its_axes() {
        let read = |m: &[f32; 16]| {
            let across = crate::scalar::sqrt(m[8] * m[8] + m[10] * m[10]);
            (crate::scalar::atan2(m[9], across), crate::scalar::atan2(m[8], m[10]))
        };
        let third = |(pitch, roll): (f32, f32)| {
            let rows = crate::models::oriented(1.3, pitch, roll, [0.0; 3]);
            let mut matrix = [0.0f32; 16];
            matrix[..12].copy_from_slice(&rows);
            matrix
        };
        let row = |m: &[f32; 16]| [8, 9, 10].map(|at| m[at].to_bits());
        let mut missed = 0u32;
        for step in 0..900u16 {
            let made = (f32::from(step % 30) * 0.0213 - 0.31, f32::from(step / 30) * 0.0197 - 0.29);
            let matrix = third(made);
            missed += u32::from(row(&third(read(&matrix))) != row(&matrix));
            let found = tilt_of_axes(&matrix, read(&matrix), (true, true));
            assert_eq!(row(&third(found.expect("a tilt"))), row(&matrix), "{made:?}");
        }
        assert!(missed > 100, "read back alone, {missed} of 900 differ");
        // A flier's are any it can fly at, far steeper than the ground.
        for step in 0..900u16 {
            let made = (f32::from(step % 30) * 0.0811 - 1.18, f32::from(step / 30) * 0.2071 - 3.01);
            let matrix = third(made);
            let found = tilt_of_axes(&matrix, read(&matrix), (true, true));
            assert_eq!(row(&third(found.expect("a tilt"))), row(&matrix), "flown {made:?}");
        }
        let mut soldier = [0.0f32; 16];
        for (at, bits) in [(8, 0xbd31_6880u32), (9, 0x3ca1_c8a8), (10, 0x3f7f_b5b1)] {
            soldier[at] = f32::from_bits(bits);
        }
        let found = tilt_of_axes(&soldier, read(&soldier), (true, true)).expect("a tilt");
        assert_eq!(row(&third(found)), row(&soldier), "the save's own");
        assert_ne!(row(&third(read(&soldier))), row(&soldier), "not as read back");
    }

    /// Hands `see` a record whose goal queue 0 holds `goals`.
    fn with_goals(goals: &[fields::Goal<'_>], see: &mut dyn FnMut(ComplexUnit<'_>)) {
        let mut bytes = encoded(goals);
        let goals = List::encode(goals, &mut bytes).unwrap();
        let queues = [fields::GoalQueue { goals, words: [0; 2], flag: 0 }];
        let mut outer = encoded(&queues);
        let mut record = ComplexUnit::blank();
        record.goal_queues = List::encode(&queues, &mut outer).unwrap();
        see(record);
    }

    /// A walker whose file's transformation the tables never made turns on from the heading that
    /// one reads back (as `liveprep-two`'s unit 02000014 does at tick 2,328), until its own is
    /// written; one the tables made keeps nothing apart.
    #[test]
    fn a_file_s_heading_is_read_back_until_the_first_turn() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut record = ComplexUnit::blank();
        (record.transformation[1], record.transformation[5]) = (0.962_839, -0.269_949);
        let back = crate::original::facing(&record.transformation).unwrap();
        world.face(id, back);
        world.restore_read_heading(index, &record);
        let unit = *world.unit(id).unwrap();
        assert_ne!(crate::motion::heading(unit.yaw).to_bits(), back.to_bits(), "not the tables'");
        assert_eq!(world.held_heading(&unit).to_bits(), back.to_bits(), "the file's");
        let mut written = record.transformation;
        written[1] = -crate::scalar::sin(unit.yaw);
        written[5] = crate::scalar::cos(unit.yaw);
        crate::save_record::turn_to_read(&mut written, back);
        assert_eq!(crate::original::facing(&written), Some(back), "a save's axes read it back");
        world.relocate(index, 5.6, 5.5);
        assert_eq!(world.unit(id).unwrap().kept_yaw, None, "written again");
        let made = crate::motion::heading(0.7);
        let (sine, cosine) = (crate::scalar::sin(0.7), crate::scalar::cos(0.7));
        (record.transformation[1], record.transformation[5]) = (-sine, cosine);
        world.unit_mut(index).yaw = 0.7;
        world.restore_read_heading(index, &record);
        let unit = *world.unit(id).unwrap();
        assert_eq!((unit.kept_yaw, world.held_heading(&unit)), (None, made), "the tables'");
    }

    /// A unit loads with the very axes of its file, whatever yaw they read back as: NeoEE turns
    /// points by them (005e1b48). Every heading round the turn, a horse's body's among them,
    /// living or dead; the yaw read back alone makes other axes for many.
    #[test]
    fn a_unit_loads_with_the_axes_of_its_file() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut record = ComplexUnit::blank();
        let mut others = 0u32;
        for step in 0..2_000u16 {
            let made = f32::from(step) * 0.003_14 - 3.139;
            world.unit_mut(index).yaw = made;
            let axes = world.placement(world.unit(id).unwrap());
            record.transformation[..12].copy_from_slice(&axes);
            let back = crate::original::facing(&record.transformation).unwrap();
            let unit = world.unit_mut(index);
            (unit.yaw, unit.alive) = (back, step % 2 == 0);
            let read = world.placement(world.unit(id).unwrap());
            others += u32::from(!crate::models::same_axes(&read, &record.transformation));
            world.restore_axes(index, &record);
            let loaded = world.placement(world.unit(id).unwrap());
            assert!(crate::models::same_axes(&loaded, &record.transformation), "{made}");
        }
        assert!(others > 50, "the yaw read back makes others: {others}");
        // Axes the tables never made are none of theirs: the heading read back stays.
        (record.transformation[1], record.transformation[5]) = (0.962_839, -0.269_949);
        let back = crate::original::facing(&record.transformation).unwrap();
        world.unit_mut(index).yaw = back;
        world.restore_axes(index, &record);
        assert_eq!(world.unit(id).unwrap().yaw, back, "the editor's");
    }

    /// A unit that has turned since its file was read, to just the heading the file's axes read
    /// back as, is written with the axes it turned to, as NeoEE writes the transformation it
    /// holds: the file's own would load as another yaw. Axes the tables never made, on a unit
    /// that has not turned, are written as they were.
    #[test]
    fn a_unit_turned_to_what_its_file_reads_back_is_written_with_its_own_axes() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut others = 0u32;
        for step in 0..2_000u16 {
            world.unit_mut(index).yaw = f32::from(step) * 0.003_14 - 3.139;
            let mut record = ComplexUnit::blank();
            let axes = world.placement(world.unit(id).unwrap());
            record.transformation[..12].copy_from_slice(&axes);
            let back = crate::original::facing(&record.transformation).unwrap();
            world.unit_mut(index).yaw = back;
            let turned = *world.unit(id).unwrap();
            let own = world.placement(&turned);
            others += u32::from(!crate::models::same_axes(&own, &record.transformation));
            world.save_pose_for_test(&turned, &mut record);
            assert!(crate::models::same_axes(&own, &record.transformation), "{back}");
        }
        assert!(others > 50, "the file's were others: {others}");
        let mut record = ComplexUnit::blank();
        (record.transformation[1], record.transformation[5]) = (0.962_839, -0.269_949);
        let editors = record.transformation;
        world.unit_mut(index).yaw = crate::original::facing(&editors).unwrap();
        world.keep_file_axes(index, &editors);
        let still = *world.unit(id).unwrap();
        world.save_pose_for_test(&still, &mut record);
        assert_eq!(record.transformation[..3], editors[..3], "the editor's");
        assert_eq!(record.transformation[4..7], editors[4..7], "the editor's");
    }

    /// A scenario's site with its waiting byte (`+0x345`) clear has begun as the game starts and
    /// sees its footprint; one with the byte set waits and sees nothing (005e191d).
    #[test]
    fn a_loaded_site_begins_unless_its_record_waits() {
        let mut fixture = Fixture::sized(40);
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].line_of_sight = 5.0;
        let mut world = fixture.world(2);
        for (waiting, x) in [(true, 30.5), (false, 50.5)] {
            let site = world.spawn_foundation(1, 4, (x, 40.5)).expect("a site");
            let index = world.index_of(site).expect("spawned");
            world.restore_begun(index, waiting);
            assert_eq!(world.unit(site).unwrap().begun, !waiting);
            let tile = world.unit(site).unwrap().tile();
            let seen = world.map().visibility(1, tile.0, tile.1);
            assert_eq!(seen > 0, !waiting, "its footprint");
        }
    }

    /// A site destroyed after it had begun lies in its footprint, seen by its owner still, in a
    /// game loaded as in the one saved; one destroyed as it waited to begin is seen by nobody
    /// (005ea210 asks `+0x345`, which 005e191d reads for a body too).
    #[test]
    fn a_fallen_site_loaded_is_seen_if_it_had_begun() {
        for waiting in [true, false] {
            let sites = || {
                let mut fixture = Fixture::sized(40);
                fixture.classes[4].unit_class = 2;
                fixture.classes[4].line_of_sight = 5.0;
                fixture
            };
            let (mut first, mut second) = (sites(), sites());
            let (mut played, mut loaded) = (first.world(2), second.world(2));
            let id = played.spawn_foundation(1, 4, (30.5, 40.5)).expect("a site");
            let index = played.index_of(id).expect("spawned");
            played.restore_begun(index, waiting);
            played.unit_mut(index).hit_points = 0;
            played.kill(index);
            let body = played.units()[crate::map::index(index)];
            let mut record = ComplexUnit::blank();
            played.save_pose_for_test(&body, &mut record);
            record.motion.flag_c = u8::from(waiting);
            assert_eq!(loaded.spawn_foundation(1, 4, (30.5, 40.5)).expect("a site"), id);
            loaded.lay_loaded_dead(id);
            loaded.restore_body(index, &record);
            let tile = body.tile();
            let seen = |world: &World<'_>| world.map().visibility(1, tile.0, tile.1);
            // One count is the exploring, which stays, and one the ruin seen.
            assert_eq!(seen(&played), 2 * u16::from(!waiting), "in play");
            assert_eq!(seen(&loaded), seen(&played), "and loaded, waiting: {waiting}");
        }
    }

    /// Auto waypoints at the head are the chain's with the goal they lead to; those behind a
    /// routed attack wait behind it and their goal in the queue; those behind a goal pushed
    /// over a walk leave the first in the queue; with nothing to lead to they are plain goals.
    #[test]
    fn a_queue_splits_at_its_auto_waypoints() {
        let waits = |goals: &[fields::Goal<'_>]| {
            let mut seen = Vec::new();
            let mut parts = Parts::default();
            with_goals(goals, &mut |record| {
                parts = parts_of(&record);
                seen = (1..u32::try_from(goals.len()).unwrap())
                    .filter(|at| parts.waits(*at))
                    .collect();
            });
            (parts, seen)
        };
        let (near, far) = (place(2.5, 2.5, 1), place(4.5, 4.5, 1));
        let (order, after) = (place(9.5, 9.5, 0), place(1.5, 1.5, 0));
        let (parts, seen) = waits(&[near, far, order, after]);
        assert_eq!((parts, seen), (Parts { first: 0, autos: 2, behind: false }, vec![3]));
        let (parts, seen) = waits(&[attack(7), near, far, order, after]);
        assert_eq!((parts, seen), (Parts { first: 1, autos: 2, behind: true }, vec![3, 4]));
        let (parts, seen) = waits(&[after, near, far, order, after]);
        assert_eq!((parts, seen), (Parts { first: 1, autos: 2, behind: false }, vec![1, 4]));
        assert_eq!(waits(&[near, far]), (Parts::default(), vec![1]), "leading nowhere");
        assert_eq!(waits(&[order, after]), (Parts::default(), vec![1]), "none of them");
    }

    /// The head walks its auto waypoints, the nearest first, toward the order they lead to, and
    /// keeps the clock of its last entry (`+0x0c`).
    #[test]
    fn a_walking_unit_goes_on_along_its_waypoints() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        world.step();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        let goals = [place(2.5, 2.5, 1), place(4.5, 4.5, 1), place(9.5, 9.5, 0)];
        with_goals(&goals, &mut |record| {
            assert!(world.resume_goal_head(index, &record, &List::EMPTY));
        });
        let unit = *world.unit(id).unwrap();
        assert_eq!(unit.goal.target, Target::location(2, 2), "the nearest");
        assert_eq!(unit.chain.tiles(), &[(4, 4), (2, 2)], "the nearest last");
        assert_eq!(unit.order_goal().target, Target::location(9, 9), "where they lead");
        assert!(unit.chain.routed(&Target::location(9, 9)), "routed already");
        assert_eq!(unit.goal_stamp, 70);
    }

    /// A scenario's units go on from their records before the first tick, no order given (005e191d
    /// stores the action, 005e6024 the goals): one saved in Idle beside a goal stands with it until
    /// its script leaves Idle, and one saved walking (8000) with no path to walk gives the move up
    /// and idles, where an order would have sent both on their way.
    #[test]
    fn a_scenario_s_units_go_on_without_an_order() {
        const WALKING: u16 = 8000;
        for action in [crate::behavior::action::IDLE, WALKING] {
            crate::behavior::tests::with_script_and(
                1,
                |_| {},
                |world| {
                    let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                    let index = world.index_of(id).unwrap();
                    assert_eq!(world.tick(), 0, "a scenario");
                    with_goals(&[place(12.5, 6.5, 0)], &mut |mut record| {
                        record.word_1dc_before = u32::from(action);
                        record.words_210[ComplexUnit::PHYSICS_AT] = 3;
                        assert!(world.resume_goal_head(index, &record, &List::EMPTY));
                        world.restore_state(index, &record, false);
                    });
                    let unit = *world.unit(id).unwrap();
                    assert_eq!((unit.action, unit.physics), (action, Physics::Stand));
                    assert!(unit.goal.is_some(), "the record's goal");
                    assert!(world.paths().queue().is_empty(), "no path asked for");
                    for _ in 0..20 {
                        world.step();
                    }
                    let unit = world.unit(id).unwrap();
                    assert_eq!(unit.action, crate::behavior::action::IDLE);
                    assert_eq!((unit.x, unit.y), (5.5, 6.5), "it went nowhere");
                },
            );
        }
    }

    /// A loaded attack's point is the origin until its GetDestination stores one, whether it
    /// heads the queue or waits behind the walk to it: its record holds none. A Pikeman of
    /// NeoEE's own save of a port game walked on past a comrade in its fight, too far from that
    /// point to give way, where the port's slid back from its target's tile.
    #[test]
    fn a_loaded_attack_points_at_the_origin() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let other = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
        world.step();
        let index = world.index_of(id).unwrap();
        for goals in [vec![attack(other)], vec![place(2.5, 2.5, 1), attack(other)]] {
            let unit = world.unit_mut(index);
            (unit.action, unit.approach) = (crate::behavior::action::IDLE, None);
            with_goals(&goals, &mut |record| {
                assert!(world.resume_goal_head(index, &record, &List::EMPTY));
            });
            let unit = *world.unit(id).unwrap();
            assert!(matches!(unit.order_goal().target, Target::Unit { id, .. } if id == other));
            assert_eq!(unit.approach, Some((0.0, 0.0)), "no point of its own yet");
        }
    }

    /// A loaded builder that acted once corrects that action with its next, however little the
    /// site had when its goal was read (0060bf56): on a Temple at 35 hit points NeoEE adds 8,
    /// twice 14 less the 20 kept, where the port added 14. One that never acted keeps nothing.
    #[test]
    fn a_loaded_builder_corrects_its_first_action() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let site = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let id = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        world.step();
        let [at, index] = [site, id].map(|id| world.index_of(id).unwrap());
        world.unit_mut(at).hit_points = 1;
        for (flags, held) in
            [([1, 0], (true, false)), ([1, 1], (true, true)), ([0, 1], (false, false))]
        {
            world.unit_mut(index).action = crate::behavior::action::IDLE;
            let build = GoalFields::BuildRepair { target: site, flags, word: 20, flag: 0 };
            with_goals(&[goal(build, 4)], &mut |record| {
                assert!(world.resume_goal_head(index, &record, &List::EMPTY));
            });
            let Target::Build { work, .. } = world.unit(id).unwrap().goal.target else {
                panic!("a build goal")
            };
            assert_eq!((work.counted, work.smoothed, work.first), (held.0, held.1, 20));
        }
    }

    /// The order a flier steers by (`+0x268`) reads back as the original's words for it: 0 a
    /// right turn, 1 a left, 5 toward, and writes back the same; another word, or any word of a
    /// unit that does not fly, gives none.
    #[test]
    fn a_flier_takes_back_the_way_it_turned() {
        let airplane = crate::air_dispatch::AIRPLANE;
        for (word, bank) in [(0, 1), (1, 2), (5, 0)] {
            assert_eq!(bank_of(airplane, word), Some(bank), "word {word}");
            assert_eq!(bank_word(bank), word, "and back");
        }
        assert_eq!(bank_of(crate::physics::AIR_ANIMAL, 1), Some(2), "an eagle too");
        assert_eq!(bank_of(airplane, 3), None, "no order");
        assert_eq!(bank_of(5, 0), None, "a land unit does not steer so");
    }

    /// A scenario's unit whose record turns turns on from the first tick, its rate running down
    /// (as eight of the user's campaign scenarios have them); once the game runs, the record is
    /// taken with the rest of a saved unit's state instead.
    #[test]
    fn a_scenario_s_unit_turns_as_its_record_does() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut record = ComplexUnit::blank();
        record.orientations[0] = [1.0, 1.0, 1.0];
        record.words_210[ComplexUnit::SPEED_AT] = 0.25f32.to_bits();
        world.restore_motion(index, &record);
        let unit = *world.unit(id).unwrap();
        assert_eq!((unit.yaw_rate, unit.speed), (1.0, 0.25), "the record's");
        assert_eq!(unit.attitude.pitch_rate, 0.0, "a walker has no pitch rate");
        record.orientations[0][0] = f32::NAN;
        world.restore_motion(index, &record);
        assert_eq!(world.unit(id).unwrap().yaw_rate, 1.0, "no number changes nothing");
        world.step();
        record.orientations[0][0] = 0.75;
        let before = world.unit(id).unwrap().yaw_rate;
        world.restore_motion(index, &record);
        assert_eq!(world.unit(id).unwrap().yaw_rate, before, "only before the first tick");
    }

    /// A gun a file stands level on a slope stays level until its first step: NeoEE kept the
    /// identity a battle's file gave its tanks (`+0x130` 1, 0, 0; 0, 1, 0; 0, 0, 1 at tick 1, on
    /// ground that pitched them by 0.37 at their first turn), and a tank turning beside another
    /// was not pushed by it. One the file tilts with the ground, or by itself, stands so too.
    #[test]
    fn a_unit_stands_as_its_file_tilts_it() {
        let mut fixture = Fixture::new();
        fixture.classes[1].tilts = (true, true);
        #[allow(clippy::cast_precision_loss, reason = "small vertex indices")]
        fixture.shape(|_, y| y as f32 * 0.5);
        let mut world = fixture.world(3);
        let gun = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(gun).unwrap();
        let ground = world.land_tilt(world.unit(gun).unwrap());
        assert!(ground.0 > 0.1, "a slope: {ground:?}");
        let mut record = ComplexUnit::blank();
        for (tilt, held) in [((0.0, 0.0), true), (ground, false), ((0.25, -0.5), true)] {
            let rows = crate::models::oriented(0.0, tilt.0, tilt.1, [5.5, 5.5, 0.0]);
            record.transformation[..12].copy_from_slice(&rows);
            if tilt == (0.0, 0.0) {
                for at in [1, 2, 4, 6, 8, 9] {
                    record.transformation[at] = 0.0;
                }
            }
            world.unit_mut(index).held_tilt = None;
            world.restore_tilt(index, &record);
            let placed = world.unit(gun).unwrap().held_tilt;
            world.unit_mut(index).held_tilt = None;
            world.restore_heading(index, &record);
            let unit = *world.unit(gun).unwrap();
            assert_eq!(unit.held_tilt.is_some(), held, "{tilt:?}");
            assert_eq!(placed, unit.held_tilt, "a scenario's unit as a saved game's");
            let shown = world.placement(&unit);
            for at in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
                let (is, was) = (shown[at], record.transformation[at]);
                assert!((is - was).abs() < 1.0e-4, "{tilt:?} {at}: {is} for {was}");
            }
        }
        // The yaw a save keeps beside the transformation it made comes back to the bit, whether
        // the unit stands as the ground tilts it or not (an animal of a played save: 0.29124483
        // came back as the 0.29125 its axes read).
        for yaw in [0.291_244_83, 2.560_250_3, -1.234_567_8] {
            for tilt in [None, Some((0.0, 0.0)), Some((0.25, -0.5))] {
                world.unit_mut(index).yaw = yaw;
                world.unit_mut(index).held_tilt = tilt;
                let made = *world.unit(gun).unwrap();
                let rows = world.placement(&made);
                record.transformation[..12].copy_from_slice(&rows);
                record.orientations[1] = [yaw, 0.0, 0.0];
                let read = crate::original::facing(&record.transformation).unwrap();
                (world.unit_mut(index).yaw, world.unit_mut(index).held_tilt) = (read, None);
                world.restore_heading(index, &record);
                assert_eq!(world.unit(gun).unwrap().yaw, yaw, "{tilt:?}");
            }
        }
        // Axes a hair from any the tables make load as the tilt nearest them; written, they load
        // as the very same unit, the ground's tilt as the ground's (NeoEE's saves hold such, and
        // came back with their held tilt lost).
        for tilt in [ground, (0.0, 0.0), (0.25, -0.5)] {
            let rows = crate::models::oriented(0.7, tilt.0, tilt.1, [5.5, 5.5, 0.0]);
            record.transformation[..12].copy_from_slice(&rows);
            record.transformation[2] += 1.0e-6;
            record.orientations[1] = [0.0; 3];
            let mut loaded = [(0.0, None); 2];
            for state in &mut loaded {
                let read = crate::original::facing(&record.transformation).unwrap();
                (world.unit_mut(index).yaw, world.unit_mut(index).held_tilt) = (read, None);
                world.restore_heading(index, &record);
                let unit = *world.unit(gun).unwrap();
                *state = (unit.yaw, unit.held_tilt);
                record.transformation[..12].copy_from_slice(&world.placement(&unit));
                record.orientations[1] = [unit.yaw, 0.0, 0.0];
            }
            assert_eq!(loaded[0], loaded[1], "{tilt:?}: the same after a save");
        }
        world.unit_mut(index).yaw = 0.0;
        world.relocate(index, 5.5, 5.5);
        assert_eq!(world.land_tilt(world.unit(gun).unwrap()), ground, "the ground's once it steps");
    }

    /// A scenario's helicopter stands at its record's height with its record's cruise altitude,
    /// not at the lift a new one takes: NeoEE, given a medic helicopter (object 230) recorded on
    /// the ground, planned its first flight from there, its points 1.2223² apart on the ground
    /// (0061d72c's 87.281425, 60.364426 from 88.5, 59.5 toward 72.5, 70.85). A walker's record
    /// changes neither.
    #[test]
    fn a_scenario_s_helicopter_keeps_its_recorded_height() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 7;
        fixture.classes[1].flight.height = 1.9;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let walker = world.spawn(1, 2, 7.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let lifted = *world.unit(id).unwrap();
        assert!(lifted.z >= 1.9 && lifted.attitude.altitude >= 1.9, "lifted as it is made");
        let mut record = ComplexUnit::blank();
        record.transformation[11] = 0.25;
        record.words_210[ComplexUnit::ALTITUDE_AT] = 0.5f32.to_bits();
        world.restore_hover(index, &record);
        let unit = world.unit(id).unwrap();
        assert_eq!((unit.z, unit.attitude.altitude), (0.25, 0.5), "as recorded");
        let before = *world.unit(walker).unwrap();
        world.restore_hover(world.index_of(walker).unwrap(), &record);
        let after = world.unit(walker).unwrap();
        assert_eq!((after.z, after.attitude.altitude), (before.z, before.attitude.altitude));
    }

    /// A scenario's flier keeps the orientation its record holds, 0 from the editor, beside the
    /// heading its transformation shows: its next step starts there. One whose record's
    /// orientation makes its transformation keeps nothing apart, and a walker never does.
    #[test]
    fn a_scenario_s_flier_starts_from_its_recorded_orientation() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 7;
        let mut world = fixture.world(1);
        let flier = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let walker = world.spawn(1, 2, 7.5, 6.5, None).unwrap();
        let mut record = ComplexUnit::blank();
        for (id, orientation, kept) in
            [(flier, 0.0, Some(0.0)), (flier, 0.5, None), (walker, 0.0, None)]
        {
            let index = world.index_of(id).unwrap();
            (world.unit_mut(index).yaw, world.unit_mut(index).kept_yaw) = (0.5, None);
            let shown = crate::flight::kept_heading(world.unit(id).unwrap());
            world.unit_mut(index).yaw = shown;
            record.orientations[1] = [orientation, 0.0, 0.0];
            world.restore_orientation(index, &record);
            let unit = world.unit(id).unwrap();
            assert_eq!(unit.kept_yaw, kept, "{orientation}");
            assert!((unit.yaw - 0.5).abs() < 1.0e-3, "it stands as it stood");
        }
    }

    /// A complex unit saved at no hit points is a body in its record's death action, which its
    /// rot goes on from; the crowding count is the record's.
    #[test]
    fn a_body_lies_where_it_was() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.lay_loaded_dead(id);
        let body = world.units()[crate::map::index(index)];
        assert_eq!((body.alive, body.hit_points, body.corpse), (false, 0, crate::death::BODY));
        assert_eq!(body.action, crate::death::DYING);
        let mut record = ComplexUnit::blank();
        record.word_1dc_before = u32::from(crate::death::UNIT_ROTTING);
        record.words_210[ComplexUnit::PHYSICS_AT] = 6;
        world.unit_mut(index).rot = 100;
        world.restore_body(index, &record);
        let body = world.units()[crate::map::index(index)];
        assert_eq!((body.action, body.physics), (crate::death::UNIT_ROTTING, Physics::Hold));
        (0..5).for_each(|_| world.step());
        assert!(world.unit(id).is_none_or(|u| u.corpse == 0), "rotted away");
    }

    /// A living unit whose record names the crash, which only the dying hold, keeps its own physics
    /// action, on the map and off it; it takes any other.
    #[test]
    fn no_living_unit_takes_the_crash_from_its_record() {
        for held in [false, true] {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(1);
            let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let unit = world.unit_mut(index);
            (unit.held, unit.physics) = (held, Physics::Stand);
            unit.action = crate::behavior::action::IDLE;
            let unit = world.units()[crate::map::index(index)];
            let mut record = ComplexUnit::blank();
            for (word, taken) in [(2, Physics::Stand), (6, Physics::Hold), (7, Physics::Stand)] {
                record.words_210[ComplexUnit::PHYSICS_AT] = word;
                let state = world.state_of(&unit, &record);
                let mut after = unit;
                state.give(&mut after);
                assert_eq!(after.physics, taken, "{word}");
                assert!(!after.crashing(), "the living do not crash");
            }
        }
    }

    /// A two-tile building's body that has shaken more than half a tile from its middle is loaded on
    /// the tile it was placed by, and every lookup holds it there: placed living at (6.88, 6.69),
    /// its corner would round to (6, 6), but the building stood about (6, 6), its corner (5, 5).
    #[test]
    fn a_shaken_body_is_loaded_on_its_building_s_tile() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 2;
        fixture.classes[1].tile_size = 2;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 6.88, 6.69, None).unwrap();
        let index = world.index_of(id).unwrap();
        assert_eq!(world.anchor(&world.units()[crate::map::index(index)]), (6, 6), "as living");
        world.lay_loaded_dead(id);
        let body = world.units()[crate::map::index(index)];
        assert_eq!((body.x, body.y, body.alive), (6.88, 6.69, false), "where it lay");
        assert_eq!(world.anchor(&body), (5, 5), "its building's corner");
        world.check_lookups();
    }

    /// A building's body saved in WaitForGarrisonCost, where `ChooseRally` left it, stays there and
    /// sinks on if its record's physics word is 2, and lies still under any other; one saved in
    /// Dying takes the word its record holds.
    #[test]
    fn a_body_in_an_action_of_the_living_keeps_no_word_of_it() {
        let cases = [
            (12008, 2, Physics::Stand, true),
            (12008, 6, Physics::Hold, false),
            (crate::death::DYING, 6, Physics::Hold, true),
        ];
        for (action, word, taken, sinks) in cases {
            let mut fixture = Fixture::new();
            fixture.classes[1].unit_class = 2;
            let mut world = fixture.world(1);
            let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).physics = Physics::Stand;
            world.lay_loaded_dead(id);
            let mut record = ComplexUnit::blank();
            record.word_1dc_before = u32::from(action);
            record.words_210[ComplexUnit::PHYSICS_AT] = word;
            world.restore_body(index, &record);
            let body = world.units()[crate::map::index(index)];
            assert_eq!((body.action, body.physics), (action, taken), "{action}");
            assert_eq!(crate::death::sinks_on(&body), sinks, "{action} under {word}");
        }
    }

    /// A building a map holds at no hit points in Idle, or in no action, stands in Idle for good:
    /// it neither sinks nor draws, as one in Dying does with two draws a tick.
    #[test]
    fn a_ruin_a_map_holds_in_idle_stands() {
        let mut drawn = [0u32; 3];
        let cases = [(5000, true), (0, true), (crate::death::DYING, false)];
        for (draws, (action, stands)) in drawn.iter_mut().zip(cases) {
            let mut fixture = Fixture::new();
            // Unarmed, as scenery is: an armed one's update steps its animation, with its draws.
            (fixture.classes[1].unit_class, fixture.classes[1].attack) = (2, 0.0);
            let mut world = fixture.world(1);
            let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.lay_loaded_dead(id);
            let mut record = ComplexUnit::blank();
            record.word_1dc_before = u32::from(action);
            record.words_210[ComplexUnit::PHYSICS_AT] = u32::from(Physics::Stand.code());
            world.restore_body(index, &record);
            let laid = world.units()[crate::map::index(index)];
            let mut replay = rts_engine::random::Random::with_state(world.random_state());
            (0..5).for_each(|_| world.step());
            let body = *world.unit(id).expect("still there");
            assert!(!body.alive && body.corpse > 0, "a body");
            let still = (body.x, body.y, body.z) == (laid.x, laid.y, laid.z);
            assert_eq!(still, stands, "{action}: where it was");
            while replay.state() != world.random_state() && *draws < 100 {
                replay.fraction();
                *draws += 1;
            }
            assert_eq!(body.action == crate::behavior::action::IDLE, stands, "{action}");
        }
        // Each tick has draws of its own; the sinking one adds two.
        assert_eq!(drawn, [drawn[0], drawn[0], drawn[0] + 10], "two more a tick");
    }

    /// A ship saved as it sank goes on from its tip, its rate and its height: written from the
    /// world and read by a second world, its body is as the first's, and ten ticks later still.
    /// Read level, a frigate's wreck went under twelve ticks after NeoEE's.
    #[test]
    fn a_sinking_ship_sinks_on_from_its_saved_tip() {
        let ships = || {
            let mut fixture = Fixture::new();
            let own = &mut fixture.classes[1];
            (own.unit_class, own.maximum_velocity) = (14, 2.0);
            (own.angular_acceleration, own.model_scale) = (1.0, 1.0);
            fixture
        };
        let (mut first, mut second) = (ships(), ships());
        let (mut played, mut loaded) = (first.world(1), second.world(1));
        let id = played.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = played.index_of(id).unwrap();
        played.unit_mut(index).hit_points = 0;
        played.kill(index);
        (0..20).for_each(|_| played.sink_step(index));
        let body = played.units()[crate::map::index(index)];
        assert!(body.attitude.pitch > 0.05 && body.attitude.pitch_rate > 0.0, "tipping");
        let mut record = ComplexUnit::blank();
        played.save_pose_for_test(&body, &mut record);
        assert_eq!(loaded.spawn(1, 1, 3.5, 3.5, None).unwrap(), id, "the same ship");
        loaded.lay_loaded_dead(id);
        loaded.restore_body(index, &record);
        loaded.restore_kept(index, &record);
        let state = |world: &World<'_>| {
            let unit = world.units()[crate::map::index(index)];
            let held = [unit.attitude.pitch_rate, unit.z];
            (crate::scalar::sin(unit.attitude.pitch).to_bits(), held.map(f32::to_bits))
        };
        assert_eq!(state(&loaded), state(&played), "as it was saved");
        for _ in 0..10 {
            played.sink_step(index);
            loaded.sink_step(index);
        }
        assert_eq!(state(&loaded), state(&played), "sinking on alike");
    }

    /// An airplane saved as it dived crashes on from its saved dive (0054b540 reads the forward
    /// axis, `+0x220` and `+0x184`): written from the world and read by a second world, its body
    /// has the very axes, roll and rates of the first's, and is where the first's is each tick
    /// after. Read level from `+0x18c`, a fighter of ten-seat game 1305 flew 0.075 tiles a tick
    /// where NeoEE's fell nearly straight, 0.023 (its first tick after the load).
    #[test]
    fn a_crashing_airplane_dives_on_from_its_saved_dive() {
        let planes = || {
            let mut fixture = Fixture::sized(64);
            let own = &mut fixture.classes[1];
            (own.unit_class, own.maximum_velocity) = (3, 1.05);
            (own.angular_acceleration, own.maximum_angular_velocity) =
                (core::f32::consts::FRAC_PI_4, 0.698_132);
            own.flight.bank = 1.0;
            fixture
        };
        for (yaw_rate, fallen) in [(-0.349_065_87, 25), (0.2, 25), (0.0, 25), (-0.1, 4), (0.5, 1)] {
            let (mut first, mut second) = (planes(), planes());
            let (mut played, mut loaded) = (first.world(1), second.world(1));
            let id = played.spawn(1, 1, 64.5, 64.5, None).unwrap();
            let index = played.index_of(id).unwrap();
            let flying = played.unit_mut(index);
            (flying.yaw, flying.yaw_rate, flying.speed) = (1.89, yaw_rate, 1.05);
            (flying.z, flying.hit_points) = (3.0, 0);
            played.kill(index);
            (0..fallen).for_each(|_| played.airplane_crash_step(index));
            let body = played.units()[crate::map::index(index)];
            assert!(body.attitude.pitch < 0.0 && body.z > 0.5, "diving");
            let mut record = ComplexUnit::blank();
            played.save_pose_for_test(&body, &mut record);
            // What the flight wrote last, level: no part of the crash.
            record.orientations[1][1] = 0.0;
            assert_eq!(loaded.spawn(1, 1, body.x, body.y, None).unwrap(), id, "the same airplane");
            loaded.unit_mut(index).yaw = crate::original::facing(&record.transformation).unwrap();
            loaded.lay_loaded_dead(id);
            loaded.restore_body(index, &record);
            loaded.restore_kept(index, &record);
            let state = |world: &World<'_>| {
                let unit = world.units()[crate::map::index(index)];
                let roll = crate::airplane_crash::roll_words(world, &unit).expect("it crashes");
                let held = [unit.x, unit.y, unit.z, unit.speed, unit.attitude.pitch_rate];
                (world.placement(&unit).map(f32::to_bits), held.map(f32::to_bits), roll)
            };
            assert_eq!(state(&loaded), state(&played), "as it was saved, {yaw_rate}");
            for tick in 0..10 {
                played.airplane_crash_step(index);
                loaded.airplane_crash_step(index);
                assert_eq!(state(&loaded), state(&played), "{tick} ticks on, {yaw_rate}");
            }
        }
    }

    /// A body goes on with the countdowns it died with: written from the world and read by a
    /// second world, they are the first's. An animal's target scan, millions of milliseconds, read
    /// as 0 made its body a threat to the computer players' gatherers (004660b9).
    #[test]
    fn a_body_keeps_its_countdowns() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let (mut played, mut loaded) = (first.world(1), second.world(1));
        let id = played.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = played.index_of(id).unwrap();
        let unit = played.unit_mut(index);
        (unit.reload_milliseconds, unit.scan_milliseconds) = (350, 4_325_000);
        unit.timer_milliseconds = 1_250;
        unit.hit_points = 0;
        played.kill(index);
        let countdowns = |world: &World<'_>| {
            let unit = world.units()[crate::map::index(index)];
            (unit.reload_milliseconds, unit.scan_milliseconds, unit.timer_milliseconds)
        };
        assert_eq!(countdowns(&played).1, 4_325_000, "death leaves the scan");
        let body = played.units()[crate::map::index(index)];
        let mut record = ComplexUnit::blank();
        played.save_pose_for_test(&body, &mut record);
        assert_eq!(loaded.spawn(1, 1, 3.5, 3.5, None).unwrap(), id, "the same unit");
        loaded.lay_loaded_dead(id);
        loaded.restore_body(index, &record);
        loaded.restore_kept(index, &record);
        assert_eq!(countdowns(&loaded), countdowns(&played), "as it was saved");
    }

    /// Every class's Dying entry leaves physics action 2 in its record, but only a flier's body
    /// crashes by it: a ship saved as it sank sinks on and a soldier's lies, each shown without
    /// a panic, and a helicopter falls on.
    #[test]
    fn only_a_flier_s_body_takes_up_its_crash() {
        for (unit_class, crashes) in [(14, false), (5, false), (7, true)] {
            let mut fixture = Fixture::new();
            fixture.classes[1].unit_class = unit_class;
            let mut world = fixture.world(1);
            let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.lay_loaded_dead(id);
            let mut record = ComplexUnit::blank();
            record.word_1dc_before = u32::from(crate::death::DYING);
            record.words_210[ComplexUnit::PHYSICS_AT] = 2;
            world.restore_body(index, &record);
            let body = world.units()[crate::map::index(index)];
            assert_eq!(body.crashing(), crashes, "unit class {unit_class}");
            let shown = crate::flight::shown_attitude(&body, world.class_of(&body));
            assert!(shown.0.is_finite() && shown.1.is_finite(), "shown");
            (0..20).for_each(|_| world.step());
        }
    }
}

//! A unit's moving parts (`notes/rendering.md` 10.6.2): the nodes of its graphic's model that
//! turn on their own, as `FillRenderRecord_00502622` copies their angles into the render record
//! and `DrawRenderRecord_0050b4ac` sets them before the model's transformations are prepared.
//! Presentation only: the simulation keeps the turrets' angles and a gate's opening, and the
//! spinning parts' and the wheels' are kept here.
//!
//! - **Turrets** (`turret_...`, with case; the record's `+0x6c` and `+0x7c`): the simulation's
//!   angle (`EEComplexUnit+0x204`), `SetOrientationYPR(angle, 0, 0)` **[sure]**.
//! - **Spinning parts** ([`crate::orbitals`]; `+0x8c`, `+0x9c`): likewise about the vertical,
//!   stepped by `FUN_005fe930` **[sure]**.
//! - **Wheels** (`EEIsWheelModel` 0062890f: a name starting `wheel`, any case; `+0xac`, `+0xbc`):
//!   `SetOrientationYPR(0, angle, 0)`, a turn about the model's x axis **[sure]**. A wheel's radius
//!   is half the height of its first frame's box (`EEWheel` 006288a2: `GEBoundingBox+0x1c`, the
//!   z extent `ComputeDimensions` 10026a90 writes, times 0.5).
//! - **A gate's door** (`+0x147`, `+0x108`): the first child of a post's model is moved by its own
//!   frame's translation times minus how far the gate stands open, so it slides into the post.
//!
//! `EEGraphicObject::CollectParts` (004d1ad4) lists them from the graphic's base model, each node
//! before its children: a turret first, else a spinning part, else a wheel. A unit that changes
//! its graphic keeps its angles by their order in the lists (`FUN_005f1463`).

use crate::model::Own;
use crate::orbitals::{ORBITALS_MAX, Spinners, is_orbital};
use game::units::Unit;
use game::world::World;
use model::Model;

/// A model's turrets and wheels kept at most (the user's models hold five and eight).
pub const TURRETS_MAX: usize = game::turrets::TURRETS_MAX;
pub const WHEELS_MAX: usize = 16;
/// A model's moving parts at most.
const PARTS_MAX: usize = TURRETS_MAX + ORBITALS_MAX + WHEELS_MAX;
/// The wheels' prefix (`009424e4`, built from 008b63a4 by 0062887a) and the turrets' (008298e8).
const WHEEL: &[u8] = b"wheel";
const TURRET: &[u8] = b"turret_";
/// The share of its speed below which a unit's wheels stand (`_DAT_00833a68`).
const ROLL_LEAST: f32 = 0.1;
/// The radius at or under which a wheel does not turn (`_DAT_0082b140`, `_DAT_00827ac0`).
const RADIUS_LEAST: f32 = f32::from_bits(0x38d1_b717);
/// The wheel's wrap: below −π (`_DAT_0082ace0`), π is added (`_DAT_00828020`), not a whole turn
/// as the spinning parts add: a wheel looks the same after half of one.
const HALF_TURN: f32 = f32::from_bits(0x4049_0fdb);
/// The most half turns one step takes back: a wheel turned further is let be.
const WRAPS_MAX: u32 = 64;

/// The unit classes whose update steps their spinning parts (the callers of `FUN_005fe930`):
/// airplanes (3), ships (4), helicopters (7), priests (13, 14, 26), helicopter transports (17)
/// and buildings (2, 19, 21, 24). Land units' stand still, and a gate has its own update.
const SPIN_CLASSES: [i32; 11] = [2, 3, 4, 7, 13, 14, 17, 19, 21, 24, 26];
/// Those whose update turns their wheels (the callers of `FUN_006054ad`): `EEUCLand`'s, unless
/// the world's player owns the unit, and the land transport.
const LAND_CLASSES: [i32; 4] = [5, 8, 15, 23];
const LAND_TRANSPORT: i32 = 16;

const _: () = assert!(PARTS_MAX < u8::MAX as usize && ROLL_LEAST > 0.0);

/// Which list a node is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Turret,
    Orbital,
    Wheel,
}

/// The list `CollectParts` puts a node named `name` on.
fn sort_of(name: &[u8]) -> Option<Sort> {
    let wheel = name.len() >= WHEEL.len() && name[..WHEEL.len()].eq_ignore_ascii_case(WHEEL);
    let sort = match name {
        _ if name.starts_with(TURRET) => Some(Sort::Turret),
        _ if is_orbital(name) => Some(Sort::Orbital),
        _ if wheel => Some(Sort::Wheel),
        _ => None,
    };
    assert!(sort != Some(Sort::Wheel) || wheel, "a wheel by its name");
    assert!(sort.is_some() || !name.starts_with(TURRET), "every turret is one");
    sort
}

/// How far a unit's wheels roll: its speed in tiles a second, its top speed, and its rate of
/// turn and the fastest it turns, in radians a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rolling {
    pub speed: f32,
    pub top_speed: f32,
    pub yaw_rate: f32,
    pub top_yaw_rate: f32,
}

impl Rolling {
    /// The tiles a second its wheels run over the ground (`FUN_00628935`): the top speed times
    /// the larger share of its speed and of its rate of turn, each over the fastest it goes
    /// (`stats+0xd0`, `stats+0xcc`); 0 under a tenth, and for a unit that cannot move.
    fn travel(&self) -> f32 {
        let share = |value: f32, top: f32| (1.0 / top) * value.abs();
        let (along, round) =
            (share(self.speed, self.top_speed), share(self.yaw_rate, self.top_yaw_rate));
        // The larger as the original picks it: the turn's unless the speed's is above it.
        let share = if round < along { along } else { round };
        let travel = if share >= ROLL_LEAST { self.top_speed * share } else { 0.0 };
        assert!(travel >= 0.0 || self.top_speed < 0.0 || travel.is_nan(), "{travel} along");
        if travel.is_finite() { travel } else { 0.0 }
    }
}

/// One unit's moving parts as they stand: every angle in its list's order, and the wheels' radii.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moving {
    pub turrets: [f32; TURRETS_MAX],
    pub spinners: Spinners,
    wheels: [f32; WHEELS_MAX],
    radii: [f32; WHEELS_MAX],
    counts: (u8, u8),
    /// How far a gate's post stands open, 0 to 1; 0 for anything else.
    pub open: f32,
}

impl Moving {
    /// A unit without moving parts.
    pub const NONE: Moving = Moving {
        turrets: [0.0; TURRETS_MAX],
        spinners: Spinners::NONE,
        wheels: [0.0; WHEELS_MAX],
        radii: [0.0; WHEELS_MAX],
        counts: (0, 0),
        open: 0.0,
    };

    /// The parts of `root`, a graphic's base model, at rest.
    pub fn of(root: &Model<'_>) -> Moving {
        let mut moving = Moving { spinners: Spinners::of(root), ..Moving::NONE };
        crate::orbitals::collect(root, &mut |node| {
            let (turrets, wheels) = moving.counts;
            match sort_of(node.name) {
                Some(Sort::Turret) if usize::from(turrets) < TURRETS_MAX => {
                    moving.counts.0 += 1;
                }
                Some(Sort::Wheel) if usize::from(wheels) < WHEELS_MAX => {
                    let height = match node.bounds(0) {
                        Some([least, most]) if node.frames > 0 => most[2] - least[2],
                        _ => 0.0,
                    };
                    moving.radii[usize::from(wheels)] = height * 0.5;
                    moving.counts.1 += 1;
                }
                _ => {}
            }
        });
        assert!(moving.radii.iter().all(|r| r.is_finite()), "sizes are numbers");
        assert!(moving.wheels.iter().all(|a| *a == 0.0), "at rest");
        moving
    }

    /// Whether it has no part that moves and no door.
    pub fn is_still(&self) -> bool {
        let still = self.counts == (0, 0) && self.spinners.count() == 0 && self.open == 0.0;
        assert!(!still || self.counts.1 == 0, "no wheels");
        assert!((0.0..=1.0).contains(&self.open), "a share open");
        still
    }

    /// The same unit with `graphic`'s parts, keeping the angles of the parts of the same place
    /// in their lists (`FUN_005f1463`); the turrets' are the simulation's.
    pub fn changed(&self, graphic: &Moving) -> Moving {
        let mut made = Moving { open: self.open, turrets: self.turrets, ..*graphic };
        let kept = usize::from(self.counts.1.min(graphic.counts.1));
        made.wheels[..kept].copy_from_slice(&self.wheels[..kept]);
        made.spinners.take_angles(&self.spinners);
        assert_eq!(made.counts, graphic.counts, "the new graphic's parts");
        assert!(kept <= WHEELS_MAX, "a bounded list");
        made
    }

    /// The wheels' step over `seconds` for a unit drawn at `scale` (`FUN_00628935`): each turns
    /// back by the distance rolled over its radius.
    pub fn roll(&mut self, rolling: &Rolling, scale: f32, seconds: f32) {
        assert!(seconds >= 0.0 && seconds.is_finite(), "time runs forward");
        let count = usize::from(self.counts.1);
        assert!(count <= WHEELS_MAX, "a bounded list");
        let travel = if count == 0 { 0.0 } else { rolling.travel() };
        if travel == 0.0 {
            return;
        }
        for (angle, radius) in self.wheels[..count].iter_mut().zip(&self.radii[..count]) {
            let radius = scale * radius;
            if radius.abs() <= RADIUS_LEAST || !radius.is_finite() {
                continue;
            }
            *angle -= travel * seconds / radius;
            for _ in 0..WRAPS_MAX {
                if *angle >= -HALF_TURN {
                    break;
                }
                *angle += HALF_TURN;
            }
        }
    }

    /// The parts' step over `seconds` for a unit of `world`, as its class's update steps them, and
    /// its turrets and door as the simulation has them.
    pub fn follow(&mut self, world: &World<'_>, unit: &Unit, seconds: f32) {
        assert!(unit.id != 0, "a unit of the world");
        let Some(class) = world.class(unit.class) else { return };
        self.turrets = unit.turret_angles;
        self.open = world.door_open(unit);
        let steps = seconds > 0.0 && seconds.is_finite();
        if steps && SPIN_CLASSES.contains(&class.unit_class) {
            self.spinners.step(seconds);
        }
        let lands = LAND_CLASSES.contains(&class.unit_class) && unit.owner != 0;
        if steps && (lands || class.unit_class == LAND_TRANSPORT) && unit.wheels_free() {
            let stats = world.kind(unit.owner, unit.class);
            let rolling = Rolling {
                speed: unit.speed,
                top_speed: stats.maximum_velocity,
                yaw_rate: unit.yaw_rate,
                top_yaw_rate: stats.maximum_angular_velocity,
            };
            self.roll(&rolling, unit.scale, seconds);
        }
        assert!((0.0..=1.0).contains(&self.open), "a share open");
    }

    /// The wheels' angles.
    pub fn wheels(&self) -> &[f32] {
        &self.wheels[..usize::from(self.counts.1)]
    }
}

/// The moving nodes of one model, found by walking it, for a draw to ask node by node. A node is
/// known by its name's place in the model's file, since a cannon's wheels share one name.
#[derive(Clone, Copy, Debug)]
pub struct Parts<'m> {
    found: [(&'m [u8], Sort, u8); PARTS_MAX],
    count: u8,
    door: Option<&'m [u8]>,
}

impl<'m> Parts<'m> {
    /// The moving nodes of `root` for a unit whose parts stand as `moving`.
    pub fn of(root: &Model<'m>, moving: &Moving) -> Parts<'m> {
        let mut parts = Parts { found: [(&[], Sort::Wheel, 0); PARTS_MAX], count: 0, door: None };
        if moving.open > 0.0 && root.children > 0 {
            parts.door = Some(root.child(0).name);
        }
        let mut counts = [0u8; 3];
        crate::orbitals::collect(root, &mut |node| {
            let Some(sort) = sort_of(node.name) else { return };
            let (place, room) = match sort {
                Sort::Turret => (&mut counts[0], TURRETS_MAX),
                Sort::Orbital => (&mut counts[1], ORBITALS_MAX),
                Sort::Wheel => (&mut counts[2], WHEELS_MAX),
            };
            if usize::from(*place) < room {
                parts.found[usize::from(parts.count)] = (node.name, sort, *place);
                parts.count += 1;
                *place += 1;
            }
        });
        assert!(usize::from(parts.count) <= PARTS_MAX, "a bounded list");
        assert!(parts.door.is_none() || root.children > 0, "a door is a child");
        parts
    }

    /// `node`'s own turn or slide with the parts standing as `moving`.
    pub fn own(&self, moving: &Moving, node: &Model<'_>) -> Option<Own> {
        let same = |name: &[u8]| core::ptr::eq(name, node.name);
        if self.door.is_some_and(same) {
            return Some(Own::Slide(-moving.open));
        }
        let (_, sort, at) =
            self.found[..usize::from(self.count)].iter().find(|(name, _, _)| same(name))?;
        let at = usize::from(*at);
        match sort {
            Sort::Turret => Some(Own::Yaw(moving.turrets[at])),
            Sort::Orbital => moving.spinners.angle(at).map(Own::Yaw),
            Sort::Wheel => moving.wheels().get(at).copied().map(Own::Pitch),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    fn cart() -> Moving {
        let mut moving = Moving::NONE;
        moving.counts = (0, 2);
        (moving.radii[0], moving.radii[1]) = (0.5, 0.25);
        moving
    }

    const CRUISE: Rolling =
        Rolling { speed: 1.0, top_speed: 2.0, yaw_rate: 0.0, top_yaw_rate: 3.0 };

    /// `CollectParts`' choice: turrets by their exact prefix, then spinning parts, then wheels,
    /// both in any case.
    #[test]
    fn names_choose_the_lists() {
        assert_eq!(sort_of(b"turret_01"), Some(Sort::Turret));
        assert_eq!(sort_of(b"Turret_01"), None, "the turrets' prefix is read with case");
        assert_eq!(sort_of(b"ORBITAL_ccw_5_1"), Some(Sort::Orbital));
        assert_eq!(sort_of(b"Wheel08"), Some(Sort::Wheel));
        assert_eq!(sort_of(b"whee"), None);
    }

    /// `FUN_00628935`: an angle of the distance over the radius at the unit's scale, backward,
    /// and half a turn added below −π.
    #[test]
    fn wheels_roll_the_distance_moved() {
        let mut moving = cart();
        moving.roll(&CRUISE, 2.0, 0.05);
        assert_eq!(moving.wheels(), [-0.05, -0.1], "0.05 tiles over radii 1 and 0.5");
        for _ in 0..62 {
            moving.roll(&CRUISE, 2.0, 0.05);
        }
        assert!((moving.wheels()[0] + 63.0 * 0.05 - HALF_TURN).abs() < 1.0e-4, "past −π");
        assert!(moving.wheels().iter().all(|a| (-HALF_TURN..=0.0).contains(a)));
    }

    /// The larger share of speed and turn drives them, and under a tenth they stand.
    #[test]
    fn wheels_turn_with_a_unit_turning_and_stand_when_slow() {
        assert_eq!(CRUISE.travel(), 1.0);
        let turning = Rolling { speed: 0.1, yaw_rate: -3.0, ..CRUISE };
        assert_eq!(turning.travel(), 2.0, "a full turn rolls as the top speed does");
        let slow = Rolling { speed: 0.19, yaw_rate: 0.2, ..CRUISE };
        assert_eq!(slow.travel(), 0.0, "both under a tenth");
        let fixed = Rolling { speed: 0.0, top_speed: 0.0, yaw_rate: 0.0, top_yaw_rate: 0.0 };
        assert_eq!(fixed.travel(), 0.0, "nothing that cannot move");
        let mut moving = cart();
        moving.roll(&slow, 1.0, 0.05);
        assert_eq!(moving, cart());
    }

    /// A new graphic's parts take the old one's angles by their places, and start at 0 past
    /// them.
    #[test]
    fn a_new_graphic_keeps_the_angles() {
        let mut moving = cart();
        moving.roll(&CRUISE, 1.0, 0.1);
        let mut three = cart();
        three.counts.1 = 3;
        three.radii[2] = 1.0;
        let made = moving.changed(&three);
        assert_eq!(made.wheels(), [moving.wheels()[0], moving.wheels()[1], 0.0]);
        assert_eq!(made.radii, three.radii, "its own wheels' sizes");
        assert!(Moving::NONE.is_still() && !made.is_still());
    }
}

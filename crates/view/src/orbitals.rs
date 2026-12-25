//! Spinning parts (`EEOrbital`, `notes/rendering.md` 10.6.2): the nodes of a graphic's model
//! whose names start `orbital_cw_` or `orbital_ccw_` (the hurricane's bands, the rally flags'
//! pennants, propellers, radar dishes), each turned about its own vertical by an angle that runs
//! on with the frame clock. Presentation only.
//!
//! - **Which nodes.** `EEGraphicObject::CollectParts` (004d1ad4) walks the graphic's base model,
//!   each node before its children, in order; a node whose name starts with `turret_` is a
//!   turret, else one `EEOrbital::IsOrbitalModel` (005f8e3f) accepts is an orbital: its name
//!   starts with either prefix, compared without regard to case (`_strnicmp` against the strings
//!   the static initializers 005f8de5 and 005f8e17 build, `orbital_cw_` at 008b2604 and
//!   `orbital_ccw_` at 008b2610) **[sure]**.
//! - **Its rate** (`FUN_005f8e8a`): compared now with case (`strncmp`), the text between the
//!   prefix and the name's last `_` (`UString::FindBackwards` of `_`, 008a6ffc) read with `%f`
//!   (008a6ff8): degrees a second, turned clockwise (negated) under `orbital_cw_` and
//!   counter-clockwise under `orbital_ccw_`, whatever its sign, times 0.0174533
//!   (`_DAT_00830798`, π/180 as an `f32`). A name with no text there (the last `_` the prefix's
//!   own, as `orbital_cw_375` has it: the Sopwith's propeller) or a prefix in other case has rate 0
//!   and stands still **[sure]**.
//! - **Its angle** starts at 0 (the graphic's orbitals are never stepped, and an effect copies
//!   theirs as it starts, `EEE3DDisease::Initialize` 004e3816). Each frame `FUN_005f8fcc` adds the
//!   frame's seconds (the clock's `+0x8c`) times the rate and wraps the sum into [−π, π]: 2π
//!   (`_DAT_00828018`) added while below −π (`_DAT_0082ace0`), taken away while above π
//!   (`_DAT_00828020`) **[sure]**.
//! - **The draw** (`EEE3DDisease::DrawPass5` 004e391b at 004e3a13..004e3a7f, and its siblings)
//!   writes each orbital's node's own transformation (`GEModel + 8`) as
//!   `SetOrientationYPR(angle, 0, 0)`; `PrepareTransforms` places the node by its frame's
//!   transformation times that one, so the node turns about its own origin
//!   **[likely: the product's order is §8.1's]**.

use model::Model;

/// The orbitals a model holds at most (the user's models hold nine).
pub const ORBITALS_MAX: usize = 16;
/// The nodes walked at most looking for them (`crate::model::TREE_NODES_MAX`).
const NODES_MAX: usize = crate::model::TREE_NODES_MAX;
/// The prefixes, clockwise first, as the globals hold them.
pub const CLOCKWISE: &[u8] = b"orbital_cw_";
pub const COUNTER_CLOCKWISE: &[u8] = b"orbital_ccw_";
/// Degrees to radians as the rate is scaled (`_DAT_00830798`, `0x3c8efa35`).
const RADIANS_PER_DEGREE: f32 = f32::from_bits(0x3c8e_fa35);
/// The wrap's bounds and step (`_DAT_0082ace0`, `_DAT_00828020`, `_DAT_00828018`).
const LOW: f32 = f32::from_bits(0xc049_0fdb);
const HIGH: f32 = f32::from_bits(0x4049_0fdb);
const TURN: f32 = f32::from_bits(0x40c9_0fdb);
/// The most turns a wrap takes away one by one, as the original does: an angle further out, after
/// a saved game loaded minutes ahead, loses its whole turns at once first **[port]**.
const WRAPS_MAX: u32 = 64;
#[allow(clippy::cast_precision_loss, reason = "64")]
const FARTHEST: f32 = TURN * (WRAPS_MAX / 2) as f32;

const _: () = assert!(LOW == -HIGH && TURN == HIGH + HIGH);
const _: () = assert!(ORBITALS_MAX <= NODES_MAX && CLOCKWISE.len() + 1 == COUNTER_CLOCKWISE.len());

/// Whether a node named `name` is an orbital (`EEOrbital::IsOrbitalModel`: either prefix, any
/// case).
pub fn is_orbital(name: &[u8]) -> bool {
    let starts = |prefix: &[u8]| {
        name.len() >= prefix.len() && name[..prefix.len()].eq_ignore_ascii_case(prefix)
    };
    let orbital = starts(CLOCKWISE) || starts(COUNTER_CLOCKWISE);
    assert!(!orbital || name.len() >= CLOCKWISE.len(), "a prefix's length at least");
    assert!(orbital || !name.starts_with(CLOCKWISE), "the exact prefix is one");
    orbital
}

/// An orbital node's rate in radians a second (`FUN_005f8e8a`); 0 when its name gives none.
pub fn rate(name: &[u8]) -> f32 {
    let (prefix, sign) = if name.starts_with(CLOCKWISE) {
        (CLOCKWISE, -1.0f32)
    } else if name.starts_with(COUNTER_CLOCKWISE) {
        (COUNTER_CLOCKWISE, 1.0)
    } else {
        return 0.0;
    };
    // The text runs from the prefix to the last `_`; none when that is the prefix's own.
    let Some(last) = name.iter().rposition(|b| *b == b'_') else { return 0.0 };
    if last <= prefix.len() {
        return 0.0;
    }
    let degrees = scan_float(&name[prefix.len()..last]).abs();
    let rate = sign * degrees * RADIANS_PER_DEGREE;
    assert!(rate.is_finite(), "a rate is a number");
    assert!(sign < 0.0 || rate >= 0.0, "counter-clockwise turns forward");
    rate
}

/// `sscanf("%f")` of `text`: optional blanks, a sign, digits with a point, an exponent; what
/// follows is ignored, and nothing read gives 0 (the original's variable would keep its garbage;
/// no model of the user's names one so) **[port: 0]**.
fn scan_float(text: &[u8]) -> f32 {
    let mut at = text.iter().take_while(|b| b.is_ascii_whitespace()).count();
    let negative = text.get(at) == Some(&b'-');
    if matches!(text.get(at), Some(b'-' | b'+')) {
        at += 1;
    }
    let (mut value, mut scale, mut point, mut digits) = (0.0f64, 1.0f64, false, 0u32);
    for &byte in &text[at..] {
        match byte {
            b'0'..=b'9' if point => {
                scale /= 10.0;
                value += f64::from(byte - b'0') * scale;
            }
            b'0'..=b'9' => value = value * 10.0 + f64::from(byte - b'0'),
            b'.' if !point => point = true,
            _ => break,
        }
        digits += 1;
    }
    #[allow(clippy::cast_possible_truncation, reason = "sscanf stores a float")]
    let read = if negative { -value as f32 } else { value as f32 };
    assert!(digits as usize <= text.len(), "within the text");
    assert!(read.is_finite() || digits > 30, "a number");
    if read.is_finite() { read } else { 0.0 }
}

/// One step of an orbital's angle (`FUN_005f8fcc`): `seconds × rate` added, wrapped into
/// [−π, π].
pub fn step(angle: f32, rate: f32, seconds: f32) -> f32 {
    let mut turned = seconds * rate + angle;
    if turned.abs() > FARTHEST {
        turned %= TURN;
    }
    for _ in 0..WRAPS_MAX {
        if turned >= LOW {
            break;
        }
        turned += TURN;
    }
    for _ in 0..WRAPS_MAX {
        if turned <= HIGH {
            break;
        }
        turned -= TURN;
    }
    assert!(turned.is_finite() || !seconds.is_finite(), "an angle");
    assert!((LOW..=HIGH).contains(&turned) || !turned.is_finite(), "wrapped");
    turned
}

/// The orbitals of one model and their angles, in `CollectParts`' order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spinners {
    rates: [f32; ORBITALS_MAX],
    angles: [f32; ORBITALS_MAX],
    count: u8,
}

impl Spinners {
    /// None.
    pub const NONE: Spinners =
        Spinners { rates: [0.0; ORBITALS_MAX], angles: [0.0; ORBITALS_MAX], count: 0 };

    /// The orbitals of `root` and its descendants, each node before its children, at angle 0.
    /// Past [`ORBITALS_MAX`] they are left out.
    pub fn of(root: &Model<'_>) -> Spinners {
        let mut spinners = Spinners::NONE;
        collect(root, &mut |node| {
            if is_orbital(node.name) && usize::from(spinners.count) < ORBITALS_MAX {
                spinners.rates[usize::from(spinners.count)] = rate(node.name);
                spinners.count += 1;
            }
        });
        assert!(usize::from(spinners.count) <= ORBITALS_MAX, "a bounded list");
        assert!(spinners.angles.iter().all(|a| *a == 0.0), "at rest");
        spinners
    }

    /// How many.
    pub fn count(&self) -> u32 {
        assert!(usize::from(self.count) <= ORBITALS_MAX, "a bounded list");
        assert!(self.angles.iter().all(|a| a.is_finite()), "angles are numbers");
        u32::from(self.count)
    }

    /// The angle of the orbital at `at` in the list.
    pub fn angle(&self, at: usize) -> Option<f32> {
        assert!(usize::from(self.count) <= ORBITALS_MAX, "a bounded list");
        self.angles[..usize::from(self.count)].get(at).copied()
    }

    /// Takes `other`'s angles, each at its place in the list, as far as both reach.
    pub(crate) fn take_angles(&mut self, other: &Spinners) {
        let kept = usize::from(self.count.min(other.count));
        self.angles[..kept].copy_from_slice(&other.angles[..kept]);
        assert!(kept <= ORBITALS_MAX, "a bounded list");
        assert!(self.angles.iter().all(|a| a.is_finite()), "angles are numbers");
    }

    /// Each one's step for a frame of `seconds` ([`step`]).
    pub fn step(&mut self, seconds: f32) {
        assert!(seconds >= 0.0 && seconds.is_finite(), "time runs forward");
        let count = usize::from(self.count);
        for (angle, rate) in self.angles[..count].iter_mut().zip(&self.rates[..count]) {
            *angle = step(*angle, *rate, seconds);
        }
        assert!(self.angles[..count].iter().all(|a| a.is_finite()), "angles are numbers");
    }

    /// The angle of `node` of the model they were collected from: the first orbital of the same
    /// name, which has its rate and so its angle; `None` for a node that is not one.
    pub fn angle_of(&self, root: &Model<'_>, node: &Model<'_>) -> Option<f32> {
        if self.count == 0 || !is_orbital(node.name) {
            return None;
        }
        let (mut at, mut found) = (0u32, None);
        collect(root, &mut |walked| {
            if !is_orbital(walked.name) || at >= self.count() {
                return;
            }
            if found.is_none() && walked.name == node.name {
                found = Some(self.angles[at as usize]);
            }
            at += 1;
        });
        assert!(at as usize <= ORBITALS_MAX, "a bounded walk");
        assert!(found.is_none_or(f32::is_finite), "an angle");
        found
    }
}

/// Visits `root` and its descendants as `CollectParts` does: each node, then its children in
/// order, depth first, with an explicit stack.
pub(crate) fn collect<'m>(root: &Model<'m>, visit: &mut dyn FnMut(&Model<'m>)) {
    let mut stack: [Option<(Model<'m>, u32)>; NODES_MAX] = [None; NODES_MAX];
    stack[0] = Some((*root, 0));
    let (mut top, mut visited) = (1usize, 0usize);
    while top > 0 && visited < NODES_MAX {
        top -= 1;
        let (node, depth) = stack[top].take().expect("pushed below");
        visited += 1;
        visit(&node);
        // Pushed last child first, so the first is taken next.
        if depth + 1 < crate::model::TREE_DEPTH_MAX {
            let mut count = 0usize;
            for (above, child) in crate::model::children_pushed(&node, NODES_MAX - top) {
                stack[top + above] = Some((child, depth + 1));
                count += 1;
            }
            top += count;
        }
    }
    assert!(visited >= 1, "the root at least");
    assert!(visited <= NODES_MAX, "a bounded walk");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rates read from the user's models' names (`FUN_005f8e8a`): the text between the
    /// prefix and the last `_`, in degrees, negated under `orbital_cw_`; none when the last `_`
    /// is the prefix's own or the prefix is in other case.
    #[test]
    fn rates_from_names() {
        let degrees = |name: &[u8]| rate(name) / RADIANS_PER_DEGREE;
        assert_eq!(degrees(b"orbital_cw_90_1"), -90.0);
        assert_eq!(degrees(b"orbital_ccw_550_2"), 550.0);
        assert_eq!(degrees(b"orbital_cw_10_05"), -10.0);
        assert_eq!(degrees(b"orbital_ccw_375_1"), 375.0);
        assert_eq!(rate(b"orbital_cw_375"), 0.0, "the last _ the prefix's: none");
        assert_eq!(rate(b"Orbital_CW_90_1"), 0.0, "an orbital, but read with case");
        assert!(is_orbital(b"Orbital_CW_90_1"), "found without case");
        assert!(!is_orbital(b"turret_1") && !is_orbital(b"orbital"), "not orbitals");
        assert_eq!(degrees(b"orbital_cw_-25_1"), -25.0, "the sign is the prefix's");
        assert_eq!(degrees(b"orbital_ccw_1.5_x_2"), 1.5, "up to the last _, read as %f");
    }

    /// `FUN_005f8fcc`: the angle runs on by seconds × rate and wraps into [−π, π] by whole
    /// turns, either way.
    #[test]
    fn angles_wrap_into_a_half_turn_either_side() {
        let rate = rate(b"orbital_cw_90_1");
        let mut angle = 0.0;
        for _ in 0..100 {
            angle = step(angle, rate, 0.05);
            assert!((LOW..=HIGH).contains(&angle), "{angle}");
        }
        // 100 × 0.05 s × −90° = −450°, that is −90°.
        let expected = -core::f32::consts::FRAC_PI_2;
        assert!((angle - expected).abs() < 1.0e-4, "{angle}");
        assert_eq!(step(3.0, 1.0, 0.5), 3.5 - TURN, "past π, a turn less");
        assert_eq!(step(-3.0, -1.0, 0.5), -3.5 + TURN, "below −π, a turn more");
        assert_eq!(step(1.0, 0.0, 1.0), 1.0, "a rate of 0 stands still");
    }

    /// A unit on screen when a saved game from twenty minutes later is loaded steps by all that
    /// time at once: its angle is in range after it, and after the next frame's short step.
    #[test]
    fn a_step_of_many_minutes_wraps_whole() {
        for name in [b"orbital_cw_720_1".as_slice(), b"orbital_ccw_720_1"] {
            let rate = rate(name);
            assert!((rate * 1200.0).abs() > TURN * 2000.0, "far past the turns taken one by one");
            let far = step(1.0, rate, 1200.0);
            assert!((LOW..=HIGH).contains(&far), "{far}");
            let next = step(far, rate, 0.05);
            assert!((LOW..=HIGH).contains(&next), "{next}");
        }
    }
}

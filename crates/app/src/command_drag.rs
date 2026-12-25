//! The world's right-button control, `EEUICCommandUnits` (`notes/interface.md` 7.3.1): a right
//! press on the ground, a drag that sets the way the selection faces, and the release that
//! orders it.
//!
//! - **Press** (`MouseLButtonDown_00641c7f`, the control's slot 34 for either button): the
//!   ground point under the cursor is kept (`+0xa8`, with the cursor's pixels at `+0xa0`), and
//!   whether the selection holds a unit class that moves with a facing (`+0xb8`, the classes in
//!   [`MOVER_CLASSES`], read through `class+0x4b4`: one is enough). A press that finds no
//!   ground only tells the order maker nothing was hit.
//! - **Move** (`MouseMove` 0064198c): for a selection with such units, the press becomes a drag
//!   once the cursor is farther from it than 0.02 of the screen's height (`DAT_00833de0`),
//!   measured squared in pixels, and stays one until the release. From then on the facing
//!   (`+0xb4`) is the angle from the press's ground point to where the cursor's view meets the
//!   horizontal plane through it (`GE3DLine::SolveForZ` at `+0xb0`).
//! - **Release** (`MouseRButtonUp` 00641b53): a press that never became a drag, with such units
//!   selected, takes the angle from the centre of the selection's bounds
//!   (`EEGroup::GetBounds`, `GERectangle::GetCenter`) to the press's ground point and counts as
//!   a drag from then on. The order maker (`EEAMouseClick::IssueRightClickOrder` 00403cf1, its
//!   fifth to seventh arguments) gets whether the click is a drag now, the facing, and whether
//!   it was a drag before the release.
//!
//! The facing (`+0xb4`) is the control's, not the click's: a press and release with no such
//! unit selected leaves it as the last click left it, and it starts at 0 (`EEUICCommandUnits::
//! EEUICCommandUnits_00641264`). The order maker puts them in the move message
//! (`EEMPathTo`, 0x4d): the facing at `+0x10`, "facing required" (`+0x1d`) the drag now, and
//! "use formation" (`+0x1f`) the drag before. Only a drag skips the order maker's reading of
//! what is under the cursor: it walks the selection to the press's point.
//!
//! The facing arrow's picture (`EEUICCommandUnits::DrawPolygons` 00641630) is `view::facing_arrow`:
//! a one-quad model drawn only while the drag runs, at the press's ground point turned by the
//! facing, [`Control::arrow`] giving both.
//!
/// The unit classes (`class+0x4b4`) whose selection a right drag turns: 4 to 8, 10, 13 to 18,
/// 21 to 23 and 26 (`MouseLButtonDown_00641c7f`'s tests).
pub const MOVER_CLASSES: [i32; 16] = [4, 5, 6, 7, 8, 10, 13, 14, 15, 16, 17, 18, 21, 22, 23, 26];

/// The drag's distance as a share of the screen's height (`DAT_00833de0`).
pub const DRAG_HEIGHT_SHARE: f32 = f32::from_bits(0x3ca3_d70a);

const _: () = assert!(MOVER_CLASSES.len() == 16, "the sixteen the original tests");
const _: () = assert!(DRAG_HEIGHT_SHARE > 0.0 && DRAG_HEIGHT_SHARE < 0.05, "a small share");

/// Whether a selection of units of these classes holds one that a drag faces
/// (`MouseLButtonDown_00641c7f`'s walk of the selected group, which stops at the first).
pub fn holds_movers(classes: impl IntoIterator<Item = i32>) -> bool {
    let found = classes.into_iter().any(|class| MOVER_CLASSES.contains(&class));
    assert!(!found || !MOVER_CLASSES.is_empty(), "a class that moves");
    assert!(MOVER_CLASSES.windows(2).all(|pair| pair[0] < pair[1]), "in order");
    found
}

/// The angle a facing takes from `from` to `to` (`FUN_0064138b`: `UMArcTan2(−(to.x − from.x),
/// to.y − from.y)`).
pub fn angle_to(from: (f32, f32), to: (f32, f32)) -> f32 {
    let angle = rts_engine::scalar::atan2(-(to.0 - from.0), to.1 - from.1);
    assert!(angle.is_finite(), "an angle");
    assert!(angle.abs() <= core::f32::consts::PI, "within half a turn");
    angle
}

/// Whether the cursor at `now` has gone far enough from the press at `from` for a drag, on a
/// screen `height` pixels high: the squared distance against the square of its share of the
/// height, both as single floats.
pub fn far_enough(from: (i32, i32), now: (i32, i32), height: u32) -> bool {
    let dx = f64::from(now.0) - f64::from(from.0);
    let dy = f64::from(now.1) - f64::from(from.1);
    #[allow(clippy::cast_possible_truncation, reason = "the engine's distance is a single float")]
    let squared = (dx * dx + dy * dy) as f32;
    #[allow(clippy::cast_precision_loss, reason = "a screen's height")]
    let share = height as f32 * DRAG_HEIGHT_SHARE;
    let far = share * share < squared;
    assert!(squared >= 0.0, "a squared distance");
    assert!(!far || from != now, "a drag moves the cursor");
    far
}

/// What the order maker is told on a release.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Release {
    /// The press's ground point, or `None` when the press found no ground.
    pub ground: Option<(f32, f32)>,
    /// A drag now (`IssueRightClickOrder`'s fifth argument, the move's "facing required").
    pub facing_required: bool,
    /// The facing (the sixth argument, the move's `+0x10`).
    pub angle: f32,
    /// A drag before the release (the seventh argument, the move's "use formation").
    pub dragged: bool,
}

/// A press that found ground, as the control keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Press {
    screen: (i32, i32),
    ground: (f32, f32, f32),
    movers: bool,
    dragged: bool,
}

/// The control's state (`EEUICCommandUnits`): the press while the button is held, and the
/// facing it keeps between clicks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Control {
    press: Option<Press>,
    angle: f32,
}

impl Control {
    /// The facing the control keeps (`+0xb4`).
    #[cfg(test)]
    pub fn angle(&self) -> f32 {
        assert!(self.angle.is_finite(), "a facing");
        assert!(self.angle.abs() <= core::f32::consts::PI, "within half a turn");
        self.angle
    }

    /// Whether the button went down on ground and is held.
    pub fn held(&self) -> bool {
        let held = self.press.is_some();
        assert!(!held || self.press.is_some_and(|p| p.ground.2.is_finite()), "a ground height");
        held
    }

    /// Whether the held press has become a drag.
    pub fn dragging(&self) -> bool {
        let dragging = self.press.is_some_and(|p| p.dragged);
        assert!(!dragging || self.held(), "only a held press drags");
        dragging
    }

    /// The facing arrow's place while a drag runs (`DrawPolygons` 00641630, `view::facing_arrow`):
    /// the press's ground point, as the control keeps it (`+0xa8..+0xb0`), and the facing.
    pub fn arrow(&self) -> Option<view::facing_arrow::Arrow> {
        let press = self.press.filter(|p| p.dragged)?;
        let arrow = view::facing_arrow::Arrow {
            at: [press.ground.0, press.ground.1, press.ground.2],
            facing: self.angle,
        };
        assert!(arrow.facing.is_finite(), "a facing");
        assert!(press.movers, "only a selection with movers drags");
        Some(arrow)
    }

    /// The button went down at `screen`, where the ground is at `ground` (x, y, height), if it
    /// is; `movers` is whether the selection holds a unit a drag faces.
    pub fn press(&mut self, screen: (i32, i32), ground: Option<(f32, f32, f32)>, movers: bool) {
        self.press = ground.map(|ground| Press { screen, ground, movers, dragged: false });
        assert!(self.press.is_none_or(|p| !p.dragged), "a press is not yet a drag");
        assert_eq!(self.press.is_some(), ground.is_some(), "held on ground");
    }

    /// The cursor moved to `screen` on a screen `height` pixels high; `ground_at` gives where
    /// its view meets the plane at a given height. A drag turns the facing.
    pub fn moved(
        &mut self,
        screen: (i32, i32),
        height: u32,
        ground_at: impl FnOnce(f32) -> Option<(f32, f32)>,
    ) {
        let Some(mut press) = self.press else { return };
        if press.movers && !press.dragged {
            press.dragged = far_enough(press.screen, screen, height);
        }
        if press.dragged {
            if let Some(now) = ground_at(press.ground.2) {
                self.angle = angle_to((press.ground.0, press.ground.1), now);
            }
        }
        self.press = Some(press);
        assert!(!press.dragged || press.movers, "only a selection with movers drags");
        assert!(self.angle.is_finite(), "a facing");
    }

    /// The button went up: what the order maker is told, with `centre` the centre of the
    /// selection's bounds. The press ends.
    pub fn release(&mut self, centre: impl FnOnce() -> (f32, f32)) -> Release {
        let Some(mut press) = self.press.take() else {
            return Release {
                ground: None,
                facing_required: false,
                angle: self.angle,
                dragged: false,
            };
        };
        let before = press.dragged;
        if press.movers && !press.dragged {
            self.angle = angle_to(centre(), (press.ground.0, press.ground.1));
            press.dragged = true;
        }
        let release = Release {
            ground: Some((press.ground.0, press.ground.1)),
            facing_required: press.dragged,
            angle: self.angle,
            dragged: before,
        };
        assert!(!release.dragged || release.facing_required, "a drag stays one");
        assert!(self.press.is_none(), "the press ended");
        release
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that only the sixteen classes of `MouseLButtonDown_00641c7f` count as movers:
    /// 4 to 8, 10, 13 to 18, 21 to 23 and 26, and that one in a selection is enough.
    #[test]
    fn a_selection_holds_movers_by_its_classes() {
        for class in 0..40 {
            let listed =
                [4, 5, 6, 7, 8, 10, 13, 14, 15, 16, 17, 18, 21, 22, 23, 26].contains(&class);
            assert_eq!(holds_movers([class]), listed, "class {class}");
        }
        assert!(holds_movers([2, 3, 9, 4]), "one in a selection is enough");
        assert!(!holds_movers([2, 3, 9, 11, 12, 19, 20]), "buildings and citizens alone");
        assert!(!holds_movers([]), "nothing selected");
    }

    /// Checks `FUN_0064138b`: the angle is `atan2(−dx, dy)`, so straight up the map (+y) is 0 and
    /// +x is a quarter turn clockwise (−π/2).
    #[test]
    fn the_angle_runs_from_the_first_point_to_the_second() {
        assert_eq!(angle_to((5.0, 5.0), (5.0, 9.0)), 0.0);
        assert_eq!(angle_to((5.0, 5.0), (9.0, 5.0)), -core::f32::consts::FRAC_PI_2);
        assert_eq!(angle_to((5.0, 5.0), (1.0, 5.0)), core::f32::consts::FRAC_PI_2);
        assert!(angle_to((5.0, 5.0), (5.0, 1.0)).abs() == core::f32::consts::PI);
    }

    /// Checks the drag distance against `MouseMove` 0064198c: the squared distance must pass the
    /// square of 0.02 of the screen's height, 12 pixels on a 600-pixel screen, strictly.
    #[test]
    fn a_drag_is_farther_than_two_hundredths_of_the_height() {
        assert!(!far_enough((100, 100), (112, 100), 600), "12 pixels is not past 12");
        assert!(far_enough((100, 100), (113, 100), 600));
        assert!(far_enough((100, 100), (109, 109), 600), "diagonals count straight");
        assert!(!far_enough((100, 100), (100, 100), 600));
        assert!(!far_enough((0, 0), (24, 0), 1200), "twice the height, twice the distance");
        assert!(far_enough((0, 0), (25, 0), 1200));
    }

    /// Checks a plain click as `MouseRButtonUp` 00641b53 makes it: with movers selected it takes
    /// the angle from the bounds' centre to the press's point and counts as a drag now but not
    /// before; the facing stays for the next click.
    #[test]
    fn a_click_with_movers_faces_from_the_selection_to_the_point() {
        let mut control = Control::default();
        control.press((50, 50), Some((10.0, 10.0, 2.0)), true);
        control.moved((51, 50), 600, |_| unreachable!("no drag, no ground"));
        let release = control.release(|| (10.0, 4.0));
        assert_eq!(release.ground, Some((10.0, 10.0)));
        assert!(release.facing_required);
        assert!(!release.dragged);
        assert_eq!(release.angle, 0.0);
        assert!(!control.held());
        assert_eq!(control.angle(), 0.0);
    }

    /// Checks a click with no movers (citizens or buildings): the facing is whatever the control
    /// last had, and no facing is required.
    #[test]
    fn a_click_without_movers_keeps_the_old_facing() {
        let mut control = Control::default();
        control.press((50, 50), Some((10.0, 10.0, 2.0)), true);
        control.moved((90, 50), 600, |z| {
            assert_eq!(z, 2.0, "the plane through the press");
            Some((4.0, 10.0))
        });
        assert!(control.dragging());
        let first = control.release(|| unreachable!("a drag needs no centre"));
        assert!(first.dragged && first.facing_required);
        assert_eq!(first.angle, core::f32::consts::FRAC_PI_2);
        control.press((60, 60), Some((3.0, 3.0, 0.0)), false);
        control.moved((200, 200), 600, |_| unreachable!("no movers, no drag"));
        assert!(!control.dragging());
        let second = control.release(|| unreachable!("no movers, no centre"));
        assert!(!second.facing_required && !second.dragged);
        assert_eq!(second.angle, first.angle, "the old facing");
    }

    /// Checks a press on no ground: nothing is held, and the release reports no point.
    #[test]
    fn a_press_off_the_ground_reports_none() {
        let mut control = Control::default();
        control.press((1, 1), None, true);
        assert!(!control.held());
        control.moved((500, 500), 600, |_| unreachable!("nothing held"));
        let release = control.release(|| unreachable!("nothing held"));
        assert_eq!(release.ground, None);
        assert!(!release.facing_required && !release.dragged);
        assert_eq!(release.angle, 0.0);
    }
}

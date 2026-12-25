//! The minimap's mouse, as `EEUIMiniMap` (`notes/interface.md` 7.4) takes it: a left press on
//! the minimap captures the mouse, and every move while the button is held and the release,
//! wherever they fall, move the camera to the map point under the mouse (`MouseMove` 0065eabd,
//! `MouseLButtonUp` 0065e980, both through `QueueCameraMoveToMouse_0065eafa`); a point off the
//! minimap's map is held to the map's edge (`crate::scroll::centred`). A right press orders the selection to the point
//! (`MouseRButtonDown` 0065e853, the minimap action's flag 1, executed by 00403542): a selection
//! of buildings sets the first one's rally point, any other walks there in its formation
//! (`Selection::order_to`). While a flare is aimed (the mouse mode 0x16, after Alt+F), the
//! press and moves leave the camera alone, and a release over the minimap sends the flare to the
//! tile under it when that is on the map ([`flare_step`]).

use platform::{Button, Event};

/// What one event does to the minimap.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    /// Whether the minimap holds the left button after the event.
    pub held: bool,
    /// The map point the camera moves to.
    pub look: Option<(f32, f32)>,
    /// The map point the selection is ordered to.
    pub order: Option<(f32, f32)>,
    /// Whether the minimap took the event, so neither a panel nor the world sees it: the release
    /// of a captured press, which ends there wherever it is.
    pub taken: bool,
    /// The map point a flare is sent to.
    pub flare: Option<(f32, f32)>,
}

/// One event's step, given whether the minimap holds the left button and whether the event is
/// over the minimap (on its area, not on a panel's button above it), and the map point under
/// the mouse, on the map or off it (`Orientation::loose_point`; `None` without a minimap).
pub fn step(event: &Event, (held, over): (bool, bool), point: Option<(f32, f32)>) -> Step {
    let mut step = Step { held, ..Step::default() };
    match *event {
        Event::MouseDown { button: Button::Left, .. } if over => {
            step.held = true;
            step.look = point;
        }
        Event::MouseMoved { .. } if held => step.look = point,
        Event::MouseUp { button: Button::Left, .. } if held => {
            step.held = false;
            step.look = point;
            step.taken = true;
        }
        Event::MouseDown { button: Button::Right, .. } if over => step.order = point,
        // Focus lost lets the button go without a release reaching the window.
        Event::Focus(false) => step.held = false,
        _ => {}
    }
    assert!(step.order.is_none() || over, "only a press on the minimap orders");
    assert!(!step.taken || held, "only a held press's release is the minimap's alone");
    assert!(step.look.is_none() || held || over, "the camera moves for the minimap's mouse");
    step
}

/// One event's step while a flare is aimed: a left press on the minimap captures the mouse but
/// moves no camera, nor does a move (`MouseMove` 0065eabd skips mode 0x16); the release, when
/// over the minimap (`MouseLButtonUp` 0065e980 tests the mouse against the minimap's
/// rectangle) at `point`, the map point under it unheld (`None` off the map, where
/// `MapGetTileAtPoint_0040dd00` finds no tile and the aim goes on), sends the flare there.
pub fn flare_step(event: &Event, (held, over): (bool, bool), point: Option<(f32, f32)>) -> Step {
    let mut step = Step { held, ..Step::default() };
    match *event {
        Event::MouseDown { button: Button::Left, .. } if over => step.held = true,
        Event::MouseUp { button: Button::Left, .. } if held => {
            step.held = false;
            step.taken = true;
            step.flare = point.filter(|_| over);
        }
        Event::Focus(false) => step.held = false,
        _ => {}
    }
    assert!(step.look.is_none() && step.order.is_none(), "an aimed flare moves and orders nothing");
    assert!(step.flare.is_none() || over, "only a release over the minimap flares");
    step
}

/// The tile a flare aimed at minimap point `(x, y)` goes to; none where the map has no tile,
/// the corners of the grid outside its diamond too: `MouseLButtonUp` 0065e980 sends nothing when
/// `MapGetTileAtPoint_0040dd00` finds none, and the aim goes on.
pub fn flare_tile(map: &rts_engine::map::Map<'_>, (x, y): (f32, f32)) -> Option<(u16, u16)> {
    assert!(x.is_finite() && y.is_finite(), "a point on numbers");
    #[allow(clippy::cast_possible_truncation, reason = "a grid's tile, or off it")]
    let tile = |v: f32| u16::try_from(v.floor() as i64).ok();
    let found = tile(x).zip(tile(y));
    let found = found.filter(|&(x, y)| map.tile(u32::from(x), u32::from(y)).is_some());
    assert!(found.is_none_or(|(x, y)| u32::from(x.max(y)) < map.side()), "a tile of the grid");
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A press on the minimap, a move off it and the release elsewhere: each moves the camera,
    /// the release is the minimap's alone and lets the button go; a move with the button not
    /// held, and a release not begun on the minimap, do nothing.
    #[test]
    fn a_press_on_the_minimap_drags_the_camera_until_released() {
        let point = Some((3.0, 4.0));
        let press = Event::MouseDown { button: Button::Left, x: 1, y: 1 };
        let moved = Event::MouseMoved { x: 900, y: 900 };
        let release = Event::MouseUp { button: Button::Left, x: 900, y: 900 };
        let down = step(&press, (false, true), point);
        assert_eq!(down, Step { held: true, look: point, ..Step::default() });
        let dragged = step(&moved, (down.held, false), Some((0.0, 9.0)));
        assert_eq!(dragged.look, Some((0.0, 9.0)), "the camera follows past the minimap");
        let up = step(&release, (dragged.held, false), Some((0.0, 9.0)));
        let expected = Step { held: false, look: Some((0.0, 9.0)), taken: true, ..Step::default() };
        assert_eq!(up, expected);
        assert_eq!(step(&moved, (false, false), point), Step::default(), "not held");
        assert_eq!(step(&release, (false, true), point), Step::default(), "not captured");
        assert!(!step(&Event::Focus(false), (true, false), point).held, "focus lost lets go");
    }

    /// A right press on the minimap orders the selection to the point under it; off the
    /// minimap it orders nothing, and it never moves the camera.
    #[test]
    fn a_right_press_on_the_minimap_orders() {
        let press = Event::MouseDown { button: Button::Right, x: 5, y: 5 };
        let on = step(&press, (false, true), Some((10.5, 2.5)));
        assert_eq!(on.order, Some((10.5, 2.5)));
        assert_eq!(on.look, None, "an order keeps the camera");
        assert_eq!(step(&press, (false, false), Some((10.5, 2.5))).order, None);
    }

    /// While a flare is aimed, a press and a release over the minimap send the flare to the
    /// point and move no camera; a release off the minimap, or off the map, sends nothing.
    #[test]
    fn an_aimed_flare_goes_to_the_minimap_point() {
        let press = Event::MouseDown { button: Button::Left, x: 1, y: 1 };
        let moved = Event::MouseMoved { x: 2, y: 2 };
        let release = Event::MouseUp { button: Button::Left, x: 2, y: 2 };
        let down = flare_step(&press, (false, true), Some((3.0, 4.0)));
        assert!(down.held && down.look.is_none(), "captured, the camera kept");
        assert_eq!(flare_step(&moved, (true, true), Some((3.0, 4.0))).look, None);
        let up = flare_step(&release, (true, true), Some((3.5, 4.5)));
        assert_eq!(up.flare, Some((3.5, 4.5)));
        assert!(up.taken && !up.held, "the release is the minimap's");
        assert_eq!(flare_step(&release, (true, false), Some((3.5, 4.5))).flare, None, "off it");
        assert_eq!(flare_step(&release, (true, true), None).flare, None, "off the map");
    }
}

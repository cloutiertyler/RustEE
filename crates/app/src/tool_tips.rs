//! When and where a form's tool tip shows (the engine's `UIForm`, `notes/interface.md` 19.2).
//!
//! `UIForm::Open` (10071481) takes a form's visible label of type 24 or 25 as its help label and
//! hides it. The mouse coming onto a control with a help string (`SetMouseOverControl` 10071fce)
//! starts a timer of the form's own delay (`dbuiforms` `+0xf0`); once it runs out
//! (`UpdateHelpText` 1007278f) the label shows with the string where the mouse is then
//! (`SetHelpTextPopupLocation` 1007262f), and stays there while the mouse stays on the control.
//! The mouse coming onto the tip itself hides it (`UpdateMouseLocation` 10072caf) until another
//! control is under the mouse.

/// How far under the mouse a tip's top lies, when there is room for it (`_DAT_10096680`).
const BELOW: f32 = 32.0;

/// The tip of the control the mouse rests on, `T` naming the control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rest<T> {
    /// The control under the mouse, and since when, in milliseconds.
    over: Option<(T, u64)>,
    /// Where the mouse was as the tip showed.
    at: Option<(i32, i32)>,
    /// The mouse came onto the tip, which hid it.
    dismissed: bool,
}

/// A game's tool tips: the in-game panel's, and those of a form over the game, each control by
/// its form and its string's index there.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tips {
    pub panel: Rest<crate::session::Hover>,
    pub form: Rest<(i32, usize)>,
}

impl<T> Default for Rest<T> {
    fn default() -> Rest<T> {
        Rest { over: None, at: None, dismissed: false }
    }
}

impl<T: Copy + PartialEq> Rest<T> {
    /// Follows the mouse at `now`: `over` is the control with a help string under it, `delay`
    /// the form's, both in milliseconds. The control whose tip shows and where the mouse was as
    /// it showed, or none.
    pub fn follow(
        &mut self,
        over: Option<T>,
        (now, delay): (u64, u64),
        mouse: (i32, i32),
    ) -> Option<(T, (i32, i32))> {
        if self.over.map(|o| o.0) != over {
            *self = Rest { over: over.map(|o| (o, now)), ..Rest::default() };
        }
        let (control, since) = self.over?;
        assert!(over == Some(control), "the control under the mouse");
        if self.dismissed || now.saturating_sub(since) < delay {
            return None;
        }
        let at = *self.at.get_or_insert(mouse);
        assert!(self.at.is_some(), "a shown tip keeps its place");
        Some((control, at))
    }

    /// The mouse came onto the tip: hidden until it comes onto another control.
    pub fn dismiss(&mut self) {
        assert!(self.over.is_some(), "a tip showed");
        assert!(self.at.is_some(), "somewhere");
        self.dismissed = true;
    }
}

/// The top left corner of a tip `size` pixels large, the mouse at `at` as it shows, on a form
/// ending at `(right, bottom)`: its left edge at the mouse, or as far left as keeps it on the
/// form; 32 pixels under the mouse, or just above it when the form ends sooner.
pub fn place(size: (f32, f32), at: (i32, i32), (right, bottom): (f32, f32)) -> (f32, f32) {
    assert!(size.0 > 0.0 && size.1 > 0.0, "a tip with a size");
    #[allow(clippy::cast_precision_loss, reason = "pixels")]
    let (x, y) = (at.0 as f32, at.1 as f32);
    let left = if right < x + size.0 { x - (x + size.0 - right + 1.0) } else { x };
    let top = if size.1 + BELOW <= bottom - y { y + BELOW } else { y - size.1 };
    let placed = ((left + 0.5).floor(), (top + 0.5).floor());
    assert!(placed.0 <= x + 0.5, "never right of the mouse");
    assert!(placed.0.is_finite() && placed.1.is_finite(), "a place");
    placed
}

/// Shows form `form`'s tip (`id`, its number) for the mouse at `mouse`, over everything the form
/// drew; none while the form is `covered` by a message box. A control in `replaced` (by its
/// position) shows that text in place of its record's. Returns the pixels written.
pub fn show(
    rest: &mut Rest<(i32, usize)>,
    ((id, form), covered): ((i32, &crate::hud::Hud), bool),
    replaced: Option<&(u32, String)>,
    (mouse, now): ((i32, i32), u64),
    size: (u32, u32),
    pixels: &mut view::interface::Canvas<'_>,
) -> u32 {
    let over = form.tooltip_at(mouse, size).filter(|_| !covered).map(|index| (id, index));
    let Some(((_, index), at)) = rest.follow(over, (now, form.help_delay()), mouse) else {
        return 0;
    };
    let own = replaced.filter(|(position, _)| form.help_position(index) == Some(*position));
    let Some(text) = own.map(|(_, t)| t.as_str()).or(form.help_string(index)) else { return 0 };
    assert!(!covered, "no tip under a message box");
    if form.help_covers((text, at), mouse, size) {
        rest.dismiss();
        return 0;
    }
    let written = form.draw_help_text(text, at, size, pixels);
    assert!(written <= 2 * size.0 * size.1, "a small box");
    written
}

#[cfg(test)]
mod tests {
    use super::{Rest, place};

    /// A tip waits for the form's delay, shows where the mouse is then and stays there while the
    /// mouse stays on the control; another control starts the wait again, and leaving hides it.
    #[test]
    fn a_tip_waits_and_stays_put() {
        let mut rest = Rest::default();
        assert_eq!(rest.follow(Some(1), (1000, 800), (10, 10)), None);
        assert_eq!(rest.follow(Some(1), (1799, 800), (11, 10)), None, "not yet");
        assert_eq!(rest.follow(Some(1), (1800, 800), (12, 10)), Some((1, (12, 10))));
        assert_eq!(rest.follow(Some(1), (1900, 800), (30, 10)), Some((1, (12, 10))), "it stays");
        assert_eq!(rest.follow(Some(2), (1950, 800), (50, 10)), None, "another control waits");
        assert_eq!(rest.follow(None, (9000, 800), (50, 10)), None);
        assert_eq!(rest, Rest::default(), "nothing under the mouse");
    }

    /// The mouse coming onto the tip hides it until another control is under the mouse.
    #[test]
    fn a_tip_under_the_mouse_goes() {
        let mut rest = Rest::default();
        assert_eq!(rest.follow(Some(1), (0, 0), (5, 5)), Some((1, (5, 5))), "no delay");
        rest.dismiss();
        assert_eq!(rest.follow(Some(1), (5000, 0), (5, 40)), None);
        assert_eq!(rest.follow(Some(2), (5001, 0), (5, 41)), Some((2, (5, 41))));
    }

    /// `SetHelpTextPopupLocation` (1007262f): 32 under the mouse with its left edge there; moved
    /// left to end a pixel inside the form's right edge; above the mouse near the bottom.
    #[test]
    fn a_tip_stays_on_its_form() {
        let form = (1023.0, 767.0);
        assert_eq!(place((100.0, 16.0), (200, 300), form), (200.0, 332.0));
        assert_eq!(place((100.0, 16.0), (1000, 300), form), (922.0, 332.0));
        assert_eq!(place((100.0, 16.0), (200, 719), form), (200.0, 751.0), "just room");
        assert_eq!(place((100.0, 16.0), (200, 720), form), (200.0, 704.0), "no room");
    }
}

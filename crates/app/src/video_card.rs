//! The settings screen's video card combo (`dbuicontrols` 151, form index 6, the first control of
//! the video tab). `FUN_005c8216` adds one line for each display device the rasterizer lists
//! (the entries of `DAT_00919884 + 0x18 + screen * 0x28`) and selects the option `Screen ID`
//! (`DAT_00919428`, the screen the game draws on). OK (`FUN_005c76a2`) reads the combo's
//! selection (a selection of -1 reads as 0) and, when it is not the screen in use, reloads the
//! rasterizer on it (`FUN_00661e76`) and keeps it as `Screen ID`.
//!
//! The port's devices are the machine's screens, one line each, named by their size (the
//! original's names are the DirectDraw drivers' descriptions, which a Mac has none of). A
//! choice refills the resolution list with that screen's modes (`EEUIEGSEVideoCardComboBox::
//! ProcessEvent` 005c6fbd, `crate::video_tab::VideoTab::refill`). On OK the
//! screen chosen moves the window there as the screen shortcut does (`display::choose_screen`),
//! and is kept as the file's `monitor` and as `Screen ID`.

use view::interface::Canvas;

/// The combo's control.
pub const COMBO: u32 = 151;
/// The video tab's group (`crate::preferences::TAB_GROUPS`).
const VIDEO_TAB: i32 = 1;
/// The option the original keeps the choice in.
pub const OPTION: &str = "Screen ID";

/// The combo's lines for screens of the given sizes in points: "Display N (W x H)", at most
/// [`crate::preferences::MONITORS_MAX`] of them.
pub fn lines(sizes: &[(u32, u32)]) -> Vec<String> {
    let max = crate::preferences::MONITORS_MAX as usize;
    let lines: Vec<String> = sizes
        .iter()
        .take(max)
        .enumerate()
        .map(|(index, (width, height))| format!("Display {} ({width} x {height})", index + 1))
        .collect();
    assert!(lines.len() <= max, "the screens the options can name");
    assert!(lines.len() <= sizes.len(), "a line per screen at most");
    lines
}

/// The line selected for the screen kept: the screen itself, or the first when it is past the
/// lines (the filler selects the option's index only where a line has it).
pub fn selected(monitor: u32, count: usize) -> u32 {
    let chosen = if (monitor as usize) < count { monitor } else { 0 };
    assert!(count == 0 || (chosen as usize) < count, "a line of the list");
    assert!(chosen <= monitor || monitor as usize >= count, "the screen kept, or the first");
    chosen
}

/// Whether the combo shows: the video tab is up, the form has the combo's record and there are
/// screens to list.
fn shown(form: &crate::hud::Hud, lines: &[String]) -> bool {
    form.tab_shown() == Some(VIDEO_TAB) && form.combo_known(COMBO) && !lines.is_empty()
}

/// A frame's clicks on the combo: its row opens or closes the list and a click on a line
/// chooses it, changing `monitor`.
pub fn click(
    form: &crate::hud::Hud,
    monitor: &mut u32,
    lines: &[String],
    (events, size): (&[platform::Event], (u32, u32)),
) {
    if !shown(form, lines) {
        return;
    }
    let count = u32::try_from(lines.len()).unwrap_or(1);
    assert!(count > 0, "a combo shown has lines");
    if let Some(chosen) = form.combo_events(COMBO, count, events, size) {
        *monitor = chosen.min(count - 1);
    }
    assert!(*monitor < crate::preferences::MONITORS_MAX, "a screen the options can name");
}

/// Draws the combo over the form with the screen `monitor` selected. Returns whether it drew.
pub fn draw(
    form: &crate::hud::Hud,
    monitor: u32,
    lines: &[String],
    size: (u32, u32),
    pixels: &mut Canvas<'_>,
) -> bool {
    if !shown(form, lines) {
        return false;
    }
    let line = selected(monitor, lines.len());
    let drawn = form.draw_combo(COMBO, (lines, line), size, pixels);
    assert!((line as usize) < lines.len(), "a line shown");
    drawn
}

#[cfg(test)]
mod tests {
    use super::{lines, selected};

    /// One line for each screen, named by its number and size, and the screen kept selected
    /// unless it is past the list, when the first is.
    #[test]
    fn the_combo_lists_the_screens_and_selects_the_kept_one() {
        let listed = lines(&[(1920, 1080), (1280, 800)]);
        assert_eq!(listed, ["Display 1 (1920 x 1080)", "Display 2 (1280 x 800)"]);
        assert!(lines(&[]).is_empty(), "no screens, no combo");
        let many = [(800, 600); 40];
        assert_eq!(lines(&many).len(), 16, "no more than the options can name");
        assert_eq!(selected(1, 2), 1, "the second screen");
        assert_eq!(selected(5, 2), 0, "a screen that is gone, the first");
    }
}

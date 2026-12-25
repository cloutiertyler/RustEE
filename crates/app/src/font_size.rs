//! A control's text size on the screen it is drawn on (`notes/interface.md` 4.1).
//!
//! A control whose record sets `scale_font` takes a font sized for the screen, not its font
//! record's height (`UIControlsTable::SetupFont` 10069eea). Lists, combo boxes, edit boxes and
//! some labels scale the record's line height (`tmHeight`, which `GEFont` keeps at `+0x2c`) by
//! the window's height over the form's designed height; every other kind (buttons, plain labels) takes its own rectangle's height less its
//! border on both sides. Either way the result is treated as a point size,
//! `UIFontTable::CreateClosestFont` (1006f179) turning it into `size × 72 / 96 + 1`, which
//! `GEFont`'s constructor (1002711c) passes to `CreateFontA` as the em height in pixels. A
//! control without `scale_font` takes its record's height as the em height
//! (`UIFontTable::GetFont`).

/// How a control's text is sized.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scaling {
    /// The font record's height, in pixels on every screen.
    Fixed,
    /// The record's font's cell height times the screen's height over this designed height.
    Window(f32),
    /// The control's height less this border on each side.
    Rectangle(f32),
}

/// The pixels a logical inch holds on the screens the original ran on (`GetDeviceCaps` with
/// `LOGPIXELSY`), and the points in an inch.
const DOTS_PER_INCH: u32 = 96;
const POINTS_PER_INCH: u32 = 72;

/// The control types whose scaled text follows the window rather than their own height: combo
/// boxes (3, 4), edit boxes (5, 7), lists (9, 10), the multi-line label (16), text labels 21 and
/// 22, the scrolling label (26) and type 25 (`SetupFont`'s switch); and the Civilization Builder's
/// bonus list (1011, a list box, `EECBUIListBox`) **[likely: its class derives the list's]**.
const BY_WINDOW: [i32; 12] = [3, 4, 5, 7, 9, 10, 16, 21, 22, 25, 26, 1011];

impl Scaling {
    /// The scaling of a control of `control_type`, `scale_font` set or not, with a border of
    /// `border` pixels, on a form designed `designed_height` pixels high.
    pub fn of(control_type: i32, scale_font: bool, border: i32, designed_height: f32) -> Scaling {
        assert!(designed_height > 0.0, "a designed height");
        assert!(designed_height.is_finite(), "a finite designed height");
        let scaling = match (scale_font, BY_WINDOW.contains(&control_type)) {
            (false, _) => Scaling::Fixed,
            (true, true) => Scaling::Window(designed_height),
            #[allow(clippy::cast_precision_loss, reason = "a small border")]
            (true, false) => Scaling::Rectangle(border.clamp(0, 64) as f32),
        };
        assert!(scale_font || scaling == Scaling::Fixed, "only a scaled font scales");
        scaling
    }

    /// The em height in pixels of a font whose record says `record` pixels and whose line at
    /// that size (`tmHeight`, `view::font::Font::line`) is `line` pixels high, for a control
    /// `control_height` pixels high on a screen `screen_height` pixels high.
    pub fn pixels(
        self,
        (record, line): (f32, f32),
        control_height: f32,
        screen_height: f32,
    ) -> f32 {
        assert!(record > 0.0, "a font height");
        assert!(line >= record * 0.5 && line.is_finite(), "a line of that font");
        assert!(screen_height > 0.0, "a screen");
        match self {
            Scaling::Fixed => record,
            // The record's font is scaled by its line's height (`tmHeight`, `GEFont` `+0x2c`),
            // not its em.
            Scaling::Window(designed) => closest(line * screen_height / designed),
            Scaling::Rectangle(border) => closest(control_height - 2.0 * border),
        }
    }
}

/// The em height in pixels `UIFontTable::CreateClosestFont` takes for `size`, as points:
/// `SetupFont` rounds it down to whole pixels, and the engine divides in integers.
pub fn closest(size: f32) -> f32 {
    assert!(size.is_finite(), "a size");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let whole = size.clamp(0.0, 1024.0).floor() as u32;
    let em = whole * POINTS_PER_INCH / DOTS_PER_INCH + 1;
    #[allow(clippy::cast_precision_loss, reason = "a small size")]
    let em = em.min(128) as f32;
    assert!((1.0..=128.0).contains(&em), "a drawable size");
    em
}

#[cfg(test)]
mod tests {
    use super::Scaling;

    /// The in-game options form's buttons (type 1, border 2, `scale_font` set) at the
    /// original's two common screens: 34.6 pixels high at 1024 × 768 gives 30, so an em of
    /// 23; 27 pixels at 800 × 600 gives 23, so 18. A fixed font keeps its record's height, and a
    /// list scales its line by the window over its form's design.
    #[test]
    fn scaled_fonts_follow_the_original_arithmetic() {
        let button = Scaling::of(1, true, 2, 600.0);
        assert_eq!(button, Scaling::Rectangle(2.0));
        assert!((button.pixels((14.0, 16.0), 34.6, 768.0) - 23.0).abs() < 1e-6);
        assert!((button.pixels((14.0, 16.0), 27.05, 600.0) - 18.0).abs() < 1e-6);
        let fixed = Scaling::of(28, false, 0, 768.0);
        assert!((fixed.pixels((22.0, 24.0), 60.0, 600.0) - 22.0).abs() < 1e-6);
        let list = Scaling::of(9, true, 1, 600.0);
        assert_eq!(list, Scaling::Window(600.0));
        // 14 × 768 / 600 = 17.92, so 17, then 17 × 72 / 96 + 1 = 13.
        assert!((list.pixels((12.0, 14.0), 100.0, 768.0) - 13.0).abs() < 1e-6);
    }
}

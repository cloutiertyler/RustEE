//! Drawing what the triggers show beyond the chat line (`crate::presentation`): the scene's
//! fade and the cinematic letterbox ([`shade`], over the scene and under the interface), and the
//! message label and minimap flares ([`draw`], over the
//! interface). Both take the frame's size and its canvas: the scene's pixels in software,
//! darkened in place ([`darken`]); with a GPU, quads recorded over the scene (`crate::quads`),
//! a darkening a black rectangle blended at the share taken away.
//!
//! The letterbox's geometry is the original's (`FUN_0050130d`, constants from `.rdata`):
//! on the interface's 1600 × 1200 design, the view runs from 35 to 1085 down in normal play and
//! narrows to a band 1600 × 0.4255 (2.35:1) high centred on 600, scaled to the frame's height.

use crate::presentation::Presentation;
use view::interface::{Canvas, Primitive};
use view::layout::Rectangle;

/// The design's height and width the band is measured on.
const DESIGN_HEIGHT: f32 = 1200.0;
const DESIGN_WIDTH: f32 = 1600.0;
/// The normal view's top and bottom on the design (`DAT_0082c2dc`, `DAT_0082c2e0`).
const NORMAL_TOP: f32 = 35.0;
const NORMAL_BOTTOM: f32 = 1085.0;
/// The cinematic band's height over the design's width (`DAT_0082c300`).
const BAND_ASPECT: f32 = 0.425_531_9;
const _: () = assert!(NORMAL_TOP < NORMAL_BOTTOM && NORMAL_BOTTOM < DESIGN_HEIGHT);
const _: () = assert!(DESIGN_WIDTH * BAND_ASPECT < DESIGN_HEIGHT);

/// The messages' text height on the 1200-high design.
const SUBTITLE_DESIGN_PIXELS: f32 = 30.0;
/// The message label in normal play: its top as a share of the screen's height, and the rows
/// it shows **[guess: the label's control is not read]**.
pub const MESSAGE_TOP: f32 = 0.06;
pub const MESSAGE_ROWS: usize = 3;
const _: () = assert!(MESSAGE_TOP > 0.0 && MESSAGE_TOP < 0.5 && MESSAGE_ROWS > 0);
/// The view's band on a frame `height` high at letterbox value `open` (1 the normal view, 0 the
/// cinematic band): its top and bottom rows.
pub fn band(open: f32, height: u32) -> (f32, f32) {
    assert!((0.0..=1.0).contains(&open), "a fraction");
    let margin = (DESIGN_HEIGHT - DESIGN_WIDTH * BAND_ASPECT) * 0.5;
    #[allow(clippy::cast_precision_loss, reason = "a frame's rows")]
    let scale = height as f32 / DESIGN_HEIGHT;
    let top = (NORMAL_TOP * open + margin * (1.0 - open)) * scale;
    let bottom = (NORMAL_BOTTOM * open + (DESIGN_HEIGHT - margin) * (1.0 - open)) * scale;
    assert!(top < bottom, "a band with rows");
    assert!(top >= 0.0 && bottom <= DESIGN_HEIGHT * scale, "on the frame");
    assert!(open < 1.0 || top == NORMAL_TOP * scale, "open, the normal view");
    (top, bottom)
}

/// Every byte of `pixel` scaled by `keep` / 255: the colour toward black.
pub fn darken(pixel: u32, keep: u32) -> u32 {
    assert!(keep <= 255, "a byte's fraction");
    let byte = |shift: u32| ((pixel >> shift & 0xff) * keep + 127) / 255;
    let darker = byte(24) << 24 | byte(16) << 16 | byte(8) << 8 | byte(0);
    assert!(darker & 0xff <= pixel & 0xff, "never brighter");
    assert!(keep != 255 || darker == pixel, "kept whole");
    assert!(keep != 0 || darker == 0, "or nothing kept");
    darker
}

/// Darkens the whole frame to `keep` / 255 of its light: each pixel in software, or with a GPU
/// black blended over it at the share taken away. Returns the pixels darkened.
fn dim(pixels: &mut Canvas<'_>, (width, height): (u32, u32), keep: u32) -> u32 {
    assert!(keep <= 255, "a byte's fraction");
    assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
    match pixels.quads.as_deref_mut() {
        Some(quads) => {
            let rectangle = Primitive::Rectangle {
                pixels: [0, 0, width, height],
                colour: 0,
                alpha: 255 - keep,
            };
            quads.record(rectangle);
        }
        None => {
            for pixel in pixels.iter_mut() {
                *pixel = darken(*pixel, keep);
            }
        }
    }
    assert_eq!(u64::from(width * height), pixels.len() as u64, "every pixel");
    width * height
}

/// Over the scene, under the interface: the fade (the scene's light, `DAT_008a7f68`) and,
/// while the interface is hidden, the black outside the view's band. Returns the pixels
/// changed.
pub fn shade(shown: &Presentation, (width, height): (u32, u32), pixels: &mut Canvas<'_>) -> u32 {
    assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
    let now = shown.now_ms();
    let mut changed = 0u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
    let keep = (shown.brightness.at(now) * 255.0).round() as u32;
    if keep < 255 {
        changed += dim(pixels, (width, height), keep);
    }
    if !shown.interface_shown() {
        let (top, bottom) = band(shown.letterbox.at(now), height);
        let mut frame = pixels.frame(width, height);
        #[allow(clippy::cast_precision_loss, reason = "a frame's pixels")]
        let (wide, high) = (width as f32, height as f32);
        let bar = |t: f32, b: f32| Rectangle { left: 0.0, top: t, right: wide, bottom: b };
        changed += view::controls::fill(&mut frame, bar(0.0, top), 0);
        changed += view::controls::fill(&mut frame, bar(bottom, high), 0);
    }
    assert!(changed <= 2 * width * height, "each pixel at most twice");
    assert!(keep == 255 || changed >= width * height, "a fade darkens everything");
    changed
}

/// Over the interface: a cinematic's subtitles in the band's lower bar and the minimap's flares
/// while the interface shows (the game's end is the win/lose label's, `main::overlay`). `dressing`
/// lends the forms' faces and the minimap's place. Returns what was drawn: lines and flares.
pub fn draw(
    shown: &Presentation,
    dressing: &crate::hud::Dressing<'_>,
    side: Option<u32>,
    (width, height): (u32, u32),
    pixels: &mut Canvas<'_>,
) -> u32 {
    assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
    let face = dressing.forms.get(&crate::hud::CHAT_FORM);
    let mut drawn = 0u32;
    drawn += match (dressing.panels.as_ref(), shown.message_time()) {
        (Some(panels), Some((text, timing))) if panels.dialog_places((width, height)).is_some() => {
            let icon = speaker_icon(dressing, panels, shown.speaker());
            panels.draw_dialog(text, timing, icon, (width, height), pixels)
        }
        _ => message(shown, face, (width, height), pixels),
    };
    if let (true, Some(panels), Some(side)) = (shown.interface_shown(), &dressing.panels, side) {
        drawn += flares(shown, (panels, side), (width, height), pixels);
    }
    assert!(drawn < 1 << 10, "a few things");
    assert!(pixels.len() == (width * height) as usize, "the frame kept");
    drawn
}

/// Where the message label stands on a `width × height` frame and how high its text is: in a
/// cinematic across the band's lower bar, centred; otherwise at the top left under the
/// resource bar, three quarters of the screen wide **[guess: the main game form's label,
/// control `+0x34c`, is not read for its place; the port puts it where the chat lines were]**.
pub fn message_place(shown: &Presentation, (width, height): (u32, u32)) -> (Rectangle, f32) {
    #[allow(clippy::cast_precision_loss, reason = "a frame's pixels")]
    let (wide, high) = (width as f32, height as f32);
    let size = (SUBTITLE_DESIGN_PIXELS * high / DESIGN_HEIGHT).clamp(8.0, 60.0);
    let place = if shown.interface_shown() {
        let top = high * MESSAGE_TOP;
        let rows = MESSAGE_ROWS as f32;
        Rectangle { left: wide * 0.01, top, right: wide * 0.76, bottom: top + size * 1.3 * rows }
    } else {
        let (_, bottom) = band(shown.letterbox.at(shown.now_ms()), height);
        let top = bottom + size * 0.4;
        Rectangle { left: wide * 0.05, top, right: wide * 0.95, bottom: high }
    };
    assert!(place.right > place.left && place.bottom > place.top, "a label with room");
    assert!(place.left >= 0.0 && place.right <= wide, "across the screen");
    assert!(size >= 8.0, "a readable size");
    (place, size)
}

/// The most line ends of a text taken as its own.
const PARAGRAPHS_MAX: usize = 512;

/// Splits `text` into lines no wider than `room` as `widths` measures them, as a text label does
/// (`UITextLabel::ReadLine` lle:1007c7bc, `ReadWord` 1007c9ae): a word goes with the space after
/// it, which must fit too, the text's own spaces and line ends are kept, a blank line among
/// them; a word wider than the room stands alone, where the original cuts it.
pub fn wrap(text: &str, room: f32, widths: &dyn Fn(&str) -> f32) -> Vec<String> {
    assert!(room > 0.0, "room for text");
    let mut lines = Vec::new();
    for paragraph in text.lines().take(PARAGRAPHS_MAX) {
        let mut line = String::new();
        for word in paragraph.split_inclusive(char::is_whitespace).take(4096) {
            let held = line.len();
            line.push_str(word);
            if held > 0 && widths(&line) > room {
                line.truncate(held);
                lines.push(line.trim_end().to_owned());
                word.clone_into(&mut line);
            }
        }
        // What is left of the paragraph; nothing only when the paragraph is a blank line.
        lines.push(line.trim_end().to_owned());
    }
    let words: usize = lines.iter().map(|l| l.split_whitespace().count()).sum();
    assert!(words <= text.split_whitespace().count(), "only the text's words");
    assert!(lines.len() <= text.len() + 1, "a character or a line end a line");
    lines
}

/// The speaker's portrait: the icon of the button their class names (`FUN_0064e711` draws the
/// class's button into the portrait, `DrawButtonIconPressed_004cff8b`).
fn speaker_icon<'a>(
    dressing: &'a crate::hud::Dressing<'_>,
    panels: &crate::hud::Hud,
    class: Option<u16>,
) -> Option<&'a (u32, u32, Vec<u32>)> {
    let button = panels.class_button(class?)?;
    let icon = dressing.buttons.as_ref()?.icon(button);
    assert!(button >= 0, "a button position");
    assert!(icon.is_none_or(|(w, h, _)| *w > 0 && *h > 0), "an icon with texels");
    icon
}

/// How far a scenario message's box has scrolled its `count` lines `line` pixels high up a room
/// `room` pixels high, `elapsed_ms` into its `length_ms` (`UITLScrolling::ScrollText`,
/// 1007d80f and 1007d705): a text that fits stays; one that does not waits half the time its
/// shown lines take at the message's pace (`rows × 0.5 × length / count`, the division in whole
/// milliseconds), then rises a pixel every `1000 / (line × 0.5)` milliseconds (half a line a
/// second) until its last line is in, and holds there.
pub fn scrolled_by(
    (count, line, room): (usize, f32, f32),
    (elapsed_ms, length_ms): (u64, u64),
) -> f32 {
    assert!(line > 0.0 && room > 0.0, "lines in a room");
    assert!(count < 1 << 16, "a bounded text");
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rows = (room / line) as u64;
    let lines = u64::try_from(count).unwrap_or(u64::MAX);
    if lines <= rows || lines == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let wait_ms = (rows as f32 * 0.5 * (length_ms / lines) as f32).round() as u64;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few ms")]
    let step_ms = ((1000.0 / (line * 0.5)) as u64).max(1);
    #[allow(clippy::cast_precision_loss, reason = "lines of pixels")]
    let most = lines as f32 * line - room;
    #[allow(clippy::cast_precision_loss, reason = "seconds of pixels")]
    let risen = (elapsed_ms.saturating_sub(wait_ms) / step_ms) as f32;
    let up = risen.min(most).max(0.0);
    assert!(up <= most, "no further than the last line");
    assert!(elapsed_ms > wait_ms || up == 0.0, "still before the wait ends");
    up
}

/// Which of `count` wrapped lines show when `through` (0 to 1) of the message's time has
/// passed and the label shows `rows`: all of a short message, else a window scrolling upward
/// evenly through the time, as `UITLScrolling` scrolls a text taller than itself.
pub fn scrolled(count: usize, rows: usize, through: f32) -> std::ops::Range<usize> {
    assert!(rows > 0, "a label shows a line at least");
    assert!((0.0..=1.0).contains(&through), "a fraction");
    assert!(count < 1 << 20, "a bounded text");
    if count <= rows {
        return 0..count;
    }
    let hidden = count - rows;
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let first = ((through * (hidden + 1) as f32) as usize).min(hidden);
    assert!(first + rows <= count, "inside the text");
    first..first + rows
}

/// The message label: the scenario message showing, wrapped to the label's width and scrolled
/// through its time. Returns the lines drawn.
fn message(
    shown: &Presentation,
    face: Option<&crate::hud::Hud>,
    (width, height): (u32, u32),
    pixels: &mut Canvas<'_>,
) -> u32 {
    let (Some(face), Some((text, through))) = (face, shown.message()) else { return 0 };
    let (place, size) = message_place(shown, (width, height));
    let measure = |s: &str| face.text_widths(&[s], size).map_or(0.0, |w| w[0]);
    let lines = wrap(text, place.right - place.left - 8.0, &measure);
    let centred = !shown.interface_shown();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few rows")]
    let rows = if centred {
        (((place.bottom - place.top) / (size * 1.3)) as usize).max(1)
    } else {
        MESSAGE_ROWS
    };
    let mut canvas = pixels.reborrow();
    let mut drawn = 0u32;
    #[allow(clippy::cast_precision_loss, reason = "a few lines")]
    for (row, line) in lines[scrolled(lines.len(), rows, through)].iter().enumerate() {
        let top = place.top + size * 1.3 * row as f32;
        let row_place = Rectangle { top, bottom: top + size * 1.3, ..place };
        let text = (size, 0x00ff_ffff);
        let said =
            face.draw_text_in(line, (row_place, centred), text, (width, height), &mut canvas);
        drawn += u32::from(said);
    }
    assert!(drawn as usize <= rows, "the label's rows at most");
    assert!(rows >= 1, "a label shows a line at least");
    assert!(size >= 8.0, "a readable size");
    assert!(drawn as usize <= lines.len(), "a line each");
    drawn
}

/// The minimap's flash at its map point, in one tint or the other as the frames alternate
/// (`crate::minimap_flare`; the main screen's point `+0x1216c` while `+0x12185` is up).
fn flares(
    shown: &Presentation,
    (panels, side): (&crate::hud::Hud, u32),
    (width, height): (u32, u32),
    pixels: &mut Canvas<'_>,
) -> u32 {
    let Some((at, red)) = shown.flash() else { return 0 };
    let Some((x, y)) = panels.minimap_pixel((width, height), side, at) else { return 0 };
    let drawn = panels.flare().draw(((x, y), red), (width, height), pixels);
    assert!(pixels.len() == (width * height) as usize, "the frame kept");
    assert!(x.is_finite() && y.is_finite(), "a pixel");
    u32::from(drawn > 0)
}

#[cfg(test)]
mod tests {
    use super::{band, darken, shade};
    use crate::presentation::Presentation;
    use view::interface::Canvas;

    /// The band is the original's: 35 to 1085 of 1200 open, 259.6 to 940.4 closed (2.35:1 on
    /// the 1600-wide design), scaled to the frame.
    #[test]
    fn the_band_is_the_originals() {
        assert_eq!(band(1.0, 1200), (35.0, 1085.0));
        let (top, bottom) = band(0.0, 1200);
        assert!((top - 259.574).abs() < 0.01 && (bottom - 940.426).abs() < 0.01, "{top} {bottom}");
        let (top, bottom) = band(0.0, 600);
        assert!((bottom - top - 340.43).abs() < 0.01, "half the height, half the band");
    }

    /// Darkening scales the colour and, on an overlay layer, how much scene shows through: a
    /// clear layer pixel at half lets half the scene through, black over it.
    #[test]
    fn darkening_scales_every_byte() {
        assert_eq!(darken(0x00ff_8040, 255), 0x00ff_8040, "kept");
        assert_eq!(darken(0x00ff_8040, 0), 0, "black");
        assert_eq!(darken(0xff00_0000, 128), 0x8000_0000, "half the scene, black over it");
    }

    /// A message wraps between words to the label's width (here a character a unit, a word's
    /// space counted), keeps a
    /// word wider than the room on its own line, and keeps the text's own line ends.
    #[test]
    fn messages_wrap_to_the_label() {
        #[allow(clippy::cast_precision_loss, reason = "short lines")]
        let measure = |s: &str| s.chars().count() as f32;
        let lines = super::wrap("War is about to return to Europe", 12.0, &measure);
        assert_eq!(lines, ["War is", "about to", "return to", "Europe"]);
        assert_eq!(super::wrap("a enormously b", 4.0, &measure), ["a", "enormously", "b"]);
        assert_eq!(super::wrap("one\n\ntwo\n", 40.0, &measure), ["one", "", "two"]);
        assert!(lines.iter().all(|l| measure(l) <= 12.0), "none past the room");
    }

    /// A message with more lines than the label shows scrolls through them evenly over its
    /// time, ending on its last lines; a short one shows whole.
    #[test]
    fn long_messages_scroll() {
        assert_eq!(super::scrolled(2, 3, 0.5), 0..2, "a short message whole");
        assert_eq!(super::scrolled(5, 3, 0.0), 0..3, "the first lines first");
        assert_eq!(super::scrolled(5, 3, 0.5), 1..4, "half way");
        assert_eq!(super::scrolled(5, 3, 1.0), 2..5, "the last lines last");
    }

    /// The message box scrolls as `UITLScrolling` does: a text that fits never moves; one of
    /// eight 17-pixel lines in a 68-pixel room (four rows) over 16 s waits 4 × 0.5 × 2000 ms,
    /// then rises a pixel each 117 ms (half a line a second) and stops with its last line in.
    #[test]
    fn the_box_scrolls_as_the_original() {
        assert_eq!(super::scrolled_by((3, 17.0, 68.0), (9000, 16_000)), 0.0, "it fits");
        assert_eq!(super::scrolled_by((8, 17.0, 68.0), (3999, 16_000)), 0.0, "waiting");
        assert_eq!(super::scrolled_by((8, 17.0, 68.0), (4000 + 117 * 10, 16_000)), 10.0);
        assert_eq!(super::scrolled_by((8, 17.0, 68.0), (60_000, 16_000)), 68.0, "the last line in");
    }

    /// A cinematic blacks out the frame outside the band once it has closed; a fade to black
    /// darkens the rest.
    #[test]
    fn a_closed_band_is_letterboxed() {
        let mut shown = Presentation::new();
        shown.set_cinematic(true);
        shown.fade(false);
        shown.set_time(std::time::Duration::from_secs(4));
        let (width, height) = (16u32, 120u32);
        let mut pixels = vec![0x00ff_ffffu32; (width * height) as usize];
        shade(&shown, (width, height), &mut Canvas::new(&mut pixels));
        assert!(pixels.iter().all(|p| *p == 0), "black bars and a black scene");
        let mut lit = Presentation::new();
        lit.set_cinematic(true);
        lit.set_time(std::time::Duration::from_secs(4));
        let mut pixels = vec![0x00ff_ffffu32; (width * height) as usize];
        shade(&lit, (width, height), &mut Canvas::new(&mut pixels));
        assert_eq!(pixels[0], 0, "the top bar");
        assert_eq!(pixels[(60 * width) as usize], 0x00ff_ffff, "the band shows the scene");
        assert_eq!(pixels[(119 * width) as usize], 0, "the bottom bar");
    }
}

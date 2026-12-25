//! The text over units (`notes/rendering.md` 10.4.1): the owner's name over the single unit of
//! another player under the mouse.
//!
//! `EEROUnits` slot 3 (0050dc3a) runs `FUN_0050bd9d` over the frame's render records outside
//! the editor. A record says something when its unit has a current action (`+0x11c`, the
//! action's id from `u+0x1e8`, set by `FillRenderRecord_00502622`). Its text (`+0xc8`) is
//! empty, or the unit's class name for the record of the unit under the mouse (00502d8a); a
//! text that is not empty and starts with a space would be drawn at the record's place, but no
//! record is given one. Otherwise only the record kept in `DAT_009128a4` draws: the hovered
//! unit when its owner is neither the world (player 0) nor the viewer (00502ed4). Its text is
//! `"%s"` (008a6a60) of `DAT_00912890`, which `FillRenderRecord` sets to the owner's name
//! (`player+0x24`) for a human (`EEPlayer` slot 29) or a player whose civilization is untouched
//! (`EECivilization +0x3d`, `FUN_00521b3b`), and to its civilization's name (`player+0x488`)
//! otherwise.
//!
//! The text is a `GEText` in `gFontTahoma9`, or `12` from 1280 pixels across and `16` from 1600
//! (`UIFontTable::FindOrCreateFont(face 4, 0, 2, size)`: a regular face whose em is that many
//! pixels, anti-aliased), centred across (alignment 1: `DX7Rasterizer::Draw` takes half the
//! extent from x), its top at the point the status bars stand on less 5 a health row and 10
//! (`DAT_00825acc`, `DAT_00825ad0`), in the owner's colour (record `+0x40`, `player+0x438`) on
//! no background. `UIForm::DrawClippedText` draws it clipped to the world above the panel's top
//! (0.7135 of the height, `DAT_0082c44c`) when it ends above it, below it between the side
//! panels (0.1807 of the width each, `DAT_0082c450`; on the left only while the viewer has a
//! selection, `DAT_00912ff0` from 0050deba) when it starts below, and in both parts otherwise.

use crate::sim::Labels;
use view::font::Font;
use view::interface::Frame;

/// The panel's top over the screen's height (`DAT_0082c44c`, 548 of 768).
pub const PANEL_TOP: f32 = 0.713_541_7;
/// A side panel's width over the screen's width (`DAT_0082c450`, 185 of 1024).
pub const SIDE_PANEL: f32 = 0.180_664_06;
/// How far above the bars' point the text's top stands: 5 a health row (`DAT_00825acc`) and
/// 10 more (`DAT_00825ad0`).
pub const ROW_LIFT: f32 = 5.0;
pub const LIFT: f32 = 10.0;
/// The language DLL's string that names the face (`gFontTahoma9` and its sizes, 0053799e).
const FACE_STRING: u32 = 4;

const _: () = assert!(PANEL_TOP > 0.5 && PANEL_TOP < 1.0, "the panel is the bottom part");
const _: () = assert!(SIDE_PANEL > 0.0 && SIDE_PANEL < 0.5, "two side panels fit");

/// The face's file: string 4 of the language DLL as the system names its file, or the fallback.
pub fn face(strings: Option<&[u8]>) -> String {
    let mut name = [0u16; 64];
    let found = strings.and_then(|dll| {
        let length = db::strings::string(dll, FACE_STRING, &mut name).ok()?;
        let face = String::from_utf16(&name[..length]).ok().filter(|n| !n.is_empty())?;
        platform::font_file(&face, false)
    });
    let path = found.unwrap_or_else(|| crate::hud::SYSTEM_FONT.to_owned());
    assert!(!path.is_empty(), "a path");
    assert!(path.len() < 4096, "a bounded path");
    path
}

/// The em in pixels for a screen `width` pixels across (0050bec7): 16 from 1600, 12 from 1280,
/// else 9.
pub fn font_pixels(width: u32) -> f32 {
    let pixels = if width >= 1600 {
        16.0
    } else if width >= 1280 {
        12.0
    } else {
        9.0
    };
    assert!((9.0..=16.0).contains(&pixels), "one of the three fonts");
    assert!(width >= 1280 || pixels == 9.0, "the small font below 1280");
    pixels
}

/// The name written over a unit of `owner` (`DAT_00912890`, 00502ef4): the player's name for a
/// human, else its civilization's. The original also writes the player's name for a computer
/// whose civilization is untouched (`+0x3d`: nothing bought, no name given); the port does not
/// keep that flag, and takes an empty civilization name for it, as such a civilization has
/// none **[port]**.
pub fn owner_name(labels: &Labels, owner: u8, human: bool) -> &str {
    let Some((name, civilization)) = labels.get(&owner) else { return "" };
    let chosen = if human || civilization.is_empty() { name } else { civilization };
    assert!(chosen.len() <= name.len().max(civilization.len()), "one of the two");
    assert!(owner != 0 || chosen.is_empty() || labels.contains_key(&0), "a labelled slot");
    chosen.as_str()
}

/// Whether the hovered unit's record draws its owner's name: its owner is neither the world
/// nor the viewer, and it has a current action (`+0x11c`).
pub fn speaks(owner: u8, viewer: u8, action: u16) -> bool {
    let shown = owner != 0 && owner != viewer && action != 0;
    assert!(!shown || owner != viewer, "never the viewer's own");
    assert!(!shown || action != 0, "a unit with an action");
    shown
}

/// The text's top for the bars' point at `point_y` with `rows` health rows (the record's
/// `+0x5c` list: the unit's own, then for the viewer's or an ally's its passengers'):
/// `(y − rows × 5) − 10`, worked on the x87 stack and stored once (0050c0b6).
pub fn text_top(point_y: f32, rows: u32) -> f32 {
    assert!(rows >= 1, "the unit's own row at least");
    assert!(point_y.is_finite(), "a projected point");
    #[allow(clippy::cast_possible_truncation, reason = "back to the float x87 stores")]
    let top =
        ((f64::from(point_y) - f64::from(rows) * f64::from(ROW_LIFT)) - f64::from(LIFT)) as f32;
    assert!(top < point_y, "above its point");
    top
}

/// The two clip rectangles (`[left, top, right, bottom]`, floored as `DX7Rasterizer::Draw`
/// floors them): the world above the panel's top, and the part below it between the side
/// panels, the left one only while `side_panel` (`DAT_00912ff0`).
pub fn clips((width, height): (u32, u32), side_panel: bool) -> ([f32; 4], [f32; 4]) {
    assert!(width > 0 && height > 0, "a screen");
    let line = panel_line(height);
    #[allow(clippy::cast_precision_loss, reason = "screen sizes")]
    let (w, h) = (width as f32, height as f32);
    #[allow(clippy::cast_possible_truncation, reason = "back to the float x87 stores")]
    let side = (f64::from(w) * f64::from(SIDE_PANEL)) as f32;
    let right = w - side;
    let above = [0.0, 0.0, w, line.floor()];
    let below = [if side_panel { side.floor() } else { 0.0 }, line.floor(), right.floor(), h];
    assert!(above[3] <= below[1] && below[1] < h, "the second below the first");
    assert!(below[0] < below[2], "a band between the panels");
    (above, below)
}

/// The panel's top, `height × 0.7135` as one float (`fStack_20`, 0050be5f).
fn panel_line(height: u32) -> f32 {
    #[allow(clippy::cast_possible_truncation, reason = "back to the float x87 stores")]
    let line = (f64::from(height) * f64::from(PANEL_TOP)) as f32;
    assert!(line > 0.0, "inside the screen");
    #[allow(clippy::cast_precision_loss, reason = "screen sizes")]
    let inside = line < height as f32;
    assert!(inside, "above the bottom");
    line
}

/// Which clips a text at `top`, `extent` pixels high, is drawn in (0050bfb9): the upper alone
/// when `top + extent` is above the panel's line, the lower alone when `top − extent` is below
/// it, both otherwise. Worked on the x87 stack, so in double precision.
pub fn parts(top: f32, extent: f32, height: u32) -> (bool, bool) {
    assert!(extent >= 0.0, "a height");
    let line = f64::from(panel_line(height));
    let (top, extent) = (f64::from(top), f64::from(extent));
    let parts = if top + extent < line { (true, false) } else { (top - extent <= line, true) };
    assert!(parts.0 || parts.1, "drawn somewhere");
    parts
}

/// GDI's measure of `text` at `pixels` per em: the advance in whole pixels (each glyph's
/// rounded, as a hinted font's are), and the ascent and the cell's height (`tmAscent`,
/// `tmHeight`) rounded from the font's ascender and descender.
pub fn measure(font: &Font<'_>, text: &str, pixels: f32) -> (i32, i32, i32) {
    assert!(pixels > 0.0 && pixels < 128.0, "a readable size");
    let (above, below) = font.line(pixels);
    let wide = font.width(text.chars().take(256), pixels);
    #[allow(clippy::cast_possible_truncation, reason = "small glyphs")]
    let whole = |v: f32| (v + 0.5).floor() as i32;
    let (advance, ascent, descent) = (whole(wide), whole(above), whole(below));
    assert!(advance >= 0, "text advances rightward");
    assert!(ascent > 0 && descent >= 0, "a cell");
    (advance, ascent, ascent + descent)
}

/// Draws `text` over the bars' point `point` (a projected pixel) with `rows` health rows, in
/// `colour`, as [`crate::unit_names`] says, on a frame the size of the screen. Returns how many
/// of the two clips it was drawn in.
pub fn draw(
    font: &Font<'_>,
    (text, colour): (&str, u32),
    (point, rows): ((f32, f32), u32),
    side_panel: bool,
    frame: &mut Frame<'_>,
) -> u32 {
    assert_eq!(colour >> 24, 0, "a frame's colour");
    let size = (frame.width, frame.height);
    if text.is_empty() {
        return 0;
    }
    let pixels = font_pixels(size.0);
    let (advance, ascent, extent) = measure(font, text, pixels);
    // The location is the point across and the lifted top down; `Draw` takes half the extent
    // from x (alignment 1) and hands both to `ExtTextOut` truncated (`FUN_1000ee9e`).
    #[allow(clippy::cast_precision_loss, reason = "small widths")]
    let left = point.0 - (advance / 2) as f32;
    let top = text_top(point.1, rows);
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "pixels")]
    let at = ((left as i32) as f32, (top as i32) as f32 + ascent as f32);
    #[allow(clippy::cast_precision_loss, reason = "a small cell")]
    let (upper, lower) = parts(top, extent as f32, size.1);
    let (above, below) = clips(size, side_panel);
    let mut scratch = crate::text_scratch::take();
    let mut drawn = 0;
    for clip in [upper.then_some(above), lower.then_some(below)].into_iter().flatten() {
        view::font::draw_text_within(font, text, (pixels, colour), at, clip, frame, &mut scratch);
        drawn += 1;
    }
    assert!((1..=2).contains(&drawn), "one clip or both");
    assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
    drawn
}

#[cfg(test)]
mod tests {
    use super::{clips, draw, font_pixels, owner_name, parts, speaks, text_top};

    /// The font follows the screen's width as 0050bec7 compares it: 9 below 1280, 12 from
    /// 1280, 16 from 1600.
    #[test]
    fn the_font_grows_with_the_screen() {
        assert_eq!(font_pixels(800), 9.0);
        assert_eq!(font_pixels(1279), 9.0);
        assert_eq!(font_pixels(1280), 12.0);
        assert_eq!(font_pixels(1599), 12.0);
        assert_eq!(font_pixels(1600), 16.0);
    }

    /// Only another player's unit with an action speaks: not the world's, not the viewer's,
    /// not one whose record has no action.
    #[test]
    fn only_another_players_unit_with_an_action_speaks() {
        assert!(speaks(2, 1, 1000));
        assert!(!speaks(0, 1, 1000), "the world");
        assert!(!speaks(1, 1, 1000), "the viewer's own");
        assert!(!speaks(2, 1, 0), "no action");
    }

    /// A human's name is its own; a computer's its civilization's, or its own when the
    /// civilization has no name.
    #[test]
    fn the_name_is_the_players_or_its_civilizations() {
        let mut labels = crate::sim::Labels::new();
        labels.insert(2, ("Napoleon".to_owned(), "French".to_owned()));
        labels.insert(3, ("Wellington".to_owned(), String::new()));
        assert_eq!(owner_name(&labels, 2, true), "Napoleon");
        assert_eq!(owner_name(&labels, 2, false), "French");
        assert_eq!(owner_name(&labels, 3, false), "Wellington");
        assert_eq!(owner_name(&labels, 4, false), "");
    }

    /// The text's top is the point less 5 a row and 10: one row puts it 15 above.
    #[test]
    fn the_text_stands_above_the_bars() {
        assert_eq!(text_top(100.0, 1), 85.0);
        assert_eq!(text_top(100.25, 2), 80.25);
    }

    /// At 1024 × 768 the panel's top is 548 (the constant's float times 768 is 548.00002) and the
    /// side panels 185 pixels each; the left one counts only with a selection.
    #[test]
    fn the_clips_are_the_world_above_and_between_the_panels() {
        let (above, below) = clips((1024, 768), true);
        assert_eq!(above, [0.0, 0.0, 1024.0, 548.0]);
        assert_eq!(below, [185.0, 548.0, 839.0, 768.0]);
        let (_, open) = clips((1024, 768), false);
        assert_eq!(open[0], 0.0, "the whole left without a selection");
    }

    /// A text wholly above the line is drawn above, one wholly below below, one across both.
    #[test]
    fn a_text_across_the_line_is_drawn_in_both() {
        assert_eq!(parts(500.0, 11.0, 768), (true, false));
        assert_eq!(parts(540.0, 11.0, 768), (true, true));
        assert_eq!(parts(600.0, 11.0, 768), (false, true));
    }

    /// Over Waterloo's world as it starts, with the in-game form's face: the units of a player
    /// other than the viewer have actions, so they speak; the owner's name is drawn in the
    /// owner's colour, centred over the bars' point and above it; at the panel's line it is
    /// cut, nothing of it inside the side panels below the line.
    #[test]
    fn a_hovered_enemy_shows_its_owners_name() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let (sim, _, (labels, _)) = crate::sim::Sim::for_scenario(&root, Some(path)).unwrap();
        let mut sim = sim.unwrap();
        let mut world = sim.world().unwrap();
        for _ in 0..20 {
            world.step();
        }
        let viewer = 1;
        let speaking: Vec<_> = world
            .units()
            .iter()
            .filter(|u| u.alive && speaks(u.owner, viewer, u.action))
            .copied()
            .collect();
        let others = world.units().iter().filter(|u| u.alive && u.owner > 1).count();
        eprintln!("{} of {others} other players' units have an action", speaking.len());
        let unit = speaking.first().expect("another player's unit with an action");
        let hud = crate::hud::Hud::load(&root, crate::hud::IN_GAME_FORM).unwrap();
        let font = hud.unit_name_font().expect("a face");
        let name = owner_name(&labels, unit.owner, world.is_human(unit.owner));
        let name = if name.is_empty() { "Player" } else { name };
        let (width, height) = (1024u32, 768u32);
        let colour = 0x00ff_2010;
        let draw = |point: (f32, f32), side: bool| {
            let mut pixels = vec![0u32; (width * height) as usize];
            let mut frame = view::interface::Frame::new(width, height, &mut pixels);
            let parts = draw(&font, (name, colour), (point, 1), side, &mut frame);
            (pixels, parts)
        };
        let (pixels, parts) = draw((500.0, 300.0), true);
        assert_eq!(parts, 1, "wholly above the panel");
        let lit: Vec<(u32, u32)> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .filter(|(x, y)| pixels[(y * width + x) as usize] != 0)
            .collect();
        assert!(!lit.is_empty(), "the name {name:?} is drawn");
        assert!(lit.iter().all(|(_, y)| *y < 300), "above the bars' point");
        assert!(lit.iter().any(|(_, y)| *y < 290 && *y >= 280), "15 above it, 11 high");
        let (left, right) = lit.iter().fold((u32::MAX, 0), |(l, r), (x, _)| (l.min(*x), r.max(*x)));
        assert!(left < 500 && right > 500, "centred across: {left}..{right}");
        // In the owner's colour over black: no channel past the colour's, the strongest near it.
        let channel = |p: u32, shift: u32| p >> shift & 0xff;
        let within = |p: &u32| [16, 8, 0].iter().all(|s| channel(*p, *s) <= channel(colour, *s));
        assert!(pixels.iter().all(within), "in the owner's colour, blended over black");
        let reddest = pixels.iter().map(|p| channel(*p, 16)).max().unwrap_or(0);
        assert!(reddest >= 0xc0, "a glyph's stem nearly covers its pixels: {reddest:#x}");
        // At the panel's line, beside the left panel: the part above is drawn, the part below
        // the line inside the side panel is not.
        let (pixels, parts) = draw((150.0, 558.0), true);
        assert_eq!(parts, 2, "across the line");
        let below_in_panel =
            (548..height).any(|y| (0..185).any(|x| pixels[(y * width + x) as usize] != 0));
        let above = (0..548).any(|y| (0..width).any(|x| pixels[(y * width + x) as usize] != 0));
        assert!(above && !below_in_panel, "cut at the line and at the panel");
        let (pixels, _) = draw((150.0, 558.0), false);
        let below = (548..height).any(|y| (0..185).any(|x| pixels[(y * width + x) as usize] != 0));
        assert!(below, "without a selection the left panel does not cut it");
    }
}

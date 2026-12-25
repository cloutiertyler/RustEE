//! The map's view under the editor's panel (`EEUIFScenarioEditor::SetGameView` 0058f883,
//! `notes/scenario-editor.md` 8.4): the rectangle of the screen the scene is drawn into and
//! every click on the map is read through.
//!
//! **The original [sure].** The editor opens on a view 800 by 438 from the screen's top left
//! (`EEUIFScenarioEditor::Open` 0058f363); the Units tab narrows it to start at x 225, beside its
//! column (`EESEUnit::OnShow` 0058bf37), and widens it again as it is left (`OnHide` 0058bd25);
//! the trigger screen shortens it to 279 high (`EESETriggerScreen::OnShow` 0056ce77) and Hide UI
//! gives the 438 back (0056c7d7). Under the editor's flag the rectangle is taken as it is given
//! (`FUN_005351e8` scales it to the screen only outside the editor); the port scales it from
//! the 800 by 600 design as it scales the panel **[port]**. The camera projects into the view,
//! so its target is the view's centre, not the screen's.
//!
//! **The port.** [`View::of`] gives the rectangle in frame pixels for the tab shown; the frame
//! draws the scene into a buffer of the view's size and [`View::show`] puts it in place. Every
//! question of what lies under the mouse (`Editing::tile_under`, `unit_under`, the lasso, the
//! right button) asks [`View::pixel`] for the point in the view and [`View::size`] for its size.

use super::panel::{self, DESIGN, PANEL_TOP, Tab};
use view::layout::Rectangle;

/// The view's rectangle on the frame, in whole pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct View {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

/// The Units tab's view starts beside its column (0058bf37: x 225).
const UNITS_LEFT: f32 = 225.0;
const _: () = assert!(UNITS_LEFT < DESIGN.0, "a view right of the column");

impl View {
    /// The whole frame of `size`, as tests and a frame not yet drawn take it.
    pub(super) fn whole(size: (u32, u32)) -> View {
        assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
        let view = View { left: 0, top: 0, width: size.0, height: size.1 };
        assert_eq!(view.size(), size, "all of it");
        view
    }

    /// The view on a frame of `size` while `tab` shows: 800 by 438 from the top left, from x 225
    /// in the Units tab, 279 high over the trigger screen.
    pub(super) fn of(tab: Tab, size: (u32, u32)) -> View {
        let left = if tab == Tab::Units { UNITS_LEFT } else { 0.0 };
        let bottom = if tab == Tab::Triggers { tab.top() } else { PANEL_TOP };
        let design = Rectangle { left, top: 0.0, right: DESIGN.0, bottom };
        let frame = panel::to_frame(design, size);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "pixels")]
        let edge = |at: f32, most: u32| (at.round().max(0.0) as u32).min(most);
        let (left, right) = (edge(frame.left, size.0), edge(frame.right, size.0));
        let (top, bottom) = (edge(frame.top, size.1), edge(frame.bottom, size.1));
        let view = View { left, top, width: (right - left).max(1), height: (bottom - top).max(1) };
        assert!(view.left + view.width <= size.0.max(1), "inside the frame across");
        assert!(view.top + view.height <= size.1.max(1), "inside the frame down");
        view
    }

    /// The view's size in pixels, which the camera projects into.
    pub(super) fn size(self) -> (u32, u32) {
        assert!(self.width > 0, "pixels across");
        assert!(self.height > 0, "pixels down");
        (self.width, self.height)
    }

    /// Frame point `at` as a point of the view (outside it when `at` is).
    pub(super) fn pixel(self, (x, y): (i32, i32)) -> (i32, i32) {
        let (left, top) = (i32::try_from(self.left), i32::try_from(self.top));
        let (left, top) = (left.unwrap_or(i32::MAX), top.unwrap_or(i32::MAX));
        let point = (x.saturating_sub(left), y.saturating_sub(top));
        assert!(point.0 <= x && point.1 <= y, "moved up and left at most");
        assert!(left >= 0 && top >= 0, "a view on the frame");
        point
    }

    /// Whether frame point `at` lies on the view.
    pub(super) fn holds(self, at: (i32, i32)) -> bool {
        let holds = self.pixel(at) == self.inside(at);
        assert!(!holds || (at.0 >= 0 && at.1 >= 0), "on the frame");
        assert!(self.width > 0 && self.height > 0, "a view with pixels");
        holds
    }

    /// Frame point `at` moved onto the view ([`Self::inside`]), still a point of the frame.
    pub(super) fn held(self, at: (i32, i32)) -> (i32, i32) {
        let (x, y) = self.inside(at);
        let (left, top) = (i32::try_from(self.left), i32::try_from(self.top));
        let held = (x + left.unwrap_or(0), y + top.unwrap_or(0));
        assert_eq!(self.pixel(held), (x, y), "the same point");
        assert!(!self.holds(at) || held == at, "one on the view stays");
        held
    }

    /// Frame point `at` as a point of the view, held inside it as the cursor is while it draws
    /// a box or an area on the map (`RTSMouse::SetClipRect` 0053a0ce with the map's rectangle).
    pub(super) fn inside(self, at: (i32, i32)) -> (i32, i32) {
        let edge = |size: u32| i32::try_from(size).unwrap_or(i32::MAX) - 1;
        let (x, y) = self.pixel(at);
        let held = (x.clamp(0, edge(self.width)), y.clamp(0, edge(self.height)));
        assert!(held.0 >= 0 && held.1 >= 0, "not before its first pixel");
        assert!(held.0 <= edge(self.width) && held.1 <= edge(self.height), "nor past its last");
        held
    }

    /// Draws the scene with `draw` into `drawn`, the view's own pixels, `frame`'s buffers sized
    /// to the view first.
    pub(super) fn draw(
        self,
        frame: &mut crate::scene::Frame,
        drawn: &mut Vec<u32>,
        draw: impl FnOnce(&mut crate::scene::Frame, &mut [u32]) -> u32,
    ) {
        frame.resize(self.size());
        drawn.resize((self.width * self.height) as usize, 0);
        draw(frame, drawn);
        assert!(frame.parts.iter().all(|p| *p < u64::MAX), "the strips' times are counted");
        assert_eq!(drawn.len(), (self.width * self.height) as usize, "the view's pixels");
    }

    /// Puts `drawn`, the view's pixels row by row, in place on the frame of `size`, and clears
    /// what lies outside the view, which the panel then covers.
    pub(super) fn show(self, drawn: &[u32], size: (u32, u32), pixels: &mut [u32]) {
        assert_eq!(drawn.len(), (self.width * self.height) as usize, "the view's pixels");
        assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
        let (width, left) = (self.width as usize, self.left as usize);
        for (y, row) in pixels.chunks_exact_mut(size.0 as usize).enumerate() {
            let Some(from) = y.checked_sub(self.top as usize).filter(|v| *v < self.height as usize)
            else {
                row.fill(0);
                continue;
            };
            row[..left].fill(0);
            row[left..left + width].copy_from_slice(&drawn[from * width..(from + 1) * width]);
            row[left + width..].fill(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Tab, View};

    /// On the 800 by 600 design the view is the original's: 800 by 438, beside the Units tab's
    /// column from x 225, and 279 high over the trigger screen; on a larger frame it scales.
    #[test]
    fn the_view_is_the_originals_rectangle() {
        let design = (800, 600);
        assert_eq!(View::of(Tab::Map, design), View { left: 0, top: 0, width: 800, height: 438 });
        assert_eq!(View::of(Tab::Units, design).left, 225);
        assert_eq!(View::of(Tab::Units, design).size(), (575, 438));
        assert_eq!(View::of(Tab::Triggers, design).size(), (800, 279));
        assert_eq!(View::of(Tab::Map, (1600, 1200)).size(), (1600, 876), "scaled");
        assert_eq!(View::of(Tab::Units, design).pixel((225, 10)), (0, 10), "the view's corner");
    }

    /// With the user's data, Waterloo in the editor at two frame sizes, on the Map and the
    /// Units tabs: the scene is drawn into the view only (above the panel, right of the Units
    /// column), and the picture goes to `game/compare/port-editor-view-*.bmp`. The camera's
    /// target is the view's centre, so the ground at the view's centre is the target's.
    #[test]
    fn the_scene_fills_the_view_only() {
        use super::super::tests::{root, waterloo};
        let Some((mut editing, copy)) = waterloo("view") else { return };
        let words = super::super::Words::load(&root(), editing.world.colours.len());
        let look = super::panel::Look::load(&root());
        let mut brush = super::super::Brush::new(&editing, &words);
        let loaded = crate::scene::Textures::load(&root(), &editing.world);
        let levels = loaded.level_textures();
        let textures = loaded.textures(&levels);
        let sets = loaded.sets(&textures);
        let (shading, water) = crate::shading_and_water(Some(&editing.world));
        let colours = editing.world.colours.clone();
        let tints = crate::scene::tints(&editing.world.map().unwrap(), &shading);
        let camera = {
            let map = editing.world.map().unwrap();
            super::super::opening_camera(copy.to_str().unwrap(), &map)
        };
        let target = root().join("game/compare");
        std::fs::create_dir_all(&target).unwrap();
        for size in [(800u32, 600u32), (1280, 720)] {
            for tab in [Tab::Map, Tab::Units] {
                brush.tab = tab;
                let view = View::of(tab, size);
                let mut frame = crate::scene::Frame::with_water(view.width, view.height, water);
                let mut drawn = vec![0u32; (view.width * view.height) as usize];
                let map = editing.world.map().unwrap();
                frame.draw(
                    &map,
                    (&colours, &tints),
                    (&sets[..], None),
                    &camera,
                    view.size(),
                    &mut drawn,
                );
                let mut pixels = vec![0u32; (size.0 * size.1) as usize];
                view.show(&drawn, size, &mut pixels);
                let middle = (view.top + view.height / 2) * size.0 + view.left + view.width / 2;
                assert_ne!(pixels[middle as usize], 0, "the ground at the view's centre");
                assert_eq!(pixels[((size.1 - 1) * size.0) as usize], 0, "nothing under the panel");
                if tab == Tab::Units {
                    assert_eq!(pixels[(10 * size.0 + 5) as usize], 0, "nothing in the column");
                }
                let controls = editing.controls(&brush, &words);
                super::panel::draw(&look, tab, &controls, size, &mut pixels);
                #[allow(clippy::cast_possible_truncation, reason = "a channel's byte")]
                let mut rgb: Vec<[u8; 3]> =
                    pixels.iter().map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                let image = view::Image { width: size.0, height: size.1, pixels: &mut rgb };
                let mut out = vec![0u8; view::bmp_bytes(size.0, size.1) as usize];
                let length = view::write_bmp(&image, &mut out);
                let name = format!("port-editor-view-{tab:?}-{}x{}.bmp", size.0, size.1);
                std::fs::write(target.join(&name), &out[..length]).unwrap();
                print_half(&name, size, &pixels);
            }
        }
        std::fs::remove_file(&copy).unwrap();
    }

    /// A half-size BMP of `pixels` on the test's output as base64 between markers, for a
    /// person reading the run's log from another machine (`--nocapture`).
    fn print_half(name: &str, size: (u32, u32), pixels: &[u32]) {
        let half = (size.0 / 2, size.1 / 2);
        #[allow(clippy::cast_possible_truncation, reason = "a channel's byte")]
        let mut rgb: Vec<[u8; 3]> = (0..half.1)
            .flat_map(|y| (0..half.0).map(move |x| (x, y)))
            .map(|(x, y)| pixels[(y * 2 * size.0 + x * 2) as usize])
            .map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
            .collect();
        let image = view::Image { width: half.0, height: half.1, pixels: &mut rgb };
        let mut out = vec![0u8; view::bmp_bytes(half.0, half.1) as usize];
        let length = view::write_bmp(&image, &mut out);
        let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut text = String::new();
        for chunk in out[..length].chunks(3) {
            let word = chunk
                .iter()
                .enumerate()
                .fold(0u32, |w, (at, b)| w | u32::from(*b) << (16 - 8 * at));
            for at in 0..4 {
                let symbol = if at <= chunk.len() {
                    table[(word >> (18 - 6 * at) & 63) as usize]
                } else {
                    b'='
                };
                text.push(char::from(symbol));
            }
        }
        println!("BMP-BEGIN {name}\n{text}\nBMP-END");
    }

    /// The drawn view lands in its rectangle and everything else is cleared.
    #[test]
    fn the_view_is_shown_in_place() {
        let view = View { left: 1, top: 1, width: 2, height: 1 };
        let mut pixels = vec![9u32; 4 * 3];
        view.show(&[5, 6], (4, 3), &mut pixels);
        assert_eq!(pixels, [0, 0, 0, 0, 0, 5, 6, 0, 0, 0, 0, 0]);
    }
}

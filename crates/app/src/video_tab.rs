//! The settings screen's video tab (`notes/platform.md` 6, `notes/interface.md` 10): its
//! rendering system list (`dbuicontrols` 153, filled by `FUN_005c843e` with the rasterizers'
//! names, the current one selected), its screen resolution list (155, `FUN_005c82ac`, through
//! `crate::video_modes`) and its vertical sync check box (3029, `DAT_0091945c`). OK
//! (`FUN_005c76a2`) takes the rasterizer and the mode chosen and saves them.
//!
//! The port's rasterizers are its renderers (software, OpenGL, Metal); the one chosen draws
//! from the next game, a process of its own, where the original swaps its Direct3D device under
//! the menus at once (`ChangeRasterizer_0065f21a`): the menus look the same with each, and the
//! list is hidden over a game in both. Its modes are the screen's own, read by the platform; the mode chosen
//! fixes the frame at its size (`display::Resolution::Fixed`) at once, scaled to the window or
//! the full screen, rather than switching the screen's own mode as the original's exclusive
//! full screen does. The port follows the window by default; that is kept unless another line
//! is chosen.

use crate::preferences::{Preferences, Renderer};
use crate::video_modes::{self, Mode};

/// The tab's controls (`dbuicontrols` positions).
pub const RENDERER_LIST: u32 = 153;
pub const RESOLUTION_LIST: u32 = 155;
pub const VSYNC_CHECK: u32 = 3029;

/// The renderers listed, in order, with their names as the list shows them.
#[cfg(target_os = "macos")]
const RENDERERS: [(Renderer, &str); 3] =
    [(Renderer::Software, "Software"), (Renderer::OpenGl, "OpenGL"), (Renderer::Metal, "Metal")];
#[cfg(not(target_os = "macos"))]
const RENDERERS: [(Renderer, &str); 2] =
    [(Renderer::Software, "Software"), (Renderer::OpenGl, "OpenGL")];

/// The tab's lists and what they showed as the screen opened.
#[derive(Clone, Debug)]
pub struct VideoTab {
    /// The resolution list's modes, largest first, and its state.
    pub modes: Vec<Mode>,
    pub resolutions: view::controls::ListBox,
    pub renderers: view::controls::ListBox,
    /// The lines selected as the screen opened, so that OK changes only what was changed.
    opened: (Option<u32>, Option<u32>),
}

impl Default for VideoTab {
    fn default() -> VideoTab {
        VideoTab {
            modes: Vec::new(),
            resolutions: view::controls::ListBox::new(0, 1),
            renderers: view::controls::ListBox::new(0, 1),
            opened: (None, None),
        }
    }
}

impl VideoTab {
    /// The tab as the screen opens on `kept`, over the screen's display `modes` (the platform's
    /// list; empty without a window): the modes the game offers, every one drawn in 32 bits
    /// and no video memory reported, sorted and the current one selected; and the renderers,
    /// the kept one selected. `pages` are how many lines each list shows.
    pub fn open(
        kept: &Preferences,
        modes: &[platform::DisplayMode],
        frame: (u32, u32),
        pages: (u32, u32),
    ) -> VideoTab {
        let read: Vec<Mode> = modes
            .iter()
            .take(video_modes::MODES_MAX)
            .map(|m| Mode {
                width: m.width,
                height: m.height,
                refresh_hz: m.refresh_hz,
                bits: m.bits,
            })
            .collect();
        let sorted = video_modes::sorted(&video_modes::offered(&read, true, None));
        let current = match kept.resolution {
            crate::display::Resolution::Fixed((w, h)) => (w, h, 32),
            crate::display::Resolution::Window => (frame.0, frame.1, 32),
        };
        let count = u32::try_from(sorted.len()).expect("a bounded list");
        let mut resolutions = view::controls::ListBox::new(count, pages.1);
        if count > 0 {
            resolutions.select(video_modes::selection(&sorted, current));
        }
        let mut renderers =
            view::controls::ListBox::new(u32::try_from(RENDERERS.len()).expect("a few"), pages.0);
        if let Some(at) = RENDERERS.iter().position(|(r, _)| *r == kept.renderer) {
            renderers.select(u32::try_from(at).expect("a few renderers"));
        }
        let opened = (renderers.selected(), resolutions.selected());
        let made = VideoTab { modes: sorted, resolutions, renderers, opened };
        assert_eq!(made.modes.len(), made.resolutions.count() as usize, "a line a mode");
        assert!(count == 0 || made.resolutions.selected().is_some(), "a mode selected");
        made
    }

    /// The resolution list over another screen's `modes`, its current mode selected, as a choice
    /// in the video card combo refills it (`EEUIEGSEVideoCardComboBox::ProcessEvent` 005c6fbd:
    /// `FillDisplayModeList_005c82ac`). The rendering systems keep their line.
    pub fn refill(
        &mut self,
        kept: &Preferences,
        modes: &[platform::DisplayMode],
        frame: (u32, u32),
    ) {
        let pages = (self.renderers.page(), self.resolutions.page());
        let filled = VideoTab::open(kept, modes, frame, pages);
        self.opened.1 = filled.opened.1;
        (self.modes, self.resolutions) = (filled.modes, filled.resolutions);
        assert_eq!(self.modes.len(), self.resolutions.count() as usize, "a line a mode");
        assert_eq!(self.opened.1, self.resolutions.selected(), "nothing chosen yet");
    }

    /// Puts the lists back to the options' defaults, as Restore Defaults does
    /// (`ApplyDefaultGameSettingsToForm_005c7bca` runs the video filler `FUN_005c7e4a` over the
    /// defaults: `FUN_005c843e` selects the rasterizer and `FUN_005c82ac` the mode they name).
    /// `frame` is the size the window follows. The lines OK compares with stay those the screen
    /// opened with, so OK then keeps a default that differs from them.
    pub fn restore(&mut self, defaults: &Preferences, frame: (u32, u32)) {
        let current = match defaults.resolution {
            crate::display::Resolution::Fixed((w, h)) => (w, h, 32),
            crate::display::Resolution::Window => (frame.0, frame.1, 32),
        };
        if !self.modes.is_empty() {
            self.resolutions.select(video_modes::selection(&self.modes, current));
        }
        if let Some(at) = RENDERERS.iter().position(|(r, _)| *r == defaults.renderer) {
            self.renderers.select(u32::try_from(at).expect("a few renderers"));
        }
        assert!(self.modes.is_empty() || self.resolutions.selected().is_some(), "a mode selected");
        assert!(self.renderers.selected().is_some(), "a renderer selected");
    }

    /// The resolution list's lines (`%u x %u x %u Bit`).
    pub fn resolution_lines(&self) -> Vec<String> {
        let lines: Vec<String> = self.modes.iter().map(video_modes::label).collect();
        assert_eq!(lines.len(), self.modes.len(), "a line a mode");
        assert!(lines.iter().all(|l| l.ends_with(" Bit")), "the original's lines");
        lines
    }

    /// The rendering system list's lines.
    pub fn renderer_lines() -> Vec<String> {
        let lines: Vec<String> = RENDERERS.iter().map(|(_, name)| (*name).to_owned()).collect();
        assert_eq!(lines.len(), RENDERERS.len(), "a line a renderer");
        assert!(lines.iter().all(|l| !l.is_empty()), "named");
        lines
    }

    /// The options OK keeps from the tab over `kept` (`FUN_005c76a2`): the renderer and the
    /// resolution, each only when its line changed, and vertical sync as `vsync` is checked.
    /// Returns them with the frame size to fix, when a resolution was chosen.
    pub fn read(
        &self,
        kept: &Preferences,
        vsync: Option<bool>,
    ) -> (Preferences, Option<(u32, u32)>) {
        let mut found = *kept;
        if self.renderers.selected() != self.opened.0
            && let Some(line) = self.renderers.selected()
        {
            found.renderer = RENDERERS[line as usize].0;
        }
        let mut chosen = None;
        if self.resolutions.selected() != self.opened.1
            && let Some(mode) = self.resolutions.selected().map(|l| self.modes[l as usize])
        {
            let size = (mode.width, mode.height);
            // `EESetVideoMode`'s search, the best refresh rate asked: the mode it would set.
            let set =
                video_modes::switch_to(&self.modes, (mode.width, mode.height, mode.bits), true);
            if let Some(at) = set {
                let set = self.modes[at as usize];
                eprintln!(
                    "video mode: {}x{}x{} at {}Hz",
                    set.width, set.height, set.bits, set.refresh_hz
                );
            }
            if set.is_some() && crate::display::Resolution::Fixed(size).drawable() {
                found.resolution = crate::display::Resolution::Fixed(size);
                chosen = Some(size);
            }
        }
        found.vsync = vsync.unwrap_or(kept.vsync);
        found.graphics.checks[crate::graphics_quality::VSYNC] = found.vsync;
        assert!(chosen.is_none_or(|s| found.resolution == crate::display::Resolution::Fixed(s)));
        assert!(chosen.is_some() || found.resolution == kept.resolution, "kept unless chosen");
        (found, chosen)
    }
}

#[cfg(test)]
mod tests {
    use super::VideoTab;
    use crate::display::Resolution;
    use crate::preferences::{Preferences, Renderer};

    fn mode(width: u32, height: u32, refresh_hz: u32) -> platform::DisplayMode {
        platform::DisplayMode { width, height, refresh_hz, bits: 32 }
    }

    /// The screen's modes become the list's lines, largest first with each size once; the
    /// kept fixed size is selected; OK without a change keeps the options, and a new line
    /// fixes the frame at its size.
    #[test]
    fn the_resolution_list_follows_the_original() {
        let modes =
            [mode(800, 600, 60), mode(800, 600, 75), mode(1024, 768, 60), mode(640, 400, 60)];
        let kept = Preferences {
            resolution: Resolution::Fixed((800, 600)),
            renderer: Renderer::Software,
            ..Preferences::default()
        };
        let mut tab = VideoTab::open(&kept, &modes, (800, 600), (4, 8));
        assert_eq!(tab.resolution_lines(), ["1024 x 768 x 32 Bit", "800 x 600 x 32 Bit"]);
        assert_eq!(tab.resolutions.selected(), Some(1), "the kept size");
        assert_eq!(tab.renderers.selected(), Some(0), "software");
        let (same, chosen) = tab.read(&kept, None);
        assert_eq!((same, chosen), (kept, None), "nothing changed");
        tab.resolutions.select(0);
        tab.renderers.select(1);
        let (changed, chosen) = tab.read(&kept, Some(false));
        assert_eq!(chosen, Some((1024, 768)));
        assert_eq!(changed.resolution, Resolution::Fixed((1024, 768)));
        assert_eq!(changed.renderer, Renderer::OpenGl);
        assert!(!changed.vsync, "the check box's");
    }

    /// Another video card chosen refills the resolution list with its screen's modes, the kept
    /// size selected where it has it, drops a line chosen on the first screen and leaves the
    /// rendering system chosen; OK then changes the size only for a line chosen since.
    #[test]
    fn another_card_refills_the_resolutions() {
        let first = [mode(800, 600, 60), mode(1024, 768, 60)];
        let second = [mode(800, 600, 60), mode(1280, 960, 60), mode(1600, 1200, 60)];
        let kept =
            Preferences { resolution: Resolution::Fixed((800, 600)), ..Preferences::default() };
        let mut tab = VideoTab::open(&kept, &first, (800, 600), (4, 8));
        tab.resolutions.select(0);
        tab.renderers.select(1);
        tab.refill(&kept, &second, (800, 600));
        assert_eq!(tab.resolution_lines().len(), 3, "the second screen's");
        assert_eq!(tab.resolutions.selected(), Some(2), "the kept size");
        assert_eq!(tab.renderers.selected(), Some(1), "as chosen");
        assert_eq!(tab.read(&kept, None).1, None, "no size chosen");
        tab.resolutions.select(0);
        assert_eq!(tab.read(&kept, None).1, Some((1600, 1200)));
    }

    /// Restore Defaults puts the lists back to the defaults' renderer and mode and leaves what
    /// OK compares with, so a default that differs from the opened lines is kept.
    #[test]
    fn restoring_defaults_reselects_the_lists() {
        let modes = [mode(800, 600, 60), mode(1024, 768, 60)];
        let kept = Preferences {
            resolution: Resolution::Fixed((1024, 768)),
            renderer: Renderer::OpenGl,
            ..Preferences::default()
        };
        let mut tab = VideoTab::open(&kept, &modes, (800, 600), (4, 8));
        assert_eq!((tab.renderers.selected(), tab.resolutions.selected()), (Some(1), Some(0)));
        let defaults = Preferences {
            resolution: Resolution::Fixed((800, 600)),
            renderer: Renderer::Software,
            ..Preferences::default()
        };
        tab.restore(&defaults, (800, 600));
        assert_eq!((tab.renderers.selected(), tab.resolutions.selected()), (Some(0), Some(1)));
        let (found, chosen) = tab.read(&kept, None);
        assert_eq!(chosen, Some((800, 600)), "OK keeps the default mode");
        assert_eq!(found.renderer, Renderer::Software);
    }

    /// Following the window, the line selected is the window's size when the screen has it,
    /// else the first; OK leaves the window followed unless another line is chosen.
    #[test]
    fn following_the_window_is_kept() {
        let modes = [mode(1024, 768, 60), mode(1280, 800, 60)];
        let kept = Preferences { resolution: Resolution::Window, ..Preferences::default() };
        let tab = VideoTab::open(&kept, &modes, (1000, 700), (4, 8));
        assert_eq!(tab.resolutions.selected(), Some(0), "no 800 x 600 x 16: the first");
        assert_eq!(tab.read(&kept, None).0.resolution, Resolution::Window, "still followed");
        let none = VideoTab::open(&kept, &[], (800, 600), (4, 8));
        assert!(none.resolution_lines().is_empty() && none.resolutions.selected().is_none());
    }
}

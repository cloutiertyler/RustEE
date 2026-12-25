//! The display: the size the game draws at, which follows the window or is fixed; when the
//! cursor is captured by the window; and where the window goes (`notes/platform.md` 6).
//!
//! The original lists the display modes its video card reports in the settings screen's video
//! tab, each "W x H x B Bit" (`FillDisplayModeList_005c82ac`), and changes the screen's mode to
//! the one chosen (`EESetVideoMode_0053590d`, exclusive full screen). Its interface is laid out
//! for whatever mode that is: every control and background of the in-game form is placed by
//! fractions of the screen (`notes/interface.md` 2), so a widescreen mode gets the same panels
//! stretched to its width. The port, by default, draws at the window's own size in points
//! ([`Resolution::Window`], the port's addition: the window stands in for the display mode), so
//! a wider window gets a wider frame laid out the same way; or at a fixed size
//! ([`Resolution::Fixed`], `resolution=fixed:WxH`), scaled to the window with its aspect kept
//! (`platform::fit`) on black bars, for exact comparisons with the original.
//!
//! The original's mouse is DirectInput's, acquired exclusive and foreground (cooperative level
//! 5, `DISCL_EXCLUSIVE | DISCL_FOREGROUND`, in the engine's `ISInitialize` at 1004a60f): while the
//! game is in front Windows' cursor is hidden and held, and the game moves its own pointer by the
//! mouse's deltas, so it cannot leave the screen; in the background DirectInput lets go, and
//! going to the online lobby unacquires it and shows Windows' cursor where the game's pointer
//! was (`FUN_0067dfc6`; `FUN_0067e542` takes it back). The port captures the same way
//! (`platform::Window::set_cursor_confined`), but only once the person clicks into the window,
//! and Command-Escape lets go ([`Capture`], the port's addition for a game in a window).

use std::sync::atomic::{AtomicU64, Ordering};

/// The fixed resolutions Command-= and Command-- step through, smallest first: the 4:3 and 5:4
/// modes of the original's day at 800 × 600 and up.
pub const RESOLUTIONS: [(u32, u32); 6] =
    [(800, 600), (1024, 768), (1152, 864), (1280, 960), (1280, 1024), (1600, 1200)];

/// The frame size a game starts at with nothing else to go on: the original's first window
/// (800 × 600).
pub const DEFAULT: (u32, u32) = RESOLUTIONS[0];

/// The smallest frame drawn, the window's smallest content in points (`platform`'s
/// `CONTENT_MIN`): the interface's forms are not laid out for less.
pub const FRAME_MIN: (u32, u32) = (320, 240);

const _: () = {
    let mut at = 1;
    while at < RESOLUTIONS.len() {
        let (before, after) = (RESOLUTIONS[at - 1], RESOLUTIONS[at]);
        assert!(before.0 * before.1 < after.0 * after.1, "smallest first");
        assert!(after.0 <= render::raster::SIDE_MAX && after.1 <= render::raster::SIDE_MAX);
        at += 1;
    }
    assert!(FRAME_MIN.0 <= DEFAULT.0 && FRAME_MIN.1 <= DEFAULT.1, "the default is drawable");
};

/// The frame size everything draws at now, width in the high half. It changes only between
/// frames, in the event loop ([`set_frame`]); everything else reads it. It is the executable's
/// one piece of shared state, kept so that the dozens of drawing calls that took a fixed size
/// take the chosen one without a size threaded through each.
static FRAME: AtomicU64 = AtomicU64::new((DEFAULT.0 as u64) << 32 | DEFAULT.1 as u64);

/// Each screen's display modes, as the platform lists them (`platform::Window::display_modes`),
/// for the settings screen's resolution list (`crate::video_tab`), which follows its video card
/// combo. Kept by the event loop as the window starts or changes screen.
static SCREEN_MODES: std::sync::Mutex<Vec<Vec<platform::DisplayMode>>> =
    std::sync::Mutex::new(Vec::new());

/// The sizes in points of the machine's screens, for the settings screen's video card combo
/// (`crate::video_card`), kept as [`SCREEN_MODES`] is.
static SCREEN_SIZES: std::sync::Mutex<Vec<(u32, u32)>> = std::sync::Mutex::new(Vec::new());

/// A screen the settings screen's video card combo chose, to move the window to between frames:
/// its index, or [`NO_SCREEN`].
static CHOSEN_SCREEN: AtomicU64 = AtomicU64::new(NO_SCREEN);
const NO_SCREEN: u64 = u64::MAX;

/// A resolution the settings screen chose, to apply between frames as Command-= does: the size
/// packed as [`FRAME`] is, 0 for none.
static CHOSEN: AtomicU64 = AtomicU64::new(0);

/// Screen `index`'s display modes, as last kept; the first screen's when there is no such one.
pub fn screen_modes(index: u32) -> Vec<platform::DisplayMode> {
    let kept = SCREEN_MODES.lock().map(|m| m.clone()).unwrap_or_default();
    let modes = kept.get(index as usize).or(kept.first()).cloned().unwrap_or_default();
    assert!(modes.len() <= crate::video_modes::MODES_MAX * 4, "a card's modes");
    assert!(modes.iter().all(|m| m.bits > 0), "each with a depth");
    modes
}

/// The sizes of the machine's screens, as last kept.
pub fn screen_sizes() -> Vec<(u32, u32)> {
    let sizes = SCREEN_SIZES.lock().map(|s| s.clone()).unwrap_or_default();
    assert!(sizes.len() <= 64, "a few screens");
    assert!(sizes.iter().all(|s| s.0 > 0 && s.1 > 0), "each with room");
    sizes
}

/// Asks for the window to move to screen `index` between frames, as the screen shortcut does
/// (the video card combo's choice, `FUN_005c76a2` reloading the rasterizer on it).
pub fn choose_screen(index: u32) {
    assert!(index < crate::preferences::MONITORS_MAX, "a screen the options can name");
    CHOSEN_SCREEN.store(u64::from(index), Ordering::Relaxed);
    assert!(u64::from(index) != NO_SCREEN, "told from none chosen");
}

/// The screen chosen since the last frame, if any, taken.
fn take_screen() -> Option<u32> {
    let packed = CHOSEN_SCREEN.swap(NO_SCREEN, Ordering::Relaxed);
    let found = u32::try_from(packed).ok();
    assert!(found.is_some() || packed == NO_SCREEN, "an index whenever one was chosen");
    found
}

/// Keeps every screen's display modes and size.
fn keep_screen_modes(window: &platform::Window) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "whole points")]
    let sizes: Vec<(u32, u32)> = window
        .screens()
        .iter()
        .map(|s| (s.frame.2.max(1.0) as u32, s.frame.3.max(1.0) as u32))
        .collect();
    let screens = u32::try_from(sizes.len()).expect("a few screens");
    let modes: Vec<_> = (0..screens).map(|s| window.display_modes(s)).collect();
    assert!(modes.iter().all(|m| m.len() <= 4096), "a card's modes");
    assert_eq!(modes.len(), sizes.len(), "each screen's");
    if let Ok(mut kept) = SCREEN_SIZES.lock() {
        *kept = sizes;
    }
    if let Ok(mut kept) = SCREEN_MODES.lock() {
        *kept = modes;
    }
}

/// Asks for the frame to be fixed at `size` from the next frame on (the settings screen's OK
/// with another resolution chosen, `EESetVideoMode_0053590d`'s place).
pub fn choose(size: (u32, u32)) {
    assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
    assert!(size.0 <= render::raster::SIDE_MAX && size.1 <= render::raster::SIDE_MAX);
    CHOSEN.store(u64::from(size.0) << 32 | u64::from(size.1), Ordering::Relaxed);
}

/// The resolution chosen since the last frame, if any, taken.
fn take_chosen() -> Option<(u32, u32)> {
    let packed = CHOSEN.swap(0, Ordering::Relaxed);
    #[allow(clippy::cast_possible_truncation, reason = "each half is a u32")]
    let size = ((packed >> 32) as u32, packed as u32);
    let found = (packed != 0).then_some(size);
    assert!(found.is_none_or(|s| s.0 > 0 && s.1 > 0), "a frame with pixels");
    assert!(found.is_some() || packed == 0, "a size whenever one was chosen");
    found
}

/// The frame size drawn at now.
pub fn frame() -> (u32, u32) {
    let packed = FRAME.load(Ordering::Relaxed);
    #[allow(clippy::cast_possible_truncation, reason = "each half is a u32")]
    let size = ((packed >> 32) as u32, packed as u32);
    assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
    assert!(size.0 <= render::raster::SIDE_MAX && size.1 <= render::raster::SIDE_MAX);
    size
}

/// Draws at `size` from the next frame on.
pub fn set_frame(size: (u32, u32)) {
    assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
    assert!(size.0 <= render::raster::SIDE_MAX && size.1 <= render::raster::SIDE_MAX);
    FRAME.store(u64::from(size.0) << 32 | u64::from(size.1), Ordering::Relaxed);
    assert_eq!(frame(), size, "drawn at the size set");
}

/// The resolution `step` places from `current` in [`RESOLUTIONS`], stopping at either end; a
/// size not in the list steps from the nearest listed one at or below it.
pub fn stepped(current: (u32, u32), step: i32) -> (u32, u32) {
    let area = u64::from(current.0) * u64::from(current.1);
    let at =
        RESOLUTIONS.iter().rposition(|(w, h)| u64::from(*w) * u64::from(*h) <= area).unwrap_or(0);
    let last = RESOLUTIONS.len() - 1;
    let target = i64::try_from(at).expect("a small index") + i64::from(step);
    let chosen = RESOLUTIONS[usize::try_from(target.clamp(0, last as i64)).expect("clamped")];
    assert!(RESOLUTIONS.contains(&chosen), "a resolution offered");
    assert!(step != 0 || chosen == RESOLUTIONS[at], "no step, the same place");
    let size = |(w, h): (u32, u32)| u64::from(w) * u64::from(h);
    assert!(step <= 0 || size(chosen) >= size(RESOLUTIONS[at]), "up never shrinks");
    assert!(step >= 0 || size(chosen) <= size(RESOLUTIONS[at]), "down never grows");
    chosen
}

/// A frame size written `WxH`, each side from [`FRAME_MIN`] to the rasterizer's largest.
pub fn size(text: &str) -> Option<(u32, u32)> {
    let (width, height) = text.trim().split_once('x')?;
    let size: (u32, u32) = (width.trim().parse().ok()?, height.trim().parse().ok()?);
    let fits = |side: u32, least: u32| (least..=render::raster::SIDE_MAX).contains(&side);
    let taken = (fits(size.0, FRAME_MIN.0) && fits(size.1, FRAME_MIN.1)).then_some(size);
    assert!(taken.is_none_or(|s| s.0 >= FRAME_MIN.0 && s.1 >= FRAME_MIN.1), "drawable");
    assert!(taken.is_none() || text.contains('x'), "sides apart by an x");
    taken
}

/// What size the game draws at: the window's, or a fixed one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Resolution {
    /// The window's content size in points, so that the frame matches the window, its interface laid out for that size as the original lays it out for a display
    /// mode's (the port's addition; `resolution=window`, the default). On a Retina screen a
    /// frame pixel is a point, 2 × 2 device pixels: the interface keeps the size a person sees
    /// on any screen, and the frame costs a quarter of the device's pixels.
    #[default]
    Window,
    /// A fixed size, scaled to the window with its aspect kept, on black bars
    /// (`resolution=fixed:WxH`, or Command-= and Command--).
    Fixed((u32, u32)),
}

impl Resolution {
    /// A resolution written `window`, `fixed:WxH`, or `WxH` (as the options were written
    /// before the window was followed).
    pub fn parse(text: &str) -> Option<Resolution> {
        let text = text.trim();
        let found = if text == "window" {
            Some(Resolution::Window)
        } else {
            size(text.strip_prefix("fixed:").unwrap_or(text)).map(Resolution::Fixed)
        };
        assert!(found.is_none_or(|r| r != Resolution::Window || text == "window"), "named so");
        assert!(found.is_some() || text != "window", "the window is always taken");
        found
    }

    /// Whether the frame can take this resolution: following the window, or a fixed size
    /// [`size`] accepts.
    pub fn drawable(self) -> bool {
        let drawable = match self {
            Resolution::Window => true,
            Resolution::Fixed((width, height)) => size(&format!("{width}x{height}")).is_some(),
        };
        assert!(drawable || self != Resolution::Window, "the window is always drawable");
        assert!(!drawable || Resolution::parse(&self.name()) == Some(self), "it reads back");
        drawable
    }

    /// The resolution as the options file and `--resolution` write it.
    pub fn name(self) -> String {
        let name = match self {
            Resolution::Window => "window".to_owned(),
            Resolution::Fixed((width, height)) => format!("fixed:{width}x{height}"),
        };
        assert!(!name.contains('=') && !name.contains('\n'), "a value the options can hold");
        assert!(name.is_ascii(), "plain text");
        name
    }
}

/// The frame size for a window whose content is `view` points across and down, when the frame
/// follows the window: the points, rounded, held from [`FRAME_MIN`] to the rasterizer's
/// largest. None for a view with no area (minimized, or not yet shown), when the frame keeps
/// its size.
pub fn followed(view: (f64, f64)) -> Option<(u32, u32)> {
    if !(view.0.is_finite() && view.1.is_finite() && view.0 >= 1.0 && view.1 >= 1.0) {
        return None;
    }
    let side = |points: f64, least: u32| {
        let most = f64::from(render::raster::SIDE_MAX);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let whole = points.round().clamp(f64::from(least), most) as u32;
        whole
    };
    let size = (side(view.0, FRAME_MIN.0), side(view.1, FRAME_MIN.1));
    assert!(size.0 >= FRAME_MIN.0 && size.1 >= FRAME_MIN.1, "a drawable frame");
    assert!(size.0 <= render::raster::SIDE_MAX && size.1 <= render::raster::SIDE_MAX);
    Some(size)
}

/// What the cursor's capture depends on, frame by frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Situation {
    /// The person's setting (`confine` in the options; `--confine off`, Command-L): on, a
    /// click into the window captures the cursor; off, nothing does.
    pub setting: bool,
    /// A match is on screen, the game's own pointer drawn over it.
    pub playing: bool,
    /// A form is open over the match (the in-game menu, a dialog): the game waits on it.
    pub dialog: bool,
    /// A game or its network lobby runs: the screen and the machine stay awake, and the program
    /// keeps its speed behind other windows (`platform::Window::set_awake`).
    pub awake: bool,
    /// A cinematic's band has just opened: a captured pointer goes to the middle of the frame.
    pub centre: bool,
}

/// When the cursor is captured by the window: after the person clicks into a match's frame,
/// or turns the setting on there, until Command-Escape, the setting turned off or the match
/// left; and neither while a dialog is open over the match nor while the window is without
/// focus (Cmd-Tab, another space), which suspend the capture until it closes or is back. The original holds the mouse whenever it
/// is in front; a game in a window takes it only when asked, and gives it back on request (the
/// port's addition).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capture {
    focused: bool,
    /// The person clicked into the match and has not let go since.
    armed: bool,
    captured: bool,
}

impl Capture {
    /// Free, with focus, not yet clicked into: as a window opens.
    pub const FREE: Capture = Capture { focused: true, armed: false, captured: false };

    /// Takes a frame's events and situation, for a frame of `frame` pixels; returns whether the
    /// cursor should now be captured when that changed, and `None` when it did not.
    pub fn update(
        &mut self,
        events: &[platform::Event],
        situation: Situation,
        frame: (u32, u32),
    ) -> Option<bool> {
        let takes = situation.setting && situation.playing && !situation.dialog;
        let inside = |x: i32, y: i32| {
            u32::try_from(x).is_ok_and(|x| x < frame.0)
                && u32::try_from(y).is_ok_and(|y| y < frame.1)
        };
        for event in events {
            match *event {
                platform::Event::Focus(focused) => self.focused = focused,
                // The shortcut has turned the setting on or off by now: on, it asks for this.
                platform::Event::Shortcut(platform::KEY_L) => self.armed = situation.setting,
                platform::Event::Shortcut(platform::KEY_ESCAPE) => self.armed = false,
                platform::Event::MouseDown { x, y, .. } if takes && inside(x, y) => {
                    self.armed = true;
                }
                _ => {}
            }
        }
        self.armed &= situation.setting && situation.playing;
        let wanted = self.armed && self.focused && !situation.dialog;
        let changed = (wanted != self.captured).then_some(wanted);
        self.captured = wanted;
        assert!(!self.captured || self.focused, "captured only with focus");
        assert!(!self.captured || situation.setting, "never against the setting");
        assert!(!self.captured || !situation.dialog, "a dialog frees the cursor");
        assert!(changed.is_none_or(|c| c == self.captured), "a change to the new state");
        changed
    }
}

/// Whether a remembered window `placement` (content x, y, width, height in screen points)
/// still shows on one of `screens`: enough of it, a title bar's height and 100 points across,
/// inside a screen's usable area that the person can grab it.
pub fn on_a_screen(placement: (f64, f64, f64, f64), screens: &[platform::Screen]) -> bool {
    let (x, y, width, height) = placement;
    let sane = [x, y, width, height].iter().all(|v| v.is_finite()) && width >= 1.0 && height >= 1.0;
    let overlaps = |(sx, sy, sw, sh): (f64, f64, f64, f64)| {
        let across = (x + width).min(sx + sw) - x.max(sx);
        let top = y + height;
        across >= 100.0 && top > sy + platform::TITLE_BAR_POINTS && top <= sy + sh + 1.0
    };
    let shown = sane && screens.iter().any(|s| overlaps(s.visible));
    assert!(!shown || !screens.is_empty(), "shown on a screen");
    assert!(!shown || width >= 1.0, "a window with room");
    assert!(!shown || sane, "only a place of numbers shows");
    shown
}

/// The window's display, as the event loop keeps it: the capture's rules and setting, the
/// resolution, the screen full screen takes, and the options file to keep changes in.
#[derive(Debug)]
pub struct Controls {
    capture: Capture,
    setting: bool,
    resolution: Resolution,
    monitor: u32,
    /// The screen to go to in full screen, once the window has left it on the one before.
    going: Option<u32>,
    /// Whether the options hold full screen, so that the next window opens as this one is.
    fullscreen: bool,
    here: std::path::PathBuf,
}

/// The port's window shortcuts, each a key with Command (`platform::Event::Shortcut`); the
/// original's video tab is not ported, so these stand in for it, and the rest are the Mac's
/// conventions for a game in a window. All are the port's additions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Command-Return (or Command-F): into or out of full screen.
    Fullscreen,
    /// Command-= and Command--: the next fixed resolution up or down the list.
    Resolution(i32),
    /// Command-0: the frame follows the window again.
    Follow,
    /// Command-L: capturing the cursor on a click, on or off.
    Confine,
    /// Command-]: the window to the next screen, which full screen then takes.
    Monitor,
    /// Command-Escape: lets the captured cursor go (read by [`Capture::update`]).
    Release,
    /// Command-Q: quits.
    Quit,
}

impl Shortcut {
    /// The shortcut a key gives with Command, if any.
    pub fn of(key: platform::Key) -> Option<Shortcut> {
        let found = match key {
            platform::KEY_F | platform::KEY_RETURN => Some(Shortcut::Fullscreen),
            platform::KEY_PLUS => Some(Shortcut::Resolution(1)),
            platform::KEY_MINUS => Some(Shortcut::Resolution(-1)),
            platform::KEY_ZERO => Some(Shortcut::Follow),
            platform::KEY_L => Some(Shortcut::Confine),
            platform::KEY_RIGHT_BRACKET => Some(Shortcut::Monitor),
            platform::KEY_ESCAPE => Some(Shortcut::Release),
            platform::KEY_Q => Some(Shortcut::Quit),
            _ => None,
        };
        assert!(found.is_none_or(|s| s != Shortcut::Resolution(0)), "a step");
        assert!(found.is_some() || key != platform::KEY_F, "F is full screen");
        assert!(found != Some(Shortcut::Monitor) || key == platform::KEY_RIGHT_BRACKET);
        assert!(found != Some(Shortcut::Quit) || key == platform::KEY_Q, "Q quits");
        found
    }
}

/// What a frame's shortcuts and window changed, for the event loop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    /// The frame size changed: the loop's pixels must be made again.
    pub resized: bool,
    /// Command-Q: the game ends.
    pub quit: bool,
}

/// What [`Controls::start`] takes from the command line, each over the options': full screen,
/// the capture setting, the screen and the resolution.
pub type Flags = (bool, Option<bool>, Option<u32>, Option<Resolution>);

impl Controls {
    /// Sets the window up as the options under `here` and the command line ask (`flags`): its
    /// remembered place if that is still on a screen (else its frame's size, fitted to the
    /// screen), full screen on the chosen screen when asked (`--fullscreen` or
    /// `fullscreen=1`), and the frame following the window unless the resolution is fixed.
    pub fn start(
        window: &mut platform::Window,
        here: &std::path::Path,
        (fullscreen, confine, monitor, resolution): Flags,
    ) -> Controls {
        let kept = crate::preferences::Preferences::load(here);
        let mut controls = Controls {
            capture: Capture::FREE,
            setting: confine.unwrap_or(kept.confine),
            resolution: resolution.unwrap_or(kept.resolution),
            monitor: monitor.unwrap_or(kept.monitor),
            going: None,
            fullscreen: kept.fullscreen,
            here: here.to_path_buf(),
        };
        let screens = window.screens();
        #[allow(clippy::cast_precision_loss, reason = "whole points")]
        let remembered = kept.window.map(|(x, y, w, h)| (x as f64, y as f64, w as f64, h as f64));
        match remembered.filter(|p| on_a_screen(*p, &screens)) {
            Some(placement) => window.place(placement),
            None => {
                let (width, height) = window.size();
                let fitted = window.set_frame_size(width, height, true);
                assert!(fitted.is_ok(), "the window's own frame size");
            }
        }
        if fullscreen || kept.fullscreen {
            window.move_to_screen(controls.monitor);
            window.toggle_fullscreen();
        }
        controls.follow(window);
        keep_screen_modes(window);
        assert!(controls.monitor < crate::preferences::MONITORS_MAX || monitor.is_some());
        assert!(!controls.capture.captured, "free until clicked into");
        assert_eq!(window.size(), frame(), "the window shows the frame drawn");
        controls
    }

    /// Acts on a frame's shortcuts (full screen, the resolution, following the window, the
    /// capture setting, the screen, quitting) and follows the window's size when the frame
    /// does. Changes are kept in the options.
    pub fn shortcuts(
        &mut self,
        window: &mut platform::Window,
        events: &[platform::Event],
    ) -> Changed {
        let mut changed = Changed::default();
        for event in events {
            let platform::Event::Shortcut(key) = *event else { continue };
            match Shortcut::of(key) {
                // A second press while the window is still on its way would be lost or undo it.
                Some(Shortcut::Fullscreen) if window.changing() => {}
                Some(Shortcut::Fullscreen) => window.toggle_fullscreen(),
                Some(Shortcut::Resolution(step)) => changed.resized |= self.fix(window, step),
                Some(Shortcut::Follow) => {
                    self.resolution = Resolution::Window;
                    self.keep(|kept| kept.resolution = Resolution::Window);
                }
                Some(Shortcut::Confine) => {
                    self.setting = !self.setting;
                    let setting = self.setting;
                    self.keep(|kept| kept.confine = setting);
                }
                Some(Shortcut::Monitor) => self.next_monitor(window),
                Some(Shortcut::Quit) => changed.quit = true,
                Some(Shortcut::Release) | None => {}
            }
        }
        if let Some(size) = take_chosen() {
            changed.resized |= self.fix_at(window, size);
        }
        if let Some(screen) = take_screen().filter(|s| *s != self.monitor) {
            self.go_to_monitor(window, screen);
        }
        self.arrive(window);
        changed.resized |= self.follow(window);
        assert!(self.monitor < crate::preferences::MONITORS_MAX, "a screen the options name");
        assert_eq!(window.size(), frame(), "the window shows the frame drawn");
        changed
    }

    /// Fixes the resolution at `size` (one the settings screen chose), the window sized to
    /// it. Returns whether the frame's size changed.
    fn fix_at(&mut self, window: &mut platform::Window, size: (u32, u32)) -> bool {
        let before = frame();
        let drawable = Resolution::Fixed(size).drawable();
        if drawable && window.set_frame_size(size.0, size.1, true).is_ok() {
            set_frame(size);
            self.resolution = Resolution::Fixed(size);
            self.keep(|kept| kept.resolution = Resolution::Fixed(size));
        }
        assert!(frame() == size || frame() == before, "the size chosen or none");
        assert_eq!(window.size(), frame(), "the window shows it");
        frame() != before
    }

    /// Fixes the resolution at the one `step` places from the frame's size in
    /// [`RESOLUTIONS`], the window sized to it. Returns whether the frame's size changed.
    fn fix(&mut self, window: &mut platform::Window, step: i32) -> bool {
        let size = stepped(frame(), step);
        let before = frame();
        if window.set_frame_size(size.0, size.1, true).is_ok() {
            set_frame(size);
            self.resolution = Resolution::Fixed(size);
            self.keep(|kept| kept.resolution = Resolution::Fixed(size));
        }
        assert!(RESOLUTIONS.contains(&frame()) || frame() == before, "a listed size or none");
        assert_eq!(window.size(), frame(), "the window shows it");
        frame() != before
    }

    /// When the frame follows the window, takes the window's content size as the frame's (a
    /// resize, full screen) and returns whether it changed. Nothing is made unless it did.
    fn follow(&mut self, window: &mut platform::Window) -> bool {
        if self.resolution != Resolution::Window {
            return false;
        }
        let wanted = window.view_size().and_then(|(width, height, _)| followed((width, height)));
        let Some(size) = wanted.filter(|s| *s != frame()) else { return false };
        let resized = window.set_frame_size(size.0, size.1, false);
        assert!(resized.is_ok(), "a size followed is a drawable one");
        set_frame(size);
        assert_eq!(window.size(), size, "the window shows the frame followed");
        assert!(size.0 >= FRAME_MIN.0 && size.1 >= FRAME_MIN.1, "a drawable frame");
        true
    }

    /// Moves the window to the next screen, round to the first.
    fn next_monitor(&mut self, window: &mut platform::Window) {
        let count = u32::try_from(window.screens().len()).unwrap_or(1).max(1);
        assert!(count >= 1, "a screen at least, the one the window is on");
        let next = (self.monitor + 1) % count.min(crate::preferences::MONITORS_MAX);
        assert!(next < count, "a screen that is there");
        self.go_to_monitor(window, next);
    }

    /// Moves the window to screen `next` and keeps it, when there is such a screen. A window in
    /// full screen leaves it first and takes it again there ([`Controls::arrive`]).
    fn go_to_monitor(&mut self, window: &mut platform::Window, next: u32) {
        let there = (next as usize) < window.screens().len();
        if window.is_fullscreen() && there && next != self.monitor && !window.changing() {
            self.going = Some(next);
            window.toggle_fullscreen();
        } else if window.move_to_screen(next) {
            self.monitor = next;
            self.keep(|kept| kept.monitor = next);
            keep_screen_modes(window);
        }
        assert!(next < crate::preferences::MONITORS_MAX, "a screen the options can name");
        assert!(self.monitor < crate::preferences::MONITORS_MAX, "a screen the options name");
    }

    /// Finishes a move between screens in full screen once the window has left it, and keeps in
    /// the options whether the window is in full screen, so that a game started from the menus,
    /// which opens a window of its own, opens as they were.
    fn arrive(&mut self, window: &mut platform::Window) {
        if window.changing() {
            return;
        }
        if let Some(next) = self.going.filter(|_| !window.is_fullscreen()) {
            self.going = None;
            self.go_to_monitor(window, next);
            window.toggle_fullscreen();
            return;
        }
        let fullscreen = window.is_fullscreen();
        if fullscreen != self.fullscreen && self.going.is_none() {
            self.fullscreen = fullscreen;
            self.keep(|kept| kept.fullscreen = fullscreen);
        }
        assert!(self.going.is_none() || window.is_fullscreen(), "on its way once it has left");
        assert!(self.going.is_some() || self.fullscreen == window.is_fullscreen(), "kept");
    }

    /// Captures the cursor or frees it as the frame's events and `situation` call for.
    pub fn confine(
        &mut self,
        window: &mut platform::Window,
        events: &[platform::Event],
        situation: Situation,
    ) {
        let situation = Situation { setting: self.setting, ..situation };
        if let Some(captured) = self.capture.update(events, situation, frame()) {
            window.set_cursor_confined(captured);
        }
        if situation.centre {
            window.centre_pointer();
        }
        assert!(!window.cursor_confined() || self.capture.captured, "by the rules");
        assert!(!self.capture.captured || self.setting, "never against the setting");
        assert_eq!(situation.setting, self.setting, "the setting is the controls'");
        assert!(!window.cursor_confined() || situation.playing, "captured only in a match");
    }

    /// Remembers where the window is, unless it is in full screen.
    pub fn finish(&self, window: &platform::Window) {
        let Some((x, y, width, height)) = window.placement() else { return };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "points")]
        let place = (
            x.round().clamp(-65_536.0, 65_536.0) as i32,
            y.round().clamp(-65_536.0, 65_536.0) as i32,
            width.round().clamp(1.0, 65_536.0) as u32,
            height.round().clamp(1.0, 65_536.0) as u32,
        );
        assert!(place.2 >= 1 && place.3 >= 1, "a window with room");
        assert!(place.2 <= 65_536 && place.3 <= 65_536, "a window a screen can hold");
        self.keep(|kept| kept.window = Some(place));
    }

    /// Changes one kept option and writes the options file again.
    fn keep(&self, change: impl FnOnce(&mut crate::preferences::Preferences)) {
        let mut kept = crate::preferences::Preferences::load(&self.here);
        let before = kept;
        assert!(before.monitor < crate::preferences::MONITORS_MAX, "options read in range");
        change(&mut kept);
        if kept != before
            && let Err(error) = kept.save(&self.here)
        {
            eprintln!("options: {error}");
        }
        assert!(self.here.as_os_str().len() < 4096, "a path");
        assert!(kept.monitor < crate::preferences::MONITORS_MAX, "a screen the options name");
    }
}

/// The frame size a game starts at: a fixed resolution's, or, following the window, the
/// remembered window's size (else [`DEFAULT`]), so that the window opens at the size it will
/// draw. A benchmark or a capture draws at [`DEFAULT`] unless told, so that runs compare.
pub fn starting_size(
    resolution: Resolution,
    window: Option<(i32, i32, u32, u32)>,
    headless: bool,
) -> (u32, u32) {
    let remembered = window.and_then(|(_, _, w, h)| followed((f64::from(w), f64::from(h))));
    let size = match resolution {
        Resolution::Fixed(size) => size,
        Resolution::Window if headless => DEFAULT,
        Resolution::Window => remembered.unwrap_or(DEFAULT),
    };
    assert!(size.0 >= FRAME_MIN.0 && size.1 >= FRAME_MIN.1, "a drawable frame");
    assert!(size.0 <= render::raster::SIDE_MAX && size.1 <= render::raster::SIDE_MAX);
    size
}

/// Frames polled while the smoke test waits for the window to show and take focus.
const SMOKE_FRAMES: u32 = 30;

/// Exercises the window's display calls on this machine and reports what they did
/// (`--smoke-display`): the screens, every resolution shown in turn (the window sized to it),
/// the window's place read back after being set, and the cursor confined and freed. It opens a
/// window and moves the cursor, so it is a flag to run by hand, not part of `cargo test`.
pub fn smoke() -> Result<String, String> {
    let mut window = platform::Window::open("Empire Earth smoke", DEFAULT.0, DEFAULT.1)
        .map_err(|e| format!("window: {e:?}"))?;
    let mut events = Vec::new();
    let settle = |window: &mut platform::Window, events: &mut Vec<platform::Event>| {
        for _ in 0..SMOKE_FRAMES {
            window.poll(events);
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    };
    settle(&mut window, &mut events);
    let screens = window.screens();
    let mut report = vec![format!("{} screen(s): {screens:?}", screens.len())];
    // The main screen's modes as the system lists them, and the video tab's lines from them.
    let modes = window.display_modes(0);
    let read: Vec<crate::video_modes::Mode> = modes
        .iter()
        .take(crate::video_modes::MODES_MAX)
        .map(|m| crate::video_modes::Mode {
            width: m.width,
            height: m.height,
            refresh_hz: m.refresh_hz,
            bits: m.bits,
        })
        .collect();
    let lines = crate::video_modes::sorted(&crate::video_modes::offered(&read, true, None));
    let shown: Vec<String> = lines.iter().take(12).map(crate::video_modes::label).collect();
    report.push(format!("{} display modes, {} lines: {shown:?}", modes.len(), lines.len()));
    for (width, height) in RESOLUTIONS {
        window.set_frame_size(width, height, true).map_err(|e| format!("resize: {e:?}"))?;
        let shade = (width / 8) | (height / 8) << 8;
        window.present(&vec![shade; (width * height) as usize]).map_err(|e| format!("{e:?}"))?;
        settle(&mut window, &mut events);
        report.push(format!("{width}x{height}: window {:?}", window.placement()));
        assert_eq!(window.size(), (width, height), "the frame asked for");
    }
    let placed = window.placement().ok_or("no place, in full screen")?;
    window.place(placed);
    let again = window.placement().ok_or("no place after placing")?;
    let close = (placed.0 - again.0).abs() < 1.0 && (placed.2 - again.2).abs() < 1.0;
    report.push(format!("placed {placed:?}, read back {again:?}, same: {close}"));
    window.set_cursor_confined(true);
    settle(&mut window, &mut events);
    let confined = window.cursor_confined();
    window.set_cursor_confined(false);
    let freed = !window.cursor_confined();
    report.push(format!("confined: {confined} (needs focus), freed: {freed}"));
    let moved = events.iter().filter(|e| matches!(e, platform::Event::MouseMoved { .. })).count();
    report.push(format!("events: {} ({moved} moves)", events.len()));
    assert!(freed, "freed when asked");
    assert_eq!(window.size(), RESOLUTIONS[RESOLUTIONS.len() - 1], "the last resolution shown");
    assert!(!screens.is_empty() || report.len() > 1, "a report");
    Ok(report.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::{
        Capture, FRAME_MIN, Resolution, Shortcut, Situation, followed, on_a_screen, size,
        starting_size, stepped,
    };
    use platform::{Button, Event};

    /// Resolutions step up and down the list and stop at its ends; an unlisted size steps from
    /// the largest listed at or below it; sizes parse within the drawable range; the setting
    /// reads `window`, `fixed:WxH` and the older bare `WxH`, and writes back what it read.
    #[test]
    fn resolutions_step_and_parse() {
        assert_eq!(stepped((800, 600), 1), (1024, 768));
        assert_eq!(stepped((1024, 768), -1), (800, 600));
        assert_eq!(stepped((800, 600), -1), (800, 600), "the smallest");
        assert_eq!(stepped((1600, 1200), 1), (1600, 1200), "the largest");
        assert_eq!(stepped((1280, 960), 1), (1280, 1024));
        assert_eq!(stepped((1100, 800), 0), (1024, 768), "unlisted, the one below");
        assert_eq!(stepped((640, 480), 0), (800, 600), "below the list, its first");
        assert_eq!(stepped((1680, 720), 1), (1280, 960), "a followed window's size steps too");
        assert_eq!(size("1280x1024"), Some((1280, 1024)));
        assert_eq!(size("1280x720"), Some((1280, 720)), "any drawable size");
        assert_eq!(size("100x100"), None, "too small for the forms");
        assert_eq!(size("9000x600"), None, "too large for the rasterizer");
        assert_eq!(size("big"), None);
        assert_eq!(Resolution::parse("window"), Some(Resolution::Window));
        let fixed = Resolution::Fixed((1024, 768));
        assert_eq!(Resolution::parse("fixed:1024x768"), Some(fixed));
        assert_eq!(Resolution::parse("1024x768"), Some(fixed), "the older form");
        assert_eq!(Resolution::parse(&fixed.name()), Some(fixed), "round trip");
        assert_eq!(Resolution::parse("fixed:wide"), None);
        assert_eq!(Resolution::default(), Resolution::Window, "following by default");
    }

    /// A followed frame is the window's points, rounded, whatever the backing scale (a Retina
    /// window of 1440 × 900 points draws 1440 × 900); held to the drawable range; none for a
    /// window with no area. A fixed resolution starts at its size, following starts at the
    /// remembered window's, and a capture at the default.
    #[test]
    fn frames_follow_the_window() {
        assert_eq!(followed((1440.0, 900.0)), Some((1440, 900)));
        assert_eq!(followed((1279.6, 720.4)), Some((1280, 720)), "rounded");
        assert_eq!(followed((200.0, 100.0)), Some(FRAME_MIN), "held to the forms' least");
        assert_eq!(followed((9000.0, 5000.0)), Some((4096, 4096)), "the rasterizer's most");
        assert_eq!(followed((0.0, 0.0)), None, "minimized: keep the frame");
        assert_eq!(followed((f64::NAN, 600.0)), None);
        let placed = Some((10, 20, 1680, 720));
        assert_eq!(starting_size(Resolution::Window, placed, false), (1680, 720));
        assert_eq!(starting_size(Resolution::Window, None, false), super::DEFAULT);
        assert_eq!(starting_size(Resolution::Window, placed, true), super::DEFAULT, "headless");
        let fixed = Resolution::Fixed((1280, 960));
        assert_eq!(starting_size(fixed, placed, false), (1280, 960));
        assert_eq!(starting_size(fixed, None, true), (1280, 960), "a capture at a fixed size");
    }

    /// The window shortcuts: Command-Return and Command-F full screen, Command-0 follow,
    /// Command-Escape release, Command-Q quit; other keys none.
    #[test]
    fn shortcuts_map_their_keys() {
        assert_eq!(Shortcut::of(platform::KEY_RETURN), Some(Shortcut::Fullscreen));
        assert_eq!(Shortcut::of(platform::KEY_F), Some(Shortcut::Fullscreen));
        assert_eq!(Shortcut::of(platform::KEY_ZERO), Some(Shortcut::Follow));
        assert_eq!(Shortcut::of(platform::KEY_ESCAPE), Some(Shortcut::Release));
        assert_eq!(Shortcut::of(platform::KEY_Q), Some(Shortcut::Quit));
        assert_eq!(Shortcut::of(platform::KEY_PLUS), Some(Shortcut::Resolution(1)));
        assert_eq!(Shortcut::of(platform::KEY_TAB), None);
    }

    /// The cursor is not captured as a match starts, only on a click into the frame; Command-
    /// Escape lets it go and the next click takes it again; a dialog suspends the capture
    /// until it closes, and losing focus (Cmd-Tab) until the window has it back, unless it was
    /// free before; a click on the bars, in the menus, in a dialog or with the setting off takes
    /// nothing; turning the setting off lets go, and Command-L turning it on takes it at once.
    #[test]
    fn capture_follows_clicks_release_focus_dialogs_and_the_setting() {
        let frame = (1280, 720);
        let click = |x, y| Event::MouseDown { button: Button::Left, x, y };
        let release = Event::Shortcut(platform::KEY_ESCAPE);
        let playing = Situation { setting: true, playing: true, ..Situation::default() };
        let mut rule = Capture::FREE;
        let mut update = |events: &[Event], situation| rule.update(events, situation, frame);
        assert_eq!(update(&[], playing), None, "not on launch");
        assert_eq!(update(&[click(-1, 5)], playing), None, "a click on the bars");
        assert_eq!(update(&[click(100, 100)], playing), Some(true), "clicked into");
        assert_eq!(update(&[], playing), None, "held");
        assert_eq!(update(&[release], playing), Some(false), "Command-Escape");
        assert_eq!(update(&[], playing), None, "free until clicked again");
        assert_eq!(update(&[click(5, 5)], playing), Some(true));
        let dialog = Situation { dialog: true, ..playing };
        assert_eq!(update(&[], dialog), Some(false), "a dialog frees");
        assert_eq!(update(&[click(5, 5)], dialog), None, "a click in it takes nothing");
        assert_eq!(update(&[], playing), Some(true), "closed, captured again");
        assert_eq!(update(&[Event::Focus(false)], playing), Some(false), "Cmd-Tab");
        assert_eq!(update(&[Event::Focus(true)], playing), Some(true), "back, captured again");
        assert_eq!(update(&[release], playing), Some(false), "let go");
        assert_eq!(update(&[Event::Focus(false)], playing), None);
        assert_eq!(update(&[Event::Focus(true)], playing), None, "back, free as it was");
        assert_eq!(update(&[click(5, 5)], playing), Some(true));
        let off = Situation { setting: false, ..playing };
        assert_eq!(update(&[], off), Some(false), "the setting turned off");
        assert_eq!(update(&[], playing), None, "on again: free until a click");
        assert_eq!(update(&[click(5, 5)], off), None, "off: a click takes nothing");
        let toggle = Event::Shortcut(platform::KEY_L);
        assert_eq!(update(&[toggle], playing), Some(true), "Command-L, on: at once");
        assert_eq!(update(&[toggle], off), Some(false), "and off");
        assert_eq!(update(&[click(5, 5)], Situation::default()), None, "the menus");
        assert_eq!(update(&[click(5, 5)], playing), Some(true));
        let menus = Situation { playing: false, ..playing };
        assert_eq!(update(&[], menus), Some(false), "leaving the match lets go");
        assert_eq!(update(&[], playing), None, "a new match starts free");
    }

    /// A remembered place shows when enough of it is on a screen's usable area, and not when
    /// the screen it was on is gone or it hangs off every screen.
    #[test]
    fn remembered_places_must_be_on_a_screen() {
        let screen = |x: f64| platform::Screen {
            frame: (x, 0.0, 1440.0, 900.0),
            visible: (x, 0.0, 1440.0, 875.0),
            scale: 2.0,
        };
        let laptop = [screen(0.0)];
        assert!(on_a_screen((100.0, 100.0, 800.0, 600.0), &laptop));
        assert!(!on_a_screen((2000.0, 100.0, 800.0, 600.0), &laptop), "a screen since gone");
        assert!(on_a_screen((2000.0, 100.0, 800.0, 600.0), &[screen(0.0), screen(1440.0)]));
        assert!(!on_a_screen((100.0, 400.0, 800.0, 600.0), &laptop), "title bar under the menu");
        assert!(!on_a_screen((f64::NAN, 0.0, 800.0, 600.0), &laptop), "not a number");
        assert!(!on_a_screen((100.0, 100.0, 800.0, 600.0), &[]), "no screens");
    }
}

//! The game settings screen's options the port has (`notes/interface.md` 10): the sound and
//! music volumes, music on or off, the side and grab scroll speeds, and the mouse's sensitivity
//! and orientation (`crate::mouse_options`). The original keeps them
//! in the registry (`SaveOptionsToRegistry_0052aa81`, under `Software\SSSI\Empire Earth`); the
//! port keeps them in a small text file of its own under the git-ignored `game/`, written when
//! the screen's OK is pressed and read as a game starts.

/// Where the options are kept.
pub const PATH: &str = "game/options.txt";
/// The option of the difficulty last chosen in the menus (`DAT_009193f0`), and its default, medium.
pub const DIFFICULTY_LEVEL: &str = "Computer Player Difficulty Level";
pub const DIFFICULTY_DEFAULT: u8 = 1;

/// How many times options were written in this process, so that what reads them once (the
/// mouse's options, `crate::mouse_options`) can tell when the settings screen changed them.
static SAVES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The options' writes so far in this process.
pub fn saves() -> u64 {
    SAVES.load(std::sync::atomic::Ordering::Relaxed)
}

/// The settings screen's controls behind each option (`dbuicontrols` positions): the sliders
/// for the music and sound volumes and the two scroll speeds, the radio buttons for the music,
/// and the screen's tabs, OK, Cancel and Restore Defaults.
pub const MUSIC_SLIDER: u32 = 174;
pub const SOUND_SLIDER: u32 = 183;
pub const SIDE_SCROLL_SLIDER: u32 = 218;
pub const GRAB_SCROLL_SLIDER: u32 = 444;
/// The interface tab's mouse controls: the sensitivity slider (form index 56, 1 to 100, its
/// record starting at 50) and the right- and left-hand radio buttons (53 and 54, the right
/// starting checked).
pub const MOUSE_SENSITIVITY_SLIDER: u32 = 225;
pub const RIGHT_HAND_MOUSE: u32 = 222;
pub const LEFT_HAND_MOUSE: u32 = 223;
pub const MUSIC_HIGH: u32 = 176;
pub const MUSIC_OFF: u32 = 178;
pub const VIDEO_TAB: u32 = 146;
pub const AUDIO_TAB: u32 = 147;
pub const INTERFACE_TAB: u32 = 148;
pub const OK: u32 = 163;
pub const CANCEL: u32 = 164;
pub const RESTORE_DEFAULTS: u32 = 229;
/// The tabs' control groups: video 1, audio 2, interface 3.
pub const TAB_GROUPS: [(u32, i32); 3] = [(VIDEO_TAB, 1), (AUDIO_TAB, 2), (INTERFACE_TAB, 3)];

/// The options, in the sliders' own units: volumes 0 to 100, the side scroll 150 to 600 and
/// the grab scroll 4 to 100 (each read as a hundredth, the constant at 008265b4); and the
/// port's own choice of renderer and whether its frames wait for the display's refresh
/// (vertical sync, on unless `vsync=0`), which the settings screen does not show; and the
/// display's (`crate::display`): the resolution (following the window, or fixed), whether to
/// start in full screen, whether a click into a match captures the cursor, the screen full
/// screen takes, and where the window was last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub sound: i32,
    pub music: i32,
    pub music_on: bool,
    pub side_scroll: i32,
    pub grab_scroll: i32,
    /// The mouse sensitivity slider's value (`Mouse Sensitivity` in the registry), or none
    /// for the options' constructor's 0.3125 (`FUN_0052779d`), which the form shows as 31.
    pub mouse_sensitivity: Option<i32>,
    /// `Right Hand Mouse Orientation` (on by default, `FUN_0052779d`): off swaps the buttons.
    pub right_hand_mouse: bool,
    pub renderer: Renderer,
    pub vsync: bool,
    /// The most frames a second when nothing else paces them (`max_fps=`): 0 for no cap, the
    /// default. Frames that wait for the display's refresh are paced by it instead.
    pub max_fps: u32,
    pub resolution: crate::display::Resolution,
    /// Start in full screen (`fullscreen=1`; Command-Return switches at any time).
    pub fullscreen: bool,
    /// Past 4:3, show more map across rather than less down (`wide_view=1`; the port's
    /// addition, off by default: the original keeps 30° across at any aspect).
    pub wide_view: bool,
    /// Zoom out farther than the original, as NeoEE's dreXmod lets one (`far_zoom=0` for the
    /// original's reach; the view only).
    pub far_zoom: bool,
    /// A click into a match captures the cursor (`confine=1`, the default); off, nothing does.
    pub confine: bool,
    /// The screen, by its place in the system's list (0 the main one).
    pub monitor: u32,
    /// The window's content area, (x, y, width, height) in whole screen points.
    pub window: Option<(i32, i32, u32, u32)>,
    /// The video tab's graphics options (`crate::graphics_quality`); their vertical sync box is
    /// [`Preferences::vsync`], kept apart.
    pub graphics: crate::graphics_quality::Graphics,
    /// The registry options the port keeps nowhere else (`crate::registry_options`): the
    /// timing and detail numbers, the sound and screenshot switches, and the rest.
    pub extra: crate::registry_options::Extra,
}

/// The highest frame cap `max_fps=` takes.
pub const MAX_FPS_MAX: i32 = 1000;

/// The most screens a monitor setting names.
pub const MONITORS_MAX: u32 = 16;

/// Which backend draws the 3D view (`render::command`): the software rasterizer, the
/// reference that runs everywhere; OpenGL, which falls back to software if it cannot start; or
/// Metal (macOS), which falls back to OpenGL and then to software.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Renderer {
    #[default]
    Software,
    OpenGl,
    Metal,
}

impl Renderer {
    /// The renderer a name gives (`software`, `opengl`, `metal`), as the options file and
    /// `--renderer` write it.
    pub fn named(name: &str) -> Option<Renderer> {
        let found = match name.trim() {
            "software" => Some(Renderer::Software),
            "opengl" => Some(Renderer::OpenGl),
            "metal" => Some(Renderer::Metal),
            _ => None,
        };
        assert!(found.is_none_or(|r| r.name() == name.trim()), "names round-trip");
        assert!(
            found.is_some() || !matches!(name.trim(), "software" | "opengl" | "metal"),
            "known names"
        );
        found
    }

    pub fn name(self) -> &'static str {
        let name = match self {
            Renderer::Software => "software",
            Renderer::OpenGl => "opengl",
            Renderer::Metal => "metal",
        };
        assert!(!name.is_empty() && name.is_ascii(), "a plain name");
        assert!(!name.contains('='), "a value the options file can hold");
        name
    }

    /// Whether a GPU draws (OpenGL or Metal), showing its own frames and pacing them by the
    /// display when asked, rather than the software rasterizer.
    pub fn is_gpu(self) -> bool {
        let gpu = self != Renderer::Software;
        assert_eq!(gpu, matches!(self, Renderer::OpenGl | Renderer::Metal), "the two GPUs");
        assert!(gpu || self.name() == "software", "software is the other");
        gpu
    }
}

/// The sliders' ranges and their records' start values (`start_range`, `end_range`,
/// `current_range`).
const SOUND: (i32, i32, i32) = (0, 100, 100);
const MUSIC: (i32, i32, i32) = (0, 100, 100);
const SIDE: (i32, i32, i32) = (150, 600, 200);
const GRAB: (i32, i32, i32) = (4, 100, 50);
const SENSITIVITY: (i32, i32, i32) = (1, 100, 50);
/// The options' constructor's sensitivity (`0x3ea00000`, `FUN_0052779d`), before the form or
/// the registry gives one, and the least the form lets the pointer take (`00830adc`).
pub const SENSITIVITY_DEFAULT: f32 = 0.3125;
pub const SENSITIVITY_MIN: f32 = 0.01;

/// The renderer a fresh install uses: Metal on macOS (Apple deprecated OpenGL there), OpenGL
/// elsewhere. Either falls back to the next (Metal, then OpenGL, then software) when its device
/// does not start, and the settings or `--renderer` can pick any.
#[cfg(target_os = "macos")]
const DEFAULT_RENDERER: Renderer = Renderer::Metal;
#[cfg(not(target_os = "macos"))]
const DEFAULT_RENDERER: Renderer = Renderer::OpenGl;
const _: () = assert!(!matches!(DEFAULT_RENDERER, Renderer::Software), "a GPU by default");

impl Default for Preferences {
    /// The screen's controls as their records start them, music on (no music radio button
    /// starts checked; the "off" one sets the option, `FUN_005c76a2`).
    fn default() -> Preferences {
        let made = Preferences {
            sound: SOUND.2,
            music: MUSIC.2,
            music_on: true,
            side_scroll: SIDE.2,
            grab_scroll: GRAB.2,
            mouse_sensitivity: None,
            right_hand_mouse: true,
            renderer: DEFAULT_RENDERER,
            vsync: true,
            max_fps: 0,
            resolution: crate::display::Resolution::Window,
            fullscreen: false,
            wide_view: false,
            far_zoom: true,
            confine: true,
            monitor: 0,
            window: None,
            graphics: crate::graphics_quality::Graphics::default(),
            extra: crate::registry_options::Extra::default(),
        };
        assert!(made.within(), "the starts are within their ranges");
        assert!(made.vsync, "frames wait for the display by default");
        assert!(made.music_on, "music plays by default");
        made
    }
}

impl Preferences {
    /// The difficulty last chosen in the menus, easy, medium or hard (0 to 2); medium for a value
    /// that is none of them.
    pub fn difficulty(&self) -> u8 {
        let kept = u8::try_from(self.extra.number(DIFFICULTY_LEVEL)).ok();
        let level = kept.filter(|l| *l < crate::setup::DIFFICULTIES).unwrap_or(DIFFICULTY_DEFAULT);
        assert!(level < crate::setup::DIFFICULTIES, "one of three");
        level
    }

    /// Whether every option is within its slider's range.
    fn within(&self) -> bool {
        let inside = |v: i32, (low, high, _): (i32, i32, i32)| (low..=high).contains(&v);
        let ok = inside(self.sound, SOUND)
            && inside(self.music, MUSIC)
            && inside(self.side_scroll, SIDE)
            && inside(self.grab_scroll, GRAB)
            && self.mouse_sensitivity.is_none_or(|v| inside(v, SENSITIVITY))
            && self.resolution.drawable()
            && self.monitor < MONITORS_MAX
            && self.graphics.within()
            && self.graphics.checks[crate::graphics_quality::VSYNC] == self.vsync;
        assert!(SOUND.0 <= SOUND.1 && SIDE.0 <= SIDE.1, "ranges forward");
        assert!(MUSIC.0 <= MUSIC.1 && GRAB.0 <= GRAB.1, "ranges forward");
        ok
    }

    /// The options as written to [`PATH`], one `key=value` a line.
    pub fn encode(&self) -> String {
        let mut text = format!(
            "sound={}\nmusic={}\nmusic_on={}\nside_scroll={}\ngrab_scroll={}\nrenderer={}\n\
             vsync={}\nmax_fps={}\nresolution={}\nfullscreen={}\nwide_view={}\nfar_zoom={}\nconfine={}\nmonitor={}\n\
             right_hand_mouse={}\n",
            self.sound,
            self.music,
            u8::from(self.music_on),
            self.side_scroll,
            self.grab_scroll,
            self.renderer.name(),
            u8::from(self.vsync),
            self.max_fps,
            self.resolution.name(),
            u8::from(self.fullscreen),
            u8::from(self.wide_view),
            u8::from(self.far_zoom),
            u8::from(self.confine),
            self.monitor,
            u8::from(self.right_hand_mouse),
        );
        if let Some(sensitivity) = self.mouse_sensitivity {
            text.push_str(&format!("mouse_sensitivity={sensitivity}\n"));
        }
        if let Some((x, y, width, height)) = self.window {
            text.push_str(&format!("window={x},{y},{width},{height}\n"));
        }
        text.push_str(&self.graphics.encode());
        text.push_str(&self.extra.to_text());
        let lines = 15
            + crate::registry_options::Extra::lines()
            + crate::graphics_quality::LINES
            + usize::from(self.window.is_some())
            + usize::from(self.mouse_sensitivity.is_some());
        assert!(text.lines().count() == lines, "the options");
        assert!(text.lines().all(|l| l.contains('=')), "each a key and a value");
        assert!(text.len() < 4096, "a short file");
        text
    }

    /// A window's place written `x,y,width,height` (whole points), with room to show.
    fn placement(text: &str) -> Option<(i32, i32, u32, u32)> {
        let mut parts = text.trim().split(',').map(str::trim);
        let x = parts.next()?.parse().ok()?;
        let y = parts.next()?.parse().ok()?;
        let width: u32 = parts.next()?.parse().ok()?;
        let height: u32 = parts.next()?.parse().ok()?;
        if parts.next().is_some() || !(1..=65_536).contains(&width) {
            return None;
        }
        let sides = 1..=65_536;
        assert!(sides.contains(&width), "checked above");
        assert!(text.contains(','), "four parts apart by commas");
        sides.contains(&height).then_some((x, y, width, height))
    }

    /// Takes a display option's line (`resolution`, `fullscreen`, `confine`, `monitor`,
    /// `window`); false when `key` is none of them.
    fn take_display(&mut self, key: &str, value: &str) -> bool {
        match key {
            "resolution" => {
                let parsed = crate::display::Resolution::parse(value);
                self.resolution = parsed.unwrap_or(self.resolution);
            }
            "fullscreen" => self.fullscreen = value.trim() == "1",
            "wide_view" => self.wide_view = value.trim() == "1",
            "far_zoom" => self.far_zoom = value.trim() != "0",
            "confine" => self.confine = value.trim() != "0",
            "monitor" => {
                let parsed = value.trim().parse::<u32>().ok().filter(|m| *m < MONITORS_MAX);
                self.monitor = parsed.unwrap_or(self.monitor);
            }
            "window" => self.window = Preferences::placement(value).or(self.window),
            _ => return false,
        }
        assert!(self.resolution.drawable(), "a resolution the frame can take");
        assert!(self.monitor < MONITORS_MAX, "a screen the setting can name");
        assert!(self.window.is_none_or(|w| w.2 >= 1 && w.3 >= 1), "a place with room");
        true
    }

    /// Options from `text`: the defaults, with each known `key=value` line over them, clamped
    /// to its slider's range. Unknown keys and malformed lines are skipped.
    pub fn parse(text: &str) -> Preferences {
        // An option the file lacks takes the original's default, as the loader's absent values
        // do (`FUN_0052779d`), not the settings screen's records' starts.
        let mut found = Preferences::original();
        found.extra = crate::registry_options::Extra::from_text(text);
        for line in text.lines().take(160) {
            let Some((key, value)) = line.split_once('=') else { continue };
            if found.take_display(key.trim(), value) {
                continue;
            }
            if found.graphics.take(key.trim(), value) {
                continue;
            }
            if key.trim() == "renderer" {
                found.renderer = Renderer::named(value).unwrap_or(found.renderer);
                assert!(Renderer::named(value).is_none_or(|r| r == found.renderer), "taken");
                continue;
            }
            let Ok(value) = value.trim().parse::<i32>() else { continue };
            let clamp = |(low, high, _): (i32, i32, i32)| value.clamp(low, high);
            match key.trim() {
                "sound" => found.sound = clamp(SOUND),
                "music" => found.music = clamp(MUSIC),
                "music_on" => found.music_on = value != 0,
                "vsync" => found.vsync = value != 0,
                "max_fps" => {
                    found.max_fps = u32::try_from(value.clamp(0, MAX_FPS_MAX)).unwrap_or(0)
                }
                "side_scroll" => found.side_scroll = clamp(SIDE),
                "grab_scroll" => found.grab_scroll = clamp(GRAB),
                "mouse_sensitivity" => found.mouse_sensitivity = Some(clamp(SENSITIVITY)),
                "right_hand_mouse" => found.right_hand_mouse = value != 0,
                _ => {}
            }
        }
        found.graphics.checks[crate::graphics_quality::VSYNC] = found.vsync;
        // Both MIP options follow Hi-Res Textures, as OK sets them (`FUN_005c76a2`).
        let dropped = u32::from(!found.graphics.checks[crate::graphics_quality::TEXTURES]);
        found.extra.set_number("MIP Levels to Drop", dropped);
        found.extra.set_number("Terrain MIP Levels to Drop", dropped);
        assert!(found.within(), "clamped into the ranges");
        assert!(text.contains("music_on") || found.music_on, "music on unless said");
        assert!(text.contains("vsync") || found.vsync, "vertical sync on unless said");
        assert!(found.max_fps <= MAX_FPS_MAX.unsigned_abs(), "a cap within reason");
        found
    }

    /// The options kept under `root` (at [`PATH`]), or the defaults when none are.
    pub fn load(root: &std::path::Path) -> Preferences {
        let found = Preferences::load_from(&root.join(PATH));
        assert!(found.within(), "within the ranges");
        assert!(found.monitor < MONITORS_MAX, "a screen there is");
        assert!(root.as_os_str().len() < 4096, "a path");
        found
    }

    /// The options kept in the file at `path`, or the defaults when there is none. Tests pass
    /// a file of their own, so that they never read or write the user's options.
    pub fn load_from(path: &std::path::Path) -> Preferences {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        assert!(path.as_os_str().len() < 4096, "a path");
        let found = Preferences::parse(&text);
        assert!(found.within(), "within the ranges");
        assert!(!text.is_empty() || found == Preferences::original(), "defaults without a file");
        found
    }

    /// Keeps the options under `root` (at [`PATH`]).
    pub fn save(&self, root: &std::path::Path) -> Result<(), String> {
        let path = root.join(PATH);
        assert!(path.starts_with(root), "under the root");
        assert!(path.ends_with("options.txt"), "the options' file");
        assert!(self.within(), "options within their ranges");
        self.save_to(&path)
    }

    /// Keeps the options in the file at `path`, making its folder if need be.
    pub fn save_to(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        let text = self.encode();
        assert!(!text.is_empty() && text.ends_with('\n'), "lines of options");
        // The text options (player name and the rest) keep their lines.
        let kept =
            crate::registry_options::text_lines(&std::fs::read_to_string(path).unwrap_or_default());
        std::fs::write(path, format!("{text}{kept}"))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        assert!(path.as_os_str().len() < 4096, "a path");
        assert_eq!(Preferences::parse(&text), *self, "what is written reads back");
        Ok(())
    }

    /// The options as the original has them at first, with no registry value kept: the
    /// options' constructor's (`FUN_0052779d`), which `LoadOptionsFromRegistry_00527b5a` takes
    /// for each absent value. These differ from [`Preferences::default`], the settings
    /// screen's records' starts that Restore Defaults shows (music 65 and the grab scroll 20
    /// here, 100 and 50 there).
    pub fn original() -> Preferences {
        let mut made = Preferences::default();
        crate::registry_options::apply(
            &mut made,
            &crate::registry_options::Options::default(),
            false,
        );
        assert!(made.within(), "within the ranges");
        assert!(made.mouse_sensitivity.is_none(), "no sensitivity chosen");
        made
    }

    /// What `SaveOptionsToRegistry_0052aa81` writes for these options.
    #[cfg(test)]
    pub fn to_registry(self) -> crate::registry_options::Registry {
        let mut registry = crate::registry_options::Registry::default();
        crate::registry_options::snapshot(&self).save(&mut registry);
        assert!(!registry.is_empty(), "options written");
        registry
    }

    /// The options `LoadOptionsFromRegistry_00527b5a` makes of `registry`, writing the
    /// defaults of the values it lacks back to it.
    #[cfg(test)]
    pub fn from_registry(registry: &mut crate::registry_options::Registry) -> Preferences {
        let chosen = registry.dword("Mouse Sensitivity").is_some();
        let options = crate::registry_options::Options::load(registry);
        let mut made = Preferences::original();
        crate::registry_options::apply(&mut made, &options, chosen);
        assert!(made.within(), "within the ranges");
        made
    }

    /// The side scroll's and the grab scroll's settings, as `scene::steer` takes them.
    pub fn scroll_settings(&self) -> (f32, f32) {
        (self.side_setting(), self.grab_setting())
    }

    /// The side (edge) scroll's setting: its slider over 100 (`_DAT_009193a8`).
    pub fn side_setting(&self) -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "a slider's value")]
        let setting = self.side_scroll as f32 * 0.01;
        assert!((1.5..=6.0).contains(&setting), "the side slider's range");
        assert!(setting <= view::steering::SETTING_MAX, "a setting the steering takes");
        setting
    }

    /// The grab scroll's setting, which the arrow keys share: its slider over 100
    /// (`DAT_009193ac`).
    pub fn grab_setting(&self) -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "a slider's value")]
        let setting = self.grab_scroll as f32 * 0.01;
        assert!((0.04..=1.0).contains(&setting), "the grab slider's range");
        assert!(setting <= view::steering::SETTING_MAX, "a setting the steering takes");
        setting
    }

    /// The pointer's sensitivity: the slider over 100 held at the form's least
    /// (`FUN_005c76a2`), or the constructor's 0.3125 before any was chosen.
    pub fn mouse_speed(&self) -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "a slider's value")]
        let speed = self
            .mouse_sensitivity
            .map_or(SENSITIVITY_DEFAULT, |v| (v as f32 * 0.01).max(SENSITIVITY_MIN));
        assert!((SENSITIVITY_MIN..=1.0).contains(&speed), "the slider's range over 100");
        assert!(self.mouse_sensitivity.is_some() || speed == SENSITIVITY_DEFAULT, "the default");
        speed
    }

    /// The sensitivity slider's position for the options: the value kept, or the default
    /// rounded to a whole hundredth (`FUN_0053ba92` rounds to the nearest), 31.
    fn sensitivity_shown(&self) -> i32 {
        #[allow(clippy::cast_possible_truncation, reason = "within the slider's range")]
        let shown = self.mouse_sensitivity.unwrap_or((SENSITIVITY_DEFAULT * 100.0).round() as i32);
        assert!((SENSITIVITY.0..=SENSITIVITY.1).contains(&shown), "on the slider");
        assert!(self.mouse_sensitivity.is_some() || shown == 31, "the default's hundredths");
        shown
    }

    /// The options as the settings screen `form`'s controls show them.
    pub fn show(&self, form: &crate::hud::Hud) {
        let widgets = &form.widgets;
        widgets.set_slider(SOUND_SLIDER, self.sound);
        widgets.set_slider(MUSIC_SLIDER, self.music);
        widgets.set_slider(SIDE_SCROLL_SLIDER, self.side_scroll);
        widgets.set_slider(GRAB_SCROLL_SLIDER, self.grab_scroll);
        widgets.set_slider(MOUSE_SENSITIVITY_SLIDER, self.sensitivity_shown());
        // `FUN_005c8026` checks the right-hand radio button, or the left-hand one.
        let hand = if self.right_hand_mouse { RIGHT_HAND_MOUSE } else { LEFT_HAND_MOUSE };
        widgets.set_checked(hand, true);
        let mut graphics = self.graphics;
        graphics.checks[crate::graphics_quality::VSYNC] = self.vsync;
        crate::graphics_quality::show(widgets, &graphics);
        crate::settings_screen::show(widgets, self);
        assert!(widgets.slider(SOUND_SLIDER).is_none_or(|v| v == self.sound), "shown");
        assert!(widgets.checked(MUSIC_OFF).is_none_or(|off| off != self.music_on), "shown");
        assert!(widgets.slider(GRAB_SCROLL_SLIDER).is_none_or(|v| v == self.grab_scroll));
    }

    /// The options the settings screen `form`'s controls hold (`FUN_005c76a2`, which OK
    /// runs): each slider's value, and music on unless its "off" radio button is checked; the
    /// graphics options (`crate::graphics_quality::read`); the renderer and vertical sync are the
    /// video tab's (`crate::video_tab::VideoTab::read`), so `kept`'s are kept, but vertical
    /// sync is its graphics check box.
    pub fn read(form: &crate::hud::Hud, kept: &Preferences) -> Preferences {
        let widgets = &form.widgets;
        let defaults = Preferences::default();
        let graphics = crate::graphics_quality::read(widgets, &kept.graphics);
        let found = Preferences {
            sound: widgets.slider(SOUND_SLIDER).unwrap_or(defaults.sound),
            music: widgets.slider(MUSIC_SLIDER).unwrap_or(defaults.music),
            music_on: widgets.checked(MUSIC_OFF) != Some(true),
            side_scroll: widgets.slider(SIDE_SCROLL_SLIDER).unwrap_or(defaults.side_scroll),
            grab_scroll: widgets.slider(GRAB_SCROLL_SLIDER).unwrap_or(defaults.grab_scroll),
            // OK reads the slider (`FUN_005c76a2`); a form without one, or a slider left at
            // the default's 31, keeps the kept value **[port: the original's OK makes the
            // default's 0.3125 the slider's 0.31]**.
            mouse_sensitivity: widgets
                .slider(MOUSE_SENSITIVITY_SLIDER)
                .filter(|v| *v != kept.sensitivity_shown())
                .or(kept.mouse_sensitivity),
            // Left-handed exactly when the right-hand button is not checked (the call is
            // `SetMouseLeftHanded(checked == 0)`).
            right_hand_mouse: widgets.checked(RIGHT_HAND_MOUSE).unwrap_or(kept.right_hand_mouse),
            graphics,
            vsync: graphics.checks[crate::graphics_quality::VSYNC],
            extra: crate::settings_screen::read(widgets, kept),
            ..*kept
        };
        assert!(found.within(), "the sliders keep their ranges");
        assert!(found.music_on || widgets.checked(MUSIC_OFF) == Some(true), "off when checked");
        assert!(widgets.slider(SOUND_SLIDER).is_none_or(|v| v == found.sound), "as shown");
        found
    }
}

#[cfg(test)]
mod tests {
    use super::Preferences;

    /// Options written read back; a missing or garbled line keeps its default; values outside
    /// a slider's range are clamped into it.
    #[test]
    fn options_round_trip_and_clamp() {
        let set = Preferences {
            sound: 40,
            music: 0,
            music_on: false,
            side_scroll: 600,
            grab_scroll: 4,
            mouse_sensitivity: Some(75),
            right_hand_mouse: false,
            renderer: super::Renderer::OpenGl,
            vsync: false,
            max_fps: 144,
            resolution: crate::display::Resolution::Fixed((1280, 1024)),
            fullscreen: true,
            wide_view: true,
            far_zoom: false,
            confine: false,
            monitor: 1,
            window: Some((-1200, 40, 1024, 768)),
            graphics: crate::graphics_quality::Graphics {
                model_detail: 0,
                effect_detail: 1,
                checks: [true, false, true, false, false, true, true, false],
            },
            extra: {
                let mut extra = crate::registry_options::Extra::default();
                extra.0[crate::registry_options::index_of("Number Of AutoSaves").unwrap()] = 3;
                extra.0[crate::registry_options::index_of("Animation Smoothing").unwrap()] = 0;
                extra
            },
        };
        assert_eq!(Preferences::parse(&set.encode()), set);
        let none = Preferences { window: None, ..set };
        assert_eq!(Preferences::parse(&none.encode()), none, "no place remembered");
        let odd = Preferences::parse("resolution=100x80\nmonitor=99\nwindow=1,2,0,5\n");
        let window = crate::display::Resolution::Window;
        assert_eq!(odd.resolution, window, "a size too small keeps the default");
        let older = Preferences::parse("resolution=1024x768\n").resolution;
        assert_eq!(older, crate::display::Resolution::Fixed((1024, 768)), "the older form");
        assert!(!Preferences::parse("sound=1\n").fullscreen, "windowed unless asked");
        assert!(!Preferences::parse("sound=1\n").wide_view, "the original's view unless asked");
        assert!(Preferences::parse("sound=1\n").far_zoom, "the farther zoom unless asked not");
        assert_eq!((odd.monitor, odd.window), (0, None), "out of range, the defaults");
        assert!(Preferences::parse("sound=1\n").confine, "confined unless turned off");
        assert!(Preferences::parse("sound=40\n").vsync, "vertical sync unless turned off");
        assert_eq!(Preferences::parse("max_fps=99999\n").max_fps, 1000, "a cap within reason");
        let graphics = Preferences::parse("model_detail=7\nshadows=0\n").graphics;
        assert_eq!(graphics.model_detail, 2, "a detail past high is high");
        assert!(!graphics.checks[crate::graphics_quality::SHADOWS], "shadows off");
        let quiet = Preferences::parse("vsync=0\n");
        assert!(!quiet.graphics.checks[crate::graphics_quality::VSYNC], "the box follows");
        assert_eq!(Preferences::parse("sound=40\n").max_fps, 0, "uncapped unless said");
        assert_eq!(Preferences::parse("renderer=metal\n").renderer, super::Renderer::Metal);
        let unknown = Preferences::parse("renderer=vulkan\n").renderer;
        assert_eq!(unknown, super::DEFAULT_RENDERER, "an unknown renderer keeps the default");
        let garbled = Preferences::parse("sound=abc\nmusic_on\nside_scroll=9999\nwhat=1\n");
        assert_eq!(garbled.sound, 100, "garbled keeps the default");
        assert_eq!(garbled.side_scroll, 600, "clamped to the range");
        assert!(garbled.music_on);
        assert!((Preferences::default().side_setting() - 2.0).abs() < 1.0e-6);
        assert!((Preferences::default().grab_setting() - 0.5).abs() < 1.0e-6);
        let unset = Preferences { mouse_sensitivity: None, ..set };
        assert_eq!(Preferences::parse(&unset.encode()), unset, "no sensitivity chosen yet");
        assert!(Preferences::parse("sound=1\n").right_hand_mouse, "right-handed by default");
        let mouse = Preferences::parse("mouse_sensitivity=0\nright_hand_mouse=0\n");
        assert_eq!(mouse.mouse_sensitivity, Some(1), "held on the slider");
        assert!(!mouse.right_hand_mouse);
    }

    /// The sensitivity the pointer takes: the constructor's 0.3125 until one is chosen (shown
    /// as 31 on the slider), then the slider over 100 (`FUN_005c76a2`, 0.01 the constant at
    /// 008265b4), never under 0.01.
    #[test]
    fn mouse_sensitivity_from_the_slider() {
        let none = Preferences::default();
        assert_eq!(none.mouse_speed(), 0.3125);
        assert_eq!(none.sensitivity_shown(), 31, "round(31.25)");
        let chosen = Preferences { mouse_sensitivity: Some(50), ..none };
        assert_eq!(chosen.mouse_speed(), 50.0f32 * 0.01);
        assert_eq!(Preferences { mouse_sensitivity: Some(1), ..none }.mouse_speed(), 0.01);
        assert_eq!(Preferences { mouse_sensitivity: Some(100), ..none }.mouse_speed(), 1.0);
    }

    /// The options with no registry value kept are the options' constructor's (music 65,
    /// the grab scroll 20), not the settings screen's records' starts; a registry's values
    /// load into the options and the options save to the same registry, each held to its
    /// range; and the file keeps the text options through a save.
    #[test]
    fn registry_loads_and_saves_the_options() {
        let original = Preferences::original();
        assert_eq!((original.music, original.sound), (65, 100));
        assert_eq!((original.side_scroll, original.grab_scroll), (200, 20));
        assert_eq!(Preferences::parse(""), original, "an empty file");
        assert_eq!(Preferences::default().music, 100, "Restore Defaults is the records'");
        let mut registry = crate::registry_options::Registry::default();
        assert_eq!(Preferences::from_registry(&mut registry), original, "absent: defaults");
        assert_eq!(registry.dword("Music Volume"), Some(65), "and written back");
        assert_eq!(original.to_registry().dword("Grab Scroll Speed"), Some(20));
        let mut set = crate::registry_options::Registry::default();
        set.set_dword("Music Volume", 30);
        set.set_dword("Side Scroll Speed", 9999);
        set.set_dword("Grab Scroll Speed", 0);
        set.set_dword("Mouse Sensitivity", 80);
        set.set_dword("Display Shadows", 0);
        set.set_dword("Effect Detail", 9);
        set.set_dword("Number Of AutoSaves", 4);
        set.set_dword("Music Enabled", 0);
        let loaded = Preferences::from_registry(&mut set);
        assert_eq!((loaded.music, loaded.side_scroll, loaded.grab_scroll), (30, 600, 4));
        assert_eq!(loaded.mouse_sensitivity, Some(80));
        assert!(!loaded.graphics.checks[crate::graphics_quality::SHADOWS]);
        assert_eq!(loaded.graphics.effect_detail, 2, "held at high");
        assert!(!loaded.music_on);
        assert_eq!(loaded.extra.number("Number Of AutoSaves"), 4);
        let saved = loaded.to_registry();
        assert_eq!(saved.dword("Music Volume"), Some(30));
        assert_eq!(saved.dword("Mouse Sensitivity"), Some(80));
        assert_eq!(saved.dword("Number Of AutoSaves"), Some(4));
        let mut again = saved.clone();
        assert_eq!(Preferences::from_registry(&mut again), loaded, "what is saved loads back");
        let path = std::env::temp_dir().join(format!("ee-options-{}.txt", std::process::id()));
        let mut texts = crate::registry_options::read_texts(&path);
        assert_eq!(texts[0], "Direct3D");
        texts[3] = "Tyler".to_string();
        crate::registry_options::write_texts(&path, &texts).unwrap();
        loaded.save_to(&path).unwrap();
        assert_eq!(Preferences::load_from(&path), loaded, "the numbers read back");
        assert_eq!(crate::registry_options::read_texts(&path)[3], "Tyler", "the names are kept");
        std::fs::remove_file(&path).unwrap();
    }
}

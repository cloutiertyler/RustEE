//! The settings screen's graphics options and quality presets (`notes/platform.md` 6): the
//! model and effect detail radio buttons, the eight option check boxes, and the five "Graphics
//! Quality" presets with a custom sixth, as the original shows them (`FUN_005c84cc`), matches
//! them to a preset (`FUN_005c7338`), applies a preset clicked (`FUN_005c74f4`, from the
//! handler at 005c70de), follows an option clicked (the handler at 005c715f) and reads them on
//! OK (`ApplyGameOptionsForm_005c76a2`).
//!
//! The presets are the tables at 00830ae0 to 00830b44 in `.rdata`: two arrays of five words
//! (model and effect detail) and eight of five bytes (one per check box), read from the
//! executable. The options' defaults are the options' constructor's (`FUN_0052779d`), which
//! are exactly the "Best" preset.

/// The preset radio buttons (`dbuicontrols` 3011 to 3015, form places 67 to 71, the form's
/// `+0x10c` to `+0x11c`), from the lowest quality to the highest, and the custom one (3016,
/// place 72, `+0x120`, string 7070 "Custom").
pub const PRESET_RADIOS: [u32; PRESETS_COUNT] = [3011, 3012, 3013, 3014, 3015];
pub const CUSTOM_RADIO: u32 = 3016;
/// Model detail's radio buttons by the detail they set: Low (3021, `+0x134`, 0), Medium (3020,
/// `+0x130`, 1), High (3019, `+0x12c`, 2) (strings 7136 "Model Detail", 7025, 7138, 7024).
pub const MODEL_RADIOS: [u32; 3] = [3021, 3020, 3019];
/// Effect detail's, likewise (3025, 3024, 3023: `+0x144`, `+0x140`, `+0x13c`; string 7137).
pub const EFFECT_RADIOS: [u32; 3] = [3025, 3024, 3023];
/// The check boxes, in the order the preset tables list them: Hi-Res Filter (3026, `+0x148`),
/// Hi-Res Lighting (3027, `+0x14c`), Hi-Res Textures (3028, `+0x150`), Vertical Sync (3029,
/// `+0x154`), Shadows (3030, `+0x158`), Clouds (3031, `+0x15c`), Weather Effects (3032,
/// `+0x160`) and Fullscreen Antialiasing (3287, place 105, `+0x1a4`).
pub const CHECKS: [u32; CHECKS_COUNT] = [3026, 3027, 3028, 3029, 3030, 3031, 3032, 3287];
pub const CHECKS_COUNT: usize = 8;
/// The number of presets; the custom one is this index (`FUN_005c7338` returns 5).
pub const PRESETS_COUNT: usize = 5;
pub const CUSTOM: u32 = 5;
/// The highest detail a radio button sets.
pub const DETAIL_MAX: u8 = 2;

const _: () = assert!(CUSTOM as usize == PRESETS_COUNT, "custom follows the presets");
const _: () = assert!(CUSTOM_RADIO == PRESET_RADIOS[PRESETS_COUNT - 1] + 1, "the run's last");

/// The graphics options as the video tab's controls hold them. Detail is 0 (low) to 2 (high).
/// The original keeps them as the options' "Model Detail" and "Effect Detail" (registry,
/// `DAT_00919418` and `DAT_0091941c`), "Trilinear Filter" (`DAT_00919459`), "Unit Lighting"
/// (`DAT_00919462`), "MIP Levels to Drop" and "Terrain MIP Levels to Drop" (both 0 when the
/// textures are high resolution, both 1 otherwise: `DAT_00919414`, `DAT_00919430`), "Wait for
/// VSync" (`DAT_0091945c`), "Display Shadows" (`DAT_00919454`), "Display Clouds"
/// (`DAT_00919453`), the weather (`DAT_00919465`, which `EEEnvironmentManager::SetEnabled`
/// takes as a game loads, never saved) and full-screen antialiasing (`DAT_00919468`, the
/// rasterizer's state `0xa8`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Graphics {
    pub model_detail: u8,
    pub effect_detail: u8,
    /// The check boxes, in [`CHECKS`]' order.
    pub checks: [bool; CHECKS_COUNT],
}

/// The places of the check boxes in [`Graphics::checks`].
pub const FILTER: usize = 0;
pub const LIGHTING: usize = 1;
pub const TEXTURES: usize = 2;
pub const VSYNC: usize = 3;
pub const SHADOWS: usize = 4;
pub const CLOUDS: usize = 5;
pub const WEATHER: usize = 6;
pub const ANTIALIASING: usize = 7;

/// Each preset's model detail (00830ae0) and effect detail (00830af4), lowest quality first.
const MODEL_DETAIL: [u8; PRESETS_COUNT] = [0, 1, 1, 2, 2];
const EFFECT_DETAIL: [u8; PRESETS_COUNT] = [0, 1, 1, 2, 2];
/// Each check box's state in each preset (00830b08, 00830b10, ... 00830b40, eight bytes apart).
const CHECK_TABLES: [[bool; PRESETS_COUNT]; CHECKS_COUNT] = [
    [false, false, false, false, true],
    [false, false, false, true, true],
    [false, false, false, true, true],
    [true, true, true, true, true],
    [false, false, true, true, true],
    [false, false, true, true, true],
    [false, false, false, false, false],
    [false, false, false, false, false],
];

impl Default for Graphics {
    /// The options' constructor's (`FUN_0052779d`): high model and effect detail, the filter,
    /// the lighting, the textures (no MIP levels dropped), vertical sync, shadows and clouds
    /// on; weather and antialiasing off. That is the "Best" preset.
    fn default() -> Graphics {
        let made = Graphics {
            model_detail: 2,
            effect_detail: 2,
            checks: [true, true, true, true, true, true, false, false],
        };
        assert_eq!(made, preset(CUSTOM - 1).expect("Best"), "the defaults");
        assert!(made.within(), "a detail the radio buttons set");
        made
    }
}

impl Graphics {
    /// Whether both details are ones a radio button sets.
    pub fn within(&self) -> bool {
        let ok = self.model_detail <= DETAIL_MAX && self.effect_detail <= DETAIL_MAX;
        assert!(MODEL_RADIOS.len() == usize::from(DETAIL_MAX) + 1, "a radio a detail");
        assert!(EFFECT_RADIOS.len() == MODEL_RADIOS.len(), "the same three");
        ok
    }
}

/// The options file's keys for the check boxes the port keeps there, by their place in
/// [`Graphics::checks`]. Vertical sync is the file's `vsync`, and antialiasing is never kept
/// on (OK turns it off).
const KEYS: [(&str, usize); 6] = [
    ("hires_filter", FILTER),
    ("hires_lighting", LIGHTING),
    ("hires_textures", TEXTURES),
    ("shadows", SHADOWS),
    ("clouds", CLOUDS),
    ("weather", WEATHER),
];

/// The lines [`Graphics::encode`] writes.
pub const LINES: usize = 2 + KEYS.len();

impl Graphics {
    /// The options as lines of the options file (`crate::preferences`), `key=value` each.
    pub fn encode(&self) -> String {
        let mut text =
            format!("model_detail={}\neffect_detail={}\n", self.model_detail, self.effect_detail);
        for (key, at) in KEYS {
            text.push_str(&format!("{key}={}\n", u8::from(self.checks[at])));
        }
        assert_eq!(text.lines().count(), LINES, "a line an option");
        assert!(self.within(), "details a radio button sets");
        text
    }

    /// Takes one line of the options file; false when `key` is not a graphics option. A
    /// detail past high is clamped to high; a garbled value keeps the option.
    pub fn take(&mut self, key: &str, value: &str) -> bool {
        let number = value.trim().parse::<u32>().ok();
        let detail = |kept: u8| number.map_or(kept, |n| u8::try_from(n.min(2)).expect("small"));
        match key {
            "model_detail" => self.model_detail = detail(self.model_detail),
            "effect_detail" => self.effect_detail = detail(self.effect_detail),
            _ => {
                let Some((_, at)) = KEYS.iter().find(|(k, _)| *k == key) else {
                    return false;
                };
                self.checks[*at] = number.map_or(self.checks[*at], |n| n != 0);
            }
        }
        assert!(self.within(), "clamped to a radio button's detail");
        assert!(!key.is_empty(), "a key");
        true
    }
}

/// Preset `index`'s options (`FUN_005c74f4`, which sets the controls from the tables), or
/// `None` past the five, where the original changes nothing.
pub fn preset(index: u32) -> Option<Graphics> {
    let at = usize::try_from(index).ok().filter(|i| *i < PRESETS_COUNT)?;
    let mut checks = [false; CHECKS_COUNT];
    for (check, table) in checks.iter_mut().zip(CHECK_TABLES.iter()) {
        *check = table[at];
    }
    let found =
        Graphics { model_detail: MODEL_DETAIL[at], effect_detail: EFFECT_DETAIL[at], checks };
    assert!(found.within(), "the tables' details");
    assert!(found.checks[VSYNC], "every preset waits for the display");
    Some(found)
}

/// The preset the options match (`FUN_005c7338`): the first, lowest quality first, whose eight
/// check boxes and two details are the options', else [`CUSTOM`].
pub fn preset_of(graphics: &Graphics) -> u32 {
    let found = (0..CUSTOM).find(|i| preset(*i).is_some_and(|p| p == *graphics)).unwrap_or(CUSTOM);
    assert!(found <= CUSTOM, "a preset or custom");
    assert!(found == CUSTOM || preset(found) == Some(*graphics), "a match");
    found
}

/// The radio button that shows `detail` among `radios`.
fn radio(radios: &[u32; 3], detail: u8) -> u32 {
    assert!(detail <= DETAIL_MAX, "a detail a radio button sets");
    let found = radios[usize::from(detail)];
    assert!(radios.contains(&found), "one of the three");
    found
}

/// Shows `graphics` in the settings screen's controls (`FUN_005c84cc`): the check boxes and
/// the detail radio buttons, then the preset they match, or the custom radio button.
pub fn show(widgets: &crate::widgets::Widgets, graphics: &Graphics) {
    assert!(graphics.within(), "a detail the radio buttons set");
    set_controls(widgets, graphics);
    let index = preset_of(graphics);
    let chosen = PRESET_RADIOS.get(index as usize).copied().unwrap_or(CUSTOM_RADIO);
    widgets.set_checked(chosen, true);
    assert!(widgets.checked(chosen).is_none_or(|c| c), "the preset shown");
}

/// Sets the check boxes and detail radio buttons to `graphics`.
fn set_controls(widgets: &crate::widgets::Widgets, graphics: &Graphics) {
    for (position, checked) in CHECKS.iter().zip(graphics.checks) {
        widgets.set_checked(*position, checked);
    }
    widgets.set_checked(radio(&MODEL_RADIOS, graphics.model_detail), true);
    widgets.set_checked(radio(&EFFECT_RADIOS, graphics.effect_detail), true);
    assert!(widgets.checked(CHECKS[VSYNC]).is_none_or(|c| c == graphics.checks[VSYNC]));
    assert!(graphics.within(), "shown");
}

/// The detail `radios` show, or `kept` when none is checked (the original leaves the option
/// as it was then).
fn detail(widgets: &crate::widgets::Widgets, radios: &[u32; 3], kept: u8) -> u8 {
    let found = (0..=DETAIL_MAX)
        .rev()
        .find(|d| widgets.checked(radios[usize::from(*d)]) == Some(true))
        .unwrap_or(kept);
    assert!(found <= DETAIL_MAX || found == kept, "a detail");
    assert!(radios.len() == 3, "three radio buttons");
    found
}

/// The options the controls hold, over `kept` for any control the form lacks. The original
/// tests the radio buttons low first (`FUN_005c76a2`); only one of each run is checked, so the
/// order does not matter. OK always turns antialiasing off (`DAT_00919468 = 0`): the original
/// never reads its check box.
pub fn read(widgets: &crate::widgets::Widgets, kept: &Graphics) -> Graphics {
    let mut checks = kept.checks;
    for (check, position) in checks.iter_mut().zip(CHECKS) {
        *check = widgets.checked(position).unwrap_or(*check);
    }
    checks[ANTIALIASING] = false;
    let found = Graphics {
        model_detail: detail(widgets, &MODEL_RADIOS, kept.model_detail),
        effect_detail: detail(widgets, &EFFECT_RADIOS, kept.effect_detail),
        checks,
    };
    assert!(found.within(), "the radio buttons' details");
    assert!(!found.checks[ANTIALIASING], "antialiasing off");
    found
}

/// Follows a click on control `position` (the original's two handlers): a preset's radio
/// button sets every option to the preset (005c70de); a check box or detail radio button
/// re-checks the preset the options now match, or the custom one (005c715f). Returns whether
/// the click was one of these.
pub fn follow(widgets: &crate::widgets::Widgets, position: u32, kept: &Graphics) -> bool {
    if let Some(index) = PRESET_RADIOS.iter().position(|p| *p == position) {
        let chosen = preset(u32::try_from(index).expect("five")).expect("a preset");
        set_controls(widgets, &chosen);
        assert_eq!(read(widgets, &chosen).model_detail, chosen.model_detail, "set");
        return true;
    }
    let option = CHECKS.contains(&position)
        || MODEL_RADIOS.contains(&position)
        || EFFECT_RADIOS.contains(&position);
    if option {
        // The original compares the antialiasing box as it shows, not as OK would read it.
        let mut shown = read(widgets, kept);
        shown.checks[ANTIALIASING] = widgets.checked(CHECKS[ANTIALIASING]).unwrap_or(false);
        let index = preset_of(&shown);
        let chosen = PRESET_RADIOS.get(index as usize).copied().unwrap_or(CUSTOM_RADIO);
        widgets.set_checked(chosen, true);
    }
    assert!(!PRESET_RADIOS.contains(&position), "presets handled above");
    option
}

#[cfg(test)]
mod tests {
    use super::{CUSTOM, Graphics, preset, preset_of};

    /// The five presets as the executable's tables give them, lowest first: everything off
    /// but vertical sync; medium detail; shadows and clouds; high detail with the lighting and
    /// the textures; and the filter too. Weather and antialiasing are in none.
    #[test]
    fn the_presets_are_the_original_tables() {
        let rows: Vec<(u8, u8, [bool; 8])> = (0..5)
            .map(|i| preset(i).expect("a preset"))
            .map(|p| (p.model_detail, p.effect_detail, p.checks))
            .collect();
        let (f, t) = (false, true);
        assert_eq!(rows[0], (0, 0, [f, f, f, t, f, f, f, f]));
        assert_eq!(rows[1], (1, 1, [f, f, f, t, f, f, f, f]));
        assert_eq!(rows[2], (1, 1, [f, f, f, t, t, t, f, f]));
        assert_eq!(rows[3], (2, 2, [f, t, t, t, t, t, f, f]));
        assert_eq!(rows[4], (2, 2, [t, t, t, t, t, t, f, f]));
        assert_eq!(preset(5), None, "the original sets nothing past the five");
    }

    /// Each preset matches itself; changing any option of the best makes it custom, and the
    /// defaults are the best.
    #[test]
    fn options_match_a_preset_or_custom() {
        for i in 0..5 {
            assert_eq!(preset_of(&preset(i).expect("a preset")), i);
        }
        assert_eq!(preset_of(&Graphics::default()), 4, "the constructor's options are Best");
        let mut changed = Graphics::default();
        changed.checks[super::WEATHER] = true;
        assert_eq!(preset_of(&changed), CUSTOM, "weather is in no preset");
        let lower = Graphics { effect_detail: 1, ..Graphics::default() };
        assert_eq!(preset_of(&lower), CUSTOM);
        let mut no_sync = preset(0).expect("the lowest");
        no_sync.checks[super::VSYNC] = false;
        assert_eq!(preset_of(&no_sync), CUSTOM, "every preset syncs");
    }
}

//! The game's options as the original keeps them in the registry (`notes/options.md`):
//! `LoadOptionsFromRegistry_00527b5a` reads them from `HKEY_CURRENT_USER\Software\SSSI\Empire
//! Earth` into the options object, writing the default back for each value that is absent, and
//! `SaveOptionsToRegistry_0052aa81` writes them out. The options' constructor (`FUN_0052779d`)
//! gives the defaults.
//!
//! The port has no registry. A [`Registry`] is the same names and values in memory, kept in the
//! options file (`crate::preferences::PATH`) as `reg.<value name>=<value>` lines. [`Options::load`]
//! and [`Options::save`] are the two functions over it, each option read, defaulted, clamped
//! and written as the original does; [`SPECS`] is their table, one row per option.
//!
//! The object the loader fills is the constructor's object less four bytes: the loader's
//! offset `X` is the constructor's `X - 4`, and its defaults (`DAT_009138e0` and the rest,
//! the loader's object at `0x9133e4` constructed by `FUN_0052779d`) are the constructor's
//! values at those places **[sure]**.

use std::collections::BTreeMap;

/// How an option is read, defaulted and written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A float kept as a whole hundredth: read as the integer times 0.01 (`008265b4`), written
    /// as the float times 100, rounded (`FUN_0053ba92`). `floor_read` makes a stored 0 or 1 read
    /// as 1 (the mouse's sensitivity); `floor_save` does so as it is written (the mouse's and
    /// both scroll speeds).
    Hundredths { default: f32, floor_read: bool, floor_save: bool },
    /// A whole number, read as stored. `max` holds a value above it down to it (a signed
    /// comparison, the two details' `2 < n` becoming 2).
    Number { default: u32, max: Option<i32> },
    /// A yes or no: read as true when the stored value is 1 (`strict`) or when it is not 0,
    /// written as 0 or 1.
    Flag { default: bool, strict: bool },
}

/// What the loader does with an option, besides reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maps {
    /// The port keeps it nowhere else: it is in [`Extra`].
    Extra,
    /// The port keeps it as a field of `Preferences` (or its graphics options), which the
    /// conversions read and write.
    Field,
}

/// One registry value: its name, how it is read, whether the saver writes it, and whether the
/// loader writes its default back when it is absent (the keyboard layout is never written).
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub name: &'static str,
    pub kind: Kind,
    pub saved: bool,
    pub default_written: bool,
    pub maps: Maps,
}

const fn hundredths(default: f32, floor_read: bool, floor_save: bool) -> Kind {
    Kind::Hundredths { default, floor_read, floor_save }
}
const fn number(default: u32) -> Kind {
    Kind::Number { default, max: None }
}
const fn flag(default: bool) -> Kind {
    Kind::Flag { default, strict: true }
}
const fn spec(name: &'static str, kind: Kind, saved: bool, maps: Maps) -> Spec {
    Spec { name, kind, saved, default_written: true, maps }
}

/// Every numeric and yes or no option, in the order the loader reads them
/// (`LoadOptionsFromRegistry_00527b5a`). The defaults are the constructor's (`FUN_0052779d`).
pub const SPECS: [Spec; 49] = [
    spec("Mouse Sensitivity", hundredths(0.3125, true, true), true, Maps::Field),
    spec("Side Scroll Speed", hundredths(2.0, false, true), true, Maps::Field),
    spec("Grab Scroll Speed", hundredths(0.2, false, true), true, Maps::Field),
    spec("Game Bit Depth", number(16), true, Maps::Extra),
    spec("Network Adapter", number(0), true, Maps::Extra),
    spec("Game Window Height", number(600), true, Maps::Extra),
    spec("Game Window Width", number(800), true, Maps::Extra),
    spec("Screen ID", number(0), true, Maps::Extra),
    spec("Texture Bit Depth", number(16), true, Maps::Extra),
    spec("Wait for VSync", Kind::Flag { default: true, strict: false }, true, Maps::Field),
    spec("Music Volume", hundredths(0.65, false, false), true, Maps::Field),
    spec("Sound Volume", hundredths(1.0, false, false), true, Maps::Field),
    spec("Reverb Enabled", flag(true), true, Maps::Extra),
    spec("AutoSave In Milliseconds", number(600_000), true, Maps::Extra),
    spec("Number Of AutoSaves", number(10), true, Maps::Extra),
    spec("Max PTs per Second", number(125), true, Maps::Extra),
    spec("Min PTs per Second", number(15), true, Maps::Extra),
    spec("PT Rate Tuning Threshold (percent)", number(30), true, Maps::Extra),
    spec("Max CT Send Interval", number(2250), true, Maps::Extra),
    spec("CT Send Interval Step Down", number(10), true, Maps::Extra),
    spec("CT Send Interval Step Up", number(125), true, Maps::Extra),
    spec("Enable Animal Herds", flag(true), false, Maps::Extra),
    spec("Ambient Sounds", flag(true), true, Maps::Extra),
    spec("UseAreaEffectOverlays", flag(true), true, Maps::Extra),
    spec("UseCandidateWindow", flag(false), false, Maps::Extra),
    spec("Show Blood", flag(true), true, Maps::Extra),
    spec("Right Hand Mouse Orientation", flag(true), true, Maps::Field),
    spec("Music Enabled", flag(true), true, Maps::Field),
    spec("Max Number Of Sounds (percent)", hundredths(1.0, false, false), true, Maps::Extra),
    spec("ZoomStyle", number(0), true, Maps::Extra),
    Spec {
        default_written: false,
        ..spec("Starting Keyboard Layout", number(0), false, Maps::Extra)
    },
    spec("Unit Scale Factor", hundredths(1.0, false, false), false, Maps::Extra),
    spec("Unit Lighting", flag(true), true, Maps::Field),
    spec("Model Detail", Kind::Number { default: 2, max: Some(2) }, true, Maps::Field),
    spec("MIP Levels to Drop", number(0), true, Maps::Extra),
    spec("Zoom Lock", hundredths(1.0, false, false), true, Maps::Extra),
    spec("Effect Detail", Kind::Number { default: 2, max: Some(2) }, true, Maps::Field),
    spec("Trilinear Filter", flag(true), true, Maps::Field),
    spec("Button MIP Levels to Drop", number(0), true, Maps::Extra),
    spec("Terrain MIP Levels to Drop", number(0), true, Maps::Extra),
    spec("Animation Smoothing", flag(true), true, Maps::Extra),
    spec("Display Shadows", flag(true), true, Maps::Field),
    spec("Display Clouds", flag(true), true, Maps::Field),
    spec("Computer Player Difficulty Level", number(1), true, Maps::Extra),
    spec("Debug OOS Handling", flag(true), true, Maps::Extra),
    spec("Take JPG Screenshots", flag(false), true, Maps::Extra),
    spec("Take End Game Screenshots", flag(false), true, Maps::Extra),
    spec("Show Auto Waypoints", flag(false), false, Maps::Extra),
    spec("Last Open Post Game Stats Page", number(1), true, Maps::Extra),
];

/// How many options the table holds.
pub const COUNT: usize = SPECS.len();

/// The text options, in the loader's order, with their defaults and whether the loader writes
/// the default back (`Load Game Name` is only read). The constructor makes every string empty
/// except the rasterizer's name, `Direct3D` (`s_Direct3D_008a9870`), and before the loader runs
/// `EEInitializeDefaultSettings` (00527ae7) gives the player's name, the hosted game's and the two
/// Sierra.com names string 0x771b, [`UNKNOWN`].
pub const TEXTS: [(&str, &str, bool); 13] = [
    ("Rasterizer Name", "Direct3D", true),
    ("Installed From Volume", "", true),
    ("Installed From Directory", "", true),
    ("Player Name", UNKNOWN, true),
    ("WonNet Password", "", true),
    ("Host Game Name", UNKNOWN, true),
    ("Sierra.com User ID", UNKNOWN, true),
    ("Sierra.com Game Name", UNKNOWN, true),
    ("Last Quick Save", "", true),
    ("Last Auto Save", "", true),
    ("Load Game Name", "", false),
    ("Last Game File", "", true),
    ("Last Scenario File", "", true),
];

/// The English of string 0x771b, the name of a person who has given none.
pub const UNKNOWN: &str = "Unknown";

/// The prefix of an option's line in the options file.
pub const LINE_PREFIX: &str = "reg.";

/// The registry in memory: value names to their stored text (a DWORD in decimal).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registry {
    values: BTreeMap<String, String>,
}

impl Registry {
    /// The registry the `reg.` lines of an options file hold; other lines are not its.
    pub fn from_text(text: &str) -> Registry {
        let mut found = Registry::default();
        for line in text.lines().take(256) {
            let Some(rest) = line.strip_prefix(LINE_PREFIX) else { continue };
            let Some((name, value)) = rest.split_once('=') else { continue };
            found.values.insert(name.to_string(), value.to_string());
        }
        assert!(found.values.len() <= 256, "a bounded file");
        found
    }

    /// The `reg.` lines, in name order.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for (name, value) in &self.values {
            assert!(!name.contains('=') && !name.contains('\n'), "a name a line holds");
            let value: String = value.chars().map(|c| if c < ' ' { ' ' } else { c }).collect();
            text.push_str(&format!("{LINE_PREFIX}{name}={value}\n"));
        }
        assert!(text.lines().count() == self.values.len(), "a line a value");
        text
    }

    /// A DWORD value, or none when absent or not a number (the query fails).
    pub fn dword(&self, name: &str) -> Option<u32> {
        let found = self.values.get(name)?.trim().parse::<u32>().ok();
        assert!(found.is_none() || self.values.contains_key(name), "a value that is there");
        found
    }

    /// A string value, or none when absent.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    pub fn set_dword(&mut self, name: &str, value: u32) {
        assert!(!name.is_empty(), "a name");
        self.values.insert(name.to_string(), value.to_string());
        assert_eq!(self.dword(name), Some(value), "what is set is read");
    }

    pub fn set_text(&mut self, name: &str, value: &str) {
        assert!(!name.is_empty(), "a name");
        self.values.insert(name.to_string(), value.to_string());
        assert!(self.text(name).is_some(), "what is set is there");
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// A stored DWORD as the signed number the loader compares.
fn signed(stored: u32) -> i32 {
    i32::from_ne_bytes(stored.to_ne_bytes())
}

/// A signed number as the DWORD stored.
fn unsigned(whole: i32) -> u32 {
    u32::from_ne_bytes(whole.to_ne_bytes())
}

/// `FUN_0053ba92`: a float rounded to the nearest whole number (the x87's `fistp`, ties to even).
fn round_nearest(value: f64) -> i32 {
    assert!(value.is_finite(), "a number");
    assert!(value.abs() < 2.0e9, "a whole number fits");
    #[allow(clippy::cast_possible_truncation, reason = "within i32, asserted above")]
    let whole = value.round_ties_even() as i32;
    whole
}

/// A float's whole hundredths as the registry stores them: `f * 100` rounded. With `floor`, a
/// result under 2 becomes 1 (`if ((int)n < 2) n = 1`).
pub fn hundredths_of(value: f32, floor: bool) -> u32 {
    let mut whole = round_nearest(f64::from(value) * 100.0);
    if floor && whole < 2 {
        whole = 1;
    }
    assert!(!floor || whole >= 1, "held at 1");
    unsigned(whole)
}

/// A stored whole hundredth as the float it reads as: `n * 0.01` (`008265b4`, `0.01f`), with
/// `floor` holding a stored 0 or 1 up to 1.
pub fn from_hundredths(stored: u32, floor: bool) -> f32 {
    let mut whole = signed(stored);
    if floor && whole < 2 {
        whole = 1;
    }
    #[allow(clippy::cast_precision_loss, reason = "the original converts an int to a float")]
    let value = whole as f32 * 0.01;
    assert!(!floor || value >= 0.01, "at least a hundredth");
    value
}

/// The values of every option, as the options object holds them: a float's bits, a number, or
/// 0 or 1, by the table's index; and the text options.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub values: [u32; COUNT],
    pub texts: [String; TEXTS.len()],
}

/// Which options are read as floats.
fn is_float(spec: &Spec) -> bool {
    matches!(spec.kind, Kind::Hundredths { .. })
}

/// The constructor's value of an option, as the options object holds it.
fn default_value(spec: &Spec) -> u32 {
    match spec.kind {
        Kind::Hundredths { default, .. } => default.to_bits(),
        Kind::Number { default, .. } => default,
        Kind::Flag { default, .. } => u32::from(default),
    }
}

impl Default for Options {
    /// The options' constructor (`FUN_0052779d`).
    fn default() -> Options {
        let values = std::array::from_fn(|i| default_value(&SPECS[i]));
        let texts = std::array::from_fn(|i| TEXTS[i].1.to_string());
        Options { values, texts }
    }
}

/// The place of a value name in [`SPECS`].
pub fn index_of(name: &str) -> Option<usize> {
    let found = SPECS.iter().position(|s| s.name == name);
    assert!(found.is_none_or(|i| SPECS[i].name == name), "the one named");
    found
}

impl Options {
    /// A value as the float it holds (for the hundredths options).
    pub fn real(&self, name: &str) -> f32 {
        let at = index_of(name).expect("an option");
        assert!(is_float(&SPECS[at]), "a float option");
        f32::from_bits(self.values[at])
    }

    /// A value as a number (the number options, and yes or no as 0 or 1).
    pub fn number(&self, name: &str) -> u32 {
        let at = index_of(name).expect("an option");
        assert!(!is_float(&SPECS[at]), "not a float option");
        self.values[at]
    }

    /// A yes or no option.
    pub fn flag(&self, name: &str) -> bool {
        let at = index_of(name).expect("an option");
        assert!(matches!(SPECS[at].kind, Kind::Flag { .. }), "a yes or no option");
        self.values[at] != 0
    }

    /// `LoadOptionsFromRegistry_00527b5a`: each option from `registry`, or its constructor
    /// default (also written to `registry`) when it is absent. The constants the loader stores
    /// itself (the options at loader offsets `0x5a0`, `0x5a4`, `0x5a5`, `0x5a6`, `0x5a9` to
    /// `0x5ae`, `0x5b2`, `0x5bd`, `0x5c0`, `0x5c2`'s zero, the timer at `0x520`) are not options
    /// and are not kept.
    pub fn load(registry: &mut Registry) -> Options {
        let mut found = Options::default();
        for (at, spec) in SPECS.iter().enumerate() {
            let stored = registry.dword(spec.name);
            match (stored, spec.kind) {
                (Some(n), Kind::Hundredths { floor_read, .. }) => {
                    found.values[at] = from_hundredths(n, floor_read).to_bits();
                }
                (Some(n), Kind::Number { max, .. }) => {
                    found.values[at] = match max {
                        Some(top) if top < signed(n) => unsigned(top),
                        _ => n,
                    };
                }
                (Some(n), Kind::Flag { strict, .. }) => {
                    found.values[at] = u32::from(if strict { n == 1 } else { n != 0 });
                }
                (None, kind) => {
                    if spec.default_written {
                        registry.set_dword(spec.name, absent_written(spec, kind));
                    } else {
                        // The keyboard layout takes the default and leaves the registry alone.
                        assert!(spec.name == "Starting Keyboard Layout", "the one exception");
                    }
                }
            }
        }
        for (at, (name, default, written)) in TEXTS.iter().enumerate() {
            match registry.text(name) {
                Some(text) => found.texts[at] = text.to_string(),
                None if *written => registry.set_text(name, default),
                None => {}
            }
        }
        assert!(signed(found.values[index_of("Model Detail").expect("there")]) <= 2, "detail held");
        assert!(
            signed(found.values[index_of("Effect Detail").expect("there")]) <= 2,
            "detail held"
        );
        found
    }

    /// `SaveOptionsToRegistry_0052aa81`: every saved option to `registry`.
    pub fn save(&self, registry: &mut Registry) {
        for (at, spec) in SPECS.iter().enumerate() {
            if !spec.saved {
                continue;
            }
            let stored = match spec.kind {
                Kind::Hundredths { floor_save, .. } => {
                    hundredths_of(f32::from_bits(self.values[at]), floor_save)
                }
                Kind::Number { .. } => self.values[at],
                Kind::Flag { .. } => u32::from(self.values[at] != 0),
            };
            registry.set_dword(spec.name, stored);
        }
        for (at, (name, _, written)) in TEXTS.iter().enumerate() {
            if *written {
                registry.set_text(name, &self.texts[at]);
            }
        }
        assert!(registry.len() >= SPECS.iter().filter(|s| s.saved).count(), "every one saved");
    }
}

/// What the loader writes for an absent option: the default as its stored number.
fn absent_written(spec: &Spec, kind: Kind) -> u32 {
    match kind {
        // The default float times 100, rounded, with no floor (`local_c = FUN_0053ba92()`).
        Kind::Hundredths { default, .. } => hundredths_of(default, false),
        Kind::Number { default, .. } => default,
        Kind::Flag { default, .. } => {
            assert!(!spec.name.is_empty(), "a named option");
            u32::from(default)
        }
    }
}

/// The options the port keeps nowhere else, by table index (those marked [`Maps::Extra`];
/// the others' places hold their defaults and are never read).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extra(pub [u32; COUNT]);

impl Default for Extra {
    fn default() -> Extra {
        Extra(Options::default().values)
    }
}

impl Extra {
    /// Takes the extra options from `registry`'s lines, as the loader reads them. Options the
    /// registry lacks keep their defaults.
    pub fn from_text(text: &str) -> Extra {
        let mut registry = Registry::from_text(text);
        let loaded = Options::load(&mut registry);
        let mut found = Extra::default();
        for (at, spec) in SPECS.iter().enumerate() {
            if spec.maps == Maps::Extra {
                found.0[at] = loaded.values[at];
            }
        }
        found
    }

    /// The `reg.` lines for the extra options the saver writes.
    pub fn to_text(self) -> String {
        let options = Options { values: self.0, ..Options::default() };
        let mut registry = Registry::default();
        options.save(&mut registry);
        let mut text = String::new();
        let mut lines = 0;
        for (at, spec) in SPECS.iter().enumerate() {
            if spec.maps == Maps::Extra && spec.saved {
                let value = registry.dword(spec.name).expect("saved");
                text.push_str(&format!("{LINE_PREFIX}{}={value}\n", spec.name));
                lines += 1;
                assert!(at < COUNT, "in the table");
            }
        }
        assert_eq!(text.lines().count(), lines, "a line an option");
        text
    }

    /// How many lines [`Extra::to_text`] writes.
    pub fn lines() -> usize {
        SPECS.iter().filter(|s| s.maps == Maps::Extra && s.saved).count()
    }

    /// An extra option's value by name.
    pub fn number(&self, name: &str) -> u32 {
        let at = index_of(name).expect("an option");
        assert!(SPECS[at].maps == Maps::Extra, "an extra option");
        assert!(!is_float(&SPECS[at]), "not a float");
        self.0[at]
    }

    /// An extra yes or no option.
    pub fn flag(&self, name: &str) -> bool {
        let at = index_of(name).expect("an option");
        assert!(SPECS[at].maps == Maps::Extra, "an extra option");
        assert!(matches!(SPECS[at].kind, Kind::Flag { .. }), "yes or no");
        self.0[at] != 0
    }

    /// An extra float option (a hundredth-kept one).
    pub fn real(&self, name: &str) -> f32 {
        let at = index_of(name).expect("an option");
        assert!(SPECS[at].maps == Maps::Extra, "an extra option");
        assert!(is_float(&SPECS[at]), "a float");
        f32::from_bits(self.0[at])
    }

    /// Sets an extra whole-number option, as the settings screen's OK does.
    pub fn set_number(&mut self, name: &str, value: u32) {
        let at = index_of(name).expect("an option");
        assert!(SPECS[at].maps == Maps::Extra, "an extra option");
        assert!(matches!(SPECS[at].kind, Kind::Number { .. }), "a whole number");
        self.0[at] = value;
    }

    /// Sets an extra yes or no option, kept as 0 or 1.
    pub fn set_flag(&mut self, name: &str, value: bool) {
        let at = index_of(name).expect("an option");
        assert!(SPECS[at].maps == Maps::Extra, "an extra option");
        assert!(matches!(SPECS[at].kind, Kind::Flag { .. }), "yes or no");
        self.0[at] = u32::from(value);
    }

    /// Sets an extra float option, kept as the float's bits as the options object holds it.
    pub fn set_real(&mut self, name: &str, value: f32) {
        let at = index_of(name).expect("an option");
        assert!(SPECS[at].maps == Maps::Extra, "an extra option");
        assert!(is_float(&SPECS[at]) && value.is_finite(), "a float");
        self.0[at] = value.to_bits();
    }
}

#[cfg(test)]
/// The options as the registry would hold them for `prefs`: its own fields in their places,
/// and [`Extra`]'s for the rest (`SaveOptionsToRegistry_0052aa81`'s source).
pub fn snapshot(prefs: &crate::preferences::Preferences) -> Options {
    use crate::graphics_quality as quality;
    let mut options = Options { values: prefs.extra.0, ..Options::default() };
    let real = |options: &mut Options, name: &str, value: f32| {
        options.values[index_of(name).expect("an option")] = value.to_bits();
    };
    let yes = |options: &mut Options, name: &str, value: bool| {
        options.values[index_of(name).expect("an option")] = u32::from(value);
    };
    let mouse = prefs.mouse_sensitivity.map_or(0.3125, |n| from_hundredths(unsigned(n), false));
    real(&mut options, "Mouse Sensitivity", mouse);
    real(&mut options, "Side Scroll Speed", from_hundredths(unsigned(prefs.side_scroll), false));
    real(&mut options, "Grab Scroll Speed", from_hundredths(unsigned(prefs.grab_scroll), false));
    real(&mut options, "Music Volume", from_hundredths(unsigned(prefs.music), false));
    real(&mut options, "Sound Volume", from_hundredths(unsigned(prefs.sound), false));
    yes(&mut options, "Music Enabled", prefs.music_on);
    yes(&mut options, "Right Hand Mouse Orientation", prefs.right_hand_mouse);
    yes(&mut options, "Wait for VSync", prefs.vsync);
    let checks = &prefs.graphics.checks;
    yes(&mut options, "Unit Lighting", checks[quality::LIGHTING]);
    yes(&mut options, "Trilinear Filter", checks[quality::FILTER]);
    yes(&mut options, "Display Shadows", checks[quality::SHADOWS]);
    yes(&mut options, "Display Clouds", checks[quality::CLOUDS]);
    let detail = |n: u8| u32::from(n);
    options.values[index_of("Model Detail").expect("there")] = detail(prefs.graphics.model_detail);
    options.values[index_of("Effect Detail").expect("there")] =
        detail(prefs.graphics.effect_detail);
    assert!(options.number("Model Detail") <= 2, "a detail");
    options
}

/// Takes `options` into `prefs`: the fields it keeps, held to their sliders' ranges, and the
/// extra options. `mouse_chosen` says the registry had a mouse sensitivity (otherwise the
/// constructor's 0.3125 stays unchosen).
pub fn apply(prefs: &mut crate::preferences::Preferences, options: &Options, mouse_chosen: bool) {
    use crate::graphics_quality as quality;
    let hundredths = |name: &str, floor: bool| {
        i32::try_from(hundredths_of(options.real(name), floor)).unwrap_or(i32::MAX)
    };
    prefs.sound = hundredths("Sound Volume", false).clamp(0, 100);
    prefs.music = hundredths("Music Volume", false).clamp(0, 100);
    prefs.side_scroll = hundredths("Side Scroll Speed", true).clamp(150, 600);
    prefs.grab_scroll = hundredths("Grab Scroll Speed", true).clamp(4, 100);
    prefs.mouse_sensitivity =
        mouse_chosen.then(|| hundredths("Mouse Sensitivity", true).clamp(1, 100));
    prefs.music_on = options.flag("Music Enabled");
    prefs.right_hand_mouse = options.flag("Right Hand Mouse Orientation");
    prefs.vsync = options.flag("Wait for VSync");
    let checks = &mut prefs.graphics.checks;
    checks[quality::LIGHTING] = options.flag("Unit Lighting");
    checks[quality::FILTER] = options.flag("Trilinear Filter");
    checks[quality::SHADOWS] = options.flag("Display Shadows");
    checks[quality::CLOUDS] = options.flag("Display Clouds");
    checks[quality::VSYNC] = prefs.vsync;
    let detail = |name: &str| u8::try_from(options.number(name).min(2)).unwrap_or(2);
    prefs.graphics.model_detail = detail("Model Detail");
    prefs.graphics.effect_detail = detail("Effect Detail");
    for (at, spec) in SPECS.iter().enumerate() {
        if spec.maps == Maps::Extra {
            prefs.extra.0[at] = options.values[at];
        }
    }
    assert!(prefs.graphics.within(), "details the radio buttons set");
}

#[cfg(test)]
/// The text options kept in the options file, beside the numbers (the player's name, the last
/// game and scenario, and the rest).
pub fn texts_from(text: &str) -> [String; TEXTS.len()] {
    let mut registry = Registry::from_text(text);
    Options::load(&mut registry).texts
}

/// The lines of `text` that are text options', each ending in a newline.
pub fn text_lines(text: &str) -> String {
    let mut kept = String::new();
    for line in text.lines().filter(|l| is_text_line(l)) {
        kept.push_str(line);
        kept.push('\n');
    }
    assert!(kept.is_empty() || kept.ends_with('\n'), "whole lines");
    kept
}

#[cfg(test)]
/// The text options in the options file at `path` (the defaults when there is none).
pub fn read_texts(path: &std::path::Path) -> [String; TEXTS.len()] {
    texts_from(&std::fs::read_to_string(path).unwrap_or_default())
}

/// Keeps the text option `name` as `value` in the options file at `path`, with every other line
/// as it is.
pub fn write_text(path: &std::path::Path, name: &str, value: &str) -> Result<(), String> {
    assert!(TEXTS.iter().any(|(text, _, _)| *text == name), "a text option");
    let old = std::fs::read_to_string(path).unwrap_or_default();
    let start = format!("{LINE_PREFIX}{name}=");
    let mut text: String =
        old.lines().filter(|l| !l.starts_with(&start)).map(|l| format!("{l}\n")).collect();
    let mut registry = Registry::default();
    registry.set_text(name, value);
    text.push_str(&registry.to_text());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    std::fs::write(path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
    assert!(text.ends_with('\n'), "whole lines");
    Ok(())
}

#[cfg(test)]
/// Keeps `texts` in the options file at `path`, with every other line as it is.
pub fn write_texts(path: &std::path::Path, texts: &[String; TEXTS.len()]) -> Result<(), String> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    let mut text: String =
        old.lines().filter(|l| !is_text_line(l)).map(|l| format!("{l}\n")).collect();
    text.push_str(&texts_to_text(texts));
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    std::fs::write(path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
    assert!(read_texts(path) == *texts, "what is written reads back");
    Ok(())
}

#[cfg(test)]
/// The `reg.` lines of the text options.
pub fn texts_to_text(texts: &[String; TEXTS.len()]) -> String {
    let mut registry = Registry::default();
    for (at, (name, _, written)) in TEXTS.iter().enumerate() {
        if *written {
            registry.set_text(name, &texts[at]);
        }
    }
    registry.to_text()
}

/// Whether an options file line is one of the text options' lines (which the numeric options'
/// writes keep as they are).
pub fn is_text_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix(LINE_PREFIX) else { return false };
    let name = rest.split_once('=').map_or(rest, |(name, _)| name);
    TEXTS.iter().any(|(text, _, _)| *text == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every option, read from an empty registry, takes the constructor's default and writes
    /// it back (the keyboard layout and the read-only load name excepted); saved and read
    /// again, every option comes back as it was.
    #[test]
    fn every_option_defaults_and_round_trips() {
        let mut registry = Registry::default();
        let loaded = Options::load(&mut registry);
        assert_eq!(loaded, Options::default(), "an empty registry gives the constructor's");
        for spec in &SPECS {
            let written = registry.dword(spec.name);
            assert_eq!(written.is_some(), spec.default_written, "{}", spec.name);
        }
        assert_eq!(registry.dword("Mouse Sensitivity"), Some(31), "round(31.25)");
        assert_eq!(registry.dword("Side Scroll Speed"), Some(200));
        assert_eq!(registry.dword("Grab Scroll Speed"), Some(20));
        assert_eq!(registry.dword("Music Volume"), Some(65));
        assert_eq!(registry.dword("Sound Volume"), Some(100));
        assert_eq!(registry.text("Rasterizer Name"), Some("Direct3D"));
        assert_eq!(registry.text("Load Game Name"), None, "only read");
        assert_eq!(registry.dword("Starting Keyboard Layout"), None, "never written");
        let mut saved = Registry::default();
        loaded.save(&mut saved);
        let mut again = saved.clone();
        let reloaded = Options::load(&mut again);
        for (at, spec) in SPECS.iter().enumerate() {
            if spec.saved {
                // A float round-trips through its hundredths: 0.3125 is kept as 31.
                let same = if is_float(spec) {
                    hundredths_of(f32::from_bits(reloaded.values[at]), false)
                        == hundredths_of(f32::from_bits(loaded.values[at]), false)
                } else {
                    reloaded.values[at] == loaded.values[at]
                };
                assert!(same, "{}", spec.name);
            }
        }
        assert_eq!(reloaded.texts, loaded.texts);
        assert_eq!(Registry::from_text(&saved.to_text()), saved, "the text form reads back");
    }

    /// Each number option's value and range: stored values are read as stored, the two details
    /// are held at 2, the mouse's hundredths at 1, flags are 1 or not (VSync: nonzero).
    #[test]
    fn values_read_with_their_ranges() {
        let mut registry = Registry::default();
        for spec in &SPECS {
            registry.set_dword(spec.name, 7);
        }
        let options = Options::load(&mut registry);
        assert_eq!(options.number("Model Detail"), 2, "2 < 7 held at 2");
        assert_eq!(options.number("Effect Detail"), 2);
        assert_eq!(options.number("Game Bit Depth"), 7, "read as stored");
        assert_eq!(options.number("Computer Player Difficulty Level"), 7);
        assert_eq!(options.real("Side Scroll Speed"), 7.0f32 * 0.01);
        assert!(!options.flag("Display Shadows"), "7 is not 1");
        assert!(options.flag("Wait for VSync"), "any nonzero");
        let mut low = Registry::default();
        low.set_dword("Mouse Sensitivity", 0);
        low.set_dword("Model Detail", 1);
        low.set_dword("Effect Detail", 0);
        low.set_dword("Wait for VSync", 0);
        low.set_dword("Show Blood", 1);
        let options = Options::load(&mut low);
        assert_eq!(options.real("Mouse Sensitivity"), 0.01, "0 reads as 1 hundredth");
        assert_eq!(options.number("Model Detail"), 1);
        assert_eq!(options.number("Effect Detail"), 0);
        assert!(!options.flag("Wait for VSync"));
        assert!(options.flag("Show Blood"));
        let mut negative = Registry::default();
        negative.set_dword("Model Detail", u32::MAX);
        assert_eq!(Options::load(&mut negative).number("Model Detail"), u32::MAX, "signed");
        let mut text = Registry::default();
        text.set_text("Mouse Sensitivity", "abc");
        let options = Options::load(&mut text);
        assert_eq!(options.real("Mouse Sensitivity"), 0.3125, "not a number: absent");
        assert_eq!(text.dword("Mouse Sensitivity"), Some(31), "and written back");
    }

    /// The saver floors the mouse's and the two scroll speeds at 1 and rounds the others,
    /// and leaves out the five options it does not save.
    #[test]
    fn saving_rounds_and_floors() {
        let mut options = Options::default();
        let set = |options: &mut Options, name: &str, value: f32| {
            options.values[index_of(name).expect("there")] = value.to_bits();
        };
        set(&mut options, "Mouse Sensitivity", 0.004);
        set(&mut options, "Side Scroll Speed", 0.0);
        set(&mut options, "Grab Scroll Speed", 0.0149);
        set(&mut options, "Music Volume", 0.0049);
        set(&mut options, "Sound Volume", 0.0);
        let mut registry = Registry::default();
        options.save(&mut registry);
        assert_eq!(registry.dword("Mouse Sensitivity"), Some(1), "floored");
        assert_eq!(registry.dword("Side Scroll Speed"), Some(1));
        assert_eq!(registry.dword("Grab Scroll Speed"), Some(1), "1.49 rounds to 1");
        assert_eq!(registry.dword("Music Volume"), Some(0), "0.49 rounds down, no floor");
        assert_eq!(registry.dword("Sound Volume"), Some(0), "no floor");
        for name in [
            "Enable Animal Herds",
            "Unit Scale Factor",
            "Starting Keyboard Layout",
            "UseCandidateWindow",
            "Show Auto Waypoints",
        ] {
            assert_eq!(registry.dword(name), None, "{name} is not saved");
        }
        assert_eq!(registry.dword("Zoom Lock"), Some(100));
    }

    /// The hundredths conversions: reading takes the integer times the float 0.01, writing
    /// rounds to the nearest whole, ties to even.
    #[test]
    fn hundredths_round_trip() {
        for n in 2..=1000u32 {
            assert_eq!(hundredths_of(from_hundredths(n, false), false), n, "{n}");
        }
        assert_eq!(hundredths_of(0.3125, false), 31);
        assert_eq!(hundredths_of(0.375, false), 38, "37.5 ties to even");
        assert_eq!(hundredths_of(0.125, false), 12, "12.5 ties to even");
        assert_eq!(from_hundredths(0, true), 0.01);
        assert_eq!(from_hundredths(1, true), 0.01);
        assert_eq!(from_hundredths(0, false), 0.0);
    }

    /// The extra options keep their lines in the options file and read them back, and the text
    /// options keep theirs apart.
    #[test]
    fn extras_and_texts_in_the_file() {
        let extra = Extra::default();
        assert_eq!(extra.number("Game Bit Depth"), 16);
        assert_eq!(extra.number("Game Window Width"), 800);
        assert_eq!(extra.number("Game Window Height"), 600);
        assert!(extra.flag("Animation Smoothing"), "smooth animation on by default");
        assert_eq!(extra.real("Zoom Lock"), 1.0);
        let text = extra.to_text();
        assert_eq!(text.lines().count(), Extra::lines());
        assert_eq!(Extra::from_text(&text), extra, "the defaults read back");
        let mut changed = extra;
        changed.0[index_of("Number Of AutoSaves").expect("there")] = 3;
        changed.0[index_of("Animation Smoothing").expect("there")] = 0;
        assert_eq!(Extra::from_text(&changed.to_text()), changed);
        assert!(!Extra::from_text("reg.Animation Smoothing=0\n").flag("Animation Smoothing"));
        assert!(!Extra::from_text("reg.Animation Smoothing=2\n").flag("Animation Smoothing"));
        let mut texts = texts_from("");
        assert_eq!(texts[0], "Direct3D");
        texts[3] = "Tyler".to_string();
        let line = texts_to_text(&texts);
        assert_eq!(texts_from(&line)[3], "Tyler");
        assert!(line.lines().all(is_text_line));
        assert!(!is_text_line("reg.Zoom Lock=100"), "a number option's line");
        assert!(!is_text_line("sound=1"));
    }

    /// The table's names are unique and every one is found by `index_of` at its own row, and
    /// `Options::default` holds a value for each; the text options are 13, `Load Game Name`
    /// alone not written back.
    #[test]
    fn the_tables_have_one_row_per_name() {
        let names: std::collections::BTreeSet<&str> = SPECS.iter().map(|s| s.name).collect();
        assert_eq!(names.len(), COUNT, "no name twice");
        for (at, spec) in SPECS.iter().enumerate() {
            assert_eq!(index_of(spec.name), Some(at), "{}", spec.name);
        }
        assert_eq!(index_of("No Such Option"), None);
        let texts: std::collections::BTreeSet<&str> = TEXTS.iter().map(|t| t.0).collect();
        assert_eq!(texts.len(), TEXTS.len());
        assert!(names.is_disjoint(&texts), "a value is a number or a text, not both");
        let unwritten: Vec<&str> = TEXTS.iter().filter(|t| !t.2).map(|t| t.0).collect();
        assert_eq!(unwritten, ["Load Game Name"]);
        assert_eq!(Options::default().values.len(), COUNT);
    }

    /// The constructor's defaults for the options the player meets first (`FUN_0052779d`):
    /// an 800 by 600 window at 16 bits, the quarter-screen scroll speeds, music at 0.65.
    #[test]
    fn the_constructors_defaults() {
        let options = Options::default();
        assert_eq!(options.number("Game Window Width"), 800);
        assert_eq!(options.number("Game Window Height"), 600);
        assert_eq!(options.number("Game Bit Depth"), 16);
        assert_eq!(options.number("Texture Bit Depth"), 16);
        assert_eq!(options.number("AutoSave In Milliseconds"), 600_000);
        assert_eq!(options.number("Number Of AutoSaves"), 10);
        assert_eq!(options.number("Max PTs per Second"), 125);
        assert_eq!(options.number("Min PTs per Second"), 15);
        assert_eq!(options.number("Max CT Send Interval"), 2250);
        assert_eq!(options.number("Model Detail"), 2);
        assert_eq!(options.real("Music Volume"), 0.65);
        assert_eq!(options.real("Mouse Sensitivity"), 0.3125);
        assert!(options.flag("Show Blood") && options.flag("Display Shadows"));
        assert!(!options.flag("Take JPG Screenshots") && !options.flag("UseCandidateWindow"));
    }

    /// The options file's lines: only `reg.` lines with an equals sign are the registry's, a
    /// value keeps any further equals signs, control characters in a value become spaces, and a
    /// value that is not a number reads as no DWORD but is still a text.
    #[test]
    fn the_file_lines_are_the_registrys_only_when_they_are_regs() {
        let text = "sound=1\nreg.Player Name=a=b\nreg.NoEquals\n#reg.X=1\nreg.Zoom Lock=100\n";
        let registry = Registry::from_text(text);
        assert_eq!(registry.len(), 2);
        assert_eq!(registry.text("Player Name"), Some("a=b"));
        assert_eq!(registry.dword("Zoom Lock"), Some(100));
        assert_eq!(registry.dword("Player Name"), None, "not a number");
        assert_eq!(registry.dword("Missing"), None);
        let mut messy = Registry::default();
        messy.set_text("Host Game Name", "two\tparts");
        assert_eq!(messy.to_text(), "reg.Host Game Name=two parts\n");
        assert!(Registry::from_text("").is_empty());
    }

    /// A file of more than 256 lines is read only as far as its 256th (the port's bound).
    #[test]
    fn a_long_file_is_read_to_256_lines() {
        let text: String = (0..300).map(|n| format!("reg.V{n}={n}\n")).collect();
        let registry = Registry::from_text(&text);
        assert_eq!(registry.len(), 256);
        assert_eq!(registry.dword("V255"), Some(255));
        assert_eq!(registry.dword("V256"), None);
    }

    /// A stored number is read as a signed one for the two details' ceiling, and written back
    /// held down to it; `-1` stays itself on a save.
    #[test]
    fn the_detail_ceiling_is_written_back_held() {
        let mut registry = Registry::default();
        registry.set_dword("Model Detail", 9);
        let options = Options::load(&mut registry);
        assert_eq!(options.number("Model Detail"), 2);
        let mut saved = Registry::default();
        options.save(&mut saved);
        assert_eq!(saved.dword("Model Detail"), Some(2));
    }
}

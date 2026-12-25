//! The editor's panel: the original's bottom bar (`EEUIFScenarioEditor`) with its seven tabs,
//! each tab's controls, and the map preview, laid out on the editor's 800 × 600 design and
//! scaled to the frame.
//!
//! **The original [sure for what is cited].** The editor's form keeps the map above a panel
//! from y 438 to the bottom of its 800 × 600 design (the form's `+0x1fc`, `+0x1f0`, `+0x1f8`),
//! drawn on `textures\scenpart`; tabs that fill the screen (Players, Story/Instructions: flag
//! byte `+0x1d` of each tab's entry at 008adfc0) draw `textures\Scenfull` instead, a 4 × 3
//! `UIBFull` of 256-pixel tiles on the 800 × 600 design. The tabs are, in order
//! (`EEUIFScenarioEditor::CreateTabGroup` 0058eb4b, table 008adfc0): Map (`EEUIFSEMap`, string
//! 0x213a), Elevation (`EEUIFSEElevation`, 0x213b), Terrain (`EEUIFSETerrain`, 0x213c), Units
//! (`EESEUnit`, 0x213d), Triggers (`EESETriggerScreen`, 0x213e), Players (`EESEPlayerScreen`,
//! 0x1b61) and Story/Instructions (`EESEInstructions`, 0x2143). The brush group sits at (5,
//! 448) with "Brush Size" (0x5014) over five radio buttons 19 apart; Undo and Redo are 65 × 25
//! (0x501a, 0x501b).
//!
//! The tab buttons are icons in `textures\SE Buttons`, 31 square and 44 apart along y 567
//! (`CreateTabGroup` 0058e79a), each 32 texels square at the places the tabs' table gives
//! ([`ICONS`]).
//!
//! **The port's own.** Without that texture the port draws them where the original does, captioned with the first letters of the tab's
//! name, and each tab's controls above them from y 448 in its own arrangement.
//! The map preview at the panel's right is the in-game minimap's turn
//! (`crate::hud::Orientation`) of the edited map.

use super::player_pages::{Page, RowPress};
use super::terrain_list::Which;
use super::tools::PlayerRow;
use super::trigger_form::Press;
use crate::scene;
use view::interface::{Frame, Picture};
use view::layout::Rectangle;

/// The design the panel is laid out on.
pub(super) const DESIGN: (f32, f32) = (800.0, 600.0);
/// The top of the panel on the design (the form's `+0x1fc`).
pub(super) const PANEL_TOP: f32 = 438.0;
const _: () = assert!(PANEL_TOP < DESIGN.1, "a panel on the screen");
/// Where each page's controls start, as the original's do (its brush group sits at (5, 448)).
pub(super) const PAGE_TOP: f32 = PANEL_TOP + 10.0;
/// The tab buttons: their top (567), their size (31) and the distance from one to the next (44)
/// (`EEUIFScenarioEditor::CreateTabGroup` 0058e79a).
const TAB_TOP: f32 = 567.0;
const TAB_SIZE: f32 = 31.0;
const TAB_PITCH: f32 = 44.0;
const _: () = assert!(TAB_TOP + TAB_SIZE <= DESIGN.1, "the tab row on the screen");
/// The map preview's square on the design (`EEUIMiniMap` as 0058d3e1 makes it).
const PREVIEW: Rectangle = Rectangle { left: 662.0, top: 454.0, right: 795.0, bottom: 587.0 };

const PARCHMENT_TEXT: u32 = 0x002a_1a08;
const BUTTON: u32 = 0x003a_2a18;
const BUTTON_ON: u32 = 0x0080_6030;
/// The bar over a marked line: `GEColor` (0, 0, 1).
const LINE_MARK: u32 = 0x0000_00ff;
const BUTTON_EDGE: u32 = 0x00d8_c090;
/// A combo box's and an edit box's face, lighter than the parchment's text.
const BOX_FACE: u32 = 0x00f0_e4c4;
/// An edit box's face while it is typed into.
const BOX_TYPED: u32 = 0x00ff_fbe8;
const BUTTON_TEXT: u32 = 0x00f0_e0b0;

/// The editor's tabs, in the original's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Map,
    Elevation,
    Terrain,
    Units,
    Triggers,
    Players,
    Story,
}

/// Each tab, its caption's string id and the caption without the user's strings.
pub(super) const TABS: [(Tab, u32, &str); 7] = [
    (Tab::Map, 0x213a, "Map"),
    (Tab::Elevation, 0x213b, "Elevation"),
    (Tab::Terrain, 0x213c, "Terrain"),
    (Tab::Units, 0x213d, "Units"),
    (Tab::Triggers, 0x213e, "Triggers"),
    (Tab::Players, 0x1b61, "Players"),
    (Tab::Story, 0x2143, "Story/Instructions"),
];

impl Tab {
    /// Whether the tab covers the map with the full parchment (flag `+0x1d` of its entry).
    pub(super) fn full(self) -> bool {
        let full = matches!(self, Tab::Players | Tab::Story);
        assert!(!full || self != Tab::Map, "the map tab shows the map");
        assert!(TABS.iter().any(|(t, _, _)| *t == self), "one of the tabs");
        full
    }

    /// Whether the port draws the tab over the map with the full parchment: the full tabs.
    /// The triggers tab sits over the lower map and the panel (`top`).
    pub(super) fn covers(self) -> bool {
        let covers = self.full();
        assert!(!covers || self != Tab::Map, "the map tab shows the map");
        assert!(covers || !self.full(), "every full tab covers");
        covers
    }

    /// Whether design point `(x, y)` is on what the tab draws, not on the map: below its top, and
    /// in the Units tab on the column at the left (`units_page::COLUMN`).
    pub(super) fn holds(self, (x, y): (f32, f32)) -> bool {
        assert!(x.is_finite() && y.is_finite(), "a point");
        let column = self == Tab::Units && x < super::units_page::COLUMN.0;
        self.covers() || y >= self.top() || column
    }

    /// The top of what the tab draws over the screen: where the trigger screen leaves the map's
    /// viewport (279 high, `EESETriggerScreen::OnShow` 0056ce77), else the panel's top.
    pub(super) fn top(self) -> f32 {
        let top = if self == Tab::Triggers { 279.0 } else { PANEL_TOP };
        assert!(top <= PANEL_TOP, "within the panel or above");
        assert!(top > 0.0, "below the screen's top");
        top
    }
}

/// What a control does when pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Tab(Tab),
    Brush(usize),
    Undo,
    Redo,
    /// A combo box's drop button, a line of its open list, and the list scrolled (`boxes`).
    OpenBox(super::boxes::PanelBox),
    BoxLine(super::boxes::PanelBox, u32),
    BoxScroll(i32),
    /// The map tab's radio (`map_page::Kind`), its seed's box and Create Map.
    MapKind(super::map_page::Kind),
    MapSeed,
    /// One of the blank map's four number boxes (`map_page::NUMBERS`).
    MapNumber(u8),
    CreateMap,
    /// The elevation tab's level slider pressed at a level.
    LevelAt(i32),
    /// The elevation tab's radio: Paint Hills, Paint Cliffs or Paint Cliff Paths.
    Elevation(scenario::elevation::Mode),
    /// One of the terrain tab's lists scrolled by lines (`terrain_list`).
    TerrainScroll(Which, i32),
    /// A line of the terrain tab's terrain list chosen (`EESEUITerrainTypeLB`).
    PickTerrain(u8),
    /// Chooses a line of the terrain colour list: the terrain type it holds.
    PickColour(u32),
    /// The terrain tab's paint type: Terrain (false) or the Bulldozer (true).
    PaintType(bool),
    Move,
    Delete,
    /// A line of the units tab's cargo list chosen, and its Remove button.
    CargoLine(usize),
    RemoveCargo,
    Copy,
    Rotate(i32),
    /// The unit list's World Player and Players radios, its kind of unit and its sort chosen, its
    /// line stepped, and Place, which arms the line's class to be placed.
    UnitWorld(bool),
    UnitFilter(u8),
    UnitSort(u8),
    UnitLine(i32),
    /// A line of the unit list box pressed (`EEUIFSELBUnitList`, control 0x3f1): the line
    /// chosen, and a press on the line already chosen activates it (`OnLineActivated`
    /// 00589993), which starts its placement.
    UnitPick(usize),
    Place,
    /// A press on a row of the players tab, 0 being the one for all players.
    Row(u32, RowPress),
    /// A press on the diplomacy page (`diplomacy_page`).
    Diplomacy(super::diplomacy_page::Press),
    /// The players tab's page and its Set All Players.
    Page(Page),
    SetAll,
    Tech(super::techs_page::Press),
    Save,
    /// The triggers tab's Hide UI box.
    HideUi,
    /// The file buttons Load, Test and Exit (`toolbar`).
    Load,
    Test,
    Exit,
    /// Quick save and quick load (`EEAQuickSaveLoad`), the triggers saved and loaded alone
    /// (`EEUIESaveScenarioTriggersOnly`, `EEUIELoadScenarioTriggersOnly`).
    QuickSave,
    QuickLoad,
    SaveTriggers,
    LoadTriggers,
    /// A press on the triggers tab.
    Trigger(Press),
    /// A press on the story tab.
    Story(super::story_page::Press),
    /// The Civilization Builder's button (`civ_tool`).
    CivBuilder,
}

/// A control: its rectangle on the design, its text, what it does (none for a label), and
/// whether it shows chosen.
#[derive(Clone, Debug)]
pub(super) struct Control {
    pub rect: Rectangle,
    pub text: String,
    pub action: Option<Action>,
    pub on: bool,
    /// What the control shows of a terrain or a terrain colour (`EESEUITerrainTypeLB`,
    /// `EESEUITerrainColorLB`, the preview).
    pub swatch: Option<Swatch>,
    /// A slider's range and thumb (`EEUIFSEElevation` 00590734's level slider, 0x9d): a press
    /// on its track puts the thumb there.
    pub slider: Option<Slider>,
    /// What the control is drawn as: a button, or one of the original's widgets.
    pub widget: Widget,
    /// Where a label with a width puts its text.
    pub side: Side,
}

/// A label's alignment in its width (`UITextLabel` `+0x11c`: 0, 1 and 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Middle,
    Right,
}

/// A control's picture on the terrain tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Swatch {
    /// A terrain's texture at the line's left.
    Terrain(u8),
    /// A terrain type's colours side by side across the line.
    Colours(u32),
    /// A terrain's texture over the whole control, shaded by a type's colours.
    Shaded(u8, Option<u32>),
}

/// How a control with an action is drawn (`UIButton`, `UICheckBox`, `UIComboBox`, `UIEditBox`
/// and the lines of a `UIListBox`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Widget {
    #[default]
    Button,
    /// A square, ticked while `on`, with its caption beside it.
    CheckBox,
    /// A tri-state check box's third state (`UITriStateCheckBox::SetCheckState` 1007dada, state
    /// 2): the square crossed. Its first two states are `CheckBox` clear and ticked.
    CrossBox,
    /// A radio button (`UIRadioButton`): a square with a dot while `on`, its caption beside it.
    RadioButton,
    /// A box showing the chosen line, with the drop button at its right end.
    ComboBox,
    /// A box of text, framed while it is typed into (`on`).
    EditBox,
    /// A line of a list box (or of a combo box's open list), chosen while `on`.
    Line,
    /// A line of the tech lists with the bar `EESEUITechListBox::DrawPolygons` 0058765f draws
    /// over it, before the text: a tech that a move of the chosen one takes along.
    MarkedLine,
    /// A box of wrapped lines (`UIEditBox` of several lines), shown from the line given, or to
    /// its end when that is past it.
    TextBox(u32),
    /// The colour button (`EEUIBColor`): a button all of one colour, as a pixel.
    Color(u32),
}

impl Widget {
    /// Whether it is a list's line.
    fn is_line(self) -> bool {
        matches!(self, Widget::Line | Widget::MarkedLine)
    }
}

/// A slider's lowest and highest values and where its thumb is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Slider {
    pub low: i32,
    pub high: i32,
    pub at: i32,
}

impl Slider {
    /// The value under design x `x` on a track from `left` to `right`, held to the range.
    pub(super) fn value_at(&self, x: f32, (left, right): (f32, f32)) -> i32 {
        assert!(self.low < self.high && right > left, "a range and a track");
        let fraction = ((x - left) / (right - left)).clamp(0.0, 1.0);
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, reason = "tiny")]
        let value = self.low + (fraction * (self.high - self.low) as f32).round() as i32;
        assert!((self.low..=self.high).contains(&value), "inside the range");
        value
    }

    /// The value under a design point on the track `r`: along its longer side, an upright
    /// track's highest value at its top.
    fn under(&self, (x, y): (f32, f32), r: &Rectangle) -> i32 {
        assert!(x.is_finite() && y.is_finite(), "a point");
        let value = if upright(r) {
            self.value_at(-y, (-r.bottom, -r.top))
        } else {
            self.value_at(x, (r.left, r.right))
        };
        assert!((self.low..=self.high).contains(&value), "inside the range");
        value
    }
}

/// Whether a slider's track `r` stands upright.
fn upright(r: &Rectangle) -> bool {
    r.bottom - r.top > r.right - r.left
}

/// What the tabs show, read from the scenario and the editor's choices.
#[derive(Clone, Debug)]
pub(super) struct Shown<'a> {
    pub captions: &'a [String; 7],
    pub brush: usize,
    /// The terrain colour list's lines in view and the type chosen (the terrain's own when none
    /// was picked).
    pub colour_rows: &'a super::terrain_list::Rows<u32>,
    pub colour_at: Option<u32>,
    /// The terrain tab's captions: Terrain, Bulldozer, Terrain Type and Terrain Color
    /// (strings 0x501c, 0x501e, 0x501f and 0x503e).
    pub terrain_captions: &'a [String; 4],
    pub level: i32,
    pub elevation: scenario::elevation::Mode,
    /// The map tab's choices and words, and the panel's open list.
    pub map: (&'a super::map_page::Choice, &'a super::map_page::Words),
    pub open: super::boxes::Open,
    /// The units tab.
    pub units: super::units_page::Page<'a>,
    /// Whether the terrain tab paints with the Bulldozer.
    pub bulldozer: bool,
    pub players: &'a [PlayerRow],
    pub player: u32,
    pub player_page: Page,
    /// The diplomacy page's controls (`diplomacy_page::controls`).
    pub diplomacy: &'a [Control],
    /// The tech tree page's choice, its techs, and the chosen player's disabled ones.
    pub tech_choice: super::techs_page::Choice,
    pub techs: &'a super::techs_page::Techs,
    pub techs_off: Option<&'a std::collections::BTreeSet<i32>>,
    /// The box being typed into on the players tab, and its row for all players.
    pub typed: &'a super::player_pages::Typed,
    pub template: &'a PlayerRow,
    /// The lines of its combo boxes.
    pub player_lists: &'a super::player_pages::Lists,
    /// The Hide UI box's caption, and whether the trigger screen is hidden.
    pub hide_ui: (&'a str, bool),
    /// The triggers tab's controls (`trigger_form::controls`).
    pub triggers: &'a [Control],
    /// The story tab's controls (`story_page::controls`).
    pub story: &'a [Control],
    /// The terrain list's lines shown (`terrain_window`): the terrain and its name.
    pub terrain_rows: &'a super::terrain_list::Rows<u8>,
    /// The terrain painted with, which the list shows chosen.
    pub terrain_at: u8,
    /// The players the scenario has besides the world, and the most it can have, for the players
    /// tab's Max Players.
    pub max_players: (u32, u32),
    /// The elevation tab's two caption lines over the level slider, strings 0x4e32 and 0x4e33
    /// (`EEUIFSEElevation` 00590734's labels 0x98 and 0x99).
    pub raise_lower: &'a [String; 2],
}

/// A rectangle on the design from its corner and size.
pub(super) fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    assert!(width >= 0.0 && height >= 0.0, "a size");
    assert!(x.is_finite() && y.is_finite(), "a place");
    Rectangle { left: x, top: y, right: x + width, bottom: y + height }
}

pub(super) fn button(r: Rectangle, text: &str, action: Action, on: bool) -> Control {
    assert!(r.right > r.left && r.bottom > r.top, "a button with area");
    assert!(text.len() < 1024, "a caption");
    Control {
        rect: r,
        text: text.to_owned(),
        action: Some(action),
        on,
        swatch: None,
        slider: None,
        widget: Widget::Button,
        side: Side::Middle,
    }
}

pub(super) fn label(x: f32, y: f32, text: &str) -> Control {
    assert!((0.0..=DESIGN.0).contains(&x), "on the design");
    assert!((0.0..=DESIGN.1).contains(&y), "on the design");
    Control {
        rect: rect(x, y, 0.0, 18.0),
        text: text.to_owned(),
        action: None,
        on: false,
        swatch: None,
        slider: None,
        widget: Widget::Button,
        side: Side::Middle,
    }
}

/// A label at `(x, y)` of `width`, its text centred in it (`UITextLabel` `+0x11c` 1).
pub(super) fn centred((x, y, width): (f32, f32, f32), text: &str) -> Control {
    assert!(width > 0.0, "a label with a width");
    let made = Control { rect: rect(x, y, width, 18.0), ..label(x, y, text) };
    assert!(made.side == Side::Middle, "centred");
    made
}

/// Every control the editor shows on tab `tab`: the tab row, then the tab's own.
pub(super) fn controls(tab: Tab, shown: &Shown<'_>) -> Vec<Control> {
    let mut all = Vec::new();
    for (at, (each, _, _)) in TABS.iter().enumerate() {
        // The original's tab buttons (`EEUIFScenarioEditor::CreateTabGroup` 0058e79a, through
        // `FUN_00591225`): 31 square (`0082f880`), 44 apart (`0082eb08`) along y 567 (`0x440dc000`),
        // at the screen's foot, so the pages above them start at the panel's 448.
        #[allow(clippy::cast_precision_loss, reason = "seven tabs")]
        let x = at as f32 * TAB_PITCH;
        let r = rect(x, TAB_TOP, TAB_SIZE, TAB_SIZE);
        // The icon (`draw_icons`) covers the caption, which shows only without the texture.
        let caption: String = shown.captions[at].chars().take(3).collect();
        all.push(button(r, &caption, Action::Tab(*each), *each == tab));
    }
    super::civ_tool::controls(&mut all);
    super::toolbar::controls(&mut all);
    let top = PAGE_TOP;
    match tab {
        Tab::Map => {
            file_buttons(&mut all);
            super::map_page::controls(shown.map.0, shown.map.1, shown.open, &mut all);
        }
        Tab::Elevation | Tab::Terrain => brush_tab(tab, top, shown, &mut all),
        Tab::Units => super::units_page::controls(&shown.units, &mut all),
        Tab::Triggers => triggers_tab(shown, &mut all),
        Tab::Players => players_tab(shown, &mut all),
        Tab::Story => all.extend(shown.story.iter().cloned()),
    }
    assert!(all.len() >= TABS.len(), "the tab row at least");
    assert_eq!(all.iter().take(TABS.len()).filter(|c| c.on).count(), 1, "one tab chosen");
    all
}

/// The map tab's buttons for the triggers saved and loaded alone (keys in the original,
/// `toolbar::hotkey`). Export and Import are the story tab's (`story_page`).
fn file_buttons(all: &mut Vec<Control>) {
    let before = all.len();
    let files = [("Save Triggers", Action::SaveTriggers), ("Load Triggers", Action::LoadTriggers)];
    for (at, (name, action)) in files.into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "two buttons")]
        // The port's own buttons, right of the Elevation File controls (x 299 to 498) and left
        // of the preview (from x 662) **[port]**.
        let (x, y) = (520.0, PAGE_TOP + at as f32 * 26.0);
        all.push(button(rect(x, y, 130.0, 22.0), name, action, false));
    }
    all.push(label(300.0, PAGE_TOP + 104.0, "A new map replaces this one; undo brings it back."));
    assert_eq!(all.len(), before + files.len() + 1, "each button and the hint");
}

/// The elevation and terrain tabs: the brush group, the tab's own choices, undo and redo.
fn brush_tab(tab: Tab, top: f32, shown: &Shown<'_>, all: &mut Vec<Control>) {
    all.push(centred((5.0, top, 99.0), "Brush Size"));
    for (at, name) in ["Tiny", "Small", "Medium", "Large", "Huge"].iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "five brushes")]
        let y = top + 15.0 + at as f32 * 20.0;
        let r = rect(5.0, y, 99.0, 19.0);
        let mut radio = button(r, name, Action::Brush(at), at == shown.brush);
        radio.widget = Widget::RadioButton;
        all.push(radio);
    }
    if tab == Tab::Elevation {
        // `EEUIFSEElevation` 00590734's radios 0x96, 0x97 and 0xa0 (strings 0x7701 to 0x7703).
        let modes = [
            ("Paint Hills", scenario::elevation::Mode::Land),
            ("Paint Cliffs", scenario::elevation::Mode::Water),
            ("Paint Cliff Paths", scenario::elevation::Mode::Paths),
        ];
        for (at, (name, mode)) in modes.into_iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "three radios")]
            let y = top + at as f32 * 20.0;
            let pressed = shown.elevation == mode;
            let r = rect(130.0, y, 139.0, 19.0);
            let mut radio = button(r, name, Action::Elevation(mode), pressed);
            radio.widget = Widget::RadioButton;
            all.push(radio);
        }
        // Paint Cliff Paths takes no level (`EEUIEElevationTool::ProcessEvent` 00590605).
        if shown.elevation != scenario::elevation::Mode::Paths {
            level_slider(top, (shown.elevation, shown.level), shown.raise_lower, all);
        }
    } else {
        terrain_paint(shown, all);
    }
    // The original makes these two at (5, 550) and (75, 550) and never adds them to its form
    // (`CreateToolbarControls_0058e5ec`); the port's work, and stand clear of the rest.
    let x = if tab == Tab::Terrain { 112.0 } else { 480.0 };
    all.push(button(rect(x, top + 74.0, 65.0, 25.0), "UNDO", Action::Undo, false));
    all.push(button(rect(x + 68.0, top + 74.0, 65.0, 25.0), "REDO", Action::Redo, false));
    assert!(shown.brush < 5, "one of five brushes");
    assert!(all.iter().filter(|c| matches!(c.action, Some(Action::Brush(_)))).count() == 5);
}

/// The levels Paint Cliffs takes: its slider (0xa2) stands at 0 to 16, the level 10 less that
/// (`CreateAction` 0059428d), and its box shows four times it, a cliff being four hills high.
pub(super) const CLIFF_LEVELS: (i32, i32) = (-6, 10);

/// The elevation tab's level slider under its two caption lines (0x98 and 0x99, strings 0x4e32
/// and 0x4e33), with the level in a box at its foot (0x9f): upright, 0x9d of 0x40 positions for
/// Paint Hills, 40 at its top and -24 at its foot, and 0xa2 of 0x10 for Paint Cliffs.
fn level_slider(
    top: f32,
    (mode, level): (scenario::elevation::Mode, i32),
    raise_lower: &[String; 2],
    all: &mut Vec<Control>,
) {
    use scenario::elevation::{LEVEL_MAX, LEVEL_MIN, Mode};
    let cliffs = mode == Mode::Water;
    let (low, high) = if cliffs { CLIFF_LEVELS } else { (LEVEL_MIN, LEVEL_MAX) };
    assert!((low..=high).contains(&level), "a level of the slider");
    assert!(mode != Mode::Paths, "a path takes no level");
    all.push(centred((280.0, top, 59.0), &raise_lower[0]));
    all.push(centred((280.0, top + 16.0, 59.0), &raise_lower[1]));
    let track = rect(297.0, top + 32.0, 20.0, 68.0);
    let mut control = button(track, "", Action::LevelAt(level), false);
    control.slider = Some(Slider { low, high, at: level });
    all.push(control);
    let value = (if cliffs { 4 * level } else { level }).to_string();
    all.push(centred((297.0, top + 101.0, 20.0), &value));
}
const _: () = assert!(
    4 * CLIFF_LEVELS.0 == scenario::elevation::LEVEL_MIN
        && 4 * CLIFF_LEVELS.1 == scenario::elevation::LEVEL_MAX,
    "cliffs reach as high as hills"
);

/// The level under design point `at` for a slider thumb being dragged: the value at the pointer's
/// place along the level slider's track, held to the range, wherever the pointer is across it (the
/// original's slider keeps the mouse while the button is down). None without a slider.
pub(super) fn drag_level(controls: &[Control], at: (f32, f32)) -> Option<i32> {
    assert!(at.0.is_finite() && at.1.is_finite(), "a point");
    let control = controls.iter().find(|c| c.slider.is_some())?;
    let slider = control.slider?;
    let level = slider.under(at, &control.rect);
    assert!((slider.low..=slider.high).contains(&level), "inside the range");
    Some(level)
}

/// The terrain tab's own controls at the rectangles `EEUIFSETerrain` 0059b710 gives them: the
/// Terrain radio (control 200, checked at the start) at (115, 453) and the Bulldozer (0xca) five
/// pixels under its foot, each 124 by 19 (0059c31f); the Terrain Type label (0xcb) at (250, 453)
/// and the Terrain Color one (0xce) at (455, 453), 199 and 119 wide, their lists (0xcc and 0xcf)
/// five pixels under them, as wide and 84 high; and the preview bitmap (0xc9), 63 square, ten
/// pixels right of the colours and level with their middle. Checking the Bulldozer disables the
/// labels, lists and preview (`EEUIFSETRBPaintType::Check` 0059b19b): they stay, and take no
/// press.
fn terrain_paint(shown: &Shown<'_>, all: &mut Vec<Control>) {
    let words = shown.terrain_captions;
    let radios = [(453.0, false), (477.0, true)];
    for ((y, bulldozer), name) in radios.into_iter().zip(words) {
        let r = rect(115.0, y, 124.0, 19.0);
        let on = shown.bulldozer == bulldozer;
        let mut radio = button(r, name, Action::PaintType(bulldozer), on);
        radio.widget = Widget::RadioButton;
        all.push(radio);
    }
    let first = all.len();
    for (x, width, name) in [(250.0, 199.0, &words[2]), (455.0, 119.0, &words[3])] {
        let mut caption = label(x, 453.0, name);
        caption.rect = rect(x, 453.0, width, 15.0);
        all.push(caption);
    }
    let terrains = shown.terrain_rows.lines.iter().map(|(terrain, name)| {
        let on = *terrain == shown.terrain_at;
        (name.as_str(), Action::PickTerrain(*terrain), on, Swatch::Terrain(*terrain))
    });
    let scrolls = shown.terrain_rows.scrolls;
    list_box((250.0, 199.0), terrains, (Which::Terrain, scrolls), all);
    // A colour line has no name, only its type's colours (`DrawPolygons` 0059a9c4); one whose
    // colours could not be read shows its name.
    let colours = shown.colour_rows.lines.iter().map(|(kind, name)| {
        let on = shown.colour_at == Some(*kind);
        (name.as_str(), Action::PickColour(*kind), on, Swatch::Colours(*kind))
    });
    list_box((455.0, 119.0), colours, (Which::Colour, shown.colour_rows.scrolls), all);
    let mut preview = label(584.0, 483.0, "");
    preview.rect = rect(584.0, 483.0, 63.0, 63.0);
    preview.swatch = Some(Swatch::Shaded(shown.terrain_at, shown.colour_at));
    all.push(preview);
    if shown.bulldozer {
        all[first..].iter_mut().for_each(|c| c.action = None);
    }
    let radios = all.iter().filter(|c| matches!(c.action, Some(Action::PaintType(_))));
    assert_eq!(radios.filter(|c| c.on).count(), 1, "one paint type checked");
    assert!(
        !shown.bulldozer || all.iter().all(|c| !matches!(c.action, Some(Action::PickTerrain(_))))
    );
}

/// One of the terrain tab's lists: its lines in view from y 475 inside its border of 2, the list
/// at (`x`, 473), `width` by 84, with scroll buttons at its right when it has more.
fn list_box<'a>(
    (x, width): (f32, f32),
    lines: impl Iterator<Item = (&'a str, Action, bool, Swatch)>,
    (which, scrolls): (Which, bool),
    all: &mut Vec<Control>,
) {
    use super::terrain_list::{LINE, ROWS};
    let (top, bar) = (473.0, if scrolls { super::boxes::BAR } else { 0.0 });
    let before = all.len();
    for (row, (name, action, on, swatch)) in lines.enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let y = top + 2.0 + row as f32 * LINE;
        let mut line = button(rect(x + 2.0, y, width - 4.0 - bar, LINE), name, action, on);
        (line.widget, line.swatch) = (Widget::Line, Some(swatch));
        all.push(line);
    }
    assert!(all.len() - before <= ROWS as usize, "a page at most");
    if scrolls {
        for (text, y, by) in [("^", top, -1), ("v", top + 42.0, 1)] {
            let r = rect(x + width - bar, y, bar, 42.0);
            let mut made = button(r, text, Action::TerrainScroll(which, by), false);
            made.widget = Widget::Line;
            all.push(made);
        }
    }
    assert!(all.iter().all(|c| c.rect.bottom <= DESIGN.1), "on the design");
}

/// The triggers tab (`EESETriggerScreen`): its pages, list and form, laid out by
/// `trigger_form`.
fn triggers_tab(shown: &Shown<'_>, all: &mut Vec<Control>) {
    let before = all.len();
    let (caption, hidden) = shown.hide_ui;
    // The box is ticked while the screen shows (0x12, `EESEEHideUI` 0059f2b8).
    let mut hide = button(rect(625.0, 580.0, 19.0, 19.0), caption, Action::HideUi, !hidden);
    hide.widget = Widget::CheckBox;
    all.push(hide);
    if !hidden {
        all.extend(shown.triggers.iter().cloned());
        assert_eq!(all.len(), before + 1 + shown.triggers.len(), "every control");
    }
    assert!(all.iter().all(|c| c.rect.bottom <= DESIGN.1), "on the design");
}

/// The players tab (`EESEPlayerScreen`): its five pages (`player_pages`).
fn players_tab(shown: &Shown<'_>, all: &mut Vec<Control>) {
    let lists = shown.player_lists;
    super::player_pages::page_buttons((shown.player_page, lists), all);
    match shown.player_page {
        Page::Diplomacy => all.extend(shown.diplomacy.iter().cloned()),
        Page::Techs => {
            super::techs_page::player_box((shown.players, shown.player), (lists, shown.open), all);
            super::techs_page::controls(&shown.tech_choice, shown.techs, shown.techs_off, all);
            super::techs_page::open_list((shown.players, shown.player), shown.open, all);
        }
        Page::Resources | Page::Civilization | Page::Computer => {
            let choosing = super::player_pages::Choosing {
                page: shown.player_page,
                typed: shown.typed,
                lists,
                open: shown.open,
                max_players: shown.max_players,
            };
            super::player_pages::table(choosing, (shown.template, shown.players), all);
        }
    }
    assert!(shown.players.len() <= 16, "at most sixteen players");
    assert!(all.iter().all(|c| c.rect.right <= DESIGN.0), "on the design");
}

/// The action of the control under design point `at`, if any.
pub(super) fn hit(controls: &[Control], (x, y): (f32, f32)) -> Option<Action> {
    let inside = |r: &Rectangle| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    let found = controls.iter().rev().filter(|c| c.action.is_some()).find(|c| inside(&c.rect));
    assert!(x.is_finite() && y.is_finite(), "a point");
    assert!(found.is_none_or(|c| c.rect.right > c.rect.left), "a control with area");
    let action = found.and_then(|c| c.action);
    match (found.and_then(|c| c.slider.map(|s| (s, c.rect))), action) {
        (Some((slider, r)), Some(Action::LevelAt(_))) => {
            Some(Action::LevelAt(slider.under((x, y), &r)))
        }
        (Some((slider, r)), Some(Action::Trigger(Press::Slide(field, _)))) => {
            let to = slider.value_at(x, (r.left, r.right));
            Some(Action::Trigger(Press::Slide(field, to)))
        }
        (Some((slider, r)), Some(Action::Row(row, RowPress::Share(_)))) => {
            let to = slider.value_at(x, (r.left, r.right));
            Some(Action::Row(row, RowPress::Share(to)))
        }
        (Some((slider, r)), Some(Action::Diplomacy(press))) => {
            let to = slider.value_at(x, (r.left, r.right));
            Some(Action::Diplomacy(press.at(to)))
        }
        _ => action,
    }
}

/// A frame point on the design.
pub(super) fn to_design((x, y): (i32, i32), (width, height): (u32, u32)) -> (f32, f32) {
    assert!(width > 0 && height > 0, "a frame");
    #[allow(clippy::cast_precision_loss, reason = "screen sizes")]
    let point = (x as f32 * DESIGN.0 / width as f32, y as f32 * DESIGN.1 / height as f32);
    assert!(point.0.is_finite() && point.1.is_finite(), "a point");
    point
}

/// A design rectangle on the frame.
pub(super) fn to_frame(r: Rectangle, (width, height): (u32, u32)) -> Rectangle {
    #[allow(clippy::cast_precision_loss, reason = "screen sizes")]
    let (sx, sy) = (width as f32 / DESIGN.0, height as f32 / DESIGN.1);
    let scaled = Rectangle {
        left: r.left * sx,
        top: r.top * sy,
        right: r.right * sx,
        bottom: r.bottom * sy,
    };
    assert!(sx > 0.0 && sy > 0.0, "a frame");
    assert!(scaled.right >= scaled.left, "not inverted");
    scaled
}

/// What the panel draws with: the parchments and a font, any of them possibly missing.
#[derive(Debug, Default)]
pub(super) struct Look {
    /// `textures\scenpart`, under the panel.
    pub part: Option<(u32, u32, Vec<u32>)>,
    /// `textures\Scenfull_<row>_<column>`, row by row, under a full tab.
    pub full: Vec<Option<(u32, u32, Vec<u32>)>>,
    pub font: Option<Vec<u8>>,
    /// `textures\scenunit`, behind the units tab's column.
    pub unit: Option<(u32, u32, Vec<u32>)>,
    /// `textures\SE Buttons` (008ae5bc), the tab buttons' icons.
    pub icons: Option<(u32, u32, Vec<u32>)>,
    /// The status box's pictures (`status_box`): the stats', the bars' and the resources'.
    pub status: [Option<(u32, u32, Vec<u32>)>; 3],
    /// Each terrain's texture, for the terrain list's lines (`terrain_list::swatches`).
    pub swatches: Vec<Option<(u32, u32, Vec<u32>)>>,
    /// Each terrain type's colours, for the colour list's lines (`terrain_list::strips`).
    pub strips: Vec<Vec<u32>>,
}

impl Look {
    /// The parchments from `game/data/textures` under `root`, and the system's Arial.
    pub(super) fn load(root: &std::path::Path) -> Look {
        let textures = root.join("game/data/textures");
        let part = scene::picture(&textures.join("scenpart.sst"));
        let mut full = Vec::new();
        for row in 1..=3 {
            for column in 1..=4 {
                full.push(scene::picture(&textures.join(format!("scenfull_{row}_{column}.sst"))));
            }
        }
        let arial = platform::font_file("Arial", false);
        let font = crate::fonts::read(arial.as_deref().unwrap_or(crate::hud::SYSTEM_FONT));
        assert_eq!(full.len(), 12, "a 4 × 3 parchment");
        assert!(part.as_ref().is_none_or(|p| p.2.len() == (p.0 * p.1) as usize), "whole");
        let swatches = super::terrain_list::swatches(root);
        let icons = scene::picture(&textures.join("se buttons.sst"));
        let strips = super::terrain_list::strips(root);
        let unit = scene::picture(&textures.join("scenunit.sst"));
        let status = [crate::hud::STAT_ICONS, crate::hud::HEART_ICONS, crate::hud::RESOURCE_ICONS]
            .map(|name| scene::picture(&textures.join(format!("{name}.sst"))));
        Look { part, full, font, unit, icons, status, swatches, strips }
    }
}

/// Fills `r` (frame pixels) with `colour`.
fn fill(pixels: &mut [u32], (width, height): (u32, u32), r: Rectangle, colour: u32) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let clamp = |v: f32, most: u32| v.clamp(0.0, most as f32) as u32;
    let (x0, x1) = (clamp(r.left, width), clamp(r.right, width));
    let (y0, y1) = (clamp(r.top, height), clamp(r.bottom, height));
    for y in y0..y1 {
        let row = (y * width) as usize;
        pixels[row + x0 as usize..row + x1 as usize].fill(colour);
    }
    assert!(x1 <= width && y1 <= height, "inside the frame");
    assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
}

/// Draws the panel's background and `controls` over the frame.
pub(super) fn draw(
    look: &Look,
    tab: Tab,
    controls: &[Control],
    size: (u32, u32),
    pixels: &mut [u32],
) {
    let (width, height) = size;
    assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
    {
        let mut frame = Frame::new(width, height, pixels);
        let whole = to_frame(rect(0.0, 0.0, DESIGN.0, DESIGN.1), size);
        if tab.covers() {
            for (at, tile) in look.full.iter().enumerate() {
                let Some((w, h, texels)) = tile else { continue };
                #[allow(clippy::cast_precision_loss, reason = "a 4 × 3 grid")]
                let (column, row) = ((at % 4) as f32, (at / 4) as f32);
                let target = to_frame(rect(column * 256.0, row * 256.0, 256.0, 256.0), size);
                let picture = Picture { width: *w, height: *h, texels };
                #[allow(clippy::cast_precision_loss, reason = "a texture's size")]
                let source = rect(0.0, 0.0, *w as f32, *h as f32);
                view::interface::blit(&mut frame, (target, whole), picture, source, false);
            }
        }
    }
    // The full tabs show the full parchment alone; the others tile the part over the panel, and
    // the trigger screen again over its own rectangle (`EEUIFScenarioEditor::DrawBackground`
    // 0058f0d0, `EESETriggerScreen::DrawBackground` 0056ca40).
    if let Some(part) = look.part.as_ref().filter(|_| !tab.covers()) {
        let mut tops = vec![PANEL_TOP];
        tops.extend((tab.top() < PANEL_TOP).then_some(tab.top()));
        for top in tops {
            let foot = if top < PANEL_TOP { PANEL_TOP } else { DESIGN.1 };
            tile(part, (rect(0.0, top, DESIGN.0, foot - top), 256.0), size, pixels);
        }
    }
    if tab == Tab::Units {
        draw_column(look, size, pixels);
    }
    if look.part.is_none() {
        let panel = to_frame(rect(0.0, tab.top(), DESIGN.0, DESIGN.1 - tab.top()), size);
        fill(pixels, size, panel, 0x00c8_b088);
    }
    draw_controls(look, controls, size, pixels);
    draw_icons(look, controls, size, pixels);
}

/// Draws a button's tip over everything of the panel's.
pub(super) fn draw_tip(look: &Look, tip: Option<Control>, size: (u32, u32), pixels: &mut [u32]) {
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
    if let Some(tip) = tip {
        assert!(!tip.text.is_empty(), "words to show");
        draw_controls(look, &[tip], size, pixels);
    }
}

/// Draws the units tab's column, `textures\scenunit` over the map's left
/// (`EESEUnit::DrawBackground` 0058be5d, its rectangle 225 by 438 from the corner), in tiles of 255.
fn draw_column(look: &Look, size: (u32, u32), pixels: &mut [u32]) {
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
    let (width, height) = super::units_page::COLUMN;
    let column = rect(0.0, 0.0, width, height);
    match &look.unit {
        Some(unit) => tile(unit, (column, 255.0), size, pixels),
        None => fill(pixels, size, to_frame(column, size), 0x00c8_b088),
    }
    assert!(width < DESIGN.0 && height <= PANEL_TOP, "over the map only");
}

/// Draws `texture` over `area` of the design in tiles `side` square from its corner, the last ones
/// cut off (`UIForm::DrawBackground` lle 1007083b, whose third rectangle is the tile's).
fn tile(
    (w, h, texels): &(u32, u32, Vec<u32>),
    (area, side): (Rectangle, f32),
    size: (u32, u32),
    pixels: &mut [u32],
) {
    assert!(side >= 1.0, "a tile with a size");
    assert_eq!(texels.len(), (w * h) as usize, "a whole texture");
    let clip = to_frame(area, size);
    let mut frame = Frame::new(size.0, size.1, pixels);
    let mut top = area.top;
    while top < area.bottom {
        let mut left = area.left;
        while left < area.right {
            let place = Rectangle { left, top, right: left + side, bottom: top + side };
            let picture = Picture { width: *w, height: *h, texels };
            let source = rect(0.0, 0.0, side, side);
            let target = to_frame(place, size);
            view::interface::blit(&mut frame, (target, clip), picture, source, false);
            left += side;
        }
        top += side;
    }
}

/// Where each tab's icon lies in `textures\SE Buttons`, its normal one and the one it shows while
/// it is the tab chosen, in texels (the tabs' table, 008adfc0, seven entries of 0x20 bytes: the
/// pairs at `+0xc` and `+0x14`; `EEUIFSEMainButton::Check` 005915cd and `UnCheck` 00591670 swap
/// the two bitmaps).
const ICONS: [[(f32, f32); 2]; 7] = [
    [(0.0, 50.0), (32.0, 50.0)],
    [(128.0, 50.0), (160.0, 50.0)],
    [(64.0, 50.0), (96.0, 50.0)],
    [(0.0, 82.0), (32.0, 82.0)],
    [(192.0, 50.0), (224.0, 50.0)],
    [(64.0, 82.0), (96.0, 82.0)],
    [(128.0, 82.0), (160.0, 82.0)],
];
/// An icon's side in texels (`_DAT_0082f82c`).
const ICON_TEXELS: f32 = 32.0;
const _: () = assert!(ICONS.len() == TABS.len(), "an icon pair a tab");

/// Where control `control`'s icon lies in `textures\SE Buttons`, if it shows one: a tab's, a file
/// button's, a kind of unit's or a pair's stance.
fn icon(control: &Control) -> Option<Rectangle> {
    use super::{toolbar, units_page};
    let on = usize::from(control.on);
    let ((x, y), (width, height)) = match control.action? {
        Action::Tab(tab) => {
            let at = TABS.iter().position(|(each, _, _)| *each == tab)?;
            (ICONS[at][on], (ICON_TEXELS, ICON_TEXELS))
        }
        Action::Diplomacy(super::diplomacy_page::Press::Stance(..)) => {
            return Some(super::diplomacy_page::picture(control.on));
        }
        Action::UnitFilter(kind) => {
            (units_page::KIND_ICONS.get(usize::from(kind))?[on], units_page::KIND_SIZE)
        }
        Action::CivBuilder => (super::civ_tool::ICONS[on], (ICON_TEXELS, ICON_TEXELS)),
        action => {
            let each = toolbar::BUTTONS.iter().find(|b| b.action == action)?;
            (each.icon, (ICON_TEXELS, ICON_TEXELS))
        }
    };
    assert!(x + width <= 256.0 && y + height <= 256.0, "inside the texture");
    assert!(x >= 0.0 && y >= 0.0, "from the texture's corner on");
    Some(rect(x, y, width, height))
}

/// Draws the icons of the tabs (`EEUIFSEMainButton` 00591225), the file buttons and the kinds of
/// unit, and the rotation button's arrow, over their buttons.
fn draw_icons(look: &Look, controls: &[Control], size: (u32, u32), pixels: &mut [u32]) {
    let Some((w, h, texels)) = &look.icons else { return };
    if *w < 256 || *h < 256 {
        return;
    }
    let whole = to_frame(rect(0.0, 0.0, DESIGN.0, DESIGN.1), size);
    let mut frame = Frame::new(size.0, size.1, pixels);
    for control in controls {
        let target = to_frame(control.rect, size);
        let Some(source) = icon(control) else { continue };
        let picture = Picture { width: *w, height: *h, texels };
        view::interface::blit(&mut frame, (target, whole), picture, source, false);
    }
    assert_eq!(texels.len(), (w * h) as usize, "a whole texture");
}

/// Draws the rotation button's arrow for facing index `facing` over its button.
pub(super) fn draw_arrow(
    look: &Look,
    (controls, facing): (&[Control], u32),
    size: (u32, u32),
    pixels: &mut [u32],
) {
    let Some((w, h, texels)) = look.icons.as_ref().filter(|(w, h, _)| *w >= 256 && *h >= 256)
    else {
        return;
    };
    let Some(control) = controls.iter().find(|c| matches!(c.action, Some(Action::Rotate(_))))
    else {
        return;
    };
    let (source, turns) = super::units_page::rotation_icon(facing);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "in the texture")]
    let (left, side) = (source.left as usize, (source.right - source.left) as usize);
    let square: Vec<u32> =
        (0..side).flat_map(|y| texels[y * *w as usize + left..][..side].iter().copied()).collect();
    let turned = super::units_page::turned(&square, side, turns);
    let target = to_frame(control.rect, size);
    let side_texels = u32::try_from(side).expect("fifty");
    let picture = Picture { width: side_texels, height: side_texels, texels: &turned };
    let mut frame = Frame::new(size.0, size.1, pixels);
    let whole = rect(0.0, 0.0, source.right - source.left, source.bottom - source.top);
    view::interface::blit(&mut frame, (target, target), picture, whole, false);
    assert_eq!(turned.len(), side * side, "the whole arrow");
    assert_eq!(texels.len(), (w * h) as usize, "a whole texture");
}

/// Draws the terrain tab's pictures: each terrain line's texture in a square at its left edge,
/// the original's list box drawing its entry's bitmap beside the name
/// (`EESEUITerrainTypeLB::DrawPolygons` 0059acd1), each colour line's colours and the preview.
fn draw_swatches(look: &Look, controls: &[Control], size: (u32, u32), pixels: &mut [u32]) {
    let whole = to_frame(rect(0.0, 0.0, DESIGN.0, DESIGN.1), size);
    for control in controls {
        let Some(swatch) = control.swatch else { continue };
        let r = control.rect;
        let (terrain, shade) = match swatch {
            Swatch::Terrain(terrain) => (terrain, None),
            Swatch::Shaded(terrain, kind) => (terrain, kind),
            Swatch::Colours(kind) => {
                let edge = if control.on { 3.0 } else { 1.0 };
                let height = r.bottom - r.top;
                let inside = rect(
                    r.left + edge,
                    r.top + edge,
                    r.right - r.left - 2.0 * edge,
                    height - 2.0 * edge,
                );
                draw_strip(look, kind, to_frame(inside, size), size, pixels);
                continue;
            }
        };
        let Some(Some((w, h, texels))) = look.swatches.get(usize::from(terrain)) else { continue };
        let square =
            rect(r.left + 1.0, r.top + 1.0, r.bottom - r.top - 2.0, r.bottom - r.top - 2.0);
        #[allow(clippy::cast_precision_loss, reason = "a texture's size")]
        let source = rect(0.0, 0.0, *w as f32, *h as f32);
        let picture = Picture { width: *w, height: *h, texels };
        let target = to_frame(square, size);
        let mut frame = Frame::new(size.0, size.1, pixels);
        view::interface::blit(&mut frame, (target, whole), picture, source, false);
        let strip = shade.and_then(|kind| look.strips.get(kind as usize)).filter(|s| !s.is_empty());
        if let Some(strip) = strip {
            shade_corners(corners(strip), target, size, pixels);
        }
    }
    assert!(controls.len() < 1 << 12, "a form's controls");
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
}

/// Draws type `kind`'s colours across `r` (frame pixels), each as wide as the line's share of
/// it in whole pixels, from the left (`EESEUITerrainColorLB::DrawPolygons` 0059a9c4).
fn draw_strip(look: &Look, kind: u32, r: Rectangle, size: (u32, u32), pixels: &mut [u32]) {
    let strip = look.strips.get(kind as usize).map_or(&[][..], Vec::as_slice);
    #[allow(clippy::cast_precision_loss, reason = "a palette's run")]
    let wide = ((r.right - r.left) / strip.len().max(1) as f32).floor().max(1.0);
    for (at, colour) in strip.iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "a palette's run")]
        let left = r.left + at as f32 * wide;
        if left >= r.right {
            break;
        }
        fill(pixels, size, Rectangle { left, right: (left + wide).min(r.right), ..r }, *colour);
    }
    assert!(strip.len() <= 256, "a run of the palette");
    assert!(wide >= 1.0, "a colour has a pixel");
}

/// The preview's corner colours, top left, top right, bottom left and bottom right, from a
/// type's colours: the first, the one a third of the way in, the one as far from the end, and
/// the last (`EEUIETerrainColorChange::ProcessEvent` 0059b350; the vertices' order is
/// `GEBitmap::ComputeRotation`'s).
pub(super) fn corners(strip: &[u32]) -> [u32; 4] {
    assert!(!strip.is_empty(), "a type has colours");
    let last = strip.len() - 1;
    let third = if strip.len() < 3 { 0 } else { (strip.len() - 2) / 3 };
    assert!(third <= last - third, "in the run's order");
    assert!(strip.len() <= 256, "a run of the palette");
    [strip[0], strip[third], strip[last - third], strip[last]]
}

/// Multiplies the pixels of `r` (frame pixels) by `corners` blended across it, as the two
/// triangles of a quad coloured at its corners are.
fn shade_corners(corners: [u32; 4], r: Rectangle, size: (u32, u32), pixels: &mut [u32]) {
    let channel = |colour: u32, shift: u32| ((colour >> shift) & 0xff) as f32 / 255.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let clamp = |v: f32, most: u32| v.clamp(0.0, most as f32) as u32;
    let (x0, x1) = (clamp(r.left, size.0), clamp(r.right, size.0));
    let (y0, y1) = (clamp(r.top, size.1), clamp(r.bottom, size.1));
    assert!(x0 <= x1 && y0 <= y1, "a rectangle");
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
    for y in y0..y1 {
        for x in x0..x1 {
            let u = (x - x0) as f32 / (x1 - x0) as f32;
            let v = (y - y0) as f32 / (y1 - y0) as f32;
            let pixel = &mut pixels[(y * size.0 + x) as usize];
            let mut shaded = *pixel & 0xff00_0000;
            for shift in [0, 8, 16] {
                let [a, b, c, d] = corners.map(|colour| channel(colour, shift));
                let share = if u + v <= 1.0 {
                    a + u * (b - a) + v * (c - a)
                } else {
                    d + (1.0 - u) * (c - d) + (1.0 - v) * (b - d)
                };
                shaded |= clamp(channel(*pixel, shift) * share * 255.0 + 0.5, 255) << shift;
            }
            *pixel = shaded;
        }
    }
}

/// The check box's square, in design units' frame pixels: the control's height less a pixel
/// each side.
fn check_square(r: Rectangle) -> Rectangle {
    let side = (r.bottom - r.top - 2.0).max(4.0);
    let found = Rectangle {
        left: r.left + 1.0,
        top: r.top + 1.0,
        right: r.left + 1.0 + side,
        bottom: r.top + 1.0 + side,
    };
    assert!(found.right > found.left && found.bottom > found.top, "a square with area");
    found
}

/// Draws one control's face: a button's raised box, a check box's square (ticked while `on`),
/// a combo box's text box with its drop button, an edit box's text box and a list line.
fn draw_face(control: &Control, size: (u32, u32), pixels: &mut [u32]) {
    let r = to_frame(control.rect, size);
    let inset = |r: Rectangle, by: f32| Rectangle {
        left: r.left + by,
        top: r.top + by,
        right: r.right - by,
        bottom: r.bottom - by,
    };
    match control.widget {
        Widget::CheckBox | Widget::CrossBox | Widget::RadioButton => {
            let square = check_square(r);
            fill(pixels, size, square, BUTTON_EDGE);
            fill(pixels, size, inset(square, 1.0), BUTTON);
            if control.widget == Widget::CrossBox {
                // Two diagonals, a pixel thick: the tri-state box's crossed state.
                let side = (square.right - square.left).floor();
                let mut step = 2.0;
                while step < side - 2.0 {
                    for (x, y) in [(step, step), (step, side - step)] {
                        let cell = Rectangle {
                            left: square.left + x,
                            top: square.top + y,
                            right: square.left + x + 1.5,
                            bottom: square.top + y + 1.5,
                        };
                        fill(pixels, size, cell, BUTTON_TEXT);
                    }
                    step += 1.0;
                }
            } else if control.on {
                let by = if control.widget == Widget::RadioButton { 4.0 } else { 3.0 };
                fill(pixels, size, inset(square, by), BUTTON_TEXT);
            }
        }
        Widget::ComboBox | Widget::EditBox | Widget::TextBox(_) => {
            fill(pixels, size, r, BUTTON_EDGE);
            let typed = control.widget != Widget::ComboBox && control.on;
            fill(pixels, size, inset(r, 1.0), if typed { BOX_TYPED } else { BOX_FACE });
            if control.widget == Widget::ComboBox {
                // The drop button: a square at the right end, as tall as the box.
                let side = r.bottom - r.top;
                let button = Rectangle { left: r.right - side, ..r };
                fill(pixels, size, inset(button, 1.0), BUTTON);
                fill(pixels, size, inset(button, side * 0.35), BUTTON_TEXT);
            }
        }
        Widget::Color(color) => {
            fill(pixels, size, r, BUTTON_EDGE);
            fill(pixels, size, inset(r, 1.0), color);
        }
        Widget::Button | Widget::Line | Widget::MarkedLine => {
            fill(pixels, size, r, BUTTON_EDGE);
            let face = if control.on { BUTTON_ON } else { BUTTON };
            let face = if control.widget == Widget::MarkedLine { LINE_MARK } else { face };
            fill(pixels, size, inset(r, 1.0), face);
        }
    }
}

/// Draws the controls, the list lines last so an open list covers what lies under it, text
/// and all.
fn draw_controls(look: &Look, controls: &[Control], size: (u32, u32), pixels: &mut [u32]) {
    let (lines, rest): (Vec<Control>, Vec<Control>) =
        controls.iter().cloned().partition(|c| c.widget.is_line());
    draw_layer(look, &rest, size, pixels);
    if !lines.is_empty() {
        draw_layer(look, &lines, size, pixels);
    }
    assert_eq!(lines.len() + rest.len(), controls.len(), "every control drawn once");
}

/// Draws the buttons' faces and every control's text.
fn draw_layer(look: &Look, controls: &[Control], size: (u32, u32), pixels: &mut [u32]) {
    for control in controls.iter().filter(|c| c.action.is_some()) {
        draw_face(control, size, pixels);
        let r = to_frame(control.rect, size);
        let inner = Rectangle {
            left: r.left + 1.0,
            top: r.top + 1.0,
            right: r.right - 1.0,
            bottom: r.bottom - 1.0,
        };
        if let Some(slider) = control.slider {
            // The thumb: a narrow bar at the value's place on the track.
            let span = (slider.high - slider.low) as f32;
            let place = (slider.at - slider.low) as f32 / span;
            let thumb = if upright(&inner) {
                let y = inner.top + (1.0 - place) * (inner.bottom - inner.top - 4.0);
                Rectangle { top: y, bottom: y + 4.0, ..inner }
            } else {
                let x = inner.left + place * (inner.right - inner.left - 4.0);
                Rectangle { left: x, right: x + 4.0, ..inner }
            };
            fill(pixels, size, thumb, BUTTON_ON);
        }
    }
    draw_swatches(look, controls, size, pixels);
    let font = look.font.as_deref().and_then(|b| view::font::Font::parse(b).ok());
    let Some(font) = font else { return };
    #[allow(clippy::cast_precision_loss, reason = "screen sizes")]
    let scale = size.1 as f32 / DESIGN.1;
    let mut scratch = crate::text_scratch::take();
    let mut frame = Frame::new(size.0, size.1, pixels);
    let drawn = |c: &Control| match c.swatch {
        Some(Swatch::Colours(kind)) => {
            look.strips.get(kind as usize).is_some_and(|s| !s.is_empty())
        }
        _ => false,
    };
    for control in controls.iter().filter(|c| !c.text.is_empty() && !drawn(c)) {
        let r = to_frame(control.rect, size);
        if let Widget::TextBox(first) = control.widget {
            draw_text_box((&font, scale), (control, first), r, (&mut frame, &mut scratch));
            continue;
        }
        let mut pixels_per_em = 12.0 * scale;
        let mut wide: f32 = font.width(control.text.chars(), pixels_per_em);
        // A terrain's name stands right of its texture (`DrawTextA` 0059b092, 16 in).
        let picture = matches!(control.swatch, Some(Swatch::Terrain(_)));
        let inset = if picture { 16.0 * scale + 3.0 } else { 3.0 };
        let (colour, x) = if control.action.is_none() && control.widget.is_line() {
            (PARCHMENT_TEXT, r.left + inset)
        } else if control.action.is_some() {
            // A caption wider than its button is drawn smaller, to fit inside.
            let side = r.bottom - r.top;
            let (room, left) = match control.widget {
                Widget::Button | Widget::Color(_) => (r.right - r.left - 4.0, 0.0),
                Widget::CheckBox | Widget::CrossBox | Widget::RadioButton => {
                    (r.right - r.left - side - 6.0, side + 4.0)
                }
                Widget::ComboBox => (r.right - r.left - side - 6.0, 3.0),
                Widget::EditBox | Widget::Line | Widget::MarkedLine | Widget::TextBox(_) => {
                    (r.right - r.left - inset - 3.0, inset)
                }
            };
            let room = room.max(1.0);
            if wide > room {
                (pixels_per_em, wide) = (pixels_per_em * room / wide, room);
            }
            match control.widget {
                Widget::Button | Widget::Color(_) => (BUTTON_TEXT, (r.left + r.right - wide) * 0.5),
                Widget::CheckBox | Widget::CrossBox | Widget::RadioButton => {
                    (PARCHMENT_TEXT, r.left + left)
                }
                Widget::ComboBox | Widget::EditBox | Widget::TextBox(_) => {
                    (PARCHMENT_TEXT, r.left + left)
                }
                Widget::Line | Widget::MarkedLine => (BUTTON_TEXT, r.left + left),
            }
        } else if r.right > r.left {
            // A label with a width keeps its text to one side of it or centred (`Side`).
            let x = match control.side {
                Side::Left => r.left,
                Side::Middle => (r.left + r.right - wide) * 0.5,
                Side::Right => r.right - wide,
            };
            (PARCHMENT_TEXT, x)
        } else {
            (PARCHMENT_TEXT, r.left)
        };
        let baseline = (r.top + r.bottom) * 0.5 + pixels_per_em * 0.35;
        // A label's text is cut at its rectangle's edge (`UIForm::DrawClippedText`).
        let cut = control.action.is_none() && !control.widget.is_line() && r.right > r.left;
        let right = if cut { r.right } else { f32::INFINITY };
        view::font::draw_text_clipped(
            &font,
            &control.text,
            (pixels_per_em, colour),
            (x, baseline, right),
            &mut frame,
            &mut scratch,
        );
    }
    assert!(scale > 0.0, "a frame");
    assert!(scratch.outline.point_count <= view::font::POINTS_MAX, "a bounded outline");
}

/// Draws a text box's lines inside `r` (frame pixels): its text wrapped to the box
/// (`story_page::wrapped`), from line `first`, or from where its last lines fill the box when
/// that comes sooner.
fn draw_text_box(
    (font, scale): (&view::font::Font<'_>, f32),
    (control, first): (&Control, u32),
    r: Rectangle,
    (frame, scratch): (&mut Frame<'_>, &mut view::font::TextScratch),
) {
    let (pixels_per_em, line) = (12.0 * scale, super::story_page::LINE * scale);
    let advances = font.advances(pixels_per_em);
    let wide = |c: char| advances.of(font.glyph(c));
    let lines = super::story_page::wrapped(&control.text, r.right - r.left - 6.0 * scale, &wide);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few rows")]
    let rows = ((r.bottom - r.top) / line) as usize;
    let first = (first as usize).min(lines.len().saturating_sub(rows));
    for (row, text) in lines.iter().skip(first).take(rows).enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let baseline = r.top + (row as f32 + 0.5) * line + pixels_per_em * 0.35;
        let at = (r.left + 3.0 * scale, baseline);
        view::font::draw_text(font, text, (pixels_per_em, PARCHMENT_TEXT), at, frame, scratch);
    }
    assert!(scale > 0.0, "a frame");
    assert!(first <= lines.len(), "a line of the text");
}

/// Draws the map preview at the panel's right: the edited map as the in-game minimap turns it
/// for `camera`, with the scenario's units as dots in their owners' colours (the world's dark
/// green).
pub(super) fn draw_preview(
    map: &rts_engine::map::Map<'_>,
    (placed, colours, terrain): (&[scene::Placed], &[[f32; 3]], &[[u8; 3]]),
    camera: &view::scene::Camera,
    size: (u32, u32),
    pixels: &mut [u32],
) -> u32 {
    let side = map.side();
    let area = to_frame(PREVIEW, size);
    let players = scene::player_palette(colours);
    let mut rgb = vec![[0u8; 3]; (side * side) as usize];
    let mut image = view::Image { width: side, height: side, pixels: &mut rgb };
    view::minimap(
        map,
        &[],
        view::Palette { terrain, players: &players, tints: &[] },
        1,
        &mut image,
    );
    for unit in placed {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let (x, y) = (unit.x.max(0.0) as u32, unit.y.max(0.0) as u32);
        if x < side && y < side {
            let colour = if unit.owner == 0 {
                [34, 70, 30]
            } else {
                players[usize::from(unit.owner) % players.len()]
            };
            rgb[(y * side + x) as usize] = colour;
        }
    }
    let turn = crate::hud::Orientation::of(camera, area, side);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on screen")]
    let (x0, y0, x1, y1) = (
        area.left as u32,
        area.top as u32,
        (area.right as u32).min(size.0),
        (area.bottom as u32).min(size.1),
    );
    let mut written = 0;
    for py in y0..y1 {
        for px in x0..x1 {
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let Some((wx, wy)) = turn.point((px as f32 + 0.5, py as f32 + 0.5)) else { continue };
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "on the map"
            )]
            let [r, g, b] = rgb[(wy as u32 * side + wx as u32) as usize];
            pixels[(py * size.0 + px) as usize] =
                u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
            written += 1;
        }
    }
    assert!(written <= (x1 - x0.min(x1)) * (y1 - y0.min(y1)), "inside the preview");
    assert_eq!(rgb.len(), (side * side) as usize, "a pixel a tile");
    written
}

#[cfg(test)]
mod tests {
    use super::{Action, Control, Slider, hit, level_slider};
    use scenario::elevation::Mode;

    /// The elevation tab's level slider (`EEUIFSEElevation` 00590734, control 0x9d: 0 to 0x40
    /// with the level the position less 0x18) puts its thumb where it is pressed: the track's
    /// foot is level -24, its top 40, the middle 8 (position 0x20 less 0x18), and the
    /// press chooses `LevelAt` with that level.
    #[test]
    fn the_level_slider_takes_the_level_under_the_press() {
        let mut all: Vec<Control> = Vec::new();
        level_slider(
            448.0,
            (Mode::Land, 0),
            &["Raise/Lower".to_owned(), "Terrain".to_owned()],
            &mut all,
        );
        let track = all.iter().find(|c| c.slider.is_some()).expect("a slider").rect;
        let at = |y: f32| hit(&all, (track.left + 2.0, y));
        assert_eq!(at(track.bottom - 0.5), Some(Action::LevelAt(-24)));
        assert_eq!(at(track.top), Some(Action::LevelAt(40)));
        assert_eq!(at((track.top + track.bottom) * 0.5), Some(Action::LevelAt(8)));
        let slider = all.iter().find_map(|c| c.slider).expect("a slider");
        assert_eq!(slider, Slider { low: -24, high: 40, at: 0 });
        assert_eq!(all.last().map(|c| c.text.as_str()), Some("0"), "the value box");
        let captions: Vec<&str> =
            all.iter().filter(|c| c.action.is_none()).map(|c| c.text.as_str()).collect();
        assert_eq!(&captions[..2], ["Raise/Lower", "Terrain"], "strings 0x4e32 and 0x4e33");
        // Paint Cliffs' slider has a quarter of the positions, and its box the hills' scale.
        let mut all: Vec<Control> = Vec::new();
        level_slider(448.0, (Mode::Water, 3), &["a".to_owned(), "b".to_owned()], &mut all);
        assert_eq!(hit(&all, (track.left + 2.0, track.top)), Some(Action::LevelAt(10)));
        assert_eq!(all.last().map(|c| c.text.as_str()), Some("12"));
    }

    /// While the thumb is dragged, the level follows the pointer's y along the track whatever its
    /// x, held to the range at either end, and a tab without the slider has nothing to drag.
    #[test]
    fn dragging_the_level_slider_follows_the_pointer() {
        let mut all: Vec<Control> = Vec::new();
        assert_eq!(super::drag_level(&all, (300.0, 0.0)), None, "no slider, no drag");
        level_slider(448.0, (Mode::Land, 0), &["a".to_owned(), "b".to_owned()], &mut all);
        let track = all.iter().find(|c| c.slider.is_some()).expect("a slider").rect;
        assert_eq!(super::drag_level(&all, (0.0, track.bottom + 50.0)), Some(-24), "held low");
        assert_eq!(super::drag_level(&all, (900.0, track.top - 50.0)), Some(40), "held high");
        let middle = (track.top + track.bottom) * 0.5;
        assert_eq!(super::drag_level(&all, (20.0, middle)), Some(8), "any x");
    }
}

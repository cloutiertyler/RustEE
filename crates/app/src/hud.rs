//! The in-game form's backgrounds (`notes/interface.md` 3), built from the user's `dbuiforms`
//! and `dbuiback` and drawn over the live view: the top bar, the unit information panel, the
//! resource bar and the rest, each a texture region at its layout's rectangle.
//!
//! Bitmap backgrounds (type 0) and stretched tiled ones (type 5) are drawn. Backgrounds the game
//! draws itself (type 101, such as the minimap's), the other engine types, and the controls on
//! top come later. Lower draw priorities are drawn first **[guess: the order is not read]**.

use crate::icon_bar;
use db::generated::{dbuiback, dbuiforms};
use view::interface::{Canvas, Frame, Picture, Primitive};
use view::layout::{Edge, Kind, Layout, Rectangle};

/// The in-game form (`dbuiforms` "Scott Main Game Form").
pub const IN_GAME_FORM: i32 = 11;

/// The game-drawn backgrounds framing the minimap in the in-game form (`dbuiback` ids): its left,
/// top, right and bottom bars. The minimap fills the space between their inner edges.
const MINIMAP_FRAME: [i32; 4] = [101, 143, 144, 145];

/// What a text control shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    /// A stockpile slot: food 2, wood 3, stone 4, gold 5, iron 6.
    Stockpile(usize),
    /// The player's units that can move.
    Population,
    /// A wonder countdown, by its place in the list (`game::victory::Countdown`).
    Countdown(usize),
}

/// The resource bar's text controls in the in-game form (`dbuicontrols` ids, "SRMResource ..."
/// and "SRMPopulation").
const RESOURCE_LABELS: [(i32, Field); 6] = [
    (242, Field::Stockpile(2)),
    (241, Field::Stockpile(3)),
    (239, Field::Stockpile(4)),
    (240, Field::Stockpile(5)),
    (243, Field::Stockpile(6)),
    (263, Field::Population),
];

/// The wonder countdowns' labels ("SRMCountdown Clock 01*" to 05, form indexes 14 to 18), which
/// the in-game form's update fills and shows (`FUN_0064fd4e`); clocks 06 and 07 it never shows.
const COUNTDOWN_LABELS: [(i32, Field); game::victory::COUNTDOWNS_SHOWN] = [
    (253, Field::Countdown(0)),
    (254, Field::Countdown(1)),
    (255, Field::Countdown(2)),
    (256, Field::Countdown(3)),
    (257, Field::Countdown(4)),
];

/// A countdown's text (`Language.dll` 0x7a32: "Time left until %s wins a Wonder victory: %d ").
const COUNTDOWN_TEXT: u32 = 0x7a32;

/// The face used when a font's own is not found: Arial, where the system keeps it. The game
/// asks the system for its faces by name (`notes/interface.md` 4, `platform::font_file`).
#[cfg(target_os = "macos")]
pub(crate) const SYSTEM_FONT: &str = "/System/Library/Fonts/Supplemental/Arial.ttf";
#[cfg(target_os = "linux")]
pub(crate) const SYSTEM_FONT: &str =
    concat!("/usr/share/fonts/truetype/liberation/", "LiberationSans-Regular.ttf");
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) const SYSTEM_FONT: &str = "C:\\Windows\\Fonts\\arial.ttf";

/// A text control: where, in what colour and size, aligned how, showing what.
#[derive(Clone, Debug)]
struct Label {
    layout: Layout,
    colour: u32,
    /// Where its line goes (a text label, type 20: `TextPlacing`), and the record's control
    /// type, `scale_font` and border, which size its font on the screen (`crate::font_size`).
    placing: TextPlacing,
    sized: (i32, bool, i32),
    /// The label's own background, drawn behind a countdown's text.
    backing: Backing,
    pixels: f32,
    field: Field,
    /// The face's file: the font's face name from the language DLL, bold when the font is.
    face: String,
}

/// How a background fills its rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fill {
    /// The region scaled to the rectangle (type 0).
    Bitmap,
    /// The region repeated, tiles across and down (type 5).
    Tiles(f32, f32),
    /// A colour over the rectangle at an opacity, no texture: the game's generic background
    /// (`EEUIBGenericBackground::DrawBackground` 0063eaa8 fills its rectangle with the record's
    /// colour and opacity).
    Solid(u32, f32),
    /// One tile of a "full" background (type 2, `UIBFull`): a large picture split into
    /// `<name>_<row>_<column>` files, this one at `(column, row)` from 0, the whole picture's
    /// region given by the record's texture rectangle.
    FullTile(u8, u8),
    /// A capped button's texture (control type 28, `view::interface::blit_capped`): the
    /// region stretched between its texture's left and right caps.
    Capped,
}

/// The control type of the menus' capped buttons: `UIControlsTable::CreateButton` (10068776)
/// makes type 28 with the class `FUN_10079bfb` builds, which keeps the three texture regions and
/// draws its texture in three pieces (`FUN_10079d86`): a left cap, the region stretched, a right
/// cap.
const CAPPED_BUTTON: i32 = 28;

#[derive(Clone, Copy, Debug)]
struct Piece {
    shown: Shown,
    layout: Layout,
    picture: usize,
    source: Rectangle,
    fill: Fill,
    alpha: bool,
    priority: i32,
    /// The control a textured control's piece draws, by `dbuicontrols` position, and its pressed
    /// look: the record's pressed texture and region, drawn instead while the control is pressed
    /// (`UIButton::GetCurrentBitmap` 1000d10d: state 2 takes the pressed bitmap).
    control: Option<u32>,
    pressed: Option<(usize, Rectangle, bool)>,
    /// Which of the epoch's pair of textures replaces this background's (`crate::skin`): 0 the
    /// first, 1 the second; none for the backgrounds that keep their record's.
    skin: Option<u8>,
}

/// The command panel as the person sees it now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PanelNow {
    /// The panel unit the sub-panels were opened under, as the main group keeps the unit it
    /// last rebuilt for (`EEUIFMGMainGroup::Update` 00651709, `+0x14`).
    unit: Option<u32>,
    /// The command squares that hold a button, a bit per slot: a press on one is the panel's,
    /// as the original's visible buttons take the mouse.
    squares: u128,
}

/// When a background shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Always,
    /// A sub-panel's piece (the stance buttons, group 9; the formation buttons, group 8),
    /// while that group is open.
    Group(u8),
    /// The briefing's upper background, but on the Map page ([`BRIEFING_MAP_GROUP`] open).
    OffMap,
    /// The unit information panel's frame, while the panel shows a unit.
    WithSelection,
    /// The summary's full picture for a game won, or for one not won ([`RESULT_BACKGROUNDS`]).
    Result(bool),
}

/// The summary form's two full pictures, "Post Game Summary Victory Bg" and its Defeat twin, of
/// which `EEUIEPGSEOpen::ProcessEvent` (005d342a) shows the first when the person's outcome is 1
/// (won) and the second for any other.
const RESULT_BACKGROUNDS: [(i32, bool); 2] = [(0x87, true), (0x8e, false)];

/// The unit information panel's backgrounds in the in-game form, hidden at the start ("SRM Unit
/// Info ..."): the status box shows them while it shows a unit and hides them while it shows
/// none (`EEUIFMGStatusBox_cpp_006549c1`'s end). The filler under them ("SRM No-Unit-Info
/// Background", 124) it shows either way, as `EEUIFMGStatusBox::HideBackgrounds` (006557a2)
/// does when the form opens, so it keeps its record's visibility and always shows.
const UNIT_INFO: [i32; 4] = [100, 111, 112, 113];
const NO_UNIT_INFO: i32 = 124;

/// The game's own control types for the selected-units icon bar (`EEUICUnitIconBar`) and the
/// saved-group buttons (`EEUIBSavedGroup`), made by the game's factory (`UIManager` virtual).
const ICON_BAR: i32 = 1014;
const SAVED_GROUP: i32 = 1015;
/// A saved-group button's group is its form index plus 44, in a byte
/// (`EEUIBSavedGroup::MouseLButtonUp` 0063f85e: `(char)+0x7c + ','`): the buttons at form
/// indices 212 to 221 are groups 0 to 9, the digits' groups.
const GROUP_OFFSET: u32 = 44;
const _: () = assert!((212 + GROUP_OFFSET) % 256 == 0);

/// The sub-panels' control groups (`notes/command_panel.md` 1): the stance buttons and the
/// formation buttons, and their backgrounds (`dbuiback` 0x97, 0x98).
pub const STANCES: u8 = 9;
pub const FORMATIONS: u8 = 8;
const STANCE_BACKGROUND: i32 = 0x97;
const FORMATION_BACKGROUND: i32 = 0x98;

/// The sub-panel a control group is, if it is one.
fn sub_panel(group: i32) -> Option<u8> {
    let found = match group {
        9 => Some(STANCES),
        8 => Some(FORMATIONS),
        _ => None,
    };
    assert!(found.is_none_or(|g| g == STANCES || g == FORMATIONS), "a sub-panel");
    assert!(found.is_none() || (8..=9).contains(&group), "its own group");
    found
}

/// The command panel's train/research squares, by `dbuicontrols` position: slot = position − 700
/// (`notes/command_panel.md` 1).
const GRID: core::ops::Range<u32> = 700..796;
/// The Action buttons' `dbuicontrols` ids ("SRMAction Button 1..9").
const ACTION_BUTTONS: core::ops::RangeInclusive<i32> = 321..=329;

/// A button the command panel shows: its slot, its icon, and whether it is dithered (cannot be
/// afforded, or not enough power).
/// One of the status box's upgrade buttons as the game fills it (`notes/command_panel.md` 8):
/// its place among the nine, a short label for the stat in place of its icon (the icons'
/// rectangles are not read), the text beside it, and whether it is dimmed.
pub struct UpgradeButton {
    pub index: u8,
    /// The stat it improves (`game::upgrades`), which picks its icon.
    pub stat: u8,
    /// The resource it shows instead, 2 food to 6 iron (`panel::carried`).
    pub resource: Option<u8>,
    pub label: &'static str,
    pub text: String,
    pub dimmed: bool,
    /// The levels of its stat queued behind the head (`panel::queued_levels`), written on it
    /// when above 0.
    pub queued: u32,
}

pub struct GridButton<'a> {
    pub slot: u8,
    pub icon: Option<&'a (u32, u32, Vec<u32>)>,
    pub dithered: bool,
    /// The number of its tech in the producer's queue (`panel::queue_counts`), drawn on the
    /// square when not zero.
    pub count: u32,
    /// Whether it is an Action button (a command, "SRMAction Button 1..9") rather than a
    /// Train/Research button: the two kinds share the squares but not their bevel.
    pub action: bool,
    /// The control (by `dbuicontrols` position) whose bitmaps it shows as its own, with no icon
    /// and no bevel: the current stance's or formation's button.
    pub control: Option<u32>,
}

/// The epoch wonders open in, as the statistics show it (`FUN_0065165a` on the tech tree): two
/// past the starting epoch (`+0x4e8`), no later than the highest allowed (`+0x4ec`), and the
/// Bronze Age (3) when that comes out below 4.
fn wonder_epoch(start: u8, highest: u8) -> u8 {
    let epoch = start.saturating_add(2).min(highest);
    let epoch = if epoch < 4 { 3 } else { epoch };
    assert!(epoch >= 3, "never before the Bronze Age");
    assert!(epoch <= highest.max(3), "within the tree");
    epoch
}

/// The statistics labels' texts from their `headings` (`EEUIFMGGStatistics`, `sprintf` with
/// `%-18.18s  %4.4d/%-4.4d`, `%-18.18s  %4.4d` and `%-18.18s %-18.18s`): each heading cut or
/// padded to 18 characters, then the conversions made over their limit, the wonders to win,
/// and the epoch's name cut or padded to 18; numbers in at least four digits.
fn statistics_texts(
    headings: [&str; 3],
    (converted, limit): (u32, u32),
    wonders: u8,
    epoch: &str,
) -> [String; 3] {
    let texts = [
        format!("{:<18.18}  {converted:04}/{limit:04}", headings[0]),
        format!("{:<18.18}  {wonders:04}", headings[1]),
        format!("{:<18.18} {epoch:<18.18}", headings[2]),
    ];
    assert!(texts.iter().all(|t| t.chars().count() >= 18), "padded headings");
    assert!(texts[2].chars().count() == 37, "two columns of 18 and a space");
    texts
}

/// `dbworld` row `row`'s integer from the user's databases under `root`.
pub(crate) fn world_integer(root: &std::path::Path, row: u32) -> Option<u32> {
    use db::generated::dbworld::{RECORD_BYTES, Row};
    let bytes = std::fs::read(root.join("game/data/db/dbworld.dat")).ok()?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).ok()?;
    let value = table.record(row).and_then(Row::new)?.integer_value();
    assert!(row < table.count(), "a row of the table");
    assert!(bytes.len() >= RECORD_BYTES as usize, "a record at least");
    u32::try_from(value).ok()
}

/// A picture as `(width, height, texels)`: a button's icon.
pub type Icon = (u32, u32, Vec<u32>);

/// One icon of the selected-units icon bar: its class's picture, the unit's share of full
/// health, and whether the person collected it with Shift.
pub struct BarIcon<'a> {
    pub picture: Option<&'a (u32, u32, Vec<u32>)>,
    pub health: f32,
    pub collected: bool,
}

/// Draws a one-pixel outline of `place` in `colour`, inside it (the icon bar's `GELine`s).
fn outline(frame: &mut Frame<'_>, place: Rectangle, colour: u32) -> u32 {
    let edges = [
        Rectangle { bottom: place.top + 1.0, ..place },
        Rectangle { top: place.bottom - 1.0, ..place },
        Rectangle { right: place.left + 1.0, ..place },
        Rectangle { left: place.right - 1.0, ..place },
    ];
    let written: u32 = edges.into_iter().map(|e| solid(frame, e, (colour, 1.0))).sum();
    assert_eq!(colour >> 24, 0, "a colour without alpha");
    assert!(written <= 4 * frame.width.max(frame.height), "four lines");
    written
}

/// Which of its texels an icon shows. The original draws one texel fewer than the icon has each
/// way (a span of `(n - 1) / n`), from the second one at rest (`DrawButtonIconPressed_004cff8b`)
/// and from the first while its button is pressed (`DrawButtonIcon_004d016b`), so a pressed
/// button's icon moves a texel right and down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IconState {
    Rest,
    Pressed,
}

impl IconState {
    /// The first texel shown and how many, along a side of `length` texels.
    fn texels(self, length: u32) -> (u32, u32) {
        assert!(length > 0, "an icon with texels");
        let first = u32::from(self == IconState::Rest && length > 1);
        (first, (length - 1).max(1))
    }
}

/// Draws the texels `shown` of `icon` scaled (bilinear, `view::interface::sampled`) into `place`.
/// Texels whose alpha is above half replace the pixels; the rest leave them. With a GPU the
/// icon is a sprite.
fn draw_icon(
    frame: &mut Frame<'_>,
    place: Rectangle,
    icon: &(u32, u32, Vec<u32>),
    shown: IconState,
) {
    let (w, h, texels) = icon;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on screen")]
    let (x0, y0, x1, y1) = (
        place.left.max(0.0) as u32,
        place.top.max(0.0) as u32,
        (place.right.max(0.0) as u32).min(frame.width),
        (place.bottom.max(0.0) as u32).min(frame.height),
    );
    if x1 <= x0 || y1 <= y0 || *w == 0 || *h == 0 {
        return;
    }
    assert_eq!(texels.len(), (w * h) as usize, "a whole icon");
    assert!(x1 <= frame.width && y1 <= frame.height, "inside the frame");
    let ((left, across), (top, down)) = (shown.texels(*w), shown.texels(*h));
    #[allow(clippy::cast_precision_loss, reason = "a small icon on screen")]
    let mapping = view::interface::Mapping {
        target: [x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32],
        source: [left as f32, top as f32, across as f32, down as f32],
        orientation: view::interface::Orientation::default(),
    };
    let art = Picture { width: *w, height: *h, texels };
    if let Some(quads) = frame.quads() {
        record_icon(quads, icon, ([x0, y0, x1, y1], mapping));
        return;
    }
    for y in y0..y1 {
        for x in x0..x1 {
            #[allow(clippy::cast_precision_loss, reason = "on screen")]
            let texel = view::interface::sampled(art, mapping.texel(x as f32, y as f32));
            if texel >> 24 > 0x80 {
                frame.pixels[(y * frame.width + x) as usize] = texel & 0x00ff_ffff;
            }
        }
    }
    assert!(x1 <= frame.width && y1 <= frame.height, "inside the frame");
}

/// [`draw_icon`] with a GPU: the icon as a sprite with software's mapping.
fn record_icon(
    quads: &mut dyn view::interface::Quads,
    (w, h, texels): &(u32, u32, Vec<u32>),
    ([x0, y0, x1, y1], mapping): ([u32; 4], view::interface::Mapping),
) {
    use view::interface::{Mode, Primitive, Sprite};
    assert!(x1 > x0 && y1 > y0, "an icon with pixels");
    assert_eq!(texels.len() as u64, u64::from(*w) * u64::from(*h), "a whole icon");
    let picture = Picture { width: *w, height: *h, texels };
    #[allow(clippy::cast_precision_loss, reason = "on screen")]
    let [left, top, right, bottom] = [x0, y0, x1, y1].map(|edge| edge as f32);
    let corners =
        [mapping.texel(left, top), mapping.texel(right, top), mapping.texel(left, bottom)];
    let sprite = Sprite {
        pixels: [x0, y0, x1, y1],
        corners,
        mode: Mode::Above(0x80),
        mapping: Some(mapping),
    };
    quads.record(Primitive::Sprite(picture, sprite));
}

/// The parts of a diplomacy row: name, stance, allied box, civilization, five tribute buttons,
/// and the custom chat box.
const ROW_PARTS: usize = 10;
/// The person's own row on the diplomacy form: name, civilization and five stock labels.
const OWN_PARTS: usize = 7;
const OWN_LABELS: [&[u8]; OWN_PARTS] = [
    b"D Player's Name Label",
    b"D Player's Civ Label",
    b"D Player's Food Label",
    b"D Player's Wood Label",
    b"D Player's Stone Label",
    b"D Player's Gold Label",
    b"D Player's Iron Label",
];
/// The colours the diplomacy form's opening (`EEUIEDSOpen` 005c3a3a) gives a status bitmap's
/// background (its control's slot 0x5c): (0.667, 0.616, 0) for the person and for human players
/// (the floats at 00830a24, 00830a20), 0.85 grey for computers (00825aa0).
const STATUS_TINTS: [u32; 2] = [0x00aa_9d00, 0x00d9_d9d9];
/// The status bitmaps' regions of `textures\Network`, as shares of it (u from, u to; v 0 to
/// 0.1875 in all; the floats at 00830a18..00830a38): in the game, out of the game (`+0x467`),
/// and defeated (result 2). A human with `+0x464` at −1 (one who left: `EEWorld::PlayerLeft`
/// 00530bf8 sets it, and marks the player resigned) takes 0.1953 to 0.3828, ahead of the
/// out-of-game test (`EEUIEDSOpen` 005c3a3a).
const STATUS_IN: [f32; 2] = [0.0, 0.1875];
const STATUS_LEFT: [f32; 2] = [0.195_312_5, 0.382_812_5];
const STATUS_OUT: [f32; 2] = [0.390_625, 0.578_125];
const STATUS_DEFEATED: [f32; 2] = [0.585_937_5, 0.773_437_5];
const STATUS_V: f32 = 0.1875;
/// The status bitmap's region for a player (`EEUIEDSOpen` 005c3a3a): defeated (result 2) first,
/// then for a human the left flag (`+0x464` at −1, which the port keeps as `resigned`), out of
/// the game (`+0x467`), else in; a computer is in.
fn status_region(human: bool, (lost, left, out): (bool, bool, bool)) -> [f32; 2] {
    match (lost, human, left, out) {
        (true, ..) => STATUS_DEFEATED,
        (false, false, ..) => STATUS_IN,
        (false, true, true, _) => STATUS_LEFT,
        (false, true, false, true) => STATUS_OUT,
        (false, true, false, false) => STATUS_IN,
    }
}

/// The custom chat box's place among a row's parts.
const CHAT_BOX: usize = 9;

/// The resources the tribute buttons pay, in the row's order: food, wood, stone, gold, iron
/// (stockpile slots, `game::world::STOCKPILE_SLOTS`).
pub const TRIBUTE_RESOURCES: [u8; 5] = [2, 3, 4, 5, 6];

/// Control types: plain buttons and text labels carry captions; check boxes and tribute buttons
/// are filled in per player by the game.
const CAPTIONED: [i32; 3] = [1, 15, 28];
/// `UIBlinkingButton`'s control type.
const BLINKING_BUTTON: i32 = 27;
/// How a label the game fills in code lines its text up in its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
    Centre,
}

/// The colours of the Civilization Builder's lists (`EECBUIListBox::DrawAttributeLine`
/// 00665fc7, `DrawTwoTokenListLine` 00665f0a): a bonus's line and a category's heading are black
/// (`DAT_009433c0` and the list's `+0x13c`, which `CopyData` 00665e57 copies to the colour a
/// heading draws with), the price dark blue (`DAT_009433a0`: 0, 0, 0.39).
pub const BONUS_LIST_TEXT: u32 = 0x0000_0000;
const BONUS_LIST_PRICE: u32 = 0x0000_0063;
/// What a label of many lines keeps clear at its right for a scroll bar, shown or not, and the
/// pixel by its edge (`UITextLabel`'s constructor lle:1007b966).
const LABEL_BAR_ROOM: f32 = 21.0;
/// The control type of an edit box of more than one line (`UIControlsTable::CreateEditBox`).
const MULTI_LINE_EDIT: i32 = 7;
/// The blanks a bonus line starts with and the two its price ends with (`DAT_009433e8`,
/// `DAT_009433d0`).
const BONUS_INDENT: &str = "       ";
const PRICE_MARGIN: &str = "  ";
/// How far inside the list's content the builder's and the chooser's lines start
/// (`EECBUIListBox`'s text, its vtable's 00666186, adds the 2.0 at 00825784 to the left edge).
const BONUS_INSET: f32 = 2.0;
/// The single-line text labels (`UIControlsTable::CreateTextLabel` 10069c63 makes 15, 20 and
/// 24 with one line, 16, 21 and 25 with many).
const SINGLE_LINE_LABELS: [i32; 3] = [15, 20, 24];
/// How much wider than its text a label that fits its text is (`fit_rectangle_to_text`,
/// `UITextLabel::ComputeTextLabelRect` 1007bfb0, `_DAT_10096740`).
const FIT_MARGIN: f32 = 6.0;
const PER_PLAYER: [i32; 2] = [2, 31];
const _: () = assert!(CAPTIONED[0] != PER_PLAYER[0] && CAPTIONED[1] != PER_PLAYER[1], "disjoint");

/// Controls draw over every background (whose priorities run 0 to 6).
const CONTROLS_PRIORITY: i32 = 1000;

/// A control's help string: where the control is, its `dbuicontrols` position and group, and the
/// diplomacy form's row it belongs to (0 for none).
struct Help {
    layout: Layout,
    position: u32,
    group: i32,
    row: u32,
    text: String,
}

/// A form's help label, which its tool tips show in: its text's look, its background, and
/// whether it wraps (type 25) or has one line (type 24).
struct HelpLabel {
    look: Caption,
    backing: Backing,
    many_lines: bool,
}

/// A form's drawable backgrounds and their pictures.
/// A minimap tile image, the tick, player and map side it was made for, and its pixels' digest
/// ([`picture_digest`]).
type MinimapImage = ((u32, u8, u32), Vec<[u8; 3]>, u64);

/// The wonder countdowns ([`Hud::draw_countdowns`]) as read at a tick and a count of unit slots.
type Countdowns =
    ((u32, usize), ([game::victory::Countdown; game::victory::COUNTDOWNS_SHOWN], usize));

/// What a piece's texels were sampled for (its picture, places and the frame's size, as bits),
/// and the texels with how many of them are current ([`Hud::sampled`]).
type Sampled = ([u32; 15], Vec<u32>, usize);

pub struct Hud {
    form: Layout,
    exclusive: bool,
    pieces: Vec<Piece>,
    pictures: Vec<(u32, u32, Vec<u32>)>,
    /// The game's own regions (type 101 and the rest the engine leaves to the game), by id.
    regions: std::collections::BTreeMap<i32, Layout>,
    labels: Vec<Label>,
    /// Each distinct face's TrueType bytes, by file path.
    faces: std::collections::BTreeMap<String, Vec<u8>>,
    /// The language DLL, for the game's strings; each class's name string id (`dbobjects`).
    strings: Option<Vec<u8>>,
    class_names: Vec<i32>,
    /// Each tech's name text and whether it makes an object, for the squares' help strings.
    tech_texts: crate::help_text::TechTexts,
    /// The unit information panel's area (its translucent fill, background 100).
    unit_info: Option<Layout>,
    /// Each framed dialog background: its layout, its atlas, and whether it has the large
    /// corners (`dbuiback` `framed`, `large_corners`).
    frames: Vec<(Layout, usize, bool)>,
    /// The form's designed width, to scale the frames' pixel sizes, and its designed height,
    /// to scale the fonts that follow the window (`crate::font_size`).
    designed_width: f32,
    designed_height: f32,
    /// Each visible control that raises an event when pressed: its layout, the event's id
    /// (`dbuicontrolevents`, trigger 1008) and its `dbuicontrols` position.
    buttons: Vec<(Layout, i32, u32)>,
    /// Each visible control's caption from the string table, drawn centred in it.
    captions: Vec<Caption>,
    /// Each visible plain button (control type 1): its layout and its `dbuicontrols` position.
    clickable: Vec<(Layout, u32)>,
    /// The command panel's train/research squares (type 1000, `dbuicontrols` 700..795): each
    /// one's slot (16 × row + column, row 0 at the bottom) and layout.
    grid: Vec<(u8, Layout)>,
    /// The upgrade buttons ("SRMUpgrade Button N", type 1005) and their texts ("SRMUpgrade
    /// Text N"), by N less one.
    upgrade_buttons: Vec<(u8, Layout)>,
    upgrade_texts: Vec<(u8, Caption)>,
    /// How the upgrade buttons are drawn, from their records: the buttons' fill colour, its
    /// opacity and their border's thickness, and the texts' face, size and colour (Tahoma 12
    /// white, centred, in every one).
    upgrade_style: Option<UpgradeStyle>,
    /// The font, size and colour of the form's line graph (type 1016, `EEUIPGSLineGraph`): the
    /// graph's texts take its record's font (`UIGraph::SetFont`) and text colour
    /// (`SetFontColor`, `UIControlsTable::CreateGraph` 100694af).
    graph_text: Option<Caption>,
    /// The line graph's own backing, which `UIControl::DrawPolygons` fills over the plot that
    /// `UIGraph::CopyData` makes its background rectangle (`SetBgRectangle`).
    graph_back: Option<Backing>,
    /// The sub-panel group open now (`SUB_PANELS`), 0 for none: the app opens one from the Set
    /// Unit Behavior or Set Formation command.
    open_group: std::cell::Cell<u8>,
    /// The wonder countdowns as last read, with the world's tick and unit slots they were read
    /// at: they change only as the world ticks, and reading them walks every unit for each
    /// team, so a frame between ticks takes these.
    countdowns: std::cell::Cell<Option<Countdowns>>,
    /// Each bitmap piece's sampled texels as the software frame last drew it, by piece, with
    /// what they were sampled for ([`Hud::draw_over`]): the panels are the same picture on the
    /// same pixels from one frame to the next, and sampling them was most of the interface's
    /// time at 1920x1080.
    sampled: std::cell::RefCell<Vec<Sampled>>,
    /// A blinking button (`UIBlinkingButton`) and its opacity now, by `dbuicontrols` position:
    /// the options button once the game is over ([`blink_opacity`]).
    blinking: std::cell::Cell<[Option<(u32, f32)>; BLINKING_MAX]>,
    /// The combo box whose list is open, by `dbuicontrols` position.
    open_combo: std::cell::Cell<Option<u32>>,
    /// The open combo box's list as it scrolls (`UIComboBox`'s own `UIListBox`), and its bar.
    combo_scroll: std::cell::RefCell<(view::controls::ListBox, view::scroll::Scrolling)>,
    /// The backings of the labels a form shows in code (`Hud::draw_backed_label`).
    coded_backs: std::collections::BTreeMap<u32, Backing>,
    /// Captions the game hides in code, by `dbuicontrols` position (the summary's unlisted
    /// players' names and the epochs not shown).
    hidden_captions: std::cell::RefCell<Vec<u32>>,
    /// Whether the minimap holds the left button: pressed on it and not yet let go, so the
    /// camera follows the mouse wherever it moves (`crate::minimap_mouse`).
    minimap_held: std::cell::Cell<bool>,
    /// Whether a flare is being aimed (the mouse mode 0x16): the minimap then takes its left
    /// button for the flare (`crate::minimap_mouse::flare_step`).
    pub flaring: std::cell::Cell<bool>,
    /// Whether an interface mode is under way (a placement, a power or a flare being aimed),
    /// which shows the Cancel UI Mode button ([`CANCEL_MODE`]).
    pub moded: std::cell::Cell<bool>,
    /// What is left of the panel airport's three command timers
    /// (`game::world::World::rally_timer_left`), 0 for none, which hides its button.
    pub rally_left: std::cell::Cell<[u32; game::rally_timers::TIMERS]>,
    /// The person won the game the summary is of, which picks its picture.
    pub won: std::cell::Cell<bool>,
    /// The command panel as the person sees it now (`follow_panel_unit`, `show_squares`).
    panel_now: std::cell::Cell<PanelNow>,
    /// The minimap's tile image for the tick, player and map side it was made for: the
    /// simulation changes it only when it ticks, so frames between ticks reuse it.
    minimap: std::cell::RefCell<MinimapImage>,
    /// The map's tints a grid point (`crate::scene::tints`), which the minimap's terrain takes
    /// as the original's takes the world's colour table (`view::terrain_colour`); empty for none.
    minimap_tints: std::cell::RefCell<Vec<[u8; 3]>>,
    /// The minimap's ground texture and its 64 × 64 layer of fog and markers, kept between
    /// frames (`crate::minimap_layer`).
    minimap_layer: std::cell::RefCell<crate::minimap_layer::Layer>,
    /// The bitmap that flashes on the minimap.
    minimap_flare: crate::minimap_flare::Flare,
    /// The diamond's sides of the map the minimap last drew (`RTSMap +0x1816f8`, `+0x1816f4`),
    /// which its placement and the mouse's take; `(0, 0)` before any.
    minimap_dimensions: std::cell::Cell<(u32, u32)>,
    /// The sub-panel group of each clickable control and button event that has one.
    control_groups: std::collections::BTreeMap<u32, u8>,
    /// The part of the first list's scroll bar the left button holds, to draw it pressed.
    list_held: std::cell::Cell<Option<(Option<u32>, view::scroll::Part)>>,
    /// The tab group (1 to 7) of each of the form's controls in one, and the tab shown
    /// (`None` shows them all; `crate::widgets::Widgets::show_tab`).
    tab_groups: std::collections::BTreeMap<u32, i32>,
    tab: std::cell::Cell<Option<i32>>,
    event_groups: std::collections::BTreeMap<i32, u8>,
    /// Each plain button's look: its background colour and opacity and its border's thickness
    /// (`dbuicontrols` `background_*`, `border_thickness_pixels`).
    button_looks: Vec<(Layout, u32, u32, f32, u32)>,
    /// The control the left button went down on, by `dbuicontrols` position, and whether the
    /// mouse is over it now (it shows pressed only then).
    press: std::cell::Cell<Option<(u32, bool)>>,
    /// The button Return went down on, by position, until it comes up
    /// (`UIButton::UpdateKeyboard` 100655d0), and the one it came up on, for `clicked`.
    keyed: std::cell::Cell<Option<u32>>,
    key_released: std::cell::Cell<Option<u32>>,
    /// The sounds the presses on the form's controls have made since the owner last took them
    /// (`crate::interface_sounds`): a button's sound plays as the left button goes down on it.
    press_sounds: std::cell::RefCell<Vec<String>>,
    /// The form's check boxes, radio buttons, text boxes and lists (`crate::widgets`).
    pub widgets: crate::widgets::Widgets,
    /// Each control's help string, shown while the mouse rests on it, the highest group's first;
    /// the label they show in, and whether the form uses them and after how many milliseconds
    /// (`dbuiforms` `use_tool_tips`, `help_delay_milliseconds`).
    tooltips: Vec<Help>,
    help: Option<HelpLabel>,
    use_tool_tips: bool,
    help_delay: u32,
    /// The diplomacy form's rows with a player, a bit each (bit 0 for the other controls).
    rows_shown: std::cell::Cell<u32>,
    /// Multi-line text labels (control type 16), which the game fills: the briefing's text.
    text_areas: Vec<(Layout, Caption)>,
    /// List boxes (control type 22), which the game fills: the scenario file list.
    lists: Vec<Layout>,
    /// The first list's and the first text area's own backing (their records' background
    /// colour, opacity and border), drawn under their text.
    list_backing: Option<Backing>,
    text_backing: Option<Backing>,
    /// A picture laid under the form ([`Hud::draw_over`]) goes over the backgrounds up to this
    /// draw priority: the briefing's map is a background of priority 2 ([`MAP_PRIORITY`]), any
    /// other covers them all.
    underlay_priority: i32,
    /// The list boxes on a tab (type 9 in a control group above 0), by `dbuicontrols`
    /// position: the settings screen's rendering systems and resolutions.
    tab_lists: Vec<(u32, Layout)>,
    /// The backgrounds of the Civilization Builder's and the chooser's lists, by position.
    bonus_backs: Vec<(u32, Backing)>,
    /// The diplomacy form's player rows, by row number (2 to 16): the name label, the
    /// relationship label and the allied check box, as far as found.
    player_rows: std::collections::BTreeMap<u32, [Option<Layout>; ROW_PARTS]>,
    /// Each row part's text look from its own record (`text_style`), by row number and part.
    row_styles: std::collections::BTreeMap<(u32, usize), Caption>,
    /// The backings of those rows' texts, and of the person's own labels as row 1.
    label_backings: std::collections::BTreeMap<(u32, usize), Backing>,
    /// The words for peace and war (`Language.dll` 0x7349, 0x734a), as
    /// `EEMSetDiplomaticStance::Execute` announces a stance.
    stance_words: [String; 2],
    /// The diplomacy form's status bitmaps' places, by row (1 the person's own).
    status_bitmaps: std::collections::BTreeMap<u32, Layout>,
    /// `textures\Network`, which the status bitmaps show cells of, and the opacity of the colour
    /// behind each (the record's background's): the yellow or the grey (`STATUS_TINTS`).
    status_picture: Option<(usize, f32)>,
    /// The main game form's player lag bitmaps ("SRMPlayerLag Bitmap 01" to "08", hidden in the
    /// data), by number: place, picture, its region and whether it blends by alpha
    /// (`crate::form_update::lag_icons`).
    lag_bitmaps: std::collections::BTreeMap<u32, (Layout, usize, Rectangle, bool)>,
    /// The person's own row ("D Player's Name Label", "D Player's Civ Label" and the five
    /// stock labels "D Player's Food Label" to "Iron"), each with its look.
    own_row: [Option<(Layout, Caption)>; OWN_PARTS],
    /// The sound a pressed button plays (`dbuicontrols` `sound_file`, a base name), by its event
    /// and by its control position.
    event_sounds: std::collections::BTreeMap<i32, String>,
    control_sounds: std::collections::BTreeMap<u32, String>,
    /// The in-game form's notice label with "GAME PAUSED" as its text, drawn flush right while
    /// the game is paused (`NOTICE_LABEL`); none on other forms or without the strings.
    paused: Option<Caption>,
    /// The in-game form's game clock label (`CLOCK_LABEL`), its text set as it is drawn, and
    /// the word the frame rate follows (`crate::clock`).
    clock: Option<(Caption, String)>,
    /// The form's labels (types 15 and 20) by position, which the game may fill in code (the
    /// Civilization Builder's name and points), each in its record's font and colour.
    coded: std::collections::BTreeMap<u32, Caption>,
    /// The form's combo boxes (types 3, 4 and the file one, 32) by `dbuicontrols` position: each
    /// one's text look in its own font, its border and whether its row follows the font
    /// (`scale_font`).
    combos: std::collections::BTreeMap<u32, (Caption, u32, bool)>,
    /// Each combo's backing and its list's selected line colour (`selected_list_box_*`).
    combo_looks: std::collections::BTreeMap<u32, (Backing, u32)>,
    /// What the in-game form draws that the game sets in code (`Art`).
    art: Art,
}

/// The in-game form's art and the controls the game fills in code rather than from records.
#[derive(Default)]
struct Art {
    /// How a square's queue count is written, from the squares' records (Tahoma 12 bold with a
    /// shadow, white, flush left, in every one).
    square_style: Option<UpgradeStyle>,
    /// The in-game form's art (`crate::skin`): the pair of pictures each graphic names, and the
    /// person's player's interface graphic now (`+0x4f4`), which `FUN_0064df36` reads. A game
    /// always has one, from its first epoch's event on; before a game runs the form's records
    /// name the art.
    graphic_skins: std::collections::BTreeMap<i32, [usize; 2]>,
    graphic: std::cell::Cell<i32>,
    /// The status box's stat icons (`textures\unit improvements_01`, loaded by
    /// `EEUIFMGStatusBox` at 00655b.. and cut into its bitmaps there).
    stat_icons: Option<usize>,
    /// The resources a unit carries (`textures\unit upgrades_03`).
    resource_icons: Option<usize>,
    /// The status box's own controls (`SRMSB: ...`): the civilization's name (330), the unit's
    /// name (272) and the hit points (269, "Left Status") as captions without text, the
    /// portrait's place (271), the heart's picture, and each class's button (`dbobjects`
    /// `button`), whose icon is the portrait.
    status: [Option<Caption>; 5],
    /// The scenario messages' box ("SRMDialogMessage", a scrolling label, control type 26): its
    /// caption (place, font, colour), border thickness, background colour and opacity; and its
    /// portrait's place ("SRMDialog Portrait").
    dialog: Option<(Caption, u32, u32, f32)>,
    dialog_portrait: Option<Layout>,
    /// The chat lines ("SRMChat Line 2" to "7", control type 1010, `EEUICChatLine`), top
    /// first, and their look from the first: the font, the text's colour, and the backing's
    /// colour and opacity (black at 0.45).
    chat_lines: Vec<(i32, Layout)>,
    chat_style: Option<(Caption, u32, f32)>,
    /// The bold file of the chat's face, for the speakers' names, found once as the style is
    /// (`bold_face`: on Windows a look through the system's font table).
    chat_bold: String,
    /// The bold file of the summary's face, for the bars' values (font 36, Tahoma 12 bold).
    summary_bold: String,
    portrait: Option<Layout>,
    heart: Option<usize>,
    class_buttons: Vec<i32>,
    /// The selected-units icon bar ("SRMUnit Icon Bar", type 1014): its layout and its frame,
    /// the record's normal texture region (picture, region, alpha), which `EEUICUnitIconBar`
    /// makes into a bitmap an icon in size (`+0x134`) and draws over each icon, never across
    /// the bar.
    icon_bar: Option<(Layout, usize, Rectangle, bool)>,
    /// The command squares' bevels, drawn over each button's icon (`EEUIFMGStatusButton::
    /// DrawPolygons` 00657ab9 draws the icon, then `UIButton::DrawPolygons` the record's
    /// texture): the Train/Research buttons' (`MGBevels` (0,0)-(40,40)) and the Action buttons'
    /// (`act_borderup`), each as (picture, region, alpha).
    square_bevel: Option<(usize, Rectangle, bool)>,
    action_bevel: Option<(usize, Rectangle, bool)>,
    /// Their pressed bitmaps, the records' pressed textures (`act_borderdown`; the bevel's
    /// square mirrored, (40,40)-(0,0)), which `UIButton::GetCurrentBitmap` (1000d10d) gives
    /// while the button is pressed (state 2).
    square_bevel_pressed: Option<(usize, Rectangle, bool, view::interface::Orientation)>,
    action_bevel_pressed: Option<(usize, Rectangle, bool, view::interface::Orientation)>,
    /// The command square a left or right press went down on and whether the mouse is over it
    /// now: it shows pressed while it is (`UIButton::ButtonDown`, from `MouseLButtonDown`
    /// 100652f9 and `EEUIFMGStatusButton::MouseRButtonDown` 0065804c, with the mouse captured;
    /// `UIButton::MouseMove` 1006537e).
    grid_press: std::cell::Cell<Option<(u8, bool)>>,
    /// The command squares that are down, a bit each: by the mouse or by their key
    /// (`UIButton`'s state 2 at `+0xc8`).
    grid_down: std::cell::Cell<u128>,
    /// The same for the upgrade buttons, by their index.
    upgrade_press: std::cell::Cell<Option<(u8, bool)>>,
    /// The saved-group buttons ("SRMControl Group Button01" to "10", type 1015): each one's
    /// group (`GROUP_OFFSET`) and `dbuicontrols` position, in table order.
    group_buttons: Vec<(u8, u32)>,
    /// The statistics group's three labels (`STATISTICS_LABELS`), each with its heading as its
    /// text, and the conversions' limit (`CONVERSIONS_ROW`).
    statistics: Vec<Caption>,
    conversions_max: u32,
    /// The labels' backing: the record's background colour at its opacity (black at 0.45).
    statistics_backing: (u32, f32),
    /// The status bar a left or right press went down on (0 the left, 1 the middle) and
    /// whether the mouse is over it now: its picture shows one pixel down and right while it
    /// is (`EEUIFMGStatusBar::MouseMove` 00653008, `OffsetPressedPicture_00653151`).
    status_press: std::cell::Cell<Option<(usize, bool)>>,
    /// The message box's gold frame atlas and its texts' face (`dbuifonts` 28, Tahoma), which
    /// `EEUIFError` builds in code (`crate::message_box`).
    message_atlas: Option<usize>,
    /// `textures\Dither`, laid over a square the player cannot use.
    dither: Option<usize>,
    message_face: String,
    /// The face of the names over units (`crate::unit_names`): the language DLL's string 4,
    /// Tahoma, which `gFontTahoma9`, `12` and `16` take (0053799e).
    unit_name_face: String,
}

/// How the status box's upgrade buttons and their texts are drawn, from their records.
#[derive(Clone, Debug, Default)]
struct UpgradeStyle {
    /// The buttons' background colour and opacity, and their border's thickness.
    fill: u32,
    opacity: f32,
    border: u32,
    /// The texts' face, size and colour.
    face: String,
    pixels: f32,
    colour: u32,
    /// Whether the font draws a shadow (`dbuifonts` `shadow`): black, one pixel down and right.
    shadow: bool,
}

/// The post-game summary's line graph's control type (`EEUIPGSLineGraph`, made by
/// `UIControlsTable::CreateGraph` 100694af as a `UILineGraph`).
const LINE_GRAPH: i32 = 1016;

/// A control's caption: where, its text, colour, size and face.
#[derive(Clone, Debug)]
struct Caption {
    /// The control it captions, by `dbuicontrols` position.
    control: u32,
    layout: Layout,
    text: String,
    colour: u32,
    pixels: f32,
    face: String,
    /// The colour while pressed or focused.
    focused: u32,
    /// How its size follows the screen (`crate::font_size`).
    scaling: crate::font_size::Scaling,
    /// A text label's (types 15, 20, 24) record alignment, border and `fit_rectangle_to_text`,
    /// which place its one line (`TextPlacing`); `None` centres the text, as on a button.
    placing: Option<TextPlacing>,
    /// Its font draws a shadow (`dbuifonts` `shadow`, style bit 0x10): `shadowed_text`.
    shadow: bool,
}

/// A font's line height at `pixels` per em (`tmHeight`, section 4.2 of `notes/interface.md`).
pub(crate) fn line_height(font: &view::font::Font<'_>, pixels: f32) -> f32 {
    let (above, below) = font.line(pixels);
    let height = above + below;
    assert!(pixels > 0.0, "a positive size");
    assert!(height > 0.0, "a line has height");
    height
}

/// The baseline of one line centred down `place` in `font` at `pixels` per em: a
/// label centres its text's cell, a font's height (`tmHeight`, ascent and descent) high, on its
/// middle (`UITextLabel::CopyData` 1007c1af), and Windows draws the cell's top at that point, so
/// the baseline is the ascent below it **[sure for the centring]**.
pub(crate) fn centred_baseline(font: &view::font::Font<'_>, pixels: f32, place: Rectangle) -> f32 {
    let (above, below) = font.line(pixels);
    let baseline = (place.top + place.bottom) * 0.5 - (above + below) * 0.5 + above;
    assert!(below >= 0.0, "a descent below the baseline");
    assert!(baseline.is_finite(), "a place");
    baseline
}

/// Draws `text` as `view::font::draw_text` does, first with the font's shadow when `shadow`:
/// the display's text draw (DX7HRDisplay `Draw` 100033c0) writes the text once more one pixel
/// right and down beforehand, white under a text whose channels sum to 0.1 or less, black
/// under any other **[sure]**. Returns the width advanced.
pub(crate) fn shadowed_text(
    font: &view::font::Font<'_>,
    text: &str,
    look: (f32, u32, bool),
    at: (f32, f32),
    frame: &mut Frame<'_>,
    scratch: &mut view::font::TextScratch,
) -> f32 {
    let wide = shadowed_text_clipped(font, text, look, (at.0, at.1, f32::INFINITY), frame, scratch);
    assert!(wide >= 0.0, "text advances rightward");
    assert!(at.0.is_finite() && at.1.is_finite(), "a place");
    wide
}

/// As [`shadowed_text`], with nothing drawn at or right of the pixel column `right`, the shadow
/// clipped at the same column (`view::font::draw_text_clipped`).
pub(crate) fn shadowed_text_clipped(
    font: &view::font::Font<'_>,
    text: &str,
    (size, colour, shadow): (f32, u32, bool),
    (x, y, right): (f32, f32, f32),
    frame: &mut Frame<'_>,
    scratch: &mut view::font::TextScratch,
) -> f32 {
    if shadow {
        let sum = (colour >> 16 & 0xff) + (colour >> 8 & 0xff) + (colour & 0xff);
        // 0.1 of a channel's 255 is 25.5, so a sum of 25 or less is dark.
        let under = if sum <= 25 { 0x00ff_ffff } else { 0 };
        let place = (x + 1.0, y + 1.0, right);
        view::font::draw_text_clipped(font, text, (size, under), place, frame, scratch);
    }
    let wide =
        view::font::draw_text_clipped(font, text, (size, colour), (x, y, right), frame, scratch);
    assert!(wide >= 0.0, "text advances rightward");
    assert_eq!(colour >> 24, 0, "a colour without alpha");
    wide
}

/// A multi-line label's text laid out ([`Hud::text_layout`]): the label's rectangle and the
/// part its lines go in, its scroll bar when they overflow, the wrapped lines, how many show,
/// their height, the font's size and the record's placing.
struct TextLayout {
    place: Rectangle,
    inside: Rectangle,
    bar: Option<view::scroll::Bar>,
    lines: Vec<String>,
    shown: u32,
    count: u32,
    line: f32,
    size: f32,
    placing: TextPlacing,
}

/// Where a single-line text label puts its line (`UITextLabel` 1007b966 and `CopyData`
/// 1007c1af) **[sure]**: within its text rectangle, the control's less its border and one more
/// pixel on each side; across by the record's `text_alignment` (0 from the left, 1 centred,
/// anything else against the right), three pixels further in at the left or the right when the
/// record fits the rectangle to the text (`+0x120`, half of 6); down, centred.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TextPlacing {
    alignment: i32,
    border: f32,
    fit: bool,
}

impl TextPlacing {
    /// The left end of a line `wide` pixels across in a label at `place`.
    fn left(self, place: Rectangle, wide: f32) -> f32 {
        assert!(self.border >= 0.0, "a border");
        let inner = (place.left + self.border + 1.0, place.right - self.border - 1.0);
        let left = match (self.alignment, self.fit) {
            (0, false) => inner.0,
            (1, false) => inner.0 + (inner.1 - inner.0) * 0.5 - wide * 0.5,
            (_, false) => inner.1 - wide,
            (0, true) => inner.0 + FIT_MARGIN * 0.5,
            (1, true) => self.fitted(place, wide, 0.0).left + FIT_MARGIN * 0.5,
            (_, true) => {
                let box_ = self.fitted(place, wide, 0.0);
                box_.right - self.border - 1.0 - wide - FIT_MARGIN * 0.5
            }
        };
        assert!(left.is_finite(), "a place");
        left
    }

    /// The rectangle a label at `place` that fits its text takes for a line `wide` pixels across
    /// and `tall` high (`UITextLabel::ComputeTextLabelRect` 1007bfb0, before the text is placed
    /// in it): the text's, by its alignment, 6 pixels more to its right, centred down the label.
    fn fitted(self, place: Rectangle, wide: f32, tall: f32) -> Rectangle {
        assert!(self.fit, "a label that fits its text");
        let left = match self.alignment {
            1 => (place.left + place.right - wide) * 0.5,
            2 => place.right - wide,
            _ => place.left,
        };
        let top = (place.top + place.bottom - tall) * 0.5;
        let made = Rectangle { left, top, right: left + wide + FIT_MARGIN, bottom: top + tall };
        assert!(made.right >= made.left && made.bottom >= made.top, "a box");
        made
    }
}

/// A frame's input after the panels have taken theirs: the events for the world, a map point
/// the minimap was clicked or dragged to, a map point it was right-clicked at (an order for the
/// selection, `crate::minimap_mouse`), and the event of a button pressed.
#[derive(Debug, Default)]
pub struct Routed {
    pub world: Vec<platform::Event>,
    pub look: Option<(f32, f32)>,
    pub order: Option<(f32, f32)>,
    /// The map point an aimed flare is sent to from the minimap.
    pub flare: Option<(f32, f32)>,
    pub pressed: Option<i32>,
    /// The event of the button the left button went down on (its sound plays as it goes down).
    pub down: Option<i32>,
}

/// "SRM Main Game Options" (`dbuicontrolevents` 26): open the in-game options form.
pub const OPTIONS: i32 = 26;
/// The in-game options form, and its buttons by `dbuicontrols` position, matched to what they
/// do by their names ("IGO Return to Game Button" and so on) **[likely: the game's handling of
/// them is not read]**.
pub const OPTIONS_FORM: i32 = 28;
pub const RETURN_TO_GAME: u32 = 2971;
pub const PAUSE: u32 = 2973;
pub const EXIT: u32 = 2981;
pub const RESIGN: u32 = 2972;
/// The controls hidden in the data that the game shows as their form opens: the campaign
/// screen's difficulty label, form index 5 (`EEUIECSSEFormOpen` 005c100c enables its form
/// indexes 5 and 6, the label and the combo box `crate::campaign_screen` draws), and its progress
/// label, index 10, which the filler shows once a scenario is completed and the menus hide again
/// until then (`Hud::hide_captions`).
pub const SHOWN_IN_CODE: [u32; 9] = [
    crate::campaign_screen::DIFFICULTY_LABEL,
    crate::campaign_screen::PROGRESS_LABEL,
    CANCEL_MODE,
    RALLY_TIMES[0],
    RALLY_TIMES[1],
    RALLY_TIMES[2],
    CIV_ALERT,
    crate::form_update::BRIEFING_ALERT,
    COPYRIGHT_LABEL,
];
/// The main menu's two labels its open event (`EEUIEMSEOpen::ProcessEvent` 005d16d3) sees to:
/// the copyright notice along the bottom (form index 8, its record hidden and shown there) and
/// the game's version at the top left (form index 5), whose text it sets to the string at
/// `DAT_00913260`, which the executable's start makes from [`VERSION`].
const COPYRIGHT_LABEL: u32 = 3356;
pub const VERSION_LABEL: u32 = 356;
pub const VERSION: &str = "2002.09.12.v2.00";

/// "SRMTimedFighterRally", "BomberRally" and "AtomicBomberRally" (form index 208 to 210, the
/// main form's `+0x340..+0x348`): buttons over the command squares, each shown with the time
/// left on one of an airport's commands while its timer runs ([`Hud::rally_left`]).
pub const RALLY_TIMES: [u32; game::rally_timers::TIMERS] = [829, 830, 831];

/// The time left on a timed rally as its button shows it (`sprintf("%d:%2d")` of
/// `SplitGameTimeMinutesSeconds_00546433`): minutes, then seconds padded to two with a space.
/// A timer run out is a wrapped time, read unsigned, as the original's is.
pub fn rally_time(milliseconds: u32) -> String {
    let (minutes, seconds) = (milliseconds / 60_000, milliseconds % 60_000 / 1000);
    let text = format!("{minutes}:{seconds:2}");
    assert!(seconds < 60, "a minute's seconds");
    assert!(text.len() >= 4, "two digits after the colon");
    text
}

/// "SRMCiv Selector/Builder" (252, form index 5) on the top bar and "SRM Large Civ Builder
/// Alert" (3066, form index 234) by the minimap, both blinking buttons with a 500 ms half
/// period: `SetCivBuilderButtonBlinking_00667a8a` blinks them together, and the alert shows only
/// while it blinks. Their presses (`dbuicontrolevents` 24 and 211) open the Civilization
/// Builder (`crate::civ_in_game`).
pub const CIV_BUTTON: u32 = 252;
pub const CIV_ALERT: u32 = 3066;
pub const CIV_EVENTS: [i32; 2] = [24, 211];
pub const CIV_BLINK_MS: u64 = 500;
/// The presses of the top bar's briefing button and of its large alert (`dbuicontrolevents` 122
/// and 212, "SRM Game Info (Scenario Introduction)" and "SRM Large Scen Briefing Alert"):
/// `crate::briefing::open_in_game`.
pub const BRIEFING_EVENTS: [i32; 2] = [122, 212];
/// The most buttons blinking at once: the options button, and the civilization's and the
/// briefing's buttons and alerts.
pub const BLINKING_MAX: usize = 5;
/// "SRM Cancel UI Mode" (3226, form index 244, type 31): the main game form shows it exactly
/// while an interface mode is under way (`EEUIFMGMainGroup::Update` 00651709: the form's
/// `+0x5c0` non-zero and the state byte `DAT_00918ea0` clear), and its press cancels the mode
/// as Escape does (`EEUIEMGCancelUpdateState` 00649fee).
pub const CANCEL_MODE: u32 = 3226;
/// Its control type, a bitmap button (`but_cancel input`).
const CANCEL_TYPE: i32 = 31;
/// A closed combo box's row without `scale_font`, in pixels (`UIControlsTable::CreateComboBox`
/// 10068b00 adds the float 20.0 at 10096398 to the control's top; with `scale_font`, twice the
/// border and the font's line height).
pub const COMBO_ROW_PIXELS: f32 = 20.0;
/// The control the options form opens focused, drawn with its focused text colour (yellow):
/// Return to Game, form index 0 **[likely: from the original's screenshot; the focus code is not
/// read]**.
pub const OPTIONS_FOCUS: u32 = RETURN_TO_GAME;
/// The controls a form that does not tab opens focused, one a form. A form that tabs puts its
/// stop on its first control that takes it (`UIForm::SetTabbing` 1007228f), so the main menu
/// opens with Single Player, form index 0, focused with no entry here.
pub const OPENED_FOCUSED: [u32; 1] = [OPTIONS_FOCUS];
/// The in-game form's notice label ("SRMWin/Lose*", form index 13, flush right at the top right),
/// and the string it shows while the game is paused, "GAME PAUSED" (`Language.dll` 0x7796, set
/// near the end of the in-game form's update, `FUN_0064fd4e`).
pub const NOTICE_LABEL: u32 = 246;
/// The in-game form's game clock label ("SRM Game Clock", form index 108), which F11 shows
/// (`crate::clock`).
pub const CLOCK_LABEL: u32 = 797;
pub const PAUSED_STRING: u32 = 0x7796;
pub const PLAY_SAVED_GAME: u32 = 2976;
pub const SAVE_GAME: u32 = 2978;
pub const RESTART_GAME: u32 = 2974;
/// The options menu's Game Briefing button, the briefing screen ("Scenario Intro Screen") it
/// opens, and that screen's Start Game and Back buttons.
pub const GAME_BRIEFING: u32 = 2979;
pub const BRIEFING_FORM: i32 = 19;
/// The briefing's backgrounds (`dbuiback`): the half-black "SI screen Upper Background", which
/// the Map button hides (`EEUIESIEMap::ProcessEvent` 005d7129), and the "Help Text Border",
/// which the opening hides for good (`EEUIESIEOpen` 005d73f9). The scenario's map is a full
/// background of priority 2 (the `UIBFull` the opening makes), over the form's own picture (1)
/// and under these (3 and up), so it shows darkened behind every page.
const BRIEFING_UPPER_BACKGROUND: i32 = 73;
const BRIEFING_HELP_BACKGROUND: i32 = 129;
const MAP_PRIORITY: i32 = 2;
/// The briefing form's open group while the Map page shows ([`Hud::open_group`]).
pub const BRIEFING_MAP_GROUP: u8 = 1;
pub const BRIEFING_START: u32 = 554;
pub const BRIEFING_BACK: u32 = 555;
/// The briefing screen's page buttons (Briefing, History, Hints) and its title label.
pub const BRIEFING_PAGES: [u32; 3] = [550, 551, 552];
/// The briefing screen's Map button ("SI Map Button", form index 0) and the page it shows, after
/// the three text pages (`EEUIESIEMap::ProcessEvent` 005d7129).
pub const BRIEFING_MAP: u32 = 449;
/// The briefing screen's Movie button ("SI Movie Button", form index 4), shown only when the
/// scenario's movie or sound opens (`EEUIESIEOpen::ProcessEvent` 005d73f9).
pub const BRIEFING_MOVIE: u32 = 553;
pub const MAP_PAGE: usize = 3;
pub const BRIEFING_TITLE: u32 = 2987;
/// What each page titles the briefing with: "Briefing", "History" and "Hints" (strings 0x1ba3,
/// 0x1ba4 and 0x1ba5, set on the title by `EEUIESIEBriefing::ProcessEvent` 005d6dd5,
/// `EEUIESIEHistory` 005d704e and `EEUIESIEHints` 005d6f7e as each shows its page).
pub const BRIEFING_PAGE_TITLES: [u32; 3] = [0x1ba3, 0x1ba4, 0x1ba5];
/// The options menu's Previous Messages button, the chat log it opens, and its Close button.
pub const PREVIOUS_MESSAGES: u32 = 2975;
/// The main menu ("Main Menu Screen") and its Exit Game button.
pub const MAIN_MENU_FORM: i32 = 12;
pub const EXIT_GAME: u32 = 354;
pub const CHAT_LOG_FORM: i32 = 29;
pub const CHAT_LOG_CLOSE: u32 = 3070;

/// "SRM Main Game Diplomacy" (23) opens the diplomacy form (27), whose OK and Cancel buttons
/// close it; "SRM Main Game Chat" (25) opens the chat form (18).
pub const DIPLOMACY: i32 = 23;
/// The panel's formation buttons, by `dbuicontrols` position: Short Line (3108) to Outward
/// Circle (3115), formation ids 0 to 7 in that order.
pub const FORMATION_BUTTONS: core::ops::RangeInclusive<u32> = 3108..=3115;
pub const DIPLOMACY_FORM: i32 = 27;
pub const DIPLOMACY_OK: u32 = 2887;
pub const DIPLOMACY_CANCEL: u32 = 2889;
pub const CHAT: i32 = 25;
pub const CHAT_FORM: i32 = 18;

/// "SRM Main Game Statistics" (`dbuicontrolevents` 22, raised by control 248, "SRM(not
/// used)", which the data hides): `EEUIEMGDisplayStatistics::ProcessEvent` (006499e0) makes the
/// statistics group current (`+0x5cc` = 1) and shows control group 2 in place of group 1, the
/// command panel's action buttons and squares (`FUN_0064e9ad`).
pub const STATISTICS: i32 = 22;
/// The statistics group's labels (`dbuicontrols` 297 to 299, the in-game form's indices 95 to 97,
/// control group 2) and the headings formatted into them (`Language.dll` 0x76ca, 0x76c9, 0x76c8:
/// the conversions, the wonders to win, the epoch wonders open in).
const STATISTICS_LABELS: [u32; 3] = [297, 298, 299];
const STATISTICS_STRINGS: [u32; 3] = [0x76ca, 0x76c9, 0x76c8];
/// The conversions' limit shown beside the count: `dbworld` row 21's integer
/// (`DAT_00917bb8 + 0x25c`).
const CONVERSIONS_ROW: u32 = 21;

/// The form a pressed event opens, if it opens one.
pub fn form_for(event: i32) -> Option<i32> {
    let form = match event {
        OPTIONS => OPTIONS_FORM,
        DIPLOMACY => DIPLOMACY_FORM,
        CHAT => CHAT_FORM,
        _ => return None,
    };
    assert!(form > 0, "a form id");
    assert_ne!(form, IN_GAME_FORM, "never the in-game form itself");
    Some(form)
}

/// "SRM Idle Citizen" (`dbuicontrolevents` 138): select an idle citizen.
pub const IDLE_CITIZEN: i32 = 138;

/// "SRM Hidden Unit Toggle" (185), "SRM Flare" (204) and "SRM Display Chat Log" (249) of
/// `dbuicontrolevents`.
pub const HIDDEN_UNITS: i32 = 185;
pub const FLARE: i32 = 204;
pub const DISPLAY_CHAT_LOG: i32 = 249;

/// The hot key whose handler a main game form's button shares: the button at the bottom right
/// that shows hidden units has F5's (`EEUIEMGToggleShowHiddenUnits` 0064a102), the flare beside
/// it Alt+F's (`EEUIEMGFlareMode` 00649b51), and the envelope at the top Page Up's
/// (`EEUIECLEOpenChatLog` 005c2e1a). "SRM Idle Military" (139) is on a control the data hides.
pub fn button_key(event: i32) -> Option<crate::hotkeys::Hotkey> {
    use crate::hotkeys::Hotkey;
    assert!(event >= 0, "an event has an id");
    assert!(form_for(event).is_none() || event < IDLE_CITIZEN, "a form's button is not a key's");
    match event {
        HIDDEN_UNITS => Some(Hotkey::SeeThrough),
        FLARE => Some(Hotkey::Flare),
        DISPLAY_CHAT_LOG => Some(Hotkey::ChatLog),
        _ => None,
    }
}

/// The trigger a button press raises (`dbuicontrolevents` `trigger`).
const PRESSED: i32 = 1008;

/// What is drawn over the scene besides the selection: the in-game panels when playing, and
/// the palettes the minimap is drawn in.
pub struct Dressing<'a> {
    pub panels: Option<Hud>,
    /// The forms the in-game buttons open (options, diplomacy, chat), by `dbuiforms` id.
    pub forms: std::collections::BTreeMap<i32, Hud>,
    /// The sounds the panels' and forms' buttons and the units' animations play, loaded once.
    pub bank: crate::speaker::Bank,
    /// The units' animation sounds, by class.
    pub unit_sounds: crate::unit_sounds::UnitSounds,
    /// The effects' sounds, by record.
    pub effect_sounds: crate::effect_sounds::EffectSounds,
    /// The sound tables: records, the classes' event sounds, ambience and music.
    pub sounds: crate::game_sounds::Library,
    pub terrain: &'a [[u8; 3]],
    pub players: [[u8; 3]; game::world::PLAYER_COUNT_MAX],
    /// The command panel's buttons (`dbbuttons`), with a running world.
    pub buttons: Option<crate::panel::Buttons>,
    /// The game's mouse pointers (`crate::pointer`), with a running world.
    pub pointers: Option<crate::pointer::Pictures>,
    /// The post-game summary's control layouts (`crate::summary`), with a running world.
    pub summary: crate::summary::Layouts,
}

impl<'a> Dressing<'a> {
    /// Every sound the panels' and the forms' buttons play, by base name.
    pub fn sound_names(&self) -> impl Iterator<Item = &str> {
        assert_eq!(self.panels.is_some(), !self.forms.is_empty(), "the forms come with the panels");
        let names = self.panels.iter().chain(self.forms.values()).flat_map(Hud::sound_names);
        assert!(self.forms.len() < 64, "a few forms");
        names
    }

    /// The same; in a game from a scenario's file (`scenario`, the options' `+0x409`) with the
    /// summary as one person sees it too (`crate::summary::ALONE_FORM`).
    pub fn with_alone_summary(
        mut self,
        root: &std::path::Path,
        scenario: bool,
    ) -> Result<Dressing<'a>, String> {
        use crate::summary::{ALONE_COLUMNS, ALONE_FORM, ECONOMY_TAB, SUMMARY_FORM};
        if scenario && self.forms.contains_key(&SUMMARY_FORM) {
            let mut form = Hud::load(root, SUMMARY_FORM)?;
            for (tab, beside) in ALONE_COLUMNS {
                assert!(tab != ECONOMY_TAB && beside != ECONOMY_TAB, "the tab left out");
                if let Some(columns) = self.summary.by_position.get(&beside) {
                    form.take_column(tab, columns);
                }
            }
            form.widgets.set_hidden(ECONOMY_TAB, true);
            self.forms.insert(ALONE_FORM, form);
        }
        assert!(!self.forms.contains_key(&ALONE_FORM) || scenario, "a scenario's game alone");
        assert!(self.forms.len() < 64, "a few forms");
        Ok(self)
    }

    /// The same, with the scenario's voices added to the sound bank (`crate::voices`).
    pub fn voiced(mut self, voices: crate::speaker::Bank) -> Dressing<'a> {
        let (before, added) = (self.bank.len(), voices.len());
        self.bank.extend(voices);
        assert_eq!(self.bank.len(), before + added, "every voice banked");
        assert!(self.bank.len() < 1 << 16, "a session's sounds");
        self
    }

    /// The in-game panels and the options form when a game is running, with the palettes.
    pub fn load(
        root: &std::path::Path,
        (running, units): (bool, Option<&crate::scene::Units>),
        terrain: &'a [[u8; 3]],
        players: &[[f32; 3]],
    ) -> Result<Dressing<'a>, String> {
        let panels = running.then(|| Hud::load(root, IN_GAME_FORM)).transpose()?;
        let mut made = Dressing::new(panels, terrain, players);
        made.buttons = if running { crate::panel::Buttons::load(root).ok() } else { None };
        made.pointers = running.then(|| crate::pointer::Pictures::load(root));
        if running {
            made.summary = crate::summary::Layouts::load(root);
        }
        assert_eq!(made.pointers.is_some(), running, "pointers come with a game");
        let dialogs = [
            OPTIONS_FORM,
            DIPLOMACY_FORM,
            CHAT_FORM,
            BRIEFING_FORM,
            CHAT_LOG_FORM,
            crate::saves::SAVE_FORM,
            crate::saves::LOAD_FORM,
            crate::summary::SUMMARY_FORM,
        ];
        for form in dialogs.into_iter().filter(|_| running) {
            made.forms.insert(form, Hud::load(root, form)?);
        }
        // The Game Settings screen, which the options menu's button opens over the game
        // (`crate::settings_screen`); a game plays on without it.
        if let (true, Ok(settings)) = (running, Hud::load(root, crate::menus::SETTINGS_FORM)) {
            made.forms.insert(crate::menus::SETTINGS_FORM, settings);
        }
        assert_eq!(made.panels.is_some(), !made.forms.is_empty(), "the forms come with the panels");
        if let (true, Some(units)) = (running, units) {
            made.unit_sounds =
                crate::unit_sounds::UnitSounds::load(root, units.drawable.iter().copied())?;
            // Every class that can be drawn, not only those loaded at the start: a class met
            // later (`crate::late_models`) is heard too.
            made.sounds = crate::game_sounds::Library::load(root, units.drawable.iter().copied());
            made.effect_sounds =
                crate::effect_sounds::EffectSounds::load(root, &made.sounds.sounds);
        }
        assert!(running || made.unit_sounds.names().is_empty(), "unit sounds come with a game");
        let mut unit_names = made.unit_sounds.names();
        unit_names.extend(made.sounds.names());
        unit_names.extend(made.effect_sounds.names().map(str::to_owned));
        if running {
            // A game over the network plays these files by name (`OnPlayerDropped`).
            unit_names.extend(crate::interface_sounds::NETWORK_FILES.map(str::to_owned));
        }
        assert!(running || unit_names.is_empty(), "game sounds come with a game");
        assert!(made.forms.values().all(|f| f.designed_width > 0.0), "designed widths");
        made.bank = crate::speaker::bank(
            root,
            made.sound_names().chain(unit_names.iter().map(String::as_str)),
        );
        assert!(made.panels.is_some() || made.bank.is_empty(), "sounds come with the panels");
        assert!(
            made.forms.get(&OPTIONS_FORM).is_none_or(|o| !o.clickable.is_empty()),
            "options has buttons"
        );
        Ok(made)
    }

    pub fn new(panels: Option<Hud>, terrain: &'a [[u8; 3]], players: &[[f32; 3]]) -> Dressing<'a> {
        let made = Dressing {
            panels,
            forms: std::collections::BTreeMap::new(),
            bank: Vec::new(),
            unit_sounds: crate::unit_sounds::UnitSounds::default(),
            effect_sounds: crate::effect_sounds::EffectSounds::default(),
            sounds: crate::game_sounds::Library::default(),
            terrain,
            players: crate::scene::player_palette(players),
            buttons: None,
            pointers: None,
            summary: crate::summary::Layouts::default(),
        };
        assert!(made.panels.is_none() || !terrain.is_empty(), "panels come with a world's terrain");
        assert!(made.panels.as_ref().is_none_or(|p| !p.pieces.is_empty()), "loaded panels draw");
        made
    }
}

/// A form's or background's layout from its record: the same eight fields in both tables.
macro_rules! layout_of {
    ($row:expr) => {
        Layout {
            left: edge($row.left_offset_type(), $row.left_offset()),
            top: edge($row.top_offset_type(), $row.top_offset()),
            right: edge($row.right_offset_type(), $row.right_offset()),
            bottom: edge($row.bottom_offset_type(), $row.bottom_offset()),
        }
    };
}

/// A control's layout from its `dbuicontrols` record, for the other modules.
pub fn layout_of_control(row: &db::generated::dbuicontrols::Row<'_>) -> Layout {
    let layout = layout_of!(row);
    assert_eq!(layout.left.offset.to_bits(), row.left_offset().to_bits(), "the record's offset");
    assert_eq!(layout.top.kind.is_some(), row.top_offset_type() <= 5, "a known kind or none");
    assert_eq!(layout.right.kind.is_some(), row.right_offset_type() <= 5, "and the far edges");
    layout
}

/// The user's language DLL (the game's strings), for the other modules.
pub fn language(root: &std::path::Path) -> Option<Vec<u8>> {
    let found = language_dll(root);
    assert!(found.as_ref().is_none_or(|b| !b.is_empty()), "a DLL has bytes");
    assert!(found.as_ref().is_none_or(|b| b.len() < 1 << 30), "a DLL's size");
    assert!(root.as_os_str().len() < 4096, "a sane root");
    found
}

/// The words for peace and war from the language DLL (`Language.dll` 0x7349, 0x734a), empty
/// where missing.
fn stance_words(strings: Option<&[u8]>) -> [String; 2] {
    let mut words = [String::new(), String::new()];
    for (word, id) in words.iter_mut().zip([0x7349u32, 0x734a]) {
        let mut text = [0u16; 64];
        let found = strings.and_then(|dll| db::strings::string(dll, id, &mut text).ok());
        *word = found.map_or_else(String::new, |n| String::from_utf16_lossy(&text[..n]));
    }
    assert!(strings.is_some() || words.iter().all(String::is_empty), "words from the DLL");
    assert!(words.iter().all(|w| w.len() < 256), "short words");
    assert!(words[0].is_empty() == words[1].is_empty() || strings.is_some(), "both or neither");
    words
}

fn edge(kind: u32, offset: f32) -> Edge {
    let made = Edge { kind: Kind::from_stored(kind), offset };
    assert_eq!(made.kind.is_some(), kind <= 5, "kinds 0 to 5 are known");
    assert!(made.offset == offset || offset.is_nan(), "the offset as stored");
    made
}

fn read(root: &std::path::Path, name: &str) -> Result<Vec<u8>, String> {
    let path = root.join("game/data/db").join(name);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    assert!(!name.is_empty());
    assert!(name.ends_with(".dat"), "databases are .dat files");
    Ok(bytes)
}

impl Hud {
    /// Form `form_id`'s layout and its visible bitmap and tiled backgrounds, with their textures.
    pub fn load(root: &std::path::Path, form_id: i32) -> Result<Hud, String> {
        let forms_bytes = read(root, "dbuiforms.dat")?;
        let forms = db::Table::parse(&forms_bytes, dbuiforms::RECORD_BYTES)
            .map_err(|e| format!("{e:?}"))?;
        let form = (0..forms.count())
            .filter_map(|p| forms.record(p).and_then(dbuiforms::Row::new))
            .find(|r| r.form_id() == form_id)
            .ok_or(format!("no form {form_id}"))?;
        assert_eq!(form.form_id(), form_id, "the form asked for");
        let mut hud = Hud {
            form: layout_of!(form),
            exclusive: form.use_exclusive_coordinates(),
            pieces: Vec::new(),
            pictures: Vec::new(),
            regions: std::collections::BTreeMap::new(),
            labels: labels(root, form_id)?,
            faces: std::collections::BTreeMap::new(),
            strings: language_dll(root),
            class_names: class_names(root)?,
            tech_texts: crate::help_text::TechTexts::load(root),
            unit_info: None,
            frames: Vec::new(),
            designed_width: designed_width(&form),
            #[allow(clippy::cast_precision_loss, reason = "a screen height")]
            designed_height: form.designed_height_pixels().clamp(1, 65_535) as f32,
            buttons: Vec::new(),
            captions: Vec::new(),
            clickable: Vec::new(),
            grid: Vec::new(),
            upgrade_buttons: Vec::new(),
            upgrade_texts: Vec::new(),
            upgrade_style: None,
            graph_text: None,
            graph_back: None,
            open_group: std::cell::Cell::new(0),
            countdowns: std::cell::Cell::new(None),
            sampled: std::cell::RefCell::new(Vec::new()),
            blinking: std::cell::Cell::new([None; BLINKING_MAX]),
            open_combo: std::cell::Cell::new(None),
            combo_scroll: std::cell::RefCell::new((
                view::controls::ListBox::new(0, 1),
                view::scroll::Scrolling::default(),
            )),
            coded_backs: std::collections::BTreeMap::new(),
            hidden_captions: std::cell::RefCell::new(Vec::new()),
            minimap_held: std::cell::Cell::new(false),
            flaring: std::cell::Cell::new(false),
            moded: std::cell::Cell::new(false),
            rally_left: std::cell::Cell::new([0; game::rally_timers::TIMERS]),
            won: std::cell::Cell::new(false),
            panel_now: std::cell::Cell::new(PanelNow::default()),
            minimap: std::cell::RefCell::new(((u32::MAX, 0, 0), Vec::new(), 0)),
            minimap_tints: std::cell::RefCell::new(Vec::new()),
            minimap_layer: std::cell::RefCell::new(crate::minimap_layer::Layer::new(
                crate::minimap_layer::Mark::load(root),
            )),
            minimap_flare: crate::minimap_flare::Flare::load(root),
            minimap_dimensions: std::cell::Cell::new((0, 0)),
            control_groups: std::collections::BTreeMap::new(),
            tab_groups: std::collections::BTreeMap::new(),
            tab: std::cell::Cell::new(None),
            list_held: std::cell::Cell::new(None),
            event_groups: std::collections::BTreeMap::new(),
            button_looks: Vec::new(),
            press: std::cell::Cell::new(None),
            keyed: std::cell::Cell::new(None),
            key_released: std::cell::Cell::new(None),
            press_sounds: std::cell::RefCell::new(Vec::new()),
            widgets: crate::widgets::Widgets::load(root, form_id)?,
            tooltips: Vec::new(),
            help: None,
            use_tool_tips: form.use_tool_tips(),
            help_delay: u32::try_from(form.help_delay_milliseconds()).unwrap_or(0),
            rows_shown: std::cell::Cell::new(3),
            text_areas: Vec::new(),
            lists: Vec::new(),
            list_backing: None,
            text_backing: None,
            underlay_priority: if form_id == BRIEFING_FORM { MAP_PRIORITY } else { i32::MAX },
            tab_lists: Vec::new(),
            bonus_backs: Vec::new(),
            player_rows: std::collections::BTreeMap::new(),
            row_styles: std::collections::BTreeMap::new(),
            label_backings: std::collections::BTreeMap::new(),
            stance_words: [String::new(), String::new()],
            status_bitmaps: std::collections::BTreeMap::new(),
            status_picture: None,
            lag_bitmaps: std::collections::BTreeMap::new(),
            own_row: core::array::from_fn(|_| None),
            event_sounds: std::collections::BTreeMap::new(),
            control_sounds: std::collections::BTreeMap::new(),
            paused: None,
            clock: None,
            coded: std::collections::BTreeMap::new(),
            art: Art::default(),
            combos: std::collections::BTreeMap::new(),
            combo_looks: std::collections::BTreeMap::new(),
        };
        hud.add_records(root, form_id)?;
        hud.widgets.set_tabbing(form.tabbing());
        hud.assert_loaded();
        Ok(hud)
    }

    /// What a loaded form must hold: its pieces, pictures and labels within their limits, in drawing
    /// order.
    fn assert_loaded(&self) {
        assert!(self.designed_width > 0.0, "a form designed at some width");
        assert!(self.labels.len() <= RESOURCE_LABELS.len() + COUNTDOWN_LABELS.len(), "each once");
        let panel = self.pieces.iter().filter(|p| p.shown == Shown::WithSelection).count();
        assert!(panel <= UNIT_INFO.len(), "the panel's pieces only");
        // The message box's atlas is every form's, whether or not a piece is cut from it.
        let atlas =
            usize::from(self.art.message_atlas.is_some()) + usize::from(self.art.dither.is_some());
        assert!(
            self.pictures.len() <= (self.pieces.len() + self.frames.len()).max(1) + atlas,
            "pictures are loaded for pieces, frames and the message box"
        );
        assert!(
            self.pieces
                .iter()
                .all(|p| p.picture < self.pictures.len() || matches!(p.fill, Fill::Solid(..))),
            "pieces have pictures"
        );
        assert!(self.pieces.windows(2).all(|w| w[0].priority <= w[1].priority), "in drawing order");
    }

    /// The form's backgrounds from `dbuiback`: drawn pieces, the unit information panel's area,
    /// and the regions the game draws itself.
    fn add_backgrounds(
        &mut self,
        root: &std::path::Path,
        form_id: i32,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) -> Result<(), String> {
        let backs_bytes = read(root, "dbuiback.dat")?;
        let backs =
            db::Table::parse(&backs_bytes, dbuiback::RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
        // The last record first: `UIForm::AddBackground` (1006f976) puts a background before the
        // first whose priority is not below its own, so of equals the later is drawn under.
        let rows = (0..backs.count()).rev().filter_map(|p| backs.record(p));
        for row in rows.filter_map(dbuiback::Row::new) {
            let id = row.background_id();
            if row.form_id() != form_id {
                continue;
            }
            // The loading form's rows' backing is sized to the rows as they are drawn
            // (`EEUIESSEOpen` 005d12ac, `crate::loading::draw`).
            if form_id == crate::loading::FORM && id == crate::loading::BACKING {
                self.regions.insert(id, layout_of!(row));
                continue;
            }
            let shown = if form_id == BRIEFING_FORM && id == BRIEFING_HELP_BACKGROUND {
                // The opening hides it (`SetVisibility(0)`, 005d75df).
                None
            } else if form_id == BRIEFING_FORM && id == BRIEFING_UPPER_BACKGROUND {
                Some(Shown::OffMap)
            } else if let Some(group) = crate::lobby::background_group(form_id, id) {
                Some(Shown::Group(group))
            } else {
                shown_of(id, row.visible())
            };
            let Some(shown) = shown else { continue };
            let layout = layout_of!(row);
            if id == UNIT_INFO[0] {
                self.unit_info = Some(layout);
            }
            // Dialogs name their fills as game-drawn backgrounds (type 101) over atlas textures
            // (EEGenericBack, EEgenericback_gold: frame pieces, not a fill), and the options
            // form a "full" background (type 2); the game composes these in code not yet read, so
            // they are not drawn, and a backdrop stands in (notes/interface.md 5).
            let fill = match row.background_type() {
                0 => Fill::Bitmap,
                2 => {
                    self.add_full(root, &row, (shown, layout), by_name);
                    continue;
                }
                5 => Fill::Tiles(row.tile_count_x(), row.tile_count_y()),
                stored if stored > 5 => {
                    self.add_game_drawn(root, &row, (shown, layout), by_name);
                    continue;
                }
                _ => continue,
            };
            let name = world_builder::files::base(row.texture_file());
            let Some(picture) = self.picture_for(root, name, by_name) else { continue };
            self.pieces.push(Piece {
                shown,
                layout,
                picture,
                source: source_of(&row),
                fill,
                alpha: row.has_alpha(),
                priority: row.draw_priority(),
                control: None,
                pressed: None,
                skin: (form_id == IN_GAME_FORM).then(|| crate::skin::texture_of(id)).flatten(),
            });
        }
        assert!(
            self.pieces
                .iter()
                .all(|p| p.picture < self.pictures.len() || matches!(p.fill, Fill::Solid(..))),
            "pieces have pictures"
        );
        assert!(self.regions.len() <= backs.count() as usize, "a region per record at most");
        let fills = self.pieces.iter().filter(|p| matches!(p.fill, Fill::Solid(..))).count();
        assert!(fills <= self.regions.len(), "a fill per game-drawn region at most");
        assert!(
            self.unit_info.is_none() || form_id == IN_GAME_FORM,
            "only the in-game form's panel"
        );
        Ok(())
    }

    /// The form's visible controls that have a normal texture, drawn after every background:
    /// the texture's region scaled to the control, or its pressed texture's while pressed
    /// (`Hud::track_press`). Focus is not ported; check boxes, radio buttons, text boxes and
    /// lists are `crate::widgets`.
    fn add_controls(
        &mut self,
        root: &std::path::Path,
        form_id: i32,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) -> Result<(), String> {
        use db::generated::dbuicontrols::{RECORD_BYTES, Row};
        let bytes = read(root, "dbuicontrols.dat")?;
        let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
        let before = self.pieces.len();
        let events = button_events(root)?;
        let mut extras = Vec::new();
        let fonts_bytes = read(root, "dbuifonts.dat")?;
        let fonts = db::Table::parse(&fonts_bytes, db::generated::dbuifonts::RECORD_BYTES)
            .map_err(|e| format!("{e:?}"))?;
        for (position, row) in
            (0..table.count()).filter_map(|p| table.record(p).and_then(Row::new).map(|r| (p, r)))
        {
            // Check boxes and tribute buttons are the diplomacy form's per-player rows, which the
            // game fills in for the players in the match; until that is ported they are not shown.
            // The rows' chat status bitmaps are plain bitmaps, told apart only by their names.
            let status = row.name().windows(13).any(|w| w == b"Status Bitmap");
            if status && row.form_id() == form_id {
                self.note_status_bitmap(root, &row, by_name);
            }
            if row.form_id() == form_id {
                self.note_lag_bitmap(root, &row, by_name);
            }
            if row.form_id() == form_id {
                // Every button, check box and radio button names the sound its press plays.
                let sound = world_builder::files::base(row.sound_file());
                if !sound.is_empty() {
                    self.control_sounds.entry(position).or_insert(sound);
                }
                if (1..8).contains(&row.group_id()) {
                    self.tab_groups.insert(position, row.group_id());
                }
                self.note_filled(&row, &fonts);
                self.note_help(&row, position, &fonts);
                self.note_square(&row, position, &fonts);
                self.note_bevel(root, &row, position, by_name);
                self.note_upgrade(&row, &fonts);
            }
            if (PER_PLAYER.contains(&row.control_type()) && position != CANCEL_MODE) || status {
                continue;
            }
            // The tab walk passes every control of the form that `crate::widgets` does not hold.
            if row.form_id() == form_id
                && (row.visible() || SHOWN_IN_CODE.contains(&position))
                && !crate::widgets::is_standard(row.control_type())
            {
                extras.push(crate::widgets::Extra {
                    position,
                    index: row.form_index(),
                    tabable: crate::widgets::type_takes_focus(row.control_type()),
                });
            }
            let group = self.note_group(&row, position, form_id);
            let visible = row.visible() || SHOWN_IN_CODE.contains(&position);
            if row.form_id() == form_id && matches!(row.control_type(), 3 | 4 | 32) {
                self.note_combo(&row, position, &fonts);
            }
            if row.form_id() == form_id && row.control_type() == LINE_GRAPH {
                self.graph_text = Some(self.text_style(&row, &fonts));
                self.graph_back = Some(Backing::of(&row));
            }
            if row.form_id() == form_id && visible {
                self.caption_and_click(&row, position, &fonts);
            }
            self.note_labels(&row, position, &fonts);
            let name = world_builder::files::base(row.normal_texture_file());
            if row.form_id() != form_id || !visible || name.is_empty() {
                continue;
            }
            if self.note_game_control(root, &row, position, by_name) {
                continue;
            }
            self.note_button(&row, position, &events, group);
            let Some(picture) = self.picture_for(root, name, by_name) else { continue };
            let pressed = self.pressed_look(root, &row, by_name);
            self.pieces.push(Piece {
                shown: group.map_or(Shown::Always, Shown::Group),
                layout: layout_of!(row),
                picture,
                source: normal_source(&row),
                fill: if row.control_type() == CAPPED_BUTTON { Fill::Capped } else { Fill::Bitmap },
                alpha: row.normal_has_alpha(),
                priority: CONTROLS_PRIORITY,
                control: Some(position),
                pressed,
                skin: None,
            });
        }
        self.widgets.set_extras(extras);
        assert!(self.pieces.len() >= before, "controls only add");
        assert!(self.pieces[before..].iter().all(|p| p.priority == CONTROLS_PRIORITY));
        assert!(
            self.pieces[before..]
                .iter()
                .all(|p| matches!(p.shown, Shown::Always | Shown::Group(_))),
            "controls show always or with their sub-panel"
        );
        assert!(self.buttons.len() <= table.count() as usize, "a button per control at most");
        assert!(self.buttons.iter().all(|(_, e, _)| *e >= 0), "events have ids");
        assert!(self.pieces[before..].iter().all(|p| p.picture < self.pictures.len()), "loaded");
        assert!(
            self.pieces[before..]
                .iter()
                .all(|p| p.source.left.is_finite() && p.source.bottom.is_finite())
        );
        Ok(())
    }

    /// A command square's pressed bitmap: its record's pressed texture and region, which may
    /// run backwards (the Train/Research squares' `MGBevels` (40,40)-(0,0), the bevel turned
    /// half round so its light edges fall at the bottom and right): the engine's bitmap takes
    /// the corners as given, so a reversed axis draws mirrored. `None` without a texture or
    /// with an empty region.
    fn pressed_bevel(
        &mut self,
        root: &std::path::Path,
        row: &db::generated::dbuicontrols::Row<'_>,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) -> Option<(usize, Rectangle, bool, view::interface::Orientation)> {
        #[allow(clippy::cast_precision_loss, reason = "texel coordinates")]
        let (x0, y0, x1, y1) = (
            row.pressed_texture_left() as f32,
            row.pressed_texture_top() as f32,
            row.pressed_texture_right() as f32,
            row.pressed_texture_bottom() as f32,
        );
        let name = world_builder::files::base(row.pressed_texture_file());
        if name.is_empty() || x0 == x1 || y0 == y1 {
            return None;
        }
        let orientation =
            view::interface::Orientation { flip_x: x1 < x0, flip_y: y1 < y0, transpose: false };
        let source =
            Rectangle { left: x0.min(x1), top: y0.min(y1), right: x0.max(x1), bottom: y0.max(y1) };
        let picture = self.picture_for(root, name, by_name)?;
        assert!(picture < self.pictures.len(), "a loaded picture");
        assert!(source.right > source.left && source.bottom > source.top, "a region with area");
        Some((picture, source, row.pressed_has_alpha(), orientation))
    }

    /// A textured control's pressed look: its record's pressed texture and region
    /// (`UIControlsTable::CreateButton` 10068776 makes the pressed bitmap from them), or `None`
    /// when it names none or the region is empty.
    fn pressed_look(
        &mut self,
        root: &std::path::Path,
        row: &db::generated::dbuicontrols::Row<'_>,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) -> Option<(usize, Rectangle, bool)> {
        #[allow(clippy::cast_precision_loss, reason = "texel coordinates")]
        let source = Rectangle {
            left: row.pressed_texture_left() as f32,
            top: row.pressed_texture_top() as f32,
            right: row.pressed_texture_right() as f32,
            bottom: row.pressed_texture_bottom() as f32,
        };
        let name = world_builder::files::base(row.pressed_texture_file());
        if name.is_empty() || source.right <= source.left || source.bottom <= source.top {
            return None;
        }
        let picture = self.picture_for(root, name, by_name)?;
        assert!(picture < self.pictures.len(), "a loaded picture");
        assert!(source.right - source.left < 65_536.0, "texel coordinates");
        assert!(source.left.is_finite() && source.top.is_finite(), "from integers");
        assert!(source.right > source.left && source.bottom > source.top, "a region with area");
        Some((picture, source, row.pressed_has_alpha()))
    }

    /// Follows the left button over the form's buttons (`UIButton::MouseLButtonDown` 100652f9,
    /// `MouseMove` 1006537e, `MouseLButtonUp` 10065322): pressed on a clickable control, the
    /// control shows pressed while the mouse stays over it and at rest when it leaves; the
    /// release ends the press. A control hidden under the held button keeps the press, unseen,
    /// until the release: the form hands the mouse to whichever control captured it, shown or not
    /// (`UIForm::UpdateMouse` 10072a0c).
    pub fn track_press(&self, events: &[platform::Event], (width, height): (u32, u32)) {
        let parent = self.parent_on(width, height);
        // Tab and Shift+Tab move the form's tab stop (`UIForm::UpdateKeyboard` 1007280c).
        self.widgets.tab_in(events, &|p| self.control_open(p));
        let over = |x: i32, y: i32, control: u32| {
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            self.clickable.iter().filter(|(_, p)| *p == control).any(|(l, _)| {
                let r = l.pixels(&parent, self.exclusive);
                px >= r.left && px < r.right && py >= r.top && py < r.bottom
            })
        };
        for event in events {
            let next = match *event {
                platform::Event::MouseDown { button: platform::Button::Left, x, y } => {
                    let positions = self.clickable.iter().rev().map(|(_, p)| *p);
                    let mut open = positions.filter(|p| self.control_open(*p));
                    let down = open.find(|p| over(x, y, *p));
                    assert!(down.is_none_or(|p| self.control_open(p)), "an open control");
                    if let Some(name) = down.and_then(|p| self.control_sounds.get(&p)) {
                        crate::interface_sounds::queue(&mut self.press_sounds.borrow_mut(), name);
                    }
                    // `UIButton::ButtonDown` also puts the form's tab stop on the button, as
                    // a press on a list or text box does.
                    if let Some(p) = down {
                        self.widgets.set_tab_stop(p);
                    }
                    self.widgets.focus_press((x, y), (parent, self.exclusive));
                    down.map(|p| (p, true))
                }
                platform::Event::KeyDown(platform::KEY_RETURN) => {
                    // Return on the button with the focus presses it, as the left button does
                    // (`UIButton::UpdateKeyboard` 100655d0: `ButtonDown`, then 0x3ef on the first
                    // update only).
                    let key = self.key_button().filter(|_| self.keyed.get().is_none());
                    if let Some(name) = key.and_then(|p| self.control_sounds.get(&p)) {
                        crate::interface_sounds::queue(&mut self.press_sounds.borrow_mut(), name);
                    }
                    self.keyed.set(self.keyed.get().or(key));
                    key.map(|p| (p, true)).or(self.press.get())
                }
                platform::Event::KeyUp(platform::KEY_RETURN) => {
                    // The release fires the press (0x3f0, `ButtonUp`).
                    let released = self.keyed.take();
                    self.key_released.set(released);
                    if released.is_some() { None } else { self.press.get() }
                }
                platform::Event::MouseMoved { x, y } => {
                    self.press.get().map(|(p, _)| (p, over(x, y, p)))
                }
                platform::Event::MouseUp { button: platform::Button::Left, .. } => None,
                _ => self.press.get(),
            };
            self.press.set(next);
        }
        let pressed = self.press.get();
        assert!(
            pressed.is_none_or(|(p, _)| self.clickable.iter().any(|(_, c)| *c == p)),
            "a clickable control"
        );
        assert!(self.clickable.len() < 1 << 12, "a form's controls");
    }

    /// The button the keyboard presses: the form's tab stop, when it is a plain button that is
    /// open, and the form has no text box taking Return for itself.
    fn key_button(&self) -> Option<u32> {
        let at = self.widgets.focused()?;
        let button = self.clickable.iter().any(|(_, p)| *p == at) && self.control_open(at);
        let found = (button && !self.widgets.has_text_box()).then_some(at);
        assert!(found.is_none_or(|p| self.widgets.focused() == Some(p)), "the stop's button");
        found
    }

    /// The control showing pressed: the one the left button went down on, while the mouse is
    /// over it.
    pub fn pressed_control(&self) -> Option<u32> {
        let shown = self.press.get().filter(|(_, over)| *over).map(|(p, _)| p);
        assert!(shown.is_none() || self.press.get().is_some(), "only a press shows");
        assert!(shown.is_none_or(|p| p > 0), "a control position");
        assert!(shown.is_none_or(|p| self.clickable.iter().any(|(_, c)| *c == p)), "clickable");
        shown
    }

    /// Whether button `position` is the form's focus: a form that tabs has its tab stop on it
    /// (`UIButton::TabbedTo` 10065591 sets state 1, which draws the focused text colour), and
    /// the options form, which does not tab, opens on Return to Game (`OPENED_FOCUSED`).
    fn focused_button(&self, position: u32) -> bool {
        let button = self.clickable.iter().any(|(_, p)| *p == position);
        let tabbing = self.widgets.tabbing();
        let focused = button
            && if tabbing {
                self.widgets.focused() == Some(position)
            } else {
                OPENED_FOCUSED.contains(&position)
            };
        assert!(!focused || button, "only a button shows focus");
        focused
    }

    /// The state control `position` draws in: pressed while pressed, focused for the form's tab
    /// stop (`focused_button`), else at rest.
    fn state_of(&self, position: u32) -> view::controls::State {
        let state = if self.pressed_control() == Some(position) {
            view::controls::State::Pressed
        } else if self.focused_button(position) {
            view::controls::State::Focused
        } else {
            view::controls::State::Normal
        };
        assert!(
            state != view::controls::State::Focused || self.focused_button(position),
            "only the focused button"
        );
        assert!(state.raised() != (self.pressed_control() == Some(position)));
        assert!(position > 0 || state == view::controls::State::Normal, "a control position");
        state
    }

    /// Records a visible control's caption (its string-table text at `string_table_begin`, in
    /// its font) and, for a plain button, that it can be clicked.
    fn caption_and_click(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
    ) {
        // Generic textured buttons (type 28, the main menu's) click like plain ones but draw
        // their texture, not a plain button's fill.
        if row.control_type() == CAPPED_BUTTON || row.control_type() == CANCEL_TYPE {
            self.clickable.push((layout_of!(row), position));
        }
        // A blinking button with no texture is a plain one at rest: the setup screen's Start.
        let bare = row.control_type() == BLINKING_BUTTON
            && world_builder::files::base(row.normal_texture_file()).is_empty();
        if row.control_type() == 1 || bare {
            let sound = world_builder::files::base(row.sound_file());
            if !sound.is_empty() {
                self.control_sounds.insert(position, sound);
            }
            self.clickable.push((layout_of!(row), position));
            let channel = |v: u32| v.min(255);
            let colour = channel(row.background_red()) << 16
                | channel(row.background_green()) << 8
                | channel(row.background_blue());
            let border = u32::try_from(row.border_thickness_pixels().clamp(0, 8)).expect("clamped");
            assert!(border <= 8, "a thin border");
            assert_eq!(colour >> 24, 0, "a colour without alpha");
            self.button_looks.push((
                layout_of!(row),
                position,
                colour,
                row.background_opacity().clamp(0.0, 1.0),
                border,
            ));
        }
        // The main menu's copyright notice is the longest, 191 characters in English.
        let mut text = [0u16; 512];
        // The caption is the string at `string_table_begin`; `string_table_id` is the tooltip.
        let found = u32::try_from(row.string_table_begin())
            .ok()
            .filter(|id| *id > 0)
            .zip(self.strings.as_deref())
            .and_then(|(id, dll)| db::strings::string(dll, id, &mut text).ok());
        // Only buttons and labels carry captions; other controls' string ids mean something else
        // (a check box's 1 is the font name "Arial", a tribute button's is a placeholder).
        let captioned = CAPTIONED.contains(&row.control_type()) || bare;
        let timed = RALLY_TIMES.contains(&position);
        let length = found.filter(|n| *n > 0 && captioned);
        if length.is_none() && !timed {
            return;
        }
        // The timed-rally buttons' text is their time, written as it runs.
        let text = length.map_or_else(|| rally_time(0), |n| String::from_utf16_lossy(&text[..n]));
        let font = u32::try_from(row.font_index())
            .ok()
            .and_then(|f| fonts.record(f))
            .and_then(db::generated::dbuifonts::Row::new);
        #[allow(clippy::cast_precision_loss, reason = "a small height")]
        let pixels = font.map_or(12.0, |f| f.height_pixels().clamp(6, 64) as f32);
        let channel = |v: u32| v.min(255);
        self.captions.push(Caption {
            control: position,
            layout: layout_of!(row),
            text,
            colour: channel(row.text_red()) << 16
                | channel(row.text_green()) << 8
                | channel(row.text_blue()),
            pixels,
            face: face_path(self.strings.as_deref(), font),
            // A pressed or focused button's text colour: the record's `focused_line` colour,
            // which `UIControlsTable::CreateButton` (10068776) gives the button's focused text.
            focused: channel(row.focused_line_red()) << 16
                | channel(row.focused_line_green()) << 8
                | channel(row.focused_line_blue()),
            scaling: self.scaling_of(row),
            placing: SINGLE_LINE_LABELS.contains(&row.control_type()).then(|| TextPlacing {
                alignment: row.text_alignment(),
                #[allow(clippy::cast_precision_loss, reason = "a clamped border")]
                border: row.border_thickness_pixels().clamp(0, 64) as f32,
                fit: row.fit_rectangle_to_text(),
            }),
            shadow: font.is_some_and(|f| f.shadow()),
        });
        assert!(self.captions.iter().all(|c| !c.text.is_empty()), "captions have text");
        assert!((6.0..=64.0).contains(&pixels), "a clamped size");
        assert!(self.captions.len() < 1 << 12, "a form's captions");
    }

    /// A text label's look from its record `row`: its font's face and height, its colour, how
    /// it sizes on a screen and where its lines go; no text, which the game fills.
    fn text_style(
        &self,
        row: &db::generated::dbuicontrols::Row<'_>,
        fonts: &db::Table<'_>,
    ) -> Caption {
        let font = u32::try_from(row.font_index())
            .ok()
            .and_then(|f| fonts.record(f))
            .and_then(db::generated::dbuifonts::Row::new);
        #[allow(clippy::cast_precision_loss, reason = "a small height")]
        let pixels = font.map_or(12.0, |f| f.height_pixels().clamp(6, 64) as f32);
        let colour = row.text_red().min(255) << 16
            | row.text_green().min(255) << 8
            | row.text_blue().min(255);
        let style = Caption {
            control: 0,
            layout: layout_of!(row),
            text: String::new(),
            colour,
            pixels,
            face: face_path(self.strings.as_deref(), font),
            focused: colour,
            scaling: self.scaling_of(row),
            placing: Some(TextPlacing {
                alignment: row.text_alignment(),
                #[allow(clippy::cast_precision_loss, reason = "a clamped border")]
                border: row.border_thickness_pixels().clamp(0, 64) as f32,
                fit: row.fit_rectangle_to_text(),
            }),
            shadow: font.is_some_and(|f| f.shadow()),
        };
        assert!((6.0..=64.0).contains(&style.pixels), "a clamped size");
        assert_eq!(style.colour >> 24, 0, "a colour without alpha");
        style
    }

    /// How control `row`'s caption sizes itself on this form (`crate::font_size`).
    fn scaling_of(&self, row: &db::generated::dbuicontrols::Row<'_>) -> crate::font_size::Scaling {
        assert!(self.designed_height >= 1.0, "a designed height");
        crate::font_size::Scaling::of(
            row.control_type(),
            row.scale_font(),
            row.border_thickness_pixels(),
            self.designed_height,
        )
    }

    /// Keeps the in-game form's notice label (`NOTICE_LABEL`, hidden in the data until the game
    /// shows it) with "GAME PAUSED" as its text, in the label's font and colour.
    fn note_paused(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
    ) {
        if position != NOTICE_LABEL || row.form_id() != IN_GAME_FORM {
            return;
        }
        let Some(text) = self.language(PAUSED_STRING) else { return };
        self.paused = Some(self.coded_label(row, position, fonts, text));
        self.coded_backs.insert(position, Backing::of(row));
        assert!(self.paused.as_ref().is_some_and(|p| p.text.len() < 256), "a short notice");
        assert!(self.paused.as_ref().is_some_and(|p| p.colour >> 24 == 0), "a colour");
        assert_eq!(row.form_id(), IN_GAME_FORM, "the in-game form's notice");
    }

    /// Keeps the in-game form's game clock label (`CLOCK_LABEL`, hidden until F11 shows it)
    /// and the frame rate's word (`crate::clock::FRAME_RATE_STRING`).
    fn note_clock(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
    ) {
        if position != CLOCK_LABEL || row.form_id() != IN_GAME_FORM {
            return;
        }
        let word = self.language(crate::clock::FRAME_RATE_STRING).unwrap_or_default();
        let label = self.coded_label(row, position, fonts, String::new());
        assert!(label.text.is_empty(), "the clock's text is set as it draws");
        assert!(word.len() < 256, "a word");
        self.clock = Some((label, word));
        self.coded_backs.insert(position, Backing::of(row));
    }

    /// A string of the language DLL, when the strings are loaded and hold it.
    fn language(&self, id: u32) -> Option<String> {
        let mut text = [0u16; 64];
        let dll = self.strings.as_deref()?;
        let length = db::strings::string(dll, id, &mut text).ok()?;
        assert!(length <= text.len(), "within the buffer");
        Some(String::from_utf16_lossy(&text[..length]))
    }

    /// A label the game fills in code, in its record's font, size and colour, with `text`.
    fn coded_label(
        &self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
        text: String,
    ) -> Caption {
        let font = u32::try_from(row.font_index())
            .ok()
            .and_then(|f| fonts.record(f))
            .and_then(db::generated::dbuifonts::Row::new);
        #[allow(clippy::cast_precision_loss, reason = "a small height")]
        let pixels = font.map_or(12.0, |f| f.height_pixels().clamp(6, 64) as f32);
        let channel = |v: u32| v.min(255);
        let colour = channel(row.text_red()) << 16
            | channel(row.text_green()) << 8
            | channel(row.text_blue());
        assert!((6.0..=64.0).contains(&pixels), "a clamped size");
        assert!(colour >> 24 == 0, "a colour");
        Caption {
            control: position,
            layout: layout_of!(row),
            text,
            colour,
            pixels,
            face: face_path(self.strings.as_deref(), font),
            focused: colour,
            scaling: self.scaling_of(row),
            placing: SINGLE_LINE_LABELS.contains(&row.control_type()).then(|| TextPlacing {
                alignment: row.text_alignment(),
                #[allow(clippy::cast_precision_loss, reason = "a clamped border")]
                border: row.border_thickness_pixels().clamp(0, 64) as f32,
                fit: row.fit_rectangle_to_text(),
            }),
            shadow: font.is_some_and(|f| f.shadow()),
        }
    }

    /// Keeps the status box's controls of the in-game form (hidden in the data until the game
    /// fills them for a selection): the civilization and unit name labels and the hit points'
    /// "Left Status" as captions in their fonts and colours, and the portrait's place.
    fn note_status(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
    ) {
        if row.form_id() != IN_GAME_FORM {
            return;
        }
        if row.control_type() == CHAT_LINE {
            self.note_chat_line(row, position, fonts);
            return;
        }
        if position == STATUS_PORTRAIT {
            self.art.portrait = Some(layout_of!(row));
            return;
        }
        if position == DIALOG_PORTRAIT {
            self.art.dialog_portrait = Some(layout_of!(row));
            return;
        }
        let slot = STATUS_TEXTS.iter().position(|p| *p == position);
        if slot.is_none() && position != DIALOG_MESSAGE {
            return;
        }
        let font = u32::try_from(row.font_index())
            .ok()
            .and_then(|f| fonts.record(f))
            .and_then(db::generated::dbuifonts::Row::new);
        #[allow(clippy::cast_precision_loss, reason = "a small height")]
        let pixels = font.map_or(12.0, |f| f.height_pixels().clamp(6, 64) as f32);
        let channel = |v: u32| v.min(255);
        let colour = channel(row.text_red()) << 16
            | channel(row.text_green()) << 8
            | channel(row.text_blue());
        // A label whose record gives black text is drawn white, as the game shows them.
        let colour = if colour == 0 { 0x00ff_ffff } else { colour };
        let caption = Caption {
            control: position,
            layout: layout_of!(row),
            text: String::new(),
            colour,
            pixels,
            face: face_path(self.strings.as_deref(), font),
            // The alignment, 1 centred, carried in the focused colour's place.
            focused: u32::try_from(row.text_alignment()).unwrap_or(0),
            // The names' and the title's labels (type 15) are text labels the status box and
            // the form fill with `SetText`, so the engine sizes and places them as any other
            // (sections 4.1 and 4.2 of `notes/interface.md`); the status bars draw their own.
            scaling: self.scaling_of(row),
            placing: SINGLE_LINE_LABELS.contains(&row.control_type()).then(|| TextPlacing {
                alignment: row.text_alignment(),
                #[allow(clippy::cast_precision_loss, reason = "a clamped border")]
                border: row.border_thickness_pixels().clamp(0, 64) as f32,
                fit: row.fit_rectangle_to_text(),
            }),
            shadow: font.is_some_and(|f| f.shadow()),
        };
        let Some(slot) = slot else {
            let fill = channel(row.background_red()) << 16
                | channel(row.background_green()) << 8
                | channel(row.background_blue());
            let border = u32::try_from(row.border_thickness_pixels().clamp(0, 8)).expect("clamped");
            let opacity = row.background_opacity().clamp(0.0, 1.0);
            self.art.dialog = Some((caption, border, fill, opacity));
            return;
        };
        self.art.status[slot] = Some(caption);
        assert!(slot < STATUS_TEXTS.len(), "one of the box's texts");
        assert!((6.0..=64.0).contains(&pixels), "a clamped size");
    }

    /// Keeps a chat line's place, in form order, and the lines' look from its record.
    fn note_chat_line(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
    ) {
        let lines = &mut self.art.chat_lines;
        let at = lines.partition_point(|(i, _)| *i < row.form_index());
        lines.insert(at, (row.form_index(), layout_of!(row)));
        lines.truncate(crate::chat_log::SLOTS);
        let font = u32::try_from(row.font_index())
            .ok()
            .and_then(|f| fonts.record(f))
            .and_then(db::generated::dbuifonts::Row::new);
        #[allow(clippy::cast_precision_loss, reason = "a small height")]
        let pixels = font.map_or(14.0, |f| f.height_pixels().clamp(6, 64) as f32);
        let channel = |v: u32| v.min(255);
        let colour = channel(row.text_red()) << 16
            | channel(row.text_green()) << 8
            | channel(row.text_blue());
        let fill = channel(row.background_red()) << 16
            | channel(row.background_green()) << 8
            | channel(row.background_blue());
        let caption = Caption {
            control: position,
            layout: layout_of!(row),
            text: String::new(),
            colour,
            pixels,
            face: face_path(self.strings.as_deref(), font),
            focused: 0,
            scaling: crate::font_size::Scaling::Fixed,
            placing: None,
            shadow: false,
        };
        let opacity = row.background_opacity().clamp(0.0, 1.0);
        let style = self.art.chat_style.get_or_insert((caption, fill, opacity));
        if self.art.chat_bold.is_empty() {
            self.art.chat_bold = bold_face(&style.0.face);
        }
        assert!(!self.art.chat_bold.is_empty(), "the chat's bold is known with its style");
        assert!(self.art.chat_lines.len() <= crate::chat_log::SLOTS, "six lines");
        assert!((6.0..=64.0).contains(&pixels), "a clamped size");
    }

    /// Draws the chat log in the main game form's six chat lines (`crate::chat_log`), moved
    /// down `margin` pixels (`EEUIFMainGame::SetChatTop` 0064fb04: the message label's height and
    /// 5 while a message shows). Each line that shows draws its backing from its left to the end
    /// of its words in the record's colour and opacity, its speaker's name in bold in the
    /// speaker's colour, and its words after it and a 5-pixel gap in the record's colour
    /// (`EEUICChatLine::CopyData` 00640ef1, `DrawTextA` 0064120f). `speaker` gives a speaker's
    /// name and colour. Returns the lines drawn.
    pub fn draw_chat_log(
        &self,
        log: &crate::chat_log::Log,
        (now_ms, margin): (u64, f32),
        speaker: &dyn Fn(crate::chat_log::Speaker) -> (String, u32),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let Some((style, fill, opacity)) = self.art.chat_style.as_ref() else { return 0 };
        let Some((_, first)) = self.art.chat_lines.first() else { return 0 };
        let regular = self.faces.get(&style.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = regular.and_then(|b| view::font::Font::parse(b).ok()) else { return 0 };
        let bold_bytes = self.faces.get(&self.art.chat_bold);
        let bold = bold_bytes.and_then(|b| view::font::Font::parse(b).ok()).unwrap_or(font);
        let parent = self.parent_on(width, height);
        let line = first.pixels(&parent, self.exclusive);
        let size = style.pixels.min((line.bottom - line.top).max(6.0));
        let wide =
            |font: &view::font::Font<'_>, text: &str| -> f32 { font.width(text.chars(), size) };
        let name_width = |who: Option<crate::chat_log::Speaker>| {
            let name = who.map(|w| speaker(w).0).unwrap_or_default();
            if name.is_empty() { 0.0 } else { wide(&bold, &name) + CHAT_GAP }
        };
        let room = line.right - line.left;
        let fits = |who: Option<crate::chat_log::Speaker>, text: &str| -> usize {
            fitting_characters(text, room - name_width(who), &|t| wide(&font, t))
        };
        let slots = log.slots(now_ms, &fits);
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        let ascent = f32::from(font.ascender) * size / f32::from(font.units_per_em) * 0.72;
        let mut drawn = 0u32;
        for ((_, layout), slot) in self.art.chat_lines.iter().zip(&slots) {
            let Some(shown) = slot else { continue };
            let place = layout.pixels(&parent, self.exclusive);
            let (top, bottom) = (place.top + margin, place.bottom + margin);
            let (name, colour) = shown.speaker.map(speaker).unwrap_or_default();
            let words_at = place.left + name_width(shown.speaker);
            let backing = Rectangle {
                left: place.left,
                top,
                right: words_at + wide(&font, &shown.text),
                bottom,
            };
            solid(&mut frame, backing, (*fill, *opacity));
            let baseline = top + (bottom - top + ascent) * 0.5;
            if !name.is_empty() {
                let at = (place.left, baseline);
                view::font::draw_text(&bold, &name, (size, colour), at, &mut frame, &mut scratch);
            }
            let at = (words_at, baseline);
            view::font::draw_text(
                &font,
                &shown.text,
                (size, style.colour),
                at,
                &mut frame,
                &mut scratch,
            );
            drawn += 1;
        }
        assert!(drawn as usize <= crate::chat_log::SLOTS, "six lines at most");
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
        drawn
    }

    /// Draws "GAME PAUSED" flush right in the notice label, as the game shows it while paused
    /// (the label's `text_alignment` is 2, Windows' `DT_RIGHT`). Returns whether it drew.
    pub fn draw_paused(&self, size: (u32, u32), pixels: &mut Canvas<'_>) -> bool {
        let Some(notice) = self.paused.as_ref() else { return false };
        self.draw_coded(notice, &notice.text, Align::Right, size, pixels)
    }

    /// Draws `text` in the same label, the form's win/lose label ("SRMWin/Lose*"): the game's
    /// end says "You are Victorious!" or "You have been Defeated!" there
    /// (`EEUIFMainGame::SetPauseText` 0064eb02). Returns whether it drew.
    pub fn draw_notice(&self, text: &str, size: (u32, u32), pixels: &mut Canvas<'_>) -> bool {
        let Some(notice) = self.paused.as_ref() else { return false };
        assert!(!text.is_empty(), "words to show");
        self.draw_coded(notice, text, Align::Right, size, pixels)
    }

    /// Draws the game clock label with `text` (`crate::clock`), centred as its record's
    /// alignment 1 has it, on a black box of the text's size (`original-waterloo-overview.png`).
    /// Returns whether it drew.
    pub fn draw_clock(&self, text: &str, size: (u32, u32), pixels: &mut Canvas<'_>) -> bool {
        let Some((clock, _)) = self.clock.as_ref() else { return false };
        self.draw_coded(clock, text, Align::Centre, size, pixels)
    }

    /// The word the frame rate follows on the game clock label, when the form has the label.
    pub fn frame_rate_word(&self) -> Option<&str> {
        self.clock.as_ref().map(|(_, word)| word.as_str())
    }

    /// Draws `text` in a label the game fills in code, flush right or left, centred down it; a
    /// label that fits its text draws its background and border behind the text alone.
    fn draw_coded(
        &self,
        label: &Caption,
        text: &str,
        align: Align,
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        self.draw_coded_in(label, (text, label.colour), align, size, pixels)
    }

    /// [`Hud::draw_coded`] in `colour` rather than the record's text colour, as code sets a
    /// label's colour (`GEColor` at its font's `+0x14`).
    fn draw_coded_in(
        &self,
        label: &Caption,
        (text, colour): (&str, u32),
        align: Align,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        assert_eq!(colour >> 24, 0, "a colour without alpha");
        let bytes = self.faces.get(&label.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return false };
        let place = label.layout.pixels(&self.parent_on(width, height), self.exclusive);
        // Sized and placed as the engine sizes and places a text label's line (sections 4.1
        // and 4.2 of `notes/interface.md`); `align` only for a label that is not one.
        #[allow(clippy::cast_precision_loss, reason = "a screen height")]
        let size = label.scaling.pixels(
            (label.pixels, line_height(&font, label.pixels)),
            self.font_room(place),
            height as f32,
        );
        let scale = size / f32::from(font.units_per_em);
        let wide: f32 = font.width(text.chars(), size);
        let left = match (label.placing, align) {
            (Some(placing), _) => placing.left(Self::written(place), wide),
            (None, Align::Left) => place.left,
            (None, Align::Right) => place.right - wide,
            (None, Align::Centre) => (place.left + place.right - wide) * 0.5,
        };
        let at = (left, centred_baseline(&font, size, Self::written(place)));
        let mut frame = pixels.frame(width, height);
        let fitted = label.placing.filter(|p| p.fit).zip(self.coded_backs.get(&label.control));
        if let Some((placing, backing)) = fitted {
            backing.draw(&mut frame, placing.fitted(place, wide, line_height(&font, size)));
        }
        let mut scratch = crate::text_scratch::take();
        let style = (size, colour, label.shadow);
        shadowed_text(&font, text, style, at, &mut frame, &mut scratch);
        assert!(wide >= 0.0 && wide.is_finite(), "a measured width");
        assert!(place.right > place.left, "a label with width");
        assert!(scale > 0.0 && scale.is_finite(), "a positive scale");
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
        true
    }

    /// Draws `text` in the form's label `position` (a number, type 20, or a text label, 15, the
    /// game fills in code), aligned in its record's font and colour. Returns whether the form
    /// has the label.
    pub fn draw_number(
        &self,
        (position, text, align): (u32, &str, Align),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        let Some(label) = self.coded.get(&position) else { return false };
        // A number, or a line the game writes in code (the in-game settings' warning is a
        // sentence), never a page.
        assert!(text.len() < 256, "a line");
        self.draw_coded(label, text, align, size, pixels)
    }

    /// Draws `text` in the form's hidden label `position` as the game shows it in code: on its
    /// record's background and border, or on `filled` at full opacity (the setup screen's
    /// colour labels, `FillLobbyPlayerRow_005cc14a` part 2). Returns whether the form has it.
    pub fn draw_backed_label(
        &self,
        text: (u32, &str),
        filled: Option<u32>,
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        self.draw_backed_label_in(text, (filled, None), size, pixels)
    }

    /// [`Hud::draw_backed_label`] with its text in `coloured` when given, as code colours a
    /// label, else the record's colour.
    pub fn draw_backed_label_in(
        &self,
        (position, text): (u32, &str),
        (filled, coloured): (Option<u32>, Option<u32>),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        let (Some(label), Some(backing)) =
            (self.coded.get(&position), self.coded_backs.get(&position))
        else {
            return false;
        };
        assert!(filled.is_none_or(|c| c >> 24 == 0), "a colour without alpha");
        let place = label.layout.pixels(&self.parent_on(size.0, size.1), self.exclusive);
        let backing =
            filled.map_or(*backing, |colour| Backing { colour, opacity: 1.0, ..*backing });
        backing.draw(&mut pixels.frame(size.0, size.1), place);
        assert!(place.right >= place.left, "a label with a width");
        assert!(coloured.is_none_or(|c| c >> 24 == 0), "a text colour without alpha");
        let colour = coloured.unwrap_or(label.colour);
        text.is_empty() || self.draw_coded_in(label, (text, colour), Align::Left, size, pixels)
    }

    /// A dark backdrop over the form's rectangle, for a form whose dialog the data gives no
    /// backgrounds (the options form): a stand-in until what draws it is read **[guess]**.
    pub fn draw_backdrop(&self, (width, height): (u32, u32), pixels: &mut Canvas<'_>) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let form = self.form_on(width, height);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on screen")]
        let (x0, y0, x1, y1) = (
            form.left as u32,
            form.top as u32,
            (form.right as u32).min(width),
            (form.bottom as u32).min(height),
        );
        if let Some(quads) = pixels.quads.as_deref_mut() {
            // A quarter of the scene and three quarters of the colour that, so weighed, adds
            // the same as software's: within a step of it in each channel.
            let pixels = [x0, y0, x1, y1];
            let shade = Primitive::Rectangle { pixels, colour: 0x0015_150b, alpha: 191 };
            quads.record(shade);
            assert!(x1 <= width && y1 <= height, "on screen");
            return (x1 - x0) * (y1 - y0);
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let at = (y * width + x) as usize;
                // Three quarters dark: the scene shows through faintly.
                pixels[at] = (pixels[at] >> 2) & 0x3f3f_3f3f | 0x0010_1008;
            }
        }
        assert!(x1 >= x0 && y1 >= y0, "the form is not inverted");
        assert!(x1 <= width && y1 <= height, "on screen");
        (x1 - x0) * (y1 - y0)
    }

    /// Where each clickable control that names a sound has its centre on a `width` by `height`
    /// screen, with its position, for the tests that press them.
    #[cfg(test)]
    pub fn sounding_centres(&self, (width, height): (u32, u32)) -> Vec<(u32, (i32, i32))> {
        let parent = self.parent_on(width, height);
        let mut centres = Vec::new();
        for (layout, position) in &self.clickable {
            if self.control_sounds.contains_key(position) && self.control_open(*position) {
                let r = layout.pixels(&parent, self.exclusive);
                #[allow(clippy::cast_possible_truncation, reason = "pixels")]
                centres.push((
                    *position,
                    (((r.left + r.right) / 2.0) as i32, ((r.top + r.bottom) / 2.0) as i32),
                ));
            }
        }
        assert!(centres.len() <= self.clickable.len(), "a centre a control at most");
        centres
    }

    /// Where the standard control at `position` has its centre on a `width` by `height` screen.
    #[cfg(test)]
    pub fn widget_centre(&self, position: u32, (width, height): (u32, u32)) -> Option<(i32, i32)> {
        let parent = self.parent_on(width, height);
        let widget = self.widgets.items().iter().find(|w| w.position == position)?;
        let r = widget.layout.pixels(&parent, self.exclusive);
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let centre = (((r.left + r.right) / 2.0) as i32, ((r.top + r.bottom) / 2.0) as i32);
        assert!(centre.0 >= 0 && centre.1 >= 0, "on the screen");
        Some(centre)
    }

    /// The sounds the presses on the form's controls (buttons, check boxes, radio buttons) have
    /// made since the last call, in order, by base name: each plays as the left button goes down
    /// on its control (`UIButton::ButtonDown` 10064f39).
    pub fn take_press_sounds(&self) -> Vec<String> {
        let taken = std::mem::take(&mut *self.press_sounds.borrow_mut());
        assert!(self.press_sounds.borrow().is_empty(), "taken whole");
        assert!(taken.len() <= crate::interface_sounds::QUEUE_MAX, "a bounded queue");
        taken
    }

    /// The sound a pressed event button plays, by base name.
    pub fn event_sound(&self, event: i32) -> Option<&str> {
        assert!(event >= 0, "events have ids");
        let found = self.event_sounds.get(&event).map(String::as_str);
        assert!(found.is_none_or(|s| !s.is_empty()), "names are words");
        found
    }

    /// The sound a clicked control plays, by base name.
    #[cfg(test)]
    pub fn control_sound(&self, control: u32) -> Option<&str> {
        assert!(control < 1 << 20, "a control position");
        let found = self.control_sounds.get(&control).map(String::as_str);
        assert!(found.is_none_or(|s| !s.is_empty()), "names are words");
        found
    }

    /// Every sound the form's buttons play, by base name.
    pub fn sound_names(&self) -> impl Iterator<Item = &str> {
        assert!(self.event_sounds.len() + self.control_sounds.len() < 1 << 12);
        assert!(self.control_sounds.values().all(|s| !s.is_empty()), "sounds name files");
        self.event_sounds.values().chain(self.control_sounds.values()).map(String::as_str)
    }

    /// Whether the form has backgrounds of its own to draw (else a dialog needs a backdrop).
    pub fn has_backgrounds(&self) -> bool {
        let found =
            self.pieces.iter().any(|p| p.priority != CONTROLS_PRIORITY) || !self.frames.is_empty();
        assert!(found || self.frames.is_empty(), "a frame is a background");
        assert!(found || self.pieces.iter().all(|p| p.priority == CONTROLS_PRIORITY));
        found
    }

    /// Draws every caption centred in its control.
    #[cfg(test)]
    pub fn draw_captions(&self, size: (u32, u32), pixels: &mut Canvas<'_>) -> u32 {
        self.draw_captions_titled(size, pixels, None)
    }

    /// Draws the captions, control `title.0`'s with the text `title.1` in place of its own (the
    /// game fills some captions, such as the briefing's title, with its own text).
    pub fn draw_captions_titled(
        &self,
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
        title: Option<(u32, &str)>,
    ) -> u32 {
        let titles: &[(u32, &str)] = title.as_slice();
        self.draw_captions_with(size, pixels, titles)
    }

    /// As [`Hud::draw_captions_titled`], with the text of any number of captions replaced (the
    /// Civilization Builder fills its name and its points).
    pub fn draw_captions_with(
        &self,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
        titles: &[(u32, &str)],
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        assert!(titles.iter().all(|(c, _)| *c > 0), "a control to retitle");
        let parent = self.parent_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        let mut drawn = 0u32;
        let hidden = self.hidden_captions.borrow();
        let shown = |c: &&Caption| !self.tab_hidden(c.control) && !hidden.contains(&c.control);
        for caption in self.captions.iter().filter(shown) {
            let text = titles
                .iter()
                .find(|(c, _)| *c == caption.control)
                .map_or(caption.text.as_str(), |(_, t)| t);
            drawn += u32::from(self.draw_caption(caption, text, parent, &mut frame, &mut scratch));
        }
        assert!(drawn as usize <= self.captions.len());
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
        drawn
    }

    /// Draws `text` in `caption`'s place and look, as its control's state has it. Returns
    /// whether a face drew it.
    fn draw_caption(
        &self,
        caption: &Caption,
        text: &str,
        parent: Rectangle,
        frame: &mut Frame<'_>,
        scratch: &mut view::font::TextScratch,
    ) -> bool {
        let bytes = self.faces.get(&caption.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return false };
        let place = caption.layout.pixels(&parent, self.exclusive);
        #[allow(clippy::cast_precision_loss, reason = "a screen height")]
        let size = caption.scaling.pixels(
            (caption.pixels, line_height(&font, caption.pixels)),
            self.font_room(place),
            frame.height as f32,
        );
        let wide: f32 = font.width(text.chars(), size);
        let state = self.state_of(caption.control);
        let moved = state.caption_offset();
        let written = Self::written(place);
        let left = caption
            .placing
            .map_or((written.left + written.right - wide) * 0.5, |p| p.left(written, wide));
        let at = (left + moved, centred_baseline(&font, size, written) + moved);
        let colour = if state.highlighted() { caption.focused } else { caption.colour };
        let look = (size, colour, caption.shadow);
        shadowed_text(&font, text, look, at, frame, scratch);
        assert!(size > 0.0, "a size to read");
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
        true
    }

    /// Draws `lines` of text in the form's first caption's face, white, from the left of the
    /// fraction `(x, y)` of the screen downward, `size` pixels high each (tests).
    #[cfg(test)]
    pub fn draw_lines(
        &self,
        lines: &[&str],
        ((x, y), size): ((f32, f32), f32),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        assert!(size > 0.0 && size < 100.0, "a readable size");
        let face = self.captions.first().map_or(SYSTEM_FONT, |c| c.face.as_str());
        let bytes = self.faces.get(face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return 0 };
        let screen = self.parent_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        let left = screen.left + x * (screen.right - screen.left);
        let mut top = screen.top + y * (screen.bottom - screen.top);
        let mut drawn = 0u32;
        for line in lines {
            top += size;
            view::font::draw_text(
                &font,
                line,
                (size, 0x00ff_ffff),
                (left, top),
                &mut frame,
                &mut scratch,
            );
            drawn += 1;
        }
        assert!(drawn as usize == lines.len(), "every line");
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
        drawn
    }

    /// How wide each of `lines` is at `size` pixels high in the form's first caption's face, as
    /// [`Hud::draw_text_in`] lays it; `None` without a face.
    pub fn text_widths(&self, lines: &[&str], size: f32) -> Option<Vec<f32>> {
        assert!(size > 0.0 && size < 100.0, "a readable size");
        let face = self.captions.first().map_or(SYSTEM_FONT, |c| c.face.as_str());
        let bytes = self.faces.get(face).or_else(|| self.faces.get(SYSTEM_FONT));
        let font = bytes.and_then(|b| view::font::Font::parse(b).ok())?;
        let scale = size / f32::from(font.units_per_em);
        let wide = |s: &str| -> f32 { font.width(s.chars(), size) };
        let widths: Vec<f32> = lines.iter().map(|l| wide(l)).collect();
        assert_eq!(widths.len(), lines.len(), "a width a line");
        assert!(scale > 0.0 && scale.is_finite(), "a positive scale");
        assert!(widths.iter().all(|w| w.is_finite() && *w >= 0.0), "widths are lengths");
        Some(widths)
    }

    /// Draws `text` in `place` on a `width × height` frame, `size` pixels high in `colour`, in
    /// the form's first caption's face: four pixels in from the left, or centred across when
    /// `centred`, and centred down. Returns whether a face drew it.
    pub fn draw_text_in(
        &self,
        text: &str,
        place: (Rectangle, bool),
        look: (f32, u32),
        frame: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        let face = self.captions.first().map_or(SYSTEM_FONT, |c| c.face.as_str());
        assert!(!face.is_empty(), "a face to ask for");
        assert!(look.1 <= 0x00ff_ffff, "a plain colour");
        self.draw_text_face((face, text), place, look, frame, pixels)
    }

    /// As [`Hud::draw_text_in`], in the bold of the summary's face.
    pub fn draw_text_bold_in(
        &self,
        text: &str,
        place: (Rectangle, bool),
        look: (f32, u32),
        frame: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        let face = self.art.summary_bold.as_str();
        assert!(face.is_empty() || !self.faces.is_empty(), "its faces were read");
        assert!(look.1 <= 0x00ff_ffff, "a plain colour");
        self.draw_text_face((face, text), place, look, frame, pixels)
    }

    fn draw_text_face(
        &self,
        (face, text): (&str, &str),
        (place, centred): (Rectangle, bool),
        (size, colour): (f32, u32),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        assert!(size > 0.0 && size <= 128.0, "a readable size");
        let bytes = self.faces.get(face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return false };
        let scale = size / f32::from(font.units_per_em);
        let wide: f32 = font.width(text.chars(), size);
        let ascent = f32::from(font.ascender) * scale * 0.72;
        let left = if centred { (place.left + place.right - wide) * 0.5 } else { place.left + 4.0 };
        let at = (left, place.top + (place.bottom - place.top + ascent) * 0.5);
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        view::font::draw_text(&font, text, (size, colour), at, &mut frame, &mut scratch);
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
        assert!(at.0.is_finite() && at.1.is_finite(), "a place on the frame");
        true
    }

    /// The width and height of `text` in the line graph's font (`GEText::ComputeTextExtent`: the
    /// advances, and the font's height); `None` without a graph or its font.
    pub fn graph_extent(&self, text: &str) -> Option<(f32, f32)> {
        let style = self.graph_text.as_ref()?;
        let bytes = self.faces.get(&style.face).or_else(|| self.faces.get(SYSTEM_FONT))?;
        let font = view::font::Font::parse(bytes).ok()?;
        let wide: f32 = font.width(text.chars(), style.pixels);
        let high = line_height(&font, style.pixels);
        assert!(wide >= 0.0 && wide.is_finite(), "a width");
        assert!(high > 0.0, "a line has height");
        Some((wide, high))
    }

    /// Draws `text` in the line graph's font and colour with its cell's top left at `at`
    /// (`UIForm::DrawClippedText`, the text placed at its rectangle's corner), nothing at or
    /// right of `right`. Returns whether it drew.
    pub fn draw_graph_text(
        &self,
        text: &str,
        (at, right): ((f32, f32), f32),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let Some(style) = self.graph_text.as_ref() else { return false };
        let bytes = self.faces.get(&style.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return false };
        let baseline = at.1 + font.line(style.pixels).0;
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        let look = (style.pixels, style.colour, style.shadow);
        shadowed_text_clipped(&font, text, look, (at.0, baseline, right), &mut frame, &mut scratch);
        assert!(baseline.is_finite(), "a place on the frame");
        true
    }

    /// The line graph's backing, drawn over its plot (`graph_back`).
    pub fn graph_backing(&self) -> Option<Backing> {
        self.graph_back
    }

    /// The line graph's text colour, which its grid's lines take too (`UIGraph::CopyData`
    /// lle:10074120 copies the title text's colour to `+0x1bc`).
    pub fn graph_colour(&self) -> Option<u32> {
        self.graph_text.as_ref().map(|s| s.colour)
    }

    /// The help string under the pixel `mouse`, by its index among the form's help strings.
    pub fn tooltip_at(&self, mouse: (i32, i32), (width, height): (u32, u32)) -> Option<usize> {
        let parent = self.parent_on(width, height);
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (px, py) = (mouse.0 as f32 + 0.5, mouse.1 as f32 + 0.5);
        let rows = self.rows_shown.get();
        let found = self.tooltips.iter().position(|help| {
            let r = help.layout.pixels(&parent, self.exclusive);
            px >= r.left
                && px < r.right
                && py >= r.top
                && py < r.bottom
                && rows & (1 << help.row) != 0
                && self.control_open(help.position)
        });
        assert!(found.is_none_or(|i| i < self.tooltips.len()), "an index into the list");
        assert!(mouse.0 >= -1 && mouse.1 >= -1 || found.is_none(), "an unseen mouse is nowhere");
        found
    }

    /// Help string `index`, as [`Hud::tooltip_at`] finds it.
    pub fn help_string(&self, index: usize) -> Option<&str> {
        let found = self.tooltips.get(index).map(|h| h.text.as_str());
        assert!(self.tooltips.len() < 1 << 12, "a form's help strings");
        assert!(found.is_none_or(|t| !t.is_empty()), "help strings have text");
        found
    }

    /// The control help string `index` belongs to, by its position.
    pub fn help_position(&self, index: usize) -> Option<u32> {
        let found = self.tooltips.get(index).map(|h| h.position);
        assert!(found.is_none() == (index >= self.tooltips.len()), "one a help string");
        found
    }

    /// How long the mouse rests on a control before its help string shows, in milliseconds
    /// (`dbuiforms` `+0xf0`, which `UIForm::Init` 10071271 raises from 0 to 1).
    pub fn help_delay(&self) -> u64 {
        let delay = u64::from(self.help_delay.max(1));
        assert!(delay >= 1, "never none");
        assert!(delay <= u64::from(u32::MAX), "as stored");
        delay
    }

    /// Where help string `text` stands when the mouse was at `at` as it showed, its lines and
    /// its font's height; none without the form's help label. The label fits its text
    /// (`UITextLabel::ComputeTextLabelRect` 1007bfb0): 6 pixels wider than its longest line and
    /// a font's height for each; a label of many lines wraps inside the record's width.
    fn help_box(
        &self,
        (text, at): (&str, (i32, i32)),
        (width, height): (u32, u32),
    ) -> Option<(Rectangle, Vec<String>, f32)> {
        let help = self.help.as_ref()?;
        let font = self.face_of(&help.look)?;
        let own = help.look.layout.pixels(&self.parent_on(width, height), self.exclusive);
        #[allow(clippy::cast_precision_loss, reason = "a screen height")]
        let size = help.look.scaling.pixels(
            (help.look.pixels, line_height(&font, help.look.pixels)),
            self.font_room(own),
            height as f32,
        );
        let wide = |t: &str| font.width(t.chars(), size);
        let lines = if help.many_lines {
            crate::stage::wrap(text, (own.right - own.left - 1.0 - LABEL_BAR_ROOM).max(1.0), &wide)
        } else {
            vec![text.replace('\n', " ")]
        };
        let widest = lines.iter().map(|l| wide(l)).fold(0.0f32, f32::max);
        if widest <= 0.0 {
            return None;
        }
        #[allow(clippy::cast_precision_loss, reason = "a few lines")]
        let tall = line_height(&font, size) * lines.len() as f32;
        let form = self.form_on(width, height);
        let fitted = (widest.ceil() + FIT_MARGIN, tall);
        let (left, top) =
            crate::tool_tips::place(fitted, at, (form.right - 1.0, form.bottom - 1.0));
        let area = Rectangle { left, top, right: left + fitted.0, bottom: top + fitted.1 };
        assert!(area.right > area.left && area.bottom > area.top, "a box with room");
        assert!(size > 0.0, "a text size");
        Some((area, lines, size))
    }

    /// Whether the mouse is on the tip with `text` that showed with the mouse at `at`.
    pub fn help_covers(
        &self,
        shown: (&str, (i32, i32)),
        mouse: (i32, i32),
        size: (u32, u32),
    ) -> bool {
        let Some((area, ..)) = self.help_box(shown, size) else { return false };
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (x, y) = (mouse.0 as f32, mouse.1 as f32);
        let covers = x >= area.left && x <= area.right && y >= area.top && y <= area.bottom;
        assert!(!covers || mouse != shown.1 || area.top <= y, "a tip clears the mouse");
        assert!(area.right > area.left, "a box with room");
        covers
    }

    /// Draws `text` as the form's help string, which showed with the mouse at `at`
    /// (`crate::tool_tips`): on the help label's own background, in its font and colour.
    /// Returns the pixels written.
    pub fn draw_help_text(
        &self,
        text: &str,
        at: (i32, i32),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let Some((area, lines, size)) = self.help_box((text, at), (width, height)) else {
            return 0;
        };
        let Some(help) = self.help.as_ref() else { return 0 };
        let Some(font) = self.face_of(&help.look) else { return 0 };
        let row = line_height(&font, size);
        let mut frame = pixels.frame(width, height);
        let written = help.backing.draw(&mut frame, area);
        let mut scratch = crate::text_scratch::take();
        let mut top = area.top;
        for line in &lines {
            let cell = Rectangle { top, bottom: top + row, ..area };
            let place = (area.left + FIT_MARGIN * 0.5 + 1.0, centred_baseline(&font, size, cell));
            let style = (size, help.look.colour, help.look.shadow);
            shadowed_text(&font, line, style, place, &mut frame, &mut scratch);
            top += row;
        }
        assert!(top <= area.bottom + 0.5, "every line in the box");
        assert!(written <= 2 * width * height, "a small box");
        written
    }

    /// The face a control's text is drawn in, or the fallback.
    fn face_of(&self, look: &Caption) -> Option<view::font::Font<'_>> {
        let bytes = self.faces.get(&look.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let font = bytes.and_then(|b| view::font::Font::parse(b).ok());
        assert!(font.is_none() || !self.faces.is_empty(), "a face read");
        assert!(font.as_ref().is_none_or(|f| f.units_per_em > 0), "a font's em");
        font
    }

    /// Keeps a control's help string (`string_table_id`, the control's `+0x8c`, which
    /// `UIControl::GetHelpString` reads for every control), and the form's help label: its
    /// visible label of type 24 or 25, which `UIForm::Open` (10071481) takes for it.
    fn note_help(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
    ) {
        if matches!(row.control_type(), 24 | 25) && row.visible() && self.use_tool_tips {
            self.help = Some(HelpLabel {
                look: self.text_style(row, fonts),
                backing: Backing::of(row),
                many_lines: row.control_type() == 25,
            });
        }
        let mut help = [0u16; 512];
        let length = u32::try_from(row.string_table_id())
            .ok()
            .filter(|id| *id > 0 && (row.visible() || SHOWN_IN_CODE.contains(&position)))
            .zip(self.strings.as_deref())
            .and_then(|(id, dll)| db::strings::string(dll, id, &mut help).ok())
            .filter(|n| *n > 0);
        let Some(length) = length else { return };
        // A diplomacy row's number ends its controls' names.
        let digits = row.name().iter().rev().take_while(|c| c.is_ascii_digit()).count();
        let number = core::str::from_utf8(&row.name()[row.name().len() - digits..]).ok();
        let number = number.filter(|_| row.form_id() == DIPLOMACY_FORM);
        self.tooltips.push(Help {
            layout: layout_of!(row),
            position,
            group: row.group_id(),
            row: number.and_then(|n| n.parse().ok()).filter(|n| *n < 32).unwrap_or(0),
            text: String::from_utf16_lossy(&help[..length]),
        });
        // The mouse finds the highest group's control first (`UpdateMouseLocation` 10072caf).
        self.tooltips.sort_by_key(|h| core::cmp::Reverse(h.group));
        assert!(self.tooltips.iter().all(|h| !h.text.is_empty()), "help strings have text");
        assert!(self.tooltips.len() < 1 << 12, "a form's controls");
    }

    /// Records the event a pressed control raises (`dbuicontrolevents`), its sound, and its
    /// sub-panel group.
    fn note_button(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        events: &[(i32, i32)],
        group: Option<u8>,
    ) {
        let Some((_, event)) =
            events.iter().find(|(control, _)| u32::try_from(*control) == Ok(position))
        else {
            return;
        };
        self.buttons.push((layout_of!(row), *event, position));
        if let Some(g) = group {
            self.event_groups.insert(*event, g);
        }
        let sound = world_builder::files::base(row.sound_file());
        if !sound.is_empty() {
            self.event_sounds.insert(*event, sound);
        }
        assert!(self.buttons.iter().any(|(_, e, _)| e == event), "the button is recorded");
        assert!(group.is_none_or(|g| self.event_groups.get(event) == Some(&g)), "its group");
    }

    /// Records which sub-panel a control belongs to, if any; returns it.
    fn note_group(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        form_id: i32,
    ) -> Option<u8> {
        let group = sub_panel(row.group_id());
        if let (Some(g), true) = (group, row.form_id() == form_id) {
            self.control_groups.insert(position, g);
        }
        assert!(group.is_none() || row.group_id() >= 8, "a sub-panel's group");
        assert!(self.control_groups.len() < 1 << 12, "a bounded table");
        group
    }

    /// Records a command panel square (type 1000, `dbuicontrols` 700..795) by its slot.
    fn note_square(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
    ) {
        if row.control_type() != 1000 || !GRID.contains(&position) {
            return;
        }
        if self.art.square_style.is_none() {
            self.art.square_style = Some(text_style(row, fonts, self.strings.as_deref()));
        }
        let slot = u8::try_from(position - GRID.start).expect("96 squares");
        assert!(!self.grid.iter().any(|(s, _)| *s == slot), "one control per square");
        self.grid.push((slot, layout_of!(row)));
        assert!(self.grid.len() <= 96, "a square per slot");
        assert!(slot < 96, "on the grid");
    }

    /// Keeps the command squares' bevel textures: the first Train/Research button's and the
    /// first Action button's record (type 1000) normal texture and region.
    fn note_bevel(
        &mut self,
        root: &std::path::Path,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) {
        let action = ACTION_BUTTONS.contains(&row.control_id());
        if row.control_type() != 1000 || !(action || GRID.contains(&position)) {
            return;
        }
        let kept = if action { self.art.action_bevel } else { self.art.square_bevel };
        let name = world_builder::files::base(row.normal_texture_file());
        if kept.is_some() || name.is_empty() {
            return;
        }
        let Some(picture) = self.picture_for(root, name, by_name) else { return };
        let bevel = Some((picture, normal_source(row), row.normal_has_alpha()));
        let pressed = self.pressed_bevel(root, row, by_name);
        if action {
            self.art.action_bevel = bevel;
            self.art.action_bevel_pressed = pressed;
        } else {
            self.art.square_bevel = bevel;
            self.art.square_bevel_pressed = pressed;
        }
        assert!(picture < self.pictures.len(), "a loaded bevel");
        assert!(self.art.action_bevel.is_some() || self.art.square_bevel.is_some(), "kept");
    }

    /// Records an upgrade button or its text, by the number in its name.
    fn note_upgrade(&mut self, row: &db::generated::dbuicontrols::Row<'_>, fonts: &db::Table<'_>) {
        let name = row.name();
        let channel = |v: u32| v.min(255);
        let style = self.upgrade_style.get_or_insert_with(UpgradeStyle::default);
        let (text, rest) = if let Some(rest) = name.strip_prefix(b"SRMUpgrade Button ") {
            if row.control_type() != 1005 {
                return;
            }
            style.fill = channel(row.background_red()) << 16
                | channel(row.background_green()) << 8
                | channel(row.background_blue());
            style.opacity = row.background_opacity().clamp(0.0, 1.0);
            style.border =
                u32::try_from(row.border_thickness_pixels().clamp(0, 8)).expect("clamped");
            (None, rest)
        } else if let Some(rest) = name.strip_prefix(b"SRMUpgrade Text ") {
            (Some(self.text_style(row, fonts)), rest)
        } else {
            return;
        };
        let Some(number) = rest.first().filter(|d| (b'1'..=b'9').contains(d)) else { return };
        let index = number - b'1';
        assert!(index < 9, "buttons 1 to 9");
        match text {
            Some(text) if !self.upgrade_texts.iter().any(|(i, _)| *i == index) => {
                self.upgrade_texts.push((index, text));
            }
            None if !self.upgrade_buttons.iter().any(|(i, _)| *i == index) => {
                self.upgrade_buttons.push((index, layout_of!(row)));
            }
            _ => {}
        }
        assert!(self.upgrade_buttons.len() <= 9, "nine buttons");
        assert!(self.upgrade_texts.len() <= 9, "nine texts");
    }

    /// The upgrade button a click in `events` landed on, and whether it was the left button:
    /// a press and its release on the same one (`EEUIBUpgrade::MouseRButtonDown` 006409a4,
    /// `MouseRButtonUp` 006409bb, and `UIButton`'s own for the left).
    pub fn upgrade_clicked(
        &self,
        events: &[platform::Event],
        (width, height): (u32, u32),
    ) -> Option<(u8, bool)> {
        let parent = self.parent_on(width, height);
        let places = self.upgrade_buttons.iter();
        let places = places.map(|(i, l)| (*i, l.pixels(&parent, self.exclusive)));
        let found = button_pressed(&self.art.upgrade_press, places, events);
        assert!(found.is_none_or(|(i, _)| i < 9), "one of nine");
        assert!(self.upgrade_buttons.len() <= 9, "nine buttons");
        found
    }

    /// Draws the filled upgrade buttons: a bevelled square with the stat's label, darkened
    /// when dimmed, and the text control beside it.
    pub fn draw_upgrades(
        &self,
        buttons: &[UpgradeButton],
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let parent = self.parent_on(width, height);
        let mut drawn = 0u32;
        for button in buttons {
            let Some((_, layout)) = self.upgrade_buttons.iter().find(|(i, _)| *i == button.index)
            else {
                continue;
            };
            let place = layout.pixels(&parent, self.exclusive);
            let icon = self.box_icon(button);
            if let Some((picture, source)) = icon {
                let (w, h, texels) = &self.pictures[picture];
                let picture = Picture { width: *w, height: *h, texels };
                let mut frame = pixels.frame(width, height);
                // The button's own background and border (`UIButton` at rest: its record's
                // white at 0.15, a raised one-pixel bevel), the stat's bitmap inside. A dimmed
                // button has neither: `EEUIBUpgrade::ApplyDimmed_00640aa3` sets its opacity and
                // border to 0, and back to 0.15 and 1 when it brightens.
                let style = self.upgrade_style.as_ref().filter(|_| !button.dimmed);
                let (fill, opacity, border) =
                    style.map_or((0, 0.0, 0), |s| (s.fill, s.opacity, s.border));
                solid(&mut frame, within(place), (fill, opacity));
                #[allow(clippy::cast_precision_loss, reason = "a thin border")]
                let inset = border as f32;
                let inner = Rectangle {
                    left: place.left + inset,
                    top: place.top + inset,
                    right: place.right - inset,
                    bottom: place.bottom - inset,
                };
                view::interface::blit(&mut frame, (inner, inner), picture, source, true);
                // Held, it is sunk while the mouse is over it, unless dimmed
                // (`EEUIBUpgrade::ButtonDown` 006402ba, `MouseOver` 0064097a: both state 2).
                let held = self.art.upgrade_press.get() == Some((button.index, true));
                faint_bevel(&mut frame, place, (border, opacity), !held);
            } else {
                let mut frame = pixels.frame(width, height);
                solid(&mut frame, place, (0x0020_2830, 1.0));
                bevel(&mut frame, place, 1, false);
                self.draw_in(place, button.label, (width, height), pixels);
            }
            if button.dimmed && icon.is_none() {
                let mut frame = pixels.frame(width, height);
                solid(&mut frame, place, (0, 0.6));
            }
            // The buttons are `EEUIFMGAttribute`s (type 1005, 00650fea), which write the levels
            // queued behind the head (`CopyData` 0065111f, `DrawTextA` 00651190).
            let status = self.art.status[2].as_ref();
            if let (true, Some(status)) = (button.queued > 0, status) {
                let border = self.upgrade_style.as_ref().map_or(1, |s| s.border);
                let style = self.count_style(status);
                let mut frame = pixels.frame(width, height);
                let text = button.queued.to_string();
                self.draw_styled(inset(place, border), &text, &style, &mut frame);
            }
            // Its text ("SRMUpgrade Text N") is a text label over the button's lower edge,
            // sized and placed as every label is.
            if let Some((_, text)) = self.upgrade_texts.iter().find(|(i, _)| *i == button.index) {
                self.draw_coded(text, &button.text, Align::Centre, (width, height), pixels);
            }
            drawn += 1;
        }
        assert!(drawn as usize <= buttons.len(), "a square per button at most");
        assert!(buttons.iter().all(|b| b.index < 9), "nine buttons");
        assert!(self.upgrade_texts.len() <= 9, "nine texts");
        drawn
    }

    /// The picture and region an upgrade button shows (`InitUpgradeIconSources_0065329b`): a
    /// carried resource's, a transport's room (row 46, the garrison's picture), or its stat's.
    fn box_icon(&self, button: &UpgradeButton) -> Option<(usize, Rectangle)> {
        let icon = match (button.resource, button.stat) {
            (Some(resource), _) => self.art.resource_icons.zip(resource_icon(resource)),
            (None, game::upgrades::TRANSPORT_CAPACITY) => {
                self.art.heart.map(|p| (p, GAUGE_ICONS[3]))
            }
            (None, stat) => self.art.stat_icons.zip(stat_icon(stat)),
        };
        assert!(icon.is_none_or(|(p, _)| p < self.pictures.len()), "a loaded picture");
        assert!(icon.is_none_or(|(_, r)| r.right > r.left && r.bottom > r.top), "a region");
        icon
    }

    /// Draws `text` inside `place` in `style`, from its top left, as a square's queue count
    /// (`EEUIFMGStatusButton::DrawTextA` 00657b7a: the button's own text, flush left by its
    /// record; the top edge is **[likely]**), with the font's shadow under it when it has one.
    fn draw_styled(
        &self,
        place: Rectangle,
        text: &str,
        style: &UpgradeStyle,
        frame: &mut Frame<'_>,
    ) -> bool {
        let bytes = self.faces.get(&style.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return false };
        let size = style.pixels.clamp(6.0, 64.0);
        let scale = size / f32::from(font.units_per_em);
        let ascent = f32::from(font.ascender) * scale * 0.72;
        let at = (place.left, place.top + ascent);
        let colour = if style.colour == 0 { 0x00ff_ffff } else { style.colour };
        let mut scratch = crate::text_scratch::take();
        if style.shadow {
            let below = (at.0 + 1.0, at.1 + 1.0);
            view::font::draw_text(&font, text, (size, 0), below, frame, &mut scratch);
        }
        view::font::draw_text(&font, text, (size, colour), at, frame, &mut scratch);
        assert!((6.0..=64.0).contains(&size), "a readable size");
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
        true
    }

    /// The picture and region a textured control (by `dbuicontrols` position) draws at rest or
    /// `held`: the stance and formation buttons' own bitmaps, which the Set Unit Behavior and
    /// Set Formation commands take (`notes/command_panel.md` 2.1 step 3). A control without a
    /// pressed bitmap keeps its resting one.
    fn control_look(&self, control: u32, held: bool) -> Option<(usize, Rectangle, bool)> {
        let piece = self.pieces.iter().find(|p| p.control == Some(control))?;
        let rest = (piece.picture, piece.source, piece.alpha);
        let look = piece.pressed.filter(|_| held).unwrap_or(rest);
        assert!(look.0 < self.pictures.len(), "a loaded picture");
        assert!(held || look == rest, "its resting bitmap");
        Some(look)
    }

    /// Draws one line of `text` in white inside `place`, sized to its height.
    fn draw_in(
        &self,
        place: Rectangle,
        text: &str,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) {
        let face = self.captions.first().map_or(SYSTEM_FONT, |c| c.face.as_str());
        let bytes = self.faces.get(face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return };
        let size = ((place.bottom - place.top) * 0.6).clamp(6.0, 40.0);
        assert!(size <= 40.0, "a bounded size");
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        let baseline = place.top + (place.bottom - place.top + size) * 0.5;
        view::font::draw_text(
            &font,
            text,
            (size, 0x00ff_ffff),
            (place.left + 2.0, baseline),
            &mut frame,
            &mut scratch,
        );
        assert!(size >= 6.0, "a readable size");
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
    }

    /// Records a control the game fills: a text area (type 16), a list (type 22), or a
    /// diplomacy row's part (`D Player Name Label N`, `D Current Relationship Label N`,
    /// `D Allied Check Box N`, `D Civ Name Label N`, for N from 2).
    fn note_filled(&mut self, row: &db::generated::dbuicontrols::Row<'_>, fonts: &db::Table<'_>) {
        // The play campaign form's description is the one scrolling label (type 25) the menus
        // fill as a text area.
        let described =
            row.control_type() == 25 && row.form_id() == crate::menus::PLAY_CAMPAIGN_FORM;
        if (row.control_type() == 16 || described) && row.visible() {
            let style = self.text_style(row, fonts);
            self.text_areas.push((layout_of!(row), style));
            self.text_backing.get_or_insert(Backing::of(row));
        }
        // A hidden text area the game shows in code is drawn as a line too: the settings
        // screen's warning over a game (`crate::settings_screen::IN_GAME_WARNING`).
        let shown_in_code = row.control_type() == 16 && !row.visible();
        if (matches!(row.control_type(), 15 | 20) && row.visible()) || shown_in_code {
            let position = u32::try_from(row.control_id()).unwrap_or(u32::MAX);
            let label = self.coded_label(row, position, fonts, String::new());
            self.coded.insert(position, label);
        }
        // The setup screen's hidden labels: what a person who may not change a control sees in
        // its place (`FillLobbyPlayerRow_005cc14a`, `SetLobbyControlsFromOptions_005cd0f3`).
        let position = u32::try_from(row.control_id()).unwrap_or(u32::MAX);
        let shown = row.visible() && position != crate::lobby::EPOCH_END_LABEL;
        if row.form_id() == crate::lobby::SETUP_FORM && row.control_type() == 15 && !shown {
            let label = self.coded_label(row, position, fonts, String::new());
            self.coded.insert(position, label);
            self.coded_backs.insert(position, Backing::of(row));
        }
        // File lists (22) and the lists the game fills (9: the campaign screen's scenarios).
        if matches!(row.control_type(), 9 | 22) && row.visible() && row.group_id() == 0 {
            self.lists.push(layout_of!(row));
            self.list_backing.get_or_insert(Backing::of(row));
        }
        // The Civilization Builder's bonus lists (`EECBUIListBox`): a form holds two, so each is
        // found by its position, as a tab's list is.
        if row.control_type() == crate::widgets::CIVILIZATION_LIST && row.visible() {
            let position = u32::try_from(row.control_id()).unwrap_or(u32::MAX);
            self.lists.push(layout_of!(row));
            self.tab_lists.push((position, layout_of!(row)));
            self.bonus_backs.push((position, Backing::of(row)));
        }
        if row.control_type() == 9 && row.visible() && row.group_id() > 0 {
            let position = u32::try_from(row.control_id()).unwrap_or(u32::MAX);
            self.tab_lists.push((position, layout_of!(row)));
        }
        const PARTS: [&[u8]; ROW_PARTS] = [
            b"D Player Name Label ",
            b"D Current Relationship Label ",
            b"D Allied Check Box ",
            b"D Civ Name Label ",
            b"D Food Button ",
            b"D Wood Button ",
            b"D Stone Button ",
            b"D Gold Button ",
            b"D Iron Button ",
            b"D Custom Chat Checkbox ",
        ];
        let name = row.name();
        if let Some(part) = OWN_LABELS.iter().position(|n| *n == name) {
            self.own_row[part] = Some((layout_of!(row), self.text_style(row, fonts)));
            self.label_backings.insert((1, part), Backing::of(row));
        }
        for (part, prefix) in PARTS.iter().enumerate() {
            let Some(rest) = name.strip_prefix(*prefix) else { continue };
            let digits: Vec<u8> = rest.iter().copied().take_while(u8::is_ascii_digit).collect();
            let Some(number) =
                core::str::from_utf8(&digits).ok().and_then(|d| d.parse::<u32>().ok())
            else {
                continue;
            };
            self.player_rows.entry(number).or_insert([None; ROW_PARTS])[part] =
                Some(layout_of!(row));
            let style = self.text_style(row, fonts);
            self.row_styles.insert((number, part), style);
            self.label_backings.insert((number, part), Backing::of(row));
        }
        assert!(self.player_rows.len() <= 32, "a row per player at most");
        assert!(self.player_rows.keys().all(|n| *n >= 2), "rows from 2");
        assert!(self.player_rows.values().all(|p| p.iter().any(Option::is_some)), "a part each");
    }

    /// Keeps a status bitmap's place by its row, and loads `textures\Network` in the two
    /// colours the form's opening gives it.
    fn note_status_bitmap(
        &mut self,
        root: &std::path::Path,
        row: &db::generated::dbuicontrols::Row<'_>,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) {
        let name = row.name();
        let number = if name == b"D Player's Status Bitmap" {
            Some(1)
        } else {
            name.strip_prefix(b"D Player Status Bitmap ")
                .and_then(|d| core::str::from_utf8(d).ok())
                .and_then(|d| d.trim().parse::<u32>().ok())
        };
        let Some(number) = number.filter(|n| *n <= 16) else { return };
        self.status_bitmaps.insert(number, layout_of!(row));
        if self.status_picture.is_none() {
            let texture = world_builder::files::base(row.normal_texture_file());
            let opacity = row.background_opacity().clamp(0.0, 1.0);
            let base = self.picture_for(root, texture, by_name);
            self.status_picture = base.map(|b| (b, opacity));
        }
        assert!(self.status_bitmaps.len() <= 16, "the person's and fifteen others");
        assert!(by_name.len() == self.pictures.len(), "one picture per name");
    }

    /// Keeps a player lag bitmap ("SRMPlayerLag Bitmap 01" to "08") of the main game form: its
    /// place, its texture's region and its look, for [`Hud::draw_lag_icons`].
    fn note_lag_bitmap(
        &mut self,
        root: &std::path::Path,
        row: &db::generated::dbuicontrols::Row<'_>,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) {
        let number = row
            .name()
            .strip_prefix(b"SRMPlayerLag Bitmap ")
            .and_then(|d| core::str::from_utf8(d).ok())
            .and_then(|d| d.trim().parse::<u32>().ok())
            .filter(|n| (1..=8).contains(n));
        let Some(number) = number else { return };
        let texture = world_builder::files::base(row.normal_texture_file());
        let Some(picture) = self.picture_for(root, texture, by_name) else { return };
        let look = (layout_of!(row), picture, normal_source(row), row.normal_has_alpha());
        self.lag_bitmaps.insert(number, look);
        assert!(self.lag_bitmaps.len() <= 8, "eight lag bitmaps");
        assert!(picture < self.pictures.len(), "a loaded picture");
    }

    /// Draws the main game form's lag icons for the lagging mask `lagging`
    /// (`crate::form_update::lag_icons`, 0064fd4e): each shown bitmap its texture tinted by its
    /// player's colour (`colours`, `+0x438`). Returns the icons drawn.
    pub fn draw_lag_icons(
        &self,
        lagging: u16,
        colours: &[[u8; 3]],
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let shown = crate::form_update::lag_icons(lagging);
        if shown.is_empty() {
            return 0;
        }
        let parent = self.parent_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut drawn = 0u32;
        for (player, number) in shown {
            let Some((layout, picture, source, alpha)) = self.lag_bitmaps.get(&number) else {
                continue;
            };
            let colour = colours.get(usize::from(player)).copied().unwrap_or([255; 3]);
            let tint = colour.map(|c| f32::from(c) / 255.0);
            let (w, h, texels) = &self.pictures[*picture];
            let texels: Vec<u32> = texels.iter().map(|t| tinted(*t, tint)).collect();
            let picture = Picture { width: *w, height: *h, texels: &texels };
            let place = layout.pixels(&parent, self.exclusive);
            view::interface::blit(&mut frame, (place, place), picture, *source, *alpha);
            drawn += 1;
        }
        assert!(drawn <= 8, "eight icons at most");
        drawn
    }

    /// The other players' rows, in slot order from 1 without the person's, numbered from 2 as
    /// the form's opening fills them (`EEUIEDSOpen` 005c3a3a: one row a slot of the game, the
    /// person's skipped), each with whether its controls show: a player out of the game
    /// (`+0x467`) or defeated (result 2), or a human who left (`+0x464` at −1, kept as `resigned`), keeps
    /// only its status bitmap.
    fn all_rows(&self, world: &game::world::World<'_>, player: u8) -> Vec<(u32, u8, bool)> {
        let others = (1..game::world::PLAYER_COUNT_MAX)
            .filter_map(|s| u8::try_from(s).ok())
            .filter(|s| *s != player)
            .filter_map(|s| {
                world
                    .player(s)
                    .map(|p| (s, !p.defeated && !p.lost && !(p.resigned && world.is_human(s))))
            });
        let rows: Vec<(u32, u8, bool)> =
            (2u32..).zip(others).map(|(n, (s, shown))| (n, s, shown)).collect();
        assert!(rows.iter().all(|(_, s, _)| *s != player && *s != 0), "only other players");
        assert!(rows.windows(2).all(|w| w[0].1 < w[1].1 && w[0].0 < w[1].0), "in slot order");
        assert!(rows.len() < 16, "fifteen others at most");
        rows
    }

    /// The other players' rows whose controls show, with their parts' records.
    fn rows_for(&self, world: &game::world::World<'_>, player: u8) -> Vec<(u32, u8)> {
        let rows: Vec<(u32, u8)> = self
            .all_rows(world, player)
            .into_iter()
            .filter(|(n, _, shown)| *shown && self.player_rows.contains_key(n))
            .map(|(n, s, _)| (n, s))
            .collect();
        assert!(rows.iter().all(|(_, s)| *s != player && *s != 0), "only other players");
        assert!(rows.len() <= self.player_rows.len(), "a row each");
        rows
    }

    /// Draws the diplomacy form's status bitmaps and the person's own row (`EEUIEDSOpen`
    /// 005c3a3a): each row's bitmap the region of `textures\Network` its player's state picks
    /// (`STATUS_IN` and the rest) in its colour (`STATUS_TINTS`), the person's name and
    /// civilization, and the five stock labels from `stock` (the stockpile as the form opened,
    /// moved by the tributes set, `crate::tributes`), in the player's colour (`+0x438`), as
    /// every row's texts. Returns the bitmaps drawn.
    pub fn draw_diplomacy_status(
        &self,
        (world, player): (&game::world::World<'_>, u8),
        (labels, stock, colours): (&crate::sim::Labels, [i32; 5], &[[u8; 3]]),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let parent = self.parent_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        let mut drawn = 0u32;
        let Some(own) = world.player(player) else { return 0 };
        let own_region = if own.lost {
            STATUS_DEFEATED
        } else if own.defeated {
            STATUS_OUT
        } else {
            STATUS_IN
        };
        let mut bitmaps = vec![(1u32, own_region, 0usize)];
        for (number, slot, _) in self.all_rows(world, player) {
            let Some(other) = world.player(slot) else { continue };
            let human = world.is_human(slot);
            let region = status_region(human, (other.lost, other.resigned, other.defeated));
            assert!(region[0] < region[1], "a region of the texture");
            bitmaps.push((number, region, usize::from(!human)));
        }
        for (number, [u0, u1], tint) in bitmaps {
            let (Some(layout), Some((picture, opacity))) =
                (self.status_bitmaps.get(&number), self.status_picture)
            else {
                continue;
            };
            let (w, h, texels) = &self.pictures[picture];
            let picture = Picture { width: *w, height: *h, texels };
            #[allow(clippy::cast_precision_loss, reason = "texture sizes")]
            let (tw, th) = (*w as f32, *h as f32);
            let source =
                Rectangle { left: u0 * tw, top: 0.0, right: u1 * tw, bottom: STATUS_V * th };
            let place = layout.pixels(&parent, self.exclusive);
            // The colour is the bitmap's background (`SetBgColor`), behind the cell.
            solid(&mut frame, place, (STATUS_TINTS[tint], opacity));
            view::interface::blit(&mut frame, (place, place), picture, source, true);
            drawn += 1;
        }
        let colour = colour_word(colours.get(usize::from(player)).copied().unwrap_or([255; 3]));
        let (name, civilization) = labels.get(&player).cloned().unwrap_or_default();
        let mut texts = vec![name, civilization];
        texts.extend(stock.iter().map(ToString::to_string));
        for (part, text) in texts.iter().enumerate() {
            let Some((layout, style)) = self.own_row[part].as_ref() else { continue };
            let place = layout.pixels(&parent, self.exclusive);
            let look = Caption { colour, ..style.clone() };
            if let Some(backing) = self.label_backings.get(&(1, part)) {
                backing.draw(&mut frame, place);
            }
            self.draw_line_in(&mut frame, (&look, place), text, &mut scratch);
        }
        assert!(drawn <= 16, "a bitmap a row");
        assert!(texts.len() == OWN_PARTS, "the person's seven labels");
        drawn
    }

    /// Draws the diplomacy rows for `player`: each other player's name, civilization and its
    /// stance toward `player` (the other's `+0x9e4[person]`, `EEUIEDSOpen` 005c3a3a picks
    /// 0x7349 or 0x734a by it) in its colour (`colours`, `+0x438`), a check box ticked while
    /// `player` is not at war with it, or as the person has changed it (`allied`), and the
    /// custom chat box ticked while the person's chat reaches it (`chat`: the custom
    /// recipients, a bit each, and the boxes changed). Returns how many rows.
    pub fn draw_diplomacy(
        &self,
        (world, player): (&game::world::World<'_>, u8),
        (allied, labels, colours): (
            &std::collections::BTreeMap<u8, bool>,
            &crate::sim::Labels,
            &[[u8; 3]],
        ),
        chat: (u32, &std::collections::BTreeMap<u8, bool>),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let parent = self.parent_on(width, height);
        let mut scratch = crate::text_scratch::take();
        let mut frame = pixels.frame(width, height);
        let rows = self.rows_for(world, player);
        // The controls outside the rows (bit 0) and the person's own row (1) always show.
        self.rows_shown.set(rows.iter().fold(3, |mask, (n, _)| mask | 1 << (n % 32)));
        for (number, slot) in &rows {
            let [name, relation, check, civilization, ..] = self.player_rows[number];
            let war = world.at_war(player, *slot);
            let (named, civ) = labels.get(slot).cloned().unwrap_or_default();
            let named = if named.is_empty() { format!("Player {slot}") } else { named };
            let stance = self.stance_words[usize::from(world.at_war(*slot, player))].clone();
            let colour = colours.get(usize::from(*slot)).copied().map(colour_word);
            let texts = [(0, name, named), (1, relation, stance), (3, civilization, civ)];
            for (part, layout, text) in texts {
                let (Some(layout), Some(style)) = (layout, self.row_styles.get(&(*number, part)))
                else {
                    continue;
                };
                let place = layout.pixels(&parent, self.exclusive);
                let look = Caption { colour: colour.unwrap_or(style.colour), ..style.clone() };
                if let Some(backing) = self.label_backings.get(&(*number, part)) {
                    backing.draw(&mut frame, place);
                }
                self.draw_line_in(&mut frame, (&look, place), &text, &mut scratch);
            }
            if let Some(check) = check {
                // The allied box is a check box (type 2, scaled): its atlas cell for its check.
                let place = check.pixels(&parent, self.exclusive);
                let ticked = allied.get(slot).copied().unwrap_or(!war);
                self.widgets.draw_check(&mut frame, place, (ticked, false), (0, true));
            }
            // A computer player's row has no chat box.
            let chat_box = self.player_rows[number][CHAT_BOX].filter(|_| world.is_human(*slot));
            if let Some(chat_box) = chat_box {
                let place = chat_box.pixels(&parent, self.exclusive);
                let custom = chat.0 & (1 << slot) != 0;
                let ticked = chat.1.get(slot).copied().unwrap_or(custom);
                self.widgets.draw_check(&mut frame, place, (ticked, false), (0, true));
            }
        }
        assert!(rows.len() < 17, "fifteen others at most");
        assert!(!allied.contains_key(&player), "no box of one's own");
        assert!(rows.iter().all(|(n, _)| self.player_rows.contains_key(n)), "rows with parts");
        u32::try_from(rows.len()).expect("a few rows")
    }

    /// Draws each other player's tribute buttons (food, wood, stone, gold, iron) with the
    /// amount the person has set on it (`tributes`, by player slot and resource), captioned in
    /// the row's player colour (`colours`, `+0x438`) as the form's opening sets every text of
    /// the row (`EEUIEDSOpen` 005c3a3a); returns the buttons drawn.
    pub fn draw_tributes(
        &self,
        (world, player): (&game::world::World<'_>, u8),
        tributes: &std::collections::BTreeMap<(u8, u8), u32>,
        colours: &[[u8; 3]],
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let parent = self.parent_on(width, height);
        let mut scratch = crate::text_scratch::take();
        let mut frame = pixels.frame(width, height);
        let mut drawn = 0u32;
        for (number, slot) in self.rows_for(world, player) {
            let colour = colours.get(usize::from(slot)).copied().map(colour_word);
            let buttons = TRIBUTE_RESOURCES.iter().zip(&self.player_rows[&number][4..CHAT_BOX]);
            for (part, (resource, button)) in (4usize..).zip(buttons) {
                let Some(button) = button else { continue };
                let place = button.pixels(&parent, self.exclusive);
                solid(&mut frame, place, (0x0010_1010, 1.0));
                bevel(&mut frame, place, 1, false);
                let amount = tributes.get(&(slot, *resource)).copied().unwrap_or(0);
                if let Some(style) = self.row_styles.get(&(number, part)) {
                    let text = amount.to_string();
                    let look = Caption { colour: colour.unwrap_or(style.colour), ..style.clone() };
                    self.draw_line_in(&mut frame, (&look, place), &text, &mut scratch);
                }
                drawn += 1;
            }
        }
        assert!(drawn <= 16 * 5, "five buttons for each other player");
        assert!(tributes.keys().all(|(s, _)| *s != player), "no tribute to oneself");
        assert!(tributes.values().all(|a| *a <= 99_999), "five digits a button");
        drawn
    }

    /// The other player and resource whose tribute button a click in `events` landed on, and
    /// whether it was the left button (more) or the right (less).
    pub fn tribute_clicked(
        &self,
        events: &[platform::Event],
        (world, player): (&game::world::World<'_>, u8),
        (width, height): (u32, u32),
    ) -> Option<(u8, u8, bool)> {
        let parent = self.parent_on(width, height);
        let rows = self.rows_for(world, player);
        let mut found = None;
        for event in events {
            let platform::Event::MouseUp { button, x, y } = *event else { continue };
            if button == platform::Button::Middle {
                continue; // The middle button grabs the view; only left and right click here.
            }
            let left = button == platform::Button::Left;
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            for (number, slot) in &rows {
                let parts = &self.player_rows[number][4..CHAT_BOX];
                for (resource, part) in TRIBUTE_RESOURCES.iter().zip(parts) {
                    let Some(part) = part else { continue };
                    let r = part.pixels(&parent, self.exclusive);
                    if px >= r.left && px < r.right && py >= r.top && py < r.bottom {
                        found = Some((*slot, *resource, left));
                    }
                }
            }
        }
        assert!(found.is_none_or(|(s, _, _)| s != player), "never oneself");
        assert!(found.is_none_or(|(_, r, _)| TRIBUTE_RESOURCES.contains(&r)), "a resource");
        assert!(rows.len() <= self.player_rows.len(), "a row per player at most");
        assert!(found.is_none_or(|(s, _, _)| world.player(s).is_some()), "a player in the game");
        found
    }

    /// Opens sub-panel `group` (`STANCES` or `FORMATIONS`), or closes them with 0. The briefing's
    /// Map page and the lobby's pictures are groups of their forms' backgrounds, shown the same
    /// way.
    pub fn open_group(&self, group: u8) {
        assert!(
            group == 0
                || group == STANCES
                || group == FORMATIONS
                || group == BRIEFING_MAP_GROUP
                || crate::lobby::BACKGROUND_GROUPS.contains(&group),
            "a sub-panel or none"
        );
        self.open_group.set(group);
        assert_eq!(self.open_group.get(), group, "opened");
    }

    /// Adds the form's backgrounds and controls from their records, then settles what they
    /// share (`add_backgrounds`, `add_controls`, `settle`), sharing names between them.
    fn add_records(&mut self, root: &std::path::Path, form_id: i32) -> Result<(), String> {
        let mut by_name = std::collections::BTreeMap::new();
        self.add_backgrounds(root, form_id, &mut by_name)?;
        self.add_controls(root, form_id, &mut by_name)?;
        self.settle(root, form_id, &mut by_name)?;
        assert!(self.pieces.len() + self.regions.len() <= 1 << 12, "a bounded form");
        assert!(self.grid.len() <= 96, "a square per slot at most");
        Ok(())
    }

    /// Follows the panel's unit (`unit`, none without one) once an interface update: when it
    /// changes or goes, the behaviour and formation sub-panels close, as the main group's update
    /// hides both (entity groups disabled, backgrounds 0x97 and 0x98 hidden) whenever the
    /// panel unit's id differs from the one it last rebuilt for or there is none
    /// (`EEUIFMGMainGroup::Update` 00651709). A unit appearing where there was none closes
    /// nothing: going to none already did. Returns whether it closed them.
    pub fn follow_panel_unit(&self, unit: Option<u32>) -> bool {
        let now = self.panel_now.get();
        self.panel_now.set(PanelNow { unit, ..now });
        let closes = now.unit.is_some() && now.unit != unit;
        if closes {
            self.open_group(0);
        }
        assert_eq!(self.panel_now.get().unit, unit, "followed");
        assert!(!closes || self.opened() == 0, "a changed panel unit closes the sub-panels");
        closes
    }

    /// The middle pixel of command square `slot`, or of the clickable control at `position`
    /// when `slot` is none, at frame `size`: where a test clicks.
    #[cfg(test)]
    pub fn centre_of(&self, slot: Option<u8>, position: u32, size: (u32, u32)) -> (i32, i32) {
        let parent = self.parent_on(size.0, size.1);
        let layout = match slot {
            Some(s) => self.grid.iter().find(|(g, _)| *g == s).map(|(_, l)| *l),
            None => self.clickable.iter().find(|(_, c)| *c == position).map(|(l, _)| *l),
        };
        let r = layout.expect("a square or control of the form").pixels(&parent, self.exclusive);
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let centre = (((r.left + r.right) / 2.0) as i32, ((r.top + r.bottom) / 2.0) as i32);
        assert!(r.right > r.left && r.bottom > r.top, "an area");
        centre
    }

    /// The middle pixel of the button that raises `event` at frame `size`, if the form shows one.
    #[cfg(test)]
    pub fn button_centre(&self, event: i32, size: (u32, u32)) -> Option<(i32, i32)> {
        let control = self.buttons.iter().find(|b| b.1 == event).map(|b| b.2)?;
        Some(self.centre_of(None, control, size))
    }

    /// The command squares holding a button now, a bit per slot (`PanelNow::squares`).
    pub fn show_squares(&self, slots: u128) {
        self.panel_now.set(PanelNow { squares: slots, ..self.panel_now.get() });
        assert_eq!(self.panel_now.get().squares, slots, "shown");
        assert!(slots.count_ones() <= 96, "96 squares at most");
    }

    /// The sub-panel open now, 0 for none.
    pub fn opened(&self) -> u8 {
        let group = self.open_group.get();
        assert!(
            group == 0
                || group == STANCES
                || group == FORMATIONS
                || group == BRIEFING_MAP_GROUP
                || crate::lobby::BACKGROUND_GROUPS.contains(&group),
            "a sub-panel or none"
        );
        const _: () = assert!(STANCES != FORMATIONS, "two sub-panels apart");
        group
    }

    /// Shows only tab group `group`'s controls among those in groups 1 to 7 (the options form's
    /// tabs, the campaign screen's custom-campaign controls), or all with `None`.
    pub fn show_tab(&self, group: Option<i32>) {
        assert!(group.is_none_or(|g| (0..8).contains(&g)), "a tab's group");
        self.tab.set(group);
        self.widgets.show_tab(group);
        assert_eq!(self.tab.get(), group, "shown");
    }

    /// The tab group shown, on a form whose tabs show one group at a time.
    pub fn tab_shown(&self) -> Option<i32> {
        let shown = self.tab.get();
        assert!(shown.is_none_or(|g| (0..8).contains(&g)), "a tab's group");
        shown
    }

    /// Whether control `position` is hidden under the tab shown.
    /// Hides the captions of `positions` from the next drawing on, as the game hides controls
    /// in code; any hidden before show again.
    pub fn hide_captions(&self, positions: &[u32]) {
        assert!(positions.len() < 1 << 12, "a form's controls");
        let mut hidden = self.hidden_captions.borrow_mut();
        hidden.clear();
        hidden.extend_from_slice(positions);
        assert_eq!(hidden.len(), positions.len(), "as asked");
    }

    /// Moves control `position` sideways to the place `columns` is at, keeping its own top and
    /// bottom, as `HideTabs` (005d2a97) moves the summary's tabs: its look, its caption and
    /// where it is clicked.
    pub fn take_column(&mut self, position: u32, columns: &Layout) {
        let mut moved = 0;
        assert!(columns.left != columns.right, "a control with a width");
        let captions = self.captions.iter_mut().map(|c| (c.control, &mut c.layout));
        let clickable = self.clickable.iter_mut().map(|(layout, at)| (*at, layout));
        let looks = self.button_looks.iter_mut().map(|(layout, at, ..)| (*at, layout));
        for (_, layout) in captions.chain(clickable).chain(looks).filter(|(at, _)| *at == position)
        {
            (layout.left, layout.right) = (columns.left, columns.right);
            moved += 1;
        }
        self.widgets.take_column(position, columns);
        assert!(moved < 1 << 8, "one control's parts");
        assert!(self.captions.len() < 1 << 16, "a form's captions");
    }

    /// The text of the caption of control `position`, if it has one.
    pub fn caption_text(&self, position: u32) -> Option<&str> {
        let found = self.captions.iter().find(|c| c.control == position).map(|c| c.text.as_str());
        assert!(self.captions.len() < 1 << 16, "a form's captions");
        found
    }

    /// Whether control `position` is hidden: under another tab, or hidden in code
    /// ([`Hud::hide_captions`]), its look and its clicks with its caption.
    fn hidden(&self, position: u32) -> bool {
        let cancel = position == CANCEL_MODE && !self.moded.get();
        let timer = RALLY_TIMES.iter().position(|control| *control == position);
        let stopped = timer.is_some_and(|kind| self.rally_left.get()[kind] == 0);
        let alert = matches!(position, CIV_ALERT | crate::form_update::BRIEFING_ALERT)
            && self.blink_of(position).is_none();
        let coded = cancel || stopped || alert;
        self.tab_hidden(position) || self.hidden_captions.borrow().contains(&position) || coded
    }

    /// Draws the time left on the shown timed-rally buttons
    /// (`UpdateTimedRallyButtons_006522c6`); their looks are drawn with the form's. Returns how
    /// many show.
    pub fn draw_rally_times(&self, (width, height): (u32, u32), pixels: &mut Canvas<'_>) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let parent = self.parent_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        let mut drawn = 0;
        for (control, left) in RALLY_TIMES.into_iter().zip(self.rally_left.get()) {
            let Some(caption) =
                self.captions.iter().find(|c| c.control == control && !self.hidden(control))
            else {
                continue;
            };
            let text = rally_time(left);
            drawn += u32::from(self.draw_caption(caption, &text, parent, &mut frame, &mut scratch));
        }
        assert!(drawn <= 3, "three buttons");
        drawn
    }

    fn tab_hidden(&self, position: u32) -> bool {
        let group = self.tab_groups.get(&position);
        let hidden = self.tab.get().is_some_and(|t| group.is_some_and(|g| *g != t));
        assert!(!hidden || group.is_some(), "only a grouped control hides");
        assert!(self.tab_groups.len() < 1 << 12, "a bounded table");
        hidden
    }

    /// Whether the control at `position` can be clicked: not in a closed sub-panel, nor under
    /// another tab, nor hidden in code.
    fn control_open(&self, position: u32) -> bool {
        let open = self.control_groups.get(&position).is_none_or(|g| self.open_group.get() == *g)
            && !self.hidden(position);
        assert!(self.control_groups.len() < 1 << 12, "a bounded table");
        let coded = self.hidden_captions.borrow().contains(&position)
            || matches!(position, CANCEL_MODE | CIV_ALERT | crate::form_update::BRIEFING_ALERT)
            || RALLY_TIMES.contains(&position);
        assert!(
            open || coded
                || self.control_groups.contains_key(&position)
                || self.tab.get().is_some()
        );
        open
    }

    /// The command panel square under the pixel `mouse`, and the upgrade button under it, by
    /// their slot and index.
    pub fn panel_at(&self, mouse: (i32, i32), (width, height): (u32, u32)) -> PanelSpot {
        let parent = self.parent_on(width, height);
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (px, py) = (mouse.0 as f32 + 0.5, mouse.1 as f32 + 0.5);
        let inside = |l: &Layout| {
            let r = l.pixels(&parent, self.exclusive);
            px >= r.left && px < r.right && py >= r.top && py < r.bottom
        };
        let square = self.grid.iter().find(|(_, l)| inside(l)).map(|(s, _)| *s);
        let upgrade = self.upgrade_buttons.iter().find(|(_, l)| inside(l)).map(|(i, _)| *i);
        // The portrait's upper half is the production tint's when the upgrade bar shares it
        // (`FUN_006422bb`); the caller knows which show.
        let portrait = self.art.portrait.map(|l| l.pixels(&parent, self.exclusive));
        let portrait =
            portrait.filter(|r| px >= r.left && px < r.right && py >= r.top && py < r.bottom);
        let found = match (square, upgrade, portrait) {
            (Some(slot), _, _) => PanelSpot::Square(slot),
            (None, Some(index), _) => PanelSpot::Upgrade(index),
            (None, None, Some(r)) => PanelSpot::Portrait(py < r.top + (r.bottom - r.top) * 0.5),
            (None, None, None) => PanelSpot::Nothing,
        };
        assert!(!matches!(found, PanelSpot::Square(s) if s >= 96), "one of the 96 squares");
        assert!(!matches!(found, PanelSpot::Upgrade(i) if i >= 9), "one of nine buttons");
        found
    }

    /// Whether a command square is down: the mouse's press is on it, or its key is held.
    pub fn square_down(&self, slot: u8) -> bool {
        assert!(slot < 96, "one of the 96 squares");
        assert_eq!(self.art.grid_down.get() >> 96, 0, "no square past them");
        self.art.grid_down.get() >> slot & 1 == 1
    }

    fn put_square(&self, slot: u8, down: bool) {
        assert!(slot < 96, "one of the 96 squares");
        let others = self.art.grid_down.get() & !(1 << slot);
        self.art.grid_down.set(others | u128::from(down) << slot);
        assert_eq!(self.square_down(slot), down, "as it was put");
    }

    /// The command squares that `events` press, in order, each with whether it was a left press
    /// or a key's: the mouse's clicks ([`Hud::grid_clicked`]), and the squares `keyed` gives for
    /// a letter. A key going down puts its squares down; coming up it presses those that are
    /// still down (`FUN_0065803a` acts on state 2 only), whatever they show by then. So a key
    /// that came up while a form had the input presses nothing, and neither does one whose
    /// square the mouse was dragged off or clicked meanwhile.
    pub fn grid_presses(
        &self,
        events: &[platform::Event],
        size: (u32, u32),
        keyed: &dyn Fn(char) -> Vec<u8>,
    ) -> Vec<(u8, bool)> {
        let mut found = Vec::new();
        for event in events {
            if let Some((letter, down)) = crate::hotkeys::letter_key(event) {
                for slot in keyed(letter) {
                    if !down && self.square_down(slot) {
                        found.push((slot, true));
                    }
                    self.put_square(slot, down);
                }
                continue;
            }
            let before = self.art.grid_press.get();
            found.extend(self.grid_clicked(std::slice::from_ref(event), size));
            let after = self.art.grid_press.get();
            // The mouse moves the square's state only as it presses, is dragged and lets go.
            if before != after {
                for (slot, _) in before.into_iter().chain(after) {
                    self.put_square(slot, after == Some((slot, true)));
                }
            }
        }
        assert!(found.iter().all(|(slot, _)| *slot < 96), "squares of the grid");
        assert!(found.is_empty() || !events.is_empty(), "only input presses");
        found
    }

    /// The command panel square a click in `events` landed on, and whether it was the left
    /// button: a press and its release on the same square, the mouse followed between.
    pub fn grid_clicked(
        &self,
        events: &[platform::Event],
        (width, height): (u32, u32),
    ) -> Option<(u8, bool)> {
        let parent = self.parent_on(width, height);
        let squares = self.grid.iter().map(|(s, l)| (*s, l.pixels(&parent, self.exclusive)));
        let found = button_pressed(&self.art.grid_press, squares, events);
        assert!(found.is_none_or(|(s, _)| s < 96), "one of the 96 squares");
        assert!(self.art.grid_press.get().is_none_or(|(s, _)| s < 96), "a square held");
        assert!(self.grid.len() <= 96, "a square per slot at most");
        found
    }

    /// Draws the command panel's buttons into their squares: the icon scaled to it, over a
    /// dithered one the checker `textures\Dither` stretched over the whole square (32 by 32
    /// texels, opaque black and white at 0x63 of 255, sampled bilinearly: the constructor
    /// 00656ff9's filters), and over it the button's own
    /// texture, the Action buttons' round `act_borderup` or the Train/Research buttons'
    /// `MGBevels` square (`EEUIFMGStatusButton::DrawPolygons` 00657ab9 then
    /// `UIButton::DrawPolygons`); the world shows where the texture is clear.
    pub fn draw_grid(
        &self,
        buttons: &[GridButton<'_>],
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let parent = self.parent_on(width, height);
        let form = self.form_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut drawn = 0u32;
        for button in buttons {
            let Some((_, layout)) = self.grid.iter().find(|(s, _)| *s == button.slot) else {
                continue;
            };
            let place = layout.pixels(&parent, self.exclusive);
            let kept = if button.action { self.art.action_bevel } else { self.art.square_bevel };
            let pressed = if button.action {
                self.art.action_bevel_pressed
            } else {
                self.art.square_bevel_pressed
            };
            let held = self.square_down(button.slot);
            // Set Unit Behavior and Set Formation take the stance's or formation's bitmaps for
            // their own, with no icon and no ring (`EEUIFMGStatusButton::CopyData` 00657893
            // clears `+0x14b` for commands 0x1d and 0x1e).
            if let Some(look) = button.control.and_then(|c| self.control_look(c, held)) {
                let (picture, source, alpha) = look;
                let (w, h, texels) = &self.pictures[picture];
                let art = Picture { width: *w, height: *h, texels };
                view::interface::blit(&mut frame, (place, form), art, source, alpha);
                drawn += 1;
                continue;
            }
            if kept.is_none() {
                solid(&mut frame, place, (0x0010_1010, 1.0));
            }
            if let Some(icon) = button.icon {
                // At rest when the bitmap shown is not the pressed one, which a record without
                // one shares with the normal state (`EEUIFMGStatusButton::CopyData` 00657893).
                let down = held || pressed.is_none();
                let shown = if down { IconState::Pressed } else { IconState::Rest };
                draw_icon(&mut frame, place, icon, shown);
                if let Some(dither) = self.art.dither.filter(|_| button.dithered) {
                    let (w, h, texels) = &self.pictures[dither];
                    let art = Picture { width: *w, height: *h, texels };
                    #[allow(clippy::cast_precision_loss, reason = "a small picture")]
                    let whole =
                        Rectangle { left: 0.0, top: 0.0, right: *w as f32, bottom: *h as f32 };
                    view::interface::blit(&mut frame, (place, place), art, whole, true);
                }
            }
            // The record's bevel over the icon, as the button draws itself after it; without
            // the texture, a plain bevel on a dark square.
            // While held, the record's pressed bitmap (`UIButton::GetCurrentBitmap` 1000d10d,
            // state 2).
            let look = match (held, pressed, kept) {
                (true, Some(look), _) => Some(look),
                (_, _, Some((picture, source, alpha))) => {
                    Some((picture, source, alpha, view::interface::Orientation::default()))
                }
                _ => None,
            };
            match look {
                Some((picture, source, alpha, orientation)) => {
                    let (w, h, texels) = &self.pictures[picture];
                    let art = Picture { width: *w, height: *h, texels };
                    let region = (source, orientation);
                    view::interface::blit_oriented(&mut frame, (place, form), art, region, alpha);
                }
                None => _ = bevel(&mut frame, place, 1, held),
            }
            if button.count > 0 {
                if let Some(style) = self.art.square_style.as_ref() {
                    let text = button.count.to_string();
                    let inside =
                        Rectangle { left: place.left + 2.0, top: place.top + 1.0, ..place };
                    self.draw_styled(inside, &text, style, &mut frame);
                }
            }
            drawn += 1;
        }
        assert!(drawn as usize <= buttons.len(), "a square per button at most");
        assert!(drawn as usize <= self.grid.len(), "on the squares there are");
        assert!(buttons.iter().all(|b| b.slot < 96), "slots on the grid");
        self.draw_sub_panel((width, height), pixels);
        drawn
    }

    /// The other player whose allied check box (`false`) or custom chat box (`true`) a left
    /// click in `events` landed on.
    pub fn diplomacy_clicked(
        &self,
        events: &[platform::Event],
        (world, player): (&game::world::World<'_>, u8),
        (width, height): (u32, u32),
    ) -> Option<(u8, bool)> {
        let parent = self.parent_on(width, height);
        let rows = self.rows_for(world, player);
        let mut found = None;
        for event in events {
            let platform::Event::MouseUp { button: platform::Button::Left, x, y } = *event else {
                continue;
            };
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            for (number, slot) in &rows {
                for (part, chat) in [(2, false), (CHAT_BOX, true)] {
                    // Locked teams leave the allied boxes disabled (`DAT_00918e9f`, 005c3a3a).
                    if !chat && world.options().teams_locked != 0 {
                        continue;
                    }
                    if chat && !world.is_human(*slot) {
                        continue;
                    }
                    let Some(check) = self.player_rows[number][part] else { continue };
                    let r = check.pixels(&parent, self.exclusive);
                    if px >= r.left && px < r.right && py >= r.top && py < r.bottom {
                        found = Some((*slot, chat));
                    }
                }
            }
        }
        assert!(found.is_none_or(|(s, _)| s != player), "never oneself");
        assert!(found.is_none_or(|(s, _)| world.player(s).is_some()), "a player in the game");
        assert!(rows.len() <= self.player_rows.len(), "a row per player at most");
        found
    }

    /// Draws one line of `text` in `place` in `style`: its face, size and colour, placed across
    /// as its record's alignment places it (`TextPlacing`, centred without one) and centred
    /// down, as `draw_captions_titled` places a caption. Returns whether a face drew it.
    fn draw_line_in(
        &self,
        frame: &mut Frame<'_>,
        (style, place): (&Caption, Rectangle),
        text: &str,
        scratch: &mut view::font::TextScratch,
    ) -> bool {
        let bytes = self.faces.get(&style.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return false };
        #[allow(clippy::cast_precision_loss, reason = "a screen height")]
        let size = style.scaling.pixels(
            (style.pixels, line_height(&font, style.pixels)),
            self.font_room(place),
            frame.height as f32,
        );
        let wide: f32 = font.width(text.chars(), size);
        let written = Self::written(place);
        let centred = (written.left + written.right - wide) * 0.5;
        let left = style.placing.map_or(centred, |p| p.left(written, wide));
        let at = (left, centred_baseline(&font, size, written));
        shadowed_text(&font, text, (size, style.colour, style.shadow), at, frame, scratch);
        assert!(at.0.is_finite() && at.1.is_finite(), "a place on the frame");
        assert!(size >= 1.0, "a drawable size");
        true
    }

    /// The form's first text area (a multi-line `UITextLabel`, type 16) laid out for `text`: its
    /// rectangle, the text word-wrapped to it, and the lines that fit (`UITextLabel` 1007b966:
    /// the height less both borders over the font's height, at least one). With more lines
    /// than fit, the label has a scroll bar (`UITextLabel::CheckScrollBar` 1007bdb8 makes one
    /// only then, its slider's range 0 to the lines less the page) and the lines wrap to the
    /// rest of its width **[likely: the bar placed at the right edge as a list's,
    /// `view::scroll::Bar::of_list`]**.
    fn text_layout(&self, text: &str, (width, height): (u32, u32)) -> Option<TextLayout> {
        let (area, style) = self.text_areas.first()?;
        let bytes = self.faces.get(&style.face).or_else(|| self.faces.get(SYSTEM_FONT))?;
        let font = view::font::Font::parse(bytes).ok()?;
        let place = area.pixels(&self.parent_on(width, height), self.exclusive);
        #[allow(clippy::cast_precision_loss, reason = "a screen height")]
        let size = style.scaling.pixels(
            (style.pixels, line_height(&font, style.pixels)),
            self.font_room(place),
            height as f32,
        );
        let placing =
            style.placing.unwrap_or(TextPlacing { alignment: 0, border: 0.0, fit: false });
        let wide = |s: &str| -> f32 { font.width(s.chars(), size) };
        let line = line_height(&font, size).max(1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let shown = ((place.bottom - place.top - 1.0 - 2.0 * placing.border) / line)
            .floor()
            .max(1.0) as u32;
        // A label of many lines wraps beside its scroll bar's place whether the bar shows or not
        // (`UITextLabel`'s constructor lle:1007b966 takes 20 pixels off its text's right).
        let (inside, made) = view::scroll::Bar::of_list(place);
        let room = place.right - place.left - placing.border - 1.0 - LABEL_BAR_ROOM;
        if room < 1.0 {
            return None;
        }
        let lines = crate::stage::wrap(text, room, &wide);
        let bar = (lines.len() > shown as usize).then_some(made);
        let count = u32::try_from(lines.len()).ok()?;
        assert!(shown >= 1, "a line at least");
        assert!(inside.right <= place.right, "the text inside the label");
        Some(TextLayout { place, inside, bar, lines, shown, count, line, size, placing })
    }

    /// The lines of `text` in the form's first text area and how many show at once, for its
    /// scroll (`view::controls::ListBox::new`'s count and page).
    pub fn text_area_lines(&self, text: &str, size: (u32, u32)) -> Option<(u32, u32)> {
        let laid = self.text_layout(text, size)?;
        assert!(laid.count as usize == laid.lines.len(), "a count of the lines");
        Some((laid.count, laid.shown))
    }

    /// Draws `text` into the form's first text area: lines a font's height apart from one
    /// pixel inside its border at the top, as many as fit, each placed across by the record's
    /// alignment (`DrawTextA` 1007c4ec). Returns the lines drawn.
    pub fn draw_text_area(&self, text: &str, size: (u32, u32), pixels: &mut Canvas<'_>) -> u32 {
        self.draw_text_area_from(text, None, size, pixels)
    }

    /// As [`Hud::draw_text_area`], from the first line `scroll` shows, with the label's scroll
    /// bar (its held part pressed) when the lines overflow it.
    pub fn draw_text_area_from(
        &self,
        text: &str,
        scroll: Option<(&view::controls::ListBox, Option<view::scroll::Part>)>,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let Some(laid) = self.text_layout(text, (width, height)) else { return 0 };
        let Some((_, style)) = self.text_areas.first() else { return 0 };
        let bytes = self.faces.get(&style.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return 0 };
        let mut frame = pixels.frame(width, height);
        if let Some(backing) = self.text_backing {
            backing.draw(&mut frame, laid.place);
        }
        let wide = |s: &str| -> f32 { font.width(s.chars(), laid.size) };
        let first = scroll.map_or(0, |(list, _)| list.top()).min(laid.count.saturating_sub(1));
        let ascent = font.line(laid.size).0;
        let top = laid.place.top + laid.placing.border + 1.0;
        let mut scratch = crate::text_scratch::take();
        let mut lines = 0u32;
        let shown = laid.lines.iter().skip(first as usize).take(laid.shown as usize);
        for (row, words) in shown.enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a few lines")]
            let at = (
                laid.placing.left(laid.inside, wide(words)),
                top + row as f32 * laid.line + ascent,
            );
            let look = (laid.size, style.colour, style.shadow);
            shadowed_text(&font, words, look, at, &mut frame, &mut scratch);
            lines += 1;
        }
        let bar = laid.bar.as_ref().zip(scroll).zip(self.widgets.atlas());
        if let Some(((bar, (list, held)), atlas)) = bar.filter(|((_, (l, _)), _)| l.scrolls()) {
            let track = self.text_backing.map_or(view::scroll::TRACK_CLEAR, |b| (0, b.bar_opacity));
            view::scroll::draw_bar(&mut frame, (bar, list), atlas, (held, track));
        }
        assert!(lines <= laid.shown, "only the lines that fit");
        assert!(lines <= laid.count, "a line drawn once");
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
        lines
    }

    /// The form's first text area's scroll, from a frame's `events` with the mouse at `mouse`:
    /// the wheel over the label scrolls it (`UITextLabel::MouseWheelTurned` 1007c7a1 hands the
    /// turn to its scroll bar's `IncrementBy`, as a list's), and its bar's arrows, track and
    /// thumb take the left button as a list's do. `list` holds the lines and the page
    /// ([`Hud::text_area_lines`]). Whether the bar holds the mouse.
    pub fn scroll_text_area(
        &self,
        text: &str,
        (events, mouse, now): (&[platform::Event], (i32, i32), u64),
        (list, scrolling): (&mut view::controls::ListBox, &mut view::scroll::Scrolling),
        size: (u32, u32),
    ) -> bool {
        let Some(laid) = self.text_layout(text, size) else { return false };
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let at = |x: i32, y: i32| (x as f32 + 0.5, y as f32 + 0.5);
        let place = laid.place;
        let over = |(x, y): (f32, f32)| {
            x >= place.left && x < place.right && y >= place.top && y < place.bottom
        };
        let turned: i64 = events
            .iter()
            .filter_map(|e| match *e {
                platform::Event::Wheel { delta_y_thousandths, .. } => {
                    Some(i64::from(delta_y_thousandths))
                }
                _ => None,
            })
            .sum();
        if over(at(mouse.0, mouse.1)) {
            list.scroll(view::scroll::wheel_lines(turned));
        }
        let bar = laid.bar.filter(|_| list.scrolls());
        let mut took = scrolling.held().is_some();
        for event in events {
            let Some(bar) = bar.as_ref() else { break };
            match *event {
                platform::Event::MouseDown { button: platform::Button::Left, x, y } => {
                    took |= scrolling.press((bar, list), at(x, y), now);
                }
                platform::Event::MouseUp { button: platform::Button::Left, x, y } => {
                    took |= scrolling.held().is_some();
                    scrolling.release((bar, list), at(x, y));
                }
                _ => {}
            }
        }
        if let Some(bar) = bar.as_ref() {
            scrolling.hold((bar, list), at(mouse.0, mouse.1), now);
        }
        assert!(list.top() <= list.range(), "within the scroll");
        assert!(bar.is_some() || !list.scrolls() || laid.bar.is_none(), "a bar when it scrolls");
        took
    }

    /// The look of the tab's list at `position` (`None`: the form's first list). A tab's list
    /// hidden under another tab has none.
    ///
    /// A line is the font's line and a pixel (`UILBString`'s constructor 1000eea0 passes
    /// `tmHeight + 1`), stacked from inside the border; its text starts at the line's top left
    /// (`UILBString::DrawTextA` 100762c7). The record gives the colours of a plain list
    /// (`CreateListBox` 10069522); the Civilization Builder's and the chooser's lists are made
    /// in the game (0065c4.., control type 1011), which leaves them the engine's own: a white
    /// selection and a yellow outline (`UIListBox`'s constructor 10014102).
    fn list_look_of(
        &self,
        position: Option<u32>,
        (width, height): (u32, u32),
    ) -> Option<ListLook<'_>> {
        let layout = match position {
            None => self.lists.first()?,
            Some(p) if self.tab_hidden(p) => return None,
            Some(p) => &self.tab_lists.iter().find(|(q, _)| *q == p)?.1,
        };
        let whole = rounded(layout.pixels(&self.parent_on(width, height), self.exclusive));
        let widget = match position {
            None => self.widgets.list(),
            Some(p) => self.widgets.items().iter().find(|w| w.position == p),
        };
        let face = widget.map_or(SYSTEM_FONT, |w| w.face.as_str());
        let bytes = self.faces.get(face).or_else(|| self.faces.get(SYSTEM_FONT))?;
        let font = view::font::Font::parse(bytes).ok()?;
        #[allow(clippy::cast_precision_loss, reason = "a screen height")]
        let size = widget.map_or(13.0, |w| {
            w.text_pixels(&font, self.font_room(whole), height as f32, self.designed_height)
        });
        let built = widget.is_some_and(|w| w.control_type == crate::widgets::CIVILIZATION_LIST);
        let colours = match widget {
            Some(_) if built => [0x00ff_ffff, 0x00ff_ff00, 0],
            Some(w) => [w.selected, w.focused, if w.colour == 0 { 0x00ff_ffff } else { w.colour }],
            None => [0x0040_4060, 0, 0x00ff_ffff],
        };
        let (above, below) = font.line(size);
        let row = above + below + 1.0;
        #[allow(clippy::cast_precision_loss, reason = "a thin border")]
        let border = widget.map_or(0.0, |w| w.border.min(8) as f32);
        assert!(row > 1.0 && row < 160.0, "a row's height");
        assert!(colours.iter().all(|c| c >> 24 == 0), "plain colours");
        Some(ListLook { whole, border, font, size, row, ascent: above, colours })
    }

    /// The form's first list's rectangle and row height on a `width × height` screen.
    #[cfg(test)]
    pub fn list_place(&self, size: (u32, u32)) -> Option<(Rectangle, f32)> {
        let look = self.list_look_of(None, size)?;
        let (place, row) = (look.inner(look.whole), look.row);
        assert!(row > 0.0, "rows with height");
        assert!(place.bottom >= place.top, "a list with a height");
        Some((place, row))
    }

    /// The part of the list at `position`'s scroll bar that the left button holds.
    fn bar_held(&self, position: Option<u32>) -> Option<view::scroll::Part> {
        let held = self.list_held.get().filter(|(of, _)| *of == position).map(|(_, part)| part);
        assert!(held.is_none() || self.list_held.get().is_some(), "one the button holds");
        assert!(position.is_none_or(|p| p > 0), "a control");
        held
    }

    /// The rectangle and row height of the list at `position` on a `size` screen.
    pub fn list_rect_of(&self, position: u32, size: (u32, u32)) -> Option<(Rectangle, f32)> {
        let look = self.list_look_of(Some(position), size)?;
        let (place, row) = (look.inner(look.whole), look.row);
        assert!(row > 0.0, "rows with height");
        Some((place, row))
    }

    /// How many of the form's first list's lines fit (`+0x11c`), on a `width × height` screen.
    pub fn list_page(&self, size: (u32, u32)) -> u32 {
        self.list_page_of(None, size)
    }

    /// As [`Hud::list_page`], for the tab's list at `position` (`None`: the form's first).
    pub fn list_page_of(&self, position: Option<u32>, size: (u32, u32)) -> u32 {
        let Some(look) = self.list_look_of(position, size) else { return 1 };
        let (place, row) = (look.inner(look.whole), look.row);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let page = ((place.bottom - place.top - 1.0).floor() / row).clamp(1.0, 4096.0) as u32;
        assert!(page >= 1, "a line fits at least");
        assert!(page <= 4096, "a screen's lines");
        assert!(!self.lists.is_empty() || position.is_some(), "a list to measure");
        page
    }

    /// Draws `items` as the lines of the form's first list from its first line shown, the
    /// selected one on the record's selected colour with the focused line's outline around it
    /// (`UIListBox::DrawPolygons` 10014891, `CopyData` 1001457f; the list has the keyboard while
    /// its form shows). Returns the lines drawn.
    pub fn draw_list(
        &self,
        lines: (&[String], &view::controls::ListBox),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        self.draw_list_of(None, lines, size, pixels)
    }

    /// As [`Hud::draw_list`], for the tab's list at `position` (`None`: the form's first).
    pub fn draw_list_of(
        &self,
        position: Option<u32>,
        (items, list): (&[String], &view::controls::ListBox),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        assert_eq!(list.count() as usize, items.len(), "the list's lines are the items");
        let Some(look) = self.list_look_of(position, (width, height)) else { return 0 };
        let (whole, [selected, focused, colour]) = (look.whole, look.colours);
        let (place, bar) = list_parts(whole, look.border, list);
        // The outline shows while the list has the form's focus; a form that does not tab
        // leaves the keys to the list.
        let mine = position.or_else(|| self.widgets.list_position());
        let has_focus = self.widgets.focused().is_none_or(|p| mine == Some(p));
        let mut frame = pixels.frame(width, height);
        if let (None, Some(backing)) = (position, self.list_backing) {
            backing.draw(&mut frame, whole);
        }
        let mut scratch = crate::text_scratch::take();
        let mut drawn = 0u32;
        for line in list.top()..(list.top() + list.page()).min(list.count()) {
            let bounds = look.line_at(place, line - list.top());
            if list.selected() == Some(line) {
                view::controls::fill_line(&mut frame, bounds, selected);
                if has_focus {
                    view::controls::outline(&mut frame, bounds, focused);
                }
            }
            let (at, clip) = look.written(bounds);
            let (font, text) = (&look.font, &items[line as usize]);
            let style = (look.size, colour);
            view::font::draw_text_within(font, text, style, at, clip, &mut frame, &mut scratch);
            drawn += 1;
        }
        if let (Some(bar), Some(atlas)) = (bar, self.widgets.atlas()) {
            let track = self.list_backing.map_or(view::scroll::TRACK_CLEAR, |b| (0, b.bar_opacity));
            let held = self.bar_held(position);
            view::scroll::draw_bar(&mut frame, (&bar, list), atlas, (held, track));
        }
        assert!(drawn <= list.page(), "a page of lines at most");
        assert!(drawn as usize <= items.len(), "a line per item at most");
        assert!(drawn == 0 || list.top() < list.count(), "lines from the first shown");
        drawn
    }

    /// Draws the Civilization Builder's bonus list at `position` as `EECBUIListBox` draws it
    /// (`notes/interface.md` 15): a category's heading is its text flush left
    /// (`DrawTwoTokenListLine` 00665f0a); a bonus's line is seven blanks, its percentage
    /// (`%6.2g%%`) and its description flush left in one run, and its price and two blanks
    /// right aligned at the list's right edge (`DrawAttributeLine` 00665fc7), all in the colours
    /// above. `rows` are the lines as `(is a heading, [description or heading, percentage,
    /// price])` and `heading` the headings' colour (the list's `+0x13c`). Returns the lines
    /// drawn.
    pub fn draw_bonus_list(
        &self,
        position: u32,
        (rows, list, heading): (&[(bool, [String; 3])], &view::controls::ListBox, u32),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        assert_eq!(list.count() as usize, rows.len(), "the list's lines are the rows");
        let Some(look) = self.list_look_of(Some(position), (width, height)) else { return 0 };
        let (whole, [selected, focused, text]) = (look.whole, look.colours);
        let (place, bar) = list_parts(whole, look.border, list);
        let wide = |text: &str| -> f32 { look.font.width(text.chars(), look.size) };
        let mut frame = pixels.frame(width, height);
        if let Some((_, backing)) = self.bonus_backs.iter().find(|(p, _)| *p == position) {
            backing.draw(&mut frame, whole);
        }
        let mut scratch = crate::text_scratch::take();
        let mut drawn = 0u32;
        for line in list.top()..(list.top() + list.page()).min(list.count()) {
            let bounds = look.line_at(place, line - list.top());
            if list.selected() == Some(line) {
                view::controls::fill_line(&mut frame, bounds, selected);
                if self.widgets.focused() == Some(position) {
                    view::controls::outline(&mut frame, bounds, focused);
                }
            }
            let (is_heading, words) = &rows[line as usize];
            let baseline = bounds.top + look.ascent;
            let mut put = |words: &str, x: f32, colour: u32| {
                view::font::draw_text(
                    &look.font,
                    words,
                    (look.size, colour),
                    (x, baseline),
                    &mut frame,
                    &mut scratch,
                );
            };
            if *is_heading {
                put(&words[0], bounds.left + BONUS_INSET, heading);
            } else {
                let line_text = format!("{BONUS_INDENT}{}{}", words[1], words[0]);
                put(&line_text, bounds.left + BONUS_INSET, text);
                let price = format!("{}{PRICE_MARGIN}", words[2]);
                put(&price, bounds.right - wide(&price), BONUS_LIST_PRICE);
            }
            drawn += 1;
        }
        if let (Some(bar), Some(atlas)) = (bar, self.widgets.atlas()) {
            let held = self.bar_held(Some(position));
            view::scroll::draw_bar(
                &mut frame,
                (&bar, list),
                atlas,
                (held, view::scroll::TRACK_BUILDER),
            );
        }
        assert!(drawn <= list.page(), "a page of lines at most");
        assert!(drawn as usize <= rows.len(), "a line per row at most");
        drawn
    }

    /// The line of `list` a left press in `events` landed on, if any (`MouseLButtonDown`
    /// 10014ff6 presses the list, and its `ButtonDown` 10014f12, the game's own instances'
    /// `ListBoxSelectUnderMouse_006471cd`, selects the line under the mouse, on the page and
    /// among the lines; the release only fires the list's event).
    pub fn list_line_at(
        &self,
        events: &[platform::Event],
        list: &view::controls::ListBox,
        size: (u32, u32),
    ) -> Option<u32> {
        self.list_line_of(None, events, list, size)
    }

    /// As [`Hud::list_line_at`], for the tab's list at `position` (`None`: the form's first).
    pub fn list_line_of(
        &self,
        position: Option<u32>,
        events: &[platform::Event],
        list: &view::controls::ListBox,
        size: (u32, u32),
    ) -> Option<u32> {
        let look = self.list_look_of(position, size)?;
        let (place, row) = (list_parts(look.whole, look.border, list).0, look.row);
        let mut found = None;
        for event in events {
            let platform::Event::MouseDown { button: platform::Button::Left, x, y } = *event else {
                continue;
            };
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            if px >= place.left && px < place.right && py < place.bottom {
                found = list.line_at(py - place.top, row).or(found);
            }
        }
        assert!(found.is_none_or(|l| l < list.count()), "a line of the list");
        assert!(found.is_none() || !events.is_empty(), "a line only from an event");
        assert!(found.is_none_or(|l| l >= list.top()), "a line shown");
        assert!(found.is_none_or(|l| l < list.top() + list.page()), "on the page");
        found
    }

    /// Scrolls the form's first list by `events` (`view::scroll`): the wheel over the list a line
    /// a frame it turned, and its scroll bar's arrows, track and thumb under the left button.
    /// `mouse` is where the mouse is now and `now` the menus' clock in milliseconds, for an
    /// arrow's repeats. Returns whether the bar holds the left button (so the list's lines take
    /// no click).
    pub fn scroll_list(
        &self,
        input: (&[platform::Event], (i32, i32), u64),
        list: &mut view::controls::ListBox,
        scrolling: &mut view::scroll::Scrolling,
        size: (u32, u32),
    ) -> bool {
        self.scroll_list_of(None, input, list, scrolling, size)
    }

    /// As [`Hud::scroll_list`], for the list at `position` (`None`: the form's first).
    pub fn scroll_list_of(
        &self,
        position: Option<u32>,
        (events, mouse, now): (&[platform::Event], (i32, i32), u64),
        list: &mut view::controls::ListBox,
        scrolling: &mut view::scroll::Scrolling,
        size: (u32, u32),
    ) -> bool {
        let Some(ListLook { whole, border, .. }) = self.list_look_of(position, size) else {
            return false;
        };
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let at = |x: i32, y: i32| (x as f32 + 0.5, y as f32 + 0.5);
        let over = |(x, y): (f32, f32)| {
            x >= whole.left && x < whole.right && y >= whole.top && y < whole.bottom
        };
        let turned: i64 = events
            .iter()
            .filter_map(|e| match *e {
                platform::Event::Wheel { delta_y_thousandths, .. } => {
                    Some(i64::from(delta_y_thousandths))
                }
                _ => None,
            })
            .sum();
        if over(at(mouse.0, mouse.1)) {
            list.scroll(view::scroll::wheel_lines(turned));
        }
        let (_, bar) = list_parts(whole, border, list);
        let mut took = scrolling.held().is_some();
        for event in events {
            let Some(bar) = bar.as_ref() else { break };
            match *event {
                platform::Event::MouseDown { button: platform::Button::Left, x, y } => {
                    took |= scrolling.press((bar, list), at(x, y), now);
                }
                platform::Event::MouseUp { button: platform::Button::Left, x, y } => {
                    took |= scrolling.held().is_some();
                    scrolling.release((bar, list), at(x, y));
                }
                _ => {}
            }
        }
        if let Some(bar) = bar.as_ref() {
            scrolling.hold((bar, list), at(mouse.0, mouse.1), now);
        }
        // Each list's bar is its own: one the button is not on leaves another's alone.
        match (scrolling.held(), self.list_held.get()) {
            (Some(part), _) => self.list_held.set(Some((position, part))),
            (None, Some((of, _))) if of == position => self.list_held.set(None),
            (None, _) => {}
        }
        assert!(list.top() <= list.range(), "within the scroll");
        assert!(bar.is_some() || !list.scrolls(), "a list that overflows has its bar");
        took
    }

    /// The button under the pixel `mouse`, by its `dbuicontrols` position: the topmost open one.
    pub fn button_under(&self, mouse: (i32, i32), (width, height): (u32, u32)) -> Option<u32> {
        let parent = self.parent_on(width, height);
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (px, py) = (mouse.0 as f32 + 0.5, mouse.1 as f32 + 0.5);
        let mut open = self.clickable.iter().rev().filter(|(_, p)| self.control_open(*p));
        let found = open.find(|(l, _)| {
            let r = l.pixels(&parent, self.exclusive);
            px >= r.left && px < r.right && py >= r.top && py < r.bottom
        });
        assert!(found.is_none_or(|(_, p)| self.control_open(*p)), "an open one");
        assert!(width > 0 && height > 0, "a frame");
        found.map(|(_, p)| *p)
    }

    /// The plain button a left click in `events` landed on, by its `dbuicontrols` position.
    pub fn clicked(&self, events: &[platform::Event], (width, height): (u32, u32)) -> Option<u32> {
        let parent = self.parent_on(width, height);
        let mut found = None;
        for event in events {
            let platform::Event::MouseUp { button: platform::Button::Left, x, y } = *event else {
                continue;
            };
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // The topmost control takes the click: the last in table order, drawn last (the
            // formation buttons over the stance buttons sharing their place).
            let hit = self.clickable.iter().rev().filter(|(_, p)| self.control_open(*p)).find(
                |(l, _)| {
                    let r = l.pixels(&parent, self.exclusive);
                    px >= r.left && px < r.right && py >= r.top && py < r.bottom
                },
            );
            found = hit.map(|(_, p)| *p).or(found);
        }
        // A press by Return that came up on the button (`UIButton::UpdateKeyboard`'s 0x3f0).
        found = found.or_else(|| self.key_released.take());
        assert!(
            found.is_none_or(|p| self.clickable.iter().any(|(_, c)| *c == p)),
            "a clickable control"
        );
        assert!(self.clickable.len() < 1 << 12);
        assert!(found.is_none_or(|p| self.control_open(p)), "never a closed sub-panel's");
        found
    }

    /// A background the game draws itself (type 101): its region, its fill in the record's
    /// colour and opacity, and its atlas frame when the record is framed.
    fn add_game_drawn(
        &mut self,
        root: &std::path::Path,
        row: &dbuiback::Row<'_>,
        (shown, layout): (Shown, Layout),
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) {
        let (regions, frames, pieces) = (self.regions.len(), self.frames.len(), self.pieces.len());
        self.regions.insert(row.background_id(), layout);
        if row.framed() {
            let atlas = world_builder::files::base(row.texture_file());
            if let Some(picture) = self.picture_for(root, atlas, by_name) {
                self.frames.push((layout, picture, row.large_corners()));
            }
        }
        let channel = |v: u32| v.min(255);
        let colour = channel(row.red()) << 16 | channel(row.green()) << 8 | channel(row.blue());
        let opacity = row.opacity().clamp(0.0, 1.0);
        if opacity > 0.0 {
            self.pieces.push(Piece {
                shown,
                layout,
                picture: usize::MAX,
                source: source_of(row),
                fill: Fill::Solid(colour, opacity),
                alpha: true,
                priority: row.draw_priority(),
                control: None,
                pressed: None,
                skin: None,
            });
        }
        assert!(self.regions.len() <= regions + 1, "a region per record");
        assert!(self.frames.len() <= frames + 1, "a frame per record at most");
        assert!(self.pieces.len() <= pieces + 1, "a fill per record at most");
    }

    /// A "full" background's tiles (type 2): `column_count × row_count` files named
    /// `<texture>_<row>_<column>` from 1, each a piece covering its cell of the picture.
    fn add_full(
        &mut self,
        root: &std::path::Path,
        row: &dbuiback::Row<'_>,
        (shown, layout): (Shown, Layout),
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) {
        let base = world_builder::files::base(row.texture_file());
        let (columns, rows) = (row.column_count().clamp(0, 16), row.row_count().clamp(0, 16));
        assert!((0..=16).contains(&columns) && (0..=16).contains(&rows), "a bounded grid");
        let before = self.pieces.len();
        for r in 0..rows {
            for c in 0..columns {
                let Some(picture) =
                    self.picture_for(root, format!("{base}_{}_{}", r + 1, c + 1), by_name)
                else {
                    continue;
                };
                self.pieces.push(Piece {
                    shown,
                    layout,
                    picture,
                    source: source_of(row),
                    fill: Fill::FullTile(
                        u8::try_from(c).expect("clamped"),
                        u8::try_from(r).expect("clamped"),
                    ),
                    alpha: row.has_alpha(),
                    priority: row.draw_priority(),
                    control: None,
                    pressed: None,
                    skin: None,
                });
            }
        }
        assert!(self.pieces.len() - before <= 256, "a bounded grid of tiles");
        assert!(
            self.pieces[before..].iter().all(|p| p.picture < self.pictures.len()),
            "loaded tiles"
        );
    }

    /// The texture `name` (a base name under `game/data/textures`), loaded on first use; its
    /// index in `pictures`, or `None` when it is missing.
    fn picture_for(
        &mut self,
        root: &std::path::Path,
        name: String,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) -> Option<usize> {
        if let Some(found) = by_name.get(&name) {
            assert!(*found < self.pictures.len(), "a known picture is loaded");
            return Some(*found);
        }
        let loaded = crate::scene::picture(&root.join(format!("game/data/textures/{name}.sst")))?;
        self.pictures.push(loaded);
        by_name.insert(name, self.pictures.len() - 1);
        assert_eq!(by_name.len(), self.pictures.len(), "one picture per name");
        Some(self.pictures.len() - 1)
    }

    /// After the records: the in-game form's own art, the pieces in drawing order, the faces
    /// the texts ask for, and the words for the stances.
    fn settle(
        &mut self,
        root: &std::path::Path,
        form_id: i32,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) -> Result<(), String> {
        if form_id == IN_GAME_FORM {
            self.add_status_art(root, by_name)?;
            self.art.conversions_max = world_integer(root, CONVERSIONS_ROW).unwrap_or(0);
        } else {
            // `EEUIFError` is a form of its own with one look, whichever form it covers.
            self.add_message_art(root, by_name);
        }
        self.pieces.sort_by_key(|p| p.priority);
        let status = self.art.status.iter().flatten().chain(self.art.dialog.as_ref().map(|d| &d.0));
        let chat = self.art.chat_style.as_ref().map(|c| &c.0);
        let areas = self.text_areas.iter().map(|(_, style)| style).chain(self.row_styles.values());
        let texts = self
            .captions
            .iter()
            .chain(&self.paused)
            .chain(self.clock.as_ref().map(|c| &c.0))
            .chain(status)
            .chain(chat)
            .chain(areas);
        self.faces = load_faces(&self.labels, texts);
        // Each check box and radio button asks for its own font (`crate::widgets`).
        for face in self.widgets.items().iter().map(|w| w.face.clone()) {
            if !self.faces.contains_key(&face) {
                let bytes = crate::fonts::read(&face);
                self.faces.extend(bytes.map(|b| (face, b)));
            }
        }
        if form_id == crate::summary::SUMMARY_FORM
            && let Some(face) = self.captions.first().map(|c| c.face.clone())
        {
            self.art.summary_bold = bold_face(&face);
            let bytes = crate::fonts::read(&self.art.summary_bold);
            self.faces.extend(bytes.map(|b| (self.art.summary_bold.clone(), b)));
        }
        // The help label's text (`crate::tool_tips`).
        if let Some(face) = self.help.as_ref().map(|h| h.look.face.clone()) {
            let bytes = crate::fonts::read(&face);
            self.faces.extend(bytes.map(|b| (face, b)));
        }
        // The chat lines' speakers are written in the bold of their face (`FUN_00640c0b`
        // asks the font table for the record's weight with bit 0 set).
        if let Some(bold) = self.art.chat_style.as_ref().map(|_| self.art.chat_bold.clone()) {
            let bytes = crate::fonts::read(&bold);
            self.faces.extend(bytes.map(|b| (bold, b)));
        }
        let styles = [self.upgrade_style.as_ref(), self.art.square_style.as_ref()];
        for face in styles.into_iter().flatten().map(|s| s.face.clone()) {
            if !self.faces.contains_key(&face) {
                let bytes = crate::fonts::read(&face);
                self.faces.extend(bytes.map(|b| (face, b)));
            }
        }
        for face in [self.art.message_face.clone(), self.art.unit_name_face.clone()] {
            if face.is_empty() || self.faces.contains_key(&face) {
                continue;
            }
            let bytes = crate::fonts::read(&face);
            self.faces.extend(bytes.map(|b| (face, b)));
        }
        self.stance_words = stance_words(self.strings.as_deref());
        assert!(self.pieces.windows(2).all(|w| w[0].priority <= w[1].priority), "in order");
        let art = &self.art.graphic_skins;
        assert!(form_id == IN_GAME_FORM || art.is_empty(), "the in-game form's art");
        Ok(())
    }

    /// The message box's art (`crate::message_box`): the gold frame and Tahoma's face.
    fn add_message_art(
        &mut self,
        root: &std::path::Path,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) {
        self.art.message_atlas =
            self.picture_for(root, crate::message_box::ATLAS.to_owned(), by_name);
        if self.grid.is_empty() {
            self.art.dither = None;
        } else {
            self.art.dither = self.picture_for(root, "dither".to_owned(), by_name);
        }
        self.art.message_face = message_face(root, self.strings.as_deref());
        self.art.unit_name_face = crate::unit_names::face(self.strings.as_deref());
        assert!(self.art.message_atlas.is_none_or(|p| p < self.pictures.len()), "a picture");
    }

    /// The in-game form's art the game sets in code: each epoch's textures, the status box's
    /// icons, and each class's button for its portrait.
    fn add_status_art(
        &mut self,
        root: &std::path::Path,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) -> Result<(), String> {
        self.add_skins(root, by_name);
        self.art.stat_icons = self.picture_for(root, STAT_ICONS.to_owned(), by_name);
        self.art.heart = self.picture_for(root, HEART_ICONS.to_owned(), by_name);
        self.art.resource_icons = self.picture_for(root, RESOURCE_ICONS.to_owned(), by_name);
        self.add_message_art(root, by_name);
        self.art.class_buttons = class_buttons(root)?;
        assert!(self.art.stat_icons.is_none_or(|p| p < self.pictures.len()), "a loaded picture");
        assert!(self.art.heart.is_none_or(|p| p < self.pictures.len()), "a loaded picture");
        Ok(())
    }

    /// Loads the pair of interface textures each graphic names (`crate::skin`) for the in-game
    /// form.
    fn add_skins(
        &mut self,
        root: &std::path::Path,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) {
        let loaded = crate::skin::Skins::load(root);
        for (graphic, [first, second]) in loaded.graphics {
            let first = self.picture_for(root, first, by_name);
            let second = self.picture_for(root, second, by_name);
            if let (Some(first), Some(second)) = (first, second) {
                self.art.graphic_skins.insert(graphic, [first, second]);
            }
        }
        let pictures = self.art.graphic_skins.values().flatten();
        assert!(pictures.into_iter().all(|p| *p < self.pictures.len()), "loaded pictures");
        assert!(self.art.graphic_skins.keys().all(|g| *g >= 0), "graphics of the table");
    }

    /// Tells the in-game form the person's player's interface graphic (the tech tree's `+0x4f4`,
    /// `FUN_0064df36`); -1 when none was set.
    pub fn set_graphic(&self, graphic: i32) {
        assert!(graphic >= -1, "a graphic or none");
        self.art.graphic.set(graphic);
        assert_eq!(self.art.graphic.get(), graphic, "kept");
    }

    /// The picture `piece` draws: the interface graphic's texture for the backgrounds that take
    /// it (`FUN_0064df36`), else its own.
    fn skinned(&self, piece: &Piece) -> usize {
        let pair = self.art.graphic_skins.get(&self.art.graphic.get()).copied();
        let picture = match (piece.skin, pair) {
            (Some(which), Some(pair)) => pair[usize::from(which.min(1))],
            _ => piece.picture,
        };
        assert!(picture < self.pictures.len() || matches!(piece.fill, Fill::Solid(..)));
        assert!(piece.skin.is_none() || piece.control.is_none(), "backgrounds only");
        picture
    }

    /// The number of backgrounds drawn.
    #[cfg(test)]
    pub fn pieces(&self) -> usize {
        assert!(self.pieces.len() <= 1 << 12);
        self.pieces.len()
    }

    /// The rectangle a form's backgrounds and controls are laid out in: the screen, not the
    /// form. A dialog's background has the dialog's own offsets (chat's is 0.633 to 0.726 down
    /// the screen, as the chat form is), so its children are placed against the screen; for a
    /// full-screen form the two are the same.
    /// Where `layout` falls on a `width × height` screen, in this form.
    pub fn place_of(&self, layout: &Layout, (width, height): (u32, u32)) -> Rectangle {
        let place = layout.pixels(&self.parent_on(width, height), self.exclusive);
        assert!(width > 0 && height > 0, "a screen");
        assert!(!place.left.is_nan() && !place.top.is_nan(), "a place");
        place
    }

    /// Where the background `id` the game draws itself goes on a screen of `size`.
    pub fn region_place(&self, id: i32, size: (u32, u32)) -> Option<Rectangle> {
        let place = self.regions.get(&id).map(|layout| self.place_of(layout, size));
        assert!(place.is_none() || self.regions.contains_key(&id), "one of the form's");
        assert!(place.is_none_or(|p| p.bottom >= p.top), "a rectangle");
        place
    }

    fn parent_on(&self, width: u32, height: u32) -> Rectangle {
        #[allow(clippy::cast_precision_loss, reason = "small frames")]
        let screen = Rectangle { left: 0.0, top: 0.0, right: width as f32, bottom: height as f32 };
        assert!(screen.right > 0.0 && screen.bottom > 0.0, "a screen with pixels");
        assert!(self.designed_width > 0.0, "a designed width");
        screen
    }

    /// The form's rectangle on a `width × height` screen.
    fn form_on(&self, width: u32, height: u32) -> Rectangle {
        #[allow(clippy::cast_precision_loss, reason = "small frames")]
        let screen = Rectangle { left: 0.0, top: 0.0, right: width as f32, bottom: height as f32 };
        let form = self.form.place(&screen, false);
        assert!(form.left >= screen.left && form.right <= screen.right, "the form on screen");
        assert!(form.top >= screen.top && form.bottom <= screen.bottom, "top to bottom too");
        form
    }

    /// Whether pixel `(x, y)` lies on a panel: a drawn background, one of the game's regions, or
    /// the minimap between its frame's bars.
    /// Clicks there are the interface's, not the world's.
    pub fn covers(&self, (width, height): (u32, u32), (x, y): (i32, i32)) -> bool {
        let form = self.form_on(width, height);
        let parent = self.parent_on(width, height);
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let inside = |r: Rectangle| px >= r.left && px < r.right && py >= r.top && py < r.bottom;
        let on_piece = self.pieces.iter().any(|p| {
            !p.control.is_some_and(|c| c == CANCEL_MODE && self.hidden(c))
                && inside(p.layout.pixels(&parent, self.exclusive))
        });
        let on_region = self.regions.values().any(|l| inside(l.pixels(&parent, self.exclusive)));
        let on_minimap = self.minimap_area(width, height).is_some_and(inside);
        // The command squares lie over the scene, with no background of their own: a square
        // holding a button, and an open sub-panel's button, are the interface's too, as the
        // original's visible buttons take the mouse while hidden ones do not.
        let shown = self.panel_now.get().squares;
        let on_square = shown != 0
            && self.grid.iter().any(|(s, l)| {
                shown & (1u128 << s) != 0 && inside(l.pixels(&parent, self.exclusive))
            });
        let open = self.open_group.get();
        let on_sub_panel = open != 0
            && self.clickable.iter().any(|(l, c)| {
                self.control_groups.get(c) == Some(&open)
                    && inside(l.pixels(&parent, self.exclusive))
            });
        // A timed-rally button stands over the world too, above the squares, while it shows.
        let on_timer = self.rally_left.get() != [0; game::rally_timers::TIMERS]
            && self.clickable.iter().any(|(l, c)| {
                RALLY_TIMES.contains(c)
                    && !self.hidden(*c)
                    && inside(l.pixels(&parent, self.exclusive))
            });
        assert!(form.right > form.left && form.bottom > form.top, "the form has an area");
        assert!(self.pieces.len() + self.regions.len() <= 1 << 12, "a bounded form");
        on_piece || on_region || on_minimap || on_square || on_sub_panel || on_timer
    }

    /// The bitmap that flashes on the minimap (`crate::stage` draws it).
    pub fn flare(&self) -> &crate::minimap_flare::Flare {
        &self.minimap_flare
    }

    /// The minimap pixel showing map point `at` on a map `side` tiles across, as
    /// [`Hud::draw_minimap`] turns it (`crate::stage` puts flares there).
    pub fn minimap_pixel(
        &self,
        (width, height): (u32, u32),
        side: u32,
        at: (f32, f32),
    ) -> Option<(f32, f32)> {
        let area = self.minimap_area(width, height)?;
        let pixel = self.minimap_turn(area, side).pixel(at);
        assert!(pixel.0.is_finite() && pixel.1.is_finite(), "a pixel on numbers");
        assert!(side > 0, "maps have tiles");
        Some(pixel)
    }

    /// The minimap's placement in `area` for a map `side` tiles across: the diamond's sides the
    /// minimap last drew, or for another map a square diamond.
    fn minimap_turn(&self, area: Rectangle, side: u32) -> Orientation {
        let turn = Orientation::fixed(area, self.minimap_sides(side));
        assert_eq!(turn.side, side.max(2), "the map's grid");
        turn
    }

    /// The diamond's two sides of the map the minimap shows, for a grid `side` tiles across.
    fn minimap_sides(&self, side: u32) -> (u32, u32) {
        let (width, height) = self.minimap_dimensions.get();
        let known = width + height == side && width > 0 && height > 0;
        let sides = if known { (width, height) } else { (side / 2, side - side / 2) };
        let sides = (sides.0.max(1), sides.1.max(1));
        assert!(sides.0 > 0 && sides.1 > 0, "a map with both sides");
        assert!(sides.0 + sides.1 == side.max(2), "the map's grid");
        sides
    }

    /// The minimap's area: inside the four bars that frame it, when the form has them.
    pub fn minimap_area(&self, width: u32, height: u32) -> Option<Rectangle> {
        let form = self.form_on(width, height);
        let parent = self.parent_on(width, height);
        let [left, top, right, bottom] = MINIMAP_FRAME
            .map(|id| self.regions.get(&id).map(|l| l.pixels(&parent, self.exclusive)));
        let area = Rectangle {
            left: left?.right,
            top: top?.bottom,
            right: right?.left,
            bottom: bottom?.top,
        };
        assert!(area.left.is_finite() && area.bottom.is_finite(), "placed by layouts");
        assert!(area.left >= form.left - 1.0 && area.right <= form.right + 1.0, "inside the form");
        (area.right > area.left && area.bottom > area.top).then_some(area)
    }

    /// Splits a frame's events: those on a panel stay with the interface, the rest go to the
    /// world. The minimap takes its own (`crate::minimap_mouse`, for a map `side` tiles across):
    /// a left press on it, and every move until the release, give the map point to look at; a
    /// right press gives a map point to order the selection to.
    pub fn route(
        &self,
        events: &[platform::Event],
        (size, _camera): ((u32, u32), &view::scene::Camera),
        side: u32,
    ) -> Routed {
        let area = self.minimap_area(size.0, size.1);
        let orientation = area.map(|a| self.minimap_turn(a, side));
        let parent = self.parent_on(size.0, size.1);
        let mut routed = Routed { world: Vec::with_capacity(events.len()), ..Routed::default() };
        for event in events {
            let at = match *event {
                platform::Event::MouseDown { x, y, .. }
                | platform::Event::MouseUp { x, y, .. }
                | platform::Event::MouseMoved { x, y } => Some((x, y)),
                _ => None,
            };
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let point = at.map(|(x, y)| (x as f32 + 0.5, y as f32 + 0.5));
            let clicked = !matches!(event, platform::Event::MouseMoved { .. });
            let covered = point.filter(|_| clicked && at.is_some_and(|p| self.covers(size, p)));
            let inside = |r: Rectangle, (px, py): (f32, f32)| {
                px >= r.left && px < r.right && py >= r.top && py < r.bottom
            };
            let button = covered.and_then(|p| {
                self.buttons.iter().find(|(l, e, control)| {
                    inside(l.pixels(&parent, self.exclusive), p)
                        && !self.hidden(*control)
                        && self.event_groups.get(e).is_none_or(|g| self.open_group.get() == *g)
                })
            });
            let over =
                covered.is_some_and(|p| button.is_none() && area.is_some_and(|a| inside(a, p)));
            let held = (self.minimap_held.get(), over);
            let step = if self.flaring.get() {
                let exact = point.zip(orientation).and_then(|(p, o)| o.point(p));
                crate::minimap_mouse::flare_step(event, held, exact)
            } else {
                let loose = point.zip(orientation).and_then(|(p, o)| o.loose_point(p));
                crate::minimap_mouse::step(event, held, loose)
            };
            self.minimap_held.set(step.held);
            routed.look = step.look.or(routed.look);
            routed.order = step.order.or(routed.order);
            routed.flare = step.flare.or(routed.flare);
            if step.taken {
                continue;
            }
            if covered.is_none() {
                routed.world.push(*event);
                continue;
            }
            let left_up =
                matches!(event, platform::Event::MouseUp { button: platform::Button::Left, .. });
            let left_down =
                matches!(event, platform::Event::MouseDown { button: platform::Button::Left, .. });
            if let (true, Some((_, event, _))) = (left_down, button) {
                routed.down = Some(*event);
            }
            if let (true, Some((_, event, _))) = (left_up, button) {
                routed.pressed = Some(*event);
            }
        }
        assert!(routed.world.len() <= events.len(), "events are kept or held back, never made");
        assert!(
            routed
                .pressed
                .is_none_or(|e| self.event_groups.get(&e).is_none_or(|g| self.opened() == *g)),
            "a closed sub-panel raises nothing"
        );
        assert!(routed.look.is_none() || area.is_some(), "only the minimap gives a point");
        assert!(routed.order.is_none() || area.is_some(), "only the minimap gives an order");
        assert!(
            routed.pressed.is_none_or(|e| self.buttons.iter().any(|(_, b, _)| *b == e)),
            "a button's event"
        );
        routed
    }

    /// Sets the map's tints the minimap's terrain takes (`crate::scene::tints`), and has the
    /// minimap drawn again.
    pub fn set_minimap_tints(&self, tints: &[[u8; 3]]) {
        let mut kept = self.minimap_tints.borrow_mut();
        kept.clear();
        kept.extend_from_slice(tints);
        self.minimap.borrow_mut().0 = (u32::MAX, 0, 0);
        self.minimap_layer.borrow_mut().forget();
        assert_eq!(kept.len(), tints.len(), "every point's tint");
    }

    /// Draws the running world's minimap into the minimap's area: one pixel per tile, scaled,
    /// under `player`'s fog of war and with the units they see as markers
    /// (`crate::minimap_layer`: the original's 64 × 64 cells).
    pub fn draw_minimap(
        &self,
        (world, player, memory): (&game::world::World<'_>, u8, &[game::remembered::Remembered]),
        palette: view::Palette<'_>,
        (camera, (width, height)): (&view::scene::Camera, (u32, u32)),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let Some(area) = self.minimap_area(width, height) else { return 0 };
        let side = world.map().side();
        assert!(side > 0, "maps have tiles");
        let mut cached = self.minimap.borrow_mut();
        let (made_for, rgb, digest) = &mut *cached;
        let wanted = (world.tick(), player, side);
        let texels = (view::minimap_cells::TEXTURE * view::minimap_cells::TEXTURE) as usize;
        if *made_for != wanted || rgb.len() != texels {
            let tints = self.minimap_tints.borrow();
            let palette = view::Palette { tints: &tints, ..palette };
            *rgb = self.minimap_layer.borrow_mut().picture((world, player, memory), palette);
            (*made_for, *digest) = (wanted, picture_digest(rgb));
        }
        assert_eq!(rgb.len(), texels, "the texture's pixels");
        self.minimap_dimensions.set(world.map().dimensions());
        let turn = self.minimap_turn(area, side);
        assert!(turn.scale > 0.0 && turn.side == side, "a turn for this map");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on screen")]
        let (x0, y0, x1, y1) = (
            area.left as u32,
            area.top as u32,
            (area.right as u32).min(width),
            (area.bottom as u32).min(height),
        );
        // The minimap's pixel at `(px, py)`: the texture's pixel under it, black off the square.
        let pixel = |px: u32, py: u32| {
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let texel = turn.texel((px as f32 + 0.5, py as f32 + 0.5));
            let at = |(tx, ty): (u32, u32)| (ty * view::minimap_cells::TEXTURE + tx) as usize;
            let colour = texel.map_or([0, 0, 0], |t| rgb[at(t)]);
            u32::from(colour[0]) << 16 | u32::from(colour[1]) << 8 | u32::from(colour[2])
        };
        let mut written = 0u32;
        if let Some(quads) = pixels.quads.as_deref_mut() {
            // By what the picture holds, not its tick: most ticks change none of its pixels.
            let version = minimap_version((*digest, player, side), [x0, y0, x1, y1], &turn);
            written = record_minimap(quads, version, [x0, y0, x1, y1], &pixel);
        } else {
            for py in y0..y1 {
                for px in x0..x1 {
                    pixels[(py * width + px) as usize] = pixel(px, py);
                    written += 1;
                }
            }
        }
        drop(cached);
        let (across, down) = self.minimap_sides(side);
        let placement = view::minimap_cells::Placement::new(across, down);
        let corners = view::view_quad::corners(camera, (width, height), &placement)
            .map_or([None; 4], |c| c.map(|p| Some(turn.textured(p))));
        draw_outline(pixels, (width, height), [x0, y0, x1, y1], corners);
        assert!(written <= width * height, "within the frame");
        assert!(x1 >= x0 && y1 >= y0, "the area is not inverted");
        written
    }

    /// The status box for the first selected unit, in its own controls (`EEUIFMGStatusBox`):
    /// the owner's civilization centred in "Civ Name", the unit's name in "Civ Unit Name", its
    /// class's button icon as the portrait, and in "Left Status" the heart (`unit
    /// improvements_02`, the box's bitmap 24 at (1, 81)-(63, 143)), a bar of its hit points
    /// over its class's in green, the bonus above it and "cur/max" below, placed as the status
    /// bar's constructor places them (`bar_pieces`, 006526e7). `civilization`
    /// names the owner's civilization; `portrait` is the class's icon;
    /// `given` is the name an effect gave the class for its owner. Returns the texts drawn.
    pub fn draw_unit_info(
        &self,
        world: &game::world::World<'_>,
        selected: &[u32],
        (civilization, icons, player, given): (
            &str,
            Option<&crate::panel::Buttons>,
            u8,
            Option<&str>,
        ),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        // A unit that died in this frame's ticks without a corpse leaves the selection at the
        // next frame's sweep (`select::Selection::sweep`); until then the panel shows the next.
        // A resource struck to no hit points has no corpse, and stands (`World::felled`).
        let shows = |u: &game::units::Unit| u.alive || u.corpse > 0 || world.felled(u);
        let on_map = |id: &u32| world.unit(*id).filter(|u| shows(u));
        let Some(unit) = selected.iter().find_map(on_map) else { return 0 };
        // The bars' queued levels are only the person's own unit's, whose panel the original
        // refreshes (`EEUIFMainGroup::UpdateQueueCounts` 0065241c); others' stay 0.
        let bars = crate::panel::status_bars(world, player, unit.id);
        let parent = self.parent_on(width, height);
        assert!(shows(unit), "a unit on the map");
        let mut name = [0u16; 128];
        let named = self
            .class_names
            .get(usize::from(unit.class))
            .and_then(|id| u32::try_from(*id).ok())
            .zip(self.strings.as_deref())
            .and_then(|(id, dll)| db::strings::string(dll, id, &mut name).ok());
        let mut title = named.map_or_else(
            || format!("unit {}", unit.class),
            |n| String::from_utf16_lossy(&name[..n]),
        );
        // The class record's own name (`u+0x34` → `+0x4c`), once an effect has set one.
        if let Some(given) = given.filter(|name| !name.is_empty()) {
            given.clone_into(&mut title);
        }
        // A gate's name is followed by its lock, with no space (`UWideString::operator+=`).
        if let Some(caption) = crate::panel::lock_caption(world, unit.id) {
            let mut lock = [0u16; 64];
            let said = self.strings.as_deref().and_then(|dll| {
                db::strings::string(dll, caption, &mut lock).ok().map(|n| &lock[..n])
            });
            title.push_str(&said.map_or_else(String::new, String::from_utf16_lossy));
        }
        let mut drawn = 0u32;
        drawn += self.status_text(0, civilization, None, (width, height), pixels);
        drawn += self.status_text(1, &title, None, (width, height), pixels);
        let button = self.art.class_buttons.get(usize::from(unit.class)).copied().unwrap_or(-1);
        let icon = icons.and_then(|b| b.icon(button));
        if let (Some(layout), Some(icon)) = (self.art.portrait, icon) {
            let mut frame = pixels.frame(width, height);
            let place = layout.pixels(&parent, self.exclusive);
            draw_icon(&mut frame, place, icon, IconState::Rest);
            // Both show only for the person's own unit (`FUN_0064297d`).
            let production = crate::panel::production_progress(world, player, unit.id);
            let upgrade = (unit.owner == player)
                .then(|| world.upgrade_progress(player, unit.class))
                .flatten()
                .map(|(_, total, left)| (total, left));
            draw_portrait_bars(&mut frame, place, (production, upgrade));
            let points = world.points_bought(unit.owner, unit.class).min(game::upgrades::POINTS);
            self.draw_portrait_points(&mut frame, place, points);
        }
        let pressed = self.art.status_press.get().filter(|(_, over)| *over).map(|(b, _)| b);
        for (index, bar) in bars.iter().enumerate() {
            let Some(bar) = bar else { continue };
            let slot = STATUS_BARS[index];
            drawn +=
                self.draw_status_bar(slot, bar, pressed == Some(index), (width, height), pixels);
            if bar.queued > 0 {
                self.draw_queued_levels(slot, bar.queued, (width, height), pixels);
            }
        }
        assert!(drawn <= STATUS_TEXTS_MAX, "the box's texts");
        assert!(bars.iter().flatten().all(|b| b.queued == 0 || unit.owner == player), "own");
        // Some classes' names are empty strings, and so is their title: a hurricane's.
        assert!(!title.contains('\0'), "a string's own characters");
        assert!(parent.right > 0.0, "the panel on screen");
        drawn
    }

    /// The button class `class` names (`dbobjects` `button`), whose icon portrays it.
    pub fn class_button(&self, class: u16) -> Option<i32> {
        let button = self.art.class_buttons.get(usize::from(class)).copied().filter(|b| *b > 0);
        assert!(button.is_none_or(|b| b > 0), "position 0 is no button");
        assert!(
            self.art.class_buttons.len() <= game::classes::CLASS_COUNT_MAX,
            "a table's classes"
        );
        button
    }

    /// Keeps a combo box's text look, border and row sizing (`note_combo` for every combo of
    /// the form, shown or not: the game shows some in code).
    fn note_combo(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
    ) {
        let mut look = self.coded_label(row, position, fonts, String::new());
        look.scaling = self.scaling_of(row);
        let border = u32::try_from(row.border_thickness_pixels().clamp(0, 8)).expect("clamped");
        self.combos.insert(position, (look, border, row.scale_font()));
        let channel = |v: u32| v.min(255);
        let selected = channel(row.selected_list_box_red()) << 16
            | channel(row.selected_list_box_green()) << 8
            | channel(row.selected_list_box_blue());
        self.combo_looks.insert(position, (Backing::of(row), selected));
        assert!(border <= 8, "a thin border");
        assert!(matches!(row.control_type(), 3 | 4 | 32), "a combo box");
    }

    /// Combo box `position`'s closed row on a `width × height` screen, and its text size.
    fn combo_closed(
        &self,
        position: u32,
        font: &view::font::Font<'_>,
        (width, height): (u32, u32),
    ) -> Option<(Rectangle, f32)> {
        let (look, border, scaled) = self.combos.get(&position)?;
        let place = look.layout.pixels(&self.parent_on(width, height), self.exclusive);
        #[allow(clippy::cast_precision_loss, reason = "a screen height")]
        let size = look.scaling.pixels(
            (look.pixels, line_height(font, look.pixels)),
            self.font_room(place),
            height as f32,
        );
        #[allow(clippy::cast_precision_loss, reason = "a thin border")]
        let row =
            if *scaled { 2.0 * *border as f32 + line_height(font, size) } else { COMBO_ROW_PIXELS };
        let closed = Rectangle { bottom: place.top + row, ..place };
        assert!(closed.bottom > closed.top, "a row");
        assert!(size > 0.0, "a text size");
        Some((closed, size))
    }

    /// Combo box `position`'s open list under its closed row: the same width, a row of the
    /// font's line height for each of `count` choices, no lower than the record's rectangle
    /// (`UIControlsTable::CreateComboBox` 10068b00 gives the list the rest of the record's
    /// height); in the user's capture of the original the campaign screen's three choices drop
    /// straight below the row, their list no taller than they are
    /// (`original-campaign-greeks-difficulty-open.png`) **[likely]**. Returns the list's
    /// rectangle and its row height.
    fn combo_list(
        &self,
        position: u32,
        font: &view::font::Font<'_>,
        count: u32,
        (width, height): (u32, u32),
    ) -> Option<(Rectangle, f32)> {
        let (look, border, _) = self.combos.get(&position)?;
        let (closed, size) = self.combo_closed(position, font, (width, height))?;
        let place = look.layout.pixels(&self.parent_on(width, height), self.exclusive);
        let row = line_height(font, size).max(1.0) + 1.0;
        #[allow(clippy::cast_precision_loss, reason = "a few choices and a thin border")]
        let wanted = count as f32 * row + 2.0 * *border as f32;
        let bottom = (closed.bottom + wanted).min(place.bottom.max(closed.bottom + row));
        let list = Rectangle { top: closed.bottom, bottom, ..closed };
        assert!(list.bottom > list.top, "a list with height");
        assert!(row >= 1.0, "rows with height");
        Some((list, row))
    }

    /// Combo box `position`'s clicks in `events`, as `UIComboBox` takes them: a left click on
    /// the closed row opens or closes the list; with it open, a left click on a choice chooses
    /// it and closes the list, and a click anywhere else closes it. `count` is the choices'
    /// number. Returns the choice clicked.
    pub fn combo_events(
        &self,
        position: u32,
        count: u32,
        events: &[platform::Event],
        (width, height): (u32, u32),
    ) -> Option<u32> {
        let (look, border, _) = self.combos.get(&position)?;
        let bytes = self.faces.get(&look.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let font = bytes.and_then(|b| view::font::Font::parse(b).ok())?;
        let (closed, _) = self.combo_closed(position, &font, (width, height))?;
        let (list, row) = self.combo_list(position, &font, count, (width, height))?;
        #[allow(clippy::cast_precision_loss, reason = "a thin border")]
        let inner = list.top + *border as f32;
        let mut chosen = None;
        for event in events {
            let open = self.open_combo.get() == Some(position);
            let held = open && self.scroll_combo(event, (list, row, *border), count);
            if let (true, false, &platform::Event::MouseMoved { x, y }) = (open, held, event) {
                self.combo_follows((x, y), (list, row, inner));
            }
            let platform::Event::MouseUp { button, x, y } = *event else { continue };
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let within = |r: Rectangle| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
            if held {
                continue;
            }
            if open && within(list) && y >= inner {
                let top = self.combo_scroll.borrow().0.top();
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a row")]
                let line = top + ((y - inner) / row) as u32;
                if line < count && button == platform::Button::Left {
                    chosen = Some(line);
                }
                self.open_combo.set(None);
            } else if button == platform::Button::Left && within(closed) {
                self.open_combo.set(if open { None } else { Some(position) });
                // A list opens afresh: it scrolls to the line set as it is drawn.
                self.combo_scroll.borrow_mut().0 = view::controls::ListBox::new(0, 1);
            } else if open {
                self.open_combo.set(None);
            }
        }
        assert!(chosen.is_none_or(|c| c < count), "one of the choices");
        assert!(closed.right >= closed.left, "a row with width");
        chosen
    }

    /// The open combo's list selects the line under the moving mouse `(x, y)`, a combo's list
    /// being one that selects by itself (`UIListBox+0x12c`, `MouseMove` 10015244 and 00649012):
    /// the last line showing for a place below the lines, none past the choices. The combo's own
    /// choice changes only with the click.
    fn combo_follows(&self, (x, y): (i32, i32), (place, row, inner): (Rectangle, f32, f32)) {
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        if x < place.left || x >= place.right || y < inner || y >= place.bottom {
            return;
        }
        let list = &mut self.combo_scroll.borrow_mut().0;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a row")]
        let line = list.top() + (((y - inner) / row) as u32).min(list.page() - 1);
        let top = list.top();
        if line < list.count() {
            list.select(line);
        }
        assert!(list.page() >= 1, "a line at least");
        assert_eq!(list.top(), top, "a line that shows does not scroll the list");
    }

    /// The open combo's list of `count` lines in `(place, row, border)`: made when it opens,
    /// its page the rows that fit.
    fn combo_lines(&self, (place, row, border): (Rectangle, f32, u32), count: u32) {
        assert!(row >= 1.0, "rows with height");
        #[allow(clippy::cast_precision_loss, reason = "a thin border")]
        let inner = place.bottom - place.top - 2.0 * border as f32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few rows")]
        let page = ((inner + 0.5) / row).max(1.0) as u32;
        let mut kept = self.combo_scroll.borrow_mut();
        if kept.0.count() != count || kept.0.page() != page {
            *kept = (view::controls::ListBox::new(count, page), view::scroll::Scrolling::default());
        }
        assert!(kept.0.page() >= 1, "a line at least");
    }

    /// Scrolls the open combo's list with `event`: the wheel, and its scroll bar when the lines
    /// overflow (`UIListBox::CheckScrollBar` 10015499). Returns whether the bar had the button,
    /// so its release chooses no line.
    fn scroll_combo(
        &self,
        event: &platform::Event,
        (place, row, border): (Rectangle, f32, u32),
        count: u32,
    ) -> bool {
        self.combo_lines((place, row, border), count);
        let mut kept = self.combo_scroll.borrow_mut();
        let (list, scrolling) = &mut *kept;
        let (_, Some(bar)) = list_parts(place, 0.0, list) else { return false };
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let at = |x: i32, y: i32| (x as f32 + 0.5, y as f32 + 0.5);
        let held = scrolling.held().is_some();
        match *event {
            platform::Event::Wheel { delta_y_thousandths, .. } => {
                list.scroll(view::scroll::wheel_lines(i64::from(delta_y_thousandths)));
            }
            platform::Event::MouseDown { button: platform::Button::Left, x, y } => {
                scrolling.press((&bar, list), at(x, y), 0);
            }
            platform::Event::MouseMoved { x, y } => scrolling.hold((&bar, list), at(x, y), 0),
            platform::Event::MouseUp { button: platform::Button::Left, x, y } => {
                scrolling.release((&bar, list), at(x, y));
            }
            _ => {}
        }
        assert!(list.top() <= list.range(), "within the scroll");
        assert_eq!(list.count(), count, "the combo's own lines");
        held
    }

    /// Whether the form has combo box `position`'s record.
    pub fn combo_known(&self, position: u32) -> bool {
        let known = self.combos.contains_key(&position);
        assert!(self.combos.len() < 1 << 12, "a form's combos");
        known
    }

    /// Whether combo box `position`'s list is open.
    pub fn combo_open(&self, position: u32) -> bool {
        self.open_combo.get() == Some(position)
    }

    /// The open combo list's selected line, for tests.
    #[cfg(test)]
    pub fn combo_line(&self) -> Option<u32> {
        self.combo_scroll.borrow().0.selected()
    }

    /// Combo box `position`'s open list of `count` choices and its row height, for tests.
    #[cfg(test)]
    pub fn combo_list_place(
        &self,
        position: u32,
        count: u32,
        size: (u32, u32),
    ) -> Option<(Rectangle, f32)> {
        let (look, _, _) = self.combos.get(&position)?;
        let bytes = self.faces.get(&look.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let font = bytes.and_then(|b| view::font::Font::parse(b).ok())?;
        self.combo_list(position, &font, count, size)
    }

    /// Draws combo box `position` showing choice `selected` of `choices` (`UIComboBox::UIComboBox`
    /// 10065bda and `DrawPolygons` 10066621): a row [`COMBO_ROW_PIXELS`] high from the control's
    /// top on the record's background, its border, the button square at its right in the
    /// control atlas's combo cell (pressed while the list is open), and the text in a label
    /// filling the rest less a pixel at the bottom, flush left a pixel inside its border and centred down (a
    /// text label's placing, section 4.2). With the list open, the choices below it
    /// ([`Hud::combo_list`]) on the record's background, the list's selected line on the
    /// record's selected colour: the choice as it opens, then the one under the mouse
    /// ([`Hud::combo_follows`]), as the user's capture of the original shows them (solid black, the
    /// chosen row blue). Returns whether it drew.
    pub fn draw_combo(
        &self,
        position: u32,
        (choices, selected): (&[String], u32),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        assert!(choices.is_empty() || (selected as usize) < choices.len(), "a choice shown");
        let Some((look, border, _)) = self.combos.get(&position) else { return false };
        let bytes = self.faces.get(&look.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return false };
        let Some((closed, size)) = self.combo_closed(position, &font, (width, height)) else {
            return false;
        };
        let (backing, chosen) = self.combo_looks.get(&position).copied().unwrap_or((
            Backing { colour: 0, opacity: 0.0, bar_opacity: 0.0, border: *border },
            0x0000_00ff,
        ));
        let open = self.combo_open(position);
        let row = closed.bottom - closed.top;
        // The button is a square up to the record's right edge, under the label's last column
        // (the constructor 10065bda: the label as wide as the record less the button, a pixel
        // less high than the row, with the record's background and border); in a frame too small
        // for both the button alone.
        let right = (closed.right - 1.0).max(closed.left);
        let button = Rectangle { left: (right - row).max(closed.left), right, ..closed };
        let label = Rectangle { right: button.left + 1.0, ..closed };
        let mut frame = pixels.frame(width, height);
        if let Some(atlas) = self.widgets.atlas() {
            let clip = Rectangle { left: 0.0, top: 0.0, right: 65_535.0, bottom: 65_535.0 };
            let cell = view::controls::combo_cell(open);
            view::interface::blit(&mut frame, (button, clip), atlas, cell, true);
        }
        backing.draw(&mut frame, label);
        let text = choices.get(selected as usize).map_or("", String::as_str);
        let written = Self::written(label);
        #[allow(clippy::cast_precision_loss, reason = "a thin border")]
        let placing = TextPlacing { alignment: 0, border: *border as f32, fit: false };
        let at = (placing.left(written, 0.0), centred_baseline(&font, size, written));
        let mut scratch = crate::text_scratch::take();
        let look_of = (size, look.colour, look.shadow);
        shadowed_text(&font, text, look_of, at, &mut frame, &mut scratch);
        let count = u32::try_from(choices.len()).unwrap_or(u32::MAX);
        if open && let Some((list, line)) = self.combo_list(position, &font, count, (width, height))
        {
            self.combo_lines((list, line, *border), count);
            let mut kept = self.combo_scroll.borrow_mut();
            if kept.0.selected().is_none() {
                kept.0.select(selected);
            }
            let (parts, bar) = list_parts(list, 0.0, &kept.0);
            backing.draw(&mut frame, parts);
            #[allow(clippy::cast_precision_loss, reason = "a thin border")]
            let edge = backing.border as f32;
            let first = kept.0.top();
            let shown = choices.iter().enumerate().skip(first as usize);
            for (index, choice) in shown.take(kept.0.page() as usize) {
                #[allow(clippy::cast_precision_loss, reason = "a few choices")]
                let top = list.top + edge + (index - first as usize) as f32 * line;
                let bounds = Rectangle {
                    left: parts.left + edge,
                    top,
                    right: parts.right - edge,
                    bottom: top + line,
                };
                if kept.0.selected().is_some_and(|s| s as usize == index) {
                    view::controls::fill(&mut frame, bounds, chosen);
                }
                let at = (bounds.left, centred_baseline(&font, size, bounds));
                shadowed_text(&font, choice, look_of, at, &mut frame, &mut scratch);
            }
            if let (Some(bar), Some(atlas)) = (bar, self.widgets.atlas()) {
                let look = (kept.1.held(), (0, backing.bar_opacity));
                view::scroll::draw_bar(&mut frame, (&bar, &kept.0), atlas, look);
            }
        }
        assert!(button.right - button.left <= row, "a square button, or what there is room for");
        assert!(label.right <= button.left + 1.0, "the text beside the button");
        true
    }

    /// Keeps the in-game form's labels the game fills in code: the notice, the statistics and
    /// the status box's.
    fn note_labels(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
    ) {
        let before = self.art.statistics.len();
        self.note_paused(row, position, fonts);
        self.note_clock(row, position, fonts);
        self.note_statistics(row, position, fonts);
        self.note_status(row, position, fonts);
        assert!(self.art.statistics.len() <= before + 1, "a label at most");
        assert!(self.art.statistics.len() <= STATISTICS_LABELS.len(), "three labels");
    }

    /// Keeps a statistics label (`STATISTICS_LABELS`) of the in-game form with its heading.
    fn note_statistics(
        &mut self,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        fonts: &db::Table<'_>,
    ) {
        let Some(index) = STATISTICS_LABELS.iter().position(|p| *p == position) else { return };
        let mut text = [0u16; 64];
        let Some(dll) = self.strings.as_deref() else { return };
        let Ok(length) = db::strings::string(dll, STATISTICS_STRINGS[index], &mut text) else {
            return;
        };
        let font = u32::try_from(row.font_index())
            .ok()
            .and_then(|f| fonts.record(f))
            .and_then(db::generated::dbuifonts::Row::new);
        #[allow(clippy::cast_precision_loss, reason = "a small height")]
        let pixels = font.map_or(12.0, |f| f.height_pixels().clamp(6, 64) as f32);
        let channel = |v: u32| v.min(255);
        let colour = channel(row.text_red()) << 16
            | channel(row.text_green()) << 8
            | channel(row.text_blue());
        assert_eq!(self.art.statistics.len(), index, "the labels in table order");
        let backing = channel(row.background_red()) << 16
            | channel(row.background_green()) << 8
            | channel(row.background_blue());
        self.art.statistics_backing = (backing, row.background_opacity().clamp(0.0, 1.0));
        self.art.statistics.push(Caption {
            control: position,
            layout: layout_of!(row),
            text: String::from_utf16_lossy(&text[..length]),
            colour,
            pixels,
            face: face_path(self.strings.as_deref(), font),
            focused: colour,
            scaling: crate::font_size::Scaling::Fixed,
            placing: None,
            shadow: false,
        });
        assert!(self.art.statistics.len() <= STATISTICS_LABELS.len(), "three labels");
    }

    /// Draws the statistics group's labels for `player` (`EEUIFMGGStatistics::Update` 00651497
    /// and `UpdateStatisticsText_00651561`): the conversions made over their limit, the
    /// wonders to win, and the epoch wonders open in, each flush left in its label's font.
    /// Returns the labels drawn.
    pub fn draw_statistics(
        &self,
        (world, player): (&game::world::World<'_>, u8),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let [Some(conversions), Some(wonders), Some(open)] =
            [0, 1, 2].map(|i| self.art.statistics.get(i))
        else {
            return 0;
        };
        let Some(state) = world.player(player) else { return 0 };
        let epoch = wonder_epoch(world.starting_epoch(player), world.highest_epoch(player));
        let mut name = [0u16; 64];
        let found = self.strings.as_deref().and_then(|dll| {
            db::strings::string(dll, EPOCH_NAMES + u32::from(epoch), &mut name).ok()
        });
        let epoch_name = String::from_utf16_lossy(&name[..found.unwrap_or(0)]);
        let converted = state.statistics.last(game::statistics::CONVERTED);
        let texts = statistics_texts(
            [&conversions.text, &wonders.text, &open.text],
            (converted, self.art.conversions_max),
            world.wonders_needed(),
            &epoch_name,
        );
        let parent = self.parent_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        let mut drawn = 0u32;
        for (label, text) in [conversions, wonders, open].into_iter().zip(&texts) {
            let bytes = self.faces.get(&label.face).or_else(|| self.faces.get(SYSTEM_FONT));
            let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { continue };
            let place = label.layout.pixels(&parent, self.exclusive);
            solid(&mut frame, place, self.art.statistics_backing);
            let ascent = font.line(label.pixels).0;
            let at = (place.left, place.top + (place.bottom - place.top + ascent * 0.72) * 0.5);
            let style = (label.pixels, label.colour);
            view::font::draw_text(&font, text, style, at, &mut frame, &mut scratch);
            drawn += 1;
        }
        assert!(drawn <= 3, "three labels");
        assert!(epoch < 14, "an epoch of the tree");
        drawn
    }

    /// Keeps the game's own controls drawn apart from the pieces: the icon bar (whose texture
    /// is not a piece: true) and the saved-group buttons (pieces as well).
    fn note_game_control(
        &mut self,
        root: &std::path::Path,
        row: &db::generated::dbuicontrols::Row<'_>,
        position: u32,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) -> bool {
        let kind = row.control_type();
        if kind == ICON_BAR {
            self.note_icon_bar(root, row, by_name);
        } else if kind == SAVED_GROUP {
            self.note_group_button(row, position);
        }
        assert!(self.art.group_buttons.len() <= 256, "a bounded table");
        assert!(kind != ICON_BAR || row.form_id() == IN_GAME_FORM, "the in-game form's bar");
        kind == ICON_BAR
    }

    /// Keeps the icon bar's place and its frame picture (`EEUICUnitIconBar::EEUICUnitIconBar`
    /// 006438cf makes the bitmap from the record's normal texture and region).
    fn note_icon_bar(
        &mut self,
        root: &std::path::Path,
        row: &db::generated::dbuicontrols::Row<'_>,
        by_name: &mut std::collections::BTreeMap<String, usize>,
    ) {
        assert_eq!(row.control_type(), ICON_BAR, "the icon bar's record");
        let name = world_builder::files::base(row.normal_texture_file());
        let Some(picture) = self.picture_for(root, name, by_name) else { return };
        self.art.icon_bar =
            Some((layout_of!(row), picture, normal_source(row), row.normal_has_alpha()));
        assert!(picture < self.pictures.len(), "a loaded frame");
    }

    /// Keeps a saved-group button: its group, and that it can be pressed and clicked (it is a
    /// `UIButton`, pressed while held, with its record's button sound).
    fn note_group_button(&mut self, row: &db::generated::dbuicontrols::Row<'_>, position: u32) {
        assert_eq!(row.control_type(), SAVED_GROUP, "a saved-group button's record");
        let index = u32::try_from(row.form_index()).unwrap_or(0);
        let group = u8::try_from((index + GROUP_OFFSET) % 256).expect("a byte");
        let sound = world_builder::files::base(row.sound_file());
        if !sound.is_empty() {
            self.control_sounds.insert(position, sound);
        }
        self.clickable.push((layout_of!(row), position));
        self.art.group_buttons.push((group, position));
        assert!(self.art.group_buttons.len() <= 256, "a group a byte names");
    }

    /// The icon bar's strip for `count` icons on a `width × height` frame (`crate::icon_bar`).
    pub fn icon_strip(&self, (width, height): (u32, u32), count: u32) -> Option<icon_bar::Strip> {
        let (layout, ..) = self.art.icon_bar?;
        let r = rounded(layout.pixels(&self.parent_on(width, height), self.exclusive));
        let place = icon_bar::Place { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
        let strip = icon_bar::Strip::new(place, count);
        assert!(strip.count <= count, "no more icons than units");
        Some(strip)
    }

    /// Draws the icon bar's `icons` (`EEUICUnitIconBar::DrawPolygons` 00643c7f), first to last
    /// so later icons lie over earlier ones: the class's picture under a black band, the health
    /// bar on the band, green to the unit's share and red after it, the frame over the whole
    /// icon, and a red outline round the icons collected with Shift. Returns the icons drawn.
    pub fn draw_icon_bar(
        &self,
        icons: &[BarIcon<'_>],
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let count = u32::try_from(icons.len()).unwrap_or(u32::MAX);
        let (Some(strip), Some((_, picture, source, alpha))) =
            (self.icon_strip(size, count), self.art.icon_bar)
        else {
            return 0;
        };
        let form = self.form_on(size.0, size.1);
        let mut frame = pixels.frame(size.0, size.1);
        let (w, h, texels) = &self.pictures[picture];
        let bevel_picture = Picture { width: *w, height: *h, texels };
        let rect = |p: icon_bar::Place| Rectangle {
            left: p.left,
            top: p.top,
            right: p.right,
            bottom: p.bottom,
        };
        for (index, icon) in (0..strip.count).zip(icons) {
            if let Some(picture) = icon.picture {
                draw_icon(&mut frame, rect(strip.picture(index)), picture, IconState::Rest);
            }
            solid(&mut frame, rect(strip.band(index)), (0, 1.0));
            let (green, red) = strip.health(index, icon.health);
            solid(&mut frame, rect(red), (0x00ff_0000, 1.0));
            solid(&mut frame, rect(green), (0x0000_ff00, 1.0));
            let place = rect(strip.frame(index));
            view::interface::blit(&mut frame, (place, form), bevel_picture, source, alpha);
            if icon.collected {
                outline(&mut frame, place, 0x00ff_0000);
            }
        }
        assert!(strip.count as usize <= icons.len(), "an icon per unit at most");
        assert!(picture < self.pictures.len(), "a loaded frame");
        strip.count
    }

    /// The saved group whose button is under `(x, y)` on a `width × height` frame.
    pub fn group_button_at(&self, (width, height): (u32, u32), (x, y): (i32, i32)) -> Option<u8> {
        let parent = self.parent_on(width, height);
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let layout = |position: u32| self.clickable.iter().find(|(_, p)| *p == position);
        let found = self.art.group_buttons.iter().find(|(_, position)| {
            layout(*position).is_some_and(|(l, _)| {
                let r = l.pixels(&parent, self.exclusive);
                px >= r.left && px < r.right && py >= r.top && py < r.bottom
            })
        });
        assert!(self.art.group_buttons.len() <= 256, "a bounded table");
        found.map(|(group, _)| *group)
    }

    /// Draws each set group's leader's picture on its button, then the button's own picture
    /// over it as the original does (`EEUIBSavedGroup::DrawPolygons` 0063f782 draws the icon,
    /// then `UIButton::DrawPolygons`). `icons` gives each group's picture. Returns the icons
    /// drawn.
    pub fn draw_group_icons(
        &self,
        icons: &[(u8, &Icon)],
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let parent = self.parent_on(width, height);
        let form = self.form_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut drawn = 0u32;
        for (group, position) in &self.art.group_buttons {
            let Some((_, icon)) = icons.iter().find(|(g, _)| g == group) else { continue };
            let Some(piece) = self.pieces.iter().find(|p| p.control == Some(*position)) else {
                continue;
            };
            let place = piece.layout.pixels(&parent, self.exclusive);
            draw_icon(&mut frame, place, icon, IconState::Rest);
            let piece = self.look_of(piece);
            let (w, h, texels) = &self.pictures[piece.picture];
            let picture = Picture { width: *w, height: *h, texels };
            view::interface::blit(&mut frame, (place, form), picture, piece.source, piece.alpha);
            drawn += 1;
        }
        assert!(drawn as usize <= icons.len(), "an icon per group at most");
        assert!(drawn as usize <= self.art.group_buttons.len(), "on the buttons there are");
        drawn
    }

    /// The scenario messages' box and its inner rectangle on a `width × height` frame: the
    /// control's rectangle, and the text's room inside its border and a pixel more
    /// (`UITLScrolling::UITLScrolling` 1007d0ff: left + border + 1 to right − border − 1).
    pub fn dialog_places(&self, (width, height): (u32, u32)) -> Option<(Rectangle, Rectangle)> {
        let (caption, border, ..) = self.art.dialog.as_ref()?;
        let place = caption.layout.pixels(&self.parent_on(width, height), self.exclusive);
        #[allow(clippy::cast_precision_loss, reason = "a thin border")]
        let inset = *border as f32 + 1.0;
        let inner = Rectangle {
            left: place.left + inset,
            top: place.top + inset,
            right: place.right - inset,
            bottom: place.bottom - inset,
        };
        assert!(inner.right > inner.left && inner.bottom > inner.top, "room for text");
        assert!(*border <= 8, "a thin border");
        Some((place, inner))
    }

    /// Draws a scenario message in its box (`FUN_0064e711`): the label's background at its
    /// opacity, its border sunken (the label's border type 0, dark at the top and left), the
    /// text wrapped to the inner width in the label's font and colour, one line a font height,
    /// scrolled up `scrolled_by` pixels, the lines partly out of the room cut at its edges
    /// (`UIForm::DrawClippedText`); and the speaker's `portrait`
    /// scaled into the portrait's control beside it. `(elapsed, length)` is how far the message
    /// is through its time. Returns the lines drawn.
    pub fn draw_dialog(
        &self,
        text: &str,
        (elapsed_ms, length_ms): (u64, u64),
        portrait: Option<&(u32, u32, Vec<u32>)>,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let (Some((caption, border, fill, opacity)), Some((place, inner))) =
            (self.art.dialog.as_ref(), self.dialog_places((width, height)))
        else {
            return 0;
        };
        let bytes = self.faces.get(&caption.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return 0 };
        let line = line_height(&font, caption.pixels);
        let measure = |s: &str| -> f32 { font.width(s.chars(), caption.pixels) };
        let lines = crate::stage::wrap(text, inner.right - inner.left, &measure);
        let room = inner.bottom - inner.top;
        let up = crate::stage::scrolled_by((lines.len(), line, room), (elapsed_ms, length_ms));
        let mut frame = pixels.frame(width, height);
        solid(&mut frame, place, (*fill, *opacity));
        bevel(&mut frame, place, *border, false);
        if let (Some(layout), Some(icon)) = (self.art.dialog_portrait, portrait) {
            draw_icon(
                &mut frame,
                layout.pixels(&self.parent_on(width, height), self.exclusive),
                icon,
                IconState::Rest,
            );
        }
        let mut scratch = crate::text_scratch::take();
        let ascent = font.line(caption.pixels).0;
        let mut drawn = 0u32;
        for (row, words) in (0u16..).zip(&lines) {
            let top = inner.top + f32::from(row) * line - up;
            if top + line <= inner.top || top >= inner.bottom {
                continue;
            }
            let at = (inner.left, top + ascent);
            view::font::draw_text_within(
                &font,
                words,
                (caption.pixels, caption.colour),
                at,
                [f32::NEG_INFINITY, inner.top, f32::INFINITY, inner.bottom],
                &mut frame,
                &mut scratch,
            );
            drawn += 1;
        }
        assert!(drawn as usize <= lines.len(), "a line once at most");
        assert!(line > 0.0 && up >= 0.0, "lines a font high, scrolled upward");
        drawn
    }

    /// The techs' and classes' name texts, for the panel's help strings.
    pub fn help_names(&self) -> (&crate::help_text::TechTexts, &[i32]) {
        assert!(self.class_names.len() <= game::classes::CLASS_COUNT_MAX, "the game's classes");
        (&self.tech_texts, &self.class_names)
    }

    /// The face the names over units are written in (`crate::unit_names`), or the fallback.
    pub fn unit_name_font(&self) -> Option<view::font::Font<'_>> {
        let face = self.faces.get(&self.art.unit_name_face).or_else(|| self.faces.get(SYSTEM_FONT));
        let font = face.and_then(|b| view::font::Font::parse(b).ok());
        assert!(font.is_none_or(|f| f.units_per_em > 0), "a font with an em");
        assert!(face.is_some() || font.is_none(), "a font from a face's bytes");
        font
    }

    /// The language DLL's bytes, for strings the game reads in code.
    pub fn strings(&self) -> Option<&[u8]> {
        let strings = self.strings.as_deref();
        assert!(strings.is_none_or(|s| !s.is_empty()), "a DLL has bytes");
        assert!(self.designed_width > 0.0, "a loaded form");
        strings
    }

    /// The lines `text` wraps to in the message box's label at `pixels`, and the face it is
    /// drawn in; none without a face.
    fn message_lines(&self, text: &str, room: f32, pixels: f32) -> Option<(Vec<String>, &[u8])> {
        let face = self.faces.get(&self.art.message_face).or_else(|| self.faces.get(SYSTEM_FONT));
        let bytes = face?.as_slice();
        let font = view::font::Font::parse(bytes).ok()?;
        let measure = |s: &str| -> f32 { font.width(s.chars(), pixels) };
        let lines = crate::stage::wrap(text, room.max(1.0), &measure);
        assert!(lines.len() <= 64 * 4096, "bounded by the wrap");
        assert!(pixels > 0.0, "a size");
        Some((lines, bytes))
    }

    /// Draws the message box (`crate::message_box`) over a `width × height` frame: the
    /// generic background's fill and gold frame, each shown button's translucent white with
    /// its label centred, and the text's lines centred across the label from its top: a
    /// multi-line `UITextLabel` (`EEUIFError` makes one with no border, centred) stacks its lines
    /// a font's height apart from one pixel inside its top (`UITextLabel` 1007b966, `DrawTextA`
    /// 1007c4ec). Returns the pixels written.
    pub fn draw_message_box(
        &self,
        shown: &crate::message_box::MessageBox,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        use crate::message_box as mb;
        let probe = shown.layout((width, height), 0);
        let room = probe.text.right - probe.text.left - 1.0 - LABEL_BAR_ROOM;
        let Some((lines, bytes)) = self.message_lines(&shown.text, room, probe.font_pixels) else {
            return 0;
        };
        let Ok(font) = view::font::Font::parse(bytes) else { return 0 };
        let layout = shown.layout((width, height), u32::try_from(lines.len()).unwrap_or(u32::MAX));
        let to = |p: mb::Place| Rectangle {
            left: p.left,
            top: p.top,
            right: p.right + 1.0,
            bottom: p.bottom + 1.0,
        };
        let mut frame = pixels.frame(width, height);
        let mut written = solid(&mut frame, to(layout.background), (mb::FILL, 1.0));
        if let Some(atlas) = self.art.message_atlas.and_then(|a| self.pictures.get(a)) {
            let picture = Picture { width: atlas.0, height: atlas.1, texels: &atlas.2 };
            written += draw_frame(&mut frame, to(layout.background), picture, (layout.scale, true));
        }
        let wide = |s: &str| -> f32 { font.width(s.chars(), layout.font_pixels) };
        let line = line_height(&font, layout.font_pixels);
        let ascent = font.line(layout.font_pixels).0;
        let mut scratch = crate::text_scratch::take();
        let mut write = |frame: &mut Frame<'_>, words: &str, (centre, top): (f32, f32)| {
            let at = (centre - wide(words) * 0.5, top + ascent);
            let style = (layout.font_pixels, mb::TEXT_COLOUR);
            view::font::draw_text(&font, words, style, at, frame, &mut scratch);
        };
        for (slot, place) in layout.buttons.iter().enumerate() {
            let (Some(place), Some(label)) = (place, shown.labels[slot].as_ref()) else { continue };
            written += solid(&mut frame, to(*place), (mb::BUTTON_COLOUR, mb::BUTTON_OPACITY));
            let middle = (place.left + place.right + 1.0) * 0.5;
            let top = (place.top + place.bottom + 1.0 - line) * 0.5;
            write(&mut frame, label, (middle, top));
        }
        let text = layout.text;
        let centre = (text.left + 1.0 + text.right - LABEL_BAR_ROOM) * 0.5;
        for (row, words) in (0u16..).zip(&lines) {
            let top = text.top + 1.0 + f32::from(row) * line;
            if top + line > text.bottom + 1.5 {
                break;
            }
            write(&mut frame, words, (centre, top));
        }
        assert!(line > 0.0, "lines a font high");
        assert!(layout.background.right > layout.background.left, "a box with width");
        written
    }

    /// The top bar's title: the name of the epoch the person's player is in, centred in its
    /// label as the game sets it **[likely: the label's filler is not read; the original's
    /// screenshot shows "Industrial Age" there]**. Returns whether it drew.
    pub fn draw_title(
        &self,
        epoch: u8,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let mut text = [0u16; 64];
        let id = EPOCH_NAMES + u32::from(epoch);
        let found =
            self.strings.as_deref().and_then(|dll| db::strings::string(dll, id, &mut text).ok());
        let Some(length) = found.filter(|n| *n > 0) else { return 0 };
        let name = String::from_utf16_lossy(&text[..length]);
        assert!(epoch < 64, "an epoch of the tree");
        assert!(!name.is_empty(), "a name to show");
        self.status_text(3, &name, None, (width, height), pixels)
    }

    /// The hit-point bar's queued levels (`EEUIFMGStatusBar::CopyData` 00652da4 and
    /// `DrawTextA` 00652e8d: the number, when above 0, in white from the control's top left
    /// plus twice its border, the text its constructor places there).
    fn draw_queued_levels(
        &self,
        slot: usize,
        queued: u32,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) {
        assert!(queued > 0, "only a count above zero is drawn");
        assert!(STATUS_BARS.contains(&slot), "a status bar's slot");
        let Some(status) = self.art.status[slot].as_ref() else { return };
        let place = status.layout.pixels(&self.parent_on(width, height), self.exclusive);
        let border = self.upgrade_style.as_ref().map_or(1, |s| s.border);
        let style = self.count_style(status);
        assert!(border <= 8, "a thin border");
        let mut frame = pixels.frame(width, height);
        self.draw_styled(inset(place, border), &queued.to_string(), &style, &mut frame);
    }

    /// The points of upgrades the unit's class has, over its portrait when there are any
    /// (`EEUICPortrait`'s text, `+0xa0`, which `FUN_0064297d` writes): white, in Tahoma 12 bold
    /// with its shadow (`dbuifonts` 0x36, the squares' face), at the size half the portrait's
    /// height gives (00642177), flush right from its top right corner (`TA_RIGHT`).
    fn draw_portrait_points(&self, frame: &mut Frame<'_>, place: Rectangle, points: u32) -> bool {
        assert!(points <= game::upgrades::POINTS, "ten at most");
        let Some(style) = self.art.square_style.as_ref().filter(|_| points > 0) else {
            return false;
        };
        let half = (place.bottom - place.top) * 0.5;
        let pixels = crate::font_size::closest(half);
        let style = UpgradeStyle { colour: 0x00ff_ffff, shadow: true, pixels, ..style.clone() };
        let bytes = self.faces.get(&style.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return false };
        let text = points.to_string();
        let wide: f32 = font.width(text.chars(), pixels.clamp(6.0, 64.0));
        assert!(wide > 0.0 && wide.is_finite(), "digits have a width");
        self.draw_styled(Rectangle { left: place.right - wide, ..place }, &text, &style, frame)
    }

    /// The style a queued-levels count is written in: the squares' (Tahoma 12 bold with its
    /// shadow; the original's is the form's font **[likely]**) in white, or the status caption's.
    fn count_style(&self, status: &Caption) -> UpgradeStyle {
        let style = self.art.square_style.clone().map_or_else(
            || UpgradeStyle {
                pixels: status.pixels,
                face: status.face.clone(),
                ..UpgradeStyle::default()
            },
            |s| UpgradeStyle { colour: 0x00ff_ffff, ..s },
        );
        assert!(style.pixels >= 6.0, "a readable size");
        assert!(!style.face.is_empty(), "a face");
        style
    }

    /// A status bar in its control (`EEUIFMGStatusBar`: `DrawPolygons` 00652e4d, `DrawTextA`
    /// 00652e8d), its pieces placed as `bar_pieces` places them: the button's own fill and
    /// border when it can be clicked and is not dimmed (`UIButton::DrawPolygons` only with
    /// `+0x14e`; `EEUIBUpgrade::ApplyDimmed_00640aa3` takes a dimmed one's opacity and border to
    /// 0), the gauge's picture, one pixel down and right while `pressed`, the bar's grey ground
    /// and its fill in the gauge's colour, and the bonus over it and "cur/max" under it, both
    /// flush right. Returns the texts drawn.
    fn draw_status_bar(
        &self,
        slot: usize,
        bar: &crate::panel::StatusBar,
        pressed: bool,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        use crate::panel::Gauge;
        assert!(STATUS_BARS.contains(&slot), "a status bar's slot");
        assert!(!pressed || bar.clickable, "only a clickable bar is pressed");
        let Some(status) = self.art.status[slot].as_ref() else { return 0 };
        let place = status.layout.pixels(&self.parent_on(width, height), self.exclusive);
        let style = self.upgrade_style.as_ref();
        let border = style.map_or(1, |s| s.border);
        #[allow(clippy::cast_precision_loss, reason = "a thin border")]
        let pieces = bar_pieces(Self::written(place), border as f32);
        let mut frame = pixels.frame(width, height);
        if let (true, false, Some(style)) = (bar.clickable, bar.dimmed, style) {
            solid(&mut frame, within(place), (style.fill, style.opacity));
            faint_bevel(&mut frame, place, (style.border, style.opacity), true);
        }
        let (source, colour) = match bar.gauge {
            Gauge::HitPoints => (GAUGE_ICONS[0], HEALTH_GREEN),
            Gauge::Flight => (GAUGE_ICONS[1], FLIGHT_GREEN),
            Gauge::Mana => (GAUGE_ICONS[2], MANA_BLUE),
            Gauge::Garrison => (GAUGE_ICONS[3], GARRISON_YELLOW),
        };
        if let Some(picture) = self.art.heart {
            let (w, h, texels) = &self.pictures[picture];
            let picture = Picture { width: *w, height: *h, texels };
            let shift = if pressed { 1.0 } else { 0.0 };
            let target = Rectangle {
                left: pieces.picture.left + shift,
                top: pieces.picture.top + shift,
                right: pieces.picture.right + shift,
                bottom: pieces.picture.bottom + shift,
            };
            let target = Self::covered(target);
            view::interface::blit(&mut frame, (target, target), picture, source, true);
        }
        #[allow(clippy::cast_precision_loss, reason = "a gauge's values")]
        let share = (bar.now as f32 / bar.most.max(1) as f32).clamp(0.0, 1.0);
        let line = Self::covered(pieces.bar);
        solid(&mut frame, line, (BAR_GREY, 1.0));
        let filled = Rectangle { right: line.left + (line.right - line.left) * share, ..line };
        solid(&mut frame, filled, (colour, 1.0));
        let value = format!("{}/{}", bar.now, bar.most);
        let mut drawn = self.status_text(slot, &value, Some(pieces.value), (width, height), pixels);
        if let Some(bonus) = bar.bonus {
            let text = format!("+ {bonus}");
            drawn += self.status_text(slot, &text, Some(pieces.bonus), (width, height), pixels);
        }
        assert!((0.0..=1.0).contains(&share), "a share");
        assert!(drawn <= 2, "two texts at most");
        drawn
    }

    /// The status bar a press in `events` was released on, and whether it was the left button
    /// (`EEUIFMGStatusBar::MouseLButtonUp` 00652faa, `MouseRButtonUp` 006530f4: only a bar that
    /// can be clicked, `+0x14f`, takes either), as 0 the left bar and 1 the middle one; and
    /// follows the press, so a held bar shows pressed while the mouse is over it
    /// (`MouseLButtonDown` 00652f4e, `MouseRButtonDown` 00653099, `MouseMove` 00653008).
    /// `clickable` is each bar's flag for the unit shown.
    /// Where the first left press of `events` on the status box's portrait falls, as a share of
    /// its height from the top (`EEUICPortrait::MouseLButtonDown` 00642657 acts on the press);
    /// none without a press there or a portrait.
    pub fn portrait_pressed(
        &self,
        events: &[platform::Event],
        (width, height): (u32, u32),
    ) -> Option<f32> {
        let layout = self.art.portrait?;
        let place = layout.pixels(&self.parent_on(width, height), self.exclusive);
        if place.bottom <= place.top || place.right <= place.left {
            return None;
        }
        let down = events.iter().find_map(|event| match *event {
            platform::Event::MouseDown { button: platform::Button::Left, x, y } => {
                #[allow(clippy::cast_precision_loss, reason = "pixels")]
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let inside = (place.left..place.right).contains(&px)
                    && (place.top..place.bottom).contains(&py);
                inside.then(|| (py - place.top) / (place.bottom - place.top))
            }
            _ => None,
        });
        assert!(down.is_none_or(|d| (0.0..=1.0).contains(&d)), "a share of the height");
        assert!(place.bottom > place.top, "a portrait with height");
        down
    }

    pub fn status_bar_clicked(
        &self,
        events: &[platform::Event],
        clickable: [bool; 2],
        (width, height): (u32, u32),
    ) -> Option<(usize, bool)> {
        let parent = self.parent_on(width, height);
        let over = |x: i32, y: i32| {
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            (0..2).find(|b| {
                let Some(status) = self.art.status[STATUS_BARS[*b]].as_ref() else { return false };
                let r = status.layout.pixels(&parent, self.exclusive);
                clickable[*b] && px >= r.left && px < r.right && py >= r.top && py < r.bottom
            })
        };
        let mut released = None;
        for event in events {
            let next = match *event {
                platform::Event::MouseDown { button, x, y }
                    if button != platform::Button::Middle =>
                {
                    over(x, y).map(|b| (b, true))
                }
                platform::Event::MouseMoved { x, y } => {
                    self.art.status_press.get().map(|(b, _)| (b, over(x, y) == Some(b)))
                }
                platform::Event::MouseUp { button, x, y } if button != platform::Button::Middle => {
                    let pressed = self.art.status_press.get().map(|(b, _)| b);
                    let at = over(x, y);
                    released = at
                        .filter(|b| pressed == Some(*b))
                        .map(|b| (b, button == platform::Button::Left));
                    None
                }
                _ => self.art.status_press.get(),
            };
            self.art.status_press.set(next);
        }
        let held = self.art.status_press.get();
        assert!(held.is_none_or(|(b, _)| b < 2 && clickable[b]), "a clickable bar is held");
        assert!(released.is_none_or(|(b, _)| clickable[b]), "a clickable bar is released");
        released
    }

    /// Draws `text` in status caption `slot`'s font and colour inside `place` (its control's
    /// rectangle by default): centred when the record centres it, flush right when a place is
    /// given, else from the left. Returns 1 when drawn.
    fn status_text(
        &self,
        slot: usize,
        text: &str,
        place: Option<Rectangle>,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let Some(caption) = self.art.status.get(slot).and_then(Option::as_ref) else { return 0 };
        // A status bar's own labels (`EEUIFMGStatusBar`'s constructor 006526e7, read from the
        // disassembly at 00652969..00652977): white, flush right (`+0x11c` = 2), in the font
        // `UIFontTable::CreateClosestFont(1, _ftol(height))` makes, the label's height as
        // points, the first argument a font record whose face is taken: `dbuifonts` 1, Arial.
        let face = if place.is_some() { SYSTEM_FONT } else { caption.face.as_str() };
        let bytes = self.faces.get(face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return 0 };
        if let Some(room) = place {
            #[allow(clippy::cast_precision_loss, reason = "a screen height")]
            let size = crate::font_size::closest(room.bottom - room.top);
            let wide: f32 = font.width(text.chars(), size);
            let right = TextPlacing { alignment: 2, border: 0.0, fit: false };
            let at =
                (right.left(rounded(room), wide), centred_baseline(&font, size, rounded(room)));
            let mut frame = pixels.frame(width, height);
            let mut scratch = crate::text_scratch::take();
            view::font::draw_text(&font, text, (size, 0x00ff_ffff), at, &mut frame, &mut scratch);
            assert!(size >= 1.0, "a drawable size");
            assert!(wide >= 0.0, "a measured line");
            return 1;
        }
        let room = place.unwrap_or_else(|| {
            caption.layout.pixels(&self.parent_on(width, height), self.exclusive)
        });
        if let (None, Some(placing)) = (place, caption.placing) {
            #[allow(clippy::cast_precision_loss, reason = "a screen height")]
            let size = caption.scaling.pixels(
                (caption.pixels, line_height(&font, caption.pixels)),
                self.font_room(room),
                height as f32,
            );
            let wide: f32 = font.width(text.chars(), size);
            let at = (
                placing.left(Self::written(room), wide),
                centred_baseline(&font, size, Self::written(room)),
            );
            let mut frame = pixels.frame(width, height);
            let mut scratch = crate::text_scratch::take();
            let look = (size, caption.colour, caption.shadow);
            shadowed_text(&font, text, look, at, &mut frame, &mut scratch);
            assert!(size >= 1.0, "a drawable size");
            assert!(wide >= 0.0, "a measured line");
            return 1;
        }
        // A line taller than its room shrinks to fit it.
        let size = caption.pixels.min((room.bottom - room.top) * 1.1).max(6.0);
        let scale = size / f32::from(font.units_per_em);
        let wide: f32 = font.width(text.chars(), size);
        let ascent = f32::from(font.ascender) * scale * 0.72;
        let left = match (place, caption.focused) {
            (Some(_), _) => room.right - wide - 2.0,
            (None, 1) => (room.left + room.right - wide) * 0.5,
            _ => room.left + 2.0,
        };
        let at = (left, room.top + (room.bottom - room.top + ascent) * 0.5);
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        view::font::draw_text(&font, text, (size, caption.colour), at, &mut frame, &mut scratch);
        assert!(size >= 6.0, "a readable size");
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
        1
    }

    /// Draws the resource bar's numbers for `player`: its stockpile and its population over its
    /// cap.
    pub fn draw_labels(
        &self,
        world: &game::world::World<'_>,
        player: u8,
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        if self.faces.is_empty() {
            return 0;
        }
        let Some(stockpile) = world.player(player).map(|p| p.stockpile) else { return 0 };
        assert!(stockpile.len() > 6, "slots for food to iron");
        let population = crate::form_update::population(world, player);
        let form = self.form_on(width, height);
        let parent = self.parent_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        let mut drawn = 0u32;
        let numbers = self.labels.iter().filter(|l| !matches!(l.field, Field::Countdown(_)));
        for label in numbers {
            let text = match label.field {
                Field::Stockpile(slot) => format!("{}", stockpile.get(slot).copied().unwrap_or(0)),
                Field::Countdown(_) => continue,
                // The count over the cap (`FUN_0064fd4e`, `crate::form_update`).
                Field::Population => population.clone(),
            };
            let place = label.layout.pixels(&parent, self.exclusive);
            let bytes = self.faces.get(&label.face).or_else(|| self.faces.get(SYSTEM_FONT));
            let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { continue };
            assert!(font.units_per_em > 0, "a font with an em");
            let (kind, scaled, border) = label.sized;
            let scaling = crate::font_size::Scaling::of(kind, scaled, border, self.designed_height);
            #[allow(clippy::cast_precision_loss, reason = "a screen height")]
            let size = scaling.pixels(
                (label.pixels, line_height(&font, label.pixels)),
                self.font_room(place),
                height as f32,
            );
            let scale = size / f32::from(font.units_per_em);
            assert!(scale > 0.0, "a size");
            assert!(
                !text.is_empty()
                    && text.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '/'),
                "a number"
            );
            assert!(
                place.left >= form.left - 1.0 && place.right <= form.right + 1.0,
                "in the form"
            );
            let wide: f32 = font.width(text.chars(), size);
            // A text label's one line (section 4.2 of `notes/interface.md`).
            let x = label.placing.left(Self::written(place), wide);
            let y = centred_baseline(&font, size, Self::written(place));
            assert!(x.is_finite() && y.is_finite(), "a place on screen");
            view::font::draw_text(
                &font,
                &text,
                (size, label.colour),
                (x, y),
                &mut frame,
                &mut scratch,
            );
            drawn += 1;
        }
        let counted = self.labels.iter().filter(|l| matches!(l.field, Field::Countdown(_))).count();
        assert!(drawn as usize <= self.labels.len());
        assert_eq!(drawn as usize + counted, self.labels.len(), "every number drawn once");
        assert!(population.contains('/'), "a count over a cap");
        drawn
    }

    /// Draws the wonder countdowns (`FUN_0064fd4e`, with victory allowed): each of
    /// `world.wonder_countdowns()` in its label in turn, in its leader's colour (the player's
    /// `+0x438`) with string 0x7a32 filled with the leader's name and the seconds left; the
    /// labels past them hidden. `names` are the players' names by slot. Returns the labels
    /// drawn.
    pub fn draw_countdowns(
        &self,
        world: &game::world::World<'_>,
        (names, colours): (&crate::sim::Labels, &[[u8; 3]]),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let now = (world.tick(), world.units().len());
        let (countdowns, count) = match self.countdowns.get() {
            Some((at, read)) if at == now => read,
            _ => {
                let read = world.wonder_countdowns();
                self.countdowns.set(Some((now, read)));
                read
            }
        };
        assert!(count == 0 || countdowns[0].seconds <= countdowns[count.min(5) - 1].seconds);
        let format = crate::message_box::string(self.strings(), COUNTDOWN_TEXT);
        if self.faces.is_empty() || count == 0 || format.is_empty() {
            return 0;
        }
        let parent = self.parent_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut scratch = crate::text_scratch::take();
        let mut drawn = 0u32;
        for label in &self.labels {
            let Field::Countdown(place) = label.field else { continue };
            let Some(countdown) = countdowns.get(place).filter(|_| place < count) else { continue };
            let name = names.get(&countdown.player).map_or("", |(name, _)| name.as_str());
            let seconds = countdown.seconds.to_string();
            let text = format.replacen("%s", name, 1).replacen("%d", &seconds, 1);
            let colour = colours
                .get(usize::from(countdown.player))
                .map_or(label.colour, |c| colour_word(*c));
            let at = label.layout.pixels(&parent, self.exclusive);
            let bytes = self.faces.get(&label.face).or_else(|| self.faces.get(SYSTEM_FONT));
            let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { continue };
            let (kind, scaled, border) = label.sized;
            let scaling = crate::font_size::Scaling::of(kind, scaled, border, self.designed_height);
            #[allow(clippy::cast_precision_loss, reason = "a screen height")]
            let size = scaling.pixels(
                (label.pixels, line_height(&font, label.pixels)),
                self.font_room(at),
                height as f32,
            );
            let wide: f32 = font.width(text.chars(), size);
            let x = label.placing.left(Self::written(at), wide);
            let y = centred_baseline(&font, size, Self::written(at));
            if label.placing.fit {
                let tall = line_height(&font, size);
                label.backing.draw(&mut frame, label.placing.fitted(at, wide, tall));
            }
            view::font::draw_text(&font, &text, (size, colour), (x, y), &mut frame, &mut scratch);
            drawn += 1;
        }
        assert!(drawn as usize <= count.min(COUNTDOWN_LABELS.len()), "a label a countdown");
        assert!(count == 0 || !format.is_empty(), "a text to fill");
        drawn
    }

    /// Draws the form's check boxes and radio buttons with their captions, each in its own
    /// font's face. Returns the controls drawn.
    fn draw_widgets(&self, frame: &mut Frame<'_>, parent: Rectangle) -> u32 {
        let fonts = (&self.faces, self.designed_height);
        let drawn = self.widgets.draw(frame, (parent, self.exclusive), fonts);
        assert!(drawn as usize <= self.widgets.items().len(), "a control once");
        assert!(self.designed_height >= 1.0, "a designed height");
        assert!(parent.right > parent.left, "a screen with a width");
        drawn
    }

    /// The form's check boxes and radio buttons a frame's `events` changed, by control position
    /// (`crate::widgets::Widgets::click`).
    pub fn widget_clicks(
        &self,
        events: &[platform::Event],
        (width, height): (u32, u32),
    ) -> Vec<(u32, view::controls::Trigger)> {
        let parent = self.parent_on(width, height);
        let focused = self.widgets.focused();
        // `Widgets::focused` asserts the stop is one of the form's controls (a button too).
        assert!(focused.is_none_or(|p| p > 0), "the focus is on a control");
        let changes = self.widgets.click(events, (parent, self.exclusive));
        for name in self.widgets.take_down_sounds() {
            crate::interface_sounds::queue(&mut self.press_sounds.borrow_mut(), &name);
        }
        assert!(changes.len() <= events.len(), "a change per event at most");
        assert!(changes.iter().all(|(p, _)| self.widgets.checked(*p).is_some()), "boxes only");
        assert!(changes.windows(2).all(|w| w[0] != w[1]), "each release once");
        changes
    }

    /// The form's sliders a frame's `events` moved, by control position, with their values
    /// (`crate::widgets::Widgets::slide`).
    pub fn slide(
        &self,
        events: &[platform::Event],
        (width, height): (u32, u32),
    ) -> Vec<(u32, i32)> {
        let parent = self.parent_on(width, height);
        let moved = self.widgets.slide(events, (parent, self.exclusive));
        assert!(moved.len() <= events.len(), "a change per event at most");
        assert!(moved.iter().all(|(p, v)| self.widgets.slider(*p) == Some(*v)), "as they stand");
        moved
    }

    /// Draws `text` into the form's first text box ([`Hud::draw_edit_box`]), with the caret at
    /// its character when `caret_on`. Returns whether the form has a text box.
    pub fn draw_text_box(
        &self,
        (text, caret_on): (&view::controls::TextBox, bool),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        let parent = self.parent_on(size.0, size.1);
        let Some((_, widget)) = self.widgets.text_box(&parent, self.exclusive) else {
            return false;
        };
        let caret = caret_on.then(|| text.caret());
        assert!(text.text().len() <= view::controls::TEXT_CHARACTERS_MAX as usize);
        assert!(text.caret() as usize <= text.text().len(), "the caret within the text");
        self.draw_edit_box(widget.position, (text.text(), caret), size, pixels);
        true
    }

    /// Draws `text` into the edit box at control `position`, in its record's colour and font,
    /// from its content's top left corner, the place inside its border (`UIEditBox::DrawTextA`
    /// 1006c5ae), a multi-line box's (type 7) wrapped in lines a cell apart, the last that fit
    /// showing; and the caret, a line as tall as the cell before character `caret`
    /// (`UIEditBox::CopyData` 1006b551). Returns the lines drawn.
    pub fn draw_edit_box(
        &self,
        position: u32,
        (text, caret): (&[char], Option<u32>),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        assert!(caret.is_none_or(|c| c as usize <= text.len()), "the caret within the text");
        let found = self.widgets.items().iter().find(|w| w.position == position);
        let Some(widget) = found else { return 0 };
        let place = widget.layout.pixels(&self.parent_on(width, height), self.exclusive);
        let bytes = self.faces.get(&widget.face).or_else(|| self.faces.get(SYSTEM_FONT));
        let Some(font) = bytes.and_then(|b| view::font::Font::parse(b).ok()) else { return 0 };
        #[allow(clippy::cast_precision_loss, reason = "a thin border and a screen height")]
        let (border, tall) = (widget.border as f32, height as f32);
        let high = self.font_room(place);
        let size = widget.text_pixels(&font, high, tall, self.designed_height);
        let wide = |s: &str| -> f32 { font.width(s.chars(), size) };
        let (left, top) = (place.left + border, place.top + border);
        let (right, bottom) = (place.right - border, place.bottom - border);
        let (ascent, cell) = (font.line(size).0, line_height(&font, size).max(1.0));
        let whole: String = text.iter().collect();
        let lines = if widget.control_type == MULTI_LINE_EDIT && right - left >= 1.0 {
            crate::stage::wrap(&whole, right - left, &wide)
        } else {
            vec![whole]
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let page = ((bottom - top - 1.0) / cell).floor().max(1.0) as usize;
        let skipped = lines.len().saturating_sub(page);
        let mut frame = pixels.frame(width, height);
        // Every control takes its record's background and border (`CreateControl` 1006910b).
        widget.backing.draw(&mut frame, place);
        let mut scratch = crate::text_scratch::take();
        let mut drawn = 0u32;
        for (row, line) in lines.iter().skip(skipped).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "a few lines")]
            let y = top + row as f32 * cell + ascent;
            let (look, at) = ((size, widget.colour), (left, y, right));
            view::font::draw_text_clipped(&font, line, look, at, &mut frame, &mut scratch);
            drawn += 1;
        }
        if let Some(caret) = caret {
            // In a wrapped text the caret shows at the end, where its typing goes.
            let before: String = text[..caret as usize].iter().collect();
            let (row, before) = match lines.last() {
                Some(last) if lines.len() > 1 => (drawn.saturating_sub(1), wide(last)),
                _ => (0, wide(&before)),
            };
            #[allow(clippy::cast_precision_loss, reason = "a few lines")]
            let line = (left + before, top + row as f32 * cell, cell);
            view::controls::caret(&mut frame, line, widget.colour);
        }
        assert!(drawn as usize <= page, "the lines that fit");
        assert!(right <= place.right, "inside the box");
        drawn
    }

    /// The form's first text box's most characters (`max_characters`), if it has one.
    pub fn text_box_limit(&self) -> Option<u32> {
        let screen = Rectangle { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 };
        let limit = self.widgets.text_box(&screen, false).map(|(_, w)| w.limit);
        assert!(limit.is_none_or(|l| l <= view::controls::TEXT_CHARACTERS_MAX), "a held limit");
        assert!(
            limit.is_some()
                == self.widgets.items().iter().any(|w| w.kind == crate::widgets::Kind::TextBox)
        );
        assert!(self.widgets.items().len() < 1 << 12, "a form's controls");
        limit
    }

    /// A piece as it draws now: a pressed control's pressed texture and region in place of its
    /// normal ones, when it has them.
    fn look_of(&self, piece: &Piece) -> Piece {
        let pressed = piece.control.is_some() && piece.control == self.pressed_control();
        let Some((picture, source, alpha)) = piece.pressed.filter(|_| pressed) else {
            return *piece;
        };
        assert!(picture < self.pictures.len(), "a loaded pressed picture");
        assert!(matches!(piece.fill, Fill::Bitmap | Fill::Capped), "a control's texture");
        assert!(source.right > source.left && source.bottom > source.top, "a region");
        Piece { picture, source, alpha, ..*piece }
    }

    /// Draws each plain button's look: its background colour at its opacity, then its bevel,
    /// raised at rest and sunken while pressed.
    fn draw_buttons(&self, frame: &mut Frame<'_>, parent: Rectangle) -> u32 {
        let mut written = 0u32;
        let shown = self.button_looks.iter().filter(|(_, p, ..)| !self.hidden(*p));
        for (layout, position, colour, opacity, border) in shown {
            assert!((0.0..=1.0).contains(opacity), "an opacity");
            assert_eq!(colour >> 24, 0, "a colour without alpha");
            let place = layout.pixels(&parent, self.exclusive);
            if *opacity > 0.0 {
                written += solid(frame, place, (*colour, *opacity));
            }
            let raised = self.state_of(*position).raised();
            written += bevel(frame, place, *border, raised);
        }
        assert!(self.button_looks.len() <= self.clickable.len(), "a look per button");
        assert!(written <= 8 * frame.width * frame.height, "buttons over the frame");
        written
    }

    /// Draws the generic backgrounds' atlas frames, sized across by the screen's width over the
    /// form's designed width and down by its height over the designed height
    /// (`EEUIBGenericBackground::Open` 0063efec).
    fn draw_frames(&self, frame: &mut Frame<'_>, parent: Rectangle) -> u32 {
        let scale = (
            (parent.right - parent.left) / self.designed_width,
            (parent.bottom - parent.top) / self.designed_height,
        );
        assert!(scale.0 > 0.0 && scale.0.is_finite(), "a positive scale across");
        assert!(scale.1 > 0.0 && scale.1.is_finite(), "a positive scale down");
        let mut written = 0u32;
        for (layout, picture, large) in &self.frames {
            assert!(*picture < self.pictures.len(), "a loaded atlas");
            let (w, h, texels) = &self.pictures[*picture];
            let atlas = Picture { width: *w, height: *h, texels };
            let place = layout.pixels(&parent, self.exclusive);
            written += draw_frame(frame, place, atlas, (scale, *large));
        }
        assert!(written <= 4 * frame.width * frame.height, "frames are thin");
        written
    }

    /// The engine's own rectangle for a control the port draws through the pixels `place`: its
    /// far edges name the last pixels (`view::layout::Layout::pixels`), so a pixel less. The
    /// engine writes a control's text in it and counts a list's lines by it.
    fn written(place: Rectangle) -> Rectangle {
        let round = rounded(place);
        assert!(place.left.is_finite() && place.bottom.is_finite(), "on a screen");
        let last = Rectangle { right: round.right - 1.0, bottom: round.bottom - 1.0, ..round };
        let written = unfolded(last);
        assert!(written.right >= written.left && written.bottom >= written.top, "a rectangle");
        written
    }

    /// The height a control's font is made for, for the pixels `place` the port draws it
    /// through: the engine's rectangle, with the pixel an exclusive form takes off put back
    /// (`UIControlsTable::CreateControl` 1006910b before `SetupFont`).
    fn font_room(&self, place: Rectangle) -> f32 {
        let off = if self.exclusive { 0.0 } else { 1.0 };
        assert!(place.bottom.is_finite() && place.top.is_finite(), "a rectangle");
        (place.bottom - place.top - off).max(0.0)
    }

    /// The pixels a control made in code covers, from the rectangle the engine keeps for it
    /// ([`Hud::written`]'s kind, its far edges the last pixels).
    fn covered(place: Rectangle) -> Rectangle {
        let round = rounded(place);
        assert!(round.left == round.left.floor(), "whole pixels");
        assert!(round.right >= round.left && round.bottom >= round.top, "a rectangle");
        Rectangle { right: round.right + 1.0, bottom: round.bottom + 1.0, ..round }
    }

    /// The opacity control `position` blinks at now, if it blinks.
    fn blink_of(&self, position: u32) -> Option<f32> {
        let blinking = self.blinking.get();
        let found = blinking.iter().flatten().find(|(c, _)| *c == position).map(|b| b.1);
        assert!(found.is_none_or(|o| (0.0..=1.0).contains(&o)), "an opacity");
        found
    }

    /// Sets the blinking buttons and their opacities for the frames to come.
    pub fn set_blinking(&self, blinking: [Option<(u32, f32)>; BLINKING_MAX]) {
        assert!(blinking.iter().flatten().all(|(_, o)| (0.0..=1.0).contains(o)), "opacities");
        self.blinking.set(blinking);
        assert_eq!(self.blinking.get(), blinking, "kept");
    }

    /// Draws one of the form's pieces, a background or a control's texture, through the screen
    /// `parent` and the form `form`. Returns the pixels written.
    fn draw_piece(
        &self,
        frame: &mut Frame<'_>,
        piece: &Piece,
        (parent, form): (Rectangle, Rectangle),
        kept: Option<&mut Sampled>,
    ) -> u32 {
        assert!(piece.picture < self.pictures.len() || matches!(piece.fill, Fill::Solid(..)));
        let piece = &Piece { picture: self.skinned(piece), ..*piece };
        if let Fill::Solid(colour, opacity) = piece.fill {
            assert!(opacity > 0.0, "only visible fills are kept");
            assert_eq!(colour >> 24, 0, "a colour without alpha");
            let written =
                solid(frame, piece.layout.pixels(&parent, self.exclusive), (colour, opacity));
            return written;
        }
        let (w, h, texels) = &self.pictures[piece.picture];
        if let Fill::FullTile(column, row) = piece.fill {
            let picture = Picture { width: *w, height: *h, texels };
            let place = piece.layout.pixels(&parent, self.exclusive);
            return full_tile(
                frame,
                (place, piece.source, form),
                picture,
                (column, row),
                piece.alpha,
            );
        }
        let picture = Picture { width: *w, height: *h, texels };
        // A background with no texture region takes the whole texture.
        let s = piece.source;
        #[allow(clippy::cast_precision_loss, reason = "texture sizes")]
        let whole = Rectangle { left: 0.0, top: 0.0, right: *w as f32, bottom: *h as f32 };
        // A region whose far edge lies before its near one is mirrored along that axis (the
        // right-hand bookends and the minimap's edges are the left-hand ones read backward:
        // `texture_left` 185 to `texture_right` 58); `blit` samples it backward.
        let source = if s.right != s.left && s.bottom != s.top { s } else { whole };
        assert!(source.right != source.left || *w == 0, "a region to draw from");
        let target = piece.layout.pixels(&parent, self.exclusive);
        assert!(piece.picture < self.pictures.len(), "a loaded picture");
        match piece.control.and_then(|c| self.blink_of(c)) {
            Some(opacity) => {
                faded_textured(frame, (target, form), picture, (source, piece), opacity)
            }
            // A bitmap keeps its sampled texels between frames when the caller holds room for
            // them (`Hud::draw_over`'s `sampled`).
            None if piece.fill == Fill::Bitmap && kept.is_some() => {
                let kept = kept.expect("room for the sampled texels");
                let size = (frame.width, frame.height);
                let key = sampled_for(piece.picture, size, (target, form, source));
                keep_sampled(frame, (target, form), picture, (source, piece.alpha), (key, kept))
            }
            None => draw_textured(frame, (target, form), picture, (source, piece)),
        }
    }

    /// Draws the open sub-panel's buttons (the stance or formation buttons), which the form
    /// holds after the command squares (`+0x390..+0x3cc` against `+0x1b8..+0x338`) and draws
    /// after them (`UIForm::DrawPolygons` 10070eeb walks its controls in order), so they cover
    /// the squares they lie on. Returns the pixels written.
    pub fn draw_sub_panel(&self, (width, height): (u32, u32), pixels: &mut Canvas<'_>) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let open = self.open_group.get();
        assert!(open == 0 || sub_panel(i32::from(open)).is_some(), "only a sub-panel opens");
        if open == 0 {
            return 0;
        }
        let (parent, form) = (self.parent_on(width, height), self.form_on(width, height));
        let mut frame = pixels.frame(width, height);
        let mut written = 0u32;
        let ours = |p: &&Piece| {
            p.shown == Shown::Group(open) && p.control.is_some_and(|c| !self.hidden(c))
        };
        for piece in self.pieces.iter().filter(ours).map(|p| self.look_of(p)) {
            written += self.draw_piece(&mut frame, &piece, (parent, form), None);
        }
        assert!(open == STANCES || open == FORMATIONS, "a sub-panel");
        written
    }

    /// Draws the backgrounds over a `width × height` frame; the unit information panel when
    /// units are `selected`, its filler when not. Returns the pixels written.
    pub fn draw(&self, width: u32, height: u32, selected: bool, pixels: &mut Canvas<'_>) -> u32 {
        self.draw_over(width, height, (selected, None), pixels)
    }

    /// As [`Hud::draw`], with `underlay` drawn over the whole screen after the form's
    /// backgrounds and before its controls (the campaign screen's picture,
    /// `crate::campaign_screen`).
    pub fn draw_over(
        &self,
        width: u32,
        height: u32,
        (selected, underlay): (bool, Option<Picture<'_>>),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let mut underlay = underlay;
        let form = self.form_on(width, height);
        let parent = self.parent_on(width, height);
        let mut frame = pixels.frame(width, height);
        let mut written = 0u32;
        let wanted = |p: &&Piece| match p.shown {
            _ if p.control.is_some_and(|c| self.hidden(c)) => false,
            // A sub-panel's buttons come after the command squares in the form's controls and
            // are drawn over them ([`Hud::draw_sub_panel`]).
            Shown::Group(g) if p.control.is_some() && sub_panel(i32::from(g)).is_some() => false,
            Shown::Always => true,
            Shown::Group(g) => self.open_group.get() == g,
            Shown::OffMap => self.open_group.get() != BRIEFING_MAP_GROUP,
            Shown::WithSelection => selected,
            Shown::Result(won) => self.won.get() == won,
        };
        #[allow(clippy::cast_precision_loss, reason = "a screen")]
        let screen = Rectangle { left: 0.0, top: 0.0, right: width as f32, bottom: height as f32 };
        let lay_under = |frame: &mut Frame<'_>, underlay: &mut Option<Picture<'_>>| {
            let Some(picture) = underlay.take() else { return 0 };
            #[allow(clippy::cast_precision_loss, reason = "a picture's size")]
            let whole = Rectangle {
                left: 0.0,
                top: 0.0,
                right: picture.width as f32,
                bottom: picture.height as f32,
            };
            view::interface::blit(frame, (screen, screen), picture, whole, false)
        };
        let mut sampled = self.sampled.borrow_mut();
        sampled.resize_with(self.pieces.len(), || ([0; 15], Vec::new(), 0));
        let numbered = self.pieces.iter().zip(sampled.iter_mut()).filter(|(p, _)| wanted(p));
        for (piece, kept) in numbered.map(|(p, kept)| (self.look_of(p), kept)) {
            if piece.control.is_some() || piece.priority > self.underlay_priority {
                written += lay_under(&mut frame, &mut underlay);
            }
            written += self.draw_piece(&mut frame, &piece, (parent, form), Some(kept));
        }
        written += lay_under(&mut frame, &mut underlay);
        written += self.draw_buttons(&mut frame, parent);
        written += self.draw_widgets(&mut frame, parent);
        assert!(
            form.left >= parent.left && form.right <= parent.right,
            "the form within its parent"
        );
        written += self.draw_frames(&mut frame, parent);
        assert!(form.bottom <= height as f32 + 0.5, "the form on screen");
        assert!(written <= 8 * width * height, "backgrounds overlap a little at most");
        written
    }
}

/// A texel (`0xAARRGGBB`) in a quad of colour `tint`: each channel scaled by its share.
fn tinted(texel: u32, tint: [f32; 3]) -> u32 {
    let channel = |shift: u32, share: f32| {
        #[allow(clippy::cast_precision_loss, reason = "a byte")]
        let value = ((texel >> shift) & 0xff) as f32 * share;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
        let byte = value.round().clamp(0.0, 255.0) as u32;
        byte << shift
    };
    let made =
        (texel & 0xff00_0000) | channel(16, tint[0]) | channel(8, tint[1]) | channel(0, tint[2]);
    assert_eq!(made >> 24, texel >> 24, "the alpha kept");
    assert!(tint.iter().all(|t| (0.0..=1.0).contains(t)), "a colour's shares");
    made
}

/// A player's colour as a text colour, `0x00RRGGBB`.
fn colour_word(rgb: [u8; 3]) -> u32 {
    let word = u32::from(rgb[0]) << 16 | u32::from(rgb[1]) << 8 | u32::from(rgb[2]);
    assert_eq!(word >> 24, 0, "no alpha");
    assert_eq!(word & 0xff, u32::from(rgb[2]), "blue last");
    word
}

/// The options button's control ("SRMIngame Options*", form index 3), which the game's end
/// sets blinking (`EEPhysics::EndGame_00545d2a` calls `UIBlinkingButton::SetIsBlinking(1)` on
/// the main game form's control `+0xc`).
pub const OPTIONS_BUTTON: u32 = 250;
/// The button among `places` that `events` press and release, and whether with the left button;
/// `held` follows the press between frames. The middle button grabs the view; only left and
/// right press a button. A press captures the mouse, so a button fires only on a release over
/// the one pressed (`UIButton::MouseLButtonUp` 10065322, `EEUIFMGStatusButton::MouseRButtonUp`
/// 0065806a: `GERectangle::Contains` of the mouse).
fn button_pressed(
    held: &std::cell::Cell<Option<(u8, bool)>>,
    places: impl Iterator<Item = (u8, Rectangle)> + Clone,
    events: &[platform::Event],
) -> Option<(u8, bool)> {
    let over = |x: i32, y: i32| {
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let inside = |r: &Rectangle| px >= r.left && px < r.right && py >= r.top && py < r.bottom;
        places.clone().find(|(_, r)| inside(r)).map(|(s, _)| s)
    };
    let mut found = None;
    for event in events {
        let pressed = held.get().map(|(s, _)| s);
        let next = match *event {
            platform::Event::MouseDown { button, x, y } if button != platform::Button::Middle => {
                over(x, y).map(|s| (s, true))
            }
            platform::Event::MouseMoved { x, y } => pressed.map(|s| (s, over(x, y) == Some(s))),
            platform::Event::MouseUp { button, x, y } if button != platform::Button::Middle => {
                let at = over(x, y).filter(|s| pressed == Some(*s));
                found = at.map(|s| (s, button == platform::Button::Left)).or(found);
                None
            }
            _ => held.get(),
        };
        held.set(next);
    }
    assert!(events.len() < 1 << 20, "a frame's events");
    assert!(found.is_none() || !events.is_empty(), "only input presses");
    found
}

/// A blinking button's half period when its record gives none (`UIBlinkingButton`'s
/// constructor 10064a2c: 250 ms, else the record's between 50 and 5000).
pub const BLINK_MS: u64 = 250;

/// A blinking button's opacity `elapsed` milliseconds after it began to blink
/// (`UIBlinkingButton::CopyData` 10064b26): its poll toggles a phase every [`BLINK_MS`],
/// starting at 1; with the share `f` of the period left, the phase 1 takes `1 - f`, and the
/// opacity is cos(π/2 − share × π/2), so it rises from 0 to 1 over one period and falls back
/// over the next.
pub fn blink_opacity(elapsed: u64) -> f32 {
    blink_opacity_over(elapsed, BLINK_MS)
}

/// As [`blink_opacity`], for a button whose record gives its half `period` in milliseconds.
pub fn blink_opacity_over(elapsed: u64, period: u64) -> f32 {
    assert!((50..=5000).contains(&period), "the constructor's limits");
    let into = elapsed % period;
    #[allow(clippy::cast_precision_loss, reason = "under a period")]
    let left = (period - into) as f32 / period as f32;
    let rising = (elapsed / period) % 2 == 0;
    let share = if rising { 1.0 - left } else { left };
    let opacity = (core::f32::consts::FRAC_PI_2 - share * core::f32::consts::FRAC_PI_2).cos();
    assert!((0.0..=1.0).contains(&share), "a share of the period");
    assert!((-1e-6..=1.0 + 1e-6).contains(&opacity), "an opacity");
    opacity.clamp(0.0, 1.0)
}

/// As [`draw_textured`], at `opacity` over what lies under it: in software the piece is mixed
/// with the pixels it covers; with a GPU, whose sprites carry no opacity, it shows while the
/// opacity is at least a half **[port: the GPU's blink is on and off]**.
fn faded_textured(
    frame: &mut Frame<'_>,
    (target, form): (Rectangle, Rectangle),
    picture: Picture<'_>,
    (source, piece): (Rectangle, &Piece),
    opacity: f32,
) -> u32 {
    assert!((0.0..=1.0).contains(&opacity), "an opacity");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
    let alpha = (opacity * 255.0).round() as u32;
    if let Some(quads) = frame.quads.as_deref_mut() {
        // With a GPU the piece's sprites are recorded faded, which lays them at the same alpha
        // over what is under them.
        let mut fading = Fading { inner: quads, alpha };
        let (width, height) = (frame.width, frame.height);
        let mut faded =
            Frame { width, height, pixels: &mut *frame.pixels, quads: Some(&mut fading) };
        return draw_textured(&mut faded, (target, form), picture, (source, piece));
    }
    let [x0, y0, x1, y1] = view::interface::clipped(target, (frame.width, frame.height));
    let under: Vec<u32> = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (y, x)))
        .map(|(y, x)| frame.pixels[(y * frame.width + x) as usize])
        .collect();
    let written = draw_textured(frame, (target, form), picture, (source, piece));
    let mut kept = under.iter();
    for y in y0..y1 {
        for x in x0..x1 {
            let at = (y * frame.width + x) as usize;
            let below = *kept.next().expect("a pixel kept for each");
            frame.pixels[at] =
                view::interface::blend_over(below, frame.pixels[at] & 0x00ff_ffff, alpha);
        }
    }
    assert!(kept.next().is_none(), "every kept pixel put back");
    assert!(alpha <= 255, "an alpha");
    written
}

/// A recorder that passes everything on, the sprites faded to `alpha` (`Primitive::Faded`).
struct Fading<'q> {
    inner: &'q mut dyn view::interface::Quads,
    alpha: u32,
}

impl view::interface::Quads for Fading<'_> {
    fn record(&mut self, primitive: Primitive<'_>) -> bool {
        assert!(self.alpha <= 255, "an 8-bit alpha");
        match primitive {
            Primitive::Sprite(picture, sprite) => {
                self.inner.record(Primitive::Faded(picture, sprite, self.alpha))
            }
            other => self.inner.record(other),
        }
    }
}

/// What a bitmap piece's sampled texels depend on, as bits: its picture, the frame's size, and
/// its target, clip and source rectangles.
fn sampled_for(
    picture: usize,
    (width, height): (u32, u32),
    (target, clip, source): (Rectangle, Rectangle, Rectangle),
) -> [u32; 15] {
    let bits = |r: Rectangle| [r.left, r.top, r.right, r.bottom].map(f32::to_bits);
    let [a, b, c] = [bits(target), bits(clip), bits(source)];
    let picture = u32::try_from(picture).expect("a picture of the form");
    let key = [
        picture, width, height, a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3], c[0], c[1], c[2],
        c[3],
    ];
    assert!(width > 0 && height > 0, "a frame");
    assert_eq!(key[0], picture, "the picture first");
    key
}

/// Draws a bitmap piece as [`draw_textured`] does, its sampled texels kept in `kept` while
/// `key` (what they were sampled for) stands (`view::interface::blit_kept`).
fn keep_sampled(
    frame: &mut Frame<'_>,
    (target, form): (Rectangle, Rectangle),
    picture: Picture<'_>,
    (source, alpha): (Rectangle, bool),
    (key, kept): ([u32; 15], &mut Sampled),
) -> u32 {
    if kept.0 != key {
        kept.0 = key;
        kept.2 = 0;
    }
    let area = view::interface::clipped_area((frame.width, frame.height), (target, form));
    if kept.1.len() != area {
        kept.1.clear();
        kept.1.resize(area, 0);
        kept.2 = 0;
    }
    let mut room = view::interface::KeptTexels { texels: &mut kept.1, sampled: kept.2 };
    let written =
        view::interface::blit_kept(frame, (target, form), picture, (source, alpha), &mut room);
    kept.2 = room.sampled;
    assert!(kept.2 <= kept.1.len(), "sampled within the room");
    written
}

/// Draws a textured piece's `source` region of `picture` into `target` by its fill, clipped to
/// the form.
fn draw_textured(
    frame: &mut Frame<'_>,
    (target, form): (Rectangle, Rectangle),
    picture: Picture<'_>,
    (source, piece): (Rectangle, &Piece),
) -> u32 {
    assert!(picture.texels.len() == (picture.width * picture.height) as usize, "a whole picture");
    let written = match piece.fill {
        Fill::Bitmap => view::interface::blit(frame, (target, form), picture, source, piece.alpha),
        Fill::Capped => {
            view::interface::blit_capped(frame, (target, form), picture, source, piece.alpha)
        }
        Fill::Solid(..) | Fill::FullTile(..) => unreachable!("drawn by the caller"),
        Fill::Tiles(x, y) => {
            view::interface::tiles(frame, target, (x, y), picture, (source, piece.alpha))
        }
    };
    assert!(written <= 8 * frame.width * frame.height, "a piece over the frame");
    written
}

/// The text area of a list `place`d with a `border` and, when its lines overflow its page, its scroll bar
/// (`view::scroll::Bar::of_list`).
fn list_parts(
    place: Rectangle,
    border: f32,
    list: &view::controls::ListBox,
) -> (Rectangle, Option<view::scroll::Bar>) {
    assert!((0.0..=8.0).contains(&border), "a thin border");
    let inner = Rectangle { top: place.top + border, bottom: place.bottom - border, ..place };
    let left = place.left + border;
    if !list.scrolls() || inner.bottom <= inner.top {
        return (Rectangle { left, right: place.right - border, ..inner }, None);
    }
    let (text, bar) = view::scroll::Bar::of_list(inner);
    let text = Rectangle { left, ..text };
    assert!(text.right <= place.right, "the text narrows");
    assert!(bar.bar.right == place.right, "the bar at the right edge");
    (text, Some(bar))
}

/// `place` on whole pixels, as the engine keeps a control's rectangle
/// (`GERectangle::RoundToNearest` at the end of `CalculateRectangle` 10076012).
fn rounded(place: Rectangle) -> Rectangle {
    assert!(place.left.is_finite() && place.right.is_finite(), "a rectangle");
    assert!(place.top.is_finite() && place.bottom.is_finite(), "a rectangle");
    let [left, top] = [place.left, place.top].map(|v| (v + 0.5).floor());
    let [right, bottom] = [place.right, place.bottom].map(|v| (v + 0.5).floor());
    unfolded(Rectangle { left, top, right, bottom })
}

/// `place`, or an empty rectangle at its near corner when its far edges come before that. The
/// original draws no frame under 800 x 600, the first of its resolutions, and its layouts leave
/// every control some pixels there; the port's window can be drawn smaller, where a control a few
/// pixels high has none left after its borders.
fn unfolded(place: Rectangle) -> Rectangle {
    let (right, bottom) = (place.right.max(place.left), place.bottom.max(place.top));
    assert!(!right.is_nan() && !bottom.is_nan(), "edges");
    assert!(right >= place.right && bottom >= place.bottom, "never smaller");
    Rectangle { right, bottom, ..place }
}

/// How a list is drawn and measured ([`Hud::list_look_of`]).
struct ListLook<'a> {
    whole: Rectangle,
    border: f32,
    font: view::font::Font<'a>,
    size: f32,
    /// A line's height, and its baseline below its top.
    row: f32,
    ascent: f32,
    /// The selected line's, its outline's and the text's.
    colours: [u32; 3],
}

impl ListLook<'_> {
    /// What `part` of the list leaves inside its border, where the lines go.
    fn inner(&self, part: Rectangle) -> Rectangle {
        assert!(self.border >= 0.0, "a border");
        let (left, top) = (part.left + self.border, part.top + self.border);
        let (right, bottom) = (part.right - self.border, part.bottom - self.border);
        let inner = Rectangle { left, top, right: right.max(left), bottom: bottom.max(top) };
        assert!(inner.right >= inner.left && inner.bottom >= inner.top, "a rectangle");
        inner
    }

    /// Where the text of the line at `bounds` starts, and what it is clipped to: the line's own
    /// pixels (`UILBString::DrawTextA` 100762c7 takes one more off the engine's right edge), so a letter
    /// reaching left of where it stands, as Tahoma's T does, loses that pixel.
    fn written(&self, bounds: Rectangle) -> ((f32, f32), [f32; 4]) {
        assert!(bounds.right >= bounds.left, "a line");
        assert!(self.ascent > 0.0, "a baseline below the top");
        let at = (bounds.left, bounds.top + self.ascent);
        (at, [bounds.left, bounds.top, bounds.right, bounds.bottom])
    }

    /// The line `row` rows down inside `place`.
    fn line_at(&self, place: Rectangle, row: u32) -> Rectangle {
        assert!(row <= 4096, "on a screen");
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let top = place.top + row as f32 * self.row;
        assert!(top >= place.top, "down the list");
        Rectangle { top, bottom: top + self.row, ..place }
    }
}

/// When background `id` shows: the unit information panel's pieces with a unit shown, the
/// others (its filler too) when the data marks them visible, else never (`None`).
fn shown_of(id: i32, visible: bool) -> Option<Shown> {
    let shown = match id {
        _ if UNIT_INFO.contains(&id) => Shown::WithSelection,
        STANCE_BACKGROUND => Shown::Group(STANCES),
        FORMATION_BACKGROUND => Shown::Group(FORMATIONS),
        NO_UNIT_INFO => Shown::Always,
        _ if RESULT_BACKGROUNDS.iter().any(|b| b.0 == id) => {
            Shown::Result(id == RESULT_BACKGROUNDS[0].0)
        }
        _ if visible => Shown::Always,
        _ => return None,
    };
    assert!(shown != Shown::Always || visible, "only visible pieces always show");
    assert!(shown != Shown::WithSelection || UNIT_INFO.contains(&id), "the panel's own pieces");
    Some(shown)
}

/// The icon that portrays `class`: its command button's, read by itself.
pub(crate) fn class_portrait(root: &std::path::Path, class: u32) -> Option<(u32, u32, Vec<u32>)> {
    let button = class_buttons(root).ok()?.get(class as usize).copied()?;
    let icon = crate::panel::button_icon(root, u32::try_from(button).ok()?);
    assert!(icon.as_ref().is_none_or(|(w, h, t)| t.len() == (w * h) as usize), "a whole icon");
    assert!(icon.is_none() || button >= 0, "a button of the table");
    icon
}

/// Each class's command button (`dbobjects` `button`, a `dbbuttons` position), by class.
fn class_buttons(root: &std::path::Path) -> Result<Vec<i32>, String> {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let bytes = read(root, "dbobjects.dat")?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let buttons: Vec<i32> = (0..table.count())
        .map(|p| table.record(p).and_then(Row::new).map_or(-1, |r| r.button()))
        .collect();
    assert_eq!(buttons.len(), table.count() as usize, "a button or none per class");
    assert!(buttons.len() <= game::classes::CLASS_COUNT_MAX, "no more classes than the game holds");
    Ok(buttons)
}

/// What lies under the mouse in the command panel, for its help strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelSpot {
    Nothing,
    /// A square of the grid, by slot.
    Square(u8),
    /// An upgrade button, by its index among the nine.
    Upgrade(u8),
    /// The unit portrait, and whether in its upper half.
    Portrait(bool),
}

/// Each class's name string id (`dbobjects` `name_string_id`), by class.
fn class_names(root: &std::path::Path) -> Result<Vec<i32>, String> {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let bytes = read(root, "dbobjects.dat")?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let ids: Vec<i32> = (0..table.count())
        .map(|p| table.record(p).and_then(Row::new).map_or(-1, |r| r.name_string_id()))
        .collect();
    assert_eq!(ids.len(), table.count() as usize, "an id or none per class");
    assert!(ids.len() <= game::classes::CLASS_COUNT_MAX, "no more classes than the game holds");
    Ok(ids)
}

/// Draws the view's outline on the minimap: the four `corners` (minimap pixels) joined in
/// order, in white (the lines' colour is not set by the code read, so the engine's default
/// **[likely]**; the original's screenshot shows white). `DrawPolygons` (0065e5a6) draws the
/// lines through a viewport one pixel inside the control's `area`, while their points are
/// measured from the control's own corner (0065df8a), and a 2D point counts from its viewport's
/// corner (`DX7Rasterizer::Set2DMode`): so the lines stop a pixel short of the area's edges and
/// stand a pixel right of and below the map's points. Returns the pixels drawn.
fn draw_outline(
    pixels: &mut Canvas<'_>,
    (width, height): (u32, u32),
    area: [u32; 4],
    corners: [Option<(f32, f32)>; 4],
) -> u32 {
    let [x0, y0, x1, y1] = area;
    assert!(x1 <= width && y1 <= height, "an area on the frame");
    let (x0, y0, x1, y1) = (x0 + 1, y0 + 1, x1.saturating_sub(1), y1.saturating_sub(1));
    let corners = corners.map(|c| c.map(|(x, y)| (x + 1.0, y + 1.0)));
    let mut drawn = 0u32;
    for k in 0..4 {
        let (Some(from), Some(to)) = (corners[k], corners[(k + 1) % 4]) else { continue };
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "short")]
        let steps = (dx.abs().max(dy.abs()).ceil() as u32).clamp(1, 4096);
        for s in 0..=steps {
            #[allow(clippy::cast_precision_loss, reason = "a few steps")]
            let t = s as f32 / steps as f32;
            let (x, y) = (from.0 + dx * t, from.1 + dy * t);
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let inside = x >= x0 as f32 && y >= y0 as f32 && x < x1 as f32 && y < y1 as f32;
            if !inside {
                continue;
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "inside")]
            let (x, y) = (x as u32, y as u32);
            match pixels.quads.as_deref_mut() {
                Some(quads) => {
                    quads.record(Primitive::Rectangle {
                        pixels: [x, y, x + 1, y + 1],
                        colour: OUTLINE_COLOUR,
                        alpha: 255,
                    });
                }
                None => pixels[(y * width + x) as usize] = OUTLINE_COLOUR,
            }
            drawn += 1;
        }
    }
    assert!(drawn <= 4 * 4097, "a bounded outline");
    assert!(drawn == 0 || (x1 > x0 && y1 > y0), "nothing in an area without an inside");
    drawn
}

/// The minimap's view outline's colour.
const OUTLINE_COLOUR: u32 = 0x00ff_ffff;

/// Where the minimap lays the map in its area: the original's fixed diamond
/// (`MiniMapSetupTransform_00514536`, `view::minimap_cells::Placement`), the map turned an
/// eighth of a circle so its playable diamond stands square in the 128-pixel ground texture,
/// which `EEUIMiniMap::DrawPolygons` (0065e5a6) stretches over the control through an
/// orthographic viewport that keeps square units: the largest square the area holds, centred.
/// Texture pixel `i` is the image's values from `i − ½` to `i + ½` (the image rounded,
/// `fistp`), so map point `p` stands at `square · (image(p) + ½) / 128` into the square.
/// The axes are screen pixels per tile, with `scale` 1.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Orientation {
    centre: (f32, f32),
    x_axis: (f32, f32),
    y_axis: (f32, f32),
    /// Minimap pixels per axis length: 1, the axes carrying the scale.
    scale: f32,
    side: u32,
    /// The square the texture covers: its left, top and side, in screen pixels.
    square: (f32, f32, f32),
}

impl Orientation {
    pub(crate) fn fixed(area: Rectangle, (width, height): (u32, u32)) -> Orientation {
        let (width, height) = (width.max(1), height.max(1));
        let side = width + height;
        let length = (area.right - area.left).min(area.bottom - area.top).max(1.0);
        let left = (area.left + area.right - length) * 0.5;
        let top = (area.top + area.bottom - length) * 0.5;
        let placement = view::minimap_cells::Placement::new(width, height);
        #[allow(clippy::cast_precision_loss, reason = "the texture's side")]
        let texel = length / view::minimap_cells::TEXTURE as f32;
        let screen = |p: (f32, f32)| {
            let (x, y) = placement.pixel.apply(p);
            (left + (x + 0.5) * texel, top + (y + 0.5) * texel)
        };
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let half = side as f32 * 0.5;
        let centre = screen((half, half));
        let along = |p: (f32, f32)| (p.0 - centre.0, p.1 - centre.1);
        let (x_axis, y_axis) =
            (along(screen((half + 1.0, half))), along(screen((half, half + 1.0))));
        assert!(
            (x_axis.0 * y_axis.1 - y_axis.0 * x_axis.1).abs() > 1.0e-6,
            "the axes are not parallel"
        );
        assert!(texel > 0.0 && centre.0.is_finite() && centre.1.is_finite(), "a placed square");
        Orientation { centre, x_axis, y_axis, scale: 1.0, side, square: (left, top, length) }
    }

    /// The map turned to match the view, as the scenario editor's minimap shows it **[port]**:
    /// the screen directions the camera gives the world's +x and +y, with the pitch's vertical
    /// squash divided out, scaled so the map's playable diamond fits the area.
    pub(crate) fn of(camera: &view::scene::Camera, area: Rectangle, side: u32) -> Orientation {
        let (cx, cy, _) = camera.target;
        // The map's axes as the camera turns and tilts them, seen through an orthographic camera
        // of the same yaw and pitch: the perspective camera zoomed in stands closer to its target
        // than a tile, and would see the points a tile away behind it.
        let probe = view::scene::Camera {
            yaw: camera.yaw,
            pitch: camera.pitch,
            ..view::scene::Camera::top_down(camera.target, 1.0)
        };
        assert!(probe.lens == view::scene::Lens::Orthographic, "a camera that sees every point");
        let at = |dx: f32, dy: f32| {
            probe.project([cx + dx, cy + dy, 0.0], 800, 600).unwrap_or((0.0, 0.0))
        };
        let (origin, along_x, along_y) = (at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0));
        let squash = rts_engine::scalar::sin(-camera.pitch).abs().max(0.05);
        let unit = |p: (f32, f32)| {
            let (dx, dy) = (p.0 - origin.0, (p.1 - origin.1) / squash);
            let length = rts_engine::scalar::sqrt(dx * dx + dy * dy).max(1.0e-6);
            (dx / length, dy / length)
        };
        let (x_axis, y_axis) = (unit(along_x), unit(along_y));
        let length = |a: (f32, f32)| rts_engine::scalar::sqrt(a.0 * a.0 + a.1 * a.1);
        assert!((length(x_axis) - 1.0).abs() < 1.0e-3 || length(x_axis) < 1.0e-6, "a unit x axis");
        assert!((length(y_axis) - 1.0).abs() < 1.0e-3 || length(y_axis) < 1.0e-6, "a unit y axis");
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let tiles = side.max(1) as f32;
        // Maps are diamonds in their square grids: the playable area reaches half the grid along
        // each axis from the centre, so that is what must fit.
        let wide = tiles * x_axis.0.abs().max(y_axis.0.abs());
        let tall = tiles * x_axis.1.abs().max(y_axis.1.abs());
        let scale = ((area.right - area.left) / wide.max(1.0e-3))
            .min((area.bottom - area.top) / tall.max(1.0e-3));
        let centre = ((area.left + area.right) * 0.5, (area.top + area.bottom) * 0.5);
        assert!(scale.is_finite() && scale > 0.0, "a positive scale");
        assert!(
            (x_axis.0 * y_axis.1 - y_axis.0 * x_axis.1).abs() > 1.0e-3,
            "the axes are not parallel"
        );
        let square = (area.left, area.top, (area.right - area.left).min(area.bottom - area.top));
        Orientation { centre, x_axis, y_axis, scale, side, square }
    }

    /// The ground texture's pixel under screen pixel `(px, py)`, none off the square.
    fn texel(&self, (px, py): (f32, f32)) -> Option<(u32, u32)> {
        let (left, top, length) = self.square;
        #[allow(clippy::cast_precision_loss, reason = "the texture's side")]
        let texture = view::minimap_cells::TEXTURE as f32;
        let (u, v) = ((px - left) / length * texture, (py - top) / length * texture);
        if !(0.0..texture).contains(&u) || !(0.0..texture).contains(&v) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "in range")]
        let found = (u as u32, v as u32);
        assert!(found.0 < view::minimap_cells::TEXTURE, "a column of the texture");
        assert!(found.1 < view::minimap_cells::TEXTURE, "a row of the texture");
        Some(found)
    }

    /// The screen pixel of point `(u, v)` of the minimap's texture (`EEUIMiniMap::CopyData`
    /// 0065df8a: the texture's corner plus the point times the screen's scale).
    fn textured(&self, (u, v): (f32, f32)) -> (f32, f32) {
        let (left, top, length) = self.square;
        #[allow(clippy::cast_precision_loss, reason = "the texture's side")]
        let texel = length / view::minimap_cells::TEXTURE as f32;
        let place = (left + u * texel, top + v * texel);
        assert!(texel > 0.0, "a placed texture");
        assert!(place.0.is_finite() && place.1.is_finite(), "a pixel");
        place
    }

    /// The map point under minimap pixel `(px, py)`, if it is on the map.
    pub(crate) fn point(&self, (px, py): (f32, f32)) -> Option<(f32, f32)> {
        let (dx, dy) = ((px - self.centre.0) / self.scale, (py - self.centre.1) / self.scale);
        let (a, b) = (self.x_axis, self.y_axis);
        let determinant = a.0 * b.1 - b.0 * a.1;
        if determinant.abs() < 1.0e-6 {
            return None;
        }
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let half = self.side as f32 * 0.5;
        let wx = (dx * b.1 - b.0 * dy) / determinant + half;
        let wy = (a.0 * dy - dx * a.1) / determinant + half;
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let inside = (0.0..self.side as f32).contains(&wx) && (0.0..self.side as f32).contains(&wy);
        assert!(wx.is_finite() && wy.is_finite(), "an invertible turn");
        assert!(!inside || (wx >= 0.0 && wy >= 0.0), "a point on the map");
        inside.then_some((wx, wy))
    }

    /// The map point under minimap pixel `at`, on the map or off it: whoever takes it holds it
    /// to the map (`crate::scroll::centred`, `crate::scroll::on_map`), so a drag past the
    /// minimap's edge keeps the camera on the map's edge.
    pub(crate) fn loose_point(&self, (px, py): (f32, f32)) -> Option<(f32, f32)> {
        let (dx, dy) = ((px - self.centre.0) / self.scale, (py - self.centre.1) / self.scale);
        let (a, b) = (self.x_axis, self.y_axis);
        let determinant = a.0 * b.1 - b.0 * a.1;
        if determinant.abs() < 1.0e-6 || !dx.is_finite() || !dy.is_finite() {
            return None;
        }
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let half = self.side as f32 * 0.5;
        let wx = (dx * b.1 - b.0 * dy) / determinant + half;
        let wy = (a.0 * dy - dx * a.1) / determinant + half;
        assert!(wx.is_finite(), "an invertible turn across");
        assert!(wy.is_finite(), "an invertible turn down");
        Some((wx, wy))
    }

    /// The minimap pixel showing map point `(wx, wy)`: the forward of [`Orientation::point`].
    fn pixel(&self, (wx, wy): (f32, f32)) -> (f32, f32) {
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let half = self.side as f32 * 0.5;
        let (dx, dy) = (wx - half, wy - half);
        let p = (
            self.centre.0 + self.scale * (dx * self.x_axis.0 + dy * self.y_axis.0),
            self.centre.1 + self.scale * (dx * self.x_axis.1 + dy * self.y_axis.1),
        );
        assert!(p.0.is_finite() && p.1.is_finite());
        assert!(self.scale > 0.0, "a turn with a scale");
        assert!(self.side > 0, "a map with tiles");
        p
    }
}

/// The dialog frame `EEUIBGenericBackground::DrawBackground` draws from its atlas (0063e5d4
/// edges, 0063e443 small corners, 0063e77c large corners): edges 7 pixels wide from the atlas's
/// 7 × 64 strip at x 57 (the top and bottom ones turned), then a corner at each corner, mirrored
/// by which: 7 × 7 from x 49, or 28 × 38 from the atlas's origin when `large`. Sizes are at the
/// form's designed resolution, times `scale` across and down. Returns the pixels written.
fn draw_frame(
    frame: &mut Frame<'_>,
    place: Rectangle,
    atlas: Picture<'_>,
    (scale, large): ((f32, f32), bool),
) -> u32 {
    use view::interface::{Orientation, blit_oriented};
    let (across, down) = (7.0 * scale.0, 7.0 * scale.1);
    assert!(across > 0.0 && down > 0.0, "a border with width");
    let region =
        |l: f32, t: f32, r: f32, b: f32| Rectangle { left: l, top: t, right: r, bottom: b };
    let strip = region(57.0, 0.0, 64.0, 64.0);
    let turned = |flip_y| Orientation { transpose: true, flip_y, ..Orientation::default() };
    let sides = [
        (
            region(place.left, place.top + down, place.left + across, place.bottom - down),
            Orientation::default(),
        ),
        (
            region(place.right - across, place.top + down, place.right, place.bottom - down),
            Orientation { flip_x: true, ..Orientation::default() },
        ),
        (
            region(place.left + across, place.top, place.right - across, place.top + down),
            turned(false),
        ),
        (
            region(place.left + across, place.bottom - down, place.right - across, place.bottom),
            turned(true),
        ),
    ];
    let mut written = 0u32;
    for (target, orientation) in sides {
        written += blit_oriented(frame, (target, place), atlas, (strip, orientation), true);
    }
    let (source, (cw, ch)) = if large {
        (region(0.0, 0.0, 28.0, 38.0), (28.0 * scale.0, 38.0 * scale.1))
    } else {
        (region(49.0, 0.0, 56.0, 7.0), (across, down))
    };
    assert!(cw > 0.0 && ch > 0.0, "corners with size");
    let corners = [
        (region(place.left, place.top, place.left + cw, place.top + ch), false, false),
        (region(place.left, place.bottom - ch, place.left + cw, place.bottom), false, true),
        (region(place.right - cw, place.bottom - ch, place.right, place.bottom), true, true),
        (region(place.right - cw, place.top, place.right, place.top + ch), true, false),
    ];
    for (target, flip_x, flip_y) in corners {
        let orientation = Orientation { flip_x, flip_y, transpose: false };
        written += blit_oriented(frame, (target, place), atlas, (source, orientation), true);
    }
    assert!(scale.0.is_finite() && scale.1.is_finite(), "a scale");
    assert!(written <= 8 * frame.width * frame.height, "a frame's pieces over the frame");
    written
}

/// The width in pixels form `form` was designed at, at least one.
fn designed_width(form: &dbuiforms::Row<'_>) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "a screen width")]
    let width = form.designed_width_pixels().max(1) as f32;
    assert!(width >= 1.0, "a width");
    assert!(width.is_finite(), "from an integer");
    assert!(width < 65_536.0, "a screen's width");
    width
}

/// A textured control's normal texture region, in texels.
fn normal_source(row: &db::generated::dbuicontrols::Row<'_>) -> Rectangle {
    #[allow(clippy::cast_precision_loss, reason = "texel coordinates")]
    let source = Rectangle {
        left: row.normal_texture_left() as f32,
        top: row.normal_texture_top() as f32,
        right: row.normal_texture_right() as f32,
        bottom: row.normal_texture_bottom() as f32,
    };
    assert!(source.left.is_finite() && source.top.is_finite(), "from integers");
    assert!(source.right.is_finite() && source.bottom.is_finite(), "from integers");
    assert!(source.right - source.left < 65_536.0, "texel coordinates");
    source
}

/// Draws tile `(column, row)` of a full background: its cell of the whole picture's `region`
/// (tiles are the picture's size each, the last ones cut at the region's edge), scaled onto the
/// matching share of `place`, and clipped to `place` and the `form`'s rectangle.
/// `UIBFull::DrawBackground` (10063fc0) intersects its rectangle with the rectangle it is asked
/// to draw, and the form asks for its own: the options form's parchment is laid out over the
/// whole screen but shows only inside the dialog **[likely: the form's dirty rectangles,
/// `UIForm::DrawPolygons` 10070eeb, are not traced to their source; the original's screenshot
/// agrees]**.
fn full_tile(
    frame: &mut Frame<'_>,
    (place, region, form): (Rectangle, Rectangle, Rectangle),
    tile: Picture<'_>,
    (column, row): (u8, u8),
    alpha: bool,
) -> u32 {
    #[allow(clippy::cast_precision_loss, reason = "texture sizes")]
    let (tw, th) = (tile.width as f32, tile.height as f32);
    assert!(tw > 0.0 && th > 0.0, "a loaded tile has pixels");
    let (region_w, region_h) = (region.right - region.left, region.bottom - region.top);
    let (x0, y0) = (f32::from(column) * tw, f32::from(row) * th);
    if !(region_w > 0.0 && region_h > 0.0) || x0 >= region_w || y0 >= region_h {
        return 0;
    }
    let (x1, y1) = ((x0 + tw).min(region_w), (y0 + th).min(region_h));
    assert!(x1 > x0 && y1 > y0, "a non-empty cell");
    let (pw, ph) = (place.right - place.left, place.bottom - place.top);
    let target = Rectangle {
        left: place.left + x0 / region_w * pw,
        top: place.top + y0 / region_h * ph,
        right: place.left + x1 / region_w * pw,
        bottom: place.top + y1 / region_h * ph,
    };
    assert!(target.right >= target.left && target.bottom >= target.top, "not inverted");
    let source = Rectangle { left: 0.0, top: 0.0, right: x1 - x0, bottom: y1 - y0 };
    assert!(source.right > 0.0 && source.bottom > 0.0, "a piece of the tile");
    let clip = Rectangle {
        left: place.left.max(form.left),
        top: place.top.max(form.top),
        right: place.right.min(form.right),
        bottom: place.bottom.min(form.bottom),
    };
    assert!(clip.left >= form.left && clip.right <= form.right, "inside the form");
    assert!(clip.top >= form.top && clip.bottom <= form.bottom, "top to bottom too");
    assert!(clip.right <= place.right && clip.bottom <= place.bottom, "inside the background");
    let written = view::interface::blit(frame, (target, clip), tile, source, alpha);
    assert!(written <= frame.width * frame.height, "within the frame");
    written
}

/// The status box's icon textures: the stats', and the one holding the heart.
pub(crate) const STAT_ICONS: &str = "unit improvements_01";
pub(crate) const HEART_ICONS: &str = "unit improvements_02";
pub(crate) const RESOURCE_ICONS: &str = "unit upgrades_03";
/// The status box's controls (`dbuicontrols`): "SRMSB: Civ Name", "SRMSB: Civ Unit Name",
/// "SRMSB: Left Status", the top bar's title and "SRMSB: Middle Status".
const STATUS_TEXTS: [u32; 5] = [330, 272, 269, TITLE_LABEL, 270];
/// The status texts' slots of the left and middle status bars.
const STATUS_BARS: [usize; 2] = [2, 4];

/// The most texts the status box draws: the civilization and the unit's name, and two texts
/// (current and maximum, the bonus) for each of the status bars.
pub const STATUS_TEXTS_MAX: u32 = 6;
const _: () = assert!(STATUS_TEXTS_MAX as usize == 2 + 2 * STATUS_BARS.len());
/// The top bar's title label ("SRMTitle", font 36, centred): the epoch's name.
const TITLE_LABEL: u32 = 264;
/// The epochs' names in the language DLL: 0x75c1 plus the epoch (`notes/interface.md` 8).
const EPOCH_NAMES: u32 = 0x75c1;
const STATUS_PORTRAIT: u32 = 271;
/// The chat line controls' type (`EEUICChatLine`, built by `FUN_00640c0b`).
const CHAT_LINE: i32 = 1010;
/// The gap between a chat line's speaker and its words (the float 5.0 at 00833d50).
const CHAT_GAP: f32 = 5.0;
/// The scenario messages' box and its portrait (`FUN_0064e711` reaches them as the main game
/// form's controls `+0x34c` and `+0x37c`, `form_index` 211 and 223).
const DIALOG_MESSAGE: u32 = 832;
const DIALOG_PORTRAIT: u32 = 892;
/// The status bars' fill colours (`GERhombus::SetColor` on the bar): the hit points' green,
/// set by `EEUIFMGStatusBar`'s constructor (006526e7, (0, 1, 0)), and the middle bar's by its
/// gauge (`EEUIFMGStatusBox_cpp_006549c1`; the static triples at 00943278, 00943288,
/// 00943298): flight time (0, 1, 0.5), a garrison (1, 1, 0), mana (0, 0, 1). The bar's
/// background is grey (0.5, 0.5, 0.5) at full opacity (its slots 0x5c and 0x60).
pub(crate) const HEALTH_GREEN: u32 = 0x0000_ff00;
pub(crate) const FLIGHT_GREEN: u32 = 0x0000_ff80;
pub(crate) const GARRISON_YELLOW: u32 = 0x00ff_ff00;
pub(crate) const MANA_BLUE: u32 = 0x0000_00ff;
pub(crate) const BAR_GREY: u32 = 0x0080_8080;

/// The status bars' pictures in `unit improvements_02` (the box's icon rows 24, 26, 42 and 44
/// from `InitUpgradeIconSources_0065329b`, two corners in texels): the heart, the flight
/// gauge, the hand with the orb (mana) and the people with a plus (a garrison).
pub(crate) const GAUGE_ICONS: [Rectangle; 4] = [
    Rectangle { left: 1.0, top: 81.0, right: 63.0, bottom: 143.0 },
    Rectangle { left: 1.0, top: 144.0, right: 63.0, bottom: 206.0 },
    Rectangle { left: 81.0, top: 1.0, right: 160.0, bottom: 81.0 },
    Rectangle { left: 1.0, top: 1.0, right: 80.0, bottom: 81.0 },
];

/// Where a horizontal status bar's pieces sit in its control's rectangle `place` with border
/// `border` (`EEUIFMGStatusBar`'s constructor 006526e7, its flag clear): with `h` the height,
/// the picture is a square `min(h, width) - 2 border - 0.125` across at the inner corner; the
/// bar runs from `side` past the left edge to `border + 2` short of the right, between
/// 0.46 `h` below the top and 0.46 `h` above the bottom; the bonus's label from 2 below the
/// inner top down to the bar, and the value's from 2 below the bar to the inner bottom, both
/// across the inner width.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BarPieces {
    picture: Rectangle,
    bar: Rectangle,
    bonus: Rectangle,
    value: Rectangle,
}

/// The engine works from the rectangle as it keeps it, its far edges the last pixel's
/// ([`Hud::written`]), and takes the labels' heights before any rounding: at 1024 x 768 the bar
/// is 4 rows and the labels Arial 12, at 800 x 600 3 rows and Arial 9, as the original's
/// pictures have them.
fn bar_pieces(place: Rectangle, border: f32) -> BarPieces {
    assert!(place.right >= place.left && place.bottom >= place.top, "a rectangle");
    assert!((0.0..=8.0).contains(&border), "a thin border");
    let high = place.bottom - place.top;
    let margin = high * 0.46;
    let side = high.min(place.right - place.left) - (border + border + 0.125);
    let (left, top) = (place.left + border, place.top + border);
    let picture = Rectangle { left, top, right: left + side, bottom: top + side };
    let bar = Rectangle {
        left: place.left + side,
        top: place.top + margin,
        right: place.right - (border + 2.0),
        bottom: place.bottom - margin,
    };
    let bonus = Rectangle { left, top: top + 2.0, right: place.right - border, bottom: bar.top };
    let value = Rectangle {
        left,
        top: bar.bottom + 2.0,
        right: place.right - border,
        bottom: place.bottom - border,
    };
    let [picture, bar, bonus, value] = [picture, bar, bonus, value].map(unfolded);
    BarPieces { picture, bar, bonus, value }
}

/// The region of the status box's icon texture that shows `stat` (`game::upgrades`), as the
/// box's table (built at 006548.., `FUN_00655b..` cuts it) gives its normal bitmaps: 80-texel
/// cells of a 3 × 3 grid, each one texel in from its corner (the pressed bitmap is the cell
/// itself). The box's armour slots carry their stat as the button's kind (`+0x118`: 7, 6, 2,
/// 3, 5, 4 for class flags `+0x5ec`, `+0x5ed`, `+0x5ee`, `+0x5f0`, `+0x5f1`, `+0x5ef`) with
/// bitmaps 8, 10, 12, 14, 16 and 18: shock the helmet, pierce the breastplate, gun the vest,
/// laser the riot shield, arrow the round shield, attack the sword, speed the winged boot, range
/// the target and area damage the burst **[sure: `InitUpgradeIconSources_0065329b`]**. Repair and
/// the missile armour, which no class in the data has, cut 35 by 17 texels out of other cells
/// (rows 20 and 16, left from an older sheet), and keep the port's label.
pub(crate) fn stat_icon(stat: u8) -> Option<Rectangle> {
    let (column, row) = match stat {
        1 => (0u8, 0u8),
        14 => (1, 0),
        11 => (2, 0),
        7 => (0, 1),
        2 => (1, 1),
        6 => (2, 1),
        3 => (0, 2),
        4 => (1, 2),
        0 => (2, 2),
        _ => return None,
    };
    assert!(column < 3 && row < 3, "a cell of the grid");
    let (left, top) = (f32::from(column) * 80.0 + 1.0, f32::from(row) * 80.0 + 1.0);
    let region = Rectangle { left, top, right: left + 79.0, bottom: top + 79.0 };
    assert!(region.right <= 241.0 && region.bottom <= 241.0, "inside the 256-texel texture");
    Some(region)
}

/// The region of `unit upgrades_03` that shows resource type `resource` (the box's icon rows 34,
/// 32, 28, 30 and 36 for 2 food, 3 wood, 4 stone, 5 gold and 6 iron).
pub(crate) fn resource_icon(resource: u8) -> Option<Rectangle> {
    let (left, top) = match resource {
        2 => (1.0, 1.0),
        3 => (81.0, 1.0),
        4 => (160.0, 1.0),
        5 => (1.0, 80.0),
        6 => (81.0, 80.0),
        _ => return None,
    };
    let region = Rectangle { left, top, right: left + 79.0, bottom: top + 79.0 };
    assert!((2..=6).contains(&resource), "a resource");
    assert!(region.right <= 256.0 && region.bottom <= 256.0, "inside the texture");
    Some(region)
}

/// The border colours the game sets (`UIControl::SetBorderColors`, part-028): the dark and the
/// light one of a control's bevel.
const DARK_BORDER: u32 = 0x0059_6564;
const LIGHT_BORDER: u32 = 0x00b0_c2c1;
const _: () = assert!(DARK_BORDER >> 24 == 0 && LIGHT_BORDER >> 24 == 0, "plain colours");

/// A control's bevel as `UIControl::DrawBorder` (100673c9) draws it: `thickness` lines inside
/// the rectangle, light at the top and left when `raised` (a button at rest, border type 1),
/// dark there when not (a pressed button, and the controls the game draws as sunken squares).
pub fn bevel(frame: &mut Frame<'_>, place: Rectangle, thickness: u32, raised: bool) -> u32 {
    assert!(thickness <= 8, "a thin border");
    let colours = (DARK_BORDER, LIGHT_BORDER);
    let written = view::controls::bevel(frame, place, thickness, (raised, colours));
    assert!(written <= 4 * thickness * (frame.width + frame.height), "lines along the edges");
    written
}

/// The bevel of a status box's button, whose border is three times as opaque as its background
/// (`EEUIBUpgrade::ApplyDimmed_00640aa3`: 0.15 and 0.15 times 3, `_DAT_00825ac4`).
fn faint_bevel(
    frame: &mut Frame<'_>,
    place: Rectangle,
    (thickness, background): (u32, f32),
    raised: bool,
) -> u32 {
    assert!((0.0..=1.0).contains(&background), "an opacity");
    let opacity = (background * 3.0).min(1.0);
    let look = (raised, (DARK_BORDER, LIGHT_BORDER));
    let written = view::controls::bevel_blended(frame, place, thickness, look, opacity);
    assert!(thickness > 0 || written == 0, "no border, no lines");
    written
}

/// What a status box's button's background covers of its `place`: its last row and column are
/// its border's alone, as the original's picture has it (a battleship's box, 1024 x 768).
fn within(place: Rectangle) -> Rectangle {
    let inside = Rectangle {
        right: (place.right - 1.0).max(place.left),
        bottom: (place.bottom - 1.0).max(place.top),
        ..place
    };
    assert!(inside.right >= inside.left && inside.bottom >= inside.top, "a rectangle");
    assert!(inside.right <= place.right.max(place.left), "no wider");
    inside
}

/// A control's own backing from its record: its background colour at its opacity, and its
/// border (`background_*`, `background_opacity`, `border_thickness_pixels`). The campaign
/// screen's list and text area are half-black with a 2-pixel border over the campaign's picture
/// in the user's capture of the original (`game/compare/ui-screens/original-campaign-greeks.png`);
/// the border is drawn as the port's other bordered controls are **[likely: the engine's
/// border colour is not read]**.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backing {
    pub colour: u32,
    pub opacity: f32,
    /// The scroll bar's background opacity (`scroll_bar_background_opacity`, the record's
    /// `+0x260`), black.
    pub bar_opacity: f32,
    pub border: u32,
}

impl Backing {
    /// The backing a control's record gives it.
    pub fn of(row: &db::generated::dbuicontrols::Row<'_>) -> Backing {
        let channel = |v: u32| v.min(255);
        let colour = channel(row.background_red()) << 16
            | channel(row.background_green()) << 8
            | channel(row.background_blue());
        let opacity = row.background_opacity().clamp(0.0, 1.0);
        let border = u32::try_from(row.border_thickness_pixels().clamp(0, 8)).expect("clamped");
        assert!(colour >> 24 == 0, "a colour without alpha");
        assert!(border <= 8, "a thin border");
        let bar_opacity = row.scroll_bar_background_opacity().clamp(0.0, 1.0);
        Backing { colour, opacity, bar_opacity, border }
    }

    /// Draws the backing over `place`: the fill, then the border inside its edge.
    pub fn draw(self, frame: &mut Frame<'_>, place: Rectangle) -> u32 {
        assert!((0.0..=1.0).contains(&self.opacity), "an opacity");
        let mut written = 0;
        if self.opacity > 0.0 {
            written += solid(frame, place, (self.colour, self.opacity));
        }
        written += bevel(frame, place, self.border, false);
        assert!(self.border <= 8, "a thin border");
        written
    }
}

/// The minimap's snapshot id (`view::interface::Snapshot`).
const MINIMAP_SNAPSHOT: u64 = 1;

/// The minimap's tiles' image as one number (FNV-1a, a pixel at a time): an image with another
/// digest is another image. Two different images share one once in 2^64, when the minimap would
/// show the first until the next change.
fn picture_digest(rgb: &[[u8; 3]]) -> u64 {
    let digest = rgb.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, [r, g, b]| {
        let pixel = u32::from_be_bytes([0, *r, *g, *b]);
        (hash ^ u64::from(pixel)).wrapping_mul(0x0100_0000_01b3)
    });
    assert!(rgb.len() <= 1 << 20, "a small image");
    assert!(!rgb.is_empty(), "an image");
    digest
}

/// What the minimap's pixels are made from, folded into a version (FNV-1a): the tiles' image
/// (its pixels' digest, and the player and map side it was made for), the area, and the turn.
fn minimap_version(
    (picture, player, side): (u64, u8, u32),
    area: [u32; 4],
    turn: &Orientation,
) -> u64 {
    #[allow(clippy::cast_possible_truncation, reason = "the digest's two halves")]
    let words = [
        picture as u32,
        (picture >> 32) as u32,
        u32::from(player),
        side,
        area[0],
        area[1],
        area[2],
        area[3],
        turn.centre.0.to_bits(),
        turn.centre.1.to_bits(),
        turn.x_axis.0.to_bits(),
        turn.x_axis.1.to_bits(),
        turn.y_axis.0.to_bits(),
        turn.y_axis.1.to_bits(),
        turn.scale.to_bits(),
    ];
    let version = words.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, word| {
        (hash ^ u64::from(*word)).wrapping_mul(0x0100_0000_01b3)
    });
    assert!(turn.side == side, "the turn for this map");
    assert!(area[0] <= area[2] && area[1] <= area[3], "an area not inverted");
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player slot");
    version
}

/// [`Hud::draw_minimap`] with a GPU: the minimap's pixels drawn into an image only when what
/// they are made from changed, and placed. Returns the pixels it covers.
fn record_minimap(
    quads: &mut dyn view::interface::Quads,
    version: u64,
    [x0, y0, x1, y1]: [u32; 4],
    pixel: &dyn Fn(u32, u32) -> u32,
) -> u32 {
    use view::interface::{Mode, Primitive, Snapshot};
    let snapshot = Snapshot { id: MINIMAP_SNAPSHOT, version };
    let (across, down) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    #[allow(clippy::cast_possible_wrap, reason = "on screen")]
    let at = (x0 as i32, y0 as i32);
    if across == 0 || down == 0 || quads.record(Primitive::Image { snapshot, at, picture: None }) {
        return across * down;
    }
    let image: Vec<u32> = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .map(|(x, y)| 0xff00_0000 | pixel(x, y))
        .collect();
    let picture = Picture { width: across, height: down, texels: &image };
    quads.record(Primitive::Image { snapshot, at, picture: Some((picture, Mode::Replace)) });
    assert_eq!(image.len(), (across * down) as usize, "a pixel each");
    assert!(image.iter().all(|p| p >> 24 == 0xff), "opaque");
    assert!(x0 <= x1 && y0 <= y1, "an area not inverted");
    across * down
}

/// The portrait's production colours and their opacity (`EEUICPortrait::EEUICPortrait_00641fbb`):
/// the done part (0.15, 1, 0.15) and the part left (1, 0.15, 0.15), both at 0.5
/// (`_DAT_00825504` 0.15, `_DAT_00824ad0` 0.5).
const PRODUCTION_DONE: u32 = 0x26ff26;
const PRODUCTION_LEFT: u32 = 0xff2626;
const PRODUCTION_OPACITY: f32 = 0.5;

/// The share of the portrait's width the done part of `(done, total)` covers
/// (`FUN_0064297d`: `(float)done / (float)total`).
fn production_share((done, total): (u32, u32)) -> f32 {
    assert!(total > 0, "a whole");
    assert!(done <= total, "a part of it");
    #[allow(clippy::cast_precision_loss, reason = "the original divides floats")]
    let share = done as f32 / total as f32;
    share
}

/// The colour of the portrait's upgrade bar (`EEUICPortrait` `+0xb0`: (1, 1, 0.15) at 0.5).
const UPGRADE_DONE: u32 = 0xffff26;

/// A progress the portrait shows: production's `(done, total)`, an upgrade's `(total, left)`.
type Progress = Option<(u32, u32)>;

/// Tints the portrait at `place` by the head item's progress and the head upgrade's
/// (`EEUICPortrait::DrawPolygons` 00642326, with the rectangles `FUN_0064297d` sets): each done
/// part from the left edge, green for production and yellow for the upgrade, and the rest red
/// to the right edge and one pixel past it. With both, production takes the upper half (to one
/// past the middle) and the upgrade the lower half; the upgrade alone takes the whole height
/// and one pixel past it. `production` is `(done, total)`; `upgrade` is `(total, left)`, its
/// done edge `left + width × (total − left) / total + 1` (`_DAT_008254dc` 1.0).
fn draw_portrait_bars(
    frame: &mut Frame<'_>,
    place: Rectangle,
    (production, upgrade): (Progress, Progress),
) -> u32 {
    let middle = place.top + (place.bottom - place.top) * 0.5;
    let mut drawn = 0;
    if let Some(progress) = production {
        let share = production_share(progress);
        let split = place.left + (place.right - place.left) * share;
        let bottom = if upgrade.is_some() { middle + 1.0 } else { place.bottom };
        let done = Rectangle { right: split, bottom, ..place };
        let left = Rectangle { left: split, right: place.right + 1.0, bottom, ..place };
        drawn += solid(frame, done, (PRODUCTION_DONE, PRODUCTION_OPACITY))
            + solid(frame, left, (PRODUCTION_LEFT, PRODUCTION_OPACITY));
        assert!((0.0..=1.0).contains(&share), "a share");
    }
    if let Some((total, left)) = upgrade {
        let top = if production.is_some() { middle } else { place.top };
        let width = f64::from(place.right) - f64::from(place.left);
        let share = (f64::from(total) - f64::from(left)) / f64::from(total);
        #[allow(clippy::cast_possible_truncation, reason = "stored to a float, as the original")]
        let split = (width * share + f64::from(place.left) + 1.0) as f32;
        let bottom = place.bottom + 1.0;
        let done = Rectangle { top, right: split, bottom, ..place };
        let rest = Rectangle { top, left: split, right: place.right + 1.0, bottom };
        drawn += solid(frame, done, (UPGRADE_DONE, PRODUCTION_OPACITY))
            + solid(frame, rest, (PRODUCTION_LEFT, PRODUCTION_OPACITY));
        assert!(total > 0, "a level takes time");
    }
    assert!(middle >= place.top && middle <= place.bottom, "inside the portrait");
    drawn
}

/// Fills `target` (clipped to the frame) with `colour` at `opacity` over what is there.
pub(crate) fn solid(
    frame: &mut Frame<'_>,
    target: Rectangle,
    (colour, opacity): (u32, f32),
) -> u32 {
    assert!((0.0..=1.0).contains(&opacity), "an opacity");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let alpha = (opacity * 255.0 + 0.5) as u32;
    assert!(alpha <= 255, "an 8-bit opacity");
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the frame"
    )]
    let (x0, y0, x1, y1) = (
        target.left.max(0.0) as u32,
        target.top.max(0.0) as u32,
        (target.right.max(0.0) as u32).min(frame.width),
        (target.bottom.max(0.0) as u32).min(frame.height),
    );
    if let Some(quads) = frame.quads() {
        let area = x1.saturating_sub(x0) * y1.saturating_sub(y0);
        if area > 0 {
            quads.record(Primitive::Rectangle { pixels: [x0, y0, x1, y1], colour, alpha });
            assert!(x1 <= frame.width && y1 <= frame.height, "inside the frame");
        }
        return area;
    }
    let mut written = 0u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let at = (y * frame.width + x) as usize;
            frame.pixels[at] = view::interface::blend_over(frame.pixels[at], colour, alpha);
            written += 1;
        }
    }
    assert!(written <= frame.width * frame.height, "within the frame");
    assert_eq!(
        written,
        x1.saturating_sub(x0) * y1.saturating_sub(y0),
        "exactly the clipped rectangle"
    );
    written
}

/// A background's texture region, in texels.
fn source_of(row: &dbuiback::Row<'_>) -> Rectangle {
    #[allow(clippy::cast_precision_loss, reason = "texel coordinates")]
    let source = Rectangle {
        left: row.texture_left() as f32,
        top: row.texture_top() as f32,
        right: row.texture_right() as f32,
        bottom: row.texture_bottom() as f32,
    };
    assert!(source.left.is_finite() && source.bottom.is_finite(), "from integers");
    assert!(source.right.abs() < 65_536.0 && source.top.abs() < 65_536.0, "texel coordinates");
    source
}

/// Each label's face, and the fallback face, read and checked as TrueType, by path. Faces the
/// system lacks are left out; labels then draw in the fallback.
fn load_faces<'a>(
    labels: &[Label],
    captions: impl Iterator<Item = &'a Caption>,
) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut faces = std::collections::BTreeMap::new();
    let wanted: Vec<String> =
        labels.iter().map(|l| l.face.clone()).chain(captions.map(|c| c.face.clone())).collect();
    let texts = wanted.len();
    for path in wanted.into_iter().chain([SYSTEM_FONT.to_owned()]) {
        if let Some(bytes) = crate::fonts::read(&path) {
            faces.insert(path, bytes);
        }
    }
    assert!(faces.len() <= texts + 1, "a face per text, and the fallback");
    assert!(faces.values().all(|b| !b.is_empty()), "faces have bytes");
    faces
}

/// The user's language DLL: the game's strings, font face names among them. It is the one beside
/// the install's `Data` where there is one, else the first found under `game/`.
pub(crate) fn language_dll(root: &std::path::Path) -> Option<Vec<u8>> {
    if let Ok(bytes) = std::fs::read(root.join("game/installed/Empire Earth/Language.dll")) {
        return Some(bytes);
    }
    let mut stack = vec![root.join("game")];
    for _ in 0..4096 {
        let folder = stack.pop()?;
        for entry in std::fs::read_dir(&folder).ok()?.flatten() {
            let path = entry.path();
            // A linked folder is not followed: a link back up the tree (a checkout's `game`
            // linked into `game/` by mistake) would otherwise walk in circles to the budget.
            let linked = entry.file_type().is_ok_and(|t| t.is_symlink());
            if path.is_dir() {
                if !linked {
                    stack.push(path);
                }
            } else if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("language.dll")) {
                return std::fs::read(path).ok();
            }
        }
    }
    assert!(stack.len() < 1 << 20, "a bounded walk");
    assert!(root.as_os_str().len() < 4096, "a path");
    None
}

/// The system file for a `dbuifonts` record's face: its face name from the language DLL, the
/// bold file when the font is bold; the fallback face when either is unknown.
/// Where an upgrade control's count is written (`EEUIFMGAttribute::EEUIFMGAttribute` 00650fea,
/// the status bar's constructor): from its top left plus twice its border.
fn inset(place: Rectangle, border: u32) -> Rectangle {
    #[allow(clippy::cast_precision_loss, reason = "a thin border")]
    let step = (border * 2) as f32;
    let inside = Rectangle { left: place.left + step, top: place.top + step, ..place };
    assert!(inside.left >= place.left, "inside");
    assert!(inside.top >= place.top, "inside");
    inside
}

/// A control's text style from its record: its font's face, height and shadow, its text colour.
fn text_style(
    row: &db::generated::dbuicontrols::Row<'_>,
    fonts: &db::Table<'_>,
    strings: Option<&[u8]>,
) -> UpgradeStyle {
    let channel = |v: u32| v.min(255);
    let font = u32::try_from(row.font_index())
        .ok()
        .and_then(|f| fonts.record(f))
        .and_then(db::generated::dbuifonts::Row::new);
    #[allow(clippy::cast_precision_loss, reason = "a small height")]
    let pixels = font.map_or(12.0, |f| f.height_pixels().clamp(6, 64) as f32);
    let style = UpgradeStyle {
        pixels,
        face: face_path(strings, font),
        colour: channel(row.text_red()) << 16
            | channel(row.text_green()) << 8
            | channel(row.text_blue()),
        shadow: font.is_some_and(|f| f.shadow()),
        ..UpgradeStyle::default()
    };
    assert!((6.0..=64.0).contains(&style.pixels), "a readable size");
    assert!(style.colour <= 0x00ff_ffff, "a colour");
    style
}

/// The message box's face: `dbuifonts` record 28 (Tahoma 16), whose face
/// `UIFontTable::CreateClosestFont(0x1c, ...)` takes at the size the box asks
/// (`EEUIFError::EEUIFError` 0064aab7).
fn message_face(root: &std::path::Path, strings: Option<&[u8]>) -> String {
    const MESSAGE_FONT: u32 = 28;
    let bytes = read(root, "dbuifonts.dat").ok();
    let table = bytes
        .as_deref()
        .and_then(|b| db::Table::parse(b, db::generated::dbuifonts::RECORD_BYTES).ok());
    let row = table.as_ref().and_then(|t| t.record(MESSAGE_FONT));
    let face = face_path(strings, row.and_then(db::generated::dbuifonts::Row::new));
    assert!(face.ends_with(".ttf"), "a TrueType file");
    assert!(!face.is_empty(), "a path");
    face
}

pub(crate) fn face_path(
    names: Option<&[u8]>,
    font: Option<db::generated::dbuifonts::Row<'_>>,
) -> String {
    let mut name = [0u16; 64];
    let found = names.zip(font).and_then(|(dll, f)| {
        let id = u32::try_from(f.face_name_string_id()).ok()?;
        let length = db::strings::string(dll, id, &mut name).ok()?;
        let face = String::from_utf16(&name[..length])
            .ok()
            .filter(|n| !n.is_empty() && !n.contains(['/', '\\']))?;
        platform::font_file(&face, f.bold())
    });
    let path = found.unwrap_or_else(|| SYSTEM_FONT.to_owned());
    assert!(path.to_ascii_lowercase().ends_with(".ttf"), "a TrueType file");
    assert!(path.len() < 4096, "a path of sane length");
    path
}

/// How many characters of `text` fit in `room` pixels as `wide` measures them: up to the last
/// space that fits, or as many characters as fit when no space does
/// (`UIGetStringCutOffIndex`, which the chat line asks to cut at words).
fn fitting_characters(text: &str, room: f32, wide: &dyn Fn(&str) -> f32) -> usize {
    let mut fitting = 0usize;
    let mut at_space = None;
    for (count, (index, c)) in text.char_indices().enumerate() {
        if wide(&text[..index + c.len_utf8()]) > room {
            break;
        }
        fitting = count + 1;
        if c == ' ' {
            at_space = Some(count);
        }
    }
    let whole = fitting == text.chars().count();
    let cut = if whole { fitting } else { at_space.filter(|s| *s > 0).unwrap_or(fitting) };
    assert!(cut <= text.chars().count(), "within the text");
    assert!(cut <= fitting, "never more than fits");
    cut
}

/// The bold file of a face's regular one, as the system names it (`Tahoma.ttf` to
/// `Tahoma Bold.ttf` on macOS, `tahoma.ttf` to `tahomabd.ttf` on Windows,
/// `platform::bold_font_file`); the regular file itself where the system has no bold, so the
/// speakers are written in the regular face.
fn bold_face(face: &str) -> String {
    let bold = platform::bold_font_file(face).unwrap_or_else(|| face.to_owned());
    assert!(!bold.is_empty() || face.is_empty(), "a file for a file");
    assert!(bold.to_ascii_lowercase().ends_with(".ttf") || bold == face, "a TrueType file");
    bold
}

/// Each control that raises an event when pressed, as `(control position, event id)`.
fn button_events(root: &std::path::Path) -> Result<Vec<(i32, i32)>, String> {
    use db::generated::dbuicontrolevents::{RECORD_BYTES, Row};
    let bytes = read(root, "dbuicontrolevents.dat")?;
    let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let found: Vec<(i32, i32)> = (0..table.count())
        .filter_map(|p| table.record(p).and_then(Row::new))
        .filter(|r| r.trigger() == PRESSED && r.event_id() >= 0)
        .map(|r| (r.control(), r.event_id()))
        .collect();
    assert!(found.iter().all(|(_, e)| *e >= 0), "events have ids");
    assert!(found.len() <= table.count() as usize);
    Ok(found)
}

/// Form `form_id`'s resource bar text controls, with their fonts' heights.
fn labels(root: &std::path::Path, form_id: i32) -> Result<Vec<Label>, String> {
    use db::generated::{dbuicontrols, dbuifonts};
    let controls_bytes = read(root, "dbuicontrols.dat")?;
    let controls = db::Table::parse(&controls_bytes, dbuicontrols::RECORD_BYTES)
        .map_err(|e| format!("{e:?}"))?;
    let fonts_bytes = read(root, "dbuifonts.dat")?;
    let fonts =
        db::Table::parse(&fonts_bytes, dbuifonts::RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
    let names = language_dll(root);
    let mut found = Vec::new();
    for row in
        (0..controls.count()).filter_map(|p| controls.record(p).and_then(dbuicontrols::Row::new))
    {
        let known = RESOURCE_LABELS.iter().chain(&COUNTDOWN_LABELS);
        let Some((_, field)) = known.clone().find(|(id, _)| *id == row.control_id()) else {
            continue;
        };
        assert!(known.clone().any(|(id, _)| *id == row.control_id()), "a label we know");
        if row.form_id() != form_id {
            continue;
        }
        let font = u32::try_from(row.font_index())
            .ok()
            .and_then(|f| fonts.record(f))
            .and_then(dbuifonts::Row::new);
        #[allow(clippy::cast_precision_loss, reason = "a small height")]
        let pixels = font.map_or(10.0, |f| f.height_pixels().clamp(6, 64) as f32);
        let channel = |v: u32| v.min(255);
        found.push(Label {
            layout: layout_of!(row),
            colour: channel(row.text_red()) << 16
                | channel(row.text_green()) << 8
                | channel(row.text_blue()),
            placing: TextPlacing {
                alignment: row.text_alignment(),
                #[allow(clippy::cast_precision_loss, reason = "a clamped border")]
                border: row.border_thickness_pixels().clamp(0, 64) as f32,
                fit: row.fit_rectangle_to_text(),
            },
            sized: (row.control_type(), row.scale_font(), row.border_thickness_pixels()),
            backing: Backing::of(&row),
            pixels,
            field: *field,
            face: face_path(names.as_deref(), font),
        });
    }
    assert!(found.len() <= RESOURCE_LABELS.len() + COUNTDOWN_LABELS.len(), "each label once");
    assert!(found.iter().all(|l| l.colour >> 24 == 0), "colours without alpha");
    assert!(found.iter().all(|l| (6.0..=64.0).contains(&l.pixels)), "heights clamped");
    Ok(found)
}

#[cfg(test)]
mod storm_places;

#[cfg(test)]
pub(crate) mod tests {
    /// Checks the diplomacy status bitmap's region as `EEUIEDSOpen` (005c3a3a) picks it:
    /// defeated before all, a human who left before out of the game, a computer always in.
    #[test]
    fn the_status_region_follows_the_forms_order() {
        use super::{STATUS_DEFEATED, STATUS_IN, STATUS_LEFT, STATUS_OUT, status_region};
        assert_eq!(status_region(true, (true, true, true)), STATUS_DEFEATED);
        assert_eq!(status_region(true, (false, true, true)), STATUS_LEFT);
        assert_eq!(status_region(true, (false, false, true)), STATUS_OUT);
        assert_eq!(status_region(true, (false, false, false)), STATUS_IN);
        assert_eq!(status_region(false, (false, true, true)), STATUS_IN);
    }

    use super::{Hud, IN_GAME_FORM};
    use platform::{Button, Event};
    use view::interface::Canvas;
    use view::layout::Rectangle;

    /// The minimap lays the map in the original's fixed diamond (`MiniMapSetupTransform`):
    /// the corner `(0, side)` at the square's top left, `(side, 0)` at its bottom right, and
    /// the map's centre at the square's centre; a pixel and its map point invert each other,
    /// and the ground texture's pixel under a screen pixel is the one the point rounds to.
    #[test]
    fn the_minimap_stands_the_map_in_the_fixed_diamond() {
        let area = Rectangle { left: 600.0, top: 400.0, right: 856.0, bottom: 656.0 };
        let turn = super::Orientation::fixed(area, (50, 50));
        let near =
            |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).abs() < 3.0 && (p.1 - q.1).abs() < 3.0;
        assert!(near(turn.pixel((0.0, 50.0)), (600.0, 400.0)), "{:?}", turn.pixel((0.0, 50.0)));
        assert!(near(turn.pixel((100.0, 50.0)), (856.0, 656.0)), "{:?}", turn.pixel((100.0, 50.0)));
        assert!(near(turn.pixel((50.0, 50.0)), (728.0, 528.0)), "the centre in the middle");
        let back = turn.point(turn.pixel((30.0, 70.0))).expect("on the map");
        assert!((back.0 - 30.0).abs() < 1.0e-3 && (back.1 - 70.0).abs() < 1.0e-3, "inverted");
        let placement = view::minimap_cells::Placement::new(50, 50);
        let expected = placement.pixel_at((30.5, 70.5)).expect("in the texture");
        assert_eq!(turn.texel(turn.pixel((30.5, 70.5))), Some(expected), "the same texel");
    }

    /// The minimap keeps square tiles in an area of any shape, as the original's minimap
    /// viewport keeps the orthographic projection's square units in its control's rectangle:
    /// in the wider areas a widescreen frame gives it, the map is as tall and centred.
    #[test]
    fn the_minimap_keeps_its_shape_in_wider_areas() {
        let area =
            |width: f32| Rectangle { left: 600.0, top: 450.0, right: 600.0 + width, bottom: 600.0 };
        let square = super::Orientation::fixed(area(200.0), (50, 50));
        for width in [200.0, 267.0, 350.0] {
            let turn = super::Orientation::fixed(area(width), (50, 50));
            assert!((turn.square.2 - square.square.2).abs() < 1.0e-3, "limited by the height");
            assert!((turn.centre.0 - (600.0 + width / 2.0)).abs() < 1.0e-3, "centred across");
            for edge in [(0.0, 50.0), (50.0, 0.0), (100.0, 50.0), (50.0, 100.0)] {
                let (x, y) = turn.pixel(edge);
                assert!(x >= 599.0 && x <= 601.0 + width, "inside across: {x}");
                assert!((449.0..=601.0).contains(&y), "inside down: {y}");
            }
        }
    }

    /// The in-game form's text labels the game fills (the title, the status box's names, the
    /// resource bar's numbers, the win/lose label) are sized as `SetupFont` sizes any label
    /// with `scale_font`: its rectangle's height in whole pixels as points (× 72 / 96, + 1). At
    /// 1024 × 768 the title's 21.76 pixels are 22 and give 17, the civilization's 18.56 are 19
    /// and give 15, the unit's 17.28 give 13 and the numbers' 17.9 are 18 and give 14, as
    /// seven pictures of the original at that size show them (`notes/interface.md` 19.2). The
    /// result drawn in the win/lose label stays inside it.
    #[test]
    fn the_in_game_labels_take_the_engines_sizes() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let (width, height) = (1024u32, 768u32);
        let parent = hud.parent_on(width, height);
        let size = |caption: &super::Caption| {
            let place = caption.layout.pixels(&parent, hud.exclusive);
            let bytes = hud.faces.get(&caption.face).expect("the label's face");
            let font = view::font::Font::parse(bytes).expect("a font");
            caption.scaling.pixels(
                (caption.pixels, super::line_height(&font, caption.pixels)),
                place.bottom - place.top,
                768.0,
            )
        };
        let status = |slot: usize| hud.art.status[slot].as_ref().expect("a status label");
        assert_eq!(size(status(3)), 17.0, "the title");
        assert_eq!((size(status(0)), size(status(1))), (15.0, 13.0), "the names");
        assert_eq!(status(0).placing.map(|p| p.alignment), Some(1), "the civilization centred");
        assert_eq!(status(1).placing.map(|p| p.alignment), Some(0), "the unit's name left");
        let notice = hud.paused.as_ref().expect("the win/lose label");
        let place = notice.layout.pixels(&parent, hud.exclusive);
        assert_eq!(notice.placing.map(|p| (p.alignment, p.fit)), Some((2, true)), "right, fitted");
        assert!(size(notice) > 0.0 && place.right > place.left, "a sized label");
        let food = hud.labels.first().expect("a resource label");
        let (kind, scaled, border) = food.sized;
        let scaling = crate::font_size::Scaling::of(kind, scaled, border, hud.designed_height);
        let place = food.layout.pixels(&parent, hud.exclusive);
        assert_eq!(
            scaling.pixels((food.pixels, food.pixels), place.bottom - place.top, 768.0),
            14.0
        );
        let mut pixels = vec![0u32; (width * height) as usize];
        let mut canvas = Canvas::new(&mut pixels);
        assert!(hud.draw_notice("You are Victorious!", (width, height), &mut canvas));
        let [x0, y0, x1, y1] = view::interface::clipped(place_of(&hud, notice), (width, height));
        let lit = (y0..y1)
            // A label that fits its text ends it 2 pixels past the record (`TextPlacing::left`).
            .flat_map(|y| (x0..x1 + 2).map(move |x| (x, y)))
            .filter(|(x, y)| pixels[(y * width + x) as usize] != 0)
            .count();
        assert!(lit > 0, "the words inside the label");
        assert_eq!(pixels.iter().filter(|p| **p != 0).count(), lit, "and nowhere else");
    }

    fn place_of(hud: &Hud, caption: &super::Caption) -> Rectangle {
        caption.layout.pixels(&hud.parent_on(1024, 768), hud.exclusive)
    }

    /// The options button blinks as `UIBlinkingButton::CopyData` (10064b26) fades it: from 0 up
    /// to 1 over the first 250 ms, down to 0 over the next, sin(π/4) half way up.
    #[test]
    fn a_blinking_button_fades_in_and_out() {
        assert!(super::blink_opacity(0) < 1.0e-6, "it starts clear");
        assert!((super::blink_opacity(125) - core::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-6);
        assert!(super::blink_opacity(249) > 0.99, "up by the period's end");
        assert!(super::blink_opacity(250) > 0.99 && super::blink_opacity(499) < 0.01, "and down");
        assert!(super::blink_opacity(500) < 1.0e-6, "then up again");
    }

    /// The status box's stat buttons as their records place and style them: button 1 a cell in
    /// the box's first column under the portrait, its text ("SRMUpgrade Text 1") across the
    /// button's lower edge, the texts Tahoma 12 white centred, the buttons white at 0.15 with a
    /// one-pixel border. Drawing a button paints its cell and its text inside the text's place.
    #[test]
    fn the_stat_buttons_follow_their_records() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let (width, height) = (800u32, 600u32);
        let parent = hud.parent_on(width, height);
        let place = |list: &[(u8, super::Layout)], i: u8| {
            list.iter().find(|(n, _)| *n == i).map(|(_, l)| l.pixels(&parent, hud.exclusive))
        };
        let button = place(&hud.upgrade_buttons, 0).expect("SRMUpgrade Button 1");
        let label = &hud.upgrade_texts.iter().find(|(n, _)| *n == 0).expect("SRMUpgrade Text 1").1;
        let text = label.layout.pixels(&parent, hud.exclusive);
        let portrait = hud.art.portrait.expect("the portrait").pixels(&parent, hud.exclusive);
        assert!(button.top >= portrait.bottom - 1.0, "under the portrait");
        assert!((button.left - portrait.left).abs() <= 1.0, "in its column");
        assert!(text.top > button.top && text.top < button.bottom, "the text over its lower edge");
        assert!(text.bottom >= button.bottom, "down to the button's bottom");
        let style = hud.upgrade_style.as_ref().expect("styled from the records");
        assert_eq!((label.pixels, label.colour), (12.0, 0x00ff_ffff));
        assert_eq!(label.placing.map(|p| p.alignment), Some(1), "centred");
        assert_eq!((style.fill, style.border), (0x00ff_ffff, 1));
        assert!((style.opacity - 0.15).abs() < 1.0e-6, "white at 0.15");
        let mut pixels = vec![0u32; (width * height) as usize];
        let buttons = [super::UpgradeButton {
            index: 0,
            stat: 1,
            resource: None,
            label: "Atk",
            text: "60+0".to_owned(),
            dimmed: false,
            queued: 0,
        }];
        assert_eq!(hud.draw_upgrades(&buttons, (width, height), &mut Canvas::new(&mut pixels)), 1);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let lit = |r: Rectangle| {
            (r.top as u32..r.bottom as u32)
                .flat_map(|y| (r.left as u32..r.right as u32).map(move |x| (x, y)))
                .filter(|(x, y)| pixels[(y * width + x) as usize] != 0)
                .count()
        };
        assert!(lit(button) > 0, "the button's cell is drawn");
        assert!(lit(text) > 0, "its text is drawn");
    }

    /// The minimap's view outline (`view::view_quad`) from the farthest perspective camera over
    /// the map's middle: its four corners stand about the point looked at on the minimap, and
    /// the lines drawn stay inside the minimap's area.
    #[test]
    fn the_view_outline_is_drawn_on_the_minimap() {
        let camera = view::scene::Camera::perspective((64.0, 64.0), 0.0, 1.0);
        let area = Rectangle { left: 600.0, top: 450.0, right: 790.0, bottom: 590.0 };
        let turn = super::Orientation::fixed(area, (64, 64));
        let placement = view::minimap_cells::Placement::new(64, 64);
        let found = view::view_quad::corners(&camera, (800, 600), &placement).unwrap();
        let corners = found.map(|p| Some(turn.textured(p)));
        let middle = turn.pixel((64.0, 64.0));
        for corner in corners.iter().flatten() {
            let off = (corner.0 - middle.0).hypot(corner.1 - middle.1);
            assert!(off < 45.0, "by the point looked at: {off}");
        }
        let mut pixels = vec![0u32; 800 * 600];
        let drawn = super::draw_outline(
            &mut Canvas::new(&mut pixels),
            (800, 600),
            [600, 450, 790, 590],
            corners,
        );
        assert!(drawn > 8, "four lines of pixels");
        let outside = pixels.iter().enumerate().filter(|(i, p)| {
            let (x, y) = (i % 800, i / 800);
            **p != 0 && !((600..790).contains(&x) && (450..590).contains(&y))
        });
        assert_eq!(outside.count(), 0, "clipped to the minimap");
        // A square about the area's corner (601, 451): a pixel right and down, and nothing on
        // the area's own outer pixels.
        let mut pixels = vec![0u32; 800 * 600];
        let square = [(590.0, 440.0), (610.0, 440.0), (610.0, 460.0), (590.0, 460.0)].map(Some);
        let area = [600, 450, 790, 590];
        super::draw_outline(&mut Canvas::new(&mut pixels), (800, 600), area, square);
        let at = |x: usize, y: usize| pixels[y * 800 + x] != 0;
        assert!(at(611, 451) && at(611, 461) && at(601, 461), "a pixel right and down");
        assert!(!at(611, 450) && !at(600, 461) && !at(610, 455), "a pixel short of the edges");
    }

    /// The in-game form at 4:3, 16:9 and 21:9 (960, 1280 and 1680 by 720): every background and
    /// control is placed by fractions of the screen (`notes/interface.md` 2), so the panels span
    /// the width at the same heights, the minimap's area widens with the screen and keeps its
    /// rows, and the buttons are where clicks find them.
    #[test]
    fn the_in_game_form_lays_out_at_every_aspect() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let narrow = hud.minimap_area(960, 720).expect("the minimap's frame");
        let camera = view::scene::Camera::perspective((50.0, 50.0), 0.0, 1.0);
        for width in [960u32, 1280, 1680] {
            let form = hud.form_on(width, 720);
            #[allow(clippy::cast_precision_loss)]
            let across = width as f32;
            assert_eq!((form.left, form.right, form.bottom), (0.0, across, 720.0), "full screen");
            let area = hud.minimap_area(width, 720).expect("the minimap's frame");
            assert_eq!((area.top, area.bottom), (narrow.top, narrow.bottom), "the same rows");
            let share = |r: Rectangle, w: f32| (r.right - r.left) / w;
            assert!((share(area, across) - share(narrow, 960.0)).abs() < 2.0 / 960.0, "stretched");
            let mut pixels = vec![0u32; (width * 720) as usize];
            assert!(hud.draw(width, 720, false, &mut Canvas::new(&mut pixels)) > 20_000);
            let row = &pixels[(710 * width) as usize..(711 * width) as usize];
            let covered = row.iter().filter(|p| **p != 0).count();
            assert!(covered * 10 > row.len() * 9, "the bottom panels span the width: {covered}");
            idle_citizen_button_reports(&hud, &camera, (width, 720), 100);
        }
    }

    /// A selected unit of slot 3: the unit information panel shows its name and hit points.
    fn unit_info_shows(
        hud: &Hud,
        world: &game::world::World<'_>,
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) {
        let unit = world.units().iter().find(|u| u.alive && u.owner == 3).map(|u| u.id).unwrap();
        hud.draw(size.0, size.1, true, pixels);
        let before = pixels.to_vec();
        let lines = hud.draw_unit_info(world, &[unit], ("British", None, 0, None), size, pixels);
        if std::path::Path::new(super::SYSTEM_FONT).exists() {
            assert_eq!(lines, 4, "civilization, name, bonus and hit points");
            assert!(
                before.iter().zip(pixels.iter()).filter(|(a, b)| a != b).count() > 50,
                "they show"
            );
        }
    }

    /// The minimap shows the map as the view does: a point to the right of the camera's target on
    /// screen is to the right of the minimap's centre, one above it above, and the minimap's
    /// point for a pixel inverts its pixel for a point.
    fn minimap_matches_the_view(camera: &view::scene::Camera, area: Rectangle, side: u32) {
        let turn = super::Orientation::of(camera, area, side);
        let (cx, cy, _) = camera.target;
        let screen = |p: (f32, f32)| camera.project([p.0, p.1, 0.0], 800, 600).unwrap();
        let centre = screen((cx, cy));
        for offset in [(5.0, 0.0), (0.0, 5.0), (-3.0, 4.0), (4.0, 4.0)] {
            let point = (cx + offset.0, cy + offset.1);
            let (on_screen, on_minimap) = (screen(point), turn.pixel(point));
            let view = (on_screen.0 - centre.0, on_screen.1 - centre.1);
            let mini = (on_minimap.0 - turn.centre.0, on_minimap.1 - turn.centre.1);
            assert!(
                view.0 * mini.0 >= -1.0e-3 && view.1 * mini.1 >= -1.0e-3,
                "same directions: {view:?} {mini:?}"
            );
            let back = turn.point(on_minimap).unwrap();
            assert!(
                (back.0 - point.0).abs() < 1.0e-2 && (back.1 - point.1).abs() < 1.0e-2,
                "inverts"
            );
        }
    }

    /// The Idle Citizen button reports its event when its centre is clicked.
    fn idle_citizen_button_reports(
        hud: &Hud,
        camera: &view::scene::Camera,
        size: (u32, u32),
        side: u32,
    ) {
        let (layout, ..) =
            hud.buttons.iter().find(|(_, e, _)| *e == super::IDLE_CITIZEN).expect("the button");
        let place = layout.pixels(&hud.parent_on(size.0, size.1), hud.exclusive);
        #[allow(clippy::cast_possible_truncation)]
        let (x, y) =
            (((place.left + place.right) / 2.0) as i32, ((place.top + place.bottom) / 2.0) as i32);
        let press = [Event::MouseUp { button: Button::Left, x, y }];
        assert_eq!(hud.route(&press, (size, camera), side).pressed, Some(super::IDLE_CITIZEN));
    }

    /// The in-game options form draws its dialog with its buttons captioned from the string
    /// table, and clicking a button's centre reports that button.
    #[test]
    fn the_options_form_draws_with_captions() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let options = Hud::load(&root, super::OPTIONS_FORM).unwrap();
        let (width, height) = (800u32, 600u32);
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        assert!(options.has_backgrounds(), "its body and its gold frame");
        let written = options.draw(width, height, false, &mut Canvas::new(&mut pixels));
        let captions = options.draw_captions((width, height), &mut Canvas::new(&mut pixels));
        eprintln!("{written} pixels, {captions} captions, {} buttons", options.clickable.len());
        assert!(options.clickable.len() >= 8, "the visible buttons");
        if super::language_dll(&root).is_some() {
            assert!(captions >= 8, "each visible button has its caption");
        }
        let (layout, control) =
            options.clickable.iter().find(|(_, c)| *c == super::RETURN_TO_GAME).unwrap();
        let place = layout.pixels(&options.parent_on(width, height), options.exclusive);
        #[allow(clippy::cast_possible_truncation)]
        let (x, y) =
            (((place.left + place.right) / 2.0) as i32, ((place.top + place.bottom) / 2.0) as i32);
        let click = [Event::MouseUp { button: Button::Left, x, y }];
        assert_eq!(options.clicked(&click, (width, height)), Some(*control));
        assert!(
            options.clickable.iter().any(|(_, c)| *c == super::RESIGN),
            "Resign shows until the opening hides it (`crate::briefing::options_hidden`)"
        );
        save_bmp(&root.join("game/options.bmp"), (width, height), &pixels);
    }

    /// The options form draws only inside its record's rectangle (0.225 to 0.776 across, 0.083
    /// to 0.518 down), not over the screen: its parchment is laid out full-screen but clipped
    /// to the dialog, as the original's is. Every pixel outside the rectangle keeps the game
    /// drawn behind it, and pixels at the rectangle's corners and centre change.
    #[test]
    fn the_options_form_draws_at_its_records_size() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let options = Hud::load(&root, super::OPTIONS_FORM).unwrap();
        let (width, height) = (800u32, 600u32);
        let pattern: Vec<u32> =
            (0..width * height).map(|i| i.wrapping_mul(2_654_435_761) >> 8).collect();
        let mut pixels = pattern.clone();
        options.draw(width, height, false, &mut Canvas::new(&mut pixels));
        options.draw_captions((width, height), &mut Canvas::new(&mut pixels));
        let form = options.form_on(width, height);
        assert_eq!((form.left, form.right), (180.0, 621.0), "the record's width, not the screen's");
        assert_eq!((form.top, form.bottom), (50.0, 311.0), "and its height");
        let mut changed = [0u32; 2];
        for y in 0..height {
            for x in 0..width {
                #[allow(clippy::cast_precision_loss)]
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let inside =
                    px >= form.left && px < form.right && py >= form.top && py < form.bottom;
                let at = (y * width + x) as usize;
                changed[usize::from(inside)] += u32::from(pixels[at] != pattern[at]);
            }
        }
        assert_eq!(changed[0], 0, "nothing drawn outside the form");
        assert!(changed[1] > 400 * 250, "the form filled: {}", changed[1]);
    }

    /// "GAME PAUSED" draws at the top right of the in-game form, inside its notice label.
    #[test]
    fn game_paused_draws_at_the_top_right() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let (width, height) = (800u32, 600u32);
        let mut pixels = vec![0u32; (width * height) as usize];
        if super::language_dll(&root).is_none() {
            assert!(!hud.draw_paused((width, height), &mut Canvas::new(&mut pixels)));
            return;
        }
        assert!(hud.draw_paused((width, height), &mut Canvas::new(&mut pixels)), "it draws");
        let lit: Vec<(u32, u32)> = (0..width * height)
            .filter(|i| pixels[*i as usize] != 0)
            .map(|i| (i % width, i / width))
            .collect();
        assert!(lit.len() > 100, "the words have pixels");
        assert!(lit.iter().all(|(x, _)| *x >= width / 2), "on the right half");
        assert!(lit.iter().all(|(_, y)| *y < height / 10), "at the top");
        assert!(lit.iter().any(|(x, _)| *x > width * 95 / 100), "flush right");
    }

    /// The diplomacy and chat forms load from the user's data; diplomacy's OK and Cancel buttons
    /// can be clicked, and the buttons that open the forms name them.
    #[test]
    fn the_diplomacy_and_chat_forms_load() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let diplomacy = Hud::load(&root, super::DIPLOMACY_FORM).unwrap();
        let clickable: Vec<u32> = diplomacy.clickable.iter().map(|(_, c)| *c).collect();
        assert!(
            clickable.contains(&super::DIPLOMACY_OK)
                && clickable.contains(&super::DIPLOMACY_CANCEL)
        );
        // No per-player placeholders: no "Arial" or "Unknown" captions from check boxes and
        // tribute buttons.
        assert!(diplomacy.captions.iter().all(|c| c.text != "Arial" && c.text != "Unknown"));
        let (width, height) = (800u32, 600u32);
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        assert!(
            diplomacy.has_backgrounds(),
            "its generic background fills it: black at half opacity"
        );
        diplomacy.draw(width, height, false, &mut Canvas::new(&mut pixels));
        diplomacy.draw_captions((width, height), &mut Canvas::new(&mut pixels));
        save_bmp(&root.join("game/diplomacy.bmp"), (width, height), &pixels);
        let chat = Hud::load(&root, super::CHAT_FORM).unwrap();
        assert!(!chat.captions.is_empty(), "the chat form's title");
        let mut chat_pixels = vec![0x0020_4020u32; (width * height) as usize];
        chat.draw(width, height, false, &mut Canvas::new(&mut chat_pixels));
        chat.draw_captions((width, height), &mut Canvas::new(&mut chat_pixels));
        let typed = chat.draw_lines(
            &["hello there_"],
            ((0.25, 0.675), 14.0),
            (width, height),
            &mut Canvas::new(&mut chat_pixels),
        );
        assert_eq!(typed, 1, "the typed line draws");
        save_bmp(&root.join("game/chat.bmp"), (width, height), &chat_pixels);
        assert_eq!(super::form_for(super::DIPLOMACY), Some(super::DIPLOMACY_FORM));
        assert_eq!(super::form_for(super::CHAT), Some(super::CHAT_FORM));
        assert_eq!(super::form_for(super::IDLE_CITIZEN), None, "idle citizen opens nothing");
    }

    /// The repository root and Waterloo's scenario, when the user's game data is there.
    fn waterloo() -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        (scenario.exists() && root.join("game/data/textures").exists()).then_some((root, scenario))
    }

    /// The colour the scene is painted before the interface is drawn over it, to find where the
    /// scene shows through.
    pub(crate) const SEE_THROUGH: u32 = 0x00ff_00ff;

    /// Frame sizes the seam checks draw at: the form's designed 800 × 600, the user's window,
    /// and sizes whose scale from the designed one is not whole (1.28, 1.7075, 2.01, 1.6, 2.4).
    pub(crate) const SEAM_SIZES: [(u32, u32); 6] =
        [(800, 600), (1024, 768), (1366, 768), (1608, 720), (1280, 720), (1920, 1080)];

    /// The scene's pixels showing through a seam of the interface: a pixel of the scene's colour
    /// with interface on both sides of it, across or down, that `expected` does not excuse.
    pub(crate) fn seam_pixels(
        pixels: &[u32],
        (width, height): (u32, u32),
        expected: &dyn Fn(u32, u32) -> bool,
    ) -> u32 {
        assert_eq!(pixels.len() as u64, u64::from(width) * u64::from(height), "a whole frame");
        assert!(width >= 3 && height >= 3, "pixels with neighbours");
        let at = |x: u32, y: u32| pixels[(y * width + x) as usize];
        let mut seams = 0u32;
        for y in 1..height - 1 {
            for x in 1..width - 1 {
                if at(x, y) != SEE_THROUGH || expected(x, y) {
                    continue;
                }
                let across = at(x - 1, y) != SEE_THROUGH && at(x + 1, y) != SEE_THROUGH;
                let down = at(x, y - 1) != SEE_THROUGH && at(x, y + 1) != SEE_THROUGH;
                seams += u32::from(across || down);
            }
        }
        assert!(seams <= width * height, "a pixel once at most");
        seams
    }

    /// The in-game form's backgrounds and controls, drawn in software over a frame of the
    /// scene's colour at sizes with whole and fractional scales, leave no one-pixel line of the
    /// scene outside their pieces (the form's rectangles end on their last pixels, which were
    /// once left undrawn), and cover the bottom row. Inside a piece the scene shows only where
    /// the art's own texels are clear. The 800 x 600 frame is written to
    /// `game/compare/seams/software-800x600.bmp` to look at.
    #[test]
    fn the_in_game_form_shows_no_seams() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        for (width, height) in SEAM_SIZES {
            let mut pixels = vec![SEE_THROUGH; (width * height) as usize];
            assert!(hud.draw(width, height, false, &mut Canvas::new(&mut pixels)) > 20_000);
            let parent = hud.parent_on(width, height);
            let places: Vec<Rectangle> =
                hud.pieces.iter().map(|p| p.layout.pixels(&parent, hud.exclusive)).collect();
            #[allow(clippy::cast_precision_loss)]
            let inside = |x: u32, y: u32| {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                places.iter().any(|r| px > r.left && px < r.right && py > r.top && py < r.bottom)
            };
            let seams = seam_pixels(&pixels, (width, height), &inside);
            assert_eq!(seams, 0, "no seams at {width} x {height}");
            let bottom = &pixels[((height - 1) * width) as usize..];
            assert!(!bottom.contains(&SEE_THROUGH), "the bottom row covered at {width} x {height}");
            if (width, height) == (800, 600) {
                let directory = root.join("game/compare/seams");
                std::fs::create_dir_all(&directory).unwrap();
                save_bmp(&directory.join("software-800x600.bmp"), (width, height), &pixels);
            }
        }
    }

    /// Writes `0x00RRGGBB` pixels to a BMP at `path`, to look at.
    pub(crate) fn save_bmp(path: &std::path::Path, (width, height): (u32, u32), pixels: &[u32]) {
        let mut rgb: Vec<[u8; 3]> = pixels
            .iter()
            .map(|c| {
                let [_, r, g, b] = c.to_be_bytes();
                [r, g, b]
            })
            .collect();
        let image = view::Image { width, height, pixels: &mut rgb };
        let mut file = vec![0u8; view::bmp_bytes(width, height) as usize];
        view::write_bmp(&image, &mut file);
        // A fresh copy of `game/` may lack the folder (`game/compare` holds the reference shots).
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(path, &file).unwrap();
    }

    /// The in-game form over Waterloo's running world at 800 × 600: the visible backgrounds load
    /// and draw, the minimap fills the space inside its frame, a click there is held back from
    /// the world and gives a map point to look at, and a click in the open view goes through.
    /// The frame is written to `game/hud.bmp` (git-ignored) to look at.
    #[test]
    fn the_in_game_form_draws_and_routes_clicks() {
        let Some((root, scenario)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        // 22 backgrounds, 31 visible textured controls (the icon bar's texture is its icons'
        // frame, drawn per icon), 5 game-drawn fills (minimap bars, epoch backing), the two
        // sub-panels' backgrounds (`dbuiback` 0x97, 0x98), hidden till open, the Cancel UI Mode
        // button, hidden until a mode is under way, and the large civilization and briefing
        // alerts, hidden until they blink.
        assert_eq!(hud.pieces(), 22 + 31 + 5 + 2 + 3, "the in-game form's pieces load");
        group_buttons_and_icon_bar(&hud, (800, 600));
        let drawn = crate::scene::World::load(&root, scenario.to_str().unwrap()).unwrap();
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        let (width, height) = (800u32, 600u32);
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        let written = hud.draw(width, height, false, &mut Canvas::new(&mut pixels));
        let mut panel = pixels.clone();
        let with = hud.draw(width, height, true, &mut Canvas::new(&mut panel));
        let differ = pixels.iter().zip(&panel).filter(|(a, b)| a != b).count();
        assert!(with > 0 && differ > 1000, "a selection shows the unit panel: {differ}");
        assert!(written > 20_000, "the panels cover their places: {written}");
        let area = hud.minimap_area(width, height).expect("the minimap's frame is in the form");
        let players = crate::scene::player_palette(&[]);
        let palette = view::Palette { terrain: &drawn.colours, players: &players, tints: &[] };
        #[allow(clippy::cast_precision_loss)]
        let middle = world.map().side() as f32 / 2.0;
        let camera = view::scene::Camera::top_down((middle, middle, 0.0), 4.0);
        let mut canvas = Canvas::new(&mut pixels);
        let minimap =
            hud.draw_minimap((&world, 1, &[]), palette, (&camera, (width, height)), &mut canvas);
        minimap_matches_the_view(&camera, area, world.map().side());
        {
            // The layer holds a marker for each unit player 1 sees, and ground under them.
            let layer = hud.minimap_layer.borrow();
            assert!(layer.markers() > 5, "markers for the units in sight: {}", layer.markers());
            assert!(layer.markers() <= world.units().len(), "one a unit at most");
            assert!(layer.ground((64, 64)).is_some_and(|c| c != [0, 0, 0]), "ground in the middle");
            let mut texture = layer.ground_texture().to_vec();
            let image = view::Image { width: 128, height: 128, pixels: &mut texture };
            let mut file = vec![0u8; view::bmp_bytes(128, 128) as usize];
            view::write_bmp(&image, &mut file);
            std::fs::write(root.join("game/minimap_ground.bmp"), &file).unwrap();
        }
        assert!(minimap > 10_000, "the minimap fills its area: {minimap}");
        // The resource bar's six numbers, in the system's Arial when it has one.
        let before = pixels.clone();
        let labels = hud.draw_labels(&world, 3, (width, height), &mut Canvas::new(&mut pixels));
        if std::path::Path::new(super::SYSTEM_FONT).exists() {
            assert_eq!(labels, 6, "food, wood, stone, gold, iron and population");
            // Font 25 names face 4, Tahoma, in the language DLL.
            if super::language_dll(&root).is_some() {
                // macOS names the file `Tahoma.ttf`, Windows `tahoma.ttf`.
                let tahoma = |face: &str| face.to_ascii_lowercase().ends_with("tahoma.ttf");
                // The countdowns' clocks keep their own font.
                let mut numbers =
                    hud.labels.iter().filter(|l| !matches!(l.field, super::Field::Countdown(_)));
                assert!(numbers.all(|l| tahoma(&l.face)), "{:?}", hud.labels[0].face);
                // The chat's speakers take their face's bold, by the system's own file name
                // (Windows' `tahomabd.ttf`, not a macOS-style `tahoma Bold.ttf`).
                if let Some((style, _, _)) = hud.art.chat_style.as_ref() {
                    let bold = std::path::Path::new(&hud.art.chat_bold);
                    if bold.exists() {
                        assert_ne!(hud.art.chat_bold, style.face, "the bold is its own file");
                        assert!(hud.faces.contains_key(&hud.art.chat_bold), "and is loaded");
                    }
                }
            }
            let changed = before.iter().zip(&pixels).filter(|(a, b)| a != b).count();
            assert!(changed > 30, "the numbers show: {changed}");
        }
        #[allow(clippy::cast_possible_truncation)]
        let centre =
            (((area.left + area.right) / 2.0) as i32, ((area.top + area.bottom) / 2.0) as i32);
        let clicks = [
            Event::MouseDown { button: Button::Left, x: centre.0, y: centre.1 },
            Event::MouseUp { button: Button::Left, x: centre.0, y: centre.1 },
            Event::MouseUp { button: Button::Left, x: 400, y: 300 },
        ];
        let side = world.map().side();
        let routed = hud.route(&clicks, ((width, height), &camera), side);
        let (to_world, look) = (routed.world, routed.look);
        assert_eq!(routed.pressed, None, "no button under these clicks");
        idle_citizen_button_reports(&hud, &camera, (width, height), side);
        assert_eq!(to_world, [clicks[2]], "only the click in the open view reaches the world");
        let (x, y) = look.expect("the minimap click gives a point");
        #[allow(clippy::cast_precision_loss)]
        let half = side as f32 / 2.0;
        assert!(
            (x - half).abs() < 2.0 && (y - half).abs() < 2.0,
            "its centre is the map's: {x}, {y}"
        );
        unit_info_shows(&hud, &world, (width, height), &mut Canvas::new(&mut pixels));
        panel_controls(&hud, (width, height), &mut Canvas::new(&mut pixels));
        diplomacy_rows_show(&root, &world, (width, height));
        locked_teams_lock_the_allied_boxes(&root, &mut world, (width, height));
        save_bmp(&root.join("game/hud.bmp"), (width, height), &pixels);
    }

    /// The statistics texts follow the original's formats: headings cut or padded to 18
    /// characters, four-digit numbers, and wonders open two epochs past the start, no later
    /// than the highest, never before epoch 3. The headings here are stand-ins.
    #[test]
    fn the_statistics_follow_the_formats() {
        let texts =
            super::statistics_texts(["Heads", "Wonders", "Opening at once"], (3, 25), 2, "E");
        assert_eq!(texts[0], format!("{:<18}  0003/0025", "Heads"));
        assert_eq!(texts[1], format!("{:<18}  0002", "Wonders"));
        assert_eq!(texts[2], format!("{:<18} {:<18}", "Opening at once", "E"));
        let long =
            super::statistics_texts(["A heading longer than its column", "", ""], (0, 0), 0, "");
        assert!(long[0].starts_with("A heading longer t  "), "{:?}", long[0]);
        assert_eq!(super::wonder_epoch(1, 13), 3, "Stone Age starts open in the Bronze Age");
        assert_eq!(super::wonder_epoch(5, 13), 7, "two epochs on");
        assert_eq!(super::wonder_epoch(9, 10), 10, "capped at the highest");
        assert_eq!(super::wonder_epoch(0, 2), 3, "never before epoch 3");
    }

    /// An icon four texels wide shows its last three at rest and its first three while pressed,
    /// on the pixels and as the sprite's corners alike (004cff8b, 004d016b).
    #[test]
    fn a_pressed_icon_moves_a_texel() {
        use super::{IconState, Rectangle, draw_icon};
        assert_eq!(IconState::Rest.texels(64), (1, 63), "all but the first");
        assert_eq!(IconState::Pressed.texels(64), (0, 63), "all but the last");
        assert_eq!(IconState::Rest.texels(1), (0, 1), "a single texel stays");
        let texels: Vec<u32> = (0..16).map(|at| 0xff00_0000 | at).collect();
        let icon = (4, 4, texels);
        let place = Rectangle { left: 0.0, top: 0.0, right: 3.0, bottom: 3.0 };
        for (shown, first) in [(IconState::Rest, 5), (IconState::Pressed, 0)] {
            let mut pixels = vec![0u32; 9];
            let mut canvas = Canvas::new(&mut pixels);
            draw_icon(&mut canvas.frame(3, 3), place, &icon, shown);
            let row = |at: u32| [first + at, first + at + 1, first + at + 2];
            let expected: Vec<u32> = [row(0), row(4), row(8)].concat();
            assert_eq!(pixels, expected, "three texels each way from the first shown");
        }
    }

    /// The ten saved-group buttons are groups 0 to 9 left to right along the bottom, and the
    /// icon bar beside them lays its strip out on the control's place.
    fn group_buttons_and_icon_bar(hud: &Hud, (width, height): (u32, u32)) {
        let groups: Vec<u8> = hud.art.group_buttons.iter().map(|(g, _)| *g).collect();
        assert_eq!(groups, (0..10).collect::<Vec<u8>>(), "the digits' ten groups");
        #[allow(clippy::cast_possible_truncation)]
        let y = (height as f32 * 0.975) as i32;
        #[allow(clippy::cast_possible_truncation)]
        let x = |share: f32| (width as f32 * share) as i32;
        assert_eq!(hud.group_button_at((width, height), (x(0.51), y)), Some(0));
        assert_eq!(hud.group_button_at((width, height), (x(0.86), y)), Some(9));
        assert_eq!(hud.group_button_at((width, height), (x(0.51), 10)), None, "off the buttons");
        let strip = hud.icon_strip((width, height), 2).expect("the icon bar's control");
        // At 800 pixels the control is 0.003125 to 0.499375 across: its corners rounded, it
        // covers pixels 2 through 398, 397, so icons are (397 − 24) × 0.04 = 14.92 wide.
        assert!((strip.icon_width - 14.92).abs() < 0.01, "{}", strip.icon_width);
        assert_eq!(strip.index_at((3.0, y as f32)), Some(0));
    }

    /// The mouse on a button with a help string finds it, and the string draws beside it.
    fn help_shows(hud: &Hud, (width, height): (u32, u32), pixels: &mut Canvas<'_>) {
        // The mouse on a button with a help string finds it, and the string draws beside it.
        assert!(!hud.tooltips.is_empty(), "the panel's buttons have help strings");
        let first = hud.tooltips.iter().find(|h| hud.control_open(h.position));
        let place = first.expect("a control showing").layout;
        let place = place.pixels(&hud.parent_on(width, height), hud.exclusive);
        #[allow(clippy::cast_possible_truncation)]
        let mouse =
            (((place.left + place.right) / 2.0) as i32, ((place.top + place.bottom) / 2.0) as i32);
        let found = hud.tooltip_at(mouse, (width, height));
        assert!(found.is_some(), "the mouse on the button finds its help: {mouse:?}");
        let text = hud.help_string(found.unwrap()).expect("its string");
        eprintln!("help: {text:?}");
        assert!(hud.draw_help_text(text, mouse, (width, height), pixels) > 0);
        assert_eq!(hud.tooltip_at((-1, -1), (width, height)), None, "an unseen mouse finds none");
    }

    /// Over a running world, the diplomacy form lists the other players with their stances
    /// and check boxes; the frame is written to `game/diplomacy_rows.bmp` to look at.
    fn diplomacy_rows_show(
        root: &std::path::Path,
        world: &game::world::World<'_>,
        (width, height): (u32, u32),
    ) {
        let diplomacy = Hud::load(root, super::DIPLOMACY_FORM).unwrap();
        assert!(diplomacy.player_rows.len() >= 15, "rows 2 to 16: {}", diplomacy.player_rows.len());
        assert!(
            diplomacy.player_rows.values().all(|parts| parts[4..].iter().all(Option::is_some)),
            "every row has its five tribute buttons and its chat box"
        );
        assert!(
            diplomacy.stance_words.iter().all(|w| !w.is_empty()),
            "{:?}",
            diplomacy.stance_words
        );
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        diplomacy.draw(width, height, false, &mut Canvas::new(&mut pixels));
        diplomacy.draw_captions((width, height), &mut Canvas::new(&mut pixels));
        let rows = diplomacy.draw_diplomacy(
            (world, 1),
            (&std::collections::BTreeMap::new(), &crate::sim::Labels::new(), &[[255, 0, 0]; 16]),
            (0, &std::collections::BTreeMap::new()),
            (width, height),
            &mut Canvas::new(&mut pixels),
        );
        eprintln!("{rows} rows; words {:?}", diplomacy.stance_words);
        assert!(rows >= 1, "Waterloo has another player");
        assert_eq!(diplomacy.status_bitmaps.len(), 16, "the person's and fifteen rows' bitmaps");
        assert!(diplomacy.own_row.iter().all(Option::is_some), "the person's seven labels");
        let status = diplomacy.draw_diplomacy_status(
            (world, 1),
            (&crate::sim::Labels::new(), [100, 200, 300, 400, 500], &[[255, 0, 0]; 16]),
            (width, height),
            &mut Canvas::new(&mut pixels),
        );
        assert!(status > rows, "the person's bitmap and every other row's: {status}");
        save_bmp(&root.join("game/diplomacy_rows.bmp"), (width, height), &pixels);
    }

    /// With the lobby's Lock Teams set, a click on an allied box does nothing (the opening
    /// disables it by `DAT_00918e9f`, `EEUIEDSOpen` 005c3a3a) while the custom chat box beside
    /// it still answers; with the teams free both answer.
    fn locked_teams_lock_the_allied_boxes(
        root: &std::path::Path,
        world: &mut game::world::World<'_>,
        size: (u32, u32),
    ) {
        let form = Hud::load(root, super::DIPLOMACY_FORM).unwrap();
        let (number, slot) = form.rows_for(world, 1)[0];
        let click = |part: usize| {
            let layout = form.player_rows[&number][part].unwrap();
            let place = layout.pixels(&form.parent_on(size.0, size.1), form.exclusive);
            #[allow(clippy::cast_possible_truncation, reason = "pixels")]
            let (x, y) = (((place.left + place.right) / 2.0) as i32, (place.top + 2.0) as i32);
            [Event::MouseUp { button: Button::Left, x, y }]
        };
        // Waterloo's own file locks them.
        let file = world.options();
        let free = game::world_options::WorldOptions { teams_locked: 0, ..file };
        world.set_options(free);
        assert_eq!(form.diplomacy_clicked(&click(2), (world, 1), size), Some((slot, false)));
        world.set_options(game::world_options::WorldOptions { teams_locked: 1, ..free });
        assert_eq!(form.diplomacy_clicked(&click(2), (world, 1), size), None, "locked");
        let chat = form.diplomacy_clicked(&click(super::CHAT_BOX), (world, 1), size);
        assert_eq!(chat, Some((slot, true)), "the chat box still answers");
        world.set_options(file);
    }

    /// The panel's formation buttons are plain buttons in their sub-panel: with it open, a click
    /// on the Short Line button reports its control, the first of the formation range.
    fn formation_buttons_click(hud: &Hud, (width, height): (u32, u32)) {
        let start = *super::FORMATION_BUTTONS.start();
        let Some((layout, _)) = hud.clickable.iter().find(|(_, c)| *c == start) else {
            panic!("the Short Line button is clickable");
        };
        let place = layout.pixels(&hud.parent_on(width, height), hud.exclusive);
        #[allow(clippy::cast_possible_truncation)]
        let (x, y) =
            (((place.left + place.right) / 2.0) as i32, ((place.top + place.bottom) / 2.0) as i32);
        let up = [Event::MouseUp { button: Button::Left, x, y }];
        hud.open_group(super::FORMATIONS);
        assert_eq!(hud.clicked(&up, (width, height)), Some(start));
        hud.open_group(0);
    }

    /// The panel's controls: help strings show, and formation buttons take clicks.
    fn panel_controls(hud: &Hud, size: (u32, u32), pixels: &mut Canvas<'_>) {
        help_shows(hud, size, pixels);
        formation_buttons_click(hud, size);
    }

    /// The briefing screen (form 19) loads with its text area, and Waterloo's briefing is
    /// drawn into it word-wrapped; the frame is written to `game/briefing.bmp` to look at. The
    /// text itself comes from the user's scenario and is not printed.
    #[test]
    fn the_briefing_shows_the_scenario_description() {
        let Some((root, scenario)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let path = scenario.to_str().unwrap();
        let (_, _, (_, story)) = crate::sim::Sim::for_scenario(&root, Some(path)).unwrap();
        let briefing = story.pages[0].clone();
        assert!(!story.name.is_empty(), "the scenario has a name");
        let hud = Hud::load(&root, super::BRIEFING_FORM).unwrap();
        assert!(!hud.text_areas.is_empty(), "the briefing has a text area");
        let (width, height) = (800, 600);
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        hud.draw(width, height, false, &mut Canvas::new(&mut pixels));
        // The first page's title, as its button sets it: the game's word for "Briefing".
        let word = crate::message_box::string(hud.strings(), super::BRIEFING_PAGE_TITLES[0]);
        assert!(hud.strings().is_none() || !word.is_empty(), "each page titles the form");
        let title = Some((super::BRIEFING_TITLE, word.as_str()));
        hud.draw_captions_titled((width, height), &mut Canvas::new(&mut pixels), title);
        let lines = hud.draw_text_area(&briefing, (width, height), &mut Canvas::new(&mut pixels));
        eprintln!("{lines} lines of briefing");
        assert!(briefing.is_empty() || lines > 0, "the description is drawn");
        save_bmp(&root.join("game/briefing.bmp"), (width, height), &pixels);
    }

    /// The in-game form's formation buttons belong to their sub-panel: a click on one does
    /// nothing while it is closed and picks it once the sub-panel is open; the stance buttons
    /// have their sub-panel too.
    #[test]
    fn sub_panels_open_and_close() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        assert!(
            hud.pieces.iter().any(|p| p.shown == super::Shown::Group(super::STANCES)),
            "stance pieces"
        );
        assert!(
            hud.pieces.iter().any(|p| p.shown == super::Shown::Group(super::FORMATIONS)),
            "formation pieces"
        );
        let (width, height) = (800, 600);
        let parent = hud.parent_on(width, height);
        let (layout, control) = hud
            .clickable
            .iter()
            .find(|(_, c)| super::FORMATION_BUTTONS.contains(c))
            .copied()
            .unwrap();
        let r = layout.pixels(&parent, hud.exclusive);
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let at = (((r.left + r.right) / 2.0) as i32, ((r.top + r.bottom) / 2.0) as i32);
        let click = [Event::MouseUp { button: Button::Left, x: at.0, y: at.1 }];
        assert_eq!(hud.opened(), 0, "closed at first");
        assert!(
            hud.clicked(&click, (width, height))
                .is_none_or(|c| !super::FORMATION_BUTTONS.contains(&c))
        );
        hud.open_group(super::FORMATIONS);
        assert_eq!(hud.clicked(&click, (width, height)), Some(control), "open, it answers");
        hud.open_group(0);
        assert_eq!(hud.opened(), 0);
    }

    /// An open sub-panel's buttons cover the command squares under them, as the form draws its
    /// controls in order and holds them after the squares (`UIForm::DrawPolygons` 10070eeb): a
    /// square drawn under the first stance button leaves its middle as the button alone paints
    /// it.
    #[test]
    fn a_sub_panel_covers_the_squares_under_it() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let size = (800u32, 600u32);
        let parent = hud.parent_on(size.0, size.1);
        let (first, _) = hud
            .clickable
            .iter()
            .find(|(_, c)| hud.control_groups.get(c) == Some(&super::STANCES))
            .copied()
            .expect("a stance button");
        let r = first.pixels(&parent, hud.exclusive);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "pixels")]
        let middle = (((r.left + r.right) / 2.0) as u32, ((r.top + r.bottom) / 2.0) as u32);
        let under = |l: &view::layout::Layout| {
            let p = l.pixels(&parent, hud.exclusive);
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let (x, y) = (middle.0 as f32 + 0.5, middle.1 as f32 + 0.5);
            x >= p.left && x < p.right && y >= p.top && y < p.bottom
        };
        let slot = hud.grid.iter().find(|(_, l)| under(l)).map(|(s, _)| *s).expect("a square");
        let square = || super::GridButton {
            slot,
            icon: None,
            dithered: false,
            count: 0,
            action: true,
            control: None,
        };
        let at = (middle.1 * size.0 + middle.0) as usize;
        hud.open_group(super::STANCES);
        let mut alone = vec![0u32; (size.0 * size.1) as usize];
        hud.draw_sub_panel(size, &mut Canvas::new(&mut alone));
        let mut both = vec![0u32; (size.0 * size.1) as usize];
        hud.draw_grid(&[square()], size, &mut Canvas::new(&mut both));
        assert_ne!(alone[at], 0, "the button paints its middle");
        assert_eq!(both[at], alone[at], "the button over the square");
        hud.open_group(0);
        let mut closed = vec![0u32; (size.0 * size.1) as usize];
        hud.draw_grid(&[square()], size, &mut Canvas::new(&mut closed));
        assert_ne!(closed[at], alone[at], "closed, the square shows");
    }

    /// "SRM Cancel UI Mode" (3226) is in the in-game form but hidden, clicks and all, until an
    /// interface mode is under way (`EEUIFMGMainGroup::Update` 00651709); then a click on it
    /// answers, and it is the interface's (`Hud::covers`), not the world's.
    #[test]
    fn the_cancel_button_shows_with_a_mode() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let size = (800, 600);
        let Some((layout, _)) = hud.clickable.iter().find(|(_, c)| *c == super::CANCEL_MODE) else {
            panic!("the cancel button is a control of the form");
        };
        let r = layout.pixels(&hud.parent_on(size.0, size.1), hud.exclusive);
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let at = (((r.left + r.right) / 2.0) as i32, ((r.top + r.bottom) / 2.0) as i32);
        let click = [Event::MouseUp { button: Button::Left, x: at.0, y: at.1 }];
        assert!(hud.hidden(super::CANCEL_MODE), "hidden with no mode");
        assert_ne!(hud.clicked(&click, size), Some(super::CANCEL_MODE), "no click while hidden");
        hud.moded.set(true);
        assert!(!hud.hidden(super::CANCEL_MODE), "shown with a mode");
        assert_eq!(hud.clicked(&click, size), Some(super::CANCEL_MODE), "and it answers");
        assert!(hud.covers(size, at), "over the world");
        hud.moded.set(false);
    }

    /// The button held over a control that hides (Cancel, as its mode ends) stays pressed, unseen,
    /// until the release, which then does nothing (`UIForm::UpdateMouse` 10072a0c hands the mouse
    /// to the control that captured it, shown or not). It panicked (2026-12-22).
    #[test]
    fn a_control_may_hide_while_it_is_pressed() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let size = (800, 600);
        let found = hud.clickable.iter().find(|(_, c)| *c == super::CANCEL_MODE);
        let (layout, _) = found.expect("the cancel button is a control of the form");
        let r = layout.pixels(&hud.parent_on(size.0, size.1), hud.exclusive);
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let (x, y) = (((r.left + r.right) / 2.0) as i32, ((r.top + r.bottom) / 2.0) as i32);
        hud.moded.set(true);
        hud.track_press(&[Event::MouseDown { button: Button::Left, x, y }], size);
        assert_eq!(hud.pressed_control(), Some(super::CANCEL_MODE), "pressed");
        hud.moded.set(false);
        hud.track_press(&[], size);
        hud.track_press(&[Event::MouseMoved { x: x + 1, y }], size);
        let up = [Event::MouseUp { button: Button::Left, x, y }];
        hud.track_press(&up, size);
        assert_eq!(hud.pressed_control(), None, "the release ends the press");
        assert_ne!(hud.clicked(&up, size), Some(super::CANCEL_MODE), "and does nothing");
    }

    /// The three timed-rally buttons (829 to 831) are hidden, clicks and all, until the airport's
    /// timer of their kind runs; then each shows its time and answers a click.
    #[test]
    fn the_timed_rally_buttons_show_while_a_timer_runs() {
        assert_eq!(super::rally_time(125_900), "2: 5");
        assert_eq!(super::rally_time(60_000), "1: 0");
        assert_eq!(super::rally_time(0u32.wrapping_sub(1000)), "71582:46", "run on below 0");
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let size = (800, 600);
        let mut frame = vec![0u32; 800 * 600];
        let mut times = |hud: &Hud| hud.draw_rally_times(size, &mut Canvas::new(&mut frame));
        let [_, bomber, _] = super::RALLY_TIMES;
        let (layout, _) = hud.clickable.iter().find(|(_, c)| *c == bomber).expect("a control");
        let r = layout.pixels(&hud.parent_on(size.0, size.1), hud.exclusive);
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let at = (((r.left + r.right) / 2.0) as i32, ((r.top + r.bottom) / 2.0) as i32);
        let click = [Event::MouseUp { button: Button::Left, x: at.0, y: at.1 }];
        assert!(super::RALLY_TIMES.iter().all(|c| hud.hidden(*c)), "none runs");
        assert_ne!(hud.clicked(&click, size), Some(bomber), "no click while hidden");
        assert_eq!(times(&hud), 0, "no time");
        hud.rally_left.set([0, 90_000, 0]);
        assert_eq!(hud.clicked(&click, size), Some(bomber), "the bombers' answers");
        assert!(hud.covers(size, at), "over the world");
        assert_eq!(times(&hud), 1, "its time alone");
        assert!(frame.iter().any(|p| *p != 0), "drawn");
    }

    /// The command squares and the sub-panels' buttons lie over the scene with no background of
    /// their own, so a press on one once counted as the world's: with citizens selected, a click
    /// on a build square deselected them instead of starting the building (seen in play,
    /// 2026-11-26). A square holding a button, and an open sub-panel's button, are on the
    /// interface (`Hud::covers`) at its first, last and middle pixel, at every frame size the
    /// seam checks use, so a press there is the panel's and starts no drag on the world
    /// (`main::drag_release`); with no buttons shown and the sub-panels closed, the bare squares'
    /// middles are the world's.
    #[test]
    fn every_panel_button_is_on_the_interface() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        assert_eq!(hud.grid.len(), 96, "the 96 squares");
        let points = |r: Rectangle| {
            #[allow(clippy::cast_possible_truncation, reason = "pixels")]
            let points = [
                (r.left.ceil() as i32, r.top.ceil() as i32),
                ((r.right - 1.0).floor() as i32, (r.bottom - 1.0).floor() as i32),
                (((r.left + r.right) / 2.0) as i32, ((r.top + r.bottom) / 2.0) as i32),
            ];
            points
        };
        for size in SEAM_SIZES {
            let parent = hud.parent_on(size.0, size.1);
            hud.show_squares(0);
            hud.open_group(0);
            let bare = hud
                .grid
                .iter()
                .filter(|(_, l)| !hud.covers(size, points(l.pixels(&parent, hud.exclusive))[2]));
            assert!(bare.count() > 48, "the squares lie over the scene at {size:?}");
            hud.show_squares((1u128 << 96) - 1);
            for (_, layout) in &hud.grid {
                for at in points(layout.pixels(&parent, hud.exclusive)) {
                    assert!(hud.covers(size, at), "square {at:?} at {size:?} is the panel's");
                }
            }
            hud.show_squares(0);
            for group in [super::STANCES, super::FORMATIONS] {
                hud.open_group(group);
                let buttons =
                    hud.clickable.iter().filter(|(_, c)| hud.control_groups.get(c) == Some(&group));
                assert!(buttons.clone().count() >= 4, "the sub-panel's buttons");
                for (layout, _) in buttons {
                    for at in points(layout.pixels(&parent, hud.exclusive)) {
                        assert!(hud.covers(size, at), "button {at:?} at {size:?} is the panel's");
                    }
                }
            }
            hud.open_group(0);
        }
    }

    /// The sub-panels follow the panel's unit as the main group's update does (`00651709`):
    /// opened under a unit, they stay while it stays, close when another becomes the panel's
    /// unit or none does, and a unit appearing where there was none closes nothing.
    #[test]
    fn sub_panels_close_when_the_panel_unit_changes() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        assert!(!hud.follow_panel_unit(Some(7)), "nothing to close at first");
        hud.open_group(super::STANCES);
        assert!(!hud.follow_panel_unit(Some(7)), "the same unit keeps it");
        assert_eq!(hud.opened(), super::STANCES);
        assert!(hud.follow_panel_unit(Some(8)), "another unit");
        assert_eq!(hud.opened(), 0, "closed");
        hud.open_group(super::FORMATIONS);
        assert!(hud.follow_panel_unit(None), "the selection emptied or the unit died");
        assert_eq!(hud.opened(), 0, "closed");
        hud.open_group(super::STANCES);
        assert!(!hud.follow_panel_unit(Some(9)), "from none to a unit");
        assert_eq!(hud.opened(), super::STANCES, "kept");
        hud.open_group(0);
    }

    /// The command panel for Waterloo's units: the in-game form has its 96 squares; every unit
    /// with buttons gets them on the grid, each with its icon; a unit with buttons has its grid
    /// drawn to `game/panel.bmp` to look at.
    #[test]
    fn the_command_panel_fills_for_a_unit() {
        let Some((root, scenario)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let path = scenario.to_str().unwrap();
        let (sim, _, _) = crate::sim::Sim::for_scenario(&root, Some(path)).unwrap();
        let mut sim = sim.unwrap();
        let world = sim.world().unwrap();
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        assert_eq!(hud.grid.len(), 96, "the 16 x 6 squares");
        assert_eq!(hud.upgrade_buttons.len(), 9, "nine upgrade buttons");
        assert_eq!(hud.upgrade_texts.len(), 9, "a text beside each");
        let buttons = crate::panel::Buttons::load(&root).unwrap();
        let mut shown = None;
        for unit in world.units().iter().filter(|u| u.alive) {
            let entries = crate::panel::entries(&world, unit.owner, unit.id, &buttons);
            assert!(entries.iter().all(|e| e.slot < 96), "on the grid");
            let icons = entries.iter().filter(|e| buttons.icon(e.button).is_some());
            assert_eq!(icons.count(), entries.len(), "every button has its icon");
            let stop = crate::panel::What::Command(crate::panel::STOP);
            assert!(
                entries.iter().filter(|e| e.what == stop).all(|e| e.key == Some('p')),
                "Stop is P"
            );
            if shown.is_none() && !entries.is_empty() {
                shown = Some((unit.class, entries));
            }
        }
        let Some((class, entries)) = shown else {
            eprintln!("no unit with buttons");
            return;
        };
        eprintln!("class {class}: {} buttons", entries.len());
        let (width, height) = (800, 600);
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        hud.draw(width, height, true, &mut Canvas::new(&mut pixels));
        let squares: Vec<super::GridButton<'_>> = entries
            .iter()
            .map(|e| super::GridButton {
                slot: e.slot,
                icon: buttons.icon(e.button),
                dithered: e.dithered,
                count: 0,
                action: matches!(e.what, crate::panel::What::Command(_)),
                control: None,
            })
            .collect();
        assert_eq!(
            hud.draw_grid(&squares, (width, height), &mut Canvas::new(&mut pixels)) as usize,
            entries.len()
        );
        save_bmp(&root.join("game/panel.bmp"), (width, height), &pixels);
    }

    /// The queued levels an upgrade button writes (`FUN_00556bb4` through
    /// `EEUIFMainGroup::UpdateButtonQueueCounts` 00656cf2): a Waterloo unit's player, given rich
    /// stockpiles, buys three levels of a stat its class offers; the first is the head, in
    /// progress, so the button counts the two behind it, and the other stats count none.
    #[test]
    fn upgrade_buttons_count_the_levels_behind_the_head() {
        let Some((root, scenario)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let path = scenario.to_str().unwrap();
        let (sim, _, _) = crate::sim::Sim::for_scenario(&root, Some(path)).unwrap();
        let mut sim = sim.unwrap();
        let mut world = sim.world().unwrap();
        for player in 1..game::world::PLAYER_COUNT_MAX {
            let player = u8::try_from(player).unwrap();
            world.set_stockpile(player, [999_999; game::world::STOCKPILE_SLOTS]);
        }
        let found = world.units().iter().filter(|u| u.alive && u.owner > 0).find_map(|u| {
            let buttons = crate::panel::upgrade_buttons(&world, u.owner, u.id);
            let stat = buttons.iter().find(|b| !b.dimmed).map(|b| b.stat)?;
            Some((*u, stat))
        });
        let Some((unit, stat)) = found else {
            eprintln!("no unit with an upgrade to buy");
            return;
        };
        for sequence in 1..=3 {
            let action = game::command::Action::Improve { unit: unit.id, stat };
            let tick = world.tick();
            let command = game::command::Command { tick, player: unit.owner, sequence, action };
            world.submit(command).unwrap();
        }
        world.step();
        let kind = world.kind(unit.owner, unit.class);
        let mine = &kind.upgrade_queue[..usize::from(kind.upgrade_queued)];
        let bought = u32::try_from(mine.iter().filter(|s| **s == stat).count()).unwrap();
        assert!(bought >= 2, "at least two levels queued");
        let shown = crate::panel::upgrade_buttons(&world, unit.owner, unit.id);
        let button = shown.iter().find(|b| b.stat == stat).unwrap();
        let head = u32::from(mine[0] == stat);
        assert_eq!(button.queued, bought - head, "the head is not counted");
        assert!(shown.iter().filter(|b| b.stat != stat).all(|b| b.queued == 0), "others none");
        let other = unit.owner % 2 + 1;
        assert_eq!(crate::panel::queued_levels(&world, other, unit.class, stat), 0, "per player");
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let (width, height) = (800, 600);
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        hud.draw(width, height, true, &mut Canvas::new(&mut pixels));
        let upgrades = hud.draw_upgrades(&shown, (width, height), &mut Canvas::new(&mut pixels));
        assert_eq!(upgrades as usize, shown.len(), "every button drawn");
        let file = root.join("game/compare/port-upgrade-queued.bmp");
        save_bmp(&file, (width, height), &pixels);
    }

    /// A Waterloo upgrade takes its time, as the original's does (`notes/economy.md` 6.2): a
    /// unit's player, given rich stockpiles, buys one level of the first stat its class
    /// offers; the price is paid at once, but the stat and the button's bonus stay as they were
    /// until the level's time from `dbworld` (row 57 + stat, the first level's) has run out:
    /// started by the upkeep in the tick of the purchase, counted from the next, so it lands on
    /// tick `time / step + 1`, the step Waterloo's own speed gives (1.5: 75 ms). Half way the portrait shows the level's bar (`FUN_0064297d`),
    /// which tints its pixels against the portrait before the purchase; saved to
    /// `game/compare/port-upgrade-half.bmp`.
    #[test]
    fn a_waterloo_upgrade_takes_its_time() {
        let Some((root, scenario)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let path = scenario.to_str().unwrap();
        let (sim, _, _) = crate::sim::Sim::for_scenario(&root, Some(path)).unwrap();
        let mut sim = sim.unwrap();
        let mut world = sim.world().unwrap();
        for player in 1..game::world::PLAYER_COUNT_MAX {
            let player = u8::try_from(player).unwrap();
            world.set_stockpile(player, [999_999; game::world::STOCKPILE_SLOTS]);
        }
        let found = world.units().iter().filter(|u| u.alive && u.owner > 0).find_map(|u| {
            let buttons = crate::panel::upgrade_buttons(&world, u.owner, u.id);
            let stat = buttons.iter().find(|b| !b.dimmed).map(|b| b.stat)?;
            Some((*u, stat))
        });
        let Some((unit, stat)) = found else {
            eprintln!("no unit with an upgrade to buy");
            return;
        };
        let text = |world: &game::world::World<'_>| {
            let buttons = crate::panel::upgrade_buttons(world, unit.owner, unit.id);
            buttons.iter().find(|b| b.stat == stat).map(|b| b.text.clone()).unwrap()
        };
        let (before, shown) = (*world.kind(unit.owner, unit.class), text(&world));
        let times = game::upgrades::load_times(
            &std::fs::read(root.join("game/data/db/dbworld.dat")).unwrap(),
        )
        .unwrap();
        let time = times[usize::from(stat)].0;
        assert!(time >= 1000, "a level takes seconds, not a tick");
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let buttons = crate::panel::Buttons::load(&root).unwrap();
        let picture = |world: &game::world::World<'_>, unit: u32| {
            let (width, height) = (800, 600);
            let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
            let shown = ("", Some(&buttons), world.unit(unit).unwrap().owner, None);
            hud.draw_unit_info(
                world,
                &[unit],
                shown,
                (width, height),
                &mut Canvas::new(&mut pixels),
            );
            pixels
        };
        let before_picture = picture(&world, unit.id);
        let action = game::command::Action::Improve { unit: unit.id, stat };
        let command = game::command::Command { tick: 0, player: unit.owner, sequence: 1, action };
        world.submit(command).unwrap();
        world.step();
        let paid = world.player(unit.owner).unwrap().stockpile;
        assert_ne!(paid, [999_999; game::world::STOCKPILE_SLOTS], "paid at once");
        let step = u32::try_from(world.time_step().milliseconds_rounded).unwrap();
        assert_eq!(step, 75, "the file's speed");
        let lands = time.div_ceil(step) + 1;
        while world.tick() < lands / 2 {
            world.step();
        }
        let (_, total, left) = world.upgrade_progress(unit.owner, unit.class).expect("under way");
        assert_eq!(total, time, "the level's whole time");
        assert!(left > 0 && left < total, "counting down");
        let half = picture(&world, unit.id);
        save_bmp(&root.join("game/compare/port-upgrade-half.bmp"), (800, 600), &half);
        let place = hud.art.portrait.unwrap().pixels(&hud.parent_on(800, 600), hud.exclusive);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "pixels")]
        let inside = |pixels: &[u32]| -> Vec<u32> {
            let (x0, y0, x1, y1) =
                (place.left as u32, place.top as u32, place.right as u32, place.bottom as u32);
            (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| (y * 800 + x) as usize))
                .map(|at| pixels[at])
                .collect()
        };
        assert_ne!(inside(&half), inside(&before_picture), "the bar tints the portrait");
        while world.tick() < lands - 1 {
            world.step();
        }
        let waiting = world.kind(unit.owner, unit.class);
        assert_eq!(waiting.bought, before.bought, "no level before its time");
        assert_eq!(text(&world), shown, "the button's bonus unchanged");
        world.step();
        let landed = world.kind(unit.owner, unit.class);
        assert_eq!(landed.bought[usize::from(stat)], before.bought[usize::from(stat)] + 1);
        assert_ne!(text(&world), shown, "the bonus shows once the level lands");
        let points = world.points_bought(unit.owner, unit.class);
        assert!((1..=2).contains(&points), "the level's weight");
        let landed = picture(&world, unit.id);
        save_bmp(&root.join("game/compare/port-upgrade-points.bmp"), (800, 600), &landed);
        assert_ne!(inside(&landed), inside(&before_picture), "the points on the portrait");
    }

    /// The panel's built help strings on Waterloo (`crate::help_text`): an upgrade button's
    /// names its stat, the next level's gain and a price in named resources, and the price
    /// rises with a level queued (the level `L` multiplies it); a trained unit's square names
    /// the unit, its price and its hot key last. The string over the first upgrade button is
    /// drawn where the mouse rests and saved to `game/compare/port-help-upgrade.bmp`.
    #[test]
    fn help_strings_name_the_stat_and_the_price() {
        let Some((root, scenario)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let path = scenario.to_str().unwrap();
        let (sim, _, _) = crate::sim::Sim::for_scenario(&root, Some(path)).unwrap();
        let mut sim = sim.unwrap();
        let mut world = sim.world().unwrap();
        for player in 1..game::world::PLAYER_COUNT_MAX {
            world.set_stockpile(u8::try_from(player).unwrap(), [999_999; 7]);
        }
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let dll = hud.strings();
        let found = world.units().iter().filter(|u| u.alive && u.owner > 0).find_map(|u| {
            let buttons = crate::panel::upgrade_buttons(&world, u.owner, u.id);
            Some((*u, buttons.iter().find(|b| !b.dimmed)?.stat))
        });
        let (unit, stat) = found.expect("Waterloo allows improvements");
        let before = crate::help_text::upgrade(&world, (unit.owner, unit.id), stat, dll);
        eprintln!("upgrade help: {before:?}");
        // A game whose options forbid unit improvements says so and dims every button.
        let allowed = world.options();
        world.set_options(game::world_options::WorldOptions { unit_improvements: 0, ..allowed });
        let refused = crate::help_text::upgrade(&world, (unit.owner, unit.id), stat, dll);
        assert_eq!(refused, "Unit Improvements Not Allowed");
        let buttons = crate::panel::upgrade_buttons(&world, unit.owner, unit.id);
        assert!(!buttons.is_empty() && buttons.iter().all(|b| b.dimmed), "every button dimmed");
        world.set_options(allowed);
        assert!(before.contains(" + ") && before.contains(": "), "a gain and a price");
        let action = game::command::Action::Improve { unit: unit.id, stat };
        let command =
            game::command::Command { tick: world.tick(), player: unit.owner, sequence: 1, action };
        world.submit(command).unwrap();
        world.step();
        let after = crate::help_text::upgrade(&world, (unit.owner, unit.id), stat, dll);
        eprintln!("after a level: {after:?}");
        assert_ne!(before, after, "the next level costs more");
        let buttons = crate::panel::Buttons::load(&root).unwrap();
        let (techs, names) = hud.help_names();
        // The level bought heads the class's queue: the portrait offers to cancel it.
        let at = (&*world, unit.owner, unit.id);
        let cancel = crate::help_text::portrait(at, false, (dll, techs, names));
        eprintln!("portrait help: {cancel:?}");
        assert!(world.upgrade_progress(unit.owner, unit.class).is_some(), "a level in the queue");
        assert!(!cancel.is_empty() && !cancel.contains("%s"), "the stat named in the text");
        let squares = world.units().iter().filter(|u| u.alive && u.owner > 0).find_map(|u| {
            let entries = crate::panel::entries(&world, u.owner, u.id, &buttons);
            let trains = entries.into_iter().find(|e| {
                let crate::panel::What::Tech(t) = e.what else { return false };
                world.techs()[t].object > 0 && e.key.is_some()
            })?;
            Some((*u, trains))
        });
        if let Some((building, entry)) = squares {
            let at = (&*world, building.owner, building.id);
            let text = crate::help_text::square(
                at,
                &entry,
                (dll, techs, names),
                &crate::help_text::GivenNames::new(),
            );
            eprintln!("square help: {text:?}");
            assert!(text.contains(": ") && text.ends_with(')'), "a name, a price, the key last");
            // A trigger's name for the person's class stands in place of the class's own, and
            // another player's name for it does not.
            let crate::panel::What::Tech(t) = entry.what else { unreachable!("a tech") };
            let class = u16::try_from(world.techs()[t].object).unwrap();
            let named = |owner| {
                std::collections::BTreeMap::from([((owner, class), "Old Guard".to_owned())])
            };
            let names = (dll, techs, names);
            let own = crate::help_text::square(at, &entry, names, &named(building.owner));
            assert!(own.starts_with("Old Guard: "), "{own}");
            assert!(own.ends_with(text.split_once(": ").unwrap().1), "the rest as it was");
            let other = crate::help_text::square(at, &entry, names, &named(building.owner + 1));
            assert_eq!(other, text, "another player's name");
        }
        let (width, height) = (800, 600);
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        hud.draw(width, height, true, &mut Canvas::new(&mut pixels));
        let shown = crate::panel::upgrade_buttons(&world, unit.owner, unit.id);
        hud.draw_upgrades(&shown, (width, height), &mut Canvas::new(&mut pixels));
        let place = hud.upgrade_buttons[0].1.pixels(&hud.parent_on(width, height), hud.exclusive);
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let mouse = (place.left as i32 + 2, place.top as i32 + 2);
        assert_eq!(hud.panel_at(mouse, (width, height)), super::PanelSpot::Upgrade(0), "found");
        let written =
            hud.draw_help_text(&after, mouse, (width, height), &mut Canvas::new(&mut pixels));
        assert!(written > 0, "the string is drawn");
        save_bmp(&root.join("game/compare/port-help-upgrade.bmp"), (width, height), &pixels);
    }

    /// The game clock's box, as `original-waterloo-overview.png` shows it at 1280 × 720: black,
    /// centred on the label's middle but for the 6 pixels a label that fits its text has at its
    /// right, one font's height, the title bar bare around it. The notice ends 2 pixels past
    /// its label, over its own faint backing.
    #[test]
    fn the_clock_and_the_notice_fit_their_text() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let size = (1280u32, 720u32);
        let mut pixels = vec![SEE_THROUGH; (size.0 * size.1) as usize];
        assert!(hud.draw_clock("1.50 00:11:05", size, &mut Canvas::new(&mut pixels)));
        let across: Vec<u32> =
            (0..size.0).filter(|x| pixels[(9 * size.0 + x) as usize] != SEE_THROUGH).collect();
        let (left, right) = (across[0], across[across.len() - 1] + 1);
        assert!((left + right).abs_diff(2 * 1045) <= 3, "centred: {left} to {right}");
        assert!((60..110).contains(&(right - left)), "the text's width: {left} to {right}");
        let down = (0..40).filter(|y| pixels[(y * size.0 + left + 5) as usize] != SEE_THROUGH);
        let rows: Vec<u32> = down.collect();
        assert!(rows.len() < 19 && rows[0] >= 1, "shorter than the label: {rows:?}");
        let notice = hud.paused.as_ref().expect("the win/lose label");
        let place = notice.layout.pixels(&hud.parent_on(size.0, size.1), hud.exclusive);
        let placing = notice.placing.expect("a text label");
        let end = placing.left(place, 100.0) + 100.0;
        assert!((end - place.right - 2.0).abs() < 0.01, "{end} past {}", place.right);
        assert_eq!(hud.coded_backs[&super::NOTICE_LABEL].opacity, 0.3, "a faint backing");
        assert_eq!(hud.help_delay(), 1, "the in-game form's tips show at once");
    }

    /// The chat log draws in the main game form's six chat lines: a game message in white, a
    /// player's line under the name in the player's colour, a long line wrapped onto the next;
    /// the lines stop drawing when their time runs out. Saved to `game/compare/port-chat-log.bmp`.
    #[test]
    fn the_chat_log_draws_in_its_lines() {
        use crate::chat_log::{Log, Speaker};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        assert_eq!(hud.art.chat_lines.len(), crate::chat_log::SLOTS, "six chat lines");
        let mut log = Log::new();
        log.post(Speaker::Game, "Napoleon has entered the battlefield.", 0, 19_500);
        let long = "(All) ".to_owned() + &"hold the ridge at all costs ".repeat(8);
        log.post(Speaker::Player(2), long.trim_end(), 100, 6500);
        let (width, height) = (1024, 768);
        let speaker = |who: Speaker| match who {
            Speaker::Player(_) => ("Wellington".to_owned(), 0x00ff_2020),
            _ => (String::new(), 0x00ff_ffff),
        };
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        let size = (width, height);
        let drawn =
            hud.draw_chat_log(&log, (200, 0.0), &speaker, size, &mut Canvas::new(&mut pixels));
        if std::path::Path::new(super::SYSTEM_FONT).exists() {
            assert!(drawn >= 3, "a message and a wrapped line: {drawn}");
        }
        save_bmp(&root.join("game/compare/port-chat-log.bmp"), size, &pixels);
        let mut later = vec![0u32; (width * height) as usize];
        let gone =
            hud.draw_chat_log(&log, (7000, 0.0), &speaker, size, &mut Canvas::new(&mut later));
        assert_eq!(gone, drawn.min(1), "the player's lines went after 6.5 s; the message stays");
    }

    /// The briefing's Map page opens its group of backgrounds, and leaving it closes it: the
    /// button ended the game.
    #[test]
    fn the_map_page_of_a_briefing_opens() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let form = Hud::load(&root, super::BRIEFING_FORM).unwrap();
        form.open_group(super::BRIEFING_MAP_GROUP);
        assert_eq!(form.opened(), super::BRIEFING_MAP_GROUP);
        form.open_group(0);
        assert_eq!(form.opened(), 0);
    }

    /// A control's pieces have no negative sides in a window dragged small: a status bar 3
    /// pixels high has no room for its line or texts, and a label whose far edge comes before its
    /// near one is empty.
    #[test]
    fn a_small_windows_pieces_are_empty() {
        for (right, bottom) in [(13.0, 23.0), (10.0, 20.0), (130.0, 21.0), (12.0, 60.0)] {
            let place = Rectangle { left: 10.0, top: 20.0, right, bottom };
            let pieces = super::bar_pieces(Hud::written(place), 1.0);
            for piece in [pieces.picture, pieces.bar, pieces.bonus, pieces.value] {
                let covered = Hud::covered(piece);
                assert!(covered.right > covered.left && covered.bottom > covered.top);
            }
        }
        let folded = Rectangle { left: 10.0, top: 20.0, right: 4.0, bottom: 2.0 };
        let empty = Rectangle { left: 10.0, top: 20.0, right: 10.0, bottom: 20.0 };
        assert_eq!(Hud::written(folded), empty);
    }

    /// A status bar's pieces as its constructor places them (006526e7): in a 120 × 40 control
    /// with a one-pixel border the picture is 37.875 square at (1, 1), the bar 3.2 high from
    /// x 37.875 to 3 short of the right, the bonus over it and the value under it.
    #[test]
    fn a_status_bar_places_its_pieces() {
        let place = Rectangle { left: 10.0, top: 20.0, right: 130.0, bottom: 60.0 };
        let pieces = super::bar_pieces(place, 1.0);
        let side = 40.0 - 2.125;
        assert_eq!(pieces.picture.left, 11.0);
        assert_eq!(pieces.picture.top, 21.0);
        assert!((pieces.picture.right - (11.0 + side)).abs() < 1.0e-4);
        assert!((pieces.bar.left - (10.0 + side)).abs() < 1.0e-4);
        assert_eq!(pieces.bar.right, 127.0);
        assert!((pieces.bar.top - (20.0 + 18.4)).abs() < 1.0e-4);
        assert!((pieces.bar.bottom - (60.0 - 18.4)).abs() < 1.0e-4);
        assert_eq!((pieces.bonus.top, pieces.bonus.bottom), (23.0, pieces.bar.top));
        assert_eq!((pieces.value.top, pieces.value.bottom), (pieces.bar.bottom + 2.0, 59.0));
        // A control narrower than it is tall takes its width for the picture.
        let narrow = super::bar_pieces(Rectangle { right: 30.0, ..place }, 1.0);
        assert!((narrow.picture.right - narrow.picture.left - (20.0 - 2.125)).abs() < 1.0e-4);
    }

    /// The middle status bar over Waterloo: a player's building with garrison room shows the
    /// garrison bar (`EEUIFMGStatusBox_cpp_006549c1`) in "SRMSB: Middle Status", which changes
    /// the control's pixels against a unit with no middle bar. Saved to
    /// `game/compare/port-middle-status-{garrison,none}.bmp`.
    #[test]
    fn the_middle_status_bar_shows_a_garrison() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let pick = |want: Option<crate::panel::Gauge>| {
            world.units().iter().filter(|u| u.alive && u.owner > 0).find(|u| {
                crate::panel::status_bars(&world, u.owner, u.id)[1].map(|b| b.gauge) == want
            })
        };
        let garrison = pick(Some(crate::panel::Gauge::Garrison)).expect("a town");
        let soldier = pick(None).expect("a soldier");
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let (width, height) = (1024, 768);
        let parent = hud.parent_on(width, height);
        let middle = hud.art.status[4].as_ref().expect("the middle bar's control");
        let place = middle.layout.pixels(&parent, hud.exclusive);
        let mut frames = Vec::new();
        for (unit, name) in [(garrison, "garrison"), (soldier, "none")] {
            let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
            hud.draw(width, height, true, &mut Canvas::new(&mut pixels));
            let shown = ("", None, unit.owner, None);
            let size = (width, height);
            hud.draw_unit_info(&world, &[unit.id], shown, size, &mut Canvas::new(&mut pixels));
            save_bmp(
                &root.join(format!("game/compare/port-middle-status-{name}.bmp")),
                size,
                &pixels,
            );
            frames.push(pixels);
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "pixels")]
        let (x0, y0, x1, y1) =
            (place.left as u32, place.top as u32, place.right as u32, place.bottom as u32);
        let differ = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| (y * width + x) as usize))
            .filter(|i| frames[0][*i] != frames[1][*i])
            .count();
        assert!(differ > 100, "the garrison bar shows: {differ} pixels");
    }

    /// An upgrade button fires on a press and a release over it, by either button, and is held
    /// down while the mouse is on it (006402ba, 0064097a); a release elsewhere does nothing.
    #[test]
    fn an_upgrade_button_presses_as_a_button() {
        use platform::{Button, Event};
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(hud) = Hud::load(&root, IN_GAME_FORM) else {
            eprintln!("no game data; skipping");
            return;
        };
        let size = (1024, 768);
        let r = hud.upgrade_buttons[1].1.pixels(&hud.parent_on(size.0, size.1), hud.exclusive);
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let (x, y) = (((r.left + r.right) * 0.5) as i32, ((r.top + r.bottom) * 0.5) as i32);
        let down = |button| Event::MouseDown { button, x, y };
        let up = |button| Event::MouseUp { button, x, y };
        assert_eq!(hud.upgrade_clicked(&[up(Button::Left)], size), None, "no press");
        assert_eq!(hud.upgrade_clicked(&[down(Button::Left)], size), None);
        assert_eq!(hud.art.upgrade_press.get(), Some((1, true)), "sunk");
        hud.upgrade_clicked(&[Event::MouseMoved { x: 0, y: 0 }], size);
        assert_eq!(hud.art.upgrade_press.get(), Some((1, false)), "raised off it");
        assert_eq!(hud.upgrade_clicked(&[up(Button::Left)], size), Some((1, true)));
        let right = [down(Button::Right), up(Button::Right)];
        assert_eq!(hud.upgrade_clicked(&right, size), Some((1, false)), "the right button too");
    }

    /// The summary opens on the victory picture for a game won and on the defeat picture for any
    /// other (005d342a): one of the two full pictures, never both.
    #[test]
    fn the_summary_shows_the_games_result() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(hud) = Hud::load(&root, crate::summary::SUMMARY_FORM) else {
            eprintln!("no game data; skipping");
            return;
        };
        let results = hud.pieces.iter().filter(|p| matches!(p.shown, super::Shown::Result(_)));
        assert_eq!(results.count(), 2 * 12, "both pictures, four tiles by three");
        let mut frames = [vec![0u32; 800 * 600], vec![0u32; 800 * 600]];
        for (won, frame) in frames.iter_mut().enumerate() {
            hud.won.set(won == 1);
            hud.draw(800, 600, false, &mut Canvas::new(frame));
        }
        let differ = frames[0].iter().zip(&frames[1]).filter(|(a, b)| a != b).count();
        assert!(differ > 10_000, "different pictures: {differ} pixels");
    }

    /// A command square fires as a button does: a press and a release on it (left or right);
    /// a release on another square, or a press that left the square, does nothing; while the
    /// press is held over the square it shows pressed, and the squares' pressed bitmaps are the
    /// records' (`act_borderdown`; `MGBevels` mirrored both ways). Each square draws differently
    /// held than at rest. Skips without the user's data.
    #[test]
    fn a_command_square_presses_as_a_button() {
        use platform::{Button, Event};
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(hud) = Hud::load(&root, IN_GAME_FORM) else {
            eprintln!("no game data; skipping");
            return;
        };
        let size = (1024, 768);
        let parent = hud.parent_on(size.0, size.1);
        let middle = |slot: u8| {
            let (_, layout) = hud.grid.iter().find(|(s, _)| *s == slot).unwrap();
            let r = layout.pixels(&parent, hud.exclusive);
            #[allow(clippy::cast_possible_truncation, reason = "pixels")]
            (((r.left + r.right) * 0.5) as i32, ((r.top + r.bottom) * 0.5) as i32)
        };
        let ((x, y), (ox, oy)) = (middle(0), middle(1));
        let left = Button::Left;
        let down = [Event::MouseDown { button: left, x, y }];
        let p_on_0 = |c: char| if c == 'p' { vec![0u8] } else { Vec::new() };
        let go = |events: &[Event]| hud.grid_presses(events, size, &p_on_0);
        assert!(go(&down).is_empty(), "a press alone does nothing");
        assert!(hud.square_down(0), "held");
        assert!(go(&[Event::MouseMoved { x: ox, y: oy }]).is_empty());
        assert!(!hud.square_down(0), "off the square it shows at rest");
        assert!(go(&[Event::MouseUp { button: left, x: ox, y: oy }]).is_empty());
        let up = [Event::MouseUp { button: left, x, y }];
        assert!(go(&up).is_empty(), "no press held any more");
        // The square's key goes down with it and presses it coming up, once.
        let find = |up: bool| {
            let made = |k| if up { Event::KeyUp(k) } else { Event::KeyDown(k) };
            let is_p = |e: &Event| crate::hotkeys::letter_key(e).is_some_and(|(c, _)| c == 'p');
            (0..=platform::Key::MAX).map(made).find(is_p).expect("the P key")
        };
        let (key_down, key_up) = ([find(false)], [find(true)]);
        assert!(go(&key_down).is_empty(), "nothing until it comes up");
        assert!(hud.square_down(0), "and shown down");
        assert_eq!(go(&key_up), [(0, true)]);
        assert!(go(&key_up).is_empty(), "a key that went down elsewhere");
        // The mouse and the key on one square: the key's release puts it up, and the mouse's
        // presses it whatever its state (`UIButton::MouseLButtonUp`).
        assert!(go(&down).is_empty() && go(&key_down).is_empty());
        assert_eq!(go(&key_up), [(0, true)]);
        assert_eq!(go(&up), [(0, true)]);
        // The mouse lets go first: the square is up, and the key's release does nothing.
        assert!(go(&key_down).is_empty() && go(&down).is_empty());
        assert_eq!(go(&up), [(0, true)]);
        assert!(go(&key_up).is_empty());
        // Another letter's key moves nothing.
        assert!(hud.grid_presses(&key_down, size, &|_| Vec::new()).is_empty());
        assert!(!hud.square_down(0));
        let right = Button::Right;
        let click =
            [Event::MouseDown { button: right, x, y }, Event::MouseUp { button: right, x, y }];
        assert_eq!(go(&click), [(0, false)]);
        assert!(!hud.square_down(0), "released");
        let (Some(square), Some(action)) =
            (hud.art.square_bevel_pressed, hud.art.action_bevel_pressed)
        else {
            panic!("the pressed bitmaps load");
        };
        assert!(square.3.flip_x && square.3.flip_y, "the bevel turned half round");
        assert!(!action.3.flip_x && !action.3.flip_y, "act_borderdown as it is");
        for action in [false, true] {
            let buttons = [super::GridButton {
                slot: 0,
                icon: None,
                dithered: false,
                count: 0,
                action,
                control: None,
            }];
            let picture = |held: bool| {
                let mut pixels = vec![0x0020_4020u32; (size.0 * size.1) as usize];
                if held {
                    go(&down);
                }
                hud.draw_grid(&buttons, size, &mut Canvas::new(&mut pixels));
                go(&[
                    Event::MouseMoved { x: ox, y: oy },
                    Event::MouseUp { button: left, x: ox, y: oy },
                ]);
                pixels
            };
            assert_ne!(picture(false), picture(true), "pressed looks different");
        }
    }

    /// The numbers on the train squares (`EEUIFMainGroup::UpdateQueueCounts` 0065241c): a
    /// building of Waterloo's player 1 is given rich stockpiles and queued three of one unit
    /// and one of another; after a tick the first square shows 3, the second 1, the rest 0,
    /// and another player sees no numbers. The panel is drawn with and without the numbers to
    /// `game/compare/port-queue-counts-{before,after}.bmp`, and the numbers change pixels.
    #[test]
    fn the_train_squares_count_the_queue() {
        let Some((root, scenario)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let path = scenario.to_str().unwrap();
        let (sim, _, _) = crate::sim::Sim::for_scenario(&root, Some(path)).unwrap();
        let mut sim = sim.unwrap();
        let mut world = sim.world().unwrap();
        let buttons = crate::panel::Buttons::load(&root).unwrap();
        let trains = |world: &game::world::World<'_>, unit: &game::units::Unit| {
            let mut offered = crate::panel::entries(world, unit.owner, unit.id, &buttons)
                .into_iter()
                .filter_map(|e| match e.what {
                    crate::panel::What::Tech(t) => {
                        let class = u16::try_from(world.techs()[t].object).ok()?;
                        (world.kind(unit.owner, unit.class).maximum_velocity <= 0.0)
                            .then_some((e, class))
                    }
                    crate::panel::What::Command(_) => None,
                })
                .collect::<Vec<_>>();
            // The squares come in the class list's order, whose first may train one at a time:
            // take the panel's first squares by their places.
            offered.sort_by_key(|(e, _)| e.slot);
            offered
        };
        for player in 1..game::world::PLAYER_COUNT_MAX {
            let player = u8::try_from(player).unwrap();
            world.set_stockpile(player, [99_999; game::world::STOCKPILE_SLOTS]);
        }
        let found = world.units().iter().filter(|u| u.alive && u.owner > 0).find_map(|u| {
            let offered = trains(&world, u);
            (offered.len() >= 2).then_some((*u, offered))
        });
        let Some((building, offered)) = found else {
            eprintln!("no building trains two units");
            return;
        };
        let owner = building.owner;
        let classes = [offered[0].1, offered[0].1, offered[0].1, offered[1].1];
        for (sequence, class) in (1u32..).zip(classes) {
            let action = game::command::Action::Train { building: building.id, class };
            let tick = world.tick();
            let command = game::command::Command { tick, player: owner, sequence, action };
            world.submit(command).unwrap();
        }
        world.step();
        let entries = crate::panel::entries(&world, owner, building.id, &buttons);
        let counts = crate::panel::queue_counts(&world, owner, building.id, &entries);
        // The building may have had a unit in its queue already, and the queue may have been
        // full before the last of ours: count what is there.
        let queued = world.unit(building.id).unwrap();
        let items = world.queue(queued);
        let of = |class: u16| {
            let found = items.iter().filter(|i| **i == game::units::Item::Unit(class)).count();
            u32::try_from(found).unwrap()
        };
        let at = |e: &crate::panel::Entry| {
            entries.iter().position(|o| o.slot == e.slot && o.what == e.what).unwrap()
        };
        assert!(of(offered[0].1) >= 2, "ours are queued");
        assert_eq!(counts[at(&offered[0].0)], of(offered[0].1), "the first's count");
        assert_eq!(counts[at(&offered[1].0)], of(offered[1].1), "the second's count");
        let all = u32::try_from(items.len()).unwrap();
        assert!(counts.iter().sum::<u32>() <= all, "nothing counted twice");
        let foreign = crate::panel::queue_counts(&world, owner % 2 + 1, building.id, &entries);
        assert!(foreign.iter().all(|c| *c == 0), "another player's panel counts nothing");
        let before = draw_counted(&root, &buttons, &entries, &vec![0; counts.len()], "before");
        let after = draw_counted(&root, &buttons, &entries, &counts, "after");
        assert_ne!(before, after, "the numbers are drawn");
    }

    /// The portrait's production share is the done part over the whole, as floats.
    #[test]
    fn the_production_share_is_done_over_total() {
        assert!((super::production_share((0, 4000)) - 0.0).abs() < f32::EPSILON);
        assert!((super::production_share((1000, 4000)) - 0.25).abs() < f32::EPSILON);
        assert!((super::production_share((4000, 4000)) - 1.0).abs() < f32::EPSILON);
    }

    /// The portrait's bars (`FUN_0064297d`): with production and an upgrade, a 40 by 40
    /// portrait's upper 21 rows (to one past the middle) are tinted green then red, and its
    /// lower 21 (the middle to one past the bottom) yellow for `1 + 40 × 3/4` = 31 columns,
    /// then red one past the right edge; the upgrade alone covers all 41 rows.
    #[test]
    fn the_portrait_splits_production_and_the_upgrade() {
        let (width, height) = (64, 64);
        let mut pixels = vec![0u32; (width * height) as usize];
        let place = Rectangle { left: 10.0, top: 10.0, right: 50.0, bottom: 50.0 };
        let mut canvas = Canvas::new(&mut pixels);
        let mut frame = canvas.frame(width, height);
        let both = super::draw_portrait_bars(&mut frame, place, (Some((1, 2)), Some((4000, 1000))));
        assert_eq!(both, 2 * 21 * 41, "two bars of 21 rows, one column past the right");
        let at = |x: u32, y: u32| pixels[(y * width + x) as usize];
        let (green, yellow) = (at(12, 12), at(12, 45));
        // Each at half over black: full channels read about 0x80, the 0.15 ones about 0x13.
        assert!((green >> 8) & 0xff > 0x70 && green >> 16 < 0x30, "green above");
        assert!((yellow >> 8) & 0xff > 0x70 && yellow >> 16 > 0x70, "yellow below");
        assert!(yellow & 0xff < 0x30, "yellow has little blue");
        assert_ne!(at(40, 45), at(45, 45), "the yellow stops at 1 + 40 x 3/4 = 31 columns");
        let mut pixels = vec![0u32; (width * height) as usize];
        let mut canvas = Canvas::new(&mut pixels);
        let mut frame = canvas.frame(width, height);
        let alone = super::draw_portrait_bars(&mut frame, place, (None, Some((4000, 0))));
        assert_eq!(alone, 41 * 41, "one past the right and the bottom");
    }

    /// A visible building (a class with a button, so not a scenario's invisible marker) with
    /// nothing queued, and a moving class it trains.
    fn idle_trainer(
        world: &game::world::World<'_>,
        hud: &Hud,
        buttons: &crate::panel::Buttons,
    ) -> Option<(game::units::Unit, u16)> {
        world.units().iter().filter(|u| u.alive && u.owner > 0).find_map(|u| {
            let unit = *u;
            let still = world.kind(unit.owner, unit.class).maximum_velocity <= 0.0;
            (unit.queue_length == 0 && still && hud.class_button(unit.class).is_some())
                .then_some(())?;
            crate::panel::entries(world, unit.owner, unit.id, buttons).into_iter().find_map(|e| {
                let crate::panel::What::Tech(t) = e.what else { return None };
                let class = u16::try_from(world.techs()[t].object).ok()?;
                world
                    .class(class)
                    .is_some_and(|c| c.maximum_velocity > 0.0)
                    .then_some((unit, class))
            })
        })
    }

    /// A building training a unit shows its progress on the portrait: none before the item
    /// starts, then a done part that grows by a tick's 50 milliseconds each tick over the
    /// truncated total, for the owner only; and the tint changes the portrait's pixels. Saved to
    /// `game/compare/skirmish/port-production-{start,half}.bmp`, from a skirmish's start (the
    /// setup's defaults on Continental), so the building is the person's capitol; Waterloo,
    /// which this used to load, gives its players the scenario editor's invisible capitol
    /// placeholder (`dbobjects` 721, an editor-only tech's object), which trains citizens too.
    #[test]
    fn a_training_building_shows_its_progress() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scripts = root.join(crate::skirmish::SCRIPTS);
        if !scripts.exists() || !root.join("game/data/textures").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let choices = crate::skirmish::choices(&root).unwrap();
        let mut setup = crate::setup::Setup::new(choices.clone(), 2026);
        let types = crate::skirmish::map_types(&root);
        let continental = types.iter().position(|t| t == "Continental").unwrap();
        setup.settings.map_type = u16::try_from(continental).unwrap();
        let skirmish = crate::skirmish::build(&root, &setup.settings, &choices).unwrap();
        let mut sim = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let mut world = sim.world().unwrap();
        let buttons = crate::panel::Buttons::load(&root).unwrap();
        for player in 1..world.player_count() {
            world.set_stockpile(player, [99_999; game::world::STOCKPILE_SLOTS]);
        }
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        let found = idle_trainer(&world, &hud, &buttons);
        let Some((building, class)) = found else {
            eprintln!("no idle building trains a unit");
            return;
        };
        assert!(crate::panel::production_progress(&world, building.owner, building.id).is_none());
        let action = game::command::Action::Train { building: building.id, class };
        let (tick, player) = (world.tick(), building.owner);
        world.submit(game::command::Command { tick, player, sequence: 1, action }).unwrap();
        world.step();
        world.step();
        let started = crate::panel::production_progress(&world, player, building.id);
        let Some((done, total)) = started else {
            eprintln!("the item did not start");
            return;
        };
        let other = player % 2 + 1;
        assert!(crate::panel::production_progress(&world, other, building.id).is_none(), "own");
        let picture = |world: &game::world::World<'_>, name: &str| {
            let (width, height) = (800, 600);
            let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
            hud.draw(width, height, true, &mut Canvas::new(&mut pixels));
            let selected = [building.id];
            let context = ("", Some(&buttons), player, None);
            let canvas = &mut Canvas::new(&mut pixels);
            hud.draw_unit_info(world, &selected, context, (width, height), canvas);
            let file = format!("game/compare/skirmish/port-production-{name}.bmp");
            std::fs::create_dir_all(root.join("game/compare/skirmish")).unwrap();
            save_bmp(&root.join(file), (width, height), &pixels);
            pixels
        };
        let start = picture(&world, "start");
        for _ in 0..(total / 2 / rts_engine::time::TICK_MILLISECONDS) {
            world.step();
        }
        let (later, whole) = crate::panel::production_progress(&world, player, building.id)
            .expect("still in production half way");
        assert_eq!(whole, total, "the whole stays");
        assert!(later > done, "the done part grows");
        assert_eq!((later - done) % rts_engine::time::TICK_MILLISECONDS, 0, "by whole ticks");
        let half = picture(&world, "half");
        assert_ne!(start, half, "the tint follows the progress");
    }

    /// Draws the in-game form and `entries`' squares with `counts` at 800 by 600 to
    /// `game/compare/port-queue-counts-{name}.bmp`, and returns the pixels.
    fn draw_counted(
        root: &std::path::Path,
        buttons: &crate::panel::Buttons,
        entries: &[crate::panel::Entry],
        counts: &[u32],
        name: &str,
    ) -> Vec<u32> {
        let hud = Hud::load(root, IN_GAME_FORM).unwrap();
        assert!(hud.art.square_style.as_ref().is_some_and(|s| s.shadow), "Tahoma 12 with a shadow");
        let (width, height) = (800, 600);
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        hud.draw(width, height, true, &mut Canvas::new(&mut pixels));
        let squares: Vec<super::GridButton<'_>> = entries
            .iter()
            .zip(counts)
            .map(|(e, c)| super::GridButton {
                slot: e.slot,
                icon: buttons.icon(e.button),
                dithered: e.dithered,
                count: *c,
                action: matches!(e.what, crate::panel::What::Command(_)),
                control: None,
            })
            .collect();
        hud.draw_grid(&squares, (width, height), &mut Canvas::new(&mut pixels));
        let file = format!("game/compare/port-queue-counts-{name}.bmp");
        save_bmp(&root.join(file), (width, height), &pixels);
        pixels
    }

    /// The chat log (form 29) shows the lines sent, one to a line: three short lines draw as
    /// three, each newline starting a new one. Written to `game/chat_log.bmp` to look at.
    #[test]
    fn the_chat_log_lists_the_lines_sent() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let log = Hud::load(&root, super::CHAT_LOG_FORM).unwrap();
        assert!(!log.text_areas.is_empty(), "the chat log has a text box");
        let (width, height) = (800, 600);
        let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
        log.draw(width, height, false, &mut Canvas::new(&mut pixels));
        let lines = log.draw_text_area(
            "hello\nready when you are\ngg",
            (width, height),
            &mut Canvas::new(&mut pixels),
        );
        assert_eq!(lines, 3, "a line each");
        save_bmp(&root.join("game/chat_log.bmp"), (width, height), &pixels);
    }

    /// The main menu (form 12) draws its backgrounds, textured buttons and captions, and a
    /// click on Exit Game reports it. Written to `game/main_menu.bmp` to look at.
    #[test]
    fn the_main_menu_draws_and_exits() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let menu = Hud::load(&root, super::MAIN_MENU_FORM).unwrap();
        let (width, height) = (800, 600);
        let mut pixels = vec![0u32; (width * height) as usize];
        assert!(
            menu.draw(width, height, false, &mut Canvas::new(&mut pixels)) > 0,
            "the menu draws"
        );
        menu.draw_captions((width, height), &mut Canvas::new(&mut pixels));
        // The open event's two labels: the copyright notice shown, and the version written.
        let notice = menu.captions.iter().find(|c| c.control == super::COPYRIGHT_LABEL);
        assert!(notice.is_some_and(|c| c.text.contains("2001")), "the copyright notice");
        let before = pixels.clone();
        let version = (super::VERSION_LABEL, super::VERSION, super::Align::Left);
        assert!(menu.draw_number(version, (width, height), &mut Canvas::new(&mut pixels)));
        let changed = before.iter().zip(&pixels).position(|(a, b)| a != b).expect("written");
        assert!(changed / (width as usize) < height as usize / 40, "along the top");
        let Some((layout, _)) = menu.clickable.iter().find(|(_, c)| *c == super::EXIT_GAME) else {
            panic!("Exit Game is clickable");
        };
        let place = layout.pixels(&menu.parent_on(width, height), menu.exclusive);
        #[allow(clippy::cast_possible_truncation)]
        let (x, y) =
            (((place.left + place.right) / 2.0) as i32, ((place.top + place.bottom) / 2.0) as i32);
        let up = [Event::MouseUp { button: Button::Left, x, y }];
        assert_eq!(menu.clicked(&up, (width, height)), Some(super::EXIT_GAME));
        save_bmp(&root.join("game/main_menu.bmp"), (width, height), &pixels);
    }

    /// The main menu tabs (`UIForm::SetTabbing` 1007228f, `UIForm::Tab` 1007246c): it opens with
    /// its first control, Single Player, on the stop and drawn focused; Tab walks to the next
    /// button and Shift+Tab back, and wraps; a press on a button moves the stop; and Return
    /// presses the focused button as the left button does (`UIButton::UpdateKeyboard`
    /// 100655d0): it sounds on the way down and fires on the way up, once.
    #[test]
    fn the_main_menu_tabs_and_returns() {
        let Some((root, _)) = waterloo() else {
            eprintln!("no game data; skipping");
            return;
        };
        let menu = Hud::load(&root, super::MAIN_MENU_FORM).unwrap();
        let size = (800, 600);
        assert!(menu.widgets.tabbing(), "the main menu's record tabs");
        assert_eq!(menu.widgets.focused(), Some(crate::menus::SINGLE_PLAYER), "the first control");
        assert_eq!(menu.state_of(crate::menus::SINGLE_PLAYER), view::controls::State::Focused);
        assert_eq!(menu.state_of(super::EXIT_GAME), view::controls::State::Normal);
        let tab = [Event::KeyDown(platform::KEY_TAB)];
        menu.track_press(&tab, size);
        let second = menu.widgets.focused().unwrap();
        assert_ne!(second, crate::menus::SINGLE_PLAYER, "Tab moves on");
        assert_eq!(menu.state_of(second), view::controls::State::Focused);
        assert_eq!(menu.state_of(crate::menus::SINGLE_PLAYER), view::controls::State::Normal);
        let back = [Event::KeyDown(platform::KEY_SHIFT), Event::KeyDown(platform::KEY_TAB)];
        menu.track_press(&back, size);
        menu.track_press(&[Event::KeyUp(platform::KEY_SHIFT)], size);
        assert_eq!(menu.widgets.focused(), Some(crate::menus::SINGLE_PLAYER), "Shift+Tab backs");
        // Return presses the focused button: sound down, press shown, fired on release.
        menu.track_press(&[Event::KeyDown(platform::KEY_RETURN)], size);
        assert_eq!(menu.pressed_control(), Some(crate::menus::SINGLE_PLAYER), "shown pressed");
        assert!(!menu.take_press_sounds().is_empty(), "the button's sound plays going down");
        menu.track_press(&[Event::KeyDown(platform::KEY_RETURN)], size);
        assert!(menu.take_press_sounds().is_empty(), "a held key sounds once");
        assert_eq!(menu.clicked(&[], size), None, "nothing fires while it is held");
        menu.track_press(&[Event::KeyUp(platform::KEY_RETURN)], size);
        assert_eq!(menu.pressed_control(), None, "the release ends the press");
        assert_eq!(menu.clicked(&[], size), Some(crate::menus::SINGLE_PLAYER), "fired on release");
        assert_eq!(menu.clicked(&[], size), None, "once");
        // A release with no press on this form fires nothing.
        menu.track_press(&[Event::KeyUp(platform::KEY_RETURN)], size);
        assert_eq!(menu.clicked(&[], size), None, "no press, no release");
    }

    /// The message box (`crate::message_box`) drawn as the options form's Resign asks it: the
    /// question from the user's language DLL, Yes and No side by side on their translucent
    /// white, over the parchment fill inside the gold frame; and a plain message with OK.
    /// Saved to `game/compare/port-message-box-{question,message}.bmp`.
    #[test]
    fn the_message_box_draws_as_the_original_lays_it_out() {
        use crate::message_box::{MessageBox, Then};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let hud = Hud::load(&root, IN_GAME_FORM).unwrap();
        assert!(hud.art.message_atlas.is_some(), "the gold atlas");
        let (width, height) = (1024, 768);
        let dll = hud.strings();
        let asked = MessageBox::question(dll, 0x273c, Then::Control(super::RESIGN));
        if dll.is_some() {
            assert!(!asked.text.is_empty(), "the question read from the DLL");
            assert!(asked.labels.iter().flatten().all(|l| !l.is_empty()), "Yes and No");
        }
        let shown =
            [("question", asked), ("message", MessageBox::message(dll, "Saved.".into(), true))];
        for (name, shown) in shown {
            let mut pixels = vec![0x0020_4020u32; (width * height) as usize];
            let written =
                hud.draw_message_box(&shown, (width, height), &mut Canvas::new(&mut pixels));
            assert!(written > 0, "{name}: drawn");
            let layout = shown.layout((width, height), 1);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on screen")]
            let at = |x: f32, y: f32| pixels[y as usize * width as usize + x as usize];
            let inside = (layout.background.left + 40.0, layout.background.top + 45.0);
            assert_eq!(at(inside.0, inside.1), crate::message_box::FILL, "{name}: the fill");
            assert_eq!(at(10.0, 10.0), 0x0020_4020, "{name}: nothing outside");
            let button = layout.buttons[0].unwrap();
            let lit = at(button.left + 2.0, button.top + 2.0);
            assert_ne!(lit, crate::message_box::FILL, "{name}: the button's white over the fill");
            save_bmp(
                &root.join(format!("game/compare/port-message-box-{name}.bmp")),
                (width, height),
                &pixels,
            );
        }
    }
}

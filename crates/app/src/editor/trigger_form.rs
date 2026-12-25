//! The triggers tab's form (`EESETriggerScreen` and its pages): the five pages' buttons, the
//! list of the page's records with New, Duplicate, Delete and the priority buttons, and the
//! chosen record's fields, each a control that steps or toggles one field of the file.
//!
//! **The original [sure for what is cited].** The screen (`EESETriggerScreen::EESETriggerScreen`
//! 0056b75e) makes five page buttons (strings 0x765b to 0x765f) and New, Duplicate and Delete
//! (0x7660 to 0x7662); each page (`EESETSTrigger`, `EESETSCondition`, `EESETSEffect`,
//! `EESETSObject`, `EESETSArea`) shows a name (0x7663) and its record's controls. A trigger's
//! statement reads "If ... Then ..." (0x76b2, 0x76b3) with "not", "And", "Or", "End", "Delay"
//! and "Del" (0x76b4 to 0x76be), "Trigger Is On", "Conditions True For" and "Looping" (0x76b9
//! to 0x76bb). A condition picks its "Type Of Condition" (0x7682) and an effect its "Type Of
//! Effect" (0x7690): Object, Player, Trigger, Media, Game or AI Effect.
//!
//! **Where it stands [sure, from the constructor's rectangles].** The five page buttons lie at
//! y 290 to 309 across x 4 to 303, the record list at (4, 312) to (303, 416), New, Duplicate
//! and Delete at y 418 to 437, and the page's form below y 448, over the panel; the map above
//! stays in view for choosing units and areas. The port keeps those rectangles
//! (`PAGES_TOP`, `LIST_AT`, `NEW_TOP`, `FORM_TOP`).
//!
//! **The port's own.** Each field is a stepper or a toggle in three columns, captioned in
//! English from the format notes' meanings, the combo boxes' lines being stepped through. The
//! scroll and priority buttons lie beside the list.

use super::Editing;
use super::combos::{self, TechLists};
use super::object_name;
use super::panel::{Action, Control, DESIGN, Side, Slider, Widget};
use super::triggers::{Change, Lists, POOLS, Pool, Statement};
use scenario::triggers as file;
use view::controls::ListBox;
use view::layout::Rectangle;

mod area_page;
mod default_names;
mod effect_forms;
mod effect_page;
mod object_page;
mod record_list;
mod sub_screens;
mod trigger_page;
mod type_page;

/// The rows the record list shows at once.
const LIST_ROWS: u32 = 6;
/// The longest name a row shows, in characters.
const NAME_CHARACTERS: usize = 34;
/// The page buttons' top (`EESETriggerScreen::EESETriggerScreen` 0056b75e: 290 to 309).
pub(super) const PAGES_TOP: f32 = 290.0;
/// The record list's rectangle, left, top, right, bottom (4, 312 to 303, 416).
const LIST_AT: (f32, f32, f32, f32) = (4.0, 312.0, 303.0, 416.0);
/// New, Duplicate and Delete's top (418 to 437).
const NEW_TOP: f32 = 418.0;
/// The page's form starts here, as the original's does: below 448.
const FORM_TOP: f32 = super::panel::PAGE_TOP;
/// A form row's step, and the columns' pitch and left.
const _: () = assert!(NEW_TOP + 19.0 <= FORM_TOP, "the form below the buttons");
const ROW: f32 = 20.0;
const PITCH: f32 = 262.0;
const LEFT: f32 = 6.0;

/// A press of one of the tab's controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
    Page(Pool),
    Pick(u32),
    Scroll(i32),
    New,
    Duplicate,
    Delete,
    Priority(i32),
    /// The A to Z button (control 0x7dd, `EESEEAlphaSort`): the page's records by name.
    Sort,
    /// The check box under the priority buttons (0x7de, `EESEEShowDebugIDs`): the record's ids
    /// before their names in the lists, a byte the file keeps (`+0x236`).
    ShowIds,
    Type(Text),
    Field(Field, i32),
    Reference(Statement, u32, Change),
    /// The drop button of an entry's combo box in the statement (the condition or effect, or
    /// with `true` its operator): opens its list of lines, or closes it when open.
    OpenReference(Statement, u32, bool),
    StatementScroll(Statement, i32),
    /// The area page's "Center Camera On Area" button (listener 0082df30): the camera looks at
    /// the area.
    CenterCamera,
    /// A combo box's drop button: opens its list of lines, or closes it when open.
    Open(Field),
    /// A line of an open combo box's list: the field takes the line's value.
    Choose(Field, u32),
    /// The list box in view scrolls by lines: the open combo box's, else the selected units'.
    ListScroll(i32),
    /// One of the military group's two list boxes scrolls by lines.
    GroupScroll(Field, i32),
    /// A line of the selected units' list box chosen.
    UnitLine(u32),
    /// A slider pressed or dragged to a position (`UISlider`): the Set AI Variable effect's three
    /// slider groups and the start cinematic's speed.
    Slide(Field, i32),
}

/// An area being picked on the map: the tile the button went down on, and the tile it is over
/// (`EESETSArea::SetAreaMode` 0056dbeb: a region kind picks a point, a rectangle drags).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AreaPick {
    pub start: Option<(u32, u32)>,
    pub end: (u32, u32),
    pub point: bool,
}

impl AreaPick {
    /// The rectangle picked as tiles (low x, low y, high x, high y), inclusive, as
    /// `FUN_005980f4` orders the corners; none before a press.
    pub(super) fn tiles(&self) -> Option<(u32, u32, u32, u32)> {
        let start = self.start?;
        let end = if self.point { start } else { self.end };
        let tiles =
            (start.0.min(end.0), start.1.min(end.1), start.0.max(end.0), start.1.max(end.1));
        assert!(tiles.0 <= tiles.2 && tiles.1 <= tiles.3, "ordered");
        Some(tiles)
    }
}

/// A record's strings the tab types into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Text {
    Name,
    Chat,
    Message,
    Sound,
    ObjectName,
    Replacement,
    /// A trigger's description (the screen's multi-line edit box, 0x963).
    Description,
    /// The delay of the effect reference at this row of the trigger being edited (its edit box of
    /// four digits, ids 0x9d2 and 0x9d3).
    Delay(u32),
    /// A number field's edit box: digits typed, written as the field's value on Return.
    Number(Field),
}

/// A statement entry's combo box whose list is open: which entry, whether it is the operator's
/// box rather than the condition's or effect's, and the first line the list shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReferenceOpen {
    pub side: Statement,
    pub row: u32,
    pub operator: bool,
    pub first: u32,
}

/// What the tab has chosen: the page, the record picked and the first listed in each, the
/// first reference shown on each side of the statement, and the text being typed.
#[derive(Clone, Debug, Default)]
pub(super) struct Choice {
    pub page: usize,
    pub picked: [u32; 5],
    pub first: [u32; 5],
    /// The pages with a record selected (each page's byte `+0x8`): one shown without it selects
    /// its last record (`ShowTab` 0056cb0e).
    pub selected: [bool; 5],
    pub statement_first: [u32; 2],
    pub typing: Option<(Text, String)>,
    /// The combo box whose list is open, and the first line it shows.
    pub open: Option<(Field, u32)>,
    /// The statement's combo box whose list is open (the trigger page's).
    pub reference_open: Option<ReferenceOpen>,
    /// The first line shown of the object page's selected units list, and the line chosen.
    pub units_top: u32,
    pub units_line: Option<u32>,
    /// The first lines shown of the military group's two list boxes.
    pub group_tops: [u32; 2],
    /// Whether the text being typed is in the record already, its undo step kept (a name's each
    /// key commits, `SelectName` 0056cfd5).
    pub typed_in: bool,
    /// The players a player combo box lists after its groups, the scenario's (`FUN_005660de`,
    /// the list's `+0xe4`, set by 00572f23 and 0056ef67); 0 until a press sets it, for all.
    pub players: u32,
}

impl Choice {
    pub(super) fn pool(&self) -> Pool {
        let pool = POOLS[self.page.min(4)].0;
        assert!(self.page < 5, "one of the five pages");
        assert_eq!(pool.slot(), self.page, "the page's pool");
        pool
    }
}

/// One field of a record the form steps or toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Active,
    Looping,
    HoldSeconds,
    /// A trigger runs during cinematics (`+0x5b`; the page's "Include In Cinematic" box).
    Cinematic,
    ConditionKind,
    ConditionObject,
    Players,
    Attribute,
    Comparison,
    Value,
    ComparePlayers,
    OtherPlayers,
    OtherAttribute,
    EpochOrTech,
    ConditionTrigger,
    TestActive,
    TestFired,
    Stance,
    TestDifficulty,
    Difficulty,
    TestWindow,
    WindowStart,
    WindowEnd,
    TestHour,
    HourBound,
    Category,
    EffectKind,
    EffectPlayers,
    EffectOtherPlayers,
    EffectObject,
    /// Task-Area's area (`+0x164`).
    SecondObject,
    /// Task-Object's object (`+0x168`).
    TargetObject,
    /// Task-Object's and Task-Area's order (`+0x160`).
    Order,
    PlaceObject,
    EffectArea,
    EffectTrigger,
    Duration,
    MediaPlayers,
    EffectStance,
    Resource,
    ResourceOperation,
    ResourceAmount,
    Tech,
    EffectAttribute,
    AttributeOperation,
    AttributeValue,
    OwnerPlayers,
    Behaviour,
    GameValue,
    GameValue2,
    /// The start-cinematic effect's speed setting (`+0x134`), a slider of 0 to 29
    /// (`EESETSETGameStartCinematic::ShowControls` 00575e77) labelled with its speed.
    CinematicSpeed,
    Calamity,
    /// Set AI Variable's attribute (`+0xe8`): the line's id, an attribute of `dbcpbehavior`.
    AiVariable,
    /// Set AI Variable's first and second slider groups (`ShowAttributeRanges` 0057d409), whose
    /// values the effect keeps as whole numbers (`+0x114`, `+0x118`).
    AiFirstRange,
    AiSecondRange,
    /// Set AI Variable's third slider (`+0x110`): its position over the record's divisor.
    AiFraction,
    CivilizationPoints,
    TextSlot,
    /// The Clear radio of Change Text against Add Line (`+0x18e`, strings 0x76a3 and 0x76a4).
    ClearText,
    /// The Use Area radio against Use Object (strings 0x76ae and 0x76af) of the camera's and the
    /// flare's place (`+0x18f`).
    PlaceAtArea,
    /// The same of the camera's second place, the one it faces, and of the AI effects' target
    /// (`+0x189`), with its area (`+0x120`) and object (`+0x124`).
    LookAtArea,
    LookArea,
    LookObject,
    /// The same of a calamity's and a graphic's place (`+0x192`, `+0x12c`, `+0x130`).
    GameAtArea,
    GameArea,
    GameObject,
    /// The camera's Follow and Track boxes, and the AI effects' Attack radio and Favorites box
    /// (`+0x18a`, `+0x18b`).
    FirstBox,
    SecondBox,
    /// The AI military target's Add radio against Remove (`+0x18c`).
    AiAdd,
    /// The camera's scroll speed (`+0x114`), 0 to 100, or a dialogue's, 0 to 11.
    ScrollSpeed,
    /// The camera's zoom level (`+0x118`), a slider of 0 to 101 (`zoom_label`).
    Zoom,
    /// The Use Percent box of an attribute, or the Snap box of a facing (`+0x190`).
    UsePercent,
    /// The technology's Add radio against Remove (`+0x191`).
    TechAdd,
    /// Set AI Toggle's toggle (`+0xec`) and its On radio against Off (`+0x188`).
    AiToggle,
    AiOn,
    /// The favourite units: classes in the air (`+0x158`), on land (`+0x114`), at sea (`+0x118`).
    FavoriteAir,
    FavoriteLand,
    FavoriteSea,
    /// The military group's two lists of objects (`+0x8`): those it could add and those it has.
    GroupAdd,
    GroupRemove,
    Weather,
    Owner,
    TypeFilter,
    UnitType,
    CountMin,
    CountMax,
    Dynamic,
    /// The Selected Units check box (`+0x3c`, the record's frozen byte `+0x80`): on, the object
    /// is the units chosen, and its default name says so (`object_name`).
    Frozen,
    /// The "Visible By" test's on switch (`+0x74`, string 0x766d) and its players (`+0x58`,
    /// the combo `PopulateControls` 00581aad gives mask 0xc6).
    RelationTest,
    RelationPlayers,
    /// The "Has State" test's on switch (`+0x78`, string 0x766e) and its goal type (`+0x5c`,
    /// the list `PopulateControls` builds from the unit AI's actions).
    GoalTest,
    GoalType,
    /// The "Selected By" test's on switch (`+0x7c`, string 0x766f) and its players (`+0x60`,
    /// mask 0x82).
    SelectedByTest,
    SelectedByPlayers,
    /// The proximity test's on switch (`+0x6c`), its mode (`+0x40`: LOS, Range or Near) and
    /// its object (`+0x44`).
    ProximityTest,
    ProximityMode,
    ProximityObject,
    /// The "Has Attribute" test's on switch (`+0x70`, string 0x7670), its attribute (`+0x4c`),
    /// the range's two ends (`+0x50`, `+0x54`) and the check box beside them (`+0x82`).
    AttributeTest,
    TestedAttribute,
    AttributeLow,
    AttributeHigh,
    AttributeFlag,
    AreaTest,
    ObjectArea,
    /// The object this one is a subset of (`+0x48`), set through `EESMObject::SetParent`.
    Parent,
    XMin,
    YMin,
    XMax,
    YMax,
    AreaKind,
}

/// How a field's value is stepped and shown.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Toggle,
    /// A tri-state check box (`UITriStateCheckBox`): a press cycles clear, ticked, crossed.
    Tri,
    /// A number up to `max`, a press stepping it by `step`.
    Number(u32, u32),
    Players,
    Reference(Pool),
    Names(&'static [&'static str]),
    /// A line chosen from one of the lists made once (`combos::Which`), the record holding the
    /// line's id.
    Lines(combos::Which),
    /// Not stepped by the generic path: a range shown, or a slider with its own stepping.
    Info,
}

/// The condition types, in the order the original's type list takes them (strings 0x32cc,
/// 0x32cb and 0x7274 to 0x7279).
const CONDITION_KINDS: [&str; 8] = [
    "Always True",
    "Exists",
    "Player-Attribute",
    "Player-Technology",
    "Trigger- Attribute",
    "Player-Diplomacy",
    "Game-Attribute",
    "Chat Message Contains",
];
/// The effect types: the titles of their forms (strings 0x7691, 0x769a, 0x76b1, 0x769f, 0x76ac
/// and 0x76fb).
const CATEGORIES: [&str; 7] = [
    "<NONE>",
    "Object Effect",
    "Player Effect",
    "Trigger Effect",
    "Media Effect",
    "Game Effect",
    "AI Effect",
];
/// An object effect's actions (strings 0x72a6 to 0x72b2, `EESETSETObject::ShowControls`
/// 00578e13): the line chosen is the kind the record holds (`ReadControls` 00578ced).
const OBJECT_KINDS: [&str; 13] = [
    "Create",
    "Freeze",
    "Unfreeze",
    "Kill",
    "Remove",
    "Task-Object",
    "Task-Area",
    "Stance",
    "Unit-Attribute",
    "Owner",
    "Class-Name",
    "Face Object",
    "Class-Attribute",
];
/// A player effect's actions (0x730c to 0x7317, 0057a231).
const PLAYER_KINDS: [&str; 12] = [
    "Victory",
    "Script-Camera",
    "Defeat",
    "Diplomacy",
    "Set-Attribute Level",
    "Modify-Tech-Tree",
    "Award-Civ-Points",
    "Fade-In",
    "Fade-Out",
    "Visibility-On",
    "Visibility-Off",
    "MiniMap-Flare",
];
/// A trigger effect's states (0x73d2 to 0x73d5, 0057e942).
const TRIGGER_KINDS: [&str; 4] = ["On", "Off", "Fired", "Not Fired"];
/// A media effect's actions (0x7355 to 0x7358, 00576664).
const MEDIA_KINDS: [&str; 4] = ["Play Sound", "Change Text", "Send Dialogue", "Send Chat Message"];
/// A game effect's actions (0x7387 to 0x738d, 00574963).
const GAME_KINDS: [&str; 7] = [
    "Daylight Hour",
    "Day/Night Cycle Time",
    "Calamity",
    "Graphic Effect",
    "Start-Cinematic Mode",
    "End-Cinematic Mode",
    "Ambient-Weather",
];
/// An AI effect's actions (0x73fa to 0x7400, 005734e3).
const AI_KINDS: [&str; 7] = [
    "Modify AI Military Target",
    "Create AI Military Group",
    "Build Object",
    "Maintain Object",
    "Set AI Toggle",
    "Set AI Variable",
    "Set Favorite Units",
];
const COMPARISONS: [&str; 5] = ["<", "<=", "==", ">=", ">"];
const TESTS: [&str; 3] = ["None", "Is", "Is Not"];
/// The area kinds, strings 0x77ec to 0x77ee (`EESETSArea`'s constructor 0056d39a fills its combo
/// box with them).
const AREA_KINDS: [&str; 3] =
    ["Select Rectangular Area", "Select Continent Tile", "Select Town Tile"];
const STANCES: [&str; 2] = ["Allied", "Enemy"];
/// The Game condition's difficulty combo box (strings 0x73e1 to 0x73e3).
const DIFFICULTIES: [&str; 3] = ["Easy", "Medium", "Hard"];
/// The player specs as the player combo box lists them (`EESETSUICBPlayer::FillList` 00586dde,
/// strings 0x717a to 0x7180; `GetSelectedPlayer` 00586d28 makes line `i` spec `i`), then
/// "Player %d" (0x7181) for spec `6 + p`. `ResolveTriggerPlayerSpec_005a23f6` agrees: 1 and 2
/// draw one human or computer at random, 3 and 4 take them all, 5 draws any player and 6 any
/// but the world.
const PLAYER_GROUPS: [&str; 7] = [
    "World",
    "Any Human",
    "Any Computer",
    "All Human",
    "All Computer",
    "Any Player",
    "Any Exclude World",
];
const PLAYER_SPEC_MAX: u32 = 6 + 16;

impl Field {
    /// Whether the field is one of the Game condition's two elapsed-time boxes.
    /// Whether the field is a slider whose position the record keeps as it is (the hour's is a
    /// number that steps).
    fn is_slider(self) -> bool {
        use Field as F;
        matches!(
            self,
            F::CinematicSpeed
                | F::GameValue
                | F::ScrollSpeed
                | F::Zoom
                | F::AiFirstRange
                | F::AiSecondRange
        )
    }

    fn is_window(self) -> bool {
        matches!(self, Field::WindowStart | Field::WindowEnd)
    }

    /// Whether the field is one end of an object's counts or of its attribute's range.
    fn is_range(self) -> bool {
        let count = matches!(self, Field::CountMin | Field::CountMax);
        let range = matches!(self, Field::AttributeLow | Field::AttributeHigh);
        assert!(!(count && range), "one or the other");
        assert!(!(count || range) || self.pool() == Pool::Object, "an object's");
        count || range
    }

    /// The pool whose records hold the field.
    fn pool(self) -> Pool {
        use Field as F;
        let pool = match self {
            F::Active | F::Looping | F::HoldSeconds | F::Cinematic => Pool::Trigger,
            F::ConditionKind
            | F::ConditionObject
            | F::Players
            | F::Attribute
            | F::Comparison
            | F::Value
            | F::ComparePlayers
            | F::OtherPlayers
            | F::OtherAttribute
            | F::EpochOrTech
            | F::ConditionTrigger
            | F::TestActive
            | F::TestFired
            | F::Stance
            | F::TestDifficulty
            | F::Difficulty
            | F::TestWindow
            | F::WindowStart
            | F::WindowEnd
            | F::TestHour
            | F::HourBound => Pool::Condition,
            F::Owner
            | F::TypeFilter
            | F::UnitType
            | F::CountMin
            | F::CountMax
            | F::Dynamic
            | F::Frozen
            | F::RelationTest
            | F::RelationPlayers
            | F::GoalTest
            | F::GoalType
            | F::SelectedByTest
            | F::SelectedByPlayers
            | F::ProximityTest
            | F::ProximityMode
            | F::ProximityObject
            | F::AttributeTest
            | F::TestedAttribute
            | F::AttributeLow
            | F::AttributeHigh
            | F::AttributeFlag
            | F::AreaTest
            | F::ObjectArea
            | F::Parent => Pool::Object,
            F::XMin | F::YMin | F::XMax | F::YMax | F::AreaKind => Pool::Area,
            _ => Pool::Effect,
        };
        assert!(pool.slot() < 5, "one of the pools");
        assert!(self != F::Category || pool == Pool::Effect, "an effect's category");
        pool
    }

    /// The field's caption and how it steps; an effect's kind depends on its category.
    fn spec(self, category: u32, kind: u32) -> (&'static str, Kind) {
        use Field as F;
        use Kind as K;
        let spec = match self {
            F::Active => ("Trigger Is On", K::Toggle),
            F::Looping => ("Looping", K::Toggle),
            F::Cinematic => ("Include In Cinematic", K::Toggle),
            F::HoldSeconds => ("Conditions True For (s)", K::Number(3600, 1)),
            F::ConditionKind => ("Type Of Condition", K::Names(&CONDITION_KINDS)),
            F::ConditionObject | F::EffectObject => ("Object", K::Reference(Pool::Object)),
            F::Players | F::EffectPlayers => ("Player", K::Players),
            F::Attribute | F::OtherAttribute => ("Attribute", K::Names(&combos::ATTRIBUTES)),
            F::Comparison => ("Compare", K::Names(&COMPARISONS)),
            F::Value => ("Amount", K::Number(1 << 24, 50)),
            F::ComparePlayers => ("Use Player Attribute", K::Toggle),
            F::OtherPlayers | F::EffectOtherPlayers => ("Towards", K::Players),
            F::EpochOrTech => ("Technology", K::Lines(combos::Which::Research)),
            F::ConditionTrigger | F::EffectTrigger => ("The Trigger", K::Reference(Pool::Trigger)),
            F::TestActive => ("Is On", K::Toggle),
            F::TestFired => ("Has Fired", K::Toggle),
            F::Stance | F::EffectStance => ("Stance", K::Names(&STANCES)),
            F::TestDifficulty => ("Test Difficulty", K::Toggle),
            // The Game condition's difficulty is a combo box of Easy, Medium and Hard (strings
            // 0x73e1 to 0x73e3, `EESETSCTGame::ShowControls` 0056fdc1).
            F::Difficulty => ("Difficulty Level at", K::Names(&DIFFICULTIES)),
            F::TestWindow => ("Test Elapsed Time", K::Toggle),
            F::WindowStart => ("From (s)", K::Number(1 << 20, 10)),
            F::WindowEnd => ("To (s)", K::Number(1 << 20, 10)),
            F::TestHour => ("Test Hour", K::Toggle),
            // A slider of 0 to 23 (`PTR_00823ebc(0, 0x17)` in 0056fdc1).
            F::HourBound => ("Hour is at least", K::Number(23, 1)),
            F::Category => ("Type Of Effect", K::Names(&CATEGORIES)),
            F::EffectKind => ("Action", K::Names(effect_kinds(category))),
            F::SecondObject => ("To", K::Reference(Pool::Area)),
            F::TargetObject => ("To", K::Reference(Pool::Object)),
            F::Order => ("Action", K::Lines(combos::Which::Order)),
            F::PlaceObject => ("At Object", K::Reference(Pool::Object)),
            F::EffectArea | F::ObjectArea => ("Area", K::Reference(Pool::Area)),
            // String 0x76a7 "Use Object" labels the parent combo box (`+0x94`).
            F::Parent => ("Use Object", K::Reference(Pool::Object)),
            F::Duration => ("Duration In Seconds", K::Number(3600, 1)),
            F::MediaPlayers => ("Shown To", K::Players),
            F::Resource => ("Attribute", K::Names(&combos::ATTRIBUTES)),
            F::ResourceOperation => ("Operation", K::Names(&combos::RESOURCE_OPERATIONS)),
            F::ResourceAmount => ("Amount", K::Number(1 << 24, 50)),
            F::Tech => ("Technology", K::Lines(combos::Which::Effect)),
            F::EffectAttribute if kind == 12 => ("Attribute", K::Names(&combos::CLASS_ATTRIBUTES)),
            F::EffectAttribute => ("Attribute", K::Names(&combos::OBJECT_ATTRIBUTES)),
            F::AttributeOperation if kind == 12 => {
                ("Operation", K::Names(&combos::CLASS_OPERATIONS))
            }
            F::AttributeOperation => ("Operation", K::Names(&combos::OBJECT_OPERATIONS)),
            F::AttributeValue => ("Value", K::Number(1 << 24, 10)),
            F::OwnerPlayers => ("New Owner", K::Players),
            F::Behaviour => ("Stance", K::Names(&combos::STANCES)),
            F::GameValue => ("Value", K::Number(255, 1)),
            F::GameValue2 => ("Value 2", K::Number(255, 1)),
            // String 0x7bd4, "Game Speed", labels the slider.
            F::CinematicSpeed => ("Game Speed", K::Info),
            F::Calamity if kind == 3 => ("Graphic Effect", K::Lines(combos::Which::Graphic)),
            F::Calamity => ("Calamity", K::Lines(combos::Which::Calamity)),
            F::AiVariable => ("AI Variable", K::Lines(combos::Which::Variable)),
            F::AiFirstRange => ("Range 1", K::Info),
            F::AiSecondRange => ("Range 2", K::Info),
            F::AiFraction => ("Value", K::Info),
            F::CivilizationPoints => ("Civ Points", K::Number(1 << 16, 10)),
            F::TextSlot => ("Text Object", K::Names(&combos::TEXTS)),
            F::Weather => ("Ambient Weather On", K::Toggle),
            F::Owner => ("Owner", K::Players),
            // Strings 0x503a "Family" and 0x7667 "Class" label the two combo boxes (0057ed81).
            F::TypeFilter => ("Family", K::Lines(combos::Which::Filter)),
            F::UnitType => ("Class", K::Lines(combos::Which::Class)),
            F::CountMin => ("Min", K::Number(1 << 16, 1)),
            F::CountMax => ("Max", K::Number(1 << 16, 1)),
            F::Dynamic => ("Dynamic", K::Toggle),
            // The radio button "Select On Map" (string 0x7664) against "Object Specification".
            F::Frozen => ("Select On Map", K::Toggle),
            // The tests' captions are the check boxes' strings (0x766d, 0x766e, 0x766f, 0x7670).
            // The constructor (`EESETSObject::EESETSObject` 0057ed81) gives the proximity box
            // (`+0x88`) no caption at all (it passes the empty global 008cf49c), its mode and
            // object combo boxes and the attribute combo none either, and the flag's check box
            // (`param_1[0x2d]`) none, a "%" label (008adb74) standing before it.
            F::RelationTest => ("Visible By", K::Tri),
            F::RelationPlayers => ("  Players", K::Players),
            F::GoalTest => ("Has State", K::Tri),
            F::GoalType => ("  State", K::Lines(combos::Which::Goal)),
            F::SelectedByTest => ("Selected By", K::Tri),
            F::SelectedByPlayers => ("  Players", K::Players),
            F::ProximityTest => ("", K::Tri),
            F::ProximityMode => ("", K::Names(&combos::PROXIMITY_MODES)),
            F::ProximityObject => ("", K::Reference(Pool::Object)),
            F::AttributeTest => ("Has Attribute", K::Tri),
            F::TestedAttribute => ("", K::Lines(combos::Which::Tested)),
            F::AttributeLow => ("Min", K::Number(1 << 24, 10)),
            F::AttributeHigh => ("Max", K::Number(1 << 24, 10)),
            F::AttributeFlag => ("%", K::Toggle),
            F::AreaTest => ("In Area", K::Tri),
            F::XMin => ("Left", K::Number(1024, 1)),
            F::YMin => ("Top", K::Number(1024, 1)),
            F::XMax => ("Right", K::Number(1024, 1)),
            F::YMax => ("Bottom", K::Number(1024, 1)),
            F::AreaKind => ("Select Area Type", K::Names(&AREA_KINDS)),
            _ => effect_page::spec(self, (category, kind)),
        };
        assert!(spec.0.is_empty() || !spec.0.starts_with(' ') || spec.0.len() > 2, "a caption");
        assert!(spec.0.len() < 32, "a short caption");
        spec
    }
}

/// The kinds of an effect's category, by the field the category reads its kind from.
fn effect_kinds(category: u32) -> &'static [&'static str] {
    let kinds: &'static [&'static str] = match category {
        1 => &OBJECT_KINDS,
        2 => &PLAYER_KINDS,
        3 => &TRIGGER_KINDS,
        4 => &MEDIA_KINDS,
        5 => &GAME_KINDS,
        6 => &AI_KINDS,
        _ => &["<NONE>"],
    };
    assert!(!kinds.is_empty(), "a kind at least");
    assert!(kinds.len() <= 13, "a short list");
    kinds
}

/// A field's place in a record, by its width.
enum Slot<'s> {
    Word(&'s mut u32),
    Byte(&'s mut u8),
    Float(&'s mut f32),
}

/// What the file keeps below the Class-Attribute combo box's first line: the page shows the
/// stored attribute less 0x14 (`EESETSETSetObjectClassAttribute::WriteControls` 0057dc0e) and
/// the game's attributes 20 to 41 are what it stores (`game::attributes::PORTED_CLASS`), so the
/// shift is 20 for that effect's attribute and 0 for any other field.
const CLASS_ATTRIBUTE_BASE: u32 = 0x14;
const _: () = assert!(CLASS_ATTRIBUTE_BASE == 20, "attributes 20 to 41");

fn class_attribute_shift(lists: &Lists<'_>, at: usize, field: Field) -> u32 {
    let shifted = field == Field::EffectAttribute
        && lists
            .effects
            .get(at)
            .is_some_and(|e| e.words.category == 1 && e.words.object_kind == 12);
    assert!(!shifted || field == Field::EffectAttribute, "only the attribute shifts");
    if shifted { CLASS_ATTRIBUTE_BASE } else { 0 }
}

/// The place of `field` in record `at` of its pool, if both exist.
fn slot<'s>(lists: &'s mut Lists<'_>, at: usize, field: Field) -> Option<Slot<'s>> {
    use Field as F;
    use Slot::{Byte, Float, Word};
    let slot = match field.pool() {
        Pool::Trigger => {
            let t = lists.triggers.get_mut(at)?;
            match field {
                F::Active => Byte(&mut t.active),
                F::Looping => Byte(&mut t.looping),
                F::Cinematic => Byte(&mut t.cinematic),
                _ => Word(&mut t.hold_seconds),
            }
        }
        Pool::Condition => condition_slot(lists.conditions.get_mut(at)?, field)?,
        Pool::Effect => effect_slot(lists.effects.get_mut(at)?, field)?,
        Pool::Object => {
            let o = lists.objects.get_mut(at)?;
            match field {
                F::Owner => Word(&mut o.owner_players),
                F::TypeFilter => Word(&mut o.type_filter),
                F::UnitType => Word(&mut o.unit_type),
                F::CountMin => Word(&mut o.count_min),
                F::CountMax => Word(&mut o.count_max),
                F::Dynamic => Byte(&mut o.dynamic),
                F::Frozen => Byte(&mut o.frozen),
                F::RelationTest => Word(&mut o.relation_test),
                F::RelationPlayers => Word(&mut o.field_58),
                F::GoalTest => Word(&mut o.goal_test),
                F::GoalType => Word(&mut o.goal_type),
                F::SelectedByTest => Word(&mut o.visibility_test),
                F::SelectedByPlayers => Word(&mut o.test_players),
                F::ProximityTest => Word(&mut o.proximity_test),
                F::ProximityMode => Word(&mut o.proximity_mode),
                F::ProximityObject => Word(&mut o.proximity_object),
                F::AttributeTest => Word(&mut o.attribute_test),
                F::TestedAttribute => Word(&mut o.attribute),
                F::AttributeLow => Word(&mut o.attribute_low),
                F::AttributeHigh => Word(&mut o.attribute_high),
                F::AttributeFlag => Byte(&mut o.attribute_flag),
                F::AreaTest => Word(&mut o.area_test),
                F::Parent => Word(&mut o.parent),
                _ => Word(&mut o.area),
            }
        }
        Pool::Area => {
            let a = lists.areas.get_mut(at)?;
            match field {
                F::XMin => Float(&mut a.x_min),
                F::YMin => Float(&mut a.y_min),
                F::XMax => Float(&mut a.x_max),
                F::YMax => Float(&mut a.y_max),
                _ => Word(&mut a.kind),
            }
        }
    };
    assert!(at < file::RECORD_COUNT_MAX as usize, "a record of the file");
    assert!(field.pool().slot() < 5, "a pool");
    Some(slot)
}

fn condition_slot<'s>(c: &'s mut file::Condition<'_>, field: Field) -> Option<Slot<'s>> {
    use Field as F;
    use Slot::{Byte, Word};
    let slot = match field {
        F::ConditionKind => Word(&mut c.kind),
        F::ConditionObject => Word(&mut c.object),
        F::Players => Word(&mut c.players),
        F::Attribute => Word(&mut c.attribute),
        F::Comparison => Word(&mut c.comparison),
        F::Value => Word(&mut c.value),
        F::ComparePlayers => Byte(&mut c.compare_players),
        F::OtherPlayers => Word(&mut c.other_players),
        F::OtherAttribute => Word(&mut c.other_attribute),
        F::EpochOrTech => Word(&mut c.epoch_or_tech),
        F::ConditionTrigger => Word(&mut c.trigger),
        F::TestActive => Byte(&mut c.test_active),
        F::TestFired => Byte(&mut c.test_fired),
        F::Stance => Word(&mut c.stance_stored),
        F::TestDifficulty => Byte(&mut c.test_difficulty),
        F::Difficulty => Word(&mut c.difficulty),
        F::TestWindow => Byte(&mut c.test_window),
        F::WindowStart => Word(&mut c.window_start_seconds),
        F::WindowEnd => Word(&mut c.window_end_seconds),
        F::TestHour => Byte(&mut c.test_hour),
        F::HourBound => Word(&mut c.hour_bound),
        _ => return None,
    };
    assert!(field.pool() == Pool::Condition, "a condition's field");
    assert!(c.stance <= 1, "the loader's clamp");
    Some(slot)
}

fn effect_slot<'s>(e: &'s mut file::Effect<'_>, field: Field) -> Option<Slot<'s>> {
    use Field as F;
    use Slot::{Byte, Word};
    assert!(field.pool() == Pool::Effect, "an effect's field");
    assert!(e.words.player_kind <= 11, "the loader's mapping");
    let w = &mut e.words;
    let slot = match field {
        F::Category => Word(&mut w.category),
        F::EffectKind => match w.category {
            1 => Word(&mut w.object_kind),
            2 => Word(&mut w.player_kind_stored),
            3 => Word(&mut w.trigger_kind),
            4 => Word(&mut w.media_kind),
            5 => Word(&mut w.game_kind),
            6 => Word(&mut e.ai_kind),
            _ => return None,
        },
        F::EffectPlayers => Word(&mut w.players),
        F::EffectOtherPlayers => Word(&mut w.other_players),
        F::EffectObject => Word(&mut w.object),
        F::SecondObject => Word(&mut w.to_area),
        F::TargetObject => Word(&mut w.toward_object),
        F::Order => Word(&mut w.field_160),
        F::PlaceObject => Word(&mut w.place_object),
        F::EffectArea => Word(&mut w.area),
        F::EffectTrigger => Word(&mut w.trigger),
        F::Duration => Word(&mut e.duration_seconds),
        F::MediaPlayers => Word(&mut w.media_players),
        F::EffectStance => Word(&mut w.stance),
        F::Resource => Word(&mut w.resource),
        F::ResourceOperation => Word(&mut w.resource_operation),
        F::ResourceAmount => Word(&mut w.resource_amount),
        F::Tech => Word(&mut w.tech_id),
        F::EffectAttribute => Word(&mut w.attribute),
        F::AttributeOperation => Word(&mut w.attribute_operation),
        F::AttributeValue => Word(&mut w.attribute_value),
        F::OwnerPlayers => Word(&mut w.owner_players),
        F::Behaviour => Word(&mut w.behaviour_kind),
        F::GameValue => Word(&mut w.game_value),
        F::GameValue2 => Word(&mut w.game_value_2),
        F::CinematicSpeed => Word(&mut w.game_value),
        F::Calamity => Word(&mut w.calamity_or_graphic),
        F::AiVariable => Word(&mut e.field_e8),
        F::CivilizationPoints => Word(&mut w.civilization_points),
        F::TextSlot => Word(&mut w.text_slot),
        F::Weather | F::AiOn => Byte(&mut e.flags.weather),
        F::ClearText => Byte(&mut e.flags.clear_text),
        F::PlaceAtArea => Byte(&mut e.flags.flare_at_object),
        F::LookAtArea => Byte(&mut e.flags.flag_189),
        F::LookArea => Word(&mut e.ai_area),
        F::LookObject => Word(&mut e.ai_object),
        F::GameAtArea => Byte(&mut e.flags.game_at_area),
        F::GameArea => Word(&mut w.game_area),
        F::GameObject => Word(&mut w.game_object),
        F::FirstBox => Byte(&mut e.flags.flag_18a),
        F::SecondBox => Byte(&mut e.flags.flag_18b),
        F::AiAdd => Byte(&mut e.flags.flag_18c),
        F::ScrollSpeed | F::FavoriteLand | F::AiFirstRange => Word(&mut e.field_114),
        F::Zoom | F::FavoriteSea | F::AiSecondRange => Word(&mut e.field_118),
        F::UsePercent => Byte(&mut e.flags.snap_facing),
        F::TechAdd => Byte(&mut e.flags.tech_mode),
        F::AiToggle => Word(&mut e.field_ec),
        F::FavoriteAir => Word(&mut w.object),
        _ => return None,
    };
    Some(slot)
}

/// The value of `field` in record `at`, if it has one.
fn value(lists: &mut Lists<'_>, at: usize, field: Field) -> Option<u32> {
    let shifted = class_attribute_shift(lists, at, field);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "tile units")]
    let value = match slot(lists, at, field)? {
        Slot::Word(word) => word.saturating_sub(shifted),
        Slot::Byte(byte) => u32::from(*byte),
        Slot::Float(float) => float.max(0.0) as u32,
    };
    assert!(at < file::RECORD_COUNT_MAX as usize, "a record");
    assert!(field.pool().slot() < 5, "a pool");
    Some(value)
}

/// Steps `field` of record `at` by `delta` presses (a toggle flips), within its kind's range,
/// keeping the loader's views of the stance and the player kind in step with what is stored;
/// whether it changed.
fn step_field(
    lists: &mut Lists<'_>,
    at: usize,
    field: Field,
    delta: i32,
    techs: &TechLists,
) -> bool {
    if field == Field::AiFraction {
        return step_fraction(lists, at, delta, techs);
    }
    if field.is_slider() {
        let Some(thumb) = slide(lists, at, field, (techs, &Choice::default())) else {
            return false;
        };
        let Some(now) = value(lists, at, field) else { return false };
        let next = thumb.at.saturating_add(delta).clamp(thumb.low, thumb.high);
        return delta != 0 && apply_field(lists, at, field, (now, word(next)));
    }
    let category = lists.effects.get(at).map_or(0, |e| e.words.category);
    let (_, kind) = field.spec(category, effect_kind(lists, at));
    let ends = |pool: Pool, l: &Lists<'_>| l.count(pool) + pool.built_in();
    let Some(now) = value(lists, at, field) else { return false };
    let stepped = |step: u32, end: u32| -> u32 {
        let next = i64::from(now) + i64::from(delta) * i64::from(step);
        u32::try_from(next.clamp(0, i64::from(end))).unwrap_or(0)
    };
    let wrapped = |count: u32| {
        u32::try_from((i64::from(now) + i64::from(delta)).rem_euclid(i64::from(count.max(1))))
            .unwrap_or(0)
    };
    let next = match kind {
        // A radio button already chosen does nothing (`UIRadioButton` `Check` 10079670).
        Kind::Toggle if delta == 0 => now,
        Kind::Toggle => u32::from(now == 0),
        Kind::Tri => wrapped(3),
        Kind::Number(max, step) => stepped(step, max),
        Kind::Players => step_spec(now, delta, player_mask(lists, at, field)),
        Kind::Reference(pool) => wrapped(ends(pool, lists)),
        Kind::Names(names) => wrapped(u32::try_from(names.len()).unwrap_or(1)),
        Kind::Lines(which) => step_tech(techs.lines(which), now, delta),
        Kind::Info => return false,
    };
    let changed = apply_field(lists, at, field, (now, next));
    if changed && field == Field::AiVariable {
        effect_page::start_sliders(lists, at, techs);
    }
    changed
}

/// A slider's position as the word the effect keeps, and back.
#[allow(clippy::cast_sign_loss, reason = "the same 32 bits")]
fn word(position: i32) -> u32 {
    position as u32
}

#[allow(clippy::cast_possible_wrap, reason = "the same 32 bits")]
fn position(word: u32) -> i32 {
    word as i32
}

/// Writes `next` into `field` of record `at`, which holds `now`, keeping the loader's views of
/// the stance and the player kind in step; whether it changed.
fn apply_field(lists: &mut Lists<'_>, at: usize, field: Field, (now, next): (u32, u32)) -> bool {
    if next == now {
        return false;
    }
    let shifted = class_attribute_shift(lists, at, field);
    let window = lists.conditions.get(at).map(|c| (c.window_start_seconds, c.window_end_seconds));
    match slot(lists, at, field) {
        Some(Slot::Word(word)) => *word = next + shifted,
        Some(Slot::Byte(byte)) => *byte = u8::try_from(next).unwrap_or(1),
        #[allow(clippy::cast_precision_loss, reason = "tile units")]
        Some(Slot::Float(float)) => *float = next as f32,
        None => return false,
    }
    if let Some(c) = lists.conditions.get_mut(at).filter(|_| field == Field::Stance) {
        c.stance = c.stance_stored.min(1);
    }
    if let Some(e) = lists.effects.get_mut(at).filter(|e| e.words.category == 2) {
        e.words.player_kind = e.words.player_kind_stored.min(11);
    }
    if let Some(c) = lists.conditions.get_mut(at).filter(|_| field.is_window()) {
        // `EESETSCTGame::ReadControls` 0056fbff reads both boxes and keeps the start from
        // passing the end: it sets the start, lifts the end to it, sets the end, and lowers the
        // start to it, so the start ends as the lesser of the two and the end as typed.
        c.window_start_seconds = c.window_start_seconds.min(c.window_end_seconds);
        assert!(c.window_start_seconds <= c.window_end_seconds, "the start within the end");
        return window != Some((c.window_start_seconds, c.window_end_seconds));
    }
    let corner = matches!(field, Field::XMin | Field::YMin | Field::XMax | Field::YMax);
    if let Some(area) = lists.areas.get_mut(at).filter(|_| corner) {
        area.flag_68 = 1;
    }
    if let Some(o) = lists.objects.get_mut(at).filter(|_| field.is_range()) {
        // `EESETSObject::UpdateDataFromControls` 00581e3b writes the Min box's number into the
        // Max box when that holds less, for the counts and for the attribute's range, before it
        // reads either: a Max typed below Min comes back as Min.
        let held = if matches!(field, Field::CountMin | Field::CountMax) {
            o.count_max = o.count_max.max(o.count_min);
            if field == Field::CountMin { o.count_min } else { o.count_max }
        } else {
            o.attribute_high = o.attribute_high.max(o.attribute_low);
            if field == Field::AttributeLow { o.attribute_low } else { o.attribute_high }
        };
        assert!(held >= next, "only Max is raised");
        return held != now;
    }
    if field == Field::Parent {
        // A parent that would close a loop is refused and set to none, as `SetParent` does.
        return lists.set_parent(at, next) || now != 0;
    }
    assert!(next != now, "a change");
    assert_eq!(value(lists, at, field), Some(next), "set");
    true
}

/// [`combo_lines`] with a player combo box's players cut to those the scenario has.
fn listed_lines(
    lists: &mut Lists<'_>,
    (at, field): (usize, Field),
    (choice, techs): (&Choice, &TechLists),
) -> Option<Vec<(u32, String)>> {
    let mut lines = combo_lines(lists, at, field, techs)?;
    let category = lists.effects.get(at).map_or(0, |e| e.words.category);
    let kind = field.spec(category, effect_kind(lists, at)).1;
    if matches!(kind, Kind::Players) && choice.players > 0 {
        lines.retain(|(spec, _)| *spec <= 6 + choice.players);
    }
    assert!(lines.len() < 1 << 16, "a list of lines");
    assert!(choice.players <= PLAYER_SPEC_MAX - 6, "the scenario's players");
    Some(lines)
}

/// The lines of the combo box `field` of record `at` lists, each with the value the record
/// holds for it; none for a field that is not a combo box.
fn combo_lines(
    lists: &mut Lists<'_>,
    at: usize,
    field: Field,
    techs: &TechLists,
) -> Option<Vec<(u32, String)>> {
    if matches!(field, Field::GroupAdd | Field::GroupRemove) {
        return effect_page::group_lines(lists, at, field);
    }
    let category = lists.effects.get(at).map_or(0, |e| e.words.category);
    let (_, kind) = field.spec(category, effect_kind(lists, at));
    let now = value(lists, at, field)?;
    let mut found: Vec<(u32, String)> = match kind {
        Kind::Names(names) => {
            (0u32..).zip(names.iter()).map(|(i, n)| (i, (*n).to_owned())).collect()
        }
        Kind::Players => {
            offered(player_mask(lists, at, field)).map(|s| (s, player_spec(s))).collect()
        }
        Kind::Reference(pool) => {
            let ends = lists.count(pool) + pool.built_in();
            (0..ends).map(|i| (i, clip(&lists.listed_name(pool, i)))).collect()
        }
        Kind::Lines(which) => techs.lines(which).iter().map(|l| (l.id, clip(&l.name))).collect(),
        Kind::Toggle | Kind::Tri | Kind::Number(..) | Kind::Info => return None,
    };
    if now == u32::MAX && matches!(kind, Kind::Reference(_)) {
        found.insert(0, (u32::MAX, "<NONE>".to_owned()));
    }
    assert!(found.len() < 1 << 16, "a list of lines");
    Some(found)
}

/// A statement combo box's lines, each `(value, text)`, and the value the entry holds.
type ReferenceLines = (Vec<(u32, String)>, u32);

/// The lines of the combo box of statement entry `row` of trigger `at`, as `(value, text)`,
/// with the value the entry holds: every condition or effect the scenario lists, the built-in
/// ones first (`FUN_00586097` fills the boxes from the scenario manager's lists in order), or
/// with `operator` And and Or (the operator boxes' own lines).
pub(super) fn reference_lines(
    lists: &Lists<'_>,
    (at, side, row): (u32, Statement, u32),
    operator: bool,
) -> Option<ReferenceLines> {
    let (t, row) = (at as usize, row as usize);
    let (link, held, pool) = match side {
        Statement::If => {
            let r = lists.ifs.get(t)?.get(row)?;
            (r.link, r.condition, Pool::Condition)
        }
        Statement::Then => {
            let r = lists.thens.get(t)?.get(row)?;
            (r.link, r.effect, Pool::Effect)
        }
    };
    if operator {
        // The constructor lists only And and Or (0x76b6, 0x76b7); End (0x76bd) is the text
        // `ShowOperator` 00586adf shows for the link 0, selecting no line.
        let lines = [(1, "And"), (2, "Or")].map(|(i, n)| (i, n.to_owned()));
        return Some((lines.to_vec(), link));
    }
    let ends = lists.count(pool) + pool.built_in();
    let lines: Vec<(u32, String)> = (0..ends).map(|i| (i, clip(&lists.name(pool, i)))).collect();
    assert!(lines.len() < 1 << 16, "a list of lines");
    Some((lines, held))
}

/// Sets the combo box `field` of record `at` to `chosen`, one of its lines' values; whether it
/// changed.
fn choose_line(
    lists: &mut Lists<'_>,
    at: usize,
    field: Field,
    (chosen, techs): (u32, &TechLists),
) -> bool {
    if matches!(field, Field::GroupAdd | Field::GroupRemove) {
        return effect_page::move_object(lists, at, field, chosen);
    }
    let Some(now) = value(lists, at, field) else { return false };
    let listed = combo_lines(lists, at, field, techs)
        .is_some_and(|lines| lines.iter().any(|(v, _)| *v == chosen));
    let changed = listed && apply_field(lists, at, field, (now, chosen));
    if changed && field == Field::AiVariable {
        effect_page::start_sliders(lists, at, techs);
    }
    assert!(!changed || chosen != now, "a change is a different line");
    assert!(!changed || value(lists, at, field) == Some(chosen) || field == Field::Parent);
    changed
}

/// Puts the first line of its list into each field shown of record `at` that holds a value its
/// list lacks: the original's combo boxes open such a record on their first line (the
/// `WriteControls` of the forms, such as 0040f94d and 0057b1ea, and 005822ec for an object),
/// and `CommitCurrentPanel` 0056cc40 reads every control back into the record.
fn settle(lists: &mut Lists<'_>, (pool, at): (Pool, usize), techs: &TechLists) {
    let mut fields: Vec<Field> = rows(lists, (pool, at), techs).into_iter().flatten().collect();
    if pool == Pool::Object {
        fields.extend(object_page::fields());
    }
    assert!(fields.len() <= 48, "a form's fields");
    for field in fields {
        let category = lists.effects.get(at).map_or(0, |e| e.words.category);
        let Kind::Lines(which) = field.spec(category, effect_kind(lists, at)).1 else { continue };
        let Some(now) = value(lists, at, field) else { continue };
        let lines = techs.lines(which);
        let Some(first) = lines.first().filter(|_| lines.iter().all(|l| l.id != now)) else {
            continue;
        };
        apply_field(lists, at, field, (now, first.id));
        assert_eq!(value(lists, at, field), Some(first.id), "a line of the list");
    }
}

/// Sets the number field `field` of record `at` to the digits `typed`, held to the field's
/// largest; whether it changed. Nothing typed, or a field that is no number, changes nothing.
fn set_number(lists: &mut Lists<'_>, at: usize, field: Field, typed: &str) -> bool {
    let category = lists.effects.get(at).map_or(0, |e| e.words.category);
    let Kind::Number(max, _) = field.spec(category, effect_kind(lists, at)).1 else {
        return false;
    };
    let Ok(parsed) = typed.trim().parse::<u64>() else { return false };
    let Some(now) = value(lists, at, field) else { return false };
    let next = u32::try_from(parsed.min(u64::from(max))).unwrap_or(max);
    assert!(next <= max, "held to the largest");
    apply_field(lists, at, field, (now, next))
}

/// The Set AI Variable effect `at`'s slider groups, for the attribute it holds.
fn ai_ranges<'t>(
    lists: &Lists<'_>,
    at: usize,
    techs: &'t TechLists,
) -> Option<&'t super::ai_ranges::Ranges> {
    let attribute = lists.effects.get(at)?.field_e8;
    techs.ranges.iter().find(|r| r.attribute == attribute)
}

/// Steps the third slider by `delta` positions, held to its range; the effect then stores the
/// position over the divisor, as `ReadControls` 0057c8e6 does. Whether it changed.
fn step_fraction(lists: &mut Lists<'_>, at: usize, delta: i32, techs: &TechLists) -> bool {
    let Some(ranges) = ai_ranges(lists, at, techs) else { return false };
    let Some(group) = ranges.groups[2].as_ref() else { return false };
    let (low, high) = (group.minimum.min(group.maximum), group.minimum.max(group.maximum));
    let divisor = ranges.divisor;
    let Some(effect) = lists.effects.get_mut(at) else { return false };
    let now = ranges.third_position(effect.ai_fraction).unwrap_or(low);
    let next = now.saturating_add(delta).clamp(low, high);
    if next == now {
        return false;
    }
    effect.ai_fraction = next as f32 / divisor as f32;
    assert!((low..=high).contains(&next), "inside the slider's range");
    assert_eq!(ranges.third_position(effect.ai_fraction), Some(next), "the position reads back");
    true
}

/// The rows the form shows for record `at` of `pool`: fields, and the strings typed.
fn rows(
    lists: &Lists<'_>,
    (pool, at): (Pool, usize),
    techs: &TechLists,
) -> Vec<Result<Field, Text>> {
    use Field as F;
    let mut rows = vec![Err(Text::Name)];
    match pool {
        Pool::Trigger => rows.extend([F::Active, F::Looping, F::HoldSeconds, F::Cinematic].map(Ok)),
        Pool::Condition => {
            let Some(c) = lists.conditions.get(at) else { return rows };
            rows.push(Ok(F::ConditionKind));
            let fields: &[Field] = match c.kind {
                1 => &[F::ConditionObject],
                2 if c.compare_players != 0 => &[
                    F::Players,
                    F::Attribute,
                    F::Comparison,
                    F::ComparePlayers,
                    F::OtherPlayers,
                    F::OtherAttribute,
                ],
                2 => &[F::Players, F::Attribute, F::Comparison, F::ComparePlayers, F::Value],
                3 => &[F::Players, F::EpochOrTech],
                4 => &[F::ConditionTrigger, F::TestActive, F::TestFired],
                5 => &[F::Players, F::OtherPlayers, F::Stance],
                6 => &[
                    F::TestDifficulty,
                    F::Difficulty,
                    F::TestWindow,
                    F::WindowStart,
                    F::WindowEnd,
                    F::TestHour,
                    F::HourBound,
                ],
                7 => &[F::Players],
                _ => &[],
            };
            rows.extend(fields.iter().copied().map(Ok));
            if c.kind == 7 {
                rows.push(Err(Text::Chat));
            }
        }
        Pool::Effect => effect_page::rows(lists, at, techs, &mut rows),
        Pool::Object => rows.extend(
            [
                F::Owner,
                F::TypeFilter,
                F::UnitType,
                F::CountMin,
                F::CountMax,
                F::Dynamic,
                F::Frozen,
                F::Parent,
            ]
            .map(Ok),
        ),
        Pool::Area => rows.extend([F::XMin, F::YMin, F::XMax, F::YMax, F::AreaKind].map(Ok)),
    }
    assert!(rows.first() == Some(&Err(Text::Name)), "the name first");
    assert!(rows.len() <= 24, "a form that fits");
    rows
}

/// The string `text` of record `at` of `pool`.
fn text_of<'a>(lists: &Lists<'a>, pool: Pool, at: usize, text: Text) -> &'a [u8] {
    let found = match (pool, text) {
        (Pool::Trigger, Text::Name) => lists.triggers.get(at).map(|r| r.name),
        (Pool::Trigger, Text::Description) => lists.triggers.get(at).map(|r| r.description),
        (Pool::Condition, Text::Name) => lists.conditions.get(at).map(|r| r.name),
        (Pool::Condition, Text::Chat) => lists.conditions.get(at).map(|r| r.chat_text),
        (Pool::Effect, Text::Name) => lists.effects.get(at).map(|r| r.name),
        (Pool::Effect, Text::Message) => lists.effects.get(at).map(|r| r.texts.message),
        (Pool::Effect, Text::Sound) => lists.effects.get(at).map(|r| r.texts.sound),
        (Pool::Effect, Text::ObjectName) => lists.effects.get(at).map(|r| r.texts.object_name),
        (Pool::Effect, Text::Replacement) => lists.effects.get(at).map(|r| r.texts.replacement),
        (Pool::Object, Text::Name) => lists.objects.get(at).map(|r| r.name),
        (Pool::Area, Text::Name) => lists.areas.get(at).map(|r| r.name),
        _ => None,
    };
    let found = found.unwrap_or_default();
    assert!(found.len() < file::RECORD_COUNT_MAX as usize * 64, "a string of the file");
    assert!(at < file::RECORD_COUNT_MAX as usize, "a record");
    found
}

/// Sets string `text` of record `at` of `pool` to `typed`; whether the record has it.
fn set_text<'a>(lists: &mut Lists<'a>, pool: Pool, at: usize, text: Text, typed: &'a [u8]) -> bool {
    if let (Pool::Object, Text::Name, Some(cut)) = (pool, text, typed.iter().position(|b| *b == 0))
    {
        let (name, exists) = (&typed[..cut], &typed[cut + 1..]);
        return lists.name_object(at, name, exists);
    }
    let target: Option<&mut &'a [u8]> = match (pool, text) {
        (Pool::Trigger, Text::Name) => lists.triggers.get_mut(at).map(|r| &mut r.name),
        (Pool::Trigger, Text::Description) => {
            lists.triggers.get_mut(at).map(|r| &mut r.description)
        }
        (Pool::Condition, Text::Name) => lists.conditions.get_mut(at).map(|r| &mut r.name),
        (Pool::Condition, Text::Chat) => lists.conditions.get_mut(at).map(|r| &mut r.chat_text),
        (Pool::Effect, Text::Name) => lists.effects.get_mut(at).map(|r| &mut r.name),
        (Pool::Effect, Text::Message) => lists.effects.get_mut(at).map(|r| &mut r.texts.message),
        (Pool::Effect, Text::Sound) => lists.effects.get_mut(at).map(|r| &mut r.texts.sound),
        (Pool::Effect, Text::ObjectName) => {
            lists.effects.get_mut(at).map(|r| &mut r.texts.object_name)
        }
        (Pool::Effect, Text::Replacement) => {
            lists.effects.get_mut(at).map(|r| &mut r.texts.replacement)
        }
        (Pool::Object, Text::Name) => lists.objects.get_mut(at).map(|r| &mut r.name),
        (Pool::Area, Text::Name) => lists.areas.get_mut(at).map(|r| &mut r.name),
        _ => None,
    };
    let Some(target) = target else { return false };
    *target = typed;
    assert_eq!(text_of(lists, pool, at, text), typed, "set");
    assert!(typed.len() < scenario::STRING_BYTES_MAX as usize, "a string the file takes");
    true
}

fn text_caption(text: Text) -> &'static str {
    let caption = match text {
        Text::Name => "Name",
        Text::Chat => "Chat Text",
        Text::Message => "Message",
        Text::Sound => "File Name",
        Text::ObjectName => "Name Units",
        Text::Replacement => "New Text",
        Text::Description => "Description",
        Text::Delay(_) => "Delay",
        Text::Number(_) => "Value",
    };
    assert!(!caption.is_empty(), "a caption");
    assert!(caption.len() < 16, "short");
    caption
}

/// The camera's zoom label for its slider's place: the place less 51, six of them named
/// (`UIESliderChange::AddString`, in 0057bce0). The original writes the place less 10 until the
/// slider first moves or loads another value, which the port leaves out [port].
fn zoom_label(place: i32) -> String {
    let zoom = place.saturating_sub(51);
    match zoom {
        -51 => "Current".to_owned(),
        -50 => "HighPitch".to_owned(),
        -1 => "LowPitch".to_owned(),
        0 => "None".to_owned(),
        1 => "Close In".to_owned(),
        50 => "UpFarBack".to_owned(),
        _ => zoom.to_string(),
    }
}

/// A field's value as the form shows it.
fn shown(lists: &mut Lists<'_>, at: usize, field: Field, techs: &TechLists) -> String {
    match field {
        // The value labels the sliders' listeners write.
        Field::AiFirstRange | Field::AiSecondRange | Field::ScrollSpeed => {
            let now = value(lists, at, field).map_or(0, position);
            let dialogue = lists.effects.get(at).is_some_and(|e| e.words.category == 4);
            // The dialogue's first two places have names (00577855: 0x76fe and 0x505d), and
            // three of the camera's (0057bce0: 0x505d, 0x77c1 and 0x77c0).
            return match (field, now) {
                (Field::ScrollSpeed, -1) if dialogue => "Off".to_owned(),
                (Field::ScrollSpeed, 0) => "Snap".to_owned(),
                (Field::ScrollSpeed, 1) if !dialogue => "Fast".to_owned(),
                (Field::ScrollSpeed, 100) if !dialogue => "Slow".to_owned(),
                _ => now.to_string(),
            };
        }
        Field::Zoom => {
            return zoom_label(value(lists, at, field).map_or(0, position));
        }
        Field::GroupAdd | Field::GroupRemove => {
            let held = effect_page::group_lines(lists, at, field).map_or(0, |lines| lines.len());
            return format!("({held})");
        }
        Field::AiFraction => {
            let ranges = ai_ranges(lists, at, techs);
            let fraction = lists.effects.get(at).map_or(0.0, |e| e.ai_fraction);
            let position = ranges.and_then(|r| r.third_position(fraction));
            let label = ranges.zip(position).map(|(r, p)| r.third_label(p));
            return label.unwrap_or_default();
        }
        Field::CinematicSpeed => {
            // The label `WriteControls` 00575df4 formats: `"%2.1f"` of (setting + 1) * 0.1.
            let setting = value(lists, at, field).unwrap_or(0);
            return format!("{:.1}", game::triggers::cinematic_speed(setting));
        }
        _ => {}
    }
    let category = lists.effects.get(at).map_or(0, |e| e.words.category);
    let kind = effect_kind(lists, at);
    let Some(now) = value(lists, at, field) else { return String::new() };
    let text = match field.spec(category, kind).1 {
        Kind::Toggle => if now == 0 { "Off" } else { "On" }.to_owned(),
        Kind::Tri => TESTS.get(now as usize).map_or_else(|| now.to_string(), |n| (*n).to_owned()),
        Kind::Number(_, _) => now.to_string(),
        Kind::Players => player_spec(now),
        Kind::Reference(pool) => {
            let name =
                if now == u32::MAX { "<NONE>".to_owned() } else { lists.listed_name(pool, now) };
            clip(&name)
        }
        Kind::Names(names) => {
            names.get(now as usize).map_or_else(|| now.to_string(), |n| (*n).to_owned())
        }
        Kind::Info => String::new(),
        Kind::Lines(which) => techs
            .lines(which)
            .iter()
            .find(|line| line.id == now)
            .or(techs.lines(which).first())
            .map_or_else(|| now.to_string(), |line| clip(&line.name)),
    };
    assert!(text.len() < 256, "a short value");
    assert!(!text.is_empty() || now == 0, "a value shown");
    text
}

/// The tech `delta` lines from `now` in `list`, held at its ends; from a tech the list lacks,
/// its first line (or its last, going back), and `now` when the list is empty.
fn step_tech(list: &[combos::TechLine], now: u32, delta: i32) -> u32 {
    let (Some(first), Some(last)) = (list.first(), list.last()) else { return now };
    let next = match list.iter().position(|line| line.id == now) {
        Some(at) => {
            let at = i64::try_from(at).expect("few") + i64::from(delta);
            let at = at.clamp(0, i64::try_from(list.len()).expect("few") - 1);
            list[usize::try_from(at).expect("in range")].id
        }
        None if delta < 0 => last.id,
        None => first.id,
    };
    assert!(list.iter().any(|line| line.id == next), "a line of the list");
    next
}

/// The kind of effect `at`, as its category reads it (0 for a record that is no effect).
fn effect_kind(lists: &Lists<'_>, at: usize) -> u32 {
    let Some(e) = lists.effects.get(at) else { return 0 };
    let w = &e.words;
    match w.category {
        1 => w.object_kind,
        2 => w.player_kind,
        3 => w.trigger_kind,
        4 => w.media_kind,
        5 => w.game_kind,
        _ => e.ai_kind,
    }
}

/// The specs a player combo box offers (`EESETSUICBPlayer::FillList` 00586dde): spec `i` for
/// each bit `1 << i` of `mask` below 0x80, then with 0x80 the players, specs 7 on.
fn offered(mask: u8) -> impl Iterator<Item = u32> {
    let last = if mask & 0x80 != 0 { PLAYER_SPEC_MAX } else { 6 };
    let players = 7..last + 1;
    (0..7).filter(move |bit| mask & (1 << bit) != 0).chain(players)
}

/// The spec `delta` lines from `now` among those `mask` offers, held at the list's ends; from a
/// spec the list lacks, the next offered one that way.
fn step_spec(now: u32, delta: i32, mask: u8) -> u32 {
    let specs: Vec<u32> = offered(mask).collect();
    let Some(&first) = specs.first() else { return now };
    let at = specs.iter().position(|s| *s == now);
    let count = i64::try_from(specs.len()).expect("few");
    let at = match at {
        Some(at) => i64::try_from(at).expect("few") + i64::from(delta),
        None if delta < 0 => {
            i64::try_from(specs.iter().filter(|s| **s < now).count()).expect("few") - 1
        }
        None => i64::try_from(specs.iter().filter(|s| **s < now).count()).expect("few"),
    };
    assert!(count >= 1, "a line at least");
    let at = usize::try_from(at.clamp(0, i64::try_from(specs.len()).expect("few") - 1))
        .expect("in range");
    let next = specs[at];
    assert!(specs.contains(&next), "an offered spec");
    assert!(first <= next, "within the list");
    next
}

/// The mask each form gives its player combo box (`+0xe0`, read from the forms' `ShowControls`
/// and `EESETSObject::PopulateControls` 00581aad): the conditions' diplomacy, research and
/// resource forms 0xde; the player effects' Diplomacy 0x99, Resource and Technology 0x98, View,
/// Civ Points and Flare 0x88, the others 0x80 (`EESETSETPlayer::ShowControls` 0057a231
/// **[likely: which kinds share that form is not read]**); the AI effects 0x94; a message's
/// players 0x8a; a new owner and an object's owner 0xe7. The chat condition's is not read: it
/// offers every spec.
fn player_mask(lists: &Lists<'_>, at: usize, field: Field) -> u8 {
    use Field as F;
    let effect = lists.effects.get(at).map(|e| (e.words.category, e.words.player_kind));
    let condition = lists.conditions.get(at).map(|c| c.kind);
    let mask = match field {
        F::Players | F::OtherPlayers if matches!(condition, Some(2 | 3 | 5)) => 0xde,
        F::EffectPlayers | F::EffectOtherPlayers => match effect {
            Some((6, _)) => 0x94,
            Some((2, 3)) => 0x99,
            Some((2, 4 | 5)) => 0x98,
            Some((2, 1 | 6 | 11)) => 0x88,
            _ => 0x80,
        },
        F::MediaPlayers => 0x8a,
        F::OwnerPlayers | F::Owner => 0xe7,
        // `EESETSObject::PopulateControls` 00581aad: the relation and goal combos' masks.
        F::RelationPlayers => 0xc6,
        F::SelectedByPlayers => 0x82,
        _ => 0xff,
    };
    assert!(offered(mask).next().is_some(), "a list with a line");
    assert!(field.pool() != Pool::Trigger, "triggers name no player");
    mask
}

/// A player spec as the player combo box words it (`EESETSUICBPlayer::FillList` 00586dde).
fn player_spec(spec: u32) -> String {
    let words = PLAYER_GROUPS
        .get(spec as usize)
        .map_or_else(|| format!("Player {}", spec.saturating_sub(6)), |w| (*w).to_owned());
    assert!(!words.is_empty(), "words");
    assert!(spec <= 6 || words.starts_with("Player"), "a player past the groups");
    words
}

/// `text` cut to what a row shows.
fn clip(text: &str) -> String {
    let clipped: String = text.chars().take(NAME_CHARACTERS).collect();
    assert!(clipped.chars().count() <= NAME_CHARACTERS, "within the row");
    assert!(text.starts_with(&clipped), "a prefix");
    clipped
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    assert!(x + width <= DESIGN.0 && y + height <= DESIGN.1, "on the design");
    assert!(width >= 0.0 && height >= 0.0, "a size");
    Rectangle { left: x, top: y, right: x + width, bottom: y + height }
}

fn button(r: Rectangle, text: &str, press: Press, on: bool) -> Control {
    assert!(r.right > r.left, "a button with width");
    assert!(text.len() < 256, "a caption");
    Control {
        rect: r,
        text: text.to_owned(),
        action: Some(Action::Trigger(press)),
        on,
        swatch: None,
        slider: None,
        widget: Widget::Button,
        side: Side::Middle,
    }
}

/// A control drawn as one of the original's widgets.
fn widget(r: Rectangle, text: &str, press: Press, (widget, on): (Widget, bool)) -> Control {
    assert!(widget != Widget::Button, "a button is made by `button`");
    Control { widget, ..button(r, text, press, on) }
}

fn label(x: f32, y: f32, text: &str) -> Control {
    assert!(x < DESIGN.0 && y < DESIGN.1, "on the design");
    assert!(text.len() < 1024, "a line");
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

/// The slider of a slider field: its range and where the thumb is (`UISlider`). The Set AI
/// Variable's groups take their bounds from the attribute's record (`ShowAttributeRanges`
/// 0057d409, the thumb starting at the minimum); the third reads its position from the effect's
/// fraction, the first two from its whole numbers; the start cinematic's speed is 0 to 29.
fn slide(
    lists: &mut Lists<'_>,
    at: usize,
    field: Field,
    (techs, _): (&TechLists, &Choice),
) -> Option<Slider> {
    let group = |g: usize| -> Option<(i32, i32)> {
        let found = ai_ranges(lists, at, techs)?.groups[g].as_ref()?;
        Some((found.minimum.min(found.maximum), found.maximum.max(found.minimum)))
    };
    let slider = match field {
        Field::AiFirstRange | Field::AiSecondRange => {
            let (low, high) = group(usize::from(field == Field::AiSecondRange))?;
            let at = position(value(lists, at, field)?).clamp(low, high);
            Slider { low, high, at }
        }
        // 0057bce0's two, and the dialogue's (00577233), whose word is its place of 0 to 11
        // less one (`ReadControls` 00576fd4).
        Field::ScrollSpeed | Field::Zoom => {
            let dialogue = lists.effects.get(at)?.words.category == 4;
            let (low, high) = match (field, dialogue) {
                (Field::Zoom, _) => (0, 0x65),
                (_, true) => (-1, 10),
                _ => (0, 100),
            };
            let at = position(value(lists, at, field)?).clamp(low, high);
            Slider { low, high, at }
        }
        Field::AiFraction => {
            let (low, high) = group(2)?;
            let fraction = lists.effects.get(at)?.ai_fraction;
            let at = ai_ranges(lists, at, techs)?.third_position(fraction).unwrap_or(low);
            Slider { low, high, at }
        }
        Field::CinematicSpeed => {
            let now = value(lists, at, field)?;
            Slider { low: 0, high: 29, at: i32::try_from(now).unwrap_or(0).clamp(0, 29) }
        }
        // The hour's, `UISlider::SetRange(0, 0x17)` in 0056fdc1 and 0057554c.
        Field::HourBound | Field::GameValue => {
            let now = value(lists, at, field)?;
            Slider { low: 0, high: 23, at: i32::try_from(now).unwrap_or(0).clamp(0, 23) }
        }
        _ => return None,
    };
    assert!(slider.low < slider.high, "a range to slide over");
    assert!((slider.low..=slider.high).contains(&slider.at), "the thumb inside it");
    Some(slider)
}

/// The tab's controls for the chunk `body` (none: the scenario has no triggers yet) and what
/// has been chosen, with the pages' `captions`.
pub(super) fn controls(
    body: Option<&[u8]>,
    choice: &Choice,
    captions: &[String; 5],
    (techs, unit_name): (&TechLists, &dyn Fn(u32) -> Option<String>),
) -> Vec<Control> {
    let mut all = Vec::new();
    for (at, (pool, _, _)) in POOLS.iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "five pages")]
        let r = rect(4.0 + at as f32 * 60.0, PAGES_TOP, 59.0, 19.0);
        all.push(button(r, &captions[at], Press::Page(*pool), at == choice.page));
    }
    let empty = super::triggers::empty_chunk();
    let Ok(mut lists) = Lists::read(body.unwrap_or(&empty)) else {
        all.push(label(LEFT, FORM_TOP, "This scenario's triggers are in a format not read."));
        return all;
    };
    record_list::controls(&lists, choice, &mut all);
    let pool = choice.pool();
    let count = lists.listed(pool);
    if count == 0 {
        all.push(label(LEFT, FORM_TOP, "None yet: New makes one."));
        return all;
    }
    let at = choice.picked[pool.slot()].min(count - 1) as usize;
    if pool == Pool::Object {
        let ids: Vec<u32> =
            lists.objects.get(at).map(|o| o.unit_ids.clone().collect()).unwrap_or_default();
        let names = object_name::selected_unit_lines(&ids, unit_name);
        object_page::name_box(&lists, (pool, at), choice, &mut all);
        let shown = object_page::controls(&mut lists, at, (choice, techs), &names, &mut all);
        if let (Some((field, first)), Some(anchor)) = (choice.open, shown) {
            dropdown(&mut lists, (at, field, first), (anchor, choice, techs), &mut all);
        }
        return all;
    }
    if pool == Pool::Trigger {
        object_page::name_box(&lists, (pool, at), choice, &mut all);
        trigger_page::controls(&lists, at, choice, &mut all);
        return all;
    }
    let opened = if pool == Pool::Area {
        area_page::controls(&mut lists, at, (choice, techs), &mut all)
    } else {
        let mut opened = form(&mut lists, (pool, at), (choice, techs), &mut all).1;
        opened = type_page::controls(&mut lists, (pool, at), (choice, techs), &mut all).or(opened);
        if pool == Pool::Effect {
            opened = type_page::sliders(&mut lists, at, (choice, techs), &mut all).or(opened);
        }
        opened
    };
    if let (Some((field, first)), Some(anchor)) = (choice.open, opened) {
        dropdown(&mut lists, (at, field, first), (anchor, choice, techs), &mut all);
    }
    assert!(all.len() >= 5, "the pages at least");
    assert!(at < count as usize, "a record picked");
    all
}

/// How many lines the object page's selected units list shows: its box runs from y 306 to the
/// foot of the count's edit boxes, 437 (0057ed81).
const UNIT_ROWS: u32 = 7;

/// The object page's list box of the units chosen (`+0x48`): a line for each, from the first
/// shown, with scroll buttons at its right when there are more than it shows.
fn selected_units_list(
    names: &[String],
    choice: &Choice,
    ((left, top), width): ((f32, f32), f32),
    all: &mut Vec<Control>,
) {
    let count = u32::try_from(names.len()).unwrap_or(0);
    let mut list = ListBox::new(count, UNIT_ROWS);
    list.set_top(choice.units_top);
    if let Some(line) = choice.units_line {
        list.select(line);
        list.set_top(choice.units_top);
    }
    let bar = if list.scrolls() { BAR } else { 0.0 };
    for row in 0..UNIT_ROWS.min(count) {
        let line = list.top() + row;
        let Some(name) = names.get(line as usize) else { break };
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let r = rect(left, top + row as f32 * LINE, width - bar, LINE);
        let chosen = list.selected() == Some(line);
        all.push(widget(r, &clip(name), Press::UnitLine(line), (Widget::Line, chosen)));
    }
    if list.scrolls() {
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let (half, bar_left) = (UNIT_ROWS as f32 * LINE * 0.5, left + width - bar);
        let up = widget(
            rect(bar_left, top, BAR, half),
            "^",
            Press::ListScroll(-1),
            (Widget::Line, false),
        );
        let down = widget(
            rect(bar_left, top + half, BAR, half),
            "v",
            Press::ListScroll(1),
            (Widget::Line, false),
        );
        all.extend([up, down]);
    }
    assert!(list.top() <= list.count(), "scrolled within the lines");
}

/// The fields of record `at`, three columns from `FORM_TOP`: check boxes for the toggles, edit
/// boxes for the numbers, combo boxes for the lists of lines and steppers for the rest; the
/// form's bottom, and the rectangle of the combo box whose list is open.
fn form(
    lists: &mut Lists<'_>,
    (pool, at): (Pool, usize),
    (choice, techs): (&Choice, &TechLists),
    all: &mut Vec<Control>,
) -> (f32, Option<Rectangle>) {
    if let Some(opened) = sub_screens::controls(lists, (pool, at), (choice, techs), all) {
        return (FORM_TOP, opened);
    }
    let mut opened = None;
    let category = lists.effects.get(at).map_or(0, |e| e.words.category);
    let effect_kind = effect_kind(lists, at);
    let mut y = FORM_TOP;
    let mut column = 0u8;
    for row in rows(lists, (pool, at), techs) {
        // The name and the kind lie at the original's rectangles (`area_page`, `type_page`).
        if type_page::placed(pool, row) {
            continue;
        }
        let x = LEFT + f32::from(column) * PITCH;
        match row {
            Err(text) => {
                // A text takes a whole row, below a field row left part full.
                if column > 0 {
                    y += ROW;
                }
                let typed = choice.typing.as_ref().filter(|(t, _)| *t == text);
                let now = typed.map_or_else(
                    || clip(&super::triggers::latin(text_of(lists, pool, at, text))),
                    |(_, typed)| format!("{typed}_"),
                );
                all.push(label(LEFT, y, text_caption(text)));
                all.push(button(
                    rect(LEFT + 110.0, y, 50.0, 18.0),
                    "Edit",
                    Press::Type(text),
                    typed.is_some(),
                ));
                all.push(label(LEFT + 166.0, y, &now));
                (y, column) = (y + ROW, 0);
            }
            Ok(field) => {
                let (caption, kind) = field.spec(category, effect_kind);
                let value = shown(lists, at, field, techs);
                match kind {
                    Kind::Toggle | Kind::Tri => {
                        let r = rect(x, y, 250.0, 18.0);
                        let on = value == "On";
                        all.push(widget(
                            r,
                            caption,
                            Press::Field(field, 1),
                            (Widget::CheckBox, on),
                        ));
                    }
                    Kind::Number(..) => {
                        all.push(label(x, y, caption));
                        let typed =
                            choice.typing.as_ref().filter(|(t, _)| *t == Text::Number(field));
                        let now = typed.map_or(value, |(_, t)| format!("{t}_"));
                        let r = rect(x + 120.0, y, 100.0, 18.0);
                        let press = Press::Type(Text::Number(field));
                        all.push(widget(r, &now, press, (Widget::EditBox, typed.is_some())));
                    }
                    Kind::Info if slide(lists, at, field, (techs, choice)).is_some() => {
                        all.push(label(x, y, caption));
                        let Some(thumb) = slide(lists, at, field, (techs, choice)) else {
                            continue;
                        };
                        let mut track = button(
                            rect(x + 120.0, y, 80.0, 18.0),
                            "",
                            Press::Slide(field, thumb.at),
                            false,
                        );
                        track.slider = Some(thumb);
                        all.push(track);
                        all.push(label(x + 204.0, y, &value));
                    }
                    Kind::Info => {
                        all.push(label(x, y, caption));
                        let press = |d| Press::Field(field, d);
                        all.push(button(rect(x + 120.0, y, 18.0, 18.0), "-", press(-1), false));
                        all.push(label(x + 142.0, y, &value));
                        all.push(button(rect(x + 232.0, y, 18.0, 18.0), "+", press(1), false));
                    }
                    Kind::Players | Kind::Reference(_) | Kind::Names(_) | Kind::Lines(_) => {
                        all.push(label(x, y, caption));
                        let r = rect(x + 120.0, y, 132.0, 18.0);
                        let open = choice.open.is_some_and(|(open, _)| open == field);
                        opened = opened.or(open.then_some(r));
                        all.push(widget(r, &value, Press::Open(field), (Widget::ComboBox, open)));
                    }
                }
                column = (column + 1) % 3;
                if column == 0 {
                    y += ROW;
                }
            }
        }
    }
    let bottom = if column == 0 { y } else { y + ROW };
    assert!(bottom <= DESIGN.1 - ROW, "the form on the design");
    (bottom, opened)
}

/// How many lines each of the military group's list boxes shows: 90 pixels of 17.
const GROUP_ROWS: u32 = 5;
/// How many lines a combo box's open list shows at once.
pub(super) const COMBO_ROWS: u32 = 8;
/// A list line's height, as the record list's.
const LINE: f32 = 17.0;
/// The scroll buttons' width beside a list.
const BAR: f32 = 18.0;

/// A combo box's open list under (or, near the screen's foot, over) the box `anchor`: a list
/// box of its lines, the line the field holds lit, with scroll buttons when it overflows.
fn dropdown(
    lists: &mut Lists<'_>,
    (at, field, first): (usize, Field, u32),
    (anchor, choice, techs): (Rectangle, &Choice, &TechLists),
    all: &mut Vec<Control>,
) {
    let Some(lines) = listed_lines(lists, (at, field), (choice, techs)) else { return };
    let now = value(lists, at, field);
    assert!(anchor.right >= anchor.left, "a box to open under");
    assert!(lines.len() < 1 << 16, "a list of the form");
    open_lines(&lines, (now, first), anchor, &|line| Press::Choose(field, line), all);
}

/// An open list of `lines` (value, text) under the box `anchor`, the line `now` lit, from line
/// `first`; each line presses `choose` of its value.
fn open_lines(
    lines: &[(u32, String)],
    (now, first): (Option<u32>, u32),
    anchor: Rectangle,
    choose: &dyn Fn(u32) -> Press,
    all: &mut Vec<Control>,
) {
    assert!(anchor.bottom >= anchor.top, "a box to open under");
    let act = |line| Action::Trigger(choose(line));
    let scroll = |by| Action::Trigger(Press::ListScroll(by));
    list_lines(lines, (now, first), anchor, (&act, &scroll), all);
}

/// [`open_lines`] with the actions a line and the two scroll buttons do, for any tab's list.
pub(super) fn list_lines(
    lines: &[(u32, String)],
    (now, first): (Option<u32>, u32),
    anchor: Rectangle,
    (choose, scroll): (&dyn Fn(u32) -> Action, &dyn Fn(i32) -> Action),
    all: &mut Vec<Control>,
) {
    let line_of = |r: Rectangle, text: &str, action: Action, on: bool| Control {
        widget: Widget::Line,
        ..super::panel::button(r, text, action, on)
    };
    let count = u32::try_from(lines.len()).unwrap_or(0);
    let mut list = ListBox::new(count, COMBO_ROWS);
    list.set_top(first);
    let rows = list.page().min(count);
    #[allow(clippy::cast_precision_loss, reason = "a few rows")]
    let height = rows as f32 * LINE;
    let bar = if list.scrolls() { BAR } else { 0.0 };
    let width = anchor.right - anchor.left;
    let top = if anchor.bottom + height <= DESIGN.1 { anchor.bottom } else { anchor.top - height };
    for row in 0..rows {
        let Some((line, name)) = lines.get((list.top() + row) as usize) else { break };
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let r = rect(anchor.left, top + row as f32 * LINE, width - bar, LINE);
        all.push(line_of(r, name, choose(*line), Some(*line) == now));
    }
    if list.scrolls() {
        let (left, half) = (anchor.left + width - bar, height * 0.5);
        let up = line_of(rect(left, top, bar, half), "^", scroll(-1), false);
        let down = line_of(rect(left, top + half, bar, half), "v", scroll(1), false);
        all.extend([up, down]);
    }
    assert!(list.top() <= list.count(), "scrolled within the lines");
    assert!(rows <= COMBO_ROWS, "a page at most");
}

impl Editing {
    /// The object page on Select On Map while the editor's selection changes (0058156a and
    /// 0058158b: the click's and the lasso's actions each end with `FillSelectedUnitList`
    /// 0058281d): the object picked takes the chosen units, `ids` in the order chosen;
    /// a name still in angle brackets (a default) becomes `<` the first unit's class name,
    /// which `name` gives, its number (its id modulo 1000) and "+" when more are chosen `>`
    /// (`object_name::default_name`), or `<` string 0x32c9 `>` with none. The list is the
    /// page's `+0xc`, which `UpdateDataFromControls` 00581e3b writes into the object.
    pub(super) fn use_selection(
        &mut self,
        choice: &Choice,
        ids: &[u32],
        (name, words): (&dyn Fn(u32) -> Option<String>, object_name::Words<'_>),
    ) -> bool {
        if choice.pool() != Pool::Object || self.trigger_count(Pool::Object) == 0 {
            return false;
        }
        let at = choice.picked[Pool::Object.slot()]
            .min(self.trigger_count(Pool::Object).saturating_sub(1));
        let first = ids.first().and_then(|id| Some((name(*id)?, *id)));
        let count = u32::try_from(ids.len()).unwrap_or(u32::MAX);
        let query = object_name::Query::Units {
            first: first.as_ref().map(|(class, id)| (class.as_str(), *id)),
            count,
        };
        // The name is only the default one when the unit's class could be named.
        let named =
            (first.is_some() || ids.is_empty()).then(|| object_name::default_name(&query, words));
        let mut buffer = vec![0u8; ids.len() * 4];
        let encoded: Vec<u8> = {
            let _ = scenario::triggers::UnitIds::encode(ids, &mut buffer);
            buffer.clone()
        };
        let name_bytes = named.map(|n| [&super::triggers::bytes_of(&n)[..], b" Exists"].concat());
        let all = [&encoded[..], name_bytes.as_deref().unwrap_or(&[])].concat();
        let id_bytes = encoded.len();
        let done = self.edit_triggers(
            move |_| all,
            move |lists, typed| {
                let (ids, name) = typed.split_at(id_bytes);
                let Some(object) = lists.objects.get_mut(at as usize) else { return false };
                let default = object.name.first() == Some(&b'<');
                object.unit_ids = scenario::triggers::UnitIds::encode_borrowed(ids);
                object.frozen = 1;
                if default && name.len() > b" Exists".len() {
                    let (bare, exists) = (&name[..name.len() - b" Exists".len()], name);
                    lists.name_object(at as usize, bare, exists);
                }
                true
            },
        );
        assert!(ids.len() <= scenario::triggers::UNIT_ID_COUNT_MAX as usize || !done, "bounded");
        assert!(choice.pool() == Pool::Object, "the object page");
        done
    }

    /// Rebuilds the default name of the object picked from what its record asks for
    /// (`EESETSObject` 0058281d, which `UpdateControlsFromData` ends with), when the name opens
    /// with `<`; the class's line is the filter's (`combos::filter_lines`). Whether the
    /// name changed.
    pub(super) fn rename_default_object(
        &mut self,
        choice: &Choice,
        (techs, unit_name, words): (
            &TechLists,
            &dyn Fn(u32) -> Option<String>,
            object_name::Words<'_>,
        ),
    ) -> bool {
        if choice.pool() != Pool::Object {
            return false;
        }
        let at = choice.picked[Pool::Object.slot()]
            .min(self.trigger_count(Pool::Object).saturating_sub(1)) as usize;
        let unit_lines = techs.lines(combos::Which::Class);
        let filter_lines = techs.lines(combos::Which::Filter);
        let made = |lists: &Lists<'_>| -> Option<String> {
            let object = lists.objects.get(at)?;
            if object.name.first() != Some(&b'<') {
                return None;
            }
            let ids: Vec<u32> = object.unit_ids.clone().collect();
            if object.frozen != 0 {
                let first = ids.first().and_then(|id| Some((unit_name(*id)?, *id)));
                let count = u32::try_from(ids.len()).unwrap_or(u32::MAX);
                let first = first.as_ref().map(|(class, id)| (class.as_str(), *id));
                return Some(object_name::default_name(
                    &object_name::Query::Units { first, count },
                    words,
                ));
            }
            let parent = (object.parent != 0).then(|| lists.name(Pool::Object, object.parent));
            let unit_type = unit_lines.iter().find(|l| l.id == object.unit_type && l.id != 0);
            let class = filter_lines.iter().find(|l| l.id == object.type_filter && l.id != 0);
            let owner = player_spec(object.owner_players);
            let query = object_name::Query::Filters {
                parent: parent.as_deref(),
                unit_type: unit_type.map(|l| l.name.as_str()),
                class: class.map(|l| l.name.as_str()),
                owner: &owner,
                dynamic: object.dynamic != 0,
            };
            Some(object_name::default_name(&query, words))
        };
        let Some(body) = self.triggers.as_deref() else { return false };
        let Some(name) = Lists::read(body).ok().as_ref().and_then(made) else { return false };
        let same = Lists::read(body).ok().is_some_and(|l| {
            l.objects.get(at).is_some_and(|o| super::triggers::latin(o.name) == name)
        });
        if same {
            return false;
        }
        let bytes = [
            &super::triggers::bytes_of(&name)[..],
            b"\0",
            &super::triggers::bytes_of(&name),
            b" Exists",
        ]
        .concat();
        self.edit_triggers(
            move |_| bytes,
            move |lists, typed| {
                let Some(cut) = typed.iter().position(|b| *b == 0) else { return false };
                lists.name_object(at, &typed[..cut], &typed[cut + 1..])
            },
        )
    }

    /// The tile the camera looks at for the area picked (`area_page::center_of`), none while no
    /// area is set (the page shows the label then, not the button).
    pub(super) fn area_center(&self, choice: &Choice) -> Option<(f32, f32)> {
        if choice.pool() != Pool::Area {
            return None;
        }
        let lists = Lists::read(self.triggers.as_deref()?).ok()?;
        let at = (choice.picked[Pool::Area.slot()] as usize).min(lists.areas.len().checked_sub(1)?);
        let (x0, y0, x1, y1) = area_page::place(lists.areas.get(at)?)?;
        assert!(at < lists.areas.len(), "a line of the list");
        assert!(choice.pool() == Pool::Area, "an area");
        Some(area_page::center_of((x0, y0, x1, y1)))
    }

    /// The unit id behind line `line` of the picked object's Selected Units list
    /// (`EESEEObjectUnitSelect::ProcessEvent` 00560115 centres the camera on it): the lines
    /// are the units chosen in order, a unit with no nameable class having none.
    pub(super) fn selected_unit_at(
        &self,
        choice: &Choice,
        line: u32,
        unit_name: &dyn Fn(u32) -> Option<String>,
    ) -> Option<u32> {
        if choice.pool() != Pool::Object {
            return None;
        }
        let lists = Lists::read(self.triggers.as_deref()?).ok()?;
        let at =
            (choice.picked[Pool::Object.slot()] as usize).min(lists.objects.len().checked_sub(1)?);
        let ids: Vec<u32> = lists.objects.get(at)?.unit_ids.clone().collect();
        let named: Vec<u32> = ids.into_iter().filter(|id| unit_name(*id).is_some()).collect();
        let found = named.get(line as usize).copied();
        assert!(found.is_none_or(|id| unit_name(id).is_some()), "a line has a named unit");
        assert!(named.len() <= lists.objects[at].unit_ids.clone().count(), "a line a unit at most");
        found
    }

    /// The pick a press on the map starts for the area picked: a point for a region kind
    /// (1, 2), a drag for a rectangle (0) (`SetAreaMode` 0056dbeb, whose mode `HandleMouse`
    /// 0056dccf reads). None off the area page and without an area.
    pub(super) fn area_pick(&self, choice: &Choice) -> Option<AreaPick> {
        if choice.pool() != Pool::Area {
            return None;
        }
        let lists = Lists::read(self.triggers.as_deref()?).ok()?;
        let at = (choice.picked[Pool::Area.slot()] as usize).min(lists.areas.len().checked_sub(1)?);
        let kind = lists.areas.get(at)?.kind;
        assert!(at < lists.areas.len(), "a line of the list");
        assert!(choice.pool() == Pool::Area, "an area");
        Some(AreaPick { start: None, end: (0, 0), point: kind != 0 })
    }

    /// The place of the area the page shows (`area_page::place`), which the page highlights on
    /// the map (`UpdateControlsFromData` 0056da64, `SetAreaHighlightRectangle`).
    pub(super) fn area_place(&self, choice: &Choice) -> Option<(f32, f32, f32, f32)> {
        if choice.pool() != Pool::Area {
            return None;
        }
        let lists = Lists::read(self.triggers.as_deref()?).ok()?;
        let at = (choice.picked[Pool::Area.slot()] as usize).min(lists.areas.len().checked_sub(1)?);
        let place = area_page::place(lists.areas.get(at)?);
        assert!(place.is_none_or(|p| p.0 <= p.2 && p.1 <= p.3), "corners in order");
        assert!(at < lists.areas.len(), "a line of the list");
        place
    }

    /// The units of the object the page shows, and whether it is on Select On Map: what
    /// `UpdateControlsFromData` 005822ec puts in the editor's selection as it loads the page.
    /// None off the object page.
    pub(super) fn object_units(&self, choice: &Choice) -> Option<(Vec<u32>, bool)> {
        if choice.pool() != Pool::Object {
            return None;
        }
        let lists = Lists::read(self.triggers.as_deref()?).ok()?;
        let at =
            (choice.picked[Pool::Object.slot()] as usize).min(lists.objects.len().checked_sub(1)?);
        let object = lists.objects.get(at)?;
        let ids: Vec<u32> =
            object.unit_ids.clone().filter(|id| self.drawn(*id).is_some()).collect();
        assert!(ids.iter().all(|id| self.ids.contains(id)), "units of the scenario");
        assert!(at < lists.objects.len(), "a line of the list");
        Some((ids, object.frozen != 0))
    }

    /// The area picked takes the tiles `pick` holds, as `UpdateDataFromControls` (slot 9,
    /// 0056d919) writes them: a drag the rectangle and the flag `+0x68` (`FUN_0056e0f1`), a
    /// point the anchor and the flag `+0x69` (`FUN_0056e126`), each leaving the other as it
    /// was **[sure]**. Whether the scenario changed.
    pub(super) fn set_area(&mut self, choice: &Choice, pick: &AreaPick) -> bool {
        let Some((x0, y0, x1, y1)) = pick.tiles() else { return false };
        if choice.pool() != Pool::Area {
            return false;
        }
        let at = choice.picked[Pool::Area.slot()]
            .min(self.trigger_count(Pool::Area).saturating_sub(1)) as usize;
        let point = pick.point;
        #[allow(clippy::cast_precision_loss, reason = "tiles")]
        let (x0, y0, x1, y1) = (x0 as f32, y0 as f32, x1 as f32, y1 as f32);
        let done = self.edit_triggers(
            |_| Vec::new(),
            move |lists, _| {
                let Some(area) = lists.areas.get_mut(at) else { return false };
                if point {
                    (area.anchor_x, area.anchor_y, area.anchor_set) = (x0, y0, 1);
                } else {
                    (area.x_min, area.y_min, area.x_max, area.y_max) = (x0, y0, x1, y1);
                    area.flag_68 = 1;
                }
                true
            },
        );
        assert!(!done || at < file::RECORD_COUNT_MAX as usize, "a record of the file");
        done
    }

    /// A press of one of the tab's controls; whether the scenario changed.
    pub(super) fn press_trigger(
        &mut self,
        press: Press,
        choice: &mut Choice,
        techs: &TechLists,
    ) -> bool {
        let pool = choice.pool();
        let page = pool.slot();
        let count = self.listed(pool);
        let picked = choice.picked[page].min(count.saturating_sub(1));
        if !matches!(press, Press::ListScroll(_) | Press::Open(_)) {
            choice.open = None;
        }
        if !matches!(press, Press::ListScroll(_) | Press::OpenReference(..)) {
            choice.reference_open = None;
        }
        let changed = match press {
            Press::OpenReference(side, row, operator) => {
                self.open_reference(choice, (picked, side, row), operator);
                false
            }
            Press::Open(field) => {
                self.open_list(choice, (pool, picked, field), techs);
                false
            }
            Press::ListScroll(d) => {
                self.scroll_list(choice, (pool, picked), d, techs);
                false
            }
            Press::UnitLine(line) => {
                choice.units_line = Some(line);
                false
            }
            Press::Page(pool) => {
                (choice.page, choice.typing) = (pool.slot(), None);
                self.show_page(choice);
                false
            }
            Press::Pick(at) => {
                (choice.picked[page], choice.typing) = (at, None);
                choice.selected[page] = true;
                false
            }
            Press::Scroll(d) => {
                let step = i32::try_from(LIST_ROWS).unwrap_or(1) * d;
                let first = choice.first[page].saturating_add_signed(step);
                choice.first[page] = first.min(count.saturating_sub(1));
                false
            }
            Press::StatementScroll(side, d) => {
                let s = usize::from(side == Statement::Then);
                choice.statement_first[s] = choice.statement_first[s].saturating_add_signed(d);
                false
            }
            Press::Type(text) => {
                let body = self.triggers.clone().unwrap_or_else(super::triggers::empty_chunk);
                let now = Lists::read(&body).map_or_else(
                    |_| String::new(),
                    |mut l| match text {
                        Text::Number(field) => value(&mut l, picked as usize, field)
                            .map_or_else(String::new, |v| v.to_string()),
                        Text::Delay(row) => l
                            .thens
                            .get(picked as usize)
                            .and_then(|t| t.get(row as usize))
                            .map_or_else(String::new, |r| r.delay_seconds.to_string()),
                        _ => super::triggers::latin(text_of(&l, pool, picked as usize, text)),
                    },
                );
                (choice.typing, choice.typed_in) = (Some((text, now)), false);
                false
            }
            Press::GroupScroll(field, by) => {
                self.scroll_group(choice, (picked, field, by), techs);
                false
            }
            _ => return self.change_trigger(press, choice, picked, techs),
        };
        assert!(choice.page < 5, "a page");
        assert!(!changed, "choosing changes nothing");
        changed
    }

    /// The presses that change the chunk.
    fn change_trigger(
        &mut self,
        press: Press,
        choice: &mut Choice,
        at: u32,
        techs: &TechLists,
    ) -> bool {
        let pool = choice.pool();
        let page = pool.slot();
        let changed = match press {
            Press::Sort => {
                let sorted = self.edit_triggers(|_| Vec::new(), |l, _| l.sort(pool));
                (choice.picked[page], choice.first[page]) = (0, 0);
                sorted
            }
            Press::ShowIds => self.edit_triggers(
                |_| Vec::new(),
                |l, _| {
                    l.summary.flag_236 = u8::from(l.summary.flag_236 == 0);
                    true
                },
            ),
            Press::New => {
                let made = self.edit_triggers(
                    |l| super::triggers::new_name(l, pool),
                    |l, name| l.add(pool, name),
                );
                choice.picked[page] = self.made_at(pool);
                made
            }
            Press::Duplicate => {
                let made = self.edit_triggers(
                    |l| super::triggers::copy_name(l, pool, at),
                    |l, name| l.duplicate(pool, at, name),
                );
                choice.picked[page] = self.made_at(pool);
                made
            }
            Press::Delete => self.edit_triggers(|_| Vec::new(), |l, _| l.remove(pool, at)),
            Press::Priority(d) => {
                let moved = self.edit_triggers(|_| Vec::new(), |l, _| l.shift(pool, at, d));
                if moved {
                    choice.picked[page] = at.saturating_add_signed(d);
                }
                moved
            }
            Press::Field(field, d) => self.edit_triggers(
                |_| Vec::new(),
                |l, _| {
                    let done = field.pool() == pool && step_field(l, at as usize, field, d, techs);
                    if done {
                        settle(l, (pool, at as usize), techs);
                    }
                    done
                },
            ),
            Press::Slide(field, to) => self.edit_triggers(
                |_| Vec::new(),
                |l, _| {
                    let Some(now) = slide(l, at as usize, field, (techs, &Choice::default()))
                    else {
                        return false;
                    };
                    field.pool() == pool
                        && step_field(l, at as usize, field, to.saturating_sub(now.at), techs)
                },
            ),
            Press::Choose(field, line) => self.edit_triggers(
                |_| Vec::new(),
                |l, _| {
                    let chosen = (line, techs);
                    let done = field.pool() == pool && choose_line(l, at as usize, field, chosen);
                    if done {
                        settle(l, (pool, at as usize), techs);
                    }
                    done
                },
            ),
            Press::Reference(side, row, change) => {
                let before = self.statement_length(at, side);
                let done = self.edit_triggers(
                    |_| Vec::new(),
                    |l, _| pool == Pool::Trigger && l.change_reference((at, side, row), change),
                );
                // `ChangeOperator` 00586437 turns the statement on by one after the operator of
                // the second entry shown is chosen (`*piVar1 + 1` for ids 0x9d1 and 0x9d7),
                // whether or not the link changed; 0058654f then holds the first shown within
                // the entries.
                let s = usize::from(side == Statement::Then);
                let first = trigger_page::first_shown(choice.statement_first[s], before);
                if matches!(change, Change::SetLink(_)) && row == first + 1 && pool == Pool::Trigger
                {
                    choice.statement_first[s] = first + 1;
                }
                // `RemoveEntry` 00586a33: when the entries left end exactly one past the first
                // shown, and it is not 0, the statement turns back by one.
                if done && change == Change::Remove && first != 0 && first + 1 == before - 1 {
                    choice.statement_first[s] = first - 1;
                }
                done
            }
            _ => false,
        };
        if matches!(press, Press::New | Press::Duplicate | Press::Delete | Press::Priority(_)) {
            record_list::reveal(choice, self.listed(pool));
        }
        assert!(choice.page < 5, "a page");
        assert!(self.trigger_count(pool) <= file::RECORD_COUNT_MAX, "a bounded pool");
        changed
    }

    /// Opens (or closes) the list of the combo box `field` of record `at` of `pool`, scrolled so
    /// the line the record holds shows near its middle.
    fn open_list(&self, choice: &mut Choice, (pool, at, field): (Pool, u32, Field), t: &TechLists) {
        if choice.open.is_some_and(|(open, _)| open == field) {
            choice.open = None;
            return;
        }
        let body = self.triggers.clone().unwrap_or_else(super::triggers::empty_chunk);
        let first = Lists::read(&body).ok().filter(|_| field.pool() == pool).and_then(|mut l| {
            let lines = listed_lines(&mut l, (at as usize, field), (choice, t))?;
            let now = value(&mut l, at as usize, field)?;
            let line = lines.iter().position(|(v, _)| *v == now)?;
            Some(u32::try_from(line).unwrap_or(0).saturating_sub(COMBO_ROWS / 2))
        });
        choice.open = (field.pool() == pool).then_some((field, first.unwrap_or(0)));
        assert!(choice.open.is_none_or(|(open, _)| open.pool() == pool), "a field of the page");
    }

    /// How many references trigger `at`'s statement `side` holds.
    fn statement_length(&self, at: u32, side: Statement) -> u32 {
        let Some(body) = self.triggers.as_deref() else { return 0 };
        let Ok(lists) = Lists::read(body) else { return 0 };
        let found = match side {
            Statement::If => lists.ifs.get(at as usize).map(Vec::len),
            Statement::Then => lists.thens.get(at as usize).map(Vec::len),
        };
        u32::try_from(found.unwrap_or(0)).unwrap_or(0)
    }

    /// Opens (or closes) the list of the combo box of statement entry `row` of trigger `at`
    /// (its condition or effect, or with `operator` its End, And or Or), scrolled so the line the
    /// entry holds shows near its middle.
    fn open_reference(
        &self,
        choice: &mut Choice,
        (at, side, row): (u32, Statement, u32),
        operator: bool,
    ) {
        let open = ReferenceOpen { side, row, operator, first: 0 };
        if choice.reference_open.is_some_and(|o| ReferenceOpen { first: 0, ..o } == open) {
            choice.reference_open = None;
            return;
        }
        let body = self.triggers.clone().unwrap_or_else(super::triggers::empty_chunk);
        let Ok(lists) = Lists::read(&body) else { return };
        let Some((lines, now)) = reference_lines(&lists, (at, side, row), operator) else {
            return;
        };
        let held = lines.iter().position(|(v, _)| *v == now).unwrap_or(0);
        let first = u32::try_from(held).unwrap_or(0).saturating_sub(COMBO_ROWS / 2);
        choice.reference_open = Some(ReferenceOpen { first, ..open });
        assert!(first <= u32::try_from(lines.len()).unwrap_or(0), "within the lines");
    }

    /// Scrolls the open combo box's list, or the selected units' list, by `lines`, as the list
    /// box does: held within its first and last page.
    fn scroll_list(&self, choice: &mut Choice, (pool, at): (Pool, u32), lines: i32, t: &TechLists) {
        let body = self.triggers.clone().unwrap_or_else(super::triggers::empty_chunk);
        let Ok(mut l) = Lists::read(&body) else { return };
        if let Some(open) = choice.reference_open {
            let count = reference_lines(&l, (at, open.side, open.row), open.operator)
                .map_or(0, |(lines, _)| lines.len());
            let mut list = ListBox::new(u32::try_from(count).unwrap_or(0), COMBO_ROWS);
            list.set_top(open.first);
            list.scroll(lines);
            choice.reference_open = Some(ReferenceOpen { first: list.top(), ..open });
        } else if let Some((field, first)) = choice.open {
            let count =
                listed_lines(&mut l, (at as usize, field), (choice, t)).map_or(0, |v| v.len());
            let mut list = ListBox::new(u32::try_from(count).unwrap_or(0), COMBO_ROWS);
            list.set_top(first);
            list.scroll(lines);
            choice.open = Some((field, list.top()));
        } else if pool == Pool::Object {
            let count = l.objects.get(at as usize).map_or(0, |o| o.unit_ids.clone().count());
            let mut list = ListBox::new(u32::try_from(count).unwrap_or(0), UNIT_ROWS);
            list.set_top(choice.units_top);
            list.scroll(lines);
            choice.units_top = list.top();
        }
    }

    /// Scrolls one of the military group's list boxes by `lines`.
    fn scroll_group(
        &self,
        choice: &mut Choice,
        (at, field, lines): (u32, Field, i32),
        techs: &TechLists,
    ) {
        let Some(mut lists) = self.triggers.as_deref().and_then(|b| Lists::read(b).ok()) else {
            return;
        };
        let count = combo_lines(&mut lists, at as usize, field, techs).map_or(0, |l| l.len());
        let mut list = ListBox::new(u32::try_from(count).unwrap_or(0), GROUP_ROWS);
        let top = &mut choice.group_tops[usize::from(field == Field::GroupRemove)];
        list.set_top(*top);
        list.scroll(lines);
        *top = list.top();
        assert!(list.top() <= list.count(), "within the lines");
    }

    /// Writes a record's name into the scenario as it is typed, so that the list shows it at each
    /// key (`EESETriggerScreen::SelectName` 0056cfd5 commits the page, fills the list again and
    /// leaves the caret where it was); the keys of one name are one step of the history.
    pub(super) fn type_trigger_name(&mut self, choice: &mut Choice) -> bool {
        let Some((Text::Name, typed)) = choice.typing.clone() else { return false };
        let kept = choice.typed_in;
        let changed = self.type_trigger_text(choice);
        if kept && changed {
            // The state before the first key is under this one.
            drop(self.undo.pop());
        }
        (choice.typing, choice.typed_in) = (Some((Text::Name, typed)), kept || changed);
        assert!(!choice.typed_in || !self.undo.is_empty(), "the state before the name kept");
        assert!(choice.typing.is_some(), "still typing");
        changed
    }

    /// Commits the text typed into the record picked; whether it changed.
    pub(super) fn type_trigger_text(&mut self, choice: &mut Choice) -> bool {
        let Some((text, typed)) = choice.typing.take() else { return false };
        let pool = choice.pool();
        let at = choice.picked[pool.slot()].min(self.listed(pool).saturating_sub(1));
        if let Text::Number(field) = text {
            return self.edit_triggers(
                |_| Vec::new(),
                |l, _| field.pool() == pool && set_number(l, at as usize, field, &typed),
            );
        }
        if let Text::Delay(row) = text {
            return self.edit_triggers(
                |_| Vec::new(),
                |l, _| pool == Pool::Trigger && l.set_delay((at, row), &typed),
            );
        }
        let mut bytes = super::triggers::bytes_of(&typed);
        // An object's name comes with its Exists conditions' (`EESMObject::SetName`).
        if pool == Pool::Object && text == Text::Name {
            bytes = [&bytes[..], b"\0", &bytes[..], b" Exists"].concat();
        }
        let done = self
            .edit_triggers(move |_| bytes, |l, typed| set_text(l, pool, at as usize, text, typed));
        assert!(choice.typing.is_none(), "typing ended");
        assert!(pool.slot() < 5, "a pool");
        done
    }

    /// The records in `pool` of the chunk being edited.
    /// Where the record a New or Duplicate just made stands: the last of its pool, or for a
    /// condition the last before the Exists conditions, where it was inserted.
    fn made_at(&self, pool: Pool) -> u32 {
        let Some(body) = self.triggers.as_deref() else { return 0 };
        let at = Lists::read(body).map_or(0, |l| l.made_at(pool));
        assert!(at < file::RECORD_COUNT_MAX, "a record of the pool");
        assert!(!body.is_empty(), "a chunk");
        at
    }

    pub(super) fn trigger_count(&self, pool: Pool) -> u32 {
        let Some(body) = self.triggers.as_deref() else { return 0 };
        let count = Lists::read(body).map_or(0, |l| l.count(pool));
        assert!(count <= file::RECORD_COUNT_MAX, "a count the reader takes");
        assert!(!body.is_empty(), "a chunk");
        count
    }

    /// Runs `edit` on the chunk's records with the bytes `text` makes from them (a name, the
    /// text typed) and writes the chunk back, keeping the state before for undo; a scenario
    /// with no triggers yet starts from an empty chunk. Whether it changed.
    pub(super) fn edit_triggers(
        &mut self,
        text: impl FnOnce(&Lists<'_>) -> Vec<u8>,
        edit: impl for<'a> FnOnce(&mut Lists<'a>, &'a [u8]) -> bool,
    ) -> bool {
        let Some(written) = self.rewritten_triggers(text, edit) else { return false };
        self.checkpoint();
        self.triggers = Some(written);
        assert!(self.triggers.is_some(), "a chunk kept");
        assert!(!self.undo.is_empty(), "the state before kept");
        true
    }

    /// The chunk `edit` makes, as [`Editing::edit_triggers`] would keep it, or none when it
    /// changes nothing or the chunk cannot be edited (a version the reader does not read).
    pub(super) fn rewritten_triggers(
        &self,
        text: impl FnOnce(&Lists<'_>) -> Vec<u8>,
        edit: impl for<'a> FnOnce(&mut Lists<'a>, &'a [u8]) -> bool,
    ) -> Option<Vec<u8>> {
        if self.triggers_locked {
            return None;
        }
        let body = self.triggers.clone().unwrap_or_else(super::triggers::empty_chunk);
        let look = Lists::read(&body).ok()?;
        let typed = text(&look);
        drop(look);
        let mut lists = Lists::read(&body).ok()?;
        if !edit(&mut lists, &typed) {
            return None;
        }
        let written = lists.write().ok()?;
        assert!(Lists::read(&written).is_ok(), "the chunk written reads back");
        assert!(!self.triggers_locked, "an editable chunk");
        Some(written)
    }
}

#[cfg(test)]
mod tests {
    use super::super::ai_ranges::Ranges;
    use super::super::triggers::{Lists, empty_chunk, new_effect};
    use super::{Field, TechLists, rows, shown, step_field};
    use crate::editor::triggers::Pool;

    /// The Set AI Variable effect lists a slider group per range its attribute's record has
    /// (`ShowAttributeRanges` 0057d409: a group with equal bounds is hidden), and the third
    /// slider steps its position within its range, the effect keeping position over divisor
    /// (`ReadControls` 0057c8e6).
    #[test]
    fn the_ai_variable_shows_its_attributes_slider_groups() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        let mut effect = new_effect(1, b"ai");
        (effect.words.category, effect.ai_kind, effect.field_e8) = (6, 5, 9);
        lists.effects.push(effect);
        let mut record = [0i32; 14];
        (record[2], record[3], record[9], record[10], record[11]) = (1, 5, 0, 10, 4);
        let mut techs = TechLists::default();
        techs.ranges.push(Ranges::new(9, &record, "Help"));
        let fields: Vec<Field> =
            rows(&lists, (Pool::Effect, 0), &techs).into_iter().flatten().collect();
        assert!(fields.contains(&Field::AiFirstRange), "the first group has a range");
        assert!(!fields.contains(&Field::AiSecondRange), "equal bounds hide the second");
        assert!(fields.contains(&Field::AiFraction), "the third group has a range");
        assert!(step_field(&mut lists, 0, Field::AiFirstRange, 2, &techs), "a whole number");
        assert_eq!(lists.effects[0].field_114, 3, "from the slider's least, 1");
        assert_eq!(shown(&mut lists, 0, Field::AiFirstRange, &techs), "3");
        assert_eq!(shown(&mut lists, 0, Field::AiFraction, &techs), "0");
        assert!(step_field(&mut lists, 0, Field::AiFraction, 3, &techs));
        assert_eq!(lists.effects[0].ai_fraction, 0.75, "3 over the divisor 4");
        assert_eq!(shown(&mut lists, 0, Field::AiFraction, &techs), "0.75");
        assert!(step_field(&mut lists, 0, Field::AiFraction, 100, &techs));
        assert_eq!(lists.effects[0].ai_fraction, 2.5, "held to the range's end, 10 over 4");
        assert!(!step_field(&mut lists, 0, Field::AiFraction, 1, &techs), "held at the end");
        lists.effects[0].field_e8 = 8;
        let none: Vec<Field> =
            rows(&lists, (Pool::Effect, 0), &techs).into_iter().flatten().collect();
        assert!(!none.contains(&Field::AiFraction), "an attribute with no record shows none");
    }

    use super::combos::TechLine;
    use super::{player_spec, settle, step_tech};

    /// A tech list steps by its lines, whatever the ids: held at both ends, and entered from an
    /// id it lacks at the end the press goes toward.
    #[test]
    fn a_tech_list_steps_by_lines() {
        let line = |id: u32| TechLine { id, name: format!("T{id}") };
        let list = [line(1005), line(3), line(1001)];
        assert_eq!(step_tech(&list, 1005, 1), 3, "the next line, not the next id");
        assert_eq!(step_tech(&list, 1001, 1), 1001, "held at the last");
        assert_eq!(step_tech(&list, 1005, -1), 1005, "held at the first");
        assert_eq!(step_tech(&list, 77, 1), 1005, "from a tech the list lacks, the first");
        assert_eq!(step_tech(&list, 77, -1), 1001, "or the last, going back");
        assert_eq!(step_tech(&[], 77, 1), 77, "an empty list changes nothing");
    }

    /// The player specs read as the combo box lists them: line `i` is spec `i`, the "any"
    /// groups before the "all" ones, and spec `6 + p` is "Player p".
    #[test]
    fn player_specs_read_as_the_combo_box_lists_them() {
        let words: Vec<String> = (0..9).map(player_spec).collect();
        assert_eq!(words[1], "Any Human");
        assert_eq!(words[3], "All Human");
        assert_eq!(words[6], "Any Exclude World");
        assert_eq!(words[7], "Player 1");
        assert_eq!(words[8], "Player 2");
    }

    /// The object page's relation and goal players are the combos `PopulateControls` 00581aad
    /// gives masks 0xc6 and 0x82: the first offers specs 1, 2 and 6 before the players, the
    /// second spec 1 alone, and the form rows name both fields.
    #[test]
    fn the_object_pages_other_player_combos_have_their_masks() {
        use super::offered;
        assert_eq!(offered(0xc6).take(4).collect::<Vec<_>>(), [1, 2, 6, 7], "mask 0xc6");
        assert_eq!(offered(0x82).take(3).collect::<Vec<_>>(), [1, 7, 8], "mask 0x82");
        assert!(Field::RelationPlayers.pool() == Pool::Object, "an object field");
        assert!(Field::SelectedByPlayers.pool() == Pool::Object, "an object field");
        let body = empty_chunk();
        let mut lists = Lists::read(&body).unwrap();
        assert!(lists.add(Pool::Object, b"<NONE>\0<1:<NONE> Exists>"), "an object");
        assert!(!pressable(&lists, Field::RelationPlayers), "its players only when it is on");
        lists.objects[0].relation_test = 1;
        lists.objects[0].visibility_test = 2;
        assert!(pressable(&lists, Field::RelationPlayers), "the relation players combo");
        assert!(pressable(&lists, Field::SelectedByPlayers), "the selected-by players combo");
    }

    /// A combo box offers the specs of its mask's bits and then the players (`FillList`), and
    /// steps among them only: the player effect's 0x80 starts at Player 1, the diplomacy
    /// condition's 0xde skips World and Any Player, and the ends hold.
    #[test]
    fn a_combo_box_steps_through_its_masks_specs() {
        use super::{offered, step_spec};
        assert_eq!(offered(0x80).next(), Some(7), "players only");
        let diplomacy: Vec<u32> = offered(0xde).take(6).collect();
        assert_eq!(diplomacy, [1, 2, 3, 4, 6, 7], "no World, no Any Player");
        assert_eq!(step_spec(0, 1, 0x80), 7, "from a spec the list lacks, the next");
        assert_eq!(step_spec(0, -1, 0x80), 7, "held at the first");
        assert_eq!(step_spec(5, -1, 0xde), 4, "the one before");
        assert_eq!(step_spec(4, 1, 0xde), 6, "over Any Player");
        assert_eq!(step_spec(1, -1, 0xde), 1, "held at the first");
        assert_eq!(step_spec(22, 1, 0xe7), 22, "held at the last");
    }

    /// The object page's tests show each test's switch and, while it is on, its own fields (the
    /// check boxes enable their controls, `FUN_00582c2a`); the goal type steps through the
    /// listed actions, the class filter through its lines, and the page switch flips the rows.
    #[test]
    fn the_object_tests_show_their_fields_while_on() {
        let body = empty_chunk();
        let mut lists = Lists::read(&body).unwrap();
        assert!(lists.add(Pool::Object, b"<NONE>\0<1:<NONE> Exists>"), "an object");
        let techs = TechLists {
            goals: super::combos::goal_lines(),
            filters: vec![
                TechLine { id: 0, name: "Any".to_owned() },
                TechLine { id: 1, name: "Epoch 1".to_owned() },
            ],
            ..TechLists::default()
        };
        assert!(!pressable(&lists, Field::GoalType), "a clear test's combo is text");
        // `FUN_00582c2a` enables only the object combo with the proximity box: the mode combo
        // is pressable while the box is clear.
        assert!(pressable(&lists, Field::ProximityMode), "the mode combo is always enabled");
        assert!(!pressable(&lists, Field::ProximityObject), "the object combo waits for its box");
        lists.objects[0].attribute_test = 1;
        lists.objects[0].goal_test = 2;
        lists.objects[0].proximity_test = 1;
        for field in [Field::TestedAttribute, Field::AttributeHigh, Field::GoalType] {
            assert!(pressable(&lists, field), "{field:?} while its test is on");
        }
        assert!(pressable(&lists, Field::ProximityMode));
        assert!(pressable(&lists, Field::ProximityObject));
        assert!(!pressable(&lists, Field::SelectedByPlayers), "its test is off");
        assert!(step_field(&mut lists, 0, Field::GoalType, 1, &techs), "stepped");
        assert_eq!(lists.objects[0].goal_type, 1000, "from a goal the list lacks, the first");
        assert!(step_field(&mut lists, 0, Field::GoalType, 1, &techs), "stepped");
        assert_eq!(lists.objects[0].goal_type, 1002, "then the next action: Taxi");
        assert!(step_field(&mut lists, 0, Field::TypeFilter, 1, &techs), "stepped");
        assert_eq!(lists.objects[0].type_filter, 1, "the filter's second line");
    }

    use super::{
        Choice, Press, Text, Widget, choose_line, combo_lines, controls, set_number, slide,
    };

    /// Whether the object page of record 0 of `lists` has a pressable control for `field`: a
    /// combo box that opens, an edit box that types or a check box that steps.
    fn pressable(lists: &Lists<'_>, field: Field) -> bool {
        let mut lists = lists.clone();
        let techs = TechLists::default();
        let mut all = Vec::new();
        let choice = Choice { page: 3, ..Choice::default() };
        super::object_page::controls(&mut lists, 0, (&choice, &techs), &[], &mut all);
        all.iter().any(|c| {
            matches!(
                c.action,
                Some(super::Action::Trigger(
                    Press::Open(f) | Press::Field(f, _) | Press::Type(Text::Number(f))
                )) if f == field
            )
        })
    }

    fn object_chunk() -> Vec<u8> {
        let body = empty_chunk();
        let mut lists = Lists::read(&body).unwrap();
        assert!(lists.add(Pool::Object, b"<NONE>\0<1:<NONE> Exists>"), "an object");
        lists.write().unwrap()
    }

    /// A field that lists lines is a combo box: its lines are the list's, each with the value
    /// the record holds for it, and choosing one writes that value; a value the list lacks, or
    /// the line already held, changes nothing.
    #[test]
    fn a_combo_box_lists_its_lines_and_a_choice_sets_the_field() {
        let chunk = object_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        let techs = TechLists {
            filters: vec![
                TechLine { id: 0, name: "Any Family".to_owned() },
                TechLine { id: 40, name: "Epoch 1".to_owned() },
            ],
            ..TechLists::default()
        };
        let lines = combo_lines(&mut lists, 0, Field::TypeFilter, &techs).expect("a combo box");
        assert_eq!(lines, [(0, "Any Family".to_owned()), (40, "Epoch 1".to_owned())]);
        assert!(choose_line(&mut lists, 0, Field::TypeFilter, (40, &techs)), "chosen");
        assert_eq!(lists.objects[0].type_filter, 40, "the line's value, not its position");
        assert!(!choose_line(&mut lists, 0, Field::TypeFilter, (40, &techs)), "already held");
        assert!(!choose_line(&mut lists, 0, Field::TypeFilter, (7, &techs)), "not a line");
        assert_eq!(lists.objects[0].type_filter, 40, "unchanged");
        assert!(combo_lines(&mut lists, 0, Field::Dynamic, &techs).is_none(), "a check box");
        assert!(combo_lines(&mut lists, 0, Field::CountMin, &techs).is_none(), "an edit box");
        let owners = combo_lines(&mut lists, 0, Field::Owner, &techs).expect("players");
        let specs: Vec<u32> = owners.iter().map(|l| l.0).collect();
        assert_eq!(specs[..5], [0, 1, 2, 5, 6], "mask 0xe7: no All Human or All Computer");
        assert_eq!(specs[5], 7, "then the players");
        assert_eq!(owners[0].1, "World");
    }

    /// A record that holds no line of a list shows the list's first line, and keeps it once the
    /// form is read back (0040f94d, 0057b1ea); a value the list has stays.
    #[test]
    fn a_value_a_list_lacks_becomes_its_first_line() {
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(lists.add(Pool::Effect, b"e"), "an effect");
        let line = |id| vec![TechLine { id, name: format!("unit {id}") }];
        let techs = TechLists { favorites: [line(31), line(32), line(33)], ..TechLists::default() };
        let effect = &mut lists.effects[0];
        (effect.words.category, effect.ai_kind) = (6, 6);
        (effect.words.object, effect.field_114, effect.field_118) = (5, 32, 0);
        assert_eq!(shown(&mut lists, 0, Field::FavoriteAir, &techs), "unit 31");
        settle(&mut lists, (Pool::Effect, 0), &techs);
        let effect = &lists.effects[0];
        assert_eq!((effect.words.object, effect.field_114, effect.field_118), (31, 32, 33));
        settle(&mut lists, (Pool::Effect, 0), &TechLists::default());
        assert_eq!(lists.effects[0].words.object, 31, "no list, nothing to show");
    }

    /// A number field is an edit box: the digits typed are the value, held to the field's
    /// largest, and text that is no number changes nothing.
    #[test]
    fn an_edit_box_takes_the_number_typed() {
        let chunk = object_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        assert!(set_number(&mut lists, 0, Field::CountMin, "12"), "typed");
        assert_eq!(lists.objects[0].count_min, 12);
        assert!(set_number(&mut lists, 0, Field::CountMin, "99999999999"), "held to the largest");
        assert_eq!(lists.objects[0].count_min, 1 << 16);
        assert!(!set_number(&mut lists, 0, Field::CountMin, ""), "nothing typed");
        assert!(!set_number(&mut lists, 0, Field::CountMin, "x"), "no number");
        assert!(!set_number(&mut lists, 0, Field::Dynamic, "5"), "a check box takes no number");
        assert_eq!(lists.objects[0].count_min, 1 << 16, "unchanged");
    }

    /// The radio group shows its own controls (`FUN_0058196e`): Select On Map (the frozen byte)
    /// shows the units list and hides the owner, filters, counts and Dynamic; Object
    /// Specification shows those and hides the list.
    #[test]
    fn the_radio_group_shows_its_own_controls() {
        let chunk = object_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        let captions = ["a", "b", "c", "d", "e"].map(str::to_owned);
        let (techs, none) = (TechLists::default(), |_: u32| None);
        let choice = Choice { page: 3, ..Choice::default() };
        let hidden = ["Dynamic", "Owner", "Family", "Class", "Use Object", "Min", "Max"];
        for frozen in [1u8, 0] {
            lists.objects[0].frozen = frozen;
            let body = lists.write().unwrap();
            let drawn = controls(Some(&body), &choice, &captions, (&techs, &none));
            let has = |text: &str| drawn.iter().any(|c| c.text == text);
            let units = has("Unit Selected List") || has("Selected Units");
            // The tests below y 448 have their own Min and Max (Has Attribute): count the page's
            // top ones, above y 448.
            let top = |text: &str| drawn.iter().any(|c| c.text == text && c.rect.top < 448.0);
            for text in hidden {
                assert_eq!(top(text), frozen == 0, "{text} with frozen {frozen}");
            }
            assert_eq!(units, frozen == 1, "the units list with frozen {frozen}");
        }
    }

    /// The object page draws its widgets: the toggles are check boxes, the numbers edit boxes,
    /// the lists combo boxes; an open combo box adds a list of lines (the line held lit, drawn
    /// last) and the selected units are a list box whose lines scroll.
    #[test]
    fn the_object_page_draws_check_boxes_edit_boxes_and_combo_boxes() {
        // A new object is frozen; Object Specification shows the filters.
        let frozen = object_chunk();
        let mut specified = Lists::read(&frozen).unwrap();
        specified.objects[0].frozen = 0;
        let chunk = specified.write().unwrap();
        let captions = ["a", "b", "c", "d", "e"].map(str::to_owned);
        let techs = TechLists {
            filters: (0..20).map(|id| TechLine { id, name: format!("F{id}") }).collect(),
            ..TechLists::default()
        };
        let none = |_: u32| None;
        let mut choice = Choice { page: 3, ..Choice::default() };
        let shown = controls(Some(&chunk), &choice, &captions, (&techs, &none));
        let of = |all: &[super::Control], widget: Widget| -> Vec<String> {
            all.iter().filter(|c| c.widget == widget).map(|c| c.text.clone()).collect()
        };
        assert_eq!(
            of(&shown, Widget::CheckBox),
            [
                "",
                "Dynamic",
                "In Area",
                "",
                "Has Attribute",
                "Visible By",
                "Has State",
                "Selected By"
            ]
        );
        assert_eq!(of(&shown, Widget::EditBox).len(), 3, "the name and the two counts");
        assert!(of(&shown, Widget::ComboBox).len() >= 3, "owner, class, unit type, parent");
        assert_eq!(of(&shown, Widget::Line).len(), 1, "the record alone, no list open");
        choice.open = Some((Field::TypeFilter, 0));
        let open = controls(Some(&chunk), &choice, &captions, (&techs, &none));
        let lines = of(&open, Widget::Line)[1..].to_vec();
        assert_eq!(lines[..8], ["F0", "F1", "F2", "F3", "F4", "F5", "F6", "F7"], "eight lines");
        assert_eq!(lines.len(), 10, "and the scroll buttons");
        assert!(matches!(open.last().map(|c| c.widget), Some(Widget::Line)), "drawn last");
        let chosen = open.iter().find(|c| c.widget == Widget::Line && c.text == "F0").unwrap();
        assert!(chosen.on, "the line the field holds is lit");
        assert_eq!(
            chosen.action,
            Some(super::Action::Trigger(Press::Choose(Field::TypeFilter, 0)))
        );
        assert!(open.iter().all(|c| c.rect.right <= 800.0 && c.rect.bottom <= 600.0));
        let typing = Choice {
            typing: Some((Text::Number(Field::CountMin), "3".to_owned())),
            ..Choice::default()
        };
        let typing = Choice { page: 3, ..typing };
        let typed = controls(Some(&chunk), &typing, &captions, (&techs, &none));
        assert!(typed.iter().any(|c| c.widget == Widget::EditBox && c.on && c.text == "3_"));
    }

    /// The start-cinematic effect shows its speed setting as the label `WriteControls` 00575df4
    /// formats, `"%2.1f"` of (setting + 1) * 0.1, and steps through the slider's 0 to 29.
    #[test]
    fn the_start_cinematic_effect_labels_its_speed() {
        use super::Field;
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        let mut effect = new_effect(1, b"cinematic");
        (effect.words.category, effect.words.game_kind, effect.words.game_value) = (5, 4, 9);
        lists.effects.push(effect);
        let techs = TechLists::default();
        let fields: Vec<Field> =
            rows(&lists, (Pool::Effect, 0), &techs).into_iter().flatten().collect();
        assert!(fields.contains(&Field::CinematicSpeed), "the speed slider");
        assert!(!fields.contains(&Field::GameValue), "no number box");
        assert_eq!(shown(&mut lists, 0, Field::CinematicSpeed, &techs), "1.0", "setting 9");
        assert!(step_field(&mut lists, 0, Field::CinematicSpeed, 100, &techs), "stepped");
        assert_eq!(lists.effects[0].words.game_value, 29, "held at the slider's end");
        assert_eq!(shown(&mut lists, 0, Field::CinematicSpeed, &techs), "3.0");
        assert!(step_field(&mut lists, 0, Field::CinematicSpeed, -100, &techs), "stepped");
        assert_eq!(shown(&mut lists, 0, Field::CinematicSpeed, &techs), "0.1", "setting 0");
    }

    /// The object page's tests are tri-state check boxes (`UITriStateCheckBox`, the exe's
    /// constructor at 0057ed81 makes them with `PTR_00823fd8`; `CycleCheck` 1007dca3 steps
    /// `(state + 1) % 3`): a press cycles clear, ticked, crossed, and the control is drawn clear,
    /// ticked or crossed; the two radio buttons (0x834, 0x835) are one choice, and a radio
    /// already chosen does nothing.
    #[test]
    fn the_object_tests_are_tri_state_check_boxes_and_the_frozen_radio_pair_is_one_choice() {
        let chunk = object_chunk();
        let captions = ["a", "b", "c", "d", "e"].map(str::to_owned);
        let techs = TechLists::default();
        let none = |_: u32| None;
        let choice = Choice { page: 3, ..Choice::default() };
        let mut lists = Lists::read(&chunk).unwrap();
        let state_of = |lists: &mut Lists<'_>| -> (Widget, bool) {
            let mut all = Vec::new();
            super::object_page::controls(lists, 0, (&choice, &techs), &[], &mut all);
            let c = all.iter().find(|c| c.text == "Visible By").expect("the Visible By box");
            assert_eq!(
                (c.rect.left, c.rect.top, c.rect.right, c.rect.bottom),
                (404.0, 448.0, 503.0, 467.0)
            );
            (c.widget, c.on)
        };
        assert_eq!(state_of(&mut lists), (Widget::CheckBox, false), "clear");
        let mut seen = Vec::new();
        for _ in 0..3 {
            assert!(step_field(&mut lists, 0, Field::RelationTest, 1, &techs), "cycled");
            seen.push((lists.objects[0].relation_test, state_of(&mut lists)));
        }
        assert_eq!(
            seen,
            [
                (1, (Widget::CheckBox, true)),
                (2, (Widget::CrossBox, true)),
                (0, (Widget::CheckBox, false))
            ]
        );
        let all = controls(Some(&chunk), &choice, &captions, (&techs, &none));
        let radios: Vec<(&str, bool)> = all
            .iter()
            .filter(|c| c.widget == Widget::RadioButton)
            .map(|c| (c.text.as_str(), c.on))
            .collect();
        assert_eq!(radios, [("Select On Map", true), ("Object Specification", false)]);
        assert!(
            !step_field(&mut lists, 0, Field::Frozen, 0, &techs),
            "the chosen one does nothing"
        );
        assert!(step_field(&mut lists, 0, Field::Frozen, 1, &techs), "the other chosen");
        assert_eq!(lists.objects[0].frozen, 0);
    }

    /// The area page has the original's kind combo box and its camera label at the constructor's
    /// rectangles (0056d39a), the kinds worded with strings 0x77ec to 0x77ee.
    #[test]
    fn the_area_page_has_its_kind_combo_box_and_a_label_for_no_area() {
        let body = empty_chunk();
        let mut lists = Lists::read(&body).unwrap();
        assert!(lists.add(Pool::Area, b"Area"), "an area");
        let corners = &mut lists.areas[0];
        (corners.x_min, corners.y_min, corners.x_max, corners.y_max) = (0.0, 0.0, 0.0, 0.0);
        let chunk = lists.write().unwrap();
        let captions = ["a", "b", "c", "d", "e"].map(str::to_owned);
        let techs = TechLists::default();
        let none = |_: u32| None;
        let choice = Choice { page: 4, ..Choice::default() };
        let all = controls(Some(&chunk), &choice, &captions, (&techs, &none));
        let kind = all.iter().find(|c| c.text == "Select Rectangular Area").expect("the kind");
        assert_eq!(kind.widget, Widget::ComboBox);
        assert_eq!(
            (kind.rect.left, kind.rect.top, kind.rect.right, kind.rect.bottom),
            (329.0, 336.0, 578.0, 354.0)
        );
        assert!(all.iter().any(|c| c.text == "No Area Selected"), "no area chosen yet");
        assert_eq!(all.iter().filter(|c| c.text == "Select Rectangular Area").count(), 1);
    }

    /// The Set AI Variable's groups are sliders (`UISlider`, `ShowAttributeRanges` 0057d409):
    /// the third's thumb stands where the effect's fraction puts it, a press on the track
    /// moves it (and the effect's fraction with it), and the first group's thumb moves without
    /// the file keeping it, as `ReadControls` reads only the third.
    #[test]
    fn the_ai_variables_groups_are_sliders_that_move_with_a_press() {
        use super::Action;
        let chunk = empty_chunk();
        let mut lists = Lists::read(&chunk).unwrap();
        let mut effect = new_effect(1, b"ai");
        (effect.words.category, effect.ai_kind, effect.field_e8) = (6, 5, 9);
        lists.effects.push(effect);
        let mut record = [0i32; 14];
        (record[2], record[3], record[9], record[10], record[11]) = (1, 5, 0, 10, 4);
        let mut techs = TechLists::default();
        techs.ranges.push(Ranges::new(9, &record, "Help"));
        let choice = Choice { page: 2, ..Choice::default() };
        let mut all = Vec::new();
        super::type_page::sliders(&mut lists, 0, (&choice, &techs), &mut all);
        let tracks: Vec<&super::Control> = all.iter().filter(|c| c.slider.is_some()).collect();
        assert_eq!(tracks.len(), 2, "the first and third groups");
        assert_eq!(tracks[0].slider.map(|s| (s.low, s.high, s.at)), Some((1, 5, 1)));
        assert_eq!(tracks[1].slider.map(|s| (s.low, s.high, s.at)), Some((0, 10, 0)));
        let third = tracks[1];
        let middle = ((third.rect.left + third.rect.right) * 0.5, third.rect.top + 2.0);
        let Some(Action::Trigger(Press::Slide(field, to))) = super::super::panel::hit(&all, middle)
        else {
            panic!("a press on the track slides")
        };
        assert_eq!((field, to), (Field::AiFraction, 5), "the middle of 0 to 10");
        let now = slide(&mut lists, 0, field, (&techs, &choice)).expect("a slider");
        assert!(step_field(&mut lists, 0, field, to - now.at, &techs), "moved by the press");
        assert_eq!(lists.effects[0].ai_fraction, 1.25, "5 over the divisor 4");
        assert!(step_field(&mut lists, 0, Field::AiFirstRange, 3, &techs), "and the first");
        let first = slide(&mut lists, 0, Field::AiFirstRange, (&techs, &choice));
        assert_eq!(first.map(|s| s.at), Some(4), "the first thumb where it was moved to");
    }
}

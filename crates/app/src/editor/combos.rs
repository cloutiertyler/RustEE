//! The trigger forms' combo lists, as the original's `ShowControls` functions fill them: the
//! words come from `Language.dll`, by the string ids each loop counts through, and the line
//! chosen is the number the record holds (`ReadControls` keeps the combo's selected index), or,
//! for the tech lists, the tech's id.
//!
//! **The original [sure for what is cited].** The player attribute condition
//! (`EESETSCTPlayerResource::ShowControls` 00571234) and the player resource effect
//! (`EESETSETPlayerResource::ShowControls` 0057adde) fill the same 61 lines: strings 0x73e6 to
//! 0x73f0, "Variable" with 0 to 9 (`"%s%d"`, 0x79e0), each stockpile resource (0x75a4 to
//! 0x75a8) twice as `"%s %s"` with "Sent" (0x7bd6) and "Received" (0x7bd8), and 0x79e1 to
//! 0x79fe, where the two lines 0x79f6 and 0x79f7 show string 0x79fe. The resource effect's
//! operation is 0x733c to 0x733e. The object effects' attribute lists are strings 0x71ac to
//! 0x71bf for a unit's attribute (`EESETSETSetObjectAttribute::ShowControls` 0057d97f) with
//! the operations 0x7396 to 0x7398, and 0x71c0 to 0x71d5 for a class's attribute (0057dcbe)
//! with 0x7396 and 0x7397; Task-Object and Task-Area share the orders 0x72bf to 0x72c4
//! (579ad5, 579640), the stance form the 11 stances 0x7323 to 0x732d (57e371), and the media
//! effect's text is one of 0x736e to 0x7370 (576abf).
//!
//! The tech lists are made once (`EESETSCTPlayerResearch::ShowControls` 005706b5 and
//! `EESETSETPlayerTechnology::ShowControls` 0057b30c): every epoch's techs with an id above 14
//! (`FUN_005bd94c`) and the epochs 0 to 13 are gathered, those the form does not offer are
//! erased (the research condition keeps a tech that is listed (`+0x7e`) and makes no object
//! (`+0x7c`); the technology effect keeps every listed one), and the rest are sorted by name
//! (`CompareTechNames` 00570c66), a tech's name being its class's name when it makes an object
//! and its own string (`+0x74`) otherwise; a name the string table lacks (`FONTS`) reads
//! `BAD Node %d - (name not available in release)`.
//!
//! **The port's own [likely].** The sort is a byte comparison with ties in the database's order
//! (the original's comparator is a string `operator<` in an introsort, which is not stable).

/// The attribute list of a player attribute condition and a player resource effect.
pub(super) const ATTRIBUTES: [&str; 61] = [
    "Any Resource",
    "All Resources",
    "Stone",
    "Gold",
    "Wood",
    "Food",
    "Iron",
    "Current Pop",
    "Pop Cap",
    "Unit Count",
    "Difficulty Level",
    "Variable0",
    "Variable1",
    "Variable2",
    "Variable3",
    "Variable4",
    "Variable5",
    "Variable6",
    "Variable7",
    "Variable8",
    "Variable9",
    "Food Sent",
    "Food Received",
    "Wood Sent",
    "Wood Received",
    "Stone Sent",
    "Stone Received",
    "Gold Sent",
    "Gold Received",
    "Iron Sent",
    "Iron Received",
    "Buildings Lost",
    "Buildings Razed",
    "Units Killed",
    "Units Lost",
    "Conversions",
    "Calamities",
    "Food",
    "Wood",
    "Gold",
    "Stone",
    "Iron",
    "Epoch Reached",
    "Army Size",
    "Citizen Count",
    "Hero Count",
    "Wonder Count",
    "Tribute Sent",
    "Tribute Received",
    "Research Count",
    "Hot Keys Pressed",
    "Mouse Clicks",
    "Stat - for future use6",
    "Stat - for future use6",
    "Tiles Explored",
    "Stat - for future use1",
    "Stat - for future use2",
    "Stat - for future use3",
    "Stat - for future use4",
    "Stat - for future use5",
    "Stat - for future use6",
];

/// The unit attributes (0x71ac to 0x71bf) or the class attributes (0x71c0 to 0x71d5).
pub(super) const OBJECT_ATTRIBUTES: [&str; 20] = [
    "HitPoints",
    "Any Resource",
    "Stone",
    "Gold",
    "Wood",
    "Food",
    "Iron",
    "Flight Time",
    "Cargo Count",
    "Garrison Level",
    "Ammunition",
    "Animation Is Paused",
    "Reload Time",
    "Graphic Scale",
    "Power",
    "Rotting Time",
    "Construction Complete",
    "Unit Variable1",
    "Unit Variable2",
    "Unit Variable3",
];

/// The unit attributes (0x71ac to 0x71bf) or the class attributes (0x71c0 to 0x71d5).
pub(super) const CLASS_ATTRIBUTES: [&str; 22] = [
    "ShockArmor+",
    "ArrowArmor+",
    "PierceArmor+",
    "GunArmor+",
    "LaserArmor+",
    "MissileArmor+",
    "ReloadTime+",
    "Attack+",
    "WorkRate+",
    "FlightTime+",
    "Leadership+",
    "MaxObjectsCarried+",
    "Repair+",
    "HitPoints+",
    "CarryAmount+",
    "ContainerHealingHP/Sec+",
    "Range+",
    "LineOfSight+",
    "MaxVelocity+",
    "Power+",
    "Animal AI Active+",
    "CameraFocus+",
];
/// The resource effect's operations (0x733c to 0x733e).
pub(super) const RESOURCE_OPERATIONS: [&str; 3] =
    ["To Exactly", "To Increase By", "To Decrease By"];
/// The AI toggles (0x73b9 to 0x73c0, `EESETSETToggleAI::ShowControls` 0057e5d6).
pub(super) const AI_TOGGLES: [&str; 8] =
    ["Active", "Cheat", "Attack", "Defend", "Build/Repair", "Explore", "Ignore", "Gather"];
/// A unit attribute's operations (0x7396 to 0x7398).
pub(super) const OBJECT_OPERATIONS: [&str; 3] = ["Increase", "Decrease", "Exactly"];
/// A class attribute's operations (0x7396 and 0x7397).
pub(super) const CLASS_OPERATIONS: [&str; 2] = ["Increase", "Decrease"];
/// The orders of Task-Object and Task-Area (0x72bf to 0x72c4).
pub(super) const ORDERS: [&str; 6] =
    ["Normal", "Patrol", "Attack-Move", "Load", "Unload", "Garrison"];
/// The stances of the stance effect (0x7323 to 0x732d).
pub(super) const STANCES: [&str; 11] = [
    "Explore",
    "Idle",
    "Locked",
    "Unlocked",
    "Town Patrol",
    "Scout",
    "Stand Ground",
    "Guard",
    "Harass",
    "Cautious",
    "Aggressive",
];
/// The texts a media effect changes (0x736e to 0x7370).
pub(super) const TEXTS: [&str; 3] = ["Hints", "Instructions", "History"];

/// One line of a tech list: the id the record holds, and the name shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TechLine {
    pub id: u32,
    pub name: String,
}

/// What the lists need of one `dbtechtree` record, an epoch or a tech.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TechPiece {
    pub id: i32,
    /// An epoch's record rather than a tech's.
    pub epoch: bool,
    /// The object the tech makes available (`object`), or below 0 for none.
    pub object: i32,
    pub name_string_id: i32,
    /// `listed` (node sub-object `+0x7e`).
    pub listed: bool,
    /// `creates_object` (`+0x7c`).
    pub creates_object: bool,
}

/// The lists a form picks a line from, made once: the two tech lists, and the calamity, graphic,
/// AI variable and class lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TechLists {
    /// The research condition's: listed techs and epochs that make no object.
    pub research: Vec<TechLine>,
    /// The technology effect's: every listed tech and epoch.
    pub effect: Vec<TechLine>,
    /// The calamity effect's (`EESETSETGameCalamity::ShowControls` 0057503c).
    pub calamities: Vec<TechLine>,
    /// The graphic effect's (`EESETSETGameGraphicEffect::ShowControls` 00575aa8).
    pub graphics: Vec<TechLine>,
    /// The Set AI Variable effect's (`EESETSETSetAIAttribute::ShowControls` 0057cd55).
    pub variables: Vec<TechLine>,
    /// The object page's unit types (`EESETSObject::PopulateControls` 00581aad).
    pub classes: Vec<TechLine>,
    /// The object page's class filter (`EESETSObject::EESETSObject` 0057ed81): the 0x71 families
    /// and then the unit sets (`filter_lines`).
    pub filters: Vec<TechLine>,
    /// The object page's goal types (`PopulateControls` 00581aad): `goal_lines`.
    pub goals: Vec<TechLine>,
    /// The attributes the attribute test names (strings 0x71ac to 0x71f6, `attribute_lines`).
    pub tested: Vec<TechLine>,
    /// The orders of Task-Object and Task-Area (`order_lines`).
    pub orders: Vec<TechLine>,
    /// The favourite units' classes in the air, on land and at sea (`favorite_lines`).
    pub favorites: [Vec<TechLine>; 3],
    /// The Set AI Attribute effect's slider groups, by attribute (`ShowAttributeRanges`
    /// 0057d409).
    pub ranges: Vec<super::ai_ranges::Ranges>,
}

/// One of the lists of `TechLists`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Which {
    Research,
    Effect,
    Calamity,
    Graphic,
    Variable,
    Class,
    Filter,
    Goal,
    Tested,
    /// Task-Object's and Task-Area's orders.
    Order,
    /// The favourite units' classes: in the air, on land and at sea.
    Air,
    Land,
    Sea,
}

impl TechLists {
    pub(super) fn lines(&self, which: Which) -> &[TechLine] {
        match which {
            Which::Research => &self.research,
            Which::Effect => &self.effect,
            Which::Calamity => &self.calamities,
            Which::Graphic => &self.graphics,
            Which::Variable => &self.variables,
            Which::Class => &self.classes,
            Which::Filter => &self.filters,
            Which::Goal => &self.goals,
            Which::Tested => &self.tested,
            Which::Order => &self.orders,
            Which::Air => &self.favorites[0],
            Which::Land => &self.favorites[1],
            Which::Sea => &self.favorites[2],
        }
    }
}

/// The calamity kinds the manager makes a class for (`EECalamityManager` loader 004a8b09's
/// switch); any other record leaves a null in the list.
const CALAMITY_KINDS: [i32; 11] = [3, 4, 7, 8, 9, 10, 13, 14, 15, 16, 17];

/// The first string of the AI attributes (0x6d60); attribute `n` is 28000 + `n`.
const AI_NAME_FIRST: u32 = 0x6d60;

/// The string a list line shows, or its number when the table lacks it.
fn named(string: &dyn Fn(u32) -> Option<String>, id: i32, what: &str, line: u32) -> String {
    let text = u32::try_from(id).ok().and_then(string).filter(|t| !t.is_empty());
    text.unwrap_or_else(|| format!("{what} {line}"))
}

/// The calamity list: for each `dbcalamity` record of a kind that has a class and an index
/// of 0 or more, in the table's order, its name string (record `+0xe4`), the line holding the
/// record's index (`+0x80`; the manager's class `+0x18`).
pub(super) fn calamity_lines(
    table: &[u8],
    string: &dyn Fn(u32) -> Option<String>,
) -> Vec<TechLine> {
    use db::generated::dbcalamity::{RECORD_BYTES, Row};
    let Ok(table) = db::Table::parse(table, RECORD_BYTES) else { return Vec::new() };
    let mut lines = Vec::new();
    for position in 0..table.count() {
        let Some(row) = table.record(position).and_then(Row::new) else { continue };
        let Ok(index) = u32::try_from(row.index()) else { continue };
        if CALAMITY_KINDS.contains(&row.kind()) {
            let name = named(string, row.name_string_id(), "Calamity", index);
            lines.push(TechLine { id: index, name });
        }
    }
    assert!(lines.len() <= table.count() as usize, "a line a record at most");
    assert!(lines.windows(2).all(|w| w[0].id != w[1].id), "an index once");
    lines
}

/// The orders of Task-Object and Task-Area (`ShowControls` 00579ad5 and 00579640): the six of
/// [`ORDERS`], then each calamity of `calamities`, whose line holds its index plus 6 (the game
/// casts it, `game::triggers`).
pub(super) fn order_lines(calamities: &[TechLine]) -> Vec<TechLine> {
    let orders = (0u32..).zip(ORDERS).map(|(id, name)| TechLine { id, name: name.to_owned() });
    let casts = calamities.iter().map(|c| TechLine { id: c.id + 6, name: c.name.clone() });
    let lines: Vec<TechLine> = orders.chain(casts).collect();
    assert!(lines.len() >= ORDERS.len(), "the six orders");
    assert_eq!(lines[5].id, 5, "by their own numbers");
    lines
}

/// The favourite units' classes (`EESETSETSetFavoriteUnit::ShowControls` 0040fa80): each class
/// the editor lists, in the table's order, in the air by the class's flag 1 (`+0x5d4`, unit
/// classes 3, 7, 17, 26 and 28), at sea by its flag 4 (unit classes 4, 8, 10, 14, 18, 21, 22
/// and 27), and on land otherwise, buildings included. A line holds the class's position.
pub(super) fn favorite_lines(
    table: &[u8],
    class_name: &dyn Fn(u32) -> String,
) -> [Vec<TechLine>; 3] {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let mut lines = [Vec::new(), Vec::new(), Vec::new()];
    let Ok(table) = db::Table::parse(table, RECORD_BYTES) else { return lines };
    for position in 0..table.count().min(1 << 16) {
        let Some(row) = table.record(position).and_then(Row::new) else { continue };
        if !row.editor_listed() || row.object_id() == -1 {
            continue;
        }
        let list = match row.unit_class() {
            3 | 7 | 17 | 26 | 28 => 0,
            4 | 8 | 10 | 14 | 18 | 21 | 22 | 27 => 2,
            _ => 1,
        };
        lines[list].push(TechLine { id: position, name: class_name(position) });
    }
    assert!(lines.iter().all(|l| l.windows(2).all(|w| w[0].id < w[1].id)), "in class order");
    assert!(lines.iter().map(Vec::len).sum::<usize>() <= table.count() as usize, "a list each");
    lines
}

/// The graphic effect list: each `dbgfxeffects` record with an id of 1 or more (the loader
/// makes no class else) and the byte at `+0xde` set (class `+0x87`), in the table's order, its
/// name string (`+0xa8`, class `+0x78`) and the line holding the id (`+0x68`, class `+0x5c`).
pub(super) fn graphic_lines(table: &[u8], string: &dyn Fn(u32) -> Option<String>) -> Vec<TechLine> {
    use db::generated::dbgfxeffects::RECORD_BYTES;
    let Ok(table) = db::Table::parse(table, RECORD_BYTES) else { return Vec::new() };
    let mut lines = Vec::new();
    for position in 0..table.count() {
        let Some(record) = table.record(position) else { continue };
        let (Some(id), Some(name)) = (record.i32_at(0x68), record.i32_at(0xa8)) else { continue };
        let listed = record.array::<1>(0xde).is_some_and(|b| b[0] == 1);
        if let (true, Ok(id)) = (listed, u32::try_from(id)) {
            if id >= 1 {
                lines.push(TechLine { id, name: named(string, name, "Graphic", id) });
            }
        }
    }
    assert!(lines.len() <= table.count() as usize, "a line a record at most");
    lines
}

/// The AI variable list: attributes 0 to 128 (`0x81` of them) in order, each one a
/// `dbcpbehavior` record loaded at its id (`FUN_004d070e`: ids above 0) whose `editor_visible`
/// byte is 1, shown by string 28000 + the attribute and holding the attribute.
pub(super) fn variable_lines(
    table: &[u8],
    string: &dyn Fn(u32) -> Option<String>,
) -> Vec<TechLine> {
    use db::generated::dbcpbehavior::{RECORD_BYTES, Row};
    let Ok(table) = db::Table::parse(table, RECORD_BYTES) else { return Vec::new() };
    let mut loaded = [false; 0x81];
    for position in 0..table.count() {
        let Some(row) = table.record(position).and_then(Row::new) else { continue };
        let visible = table.record(position).and_then(|r| r.array::<1>(0x34)) == Some([1]);
        if let Some(slot) = usize::try_from(row.id()).ok().and_then(|id| loaded.get_mut(id)) {
            *slot = row.id() > 0 && visible;
        }
    }
    let lines: Vec<TechLine> = (0..0x81u32)
        .filter(|n| loaded[*n as usize])
        .map(|n| TechLine {
            id: n,
            name: named(string, i32::try_from(AI_NAME_FIRST + n).unwrap_or(0), "Variable", n),
        })
        .collect();
    assert!(lines.len() < 0x81, "attribute 0 is never loaded");
    assert!(lines.windows(2).all(|w| w[0].id < w[1].id), "in attribute order");
    lines
}

/// The slider groups of each AI attribute the variable list offers (`ShowAttributeRanges`
/// 0057d409), in attribute order: the record's fourteen words, as the original copies them.
pub(super) fn attribute_ranges(
    table: &[u8],
    lines: &[TechLine],
    string: &dyn Fn(u32) -> Option<String>,
) -> Vec<super::ai_ranges::Ranges> {
    use db::generated::dbcpbehavior::{RECORD_BYTES, Row};
    let Ok(table) = db::Table::parse(table, RECORD_BYTES) else { return Vec::new() };
    let mut ranges = Vec::new();
    for position in 0..table.count() {
        let Some(record) = table.record(position) else { continue };
        let Some(row) = Row::new(record) else { continue };
        let Ok(attribute) = u32::try_from(row.id()) else { continue };
        if !lines.iter().any(|line| line.id == attribute) {
            continue;
        }
        let mut words = [0i32; 14];
        for (at, word) in words.iter_mut().enumerate() {
            let offset = u32::try_from(at * 4).unwrap_or(0);
            *word = record.i32_at(offset).unwrap_or(0);
        }
        let help = string(super::ai_ranges::HELP_FIRST + attribute).unwrap_or_default();
        ranges.push(super::ai_ranges::Ranges::new(attribute, &words, &help));
    }
    assert!(ranges.len() <= lines.len(), "a group set a line at most");
    ranges
}

/// [`class_lines`] with the language DLL's `any` (string 0x32c8), or `<Any>` without it.
pub(super) fn any_class_lines(
    objects: &[u8],
    named: &dyn Fn(u32) -> String,
    any: Option<String>,
) -> Vec<TechLine> {
    let any = any.unwrap_or_else(|| "<Any>".to_owned());
    let lines = class_lines(objects, named, &any);
    assert!(lines.len() < 1 << 16, "classes of the table");
    assert!(lines.iter().all(|line| line.name.len() < 1 << 12), "names");
    lines
}

/// The object page's unit types: "<Any>" (0x32c8, holding 0), then each class of the table (the
/// loop runs over positions 1 to 0x2ff) that exists, is neither unit class 9 nor 0xc and is
/// editor-listed, in position order: the original sorts the ids with the library's default
/// order (`FUN_00582dc1`'s third argument is only the element type's pointer), and they are
/// already ascending.
pub(super) fn class_lines(
    table: &[u8],
    class_name: &dyn Fn(u32) -> String,
    any: &str,
) -> Vec<TechLine> {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let mut lines = vec![TechLine { id: 0, name: any.to_owned() }];
    let Ok(table) = db::Table::parse(table, RECORD_BYTES) else { return lines };
    for position in 1..table.count().min(0x300) {
        let Some(row) = table.record(position).and_then(Row::new) else { continue };
        let kept = row.object_id() != -1 && ![9, 0xc].contains(&row.unit_class());
        if kept && row.editor_listed() {
            lines.push(TechLine { id: position, name: class_name(position) });
        }
    }
    assert!(lines[0].id == 0, "the first line is Any");
    assert!(lines.windows(2).all(|w| w[0].id < w[1].id), "in class order");
    lines
}

/// The first string of the class filter's families (0x7d01) and how many there are (the
/// constructor's loop of 0x71, `EESETSObject` 0057ed81): a filter of 0 to 0x70 is the family's
/// own line.
const FILTER_FIRST: u32 = 0x7d01;
const FILTER_FAMILIES: u32 = 0x71;
/// The string a unit set's line is made from (0x7711, `"Set: %s"`).
const FILTER_SET_FORMAT: u32 = 0x7711;
/// The first string of the attribute test's lines and their count (the constructor's loop).
const TESTED_FIRST: u32 = 0x71ac;
const TESTED_COUNT: u32 = 0x4b;

/// The class filter's lines (`EESETSObject::EESETSObject` 0057ed81): strings 0x7d01 on for
/// the 0x71 families, whose line holds its own number, then each unit set that exists and is
/// flagged (`dbunitset`'s byte `+0xb4`, the set's `+0x39`) as the string 0x7711 with the set's
/// name; such a set's line holds `0x71 + its position`, which is the value the object stores
/// (`UpdateDataFromControls` 00581e3b adds 0x71 to the set's index, `UpdateControlsFromData`
/// 005822ec takes it away). `sets` is each flagged set's position and name.
pub(super) fn filter_lines(
    string: &dyn Fn(u32) -> Option<String>,
    sets: &[(u32, String)],
) -> Vec<TechLine> {
    let mut lines: Vec<TechLine> = (0..FILTER_FAMILIES)
        .map(|family| TechLine {
            id: family,
            name: named(
                string,
                i32::try_from(FILTER_FIRST + family).unwrap_or(0),
                "Family",
                family,
            ),
        })
        .collect();
    let format = string(FILTER_SET_FORMAT).unwrap_or_else(|| "Set: %s".to_owned());
    lines.extend(sets.iter().map(|(position, name)| TechLine {
        id: FILTER_FAMILIES + position,
        name: format.replacen("%s", name, 1),
    }));
    assert!(lines.len() >= FILTER_FAMILIES as usize, "the families at least");
    assert!(lines.windows(2).all(|w| w[0].id < w[1].id), "in value order");
    lines
}

/// The unit sets the filter lists (`dbunitset`): each record with an id of 1 or more (an empty
/// slot is a null set) whose flag byte is 1, as its position and name.
pub(super) fn filter_sets(table: &[u8]) -> Vec<(u32, String)> {
    use db::generated::dbunitset::{RECORD_BYTES, Row};
    let Ok(table) = db::Table::parse(table, RECORD_BYTES) else { return Vec::new() };
    let mut sets = Vec::new();
    for position in 0..table.count() {
        let Some(row) = table.record(position).and_then(Row::new) else { continue };
        if row.id() >= 1 && row.flag_0x39() {
            sets.push((position, row.name().iter().map(|b| char::from(*b)).collect()));
        }
    }
    assert!(sets.windows(2).all(|w| w[0].0 < w[1].0), "in position order");
    sets
}

/// Whether the goal type list holds action `id` (`PopulateControls` 00581aad, which tests every
/// id from 0 to 0x3e81 against these singletons and ranges, then looks it up in the map the
/// unit AI's actions are registered in).
pub(super) fn goal_listed(id: u32) -> bool {
    let listed = match id {
        0x7e2.. if id >= 0xfbb => id == 5000 || matches!(id, 6001..=6002 | 0x2713 | 15000..=15001),
        0x7e2.. => matches!(id, 0xfba | 0x7e5 | 0xfa2 | 0xfa4 | 0xfac),
        0x7e1 | 0x3f9 | 0x7d1 | 0x7d4 | 0x7db => true,
        0x3f6..=0x7e0 => false,
        _ => matches!(id, 1000 | 0x3ea | 0x3eb | 0x3ee | 0x3f0 | 0x3f1 | 0x3f4 | 0x3f5),
    };
    assert!(!listed || id < 0x3e82, "inside the loop's bound");
    listed
}

/// The goal type list: each registered unit AI action (`tai::names::ACTIONS`, the original's
/// map by id) whose id `goal_listed`, by id, named as the action is. The line holds the id
/// (`UpdateDataFromControls` looks the line's name up in the name map and stores the id).
pub(super) fn goal_lines() -> Vec<TechLine> {
    let mut lines: Vec<TechLine> = Vec::new();
    for (name, id) in tai::names::ACTIONS {
        let id = u32::from(id);
        if goal_listed(id) && id <= 0x3e81 && !lines.iter().any(|l| l.id == id) {
            lines.push(TechLine { id, name: (*name).to_owned() });
        }
    }
    lines.sort_by_key(|line| line.id);
    assert!(lines.windows(2).all(|w| w[0].id < w[1].id), "ascending and unique");
    lines
}

/// The attribute test's lines: strings 0x71ac on, the line chosen being the attribute stored.
pub(super) fn attribute_lines(string: &dyn Fn(u32) -> Option<String>) -> Vec<TechLine> {
    let lines: Vec<TechLine> = (0..TESTED_COUNT)
        .map(|at| TechLine {
            id: at,
            name: named(string, i32::try_from(TESTED_FIRST + at).unwrap_or(0), "Attribute", at),
        })
        .collect();
    assert_eq!(lines.len(), TESTED_COUNT as usize, "a line per attribute");
    lines
}

/// The proximity test's modes (strings 0x7149 to 0x714b), the line chosen being `+0x40`.
pub(super) const PROXIMITY_MODES: [&str; 3] = ["LOS", "Range", "Near"];

/// The name a tech's line shows (the comparator's and the form's rule), `class_name` being the
/// name of the class an object id names, if it has one, and `string` the string table.
pub(super) fn tech_name(
    piece: &TechPiece,
    class_name: &dyn Fn(u32) -> Option<String>,
    string: &dyn Fn(u32) -> Option<String>,
) -> String {
    let from_class = u32::try_from(piece.object).ok().and_then(class_name);
    let named = from_class.or_else(|| string(u32::try_from(piece.name_string_id).unwrap_or(0)));
    let name = named.filter(|n| !n.is_empty() && n != "FONTS");
    let shown =
        name.unwrap_or_else(|| format!("BAD Node {} - (name not available in release)", piece.id));
    assert!(!shown.is_empty(), "a name");
    shown
}

/// Builds both lists from the pieces of `dbtechtree` in the table's order, epochs first as the
/// records come.
pub(super) fn tech_lists(
    pieces: &[TechPiece],
    class_name: &dyn Fn(u32) -> Option<String>,
    string: &dyn Fn(u32) -> Option<String>,
) -> TechLists {
    let line = |p: &TechPiece| TechLine {
        id: u32::try_from(p.id).unwrap_or(0),
        name: tech_name(p, class_name, string),
    };
    // Techs of every epoch first, then the epochs 0 to 13 (`FUN_005bd94c`, then the 14 pushes).
    let gathered: Vec<&TechPiece> = pieces
        .iter()
        .filter(|p| !p.epoch && p.id > 14)
        .chain(pieces.iter().filter(|p| p.epoch && (0..14).contains(&p.id)))
        .collect();
    let mut research: Vec<TechLine> =
        gathered.iter().filter(|p| p.listed && !p.creates_object).map(|p| line(p)).collect();
    let mut effect: Vec<TechLine> = gathered.iter().filter(|p| p.listed).map(|p| line(p)).collect();
    research.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    effect.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    assert!(research.len() <= effect.len(), "the research list is the narrower");
    assert!(effect.windows(2).all(|w| w[0].name <= w[1].name), "sorted by name");
    TechLists { research, effect, ..TechLists::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(id: i32, object: i32, listed: bool, creates_object: bool) -> TechPiece {
        TechPiece { id, epoch: id < 14, object, name_string_id: 100 + id, listed, creates_object }
    }

    /// The tech lists keep what each form keeps, add the epochs, name a tech by its class when
    /// it makes an object, and sort by name: the research condition drops a tech that makes an
    /// object, and both drop one that is not listed.
    #[test]
    fn the_tech_lists_are_filtered_named_and_sorted() {
        let pieces = [
            piece(3, -1, true, false),
            piece(1001, -1, true, false),
            piece(1002, 5, true, true),
            piece(1003, -1, false, false),
            piece(2001, -1, true, false),
        ];
        let class = |c: u32| (c == 5).then(|| "Axeman".to_owned());
        let string = |s: u32| Some(format!("Tech {s}"));
        let lists = tech_lists(&pieces, &class, &string);
        let research: Vec<u32> = lists.research.iter().map(|l| l.id).collect();
        let effect: Vec<u32> = lists.effect.iter().map(|l| l.id).collect();
        assert_eq!(research, [3, 1001, 2001], "listed techs that make no object, by name");
        assert_eq!(effect, [1002, 3, 1001, 2001], "every listed tech; Axeman sorts first");
        assert_eq!(lists.effect[0].name, "Axeman", "a class's name for a tech that makes one");
    }

    /// A name the string table lacks reads as the original's placeholder.
    #[test]
    fn a_missing_name_reads_as_a_bad_node() {
        let none = |_: u32| None;
        let name = tech_name(&piece(1004, -1, true, false), &none, &none);
        assert_eq!(name, "BAD Node 1004 - (name not available in release)");
        let fonts = |_: u32| Some("FONTS".to_owned());
        assert_eq!(tech_name(&piece(7, -1, true, false), &none, &fonts), name.replace("1004", "7"));
    }

    /// The attribute list has the 61 lines of the loops: eleven words, ten variables, five
    /// resources sent and received, and thirty statistics, two of them showing 0x79fe.
    #[test]
    fn the_attribute_list_has_every_line_the_loops_make() {
        assert_eq!(ATTRIBUTES.len(), 11 + 10 + 10 + 30);
        assert_eq!(ATTRIBUTES[11], "Variable0");
        assert_eq!(ATTRIBUTES[21], "Food Sent");
        assert_eq!(ATTRIBUTES[22], "Food Received");
        assert_eq!(ATTRIBUTES[31], "Buildings Lost");
        assert_eq!(ATTRIBUTES[31 + 0x15], ATTRIBUTES[31 + 0x16], "0x79f6 and 0x79f7 show 0x79fe");
        assert_eq!(OBJECT_ATTRIBUTES.len(), 20);
        assert_eq!(CLASS_ATTRIBUTES.len(), 22);
    }

    /// The goal type list holds exactly the registered actions whose ids the loop of 00581aad
    /// lets through (the singletons and ranges of its comparisons), by id; the ids outside the
    /// ranges are not listed even when an action has them.
    #[test]
    fn the_goal_list_is_the_listed_actions_by_id() {
        let lines = goal_lines();
        let ids: Vec<u32> = lines.iter().map(|l| l.id).collect();
        assert_eq!(
            ids,
            [
                1000, 1002, 1003, 1006, 1008, 1009, 1012, 1013, 1017, 2001, 2004, 2011, 2017, 2021,
                4002, 4004, 4012, 4026, 5000, 6001, 6002, 10003, 15000, 15001
            ]
        );
        assert_eq!(lines[0].name, "Takeoff");
        assert_eq!(lines[18].name, "Idle");
        assert!(!goal_listed(1001) && !goal_listed(999) && !goal_listed(6000), "between");
        assert!(goal_listed(0x7db) && goal_listed(0xfac) && !goal_listed(0xfbb), "singletons");
        assert!(!goal_listed(15002) && !goal_listed(0x3e82), "past the ranges");
    }

    /// The class filter has the 0x71 families by their strings, then each flagged unit set as
    /// string 0x7711 with its name, holding `0x71 + position`.
    #[test]
    fn the_class_filter_lists_the_families_then_the_unit_sets() {
        let string = |id: u32| match id {
            0x7711 => Some("Set: %s".to_owned()),
            0x7d01..=0x7d71 => Some(format!("Family{}", id - 0x7d01)),
            _ => None,
        };
        let lines = filter_lines(&string, &[(3, "Archers".to_owned()), (9, "Ships".to_owned())]);
        assert_eq!(lines.len(), 0x71 + 2);
        assert_eq!((lines[0].id, lines[0].name.as_str()), (0, "Family0"));
        assert_eq!((lines[0x70].id, lines[0x70].name.as_str()), (0x70, "Family112"));
        assert_eq!((lines[0x71].id, lines[0x71].name.as_str()), (0x74, "Set: Archers"));
        assert_eq!((lines[0x72].id, lines[0x72].name.as_str()), (0x7a, "Set: Ships"));
        assert!(filter_sets(&[]).is_empty(), "no table, no sets");
        let attributes = attribute_lines(&|id| Some(format!("A{}", id - 0x71ac)));
        assert_eq!(attributes.len(), 75);
        assert_eq!(attributes[74].name, "A74");
    }
}

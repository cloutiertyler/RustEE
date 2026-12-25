//! The Civilization Builder's civilization and its files (`notes/interface.md` 15): the
//! editable civilization the builder form (7) shows, the two lists of bonuses (available and
//! bought), the points it counts, and the `.civ` files the save and load forms (16, 17) write
//! and read.
//!
//! - [`Catalog`]: the `dbcivilization` categories and `dbpremadecivs` records the lists are made
//!   from (`EECivilizationManager`, 0066998e, 0066996b).
//! - [`Builder`]: `EECBCivilizationCreator` in the scenario editor's mode (00665067 with its
//!   flag set, as the Game Tools menu opens it): a pick adds its price to the points spent
//!   (`GetCost` 00665265), a return takes off its refund (`GetRefund` 0066529f,
//!   `RemoveUpgrade` 00665102), and the pick's price grows with the picks already made in its
//!   category (`PickedInCategory` 00665331).
//! - [`Builder::lines`]: `FormatCivAttributeLine` (0066640d) and `EECBUIListBox::
//!   FillAttributeLines` (00665c85): a heading per category, then a line per bonus whose value
//!   is not 0, with its description (string `0x7414 + slot`), its percentage (`%6.2g%%` of the
//!   value times 100) and its price.
//! - [`save`], [`load`], [`names`]: `CivBuilderSaveCivilization` (00667ef7), `EELoadCivilization`
//!   (006685be) and the file list (`FillFileList` 006672e0).

use game::civilization::Category;
use game::civilization_record as record;
use std::path::{Path, PathBuf};

/// "Error Creating File" and "Error Saving File", said when a civilization cannot be saved.
const CANNOT_CREATE: u32 = 0x2741;
const CANNOT_SAVE: u32 = 0x2742;

/// The builder form and the three dialogs over it: naming (15), saving (16) and loading (17).
pub const BUILDER_FORM: i32 = 7;
pub const NAME_FORM: i32 = 15;
pub const SAVE_FORM: i32 = 16;
pub const LOAD_FORM: i32 = 17;

/// The builder's controls by `dbuicontrols` position.
pub const NAME_LABEL: u32 = 196;
pub const RENAME_BUTTON: u32 = 197;
pub const LOAD_BUTTON: u32 = 198;
pub const AVAILABLE_LIST: u32 = 203;
pub const BOUGHT_LIST: u32 = 204;
pub const SPENT_VALUE: u32 = 206;
pub const POINTS_LEFT_LABEL: u32 = 209;
pub const POINTS_LEFT_VALUE: u32 = 210;
pub const SAVE_BUTTON: u32 = 211;
pub const EXIT_BUTTON: u32 = 212;
pub const ACCEPT_BUTTON: u32 = 448;
/// The naming form's name box (410) and its buttons.
pub const NAME_OK: u32 = 411;
pub const NAME_CANCEL: u32 = 412;
/// The save form's Delete, Save and Cancel buttons (its file list is 420 and its name box 562).
pub const SAVE_DELETE: u32 = 421;
pub const SAVE_OK: u32 = 422;
pub const SAVE_CANCEL: u32 = 423;
/// The load form's Delete, Load and Cancel buttons (its file list is 425).
pub const LOAD_DELETE: u32 = 426;
pub const LOAD_OK: u32 = 427;
pub const LOAD_CANCEL: u32 = 428;

/// The builder's captions the scenario editor's and the Game Tools mode hide (`FUN_00668c29`,
/// `HidePoints` 00667082: the points left label and number, and the Accept Changes button,
/// 0xd1, 0xd2 and 0x1c0), and the title, which the form draws with the civilization's name.
pub const HIDDEN_IN_TOOLS: [u32; 4] =
    [POINTS_LEFT_LABEL, POINTS_LEFT_VALUE, ACCEPT_BUTTON, NAME_LABEL];

/// How the builder form was opened (`CivBuilderOpen` 00668967), which decides its buttons
/// (`EEUIECBShowOrHideButtons::ProcessEvent` 00668c29, from the event's bytes `+0xc` Accept
/// Changes, `+0xd` Exit, `+0xe` Load, `+0xf` Save, `+0x10` the points hidden).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// From the Game Tools menu, with no player: Exit, Load and Save, no points left.
    Tools,
    /// In a game whose options allow a purchase, the first time: Accept Changes and Load, and
    /// no way out but Accept.
    Choosing,
    /// In a game whose options do not (a campaign's): Accept Changes and Exit.
    Points,
    /// In a game whose options allow a purchase, once it was made: Exit alone.
    Viewing,
}

impl Mode {
    /// The captions and buttons the mode hides; the title is always drawn in code, with the
    /// civilization's name.
    pub fn hidden(self) -> Vec<u32> {
        let hidden = match self {
            Mode::Tools => HIDDEN_IN_TOOLS.to_vec(),
            Mode::Choosing => vec![EXIT_BUTTON, SAVE_BUTTON, NAME_LABEL],
            Mode::Points => vec![LOAD_BUTTON, SAVE_BUTTON, NAME_LABEL],
            Mode::Viewing => vec![ACCEPT_BUTTON, LOAD_BUTTON, SAVE_BUTTON, NAME_LABEL],
        };
        assert!(hidden.contains(&NAME_LABEL), "the title drawn in code");
        assert!(self == Mode::Tools || hidden.contains(&SAVE_BUTTON), "no saving in a game");
        hidden
    }
}

/// The player's civilization a game's builder edits (`EECBEditableCivilization` over
/// `EEPlayer+0x468`): the codes it holds already, its name, the points left (`+0x34`) and the
/// points earned (`+0x38`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub codes: Vec<u16>,
    pub name: String,
    pub left: i32,
    pub total: i32,
}

/// The strings: the default name (0x7454), the overwrite question (0x7455), the delete question
/// (0x7456), a file name a premade civilization holds (0x7c65), and no file name typed (0x271f).
pub const DEFAULT_NAME: u32 = 0x7454;
pub const OVERWRITE_QUESTION: u32 = 0x7455;
pub const DELETE_QUESTION: u32 = 0x7456;
pub const RESERVED_NAME: u32 = 0x7c65;
pub const NO_FILE_NAME: u32 = 0x271f;
/// A bonus's description is string `0x7414 + slot` (0066640d); the percentage's format is
/// string 0x7c3c, `%6.2g%%`.
const DESCRIPTION_BASE: u32 = 0x7414;
/// The most characters a civilization's name or file name holds (the form's edit boxes).
pub const NAME_CHARACTERS_MAX: u32 = 32;
/// A `.civ` file's extension.
pub const EXTENSION: &str = "civ";
/// Civilization files listed at most.
const FILES_MAX: usize = 4096;
const _: () = assert!(NAME_CHARACTERS_MAX > 0 && FILES_MAX > 0);

/// A premade civilization's record (`dbpremadecivs`): its name (also its file's), the string
/// that shows it and the heading it is listed under (`FUN_00669654`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Premade {
    pub name: String,
    pub display: u32,
    pub group: u32,
}

/// The tables the builder lists are made from.
#[derive(Clone, Debug)]
pub struct Catalog {
    categories: Vec<Category>,
    /// Each held category's heading string (`dbcivilization` `+0x6c`).
    headings: Vec<u32>,
    /// The categories in the order the lists show them, and the bonuses' slots in theirs: the
    /// lists sort their lines' words (`SortListBoxIfSortable_00666bc1`, `UIListBox::Sort`
    /// lle:10014dd9), each starting with its category's and then its own.
    category_order: Vec<u32>,
    slot_order: Vec<u32>,
    pub premade: Vec<Premade>,
}

impl Catalog {
    /// The categories and premade civilizations of the user's databases under `root`.
    pub fn load(root: &Path) -> Option<Catalog> {
        let dbs = root.join("game/data/db");
        let file = std::fs::read(dbs.join("dbcivilization.dat")).ok()?;
        let mut categories = vec![Category::default(); game::civilization::CATEGORIES_MAX];
        let read = game::civilization::load_categories(&file, &mut categories).ok()?;
        categories.truncate(read as usize);
        let table = db::Table::parse(&file, db::generated::dbcivilization::RECORD_BYTES).ok()?;
        let mut headings = Vec::new();
        for position in 0..table.count() {
            let row = db::generated::dbcivilization::Row::new(table.record(position)?)?;
            if row.index() > 0 {
                headings.push(u32::try_from(row.name_string_id()).unwrap_or(0));
            }
        }
        headings.truncate(categories.len());
        let bytes = std::fs::read(dbs.join("dbpremadecivs.dat")).ok()?;
        let table = db::Table::parse(&bytes, db::generated::dbpremadecivs::RECORD_BYTES).ok()?;
        let mut premade = Vec::new();
        for position in 0..table.count() {
            let row = db::generated::dbpremadecivs::Row::new(table.record(position)?)?;
            premade.push(Premade {
                name: String::from_utf8_lossy(row.name()).into_owned(),
                display: u32::try_from(row.display_string_id()).unwrap_or(0),
                group: u32::try_from(row.group_string_id()).unwrap_or(0),
            });
        }
        assert_eq!(headings.len(), categories.len(), "a heading a category");
        assert!(premade.len() <= 64, "a few premade civilizations");
        let strings = crate::hud::language_dll(root);
        let sorted = |count: u32, id: &dyn Fn(u32) -> u32| {
            let mut order: Vec<u32> = (0..count).collect();
            order.sort_by_key(|n| crate::message_box::string(strings.as_deref(), id(*n)));
            assert!(order.len() <= game::civilization::CATEGORIES_MAX.max(64), "a few");
            order
        };
        let count = u32::try_from(headings.len()).unwrap_or(0);
        let category_order = sorted(count, &|n| headings[n as usize]);
        let slot_order = sorted(game::civilization::SLOTS, &|n| DESCRIPTION_BASE + n);
        assert_eq!(category_order.len(), headings.len(), "every category once");
        assert_eq!(slot_order.len(), game::civilization::SLOTS as usize, "every slot once");
        Some(Catalog { categories, headings, category_order, slot_order, premade })
    }

    /// The categories, for pricing (`game::civilization_record`).
    pub fn categories(&self) -> &[Category] {
        assert_eq!(self.categories.len(), self.headings.len(), "a heading a category");
        &self.categories
    }

    /// Whether `file_name` is a premade civilization's name, compared without case
    /// (`CivBuilderSaveCivilization` 00667ef7 refuses it, string 0x7c65).
    pub fn reserved(&self, file_name: &str) -> bool {
        let held = self.premade.iter().any(|p| p.name.eq_ignore_ascii_case(file_name));
        assert!(!held || !file_name.is_empty(), "a name");
        held
    }

    /// The bonuses of `category` that show: every slot with a value other than 0
    /// (`FormatCivAttributeLine` skips the rest), in the order the lists show them.
    pub fn shown_codes(&self, category: u32) -> Vec<u16> {
        let mut codes = Vec::new();
        let _ = record::for_each_level(category, &mut |code, _, _| {
            let shown = record::level_of(&self.categories, code).is_some_and(|(v, _)| v != 0.0);
            if shown {
                codes.push(code);
            }
            true
        });
        assert!(!self.slot_order.is_empty(), "the slots' order");
        codes.sort_by_key(|code| {
            let slot = game::civilization::Power::of(u32::from(*code)).slot;
            self.slot_order.iter().position(|s| *s == slot)
        });
        assert!(codes.len() <= game::civilization::SLOTS as usize, "a category's slots");
        codes
    }
}

/// One line of a bonus list: a category's heading, or a bonus under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Heading { category: u32 },
    Bonus { code: u16 },
}

/// What a list line shows: the heading, or the description, the percentage (`%6.2g%%`, so
/// padded to six characters before its sign) and the price.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub line: Line,
    pub text: [String; 3],
}

/// `%6.2g` of `value` without the padding: two significant digits, trailing zeros dropped, an
/// exponent form (`5e+01`) from 100 up and below 0.0001, as C prints it.
pub fn percent(value: f32) -> String {
    let v = f64::from(value) * 100.0;
    assert!(v.is_finite(), "a number");
    if v == 0.0 {
        return "0".to_owned();
    }
    let rounded = format!("{:.1e}", v);
    let mut parts = rounded.split('e');
    let mantissa = parts.next().unwrap_or("0");
    let power: i32 = parts.next().and_then(|e| e.parse().ok()).unwrap_or(0);
    let text = if (-4..2).contains(&power) {
        let decimals = usize::try_from((1 - power).max(0)).unwrap_or(0);
        let fixed = format!("{v:.decimals$}");
        if fixed.contains('.') {
            fixed.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            fixed
        }
    } else {
        let mantissa = if mantissa.contains('.') {
            mantissa.trim_end_matches('0').trim_end_matches('.')
        } else {
            mantissa
        };
        let sign = if power < 0 { '-' } else { '+' };
        format!("{mantissa}e{sign}{:02}", power.abs())
    };
    assert!(!text.is_empty(), "text");
    text
}

/// The civilization being built: a name, the bonuses picked in the order they were, and the
/// points spent on them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Builder {
    pub name: String,
    /// The civilization still has its default name (`+0x3d`, which `SetName` clears).
    pub unnamed: bool,
    bought: Vec<u16>,
    spent: i32,
    /// The file name last saved or loaded (`DAT_008b8fe8`'s partner, prefilled in the save
    /// form, `CivBuilderShowSaveDialog` 006675be).
    pub file_name: Option<String>,
    /// The player's civilization under a game's builder; none from the Game Tools menu.
    held: Option<Held>,
}

impl Builder {
    /// A new civilization with the default name and nothing picked (`ResetToStart` 006652de).
    pub fn new(default_name: &str) -> Builder {
        let made = Builder {
            name: default_name.to_owned(),
            unnamed: true,
            bought: Vec::new(),
            spent: 0,
            file_name: None,
            held: None,
        };
        assert_eq!(made.spent, 0, "nothing spent");
        assert!(made.bought.is_empty(), "nothing picked");
        made
    }

    /// A game's builder over `held` (`EECBEditableCivilization` 00665189: its own picks start
    /// empty, its points at the civilization's and its name at the civilization's, the default
    /// name for one with none).
    pub fn in_game(held: Held, default_name: &str) -> Builder {
        assert!(held.codes.len() <= record::UPGRADES_MAX, "a civilization's codes");
        let name = if held.name.trim().is_empty() { default_name } else { held.name.as_str() };
        let mut made = Builder::new(name);
        let left = held.left;
        made.held = Some(Held { name: name.to_owned(), ..held });
        assert_eq!(made.points_left(), Some(left), "nothing spent yet");
        assert!(made.bought.is_empty(), "nothing picked yet");
        made
    }

    /// The points left in a game's builder (`+0x14`, the picks' prices taken off); none from
    /// the Game Tools menu.
    pub fn points_left(&self) -> Option<i32> {
        let left = self.held.as_ref().map(|h| h.left.wrapping_sub(self.spent));
        assert!(left.is_some() == self.held.is_some(), "points only in a game");
        assert!(
            left.is_none_or(
                |l| l.wrapping_add(self.spent) == self.held.as_ref().map_or(0, |h| h.left)
            )
        );
        left
    }

    /// The points the total label shows (`EEShowCivBuilderPoints` 00667243: the civilization's
    /// points less those left; from the Game Tools menu, the points spent).
    pub fn points_spent(&self) -> i32 {
        let earned = self.held.as_ref().map_or(0, |h| h.total.wrapping_sub(h.left));
        let spent = earned.wrapping_add(self.spent());
        assert!(self.held.is_some() || spent == self.spent, "the tools count what is spent");
        spent
    }

    /// The codes the player's civilization holds already.
    fn held_codes(&self) -> &[u16] {
        let codes: &[u16] = self.held.as_ref().map_or(&[], |h| &h.codes);
        assert!(self.held.is_some() || codes.is_empty(), "the tools' builder holds none");
        assert!(codes.len() <= record::UPGRADES_MAX, "each bonus once");
        codes
    }

    /// The picks of `code`'s category, the civilization's own and the builder's
    /// (`PickedInCategory` 00665331).
    fn picked(&self, code: u16) -> i32 {
        let held = record::count_in_category(code, self.held_codes());
        let picked = held + record::count_in_category(code, &self.bought);
        assert!(held >= 0 && picked >= held, "counts");
        assert!(
            usize::try_from(picked).is_ok_and(|p| p <= 2 * record::UPGRADES_MAX),
            "of the codes held and picked"
        );
        picked
    }

    pub fn bought(&self) -> &[u16] {
        assert!(self.bought.len() <= record::UPGRADES_MAX, "each bonus once");
        &self.bought
    }

    /// The points spent on the builder's own picks.
    pub fn spent(&self) -> i32 {
        assert!(self.spent == 0 || !self.bought.is_empty(), "only picks cost");
        assert!(self.bought.len() <= record::UPGRADES_MAX, "each bonus once");
        self.spent
    }

    /// Whether anything was chosen (`EECBEditableCivilization::HasChoices` 006653fc): a bonus
    /// is picked, or the name differs from the civilization's it started from.
    pub fn has_choices(&self) -> bool {
        let original = self.held.as_ref().map_or(self.name.as_str(), |h| h.name.as_str());
        let chosen = !self.bought.is_empty() || self.name != original;
        assert!(chosen || self.bought.is_empty(), "a pick is a choice");
        assert!(self.held.is_some() || chosen != self.bought.is_empty(), "the tools' picks");
        chosen
    }

    /// A copy of the picked codes in the order picked (`CopyUpgradeIDs` 00665394, which
    /// copies the builder's vector into a new one for the request).
    pub fn upgrade_ids(&self) -> Vec<u16> {
        let ids = self.bought.clone();
        assert_eq!(ids.len(), self.bought.len(), "every code copied");
        ids
    }

    /// Names the civilization (`CivBuilderAcceptName` 00666d90 sets a name that is not empty).
    pub fn rename(&mut self, name: &str) -> bool {
        let name: String = name.chars().take(NAME_CHARACTERS_MAX as usize).collect();
        if name.trim().is_empty() {
            return false;
        }
        self.name = name;
        self.unnamed = false;
        assert!(!self.name.is_empty(), "a name");
        assert!(!self.unnamed, "named");
        true
    }

    /// What picking `code` costs now (`GetCost`: the price at the picks already made in its
    /// category).
    pub fn cost(&self, catalog: &Catalog, code: u16) -> i32 {
        let picked = self.picked(code);
        assert!(picked >= 0, "a count of picks");
        assert!(code != 0 || picked == 0, "no bonus, no picks");
        record::point_cost(catalog.categories(), code, picked)
    }

    /// What returning `code` gives back (`GetRefund`: the price at one pick fewer).
    pub fn refund(&self, catalog: &Catalog, code: u16) -> i32 {
        let picked = self.picked(code);
        record::point_cost(catalog.categories(), code, (picked - 1).max(0))
    }

    /// Picks `code` (`CivBuilderBuyUpgrade` 00668ddc, `RemoveUpgrade`'s partner): refused when
    /// it is already picked or has no value, and in a game when it costs more than the points
    /// left, compared unsigned (00665446).
    #[allow(clippy::cast_sign_loss, reason = "compared unsigned, as the original does")]
    pub fn buy(&mut self, catalog: &Catalog, code: u16) -> bool {
        let valued = record::level_of(catalog.categories(), code).is_some_and(|(v, _)| v != 0.0);
        if !valued || self.bought.contains(&code) || self.held_codes().contains(&code) {
            return false;
        }
        let cost = self.cost(catalog, code);
        let dear = |left: i32| cost as u32 > left as u32;
        if self.points_left().is_some_and(dear) {
            return false;
        }
        self.spent = self.spent.wrapping_add(cost);
        self.bought.push(code);
        assert!(self.bought.contains(&code), "picked");
        true
    }

    /// Returns `code` (`CivBuilderReturnUpgrade` 00668e9e, `RemoveUpgrade` 00665484): its
    /// refund comes off the points spent; refused when it was not picked.
    pub fn give_back(&mut self, catalog: &Catalog, code: u16) -> bool {
        let Some(at) = self.bought.iter().position(|c| *c == code) else { return false };
        self.spent = self.spent.wrapping_sub(self.refund(catalog, code));
        self.bought.remove(at);
        assert!(!self.bought.contains(&code), "returned");
        true
    }

    /// The available list's lines: for each category with a bonus not picked, its heading and
    /// those bonuses, each priced at the picks made in its category (`FillUpgradeLines`
    /// 0066696d takes the civilization's picks out of every bonus).
    pub fn available(&self, catalog: &Catalog) -> Vec<Line> {
        let mut lines = Vec::new();
        for &category in &catalog.category_order {
            let codes: Vec<u16> = catalog
                .shown_codes(category)
                .into_iter()
                .filter(|c| !self.bought.contains(c) && !self.held_codes().contains(c))
                .collect();
            if codes.is_empty() {
                continue;
            }
            lines.push(Line::Heading { category });
            lines.extend(codes.into_iter().map(|code| Line::Bonus { code }));
        }
        assert!(lines.len() <= record::UPGRADES_MAX + catalog.categories.len(), "bounded");
        assert!(!matches!(lines.last(), Some(Line::Heading { .. })), "a heading has bonuses");
        lines
    }

    /// The bought list's lines: the same, for the bonuses picked.
    pub fn bought_lines(&self, catalog: &Catalog) -> Vec<Line> {
        let mut lines = Vec::new();
        for &category in &catalog.category_order {
            let codes: Vec<u16> = catalog
                .shown_codes(category)
                .into_iter()
                .filter(|c| self.bought.contains(c) || self.held_codes().contains(c))
                .collect();
            if codes.is_empty() {
                continue;
            }
            lines.push(Line::Heading { category });
            lines.extend(codes.into_iter().map(|code| Line::Bonus { code }));
        }
        assert!(lines.len() <= record::UPGRADES_MAX + catalog.categories.len(), "bounded");
        assert!(!matches!(lines.last(), Some(Line::Heading { .. })), "a heading has bonuses");
        lines
    }

    /// The rows of a list's lines, their words from the language DLL `strings`. In the
    /// available list (`available`) a bonus costs `GetCost`; in the bought list it is the
    /// refund less the category's increase for each line above it in the category
    /// (`ReformatUpgrades` 00666288, `FormatCivAttributeLine`'s `local_c - increase × index`),
    /// so a category's lines add up to what it cost.
    pub fn rows(
        &self,
        catalog: &Catalog,
        lines: &[Line],
        (strings, available): (Option<&[u8]>, bool),
    ) -> Vec<Row> {
        let text = |id: u32| crate::message_box::string(strings, id);
        let mut rows = Vec::with_capacity(lines.len());
        let mut index_in_category = 0i32;
        for line in lines {
            let row = match *line {
                Line::Heading { category } => {
                    index_in_category = 0;
                    let id = catalog.headings.get(category as usize).copied().unwrap_or(0);
                    [text(id), String::new(), String::new()]
                }
                Line::Bonus { code } => {
                    let slot = game::civilization::Power::of(u32::from(code)).slot;
                    let value = record::level_of(catalog.categories(), code).map_or(0.0, |l| l.0);
                    let price = if available {
                        self.cost(catalog, code)
                    } else {
                        let increase = record::cost_increase(catalog.categories(), code);
                        self.refund(catalog, code).wrapping_sub(increase * index_in_category)
                    };
                    index_in_category += 1;
                    [
                        text(DESCRIPTION_BASE + slot),
                        format!("{:>6}% ", percent(value)),
                        price.to_string(),
                    ]
                }
            };
            rows.push(Row { line: *line, text: row });
        }
        assert_eq!(rows.len(), lines.len(), "a row a line");
        rows
    }
}

/// What `codes` cost bought in order from nothing: the points a civilization that holds them
/// has spent.
pub fn price_of(catalog: &Catalog, codes: &[u16]) -> i32 {
    assert!(codes.len() <= record::UPGRADES_MAX, "a civilization's codes");
    let mut spent = 0i32;
    for (at, code) in codes.iter().enumerate() {
        let already = record::count_in_category(*code, &codes[..at]);
        spent = spent.wrapping_add(record::point_cost(catalog.categories(), *code, already));
    }
    assert!(!codes.is_empty() || spent == 0, "nothing costs nothing");
    spent
}

/// The folder a player's civilizations are kept in (`CivBuilderGetUserDirectory` 00667e74:
/// `Users\<player>\Civilizations\`).
pub fn folder(root: &Path, player: &str) -> PathBuf {
    let path = root.join(crate::campaign_progress::USERS).join(player).join("Civilizations");
    assert!(path.starts_with(root), "under the root");
    path
}

/// The civilization files in `folder`, by name without the extension, sorted without case
/// (the file list box sorts its lines, `SortListBoxIfSortable` 00666bc1).
pub fn names(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION)))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .take(FILES_MAX)
        .collect();
    found.sort_by_key(|n| n.to_lowercase());
    assert!(found.len() <= FILES_MAX, "bounded");
    assert!(found.windows(2).all(|w| w[0].to_lowercase() <= w[1].to_lowercase()), "sorted");
    found
}

/// Why saving did not write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No file name was typed.
    NoName,
    /// A premade civilization has that name (0x7c65).
    Reserved,
    /// A file of that name exists; the person decides (0x7455).
    Exists,
    /// The file could not be made (string 0x2741) or written (0x2742), and why.
    Failed(u32, String),
}

/// Saves `builder` as `file_name` in `folder` (`CivBuilderSaveCivilization` 00667ef7): refuses
/// a premade civilization's name, asks before writing over a file unless `overwrite`, and
/// writes the name and the picked codes in pick order as the original's reader expects them
/// (`db::civilization`).
pub fn save(
    builder: &Builder,
    (catalog, folder): (&Catalog, &Path),
    file_name: &str,
    overwrite: bool,
) -> Result<PathBuf, Refusal> {
    let file_name = file_name.trim();
    if file_name.is_empty() || file_name.contains(['/', '\\', ':']) {
        return Err(Refusal::NoName);
    }
    if catalog.reserved(file_name) {
        return Err(Refusal::Reserved);
    }
    let path = folder.join(format!("{file_name}.{EXTENSION}"));
    if path.exists() && !overwrite {
        return Err(Refusal::Exists);
    }
    let bytes =
        crate::campaign_progress::civilization_file(builder.name.as_bytes(), builder.bought());
    let failed = |id: u32| move |e: std::io::Error| Refusal::Failed(id, e.to_string());
    std::fs::create_dir_all(folder).map_err(failed(CANNOT_CREATE))?;
    let mut file = std::fs::File::create(&path).map_err(failed(CANNOT_CREATE))?;
    // A file that could not be written whole is taken away again (00668089).
    if let Err(error) = std::io::Write::write_all(&mut file, &bytes) {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(failed(CANNOT_SAVE)(error));
    }
    assert!(db::civilization::Civilization::parse(&bytes).is_ok(), "a file the reader reads");
    assert!(path.exists(), "written");
    Ok(path)
}

/// Why a file did not load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    Unreadable,
    Invalid,
}

/// Reads `path` into a builder (`CivBuilderLoadCivilization` 0066838a): the name, then each
/// code bought in file order from nothing (`FUN_00668ddc` for each). A code that names no bonus
/// with a value is left out, as a refused pick is. The file's name is remembered.
pub fn load(catalog: &Catalog, path: &Path, default_name: &str) -> Result<Builder, LoadError> {
    load_into(Builder::new(default_name), catalog, path)
}

/// As [`load`], into `made` with its own picks returned first (`CivBuilderReturnAllUpgrades`
/// 0066793f): a game's builder buys each code of the file with the points it has, so those it
/// cannot pay for are left out.
pub fn load_into(mut made: Builder, catalog: &Catalog, path: &Path) -> Result<Builder, LoadError> {
    let bytes = std::fs::read(path).map_err(|_| LoadError::Unreadable)?;
    let parsed = db::civilization::Civilization::parse(&bytes).map_err(|_| LoadError::Invalid)?;
    (made.bought, made.spent) = (Vec::new(), 0);
    let name = String::from_utf8_lossy(parsed.name).into_owned();
    if !name.trim().is_empty() {
        made.name = name;
        made.unnamed = false;
    }
    for code in parsed.bonuses() {
        if let Ok(code) = u16::try_from(code) {
            made.buy(catalog, code);
        }
    }
    made.file_name = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned);
    assert!(made.bought.len() <= parsed.bonus_count() as usize, "no more than the file held");
    Ok(made)
}

#[cfg(test)]
mod tests;

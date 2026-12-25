//! The players tab's pages and its Set All Players button (`EESEPlayerScreen`, `EESEPlayerRow`).
//!
//! **The original [sure].** A row a player (00569046) has, by offset: the five resource boxes
//! (`+0x4` to `+0x14`), the Start and End Epoch lists (`+0x18`, `+0x1c`, the second counted from
//! the first), the colour button (`+0x20`), the name (`+0x24`), the civilization (`+0x28`), CPU
//! Only (`+0x2c`, the options' byte `+0x36`) and Shared LOS (`+0x30`, `+0xb3f`), a computer
//! player's eight boxes Active, Cheat, Attack, Defend, Build/Repair, Explore, Ignore and Gather
//! (`+0x34` to `+0x50`, strings 0x504c to 0x5053: `+0xef9`, `+0xefb`, `+0xef4`, `+0xf00`,
//! `+0xefc`, `+0xefd`, `+0xf02`, `+0xeff`) and its Citizen Percentage slider (`+0x54`, 0 to 100:
//! `+0xbdc`, with the flag `+0xf01`). `SelectPage` 00566887 shows five pages, the first three
//! through `PlayerPanelShowForMode_0056a380`: the resources and epochs; the name, the
//! civilization and the two boxes; the computer player's settings; then the diplomacy grid and
//! the tech tree. `PlayerPanelReadIntoPlayer_0056ab3f` writes a row back when the tab is left.
//!
//! **The table [sure].** `BuildControls` 00563eb8 makes seventeen rows with 00569046: row 0, "All
//! Players" (0x5025), at y 74, and player `n`'s at `130 + 26 * (n - 1)`, "Human" (0x5048) for the
//! first and "Player n" for the rest, with the columns' headings over them at y 25 and 50. Row 0
//! is a player of nobody: it has no name, colour, CPU Only or Shared LOS, starts with 1,000 of
//! each resource, all the epochs and no civilization (which it goes back to whenever the tab is
//! shown, 0056a60b), and its values are kept for the button under it. A row shows CPU Only and the
//! third page's boxes only where a computer plays it (`+0x9b4`, 0056a380).
//!
//! **Set All Players [sure].** The button (`EESEPSSetPlayers` 005633d6, string 0x502a) copies
//! row 0 into every player's (`CopyFirstPlayerToAll` 00566571, whose argument is `+0x80`, the first
//! of the rows). `CopyFrom` 0056a144 copies a control both rows have, and only where the other
//! row's is shown (its display mode `+0x8` is 1), so it copies the page shown and never a name
//! or a colour. The end epoch is set by a line counted from the start the row had before, so it
//! is row 0's only where the two started alike, and a line past the list is ignored
//! (`UIComboBox::SetCurrentSelection` 10066ba6).
//!
//! **The port's [port].** Each change is written at once. CPU Only is the third flag of the
//! player's options in the file's header (`EEGameOptionsPlayer::Save` 005248d5; player `n` has
//! block `n` less one), which the setup of a game on the scenario reads. The tech tree page is
//! `techs_page`.

use super::boxes::{self, Open, PanelBox};
use super::panel::{Action, Control, Slider, Widget, button, label, rect};
use super::tools::PlayerRow;
use super::{Brush, Editing, Words};
use platform::{Event, KEY_BACKSPACE, KEY_ESCAPE, KEY_RETURN};
use scenario::header::OptionsPlayer;
use scenario::players::{self, Toggle};
use std::collections::BTreeMap;

/// The pages, in the order of the screen's tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Resources,
    Civilization,
    Computer,
    Diplomacy,
    /// The tech tree (`super::techs_page`).
    Techs,
}

/// Each page and its caption's string, from left to right (00563eb8).
pub(super) const PAGES: [(Page, u32); 5] = [
    (Page::Resources, 0x5027),
    (Page::Civilization, 0x5028),
    (Page::Computer, 0x5055),
    (Page::Techs, 0x5029),
    (Page::Diplomacy, 0x5042),
];

/// The resources with a box on the first page, in the headings' order: their stockpile slots.
const STOCKPILES: [u32; 5] = [2, 3, 4, 5, 6];

/// The longest amount a resource's box takes (`EESEPlayerRow` 00569046).
pub(super) const AMOUNT_DIGITS: usize = 6;

/// The most players a scenario has, the world left out (the sixteen rows of 00563eb8).
pub(super) const MAX_PLAYERS: u32 = 16;

/// The colours the colour button goes through (`EEUIBColor::ButtonUp` 0063e1e6).
const COLORS: u32 = 16;

/// The longest name a row's box takes (00569046, 0x32).
pub(super) const NAME_CHARACTERS: usize = 50;

/// What row 0 starts with of each resource (00569046's `"%d"` of 1000).
const TEMPLATE_AMOUNT: i32 = 1000;

/// The box of a row being typed into: the row, a resource's stockpile slot or its name, and the
/// text so far.
pub(super) type Typed = Option<(u32, TypedBox, String)>;

/// Which of a row's boxes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TypedBox {
    Amount(u32),
    Name,
}

/// A press on one of a row's controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowPress {
    Type(TypedBox),
    Color,
    SharedSight,
    ComputerOnly,
    Toggle(Toggle),
    /// The citizens' share's slider, with the value under the press.
    Share(i32),
}

/// Row 0 as the tab first shows it: a player no scenario has.
pub(super) fn template() -> PlayerRow {
    let mut stockpile = [0; 7];
    STOCKPILES.iter().for_each(|slot| stockpile[*slot as usize] = TEMPLATE_AMOUNT);
    let last = players::EPOCH_SLOTS - 1;
    assert!(stockpile[2..].iter().all(|a| *a == TEMPLATE_AMOUNT), "each of the five");
    assert!(last == 13, "the fourteenth epoch");
    PlayerRow {
        index: 0,
        name: String::new(),
        epoch: Some(0),
        end_epoch: Some(last),
        stockpile,
        diplomacy: [0; 17],
        computer: true,
        civilization: String::new(),
        shared_sight: false,
        computer_only: false,
        color: 0,
        color_index: 0,
        ai: Some(([false; 8], 0)),
    }
}

/// The lines of the tab's combo boxes.
#[derive(Debug)]
pub(super) struct Lists {
    /// The epochs' names (strings 0x75c1 to 0x75ce).
    pub epochs: Vec<String>,
    /// No civilization (0x32c9), then the list's.
    pub civilizations: Vec<String>,
    /// What stands for a civilization the list lacks (0x7700).
    pub unknown: String,
    /// "N Players" for each count from 2 to 16 (005660fd, 0x5026).
    counts: Vec<String>,
    /// The tab's own words ([`WORDS`]), by string number.
    words: BTreeMap<u32, String>,
}

/// The table's words: their string numbers, and what stands for one the user's files lack.
const WORDS: [(u32, &str); 35] = [
    (0x5020, "Max Players"),
    (0x5023, "Start Epoch"),
    (0x5025, "All Players"),
    (0x5026, "Players"),
    (0x5027, "Player Page 1"),
    (0x5028, "Player Page 2"),
    (0x5029, "Tech Tree"),
    (0x502a, "Set All Players"),
    (0x502b, "Player"),
    (0x502c, "Civilization"),
    (0x5042, "Options"),
    (0x5044, "End Epoch"),
    (0x5048, "Human"),
    (0x504c, "Active"),
    (0x504d, "Cheat"),
    (0x504e, "Attack"),
    (0x504f, "Defend"),
    (0x5050, "Build/Repair"),
    (0x5051, "Explore"),
    (0x5052, "Ignore"),
    (0x5053, "Gather"),
    (0x5054, "Citizen Percentage"),
    (0x5055, "AI Settings"),
    (0x762c, "Resources"),
    (0x75a4, "Food"),
    (0x75a5, "Wood"),
    (0x75a6, "Stone"),
    (0x75a7, "Gold"),
    (0x75a8, "Iron"),
    (0x76f7, "CPU"),
    (0x76f8, "Only"),
    (0x76f9, "Shared"),
    (0x76fa, "LOS"),
    (0x5032, "Unit Types"),
    (0x5043, "Display Epochs"),
];

impl Lists {
    pub(super) fn new(
        string: &dyn Fn(u32) -> Option<String>,
        choices: &[super::civilizations::Choice],
    ) -> Lists {
        let word = |id: u32, plain: String| string(id).filter(|t| !t.is_empty()).unwrap_or(plain);
        let epochs: Vec<String> = (0..players::EPOCH_SLOTS)
            .map(|epoch| word(0x75c1 + epoch, format!("Epoch {}", epoch + 1)))
            .collect();
        let mut civilizations = vec![word(0x32c9, "<NONE>".to_owned())];
        civilizations.extend(choices.iter().map(|c| c.name.clone()));
        assert_eq!(epochs.len(), players::EPOCH_SLOTS as usize, "a name an epoch");
        assert_eq!(civilizations.len(), choices.len() + 1, "none, and the list's");
        let words: BTreeMap<u32, String> =
            WORDS.iter().map(|(id, plain)| (*id, word(*id, (*plain).to_owned()))).collect();
        let counts = (2..=MAX_PLAYERS).map(|n| format!("{n} {}", words[&0x5026])).collect();
        let unknown = word(0x7700, "Unknown Civilization".to_owned());
        Lists { epochs, civilizations, unknown, counts, words }
    }

    /// The tab's word `id`.
    pub(super) fn word(&self, id: u32) -> &str {
        let found = self.words.get(&id).map_or("", String::as_str);
        assert!(!found.is_empty(), "one of the tab's words");
        assert!(found.len() < 1024, "a caption");
        found
    }

    /// The Max Players box's lines for a scenario of `(now, most)` players, and the one chosen
    /// (005660fd: from 2 to the players loaded; the first line is 2's).
    pub(super) fn counts(&self, (now, most): (u32, u32)) -> (&[String], usize) {
        let lines = &self.counts[..(most.clamp(1, MAX_PLAYERS) - 1) as usize];
        let at = (now.saturating_sub(2) as usize).min(lines.len().saturating_sub(1));
        assert!(lines.is_empty() || at < lines.len(), "a line of the list");
        assert!(now <= most, "within what is offered");
        (lines, at)
    }

    /// Box `which`'s lines for `row`, and the one chosen: the end epoch's count from the start's,
    /// and a civilization not listed chooses the first, under the word for one unknown.
    pub(super) fn lines(&self, which: PanelBox, row: &PlayerRow) -> (&[String], usize) {
        let last = self.epochs.len().saturating_sub(1);
        let start = (row.epoch.unwrap_or(0) as usize).min(last);
        let (lines, at) = match which {
            PanelBox::StartEpoch(_) => (&self.epochs[..], start),
            PanelBox::EndEpoch(_) => {
                let end = (row.end_epoch.unwrap_or(0) as usize).clamp(start, last);
                (&self.epochs[start..], end - start)
            }
            PanelBox::Civilization(_) => {
                let listed = self.civilizations.iter().skip(1);
                let found = listed.clone().position(|c| c.eq_ignore_ascii_case(&row.civilization));
                (&self.civilizations[..], found.map_or(0, |at| at + 1))
            }
            _ => (&[][..], 0),
        };
        assert!(lines.is_empty() || at < lines.len(), "a line of the list");
        assert!(last < players::EPOCH_SLOTS as usize, "the game's epochs");
        (lines, at)
    }
}

/// What the table is made from besides its rows: the page, the box typed into, the lists, the
/// list that is open and the players the scenario has and may have.
#[derive(Clone, Copy, Debug)]
pub(super) struct Choosing<'a> {
    pub page: Page,
    pub typed: &'a Typed,
    pub lists: &'a Lists,
    pub open: Open,
    pub max_players: (u32, u32),
}

/// A heading: its string, its place and its width less a pixel.
type Heading = (u32, (f32, f32), f32);

/// The headings of each of the first three pages (00563eb8), each 15 high and centred.
const RESOURCE_HEADINGS: [Heading; 8] = [
    (0x762c, (145.0, 25.0), 289.0),
    (0x75a4, (145.0, 50.0), 54.0),
    (0x75a5, (200.0, 50.0), 54.0),
    (0x75a6, (255.0, 50.0), 54.0),
    (0x75a7, (310.0, 50.0), 54.0),
    (0x75a8, (365.0, 50.0), 54.0),
    (0x5023, (440.0, 50.0), 174.0),
    (0x5044, (620.0, 50.0), 174.0),
];
const CIVILIZATION_HEADINGS: [Heading; 6] = [
    (0x502b, (145.0, 50.0), 174.0),
    (0x502c, (325.0, 50.0), 174.0),
    (0x76f7, (505.0, 25.0), 47.0),
    (0x76f8, (505.0, 50.0), 47.0),
    (0x76f9, (560.0, 25.0), 47.0),
    (0x76fa, (560.0, 50.0), 47.0),
];
const COMPUTER_HEADINGS: [Heading; 9] = [
    (0x504c, (158.0, 50.0), 74.0),
    (0x504d, (208.0, 25.0), 74.0),
    (0x504e, (258.0, 50.0), 74.0),
    (0x504f, (308.0, 25.0), 74.0),
    (0x5050, (358.0, 50.0), 74.0),
    (0x5051, (408.0, 25.0), 74.0),
    (0x5052, (458.0, 50.0), 74.0),
    (0x5053, (508.0, 25.0), 74.0),
    (0x5054, (570.0, 50.0), 174.0),
];

/// A row's top: row 0 at 74, and the players' 26 apart from 130 (00563eb8).
fn row_top(index: u32) -> f32 {
    assert!(index <= MAX_PLAYERS, "a row of the table");
    #[allow(clippy::cast_precision_loss, reason = "sixteen rows")]
    let top = if index == 0 { 74.0 } else { 130.0 + 26.0 * (index - 1) as f32 };
    assert!((74.0..=520.0).contains(&top), "over the tabs' buttons");
    top
}

/// A caption `width` wide at (`x`, `y`), centred, 15 high (the font's height less one).
pub(super) fn heading(text: &str, (x, y): (f32, f32), width: f32) -> Control {
    let mut made = label(x, y, text);
    made.rect = rect(x, y, width, 15.0);
    assert!(made.action.is_none(), "words alone");
    assert!(width > 0.0, "a width to centre in");
    made
}

/// The pages' buttons along the top, 149 by 24 and a pixel apart (00563728).
pub(super) fn page_buttons((page, lists): (Page, &Lists), all: &mut Vec<Control>) {
    for (at, (each, word)) in PAGES.iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "five pages")]
        let r = rect(at as f32 * 150.0, 0.0, 149.0, 24.0);
        all.push(button(r, lists.word(*word), Action::Page(*each), *each == page));
    }
    assert!(PAGES.iter().any(|(p, _)| *p == page), "a page of the tab");
    assert!(all.len() >= PAGES.len(), "the pages");
}

/// The table of the first three pages: Max Players, the headings, row 0 with its button, a row
/// a player, and the open list over them.
pub(super) fn table(
    choosing: Choosing<'_>,
    (template, rows): (&PlayerRow, &[PlayerRow]),
    all: &mut Vec<Control>,
) {
    let Choosing { page, lists, open, .. } = choosing;
    all.push(heading(lists.word(0x5020), (5.0, 25.0), 124.0));
    let counts = lists.counts(choosing.max_players);
    boxes::combo((PanelBox::MaxPlayers, rect(5.0, 47.0, 124.0, 19.0)), counts, open, all);
    let headings = match page {
        Page::Resources => &RESOURCE_HEADINGS[..],
        Page::Civilization => &CIVILIZATION_HEADINGS[..],
        _ => &COMPUTER_HEADINGS[..],
    };
    all.extend(headings.iter().map(|(id, at, width)| heading(lists.word(*id), *at, *width)));
    all.push(heading(lists.word(0x5025), (5.0, 74.0), 99.0));
    let set = rect(5.0, 91.0, 99.0, 24.0);
    all.push(button(set, lists.word(0x502a), Action::SetAll, false));
    for row in core::iter::once(template).chain(rows).filter(|r| r.index <= MAX_PLAYERS) {
        row_controls(choosing, row, all);
    }
    if let Some((which, _)) = open {
        let owner =
            |row: u8| core::iter::once(template).chain(rows).find(|r| r.index == u32::from(row));
        let shown = match which {
            PanelBox::MaxPlayers => Some(counts),
            PanelBox::StartEpoch(n) | PanelBox::EndEpoch(n) | PanelBox::Civilization(n) => {
                owner(n).map(|row| lists.lines(which, row))
            }
            _ => None,
        };
        if let Some(shown) = shown.filter(|s| !s.0.is_empty()) {
            boxes::list(shown, open.expect("just matched"), all);
        }
    }
    assert!(template.index == 0, "the row of no player");
    assert!(rows.iter().all(|r| r.index > 0), "players");
}

/// One row's controls on the page shown (00569046, 0056a380).
fn row_controls(choosing: Choosing<'_>, row: &PlayerRow, all: &mut Vec<Control>) {
    let Choosing { page, lists, open, typed, .. } = choosing;
    let (top, player) = (row_top(row.index), row.index > 0);
    let box_row = u8::try_from(row.index).expect("sixteen rows");
    if player {
        let words = match row.index {
            1 => lists.word(0x5048).to_owned(),
            n => format!("{} {n}", lists.word(0x502b)),
        };
        let mut name = label(5.0, top, &words);
        name.rect = rect(5.0, top, 0.0, 23.0);
        all.push(name);
        let r = rect(110.0, top, 24.0, 24.0);
        let mut color = button(r, "", Action::Row(row.index, RowPress::Color), false);
        color.widget = Widget::Color(row.color);
        all.push(color);
    }
    let check = |x: f32, press: RowPress, on: bool| {
        let r = rect(x, top, 19.0, 19.0);
        let mut made = button(r, "", Action::Row(row.index, press), on);
        made.widget = Widget::CheckBox;
        made
    };
    let text_box = |(x, width, height): (f32, f32, f32), which: TypedBox, text: String| {
        let typing = typed.as_ref().filter(|(at, each, _)| (*at, *each) == (row.index, which));
        let text = typing.map_or(text, |(_, _, typed)| format!("{typed}_"));
        let press = Action::Row(row.index, RowPress::Type(which));
        let mut made = button(rect(x, top, width, height), &text, press, typing.is_some());
        made.widget = Widget::EditBox;
        made
    };
    let before = all.len();
    match page {
        Page::Resources => {
            for (at, slot) in STOCKPILES.iter().enumerate() {
                #[allow(clippy::cast_precision_loss, reason = "five boxes")]
                let place = (145.0 + 55.0 * at as f32, 54.0, 23.0);
                let amount = row.stockpile[*slot as usize].to_string();
                all.push(text_box(place, TypedBox::Amount(*slot), amount));
            }
            // Without a tech tree there are no epochs to choose (`set_epochs` refuses).
            if row.epoch.is_some() {
                for (which, x) in
                    [(PanelBox::StartEpoch(box_row), 440.0), (PanelBox::EndEpoch(box_row), 620.0)]
                {
                    let r = rect(x, top, 174.0, 19.0);
                    boxes::combo((which, r), lists.lines(which, row), open, all);
                }
            }
        }
        Page::Civilization => {
            let which = PanelBox::Civilization(box_row);
            let (lines, at) = lists.lines(which, row);
            let unknown = at == 0 && !row.civilization.is_empty();
            let shown = if unknown { core::slice::from_ref(&lists.unknown) } else { lines };
            boxes::combo((which, rect(325.0, top, 174.0, 19.0)), (shown, at), open, all);
            if player {
                all.push(text_box((145.0, 174.0, 19.0), TypedBox::Name, row.name.clone()));
                all.push(check(574.0, RowPress::SharedSight, row.shared_sight));
                if row.computer {
                    all.push(check(519.0, RowPress::ComputerOnly, row.computer_only));
                }
            }
        }
        Page::Computer => {
            let Some((toggles, percent)) = row.ai else { return };
            for (at, (toggle, on)) in Toggle::ALL.into_iter().zip(toggles).enumerate() {
                #[allow(clippy::cast_precision_loss, reason = "eight boxes")]
                all.push(check(182.0 + 50.0 * at as f32, RowPress::Toggle(toggle), on));
            }
            let press = Action::Row(row.index, RowPress::Share(0));
            let mut slider = button(rect(570.0, top, 115.0, 19.0), "", press, false);
            let at = i32::try_from(percent.min(100)).expect("a hundred");
            slider.slider = Some(Slider { low: 0, high: 100, at });
            all.push(slider);
            all.push(heading(&percent.to_string(), (690.0, top), 49.0));
        }
        Page::Diplomacy | Page::Techs => {}
    }
    assert!(all.len() > before, "the page's own controls");
    assert!(top + 24.0 <= super::panel::DESIGN.1, "on the design");
}

/// A press on row `index`: a box is typed into from what it holds; anything else changes the
/// player, one step of the history, or row 0's value.
pub(super) fn press(
    (index, press): (u32, RowPress),
    editing: &mut Editing,
    brush: &mut Brush,
    words: &Words,
) {
    assert!(index <= MAX_PLAYERS, "a row of the table");
    let rows = editing.player_rows();
    let Some(row) = core::iter::once(&brush.template).chain(&rows).find(|r| r.index == index)
    else {
        return;
    };
    if let RowPress::Type(which) = press {
        let mut text = match which {
            TypedBox::Amount(slot) => row.stockpile[slot as usize].max(0).to_string(),
            TypedBox::Name => row.name.clone(),
        };
        if matches!(which, TypedBox::Amount(_)) {
            text.truncate(AMOUNT_DIGITS);
        }
        brush.typed = Some((index, which, text));
        return;
    }
    if index == 0 {
        let Some((toggles, percent)) = brush.template.ai.as_mut() else { return };
        match press {
            RowPress::Toggle(toggle) => {
                let at = Toggle::ALL.iter().position(|t| *t == toggle).expect("one of the eight");
                toggles[at] = !toggles[at];
            }
            RowPress::Share(to) => *percent = to.clamp(0, 100).unsigned_abs(),
            _ => {}
        }
        return;
    }
    editing.edit(|e| match press {
        RowPress::Color => e.next_color(index, &words.player_colors),
        RowPress::SharedSight => e.toggle_shared_sight(index),
        RowPress::ComputerOnly => e.toggle_computer_only(index),
        RowPress::Toggle(toggle) => e.turn_toggle(index, toggle),
        RowPress::Share(to) => e.choose_citizen_share(index, to.clamp(0, 100).unsigned_abs()),
        RowPress::Type(_) => false,
    });
    assert!(brush.template.index == 0, "still the row of no player");
}

/// Line `line` of box `which` chosen, on a player's row or row 0.
pub(super) fn choose(
    (which, line): (PanelBox, u32),
    editing: &mut Editing,
    brush: &mut Brush,
    words: &Words,
) {
    let choices = &words.civilizations[..];
    match which {
        PanelBox::MaxPlayers => editing.edit(|e| e.choose_max_players(line)),
        PanelBox::StartEpoch(0) => {
            let end = brush.template.end_epoch.unwrap_or(line).max(line);
            (brush.template.epoch, brush.template.end_epoch) = (Some(line), Some(end));
        }
        PanelBox::EndEpoch(0) => {
            brush.template.end_epoch = brush.template.epoch.map(|start| start + line);
        }
        PanelBox::Civilization(0) => {
            let chosen = (line as usize).checked_sub(1).and_then(|at| choices.get(at));
            brush.template.civilization = chosen.map_or(String::new(), |c| c.name.clone());
        }
        PanelBox::StartEpoch(n) | PanelBox::EndEpoch(n) | PanelBox::Civilization(n) => {
            editing.edit(|e| e.choose_player_line((u32::from(n), which), line, choices));
        }
        _ => {}
    }
    assert!(brush.template.epoch <= brush.template.end_epoch, "the end no earlier");
    assert!(brush.template.index == 0, "still the row of no player");
}

/// Typing into a row's box: digits for an amount, up to six, and up to fifty characters for a
/// name, each change written at once, an empty amount being 0; Return, Escape or a press
/// anywhere ends it. Whether the event was the box's.
pub(super) fn type_row(event: &Event, editing: &mut Editing, brush: &mut Brush) -> bool {
    let Some((row, which, text)) = brush.typed.as_mut() else { return false };
    let before = text.len();
    let takes = |c: char, text: &str| match which {
        TypedBox::Amount(_) => c.is_ascii_digit() && text.len() < AMOUNT_DIGITS,
        TypedBox::Name => !c.is_control() && text.chars().count() < NAME_CHARACTERS,
    };
    match *event {
        Event::Text(c) if takes(c, text) => text.push(c),
        Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE) => {
            text.pop();
        }
        Event::KeyDown(KEY_RETURN | KEY_ESCAPE) => {
            brush.typed = None;
            return true;
        }
        Event::MouseDown { .. } => {
            brush.typed = None;
            return false;
        }
        Event::Text(_) | Event::KeyDown(_) => {}
        _ => return false,
    }
    assert!(text.chars().count() <= NAME_CHARACTERS, "what the box takes");
    if text.len() == before {
        return true;
    }
    let (row, text) = (*row, text.clone());
    match *which {
        TypedBox::Amount(slot) => {
            let amount = text.parse().unwrap_or(0);
            if row == 0 {
                brush.template.stockpile[slot as usize] = amount;
            } else {
                editing.edit(|e| e.set_stockpile(row, slot, amount));
            }
        }
        TypedBox::Name => editing.edit(|e| e.rename(row, &text)),
    }
    assert!(brush.typed.is_some(), "still typed into");
    true
}

impl Editing {
    /// Line `line` of box `which` chosen for player `player`: the start epoch, the end epoch
    /// counted from it (`PlayerPanelApplyEpochs_0056a5b1`), or the civilization; whether it
    /// changed. A start after the end takes the end along (00568f75).
    pub(super) fn choose_player_line(
        &mut self,
        (player, which): (u32, PanelBox),
        line: u32,
        choices: &[super::civilizations::Choice],
    ) -> bool {
        let Some(row) = self.player_rows().into_iter().find(|r| r.index == player) else {
            return false;
        };
        assert!(player > 0, "not the world");
        if matches!(which, PanelBox::Civilization(_)) {
            return self.choose_civilization(player, line as usize, choices);
        }
        let (Some(start), Some(end)) = (row.epoch, row.end_epoch) else { return false };
        let epochs = match which {
            PanelBox::StartEpoch(_) => (line, end.max(line)),
            PanelBox::EndEpoch(_) => (start, start.saturating_add(line)),
            _ => return false,
        };
        let held = epochs.1 < players::EPOCH_SLOTS && epochs != (start, end);
        assert!(epochs.0 <= epochs.1, "the end no earlier");
        held && players::set_epochs(&mut self.players, player, epochs) == Ok(true)
    }

    /// Turns player `player`'s shared line of sight; whether it changed.
    pub(super) fn toggle_shared_sight(&mut self, player: u32) -> bool {
        let Some(row) = self.player_rows().into_iter().find(|r| r.index == player) else {
            return false;
        };
        let set = players::set_shared_sight(&mut self.players, player, !row.shared_sight);
        assert_eq!(set, Ok(true), "a player of the chunk");
        assert!(player > 0, "not the world");
        true
    }

    /// Turns player `player`'s CPU Only box; whether it changed.
    pub(super) fn toggle_computer_only(&mut self, player: u32) -> bool {
        let only = self.player_rows().into_iter().find(|r| r.index == player);
        only.is_some_and(|row| self.set_computer_only(player, !row.computer_only))
    }

    /// Sets whether only a computer may play player `player`, in the header's options
    /// (`PlayerPanelReadIntoPlayer_0056ab3f`); whether the file took it.
    fn set_computer_only(&mut self, player: u32, only: bool) -> bool {
        self.change_options(player, &|options| options.flags[2] = u8::from(only))
    }

    /// The colour button pressed: player `player` takes the next of `colors` (the game's
    /// `dbcolortable`), the first after the sixteenth. The options keep which one it is (`+0x24`)
    /// and the player its parts (`+0x438`), as 0056ab3f writes them; whether it changed.
    pub(super) fn next_color(&mut self, player: u32, colors: &[[f32; 3]]) -> bool {
        let Some(row) = self.player_rows().into_iter().find(|r| r.index == player) else {
            return false;
        };
        let count = COLORS.min(u32::try_from(colors.len()).unwrap_or(COLORS));
        let next = if row.color_index + 1 < count { row.color_index + 1 } else { 0 };
        let Some(color) = colors.get(next as usize) else { return false };
        assert!(next < COLORS, "one of the sixteen");
        assert!(player > 0, "not the world");
        self.change_options(player, &|options| options.words[1] = next)
            && players::set_color(&mut self.players, player, *color) == Ok(true)
    }

    /// Player `player`'s amount in stockpile slot `slot` set to `amount`; whether it changed.
    pub(super) fn set_stockpile(&mut self, player: u32, slot: u32, amount: i32) -> bool {
        let Some(row) = self.player_rows().into_iter().find(|r| r.index == player) else {
            return false;
        };
        assert!(slot < players::STOCKPILE_SLOTS, "a stockpile slot");
        assert!(amount >= 0, "no sign is typed");
        row.stockpile[slot as usize] != amount
            && players::set_stockpile(&mut self.players, player, slot, amount) == Ok(true)
    }

    /// Changes player `player`'s block of the header's options; whether the file took it.
    fn change_options(&mut self, player: u32, change: &dyn Fn(&mut OptionsPlayer<'_>)) -> bool {
        assert!(player > 0, "not the world");
        self.edit_header(&mut |header| {
            let slot = player.checked_sub(1).map(|s| s as usize);
            let options = slot.and_then(|s| header.options.players.get_mut(s));
            let found = options.is_some();
            if let Some(options) = options {
                change(options);
            }
            assert!(found || player > 16, "a slot for each of the sixteen players");
            found
        })
    }

    /// Turns one of computer player `player`'s boxes; whether it changed.
    pub(super) fn turn_toggle(&mut self, player: u32, toggle: Toggle) -> bool {
        let Ok(Some((toggles, _))) = players::computer_page(&self.players, player) else {
            return false;
        };
        let at = Toggle::ALL.iter().position(|t| *t == toggle).expect("one of the eight");
        let set = players::set_toggle(&mut self.players, player, toggle, !toggles[at]);
        assert_eq!(set, Ok(true), "a computer player");
        assert!(player > 0, "not the world");
        true
    }

    /// Sets computer player `player`'s share of citizens, in hundredths; whether it changed.
    pub(super) fn choose_citizen_share(&mut self, player: u32, next: u32) -> bool {
        let Ok(Some((_, percent))) = players::computer_page(&self.players, player) else {
            return false;
        };
        assert!(next <= 100, "the slider's range");
        assert!(percent <= 100, "the slider's range");
        next != percent && players::set_citizen_share(&mut self.players, player, next) == Ok(true)
    }

    /// Set All Players on `page`: what the page shows of row 0, `template`, to every player in
    /// use (00566571); whether anything changed.
    pub(super) fn set_all_players(
        &mut self,
        (page, template): (Page, &PlayerRow),
        choices: &[super::civilizations::Choice],
    ) -> bool {
        let before = self.players.clone();
        let rows = self.player_rows();
        let line = super::civilizations::line_of(&template.civilization, choices).unwrap_or(0);
        for row in &rows {
            match page {
                Page::Resources => self.copy_resources(template, row),
                Page::Civilization => {
                    let _ = self.choose_civilization(row.index, line, choices);
                }
                Page::Computer if row.ai.is_some() => {
                    let (toggles, percent) = template.ai.unwrap_or_default();
                    for (toggle, on) in Toggle::ALL.into_iter().zip(toggles) {
                        let _ = players::set_toggle(&mut self.players, row.index, toggle, on);
                    }
                    let _ = players::set_citizen_share(&mut self.players, row.index, percent);
                }
                Page::Computer | Page::Diplomacy | Page::Techs => {}
            }
        }
        assert_eq!(self.player_rows().len(), rows.len(), "the same players");
        assert!(template.index == 0, "row 0's");
        self.players != before
    }

    /// The first page's part of [`Editing::set_all_players`]: the resources and the epochs.
    fn copy_resources(&mut self, from: &PlayerRow, row: &PlayerRow) {
        for slot in STOCKPILES {
            let amount = from.stockpile[slot as usize];
            let _ = players::set_stockpile(&mut self.players, row.index, slot, amount);
        }
        let (Some(from), Some(to)) = (from.epoch.zip(from.end_epoch), row.epoch.zip(row.end_epoch))
        else {
            return;
        };
        let epochs = copied_epochs(from, to);
        let _ = players::set_epochs(&mut self.players, row.index, epochs);
        assert!(epochs.0 <= epochs.1, "the end no earlier");
        assert!(epochs.0 == from.0, "row 0's start");
    }
}

/// The epochs a row has after `CopyFrom` from `(start, end)` `from` to `to`: the start chosen
/// rebuilds the end list, keeping the row's own end or raising it to the start (00568f75);
/// then line `from`'s end less `to`'s old start is chosen, if the list has it.
fn copied_epochs(from: (u32, u32), to: (u32, u32)) -> (u32, u32) {
    let lines = players::EPOCH_SLOTS - from.0.min(players::EPOCH_SLOTS - 1);
    let end = match from.1.checked_sub(to.0) {
        Some(line) if line < lines => from.0 + line,
        _ => to.1.max(from.0),
    };
    assert!(end >= from.0, "no earlier than the start");
    assert!(end < players::EPOCH_SLOTS || to.1 >= players::EPOCH_SLOTS, "a line of the list");
    (from.0, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The end is row 0's where both started alike; from another start it is off by the
    /// difference, and a line past the list leaves the row's own end.
    #[test]
    fn set_all_players_counts_the_end_from_the_old_start() {
        assert_eq!(copied_epochs((2, 9), (2, 5)), (2, 9), "alike");
        assert_eq!(copied_epochs((2, 9), (0, 5)), (2, 11), "line 9 of a list from 2");
        assert_eq!(copied_epochs((6, 13), (0, 5)), (6, 6), "no line 13: raised to the start");
        assert_eq!(copied_epochs((0, 3), (5, 8)), (0, 8), "before the list: its own end");
    }

    /// The controls of `page` for row 0, a person and a computer player.
    fn table_of(page: Page) -> Vec<Control> {
        let lists = Lists::new(&|_| None, &[]);
        let row = |index, computer: bool| PlayerRow {
            index,
            computer,
            ai: computer.then_some(([true; 8], 40)),
            name: format!("P{index}"),
            ..template()
        };
        let choosing =
            Choosing { page, typed: &None, lists: &lists, open: None, max_players: (2, 13) };
        let mut all = Vec::new();
        table(choosing, (&template(), &[row(1, false), row(2, true)]), &mut all);
        all
    }

    /// Where the control doing `action` stands.
    fn place(all: &[Control], action: Action) -> Option<(f32, f32, f32, f32)> {
        let found = all.iter().find(|c| c.action == Some(action))?;
        let r = found.rect;
        Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
    }

    /// The table is at the rectangles 00563eb8 and 00569046 give it: row 0 at y 74 with its
    /// button under its words, the players' rows 26 apart from 130, and a row shows CPU Only
    /// and the computer's boxes only where a computer plays it, row 0 its boxes but no name,
    /// colour or sight (0056a380).
    #[test]
    fn the_table_is_the_originals() {
        let all = table_of(Page::Resources);
        let food = |row| Action::Row(row, RowPress::Type(TypedBox::Amount(2)));
        assert_eq!(place(&all, food(0)), Some((145.0, 74.0, 54.0, 23.0)));
        assert_eq!(place(&all, food(2)), Some((145.0, 156.0, 54.0, 23.0)));
        assert_eq!(place(&all, Action::SetAll), Some((5.0, 91.0, 99.0, 24.0)));
        let max = Action::OpenBox(PanelBox::MaxPlayers);
        assert_eq!(place(&all, max), Some((5.0, 47.0, 124.0, 19.0)));
        let end = Action::OpenBox(PanelBox::EndEpoch(1));
        assert_eq!(place(&all, end), Some((620.0, 130.0, 174.0, 19.0)));
        assert_eq!(place(&all, Action::Row(0, RowPress::Color)), None, "no colour for all");
        assert!(all.iter().any(|c| c.text == "Human"), "the first player");
        assert!(all.iter().any(|c| c.text == "Player 2"), "and the second");
        let all = table_of(Page::Civilization);
        let only = |row| Action::Row(row, RowPress::ComputerOnly);
        assert_eq!((place(&all, only(0)), place(&all, only(1))), (None, None));
        assert_eq!(place(&all, only(2)), Some((519.0, 156.0, 19.0, 19.0)), "a computer's");
        assert_eq!(place(&all, Action::Row(0, RowPress::Type(TypedBox::Name))), None);
        let all = table_of(Page::Computer);
        let share = |row| Action::Row(row, RowPress::Share(0));
        assert_eq!(place(&all, share(0)), Some((570.0, 74.0, 115.0, 19.0)), "for all");
        assert_eq!(place(&all, share(1)), None, "a person has none");
        assert!(place(&all, share(2)).is_some(), "a computer's");
    }

    /// Max Players lists "2 Players" up to the players loaded (005660fd), past eight too.
    #[test]
    fn max_players_lists_up_to_the_players_loaded() {
        let lists = Lists::new(&|_| None, &[]);
        let (lines, at) = lists.counts((13, 13));
        assert_eq!((lines.len(), at), (12, 11));
        assert_eq!((lines[0].as_str(), lines[11].as_str()), ("2 Players", "13 Players"));
        assert_eq!(lists.counts((1, 1)).0.len(), 0, "none to choose");
    }
}

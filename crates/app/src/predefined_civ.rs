//! The predefined civilization chooser (form 35, "Predefined Civ Form", `notes/interface.md` 15):
//! the game's premade civilizations listed under era headings, the bonuses of the one chosen
//! beside them, and OK to take it. In the original a player opens it from the Civilization
//! Builder button of a game whose options allow buying a civilization
//! (`OpenCivBuilderForm_006677da` pushes form 0x23, `HandleCivBuilderCreateCivilization`
//! 0066062b).
//!
//! - Open (`EEUIEPDCSFormOpen::ProcessEvent` 005d54e7): `FillCivAttributeUpgradeList` (00669654)
//!   fills the list with a heading line for each era (string ids 31816 to 31819, `dbpremadecivs`
//!   `+0x74`) and under it each premade civilization of that era (its display string, `+0x70`);
//!   the bonus list beside it stays empty and does not select.
//! - Selecting a civilization (`EEUIEPDCSSelectCiv::ProcessEvent` 005d571f): the bonus list is
//!   cleared, "Please wait..." (string 0x7c62) shows, and the civilization's file is read
//!   (`EEUIEPDCSLoadCiv::ProcessEvent` 005d59dc, `EELoadCivilization` 006685be); its bonuses fill
//!   the bonus list (`FillAttributeLines` 00665c85), or "The file couldn't be opened" (0x1bf0)
//!   shows.
//! - OK (`EEUIEPDCSOk::ProcessEvent` 005d5b00): with nothing selected, "Please select a
//!   civilization from the list on the left before pressing 'Ok'." (0x7c66); else the file is
//!   read again and the choice is sent as the player's civilization (message 0x7e).

use crate::civ_builder::{Builder, Catalog, Line, Row};
use std::path::{Path, PathBuf};
use view::controls::ListBox;

/// The form and its controls by `dbuicontrols` position.
pub const FORM: i32 = 35;
pub const CANCEL: u32 = 3227;
pub const OK: u32 = 3228;
pub const LIST: u32 = 3230;
pub const STATS: u32 = 3231;
/// The strings: nothing selected, and a file that did not open. ("Please wait...", 0x7c62 on
/// the hidden label 3232, shows while the original's load event runs; the port's load is done
/// as the click is.)
pub const SELECT_FIRST: u32 = 0x7c66;
pub const COULD_NOT_OPEN: u32 = 0x1bf0;

/// The headings' colours, the eras' dark blue (0, 0, 0.39) and the bonuses' slate (0.18, 0.18,
/// 0.28), which the form's open event gives the two lists (005d54e7, `+0x13c`).
pub const ERA_COLOUR: u32 = 0x0000_0063;
pub const BONUS_COLOUR: u32 = 0x002e_2e47;

/// A line of the list: an era's heading (its string id) or a premade civilization (its place in
/// the catalog).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Era(u32),
    Civilization(u32),
}

/// An open chooser.
#[derive(Debug)]
pub struct Screen {
    pub entries: Vec<Entry>,
    pub list: ListBox,
    /// The chosen civilization's bonuses, as a builder holds them, and its list.
    pub shown: Option<Builder>,
    pub stats: ListBox,
    pub chosen: Option<u32>,
}

/// Why OK did not choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NothingSelected,
    Unreadable,
}

impl Refusal {
    /// The string the refusal shows.
    pub fn string(self) -> u32 {
        match self {
            Refusal::NothingSelected => SELECT_FIRST,
            Refusal::Unreadable => COULD_NOT_OPEN,
        }
    }
}

impl Screen {
    /// The chooser over `catalog`'s premade civilizations, `page` lines of the list and
    /// `stats_page` of the bonus list showing.
    pub fn open(catalog: &Catalog, (page, stats_page): (u32, u32)) -> Screen {
        let mut eras: Vec<u32> = catalog.premade.iter().map(|p| p.group).collect();
        eras.sort_unstable();
        eras.dedup();
        let mut entries = Vec::new();
        for era in eras {
            entries.push(Entry::Era(era));
            for (at, civilization) in catalog.premade.iter().enumerate() {
                if civilization.group == era {
                    entries.push(Entry::Civilization(u32::try_from(at).expect("a few")));
                }
            }
        }
        let count = u32::try_from(entries.len()).unwrap_or(0);
        let made = Screen {
            list: ListBox::new(count, page),
            entries,
            shown: None,
            stats: ListBox::new(0, stats_page),
            chosen: None,
        };
        assert_eq!(made.list.count() as usize, made.entries.len(), "a line an entry");
        assert!(made.chosen.is_none(), "nothing chosen");
        made
    }

    /// The list's rows as the list draws them (it is an `EECBUIListBox`, whose lines
    /// `FillCivAttributeUpgradeList` 00669654 makes): an era's heading flush left, and a
    /// civilization where a bonus of the other list would start, a blank for its percentage and
    /// none for its price.
    pub fn list_rows(&self, catalog: &Catalog, strings: Option<&[u8]>) -> Vec<(bool, [String; 3])> {
        let word = |id: u32| crate::message_box::string(strings, id);
        let rows: Vec<(bool, [String; 3])> = self
            .entries
            .iter()
            .map(|entry| match *entry {
                Entry::Era(id) => (true, [word(id), String::new(), String::new()]),
                Entry::Civilization(at) => {
                    let id = catalog.premade.get(at as usize).map_or(0, |p| p.display);
                    (false, [word(id), "  ".to_owned(), String::new()])
                }
            })
            .collect();
        assert_eq!(rows.len(), self.entries.len(), "a row an entry");
        assert!(rows.first().is_none_or(|l| l.0), "an era's heading first");
        rows
    }

    /// Selects `line`: an era's heading selects nothing (the list moves a selection off a
    /// header, `ChangeSelectionIndex` 00665ba2); a civilization is read from its file in
    /// `folder` and its bonuses listed. Returns the refusal when the file does not read.
    pub fn select(
        &mut self,
        line: u32,
        (catalog, folder): (&Catalog, &Path),
    ) -> Result<(), Refusal> {
        let Some(Entry::Civilization(at)) = self.entries.get(line as usize).copied() else {
            return Ok(());
        };
        self.list.select(line);
        self.chosen = Some(at);
        self.shown = None;
        self.stats = ListBox::new(0, self.stats.page());
        let name = &catalog.premade[at as usize].name;
        let path = file_of(folder, name).ok_or(Refusal::Unreadable)?;
        let builder =
            crate::civ_builder::load(catalog, &path, "").map_err(|_| Refusal::Unreadable)?;
        let count = u32::try_from(builder.bought_lines(catalog).len()).unwrap_or(0);
        self.stats = ListBox::new(count, self.stats.page());
        self.shown = Some(builder);
        assert_eq!(self.list.selected(), Some(line), "selected");
        Ok(())
    }

    /// The nearest civilization below the selected one, or above it, passing over the eras'
    /// headings (`EECBUIListBox::ChangeSelectionIndex` 00665ba2); none at either end.
    pub fn beside(&self, down: bool) -> Option<u32> {
        let count = u32::try_from(self.entries.len()).unwrap_or(0);
        let selected = self.list.selected()?.min(count);
        let named =
            |line: &u32| matches!(self.entries.get(*line as usize), Some(Entry::Civilization(_)));
        let found =
            if down { (selected + 1..count).find(named) } else { (0..selected).rev().find(named) };
        assert!(found.is_none_or(|line| line < count && line != selected), "another line");
        assert!(found.is_none_or(|line| (line > selected) == down), "the way asked");
        found
    }

    /// The bonus list's rows: the chosen civilization's bonuses under their headings, as the
    /// builder's bought list formats them (`RefreshAttributeLines` 006669f8), without their
    /// prices: the chooser's open event clears the list's price flag (`+0x156`, 005d54e7).
    pub fn rows(&self, catalog: &Catalog, strings: Option<&[u8]>) -> Vec<(bool, [String; 3])> {
        let Some(builder) = self.shown.as_ref() else { return Vec::new() };
        let lines = builder.bought_lines(catalog);
        let rows: Vec<Row> = builder.rows(catalog, &lines, (strings, false));
        rows.into_iter()
            .map(|r| {
                let heading = matches!(r.line, Line::Heading { .. });
                let [words, percentage, _] = r.text;
                (heading, [words, percentage, String::new()])
            })
            .collect()
    }

    /// OK: the chosen premade civilization, its file read again (`EEUIEPDCSOk::ProcessEvent`).
    pub fn ok(&self, (catalog, folder): (&Catalog, &Path)) -> Result<u32, Refusal> {
        let at = self.chosen.ok_or(Refusal::NothingSelected)?;
        let name = &catalog.premade[at as usize].name;
        let path = file_of(folder, name).ok_or(Refusal::Unreadable)?;
        crate::civ_builder::load(catalog, &path, "").map_err(|_| Refusal::Unreadable)?;
        assert!((at as usize) < catalog.premade.len(), "a premade civilization");
        Ok(at)
    }
}

/// The folder the premade civilizations' files are in (`Data\Civilizations`, as extracted under
/// the user's `game/data`).
pub fn folder(root: &Path) -> PathBuf {
    root.join("game/data/civilizations")
}

/// The file of premade civilization `name` in `folder`, its name compared without case.
pub(crate) fn file_of(folder: &Path, name: &str) -> Option<PathBuf> {
    let wanted = format!("{name}.civ");
    let found =
        std::fs::read_dir(folder).ok()?.filter_map(Result::ok).map(|e| e.path()).find(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(&wanted))
        });
    assert!(found.as_ref().is_none_or(|p| p.starts_with(folder)), "in the folder");
    found
}

#[cfg(test)]
mod tests {
    use super::{Entry, Refusal, Screen};
    use crate::civ_builder::Catalog;

    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// The list opens with an era's heading and its civilizations, each premade civilization
    /// once; a heading selects nothing; a civilization lists its bonuses; OK with nothing chosen
    /// says so, and with one hands it back.
    #[test]
    fn the_chooser_lists_and_chooses() {
        let root = root();
        let Some(catalog) = Catalog::load(&root) else {
            eprintln!("no game data; skipping");
            return;
        };
        let folder = super::folder(&root);
        if !folder.exists() {
            eprintln!("no civilizations; skipping");
            return;
        }
        let mut screen = Screen::open(&catalog, (12, 10));
        assert!(matches!(screen.entries[0], Entry::Era(_)), "an era first");
        let civilizations =
            screen.entries.iter().filter(|e| matches!(e, Entry::Civilization(_))).count();
        assert_eq!(civilizations, catalog.premade.len(), "every premade civilization once");
        let eras = screen.entries.iter().filter(|e| matches!(e, Entry::Era(_))).count();
        assert_eq!(eras, 4, "four eras");
        assert_eq!(screen.ok((&catalog, &folder)), Err(Refusal::NothingSelected));
        assert!(screen.select(0, (&catalog, &folder)).is_ok());
        assert_eq!(screen.list.selected(), None, "a heading selects nothing");
        assert!(screen.rows(&catalog, None).is_empty(), "no bonuses yet");
        assert!(screen.select(1, (&catalog, &folder)).is_ok());
        assert_eq!(screen.list.selected(), Some(1));
        assert!(!screen.rows(&catalog, None).is_empty(), "its bonuses listed");
        // Down from the last civilization of an era passes the next era's heading; nothing is
        // above the first.
        assert_eq!(screen.beside(false), None, "only a heading above");
        let mut last = screen.list.selected();
        while let Some(line) = screen.beside(true) {
            assert!(matches!(screen.entries[line as usize], Entry::Civilization(_)));
            assert!(screen.select(line, (&catalog, &folder)).is_ok());
            assert!(screen.list.selected() > last, "down");
            last = screen.list.selected();
        }
        assert_eq!(last, Some(u32::try_from(screen.entries.len()).unwrap() - 1), "to the end");
        let at = screen.ok((&catalog, &folder)).unwrap();
        assert_eq!(Some(at), screen.chosen);
        assert_eq!(Refusal::NothingSelected.string(), 0x7c66);
    }
}

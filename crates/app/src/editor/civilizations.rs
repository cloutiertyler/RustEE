//! The players tab's civilization combo box (`FillPlayerControls_0056a60b`): "<NONE>" (string
//! 0x32c9), the premade civilizations (`dbpremadecivs`) and the files of a folder. Choosing one
//! loads the civilization into the player (`EEApplyCivilizationFile` 00668465: both point
//! counters 0, the name set, then each code priced and bought, the points available 0 at the
//! end; `game::civilization_record::Record::premade`) and applies each power to the player's
//! classes (`EECivilization::Buy` 00521c4b).
//!
//! The saved file keeps the civilization's record (`scenario-players-format.md` 15): the codes,
//! the points available (`+0x34`) and earned (`+0x38`), two flags and the name. The port's
//! game setup applies the powers the record holds (`Sim::civilization_powers`), so writing the
//! record is what the original's live application comes to **[port: the original also changes
//! the classes in the running world, which a file does not keep]**. The files are the player's
//! own, which the Civilization Builder writes (`crate::civ_builder::folder`), by their names.

use super::Editing;
use std::path::Path;

/// One line of the combo box: a civilization to give a player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Choice {
    pub name: String,
    pub codes: Vec<u32>,
    /// The record's points available (`+0x34`) and earned (`+0x38`) once loaded.
    pub words: (u32, u32),
}

/// The record's signed counter as the file's word.
fn unsigned(value: i32) -> u32 {
    u32::from_ne_bytes(value.to_ne_bytes())
}

/// The premade civilizations, read from the user's files, in the table's order, then player
/// `person`'s own, sorted; none without the databases.
pub(super) fn load(root: &Path, person: &str) -> Vec<Choice> {
    let Some(catalog) = crate::civ_builder::Catalog::load(root) else { return Vec::new() };
    let folder = crate::predefined_civ::folder(root);
    let premade = catalog.premade.iter().filter_map(|premade| {
        let path = crate::predefined_civ::file_of(&folder, &premade.name)?;
        read(&catalog, &path, &premade.name)
    });
    let mut choices: Vec<Choice> = premade.collect();
    let own = crate::civ_builder::folder(root, person);
    let files = crate::civ_builder::names(&own).into_iter().take(FILES_MAX);
    choices.extend(files.filter_map(|name| {
        let path = crate::predefined_civ::file_of(&own, &name)?;
        read(&catalog, &path, &name)
    }));
    assert!(choices.len() <= 64 + FILES_MAX, "the premade ones and a folder's");
    assert!(choices.iter().all(|c| c.codes.len() <= scenario::players::POWER_CODES_MAX as usize));
    choices
}

/// The most of a player's own files listed.
const FILES_MAX: usize = 1024;

/// The civilization of the file at `path`, called `plain` when it has no name of its own.
fn read(catalog: &crate::civ_builder::Catalog, path: &Path, plain: &str) -> Option<Choice> {
    use game::civilization_record::{Record, pack};
    let bytes = std::fs::read(path).ok()?;
    let parsed = game::civilization::Civilization::parse(&bytes).ok()?;
    let name = String::from_utf8_lossy(parsed.name).trim().to_owned();
    let name = if name.is_empty() { plain.to_owned() } else { name };
    let codes: Vec<u16> = parsed.powers().map(|p| pack(p.category, p.slot)).collect();
    let record = Record::premade(catalog.categories(), name.as_bytes(), &codes);
    let words = (unsigned(record.available), unsigned(record.total));
    let codes: Vec<u32> = record.powers().iter().map(|c| u32::from(*c)).collect();
    assert!(!name.is_empty(), "a line to show");
    assert!(codes.len() <= scenario::players::POWER_CODES_MAX as usize, "as the file holds");
    Some(Choice { name, codes, words })
}

/// The civilization of the file at `path`, as the players tab lists the player's own files;
/// none without the databases or a file that reads.
pub(super) fn of_file(root: &Path, path: &Path) -> Option<Choice> {
    let catalog = crate::civ_builder::Catalog::load(root)?;
    let plain = path.file_stem()?.to_str()?;
    let choice = read(&catalog, path, plain)?;
    assert!(!choice.name.is_empty(), "a name");
    Some(choice)
}

/// The line of civilization `name` in the list: 0 for none, and `None` for one it lacks.
pub(super) fn line_of(name: &str, choices: &[Choice]) -> Option<usize> {
    let line = if name.is_empty() {
        Some(0)
    } else {
        choices.iter().position(|c| c.name.eq_ignore_ascii_case(name)).map(|at| at + 1)
    };
    assert!(line.is_none_or(|l| l <= choices.len()), "a line of the list");
    assert!(line != Some(0) || name.is_empty(), "only none is the first");
    line
}

impl Editing {
    /// The civilization player `player` has, empty for none.
    pub(super) fn civilization_of(&self, player: u32) -> String {
        assert!(!self.players.is_empty(), "a players chunk");
        let mut name = String::new();
        let _ = scenario::players::read(
            &self.players,
            &mut |p| {
                if p.index == player {
                    name = String::from_utf8_lossy(p.civilization).into_owned();
                }
            },
            &mut |_| {},
        );
        name
    }

    /// Gives player `player` the civilization of line `line` of the list: none, then `choices`.
    /// Whether it changed.
    pub(super) fn choose_civilization(
        &mut self,
        player: u32,
        line: usize,
        choices: &[Choice],
    ) -> bool {
        if line > choices.len() || line_of(&self.civilization_of(player), choices) == Some(line) {
            return false;
        }
        let none = Choice { name: String::new(), codes: Vec::new(), words: (0, 0) };
        let choice = line.checked_sub(1).and_then(|at| choices.get(at)).unwrap_or(&none);
        assert!(line <= choices.len(), "a line of the list");
        self.give_civilization(player, choice)
    }

    /// Gives player `player` the civilization `choice` (`EEApplyCivilizationFile` 00668465),
    /// whatever it had; whether the chunk has the player.
    pub(super) fn give_civilization(&mut self, player: u32, choice: &Choice) -> bool {
        let given = (choice.name.as_bytes(), &choice.codes[..], choice.words);
        let mut out = vec![0u8; self.players.len() + given.0.len() * 2 + given.1.len() * 4 + 64];
        let made = scenario::players::set_civilization(&self.players, player, given, &mut out);
        let Ok(Some(length)) = made else { return false };
        out.truncate(length as usize);
        self.players = out;
        assert!(self.civilization_of(player).as_bytes() == given.0, "the civilization reads back");
        assert!(!self.players.is_empty(), "a players chunk");
        true
    }
}

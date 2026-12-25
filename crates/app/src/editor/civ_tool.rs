//! The editor's Civilization Builder button and the builder over the editor.
//!
//! **The button** (`CreateScenarioEditorMainButtons_0058e79a`, control 0x11): 31 texels square
//! at (307, 567), 12 right of the last tab's right edge (`_DAT_0082598c`), its icon the 32-texel
//! square of `textures\SE Buttons` at (192, 116) and, pressed, at (224, 116), and its tip
//! "Civilization Builder Tool" (0x2159). It shows on every tab, as the tabs do.
//!
//! **The builder** opens over the editor as the Game Tools menu's does, its Save, Load and Exit
//! shown, with the editor's flag set (`FUN_00668925`, `DAT_0094351d`; the menus' half is
//! `crate::menus::civ`). Exit closes it back to the editor. While it is open the editor takes no
//! input.
//!
//! **A file saved** (`CivBuilderWriteCivilizationFile_00668089`, its branch under the editor's
//! flag): every player from 1 to the players in use whose civilization's name with `.civ` after
//! it is the file's name is listed, and `EEAResetAllPlayerInfo` (006691a0, `Execute` 00404df2)
//! gives each of them the file again. The port compares the names as Windows compares file names,
//! ignoring case **[likely: the comparison's function is an import, `PTR_00823b30`]**, and gives
//! each listed player the file's civilization as the players tab's combo box does
//! (`civilizations`), one step of the history for them all.

use super::Editing;
use super::civilizations::Choice;

use super::panel::{Action, Control, button, rect};
use crate::menus::Menus;
use std::path::Path;

/// The button's rectangle on the design.
pub(super) const BUTTON: (f32, f32, f32, f32) = (307.0, 567.0, 31.0, 31.0);
/// Its icon's corner in the texture, and the pressed one's.
pub(super) const ICONS: [(f32, f32); 2] = [(192.0, 116.0), (224.0, 116.0)];
/// Its tip, with what it says without the user's strings.
pub(super) const TIP: (u32, &str) = (0x2159, "Civilization Builder Tool");

/// The button, captioned for a missing texture.
pub(super) fn controls(all: &mut Vec<Control>) {
    let (left, top, width, height) = BUTTON;
    all.push(button(rect(left, top, width, height), "Civ", Action::CivBuilder, false));
    assert!(left + width <= super::panel::DESIGN.0, "on the design");
    assert!(top + height <= super::panel::DESIGN.1, "on the design");
}

/// The builder while it is open over the editor, and the input it has yet to see.
#[derive(Default)]
pub(super) struct Overlay {
    menus: Option<Menus>,
    events: Vec<platform::Event>,
}

impl Overlay {
    /// Opens the builder when it was `asked` for and none is open; nothing when its forms
    /// cannot be read.
    fn open(&mut self, root: &Path, asked: bool) {
        if !asked || self.menus.is_some() {
            return;
        }
        let mut menus = Menus::for_editor(root);
        let opened = menus.as_mut().is_some_and(Menus::open_builder_for_editor);
        if !opened {
            eprintln!("the Civilization Builder's forms could not be read");
            return;
        }
        self.menus = menus;
        self.events.clear();
        assert!(self.menus.is_some(), "open");
    }

    /// The frame's input: the builder opens when it was `asked` for, and keeps the events while
    /// it is open, the editor getting none.
    pub(super) fn frame<'a>(
        &mut self,
        (root, asked): (&Path, bool),
        input: crate::Input<'a>,
    ) -> crate::Input<'a> {
        self.open(root, asked);
        if self.menus.is_none() {
            return input;
        }
        self.events.extend_from_slice(input.events);
        assert!(self.events.len() < 1 << 20, "taken every frame");
        crate::Input { events: &[], held: &[], ..input }
    }

    /// Draws the open builder with the frame's events; the file it saved, if it saved one. The
    /// builder closes once its Exit was pressed.
    pub(super) fn draw(
        &mut self,
        (mouse, now): ((i32, i32), u64),
        size: (u32, u32),
        pixels: &mut [u32],
    ) -> Option<std::path::PathBuf> {
        let menus = self.menus.as_mut()?;
        let events = std::mem::take(&mut self.events);
        let mut canvas = view::interface::Canvas::new(pixels);
        menus.frame_over_game(&events, (mouse, now), size, &mut canvas);
        // The port's editor sounds only the status box's clicks, so the builder's are let go [port].
        let _ = menus.take_sounds();
        let session = menus.tools.session.as_mut()?;
        let saved = session.saved.take();
        assert!(session.editor, "the editor's builder");
        if session.closed.is_some() {
            self.menus = None;
        }
        assert!(self.events.is_empty(), "seen");
        saved
    }
}

/// Whether a player whose civilization is `civilization` uses the file `file` (`00668089`: the
/// name with `.civ` after it against the file's name).
pub(super) fn uses(civilization: &str, file: &Path) -> bool {
    let Some(name) = file.file_name().and_then(|n| n.to_str()) else { return false };
    let named = format!("{civilization}{}", ".civ");
    let uses = !civilization.is_empty() && named.eq_ignore_ascii_case(name);
    assert!(!uses || named.len() == name.len(), "the same name");
    uses
}

impl Editing {
    /// The civilization `choice`, read from the file the builder saved at `file`, given again
    /// to every player who uses it (`EEAResetAllPlayerInfo`); how many players took it.
    pub(super) fn reset_civilizations(&mut self, file: &Path, choice: &Choice) -> u32 {
        let listed: Vec<u32> = self
            .player_rows()
            .iter()
            .filter(|row| uses(&self.civilization_of(row.index), file))
            .map(|row| row.index)
            .collect();
        if listed.is_empty() {
            return 0;
        }
        self.checkpoint();
        let mut given = 0u32;
        for player in &listed {
            given += u32::from(self.give_civilization(*player, choice));
        }
        assert!(given as usize <= listed.len(), "at most each listed");
        assert!(listed.iter().all(|p| *p > 0), "never the world");
        given
    }
}

#[cfg(test)]
mod tests {
    use super::{BUTTON, uses};
    use std::path::Path;

    /// With the user's data, a civilization saved under a file named as the first two players'
    /// civilization goes to both, a player of another civilization keeps its own, one step of
    /// the history takes it back, and a file no player uses changes nothing.
    #[test]
    fn a_saved_civilization_goes_to_the_players_using_it() {
        use super::super::tests::{root, waterloo};
        let Some((mut editing, copy)) = waterloo("civ-tool") else { return };
        let choices = super::super::civilizations::load(&root(), "nobody");
        let [first, second, ..] = &choices[..] else { return };
        let rows = editing.player_rows();
        let [a, b, c, ..] = &rows[..] else { return };
        let mut named = second.clone();
        named.name = "Tested".to_owned();
        assert!(editing.give_civilization(a.index, &named));
        assert!(editing.give_civilization(b.index, &named));
        assert!(editing.give_civilization(c.index, first));
        let file = Path::new("Users/Player/Civs/tested.civ");
        assert_eq!(editing.reset_civilizations(file, first), 2, "the two using it");
        assert_eq!(editing.civilization_of(a.index), first.name);
        assert_eq!(editing.civilization_of(b.index), first.name);
        assert_eq!(editing.civilization_of(c.index), first.name, "its own all along");
        assert!(editing.step_back(), "one step");
        assert_eq!(editing.civilization_of(a.index), "Tested", "back");
        assert_eq!(editing.reset_civilizations(Path::new("Other.civ"), first), 0, "no one");
        std::fs::remove_file(&copy).unwrap();
    }

    /// The button stands 12 right of the last tab (at 264, 31 wide) on the tabs' row.
    #[test]
    fn the_button_stands_right_of_the_tabs() {
        let last_tab_right = 6.0 * 44.0 + 31.0;
        assert_eq!(BUTTON.0, last_tab_right + 12.0);
        assert_eq!(BUTTON.1, 567.0, "the tabs' row");
    }

    /// A player uses a file named as its civilization with `.civ`, in any case; none uses one
    /// of another name, and no civilization uses nothing.
    #[test]
    fn a_player_uses_the_file_of_its_civilizations_name() {
        let file = Path::new("game/Users/Player/Civs/Greeks.civ");
        assert!(uses("Greeks", file));
        assert!(uses("greeks", file), "as Windows compares names");
        assert!(!uses("Greek", file));
        assert!(!uses("", Path::new(".civ")), "no civilization");
    }
}

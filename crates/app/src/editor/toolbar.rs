//! The editor's file buttons and its hotkeys.
//!
//! **The buttons** (`CreateQuickSaveLoadButtons` 0058eca2, table `DAT_008ae0a0`): six icons of
//! `textures\SE Buttons` along y 567, right of the tabs, 31 square and 35 apart: Quick Load, Quick
//! Save, Save, Load, Test and Exit. Test plays the scenario (`EESEATestScenario`), Load opens the
//! load screen over the scenarios (`EESEELoadScenario` 0059f396), and Exit asks "Save scenario
//! before exiting?" (0x271e, `EESEEExitScenario` 0059f550): Yes opens the save screen and leaves
//! once it closes (the form's `+0x2b7`, which `Open` 0058f363 reads), No leaves at once and
//! Cancel stays. Leaving goes back to the menus (`ExitEditor` 0058f2b8). The Civilization
//! Builder button left of them (0x11, string 0x2159) is `civ_tool`'s.
//!
//! **The keys** (`EEUIFScenarioEditor::UpdateKeyboard` 0058f997 and the constructor's hotkeys):
//! the semicolon quick saves and the slash quick loads, Control with S saves the triggers alone
//! and with L loads them, and while the player's combo box shows, 1 to 8 choose a player and,
//! with Alt, 9 to 16.

use super::panel::{Action, Control, button, rect};
use crate::hud::Hud;
use crate::message_box::{MessageBox, Then};
use view::layout::Rectangle;

/// A file button: what it does, its left edge and its icon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FileButton {
    pub action: Action,
    left: f32,
    /// The icon's corner in the texture, 32 texels square.
    pub icon: (f32, f32),
}

const BUTTON_TOP: f32 = 567.0;
const BUTTON_SIDE: f32 = 31.0;

/// The table's six entries, as it gives them: x, then the icon's corner (its pressed one is 32
/// texels right of it).
pub(super) const BUTTONS: [FileButton; 6] = [
    FileButton { action: Action::QuickLoad, left: 415.0, icon: (128.0, 114.0) },
    FileButton { action: Action::QuickSave, left: 450.0, icon: (0.0, 196.0) },
    FileButton { action: Action::Save, left: 485.0, icon: (64.0, 114.0) },
    FileButton { action: Action::Load, left: 520.0, icon: (0.0, 114.0) },
    FileButton { action: Action::Test, left: 555.0, icon: (64.0, 196.0) },
    FileButton { action: Action::Exit, left: 590.0, icon: (128.0, 196.0) },
];

/// The buttons, captioned for a missing texture.
pub(super) fn controls(all: &mut Vec<Control>) {
    let captions = ["QL", "QS", "Save", "Load", "Test", "Exit"];
    for (each, caption) in BUTTONS.iter().zip(captions) {
        let r = rect(each.left, BUTTON_TOP, BUTTON_SIDE, BUTTON_SIDE);
        all.push(button(r, caption, each.action, false));
    }
    assert!(all.len() >= BUTTONS.len(), "every button");
    assert!(all.iter().all(|c| c.rect.right <= super::panel::DESIGN.0), "on the design");
}

/// The tips of the buttons that show an icon alone: the tabs' (their table's ids), the file
/// buttons', the unit kinds' (`DAT_008add50`), the rotation's and Hide UI's.
const TIPS: [(Action, u32, &str); 16] = [
    (Action::CivBuilder, super::civ_tool::TIP.0, super::civ_tool::TIP.1),
    (Action::QuickLoad, 0x2140, "Quick Load"),
    (Action::QuickSave, 0x2141, "Quick Save"),
    (Action::Save, 0x1b59, "Save Scenario"),
    (Action::Load, 0x1b58, "Load Scenario"),
    (Action::Test, 0x2142, "Test Scenario"),
    (Action::Exit, 0x213f, "Exit"),
    (Action::UnitFilter(0), 0x2135, "Land Units"),
    (Action::UnitFilter(1), 0x2139, "Air Units"),
    (Action::UnitFilter(2), 0x2136, "Naval Units"),
    (Action::UnitFilter(3), 0x2138, "Structures"),
    (Action::UnitFilter(4), 0x2137, "Heroes"),
    (Action::UnitFilter(5), 0x2134, "Resources"),
    (Action::Rotate(1), 0x2144, "Rotate"),
    (Action::HideUi, 0x215a, "Hide UI"),
    (Action::OpenBox(super::boxes::PanelBox::Owner), 0x5026, "Players"),
];

/// Each tip in the user's words, with its control's action; `tabs` the tabs' names.
pub(super) fn tips(
    string: &dyn Fn(u32) -> Option<String>,
    tabs: &[String],
) -> Vec<(Action, String)> {
    let mut tips: Vec<(Action, String)> = TIPS
        .iter()
        .map(|(action, id, plain)| {
            let word = string(*id).filter(|t| !t.trim().is_empty());
            (*action, word.unwrap_or_else(|| (*plain).to_owned()))
        })
        .collect();
    tips.extend(
        super::panel::TABS.iter().zip(tabs).map(|((t, _, _), n)| (Action::Tab(*t), n.clone())),
    );
    for (stance, (id, plain)) in super::diplomacy_page::STANCE_TIPS.into_iter().enumerate() {
        let key = super::diplomacy_page::tip_key(
            Action::Diplomacy(super::diplomacy_page::Press::Stance(1, 2)),
            stance == 1,
        );
        let word = string(id).filter(|t| !t.trim().is_empty());
        tips.push((key, word.unwrap_or_else(|| plain.to_owned())));
    }
    assert!(tips.len() >= TIPS.len(), "a tip each");
    assert!(tips.iter().all(|(_, tip)| !tip.is_empty()), "words");
    tips
}

/// The tip of the control under design point `at`, drawn over it (under it at the screen's top).
pub(super) fn tip(
    controls: &[Control],
    tips: &[(Action, String)],
    at: (f32, f32),
) -> Option<Control> {
    let action = super::panel::hit(controls, at)?;
    let anchor = controls.iter().rev().find(|c| c.action == Some(action))?;
    let key = super::diplomacy_page::tip_key(action, anchor.on);
    let (_, text) = tips.iter().find(|(each, _)| *each == key)?;
    Some(tip_box(text, anchor.rect, action))
}

/// The box of a tip's `text` over the control at `anchor`, or under it at the screen's top.
pub(super) fn tip_box(text: &str, anchor: Rectangle, action: Action) -> Control {
    #[allow(clippy::cast_precision_loss, reason = "a short text")]
    let width = text.chars().count() as f32 * 7.0 + 10.0;
    let left = anchor.left.min(super::panel::DESIGN.0 - width).max(0.0);
    let top = if anchor.top > 20.0 { anchor.top - 18.0 } else { anchor.bottom + 2.0 };
    let mut shown = button(rect(left, top, width, 16.0), text, action, false);
    shown.widget = super::panel::Widget::EditBox;
    assert!(shown.rect.left >= 0.0, "on the design");
    assert!(!shown.text.is_empty(), "words");
    shown
}

/// What the editor does next as it ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Leave {
    /// Back to the menus.
    Menus,
    /// The editor again, on this scenario (the load screen's choice).
    Edit(std::path::PathBuf),
}

/// What Exit's question was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    Save,
    Leave,
    Stay,
}

/// The string Exit asks, and the two answers as the box's controls.
const EXIT_QUESTION: u32 = 0x271e;
const YES: Then = Then::Control(1);
const NO: Then = Then::Control(2);

/// Exit's question over the editor, while it is asked: a form to draw the box with, and the box.
pub(super) struct Asking {
    form: Hud,
    shown: MessageBox,
}

impl Asking {
    /// The question, or none when the form cannot be read.
    pub(super) fn open(root: &std::path::Path) -> Option<Asking> {
        let form = Hud::load(root, crate::saves::SAVE_FORM).ok()?;
        let shown = MessageBox::yes_no_cancel(form.strings(), EXIT_QUESTION, YES, NO);
        assert!(shown.labels.iter().all(Option::is_some), "three answers");
        Some(Asking { form, shown })
    }

    /// What the person answered this frame; Escape is Cancel.
    pub(super) fn input(&self, events: &[platform::Event]) -> Option<Answer> {
        let layout = self.shown.layout(crate::display::frame(), 0);
        let answer = events.iter().find_map(|event| match *event {
            platform::Event::KeyDown(platform::KEY_ESCAPE) => Some(Answer::Stay),
            platform::Event::MouseUp { button: platform::Button::Left, x, y } => {
                #[allow(clippy::cast_precision_loss, reason = "pixels")]
                let pressed = self.shown.button_at(&layout, (x as f32, y as f32))?;
                Some(match self.shown.answer(pressed) {
                    YES => Answer::Save,
                    NO => Answer::Leave,
                    Then::Control(_) | Then::Close => Answer::Stay,
                })
            }
            _ => None,
        });
        assert!(answer.is_none() || !events.is_empty(), "only input answers");
        answer
    }

    pub(super) fn draw(&self, (width, height): (u32, u32), pixels: &mut [u32]) {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let mut canvas = view::interface::Canvas::new(pixels);
        self.form.draw_message_box(&self.shown, (width, height), &mut canvas);
    }
}

/// What a hotkey does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hotkey {
    Press(Action),
    /// The player's combo box takes this line.
    Player(u32),
}

/// What the key with DirectInput code `code` does while `held` are down: the editor's own keys;
/// `players` is how many the player's combo box lists, or none when it does not show.
pub(super) fn hotkey(
    code: u8,
    (control, alt): (bool, bool),
    players: Option<u32>,
) -> Option<Hotkey> {
    let key = match code {
        0x27 => Hotkey::Press(Action::QuickSave),
        0x35 => Hotkey::Press(Action::QuickLoad),
        0x1f if control => Hotkey::Press(Action::SaveTriggers),
        0x26 if control => Hotkey::Press(Action::LoadTriggers),
        2..=9 => {
            let line = u32::from(code - 2) + if alt { 8 } else { 0 };
            return players.filter(|count| line < *count).map(|_| Hotkey::Player(line));
        }
        _ => return None,
    };
    assert!(!matches!(key, Hotkey::Player(_)), "a digit answered above");
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The six buttons stand where the table puts them, right of the tabs and left of the preview,
    /// none over another.
    #[test]
    fn the_buttons_stand_as_the_table_says() {
        let mut all = Vec::new();
        controls(&mut all);
        assert_eq!(all.len(), 6);
        assert_eq!((all[0].rect.left, all[5].rect.right), (415.0, 621.0));
        assert!(all.windows(2).all(|w| w[0].rect.right < w[1].rect.left), "apart");
        assert_eq!(all[5].action, Some(Action::Exit));
    }

    /// A button under the mouse shows its tip over it, one at the screen's top under it, and the
    /// map none.
    #[test]
    fn a_button_shows_its_tip() {
        let mut all = Vec::new();
        controls(&mut all);
        all.push(button(rect(0.0, 0.0, 35.0, 25.0), "", Action::UnitFilter(0), false));
        let tips = tips(&|_| None, &[]);
        let exit = tip(&all, &tips, (600.0, 580.0)).unwrap();
        assert_eq!((exit.text.as_str(), exit.rect.bottom), ("Exit", 565.0));
        let land = tip(&all, &tips, (10.0, 10.0)).unwrap();
        assert_eq!((land.text.as_str(), land.rect.top), ("Land Units", 27.0));
        assert!(tip(&all, &tips, (300.0, 300.0)).is_none());
    }

    /// A diplomacy button's tip is its stance's (`UpdateBitmaps` 00567211): 0x2198 for an
    /// allied pair, 0x2199 for a hostile one, whichever pair the button is.
    #[test]
    fn a_stance_button_tips_its_stance() {
        use super::super::diplomacy_page::Press;
        let pair = |p, q, hostile, left| {
            let r = rect(left, 100.0, 22.0, 22.0);
            button(r, "", Action::Diplomacy(Press::Stance(p, q)), hostile)
        };
        let all = vec![pair(1, 2, false, 100.0), pair(1, 3, true, 130.0)];
        let words = |id| (id == 0x2199).then(|| "Enemies now".to_owned());
        let tips = tips(&words, &[]);
        let allied = tip(&all, &tips, (110.0, 110.0)).unwrap();
        assert!(allied.text.starts_with("Players currently Allies."), "the plain words");
        let hostile = tip(&all, &tips, (140.0, 110.0)).unwrap();
        assert_eq!(hostile.text, "Enemies now", "the user's string 0x2199");
    }

    /// The keys of 0058f997 and the constructor: a digit chooses a player only while the combo
    /// box shows and only one it lists, Alt adding eight; S and L only act with Control.
    #[test]
    fn the_editors_keys() {
        let plain = |code| hotkey(code, (false, false), Some(16));
        assert_eq!(plain(0x27), Some(Hotkey::Press(Action::QuickSave)));
        assert_eq!(plain(0x35), Some(Hotkey::Press(Action::QuickLoad)));
        assert_eq!((plain(0x1f), plain(0x26)), (None, None));
        assert_eq!(hotkey(0x1f, (true, false), None), Some(Hotkey::Press(Action::SaveTriggers)));
        assert_eq!(hotkey(0x26, (true, false), None), Some(Hotkey::Press(Action::LoadTriggers)));
        assert_eq!(plain(2), Some(Hotkey::Player(0)));
        assert_eq!(hotkey(9, (false, true), Some(16)), Some(Hotkey::Player(15)));
        assert_eq!(hotkey(9, (false, true), Some(8)), None, "past the players");
        assert_eq!(hotkey(2, (false, false), None), None, "no box shown");
    }
}

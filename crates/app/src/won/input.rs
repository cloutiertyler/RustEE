//! The mouse and keys on the lobby's screens (`notes/neoee_host.md` 9): which component is
//! under the pointer, the hover and pressed states the skins draw, clicks on buttons, tabs and
//! check boxes, a combo box's open list, the colour chooser's popup, and typing into an input
//! box. What a person did comes out as [`Action`]s, which the room's panel
//! (`won::room::RoomPanel::act`) and the screen's owner act on.
//!
//! The controls are WON's (`WONButton`, `WONComboBox`, `InputBox`) and out of the port's scope
//! beyond what the screens need **[likely: a press arms a control, a release over it
//! activates it, as Windows controls do]**. The colour chooser is Empire Earth's
//! (`EELobbyColorChooser`): its hover is the swatch under the pointer, columns and rows from 8
//! pixels in, 28 apart, 20 wide, else none (`MouseMove` 00677203); a release on a swatch not
//! taken picks it and closes the popup (00677270); it opens centred under its button
//! (`EELobbyColorButton::HandleActivate` 0067706e).

use super::controls::{CHOOSER_SIDE, SWATCH, SWATCH_MARGIN, SWATCH_STEP};
use super::scroll::{Bar, Part};
use super::skin::State;
use super::tree::{Id, Rect, Tree};
use std::collections::BTreeMap;

/// What the person did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// A button was clicked.
    Clicked(Id),
    /// A check box was clicked: its check is now `checked`.
    Toggled { id: Id, checked: bool },
    /// A combo box's entry was chosen.
    Selected { combo: Id, entry: i32 },
    /// A tab control's tab was chosen.
    Tab { tabs: Id, index: usize },
    /// A colour button's chooser picked a colour.
    Colour { button: Id, colour: u8 },
    /// Return in an input box: its text, which is then cleared.
    Entered { id: Id, text: String },
}

/// An open colour chooser: its button, its place on the screen, the hovered swatch and the
/// colours others hold, which it does not draw or give (0067948e fills them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chooser {
    pub button: Id,
    pub rect: Rect,
    pub hovered: i32,
    pub taken: [bool; 16],
}

/// An open combo box list: the combo, the list's place on the screen, its row height, how far
/// it is scrolled, and what the button holds of its bar (`won::scroll`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenList {
    pub combo: Id,
    pub rect: Rect,
    pub row: i32,
    /// The rows' whole height, and how many pixels of it are above the first shown.
    pub content: i32,
    pub offset: i32,
    /// A press began on the bar, and the thumb is held this far below its top.
    pub on_bar: bool,
    pub grip: Option<i32>,
}

impl OpenList {
    /// The list's scroll bar, when its rows do not fit inside its outline.
    pub fn bar(&self) -> Option<Bar> {
        assert!(self.row > 0, "rows with height");
        assert!(self.content >= self.row, "an entry at least");
        Bar::of(self.rect, (self.rect.height - 2, self.content), self.offset)
    }

    /// The entry under `point`, of `count`.
    fn entry_at(&self, point: (i32, i32), count: i32) -> Option<i32> {
        let bar = self.bar();
        let on_rows = self.rect.contains(point) && bar.is_none_or(|b| !b.rect.contains(point));
        let entry = (point.1 - self.rect.y - 1 + self.offset).max(0) / self.row.max(1);
        assert!(entry >= 0, "a line of the list");
        (on_rows && entry < count).then_some(entry)
    }
}

/// The input's state on one screen.
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub hovered: Option<Id>,
    pub pressed: Option<Id>,
    pub focus: Option<Id>,
    pub list: Option<OpenList>,
    pub chooser: Option<Chooser>,
    /// The window's foot, which a list that would cross it opens above its combo to clear.
    pub foot: Option<i32>,
}

/// What a combo box's height has over its list's rows: the input box's 6 and the combo's 2
/// (`original-lan-dropdown.png`: rows 17 apart under a combo 25 high).
const COMBO_OVER_ROW: i32 = 8;

/// The most characters an input box takes.
pub const INPUT_CHARACTERS_MAX: usize = 256;
/// A combo list's height when its script gives none.
pub const LIST_HEIGHT_DEFAULT: i32 = 200;

/// A component's rectangle on the screen whose root is `root`: its own, moved by every
/// container it sits in up to the root.
pub fn screen_rect(tree: &Tree, root: Id, id: Id) -> Rect {
    let mut rect = tree.node(id).rect;
    let mut at = id;
    for _ in 0..tree.nodes.len() {
        if at == root {
            break;
        }
        let Some(holder) = tree.holder(at) else { break };
        if holder != root {
            let outer = tree.node(holder).rect;
            (rect.x, rect.y) = (rect.x + outer.x, rect.y + outer.y);
        }
        at = holder;
    }
    rect
}

/// The children a component shows: those added, or a tab control's area's current page alone.
pub fn shown(tree: &Tree, id: Id) -> Vec<Id> {
    let node = tree.node(id);
    let Some(holder) = node.parent else { return node.added.clone() };
    let tabs = &tree.node(holder).props;
    if tabs.parts[0] != Some(id) || tabs.tabs.is_empty() {
        return node.added.clone();
    }
    let current = tabs.tabs.get(tabs.current_tab).map(|t| t.1);
    node.added.iter().copied().filter(|&c| Some(c) == current).collect()
}

/// The topmost visible component under `point` (screen coordinates) on the screen `root`, the
/// last drawn first; a component takes the point when none it shows does.
pub fn hit(tree: &Tree, root: Id, point: (i32, i32)) -> Option<Id> {
    let mut at = root;
    let mut origin = (0, 0);
    if !tree.node(root).props.visible {
        return None;
    }
    for _ in 0..tree.nodes.len() {
        let mut next = None;
        for &child in shown(tree, at).iter().rev() {
            let node = tree.node(child);
            let mut rect =
                Rect { x: origin.0 + node.rect.x, y: origin.1 + node.rect.y, ..node.rect };
            // A tab not chosen is drawn lower and cut short (`Tree::tab_shift`).
            if let Some((dx, dy, height)) = tree.tab_shift(at, child) {
                rect = Rect { x: rect.x + dx, y: rect.y + dy, height, ..rect };
            }
            if node.props.visible && rect.contains(point) && !see_through(node) {
                next = Some((child, (rect.x, rect.y)));
                break;
            }
        }
        let Some((child, place)) = next else { break };
        (at, origin) = (child, place);
    }
    assert!(at == root || tree.node(at).props.visible, "only what is drawn");
    (at != root).then_some(at)
}

/// A frame drawn around other components, holding none, which a click passes through to what it
/// frames: `ChatCtrl.cfg` adds its `InputFrame` (an `MS3DFrame`) after the chat input it
/// borders, so the last drawn over the input is the frame, and the input must still take the
/// click **[likely: the original's chat input takes it]**.
fn see_through(node: &super::tree::Node) -> bool {
    let frame = matches!(
        node.kind.to_ascii_lowercase().as_str(),
        "ms3dframe" | "msetchedframegroup" | "msseperator"
    );
    frame && node.added.is_empty()
}

/// The colour chooser's swatch under a point inside it (00677203): `col + 4 · row`, or −1.
pub fn swatch_at((x, y): (i32, i32)) -> i32 {
    let place = |v: i32| {
        let inside = v - SWATCH_MARGIN;
        (inside >= 0 && inside % SWATCH_STEP < SWATCH).then_some(inside / SWATCH_STEP)
    };
    let index = match (place(x), place(y)) {
        (Some(column), Some(row)) => column + 4 * row,
        _ => -1,
    };
    assert!(index >= -1, "a swatch or none");
    index
}

/// Checks the radio button `id` and clears the other radio buttons its container holds: a
/// click on one checks it, and checking one clears the rest of its group (`CreateGameDialog`'s
/// four share a container, and `FUN_007e1920` checks the first to clear the other three)
/// **[likely: WON's radio group is its container]**.
pub fn check_radio(tree: &mut Tree, id: Id) {
    let siblings = tree.holder(id).map(|h| tree.node(h).added.clone()).unwrap_or_default();
    for sibling in siblings {
        if sibling != id && tree.node(sibling).kind.eq_ignore_ascii_case("wonradiobutton") {
            tree.node_mut(sibling).props.checked = false;
        }
    }
    assert!(tree.node(id).kind.eq_ignore_ascii_case("wonradiobutton"), "a radio button");
    tree.node_mut(id).props.checked = true;
    assert!(tree.node(id).props.checked, "checked");
}

/// Whose a kind is: what a press and release on it does.
fn kind(tree: &Tree, id: Id) -> String {
    tree.node(id).kind.to_ascii_lowercase()
}

impl Input {
    /// The states the painter draws: the pressed component pressed, the hovered one over.
    pub fn states(&self) -> BTreeMap<Id, State> {
        let mut states = BTreeMap::new();
        if let Some(id) = self.hovered {
            states.insert(id, State::Over);
        }
        if let Some(id) = self.pressed.filter(|&p| Some(p) == self.hovered) {
            states.insert(id, State::Pressed);
        }
        assert!(states.len() <= 2, "two at most");
        states
    }

    /// The pointer moved to `point`.
    pub fn moved(&mut self, tree: &Tree, root: Id, point: (i32, i32)) {
        if let Some(chooser) = &mut self.chooser {
            let inside = (point.0 - chooser.rect.x, point.1 - chooser.rect.y);
            chooser.hovered = if chooser.rect.contains(point) { swatch_at(inside) } else { -1 };
            self.hovered = None;
            return;
        }
        if let Some(list) = &mut self.list
            && let Some((bar, grip)) = list.bar().zip(list.grip)
        {
            list.offset = bar.dragged(grip, point.1);
        }
        let over = hit(tree, root, point).filter(|&id| tree.node(id).props.enabled);
        self.hovered = over;
        assert!(self.hovered.is_none_or(|id| tree.node(id).props.enabled), "enabled");
    }

    /// The left button went down at `point`.
    pub fn pressed(&mut self, tree: &Tree, root: Id, point: (i32, i32)) {
        if let Some(list) = &mut self.list {
            let bar = list.bar().filter(|b| b.rect.contains(point));
            list.on_bar = bar.is_some();
            if let Some(bar) = bar {
                let part = bar.part_at(point.1);
                list.offset = bar.after(part, list.row);
                list.grip = if let Part::Thumb(grip) = part { Some(grip) } else { None };
            }
            return;
        }
        if self.chooser.is_some() {
            return;
        }
        self.moved(tree, root, point);
        self.pressed = self.hovered;
        let focusable = self.pressed.filter(|&id| match kind(tree, id).as_str() {
            "inputbox" => true,
            // A filter's box: its text is typed in, and its button at the right opens its list.
            "woncombobox" if tree.node(id).props.editable => {
                let rect = screen_rect(tree, root, id);
                point.0 < rect.right() - rect.height
            }
            _ => false,
        });
        if self.pressed.is_some() {
            self.focus = focusable;
        }
    }

    /// The left button went up at `point`: what it did.
    pub fn released(&mut self, tree: &mut Tree, root: Id, point: (i32, i32)) -> Option<Action> {
        if let Some(chooser) = self.chooser {
            return self.chooser_released(chooser, point);
        }
        if let Some(list) = self.list.take() {
            // A press that began on the bar scrolled; the list stays open.
            if list.on_bar {
                self.list = Some(OpenList { on_bar: false, grip: None, ..list });
                return None;
            }
            let count = i32::try_from(tree.node(list.combo).props.items.len()).unwrap_or(0);
            if let Some(entry) = list.entry_at(point, count) {
                tree.node_mut(list.combo).props.selected = entry;
                return Some(Action::Selected { combo: list.combo, entry });
            }
            return None;
        }
        self.moved(tree, root, point);
        let pressed = self.pressed.take()?;
        if self.hovered != Some(pressed) {
            return None;
        }
        self.activate(tree, root, pressed)
    }

    fn chooser_released(&mut self, chooser: Chooser, point: (i32, i32)) -> Option<Action> {
        let inside = (point.0 - chooser.rect.x, point.1 - chooser.rect.y);
        let index = if chooser.rect.contains(point) { swatch_at(inside) } else { -1 };
        let colour = u8::try_from(index).ok().filter(|&c| c < 16);
        match colour {
            Some(colour) if !chooser.taken[usize::from(colour)] => {
                self.chooser = None;
                Some(Action::Colour { button: chooser.button, colour })
            }
            // A release outside the popup closes it **[likely: the popup ends on a click
            // away, as a Windows menu does]**.
            _ if !chooser.rect.contains(point) => {
                self.chooser = None;
                None
            }
            _ => None,
        }
    }

    /// A click completed on `id`.
    fn activate(&mut self, tree: &mut Tree, root: Id, id: Id) -> Option<Action> {
        let kind = kind(tree, id);
        match kind.as_str() {
            "woncheckbox" => {
                let checked = !tree.node(id).props.checked;
                tree.node_mut(id).props.checked = checked;
                Some(Action::Toggled { id, checked })
            }
            "wonradiobutton" => {
                check_radio(tree, id);
                Some(Action::Toggled { id, checked: true })
            }
            "woncombobox" if self.focus == Some(id) => None,
            "woncombobox" => {
                let rect = screen_rect(tree, root, id);
                self.list = opened_list(&tree.node(id).props, (id, rect), self.foot);
                None
            }
            "eelobbycolorbutton" => {
                let rect = screen_rect(tree, root, id);
                let x = rect.x + (rect.width - CHOOSER_SIDE) / 2;
                let place = Rect { x, y: rect.bottom(), width: CHOOSER_SIDE, height: CHOOSER_SIDE };
                let chooser = Chooser { button: id, rect: place, hovered: -1, taken: [false; 16] };
                self.chooser = Some(chooser);
                None
            }
            "inputbox" => None,
            _ => {
                if let Some(action) = tab_of(tree, id) {
                    return Some(action);
                }
                Some(Action::Clicked(id))
            }
        }
    }

    /// The wheel turned over the open list: whether it has one, which scrolls.
    pub fn wheeled(&mut self, delta_y_thousandths: i32, precise: bool) -> bool {
        let Some(list) = &mut self.list else { return false };
        let moved = super::scroll::wheel_pixels(delta_y_thousandths, precise, list.row);
        if let Some(bar) = list.bar() {
            list.offset = bar.held(list.offset + moved);
        }
        assert!(list.offset >= 0, "down the list");
        true
    }

    /// A character typed: into the focused input box.
    pub fn typed(&mut self, tree: &mut Tree, character: char) {
        let Some(id) = self.focus else { return };
        let text = &mut tree.node_mut(id).props.text;
        if !character.is_control() && text.chars().count() < INPUT_CHARACTERS_MAX {
            text.push(character);
        }
        assert!(text.chars().count() <= INPUT_CHARACTERS_MAX, "bounded");
    }

    /// Backspace in the focused input box.
    pub fn erased(&mut self, tree: &mut Tree) {
        if let Some(id) = self.focus {
            let before = tree.node(id).props.text.len();
            tree.node_mut(id).props.text.pop();
            let after = tree.node(id).props.text.len();
            assert!(after < before || before == 0, "a letter gone");
        }
        assert!(self.focus.is_none_or(|id| (id as usize) < tree.nodes.len()), "a component");
    }

    /// Return in the focused input box: its text goes out and the box is cleared.
    pub fn entered(&mut self, tree: &mut Tree) -> Option<Action> {
        let id = self.focus?;
        // A filter keeps its text: the list follows it as it is typed.
        if tree.node(id).props.editable {
            return None;
        }
        let text = std::mem::take(&mut tree.node_mut(id).props.text);
        assert!(tree.node(id).props.text.is_empty(), "cleared");
        (!text.is_empty()).then_some(Action::Entered { id, text })
    }
}

/// The list the combo `id` at `rect` opens, its entries' rows inside an outline: under the combo,
/// or above it when `foot`, the window's, would cut it **[likely: as Windows' combos do]**, and
/// scrolled to show the entry chosen. None without entries.
fn opened_list(
    props: &super::tree::Props,
    (id, rect): (Id, Rect),
    foot: Option<i32>,
) -> Option<OpenList> {
    if props.items.is_empty() {
        return None;
    }
    let row = (rect.height - COMBO_OVER_ROW).max(1);
    let count = i32::try_from(props.items.len()).unwrap_or(0);
    let most = if props.list_height > 0 { props.list_height } else { LIST_HEIGHT_DEFAULT };
    let content = count * row;
    let height = (content + 2).min(most);
    let cut = foot.is_some_and(|foot| rect.bottom() + height > foot) && rect.y >= height;
    let y = if cut { rect.y - height } else { rect.bottom() };
    let rect = Rect { y, height, ..rect };
    let chosen = props.selected.clamp(0, count - 1);
    let offset = ((chosen + 1) * row - (height - 2)).max(0);
    let list = OpenList { combo: id, rect, row, content, offset, on_bar: false, grip: None };
    assert!(height <= most, "no taller than its script says");
    assert!(offset <= (content - height + 2).max(0), "on the content");
    Some(list)
}

/// A tab button's click: its tab control's current tab becomes it.
fn tab_of(tree: &mut Tree, button: Id) -> Option<Action> {
    let tabs = tree.holder(button)?;
    let index = tree.node(tabs).props.tabs.iter().position(|t| t.0 == button)?;
    tree.node_mut(tabs).props.current_tab = index;
    for (other, &(tab_button, _)) in tree.node(tabs).props.tabs.clone().iter().enumerate() {
        tree.node_mut(tab_button).props.checked = other == index;
    }
    assert!(tree.node(tabs).props.tabs.len() > index, "a tab of the control");
    assert!(tree.node(button).props.checked, "shown pressed");
    Some(Action::Tab { tabs, index })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> (Tree, Id, Id, Id, Id) {
        let mut tree = Tree::default();
        let root = tree.add("Container", "Screen", None).unwrap();
        tree.node_mut(root).rect = Rect { x: 0, y: 0, width: 400, height: 300 };
        let panel = tree.add("Container", "Panel", Some(root)).unwrap();
        tree.node_mut(panel).rect = Rect { x: 100, y: 50, width: 200, height: 200 };
        let check = tree.add("WONCheckBox", "Check", Some(panel)).unwrap();
        tree.node_mut(check).rect = Rect { x: 10, y: 10, width: 80, height: 20 };
        let combo = tree.add("WONComboBox", "Combo", Some(panel)).unwrap();
        tree.node_mut(combo).rect = Rect { x: 10, y: 40, width: 100, height: 20 };
        tree.node_mut(combo).props.items = vec!["a".into(), "b".into(), "c".into()];
        tree.node_mut(root).added.push(panel);
        tree.node_mut(panel).added.extend([check, combo]);
        (tree, root, panel, check, combo)
    }

    #[test]
    fn a_click_toggles_a_check_and_a_combo_list_chooses() {
        // A press and release over the check box at (115, 65) on the screen (the panel at
        // 100, 50 and the box at 10, 10 in it) toggles it; a click on the combo opens its list
        // under it, rows 8 less than its height, and a release on the third row chooses entry 2.
        let (mut tree, root, panel, check, combo) = screen();
        let mut input = Input::default();
        assert_eq!(hit(&tree, root, (115, 65)), Some(check));
        assert_eq!(hit(&tree, root, (105, 55)), Some(panel));
        input.pressed(&tree, root, (115, 65));
        let action = input.released(&mut tree, root, (116, 66));
        assert_eq!(action, Some(Action::Toggled { id: check, checked: true }));
        input.pressed(&tree, root, (120, 95));
        assert_eq!(input.released(&mut tree, root, (120, 95)), None);
        let list = input.list.unwrap();
        assert_eq!(list.rect, Rect { x: 110, y: 110, width: 100, height: 38 });
        let action = input.released(&mut tree, root, (120, 140));
        assert_eq!(action, Some(Action::Selected { combo, entry: 2 }));
        assert_eq!(tree.node(combo).props.selected, 2);
    }

    #[test]
    fn the_colour_chooser_hovers_and_gives_only_free_swatches() {
        // 00677203: (8, 8) is swatch 0, (36 + 19, 8) swatch 1, (36 + 20, 8) between swatches;
        // (8, 64) is row 2, swatch 8. 00677270: a taken colour is not given.
        assert_eq!(swatch_at((8, 8)), 0);
        assert_eq!(swatch_at((55, 8)), 1);
        assert_eq!(swatch_at((56, 8)), -1);
        assert_eq!(swatch_at((7, 8)), -1);
        assert_eq!(swatch_at((8, 64)), 8);
        let (mut tree, root, panel, _, _) = screen();
        let button = tree.add("EELobbyColorButton", "Colour", Some(panel)).unwrap();
        tree.node_mut(button).rect = Rect { x: 150, y: 10, width: 20, height: 20 };
        tree.node_mut(panel).added.push(button);
        let mut input = Input::default();
        input.pressed(&tree, root, (255, 65));
        assert_eq!(input.released(&mut tree, root, (255, 65)), None);
        let mut chooser = input.chooser.unwrap();
        assert_eq!(chooser.rect, Rect { x: 200, y: 80, width: 120, height: 120 });
        chooser.taken[1] = true;
        input.chooser = Some(chooser);
        assert_eq!(input.released(&mut tree, root, (200 + 40, 80 + 10)), None);
        let action = input.released(&mut tree, root, (200 + 10, 80 + 10));
        assert_eq!(action, Some(Action::Colour { button, colour: 0 }));
        assert!(input.chooser.is_none());
    }

    #[test]
    fn typing_fills_the_focused_box_and_return_sends_it() {
        let (mut tree, root, panel, _, _) = screen();
        let field = tree.add("InputBox", "Field", Some(panel)).unwrap();
        tree.node_mut(field).rect = Rect { x: 10, y: 100, width: 100, height: 20 };
        tree.node_mut(panel).added.push(field);
        let mut input = Input::default();
        input.pressed(&tree, root, (120, 160));
        assert_eq!(input.focus, Some(field));
        for c in "hi!".chars() {
            input.typed(&mut tree, c);
        }
        input.erased(&mut tree);
        let action = input.entered(&mut tree);
        assert_eq!(action, Some(Action::Entered { id: field, text: "hi".into() }));
        assert!(tree.node(field).props.text.is_empty());
    }

    /// A press arms the component under it and the release must be over the same one: pressed
    /// on the check box and released on the combo (or off everything) does nothing and leaves
    /// the check as it was **[likely: Windows controls]**.
    #[test]
    fn a_release_away_from_the_press_does_nothing() {
        let (mut tree, root, _, check, _) = screen();
        let mut input = Input::default();
        input.pressed(&tree, root, (115, 65));
        assert_eq!(input.pressed, Some(check));
        assert_eq!(input.released(&mut tree, root, (120, 95)), None, "over the combo");
        assert!(!tree.node(check).props.checked);
        input.pressed(&tree, root, (115, 65));
        assert_eq!(input.released(&mut tree, root, (390, 290)), None, "off the panel");
        assert!(!tree.node(check).props.checked);
        assert_eq!(input.pressed, None, "the press is spent");
    }

    /// A disabled component is not hovered, so a press on it arms nothing and the release
    /// sends no action; a hidden one is not hit at all and the click falls to what lies under.
    #[test]
    fn disabled_and_hidden_components_take_no_clicks() {
        let (mut tree, root, panel, check, _) = screen();
        tree.node_mut(check).props.enabled = false;
        let mut input = Input::default();
        input.moved(&tree, root, (115, 65));
        assert_eq!(input.hovered, None);
        input.pressed(&tree, root, (115, 65));
        assert_eq!(input.released(&mut tree, root, (115, 65)), None);
        assert_eq!(hit(&tree, root, (115, 65)), Some(check), "still under the point");
        tree.node_mut(check).props.visible = false;
        assert_eq!(hit(&tree, root, (115, 65)), Some(panel), "the hidden one is skipped");
        tree.node_mut(root).props.visible = false;
        assert_eq!(hit(&tree, root, (115, 65)), None, "a hidden screen takes none");
    }

    /// The painter's states: hovered is over, pressed and still hovered is pressed, and a
    /// press the pointer has left draws as over for what it is on now, not pressed.
    #[test]
    fn the_painted_states_follow_hover_and_press() {
        let (tree, root, _, check, combo) = screen();
        let mut input = Input::default();
        assert!(input.states().is_empty());
        input.moved(&tree, root, (115, 65));
        assert_eq!(input.states().get(&check), Some(&State::Over));
        input.pressed(&tree, root, (115, 65));
        assert_eq!(input.states().get(&check), Some(&State::Pressed));
        input.moved(&tree, root, (120, 95));
        assert_eq!(input.states().get(&combo), Some(&State::Over));
        assert_eq!(input.states().get(&check), None, "the pressed one is no longer over");
    }

    /// Of overlapping siblings the last added is drawn last and takes the point.
    #[test]
    fn the_last_drawn_sibling_is_on_top() {
        let (mut tree, root, panel, check, _) = screen();
        let cover = tree.add("WONButton", "Cover", Some(panel)).unwrap();
        tree.node_mut(cover).rect = Rect { x: 5, y: 5, width: 40, height: 40 };
        tree.node_mut(panel).added.push(cover);
        assert_eq!(hit(&tree, root, (115, 65)), Some(cover));
        assert_eq!(hit(&tree, root, (180, 65)), Some(check), "past the cover, the box beneath");
        assert_eq!(
            screen_rect(&tree, root, cover),
            Rect { x: 105, y: 55, ..tree.node(cover).rect }
        );
    }

    /// A combo list a release outside closes without choosing; one with no entries does not
    /// open; the entry under a release beyond the last row chooses nothing.
    #[test]
    fn a_combo_list_closes_without_choosing_outside_its_rows() {
        let (mut tree, root, _, _, combo) = screen();
        let mut input = Input::default();
        input.pressed(&tree, root, (120, 95));
        input.released(&mut tree, root, (120, 95));
        assert!(input.list.is_some());
        assert_eq!(input.released(&mut tree, root, (390, 290)), None, "outside");
        assert!(input.list.is_none(), "closed");
        assert_eq!(tree.node(combo).props.selected, 0);
        input.pressed(&tree, root, (120, 95));
        input.released(&mut tree, root, (120, 95));
        assert_eq!(input.released(&mut tree, root, (120, 148)), None, "under the three");
        tree.node_mut(combo).props.items.clear();
        input.pressed(&tree, root, (120, 95));
        input.released(&mut tree, root, (120, 95));
        assert!(input.list.is_none(), "no entries, no list");
    }

    /// The list's height is the rows or the script's `list_height`, whichever is smaller, or
    /// 200 when the script gives none.
    #[test]
    fn the_list_is_no_taller_than_its_script_says() {
        let (mut tree, root, _, _, combo) = screen();
        tree.node_mut(combo).props.list_height = 30;
        let mut input = Input::default();
        input.pressed(&tree, root, (120, 95));
        input.released(&mut tree, root, (120, 95));
        assert_eq!(input.list.unwrap().rect.height, 30);
        input.list = None;
        tree.node_mut(combo).props.list_height = 0;
        tree.node_mut(combo).props.items = (0..30).map(|n| n.to_string()).collect();
        input.pressed(&tree, root, (120, 95));
        input.released(&mut tree, root, (120, 95));
        assert_eq!(input.list.unwrap().rect.height, LIST_HEIGHT_DEFAULT);
    }

    /// Every entry of a list longer than its place can be reached and chosen: by the wheel, the
    /// bar's arrow and its thumb, with the list open through each; and it opens at the entry
    /// chosen, above a combo at the window's foot.
    #[test]
    fn a_long_list_scrolls_to_its_last_entry() {
        let (mut tree, root, _, _, combo) = screen();
        tree.node_mut(combo).props.items = (0..40).map(|n| n.to_string()).collect();
        let open = |input: &mut Input, tree: &mut Tree| {
            input.pressed(tree, root, (120, 95));
            assert_eq!(input.released(tree, root, (120, 95)), None);
        };
        let mut input = Input::default();
        assert!(!input.wheeled(-1000, false), "no list to scroll");
        open(&mut input, &mut tree);
        assert!(input.wheeled(-100_000, false));
        // 40 rows of 12 in 198 pixels: the last ends at the list's foot, 110 + 200 - 1.
        let action = input.released(&mut tree, root, (120, 305));
        assert_eq!(action, Some(Action::Selected { combo, entry: 39 }));
        open(&mut input, &mut tree);
        assert_eq!(input.list.unwrap().offset, 40 * 12 - 198, "at the chosen entry");
        input.pressed(&tree, root, (205, 115));
        assert_eq!(input.released(&mut tree, root, (205, 115)), None, "the up arrow");
        assert_eq!(input.list.unwrap().offset, 39 * 12 - 198);
        let thumb = input.list.unwrap().bar().unwrap().thumb();
        input.pressed(&tree, root, (205, thumb.y + 3));
        input.moved(&tree, root, (205, 0));
        assert_eq!(input.released(&mut tree, root, (205, 0)), None, "the thumb let go");
        assert_eq!(input.list.unwrap().offset, 0);
        let action = input.released(&mut tree, root, (120, 112));
        assert_eq!(action, Some(Action::Selected { combo, entry: 0 }));
        tree.node_mut(combo).rect.y = 170;
        input.foot = Some(300);
        input.pressed(&tree, root, (120, 225));
        input.released(&mut tree, root, (120, 225));
        assert_eq!(input.list.unwrap().rect.bottom(), 220, "above its combo");
    }

    /// A press while a list or chooser is open is ignored (the popup owns the mouse), and the
    /// chooser's release outside it closes it with no colour, while one on the gap between
    /// swatches keeps it open.
    #[test]
    fn an_open_chooser_owns_the_mouse() {
        let (mut tree, root, panel, check, _) = screen();
        let button = tree.add("EELobbyColorButton", "Colour", Some(panel)).unwrap();
        tree.node_mut(button).rect = Rect { x: 150, y: 10, width: 20, height: 20 };
        tree.node_mut(panel).added.push(button);
        let mut input = Input::default();
        input.pressed(&tree, root, (255, 65));
        input.released(&mut tree, root, (255, 65));
        assert!(input.chooser.is_some());
        input.pressed(&tree, root, (115, 65));
        assert_eq!(input.pressed, None, "ignored");
        input.moved(&tree, root, (115, 65));
        assert_eq!(input.hovered, None, "no hover under a popup");
        assert_eq!(input.released(&mut tree, root, (200 + 8 + 20 + 2, 80 + 10)), None);
        assert!(input.chooser.is_some(), "the gap between swatches");
        assert_eq!(input.released(&mut tree, root, (5, 5)), None);
        assert!(input.chooser.is_none(), "a click away closes it");
        assert!(!tree.node(check).props.checked);
    }

    /// The chooser's hover is the swatch under the pointer inside it, and -1 off it; the
    /// rows run on from column 3 (`col + 4 · row`, so swatch 15 is column 3, row 3).
    #[test]
    fn the_chooser_hover_is_column_plus_four_rows() {
        assert_eq!(swatch_at((8 + 3 * 28, 8 + 3 * 28)), 15);
        assert_eq!(swatch_at((8 + 28, 8 + 28)), 5);
        assert_eq!(swatch_at((8 + 3 * 28 + 20, 8)), -1, "past the last swatch's width");
        assert_eq!(swatch_at((8, 8 + 20)), -1, "between rows");
        assert_eq!(swatch_at((-5, 8)), -1);
    }

    /// Typing is bounded at 256 characters, takes no control character, and with nothing
    /// focused changes nothing; Return on an empty box sends nothing; a press on a component
    /// that is no input box takes the focus away, a press on nothing keeps it.
    #[test]
    fn typing_is_bounded_and_focus_follows_presses() {
        let (mut tree, root, panel, check, _) = screen();
        let field = tree.add("InputBox", "Field", Some(panel)).unwrap();
        tree.node_mut(field).rect = Rect { x: 10, y: 100, width: 100, height: 20 };
        tree.node_mut(panel).added.push(field);
        let mut input = Input::default();
        input.typed(&mut tree, 'x');
        assert!(tree.node(field).props.text.is_empty(), "nothing focused");
        input.pressed(&tree, root, (120, 160));
        for _ in 0..300 {
            input.typed(&mut tree, 'a');
        }
        input.typed(&mut tree, '\n');
        assert_eq!(tree.node(field).props.text.chars().count(), INPUT_CHARACTERS_MAX);
        input.erased(&mut tree);
        assert_eq!(tree.node(field).props.text.chars().count(), INPUT_CHARACTERS_MAX - 1);
        input.pressed(&tree, root, (390, 290));
        assert_eq!(input.focus, Some(field), "a press on nothing keeps the focus");
        input.pressed(&tree, root, (115, 65));
        assert_eq!(input.focus, None, "a press on the check box takes it");
        let _ = check;
        input.focus = Some(field);
        tree.node_mut(field).props.text.clear();
        assert_eq!(input.entered(&mut tree), None, "an empty box sends nothing");
    }

    /// A tab control shows its current page alone; a click on a tab's button makes it current,
    /// checks that button and no other, and says which.
    #[test]
    fn a_tab_click_chooses_the_page() {
        let mut tree = Tree::default();
        let root = tree.add("Container", "Screen", None).unwrap();
        tree.node_mut(root).rect = Rect { x: 0, y: 0, width: 400, height: 300 };
        let tabs = tree.add("WONTabCtrl", "Tabs", Some(root)).unwrap();
        tree.node_mut(tabs).rect = Rect { x: 0, y: 0, width: 400, height: 300 };
        let area = tree.add("Container", "Area", Some(tabs)).unwrap();
        tree.node_mut(area).rect = Rect { x: 0, y: 30, width: 400, height: 270 };
        let mut buttons = Vec::new();
        let mut pages = Vec::new();
        for n in 0..2 {
            let button = tree.add("WONButton", "Tab", Some(tabs)).unwrap();
            tree.node_mut(button).rect = Rect { x: n * 50, y: 0, width: 50, height: 30 };
            let page = tree.add("Container", "Page", Some(area)).unwrap();
            tree.node_mut(page).rect = Rect { x: 0, y: 0, width: 400, height: 270 };
            buttons.push(button);
            pages.push(page);
        }
        tree.node_mut(root).added.push(tabs);
        tree.node_mut(tabs).added.extend(buttons.clone());
        tree.node_mut(area).added.extend(pages.clone());
        let props = &mut tree.node_mut(tabs).props;
        props.tabs = vec![(buttons[0], pages[0]), (buttons[1], pages[1])];
        props.parts[0] = Some(area);
        assert_eq!(shown(&tree, area), [pages[0]], "the first page");
        let mut input = Input::default();
        input.pressed(&tree, root, (75, 10));
        let action = input.released(&mut tree, root, (75, 10));
        assert_eq!(action, Some(Action::Tab { tabs, index: 1 }));
        assert_eq!(shown(&tree, area), [pages[1]], "the second page");
        assert!(tree.node(buttons[1]).props.checked && !tree.node(buttons[0]).props.checked);
    }
}

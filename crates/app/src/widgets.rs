//! A form's standard controls (`notes/interface.md` 6): its check boxes, radio buttons, text
//! boxes and lists, from the user's `dbuicontrols`, drawn in their states through
//! `view::controls` with the engine's control atlas (`textures\UIControls`), and driven by the
//! left button.
//!
//! The diplomacy form's check boxes are its per-player rows (`crate::hud`), so they are not
//! here; they draw through [`Widgets::draw_check`]. A check box or radio button changes when the
//! left button goes down and comes back up on it, and shows pressed between while the mouse is
//! over it.

use std::cell::{Cell, RefCell};

use view::controls::{self, State, Trigger};
use view::interface::{Frame, Picture};
use view::layout::{Layout, Rectangle};

/// The kinds of standard control the factory makes (`UIControlsTable::CreateControl`, 10068e9b):
/// type 2 a check box, 5 to 8 an edit box, 9, 10 and 22 a list, 11 and 12 a radio button, 17 a
/// horizontal slider; the Civilization Builder's bonus lists (type 1011, `EECBUIListBox`, a list
/// box that draws its own lines) are lists here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    CheckBox,
    Radio,
    TextBox,
    List,
    Slider,
}

/// The control type of the Civilization Builder's list box (`EECBUIListBox`, whose lines are a
/// category's heading or a bonus in columns).
pub const CIVILIZATION_LIST: i32 = 1011;

impl Kind {
    /// The kind of a stored control type, if it is one of these.
    fn of(control_type: i32) -> Option<Kind> {
        let kind = match control_type {
            2 => Kind::CheckBox,
            5..=8 => Kind::TextBox,
            9 | 10 | 22 | CIVILIZATION_LIST => Kind::List,
            11 | 12 => Kind::Radio,
            17 => Kind::Slider,
            _ => return None,
        };
        assert!(
            (2..=22).contains(&control_type) || control_type == CIVILIZATION_LIST,
            "the engine's own types"
        );
        assert!(control_type != 1, "never a plain button");
        assert!(kind != Kind::TextBox || (5..=8).contains(&control_type), "edit boxes 5 to 8");
        Some(kind)
    }
}

/// One control: where it sits, what it is, and how it looks.
#[derive(Clone, Debug)]
pub struct Widget {
    /// Its `dbuicontrols` position and its place in the form's order (`form_index`).
    pub position: u32,
    pub index: i32,
    pub layout: Layout,
    pub kind: Kind,
    pub border: u32,
    /// Its background and border, which an edit box draws under its text.
    pub backing: crate::hud::Backing,
    /// The picture grows to the control's height (`scale_font`).
    pub scaled: bool,
    /// Its caption from the string table (a check box's or radio button's label).
    pub caption: String,
    pub colour: u32,
    /// Its font record's height, in pixels, and how the control sizes it on a screen
    /// (`crate::font_size`, from its `control_type`, `scale_font` and border).
    pub pixels: f32,
    pub control_type: i32,
    /// Its own font's face file (`dbuifonts` through `font_index`): each control asks for its
    /// own font (`UIControlsTable::SetupFont` 10069eea), not the form's.
    pub face: String,
    /// Its font draws a shadow (`crate::hud::shadowed_text`).
    pub shadow: bool,
    /// A list's selected line's colour and its focused line's (`selected_list_box_*`,
    /// `focused_line_*`).
    pub selected: u32,
    pub focused: u32,
    /// A text box's most characters (`max_characters`).
    pub limit: u32,
    /// A check box or radio button starts checked (`start_checked`: `CreateCheckBox` 10068a09
    /// calls `SetChecked`, `CreateRadioButton` 1006972f passes it to the constructor).
    pub starts_checked: bool,
    /// Its control group (`group_id`): the options form's tabs show one group at a time.
    pub group: i32,
    /// A slider's range, start value and page (`start_range`, `end_range`, `current_range`,
    /// `page_size`); an empty range for the rest.
    pub range: (i32, i32, i32, i32),
    /// The sound its press plays (`sound_file`, a base name; `UIButton::SetButtonDownSound`
    /// is given it for a check box and a radio button too), empty for none.
    pub sound: String,
    /// A radio button whose box shows behind it (the summary's tabs).
    pub boxed: bool,
}

/// A form's controls and their states.
pub struct Widgets {
    items: Vec<Widget>,
    /// The form's other controls the tab walk passes (buttons, bitmaps, combo boxes), by form
    /// order; the form's own code draws and drives them (`set_extras`).
    extras: Vec<Extra>,
    /// The engine's control atlas, when the install has it.
    atlas: Option<(u32, u32, Vec<u32>)>,
    /// Each control's check (check boxes and radio buttons; false for the rest).
    checked: RefCell<Vec<bool>>,
    /// The control the left button went down on, by its place in `items`, and whether the
    /// mouse is over it now.
    press: Cell<Option<(usize, bool)>>,
    /// The form's tab stop, by control position, while the form tabs (`UIForm` `+0x178`, with
    /// `+0x199` set from the form's record): one of `items` or of `extras`.
    focus: Cell<Option<u32>>,
    /// Whether the form tabs (`UIForm` `+0x199`).
    tabs: Cell<bool>,
    /// Shift is held, so Tab goes backward.
    shift: Cell<bool>,
    /// Each slider's state, by place in `items` (an empty one for the other controls).
    sliders: RefCell<Vec<view::scroll::Slider>>,
    /// The slider the left button went down on, by place in `items`, with where on its thumb
    /// (`None` for a press on its track, which pages on release).
    slide: Cell<Option<(usize, Option<f32>)>>,
    /// The tab group shown, on a form whose tabs show one group of controls at a time
    /// (groups 1 to 7); `None` shows every group.
    tab: Cell<Option<i32>>,
    /// The controls the form's opening hid (slot `0x68` of the control with 0), by place in
    /// `items`: the chat form's radio buttons for a player who is out.
    hidden: RefCell<Vec<bool>>,
    /// The sounds the left button's presses on the check boxes and radio buttons have made
    /// since they were last taken (`crate::interface_sounds`).
    downs: RefCell<Vec<String>>,
}

/// A control of the form that this module does not draw but the tab walk passes: a button, a
/// bitmap, a combo box (`UIForm::Tab` 1007246c walks every control of the form in form order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extra {
    /// Its `dbuicontrols` position and its place in the form's order (`form_index`).
    pub position: u32,
    pub index: i32,
    /// Whether it takes the focus (`GetTabable`, `notes/interface.md` 6).
    pub tabable: bool,
}

/// Whether this module holds controls of type `control_type` (the factory's check boxes, radio
/// buttons, edit boxes, lists and sliders), rather than the form's own code.
pub fn is_standard(control_type: i32) -> bool {
    Kind::of(control_type).is_some()
}

/// Whether control type `control_type` takes the tab focus: `UIControl::GetTabable` is true, and
/// text labels, scroll bars, sliders and status bars answer false (`GetTabable` 10008100 and
/// 10008103, the shared stub of `UIScrollBar`, `UIScrollButton`, `UISlider`, `UIStatusBar` and
/// `UITextLabel`). Types 13 (status bar), 14 and 19 (scroll bars), 17 and 18 (sliders) and 15,
/// 16, 20, 21, 24, 25 and 26 (text labels, the scrolling one included) are those.
pub fn type_takes_focus(control_type: i32) -> bool {
    let refuses = matches!(control_type, 13..=21 | 24..=26);
    assert!(!refuses || !(0..=1).contains(&control_type), "a bitmap and a button take it");
    assert!(refuses || control_type != 17, "a slider never does");
    !refuses
}

/// A colour from a record's three channels.
fn rgb(red: u32, green: u32, blue: u32) -> u32 {
    let colour = red.min(255) << 16 | green.min(255) << 8 | blue.min(255);
    assert_eq!(colour >> 24, 0, "a colour without alpha");
    assert!(red > 255 || (colour >> 16) == red, "the red channel kept");
    assert!(blue > 255 || (colour & 0xff) == blue, "the blue channel kept");
    colour
}

/// The setup screen's ready boxes ("M-SS Ready Box Player 1" to 16), by form index. Filling a
/// slot's row (`FUN_005cc14a`, its ready part) shows a slot's box only for the local player in a
/// game whose flag `DAT_00918c24` is set, and only below slot 8; every other slot's box, and the
/// local player's otherwise, is hidden (slot `0x68` of the control, the one that hides the
/// options form's Resign). The single-player setup shows none: with the engine's caption (string
/// 1, the font name "Arial") they showed as sixteen labelled boxes down the left. The flag is
/// not read, so the port, which does not keep readiness, hides them in rooms too
/// **[likely: `DAT_00918c24` is a multiplayer flag]**.
const READY_BOXES: core::ops::RangeInclusive<i32> = 12..=27;

impl Widgets {
    /// Form `form_id`'s visible standard controls from the user's databases under `root`, in
    /// the form's order. The diplomacy form's per-player check boxes are left to its rows.
    pub fn load(root: &std::path::Path, form_id: i32) -> Result<Widgets, String> {
        use db::generated::dbuicontrols::{RECORD_BYTES, Row};
        let path = root.join("game/data/db/dbuicontrols.dat");
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let table = db::Table::parse(&bytes, RECORD_BYTES).map_err(|e| format!("{e:?}"))?;
        let fonts_path = root.join("game/data/db/dbuifonts.dat");
        let fonts_bytes = std::fs::read(&fonts_path).unwrap_or_default();
        let fonts = db::Table::parse(&fonts_bytes, db::generated::dbuifonts::RECORD_BYTES).ok();
        let strings = crate::hud::language(root);
        let mut items = Vec::new();
        for position in 0..table.count() {
            let Some(row) = table.record(position).and_then(Row::new) else { continue };
            let Some(kind) = Kind::of(row.control_type()) else { continue };
            let per_player = (form_id == crate::hud::DIPLOMACY_FORM) && kind == Kind::CheckBox;
            let ready = form_id == crate::lobby::SETUP_FORM
                && kind == Kind::CheckBox
                && READY_BOXES.contains(&row.form_index());
            if row.form_id() != form_id || !row.visible() || per_player || ready {
                continue;
            }
            let mut made = widget(&row, position, kind, (fonts.as_ref(), strings.as_deref()));
            // The summary's player boxes carry the names' placeholder, "Unknown" (7085), which no
            // code replaces. On the 4:3 screens the form was made for, the box's picture fills
            // the control and leaves the words no room; on a wide one a sliver of the U shows,
            // in NeoEE too (its Timeline at 1920x1080). The port leaves it out on purpose: a
            // deliberate difference, the user's decision of 2026-12-21. Don't put it back for
            // parity.
            if form_id == crate::summary::SUMMARY_FORM && kind == Kind::CheckBox {
                made.caption.clear();
            }
            // A summary tab is a box of its record's background in its border.
            made.boxed = form_id == crate::summary::SUMMARY_FORM && kind == Kind::Radio;
            items.push(made);
        }
        items.sort_by_key(|w| (w.index, w.position));
        let checked = items.iter().map(|w| w.starts_checked).collect();
        let items_count = items.len();
        let sliders = items
            .iter()
            .map(|w| view::scroll::Slider::new(w.range.0, w.range.1, w.range.2, w.range.3))
            .collect();
        let atlas = crate::scene::picture(&root.join("game/data/textures/uicontrols.sst"));
        let made = Widgets {
            items,
            extras: Vec::new(),
            atlas,
            checked: RefCell::new(checked),
            press: Cell::new(None),
            focus: Cell::new(None),
            tabs: Cell::new(false),
            shift: Cell::new(false),
            sliders: RefCell::new(sliders),
            slide: Cell::new(None),
            tab: Cell::new(None),
            hidden: RefCell::new(vec![false; items_count]),
            downs: RefCell::new(Vec::new()),
        };
        assert_eq!(made.checked.borrow().len(), made.items.len(), "a check per control");
        assert!(made.items.windows(2).all(|w| w[0].index <= w[1].index), "in the form's order");
        let diplomacy = form_id == crate::hud::DIPLOMACY_FORM;
        assert!(!diplomacy || made.items.iter().all(|w| w.kind != Kind::CheckBox), "rows' own");
        assert!(made.items.len() < 1 << 12, "a form's controls");
        Ok(made)
    }

    /// Shows only tab group `group`'s controls among those in groups 1 to 7, or every group with
    /// `None` (`EEUIEGSEInterfaceTab::ProcessEvent` 005c6813 disables the other tabs' entity
    /// groups and enables its own).
    pub fn show_tab(&self, group: Option<i32>) {
        assert!(group.is_none_or(|g| (0..8).contains(&g)), "a tab's group");
        self.tab.set(group);
        assert_eq!(self.tab.get(), group, "shown");
    }

    /// Whether control `at` shows under the tab shown.
    fn shown(&self, at: usize) -> bool {
        let group = self.items[at].group;
        let shown = self.tab.get().is_none_or(|t| !(1..8).contains(&group) || group == t)
            && !self.hidden.borrow()[at];
        assert!(at < self.items.len(), "a control of the form");
        assert!(
            shown || self.tab.get().is_some() || self.hidden.borrow()[at],
            "hidden for a reason"
        );
        shown
    }

    /// Slider `position`'s value, if it is a slider here.
    pub fn slider(&self, position: u32) -> Option<i32> {
        let at = self.items.iter().position(|w| w.position == position)?;
        let value = self.sliders.borrow()[at].value();
        assert!(at < self.items.len(), "a control of the form");
        let (start, end, ..) = self.items[at].range;
        assert!(self.items[at].kind != Kind::Slider || (start..=end.max(start)).contains(&value));
        (self.items[at].kind == Kind::Slider).then_some(value)
    }

    /// Sets slider `position` to `value`, within its range; whether it is a slider here.
    pub fn set_slider(&self, position: u32, value: i32) -> bool {
        let Some(at) = self.items.iter().position(|w| w.position == position) else {
            return false;
        };
        let is = self.items[at].kind == Kind::Slider;
        if is {
            self.sliders.borrow_mut()[at].set(value);
        }
        assert!(!is || self.slider(position).is_some(), "a slider has a value");
        let (start, end, ..) = self.items[at].range;
        assert!(!is || self.slider(position) == Some(value.clamp(start, end.max(start))), "set");
        is
    }

    /// Hides or shows control `position` (the control's slot `0x68`, which the options form's
    /// Resign and the chat form's radio buttons use); whether the form has it.
    pub fn set_hidden(&self, position: u32, hidden: bool) -> bool {
        let Some(at) = self.items.iter().position(|w| w.position == position) else {
            return false;
        };
        self.hidden.borrow_mut()[at] = hidden;
        assert!(!hidden || !self.shown(at), "a hidden control is not shown");
        assert!(hidden || self.tab.get().is_some() || self.shown(at), "shown again");
        true
    }

    /// Gives control `position` the left and right edges of `columns` (`Hud::take_column`).
    pub fn take_column(&mut self, position: u32, columns: &Layout) {
        assert!(self.items.len() < 1 << 12, "a form's controls");
        for widget in self.items.iter_mut().filter(|w| w.position == position) {
            (widget.layout.left, widget.layout.right) = (columns.left, columns.right);
        }
        assert!(self.items.iter().all(|w| w.position != position || w.layout.left == columns.left));
    }

    /// Sets check box or radio button `position`; whether it is one here. A radio button set
    /// clears the rest of its run.
    pub fn set_checked(&self, position: u32, checked: bool) -> bool {
        let Some(at) = self.items.iter().position(|w| w.position == position) else {
            return false;
        };
        match self.items[at].kind {
            Kind::CheckBox => self.checked.borrow_mut()[at] = checked,
            Kind::Radio if checked => {
                let radios: Vec<bool> = self.items.iter().map(|w| w.kind == Kind::Radio).collect();
                let index = u32::try_from(at).expect("a form's controls");
                let (start, end) = controls::radio_run(&radios, index);
                let mut all = self.checked.borrow_mut();
                controls::check_radio(&mut all[start as usize..end as usize], index - start);
            }
            Kind::Radio => self.checked.borrow_mut()[at] = false,
            Kind::TextBox | Kind::List | Kind::Slider => return false,
        }
        assert_eq!(self.checked(position), Some(checked), "set");
        assert!(matches!(self.items[at].kind, Kind::CheckBox | Kind::Radio), "a box or a radio");
        true
    }

    /// Follows the left button over the sliders shown in `events` (`UISlider::MouseLButtonDown`
    /// 1007ab3a, `MouseMove` 1007abfa, `ButtonUp` 1007a907): down on a thumb takes it and the
    /// thumb follows the mouse; down on the track pages toward the release when it is still on
    /// the track. Returns each slider changed, by position, with its value.
    pub fn slide(
        &self,
        events: &[platform::Event],
        (parent, exclusive): (Rectangle, bool),
    ) -> Vec<(u32, i32)> {
        let place = |at: usize| self.items[at].layout.pixels(&parent, exclusive);
        let inside = |r: Rectangle, (x, y): (f32, f32)| {
            x >= r.left && x < r.right && y >= r.top && y < r.bottom
        };
        let hit = |at: (f32, f32)| {
            (0..self.items.len()).find(|i| {
                self.items[*i].kind == Kind::Slider && self.shown(*i) && inside(place(*i), at)
            })
        };
        let mut changed = Vec::new();
        let mut sliders = self.sliders.borrow_mut();
        for event in events {
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let at = |x: i32, y: i32| (x as f32 + 0.5, y as f32 + 0.5);
            match *event {
                platform::Event::MouseDown { button: platform::Button::Left, x, y } => {
                    let found = hit(at(x, y)).map(|i| {
                        let thumb = sliders[i].thumb(place(i));
                        (i, inside(thumb, at(x, y)).then_some(at(x, y).0 - thumb.left))
                    });
                    self.slide.set(found);
                }
                platform::Event::MouseMoved { x, .. } => {
                    if let Some((i, Some(grab))) = self.slide.get() {
                        let value = sliders[i].value_at(place(i), at(x, 0).0 - grab);
                        if sliders[i].set(value) {
                            changed.push((self.items[i].position, value));
                        }
                    }
                }
                platform::Event::MouseUp { button: platform::Button::Left, x, y } => {
                    if let Some((i, None)) = self.slide.get()
                        && inside(place(i), at(x, y))
                        && sliders[i].page_toward(place(i), at(x, y).0)
                    {
                        changed.push((self.items[i].position, sliders[i].value()));
                    }
                    self.slide.set(None);
                }
                _ => {}
            }
        }
        assert!(changed.len() <= events.len(), "a change per event at most");
        assert!(changed.iter().all(|(p, _)| self.items.iter().any(|w| w.position == *p)));
        assert!(self.slide.get().is_none_or(|(i, _)| self.items[i].kind == Kind::Slider));
        changed
    }

    /// The engine's control atlas, when the install has it.
    pub fn atlas(&self) -> Option<Picture<'_>> {
        let (width, height, texels) = self.atlas.as_ref()?;
        assert_eq!(texels.len(), (*width * *height) as usize, "a whole atlas");
        assert!(*width >= 120 && *height >= 60, "the cells the engine cuts");
        Some(Picture { width: *width, height: *height, texels })
    }

    pub fn items(&self) -> &[Widget] {
        assert!(self.press.get().is_none_or(|(at, _)| at < self.items.len()), "a pressed one");
        assert_eq!(self.items.len(), self.checked.borrow().len(), "a check per control");
        &self.items
    }

    /// Whether control `position` is checked, if it is a check box or radio button here.
    pub fn checked(&self, position: u32) -> Option<bool> {
        let at = self.items.iter().position(|w| w.position == position)?;
        let kind = self.items[at].kind;
        let checked = self.checked.borrow()[at];
        assert!(at < self.items.len(), "a control of the form");
        assert!(!checked || matches!(kind, Kind::CheckBox | Kind::Radio), "only boxes check");
        matches!(kind, Kind::CheckBox | Kind::Radio).then_some(checked)
    }

    /// The first text box: its rectangle on `parent` and the most characters it takes.
    pub fn text_box(&self, parent: &Rectangle, exclusive: bool) -> Option<(Rectangle, &Widget)> {
        let found = self.items.iter().find(|w| w.kind == Kind::TextBox)?;
        let place = found.layout.pixels(parent, exclusive);
        assert!(found.limit <= controls::TEXT_CHARACTERS_MAX, "a limit the box holds");
        assert!(place.right >= place.left, "a box with a width");
        assert!(!self.checked.borrow().is_empty(), "the box is among the controls");
        Some((place, found))
    }

    /// The first list.
    pub fn list(&self) -> Option<&Widget> {
        let found = self.items.iter().find(|w| w.kind == Kind::List);
        assert!(found.is_none_or(|w| w.pixels > 0.0), "a list with a font");
        assert!(found.is_none_or(|w| w.selected >> 24 == 0), "a plain colour");
        assert!(found.is_none_or(|w| w.caption.is_empty()), "lists carry no caption here");
        found
    }

    /// The first list's position.
    pub fn list_position(&self) -> Option<u32> {
        let found = self.items.iter().find(|w| w.kind == Kind::List).map(|w| w.position);
        assert!(found.is_none_or(|p| self.items.iter().any(|w| w.position == p)), "a control");
        assert!(found.is_some() == self.items.iter().any(|w| w.kind == Kind::List), "if any");
        assert!(
            found
                .is_none_or(|p| self.items.iter().any(|w| w.position == p && w.kind == Kind::List)),
            "the position of a list"
        );
        found
    }

    /// Follows the left button over the check boxes and radio buttons in `events`, on a frame
    /// whose screen is `parent`: down on one presses it, moving shows it pressed while over it,
    /// and up on the one pressed changes it (a check box flips, a radio button is chosen and
    /// the rest of its run cleared). Returns each change, by control position.
    pub fn click(
        &self,
        events: &[platform::Event],
        (parent, exclusive): (Rectangle, bool),
    ) -> Vec<(u32, Trigger)> {
        let hit = |x: i32, y: i32| {
            #[allow(clippy::cast_precision_loss, reason = "pixels")]
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            self.items
                .iter()
                .position(|w| {
                    let r = w.layout.pixels(&parent, exclusive);
                    let boxed = matches!(w.kind, Kind::CheckBox | Kind::Radio);
                    boxed && px >= r.left && px < r.right && py >= r.top && py < r.bottom
                })
                .filter(|at| self.shown(*at))
        };
        let mut changes = Vec::new();
        for event in events {
            let next = match *event {
                platform::Event::MouseDown { button: platform::Button::Left, x, y } => {
                    let down = hit(x, y);
                    if let Some(at) = down {
                        // `UIButton::ButtonDown` plays the press's sound as the button goes down.
                        crate::interface_sounds::queue(
                            &mut self.downs.borrow_mut(),
                            &self.items[at].sound,
                        );
                        // It also puts the form's tab stop on the button when the button takes
                        // it (`UIForm::SetTabStop` 100722ff, from 10064f39); a form that does
                        // not tab has no stop in the port.
                        if self.focus.get().is_some() && self.items[at].kind != Kind::Slider {
                            self.focus.set(Some(self.items[at].position));
                        }
                    }
                    down.map(|at| (at, true))
                }
                platform::Event::MouseMoved { x, y } => {
                    self.press.get().map(|(at, _)| (at, hit(x, y) == Some(at)))
                }
                platform::Event::MouseUp { button: platform::Button::Left, x, y } => {
                    let released = self.press.get().filter(|(at, _)| hit(x, y) == Some(*at));
                    changes.extend(released.and_then(|(at, _)| self.change(at)));
                    None
                }
                _ => self.press.get(),
            };
            self.press.set(next);
        }
        assert!(changes.len() <= events.len(), "a change per release at most");
        assert!(changes.iter().all(|(p, _)| self.checked(*p).is_some()), "boxes change");
        assert!(self.press.get().is_none_or(|(at, _)| at < self.items.len()), "a control pressed");
        changes
    }

    /// The sounds the presses on the check boxes and radio buttons have made, in order, since
    /// the last call.
    pub fn take_down_sounds(&self) -> Vec<String> {
        let taken = std::mem::take(&mut *self.downs.borrow_mut());
        assert!(self.downs.borrow().is_empty(), "taken whole");
        assert!(taken.iter().all(|s| !s.is_empty()), "named sounds");
        taken
    }

    /// The form's other controls the tab walk passes (see [`Extra`]); set once, before
    /// `set_tabbing`.
    pub fn set_extras(&mut self, mut extras: Vec<Extra>) {
        extras.sort_by_key(|e| (e.index, e.position));
        assert!(extras.iter().all(|e| !self.items.iter().any(|w| w.position == e.position)));
        assert!(self.focus.get().is_none(), "before the stop is set");
        self.extras = extras;
        assert!(self.items.len() + self.extras.len() < 1 << 12, "a form's controls");
    }

    /// Switches the form's tabbing on or off (`UIForm::SetTabbing` 1007228f, from the form
    /// record's `tabbing`): on, the focus goes to the first control that takes it; off, to none.
    pub fn set_tabbing(&self, on: bool) {
        let (positions, stops) = self.ordered(&|_| true);
        let first = controls::first_stop(&stops).map(|at| positions[at as usize]);
        self.focus.set(if on { first } else { None });
        self.tabs.set(on);
        assert!(on || self.focus.get().is_none(), "no focus without tabbing");
        assert!(!on || self.focus.get().is_some() == !positions.is_empty(), "a stop if any");
        assert!(self.focus.get().is_none_or(|p| positions.contains(&p)), "a control of the form");
    }

    /// `UIForm::SetTabStop` (the import 0082332c): the form's tab stop is the control at
    /// `position`, when the form tabs and the control takes the focus. Returns whether the stop
    /// moved.
    pub fn set_tab_stop(&self, position: u32) -> bool {
        let before = self.focus.get();
        let (positions, stops) = self.ordered(&|_| true);
        let takes =
            positions.iter().position(|p| *p == position).is_some_and(|at| stops[at].tabable);
        if before.is_some() && takes {
            self.focus.set(Some(position));
        }
        assert!(self.focus.get().is_none_or(|p| positions.contains(&p)), "a control of the form");
        assert!(before.is_some() || self.focus.get().is_none(), "a form that tabs only");
        self.focus.get() != before
    }

    /// A left press at pixel `(x, y)` on one of the form's standard controls that takes the focus
    /// (a list or edit box; the check boxes and radio buttons do it in `click`) puts the tab
    /// stop on it (`UIListBox::MouseLButtonDown` 10014ff6 and the edit box's call
    /// `UIForm::SetTabStop`). Returns whether one was pressed.
    pub fn focus_press(&self, (x, y): (i32, i32), (parent, exclusive): (Rectangle, bool)) -> bool {
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let hit = self.items.iter().enumerate().find(|(at, w)| {
            let r = w.layout.pixels(&parent, exclusive);
            let holds = matches!(w.kind, Kind::List | Kind::TextBox);
            holds && self.shown(*at) && px >= r.left && px < r.right && py >= r.top && py < r.bottom
        });
        let found = hit.map(|(_, w)| w.position);
        if let Some(position) = found {
            self.set_tab_stop(position);
        }
        assert!(found.is_none() || self.focus.get().is_none() || self.focus.get() == found);
        found.is_some()
    }

    /// The control with the form's focus, by position.
    pub fn focused(&self) -> Option<u32> {
        let position = self.focus.get()?;
        assert!(
            self.items.iter().filter(|w| w.position == position).count()
                + self.extras.iter().filter(|e| e.position == position).count()
                == 1,
            "one control"
        );
        Some(position)
    }

    /// Whether the form tabs.
    pub fn tabbing(&self) -> bool {
        self.tabs.get()
    }

    /// Whether the form has a text box (an edit box, types 5 to 8) among its standard controls.
    pub fn has_text_box(&self) -> bool {
        self.items.iter().any(|w| w.kind == Kind::TextBox)
    }

    /// The form's controls in tab order with their stops, from `items` and `extras` merged by
    /// form order: each is shown when its own state and `open` (the form's own hiding of it)
    /// agree, and takes the focus by its type (`GetTabable`; a radio button's own test, `+0x112`,
    /// is not read and taken as clear).
    fn ordered(&self, open: &dyn Fn(u32) -> bool) -> (Vec<u32>, Vec<controls::Stop>) {
        let checked = self.checked.borrow();
        let mut entries: Vec<(i32, u32, controls::Stop)> = Vec::new();
        for (at, w) in self.items.iter().enumerate() {
            let stop = controls::Stop {
                shown: self.shown(at) && open(w.position),
                tabable: w.kind != Kind::Slider,
                radio: w.kind == Kind::Radio,
                checked: checked[at] && w.kind == Kind::Radio,
            };
            entries.push((w.index, w.position, stop));
        }
        for e in &self.extras {
            let stop = controls::Stop {
                shown: open(e.position),
                tabable: e.tabable,
                radio: false,
                checked: false,
            };
            entries.push((e.index, e.position, stop));
        }
        entries.sort_by_key(|(index, position, _)| (*index, *position));
        let positions: Vec<u32> = entries.iter().map(|(_, p, _)| *p).collect();
        let stops: Vec<controls::Stop> = entries.iter().map(|(_, _, s)| *s).collect();
        assert_eq!(stops.len(), self.items.len() + self.extras.len(), "a stop per control");
        assert!(stops.iter().zip(&positions).all(|(s, p)| s.radio == self.is_radio(*p)));
        (positions, stops)
    }

    /// Whether control `position` is one of the form's radio buttons.
    fn is_radio(&self, position: u32) -> bool {
        self.items.iter().any(|w| w.position == position && w.kind == Kind::Radio)
    }

    /// Follows Tab and Shift in `events`, with every control open (a test's walk).
    #[cfg(test)]
    pub fn tab(&self, events: &[platform::Event]) -> bool {
        self.tab_in(events, &|_| true)
    }

    /// Follows Tab and Shift in `events`: with the form tabbing, Tab moves the focus to the next
    /// control in form order and Shift+Tab to the one before (`UIForm::UpdateKeyboard` calls
    /// `Tab` or `ShiftTab` on the tab key while the form tabs); `open` says which of the form's
    /// controls are showing. Returns whether it moved.
    pub fn tab_in(&self, events: &[platform::Event], open: &dyn Fn(u32) -> bool) -> bool {
        let before = self.focus.get();
        for event in events {
            match *event {
                platform::Event::KeyDown(platform::KEY_SHIFT) => self.shift.set(true),
                platform::Event::KeyUp(platform::KEY_SHIFT) => self.shift.set(false),
                platform::Event::KeyDown(platform::KEY_TAB) => {
                    let Some(position) = self.focus.get() else { continue };
                    let (positions, stops) = self.ordered(open);
                    let Some(at) = positions.iter().position(|p| *p == position) else { continue };
                    let current = u32::try_from(at).expect("a form's controls");
                    let next = controls::tab(&stops, current, self.shift.get());
                    self.focus.set(Some(positions[next as usize]));
                }
                _ => {}
            }
        }
        assert!(self.focus.get().is_some() == before.is_some(), "Tab never starts or ends focus");
        assert!(
            self.focus.get().is_none_or(|p| self
                .extras
                .iter()
                .any(|e| e.position == p && e.tabable)
                || self.items.iter().any(|w| w.position == p && w.kind != Kind::Slider)),
            "the focus rests on a control that takes it"
        );
        self.focus.get() != before
    }

    /// Changes control `at` as a release on it does: a check box flips (`UICheckBox`
    /// `ToggleCheck` 10065b71), a radio button is chosen within its run (`UIRadioButton::Check`
    /// 10079670).
    fn change(&self, at: usize) -> Option<(u32, Trigger)> {
        let mut checked = self.checked.borrow_mut();
        let widget = &self.items[at];
        let trigger = match widget.kind {
            Kind::CheckBox => {
                let mut box_ = controls::CheckBox { checked: checked[at], disabled: false };
                let trigger = box_.toggle();
                checked[at] = box_.checked;
                trigger
            }
            Kind::Radio => {
                let radios: Vec<bool> = self.items.iter().map(|w| w.kind == Kind::Radio).collect();
                let index = u32::try_from(at).expect("a form's controls");
                let (start, end) = controls::radio_run(&radios, index);
                let run = &mut checked[start as usize..end as usize];
                controls::check_radio(run, index - start)
            }
            Kind::TextBox | Kind::List | Kind::Slider => None,
        };
        assert!(trigger.is_none() || matches!(widget.kind, Kind::CheckBox | Kind::Radio));
        assert!(trigger != Some(Trigger::Unchecked) || !checked[at], "unchecked is clear");
        assert!(trigger != Some(Trigger::Checked) || checked[at], "checked is set");
        trigger.map(|t| (widget.position, t))
    }

    /// The state control `at` draws in: pressed while the left button is down on it and the
    /// mouse over it.
    fn state(&self, at: usize) -> State {
        let pressed = self.press.get() == Some((at, true));
        let state = if pressed { State::Pressed } else { State::Normal };
        assert!(at < self.items.len(), "a control of the form");
        assert_eq!(state == State::Pressed, pressed);
        assert!(state.raised() != pressed, "a pressed control sinks");
        state
    }

    /// Draws a check box's picture in `place` from the atlas: `checked` or not, `pressed` or
    /// not. Returns the pixels written (none without the atlas).
    pub fn draw_check(
        &self,
        frame: &mut Frame<'_>,
        place: Rectangle,
        (checked, pressed): (bool, bool),
        (border, scaled): (u32, bool),
    ) -> u32 {
        let Some((width, height, texels)) = &self.atlas else { return 0 };
        let atlas = Picture { width: *width, height: *height, texels };
        let region = controls::check_box_cell(checked, pressed);
        let written = controls::draw_box(frame, place, (atlas, region), (border.min(8), scaled));
        assert!(region.right <= 120.0 && region.bottom <= 60.0, "a cell of the atlas");
        assert!(texels.len() == (*width * *height) as usize, "a whole atlas");
        assert!(written <= frame.width * frame.height, "within the frame");
        written
    }

    /// Draws the check boxes and radio buttons, each its picture for its state and its caption
    /// beside it in its own face from `faces` (by path; the system's Arial when the face is
    /// missing), sized for a form designed `designed_height` pixels high. Returns the controls
    /// drawn.
    pub fn draw(
        &self,
        frame: &mut Frame<'_>,
        (parent, exclusive): (Rectangle, bool),
        (faces, designed_height): (&std::collections::BTreeMap<String, Vec<u8>>, f32),
    ) -> u32 {
        let Some((width, height, texels)) = &self.atlas else { return 0 };
        let atlas = Picture { width: *width, height: *height, texels };
        let mut scratch = crate::text_scratch::take();
        let mut drawn = 0u32;
        for (at, widget) in self.items.iter().enumerate() {
            if !self.shown(at) {
                continue;
            }
            let pressed = self.state(at) == State::Pressed;
            let checked = self.checked.borrow()[at];
            let place = widget.layout.pixels(&parent, exclusive);
            let region = match widget.kind {
                Kind::CheckBox => controls::check_box_cell(checked, pressed),
                Kind::Radio => controls::radio_cell(checked, pressed),
                Kind::Slider => {
                    self.sliders.borrow()[at].draw(frame, place, atlas);
                    drawn += 1;
                    continue;
                }
                Kind::TextBox | Kind::List => continue,
            };
            if widget.boxed {
                widget.backing.draw(frame, place);
            }
            let look = (widget.border, widget.scaled);
            controls::draw_box(frame, place, (atlas, region), look);
            let bytes = faces.get(&widget.face).or_else(|| faces.get(crate::hud::SYSTEM_FONT));
            let font = bytes.and_then(|b| view::font::Font::parse(b).ok());
            if let (Some(font), false) = (font, widget.caption.is_empty()) {
                let off = if exclusive { 0.0 } else { 1.0 };
                let room = place.bottom - place.top - off;
                let sized = (room, designed_height);
                draw_caption(frame, (widget, place, sized), &font, &mut scratch);
            }
            drawn += 1;
        }
        assert!(drawn as usize <= self.items.len(), "a control drawn once");
        assert!(drawn as usize <= self.checked.borrow().len(), "a check each");
        assert!(scratch.outline.point_count <= view::font::POINTS_MAX);
        drawn
    }
}

/// Where a check box's or radio button's caption goes in its control `place`, `scaled` or not,
/// with a border of `border` pixels: the text label `UICheckBox::SetText` (10065a59) makes,
/// from the picture's 20 pixels (or, scaled, the control's height) past the left border to the
/// right border, between the borders down. `None` when it has no width: a control 20 pixels
/// wide or less is all picture, and its caption shows nowhere.
pub fn caption_place(place: Rectangle, border: u32, scaled: bool) -> Option<Rectangle> {
    assert!(border <= 8, "a thin border");
    #[allow(clippy::cast_precision_loss, reason = "a few pixels")]
    let inset = border as f32;
    let picture = if scaled { place.bottom - place.top } else { controls::CELL };
    let left = place.left + picture + inset;
    let right = place.right - inset;
    let found = Rectangle { left, top: place.top + inset, right, bottom: place.bottom - inset };
    assert!(found.left > place.left, "past the picture");
    assert!(found.right <= place.right, "inside the control");
    (found.right - found.left >= 1.0).then_some(found)
}

/// Draws `widget`'s caption in `font` in its label (`caption_place`), clipped to it as
/// `UIForm::DrawClippedText` clips a label's text: nothing at or right of the label's right
/// edge shows, a character crossing it cut at the pixel **[likely: the engine's clip
/// rectangle is read as a rectangle; whether Windows' text drawing honours it by pixel is
/// assumed]**. The text is centred down the label, its size as the control's record sizes it.
fn draw_caption(
    frame: &mut Frame<'_>,
    (widget, place, (room, designed_height)): (&Widget, Rectangle, (f32, f32)),
    font: &view::font::Font<'_>,
    scratch: &mut view::font::TextScratch,
) -> bool {
    let Some(label) = caption_place(place, widget.border, widget.scaled) else { return false };
    #[allow(clippy::cast_precision_loss, reason = "a screen's height")]
    let pixels = widget.text_pixels(font, room, frame.height as f32, designed_height);
    let at = (label.left, crate::hud::centred_baseline(font, pixels, label), label.right);
    let look = (pixels, widget.colour, widget.shadow);
    let wide = crate::hud::shadowed_text_clipped(font, &widget.caption, look, at, frame, scratch);
    assert!(wide >= 0.0, "text advances rightward");
    assert!(pixels >= 1.0, "a drawable size");
    wide > 0.0
}

impl Widget {
    /// Its text's em height in pixels in a control `control_height` pixels high on a screen
    /// `screen_height` high, on a form designed `designed_height` high (`crate::font_size`).
    pub fn text_pixels(
        &self,
        font: &view::font::Font<'_>,
        control_height: f32,
        screen_height: f32,
        designed_height: f32,
    ) -> f32 {
        #[allow(clippy::cast_possible_wrap, reason = "a thin border")]
        let scaling = crate::font_size::Scaling::of(
            self.control_type,
            self.scaled,
            self.border as i32,
            designed_height.max(1.0),
        );
        let pixels = scaling.pixels(
            (self.pixels, crate::hud::line_height(font, self.pixels)),
            control_height,
            screen_height.max(1.0),
        );
        assert!(pixels >= 1.0, "a drawable size");
        assert!(self.scaled || pixels == self.pixels, "a fixed font keeps its height");
        pixels
    }
}

/// A control from its record.
fn widget(
    row: &db::generated::dbuicontrols::Row<'_>,
    position: u32,
    kind: Kind,
    (fonts, strings): (Option<&db::Table<'_>>, Option<&[u8]>),
) -> Widget {
    let font = u32::try_from(row.font_index())
        .ok()
        .and_then(|f| fonts.and_then(|t| t.record(f)))
        .and_then(db::generated::dbuifonts::Row::new);
    #[allow(clippy::cast_precision_loss, reason = "a small height")]
    let pixels = font.map_or(12.0, |f| f.height_pixels().clamp(6, 64) as f32);
    let mut text = [0u16; 128];
    let caption = u32::try_from(row.string_table_begin())
        .ok()
        .filter(|id| *id > 0 && matches!(kind, Kind::CheckBox | Kind::Radio))
        .zip(strings)
        .and_then(|(id, dll)| db::strings::string(dll, id, &mut text).ok())
        .map_or_else(String::new, |n| String::from_utf16_lossy(&text[..n]));
    let limit = match kind {
        Kind::TextBox => u32::try_from(row.max_characters()).unwrap_or(0),
        Kind::CheckBox | Kind::Radio | Kind::List | Kind::Slider => 0,
    };
    let range = if kind == Kind::Slider {
        (row.start_range(), row.end_range(), row.current_range(), row.page_size())
    } else {
        (0, 0, 0, 1)
    };
    let made = Widget {
        position,
        index: row.form_index(),
        layout: crate::hud::layout_of_control(row),
        kind,
        border: u32::try_from(row.border_thickness_pixels().clamp(0, 8)).expect("clamped"),
        backing: crate::hud::Backing::of(row),
        scaled: row.scale_font(),
        caption,
        colour: rgb(row.text_red(), row.text_green(), row.text_blue()),
        pixels,
        control_type: row.control_type(),
        face: crate::hud::face_path(strings, font),
        shadow: font.is_some_and(|f| f.shadow()),
        selected: rgb(
            row.selected_list_box_red(),
            row.selected_list_box_green(),
            row.selected_list_box_blue(),
        ),
        focused: rgb(row.focused_line_red(), row.focused_line_green(), row.focused_line_blue()),
        limit: limit.min(controls::TEXT_CHARACTERS_MAX),
        starts_checked: row.start_checked() && matches!(kind, Kind::CheckBox | Kind::Radio),
        boxed: false,
        group: row.group_id(),
        range,
        sound: world_builder::files::base(row.sound_file()),
    };
    assert!(made.border <= 8 && (6.0..=64.0).contains(&made.pixels), "a sane look");
    assert!(made.limit <= controls::TEXT_CHARACTERS_MAX, "a limit the box holds");
    assert!(made.caption.is_empty() || matches!(kind, Kind::CheckBox | Kind::Radio));
    assert!(!made.starts_checked || matches!(kind, Kind::CheckBox | Kind::Radio), "boxes only");
    made
}

#[cfg(test)]
mod tests {
    use super::{Kind, Widgets};

    /// A check box's caption label, as `UICheckBox::SetText` (10065a59) makes it: from 20
    /// pixels past the left border (the control's height when scaled) to the right border, and
    /// none at all in a control 20 pixels wide or less, so the settings screen's narrow quality
    /// radios show no caption.
    #[test]
    fn a_check_box_caption_starts_past_its_picture() {
        use view::layout::Rectangle;
        let wide = Rectangle { left: 100.0, top: 50.0, right: 300.0, bottom: 74.0 };
        let label = super::caption_place(wide, 2, false).expect("room for text");
        assert_eq!((label.left, label.right), (122.0, 298.0), "20 past the border");
        assert_eq!((label.top, label.bottom), (52.0, 72.0), "between the borders");
        let scaled = super::caption_place(wide, 2, true).expect("room for text");
        assert_eq!(scaled.left, 126.0, "the control's height past the border");
        let narrow = Rectangle { right: 120.0, ..wide };
        assert!(super::caption_place(narrow, 0, false).is_none(), "all picture");
        assert!(super::caption_place(Rectangle { right: 121.0, ..wide }, 0, false).is_some());
    }
    use platform::{Button, Event};
    use view::controls::Trigger;
    use view::layout::Rectangle;

    /// The chat form's four radio buttons load in the form's order, Ally chosen as its record
    /// says; a click on another chooses it and clears Ally; a press dragged off does nothing.
    /// Checks that hiding the chat form's radio buttons, as its opening does for a player who
    /// is out (`FUN_005c2496`), takes them out of what shows, and showing them again brings them
    /// back.
    #[test]
    fn hidden_radio_buttons_do_not_show() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(widgets) = Widgets::load(&root, crate::hud::CHAT_FORM) else {
            eprintln!("no game data; skipping");
            return;
        };
        let radios: Vec<usize> = (0..widgets.items().len())
            .filter(|at| widgets.items()[*at].kind == Kind::Radio)
            .collect();
        assert_eq!(radios.len(), 4, "four radio buttons");
        for at in &radios {
            assert!(widgets.shown(*at), "shown to start");
            assert!(widgets.set_hidden(widgets.items()[*at].position, true));
            assert!(!widgets.shown(*at), "hidden");
        }
        for at in &radios {
            widgets.set_hidden(widgets.items()[*at].position, false);
            assert!(widgets.shown(*at), "shown again");
        }
        assert!(!widgets.set_hidden(u32::MAX, true), "no such control");
    }

    #[test]
    fn the_chat_radio_buttons_are_exclusive() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(widgets) = Widgets::load(&root, crate::hud::CHAT_FORM) else {
            eprintln!("no game data; skipping");
            return;
        };
        let radios: Vec<u32> =
            widgets.items().iter().filter(|w| w.kind == Kind::Radio).map(|w| w.position).collect();
        assert_eq!(radios.len(), 4, "Ally, All, Enemy, Custom");
        assert!(widgets.items().iter().any(|w| w.kind == Kind::TextBox && w.limit == 255));
        assert_eq!(widgets.checked(radios[0]), Some(true), "Ally starts chosen");
        let screen = Rectangle { left: 0.0, top: 0.0, right: 800.0, bottom: 600.0 };
        let all = widgets.items().iter().find(|w| w.position == radios[1]).unwrap();
        let place = all.layout.place(&screen, false);
        #[allow(clippy::cast_possible_truncation, reason = "on screen")]
        let (x, y) = ((place.left + 2.0) as i32, ((place.top + place.bottom) * 0.5) as i32);
        let down = Event::MouseDown { button: Button::Left, x, y };
        let dragged = [down, Event::MouseMoved { x: 0, y: 0 }];
        let off = Event::MouseUp { button: Button::Left, x: 0, y: 0 };
        assert!(widgets.click(&[dragged[0], dragged[1], off], (screen, false)).is_empty());
        let up = Event::MouseUp { button: Button::Left, x, y };
        let changes = widgets.click(&[down, up], (screen, false));
        assert_eq!(changes, [(radios[1], Trigger::Checked)]);
        assert_eq!(widgets.checked(radios[1]), Some(true));
        assert_eq!(widgets.checked(radios[0]), Some(false), "Ally cleared");
        let mut pixels = vec![0u32; 800 * 600];
        let mut frame = view::interface::Frame::new(800, 600, &mut pixels);
        let faces = std::collections::BTreeMap::new();
        assert_eq!(widgets.draw(&mut frame, (screen, false), (&faces, 600.0)), 4, "four drawn");
    }

    /// A press on a check box or radio button puts the form's tab stop on it, as
    /// `UIButton::ButtonDown` (10064f39) calls `UIForm::SetTabStop` (100722ff); a form that does
    /// not tab keeps no stop. Checked on the chat form's second radio button.
    #[test]
    fn a_press_puts_the_tab_stop_on_the_button() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(widgets) = Widgets::load(&root, crate::hud::CHAT_FORM) else {
            eprintln!("no game data; skipping");
            return;
        };
        let radios: Vec<u32> =
            widgets.items().iter().filter(|w| w.kind == Kind::Radio).map(|w| w.position).collect();
        let screen = Rectangle { left: 0.0, top: 0.0, right: 800.0, bottom: 600.0 };
        let all = widgets.items().iter().find(|w| w.position == radios[1]).unwrap();
        let place = all.layout.place(&screen, false);
        #[allow(clippy::cast_possible_truncation, reason = "on screen")]
        let (x, y) = ((place.left + 2.0) as i32, ((place.top + place.bottom) * 0.5) as i32);
        let down = [Event::MouseDown { button: Button::Left, x, y }];
        widgets.set_tabbing(false);
        widgets.click(&down, (screen, false));
        assert_eq!(widgets.focused(), None, "a form that does not tab has no stop");
        widgets.set_tabbing(true);
        let first = widgets.focused();
        assert_ne!(first, Some(radios[1]), "the stop starts elsewhere");
        widgets.click(&down, (screen, false));
        assert_eq!(widgets.focused(), Some(radios[1]), "the press moved it");
    }

    /// Focus order on the user's forms: a form whose record tabs starts focused on its first
    /// standard control, Tab walks them in form order with a run of radio buttons as one stop
    /// and wraps to the first, and Shift+Tab walks back; a form that does not tab has no focus
    /// and Tab leaves it so.
    #[test]
    fn tab_walks_the_focus_in_form_order() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut tried = 0;
        for form in 2..40 {
            let Ok(widgets) = Widgets::load(&root, form) else { continue };
            let items = widgets.items().to_vec();
            if items.len() < 2 {
                continue;
            }
            widgets.set_tabbing(false);
            assert!(!widgets.tab(&[Event::KeyDown(platform::KEY_TAB)]));
            assert_eq!(widgets.focused(), None, "no focus without tabbing");
            widgets.set_tabbing(true);
            assert_eq!(widgets.focused(), Some(items[0].position), "the first control");
            // The stops in order: each control but a slider, a radio run counted once.
            let stops = items
                .iter()
                .enumerate()
                .filter(|(at, w)| {
                    w.kind != Kind::Radio || *at == 0 || items[at - 1].kind != Kind::Radio
                })
                .filter(|(_, w)| w.kind != Kind::Slider)
                .count();
            let tab = [Event::KeyDown(platform::KEY_TAB)];
            let mut seen = vec![widgets.focused().unwrap()];
            for _ in 1..stops {
                assert!(widgets.tab(&tab), "Tab moves on");
                seen.push(widgets.focused().unwrap());
            }
            let order: Vec<i32> = seen
                .iter()
                .map(|p| items.iter().find(|w| w.position == *p).unwrap().index)
                .collect();
            assert!(order.windows(2).all(|w| w[0] <= w[1]), "form order on form {form}");
            if stops > 1 {
                assert!(widgets.tab(&tab), "wraps");
                assert_eq!(widgets.focused(), Some(seen[0]), "back to the first");
                let back = [Event::KeyDown(platform::KEY_SHIFT), Event::KeyDown(platform::KEY_TAB)];
                widgets.tab(&back);
                let last = *seen.last().unwrap();
                let landed = widgets.focused().unwrap();
                let kind_of = |p: u32| items.iter().find(|w| w.position == p).unwrap().kind;
                assert!(landed == last || kind_of(last) == Kind::Radio, "Shift+Tab goes back");
                widgets.tab(&[Event::KeyUp(platform::KEY_SHIFT)]);
            }
            tried += 1;
        }
        if tried == 0 {
            eprintln!("no game data; skipping");
        }
    }
}

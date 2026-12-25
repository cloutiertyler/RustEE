//! The properties a component's script sets, the size a component takes from its text when no
//! script gives one, and what each type does when its block ends (`notes/neoee_host.md` 9
//! 1.3). The types' own config classes (`LabelConfig`, `ButtonConfig`, `ComboBoxConfig`,
//! `MSButtonConfig::HandleInstruction` 0077a870 and their kin) are WON's and out of the port's
//! scope; what is here is what the lobby's screens need of them **[likely: from the keys'
//! names and the screens they build]**.

use super::build::{Build, Value, align, boolean, colour, hex};
use super::script::{split, unquote};
use super::tree::{BELOW, GROW_TO_BOTTOM, SAME_LEFT, SAME_SIZE_FLAGS, SAME_TOP, SAME_WIDTH};
use super::tree::{Background, Id, Layout, Rect};

impl Build<'_> {
    /// A property instruction on a component.
    #[allow(clippy::too_many_lines, reason = "one arm a property, as the config classes read them")]
    pub(super) fn property(&mut self, this: Id, key: &str, arguments: &str) {
        let pieces = split(arguments);
        let expression =
            |build: &Build<'_>, i: usize| pieces.get(i).and_then(|p| build.expression(this, p));
        match key {
            "text" => self.tree.node_mut(this).props.text = self.text(this, arguments),
            "passwordchar" => {
                self.tree.node_mut(this).props.password_char = arguments.trim().chars().next();
            }
            // `MSEtchedFrameGroupConfig::HandleInstruction` (0077ae70): the group's title.
            "title" if self.is_frame_group(this) => {
                let text = self.text(this, arguments);
                self.set_frame_title(this, text);
            }
            "fittext" => {
                let texts = pieces.iter().map(|p| self.text(this, p)).collect();
                self.tree.node_mut(this).props.fit_text = texts;
            }
            "textitem" => {
                let items = pieces.iter().map(|p| self.text(this, p)).collect();
                self.tree.node_mut(this).props.items.extend::<Vec<String>>(items);
            }
            "selitem" => {
                let selected = expression(self, 0).unwrap_or(0);
                self.tree.node_mut(this).props.selected = selected;
            }
            "textcolor" => self.tree.node_mut(this).props.text_colour = hex(arguments),
            "font" => self.tree.node_mut(this).props.font = font_name(arguments),
            "horzalign" => self.tree.node_mut(this).props.horizontal = align(arguments),
            "vertalign" => self.tree.node_mut(this).props.vertical = align(arguments),
            "wrap" => self.tree.node_mut(this).props.wrap = boolean(arguments),
            "setvisible" | "visible" => self.tree.node_mut(this).props.visible = boolean(arguments),
            "enable" => self.tree.node_mut(this).props.enabled = boolean(arguments),
            "background" => {
                let background = match pieces.get(1) {
                    Some(c) if pieces[0].eq_ignore_ascii_case("color") => {
                        colour(c).map_or(Background::None, Background::Colour)
                    }
                    _ => Background::None,
                };
                self.tree.node_mut(this).props.background = background;
            }
            "image" | "normalimage" | "defaultimage" => {
                let path = match self.lookup(this, arguments.trim().trim_start_matches('@')) {
                    Some(Value::Image(path)) if arguments.trim().starts_with('@') => path,
                    _ => unquote(arguments),
                };
                self.tree.node_mut(this).props.image = path;
            }
            "tile" => self.tree.node_mut(this).props.tile = boolean(arguments),
            "stretch" => self.tree.node_mut(this).props.stretch = boolean(arguments),
            "componentflags" => {
                let props = &mut self.tree.node_mut(this).props;
                props.translucent = super::skin::translucent(arguments, props.translucent);
            }
            "type" => self.tree.node_mut(this).props.button_type = unquote(arguments),
            "controlid" => {
                let id = arguments.trim().trim_start_matches('@').to_ascii_lowercase();
                self.tree.node_mut(this).props.control_id = id;
            }
            "sizeatleast" => {
                // Grows the component now, and keeps its own sizing off each way it set
                // (`ComponentConfig::HandleInstruction` 00772980, `GrowSize` 006dfcc0).
                let (width, height) =
                    (expression(self, 0).unwrap_or(0), expression(self, 1).unwrap_or(0));
                let props = &mut self.tree.node_mut(this).props;
                props.at_least.0 = props.at_least.0.max(width);
                props.at_least.1 = props.at_least.1.max(height);
                // A size an earlier `SetDesiredWidth` or `Size` fixed grows too, or the block's
                // end would put it back (NeoEE's Logout button: `SetDesiredWidth: 0` then
                // `SizeAtLeast: 120,50` is 120 wide in `original-lan-list.png`).
                props.fixed.0 = props.fixed.0.map(|fixed| fixed.max(width));
                props.fixed.1 = props.fixed.1.map(|fixed| fixed.max(height));
                // First each way not yet sized takes the desired size (`FUN_00771510`: a
                // width or height above 0 counts as sized), then both grow to the minimum.
                let mut rect = self.tree.node(this).rect;
                let desired = self.desired(this);
                if rect.width <= 0 {
                    rect.width = desired.0;
                }
                if rect.height <= 0 {
                    rect.height = desired.1;
                }
                rect.width = rect.width.max(width);
                rect.height = rect.height.max(height);
                self.tree.resize(this, rect);
                self.tree.settle();
            }
            "size" => {
                let (width, height) = (expression(self, 0), expression(self, 1));
                self.tree.node_mut(this).props.fixed = (width, height);
                let rect = self.tree.node(this).rect;
                let (w, h) = (width.unwrap_or(rect.width), height.unwrap_or(rect.height));
                self.tree.resize(this, Rect { width: w, height: h, ..rect });
                self.tree.settle();
            }
            "setdesiredsize" | "setdesiredwidth" | "setdesiredheight" => {
                // The desired size now plus the padding given, each way named
                // (`FUN_006dff90`, `FUN_006dffe0`, `FUN_006e0020`).
                let (desired_width, desired_height) = self.desired(this);
                let rect = self.tree.node(this).rect;
                let (pad_width, pad_height) = match key {
                    "setdesiredsize" => (expression(self, 0), expression(self, 1)),
                    "setdesiredwidth" => (expression(self, 0), None),
                    _ => (None, expression(self, 0)),
                };
                let width = pad_width.map_or(rect.width, |p| desired_width + p);
                let height = pad_height.map_or(rect.height, |p| desired_height + p);
                let fixed = &mut self.tree.node_mut(this).props.fixed;
                fixed.0 = fixed.0.or(pad_width.map(|_| width));
                fixed.1 = fixed.1.or(pad_height.map(|_| height));
                self.tree.resize(this, Rect { width, height, ..rect });
                self.tree.settle();
            }
            "width" => self.tree.node_mut(this).props.fixed.0 = expression(self, 0),
            "height" => self.tree.node_mut(this).props.fixed.1 = expression(self, 0),
            "top" | "left" => {
                let value = self.expression(this, arguments).unwrap_or(0);
                let mut rect = self.tree.node(this).rect;
                if key == "top" {
                    rect.y = value
                } else {
                    rect.x = value
                }
                self.tree.resize(this, rect);
            }
            "pos" | "possize" => {
                // `Component::SetPos` (006dfc70), and `SetPosSize` (006dfcf0) with the size.
                let mut rect = self.tree.node(this).rect;
                rect.x = expression(self, 0).unwrap_or(0);
                rect.y = expression(self, 1).unwrap_or(0);
                if key == "possize" {
                    rect.width = expression(self, 2).unwrap_or(0);
                    rect.height = expression(self, 3).unwrap_or(0);
                    // A size the script gave stays when the block ends, as `Size:`'s does.
                    self.tree.node_mut(this).props.fixed = (Some(rect.width), Some(rect.height));
                }
                self.tree.resize(this, rect);
                self.tree.settle();
            }
            // `ButtonConfig::HandleInstruction` (0076d2e0) hands it to the button's `SetCheck`.
            "setcheck" => self.tree.node_mut(this).props.checked = boolean(arguments),
            "solidcolor" => self.tree.node_mut(this).props.solid = colour(arguments),
            "outlinecolor" => self.tree.node_mut(this).props.outline = colour(arguments),
            "up" => self.tree.node_mut(this).props.up = boolean(arguments),
            "thickness" => {
                self.tree.node_mut(this).props.thickness = expression(self, 0).unwrap_or(1)
            }
            "listid" | "grouptype" => self.tree.node_mut(this).props.list_id = unquote(arguments),
            "listboxheight" => {
                self.tree.node_mut(this).props.list_height = expression(self, 0).unwrap_or(0);
            }
            "numcolumns" | "columnwidth" => {
                // At most 64 columns: a script's count is untrusted.
                let index = expression(self, 0).and_then(|n| usize::try_from(n).ok());
                let index = index.filter(|&n| n < 64).unwrap_or(0);
                let width = expression(self, 1).unwrap_or(0);
                let widths = &mut self.tree.node_mut(this).props.cell_widths;
                if key == "numcolumns" {
                    widths.resize(index, 0);
                } else {
                    if widths.len() <= index {
                        widths.resize(index + 1, 0);
                    }
                    widths[index] = width;
                }
            }
            "dynamicsizecolumn" => {
                let index = expression(self, 0).and_then(|n| usize::try_from(n).ok());
                self.tree.node_mut(this).props.dynamic_column = index.filter(|&n| n < 64);
            }
            "drawframe" => self.tree.node_mut(this).props.bare = !boolean(arguments),
            "showbuttonwhendisabled" => {
                self.tree.node_mut(this).props.hides_button = !boolean(arguments);
            }
            "headerheight" => {
                self.tree.node_mut(this).props.header_height = expression(self, 0).unwrap_or(0);
            }
            _ => self.container_property(this, key, &pieces),
        }
    }

    /// The properties that name other components: columns, tabs, quadrants, scroll areas.
    fn container_property(&mut self, this: Id, key: &str, pieces: &[String]) {
        let find = |build: &Build<'_>, i: usize| {
            pieces.get(i).and_then(|p| build.tree.find(this, p.trim()))
        };
        let number = |i: usize| pieces.get(i).and_then(|p| p.trim().parse::<i32>().ok());
        match key {
            "addcolumn" => {
                if let Some(column) = find(self, 0) {
                    let width = number(1).unwrap_or(0);
                    self.tree.node_mut(this).props.columns.push((column, width));
                }
            }
            "addtab" => {
                if let (Some(button), Some(page)) = (find(self, 0), find(self, 1)) {
                    self.tree.node_mut(this).props.tabs.push((button, page));
                }
            }
            "addquadrant" => {
                let side = pieces.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                if let Some(part) = find(self, 0) {
                    let slot = usize::from(side != "left");
                    self.tree.node_mut(this).props.split[slot] = Some(part);
                }
            }
            "addcomplexsplitter" => self.tree.node_mut(this).props.split[2] = find(self, 0),
            "splitterpercentages" => {
                self.tree.node_mut(this).props.split_percent = number(0).unwrap_or(50);
            }
            "minleftright" => {
                let margins = [number(0).unwrap_or(0), number(1).unwrap_or(0)];
                self.tree.node_mut(this).props.split_margins = margins;
            }
            "containedcomponent" => {
                let part = find(self, 0);
                self.tree.node_mut(this).props.contained = part;
                // The framed part is drawn with the group, as one of its children.
                if let Some(part) = part.filter(|p| !self.tree.node(this).added.contains(p)) {
                    self.tree.node_mut(this).added.push(part);
                }
            }
            "scrollarea" => self.tree.node_mut(this).props.scroll_area = find(self, 0),
            "tabbaroverlap" | "taboverlap" | "tabvertoffset" | "tabhorzoffset" => {
                let slot = ["tabhorzoffset", "taboverlap", "tabbaroverlap", "tabvertoffset"]
                    .iter()
                    .position(|k| *k == key)
                    .expect("one of the four");
                self.tree.node_mut(this).props.tab_spacing[slot] = number(0).unwrap_or(0);
            }
            _ => {}
        }
    }

    /// The size a component takes from its text and skin.
    pub(super) fn desired(&self, id: Id) -> (i32, i32) {
        let node = self.tree.node(id);
        let kind = node.kind.to_ascii_lowercase();
        let props = &node.props;
        let skin_font = |role: &str| self.skins.for_role(role).map(|s| s.font.clone());
        match kind.as_str() {
            "label" => {
                let font = self.font(id, &props.font);
                let width = if props.wrap { 0 } else { self.measure_width(&font, &props.text) };
                (width, self.measure_height(&font))
            }
            "wonbutton" | "wontabbutton" | "wonheaderbuttonskin" | "wonheaderbutton" => {
                let role = self.button_role(id);
                let skin = self.skins.for_role(&role);
                let font_name = if props.font.is_empty() {
                    skin_font(&role).unwrap_or_default()
                } else {
                    props.font.clone()
                };
                let font = self.font(id, &font_name);
                let widest = props
                    .fit_text
                    .iter()
                    .chain(std::iter::once(&props.text))
                    .map(|t| self.measure_width(&font, t))
                    .max()
                    .unwrap_or(0);
                // `WONButton::GetDesiredSize` (00703880) through the skin's paddings.
                let text = (widest, self.measure_height(&font));
                skin.map_or(text, |s| s.desired(text))
            }
            "woncheckbox" | "wonradiobutton" => {
                // `WONButton::GetDesiredSize` (00703880) with the check box skin (a radio
                // button's with the radio skin, `SetRadioButton`): the text
                // or the 20 square images, whichever is larger, and the paddings (`HorzTextPad`
                // on the left, 8 on the right, 4 above and below): 28 high at the most with
                // NeoEE's text, as `original-lan-options.png`'s checks are 34 apart with
                // `ChainLayout`'s 6 between.
                let font = self.font(id, &props.font);
                let text = if props.text.is_empty() {
                    (0, 0)
                } else {
                    (self.measure_width(&font, &props.text), self.measure_height(&font))
                };
                let role = if kind == "wonradiobutton" { "radiobutton" } else { "checkbox" };
                let skin = self.skins.for_role(role);
                skin.map_or(text, |s| s.desired(text))
            }
            "woncombobox" => {
                // `WONComboBox::GetDesiredSize` (00704c90): its input box's height and 2; 100
                // wide with no entries yet (the Options page's default-tab combo, whose entries
                // a later `Modify` adds), else the widest entry's line (its text and 2), 10 and
                // its button's own width.
                let font = self.font(id, &props.font);
                let height = self.measure_height(&font) + 6 + 2;
                let widest = props.items.iter().map(|t| self.measure_width(&font, t)).max();
                (widest.map_or(100, |w| w + 2 + 10 + self.combo_button_width()), height)
            }
            // `InputBox::GetDesiredSize` (006e3630, read from the binary): 100 wide, its font's
            // height and 6 high [sure].
            "inputbox" => (100, self.measure_height(&self.font(id, &props.font)) + 6),
            "imagecomponent" | "imagetextbutton" | "crosspromotionbutton" => {
                self.image_size(&props.image)
            }
            "wonclosebutton" => {
                let skin = self.skins.for_role("closebutton");
                let piece = skin.and_then(|s| s.state(super::skin::State::Normal));
                piece.map_or((16, 16), |p| (p.0.region[2], p.0.region[3]))
            }
            // `MSEtchedFrameGroup::GetDesiredSize` (006ebb90, read from the binary): its part as
            // it stands and 20 across; the title label's height, the part's and 20 down; 20 by
            // 20 with no part [sure].
            "msetchedframegroup" => {
                let Some(part) = props.contained else { return (20, 20) };
                let part = self.tree.node(part).rect;
                let label = node.names.get("label").map_or(0, |&l| self.tree.node(l).rect.height);
                (part.width + 20, label + part.height + 20)
            }
            _ if !node.added.is_empty() => {
                let right = node.added.iter().map(|&c| self.tree.node(c).rect.right()).max();
                let bottom = node.added.iter().map(|&c| self.tree.node(c).rect.bottom()).max();
                (right.unwrap_or(0), bottom.unwrap_or(0))
            }
            _ => (0, 0),
        }
    }

    /// A combo box's button's width: its skin's image's (NeoEE's and the base's `ComboButton`
    /// is `Size: 18,18`), drawn as high as the combo.
    pub fn combo_button_width(&self) -> i32 {
        let skin = self.skins.for_role("combobutton");
        let piece = skin.and_then(|s| s.state(super::skin::State::Normal));
        let width = piece.map_or(18, |p| p.0.size.map_or(p.0.region[2], |s| s.0));
        assert!(width >= 0, "an image's width");
        assert!(width < 1 << 15, "an image's width on a screen");
        width
    }

    /// The skin role a button takes: its `Type:`, else a tab button's or a push button's.
    pub fn button_role(&self, id: Id) -> String {
        let node = self.tree.node(id);
        if !node.props.button_type.is_empty() {
            return node.props.button_type.to_ascii_lowercase();
        }
        let role =
            if node.kind.eq_ignore_ascii_case("wontabbutton") { "tabbutton" } else { "pushbutton" };
        role.to_owned()
    }

    fn image_size(&self, path: &str) -> (i32, i32) {
        if path.is_empty() {
            return (0, 0);
        }
        self.measure().image_size(path).unwrap_or((0, 0))
    }

    /// What a type does when its block ends: tab controls lay out their tabs and pages,
    /// splitters their quadrants, scroll containers their area, list controls their header.
    pub(super) fn finish_kind(&mut self, id: Id) {
        let kind = self.tree.node(id).kind.to_ascii_lowercase();
        match kind.as_str() {
            "wontabctrl" => self.finish_tabs(id),
            "wondialogback" => self.tree.node_mut(id).props.pads = self.skins.dialog_pads,
            "splitter" => {
                let props = &self.tree.node(id).props;
                let [left, right, middle] = props.split;
                let (percent, margins) = (props.split_percent, props.split_margins);
                for part in [left, middle, right].into_iter().flatten() {
                    self.show_in(id, part);
                }
                let layout = Layout::Split { splitter: id, left, middle, right, percent, margins };
                self.tree.run(&layout);
                self.tree.node_mut(id).layouts.push(layout);
            }
            "wonscrollcontainer" => {
                if let Some(area) = self.tree.node(id).props.scroll_area {
                    self.show_in(id, area);
                    let layout = Layout::Child {
                        target: area,
                        reference: id,
                        flags: SAME_SIZE_FLAGS | SAME_LEFT | SAME_TOP,
                        offsets: [0; 4],
                    };
                    self.tree.run(&layout);
                    self.tree.node_mut(id).layouts.push(layout);
                }
            }
            "wonlistctrl" => self.finish_list(id),
            "msetchedframegroup" => self.finish_frame_group(id),
            "gamebrowserctrl" => {
                // `GameBrowserCtrl::UpdateButtons` (007a7520), run as the control is made:
                // Back, Forward and Stop are enabled by the browser's history and loading
                // (7e63c0, 7e63f0, 7e63a0), which the port's page, left empty, never has.
                for name in ["BackButton", "ForwardButton", "StopButton"] {
                    if let Some(button) = self.tree.child(id, name) {
                        self.tree.node_mut(button).props.enabled = false;
                    }
                }
            }
            // The screens of `RootScreen` place their lower bar's point before their
            // scripts' layouts whenever they are sized (007af9a0).
            "lanscreen" | "internetscreen" | "loginscreen" => {
                self.tree.node_mut(id).layouts.insert(0, Layout::RootScreen { screen: id });
                self.tree.relayout(id);
            }
            _ => {}
        }
        if kind.ends_with("listctrl") && kind != "wonlistctrl" {
            self.finish_columns(id);
        }
    }

    /// Shows `part` inside `container`.
    fn show_in(&mut self, container: Id, part: Id) {
        let node = self.tree.node_mut(container);
        node.added.retain(|&c| c != part);
        node.added.push(part);
        self.tree.node_mut(part).shown_in = Some(container);
    }

    /// A tab control's buttons side by side from its horizontal offset, each overlapping the
    /// last by the tab overlap, and its page area below them less the bar overlap; each page
    /// laid over the page area.
    fn finish_tabs(&mut self, id: Id) {
        let tabs = self.tree.node(id).props.tabs.clone();
        let [_, overlap, bar_overlap, _] = self.tree.node(id).props.tab_spacing;
        // The tabs sit in the tab bar (`FUN_006f33e0`: each starts where the one before ends, less
        // the overlap, at the bar's top). The bar's height is the first tab's (`AddTab`
        // 006f4530 gives a tab bar of no height its first tab's). A tab not chosen is drawn
        // shifted by the horizontal and vertical offsets and cut to the bar's clipped part;
        // the chosen one is raised out of it (`Tree::tab_shift`).
        let mut x = 0;
        let mut tallest = 0;
        for (at, &(button, _)) in tabs.iter().enumerate() {
            self.show_in(id, button);
            let mut rect = self.tree.node(button).rect;
            (rect.x, rect.y) = (x, 0);
            self.tree.resize(button, rect);
            x += rect.width - overlap;
            if at == 0 {
                tallest = rect.height;
            }
        }
        let Some(area) = self.tree.child(id, "_ContainerLayout") else { return };
        self.show_in(id, area);
        let top = tallest - bar_overlap;
        let layout = Layout::Child {
            target: area,
            reference: id,
            flags: SAME_LEFT | SAME_TOP | SAME_WIDTH | GROW_TO_BOTTOM,
            offsets: [0, top, 0, 0],
        };
        // First, since a script can lay its own parts by the area (the room's `Back`).
        self.tree.node_mut(id).layouts.insert(0, layout);
        self.tree.relayout(id);
        // Each page sits inside the area by the tab control's margins, 5 on every side
        // (`TabCtrl`'s constructor 006f37b0 sets `+0x98` to `+0xa4`; `FUN_006f3d80` places the
        // chosen page by them) [sure].
        let margin = TAB_MARGIN;
        for &(_, page) in &tabs {
            self.show_in(area, page);
            let layout = Layout::Child {
                target: page,
                reference: area,
                flags: SAME_SIZE_FLAGS | SAME_LEFT | SAME_TOP,
                offsets: [margin, margin, -2 * margin, -2 * margin],
            };
            self.tree.run(&layout);
            self.tree.node_mut(area).layouts.push(layout);
        }
        self.tree.node_mut(id).props.parts[0] = Some(area);
        // A tab control no script sized is as tall as its tabs and its tallest page
        // **[likely: the bottom tab control of the game room has no other height]**.
        if self.tree.node(id).props.fixed.1.is_none() {
            let tallest_page =
                tabs.iter().map(|&(_, page)| self.desired(page).1).max().unwrap_or(0);
            let rect = Rect { height: top + tallest_page + 2 * margin, ..self.tree.node(id).rect };
            self.tree.resize(id, rect);
        }
    }

    fn is_frame_group(&self, id: Id) -> bool {
        self.tree.node(id).kind.eq_ignore_ascii_case("msetchedframegroup")
    }

    /// A frame group's title label, made as its constructor makes it (006eba00): a `Label`
    /// with nothing in it and no size, its text centred (`SetHorzAlign(1)`), which the config's
    /// `Label` names (0077adb0).
    fn frame_label(&mut self, group: Id) -> Option<Id> {
        assert!(self.is_frame_group(group), "a frame group's label");
        if let Some(&label) = self.tree.node(group).names.get("label") {
            return Some(label);
        }
        let label = self.tree.add("Label", "Label", Some(group)).ok()?;
        self.tree.node_mut(label).props.horizontal = super::tree::Align::Center;
        assert!(self.tree.node(label).rect == Rect::default(), "no size until a title");
        Some(label)
    }

    /// `MSEtchedFrameGroup::SetTitle` (006ebca0): the label takes the text, then its own
    /// desired size and 10 across (`FUN_006dff90(10, 0)`).
    fn set_frame_title(&mut self, group: Id, text: String) {
        let Some(label) = self.frame_label(group) else { return };
        self.tree.node_mut(label).props.text = text;
        let (width, height) = self.desired(label);
        let rect = Rect { width: width + 10, height, ..self.tree.node(label).rect };
        self.tree.resize(label, rect);
        assert!(self.tree.node(label).rect.width >= 10, "the title's margins");
    }

    /// A frame group as `MSEtchedFrameGroup::AddedToParent` (006ebbe0) sets it up: the title
    /// label and the framed part become its children, in that order, the label 5 in from the
    /// left at the top, the part 10 in on each side, 10 below the label and 10 above the
    /// bottom (`Layout: Label, SameLeft, this, 5`; `Layout: part, SameLeft SameWidth, this, 10,
    /// 0, -20`; `Layout: part, Below, Label, 0, 10`; `Layout: part, GrowToBottom, this, 0, 0,
    /// 0, -10`) [sure]. The group's own size is its desired one (006ebb90), which the block's
    /// end gave it.
    fn finish_frame_group(&mut self, id: Id) {
        assert!(self.is_frame_group(id), "a frame group's own layouts");
        let Some(label) = self.frame_label(id) else { return };
        self.show_in(id, label);
        let mut layouts = vec![Layout::Child {
            target: label,
            reference: id,
            flags: SAME_LEFT,
            offsets: [5, 0, 0, 0],
        }];
        if let Some(part) = self.tree.node(id).props.contained {
            self.show_in(id, part);
            layouts.extend([
                Layout::Child {
                    target: part,
                    reference: id,
                    flags: SAME_LEFT | SAME_WIDTH,
                    offsets: [10, 0, -20, 0],
                },
                Layout::Child {
                    target: part,
                    reference: label,
                    flags: BELOW,
                    offsets: [0, 10, 0, 0],
                },
                Layout::Child {
                    target: part,
                    reference: id,
                    flags: GROW_TO_BOTTOM,
                    offsets: [0, 0, 0, -10],
                },
            ]);
        }
        assert!(!layouts.is_empty(), "the label at least");
        self.tree.node_mut(id).layouts.extend(layouts);
        self.tree.relayout(id);
    }

    /// A list control: its header row of the header height, the rows below.
    fn finish_list(&mut self, id: Id) {
        let header = self.tree.child(id, "_Header");
        let rows = self.tree.child(id, "_MultiListArea");
        let height = self.tree.node(id).props.header_height;
        for (part, top) in [(header, 0), (rows, height)] {
            let Some(part) = part else { continue };
            self.show_in(id, part);
            let flags = if top == 0 {
                SAME_LEFT | SAME_TOP | SAME_WIDTH
            } else {
                SAME_LEFT | SAME_TOP | SAME_WIDTH | GROW_TO_BOTTOM
            };
            // The list's own frame, two lines, keeps its parts that far in
            // (`original-lan-list.png`: the frame at 9 and 10, the header from 11, the rows
            // ending 2 above the frame's bottom).
            let offsets = [FRAME, top + FRAME, -2 * FRAME, if top == 0 { 0 } else { -FRAME }];
            let layout = Layout::Child { target: part, reference: id, flags, offsets };
            self.tree.run(&layout);
            self.tree.node_mut(id).layouts.push(layout);
        }
        if let Some(header) = header {
            let rect = Rect { height, ..self.tree.node(header).rect };
            self.tree.node_mut(header).props.fixed.1 = Some(height);
            self.tree.resize(header, rect);
        }
        self.tree.node_mut(id).props.parts = [header, rows];
    }

    /// A server list's columns go across its list's header.
    fn finish_columns(&mut self, id: Id) {
        let columns = self.tree.node(id).props.columns.clone();
        let Some(list) = self.tree.child(id, "ListBox") else { return };
        let Some(header) = self.tree.node(list).props.parts[0] else { return };
        for &(column, _) in &columns {
            self.show_in(header, column);
        }
        let layout = Layout::Columns { header, columns };
        self.tree.run(&layout);
        self.tree.node_mut(header).layouts.push(layout);
    }
}

/// A tab control's margin round its page (`TabCtrl` 006f37b0).
const TAB_MARGIN: i32 = 5;

/// The thickness of a list control's frame: two lines (`Painter::sunken_frame`).
const FRAME: i32 = 2;

/// A font argument's resource name.
fn font_name(arguments: &str) -> String {
    arguments.trim().trim_start_matches('@').to_owned()
}

#[cfg(test)]
mod tests {
    use super::super::build::{Build, Files, FontSpec, Measure};
    use super::super::tree::{Align, Background, Colour, Id, Rect};
    use std::collections::BTreeMap;

    /// Eight pixels a character, a line as tall as its font plus three, images 100 by 20.
    struct Fixed;

    impl Measure for Fixed {
        fn width(&self, _: &FontSpec, text: &str) -> i32 {
            8 * i32::try_from(text.chars().count()).unwrap()
        }
        fn height(&self, font: &FontSpec) -> i32 {
            font.pixels() + 3
        }
        fn image_size(&self, _: &str) -> Option<(i32, i32)> {
            Some((100, 20))
        }
    }

    struct Memory(BTreeMap<String, String>);

    impl Files for Memory {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            self.0.get(path).map(|s| s.as_bytes().to_vec())
        }
    }

    /// The tree a script `body` builds inside a container named `Screen`.
    fn built(body: &str, run: impl FnOnce(&Build<'_>, Id)) {
        let script = format!("Container Screen {{\n{body}\n}}\n");
        let files = Memory(BTreeMap::from([("main.cfg".to_owned(), script)]));
        let mut build = Build::new(&files, &Fixed);
        build.run_file("main.cfg").unwrap();
        assert!(build.notes.is_empty(), "{:?}", build.notes);
        let screen = build.tree.child(build.root, "Screen").unwrap();
        run(&build, screen);
    }

    fn named(build: &Build<'_>, screen: Id, name: &str) -> Id {
        build.tree.child(screen, name).unwrap_or_else(|| panic!("no {name}"))
    }

    /// Each plain property lands on the component's record: text, colour, alignments, wrap,
    /// visibility, enabling, thickness, the control id with its `@` dropped and its case, and
    /// the image, the font name and the type, in the keys' own spellings.
    #[test]
    fn plain_properties_set_their_fields() {
        let body = "Label A { Text: \"Hello\"; TextColor: ff8800; HorzAlign: Center; \
            VertAlign: Bottom; Wrap: true; Enable: false; SetVisible: yes; Thickness: 3; \
            ControlId: @MyButton; Font: @BoldFont; Type: Option; Image: \"art\\a.tga\" }\n\
            Label B { SetVisible: no; Enable: 1; TextColor: 1234567 }";
        built(body, |build, screen| {
            let a = &build.tree.node(named(build, screen, "A")).props;
            assert_eq!(a.text, "Hello");
            assert_eq!(a.text_colour, Some(0x00ff_8800));
            assert_eq!((a.horizontal, a.vertical), (Align::Center, Align::End));
            assert!(a.wrap && !a.enabled && a.visible);
            assert_eq!(a.thickness, 3);
            assert_eq!(a.control_id, "mybutton");
            assert_eq!((a.font.as_str(), a.button_type.as_str()), ("BoldFont", "Option"));
            assert_eq!(a.image, "art\\a.tga");
            let b = &build.tree.node(named(build, screen, "B")).props;
            assert!(!b.visible && b.enabled);
            assert_eq!(b.text_colour, None, "seven digits are not a colour");
        });
    }

    /// A background is a colour by hex digits or by the scheme's name (lower-cased), and
    /// anything else is no background; solid and outline colours take the same forms.
    #[test]
    fn backgrounds_and_colours_take_values_or_scheme_names() {
        let body = "Container A { Background: Color, 0000ff }\n\
            Container B { Background: Color, (STD, Window); SolidColor: (STD, Text); \
            OutlineColor: 00ff00 }\n\
            Container C { Background: Image, 0000ff }";
        built(body, |build, screen| {
            let props = |name| &build.tree.node(named(build, screen, name)).props;
            assert_eq!(props("A").background, Background::Colour(Colour::Value(0x0000_00ff)));
            assert_eq!(props("B").background, Background::Colour(Colour::Scheme("window".into())));
            assert_eq!(props("B").solid, Some(Colour::Scheme("text".into())));
            assert_eq!(props("B").outline, Some(Colour::Value(0x0000_ff00)));
            assert_eq!(props("C").background, Background::None);
        });
    }

    /// `Size`, `Width`, `Height` and `Left`/`Top` place and fix a component's size; each way a
    /// script fixed is remembered, and one it did not is left to the component's own sizing
    /// (`ComponentConfig::HandleInstruction` 00772980).
    #[test]
    fn size_and_position_properties_fix_what_they_name() {
        let body = "Container A { Size: 50,20; Left: 12; Top: 7 }\n\
            Container B { Width: 70 }\n\
            Container C { Height: 9; Size: 30,10 }";
        built(body, |build, screen| {
            let a = build.tree.node(named(build, screen, "A"));
            assert_eq!(a.props.fixed, (Some(50), Some(20)));
            assert_eq!(a.rect, Rect { x: 12, y: 7, width: 50, height: 20 });
            let b = build.tree.node(named(build, screen, "B"));
            assert_eq!(b.props.fixed, (Some(70), None));
            assert_eq!(b.rect.width, 70, "a fixed width is the width when the block ends");
            let c = build.tree.node(named(build, screen, "C"));
            assert_eq!(c.props.fixed, (Some(30), Some(10)), "the later Size wins");
        });
    }

    /// A component asked to be at least a size grows to it and remembers the minimum, which
    /// only ever rises: asking for less afterwards changes nothing (`GrowSize` 006dfcc0).
    #[test]
    fn size_at_least_only_grows() {
        let body = "Label A { Text: \"ab\"; SizeAtLeast: 100,30; SizeAtLeast: 60,50 }";
        built(body, |build, screen| {
            let a = build.tree.node(named(build, screen, "A"));
            assert_eq!(a.props.at_least, (100, 50));
            assert!(a.rect.width >= 100 && a.rect.height >= 50, "{:?}", a.rect);
        });
    }

    /// A component sized by its text keeps the padding the script gave over the desired size:
    /// `SetDesiredSize` both ways, `SetDesiredWidth` or `SetDesiredHeight` one, the other left
    /// as it was.
    #[test]
    fn desired_size_properties_pad_the_text_size() {
        let body = "Label A { Text: \"abcd\"; SetDesiredSize: 10,6 }\n\
            Label B { Text: \"abcd\"; SetDesiredWidth: 4 }\n\
            Label C { Text: \"abcd\"; SetDesiredHeight: 2 }";
        built(body, |build, screen| {
            let height = build.measure_height(&build.font(screen, ""));
            let rect = |name| build.tree.node(named(build, screen, name)).rect;
            assert_eq!((rect("A").width, rect("A").height), (32 + 10, height + 6));
            assert_eq!(rect("B").width, 32 + 4);
            assert_eq!(rect("C").height, height + 2);
            let fixed = |name| build.tree.node(named(build, screen, name)).props.fixed;
            assert_eq!(fixed("B"), (Some(36), None), "only the way it named");
            assert_eq!(fixed("C"), (None, Some(height + 2)));
        });
    }

    /// Columns, tabs, quadrants, the splitter's share, the scroll area and the tab spacings
    /// name components of the block and record them in the order given; a name that is not a
    /// component is skipped.
    #[test]
    fn container_properties_name_their_parts() {
        let body = "Container Table { Label One {}; Label Two {}; Container Left {}; \
            Container Right {}; Container Area {}\n\
            AddColumn: One, 120; AddColumn: Two, 80; AddColumn: Missing, 5\n\
            AddTab: One, Two\n\
            AddQuadrant: Left, left; AddQuadrant: Right, right; AddComplexSplitter: Area\n\
            SplitterPercentages: 30; MinLeftRight: 300,150; ScrollArea: Area\n\
            TabHorzOffset: 5; TabOverlap: 2; TabBarOverlap: 1; TabVertOffset: 3 }";
        built(body, |build, screen| {
            let table = named(build, screen, "Table");
            let part = |name| named(build, table, name);
            let props = &build.tree.node(table).props;
            assert_eq!(props.columns, [(part("One"), 120), (part("Two"), 80)]);
            assert_eq!(props.tabs, [(part("One"), part("Two"))]);
            assert_eq!(props.split, [Some(part("Left")), Some(part("Right")), Some(part("Area"))]);
            assert_eq!(props.split_percent, 30);
            assert_eq!(props.split_margins, [300, 150]);
            assert_eq!(props.scroll_area, Some(part("Area")));
            assert_eq!(props.tab_spacing, [5, 2, 1, 3], "offset, overlap, bar overlap, vertical");
        });
    }

    /// A splitter puts its split at its share of the width, cut to a whole pixel and kept the
    /// `MinLeftRight` margins from the edges, and centres the middle piece on it, half its width
    /// (rounded down) either side, as `Splitter::SetSplitPos` (006f2dd0) does: the LAN room's
    /// 65 percent of 3825 is 2486, so the chat ends at 2406, where NeoEE's does at 3840 by 2160.
    #[test]
    fn a_splitter_centres_its_middle_on_its_share() {
        let body = "Splitter Wide { Container Left {}; Container Right {}; \
            Container Middle { Size: 161,10 }\n\
            AddQuadrant: Left,Left; AddQuadrant: Right,Right; AddComplexSplitter: Middle,LeftRight\n\
            MinLeftRight: 300,150; SplitterPercentages: 65,0; Size: 3825,500 }\n\
            Splitter Narrow { Container Left {}; Container Right {}\n\
            AddQuadrant: Left,Left; AddQuadrant: Right,Right\n\
            MinLeftRight: 300,150; SplitterPercentages: 10,0; Size: 1000,500 }";
        built(body, |build, screen| {
            let rect = |splitter: &str, part: &str| {
                let r = build.tree.node(named(build, named(build, screen, splitter), part)).rect;
                (r.x, r.width)
            };
            assert_eq!(rect("Wide", "Left"), (0, 2406));
            assert_eq!(rect("Wide", "Middle"), (2406, 160), "80 either side of 2486");
            assert_eq!(rect("Wide", "Right"), (2566, 1259));
            assert_eq!(rect("Narrow", "Left"), (0, 300), "the left margin, not 100");
            assert_eq!(rect("Narrow", "Right"), (300, 700));
        });
    }

    /// `SizeAtLeast` after `SetDesiredWidth` keeps the larger width when the block ends (NeoEE's
    /// Logout button: 120 wide in `original-lan-list.png`), and a frame group draws and sizes
    /// the part it contains.
    #[test]
    fn size_at_least_grows_a_fixed_size_and_a_group_holds_its_part() {
        let body = "WONButton Out { Text: \"ab\"; SetDesiredWidth: 0; SizeAtLeast: 120,50 }\n\
            MSEtchedFrameGroup Frame { Container Inner { Label In { Text: \"x\" }; Add: In }; \
            ContainedComponent: Inner }";
        built(body, |build, screen| {
            let out = build.tree.node(named(build, screen, "Out"));
            assert_eq!((out.rect.width, out.rect.height), (120, 50));
            let frame = named(build, screen, "Frame");
            let inner = named(build, frame, "Inner");
            assert_eq!(build.tree.node(frame).props.contained, Some(inner));
            assert!(build.tree.node(frame).added.contains(&inner), "drawn with the group");
        });
    }

    /// What each type takes from its text when no script sized it: a label its text's width
    /// (none when it wraps), a button its widest text of the fit texts, a combo box its
    /// widest entry and its button, an input box 100 wide, an image its picture's size (none
    /// without one), a close button 16 square without its skin, and a container the extent of
    /// what it adds.
    #[test]
    fn desired_sizes_come_from_text_and_children() {
        let body = "Label Plain { Text: \"abcde\" }\n\
            Label Wrapped { Text: \"abcde\"; Wrap: true }\n\
            WONButton Fit { Text: \"x\"; FitText: \"short\", \"a longer one\" }\n\
            WONComboBox Pick { TextItem: \"aa\", \"bbbbbb\", \"cc\" }\n\
            InputBox Entry {}\n\
            ImageComponent Picture { Image: \"a.tga\" }\n\
            ImageComponent Blank {}\n\
            WONCloseButton Close {}\n\
            Container Holder { Label In { Text: \"abc\"; Left: 10; Top: 4 }; Add: In }";
        built(body, |build, screen| {
            let height = build.measure_height(&build.font(screen, ""));
            let desired = |name| build.desired(named(build, screen, name));
            assert_eq!(desired("Plain"), (40, height));
            assert_eq!(desired("Wrapped"), (0, height));
            assert_eq!(desired("Fit").0, 8 * 12, "the widest of the texts");
            assert_eq!(desired("Pick"), (48 + 2 + 10 + 18, height + 8));
            assert_eq!(desired("Entry"), (100, height + 6));
            assert_eq!(desired("Picture"), (100, 20));
            assert_eq!(desired("Blank"), (0, 0));
            assert_eq!(desired("Close"), (16, 16));
            assert_eq!(desired("Holder"), (10 + 24, 4 + height));
        });
    }

    /// A button's skin role is its type, lower-cased, else the tab button's or the push
    /// button's; and a tab control's buttons stand side by side in the tab bar, each overlapping
    /// the last, the chosen one raised and the rest shifted by the offsets (`Tree::tab_shift`),
    /// with the page area below them, the first tab's height less the bar overlap, and the
    /// control as tall as that, its tallest page and the margins of 5 round it (`finish_tabs`,
    /// 006f37b0).
    #[test]
    fn buttons_have_roles_and_tabs_stand_side_by_side() {
        let body = "WONTabCtrl Tabs {\n\
            WONTabButton T1 { Text: \"One\" }\n\
            WONTabButton T2 { Text: \"Two\" }\n\
            Container P1 { Label A { Text: \"x\" }; Add: A }\n\
            Container P2 { Label B { Text: \"yy\" }; Label C { Text: \"z\"; Top: 30 }; \
            Add: B, C }\n\
            AddTab: T1, P1; AddTab: T2, P2\n\
            TabHorzOffset: 5; TabOverlap: 2; TabBarOverlap: 1; TabVertOffset: 3 }\n\
            WONButton Plain { Text: \"p\" }\n\
            WONButton Menu { Type: Menu }";
        built(body, |build, screen| {
            assert_eq!(build.button_role(named(build, screen, "Plain")), "pushbutton");
            assert_eq!(build.button_role(named(build, screen, "Menu")), "menu");
            let tabs = named(build, screen, "Tabs");
            let (t1, t2) = (named(build, tabs, "T1"), named(build, tabs, "T2"));
            assert_eq!(build.button_role(t1), "tabbutton");
            let (first, second) = (build.tree.node(t1).rect, build.tree.node(t2).rect);
            assert_eq!((first.x, first.y, first.width), (0, 0, 24));
            assert_eq!((second.x, second.y), (24 - 2, 0), "overlapping the last by 2");
            assert_eq!(build.tree.tab_shift(tabs, t1), Some((0, 0, first.height)), "chosen");
            let height = build.measure_height(&build.font(screen, ""));
            assert_eq!(build.tree.tab_shift(tabs, t2), Some((5, 3, first.height - 1 - 3)), "cut");
            let top = height - 1;
            let tallest = 30 + height;
            assert_eq!(build.tree.node(tabs).rect.height, top + tallest + 10, "5 round a page");
            assert_eq!(build.tree.node(tabs).added.len(), 3, "two buttons and the page area");
        });
    }
}

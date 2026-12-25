//! The lobby's components as its scripts build them (`notes/neoee_host.md` 9): an arena of
//! nodes, each a component of a type with a name, the container it was declared in, the
//! children it shows (`Add:`), its rectangle in that container, and the properties the scripts
//! set; and the layout instructions each container runs, in order, when it is sized.
//!
//! **Layouts [sure: the parser `ParseLayoutInstruction_00773d00` and the instruction's `Execute`
//! at 00722210, which the export lacks and the binary holds].** `Layout: target, flags,
//! reference, dx, dy, dw, dh` with the flags `SameWidth` 1, `SameHeight` 2, `SameSize` 3,
//! `Above` 0x100, `Below` 0x200, `Right` 0x400, `Left` 0x800, `SameLeft` 0x1000, `SameRight`
//! 0x2000, `SameTop` 0x4000, `SameBottom` 0x8000, `GrowToRight` 0x10000, `GrowToLeft` 0x20000,
//! `GrowToTop` 0x40000, `GrowToBottom` 0x80000 ([`place`]). The reference's rectangle is its
//! own, or `0, 0, width, height` when it is the target's container. A container runs its
//! layouts in order whenever its size changes (`Container::SizeChanged` 006e13b0, 00721e30).

use std::collections::BTreeMap;

pub type Id = u32;

/// A rectangle in its container: left, top, width, height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }

    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
}

pub const SAME_WIDTH: u32 = 1;
pub const SAME_HEIGHT: u32 = 2;
pub const SAME_SIZE_FLAGS: u32 = SAME_WIDTH | SAME_HEIGHT;
pub const ABOVE: u32 = 0x100;
pub const BELOW: u32 = 0x200;
pub const RIGHT: u32 = 0x400;
pub const LEFT: u32 = 0x800;
pub const SAME_LEFT: u32 = 0x1000;
pub const SAME_RIGHT: u32 = 0x2000;
pub const SAME_TOP: u32 = 0x4000;
pub const SAME_BOTTOM: u32 = 0x8000;
pub const GROW_TO_RIGHT: u32 = 0x10000;
pub const GROW_TO_LEFT: u32 = 0x20000;
pub const GROW_TO_TOP: u32 = 0x40000;
pub const GROW_TO_BOTTOM: u32 = 0x80000;

/// A layout flag by its script word (`ParseLayoutInstruction_00773d00`'s table).
pub fn layout_flag(word: &str) -> Option<u32> {
    let flag = match word.to_ascii_lowercase().as_str() {
        "samewidth" => SAME_WIDTH,
        "sameheight" => SAME_HEIGHT,
        "samesize" => SAME_WIDTH | SAME_HEIGHT,
        "above" => ABOVE,
        "below" => BELOW,
        "right" => RIGHT,
        "left" => LEFT,
        "sameleft" => SAME_LEFT,
        "sameright" => SAME_RIGHT,
        "sametop" => SAME_TOP,
        "samebottom" => SAME_BOTTOM,
        "growtoright" => GROW_TO_RIGHT,
        "growtoleft" => GROW_TO_LEFT,
        "growtotop" => GROW_TO_TOP,
        "growtobottom" => GROW_TO_BOTTOM,
        _ => return None,
    };
    assert!(flag != 0, "a flag has a bit");
    assert!(flag <= GROW_TO_BOTTOM, "inside the table");
    Some(flag)
}

/// One layout a container runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layout {
    /// `Layout:`, `ChainLayout:` and `RepeatLayout:`.
    Child { target: Id, reference: Id, flags: u32, offsets: [i32; 4] },
    /// `SameSizeLayout:` and its width and height kin: the targets take the largest of them.
    SameSize { targets: Vec<Id>, width: bool, height: bool },
    /// `CenterLayout:` and its kin: the targets, as a group, centred on the reference.
    Center { reference: Id, targets: Vec<Id>, horizontal: bool, vertical: bool },
    /// `NoOverlapLayout: target, side, reference, dx, dy` [likely: keeps the target right of
    /// the reference's left side plus dx].
    NoOverlap { target: Id, reference: Id, dx: i32 },
    /// `ClearRightLayout: target, dx, others...`: the target's left goes `dx` right of the
    /// rightmost of the others, its top and size kept (the instruction's `Execute` at 007229e0,
    /// vtable 0083bf9c, which the export lacks; parsed by `FUN_007744d0`) [sure].
    ClearRight { target: Id, dx: i32, others: Vec<Id> },
    /// A splitter's quadrants, all the splitter's height: the split stands at its share of the
    /// width, kept the margins from either edge, with the middle piece centred on it, the left
    /// up to the middle and the right after it (`Splitter::SetSplitPos` 006f2dd0).
    Split {
        splitter: Id,
        left: Option<Id>,
        middle: Option<Id>,
        right: Option<Id>,
        percent: i32,
        margins: [i32; 2],
    },
    /// A root screen's own placing of its lower layout point, before its scripts' layouts
    /// (`RootScreen::SizeChanged` 007af9a0; [`Tree::place_lower_point`]).
    RootScreen { screen: Id },
    /// A list's header columns across its header: fixed widths, and the rest shared by those
    /// of width 0.
    Columns { header: Id, columns: Vec<(Id, i32)> },
}

/// A horizontal or vertical alignment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

/// A colour as the scripts give it: a value, or the colour scheme's entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Colour {
    Value(u32),
    Scheme(String),
}

/// What a component draws behind itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Background {
    #[default]
    None,
    Colour(Colour),
}

/// The properties scripts set on a component; each type reads those it has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Props {
    pub text: String,
    /// A font resource's name (`@BoldFont`), empty for the default.
    pub font: String,
    pub text_colour: Option<u32>,
    pub horizontal: Align,
    pub vertical: Align,
    pub wrap: bool,
    pub visible: bool,
    pub enabled: bool,
    pub background: Background,
    /// An image resource's path, for images and image buttons.
    pub image: String,
    pub tile: bool,
    /// An image scaled to fill the component (`Stretch:`, dreXmod's backgrounds).
    pub stretch: bool,
    /// `ComponentFlags: +Translucent`: what is behind shows through at half its brightness.
    pub translucent: bool,
    /// `Type:` of a button, picking its skin ("Option", "Menu"...).
    pub button_type: String,
    pub control_id: String,
    pub fit_text: Vec<String>,
    /// A combo box's or list's entries, and the chosen one.
    pub items: Vec<String>,
    pub selected: i32,
    pub checked: bool,
    pub solid: Option<Colour>,
    pub outline: Option<Colour>,
    pub up: bool,
    pub thickness: i32,
    /// `ListId:` of a server list, `GroupType:` of a chat or label.
    pub list_id: String,
    /// A list control's columns: header component and width.
    pub columns: Vec<(Id, i32)>,
    /// A tab control's tabs: button and page.
    pub tabs: Vec<(Id, Id)>,
    pub current_tab: usize,
    /// A splitter's quadrants: left, right and the middle piece, and the left share in percent.
    pub split: [Option<Id>; 3],
    pub split_percent: i32,
    /// The least room left of the split and right of it (`MinLeftRight`).
    pub split_margins: [i32; 2],
    /// A scroll container's area.
    pub scroll_area: Option<Id>,
    /// A dialog back's view-area pads: left, top, right, bottom.
    pub pads: [i32; 4],
    /// A list's rows, each its cells.
    pub rows: Vec<Vec<String>>,
    /// An image path for the first columns of a row, by row, as the user list's status icons
    /// (`UserListCtrl`'s `CodeImage: Captain`).
    pub row_icons: Vec<Option<String>>,
    /// The tallest of those icons, in pixels: a row is at least as high (`row_height`).
    pub row_icon_height: i32,
    /// A game list's rows beside their cells: their icons and what an open one shows.
    pub game_rows: Vec<super::game_rows::GameRow>,
    /// The size a script asked for with `SetDesiredSize`, `Size`, `Width` or `Height`.
    pub fixed: (Option<i32>, Option<i32>),
    /// `SizeAtLeast:` on the component.
    pub at_least: (i32, i32),
    /// A list control's header height.
    pub header_height: i32,
    /// A list header's columns grown after the rest column was sized, so its content is this
    /// much wider than the header: the horizontal scroll bar's overflow
    /// (`ScrollbarConditions: Conditional`).
    pub column_extra: i32,
    /// How far such a header, with its list, is scrolled right, in pixels.
    pub across: i32,
    /// The list column whose cells are centred: the players' (007b0c50).
    pub centred_column: Option<usize>,
    /// A multi-list area's columns without a header (`NumColumns:`, `ColumnWidth: n, width`,
    /// unset ones 0), and the one that takes the width the others leave
    /// (`DynamicSizeColumn:`).
    pub cell_widths: Vec<i32>,
    pub dynamic_column: Option<usize>,
    /// How far a list is scrolled down its rows, or a chat up from its newest line, in pixels
    /// (`won::scroll`, which holds it to the content).
    pub scroll: i32,
    /// A combo box's open list's greatest height (`ListBoxHeight:`), 0 for the default.
    pub list_height: i32,
    /// A combo box whose text is typed in, not only chosen: the game list's filters.
    pub editable: bool,
    /// The character an input box shows for each one typed (`PasswordChar: *`).
    pub password_char: Option<char>,
    /// A combo box without its frame or the black behind its text (`DrawFrame: false`, its
    /// input box's `Background: None`): the filters under a game list's headers.
    pub bare: bool,
    /// A combo box that shows its text alone while it is not enabled
    /// (`ShowButtonWhenDisabled: false`; `ComboBox` starts with it on, `+0x96`).
    pub hides_button: bool,
    /// A frame group's `ContainedComponent:`, the part it frames.
    pub contained: Option<Id>,
    /// A tab control's tab spacing: horizontal offset, overlap, bar overlap, vertical offset.
    pub tab_spacing: [i32; 4],
    /// The page area of a tab control, a list's header and rows, a combo box's input box.
    pub parts: [Option<Id>; 2],
}

/// A component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub kind: String,
    pub name: String,
    /// The container it was declared in (none for a root).
    pub parent: Option<Id>,
    /// Its declared children by name, and the names mapped into it (`MapComponent`).
    pub names: BTreeMap<String, Id>,
    /// The children shown, in drawing order (`Add:`).
    pub added: Vec<Id>,
    /// The container it was added to, which may differ from the one it was declared in.
    pub shown_in: Option<Id>,
    pub rect: Rect,
    pub props: Props,
    pub layouts: Vec<Layout>,
}

/// The arena of a screen's components.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    /// Containers whose size changed, to lay out again ([`Tree::settle`]).
    dirty: Vec<Id>,
    /// The cross-promotion banner's height the first time a root screen placed its bar.
    banner_height: Option<i32>,
    /// The root screen's lower bar is hidden (its `+0xb0`), and the lobby's banners are off
    /// (the options' `+0x56` clear): see [`Tree::place_lower_point`]. Both start false, as the
    /// original's do; what sets the first is not found **[gap: NeoEE's LAN screen hides the
    /// bar, `game/compare/ui-screens/original-lan-list.png`]**.
    pub lower_bar_hidden: bool,
    pub banners_hidden: bool,
}

/// The most components a screen may build.
pub const NODES_MAX: usize = 1 << 14;

impl Tree {
    /// Where a tab button is drawn against its stored place, and how far down the tab bar's
    /// clipped part reaches: `(dx, dy, clipped height)`, or none for a component that is not
    /// a tab of a tab control. The bar is `TabCtrl`'s `+0x8c` container, moved right by
    /// `TabHorzOffset` and down by `TabVertOffset` (`FUN_006f3fc0`, `FUN_006f3f00`) and
    /// `bar height − TabBarOverlap − TabVertOffset` high, so a tab not chosen is cut there; the
    /// chosen tab is in the full-height container beside it at the top and is not shifted
    /// or cut (`original-lan-*.png`: the chosen tab starts 4 higher and 2 further left, and
    /// reaches 5 lower, than the others) **[sure]**.
    pub fn tab_shift(&self, tabs: Id, button: Id) -> Option<(i32, i32, i32)> {
        let props = &self.node(tabs).props;
        let index = props.tabs.iter().position(|t| t.0 == button)?;
        let [horizontal, _, bar_overlap, vertical] = props.tab_spacing;
        let height = self.node(props.tabs[0].0).rect.height;
        let clipped = height - bar_overlap - vertical;
        assert!(clipped <= height, "the bar cuts, never grows");
        if index == props.current_tab {
            return Some((0, 0, height));
        }
        Some((horizontal, vertical, clipped))
    }

    /// A new component of `kind` named `name`, declared in `parent`.
    pub fn add(&mut self, kind: &str, name: &str, parent: Option<Id>) -> Result<Id, String> {
        if self.nodes.len() >= NODES_MAX {
            return Err("too many components".to_owned());
        }
        let id = Id::try_from(self.nodes.len()).expect("a bounded arena");
        let mut props = Props { visible: true, enabled: true, up: true, ..Props::default() };
        // A list has no row chosen until the person picks one.
        if matches!(kind.to_ascii_lowercase().as_str(), "listarea" | "multilistarea" | "textarea") {
            props.selected = -1;
        }
        // A tab control starts with the skin's spacing (`WONTabCtrlSkin TabCtrl` in
        // `_LobbySkin.cfg`: horizontal offset 2, overlap 0, bar overlap 1, vertical offset 2),
        // which its own script then changes.
        if kind.eq_ignore_ascii_case("wontabctrl") {
            props.tab_spacing = [2, 0, 1, 2];
        }
        // A `WONInputBox` is an `InputBox` in the lobby's skin (`CreateGameDialog.cfg`,
        // `LANNameDialog.cfg`): typed, focused and drawn as one.
        let kind = if kind.eq_ignore_ascii_case("woninputbox") { "InputBox" } else { kind };
        // An `InputBox` fills itself with the scheme's `Back` (006e30d0 makes its background at
        // `+0xc4`, whose constructor 00720de0 sets colour 0x8000000d, the thirteenth;
        // `InputBox::Paint` 006e4bc0 draws it) unless its script says `Background: None`, as the
        // room's do for the chat's.
        if kind.eq_ignore_ascii_case("inputbox") {
            props.background = Background::Colour(Colour::Scheme("back".to_owned()));
        }
        let node = Node {
            kind: kind.to_owned(),
            name: name.to_owned(),
            parent,
            names: BTreeMap::new(),
            added: Vec::new(),
            shown_in: None,
            rect: Rect::default(),
            props,
            layouts: Vec::new(),
        };
        self.nodes.push(node);
        if let Some(parent) = parent {
            self.nodes[parent as usize].names.insert(name.to_ascii_lowercase(), id);
        }
        assert_eq!(self.nodes.len(), id as usize + 1, "appended");
        Ok(id)
    }

    pub fn node(&self, id: Id) -> &Node {
        &self.nodes[id as usize]
    }

    pub fn node_mut(&mut self, id: Id) -> &mut Node {
        &mut self.nodes[id as usize]
    }

    /// A child of `container` by name, or a name mapped into it.
    pub fn child(&self, container: Id, name: &str) -> Option<Id> {
        self.node(container).names.get(&name.to_ascii_lowercase()).copied()
    }

    /// A component by a dotted path from `from`: `this`, `parent` and child names.
    pub fn find(&self, from: Id, path: &str) -> Option<Id> {
        let mut at = from;
        for (step, part) in path.split('.').map(str::trim).enumerate() {
            if step > 64 {
                return None;
            }
            at = match part.to_ascii_lowercase().as_str() {
                "this" => at,
                "parent" => self.node(at).parent?,
                _ => self.child(at, part)?,
            };
        }
        Some(at)
    }

    /// A component's named measure, as expressions read them: its rectangle's sides and size,
    /// and a dialog back's pads.
    pub fn measure(&self, id: Id, name: &str) -> Option<i32> {
        let node = self.node(id);
        let rect = node.rect;
        let pads = node.props.pads;
        let value = match name.to_ascii_lowercase().as_str() {
            "width" => rect.width,
            "height" => rect.height,
            "left" => rect.x,
            "top" => rect.y,
            "right" => rect.right(),
            "bottom" => rect.bottom(),
            "leftpad" => pads[0],
            "toppad" => pads[1],
            "rightpad" => pads[2],
            "bottompad" => pads[3],
            "horzpad" => pads[0] + pads[2],
            "vertpad" => pads[1] + pads[3],
            "numcolumns" => i32::try_from(node.props.columns.len()).ok()?,
            _ => return None,
        };
        Some(value)
    }

    /// The container a component sits in: the one it was added to, else its declarer.
    pub fn holder(&self, id: Id) -> Option<Id> {
        let node = self.node(id);
        node.shown_in.or(node.parent)
    }

    /// The rectangle a layout of `target` reads for `reference`: its own, or the inside of the
    /// target's container when it is that container (00722210).
    fn reference_rect(&self, target: Id, reference: Id) -> Rect {
        if Some(reference) == self.holder(target) {
            let rect = self.node(reference).rect;
            return Rect { x: 0, y: 0, width: rect.width, height: rect.height };
        }
        self.node(reference).rect
    }

    /// Runs one layout.
    pub fn run(&mut self, layout: &Layout) {
        match *layout {
            Layout::Child { target, reference, flags, offsets } => {
                let r = self.reference_rect(target, reference);
                let rect = place(self.node(target).rect, r, flags, offsets);
                self.resize(target, rect);
            }
            Layout::SameSize { ref targets, width, height } => {
                let wide = targets.iter().map(|&i| self.node(i).rect.width).max().unwrap_or(0);
                let tall = targets.iter().map(|&i| self.node(i).rect.height).max().unwrap_or(0);
                for &id in targets {
                    let mut rect = self.node(id).rect;
                    rect.width = if width { wide } else { rect.width };
                    rect.height = if height { tall } else { rect.height };
                    self.resize(id, rect);
                }
            }
            Layout::Center { reference, ref targets, horizontal, vertical } => {
                let targets = targets.clone();
                self.center(reference, &targets, (horizontal, vertical));
            }
            Layout::Split { splitter, left, middle, right, percent, margins } => {
                self.split(splitter, [left, middle, right], (percent, margins));
            }
            Layout::RootScreen { screen } => self.place_lower_point(screen),
            Layout::Columns { header, ref columns } => {
                let columns = columns.clone();
                self.columns(header, &columns);
            }
            Layout::ClearRight { target, dx, ref others } => {
                // The rightmost edge starts at 0, so others left of the origin count as 0.
                let right = others.iter().map(|&o| self.node(o).rect.right()).fold(0, i32::max);
                let rect = Rect { x: dx + right, ..self.node(target).rect };
                self.resize(target, rect);
                assert!(self.node(target).rect.x == dx + right, "cleared");
            }
            Layout::NoOverlap { target, reference, dx } => {
                let r = self.reference_rect(target, reference);
                let mut rect = self.node(target).rect;
                rect.x = rect.x.max(r.x + dx);
                self.resize(target, rect);
            }
        }
    }

    /// A root screen (the LAN, Internet and login screens) places `LowerLayoutPoint`, which
    /// its tab control grows down to, at the top of the lower bar (`RootScreen::SizeChanged`
    /// 007af9a0, which then runs `Container::SizeChanged` 006e13b0):
    ///
    /// - With the bar hidden (the screen's `+0xb0`, cleared by its constructor) the divider,
    ///   the Sierra logo, the banner, its frame and the back button are hidden and the point
    ///   goes to the bottom.
    /// - Otherwise the divider, the logo and the back button show. With banners shown (the
    ///   options' `+0x56`, read at 007495d0; `CommonOptions.cfg` checks `CrossPromotionCheck`)
    ///   the banner and its frame show, the banner keeps the height it had the first time (a
    ///   static, 00944aa0), and the bar below the divider is that height and twice the frame's
    ///   thickness; without, they hide and the bar is the logo's or the back button's height,
    ///   whichever is taller, which the banner takes.
    /// - The point's top is the divider and the bar above the bottom, less half of the
    ///   divider's height less two.
    pub fn place_lower_point(&mut self, screen: Id) {
        let part = |tree: &Tree, name: &str| tree.child(screen, name);
        let Some(point) = part(self, "LowerLayoutPoint") else { return };
        let parts = ["LowerDivider", "SierraLogo", "LowerBanner", "LowerBannerFrame", "BackButton"];
        let [Some(divider), Some(logo), Some(banner), Some(frame), Some(back)] =
            parts.map(|name| part(self, name))
        else {
            return;
        };
        let height = self.node(screen).rect.height;
        if self.lower_bar_hidden {
            for id in [divider, logo, banner, frame, back] {
                self.node_mut(id).props.visible = false;
            }
            self.node_mut(point).rect.y = height;
            assert_eq!(self.node(point).rect.y, height, "at the bottom");
            return;
        }
        let banner_height = *self.banner_height.get_or_insert(self.node(banner).rect.height);
        for id in [divider, logo, back] {
            self.node_mut(id).props.visible = true;
        }
        for id in [banner, frame] {
            self.node_mut(id).props.visible = !self.banners_hidden;
        }
        let bar = if self.banners_hidden {
            self.node(logo).rect.height.max(self.node(back).rect.height)
        } else {
            banner_height + 2 * self.node(frame).props.thickness
        };
        let shown = if self.banners_hidden { bar } else { banner_height };
        let banner_rect = Rect { height: shown, ..self.node(banner).rect };
        self.resize(banner, banner_rect);
        let divider_height = self.node(divider).rect.height;
        // `cdq; sub; sar`: a signed halving that rounds toward zero, as Rust's `/` does.
        let y = height - (divider_height - 2) / 2 - (divider_height + bar);
        self.node_mut(point).rect.y = y;
        assert_eq!(self.node(point).rect.y, y, "placed");
        assert!(bar >= 0, "a bar of some height");
    }

    /// Centres the targets, as one group, on the reference.
    fn center(&mut self, reference: Id, targets: &[Id], axes: (bool, bool)) {
        let r = targets.first().map_or_else(Rect::default, |&t| self.reference_rect(t, reference));
        let left = targets.iter().map(|&i| self.node(i).rect.x).min().unwrap_or(0);
        let top = targets.iter().map(|&i| self.node(i).rect.y).min().unwrap_or(0);
        let right = targets.iter().map(|&i| self.node(i).rect.right()).max().unwrap_or(0);
        let bottom = targets.iter().map(|&i| self.node(i).rect.bottom()).max().unwrap_or(0);
        let dx = r.x + (r.width - (right - left)) / 2 - left;
        let dy = r.y + (r.height - (bottom - top)) / 2 - top;
        for &id in targets {
            let mut rect = self.node(id).rect;
            rect.x += if axes.0 { dx } else { 0 };
            rect.y += if axes.1 { dy } else { 0 };
            self.resize(id, rect);
        }
    }

    /// The split stands at the share of the width, cut to a whole pixel, and inside the margins
    /// (`Splitter::SizeChanged` 006f2f20, `SetSplitPos` 006f2dd0); the middle piece takes half
    /// its width either side of it (0xf4 and 0xf8), the left quadrant all before and the right
    /// all after (006f2c10).
    fn split(
        &mut self,
        splitter: Id,
        [left, middle, right]: [Option<Id>; 3],
        (percent, margins): (i32, [i32; 2]),
    ) {
        let size = self.node(splitter).rect;
        let half = middle.map_or(0, |m| self.node(m).rect.width) / 2;
        let at = size.width * percent.clamp(0, 100) / 100;
        let at = at.max(margins[0]).min(size.width - margins[1]);
        let (before, after) = (at - half, at + half);
        let parts = [(left, 0, before), (middle, before, after), (right, after, size.width)];
        for (part, from, to) in parts {
            if let Some(part) = part {
                self.resize(part, Rect { x: from, y: 0, width: to - from, height: size.height });
            }
        }
        assert!(before <= after, "the middle piece in its place");
        assert!(half >= 0, "a middle piece's width");
    }

    fn columns(&mut self, header: Id, columns: &[(Id, i32)]) {
        let size = self.node(header).rect;
        let fixed: i32 = columns.iter().map(|c| c.1).sum();
        let shared = i32::try_from(columns.iter().filter(|c| c.1 == 0).count()).unwrap_or(1);
        let extra = self.node(header).props.column_extra;
        let rest = (size.width - fixed + extra).max(0) / shared.max(1);
        // Scrolled right, the columns stand further left, and the rows follow their columns.
        let mut x = -self.node(header).props.across;
        for &(column, width) in columns {
            let width = if width == 0 { rest } else { width };
            self.resize(column, Rect { x, y: 0, width, height: size.height });
            x += width;
        }
        assert!(extra > 0 || self.node(header).props.across == 0, "scrolled only past the edge");
    }

    /// Gives a component a rectangle; a container whose size changed is laid out again
    /// (`Container::SizeChanged`) when the tree settles.
    pub fn resize(&mut self, id: Id, rect: Rect) {
        let rect = Rect { width: rect.width.max(0), height: rect.height.max(0), ..rect };
        let before = self.node(id).rect;
        self.node_mut(id).rect = rect;
        let changed = (before.width, before.height) != (rect.width, rect.height);
        if changed && !self.node(id).layouts.is_empty() {
            self.dirty.push(id);
        }
        assert!(self.node(id).rect.width >= 0, "no negative width");
    }

    /// Runs a container's layouts in order.
    pub fn relayout(&mut self, id: Id) {
        let layouts = core::mem::take(&mut self.node_mut(id).layouts);
        for layout in &layouts {
            self.run(layout);
        }
        self.node_mut(id).layouts = layouts;
    }

    /// Lays out again every container whose size changed, and those their layouts resize in
    /// turn, until none is left.
    pub fn settle(&mut self) {
        let bound = self.nodes.len() * 16 + 16;
        for _ in 0..bound {
            let Some(id) = self.dirty.pop() else { return };
            self.relayout(id);
        }
        // Layouts that keep resizing each other stop here, as they are.
        self.dirty.clear();
        assert!(self.dirty.is_empty(), "nothing left to lay out");
    }
}

/// A rectangle placed by a child layout's flags against a reference, as the instruction's
/// `Execute` (00722210) does: each flag in turn from the lowest bit, against the values the
/// earlier ones left, each adding its own offset; then the position and the size are set,
/// sizes clamped to zero (`Component::SetSize` 006dfc90).
pub fn place(rect: Rect, r: Rect, flags: u32, [dx, dy, dw, dh]: [i32; 4]) -> Rect {
    let Rect { mut x, mut y, mut width, mut height } = rect;
    let mut bit = 1u32;
    while bit < 0x10_0000 {
        match flags & bit {
            SAME_WIDTH => width = dw + r.width,
            SAME_HEIGHT => height = dh + r.height,
            ABOVE => y = dy - height + r.y,
            BELOW => y = dy + r.bottom(),
            RIGHT => x = dx + r.right(),
            LEFT => x = dx - width + r.x,
            SAME_LEFT => x = dx + r.x,
            SAME_RIGHT => x = dx - width + r.right(),
            SAME_TOP => y = dy + r.y,
            SAME_BOTTOM => y = dy - height + r.bottom(),
            GROW_TO_RIGHT => width = dw - x + r.right(),
            GROW_TO_LEFT => width = dw - x + r.x,
            GROW_TO_TOP => height = dh - y + r.y,
            GROW_TO_BOTTOM => height = dh - y + r.bottom(),
            _ => {}
        }
        bit <<= 1;
    }
    assert!(bit == 0x10_0000, "every flag looked at");
    let placed = Rect { x, y, width: width.max(0), height: height.max(0) };
    assert!(placed.width >= 0 && placed.height >= 0, "sizes clamped");
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_place_as_the_scripts_expect() {
        // `Layout: TabCtrl, SameLeft GrowToRight, this, 4, 0, -4` leaves four pixels on each
        // side; `GrowToTop` stops at the reference's top; `Left` sits against its left side.
        let parent = Rect { x: 0, y: 0, width: 800, height: 600 };
        let tab = place(Rect::default(), parent, SAME_LEFT | GROW_TO_RIGHT, [4, 0, -4, 0]);
        assert_eq!((tab.x, tab.width), (4, 792));
        let button = Rect { x: 600, y: 540, width: 140, height: 40 };
        let list = Rect { x: 0, y: 10, width: 10, height: 0 };
        let list = place(list, button, GROW_TO_TOP, [0, 0, 0, -5]);
        assert_eq!(list.bottom(), 535);
        let host =
            place(Rect { width: 140, height: 40, ..Rect::default() }, button, LEFT, [-20, 0, 0, 0]);
        assert_eq!(host.right(), 580);
    }

    #[test]
    fn running_layouts_again_changes_nothing() {
        // Each flag adds its own offset to the reference's edge, so a second run keeps the
        // rectangles: `Layout: Sep, Below SameLeft, TitleLabel, -5, 0, 10` (no width flag).
        let title = Rect { x: 20, y: 10, width: 100, height: 16 };
        let once = place(Rect::default(), title, BELOW | SAME_LEFT, [-5, 0, 10, 0]);
        let twice = place(once, title, BELOW | SAME_LEFT, [-5, 0, 10, 0]);
        assert_eq!(once, twice);
        assert_eq!((once.x, once.y, once.width), (15, 26, 0));
    }

    #[test]
    fn a_root_screen_puts_its_lower_point_atop_the_bar() {
        // 007af9a0 at 800 by 600 with a 10-pixel divider, a 50-pixel banner and a frame one
        // pixel thick: 600 - (10 - 2) / 2 - (10 + 50 + 2) = 534. The banner keeps the height
        // it had the first time, even when something resized it since.
        let mut tree = Tree::default();
        let screen = tree.add("LanScreen", "LanScreen", None).unwrap();
        let point = tree.add("LayoutPoint", "LowerLayoutPoint", Some(screen)).unwrap();
        let divider = tree.add("MSSeperator", "LowerDivider", Some(screen)).unwrap();
        let banner = tree.add("CrossPromotionButton", "LowerBanner", Some(screen)).unwrap();
        let frame = tree.add("RectangleComponent3D", "LowerBannerFrame", Some(screen)).unwrap();
        let logo = tree.add("ImageComponent", "SierraLogo", Some(screen)).unwrap();
        let back = tree.add("WONButton", "BackButton", Some(screen)).unwrap();
        tree.node_mut(logo).rect.height = 30;
        tree.node_mut(back).rect.height = 40;
        tree.node_mut(divider).rect.height = 10;
        tree.node_mut(banner).rect = Rect { x: 0, y: 0, width: 400, height: 50 };
        tree.node_mut(frame).props.thickness = 1;
        tree.node_mut(screen).rect = Rect { x: 0, y: 0, width: 800, height: 600 };
        tree.run(&Layout::RootScreen { screen });
        assert_eq!(tree.node(point).rect, Rect { x: 0, y: 534, width: 0, height: 0 });
        tree.node_mut(banner).rect.height = 90;
        tree.node_mut(screen).rect.height = 700;
        tree.run(&Layout::RootScreen { screen });
        assert_eq!(tree.node(banner).rect.height, 50);
        assert_eq!(tree.node(point).rect.y, 634);
        // Banners off: the bar is the taller of the logo (30) and the back button (40), and
        // the banner takes it: 700 - 4 - (10 + 40) = 646. Hidden: the point at the bottom.
        tree.banners_hidden = true;
        tree.run(&Layout::RootScreen { screen });
        assert_eq!(tree.node(point).rect.y, 646);
        assert_eq!(tree.node(banner).rect.height, 40);
        assert!(!tree.node(frame).props.visible);
        tree.lower_bar_hidden = true;
        tree.run(&Layout::RootScreen { screen });
        assert_eq!(tree.node(point).rect.y, 700);
        assert!(!tree.node(divider).props.visible && !tree.node(back).props.visible);
    }

    #[test]
    fn paths_and_measures_resolve() {
        // `parent.X.width` from a child, and a dialog back's pads summed.
        let mut tree = Tree::default();
        let root = tree.add("Container", "Root", None).unwrap();
        let back = tree.add("WONDialogBack", "Back", Some(root)).unwrap();
        let child = tree.add("Label", "Title", Some(root)).unwrap();
        tree.node_mut(back).props.pads = [20, 5, 20, 5];
        tree.node_mut(back).rect.width = 300;
        assert_eq!(tree.find(child, "parent.back"), Some(back));
        assert_eq!(tree.measure(back, "HorzPad"), Some(40));
        assert_eq!(tree.measure(back, "Width"), Some(300));
        assert_eq!(tree.find(child, "parent.missing"), None);
    }
}

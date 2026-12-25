//! Drawing the lobby's controls (`notes/neoee_host.md` 9): labels, skinned buttons and
//! check
//! boxes, combo and input boxes, tab frames, rectangles and Windows 3D frames, colour buttons
//! and list rows. The controls are WON's (`WONButton`, `WONComboBox`, `MS3DFrame`...) and out
//! of the port's scope; the colour button is Empire Earth's (`EELobbyColorButton`).

use super::draw::{Canvas, Painter, intersect};
use super::skin::{Piece, State};
use super::tree::{Align, Id, Rect};

/// The colour chooser's swatches: 4 by 4 of 20 pixels, 28 apart, from 8 pixels in
/// (`EELobbyColorChooser::Paint` 006772c3), and its outline colour.
pub const SWATCH: i32 = 20;
pub const SWATCH_STEP: i32 = 28;
pub const SWATCH_MARGIN: i32 = 8;
pub const SWATCH_OUTLINE: u32 = 0x88_8888;
/// The lobby's standard colours by number, as `ColorSchemeConfig` (007738xx) numbers the
/// names a `ColorScheme` block sets: what `0x80000000 | n` and a standard colour index name.
pub const STANDARD_COLOURS: [&str; 17] = [
    "3ddarkshadow",
    "3dface",
    "3dhilight",
    "3dshadow",
    "scrollbar",
    "buttontext",
    "graytext",
    "hilight",
    "hilighttext",
    "tooltipback",
    "tooltiptext",
    "menuback",
    "menutext",
    "back",
    "text",
    "link",
    "linkdown",
];

/// The chooser's side: the margin, four swatches and three gaps, and the margin.
pub const CHOOSER_SIDE: i32 = SWATCH_MARGIN * 2 + SWATCH_STEP * 3 + SWATCH;
const _: () = assert!(CHOOSER_SIDE == 120, "8 + 3 · 28 + 20 + 8");

/// The first character of a chat line that holds the lobby's colour markup.
pub const MARKUP: char = '\u{1}';

/// The chat colours `<c1>` to `<c9>` (`_LobbySkin.cfg`'s `ChatColors`: default, user, whisper,
/// emote, warning, error, help, group, message).
const CHAT_COLOURS: [u32; 9] = [
    0xff_ffff, 0xe9_a3e9, 0x90_ff90, 0x90_ffff, 0xff_ff90, 0xff_9090, 0xb0_b0b0, 0xb0_b0ff,
    0xaa_aaff,
];

/// Splits a marked line into runs of text and the colour each has.
pub(super) fn colour_runs(text: &str, first: u32) -> Vec<(String, u32)> {
    let mut runs = Vec::new();
    let (mut colour, mut run) = (first, String::new());
    let mut rest = text;
    while !rest.is_empty() {
        // The mark inside a line keeps what a person typed from reading as a colour.
        if let Some(after) = rest.strip_prefix(MARKUP) {
            rest = after;
            continue;
        }
        let tag = rest
            .strip_prefix("<c")
            .and_then(|r| r.as_bytes().first().zip(r.as_bytes().get(1)))
            .filter(|&(digit, close)| (b'1'..=b'9').contains(digit) && *close == b'>');
        if let Some((digit, _)) = tag {
            if !run.is_empty() {
                runs.push((std::mem::take(&mut run), colour));
            }
            colour = CHAT_COLOURS[usize::from(digit - b'1')];
            rest = &rest[4..];
        } else {
            let mut chars = rest.chars();
            run.extend(chars.next());
            rest = chars.as_str();
        }
    }
    if !run.is_empty() {
        runs.push((run, colour));
    }
    assert!(runs.iter().all(|r| !r.0.is_empty()), "no empty runs");
    let kept: usize = runs.iter().map(|r| r.0.len()).sum();
    assert!(kept <= text.len(), "only the marks dropped");
    runs
}

/// A list's own cell columns (`ColumnWidth:`), as left and width from the list's left: each
/// its width, the dynamic column what the others leave of `width` (`MultiListArea`'s
/// `DynamicSizeColumn:`) [likely: from the names; NeoEE's user list puts the names 86 plus
/// the cells' 3 in, the theme's two columns of 43, `original-lan-room-host.png`].
pub fn cell_columns(widths: &[i32], dynamic: Option<usize>, width: i32) -> Vec<(i32, i32)> {
    let fixed: i32 =
        widths.iter().enumerate().filter(|&(i, _)| Some(i) != dynamic).map(|c| c.1).sum();
    let mut x = 0;
    let mut columns = Vec::with_capacity(widths.len());
    for (index, &own) in widths.iter().enumerate() {
        let cell = if Some(index) == dynamic { (width - fixed).max(0) } else { own };
        columns.push((x, cell));
        x += cell;
    }
    assert_eq!(columns.len(), widths.len(), "one per column");
    columns
}

/// The columns a list's rows follow: those its list control's header shows, else one.
pub(super) fn list_columns(tree: &super::tree::Tree, id: Id) -> Vec<(i32, i32)> {
    let Some(list) = tree.holder(id) else { return Vec::new() };
    let Some(header) = tree.node(list).props.parts[0] else { return Vec::new() };
    let columns: Vec<(i32, i32)> = tree
        .node(header)
        .added
        .iter()
        .filter(|&&c| tree.node(c).props.visible)
        .map(|&c| (tree.node(c).rect.x, tree.node(c).rect.width))
        .collect();
    assert!(columns.len() <= tree.node(header).added.len(), "a column each");
    assert!(columns.windows(2).all(|w| w[0].0 <= w[1].0), "left to right");
    columns
}

impl Painter<'_, '_> {
    fn state_of(&self, id: Id) -> State {
        let node = self.build.tree.node(id);
        let own = self.states.get(&id).copied().unwrap_or(State::Normal);
        if !node.props.enabled {
            return if node.props.checked { State::CheckedDisabled } else { State::Disabled };
        }
        match (node.props.checked, own) {
            (true, State::Pressed) => State::CheckedPressed,
            (true, State::Over) => State::CheckedOver,
            (true, _) => State::CheckedNormal,
            (false, state) => state,
        }
    }

    pub(super) fn label(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let node = self.build.tree.node(id);
        let props = &node.props;
        if props.text.is_empty() {
            return;
        }
        let font = self.build.font(id, &props.font);
        let colour =
            props.text_colour.map_or_else(|| self.scheme_colour("text"), |c| self.resolve(c));
        if !props.wrap {
            self.text(
                canvas,
                &font,
                &props.text,
                colour,
                (rect, clip),
                (props.horizontal, props.vertical),
            );
            return;
        }
        let line_height = self.art_height(&font);
        let lines = self.wrap(&font, &props.text, rect.width);
        let total = line_height * i32::try_from(lines.len()).unwrap_or(0);
        let mut y = match props.vertical {
            Align::Start => rect.y,
            Align::Center => rect.y + (rect.height - total) / 2,
            Align::End => rect.bottom() - total,
        };
        for line in lines {
            let row = Rect { y, height: line_height, ..rect };
            self.text(canvas, &font, &line, colour, (row, clip), (props.horizontal, Align::Start));
            y += line_height;
        }
    }

    fn art_height(&self, font: &super::build::FontSpec) -> i32 {
        self.build.measure_height(font)
    }

    /// Words laid into lines no wider than `width`.
    pub(super) fn wrap(
        &self,
        font: &super::build::FontSpec,
        text: &str,
        width: i32,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split(' ') {
            let candidate =
                if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if !line.is_empty() && self.build.measure_width(font, &candidate) > width {
                lines.push(std::mem::take(&mut line));
                line = word.to_owned();
            } else {
                line = candidate;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        assert!(lines.iter().all(|l| !l.is_empty()), "no empty lines");
        assert!(lines.len() <= text.split(' ').count(), "a word a line at least");
        lines
    }

    pub(super) fn button(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let node = self.build.tree.node(id);
        let role = self.build.button_role(id);
        let skin = self.build.skins.for_role(&role);
        let state = self.state_of(id);
        let mut colour = self.scheme_colour("buttontext");
        if skin.is_some_and(|s| s.translucent) {
            canvas.halve(rect, clip);
        }
        if let Some((piece, text_colour)) = skin.and_then(|s| s.state(state)) {
            self.piece(canvas, piece, rect, clip);
            colour = text_colour.unwrap_or(colour);
        }
        let colour = node.props.text_colour.map_or(colour, |c| self.resolve(c));
        let font_name = if node.props.font.is_empty() {
            skin.map(|s| s.font.clone()).unwrap_or_default()
        } else {
            node.props.font.clone()
        };
        let font = self.build.font(id, &font_name);
        let text = node.props.text.clone();
        if node.props.wrap && self.build.measure_width(&font, &text) > rect.width {
            let lines = self.wrap(&font, &text, rect.width - 8);
            let height = self.build.measure_height(&font);
            let total = height * i32::try_from(lines.len()).unwrap_or(1);
            let mut y = rect.y + (rect.height - total) / 2;
            for line in lines {
                let row = Rect { y, height, ..rect };
                self.text(canvas, &font, &line, colour, (row, clip), (Align::Center, Align::Start));
                y += height;
            }
            return;
        }
        // A header's text starts at its left padding (00703ff0 with `+0xfd` of 0).
        if let Some(skin) = skin.filter(|s| s.left_aligned) {
            let left = skin.text_padding[0];
            let place = Rect { x: rect.x + left, width: rect.width - left, ..rect };
            self.text(canvas, &font, &text, colour, (place, clip), (Align::Start, Align::Center));
            return;
        }
        self.text(canvas, &font, &text, colour, (rect, clip), (Align::Center, Align::Center));
    }

    pub(super) fn checkbox(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let node = self.build.tree.node(id);
        let radio = node.kind.eq_ignore_ascii_case("wonradiobutton");
        let skin = self.build.skins.for_role(if radio { "radiobutton" } else { "checkbox" });
        let state = self.state_of(id);
        let mut offset = 0;
        let mut colour = self.scheme_colour("text");
        if let Some(skin) = skin {
            if let Some((piece, text_colour)) = skin.state(state) {
                let (width, height) = (piece.region[2], piece.region[3]);
                let place =
                    Rect { x: rect.x, y: rect.y + (rect.height - height) / 2, width, height };
                self.piece(canvas, piece, place, clip);
                colour = text_colour.unwrap_or(colour);
            }
            offset = skin.text_padding[0];
        }
        let font = self.build.font(id, &node.props.font);
        let place = Rect { x: rect.x + offset, width: rect.width - offset, ..rect };
        let colour = node.props.text_colour.map_or(colour, |c| self.resolve(c));
        self.text(
            canvas,
            &font,
            &node.props.text,
            colour,
            (place, clip),
            (Align::Start, Align::Center),
        );
    }

    /// An input box: a sunken frame and its text. A combo box is its input box, black behind
    /// the text, and its button beside it, as wide as the skin makes it and as high as the box
    /// (`WONComboBox::SizeChanged` 00704d20, NeoEE's skin setting `ButtonInFrame: false`); a
    /// combo box that is not enabled can hide its button (`ComboBox::Enable` 006df900), and
    /// its input box then takes the whole width, its text as bright as before.
    pub(super) fn input(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect, combo: bool) {
        let node = self.build.tree.node(id);
        let enabled = node.props.enabled;
        let shown = combo && (enabled || !node.props.hides_button);
        let beside = if shown { self.build.combo_button_width().min(rect.width) } else { 0 };
        let field = Rect { width: rect.width - beside, ..rect };
        if !node.props.bare {
            if combo {
                canvas_fill(canvas, field, clip, self.scheme_colour("back"));
            }
            self.frame3d(canvas, field, clip, true);
        }
        if shown {
            let button = Rect { x: field.right(), width: beside, ..rect };
            let skin = self.build.skins.for_role("combobutton");
            let state = if enabled { State::Normal } else { State::Disabled };
            if let Some((piece, _)) = skin.and_then(|s| s.state(state)) {
                self.piece(canvas, piece, button, clip);
            }
        }
        // The input box's frame is 2 wide and its text starts 2 further in
        // (00704d8c: the left border, none without a frame, and 2).
        let inset = if node.props.bare {
            2
        } else if combo {
            4
        } else {
            3
        };
        let text_rect = Rect { x: field.x + inset, width: field.width - inset - 2, ..field };
        let text = if combo && !node.props.editable {
            usize::try_from(node.props.selected)
                .ok()
                .and_then(|i| node.props.items.get(i))
                .cloned()
                .unwrap_or_else(|| node.props.text.clone())
        } else {
            shown_text(&node.props)
        };
        let font = self.build.font(id, &node.props.font);
        let colour =
            node.props.text_colour.map_or_else(|| self.scheme_colour("text"), |c| self.resolve(c));
        self.text(canvas, &font, &text, colour, (text_rect, clip), (Align::Start, Align::Center));
    }

    /// The caret of the focused input box `id` at `rect`: a line the font's height at the end of
    /// its text (`InputBox::Paint` 006e4bc0: from the text's width up to the cursor, 0 to the
    /// font's height), so a person sees that the box has the keys **[port: always lit, where the
    /// original's blinks (`+0x90`, 006e3900), and held at the box's right edge where the
    /// original scrolls the text (006e3b20)]**.
    pub fn caret(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let node = self.build.tree.node(id);
        if !node.props.visible || !node.props.enabled {
            return;
        }
        let font = self.build.font(id, &node.props.font);
        let inset = if node.props.bare { 2 } else { 3 };
        let end = rect.x + inset + self.build.measure_width(&font, &shown_text(&node.props));
        let button = if node.props.editable { self.build.combo_button_width() } else { 0 };
        let x = end.min(rect.right() - button - 4).max(rect.x);
        let height = self.build.measure_height(&font).min(rect.height).max(1);
        let line = Rect { x, y: rect.y + (rect.height - height) / 2, width: 1, height };
        assert!(line.width == 1 && line.height > 0, "a line");
        assert!(x >= rect.x, "inside its box");
        canvas_fill(canvas, line, clip, self.scheme_colour("text"));
    }

    /// The tab control's frame around its page area.
    pub(super) fn tab_frame(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let tree = &self.build.tree;
        let Some(area) = tree.node(id).props.parts[0] else { return };
        assert_ne!(area, id, "the pages' area is a part of the control");
        let inner = tree.node(area).rect;
        let place = Rect { x: rect.x + inner.x, y: rect.y + inner.y, ..inner };
        if let Some(piece) = &self.build.skins.tab_frame {
            self.piece(canvas, piece, place, clip);
        }
    }

    pub(super) fn rectangle(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let node = self.build.tree.node(id);
        let props = &node.props;
        if let Some(solid) = &props.solid {
            let colour = self.colour_of(solid);
            canvas_fill(canvas, rect, clip, colour);
        }
        if let Some(outline) = &props.outline {
            let colour = self.colour_of(outline);
            outline_rect(canvas, rect, clip, colour);
        }
        if node.kind.eq_ignore_ascii_case("rectanglecomponent3d") {
            let (light, dark) = (self.scheme_colour("3dhilight"), self.scheme_colour("3dshadow"));
            let (top_left, bottom_right) = if props.up { (light, dark) } else { (dark, light) };
            edges(canvas, rect, clip, top_left, bottom_right);
        }
    }

    /// The two-line sunken frame round a scroll container's list or text, as NeoEE draws it
    /// (`original-lan-room-host.png`: dark and shadow on the top and left, the scheme's
    /// highlight and a darker line on the bottom and right) **[likely: the colours are read
    /// from the screenshot's pixels, the container that draws it from the layout]**.
    pub(super) fn sunken_frame(&self, canvas: &mut Canvas, rect: Rect, clip: Rect) {
        if rect.width < 4 || rect.height < 4 {
            return;
        }
        let inner =
            Rect { x: rect.x + 1, y: rect.y + 1, width: rect.width - 2, height: rect.height - 2 };
        edges(
            canvas,
            rect,
            clip,
            self.scheme_colour("3ddarkshadow"),
            self.scheme_colour("3dhilight"),
        );
        edges(canvas, inner, clip, self.scheme_colour("3dshadow"), 0x4f_474b);
    }

    /// A list control's horizontal scroll bar, shown when its content is wider than its header
    /// (`ScrollbarConditions: Conditional`), under the rows and inside the frame: the skin's
    /// left and right arrows (`Scrollbar.png`'s pieces 1 and 5, 20 square), the gutter between
    /// them (piece 29, edges 1 wide) and the thumb (piece 23, borders 9, 9, 10, 10) as long
    /// as the view is of the content (`HorzGutter`, `HorzThumb`, `LeftArrow`, `RightArrow` in
    /// `_LobbySkin.cfg`; `original-lan-list.png`: arrows at 11 and 3807, the thumb 3663 of a
    /// track of 3776; `won::scroll::across_bar`) **[sure for the pieces, likely for the thumb's
    /// length]**.
    pub(super) fn horizontal_bar(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let Some(bar) = super::scroll::across_bar(&self.build.tree, id, rect) else { return };
        let turned = super::scroll::turned;
        let (track, side) = (turned(bar.track()), super::scroll::SIDE);
        let whole = turned(bar.rect);
        let parts = [
            ("scrollbar29", Some([1, 0, 1, 0]), track),
            ("scrollbar1", None, Rect { width: side, ..whole }),
            ("scrollbar5", None, Rect { x: track.right(), width: side, ..whole }),
            ("scrollbar23", Some([9, 9, 10, 10]), turned(bar.thumb())),
        ];
        for (name, borders, place) in parts {
            if let Some(piece) = self.build.skins.exports.get(name).cloned() {
                self.piece(canvas, &Piece { borders, ..piece }, place, clip);
            }
        }
        assert!(track.width > 0, "a track");
        assert!(track.height == whole.height, "as high as its arrows");
    }

    /// A vertical scroll bar (`won::scroll`): the skin's up and down arrows (`Scrollbar.png`'s
    /// pieces 9 and 13), the gutter (33) and the thumb (26), `UpArrow`, `DownArrow`,
    /// `VertGutter` and `VertThumb` in `_LobbySkin.cfg`.
    pub(super) fn vertical_bar(&self, canvas: &mut Canvas, bar: &super::scroll::Bar, clip: Rect) {
        let (track, side) = (bar.track(), super::scroll::SIDE);
        let parts = [
            ("scrollbar33", Some([1, 0, 1, 0]), track),
            ("scrollbar9", None, Rect { height: side, ..bar.rect }),
            ("scrollbar13", None, Rect { y: track.bottom(), height: side, ..bar.rect }),
            ("scrollbar26", Some([9, 9, 10, 10]), bar.thumb()),
        ];
        for (name, borders, place) in parts {
            if let Some(piece) = self.build.skins.exports.get(name).cloned() {
                self.piece(canvas, &Piece { borders, ..piece }, place, clip);
            }
        }
        assert!(track.height > 0, "a track");
        assert!(track.width == bar.rect.width, "as wide as its arrows");
    }

    /// The chat's lines, its newest at the foot of `rect` once they fill it, scrolled up as the
    /// wheel or its bar left it.
    fn chat(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let node = self.build.tree.node(id);
        let font = self.build.font(id, &node.props.font);
        let height = super::scroll::row_height(self.build, id);
        let bar = super::scroll::list_bar(self.build, id, rect);
        let wide = rect.width - bar.map_or(0, |b| b.rect.width);
        let offset = bar.map_or(0, |b| b.offset);
        let inside = intersect(Rect { width: wide, ..rect }, clip);
        let lines = super::scroll::chat_lines(self.build, id, wide, self.scheme_colour("text"));
        for (row, line) in (0i32..).zip(&lines) {
            let y = rect.y + row * height - offset;
            if y + height <= rect.y || y >= rect.bottom() {
                continue;
            }
            let mut x = rect.x + 3;
            for (run, colour) in line {
                let width = self.build.measure_width(&font, run);
                let place = Rect { x, y, width, height };
                let across = (Align::Start, Align::Center);
                self.text(canvas, &font, run, *colour, (place, inside), across);
                x += width;
            }
        }
        if let Some(bar) = bar {
            self.vertical_bar(canvas, &bar, clip);
        }
        assert!(offset >= 0, "down the lines");
        assert!(lines.len() >= node.props.rows.len().min(256), "every line");
    }

    /// A Windows 3D frame, two lines on each side, the outer ones dark shadow and light and
    /// the inner ones shadow and face (`original-lan-room-host.png`'s combo boxes, sunken, and
    /// `-room-joiner.png`'s colour button, raised, which has no inner light).
    pub(super) fn frame3d(&self, canvas: &mut Canvas, rect: Rect, clip: Rect, sunken: bool) {
        let inner =
            Rect { x: rect.x + 1, y: rect.y + 1, width: rect.width - 2, height: rect.height - 2 };
        let (light, dark) = (self.scheme_colour("3dhilight"), self.scheme_colour("3ddarkshadow"));
        let shadow = self.scheme_colour("3dshadow");
        if sunken {
            edges(canvas, rect, clip, dark, light);
            edges(canvas, inner, clip, shadow, self.scheme_colour("3dface"));
            return;
        }
        if inner.width > 0 && inner.height > 0 {
            canvas_fill(canvas, Rect { y: inner.bottom() - 1, height: 1, ..inner }, clip, shadow);
            canvas_fill(canvas, Rect { x: inner.right() - 1, width: 1, ..inner }, clip, shadow);
        }
        edges(canvas, rect, clip, light, dark);
    }

    /// A colour button: its player colour over the whole button, inside a raised frame while
    /// it can be pressed (`original-lan-room-joiner.png`: the person's own red one, light on the
    /// top and left, two shadows on the bottom and right; the host's blue one with none)
    /// **[measured]**.
    pub(super) fn colour_button(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let node = self.build.tree.node(id);
        let index = usize::try_from(node.props.selected).unwrap_or(0).min(15);
        canvas_fill(canvas, rect, clip, self.colours[index]);
        if node.props.enabled {
            self.frame3d(canvas, rect, clip, false);
        }
        assert!(node.kind.eq_ignore_ascii_case("eelobbycolorbutton"), "a colour button's swatch");
    }

    /// A list's rows, one line each, cells split by its columns.
    pub(super) fn rows(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        if super::scroll::is_chat(self.build, id) {
            self.chat(canvas, id, rect, clip);
            return;
        }
        let bar = super::scroll::list_bar(self.build, id, rect);
        if let Some(bar) = bar {
            self.vertical_bar(canvas, &bar, clip);
        }
        let (whole, rect) =
            (rect, Rect { width: rect.width - bar.map_or(0, |b| b.rect.width), ..rect });
        let clip = intersect(rect, clip);
        let node = self.build.tree.node(id);
        let font = self.build.font(id, &node.props.font);
        let height = super::scroll::row_height(self.build, id);
        let colour = self.scheme_colour("text");
        let columns = list_columns(&self.build.tree, id);
        let cells_at = cell_columns(&node.props.cell_widths, node.props.dynamic_column, rect.width);
        let inset = super::scroll::rows_inset(self.build, id);
        let mut next = rect.y + inset - bar.map_or(0, |b| b.offset);
        for (row, cells) in node.props.rows.iter().enumerate().take(256) {
            let y = next;
            if y > whole.bottom() {
                break;
            }
            let game = node.props.game_rows.get(row);
            next += height + game.map_or(0, |g| g.under_height(height - 2));
            let gray = game.is_some_and(|g| g.in_progress);
            let colour = if gray { self.scheme_colour("graytext") } else { colour };
            if usize::try_from(node.props.selected).ok() == Some(row) {
                let line = Rect { y, height, ..rect };
                canvas_fill(canvas, line, clip, self.scheme_colour("hilight"));
            }
            if let Some(game) = game {
                let x = rect.x + columns.first().map_or(0, |c| c.0);
                self.game_icons(canvas, game, Rect { x, y, height, ..rect }, clip);
                if let Some(under) = &game.under {
                    let x = rect.x + columns.first().map_or(0, |c| c.1);
                    let place = Rect { x, y: y + height, ..rect };
                    self.game_details(canvas, id, under, (place, clip));
                }
            }
            // A list without columns draws the icon 2 in and the text 4 past its width
            // (`TextListItem`'s paint 006e5490).
            let mut indent = 0;
            let icon = node.props.row_icons.get(row).and_then(Option::as_ref);
            if let Some(icon) = icon.filter(|_| cells_at.is_empty()) {
                let width = self.art.image(icon).map_or(0, |i| i.width);
                let place = Rect { x: rect.x + 2, y, width, height };
                self.icon(canvas, icon, place, clip);
                indent = width + 4 - 3;
            } else if let Some(icon) = icon {
                // At the first column's left (`GameUserListItem::Paint` 007a8130, column 0).
                let x = cells_at.first().map_or(0, |c| c.0);
                let image = self.art.image(icon).map_or(0, |i| i.width);
                let left = rect.x + x + inset;
                let place = Rect { x: left, y, width: image, height };
                self.icon(canvas, icon, place, clip);
            }
            for (cell, text) in cells.iter().enumerate() {
                // A list with its own columns shows its one text in the dynamic column.
                let own = node.props.dynamic_column.and_then(|d| cells_at.get(d + cell));
                let (x, width) =
                    own.or_else(|| columns.get(cell)).copied().unwrap_or((0, rect.width));
                let indent = if inset > 0 { inset } else { 3 + indent };
                let place = Rect { x: rect.x + x + indent, y, width: width - indent, height };
                let centred = node.props.centred_column == Some(cell);
                let across = if centred { Align::Center } else { Align::Start };
                self.text(canvas, &font, text, colour, (place, clip), (across, Align::Center));
            }
        }
    }

    /// A row's icon at the rectangle's left, centred on its height.
    pub(super) fn icon(&self, canvas: &mut Canvas, path: &str, place: Rect, clip: Rect) {
        let Some(image) = self.art.image(path) else { return };
        let top = place.y + (place.height - image.height) / 2;
        let at = Rect { y: top, height: image.height, ..place };
        self.image(canvas, path, at, clip, false);
        assert!(image.width > 0, "an icon has a width");
    }

    /// A colour value: `0x80000000 | n` is the lobby's standard colour `n`, which its colour
    /// scheme gives; any other value is itself.
    pub(super) fn resolve(&self, value: u32) -> u32 {
        if value & 0x8000_0000 == 0 {
            return value;
        }
        let name = STANDARD_COLOURS.get((value & 0xff) as usize).copied().unwrap_or("text");
        let colour = self.scheme_colour(name);
        assert!(colour <= 0xff_ffff, "a colour");
        colour
    }

    pub(super) fn scheme_colour(&self, name: &str) -> u32 {
        self.colour_of(&super::tree::Colour::Scheme(name.to_owned()))
    }

    pub(super) fn colour_of(&self, colour: &super::tree::Colour) -> u32 {
        match colour {
            super::tree::Colour::Value(value) => *value,
            super::tree::Colour::Scheme(name) => {
                self.build.scheme.get(name).copied().unwrap_or(match name.as_str() {
                    "text" | "buttontext" | "3dhilight" => 0xff_ffff,
                    "3dshadow" | "graytext" => 0xac_a899,
                    "3ddarkshadow" => 0x71_6f64,
                    "hilight" => 0x31_6ac5,
                    _ => 0,
                })
            }
        }
    }
}

fn canvas_fill(canvas: &mut Canvas, rect: Rect, clip: Rect, colour: u32) {
    for y in rect.y..rect.bottom() {
        for x in rect.x..rect.right() {
            canvas.put_opaque(x, y, clip, colour);
        }
    }
}

fn outline_rect(canvas: &mut Canvas, rect: Rect, clip: Rect, colour: u32) {
    edges(canvas, rect, clip, colour, colour);
}

/// A rectangle's top and left edges in one colour, its bottom and right in another.
fn edges(canvas: &mut Canvas, rect: Rect, clip: Rect, top_left: u32, bottom_right: u32) {
    if rect.width <= 0 || rect.height <= 0 {
        return;
    }
    assert!(top_left <= 0xff_ffff, "a colour");
    assert!(bottom_right <= 0xff_ffff, "a colour");
    for x in rect.x..rect.right() {
        canvas.put_opaque(x, rect.y, clip, top_left);
        canvas.put_opaque(x, rect.bottom() - 1, clip, bottom_right);
    }
    for y in rect.y..rect.bottom() {
        canvas.put_opaque(rect.x, y, clip, top_left);
        canvas.put_opaque(rect.right() - 1, y, clip, bottom_right);
    }
}

impl Painter<'_, '_> {
    /// What opens over the screen: a combo box's list and the colour chooser.
    pub fn overlay(&self, canvas: &mut Canvas, input: &super::input::Input, clip: Rect) {
        if let Some(list) = input.list {
            let node = self.build.tree.node(list.combo);
            canvas_fill(canvas, list.rect, clip, self.scheme_colour("back"));
            let font = self.build.font(list.combo, &node.props.font);
            let bar = list.bar();
            let wide = list.rect.width - bar.map_or(0, |b| b.rect.width);
            let rows = Rect {
                x: list.rect.x + 1,
                y: list.rect.y + 1,
                width: wide - 2,
                height: list.rect.height - 2,
            };
            let inside = intersect(rows, clip);
            for (row, item) in (0i32..).zip(&node.props.items).take(256) {
                let y = rows.y + row * list.row - list.offset;
                if y + list.row <= rows.y || y >= rows.bottom() {
                    continue;
                }
                let place = Rect { x: rows.x + 3, y, width: rows.width - 4, height: list.row };
                // The chosen line on the highlight, as NeoEE's open list shows it
                // (`original-lan-dropdown.png`).
                let chosen = node.props.selected == row;
                if chosen {
                    let line = Rect { x: rows.x + 1, width: rows.width - 2, ..place };
                    canvas_fill(canvas, line, inside, self.scheme_colour("hilight"));
                }
                let colour = self.scheme_colour(if chosen { "hilighttext" } else { "text" });
                let across = (Align::Start, Align::Center);
                self.text(canvas, &font, item, colour, (place, inside), across);
            }
            if let Some(bar) = bar {
                self.vertical_bar(canvas, &bar, clip);
            }
            outline_rect(canvas, list.rect, clip, self.scheme_colour("3ddarkshadow"));
        }
        if let Some(chooser) = input.chooser {
            self.chooser(canvas, &chooser, clip);
        }
    }

    /// The colour chooser (`EELobbyColorChooser::Paint` 006772c3): its back in the standard
    /// colour 11 (`MenuBack`), a raised frame, then each colour no other player holds as a
    /// swatch outlined in 0x888888, the hovered one framed.
    fn chooser(&self, canvas: &mut Canvas, chooser: &super::input::Chooser, clip: Rect) {
        let rect = chooser.rect;
        canvas_fill(canvas, rect, clip, self.resolve(0x8000_000b));
        self.frame3d(canvas, rect, clip, false);
        for index in 0..16i32 {
            if chooser.taken[index as usize] {
                continue;
            }
            let x = rect.x + SWATCH_MARGIN + (index % 4) * SWATCH_STEP;
            let y = rect.y + SWATCH_MARGIN + (index / 4) * SWATCH_STEP;
            let swatch = Rect { x, y, width: SWATCH, height: SWATCH };
            canvas_fill(canvas, swatch, clip, self.colours[index as usize]);
            outline_rect(canvas, swatch, clip, SWATCH_OUTLINE);
            if index == chooser.hovered {
                self.frame3d(canvas, swatch, clip, true);
            }
        }
        assert_eq!(rect.width, CHOOSER_SIDE, "the chooser's side");
    }
}

/// The text an input box shows: its own, or its password character for each one typed.
fn shown_text(props: &super::tree::Props) -> String {
    let typed = props.text.chars().count();
    let shown = match props.password_char {
        Some(mask) => std::iter::repeat_n(mask, typed).collect(),
        None => props.text.clone(),
    };
    assert_eq!(shown.chars().count(), typed, "one for one");
    shown
}

#[cfg(test)]
mod tests;

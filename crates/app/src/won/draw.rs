//! Drawing the lobby's components into pixels (`notes/neoee_host.md` 9), as the lobby's
//! `MSGraphics` draws them with GDI: images unscaled or tiled, skins stretched by their
//! borders, text in the system's TrueType faces at `MulDiv(points, 96, 72)` pixels with whole
//! pixel advances, the Windows 3D frames in the colour scheme's colours.
//!
//! [`Art`] holds what drawing reads: the decoded images, the font files, and the files the
//! scripts name; it also measures text for the builder ([`Measure`]).

use super::build::{Build, Files, FontSpec, Measure};
use super::skin::{Piece, State};
use super::tree::{Align, Background, Id, Rect, Tree};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use view::font::{Font, TextScratch};
use view::interface::Frame;

/// A decoded image, `0xAARRGGBB`.
#[derive(Clone, Debug)]
pub struct Image {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

/// Font files by face and boldness, read once.
type FontFiles = BTreeMap<(String, bool), Option<Rc<[u8]>>>;

/// The screen width the base game's lobby pictures are drawn for.
const DESIGNED_WIDTH: i32 = 1024;

/// The stretched backgrounds by their path.
type StretchedImages = BTreeMap<String, Stretched>;

/// A stretched background as last drawn: the size it fills, and its image's texels at that
/// size (`Painter::stretched`).
struct Stretched {
    width: i32,
    height: i32,
    texels: Vec<u32>,
    /// Every texel is opaque, so its rows are copied rather than blended.
    opaque: bool,
}

/// What drawing reads, cached.
pub struct Art<'a> {
    files: &'a dyn Files,
    images: RefCell<BTreeMap<String, Option<Image>>>,
    fonts: RefCell<FontFiles>,
    scratch: RefCell<Box<TextScratch>>,
    /// Each stretched background's image at the size it was last drawn.
    stretched: RefCell<StretchedImages>,
}

impl<'a> Art<'a> {
    pub fn new(files: &'a dyn Files) -> Art<'a> {
        Art {
            files,
            images: RefCell::new(BTreeMap::new()),
            fonts: RefCell::new(BTreeMap::new()),
            scratch: RefCell::new(Box::default()),
            stretched: RefCell::new(BTreeMap::new()),
        }
    }

    /// How much is kept: the images, the fonts, and the stretched backgrounds' texels.
    #[cfg(test)]
    pub(super) fn kept(&self) -> (usize, usize, usize) {
        let texels = self.stretched.borrow().values().map(|s| s.texels.len()).sum();
        (self.images.borrow().len(), self.fonts.borrow().len(), texels)
    }

    /// The image at `path` stretched over `width` by `height`, nearest texel, made once for each image and size: a background fills the window,
    /// and stretching it again every drawing costs more than everything else drawn.
    fn stretched(
        &self,
        path: &str,
        (width, height): (i32, i32),
    ) -> Option<std::cell::Ref<'_, Stretched>> {
        let key = path.to_owned();
        let held = |all: &StretchedImages| {
            all.get(&key).is_some_and(|s| (s.width, s.height) == (width, height))
        };
        if !held(&self.stretched.borrow()) {
            let image = self.image(path)?;
            if image.width <= 0 || image.height <= 0 || width <= 0 || height <= 0 {
                return None;
            }
            let mut texels = Vec::with_capacity(usize::try_from(width * height).ok()?);
            for y in 0..height {
                let v = y * image.height / height;
                let row = &image.pixels[(v * image.width) as usize..][..image.width as usize];
                for x in 0..width {
                    texels.push(row[(x * image.width / width) as usize]);
                }
            }
            let opaque = texels.iter().all(|t| t >> 24 == 0xff);
            let made = Stretched { width, height, texels, opaque };
            self.stretched.borrow_mut().insert(key.clone(), made);
        }
        let stretched = std::cell::Ref::filter_map(self.stretched.borrow(), |s| s.get(&key)).ok();
        assert!(
            stretched.as_ref().is_some_and(|s| s.texels.len() as u64
                == u64::from(width.unsigned_abs()) * u64::from(height.unsigned_abs())),
            "a texel a pixel"
        );
        assert!(
            stretched.as_ref().is_some_and(|s| (s.width, s.height) == (width, height)),
            "this size"
        );
        stretched
    }

    /// An image by its path under the resources, decoded once.
    pub fn image(&self, path: &str) -> Option<Image> {
        let key = path.replace('\\', "/").to_ascii_lowercase();
        if let Some(found) = self.images.borrow().get(&key) {
            return found.clone();
        }
        let decoded = self.files.read(path).and_then(|bytes| decode(&key, &bytes));
        self.images.borrow_mut().insert(key, decoded.clone());
        decoded
    }

    /// The TrueType file of a face, read once: the theme's own file of it, else the
    /// system's, else its stand-in's, else Arial.
    fn font_bytes(&self, spec: &FontSpec) -> Option<Rc<[u8]>> {
        let key = (spec.face.to_ascii_lowercase(), spec.bold);
        if let Some(found) = self.fonts.borrow().get(&key) {
            return found.clone();
        }
        let face = if spec.face.eq_ignore_ascii_case("timesroman") {
            "Times New Roman"
        } else {
            &spec.face
        };
        let read = |face: &str, bold: bool| {
            platform::font_file(face, bold).and_then(|path| crate::fonts::read(&path))
        };
        let bytes = self
            .files
            .font(face, spec.bold)
            .or_else(|| read(face, spec.bold))
            .or_else(|| read(face, false))
            .or_else(|| substitute(face, spec.bold).and_then(|(face, bold)| read(face, bold)))
            .or_else(|| read("Arial", spec.bold))
            .or_else(|| crate::fonts::read(crate::hud::SYSTEM_FONT))
            .map(Rc::from);
        assert!(!face.is_empty(), "a face asked for by name");
        self.fonts.borrow_mut().insert(key, bytes.clone());
        bytes
    }

    /// A text's width with whole-pixel advances, as GDI lays glyphs.
    fn text_width(font: &Font<'_>, pixels: f32, text: &str, fixed: Option<i32>) -> i32 {
        let advances = font.advances(pixels);
        let mut width = 0i32;
        for c in text.chars().take(1024) {
            let advance = advances.of(font.glyph(c));
            #[allow(clippy::cast_possible_truncation, reason = "a glyph's advance")]
            let whole = fixed.unwrap_or(advance.round() as i32);
            width += whole;
        }
        assert!(width >= 0, "text goes rightwards");
        assert!(pixels > 0.0, "a size");
        width
    }

    /// A substituted face's advance, whole pixels: the theme's face is monospaced, so every
    /// glyph advances the theme face's width, not the substitute's (GDI rounds the advance
    /// of a face at a size to whole pixels). `Cascadia Mono` advances 1200 of 2048 units and
    /// `Consolas` 1126 (their `hmtx`; Cascadia Mono's read from the theme's file, Consolas' as
    /// published). The row 10 of the room's player table ("10." cut off with Andale Mono's
    /// wider 0.6 em) depends on it.
    fn fixed_advance(&self, spec: &FontSpec, pixels: f32) -> Option<i32> {
        if !self.is_substituted(spec) {
            return None;
        }
        assert!(pixels > 0.0, "a size");
        let units = match spec.face.to_ascii_lowercase().as_str() {
            "cascadia mono" | "cascadia code" => 1200.0,
            "consolas" => 1126.0,
            _ => return None,
        };
        #[allow(clippy::cast_possible_truncation, reason = "a glyph's advance")]
        let advance = (pixels * units / 2048.0).round() as i32;
        assert!(advance > 0, "a glyph has width");
        Some(advance)
    }

    /// The line height and ascent of a font at a size, as GDI's `tmHeight` and `tmAscent`: the
    /// font's Windows ascent and descent, each scaled and rounded. A face that stands in for
    /// one the machine lacks keeps the line of the one it stands in for (`missing`), since the
    /// lobby is laid out by it: Cascadia Mono's 2226 and 480 of 2048 units, so 17 pixels at 13
    /// (`original-lan-room-host.png`'s combos are 25 high, an input box's 6 and a combo's 2
    /// more); Consolas' 1884 and 514 **[likely: as published]**.
    fn metrics_of(font: &Font<'_>, pixels: f32, missing: Option<&str>) -> (i32, i32) {
        let own = (font.windows_lines(), font.units_per_em);
        let ((up, down), em) = match missing {
            Some("cascadia mono" | "cascadia code") => ((2226, 480), 2048),
            Some("consolas") => ((1884, 514), 2048),
            _ => own,
        };
        let scaled = |units: u16| {
            #[allow(clippy::cast_possible_truncation, reason = "a line's pixels")]
            let whole = (f32::from(units) * pixels / f32::from(em)).round() as i32;
            whole
        };
        let (ascent, descent) = (scaled(up), scaled(down));
        assert!(ascent >= 0 && descent >= 0, "above and below the baseline");
        assert!(ascent < 1 << 15 && descent < 1 << 15, "a line on a screen");
        (ascent + descent, ascent)
    }

    /// The face's name in lower case when another stands in for it.
    fn missing_face(&self, spec: &FontSpec) -> Option<String> {
        let missing = self.is_substituted(spec).then(|| spec.face.to_ascii_lowercase());
        assert!(missing.as_ref().is_none_or(|m| !m.is_empty()), "a face's name");
        assert!(missing.as_ref().is_none_or(|m| m.len() == spec.face.len()), "the same name");
        missing
    }

    /// Whether the face is one neither the theme nor the machine has, for which
    /// [`substitute`] stands in.
    fn is_substituted(&self, spec: &FontSpec) -> bool {
        let face = if spec.face.eq_ignore_ascii_case("timesroman") {
            "Times New Roman"
        } else {
            &spec.face
        };
        assert!(!face.is_empty(), "a font resource names its face");
        assert!(spec.points > 0, "and its size");
        let present = |bold: bool| {
            platform::font_file(face, bold).is_some_and(|path| std::fs::metadata(path).is_ok())
        };
        substitute(face, spec.bold).is_some()
            && self.files.font(face, spec.bold).is_none()
            && !present(spec.bold)
            && !present(false)
    }
}

/// Whether a component of `kind` draws what it holds past its own edges:
/// `Container::Paint` (006e14b0) cuts a child's drawing to the child's rectangle only when
/// the child has the flag 0x2000, which labels, splitters, tab pages and list headers give
/// themselves and a plain container or the room's two option panels do not. The player
/// table's tenth row starts 8 left of its panel (`PlayerOptionsCtrl.cfg`) and shows its "10."
/// whole (`original-lan-room-joiner.png`).
fn holds_openly(kind: &str) -> bool {
    let kinds = ["container", "playeroptionsctrl", "gameoptionsctrl"];
    assert!(kinds.iter().all(|k| !k.contains(char::is_uppercase)), "in lower case");
    assert!(!kind.is_empty(), "a type has a name");
    kinds.iter().any(|k| kind.eq_ignore_ascii_case(k))
}

/// What stands in for a monospaced face the theme names and the machine lacks: the lobby's
/// theme asks for Cascadia Mono and the chat's fonts for Consolas, because dreXmod wants a
/// fixed width (`_DreXmodFont.cfg`). On Windows it is Consolas, which every Windows has; on a
/// Mac Andale Mono, its plain monospaced face, which has no bold, so a bold one is Courier
/// New's **[port]**.
fn substitute(face: &str, bold: bool) -> Option<(&'static str, bool)> {
    let monospaced = ["cascadia mono", "cascadia code", "consolas", "lucida console"];
    if !monospaced.contains(&face.to_ascii_lowercase().as_str()) {
        return None;
    }
    let found = if cfg!(target_os = "windows") {
        ("Consolas", bold)
    } else if bold {
        ("Courier New", true)
    } else {
        ("Andale Mono", false)
    };
    assert!(!found.0.is_empty(), "a face");
    Some(found)
}

/// Decodes a PNG or a JPEG.
fn decode(path: &str, bytes: &[u8]) -> Option<Image> {
    if path.ends_with(".png") {
        let header = texture::png::header(bytes).ok()?;
        let mut inflated = vec![0u8; texture::png::inflated_bytes(&header) as usize];
        let mut pixels = vec![0u32; (header.width * header.height) as usize];
        texture::png::decode(bytes, &mut inflated, &mut pixels).ok()?;
        let (width, height) =
            (i32::try_from(header.width).ok()?, i32::try_from(header.height).ok()?);
        return Some(Image { width, height, pixels });
    }
    let frame = texture::jpeg::frame(bytes).ok()?;
    let mut coefficients = vec![0i16; texture::jpeg::coefficient_count(&frame) as usize];
    let mut pixels = vec![0u32; (frame.width * frame.height) as usize];
    texture::jpeg::decode(bytes, &mut coefficients, &mut pixels).ok()?;
    let (width, height) = (i32::try_from(frame.width).ok()?, i32::try_from(frame.height).ok()?);
    Some(Image { width, height, pixels })
}

/// A JPEG's size from its frame header, whatever its sampling: the segments walked from the
/// start of image to the first start of frame.
fn jpeg_size(bytes: &[u8]) -> Option<(i32, i32)> {
    let mut at = 2usize;
    for _ in 0..bytes.len() {
        let (&marker_start, &marker) = (bytes.get(at)?, bytes.get(at + 1)?);
        if marker_start != 0xff {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]));
        if matches!(marker, 0xc0..=0xc2) {
            let height = u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]);
            let width = u16::from_be_bytes([*bytes.get(at + 7)?, *bytes.get(at + 8)?]);
            return Some((i32::from(width), i32::from(height)));
        }
        at += 2 + length;
    }
    None
}

impl Measure for Art<'_> {
    fn width(&self, spec: &FontSpec, text: &str) -> i32 {
        let Some(bytes) = self.font_bytes(spec) else { return 0 };
        let Ok(font) = Font::parse(&bytes) else { return 0 };
        #[allow(clippy::cast_precision_loss, reason = "a font size")]
        let pixels = spec.pixels() as f32;
        Art::text_width(&font, pixels, text, self.fixed_advance(spec, pixels))
    }

    fn height(&self, spec: &FontSpec) -> i32 {
        let Some(bytes) = self.font_bytes(spec) else { return spec.pixels() };
        let Ok(font) = Font::parse(&bytes) else { return spec.pixels() };
        #[allow(clippy::cast_precision_loss, reason = "a font size")]
        let pixels = spec.pixels() as f32;
        Art::metrics_of(&font, pixels, self.missing_face(spec).as_deref()).0
    }

    fn image_size(&self, path: &str) -> Option<(i32, i32)> {
        if let Some(image) = self.image(path) {
            return Some((image.width, image.height));
        }
        // A picture the decoders do not take still has its size, for layouts.
        jpeg_size(&self.files.read(path)?)
    }
}

/// Pixels to draw into, `0x00RRGGBB`.
pub struct Canvas {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Canvas {
        assert!(width > 0 && height > 0, "a canvas has pixels");
        let count = usize::try_from(width * height).expect("a sane size");
        Canvas { width, height, pixels: vec![0; count] }
    }

    pub fn put_opaque(&mut self, x: i32, y: i32, clip: Rect, colour: u32) {
        let bounds = Rect { x: 0, y: 0, width: self.width, height: self.height };
        if clip.contains((x, y)) && bounds.contains((x, y)) {
            self.pixels[(y * self.width + x) as usize] = colour & 0xff_ffff;
        }
    }

    pub fn fill(&mut self, rect: Rect, clip: Rect, colour: u32) {
        let bounds = Rect { x: 0, y: 0, width: self.width, height: self.height };
        let area = intersect(intersect(rect, clip), bounds);
        for y in area.y..area.bottom() {
            let row = (y * self.width) as usize;
            self.pixels[row + area.x as usize..row + area.right() as usize]
                .fill(colour & 0xff_ffff);
        }
    }

    /// Halves the brightness of what is there.
    pub(super) fn halve(&mut self, rect: Rect, clip: Rect) {
        let bounds = Rect { x: 0, y: 0, width: self.width, height: self.height };
        let area = intersect(intersect(rect, clip), bounds);
        for y in area.y..area.bottom() {
            let row = (y * self.width) as usize;
            for pixel in &mut self.pixels[row + area.x as usize..row + area.right() as usize] {
                *pixel = *pixel >> 1 & 0x7f_7f7f;
            }
        }
        assert!(area.width <= self.width && area.height <= self.height, "on the canvas");
        assert_eq!(self.pixels.len(), (self.width * self.height) as usize, "a value a pixel");
    }

    /// A pixel of ClearType text: `colour` over what is there, each channel by its own sixths.
    fn put_thirds(&mut self, (x, y): (i32, i32), clip: Rect, colour: u32, sixths: [u8; 3]) {
        let bounds = Rect { x: 0, y: 0, width: self.width, height: self.height };
        if !clip.contains((x, y)) || !bounds.contains((x, y)) {
            return;
        }
        let at = (y * self.width + x) as usize;
        let ([_, ink @ ..], [_, paper @ ..]) =
            (colour.to_be_bytes(), self.pixels[at].to_be_bytes());
        let gamma = Gamma::shared();
        let mixed = [0, 1, 2].map(|n| gamma.mix(paper[n], ink[n], sixths[n]));
        self.pixels[at] = u32::from_be_bytes([0, mixed[0], mixed[1], mixed[2]]);
    }

    fn put(&mut self, x: i32, y: i32, clip: Rect, colour: u32) {
        let bounds = Rect { x: 0, y: 0, width: self.width, height: self.height };
        if clip.contains((x, y)) && bounds.contains((x, y)) {
            let at = (y * self.width + x) as usize;
            let alpha = colour >> 24;
            self.pixels[at] =
                view::interface::blend_over(self.pixels[at], colour & 0xff_ffff, alpha);
        }
    }
}

/// Where a line of text goes: the pen's start, the baseline, how far the cell reaches above it,
/// and the advance every glyph takes when the font stands in for a monospaced one.
struct Line {
    pen: i32,
    baseline: i32,
    ascent: i32,
    fixed: Option<i32>,
}

/// GDI mixes ClearType's colours by light, not by their numbers: a channel to the power of 1.2,
/// in 255ths, and back. Found by fitting the 77 mixes of eleven pairs of colours GDI drew;
/// the rounded formula gives all but two, each a shade off (`notes/interface.md` 4.4).
struct Gamma {
    light: [u8; 256],
    channel: [u8; 256],
}

impl Gamma {
    const POWER: f32 = 1.2;

    fn shared() -> &'static Gamma {
        static MADE: std::sync::OnceLock<Gamma> = std::sync::OnceLock::new();
        let made = MADE.get_or_init(|| {
            let table = |power: f32| {
                std::array::from_fn(|n| {
                    #[allow(clippy::cast_precision_loss, reason = "a byte")]
                    let part = (n as f32 / 255.0).powf(power);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let byte = (part * 255.0 + 0.5) as u8;
                    byte
                })
            };
            Gamma { light: table(Gamma::POWER), channel: table(1.0 / Gamma::POWER) }
        });
        assert!(made.light[0] == 0 && made.channel[0] == 0, "black stays black");
        assert!(made.light[255] == 255 && made.channel[255] == 255, "and white white");
        made
    }

    /// A channel of `paper` with `sixths` of `ink` over it.
    fn mix(&self, paper: u8, ink: u8, sixths: u8) -> u8 {
        assert!(sixths <= 6, "a level");
        match sixths {
            0 => return paper,
            6 => return ink,
            _ => {}
        }
        let [from, to] = [paper, ink].map(|c| i32::from(self.light[usize::from(c)]));
        let mixed = (2 * (from * 6 + (to - from) * i32::from(sixths)) + 6).div_euclid(12);
        let mixed = u8::try_from(mixed).unwrap_or(u8::MAX);
        assert!((from.min(to)..=from.max(to)).contains(&i32::from(mixed)), "between the two");
        self.channel[usize::from(mixed)]
    }
}

/// What `a` and `b` share; nothing wide or high when they do not meet.
pub(super) fn intersect(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let width = (a.right().min(b.right()) - x).max(0);
    let height = (a.bottom().min(b.bottom()) - y).max(0);
    assert!(width <= a.width.max(0) && width <= b.width.max(0), "no wider than either");
    assert!(height <= a.height.max(0) && height <= b.height.max(0), "nor higher");
    Rect { x, y, width, height }
}

/// A screen drawn: the builder's tables, the art and the canvas.
pub struct Painter<'b, 'a> {
    pub build: &'b Build<'a>,
    pub art: &'b Art<'a>,
    /// Components drawn in another state than their own: pressed, the mouse over them.
    pub states: BTreeMap<Id, State>,
    /// The sixteen player colours (`EELobbyGetPlayerColors` 0067f125).
    pub colours: [u32; 16],
}

impl Painter<'_, '_> {
    /// Draws a component and what it shows, at `origin` (its container's top left on the
    /// canvas), inside `clip`; nested containers are drawn from an explicit stack.
    pub fn draw(&self, canvas: &mut Canvas, id: Id, origin: (i32, i32), clip: Rect) {
        let mut stack = vec![(id, origin, clip, false)];
        for _ in 0..super::tree::NODES_MAX * 2 {
            let Some((id, origin, clip, after)) = stack.pop() else { return };
            let tree = &self.build.tree;
            if after {
                // A tab control's frame is drawn over its page, whose background reaches the
                // frame's edge (`original-lan-*.png`: the bevel shows round the content).
                let node = tree.node(id);
                let rect =
                    Rect { x: origin.0 + node.rect.x, y: origin.1 + node.rect.y, ..node.rect };
                self.tab_frame(canvas, id, rect, clip);
                continue;
            }
            let node = tree.node(id);
            if !node.props.visible {
                continue;
            }
            let rect = Rect { x: origin.0 + node.rect.x, y: origin.1 + node.rect.y, ..node.rect };
            let inner = intersect(rect, clip);
            let open = holds_openly(&node.kind);
            if !open && (inner.width == 0 || inner.height == 0) {
                continue;
            }
            self.draw_own(canvas, id, rect, inner);
            let inner = if open { clip } else { inner };
            if node.kind.eq_ignore_ascii_case("wontabctrl") {
                // The chosen tab stands over its neighbours and the frame: its own right and
                // bottom edges show (`original-lan-direct-connect.png`).
                if let Some(&(tab, _)) = node.props.tabs.get(node.props.current_tab) {
                    stack.push((tab, (rect.x, rect.y), inner, false));
                }
                // With a veil of its own over the whole area (the room's `Back`), the frame is
                // under it: its lines are half as bright there.
                if node.added.iter().any(|&child| tree.node(child).props.translucent) {
                    self.tab_frame(canvas, id, rect, clip);
                } else {
                    stack.push((id, origin, clip, true));
                }
            }
            // Children in reverse so the first added is drawn first; a tab control's area
            // shows only its current page.
            let mut shown = self.shown(tree, id);
            let is_tabs = node.kind.eq_ignore_ascii_case("wontabctrl");
            if is_tabs {
                // Each tab covers the next one's left edge: the last is drawn first.
                let is_tab = |child: &Id| node.props.tabs.iter().any(|t| t.0 == *child);
                let (tabs, others): (Vec<Id>, Vec<Id>) = shown.into_iter().partition(is_tab);
                shown = others.into_iter().chain(tabs.into_iter().rev()).collect();
            }
            for &child in shown.iter().rev() {
                let mut at = (rect.x, rect.y);
                let mut cut = inner;
                if let Some((dx, dy, height)) = is_tabs.then(|| tree.tab_shift(id, child)).flatten()
                {
                    at = (at.0 + dx, at.1 + dy);
                    cut = intersect(inner, Rect { y: rect.y + dy, height, ..rect });
                }
                stack.push((child, at, cut, false));
            }
        }
    }

    fn shown(&self, tree: &Tree, id: Id) -> Vec<Id> {
        let node = tree.node(id);
        let Some(holder) = node.parent else { return node.added.clone() };
        let tabs = &tree.node(holder).props;
        let is_area = tabs.parts[0] == Some(id) && !tabs.tabs.is_empty();
        if !is_area {
            return node.added.clone();
        }
        let current = tabs.tabs.get(tabs.current_tab).map(|t| t.1);
        node.added.iter().copied().filter(|&c| Some(c) == current).collect()
    }

    /// Draws the component itself (not its children).
    fn draw_own(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let node = self.build.tree.node(id);
        // The screen's tab control (`TabCtrl`, not a room's `BottomTabCtrl`, whose strip stays clear in
        // `original-lan-room-host.png`) has a page area of `3DFace` where no page covers it: the margin between
        // its frame and the page shows it, 2 wide on every side (`original-lan-*.png`).
        if let Some(holder) = node.parent
            && self.build.tree.node(holder).props.parts[0] == Some(id)
            && self.build.tree.node(holder).kind.eq_ignore_ascii_case("wontabctrl")
            && self.build.tree.node(holder).name.eq_ignore_ascii_case("TabCtrl")
        {
            canvas.fill(rect, clip, self.scheme_colour("3dface"));
        }
        let kind = node.kind.to_ascii_lowercase();
        // An etched group has a veil of its own colour (`Painter::etched_group`).
        if node.props.translucent && kind != "msetchedframegroup" {
            canvas.halve(rect, clip);
        }
        if let Background::Colour(colour) = &node.props.background {
            canvas.fill(rect, clip, self.colour_of(colour));
        }
        match kind.as_str() {
            // The base game's room picture is not stretched (`GameStagingCtrl.cfg` has no
            // `Stretch:`, and the picture is drawn for a 1024 screen): past that width it fills
            // the room, as dreXmod's scripts have NeoEE's do **[port]**.
            "imagecomponent" | "imagetextbutton"
                if node.props.stretch
                    || (node.name.eq_ignore_ascii_case("GameBackground")
                        && rect.width > DESIGNED_WIDTH) =>
            {
                self.stretched(canvas, &node.props.image, rect, clip);
            }
            "imagecomponent" | "imagetextbutton" => {
                self.image(canvas, &node.props.image, rect, clip, node.props.tile)
            }
            "label" => self.label(canvas, id, rect, clip),
            "wonbutton"
            | "wontabbutton"
            | "wonheaderbuttonskin"
            | "wonheaderbutton"
            | "wonsimplebutton" => {
                self.button(canvas, id, rect, clip);
            }
            "woncheckbox" | "wonradiobutton" => self.checkbox(canvas, id, rect, clip),
            "woncombobox" | "inputbox" => self.input(canvas, id, rect, clip, kind == "woncombobox"),
            "wonclosebutton" => {
                let skin = self.build.skins.for_role("closebutton");
                if let Some((piece, _)) = skin.and_then(|s| s.state(State::Normal)) {
                    self.piece(canvas, piece, rect, clip);
                }
            }
            "wondialogback" => {
                if let Some(piece) = &self.build.skins.dialog_back {
                    self.piece(canvas, piece, rect, clip);
                }
            }
            "rectanglecomponent" | "rectanglecomponent3d" => self.rectangle(canvas, id, rect, clip),
            "ms3dframe" => self.frame3d(canvas, rect, clip, false),
            "msetchedframegroup" => self.etched_group(canvas, id, rect, clip),
            "msseperator" => {
                let line = Rect { height: 1, ..rect };
                canvas.fill(line, clip, self.scheme_colour("3dshadow"));
                canvas.fill(Rect { y: rect.y + 1, ..line }, clip, self.scheme_colour("3dhilight"));
            }
            "wonscrollcontainer" => self.sunken_frame(canvas, rect, clip),
            "wonlistctrl" => {
                self.sunken_frame(canvas, rect, clip);
                self.horizontal_bar(canvas, id, rect, clip);
            }
            "eelobbycolorbutton" => self.colour_button(canvas, id, rect, clip),
            "multilistarea" | "listarea" | "textarea" => self.rows(canvas, id, rect, clip),
            _ => {}
        }
    }

    /// An etched frame group (`MSEtchedFrameGroup::Paint` 006ebd30). A translucent one (the
    /// Options page's, `ComponentFlags: +Translucent`) shows the picture through a dark veil
    /// (`TranslucentColor: 0D0D0D,4`, about 40 percent: the picture's pixels are 0.6 of it in
    /// `original-lan-options.png` **[measured]**); the Help page's Find group has none and its
    /// inside is the page's own colour (`original-lan-help.png`). The frame stands half the
    /// title's height down, so the title sits on its top line, which leaves a gap from the
    /// title label's left to its right: white lines a pixel in (standard colour 2), then grey
    /// ones over them on the outer edge (colour 3), each line drawn to its end point.
    fn etched_group(&self, canvas: &mut Canvas, id: Id, rect: Rect, clip: Rect) {
        let node = self.build.tree.node(id);
        assert!(node.kind.eq_ignore_ascii_case("msetchedframegroup"), "a frame group");
        if node.props.translucent {
            let area = intersect(clip, rect);
            for y in area.y..area.bottom() {
                for x in area.x..area.right() {
                    canvas.put(x, y, clip, 0x66_0d0d0d);
                }
            }
        }
        let label = node.names.get("label").map(|&l| self.build.tree.node(l).rect);
        let label = label.unwrap_or_default();
        let half = label.height / 2;
        let (left, right) = (label.x, label.right());
        let (width, bottom) = (rect.width - 1, rect.height - half - 1);
        if width < 2 || bottom < 2 {
            return;
        }
        assert!(half >= 0, "a label's height is not negative");
        assert!(left <= right, "a label's left is not past its right");
        let (x0, y0) = (rect.x, rect.y + half);
        // A line from one point to the other, both drawn, across or down.
        let mut line = |(x1, y1): (i32, i32), (x2, y2): (i32, i32), colour: u32| {
            let from = (x1.min(x2), y1.min(y2));
            let size = ((x2 - x1).abs() + 1, (y2 - y1).abs() + 1);
            let place = Rect { x: x0 + from.0, y: y0 + from.1, width: size.0, height: size.1 };
            canvas.fill(place, clip, colour);
        };
        let white = 0xff_ffffu32;
        line((0, 1), (left, 1), white);
        line((right, 1), (width, 1), white);
        line((width, 0), (width, bottom), white);
        line((0, bottom), (width, bottom), white);
        line((1, 1), (1, bottom), white);
        let grey = 0xac_a899u32;
        line((0, 0), (left, 0), grey);
        line((right, 0), (width - 1, 0), grey);
        line((width - 1, 0), (width - 1, bottom - 1), grey);
        line((0, bottom - 1), (width - 1, bottom - 1), grey);
        line((0, 0), (0, bottom - 1), grey);
    }

    /// An image at the rectangle's top left, unscaled, or tiled over it.
    pub(super) fn image(
        &self,
        canvas: &mut Canvas,
        path: &str,
        rect: Rect,
        clip: Rect,
        tile: bool,
    ) {
        let Some(image) = self.art.image(path) else { return };
        if !tile {
            let place = Rect { width: image.width, height: image.height, ..rect };
            self.blit(
                canvas,
                &image,
                [0, 0, image.width, image.height],
                place,
                intersect(clip, rect),
            );
            return;
        }
        let (columns, rows) =
            (rect.width / image.width.max(1) + 1, rect.height / image.height.max(1) + 1);
        for row in 0..rows.min(256) {
            for column in 0..columns.min(256) {
                let place = Rect {
                    x: rect.x + column * image.width,
                    y: rect.y + row * image.height,
                    width: image.width,
                    height: image.height,
                };
                self.blit(canvas, &image, [0, 0, image.width, image.height], place, clip);
            }
        }
    }

    /// A stretched background over `rect` (`Art::stretched`): what blitting its whole
    /// image over the rectangle draws, from texels made once.
    fn stretched(&self, canvas: &mut Canvas, image: &str, rect: Rect, clip: Rect) {
        let Some(stretched) = self.art.stretched(image, (rect.width, rect.height)) else { return };
        let bounds = Rect { x: 0, y: 0, width: canvas.width, height: canvas.height };
        let area = intersect(intersect(rect, clip), bounds);
        if area.width <= 0 || area.height <= 0 {
            return;
        }
        let across = area.width as usize;
        for y in area.y..area.bottom() {
            let from = ((y - rect.y) * rect.width + (area.x - rect.x)) as usize;
            let texels = &stretched.texels[from..][..across];
            if stretched.opaque {
                // An opaque texel replaces the pixel (`blend_over` at 255).
                let at = (y * canvas.width + area.x) as usize;
                let pixels = &mut canvas.pixels[at..][..across];
                for (pixel, texel) in pixels.iter_mut().zip(texels) {
                    *pixel = texel & 0xff_ffff;
                }
            } else {
                for (x, &texel) in (area.x..).zip(texels) {
                    canvas.put(x, y, area, texel);
                }
            }
        }
        assert!(area.bottom() <= canvas.height, "on the canvas");
        assert!(area.right() <= rect.right(), "inside the background");
    }

    /// A region of an image scaled into a rectangle, nearest texel, blended by alpha.
    fn blit(&self, canvas: &mut Canvas, image: &Image, region: [i32; 4], place: Rect, clip: Rect) {
        let area = intersect(
            intersect(place, clip),
            Rect { x: 0, y: 0, width: canvas.width, height: canvas.height },
        );
        if region[2] <= 0 || region[3] <= 0 || place.width <= 0 || place.height <= 0 {
            return;
        }
        for y in area.y..area.bottom() {
            let v = region[1] + (y - place.y) * region[3] / place.height;
            for x in area.x..area.right() {
                let u = region[0] + (x - place.x) * region[2] / place.width;
                if u < 0 || v < 0 || u >= image.width || v >= image.height {
                    continue;
                }
                let texel = image.pixels[(v * image.width + u) as usize];
                canvas.put(x, y, area, texel);
            }
        }
    }

    /// A skin piece stretched over a rectangle by its borders: corners whole, edges and middle
    /// stretched.
    pub fn piece(&self, canvas: &mut Canvas, piece: &Piece, rect: Rect, clip: Rect) {
        let Some(image) = self.art.image(&piece.path) else { return };
        let region =
            if piece.region[2] > 0 { piece.region } else { [0, 0, image.width, image.height] };
        let Some([left, top, right, bottom]) = piece.borders else {
            self.blit(canvas, &image, region, rect, clip);
            return;
        };
        let source_x =
            [region[0], region[0] + left, region[0] + region[2] - right, region[0] + region[2]];
        let source_y =
            [region[1], region[1] + top, region[1] + region[3] - bottom, region[1] + region[3]];
        let target_x = [rect.x, rect.x + left, rect.right() - right, rect.right()];
        let target_y = [rect.y, rect.y + top, rect.bottom() - bottom, rect.bottom()];
        for row in 0..3 {
            for column in 0..3 {
                if row == 1 && column == 1 && piece.skip_center {
                    continue;
                }
                let source = [
                    source_x[column],
                    source_y[row],
                    source_x[column + 1] - source_x[column],
                    source_y[row + 1] - source_y[row],
                ];
                let place = Rect {
                    x: target_x[column],
                    y: target_y[row],
                    width: target_x[column + 1] - target_x[column],
                    height: target_y[row + 1] - target_y[row],
                };
                self.blit(canvas, &image, source, place, clip);
            }
        }
    }

    /// Text in a font and colour, aligned in a rectangle, one line.
    pub fn text(
        &self,
        canvas: &mut Canvas,
        spec: &FontSpec,
        text: &str,
        colour: u32,
        (rect, clip): (Rect, Rect),
        align: (Align, Align),
    ) {
        let Some(bytes) = self.art.font_bytes(spec) else { return };
        let Ok(font) = Font::parse(&bytes) else { return };
        #[allow(clippy::cast_precision_loss, reason = "a font size")]
        let pixels = spec.pixels() as f32;
        let fixed = self.art.fixed_advance(spec, pixels);
        let width = Art::text_width(&font, pixels, text, fixed);
        let missing = self.art.missing_face(spec);
        let (height, ascent) = Art::metrics_of(&font, pixels, missing.as_deref());
        let x = match align.0 {
            Align::Start => rect.x,
            Align::Center => rect.x + (rect.width - width) / 2,
            Align::End => rect.right() - width,
        };
        let y = match align.1 {
            Align::Start => rect.y,
            Align::Center => rect.y + (rect.height - height) / 2,
            Align::End => rect.bottom() - height,
        };
        let area = intersect(clip, rect);
        if area.width <= 0 || area.height <= 0 {
            return;
        }
        assert!(area.right() <= clip.right() && area.bottom() <= clip.bottom(), "clipped");
        let line = Line { pen: x, baseline: y + ascent, ascent, fixed };
        if !self.clear_text(canvas, (&font, spec.pixels()), text, colour, area, &line) {
            self.grey_text(canvas, (&font, pixels), text, colour, area, &line);
        }
    }

    /// Text as Windows draws it with ClearType, which the original's lobby gets because
    /// `WONAPI::MSFont` asks for no quality of its own (007ba0d0): each of a pixel's colours
    /// covered by itself, red leftmost. False, with nothing drawn, when the font cannot be
    /// hinted at this size.
    fn clear_text(
        &self,
        canvas: &mut Canvas,
        (font, pixels): (&Font<'_>, i32),
        text: &str,
        colour: u32,
        area: Rect,
        line: &Line,
    ) -> bool {
        let Ok(size) = u32::try_from(pixels) else { return false };
        assert!(area.width > 0 && area.height > 0, "somewhere to draw");
        assert!(line.ascent >= 0, "a line above its baseline");
        // A cell reaches an em left of the pen and past the glyph, and below the line.
        let (left, top) = (pixels / 2 + 2, line.ascent);
        let (wide, high) = (pixels * 2 + 4, line.ascent + pixels / 2 + 2);
        let cell = (wide.unsigned_abs(), high.unsigned_abs());
        let mut scratch = self.art.scratch.borrow_mut();
        let mut levels = vec![[0u8; 3]; (area.width * area.height) as usize];
        let mut pen = line.pen;
        #[allow(clippy::cast_precision_loss, reason = "a font size")]
        let advances = font.advances(pixels as f32);
        for c in text.chars().take(1024) {
            let glyph = font.glyph(c);
            let drawn =
                view::font::draw_thirds(font, (glyph, size), (left, top), cell, &mut scratch);
            let Some(drawn) = drawn else { return false };
            let rows = scratch.coverage.chunks_exact(cell.0 as usize * 6).take(cell.1 as usize);
            for (y, row) in (line.baseline - top..).zip(rows).filter(|_| drawn) {
                for (x, thirds) in (pen - left..).zip(row[..cell.0 as usize * 3].chunks_exact(3)) {
                    if !area.contains((x, y)) {
                        continue;
                    }
                    let at = ((y - area.y) * area.width + x - area.x) as usize;
                    for (level, third) in levels[at].iter_mut().zip(thirds) {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let sixths = (third * 6.0 + 0.5) as u8;
                        *level = (*level).max(sixths);
                    }
                }
            }
            #[allow(clippy::cast_possible_truncation, reason = "a glyph's advance")]
            let whole = line.fixed.unwrap_or(advances.of(glyph).round() as i32);
            pen += whole;
        }
        for (n, levels) in (0i32..).zip(&levels) {
            if *levels != [0; 3] {
                let place = (area.x + n % area.width, area.y + n / area.width);
                canvas.put_thirds(place, area, colour, *levels);
            }
        }
        assert!(pen >= line.pen, "text goes rightwards");
        true
    }

    /// Text in shades of its colour, for a font ClearType cannot draw.
    fn grey_text(
        &self,
        canvas: &mut Canvas,
        (font, pixels): (&Font<'_>, f32),
        text: &str,
        colour: u32,
        area: Rect,
        line: &Line,
    ) {
        assert!(area.width > 0 && area.height > 0, "somewhere to draw");
        assert!(pixels > 0.0, "a size");
        let mut layer = vec![0u32; (area.width * area.height) as usize];
        // Draw onto black and use the result as coverage, so the canvas behind is kept.
        let mut frame = Frame::new(area.width as u32, area.height as u32, &mut layer);
        let mut scratch = self.art.scratch.borrow_mut();
        let mut pen = (line.pen - area.x) as f32;
        let baseline = (line.baseline - area.y) as f32;
        for c in text.chars().take(1024) {
            let glyph = font.glyph(c);
            let mut piece = [0u8; 4];
            view::font::draw_text(
                font,
                c.encode_utf8(&mut piece),
                (pixels, 0xffffff),
                (pen, baseline),
                &mut frame,
                &mut scratch,
            );
            #[allow(clippy::cast_precision_loss, reason = "a glyph's advance")]
            let advance = line.fixed.map_or_else(
                || font.advances(pixels).of(glyph).round(),
                |whole| f32::from(i16::try_from(whole).unwrap_or(0)),
            );
            pen += advance;
        }
        for row in 0..area.height {
            for column in 0..area.width {
                let cover = layer[(row * area.width + column) as usize] & 0xff;
                if cover > 0 {
                    canvas.put(
                        area.x + column,
                        area.y + row,
                        area,
                        (cover << 24) | (colour & 0xff_ffff),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::controls::{CHOOSER_SIDE, STANDARD_COLOURS};
    use super::{Art, Canvas, Image, Painter, decode, intersect, jpeg_size};
    use super::{Build, Files, FontSpec, Measure, Rect};
    use std::collections::BTreeMap;

    /// Eight pixels a character, a line as tall as its font plus three.
    struct Fixed;

    impl Measure for Fixed {
        fn width(&self, _: &FontSpec, text: &str) -> i32 {
            8 * i32::try_from(text.chars().count()).unwrap()
        }
        fn height(&self, font: &FontSpec) -> i32 {
            font.pixels() + 3
        }
        fn image_size(&self, _: &str) -> Option<(i32, i32)> {
            None
        }
    }

    struct Memory(BTreeMap<String, Vec<u8>>);

    impl Files for Memory {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            self.0.get(path).cloned()
        }
    }

    fn files(script: &str) -> Memory {
        Memory(BTreeMap::from([("main.cfg".to_owned(), script.as_bytes().to_vec())]))
    }

    fn everywhere() -> Rect {
        Rect { x: 0, y: 0, width: 1000, height: 1000 }
    }

    /// A JPEG's start, an application segment and a start of frame of the given size: enough
    /// for the size to be read, and nothing to decode.
    fn jpeg_header(width: u16, height: u16) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x12, 0x34];
        bytes.extend_from_slice(&[0xff, 0xc0, 0x00, 0x11, 0x08]);
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes
    }

    /// A rectangle intersects another as the overlap, and not at all as an empty one.
    #[test]
    fn rectangles_intersect() {
        let a = Rect { x: 0, y: 0, width: 10, height: 10 };
        let b = Rect { x: 6, y: 4, width: 10, height: 3 };
        assert_eq!(intersect(a, b), Rect { x: 6, y: 4, width: 4, height: 3 });
        let far = Rect { x: 20, y: 20, width: 5, height: 5 };
        let none = intersect(a, far);
        assert_eq!((none.width, none.height), (0, 0));
    }

    /// A canvas fills inside its bounds and the clip only, with the alpha byte dropped; a
    /// single opaque pixel obeys both too, and a pixel with alpha blends over what is there.
    #[test]
    fn a_canvas_obeys_its_bounds_and_the_clip() {
        let mut canvas = Canvas::new(4, 3);
        let whole = Rect { x: -2, y: -2, width: 20, height: 20 };
        let clip = Rect { x: 1, y: 1, width: 2, height: 5 };
        canvas.fill(whole, clip, 0xff12_3456);
        let at = |x: i32, y: i32| canvas.pixels[(y * 4 + x) as usize];
        assert_eq!((at(1, 1), at(2, 2)), (0x12_3456, 0x12_3456), "inside clip and canvas");
        assert_eq!((at(0, 1), at(3, 1), at(1, 0)), (0, 0, 0), "outside the clip");
        canvas.put_opaque(0, 0, whole, 0xffaa_bbcc);
        canvas.put_opaque(9, 9, whole, 1);
        canvas.put_opaque(3, 2, clip, 0x00ff_ffff);
        assert_eq!(canvas.pixels[0], 0xaa_bbcc, "alpha dropped");
        assert_eq!(canvas.pixels[11], 0, "outside the clip");
        canvas.put(0, 0, whole, 0x80ff_ffff);
        assert_eq!(canvas.pixels[0], view::interface::blend_over(0xaa_bbcc, 0xff_ffff, 0x80));
        canvas.put(0, 0, clip, 0xffff_ffff);
        assert_ne!(canvas.pixels[0], 0xff_ffff, "clipped out");
        let empty = Rect { x: 0, y: 0, width: 0, height: 0 };
        canvas.fill(empty, whole, 5);
    }

    /// A JPEG's size comes from the first start of frame after its other segments, whatever
    /// is in them; a file that is cut, or has no start of frame, or is not a JPEG, has none;
    /// and data that does not decode gives no image, though the size still reads.
    #[test]
    fn a_jpegs_size_is_read_from_its_frame_header() {
        assert_eq!(jpeg_size(&jpeg_header(0x456, 0x123)), Some((0x456, 0x123)));
        let header = jpeg_header(30, 20);
        assert_eq!(jpeg_size(&header[..header.len() - 3]), None, "cut short");
        assert_eq!(jpeg_size(&header[..8]), None, "no frame");
        assert_eq!(jpeg_size(&[0xff, 0xd8, 0x00, 0x00, 0x00, 0x04]), None, "not a marker");
        assert!(decode("a.jpg", &header).is_none(), "nothing to decode");
        assert!(decode("a.png", b"not a png").is_none());
        let found = Memory(BTreeMap::from([("pic.jpg".to_owned(), header)]));
        let art = Art::new(&found);
        assert!(art.image("pic.jpg").is_none());
        assert!(art.image("PIC.JPG").is_none(), "cached by its lower-case path");
        assert_eq!(art.image_size("pic.jpg"), Some((30, 20)), "the layout still has a size");
        assert_eq!(art.image_size("missing.jpg"), None);
    }

    /// The painter's colours: a value is itself, `0x80000000 | n` is standard colour `n` of
    /// the scheme (the text's for one past the table), and a scheme name falls back to
    /// Windows' defaults when the script did not set it.
    #[test]
    fn scheme_colours_resolve_with_defaults() {
        let found = files("");
        let mut build = Build::new(&found, &Fixed);
        build.run_file("main.cfg").unwrap();
        build.scheme.insert("3dface".to_owned(), 0xd4_d0c8);
        let art = Art::new(&found);
        let painter =
            Painter { build: &build, art: &art, states: BTreeMap::new(), colours: [0; 16] };
        assert_eq!(painter.resolve(0x12_3456), 0x12_3456);
        assert_eq!(painter.resolve(0x8000_0000 | 2), 0xff_ffff, "3dhilight");
        assert_eq!(painter.resolve(0x8000_0000 | 3), 0xac_a899, "3dshadow");
        assert_eq!(painter.resolve(0x8000_0000 | 1), 0xd4_d0c8, "3dface, as the scheme sets it");
        assert_eq!(painter.resolve(0x8000_0000 | 99), 0xff_ffff, "past the table: text");
        assert_eq!(painter.scheme_colour("hilight"), 0x31_6ac5);
        assert_eq!(painter.scheme_colour("no such colour"), 0);
        assert_eq!(STANDARD_COLOURS[14], "text");
        assert_eq!(CHOOSER_SIDE, 120);
    }

    /// A stretched background from its kept texels leaves what blitting the image over
    /// the rectangle does: grown and shrunk, cut by the clip and the canvas's edges, its texels
    /// opaque or not, and drawn again at a size it was kept at, or another.
    #[test]
    fn a_stretched_background_is_its_image_blitted() {
        let found = files("");
        let build = Build::new(&found, &Fixed);
        let art = Art::new(&found);
        for (path, alpha) in [("solid", 0xffu32), ("clear", 0x80)] {
            let texel = |i: u32| ((if i % 3 == 0 { alpha } else { 0xff }) << 24) | (i * 0x03_0507);
            let image = Image { width: 7, height: 5, pixels: (0..35).map(texel).collect() };
            art.images.borrow_mut().insert(path.to_owned(), Some(image));
        }
        let painter =
            Painter { build: &build, art: &art, states: BTreeMap::new(), colours: [0; 16] };
        let place = |x, y, width, height| Rect { x, y, width, height };
        for path in ["solid", "clear"] {
            let image = art.image(path).unwrap();
            for (rect, clip) in [
                (place(0, 0, 20, 12), everywhere()),
                (place(0, 0, 20, 12), place(3, 2, 9, 4)),
                (place(-4, -3, 33, 21), everywhere()),
                (place(5, 4, 3, 2), everywhere()),
                (place(30, 4, 3, 2), everywhere()),
            ] {
                let mut canvases = [Canvas::new(20, 12), Canvas::new(20, 12)];
                for canvas in &mut canvases {
                    canvas.fill(everywhere(), everywhere(), 0x40_8020);
                }
                let [kept, blitted] = &mut canvases;
                painter.stretched(kept, path, rect, clip);
                painter.blit(blitted, &image, [0, 0, 7, 5], rect, clip);
                assert_eq!(kept.pixels, blitted.pixels, "{path} {rect:?} {clip:?}");
            }
        }
    }

    /// Text wraps at spaces into lines no wider than the width, a word wider than the width
    /// standing alone on its line, and nothing makes no lines.
    #[test]
    fn words_wrap_into_lines() {
        let found = files("");
        let mut build = Build::new(&found, &Fixed);
        build.run_file("main.cfg").unwrap();
        let art = Art::new(&found);
        let painter =
            Painter { build: &build, art: &art, states: BTreeMap::new(), colours: [0; 16] };
        let font = build.font(build.root, "");
        assert_eq!(painter.wrap(&font, "aa bb cc dd", 40), ["aa bb", "cc dd"], "40 holds five");
        assert_eq!(painter.wrap(&font, "aa bb cc dd", 39), ["aa", "bb", "cc", "dd"]);
        assert_eq!(painter.wrap(&font, "abcdefghijkl mn", 40), ["abcdefghijkl", "mn"]);
        assert!(painter.wrap(&font, "", 40).is_empty());
    }

    /// A screen draws from its script: a container's background, its added children in order
    /// over it, each clipped to its container, a hidden child not at all, and a child not
    /// added (not shown) not at all; solid and outlined rectangles, the 3D rectangle's raised
    /// and sunken edges, the colour button's swatch and the 3D frame in the scheme's colours.
    #[test]
    fn a_screen_draws_its_components() {
        let script = "Container Screen {\n\
            Size: 20,12; Background: Color, 102030\n\
            RectangleComponent Solid { Size: 6,4; Left: 1; Top: 1; SolidColor: ff0000; \
            OutlineColor: 00ff00 }\n\
            RectangleComponent3D Raised { Size: 4,4; Left: 8; Top: 1; Up: true }\n\
            RectangleComponent3D Sunk { Size: 4,4; Left: 13; Top: 1; Up: false }\n\
            RectangleComponent Hidden { Size: 4,4; Left: 0; Top: 7; SolidColor: ffffff; \
            SetVisible: no }\n\
            RectangleComponent Loose { Size: 4,4; Left: 5; Top: 7; SolidColor: ffffff }\n\
            RectangleComponent Wide { Size: 40,2; Left: 10; Top: 9; SolidColor: 0000ff }\n\
            EELobbyColorButton Swatch { Size: 8,8; Left: 12; Top: 5; SelItem: 40 }\n\
            Add: Solid, Raised, Sunk, Hidden, Wide, Swatch }\n";
        let found = files(script);
        let mut build = Build::new(&found, &Fixed);
        build.run_file("main.cfg").unwrap();
        assert!(build.notes.is_empty(), "{:?}", build.notes);
        let art = Art::new(&found);
        let mut colours = [0u32; 16];
        colours[15] = 0x77_8899;
        let painter = Painter { build: &build, art: &art, states: BTreeMap::new(), colours };
        let screen = build.tree.child(build.root, "Screen").unwrap();
        let mut canvas = Canvas::new(20, 12);
        painter.draw(&mut canvas, screen, (0, 0), everywhere());
        let at = |x: i32, y: i32| canvas.pixels[(y * 20 + x) as usize];
        assert_eq!(at(19, 0), 0x10_2030, "the background");
        assert_eq!(
            (at(3, 3), at(1, 1), at(6, 4)),
            (0xff0000, 0x00ff00, 0x00ff00),
            "solid, outlined"
        );
        assert_eq!((at(9, 1), at(8, 2)), (0xff_ffff, 0xff_ffff), "raised: light top and left");
        assert_eq!((at(10, 4), at(11, 3)), (0xac_a899, 0xac_a899), "and shadow bottom and right");
        assert_eq!((at(14, 1), at(13, 2)), (0xac_a899, 0xac_a899), "sunken: shadow top and left");
        assert_eq!((at(15, 4), at(16, 3)), (0xff_ffff, 0xff_ffff), "and light bottom and right");
        assert_eq!(at(1, 8), 0x10_2030, "a hidden component is not drawn");
        assert_eq!(at(6, 8), 0x10_2030, "nor one that was not added");
        assert_eq!((at(10, 9), at(11, 10)), (0x00_00ff, 0x00_00ff), "clipped at the screen's edge");
        assert_eq!(at(19, 10), 0x71_6f64, "under the swatch's frame, dark at its right");
        assert_eq!(at(15, 8), 0x77_8899, "the swatch's colour, the last for an index past 15");
        assert_eq!(at(14, 5), 0xff_ffff, "in its raised frame");
    }

    /// The room's picture is at its own size on a screen it was drawn for, and fills the room
    /// past 1024, though the base script has no `Stretch:`.
    #[test]
    fn the_rooms_picture_fills_a_wide_room() {
        for (width, far) in [(1000, 0), (1100, 0x12_3456)] {
            let script = format!(
                "Container Screen {{ Size: {width},8\n ImageComponent GameBackground \
                 {{ Image: \"room.jpg\"; Size: {width},8 }}\n Add: GameBackground }}\n"
            );
            let found = files(&script);
            let mut build = Build::new(&found, &Fixed);
            build.run_file("main.cfg").unwrap();
            let screen = build.tree.child(build.root, "Screen").unwrap();
            let back = build.tree.find(screen, "GameBackground").unwrap();
            let art = Art::new(&found);
            let image = Image { width: 4, height: 4, pixels: vec![0xff12_3456; 16] };
            let path = build.tree.node(back).props.image.clone();
            art.images.borrow_mut().insert(path, Some(image));
            let painter =
                Painter { build: &build, art: &art, states: BTreeMap::new(), colours: [0; 16] };
            let mut canvas = Canvas::new(width, 8);
            painter.draw(&mut canvas, screen, (0, 0), everywhere());
            assert_eq!(canvas.pixels[0], 0x12_3456, "the picture at its corner");
            assert_eq!(canvas.pixels[5], far, "{width}");
        }
    }

    /// A tab control draws only its current page, found through its page area (large enough
    /// for a page inside its margins of 5).
    #[test]
    fn a_tab_control_shows_only_its_current_page() {
        let script = "Container Screen {\n\
            WONTabCtrl Tabs { Size: 50,50\n\
              WONTabButton T1 { Text: \"a\" }\n\
              WONTabButton T2 { Text: \"b\" }\n\
              RectangleComponent P1 { Size: 30,10; SolidColor: ff0000 }\n\
              RectangleComponent P2 { Size: 30,10; SolidColor: 0000ff }\n\
              AddTab: T1, P1; AddTab: T2, P2 }\n\
            Add: Tabs }\n";
        let found = files(script);
        let mut build = Build::new(&found, &Fixed);
        build.run_file("main.cfg").unwrap();
        let screen = build.tree.child(build.root, "Screen").unwrap();
        let tabs = build.tree.child(screen, "Tabs").unwrap();
        let area = build.tree.node(tabs).props.parts[0].unwrap();
        let page = build.tree.node(area).added.clone();
        assert_eq!(page.len(), 2, "both pages are in the area");
        let art = Art::new(&found);
        let draw_page = |build: &Build<'_>| {
            let painter = Painter { build, art: &art, states: BTreeMap::new(), colours: [0; 16] };
            let mut canvas = Canvas::new(60, 60);
            painter.draw(&mut canvas, screen, (0, 0), everywhere());
            canvas.pixels
        };
        let first = draw_page(&build);
        assert!(first.contains(&0xff0000) && !first.contains(&0x0000ff), "the first page");
        build.tree.node_mut(tabs).props.current_tab = 1;
        let second = draw_page(&build);
        assert!(second.contains(&0x0000ff) && !second.contains(&0xff0000), "the second");
    }

    /// The tab bar holds the tabs side by side at its top, `TabOverlap` closer than their width;
    /// a tab not chosen is drawn `TabHorzOffset` right and `TabVertOffset` down and cut at the
    /// bar's height less the bar overlap and that offset, the chosen one at its own place at full
    /// height; the page area starts a tab's height less the bar overlap down
    /// (`FUN_006f33e0`, `FUN_006f3fc0`, `FUN_006f3f00`; `original-lan-*.png`: with 140 by 70
    /// tabs, overlap 4, bar overlap 1, offsets 2 and 4, the chosen tab starts 4 higher and 2
    /// further left than the rest and the page area starts at 69).
    #[test]
    fn the_chosen_tab_is_raised_out_of_the_tab_bar() {
        let script = "Container Screen {\n\
            WONTabCtrl Tabs { TabOverlap: 4; TabVertOffset: 4; TabBarOverlap: 1\n\
              WONTabButton T1 { SizeAtLeast: 140,70 }\n\
              WONTabButton T2 { SizeAtLeast: 140,70 }\n\
              Container P1 { Size: 30,10 }\n\
              Container P2 { Size: 30,10 }\n\
              AddTab: T1, P1; AddTab: T2, P2 }\n\
            Add: Tabs }\n";
        let found = files(script);
        let mut build = Build::new(&found, &Fixed);
        build.run_file("main.cfg").unwrap();
        let screen = build.tree.child(build.root, "Screen").unwrap();
        let tabs = build.tree.child(screen, "Tabs").unwrap();
        let [first, second] =
            [build.tree.child(tabs, "T1").unwrap(), build.tree.child(tabs, "T2").unwrap()];
        assert_eq!(build.tree.node(second).rect.x, 136, "overlapping by 4");
        assert_eq!(build.tree.tab_shift(tabs, first), Some((0, 0, 70)), "chosen: raised, whole");
        assert_eq!(build.tree.tab_shift(tabs, second), Some((2, 4, 65)), "not chosen: cut");
        let area = build.tree.node(tabs).props.parts[0].unwrap();
        assert_eq!(build.tree.node(area).rect.y, 69, "a tab's height less the bar overlap");
        build.tree.node_mut(tabs).props.current_tab = 1;
        assert_eq!(build.tree.tab_shift(tabs, second), Some((0, 0, 70)));
        assert_eq!(build.tree.tab_shift(tabs, first), Some((2, 4, 65)));
        assert_eq!(build.tree.tab_shift(tabs, area), None, "only tabs");
    }

    /// The mixes GDI drew with ClearType (the PC's own pictures, 2026-12-20): white on black,
    /// grey on black, white on grey and black on white, each at every level.
    #[test]
    fn cleartype_mixes_as_windows_does() {
        let gamma = super::Gamma::shared();
        let drawn = [
            ((0, 255), [0, 58, 102, 144, 182, 219, 255]),
            ((0, 153), [0, 34, 61, 86, 109, 131, 153]),
            ((128, 255), [128, 151, 173, 194, 214, 235, 255]),
            ((255, 0), [255, 219, 182, 144, 102, 58, 0]),
        ];
        for ((paper, ink), levels) in drawn {
            let mixed = [0, 1, 2, 3, 4, 5, 6].map(|sixths| gamma.mix(paper, ink, sixths));
            assert_eq!(mixed, levels, "{ink} over {paper}");
        }
    }
}

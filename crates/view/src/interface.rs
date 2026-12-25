//! Drawing the interface's backgrounds (`notes/interface.md` 3) into a `0x00RRGGBB` frame.
//!
//! A background draws a region of a texture into its rectangle: once, scaled to fit (a bitmap
//! background, type 0), or once per cell of a grid of columns × rows (a stretched tiled
//! background, type 5), each cell drawn as the engine's `DrawTiledBackground` places it. Texels
//! are sampled at the nearest one; with alpha, they blend over the frame by their alpha,
//! otherwise they replace it.
//!
//! A frame is drawn in one of two ways. In software, every primitive writes the frame's pixels.
//! With a GPU, a frame carries a recorder ([`Quads`]) and every primitive hands it a textured
//! quad instead (a picture's region, a solid rectangle, a glyph, a cached image), with the
//! texture coordinates at its corners worked out by the same arithmetic that picks the texel
//! of each pixel in software, so that the GPU samples the texels software would write. The
//! recorder keeps pictures, glyphs and images as textures, uploaded once or when they change.

use crate::font::Coverage;
use crate::layout::Rectangle;

/// A texture's pixels, `0xAARRGGBB`, top row first.
#[derive(Clone, Copy, Debug)]
pub struct Picture<'a> {
    pub width: u32,
    pub height: u32,
    pub texels: &'a [u32],
}

/// How a quad meets the pixels under it: its texels replace them; blend over them by their
/// alpha; or replace them where their alpha is above a threshold and leave them elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Replace,
    Blend,
    Above(u8),
}

/// A picture's texels laid on whole pixels: pixels `x0..x1` across and `y0..y1` down
/// (`pixels`, in that order), and the texel coordinates (in texels, from the picture's top left)
/// the mapping gives the pixels at three corners: `(x0, y0)`, `(x1, y0)` and `(x0, y1)`. The
/// mapping is affine, so three corners give it; the pixel at `(x, y)` takes the texel under the
/// mapping's value there, as software takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub pixels: [u32; 4],
    pub corners: [[f32; 2]; 3],
    pub mode: Mode,
    /// The arithmetic software takes each pixel's texel by, where it has one ([`blit_oriented`]):
    /// a recorder that repeats it picks the texel software does even where a pixel's centre falls
    /// on a texel's edge, which the corners' mapping, rounded otherwise, may put on either side.
    pub mapping: Option<Mapping>,
}

/// How [`blit_oriented`] maps a pixel to texel coordinates: the target's left, top, width and
/// height, the region's left and top and its span across and down, and the orientation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapping {
    pub target: [f32; 4],
    pub source: [f32; 4],
    pub orientation: Orientation,
}

impl Mapping {
    /// The texel coordinates of the pixel at `(x, y)`: its centre's place across the target,
    /// turned and mirrored, into the region. Affine in `x` and `y`.
    pub fn texel(&self, x: f32, y: f32) -> [f32; 2] {
        let [left, top, width, height] = self.target;
        let [source_left, source_top, span_x, span_y] = self.source;
        let (across, down) = ((x + 0.5 - left) / width, (y + 0.5 - top) / height);
        let orientation = self.orientation;
        let (mut a, mut b) = if orientation.transpose { (down, across) } else { (across, down) };
        if orientation.flip_x {
            a = 1.0 - a;
        }
        if orientation.flip_y {
            b = 1.0 - b;
        }
        [source_left + a * span_x, source_top + b * span_y]
    }
}

/// A rasterized glyph's identity: which font (where its bytes live), which glyph, at what size
/// (`f32` bits) and with the pen's offset into its cell (`f32` bits), and whether its colour
/// is dark, which Windows smooths otherwise: its coverage is a function of these alone
/// (`font::draw_text`), and of the columns of its cell kept when text is clipped
/// at a pixel (`columns`, `u32::MAX` for the whole cell; `font::draw_text_clipped`), and of the
/// first column, first row and end row kept when text is clipped to a rectangle (`window`,
/// `[0, 0, u32::MAX]` for the whole cell; `font::draw_text_within`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Glyph {
    pub font: u64,
    pub glyph: u16,
    pub size: u32,
    pub offset: u32,
    pub dark: bool,
    pub columns: u32,
    pub window: [u32; 3],
}

/// A glyph's [`Glyph::window`] when nothing but its right is clipped.
pub const WHOLE_WINDOW: [u32; 3] = [0, 0, u32::MAX];

/// An image drawn in software and placed as a whole: its identity and the version of its
/// contents. A recorder keeps the newest version of each and draws it again while the version
/// holds, so the caller draws the image only when it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Snapshot {
    pub id: u64,
    pub version: u64,
}

/// One thing the interface draws, as a GPU frame records it (see [`Quads`]). Colours are
/// `0x00RRGGBB`; alphas run 0 to 255.
#[derive(Clone, Copy, Debug)]
pub enum Primitive<'a> {
    /// A picture's texels laid on pixels as the sprite says.
    Sprite(Picture<'a>, Sprite),
    /// The same, faded over what is under it at an alpha (0 to 255): what the sprite would
    /// leave, laid at that alpha over the pixels before it (a blinking button's fade).
    Faded(Picture<'a>, Sprite, u32),
    /// Pixels `x0..x1 × y0..y1` in a colour at an alpha (255 replaces).
    Rectangle { pixels: [u32; 4], colour: u32, alpha: u32 },
    /// A glyph, its cell's top left at `at`, in `colour`: with its coverage, rasterized to keep;
    /// without, one the recorder may hold.
    Glyph { glyph: Glyph, at: (i64, i64), colour: u32, cover: Option<&'a Coverage<'a>> },
    /// A snapshot's image at `at`: with its pixels and how they meet the frame, to keep;
    /// without, the version the recorder may hold.
    Image { snapshot: Snapshot, at: (i32, i32), picture: Option<(Picture<'a>, Mode)> },
}

/// What a GPU frame records the interface into, in drawing order, instead of writing pixels.
pub trait Quads {
    /// Records `primitive`. False, recording nothing, for a glyph or image given without its
    /// contents that the recorder does not hold: the caller then gives them.
    fn record(&mut self, primitive: Primitive<'_>) -> bool;
}

/// A frame to draw into: its size and `0x00RRGGBB` pixels, top row first; or, with `quads`, the
/// recorder a GPU frame records into, the pixels then left alone.
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: &'a mut [u32],
    pub quads: Option<&'a mut dyn Quads>,
}

impl core::fmt::Debug for Frame<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        assert!(self.pixels.len() as u64 <= u64::from(self.width) * u64::from(self.height));
        assert!(self.width <= 1 << 16 && self.height <= 1 << 16, "a bounded frame");
        f.debug_struct("Frame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("recorded", &self.quads.is_some())
            .finish()
    }
}

impl<'a> Frame<'a> {
    /// A software frame: its pixels written.
    pub fn new(width: u32, height: u32, pixels: &'a mut [u32]) -> Frame<'a> {
        assert_eq!(pixels.len() as u64, u64::from(width) * u64::from(height), "a whole frame");
        let frame = Frame { width, height, pixels, quads: None };
        assert!(frame.quads.is_none(), "drawn in software");
        frame
    }

    /// The recorder, with a GPU.
    pub fn quads(&mut self) -> Option<&mut dyn Quads> {
        assert_eq!(self.pixels.len() as u64, u64::from(self.width) * u64::from(self.height));
        assert!(self.width <= 1 << 16 && self.height <= 1 << 16, "a bounded frame");
        match &mut self.quads {
            Some(quads) => Some(&mut **quads),
            None => None,
        }
    }
}

/// Where the interface draws, before its size is known: a frame's pixels, and with a GPU the
/// recorder (see [`Frame`]). It reads as the pixels, so software drawing indexes it directly.
pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub quads: Option<&'a mut dyn Quads>,
}

impl core::fmt::Debug for Canvas<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        assert!(self.pixels.len() < 1 << 30, "a frame's pixels");
        assert!(self.quads.is_some() || !self.pixels.is_empty(), "pixels to write in software");
        f.debug_struct("Canvas")
            .field("pixels", &self.pixels.len())
            .field("recorded", &self.quads.is_some())
            .finish()
    }
}

impl<'a> Canvas<'a> {
    /// Pixels drawn in software.
    pub fn new(pixels: &'a mut [u32]) -> Canvas<'a> {
        let canvas = Canvas { pixels, quads: None };
        assert!(canvas.quads.is_none(), "drawn in software");
        assert!(canvas.pixels.len() < 1 << 30, "a frame's pixels");
        canvas
    }

    /// The canvas as a `width × height` frame.
    pub fn frame(&mut self, width: u32, height: u32) -> Frame<'_> {
        assert_eq!(self.pixels.len() as u64, u64::from(width) * u64::from(height), "its size");
        let quads: Option<&mut dyn Quads> = match &mut self.quads {
            Some(quads) => Some(&mut **quads),
            None => None,
        };
        let frame = Frame { width, height, pixels: &mut *self.pixels, quads };
        assert_eq!(frame.pixels.len() as u64, u64::from(width) * u64::from(height));
        frame
    }

    /// The canvas borrowed again, for a callee.
    pub fn reborrow(&mut self) -> Canvas<'_> {
        let quads: Option<&mut dyn Quads> = match &mut self.quads {
            Some(quads) => Some(&mut **quads),
            None => None,
        };
        let canvas = Canvas { pixels: &mut *self.pixels, quads };
        assert!(canvas.pixels.len() < 1 << 30, "a frame's pixels");
        assert!(canvas.quads.is_some() || !canvas.pixels.is_empty(), "pixels to write");
        canvas
    }
}

impl core::ops::Deref for Canvas<'_> {
    type Target = [u32];
    fn deref(&self) -> &[u32] {
        assert!(self.pixels.len() < 1 << 30, "a frame's pixels");
        assert!(self.quads.is_some() || !self.pixels.is_empty(), "pixels to write in software");
        self.pixels
    }
}

impl core::ops::DerefMut for Canvas<'_> {
    fn deref_mut(&mut self) -> &mut [u32] {
        assert!(self.pixels.len() < 1 << 30, "a frame's pixels");
        assert!(self.quads.is_some() || !self.pixels.is_empty(), "pixels to write in software");
        self.pixels
    }
}

/// The pixels `left..right × top..bottom` of `rectangle` clipped to a `width × height` frame,
/// each edge truncated as software truncates it.
pub fn clipped(rectangle: Rectangle, (width, height): (u32, u32)) -> [u32; 4] {
    #[allow(clippy::cast_precision_loss, reason = "small frames")]
    let (most_x, most_y) = (width as f32, height as f32);
    let clamp = |v: f32, most: f32| v.max(0.0).min(most);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let pixels = [
        clamp(rectangle.left, most_x) as u32,
        clamp(rectangle.top, most_y) as u32,
        clamp(rectangle.right, most_x) as u32,
        clamp(rectangle.bottom, most_y) as u32,
    ];
    assert!(pixels[2] <= width && pixels[3] <= height, "inside the frame");
    assert!(pixels[0] <= width && pixels[1] <= height, "inside the frame");
    pixels
}

/// One channel of a blend: `source` over `target` at `alpha` (0 to 255), rounded as the
/// engine's 8-bit blends round.
pub fn mix(source: u32, target: u32, alpha: u32) -> u32 {
    assert!(source <= 255 && target <= 255, "bytes");
    assert!(alpha <= 255, "an 8-bit alpha");
    let mixed = (source * alpha + target * (255 - alpha) + 127) / 255;
    assert!(mixed <= source.max(target), "no brighter than the brighter");
    assert!(mixed >= source.min(target), "no darker than the darker");
    mixed
}

/// `colour` (`0x00RRGGBB`) blended over `pixel` (`0x00RRGGBB`) at `alpha`.
pub fn blend_over(pixel: u32, colour: u32, alpha: u32) -> u32 {
    let channel = |shift: u32| mix((colour >> shift) & 0xff, (pixel >> shift) & 0xff, alpha);
    let blended = channel(16) << 16 | channel(8) << 8 | channel(0);
    assert!(colour >> 24 == 0, "a colour without alpha");
    assert!(blended >> 24 == 0, "frames carry no alpha");
    assert!(alpha != 255 || blended == colour, "an opaque blend replaces");
    assert!(alpha != 0 || blended == pixel, "a clear one leaves the pixel");
    blended
}

/// Cells one background draws at most.
pub const CELLS_MAX: u32 = 64 * 64;

/// One texel over one pixel: replaced, or blended by the texel's alpha.
fn over(pixel: u32, texel: u32, alpha: bool) -> u32 {
    if !alpha {
        return texel & 0x00ff_ffff;
    }
    let a = texel >> 24;
    let blended = blend_over(pixel, texel & 0x00ff_ffff, a);
    assert!(blended >> 24 == 0, "frames carry no alpha");
    assert!(a != 0 || blended == pixel, "a clear texel leaves the pixel");
    assert!(a != 255 || blended == texel & 0x00ff_ffff, "opaque texels replace");
    blended
}

/// How a region is laid onto its target: mirrored across, mirrored down, and with its axes
/// swapped (so a vertical strip runs horizontally), applied in that order to the target's
/// position before the region is sampled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Orientation {
    pub flip_x: bool,
    pub flip_y: bool,
    pub transpose: bool,
}

/// Draws the `source` region of `picture` scaled into `target` (both in pixels; right and
/// bottom exclusive), clipped to `clip` and the frame. Returns the pixels written.
pub fn blit(
    frame: &mut Frame<'_>,
    (target, clip): (Rectangle, Rectangle),
    picture: Picture<'_>,
    source: Rectangle,
    alpha: bool,
) -> u32 {
    let written =
        blit_oriented(frame, (target, clip), picture, (source, Orientation::default()), alpha);
    assert!(picture.width > 0 || written == 0, "an empty picture writes nothing");
    assert!(written <= frame.width * frame.height, "each pixel once at most");
    written
}

/// Draws a capped button (`control_type` 28, the main menu's gold buttons): the texture's
/// columns left of `source` are the left cap and those right of it the right cap, each drawn at
/// one pixel a texel against its edge of `target`; `source` itself stretches between them. All
/// three take `source`'s rows, scaled to the target's height. The engine's draw
/// (`FUN_10079d86`, the class `FUN_10079bfb` makes) works in inclusive coordinates and so
/// overlaps its pieces by a texel; the port's pieces meet **[likely: within a texel]**.
pub fn blit_capped(
    frame: &mut Frame<'_>,
    (target, clip): (Rectangle, Rectangle),
    picture: Picture<'_>,
    source: Rectangle,
    alpha: bool,
) -> u32 {
    #[allow(clippy::cast_precision_loss, reason = "texture sizes")]
    let texture_width = picture.width as f32;
    let left_width = source.left.clamp(0.0, texture_width);
    let right_width = (texture_width - source.right).clamp(0.0, texture_width);
    assert!(left_width >= 0.0 && right_width >= 0.0, "caps of no negative width");
    assert!(left_width + right_width <= texture_width, "the caps within the texture");
    let middle_left = target.left + left_width;
    let middle_right = (target.right - right_width).max(middle_left);
    let rows = |left: f32, right: f32| Rectangle { left, right, ..source };
    let pieces = [
        (Rectangle { right: middle_left, ..target }, rows(0.0, left_width)),
        (Rectangle { left: middle_left, right: middle_right, ..target }, source),
        (Rectangle { left: middle_right, ..target }, rows(source.right, texture_width)),
    ];
    let mut written = 0u32;
    for (place, region) in pieces {
        if region.right > region.left {
            written += blit(frame, (place, clip), picture, region, alpha);
        }
    }
    assert!(written <= frame.width * frame.height, "the pieces meet without overlapping");
    written
}

/// `picture`'s colour at the texel coordinates `[u, v]`, its alpha with it: the four texels
/// around the point weighed by their distances, held at the picture's edges, as the game has its
/// interface's bitmaps sampled (`UIManager::LoadTexture` 100785c3 and
/// `UIControlsTable::CreateBitmap` 10068679 set the texture's minifying and magnifying filters to
/// linear). Weights are 256ths. No assertion on the point: this runs for every pixel of the
/// interface, and the clamps bound it.
pub fn sampled(picture: Picture<'_>, [u, v]: [f32; 2]) -> u32 {
    let side = |at: f32, size: u32| {
        #[allow(clippy::cast_precision_loss, reason = "small pictures")]
        let last = (size - 1) as f32;
        let held = (at - 0.5).clamp(0.0, last);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let fixed = (held * 256.0 + 0.5) as u32;
        let first = fixed >> 8;
        (first, (first + 1).min(size - 1), fixed & 0xff)
    };
    let ((left, right, across), (top, bottom, down)) =
        (side(u, picture.width), side(v, picture.height));
    let texel = |x: u32, y: u32| picture.texels[(y * picture.width + x) as usize];
    if across | down == 0 {
        return texel(left, top);
    }
    // Two channels at a time, each with room above it for its weight.
    let mixed = |a: u32, b: u32, part: u32| {
        let pair = |a: u32, b: u32| (a * (256 - part) + b * part + 0x0080_0080) >> 8 & 0x00ff_00ff;
        pair(a & 0x00ff_00ff, b & 0x00ff_00ff)
            | pair(a >> 8 & 0x00ff_00ff, b >> 8 & 0x00ff_00ff) << 8
    };
    mixed(
        mixed(texel(left, top), texel(right, top), across),
        mixed(texel(left, bottom), texel(right, bottom), across),
        down,
    )
}

/// As [`blit`], with the region laid on by `orientation`.
pub fn blit_oriented(
    frame: &mut Frame<'_>,
    (target, clip): (Rectangle, Rectangle),
    picture: Picture<'_>,
    (source, orientation): (Rectangle, Orientation),
    alpha: bool,
) -> u32 {
    assert_eq!(frame.pixels.len(), (frame.width * frame.height) as usize, "a whole frame");
    assert_eq!(picture.texels.len(), (picture.width * picture.height) as usize, "a whole picture");
    let (width, height) = (target.right - target.left, target.bottom - target.top);
    if !(width > 0.0 && height > 0.0) || picture.width == 0 || picture.height == 0 {
        return 0;
    }
    #[allow(clippy::cast_precision_loss, reason = "small frames")]
    let (frame_width, frame_height) = (frame.width as f32, frame.height as f32);
    let (left, right) =
        (target.left.max(clip.left).max(0.0), target.right.min(clip.right).min(frame_width));
    let (top, bottom) =
        (target.top.max(clip.top).max(0.0), target.bottom.min(clip.bottom).min(frame_height));
    assert!(left >= 0.0 && top >= 0.0, "clipped to the frame's near edges");
    assert!(right <= frame_width && bottom <= frame_height, "and its far edges");
    let (span_x, span_y) = (source.right - source.left, source.bottom - source.top);
    assert!(span_x.is_finite() && span_y.is_finite(), "a finite region");
    assert!(width > 0.0 && height > 0.0, "a target with area");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clipped")]
    let (x_range, y_range) =
        (left as u32..right.max(left) as u32, top as u32..bottom.max(top) as u32);
    let mapping = Mapping {
        target: [target.left, target.top, width, height],
        source: [source.left, source.top, span_x, span_y],
        orientation,
    };
    let mapped = |x: f32, y: f32| mapping.texel(x, y);
    if let Some(quads) = frame.quads() {
        let pixels = [x_range.start, y_range.start, x_range.end, y_range.end];
        return record_sprite(quads, picture, (pixels, &mapping), alpha);
    }
    let mut written = 0u32;
    for y in y_range {
        for x in x_range.clone() {
            #[allow(clippy::cast_precision_loss, reason = "small frames")]
            let [u, v] = mapped(x as f32, y as f32);
            let texel = sampled(picture, [u, v]);
            let at = (y * frame.width + x) as usize;
            frame.pixels[at] = over(frame.pixels[at], texel, alpha);
            written += 1;
        }
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clipped")]
    let area = (right.max(left) - left + 1.0) as u32 * (bottom.max(top) - top + 1.0) as u32;
    assert!(written <= area, "no more than the clipped area");
    assert!(written <= frame.width * frame.height, "each pixel once at most");
    written
}

/// [`blit`] into a frame of pixels with the sampled texels kept in `kept` between calls: what a
/// piece samples depends only on its picture, its places and the frame's size, so a caller that
/// keeps one `kept` for each such piece (and clears it when any of them changes) samples it once
/// and only lays it over the frame after. The pixels are [`blit`]'s; a recording frame (a GPU's)
/// records the sprite as [`blit`] does.
pub fn blit_kept(
    frame: &mut Frame<'_>,
    (target, clip): (Rectangle, Rectangle),
    picture: Picture<'_>,
    (source, alpha): (Rectangle, bool),
    kept: &mut KeptTexels<'_>,
) -> u32 {
    if frame.quads.is_some() || kept.room() == 0 {
        return blit(frame, (target, clip), picture, source, alpha);
    }
    let (width, height) = (target.right - target.left, target.bottom - target.top);
    if !(width > 0.0 && height > 0.0) || picture.width == 0 || picture.height == 0 {
        return 0;
    }
    let (x_range, y_range) = clipped_ranges((frame.width, frame.height), (target, clip));
    let area = x_range.len() * y_range.len();
    if area > kept.room() {
        return blit(frame, (target, clip), picture, source, alpha);
    }
    let texels = kept.texels(area, || {
        let mapping = Mapping {
            target: [target.left, target.top, width, height],
            source: [
                source.left,
                source.top,
                source.right - source.left,
                source.bottom - source.top,
            ],
            orientation: Orientation::default(),
        };
        let (rows, columns) = (y_range.clone(), x_range.clone());
        rows.flat_map(move |y| columns.clone().map(move |x| (x, y))).map(move |(x, y)| {
            #[allow(clippy::cast_precision_loss, reason = "small frames")]
            let [u, v] = mapping.texel(x as f32, y as f32);
            sampled(picture, [u, v])
        })
    });
    let mut written = 0u32;
    let mut next = texels.iter();
    for y in y_range {
        let row = (y * frame.width) as usize;
        for x in x_range.clone() {
            let at = row + x as usize;
            frame.pixels[at] = over(frame.pixels[at], *next.next().expect("a texel"), alpha);
            written += 1;
        }
    }
    assert!(next.next().is_none(), "every kept texel laid");
    assert!(written as usize == area, "each pixel of the clipped area once");
    written
}

/// The pixels `target` covers within `clip` and a `width × height` frame, as [`blit_kept`]
/// (and [`blit`]) draw them: its columns and its rows.
fn clipped_ranges(
    (width, height): (u32, u32),
    (target, clip): (Rectangle, Rectangle),
) -> (core::ops::Range<u32>, core::ops::Range<u32>) {
    #[allow(clippy::cast_precision_loss, reason = "small frames")]
    let (frame_width, frame_height) = (width as f32, height as f32);
    let (left, right) =
        (target.left.max(clip.left).max(0.0), target.right.min(clip.right).min(frame_width));
    let (top, bottom) =
        (target.top.max(clip.top).max(0.0), target.bottom.min(clip.bottom).min(frame_height));
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clipped")]
    let ranges = (left as u32..right.max(left) as u32, top as u32..bottom.max(top) as u32);
    assert!(ranges.0.end <= width, "within the frame's columns");
    assert!(ranges.1.end <= height, "within the frame's rows");
    ranges
}

/// How many pixels [`blit_kept`] draws for `target` within `clip` on a `width × height` frame:
/// the room its texels need.
pub fn clipped_area(frame: (u32, u32), places: (Rectangle, Rectangle)) -> usize {
    let (columns, rows) = clipped_ranges(frame, places);
    let area = columns.len() * rows.len();
    assert!(area <= frame.0 as usize * frame.1 as usize, "no more than the frame");
    area
}

/// Room for [`blit_kept`]'s texels, which the caller owns: a slice and how much of it holds the
/// texels sampled last (0 when nothing is kept, or what was kept no longer applies).
#[derive(Debug)]
pub struct KeptTexels<'a> {
    pub texels: &'a mut [u32],
    pub sampled: usize,
}

impl KeptTexels<'_> {
    /// The texels there is room for.
    pub fn room(&self) -> usize {
        assert!(self.sampled <= self.texels.len(), "sampled within the room");
        self.texels.len()
    }

    /// The `count` texels kept, sampled from `sample` when not kept already.
    pub fn texels<I: Iterator<Item = u32>>(
        &mut self,
        count: usize,
        sample: impl FnOnce() -> I,
    ) -> &[u32] {
        assert!(count <= self.texels.len(), "within the room");
        if self.sampled != count {
            let mut filled = 0usize;
            for (slot, texel) in self.texels[..count].iter_mut().zip(sample()) {
                *slot = texel;
                filled += 1;
            }
            assert_eq!(filled, count, "a texel for each pixel");
            self.sampled = count;
        }
        &self.texels[..count]
    }
}

/// Records `picture` on the pixels `pixels` (`x0, y0, x1, y1`) as `mapping` maps them, for
/// [`blit_oriented`]. Returns the pixels it covers.
fn record_sprite(
    quads: &mut dyn Quads,
    picture: Picture<'_>,
    (pixels, mapping): ([u32; 4], &Mapping),
    alpha: bool,
) -> u32 {
    let [x0, y0, x1, y1] = pixels;
    assert!(x0 <= x1 && y0 <= y1, "a clipped rectangle");
    if x0 == x1 || y0 == y1 {
        return 0;
    }
    #[allow(clippy::cast_precision_loss, reason = "small frames")]
    let (left, top, right, bottom) = (x0 as f32, y0 as f32, x1 as f32, y1 as f32);
    let corners =
        [mapping.texel(left, top), mapping.texel(right, top), mapping.texel(left, bottom)];
    let mode = if alpha { Mode::Blend } else { Mode::Replace };
    let sprite = Sprite { pixels, corners, mode, mapping: Some(*mapping) };
    let recorded = quads.record(Primitive::Sprite(picture, sprite));
    assert!(recorded, "a sprite is always recorded");
    let written = (x1 - x0) * (y1 - y0);
    assert!(corners.iter().flatten().all(|c| c.is_finite()), "a finite mapping");
    assert!(written > 0, "a rectangle with pixels");
    written
}

/// Draws a stretched tiled background (`UIStretchedTiledBackground`, 1007b749): `target` (its
/// pixels, right and bottom exclusive) holds `tiles_x × tiles_y` tiles, counts that need not be
/// whole. The engine's rectangles end on their last pixels, so a tile's extent is the distance
/// from the first pixel to the last over the count; tile `c` starts `c × (tile extent + 1)`
/// from the left, as `DrawTiledBackground` (1007d00f) places it, its corners rounded, and
/// reaches through its far corner's pixel, so the next tile starts on the pixel after it. Each
/// gets the whole `source` region, and every tile is clipped to the target, so a last partial
/// tile is cut, not squeezed. Returns the pixels written.
pub fn tiles(
    frame: &mut Frame<'_>,
    target: Rectangle,
    (tiles_x, tiles_y): (f32, f32),
    picture: Picture<'_>,
    (source, alpha): (Rectangle, bool),
) -> u32 {
    let counted = |n: f32| n.is_finite() && n > 0.0 && n <= 64.0;
    if !counted(tiles_x) || !counted(tiles_y) {
        return 0;
    }
    // The engine's extents run from the first pixel to the last.
    let (tile_width, tile_height) = (
        (target.right - 1.0 - target.left).max(0.0) / tiles_x,
        (target.bottom - 1.0 - target.top).max(0.0) / tiles_y,
    );
    assert!(tile_width.is_finite() && tile_height.is_finite(), "finite counts, finite tiles");
    assert!(tiles_x <= 64.0 && tiles_y <= 64.0, "bounded counts");
    // Enough tiles to cover the target at the engine's spacing; at most 65 a side.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "at most 64")]
    let (columns, rows) = (tiles_x as u32 + 1, tiles_y as u32 + 1);
    let mut written = 0u32;
    for row in 0..rows {
        for column in 0..columns {
            #[allow(clippy::cast_precision_loss, reason = "small counts")]
            let (left, top) = (
                target.left + column as f32 * (tile_width + 1.0),
                target.top + row as f32 * (tile_height + 1.0),
            );
            if left >= target.right || top >= target.bottom {
                continue;
            }
            let tile = Rectangle {
                left: round(left),
                top: round(top),
                right: round(left + tile_width) + 1.0,
                bottom: round(top + tile_height) + 1.0,
            };
            written += blit(frame, (tile, target), picture, source, alpha);
        }
    }
    assert!(columns * rows <= CELLS_MAX);
    assert!(written <= frame.width * frame.height, "tiles do not overlap");
    written
}

/// The floor of a value plus a half, as the engine rounds rectangles.
fn round(value: f32) -> f32 {
    let raised = value + 0.5;
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "frames")]
    let mut whole = raised as i32 as f32;
    if whole > raised {
        whole -= 1.0;
    }
    assert!(whole <= raised || !raised.is_finite());
    assert!(raised - whole < 1.0 || !raised.is_finite(), "the floor, not lower");
    whole
}

#[cfg(test)]
mod tests {
    use super::{
        Canvas, Frame, Mode, Orientation, Picture, Primitive, Quads, Sprite, blit, blit_capped,
        blit_oriented, clipped, tiles,
    };
    use crate::layout::Rectangle;
    extern crate std;
    use std::vec::Vec;

    fn rectangle(left: f32, top: f32, right: f32, bottom: f32) -> Rectangle {
        Rectangle { left, top, right, bottom }
    }

    /// A 2 × 2 picture scaled into a 4 × 4 corner of an 8 × 8 frame: the corners are the four
    /// texels, a pixel between two is their weighed colour, nothing outside the target changes,
    /// and a half-transparent texel blends.
    #[test]
    fn a_region_scales_into_its_rectangle() {
        let texels = [0xff00_00ff, 0xff00_ff00, 0xffff_0000, 0x80ff_ffff];
        let picture = Picture { width: 2, height: 2, texels: &texels };
        let mut pixels = [0u32; 64];
        let mut frame = Frame::new(8, 8, &mut pixels);
        let source = rectangle(0.0, 0.0, 2.0, 2.0);
        let whole = rectangle(0.0, 0.0, 8.0, 8.0);
        let written =
            blit(&mut frame, (rectangle(0.0, 0.0, 4.0, 4.0), whole), picture, source, true);
        assert_eq!(written, 16);
        assert_eq!(pixels[0], 0x0000_00ff);
        assert_eq!(pixels[1], 0x0000_40bf, "a quarter of the way to the next texel");
        assert_eq!(pixels[3], 0x0000_ff00);
        assert_eq!(pixels[3 * 8], 0x00ff_0000);
        assert_eq!(pixels[3 * 8 + 3], 0x0080_8080, "half white over black");
        assert!(pixels.iter().enumerate().all(|(i, p)| i % 8 < 4 && i / 8 < 4 || *p == 0));
    }

    /// One and a half tiles across a 9-pixel target, 8 pixels from its first to its last: a tile
    /// reaching from 0 through 5, and the next from 6, cut to 3 pixels at the target's edge, with
    /// no pixel between them; nothing outside the target, and drawing clips to the frame.
    #[test]
    fn tiles_repeat_the_region_and_cut_the_last() {
        let texels = [0xff11_1111, 0xff22_2222];
        let picture = Picture { width: 2, height: 1, texels: &texels };
        let mut pixels = [0u32; 48];
        let mut frame = Frame::new(12, 4, &mut pixels);
        let source = rectangle(0.0, 0.0, 2.0, 1.0);
        let target = rectangle(0.0, 0.0, 9.0, 2.0);
        let written = tiles(&mut frame, target, (1.5, 1.0), picture, (source, false));
        let mut row = [0u32; 12];
        row.copy_from_slice(&frame.pixels[..12]);
        let (a, b) = (0x11_1111, 0x22_2222);
        let (third, rest) = (0x17_1717, 0x1c_1c1c);
        // The second tile is 7 pixels wide before the cut, so its third pixel is nearer its first
        // texel than the first tile's is.
        let expected = [a, a, third, rest, b, b, a, a, 0x15_1515, 0, 0, 0];
        assert_eq!(row, expected, "a tile, then a cut tile");
        assert_eq!(frame.pixels[2 * 12], 0, "nothing below the target");
        assert_eq!(written, 2 * (6 + 3));
        let all = rectangle(-5.0, -5.0, 20.0, 20.0);
        assert_eq!(
            blit(&mut frame, (all, all), picture, source, false),
            48,
            "clipped to the frame"
        );
    }

    /// Stretched tiles at whole and fractional counts, in targets whose sizes come from whole
    /// and fractional scales of the in-game form's bars: every pixel of the target is drawn,
    /// once, and nothing outside it.
    #[test]
    fn tiles_cover_their_target_with_no_gaps() {
        let texels = [0xff11_1111u32; 4];
        let picture = Picture { width: 2, height: 2, texels: &texels };
        let source = rectangle(0.0, 0.0, 2.0, 2.0);
        let mut pixels = [0u32; 256 * 16];
        for (span, count) in [(100.0, 1.0), (200.0, 2.0), (256.0, 2.0), (233.0, 4.0)] {
            for count in [count, 1.75, 3.090_909, 6.159_763] {
                pixels.fill(0);
                let mut frame = Frame::new(256, 16, &mut pixels);
                let target = rectangle(0.0, 2.0, span, 13.0);
                let written = tiles(&mut frame, target, (count, 1.0), picture, (source, false));
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let across = span as u32;
                assert_eq!(written, across * 11, "each pixel once: {span} by {count}");
                for y in 0..16u32 {
                    for x in 0..256u32 {
                        let inside = x < across && (2..13).contains(&y);
                        let drawn = pixels[(y * 256 + x) as usize] != 0;
                        assert_eq!(drawn, inside, "({x}, {y}) of {span} by {count}");
                    }
                }
            }
        }
    }

    /// A blend rounds each channel as the engine's 8-bit blends do, and keeps no alpha.
    #[test]
    fn blends_round_each_channel() {
        let plain = super::blend_over(0x0010_2030, 0x00f0_e0d0, 128);
        assert_eq!(plain >> 24, 0, "a frame keeps no alpha");
        assert_eq!(plain, 0x0080_8080, "half of each, rounded");
        assert_eq!(super::blend_over(0x0010_2030, 0x00f0_e0d0, 255), 0x00f0_e0d0, "replaced");
        assert_eq!(super::blend_over(0x0010_2030, 0x00f0_e0d0, 0), 0x0010_2030, "left");
    }

    /// Texels as `0xff000000 | n`, so a pixel names the texel it came from.
    fn numbered(count: u32) -> Vec<u32> {
        (0..count).map(|n| 0xff00_0000 | n).collect()
    }

    /// A rectangle clips to the frame with each edge truncated, as software truncates it:
    /// negative edges to 0, far ones to the size, fractions down.
    #[test]
    fn a_rectangle_clips_to_the_frame() {
        let inside = clipped(rectangle(2.9, 1.9, 5.5, 4.1), (8, 6));
        assert_eq!(inside, [2, 1, 5, 4], "truncated");
        let over = clipped(rectangle(-5.0, -0.5, 100.0, 7.9), (8, 6));
        assert_eq!(over, [0, 0, 8, 6], "clamped to the frame");
        let beyond = clipped(rectangle(20.0, 20.0, 30.0, 30.0), (8, 6));
        assert_eq!(beyond, [8, 6, 8, 6], "nothing left of a rectangle past the frame");
    }

    /// A 2 × 2 picture of texels 0 1 / 2 3 laid on a 2 × 2 frame: mirrored across, mirrored
    /// down, with its axes swapped, and swapped then mirrored across (a quarter turn), in the
    /// order `Orientation` documents.
    #[test]
    fn an_orientation_mirrors_and_turns_the_region() {
        let texels = numbered(4);
        let picture = Picture { width: 2, height: 2, texels: &texels };
        let place = rectangle(0.0, 0.0, 2.0, 2.0);
        let cases = [
            (Orientation::default(), [0, 1, 2, 3]),
            (Orientation { flip_x: true, ..Orientation::default() }, [1, 0, 3, 2]),
            (Orientation { flip_y: true, ..Orientation::default() }, [2, 3, 0, 1]),
            (Orientation { transpose: true, ..Orientation::default() }, [0, 2, 1, 3]),
            (Orientation { flip_x: true, flip_y: false, transpose: true }, [1, 3, 0, 2]),
        ];
        for (orientation, expected) in cases {
            let mut pixels = [0u32; 4];
            let mut frame = Frame::new(2, 2, &mut pixels);
            let written =
                blit_oriented(&mut frame, (place, place), picture, (place, orientation), false);
            assert_eq!(written, 4);
            assert_eq!(pixels, expected, "{orientation:?}");
        }
    }

    /// With alpha, a half-clear texel blends over the pixel and a clear one leaves it; without,
    /// texels replace and the clip rectangle bounds what is written.
    #[test]
    fn alpha_blends_and_the_clip_bounds_the_writes() {
        let texels = [0x80ff_ffff, 0x0000_00ff, 0xff12_3456, 0xff12_3456];
        let picture = Picture { width: 2, height: 2, texels: &texels };
        let whole = rectangle(0.0, 0.0, 2.0, 2.0);
        let mut pixels = [0x0010_2030u32; 4];
        let mut frame = Frame::new(2, 2, &mut pixels);
        assert_eq!(blit(&mut frame, (whole, whole), picture, whole, true), 4);
        assert_eq!(pixels[0], super::blend_over(0x0010_2030, 0x00ff_ffff, 0x80), "half over");
        assert_eq!(pixels[1], 0x0010_2030, "a clear texel leaves the pixel");
        assert_eq!(pixels[2], 0x0012_3456, "an opaque one replaces");
        let mut pixels = [0x0010_2030u32; 4];
        let mut frame = Frame::new(2, 2, &mut pixels);
        let clip = rectangle(1.0, 0.0, 2.0, 1.0);
        assert_eq!(blit(&mut frame, (whole, clip), picture, whole, false), 1, "one pixel");
        assert_eq!(
            blit(&mut frame, (rectangle(1.0, 1.0, 1.0, 2.0), whole), picture, whole, false),
            0
        );
        assert_eq!(pixels, [0x0010_2030, 0x0000_00ff, 0x0010_2030, 0x0010_2030]);
    }

    /// A capped background draws the texels left of the source region one pixel a texel at
    /// the left, those right of it at the right, and stretches the source between them.
    #[test]
    fn caps_keep_their_size_and_the_middle_stretches() {
        let texels = numbered(8);
        let picture = Picture { width: 8, height: 1, texels: &texels };
        let mut pixels = [0u32; 12];
        let mut frame = Frame::new(12, 1, &mut pixels);
        let target = rectangle(0.0, 0.0, 12.0, 1.0);
        let source = rectangle(3.0, 0.0, 5.0, 1.0);
        assert_eq!(blit_capped(&mut frame, (target, target), picture, source, false), 12);
        let drawn: Vec<u32> = pixels.iter().map(|p| p & 0xff).collect();
        assert_eq!(drawn, [0, 1, 2, 3, 3, 3, 4, 4, 4, 5, 6, 7]);
    }

    /// A recorder that keeps the sprites it is given.
    struct Recorder(Vec<Sprite>);

    impl Quads for Recorder {
        fn record(&mut self, primitive: Primitive<'_>) -> bool {
            match primitive {
                Primitive::Sprite(_, sprite) => self.0.push(sprite),
                other => panic!("only sprites: {other:?}"),
            }
            true
        }
    }

    /// With a recorder the frame's pixels are left alone and one sprite is recorded with the
    /// corner texel coordinates software's per-pixel mapping gives (the first pixel's corner at
    /// texel 1, one texel a pixel across and two a pixel down); a rectangle clipped away
    /// records nothing.
    #[test]
    fn a_recording_frame_gets_one_sprite_with_the_software_mapping() {
        let texels = numbered(8 * 4);
        let picture = Picture { width: 8, height: 4, texels: &texels };
        let mut recorder = Recorder(Vec::new());
        let mut pixels = [7u32; 8 * 4];
        let target = rectangle(2.0, 1.0, 6.0, 3.0);
        let source = rectangle(0.0, 0.0, 8.0, 4.0);
        let mut frame =
            Frame { width: 8, height: 4, pixels: &mut pixels, quads: Some(&mut recorder) };
        let written =
            blit(&mut frame, (target, rectangle(0.0, 0.0, 8.0, 4.0)), picture, source, true);
        assert_eq!(written, 8, "four across, two down");
        let away = rectangle(20.0, 20.0, 30.0, 30.0);
        let mut frame =
            Frame { width: 8, height: 4, pixels: &mut pixels, quads: Some(&mut recorder) };
        assert_eq!(blit(&mut frame, (away, away), picture, source, true), 0);
        assert!(pixels.iter().all(|p| *p == 7), "pixels left alone");
        let [sprite] = recorder.0[..] else { panic!("one sprite: {}", recorder.0.len()) };
        assert_eq!(sprite.pixels, [2, 1, 6, 3]);
        assert_eq!(sprite.corners, [[1.0, 1.0], [9.0, 1.0], [1.0, 5.0]]);
        assert_eq!(sprite.mode, Mode::Blend);
    }

    /// A canvas hands out frames over its pixels, and the pixels read and write through it.
    #[test]
    fn a_canvas_lends_its_pixels_as_a_frame() {
        let mut pixels = [0u32; 6];
        let mut canvas = Canvas::new(&mut pixels);
        canvas[4] = 9;
        assert_eq!(canvas.len(), 6);
        {
            let mut again = canvas.reborrow();
            again[0] = 5;
            let frame = again.frame(3, 2);
            assert_eq!((frame.width, frame.height, frame.pixels.len()), (3, 2, 6));
            assert!(frame.quads.is_none(), "software");
        }
        assert_eq!(pixels, [5, 0, 0, 0, 9, 0]);
    }
}

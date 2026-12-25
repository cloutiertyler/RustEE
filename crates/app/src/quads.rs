//! The interface on the GPU: what a frame's interface records (`view::interface::Quads`) when
//! it is drawn with a GPU, executed over the scene by `device::Device::draw_interface`.
//!
//! Every primitive the interface draws becomes a textured quad, in drawing order: a picture's
//! region (the panels' and forms' art, kept on the GPU by where its texels live, uploaded the
//! first time it is seen), a solid rectangle, a glyph (rasterized once by `view::font` into an
//! atlas page and kept by its font, size and offset), or a snapshot image the caller redraws
//! only when it changes (the minimap). A frame then uploads only what is new: glyphs not seen
//! before, changed snapshots, pictures never drawn before.
//!
//! [`Batch::replay`] executes a batch in software with the interface's own sampling (bilinear for
//! a picture with a mapping, else the nearest texel) and 8-bit blends, so tests can check what was recorded against what software draws.

use std::collections::BTreeMap;
use view::font::Coverage;
use view::interface::{Glyph, Mapping, Mode, Picture, Primitive, Quads, Snapshot, Sprite};

/// A picture's identity: where its texels live, how many, and its size (as the device keys the
/// scene's textures).
pub type Key = (usize, usize, u32, u32);

/// A glyph atlas page's side, in texels.
pub const PAGE: u32 = 1024;
/// Pages kept before the atlas starts again from nothing (at the next frame).
pub const PAGES_MAX: u32 = 4;
/// Quads one frame records at most; more are dropped and counted.
pub const QUADS_MAX: usize = 1 << 18;
const _: () = assert!(PAGE.is_power_of_two() && PAGES_MAX >= 1);

/// What a quad samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// No texture: the quad's colour.
    Plain,
    Picture(Key),
    /// A glyph atlas page, by number.
    Glyphs(u32),
    /// A snapshot image, by id.
    Image(u64),
}

/// One recorded quad: pixels `x0..x1 × y0..y1`, the texel coordinates of the pixels at its
/// corners `(x0, y0)`, `(x1, y0)` and `(x0, y1)` (`view::interface::Sprite`), its colour
/// (`0xAARRGGBB`, multiplied into a glyph's white, the whole of a plain quad), how it meets
/// what is under it, and a picture's mapping as software computes it, where it has one
/// (`view::interface::Sprite::mapping`), for the device to pick every pixel's texel by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub source: Source,
    pub pixels: [u32; 4],
    pub corners: [[f32; 2]; 3],
    pub colour: u32,
    pub mode: Mode,
    pub mapping: Option<Mapping>,
}

/// A picture's texels, copied when first seen and dropped once the device holds them.
#[derive(Debug)]
pub struct Held {
    pub width: u32,
    pub height: u32,
    pub texels: Vec<u32>,
    /// Whether the device has them (and `texels` may be empty).
    pub uploaded: bool,
}

/// One page of the glyph atlas: white texels whose alpha is a glyph's coverage, packed in
/// shelves; the rows changed since the device last took them.
#[derive(Debug)]
pub struct Page {
    pub texels: Vec<u32>,
    pub dirty: Option<(u32, u32)>,
    /// The shelf being filled: its left edge so far, its top, its height.
    shelf: (u32, u32, u32),
}

impl Page {
    fn new() -> Page {
        let page = Page {
            texels: vec![0x00ff_ffff; (PAGE * PAGE) as usize],
            dirty: Some((0, PAGE)),
            shelf: (0, 0, 0),
        };
        assert_eq!(page.texels.len() as u64, u64::from(PAGE) * u64::from(PAGE), "a full page");
        assert!(page.dirty.is_some(), "a new page uploads whole");
        page
    }

    /// Room for a `width × height` cell, if the page has it: its top left.
    fn place(&mut self, (width, height): (u32, u32)) -> Option<(u32, u32)> {
        assert!(width > 0 && height > 0 && width <= PAGE && height <= PAGE, "a cell");
        let (mut x, mut y, mut tall) = self.shelf;
        if x + width > PAGE {
            (x, y, tall) = (0, y + tall, 0);
        }
        if y + height > PAGE {
            return None;
        }
        self.shelf = (x + width + 1, y, tall.max(height + 1));
        assert!(x + width <= PAGE && y + height <= PAGE, "inside the page");
        assert!(self.shelf.2 > height, "the shelf holds the cell and a gap");
        Some((x, y))
    }

    fn touch(&mut self, (top, rows): (u32, u32)) {
        assert!(top + rows <= PAGE, "rows of the page");
        let end = top + rows;
        self.dirty = Some(self.dirty.map_or((top, end), |(a, b)| (a.min(top), b.max(end))));
        assert!(self.dirty.is_some_and(|(a, b)| a < b || rows == 0), "a run of rows");
        assert!(self.dirty.is_some_and(|(_, b)| b <= PAGE), "rows of the page");
    }
}

/// A snapshot image held: its version, size and texels, and whether the device has this version.
#[derive(Debug)]
pub struct Image {
    pub version: u64,
    pub width: u32,
    pub height: u32,
    pub texels: Vec<u32>,
    pub fresh: bool,
    pub mode: Mode,
}

/// What a frame's interface recorded, with the textures it samples.
#[derive(Debug, Default)]
pub struct Batch {
    size: (u32, u32),
    pub quads: Vec<Quad>,
    pub pictures: BTreeMap<Key, Held>,
    pub pages: Vec<Page>,
    /// Where each glyph is: its page, and its cell's top left and size there.
    glyphs: BTreeMap<Glyph, (u32, [u32; 4])>,
    /// The atlas filled up during a frame: it starts again at the next.
    full: bool,
    pub images: BTreeMap<u64, Image>,
    /// Quads dropped (a frame holds [`QUADS_MAX`]) and glyphs that found no room.
    pub dropped: u64,
    /// Keep pictures' texels after the device takes them (for [`Batch::replay`]).
    pub keep: bool,
}

impl Batch {
    /// Starts a frame `size` pixels: the last frame's quads forgotten, the textures kept.
    pub fn begin(&mut self, size: (u32, u32)) {
        assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
        self.quads.clear();
        if self.full {
            self.glyphs.clear();
            self.pages.clear();
            self.full = false;
        }
        self.size = size;
        assert!(self.quads.is_empty(), "a new frame's quads");
        assert!(!self.full, "room in the atlas again");
        assert!(self.pages.len() <= PAGES_MAX as usize, "a bounded atlas");
    }

    /// Atlas pages held.
    fn page_count(&self) -> u32 {
        let count = u32::try_from(self.pages.len()).expect("a few pages");
        assert!(count <= PAGES_MAX, "a bounded atlas");
        assert!(count > 0 || self.glyphs.is_empty(), "glyphs live on pages");
        count
    }

    /// The frame's size.
    pub fn size(&self) -> (u32, u32) {
        assert!(self.quads.len() <= QUADS_MAX, "a bounded frame");
        assert!(self.size.0 <= 1 << 16 && self.size.1 <= 1 << 16, "a bounded frame");
        self.size
    }

    fn push(&mut self, quad: Quad) {
        let [x0, y0, x1, y1] = quad.pixels;
        assert!(x0 <= x1 && y0 <= y1, "a rectangle not inverted");
        assert!(x1 <= self.size.0 && y1 <= self.size.1, "inside the frame");
        if x0 == x1 || y0 == y1 {
            return;
        }
        if self.quads.len() >= QUADS_MAX {
            self.dropped += 1;
            return;
        }
        assert!(quad.corners.iter().flatten().all(|c| c.is_finite()), "a finite mapping");
        self.quads.push(quad);
    }

    /// The pixels of a `size` cell at `at`, clipped to the frame, and the texel coordinates of
    /// those corner pixels' centres in a texture where the cell's top left is `from`.
    fn placed(
        &self,
        at: (i64, i64),
        size: (u32, u32),
        from: (u32, u32),
    ) -> ([u32; 4], [[f32; 2]; 3]) {
        let (width, height) = (i64::from(self.size.0), i64::from(self.size.1));
        let clamp = |v: i64, most: i64| v.clamp(0, most);
        let x0 = clamp(at.0, width);
        let y0 = clamp(at.1, height);
        let x1 = clamp(at.0 + i64::from(size.0), width);
        let y1 = clamp(at.1 + i64::from(size.1), height);
        #[allow(clippy::cast_precision_loss, reason = "small textures and frames")]
        let texel = |x: i64, y: i64| {
            [
                (x - at.0 + i64::from(from.0)) as f32 + 0.5,
                (y - at.1 + i64::from(from.1)) as f32 + 0.5,
            ]
        };
        let corners = [texel(x0, y0), texel(x1, y0), texel(x0, y1)];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let pixels = [x0 as u32, y0 as u32, x1 as u32, y1 as u32];
        assert!(pixels[2] <= self.size.0 && pixels[3] <= self.size.1, "inside the frame");
        assert!(x0 <= x1 && y0 <= y1, "not inverted");
        assert!(corners.iter().flatten().all(|c| c.is_finite()), "finite texel coordinates");
        (pixels, corners)
    }

    /// A page with room for a `size` cell, and where: the last page, or a new one.
    fn room(&mut self, size: (u32, u32)) -> Option<(u32, (u32, u32))> {
        assert!(size.0 > 0 && size.1 > 0, "a cell with texels");
        assert!(self.pages.len() <= PAGES_MAX as usize, "a bounded atlas");
        if size.0 > PAGE || size.1 > PAGE {
            return None;
        }
        if let Some(at) = self.pages.last_mut().and_then(|page| page.place(size)) {
            return Some((self.page_count() - 1, at));
        }
        if self.page_count() >= PAGES_MAX {
            self.full = true;
            assert!(!self.pages.is_empty(), "full pages");
            return None;
        }
        self.pages.push(Page::new());
        let at = self.pages.last_mut().and_then(|page| page.place(size))?;
        assert!(!self.pages.is_empty(), "a page was added");
        Some((self.page_count() - 1, at))
    }

    /// The texels `source` samples, `width` a row, if the batch holds them.
    #[cfg(test)]
    fn texels_of(&self, source: Source) -> Option<(u32, u32, &[u32])> {
        let found = match source {
            Source::Plain => None,
            Source::Picture(key) => self
                .pictures
                .get(&key)
                .filter(|held| !held.texels.is_empty())
                .map(|held| (held.width, held.height, held.texels.as_slice())),
            Source::Glyphs(page) => {
                self.pages.get(page as usize).map(|p| (PAGE, PAGE, p.texels.as_slice()))
            }
            Source::Image(id) => {
                self.images.get(&id).map(|i| (i.width, i.height, i.texels.as_slice()))
            }
        };
        assert!(found.is_none_or(|(w, h, t)| t.len() as u64 == u64::from(w) * u64::from(h)));
        assert!(source != Source::Plain || found.is_none(), "a plain quad samples nothing");
        found
    }

    /// Executes the batch in software into `pixels` (the frame's): each pixel of a quad takes
    /// the texel under the corners' affine mapping at its centre, and meets the pixel under it
    /// as the quad's mode says, with the engine's 8-bit blends. Returns the pixels written.
    #[cfg(test)]
    pub fn replay(&self, pixels: &mut [u32]) -> u64 {
        let width = self.size.0;
        assert_eq!(pixels.len() as u64, u64::from(width) * u64::from(self.size.1), "the frame");
        let mut written = 0u64;
        for quad in &self.quads {
            let texels = self.texels_of(quad.source);
            let [x0, y0, x1, y1] = quad.pixels;
            #[allow(clippy::cast_precision_loss, reason = "small frames")]
            let (across, down) = ((x1 - x0) as f32, (y1 - y0) as f32);
            let [c0, c1, c2] = quad.corners;
            for y in y0..y1 {
                for x in x0..x1 {
                    #[allow(clippy::cast_precision_loss, reason = "small frames")]
                    let (dx, dy) = ((x - x0) as f32 / across, (y - y0) as f32 / down);
                    #[allow(clippy::cast_precision_loss, reason = "small frames")]
                    let [u, v] = quad.mapping.map_or_else(
                        || {
                            [
                                c0[0] + dx * (c1[0] - c0[0]) + dy * (c2[0] - c0[0]),
                                c0[1] + dx * (c1[1] - c0[1]) + dy * (c2[1] - c0[1]),
                            ]
                        },
                        |mapping| mapping.texel(x as f32, y as f32),
                    );
                    let texel = texels.map_or(0xffff_ffff, |(w, h, t)| {
                        if quad.mapping.is_some() {
                            let picture = Picture { width: w, height: h, texels: t };
                            return view::interface::sampled(picture, [u, v]);
                        }
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let (column, row) =
                            ((u.max(0.0) as u32).min(w - 1), (v.max(0.0) as u32).min(h - 1));
                        t[(row * w + column) as usize]
                    });
                    let at = (y * width + x) as usize;
                    pixels[at] = meet(pixels[at], texel, quad);
                    written += 1;
                }
            }
        }
        assert!(written <= u64::from(width) * u64::from(self.size.1) * self.quads.len() as u64);
        assert!(pixels.iter().all(|p| p >> 24 == 0), "frame pixels");
        assert!(self.size.0 > 0 || self.quads.is_empty(), "a frame begun");
        written
    }

    /// Glyphs held.
    #[cfg(test)]
    pub fn glyph_count(&self) -> usize {
        assert!(self.pages.len() <= PAGES_MAX as usize, "a bounded atlas");
        self.glyphs.len()
    }
}

impl Quads for Batch {
    fn record(&mut self, primitive: Primitive<'_>) -> bool {
        let before = self.quads.len();
        let recorded = match primitive {
            Primitive::Sprite(picture, sprite) => {
                self.sprite(picture, sprite);
                true
            }
            Primitive::Faded(picture, sprite, alpha) => {
                self.faded(picture, sprite, alpha);
                true
            }
            Primitive::Rectangle { pixels, colour, alpha } => {
                self.rectangle(pixels, colour, alpha);
                true
            }
            Primitive::Glyph { glyph, at, colour, cover: None } => self.glyph(glyph, at, colour),
            Primitive::Glyph { glyph, at, colour, cover: Some(cover) } => {
                self.glyph_cover(glyph, cover, at, colour);
                true
            }
            Primitive::Image { snapshot, at, picture: None } => self.image(snapshot, at),
            Primitive::Image { snapshot, at, picture: Some((picture, mode)) } => {
                self.image_with(snapshot, picture, at, mode);
                true
            }
        };
        assert!(self.quads.len() <= before + 1, "a quad at most");
        assert!(recorded || self.quads.len() == before, "nothing recorded when not held");
        recorded
    }
}

impl Batch {
    fn sprite(&mut self, picture: Picture<'_>, sprite: Sprite) {
        assert_eq!(
            picture.texels.len() as u64,
            u64::from(picture.width) * u64::from(picture.height)
        );
        let key =
            (picture.texels.as_ptr() as usize, picture.texels.len(), picture.width, picture.height);
        if picture.width == 0 || picture.height == 0 {
            return;
        }
        self.pictures.entry(key).or_insert_with(|| Held {
            width: picture.width,
            height: picture.height,
            texels: picture.texels.to_vec(),
            uploaded: false,
        });
        assert!(sprite.pixels[0] <= sprite.pixels[2], "not inverted");
        let quad = Quad {
            source: Source::Picture(key),
            pixels: sprite.pixels,
            corners: sprite.corners,
            colour: 0xffff_ffff,
            mode: sprite.mode,
            mapping: sprite.mapping,
        };
        self.push(quad);
        assert!(self.pictures.contains_key(&key), "held");
    }

    /// A sprite faded to `alpha`: its colour's alpha scales the texels' and it blends, so an
    /// opaque picture lands at `alpha` over the pixels under it, as software lays the drawn
    /// pixels back over the ones it kept (`hud::faded_textured`); a thresholded sprite blends
    /// by its texels' alpha too. An alpha of 0 records nothing.
    fn faded(&mut self, picture: Picture<'_>, sprite: Sprite, alpha: u32) {
        assert!(alpha <= 255, "an 8-bit alpha");
        let before = self.quads.len();
        if alpha == 0 {
            return;
        }
        self.sprite(picture, sprite);
        if let Some(quad) = self.quads.get_mut(before) {
            quad.colour = alpha << 24 | 0x00ff_ffff;
            quad.mode = Mode::Blend;
        }
        assert!(self.quads.len() <= before + 1, "one quad at most");
    }

    fn rectangle(&mut self, pixels: [u32; 4], colour: u32, alpha: u32) {
        assert_eq!(colour >> 24, 0, "a colour without alpha");
        assert!(alpha <= 255, "an 8-bit alpha");
        assert!(pixels[0] <= pixels[2] && pixels[1] <= pixels[3], "not inverted");
        if alpha == 0 {
            return;
        }
        let mode = if alpha == 255 { Mode::Replace } else { Mode::Blend };
        let colour = alpha << 24 | colour;
        let corners = [[0.5; 2]; 3];
        self.push(Quad { source: Source::Plain, pixels, corners, colour, mode, mapping: None });
    }

    fn glyph(&mut self, glyph: Glyph, at: (i64, i64), colour: u32) -> bool {
        assert_eq!(colour >> 24, 0, "a colour without alpha");
        assert!(self.glyphs.len() <= (PAGE * PAGE) as usize, "a glyph a texel at most");
        let Some(&(page, [x, y, width, height])) = self.glyphs.get(&glyph) else {
            return false;
        };
        let (pixels, corners) = self.placed(at, (width, height), (x, y));
        let quad = Quad {
            source: Source::Glyphs(page),
            pixels,
            corners,
            colour: 0xff00_0000 | colour,
            mode: Mode::Blend,
            mapping: None,
        };
        self.push(quad);
        assert!(page < self.page_count(), "a page held");
        true
    }

    fn glyph_cover(&mut self, glyph: Glyph, cover: &Coverage<'_>, at: (i64, i64), colour: u32) {
        assert_eq!(cover.values.len() as u64, u64::from(cover.width) * u64::from(cover.height));
        let size = (cover.width, cover.height);
        if size.0 == 0 || size.1 == 0 {
            return;
        }
        let Some((number, (x, y))) = self.room(size) else {
            self.dropped += 1;
            return;
        };
        let page = &mut self.pages[number as usize];
        for row in 0..size.1 {
            for column in 0..size.0 {
                let value = cover.values[(row * size.0 + column) as usize];
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0-255")]
                let alpha = if value > 0.0 { (value * 255.0 + 0.5) as u32 } else { 0 };
                page.texels[((y + row) * PAGE + x + column) as usize] = alpha << 24 | 0x00ff_ffff;
            }
        }
        page.touch((y, size.1));
        assert!(page.dirty.is_some(), "the cell's rows to upload");
        self.glyphs.insert(glyph, (number, [x, y, size.0, size.1]));
        let drawn = self.glyph(glyph, at, colour);
        assert!(drawn, "the glyph just kept");
        assert!(self.glyphs.contains_key(&glyph), "kept");
    }

    fn image(&mut self, snapshot: Snapshot, at: (i32, i32)) -> bool {
        let Some(held) = self.images.get(&snapshot.id).filter(|i| i.version == snapshot.version)
        else {
            return false;
        };
        let (width, height, mode) = (held.width, held.height, held.mode);
        let (pixels, corners) =
            self.placed((i64::from(at.0), i64::from(at.1)), (width, height), (0, 0));
        self.push(Quad {
            source: Source::Image(snapshot.id),
            pixels,
            corners,
            colour: !0,
            mode,
            mapping: None,
        });
        assert!(self.images.contains_key(&snapshot.id), "held");
        assert!(width > 0 && height > 0, "an image with pixels");
        true
    }

    fn image_with(&mut self, snapshot: Snapshot, picture: Picture<'_>, at: (i32, i32), mode: Mode) {
        assert_eq!(
            picture.texels.len() as u64,
            u64::from(picture.width) * u64::from(picture.height)
        );
        if picture.width == 0 || picture.height == 0 {
            return;
        }
        let held = self.images.entry(snapshot.id).or_insert_with(|| Image {
            version: snapshot.version,
            width: 0,
            height: 0,
            texels: Vec::new(),
            fresh: true,
            mode,
        });
        held.texels.clear();
        held.texels.extend_from_slice(picture.texels);
        (held.version, held.width, held.height, held.fresh, held.mode) =
            (snapshot.version, picture.width, picture.height, true, mode);
        let (pixels, corners) = self.placed(
            (i64::from(at.0), i64::from(at.1)),
            (picture.width, picture.height),
            (0, 0),
        );
        self.push(Quad {
            source: Source::Image(snapshot.id),
            pixels,
            corners,
            colour: !0,
            mode,
            mapping: None,
        });
        assert!(self.images.get(&snapshot.id).is_some_and(|i| i.version == snapshot.version));
        assert!(self.images.get(&snapshot.id).is_some_and(|i| i.fresh), "for the device to take");
        assert!(self.quads.len() <= QUADS_MAX, "a bounded frame");
    }
}

/// A texel of `quad` over `pixel`: modulated by the quad's colour, then as its mode says.
#[cfg(test)]
fn meet(pixel: u32, texel: u32, quad: &Quad) -> u32 {
    let channel = |shift: u32| ((texel >> shift) & 0xff) * ((quad.colour >> shift) & 0xff) / 255;
    let colour = channel(16) << 16 | channel(8) << 8 | channel(0);
    let alpha = channel(24);
    let met = match quad.mode {
        Mode::Replace => colour,
        Mode::Blend => view::interface::blend_over(pixel, colour, alpha),
        Mode::Above(threshold) if alpha > u32::from(threshold) => colour,
        Mode::Above(_) => pixel,
    };
    assert!(alpha <= 255 && colour >> 24 == 0, "bytes");
    assert!(met >> 24 == 0, "a frame's pixel");
    assert!(quad.mode != Mode::Replace || met == colour, "replaced");
    met
}

#[cfg(test)]
mod tests {
    use super::{Batch, Mode, PAGE, PAGES_MAX, Page, QUADS_MAX, Source};
    use view::font::Coverage;
    use view::interface::{Glyph, Picture, Primitive, Quads, Snapshot, Sprite};

    fn batch(size: (u32, u32)) -> Batch {
        let mut batch = Batch::default();
        batch.begin(size);
        batch
    }

    fn glyph(n: u16) -> Glyph {
        Glyph {
            font: 1,
            glyph: n,
            size: 16,
            offset: 0,
            dark: false,
            columns: u32::MAX,
            window: view::interface::WHOLE_WINDOW,
        }
    }

    /// A solid rectangle records one plain quad with its alpha in the colour: 255 replaces,
    /// less blends, 0 records nothing, and an empty rectangle records nothing. Replayed, the
    /// pixels are the colour, or the engine's blend of it over what was there.
    #[test]
    fn rectangles_record_as_plain_quads() {
        let mut batch = batch((4, 3));
        for (pixels, alpha) in [([0, 0, 2, 1], 0), ([1, 1, 1, 3], 255), ([1, 1, 3, 2], 255)] {
            assert!(batch.record(Primitive::Rectangle { pixels, colour: 0x00ff_0000, alpha }));
        }
        assert_eq!(batch.quads.len(), 1, "an invisible and an empty one are not kept");
        let quad = batch.quads[0];
        assert_eq!(
            (quad.source, quad.colour, quad.mode),
            (Source::Plain, 0xffff_0000, Mode::Replace)
        );
        batch.record(Primitive::Rectangle {
            pixels: [0, 0, 4, 1],
            colour: 0x0000_00ff,
            alpha: 128,
        });
        assert_eq!((batch.quads[1].colour, batch.quads[1].mode), (0x8000_00ff, Mode::Blend));
        let mut pixels = [0x0010_2030u32; 12];
        assert_eq!(batch.replay(&mut pixels), 2 + 4);
        assert_eq!(pixels[5..7], [0x00ff_0000; 2], "the red rectangle");
        let blue = view::interface::blend_over(0x0010_2030, 0x0000_00ff, 128);
        assert_eq!(pixels[..4], [blue; 4], "blended over the row");
        assert_eq!(pixels[8], 0x0010_2030, "the rest untouched");
    }

    /// A picture is kept once by where its texels live however many sprites use it, an empty
    /// picture is ignored, and a sprite's corners map pixels to texels as replay samples them.
    #[test]
    fn sprites_share_their_picture_and_sample_by_their_corners() {
        let mut batch = batch((4, 1));
        let texels = [0xffaa_0000u32, 0xff00_bb00];
        let picture = Picture { width: 2, height: 1, texels: &texels };
        let sprite = Sprite {
            pixels: [0, 0, 4, 1],
            corners: [[0.0, 0.0], [2.0, 0.0], [0.0, 1.0]],
            mode: Mode::Replace,
            mapping: None,
        };
        batch.record(Primitive::Sprite(picture, sprite));
        batch.record(Primitive::Sprite(picture, Sprite { pixels: [0, 0, 1, 1], ..sprite }));
        let none = Picture { width: 0, height: 0, texels: &[] };
        batch.record(Primitive::Sprite(none, sprite));
        assert_eq!((batch.quads.len(), batch.pictures.len()), (2, 1));
        assert!(!batch.pictures.values().next().unwrap().uploaded, "for the device to take");
        let mut pixels = [0u32; 4];
        batch.replay(&mut pixels);
        assert_eq!(pixels, [0x00aa_0000, 0x00aa_0000, 0x0000_bb00, 0x0000_bb00]);
    }

    /// A faded sprite (a blinking button's fade) records its picture's quad with the fade's
    /// alpha in its colour, blending: replayed, an opaque texel lands at that alpha over the
    /// pixel under it, as software lays it back (`hud::faded_textured`); a fade of 0 records
    /// nothing.
    #[test]
    fn a_faded_sprite_blends_at_its_alpha() {
        let mut batch = batch((2, 1));
        let texels = [0xffaa_0000u32];
        let picture = Picture { width: 1, height: 1, texels: &texels };
        let sprite = Sprite {
            pixels: [0, 0, 2, 1],
            corners: [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            mode: Mode::Replace,
            mapping: None,
        };
        assert!(batch.record(Primitive::Faded(picture, sprite, 0)));
        assert!(batch.quads.is_empty(), "a clear fade draws nothing");
        assert!(batch.record(Primitive::Faded(picture, sprite, 90)));
        assert_eq!((batch.quads[0].colour, batch.quads[0].mode), (0x5aff_ffff, Mode::Blend));
        let mut pixels = [0x0010_2030u32; 2];
        batch.replay(&mut pixels);
        let faded = view::interface::blend_over(0x0010_2030, 0x00aa_0000, 90);
        assert_eq!(pixels, [faded; 2], "the picture at the fade's alpha");
    }

    /// A glyph the batch does not hold is refused until its coverage is given; then it is
    /// held on a page (alpha is the coverage rounded to 255ths, the page's rows marked to
    /// upload) and is drawn again from the page by identity, clipped at the frame's edge.
    #[test]
    fn a_glyph_is_kept_once_and_drawn_by_identity() {
        let mut batch = batch((8, 4));
        let at = (1, 1);
        assert!(!batch.record(Primitive::Glyph { glyph: glyph(7), at, colour: 0xff, cover: None }));
        assert!(batch.quads.is_empty(), "nothing recorded when not held");
        let mut values = [0.0, 0.5, 1.0, 1.0, 0.0, 0.25];
        let cover = Coverage { width: 3, height: 2, values: &mut values };
        let given = Primitive::Glyph { glyph: glyph(7), at, colour: 0x00ff, cover: Some(&cover) };
        assert!(batch.record(given));
        assert_eq!((batch.glyph_count(), batch.pages.len()), (1, 1));
        assert_eq!(batch.pages[0].dirty, Some((0, PAGE)), "a new page uploads whole");
        assert_eq!(batch.pages[0].texels[..3], [0x00ff_ffff, 0x80ff_ffff, 0xffff_ffff]);
        assert_eq!(batch.pages[0].texels[PAGE as usize + 2], 0x40ff_ffff, "a quarter");
        assert!(batch.record(Primitive::Glyph {
            glyph: glyph(7),
            at: (6, 3),
            colour: 0,
            cover: None
        }));
        let [first, second] = batch.quads[..] else { panic!("two quads") };
        assert_eq!(
            (first.source, first.pixels, first.colour),
            (Source::Glyphs(0), [1, 1, 4, 3], 0xff00_00ff)
        );
        assert_eq!(first.corners[0], [0.5, 0.5], "the cell's first texel");
        assert_eq!(second.pixels, [6, 3, 8, 4], "cut at the frame");
        assert_eq!(second.mode, Mode::Blend);
        batch.pages[0].dirty = None;
        let mut more = [1.0f32; 6];
        let cover = Coverage { width: 3, height: 2, values: &mut more };
        let given = Primitive::Glyph { glyph: glyph(8), at, colour: 0, cover: Some(&cover) };
        assert!(batch.record(given));
        assert_eq!(batch.pages[0].dirty, Some((0, 2)), "only the new cell's rows");
        assert_eq!(batch.pages[0].texels[4], 0xffff_ffff, "on the same shelf, a texel on");
    }

    /// A snapshot image is kept by id and the version it was drawn at: asked for without its
    /// pixels at the same version, it is placed from the batch; at another version, or one the
    /// batch never saw, it is refused so the caller draws it again.
    #[test]
    fn an_image_is_held_by_its_version() {
        let mut batch = batch((6, 6));
        let texels = [0xff11_2233u32; 4];
        let picture = Picture { width: 2, height: 2, texels: &texels };
        let shot = Snapshot { id: 9, version: 3 };
        let ask = |batch: &mut Batch, shot| {
            batch.record(Primitive::Image { snapshot: shot, at: (-1, 2), picture: None })
        };
        assert!(!ask(&mut batch, shot), "never seen");
        let given = Primitive::Image {
            snapshot: shot,
            at: (4, 4),
            picture: Some((picture, Mode::Replace)),
        };
        assert!(batch.record(given));
        assert!(batch.images[&9].fresh);
        assert!(ask(&mut batch, shot), "held at this version");
        assert!(!ask(&mut batch, Snapshot { id: 9, version: 4 }), "another version");
        assert!(!ask(&mut batch, Snapshot { id: 8, version: 3 }), "another image");
        let [first, again] = batch.quads[..] else { panic!("two quads") };
        assert_eq!((first.pixels, first.source), ([4, 4, 6, 6], Source::Image(9)));
        assert_eq!(again.pixels, [0, 2, 1, 4], "cut at the left edge");
        assert_eq!(again.corners[0], [1.5, 0.5], "from its second column");
    }

    /// The atlas page packs cells in shelves, a texel apart: along a row, to a new shelf when
    /// the row is full, and not at all when the page has no height left.
    #[test]
    fn a_page_packs_cells_in_shelves() {
        let mut page = Page::new();
        assert_eq!(page.place((10, 5)), Some((0, 0)));
        assert_eq!(page.place((10, 7)), Some((11, 0)), "a texel to the right");
        assert_eq!(page.place((PAGE - 5, 3)), Some((0, 8)), "the row is full: a shelf below");
        assert_eq!(page.place((4, 1)), Some((PAGE - 4, 8)), "a gap's width left on that shelf");
        let mut tall = Page::new();
        assert_eq!(tall.place((10, PAGE)), Some((0, 0)));
        assert_eq!(tall.place((PAGE, 5)), None, "no height left");
        tall.touch((5, 3));
        tall.touch((2, 1));
        assert_eq!(tall.dirty, Some((0, PAGE)), "the new page was whole already");
    }

    /// Full-page cells fill the atlas's pages one each; the next finds no room, is counted
    /// dropped, and the atlas starts again at the next frame, forgetting its glyphs.
    #[test]
    fn a_full_atlas_starts_again_next_frame() {
        let mut batch = batch((16, 16));
        let mut values = vec![1.0f32; (PAGE * PAGE) as usize];
        for n in 0..=u16::try_from(PAGES_MAX).unwrap() {
            let cover = Coverage { width: PAGE, height: PAGE, values: &mut values };
            let at = (0, 0);
            batch.record(Primitive::Glyph { glyph: glyph(n), at, colour: 0, cover: Some(&cover) });
        }
        assert_eq!(
            (batch.pages.len(), batch.glyph_count()),
            (PAGES_MAX as usize, PAGES_MAX as usize)
        );
        assert_eq!(batch.dropped, 1, "the fifth found no room");
        assert_eq!(batch.quads.len(), PAGES_MAX as usize);
        batch.begin((16, 16));
        assert_eq!((batch.pages.len(), batch.glyph_count(), batch.quads.len()), (0, 0, 0));
        let held =
            batch.record(Primitive::Glyph { glyph: glyph(0), at: (0, 0), colour: 0, cover: None });
        assert!(!held, "forgotten");
    }

    /// A frame holds `QUADS_MAX` quads; the rest are counted, not kept, and the next frame
    /// starts empty.
    #[test]
    fn a_frame_holds_a_bounded_number_of_quads() {
        let mut batch = batch((2, 2));
        let rectangle = Primitive::Rectangle { pixels: [0, 0, 1, 1], colour: 0, alpha: 255 };
        for _ in 0..QUADS_MAX + 3 {
            batch.record(rectangle);
        }
        assert_eq!((batch.quads.len(), batch.dropped), (QUADS_MAX, 3));
        batch.begin((2, 2));
        assert!(batch.quads.is_empty());
        assert_eq!(batch.size(), (2, 2));
    }
}

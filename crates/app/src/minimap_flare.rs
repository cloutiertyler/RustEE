//! The minimap's flash: the bitmap `textures\Flare` (`InitializeFlareBitmaps_0065e432`, the
//! third of `EEUIMiniMap`'s `GEBitmap`s, `DAT_009432e8`) at an announced attack's or a flare's
//! map point. `EEUIMiniMap::CopyData` (0065df8a) scales it by 0.75 of the window over 800 × 600
//! on each axis and centres it on the point, and colours it (`GEBitmap::SetColor`) red
//! (`DAT_009432c0`) and white (`DAT_009432b0`) by turns, a frame each. The control's other two
//! bitmaps are the minimap itself: the ground texture and the cell layer
//! (`notes/rendering.md` 10.10), so nothing else is placed on it.

use view::interface::{Canvas, Picture};
use view::layout::Rectangle;

/// The bitmap's scale on the 800 × 600 design (`DAT_008257b0`), and that design's sides
/// (`DAT_008358a8` and `DAT_0082cbcc` are their inverses).
const SCALE: f32 = 0.75;
const DESIGN: (f32, f32) = (800.0, 600.0);
const _: () = assert!(SCALE > 0.0 && DESIGN.0 > DESIGN.1);

/// A picture's sides and its `0xAARRGGBB` texels.
type Texels = (u32, u32, Vec<u32>);

/// The bitmap as it is and as the red tint leaves it, its green and blue gone.
#[derive(Debug, Default)]
pub struct Flare {
    white: Option<Texels>,
    red: Option<Texels>,
}

impl Flare {
    /// Reads the user's bitmap; without it nothing flashes.
    pub fn load(root: &std::path::Path) -> Flare {
        let white = crate::scene::picture(&root.join("game/data/textures/flare.sst"));
        let red = white.as_ref().map(|(width, height, texels)| (*width, *height, reddened(texels)));
        assert_eq!(white.is_some(), red.is_some(), "both tints or neither");
        assert!(white.as_ref().is_none_or(|w| w.2.len() == (w.0 * w.1) as usize), "whole");
        Flare { white, red }
    }

    /// Draws the bitmap centred on frame pixel `at`, tinted `red` or not. Returns the pixels
    /// written.
    pub fn draw(
        &self,
        (at, red): ((f32, f32), bool),
        (width, height): (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let tint = if red { &self.red } else { &self.white };
        let Some((across, down, texels)) = tint else { return 0 };
        assert!(at.0.is_finite() && at.1.is_finite(), "a pixel");
        #[allow(clippy::cast_precision_loss, reason = "a frame's pixels and a small bitmap")]
        let (screen, size) = ((width as f32, height as f32), (*across as f32, *down as f32));
        let target = place(at, screen, size);
        let whole = Rectangle { left: 0.0, top: 0.0, right: screen.0, bottom: screen.1 };
        let source = Rectangle { left: 0.0, top: 0.0, right: size.0, bottom: size.1 };
        let picture = Picture { width: *across, height: *down, texels };
        let mut frame = pixels.frame(width, height);
        let drawn = view::interface::blit(&mut frame, (target, whole), picture, source, true);
        assert!(u64::from(drawn) <= u64::from(width) * u64::from(height), "each pixel once");
        drawn
    }
}

/// Where a bitmap `size` texels large goes on a window `screen` pixels large, centred on `at`:
/// the original's corner is the point less half (`DAT_0082b37c`, 0.375) the scaled size.
fn place(at: (f32, f32), screen: (f32, f32), size: (f32, f32)) -> Rectangle {
    let half =
        (size.0 * SCALE * 0.5 * screen.0 / DESIGN.0, size.1 * SCALE * 0.5 * screen.1 / DESIGN.1);
    let placed = Rectangle {
        left: at.0 - half.0,
        top: at.1 - half.1,
        right: at.0 + half.0,
        bottom: at.1 + half.1,
    };
    assert!(half.0 >= 0.0 && half.1 >= 0.0, "a size of no negative side");
    assert!(placed.left <= placed.right && placed.top <= placed.bottom, "a rectangle");
    placed
}

/// `texels` with only their red and their alpha (the colour 1, 0, 0 multiplied in).
fn reddened(texels: &[u32]) -> Vec<u32> {
    let red: Vec<u32> = texels.iter().map(|t| t & 0xffff_0000).collect();
    assert_eq!(red.len(), texels.len(), "a texel each");
    assert!(red.iter().all(|t| t.trailing_zeros() >= 16), "no green, no blue");
    red
}

#[cfg(test)]
mod tests {
    use super::{Flare, place, reddened};
    use view::interface::Canvas;

    /// The 16-texel bitmap is 12 pixels at 800 × 600 and twice that at 1600 × 1200, centred on
    /// its point; a wide window stretches it across as the original's two scales do.
    #[test]
    fn the_bitmap_is_three_quarters_of_its_size_on_the_design() {
        let at = |screen| place((100.0, 50.0), screen, (16.0, 16.0));
        let small = at((800.0, 600.0));
        assert_eq!((small.left, small.top, small.right, small.bottom), (94.0, 44.0, 106.0, 56.0));
        let large = at((1600.0, 1200.0));
        assert_eq!((large.left, large.right), (88.0, 112.0));
        let wide = at((1600.0, 600.0));
        assert_eq!((wide.right - wide.left, wide.bottom - wide.top), (24.0, 12.0));
    }

    /// The red frame keeps the bitmap's red and alpha; the white one is the bitmap. A missing
    /// bitmap draws nothing.
    #[test]
    fn the_tints_alternate_the_bitmaps_colour() {
        assert_eq!(reddened(&[0xff80_ff40, 0x10ff_ffff]), [0xff80_0000, 0x10ff_0000]);
        let white = Some((16, 16, vec![0xffff_ffff; 256]));
        let flare = Flare { white, red: Some((16, 16, reddened(&[0xffff_ffff; 256]))) };
        let drawn = |flare: &Flare, red| {
            let mut pixels = vec![0u32; 800 * 600];
            let mut canvas = Canvas::new(&mut pixels);
            let count = flare.draw(((40.0, 40.0), red), (800, 600), &mut canvas);
            (count, pixels.iter().copied().find(|p| *p != 0))
        };
        assert_eq!(drawn(&flare, true).1, Some(0x00ff_0000));
        assert_eq!(drawn(&flare, false).1, Some(0x00ff_ffff));
        assert_eq!(drawn(&Flare::default(), true), (0, None));
    }
}

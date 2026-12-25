//! Interface layout (`notes/interface.md`): where a form or control sits inside its parent.
//!
//! Each of a control's four edges has an offset and a kind (`UILayoutUtility`, the engine's
//! `GetHorizontalPoint` and `GetVerticalPoint`, 10076099 and 10076127). The near edges are left
//! and top, the far edges right and bottom; y grows downward. The rectangle is rounded to whole
//! pixels, and with exclusive coordinates one pixel comes off the right and the bottom
//! (`CalculateRectangle`, 10076012).

/// A rectangle in pixels, y downward.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rectangle {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// How an edge's offset places it in the parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Pixels from the parent's near edge (type 0).
    FromNear,
    /// Pixels after the parent's centre (type 1).
    AfterCentre,
    /// Pixels before the parent's centre (type 2).
    BeforeCentre,
    /// Pixels from the parent's far edge (type 3).
    FromFar,
    /// A fraction of the parent's extent from its near edge (type 4).
    Fraction,
    /// Pixels from this rectangle's own near edge: a width or a height (type 5). Only a far
    /// edge can be placed this way.
    FromOwnNear,
}

impl Kind {
    /// The kind a database stores, or `None` for one the engine does not place (it places such
    /// an edge at 0).
    pub fn from_stored(stored: u32) -> Option<Kind> {
        let kind = match stored {
            0 => Kind::FromNear,
            1 => Kind::AfterCentre,
            2 => Kind::BeforeCentre,
            3 => Kind::FromFar,
            4 => Kind::Fraction,
            5 => Kind::FromOwnNear,
            _ => return None,
        };
        assert!(stored <= 5);
        assert!((stored == 5) == (kind == Kind::FromOwnNear), "only kind 5 measures from itself");
        Some(kind)
    }
}

/// One edge: its kind and offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub kind: Option<Kind>,
    pub offset: f32,
}

/// A rectangle's four edges, as a form or control record gives them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub left: Edge,
    pub top: Edge,
    pub right: Edge,
    pub bottom: Edge,
}

/// Where an edge lands between `near` and `far`, with `own_near` this rectangle's own near edge
/// for [`Kind::FromOwnNear`]. An edge of no known kind lands at 0, as the engine places it.
fn point(edge: Edge, near: f32, far: f32, own_near: Option<f32>) -> f32 {
    let extent = far - near;
    let placed = match edge.kind {
        Some(Kind::FromNear) => near + edge.offset,
        Some(Kind::AfterCentre) => near + extent * 0.5 + edge.offset,
        Some(Kind::BeforeCentre) => near + extent * 0.5 - edge.offset,
        Some(Kind::FromFar) => far - edge.offset,
        Some(Kind::Fraction) => near + extent * edge.offset,
        // A near edge placed by itself has nothing to measure from; the engine's lookup would
        // recurse, so it lands at 0 here.
        Some(Kind::FromOwnNear) => own_near.map_or(0.0, |own| own + edge.offset),
        None => 0.0,
    };
    assert!(placed.is_finite() || !edge.offset.is_finite() || !extent.is_finite());
    assert!(
        edge.kind != Some(Kind::FromOwnNear) || own_near.is_some() || placed == 0.0,
        "only a far edge measures from its own near edge"
    );
    placed
}

/// Rounds to the nearest whole pixel as `GERectangle::RoundToNearest` (10003d96) does: the floor
/// of the value plus a half, so halves round up.
fn round(value: f32) -> f32 {
    if !value.is_finite() || value.abs() >= 8_388_608.0 {
        return value;
    }
    let raised = value + 0.5;
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "bounded")]
    let mut whole = raised as i32 as f32;
    if whole > raised {
        whole -= 1.0;
    }
    assert!(whole <= raised && raised - whole < 1.0, "the floor of value plus a half");
    assert!((whole - value).abs() <= 0.5, "the nearest whole number");
    whole
}

impl Layout {
    /// The rectangle this layout gives inside `parent`, rounded to whole pixels; with
    /// `exclusive`, one pixel off the right and the bottom.
    pub fn place(&self, parent: &Rectangle, exclusive: bool) -> Rectangle {
        let left = point(self.left, parent.left, parent.right, None);
        let top = point(self.top, parent.top, parent.bottom, None);
        assert!(
            self.left.kind != Some(Kind::FromOwnNear) || left == 0.0,
            "no near edge from itself"
        );
        let right = point(self.right, parent.left, parent.right, Some(left));
        let bottom = point(self.bottom, parent.top, parent.bottom, Some(top));
        let mut placed = Rectangle {
            left: round(left),
            top: round(top),
            right: round(right),
            bottom: round(bottom),
        };
        if exclusive {
            placed.right -= 1.0;
            placed.bottom -= 1.0;
        }
        assert!(
            !exclusive || placed.right == round(right) - 1.0 || !right.is_finite(),
            "a pixel off"
        );
        assert!(round(placed.top) == placed.top || !placed.top.is_finite(), "whole pixels");
        assert!(round(placed.right) == placed.right || !placed.right.is_finite(), "whole pixels");
        assert!(round(placed.left) == placed.left || !placed.left.is_finite(), "whole pixels");
        assert!(
            round(placed.bottom) == placed.bottom || !placed.bottom.is_finite(),
            "whole pixels"
        );
        placed
    }

    /// The pixels the control covers in `parent`, right and bottom exclusive, as the port draws
    /// and hit-tests every rectangle. The original's rectangle ends on its last pixels, and the
    /// engine draws through them: `DrawTiledBackground` (1007d00f) spaces its tiles a tile's
    /// extent and one pixel apart, so a tile reaches the pixel before the next. An `exclusive`
    /// form takes a pixel off the far edges; any other is laid out in a parent whose own far
    /// edges are a pixel less (`UIControlsTable::CreateControl` 1006910b and the backgrounds'
    /// table alike). Either way the pixel comes back on here, so that pieces whose rectangles
    /// share an edge before rounding leave no pixel between them at any size. In a frame so small
    /// that its far edges come before its near ones the control covers no pixel.
    pub fn pixels(&self, parent: &Rectangle, exclusive: bool) -> Rectangle {
        let off = if exclusive { 0.0 } else { 1.0 };
        let within =
            Rectangle { right: parent.right - off, bottom: parent.bottom - off, ..*parent };
        let placed = self.place(&within, exclusive);
        let right = (placed.right + 1.0).max(placed.left);
        let bottom = (placed.bottom + 1.0).max(placed.top);
        let pixels = Rectangle { right, bottom, ..placed };
        assert!(pixels.left == placed.left && pixels.top == placed.top, "near edges as placed");
        assert!(pixels.right == round(pixels.right) || !pixels.right.is_finite(), "whole pixels");
        pixels
    }
}

#[cfg(test)]
mod tests {
    use super::{Edge, Kind, Layout, Rectangle};

    fn edge(kind: u32, offset: f32) -> Edge {
        Edge { kind: Kind::from_stored(kind), offset }
    }

    /// Each kind places an edge as the engine's lookup does, in an 800 × 600 parent at (0, 0).
    #[test]
    fn each_kind_places_an_edge() {
        let screen = Rectangle { left: 0.0, top: 0.0, right: 800.0, bottom: 600.0 };
        // Full screen: near edges at 0, far edges 0 from the far side.
        let full = Layout {
            left: edge(0, 0.0),
            top: edge(0, 0.0),
            right: edge(3, 0.0),
            bottom: edge(3, 0.0),
        };
        assert_eq!(full.place(&screen, false), screen);
        // Fractions: the middle half.
        let half = Layout {
            left: edge(4, 0.25),
            top: edge(4, 0.25),
            right: edge(4, 0.75),
            bottom: edge(4, 0.75),
        };
        assert_eq!(
            half.place(&screen, false),
            Rectangle { left: 200.0, top: 150.0, right: 600.0, bottom: 450.0 }
        );
        // Centred, 100 wide and 40 high, by centre offsets and by own-near sizes.
        let centred = Layout {
            left: edge(2, 50.0),
            top: edge(2, 20.0),
            right: edge(1, 50.0),
            bottom: edge(1, 20.0),
        };
        let sized = Layout {
            left: edge(2, 50.0),
            top: edge(2, 20.0),
            right: edge(5, 100.0),
            bottom: edge(5, 40.0),
        };
        let expected = Rectangle { left: 350.0, top: 280.0, right: 450.0, bottom: 320.0 };
        assert_eq!(centred.place(&screen, false), expected);
        assert_eq!(sized.place(&screen, false), expected);
        // Exclusive coordinates take a pixel off the far edges; halves round up, also below 0.
        let odd = Layout {
            left: edge(0, 10.5),
            top: edge(0, 0.0),
            right: edge(0, 20.4),
            bottom: edge(0, 9.6),
        };
        assert_eq!(
            odd.place(&screen, true),
            Rectangle { left: 11.0, top: 0.0, right: 19.0, bottom: 9.0 }
        );
        // An unknown kind lands at 0, and a near edge cannot measure from itself.
        let negative = Layout {
            left: edge(0, -10.5),
            top: edge(0, -0.4),
            right: edge(0, 0.0),
            bottom: edge(0, 0.0),
        };
        let placed = negative.place(&screen, false);
        assert_eq!((placed.left, placed.top), (-10.0, 0.0));
        let odd_kinds = Layout {
            left: edge(9, 30.0),
            top: edge(5, 30.0),
            right: edge(3, 0.0),
            bottom: edge(3, 0.0),
        };
        let placed = odd_kinds.place(&screen, false);
        assert_eq!((placed.left, placed.top), (0.0, 0.0));
    }

    /// Pieces laid side by side by fractions, each one's far edge the next one's near edge, as
    /// the in-game form's panels are: at whole and fractional scales of an 800-pixel design, in
    /// forms with and without exclusive coordinates, their pixels meet with none between them
    /// or shared, and reach from the parent's first pixel to its last. The placed rectangle of
    /// an exclusive form still ends on its last pixel, as the engine's does.
    #[test]
    fn adjacent_pieces_cover_every_pixel_at_every_scale() {
        let fractions = [0.0, 0.125, 0.333_333, 0.5, 0.71, 0.849_166_7, 0.998_75, 1.0];
        for extent in [640u16, 800, 1001, 1024, 1366, 1608, 1920] {
            let across = f32::from(extent);
            let parent = Rectangle { left: 0.0, top: 0.0, right: across, bottom: 720.0 };
            for exclusive in [false, true] {
                let pieces: [Rectangle; 7] = core::array::from_fn(|i| {
                    let layout = Layout {
                        left: edge(4, fractions[i]),
                        top: edge(4, fractions[i]),
                        right: edge(4, fractions[i + 1]),
                        bottom: edge(4, fractions[i + 1]),
                    };
                    layout.pixels(&parent, exclusive)
                });
                assert_eq!((pieces[0].left, pieces[0].top), (0.0, 0.0), "from the first pixel");
                assert_eq!(pieces[6].right, parent.right, "to the last across at {extent}");
                assert_eq!(pieces[6].bottom, parent.bottom, "and down");
                for pair in pieces.windows(2) {
                    // A form that is not exclusive lays its pieces a pixel over each other.
                    let over = if exclusive { 0.0 } else { 1.0 };
                    assert_eq!(pair[0].right, pair[1].left + over, "across at {extent}");
                    assert_eq!(pair[0].bottom, pair[1].top + over, "down at {extent}");
                }
            }
        }
    }

    /// The premade civilizations' OK button (control 3228) at 1024 by 768 covers the pixels it
    /// has in a picture of the original's, which lays the form out a pixel smaller: on the whole
    /// screen its top would be 654.
    #[test]
    fn a_form_that_is_not_exclusive_is_laid_out_a_pixel_smaller() {
        let screen = Rectangle { left: 0.0, top: 0.0, right: 1024.0, bottom: 768.0 };
        let button = Layout {
            left: edge(4, 384.481 / 1024.0),
            top: edge(4, 653.89 / 768.0),
            right: edge(4, 640.801 / 1024.0),
            bottom: edge(4, 0.882),
        };
        let pixels = button.pixels(&screen, false);
        assert_eq!((pixels.left, pixels.top, pixels.right), (384.0, 653.0, 641.0));
        assert_eq!(button.place(&screen, false).top, 654.0, "on the whole screen");
    }

    /// A placed rectangle inside a parent away from the origin moves with it.
    #[test]
    fn placement_is_relative_to_the_parent() {
        let parent = Rectangle { left: 100.0, top: 50.0, right: 300.0, bottom: 250.0 };
        let layout = Layout {
            left: edge(0, 10.0),
            top: edge(4, 0.5),
            right: edge(3, 10.0),
            bottom: edge(5, 20.0),
        };
        assert_eq!(
            layout.place(&parent, false),
            Rectangle { left: 110.0, top: 150.0, right: 290.0, bottom: 170.0 }
        );
    }
}

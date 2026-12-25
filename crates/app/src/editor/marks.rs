//! What the editor draws over its map for the units chosen: their selection rings and their
//! status bars, as a game draws them, and the box a drag spans.
//!
//! The editor marks a unit chosen on the unit itself (`AddToSelection` 0058e1e7 sets its byte
//! `+0x29`, `RemoveFromSelection` 0058f753 clears it), and the renderer, when the editor runs
//! (`DAT_0091986c`), takes a marked unit down the path a game takes the person's selected ones:
//! `FillRenderRecord_00502622` and 00501c5e give it its selection size, its health and its mana.
//! While a drag is under way it does the same for the units the box holds
//! (`BuildObjectRenderQueues_00503b83` gathers them with `CollectUnitsOfClassInFrustum_0050f45a`
//! from the Units tab's box or the trigger screen's, control 0x855). No unit shows its bars for
//! being under the mouse: the pick is skipped in the editor (00503e90). The box is the control's
//! own eight lines (`EEUICSelectUnits::DrawPolygons` 00643274).

use super::map_view::View;
use super::{Brush, Editing, Tab};
use crate::select::{Selection, UnitBars, drag_lines, line};
use view::scene::Camera;

/// The marks of one frame, and what they were found for: each unit drawn marked, where it
/// stands and how it is turned, and the history's length.
pub(super) struct Marks {
    /// The classes' ring sizes and bar heights, held as a game's selection holds them.
    sizes: Selection,
    found_for: (Vec<(u32, [u32; 11])>, usize),
    pub rings: Vec<view::rings::Ring>,
    bars: Vec<UnitBars>,
}

impl Marks {
    /// The marks over the loaded `units`, whose `models` give the bars' heights.
    pub(super) fn new(units: &crate::scene::Units, models: &[model::Model<'_>]) -> Marks {
        let mut sizes = Selection::new(1);
        sizes.bar_heights = crate::scene::bar_heights(units, models);
        sizes.ring_sizes = units.selection_sizes.clone();
        let marks = Marks { sizes, found_for: Default::default(), rings: vec![], bars: vec![] };
        assert!(marks.rings.is_empty(), "nothing marked yet");
        assert!(marks.bars.is_empty(), "nor barred");
        marks
    }

    /// Finds the marks for the units chosen and those in the box being dragged to `mouse`; they
    /// are found again only when a unit joins, leaves, moves or turns.
    pub(super) fn find(
        &mut self,
        editing: &mut Editing,
        brush: &Brush,
        (camera, mouse): (&Camera, (i32, i32)),
    ) {
        let view = editing.view;
        let mut ids = brush.selection.ids().to_vec();
        if let Some(span) = drag_span(view, brush, mouse) {
            ids.extend(editing.boxed(camera, span));
        }
        let mut seen = std::collections::BTreeSet::new();
        ids.retain(|id| seen.insert(*id));
        let stands = |id: &u32| {
            let placed = editing.placed[editing.drawn(*id)?];
            let mut key = [0u32; 11];
            (key[0], key[1]) = (placed.x.to_bits(), placed.y.to_bits());
            key[2..].copy_from_slice(&placed.rotation.map(f32::to_bits));
            Some((*id, key))
        };
        let wanted: Vec<_> = ids.iter().filter_map(stands).collect();
        let wanted = (wanted, editing.undo.len());
        if wanted == self.found_for {
            return;
        }
        (self.rings, self.bars) = (Vec::new(), Vec::new());
        if !wanted.0.is_empty() {
            let sizes = &self.sizes;
            let found = editing.with_world(|world| {
                let living = || wanted.0.iter().filter_map(|(id, _)| world.unit(*id));
                let rings = living().filter_map(|unit| sizes.ring_of(world, unit)).collect();
                let bars = living().filter_map(|unit| sizes.bars_of(world, unit)).collect();
                (rings, bars)
            });
            (self.rings, self.bars) = found.unwrap_or_default();
        }
        assert!(self.rings.len() <= wanted.0.len(), "a ring a unit at most");
        assert!(self.bars.len() <= wanted.0.len(), "its bars once");
        self.found_for = wanted;
    }

    /// Draws the bars and the box over the map's view, `pixels` of the view's size; a bar's size
    /// follows the whole `frame`'s (`DrawHealthBars_0050bc0b`).
    pub(super) fn draw(
        &self,
        (view, brush): (View, &Brush),
        (camera, mouse): (&Camera, (i32, i32)),
        frame: (u32, u32),
        pixels: &mut [u32],
    ) {
        let size = view.size();
        assert_eq!(pixels.len(), (size.0 * size.1) as usize, "the view's pixels");
        let mut canvas = view::interface::Canvas::new(pixels);
        for bars in &self.bars {
            bars.draw((camera, size, frame), &mut canvas);
        }
        if let Some(span) = drag_span(view, brush, mouse) {
            for (segment, colour) in drag_lines(span) {
                line(&mut canvas, size, segment, colour);
            }
        }
        assert!(self.bars.len() <= self.found_for.0.len(), "bars of the units marked");
    }
}

/// The box a drag spans on the map's view, `(left, top, right, bottom)`, from the press to the
/// `mouse`, which the original keeps inside the map (`StartMouseDragBox` 00643852 clips the
/// cursor to it); none until the mouse has moved as far as a drag must.
pub(super) fn drag_span(
    view: View,
    brush: &Brush,
    mouse: (i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    let from = brush.lasso.filter(|_| matches!(brush.tab, Tab::Units | Tab::Triggers))?;
    if !brush.dragging && !crate::presses::dragged(from, mouse) {
        return None;
    }
    let (a, b) = (view.pixel(from), view.inside(mouse));
    let span = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
    assert!(span.0 <= span.2 && span.1 <= span.3, "an upright box");
    assert!(b.0 >= 0 && b.1 >= 0, "inside the view");
    Some(span)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{root, waterloo};
    use super::{Marks, drag_span};
    use view::scene::Camera;

    /// With the user's data, the units chosen in the editor have the rings and bars a game
    /// draws, and those in the box being dragged show them before the button goes up
    /// (00503b83); with nothing chosen nothing is drawn. The picture of both goes to
    /// `game/compare/port-editor-marks.bmp`.
    #[test]
    fn chosen_and_boxed_units_are_marked() {
        let Some((mut editing, copy)) = waterloo("marks") else { return };
        let path = copy.to_str().unwrap().to_owned();
        let units = crate::scene::Units::from_path_with(&root(), &path, &[]).unwrap();
        let models = crate::scene::models_of(&units);
        let words = super::super::Words::load(&root(), editing.world.colours.len());
        let mut brush = super::super::Brush::new(&editing, &words);
        brush.tab = super::Tab::Units;
        let frame = crate::display::frame();
        editing.reframe(&brush, frame);
        let mut marks = Marks::new(&units, &models);
        let at = (0..editing.ids.len())
            .find(|at| {
                let (id, sizes) = (editing.ids[*at], &marks.sizes);
                let found = editing.with_world(|world| {
                    let unit = world.unit(id)?;
                    sizes.bars_of(world, unit)?;
                    sizes.ring_of(world, unit)
                });
                found.ok().flatten().is_some()
            })
            .expect("a unit with a ring and bars");
        let (id, unit) = (editing.ids[at], editing.placed[at]);
        let camera = Camera::perspective((unit.x, unit.y), 0.0, 1.0);
        marks.find(&mut editing, &brush, (&camera, (0, 0)));
        assert!(marks.rings.is_empty() && marks.bars.is_empty(), "nothing chosen");
        brush.selection.add(id, false);
        marks.find(&mut editing, &brush, (&camera, (0, 0)));
        assert_eq!((marks.rings.len(), marks.bars.len()), (1, 1), "the unit chosen");
        let size = editing.view.size();
        let mut pixels = vec![0u32; (size.0 * size.1) as usize];
        marks.draw((editing.view, &brush), (&camera, (0, 0)), frame, &mut pixels);
        assert!(pixels.iter().any(|p| *p != 0), "its bar");
        // A drag over the view marks every unit it holds, the chosen one once.
        let left = i32::try_from(frame.0 - size.0).unwrap();
        let (low, high) = ((left, 0), (i32::try_from(frame.0).unwrap() - 1, 300));
        brush.lasso = Some(low);
        assert_eq!(drag_span(editing.view, &brush, (left + 1, 1)), None, "not yet a drag");
        let span = drag_span(editing.view, &brush, high).expect("a drag");
        let held = editing.boxed(&camera, span);
        marks.find(&mut editing, &brush, (&camera, high));
        assert!(marks.found_for.0.len() >= held.len(), "the boxed units");
        assert!(held.iter().all(|h| marks.found_for.0.iter().any(|(id, _)| id == h)), "each");
        marks.draw((editing.view, &brush), (&camera, high), frame, &mut pixels);
        super::super::tests::write_picture("port-editor-marks.bmp", size, &pixels);
        std::fs::remove_file(&copy).unwrap();
    }
}

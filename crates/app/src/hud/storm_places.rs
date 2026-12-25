//! Where a form's controls are, for the storm to press (`crate::storm`).

use super::Hud;
use view::layout::{Layout, Rectangle};

/// A pixel inside `place` for each corner a control may be pressed at differently: its middle,
/// and near its two ends, where a slider's, a list's and a combo box's parts are.
fn pixels(place: Rectangle) -> [(i32, i32); 3] {
    #[allow(clippy::cast_possible_truncation, reason = "pixels")]
    let at = |across: f32, down: f32| {
        let x = place.left + (place.right - place.left) * across;
        let y = place.top + (place.bottom - place.top) * down;
        (x as i32, y as i32)
    };
    assert!(place.left.is_finite() && place.top.is_finite(), "a place");
    assert!(place.right.is_finite() && place.bottom.is_finite(), "a place");
    [at(0.5, 0.5), at(0.05, 0.15), at(0.97, 0.9)]
}

impl Hud {
    /// The controls that show, whatever their kind: each one's middle and near its two ends.
    pub(crate) fn storm_places(&self, (width, height): (u32, u32)) -> Vec<(i32, i32)> {
        let parent = self.parent_on(width, height);
        let of = |layout: &Layout| layout.pixels(&parent, self.exclusive);
        let mut places: Vec<Rectangle> = Vec::new();
        let open = |control: &u32| self.control_open(*control);
        places.extend(self.clickable.iter().filter(|(_, c)| open(c)).map(|(l, _)| of(l)));
        places.extend(
            self.widgets.items().iter().filter(|w| open(&w.position)).map(|w| of(&w.layout)),
        );
        places.extend(self.lists.iter().map(of));
        places.extend(self.tab_lists.iter().map(|(_, l)| of(l)));
        places.extend(self.text_areas.iter().map(|(l, _)| of(l)));
        places.extend(self.upgrade_buttons.iter().map(|(_, l)| of(l)));
        places.extend(self.player_rows.values().flatten().flatten().map(of));
        places.extend(self.art.portrait.iter().map(of));
        places.extend(self.art.icon_bar.iter().map(|(l, ..)| of(l)));
        places.extend(self.combos.values().map(|(caption, ..)| of(&caption.layout)));
        if let Some(combo) = self.open_combo.get() {
            places.extend(self.combo_list_place(combo, 8, (width, height)).map(|(place, _)| place));
        }
        assert!(places.iter().all(|p| p.right >= p.left), "rectangles");
        assert!(places.iter().all(|p| p.bottom >= p.top), "rectangles");
        places.into_iter().flat_map(pixels).collect()
    }

    /// Near the near end of each combo box.
    pub(crate) fn storm_combos(&self, (width, height): (u32, u32)) -> Vec<(i32, i32)> {
        let parent = self.parent_on(width, height);
        let boxes = self.combos.values();
        assert!(width > 0 && height > 0, "a frame");
        assert!(boxes.len() < 64, "a form's boxes");
        boxes.map(|(c, ..)| pixels(c.layout.pixels(&parent, self.exclusive))[1]).collect()
    }

    /// The middle of the button at `position`.
    pub(crate) fn storm_place(&self, position: u32, size: (u32, u32)) -> Option<(i32, i32)> {
        let parent = self.parent_on(size.0, size.1);
        assert!(size.0 > 0 && size.1 > 0, "a frame");
        assert!(position > 0, "a control");
        let button = self.clickable.iter().find(|(_, c)| *c == position)?;
        Some(pixels(button.0.pixels(&parent, self.exclusive))[0])
    }

    /// The command squares that hold a button now.
    pub(crate) fn storm_squares(&self, (width, height): (u32, u32)) -> Vec<(i32, i32)> {
        let parent = self.parent_on(width, height);
        let shown = self.panel_now.get().squares;
        assert!(self.grid.iter().all(|(slot, _)| *slot < 96), "a bit a square");
        assert!(width > 0 && height > 0, "a frame");
        let held = self.grid.iter().filter(|(slot, _)| shown & 1u128 << slot != 0);
        held.map(|(_, l)| pixels(l.pixels(&parent, self.exclusive))[0]).collect()
    }
}

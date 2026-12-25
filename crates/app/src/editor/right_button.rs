//! The right mouse button on the map, which each tab's own control takes.
//!
//! - **Units** (`EESEUICCommandUnits`, the game's `EEUICCommandUnits` with three slots of its
//!   own; `EESEUnit::UpdateMouse` 0058c4f1 gives it the press): the press (slot 34, 00587146)
//!   keeps the ground point, clears the drag (`+0xb9`) and always counts the selection as one a
//!   drag turns (`+0xb8` set to 1). The moves (slot 16, 005870b0) run the game's
//!   (`crate::command_drag`) and, once it is a drag, turn the selection to the angle from the
//!   press to the pointer (`FUN_0059a6dc`, `EESEARotateUnits::Execute` 0059a63f: the units that
//!   turn). The release (slot 18, 005870e0) of a press that never became a drag deletes the
//!   unit the picker finds under the pointer (`FUN_0050ec37`, `Editing::unit_under`;
//!   `EESEADeleteUnit` by its id, 005968c5), and nothing when it finds none.
//! - **Elevation** (`EEUIFSEPaintElevation`): the press (0059474e) keeps the ground point, its
//!   tile, that tile's level and the brush's radius; the moves (0059449f) pull the tile up or
//!   down, the pointer's ray met with the upright plane through the press whose normal is
//!   (1, -1, 0), and dab the brush there at the level reached.
//!
//! The other tabs' maps do nothing with the button.

use super::{Brush, Editing, Mode, Tab};
use platform::{Button, Event};

/// `_DAT_00825f50`: what is added to a height's level before it loses its fraction.
const LEVEL_ALLOWANCE: f32 = 1e-5;
/// Levels a unit of height: hills' (`_DAT_0082fd2c`, twice the root of six), cliffs'
/// (`_DAT_0082fd28`, a quarter of it), and the one a vertex is measured by against either
/// (`_DAT_0082fd30`, half of it).
const HILL_LEVELS: f32 = 4.898_979_7;
const CLIFF_LEVELS: f32 = 1.224_744_9;
const VERTEX_LEVELS: f32 = 2.449_489_8;
/// A hill level's height (`_DAT_0082fd34`).
const LEVEL_HEIGHT: f32 = 0.204_124_14;
/// The levels a drag may reach, a cliff's counted four times (0059449f: above -25, below 41).
const DRAG_LEVEL_MIN: i32 = -24;
const DRAG_LEVEL_MAX: i32 = 40;
const _: () = assert!(DRAG_LEVEL_MIN < DRAG_LEVEL_MAX, "a range of levels");

/// The elevation tab's press, held: the ground point, its tile, the tile's level when it was
/// pressed and the brush's radius then (`+0xbc`, `+0xd4`, `+0xe0` and `+0xdc`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pull {
    point: (f32, f32, f32),
    tile: (u32, u32),
    level: i32,
    radius: u32,
    /// Whether the map changed yet: the first change is the undo step.
    changed: bool,
}

/// What the right button holds.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Held {
    command: crate::command_drag::Control,
    pull: Option<Pull>,
}

impl Held {
    /// Whether the units tab's press has become a drag.
    #[cfg(test)]
    pub(super) fn turning(&self) -> bool {
        self.command.dragging()
    }
}

/// The level a drag asks for: the height `rise` of it above the sea in the brush's steps, or
/// none when the tile's vertex, at `vertex`, is there already (measured as 0059449f measures
/// it, by [`VERTEX_LEVELS`] for both brushes) or the level is out of range.
#[allow(clippy::cast_possible_truncation, reason = "the original's _ftol")]
fn pulled(mode: Mode, rise: f32, vertex: f32) -> Option<i32> {
    assert!(rise.is_finite() && vertex.is_finite(), "heights");
    let (per_height, steps) = match mode {
        Mode::Land => (HILL_LEVELS, 1),
        Mode::Water => (CLIFF_LEVELS, 4),
        Mode::Paths => return None,
    };
    let level = (rise * per_height + LEVEL_ALLOWANCE) as i32;
    let now = (vertex * VERTEX_LEVELS + LEVEL_ALLOWANCE) as i32;
    let reached = level.saturating_mul(steps);
    let allowed = (DRAG_LEVEL_MIN..=DRAG_LEVEL_MAX).contains(&reached) && level != now;
    assert!(!allowed || level.abs() <= DRAG_LEVEL_MAX, "a level the brush takes");
    allowed.then_some(level)
}

/// The height where the line through `a` and `b` meets the upright plane through `point` whose
/// normal is (1, -1, 0); none for a line along the plane.
fn height_on_plane([a, b]: [[f32; 3]; 2], point: (f32, f32, f32)) -> Option<f32> {
    let side = |p: [f32; 3]| (p[0] - point.0) - (p[1] - point.1);
    let (from, to) = (side(a), side(b));
    let height = a[2] + (b[2] - a[2]) * (from / (from - to));
    assert!(a.iter().chain(&b).all(|v| v.is_finite()), "a line");
    assert!(point.2.is_finite(), "a point");
    ((from - to).abs() > 1e-6 && height.is_finite()).then_some(height)
}

impl Editing {
    /// The level under `tile`'s vertex as a hill's (0059428d with the space bar held, whichever
    /// brush is chosen; 0059474e's press): its height in hill levels, rounded down.
    pub(super) fn level_at(&mut self, tile: (u32, u32)) -> Option<i32> {
        let height = self.world.map().ok()?.vertex_height(tile.0, tile.1)?;
        #[allow(clippy::cast_possible_truncation, reason = "a level")]
        let level = (height * HILL_LEVELS + LEVEL_ALLOWANCE).floor() as i32;
        assert!(height.is_finite(), "a vertex with a height");
        assert!(level.abs() < 1 << 16, "a level");
        Some(level)
    }

    /// The right button went down at `at` on the map.
    fn right_press(&mut self, brush: &mut Brush, camera: &view::scene::Camera, at: (i32, i32)) {
        let (size, at) = (self.view.size(), self.view.pixel(at));
        let Ok(map) = self.world.map() else { return };
        brush.right = Held::default();
        match brush.tab {
            Tab::Units if brush.placing.is_none() && brush.armed().is_empty() => {
                let ground = crate::select::pick_point(&map, camera, size, at);
                brush.right.command.press(at, ground, true);
            }
            Tab::Elevation => {
                // Without the water flag (`EEMap::GetLocationAt`'s last argument, 0).
                let projector = camera.projector(size.0.max(1), size.1.max(1));
                #[allow(clippy::cast_precision_loss, reason = "pixels")]
                let pixel = (at.0 as f32, at.1 as f32);
                let line = crate::picker::cursor_line(camera, &projector, pixel, size);
                let picked = line.and_then(|l| view::terrain_pick::pick(&map, &l, false));
                let Some(point) = picked.map(|p| p.point) else { return };
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a point of the map"
                )]
                let tile = (point[0].max(0.0) as u32, point[1].max(0.0) as u32);
                let height = map.vertex_height(tile.0, tile.1).unwrap_or(0.0);
                let Some(level) = self.level_at(tile) else { return };
                brush.right.pull = Some(Pull {
                    point: (point[0], point[1], height),
                    tile,
                    level,
                    radius: brush.radius(),
                    changed: false,
                });
            }
            _ => {}
        }
        assert!(!brush.right.command.dragging(), "a press is no drag");
        assert!(brush.right.pull.is_none_or(|pull| !pull.changed), "nothing dabbed yet");
    }

    /// The pointer moved to `at` with the right button held; whether the map changed.
    fn right_move(
        &mut self,
        brush: &mut Brush,
        camera: &view::scene::Camera,
        at: (i32, i32),
    ) -> bool {
        let (size, at) = (self.view.size(), self.view.pixel(at));
        let projector = camera.projector(size.0.max(1), size.1.max(1));
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let pixel = (at.0 as f32, at.1 as f32);
        let was = brush.right.command.dragging();
        brush
            .right
            .command
            .moved(at, size.1, |height| projector.ground_point(pixel, height, camera.rear()));
        if let Some(arrow) = brush.right.command.arrow() {
            if !was {
                self.checkpoint();
            }
            self.turn_selection(brush, arrow.facing);
            return false;
        }
        let Some(pull) = brush.right.pull else { return false };
        let line = projector
            .ray_between_depths(pixel, (1.0, camera.rear()))
            .or_else(|| projector.ray(pixel, (pull.point.2 + 40.0, pull.point.2 - 10.0)));
        let Some(height) = line.and_then(|line| height_on_plane(line, pull.point)) else {
            return false;
        };
        #[allow(clippy::cast_precision_loss, reason = "a level")]
        let rise = height + pull.level as f32 * LEVEL_HEIGHT - pull.point.2;
        let vertex = self.world.map().ok().and_then(|map| {
            let height = map.vertex_height(pull.tile.0, pull.tile.1)?;
            height.is_finite().then_some(height)
        });
        let Some(level) = vertex.and_then(|vertex| pulled(brush.mode, rise, vertex)) else {
            return false;
        };
        if !pull.changed {
            self.checkpoint();
        }
        brush.right.pull = Some(Pull { changed: true, ..pull });
        self.elevate(pull.tile, (pull.radius, level), brush.mode)
    }

    /// The right button let go at `at`.
    fn right_release(&mut self, brush: &mut Brush, camera: &view::scene::Camera, at: (i32, i32)) {
        let held = std::mem::take(&mut brush.right);
        if brush.placing.is_some() || brush.moving.is_some() {
            // A right press ends the placement (`EESEUnit::UpdateMouse`: `ClearPlacementGhost`),
            // and gives up a move, the unit staying where it stood (`moving`).
            (brush.placing, brush.moving) = (None, None);
            return;
        }
        if brush.tab != Tab::Units || !held.command.held() || held.command.dragging() {
            return;
        }
        // Nothing under the pointer deletes nothing, however near a unit stands.
        if let Some(id) = self.unit_under(camera, at) {
            self.delete_chosen(brush, &[id]);
            assert!(!brush.selection.ids().contains(&id), "a deleted unit is not chosen");
        }
        assert!(brush.right.pull.is_none(), "the button holds nothing");
    }

    /// Every chosen unit that turns takes yaw `angle` (`EESEARotateUnits::Execute` 0059a63f),
    /// within the undo step its drag began.
    fn turn_selection(&mut self, brush: &Brush, angle: f32) {
        for id in brush.selection.ids().to_vec() {
            let Some(at) = self.drawn(id) else { continue };
            if self.turns(id) {
                self.turn(at, (angle.cos(), angle.sin()));
            }
        }
        assert!(angle.is_finite(), "a yaw");
        assert!(self.ids.len() <= self.placed.len(), "every unit is still drawn");
    }
}

/// One event of the right button; whether the map changed, or none for any other event.
pub(super) fn handle(
    event: &Event,
    editing: &mut Editing,
    brush: &mut Brush,
    camera: &view::scene::Camera,
) -> Option<bool> {
    let holding = brush.right.command.held() || brush.right.pull.is_some();
    match *event {
        Event::MouseDown { button: Button::Right, x, y } => {
            let size = crate::display::frame();
            let design = super::panel::to_design((x, y), size);
            // Only on the map's view: not over the panel, the Units tab's column or a full tab,
            // and below the trigger screen when Hide UI hides it (`map_view`).
            if !brush.shown_tab().holds(design) {
                editing.right_press(brush, camera, (x, y));
            }
            Some(false)
        }
        Event::MouseMoved { x, y } if holding => Some(editing.right_move(brush, camera, (x, y))),
        Event::MouseUp { button: Button::Right, x, y } => {
            editing.right_release(brush, camera, (x, y));
            assert!(!brush.right.command.held(), "let go");
            assert!(brush.right.pull.is_none(), "let go");
            Some(false)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Mode, height_on_plane, pulled};

    /// A pull reaches the level of its height in the brush's steps, keeps quiet where the
    /// vertex is there already or past the range, and Paint Cliff Paths pulls nothing.
    #[test]
    fn a_pull_reaches_the_brushs_level() {
        assert_eq!(pulled(Mode::Land, 1.0, 0.0), Some(4), "4.9 hill levels lose the fraction");
        assert_eq!(pulled(Mode::Water, 1.7, 0.0), Some(2), "2.08 cliff levels");
        assert_eq!(pulled(Mode::Land, 0.1, 0.0), None, "level 0, where the vertex is");
        assert_eq!(pulled(Mode::Land, 9.0, 0.0), None, "level 44 is past 40");
        assert_eq!(pulled(Mode::Water, 9.0, 0.0), None, "cliff level 11 is past 10");
        assert_eq!(pulled(Mode::Water, -4.5, 0.0), Some(-5), "down to -6");
        assert_eq!(pulled(Mode::Paths, 1.0, 0.0), None);
    }

    /// The pointer's line meets the upright plane at its height there, and a line along the
    /// plane never does.
    #[test]
    fn a_line_meets_the_upright_plane() {
        let line = [[0.0, 4.0, 4.0], [4.0, 0.0, 0.0]];
        assert_eq!(height_on_plane(line, (2.0, 2.0, 0.0)), Some(2.0));
        assert_eq!(height_on_plane([[0.0, 0.0, 4.0], [4.0, 4.0, 0.0]], (2.0, 2.0, 0.0)), None);
    }
}

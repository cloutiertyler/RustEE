//! The marks of a selection's goals (`game::graphical_goals`, `notes/rendering.md` 10.6.1): the
//! 3D icons (`EEE3DIcon`, effect type 2: rally flags, waypoints) and the marching lines
//! (`EEE3DMarchingLine`, type 45). Presentation only.
//!
//! **The icon** keeps its place, a scale that swings between the record's two radii, and a
//! frame of its graphic's animation 13 (`EEE3DIcon::Initialize` 004e89df: the start frame
//! `+0x384`, the count `+0x49c`, the milliseconds a frame `+0x3f4`). Each frame
//! (`EEE3DIcon::Update` 004e8f7d) its age gains the frame's milliseconds (it ends at its
//! lifetime, unless that is 0); its scale, shrinking, steps down by the record's `+0xc4` while
//! above the first radius (`+0x78`) and, once at or below it, stands there and turns to grow; it
//! grows likewise up to the second (`+0x7c`), a step every frame however long the frame; and its
//! carried milliseconds gain the frame's, and once they reach a frame's time the frame advances
//! by their quotient rounded to nearest (`fistp`), wrapped to the count, the rest carried (so
//! the carry may go below 0). The draw (`EEE3DIcon::Draw` 004e8c55, `PrepareDraw` 004e8893)
//! tweens from that frame to the next by the carry over a frame's time, at its place plus the
//! record's offset (`+0xac`, `+0xb0`, `+0xb4`; `FUN_004e9107`), scaled by its scale (the
//! model's `+0x128`), at the record's opacity (`+0xc8`). A record with its byte `+0xdc` set (every
//! one the marks use) draws solid: blended by alpha (4, 5), depth tested and written (3), lit
//! by the fixed ambient (`SetLightingPresetFixedAmbient_005048bf`, `0091257c`), unturned; one
//! without glows: one and one, depth tested only (2), lit white with the fog's share at its
//! place (`SetLightingPresetWhite`, `SetEffectAmbientColor_0050fb71`), turned to the camera's
//! yaw (`SetOrientationYPR(DAT_009183c4, 0, 0)`). Its graphic's spinning parts (the graphic's
//! `+0x18` list, stepped by `FUN_005f8fcc`) turn by the frame's seconds ([`crate::orbitals`]).
//!
//! **The marching line** (`EEE3DMarchingLine::DrawPass4` 004ea0ae) projects its two ends to the
//! screen (`ProjectPointToScreen_0050dd81`) and draws a `GELine` between them: white
//! (`GELine::GELine` 10028557), opaque at the start and at 0.3 (`DAT_008254e8`) at the end
//! (`SetOpacityPerVertex`), blended by alpha (4, 5), fog off, untextured (its graphic, 668, has
//! no texture).

use crate::effects::fog_share;
use crate::model::{Dress, Pose, Sun, draw_model_tree_spun};
use crate::model_effects::{IconLook, Look, ModelKind, Shape};
use crate::orbitals::Spinners;
use crate::scene::Camera;
use model::Model;
use render::command::List;
use render::math::Matrix;
use render::raster::{Blend, Compare, Cull, Depth, Point2, Source, State};
use rts_engine::scalar::{cos, round_ties_even, sin};

/// The marching line's opacity at its end (`DAT_008254e8`); at its start it is whole.
pub const LINE_END_OPACITY: f32 = 0.3;
/// The longest line drawn, in pixels along its major axis.
const LINE_PIXELS_MAX: i32 = 8192;

const _: () = assert!(LINE_END_OPACITY > 0.0 && LINE_END_OPACITY < 1.0);

/// One icon: its record, its place, and its swing and frame as `EEE3DIcon` keeps them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Icon {
    pub kind: u16,
    /// Where it stands, before the record's offset (the effect's `+0x74..+0x7c`).
    pub place: [f32; 3],
    /// Its scale (`+0xe8`) and whether it grows (`+0x109`).
    scale: f32,
    growing: bool,
    /// Its frame (`+0xf4`), milliseconds carried toward the next (`+0xe4`), and its age (`+0xec`).
    frame: u32,
    carried: f32,
    age: f32,
    /// Its graphic's spinning parts (`+0x104` of them), at rest until [`Icon::spun`] gives them.
    spinners: Spinners,
}

impl Icon {
    /// A new icon of record `kind` at `place` (`FUN_004e8987`, `Initialize` 004e89df): scale 0,
    /// shrinking, at its animation's start frame.
    pub fn new(kind: u16, look: &IconLook, place: [f32; 3]) -> Icon {
        let icon = Icon {
            kind,
            place,
            scale: 0.0,
            growing: false,
            frame: look.first_frame,
            carried: 0.0,
            age: 0.0,
            spinners: Spinners::NONE,
        };
        assert!(place.iter().all(|v| v.is_finite()), "placed");
        assert!(!icon.growing && icon.scale == 0.0, "starts small, shrinking");
        icon
    }

    /// The icon with its model's spinning parts, at rest (`EEGraphicObject::CollectParts`
    /// 004d1ad4 as `Initialize` collects them).
    #[must_use]
    pub fn spun(self, model: &Model<'_>) -> Icon {
        let icon = Icon { spinners: Spinners::of(model), ..self };
        assert!(icon.spinners.count() as usize <= crate::orbitals::ORBITALS_MAX, "bounded");
        assert_eq!(icon.frame, self.frame, "only the spinners");
        icon
    }

    /// Its scale now.
    pub fn scale(&self) -> f32 {
        assert!(self.scale.is_finite(), "a scale");
        assert!(self.carried.is_finite(), "a carry");
        self.scale
    }

    /// Its pose: the frame, the next, and the carry over a frame's time (`PrepareDraw`).
    pub fn pose(&self, look: &IconLook) -> Pose {
        let count = look.frames.max(1);
        #[allow(clippy::cast_precision_loss, reason = "milliseconds a frame")]
        let fraction = if look.frames == 0 || look.frame_milliseconds == 0 {
            0.0
        } else {
            self.carried / look.frame_milliseconds as f32
        };
        // The carry may run below 0 after a rounding up; the port's tween takes 0 to 1 **[port]**.
        let pose = Pose {
            frame: self.frame,
            next: (self.frame + 1) % count,
            fraction: fraction.clamp(0.0, 1.0),
        };
        assert!(pose.next < count, "a frame of the animation");
        assert!((0.0..=1.0).contains(&pose.fraction), "a share");
        pose
    }

    /// One frame of `elapsed` milliseconds (`EEE3DIcon::Update` 004e8f7d): returns whether it
    /// lives on (its lifetime 0, or not yet reached).
    pub fn step(&mut self, kind: &ModelKind, look: &IconLook, elapsed: f32) -> bool {
        assert!(elapsed >= 0.0 && elapsed.is_finite(), "time runs forward");
        self.age += elapsed;
        #[allow(clippy::cast_precision_loss, reason = "a lifetime in milliseconds")]
        let ended =
            kind.lifetime_milliseconds != 0 && kind.lifetime_milliseconds as f32 <= self.age;
        if self.growing {
            if self.scale < kind.radius {
                self.scale += look.step;
            }
            if kind.radius <= self.scale {
                (self.scale, self.growing) = (kind.radius, false);
            }
        } else {
            if kind.radius_start < self.scale {
                self.scale -= look.step;
            }
            if self.scale <= kind.radius_start {
                (self.scale, self.growing) = (kind.radius_start, true);
            }
        }
        self.advance(look, elapsed);
        // Then every spinner steps by the frame's seconds (`FUN_005f8fcc`, the clock's `+0x8c`).
        self.spinners.step(elapsed * 0.001);
        assert!(self.scale.is_finite(), "a scale");
        assert!(look.frames == 0 || self.frame < look.frames || self.frame == look.first_frame);
        !ended
    }

    /// The frame's step: the carry gains the frame's milliseconds and, at a frame's time or
    /// more, the frame moves on by the quotient rounded to nearest.
    fn advance(&mut self, look: &IconLook, elapsed: f32) {
        let carried = elapsed + self.carried;
        #[allow(clippy::cast_precision_loss, reason = "milliseconds a frame")]
        let time = look.frame_milliseconds as f32;
        if look.frames == 0 || look.frame_milliseconds == 0 || carried < time {
            self.carried = carried;
            return;
        }
        let steps = round_ties_even(carried / time).max(0).unsigned_abs();
        self.frame = (steps + self.frame) % look.frames;
        #[allow(clippy::cast_precision_loss, reason = "milliseconds")]
        let spent = look.frame_milliseconds.wrapping_mul(steps) as f32;
        self.carried = carried - spent;
        assert!(self.frame < look.frames, "wrapped to the count");
        assert!(self.carried.is_finite(), "a carry");
    }
}

/// Records each icon of `icons` from `camera` into `list`, through `models` (each record's model
/// and texture). `indices` is scratch of at least [`crate::model::MODEL_INDICES_MAX`]. Returns
/// the triangles recorded.
pub fn draw_icons<'m, 't>(
    icons: &[Icon],
    kinds: &[crate::effects::Kind],
    models: &dyn Fn(u16) -> Option<Shape<'m, 't>>,
    (camera, sun): (&Camera, &Sun),
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    assert!(indices.len() >= crate::model::MODEL_INDICES_MAX, "room for a model's triangles");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let fog = camera.fog();
    let fixed = Sun::unlit_at(camera.time_of_day);
    let mut written = 0u32;
    for icon in icons {
        let Some(crate::effects::Kind::Model(kind)) = kinds.get(usize::from(icon.kind)).copied()
        else {
            continue;
        };
        let (Look::Icon(look), Some((model, texture))) = (kind.look, models(icon.kind)) else {
            continue;
        };
        let place: [f32; 3] = core::array::from_fn(|i| icon.place[i] + look.offset[i]);
        let scale = icon.scale();
        let mut world = Matrix::translation(place[0], place[1], place[2]);
        let (light, state): (Sun, fn(State) -> State) = if look.solid {
            (Sun { ambient: fixed.ambient, direct: [0.0; 3], ..*sun }, solid_state)
        } else {
            let (s, c) = (sin(camera.yaw), cos(camera.yaw));
            (world.0[0], world.0[1], world.0[4], world.0[5]) = (c, -s, s, c);
            let share = fog_share(fog, transform.world_view.apply(place)[2]);
            (Sun { ambient: [share; 3], direct: [0.0; 3], ..*sun }, glow_state)
        };
        for row in 0..3 {
            for column in 0..3 {
                world.0[row * 4 + column] *= scale;
            }
        }
        let skin = |_: &Model<'_>, _: u32| texture;
        let plain: Dress<'_> = (&state, &|_| {});
        let spinners = icon.spinners;
        let spin = |node: &Model<'_>| spinners.angle_of(&model, node).map(crate::model::Own::Yaw);
        written += draw_model_tree_spun(
            &model,
            (&world, icon.pose(&look), 0),
            &transform,
            (&skin, [1.0; 3], look.opacity),
            (&light, plain),
            &spin,
            list,
            indices,
        );
    }
    assert!(written < u32::MAX, "a count of triangles");
    written
}

/// A solid icon's state: blended by alpha (4, 5), depth tested and written (3).
fn solid_state(state: State) -> State {
    let made = State { depth: Depth::TestWrite, blend: Blend::Alpha, ..state };
    assert_eq!(made.depth, Depth::TestWrite, "written");
    assert_eq!(made.blend, Blend::Alpha, "blended by alpha");
    made
}

/// A glowing icon's state: one and one (1, 1), depth tested only (2).
fn glow_state(state: State) -> State {
    let made = State { depth: Depth::Test, blend: Blend::Additive, ..state };
    assert_eq!(made.depth, Depth::Test, "not written");
    assert_eq!(made.blend, Blend::Additive, "one and one");
    made
}

/// How the marching lines draw: blended by alpha, depth tested (less) at the front, no fog, no
/// culling, the points' colours as they are, and only where the opacity is above their graphic's
/// alpha reference `alpha_above` (`EEE3DMarchingLine::DrawPass4` 004ea0ae sets it from `+0x300`,
/// half for every record): so a line, which fades from 1 to [`LINE_END_OPACITY`], stops where it
/// is half gone, five sevenths of its way, and each waypoint's line ends short of the next.
pub fn line_state(alpha_above: u8) -> State {
    let state = State {
        blend: Blend::Alpha,
        depth: Depth::Test,
        compare: Compare::Less,
        alpha_above: Some(alpha_above),
        cull: Cull::None,
        colour: Source::Diffuse,
        alpha: Source::Diffuse,
        fog: None,
        lighting: None,
        depth_range: (0.0, 0.0),
        ..State::USUAL
    };
    assert_eq!(state.blend, Blend::Alpha, "blend (4, 5)");
    assert!(state.fog.is_none(), "fog off");
    state
}

/// A point's pixel on the target and whether it lies before the camera.
fn on_screen(matrix: &Matrix, point: [f32; 3], (w, h): (f32, f32)) -> Option<[f32; 2]> {
    let clip = matrix.apply(point);
    if clip[3] <= 0.0 || !clip.iter().all(|v| v.is_finite()) {
        return None;
    }
    let inverse = 1.0 / clip[3];
    let pixel = [(clip[0] * inverse + 1.0) * 0.5 * w, (1.0 - clip[1] * inverse) * 0.5 * h];
    assert!(pixel.iter().all(|v| v.is_finite()), "a finite pixel");
    assert!(inverse > 0.0, "before the camera");
    Some(pixel)
}

/// The pixels of a line from `a` to `b`, each white at the opacity running from 1 to
/// [`LINE_END_OPACITY`], into `points` from `count`, as `render::raster::draw_lines` covers
/// them (both ends nudged by 0.001). Returns the new count.
fn line_pixels((a, b): ([f32; 2], [f32; 2]), points: &mut [Point2], mut count: usize) -> usize {
    let (x0, y0, x1, y1) = (a[0] + 0.001, a[1] + 0.001, b[0] + 0.001, b[1] + 0.001);
    let (dx, dy) = (x1 - x0, y1 - y0);
    if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
        return count;
    }
    let along_x = dx.abs() >= dy.abs();
    let (start, end, length) = if along_x { (x0, x1, dx) } else { (y0, y1, dy) };
    #[allow(clippy::cast_possible_truncation, reason = "pixel positions on a target")]
    let floor = |value: f32| {
        let truncated = value.clamp(-1.0e7, 1.0e7) as i32;
        #[allow(clippy::cast_precision_loss, reason = "pixel indices")]
        let back = truncated as f32;
        if back > value { truncated - 1 } else { truncated }
    };
    let first = floor(start.min(end) - 0.5) + 1;
    let last = (floor(start.max(end) - 0.5) + 1).min(first + LINE_PIXELS_MAX);
    for major in first..last {
        if count == points.len() {
            break;
        }
        #[allow(clippy::cast_precision_loss, reason = "pixel indices")]
        let t = ((major as f32 + 0.5) - start) / length;
        let minor = if along_x { y0 + t * dy } else { x0 + t * dx };
        let (px, py) = if along_x { (major, floor(minor)) } else { (floor(minor), major) };
        let opacity = 1.0 + (LINE_END_OPACITY - 1.0) * t.clamp(0.0, 1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
        let alpha = (opacity * 255.0 + 0.5) as u32;
        #[allow(clippy::cast_precision_loss, reason = "pixel indices")]
        let (x, y) = (px as f32, py as f32);
        points[count] = Point2 { x, y, z: 0.5, colour: alpha << 24 | 0x00ff_ffff };
        count += 1;
    }
    assert!(count <= points.len(), "within the scratch");
    count
}

/// A marching line: where it starts and where it ends, in the world.
pub type Line = ([f32; 3], [f32; 3]);

/// Records the marching lines `lines` (each from its start to its end) seen from `camera` into
/// `list` with their graphic's alpha reference ([`line_state`]), through `points` (scratch for
/// the frame's line pixels). Returns the lines drawn.
pub fn draw_lines(
    (lines, alpha_above): (&[Line], u8),
    camera: &Camera,
    list: &mut List<'_, '_, '_>,
    points: &mut [Point2],
) -> u32 {
    assert!(!points.is_empty(), "room for the lines' pixels");
    if lines.is_empty() {
        return 0;
    }
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let matrix = transform.projection.then_after(&transform.world_view);
    #[allow(clippy::cast_precision_loss, reason = "small targets")]
    let size = (viewport.width as f32, viewport.height as f32);
    let (mut count, mut drawn) = (0usize, 0u32);
    for (from, to) in lines {
        let (Some(a), Some(b)) = (on_screen(&matrix, *from, size), on_screen(&matrix, *to, size))
        else {
            continue;
        };
        count = line_pixels((a, b), points, count);
        drawn += 1;
    }
    if count > 0 {
        let recorded = list.draw_points(&line_state(alpha_above), &points[..count], false);
        assert!(recorded || list.dropped() > 0, "recorded, or the list's pool is full");
    }
    assert!(drawn as usize <= lines.len(), "a line a mark at most");
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag() -> (ModelKind, IconLook) {
        let look = IconLook {
            solid: true,
            step: 0.25,
            opacity: 1.0,
            offset: [0.0; 3],
            first_frame: 0,
            frames: 3,
            frame_milliseconds: 275,
        };
        let kind = ModelKind {
            graphic: 822,
            radius_start: 0.5,
            radius: 1.0,
            lifetime_milliseconds: 0,
            height: 1.0,
            alpha_above: 0,
            look: Look::Icon(look),
        };
        (kind, look)
    }

    /// The icon starts at scale 0, lands on the first radius in its first frame and turns to
    /// grow, steps up a step a frame to the second and turns back, whatever the frame's length;
    /// its frame moves on by the carry over 275 ms rounded to nearest (400 ms: one frame, 125
    /// carried; 420 more: 545, two frames, −5 carried), wrapped to the three; with no lifetime
    /// it lives on.
    #[test]
    fn an_icon_swings_and_steps_its_frames() {
        let (kind, look) = flag();
        let mut icon = Icon::new(210, &look, [1.0, 2.0, 0.0]);
        assert!(icon.step(&kind, &look, 400.0));
        assert_eq!((icon.scale(), icon.growing, icon.frame, icon.carried), (0.5, true, 1, 125.0));
        assert!(icon.step(&kind, &look, 420.0));
        assert_eq!((icon.scale(), icon.frame, icon.carried), (0.75, 0, -5.0));
        assert_eq!(icon.pose(&look), Pose { frame: 0, next: 1, fraction: 0.0 });
        icon.step(&kind, &look, 0.0);
        assert_eq!((icon.scale(), icon.growing), (1.0, false), "at the second radius");
        icon.step(&kind, &look, 0.0);
        assert_eq!((icon.scale(), icon.growing), (0.75, false), "shrinking again");
        let ending = ModelKind { lifetime_milliseconds: 100, ..kind };
        assert!(!icon.step(&ending, &look, 1.0), "past a lifetime it ends");
    }

    /// A marching line's pixels run from white at full opacity to white at 0.3, one a column
    /// along a flat line.
    #[test]
    fn a_line_fades_toward_its_end() {
        let mut points = [Point2 { x: 0.0, y: 0.0, z: 0.0, colour: 0 }; 64];
        let count = line_pixels(([0.0, 4.0], [10.0, 4.0]), &mut points, 0);
        assert_eq!(count, 10);
        assert_eq!(points[0].colour & 0x00ff_ffff, 0x00ff_ffff, "white");
        assert!(points[0].colour >> 24 > 240, "nearly opaque at the start");
        assert!(points[9].colour >> 24 < 100, "near 0.3 at the end");
        assert!(points.windows(2).take(9).all(|w| w[0].colour >> 24 >= w[1].colour >> 24));
    }
}

//! The selection box's frustum (`CollectUnitsInFrustum_0050e5ba`, `FUN_0050e813`,
//! `FUN_0050e9e9`; `notes/camera_input.md` 6): a unit is in a dragged box when its model's
//! sphere is not wholly outside the box's four side planes and some corner of some triangle of
//! its model, at the level of detail the original picks, lies inside all four.
//!
//! The four planes (`GEViewport::GetFrustrumWorldPlanes`, lle 10048fce) each pass through the
//! eye and one side of the box, so together they bound the pyramid of what the box shows: a
//! point is inside when it is on or above every plane (`GE3DPlane::IsPointOnOrAbovePlane`) and
//! outside a plane when below it (`IsPointBelowPlane`).
//!
//! 1. **The sphere.** The root model's sphere (`model_sphere`: the centre placed, the frame's
//!    radius times the scale) is outside a plane when its centre is below it; those within the
//!    radius of the plane (a distance at most the radius, either side) are taken back. Any
//!    plane left rejects the unit.
//! 2. **The corners.** At level `round((1 - 0.25) × levels)` (`_DAT_0082c4a4` is 0.25, one less
//!    when that equals the count), every model's triangles' corners placed as the model stands;
//!    one inside all four planes takes the unit.
//!
//! The port **[port]** builds the planes from the box's pixels through the perspective camera's
//! rays, and has none for the top-down view, which the original plays only while it draws the
//! whole map.

use game::world::World;
use view::scene::{Camera, Lens};

/// The share of the levels of detail the corner test leaves out (`_DAT_0082c4a4`).
const LOD_SHARE: f32 = 0.25;

/// The four side planes of a box's frustum, each through the eye with an inward unit normal.
#[derive(Clone, Copy, Debug)]
pub struct Frustum {
    eye: [f32; 3],
    normals: [[f32; 3]; 4],
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Frustum {
    /// The frustum of the box `(left, top, right, bottom)` in pixels of a `size` frame seen
    /// through `camera`; `None` for the top-down view or a box with no area.
    pub fn new(camera: &Camera, size: (u32, u32), rect: (f32, f32, f32, f32)) -> Option<Frustum> {
        let (left, top, right, bottom) = rect;
        assert!(left <= right && top <= bottom, "an upright box");
        if camera.lens == Lens::Orthographic || left == right || top == bottom {
            return None;
        }
        let projector = camera.projector(size.0, size.1);
        let front = camera.front_clip(size.0, size.1);
        let direction = |x: f32, y: f32| {
            let [near, far] = projector.ray_between_depths((x, y), (front, camera.rear()))?;
            Some([far[0] - near[0], far[1] - near[1], far[2] - near[2]])
        };
        let corners = [(left, top), (right, top), (right, bottom), (left, bottom)];
        let mut rays = [[0.0f32; 3]; 4];
        for (ray, (x, y)) in rays.iter_mut().zip(corners) {
            *ray = direction(x, y)?;
        }
        let middle = direction((left + right) * 0.5, (top + bottom) * 0.5)?;
        let mut normals = [[0.0f32; 3]; 4];
        for k in 0..4 {
            let mut n = cross(rays[k], rays[(k + 1) % 4]);
            if dot(n, middle) < 0.0 {
                n = n.map(|v| -v);
            }
            let length = dot(n, n).sqrt();
            if length <= 0.0 || !length.is_finite() {
                return None;
            }
            normals[k] = n.map(|v| v / length);
        }
        let frustum = Frustum { eye: camera.eye(), normals };
        assert!(frustum.contains(add(frustum.eye, middle)), "the box's middle is inside");
        Some(frustum)
    }

    /// Whether `point` is on or above all four planes.
    pub fn contains(&self, point: [f32; 3]) -> bool {
        let from = [point[0] - self.eye[0], point[1] - self.eye[1], point[2] - self.eye[2]];
        self.normals.iter().all(|n| dot(*n, from) >= 0.0)
    }

    /// Whether a sphere is not wholly outside the planes (`FUN_0050e813`): the planes its centre
    /// is below, less those it is within `radius` of.
    pub fn may_touch(&self, centre: [f32; 3], radius: f32) -> bool {
        let from = [centre[0] - self.eye[0], centre[1] - self.eye[1], centre[2] - self.eye[2]];
        let outside = self.normals.iter().filter(|n| dot(**n, from) < 0.0).count();
        let near = self
            .normals
            .iter()
            .filter(|n| dot(**n, from) < 0.0 && -dot(**n, from) <= radius)
            .count();
        assert!(near <= outside && outside <= 4, "taken back are some of the outside");
        outside == near
    }

    /// Whether `unit`'s model is in the box; `None` without its models.
    pub fn holds(&self, world: &World<'_>, unit: u32) -> Option<bool> {
        let (centre, radius) = world.model_sphere(unit)?;
        if !self.may_touch(centre, radius) {
            return Some(false);
        }
        let levels = world.model_lods(unit)?;
        let lod = lod_for(levels);
        world.any_model_corner(unit, lod, |p| self.contains(p))
    }
}

/// The level of detail the corner test reads of a model with `levels` (`FUN_0050e813`).
fn lod_for(levels: u32) -> u32 {
    assert!(levels >= 1, "a model has a level");
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rounded = ((1.0 - LOD_SHARE) * levels as f32).round_ties_even() as u32;
    let lod = if rounded == levels { levels - 1 } else { rounded };
    assert!(lod < levels, "a level of the model");
    lod
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[cfg(test)]
mod tests {
    use super::{Frustum, add, lod_for};
    use view::scene::Camera;

    /// The level read is three quarters of the levels, rounded to even, one less when it would
    /// be all of them (a model of one level reads level 0).
    #[test]
    fn the_level_is_three_quarters_of_them() {
        assert_eq!([1, 2, 3, 4, 5, 6].map(lod_for), [0, 1, 2, 3, 4, 4]);
    }

    /// A box over the screen's middle holds the point looked at and not one far to its side; a
    /// sphere beside the box is taken back by its radius; the top-down view has no frustum.
    #[test]
    fn a_box_holds_what_it_shows() {
        let camera = Camera::perspective((32.0, 32.0), 0.0, 0.5);
        let target = [camera.target.0, camera.target.1, camera.target.2];
        let frustum = Frustum::new(&camera, (800, 600), (300.0, 200.0, 500.0, 400.0)).unwrap();
        assert!(frustum.contains(target), "the point looked at is at the screen's middle");
        let aside = [target[0] + 20.0, target[1] - 20.0, target[2]];
        assert!(!frustum.contains(aside), "a far point to the side is not");
        let eye = camera.eye();
        let behind = add(eye, [eye[0] - target[0], eye[1] - target[1], eye[2] - target[2]]);
        assert!(!frustum.contains(behind), "nothing behind the eye");
        let reach = frustum.may_touch(aside, 0.0);
        assert!(!reach, "a point far to the side is outside");
        assert!(frustum.may_touch(aside, 100.0), "a great sphere there still touches");
        assert!(Frustum::new(&camera, (800, 600), (300.0, 200.0, 300.0, 400.0)).is_none());
        assert!(
            Frustum::new(&Camera::top_down((0.0, 0.0, 0.0), 1.0), (800, 600), (0.0, 0.0, 9.0, 9.0))
                .is_none()
        );
    }
    /// Over Waterloo's world: a small box around a unit's model sphere's centre on screen holds
    /// it, and a box of the same size at the frame's far corner does not.
    #[test]
    fn a_box_around_a_model_holds_its_unit() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let unit = world.units().iter().find(|u| u.alive && u.owner == 1).unwrap();
        let camera = Camera::perspective((unit.x, unit.y), 0.0, 0.3);
        let size = (800, 600);
        let Some((centre, _)) = world.model_sphere(unit.id) else { return };
        let (px, py) = camera.projector(size.0, size.1).project(centre).unwrap();
        let around = Frustum::new(&camera, size, (px - 40.0, py - 40.0, px + 40.0, py + 40.0));
        assert_eq!(around.unwrap().holds(&world, unit.id), Some(true), "the box around it");
        let corner = Frustum::new(&camera, size, (0.0, 0.0, 4.0, 4.0)).unwrap();
        assert_ne!(corner.holds(&world, unit.id), Some(true), "a box in the corner");
    }
}

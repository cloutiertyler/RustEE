//! Physical models (`notes/combat.md` 2.5.3): the engine's hit test of one model against
//! another and of a line against a model, as `Low-Level Engine.dll` runs them for the
//! projectiles (`GEPhysicalModel::Intersects`, `lle` 10032efd, 10033297 and 1003297d), with the
//! geometry they call: transformations, bounding boxes, lines and planes.
//!
//! A physical model (`GEPhysicalModel`, a unit's `+0x130`) is a transformation (the unit's place
//! and orientation), a model (`+0x40`: the unit's current animation's), a uniform scale
//! (`+0x44`) and a frame (`+0x48`). Placing a model at a frame composes the unit's
//! transformation with the frame's own; a root model (no parent) is then scaled and keeps the
//! unit's translation. Each test runs on the model and then its children, in order, until one
//! hits.
//!
//! Every operation follows the disassembly's x87 order (`notes/parity.md` 8): a value the code
//! keeps on the stack is an [`X87`], one it stores is an `f32`. The tests read the model's
//! frames as `crate::models` hands them in, through `model::Model`.

use crate::scalar::X87;
use crate::turrets::{Rows, apply};
use model::Model;

/// Within this of 0 a scale or a determinant counts as 0 (`lle` 0x100944e0 and 0x100944dc).
const NEAR_ZERO: f32 = f32::from_bits(0x38d1_b717);
/// How far outside its box a point still counts as inside (`lle` 0x10096500).
const CONTAINS_SLACK: f32 = f32::from_bits(0x3727_c5ac);
/// How far apart two lines may pass and still meet (`lle` 0x100964ec).
const LINES_MEET: f32 = f32::from_bits(0x3d4c_cccd);
/// The share of a model's levels of detail the model test skips (`lle` 0x10096540, 0.2).
const DETAIL_SKIPPED: f32 = f32::from_bits(0x3e4c_cccd);
/// The fewest triangles a level of detail the model test uses has, unless it is the first.
const DETAIL_TRIANGLES_MIN: u32 = 50;
/// The most models a hierarchy walk holds pending; the table rejects deeper or wider models.
pub const PENDING_MAX: usize = 64;

const _: () = assert!(NEAR_ZERO > 0.0 && CONTAINS_SLACK > 0.0 && LINES_MEET > 0.0);
const _: () = assert!(DETAIL_SKIPPED > 0.0 && DETAIL_SKIPPED < 1.0);

/// Whether `value` is within [`NEAR_ZERO`] of 0, as the engine compares a scale.
fn near_zero(value: f32) -> bool {
    let near = (-NEAR_ZERO..=NEAR_ZERO).contains(&value);
    assert!(!near || value.abs() <= NEAR_ZERO, "within the bound");
    assert!(near || value.is_nan() || value.abs() > NEAR_ZERO, "past the bound");
    near
}

/// `GETransformation::Apply` of a transformation (`lle` 100468a9): `this · other`, each element
/// `(o2c·t r2 + o1c·t r1) + o0c·t r0` on the stack, plus `this`'s translation in the fourth
/// column, stored.
pub fn compose(this: &Rows, other: &Rows) -> Rows {
    let mut out = [0.0f32; 12];
    for r in 0..3 {
        for c in 0..4 {
            let sum = X87::load(other[8 + c]) * this[r * 4 + 2]
                + X87::load(other[4 + c]) * this[r * 4 + 1]
                + X87::load(other[c]) * this[r * 4];
            out[r * 4 + c] = if c == 3 { (sum + this[r * 4 + 3]).store() } else { sum.store() };
        }
    }
    assert!(out.iter().all(|v| !v.is_nan()), "finite products of finite transformations");
    assert_eq!(out.len(), 12, "three rows");
    out
}

/// `GETransformation::Scale(x, y, z)` (`lle` 10046e66): the scale matrix composed in front, so
/// row `i` is multiplied by the `i`th factor (and the translation with it).
pub fn scaled(rows: &Rows, scale: [f32; 3]) -> Rows {
    let mut matrix = [0.0f32; 12];
    (matrix[0], matrix[5], matrix[10]) = (scale[0], scale[1], scale[2]);
    let out = compose(&matrix, rows);
    assert!(matrix[3] == 0.0 && matrix[7] == 0.0 && matrix[11] == 0.0, "no translation");
    assert!(scale.iter().all(|s| !s.is_nan()), "a scale");
    out
}

/// A frame's 4 × 4 transformation (`model::Model::frame_transform`) as three rows.
pub fn rows_of(matrix: &[f32; 16]) -> Rows {
    let rows: Rows = core::array::from_fn(|k| matrix[k]);
    assert!(rows.iter().all(|v| !v.is_nan()), "a stored transformation");
    assert_eq!(rows[3].to_bits(), matrix[3].to_bits(), "the translation stays");
    rows
}

/// `GEPhysicalModel`'s placing of `model` at `frame` under `parent` (the opening of each test):
/// the frame's transformation composed under the parent; a root model scaled by `scale` when
/// any factor is not 1, then given the parent's translation back.
fn placed(parent: &Rows, model: &Model<'_>, root: bool, frame: u32, scale: [f32; 3]) -> Rows {
    let mut rows = compose(parent, &rows_of(&model.frame_transform(frame)));
    if root && scale.iter().any(|s| *s != 1.0) {
        rows = scaled(&rows, scale);
        (rows[3], rows[7], rows[11]) = (parent[3], parent[7], parent[11]);
    }
    assert!(frame < model.frames, "a frame of the model");
    assert!(rows.iter().all(|v| !v.is_nan()), "a placed model");
    rows
}

/// A line (`GE3DLine`): a start and a direction; points along it are `start + t · direction`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Line {
    pub start: [f32; 3],
    pub direction: [f32; 3],
}

impl Line {
    /// `GE3DLine::GetPointAt` (`lle` 10001f6d): each `direction · t + start`, stored.
    pub fn point_at(&self, t: f32) -> [f32; 3] {
        let point = [0, 1, 2].map(|k| (X87::load(self.direction[k]) * t + self.start[k]).store());
        assert!(!t.is_nan(), "a parameter");
        assert_eq!(point.len(), 3);
        point
    }

    /// The line from `start` toward `to` (`GE3DLine::ComputeDirection` 10001fb6: each
    /// difference stored).
    pub fn toward(start: [f32; 3], to: [f32; 3]) -> Line {
        let direction = [0, 1, 2].map(|k| (X87::load(to[k]) - start[k]).store());
        assert!(direction.iter().all(|v| !v.is_nan()), "a direction");
        Line { start, direction }
    }

    /// `GE3DLine::Intersects(point, radius, t)` (`lle` 1002568d): where the line meets the
    /// sphere, the root nearer the start (the second on a tie), or `None`. The disassembly's
    /// order: the start less the centre and the direction's squared length stored; `b` twice
    /// the dot of the direction with that difference, stored; the discriminant `b² − 4·m·(c −
    /// r²)` on the stack with `c` summed from the coordinates' squares, stored.
    pub fn sphere(&self, centre: [f32; 3], radius: f32) -> Option<f32> {
        let (p, d, c) = (self.start, self.direction, centre);
        let w = [0, 1, 2].map(|k| (X87::load(p[k]) - c[k]).store());
        let m = magnitude_squared(d).store();
        let b = ((X87::load(d[2]) * w[2] + X87::load(d[1]) * w[1] + X87::load(d[0]) * w[0]) * 2.0)
            .store();
        let squares = X87::load(c[0]) * c[0]
            + X87::load(p[0]) * p[0]
            + X87::load(p[1]) * p[1]
            + X87::load(p[2]) * p[2]
            + X87::load(c[1]) * c[1]
            + X87::load(c[2]) * c[2];
        let dot = (X87::load(c[0]) * p[0] + X87::load(c[1]) * p[1] + X87::load(c[2]) * p[2]) * 2.0;
        let inner = (squares - dot - X87::load(radius) * radius) * m * 4.0;
        let discriminant = (X87::load(b) * b - inner).store();
        if discriminant < 0.0 {
            return None;
        }
        if discriminant <= 0.0 {
            return Some((-(X87::load(b) / (X87::load(m) + m))).store());
        }
        let root = X87::load(discriminant).sqrt();
        let inverse = X87::load(1.0) / (X87::load(m) + m);
        let near = ((root - b) * inverse).store();
        let far = (-X87::load(b) - root) * inverse;
        let t = if far.abs() <= X87::load(near.abs()) { far.store() } else { near };
        assert!(m > 0.0 || t.is_nan() || t.is_infinite() || t == 0.0, "a parameter");
        Some(t)
    }

    /// `GE3DLine::Intersects(plane, t)` (`lle` 10025b07): `None` when the line runs along the
    /// plane, else `((pz − sz)·nz + (py − sy)·ny + (px − sx)·nx) / (dz·nz + dy·ny + dx·nx)`
    /// on the stack, stored.
    pub fn plane(&self, point: [f32; 3], normal: [f32; 3]) -> Option<f32> {
        let (s, d, n) = (self.start, self.direction, normal);
        let gap = [0, 1, 2].map(|k| X87::load(point[k]) - s[k]);
        let denominator = X87::load(d[2]) * n[2] + X87::load(d[1]) * n[1] + X87::load(d[0]) * n[0];
        if denominator == 0.0 {
            return None;
        }
        let t = ((gap[2] * n[2] + gap[1] * n[1] + gap[0] * n[0]) / denominator).store();
        assert!(denominator.double() != 0.0, "a crossing line");
        Some(t)
    }

    /// `GE3DLine::Intersects(line, s, t)` (`lle` 10025815): where this line and `other` pass
    /// closest, solved in the first plane (xy, then yz, then xz) whose cross term is not
    /// within [`NEAR_ZERO`] of 0 or whose start offsets are; `None` for parallel lines and
    /// coincident starts. `Some((s, t, meet))`: the parameters on this line and on `other`,
    /// and whether the third coordinates there differ by less than [`LINES_MEET`].
    pub fn lines(&self, other: &Line) -> Option<(f32, f32, bool)> {
        let (a, b) = (self, other);
        let dx = X87::load(a.start[0]) - b.start[0];
        let dy = (X87::load(a.start[1]) - b.start[1]).store();
        let dz = (X87::load(a.start[2]) - b.start[2]).store();
        let ad = a.direction;
        let bd = b.direction;
        let xy = (X87::load(bd[1]) * ad[0] - X87::load(bd[0]) * ad[1]).store();
        let xz = (X87::load(ad[0]) * bd[2] - X87::load(bd[0]) * ad[2]).store();
        let yz = (X87::load(ad[1]) * bd[2] - X87::load(bd[1]) * ad[2]).store();
        let near = |v: X87| (-f64::from(NEAR_ZERO)..=f64::from(NEAR_ZERO)).contains(&v.double());
        let (s, t, lhs, rhs) = if !(near(X87::load(xy)) || near(dx) && near(X87::load(dy))) {
            let inverse = X87::load(1.0) / xy;
            let s = ((X87::load(bd[0]) * dy - X87::load(bd[1]) * dx) * inverse).store();
            let t = (X87::load(ad[0]) * dy - X87::load(ad[1]) * dx) * inverse;
            (s, t, X87::load(ad[2]) * s + a.start[2], X87::load(bd[2]) * t + b.start[2])
        } else if !(near(X87::load(yz)) || near(X87::load(dy)) && near(X87::load(dz))) {
            let inverse = X87::load(1.0) / yz;
            let s = ((X87::load(bd[1]) * dz - X87::load(dy) * bd[2]) * inverse).store();
            let t = (X87::load(ad[1]) * dz - X87::load(ad[2]) * dy) * inverse;
            (s, t, X87::load(ad[0]) * s + a.start[0], X87::load(bd[0]) * t + b.start[0])
        } else {
            if near(X87::load(xz)) || near(dx) && near(X87::load(dz)) {
                return None;
            }
            let inverse = X87::load(1.0) / xz;
            let s = ((X87::load(bd[0]) * dz - X87::load(bd[2]) * dx) * inverse).store();
            let t = (X87::load(ad[0]) * dz - X87::load(ad[2]) * dx) * inverse;
            (s, t, X87::load(ad[1]) * s + a.start[1], X87::load(bd[1]) * t + b.start[1])
        };
        let gap = lhs - rhs;
        let meet = gap > -LINES_MEET && gap < LINES_MEET;
        assert!(!gap.double().is_nan() || s.is_nan() || t.double().is_nan(), "a gap");
        Some((s, t.store(), meet))
    }
}

/// `GEVector::GetMagnitudeSquared` (`lle` 10001a4f): `(x² + y²) + z²` on the stack.
fn magnitude_squared(v: [f32; 3]) -> X87 {
    let squared = X87::load(v[0]) * v[0] + X87::load(v[1]) * v[1] + X87::load(v[2]) * v[2];
    assert!(squared >= 0.0 || squared.double().is_nan(), "a square");
    squared
}

/// `GEVector::CrossProduct` (`lle` 100019d0): each component a difference of two products,
/// stored.
pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    let out = [
        (X87::load(a[1]) * b[2] - X87::load(b[1]) * a[2]).store(),
        (X87::load(b[0]) * a[2] - X87::load(a[0]) * b[2]).store(),
        (X87::load(b[1]) * a[0] - X87::load(b[0]) * a[1]).store(),
    ];
    assert_eq!(out.len(), 3);
    assert!(a.iter().chain(&b).any(|v| v.is_nan()) || out.iter().all(|v| !v.is_nan()));
    out
}

/// `GE3DPoint::DistanceToSquared` (`lle` 10001dac): `(x² + y²) + z²` of the differences on
/// the stack.
pub fn distance_squared(a: [f32; 3], b: [f32; 3]) -> X87 {
    let d = [0, 1, 2].map(|k| X87::load(a[k]) - b[k]);
    let squared = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    assert!(squared >= 0.0 || squared.double().is_nan(), "a square");
    squared
}

/// A bounding box (`GEBoundingBox`): its least and greatest corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Bounds {
    /// A box about `first`, then grown to hold each other point
    /// (`GEBoundingBox::TransformPoint` 10026ff4 and `FUN_100339b5`): a point below the least
    /// replaces it, else one above the greatest replaces that.
    #[allow(clippy::needless_range_loop, reason = "the three axes in the engine's order")]
    fn around(first: [f32; 3], others: &[[f32; 3]]) -> Bounds {
        let mut bounds = Bounds { min: first, max: first };
        for point in others {
            for k in 0..3 {
                if bounds.min[k] <= point[k] {
                    if bounds.max[k] < point[k] {
                        bounds.max[k] = point[k];
                    }
                } else {
                    bounds.min[k] = point[k];
                }
            }
        }
        assert!(others.len() <= 8, "a box's corners at most");
        let ordered = |k: usize| {
            bounds.min[k].partial_cmp(&bounds.max[k]) != Some(core::cmp::Ordering::Greater)
        };
        assert!((0..3).all(ordered), "ordered corners");
        bounds
    }

    /// `GEBoundingBox::Transform` (`lle` 10026e7c): the box about the eight corners each put
    /// through `rows` as points, in the engine's order.
    pub fn transformed(&self, rows: &Rows) -> Bounds {
        let (l, h) = (self.min, self.max);
        let corner = |x: f32, y: f32, z: f32| apply(rows, [x, y, z], true);
        let others = [
            corner(h[0], l[1], l[2]),
            corner(l[0], h[1], l[2]),
            corner(l[0], l[1], h[2]),
            corner(h[0], h[1], h[2]),
            corner(l[0], h[1], h[2]),
            corner(h[0], l[1], h[2]),
            corner(h[0], h[1], l[2]),
        ];
        let bounds = Bounds::around(corner(l[0], l[1], l[2]), &others);
        assert_eq!(others.len(), 7, "the corners after the first");
        bounds
    }

    /// `GEBoundingBox::Intersects(box)` (`lle` 10026b67): false when `other` ends before this
    /// box starts on an axis (`jb`), or `other` starts past this box's end (`ja`), so boxes that
    /// touch meet, whichever is asked, and so do two flat ones in one plane.
    pub fn overlaps(&self, other: &Bounds) -> bool {
        let apart = (0..3).any(|k| other.max[k] < self.min[k])
            || (0..3).any(|k| other.min[k] > self.max[k]);
        assert!(self.min.len() == 3 && other.min.len() == 3);
        !apart
    }

    /// `GEBoundingBox::Contains` (`lle` 10026af9): inside the box grown by [`CONTAINS_SLACK`],
    /// the slack taken off and added on the stack.
    fn contains(&self, point: [f32; 3]) -> bool {
        let outside = (0..3).any(|k| X87::load(self.min[k]) - CONTAINS_SLACK > point[k])
            || (0..3).any(|k| X87::load(self.max[k]) + CONTAINS_SLACK < point[k]);
        !outside
    }

    /// `GEBoundingBox::Intersects(line, t)` (`lle` 10026bc0): the line against the box's six
    /// faces in the engine's order (`LineToPlaneIntersection` 10026d97), each meeting point
    /// inside the box a hit; of the hits, the parameter nearest 0 (an earlier one on a tie).
    pub fn line(&self, line: &Line) -> Option<f32> {
        let faces: [([f32; 3], [f32; 3]); 6] = [
            (self.min, [0.0, 1.0, 0.0]),
            (self.max, [0.0, -1.0, 0.0]),
            (self.max, [0.0, 0.0, -1.0]),
            (self.min, [0.0, 0.0, 1.0]),
            (self.min, [1.0, 0.0, 0.0]),
            (self.max, [-1.0, 0.0, 0.0]),
        ];
        let mut best: Option<f32> = None;
        for (point, normal) in faces {
            let Some(t) = line.plane(point, normal) else { continue };
            if !self.contains(line.point_at(t)) {
                continue;
            }
            best = Some(match best {
                Some(current) if current.abs() <= t.abs() => current,
                _ => t,
            });
        }
        assert_eq!(faces.len(), 6, "a box's faces");
        assert!(best.is_none_or(|t| !t.is_nan()), "a parameter");
        best
    }
}

/// A model's triangle `which` at level `lod`, material `material`, in frame `frame`: its three
/// corners (the material's first vertex plus each index, `GEModel + 0x104`'s vertex buffer).
fn corners(model: &Model<'_>, material: u32, lod: u32, which: u32, frame: u32) -> [[f32; 3]; 3] {
    let base = model.material_vertices(material).0;
    let indices = model.triangle(lod, which);
    let points = indices.map(|i| model.vertex(frame, base + i).position);
    assert!(frame < model.frames, "a frame of the model");
    assert!(indices.iter().all(|i| base + i < model.vertices), "vertices of the model");
    points
}

/// `GEModel::GetPolygonCount(lod)` (`lle` 10031784): the materials' triangle counts at `lod`.
fn polygon_count(model: &Model<'_>, lod: u32) -> u32 {
    let count = (0..model.materials).map(|m| model.material_triangles(m, lod).1).sum::<u32>();
    assert!(lod < model.lods(), "a level of the model");
    assert!(count <= model::COUNT_MAX * 4, "bounded counts");
    count
}

/// The level of detail the model test uses (10033297): `(1 − 0.2) · levels` stored and rounded
/// to nearest, one less when that is every level, then down while a level below the first has
/// fewer than [`DETAIL_TRIANGLES_MIN`] triangles.
fn test_detail(model: &Model<'_>) -> u32 {
    let lods = model.lods();
    let share = (X87::load(1.0) - DETAIL_SKIPPED) * X87::load_double(f64::from(lods));
    let rounded = X87::load(share.store()).round();
    let mut lod = u32::try_from(rounded).unwrap_or(0);
    if lod == lods {
        lod = lods - 1;
    }
    for _ in 0..lods {
        if lod == 0 || polygon_count(model, lod) >= DETAIL_TRIANGLES_MIN {
            break;
        }
        lod -= 1;
    }
    assert!(lod < lods, "a level of the model");
    assert!(lods >= 1, "every model has a level");
    lod
}

/// A physical model as a test reads it: where it is, its model and frame, and its scale.
#[derive(Clone, Copy, Debug)]
pub struct Body<'a> {
    pub transform: Rows,
    pub model: Model<'a>,
    pub frame: u32,
    pub scale: f32,
}

/// A model of a hierarchy waiting its turn in a walk: the model, whether it is the root, and
/// its parent's placed transformation.
#[derive(Clone, Copy)]
struct Pending<'a> {
    model: Model<'a>,
    root: bool,
    parent: Rows,
}

/// A fixed stack of models a walk still has to test, children pushed last first so they come
/// off in order.
struct Walk<'a> {
    pending: [Option<Pending<'a>>; PENDING_MAX],
    count: usize,
}

impl<'a> Walk<'a> {
    fn new(first: Pending<'a>) -> Self {
        let mut walk = Walk { pending: [None; PENDING_MAX], count: 0 };
        walk.pending[0] = Some(first);
        walk.count = 1;
        assert!(walk.count <= PENDING_MAX);
        walk
    }

    fn next(&mut self) -> Option<Pending<'a>> {
        if self.count == 0 {
            return None;
        }
        self.count -= 1;
        let next = self.pending[self.count].take();
        assert!(next.is_some(), "a pending model");
        next
    }

    /// Queues `model`'s children under `placed`, to be tested in order before the rest.
    fn children(&mut self, model: &Model<'a>, placed: &Rows) {
        let children = model.children as usize;
        assert!(self.count + children <= PENDING_MAX, "the table checked the models");
        // Read in order, each from the one before (`Model::child_after`), then queued last
        // first: asking for each by its number read every child before it again.
        let first = self.count;
        let mut previous: Option<Model<'a>> = None;
        for _ in 0..children {
            let child = match &previous {
                None => model.child(0),
                Some(before) => model.child_after(before),
            };
            self.pending[self.count] = Some(Pending { model: child, root: false, parent: *placed });
            self.count += 1;
            previous = Some(child);
        }
        self.pending[first..self.count].reverse();
        assert!(self.count <= PENDING_MAX);
    }
}

/// Whether a model's hierarchy fits the walks: at most [`PENDING_MAX`] models waiting at once.
pub fn fits(model: &Model<'_>) -> bool {
    let mut models = [None; PENDING_MAX];
    let (mut count, mut seen) = (1usize, 0u32);
    models[0] = Some(*model);
    // Each model is visited once, and the file bounds the models.
    for _ in 0..=model::COUNT_MAX {
        if count == 0 {
            return true;
        }
        count -= 1;
        let Some(current) = models[count].take() else { return false };
        seen += 1;
        if count + current.children as usize > PENDING_MAX || seen > model::COUNT_MAX {
            return false;
        }
        for which in (0..current.children).rev() {
            models[count] = Some(current.child(which));
            count += 1;
        }
    }
    assert!(count <= PENDING_MAX, "within the stack");
    false
}

/// The root model's sphere placed, as [`line_hits`] tests it first: its centre and the
/// frame's radius times the scale.
pub fn root_sphere(body: &Body<'_>) -> ([f32; 3], f32) {
    let frame = body.frame.min(body.model.frames - 1);
    let rows = placed(&body.transform, &body.model, true, frame, [body.scale; 3]);
    let centre = apply(&rows, body.model.centre(), true);
    let radius = (X87::load(body.model.radius(frame)) * body.scale).store();
    assert!(centre.iter().all(|v| !v.is_nan()), "a placed centre");
    assert!(!radius.is_nan(), "a radius");
    (centre, radius)
}

/// Whether `inside` holds for any corner of any triangle of `body`'s models at level of detail
/// `lod`, each placed as the walk places it (`FUN_0050e9e9`, the selection box's test of a
/// drawn model: the three corners of each triangle of each material, then the children). A
/// child with fewer levels than the root is read at its last **[port: the original indexes past
/// the end]**. The answer is the same whatever the order, which is the original's.
pub fn any_corner(body: &Body<'_>, lod: u32, mut inside: impl FnMut([f32; 3]) -> bool) -> bool {
    if near_zero(body.scale) {
        return false;
    }
    let mut walk = Walk::new(Pending { model: body.model, root: true, parent: body.transform });
    for _ in 0..PENDING_MAX * 4 {
        let Some(Pending { model, root, parent }) = walk.next() else { return false };
        let frame = body.frame.min(model.frames - 1);
        let rows = placed(&parent, &model, root, frame, [body.scale; 3]);
        let level = lod.min(model.lods().saturating_sub(1));
        for material in 0..model.materials {
            let (first, count) = model.material_triangles(material, level);
            for which in first..first + count {
                let found = corners(&model, material, level, which, frame)
                    .into_iter()
                    .any(|p| inside(apply(&rows, p, true)));
                if found {
                    return true;
                }
            }
        }
        walk.children(&model, &rows);
    }
    assert!(walk.count == 0, "the walk ends");
    false
}

/// `GEPhysicalModel::Intersects(transformation, model, frame, line, detail, t, ranged)`
/// (`lle` 1003297d): whether `line` meets `body`'s model at its frame. For each model of the
/// hierarchy: its sphere (the centre placed, the frame's radius times the scale); then, from
/// detail 1, its frame's box placed; from detail 2, its first level's triangles, a triangle
/// hit when the line meets its plane at a point on it. With `ranged`, a meeting counts only
/// at a parameter in `[0, 1]`. The last parameter found is written to `t`.
pub fn line_hits(body: &Body<'_>, line: &Line, detail: u32, ranged: bool, t: &mut f32) -> bool {
    if near_zero(body.scale) {
        return false;
    }
    let in_range = |hit: Option<f32>, t: &mut f32| match hit {
        Some(found) => {
            *t = found;
            !ranged || (0.0..=1.0).contains(&found)
        }
        None => false,
    };
    let mut walk = Walk::new(Pending { model: body.model, root: true, parent: body.transform });
    for _ in 0..PENDING_MAX * 4 {
        let Some(Pending { model, root, parent }) = walk.next() else { return false };
        let frame = body.frame.min(model.frames - 1);
        let rows = placed(&parent, &model, root, frame, [body.scale; 3]);
        let centre = apply(&rows, model.centre(), true);
        let radius = (X87::load(model.radius(frame)) * body.scale).store();
        let mut hit = in_range(line.sphere(centre, radius), t);
        if hit && detail > 0 {
            let bounds = model.bounds(frame).map(|[min, max]| Bounds { min, max });
            hit = bounds.is_some_and(|b| in_range(b.transformed(&rows).line(line), t));
            if hit && detail > 1 {
                hit = triangles_hit(&model, &rows, frame, line, ranged, t);
            }
        }
        if hit {
            return true;
        }
        walk.children(&model, &rows);
    }
    assert!(walk.count == 0, "the walk ends");
    false
}

/// The triangle part of [`line_hits`]: each material's first-level triangles placed by
/// `rows`; the line's meeting point with a triangle's plane is on it when it is the first
/// corner, or when the line from the first corner through it meets the opposite edge at or
/// beyond it (`s ≥ 1`) within the edge (`0 ≤ t ≤ 1`).
fn triangles_hit(
    model: &Model<'_>,
    rows: &Rows,
    frame: u32,
    line: &Line,
    ranged: bool,
    t: &mut f32,
) -> bool {
    for material in 0..model.materials {
        let (first, count) = model.material_triangles(material, 0);
        for which in first..first + count {
            let [a, b, c] = corners(model, material, 0, which, frame).map(|p| apply(rows, p, true));
            let e1 = [0, 1, 2].map(|k| (X87::load(b[k]) - a[k]).store());
            let e2 = [0, 1, 2].map(|k| (X87::load(c[k]) - a[k]).store());
            let normal = cross(e1, e2);
            let Some(found) = line.plane(a, normal) else { continue };
            *t = found;
            let point = line.point_at(found);
            let on = point == a || {
                let across = Line::toward(a, point);
                let edge = Line::toward(b, c);
                across
                    .lines(&edge)
                    .is_some_and(|(s, u, meet)| meet && s >= 1.0 && (0.0..=1.0).contains(&u))
            };
            if on && (!ranged || (0.0..=1.0).contains(&found)) {
                return true;
            }
        }
    }
    assert!(model.materials >= 1, "a model has materials");
    false
}

/// `GEPhysicalModel::Intersects(transformation, model, transformation, transformation, scale,
/// model, frame, detail)` (`lle` 10033297): whether `body`'s model (the projectile's) meets
/// `target` placed at `target_rows` (its inverse `inverse`, scale `scale`, frame `frame`). For
/// each model of `body`'s hierarchy: the two spheres; from detail 1 its frame's box taken into
/// the target's space against the target's box; from detail 2, the boxes of its triangles
/// against those of the target's (each at the level [`test_detail`] picks).
#[allow(clippy::too_many_arguments, reason = "the engine's own parameters")]
fn models_meet(
    body: &Body<'_>,
    target: &Model<'_>,
    target_rows: &Rows,
    inverse: &Rows,
    scale: f32,
    frame: u32,
    detail: u32,
) -> bool {
    let mut walk = Walk::new(Pending { model: body.model, root: true, parent: body.transform });
    let target_frame = frame.min(target.frames - 1);
    for _ in 0..PENDING_MAX * 4 {
        let Some(Pending { model, root, parent }) = walk.next() else { return false };
        let own = body.frame.min(model.frames - 1);
        let rows = placed(&parent, &model, root, own, [body.scale; 3]);
        let into = compose(inverse, &rows);
        let own_radius = (X87::load(model.radius(own)) * body.scale).store();
        let centre = apply(&rows, model.centre(), true);
        let target_radius = (X87::load(target.radius(target_frame)) * scale).store();
        let target_centre = apply(target_rows, target.centre(), true);
        let sum = (X87::load(target_radius) + own_radius).store();
        let apart = X87::load(sum) * sum < distance_squared(centre, target_centre);
        let mut hit = !apart;
        if hit && detail > 0 {
            let own_box = model.bounds(own).map(|[min, max]| Bounds { min, max });
            let target_box = target.bounds(target_frame).map(|[min, max]| Bounds { min, max });
            hit = match (own_box, target_box) {
                (Some(o), Some(t)) => t.overlaps(&o.transformed(&into)),
                _ => false,
            };
            if hit && detail > 1 {
                hit = triangle_boxes_meet((&model, own, &into), (target, target_frame));
            }
        }
        if hit {
            return true;
        }
        walk.children(&model, &rows);
    }
    assert!(walk.count == 0, "the walk ends");
    false
}

/// The triangle part of [`models_meet`]: each of `own`'s triangles (at its test level, its
/// corners taken into the target's space) boxed, against each of the target's triangles boxed
/// in its own space, the target's box as the one tested.
fn triangle_boxes_meet(own: (&Model<'_>, u32, &Rows), target: (&Model<'_>, u32)) -> bool {
    let (model, frame, into) = own;
    let (other, other_frame) = target;
    let (lod, other_lod) = (test_detail(model), test_detail(other));
    for material in 0..model.materials {
        let (first, count) = model.material_triangles(material, lod);
        for which in first..first + count {
            let [a, b, c] =
                corners(model, material, lod, which, frame).map(|p| apply(into, p, true));
            let boxed = Bounds::around(a, &[b, c]);
            for other_material in 0..other.materials {
                let (other_first, other_count) =
                    other.material_triangles(other_material, other_lod);
                for other_which in other_first..other_first + other_count {
                    let [d, e, f] =
                        corners(other, other_material, other_lod, other_which, other_frame);
                    if Bounds::around(d, &[e, f]).overlaps(&boxed) {
                        return true;
                    }
                }
            }
        }
    }
    assert!(model.materials >= 1 && other.materials >= 1, "models have materials");
    false
}

/// The inverse `GEPhysicalModel::Intersects` takes of a target placed at `rows` with scale
/// `scale` (10032efd): row `i` is column `i` of `rows`, each element divided by its row's
/// factor squared (`1/(s·s)` on the stack, the second and third factors stored part way, as
/// the disassembly does), and the translation the negated translation put through it.
fn inverse_of(rows: &Rows, scale: [f32; 3]) -> Rows {
    let k = scale.map(|s| X87::load(1.0) / (X87::load(s) * s));
    let stored = [k[0].store(), k[1].store(), k[2].store()];
    let mut out = [0.0f32; 12];
    (out[0], out[1], out[2]) =
        ((k[0] * rows[0]).store(), (k[1] * rows[4]).store(), (k[2] * rows[8]).store());
    (out[4], out[5], out[6]) = (
        (k[0] * rows[1]).store(),
        (k[1] * rows[5]).store(),
        (X87::load(rows[9]) * stored[2]).store(),
    );
    (out[8], out[9], out[10]) = (
        (k[0] * rows[2]).store(),
        (X87::load(rows[6]) * stored[1]).store(),
        (X87::load(rows[10]) * stored[2]).store(),
    );
    let back = [-rows[3], -rows[7], -rows[11]];
    let moved = apply(&out, back, true);
    (out[3], out[7], out[11]) = (moved[0], moved[1], moved[2]);
    assert!(out.iter().all(|v| !v.is_nan()) || scale.contains(&0.0));
    assert_eq!(out.len(), 12);
    out
}

/// `GEPhysicalModel::Intersects(transformation, model, frame, line, line used, detail, x, y,
/// z)` (`lle` 10032efd), as `FindReplacementTargetNearOldTarget_0061f6a4` asks it of a
/// projectile `body` against a unit's model `target` at `target_rows` and `frame`, scaled by
/// `scale`: with no scale near 0, the models meet ([`models_meet`]) for the target and each of
/// its children in turn; failing that, with `line` (the projectile's last step, when it moved
/// more than its own scale), the line meets the target placed with the least scale.
pub fn intersects(
    body: &Body<'_>,
    target: (&Model<'_>, &Rows, u32),
    line: Option<&Line>,
    detail: u32,
    scale: [f32; 3],
) -> bool {
    let (model, target_rows, frame) = target;
    let usable = !near_zero(body.scale) && scale.iter().all(|s| !near_zero(*s));
    let largest = {
        let first = if scale[1] < scale[0] { scale[0] } else { scale[1] };
        if first > scale[2] { first } else { scale[2] }
    };
    if usable {
        let mut walk = Walk::new(Pending { model: *model, root: true, parent: *target_rows });
        for _ in 0..PENDING_MAX * 4 {
            let Some(Pending { model: part, root, parent }) = walk.next() else { break };
            let at = frame.min(part.frames - 1);
            let rows = placed(&parent, &part, root, at, scale);
            let inverse = inverse_of(&rows, scale);
            if models_meet(body, &part, &rows, &inverse, largest, at, detail) {
                return true;
            }
            walk.children(&part, &rows);
        }
    }
    let Some(line) = line else { return false };
    let least = {
        let first = if scale[1] < scale[0] { scale[1] } else { scale[0] };
        if scale[2] < first { scale[2] } else { first }
    };
    if near_zero(least) {
        return false;
    }
    let placed_body = Body { transform: *target_rows, model: *model, frame, scale: least };
    let mut t = 0.0;
    let hit = line_hits(&placed_body, line, detail, true, &mut t);
    assert!(!hit || (0.0..=1.0).contains(&t), "a hit on the step");
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: Rows = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

    /// The engine sums the squares x, y and then z in 53 bits (10001dc0 to 10001dce); for these
    /// differences the height first ends one bit higher.
    #[test]
    fn a_squared_distance_adds_the_height_last() {
        let away = [7.658_593_7, 10.525_782, 0.291_406_24];
        let [x, y, z] = away.map(f64::from);
        let squared = distance_squared(away, [0.0; 3]).double();
        assert_eq!(squared.to_bits(), (x * x + y * y + z * z).to_bits());
        assert_ne!(squared.to_bits(), (z * z + y * y + x * x).to_bits(), "the order matters");
    }

    /// Composition is the matrix product with the left's translation added; a scale scales
    /// the rows, translation included.
    #[test]
    fn composing_and_scaling() {
        let moved: Rows = [1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 6.0, 0.0, 0.0, 1.0, 7.0];
        let turned: Rows = [0.0, -1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0, 1.0, 3.0];
        let both = compose(&moved, &turned);
        assert_eq!(both, [0.0, -1.0, 0.0, 6.0, 1.0, 0.0, 0.0, 8.0, 0.0, 0.0, 1.0, 10.0]);
        assert_eq!(compose(&IDENTITY, &turned), turned);
        let big = scaled(&moved, [2.0, 3.0, 4.0]);
        assert_eq!(big, [2.0, 0.0, 0.0, 10.0, 0.0, 3.0, 0.0, 18.0, 0.0, 0.0, 4.0, 28.0]);
    }

    /// The inverse undoes a scaled turn and a move: a point put through both comes back.
    #[test]
    fn the_inverse_undoes_the_placing() {
        let turned: Rows = [0.0, -1.0, 0.0, 4.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0, 1.0, 1.0];
        let rows = scaled(&turned, [2.0, 2.0, 2.0]);
        let rows = [
            rows[0], rows[1], rows[2], 4.0, rows[4], rows[5], rows[6], 2.0, rows[8], rows[9],
            rows[10], 1.0,
        ];
        let inverse = inverse_of(&rows, [2.0, 2.0, 2.0]);
        let point = [0.25, -1.5, 3.0];
        assert_eq!(apply(&inverse, apply(&rows, point, true), true), point);
    }

    /// A line through a unit sphere meets it at the nearer root; one passing beside it does
    /// not; a tangent meets it once.
    #[test]
    fn a_line_meets_a_sphere() {
        let line = Line { start: [-3.0, 0.0, 0.0], direction: [1.0, 0.0, 0.0] };
        assert_eq!(line.sphere([0.0; 3], 1.0), Some(2.0));
        let beside = Line { start: [-3.0, 2.0, 0.0], direction: [1.0, 0.0, 0.0] };
        assert_eq!(beside.sphere([0.0; 3], 1.0), None);
        let tangent = Line { start: [-3.0, 1.0, 0.0], direction: [1.0, 0.0, 0.0] };
        assert_eq!(tangent.sphere([0.0; 3], 1.0), Some(3.0));
    }

    /// A line meets a box at the face nearest its start; one beside it misses; the slack lets
    /// a line along a face's edge in.
    #[test]
    fn a_line_meets_a_box() {
        let bounds = Bounds { min: [-1.0; 3], max: [1.0; 3] };
        let line = Line { start: [0.0, -4.0, 0.0], direction: [0.0, 1.0, 0.0] };
        assert_eq!(bounds.line(&line), Some(3.0));
        let beside = Line { start: [2.0, -4.0, 0.0], direction: [0.0, 1.0, 0.0] };
        assert_eq!(bounds.line(&beside), None);
        let back = Line { start: [0.0, 4.0, 0.0], direction: [0.0, 1.0, 0.0] };
        assert_eq!(bounds.line(&back), Some(-3.0), "behind the start, the face nearer 0");
    }

    /// Two lines in a plane meet where solved; skew lines more than 0.05 apart do not; parallel
    /// lines give none.
    #[test]
    fn two_lines_meet() {
        let a = Line { start: [0.0, 0.0, 0.0], direction: [1.0, 1.0, 0.0] };
        let b = Line { start: [2.0, 0.0, 0.0], direction: [0.0, 1.0, 0.0] };
        assert_eq!(a.lines(&b), Some((2.0, 2.0, true)));
        let skew = Line { start: [2.0, 0.0, 1.0], direction: [0.0, 1.0, 0.0] };
        assert_eq!(a.lines(&skew).map(|m| m.2), Some(false));
        let parallel = Line { start: [0.0, 1.0, 0.0], direction: [1.0, 1.0, 0.0] };
        assert_eq!(a.lines(&parallel), None);
    }

    /// The boxes overlap unless one ends before the other starts: boxes with a face in common
    /// meet whichever is asked (10026b75 `jb`, 10026b9b `ja`), as do two flat boxes in one
    /// plane; the least step apart, they do not.
    #[test]
    fn boxes_that_touch_overlap() {
        let a = Bounds { min: [0.0; 3], max: [1.0; 3] };
        let b = Bounds { min: [1.0, 0.0, 0.0], max: [2.0, 1.0, 1.0] };
        assert!(a.overlaps(&b), "this box ends where the other starts");
        assert!(b.overlaps(&a), "the other ends where this one starts");
        let apart = Bounds { min: [1.0 + f32::EPSILON, 0.0, 0.0], ..b };
        assert!(!a.overlaps(&apart) && !apart.overlaps(&a), "a step apart");
        let flat = Bounds { min: [0.0; 3], max: [1.0, 1.0, 0.0] };
        assert!(flat.overlaps(&flat), "two in one plane");
        let c = Bounds { min: [0.5; 3], max: [3.0; 3] };
        assert!(a.overlaps(&c) && c.overlaps(&a));
        let turned: Rows = [0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let t = a.transformed(&turned);
        assert_eq!(t, Bounds { min: [-1.0, 0.0, 0.0], max: [0.0, 1.0, 1.0] });
    }
}

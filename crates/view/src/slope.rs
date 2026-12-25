//! The terrain's normals, as the engine's mesh keeps and reads them (`Low-Level Engine.dll`).
//!
//! `GETerrainMesh::ComputeVertexNormal` (10038fde) gives each vertex a normal from its eight
//! neighbours' heights: the two beside it on an axis, and the four on its diagonals scaled by
//! `1 / √2` and shared between the axes, over a rise of 5. A neighbour off the map counts as the
//! vertex's own height. The mesh then keeps the nearest of a fixed set of directions
//! (`GEVector::GetQuantizedVersion` 10047b6c, its table made by 1004770e): the points of a
//! 41 × 41 grid on each face of a cube, normalized. Between vertices the normal is the blend of
//! the tile's four corners (`GETerrainMesh::GetMeshNormal` 1003b584).

use rts_engine::map::Map;
use rts_engine::scalar::{round_ties_even, sqrt};

/// The diagonal neighbours' share on each axis, and the rise the slopes are measured over.
const DIAGONAL: f32 = core::f32::consts::FRAC_1_SQRT_2;
const RISE: f32 = 5.0;
/// The steps across a face of the cube of directions, and the step between two of its points.
const FACE_STEPS: f32 = 40.0;
const FACE_STEP: f32 = 2.0 / FACE_STEPS;
const _: () = assert!(RISE > 0.0 && FACE_STEP == 0.05);

/// `v` at length 1.
fn normalized(v: [f32; 3]) -> [f32; 3] {
    let length = sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
    assert!(length > 0.0 && length.is_finite(), "a direction");
    let inverse = 1.0 / length;
    [v[0] * inverse, v[1] * inverse, v[2] * inverse]
}

/// The kept direction nearest `v` (10047b6c): `v` lands on the face of the cube it points at
/// (tried in the original's order: up, +y, +x, −x, −y, down), its two other coordinates there
/// round to the grid, and the grid's point is normalized.
fn quantized(v: [f32; 3]) -> [f32; 3] {
    // The axis across the face, its sign, and the face's two axes.
    const FACES: [(usize, f32, [usize; 2]); 6] = [
        (2, 1.0, [0, 1]),
        (1, 1.0, [0, 2]),
        (0, 1.0, [1, 2]),
        (0, -1.0, [1, 2]),
        (1, -1.0, [0, 2]),
        (2, -1.0, [0, 1]),
    ];
    let within = |(axis, sign, [a, b]): &(usize, f32, [usize; 2])| {
        let reach = v[*axis] * *sign;
        reach > 0.0 && v[*a].abs() <= reach && v[*b].abs() <= reach
    };
    let (axis, sign, [a, b]) = *FACES.iter().find(|f| within(f)).expect("a direction has a face");
    let reach = v[axis] * sign;
    #[allow(clippy::cast_precision_loss, reason = "0 to 40")]
    let grid =
        |c: f32| round_ties_even((c / reach + 1.0) * 0.5 * FACE_STEPS) as f32 * FACE_STEP - 1.0;
    let mut point = [0.0; 3];
    (point[axis], point[a], point[b]) = (sign, grid(v[a]), grid(v[b]));
    normalized(point)
}

/// The normal the terrain keeps at vertex `(x, y)`, at length 1 (10038fde). A vertex off the
/// map stands level at height 0.
pub fn vertex_normal(map: &Map<'_>, x: u32, y: u32) -> [f32; 3] {
    let own = map.vertex_height(x, y).unwrap_or(0.0);
    let at = |dx: i32, dy: i32| {
        let (Some(x), Some(y)) = (x.checked_add_signed(dx), y.checked_add_signed(dy)) else {
            return own;
        };
        map.vertex_height(x, y).unwrap_or(own)
    };
    let rising = (at(-1, -1) - at(1, 1)) * DIAGONAL;
    let falling = (at(-1, 1) - at(1, -1)) * DIAGONAL;
    let normal =
        [at(-1, 0) - at(1, 0) + rising + falling, at(0, -1) - at(0, 1) + rising - falling, RISE];
    // Level ground, most of a map, is the grid's middle point: straight up.
    if normal[0] == 0.0 && normal[1] == 0.0 {
        return [0.0, 0.0, 1.0];
    }
    let kept = quantized(normal);
    assert!(kept[2] >= 0.0, "the ground does not face down");
    assert!(kept.iter().all(|n| n.abs() <= 1.0), "a unit vector");
    kept
}

/// The mesh's normal at the point `(x, y)`: its tile's four corners' blended (1003b584), not at
/// length 1 where they differ. `None` off the map.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "a tile of a map at most 512 wide"
)]
pub fn mesh_normal(map: &Map<'_>, x: f32, y: f32) -> Option<[f32; 3]> {
    let side = map.side();
    assert!(side > 0, "a map with tiles");
    if !(x >= 0.0 && y >= 0.0 && x <= side as f32 && y <= side as f32) {
        return None;
    }
    let (tx, ty) = ((x as u32).min(side - 1), (y as u32).min(side - 1));
    let (fx, fy) = (x - tx as f32, y - ty as f32);
    let corner = |dx: u32, dy: u32| vertex_normal(map, tx + dx, ty + dy);
    let (low, right, up, high) = (corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1));
    let blend: [f32; 3] = core::array::from_fn(|i| {
        let bottom = low[i] + (right[i] - low[i]) * fx;
        let top = up[i] + (high[i] - up[i]) * fx;
        bottom + (top - bottom) * fy
    });
    assert!((0.0..=1.0).contains(&fx) && (0.0..=1.0).contains(&fy), "inside its tile");
    assert!(blend.iter().all(|n| n.is_finite()), "a normal on numbers");
    Some(blend)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{mesh_normal, quantized, vertex_normal};
    use rts_engine::map::{Map, Storage, Tile, counts};
    use std::vec;

    /// A 32-tile map whose vertex heights are `height(x, y)`, handed to `check`.
    fn with_map(height: impl Fn(u32, u32) -> f32, check: impl FnOnce(&Map<'_>)) {
        let (tiles, vertices, visibility) = counts(64, 1);
        let mut tile_storage = vec![Tile::default(); tiles as usize];
        let mut heights = vec![0.0; vertices as usize];
        let mut counters = vec![0; visibility as usize];
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(32, 32, 1, 0, storage).unwrap();
        let side = map.side();
        for y in 0..=side {
            for x in 0..=side {
                assert!(map.restore_height(y * (side + 1) + x, height(x, y)));
            }
        }
        check(&map);
    }

    /// Level ground faces straight up; a plane rising 0.5 a tile along x gives
    /// `−1 − 2·√2·0.5` over 5 before it is kept, the nearest of the grid's points after.
    #[test]
    fn a_slope_leans_by_the_originals_measure() {
        with_map(|_, _| 2.0, |map| assert_eq!(vertex_normal(map, 5, 5), [0.0, 0.0, 1.0]));
        #[allow(clippy::cast_precision_loss, reason = "0 to 64")]
        with_map(
            |x, _| x as f32 * 0.5,
            |map| {
                let found = vertex_normal(map, 5, 5);
                // −2.4142 / 5 = −0.48284, which the grid of 0.05 keeps as −0.5.
                let length = (1.0f32 + 0.25).sqrt();
                assert!((found[0] + 0.5 / length).abs() < 1.0e-6, "{found:?}");
                assert!(found[1].abs() < 1.0e-6 && (found[2] - 1.0 / length).abs() < 1.0e-6);
                // At the map's edge the missing neighbours stand at the vertex's own height.
                let edge = vertex_normal(map, 0, 5);
                assert!(edge[0] < 0.0 && edge[0] > found[0], "half the rise: {edge:?}");
                let between = mesh_normal(map, 5.5, 5.25).unwrap();
                assert!((between[0] - found[0]).abs() < 1.0e-6, "a plane's normal is one");
                assert!(mesh_normal(map, 64.5, 2.0).is_none(), "off the map");
            },
        );
    }

    /// The kept directions: every face's own axis is one, a kept direction keeps itself, and
    /// none is further from the direction kept than half a step on each axis allows.
    #[test]
    fn directions_round_to_the_cubes_grid() {
        for axis in 0..3 {
            for sign in [1.0, -1.0] {
                let mut v = [0.0; 3];
                v[axis] = sign;
                let kept = quantized(v);
                assert!((0..3).all(|i| (kept[i] - v[i]).abs() < 1.0e-6), "{v:?}: {kept:?}");
            }
        }
        for v in [[0.3, -0.7, 0.9], [2.0, 0.1, -0.4], [-0.2, -3.0, 1.0]] {
            let kept = quantized(v);
            let again = quantized(kept);
            let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            for i in 0..3 {
                assert!((kept[i] - again[i]).abs() < 1.0e-6, "kept once, kept for good");
                assert!((kept[i] - v[i] / length).abs() < 0.04, "near: {v:?} {kept:?}");
            }
        }
    }
}

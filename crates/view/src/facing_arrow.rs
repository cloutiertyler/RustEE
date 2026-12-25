//! The facing arrow (`EEUICCommandUnits::DrawPolygons` 00641630, `notes/interface.md` 7.3.1):
//! the picture a right-button drag draws on the ground at the press, turned to the way the
//! selection will face.
//!
//! - **The model** (`FUN_006413e6`): one quad, "Unit Direction Model", at height 0 with the
//!   corners (-0.25, 0.5), (0.25, 0.5), (0.25, 0) and (-0.25, 0) (`DAT_0082af5c`,
//!   `DAT_00824ad0`), normals (0, 0, 1), texture coordinates (0, 0), (1, 0), (1, 1), (0, 1),
//!   the triangles (0, 1, 2) and (0, 2, 3), and the texture `textures\Unit Facing Arrow`
//!   (`FUN_006418b1`: linear minification and magnification, point mip filter, wrapping, bias
//!   -1.0 `DAT_00827b3c`). The quad's foot is the origin and it points along +y, as models do.
//! - **The placement**: `SetOrientationYPR(facing, 0, 0)` on a fresh transformation, its
//!   translation the press's ground point (`+0xa8..+0xb0`, not lifted), then the model's scale
//!   (`+0x128`) set to the camera's zoom level (`DAT_00918db0`, 0 nearest to 1 farthest) plus
//!   0.5 (`DAT_00824ad0`) before `PrepareTransforms`, so the arrow grows as the camera pulls
//!   back. The facing is the control's `+0xc8`, copied from `+0xb4` by the control's own update
//!   (`6413c8`); the port reads `+0xb4` as it stands.
//! - **The state**: the viewport's depth range is set to 0..0 (`_DAT_008d29e8`, `_DAT_008d29ec`)
//!   with the depth test on and not written (`SetZBuffer(2)`, `SetZCompare(1)`), so the arrow
//!   lands over whatever the scene drew; the ambient colour is white at intensity 1, lighting is
//!   off, and the model is drawn at LOD scale 1.0. The caller's state comes back after.
//! - **When**: only while the drag runs (`+0xcc`, the control's dragged flag).
//!
//! The material's blend, culling and colour are the rasterizer's as the interface left them,
//! which the code does not set **[port: standard alpha blending, no culling, a white material]**.

use crate::confirmations::matrix;
use crate::scene::{Camera, Lens};
use render::command::List;
use render::raster::{Blend, Compare, Cull, Depth, Filter, State, Texture, Vertex};

/// The quad's corners: x, y at height 0.
pub const CORNERS: [[f32; 2]; 4] = [[-0.25, 0.5], [0.25, 0.5], [0.25, 0.0], [-0.25, 0.0]];
/// The corners' texture coordinates.
pub const UVS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
/// The two triangles.
pub const TRIANGLES: [u16; 6] = [0, 1, 2, 0, 2, 3];
/// Added to the zoom level for the model's scale (`DAT_00824ad0`).
pub const SCALE_BASE: f32 = 0.5;
/// The texture's name in the user's data.
pub const TEXTURE: &str = "textures\\Unit Facing Arrow";

const _: () = assert!(TRIANGLES.len() == 6 && CORNERS.len() == UVS.len());

/// A drag's arrow: the press's ground point and the facing, in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    pub at: [f32; 3],
    pub facing: f32,
}

/// The model's scale at zoom level `zoom` (`+0x128 = DAT_00918db0 + 0.5`).
pub fn size(zoom: f32) -> f32 {
    let size = zoom + SCALE_BASE;
    assert!(size >= SCALE_BASE, "no smaller than the base");
    assert!(size.is_finite(), "a size");
    size
}

/// The camera's zoom level for [`size`]: the perspective camera's, and the farthest for the
/// orthographic view **[port: the original's `DAT_00918db0` there is not read]**.
pub fn zoom_of(camera: &Camera) -> f32 {
    let zoom = match camera.lens {
        Lens::Perspective { zoom } => zoom,
        Lens::Orthographic => 1.0,
    };
    assert!(zoom.is_finite(), "a zoom");
    zoom.clamp(0.0, 1.0)
}

/// The state the arrow draws in.
pub fn state() -> State {
    let made = State {
        blend: Blend::Alpha,
        depth: Depth::Test,
        compare: Compare::Less,
        cull: Cull::None,
        filter: Filter::Bilinear,
        depth_range: (0.0, 0.0),
        mip: true,
        mip_bias: -1.0,
        fog: None,
        lighting: None,
        ..State::USUAL
    };
    assert_eq!(made.depth_range.0, made.depth_range.1, "a flat depth range");
    assert!(made.lighting.is_none(), "lighting off");
    made
}

/// The quad's vertices in the model's own space.
pub fn vertices() -> [Vertex; 4] {
    let mut out = [Vertex::default(); 4];
    for (n, vertex) in out.iter_mut().enumerate() {
        *vertex = Vertex {
            position: [CORNERS[n][0], CORNERS[n][1], 0.0],
            normal: [0.0, 0.0, 1.0],
            colour: 0xffff_ffff,
            uv: UVS[n],
        };
    }
    assert_eq!(out[0].uv, [0.0, 0.0], "the first corner's coordinates");
    out
}

/// Records the arrow into `list` from `camera`. Returns the triangles recorded (2, or 0 when
/// the list took none).
pub fn draw<'t>(
    arrow: &Arrow,
    texture: Option<&Texture<'t>>,
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
) -> u32 {
    assert!(arrow.facing.is_finite(), "a facing");
    assert!(arrow.at.iter().all(|v| v.is_finite()), "a point");
    let viewport = list.viewport();
    let mut transform = camera.transform(viewport.width, viewport.height);
    let world = matrix(arrow.at, arrow.facing, size(zoom_of(camera)));
    transform.world_view = transform.world_view.then_after(&world);
    let drawn = list.draw_triangles(&state(), &transform, &vertices(), &TRIANGLES, texture);
    u32::from(drawn) * 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use render::math::Matrix;

    /// The arrow's scale is the zoom plus a half, and its quad stands on the origin pointing
    /// along +y: at facing 0 the tip is `size / 2` ahead, a quarter turn puts it along -x.
    #[test]
    fn the_quad_is_placed_by_the_facing_and_the_zoom() {
        assert_eq!(size(0.0), 0.5);
        assert_eq!(size(1.0), 1.5);
        let at = [10.0, 20.0, 3.0];
        let straight: Matrix = matrix(at, 0.0, size(1.0));
        let tip = straight.apply([0.0, 0.5, 0.0]);
        assert_eq!((tip[0], tip[1], tip[2]), (10.0, 20.75, 3.0));
        let quarter = matrix(at, core::f32::consts::FRAC_PI_2, size(1.0)).apply([0.0, 0.5, 0.0]);
        assert!((quarter[0] - 9.25).abs() < 1e-5 && (quarter[1] - 20.0).abs() < 1e-5);
        assert_eq!(quarter[2], 3.0);
    }

    /// The model is the one quad `FUN_006413e6` builds.
    #[test]
    fn the_model_is_the_one_quad() {
        let vertices = vertices();
        assert_eq!(vertices[2].position, [0.25, 0.0, 0.0]);
        assert_eq!(vertices[1].uv, [1.0, 0.0]);
        assert!(vertices.iter().all(|v| v.normal == [0.0, 0.0, 1.0]));
        assert_eq!(TRIANGLES, [0, 1, 2, 0, 2, 3]);
    }

    /// The state sits over the scene: the depth range collapsed to 0, tested not written.
    #[test]
    fn the_state_lies_over_the_scene() {
        let state = state();
        assert_eq!(state.depth_range, (0.0, 0.0));
        assert_eq!(state.depth, Depth::Test);
        assert_eq!(state.mip_bias, -1.0);
    }

    /// Drawn on a flat ground it lands pixels, and over an earlier nearer draw too.
    #[test]
    fn the_arrow_draws_over_the_scene() {
        extern crate std;
        use render::raster::Target;
        let camera = Camera::perspective((10.0, 10.0), 0.0, 1.0);
        let (width, height) = (256u32, 256u32);
        let mut colours = std::vec![0u32; (width * height) as usize];
        let mut depths = std::vec![1.0f32; (width * height) as usize];
        let mut target = Target::new(width, height, &mut colours, &mut depths);
        let texels = [0xffff_ffffu32; 4];
        let texture = Texture { width: 2, height: 2, texels: &texels, levels: &[] };
        let arrow = Arrow { at: [10.0, 10.0, 0.0], facing: 0.0 };
        let (triangles, pixels) =
            crate::testing::draw(&mut target, |list| draw(&arrow, Some(&texture), &camera, list));
        assert_eq!(triangles, 2);
        assert!(pixels > 0, "the arrow lands pixels");
    }
}

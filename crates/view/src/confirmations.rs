//! Command confirmations (`EEE3DCommandConfirmation`, `dbgfxeffects` effect type 65,
//! `notes/rendering.md` 10.9): the ring that answers an order, at the point clicked or on the
//! unit ordered, swelling and fading over its life.
//!
//! - **Its model** (its constructors 004e26be and 004e2731): the effects' shared level square,
//!   one unit across (`DAT_008d2664`, [`horizontal_plane`]), never the model its graphic names
//!   (`waypoint` in the user's data, twice as wide and raised). So a ring's size is its width.
//! - **Its record** (`Initialize` 004e2855): its graphic's frames, the record's two sizes and lifetime, its mode (the record's `+0x90`, the graphic effect's
//!   `+0x60`), and whether its frames start over (the byte `+0xdc`).
//! - **Its colour** (`Initialize`): by its mode, from the six colours the static initializers
//!   004e2598 to 004e2696 store ([`GREEN`] to [`PINK`]); a ring made on a unit takes the unit's
//!   selection size (class `+0x464`) times 1.25 (`DAT_00827588`) as its full size and as a
//!   factor of its first.
//! - **Its life** (`Update` 004e2e1e): its age grows by the frame's milliseconds and it ends past
//!   its lifetime; a ring of any mode but the path's stays on its unit; its frame steps by the
//!   graphic's frame time, the milliseconds carried, the frames counted to nearest (`fistp`),
//!   and past the graphic's last frame it starts over when the record says so and ends
//!   otherwise.
//! - **Its look** (`DrawPass4` 004e2b9c): `s = cos(π/2 − age / lifetime · π)` held to 0..1; the
//!   size `start + (full − start) · s`, nothing at 0 or less; the opacity `s`. The model stands
//!   at the ring's place turned by the camera's yaw less π/4, scaled by the size, its first
//!   material coloured, lit white (`SetLightingPresetWhite`), no fog, depth tested not written,
//!   blended (4, 5), with one of three textures (`LoadUnitOverlayAssets_0050c1a2`): the path's
//!   for mode 0, the click's at the ring's frame for mode 3, the unit's otherwise.
//!
//! Presentation only: nothing here reaches the simulation.

use crate::model::{Pose, Sun, draw_model_tree_dressed};
use crate::scene::Camera;
use model::Model;
use render::command::List;
use render::math::Matrix;
use render::raster::{Blend, Compare, Depth, State, Texture};
use rts_engine::scalar::{cos, round_ties_even, sin};

/// The `dbgfxeffects` effect type of a command confirmation.
pub const EFFECT_TYPE: i32 = 65;
/// The colours, red, green and blue, as the static initializers store them: 004e2598 (green,
/// 0.37 `_DAT_0082b60c`), 004e25ca (orange), 004e2600 (red, 0.15 `_DAT_00825504`), 004e2632
/// (yellow), 004e2664 (blue, 0.05 `_DAT_00825508`, which nothing reads) and 004e2696 (pink).
pub const GREEN: [f32; 3] = [0.37, 1.0, 0.37];
pub const ORANGE: [f32; 3] =
    [f32::from_bits(0x3f70_a3d7), f32::from_bits(0x3f1c_28f6), f32::from_bits(0x3e85_1eb8)];
pub const RED: [f32; 3] = [1.0, 0.15, 0.15];
pub const YELLOW: [f32; 3] = [1.0, 1.0, 0.1];
pub const BLUE: [f32; 3] = [0.05, 0.05, 1.0];
pub const PINK: [f32; 3] = [1.0, 0.5, 1.0];
/// A ring on a unit is the unit's selection size times this (`DAT_00827588`).
pub const UNIT_SIZE_FACTOR: f32 = 1.25;
/// The most rings alive at once **[port]**: a click makes one, an order at most one a unit.
pub const CONFIRMATIONS_MAX: usize = 64;

const _: () = assert!(ORANGE[0] > 0.93 && ORANGE[0] < 0.95 && ORANGE[2] > 0.25);
const _: () = assert!(UNIT_SIZE_FACTOR > 1.0 && CONFIRMATIONS_MAX >= 8);

/// What a record's ring confirms (the graphic effect's `+0x60`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 0, "Move": a path's end, coloured by the goal there.
    Path,
    /// 1, "Attack": red.
    Attack,
    /// 2, "Gather / Other": yellow.
    Other,
    /// 3, "Mouse Click No Unit": green, on the ground clicked, its texture's frames played.
    Click,
    /// 4, "Mouse Click Unit": yellow, or red on an enemy's unit.
    ClickUnit,
}

/// Which of the three textures a ring takes (`DAT_00912d34`, `DAT_00912d30`, `DAT_00912d38`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picture {
    /// `textures\PathCommandConfirmation`.
    Path,
    /// `textures\UnitCommandConfirmation`.
    Unit,
    /// `textures\ClickCommandConfirmation`, at the ring's frame.
    Click,
}

impl Mode {
    /// The mode a record's `+0x90` names; `None` past 4, which `Initialize` leaves uncoloured.
    pub fn from_record(value: i32) -> Option<Mode> {
        let mode = match value {
            0 => Mode::Path,
            1 => Mode::Attack,
            2 => Mode::Other,
            3 => Mode::Click,
            4 => Mode::ClickUnit,
            _ => return None,
        };
        assert!((0..=4).contains(&value), "one of five");
        Some(mode)
    }

    /// The texture `DrawPass4` binds for a ring of this mode.
    pub fn picture(self) -> Picture {
        let picture = match self {
            Mode::Path => Picture::Path,
            Mode::Click => Picture::Click,
            Mode::Attack | Mode::Other | Mode::ClickUnit => Picture::Unit,
        };
        assert!(picture != Picture::Click || self == Mode::Click, "only clicks play frames");
        picture
    }
}

/// A command confirmation record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The `dbgraphics` position whose frames and alpha reference it takes (`+0x74`).
    pub graphic: i32,
    /// Its first and full sizes (`+0x78`, `+0x7c`, the graphic effect's `+0x1c` and `+0x18`).
    pub radius_start: f32,
    pub radius: f32,
    /// `+0x8c`, the graphic effect's `+0x74`.
    pub lifetime_milliseconds: u32,
    pub mode: Mode,
    /// Its frames start over past the last (`+0xdc`, the graphic effect's `+0x84`).
    pub looping: bool,
    /// Its graphic's alpha reference (`+0x300`, half for every ring), which the caller fills in:
    /// a ring is not drawn where its alpha is no greater, so it thins away as it fades rather
    /// than fading to nothing.
    pub alpha_above: u8,
}

fn word(record: &[u8], offset: usize) -> [u8; 4] {
    let bytes: [u8; 4] = record[offset..offset + 4].try_into().expect("four bytes");
    assert!(offset % 4 == 0, "aligned words");
    bytes
}

impl Look {
    /// The ring a `dbgfxeffects` record makes, when it is a command confirmation of a known mode.
    pub fn read(record: &[u8]) -> Option<Look> {
        assert!(record.len() >= crate::effects::RECORD_BYTES, "a whole record");
        if i32::from_le_bytes(word(record, 0x6c)) != EFFECT_TYPE {
            return None;
        }
        let real = |offset| {
            let value = f32::from_le_bytes(word(record, offset));
            if value.is_finite() { value } else { 0.0 }
        };
        let look = Look {
            graphic: i32::from_le_bytes(word(record, 0x74)),
            radius_start: real(0x78),
            radius: real(0x7c),
            lifetime_milliseconds: u32::try_from(i32::from_le_bytes(word(record, 0x8c)))
                .unwrap_or(0),
            mode: Mode::from_record(i32::from_le_bytes(word(record, 0x90)))?,
            looping: record[0xdc] != 0,
            alpha_above: 0,
        };
        assert!(look.radius.is_finite() && look.radius_start.is_finite(), "sizes are numbers");
        assert!(look.lifetime_milliseconds <= i32::MAX.unsigned_abs(), "from an i32");
        Some(look)
    }
}

/// What a path's end says of its goal (`Initialize`, mode 0, for a unit with a complex part).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathEnd {
    /// The unit's goal queue ends in a place to go (an `EEUGLocation`): `blocked` when the
    /// ring's tile is one the unit cannot stand on and its player has explored it
    /// (`IsTilePassableForUnit_0062c7c8`, `TileIsExploredByPlayer_00404a8a`), `forced` its
    /// byte `+0x30`.
    Place { blocked: bool, forced: bool },
    /// No place: `unloading` when the unit's goal is to unload a transport (kind 8).
    Other { unloading: bool },
}

/// What a ring is made on: nothing (a click on the ground), or a unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum On {
    Ground,
    Unit {
        /// Its class's selection size (`+0x464`).
        selection_size: f32,
        /// Owned by a player other than the person's, not the world, that the person is at war
        /// with (`player+0x9e4` by the owner's slot).
        enemy: bool,
        /// For a path's ring: its goal, and whether it is the unit's first goal queue (`+0x88`
        /// 0), the only one whose ring takes the unit's size; `None` for a unit without a
        /// complex part.
        path: Option<(PathEnd, bool)>,
    },
}

/// The colour `Initialize` gives a ring of `mode` made on `on`, and whether the unit's size
/// scales it.
pub fn colour(mode: Mode, on: On) -> ([f32; 3], bool) {
    let made = match (mode, on) {
        (Mode::Attack, _) => (RED, true),
        (Mode::Other, _) => (YELLOW, true),
        (Mode::Click, _) => (GREEN, true),
        (Mode::ClickUnit, On::Unit { enemy: true, .. }) => (RED, true),
        (Mode::ClickUnit, _) => (YELLOW, true),
        (Mode::Path, On::Ground | On::Unit { path: None, .. }) => (PINK, false),
        (Mode::Path, On::Unit { path: Some((end, first)), .. }) => {
            let colour = match end {
                PathEnd::Place { blocked: true, .. } => RED,
                PathEnd::Place { forced: false, .. } => ORANGE,
                PathEnd::Place { forced: true, .. } => GREEN,
                PathEnd::Other { unloading: true } => YELLOW,
                PathEnd::Other { unloading: false } => PINK,
            };
            (colour, first)
        }
    };
    assert!(made.0.iter().all(|c| (0.0..=1.0).contains(c)), "a colour");
    assert!(mode != Mode::Path || made.0 != BLUE, "blue is never chosen");
    made
}

/// A graphic's first animation (graphic `+0x350`, `+0x388`, `+0x3c0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frames {
    pub first: u32,
    pub last: u32,
    pub milliseconds: u32,
}

/// One ring alive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Confirmation {
    /// Its record's position.
    pub record: u16,
    /// The unit it stays on, for any mode but the path's.
    pub unit: Option<u32>,
    pub position: [f32; 3],
    pub colour: [f32; 3],
    /// Its first and full sizes (`+0x74`, `+0x78`).
    pub sizes: [f32; 2],
    /// Milliseconds lived (`+0x6c`).
    pub age: f32,
    /// Its texture frame (`+0x80`) and the milliseconds carried toward the next (`+0x7c`).
    pub frame: u32,
    pub carry: f32,
}

impl Confirmation {
    /// A new ring of `record` at `at` on `on` (`Initialize` 004e2855): its colour and sizes, its
    /// frame the graphic's first.
    pub fn new(record: u16, look: &Look, (at, on): ([f32; 3], On), frames: Frames) -> Self {
        let (colour, sized) = colour(look.mode, on);
        let mut sizes = [look.radius_start, look.radius];
        let mut unit_size = None;
        if let (true, On::Unit { selection_size, .. }) = (sized, on) {
            let size = selection_size * UNIT_SIZE_FACTOR;
            sizes = [size * look.radius_start, size];
            unit_size = Some(size);
        }
        let made = Confirmation {
            record,
            unit: None,
            position: at,
            colour,
            sizes,
            age: 0.0,
            frame: frames.first,
            carry: 0.0,
        };
        assert!(at.iter().all(|v| v.is_finite()), "placed somewhere");
        assert!(unit_size.is_none_or(|s| s == made.sizes[1]), "a unit's ring its full size");
        made
    }

    /// One frame of `elapsed` milliseconds (`Update` 004e2e1e), `at` where its unit stands when
    /// it stays on one: returns whether it lives.
    pub fn step(
        &mut self,
        look: &Look,
        frames: Frames,
        elapsed: f32,
        at: Option<[f32; 3]>,
    ) -> bool {
        assert!(elapsed >= 0.0, "time runs forward");
        self.age += elapsed;
        #[allow(clippy::cast_precision_loss, reason = "lifetimes in milliseconds")]
        if self.age > look.lifetime_milliseconds as f32 {
            return false;
        }
        if let (false, Some(at)) = (look.mode == Mode::Path, at) {
            self.position = at;
        }
        let mut carry = self.carry + elapsed;
        let mut frame = self.frame;
        #[allow(clippy::cast_precision_loss, reason = "frame times in milliseconds")]
        let time = frames.milliseconds as f32;
        if frames.milliseconds > 0 && time <= carry {
            // `fistp` at the default rounding: the frames counted to nearest, the rest carried
            // (below 0 when rounded up).
            let counted = u32::try_from(round_ties_even(carry / time)).unwrap_or(0);
            frame = self.frame.saturating_add(counted);
            #[allow(clippy::cast_precision_loss, reason = "few frames")]
            let spent = counted.saturating_mul(frames.milliseconds) as f32;
            carry -= spent;
            if frame > frames.last {
                if !look.looping {
                    return false;
                }
                frame = frames.first;
            }
        }
        (self.frame, self.carry) = (frame, carry);
        assert!(self.frame <= frames.last.max(frames.first), "within the animation");
        assert!(self.position.iter().all(|v| v.is_finite()), "a place");
        true
    }

    /// Its size and opacity now (`DrawPass4`): `None` when it draws nothing.
    pub fn look(&self, look: &Look) -> Option<(f32, f32)> {
        #[allow(clippy::cast_precision_loss, reason = "lifetimes in milliseconds")]
        let lifetime = look.lifetime_milliseconds as f32;
        let share = cos(core::f32::consts::FRAC_PI_2 - self.age / lifetime * core::f32::consts::PI);
        let share = if share < 0.0 { 0.0 } else { share.min(1.0) };
        let size = (self.sizes[1] - self.sizes[0]) * share + self.sizes[0];
        assert!((0.0..=1.0).contains(&share) || share.is_nan(), "a share");
        (size > 0.0).then_some((size, share))
    }
}

/// Where a ring's model stands: at `position`, turned about the vertical by `yaw`
/// (`SetOrientationYPR(yaw, 0, 0)`), scaled by `size`.
pub fn matrix(position: [f32; 3], yaw: f32, size: f32) -> Matrix {
    let (s, c) = (sin(yaw), cos(yaw));
    let mut m = Matrix::translation(position[0], position[1], position[2]);
    let rotation = [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]];
    for (row, values) in rotation.iter().enumerate() {
        for (column, value) in values.iter().enumerate() {
            m.0[row * 4 + column] = value * size;
        }
    }
    assert!(m.0.iter().all(|v| v.is_finite()), "a finite placement");
    assert!(size > 0.0, "drawn at a size");
    m
}

/// Bytes of the model [`horizontal_plane`] writes.
pub const PLANE_BYTES: usize = 328;

/// The square's corners: where each is, and its place in the texture.
const CORNERS: [([f32; 2], [f32; 2]); 4] = [
    ([-0.5, 0.5], [0.0, 0.0]),
    ([0.5, 0.5], [1.0, 0.0]),
    ([-0.5, -0.5], [0.0, 1.0]),
    ([0.5, -0.5], [1.0, 1.0]),
];

/// `EEEffect::sHorizontalPlane` (`DAT_008d2664`, built by 004f852a) as a model file of its own:
/// one material, two triangles, four corners half a unit out from its middle at height 0, facing
/// up, the whole texture over it.
pub fn horizontal_plane() -> [u8; PLANE_BYTES] {
    let mut bytes = [0u8; PLANE_BYTES];
    let mut at = 0usize;
    let mut put = |word: [u8; 4]| {
        bytes[at..at + 4].copy_from_slice(&word);
        at += 4;
    };
    put(*b"SSMF");
    // Version 2.0; triangles, vertices, tag points, materials, frames, children, levels; an empty
    // name, the middle at the origin, and the level's two triangles.
    let head = [2u32, 2, 4, 0, 1, 1, 0, 1, 0, 0, 0, 0, 2, 0, 1, 2, 2, 1, 3];
    // The material: no name, its word, its triangles from 0, its vertices from 0, no texture.
    let material = [0u32, 0, 0, 2, 0, 4, 0];
    head.iter().chain(&material).for_each(|n| put(n.to_le_bytes()));
    // The frame: its bounding radius, the corners, the identity, its box.
    put(core::f32::consts::FRAC_1_SQRT_2.to_le_bytes());
    for ([x, y], [u, v]) in CORNERS {
        [x, y, 0.0, 0.0, 0.0, 1.0, u, v].iter().for_each(|n| put(n.to_le_bytes()));
    }
    for n in 0..16u32 {
        put(if n % 5 == 0 { 1.0f32 } else { 0.0 }.to_le_bytes());
    }
    [-0.5f32, -0.5, 0.0, 0.5, 0.5, 0.0].iter().for_each(|n| put(n.to_le_bytes()));
    assert_eq!(at, PLANE_BYTES, "every byte written");
    assert_eq!(&bytes[..4], b"SSMF", "a model file");
    bytes
}

/// Records every ring of `confirmations` from `camera` into `list`, each its record's look
/// from `looks`, on the shared square, its texture from `pictures`. `indices` is scratch of at
/// least [`crate::model::MODEL_INDICES_MAX`]. Returns the triangles recorded.
pub fn draw<'t>(
    confirmations: &[Confirmation],
    looks: &dyn Fn(u16) -> Option<Look>,
    pictures: &dyn Fn(Picture, u32) -> Option<Texture<'t>>,
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    assert!(indices.len() >= crate::model::MODEL_INDICES_MAX, "room for a model's triangles");
    assert!(confirmations.len() <= CONFIRMATIONS_MAX, "a bounded list");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let yaw = camera.object_yaw();
    let light = Sun { ambient: [1.0; 3], direct: [0.0; 3], fog: None, ..Sun::UNITS };
    let plane = horizontal_plane();
    let (model, _) = Model::parse(&plane).expect("the square is a model");
    let mut written = 0u32;
    for ring in confirmations {
        let Some(look) = looks(ring.record) else { continue };
        let Some((size, opacity)) = ring.look(&look) else { continue };
        let texture = pictures(look.mode.picture(), ring.frame);
        let world = matrix(ring.position, yaw, size);
        let colour = ring.colour;
        let above = Some(look.alpha_above);
        let dress =
            move |state: State| State { alpha_above: above, ..ring_state(state, colour, opacity) };
        let skin = |_: &Model<'_>, _: u32| texture;
        written += draw_model_tree_dressed(
            &model,
            (&world, Pose::still(0)),
            &transform,
            (&skin, [1.0; 3], 1.0),
            (&light, (&dress, &|_| {})),
            list,
            indices,
        );
    }
    written
}

/// A ring's state (`DrawPass4`): no fog, depth tested (less) at the near end of the range, as
/// the terrain's pass leaves it, and not written, blended (4, 5), lit
/// white with no sun, its material the ring's colour at its opacity (`GEModel::SetOpacity`).
fn ring_state(state: State, colour: [f32; 3], opacity: f32) -> State {
    let lighting = state.lighting.map(|mut lighting| {
        lighting.ambient = [1.0; 3];
        lighting.sun = None;
        lighting.material = [colour[0], colour[1], colour[2], opacity];
        lighting.vertex_colour = false;
        lighting
    });
    let made = State {
        depth: Depth::Test,
        compare: Compare::Less,
        depth_range: (0.0, 0.0),
        blend: Blend::Alpha,
        fog: None,
        lighting,
        ..state
    };
    assert!(made.fog.is_none(), "drawn without fog");
    assert_eq!(made.depth, Depth::Test, "never written");
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(mode: i32, radius: f32, looping: bool) -> [u8; crate::effects::RECORD_BYTES] {
        let mut bytes = [0u8; crate::effects::RECORD_BYTES];
        bytes[0x6c..0x70].copy_from_slice(&EFFECT_TYPE.to_le_bytes());
        bytes[0x74..0x78].copy_from_slice(&770i32.to_le_bytes());
        bytes[0x78..0x7c].copy_from_slice(&0.1f32.to_le_bytes());
        bytes[0x7c..0x80].copy_from_slice(&radius.to_le_bytes());
        bytes[0x8c..0x90].copy_from_slice(&800i32.to_le_bytes());
        bytes[0x90..0x94].copy_from_slice(&mode.to_le_bytes());
        bytes[0xdc] = u8::from(looping);
        bytes
    }

    /// The static initializers' colours as stored: orange is 0.94, 0.61 and 0.26 to the float
    /// (`0x3f70a3d7`, `0x3f1c28f6`, `0x3e851eb8`), and green's and red's minor channels are the
    /// constants 0.37 and 0.15 they load.
    #[test]
    fn the_colours_are_the_initializers() {
        assert_eq!(ORANGE, [0.94, 0.61, 0.26]);
        assert_eq!((GREEN[0].to_bits(), RED[1].to_bits()), (0x3ebd_70a4, 0x3e19_999a));
        assert_eq!(BLUE[0].to_bits(), 0x3d4c_cccd, "0.05");
    }

    /// `Initialize`'s choices: an attack red, gather yellow, a click on the ground green; a click
    /// on a unit yellow, red on an enemy's; a path's end red when blocked and explored, green
    /// when forced, orange otherwise, yellow for an unload and pink with no place or no complex
    /// part. A unit's ring is its selection size × 1.25 (the first size that times the record's),
    /// but a path's only on the first goal queue.
    #[test]
    fn the_rings_take_their_colours_and_sizes() {
        let unit = |enemy, path| On::Unit { selection_size: 2.0, enemy, path };
        assert_eq!(colour(Mode::Attack, On::Ground), (RED, true));
        assert_eq!(colour(Mode::Other, unit(false, None)), (YELLOW, true));
        assert_eq!(colour(Mode::Click, On::Ground), (GREEN, true));
        assert_eq!(colour(Mode::ClickUnit, unit(false, None)), (YELLOW, true));
        assert_eq!(colour(Mode::ClickUnit, unit(true, None)), (RED, true));
        let place = |blocked, forced| Some((PathEnd::Place { blocked, forced }, true));
        assert_eq!(colour(Mode::Path, unit(false, place(true, true))).0, RED);
        assert_eq!(colour(Mode::Path, unit(false, place(false, true))).0, GREEN);
        assert_eq!(colour(Mode::Path, unit(false, place(false, false))).0, ORANGE);
        let other = |unloading| Some((PathEnd::Other { unloading }, false));
        assert_eq!(colour(Mode::Path, unit(false, other(true))), (YELLOW, false));
        assert_eq!(colour(Mode::Path, unit(false, other(false))), (PINK, false));
        assert_eq!(colour(Mode::Path, On::Ground), (PINK, false));
        let look = Look::read(&record(4, 0.35, true)).expect("a click on a unit");
        let frames = Frames { first: 0, last: 0, milliseconds: 100 };
        let ring = Confirmation::new(211, &look, ([1.0, 2.0, 0.0], unit(true, None)), frames);
        assert_eq!((ring.colour, ring.sizes), (RED, [2.5 * 0.1, 2.5]));
        let ground = Look::read(&record(3, 0.7, false)).expect("a click on the ground");
        let ring = Confirmation::new(209, &ground, ([1.0, 2.0, 0.0], On::Ground), frames);
        assert_eq!((ring.colour, ring.sizes), (GREEN, [0.1, 0.7]));
    }

    /// The shared square (004f852a): one unit across at height 0, facing up, its texture the
    /// right way up. So a ring on a unit, 1.25 times its selection size across, stays just inside
    /// the unit's selection ring, 1.3 times it across, as NeoEE's pictures show it.
    #[test]
    fn a_ring_is_a_level_square_one_unit_across() {
        let bytes = horizontal_plane();
        let (model, trailing) = Model::parse(&bytes).expect("a model");
        assert_eq!((trailing, model.materials, model.radius(0)), (0, 1, 0.5f32.sqrt()));
        let corners = [0u32, 1, 2, 3].map(|n| model.vertex(0, n));
        for (vertex, ([x, y], uv)) in corners.iter().zip(CORNERS) {
            assert_eq!((vertex.position, vertex.normal), ([x, y, 0.0], [0.0, 0.0, 1.0]));
            assert_eq!(vertex.texture, uv);
        }
    }

    /// `DrawPass4`'s swell: at its start nothing (the share 0, so the first size, and drawn
    /// only above 0), at half its life whole (the full size, opaque), at a quarter `sin(π/4)`;
    /// `Update` ends it past 800 ms.
    #[test]
    fn a_ring_swells_and_fades_on_a_half_sine() {
        let look = Look::read(&record(3, 0.7, false)).expect("a ring");
        assert_eq!((look.mode, look.graphic, look.looping), (Mode::Click, 770, false));
        let frames = Frames { first: 0, last: 9, milliseconds: 80 };
        let mut ring = Confirmation::new(209, &look, ([0.0; 3], On::Ground), frames);
        let (size, opacity) = ring.look(&look).expect("the first size shows");
        assert!((size - 0.1).abs() < 1.0e-6 && opacity.abs() < 1.0e-6, "starts small, unseen");
        assert!(ring.step(&look, frames, 400.0, None));
        let (size, opacity) = ring.look(&look).expect("whole");
        assert!((size - 0.7).abs() < 1.0e-6 && (opacity - 1.0).abs() < 1.0e-6);
        assert_eq!((ring.frame, ring.carry), (5, 0.0), "400 / 80 frames");
        let mut early = Confirmation::new(209, &look, ([0.0; 3], On::Ground), frames);
        assert!(early.step(&look, frames, 200.0, None));
        let (_, opacity) = early.look(&look).expect("swelling");
        assert!((opacity - core::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-5, "sin(π/4)");
        assert_eq!((early.frame, early.carry), (2, 40.0), "200 / 80 rounds to 2, 40 carried");
        assert!(!ring.step(&look, frames, 401.0, None), "over past 800 ms");
    }

    /// Frames counted to nearest leave a negative carry; past the last frame a looping ring
    /// starts over and another ends; a unit's ring follows it, a path's stays.
    #[test]
    fn frames_round_and_rings_follow_their_units() {
        let looping = Look::read(&record(4, 0.35, true)).expect("a ring");
        let frames = Frames { first: 1, last: 3, milliseconds: 100 };
        let mut ring = Confirmation::new(211, &looping, ([0.0; 3], On::Ground), frames);
        assert!(ring.step(&looping, frames, 160.0, Some([5.0, 6.0, 1.0])));
        assert_eq!((ring.frame, ring.carry, ring.position), (3, -40.0, [5.0, 6.0, 1.0]));
        assert!(ring.step(&looping, frames, 150.0, None), "it starts over");
        assert_eq!(ring.frame, 1);
        let once = Look { looping: false, ..looping };
        let mut ring = Confirmation::new(211, &once, ([0.0; 3], On::Ground), frames);
        assert!(!ring.step(&once, frames, 300.0, None), "past frame 3 it ends");
        let path = Look { mode: Mode::Path, ..looping };
        let mut ring = Confirmation::new(184, &path, ([1.0; 3], On::Ground), frames);
        assert!(ring.step(&path, frames, 10.0, Some([5.0, 6.0, 1.0])));
        assert_eq!(ring.position, [1.0; 3], "a path's ring stays where it was made");
        assert_eq!(Mode::Path.picture(), Picture::Path);
        assert_eq!(
            (Mode::Click.picture(), Mode::Attack.picture()),
            (Picture::Click, Picture::Unit)
        );
    }
}

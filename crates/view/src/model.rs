//! Models through the software rasterizer (`notes/rendering.md` 8.1): one frame of a `.cem`
//! model, each material's triangles at a level of detail drawn with that material's texture,
//! lit per vertex by the rasterizer as Direct3D lit the original's units (`notes/rendering.md`
//! 6): the global ambient plus one directional sun on the vertex normal, times the material's
//! colour (white, or the owner's for "player color" materials). The colours and levels are
//! the original's by day (`Sun::UNITS`), and its direction the world's (`crate::day::sun_travel`).
//!
//! The root model only so far: child models (the hierarchy), frame interpolation and the level
//! of detail chosen from the projected size come next.

use model::Model;
use render::command::List;
use render::math::Matrix;
use render::raster::{Blend, Cull, Depth, Fog, Lighting, State, Texture, Transform, Vertex};

/// Vertices and indices one material's draw can hold.
pub const MODEL_VERTICES_MAX: usize = 1 << 15;
pub const MODEL_INDICES_MAX: usize = 3 << 15;

/// The scene's ambient colour (`008d2b98`, set by the static initializer at 005003ad: 0.663,
/// 0.784, 1.0), a sky blue that every lighting preset scales.
pub const AMBIENT_COLOUR: [f32; 3] = [0.663, 0.784, 1.0];
/// The ambient intensity by day for the units (`009125a0`, interpolated from the table at
/// `008d2ac4`, 0.6 for keys 1 to 8) and for the terrain (`009125a8`, the table at `008d2b08`,
/// 0.5 for keys 0 to 8), both at time of day 0.35 (`FUN_00509219`).
pub const UNIT_AMBIENT: f32 = 0.6;
pub const TERRAIN_AMBIENT: f32 = 0.5;
/// The sun's colour and intensity by day (`00912570` from the table at `008d2ba8`, white for
/// keys 1 to 7; `009125a4` from `008d2b4c`, 1 for keys 0 to 8).
pub const SUN_COLOUR: [f32; 3] = [1.0, 1.0, 1.0];
/// The three directions the unit lighting's off ambient takes the sun's light along
/// (`008d2aa0`, `008d2aac`, `008d2ab8`, set by the static initializer at 00500379, file
/// offset `0xffc90` of `Empire Earth.exe`, from `DAT_00827b3c` = -1.0), normalised.
const SKY_DIRECTIONS: [[f32; 3]; 3] = [
    [0.0, 0.0, -1.0],
    [0.577_350_26, 0.577_350_26, -0.577_350_26],
    [-0.577_350_26, -0.577_350_26, -0.577_350_26],
];
/// A third (`0082c354`): the share of the sun each of them adds.
const SKY_SHARE: f32 = 0.333_333;

/// The direction toward the sun at the start's time of day, 0.35 (`crate::day::sun_travel`,
/// which a test holds it to).
pub const SUN_TOWARD: [f32; 3] = [-0.079_38, -0.751_88, 0.654_51];
const _: () = assert!(UNIT_AMBIENT > 0.0 && TERRAIN_AMBIENT > 0.0 && SUN_COLOUR[0] == 1.0);

/// The sun the models are lit by: a direction toward the light, the ambient and direct
/// colours; and the world fog they are seen through, if any (`notes/rendering.md` 10.4: the
/// units' pass turns it on before drawing).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    pub toward: [f32; 3],
    pub ambient: [f32; 3],
    pub direct: [f32; 3],
    pub fog: Option<Fog>,
}

impl Sun {
    /// The units' light by day (`SetLightingPresetUnits_00504ba4` with the sun option on): the
    /// ambient colour at 0.6 and the white sun at 1.
    pub const UNITS: Sun = Sun {
        toward: SUN_TOWARD,
        ambient: [
            AMBIENT_COLOUR[0] * UNIT_AMBIENT,
            AMBIENT_COLOUR[1] * UNIT_AMBIENT,
            AMBIENT_COLOUR[2] * UNIT_AMBIENT,
        ],
        direct: SUN_COLOUR,
        fog: None,
    };
    /// The terrain's light by day (`FUN_005049d6`, lit on the CPU by the plug-in's `Light`):
    /// the ambient colour at 0.5 and the white sun at 1.
    pub const TERRAIN: Sun = Sun {
        toward: SUN_TOWARD,
        ambient: [
            AMBIENT_COLOUR[0] * TERRAIN_AMBIENT,
            AMBIENT_COLOUR[1] * TERRAIN_AMBIENT,
            AMBIENT_COLOUR[2] * TERRAIN_AMBIENT,
        ],
        direct: SUN_COLOUR,
        fog: None,
    };

    /// The units' light at time of day `time` (`SetLightingPresetUnits_00504ba4` with the sun
    /// option on, the intensities from `crate::day`): the ambient colour times the units'
    /// ambient intensity, the sun's colour times its intensity; [`Sun::UNITS`] at the start.
    pub fn units_at(time: f32) -> Sun {
        let light = crate::day::daylight(time);
        let sun = Sun {
            toward: crate::day::sun_travel(time).map(|c| -c),
            ambient: AMBIENT_COLOUR.map(|c| c * light.unit_ambient),
            direct: light.sun_colour.map(|c| c * light.sun_intensity),
            ..Sun::UNITS
        };
        assert!(sun.ambient.iter().chain(&sun.direct).all(|c| *c >= 0.0), "light adds");
        assert!(sun.toward.iter().any(|c| *c != 0.0), "a direction");
        sun
    }

    /// The terrain's light at time of day `time` (`FUN_005049d6`): as the units', with the
    /// terrain's ambient intensity, at the time's step (`crate::day::terrain_time`);
    /// [`Sun::TERRAIN`] at the start.
    pub fn terrain_at(time: f32) -> Sun {
        let time = crate::day::terrain_time(time);
        let light = crate::day::daylight(time);
        let sun = Sun {
            toward: crate::day::sun_travel(time).map(|c| -c),
            ambient: AMBIENT_COLOUR.map(|c| c * light.terrain_ambient),
            direct: light.sun_colour.map(|c| c * light.sun_intensity),
            ..Sun::TERRAIN
        };
        assert!(sun.ambient.iter().chain(&sun.direct).all(|c| *c >= 0.0), "light adds");
        assert!(sun.toward.iter().any(|c| *c != 0.0), "a direction");
        sun
    }

    /// The units' light with the unit lighting option off (`Unit Lighting`, `DAT_00919462`;
    /// `SetLightingPresetUnits_00504ba4`): no sun, and the ambient at `0091257c` in place of the
    /// units' own, which `PrepareRenderFrame_0050130d` makes as the units' ambient plus, for each
    /// of three fixed directions the sun's light travels toward (`008d2aa0`, `008d2aac`,
    /// `008d2ab8`, normalised by the static initializer: (0, 0, -1), (1, 1, -1) and (-1, -1, -1)),
    /// the sun's colour times its intensity times a third (`0082c354`) times the cosine, where
    /// positive, all clamped to 1: at the start about (0.90, 0.97, 1), the units lit nearly
    /// evenly.
    pub fn unlit_at(time: f32) -> Sun {
        let light = crate::day::daylight(time);
        let travel = crate::day::sun_travel(time);
        let mut ambient = AMBIENT_COLOUR.map(|c| c * light.unit_ambient);
        for direction in SKY_DIRECTIONS {
            let cosine: f32 = (0..3).map(|i| direction[i] * travel[i]).sum();
            if cosine > 0.0 {
                for (channel, value) in ambient.iter_mut().zip(light.sun_colour) {
                    *channel += value * light.sun_intensity * cosine * SKY_SHARE;
                }
            }
        }
        let ambient = ambient.map(|c| c.clamp(0.0, 1.0));
        let sun = Sun { ambient, direct: [0.0; 3], ..Sun::UNITS };
        assert!(sun.ambient.iter().all(|c| (0.0..=1.0).contains(c)), "a colour");
        assert!(sun.direct == [0.0; 3], "no sun");
        sun
    }

    /// This light over the trees (`DrawBuildingsAndObjects_0050b235` after
    /// `SetLightingPresetBuildings_00504a81`): the same colours, the sun's direction with its
    /// vertical part ten times over (`0082c2fc`) and normalised, so it shines on them from
    /// nearly overhead. The preset's own ambient, 0.6 of the units' (`0082c2f8`), never shows:
    /// `RestoreObjectLighting_00504c8b` puts the units' back before each object is drawn.
    pub fn over_trees(&self) -> Sun {
        let [x, y, z] = self.toward;
        let z = z * TREE_SUN_STEEPNESS;
        let length = rts_engine::scalar::sqrt(x * x + y * y + z * z);
        assert!(length > 0.0 && length.is_finite(), "a direction");
        let toward = [x / length, y / length, z / length];
        assert!(toward.iter().all(|c| c.abs() <= 1.001), "normalised");
        Sun { toward, ..*self }
    }

    /// This light at half strength, ambient and sun (`SetObjectLightingHalf_00504d17`): what
    /// the original puts on a drawn object the player does not see now (the render record's
    /// `+0x145`, an object record's `+0x38`): another's building it remembers, and the trees
    /// and game of explored land out of sight.
    pub fn halved(&self) -> Sun {
        let half = |c: [f32; 3]| c.map(|c| c * 0.5);
        let light = Sun { ambient: half(self.ambient), direct: half(self.direct), ..*self };
        assert!(light.ambient.iter().chain(&light.direct).all(|c| *c >= 0.0), "light adds");
        assert_eq!(light.toward, self.toward, "the same sun");
        light
    }

    /// The light on a surface whose unit normal is `normal`: ambient plus the sun on it, each
    /// channel clamped to 1 (`GEColor::Normalize` clamps), as the terrain is lit (8.3).
    pub fn on(&self, normal: [f32; 3]) -> [f32; 3] {
        let facing = (0..3).map(|i| normal[i] * self.toward[i]).sum::<f32>().max(0.0);
        let light: [f32; 3] =
            core::array::from_fn(|i| (self.ambient[i] + self.direct[i] * facing).clamp(0.0, 1.0));
        assert!(facing >= 0.0, "the sun adds, never takes away");
        assert!(light.iter().zip(self.ambient).all(|(l, a)| *l >= a.min(1.0) - 1.0e-6));
        assert!(
            facing > 0.0 || light == self.ambient.map(|a| a.clamp(0.0, 1.0)),
            "shade is ambient"
        );
        light
    }

    /// The rasterizer's lighting for a draw seen through `view` (world to camera space), with
    /// a material of colour `material`: the ambient colour, and the sun as a directional
    /// light travelling away from `toward`, carried into camera space as Direct3D carries
    /// lights.
    pub fn lighting(&self, view: &Matrix, material: [f32; 3]) -> Lighting {
        assert!(material.iter().all(|c| (0.0..=1.0).contains(c)), "colours are fractions");
        assert!(self.ambient.iter().chain(&self.direct).all(|c| *c >= 0.0), "light adds");
        let direction = view.rotate([-self.toward[0], -self.toward[1], -self.toward[2]]);
        assert!(direction.iter().all(|v| v.is_finite()), "a finite view turns finitely");
        assert!(direction.iter().any(|v| *v != 0.0), "a sun with a direction");
        Lighting {
            ambient: self.ambient,
            sun: Some((direction, self.direct)),
            material: [material[0], material[1], material[2], 1.0],
            vertex_colour: false,
        }
    }
}

/// The 3 × 3 rotation, row by row, of a turn by `yaw` about the vertical, as
/// `GETransformation::SetOrientationYPR(yaw, 0, 0)` makes it: x' = x·cos − y·sin,
/// y' = x·sin + y·cos (`notes/rendering.md` 8.1.1, "Facing").
pub fn yaw_rotation(yaw: f32) -> [f32; 9] {
    assert!(yaw.is_finite(), "a turn by a number");
    let (sine, cosine) = (rts_engine::scalar::sin(yaw), rts_engine::scalar::cos(yaw));
    let rotation = [cosine, -sine, 0.0, sine, cosine, 0.0, 0.0, 0.0, 1.0];
    assert!(rotation[8] == 1.0, "about the vertical only");
    // The original's cosine table has steps of π/16384, and the sine and the cosine of an angle
    // half way between two entries can round apart: up to 0.0002 off a unit circle.
    assert!((cosine * cosine + sine * sine - 1.0).abs() < 1.0e-3, "a rotation, not a scale");
    rotation
}

/// Which frame of a model is drawn: a frame, or a point between it and the next
/// (`GEModel::SetGraphicsCurrentFrame`, `SetGraphicsNextFrame`, `SetFractionalFramePosition`:
/// each vertex at the current frame's plus the fraction of the way to the next's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub frame: u32,
    pub next: u32,
    pub fraction: f32,
}

impl Pose {
    /// Frame `frame` itself.
    pub const fn still(frame: u32) -> Pose {
        Pose { frame, next: frame, fraction: 0.0 }
    }

    /// The same pose on a node of `frames` frames, each frame wrapped to those it has.
    pub fn wrapped(self, frames: u32) -> Pose {
        assert!(frames > 0, "a node with frames");
        let made = Pose { frame: self.frame % frames, next: self.next % frames, ..self };
        assert!(made.frame < frames && made.next < frames, "frames the node has");
        made
    }

    /// Whether it stands between two frames rather than on one.
    pub fn blends(self) -> bool {
        self.fraction > 0.0 && self.next != self.frame
    }
}

/// The sway of a plain object whose model has two frames or more (`FUN_00501dff`,
/// `FUN_00502224`): the fraction from frame 1 back toward frame 0,
/// `(cos(π/2 − a · π/180) + 1) / 2` clamped to [0, 1], for `a = (counter + 8 · id) mod 360 −
/// 180` (unsigned remainder), `counter` the frame clock `DAT_009128e8` (2 more whenever over
/// 33 ms have passed, `BuildObjectRenderQueues_00503b83`) and `id` the object's unit id, so
/// that a wood does not sway in step. Unrounded, as the original draws it: the GPU path tweens
/// its whole frames by any fraction (`render::command::Tween`).
pub fn sway(counter: u32, id: u32) -> Pose {
    #[allow(clippy::cast_possible_wrap, reason = "a remainder below 360")]
    let degrees = (counter.wrapping_add(id.wrapping_mul(8)) % 360) as i32 - 180;
    #[allow(clippy::cast_precision_loss, reason = "under 360")]
    let angle = core::f32::consts::FRAC_PI_2 - degrees as f32 * 0.017_453_292;
    let fraction = ((rts_engine::scalar::cos(angle) + 1.0) * 0.5).clamp(0.0, 1.0);
    assert!((0.0..=1.0).contains(&fraction), "a fraction");
    assert!((-180..180).contains(&degrees), "a degree of a turn");
    Pose { frame: 1, next: 0, fraction }
}

/// Copies `model`'s pose into `vertices`: each vertex's position and normal (between two
/// frames, the current frame's moved the fraction of the way to the next's) and its texture
/// coordinate, white and opaque (the rasterizer lights them from the material).
fn place(model: &Model<'_>, pose: Pose, vertices: &mut [Vertex]) {
    let blends = pose.blends();
    let fraction = pose.fraction;
    for (at, slot) in vertices.iter_mut().enumerate() {
        let at = u32::try_from(at).expect("bounded");
        let source = model.vertex(pose.frame, at);
        let (position, normal) = if blends {
            let next = model.vertex(pose.next, at);
            let mix = |a: [f32; 3], b: [f32; 3]| {
                core::array::from_fn(|k| a[k] + (b[k] - a[k]) * fraction)
            };
            (mix(source.position, next.position), mix(source.normal, next.normal))
        } else {
            (source.position, source.normal)
        };
        *slot = Vertex { position, normal, colour: 0xffff_ffff, uv: source.texture };
    }
    assert!(vertices.iter().all(|v| v.colour == 0xffff_ffff), "white, the material colours");
    assert!(vertices.len() <= MODEL_VERTICES_MAX);
}

/// Records `pose` of `model` at level of detail `lod`, placed by `world`, through
/// `camera` (the view and projection, the world matrix composed in here). `textures[m]` is
/// material `m`'s texture, or `None` to draw it white. The frame's vertices go into the list
/// once, shared by every material's draw; `indices` is scratch of at least
/// [`MODEL_INDICES_MAX`]. Below an `opacity` of 1 it draws translucent ([`translucent`]).
/// Returns the triangles recorded.
#[allow(clippy::too_many_arguments, reason = "a draw's inputs")]
pub fn draw_model<'t>(
    model: &Model<'_>,
    (pose, lod): (Pose, u32),
    world: &Matrix,
    camera: &Transform,
    (textures, player, opacity): (&[Option<Texture<'t>>], [f32; 3], f32),
    sun: &Sun,
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    let plain: Dress<'_> = (&|state| state, &|_| {});
    draw_model_dressed(
        model,
        (pose, lod),
        world,
        camera,
        (textures, player, opacity),
        (sun, plain),
        list,
        indices,
    )
}

/// How an effect's model is drawn otherwise than a unit's: its state changed after the unit's is
/// made (`view::model_effects`: another blend, depth or light), and its posed vertices changed
/// before they are drawn (a beam's texture coordinates run along its length).
pub type Dress<'d> = (&'d dyn Fn(State) -> State, &'d dyn Fn(&mut [Vertex]));

/// [`draw_model`], with each material's state passed through `dress.0` and the posed vertices
/// through `dress.1`.
#[allow(clippy::too_many_arguments, reason = "a draw's inputs")]
pub fn draw_model_dressed<'t>(
    model: &Model<'_>,
    (pose, lod): (Pose, u32),
    world: &Matrix,
    camera: &Transform,
    (textures, player, opacity): (&[Option<Texture<'t>>], [f32; 3], f32),
    (sun, (dress, remap)): (&Sun, Dress<'_>),
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    assert!(pose.frame < model.frames && lod < model.lods(), "a frame and a level the model has");
    assert!(pose.next < model.frames, "a next frame the model has");
    assert!(indices.len() >= MODEL_INDICES_MAX, "room for a material's triangles");
    let count = (model.vertices as usize).min(MODEL_VERTICES_MAX);
    let triangles: usize = model.triangles(lod).count();
    let index_total = u32::try_from(triangles * 3).unwrap_or(u32::MAX);
    let vertex_count = u32::try_from(count).expect("under MODEL_VERTICES_MAX");
    let Some(span) = list.reserve(vertex_count, (index_total, model.materials)) else {
        return 0;
    };
    place(model, pose, list.vertices_mut(span));
    remap(list.vertices_mut(span));
    let transform = Transform {
        world_view: camera.world_view.then_after(world),
        projection: camera.projection,
    };
    assert!(
        transform.world_view.0.iter().all(|v| v.is_finite())
            || world.0.iter().any(|v| !v.is_finite())
    );
    let mut drawn = 0usize;
    for material in 0..model.materials {
        let (first, length) = model.material_triangles(material, lod);
        // A material named "player color" takes its owner's colour, which the texture then
        // modulates (8.1.1).
        let tinted = model.material(material).name == b"player color";
        assert!(!tinted || player.iter().all(|c| (0.0..=1.0).contains(c)), "colours are fractions");
        let used = material_indices(model, (material, lod), (first, length), count, indices);
        if used == 0 {
            continue;
        }
        drawn += used;
        assert!(used % 3 == 0 && used <= length as usize * 3, "whole triangles of this material");
        let texture = textures.get(material as usize).copied().flatten();
        // Models sample the nearest mip level (`notes/rendering.md`: models' mip filter).
        let state = material_state(model, material, (&camera.world_view, player), sun);
        assert_eq!(
            state.lighting.is_some_and(|l| l.material[..3] != [1.0; 3]),
            tinted && player != [1.0; 3]
        );
        let state = dress(translucent(state, opacity));
        let recorded =
            list.draw_reserved(&state, &transform, span, &indices[..used], texture.as_ref());
        assert!(recorded, "the reservation holds every material's triangles");
    }
    assert!(drawn <= triangles * 3, "each triangle drawn at most once");
    u32::try_from(drawn / 3).expect("a model's triangles")
}

/// Writes material `material`'s triangles at level `lod` (`first` and `length` in the level's
/// list) into `indices` as vertex indices of the whole model: each corner counted from the
/// material's first vertex (`GEMaterial + 0x34`), as the engine's indexed draw takes it as the
/// base vertex. Corners past the material's vertices or past `count` drawn vertices, and
/// triangles that do not fit, are skipped. Returns the indices written.
fn material_indices(
    model: &Model<'_>,
    (material, lod): (u32, u32),
    (first, length): (u32, u32),
    count: usize,
    indices: &mut [u16],
) -> usize {
    let (base, span) = model.material_vertices(material);
    let mut used = 0usize;
    for triangle in model.triangles(lod).skip(first as usize).take(length as usize) {
        let outside = |v: &u32| *v >= span || (base + *v) as usize >= count;
        if used + 3 > indices.len() || triangle.iter().any(outside) {
            continue;
        }
        for (k, corner) in triangle.iter().enumerate() {
            indices[used + k] = u16::try_from(base + *corner).expect("under MODEL_VERTICES_MAX");
        }
        used += 3;
    }
    assert!(used % 3 == 0 && used <= length as usize * 3, "whole triangles of this material");
    assert!(indices[..used].iter().all(|i| usize::from(*i) < count), "inside the vertices");
    assert!(indices[..used].iter().all(|i| u32::from(*i) >= base), "from the material's first");
    assert!(span > 0 || used == 0, "no vertices, no triangles");
    used
}

/// How a hierarchy's materials are dressed: a texture lookup by node and material (the game
/// gives a unit's materials its graphic's texture, not the names in the model; 8.1.1), the
/// owner's colour for "player color" materials, and the unit's opacity ([`translucent`]).
pub type Skin<'f, 't> = (&'f dyn Fn(&Model<'_>, u32) -> Option<Texture<'t>>, [f32; 3], f32);

/// Materials one model's textures are looked up for at most.
pub const MATERIALS_MAX: usize = 64;

/// Models a hierarchy draws at most, and how deep it nests.
pub const TREE_NODES_MAX: usize = 64;
pub const TREE_DEPTH_MAX: u32 = 8;

/// Draws `model` and its children (8.1, "then sub-models"): each child placed in its parent by
/// its own transformation at the pose's frame, walked with an explicit stack rather than recursion.
/// `pose` on each node (its frames wrapped to the frames the node has) and `lod` on the root,
/// the level of detail [`level_of_detail`] chose (a child draws level 0, as the engine's
/// `DrawModelHierarchy` 100042d3 does; an orthographic camera always chooses 0). Each node's
/// materials get their textures from `texture`, by node and material. `indices` is scratch of
/// at least [`MODEL_INDICES_MAX`]. Returns the triangles recorded.
pub fn draw_model_tree<'t>(
    model: &Model<'_>,
    (world, pose, lod): (&Matrix, Pose, u32),
    camera: &Transform,
    skin: Skin<'_, 't>,
    sun: &Sun,
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    let plain: Dress<'_> = (&|state| state, &|_| {});
    draw_model_tree_at(model, (world, pose, lod), camera, skin, (sun, plain), list, indices)
}

/// [`draw_model_tree`], each node drawn as [`draw_model_dressed`] draws it, at level 0.
pub fn draw_model_tree_dressed<'t>(
    model: &Model<'_>,
    (world, pose): (&Matrix, Pose),
    camera: &Transform,
    skin: Skin<'_, 't>,
    dressing: (&Sun, Dress<'_>),
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    draw_model_tree_at(model, (world, pose, 0), camera, skin, dressing, list, indices)
}

/// The tree as [`draw_model_tree`] and [`draw_model_tree_dressed`] draw it, the root at `lod`,
/// each material's state passed through `dress`.
#[allow(clippy::too_many_arguments, reason = "a draw's inputs")]
pub fn draw_model_tree_at<'t>(
    model: &Model<'_>,
    (world, pose, lod): (&Matrix, Pose, u32),
    camera: &Transform,
    (texture, player, opacity): Skin<'_, 't>,
    (sun, dress): (&Sun, Dress<'_>),
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    let still = |_: &Model<'_>| None;
    let skin = (texture, player, opacity);
    draw_model_tree_spun(
        model,
        (world, pose, lod),
        camera,
        skin,
        (sun, dress),
        &still,
        list,
        indices,
    )
}

/// A child node's own movement (`crate::parts`, `crate::orbitals`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Own {
    /// `SetOrientationYPR(angle, 0, 0)`: about its vertical.
    Yaw(f32),
    /// `SetOrientationYPR(0, angle, 0)`: about its x axis.
    Pitch(f32),
    /// Moved by this much of its frame's translation, in its parent's space.
    Slide(f32),
}

impl Own {
    /// Where a node moved so stands in its parent, `frame` its frame's transformation: a turn is
    /// the node's own transformation (`GEModel + 8`), which `PrepareTransforms` (100317f1)
    /// applies before the frame's; a slide the one it is placed by (`GEModel + 0x48`), applied
    /// after.
    fn place(self, frame: &Matrix) -> Matrix {
        let r = match self {
            Own::Yaw(angle) => yaw_rotation(angle),
            Own::Pitch(angle) => game::flight::orientation(0.0, angle, 0.0),
            Own::Slide(share) => {
                let [x, y, z] = [frame.0[3], frame.0[7], frame.0[11]].map(|t| t * share);
                return Matrix::translation(x, y, z).then_after(frame);
            }
        };
        let turn = Matrix([
            r[0], r[1], r[2], 0.0, r[3], r[4], r[5], 0.0, r[6], r[7], r[8], 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        let placed = frame.then_after(&turn);
        assert!(placed.0[3] == frame.0[3] || !frame.0[3].is_finite(), "about its own origin");
        placed
    }
}

/// How a child node moves on its own, or `None`.
pub type Spin<'s> = &'s dyn Fn(&Model<'_>) -> Option<Own>;

/// [`draw_model_tree_at`], each child that `spin` moves placed with that movement
/// ([`walk_tree_spun`]).
#[allow(clippy::too_many_arguments, reason = "a draw's inputs")]
pub fn draw_model_tree_spun<'t>(
    model: &Model<'_>,
    (world, pose, lod): (&Matrix, Pose, u32),
    camera: &Transform,
    (texture, player, opacity): Skin<'_, 't>,
    (sun, dress): (&Sun, Dress<'_>),
    spin: Spin<'_>,
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    assert!(indices.len() >= MODEL_INDICES_MAX, "room for a material's triangles");
    assert!(world.0.iter().all(|v| v.is_finite()), "placed by a finite matrix");
    let mut written = 0u32;
    let mut root = true;
    walk_tree_spun(model, (world, pose.frame), spin, &mut |node, placed| {
        let mut own: [Option<Texture<'t>>; MATERIALS_MAX] = [None; MATERIALS_MAX];
        let count = (node.materials as usize).min(MATERIALS_MAX);
        assert!(count <= own.len(), "the lookup table holds every material looked up");
        for (which, slot) in own.iter_mut().enumerate().take(count) {
            *slot = texture(node, u32::try_from(which).expect("small"));
        }
        let level = node_level(&mut root, lod).min(node.lods() - 1);
        written += draw_model_dressed(
            node,
            (pose.wrapped(node.frames), level),
            placed,
            camera,
            (&own[..count], player, opacity),
            (sun, dress),
            list,
            &mut *indices,
        );
    });
    written
}

/// The level a walk's next node draws at: `lod` for the first (the root), 0 for the rest
/// (`DrawModelHierarchy` chooses a level only with the transformation stack empty).
pub fn node_level(first: &mut bool, lod: u32) -> u32 {
    let level = if *first { lod } else { 0 };
    *first = false;
    assert!(!*first, "only the first node is the root");
    level
}

/// The viewport height the engine's level-of-detail choice measures a model's size against
/// (`10010600` in `DX7HRDisplay.dll`, `DrawModelHierarchy` 100042d3, `notes/rendering.md` 8.1).
pub const LOD_VIEW_HEIGHT: f32 = 800.0;

/// The level-of-detail scale the unit draw passes (`FUN_0050b4ac`, `FUN_0050c1a2`) at model
/// detail `detail` (`DAT_00919418`, 0 low to 2 high): the graphic's own `scale` (`+0x2fc`,
/// `dbgraphics` 0x2b4) at 0, half of it at 1 (`_DAT_00824ad0`), and 1.0 at 2.
pub fn lod_scale(detail: u8, scale: f32) -> f32 {
    assert!(detail <= 2, "a detail a radio button sets");
    let chosen = match detail {
        0 => scale,
        1 => scale * 0.5,
        _ => 1.0,
    };
    assert!(detail != 2 || chosen == 1.0, "the highest detail scales by one");
    chosen
}

/// The level of detail a root model of `lods` levels draws at (`DrawModelHierarchy`): with the
/// model's size on screen `pixels` (`GERasterizer::GetPixelSize`), the viewport's `height` and
/// the caller's `scale` ([`lod_scale`]), `f = min(1, (800 / height) × pixels / scale)` and the
/// level is `round((1 − f) × lods)` clamped to the last. A size that is not a number draws level
/// 0.
pub fn level_of_detail(lods: u32, (pixels, height): (f32, f32), scale: f32) -> u32 {
    assert!(lods >= 1, "a model has a level");
    assert!(height > 0.0, "a viewport with rows");
    let share = (LOD_VIEW_HEIGHT / height) * pixels / scale;
    let share = if share.is_nan() { 1.0 } else { share.min(1.0) };
    #[allow(clippy::cast_precision_loss, reason = "a few levels")]
    let wanted = (1.0 - share) * lods as f32 + 0.5;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to lods")]
    let level = (wanted.max(0.0) as u32).min(lods - 1);
    assert!(level < lods, "a level the model has");
    level
}

/// Walks `model` and its children as [`draw_model_tree`] draws them at `frame`: each child placed
/// in its parent by its own transformation at that frame (`PrepareTransforms` 100317f1 takes the
/// current frame's, `GEModel + 0x134`, which `SetGraphicsCurrentFrame` 10031dab sets down the
/// hierarchy; a cannon's wheels run back with its recoil so), never between two, with an explicit
/// stack. Calls `visit` with each node that has frames and levels of detail, and where it is
/// placed. Returns the nodes walked.
pub fn walk_tree(
    model: &Model<'_>,
    at: (&Matrix, u32),
    visit: &mut dyn FnMut(&Model<'_>, &Matrix),
) -> usize {
    walk_tree_spun(model, at, &|_| None, visit)
}

/// [`walk_tree`], a child that `spin` moves placed as [`Own`] says. The root never moves.
pub fn walk_tree_spun(
    model: &Model<'_>,
    (world, frame): (&Matrix, u32),
    spin: Spin<'_>,
    visit: &mut dyn FnMut(&Model<'_>, &Matrix),
) -> usize {
    let mut stack: [Option<(Model<'_>, Matrix, u32)>; TREE_NODES_MAX] = [None; TREE_NODES_MAX];
    stack[0] = Some((*model, *world, 0));
    let (mut top, mut visited) = (1usize, 0usize);
    while top > 0 && visited < TREE_NODES_MAX {
        top -= 1;
        let (node, placed, depth) = stack[top].take().expect("pushed below");
        visited += 1;
        assert!(depth < TREE_DEPTH_MAX, "pushed only within the depth");
        assert!(stack[top].is_none(), "each slot taken once");
        if node.frames > 0 && node.lods() > 0 {
            visit(&node, &placed);
        }
        for child in node.children() {
            if depth + 1 >= TREE_DEPTH_MAX || top == TREE_NODES_MAX || child.frames == 0 {
                continue;
            }
            let mut local = Matrix(child.frame_transform(frame % child.frames));
            if let Some(own) = spin(&child) {
                local = own.place(&local);
            }
            assert!(
                local.0.iter().all(|v| v.is_finite()),
                "children are placed by finite matrices"
            );
            stack[top] = Some((child, placed.then_after(&local), depth + 1));
            top += 1;
        }
    }
    assert!(visited <= TREE_NODES_MAX && top <= TREE_NODES_MAX);
    assert!(visited >= 1, "the root at least");
    visited
}

/// The state material `material` of `node` draws with, as [`draw_model`] draws it: lit by the
/// sun seen through `view` in white, or in `player`'s colour for a "player color" material;
/// the nearest mip level; the sun's fog.
pub fn material_state(
    node: &Model<'_>,
    material: u32,
    (view, player): (&Matrix, [f32; 3]),
    sun: &Sun,
) -> State {
    assert!(material < node.materials, "a material the model has");
    let tinted = node.material(material).name == b"player color";
    assert!(!tinted || player.iter().all(|c| (0.0..=1.0).contains(c)), "colours are fractions");
    let lighting = sun.lighting(view, if tinted { player } else { [1.0; 3] });
    State { cull: Cull::None, mip: true, lighting: Some(lighting), fog: sun.fog, ..State::USUAL }
}

/// `state` with its textures' levels chosen by `bias`: the one its graphic loads its textures
/// with (`dbgraphics` `texture_mipmap_bias`, graphic `+0x2f8`; `LoadTextureWithStageModes_004d2ed8`
/// hands it to `GETexture::SetStageMipMapBias`): −1 for most, −0.5 for many ships.
pub fn sharpened(state: State, bias: f32) -> State {
    State { mip_bias: bias, ..state }
}

/// How much steeper the sun stands over the trees (`0082c2fc`).
const TREE_SUN_STEEPNESS: f32 = 10.0;

/// The alpha reference of a model fading below its graphic's own (`_DAT_0082c414`).
const FADING_REFERENCE: f32 = 0.03;

/// `state` as the units' pass draws every model, whole or fading (`DrawObjectModel_0050ae59`,
/// `DrawRenderRecord_0050b4ac`): blended by its alpha over what is behind it (source alpha, one
/// less source alpha), and only where that alpha is above the graphic's reference (graphic
/// `+0x300`, `alpha_test_reference_percent` over 100: half for most, 0.9 for the trees), or
/// above 0.03 once the model's own opacity is under the reference. The reference is a byte,
/// truncated (`SetAlphaTestingRefValue`).
pub fn tested(state: State, reference: f32, opacity: f32) -> State {
    assert!((0.0..=1.0).contains(&reference), "a share");
    assert!(opacity >= 0.0, "an opacity");
    let share = if opacity < reference { FADING_REFERENCE } else { reference };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
    let above = (share * 255.0) as u8;
    State { blend: Blend::Alpha, alpha_above: Some(above), ..state }
}

/// How opaque a rotting body is drawn (action 6002 in `ComputeObjectDrawOpacity_005044d7`):
/// what is left of its rot timer `left` (`u+0x2a8`) over its class's rot time `whole`
/// (`class+0x548`), both in milliseconds; nothing for a class without one.
pub fn rotting_opacity(left: i32, whole: i32) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "milliseconds of a few seconds")]
    let share = if whole > 0 { left as f32 / whole as f32 } else { 0.0 };
    let opacity = share.clamp(0.0, 1.0);
    assert!(whole > 0 || opacity == 0.0, "no time, no body");
    assert!((0.0..=1.0).contains(&opacity), "an opacity");
    opacity
}

/// The depth over which a building fades before the camera's near plane (`0082c30c`).
const NEAR_FADE: f32 = 0.5;

/// How opaque a building is drawn by its nearness (`ComputeObjectDrawOpacity_005044d7`, for a
/// class whose slot 21 is true, through the perspective camera and outside a cinematic): whole
/// while the sphere around its model (its centre at camera depth `depth`, its `radius`) stands
/// half a tile or more beyond the near plane at `front`, then in proportion, to nothing where
/// the sphere touches the plane.
pub fn near_opacity(depth: f32, radius: f32, front: f32) -> f32 {
    assert!(radius >= 0.0 && front > 0.0, "a sphere and a plane");
    let opacity = ((depth - radius - front) / NEAR_FADE).clamp(0.0, 1.0);
    assert!(opacity == 0.0 || depth > front, "beyond the plane");
    opacity
}

/// The opacity at which a unit's model is drawn translucent with its depth tested but not
/// written (`_DAT_0082c418`): at 0.6 and below, behind what it covers.
pub const DEPTH_WRITE_OPACITY: f32 = 0.6;
/// A cloaked unit's span of fade (`_DAT_009128c0`, 1 − 0.6 as the static initializer at
/// 004fff7a stores it), and the most an enemy sees of it (`DAT_0082c314`).
const CLOAK_SPAN: f32 = 1.0 - DEPTH_WRITE_OPACITY;
pub const ENEMY_CLOAKED_OPACITY: f32 = 0.6;

/// The opacity a cloaked unit is drawn at (`ComputeObjectDrawOpacity_005044d7`), from its own
/// (`u+0x218`, `game::cloak`): as it is for its owner, an ally or a defeated viewer; for
/// anyone else its fade from 0.6 to 1 is drawn as 0 to 0.6, `(o − 0.6) / 0.4 × 0.6` clamped to
/// that range, so an enemy never sees it whole, and sees a hidden one not at all.
pub fn cloaked_opacity(opacity: f32, enemy: bool) -> f32 {
    assert!(opacity.is_finite(), "an opacity is a number");
    if !enemy {
        return opacity;
    }
    let seen = (opacity - ENEMY_CLOAKED_OPACITY) / CLOAK_SPAN * ENEMY_CLOAKED_OPACITY;
    let drawn = seen.clamp(0.0, ENEMY_CLOAKED_OPACITY);
    assert!(drawn <= ENEMY_CLOAKED_OPACITY, "never whole to an enemy");
    drawn
}

/// A unit's material state at `opacity` (`DrawUnits_0050b9a4`, `FUN_0050b4ac`): at 1 as it is;
/// below, blended (4, 5) with the material's alpha the opacity (`GEModel::SetOpacity`), and
/// at [`DEPTH_WRITE_OPACITY`] or below tested without writing depth. The original also lowers
/// the alpha reference to 0.03 (`_DAT_0082c414`) when the opacity is under the graphic's own
/// reference (`+0x300`); the port draws units with the reference 0 throughout.
pub fn translucent(state: State, opacity: f32) -> State {
    if opacity >= 1.0 {
        return state;
    }
    let depth = if opacity <= DEPTH_WRITE_OPACITY { Depth::Test } else { state.depth };
    let lighting = state.lighting.map(|l| {
        let [r, g, b, _] = l.material;
        Lighting { material: [r, g, b, opacity.max(0.0)], ..l }
    });
    let made = State { blend: Blend::Alpha, depth, lighting, ..state };
    assert!(made.blend == Blend::Alpha, "translucent units blend");
    assert!(opacity > DEPTH_WRITE_OPACITY || made.depth != Depth::TestWrite, "no depth written");
    made
}

/// The span of a unit's tint fog (`_DAT_0082c410`): its range is this wide.
pub const TINT_SPAN: f32 = 500.0;
/// How strongly a tinted unit takes its colour (`_DAT_008257cc`, which
/// `FillRenderRecord_00502622` stores in every flagged record's `+0x10c`).
pub const TINT_STRENGTH: f32 = 0.6;
/// The gate placer's colour for the wall pieces a gate can replace (`009416e0`, set green by
/// the static initializer 00601f6f; `FUN_0060331e` gives it to each marked piece's `+0x1ac`).
pub const GATE_TINT: [f32; 3] = [0.0, 1.0, 0.0];

/// A unit's tint as fog (`DrawUnits_0050b9a4`, notes/rendering.md 7): a unit whose record is
/// flagged (`+0x146`, the unit's `+0x33d`) is drawn with fog switched on in its own colour
/// (`+0x4c`, the unit's `+0x1ac`) over a range [`TINT_SPAN`] wide that starts
/// `TINT_SPAN × TINT_STRENGTH` in front of the camera depth of its model's centre (`+0xc8` of
/// the animation's model, through the record's and the camera's transformations), so its
/// vertices near that depth are fogged by the strength, whatever the world's fog.
pub fn tint_fog(colour: [f32; 3], depth: f32) -> Fog {
    assert!(colour.iter().all(|c| (0.0..=1.0).contains(c)), "a colour in fractions");
    assert!(depth.is_finite(), "a camera depth");
    let start = depth - TINT_SPAN * TINT_STRENGTH;
    let end = TINT_SPAN + start;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
    let byte = |c: f32| (c * 255.0) as u32;
    let fog =
        Fog { colour: byte(colour[0]) << 16 | byte(colour[1]) << 8 | byte(colour[2]), start, end };
    assert!(fog.end > fog.start, "a range");
    fog
}

/// `state` with the unit's tint fog in place of the world's, when it has one.
pub fn tinted(state: State, tint: Option<Fog>) -> State {
    let Some(fog) = tint else { return state };
    let made = State { fog: Some(fog), ..state };
    assert!(made.fog.is_some_and(|f| f.end > f.start), "a tint's range");
    assert!(made.blend == state.blend, "only the fog changes");
    made
}

/// Builds `pose` of `model` at level of detail `lod` as a retained mesh: its
/// vertices as [`draw_model`] places them, and each material's triangles as it collects them,
/// a run of `runs` per material (`(first, count)`, empty for a material with none). Returns
/// the vertices and indices written. `vertices`, `indices` and `runs` hold at least
/// [`MODEL_VERTICES_MAX`], [`MODEL_INDICES_MAX`] and [`MATERIALS_MAX`].
pub fn model_mesh(
    model: &Model<'_>,
    (pose, lod): (Pose, u32),
    (vertices, indices, runs): (&mut [Vertex], &mut [u16], &mut [(u32, u32)]),
) -> (usize, usize) {
    assert!(pose.frame < model.frames && lod < model.lods(), "a frame and a level the model has");
    assert!(pose.next < model.frames, "a next frame the model has");
    assert!(vertices.len() >= MODEL_VERTICES_MAX && indices.len() >= MODEL_INDICES_MAX, "room");
    assert!(runs.len() >= MATERIALS_MAX, "a run a material");
    let count = (model.vertices as usize).min(MODEL_VERTICES_MAX);
    place(model, pose, &mut vertices[..count]);
    let mut used = 0usize;
    let materials = u32::try_from(MATERIALS_MAX).expect("a few materials");
    for material in 0..model.materials.min(materials) {
        let (first, length) = model.material_triangles(material, lod);
        let start = used;
        used +=
            material_indices(model, (material, lod), (first, length), count, &mut indices[used..]);
        let run =
            (u32::try_from(start).expect("bounded"), u32::try_from(used - start).expect("bounded"));
        runs[material as usize] = run;
    }
    assert!(used % 3 == 0, "whole triangles");
    assert!(indices[..used].iter().all(|i| usize::from(*i) < count), "inside the vertices");
    assert!(runs.iter().take(model.materials as usize).all(|r| (r.0 + r.1) as usize <= used));
    (count, used)
}

/// Where a model's health bar stands, in the model's own units before its scale
/// (`notes/rendering.md` 10.4, the walk `FindPlayerColorMaterials_004d2f81` makes as a graphic
/// loads): each node of the hierarchy placed by its own first frame's transformation in its
/// parent's; a node with a tag point named `status_bar...` puts the bar there, and any other
/// raises the bar's height (from 0) to the top of its first frame's bounding box, wherever that
/// box lies across. One model's walk from nothing ([`status_bar_walk`]).
pub fn status_bar_point(model: &Model<'_>) -> [f32; 3] {
    let mut point = [0.0f32; 3];
    let tagged = status_bar_walk(model, &mut point);
    assert!(tagged || point[2] >= 0.0 || point[2].is_nan(), "a box only raises the bar");
    assert!(tagged || (point[0] == 0.0 && point[1] == 0.0), "untagged, over the origin");
    point
}

/// Carries a graphic's status-bar point (`graphic+0x170`) through one more model, as
/// `FindPlayerColorMaterials_004d2f81` does for each of the graphic's 14 animations in turn:
/// a node first, then its children first to last, each whole subtree before the next. In a
/// node every tag point whose name starts `status_bar` sets the whole point, so the node's last
/// such tag wins; a node with none raises only the point's height to its box's top. So across
/// nodes and models the last `status_bar` tag walked sets the point and later boxes only raise
/// it. Returns whether any tag set it. Walked with an explicit stack.
pub fn status_bar_walk(model: &Model<'_>, point: &mut [f32; 3]) -> bool {
    let before = *point;
    let mut stack: [Option<(Model<'_>, Matrix, u32)>; TREE_NODES_MAX] = [None; TREE_NODES_MAX];
    stack[0] = Some((*model, render::math::IDENTITY, 0));
    let (mut top, mut visited, mut tagged) = (1usize, 0usize, false);
    while top > 0 && visited < TREE_NODES_MAX {
        top -= 1;
        let (node, parent, depth) = stack[top].take().expect("pushed below");
        visited += 1;
        if node.frames == 0 {
            continue;
        }
        let placed = parent.then_after(&Matrix(node.frame_transform(0)));
        assert_eq!(placed.0[12..], [0.0, 0.0, 0.0, 1.0], "nodes are placed affinely");
        let mut own = false;
        for which in 0..node.tag_count() {
            if node.tag_name(which).starts_with(b"status_bar") {
                let at = placed.apply(node.tag_position(0, which));
                *point = [at[0], at[1], at[2]];
                own = true;
            }
        }
        if own {
            tagged = true;
        } else if let Some([_, highest]) = node.bounds(0) {
            point[2] = point[2].max(placed.apply([0.0, 0.0, highest[2]])[2]);
        }
        // Pushed last to first, so the first child comes off the stack first and its whole
        // subtree is walked before the second's, as the original's recursion does.
        if depth + 1 < TREE_DEPTH_MAX {
            let mut count = 0usize;
            for (above, child) in children_pushed(&node, TREE_NODES_MAX - top) {
                stack[top + above] = Some((child, placed, depth + 1));
                count += 1;
            }
            top += count;
        }
        assert!(depth < TREE_DEPTH_MAX, "pushed only within the depth");
    }
    assert!((1..=TREE_NODES_MAX).contains(&visited), "the root, and a bounded walk");
    assert!(tagged || point[..2] == before[..2], "untagged, the point only rises");
    let raised = point[2] >= before[2] || before[2].is_nan() || point[2].is_nan();
    assert!(tagged || raised, "a box never lowers the point");
    tagged
}

/// `node`'s children as a walk pushes them, last first, onto a stack with `room` slots left:
/// each with its slot above the top (the last child's 0), the first ones left out when there
/// is no room for all, as a loop pushing from the last until the stack is full leaves them;
/// each child read once (`model::Model::children`).
pub(crate) fn children_pushed<'m>(
    node: &Model<'m>,
    room: usize,
) -> impl Iterator<Item = (usize, Model<'m>)> {
    let count = node.children as usize;
    let left_out = count.saturating_sub(room);
    assert!(count - left_out <= room, "no more than there is room for");
    assert!(left_out <= count, "only children are left out");
    let pushed = node.children().enumerate().skip(left_out);
    pushed.map(move |(which, child)| (count - 1 - which, child))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::Sun;
    use std::vec::Vec;

    /// A version-2 node: one triangle, one frame placed by the identity, a box from 0 to `top`
    /// high, the tag points `tags`, and `children` children (whose bytes follow it).
    fn node(tags: &[(&[u8], [f32; 3])], children: u32, top: f32) -> Vec<u8> {
        let mut out = Vec::from(*b"SSMF");
        out.extend_from_slice(&[2, 0, 0, 0]);
        let words = |out: &mut Vec<u8>, values: &[u32]| {
            values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        };
        let floats = |out: &mut Vec<u8>, values: &[f32]| {
            values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        };
        let string = |out: &mut Vec<u8>, text: &[u8]| {
            out.extend_from_slice(&u32::try_from(text.len() + 1).unwrap().to_le_bytes());
            out.extend_from_slice(text);
            out.push(0);
        };
        let count = u32::try_from(tags.len()).unwrap();
        words(&mut out, &[1, 3, count, 1, 1, children, 1]);
        string(&mut out, b"Node");
        floats(&mut out, &[0.0; 3]);
        words(&mut out, &[1, 0, 1, 2]);
        string(&mut out, b"Skin");
        words(&mut out, &[0, 0, 1, 0, 0]);
        string(&mut out, b"tex.sst");
        tags.iter().for_each(|(name, _)| string(&mut out, name));
        floats(&mut out, &[0.5]);
        for v in 0..3u8 {
            floats(&mut out, &[f32::from(v), 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        }
        tags.iter().for_each(|(_, at)| floats(&mut out, at));
        let mut identity = [0.0f32; 16];
        (identity[0], identity[5], identity[10], identity[15]) = (1.0, 1.0, 1.0, 1.0);
        floats(&mut out, &identity);
        floats(&mut out, &[-1.0, -1.0, 0.0, 1.0, 1.0, top]);
        out
    }

    /// `FindPlayerColorMaterials_004d2f81` walks a node, then its children first to last, and
    /// in a node every `status_bar` tag sets the point, so the last one walked wins; a node
    /// without one only raises the height, and the point carries from one animation's model
    /// to the next. Built from a root with two tagged children (the second with two tags) and
    /// a second, untagged and taller model.
    #[test]
    fn the_last_status_bar_tag_walked_sets_the_point() {
        let mut file = node(&[], 2, 1.0);
        file.extend(node(&[(b"status_bar", [1.0, 0.0, 5.0])], 0, 9.0));
        let second = [(&b"status_bar"[..], [2.0, 0.0, 3.0]), (b"status_bar_2", [3.0, 0.0, 4.0])];
        file.extend(node(&second, 0, 9.0));
        let tagged = model::Model::parse(&file).unwrap().0;
        assert_eq!(tagged.children, 2);
        assert_eq!(super::status_bar_point(&tagged), [3.0, 0.0, 4.0], "the second child's last");
        let tall = node(&[], 0, 6.0);
        let tall = model::Model::parse(&tall).unwrap().0;
        let mut point = super::status_bar_point(&tagged);
        assert!(!super::status_bar_walk(&tall, &mut point), "no tag in the taller model");
        assert_eq!(point, [3.0, 0.0, 6.0], "a later box raises the height alone");
        assert!(super::status_bar_walk(&tagged, &mut point));
        assert_eq!(point, [3.0, 0.0, 4.0], "a later tag sets it again, even lower");
        assert_eq!(super::status_bar_point(&tall), [0.0, 0.0, 6.0], "untagged, over the origin");
    }

    /// A body fades in proportion to its rot time left; a building fades over the last half tile
    /// before the near plane and is gone once its sphere touches it.
    #[test]
    fn bodies_and_near_buildings_fade() {
        assert_eq!(super::rotting_opacity(4500, 4500), 1.0);
        assert_eq!(super::rotting_opacity(900, 4500), 0.2);
        assert_eq!(super::rotting_opacity(10, 0), 0.0);
        assert_eq!(super::near_opacity(10.0, 3.0, 5.0), 1.0, "two tiles beyond");
        assert_eq!(super::near_opacity(8.25, 3.0, 5.0), 0.5, "a quarter of a tile");
        assert_eq!(super::near_opacity(7.0, 3.0, 5.0), 0.0, "through the plane");
    }

    /// The alpha reference is the graphic's share as a truncated byte, and 0.03 once the model
    /// is fainter than that; a whole model blends too.
    #[test]
    fn a_model_is_tested_at_its_graphics_alpha() {
        let usual = State::USUAL;
        let above = |reference, opacity| super::tested(usual, reference, opacity).alpha_above;
        assert_eq!(above(0.9, 1.0), Some(229), "a tree's");
        assert_eq!(above(0.5, 0.6), Some(127), "most models'");
        assert_eq!(above(0.5, 0.35), Some(7), "fading below its own");
        assert_eq!(above(0.0, 1.0), Some(0));
        assert_eq!(super::tested(usual, 0.5, 1.0).blend, render::raster::Blend::Alpha);
    }

    /// Over the trees the sun stands nearly overhead with the same colours; what is out of sight
    /// takes half of both.
    #[test]
    fn the_trees_sun_is_steep_and_memories_are_dim() {
        let sun = Sun::units_at(0.35);
        let trees = sun.over_trees();
        let flat = |s: &Sun| s.toward[0].hypot(s.toward[1]) / s.toward[2].abs();
        assert!((flat(&sun) / flat(&trees) - 10.0).abs() < 1.0e-3, "ten times as steep");
        assert_eq!((trees.ambient, trees.direct), (sun.ambient, sun.direct));
        let dim = sun.halved();
        assert_eq!(dim.ambient[2], sun.ambient[2] * 0.5);
        assert_eq!((dim.direct[0], dim.toward), (sun.direct[0] * 0.5, sun.toward));
    }

    /// A part turns about its own origin before its frame places it (`GEModel + 8`), and a gate's
    /// door slides toward its parent's origin after (`GEModel + 0x48`).
    #[test]
    fn a_child_moves_on_its_own() {
        use super::{Matrix, Own};
        let frame = Matrix::translation(2.0, 4.0, 6.0);
        let quarter = core::f32::consts::FRAC_PI_2;
        let near = |m: Matrix, at: [f32; 3], want: [f32; 3]| {
            let found = m.apply(at);
            assert!((0..3).all(|i| (found[i] - want[i]).abs() < 1.0e-5), "{found:?} {want:?}");
        };
        near(Own::Yaw(quarter).place(&frame), [1.0, 0.0, 0.0], [2.0, 5.0, 6.0]);
        near(Own::Pitch(quarter).place(&frame), [1.0, 0.0, 0.0], [3.0, 4.0, 6.0]);
        let rolled = Own::Pitch(quarter).place(&frame).apply([0.0, 1.0, 0.0]);
        assert!((rolled[2] - 6.0).abs() > 0.99, "about the x axis: {rolled:?}");
        near(Own::Slide(-0.5).place(&frame), [0.0; 3], [1.0, 2.0, 3.0]);
        near(Own::Slide(-1.0).place(&frame), [0.0; 3], [0.0; 3]);
    }
    use crate::scene::Camera;
    use render::raster::{Cull, State, Target, Vertex};
    use std::vec;

    /// A plain object's sway (`FUN_00501dff`): from frame 1 toward 0, by half at the counter's
    /// −180°, not at all at −90°, wholly at +90°; an id 45 on is a whole turn on, in step; the
    /// fraction is drawn unrounded; a still pose does not blend.
    #[test]
    fn plain_objects_sway_out_of_step() {
        let at = |counter: u32, id: u32| super::sway(counter, id).fraction;
        assert_eq!((super::sway(0, 0).frame, super::sway(0, 0).next), (1, 0));
        assert!((at(0, 0) - 0.5).abs() < 1.0e-6, "{}", at(0, 0));
        assert_eq!(at(90, 0), 0.0);
        assert_eq!(at(270, 0), 1.0);
        assert_eq!(at(90, 45), 0.0, "8 · 45 = 360 more: a whole turn on, the same");
        let between = at(20, 0);
        assert!(between * 32.0 != (between * 32.0).round(), "unrounded: {between}");
        assert!(!super::Pose::still(3).blends() && super::sway(270, 0).blends());
    }

    /// The level of detail as `DrawModelHierarchy` chooses it (`notes/rendering.md` 8.1): the
    /// highest detail (scale 1) draws level 0 for any model over three quarters of a pixel at
    /// 600 rows; the lowest scales by the graphic's own number, so the same model far enough
    /// down falls to a coarser level and the last at most; half the scale at the middle detail.
    #[test]
    fn the_level_of_detail_follows_the_size_and_the_scale() {
        use super::{level_of_detail, lod_scale};
        assert_eq!((lod_scale(2, 40.0), lod_scale(1, 40.0), lod_scale(0, 40.0)), (1.0, 20.0, 40.0));
        assert_eq!(level_of_detail(4, (30.0, 600.0), lod_scale(2, 40.0)), 0, "whole at the best");
        assert_eq!(level_of_detail(4, (0.1, 600.0), 1.0), 3, "a speck takes the last, clamped");
        let high = level_of_detail(4, (20.0, 600.0), lod_scale(0, 40.0));
        let middle = level_of_detail(4, (20.0, 600.0), lod_scale(1, 40.0));
        assert_eq!((high, middle), (1, 0), "two thirds of a whole: one level; at half, whole");
        assert!(level_of_detail(4, (5.0, 600.0), 40.0) > high, "smaller, coarser");
        assert_eq!(level_of_detail(1, (0.0, 600.0), 40.0), 0, "one level is the only one");
        assert_eq!(level_of_detail(3, (f32::NAN, 600.0), 1.0), 0, "no size, the finest");
        let mut first = true;
        assert_eq!((super::node_level(&mut first, 2), super::node_level(&mut first, 2)), (2, 0));
    }

    /// The unit lighting option off (`SetLightingPresetUnits_00504ba4`): no sun, an ambient the
    /// sky's three directions raise from the units' own, at most 1, at every time of day; the
    /// option on keeps the sun and the plain ambient.
    #[test]
    fn unit_lighting_off_takes_the_sun_away_and_brightens_the_ambient() {
        for time in [0.0, 0.35, 0.6, 0.9] {
            let on = Sun::units_at(time);
            let off = Sun::unlit_at(time);
            assert_eq!(off.direct, [0.0; 3], "no sun at {time}");
            assert!(off.ambient.iter().zip(on.ambient).all(|(o, n)| *o >= n.min(1.0)), "brighter");
            assert!(off.ambient.iter().all(|c| *c <= 1.0), "clamped");
        }
        let noon = Sun::unlit_at(0.35).ambient;
        assert!(noon[2] > 0.99 && noon[0] > 0.9, "nearly white by day: {noon:?}");
    }

    /// A cloaked unit's opacity as its owner and as an enemy see it
    /// (`ComputeObjectDrawOpacity_005044d7`): the owner sees 0.6 to 1 as it is; an enemy sees
    /// 0.6 as nothing, 0.8 as 0.3 and a revealed unit at 0.6, never whole.
    #[test]
    fn enemies_see_a_cloaked_unit_faint() {
        assert_eq!(super::cloaked_opacity(0.8, false), 0.8);
        assert_eq!(super::cloaked_opacity(0.6, true), 0.0);
        assert!((super::cloaked_opacity(0.8, true) - 0.3).abs() < 1.0e-6);
        assert_eq!(super::cloaked_opacity(1.0, true), 0.6);
        assert_eq!(super::cloaked_opacity(0.0, true), 0.0, "never below nothing");
    }

    /// A translucent unit blends with its material's alpha its opacity; at 0.6 and below it
    /// writes no depth; whole, its state is untouched.
    #[test]
    fn translucent_units_blend_and_stop_writing_depth() {
        use render::raster::{Blend, Depth};
        let lit = State {
            lighting: Some(Sun::UNITS.lighting(&render::math::IDENTITY, [1.0; 3])),
            ..State::USUAL
        };
        assert_eq!(super::translucent(lit, 1.0), lit, "opaque as it was");
        let faint = super::translucent(lit, 0.8);
        assert_eq!(faint.blend, Blend::Alpha);
        assert_eq!(faint.depth, Depth::TestWrite, "above 0.6 it still writes depth");
        assert_eq!(faint.lighting.map(|l| l.material[3]), Some(0.8));
        assert_eq!(super::translucent(lit, 0.6).depth, Depth::Test, "at 0.6 it does not");
    }

    /// An object that faces the camera, turned by `Camera::object_yaw`, shows the camera the
    /// same picture whichever way the camera turns, as the original's buildings do: two walls
    /// of an open box (the faces the play camera sees, the others missing as in the game's
    /// models) are drawn through the play camera and through one turned 2 radians and 3
    /// radians about the same point; turned with the camera they cover the same pixels to
    /// within the edges' rounding, and left unturned the turned cameras see a different
    /// picture, the open side.
    #[test]
    fn objects_facing_the_camera_turn_with_it() {
        use render::math::Matrix;
        let wall = |a: [f32; 2], b: [f32; 2], normal: [f32; 3]| {
            let corner = |p: [f32; 2], z: f32| Vertex {
                position: [p[0], p[1], z],
                normal,
                colour: 0xffff_ffff,
                uv: [0.0; 2],
            };
            [corner(a, 0.0), corner(b, 0.0), corner(a, 1.0), corner(b, 1.0)]
        };
        // The play camera looks from −x, −y toward +x, +y: it sees the walls facing −x and −y.
        let mut vertices = vec![];
        vertices.extend(wall([-0.5, -0.5], [0.5, -0.5], [0.0, -1.0, 0.0]));
        vertices.extend(wall([-0.5, -0.5], [-0.5, 0.25], [-1.0, 0.0, 0.0]));
        let indices = [0u16, 1, 2, 2, 1, 3, 4, 5, 6, 6, 5, 7];
        let (width, height) = (96u32, 72u32);
        let draw = |yaw: f32, turned: bool| {
            let mut camera = Camera::perspective((0.0, 0.0), 0.0, 0.2);
            camera.yaw = yaw;
            let r = if turned {
                super::yaw_rotation(camera.object_yaw())
            } else {
                super::yaw_rotation(0.0)
            };
            let world = Matrix([
                r[0], r[1], r[2], 0.0, r[3], r[4], r[5], 0.0, r[6], r[7], r[8], 0.0, 0.0, 0.0, 0.0,
                1.0,
            ]);
            let base = camera.transform(width, height);
            let transform = render::raster::Transform {
                world_view: base.world_view.then_after(&world),
                projection: base.projection,
            };
            let size = (width * height) as usize;
            let (mut colour, mut depth) = (vec![0u32; size], vec![1.0f32; size]);
            let mut target = Target::new(width, height, &mut colour, &mut depth);
            let state = State { cull: Cull::None, alpha_above: None, ..State::USUAL };
            crate::testing::draw(&mut target, |list| {
                list.draw_triangles(&state, &transform, &vertices, &indices, None)
            });
            colour.iter().map(|p| *p != 0).collect::<Vec<bool>>()
        };
        let differing = |a: &[bool], b: &[bool]| a.iter().zip(b).filter(|(x, y)| x != y).count();
        let play = draw(core::f32::consts::FRAC_PI_4, true);
        let covered = play.iter().filter(|p| **p).count();
        assert!(covered > 500, "the walls fill some of the frame: {covered}");
        assert_eq!(play, draw(core::f32::consts::FRAC_PI_4, false), "no turn in play");
        for turn in [2.0f32, 3.0] {
            let yaw = core::f32::consts::FRAC_PI_4 + turn;
            let with = differing(&play, &draw(yaw, true));
            let without = differing(&play, &draw(yaw, false));
            assert!(with * 50 < covered, "turned with the camera, the same picture: {with}");
            assert!(without * 5 > covered, "left alone, another picture: {without}");
        }
    }

    /// The sun handed to the rasterizer lights a surface the same whichever camera sees it:
    /// ground facing straight up, under the sun 35° from vertical, is lit by the units' ambient
    /// (0.40, 0.47, 0.6) plus 0.8165 of the white sun, past 1 in every channel and so white
    /// through the top-down and the perspective cameras alike; a player's red stays red alone.
    /// A wall facing away from the sun takes the sky-blue ambient alone.
    #[test]
    fn the_sun_lights_the_same_through_every_camera() {
        let ground = |x: f32, y: f32| Vertex {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            colour: 0xffff_ffff,
            uv: [0.0; 2],
        };
        let quad = [ground(0.0, 0.0), ground(64.0, 0.0), ground(0.0, 64.0), ground(64.0, 64.0)];
        let draw = |camera: &Camera, material: [f32; 3]| {
            let (mut colour, mut depth) = (vec![0u32; 32 * 24], vec![1.0f32; 32 * 24]);
            let mut target = Target::new(32, 24, &mut colour, &mut depth);
            let lighting = Sun::UNITS.lighting(&camera.view(), material);
            let state = State { cull: Cull::None, lighting: Some(lighting), ..State::USUAL };
            let transform = camera.transform(32, 24);
            crate::testing::draw(&mut target, |list| {
                list.draw_triangles(&state, &transform, &quad, &[0, 1, 2, 2, 1, 3], None)
            });
            colour[12 * 32 + 16]
        };
        let above = Camera::top_down((32.0, 32.0, 0.0), 1.0);
        let slanted = Camera::perspective((32.0, 32.0), 0.0, 1.0);
        assert_eq!(draw(&above, [1.0; 3]), 0x00ff_ffff);
        assert_eq!(draw(&slanted, [1.0; 3]), 0x00ff_ffff);
        assert_eq!(draw(&slanted, [1.0, 0.0, 0.0]), 0x00ff_0000, "the player's colour, lit");
        let shaded = Sun::UNITS.on([0.408_248_3, -0.408_248_3, -0.816_496_6]);
        assert_eq!(shaded, Sun::UNITS.ambient, "turned from the sun, the ambient alone");
        assert!(shaded[2] > shaded[0], "a sky-blue shade");
    }
}

/// Over the user's install (`game/data/models`, git-ignored), if present: every model's
/// status-bar point is finite; one without a `status_bar` tag stands its bar over its origin, at
/// its tallest box's top; and a barracks and an
/// arquebusier each stand theirs above their feet, at their own heights.
#[cfg(test)]
mod users_models {
    extern crate std;
    use std::{fs, path::PathBuf, string::String, vec::Vec};

    #[test]
    fn status_bars_stand_on_the_models() {
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/models");
        let Ok(entries) = fs::read_dir(&folder) else {
            std::eprintln!("no game/data/models; skipping");
            return;
        };
        let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        files.retain(|p| p.extension().is_some_and(|e| e == "cem"));
        files.sort();
        let mut heights: Vec<(String, f32)> = Vec::new();
        for path in &files {
            let bytes = fs::read(path).unwrap();
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let model = model::Model::parse(&bytes).unwrap().0;
            let point = super::status_bar_point(&model);
            assert!(point.iter().all(|v| v.is_finite()), "{name}: a finite point");
            if !bytes.windows(10).any(|w| w == b"status_bar") {
                assert_eq!((point[0], point[1]), (0.0, 0.0), "{name}: over the origin");
                assert!(point[2] >= 0.0, "{name}: a box only raises it");
            }
            heights.push((name, point[2]));
        }
        let height = |name: &str| heights.iter().find(|(n, _)| n == name).map(|(_, h)| *h);
        if let (Some(barracks), Some(man)) = (height("bld_barracks_01"), height("men_arquebus_07"))
        {
            std::eprintln!("bar heights before scale: barracks {barracks}, arquebusier {man}");
            assert!(barracks > 0.0 && man > 0.0, "both stand above their feet");
            assert!(barracks != man, "each from its own model");
        }
        assert!(heights.len() == files.len(), "a height for every model");
    }

    /// Angles half way between two entries of the original's cosine table, whose sine and cosine
    /// round to different steps, still turn: one such stopped the English campaign.
    #[test]
    fn an_angle_between_two_table_entries_turns() {
        let mut apart = 0;
        for yaw in [-0.803_518_55_f32, 3.910_980_2, 14.902_911, 79.319_37] {
            let r = super::yaw_rotation(yaw);
            let off = (r[0] * r[0] + r[3] * r[3] - 1.0).abs();
            assert!(off < 2.5e-4, "{yaw}: {off}");
            apart += u32::from(off > 1.0e-4);
        }
        assert!(apart > 0, "an angle the old bound refused");
    }
}

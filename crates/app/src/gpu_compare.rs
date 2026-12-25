//! Golden-image comparisons of the GPU backends against software beyond the features, Waterloo,
//! the interface and the menus (`crate::opengl::tests`): the effects as `view::effects` records
//! them (blended and additive particles, sprites, ripples, shockwaves, light glows, smoke plumes
//! and muzzle smoke, each with its own record's texture from the user's files), the command
//! confirmations' and goal rings, the ground highlights, the area effect's outline, a unit's
//! tint, and the in-game HUD with its minimap over Waterloo. Every comparison writes its frames
//! to `game/compare/` for eyes.

use crate::opengl::tests::{Difference, Gpu, both, device, difference, save_compared};
use render::raster::{Cull, State, Vertex};
use view::effects::{Glow, Kind, Particle};

/// The kinds of effect compared, by the name each comparison is written under.
const KINDS: [&str; 8] =
    ["blended", "additive", "sprite", "ripple", "shockwave", "glow", "plume", "muzzle"];

/// The name of `kind`'s comparison, if it is one compared.
fn kind_name(kind: &Kind) -> Option<&'static str> {
    let name = match kind {
        Kind::Particle(particle) if particle.additive => "additive",
        Kind::Particle(_) => "blended",
        Kind::Sprite(_) => "sprite",
        Kind::Ripple(_) => "ripple",
        Kind::Shockwave(_) => "shockwave",
        Kind::Glow { .. } => "glow",
        Kind::Plume(_) => "plume",
        Kind::Muzzle(_) => "muzzle",
        _ => return None,
    };
    assert!(KINDS.contains(&name), "a kind compared");
    Some(name)
}

/// For each kind compared, the first record of it whose texture loaded.
fn records(library: &crate::effects::Library) -> Vec<(&'static str, u16)> {
    let mut found: Vec<(&'static str, u16)> = Vec::new();
    for (index, kind) in library.kinds.iter().enumerate() {
        let Some(name) = kind_name(kind) else { continue };
        let Ok(record) = u16::try_from(index) else { break };
        if library.texture(record, 0).is_some() && !found.iter().any(|(n, _)| *n == name) {
            found.push((name, record));
        }
    }
    assert!(found.len() <= KINDS.len(), "a record a kind");
    found
}

/// The ground under the effects: an untextured square of four colours around `centre`, so that
/// blending lands on varied colours and the depth test hides what sinks below it.
fn ground(centre: (f32, f32)) -> [Vertex; 4] {
    let (x, y) = centre;
    let at = |dx: f32, dy: f32, colour: u32| Vertex {
        position: [x + dx, y + dy, 0.0],
        normal: [0.0, 0.0, 1.0],
        colour,
        uv: [0.0, 0.0],
    };
    [
        at(-12.0, -12.0, 0xff30_6020),
        at(12.0, -12.0, 0xff80_7040),
        at(-12.0, 12.0, 0xff20_4080),
        at(12.0, 12.0, 0xffc0_c0a0),
    ]
}

/// The effects scene through software and `gpu` from `camera` at 320 x 240: a row of four of
/// each kind's particles (glows for the glow) across the camera's view at different ages, rolls
/// and frames over the ground, as `view::effects::draw` and `draw_glows` record them.
fn effects_scene(
    gpu: Gpu,
    library: &crate::effects::Library,
    chosen: &[(&'static str, u16)],
    camera: &view::scene::Camera,
) -> (Vec<u32>, Option<Vec<u32>>) {
    let (width, height) = (320u32, 240u32);
    let view = camera.transform(width, height).world_view.0;
    let (right, up) = ([view[0], view[1], view[2]], [view[4], view[5], view[6]]);
    let (cx, cy, cz) = camera.target;
    let place = |across: f32, upward: f32| -> [f32; 3] {
        core::array::from_fn(|i| [cx, cy, cz][i] + right[i] * across + up[i] * upward)
    };
    let (mut particles, mut glows) = (Vec::new(), Vec::new());
    #[allow(clippy::cast_precision_loss, reason = "a few rows and columns")]
    for (row, (name, record)) in chosen.iter().enumerate() {
        for column in 0..4u32 {
            let at = place((column as f32 - 1.5) * 2.5, (row as f32 - 3.5) * 1.3);
            if *name == "glow" {
                glows.push(Glow { kind: *record, at, colour: [1.0, 0.7, 0.4] });
                continue;
            }
            particles.push(Particle {
                kind: *record,
                position: at,
                progress: 0.1 + 0.2 * column as f32,
                roll: 0.7 * column as f32,
                brightness: 0.9,
                frame: column,
                // A muzzle smoke past one and two of its delays (75 ms) shows its second and
                // third quads, back along its line.
                age_milliseconds: 80.0 * column as f32,
                velocity: right,
                tilt: [0.3 * column as f32, 0.0],
            });
        }
    }
    let texture = |record: u16, frame: u32| library.texture(record, frame);
    let kinds = library.kinds.as_slice();
    let floor = ground((cx, cy));
    let open = State { cull: Cull::None, ..State::USUAL };
    both(gpu, (width, height), &|list| {
        list.clear(0x0010_1820, 1.0);
        let transform = camera.transform(width, height);
        list.draw_triangles(&open, &transform, &floor, &[0, 1, 2, 2, 1, 3], None);
        let mut vertices = vec![Vertex::default(); 4 * 64];
        let mut indices = vec![0u16; 6 * 64];
        let scratch = (&mut vertices[..], &mut indices[..]);
        let drawn =
            view::effects::draw((&particles, None), (kinds, &texture), camera, list, scratch);
        assert!(drawn as usize <= particles.len() * 3, "three quads a particle at most");
        let scratch = (&mut vertices[..], &mut indices[..]);
        let lit = view::effects::draw_glows(&glows, (kinds, &texture), camera, list, scratch);
        assert!(lit as usize <= glows.len(), "a quad a glow at most");
    })
}

/// Each effect kind's record from the user's files drawn through software and `gpu`, in
/// perspective with the fog and top-down: for each camera its name and the difference
/// (largest, mean, share past 8). `None` without the user's data or the GPU.
pub(crate) fn effects(gpu: Gpu) -> Option<Vec<(&'static str, Difference)>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join("game/data/db").exists() || device(gpu, 8, 8).is_none() {
        eprintln!("no game data or no {gpu:?}; skipping");
        return None;
    }
    let library = crate::effects::Library::load(&root);
    let chosen = records(&library);
    eprintln!("effect records compared: {chosen:?}");
    assert!(chosen.len() >= 4, "most kinds have a record with a texture");
    let cameras = [
        ("perspective", view::scene::Camera::perspective((32.0, 32.0), 0.0, 1.0)),
        ("top-down", view::scene::Camera::top_down((32.0, 32.0, 0.0), 4.0)),
    ];
    let mut found = Vec::new();
    for (name, camera) in cameras {
        let (software, drawn) = effects_scene(gpu, &library, &chosen, &camera);
        let drawn = drawn?;
        let lit = software.iter().filter(|p| **p & 0x00ff_ffff != 0x0010_1820).count();
        assert!(lit > 1000, "{name}: the effects and the ground drawn");
        let folder = root.join("game/compare/effects");
        save_compared(&folder, &format!("{gpu:?}-{name}"), (320, 240), (&software, &drawn));
        let (largest, mean, share) = difference(&software, &drawn, 8);
        eprintln!("{gpu:?} effects {name}: max {largest}, mean {mean:.4}, {share:.5} past 8");
        found.push((name, (largest, mean, share)));
    }
    Some(found)
}

/// Asserts `gpu`'s effects agree with software's within the bounds the comparison holds them to.
fn effects_agree(gpu: Gpu) {
    let Some(found) = effects(gpu) else { return };
    assert_eq!(found.len(), 2, "both cameras");
    for (name, (_, mean, share)) in found {
        assert!(mean < 0.05, "{name}: close on average: {mean}");
        assert!(share < 0.002, "{name}: few pixels apart: {share}");
    }
}

/// The effects through OpenGL against software: every kind's record, in perspective under the
/// fog and top-down. Skipped without the user's data or an OpenGL context.
#[test]
fn opengl_draws_the_effects_as_software_does() {
    effects_agree(Gpu::OpenGl);
}

/// The effects through Metal against software, as through OpenGL. Skipped without the user's
/// data or a Metal device.
#[test]
fn metal_draws_the_effects_as_software_does() {
    effects_agree(Gpu::Metal);
}

/// Asserts Waterloo with the in-game HUD over it through `gpu` agrees with software, within the
/// bounds of the scene alone.
fn hud_agrees(gpu: Gpu) {
    let Some(found) = crate::opengl::tests::waterloo_with(gpu, true) else { return };
    assert_eq!(found.len(), 2, "both cameras");
    for (name, (_, mean, share)) in found {
        assert!(mean < 0.3, "{name} with the HUD: close on average: {mean}");
        assert!(share < 0.002, "{name} with the HUD: few pixels apart: {share}");
    }
}

/// Waterloo with the in-game HUD over it, as the game's frame has it, through OpenGL against
/// software. Skipped without the user's data or an OpenGL context.
#[test]
fn opengl_draws_the_hud_over_the_scene_as_software_does() {
    hud_agrees(Gpu::OpenGl);
}

/// The same through Metal. Skipped without the user's data or a Metal device.
#[test]
fn metal_draws_the_hud_over_the_scene_as_software_does() {
    hud_agrees(Gpu::Metal);
}

/// The command confirmations' rings as `crate::confirmations::Rings::draw` records them, through
/// software and `gpu` from above at 320 × 240: a click on the ground (green), a click on an
/// enemy (red), and the goal rings `game::order_markers` makes (`ShowOrderMarkerEffects_004b12a2`,
/// records 184 to 186) on the ground and on a unit at the ends of its path, each at 300 ms. The
/// difference (largest, mean, share past 8); `None` without the user's data or the GPU.
pub(crate) fn rings(gpu: Gpu) -> Option<Difference> {
    use crate::confirmations::{CLICK_GROUND, CLICK_UNIT, Rings};
    use view::confirmations::{Confirmation, On, PathEnd};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join("game/data/db/dbgfxeffects.dat").exists() || device(gpu, 8, 8).is_none() {
        eprintln!("no game data or no {gpu:?}; skipping");
        return None;
    }
    let mut rings = Rings::load(&root);
    let ends = [
        Some((PathEnd::Place { blocked: false, forced: false }, true)),
        Some((PathEnd::Place { blocked: true, forced: false }, false)),
        Some((PathEnd::Other { unloading: true }, true)),
        None,
    ];
    let mut made = Vec::new();
    let mut ring = |record: u16, at: [f32; 3], on: On| {
        let (look, frames) = rings.look(record).expect("a ring's record");
        let mut ring = Confirmation::new(record, &look, (at, on), frames);
        assert!(ring.step(&look, frames, 300.0, None), "alive at 300 ms");
        made.push(ring);
    };
    ring(CLICK_GROUND, [6.0, 6.0, 0.0], On::Ground);
    let enemy = On::Unit { selection_size: 1.0, enemy: true, path: None };
    ring(CLICK_UNIT, [9.0, 6.0, 0.0], enemy);
    #[allow(clippy::cast_precision_loss, reason = "a few rings")]
    for (index, record) in [184u16, 185, 186].into_iter().enumerate() {
        let x = 5.0 + 3.0 * index as f32;
        ring(record, [x, 9.0, 0.0], On::Ground);
        let path = ends[index];
        ring(record, [x + 1.5, 11.0, 0.0], On::Unit { selection_size: 1.5, enemy: false, path });
    }
    let count = made.len();
    rings.alive = made;
    let camera = view::scene::Camera::top_down((8.0, 8.5, 0.0), 2.0);
    let (width, height) = (320u32, 240u32);
    let (software, drawn) = both(gpu, (width, height), &|list| {
        list.clear(0x0018_2810, 1.0);
        let mut indices = vec![0u16; view::model::MODEL_INDICES_MAX];
        assert!(rings.draw(&camera, list, &mut indices) > 0, "triangles drawn");
    });
    let drawn = drawn?;
    let lit = software.iter().filter(|p| **p & 0x00ff_ffff != 0x0018_2810).count();
    assert!(lit > 150, "the {count} rings drawn: {lit} pixels");
    let folder = root.join("game/compare/rings");
    save_compared(&folder, &format!("{gpu:?}"), (width, height), (&software, &drawn));
    let (largest, mean, share) = difference(&software, &drawn, 8);
    eprintln!("{gpu:?} rings: max {largest}, mean {mean:.4}, {share:.5} past 8");
    Some((largest, mean, share))
}

/// Asserts `gpu` draws the rings as software does, within the effects' bounds.
fn rings_agree(gpu: Gpu) {
    let Some((_, mean, share)) = rings(gpu) else { return };
    assert!(mean < 0.05, "the rings: close on average: {mean}");
    assert!(share < 0.002, "the rings: few pixels apart: {share}");
}

/// The command confirmations and the goal rings through OpenGL against software. Skipped
/// without the user's data or an OpenGL context.
#[test]
fn opengl_draws_the_rings_as_software_does() {
    rings_agree(Gpu::OpenGl);
}

/// The same through Metal. Skipped without the user's data or a Metal device.
#[test]
fn metal_draws_the_rings_as_software_does() {
    rings_agree(Gpu::Metal);
}

/// The ground highlights as `view::highlight::draw` records them over a flat map's untextured
/// ground of four colours, through software and `gpu` at 320 × 240, in perspective and from
/// above: the editor's terrain brush (white at one half), an area of two rows, and a blue one at
/// 0.3 crossing the window's edge. For each camera its name and the difference (largest, mean,
/// share past 8); `None` without the GPU.
pub(crate) fn highlights(gpu: Gpu) -> Option<Vec<(&'static str, Difference)>> {
    use rts_engine::map::{Map, Storage, Tile, counts};
    use view::highlight::{ALPHA, COLOUR, brush, of_rectangle};
    if device(gpu, 8, 8).is_none() {
        eprintln!("no {gpu:?}; skipping");
        return None;
    }
    let (tiles, vertices, visibility) = counts(64, 1);
    let (mut tile_storage, mut heights, mut counters) = (
        vec![Tile::default(); tiles as usize],
        vec![0.0; vertices as usize],
        vec![0; visibility as usize],
    );
    let storage =
        Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
    let map = Map::flat(32, 32, 1, 0, storage).expect("a flat map");
    let shown = [
        of_rectangle(brush((14.5, 15.5), 3, false), COLOUR, ALPHA),
        of_rectangle([18.0, 20.0, 27.0, 17.0], COLOUR, ALPHA),
        of_rectangle([12.0, 25.0, 40.0, 9.0], [0.2, 0.6, 1.0], 0.3),
    ];
    let cameras = [
        ("perspective", view::scene::Camera::perspective((16.0, 16.0), 0.0, 1.0)),
        ("top-down", view::scene::Camera::top_down((16.0, 16.0, 0.0), 1.0)),
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (width, height) = (320u32, 240u32);
    let mut found = Vec::new();
    for (name, camera) in cameras {
        let (software, drawn) = both(gpu, (width, height), &|list| {
            list.clear(0x0010_1820, 1.0);
            let transform = camera.transform(width, height);
            let open = State { cull: Cull::None, ..State::USUAL };
            let floor = ground((16.0, 16.0)).map(|v| Vertex {
                position: [
                    16.0 + (v.position[0] - 16.0) * 2.0,
                    16.0 + (v.position[1] - 16.0) * 2.0,
                    0.0,
                ],
                ..v
            });
            list.draw_triangles(&open, &transform, &floor, &[0, 1, 2, 2, 1, 3], None);
            let (mut vertices, mut indices) = (vec![Vertex::default(); 600], vec![0u16; 600]);
            let scratch = (&mut vertices[..], &mut indices[..]);
            let tiles = view::highlight::draw(&map, &shown, (&camera, 0.0), list, scratch);
            assert!(tiles > 60, "the highlights' tiles drawn: {tiles}");
        });
        let drawn = drawn?;
        let lit = software.iter().filter(|p| **p & 0x00ff_ffff != 0x0010_1820).count();
        assert!(lit > 1000, "{name}: the ground and the highlights drawn");
        let folder = root.join("game/compare/highlights");
        if root.join("game").exists() {
            save_compared(
                &folder,
                &format!("{gpu:?}-{name}"),
                (width, height),
                (&software, &drawn),
            );
        }
        let (largest, mean, share) = difference(&software, &drawn, 8);
        eprintln!("{gpu:?} highlights {name}: max {largest}, mean {mean:.4}, {share:.5} past 8");
        found.push((name, (largest, mean, share)));
    }
    Some(found)
}

/// Asserts `gpu` draws the highlights as software does, within the effects' bounds.
fn highlights_agree(gpu: Gpu) {
    let Some(found) = highlights(gpu) else { return };
    assert_eq!(found.len(), 2, "both cameras");
    for (name, (_, mean, share)) in found {
        assert!(mean < 0.05, "{name}: close on average: {mean}");
        assert!(share < 0.002, "{name}: few pixels apart: {share}");
    }
}

/// The ground highlights through OpenGL against software. Skipped without an OpenGL context.
#[test]
fn opengl_draws_the_highlights_as_software_does() {
    highlights_agree(Gpu::OpenGl);
}

/// The same through Metal. Skipped without a Metal device.
#[test]
fn metal_draws_the_highlights_as_software_does() {
    highlights_agree(Gpu::Metal);
}

/// The area effect's outline as `view::area_lines::draw` records it, two overlapping squares'
/// over a flat map's ground and a model standing on it, through software and `gpu` at 320 ×
/// 240 in perspective and from above, with a texture of eight coloured rows marching at phase
/// 0.3. For each camera its name and the difference; `None` without the GPU.
pub(crate) fn area_lines(gpu: Gpu) -> Option<Vec<(&'static str, Difference)>> {
    use rts_engine::map::{Map, Storage, Tile, counts};
    use view::area_lines::{Square, outline, square};
    if device(gpu, 8, 8).is_none() {
        eprintln!("no {gpu:?}; skipping");
        return None;
    }
    let (tiles, vertices, visibility) = counts(64, 1);
    let (mut tile_storage, mut heights, mut counters) = (
        vec![Tile::default(); tiles as usize],
        vec![0.0; vertices as usize],
        vec![0; visibility as usize],
    );
    let storage =
        Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
    let map = Map::flat(32, 32, 1, 0, storage).expect("a flat map");
    let squares: [Square; 2] = [square((14.5, 15.5), 3.0), square((18.2, 17.0), 3.0)];
    let mut segments = vec![[(0, 0); 2]; 256];
    let count = outline(&squares, &mut segments);
    segments.truncate(count);
    let texels: Vec<u32> = (0..16u32).map(|i| 0x0020_4080 + (i / 2) * 0x0018_0c06).collect();
    let texture = render::raster::Texture { width: 2, height: 8, texels: &texels, levels: &[] };
    let cameras = [
        ("perspective", view::scene::Camera::perspective((16.0, 16.0), 0.0, 1.0)),
        ("top-down", view::scene::Camera::top_down((16.0, 16.0, 0.0), 1.0)),
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (width, height) = (320u32, 240u32);
    let mut found = Vec::new();
    for (name, camera) in cameras {
        let (software, drawn) = both(gpu, (width, height), &|list| {
            list.clear(0x0010_1820, 1.0);
            let transform = camera.transform(width, height);
            let open = State { cull: Cull::None, ..State::USUAL };
            let floor = ground((16.0, 16.0)).map(|v| Vertex {
                position: [
                    16.0 + (v.position[0] - 16.0) * 2.0,
                    16.0 + (v.position[1] - 16.0) * 2.0,
                    0.0,
                ],
                ..v
            });
            list.draw_triangles(&open, &transform, &floor, &[0, 1, 2, 2, 1, 3], None);
            let mut points =
                vec![render::raster::Point2 { x: 0.0, y: 0.0, z: 0.0, colour: 0 }; 1 << 14];
            let drawn = view::area_lines::draw(
                &map,
                &segments,
                (&camera, 0.3),
                &texture,
                list,
                &mut points,
            );
            assert!(drawn > 20, "the outline's segments drawn: {drawn}");
            // A block standing over part of the outline, drawn after it, covers it.
            let block = ground((15.0, 12.5)).map(|v| Vertex {
                position: [
                    15.0 + (v.position[0] - 15.0) * 0.1,
                    12.5 + (v.position[1] - 12.5) * 0.1,
                    0.3,
                ],
                colour: 0xffe0_2020,
                ..v
            });
            list.draw_triangles(&open, &transform, &block, &[0, 1, 2, 2, 1, 3], None);
        });
        let drawn = drawn?;
        let lit = software.iter().filter(|p| **p & 0x00ff_ffff != 0x0010_1820).count();
        assert!(lit > 1000, "{name}: the ground and the outline drawn");
        if root.join("game").exists() {
            let folder = root.join("game/compare/area_lines");
            save_compared(
                &folder,
                &format!("{gpu:?}-{name}"),
                (width, height),
                (&software, &drawn),
            );
        }
        let (largest, mean, share) = difference(&software, &drawn, 8);
        eprintln!("{gpu:?} area lines {name}: max {largest}, mean {mean:.4}, {share:.5} past 8");
        found.push((name, (largest, mean, share)));
    }
    Some(found)
}

/// Asserts `gpu` draws the area effect's outline as software does, within the effects' bounds.
fn area_lines_agree(gpu: Gpu) {
    let Some(found) = area_lines(gpu) else { return };
    assert_eq!(found.len(), 2, "both cameras");
    for (name, (_, mean, share)) in found {
        assert!(mean < 0.05, "{name}: close on average: {mean}");
        assert!(share < 0.002, "{name}: few pixels apart: {share}");
    }
}

/// The area effect's outline through OpenGL against software. Skipped without OpenGL.
#[test]
fn opengl_draws_the_area_lines_as_software_does() {
    area_lines_agree(Gpu::OpenGl);
}

/// The same through Metal. Skipped without a Metal device.
#[test]
fn metal_draws_the_area_lines_as_software_does() {
    area_lines_agree(Gpu::Metal);
}

/// A wall piece (`bld_wall_04.cem`, untextured) drawn twice through software and `gpu` at
/// 320 × 240, in perspective and from above: once as it is and once tinted in the gate placer's
/// green (`view::model::tint_fog`, `DrawUnits_0050b9a4`'s fog on the record's colour), placed as
/// `crate::scene` places a unit. Software's tinted piece is greener than the plain one. For each
/// camera its name and the difference (largest, mean, share past 8); `None` without the user's
/// data or the GPU.
pub(crate) fn tints(gpu: Gpu) -> Option<Vec<(&'static str, Difference)>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = root.join("game/data/models/bld_wall_04.cem");
    if !path.exists() || device(gpu, 8, 8).is_none() {
        eprintln!("no game data or no {gpu:?}; skipping");
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    let (piece, _) = model::Model::parse(&bytes).ok()?;
    let (width, height) = (320u32, 240u32);
    let cameras = [
        ("perspective", view::scene::Camera::perspective((8.0, 8.0), 0.0, 1.0)),
        ("above", view::scene::Camera::top_down((8.0, 8.0, 0.0), 2.0)),
    ];
    let mut out = Vec::new();
    for (name, camera) in cameras {
        let sun = view::model::Sun::UNITS;
        let transform = camera.transform(width, height);
        let places = [(6.5f32, 8.0f32, None), (9.5, 8.0, Some(view::model::GATE_TINT))];
        let draw = |list: &mut render::command::List<'_, '_, '_>| {
            list.clear(0x0010_1010, 1.0);
            let mut indices = vec![0u16; view::model::MODEL_INDICES_MAX];
            for (x, y, tint) in places {
                let world = render::math::Matrix::translation(x, y, 0.0);
                let centre = world.apply(piece.centre());
                let depth = transform.world_view.apply([centre[0], centre[1], centre[2]])[2];
                let fog = tint.map(|c| view::model::tint_fog(c, depth));
                let dress = move |state| view::model::tinted(state, fog);
                let none = |_: &model::Model<'_>, _| None;
                let written = view::model::draw_model_tree_at(
                    &piece,
                    (&world, view::model::Pose::still(0), 0),
                    &transform,
                    (&none, [1.0; 3], 1.0),
                    (&sun, (&dress, &|_| {})),
                    list,
                    &mut indices,
                );
                assert!(written > 0, "the piece drawn");
            }
        };
        let (software, drawn) = both(gpu, (width, height), &draw);
        let drawn = drawn?;
        // The tinted piece's pixels lean green: on its half, green over red, summed.
        let lean = |from: u32, to: u32| -> i64 {
            let mut lean = 0i64;
            for y in 0..height {
                for x in from..to {
                    let p = software[(y * width + x) as usize];
                    if p & 0x00ff_ffff != 0x0010_1010 {
                        lean += i64::from(p >> 8 & 0xff) - i64::from(p >> 16 & 0xff);
                    }
                }
            }
            lean
        };
        let (plain, tinted) = (lean(0, width / 2), lean(width / 2, width));
        assert!(tinted > plain + 1000, "{name}: the tinted piece is greener: {plain}, {tinted}");
        let folder = root.join("game/compare/tints");
        save_compared(&folder, &format!("{gpu:?}-{name}"), (width, height), (&software, &drawn));
        let compared = difference(&software, &drawn, 8);
        eprintln!(
            "{gpu:?} tint {name}: max {}, mean {:.4}, {:.5} past 8",
            compared.0, compared.1, compared.2
        );
        out.push((name, compared));
    }
    Some(out)
}

/// Asserts `gpu` draws the tinted pieces as software does, within the models' bounds.
fn tints_agree(gpu: Gpu) {
    let Some(compared) = tints(gpu) else { return };
    for (name, (_, mean, share)) in compared {
        assert!(mean < 0.05, "the tint {name}: close on average: {mean}");
        assert!(share < 0.002, "the tint {name}: few pixels apart: {share}");
    }
}

/// The tinted wall pieces through OpenGL against software. Skipped without the user's data or
/// an OpenGL context.
#[test]
fn opengl_draws_the_tint_as_software_does() {
    tints_agree(Gpu::OpenGl);
}

/// The same through Metal. Skipped without the user's data or a Metal device.
#[test]
fn metal_draws_the_tint_as_software_does() {
    tints_agree(Gpu::Metal);
}

/// The scenario editor's terrain grid (`view::terrain_grid`), the one true line list the game
/// draws, over a ground quad through software and `gpu` at 320 × 240 in perspective and from
/// above. For each camera its name and the difference; `None` without the GPU.
pub(crate) fn terrain_grid(gpu: Gpu) -> Option<Vec<(&'static str, Difference)>> {
    use rts_engine::map::{Map, Storage, Tile, counts};
    device(gpu, 8, 8)?;
    let (tiles, vertices, visibility) = counts(32, 1);
    let (mut tile_storage, mut heights, mut counters) = (
        vec![Tile::default(); tiles as usize],
        vec![0.0; vertices as usize],
        vec![0; visibility as usize],
    );
    let storage =
        Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
    let map = Map::flat(16, 16, 1, 0, storage).expect("a small map");
    let cameras = [
        ("perspective", view::scene::Camera::perspective((16.0, 16.0), 0.3, 1.0)),
        ("above", view::scene::Camera::top_down((16.0, 16.0, 0.0), 1.0)),
    ];
    let (width, height) = (320u32, 240u32);
    let mut found = Vec::new();
    for (name, camera) in cameras {
        let (software, drawn) = both(gpu, (width, height), &|list| {
            list.clear(0x0040_4040, 1.0);
            // A triangle beside the grid, as `both` wants one in every frame.
            let corner = |x: f32, y: f32| Vertex {
                position: [x, y, 0.0],
                normal: [0.0, 0.0, 1.0],
                colour: 0xff20_6020,
                uv: [0.0, 0.0],
            };
            let open = State { cull: Cull::None, ..State::USUAL };
            let transform = camera.transform(width, height);
            let triangle = [corner(14.0, 14.0), corner(18.0, 14.0), corner(14.0, 18.0)];
            list.draw_triangles(&open, &transform, &triangle, &[0, 1, 2], None);
            let mut points =
                vec![render::raster::Point2 { x: 0.0, y: 0.0, z: 0.0, colour: 0 }; 4096];
            let drawn = view::terrain_grid::draw(&map, (&camera, 0.0), list, &mut points);
            assert!(drawn > 100, "the grid drawn: {drawn}");
        });
        let drawn = drawn?;
        assert_eq!(software.len(), (width * height) as usize, "a whole frame");
        assert_eq!(drawn.len(), software.len(), "the same frame from the GPU");
        let red = software.iter().filter(|p| **p & 0x00ff_ffff == 0x00ff_0000).count();
        assert!(red > 500, "{name}: red lines: {red}");
        let (largest, mean, share) = difference(&software, &drawn, 8);
        eprintln!("{gpu:?} terrain grid {name}: max {largest}, mean {mean:.4}, {share:.5} past 8");
        found.push((name, (largest, mean, share)));
    }
    Some(found)
}

/// Asserts `gpu` draws the grid's lines as software does, pixel for pixel.
fn terrain_grid_agrees(gpu: Gpu) {
    let Some(found) = terrain_grid(gpu) else { return };
    assert_eq!(found.len(), 2, "both cameras");
    for (name, (_, mean, share)) in found {
        assert!(mean < 0.05, "{name}: close on average: {mean}");
        assert!(share < 0.002, "{name}: few pixels apart: {share}");
    }
}

/// The editor's grid through OpenGL against software. Skipped without OpenGL.
#[test]
fn opengl_draws_the_terrain_grid_as_software_does() {
    terrain_grid_agrees(Gpu::OpenGl);
}

/// The same through Metal. Skipped without a Metal device.
#[test]
fn metal_draws_the_terrain_grid_as_software_does() {
    terrain_grid_agrees(Gpu::Metal);
}

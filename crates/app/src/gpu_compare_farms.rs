//! The user's farm (`crate::farms`) and a moving effect's emitters (`view::effects`) over a
//! hill, and textures drawn with a graphic's mip bias, through the GPU backends against software.

use crate::opengl::tests::{Difference, Gpu, both, device, difference, save_compared};
use render::raster::{Cull, State, Texture, Vertex};
use rts_engine::map::{Map, Storage, Tile, counts};
use view::effects::{Effects, Emitter, Particle, Spawn};

/// The Farm's class, and the record whose two burning emitters fall and bounce (118, "Fire
/// Trail", its smoke and its fire).
const FARM: u16 = 42;
const DEBRIS: u16 = 118;

/// A 32-tile map rising and falling along both axes, handed to `show`.
fn with_hills<R>(show: impl FnOnce(&Map<'_>) -> R) -> R {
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
            #[allow(clippy::cast_precision_loss, reason = "a small map")]
            let (fx, fy) = (x as f32 * 0.7, y as f32 * 0.9);
            assert!(map.restore_height(y * (side + 1) + x, 0.4 + 0.3 * (fx.sin() + fy.cos())));
        }
    }
    show(&map)
}

/// Two farms on the hill, one in sight and one remembered, their stalks `milliseconds` into
/// their swing, and a death's debris as long after it, through software and `gpu` at 320 × 240.
/// `None` without the user's files or the GPU.
fn farms(gpu: Gpu, milliseconds: u32) -> Option<Difference> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join("game/data/db/dbgfxeffects.dat").exists() || device(gpu, 8, 8).is_none() {
        eprintln!("no game data or no {gpu:?}; skipping");
        return None;
    }
    let mut farms = crate::farms::Farms::load(&root, &crate::scene::Drops::default());
    let look = farms.look(FARM).expect("the Farm is a farm");
    let mut sway = view::farm::Sway::default();
    let library = crate::effects::Library::load(&root);
    let kinds = library.kinds();
    let mut particles = [Particle::default(); 256];
    let mut emitters = [Emitter::default(); 16];
    let mut effects = Effects::new(&mut particles, &mut emitters);
    let (at, velocity) = ([8.0, 11.5, 1.5], [0.6, 0.3, 1.0]);
    effects.spawn(kinds, Spawn { kind: DEBRIS, at, velocity, scale: 1.0, seed: 7 });
    with_hills(|map| {
        let ground =
            |x: f32, y: f32| Some((map.height_at(x, y)?, view::slope::mesh_normal(map, x, y)?));
        for _ in 0..milliseconds / 50 {
            sway.step(&look, 50.0);
            effects.update(kinds, 50.0, &ground);
        }
        let live = view::farm::Farm { corner: (5, 5), size: 4, built: true };
        farms.build(map, (FARM, &live), sway, false);
        let kept = view::farm::Farm { corner: (10, 6), size: 4, built: true };
        farms.build(map, (FARM, &kept), sway, true);
    });
    let count = effects.counts().particles as usize;
    assert!(count > 0, "the debris burns as it goes");
    let drawn = &particles[..count];
    let camera = view::scene::Camera::perspective((9.0, 8.0), 0.0, 1.0);
    let sun = view::model::Sun { fog: camera.fog(), ..view::model::Sun::UNITS };
    let (width, height) = (320u32, 240u32);
    let (software, hardware) = both(gpu, (width, height), &|list| {
        list.clear(0x0010_1820, 1.0);
        assert!(farms.draw(&camera, &sun, list) > 100, "two farms");
        let mut quads = (vec![Vertex::default(); 2048], vec![0u16; 3072]);
        let texture = |record: u16, frame: u32| library.texture(record, frame);
        let scratch = (&mut quads.0[..], &mut quads.1[..]);
        assert!(view::effects::draw((drawn, None), (kinds, &texture), &camera, list, scratch) > 0);
    });
    let hardware = hardware?;
    let folder = root.join("game/compare/farms");
    let name = format!("{gpu:?}-{milliseconds}");
    save_compared(&folder, &name, (width, height), (&software, &hardware));
    let compared = difference(&software, &hardware, 8);
    eprintln!("{name}: max {}, mean {:.4}, {:.5} past 8", compared.0, compared.1, compared.2);
    Some(compared)
}

/// Asserts `gpu` draws them as software does, within the effects' bounds, before the stalks'
/// first step and well into their swing.
fn farms_agree(gpu: Gpu) {
    // Mesa's llvmpipe (Linux, 2026-12-21) rounds a few more pixels by a level or two: max 2,
    // mean 0.06 at 50 ms.
    let mean_max = if gpu == Gpu::OpenGl && crate::opengl::tests::llvmpipe() { 0.1 } else { 0.05 };
    for milliseconds in [50, 1_200] {
        let Some((_, mean, share)) = farms(gpu, milliseconds) else { return };
        assert!(mean < mean_max, "{milliseconds}: close on average: {mean}");
        assert!(share < 0.002, "{milliseconds}: few pixels apart: {share}");
    }
}

/// The farms through OpenGL against software. Skipped without OpenGL.
#[test]
fn opengl_draws_the_farms_as_software_does() {
    farms_agree(Gpu::OpenGl);
}

/// The same through Metal. Skipped without a Metal device.
#[test]
fn metal_draws_the_farms_as_software_does() {
    farms_agree(Gpu::Metal);
}

/// Squares facing the eye under a texture whose levels are each one grey, drawn at 3 texels a
/// pixel (`level 1.58`) under each bias a graphic gives: the level picked, or the blend of two,
/// is the grey each square comes out, the same through `gpu` as through software.
fn biases_agree(gpu: Gpu) {
    const BIASES: [f32; 4] = [0.0, -0.5, -0.75, -1.0];
    let (whole, half) = (vec![0xff20_2020u32; 64 * 64], vec![0xff60_6060u32; 32 * 32]);
    let (quarter, eighth) = (vec![0xffa0_a0a0u32; 16 * 16], vec![0xffe0_e0e0u32; 8 * 8]);
    let level = |side: u32, texels| Texture { width: side, height: side, texels, levels: &[] };
    let levels = [level(32, &half[..]), level(16, &quarter[..]), level(8, &eighth[..])];
    let texture = Texture { levels: &levels, ..level(64, &whole[..]) };
    let camera = view::scene::Camera::top_down((8.0, 8.0, 0.0), 1.0);
    let (width, height) = (320u32, 240u32);
    let transform = camera.transform(width, height);
    let project = |x: f32| {
        let clip = transform.projection.apply({
            let v = transform.world_view.apply([x, 8.0, 0.0]);
            [v[0], v[1], v[2]]
        });
        clip[0] / clip[3] * 160.0
    };
    // The squares are 2 tiles across: as many turns of the texture as make 3 texels a pixel.
    let turns = (project(2.0) - project(0.0)).abs() * 3.0 / 64.0;
    for trilinear in [false, true] {
        let (software, hardware) = both(gpu, (width, height), &|list| {
            list.clear(0, 1.0);
            list.blend_levels(trilinear);
            for (n, bias) in (0u8..).zip(BIASES) {
                let x = 3.0 + f32::from(n) * 2.5;
                let corner = |dx: f32, dy: f32| Vertex {
                    position: [x + dx * 2.0, 7.0 + dy * 2.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    colour: 0xffff_ffff,
                    uv: [dx * turns, dy * turns],
                };
                let square =
                    [corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0), corner(1.0, 1.0)];
                let open = State { cull: Cull::None, mip: true, ..State::USUAL };
                let state = view::model::sharpened(open, bias);
                list.draw_triangles(
                    &state,
                    &transform,
                    &square,
                    &[0, 1, 2, 2, 1, 3],
                    Some(&texture),
                );
            }
        });
        let Some(hardware) = hardware else { return };
        let greys: std::collections::BTreeSet<u32> =
            software.iter().map(|p| p & 0xff).filter(|g| *g > 0).collect();
        assert!(greys.len() >= if trilinear { 4 } else { 2 }, "{trilinear}: {greys:?}");
        let (largest, mean, share) = difference(&software, &hardware, 8);
        eprintln!("{gpu:?} trilinear {trilinear}: max {largest}, mean {mean:.4}, {share:.5}");
        assert!(mean < 0.05, "{trilinear}: close on average: {mean}");
        assert!(share < 0.002, "{trilinear}: few pixels apart: {share}");
    }
}

/// The graphics' mip biases through OpenGL against software. Skipped without OpenGL.
#[test]
fn opengl_biases_levels_as_software_does() {
    if device(Gpu::OpenGl, 8, 8).is_some() {
        biases_agree(Gpu::OpenGl);
    }
}

/// The same through Metal. Skipped without a Metal device.
#[test]
fn metal_biases_levels_as_software_does() {
    if device(Gpu::Metal, 8, 8).is_some() {
        biases_agree(Gpu::Metal);
    }
}

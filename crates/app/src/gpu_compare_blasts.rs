//! The explosions, the pulse wave, the linear projectiles and the fire trails
//! (`view::blasts`, `view::effects`, `view::unit_effects`) from the user's records, through the
//! GPU backends against software.

use crate::effects::Library;
use crate::opengl::tests::{Difference, Gpu, both, device, difference, save_compared};
use render::raster::{Cull, State, Vertex};
use view::effects::{Effects, Emitter, Kind, Particle, Spawn};
use view::model_effects::Look;
use view::unit_effects::{Attached, Now};

/// The user's records shown: the nuclear explosion, the Furies' blast wave, the Ion Pulse
/// Cannon's shot and the flame's trail, with where each is made and the line it flies.
const SHOWN: [(u16, [f32; 3], [f32; 3]); 4] = [
    (64, [8.0, 9.0, 0.0], [0.0; 3]),
    (203, [4.5, 6.5, 0.3], [0.0; 3]),
    (156, [5.0, 4.0, 1.0], [6.0, 0.0, 0.0]),
    (22, [11.0, 6.0, 1.0], [0.0; 3]),
];
/// The Ion Pulse Cannon's wave on a unit.
const PULSE: u16 = 157;

/// A flat ground quad 24 tiles across, its corners coloured.
fn ground() -> [Vertex; 4] {
    let at = |x: f32, y: f32, colour: u32| Vertex {
        position: [x, y, 0.0],
        normal: [0.0, 0.0, 1.0],
        colour,
        uv: [0.0, 0.0],
    };
    [
        at(-4.0, -4.0, 0xff30_6020),
        at(20.0, -4.0, 0xff80_7040),
        at(-4.0, 20.0, 0xff20_4080),
        at(20.0, 20.0, 0xffc0_c0a0),
    ]
}

/// Draws each effect of [`SHOWN`] and the pulse wave, `milliseconds` old, over the ground through
/// software and `gpu` at 320 × 240. `None` without the user's files or the GPU.
fn blasts(gpu: Gpu, milliseconds: f32) -> Option<Difference> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join("game/data/db/dbgfxeffects.dat").exists() || device(gpu, 8, 8).is_none() {
        eprintln!("no game data or no {gpu:?}; skipping");
        return None;
    }
    let library = Library::load(&root);
    let kinds = library.kinds();
    let mut particles = [Particle::default(); 16];
    let mut emitters = [Emitter::default(); 4];
    let mut effects = Effects::new(&mut particles, &mut emitters);
    for (kind, at, velocity) in SHOWN {
        effects.spawn(kinds, Spawn { kind, at, velocity, scale: 1.0, seed: 7 });
    }
    effects.update(kinds, milliseconds, &|_, _| Some((0.0, [0.0, 0.0, 1.0])));
    let count = effects.counts().particles as usize;
    assert_eq!(count, SHOWN.len(), "every one made and alive");
    let Some(Kind::Model(wave)) = kinds.get(usize::from(PULSE)) else { panic!("a pulse wave") };
    let Look::OnUnit(look) = wave.look else { panic!("on its unit") };
    let now = Now { place: [8.0, 4.0, 0.1], hit_points: 100 };
    let pulse = Attached::new(PULSE, &look, (7, now), view::orbitals::Spinners::NONE);
    let camera = view::scene::Camera::perspective((8.0, 8.0), 0.0, 1.0);
    let sun = view::model::Sun { fog: camera.fog(), ..view::model::Sun::UNITS };
    let (width, height) = (320u32, 240u32);
    let drawn = &particles[..count];
    let (software, hardware) = both(gpu, (width, height), &|list| {
        list.clear(0x0010_1820, 1.0);
        let transform = camera.transform(width, height);
        let open = State { cull: Cull::None, ..State::USUAL };
        list.draw_triangles(&open, &transform, &ground(), &[0, 1, 2, 2, 1, 3], None);
        let mut indices = vec![0u16; view::model::MODEL_INDICES_MAX];
        let mut quads = (vec![Vertex::default(); 64], vec![0u16; 96]);
        let texture = |record: u16, frame: u32| library.texture(record, frame);
        let scratch = (&mut quads.0[..], &mut quads.1[..]);
        assert_eq!(
            view::effects::draw((drawn, None), (kinds, &texture), &camera, list, scratch),
            2
        );
        let shape = |record: u16| library.shape(record);
        let beams = (drawn, &[][..], None);
        let wave =
            view::model_effects::draw(beams, kinds, &shape, &camera, &sun, list, &mut indices);
        assert!(wave > 0, "the blast wave drawn");
        let smoke = |record: u16| library.smoke(record);
        let blast = view::blasts::draw(drawn, kinds, &smoke, (&camera, &sun), list, &mut indices);
        assert!(blast > 2, "the smoke and the flash drawn");
        let picture = |record: u16| library.picture(record);
        let pulses = view::unit_effects::draw_pulses(&[pulse], (kinds, &picture), &camera, list);
        assert_eq!(pulses, 1, "the pulse wave drawn");
    });
    let hardware = hardware?;
    let folder = root.join("game/compare/blasts");
    let name = format!("{gpu:?}-{milliseconds}");
    save_compared(&folder, &name, (width, height), (&software, &hardware));
    let compared = difference(&software, &hardware, 8);
    eprintln!("{name}: max {}, mean {:.4}, {:.5} past 8", compared.0, compared.1, compared.2);
    Some(compared)
}

/// Asserts `gpu` draws them as software does, within the effects' bounds, early and late in the
/// flash.
fn blasts_agree(gpu: Gpu) {
    for milliseconds in [100.0, 400.0] {
        let Some((_, mean, share)) = blasts(gpu, milliseconds) else { return };
        assert!(mean < 0.05, "{milliseconds}: close on average: {mean}");
        assert!(share < 0.002, "{milliseconds}: few pixels apart: {share}");
    }
}

/// The explosions through OpenGL against software. Skipped without OpenGL.
#[test]
fn opengl_draws_the_blasts_as_software_does() {
    blasts_agree(Gpu::OpenGl);
}

/// The same through Metal. Skipped without a Metal device.
#[test]
fn metal_draws_the_blasts_as_software_does() {
    blasts_agree(Gpu::Metal);
}

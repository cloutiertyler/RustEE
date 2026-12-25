//! Falling buildings (`World::collapse_pitch`, `notes/rendering.md` 10.6.5), tipped back and sunk
//! into the ground as the running game draws them, through the GPU backends against software.

use crate::opengl::tests::{Difference, Gpu, device, difference, save_compared};
use crate::scene;
use game::command::{Action, Command};

/// The buildings felled, in a row across the view.
const FELLED_MAX: usize = 4;
const SIZE: (u32, u32) = (480, 360);

/// Fells buildings of the person's in the flat world of `path` and steps it `ticks` ticks: what
/// the view draws of them, at least two, each tipped and sunk.
fn felled(
    root: &std::path::Path,
    (path, ticks): (&str, u32),
) -> (scene::Units, Vec<scene::Placed>) {
    let mut simulation = crate::sim::Sim::from_path(root, path).unwrap();
    let mut world = simulation.world().unwrap();
    // The flat map has one player, whose game would be won, and stand still, at its first tick.
    world.set_conquest(false);
    let falls = |class: &u16| {
        world.class(*class).is_some_and(|c| {
            c.present && game::units::is_building(c) && (2..=4).contains(&c.tile_size)
        })
    };
    let classes: Vec<u16> = (0..1024u16).filter(falls).take(FELLED_MAX).collect();
    let units = scene::Units::from_path_with(root, path, &classes).unwrap();
    let mut ids = Vec::new();
    for (n, class) in (0u16..).zip(classes) {
        // A tile's centre, as a building's shake never takes it off its tile.
        let at = 60.5 + f32::from(n) * 4.0;
        ids.extend(world.spawn(1, class, at, 125.0 - at, None).ok());
    }
    for (sequence, unit) in (0u32..).zip(&ids) {
        let action = Action::Delete { unit: *unit };
        let command = Command { tick: world.tick(), player: 1, sequence, action };
        world.submit(command).unwrap();
    }
    (0..ticks).for_each(|_| world.step());
    let mut placed = Vec::new();
    let memory = scene::Remembered::default();
    scene::live(&units, &world, (1, &memory, 0), &mut placed);
    // The last Town Center or Capitol is not deleted.
    let fell = |id: &u32| world.unit(*id).is_some_and(|u| !u.alive);
    placed.retain(|p| ids.contains(&p.unit) && fell(&p.unit));
    assert!(placed.len() >= 2, "buildings fall");
    for fallen in &placed {
        assert!(fallen.lift < 0.0, "sunk into the ground");
        assert!(fallen.rotation[7] > 0.0 && fallen.rotation[8] < 1.0, "tipped back");
    }
    (units, placed)
}

/// Buildings `ticks` ticks into their fall through software and `gpu`, from above and in
/// perspective; none without the user's files or the GPU.
fn falls(gpu: Gpu, ticks: u32) -> Vec<Difference> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join("game/data/db/dbobjects.dat").exists() || device(gpu, 8, 8).is_none() {
        eprintln!("no game data or no {gpu:?}; skipping");
        return Vec::new();
    }
    // A file of its own for each backend's test, which run side by side.
    let path = crate::gallery::flat_map(if gpu == Gpu::Metal { 62 } else { 60 }).unwrap();
    let (units, placed) = felled(&root, (&path, ticks));
    let mut world = scene::World::load(&root, &path).unwrap();
    let colours = world.colours.clone();
    let map = world.map().unwrap();
    let models = scene::models_of(&units);
    let levels = scene::image_level_textures(&units);
    let images = scene::textures_of(&units, &levels);
    let shown =
        scene::Models { placed: &placed, ..scene::Models::of(&models, &images, Some(&units)) };
    let cameras = [
        ("top-down", view::scene::Camera::top_down((66.0, 58.0, 0.0), 1.5)),
        ("perspective", view::scene::Camera::perspective((66.0, 58.0), 0.0, 1.0)),
    ];
    let mut found = Vec::new();
    for (name, camera) in cameras {
        let draw = |on_gpu: bool, shown: &scene::Models<'_>| {
            let mut frame = scene::Frame::new(SIZE.0, SIZE.1);
            if on_gpu {
                frame.use_gpu(device(gpu, SIZE.0, SIZE.1).unwrap());
            }
            let mut pixels = vec![0u32; (SIZE.0 * SIZE.1) as usize];
            frame.draw(&map, (&colours, &[]), (&[], Some(shown)), &camera, SIZE, &mut pixels);
            assert_eq!(frame.read(&mut pixels), on_gpu, "the GPU's frame is read back");
            pixels
        };
        let (software, hardware) = (draw(false, &shown), draw(true, &shown));
        // The same buildings sunk but upright: the tilt is in the picture.
        let upright: Vec<scene::Placed> = placed
            .iter()
            .map(|p| scene::Placed { rotation: view::model::yaw_rotation(0.0), ..*p })
            .collect();
        let standing = draw(false, &scene::Models { placed: &upright, ..shown });
        assert!(difference(&software, &standing, 8).2 > 0.001, "{name}: the tilt shows");
        let name = format!("{gpu:?}-{name}-{ticks}");
        let folder = root.join("game/compare/falls");
        save_compared(&folder, &name, SIZE, (&software, &hardware));
        let compared = difference(&software, &hardware, 8);
        eprintln!("{name}: max {}, mean {:.4}, {:.5} past 8", compared.0, compared.1, compared.2);
        found.push(compared);
    }
    found
}

/// Asserts `gpu` draws falling buildings as software does, within the effects' bounds, early and
/// well into the fall.
fn falls_agree(gpu: Gpu) {
    for ticks in [10, 60] {
        for (_, mean, share) in falls(gpu, ticks) {
            assert!(mean < 0.05, "{ticks}: close on average: {mean}");
            assert!(share < 0.002, "{ticks}: few pixels apart: {share}");
        }
    }
}

/// The falling buildings through OpenGL against software. Skipped without OpenGL.
#[test]
fn opengl_draws_falling_buildings_as_software_does() {
    falls_agree(Gpu::OpenGl);
}

/// The same through Metal. Skipped without a Metal device.
#[test]
fn metal_draws_falling_buildings_as_software_does() {
    falls_agree(Gpu::Metal);
}

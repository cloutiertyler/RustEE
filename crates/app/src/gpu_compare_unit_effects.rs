//! The effects on units (`view::unit_effects`) through the GPU backends against software, and
//! the user's models' spinning parts (`view::orbitals`).

use crate::opengl::tests::{Difference, Gpu, both, device, difference, save_compared};
use render::raster::{Cull, State, Vertex};
use view::effects::Kind;
use view::model_effects::{Look, ModelKind};
use view::orbitals::Spinners;
use view::unit_effects::{Attached, Now, Sort, UnitLook};

/// A flat ground quad 24 tiles across, its corners coloured.
fn ground(x: f32, y: f32) -> [Vertex; 4] {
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

/// The records as the user's table has them: 153 (the Shield Battery's, 0.5 across), 190 (the
/// Nano Virus, 0.35) and 41 (the hurricane, 8 across), each still.
fn kinds() -> Vec<Kind> {
    let mut kinds = vec![Kind::None; 200];
    let kind = |sort, radius, lifetime, reals| ModelKind {
        graphic: 0,
        radius_start: radius,
        radius,
        lifetime_milliseconds: lifetime,
        height: 1.0,
        alpha_above: 0,
        look: Look::OnUnit(UnitLook::read(sort, reals, None, [0, 0])),
    };
    let shield = [0.00025, 0.05, 0.25, 0.01, 0.4, 0.9];
    kinds[153] = Kind::Model(kind(Sort::Shield, 1.5, 1_000_000, shield));
    kinds[190] = Kind::Model(kind(Sort::Virus, 1.2, 90_000, [0.00005, 0.0, 0.0, 0.0, 0.0, 0.0]));
    kinds[41] = Kind::Model(kind(Sort::Hurricane, 1.0, 30_000, [0.0; 6]));
    kinds
}

/// A picture's width, height and texels.
type Picture = (u32, u32, Vec<u32>);

/// Reads a model and its texture from the user's files.
fn load(root: &std::path::Path, name: &str) -> Option<(Vec<u8>, Picture)> {
    let bytes = std::fs::read(root.join(format!("game/data/models/{name}.cem"))).ok()?;
    let picture = crate::scene::picture(&root.join(format!("game/data/textures/{name}t.sst")))?;
    Some((bytes, picture))
}

/// The shield, the virus and a hurricane over a ground quad, through software and `gpu` at
/// 320 × 240 in perspective and from above, each stepped a while so the scrolls and spinners
/// have moved. For each camera its name and the difference; `None` without the user's models or
/// the GPU.
pub(crate) fn unit_effects(gpu: Gpu) -> Option<Vec<(&'static str, Difference)>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join("game/data/models/amb_hurricane.cem").exists() || device(gpu, 8, 8).is_none() {
        eprintln!("no game data or no {gpu:?}; skipping");
        return None;
    }
    let (shield_bytes, shield_picture) = load(&root, "fx_shieldbattery_12")?;
    let (virus_bytes, virus_picture) = load(&root, "fx_nanovirus_12")?;
    let (storm_bytes, storm_picture) = load(&root, "amb_hurricane")?;
    let (shield, _) = model::Model::parse(&shield_bytes).ok()?;
    let (virus, _) = model::Model::parse(&virus_bytes).ok()?;
    let (storm, _) = model::Model::parse(&storm_bytes).ok()?;
    fn texture((width, height, texels): &Picture) -> render::raster::Texture<'_> {
        render::raster::Texture { width: *width, height: *height, texels, levels: &[] }
    }
    let kinds = kinds();
    let at = |x, y| Now { place: [x, y, 0.3], hit_points: 100 };
    let mut effects = Vec::new();
    for (record, model, place) in
        [(153u16, &shield, at(6.5, 8.0)), (190, &virus, at(9.5, 9.0)), (41, &storm, at(8.0, 5.5))]
    {
        let Kind::Model(kind) = kinds[usize::from(record)] else { return None };
        let Look::OnUnit(look) = kind.look else { return None };
        let mut effect = Attached::new(record, &look, (7, place), Spinners::of(model));
        for _ in 0..20 {
            effect.step(&kind, &look, 100.0, Some(place));
        }
        effects.push(effect);
    }
    let shape = |record: u16| match record {
        153 => Some((shield, Some(texture(&shield_picture)))),
        190 => Some((virus, Some(texture(&virus_picture)))),
        41 => Some((storm, Some(texture(&storm_picture)))),
        _ => None,
    };
    let cameras = [
        ("perspective", view::scene::Camera::perspective((8.0, 8.0), 0.0, 1.0)),
        ("above", view::scene::Camera::top_down((8.0, 8.0, 0.0), 2.0)),
    ];
    let (width, height) = (320u32, 240u32);
    let mut found = Vec::new();
    for (name, camera) in cameras {
        let sun = view::model::Sun::UNITS;
        let (software, drawn) = both(gpu, (width, height), &|list| {
            list.clear(0x0010_1820, 1.0);
            let transform = camera.transform(width, height);
            let open = State { cull: Cull::None, ..State::USUAL };
            list.draw_triangles(&open, &transform, &ground(8.0, 8.0), &[0, 1, 2, 2, 1, 3], None);
            let mut indices = vec![0u16; view::model::MODEL_INDICES_MAX];
            let written = view::unit_effects::draw(
                &effects,
                &kinds,
                &shape,
                (&camera, &sun),
                list,
                &mut indices,
            );
            assert!(written > 0, "the effects drawn");
        });
        let drawn = drawn?;
        let lit = software.iter().filter(|p| **p & 0x00ff_ffff != 0x0010_1820).count();
        assert!(lit > 1000, "{name}: the ground and the effects drawn");
        let folder = root.join("game/compare/unit_effects");
        save_compared(&folder, &format!("{gpu:?}-{name}"), (width, height), (&software, &drawn));
        let compared = difference(&software, &drawn, 8);
        eprintln!(
            "{gpu:?} unit effects {name}: max {}, mean {:.4}, {:.5} past 8",
            compared.0, compared.1, compared.2
        );
        found.push((name, compared));
    }
    Some(found)
}

/// Asserts `gpu` draws the effects on units as software does, within the effects' bounds.
fn unit_effects_agree(gpu: Gpu) {
    let Some(found) = unit_effects(gpu) else { return };
    assert_eq!(found.len(), 2, "both cameras");
    for (name, (_, mean, share)) in found {
        assert!(mean < 0.05, "{name}: close on average: {mean}");
        assert!(share < 0.002, "{name}: few pixels apart: {share}");
    }
}

/// The effects on units through OpenGL against software. Skipped without OpenGL.
#[test]
fn opengl_draws_the_unit_effects_as_software_does() {
    unit_effects_agree(Gpu::OpenGl);
}

/// The same through Metal. Skipped without a Metal device.
#[test]
fn metal_draws_the_unit_effects_as_software_does() {
    unit_effects_agree(Gpu::Metal);
}

/// The user's models' spinning parts as `CollectParts` (004d1ad4) finds them: the hurricane's
/// funnel spins, and so does the building flag of the goal marks (`orbital_cw_90_1`, 90 degrees
/// a second clockwise). Skipped without the user's models.
#[test]
fn the_hurricane_and_the_flags_have_spinning_parts() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../game/data/models");
    let Ok(storm_bytes) = std::fs::read(root.join("amb_hurricane.cem")) else { return };
    let (storm, _) = model::Model::parse(&storm_bytes).expect("the hurricane parses");
    let spinners = Spinners::of(&storm);
    assert!(spinners.count() > 0, "the funnel spins");
    let flag_bytes = std::fs::read(root.join("flag_building.cem")).expect("the flag");
    let (flag, _) = model::Model::parse(&flag_bytes).expect("the flag parses");
    let mut flag_spinners = Spinners::of(&flag);
    assert_eq!(flag_spinners.count(), 1, "one spinner");
    flag_spinners.step(1.0);
    let spun = (0..flag.children)
        .map(|i| flag.child(i))
        .find_map(|child| flag_spinners.angle_of(&flag, &child));
    let quarter = -std::f32::consts::FRAC_PI_2;
    assert!(spun.is_some_and(|a| (a - quarter).abs() < 1.0e-4), "a quarter turn: {spun:?}");
}

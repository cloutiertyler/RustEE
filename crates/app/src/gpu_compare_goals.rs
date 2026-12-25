//! The selection's goal marks (`view::goal_marks`) through the GPU backends against software.

use crate::opengl::tests::{Difference, Gpu, both, device, difference, save_compared};
use render::raster::{Cull, State, Vertex};
use view::effects::Kind;
use view::goal_marks::Icon;
use view::model_effects::{IconLook, Look, ModelKind};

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

/// Records 210 (solid, the building's flag) and 98 (made to glow, the waypoint) as the marks
/// read them, each three frames of 275 ms.
fn kinds() -> Vec<Kind> {
    let mut kinds = vec![Kind::None; 211];
    let look = |solid| IconLook {
        solid,
        step: 0.1,
        opacity: 1.0,
        offset: [0.0; 3],
        first_frame: 0,
        frames: 3,
        frame_milliseconds: 275,
    };
    let kind = |solid, radius| ModelKind {
        graphic: 0,
        radius_start: radius,
        radius,
        lifetime_milliseconds: 0,
        height: 1.0,
        alpha_above: 0,
        look: Look::Icon(look(solid)),
    };
    kinds[210] = Kind::Model(kind(true, 1.0));
    kinds[98] = Kind::Model(kind(false, 0.6));
    kinds
}

/// Two building flags (one between frames), a glowing waypoint and two marching lines over a
/// ground quad, through software and `gpu` at 320 × 240 in perspective and from above. For each
/// camera its name and the difference; `None` without the user's models or the GPU.
pub(crate) fn goal_marks(gpu: Gpu) -> Option<Vec<(&'static str, Difference)>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let models = root.join("game/data/models");
    if !models.join("flag_building.cem").exists() || device(gpu, 8, 8).is_none() {
        eprintln!("no game data or no {gpu:?}; skipping");
        return None;
    }
    let flag_bytes = std::fs::read(models.join("flag_building.cem")).ok()?;
    let waypoint_bytes = std::fs::read(models.join("waypoint.cem")).ok()?;
    let (flag, _) = model::Model::parse(&flag_bytes).ok()?;
    let (waypoint, _) = model::Model::parse(&waypoint_bytes).ok()?;
    let picture = crate::scene::picture(&root.join("game/data/textures/flag_buildingt.sst"));
    let (tw, th, texels) = picture?;
    let texture = render::raster::Texture { width: tw, height: th, texels: &texels, levels: &[] };
    let kinds = kinds();
    let Kind::Model(flag_kind) = kinds[210] else { return None };
    let Look::Icon(flag_look) = flag_kind.look else { return None };
    let mut icons = [
        Icon::new(210, &flag_look, [6.5, 8.0, 0.02]),
        Icon::new(210, &flag_look, [9.5, 9.0, 0.02]),
        Icon::new(98, &flag_look, [8.0, 6.0, 0.02]),
    ];
    icons[1].step(&flag_kind, &flag_look, 120.0);
    icons[2].step(&flag_kind, &flag_look, 0.0);
    let lines = [([5.0, 5.0, 0.0], [6.5, 8.0, 0.02]), ([6.5, 8.0, 0.02], [9.5, 9.0, 0.02])];
    let shape = |record: u16| match record {
        210 => Some((flag, Some(texture))),
        98 => Some((waypoint, None)),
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
            let mut points =
                vec![render::raster::Point2 { x: 0.0, y: 0.0, z: 0.0, colour: 0 }; 1 << 14];
            let drawn = view::goal_marks::draw_lines((&lines, 127), &camera, list, &mut points);
            assert_eq!(drawn, 2, "both lines");
            let mut indices = vec![0u16; view::model::MODEL_INDICES_MAX];
            let written = view::goal_marks::draw_icons(
                &icons,
                &kinds,
                &shape,
                (&camera, &sun),
                list,
                &mut indices,
            );
            assert!(written > 0, "the icons drawn");
        });
        let drawn = drawn?;
        let lit = software.iter().filter(|p| **p & 0x00ff_ffff != 0x0010_1820).count();
        assert!(lit > 1000, "{name}: the ground and the marks drawn");
        let folder = root.join("game/compare/goal_marks");
        save_compared(&folder, &format!("{gpu:?}-{name}"), (width, height), (&software, &drawn));
        let compared = difference(&software, &drawn, 8);
        eprintln!(
            "{gpu:?} goal marks {name}: max {}, mean {:.4}, {:.5} past 8",
            compared.0, compared.1, compared.2
        );
        found.push((name, compared));
    }
    Some(found)
}

/// Asserts `gpu` draws the goal marks as software does, within the effects' bounds.
fn goal_marks_agree(gpu: Gpu) {
    let Some(found) = goal_marks(gpu) else { return };
    assert_eq!(found.len(), 2, "both cameras");
    for (name, (_, mean, share)) in found {
        assert!(mean < 0.05, "{name}: close on average: {mean}");
        assert!(share < 0.002, "{name}: few pixels apart: {share}");
    }
}

/// The goal marks through OpenGL against software. Skipped without OpenGL.
#[test]
fn opengl_draws_the_goal_marks_as_software_does() {
    goal_marks_agree(Gpu::OpenGl);
}

/// The same through Metal. Skipped without a Metal device.
#[test]
fn metal_draws_the_goal_marks_as_software_does() {
    goal_marks_agree(Gpu::Metal);
}

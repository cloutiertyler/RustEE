//! Draws models from the user's install (`game/data/models`, git-ignored), if present, through
//! the software rasterizer: every model's first frame at its first level of detail, untextured,
//! seen by the top-down camera, must draw without a panic, and drawing it twice must write the
//! same pixels. Nothing is saved.

use render::command::{Command, Pools};
use render::math::Matrix;
use render::raster::{Target, Transform, Vertex};
use std::fs;
use std::path::PathBuf;
use view::model::{MODEL_INDICES_MAX, MODEL_VERTICES_MAX, Sun, draw_model};
use view::scene::Camera;

#[test]
fn every_model_draws_deterministically() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/models");
    let Ok(entries) = fs::read_dir(&folder) else {
        eprintln!("no game/data/models; skipping");
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "cem"))
        .collect();
    files.sort();
    let camera = Camera::top_down((0.0, 0.0, 0.0), 0.5);
    let projection = render::math::orthographic(2.0 * camera.half_width, 0.75, 1.0, 400.0);
    let transform = Transform { world_view: camera.view(), projection };
    let (width, height) = (160u32, 120u32);
    let (mut vertices, mut indices) =
        (vec![Vertex::default(); MODEL_VERTICES_MAX], vec![0u16; MODEL_INDICES_MAX]);
    let mut pool_indices = vec![0u16; MODEL_INDICES_MAX];
    let mut commands = vec![Command::Clear { colour: 0, depth: 1.0 }; 1024];
    let (mut drawn, mut visible) = (0u32, 0u32);
    for path in &files {
        let bytes = fs::read(path).unwrap();
        let (model, _) = model::Model::parse(&bytes).unwrap();
        if model.frames == 0 {
            continue;
        }
        let mut draw = || {
            let (mut colour, mut depth) =
                (vec![0u32; (width * height) as usize], vec![1.0f32; (width * height) as usize]);
            let mut target = Target::new(width, height, &mut colour, &mut depth);
            let pools = Pools {
                commands: &mut commands,
                vertices: &mut vertices,
                indices: &mut pool_indices,
                points: &mut [],
            };
            let (_, written) = render::software::draw(&mut target, pools, |list| {
                draw_model(
                    &model,
                    (view::model::Pose::still(0), 0),
                    &Matrix::translation(0.0, 0.0, 0.0),
                    &transform,
                    (&[], [1.0; 3], 1.0),
                    &Sun::UNITS,
                    list,
                    &mut indices,
                )
            });
            (written, colour)
        };
        let first = draw();
        assert_eq!(draw(), first, "{}: deterministic", path.display());
        visible += u32::from(first.0 > 0);
        drawn += 1;
    }
    eprintln!("{drawn} models drawn, {visible} visible at the origin");
    assert_eq!(drawn, 730, "every file has a frame");
    assert!(visible > 600, "most models show around their origin: {visible}");
}

/// A frame of `model` through `transform`, untextured, into a `width × height` frame cleared
/// to 0; returns the frame.
fn frame_of(
    model: &model::Model<'_>,
    world: &Matrix,
    transform: &Transform,
    (width, height): (u32, u32),
) -> Vec<u32> {
    let (mut vertices, mut indices) =
        (vec![Vertex::default(); MODEL_VERTICES_MAX], vec![0u16; MODEL_INDICES_MAX]);
    let mut pool_indices = vec![0u16; MODEL_INDICES_MAX];
    let mut commands = vec![Command::Clear { colour: 0, depth: 1.0 }; 1024];
    let size = (width * height) as usize;
    let (mut colour, mut depth) = (vec![0u32; size], vec![1.0f32; size]);
    let mut target = Target::new(width, height, &mut colour, &mut depth);
    let pools = Pools {
        commands: &mut commands,
        vertices: &mut vertices,
        indices: &mut pool_indices,
        points: &mut [],
    };
    render::software::draw(&mut target, pools, |list| {
        draw_model(
            model,
            (view::model::Pose::still(0), 0),
            world,
            transform,
            (&[], [1.0; 3], 1.0),
            &Sun::UNITS,
            list,
            &mut indices,
        )
    });
    colour
}

/// A house (`bld_house_10`, which like most buildings has only the walls the play camera
/// sees) mirrored in x, a transform of negative determinant, keeps every face: seen from the
/// mirrored camera it covers the pixels the unmirrored house covers from the camera itself,
/// mirrored left to right, within the edges' rounding. A draw that culled by winding without
/// flipping for the mirror would lose the faces toward the camera and show the open back.
#[test]
fn a_mirrored_model_keeps_its_faces() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/models");
    let Ok(bytes) = fs::read(path.join("bld_house_10.cem")) else {
        eprintln!("no game/data/models; skipping");
        return;
    };
    let (model, _) = model::Model::parse(&bytes).unwrap();
    let (width, height) = (160u32, 120u32);
    let seen = |yaw: f32, mirror: f32| {
        let mut camera = Camera::perspective((0.0, 0.0), 0.0, 0.3);
        camera.yaw = yaw;
        let world = Matrix([
            mirror, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        frame_of(&model, &world, &camera.transform(width, height), (width, height))
    };
    let yaw = core::f32::consts::FRAC_PI_4 + 0.3;
    let (plain, mirrored) = (seen(yaw, 1.0), seen(-yaw, -1.0));
    let covered = plain.iter().filter(|p| **p != 0).count();
    assert!(covered > 1000, "the house fills part of the frame: {covered}");
    let mut differing = 0usize;
    for y in 0..height {
        for x in 0..width {
            let a = plain[(y * width + x) as usize] != 0;
            let b = mirrored[(y * width + width - 1 - x) as usize] != 0;
            differing += usize::from(a != b);
        }
    }
    assert!(differing * 12 < covered, "the mirror image, face for face: {differing} of {covered}");
}

/// The first texture in the install (by file name) with four mip levels and at least an
/// eighth of its largest level transparent: each level's size and `0xAARRGGBB` texels.
fn cut_out_texture() -> Option<Vec<(u32, u32, Vec<u32>)>> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/textures");
    let entries = fs::read_dir(&folder).ok()?;
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    files.retain(|p| p.extension().is_some_and(|e| e == "sst"));
    files.sort();
    let levels_of = |bytes: &[u8]| -> Option<Vec<(u32, u32, Vec<u32>)>> {
        let sst = texture::Sst::parse(bytes).ok()?;
        let levels: Vec<(u32, u32, Vec<u32>)> = (0..sst.levels)
            .map(|level| {
                let image = sst.image(0, level);
                let mut out = Vec::with_capacity((image.width * image.height) as usize);
                for y in 0..image.height {
                    for x in 0..image.width {
                        let [r, g, b, a] = image.rgba(x, y);
                        out.push(u32::from_be_bytes([a, r, g, b]));
                    }
                }
                (image.width, image.height, out)
            })
            .collect();
        let clear = levels[0].2.iter().filter(|t| *t >> 24 == 0).count();
        (levels.len() >= 4 && clear * 8 > levels[0].2.len()).then_some(levels)
    };
    let found = files.iter().find_map(|p| levels_of(&fs::read(p).unwrap()));
    assert!(found.is_some(), "a texture with levels and cut-outs");
    found
}

/// The colour key never reaches the screen. Magenta edges on roofs in Waterloo (seen in play,
/// 2026-11-26) were first taken for the key; they were the owner's player colour, and no
/// transparent texel of the install's 2,095 `.sst` files holds magenta. The first texture in the
/// install with four mip levels and an eighth transparent is drawn on a ground quad with every
/// level, nearest-level mipmapping and the models' alpha test, at four distances (the quad 4, 2,
/// 1 and a half tile across under the top-down camera, so ever smaller levels are chosen) over a
/// green ground. No pixel comes out magenta (the colour `cargo texture` paints transparency with,
/// and the key the cut-outs are thought to carry), and where the same quad drawn without the
/// alpha test covers the ground, the tested one leaves it green through the cut-outs: transparent
/// texels are discarded, never drawn.
#[test]
fn cut_outs_show_no_magenta() {
    let Some(texels) = cut_out_texture() else {
        eprintln!("no game/data/textures; skipping");
        return;
    };
    fn as_texture((w, h, t): &(u32, u32, Vec<u32>)) -> render::raster::Texture<'_> {
        render::raster::Texture { width: *w, height: *h, texels: t.as_slice(), levels: &[] }
    }
    let smaller: Vec<render::raster::Texture<'_>> = texels[1..].iter().map(as_texture).collect();
    let texture = render::raster::Texture { levels: &smaller, ..as_texture(&texels[0]) };
    const GREEN: u32 = 0xff00_8000;
    let (width, height) = (160u32, 120u32);
    let camera = Camera::top_down((0.0, 0.0, 0.0), 0.5);
    let transform = camera.transform(width, height);
    let draw = |side: f32, alpha_above: Option<u8>| {
        let corner = |x: f32, y: f32, u: f32, v: f32| Vertex {
            position: [x * side, y * side, 0.0],
            normal: [0.0, 0.0, 1.0],
            colour: 0xffff_ffff,
            uv: [u, v],
        };
        let quad = [
            corner(-0.5, -0.5, 0.0, 1.0),
            corner(0.5, -0.5, 1.0, 1.0),
            corner(-0.5, 0.5, 0.0, 0.0),
            corner(0.5, 0.5, 1.0, 0.0),
        ];
        let state = render::raster::State {
            cull: render::raster::Cull::None,
            mip: true,
            alpha_above,
            ..render::raster::State::USUAL
        };
        let size = (width * height) as usize;
        let (mut colour, mut depth) = (vec![GREEN; size], vec![1.0f32; size]);
        let mut target = Target::new(width, height, &mut colour, &mut depth);
        let mut commands = vec![Command::Clear { colour: 0, depth: 1.0 }; 16];
        let (mut vertices, mut indices) = (vec![Vertex::default(); 16], vec![0u16; 16]);
        let pools = Pools {
            commands: &mut commands,
            vertices: &mut vertices,
            indices: &mut indices,
            points: &mut [],
        };
        render::software::draw(&mut target, pools, |list| {
            list.draw_triangles(&state, &transform, &quad, &[0, 1, 2, 2, 1, 3], Some(&texture))
        });
        colour
    };
    let magenta = |p: &u32| {
        let [_, r, g, b] = p.to_be_bytes();
        r > 160 && g < 80 && b > 160
    };
    for side in [4.0f32, 2.0, 1.0, 0.5] {
        let (solid, tested) = (draw(side, None), draw(side, Some(0)));
        let covered = solid.iter().filter(|p| **p != GREEN).count();
        assert!(covered > 0, "{side}: the quad is drawn");
        assert!(!tested.iter().any(magenta), "{side}: no magenta survives");
        let through = solid.iter().zip(&tested).filter(|(s, t)| **s != GREEN && **t == GREEN);
        let through = through.count();
        assert!(through > 0, "{side}: the ground shows through the cut-outs ({covered} drawn)");
    }
}

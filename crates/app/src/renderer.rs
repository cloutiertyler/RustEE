//! Choosing the backend that draws the 3D view (`crate::preferences::Renderer`): the command
//! line's `--renderer` over the options file's, Metal falling back to OpenGL and OpenGL to the
//! software rasterizer when it cannot start; and the scene-only benchmark that times any of
//! them at any frame size.

use crate::preferences::{Preferences, Renderer};
use crate::scene;

/// The renderer asked for: `--renderer` if given, else the options kept under `here`.
pub fn chosen(here: &std::path::Path, asked: Option<Renderer>) -> Renderer {
    let renderer = asked.unwrap_or_else(|| Preferences::load(here).renderer);
    assert!(asked.is_none_or(|a| a == renderer), "the command line wins");
    assert!(Renderer::named(renderer.name()) == Some(renderer), "a renderer the options name");
    renderer
}

/// Sets `frame` (of `size`) to draw with `renderer`, falling back when it cannot start: Metal to
/// OpenGL, OpenGL to the software rasterizer. A GPU draws on `window` and shows its frames there,
/// waiting for the display's refresh when `vsync`; with no window, offscreen. Returns the
/// renderer it draws with.
pub fn attach(
    frame: &mut scene::Frame,
    renderer: Renderer,
    (width, height): (u32, u32),
    (window, vsync): (Option<&platform::Window>, bool),
) -> Renderer {
    assert!(width > 0 && height > 0, "a frame with pixels");
    assert!(!frame.uses_gpu(), "a frame's backend is attached once");
    let tried: &[Renderer] = match renderer {
        Renderer::Software => &[],
        Renderer::OpenGl => &[Renderer::OpenGl],
        Renderer::Metal => &[Renderer::Metal, Renderer::OpenGl],
    };
    let mut drawn = Renderer::Software;
    for candidate in tried {
        match start(*candidate, (width, height), (window, vsync)) {
            Ok(device) => {
                eprintln!("renderer: {}", device.describe());
                frame.use_gpu(device);
                drawn = *candidate;
                break;
            }
            Err(error) => eprintln!("renderer: {error}; falling back"),
        }
    }
    if drawn == Renderer::Software && renderer.is_gpu() {
        eprintln!("renderer: drawing in software");
    }
    assert_eq!(frame.uses_gpu(), drawn.is_gpu(), "drawn as reported");
    assert!(drawn == renderer || tried.contains(&drawn) || drawn == Renderer::Software);
    assert!(width <= render::raster::SIDE_MAX && height <= render::raster::SIDE_MAX, "bounded");
    drawn
}

/// A device of the GPU `renderer` for a frame of `size`, on `window` if any, or why it could
/// not start.
fn start(
    renderer: Renderer,
    (width, height): (u32, u32),
    (window, vsync): (Option<&platform::Window>, bool),
) -> Result<crate::device::Device, String> {
    assert!(renderer.is_gpu(), "a GPU to start");
    let device = match (renderer, window) {
        (Renderer::OpenGl, Some(window)) => {
            // A Windows window takes OpenGL's pixel format once and for good, and what GDI draws
            // on it afterwards is not promised to show. So whether the driver can do all the
            // game asks (a PC with no driver has Windows' own OpenGL 1.1) is tried on a hidden
            // window first, and the software renderer gets a window nobody has touched.
            if cfg!(windows) {
                drop(crate::opengl::offscreen(width, height)?);
            }
            crate::opengl::on_window(window, (width, height), vsync)?
        }
        (Renderer::OpenGl, None) => crate::opengl::offscreen(width, height)?,
        #[cfg(target_os = "macos")]
        (Renderer::Metal, Some(window)) => crate::metal::on_window(window, (width, height), vsync)?,
        #[cfg(target_os = "macos")]
        (Renderer::Metal, None) => crate::metal::offscreen(width, height)?,
        _ => return Err(format!("no {} on this system", renderer.name())),
    };
    assert_eq!(
        device.describe().starts_with("Metal"),
        renderer == Renderer::Metal,
        "the GPU asked for"
    );
    assert_eq!(device.size(), (width, height), "the frame asked for");
    Ok(device)
}

/// Frames drawn before the scene benchmark's timing starts: textures upload on first use.
const WARM_UP_FRAMES: u64 = 10;

/// Times `count` frames of the scenario's scene alone (terrain, water, the scenario's units;
/// no simulation and no interface) at `size`, with `renderer`, the water's clock stepping a 60th
/// of a second a frame. Reports the size, the renderer, the last frame's FNV-1a hash and the
/// milliseconds a frame, in all and by part.
pub fn bench_scene(
    here: &std::path::Path,
    scenario: &str,
    (width, height): (u32, u32),
    (count, renderer, perspective): (u64, Renderer, bool),
) -> Result<String, String> {
    assert!(count > 0, "frames to time");
    assert!(width > 0 && height > 0, "a frame with pixels");
    let mut world = scene::World::load(here, scenario)?;
    let units = scene::Units::from_path(here, scenario)?;
    let colours = world.colours.clone();
    let loaded = scene::Textures::load(here, &world);
    let levels = loaded.level_textures();
    let textures = loaded.textures(&levels);
    let sets = loaded.sets(&textures);
    let models = scene::models_of(&units);
    let image_levels = scene::image_level_textures(&units);
    let images = scene::textures_of(&units, &image_levels);
    let shown = scene::Models::of(&models, &images, Some(&units));
    let (shading, water) = (world.shading.clone(), world.water_state());
    let map = world.map()?;
    let tints = scene::tints(&map, &shading);
    #[allow(clippy::cast_precision_loss, reason = "small maps")]
    let side = map.side() as f32;
    let camera = if perspective {
        view::scene::Camera::perspective((side / 2.0, side / 2.0), 0.0, 1.0)
    } else {
        view::scene::Camera::top_down((side / 2.0, side / 2.0, 0.0), 4.0)
    };
    assert!(shown.placed.len() == units.placed.len(), "the scenario's units");
    let mut frame = scene::Frame::with_water(width, height, water);
    let drawn = attach(&mut frame, renderer, (width, height), (None, false));
    let mut pixels = vec![0u32; (width * height) as usize];
    let (mut total, mut parts) = (std::time::Duration::ZERO, [0u64; crate::timing::PART_COUNT]);
    for n in 0..WARM_UP_FRAMES + count {
        frame.set_clock(std::time::Duration::from_nanos(n * crate::FRAME_NANOSECONDS));
        let started = std::time::Instant::now();
        frame.draw(
            &map,
            (&colours, &tints),
            (&sets, Some(&shown)),
            &camera,
            (width, height),
            &mut pixels,
        );
        // The GPU's work is timed too: the frame waits for it, as showing it would.
        frame.wait();
        if n >= WARM_UP_FRAMES {
            total += started.elapsed();
            parts.iter_mut().zip(frame.parts).for_each(|(sum, part)| *sum += part);
        }
    }
    assert!(total > std::time::Duration::ZERO, "frames take time");
    assert!(frame.parts.len() == crate::timing::PART_COUNT, "a time a part");
    let read = frame.read(&mut pixels);
    assert_eq!(read, drawn.is_gpu(), "a GPU's frame read back to hash");
    let hash = pixels.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, pixel| {
        (hash ^ u64::from(*pixel)).wrapping_mul(0x0100_0000_01b3)
    });
    #[allow(clippy::cast_precision_loss, reason = "a frame count")]
    let per = |nanoseconds: u128| nanoseconds as f64 / count as f64 / 1.0e6;
    let names = ["terrain", "water", "units", "effects"];
    let shares: Vec<String> = names
        .iter()
        .zip(parts)
        .map(|(name, part)| format!("{name} {:.2}", per(u128::from(part))))
        .collect();
    assert_eq!(names.len(), crate::timing::PART_COUNT, "a name a part");
    assert!(pixels.len() as u64 == u64::from(width) * u64::from(height), "a whole frame");
    Ok(format!(
        "{width} x {height}, {}, scene only, last frame {hash:016x}, {count} frames, {:.2} ms a frame ({})",
        drawn.name(),
        per(total.as_nanos()),
        shares.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A renderer this system lacks falls back instead of ending the game: an options file that
    /// says Metal, brought from a Mac to a PC, starts the game in OpenGL or in software (it
    /// panicked until 2026-12-20). Where Metal is there, it starts.
    #[test]
    fn a_renderer_the_system_lacks_falls_back() {
        let here = std::path::Path::new(".");
        for asked in [Renderer::Metal, Renderer::OpenGl, Renderer::Software] {
            let options = crate::Options { renderer: Some(asked), ..crate::Options::default() };
            let (width, height) = crate::display::frame();
            let mut frame = scene::Frame::new(width, height);
            let drawn = crate::attach_renderer(&mut frame, true, (here, &options), None);
            assert_eq!(frame.uses_gpu(), drawn.is_gpu(), "drawn as reported");
            assert!(cfg!(target_os = "macos") || drawn != Renderer::Metal, "no Metal off a Mac");
            assert!(asked.is_gpu() || drawn == Renderer::Software, "software is never replaced");
        }
    }
}

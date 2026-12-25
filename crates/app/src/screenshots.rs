//! F9's pictures of the game, as the original saves them (`EEPostF9Key` 006632e9, which every
//! form's keyboard update 0065c99d calls on a fresh press of scan code 0x43, and
//! `EEGraphics::SaveScreenshot` 004ff00f).
//!
//! F9 alone saves the frame as it shows. Over the main game form or the scenario editor's
//! (`EEPostF9Key`'s two casts, `EEUIFMainGame` and `EEUIFScenarioEditor`), exactly one modifier asks for
//! something else: Shift the frame without the interface (the render list without its pass,
//! 00504e21), Control a picture of the whole map 1024 pixels wide, Alt one 4096 wide
//! (`CaptureWholeMapImage_004ff1c1`), both through the top-down camera.
//!
//! Each goes to the first of `EE000`, `EE001` and so on that is not there yet, as a bitmap, or a
//! JPEG under the option "Take JPG Screenshots". The original writes them in its own folder; the
//! port in the installed game's, else in `game/`, else where it runs **[port]**.
//!
//! **[port]** The original draws the map a screenful at a time, at the zoom whose tile of the
//! picture fits its render target; the port draws it whole, in software, at the same scale. The
//! press counts even while a text box has the keyboard, where the original's does nothing.

use std::path::{Path, PathBuf};

/// F9's DirectInput scan code.
const KEY: u8 = 0x43;
/// The widths Control and Alt ask for (`EEPostF9Key`).
const MAP_WIDTHS: [u32; 2] = [0x400, 0x1000];
const _: () = assert!(MAP_WIDTHS[1] <= render::raster::SIDE_MAX);
/// The names tried before giving up, where the original would go on for ever **[port]**.
const NAMES_MAX: u32 = 100_000;
/// The folders a picture goes to, the first that is there.
const FOLDERS: [&str; 2] = ["game/installed/Empire Earth", "game"];

/// What a press asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shot {
    /// The frame as it shows.
    Shown,
    /// The frame without the interface.
    Bare,
    /// The whole map, this many pixels wide.
    Map(u32),
}

/// The key and the modifiers followed across frames.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keys {
    held: crate::hotkeys::Modifiers,
    down: bool,
}

impl Keys {
    /// The picture `events` ask for, if F9 goes down among them; `playing` with the main game
    /// form up. A key held down repeats without asking again.
    pub fn asked(&mut self, events: &[platform::Event], playing: bool) -> Option<Shot> {
        use platform::{Event, KEY_ALT, KEY_CONTROL, KEY_SHIFT};
        let mut asked = None;
        for event in events {
            let (Event::KeyDown(key) | Event::KeyUp(key)) = *event else { continue };
            let down = matches!(event, Event::KeyDown(_));
            match key {
                KEY_SHIFT => self.held.shift = down,
                KEY_CONTROL => self.held.control = down,
                KEY_ALT => self.held.alt = down,
                _ if platform::scan_code(key) == Some(KEY) => {
                    if down && !self.down {
                        asked = Some(shot(self.held, playing));
                    }
                    self.down = down;
                }
                _ => {}
            }
        }
        assert!(asked.is_none() || !events.is_empty(), "asked by a key");
        assert!(playing || asked.is_none_or(|a| a == Shot::Shown), "a game's pictures in a game");
        asked
    }
}

/// What F9 asks for with `held` down: something else than the frame only with exactly one
/// modifier over a game.
fn shot(held: crate::hotkeys::Modifiers, playing: bool) -> Shot {
    let shot = match (held.shift, held.control, held.alt) {
        _ if !playing => Shot::Shown,
        (true, false, false) => Shot::Bare,
        (false, true, false) => Shot::Map(MAP_WIDTHS[0]),
        (false, false, true) => Shot::Map(MAP_WIDTHS[1]),
        _ => Shot::Shown,
    };
    assert!(playing || shot == Shot::Shown, "only the frame outside a game");
    assert!(!matches!(shot, Shot::Map(w) if w == 0), "a picture with pixels");
    shot
}

/// The camera that fits a map of `side` tiles across `width` pixels, and the picture's height:
/// the top-down camera turns the map by 45 degrees, so its width is the map's diagonal, and
/// looks down at 30, so its height is half of that (004ff1c1 sizes its tiles of the picture by
/// the same two factors, `0.7071` and the cosine of the pitch's complement).
pub fn map_camera(side: f32, width: u32) -> (view::scene::Camera, u32) {
    assert!(side > 0.0, "a map");
    assert!((2..=render::raster::SIDE_MAX).contains(&width), "a picture's width");
    let mut camera = view::scene::Camera::top_down((side * 0.5, side * 0.5, 0.0), 1.0);
    camera.half_width = side * core::f32::consts::FRAC_1_SQRT_2;
    // Far enough back that the near corner of the map is in front of the eye.
    camera.distance = camera.distance.max(side);
    (camera, width / 2)
}

/// The folder the pictures go to under `root`.
pub fn folder(root: &Path) -> PathBuf {
    let found = FOLDERS.iter().map(|f| root.join(f)).find(|f| f.is_dir());
    let folder = found.unwrap_or_else(|| root.to_path_buf());
    assert!(folder.starts_with(root), "under the root");
    folder
}

/// Saves `pixels`, a picture of `size`, to the first free name in `folder`; a JPEG when
/// `jpeg`. Returns the file.
pub fn save(
    folder: &Path,
    (pixels, size): (&[u32], (u32, u32)),
    jpeg: bool,
) -> Result<PathBuf, String> {
    use std::io::Write;
    assert_eq!(pixels.len() as u64, u64::from(size.0) * u64::from(size.1), "a whole picture");
    assert!(size.0 > 0 && size.1 > 0, "a picture with pixels");
    let mut rgb: Vec<[u8; 3]> = pixels
        .iter()
        .map(|c| {
            let [_, r, g, b] = c.to_be_bytes();
            [r, g, b]
        })
        .collect();
    let bytes = if jpeg {
        let mut bytes = Vec::new();
        let written = texture::jpeg_writer::write(size, &rgb, &mut |byte| bytes.push(byte));
        assert_eq!(written, bytes.len() as u64, "the whole file");
        bytes
    } else {
        let image = view::Image { width: size.0, height: size.1, pixels: &mut rgb };
        let mut bytes = vec![0u8; view::bmp_bytes(size.0, size.1) as usize];
        let written = view::write_bmp(&image, &mut bytes);
        assert_eq!(written, bytes.len(), "the whole file");
        bytes
    };
    let extension = if jpeg { "jpg" } else { "bmp" };
    for number in 0..NAMES_MAX {
        let path = folder.join(format!("EE{number:03}.{extension}"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err(format!("{}: no name left for a picture", folder.display()))
}

/// Saves the frame in `pixels` when F9 asked for `wanted`: the editor saves the bare scene
/// before its panel is drawn over it, and the frame as shown after.
pub fn save_if(root: &Path, shot: Option<Shot>, wanted: Shot, pixels: &[u32]) {
    assert!(!matches!(wanted, Shot::Map(_)), "a map is drawn for itself");
    assert!(!pixels.is_empty(), "a frame drawn");
    if shot == Some(wanted) {
        save_frame(root, pixels);
    }
}

/// Whether the pictures are JPEGs, and where they go, as the options under `root` say.
fn settings(root: &Path) -> (PathBuf, bool) {
    let kept = crate::preferences::Preferences::load(root);
    (folder(root), kept.extra.flag("Take JPG Screenshots"))
}

/// Saves the frame in `pixels` as it was drawn, saying so or why not on the terminal.
pub fn save_frame(root: &Path, pixels: &[u32]) {
    let (folder, jpeg) = settings(root);
    match save(&folder, (pixels, crate::display::frame()), jpeg) {
        Ok(path) => println!("picture saved: {}", path.display()),
        Err(error) => eprintln!("picture: {error}"),
    }
}

/// What the map's picture is drawn with: the terrains' colours, their textures and the units,
/// and the water's terrain and clock.
type Looks<'a> = (
    &'a [[u8; 3]],
    (&'a [Option<view::scene::TextureSet<'a>>], Option<&'a crate::scene::Models<'a>>),
    (Option<(u8, u32)>, std::time::Duration),
);

/// When `shot` asks for the map: draws all of it as `player` sees it (the running game, the
/// player and the map's tints) and saves it.
pub fn save_map(
    root: &Path,
    shot: Option<Shot>,
    (map, side): (&rts_engine::map::Map<'_>, f32),
    (colours, looks, (water, clock)): Looks<'_>,
    (running, player, tints): (Option<&game::world::World<'_>>, u8, &[[u8; 3]]),
) {
    let Some(Shot::Map(width)) = shot else { return };
    let (camera, height) = map_camera(side, width);
    let mut frame = crate::scene::Frame::with_water(width, height, water);
    frame.set_clock(clock);
    let mut pixels = vec![0u32; width as usize * height as usize];
    let (mut fogged, mut from) = (Vec::new(), None);
    let fog = (&mut fogged, &mut frame.fog, &mut from);
    let drawn = crate::fogged_tints(running, player, tints, fog, false);
    let written = frame.draw(map, (colours, drawn), looks, &camera, (width, height), &mut pixels);
    assert!(u64::from(height) * 2 == u64::from(width), "half as high as wide");
    assert!(written > 0, "a map drawn");
    let (folder, jpeg) = settings(root);
    match save(&folder, (&pixels, (width, height)), jpeg) {
        Ok(path) => println!("map picture saved: {}", path.display()),
        Err(error) => eprintln!("map picture: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Keys, Shot, map_camera, save};
    use platform::{Event, KEY_ALT, KEY_CONTROL, KEY_SHIFT};

    /// The platform's key for F9.
    fn f9() -> u16 {
        (0..=u16::MAX).find(|k| platform::scan_code(*k) == Some(super::KEY)).expect("an F9")
    }

    /// F9 asks for the frame; with one modifier over a game for the bare frame or the map's two
    /// widths; with two, or over a menu, for the frame again; and a held key asks once.
    #[test]
    fn f9_asks_by_its_modifier() {
        let ask = |held: &[u16], playing| {
            let mut events: Vec<Event> = held.iter().map(|k| Event::KeyDown(*k)).collect();
            events.push(Event::KeyDown(f9()));
            Keys::default().asked(&events, playing)
        };
        assert_eq!(ask(&[], true), Some(Shot::Shown));
        assert_eq!(ask(&[KEY_SHIFT], true), Some(Shot::Bare));
        assert_eq!(ask(&[KEY_CONTROL], true), Some(Shot::Map(1024)));
        assert_eq!(ask(&[KEY_ALT], true), Some(Shot::Map(4096)));
        assert_eq!(ask(&[KEY_ALT, KEY_SHIFT], true), Some(Shot::Shown));
        assert_eq!(ask(&[KEY_ALT], false), Some(Shot::Shown));
        let mut keys = Keys::default();
        assert_eq!(keys.asked(&[Event::KeyDown(f9())], true), Some(Shot::Shown));
        assert_eq!(keys.asked(&[Event::KeyDown(f9())], true), None, "held");
        assert_eq!(
            keys.asked(&[Event::KeyUp(f9()), Event::KeyDown(f9())], true),
            Some(Shot::Shown)
        );
    }

    /// The map's four corners land on the middles of the picture's four sides.
    #[test]
    fn the_map_fills_its_picture() {
        let (camera, height) = map_camera(100.0, 1024);
        assert_eq!(height, 512);
        let at = |x: f32, y: f32| camera.project([x, y, 0.0], 1024, height).expect("in front");
        let mut corners = [at(0.0, 0.0), at(100.0, 0.0), at(0.0, 100.0), at(100.0, 100.0)];
        corners.sort_by(|a, b| a.0.total_cmp(&b.0));
        let near = |a: f32, b: f32| (a - b).abs() < 1.0;
        assert!(near(corners[0].0, 0.0) && near(corners[3].0, 1024.0), "{corners:?}");
        assert!(near(corners[0].1, 256.0) && near(corners[3].1, 256.0), "{corners:?}");
        let (top, bottom) = (corners[1].1.min(corners[2].1), corners[1].1.max(corners[2].1));
        assert!(near(top, 0.0) && near(bottom, 512.0), "{corners:?}");
    }

    /// The pictures take the first names free, each kind its own extension, and never write
    /// over one.
    #[test]
    fn pictures_take_the_first_free_names() {
        let folder = std::env::temp_dir().join(format!("ee-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let picture = (&[0x00ff_0000u32; 64][..], (8, 8));
        let name = |p: std::path::PathBuf| p.file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(name(save(&folder, picture, false).unwrap()), "EE000.bmp");
        assert_eq!(name(save(&folder, picture, false).unwrap()), "EE001.bmp");
        assert_eq!(name(save(&folder, picture, true).unwrap()), "EE000.jpg");
        let file = std::fs::read(folder.join("EE000.jpg")).unwrap();
        assert_eq!(file[..2], [0xff, 0xd8], "a JPEG's start");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

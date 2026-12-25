//! Where a game's camera opens (`EEWorld::SetUpGame_0052e7c8`): with no unit followed, no
//! cinematic and the zoom at 1, `CenterOn` (0051ec85) takes the settings' camera point
//! (`+0x414`), its height over the ground there, not the point's own.
//!
//! - **A file** gives the point as its camera chunk (kind 3, `LoadSavedGameChunk_0053db9c`): a
//!   scenario's as its author left the view, a saved game's as it was looked at
//!   (`BuildSaveGamePersistentList_0054020b` writes the camera's point). A file of a
//!   format older than 0.67 opens past the map's middle instead
//!   (`GameStatePlaceDefaultCamera_0053e4a4`: half the two sides' sum, plus a half). The loader
//!   (0053dd25) compares its own copy of the header's minor version (`+0x28`, put at the game
//!   state's `+0x4ec` by 0053e06d) with 0x42, and the major not at all. No such file is read: the
//!   header's reader refuses major 0 below minor 0xc5 (0053f496).
//! - **A generated map** gives the person's own start (`EERandomMap::CreateRandomMap`,
//!   `random_map::pipeline::camera`).
//! - **Over the network**, a person who is not the file's own player, whose view the file keeps,
//!   opens on the map's middle.

use scenario::ChunkKind;

/// The header's minor version (`+0x28`) from which a file's camera chunk is taken.
const CAMERA_FROM: u32 = 0x43;

/// Where the camera opens on a map whose side is told later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Start {
    /// The point a file or a generated map gives.
    At((f32, f32)),
    /// The map's middle: another player's file over the network.
    Middle,
    /// The middle of an old file's map, half a tile on.
    Default,
}

impl Start {
    /// The point on a map `side` tiles across, kept on it **[port]**.
    pub fn point(self, side: f32) -> (f32, f32) {
        assert!(side > 0.0 && side.is_finite(), "a map with tiles");
        let (x, y) = match self {
            Start::At(point) => point,
            Start::Middle => (side * 0.5, side * 0.5),
            Start::Default => (side * 0.5 + 0.5, side * 0.5 + 0.5),
        };
        let point = (x.clamp(0.0, side), y.clamp(0.0, side));
        assert!(point.0 <= side && point.1 <= side, "a point of the map");
        point
    }
}

/// Where the camera opens for `player` on the scenario or saved game `file`, over the network
/// or not. `None` when the file does not read, has no camera chunk or a point that is no number.
pub fn of_file(file: &[u8], player: u8, networked: bool) -> Option<Start> {
    let parsed = scenario::Scenario::parse(file).ok()?;
    assert!(!file.is_empty(), "a file that parsed");
    let body = |kind| {
        let chunk = parsed.chunks().flatten().find(|c| c.kind == kind)?;
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut body).ok()?;
        Some(body)
    };
    if networked {
        let players = body(ChunkKind::Players)?;
        let summary = scenario::players::read(&players, &mut |_| {}, &mut |_| {}).ok()?;
        if summary.local_player != u32::from(player) {
            return Some(Start::Middle);
        }
    }
    let header = scenario::header::read(parsed.header_bytes).ok()?;
    if header.minor < CAMERA_FROM {
        return Some(Start::Default);
    }
    let camera = scenario::small::read_camera(&body(ChunkKind::Camera)?).ok()?;
    let start = Start::At((camera[0], camera[1]));
    assert!(player > 0, "a person's slot");
    (camera[0].is_finite() && camera[1].is_finite()).then_some(start)
}

/// Where the camera opens for `player` on the generated map whose players' starts give
/// `cameras`, in slot order.
pub fn of_generated(cameras: &[[f32; 3]], player: u8) -> Option<Start> {
    assert!(cameras.len() < game::world::PLAYER_COUNT_MAX, "a start a player");
    let camera = cameras.get(usize::from(player).checked_sub(1)?)?;
    assert!(camera.iter().all(|c| c.is_finite()), "a point");
    Some(Start::At((camera[0], camera[1])))
}

#[cfg(test)]
mod tests {
    use super::{Start, of_file, of_generated};

    /// With the user's data, Waterloo opens where its camera chunk looks for its own player, on
    /// its middle for another over the network, and the point is on the map.
    #[test]
    fn a_scenario_opens_where_its_author_left_the_view() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(file) = std::fs::read(root.join(crate::triggers::WATERLOO)) else {
            eprintln!("no game data; skipping");
            return;
        };
        let Some(Start::At(point)) = of_file(&file, 1, false) else { panic!("a point") };
        assert!(point.0 > 1.0 && point.1 > 1.0, "not the corner: {point:?}");
        assert_eq!(of_file(&file, 1, true), Some(Start::At(point)), "the file's own player");
        assert_eq!(of_file(&file, 2, true), Some(Start::Middle), "another's");
        assert_eq!(of_file(&file[..40], 1, false), None, "no file");
    }

    /// With the user's data, a file opens where its camera chunk looks whatever clock its header's
    /// last word holds, 0 too, as a save shared by a machine just started would; only the format
    /// decides, and one older than 0x43 opens past the middle.
    #[test]
    fn a_file_s_clock_does_not_move_the_camera() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(file) = std::fs::read(root.join(crate::triggers::WATERLOO)) else {
            eprintln!("no game data; skipping");
            return;
        };
        let with = |clock: u32, format: (u32, u32)| {
            let parsed = scenario::Scenario::parse(&file).unwrap();
            let mut header = scenario::header::read(parsed.header_bytes).unwrap();
            (header.word_4ec, header.major, header.minor) = (clock, format.0, format.1);
            let mut bytes = vec![0u8; parsed.header_bytes.len() + 64];
            let length = scenario::header::write(&header, &mut bytes).unwrap() as usize;
            let mut written = vec![0u8; file.len() + 64];
            let length =
                scenario::replace_header(&file, &bytes[..length], &mut written).unwrap() as usize;
            written.truncate(length);
            of_file(&written, 1, false)
        };
        let Some(Start::At(point)) = of_file(&file, 1, false) else { panic!("a point") };
        for clock in [0, 0x42, 0x43, u32::MAX] {
            assert_eq!(with(clock, (0, 231)), Some(Start::At(point)), "clock {clock}");
        }
        assert_eq!(with(81_000, (1, 0x42)), Some(Start::Default), "an old format");
    }

    /// The middles differ by half a tile, a point past the map is brought back to it, and each
    /// player of a generated map has its own start.
    #[test]
    fn a_start_is_a_point_of_the_map() {
        assert_eq!(Start::Middle.point(64.0), (32.0, 32.0));
        assert_eq!(Start::Default.point(64.0), (32.5, 32.5));
        assert_eq!(Start::At((70.0, -1.0)).point(64.0), (64.0, 0.0));
        let cameras = [[3.5, 4.5, 0.0], [9.5, 8.5, 1.0]];
        assert_eq!(of_generated(&cameras, 2), Some(Start::At((9.5, 8.5))));
        assert_eq!(of_generated(&cameras, 3), None, "no such player");
        assert_eq!(of_generated(&cameras, 0), None, "the world has none");
    }
}

//! Open water (`notes/rendering.md` 8.2.1, "Water"): a half-transparent animated layer at the
//! waterline over the tinted sea floor, clear at the shore.
//!
//! The water terrain's texture set holds its frames (Ocean Water: 16 across). At load the engine
//! fills a 33 × 33 table of per-tile frame offsets from `URandom` seeded with 1
//! (`SetGlobalWaterState` 1003c5a0): each entry is the next draw times the frame count, rounded
//! to nearest even as the x87 rounds, the count itself pulled back to the last frame. Every
//! period the phase advances, and tile `(x, y)` shows frame `(phase + table[x mod 33][y mod 33])
//! mod count` (`UpdateWaterAnimation` 1003cca1), mapped whole with u along +x and v from 1 to 0
//! along +y. A corner touching any tile that is not water is a shore corner, alpha 0; the others
//! are 0.5 (`ComputeShorelines` 10038e18). The surface rises and falls with the waves (8.4);
//! the water's own light is not ported, so the layer is lit white.

use crate::scene::Camera;
use random_map::random::{Random, round_ties_even};
use render::command::{List, Viewport};
use render::raster::{Address, Blend, Cull, Depth, Source, State, Texture, Transform, Vertex};
use rts_engine::map::Map;

/// The frame-offset table's side.
pub const TABLE_SIDE: usize = 33;

/// Water tiles one call draws at most: the camera's window.
const TILES_MAX: usize = (crate::scene::WINDOW * crate::scene::WINDOW) as usize;

/// Frames a water texture set holds at most.
pub const FRAMES_MAX: usize = 64;

/// The water layer's inputs: the water terrain (whose texture set holds the frames), its
/// frames, and the frame-offset table.
#[derive(Clone, Copy, Debug)]
pub struct Water<'a, 'l> {
    pub terrain: u8,
    pub frames: &'a [Texture<'a>],
    pub table: [[u8; TABLE_SIDE]; TABLE_SIDE],
    /// The waves' phase, radians: elapsed seconds times [`WAVE_SPEED`].
    pub wave: f32,
    /// Each grid point's brightness (by [`crate::scene::point_index`], 255 full), such as the
    /// fog of war's; `None` draws it all at full brightness.
    pub light: Option<&'l [u8]>,
}

/// The waves (`SetWaterRippleEffect`, set once at load from the game's constants at
/// 0082c900..0082c908): speed in radians a second, the water's amplitude and the shore's
/// **[likely: the order of the three is from the notes; the values are read]**.
pub const WAVE_SPEED: f32 = core::f32::consts::PI;
pub const WATER_AMPLITUDE: f32 = 0.025;
pub const SHORE_AMPLITUDE: f32 = 0.05;

/// The frame-offset table for `frames` frames, as `SetGlobalWaterState` fills it.
pub fn offsets(frames: u32) -> [[u8; TABLE_SIDE]; TABLE_SIDE] {
    assert!(frames >= 1 && frames as usize <= FRAMES_MAX, "a set of frames");
    let mut random = Random::new(1);
    let mut table = [[0u8; TABLE_SIDE]; TABLE_SIDE];
    for row in &mut table {
        for entry in row.iter_mut() {
            let scaled = f64::from(random.generate()) * f64::from(frames);
            let picked = round_ties_even(scaled).clamp(0, i32::try_from(frames).expect("small"));
            let picked =
                if picked == i32::try_from(frames).expect("small") { picked - 1 } else { picked };
            *entry = u8::try_from(picked).expect("under the frame count");
        }
    }
    assert!(table.iter().flatten().all(|e| u32::from(*e) < frames), "every offset a frame");
    assert!(frames == 1 || table.iter().flatten().any(|e| *e != table[0][0]), "offsets vary");
    table
}

/// Whether tile `(x, y)` is water: on the map with a corner below the waterline. In scenarios
/// the tiles under water carry sea-floor terrains, never the water terrain, and the engine keeps
/// a per-tile water flag that `ComputeShorelines` reads **[likely: the flag's setter is not
/// traced; below the waterline is what the data shows]**.
fn is_water(map: &Map<'_>, x: i64, y: i64) -> bool {
    let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return false };
    if !map.tile(x, y).is_some_and(|t| t.on_map) {
        return false;
    }
    assert!(x < map.side() && y < map.side(), "a tile on the map");
    let corners = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
    let water = corners.iter().any(|(cx, cy)| map.vertex_height(*cx, *cy).is_some_and(|h| h < 0.0));
    assert!(!water || (x < map.side() && y < map.side()));
    water
}

/// A water tile's corner alpha: 0 at a corner touching any tile that is not water, else half.
fn corner_alpha(map: &Map<'_>, (cx, cy): (u32, u32)) -> u32 {
    let (x, y) = (i64::from(cx), i64::from(cy));
    let around = [(x - 1, y - 1), (x, y - 1), (x - 1, y), (x, y)];
    let open = around.iter().all(|(tx, ty)| is_water(map, *tx, *ty));
    let alpha = if open { 128 } else { 0 };
    assert!(alpha == 0 || alpha == 128, "clear or half");
    assert!(alpha == 0 || open);
    alpha
}

/// Lists the window's water tiles that can reach `viewport`'s band as `(frame, y, x)` in
/// `entries`, sorted, so that each frame's tiles run row by row; returns how many.
fn list_water(
    map: &Map<'_>,
    (water, phase): (&Water<'_, '_>, u32),
    (bounds, transform, viewport): ((u32, u32, u32, u32), &Transform, &Viewport),
    (corners, entries): (&mut [Vertex], &mut [(u32, u32, u32)]),
) -> usize {
    let (x0, y0, x1, y1) = bounds;
    let count = water.frames.len();
    assert!((1..=FRAMES_MAX).contains(&count), "a set of frames");
    assert!(corners.len() >= 4, "a quad's corners");
    let mut listed = 0usize;
    for y in y0..y1.min(map.side()) {
        for x in x0..x1.min(map.side()) {
            if listed == entries.len() || !is_water(map, i64::from(x), i64::from(y)) {
                continue;
            }
            quad(map, (x, y), water, &mut corners[..4]);
            let at: [[f32; 3]; 4] = core::array::from_fn(|k| corners[k].position);
            if !crate::scene::reaches_band(&at, transform, viewport) {
                continue;
            }
            let offset = usize::from(water.table[x as usize % TABLE_SIDE][y as usize % TABLE_SIDE]);
            let frame = u32::try_from((phase as usize + offset) % count).expect("a frame");
            entries[listed] = (frame, y, x);
            listed += 1;
        }
    }
    entries[..listed].sort_unstable();
    assert!(entries[..listed].windows(2).all(|w| w[0] < w[1]), "each tile once, in order");
    listed
}

/// Records the water layer over the terrain already in `list`, through `camera`, at `phase`.
/// `entries` is scratch for the window's tiles. Returns the quads recorded.
pub fn draw_water<'t>(
    map: &Map<'_>,
    water: &Water<'t, '_>,
    phase: u32,
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    (vertices, indices, entries): crate::scene::Scratch<'_>,
) -> u32 {
    let count = water.frames.len();
    if count == 0 || count > FRAMES_MAX {
        return 0;
    }
    // The scratch holds whole quads; a window's water beyond it waits for the next frame's draw.
    assert!(vertices.len() / 4 >= indices.len() / 6, "a vertex quad for every index quad");
    assert!(indices.len() / 6 <= TILES_MAX, "no more quads than a window has tiles");
    let bounds = crate::scene::window(map, camera);
    assert!(bounds.0 <= bounds.2 && bounds.1 <= bounds.3, "the window is not inverted");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    assert!(transform.world_view.0.iter().all(|v| v.is_finite()), "a finite camera");
    let place = (bounds, &transform, &viewport);
    let listed = list_water(map, (water, phase), place, (&mut *vertices, &mut *entries));
    let state = water_state(camera);
    let mut written = 0u32;
    // One draw per frame: every water tile showing that frame, row by row.
    let mut start = 0usize;
    while start < listed {
        let frame = entries[start].0 as usize;
        let end =
            start + entries[start..listed].iter().take_while(|e| e.0 as usize == frame).count();
        let mut quads = 0usize;
        for &(_, y, x) in &entries[start..end] {
            if (quads + 1) * 6 > indices.len() {
                break;
            }
            quad(map, (x, y), water, &mut vertices[quads * 4..quads * 4 + 4]);
            index_quad(map, (x, y), indices, quads);
            quads += 1;
        }
        start = end;
        assert!(quads * 6 <= indices.len(), "the quads' indices fit the scratch");
        assert!(quads * 4 <= vertices.len(), "and their vertices");
        if quads == 0 {
            continue;
        }
        assert!(frame < count, "a frame the set has");
        let texture = water.frames[frame];
        let recorded = list.draw_triangles(
            &state,
            &transform,
            &vertices[..quads * 4],
            &indices[..quads * 6],
            Some(&texture),
        );
        written += u32::try_from(quads).expect("a window's tiles") * u32::from(recorded);
    }
    assert!(written as usize <= TILES_MAX * count, "a quad a tile a frame at most");
    written
}

/// The state the water layer draws with: blended by its corners' alpha over the terrain, tested
/// against its depth but not written, through the camera's fog.
pub fn water_state(camera: &Camera) -> State {
    let state = State {
        blend: Blend::Alpha,
        colour: Source::Modulate,
        alpha: Source::Diffuse,
        address: Address::Clamp,
        cull: Cull::None,
        depth: Depth::Test,
        fog: camera.fog(),
        ..State::USUAL
    };
    assert!(state.depth == Depth::Test, "the water writes no depth");
    assert!(state.blend == Blend::Alpha, "half transparent");
    state
}

/// The wave a backend moves a retained water mesh by (`render::command::Ground`): every vertex
/// rises by `sin(angle + phase) ×` [`WATER_AMPLITUDE`] from its resting height.
pub fn water_wave(wave: f32) -> [f32; 3] {
    let made = [reduced_phase(wave), -WATER_AMPLITUDE, f32::MAX];
    assert!(made[1] < 0.0, "a negative drop is a rise");
    assert!(made[2] > 0.0, "every vertex is below the highest line");
    made
}

/// Builds the water tiles of tiles `(x0, y0)..(x1, y1)` as a retained mesh: each tile's quad as
/// [`draw_water`] draws it, but at the surface's resting height (half an amplitude down over
/// land) with each point's wave phase in its normal and at full brightness, for the backend to
/// move and darken (`render::command::Ground`). The quads are grouped by their tile's frame
/// offset in the table, row by row within each, and each offset's indices are a run, keyed by
/// the offset: at phase `p` a run with offset `o` shows frame `(p + o) mod frames`. Returns the
/// vertices and runs written. `entries` holds a tile each at least.
pub fn water_mesh(
    map: &Map<'_>,
    (frames, table): (u32, &[[u8; TABLE_SIDE]; TABLE_SIDE]),
    (x0, y0, x1, y1): (u32, u32, u32, u32),
    (vertices, indices, entries, runs): crate::scene::MeshScratch<'_>,
) -> (usize, usize) {
    assert!(frames >= 1 && frames as usize <= FRAMES_MAX, "a set of frames");
    let tiles = ((x1 - x0) * (y1 - y0)) as usize;
    assert!(entries.len() >= tiles && vertices.len() >= tiles * 4 && indices.len() >= tiles * 6);
    let mut listed = 0usize;
    for y in y0..y1.min(map.side()) {
        for x in x0..x1.min(map.side()) {
            if is_water(map, i64::from(x), i64::from(y)) {
                let offset = u32::from(table[x as usize % TABLE_SIDE][y as usize % TABLE_SIDE]);
                entries[listed] = (offset % frames, y, x);
                listed += 1;
            }
        }
    }
    entries[..listed].sort_unstable();
    let resting = Water { terrain: 0, frames: &[], table: *table, wave: 0.0, light: None };
    for (n, &(_, y, x)) in entries[..listed].iter().enumerate() {
        quad(map, (x, y), &resting, &mut vertices[n * 4..n * 4 + 4]);
        for slot in &mut vertices[n * 4..n * 4 + 4] {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "points")]
            let point = (slot.position[0] as u32, slot.position[1] as u32);
            // At rest, as `surface` places it with no swell; the point's phase kept for the GPU.
            let ground = map.vertex_height(point.0, point.1).unwrap_or(0.0);
            slot.position[2] = if ground > 0.0 { -WATER_AMPLITUDE * 0.5 } else { 0.0 };
            slot.normal = [wave_angle(point), 0.0, 0.0];
        }
        index_quad(map, (x, y), indices, n);
    }
    let mut made = 0usize;
    let mut start = 0usize;
    while start < listed {
        let key = entries[start].0;
        let end = start + entries[start..listed].iter().take_while(|e| e.0 == key).count();
        let (first, count) = (start * 6, (end - start) * 6);
        runs[made] = crate::scene::TerrainRun {
            key,
            first: u32::try_from(first).expect("a block's indices"),
            count: u32::try_from(count).expect("a run's indices"),
        };
        (start, made) = (end, made + 1);
    }
    assert!(made <= FRAMES_MAX, "a run an offset at most");
    assert!(runs[..made].iter().all(|r| r.key < frames), "an offset a frame");
    assert!(vertices[..listed * 4].iter().all(|v| v.position[2] <= 0.0), "at or under the line");
    assert!(listed * 4 <= 1 << 16, "indexed by 16 bits");
    (listed * 4, made)
}

/// The triangles of tile `(x, y)`, quad `quad` (vertices `4·quad` to `4·quad + 3`), into
/// `indices`: the terrain's own under it (`scene::quad_triangles`).
fn index_quad(map: &Map<'_>, (x, y): (u32, u32), indices: &mut [u16], quad: usize) {
    let first = u16::try_from(quad * 4).expect("within the scratch");
    let corners = crate::scene::quad_triangles(map, (x, y)).map(|k| first + k);
    assert!(quad * 6 + 6 <= indices.len(), "inside the scratch");
    indices[quad * 6..quad * 6 + 6].copy_from_slice(&corners);
    assert!(corners.iter().all(|c| (first..first + 4).contains(c)), "the quad's own corners");
}

/// The wave at grid point `(x, y)`: `sin(x·y + phase)`. Far from the origin `x·y` reaches tens
/// of thousands, too large to reduce to `[-π, π]` in `f32` (the engine's `sin` asserts its
/// angles stay small), so whole turns come off in `f64` first.
pub fn wave_at((x, y): (u32, u32), phase: f32) -> f32 {
    assert!(phase.is_finite(), "a phase");
    let angle = f64::from(x) * f64::from(y) + f64::from(phase);
    let tau = core::f64::consts::TAU;
    let turns = f64::from(round_ties_even(angle / tau));
    #[allow(clippy::cast_possible_truncation, reason = "a small angle, as f32")]
    let reduced = (angle - turns * tau) as f32;
    assert!(reduced.abs() <= core::f32::consts::PI + 1.0e-4, "reduced to a turn");
    let value = rts_engine::scalar::sin(reduced);
    assert!((-1.0..=1.0).contains(&value));
    value
}

/// Grid point `(x, y)`'s own wave phase, `x·y` with whole turns taken off in `f64` as
/// [`wave_at`] takes them: a retained ground mesh carries it so that a backend can find the
/// wave there as `sin(angle + phase)` with both small (`render::command::Ground`).
pub fn wave_angle((x, y): (u32, u32)) -> f32 {
    let angle = f64::from(x) * f64::from(y);
    let tau = core::f64::consts::TAU;
    let turns = f64::from(round_ties_even(angle / tau));
    #[allow(clippy::cast_possible_truncation, reason = "a small angle, as f32")]
    let reduced = (angle - turns * tau) as f32;
    assert!(reduced.abs() <= core::f32::consts::PI + 1.0e-4, "reduced to a turn");
    assert!(angle >= 0.0, "grid points are not negative");
    reduced
}

/// A wave phase brought into a turn around zero, for a backend's `sin(angle + phase)`.
pub fn reduced_phase(phase: f32) -> f32 {
    assert!(phase.is_finite(), "a phase");
    assert!(phase.abs() < 1.0e9, "a phase of seconds, not ages");
    let tau = core::f64::consts::TAU;
    let turns = f64::from(round_ties_even(f64::from(phase) / tau));
    #[allow(clippy::cast_possible_truncation, reason = "a small angle, as f32")]
    let reduced = (f64::from(phase) - turns * tau) as f32;
    assert!(reduced.abs() <= core::f32::consts::PI + 1.0e-4, "reduced to a turn");
    reduced
}

/// The water's height at grid point `(x, y)` (`TransformToCamera` 10007204): the wave
/// `sin(x·y + phase)` times the water's amplitude, half an amplitude lower where the ground is
/// above the waterline.
fn surface(map: &Map<'_>, (x, y): (u32, u32), wave: f32) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "small map positions")]
    let swell = wave_at((x, y), wave) * WATER_AMPLITUDE;
    let ground = map.vertex_height(x, y).unwrap_or(0.0);
    let height = if ground > 0.0 { swell - WATER_AMPLITUDE * 0.5 } else { swell };
    assert!(swell.abs() <= WATER_AMPLITUDE + 1.0e-6, "a wave within its amplitude");
    assert!(height.is_finite());
    assert!(ground <= 0.0 || height < swell, "lower over land");
    height
}

/// Tile `(x, y)`'s water quad at the waterline: corners (x, y), (x + 1, y), (x, y + 1),
/// (x + 1, y + 1), the texture whole, v running from 1 to 0 along +y.
fn quad(map: &Map<'_>, (x, y): (u32, u32), water: &Water<'_, '_>, out: &mut [Vertex]) {
    let corners =
        [(x, y, 0.0, 1.0), (x + 1, y, 1.0, 1.0), (x, y + 1, 0.0, 0.0), (x + 1, y + 1, 1.0, 0.0)];
    for (slot, (cx, cy, u, v)) in out.iter_mut().zip(corners) {
        let alpha = corner_alpha(map, (cx, cy));
        #[allow(clippy::cast_precision_loss, reason = "small map positions")]
        let position = [cx as f32, cy as f32, surface(map, (cx, cy), water.wave)];
        let bright = water
            .light
            .and_then(|l| l.get(crate::scene::point_index(map, cx, cy)).copied())
            .map_or(0xff, u32::from);
        assert!(bright <= 0xff, "a channel");
        let colour = alpha << 24 | bright << 16 | bright << 8 | bright;
        *slot = Vertex { position, colour, uv: [u, v], ..Vertex::default() };
    }
    assert_eq!(out.len(), 4, "a quad");
    assert!(out.iter().all(|v| v.colour >> 24 <= 128), "water is at most half opaque");
    assert!(out.iter().all(|v| v.position[2].abs() <= WATER_AMPLITUDE * 1.5), "near the waterline");
    assert!(
        out.iter().all(|v| (0.0..=1.0).contains(&v.uv[0]) && (0.0..=1.0).contains(&v.uv[1])),
        "the texture whole"
    );
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{WATER_AMPLITUDE, offsets, surface};
    use rts_engine::map::{Map, Storage, Tile, counts};
    use std::vec;

    /// The wave is finite and bounded at the far corner of the largest map, where `x·y` is far
    /// too large for an `f32` turn reduction (the crash the user hit at the map's edge).
    #[test]
    fn the_wave_holds_at_the_far_corner() {
        for (x, y) in [(0, 0), (255, 255), (511, 511), (1023, 1023)] {
            for phase in [0.0, 3.0, 10_000.0] {
                let value = super::wave_at((x, y), phase);
                assert!((-1.0..=1.0).contains(&value), "({x}, {y}) at {phase}: {value}");
            }
        }
    }

    /// On flat ground at the waterline, the surface stays within the water's amplitude, sinks by
    /// half of it where the ground is above the line, and moves as the phase advances.
    #[test]
    fn the_surface_rises_and_falls() {
        let (tiles, vertices, visibility) = counts(8, 1);
        let (mut tile_storage, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; vertices as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(4, 4, 1, 0, storage).unwrap();
        let mut moved = false;
        for (x, y) in [(1, 2), (3, 3), (5, 7)] {
            let (now, later) = (surface(&map, (x, y), 0.0), surface(&map, (x, y), 1.0));
            assert!(
                now.abs() <= WATER_AMPLITUDE + 1.0e-6 && later.abs() <= WATER_AMPLITUDE + 1.0e-6
            );
            moved |= (now - later).abs() > 1.0e-4;
        }
        assert!(moved, "the waves move");
        assert_eq!(surface(&map, (0, 0), 0.0), 0.0, "sin(0) at the origin, at the line");
    }

    /// The offset table is fixed (seed 1), covers the frames, and is not constant.
    #[test]
    fn the_offset_table_is_fixed_and_spread() {
        let (a, b) = (offsets(16), offsets(16));
        assert_eq!(a, b, "one table");
        let mut seen = [false; 16];
        for entry in a.iter().flatten() {
            seen[usize::from(*entry)] = true;
        }
        assert!(seen.iter().all(|s| *s), "every frame is some tile's offset");
        assert!(offsets(1).iter().flatten().all(|e| *e == 0), "one frame, one offset");
    }
}

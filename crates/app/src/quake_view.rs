//! The earthquake as the person sees it (`notes/calamities.md` 4.2), from what the world keeps of
//! its draws (`game::calamity_quake`): the strip its caster sends to the point and one along each
//! crack, drawn as the original's ground marking (`view::crack`), and the camera's shake. The
//! world is only read; none of this reaches the simulation or its checksum.
//!
//! - **The strips.** `Begin` (004a9fb6) sends the record's second graphic from where the caster
//!   stood to the point, and `CreateCrack` (004aa2c9) the first along each crack, through
//!   `CreateGroundMarkingEffect_004fbc68`; in the user's data both are ground markings (effect
//!   type 26), whose graphic (record 0x74) gives the texture. Each is its own effect from then
//!   on, updated every tick (`view::crack::Growth`, slot 19 004e4ca3): it grows over its
//!   record's lifetime, holds 15 s and shrinks as fast as it grew, outliving the earthquake
//!   **[sure]**. The effect is made in the calamities' part of a tick, after the effect
//!   manager's, so its first update is the next tick's. The view keeps the strips itself, made
//!   when it first sees the caster's or the cracks (a game loaded mid-quake starts them then).
//! - **The shake** (`EECCEarthquake::ShakeCamera_004aa409` and `_004aa52e`): its strength is the
//!   record's (0x68 before the cracks, 0x70 after) over `distance × (1 / 0xb4) + 1`, the distance
//!   of the point from the middle of the view, held at least the record's least (0x64, 0x6c). The
//!   distance is across the view alone, whatever the zoom: the point is put through the
//!   viewport's world-to-camera transform (`00919560`), whose `y`, the depth, is then cleared
//!   (4aa459 to 4aa45e). On each tick
//!   the world drew a direction `a`, a strength of at least 0.11 (`DAT_0082801c`) moves the
//!   camera's point by `strength × size (0xbc) × the tick's seconds` along `(cos a, cos(π/2 −
//!   a))`, once a tick however many earthquakes shake (the player's `+0xb48`).

use game::calamity::KIND_EARTHQUAKE;
use game::calamity_quake::NEVER;

/// The `dbgfxeffects` effect type of the ground marking (`EEE3DEarthquake`).
const GROUND_MARKING: i32 = 26;
/// Bytes of a `dbgfxeffects` record.
const EFFECT_BYTES: u32 = 232;
/// The least strength that moves the camera (`DAT_0082801c`).
const SHAKE_LEAST: f32 = 0.11;
/// A tick's seconds, as `Update` hands them to the shake.
const TICK_SECONDS: f32 = 0.05;

/// A ground marking record's picture (an index into the pictures) and lifetime (ms).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Marking {
    picture: Option<usize>,
    lifetime: u32,
}

/// One strip to draw this frame: its picture and its vertices' and indices' ranges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drawn {
    picture: usize,
    vertices: (usize, usize),
    indices: (usize, usize),
}

/// One strip in play: where it lies, its picture and its effect's growth.
#[derive(Clone, Copy, Debug)]
struct Live {
    start: (f32, f32),
    end: (f32, f32),
    picture: usize,
    growth: view::crack::Growth,
}

/// The most strips in play at once: every calamity's caster's strip and cracks, twice over for
/// those still holding or shrinking after theirs ended.
const LIVE_MAX: usize = 2 * game::calamity::CALAMITIES_MAX * (game::calamity_quake::CRACKS_MAX + 1);
/// The most updates one frame catches up: a strip lives far fewer ticks.
const CATCH_UP_MAX: u32 = 100_000;

/// The earthquakes' strips and shakes.
#[derive(Debug, Default)]
pub struct Quakes {
    /// The strips in play, the earthquakes whose strips were made (and whether their cracks
    /// were), and the tick the strips were last updated to.
    live: Vec<Live>,
    begun: Vec<(crate::calamity_view::Key, bool)>,
    updated: Option<u32>,
    markings: Vec<Marking>,
    pictures: Vec<(u32, u32, Vec<u32>)>,
    /// Each picture's graphic's alpha reference (half for both records).
    references: Vec<u8>,
    vertices: Vec<render::raster::Vertex>,
    indices: Vec<u16>,
    drawn: Vec<Drawn>,
    /// The last shake seen of each earthquake, by its key.
    shaken: Vec<(crate::calamity_view::Key, u32)>,
}

/// Every graphic's texture base name, by position.
fn graphic_names(db: &std::path::Path) -> Vec<String> {
    let bytes = std::fs::read(db.join("dbgraphics.dat")).unwrap_or_default();
    let mut names = Vec::new();
    let framed = db::variable::frame("dbgraphics.dat", &bytes, &mut |piece| {
        if piece.kind == "graphic_texture" {
            names.push(world_builder::files::base(piece.record.bytes));
        }
    });
    if framed.is_err() {
        return Vec::new();
    }
    assert!(names.iter().all(|n| !n.contains(['\\', '/'])), "base names");
    names
}

/// The `i32` at `offset` of a `dbgfxeffects` record.
fn integer(record: &[u8], offset: usize) -> i32 {
    let bytes: [u8; 4] = record[offset..offset + 4].try_into().expect("inside the record");
    assert!(offset + 4 <= EFFECT_BYTES as usize, "inside the record");
    i32::from_le_bytes(bytes)
}

impl Quakes {
    /// Each picture's sides as loaded.
    #[cfg(test)]
    pub(crate) fn picture_sides(&self) -> Vec<(u32, u32)> {
        self.pictures.iter().map(|p| (p.0, p.1)).collect()
    }

    /// Reads the ground markings and their pictures from the user's files under `root`, each
    /// picture as many mip levels down as `drops` says (`LoadGraphicModels_004d29bc`);
    /// missing, none.
    pub fn load(root: &std::path::Path, drops: &crate::scene::Drops) -> Quakes {
        let db = root.join("game/data/db");
        let bytes = std::fs::read(db.join("dbgfxeffects.dat")).unwrap_or_default();
        let Ok(table) = db::Table::parse(&bytes, EFFECT_BYTES) else { return Quakes::default() };
        let names = graphic_names(&db);
        let graphics = crate::effects::graphic_animations(&db);
        let mut quakes = Quakes::default();
        for n in 0..table.count() {
            let record = table.record(n).map(|r| r.bytes).filter(|b| b.len() >= 0x90);
            let marking = record.filter(|r| integer(r, 0x6c) == GROUND_MARKING).map(|r| {
                let name = usize::try_from(integer(r, 0x74)).ok().and_then(|g| names.get(g));
                let read = |n: &String| {
                    let path = root.join(format!("game/data/textures/{n}.sst"));
                    crate::scene::picture_below(&path, drops.of(n))
                };
                let picture = name.and_then(read).map(|p| {
                    quakes.pictures.push(p);
                    let graphic = usize::try_from(integer(r, 0x74)).ok();
                    let found = graphic.and_then(|g| graphics.get(g));
                    quakes.references.push(found.map_or(0, |a| a.alpha_above));
                    quakes.pictures.len() - 1
                });
                Marking { picture, lifetime: u32::try_from(integer(r, 0x8c)).unwrap_or(0) }
            });
            quakes.markings.push(marking.unwrap_or_default());
        }
        assert_eq!(quakes.markings.len(), table.count() as usize, "a slot per record");
        assert!(quakes.pictures.len() <= quakes.markings.len(), "a picture a marking at most");
        assert_eq!(quakes.references.len(), quakes.pictures.len(), "a reference a picture");
        quakes
    }

    /// The marking of `dbgfxeffects` record `record`, with its picture.
    fn marking(&self, record: Option<u16>) -> Option<(usize, u32)> {
        let marking = self.markings.get(usize::from(record?))?;
        let found = marking.picture.map(|p| (p, marking.lifetime));
        assert!(found.is_none_or(|(p, _)| p < self.pictures.len()), "a loaded picture");
        found
    }

    /// Lays one strip on `map`'s ground for drawing with picture `picture`.
    fn lay(&mut self, map: &rts_engine::map::Map<'_>, crack: view::crack::Crack, picture: usize) {
        let (v0, i0) = (self.vertices.len(), self.indices.len());
        self.vertices.resize(v0 + view::crack::VERTICES_MAX, render::raster::Vertex::default());
        self.indices.resize(i0 + view::crack::INDICES_MAX, 0);
        let height = |x: f32, y: f32| map.height_at(x, y).unwrap_or(0.0);
        let room = (&mut self.vertices[v0..], &mut self.indices[i0..]);
        let (made, used) = view::crack::strip(&crack, &height, room);
        assert!(made <= view::crack::VERTICES_MAX && used <= view::crack::INDICES_MAX);
        self.vertices.truncate(v0 + made);
        self.indices.truncate(i0 + used);
        if used > 0 {
            self.drawn.push(Drawn { picture, vertices: (v0, made), indices: (i0, used) });
        }
        assert!(self.vertices.len() == v0 + made, "only its vertices kept");
    }

    /// Brings the strips in play up to `world`'s tick, an update a tick (004fc94e's), dropping
    /// those that end; a tick behind the last (a game loaded) starts afresh.
    #[allow(clippy::cast_precision_loss, reason = "a tick's milliseconds")]
    fn advance(&mut self, now: u32) {
        let ticks = match self.updated {
            Some(before) if before <= now => (now - before).min(CATCH_UP_MAX),
            Some(_) => {
                self.live.clear();
                self.begun.clear();
                0
            }
            None => 0,
        };
        let milliseconds = rts_engine::time::TICK_MILLISECONDS as f32;
        self.live.retain_mut(|live| (0..ticks).all(|_| live.growth.update(milliseconds)));
        self.updated = Some(now);
        assert!(self.live.len() <= LIVE_MAX, "bounded strips");
    }

    /// A new strip from `start` to `end` with the marking `(picture, lifetime)`.
    fn begin(&mut self, start: (f32, f32), end: (f32, f32), (picture, lifetime): (usize, u32)) {
        if self.live.len() >= LIVE_MAX {
            return;
        }
        let length = view::crack::Crack { start, end, reach: 0.0 }.segments().0;
        let growth = view::crack::Growth::new(length, lifetime);
        self.live.push(Live { start, end, picture, growth });
        assert!(self.live.len() <= LIVE_MAX, "bounded strips");
    }

    /// Makes the strips of `world`'s earthquakes not yet made: the caster's as the earthquake
    /// is first seen (`Begin`), the cracks' once it has laid them (`CreateCrack`).
    fn make(&mut self, world: &game::world::World<'_>, records: &crate::calamity_view::Records) {
        let calamities = world.calamities();
        self.begun
            .retain(|(key, _)| calamities.iter().any(|c| crate::calamity_view::key(c) == *key));
        for calamity in calamities {
            let Some(record) = records.get(calamity.class).filter(|r| r.kind == KIND_EARTHQUAKE)
            else {
                continue;
            };
            let key = crate::calamity_view::key(calamity);
            let point = (calamity.x, calamity.y);
            let at = match self.begun.iter().position(|(k, _)| *k == key) {
                Some(at) => at,
                None => {
                    self.begun.push((key, false));
                    if calamity.caster != u32::MAX
                        && let Some(marking) = self.marking(record.second)
                    {
                        self.begin(calamity.home, point, marking);
                    }
                    self.begun.len() - 1
                }
            };
            if self.begun[at].1 || calamity.quake.cracks().is_empty() {
                continue;
            }
            self.begun[at].1 = true;
            if let Some(marking) = self.marking(record.first) {
                for &end in calamity.quake.cracks() {
                    self.begin(point, end, marking);
                }
            }
        }
        assert!(self.begun.len() <= game::calamity::CALAMITIES_MAX, "the world's bound");
    }

    /// This frame's strips from `world`'s earthquakes that `player` sees (`records` their
    /// calamities' presentation).
    pub fn feed(
        &mut self,
        world: &game::world::World<'_>,
        records: &crate::calamity_view::Records,
        player: u8,
    ) {
        self.vertices.clear();
        self.indices.clear();
        self.drawn.clear();
        self.advance(world.tick());
        self.make(world, records);
        let map = world.map();
        for n in 0..self.live.len() {
            let live = self.live[n];
            if !crate::effects::in_sight(map, player, live.start) {
                continue;
            }
            let crack =
                view::crack::Crack { start: live.start, end: live.end, reach: live.growth.reach };
            self.lay(map, crack, live.picture);
        }
        assert!(self.drawn.len() <= self.live.len(), "a strip each at most");
        assert_eq!(self.drawn.is_empty(), self.indices.is_empty(), "triangles for each drawn");
    }

    /// Moves `camera`'s point by each earthquake's shake drawn since the last frame, once a
    /// tick at most (`ShakeCamera_004aa52e`).
    pub fn shake(
        &mut self,
        world: &game::world::World<'_>,
        records: &crate::calamity_view::Records,
        camera: &mut view::scene::Camera,
    ) {
        let mut moved = false;
        let mut seen = Vec::with_capacity(world.calamities().len());
        for calamity in world.calamities() {
            let key = crate::calamity_view::key(calamity);
            let at = calamity.quake.shaken_at;
            let before = self.shaken.iter().find(|(k, _)| *k == key).map(|(_, s)| *s);
            seen.push((key, at));
            let Some(record) = records.get(calamity.class).filter(|r| r.kind == KIND_EARTHQUAKE)
            else {
                continue;
            };
            if at == NEVER || before == Some(at) || moved {
                continue;
            }
            let ground = world.map().height_at(calamity.x, calamity.y).unwrap_or(0.0);
            let distance = across(camera, [calamity.x, calamity.y, ground]);
            let strength = shake_strength(&record.shake, calamity.cracked, distance);
            if strength >= SHAKE_LEAST {
                let step = strength * record.shake.size * TICK_SECONDS;
                let angle = calamity.quake.angle;
                camera.target.0 += angle.cos() * step;
                camera.target.1 += (core::f32::consts::FRAC_PI_2 - angle).cos() * step;
                moved = true;
            }
        }
        self.shaken = seen;
        assert!(self.shaken.len() <= game::calamity::CALAMITIES_MAX, "the world's bound");
        assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "a point");
    }

    /// Records this frame's strips into `list` from `camera`. Returns the strips recorded.
    pub fn draw<'t>(
        &'t self,
        camera: &view::scene::Camera,
        list: &mut render::command::List<'_, '_, 't>,
    ) -> u32 {
        let viewport = list.viewport();
        let transform = camera.transform(viewport.width, viewport.height);
        let mut recorded = 0u32;
        for drawn in &self.drawn {
            let (width, height, texels) = &self.pictures[drawn.picture];
            let state = view::crack::state(self.references[drawn.picture], camera.fog());
            let texture =
                render::raster::Texture { width: *width, height: *height, texels, levels: &[] };
            let (v0, made) = drawn.vertices;
            let (i0, used) = drawn.indices;
            let (v, i) = (&self.vertices[v0..v0 + made], &self.indices[i0..i0 + used]);
            recorded += u32::from(list.draw_triangles(&state, &transform, v, i, Some(&texture)));
        }
        assert!(recorded as usize <= self.drawn.len(), "a draw a strip at most");
        recorded
    }
}

/// How far `point` is from the middle of `camera`'s view, across it: its depth is left out
/// (`ShakeCamera_004aa409`). The view's axes here are the projections', whose third is the depth.
fn across(camera: &view::scene::Camera, point: [f32; 3]) -> f32 {
    assert!(point.iter().all(|v| v.is_finite()), "a point of the world");
    let eye = camera.view().apply(point);
    let distance = (eye[0] * eye[0] + eye[1] * eye[1]).sqrt();
    assert!(distance >= 0.0, "a distance");
    distance
}

/// The shake's strength at `distance` from the view's middle (`ShakeCamera_004aa409`): the record's
/// strength before or after the cracks over `distance × falloff + 1`, held at least its least.
pub fn shake_strength(shake: &crate::calamity_view::Shake, cracked: bool, distance: f32) -> f32 {
    let (strength, least) = if cracked {
        (shake.strengths.1, shake.least.1)
    } else {
        (shake.strengths.0, shake.least.0)
    };
    let scaled = (1.0 / (distance * shake.falloff + 1.0)) * strength;
    let held = if least < scaled { scaled } else { least };
    assert!(!held.is_nan() || scaled.is_nan(), "a number from numbers");
    held
}

#[cfg(test)]
mod tests {
    use super::{SHAKE_LEAST, across, shake_strength};
    use crate::calamity_view::Shake;

    /// The user's earthquake: strength 0.2 before its cracks and 0.3 after, falloff 1/5, least 0
    /// and 0.05. At the point it is the whole strength; 20 away a fifth of it, which before the
    /// cracks is under the 0.11 that moves the camera, and after them is held at 0.05 when
    /// farther.
    #[test]
    fn the_shake_fades_with_the_distance() {
        let shake = Shake { strengths: (0.2, 0.3), least: (0.0, 0.05), falloff: 0.2, size: 7.0 };
        assert_eq!(shake_strength(&shake, false, 0.0), 0.2);
        assert!((shake_strength(&shake, false, 20.0) - 0.04).abs() < 1.0e-6);
        assert!((shake_strength(&shake, true, 5.0) - 0.15).abs() < 1.0e-6);
        assert_eq!(shake_strength(&shake, true, 1000.0), 0.05, "held at its least");
    }

    /// An earthquake in the middle of the view shakes it at every zoom, by the user's record:
    /// only how far across the view it is counts. Counted from the camera, which stands 20 tiles
    /// back at the widest zoom, it would never have shaken there. One 30 tiles aside does not.
    #[test]
    fn an_earthquake_in_the_middle_of_the_view_shakes_it_at_every_zoom() {
        let shake = Shake { strengths: (0.2, 0.3), least: (0.0, 0.05), falloff: 0.2, size: 7.0 };
        for zoom in [0.0, 0.5, 1.0] {
            let camera = view::scene::Camera::perspective((32.0, 32.0), 0.0, zoom);
            let near = across(&camera, [32.0, 32.0, 0.0]);
            assert!(near < 1.0, "in the middle at zoom {zoom}: {near}");
            assert!(shake_strength(&shake, false, near) >= SHAKE_LEAST, "before the cracks");
            assert!(shake_strength(&shake, true, near) >= SHAKE_LEAST, "after them");
            let far = across(&camera, [62.0, 32.0, 0.0]);
            assert!(shake_strength(&shake, true, far) < SHAKE_LEAST, "30 tiles aside: {far}");
        }
    }
}

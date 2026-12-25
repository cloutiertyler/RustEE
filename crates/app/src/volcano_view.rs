//! The volcano's mountain in the running game (`view::volcano`): the volcano calamity's first
//! graphic, a `dbgfxeffects` record of type 32 (`EEE3DVolcano`, the user's record 35, "Volcano -
//! effect"), made where `EECCVolcano::Begin` (004ad79f) makes it (`calamity_view::start_graphic`)
//! and drawn until it has risen, stood and sunk. The world is only read: none of this reaches
//! the simulation or its checksum.
//!
//! The record gives the look (`view::volcano::Look`: 0x7c, 0x78, 0x84, 0x88 and 0x8c) and its
//! graphic (0x74) the texture, the graphic's animation texture 0 with its alpha test's
//! reference, as the farms read theirs (`crate::farms`). The mountain's shape and colours are
//! `textures\volcano.tga` (`BuildModel_004f494b`). The ground under it is the map's heights, the
//! terrain colours (`dbterrain`) and the tints the scene draws the terrain with
//! (`crate::scene::tints`), which [`Volcanoes::give_terrain`] hands in.

use std::collections::BTreeMap;

/// The `dbgfxeffects` effect type of the volcano effect (`EEE3DVolcano`, kind 0x20).
const VOLCANO_EFFECT_TYPE: u32 = 32;
/// Bytes of a `dbgfxeffects` record.
const EFFECT_BYTES: u32 = 232;
/// The most volcanoes standing at once: a calamity each at most.
const LIVE_MAX: usize = game::calamity::CALAMITIES_MAX;

/// How one volcano record draws: its look, its texture (an index into
/// [`Volcanoes::pictures`]) and its alpha test's reference.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Record {
    look: view::volcano::Look,
    texture: Option<usize>,
    alpha_above: u8,
}

/// The volcano records, the picture that shapes them, and the volcanoes standing.
#[derive(Debug, Default)]
pub struct Volcanoes {
    records: BTreeMap<u16, Record>,
    pictures: Vec<(u32, u32, Vec<u32>)>,
    /// `textures\volcano.tga` as `0xAARRGGBB` texels, rows from the top.
    shape: Option<(u32, u32, Vec<u32>)>,
    /// Made but not built yet: the record and the point.
    pending: Vec<(u16, (f32, f32))>,
    live: Vec<(u16, Box<view::volcano::Volcano>)>,
    /// The effect's own generator for the shaking (`DAT_008d25b0`, state 1 at first use).
    random: Option<rts_engine::random::Random>,
    /// The terrain colours and the grid points' tints.
    colours: Vec<[u8; 3]>,
    tints: Vec<[u8; 3]>,
}

/// A little-endian word of `bytes` at `at`, 0 past the end.
fn word(bytes: &[u8], at: usize) -> u32 {
    let found = bytes.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    assert!(at < 1 << 20, "a record's offset");
    assert!(bytes.len() >= at + 4 || found == 0, "nothing past the end");
    found
}

/// A volcano record's look, when its numbers are sane: a finite peak and amplitude, a rise
/// that takes time, and a lifetime.
#[allow(clippy::cast_possible_wrap, reason = "signed millisecond words")]
fn look(bytes: &[u8]) -> Option<view::volcano::Look> {
    let look = view::volcano::Look {
        peak: f32::from_bits(word(bytes, 0x7c)),
        shake: f32::from_bits(word(bytes, 0x78)),
        rise_milliseconds: word(bytes, 0x84) as i32,
        shake_interval_milliseconds: word(bytes, 0x88) as i32,
        lifetime_milliseconds: word(bytes, 0x8c) as i32,
    };
    let sane = look.peak.is_finite()
        && (0.0..64.0).contains(&look.peak.abs())
        && look.shake.is_finite()
        && look.shake.abs() < 4.0
        && (1..=3_600_000).contains(&look.rise_milliseconds)
        && (0..=36_000_000).contains(&look.lifetime_milliseconds);
    assert!(!sane || look.rise_milliseconds > 0, "a rise that takes time");
    assert!(bytes.len() >= EFFECT_BYTES as usize || !sane || word(bytes, 0x8c) == 0);
    sane.then_some(look)
}

/// Each volcano record of `dbgfxeffects`: its look and its graphic, by position.
fn volcano_records(db: &std::path::Path) -> BTreeMap<u16, (view::volcano::Look, usize)> {
    let bytes = std::fs::read(db.join("dbgfxeffects.dat")).unwrap_or_default();
    let Ok(table) = db::Table::parse(&bytes, EFFECT_BYTES) else { return BTreeMap::new() };
    let mut found = BTreeMap::new();
    for n in 0..table.count() {
        let Some(record) = table.record(n) else { continue };
        if word(record.bytes, 0x6c) != VOLCANO_EFFECT_TYPE {
            continue;
        }
        let graphic = usize::try_from(word(record.bytes, 0x74)).ok();
        if let (Some(look), Some(graphic), Ok(n)) = (look(record.bytes), graphic, u16::try_from(n))
        {
            found.insert(n, (look, graphic));
        }
    }
    assert!(found.len() <= table.count() as usize, "a record each at most");
    assert!(found.values().all(|(l, _)| l.rise_milliseconds > 0), "sane looks only");
    found
}

/// The picture at `path` (a `.tga`) as `0xAARRGGBB` texels, rows from the top.
fn shape(path: &std::path::Path) -> Option<(u32, u32, Vec<u32>)> {
    let bytes = std::fs::read(path).ok()?;
    let image = texture::parse_tga(&bytes).ok()?;
    let texels: Vec<u32> = (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .map(|(x, y)| u32::from_be_bytes(image.rgba(x, y)).rotate_right(8))
        .collect();
    assert_eq!(texels.len(), (image.width * image.height) as usize, "a whole picture");
    assert!(image.width > 0 || texels.is_empty(), "no texels without columns");
    Some((image.width, image.height, texels))
}

impl Volcanoes {
    /// Each picture's sides as loaded.
    #[cfg(test)]
    pub(crate) fn picture_sides(&self) -> Vec<(u32, u32)> {
        self.pictures.iter().map(|p| (p.0, p.1)).collect()
    }

    /// The volcano records, their textures and the shaping picture from the user's files under
    /// `root`, each graphic's texture as many mip levels down as `drops` says
    /// (`LoadGraphicModels_004d29bc`; the shaping picture is read whole); none without them.
    pub fn load(root: &std::path::Path, drops: &crate::scene::Drops) -> Volcanoes {
        let db = root.join("game/data/db");
        let mut volcanoes = Volcanoes {
            shape: shape(&root.join("game/data/textures/volcano.tga")),
            ..Volcanoes::default()
        };
        for (record, (look, graphic)) in volcano_records(&db) {
            let (names, alpha_above) = crate::farms::graphic_textures(&db, graphic);
            let path = root.join(format!("game/data/textures/{}.sst", names[0]));
            let picture = (!names[0].is_empty())
                .then(|| crate::scene::picture_below(&path, drops.of(&names[0])))
                .flatten();
            let texture = picture.map(|p| {
                volcanoes.pictures.push(p);
                volcanoes.pictures.len() - 1
            });
            volcanoes.records.insert(record, Record { look, texture, alpha_above });
        }
        let loaded = |t: Option<usize>| t.is_none_or(|t| t < volcanoes.pictures.len());
        assert!(volcanoes.records.values().all(|r| loaded(r.texture)), "textures loaded");
        assert!(volcanoes.live.is_empty(), "nothing standing yet");
        volcanoes
    }

    /// Whether `record` is a volcano effect this knows how to draw.
    pub fn knows(&self, record: u16) -> bool {
        let known = self.records.contains_key(&record) && self.shape.is_some();
        assert!(!known || self.records[&record].look.rise_milliseconds > 0, "a sane look");
        assert!(self.records.len() < 1 << 16, "records are named by u16");
        known
    }

    /// Makes a volcano of `record` at `at` (`EEE3DVolcano::EEE3DVolcano` 004f4744); it is built
    /// on the next [`Volcanoes::feed`].
    pub fn start(&mut self, record: u16, at: (f32, f32)) {
        assert!(self.knows(record), "a volcano record");
        assert!(at.0.is_finite() && at.1.is_finite(), "a point");
        if self.pending.len() + self.live.len() < LIVE_MAX {
            self.pending.push((record, at));
        }
    }

    /// Hands in the terrain colours and the grid points' tints the scene draws with, when they
    /// changed.
    pub fn give_terrain(&mut self, colours: &[[u8; 3]], tints: &[[u8; 3]]) {
        if self.colours.as_slice() != colours {
            self.colours = colours.to_vec();
        }
        if self.tints.len() != tints.len() || self.tints.as_slice() != tints {
            self.tints = tints.to_vec();
        }
        assert_eq!(self.colours.len(), colours.len(), "the colours kept");
        assert_eq!(self.tints.len(), tints.len(), "the tints kept");
    }

    /// One frame: builds the volcanoes made since the last on `map`, then moves every one on
    /// by `milliseconds` (004f6e2c, 004f6838), dropping those that have ended.
    pub fn feed(&mut self, map: &rts_engine::map::Map<'_>, milliseconds: f32) {
        assert!(milliseconds.is_finite() && milliseconds >= 0.0, "a frame's time");
        for (record, at) in std::mem::take(&mut self.pending) {
            let built = self.build(map, record, at);
            self.live.push((record, built));
        }
        let random = self.random.get_or_insert_with(|| rts_engine::random::Random::with_state(1));
        let records = &self.records;
        self.live.retain_mut(|(record, volcano)| {
            let look = &records[record].look;
            let ended = volcano.advance(look, milliseconds);
            if !ended {
                volcano.pose(look, random);
            }
            !ended
        });
        assert!(self.pending.is_empty(), "every volcano made is built");
        assert!(self.live.len() <= LIVE_MAX, "a volcano a calamity at most");
    }

    /// A volcano of `record` at `at`, built on `map`'s ground.
    fn build(
        &self,
        map: &rts_engine::map::Map<'_>,
        record: u16,
        at: (f32, f32),
    ) -> Box<view::volcano::Volcano> {
        let (width, height, texels) = self.shape.as_ref().expect("a volcano is known by its shape");
        let picture = view::volcano::Picture { width: *width, height: *height, texels };
        let share = |c: [u8; 3]| c.map(|b| f32::from(b) / 255.0);
        let row = map.side() + 1;
        let tinted = self.tints.len() == (row * row) as usize;
        let ground_height = |x: u32, y: u32| map.vertex_height(x, y).unwrap_or(0.0);
        let terrain = |x: u32, y: u32| {
            let tile = map.tile(x, y)?;
            self.colours.get(usize::from(tile.terrain)).map(|c| share(*c))
        };
        let tint = |x: u32, y: u32| {
            let at = (y * row + x) as usize;
            if tinted && x < row && y < row { share(self.tints[at]) } else { [1.0; 3] }
        };
        let ground =
            view::volcano::Ground { height: &ground_height, terrain: &terrain, tint: &tint };
        let mut volcano = Box::new(view::volcano::Volcano::new(at));
        volcano.build(&self.records[&record].look, &ground, &picture);
        assert!(volcano.side() > 0, "a built grid");
        assert!(volcano.vertex_count() <= view::volcano::VERTICES_MAX, "a bounded grid");
        volcano
    }

    /// Records the volcanoes standing into `list` from `camera`, under the units' light.
    /// Returns the triangles recorded.
    pub fn draw<'t>(
        &'t self,
        camera: &view::scene::Camera,
        sun: &view::model::Sun,
        list: &mut render::command::List<'_, '_, 't>,
    ) -> u32 {
        let viewport = list.viewport();
        let transform = camera.transform(viewport.width, viewport.height);
        let lighting = sun.lighting(&transform.world_view, [1.0; 3]);
        let mut triangles = 0u32;
        for (record, volcano) in &self.live {
            let record = self.records[record];
            let state = view::volcano::state(record.alpha_above, lighting, sun.fog);
            let texture = record.texture.map(|t| {
                let (width, height, texels) = &self.pictures[t];
                render::raster::Texture { width: *width, height: *height, texels, levels: &[] }
            });
            let vertices = &volcano.vertices[..volcano.vertex_count()];
            let indices = &volcano.indices[..volcano.triangles as usize * 3];
            let drawn =
                list.draw_triangles(&state, &transform, vertices, indices, texture.as_ref());
            triangles += volcano.triangles * u32::from(drawn);
        }
        assert!(self.live.len() <= LIVE_MAX, "a bounded number of volcanoes");
        assert!(triangles as usize <= self.live.len() * view::volcano::TRIANGLES_MAX);
        triangles
    }
}

#[cfg(test)]
mod tests {
    /// The user's database holds the volcano's record (35, "Volcano - effect", type 32) with the
    /// look the notes give: a 2.5 peak, 0.05 shake, 10 s rise, 50 ms between shakes, 300 s
    /// standing; and its picture is the 19 × 19 shape. Skips without the user's files.
    #[test]
    fn the_users_volcano_effect_is_record_35() {
        let root = std::path::Path::new("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let volcanoes = super::Volcanoes::load(root, &crate::scene::Drops::default());
        assert!(volcanoes.knows(35), "record 35 is the volcano");
        let record = volcanoes.records[&35];
        assert_eq!(record.look.peak, 2.5);
        assert_eq!(record.look.shake, f32::from_bits(0x3d4c_cccd));
        assert_eq!(record.look.rise_milliseconds, 10_000);
        assert_eq!(record.look.shake_interval_milliseconds, 50);
        assert_eq!(record.look.lifetime_milliseconds, 300_000);
        // Its graphic names a texture of its own alone, which every animation then has.
        let (width, height, _) = volcanoes.pictures[record.texture.expect("sfx_volcano_00t")];
        assert_eq!((width, height), (128, 128), "the mountain's rock");
        let shape = volcanoes.shape.as_ref().expect("volcano.tga");
        assert_eq!((shape.0, shape.1), (19, 19), "a texel a grid point");
    }
}

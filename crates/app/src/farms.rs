//! Farms in the running game, drawn as the original's farm effect draws them (`view::farm`)
//! rather than as their class's model, an untextured plate the original does not show.
//!
//! Which classes are farms, and how theirs look, comes from the user's databases: a class whose
//! graphic effects (`dbobjects` `graphic_effect_0` onward; the Farm's number) name a
//! `dbgfxeffects` record of type 41 (`EEE3DFarm`, kind 0x29 in the effect factory) is drawn
//! so. That record gives the stalks' height (0x7c) and lines a tile (0x90), and its graphic
//! (0x74) the textures: its animation texture 0 for the ground (`Farm01`) and 13 for the stalks
//! (`Stalk01`, the graphic's texture array `+0x1fc` at `+0x230` in `FUN_004e5ce1`), and the
//! alpha test's reference (`alpha_test_reference_percent`, graphic `+0x300`, as
//! `EEE3DFarm::virtual_2` sets it), and the stalks' swing (0xb4 and 0xb0).
//!
//! **Which farms show** (`EEE3DFarm::virtual_21` 004e71fb): one any of whose tiles the player has
//! in sight now, lit as the terrain is; and one the player only remembers (`crate::scene::
//! Remembered`), as it was last seen, built or not, whatever has become of it since, under half
//! the units' light. So a farm built in the fog of explored land does not show.

use std::collections::{BTreeMap, BTreeSet};

/// The `dbgfxeffects` effect type of the farm effect (`EEE3DFarm`).
const FARM_EFFECT_TYPE: i32 = 41;
/// Bytes of a `dbgfxeffects` record.
const EFFECT_BYTES: u32 = 232;
/// The `dbobjects` graphic effect slots: 26 words from 0x24c.
const CLASS_EFFECTS: u32 = 26;
/// A graphic's animation textures, in `dbgraphics.graphic_animation_texture`: 14 a graphic.
const ANIMATION_TEXTURES: usize = 14;
/// The stalks' slot among them.
const STALK_SLOT: usize = 13;
const _: () = assert!(STALK_SLOT < ANIMATION_TEXTURES && CLASS_EFFECTS > 10);

/// How one farm class draws: the record's look, its two textures (indices into
/// [`Farms::pictures`]) and its alpha test's reference.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Class {
    look: view::farm::Look,
    ground: Option<usize>,
    stalks: Option<usize>,
    alpha_above: u8,
}

/// A farm's meshes this frame: where its ground and its stalks lie in [`Farms`]' buffers.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    class: u16,
    /// Shown from memory, under the dimmed light.
    remembered: bool,
    ground: (usize, usize, usize, usize),
    stalks: (usize, usize, usize, usize),
}

/// The farm classes, their textures, and the farms a frame draws.
#[derive(Debug, Default)]
pub struct Farms {
    classes: BTreeMap<u16, Class>,
    pictures: Vec<(u32, u32, Vec<u32>)>,
    vertices: Vec<render::raster::Vertex>,
    indices: Vec<u16>,
    drawn: Vec<Drawn>,
    /// Each farm's swing, by unit id, for as long as its effect lives.
    sways: BTreeMap<u32, view::farm::Sway>,
}

/// A little-endian word of `bytes` at `at`, 0 past the end.
fn word(bytes: &[u8], at: usize) -> u32 {
    let found = bytes.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    assert!(at < 1 << 20, "a record's offset");
    assert!(bytes.len() >= at + 4 || found == 0, "nothing past the end");
    found
}

/// Each farm record of `dbgfxeffects`: its look and its graphic, by position.
fn farm_records(db: &std::path::Path) -> BTreeMap<u32, (view::farm::Look, usize)> {
    let bytes = std::fs::read(db.join("dbgfxeffects.dat")).unwrap_or_default();
    let Ok(table) = db::Table::parse(&bytes, EFFECT_BYTES) else { return BTreeMap::new() };
    let mut found = BTreeMap::new();
    for n in 0..table.count() {
        let Some(record) = table.record(n) else { continue };
        let bytes = record.bytes;
        #[allow(clippy::cast_possible_wrap, reason = "a signed type word")]
        if word(bytes, 0x6c) as i32 != FARM_EFFECT_TYPE {
            continue;
        }
        assert_eq!(bytes.len(), EFFECT_BYTES as usize, "a whole record");
        let height = f32::from_bits(word(bytes, 0x7c));
        let number = |at: usize| Some(f32::from_bits(word(bytes, at))).filter(|v| v.is_finite());
        let sway = number(0xb4).unwrap_or(0.0).clamp(-1.0, 1.0);
        let sway_milliseconds = number(0xb0).unwrap_or(0.0).max(0.0);
        let rows = word(bytes, 0x90).min(view::farm::STALK_ROWS_MAX);
        let Ok(graphic) = usize::try_from(word(bytes, 0x74)) else { continue };
        if height.is_finite() && (0.0..16.0).contains(&height) {
            let look = view::farm::Look {
                stalk_height: height,
                stalk_rows: rows,
                sway,
                sway_milliseconds,
            };
            found.insert(n, (look, graphic));
        }
    }
    assert!(found.len() <= table.count() as usize, "a record each at most");
    assert!(found.values().all(|(l, _)| l.stalk_rows <= view::farm::STALK_ROWS_MAX));
    found
}

/// Each class whose graphic effects name a farm record, with that record.
fn farm_classes(db: &std::path::Path, records: &BTreeMap<u32, impl Copy>) -> BTreeMap<u16, u32> {
    let bytes = std::fs::read(db.join("dbobjects.dat")).unwrap_or_default();
    let Ok(table) = db::Table::parse(&bytes, db::generated::dbobjects::RECORD_BYTES) else {
        return BTreeMap::new();
    };
    let mut found = BTreeMap::new();
    for n in 0..table.count() {
        let Some(record) = table.record(n) else { continue };
        assert!(record.bytes.len() >= 0x24c + 4 * CLASS_EFFECTS as usize, "the effect slots");
        let slots = (0..CLASS_EFFECTS).map(|k| word(record.bytes, 0x24c + 4 * k as usize));
        let farm = slots.into_iter().find(|r| records.contains_key(r));
        if let (Some(farm), Ok(class)) = (farm, u16::try_from(n)) {
            found.insert(class, farm);
        }
    }
    assert!(found.values().all(|r| records.contains_key(r)), "farm records only");
    assert!(found.len() <= table.count() as usize, "a class each at most");
    found
}

/// The classes drawn as farms, from the user's databases under `root` (none without them).
pub fn classes(root: &std::path::Path) -> BTreeSet<u16> {
    let db = root.join("game/data/db");
    let records = farm_records(&db);
    let classes: BTreeSet<u16> = farm_classes(&db, &records).into_keys().collect();
    assert!(classes.is_empty() || !records.is_empty(), "farms need records");
    assert!(classes.len() < 1 << 16, "classes are named by u16");
    classes
}

/// The base names of a graphic's animation textures 0 and [`STALK_SLOT`] and its alpha test
/// reference (0..255). A slot that names none has the graphic's own texture
/// (`LoadGraphicModels_004d29bc` puts `+0x270` in its `+0x1fc`), as the volcano's does.
pub(crate) fn graphic_textures(db: &std::path::Path, graphic: usize) -> ([String; 2], u8) {
    let bytes = std::fs::read(db.join("dbgraphics.dat")).unwrap_or_default();
    let (mut names, mut percent, mut seen) = ([String::new(), String::new()], 0u32, (0usize, 0));
    let wanted = [graphic * ANIMATION_TEXTURES, graphic * ANIMATION_TEXTURES + STALK_SLOT];
    let (mut own, mut owns) = (String::new(), 0usize);
    let framed = db::variable::frame("dbgraphics.dat", &bytes, &mut |piece| match piece.kind {
        "graphic_animation_texture" => {
            if let Some(k) = wanted.iter().position(|w| *w == seen.0) {
                names[k] = world_builder::files::base(piece.record.bytes);
            }
            seen.0 += 1;
        }
        "graphic_texture" => {
            if owns == graphic {
                own = world_builder::files::base(piece.record.bytes);
            }
            owns += 1;
        }
        "graphic" => {
            if seen.1 == graphic {
                percent = word(piece.record.bytes, 0x2a0).min(100);
            }
            seen.1 += 1;
        }
        _ => {}
    });
    names.iter_mut().filter(|n| n.is_empty()).for_each(|n| n.clone_from(&own));
    // A table that ends badly gives nothing, not the names read before the break.
    if framed.is_err() {
        (names, percent) = ([String::new(), String::new()], 0);
    }
    assert!(percent <= 100, "a percentage");
    let alpha = u8::try_from(percent * 255 / 100).expect("at most 255");
    assert_eq!(names.len(), wanted.len(), "a name a slot");
    assert!(framed.is_ok() || names.iter().all(String::is_empty), "all or nothing");
    assert!(names.iter().all(|n| !n.contains(['\\', '/'])), "base names");
    (names, alpha)
}

impl Farms {
    /// Each picture's sides as loaded.
    #[cfg(test)]
    pub(crate) fn picture_sides(&self) -> Vec<(u32, u32)> {
        self.pictures.iter().map(|p| (p.0, p.1)).collect()
    }

    /// The farm classes and their textures from the user's files under `root`, each texture as
    /// many mip levels down as `drops` says (`LoadGraphicModels_004d29bc`); none without them.
    pub fn load(root: &std::path::Path, drops: &crate::scene::Drops) -> Farms {
        let db = root.join("game/data/db");
        let records = farm_records(&db);
        let mut farms = Farms::default();
        let mut by_graphic: BTreeMap<usize, (Option<usize>, Option<usize>, u8)> = BTreeMap::new();
        for (class, record) in farm_classes(&db, &records) {
            let (look, graphic) = records[&record];
            let pictures = &mut farms.pictures;
            let (ground, stalks, alpha_above) = *by_graphic.entry(graphic).or_insert_with(|| {
                let (names, alpha) = graphic_textures(&db, graphic);
                let mut load = |name: &String| {
                    let path = root.join(format!("game/data/textures/{name}.sst"));
                    let picture = (!name.is_empty())
                        .then(|| crate::scene::picture_below(&path, drops.of(name)))
                        .flatten();
                    picture.map(|p| {
                        pictures.push(p);
                        pictures.len() - 1
                    })
                };
                (load(&names[0]), load(&names[1]), alpha)
            });
            assert!(look.stalk_rows <= view::farm::STALK_ROWS_MAX, "a bounded look");
            farms.classes.insert(class, Class { look, ground, stalks, alpha_above });
        }
        assert!(by_graphic.len() <= farms.classes.len(), "a graphic a class at most");
        let loaded = |p: Option<usize>| p.is_none_or(|p| p < farms.pictures.len());
        assert!(farms.classes.values().all(|c| loaded(c.ground) && loaded(c.stalks)));
        assert!(farms.drawn.is_empty(), "nothing to draw yet");
        farms
    }

    /// Moves every farm's stalks by `milliseconds` and builds the meshes of the farms `player`
    /// has in sight in `world` and those it remembers: the ground of each, and its stalks when
    /// built.
    pub fn feed(
        &mut self,
        world: &game::world::World<'_>,
        (player, remembered): (u8, &[game::remembered::Remembered]),
        milliseconds: f32,
    ) {
        self.vertices.clear();
        self.indices.clear();
        self.drawn.clear();
        if self.classes.is_empty() {
            return;
        }
        let mut sways = BTreeMap::new();
        for unit in world.living().filter(|u| !u.held) {
            let Some(look) = self.classes.get(&unit.class).map(|c| c.look) else { continue };
            let mut sway = self.sways.get(&unit.id).copied().unwrap_or_default();
            if !unit.foundation {
                sway.step(&look, milliseconds);
            }
            sways.insert(unit.id, sway);
            let size = world.class(unit.class).map_or(0, |c| c.tile_size);
            if !(1..=view::farm::FARM_TILES_MAX).contains(&size) {
                continue;
            }
            let corner = view::farm::corner((unit.x, unit.y), size);
            if in_sight(world.map(), player, corner, size) {
                let farm = view::farm::Farm { corner, size, built: !unit.foundation };
                self.build(world.map(), (unit.class, &farm), sway, false);
            }
        }
        for kept in remembered.iter().filter(|k| k.player == player && k.owner != player) {
            let Some(look) = self.classes.get(&kept.class).map(|c| c.look) else { continue };
            let size = u32::from(kept.size);
            let corner = kept.corner();
            if !(1..=view::farm::FARM_TILES_MAX).contains(&size)
                || in_sight(world.map(), player, corner, size)
            {
                continue;
            }
            let farm = view::farm::Farm {
                corner,
                size,
                built: !kept.waiting && kept.building().is_none(),
            };
            // One destroyed since still sways in the memory, its effect ending with that.
            let sway = *sways.entry(kept.id).or_insert_with(|| {
                let mut sway = self.sways.get(&kept.id).copied().unwrap_or_default();
                if farm.built {
                    sway.step(&look, milliseconds);
                }
                sway
            });
            self.build(world.map(), (kept.class, &farm), sway, true);
        }
        self.sways = sways;
        assert!(self.vertices.len() <= u32::MAX as usize, "a bounded buffer");
        let most = world.units().len() + remembered.len();
        assert!(self.drawn.len() <= most, "a farm a unit or a memory at most");
        assert!(self.indices.len() % 3 == 0, "whole triangles");
    }

    /// How farms of `class` look, if they are farms.
    #[cfg(test)]
    pub fn look(&self, class: u16) -> Option<view::farm::Look> {
        self.classes.get(&class).map(|c| c.look)
    }

    /// Builds the meshes of `farm`, of `class`, on `map`.
    pub(crate) fn build(
        &mut self,
        map: &rts_engine::map::Map<'_>,
        (class, farm): (u16, &view::farm::Farm),
        sway: view::farm::Sway,
        remembered: bool,
    ) {
        let Farms { classes, vertices, indices, drawn, .. } = self;
        let look = classes[&class].look;
        let height = |x: f32, y: f32| map.height_at(x, y).unwrap_or(0.0);
        let normal = |x: u32, y: u32| view::slope::vertex_normal(map, x, y);
        let ground =
            build(vertices, indices, |room| view::farm::ground(farm, (&height, &normal), room));
        let stalks = if farm.built {
            let tops = sway.tops(&look);
            build(vertices, indices, |room| view::farm::stalks(farm, (&look, tops), &height, room))
        } else {
            (vertices.len(), 0, indices.len(), 0)
        };
        assert!(ground.3 > 0, "a ground has triangles");
        assert!(farm.built || stalks.3 == 0, "stalks only on a built farm");
        drawn.push(Drawn { class, remembered, ground, stalks });
    }

    /// Records the farms fed last into `list` from `camera`: those in sight under the terrain's
    /// light, the remembered under half the units' light `sun`. Returns the triangles recorded.
    pub fn draw<'t>(
        &'t self,
        camera: &view::scene::Camera,
        sun: &view::model::Sun,
        list: &mut render::command::List<'_, '_, 't>,
    ) -> u32 {
        let viewport = list.viewport();
        let transform = camera.transform(viewport.width, viewport.height);
        let terrain =
            view::model::Sun { fog: sun.fog, ..view::model::Sun::terrain_at(camera.time_of_day) };
        let [live, kept] = [terrain, view::farm::remembered_light(sun)]
            .map(|s| s.lighting(&transform.world_view, [1.0; 3]));
        let mut triangles = 0u32;
        for farm in &self.drawn {
            let class = self.classes[&farm.class];
            let lighting = if farm.remembered { kept } else { live };
            let state = view::farm::state(class.alpha_above, lighting, sun.fog);
            for (part, picture) in [(farm.ground, class.ground), (farm.stalks, class.stalks)] {
                let (first, count, start, length) = part;
                if length == 0 {
                    continue;
                }
                assert!(first + count <= self.vertices.len(), "its vertices built");
                assert!(start + length <= self.indices.len(), "its indices built");
                let texture = picture.map(|p| self.texture(p));
                let v = &self.vertices[first..first + count];
                let i = &self.indices[start..start + length];
                let drawn = list.draw_triangles(&state, &transform, v, i, texture.as_ref());
                triangles += u32::try_from(length / 3).expect("small") * u32::from(drawn);
            }
        }
        assert!(self.drawn.len() < 1 << 20, "a bounded number of farms");
        assert!(triangles as usize <= self.indices.len() / 3, "at most the triangles built");
        triangles
    }

    /// Picture `p` as a texture.
    fn texture(&self, p: usize) -> render::raster::Texture<'_> {
        let (width, height, texels) = &self.pictures[p];
        assert_eq!(texels.len(), (*width * *height) as usize, "a whole picture");
        assert!(*width > 0 && *height > 0, "a picture with texels");
        render::raster::Texture { width: *width, height: *height, texels, levels: &[] }
    }
}

/// Appends one mesh `make` writes into fresh room at the end of `vertices` and `indices`;
/// returns where it lies: (first vertex, vertices, first index, indices).
fn build(
    vertices: &mut Vec<render::raster::Vertex>,
    indices: &mut Vec<u16>,
    make: impl FnOnce((&mut [render::raster::Vertex], &mut [u16])) -> (usize, usize),
) -> (usize, usize, usize, usize) {
    let (first, start) = (vertices.len(), indices.len());
    let room = view::farm::STALK_CARDS_MAX * 4;
    vertices.resize(first + room.max(view::farm::GROUND_VERTICES_MAX), Default::default());
    indices.resize(start + (room / 4 * 6).max(view::farm::GROUND_INDICES_MAX), 0);
    let (made, used) = make((&mut vertices[first..], &mut indices[start..]));
    assert!(made <= vertices.len() - first, "within the room given");
    assert!(used <= indices.len() - start, "within the room given");
    vertices.truncate(first + made);
    indices.truncate(start + used);
    assert!(used % 3 == 0, "whole triangles");
    assert!(indices[start..].iter().all(|i| usize::from(*i) < made), "its own vertices");
    (first, made, start, used)
}

/// Whether `player` has any tile of the `size`-tile footprint at `corner` in sight now
/// (`EEE3DFarm::virtual_21` 004e71fb).
fn in_sight(map: &rts_engine::map::Map<'_>, player: u8, corner: (u32, u32), size: u32) -> bool {
    assert!(size <= view::farm::FARM_TILES_MAX, "a bounded footprint");
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player");
    let side = map.side();
    (0..size).any(|j| {
        (0..size).any(|i| {
            let (x, y) = (corner.0 + i, corner.1 + j);
            x < side && y < side && map.visibility(u32::from(player), x, y) >= 2
        })
    })
}

#[cfg(test)]
mod tests {
    /// The user's Farm (class 42) draws as a farm: its number graphic effect is the farm record
    /// (67), whose graphic gives the crop ground (`Farm01`) and the stalks (`Stalk01`), three
    /// lines a tile 0.3 tall, alpha tested at half.
    #[test]
    fn the_users_farm_is_a_farm() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let farms = super::Farms::load(&root, &crate::scene::Drops::default());
        let farm = farms.classes.get(&42).expect("the Farm is a farm");
        assert_eq!(farm.look.stalk_rows, 3, "three lines a tile");
        assert!((farm.look.stalk_height - 0.3).abs() < 1.0e-6, "0.3 tall");
        assert!((farm.look.sway - 0.05).abs() < 1.0e-6, "swinging a twentieth of a tile");
        assert!((farm.look.sway_milliseconds - 100.0).abs() < 1.0e-6, "ten steps a second");
        assert_eq!(farm.alpha_above, 127, "tested at half");
        let ground = farms.texture(farm.ground.expect("the crop texture loads"));
        assert_eq!((ground.width, ground.height), (256, 256));
        assert!(farm.stalks.is_some(), "the stalks' texture loads");
        assert!(super::classes(&root).contains(&42), "and the scene hides its plate");
    }
}

#[cfg(test)]
mod robust_tests;
#[cfg(test)]
mod sight_tests;

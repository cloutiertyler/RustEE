//! The live view's effects (`view::effects`, `notes/rendering.md` 10.9), fed each frame from the
//! running world as the original's effect manager is fed: damaged units burn below their damage
//! record's share of hit points, dying units leave their death effect, and landing shots their
//! projectile's. The world is only read; effects never reach the simulation or its checksum.

use std::collections::BTreeMap;
use view::effects::{Counts, Effects, Emitter, Glow, Kind, Particle, Pass, Spawn, SpriteKind};
use view::tags::{Blink, POINTS_MAX, Point};

/// The longest frame the effects step at once, in milliseconds: a stall does not fling them.
const FRAME_MILLISECONDS_MAX: f32 = 100.0;
/// The goal marks' line pixels a frame at most.
const GOAL_POINTS_MAX: usize = 1 << 14;
const _: () = assert!(FRAME_MILLISECONDS_MAX > 0.0);
/// A `dbgfxeffects` record's size, as the table reader takes it.
const RECORD_BYTES: u32 = 232;
const _: () = assert!(RECORD_BYTES as usize == view::effects::RECORD_BYTES);

/// What the effects are made of: every `dbgfxeffects` record as a kind, each particle record's
/// texture, and each class's death and damage records (`dbobjects` graphic effects 0 and 1).
#[derive(Debug)]
pub struct Library {
    /// What each record does under the options in force: [`Library::base`] with the records the
    /// effect detail and Show Blood options keep from being made turned to [`Kind::None`]
    /// ([`Library::set_options`]).
    pub kinds: Vec<Kind>,
    /// Every record as the table reads it, whatever the options.
    base: Vec<Kind>,
    /// Each record's detail level minimum (`+0xe4`, the effect's `+0x80`) and whether it is a
    /// blood sprite (effect type 7).
    gates: Vec<Gate>,
    /// The effect detail and Show Blood the `kinds` were made for.
    options: (u8, bool),
    pictures: Vec<Option<(u32, u32, Vec<u32>)>>,
    /// Each sprite record's texture frames, in order; empty for any other record.
    frames: Vec<Vec<(u32, u32, Vec<u32>)>>,
    classes: Vec<Classes>,
    /// The model effects' models and textures (`crate::model_effects`).
    shapes: crate::model_effects::Shapes,
    /// The alpha reference the waypoints' marching lines draw above ([`line_reference`]).
    line_above: u8,
}

/// What the options say about one record: the least effect detail it is made at (every creator,
/// `004fae07` and its siblings, returns at once when this exceeds `DAT_0091941c`), and whether
/// it is the blood sprite (`EEE2DImpactBlood::Draw` 004dab41 draws nothing unless `DAT_0091945e`,
/// Show Blood, is set).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gate {
    pub detail_minimum: i32,
    pub blood: bool,
    /// The wait between two of it on a unit (`+0x84`, the effect's `+0x6c`).
    pub delay_milliseconds: u32,
    /// The record's lifetime (`+0x8c`, milliseconds), which Time Warp's blink waits on.
    pub lifetime_milliseconds: u32,
}

/// The effect type of a `dbgfxeffects` record whose sprite is blood (`FUN_004fae07` case 7).
const BLOOD_TYPE: i32 = 7;
/// The effect type of the waypoints' marching lines (`EEE3DMarchingLine`).
const MARCHING_LINE: i32 = 45;

impl Gate {
    /// Reads a record's gate (`+0xe4` and the type at `+0x6c`).
    pub fn read(record: &[u8]) -> Gate {
        let word = |at: usize| {
            record.get(at..at + 4).map_or(0, |b| i32::from_le_bytes(b.try_into().expect("four")))
        };
        let gate = Gate {
            detail_minimum: word(0xe4),
            blood: word(0x6c) == BLOOD_TYPE,
            delay_milliseconds: u32::try_from(word(0x84)).unwrap_or(0),
            lifetime_milliseconds: u32::try_from(word(0x8c)).unwrap_or(0),
        };
        assert!(!gate.blood || record.len() >= RECORD_BYTES as usize, "a whole record");
        assert!(record.len() >= RECORD_BYTES as usize || gate == Gate::default(), "or none");
        gate
    }

    /// Whether the record is made at `effect_detail` (0 to 2) with Show Blood `blood`.
    pub fn made(&self, effect_detail: u8, blood: bool) -> bool {
        assert!(effect_detail <= 2, "a detail a radio button sets");
        let made = self.detail_minimum <= i32::from(effect_detail) && (blood || !self.blood);
        assert!(made || self.blood || self.detail_minimum > i32::from(effect_detail));
        made
    }
}

/// The records a unit class plays: its death effect (effect 0), its damage effect (effect 1),
/// its muzzle flash (effect 2, `+0x380`, played as it fires, `FUN_00621019`), its ripples
/// (effect 4, `+0x390`, made on water, `FUN_00624d47`) and its hit effect: effect 8 (sparks) when
/// the class has one, else effect 9 (blood) (`EEUnit::SetHitPoints` 006172bc reads `+0x398` and then `+0x39c`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Classes {
    death: Option<u16>,
    damage: Option<u16>,
    muzzle: Option<u16>,
    ripple: Option<u16>,
    /// What a missile leaves behind it (effect 3, `+0x388`, `EEUCMissile`'s slot 46 006062c4).
    trail: Option<u16>,
    /// What a battle cry makes on it (effect 25, `+0x3d8`, 004a73b3).
    cry: Option<u16>,
    hit: Option<u16>,
    /// Its light glows (effect 10, `+0x374`): made with each unit as it is placed
    /// (`FUN_0061f59a`'s end creates class `+0x374` on the new unit).
    glow: Option<u16>,
    /// What rides its shots (effect 12, `+0x3a4`): `LaunchProjectile_0062028b` and
    /// `FUN_00623a53` make it on each projectile they launch (the plasma pulse, type 10).
    pulse: Option<u16>,
    /// Its splash (effect 5, `+0x394`): made under it as it sinks crashing
    /// (`EEPMHelicopter::UpdateCrash` 0054cc8c).
    splash: Option<u16>,
    /// What it plays healing (effect 6, `+0x380`, `EEUnitClass::HealUnit_00621019`).
    heal: Option<u16>,
    /// What its weapon throws as it fires (effect 20, `class+0x3c4`, `UnitFireWeaponOnce_0061e11c`):
    /// muzzle smoke, tracers, a beam (`crate::strike_effects`).
    attack: Option<u16>,
    /// What the famine, the plague and the Shield Battery make on it (effects 21, 22 and 23:
    /// class `+0x3c8`, `+0x3cc` and `+0x3d4`, `EEUnitClass::EEUnitClass` 0061c35b;
    /// `crate::unit_effects`).
    afflictions: crate::unit_effects::Afflictions,
}

/// A record position from a `dbobjects` reference; −1 and 0 are none.
fn record(value: i32, count: usize) -> Option<u16> {
    let found = u16::try_from(value).ok().filter(|v| *v > 0 && usize::from(*v) < count);
    assert!(found.is_none() || value > 0, "only positive positions");
    assert!(found.is_none_or(|f| usize::from(f) < count), "a record of the table");
    found
}

impl Library {
    /// Reads the records, the classes' effects and the particles' textures from the user's
    /// files; whatever is missing leaves the library emptier, never an error.
    #[cfg(test)]
    pub fn load(root: &std::path::Path) -> Library {
        Library::load_dropping(root, &crate::scene::Drops::default())
    }

    /// [`Library::load`] with the textures' largest mip levels left out as `drops` says: the
    /// effects' graphics load their textures as the models' do (`LoadGraphicModels_004d29bc`).
    pub fn load_dropping(root: &std::path::Path, drops: &crate::scene::Drops) -> Library {
        let db = root.join("game/data/db");
        let bytes = std::fs::read(db.join("dbgfxeffects.dat")).unwrap_or_default();
        let table = db::Table::parse(&bytes, RECORD_BYTES).ok();
        let count = table.as_ref().map_or(0, db::Table::count);
        let mut kinds: Vec<Kind> = (0..count)
            .map(|n| {
                table.as_ref().and_then(|t| t.record(n)).map_or(Kind::None, |r| Kind::read(r.bytes))
            })
            .collect();
        let gates: Vec<Gate> = (0..count)
            .map(|n| {
                table
                    .as_ref()
                    .and_then(|t| t.record(n))
                    .map_or(Gate::default(), |r| Gate::read(r.bytes))
            })
            .collect();
        let graphics = graphic_table(&db);
        let name_of = |graphic: i32| {
            let name = usize::try_from(graphic).ok().and_then(|g| graphics.get(g));
            name.map(|(name, _)| name).filter(|name| !name.is_empty())
        };
        for kind in &mut kinds {
            let drawn = kind.graphic().and_then(|g| usize::try_from(g).ok());
            let reference = drawn.and_then(|g| graphics.get(g)).map_or(0, |(_, a)| a.alpha_above);
            kind.set_alpha_above(reference);
            if let Kind::Sprite(sprite) = kind {
                let animation = usize::try_from(sprite.graphic).ok().and_then(|g| graphics.get(g));
                *sprite = animation.map_or(*sprite, |(_, frames)| frames.apply(*sprite));
            }
        }
        let sst = |name: &String| root.join(format!("game/data/textures/{name}.sst"));
        let one = |n: &String| crate::scene::picture_below(&sst(n), drops.of(n));
        let pictures = kinds
            .iter()
            .map(|kind| match kind {
                Kind::Particle(p) => name_of(p.graphic).and_then(one),
                Kind::Ripple(r) | Kind::Trail(r) => name_of(r.shape.graphic).and_then(one),
                Kind::Shockwave(shape)
                | Kind::Plume(view::smoke::PlumeKind { shape, .. })
                | Kind::Muzzle(view::smoke::MuzzleKind { shape, .. }) => {
                    name_of(shape.graphic).and_then(one)
                }
                Kind::Glow { graphic, .. } => name_of(*graphic).and_then(one),
                _ => None,
            })
            .collect();
        let frames = kinds
            .iter()
            .map(|kind| match kind {
                Kind::Sprite(s) => name_of(s.graphic)
                    .map_or_else(Vec::new, |n| crate::scene::pictures_below(&sst(n), drops.of(n))),
                _ => Vec::new(),
            })
            .collect();
        let classes = class_effects(&db, kinds.len());
        crate::goal_marks::give_animations(&db, &mut kinds);
        let shapes = crate::model_effects::Shapes::load(root, &mut kinds, drops);
        let base = kinds.clone();
        let options = (2, true);
        let line_above = table.as_ref().map_or(0, |t| line_reference(t, &graphics));
        let library =
            Library { kinds, base, gates, options, pictures, frames, classes, shapes, line_above };
        assert_eq!(library.pictures.len(), library.kinds.len(), "a picture slot per record");
        assert_eq!(library.frames.len(), library.kinds.len(), "a frame list per record");
        assert!(library.kinds.len() < 1 << 16, "records are named by u16");
        assert_eq!(library.kinds.len(), count as usize, "a kind per record");
        assert!(
            library.pictures.iter().zip(&library.kinds).all(|(p, k)| {
                p.is_none()
                    || matches!(
                        k,
                        Kind::Particle(_)
                            | Kind::Ripple(_)
                            | Kind::Trail(_)
                            | Kind::Shockwave(_)
                            | Kind::Plume(_)
                            | Kind::Muzzle(_)
                            | Kind::Glow { .. }
                    )
            }),
            "only particles have pictures"
        );
        assert!(
            library
                .frames
                .iter()
                .zip(&library.kinds)
                .all(|(f, k)| f.is_empty() || matches!(k, Kind::Sprite(_))),
            "only sprites have frames"
        );
        library
    }

    /// Makes `kinds` what the effect detail (0 to 2, `DAT_0091941c`) and Show Blood
    /// (`DAT_0091945e`) leave made: a record whose detail minimum exceeds the detail, or the
    /// blood sprite with blood off, is nothing. Returns whether anything changed. The original
    /// also sweeps the effects already running when the detail changes (`004fbec4`); the port's
    /// particles end by their own lifetimes.
    pub fn set_options(&mut self, effect_detail: u8, blood: bool) -> bool {
        assert!(effect_detail <= 2, "a detail a radio button sets");
        if self.options == (effect_detail, blood) {
            return false;
        }
        assert_eq!(self.base.len(), self.gates.len(), "a gate a record");
        for ((kind, base), gate) in self.kinds.iter_mut().zip(&self.base).zip(&self.gates) {
            *kind = if gate.made(effect_detail, blood) { *base } else { Kind::None };
        }
        self.options = (effect_detail, blood);
        assert_eq!(self.kinds.len(), self.base.len(), "a kind a record");
        true
    }

    /// What the famine, the plague and the Shield Battery make on a unit of `class`
    /// (`crate::unit_effects`).
    pub(crate) fn afflictions(&self, class: u16) -> crate::unit_effects::Afflictions {
        let found = self
            .classes
            .get(usize::from(class))
            .map_or((None, None, None, None), |c| c.afflictions);
        assert!(found.0.is_none_or(|r| usize::from(r) < self.kinds.len()), "a record");
        assert!(found.1.is_none_or(|r| usize::from(r) < self.kinds.len()), "a record");
        found
    }

    /// Record `record`'s texture alone, for an additive pass whose texture loaded.
    pub fn picture(&self, record: u16) -> Option<render::raster::Texture<'_>> {
        let picture = self.shapes.picture(record);
        assert!(picture.is_none() || usize::from(record) < self.kinds.len(), "a record");
        assert!(picture.is_none_or(|p| p.width > 0), "a picture with texels");
        picture
    }

    /// Class `class`'s muzzle flash (graphic effect 2, `class+0x38c`), if it has one.
    pub(crate) fn muzzle_of(&self, class: u16) -> Option<u16> {
        let found = self.classes.get(usize::from(class)).and_then(|c| c.muzzle);
        assert!(found.is_none_or(|r| usize::from(r) < self.kinds.len()), "a record");
        found
    }

    /// Class `class`'s attack effect (graphic effect 20, `class+0x3c4`), if it has one.
    pub(crate) fn attack_of(&self, class: u16) -> Option<u16> {
        let found = self.classes.get(usize::from(class)).and_then(|c| c.attack);
        assert!(found.is_none_or(|r| usize::from(r) < self.kinds.len()), "a record");
        found
    }

    /// Record `record`'s model and texture, for a model effect whose files loaded.
    pub fn shape(&self, record: u16) -> Option<view::model_effects::Shape<'_, '_>> {
        let shape = self.shapes.shape(record);
        assert!(
            shape.is_none() || matches!(self.base.get(usize::from(record)), Some(Kind::Model(_)))
        );
        assert!(usize::from(record) < self.kinds.len() || shape.is_none(), "a record");
        shape
    }

    /// Record `record`'s smoke and flash, for a nuclear explosion whose files loaded.
    pub fn smoke(&self, record: u16) -> Option<view::blasts::Smoke<'_, '_>> {
        let smoke = self.shapes.smoke(record);
        assert!(smoke.is_none() || usize::from(record) < self.kinds.len(), "a record");
        assert!(smoke.is_none_or(|s| s.cap.frames > 0), "a model with a frame");
        smoke
    }

    /// Every record as the options leave it.
    #[cfg(test)]
    pub(crate) fn kinds(&self) -> &[Kind] {
        &self.kinds
    }

    /// Record `record`'s texture (a sprite's at frame `frame`), if it has one that loaded.
    pub fn texture(&self, record: u16, frame: u32) -> Option<render::raster::Texture<'_>> {
        let picture = match self.frames.get(usize::from(record)) {
            Some(frames) if !frames.is_empty() => {
                // A sprite shows the last picture the file has when its graphic counts more
                // frames than the file holds.
                let at = (frame as usize).min(frames.len() - 1);
                frames.get(at)?
            }
            _ => self.pictures.get(usize::from(record))?.as_ref()?,
        };
        let (width, height, texels) = picture;
        assert_eq!(texels.len(), (*width * *height) as usize, "a whole picture");
        assert!(*width > 0, "a picture with columns");
        assert!(*height > 0, "a picture with rows");
        Some(render::raster::Texture { width: *width, height: *height, texels, levels: &[] })
    }
}

/// A graphic's first animation as sprites play it: its first and last texture frame, the
/// milliseconds a frame shows, and whether it starts over (graphic `+0x350`, `+0x388`,
/// `+0x3c0` and `+0x4c1`, copied from the record by `FUN_004d1f6a`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Animation {
    pub first: u32,
    pub last: u32,
    pub milliseconds: u32,
    looping: bool,
    /// The graphic's alpha reference, 0 to 255 (`+0x300`, the record's percentage).
    pub alpha_above: u8,
}

impl Animation {
    fn read(block: &[u8]) -> Option<Animation> {
        let row = db::generated::dbgraphics_graphic::Row::new(db::Record { bytes: block })?;
        let first = u32::try_from(row.animation_0_start_frame()).ok()?;
        let last = u32::try_from(row.animation_0_end_frame()).ok()?.max(first);
        let milliseconds = u32::try_from(row.animation_0_frame_time_milliseconds()).ok()?;
        let looping = row.animation_0_looping();
        assert!(first <= last, "frames run forward");
        let percent = u32::try_from(row.alpha_test_reference_percent().clamp(0, 100)).ok()?;
        let alpha_above = u8::try_from(percent * 255 / 100).ok()?;
        Some(Animation { first, last, milliseconds, looping, alpha_above })
    }

    /// `sprite` with this animation's frames.
    fn apply(&self, sprite: SpriteKind) -> SpriteKind {
        assert!(self.first <= self.last, "frames run forward");
        SpriteKind {
            first_frame: self.first,
            last_frame: self.last,
            frame_milliseconds: self.milliseconds,
            looping: sprite.looping,
            ..sprite
        }
    }
}

/// Each `dbgraphics` record's first animation, by position.
pub(crate) fn graphic_animations(db: &std::path::Path) -> Vec<Animation> {
    let animations: Vec<Animation> = graphic_table(db).into_iter().map(|(_, a)| a).collect();
    assert!(animations.iter().all(|a| a.first <= a.last), "frames run forward");
    animations
}

/// Each `dbgraphics` record's texture base name and first animation, by position.
fn graphic_table(db: &std::path::Path) -> Vec<(String, Animation)> {
    let bytes = std::fs::read(db.join("dbgraphics.dat")).unwrap_or_default();
    let (mut names, mut animations) = (Vec::new(), Vec::new());
    let framed = db::variable::frame("dbgraphics.dat", &bytes, &mut |piece| {
        if piece.kind == "graphic_texture" {
            names.push(world_builder::files::base(piece.record.bytes));
        } else if piece.kind == "graphic" {
            let still =
                Animation { first: 0, last: 0, milliseconds: 100, looping: false, alpha_above: 0 };
            animations.push(Animation::read(piece.record.bytes).unwrap_or(still));
        }
    });
    if framed.is_err() || names.len() != animations.len() {
        return Vec::new();
    }
    assert!(names.iter().all(|n| !n.contains(['\\', '/'])), "base names");
    assert_eq!(names.len(), animations.len(), "a texture and an animation per graphic");
    names.into_iter().zip(animations).collect()
}

/// The marching lines' alpha reference: their records (type 45) share one graphic, named for
/// nothing else the lines draw with; 0 without one.
fn line_reference(table: &db::Table<'_>, graphics: &[(String, Animation)]) -> u8 {
    let rows = (0..table.count()).filter_map(|n| table.record(n));
    let mut rows = rows.filter_map(db::generated::dbgfxeffects::Row::new);
    let line = rows.find(|r| r.effect_type() == MARCHING_LINE);
    let graphic = line.and_then(|r| usize::try_from(r.graphic()).ok());
    assert!(line.is_some() || graphic.is_none(), "a graphic of a record");
    assert!(table.count() < 1 << 16, "records are named by u16");
    graphic.and_then(|g| graphics.get(g)).map_or(0, |(_, a)| a.alpha_above)
}

/// Each class's death, damage and hit records, by class position.
fn class_effects(db: &std::path::Path, count: usize) -> Vec<Classes> {
    let bytes = std::fs::read(db.join("dbobjects.dat")).unwrap_or_default();
    let Ok(table) = db::Table::parse(&bytes, db::generated::dbobjects::RECORD_BYTES) else {
        return Vec::new();
    };
    let classes: Vec<_> = (0..table.count())
        .map(|n| {
            table.record(n).and_then(db::generated::dbobjects::Row::new).map_or(
                Classes::default(),
                |r| Classes {
                    death: record(r.graphic_effect_0(), count),
                    damage: record(r.graphic_effect_1(), count),
                    muzzle: record(r.graphic_effect_2(), count),
                    ripple: record(r.graphic_effect_4(), count),
                    trail: record(r.graphic_effect_3(), count),
                    cry: record(r.graphic_effect_25(), count),
                    hit: record(r.graphic_effect_8(), count)
                        .or_else(|| record(r.graphic_effect_9(), count)),
                    glow: record(r.graphic_effect_10(), count),
                    pulse: record(r.graphic_effect_12(), count),
                    splash: record(r.graphic_effect_5(), count),
                    heal: record(r.graphic_effect_6(), count),
                    attack: record(r.graphic_effect_20(), count),
                    afflictions: (
                        record(r.graphic_effect_21(), count),
                        record(r.graphic_effect_22(), count),
                        record(r.graphic_effect_23(), count),
                        record(r.graphic_effect_24(), count),
                    ),
                },
            )
        })
        .collect();
    assert_eq!(classes.len(), table.count() as usize, "a record per class");
    assert!(classes.iter().all(|c| c.death.is_none_or(|d| usize::from(d) < count)));
    assert!(classes.iter().all(|c| c.damage.is_none_or(|d| usize::from(d) < count)));
    assert!(classes.iter().all(|c| c.hit.is_none_or(|d| usize::from(d) < count)));
    classes
}

/// One slot of the world's units as a frame saw it: the unit's id, whether it lived, and what
/// the caller keeps of it.
#[derive(Clone, Copy, Debug)]
struct Entry<T> {
    id: u32,
    alive: bool,
    value: T,
}

/// The world's units as the last frame saw them, slot by slot, to tell each frame which units
/// are new and which have died without a map rebuilt every frame. The world only appends units
/// and never moves one (the dead keep their slots), so slot `i` holds the same unit from frame
/// to frame; when that fails (a loaded game), the last frame's living are looked up by id.
#[derive(Debug)]
pub struct Roster<T> {
    last: Vec<Entry<T>>,
    now: Vec<Entry<T>>,
    /// The last frame's living, by id ascending: kept only while the slots have moved.
    sorted: Vec<(u32, T)>,
    in_place: bool,
    /// The units that died since the last frame, by id ascending, with their last values.
    pub gone: Vec<(u32, T)>,
}

impl<T> Default for Roster<T> {
    fn default() -> Roster<T> {
        let roster = Roster {
            last: Vec::new(),
            now: Vec::new(),
            sorted: Vec::new(),
            in_place: true,
            gone: Vec::new(),
        };
        assert!(roster.last.is_empty() && roster.now.is_empty(), "nothing seen yet");
        assert!(roster.gone.is_empty(), "nobody gone yet");
        assert!(roster.in_place, "no slot has moved yet");
        roster
    }
}

impl<T: Copy> Roster<T> {
    /// Starts a frame over the world's `units`, to be [`Roster::push`]ed one by one in order.
    pub fn begin(&mut self, units: &[game::units::Unit]) {
        self.in_place = self.last.len() <= units.len()
            && self.last.iter().zip(units).all(|(entry, unit)| entry.id == unit.id);
        self.sorted.clear();
        if !self.in_place {
            let living = self.last.iter().filter(|e| e.alive).map(|e| (e.id, e.value));
            self.sorted.extend(living);
            self.sorted.sort_unstable_by_key(|(id, _)| *id);
        }
        self.now.clear();
        assert!(self.now.is_empty(), "a frame starts with no slots");
        assert!(self.in_place || self.sorted.is_sorted_by_key(|(id, _)| *id), "by id");
        assert!(self.sorted.len() <= self.last.len(), "the living were slots");
        assert!(self.in_place || !self.last.is_empty(), "only slots seen can move");
        assert!(self.in_place || self.sorted.windows(2).all(|w| w[0].0 < w[1].0), "ids differ");
    }

    /// What the last frame kept of unit `id`, if it lived then; `slot` is its place in the
    /// world's units.
    pub fn before(&self, slot: u32, id: u32) -> Option<&T> {
        let slot = slot as usize;
        let found = if self.in_place {
            self.last.get(slot).filter(|e| e.alive).map(|e| &e.value)
        } else {
            let at = self.sorted.binary_search_by_key(&id, |(seen, _)| *seen).ok();
            at.map(|at| &self.sorted[at].1)
        };
        assert!(!self.in_place || self.last.get(slot).is_none_or(|e| e.id == id), "the slot");
        assert!(found.is_none() || slot < self.last.len() || !self.in_place, "a slot seen");
        assert_eq!(slot, self.now.len(), "asked as the slot is pushed");
        found
    }

    /// What the last frame kept of unit `id` in slot `slot`, living or dead, while no slot has
    /// moved: for a body, which [`Roster::before`] leaves out.
    fn body(&self, slot: u32, id: u32) -> Option<&T> {
        let slot = slot as usize;
        let found = self.last.get(slot).filter(|e| self.in_place && e.id == id);
        assert!(found.is_none() || self.in_place, "only slots that kept their units");
        assert!(found.is_none() || slot < self.last.len(), "a slot seen");
        found.map(|e| &e.value)
    }

    /// What the last frame kept of unit `id`, if it lived then, wherever its slot was: for a
    /// unit another has taken the place of since.
    fn last_of(&self, id: u32) -> Option<&T> {
        let found = if self.in_place {
            self.last.iter().find(|e| e.alive && e.id == id).map(|e| &e.value)
        } else {
            let at = self.sorted.binary_search_by_key(&id, |(seen, _)| *seen).ok();
            at.map(|at| &self.sorted[at].1)
        };
        assert!(found.is_none() || !self.last.is_empty(), "seen last frame");
        assert!(self.in_place || self.sorted.len() <= self.last.len(), "the living were slots");
        found
    }

    /// The next slot's unit this frame.
    pub fn push(&mut self, id: u32, alive: bool, value: T) {
        let before = self.now.len();
        self.now.push(Entry { id, alive, value });
        assert_eq!(self.now.len(), before + 1, "a slot each");
        assert!(self.now.len() < 1 << 24, "a bounded roster");
        let kept = self.last.get(before).filter(|_| self.in_place);
        assert!(kept.is_none_or(|e| e.id == id), "a slot keeps its unit");
        assert!(self.now.len() <= before + 1, "slots in order");
    }

    /// Ends the frame: [`Roster::gone`] holds the units alive last frame and not now, by id.
    pub fn finish(&mut self) {
        self.gone.clear();
        if self.in_place {
            assert!(self.last.len() <= self.now.len(), "slots are only added");
            let pairs = self.last.iter().zip(&self.now);
            let died = pairs.filter(|(last, now)| last.alive && !now.alive);
            self.gone.extend(died.map(|(last, _)| (last.id, last.value)));
            self.gone.sort_unstable_by_key(|(id, _)| *id);
        } else {
            let mut living: Vec<u32> = self.now.iter().filter(|e| e.alive).map(|e| e.id).collect();
            living.sort_unstable();
            assert!(living.windows(2).all(|w| w[0] < w[1]), "each living unit once");
            let died = self.sorted.iter().filter(|(id, _)| living.binary_search(id).is_err());
            self.gone.extend(died.copied());
        }
        std::mem::swap(&mut self.last, &mut self.now);
        assert!(self.gone.windows(2).all(|w| w[0].0 < w[1].0), "each death once, by id");
        assert!(self.gone.len() <= self.now.len(), "the dead lived last frame");
        assert!(self.in_place || self.gone.len() <= self.sorted.len(), "the dead lived");
        assert!(!self.in_place || self.now.len() <= self.last.len(), "slots are only added");
    }

    /// How many units live now, after [`Roster::finish`].
    pub fn living(&self) -> u32 {
        let living = self.last.iter().filter(|e| e.alive).count();
        assert!(living <= self.last.len(), "the living are slots");
        assert!(living < 1 << 24, "a bounded roster");
        assert!(self.now.len() >= self.gone.len(), "the dead were slots");
        u32::try_from(living).unwrap_or(u32::MAX)
    }
}

/// The live effects: what they are made of, the pools, and what the last frame saw, to notice
/// deaths and landings.
#[derive(Debug)]
pub struct Live {
    library: Library,
    particles: Vec<Particle>,
    emitters: Vec<Emitter>,
    counts: Counts,
    /// Each unit seen last frame: where it stood, its class, its hit points, and whether it
    /// carries its damage effect.
    alive: Roster<Seen>,
    /// What the scenario's triggers show: its rain and snow, and what they put on units
    /// (`crate::trigger_effects`); with the units' breath.
    triggered: crate::trigger_effects::State,
    /// The projectiles in flight last frame, for what each makes as it lands.
    shots: crate::projectiles::Watch,
    /// The game time played at the last frame, and the milliseconds that frame stepped.
    played: Option<std::time::Duration>,
    stepped: f32,
    /// Bursts spawned so far, for each one's seed.
    spawned: u32,
    /// The strikes the world had made at the last frame (`crate::strike_effects`).
    strikes_seen: u32,
    /// How many explosion objects the world had made at the last frame (`crate::strike_effects`).
    exploding: u32,
    /// The farms, drawn as the farm effect (`crate::farms`).
    farms: crate::farms::Farms,
    /// The volcanoes' mountains (`crate::volcano_view`).
    volcanoes: crate::volcano_view::Volcanoes,
    /// The calamities' records, what the last frame saw of them, and this frame's events
    /// (`crate::calamity_view`).
    calamities: (crate::calamity_view::Records, crate::calamity_view::Watch),
    calamity_events: Vec<crate::calamity_view::Event>,
    /// The calamities' graphics due at a time (`crate::calamity_timing`).
    timing: crate::calamity_timing::Timing,
    /// Those due in the last frame, which Time Warp's sound goes with.
    pub dues: Vec<crate::calamity_timing::Due>,
    /// When each missile in flight leaves its next puff: the tick last counted and the
    /// milliseconds still to wait.
    trails: TrailWaits,
    /// The earthquakes' strips and shakes (`crate::quake_view`).
    quakes: crate::quake_view::Quakes,
    /// The light glows lit this frame (`view::effects::draw_glows`).
    glows: Vec<Glow>,
    /// The units seen losing hit points this frame, by slot.
    struck: Vec<u32>,
    /// The additive passes over the shots in flight this frame (`view::model_effects::Pass`).
    passes: Vec<view::model_effects::Pass>,
    /// The model effects' beams, splashes and teleports (`crate::model_effects`).
    models: crate::model_effects::State,
    /// The world's unit swaps already walked (`World::unit_swaps_logged`).
    swaps_seen: Option<u32>,
    /// The effects standing on units (`crate::unit_effects`).
    on_units: crate::unit_effects::State,
    /// The command confirmations' rings (`crate::confirmations`).
    rings: crate::confirmations::Rings,
    /// The marks of the selection's goals: rally flags, waypoints, marching lines
    /// (`crate::goal_marks`), and the lines' pixels' scratch.
    goal_marks: crate::goal_marks::State,
    goal_points: std::sync::Mutex<Vec<render::raster::Point2>>,
    /// The facing arrow of a right-button drag under way (`view::facing_arrow`), set each frame
    /// by [`Live::show_arrow`], and its texture, `textures\Unit Facing Arrow`.
    arrow: Option<view::facing_arrow::Arrow>,
    arrow_picture: Option<(u32, u32, Vec<u32>)>,
    /// Scratch for a model's triangles (`view::model::MODEL_INDICES_MAX`), taken by the band
    /// that draws model effects (the frame's bands draw at once).
    model_indices: std::sync::Mutex<Vec<u16>>,
}

/// The ground under `(x, y)` on `map`: its height and the mesh's normal (`view::slope`); `None`
/// off it.
fn ground(map: &rts_engine::map::Map<'_>, x: f32, y: f32) -> Option<(f32, [f32; 3])> {
    let height = map.height_at(x, y)?;
    let normal = view::slope::mesh_normal(map, x, y)?;
    assert!(height.is_finite(), "a height");
    assert!(normal.iter().all(|n| n.is_finite()), "a normal");
    Some((height, normal))
}

/// How unit `id` carries an emitter that stands at its tags of kind `tag` (`EEE3DParticleEmitter::
/// Update` 004ec812): at its first such tag, or at its own place without one or for the kind 21,
/// a body's as low as it has sunk; `None` once the unit is gone.
fn host(world: &game::world::World<'_>, id: u32, tag: u32) -> Option<view::effects::Host> {
    /// The tag kind that asks for the unit's own place.
    const NO_TAG: u32 = 0x15;
    let unit = world.unit(id)?;
    let tagged = (tag != NO_TAG).then(|| picked_tag(world, (unit, tag), 0.0)).flatten();
    let place = if unit.alive { unit_place(world, unit) } else { [unit.x, unit.y, unit.z] };
    let host = view::effects::Host {
        at: tagged.unwrap_or(place),
        hit_points: unit.alive && unit.hit_points > 0,
        dead: unit.action == game::death::DEAD,
    };
    assert!(host.at.iter().all(|v| v.is_finite()), "a unit somewhere");
    assert!(!(host.dead && unit.alive), "the living are not Dead");
    Some(host)
}

/// Whether `player` has the tile under `(x, y)` in sight.
pub(crate) fn in_sight(map: &rts_engine::map::Map<'_>, player: u8, (x, y): (f32, f32)) -> bool {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
    let (tx, ty) = (x.max(0.0) as u32, y.max(0.0) as u32);
    let seen = tx < map.side() && ty < map.side() && map.visibility(u32::from(player), tx, ty) >= 2;
    assert!(x.is_finite(), "a position");
    assert!(y.is_finite(), "a position");
    assert!(!seen || tx < map.side(), "seen on the map");
    assert!(!seen || ty < map.side(), "seen on the map");
    seen
}

/// Spawns record `kind` at `at` for a unit of model scale `scale`, with the next seed.
pub(crate) fn burst(
    effects: &mut Effects<'_>,
    (kinds, spawned): (&[Kind], &mut u32),
    kind: u16,
    at: [f32; 3],
    scale: f32,
) {
    burst_on(effects, (kinds, spawned), (kind, 0), at, scale);
}

/// [`burst`] on unit `unit` (0 for none): the emitters it makes are the unit's
/// ([`Effects::spawn_on`]).
fn burst_on(
    effects: &mut Effects<'_>,
    (kinds, spawned): (&[Kind], &mut u32),
    (kind, unit): (u16, u32),
    at: [f32; 3],
    scale: f32,
) {
    *spawned = spawned.wrapping_add(1);
    let seed = spawned.wrapping_mul(0x9e37_79b9);
    let spawn = Spawn { kind, at, velocity: [0.0; 3], scale, seed };
    let made =
        if unit == 0 { effects.spawn(kinds, spawn) } else { effects.spawn_on(kinds, spawn, unit) };
    assert!(scale > 0.0, "a unit with a size");
    assert!(at.iter().all(|v| v.is_finite()), "a burst somewhere");
    assert!(made as usize <= view::effects::PARTICLES_MAX, "within the pool");
}

/// Whose view a frame's effects are: the player, the game time played so far, and what the
/// player remembers of units lost to the fog.
pub type Viewed<'a> = (u8, std::time::Duration, &'a [game::remembered::Remembered]);

impl Live {
    /// Loads the library from the user's files under `root`, with empty pools, its textures
    /// `dropped` mip levels down (`MIP Levels to Drop`).
    pub fn load(root: &std::path::Path, dropped: u32) -> Live {
        let drops = crate::scene::Drops::new(root, dropped);
        let live = Live {
            library: Library::load_dropping(root, &drops),
            particles: vec![Particle::default(); view::effects::PARTICLES_MAX],
            emitters: vec![Emitter::default(); view::effects::EMITTERS_MAX],
            counts: Counts::default(),
            alive: Roster::default(),
            shots: crate::projectiles::Watch::default(),
            played: None,
            stepped: 0.0,
            strikes_seen: 0,
            exploding: 0,
            triggered: crate::trigger_effects::State::load(root),
            spawned: 0,
            farms: crate::farms::Farms::load(root, &drops),
            volcanoes: crate::volcano_view::Volcanoes::load(root, &drops),
            calamities: (crate::calamity_view::Records::load(root), Default::default()),
            calamity_events: Vec::new(),
            quakes: crate::quake_view::Quakes::load(root, &drops),
            glows: Vec::new(),
            struck: Vec::new(),
            timing: crate::calamity_timing::Timing::default(),
            dues: Vec::new(),
            trails: BTreeMap::new(),
            passes: Vec::new(),
            models: crate::model_effects::State::default(),
            swaps_seen: None,
            on_units: crate::unit_effects::State::default(),
            rings: crate::confirmations::Rings::load(root),
            goal_marks: crate::goal_marks::State::default(),
            goal_points: std::sync::Mutex::new(vec![
                render::raster::Point2 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    colour: 0
                };
                GOAL_POINTS_MAX
            ]),
            arrow: None,
            arrow_picture: crate::scene::picture(
                &root.join("game/data/textures/unit facing arrow.sst"),
            ),
            model_indices: std::sync::Mutex::new(vec![0; view::model::MODEL_INDICES_MAX]),
        };
        assert_eq!(live.counts.particles, 0, "nothing in flight yet");
        assert_eq!(live.counts.emitters, 0, "nothing burning yet");
        assert_eq!(live.particles.len(), view::effects::PARTICLES_MAX, "a whole particle pool");
        assert_eq!(live.emitters.len(), view::effects::EMITTERS_MAX, "a whole emitter pool");
        live
    }

    /// Sets the facing arrow the next frame draws, if a drag is under way
    /// ([`crate::command_drag::Control::arrow`]).
    pub fn show_arrow(&mut self, arrow: Option<view::facing_arrow::Arrow>) {
        assert!(arrow.is_none_or(|a| a.facing.is_finite()), "a facing");
        self.arrow = arrow;
        assert_eq!(self.arrow, arrow, "kept");
    }

    /// Hands in the terrain colours and the grid points' tints the scene draws the ground with,
    /// which the volcano's mountain is coloured from (`crate::volcano_view`).
    pub fn give_terrain(&mut self, colours: &[[u8; 3]], tints: &[[u8; 3]]) {
        self.volcanoes.give_terrain(colours, tints);
        assert!(colours.len() <= 256, "terrains indexed by a byte");
        assert!(tints.len() < 1 << 20, "a point a map corner");
    }

    /// Puts the effect detail and Show Blood in force for the frames to come
    /// ([`Library::set_options`]).
    pub fn apply_options(&mut self, effect_detail: u8, blood: bool) {
        let changed = self.library.set_options(effect_detail, blood);
        assert!(!changed || self.library.options == (effect_detail, blood), "in force");
    }

    /// The milliseconds of game time since the last frame, at most [`FRAME_MILLISECONDS_MAX`]:
    /// none while the game is paused.
    fn elapsed(&mut self, played: std::time::Duration) -> f32 {
        let since = self.played.map_or(std::time::Duration::ZERO, |p| played.saturating_sub(p));
        self.played = Some(played);
        let clamped = (since.as_secs_f32() * 1000.0).clamp(0.0, FRAME_MILLISECONDS_MAX);
        assert!((0.0..=FRAME_MILLISECONDS_MAX).contains(&clamped), "a bounded step");
        assert!(self.played == Some(played), "the clock moved on");
        assert!(clamped.is_finite(), "a number of milliseconds");
        self.stepped = clamped;
        clamped
    }

    /// Every effect on a unit replaced since the last frame (an upgrade's, a trigger's) goes on
    /// the new one: the effect manager's slot 5 (004fc92e, from `ReplaceUnitEverywhere_00546f84`)
    /// runs each effect's slot 8 (`EEEffect::ReplaceUnit` 004f9a02).
    fn follow_swaps(&mut self, world: &game::world::World<'_>) {
        let logged = world.unit_swaps_logged();
        let seen = self.swaps_seen.replace(logged).unwrap_or(logged);
        for swap in (seen.min(logged)..logged).filter_map(|n| world.unit_swap_logged(n)) {
            let pair = (swap.old, swap.new);
            Effects::resume(&mut self.particles, &mut self.emitters, self.counts)
                .replace_unit(pair);
            self.triggered.replace_unit(pair);
            self.models.replace_unit(pair);
            self.on_units.replace_unit(pair);
        }
        assert_eq!(self.swaps_seen, Some(logged), "walked to the last");
    }

    /// One frame of effects from `world` as `player` sees it, `played` the game time played so
    /// far: the burning, the newly dead and the shots just landed spawn theirs, the person's
    /// `clicks` their rings, the farms `remembered` in the fog show, then everything steps by the
    /// game time since the last frame.
    pub fn feed(
        &mut self,
        units: &crate::scene::Units,
        world: &game::world::World<'_>,
        (player, played, remembered): Viewed<'_>,
        clicks: &mut Vec<crate::confirmations::Click>,
    ) {
        let elapsed = self.elapsed(played);
        self.follow_swaps(world);
        self.rings.feed(clicks, (world, units, player), elapsed);
        self.goal_marks.feed(world, player, &self.library, elapsed);
        self.farms.feed(world, (player, remembered), elapsed);
        assert!(units.by_class.len() < 1 << 16, "classes are named by u16");
        let Live {
            library,
            particles,
            emitters,
            counts,
            alive,
            shots,
            spawned,
            strikes_seen,
            glows,
            struck,
            models,
            passes,
            triggered,
            ..
        } = self;
        glows.clear();
        struck.clear();
        let (calamities, calamity_events) = (&mut self.calamities, &mut self.calamity_events);
        let mut effects = Effects::resume(particles, emitters, *counts);
        effects.wind_yaw = world.wind_yaw();
        let kinds = library.kinds.as_slice();
        let scale_of = |class: u16| units.by_class.get(&class).map_or(1.0, |(_, s)| *s).max(0.1);
        let frame = (&mut *alive, &mut *spawned, elapsed, (&mut *glows, &mut *struck));
        burn(&mut effects, library, world, (player, &scale_of), frame);
        alive.finish();
        deaths(&mut effects, (library, &mut *spawned), (world, player), (&alive.gone, scale_of));
        land(&mut effects, (library, &mut *spawned), (world, player), &shots.landed(world));
        let fired = (&mut *strikes_seen, &mut models.pending);
        crate::strike_effects::feed(&mut effects, (library, &mut *spawned), (world, player), fired);
        let made = (&*library, &mut *spawned);
        crate::strike_effects::explosions(&mut effects, made, (world, player), &mut self.exploding);
        let flying = crate::projectiles::flights(world, player);
        pulses((library, units), world, &flying, (glows, passes));
        trails(&mut effects, (library, &mut *spawned), world, (&flying, &mut self.trails));
        let kept = &mut self.on_units;
        triggered.feed(&mut effects, (library, spawned), (world, player, elapsed), kept);
        let (records, watch) = calamities;
        let blown = (struck.as_slice(), &mut models.pending);
        hurricane_lightning(&mut effects, (kinds, &mut *spawned), world, records, blown);
        watch.step(world.calamities(), calamity_events);
        for event in calamity_events.iter() {
            let made = (kinds, &mut *spawned, &mut *models, &mut self.volcanoes);
            calamity_graphic(&mut effects, made, (world, player), records, event);
        }
        cries(&mut effects, (library, &mut *spawned), (world, player), (records, calamity_events));
        let lasts = |record: u16| {
            library.gates.get(usize::from(record)).map_or(0, |g| g.lifetime_milliseconds)
        };
        self.dues = self.timing.step(world, records, &lasts);
        for due in &self.dues {
            if in_sight(world.map(), player, (due.at[0], due.at[1])) {
                burst(&mut effects, (kinds, &mut *spawned), due.graphic, due.at, 1.0);
            }
        }
        self.volcanoes.feed(world.map(), elapsed);
        let class_effect = |class: u16, pick: fn(&Classes) -> Option<u16>| {
            library.classes.get(usize::from(class)).and_then(pick)
        };
        let splash_of = |class: u16| class_effect(class, |c| c.splash);
        let heal_of = |class: u16| class_effect(class, |c| c.heal);
        crate::model_effects::splashes(
            &mut effects,
            (kinds, &mut *spawned),
            (world, player, elapsed),
            (&splash_of, &mut models.splashes),
        );
        crate::model_effects::heals(
            &mut effects,
            kinds,
            (world, player, elapsed),
            &heal_of,
            models,
        );
        crate::model_effects::shots(kinds, (world, player, elapsed), records, models);
        crate::model_effects::teleports(
            &mut effects,
            (kinds, &mut *spawned),
            (world, player),
            records,
            models,
        );
        let fed = (kinds, &mut *spawned);
        self.on_units.feed(&mut effects, fed, (world, player, elapsed), (&*records, library));
        let under = |x: f32, y: f32| ground(world.map(), x, y);
        effects.follow(kinds, &|unit, tag| host(world, unit, tag));
        effects.update(kinds, elapsed, &under);
        *counts = effects.counts();
        self.quakes.feed(world, &self.calamities.0, player);
        assert!(alive.living() as usize <= world.units().len(), "the living are units");
        assert!(passes.len() <= world.shots().len(), "passes over shots in flight");
        assert!(counts.particles as usize <= particles.len(), "within the pool");
        assert!(counts.emitters as usize <= emitters.len(), "within the pool");
    }

    /// The storms over the map, as they are heard (`crate::storm_sounds`).
    pub fn storms(&self) -> Vec<crate::storm_sounds::Heard> {
        self.triggered.heard(&self.library.kinds)
    }

    /// The effects that may sound after the last [`Live::feed`] (`crate::effect_sounds`): the
    /// emitters, a free-standing one only as it begins, and the effects on units.
    pub fn sounding(&self) -> Vec<crate::effect_sounds::Source> {
        use crate::effect_sounds::Source;
        let count = (self.counts.emitters as usize).min(self.emitters.len());
        let mut sources: Vec<Source> = self.emitters[..count]
            .iter()
            .filter(|e| e.key() != 0 || e.began(self.stepped))
            .map(|e| {
                let ([x, y, _], key) = (e.position(), Some(e.key()).filter(|k| *k != 0));
                Source { record: e.kind(), key, at: [x, y], frame: 0, emitter: true }
            })
            .collect();
        sources.extend(self.on_units.held.iter().map(|held| {
            let ([x, y, _], key) = (held.effect.place, Some(u64::from(held.effect.unit)));
            let frame = held.effect.frame();
            Source { record: held.effect.kind, key, at: [x, y], frame, emitter: false }
        }));
        assert!(sources.len() <= count + self.on_units.held.len(), "an effect each at most");
        assert!(sources.iter().all(|s| s.key != Some(0)), "a key is never 0");
        sources
    }

    /// Tints the placed units of `live` that a Time Warp blinks (`crate::warp_blink`).
    pub fn tint_warped(&self, world: &game::world::World<'_>, live: &mut [crate::scene::Placed]) {
        let gates = &self.library.gates;
        let first = |class: u8| {
            let record = self.calamities.0.get(class)?.first?;
            gates.get(usize::from(record)).map(|g| g.lifetime_milliseconds)
        };
        let tinted = crate::warp_blink::tint(world, &first, live);
        assert!(tinted <= live.len(), "each placed unit once");
    }

    /// Moves `camera` by the earthquakes' shakes `world` drew since the last frame
    /// (`crate::quake_view`).
    pub fn shake(&mut self, world: &game::world::World<'_>, camera: &mut view::scene::Camera) {
        self.quakes.shake(world, &self.calamities.0, camera);
        assert!(camera.target.0.is_finite(), "a point on numbers");
    }

    /// Records the goal marks' marching lines into `list`.
    fn draw_goal_lines<'t>(
        &'t self,
        camera: &view::scene::Camera,
        list: &mut render::command::List<'_, '_, 't>,
    ) {
        let (lines, above) = (self.goal_marks.lines(), self.library.line_above);
        if !lines.is_empty() {
            let mut points =
                self.goal_points.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            view::goal_marks::draw_lines((lines, above), camera, list, &mut points);
        }
        assert!(lines.is_empty() || !self.library.kinds.is_empty(), "marks of its records");
        assert!(lines.len() < 1 << 16, "bounded by the goals shown");
    }

    /// Records the goal marks' icons into `list`.
    fn draw_goal_icons<'t>(
        &'t self,
        (camera, sun): (&view::scene::Camera, &view::model::Sun),
        list: &mut render::command::List<'_, '_, 't>,
    ) {
        let kinds = self.library.kinds.as_slice();
        let icons: Vec<view::goal_marks::Icon> = self.goal_marks.icons().copied().collect();
        if !icons.is_empty() {
            let shape = |record: u16| self.library.shape(record);
            let mut model_indices = self.model_scratch();
            view::goal_marks::draw_icons(
                &icons,
                kinds,
                &shape,
                (camera, sun),
                list,
                &mut model_indices,
            );
        }
        assert!(icons.is_empty() || !kinds.is_empty(), "marks of the library's records");
        assert!(icons.len() < 1 << 16, "bounded by the goals shown");
    }

    /// The models' index scratch, held for a draw.
    fn model_scratch(&self) -> std::sync::MutexGuard<'_, Vec<u16>> {
        let held = self.model_indices.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(held.len() >= view::model::MODEL_INDICES_MAX, "room for a model's triangles");
        held
    }

    /// Records the effects `pass` draws into `list` from `camera`, batching through `scratch`
    /// (`view::effects::Pass`: the original files each effect on the list of the pass its class
    /// draws in). Returns the quads recorded.
    pub fn draw<'t>(
        &'t self,
        pass: Pass,
        camera: &view::scene::Camera,
        (list, models): (&mut render::command::List<'_, '_, 't>, &[model::Model<'_>]),
        scratch: (&mut [render::raster::Vertex], &mut [u16]),
    ) -> u32 {
        let fog = camera.fog();
        let sun = view::model::Sun { fog, ..view::model::Sun::units_at(camera.time_of_day) };
        assert!(sun.ambient[2] > 0.0 && sun.direct[0] > 0.0, "the units' light");
        assert_eq!(sun.fog.is_none(), camera.lens == view::scene::Lens::Orthographic, "fog");
        match pass {
            Pass::Terrain => {
                self.volcanoes.draw(camera, &sun, list);
                self.draw_models(pass, (camera, &sun), list);
                if !self.rings.alive.is_empty() {
                    self.rings.draw(camera, list, &mut self.model_scratch());
                }
                self.draw_goal_lines(camera, list);
                0
            }
            Pass::Shadows => {
                self.farms.draw(camera, &sun, list);
                self.quakes.draw(camera, list);
                0
            }
            Pass::Units => {
                let recorded = self.draw_quads(pass, camera, list, scratch);
                self.draw_models(pass, (camera, &sun), list);
                self.draw_on_units(pass, (camera, &sun), list);
                if !self.passes.is_empty() {
                    let texture = |record: u16| self.library.picture(record);
                    view::model_effects::draw_passes(
                        &self.passes,
                        (models, &texture),
                        (camera, &sun),
                        list,
                        &mut self.model_scratch(),
                    );
                }
                recorded
            }
            Pass::Water => {
                let (vertices, indices) = scratch;
                let room = (&mut *vertices, &mut *indices);
                let recorded = self.draw_quads(pass, camera, list, room);
                self.draw_floating((camera, &sun), list, (vertices, indices));
                recorded
            }
        }
    }

    /// Records the particles, sprites and ripples `pass` draws. Returns the quads recorded.
    fn draw_quads<'t>(
        &'t self,
        pass: Pass,
        camera: &view::scene::Camera,
        list: &mut render::command::List<'_, '_, 't>,
        scratch: (&mut [render::raster::Vertex], &mut [u16]),
    ) -> u32 {
        let in_flight = &self.particles[..self.counts.particles as usize];
        let texture = |record: u16, frame: u32| self.library.texture(record, frame);
        let kinds = self.library.kinds.as_slice();
        let shown = (in_flight, Some(pass));
        let recorded = view::effects::draw(shown, (kinds, &texture), camera, list, scratch);
        assert!(in_flight.len() <= view::effects::PARTICLES_MAX, "within the pool");
        assert!(recorded as usize <= in_flight.len() * 3, "three quads a particle at most");
        recorded
    }

    /// Records the particles drawn as models, and the beams, that `pass` draws.
    fn draw_models<'t>(
        &'t self,
        pass: Pass,
        (camera, sun): (&view::scene::Camera, &view::model::Sun),
        list: &mut render::command::List<'_, '_, 't>,
    ) {
        let in_flight = &self.particles[..self.counts.particles as usize];
        let kinds = self.library.kinds.as_slice();
        let beams = if pass == Pass::Water { self.models.drawn.as_slice() } else { &[] };
        let shown = |p: &Particle| {
            let kind = kinds.get(usize::from(p.kind));
            kind.is_some_and(|k| matches!(k, Kind::Model(_)) && Pass::of(k) == pass)
        };
        let any = in_flight.iter().any(shown);
        if any || !beams.is_empty() {
            let shape = |record: u16| self.library.shape(record);
            view::model_effects::draw(
                (in_flight, beams, Some(pass)),
                kinds,
                &shape,
                camera,
                sun,
                list,
                &mut self.model_scratch(),
            );
        }
        if any && pass == Pass::Water {
            let smoke = |record: u16| self.library.smoke(record);
            let lit = (camera, sun);
            view::blasts::draw(in_flight, kinds, &smoke, lit, list, &mut self.model_scratch());
        }
        assert!(beams.is_empty() || pass == Pass::Water, "the beams over the water");
        assert!(pass != Pass::Shadows, "no model effect among the shadows");
    }

    /// Records the effects standing on units that `pass` draws.
    fn draw_on_units<'t>(
        &'t self,
        pass: Pass,
        (camera, sun): (&view::scene::Camera, &view::model::Sun),
        list: &mut render::command::List<'_, '_, 't>,
    ) {
        let kinds = self.library.kinds.as_slice();
        let mut on_units = self.on_units.shown();
        on_units.retain(|e| kinds.get(usize::from(e.kind)).is_some_and(|k| Pass::of(k) == pass));
        if on_units.is_empty() {
            return;
        }
        let shape = |record: u16| self.library.shape(record);
        let mut model_indices = self.model_scratch();
        view::unit_effects::draw(&on_units, kinds, &shape, (camera, sun), list, &mut model_indices);
        let picture = |record: u16| self.library.picture(record);
        view::unit_effects::draw_pulses(&on_units, (kinds, &picture), camera, list);
        assert!(!kinds.is_empty(), "effects of the library's records");
        assert!(pass == Pass::Units || pass == Pass::Water, "the two passes that have any");
    }

    /// Records what the water's pass draws beside the particles: the triggers' weather, the
    /// glows, the models in the air, the hurricanes and pulses, the goals' icons and the arrow of
    /// a building being turned.
    fn draw_floating<'t>(
        &'t self,
        (camera, sun): (&view::scene::Camera, &view::model::Sun),
        list: &mut render::command::List<'_, '_, 't>,
        (vertices, indices): (&mut [render::raster::Vertex], &mut [u16]),
    ) {
        let kinds = self.library.kinds.as_slice();
        self.triggered.draw(kinds, camera, list, (&mut *vertices, &mut *indices));
        let texture = |record: u16, frame: u32| self.library.texture(record, frame);
        let room = (vertices, indices);
        let lit = view::effects::draw_glows(&self.glows, (kinds, &texture), camera, list, room);
        assert!(lit as usize <= self.glows.len(), "a quad a glow at most");
        self.draw_models(Pass::Water, (camera, sun), list);
        self.draw_on_units(Pass::Water, (camera, sun), list);
        self.draw_goal_icons((camera, sun), list);
        if let Some(arrow) = &self.arrow {
            let texture = self.arrow_picture.as_ref().map(|(width, height, texels)| {
                assert_eq!(texels.len(), (*width * *height) as usize, "a whole picture");
                render::raster::Texture { width: *width, height: *height, texels, levels: &[] }
            });
            let triangles = view::facing_arrow::draw(arrow, texture.as_ref(), camera, list);
            assert!(triangles <= 2, "one quad");
        }
    }
}

/// The height the Resonator's graphic stands at (`EECCAreaEffect::Begin` 004a98ed): 0 when the
/// tile under its source (`World::calamity_source`, `EECCLeprosy::GetSourceLocation` 004ab59a:
/// its caster's position) is water (classes 1 and 10), else the ground's height under the
/// calamity's own point `at`.
fn area_effect_height(
    world: &game::world::World<'_>,
    serial: crate::calamity_view::Key,
    at: (f32, f32),
) -> Option<f32> {
    let calamity = world.calamities().iter().find(|c| crate::calamity_view::key(c) == serial)?;
    let [x, y, _] = world.calamity_source(calamity);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "tested")]
    let tile = (x >= 0.0 && y >= 0.0).then(|| world.map().tile(x as u32, y as u32)).flatten()?;
    let height =
        if [1, 10].contains(&tile.class) { 0.0 } else { world.map().height_at(at.0, at.1)? };
    assert!(height.is_finite(), "a height");
    assert!(at.0.is_finite() && at.1.is_finite(), "a point");
    Some(height)
}

/// Makes what a volcano's rise or a famine's start lays over its place rather than at one point
/// ([`volcano_graphics`], [`famine_graphics`]). Returns whether `event` was one of them.
fn laid_graphics(
    effects: &mut Effects<'_>,
    (kinds, spawned): (&[Kind], &mut u32),
    (world, player): (&game::world::World<'_>, u8),
    records: &crate::calamity_view::Records,
    event: &crate::calamity_view::Event,
) -> bool {
    use crate::calamity_view::Event;
    use game::calamity::{KIND_FAMINE, KIND_VOLCANO};
    assert!(kinds.len() < 1 << 16, "records are named by u16");
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player");
    match *event {
        Event::Rose { class, serial, at } => {
            let Some(record) = records.get(class).filter(|r| r.kind == KIND_VOLCANO) else {
                return false;
            };
            volcano_graphics(effects, (kinds, spawned), (world, player), record, (serial, at));
            true
        }
        Event::Started { class, serial, .. } => {
            let record = records.get(class).filter(|r| r.kind == KIND_FAMINE);
            let Some(first) = record.and_then(|r| r.first) else { return false };
            famine_graphics(effects, (kinds, spawned), (world, player), (first, serial), records);
            true
        }
        _ => false,
    }
}

/// Spawns what calamity `event` shows (`crate::calamity_view`), where `player` sees it: a
/// start's graphic at the calamity's point, an infection's on the infected unit; and takes
/// an ended calamity's kept graphic away.
fn calamity_graphic(
    effects: &mut Effects<'_>,
    made: (
        &[Kind],
        &mut u32,
        &mut crate::model_effects::State,
        &mut crate::volcano_view::Volcanoes,
    ),
    (world, player): (&game::world::World<'_>, u8),
    records: &crate::calamity_view::Records,
    event: &crate::calamity_view::Event,
) {
    use crate::calamity_view::{Event, graphic_height, infection_graphic, start_graphic};
    let (kinds, spawned, models, volcanoes) = made;
    let unit_at = |unit: u32| world.unit(unit).filter(|u| u.alive).map(|u| (u.x, u.y));
    let mut owner = None;
    if laid_graphics(effects, (kinds, &mut *spawned), (world, player), records, event) {
        return;
    }
    let (graphic, at, caster, lifted) = match *event {
        Event::Started { class, serial, caster, at, target, height } => {
            let record = records.get(class);
            // Fire's goes on its unit (`calamity_view::target_graphic`).
            if let Some(kind) = record.and_then(|r| crate::calamity_view::target_graphic(r, caster))
            {
                (Some(kind), unit_at(target), caster, None)
            } else {
                // Time Warp's goes to above its unit (`EECCTimeWarp::Begin` 004ac886).
                let warped = world
                    .unit(target)
                    .filter(|_| record.is_some_and(|r| r.kind == game::calamity::KIND_TIME_WARP));
                if let Some(unit) = warped {
                    let first = record.and_then(|r| r.first);
                    let to = crate::warp_view::warp_point(world, unit);
                    if let Some(first) =
                        first.filter(|_| in_sight(world.map(), player, (to[0], to[1])))
                    {
                        shoot(effects, (kinds, spawned), world, (first, caster, to));
                    }
                    return;
                }
                let start = record.and_then(|r| start_graphic(r, caster, at));
                let lifted = record
                    .and_then(|r| crate::calamity_view::start_height(world.map(), r, at, height));
                // The Resonator keeps its graphic until its `End` (`+0x74`, 004a98ed), and
                // stands it at 0 when its source's tile is water ([`area_effect_height`]).
                let area = record.is_some_and(|r| r.kind == game::calamity::KIND_AREA_EFFECT);
                let lifted = if area { area_effect_height(world, serial, at) } else { lifted };
                owner = area.then_some(serial);
                (start.map(|s| s.0), start.map(|s| s.1), caster, lifted)
            }
        }
        Event::Ended { class, serial } => {
            // `EECCAreaEffect::End` (004a9a35) takes its kept graphic away (`FUN_004fbeb2`).
            let area =
                records.get(class).is_some_and(|r| r.kind == game::calamity::KIND_AREA_EFFECT);
            if area {
                models.ended.push(serial);
            }
            return;
        }
        Event::Staged { class, unit, back, .. } => {
            // Time Warp's fourth graphic at half its unit's height, as it lifts it (`Update`
            // 004ad00d) and as it puts it back (004acc75), and its "in" where it comes down
            // (`PlayEffect` 004acb8a), above the unit by its height and 0.2
            // (`crate::warp_view`). The "out" came as the first graphic ended
            // (`crate::calamity_timing`).
            let record = records.get(class).filter(|r| r.kind == game::calamity::KIND_TIME_WARP);
            let unit = world.unit(unit);
            if let (Some(u), Some(fourth)) = (unit, record.and_then(|r| r.fourth))
                && in_sight(world.map(), player, (u.x, u.y))
            {
                let half = crate::warp_view::unit_height(world, u) * 0.5;
                burst(effects, (kinds, &mut *spawned), fourth, [u.x, u.y, u.z + half], 1.0);
            }
            let graphic =
                record.filter(|_| back).and_then(|r| crate::calamity_view::warp_graphic(r, back));
            let warped = unit.map(|u| crate::warp_view::warp_point(world, u));
            (graphic, warped.map(|p| (p[0], p[1])), u32::MAX, warped.map(|p| p[2]))
        }
        Event::Rose { class, at, .. } => {
            let storm = records.get(class).and_then(crate::calamity_view::storm_graphic);
            (storm, Some(at), u32::MAX, None)
        }
        Event::Infected { class, caster, unit } => {
            (records.get(class).and_then(infection_graphic), unit_at(unit), caster, None)
        }
    };
    let (Some(kind), Some(at)) = (graphic, at) else { return };
    if usize::from(kind) >= kinds.len() || !in_sight(world.map(), player, at) {
        return;
    }
    // The volcano's mountain is a mesh of its own (`crate::volcano_view`), standing on the
    // ground whatever the height.
    if volcanoes.knows(kind) {
        volcanoes.start(kind, at);
        return;
    }
    let Some(height) = lifted.or_else(|| graphic_height(world.map(), at)) else { return };
    let point = [at.0, at.1, height];
    // A beam made at a point (`FUN_004fb6d4` with type 64) runs from the unit it is made with,
    // the caster, to the point (`EEE3DTracerBeam` 004f2878).
    if let Some(Kind::Model(model)) = kinds.get(usize::from(kind))
        && matches!(model.look, view::model_effects::Look::Beam(_))
    {
        let ask = (kind, caster, crate::model_effects::End::Point(point));
        match owner {
            Some(key) => models.owned.push((ask, key)),
            None => models.pending.push(ask),
        }
        return;
    }
    if matches!(kinds.get(usize::from(kind)), Some(Kind::Sprite(s)) if s.speed > 0.0) {
        shoot(effects, (kinds, spawned), world, (kind, caster, point));
        return;
    }
    burst(effects, (kinds, spawned), kind, point, 1.0);
    assert!(height.is_finite(), "a height");
}

/// A volcano's other graphics as its mountain's unit appears (`EECCVolcano::Update` 004ade18
/// makes its third and second, class `+0x30` and `+0x2c`, on the volcano: the smoke of its
/// crater): at the height the calamity gave its mountain less 0.9 (`FUN_004ad9c5`).
fn volcano_graphics(
    effects: &mut Effects<'_>,
    (kinds, spawned): (&[Kind], &mut u32),
    (world, player): (&game::world::World<'_>, u8),
    record: &crate::calamity_view::Record,
    (serial, at): (crate::calamity_view::Key, (f32, f32)),
) {
    let found = world.calamities().iter().find(|c| crate::calamity_view::key(c) == serial);
    let raised = found.map_or(0.0, |c| c.height - 0.9);
    let z = ground(world.map(), at.0, at.1).map_or(0.0, |g| g.0).max(raised);
    if !in_sight(world.map(), player, at) {
        return;
    }
    for kind in [record.third, record.second].into_iter().flatten() {
        burst(effects, (kinds, &mut *spawned), kind, [at.0, at.1, z], 1.0);
    }
    assert!(z.is_finite(), "a height");
    assert!(record.kind == game::calamity::KIND_VOLCANO, "the volcano's");
}

/// The famine's swarms (`EECCLeprosy::DrawTileGraphics` 004ab812): one from the calamity's
/// source to a random point of each tile of its square, at the tile's lowest corner's height.
/// The draws that place them in the original are the synchronized generator's, which the
/// simulation makes (`game::calamity`, `lay_famine`); the view's own stand in for their values
/// **[port]**.
fn famine_graphics(
    effects: &mut Effects<'_>,
    (kinds, spawned): (&[Kind], &mut u32),
    (world, player): (&game::world::World<'_>, u8),
    (kind, serial): (u16, crate::calamity_view::Key),
    records: &crate::calamity_view::Records,
) {
    let found = world.calamities().iter().find(|c| crate::calamity_view::key(c) == serial);
    let Some(calamity) = found else { return };
    let from = world.calamity_source(calamity);
    let map = world.map();
    let reach = records.get(calamity.class).map_or(0, |r| r.reach);
    assert!(reach <= 16, "a radius of a few tiles");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
    let (cx, cy) = (calamity.x.max(0.0) as u32, calamity.y.max(0.0) as u32);
    for x in cx.saturating_sub(reach)..=(cx + reach).min(map.side() - 1) {
        for y in cy.saturating_sub(reach)..=(cy + reach).min(map.side() - 1) {
            *spawned = spawned.wrapping_add(1);
            let seed = spawned.wrapping_mul(0x9e37_79b9);
            let mut random = view::effects::Random::new(seed ^ 0x2545_f491);
            #[allow(clippy::cast_precision_loss, reason = "a map's tiles")]
            let to = [x as f32 + random.fraction(), y as f32 + random.fraction(), map.lowest(x, y)];
            if in_sight(map, player, (to[0], to[1])) {
                let velocity = core::array::from_fn(|i| to[i] - from[i]);
                effects.spawn(kinds, Spawn { kind, at: from, velocity, scale: 1.0, seed });
            }
        }
    }
    assert!(from.iter().all(|v| v.is_finite()), "a source");
}

/// Sends the linear projectile `kind` from unit `caster`'s weapon mount, or its aim point
/// without one, to `to` (`EEE2DLinearProjectile`'s constructor from a unit to a point, 004dc446).
fn shoot(
    effects: &mut Effects<'_>,
    (kinds, spawned): (&[Kind], &mut u32),
    world: &game::world::World<'_>,
    (kind, caster, to): (u16, u32, [f32; 3]),
) {
    let Some(source) = world.unit(caster) else { return };
    let at = crate::model_effects::mount_point(world, source);
    let velocity: [f32; 3] = core::array::from_fn(|i| to[i] - at[i]);
    *spawned = spawned.wrapping_add(1);
    let seed = spawned.wrapping_mul(0x9e37_79b9);
    effects.spawn(kinds, Spawn { kind, at, velocity, scale: 1.0, seed });
    assert!(to.iter().all(|v| v.is_finite()), "a point");
    assert!(velocity.iter().all(|v| v.is_finite()), "a line");
}

/// A unit as a frame saw it: where it stood, its class, its hit points, and whether its damage
/// effect has been made on it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Seen {
    x: f32,
    y: f32,
    class: u16,
    hit_points: u32,
    damaged: bool,
    /// Milliseconds since the unit's last ripple (its `+0x2b4`, `FUN_00624d47`).
    ripple_clock: f32,
    /// Milliseconds its light glows have run (`EEE2DLightGlow +0x60`): from 0 as it is first
    /// seen, by the frame's milliseconds.
    glow_clock: f32,
}

/// Whether a unit carries its damage effect now (`EEUnit::SetHitPoints` 006172bc): one it
/// carried stays on it while it lives (`EEEDamagedEffect::Update` 004f8048 burns by the share
/// each frame, and none when healed), and one is made only when a change of hit points takes
/// a unit that is not a complex unit, or a complex unit whose construction is finished
/// (`+0x340`), from a share at or above the record's threshold to one below it, still alive.
/// So a foundation, which starts at 1 hit point and is built up, never burns while it is
/// built, and neither does a unit first seen damaged. The shares are the original's:
/// `hp × (1 / maximum)` in `f32`.
fn damage_effect(
    threshold: f32,
    before: Option<Seen>,
    (hit_points, maximum, finished): (u32, u32, bool),
) -> bool {
    let Some(before) = before else { return false };
    if before.damaged {
        return true;
    }
    #[allow(clippy::cast_precision_loss, reason = "hit points are small")]
    let (inverse, old, new) =
        (1.0 / maximum.max(1) as f32, before.hit_points as f32, hit_points as f32);
    let crossed = threshold <= old * inverse && new * inverse < threshold;
    let made = finished && hit_points >= 1 && crossed;
    assert!(!made || hit_points < before.hit_points, "only a loss crosses down");
    assert!(!made || threshold > 0.0, "a share below a positive threshold");
    made
}

/// Whether the damage effect a unit carried as it died goes on over its body: a damage smoke
/// (`EEE3DDamageSmoke::Update` 004e30fc) asks only for the share and whether the action is Dead
/// (6003), so a wreck, and an aircraft on its way down, smokes at its fastest until then; the
/// fires of type 62 burn on no unit without hit points (004f8048).
fn wreck_smokes(library: &Library, unit: &game::units::Unit) -> bool {
    assert!(!unit.alive, "a body");
    let record = library.classes.get(usize::from(unit.class)).and_then(|c| c.damage);
    let kind = record.and_then(|r| library.kinds.get(usize::from(r)));
    let smokes = matches!(kind, Some(Kind::Smoke { .. }));
    assert!(!smokes || record.is_some(), "a record of its class");
    smokes && unit.action != game::death::DEAD
}

/// The share of its hit points below which `class` takes its damage effect, when it has one.
fn damage_threshold(library: &Library, class: u16) -> Option<f32> {
    let record = library.classes.get(usize::from(class))?.damage?;
    let threshold = match library.kinds.get(usize::from(record))? {
        Kind::Damaged { threshold, .. } | Kind::Smoke { threshold, .. } => *threshold,
        _ => 0.0,
    };
    assert!(threshold.is_finite(), "a share");
    assert!(usize::from(record) < library.kinds.len(), "a record of the table");
    Some(threshold)
}

/// Whether `unit`, first seen this frame, took another's place and burns as that one would
/// ([`burns_anew`]): the unit the swap log names as replaced, by its class as last seen.
fn relit(
    library: &Library,
    world: &game::world::World<'_>,
    alive: &Roster<Seen>,
    unit: &game::units::Unit,
) -> bool {
    if !unit.alive || unit.foundation || damage_threshold(library, unit.class).is_none() {
        return false;
    }
    let logged = world.unit_swaps_logged();
    let kept = u32::try_from(game::unit_swaps::SWAPS_MAX).expect("a bounded log");
    let mut swaps = (logged.saturating_sub(kept)..logged).filter_map(|n| world.unit_swap_logged(n));
    let Some(swap) = swaps.find(|s| s.new == unit.id) else { return false };
    assert_ne!(swap.old, unit.id, "another unit's place");
    let old = alive.last_of(swap.old).map_or(unit.class, |seen| seen.class);
    let maximum = world.kind(unit.owner, unit.class).hit_points;
    let thresholds = (damage_threshold(library, old), damage_threshold(library, unit.class));
    burns_anew(thresholds, (unit.hit_points, maximum))
}

/// Whether a unit rebuilt as another class or for another owner, its construction finished, is
/// given a damage effect as it is made: when the old class and the new both have one and the
/// share of its hit points is below the old class's threshold (the ends of
/// `ReplaceUnitWithClass_0062f192` and `ChangeUnitOwner_00638670`). The share is the new unit's,
/// which the old one's was but for a rounded hit point **[port]**.
fn burns_anew((old, new): (Option<f32>, Option<f32>), (hit_points, maximum): (u32, u32)) -> bool {
    let (Some(threshold), Some(_)) = (old, new) else { return false };
    #[allow(clippy::cast_precision_loss, reason = "hit points are small")]
    let share = hit_points as f32 / maximum.max(1) as f32;
    assert!(share.is_finite(), "a share of the hit points");
    assert!(threshold.is_finite(), "a share to be below");
    share < threshold
}

/// Keeps every damaged unit `player` sees burning, lights its glows, and records every unit in
/// `alive`: where it stands, its class, its hit points, and whether its damage effect was made
/// ([`damage_effect`]). Held units (carried, garrisoned) live but are out of sight.
fn burn(
    effects: &mut Effects<'_>,
    library: &Library,
    world: &game::world::World<'_>,
    (player, scale_of): (u8, &dyn Fn(u16) -> f32),
    (alive, spawned, elapsed, (glows, struck)): Frame<'_>,
) {
    let (units, map) = (world.units(), world.map());
    alive.begin(units);
    for (slot, unit) in (0u32..).zip(units) {
        let classes = library.classes.get(usize::from(unit.class)).copied().unwrap_or_default();
        let threshold = damage_threshold(library, unit.class).unwrap_or(0.0);
        let maximum = world.kind(unit.owner, unit.class).hit_points;
        let before = alive.before(slot, unit.id).copied();
        let damaged = if !unit.alive {
            let carried = alive.body(slot, unit.id).is_some_and(|b| b.damaged);
            carried && wreck_smokes(library, unit)
        } else if before.is_none() {
            relit(library, world, alive, unit)
        } else {
            let now = (unit.hit_points, maximum, !unit.foundation);
            damage_effect(threshold, before, now)
        };
        let ripple_clock = ripples(
            &mut *effects,
            (library, &mut *spawned),
            (unit, before.as_ref()),
            (world, player, elapsed),
        );
        let glow_clock = before.map_or(0.0, |b| b.glow_clock + elapsed);
        let seen = Seen {
            x: unit.x,
            y: unit.y,
            class: unit.class,
            hit_points: unit.hit_points,
            damaged,
            ripple_clock,
            glow_clock,
        };
        alive.push(unit.id, unit.alive, seen);
        let shown = !unit.held && in_sight(map, player, (unit.x, unit.y));
        if let Some(glow) = classes.glow.filter(|_| shown) {
            light(world, (unit, player), (glow, glow_clock), glows);
        }
        // Every hit that takes hit points off a unit plays its class's hit effect on it
        // (`EEUnit::SetHitPoints` 006172bc, before the new hit points are stored); the view
        // sees the loss between two frames, so several hits in a frame play one **[port]**.
        let struck_now = before.is_some_and(|b| unit.hit_points < b.hit_points);
        if struck_now && shown {
            struck.push(slot);
        }
        if let Some(hit) = classes.hit.filter(|_| struck_now && shown) {
            let s = scale_of(unit.class);
            *spawned = spawned.wrapping_add(1);
            let draw = view::effects::Random::new(spawned.wrapping_mul(0x2545_f491)).fraction();
            // At a random impact tag of the model (`EEE2DImpact::PickTagPoint` 004da7b2); a model
            // without one is struck at its middle **[port]**.
            let middle = || {
                let z = ground(map, unit.x, unit.y).map_or(0.0, |g| g.0).max(unit.z) + s * 0.5;
                [unit.x, unit.y, z]
            };
            let at = impact_point(world, unit, draw).unwrap_or_else(middle);
            burst(effects, (&library.kinds, &mut *spawned), hit, at, s);
        }
        if !damaged || !shown {
            continue;
        }
        let Some(damage) = classes.damage else { continue };
        keep_damage(effects, library, world, (unit, damage));
    }
    assert!(alive.now.len() == units.len(), "a slot per unit");
    assert!(alive.now.iter().zip(units).all(|(e, u)| e.id == u.id), "slot by slot");
    assert!(alive.gone.is_empty() || !alive.last.is_empty(), "the dead were seen");
}

/// The plasma pulses and the additive passes riding the shots `player` sees in flight, from each
/// shooter class's effect 12 (`LaunchProjectile_0062028b` makes it on each projectile): a sprite
/// (`EEE2DPlasmaPulse::Update` 004dec3e: each frame at its projectile's place, until the
/// projectile lands) as a glow at the shot's place (`crate::projectiles::flights`), white, at its
/// first texture frame; an additive pass (type 39, `EEE3DAdditivePass`: the flaming arrows,
/// spears and cannon balls' Fireball) as the projectile's own model drawn again over itself at
/// its place, facing and scale ([`crate::projectiles::place`]), frame 0.
fn pulses(
    (library, units): (&Library, &crate::scene::Units),
    world: &game::world::World<'_>,
    flying: &[crate::projectiles::Flight],
    (out, passes): (&mut Vec<Glow>, &mut Vec<view::model_effects::Pass>),
) {
    let before = out.len();
    passes.clear();
    for flight in flying {
        let pulse = library.classes.get(usize::from(flight.shooter)).and_then(|c| c.pulse);
        let Some(kind) = pulse else { continue };
        match library.kinds.get(usize::from(kind)) {
            Some(Kind::Sprite(_)) => {
                out.push(Glow { kind, at: flight.at(), colour: [1.0; 3] });
            }
            Some(Kind::Model(m)) if m.look == view::model_effects::Look::Additive => {
                let Some(&(model, scale)) = units.by_class.get(&flight.class) else { continue };
                if passes.len() < view::model_effects::PASSES_MAX {
                    let world_matrix = crate::projectiles::matrix(&flight.rows, scale);
                    let Ok(model) = u16::try_from(model) else { continue };
                    passes.push(view::model_effects::Pass {
                        kind,
                        model,
                        world: world_matrix,
                        frame: 0,
                    });
                }
            }
            _ => {}
        }
    }
    assert!(out.len() - before <= world.shots().len(), "a pulse a shot at most");
    assert!(passes.len() <= world.shots().len(), "a pass a shot at most");
}

/// Makes the death effect of each unit newly `gone` where `player` sees it, at its class's size:
/// one that died with its animation and so left a body (`PlayDeathEffects_00620122`,
/// [`game::world::World::died_playing`]), not one replaced, removed or felled.
fn deaths(
    effects: &mut Effects<'_>,
    (library, spawned): (&Library, &mut u32),
    (world, player): (&game::world::World<'_>, u8),
    (gone, scale_of): (&[(u32, Seen)], impl Fn(u16) -> f32),
) {
    let (kinds, map) = (library.kinds.as_slice(), world.map());
    for &(id, Seen { x, y, class, .. }) in gone {
        let death = library.classes.get(usize::from(class)).and_then(|c| c.death);
        let death = death.filter(|_| world.died_playing(id));
        if let Some(kind) = death.filter(|_| in_sight(map, player, (x, y))) {
            // A shockwave made on a unit stands at a random one of its model's explosion
            // tags (kind 4, `EEE2DShockwave::Initialize` 004df448), a blast wave at its first
            // blast-wave tag (`FUN_004ef319`), else at the unit.
            let shockwave = matches!(kinds.get(usize::from(kind)), Some(Kind::Shockwave(_)));
            let wave = matches!(kinds.get(usize::from(kind)), Some(Kind::Model(m))
                if matches!(m.look, view::model_effects::Look::Blast { .. }));
            let draw = view::effects::Random::new(spawned.wrapping_mul(0x2545_f491)).fraction();
            let tagged = world.unit(id).filter(|_| shockwave || wave).and_then(|u| {
                if wave {
                    picked_tag(world, (u, view::tags::BLAST_WAVE), 0.0)
                } else {
                    picked_tag(world, (u, view::tags::EXPLOSION), draw)
                }
            });
            // Else at its body's own place, the height it died at (`EEE3DDestructionSmoke` 004e33ca,
            // `CreateE2DParticleEffect_004ddab2`: the object's `+0x13c`, `+0x14c`, `+0x15c`).
            let z = ground(map, x, y).map_or(0.0, |g| g.0);
            let z = world.unit(id).map_or(z, |u| z.max(u.z));
            let at = tagged.unwrap_or([x, y, z]);
            burst_on(effects, (kinds, &mut *spawned), (kind, id), at, scale_of(class));
        }
    }
    assert!(gone.len() <= world.units().len(), "a death a unit at most");
    assert!(kinds.len() < 1 << 16, "records are named by u16");
}

/// The waits of the missiles in flight for their next puff: the tick last counted and the
/// milliseconds left, by the missile's id.
type TrailWaits = BTreeMap<u32, (u32, u32)>;

/// The fire trails of the missiles `player` sees in flight (`EEUCMissile`'s slot 46, 006062c4,
/// and `FUN_00624ced`): while one flies, its class's effect 3 is made at it once its wait is
/// over, and the wait set to the record's `+0x84`; every other tick takes the tick's
/// milliseconds from the wait, to 0 at least.
fn trails(
    effects: &mut Effects<'_>,
    (library, spawned): (&Library, &mut u32),
    world: &game::world::World<'_>,
    (flying, waits): (&[crate::projectiles::Flight], &mut TrailWaits),
) {
    waits.retain(|key, _| flying.iter().any(|f| f.id == *key));
    let (now, step) = (world.tick(), world.step_milliseconds());
    for flight in flying.iter().filter(|f| f.missile) {
        let class = library.classes.get(usize::from(flight.class)).and_then(|c| c.trail);
        let Some(record) = class else { continue };
        let Some(Kind::Trail(trail)) = library.kinds.get(usize::from(record)) else { continue };
        let (last, wait) = waits.entry(flight.id).or_insert((now.wrapping_sub(1), 0));
        // A frame that spans several ticks leaves the puffs of all of them where it finds the
        // missile **[port]**, a few at most.
        let ticks = now.wrapping_sub(*last).min(TRAIL_TICKS_MAX);
        *last = now;
        for _ in 0..ticks {
            if *wait > 0 {
                *wait = wait.saturating_sub(step);
                continue;
            }
            *wait = trail.delay_milliseconds;
            burst(effects, (&library.kinds, &mut *spawned), record, flight.at(), 1.0);
        }
    }
    assert!(waits.len() <= flying.len(), "a wait a missile at most");
    assert!(flying.len() <= world.shots().len(), "shots in flight");
}

/// The ticks of puffs one frame makes at most.
const TRAIL_TICKS_MAX: u32 = 4;

/// What a battle cry makes on each unit it reaches (`EEAEExtraDamageFunctor`'s infection,
/// 004a73b3): its class's effect 25, an emitter that stays on the unit for as long as the unit
/// has hit points, 90 seconds at most. The Ion Pulse Cannon's, effect 24, stands on the unit (`crate::unit_effects`).
fn cries(
    effects: &mut Effects<'_>,
    (library, spawned): (&Library, &mut u32),
    (world, player): (&game::world::World<'_>, u8),
    (records, events): (&crate::calamity_view::Records, &[crate::calamity_view::Event]),
) {
    let mut made = 0usize;
    for event in events {
        let crate::calamity_view::Event::Infected { class, unit, .. } = *event else { continue };
        let cry = records
            .get(class)
            .is_some_and(|r| r.kind == game::calamity::KIND_EXTRA_DAMAGE && !r.pulses);
        let Some(unit) = world.unit(unit).filter(|u| cry && u.alive) else { continue };
        let kind = library.classes.get(usize::from(unit.class)).and_then(|c| c.cry);
        let Some(kind) = kind.filter(|_| in_sight(world.map(), player, (unit.x, unit.y))) else {
            continue;
        };
        let place = [unit.x, unit.y, unit.z];
        burst_on(effects, (&library.kinds, &mut *spawned), (kind, unit.id), place, 1.0);
        made += 1;
    }
    assert!(made <= events.len(), "one a unit reached");
    assert!(library.classes.len() < 1 << 16, "classes are named by u16");
}

/// Keeps `unit`'s damage effect `damage` for this frame, by its hit points' share: its fires at
/// its fire tags, or its smoke.
pub(crate) fn keep_damage(
    effects: &mut Effects<'_>,
    library: &Library,
    world: &game::world::World<'_>,
    (unit, damage): (&game::units::Unit, u16),
) {
    let maximum = world.kind(unit.owner, unit.class).hit_points;
    #[allow(clippy::cast_precision_loss, reason = "hit points are small")]
    let share = unit.hit_points as f32 / maximum.max(1) as f32;
    // A vehicle or aircraft smokes at its damage trail tags, or at its place, a flier's height
    // (`EEE3DDamageSmoke::Update` 004e30fc reads the unit's transformation).
    let at = unit_place(world, unit);
    let mut points = [[0.0f32; 3]; POINTS_MAX];
    let trails = tag_points(world, unit, view::tags::DAMAGE_TRAIL, &mut points);
    let smoking = if trails > 0 { &points[..trails] } else { &[at][..] };
    effects.smoke(&library.kinds, (damage, unit.id), share, smoking);
    let count = fire_points(library, world, (unit, damage), at, &mut points);
    effects.burn(&library.kinds, (damage, unit.id), share, &points[..count]);
    assert!(share >= 0.0, "a share of its hit points");
    assert!(count >= 1, "a fire somewhere");
}

/// Where `unit` stands: on the ground, or at its height above it.
pub(crate) fn unit_place(world: &game::world::World<'_>, unit: &game::units::Unit) -> [f32; 3] {
    let z = ground(world.map(), unit.x, unit.y).map_or(0.0, |g| g.0).max(unit.z);
    assert!(z.is_finite(), "a height");
    assert!(unit.x.is_finite() && unit.y.is_finite(), "a place");
    [unit.x, unit.y, z]
}

/// `unit`'s model's scale, 1 without a model.
pub(crate) fn unit_scale(world: &game::world::World<'_>, unit: &game::units::Unit) -> f32 {
    let scale = world.body_of(unit).map_or(1.0, |b| b.scale).max(0.1);
    assert!(scale.is_finite(), "a scale");
    assert!(scale > 0.0, "a size");
    scale
}

/// What [`burn`] keeps and makes over a frame: the roster, the bursts' count, the frame's
/// milliseconds, the glows lit and the units struck.
type Frame<'f> = (&'f mut Roster<Seen>, &'f mut u32, f32, (&'f mut Vec<Glow>, &'f mut Vec<u32>));

/// The hurricanes' lightning (`EECCHurricane::Update` 004ab020): each pulse that blows on a
/// unit makes the calamity's third graphic on it when that is a lightning (type 8). The view sees
/// the blow as the unit's loss of hit points, so a unit struck this frame (`struck`, by slot)
/// within a blowing storm's reach (the class's radius and the unit's outer collision sphere),
/// at war with the storm's player, gets it **[port: any loss there counts as the storm's]**. The
/// lightning stands at the unit's aim point (its model's last `attack` tag at frame 0) through
/// its transformation, unscaled, as `EEE2DLightning::Initialize` (004dbc3d) places it. A third
/// graphic of another type (the anti-matter storm's beam) goes from the storm to the unit, asked
/// of `beams` (`crate::model_effects::shots`).
fn hurricane_lightning(
    effects: &mut Effects<'_>,
    (kinds, spawned): (&[Kind], &mut u32),
    world: &game::world::World<'_>,
    records: &crate::calamity_view::Records,
    (struck, beams): (&[u32], &mut Vec<crate::model_effects::Ask>),
) {
    for calamity in world.calamities() {
        let Some(record) = records.get(calamity.class) else { continue };
        // A graphic of type 8 strikes each unit blown on; another is made between the storm and
        // it (`CreateEffectBetweenUnits_004fb4df`): the anti-matter storm's beam.
        let lightning = record.third.filter(|t| {
            record.kind == game::calamity::KIND_HURRICANE
                && matches!(kinds.get(usize::from(*t)), Some(Kind::Sprite(_) | Kind::Model(_)))
        });
        let (Some(lightning), Some(class)) = (lightning, world.calamity_class(calamity.class))
        else {
            continue;
        };
        if !calamity.cracked || calamity.ended {
            continue;
        }
        for slot in struck {
            let Some(unit) = world.units().get(*slot as usize) else { continue };
            let reach = class.radius + world.kind(unit.owner, unit.class).outer_collision_sphere;
            let (dx, dy) = (unit.x - calamity.x, unit.y - calamity.y);
            let blown = unit.id != calamity.storm
                && unit.owner != 0
                && world.at_war(calamity.player, unit.owner)
                && dx * dx + dy * dy <= reach * reach;
            let beam = matches!(kinds.get(usize::from(lightning)), Some(Kind::Model(_)));
            if blown && beam {
                beams.push((lightning, calamity.storm, crate::model_effects::End::Unit(unit.id)));
            } else if blown {
                let at = aim_point(world, unit);
                burst(effects, (kinds, &mut *spawned), lightning, at, 1.0);
            }
        }
    }
    assert!(struck.len() <= world.units().len(), "a unit struck once at most");
    assert!(world.calamities().len() <= game::calamity::CALAMITIES_MAX, "a bounded list");
}

/// `unit`'s aim point as a lightning reads it (`EEE2DLightning::Initialize` 004dbc3d: the
/// graphic's `+0x158`, the last `attack` tag of its model at frame 0, through the unit's
/// transformation, which carries no scale): its place without a body.
pub(crate) fn aim_point(world: &game::world::World<'_>, unit: &game::units::Unit) -> [f32; 3] {
    let ground = ground(world.map(), unit.x, unit.y).map_or(0.0, |g| g.0).max(unit.z);
    let Some(body) = world.body_of(unit) else { return [unit.x, unit.y, ground] };
    let mut found: [Point<'_>; POINTS_MAX] = [([0.0; 3], &[]); POINTS_MAX];
    let count = view::tags::named(&body.model, 0, b"attack", &mut found);
    let tag = if count == 0 { [0.0; 3] } else { found[count - 1].0 };
    let at = view::tags::place(&body.transform, 1.0, tag);
    assert!(at.iter().all(|v| v.is_finite()), "a point");
    assert!(count <= POINTS_MAX, "a bounded list");
    at
}

/// `unit`'s tag points of kind `kind` (`view::tags`) placed in the world through its body
/// (`World::body_of`: its transformation, scaled by its scale, at its animation and frame) into
/// `out`. Returns how many; 0 without a body or such tags.
pub(crate) fn tag_points(
    world: &game::world::World<'_>,
    unit: &game::units::Unit,
    kind: u32,
    out: &mut [[f32; 3]],
) -> usize {
    let Some(body) = world.body_of(unit) else { return 0 };
    let mut found: [Point<'_>; POINTS_MAX] = [([0.0; 3], &[]); POINTS_MAX];
    let count = view::tags::points(&body.model, body.frame, kind, &mut found).min(out.len());
    for (slot, (point, _)) in out.iter_mut().zip(&found[..count]) {
        *slot = view::tags::place(&body.transform, body.scale, *point);
    }
    assert!(count <= out.len(), "within the room given");
    assert!(count <= POINTS_MAX, "a bounded list");
    count
}

/// Where a hit strikes `unit` (`EEE2DImpact::PickTagPoint` 004da7b2): its impact tag
/// `round(r · n)` of its `n` (the last when the draw rounds up to `n` **[likely]**), `r` the
/// effects' own draw, never the synchronized generator's. `None` without impact tags.
fn impact_point(
    world: &game::world::World<'_>,
    unit: &game::units::Unit,
    r: f32,
) -> Option<[f32; 3]> {
    picked_tag(world, (unit, view::tags::IMPACT), r)
}

/// `unit`'s tag of kind `kind` picked by the draw `r` as `EEE2DImpact::PickTagPoint` (004da7b2)
/// and `EEE2DShockwave::Initialize` (004df448) pick theirs: `round(r · n)` of its `n`, the last
/// when that rounds up to `n`. `None` without such tags.
fn picked_tag(
    world: &game::world::World<'_>,
    (unit, kind): (&game::units::Unit, u32),
    r: f32,
) -> Option<[f32; 3]> {
    let mut points = [[0.0f32; 3]; POINTS_MAX];
    let count = tag_points(world, unit, kind, &mut points);
    if count == 0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss, reason = "a few tags")]
    let pick = rts_engine::scalar::round_ties_even(r * count as f32);
    let which = usize::try_from(pick).unwrap_or(0).min(count - 1);
    assert!(which < count, "one of the tags");
    assert!((0.0..1.0).contains(&r), "a draw in [0, 1)");
    Some(points[which])
}

/// Where a damaged unit's fires burn (`EEEDamagedEffect::Update` 004f8048): its model's tag
/// points of the kind its first child names (5, `2dfire`), or one, at `at`, without any.
/// Returns how many it wrote into `out`.
fn fire_points(
    library: &Library,
    world: &game::world::World<'_>,
    (unit, damage): (&game::units::Unit, u16),
    at: [f32; 3],
    out: &mut [[f32; 3]; POINTS_MAX],
) -> usize {
    let first = match library.kinds.get(usize::from(damage)) {
        Some(Kind::Damaged { first, .. }) => *first,
        _ => None,
    };
    let kind = match first.and_then(|f| library.kinds.get(usize::from(f))) {
        Some(Kind::Emitter(emitter)) => emitter.tag_kind,
        _ => view::tags::FIRE,
    };
    let count = tag_points(world, unit, kind, out);
    if count > 0 {
        return count;
    }
    out[0] = at;
    assert!(at.iter().all(|v| v.is_finite()), "a place");
    assert_eq!(out[0], at, "one fire at the unit");
    1
}

/// `unit`'s light glows lit this frame, as `player` sees them (`EEE2DLightGlow::PlaceGlows`
/// 004db8e7), into `out`: none on a unit that is dead, a foundation not yet built, or cloaked
/// from another player; else each light tag of its model where its blinking ([`Blink`]) shows
/// it at `clock` milliseconds, or, on a model without light tags, one white light at its place,
/// lit 500 of every 500 milliseconds.
fn light(
    world: &game::world::World<'_>,
    (unit, player): (&game::units::Unit, u8),
    (kind, clock): (u16, f32),
    out: &mut Vec<Glow>,
) {
    if !unit.alive || unit.hit_points == 0 || unit.foundation {
        return;
    }
    if unit.cloaked && unit.owner != player {
        return;
    }
    let before = out.len();
    let Some(body) = world.body_of(unit) else { return };
    let mut found: [Point<'_>; POINTS_MAX] = [([0.0; 3], &[]); POINTS_MAX];
    let count = view::tags::points(&body.model, body.frame, view::tags::LIGHT, &mut found);
    if count == 0 {
        let at = [body.transform[3], body.transform[7], body.transform[11]];
        if view::tags::PLAIN.lit(clock) {
            out.push(Glow { kind, at, colour: view::tags::PLAIN.colour });
        }
        return;
    }
    for (point, name) in &found[..count] {
        let blink = Blink::read(name);
        if blink.lit(clock) {
            let at = view::tags::place(&body.transform, body.scale, *point);
            out.push(Glow { kind, at, colour: blink.colour });
        }
    }
    assert!(out.len() <= before + count, "a glow a light at most");
    assert!(clock >= 0.0, "a glow's clock runs forward");
}

/// A unit's ripples (`FUN_00624d47`): a living unit of a class with a ripple record, standing on a
/// water tile (class 1, or 10, shallow), makes them when its clock (`+0x2b4`) has run the wait of
/// its speed ([`view::effects::RippleKind::wait`], by `EEComplexUnit::GetInverseMaxVelocity`
/// 00626391) and starts it again; until then the clock gains the frame's milliseconds. A unit at
/// rest ripples too, at its longest wait. Returns the clock to keep.
fn ripples(
    effects: &mut Effects<'_>,
    (library, spawned): (&Library, &mut u32),
    (unit, before): (&game::units::Unit, Option<&Seen>),
    (world, player, elapsed): (&game::world::World<'_>, u8, f32),
) -> f32 {
    let clock = before.map_or(0.0, |b| b.ripple_clock);
    let class = library.classes.get(usize::from(unit.class)).and_then(|c| c.ripple);
    let Some(record) = class else { return 0.0 };
    let Some(Kind::Ripple(ripple)) = library.kinds.get(usize::from(record)) else {
        return 0.0;
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
    let tile = world.map().tile(unit.x.max(0.0) as u32, unit.y.max(0.0) as u32);
    let water = tile.is_some_and(|t| RIPPLE_TILES.contains(&t.class));
    if !unit.alive || unit.hit_points == 0 || unit.held || !water {
        return clock;
    }
    if ripple.wait(world.share_of_top_speed(unit)) > clock {
        assert!(elapsed >= 0.0, "time runs forward");
        return clock + elapsed;
    }
    if in_sight(world.map(), player, (unit.x, unit.y)) {
        ripple_at_tags(effects, (library, spawned), (world, unit), record);
    }
    assert!(clock.is_finite(), "a clock");
    0.0
}

/// The tile classes a unit ripples on: deep water and shallow (00624d62, 00624d67).
const RIPPLE_TILES: [u8; 2] = [1, 10];

/// The ripples `unit` makes now (`FUN_00620830`): one of `record` at each `water_ripple` tag point
/// of its model under the water line, over a tile below it; a model without one makes none.
fn ripple_at_tags(
    effects: &mut Effects<'_>,
    (library, spawned): (&Library, &mut u32),
    (world, unit): (&game::world::World<'_>, &game::units::Unit),
    record: u16,
) {
    let Some(body) = world.body_of(unit) else { return };
    let mut found: [Point<'_>; POINTS_MAX] = [([0.0; 3], &[]); POINTS_MAX];
    let kind = view::tags::WATER_RIPPLE;
    let count = view::tags::points(&body.model, body.frame, kind, &mut found);
    assert!(count <= POINTS_MAX, "within the buffer");
    for (point, _) in &found[..count] {
        let at = view::tags::place(&body.transform, body.scale, *point);
        // Its own tile under the water line is `view::effects`' test of every ripple, made in
        // its first frame.
        if at[2] < 0.0 {
            burst(effects, (&library.kinds, spawned), record, at, 1.0);
        }
    }
    assert!(unit.alive, "a living unit's");
}

/// What each projectile just `landed` makes where it struck, if `player` sees it there
/// (`crate::projectiles`): its class's splash in water, its death effect anywhere else.
fn land(
    effects: &mut Effects<'_>,
    (library, spawned): (&Library, &mut u32),
    (world, player): (&game::world::World<'_>, u8),
    landed: &[crate::projectiles::Landed],
) {
    // The muzzle flashes play as the weapons fire (`crate::strike_effects`).
    for shot in landed {
        let [x, y, z] = shot.at;
        let Some(classes) = library.classes.get(usize::from(shot.class)) else { continue };
        let effect = classes.splash.filter(|_| shot.splashed).or(classes.death);
        let Some(kind) = effect.filter(|_| in_sight(world.map(), player, (x, y))) else {
            continue;
        };
        // A nuclear explosion stands on the ground or the water (004ea90a), any other effect
        // where the projectile struck.
        let nuclear = matches!(library.kinds.get(usize::from(kind)), Some(Kind::Model(m))
            if matches!(m.look, view::model_effects::Look::Nuclear(_)));
        let level = || ground(world.map(), x, y).map_or(0.0, |g| g.0).max(0.0);
        let z = if nuclear { level() } else { z };
        burst(effects, (&library.kinds, &mut *spawned), kind, [x, y, z], 1.0);
    }
    assert!(landed.iter().all(|s| s.at[2].is_finite()), "places");
    assert!(library.kinds.len() < 1 << 16, "records are named by u16");
}

#[cfg(test)]
mod tests {
    use super::{Gate, Library, RECORD_BYTES, Roster, Seen, burns_anew, damage_effect};
    use std::collections::BTreeMap;
    use view::effects::Kind;

    /// The roster finds the same new and dead units as a map of the living rebuilt each frame:
    /// over frames that kill, spawn and (as a loaded game does) reorder the slots, each frame's
    /// `before` answers and `gone` list match the map's, deaths in id order.
    #[test]
    fn the_roster_agrees_with_a_map_of_the_living() {
        let unit = |id: u32, alive: bool| {
            let mut unit = game::units::Unit::default();
            (unit.id, unit.alive) = (id, alive);
            unit
        };
        let frames: [Vec<game::units::Unit>; 5] = [
            vec![unit(0x0200_0001, true), unit(0x0100_0001, true), unit(0x0100_0002, true)],
            vec![unit(0x0200_0001, true), unit(0x0100_0001, false), unit(0x0100_0002, true)],
            vec![
                unit(0x0200_0001, false),
                unit(0x0100_0001, false),
                unit(0x0100_0002, false),
                unit(0x0100_0003, true),
            ],
            vec![unit(0x0100_0003, true), unit(0x0300_0001, true)],
            vec![unit(0x0300_0001, false), unit(0x0100_0003, true), unit(0x0100_0004, true)],
        ];
        let mut roster = Roster::default();
        let mut living: BTreeMap<u32, u32> = BTreeMap::new();
        for (frame, units) in frames.iter().enumerate() {
            let value = u32::try_from(frame).unwrap();
            roster.begin(units);
            for (slot, u) in (0u32..).zip(units) {
                let expected = living.get(&u.id).copied();
                assert_eq!(roster.before(slot, u.id).copied(), expected, "frame {frame}");
                roster.push(u.id, u.alive, value);
            }
            for (id, value) in &living {
                assert_eq!(roster.last_of(*id), Some(value), "by id alone, frame {frame}");
            }
            roster.finish();
            let now: BTreeMap<u32, u32> =
                units.iter().filter(|u| u.alive).map(|u| (u.id, value)).collect();
            let gone: Vec<(u32, u32)> = living
                .iter()
                .filter(|(id, _)| !now.contains_key(id))
                .map(|(i, v)| (*i, *v))
                .collect();
            assert_eq!(roster.gone, gone, "frame {frame}");
            assert_eq!(roster.living() as usize, now.len(), "frame {frame}");
            living = now;
        }
    }

    /// Reported in play (2026-11-28): foundations burned as they were built. The damage effect
    /// follows `EEUnit::SetHitPoints` (006172bc): a foundation built from 1 hit point toward
    /// its 300 never takes it, not even below a quarter; a finished building that loses hit
    /// points across the quarter does, keeps it while repaired and hit again, and a unit first
    /// seen damaged, or killed by the loss, does not.
    #[test]
    fn foundations_do_not_burn_and_hits_across_the_threshold_do() {
        let seen = |hit_points: u32, damaged: bool| Seen { hit_points, damaged, ..Seen::default() };
        let mut before = Some(seen(1, false));
        for hit_points in [1, 20, 60, 74, 150, 299] {
            let damaged = damage_effect(0.25, before, (hit_points, 300, false));
            assert!(!damaged, "a foundation at {hit_points} hit points does not burn");
            before = Some(seen(hit_points, damaged));
        }
        assert!(!damage_effect(0.25, Some(seen(300, false)), (80, 300, true)), "still above");
        assert!(damage_effect(0.25, Some(seen(300, false)), (74, 300, true)), "hit across");
        assert!(damage_effect(0.25, Some(seen(76, false)), (74, 300, true)), "just across");
        assert!(!damage_effect(0.25, Some(seen(74, false)), (40, 300, true)), "below already");
        assert!(damage_effect(0.25, Some(seen(40, true)), (290, 300, true)), "kept when healed");
        assert!(!damage_effect(0.25, None, (40, 300, true)), "first seen damaged");
        assert!(!damage_effect(0.25, Some(seen(300, false)), (0, 300, true)), "killed outright");
    }

    /// A burning unit that is converted or upgraded burns on: the new one is below the old
    /// class's quarter, and both classes have a damage effect. One above it, or whose old or new
    /// class has none, starts clean (`ReplaceUnitWithClass_0062f192`).
    #[test]
    fn a_replaced_unit_burns_as_the_old_one_would() {
        let (quarter, half) = (Some(0.25), Some(0.5));
        assert!(burns_anew((quarter, quarter), (74, 300)), "below a quarter");
        assert!(!burns_anew((quarter, quarter), (75, 300)), "at a quarter");
        assert!(burns_anew((half, quarter), (100, 300)), "the old class's threshold counts");
        assert!(!burns_anew((quarter, half), (100, 300)), "not the new one's");
        assert!(!burns_anew((None, quarter), (1, 300)), "the old class had none");
        assert!(!burns_anew((quarter, None), (1, 300)), "the new class has none");
    }

    /// No ambient or resource class (`dbobjects` unit classes 0 and 1, the simple objects) has a
    /// death effect or a death sound, so a tree a scenario kills (`EEUnit::Kill` 00616c31,
    /// which would play both) goes silently, as the port's does. Skipped without the files.
    #[test]
    fn simple_objects_die_silently() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(bytes) = std::fs::read(root.join("game/data/db/dbobjects.dat")) else { return };
        let table = db::Table::parse(&bytes, db::generated::dbobjects::RECORD_BYTES).unwrap();
        let rows = (0..table.count())
            .filter_map(|at| table.record(at).and_then(db::generated::dbobjects::Row::new));
        let simple: Vec<_> = rows.filter(|r| matches!(r.unit_class(), 0 | 1)).collect();
        assert!(simple.len() > 100, "trees, mines and scenery: {}", simple.len());
        assert!(
            simple
                .iter()
                .filter(|r| !r.name().is_empty())
                .all(|r| { r.graphic_effect_0() < 0 && r.sound_5() < 0 })
        );
    }

    /// The user's records read as the notes describe them: the burning building's fire damage
    /// (175) burns below a quarter of its hit points with the fire and smoke emitters (174, 179),
    /// whose particles are an additive fire and a blended smoke with their textures loaded, and
    /// some classes carry it; vehicles' and aircraft's (91, 95) are damage smokes (type 44).
    /// Skipped without the user's files.
    #[test]
    fn the_users_effects_load() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let library = Library::load(&root);
        assert_eq!(
            library.kinds[175],
            Kind::Damaged { threshold: 0.25, first: Some(174), second: Some(179) }
        );
        let Kind::Emitter(fire) = library.kinds[174] else { panic!("the fire emitter") };
        assert_eq!((fire.interval_milliseconds, fire.count, fire.child), (175, 1, Some(173)));
        let Kind::Particle(flame) = library.kinds[173] else { panic!("a flame") };
        let Kind::Particle(smoke) = library.kinds[178] else { panic!("a smoke puff") };
        assert!(flame.additive && !smoke.additive, "fire adds, smoke blends");
        assert!(library.texture(173, 0).is_some() && library.texture(178, 0).is_some(), "textures");
        // Each carries its graphic's alpha reference: the smoke's none, the floating dollar bill's,
        // the plague's rats' and the inferno's half, the teleport's whole (its test is off).
        let above = |record: usize| match library.kinds[record] {
            Kind::Particle(shape) | Kind::Shockwave(shape) => shape.alpha_above,
            Kind::Model(model) => model.alpha_above,
            _ => panic!("a record that draws"),
        };
        assert_eq!([178, 136, 39, 155, 149].map(above), [0, 127, 127, 127, 255], "references");
        assert_eq!(library.line_above, 127, "the waypoints' lines stop half gone");
        assert!(library.classes.iter().any(|c| c.damage == Some(175)), "buildings burn");
        assert!(library.classes.iter().any(|c| c.death == Some(100)), "and leave smoke");
        for vehicle in [91usize, 95] {
            let Kind::Smoke { threshold, intervals, child, .. } = library.kinds[vehicle] else {
                panic!("record {vehicle}, a damage smoke: {:?}", library.kinds[vehicle])
            };
            assert!(threshold > 0.0 && threshold < 1.0, "a share of the hit points");
            assert!(intervals.iter().all(|i| *i < 60_000), "intervals in milliseconds");
            assert!(child.is_some(), "a puff to make");
        }
        assert!(library.classes.iter().any(|c| c.damage == Some(91)), "vehicles smoke");
    }

    /// The user's table's explosions, shots and trails: the ICBM and the nuclear bomb die in a
    /// nuclear explosion with its two smoke models and both textures, the nuclear submarine's
    /// missile in a blast wave, the Cyclops's missile trails smoke rings, and the Ion Pulse Cannon
    /// and Time Warp send a projectile.
    #[test]
    fn the_users_explosions_and_shots_load() {
        use view::model_effects::Look;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let library = Library::load(&root);
        assert_eq!((library.classes[225].death, library.classes[500].death), (Some(64), Some(64)));
        let Kind::Model(nuclear) = library.kinds[64] else { panic!("a nuclear explosion") };
        assert!(matches!(nuclear.look, Look::Nuclear(l) if l.smoke_milliseconds == 20_000.0));
        let smoke = library.smoke(64).expect("its files");
        assert_eq!((smoke.stem.children, smoke.cap.children), (0, 0), "one node each");
        assert!(smoke.smoke.is_some() && smoke.flash.is_some(), "both textures");
        assert_eq!(library.classes[231].death, Some(203));
        let Kind::Model(wave) = library.kinds[203] else { panic!("a blast wave") };
        assert_eq!(wave.look, Look::Blast { inward: false });
        assert!(library.shape(203).is_some(), "its model");
        let Kind::Trail(trail) = library.kinds[1] else { panic!("a trail") };
        assert_eq!((library.classes[720].trail, trail.delay_milliseconds), (Some(1), 30));
        for shot in [151u16, 156] {
            let Kind::Sprite(sprite) = library.kinds[usize::from(shot)] else { panic!("a shot") };
            assert!((sprite.speed - 0.006).abs() < 1.0e-6, "its speed: {}", sprite.speed);
            assert!(library.texture(shot, 0).is_some(), "its texture");
        }
        assert!(library.picture(157).is_some(), "the pulse wave's texture");
        assert_eq!(library.classes[1].cry, Some(221), "the battle cry's emitter");
    }

    /// The effect detail and Show Blood gate records as the original's creators do: a record is
    /// made when its minimum (`+0xe4`) is at most the detail (`004fae07` and siblings return at
    /// once otherwise), and the blood sprite (type 7) is drawn only with Show Blood
    /// (`004dab41`). Checked on constructed records, and on the user's: with blood off,
    /// `Impact Blood` (16) is none and `Impact Sparks` (15) stays; with the detail at 0 every
    /// record whose minimum is above 0 is none.
    #[test]
    fn effect_detail_and_blood_gate_records() {
        let mut record = vec![0u8; RECORD_BYTES as usize];
        record[0x6c..0x70].copy_from_slice(&7i32.to_le_bytes());
        record[0xe4..0xe8].copy_from_slice(&1i32.to_le_bytes());
        let gate = Gate::read(&record);
        assert_eq!(
            gate,
            Gate {
                delay_milliseconds: 0,
                detail_minimum: 1,
                blood: true,
                lifetime_milliseconds: 0
            }
        );
        assert!(!gate.made(0, true), "below its minimum");
        assert!(gate.made(1, true) && gate.made(2, true));
        assert!(!gate.made(2, false), "no blood without Show Blood");
        assert!(Gate::default().made(0, false), "a plain record is always made");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let mut library = Library::load(&root);
        assert!(!library.set_options(2, true), "the defaults change nothing");
        assert!(matches!(library.kinds[16], Kind::Sprite(_)));
        assert!(library.set_options(2, false));
        assert!(matches!(library.kinds[16], Kind::None), "blood hidden");
        assert!(matches!(library.kinds[15], Kind::Sprite(_)), "sparks stay");
        assert!(!library.gates[16].made(2, false));
        library.set_options(0, true);
        let held = library.gates.iter().filter(|g| g.detail_minimum > 0).count();
        assert!(held > 0, "the data has records above the lowest detail");
        let none = library
            .kinds
            .iter()
            .zip(&library.base)
            .filter(|(k, b)| matches!(k, Kind::None) && !matches!(b, Kind::None));
        assert!(none.count() > 0, "some record is left out at the lowest detail");
        library.set_options(2, true);
        assert_eq!(library.kinds.len(), library.base.len());
        assert!(library.kinds.iter().zip(&library.base).all(|(k, b)| k == b), "back whole");
    }

    /// A wreck goes on smoking until it is Dead (action 6003), as `EEE3DDamageSmoke::Update`
    /// (004e30fc) asks: a class of the user's with a damage smoke does through its dying and
    /// rotting, a class whose damage is fires does not; and the roster remembers what a body
    /// carried while its slot keeps it, and forgets once another unit has the slot. Skipped
    /// without the user's files.
    #[test]
    fn a_wreck_smokes_until_it_is_dead() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let library = Library::load(&root);
        let with = |smoke: bool| {
            let found = library.classes.iter().position(|c| {
                let kind = c.damage.map(|d| library.kinds[usize::from(d)]);
                matches!(kind, Some(Kind::Smoke { .. })) == smoke && kind.is_some()
            });
            u16::try_from(found.expect("such a class")).expect("a class")
        };
        let body = |class, action| {
            let mut unit = game::units::Unit::default();
            (unit.id, unit.class, unit.action) = (7, class, action);
            unit
        };
        for action in [6000, 6001, 6002] {
            assert!(super::wreck_smokes(&library, &body(with(true), action)), "{action}");
            assert!(!super::wreck_smokes(&library, &body(with(false), action)), "fires end");
        }
        assert!(!super::wreck_smokes(&library, &body(with(true), 6003)), "Dead");
        let mut roster = Roster::default();
        roster.begin(&[body(1, 6000)]);
        roster.push(7, false, 5u32);
        roster.finish();
        roster.begin(&[body(1, 6001)]);
        assert_eq!((roster.before(0, 7), roster.body(0, 7)), (None, Some(&5)), "a body");
        assert_eq!(roster.body(0, 8), None, "another unit");
    }

    /// The user's hit effects read as the data has them: `Impact Sparks` (15) is one frame of
    /// 80 ms, `Impact Blood` (16) three frames of 200 ms with the texture's three pictures
    /// loaded, and classes carry them as their hit effect (effect 8, else effect 9). Skipped
    /// without the user's files.
    #[test]
    fn the_users_hit_effects_load() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let library = Library::load(&root);
        let Kind::Sprite(sparks) = library.kinds[15] else { panic!("sparks are a sprite") };
        assert_eq!((sparks.first_frame, sparks.last_frame, sparks.frame_milliseconds), (0, 0, 80));
        assert_eq!(sparks.radius, 0.25);
        let Kind::Sprite(blood) = library.kinds[16] else { panic!("blood is a sprite") };
        assert_eq!((blood.first_frame, blood.last_frame, blood.frame_milliseconds), (0, 2, 200));
        assert!(!blood.looping, "plays once");
        for frame in 0..3 {
            assert!(library.texture(16, frame).is_some(), "blood frame {frame}");
        }
        let first = library.texture(16, 0).expect("a picture");
        let other = library.texture(16, 2).expect("a picture");
        assert_ne!(first.texels, other.texels, "the frames differ");
        assert!(library.classes.iter().any(|c| c.hit == Some(15)), "something strikes sparks");
        assert!(library.classes.iter().any(|c| c.hit == Some(16)), "something bleeds");
    }

    /// The user's light glows load as the data has them: `Light Glow 0.05` (record 93) is a
    /// glow of side 0.03 with its texture, which 62 classes carry as their effect 10; and the
    /// A-10's model has light tags (`light_128_0_0_500_1000_0` among them) that `view::tags`
    /// finds in its hierarchy and reads as a dark red blinking 500 of every 1000 ms. Skipped
    /// without the user's files.
    #[test]
    fn the_users_light_glows_load() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let library = Library::load(&root);
        let Kind::Glow { radius, .. } = library.kinds[93] else { panic!("record 93, a glow") };
        assert_eq!(radius, 0.03);
        assert!(library.texture(93, 0).is_some(), "the glow's picture");
        let glowing = library.classes.iter().filter(|c| c.glow == Some(93)).count();
        assert_eq!(glowing, 62, "classes with light glows");
        let bytes = std::fs::read(root.join("game/data/models/air_a10_10.cem")).unwrap();
        let (model, _) = model::Model::parse(&bytes).unwrap();
        let mut found = [([0.0f32; 3], &[][..]); view::tags::POINTS_MAX];
        let count = view::tags::points(&model, 0, view::tags::LIGHT, &mut found);
        assert!(count >= 1, "the A-10 has lights");
        let blinks: Vec<_> =
            found[..count].iter().map(|(_, name)| view::tags::Blink::read(name)).collect();
        assert!(blinks.iter().all(|b| b.period >= 1), "periods in milliseconds");
        assert!(
            blinks.iter().any(|b| b.colour == [128.0 / 255.0, 0.0, 0.0] && b.period == 1000),
            "{blinks:?}"
        );
        assert!(found[..count].iter().all(|(p, _)| p.iter().all(|v| v.is_finite())));
    }

    /// The user's ripples and muzzle flashes load as the data has them: classes carry ripple
    /// records (effect 4) that read as ripples with their texture loaded, and muzzle flashes
    /// (effect 2) that read as sprites with their frames. Skipped without the user's files.
    #[test]
    fn the_users_ripples_and_muzzle_flashes_load() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgfxeffects.dat").exists() {
            return;
        }
        let library = Library::load(&root);
        let ripples: Vec<_> = library.classes.iter().filter_map(|c| c.ripple).collect();
        assert!(ripples.len() > 100, "{} classes ripple", ripples.len());
        assert!(ripples.iter().all(|r| matches!(library.kinds[usize::from(*r)], Kind::Ripple(_))));
        let Kind::Ripple(naval) = library.kinds[4] else { panic!("record 4, a ripple") };
        assert_eq!(naval.delay_milliseconds, 300);
        let waits = (naval.wait(0.0), naval.wait(1.0));
        assert!(waits.0 > waits.1 && (waits.1 - 300.0).abs() < 0.001, "{waits:?}");
        assert_eq!(naval.shape.lifetime_milliseconds, 5000);
        assert_eq!((naval.shape.radius_start, naval.shape.radius), (0.05, 1.5));
        assert!(library.texture(ripples[0], 0).is_some(), "a ripple's picture");
        let flashes: Vec<_> = library.classes.iter().filter_map(|c| c.muzzle).collect();
        assert!(flashes.len() > 30, "{} classes flash", flashes.len());
        let sprites =
            flashes.iter().filter(|f| matches!(library.kinds[usize::from(**f)], Kind::Sprite(_)));
        assert!(sprites.count() > 30, "muzzle flashes are sprites");
    }

    /// Nothing in play asks `PickEffectGraphic_004d1516` for a random graphic, a draw from the
    /// synchronized generator that every peer would have to make: the records that draw a
    /// graphic but name none (the containers, which draw nothing themselves, aside) are never
    /// made. No class, calamity, area effect or other record names one, and their byte `+0xde`
    /// keeps them out of the editor's list of graphic effects (00575aa8). Skipped without the
    /// user's files.
    #[test]
    fn no_effect_in_play_lacks_its_graphic() {
        /// The types that make other effects or move a unit's own points, and draw nothing by a
        /// graphic of their record: smoke, rain, snow, emitters, combinations and fire damage.
        const CONTAINERS: [i32; 8] = [30, 42, 43, 44, 58, 59, 61, 62];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |name: &str| std::fs::read(root.join("game/data/db").join(name)).ok();
        let Some(effects) = read("dbgfxeffects.dat") else { return };
        let word = |record: &[u8], at: usize| {
            i32::from_le_bytes(record[at..at + 4].try_into().expect("four bytes"))
        };
        let table = db::Table::parse(&effects, RECORD_BYTES).unwrap();
        let mut lacking = std::collections::BTreeSet::new();
        for position in 0..table.count() {
            let record = table.record(position).unwrap().bytes;
            // A record with no id is not loaded, nor is record 0 (`FUN_004d1340`).
            let loaded = word(record, 0x68) >= 1;
            if loaded && word(record, 0x74) <= 0 && !CONTAINERS.contains(&word(record, 0x6c)) {
                assert_eq!(record[0xde], 0, "record {position} is not offered to triggers");
                lacking.insert(i32::try_from(position).unwrap());
            }
        }
        assert_eq!(lacking.iter().copied().collect::<Vec<_>>(), [6, 10, 11, 12]);
        // Every column that names an effect (`schemas/`), by its offset.
        let naming = [
            ("dbgfxeffects.dat", vec![0x9c, 0xa0, 0xa4]),
            ("dbobjects.dat", (0x24c..=0x2b0).step_by(4).collect()),
            ("dbcalamity.dat", vec![0x94, 0x98, 0x9c]),
            ("dbareaeffect.dat", vec![0x74, 0x80]),
        ];
        for (name, columns) in naming {
            let bytes = read(name).expect("a table beside the effects");
            let count = u32::from_le_bytes(bytes[..4].try_into().unwrap());
            let size = u32::try_from(bytes.len() - 4).unwrap() / count;
            let table = db::Table::parse(&bytes, size).unwrap();
            for position in 0..table.count() {
                let record = table.record(position).unwrap().bytes;
                let named = columns.iter().find(|at| lacking.contains(&word(record, **at)));
                assert_eq!(named, None, "{name} record {position}");
            }
        }
    }
}

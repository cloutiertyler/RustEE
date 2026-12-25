//! The effects chunk (kind 10) in full: the area and graphic effects in play, as
//! `EEEffectManager::Restore` (004fbf64) reads them and `EEEffectManager::Save` (004fc803) writes
//! them (`notes/saved-games-format.md` 7).
//!
//! The manager writes the next effect id (`DAT_008d26b8`), the count of the effects it keeps
//! that are marked to be saved (their `+0x2e`) as a signed word, then each one as its class code
//! (the effect's `+0x18`) and the class's own `Save` (vtable slot 16); then the ids in its
//! vector at `+0x14`, a count and the words. The restore makes each effect from its code (the
//! switch in `Restore`) and hands it the stream through slot 14; a code with no class, and code
//! 0x11, make nothing and read nothing more.
//!
//! Every class's `Load` starts with `EEEffect::Load` (004f8d38; `Save` 004f97bc) and then the
//! flat or solid frame, `EEEffect2D::Load` (004fa160; `Save` 004fa265) or `EEEffect3D::Load`
//! (004fac5f; `Save` 004fac93), before its own fields. Those own fields are described once per
//! class ([`class`]) as a list of [`Part`]s, read from each class's `Load` and checked against its
//! `Save`, and every effect is persisted through [`crate::persist`], so an effect read and written
//! again is the same bytes and an effect built from a world writes in the layout the loader
//! takes.

use crate::{
    Error, index,
    persist::{self, Field, List, Reader, Run, SignedList, Stream, record},
};

/// A chunk's format version, `(major, minor)`.
pub type Version = (u32, u32);

/// The most effects one chunk holds; the user's saved games keep up to about 6,000.
pub const EFFECT_COUNT_MAX: u32 = 1 << 16;
/// The most own fields any class has (`EEE3DRain`: the storm's six and its five).
pub const PART_COUNT_MAX: usize = 12;

record! {
    /// `EEEffect::Load`'s fields: the effect template's id (`Save` writes the template's
    /// `+0x5c`), `+0x24`, `+0x28`, the attached unit's id (its `+0x24`, or -1 for none), the
    /// effect's own id (`+0x1c`) and the byte `+0x2c`.
    pub struct Base {
        pub template: i32,
        pub word_24: u32,
        pub word_28: u32,
        pub unit: i32,
        pub id: i32,
        pub byte_2c: u8,
    }
}

record! {
    /// One element of a flat effect's list (`EEEffect2D`, 0x24 bytes apart at `+0x34`): a
    /// point, two signed words (`+0x10`, `+0x14`), a float (`+0x1c`) and a byte (`+0x20`).
    pub struct Mark {
        pub point: [f32; 3],
        pub words: [i32; 2],
        pub float_1c: f32,
        pub byte_20: u8,
    }
}

record! {
    /// `EEEffect2D::Load`'s fields after the base: a point, the float `+0x50` and the marks,
    /// behind a signed count.
    pub struct Flat<'a> {
        pub point: [f32; 3],
        pub float_50: f32,
        pub marks: SignedList<'a, Mark>,
    }
}

record! {
    /// `EEEffect3D::Load`'s fields after the base: the transformation (`GETransformation`,
    /// sixteen floats) and the float `+0x70`.
    pub struct Solid {
        pub transformation: [f32; 16],
        pub float_70: f32,
    }
}

/// Which frame a class's `Load` reads after the base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `EEEffect2D`.
    Flat,
    /// `EEEffect3D`.
    Solid,
}

/// One of a class's own fields, by how the stream holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A byte (slot 0x3c to read, 0x74 to write).
    Byte,
    /// A word, signed or not (slots 0x58/0x5c, 0x90/0x94).
    Word,
    /// A float (slots 0x44, 0x7c).
    Float,
    /// A `GE3DPoint` or a `GEVector`: three floats.
    Point,
    /// A `GE3DLine`: two points.
    Line,
    /// A `GERectangle`: four floats.
    Rectangle,
    /// A `GETransformation`: sixteen floats.
    Transformation,
    /// `EEE3DIcon`'s byte `+0x108`, then a point (`+0x74`) only when the byte is 0.
    PointUnlessSet,
    /// `EEE3DMarchingLine`'s byte, then a word only when the byte is set.
    WordIfSet,
    /// `EEE3DStorm`'s cells: a count, then two words each.
    Cells,
    /// `EEEDamagedEffect`'s units: a byte saying whether each has a second id, a count, then
    /// one or two words each.
    Units,
    /// A float read only from format 0.0xda (the particles' `+0x80` and `+0xa8`).
    FloatFromDa,
    /// A byte read only from format 0.0xb4 (`EEE3DShield`'s `+0xa0`).
    ByteFromB4,
}

/// A class of effect: its code, name, the functions behind its layout, frame and own fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Class {
    pub code: u32,
    pub name: &'static str,
    /// The class's `Load` and `Save` (vtable slots 14 and 16).
    pub load: u32,
    pub save: u32,
    pub kind: Kind,
    pub parts: &'static [Part],
}

// Short names for the class table.
const B: Part = Part::Byte;
const W: Part = Part::Word;
const F: Part = Part::Float;
const P: Part = Part::Point;
const L: Part = Part::Line;
const R: Part = Part::Rectangle;
const X: Part = Part::Transformation;

/// `EEE3DStorm::Load` (004f1b27; `Save` 004f1c15): `+0xa8`, the cells, a pair of words
/// (`LoadPoint2i_00417198`), `+0xa0` and `+0xad`.
const STORM: [Part; 6] = [F, Part::Cells, W, W, F, B];
const _: () = assert!(STORM.len() == 6);

/// `EEE3DRain::Load` (004ee02f): the storm, then `+0xd8`, `+0xec`, a point, a float (kept at
/// `+0x70`) and `+0xdc`.
const RAIN: [Part; 11] = [F, Part::Cells, W, W, F, B, W, F, P, F, W];
/// `EEE3DSnow::Load` (004f0625): the storm, then `+0xd0`, a point, a float and `+0xd4`.
const SNOW: [Part; 10] = [F, Part::Cells, W, W, F, B, W, P, F, W];

/// The class a code makes, as `EEEffectManager::Restore`'s switch makes it, with the layout
/// its `Load` reads; `None` for a code that makes nothing.
pub fn class(code: u32) -> Option<Class> {
    let (name, load, save, kind, parts): (_, _, _, _, &'static [Part]) = match code {
        2 => ("EEE3DIcon", 0x004e_8ae0, 0x004e_8f2a, Kind::Solid, &[F, Part::PointUnlessSet]),
        3 => ("EEE2DExhaustTrail", 0x004d_88e2, 0x004d_8917, Kind::Flat, &[F, B]),
        4 => ("EEE2DExplosion", 0x004d_9327, 0x004d_933b, Kind::Flat, &[]),
        5 => ("EEE2DFire", 0x004d_9b70, 0x004d_9b96, Kind::Flat, &[W]),
        6 => ("EEE2DImpact", 0x004d_a6fa, 0x004d_a75d, Kind::Flat, &[P, F, W, F]),
        // An `EEE2DImpact` with its own vtable (0082c180) and the same load.
        7 => ("EEE2DImpact_0082c180", 0x004d_a6fa, 0x004d_a75d, Kind::Flat, &[P, F, W, F]),
        8 => ("EEE2DLightning", 0x004d_bf02, 0x004d_bf4c, Kind::Flat, &[F, W]),
        9 => ("EEE2DMuzzleFlash", 0x004d_d913, 0x004d_d927, Kind::Flat, &[P, F, W, F]),
        0xa => ("EEE2DPlasmaPulse", 0x004d_ebc0, 0x004d_ec06, Kind::Flat, &[F, W]),
        0xb => ("EEE2DSmokePlume", 0x004e_0402, 0x004e_0465, Kind::Flat, &[P, F, F, F]),
        0xc => ("EEE2DVelocityParticle", 0x004e_083e, 0x004e_0866, Kind::Flat, &[P, F, F, F, P]),
        0xd => ("EEE2D_0082af04", 0x004d_b7f3, 0x004d_b82e, Kind::Flat, &[F]),
        0xe => ("EEE2DFireTrail", 0x004d_a1fd, 0x004d_a243, Kind::Flat, &[F, F]),
        0xf => ("EEE2DSquareMarchingIcons", 0x004d_d026, 0x004d_d399, Kind::Flat, &[F, F, W, W]),
        0x10 => ("EEE2DCircularMarchingIcons", 0x004d_d026, 0x004d_d399, Kind::Flat, &[F, F, W, W]),
        0x12 => ("EEE2DShockwave", 0x004d_f774, 0x004d_f7ab, Kind::Flat, &[F]),
        0x14 => ("EEE2DSmokeMuzzleBlast", 0x004d_ffbc, 0x004e_0010, Kind::Flat, &[P, F, F]),
        0x16 => (
            "EEE2DWinterBreath",
            0x004e_186e,
            0x004e_1936,
            Kind::Flat,
            &[P, F, F, P, F, W, F, F, F, F],
        ),
        0x18 => ("EEE3DBlastWave", 0x004e_24b2, 0x004e_24ff, Kind::Solid, &[F, B]),
        0x1a => ("EEE3DEarthquake", 0x004e_4b5b, 0x004e_4c20, Kind::Solid, &[F, F, W, F, B, B]),
        0x1b => ("EEE3DWaterSplash", 0x004f_7d5b, 0x004f_7d92, Kind::Solid, &[F]),
        // `EEE3DSmokeGenerator::Load` (004efad0), then its own float.
        0x1e => ("EEE3DDestructionSmoke", 0x004e_356a, 0x004e_3590, Kind::Solid, &[F, F, F]),
        0x20 => ("EEE3DVolcano", 0x004f_6cf4, 0x004f_6da5, Kind::Solid, &[R, P, F, W, W, B]),
        0x21 => ("EEE3D_0082bf88", 0x004f_3c64, 0x004f_3cc1, Kind::Solid, &[F, F, L]),
        0x22 => ("EEE2DWaterRipple", 0x004e_126f, 0x004e_12ba, Kind::Flat, &[X, F]),
        0x23 => ("EEE3DDisease", 0x004e_3b28, 0x004e_3c05, Kind::Solid, &[F, W, F]),
        0x24 => ("EEE3DHurricane", 0x004e_825f, 0x004e_8364, Kind::Solid, &[F, W, F, F, F]),
        0x25 => ("EEE3DLinearProjectile", 0x004e_97b9, 0x004e_98b3, Kind::Solid, &[F, F, L]),
        0x26 => ("EEE3DShells", 0x004f_3c64, 0x004f_3cc1, Kind::Solid, &[F, F, L]),
        0x27 => ("EEE3DAdditivePass", 0x004e_1f5a, 0x004e_1fbf, Kind::Solid, &[]),
        0x28 => ("EEE3DNuclearExplosion", 0x004e_aede, 0x004e_af27, Kind::Solid, &[F, F]),
        0x29 => ("EEE3DFarm", 0x004e_7328, 0x004e_7664, Kind::Solid, &[R, P, B, B]),
        0x2a => ("EEE3DRain", 0x004e_e02f, 0x004e_e12b, Kind::Solid, &RAIN),
        0x2b => ("EEE3DSmokeGenerator", 0x004e_fad0, 0x004e_fb05, Kind::Solid, &[F, F]),
        0x2c => ("EEE3DDamageSmoke", 0x004e_fad0, 0x004e_fb05, Kind::Solid, &[F, F]),
        0x2d => (
            "EEE3DMarchingLine",
            0x004e_9fac,
            0x004e_a39c,
            Kind::Solid,
            &[F, F, Part::WordIfSet, Part::WordIfSet],
        ),
        0x2e => (
            "EEE2DParticle",
            0x004d_e14c,
            0x004d_e37d,
            Kind::Flat,
            &[P, F, F, F, Part::FloatFromDa],
        ),
        0x2f => ("EEE2DPulseWave", 0x004d_f12e, 0x004d_f192, Kind::Flat, &[F, F, W, B]),
        0x30 => {
            ("EEE2DLinearProjectile", 0x004d_c7e0, 0x004d_c9f8, Kind::Flat, &[F, F, L, F, W, L])
        }
        0x31 => ("EEE2DVortex", 0x004e_0dba, 0x004e_0e86, Kind::Flat, &[F, F]),
        0x39 => (
            "EEE3DParticle",
            0x004e_b7a2,
            0x004e_bbe2,
            Kind::Solid,
            &[P, F, F, F, F, F, Part::FloatFromDa],
        ),
        0x3a => ("EEE3D_0082bb54", 0x004e_c759, 0x004e_c7b4, Kind::Solid, &[P, F, F, W]),
        // `EEE3DIcon::Load`, then its own word.
        0x3c => ("EEE3DGoal", 0x004e_7a20, 0x004e_7c42, Kind::Solid, &[F, Part::PointUnlessSet, W]),
        0x3d => ("EEE3DSnow", 0x004f_0625, 0x004f_070f, Kind::Solid, &SNOW),
        0x3e => ("EEEDamagedEffect", 0x004f_7f03, 0x004f_7f9d, Kind::Flat, &[Part::Units]),
        0x3f => ("EEE3D_0082be74", 0x004f_2082, 0x004f_2251, Kind::Solid, &[F]),
        0x40 => ("EEE3DTracerBeam", 0x004f_32a4, 0x004f_33a0, Kind::Solid, &[W, F, B, F, F, F, P]),
        0x42 => ("EEE3DVirus", 0x004f_43a8, 0x004f_449b, Kind::Solid, &[F, W, F, F]),
        0x43 => ("EEE3DPulseCannonBall", 0x004e_d2bf, 0x004e_d558, Kind::Solid, &[F, F, L, F, F]),
        0x44 => ("EEE3D_0082bed0", 0x004f_2082, 0x004f_2251, Kind::Solid, &[F]),
        0x45 => {
            ("EEE3DShield", 0x004e_f755, 0x004e_f7e9, Kind::Solid, &[F, F, W, F, Part::ByteFromB4])
        }
        _ => return None,
    };
    assert!(parts.len() <= PART_COUNT_MAX, "a bounded class");
    assert!((2..=0x45).contains(&code), "the switch's codes");
    // Both functions lie in the effects' part of `.text`, near the manager.
    assert!((0x004d_8000..0x004f_d000).contains(&load), "a Load among the effects");
    assert!((0x004d_8000..0x004f_d000).contains(&save), "a Save among the effects");
    Some(Class { code, name, load, save, kind, parts })
}

/// One own field's value; which variant a part holds is the part's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Byte(u8),
    Word(u32),
    Float(f32),
    Point([f32; 3]),
    Line([f32; 6]),
    Rectangle([f32; 4]),
    Transformation([f32; 16]),
    /// The byte, and the point it guards (zero when not stored).
    PointUnlessSet(u8, [f32; 3]),
    /// The byte, and the word it guards (zero when not stored).
    WordIfSet(u8, u32),
    Cells(List<'a, [u32; 2]>),
    /// Whether each unit has a second id, the count of units, and their words.
    Units(u8, u32, Run<'a, u32>),
}

impl<'a> Value<'a> {
    /// The value a fresh effect holds for `part`.
    pub fn blank(part: Part) -> Value<'a> {
        let value = match part {
            Part::Byte | Part::ByteFromB4 => Value::Byte(0),
            Part::Word => Value::Word(0),
            Part::Float | Part::FloatFromDa => Value::Float(0.0),
            Part::Point => Value::Point([0.0; 3]),
            Part::Line => Value::Line([0.0; 6]),
            Part::Rectangle => Value::Rectangle([0.0; 4]),
            Part::Transformation => Value::Transformation([0.0; 16]),
            Part::PointUnlessSet => Value::PointUnlessSet(0, [0.0; 3]),
            Part::WordIfSet => Value::WordIfSet(0, 0),
            Part::Cells => Value::Cells(List::EMPTY),
            Part::Units => Value::Units(0, 0, Run::EMPTY),
        };
        assert!(value.fits(part), "the part's own variant");
        value
    }

    /// Whether this value is of the variant `part` holds.
    pub fn fits(&self, part: Part) -> bool {
        let fits = matches!(
            (part, self),
            (Part::Byte | Part::ByteFromB4, Value::Byte(_))
                | (Part::Word, Value::Word(_))
                | (Part::Float | Part::FloatFromDa, Value::Float(_))
                | (Part::Point, Value::Point(_))
                | (Part::Line, Value::Line(_))
                | (Part::Rectangle, Value::Rectangle(_))
                | (Part::Transformation, Value::Transformation(_))
                | (Part::PointUnlessSet, Value::PointUnlessSet(..))
                | (Part::WordIfSet, Value::WordIfSet(..))
                | (Part::Cells, Value::Cells(_))
                | (Part::Units, Value::Units(..))
        );
        // The guarded values hold what their guard allows: a stored count bounds its words.
        let bounded = !matches!(self, Value::Units(_, count, _) if *count > EFFECT_COUNT_MAX);
        assert!(bounded, "a bounded unit list");
        fits
    }
}

/// Whether `version` is `(major, minor)` or later, as the loaders compare.
fn from(version: Version, major: u32, minor: u32) -> bool {
    let later = version.0 > major || (version.0 == major && version.1 >= minor);
    assert!(!later || version >= (major, minor), "ordered as pairs");
    assert!(later || version < (major, minor), "earlier as pairs");
    later
}

/// Persists one own field as its class's `Load` reads it and `Save` writes it.
fn persist_part<'a, S: Stream<'a>>(
    part: Part,
    value: &mut Value<'a>,
    stream: &mut S,
    version: Version,
) -> Result<(), Error> {
    if !value.fits(part) {
        return Err(Error::Malformed);
    }
    match value {
        Value::Byte(byte) => {
            if part != Part::ByteFromB4 || from(version, 0, 0xb4) {
                byte.persist(stream)?;
            }
        }
        Value::Word(word) => word.persist(stream)?,
        Value::Float(float) => {
            // The particles compare `minor > 0xd9`: from 0.0xda.
            if part != Part::FloatFromDa || from(version, 0, 0xda) {
                float.persist(stream)?;
            }
        }
        Value::Point(point) => point.persist(stream)?,
        Value::Line(line) => line.persist(stream)?,
        Value::Rectangle(rectangle) => rectangle.persist(stream)?,
        Value::Transformation(transformation) => transformation.persist(stream)?,
        Value::PointUnlessSet(set, point) => {
            set.persist(stream)?;
            if *set == 0 {
                point.persist(stream)?;
            }
        }
        Value::WordIfSet(set, word) => {
            set.persist(stream)?;
            if *set != 0 {
                word.persist(stream)?;
            }
        }
        Value::Cells(cells) => cells.persist(stream)?,
        Value::Units(paired, count, words) => {
            paired.persist(stream)?;
            count.persist(stream)?;
            if *count > EFFECT_COUNT_MAX {
                return Err(Error::Malformed);
            }
            let width = if *paired == 0 { 1 } else { 2 };
            words.persist_counted(stream, *count * width)?;
            assert_eq!(words.count(), *count * width, "one or two words a unit");
        }
    }
    assert!(value.fits(part), "still the part's variant");
    Ok(())
}

/// The frame a class reads after the base.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Frame<'a> {
    Flat(Flat<'a>),
    Solid(Solid),
}

/// One effect in play: its class code, and, for a code that makes a class, the base, the
/// frame and the class's own fields.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect<'a> {
    pub code: u32,
    pub base: Base,
    pub frame: Frame<'a>,
    /// The class's own fields, in its `Load`'s order; only the first `parts.len()` are used.
    pub values: [Value<'a>; PART_COUNT_MAX],
}

impl<'a> Effect<'a> {
    /// A fresh effect of `code`: every field blank, of its class's shape.
    pub fn blank(code: u32) -> Effect<'a> {
        let mut values = [Value::Byte(0); PART_COUNT_MAX];
        let mut frame = Frame::Solid(Solid::blank());
        if let Some(class) = class(code) {
            for (value, part) in values.iter_mut().zip(class.parts) {
                *value = Value::blank(*part);
            }
            if class.kind == Kind::Flat {
                frame = Frame::Flat(Flat::blank());
            }
        }
        let effect = Effect { code, base: Base::blank(), frame, values };
        assert_eq!(effect.base.unit, 0, "blank");
        assert!(effect.parts().all(|(part, value)| value.fits(part)), "of the class's shape");
        effect
    }

    /// The class's own fields with their parts.
    pub fn parts(&self) -> impl Iterator<Item = (Part, Value<'a>)> + '_ {
        let parts = class(self.code).map_or(&[][..], |class| class.parts);
        assert!(parts.len() <= PART_COUNT_MAX, "a bounded class");
        assert!(parts.len() <= self.values.len(), "a value for each part");
        parts.iter().copied().zip(self.values)
    }

    /// Persists the effect as the restore's loop body and the manager's save write it: the
    /// code, then the class's `Load` or `Save`.
    pub fn persist<S: Stream<'a>>(
        &mut self,
        stream: &mut S,
        version: Version,
    ) -> Result<(), Error> {
        let code = self.code;
        self.code.persist(stream)?;
        assert_eq!(self.code, code, "a writer keeps the code; a reader reads it before");
        self.persist_body(stream, version)
    }

    /// Persists what follows the code: the class's `Load` or `Save`.
    fn persist_body<S: Stream<'a>>(
        &mut self,
        stream: &mut S,
        version: Version,
    ) -> Result<(), Error> {
        let Some(class) = class(self.code) else {
            // The switch makes nothing for this code, so nothing more is read.
            return Ok(());
        };
        assert_eq!(class.code, self.code, "the code's own class");
        self.base.persist(stream)?;
        match (class.kind, &mut self.frame) {
            (Kind::Flat, Frame::Flat(flat)) => flat.persist(stream)?,
            (Kind::Solid, Frame::Solid(solid)) => solid.persist(stream)?,
            _ => return Err(Error::Malformed),
        }
        for (part, value) in class.parts.iter().zip(&mut self.values) {
            persist_part(*part, value, stream, version)?;
        }
        assert_eq!(matches!(self.frame, Frame::Flat(_)), class.kind == Kind::Flat, "the frame");
        assert!(class.parts.len() <= PART_COUNT_MAX, "a bounded class");
        Ok(())
    }
}

/// A whole effects chunk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects<'a> {
    /// The next effect id (`DAT_008d26b8`), which `AddEffect` increments for each new effect.
    pub next_id: u32,
    /// The count of effects as stored (a signed word; negative reads as none).
    pub stored: u32,
    effects: &'a [u8],
    /// The format the effects are laid out in.
    pub version: Version,
    /// The words of the manager's vector at `+0x14`; the restore keeps each that is not 0
    /// (`DAT_0082c234`) **[gap: what they are]**.
    pub ids: List<'a, u32>,
}

impl<'a> Effects<'a> {
    /// No effect in play.
    pub fn empty(next_id: u32, version: Version) -> Effects<'a> {
        let effects = Effects { next_id, stored: 0, effects: &[], version, ids: List::EMPTY };
        assert_eq!(effects.count(), 0, "none");
        assert_eq!(effects.ids.count(), 0, "no ids");
        effects
    }

    /// How many effects the chunk holds.
    pub fn count(&self) -> u32 {
        let count = if self.stored >= 1 << 31 { 0 } else { self.stored };
        assert!(count <= EFFECT_COUNT_MAX, "a bounded chunk");
        assert!(count <= self.stored, "a negative count is none");
        count
    }

    /// Every effect, in file order.
    pub fn iter(&self) -> impl Iterator<Item = Effect<'a>> + 'a {
        let mut reader = Reader::new(self.effects);
        let version = self.version;
        let count = self.count();
        assert!(count == 0 || !self.effects.is_empty(), "effects have bytes");
        (0..count).map(move |_| {
            let mut effect = Effect::blank(0);
            read_effect(&mut reader, &mut effect, version).expect("framed when read");
            effect
        })
    }

    /// `effects` encoded into `buffer`, which must hold exactly their bytes
    /// ([`effect_bytes`] each), as the chunk's effects.
    pub fn with_effects(
        mut self,
        effects: &[Effect<'a>],
        buffer: &'a mut [u8],
    ) -> Result<Effects<'a>, Error> {
        let count = u32::try_from(effects.len()).map_err(|_| Error::TooLarge)?;
        if count > EFFECT_COUNT_MAX {
            return Err(Error::Malformed);
        }
        let mut output = persist::Output::new(buffer);
        for effect in effects {
            let mut copy = *effect;
            copy.persist(&mut output, self.version)?;
        }
        if index(output.written()) != buffer.len() {
            return Err(Error::Malformed);
        }
        self.effects = &*buffer;
        assert!(self.effects.len() >= index(4 * count), "each effect its code at least");
        self.stored = count;
        assert_eq!(self.count(), count, "the effects counted");
        Ok(self)
    }

    fn persist<S: Stream<'a>>(&mut self, stream: &mut S) -> Result<(), Error> {
        self.next_id.persist(stream)?;
        self.stored.persist(stream)?;
        if self.stored < 1 << 31 && self.stored > EFFECT_COUNT_MAX {
            return Err(Error::Malformed);
        }
        let count = self.count();
        assert!(count <= self.stored, "a negative count is none");
        let version = self.version;
        stream.framed(&mut self.effects, &mut |reader| {
            let mut effect = Effect::blank(0);
            for _ in 0..count {
                read_effect(reader, &mut effect, version)?;
            }
            Ok(())
        })?;
        self.ids.persist(stream)?;
        assert!(self.count() <= EFFECT_COUNT_MAX, "a bounded chunk");
        assert_eq!(self.version, version, "the format kept");
        Ok(())
    }
}

/// Reads one effect: its code first, so the class's shape is known before its fields.
fn read_effect<'a>(
    reader: &mut Reader<'a>,
    effect: &mut Effect<'a>,
    version: Version,
) -> Result<(), Error> {
    let mut code = 0u32;
    code.persist(reader)?;
    *effect = Effect::blank(code);
    effect.persist_body(reader, version)?;
    assert_eq!(effect.code, code, "the class the code makes");
    assert!(effect.parts().all(|(part, value)| value.fits(part)), "read in the class's shape");
    Ok(())
}

/// The bytes one effect writes.
pub fn effect_bytes(effect: &Effect<'_>, version: Version) -> Result<u32, Error> {
    let mut measure = persist::Measure::default();
    let mut copy = *effect;
    copy.persist(&mut measure, version)?;
    let bytes = u32::try_from(measure.bytes).map_err(|_| Error::TooLarge)?;
    assert!(bytes >= 4, "a code at least");
    assert!(class(effect.code).is_none() || bytes >= 4 + 21, "a class's base");
    Ok(bytes)
}

/// Reads a whole effects chunk of format `version`; it must end at its last byte.
pub fn read(body: &[u8], version: Version) -> Result<Effects<'_>, Error> {
    let mut reader = Reader::new(body);
    let mut effects = Effects::empty(0, version);
    effects.persist(&mut reader)?;
    if !reader.at_end() {
        return Err(Error::Malformed);
    }
    assert_eq!(effects.version, version, "the chunk's format");
    assert!(body.len() >= 12, "the next id and the two counts");
    Ok(effects)
}

/// The bytes [`write`] writes.
pub fn bytes(effects: &Effects<'_>) -> Result<u32, Error> {
    let mut measure = persist::Measure::default();
    let mut copy = *effects;
    copy.persist(&mut measure)?;
    let bytes = u32::try_from(measure.bytes).map_err(|_| Error::TooLarge)?;
    assert!(bytes >= 12, "the next id and the two counts");
    assert!(effects.count() == 0 || bytes > 12, "effects have bytes");
    Ok(bytes)
}

/// Writes the chunk as `EEEffectManager::Save` does. Returns the bytes written.
pub fn write(effects: &Effects<'_>, out: &mut [u8]) -> Result<u32, Error> {
    let mut output = persist::Output::new(out);
    let mut copy = *effects;
    copy.persist(&mut output)?;
    let written = output.written();
    assert!(written >= 12, "the next id and the two counts");
    assert_eq!(out[..4], effects.next_id.to_le_bytes(), "the next id first");
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Appends little-endian fields to a buffer.
    struct Bytes {
        bytes: [u8; 512],
        at: usize,
    }

    impl Bytes {
        fn put(&mut self, field: &[u8]) -> &mut Bytes {
            self.bytes[self.at..self.at + field.len()].copy_from_slice(field);
            self.at += field.len();
            self
        }
        fn word(&mut self, value: u32) -> &mut Bytes {
            self.put(&value.to_le_bytes())
        }
        fn float(&mut self, value: f32) -> &mut Bytes {
            self.put(&value.to_le_bytes())
        }
        /// `EEEffect::Save`'s fields: template, two words, the unit, the id, the byte.
        fn base(&mut self, id: u32) -> &mut Bytes {
            self.word(0x5d).word(6).word(6).word(0x0200_0226).word(id).put(&[1])
        }
    }

    /// A chunk with a flat effect holding one mark, an icon whose point is stored, a damaged
    /// effect with paired ids, a particle and a code that makes nothing reads field by field
    /// and writes back byte for byte; the particle's last float is read only from 0.0xda, and
    /// a chunk one byte short is refused.
    #[test]
    fn effects_read_and_write_back() {
        let mut file = Bytes { bytes: [0; 512], at: 0 };
        file.word(9).word(5);
        // Code 0xd: flat (a point, a float, one mark), then a float.
        file.word(0xd).base(5).float(67.0).float(62.0).float(0.01).float(0.03).word(1);
        file.float(1.0).float(2.0).float(3.0).word(4).word(5).float(6.0).put(&[7]).float(0.5);
        // `EEE3DIcon`: solid, a float, the byte 0 and so the point.
        file.word(2).base(6).put(&[0; 64]).float(0.25).float(8.0).put(&[0]);
        file.float(1.0).float(1.0).float(1.0);
        // `EEEDamagedEffect`: flat with no marks, paired, two units.
        file.word(0x3e).base(7).put(&[0; 16]).word(0).put(&[1]).word(2);
        file.word(10).word(11).word(12).word(13);
        // Code 0x11 makes nothing.
        file.word(0x11);
        // `EEE2DParticle`: flat, a vector and four floats.
        file.word(0x2e).base(8).put(&[0; 16]).word(0).put(&[0; 12]);
        file.float(1.0).float(2.0).float(3.0).float(4.0);
        // The manager's ids.
        file.word(2).word(3).word(0);
        let length = file.at;
        let body = &file.bytes[..length];
        let effects = read(body, (0, 0xe7)).unwrap();
        assert_eq!((effects.next_id, effects.count()), (9, 5));
        let all: [Effect<'_>; 5] = {
            let mut iter = effects.iter();
            core::array::from_fn(|_| iter.next().unwrap())
        };
        let Frame::Flat(flat) = all[0].frame else { panic!("a flat effect") };
        let mark = flat.marks.iter().next().unwrap();
        assert_eq!((mark.words, mark.byte_20, all[0].values[0]), ([4, 5], 7, Value::Float(0.5)));
        assert_eq!(all[1].values[1], Value::PointUnlessSet(0, [1.0; 3]));
        let Value::Units(paired, count, ids) = all[2].values[0] else { panic!("units") };
        assert_eq!((paired, count, ids.iter().nth(3)), (1, 2, Some(13)));
        assert_eq!((all[3].code, all[4].base.id), (0x11, 8));
        assert_eq!(effects.ids.iter().nth(1), Some(0));
        let mut out = [0u8; 512];
        assert_eq!(bytes(&effects), Ok(u32::try_from(length).unwrap()));
        assert_eq!(write(&effects, &mut out), Ok(u32::try_from(length).unwrap()));
        assert_eq!(out[..length], *body);
        // Before 0.0xda the particle's fourth float is not stored, so one float is left over.
        assert_eq!(read(body, (0, 0xd9)), Err(Error::Malformed));
        assert_eq!(read(&body[..length - 1], (0, 0xe7)), Err(Error::Truncated));
    }

    /// Effects built from values write what the reader takes back: a storm with two cells and
    /// a shield whose last byte exists only from 0.0xb4.
    #[test]
    fn built_effects_read_back() {
        let mut rain = Effect::blank(0x2a);
        let mut cells = [0u8; 16];
        let pairs = [[1, 2], [3, 4]];
        rain.values[1] = Value::Cells(List::encode(&pairs, &mut cells).unwrap());
        rain.values[8] = Value::Point([1.0, 2.0, 3.0]);
        let mut shield = Effect::blank(0x45);
        shield.values[4] = Value::Byte(1);
        shield.base.unit = -1;
        for version in [(0, 0xb3), (0, 0xe7)] {
            let total =
                effect_bytes(&rain, version).unwrap() + effect_bytes(&shield, version).unwrap();
            let mut buffer = [0u8; 512];
            let built = Effects::empty(3, version)
                .with_effects(&[rain, shield], &mut buffer[..index(total)])
                .unwrap();
            let mut out = [0u8; 1024];
            let length = write(&built, &mut out).unwrap();
            assert_eq!(length, 12 + total);
            let again = read(&out[..index(length)], version).unwrap();
            let mut effects = again.iter();
            assert_eq!(effects.next(), Some(rain));
            let byte = effects.next().unwrap().values[4];
            assert_eq!(byte, Value::Byte(u8::from(version.1 >= 0xb4)), "{version:?}");
        }
        assert_eq!(class(0x11), None);
        assert_eq!(class(0x2a).map(|c| c.parts.len()), Some(11));
    }
}

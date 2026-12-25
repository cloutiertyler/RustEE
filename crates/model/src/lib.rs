//! Models (`Data\Models\*.cem`): the meshes the game draws, with their animation frames, as
//! the engine's `GEModel::Load` reads them (`Low-Level Engine.dll`, whose loader functions
//! keep their exported names). Little-endian; strings are a `u32` length and that many bytes
//! (`UString::Load`); points are three `f32`.
//!
//! Every file starts with `SSMF`, a `u16` version and a `u16` subversion. Version 2 (1,006
//! models in the install) is read by `LoadCurrentVersion`:
//!
//! 1. counts (`LoadCountsChunk`): triangles at the first level of detail, vertices, tag points,
//!    materials, frames, child models, levels of detail (all `u32`);
//! 2. the name and a center point (`LoadMiscellaneousChunk`);
//! 3. for each level of detail, a triangle count and that many triangles of three vertex
//!    indices (`LoadPolygonsChunk`);
//! 4. for each material, its name, a `u32`, per level of detail a first triangle and a count,
//!    two `u32`, and its texture's name (`LoadMaterialsChunk`);
//! 5. the tag points' names (`LoadTagPointsChunk`);
//! 6. for each frame, its bounding radius (`f32`; `GEModel::GetBoundingRadius`), each vertex's position, normal and texture coordinate
//!    (`LoadVertexSubChunk`), each tag point's position, a 4×4 transformation and a bounding
//!    box of two points (`LoadFrameChunk`);
//! 7. the child models, each a whole model from its own `SSMF` on.
//!
//! Version 1 (14 models, all subversion 3) is the older layout `LoadLegacyVersion` reads: points
//! shared by vertices, polygons with per-corner texture coordinates and colors, polygon groups,
//! materials that list their polygons, tag points from subversion 1, a transformation per frame
//! from 2, and from 3 normals as 16-bit indices into the engine's table of 10,086 unit vectors
//! ([`quantized_normal`]).
//!
//! The engine never looks past the last child; three shipped models carry 12 or 24 bytes of
//! exporter leftovers there, which [`Model::parse`] reports as `trailing`.
//!
//! `no_std`, no allocation: a model borrows the file and decodes on access.
//!
//! # Modules
//!
//! - `legacy`: a version 1 model made into a version 2 one, as the engine does once it has
//!   loaded one (`ConvertLegacyModel`).
//! - `skips`: the frames a model loads from others, for the animations played at half their
//!   frames (`GEModel::Load`'s frame map).

#![no_std]

mod legacy;
mod skips;

pub use legacy::{Needs, PLAYER_COLOR, conversion_needs, convert_legacy};
pub use skips::{SKIP_FRAMES_MAX, Skip, skip_frames};

/// Limits on what a model may declare, far above the install's.
pub const COUNT_MAX: u32 = 1 << 20;
/// Child models nest at most this deep.
pub const DEPTH_MAX: u32 = 8;

const POINT_BYTES: u32 = 12;
const TRANSFORM_BYTES: u32 = 64;
const BOUNDS_BYTES: u32 = 24;
/// A current vertex: position, normal, texture coordinate.
const VERTEX_BYTES: u32 = 12 + 12 + 8;
/// A legacy polygon corner: vertex, texture coordinate, color, four floats.
const CORNER_BYTES: u32 = 4 + 8 + 12 + 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file ends inside a field.
    Truncated { offset: u32 },
    /// Not `SSMF`, or a version the engine does not read.
    NotAModel { offset: u32 },
    /// A count the engine requires is zero, or one is beyond [`COUNT_MAX`].
    BadCount { offset: u32 },
    /// A triangle names a vertex the model does not have.
    BadIndex { offset: u32 },
    /// Children nest deeper than [`DEPTH_MAX`].
    TooDeep,
}

/// A position in the file, reading forward.
#[derive(Clone, Copy, Debug)]
struct Cursor<'a> {
    bytes: &'a [u8],
    at: u32,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, count: u32) -> Result<&'a [u8], Error> {
        let truncated = Error::Truncated { offset: self.at };
        let end = self.at.checked_add(count).ok_or(truncated)?;
        let taken = self.bytes.get(index(self.at)..index(end)).ok_or(truncated)?;
        self.at = end;
        assert_eq!(taken.len(), index(count));
        Ok(taken)
    }

    fn u32(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        assert_eq!(b.len(), 4);
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        assert_eq!(b.len(), 2);
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn count(&mut self, required: bool) -> Result<u32, Error> {
        let at = self.at;
        let count = self.u32()?;
        if count > COUNT_MAX || (required && count == 0) {
            return Err(Error::BadCount { offset: at });
        }
        assert!(count <= COUNT_MAX);
        assert!(!required || count > 0);
        Ok(count)
    }

    fn string(&mut self) -> Result<&'a [u8], Error> {
        let at = self.at;
        let length = self.u32()?;
        if length > COUNT_MAX {
            return Err(Error::BadCount { offset: at });
        }
        let text = self.take(length)?;
        // The exporter wrote the terminating zero too; the engine stops at the first.
        let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
        assert!(end <= text.len());
        assert!(!text[..end].contains(&0), "a string stops at its first zero");
        Ok(&text[..end])
    }

    /// Skips `count` records of `size` bytes.
    fn skip(&mut self, count: u32, size: u32) -> Result<(), Error> {
        let bytes = count.checked_mul(size).ok_or(Error::BadCount { offset: self.at })?;
        self.take(bytes)?;
        assert!(index(self.at) <= self.bytes.len());
        Ok(())
    }
}

/// Whether a read proves the indices a model holds. [`Model::parse`] does, for the whole file;
/// a child read again from the same bytes ([`Model::child`]) would prove the same once more, and
/// a battle's hit tests read
/// the children of every model a shot passes: a fifth of a long battle's combat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Indices {
    Check,
    Known,
}

/// A material: its name, its texture's, and the word after its name (`GEMaterial + 0x3c`; after
/// the texture name in a legacy model): the frame of the graphic's texture the game draws it
/// with (`notes/rendering.md` 8.1.1, "Textures on unit models").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Material<'a> {
    pub name: &'a [u8],
    pub texture: &'a [u8],
    pub frame: u32,
}

/// A vertex of a frame: where it is, its normal and its texture coordinate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub texture: [f32; 2],
}

/// Which layout the model uses, with what the accessors need of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Current {
        lods: u32,
        lods_at: u32,
        materials_at: u32,
    },
    Legacy {
        polygons: u32,
        polygons_at: u32,
        groups: u32,
        groups_at: u32,
        materials_at: u32,
        vertices_at: u32,
        /// Where each frame's vertex normals start, inside the frame, and whether they are
        /// quantized (subversion 3) or three `f32`.
        normals_in_frame: u32,
        quantized: bool,
    },
}

/// A model's children in order ([`Model::children`]).
#[derive(Clone, Debug)]
pub struct Children<'a> {
    parent: Model<'a>,
    last: Option<Model<'a>>,
    left: u32,
}

impl<'a> Iterator for Children<'a> {
    type Item = Model<'a>;

    fn next(&mut self) -> Option<Model<'a>> {
        if self.left == 0 {
            return None;
        }
        let at = self.last.map_or(self.parent.children_at, |previous| previous.end);
        let child = Model::at(self.parent.bytes, at, Indices::Known).expect("parse checked it");
        assert!(child.end <= self.parent.end, "a child inside its parent");
        assert!(child.end > at, "a child takes bytes");
        self.left -= 1;
        self.last = Some(child);
        Some(child)
    }
}

/// A model's tag names in order ([`Model::tag_names`]).
#[derive(Clone, Debug)]
pub struct TagNames<'a> {
    names: Cursor<'a>,
    left: u32,
}

impl<'a> Iterator for TagNames<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        if self.left == 0 {
            return None;
        }
        let before = self.names.at;
        let name = self.names.string().expect("parse checked it");
        assert!(self.names.at > before, "a name takes bytes");
        self.left -= 1;
        Some(name)
    }
}

/// One model of a file (the root or a child).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model<'a> {
    pub version: u16,
    pub subversion: u16,
    pub name: &'a [u8],
    pub vertices: u32,
    pub materials: u32,
    pub frames: u32,
    pub children: u32,
    layout: Layout,
    bytes: &'a [u8],
    /// Where the frames start, and each frame's size.
    frames_at: u32,
    frame_bytes: u32,
    /// Where the children start, and where the whole model (children included) ends.
    children_at: u32,
    end: u32,
    /// Tag points (named points in every frame: `attack`, `status_bar`, ...): how many, where
    /// their names start, and where their positions start inside each frame.
    tags: u32,
    tags_at: u32,
    tags_in_frame: u32,
    /// Where each frame's transformation starts inside the frame; 0 when the layout has none
    /// (legacy subversions 0 and 1).
    transform_in_frame: u32,
    /// Where the centre point (`LoadMiscellaneousChunk`, `GEModel + 0xc8`) is.
    centre_at: u32,
}

impl<'a> Model<'a> {
    /// Reads a whole file: the root model and every child, checking every count and index.
    /// Returns the model and how many bytes follow it (which the engine ignores).
    pub fn parse(bytes: &'a [u8]) -> Result<(Model<'a>, u32), Error> {
        let root = Model::at(bytes, 0, Indices::Check)?;
        let length = u32::try_from(bytes.len()).map_err(|_| Error::BadCount { offset: 0 })?;
        assert!(root.end <= length);
        assert!(root.frames >= 1 && root.vertices >= 1, "the engine requires both");
        Ok((root, length - root.end))
    }

    /// The position in frame `frame` of the first tag point whose name starts with `prefix`
    /// (the engine finds `attack`, `status_bar`, `weapon_mount` and `damage_trail` points by
    /// prefix); `None` when no tag matches or the frame is out of range.
    pub fn tag_point(&self, frame: u32, prefix: &[u8]) -> Option<[f32; 3]> {
        assert!(!prefix.is_empty(), "a prefix to look for");
        if self.tags == 0 || frame >= self.frames {
            return None;
        }
        let mut names = Cursor { bytes: self.bytes, at: self.tags_at };
        let found = (0..self.tags).find(|_| names.string().is_ok_and(|n| n.starts_with(prefix)))?;
        let at =
            self.frames_at + frame * self.frame_bytes + self.tags_in_frame + found * POINT_BYTES;
        let mut point = [0.0f32; 3];
        let mut c = Cursor { bytes: self.bytes, at };
        for value in &mut point {
            let b = c.take(4).ok()?;
            *value = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
        assert!(found < self.tags, "a tag of this model");
        assert!(
            self.tags_in_frame + self.tags * POINT_BYTES <= self.frame_bytes,
            "a frame holds its tag points"
        );
        assert!(c.at <= self.children_at, "inside the frames");
        Some(point)
    }

    /// The model starting at `offset`, with its children, read without recursion: a stack of
    /// how many children each open model still has.
    fn at(bytes: &'a [u8], offset: u32, indices: Indices) -> Result<Model<'a>, Error> {
        let mut cursor = Cursor { bytes, at: offset };
        let mut root = Model::header(&mut cursor, indices)?;
        let mut pending = [0u32; DEPTH_MAX as usize];
        let mut depth = 0usize;
        pending[0] = root.children;
        // Each step reads one model's own part, and the file bounds the models.
        for _ in 0..=bytes.len() / 8 {
            if pending[depth] == 0 {
                if depth == 0 {
                    root.end = cursor.at;
                    assert!(root.end > root.children_at || root.children == 0);
                    return Ok(root);
                }
                depth -= 1;
                continue;
            }
            pending[depth] -= 1;
            let child = Model::header(&mut cursor, indices)?;
            assert!(cursor.at > child.frames_at, "a model takes bytes");
            if child.children > 0 {
                depth += 1;
                if depth == pending.len() {
                    return Err(Error::TooDeep);
                }
                pending[depth] = child.children;
            }
        }
        unreachable!("every model takes bytes")
    }

    /// Reads one model's own part (not its children), leaving the cursor at its first child.
    fn header(cursor: &mut Cursor<'a>, indices: Indices) -> Result<Model<'a>, Error> {
        let start = cursor.at;
        if cursor.take(4)? != b"SSMF" {
            return Err(Error::NotAModel { offset: start });
        }
        let (version, subversion) = (cursor.u16()?, cursor.u16()?);
        let model = match (version, subversion) {
            (2, 0..=3) => current(cursor, (version, subversion), indices)?,
            (1, 0..=3) => legacy(cursor, (version, subversion), indices)?,
            _ => return Err(Error::NotAModel { offset: start }),
        };
        assert!(cursor.at > start);
        assert_eq!(model.children_at, cursor.at);
        Ok(model)
    }

    /// The model's centre point (`LoadMiscellaneousChunk`, `GEModel + 0xc8`): the centre of
    /// the bounding spheres of [`Model::radius`].
    pub fn centre(&self) -> [f32; 3] {
        let point = self.point_at(self.centre_at);
        assert!(self.centre_at < self.frames_at, "before the frames");
        assert!(self.centre_at >= 8, "after the header");
        point
    }

    /// Frame `frame`'s bounding radius (the frame's first `f32`, `GEModel + 0x124`).
    pub fn radius(&self, frame: u32) -> f32 {
        assert!(frame < self.frames, "a frame the model has");
        let at = self.frames_at + frame * self.frame_bytes;
        let bytes = &self.bytes[index(at)..index(at + 4)];
        let radius = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        assert!(at + 4 <= self.frames_at + self.frames * self.frame_bytes, "inside the frames");
        radius
    }

    /// How many tag points the model has (`GEModel + 0x150`).
    pub fn tag_count(&self) -> u32 {
        assert!(self.tags <= COUNT_MAX, "parse bounded it");
        assert!(self.tags == 0 || self.tags_at < self.frames_at, "names before the frames");
        self.tags
    }

    /// Tag point `which`'s name (`GEModel + 0x120`, 16 bytes apart, the name at `+4`).
    pub fn tag_name(&self, which: u32) -> &'a [u8] {
        assert!(which < self.tags, "a tag of the model");
        let mut names = Cursor { bytes: self.bytes, at: self.tags_at };
        let mut name: &'a [u8] = b"";
        for _ in 0..=which {
            name = names.string().expect("parse checked it");
        }
        assert!(names.at <= self.frames_at, "the names end before the frames");
        name
    }

    /// Tag point `which`'s position in frame `frame` (`GEModel + 0x10c`, a frame's points
    /// 12 bytes apart).
    pub fn tag_position(&self, frame: u32, which: u32) -> [f32; 3] {
        assert!(frame < self.frames && which < self.tags, "a frame and a tag of the model");
        let at =
            self.frames_at + frame * self.frame_bytes + self.tags_in_frame + which * POINT_BYTES;
        assert!(at + POINT_BYTES <= self.frames_at + (frame + 1) * self.frame_bytes);
        self.point_at(at)
    }

    /// The three `f32` at `at`.
    fn point_at(&self, at: u32) -> [f32; 3] {
        let float = |k: u32| {
            let i = index(at + 4 * k);
            let b = &self.bytes[i..i + 4];
            f32::from_le_bytes([b[0], b[1], b[2], b[3]])
        };
        let point = [float(0), float(1), float(2)];
        assert!(index(at + POINT_BYTES) <= self.bytes.len(), "inside the file");
        point
    }

    /// Levels of detail (1 for a legacy model, which has one polygon list).
    pub fn lods(&self) -> u32 {
        let lods = match self.layout {
            Layout::Current { lods, .. } => lods,
            Layout::Legacy { .. } => 1,
        };
        assert!(lods >= 1);
        lods
    }

    /// How many triangles level of detail `lod` has (`GEModel::GetPolygonCount`).
    pub fn triangle_count(&self, lod: u32) -> u32 {
        let (_, count, _) = self.triangle_list(lod);
        assert!(count <= COUNT_MAX, "parse bounded it");
        assert!(lod < self.lods(), "a level of the model");
        count
    }

    /// Triangle `which` of level of detail `lod`, as vertex indices.
    pub fn triangle(&self, lod: u32, which: u32) -> [u32; 3] {
        let (at, count, stride) = self.triangle_list(lod);
        assert!(which < count, "a triangle of the level");
        let corner = stride / 3;
        let word = |c: u32| {
            let i = index(at + which * stride + c * corner);
            let b = &self.bytes[i..i + 4];
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        };
        let triangle = [word(0), word(1), word(2)];
        assert!(triangle.iter().all(|v| *v < self.vertices), "parse checked the indices");
        triangle
    }

    /// Where level `lod`'s triangles start, how many there are, and the bytes from one to the
    /// next.
    fn triangle_list(&self, lod: u32) -> (u32, u32, u32) {
        assert!(lod < self.lods());
        let list = match self.layout {
            Layout::Current { lods_at, .. } => {
                let mut cursor = Cursor { bytes: self.bytes, at: lods_at };
                for _ in 0..lod {
                    let count = cursor.u32().expect("parse checked it");
                    cursor.skip(count, 12).expect("parse checked it");
                }
                let count = cursor.u32().expect("parse checked it");
                (cursor.at, count, 12)
            }
            Layout::Legacy { polygons, polygons_at, .. } => {
                (polygons_at, polygons, 3 * CORNER_BYTES)
            }
        };
        assert!(list.2 == 12 || list.2 == 3 * CORNER_BYTES);
        assert!(index(list.0 + list.1 * list.2) <= self.bytes.len(), "parse checked them");
        list
    }

    /// The triangles of level of detail `lod`, as vertex indices.
    pub fn triangles(&self, lod: u32) -> impl Iterator<Item = [u32; 3]> + 'a {
        assert!(lod < self.lods());
        let (at, count, stride) = match self.layout {
            Layout::Current { lods_at, .. } => {
                let mut cursor = Cursor { bytes: self.bytes, at: lods_at };
                for _ in 0..lod {
                    let count = cursor.u32().expect("parse checked it");
                    cursor.skip(count, 12).expect("parse checked it");
                }
                let count = cursor.u32().expect("parse checked it");
                (cursor.at, count, 12)
            }
            Layout::Legacy { polygons, polygons_at, .. } => {
                (polygons_at, polygons, 3 * CORNER_BYTES)
            }
        };
        let bytes = self.bytes;
        let corner = stride / 3;
        assert!(stride == 12 || stride == 3 * CORNER_BYTES);
        assert!(index(at + count * stride) <= bytes.len(), "parse checked the triangles");
        (0..count).map(move |t| {
            let word = |c: u32| {
                let at = index(at + t * stride + c * corner);
                u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
            };
            [word(0), word(1), word(2)]
        })
    }

    /// The materials, in order.
    pub fn material(&self, which: u32) -> Material<'a> {
        assert!(which < self.materials);
        let mut cursor = match self.layout {
            Layout::Current { materials_at, .. } | Layout::Legacy { materials_at, .. } => {
                Cursor { bytes: self.bytes, at: materials_at }
            }
        };
        let mut found = Material { name: b"", texture: b"", frame: 0 };
        for _ in 0..=which {
            found = match self.layout {
                Layout::Current { lods, .. } => current_material(&mut cursor, lods),
                Layout::Legacy { .. } => legacy_material(&mut cursor),
            }
            .expect("parse checked it");
        }
        assert!(index(cursor.at) <= self.bytes.len());
        found
    }

    /// Material `which`'s triangles at level of detail `lod`: the first and how many, in that
    /// level's triangle list (`LoadMaterialsChunk`). A legacy model's polygons are one list, all
    /// given to material 0 here.
    pub fn material_triangles(&self, which: u32, lod: u32) -> (u32, u32) {
        assert!(which < self.materials && lod < self.lods());
        let range = match self.layout {
            Layout::Current { lods, materials_at, .. } => {
                let mut cursor = Cursor { bytes: self.bytes, at: materials_at };
                for _ in 0..which {
                    current_material(&mut cursor, lods).expect("parse checked it");
                }
                cursor.string().expect("parse checked it");
                cursor.u32().expect("parse checked it");
                cursor.skip(lod, 8).expect("parse checked it");
                (cursor.u32().expect("parse checked it"), cursor.u32().expect("parse checked it"))
            }
            Layout::Legacy { polygons, .. } => {
                if which == 0 {
                    (0, polygons)
                } else {
                    (0, 0)
                }
            }
        };
        assert!(range.0.checked_add(range.1).is_some(), "a range of triangles");
        assert!(
            (range.0 + range.1) as usize <= self.triangles(lod).size_hint().0,
            "inside the level's list"
        );
        range
    }

    /// Material `which`'s vertices: the first and how many (`LoadMaterialsChunk` stores them at
    /// `GEMaterial + 0x34` and `+ 0x38`, after the per-level triangle ranges). A material's
    /// triangles index its vertices from the first, as a Direct3D indexed draw takes a base
    /// vertex: vertex `first + i` for index `i`. A legacy model has one list from vertex 0.
    pub fn material_vertices(&self, which: u32) -> (u32, u32) {
        assert!(which < self.materials, "a material of the model");
        let range = match self.layout {
            Layout::Current { lods, materials_at, .. } => {
                let mut cursor = Cursor { bytes: self.bytes, at: materials_at };
                for _ in 0..which {
                    current_material(&mut cursor, lods).expect("parse checked it");
                }
                cursor.string().expect("parse checked it");
                cursor.u32().expect("parse checked it");
                cursor.skip(lods, 8).expect("parse checked it");
                (cursor.u32().expect("parse checked it"), cursor.u32().expect("parse checked it"))
            }
            Layout::Legacy { .. } => (0, self.vertices),
        };
        assert!(range.0.checked_add(range.1).is_some(), "a range of vertices");
        assert!(range.1 <= self.vertices || range.0 == 0, "a range no longer than the model's");
        assert!(self.vertices > 0, "a model has vertices");
        range
    }

    /// Frame `frame`'s 4 × 4 transformation, the 16 floats stored just before its bounding box
    /// (two points, the frame's last 24 bytes): for column vectors, stored row by row, the
    /// translation in the fourth column, placing a child in its parent. The identity for a
    /// legacy model before subversion 2, which stores none.
    pub fn frame_transform(&self, frame: u32) -> [f32; 16] {
        assert!(frame < self.frames);
        let mut matrix = [0.0f32; 16];
        if self.transform_in_frame != 0 {
            let at = self.frames_at + frame * self.frame_bytes + self.transform_in_frame;
            assert!(
                at + TRANSFORM_BYTES <= self.frames_at + (frame + 1) * self.frame_bytes,
                "inside the frame, after its bounding radius"
            );
            for (k, value) in matrix.iter_mut().enumerate() {
                let i = index(at + 4 * u32::try_from(k).expect("small"));
                let b = &self.bytes[i..i + 4];
                *value = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            }
        } else {
            (matrix[0], matrix[5], matrix[10], matrix[15]) = (1.0, 1.0, 1.0, 1.0);
        }
        assert!(self.transform_in_frame != 0 || matrix[15] == 1.0, "the identity");
        assert!(self.transform_in_frame == 0 || self.transform_in_frame >= 4, "after the radius");
        matrix
    }

    /// Frame `frame`'s bounding box, its least and greatest corners (the frame's last 24 bytes,
    /// `GEBoundingBox::Load` 10026e35 into `GEModel + 0x110`); `None` for a legacy model before
    /// subversion 3, which stores none.
    pub fn bounds(&self, frame: u32) -> Option<[[f32; 3]; 2]> {
        assert!(frame < self.frames, "a frame the model has");
        let stored = match self.layout {
            Layout::Current { .. } => true,
            Layout::Legacy { .. } => self.subversion > 2,
        };
        if !stored {
            return None;
        }
        let at = self.frames_at + (frame + 1) * self.frame_bytes - BOUNDS_BYTES;
        assert!(at >= self.frames_at + frame * self.frame_bytes + 4, "after the frame's radius");
        assert!(index(at + BOUNDS_BYTES) <= self.bytes.len(), "parse checked the frames");
        let float = |k: u32| {
            let i = index(at + 4 * k);
            let b = &self.bytes[i..i + 4];
            f32::from_le_bytes([b[0], b[1], b[2], b[3]])
        };
        Some([[float(0), float(1), float(2)], [float(3), float(4), float(5)]])
    }

    /// Vertex `vertex` of frame `frame`. A legacy vertex has its point's position and its own
    /// normal (from [`quantized_normal`] in subversion 3); its texture coordinates belong to
    /// polygon corners ([`Model::legacy_corner`]), so here they are zero.
    pub fn vertex(&self, frame: u32, vertex: u32) -> Vertex {
        assert!(frame < self.frames && vertex < self.vertices);
        let float = |at: u32| {
            let at = index(at);
            let b = &self.bytes[at..at + 4];
            f32::from_le_bytes([b[0], b[1], b[2], b[3]])
        };
        let point = |at: u32| [float(at), float(at + 4), float(at + 8)];
        let base = self.frames_at + frame * self.frame_bytes + 4;
        assert!(index(base - 4 + self.frame_bytes) <= self.bytes.len(), "parse checked the frames");
        match self.layout {
            Layout::Current { .. } => {
                let at = base + vertex * VERTEX_BYTES;
                Vertex {
                    position: point(at),
                    normal: point(at + 12),
                    texture: [float(at + 24), float(at + 28)],
                }
            }
            Layout::Legacy { vertices_at, normals_in_frame, quantized, .. } => {
                let word = &self.bytes[index(vertices_at + vertex * 8)..];
                let point_index = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
                let normals = base - 4 + normals_in_frame;
                let normal = if quantized {
                    let at = index(normals + vertex * 2);
                    let which = u16::from_le_bytes([self.bytes[at], self.bytes[at + 1]]);
                    quantized_normal(which).unwrap_or([0.0; 3])
                } else {
                    point(normals + vertex * POINT_BYTES)
                };
                Vertex {
                    position: point(base + point_index * POINT_BYTES),
                    normal,
                    texture: [0.0; 2],
                }
            }
        }
    }

    /// The child models, in order.
    pub fn child(&self, which: u32) -> Model<'a> {
        assert!(which < self.children);
        let mut at = self.children_at;
        for _ in 0..which {
            at = Model::at(self.bytes, at, Indices::Known).expect("parse checked it").end;
        }
        let child = Model::at(self.bytes, at, Indices::Known).expect("parse checked it");
        assert!(child.end <= self.end);
        assert!(matches!(child.version, 1 | 2));
        child
    }

    /// The child that follows `previous`, one of this model's children other than its last:
    /// children lie one after another, so walking them this way reads each once, where
    /// [`Model::child`] reads every child before the one it is asked for.
    pub fn child_after(&self, previous: &Model<'a>) -> Model<'a> {
        assert!(previous.end > self.children_at, "one of the children");
        assert!(previous.end < self.end, "not the last child");
        let child = Model::at(self.bytes, previous.end, Indices::Known).expect("parse checked it");
        assert!(child.end <= self.end);
        child
    }

    /// This model's children in order, each read once as [`Model::child_after`] reads it: a walk
    /// of the tree that asks [`Model::child`] for each in turn reads every earlier child again,
    /// which a frame that walks many units' trees cannot afford.
    pub fn children(&self) -> Children<'a> {
        assert!(self.children <= COUNT_MAX, "parse bounded the children");
        assert!(self.children == 0 || self.children_at < self.end, "children inside the model");
        Children { parent: *self, last: None, left: self.children }
    }

    /// The names of the model's tag points in order (`GEModel + 0x120`), each read once: asking
    /// [`Model::tag_name`] for each in turn reads every earlier name again.
    pub fn tag_names(&self) -> TagNames<'a> {
        assert!(self.tags <= COUNT_MAX, "parse bounded the tags");
        assert!(self.tags == 0 || self.tags_at < self.frames_at, "names before the frames");
        TagNames { names: Cursor { bytes: self.bytes, at: self.tags_at }, left: self.tags }
    }

    /// Corner `corner` of legacy polygon `polygon`: its vertex and its texture coordinate
    /// (`LoadLegacyPolygonsChunk`; the corner's colour and four more floats are read and
    /// dropped). `None` for a current model, whose texture coordinates are per vertex.
    pub fn legacy_corner(&self, polygon: u32, corner: u32) -> Option<(u32, [f32; 2])> {
        assert!(corner < 3, "a triangle's corner");
        let Layout::Legacy { polygons, polygons_at, .. } = self.layout else {
            return None;
        };
        assert!(polygon < polygons, "a polygon of this model");
        let at = index(polygons_at + (polygon * 3 + corner) * CORNER_BYTES);
        let word = |k: usize| {
            let b = &self.bytes[at + 4 * k..at + 4 * k + 4];
            [b[0], b[1], b[2], b[3]]
        };
        let vertex = u32::from_le_bytes(word(0));
        let texture = [f32::from_le_bytes(word(1)), f32::from_le_bytes(word(2))];
        assert!(vertex < self.vertices, "parse checked the index");
        Some((vertex, texture))
    }

    /// The polygons legacy material `which` covers, as indices into the polygon list
    /// (`LoadLegacyMaterialsChunk` keeps them; `ConvertLegacyModel` draws each material's
    /// polygons with it). Empty for a current model, whose materials hold ranges instead
    /// ([`Model::material_triangles`]).
    pub fn legacy_material_polygons(&self, which: u32) -> impl Iterator<Item = u32> + 'a {
        assert!(which < self.materials, "a material of this model");
        let (at, count) = match self.layout {
            Layout::Legacy { materials_at, .. } => {
                let mut cursor = Cursor { bytes: self.bytes, at: materials_at };
                for _ in 0..which {
                    legacy_material(&mut cursor).expect("parse checked it");
                }
                let count = cursor.u32().expect("parse checked it");
                (cursor.at, count)
            }
            Layout::Current { .. } => (0, 0),
        };
        assert!(index(at + count * 4) <= self.bytes.len(), "parse checked the list");
        words(self.bytes, at, count)
    }

    /// Legacy polygon groups: how many. Zero for a current model.
    pub fn legacy_groups(&self) -> u32 {
        let groups = match self.layout {
            Layout::Legacy { groups, .. } => groups,
            Layout::Current { .. } => 0,
        };
        assert!(groups <= COUNT_MAX, "parse bounded the count");
        groups
    }

    /// Legacy polygon group `which`: its name and the polygon indices it lists
    /// (`LoadLegacyPolygonGroupsChunk`). The engine keeps only the groups of one name, and
    /// `ConvertLegacyModel` gives the polygons of a material that are in them a separate
    /// `player color` material **[likely; the name it keeps is built at run time]**.
    pub fn legacy_group(&self, which: u32) -> (&'a [u8], impl Iterator<Item = u32> + 'a) {
        assert!(which < self.legacy_groups(), "a group of this model");
        let Layout::Legacy { groups_at, .. } = self.layout else {
            unreachable!("only legacy models have groups");
        };
        let mut cursor = Cursor { bytes: self.bytes, at: groups_at };
        for _ in 0..which {
            cursor.string().expect("parse checked it");
            let count = cursor.u32().expect("parse checked it");
            cursor.skip(count, 4).expect("parse checked it");
        }
        let name = cursor.string().expect("parse checked it");
        let count = cursor.u32().expect("parse checked it");
        assert!(index(cursor.at + count * 4) <= self.bytes.len(), "parse checked the list");
        (name, words(self.bytes, cursor.at, count))
    }
}

/// `count` little-endian words of `bytes` from `at`, which the caller has checked are there.
fn words(bytes: &[u8], at: u32, count: u32) -> impl Iterator<Item = u32> + '_ {
    assert!(index(at) + index(count) * 4 <= bytes.len(), "the caller checked the words");
    (0..count).map(move |k| {
        let i = index(at + 4 * k);
        u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]])
    })
}

/// How many unit vectors the engine's quantized table holds (`GEVector::LoadQuantizedIndex`
/// 10048410 accepts indices below 0x2766): six cube faces of 41 × 41.
pub const QUANTIZED_NORMALS: u16 = 10_086;
const GRID: u16 = 41;
const _: () = assert!(6 * GRID * GRID == QUANTIZED_NORMALS);

/// Entry `which` of the engine's table of quantized normals, which a legacy subversion-3 frame
/// indexes with a `u16` per vertex. The table (built by `FUN_1004770e`) points from the centre
/// of a cube to a 41 × 41 grid on each face, normalized: index = row · 246 + face · 41 + column,
/// with `a = row · 0.05 − 1` and `b = column · 0.05 − 1`, and faces −x `(−1, a, b)`, −y
/// `(a, −1, b)`, −z `(a, b, −1)`, then +x, +y, +z as their mirrors. An index past the table
/// gives the engine's fallback vector, which is zero until set **[likely]**; here `None`.
pub fn quantized_normal(which: u16) -> Option<[f32; 3]> {
    if which >= QUANTIZED_NORMALS {
        return None;
    }
    let (row, rest) = (which / (6 * GRID), which % (6 * GRID));
    let (face, column) = (rest / GRID, rest % GRID);
    // `i · 0.05 − 1` as the static initializer computes it, rounded once to `f32` **[likely]**.
    #[allow(clippy::cast_possible_truncation, reason = "rounding to f32 is the point")]
    let step = |k: u16| (f64::from(k) * f64::from(0.05f32) - 1.0) as f32;
    let (a, b) = (step(row), step(column));
    let mut vector = match face % 3 {
        0 => [-1.0, a, b],
        1 => [a, -1.0, b],
        _ => [a, b, -1.0],
    };
    normalize(&mut vector);
    if face >= 3 {
        let axis = usize::from(face - 3);
        vector[axis] = -vector[axis];
    }
    assert!(vector.iter().all(|v| v.abs() <= 1.0), "a unit vector's components");
    assert!(vector[usize::from(face % 3)] != 0.0, "a face's axis is never zero");
    Some(vector)
}

/// `GEVector::Normalize` (10001a71) on a vector of length at least one: the magnitude as
/// `GetMagnitude` takes it (the squares summed in `f64`, the root rounded to `f32`), then each
/// component times its reciprocal **[likely to the last bit: the x87 precision is assumed to
/// be double, as the C runtime sets it]**.
fn normalize(vector: &mut [f32; 3]) {
    let [x, y, z] = vector.map(f64::from);
    let squares = z * z + y * y + x * x;
    assert!(squares >= 1.0, "a face's axis is one");
    let magnitude = f64::from(sqrt_rounded(squares));
    let reciprocal = 1.0 / magnitude;
    for value in vector.iter_mut() {
        #[allow(clippy::cast_possible_truncation, reason = "the product rounded to f32")]
        let scaled = (reciprocal * f64::from(*value)) as f32;
        *value = scaled;
    }
    assert!(reciprocal > 0.0 && reciprocal <= 1.0, "a length of at least one");
}

/// The square root of `value`, correctly rounded to `f32` (`no_std` has no `sqrt`): Newton's
/// method in `f64` from a bit-level guess, then the `f32` candidate moved until the midpoints
/// to its neighbours bracket the root. A midpoint has 25 significant bits, so its square is
/// exact in `f64` and the comparisons are exact; rounding the root first to `f64` and then to
/// `f32` gives the same result, since 53 ≥ 2 · 24 + 2.
#[allow(clippy::cast_possible_truncation, reason = "rounded to nearest, then corrected")]
fn sqrt_rounded(value: f64) -> f32 {
    assert!(value.is_finite() && value >= 1.0, "the squared length of a face's vector");
    let mut root = f64::from_bits((value.to_bits() >> 1) + 0x1ff8_0000_0000_0000);
    for _ in 0..6 {
        root = 0.5 * (root + value / root);
    }
    let mut candidate = root as f32;
    for _ in 0..4 {
        let below = f64::from(f32::from_bits(candidate.to_bits() - 1));
        let above = f64::from(f32::from_bits(candidate.to_bits() + 1));
        let lower = (f64::from(candidate) + below) * 0.5;
        let upper = (f64::from(candidate) + above) * 0.5;
        if lower * lower > value {
            candidate = below as f32;
        } else if upper * upper < value {
            candidate = above as f32;
        } else {
            break;
        }
    }
    assert!(candidate >= 1.0, "the root of at least one");
    assert!(f64::from(candidate) * f64::from(candidate) <= value * 1.000_001, "squares back");
    candidate
}

/// Version 2's own part, after the header.
fn current<'a>(
    c: &mut Cursor<'a>,
    (version, subversion): (u16, u16),
    indices: Indices,
) -> Result<Model<'a>, Error> {
    let triangles = c.count(true)?;
    let vertices = c.count(true)?;
    let tags = c.count(false)?;
    let materials = c.count(true)?;
    let frames = c.count(true)?;
    let children = c.count(false)?;
    let lods = c.count(true)?;
    let name = c.string()?;
    let centre_at = c.at;
    c.skip(1, POINT_BYTES)?;
    let lods_at = c.at;
    for lod in 0..lods {
        let at = c.at;
        let count = c.count(false)?;
        if lod == 0 && count != triangles {
            return Err(Error::BadCount { offset: at });
        }
        if indices == Indices::Known {
            c.skip(count, 12)?;
            continue;
        }
        for _ in 0..count {
            let at = c.at;
            if (0..3).any(|_| c.u32().map_or(true, |v| v >= vertices)) {
                return Err(Error::BadIndex { offset: at });
            }
        }
    }
    let materials_at = c.at;
    for _ in 0..materials {
        current_material(c, lods)?;
    }
    if indices == Indices::Check {
        check_material_ranges(c.bytes, [lods_at, materials_at], [lods, materials, vertices])?;
    }
    let tags_at = c.at;
    for _ in 0..tags {
        c.string()?;
    }
    let frames_at = c.at;
    let frame_bytes =
        4 + vertices * VERTEX_BYTES + tags * POINT_BYTES + TRANSFORM_BYTES + BOUNDS_BYTES;
    c.skip(frames, frame_bytes)?;
    let layout = Layout::Current { lods, lods_at, materials_at };
    let bytes = c.bytes;
    let (children_at, end) = (c.at, c.at);
    assert!(frames_at > lods_at);
    assert!(materials_at > lods_at, "the first level holds its triangles");
    assert_eq!(c.at - frames_at, frames * frame_bytes);
    Ok(Model {
        version,
        subversion,
        name,
        vertices,
        materials,
        frames,
        children,
        layout,
        bytes,
        frames_at,
        frame_bytes,
        children_at,
        end,
        tags,
        tags_at,
        tags_in_frame: 4 + vertices * VERTEX_BYTES,
        transform_in_frame: frame_bytes - BOUNDS_BYTES - TRANSFORM_BYTES,
        centre_at,
    })
}

/// Every current material's ranges lie inside what they index: its triangles inside each
/// level's list, its vertices inside the model's. A range the file got wrong is an error here,
/// so [`Model::material_triangles`] and [`Model::material_vertices`] can rely on them.
fn check_material_ranges(bytes: &[u8], at: [u32; 2], counts: [u32; 3]) -> Result<(), Error> {
    let [lods_at, materials_at] = at;
    let [lods, materials, vertices] = counts;
    let mut material = Cursor { bytes, at: materials_at };
    for _ in 0..materials {
        material.string()?;
        material.u32()?;
        let mut level = Cursor { bytes, at: lods_at };
        for _ in 0..lods {
            let at = material.at;
            let (first, count) = (material.u32()?, material.u32()?);
            let triangles = level.u32()?;
            level.skip(triangles, 12)?;
            if first.checked_add(count).is_none_or(|end| end > triangles) {
                return Err(Error::BadIndex { offset: at });
            }
        }
        let at = material.at;
        let (first, count) = (material.u32()?, material.u32()?);
        if first.checked_add(count).is_none_or(|end| end > vertices) {
            return Err(Error::BadIndex { offset: at });
        }
        material.string()?;
    }
    assert!(material.at <= u32::try_from(bytes.len()).unwrap_or(u32::MAX));
    Ok(())
}

fn current_material<'a>(c: &mut Cursor<'a>, lods: u32) -> Result<Material<'a>, Error> {
    let name = c.string()?;
    let frame = c.u32()?;
    c.skip(lods, 8)?;
    c.skip(2, 4)?;
    let texture = c.string()?;
    assert!(lods >= 1, "counts checked it");
    assert!(index(c.at) <= c.bytes.len());
    Ok(Material { name, texture, frame })
}

fn legacy_material<'a>(c: &mut Cursor<'a>) -> Result<Material<'a>, Error> {
    let count = c.count(false)?;
    c.skip(count, 4)?;
    let textured = c.take(1)?[0] != 0;
    let texture = if textured { c.string()? } else { b"" };
    let frame = if textured { c.u32()? } else { 0 };
    assert!(textured || texture.is_empty());
    assert!(textured || frame == 0, "no word without a texture");
    assert!(index(c.at) <= c.bytes.len());
    Ok(Material { name: b"", texture, frame })
}

/// Version 1's own part (`LoadLegacyVersion`), with what each subversion adds.
fn legacy<'a>(
    c: &mut Cursor<'a>,
    (version, subversion): (u16, u16),
    indices: Indices,
) -> Result<Model<'a>, Error> {
    let frames = c.count(true)?;
    let materials = c.count(true)?;
    let points = c.count(true)?;
    let polygons = c.count(true)?;
    let groups = c.count(false)?;
    let vertices = c.count(true)?;
    let tags = if subversion != 0 { c.count(false)? } else { 0 };
    let children = if subversion > 1 { c.count(false)? } else { 0 };
    let name = c.string()?;
    let centre_at = c.at;
    c.skip(1, POINT_BYTES + 1)?;
    if subversion > 2 {
        c.skip(points, 4)?;
    }
    let polygons_at = c.at;
    let [groups_at, materials_at, vertices_at] =
        legacy_lists(c, [polygons, groups, materials, vertices, points], indices)?;
    let tags_at = c.at;
    for _ in 0..tags {
        c.string()?;
    }
    let frames_at = c.at;
    let frame_bytes = legacy_frame_bytes(subversion, points, vertices, polygons, tags);
    c.skip(frames, frame_bytes)?;
    let quantized = subversion > 2;
    let normals_in_frame = 4 + points * POINT_BYTES;
    let normal_bytes = if quantized { 2 } else { POINT_BYTES };
    let polygon_normal_bytes = if quantized { 0 } else { polygons * POINT_BYTES };
    let tags_in_frame = normals_in_frame + vertices * normal_bytes + polygon_normal_bytes;
    let transform_in_frame = if subversion > 1 { tags_in_frame + tags * POINT_BYTES } else { 0 };
    assert!(tags_in_frame + tags * POINT_BYTES <= frame_bytes, "tags inside the frame");
    let layout = Layout::Legacy {
        polygons,
        polygons_at,
        groups,
        groups_at,
        materials_at,
        vertices_at,
        normals_in_frame,
        quantized,
    };
    let bytes = c.bytes;
    let (children_at, end) = (c.at, c.at);
    assert!(frames_at >= materials_at);
    assert!(vertices_at >= materials_at && materials_at > polygons_at);
    assert_eq!(c.at - frames_at, frames * frame_bytes);
    assert!(subversion > 1 || children == 0, "children came with subversion 2");
    Ok(Model {
        version,
        subversion,
        name,
        vertices,
        materials,
        frames,
        children,
        layout,
        bytes,
        frames_at,
        frame_bytes,
        children_at,
        end,
        tags,
        tags_at,
        tags_in_frame,
        transform_in_frame,
        centre_at,
    })
}

/// The legacy lists after the polygons' start, each index checked: the polygons (three corners
/// naming vertices), the polygon groups, the materials (naming polygons) and the vertices
/// (naming points). `counts` is polygons, groups, materials, vertices, points; returns where
/// the groups, the materials and the vertices start.
fn legacy_lists(c: &mut Cursor<'_>, counts: [u32; 5], indices: Indices) -> Result<[u32; 3], Error> {
    let [polygons, groups, materials, vertices, points] = counts;
    let polygons_at = c.at;
    let known = indices == Indices::Known;
    if known {
        c.skip(polygons, 3 * CORNER_BYTES)?;
    }
    for _ in 0..if known { 0 } else { polygons * 3 } {
        let at = c.at;
        if c.u32()? >= vertices {
            return Err(Error::BadIndex { offset: at });
        }
        c.skip(1, CORNER_BYTES - 4)?;
    }
    let groups_at = c.at;
    for _ in 0..groups {
        c.string()?;
        let count = c.count(false)?;
        c.skip(count, 4)?;
    }
    let materials_at = c.at;
    for _ in 0..materials {
        let at = c.at;
        let count = c.count(false)?;
        if !known && (0..count).any(|_| c.u32().map_or(true, |p| p >= polygons)) {
            return Err(Error::BadIndex { offset: at });
        }
        c.at = at;
        legacy_material(c)?;
    }
    let vertices_at = c.at;
    if known {
        c.skip(vertices, 8)?;
    }
    for _ in 0..if known { 0 } else { vertices } {
        let at = c.at;
        if c.u32()? >= points {
            return Err(Error::BadIndex { offset: at });
        }
        c.skip(1, 4)?;
    }
    assert_eq!(groups_at - polygons_at, polygons * 3 * CORNER_BYTES, "three corners each");
    assert!(materials_at >= groups_at && vertices_at > materials_at, "in file order");
    assert_eq!(c.at - vertices_at, vertices * 8, "a point and a float each");
    Ok([groups_at, materials_at, vertices_at])
}

/// A legacy frame's size: its leading `f32`, the points, a normal per vertex (12 bytes before
/// subversion 3, a 2-byte quantized index from it), polygon normals before subversion 3, tag
/// points from subversion 1, a transformation from 2 and a bounding box from 3
/// (`LoadLegacyFrameChunk`).
fn legacy_frame_bytes(
    subversion: u16,
    points: u32,
    vertices: u32,
    polygons: u32,
    tags: u32,
) -> u32 {
    assert!(subversion <= 3);
    let normal_bytes = if subversion < 3 { POINT_BYTES } else { 2 };
    let mut bytes = 4 + points * POINT_BYTES + vertices * normal_bytes;
    if subversion < 3 {
        bytes += polygons * POINT_BYTES;
    }
    if subversion > 0 {
        bytes += tags * POINT_BYTES;
    }
    if subversion > 1 {
        bytes += TRANSFORM_BYTES;
    }
    if subversion > 2 {
        bytes += BOUNDS_BYTES;
    }
    assert!(bytes > points * POINT_BYTES);
    bytes
}

/// The name a part must start with to be a turret (`EEGraphicObject::CollectParts` 004d1ad4
/// compares it with `strncmp` against the string at 008298e8).
pub const TURRET_PREFIX: &[u8] = b"turret_";

/// One turret part of a model, as `EEGraphicObject::CollectParts` records it when the graphic
/// loads (its 0x50-byte record, `FUN_004d3cca`): where the part's origin lies in the root
/// model's space, and its accumulated transformation's rotation, row by row (`x' = r0·x +
/// r1·y + r2·z`). The simulation turns each turret about its own axes (`notes/combat.md` 2.8).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TurretPart {
    pub point: [f32; 3],
    pub rotation: [f32; 9],
}

/// `GETransformation::Apply(GETransformation const&, GETransformation&)` (`lle` 100468a9):
/// `this · other`, each entry `(b2j·ai2 + b1j·ai1) + b0j·ai0` on the stack, plus `ai3` for the
/// translation, stored once. The bottom row is the affine one; nothing reads it.
fn compose(this: &[f32; 16], other: &[f32; 16]) -> [f32; 16] {
    let mut out = [0.0f32; 16];
    for row in 0..3 {
        let a = |k: usize| f64::from(this[row * 4 + k]);
        for column in 0..4 {
            let b = |k: usize| f64::from(other[k * 4 + column]);
            let mut sum = b(2) * a(2) + b(1) * a(1) + b(0) * a(0);
            if column == 3 {
                sum += a(3);
            }
            #[allow(clippy::cast_possible_truncation, reason = "the store to f32")]
            let stored = sum as f32;
            out[row * 4 + column] = stored;
        }
    }
    out[15] = 1.0;
    assert!(out[12] == 0.0 && out[13] == 0.0 && out[14] == 0.0, "an affine result");
    assert!(out[15] == 1.0, "an affine result");
    out
}

/// `GETransformation::Apply(GE3DPoint const&, GE3DPoint&)` (`lle` 10004ab4) of the origin: each
/// component `((0·m2 + 0·m1) + 0·m0) + t`, which is the translation up to the sign of a zero.
fn origin_of(matrix: &[f32; 16]) -> [f32; 3] {
    let mut point = [0.0f32; 3];
    for (row, value) in point.iter_mut().enumerate() {
        let m = |k: usize| f64::from(matrix[row * 4 + k]);
        let sum = 0.0 * m(2) + 0.0 * m(1) + 0.0 * m(0) + m(3);
        #[allow(clippy::cast_possible_truncation, reason = "the store to f32")]
        let stored = sum as f32;
        *value = stored;
    }
    assert!(point[0] == matrix[3] && point[1] == matrix[7], "the translation");
    assert!(point[2] == matrix[11], "the translation");
    point
}

/// The model's turret parts, as `EEGraphicObject::CollectParts` (004d1ad4) gathers them from
/// the graphic's base model when it loads (`LoadGraphicModels_004d29bc`): from the identity,
/// each part's transformation is the parent's times the part's own (frame 0's), and a part
/// whose name starts with [`TURRET_PREFIX`] is recorded with that transformation and its
/// origin; then its children, in order, depth first. Writes the first `out.len()` parts and
/// returns how many the model has.
pub fn turret_parts(root: &Model<'_>, out: &mut [TurretPart]) -> u32 {
    let mut identity = [0.0f32; 16];
    (identity[0], identity[5], identity[10], identity[15]) = (1.0, 1.0, 1.0, 1.0);
    // One frame per open model: the model, its accumulated transformation, the next child.
    let mut open = [(*root, identity, 0u32); DEPTH_MAX as usize + 1];
    let mut depth = 0usize;
    let mut count = 0u32;
    let mut visit = |node: &Model<'_>, parent: &[f32; 16], count: &mut u32| {
        let placed = compose(parent, &node.frame_transform(0));
        if node.name.starts_with(TURRET_PREFIX) {
            let point = origin_of(&placed);
            let rotation = [0, 1, 2, 4, 5, 6, 8, 9, 10].map(|k| placed[k]);
            if let Some(slot) = out.get_mut(index(*count)) {
                *slot = TurretPart { point, rotation };
            }
            *count += 1;
        }
        placed
    };
    open[0].1 = visit(root, &identity, &mut count);
    // Each step enters a child or leaves a model; the file bounds the models.
    for _ in 0..=2 * root.bytes.len() {
        let (node, placed, next) = open[depth];
        if next == node.children {
            if depth == 0 {
                assert!(open[0].2 == root.children, "every child visited");
                return count;
            }
            depth -= 1;
            continue;
        }
        open[depth].2 += 1;
        let child = node.child(next);
        let child_placed = visit(&child, &placed, &mut count);
        depth += 1;
        assert!(depth < open.len(), "parse bounds the depth");
        open[depth] = (child, child_placed, 0);
    }
    unreachable!("every model takes bytes")
}

fn index(value: u32) -> usize {
    const _: () = assert!(usize::BITS >= 32);
    let converted = usize::try_from(value).expect("usize holds u32");
    assert_eq!(u32::try_from(converted), Ok(value));
    converted
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn words(out: &mut Vec<u8>, values: &[u32]) {
        for v in values {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }

    fn floats(out: &mut Vec<u8>, values: &[f32]) {
        for v in values {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }

    fn string(out: &mut Vec<u8>, text: &[u8]) {
        words(out, &[u32::try_from(text.len() + 1).unwrap()]);
        out.extend_from_slice(text);
        out.push(0);
    }

    /// A version-2 model: one triangle, three vertices, one material, one frame, two levels
    /// of detail, and `children` copies of itself as children (without grandchildren).
    fn current(children: u32) -> Vec<u8> {
        let mut out = Vec::from(*b"SSMF");
        out.extend_from_slice(&[2, 0, 0, 0]);
        words(&mut out, &[1, 3, 0, 1, 1, children, 2]);
        string(&mut out, b"Root");
        floats(&mut out, &[0.0; 3]);
        words(&mut out, &[1, 0, 1, 2, 0]);
        string(&mut out, b"Skin");
        words(&mut out, &[7, 0, 1, 0, 0, 0, 0]);
        string(&mut out, b"tex.sst");
        floats(&mut out, &[0.5]);
        for v in 0..3u8 {
            let x = f32::from(v);
            floats(&mut out, &[x, 0.0, 0.0, 0.0, 0.0, 1.0, x, 1.0]);
        }
        floats(&mut out, &[0.0; 16]);
        floats(&mut out, &[-1.0, -2.0, 0.0, 1.0, 2.0, 3.5]);
        out
    }

    /// A material whose triangle range runs past a level's list, or whose vertex range runs
    /// past the model's, is refused when the file is read: the accessors that return those
    /// ranges (which assert them) can then never panic on a damaged file.
    #[test]
    fn material_ranges_past_their_lists_are_refused() {
        let file = current(0);
        assert!(Model::parse(&file).is_ok());
        let skin = file.windows(5).position(|w| w == b"Skin\0").unwrap() + 5;
        // The words after the name: frame, level 0 (first, count), level 1, vertices.
        let patch = |word: usize, value: u32| {
            let mut bad = file.clone();
            let at = skin + 4 * word;
            bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
            Model::parse(&bad).map(|_| ())
        };
        assert!(matches!(patch(2, 2), Err(Error::BadIndex { .. })), "one triangle in level 0");
        assert!(matches!(patch(1, 1), Err(Error::BadIndex { .. })), "first past the end");
        assert!(matches!(patch(2, u32::MAX), Err(Error::BadIndex { .. })), "a sum that wraps");
        assert!(matches!(patch(4, 1), Err(Error::BadIndex { .. })), "level 1 has none");
        assert!(matches!(patch(6, 4), Err(Error::BadIndex { .. })), "three vertices");
        assert!(patch(6, 3).is_ok(), "all of them is fine");
    }

    /// A child read again from a parsed model, its indices taken as known, is the same model as
    /// one read with every index checked, whatever its layout.
    #[test]
    fn a_child_read_again_is_the_one_parsed() {
        let mut file = current(2);
        let child = current(0);
        file.extend_from_slice(&child);
        file.extend_from_slice(&child);
        let (model, _) = Model::parse(&file).unwrap();
        let mut at = model.children_at;
        for which in 0..2 {
            let checked = Model::at(&file, at, Indices::Check).unwrap();
            let again = model.child(which);
            assert_eq!(std::format!("{checked:?}"), std::format!("{again:?}"), "{which}");
            at = checked.end;
        }
        assert_eq!(at, model.end, "both children read");
    }

    /// The accessors read what was written, children included; every truncation is an error,
    /// a vertex index out of range is one, and bytes after the model are reported.
    #[test]
    fn reads_a_model_and_its_children() {
        let mut file = current(2);
        let child = current(0);
        file.extend_from_slice(&child);
        file.extend_from_slice(&child);
        let (model, trailing) = Model::parse(&file).unwrap();
        assert_eq!(trailing, 0);
        assert_eq!(
            (model.name, model.vertices, model.children, model.lods()),
            (&b"Root"[..], 3, 2, 2)
        );
        assert_eq!(model.triangles(0).collect::<Vec<_>>(), [[0, 1, 2]]);
        assert_eq!(model.triangles(1).count(), 0);
        assert_eq!(model.material(0), Material { name: b"Skin", texture: b"tex.sst", frame: 7 });
        assert_eq!(model.vertex(0, 2).position, [2.0, 0.0, 0.0]);
        assert_eq!(model.vertex(0, 1).texture, [1.0, 1.0]);
        assert_eq!(model.child(1).name, b"Root");
        assert_eq!(model.bounds(0), Some([[-1.0, -2.0, 0.0], [1.0, 2.0, 3.5]]), "the frame's box");
        for cut in 0..file.len() {
            assert!(Model::parse(&file[..cut]).is_err(), "{cut}");
        }
        file.extend_from_slice(&[1, 2, 3]);
        assert_eq!(Model::parse(&file).unwrap().1, 3);
        let mut bad = current(0);
        // The first triangle's first index: after the header, counts, name, center and count.
        let at = 8 + 28 + 9 + 12 + 4;
        bad[at] = 9;
        assert!(matches!(Model::parse(&bad), Err(Error::BadIndex { .. })));
    }

    /// A legacy subversion-3 model: one triangle over three points, one material listing it,
    /// a `player color` group, one tag point, and quantized normals.
    fn legacy_model() -> Vec<u8> {
        let mut out = Vec::from(*b"SSMF");
        out.extend_from_slice(&[1, 0, 3, 0]);
        words(&mut out, &[1, 1, 3, 1, 1, 3, 1, 0]);
        string(&mut out, b"Old");
        floats(&mut out, &[0.0; 3]);
        out.push(0);
        words(&mut out, &[0, 0, 0]);
        for corner in 0..3u8 {
            words(&mut out, &[u32::from(corner)]);
            floats(&mut out, &[f32::from(corner) * 0.25, 0.5]);
            floats(&mut out, &[1.0; 3]);
            floats(&mut out, &[0.0; 4]);
        }
        string(&mut out, b"player color");
        words(&mut out, &[1, 0]);
        words(&mut out, &[1, 0]);
        out.push(1);
        string(&mut out, b"skin.sst");
        words(&mut out, &[0]);
        for vertex in 0..3u32 {
            words(&mut out, &[2 - vertex]);
            floats(&mut out, &[0.0]);
        }
        string(&mut out, b"attack");
        floats(&mut out, &[0.5]);
        floats(&mut out, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0, 0.0]);
        // Normals: the -x face's centre, the +z face's centre, and one past the table.
        let normals = [20 * 246 + 20, 20 * 246 + 5 * 41 + 20, QUANTIZED_NORMALS];
        for normal in normals {
            out.extend_from_slice(&normal.to_le_bytes());
        }
        floats(&mut out, &[7.0, 8.0, 9.0]);
        let mut transform = [0.0f32; 16];
        (transform[0], transform[5], transform[10], transform[15]) = (1.0, 1.0, 1.0, 1.0);
        transform[3] = 4.0;
        floats(&mut out, &transform);
        floats(&mut out, &[0.0, 0.0, 0.0, 1.0, 1.0, 2.5]);
        out
    }

    /// The legacy reader finds every part where the engine does: corners with their texture
    /// coordinates, the material's polygon list, the group, the tag point, the transformation,
    /// and each vertex's point and quantized normal; a material naming a polygon the model
    /// lacks is an error.
    #[test]
    fn reads_a_legacy_model() {
        let file = legacy_model();
        let (model, trailing) = Model::parse(&file).unwrap();
        assert_eq!((model.version, model.subversion, trailing), (1, 3, 0));
        assert_eq!(model.legacy_corner(0, 2), Some((2, [0.5, 0.5])));
        assert_eq!(model.legacy_material_polygons(0).collect::<Vec<_>>(), [0]);
        assert_eq!(model.material(0).texture, b"skin.sst");
        let (name, members) = model.legacy_group(0);
        assert_eq!((name, members.collect::<Vec<_>>()), (&b"player color"[..], Vec::from([0])));
        assert_eq!(model.tag_point(0, b"attack"), Some([7.0, 8.0, 9.0]));
        assert_eq!(model.frame_transform(0)[3], 4.0);
        assert_eq!(model.bounds(0).map(|b| b[1][2]), Some(2.5), "subversion 3 stores a box");
        let first = model.vertex(0, 0);
        assert_eq!(first.position, [0.0, 2.0, 0.0], "vertex 0 is point 2");
        // The -x face's centre: `20 · 0.05 − 1` rounded once is not zero but 1.49e-8.
        #[allow(clippy::cast_possible_truncation, reason = "rounded to f32 as the engine does")]
        let centre = (20.0 * f64::from(0.05f32) - 1.0) as f32;
        assert!(centre > 0.0 && centre < 1e-7);
        assert_eq!(first.normal, [-1.0, centre, centre]);
        assert_eq!(model.vertex(0, 2).normal, [0.0; 3], "past the table");
        let mut bad = file.clone();
        // The material's polygon index: before its flag and its texture's length and name.
        let at = file.windows(8).position(|w| w == b"skin.sst").unwrap() - 4 - 1 - 4;
        bad[at] = 1;
        assert!(matches!(Model::parse(&bad), Err(Error::BadIndex { .. })));
    }

    /// The quantized table: every entry is a unit vector pointing out of its own face, the
    /// faces' centres are the axes (up to the initializer's rounding of 20 · 0.05 − 1), and
    /// an index past the table has none.
    #[test]
    fn quantized_normals_cover_the_cube() {
        for which in 0..QUANTIZED_NORMALS {
            let v = quantized_normal(which).unwrap();
            let length: f64 = v.iter().map(|x| f64::from(*x) * f64::from(*x)).sum();
            assert!((length - 1.0).abs() < 1e-6, "{which}: unit length");
            let face = (which % 246) / 41;
            let axis = usize::from(face % 3);
            assert_eq!(v[axis] > 0.0, face >= 3, "{which}: out of its face");
            assert!(v.iter().all(|x| x.abs() <= v[axis].abs()), "{which}: its face's axis");
        }
        assert_eq!(quantized_normal(20 * 246 + 3 * 41 + 20).unwrap()[0], 1.0);
        assert_eq!(quantized_normal(QUANTIZED_NORMALS), None);
        assert_eq!(quantized_normal(u16::MAX), None);
    }
}

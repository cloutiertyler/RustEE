//! `GEModel::ConvertLegacyModel` (1002a974, `Low-Level Engine.dll`): the engine never draws a
//! legacy model (version 1) as it was stored. Once loaded it is made into a current one, which
//! every other function then takes:
//!
//! 1. a vertex whose polygon corners disagree on the texture coordinate is split: the vertex
//!    keeps the coordinate of the last corner that names it, and every other distinct
//!    coordinate, in the order the polygons first ask for it, becomes a new vertex after the
//!    stored ones;
//! 2. each material that lists polygons becomes one with a range of triangles. When some of its
//!    polygons are in a `player color` group they go to a second material of that name right
//!    after it, with the same texture; when all of them are, the material itself takes the name.
//!    Both keep the number of the stored material as their texture frame word (the file's own
//!    word is read and dropped, `LoadLegacyMaterialsChunk` 1002c770);
//! 3. the vertices are laid out again material by material, each material holding its own copy
//!    of the vertices its triangles use, in the order of 1, and its triangles index from there.
//!
//! [`convert_legacy`] writes the result in the current layout, as a file [`Model::parse`] reads,
//! so the draw, the tag points and the parts take a converted model like any other. No
//! allocation: the caller gives the output and the working words [`conversion_needs`] asks for.

use crate::{
    BOUNDS_BYTES, Error, Indices, Layout, Model, POINT_BYTES, TRANSFORM_BYTES, VERTEX_BYTES, index,
};

/// The group whose polygons wear the owner's colour, and the material the conversion makes of
/// them (`s_player_color_100d6004`). The group name the loader compares with is a string built
/// at run time (`DAT_1010b0d8`); in the install the groups with owners' polygons are all
/// named so **[likely]**.
pub const PLAYER_COLOR: &[u8] = b"player color";

/// What [`convert_legacy`] needs for a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Needs {
    /// Working words.
    pub words: u32,
    /// Output bytes at most.
    pub bytes: u32,
}

/// The largest converted file, far above the install's (the biggest is under a megabyte): a
/// damaged count asks for no more.
const CONVERTED_BYTES_MAX: u32 = 1 << 28;
/// A name or texture kept, with what surrounds it, at most this many fixed bytes a node.
const NODE_BYTES: u32 = 128;
/// A material's fixed bytes: two lengths, a word, a level's range, the vertices' range.
const MATERIAL_BYTES: u32 = 4 + 4 + 8 + 8 + 4;

/// What converting `file` takes, or `None` when it has no legacy model to convert (a current
/// file, or one before subversion 3, which stores no bounding box and the install has none of).
pub fn conversion_needs(file: &[u8]) -> Result<Option<Needs>, Error> {
    let mut needs = Needs { words: 0, bytes: 0 };
    let mut legacy = false;
    let limit = Error::BadCount { offset: 0 };
    let (root, _) = Model::parse(file)?;
    let mut at = 0u32;
    // Nodes lie one after another, each before its children.
    while at < root.end {
        let node = Model::at(file, at, Indices::Check)?;
        assert!(node.children_at > at, "a node takes bytes");
        let own = node.children_at - at;
        needs.bytes = needs.bytes.checked_add(own).ok_or(limit)?;
        if let Layout::Legacy { polygons, quantized, .. } = node.layout {
            if !quantized {
                return Ok(None);
            }
            legacy = true;
            check_lists(&node, polygons, at)?;
            let corners = polygons.checked_mul(3).ok_or(limit)?;
            let points = node.vertices.checked_add(corners).ok_or(limit)?;
            let words = corners.checked_mul(3).and_then(|w| w.checked_add(points.checked_mul(4)?));
            needs.words = needs.words.max(words.ok_or(limit)?);
            let vertices = corners.checked_mul(VERTEX_BYTES).ok_or(limit)?;
            let frames = vertices.checked_mul(node.frames).ok_or(limit)?;
            let names = node.materials.checked_mul(2 * MATERIAL_BYTES + 64).ok_or(limit)?;
            let more = [frames, corners * 4, names, own, NODE_BYTES, own];
            for bytes in more {
                needs.bytes = needs.bytes.checked_add(bytes).ok_or(limit)?;
            }
        }
        at = node.children_at;
    }
    if needs.bytes > CONVERTED_BYTES_MAX {
        return Err(limit);
    }
    assert!(at == root.end, "the nodes tile the file");
    assert!(!legacy || needs.words > 0, "a legacy model has polygons");
    Ok(legacy.then_some(needs))
}

/// The materials' polygon lists hold at least one polygon and no more than there are: every
/// shipped legacy model's lists hold each polygon once. The node starts at `offset`.
fn check_lists(node: &Model<'_>, polygons: u32, offset: u32) -> Result<(), Error> {
    assert!(polygons > 0, "counts checked it");
    let listed = (0..node.materials).map(|m| node.legacy_material_polygons(m).count()).sum();
    let fits = 1..=index(polygons);
    assert!(fits.contains(&1), "a polygon at least");
    if fits.contains(&listed) { Ok(()) } else { Err(Error::BadCount { offset }) }
}

/// Writes `file` with each legacy model in it converted, in the current layout, and returns the
/// bytes written. `words` and `out` are at least what [`conversion_needs`] says.
pub fn convert_legacy(file: &[u8], words: &mut [u32], out: &mut [u8]) -> Result<u32, Error> {
    let (root, _) = Model::parse(file)?;
    let mut out = Writer { bytes: out, at: 0 };
    let mut at = 0u32;
    while at < root.end {
        let node = Model::at(file, at, Indices::Check)?;
        match node.layout {
            Layout::Current { .. } => out.put(&file[index(at)..index(node.children_at)]),
            Layout::Legacy { quantized: false, .. } => {
                return Err(Error::NotAModel { offset: at });
            }
            Layout::Legacy { polygons, .. } => {
                check_lists(&node, polygons, at)?;
                convert_node(&node, words, &mut out);
            }
        }
        assert!(node.children_at > at, "a node takes bytes");
        at = node.children_at;
    }
    assert!(out.at > 0, "a model was written");
    Ok(out.at)
}

/// The output, written forward. The caller's buffer is as long as [`conversion_needs`] asks.
struct Writer<'o> {
    bytes: &'o mut [u8],
    at: u32,
}

impl Writer<'_> {
    fn put(&mut self, bytes: &[u8]) {
        let end = index(self.at) + bytes.len();
        assert!(end <= self.bytes.len(), "the output is as long as conversion_needs asks");
        self.bytes[index(self.at)..end].copy_from_slice(bytes);
        self.at += u32::try_from(bytes.len()).expect("inside the output");
        assert_eq!(index(self.at), end);
    }

    fn word(&mut self, word: u32) {
        self.put(&word.to_le_bytes());
    }

    fn string(&mut self, text: &[u8]) {
        assert!(!text.contains(&0), "a string stops at its first zero");
        self.word(u32::try_from(text.len()).expect("read with a u32 length"));
        self.put(text);
    }

    fn floats(&mut self, values: &[f32]) {
        assert!(values.len() <= 16, "a point, a pair or a matrix");
        for value in values {
            self.put(&value.to_le_bytes());
        }
    }
}

/// The conversion's tables for one node, over the caller's words.
struct Tables<'w> {
    /// Each polygon's three corners, as vertices of `points`.
    corners: &'w mut [u32],
    /// The vertices after the split: the stored vertex each copies, and its texture coordinate
    /// as bits, three words each.
    points: &'w mut [u32],
    points_used: u32,
    /// The polygons in the materials' order, with each material's triangles together.
    triangles: &'w mut [u32],
    triangles_used: u32,
    /// The vertices in the materials' order, as places in `points`.
    vertices: &'w mut [u32],
    vertices_used: u32,
    /// Where a vertex of `points` lies among the material being written's.
    local: &'w mut [u32],
}

/// A vertex the material being written does not use.
const UNUSED: u32 = u32::MAX;

/// A material the conversion makes.
#[derive(Clone, Copy)]
struct Made {
    /// The stored material.
    from: u32,
    /// Its number among the stored materials that list polygons (`GEMaterial + 0x3c`).
    frame: u32,
    /// Its polygons: those of `from` that are (`Some(true)`) or are not in a player colour
    /// group, or all of them.
    owned: Option<bool>,
    player_color: bool,
}

impl Made {
    fn holds(&self, node: &Model<'_>, polygon: u32) -> bool {
        assert!(self.from < node.materials, "a stored material");
        self.owned.is_none_or(|owned| owned == in_player_color(node, polygon))
    }
}

/// Whether `polygon` is in a group named [`PLAYER_COLOR`].
fn in_player_color(node: &Model<'_>, polygon: u32) -> bool {
    assert_eq!(node.version, 1, "a legacy model");
    (0..node.legacy_groups()).any(|group| {
        let (name, mut members) = node.legacy_group(group);
        name == PLAYER_COLOR && members.any(|p| p == polygon)
    })
}

/// The materials the conversion makes, in order, handed to `each`; returns how many.
fn materials(node: &Model<'_>, each: &mut dyn FnMut(Made)) -> u32 {
    let (mut made, mut frame) = (0u32, 0u32);
    for from in 0..node.materials {
        let listed = node.legacy_material_polygons(from).count();
        if listed == 0 {
            continue;
        }
        let owned =
            node.legacy_material_polygons(from).filter(|p| in_player_color(node, *p)).count();
        if owned == 0 || owned == listed {
            each(Made { from, frame, owned: None, player_color: owned != 0 });
            made += 1;
        } else {
            each(Made { from, frame, owned: Some(false), player_color: false });
            each(Made { from, frame, owned: Some(true), player_color: true });
            made += 2;
        }
        frame += 1;
    }
    assert!(frame <= node.materials, "a number each");
    assert!(made >= frame && made <= frame * 2, "split in two at most");
    made
}

/// Converts `node` and writes it, without its children, which follow it.
fn convert_node(node: &Model<'_>, words: &mut [u32], out: &mut Writer<'_>) {
    let Layout::Legacy { polygons, .. } = node.layout else {
        unreachable!("only a legacy model is converted");
    };
    let corners = index(polygons) * 3;
    let points = index(node.vertices) + corners;
    let (corner_words, rest) = words.split_at_mut(corners);
    let (point_words, rest) = rest.split_at_mut(points * 3);
    let (triangles, rest) = rest.split_at_mut(corners);
    let (vertices, rest) = rest.split_at_mut(corners);
    let mut tables = Tables {
        corners: corner_words,
        points: point_words,
        points_used: 0,
        triangles,
        triangles_used: 0,
        vertices,
        vertices_used: 0,
        local: &mut rest[..points],
    };
    split(node, polygons, &mut tables);
    let count = materials(node, &mut |made| lay_out(node, made, &mut tables, None));
    assert!(tables.triangles_used <= polygons * 3, "each polygon in one material");
    write_head(node, count, &mut tables, out);
    write_frames(node, &tables, out);
}

/// Step 1: the vertices with the copies their corners' texture coordinates need, and the
/// polygons' corners moved to them.
fn split(node: &Model<'_>, polygons: u32, tables: &mut Tables<'_>) {
    let corner = |polygon, which| {
        let (vertex, texture) = node.legacy_corner(polygon, which).expect("a legacy model");
        (vertex, texture)
    };
    for vertex in 0..node.vertices {
        let at = index(vertex) * 3;
        tables.points[at..at + 3].copy_from_slice(&[vertex, 0, 0]);
    }
    for polygon in 0..polygons {
        for which in 0..3 {
            let (vertex, texture) = corner(polygon, which);
            let at = index(vertex) * 3;
            tables.points[at + 1..at + 3].copy_from_slice(&texture.map(f32::to_bits));
            tables.corners[index(polygon * 3 + which)] = vertex;
        }
    }
    let same = |point: &[u32], texture: [f32; 2]| {
        [f32::from_bits(point[1]), f32::from_bits(point[2])] == texture
    };
    let mut used = node.vertices;
    for vertex in 0..node.vertices {
        let first = used;
        for polygon in 0..polygons {
            // A polygon's first corner on the vertex alone is looked at, as the engine does.
            let Some(which) = (0..3).find(|k| corner(polygon, *k).0 == vertex) else { continue };
            let texture = corner(polygon, which).1;
            let at = index(vertex) * 3;
            if same(&tables.points[at..at + 3], texture) {
                continue;
            }
            let known = (first..used).find(|p| {
                let at = index(*p) * 3;
                same(&tables.points[at..at + 3], texture)
            });
            let point = known.unwrap_or(used);
            if known.is_none() {
                let at = index(used) * 3;
                let [u, v] = texture.map(f32::to_bits);
                tables.points[at..at + 3].copy_from_slice(&[vertex, u, v]);
                used += 1;
            }
            tables.corners[index(polygon * 3 + which)] = point;
        }
    }
    tables.points_used = used;
    assert!(used >= node.vertices, "the stored vertices stay");
    assert!(index(used) * 3 <= tables.points.len(), "a copy a corner at most");
}

/// Steps 2 and 3 for one material: its triangles after the others', and its own copies of their
/// vertices, the triangles counting from the first. Written to `out` too, when given.
fn lay_out(node: &Model<'_>, made: Made, tables: &mut Tables<'_>, out: Option<&mut Writer<'_>>) {
    let (first_index, first_vertex) = (tables.triangles_used, tables.vertices_used);
    tables.local[..index(tables.points_used)].fill(UNUSED);
    for polygon in node.legacy_material_polygons(made.from) {
        if !made.holds(node, polygon) {
            continue;
        }
        for which in 0..3 {
            let point = tables.corners[index(polygon * 3 + which)];
            tables.local[index(point)] = 0;
            tables.triangles[index(tables.triangles_used)] = point;
            tables.triangles_used += 1;
        }
    }
    for point in 0..tables.points_used {
        if tables.local[index(point)] != UNUSED {
            tables.local[index(point)] = tables.vertices_used - first_vertex;
            tables.vertices[index(tables.vertices_used)] = point;
            tables.vertices_used += 1;
        }
    }
    for corner in first_index..tables.triangles_used {
        let point = tables.triangles[index(corner)];
        tables.triangles[index(corner)] = tables.local[index(point)];
    }
    let (indices, vertices) =
        (tables.triangles_used - first_index, tables.vertices_used - first_vertex);
    assert!(indices % 3 == 0 && indices > 0, "whole triangles, and some");
    assert!(vertices <= indices, "no vertex a triangle does not use");
    if let Some(out) = out {
        let material = node.material(made.from);
        // A legacy material has no name of its own.
        out.string(if made.player_color { PLAYER_COLOR } else { b"" });
        out.word(made.frame);
        out.word(first_index / 3);
        out.word(indices / 3);
        out.word(first_vertex);
        out.word(vertices);
        out.string(material.texture);
    }
}

/// The current layout's parts before the frames: the header and counts, the name and centre,
/// the one level's triangles, the `count` materials and the tag points' names.
fn write_head(node: &Model<'_>, count: u32, tables: &mut Tables<'_>, out: &mut Writer<'_>) {
    let triangles = tables.triangles_used / 3;
    out.put(b"SSMF");
    out.put(&[2, 0, 0, 0]);
    let vertices = tables.vertices_used;
    for word in [triangles, vertices, node.tags, count, node.frames, node.children, 1] {
        out.word(word);
    }
    out.string(node.name);
    out.floats(&node.centre());
    out.word(triangles);
    for word in &tables.triangles[..index(triangles) * 3] {
        out.word(*word);
    }
    // The materials are laid out again as they are written: the same tables.
    (tables.triangles_used, tables.vertices_used) = (0, 0);
    let again = materials(node, &mut |made| lay_out(node, made, tables, Some(&mut *out)));
    assert_eq!(again, count, "the same materials");
    assert_eq!(tables.vertices_used, vertices, "the same vertices");
    for tag in 0..node.tags {
        out.string(node.tag_name(tag));
    }
}

/// Each frame as the current layout stores it, its vertices in the materials' order.
fn write_frames(node: &Model<'_>, tables: &Tables<'_>, out: &mut Writer<'_>) {
    let start = out.at;
    for frame in 0..node.frames {
        out.floats(&[node.radius(frame)]);
        for point in &tables.vertices[..index(tables.vertices_used)] {
            let at = index(*point) * 3;
            let vertex = node.vertex(frame, tables.points[at]);
            out.floats(&vertex.position);
            out.floats(&vertex.normal);
            out.word(tables.points[at + 1]);
            out.word(tables.points[at + 2]);
        }
        for tag in 0..node.tags {
            out.floats(&node.tag_position(frame, tag));
        }
        out.floats(&node.frame_transform(frame));
        let [least, most] = node.bounds(frame).expect("subversion 3 stores a box");
        out.floats(&least);
        out.floats(&most);
    }
    let size = 4
        + tables.vertices_used * VERTEX_BYTES
        + node.tags * POINT_BYTES
        + TRANSFORM_BYTES
        + BOUNDS_BYTES;
    assert_eq!(out.at - start, node.frames * size, "the current layout's frames");
    assert!(node.frames > 0, "a frame at least");
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{PLAYER_COLOR, conversion_needs, convert_legacy};
    use crate::Model;
    use std::vec::Vec;

    /// A legacy model of four vertices, each on its own point at (v, 0, 0), and three triangles
    /// `(corners, u)`, each corner's texture coordinate (u, vertex); one material lists
    /// `first`, a second the rest, and the `player color` group lists `owned`.
    fn file(triangles: [([u32; 3], f32); 3], lists: [&[u32]; 2], owned: &[u32]) -> Vec<u8> {
        let mut out = Vec::from(*b"SSMF\x01\0\x03\0");
        let words = |out: &mut Vec<u8>, values: &[u32]| {
            out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
        };
        // Frames, materials, points, polygons, groups, vertices, tags, children; no name.
        words(&mut out, &[1, 2, 4, 3, 1, 4, 0, 0, 0]);
        out.extend([0u8; 12 + 1 + 16]);
        for (corners, u) in triangles {
            for vertex in corners {
                #[allow(clippy::cast_precision_loss, reason = "a small index")]
                let v = vertex as f32;
                words(&mut out, &[vertex, u.to_bits(), v.to_bits()]);
                out.extend([0u8; 28]);
            }
        }
        words(&mut out, &[12]);
        out.extend(PLAYER_COLOR);
        words(&mut out, &[u32::try_from(owned.len()).unwrap()]);
        words(&mut out, owned);
        for (which, list) in lists.iter().enumerate() {
            words(&mut out, &[u32::try_from(list.len()).unwrap()]);
            words(&mut out, list);
            // A texture "a" or "b", and a word that the engine drops.
            out.push(1);
            words(&mut out, &[1]);
            out.push(b"ab"[which]);
            words(&mut out, &[9]);
        }
        (0..4).for_each(|point| words(&mut out, &[point, 0]));
        words(&mut out, &[2.0f32.to_bits()]);
        for point in [0.0f32, 1.0, 2.0, 3.0] {
            words(&mut out, &[point.to_bits(), 0, 0]);
        }
        (0..4).for_each(|_| out.extend([0u8; 2]));
        out.extend([0u8; 64 + 24]);
        out
    }

    fn convert(file: &[u8]) -> Vec<u8> {
        let needs = conversion_needs(file).unwrap().expect("a legacy model");
        let mut words = std::vec![7u32; usize::try_from(needs.words).unwrap()];
        let mut out = std::vec![0u8; usize::try_from(needs.bytes).unwrap()];
        let length = convert_legacy(file, &mut words, &mut out).unwrap();
        out.truncate(usize::try_from(length).unwrap());
        out
    }

    /// Two triangles share vertices 1 and 2 with different coordinates, and a third asks for the
    /// first's again: the stored vertices keep the last corner's, one copy each of the other
    /// coordinate follows them, and each material holds the vertices its triangles use, in that
    /// order, with its triangles counting from the first (1002a974).
    #[test]
    fn a_vertex_splits_by_texture_coordinate() {
        let bytes = convert(&file(
            [([0, 1, 2], 0.25), ([2, 1, 3], 0.5), ([1, 2, 3], 0.25)],
            [&[0, 2], &[1]],
            &[],
        ));
        let (model, trailing) = Model::parse(&bytes).unwrap();
        assert_eq!((model.version, trailing, model.materials), (2, 0, 2));
        // The last corners are the third triangle's, so the second asks for copies: of 1 and 2
        // and 3 in vertex order, vertices 4, 5 and 6.
        assert_eq!((model.material_triangles(0, 0), model.material_vertices(0)), ((0, 2), (0, 4)));
        assert_eq!((model.material_triangles(1, 0), model.material_vertices(1)), ((2, 1), (4, 3)));
        assert_eq!(model.triangles(0).collect::<Vec<_>>(), [[0, 1, 2], [1, 2, 3], [1, 0, 2]]);
        let (first, copied) = (model.vertex(0, 1), model.vertex(0, 4));
        assert_eq!((first.position[0], first.texture), (1.0, [0.25, 1.0]));
        assert_eq!((copied.position[0], copied.texture), (1.0, [0.5, 1.0]));
        assert_eq!(copied.normal, first.normal, "a copy but for the coordinate");
        assert_eq!((model.material(1).texture, model.material(1).frame), (&b"b"[..], 1));
        assert_eq!(model.radius(0), 2.0, "a current vertex's radius");
    }

    /// Part of a material in the group makes a second material of it, with its texture and
    /// number; the whole of one makes it the owner's itself; a material listing nothing is
    /// dropped without a number.
    #[test]
    fn the_owners_polygons_get_their_own_material() {
        let triangles = [([0, 1, 2], 0.0), ([2, 1, 3], 0.0), ([1, 2, 3], 0.0)];
        let names = |bytes: &[u8]| {
            let (model, _) = Model::parse(bytes).unwrap();
            (0..model.materials)
                .map(|m| {
                    let material = model.material(m);
                    let owned = material.name == PLAYER_COLOR;
                    (owned, material.frame, material.texture[0], model.material_triangles(m, 0))
                })
                .collect::<Vec<_>>()
        };
        let bytes = convert(&file(triangles, [&[0, 1], &[2]], &[2, 0]));
        let made = [(false, 0, b'a', (0, 1)), (true, 0, b'a', (1, 1)), (true, 1, b'b', (2, 1))];
        assert_eq!(names(&bytes), made);
        let bytes = convert(&file(triangles, [&[], &[2, 1, 0]], &[]));
        assert_eq!(names(&bytes), [(false, 0, b'b', (0, 3))]);
    }

    /// A list naming a polygon twice, or none at all, is refused, as is a working area for a
    /// current file: there is nothing to convert in one.
    #[test]
    fn bad_lists_are_refused() {
        let triangles = [([0, 1, 2], 0.0), ([2, 1, 3], 0.0), ([1, 2, 3], 0.0)];
        let twice = file(triangles, [&[0, 1, 2], &[2]], &[]);
        assert!(conversion_needs(&twice).is_err());
        assert!(convert_legacy(&twice, &mut [], &mut []).is_err());
        assert!(conversion_needs(&file(triangles, [&[], &[]], &[])).is_err());
        let current = convert(&file(triangles, [&[0, 1], &[2]], &[]));
        assert_eq!(conversion_needs(&current), Ok(None));
    }
}

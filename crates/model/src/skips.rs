//! Frames a model loads from others: the `std::map<unsigned long, long>` the engine's model
//! loader takes (`GEModelManager::LoadModel` 10032542, `GEModel::Load` 1002e39e), which the
//! game fills for the animations it plays at half their frames ("skip alternate frames",
//! `LoadGraphicModels_004d29bc`, `game::models::skip_list`).
//!
//! What the loader does with it **[sure, read in the decompilation]**: `AllocateInternalData`
//! (10030d54) allocates a vertex buffer (`+0x104`) and a tag point array (`+0x10c`) only for
//! the frames the map does not name, then, frame by frame upwards, points each named frame `k`
//! at frame `k + offset`'s, as they stand by then. `LoadFrameChunk` (1002e67b) reads every
//! frame of the file in order: its radius, transformation and box into the frame's own
//! places, but its vertices and tag points into its own buffers only when the map does not
//! name it, and otherwise into the last frame's. Each child model loads with the same map.
//!
//! So a named frame shows the vertices and tag points (the attack point, the weapon mounts,
//! the projectiles' hit test) of the frame it points to, and keeps its own radius,
//! transformation and box. The last frame's buffers hold the last frame's data unless the map
//! names the last frame too: then whatever buffer it points to ends with the last frame's.
//! [`skip_frames`] rewrites the file's bytes to what those buffers hold, so every reader of
//! the model sees what the engine's does. A named frame pointing outside the frames, or at a
//! later named frame (whose buffer the engine has not set by then), points at no buffer the
//! engine allocated; the port leaves such a frame as the file has it **[port]**.

use crate::{Cursor, Error, Indices, Model, POINT_BYTES, index};

/// One entry of the map: frame `frame` takes the vertices and tag points of frame
/// `frame + offset`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skip {
    pub frame: u32,
    pub offset: i32,
}

/// The most frames a node may have for its frames to be skipped (the install's have under a
/// few hundred); a node with more is an error.
pub const SKIP_FRAMES_MAX: usize = 2048;

/// Rewrites every node of the version-2 model `file` as the engine holds it once loaded with
/// the map `skips` (sorted by frame, each frame once): each frame's vertices and tag points
/// become those of the frame whose buffer it ends up showing. Returns how many frames over
/// every node changed. A legacy node is an error: convert the file first
/// (`crate::convert_legacy`), whose frames the engine fills from the same buffers.
pub fn skip_frames(file: &mut [u8], skips: &[Skip]) -> Result<u32, Error> {
    assert!(skips.windows(2).all(|w| w[0].frame < w[1].frame), "sorted, each frame once");
    if skips.is_empty() {
        return Ok(0);
    }
    let (root, _) = Model::parse(file)?;
    let end = root.end;
    let mut at = 0u32;
    let mut changed = 0u32;
    // Nodes lie one after another, each before its children: one pass per node, bounded by
    // the file's bytes.
    for _ in 0..=file.len() / 8 {
        if at >= end {
            break;
        }
        let node = Model::header(&mut Cursor { bytes: file, at }, Indices::Check)?;
        if node.version != 2 {
            return Err(Error::NotAModel { offset: at });
        }
        let next = node.children_at;
        let region = node.tags_in_frame - 4 + node.tags * POINT_BYTES;
        let shape = (node.frames_at, node.frame_bytes, node.frames, region);
        changed += skip_node(file, shape, skips)?;
        assert!(next > at, "a node takes bytes");
        at = next;
    }
    assert_eq!(at, end, "the nodes tile the model");
    assert!(index(end) <= file.len(), "inside the file");
    Ok(changed)
}

/// One node's frames, its shape `(frames_at, frame_bytes, frames, region)` with `region` the
/// bytes after each frame's radius that hold its vertices and tag points.
fn skip_node(file: &mut [u8], shape: (u32, u32, u32, u32), skips: &[Skip]) -> Result<u32, Error> {
    let (frames_at, frame_bytes, frames, region) = shape;
    if index(frames) > SKIP_FRAMES_MAX {
        return Err(Error::BadCount { offset: frames_at });
    }
    assert!(region + 4 <= frame_bytes, "after the radius, inside the frame");
    let named = |k: u32| skips.binary_search_by_key(&k, |s| s.frame).ok().map(|at| skips[at]);
    // The buffer each frame points to (`None`: none the engine allocated), set upwards.
    let mut owner = [None::<u32>; SKIP_FRAMES_MAX];
    for k in 0..frames {
        owner[index(k)] = named(k).is_none().then_some(k);
    }
    for k in 0..frames {
        let Some(skip) = named(k) else { continue };
        let target = i64::from(k) + i64::from(skip.offset);
        owner[index(k)] = u32::try_from(target)
            .ok()
            .filter(|t| *t < frames && (*t < k || named(*t).is_none()))
            .and_then(|t| owner[index(t)]);
    }
    // Whose data each buffer ends with: its own frame's, or the last frame's when the map
    // names the last frame, since every named frame is read into the last frame's buffer.
    let last = frames - 1;
    let overwritten = named(last).and(owner[index(last)]);
    let mut changed = 0u32;
    for k in 0..frames {
        let Some(buffer) = owner[index(k)] else { continue };
        let source = if overwritten == Some(buffer) { last } else { buffer };
        if source == k {
            continue;
        }
        let from = index(frames_at + source * frame_bytes + 4);
        let to = index(frames_at + k * frame_bytes + 4);
        file.copy_within(from..from + index(region), to);
        changed += 1;
    }
    assert!(changed <= frames, "each frame once");
    assert!(overwritten.is_none_or(|b| b < frames), "a buffer of the node");
    Ok(changed)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Skip, skip_frames};
    use crate::Model;
    use std::vec::Vec;

    /// A version-2 node of `frames` frames with one triangle and a tag point named `attack`,
    /// and `children` children (whose bytes follow). Frame `k` has radius `k`, vertex `v` at
    /// `(10k + v, base, 0)`, its tag at `(k, base, 0)`, and `k` in its transformation's corner.
    fn node(frames: u32, children: u32, base: f32) -> Vec<u8> {
        let mut out = Vec::from(*b"SSMF");
        out.extend_from_slice(&[2, 0, 0, 0]);
        let words = |out: &mut Vec<u8>, values: &[u32]| {
            values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        };
        let floats = |out: &mut Vec<u8>, values: &[f32]| {
            values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        };
        let string = |out: &mut Vec<u8>, text: &[u8]| {
            out.extend_from_slice(&u32::try_from(text.len() + 1).unwrap().to_le_bytes());
            out.extend_from_slice(text);
            out.push(0);
        };
        words(&mut out, &[1, 3, 1, 1, frames, children, 1]);
        string(&mut out, b"Node");
        floats(&mut out, &[0.0; 3]);
        words(&mut out, &[1, 0, 1, 2]);
        string(&mut out, b"Skin");
        words(&mut out, &[0, 0, 1, 0, 0]);
        string(&mut out, b"tex.sst");
        string(&mut out, b"attack");
        for k in 0..frames {
            #[allow(clippy::cast_precision_loss, reason = "small frames")]
            let f = k as f32;
            floats(&mut out, &[f]);
            for v in 0..3u8 {
                floats(&mut out, &[10.0 * f + f32::from(v), base, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            }
            floats(&mut out, &[f, base, 0.0]);
            let mut transform = [0.0f32; 16];
            (transform[0], transform[5], transform[10], transform[15]) = (1.0, 1.0, 1.0, 1.0);
            transform[3] = f;
            floats(&mut out, &transform);
            floats(&mut out, &[-1.0, -1.0, 0.0, 1.0, 1.0, f]);
        }
        out
    }

    /// What frame `k` of `model` shows: its first vertex's x over 10 (the frame its vertices
    /// came from), its tag's x, its radius and its transformation's corner (its own).
    fn shown(model: &Model<'_>, k: u32) -> (f32, f32, f32, f32) {
        let vertex = model.vertex(k, 0).position[0] / 10.0;
        (vertex, model.tag_position(k, 0)[0], model.radius(k), model.frame_transform(k)[3])
    }

    /// The map of a six-frame animation played at half its frames (`LoadGraphicModels`:
    /// frames 1 and 3 back by one, frame 4 on to 5): those frames show the vertices and tag
    /// points of the frames they name, keep their own radius and transformation, and the child
    /// takes the same map; an empty map changes nothing.
    #[test]
    fn named_frames_show_their_sources() {
        let mut file = node(6, 1, 0.0);
        file.extend(node(6, 0, 1.0));
        let unchanged = file.clone();
        assert_eq!(skip_frames(&mut file, &[]), Ok(0));
        assert_eq!(file, unchanged, "no map, no change");
        let map = [
            Skip { frame: 1, offset: -1 },
            Skip { frame: 3, offset: -1 },
            Skip { frame: 4, offset: 1 },
        ];
        assert_eq!(skip_frames(&mut file, &map), Ok(6), "three frames in each of two nodes");
        let (root, _) = Model::parse(&file).unwrap();
        let child = root.child(0);
        for model in [root, child] {
            assert_eq!(shown(&model, 0), (0.0, 0.0, 0.0, 0.0));
            assert_eq!(shown(&model, 1), (0.0, 0.0, 1.0, 1.0), "frame 0's vertices, its own box");
            assert_eq!(shown(&model, 3), (2.0, 2.0, 3.0, 3.0));
            assert_eq!(shown(&model, 4), (5.0, 5.0, 4.0, 4.0), "on to the end");
            assert_eq!(shown(&model, 5), (5.0, 5.0, 5.0, 5.0));
        }
        assert_eq!(child.vertex(1, 0).position[1], 1.0, "the child's own vertices");
    }

    /// When the map names the last frame, every named frame was read into the buffer the last
    /// one points to, so that buffer, and every frame showing it, ends with the last frame's
    /// data; a frame naming a later named frame, or past the end, is left as it is.
    #[test]
    fn the_last_frame_named_overwrites_its_buffer() {
        let mut file = node(5, 0, 0.0);
        let map = [
            Skip { frame: 1, offset: -1 },
            Skip { frame: 2, offset: 2 },
            Skip { frame: 3, offset: 9 },
            Skip { frame: 4, offset: -4 },
        ];
        assert_eq!(skip_frames(&mut file, &map), Ok(2));
        let (model, _) = Model::parse(&file).unwrap();
        assert_eq!(shown(&model, 0).0, 4.0, "frame 0's buffer ends with frame 4's");
        assert_eq!(shown(&model, 1).0, 4.0, "and so does every frame showing it");
        assert_eq!(shown(&model, 2).0, 2.0, "a later named frame: no buffer, left");
        assert_eq!(shown(&model, 3).0, 3.0, "past the end: left");
        assert_eq!(shown(&model, 4), (4.0, 4.0, 4.0, 4.0));
    }
}

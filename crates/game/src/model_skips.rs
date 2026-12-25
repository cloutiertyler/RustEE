//! The animations a graphic plays at half their frames ("skip alternate frames", `dbgraphics`
//! `animation_N_skip_alternate_frames`, graphic `+0x4cf + N`), and the frame maps its models
//! load with (`LoadGraphicModels_004d29bc`, read 2026-12-14 **[sure]**).
//!
//! Before loading a graphic's models, the loader walks its 14 animations in order. One whose
//! skip flag is set and whose frame count (`+0x468 + 4N`, end minus start plus one, unsigned)
//! is above 4 adds its odd frames, counted from its start, to the map of its model: the
//! base model's (map 14) when the animation names no model of its own, else the map of the
//! first animation naming the same file. Each odd frame takes the frame before it
//! (`(f, -1)`); when the count is even, its end falls on an odd frame, which the loader keeps,
//! and the frame before the end takes the end instead (`(end - 1, +1)`). A `std::map`
//! insert keeps the first entry for a frame.
//!
//! The base model loads with map 14; each animation's own model with its map when the
//! animation itself qualifies, and an empty map otherwise. The engine keeps one model per file
//! (`GEModelManager::LoadModel` returns the loaded one), so a file loads with the map of its
//! first load and later maps are ignored: the edge loads files in the same order
//! (`model::skip_frames` applies a map). What a skipped frame shows reaches the simulation:
//! the weapon mounts a projectile leaves from and the vertices its hit test reads are taken
//! at the unit's frame (`crate::models`).

use crate::models::ANIMATIONS;

/// The map the base model loads with (`local_10c`, after the 14 animations' maps).
#[allow(clippy::cast_possible_truncation, reason = "14, checked below")]
pub const BASE_MAP: u8 = ANIMATIONS as u8;
/// The most entries one map holds (port bound: the install's longest animation runs to about
/// a hundred frames); frames past it are not added.
pub const SKIPS_MAX: usize = model::SKIP_FRAMES_MAX;

/// The last frame a map names: past it no model has frames.
#[allow(clippy::cast_possible_truncation, reason = "a small bound, checked below")]
const SKIPS_FRAME_LAST: u32 = SKIPS_MAX as u32;

const _: () = assert!(ANIMATIONS < u8::MAX as usize, "a map index in a byte");
const _: () = assert!(SKIPS_MAX < u32::MAX as usize, "a frame in a word");

/// One animation as the loader reads it for skipping: its frames, its flag, and the map its
/// skipped frames go to ([`BASE_MAP`], or the first animation naming the same model file).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Animation {
    pub start: u32,
    pub end: u32,
    pub skip: bool,
    pub map: u8,
}

impl Animation {
    /// Whether it plays at half its frames: its flag set and more than 4 frames, counted as
    /// the record loader stores the count (`end - start + 1`, wrapping).
    pub fn skips(&self) -> bool {
        let count = self.end.wrapping_sub(self.start).wrapping_add(1);
        let skips = self.skip && count > 4;
        assert!(!skips || self.skip, "only a flagged animation");
        assert!(usize::from(self.map) <= ANIMATIONS, "an animation's map or the base's");
        skips
    }
}

/// The animations of a `dbgraphics` record, given the map each one's skipped frames go to
/// (`maps`, from the model names the edge reads).
pub fn animations(
    row: &db::generated::dbgraphics_graphic::Row<'_>,
    maps: [u8; ANIMATIONS],
) -> [Animation; ANIMATIONS] {
    let frames = [
        (row.animation_0_start_frame(), row.animation_0_end_frame()),
        (row.animation_1_start_frame(), row.animation_1_end_frame()),
        (row.animation_2_start_frame(), row.animation_2_end_frame()),
        (row.animation_3_start_frame(), row.animation_3_end_frame()),
        (row.animation_4_start_frame(), row.animation_4_end_frame()),
        (row.animation_5_start_frame(), row.animation_5_end_frame()),
        (row.animation_6_start_frame(), row.animation_6_end_frame()),
        (row.animation_7_start_frame(), row.animation_7_end_frame()),
        (row.animation_8_start_frame(), row.animation_8_end_frame()),
        (row.animation_9_start_frame(), row.animation_9_end_frame()),
        (row.animation_10_start_frame(), row.animation_10_end_frame()),
        (row.animation_11_start_frame(), row.animation_11_end_frame()),
        (row.animation_12_start_frame(), row.animation_12_end_frame()),
        (row.animation_13_start_frame(), row.animation_13_end_frame()),
    ];
    let flags = [
        row.animation_0_skip_alternate_frames(),
        row.animation_1_skip_alternate_frames(),
        row.animation_2_skip_alternate_frames(),
        row.animation_3_skip_alternate_frames(),
        row.animation_4_skip_alternate_frames(),
        row.animation_5_skip_alternate_frames(),
        row.animation_6_skip_alternate_frames(),
        row.animation_7_skip_alternate_frames(),
        row.animation_8_skip_alternate_frames(),
        row.animation_9_skip_alternate_frames(),
        row.animation_10_skip_alternate_frames(),
        row.animation_11_skip_alternate_frames(),
        row.animation_12_skip_alternate_frames(),
        row.animation_13_skip_alternate_frames(),
    ];
    // The record's words as the loader copies them, unsigned.
    let word = |v: i32| u32::from_ne_bytes(v.to_ne_bytes());
    let made: [Animation; ANIMATIONS] = core::array::from_fn(|n| Animation {
        start: word(frames[n].0),
        end: word(frames[n].1),
        skip: flags[n],
        map: maps[n],
    });
    assert!(made.iter().all(|a| usize::from(a.map) <= ANIMATIONS), "maps of the graphic");
    assert_eq!(made[0].skip, flags[0], "in slot order");
    made
}

/// Map `map`'s entries, sorted by frame, into `out`; returns how many. Frames past
/// [`SKIPS_MAX`], which no model reaches, are left out.
pub fn skip_list(animations: &[Animation; ANIMATIONS], map: u8, out: &mut [model::Skip]) -> usize {
    assert!(usize::from(map) <= ANIMATIONS, "an animation's map or the base's");
    let mut count = 0usize;
    for animation in animations.iter().filter(|a| a.map == map && a.skips()) {
        let even = animation.end.wrapping_sub(animation.start).wrapping_add(1) % 2 == 0;
        let last = animation.end.min(SKIPS_FRAME_LAST);
        // Bounded by SKIPS_MAX frames above the start.
        for (frame, _) in (animation.start..).zip(0..=SKIPS_MAX) {
            if frame > last {
                break;
            }
            if frame.wrapping_sub(animation.start) % 2 == 1 {
                let entry = if even && frame == animation.end {
                    model::Skip { frame: frame - 1, offset: 1 }
                } else {
                    model::Skip { frame, offset: -1 }
                };
                count = insert(out, count, entry);
            }
        }
    }
    assert!(count <= out.len(), "inside the buffer");
    assert!(out[..count].windows(2).all(|w| w[0].frame < w[1].frame), "sorted, once each");
    count
}

/// `std::map::insert`: adds `entry` in frame order unless its frame is there already (the
/// first entry stays); a full buffer takes no more.
fn insert(out: &mut [model::Skip], count: usize, entry: model::Skip) -> usize {
    let at = match out[..count].binary_search_by_key(&entry.frame, |s| s.frame) {
        Ok(_) => return count,
        Err(at) => at,
    };
    if count == out.len() {
        return count;
    }
    out.copy_within(at..count, at + 1);
    out[at] = entry;
    assert!(at <= count, "inside the entries");
    assert_eq!(out[at], entry, "placed");
    count + 1
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Animation, BASE_MAP, skip_list};
    use crate::models::ANIMATIONS;
    use model::Skip;

    fn list(animations: &[Animation; ANIMATIONS], map: u8) -> std::vec::Vec<(u32, i32)> {
        let mut out = [Skip::default(); 64];
        let count = skip_list(animations, map, &mut out);
        out[..count].iter().map(|s| (s.frame, s.offset)).collect()
    }

    /// `LoadGraphicModels_004d29bc`'s first loop: an odd count takes every odd frame back by
    /// one; an even count keeps its end and moves the frame before it on; four frames or an
    /// unset flag skip nothing; the first entry for a frame stays; and each animation's frames
    /// go to its own map.
    #[test]
    fn odd_frames_take_their_neighbours() {
        let mut animations = [Animation { map: BASE_MAP, ..Animation::default() }; ANIMATIONS];
        animations[0] = Animation { start: 2, end: 8, skip: true, map: BASE_MAP };
        assert_eq!(list(&animations, BASE_MAP), [(3, -1), (5, -1), (7, -1)], "seven frames");
        animations[4] = Animation { start: 9, end: 14, skip: true, map: BASE_MAP };
        let both = list(&animations, BASE_MAP);
        assert_eq!(&both[3..], [(10, -1), (12, -1), (13, 1)], "six frames: the end kept");
        animations[5] = Animation { start: 12, end: 16, skip: true, map: BASE_MAP };
        let overlapping = list(&animations, BASE_MAP);
        assert!(overlapping.contains(&(12, -1)) && overlapping.contains(&(13, 1)), "first stays");
        assert!(overlapping.contains(&(15, -1)), "and the later one adds its own");
        let short = Animation { start: 0, end: 3, skip: true, map: 2 };
        let unset = Animation { start: 0, end: 30, skip: false, map: 2 };
        assert!(!short.skips() && !unset.skips());
        animations[2] = short;
        animations[3] = unset;
        assert!(list(&animations, 2).is_empty(), "four frames or no flag");
        animations[6] = Animation { start: 0, end: 4, skip: true, map: 6 };
        assert_eq!(list(&animations, 6), [(1, -1), (3, -1)], "its own model's map");
        assert!(!list(&animations, BASE_MAP).contains(&(1, -1)), "not the base's");
    }
}

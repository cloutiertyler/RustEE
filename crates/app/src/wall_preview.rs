//! The wall the person is drawing, previewed as the pointer moves (`EEUIBuildWall::Update`
//! 0063fe56) **[sure unless marked, read from 0063fe56 and 00629d75]**.
//!
//! The builder keeps a state (`+4`: 0 before the first click, 1 after), the start (`+8`, `+0xc`)
//! and the end (`+0x10`, `+0x14`) as the centres of their tiles (the tile `+ 0.5`,
//! `DAT_00824ad0`). Each update, unless the left button went down this frame (the first click
//! takes the start, the second the end) or the right one did (the builder ends:
//! `ClearPlacementGhost_0052e1ad`, then its `vtable+4`), it skips everything while the tile under
//! the pointer is the start's or the end's tile (each `floor`ed), so the ghosts stay as they were.
//! Otherwise, before the first click the list is the pointer's tile alone; after it the end
//! moves to the pointer's centre and the list is the line from the start to it, walked in steps
//! of one (`GE2DPoint::InterpolateTo` 10025325, the end added last), each point truncated to its
//! tile (`_ftol`). `EEPreviewWall` (00629d75) then drops repeated tiles
//! (`EEDropRepeatedTiles` 00637a43), then the up-right corners (`EEDropDiagonalCorners`
//! 0062f9e9), shapes the line (`FUN_00636cdc`) and stands a ghost on each tile
//! (`CreateWallPlacementGhosts_005f4a1c`) with the builder's class and owner (`+0x18`, `+0x1c`).
//!
//! The port's ghosts take each tile's shape and turn as `EEShapeWall` does
//! (`game::World::wall_ghost_pieces`: `FUN_00636cdc`'s shapes through `WallPieceAndYaw_0063842b`),
//! drawn on the graphic's first frame **[likely: `SetWallPiece` 005f4db7 posed as a made piece]**.
//! Before the first click the original compares the pointer with the start and end the builder was made
//! with; the port compares only once there is a start **[port]**.

/// The most tiles a preview holds: a line across the largest map and its end.
pub const TILES_MAX: usize = 2 * 1024 + 2;

/// A wall placement: its start once the first click took it, and the preview's state.
#[derive(Clone, Debug, Default)]
pub struct Builder {
    /// The tile the first click took (state 1); `None` before it.
    pub start: Option<(u16, u16)>,
    /// The start the preview last followed, to see a new one.
    started: Option<(u16, u16)>,
    /// The end's tile (`+0x10`, `+0x14`), from the first click on.
    end: Option<(u16, u16)>,
    /// The tiles the ghosts stand on.
    tiles: Vec<(i32, i32)>,
}

impl Builder {
    /// One update of the preview with the pointer on tile `pointer` (none off the map): the
    /// tiles the ghosts stand on, kept while the pointer is on the start's or the end's tile.
    pub fn follow(&mut self, pointer: Option<(u16, u16)>) -> &[(i32, i32)] {
        if self.start != self.started {
            // The first click: the start and the end are both its tile, and the frame's
            // update stops there (`goto LAB_006401a5`).
            (self.started, self.end) = (self.start, self.start);
        }
        let Some(pointer) = pointer else { return &self.tiles };
        let on_ends =
            self.start.is_some() && (self.start == Some(pointer) || self.end == Some(pointer));
        if !on_ends {
            self.tiles = tiles(self.start, pointer);
            if self.start.is_some() {
                self.end = Some(pointer);
            }
        }
        assert!(self.start.is_none() || self.end.is_some(), "a start has an end");
        assert!(self.tiles.len() <= TILES_MAX, "a line on a map");
        &self.tiles
    }
}

/// The tiles the preview stands ghosts on, with the pointer on `pointer` and the wall started
/// at `start` (none before the first click).
pub fn tiles(start: Option<(u16, u16)>, pointer: (u16, u16)) -> Vec<(i32, i32)> {
    let centre = |t: (u16, u16)| (f32::from(t.0) + 0.5, f32::from(t.1) + 0.5);
    let mut list: Vec<(i32, i32)> = match start {
        None => vec![(i32::from(pointer.0), i32::from(pointer.1))],
        Some(start) => {
            #[allow(clippy::cast_possible_truncation, reason = "_ftol of a point on the map")]
            let tile = |p: &(f32, f32)| (p.0 as i32, p.1 as i32);
            interpolate(centre(start), centre(pointer)).iter().map(tile).collect()
        }
    };
    drop_repeated_tiles(&mut list);
    drop_diagonal_corners(&mut list);
    assert!(!list.is_empty(), "the pointer's tile at least");
    assert!(list.len() <= TILES_MAX, "a line on a map");
    list
}

/// `GE2DPoint::InterpolateTo(end, 1.0)` from `start`: with the two apart, the points at steps of
/// one along the way while short of the end (the step found along x, or along y when the line is
/// upright), then the end.
fn interpolate(start: (f32, f32), end: (f32, f32)) -> Vec<(f32, f32)> {
    let mut points = Vec::new();
    if start != end {
        let (dx, dy) = (end.0 - start.0, end.1 - start.1);
        let length = (dx * dx + dy * dy).sqrt();
        let (ux, uy) = (dx / length, dy / length);
        let limit = if ux == 0.0 { (end.1 - start.1) / uy } else { (end.0 - start.0) / ux };
        let mut at = 0.0f32;
        while at < limit && points.len() < TILES_MAX - 1 {
            points.push((start.0 + at * ux, start.1 + at * uy));
            at += 1.0;
        }
    }
    points.push(end);
    assert!(points.last() == Some(&end), "the end last");
    assert!(points.len() <= TILES_MAX, "bounded");
    points
}

/// `EEDropRepeatedTiles` (00637a43): a tile the same as the one before it is dropped.
fn drop_repeated_tiles(list: &mut Vec<(i32, i32)>) {
    let before = list.len();
    list.dedup();
    assert!(list.windows(2).all(|w| w[0] != w[1]), "no repeats");
    assert!(list.len() <= before, "only drops");
}

/// `EEDropDiagonalCorners` (0062f9e9): from the end back, a tile whose neighbours in the list lie
/// one up in both x and y from the one before it to the one after it is dropped, and the walk
/// goes on from the tile after it (as `game::wall_lines` reads it).
fn drop_diagonal_corners(list: &mut Vec<(i32, i32)>) {
    let count = list.len();
    if count < 3 {
        return;
    }
    let mut far = list[count - 1];
    let mut middle = list[count - 2];
    for at in (0..count - 2).rev() {
        let near = list[at];
        if far.0 - near.0 == 1 && far.1 - near.1 == 1 {
            list.remove(at + 1);
        } else {
            far = middle;
        }
        middle = near;
    }
    assert!(list.len() >= 2, "the ends stay");
    assert!(list.len() <= count, "only drops");
}

#[cfg(test)]
mod tests {
    use super::{Builder, tiles};

    /// Before the first click the preview is the pointer's tile; along a row it is every tile
    /// from the start to the pointer; on a diagonal going up in both x and y the walk's tiles
    /// keep only the diagonal; a start on the pointer's own tile is that tile.
    #[test]
    fn the_preview_follows_the_pointer() {
        assert_eq!(tiles(None, (7, 9)), vec![(7, 9)]);
        assert_eq!(tiles(Some((2, 5)), (6, 5)), vec![(2, 5), (3, 5), (4, 5), (5, 5), (6, 5)]);
        assert_eq!(tiles(Some((6, 5)), (6, 2)), vec![(6, 5), (6, 4), (6, 3), (6, 2)]);
        assert_eq!(tiles(Some((4, 4)), (4, 4)), vec![(4, 4)]);
        let diagonal = tiles(Some((1, 1)), (4, 4));
        assert_eq!(diagonal.first(), Some(&(1, 1)), "from the start");
        assert_eq!(diagonal.last(), Some(&(4, 4)), "to the pointer");
        assert!(diagonal.windows(2).all(|w| w[0] != w[1]), "no repeats");
    }

    /// The builder's update skips while the pointer is on the start's or the end's tile: back on
    /// the start after drawing a line, the line's ghosts stay, as the original's do.
    #[test]
    fn the_preview_stays_on_the_ends() {
        let mut wall = Builder::default();
        assert_eq!(wall.follow(Some((3, 3))), [(3, 3)], "before the first click");
        wall.start = Some((3, 3));
        assert_eq!(wall.follow(Some((3, 3))), [(3, 3)], "the click's frame keeps it");
        let line = wall.follow(Some((6, 3))).to_vec();
        assert_eq!(line, [(3, 3), (4, 3), (5, 3), (6, 3)]);
        assert_eq!(wall.follow(Some((3, 3))), line.as_slice(), "back on the start: kept");
        assert_eq!(wall.follow(Some((6, 3))), line.as_slice(), "on the end: kept");
        assert_eq!(wall.follow(None), line.as_slice(), "off the map: kept");
        assert_eq!(wall.follow(Some((3, 5))), [(3, 3), (3, 4), (3, 5)], "moved on");
    }
}

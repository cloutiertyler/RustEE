//! The minimap's own geometry and its 64 × 64-cell layer, as `EEMiniMap` keeps them
//! (`notes/rendering.md` 10.10). Presentation only: it reads the simulation's state and never
//! feeds back. The transformations follow the original's x87 order all the same
//! (`rts_engine::transformation`), so a tile falls in the original's pixel and cell.
//!
//! The original lays the map's diamond across a 128 × 128 texture of ground colours, and over it
//! a 64 × 64 layer of cells that holds the fog and the unit markers. Both come from one
//! transformation built by `EEMiniMap::MiniMapSetupTransform_00514536`: the map turned a
//! quarter circle so its diamond stands square, flipped, scaled to fit the larger side and
//! centred. [`Placement`] builds the same three matrices (map to pixel, pixel to map, map to
//! cell) and the number of vertices one pixel covers.
//!
//! A cell shows its first unit marker, else its own colour entry, else its count of sight
//! (`EEMiniMap::UpdateCellPixel_005154d9`); [`Cells`] keeps the counts and the marker lists in
//! storage the caller provides, in the order the original's events push them.

use core::f32::consts::FRAC_PI_4;
use rts_engine::scalar::X87;
use rts_engine::transformation::{self, Rows};

/// Cells along each side of the layer (the arrays are 64 wide; `0x40` in the code).
pub const GRID: u32 = 64;
/// Cells in the layer.
pub const CELLS: u32 = GRID * GRID;
/// The ground texture's side in pixels (`0x82c5b4` 128, `0x82c5b8` 127).
pub const TEXTURE: u32 = 128;
/// The ground texture's last pixel, the span the map's long side is scaled to (`0x82c5b8`).
const TEXTURE_LAST: f32 = 127.0;
/// `√2` as the original's constant holds it (`DAT_0082c5bc`).
const SQUARE_ROOT_TWO: f32 = f32::from_bits(0x3fb5_04f3);
/// Free pixels under this are not split to centre the map (`DAT_00825988`, 4).
const CENTRE_FREE_MIN: f32 = 4.0;
/// How far outside a pixel a vertex may lie and still count (`GERectangle::Contains`, taken as
/// inclusive with the engine's slack, `lle` 0x10096500) **[likely]**.
const CONTAINS_SLACK: f32 = f32::from_bits(0x3727_c5ac);
/// The minimap's ambient light (`DAT_00913010`..`18`), added to every lit pixel.
pub const AMBIENT: [f32; 3] =
    [f32::from_bits(0x3dd2_6c06), f32::from_bits(0x3e07_baee), f32::from_bits(0x3e40_c0c1)];
/// The minimap's light ([`crate::MINIMAP_LIGHT`]).
pub const LIGHT: [f32; 3] = crate::MINIMAP_LIGHT;
/// An entry with no next one.
const NONE: u32 = u32::MAX;
/// The fog's colour words (`UpdateCellPixel_005154d9`): opaque black where nothing was seen,
/// black at 7 of 15 where it was seen and is not now, nothing where it is in sight.
pub const FOG_UNSEEN: u16 = 0xf000;
pub const FOG_EXPLORED: u16 = 0x7000;
pub const FOG_CLEAR: u16 = 0x0777;

const _: () = assert!(CELLS == 4096 && GRID == 64 && TEXTURE == 2 * GRID);
const _: () = assert!(TEXTURE_LAST == 127.0 && TEXTURE == 128, "the texture's last pixel");
const _: () = assert!(SQUARE_ROOT_TWO > 1.414 && SQUARE_ROOT_TWO < 1.4143);
const _: () = assert!(FOG_UNSEEN >> 12 == 15 && FOG_EXPLORED >> 12 == 7 && FOG_CLEAR >> 12 == 0);

/// `GETransformation`: three rows of a linear part and a translation, applied to column
/// vectors. Only what the minimap's setup uses: the operations compose in front of what is
/// there (`Scale` and `Rotate` are `new · old`, `lle` 10046e66 and 10046dff), each entry a sum of
/// products on the x87 stored once (`rts_engine::transformation::compose`), the turn's sine and
/// cosine the engine's (`SetOrientationYPR`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix {
    rows: Rows,
}

impl Matrix {
    pub const IDENTITY: Matrix = Matrix { rows: transformation::IDENTITY };

    /// Turned by `yaw` about the vertical, in front: `R · self` (`GETransformation::Rotate`
    /// with `SetOrientationYPR(yaw, 0, 0)` and no translation).
    pub fn rotated(self, yaw: f32) -> Matrix {
        // Only the minimap's own turns, a half of a quarter circle either way.
        assert!(yaw == FRAC_PI_4 || yaw == -FRAC_PI_4, "the minimap turns by an eighth");
        let mut turn = transformation::IDENTITY;
        transformation::set_orientation_ypr(&mut turn, yaw, 0.0, 0.0);
        let rows = transformation::compose(&turn, &self.rows);
        assert!(rows.iter().all(|v| v.is_finite()), "a turned matrix is finite");
        assert_eq!(turn[3], 0.0, "a turn moves nothing");
        Matrix { rows }
    }

    /// `S · self` with `S` the scale by `factors` and no translation (`GETransformation::Scale`
    /// with `SetScale`): row `i` times `factors[i]`, translation included.
    pub fn scaled(self, factors: [f32; 3]) -> Matrix {
        let mut scale = [0.0f32; 12];
        (scale[0], scale[5], scale[10]) = (factors[0], factors[1], factors[2]);
        let rows = transformation::compose(&scale, &self.rows);
        assert!(factors.iter().all(|f| f.is_finite()), "finite factors");
        assert!(rows.iter().all(|v| v.is_finite()), "a scaled matrix is finite");
        Matrix { rows }
    }

    /// The translation moved by `(x, y)`: one `fadd` each, stored.
    pub fn translated(self, x: f32, y: f32) -> Matrix {
        let mut rows = self.rows;
        rows[3] += x;
        rows[7] += y;
        assert!(x.is_finite() && y.is_finite(), "a finite move");
        Matrix { rows }
    }

    /// `GETransformation::Apply` of a level point (10004a85): `x' = (x·m00 + y·m01) + m03` and
    /// `y' = (y·m11 + x·m10) + m13` on the stack, each stored.
    pub fn apply(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let m = &self.rows;
        let across = (X87::load(x) * m[0] + X87::load(y) * m[1] + m[3]).store();
        let down = (X87::load(y) * m[5] + X87::load(x) * m[4] + m[7]).store();
        assert!(across.is_finite() && down.is_finite(), "a point maps to a point");
        (across, down)
    }
}

/// `x` rounded to the nearest integer, ties to even, as `fistp` does under the default mode.
fn round_even(x: f32) -> i32 {
    assert!(x.is_finite() && x.abs() < 1.0e9, "a coordinate");
    rts_engine::scalar::round_ties_even(x)
}

/// `x` rounded up the way the minimap does it: `fistp`, then one more when the result is still
/// below `x`.
fn round_up(x: f32) -> i32 {
    let rounded = round_even(x);
    #[allow(clippy::cast_precision_loss, reason = "a coordinate within a few thousand")]
    let result = if (rounded as f32) < x { rounded + 1 } else { rounded };
    assert!(result as f32 >= x, "never below the value");
    result
}

/// The minimap's three transformations for a map `width` by `height` diamond tiles
/// (`MiniMapSetupTransform_00514536`, from `+0x1816f8` and `+0x1816f4`), and the vertices one
/// ground pixel covers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Map point to ground pixel (`+0x24`), in a texture of [`TEXTURE`] pixels.
    pub pixel: Matrix,
    /// Ground pixel to map point (`+0x64`).
    pub tile: Matrix,
    /// Map point to cell (`+0xa4`): [`GRID`] cells, or the shorter side where that is less.
    pub cell: Matrix,
    /// The vertices one pixel covers across and down (`+0x12178`, `+0x1217c`).
    pub footprint: (u32, u32),
}

impl Placement {
    pub fn new(width: u32, height: u32) -> Placement {
        assert!(width > 0 && height > 0, "a map has both sides");
        assert!(width < 4096 && height < 4096, "a map within the engine's limits");
        let (cells, (pixel_scale, cell_scale)) = Placement::scales(width, height);
        let (pixel, tile) = Placement::build(width, height, (TEXTURE_LAST + 1.0, pixel_scale));
        let (cell, _) = Placement::build(width, height, (cells, cell_scale));
        let covered = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0, b.1 - a.1);
        let across = covered(tile.apply((0.0, 0.0)), tile.apply((1.0, 1.0)));
        let down = covered(tile.apply((0.0, 1.0)), tile.apply((1.0, 0.0)));
        let wide = u32::try_from(round_up(across.0.abs())).unwrap_or(0);
        let tall = u32::try_from(round_up(down.1.abs())).unwrap_or(0);
        assert!(wide < 4096 && tall < 4096, "a pixel covers a few vertices");
        Placement { pixel, tile, cell, footprint: (wide, tall) }
    }

    /// The layer's cells a side and the two scales, the ground's and the layer's: `longer ·
    /// √2` stays on the stack for the ground's `127 / it` and is stored (`local_48`) for the
    /// layer's `(cells − 1) / it`.
    #[allow(clippy::cast_precision_loss, reason = "a map side")]
    fn scales(width: u32, height: u32) -> (f32, (f32, f32)) {
        let (shorter, longer) = (width.min(height) as f32, width.max(height) as f32);
        let cells = if shorter >= GRID as f32 { GRID as f32 } else { shorter };
        let product = X87::load(longer) * SQUARE_ROOT_TWO;
        let pixel_scale = (X87::load(TEXTURE_LAST) / product).store();
        let cell_scale = ((X87::load(cells) - 1.0) / product.store()).store();
        assert!(pixel_scale > 0.0 && pixel_scale.is_finite(), "a scale into the ground");
        assert!(cells >= 1.0 && cells <= GRID as f32, "a layer of the map's cells");
        (cells, (pixel_scale, cell_scale))
    }

    /// One pair of matrices: `total` pixels to fill and `scale` the map's scale into them.
    /// The second, the inverse, is built for the ground only: the layer's (`+0xe4`) is built
    /// by the original too but nothing reads it (no `Apply` takes `this + 0xe4`, read in the
    /// machine code 2026-12-14).
    #[allow(clippy::cast_precision_loss, reason = "a map side")]
    fn build(width: u32, height: u32, (total, scale): (f32, f32)) -> (Matrix, Matrix) {
        let (a, b) = (height as f32, width as f32);
        let side = a + b;
        let turned = Matrix::IDENTITY.rotated(-FRAC_PI_4).scaled([1.0, -scale, 1.0]);
        // The map's corner (0, height) is the texture's origin.
        let corner = turned.apply((0.0, a));
        let moved = turned.translated(-corner.0, -corner.1).scaled([scale, 1.0, 1.0]);
        let far = moved.apply((side + 0.5, b + 0.5));
        // `(total − far) − 1` on the stack, compared with 4 and halved there, stored once.
        let centre = |far: f32| {
            let free = X87::load(total) - far - 1.0;
            if free < CENTRE_FREE_MIN { 0.0 } else { (free * 0.5).store() }
        };
        let (x, y) = (centre(far.0), centre(far.1));
        let forward = moved.translated(x, y);
        let back = Matrix::IDENTITY
            .translated(-x, -y)
            .scaled([1.0 / scale, 1.0, 1.0])
            .translated(corner.0, corner.1)
            .scaled([1.0, 1.0 / -scale, 1.0])
            .rotated(FRAC_PI_4);
        let probe = back.apply(forward.apply((side * 0.5, a * 0.5)));
        assert!((probe.0 - side * 0.5).abs() < 0.01 * side, "the second undoes the first");
        assert!((probe.1 - a * 0.5).abs() < 0.01 * side, "the second undoes the first");
        (forward, back)
    }

    /// The cell a map point falls in, `column · 64 + row` as the original indexes it, or `None`
    /// where the point lies off the layer. Tile `(x, y)`'s centre is `(x + 0.5, y + 0.5)`.
    pub fn cell_at(&self, (x, y): (f32, f32)) -> Option<u32> {
        let (column, row) = self.cell.apply((x, y));
        let (column, row) = (round_even(column), round_even(row));
        let found = match (u32::try_from(column), u32::try_from(row)) {
            (Ok(c), Ok(r)) if c < GRID && r < GRID => Some(c * GRID + r),
            _ => None,
        };
        assert!(found.is_none_or(|c| c < CELLS), "a cell of the layer");
        assert!(found.is_none() || (0..GRID as i32).contains(&column), "a column of the layer");
        found
    }

    /// The ground pixel a map point falls in, or `None` off the texture.
    pub fn pixel_at(&self, at: (f32, f32)) -> Option<(u32, u32)> {
        let (x, y) = self.pixel.apply(at);
        let (x, y) = (round_even(x), round_even(y));
        let found = match (u32::try_from(x), u32::try_from(y)) {
            (Ok(x), Ok(y)) if x < TEXTURE && y < TEXTURE => Some((x, y)),
            _ => None,
        };
        assert!(found.is_none_or(|(x, y)| x < TEXTURE && y < TEXTURE), "inside the texture");
        found
    }
}

/// A unit marker in a cell (`MiniMapAddUnitMarker_00513eea`): the owner's number, the colour
/// packed as 4-bit channels with alpha (`GEPackColor`), whether it is a flagged kind, and the
/// unit's tile (the entry's `+8`, `+0xc`), which the second list tests for sight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marker {
    pub player: u16,
    pub colour: u16,
    pub flagged: bool,
    pub tile: (u16, u16),
}

/// A marker in the pool, with the next one in its cell's list.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    marker: Marker,
    next: u32,
}

impl Entry {
    pub const EMPTY: Entry =
        Entry { marker: Marker { player: 0, colour: 0, flagged: false, tile: (0, 0) }, next: NONE };
}

/// The layer: each cell's sight count and marker list, in storage the caller provides. The
/// lists push at the head unless a flagged marker leads, so a cell shows its first mine or the
/// like, else the marker added last, as the original's do.
#[derive(Debug)]
pub struct Cells<'a> {
    sight: &'a mut [u16],
    heads: &'a mut [u32],
    pool: &'a mut [Entry],
    free: u32,
}

impl<'a> Cells<'a> {
    /// A layer with every count and list empty. `sight` and `heads` hold [`CELLS`] each; `pool`
    /// holds as many markers as may stand at once.
    pub fn new(sight: &'a mut [u16], heads: &'a mut [u32], pool: &'a mut [Entry]) -> Cells<'a> {
        assert!(sight.len() == CELLS as usize && heads.len() == CELLS as usize, "a whole layer");
        assert!(u32::try_from(pool.len()).is_ok_and(|n| n < NONE), "indexes fit");
        sight.fill(0);
        heads.fill(NONE);
        let count = u32::try_from(pool.len()).expect("checked");
        for (at, entry) in (1..=count).zip(pool.iter_mut()) {
            *entry = Entry { next: if at < count { at } else { NONE }, ..Entry::EMPTY };
        }
        let free = if pool.is_empty() { NONE } else { 0 };
        Cells { sight, heads, pool, free }
    }

    /// The same layer again after [`Cells::new`] filled the storage, for a caller that keeps
    /// the storage between frames; `free` is [`Cells::free_head`] as it was left.
    pub fn resume(
        sight: &'a mut [u16],
        heads: &'a mut [u32],
        pool: &'a mut [Entry],
        free: u32,
    ) -> Cells<'a> {
        assert!(sight.len() == CELLS as usize && heads.len() == CELLS as usize, "a whole layer");
        assert!(free == NONE || (free as usize) < pool.len(), "a free entry of the pool");
        Cells { sight, heads, pool, free }
    }

    /// The first free entry of the pool, to keep for [`Cells::resume`].
    pub fn free_head(&self) -> u32 {
        assert!(self.free == NONE || (self.free as usize) < self.pool.len(), "in the pool");
        self.free
    }

    /// `EEMiniMap::SeeWorldPoint_0051426e`: a count of 0 becomes 2, else it goes up by one.
    pub fn see(&mut self, cell: u32) {
        assert!(cell < CELLS, "a cell");
        let count = &mut self.sight[cell as usize];
        *count = if *count == 0 { 2 } else { count.saturating_add(1) };
        assert!(*count >= 2, "a cell once seen counts at least 2");
    }

    /// `EEMiniMap::UnseeWorldPoint_005141e9`: the count goes down by one (never below 0).
    pub fn unsee(&mut self, cell: u32) {
        assert!(cell < CELLS, "a cell");
        let count = &mut self.sight[cell as usize];
        assert!(*count > 0, "only a cell that was seen is unseen");
        *count = count.saturating_sub(1);
    }

    /// Sets a cell's count outright, for a caller that knows how many points of it are in
    /// sight: `1 + n` for `n` seen, 1 when it was seen and is not now, 0 when never. This is
    /// what [`Cells::see`] and [`Cells::unsee`] leave after the same events.
    pub fn set_sight(&mut self, cell: u32, count: u16) {
        assert!(cell < CELLS, "a cell");
        assert!(count != 1 || self.sight[cell as usize] != 0 || cell < CELLS, "a count");
        self.sight[cell as usize] = count;
        assert!(self.sight(cell) == count, "set as asked");
    }

    pub fn sight(&self, cell: u32) -> u16 {
        assert!(cell < CELLS, "a cell");
        self.sight[cell as usize]
    }

    /// Puts `marker` in `cell`'s list as a unit entering the cell does
    /// (`MiniMapMoveUnitMarker_00515d68`): behind the first marker when that one is flagged
    /// (`MarkerListInsertAfter24_005161b0`), so a mine's colour stays on show, else in front
    /// (`MarkerListPushFront24_00516209`). `false` when the pool is full and the marker is
    /// dropped.
    pub fn add(&mut self, cell: u32, marker: Marker) -> bool {
        assert!(cell < CELLS, "a cell");
        if self.free == NONE {
            return false;
        }
        let at = self.free;
        self.free = self.pool[at as usize].next;
        let head = self.heads[cell as usize];
        if head != NONE && self.pool[head as usize].marker.flagged {
            self.pool[at as usize] = Entry { marker, next: self.pool[head as usize].next };
            self.pool[head as usize].next = at;
        } else {
            self.pool[at as usize] = Entry { marker, next: head };
            self.heads[cell as usize] = at;
        }
        assert!(self.head(cell).is_some(), "a marker leads");
        assert!(at != self.free, "taken from the free entries");
        true
    }

    /// The first marker of `cell` equal to `marker` in player, colour and tile
    /// (`MarkerEquals_00516a47`; its flag is not asked), with the entry before it.
    fn find(&self, cell: u32, marker: &Marker) -> Option<(u32, u32)> {
        assert!(cell < CELLS, "a cell");
        let (mut before, mut at) = (NONE, self.heads[cell as usize]);
        let mut walked = 0u32;
        while at != NONE && walked as usize <= self.pool.len() {
            let entry = &self.pool[at as usize];
            let (kept, same) = (&entry.marker, (marker.player, marker.colour, marker.tile));
            if (kept.player, kept.colour, kept.tile) == same {
                return Some((before, at));
            }
            (before, at) = (at, entry.next);
            walked += 1;
        }
        assert!(at == NONE, "walked the whole list");
        None
    }

    /// Takes the first marker equal to `marker` in player, colour and tile out of `cell`'s list
    /// (`MarkerListRemove24_00516243`). `false` when there is none.
    pub fn remove(&mut self, cell: u32, marker: &Marker) -> bool {
        let Some((before, at)) = self.find(cell, marker) else { return false };
        let next = self.pool[at as usize].next;
        if before == NONE {
            self.heads[cell as usize] = next;
        } else {
            self.pool[before as usize].next = next;
        }
        self.pool[at as usize].next = self.free;
        self.free = at;
        assert!(self.heads[cell as usize] != at, "out of the list");
        assert!(before != at, "the entry before is another");
        true
    }

    /// Gives the marker of `cell` equal to `marker` its unit's new tile and colour (`next`'s),
    /// in its place in the list: a step whose old tile and new lie in one cell
    /// (`MiniMapMoveUnitMarker_00515d68`), or a player's new colour (`EEMiniMap::Recolor`
    /// 00515404, which rewrites each marker's colour where it stands). `false` when there is none.
    pub fn rewrite(&mut self, cell: u32, marker: &Marker, next: &Marker) -> bool {
        assert!(marker.player == next.player, "the same unit's");
        assert!(marker.flagged == next.flagged, "the same class's");
        let Some((_, at)) = self.find(cell, marker) else { return false };
        self.pool[at as usize].marker = *next;
        true
    }

    /// The marker a cell shows: the head of its list.
    pub fn head(&self, cell: u32) -> Option<Marker> {
        assert!(cell < CELLS, "a cell");
        let at = self.heads[cell as usize];
        (at != NONE).then(|| self.pool[at as usize].marker)
    }

    /// The cell's colour word as `UpdateCellPixel_005154d9` picks it with this layer as its
    /// second list (`+0x815c`, every unit, the latest to reach the cell first): the first
    /// marker whose own tile the person sees (`seen`, `TileIsVisibleToPlayer_0044e46e`, or
    /// everything under the reveal flag); else the first list's head (`+0x15c`, the person's
    /// remembered units, `remembered`); else the fog by the cell's count.
    pub fn value_seen(
        &self,
        cell: u32,
        seen: &dyn Fn((u16, u16)) -> bool,
        remembered: Option<u16>,
    ) -> u16 {
        assert!(cell < CELLS, "a cell");
        let mut at = self.heads[cell as usize];
        let mut walked = 0usize;
        while at != NONE && walked <= self.pool.len() {
            let entry = self.pool[at as usize];
            if seen(entry.marker.tile) {
                return entry.marker.colour;
            }
            at = entry.next;
            walked += 1;
        }
        assert!(walked <= self.pool.len(), "a list without a loop");
        match (remembered, self.sight(cell)) {
            (Some(colour), _) => colour,
            (None, 0) => FOG_UNSEEN,
            (None, 1) => FOG_EXPLORED,
            (None, _) => FOG_CLEAR,
        }
    }

    /// The cell's colour word (`UpdateCellPixel_005154d9`, the list of seen units only): its
    /// first marker's colour, else the fog by its count: 0 opaque black, 1 black at 7 of 15,
    /// more nothing.
    pub fn value(&self, cell: u32) -> u16 {
        let word = match (self.head(cell), self.sight(cell)) {
            (Some(marker), _) => marker.colour,
            (None, 0) => FOG_UNSEEN,
            (None, 1) => FOG_EXPLORED,
            (None, _) => FOG_CLEAR,
        };
        assert!(word != 0 || self.head(cell).is_some(), "fog always has a word");
        word
    }
}

/// A colour (channels 0 to 1) as 4-bit channels with full alpha (`GEPackColor` format 2)
/// **[likely]**.
pub fn pack(colour: [f32; 3]) -> u16 {
    let channel = |c: f32| {
        let c = if c.is_finite() { c.clamp(0.0, 1.0) } else { 1.0 };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 15")]
        let v = (c * 15.0 + 0.5) as u16;
        v.min(15)
    };
    let word = 0xf000 | channel(colour[0]) << 8 | channel(colour[1]) << 4 | channel(colour[2]);
    assert!(word >> 12 == 15, "opaque");
    word
}

/// `ground` under a cell's colour word `word`: the word's channels at its alpha of 15.
pub fn over(ground: [u8; 3], word: u16) -> [u8; 3] {
    let alpha = u32::from(word >> 12);
    assert!(alpha <= 15, "four bits");
    let mix = |g: u8, shift: u32| {
        let source = u32::from((word >> shift) & 15) * 17;
        u8::try_from((source * alpha + u32::from(g) * (15 - alpha)) / 15).unwrap_or(255)
    };
    let mixed = [mix(ground[0], 8), mix(ground[1], 4), mix(ground[2], 0)];
    assert!(alpha > 0 || mixed == ground, "no alpha leaves the ground");
    mixed
}

/// What a vertex adds to a pixel: its colour (terrain times tint, channels 0 to 1) and the
/// product of its normal with [`LIGHT`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub colour: [f32; 3],
    pub facing: f32,
}

fn lit(sample: Sample) -> [f32; 3] {
    if sample.facing > 0.0 { sample.colour.map(|c| c * sample.facing) } else { [0.0; 3] }
}

fn finish(sum: [f32; 3], scale: f32) -> [f32; 3] {
    let out = [0, 1, 2].map(|k| (sum[k] * scale + AMBIENT[k]).clamp(0.0, 1.0));
    assert!(out.iter().all(|c| (0.0..=1.0).contains(c)), "a colour");
    out
}

/// The colour of ground pixel `(x, y)` (`MiniMapTerrainColorAt_00514c21`): the lit colours of
/// the vertices inside the pixel's square, averaged, plus the ambient. `vertex(x, y)` gives a
/// mesh vertex's sample or `None` where the mesh has none. A pixel covering no vertex takes the
/// vertex nearest its centre, black where that is missing or faces away from the light.
pub fn ground_pixel(
    placement: &Placement,
    vertex: &dyn Fn(i32, i32) -> Option<Sample>,
    (x, y): (u32, u32),
) -> [f32; 3] {
    assert!(x < TEXTURE && y < TEXTURE, "a pixel of the texture");
    #[allow(clippy::cast_precision_loss, reason = "a pixel")]
    let (px, py) = (x as f32, y as f32);
    let first = (
        round_up(placement.tile.apply((px - 0.5, py - 0.5)).0),
        round_up(placement.tile.apply((px - 0.5, py + 0.5)).1),
    );
    let (wide, tall) = placement.footprint;
    let (last_x, last_y) = (first.0 + wide as i32, first.1 + tall as i32);
    let mut sum = [0.0f32; 3];
    let mut counted = 0.0f32;
    for row in first.1..last_y {
        for column in first.0..last_x {
            let Some(sample) = vertex(column, row) else { continue };
            #[allow(clippy::cast_precision_loss, reason = "a vertex of the mesh")]
            let at = placement.pixel.apply((column as f32, row as f32));
            let inside = (at.0 - px).abs() <= 0.5 + CONTAINS_SLACK
                && (at.1 - py).abs() <= 0.5 + CONTAINS_SLACK;
            if !inside {
                continue;
            }
            let add = lit(sample);
            sum = [sum[0] + add[0], sum[1] + add[1], sum[2] + add[2]];
            counted += 1.0;
        }
    }
    if counted != 0.0 {
        return finish(sum, 1.0 / counted);
    }
    let centre = placement.tile.apply((px, py));
    let nearest = vertex(round_even(centre.0), round_even(centre.1));
    match nearest {
        Some(sample) if sample.facing > 0.0 => finish(lit(sample), 1.0),
        _ => [0.0; 3],
    }
}

/// The tile whose terrain colours vertex `(x, y)` (`MiniMapTerrainColorAt_00514c21`): the first
/// on the map of the tiles at `(x, y)`, `(x - 1, y)`, `(x, y - 1)` and `(x - 1, y - 1)`.
fn vertex_terrain(map: &rts_engine::map::Map<'_>, x: u32, y: u32) -> Option<u8> {
    let tile = |dx: u32, dy: u32| {
        let (tx, ty) = (x.checked_sub(dx)?, y.checked_sub(dy)?);
        map.tile(tx, ty).map(|t| t.terrain)
    };
    let found = tile(0, 0).or_else(|| tile(1, 0)).or_else(|| tile(0, 1)).or_else(|| tile(1, 1));
    assert!(x <= map.side() && y <= map.side(), "a vertex of the grid");
    found
}

/// The ground texture of a map (`MiniMapTerrainColorAt_00514c21` for every pixel): [`TEXTURE`]
/// squared bytes in `image`, row by row, and the [`Placement`] it was laid out by. `samples`
/// holds one entry per vertex of the grid, `(side + 1)²`, as scratch. Terrain colours and tints
/// come from `palette`, as `crate::minimap_terrain` takes them.
pub fn ground_image(
    map: &rts_engine::map::Map<'_>,
    palette: crate::Palette<'_>,
    samples: &mut [Option<Sample>],
    image: &mut [[u8; 3]],
) -> Placement {
    let side = map.side();
    let row = side + 1;
    assert!(samples.len() == (row * row) as usize, "a sample for each vertex");
    assert!(image.len() == (TEXTURE * TEXTURE) as usize, "a whole texture");
    let tinted = palette.tints.len() == (row * row) as usize;
    samples.fill(None);
    rts_engine::cliffs::vertex_normals(map, &mut |x, y, normal| {
        let Some(terrain) = vertex_terrain(map, x, y) else { return };
        let base = palette.terrain.get(usize::from(terrain)).copied().unwrap_or([128, 128, 128]);
        let tint = if tinted { palette.tints[(y * row + x) as usize] } else { [255; 3] };
        let colour = [0, 1, 2].map(|k| f32::from(base[k]) / 255.0 * (f32::from(tint[k]) / 255.0));
        let facing = LIGHT[0] * normal[0] + LIGHT[1] * normal[1] + LIGHT[2] * normal[2];
        samples[(y * row + x) as usize] = Some(Sample { colour, facing });
    });
    let (width, height) = map.dimensions();
    let placement = Placement::new(width, height);
    let vertex = |x: i32, y: i32| {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        if x > side || y > side {
            return None;
        }
        samples[(y * row + x) as usize]
    };
    for y in 0..TEXTURE {
        for x in 0..TEXTURE {
            let colour = ground_pixel(&placement, &vertex, (x, y));
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
            let bytes = colour.map(|c| (c * 255.0) as u8);
            image[(y * TEXTURE + x) as usize] = bytes;
        }
    }
    assert!(image.iter().any(|p| *p != [0, 0, 0]), "a map has ground");
    placement
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// The three matrices undo each other and put the map's diamond inside the texture: the
    /// corner `(0, height)` is the origin, the opposite corner the far pixel, for square maps
    /// and for ones with a longer side.
    #[test]
    fn the_diamond_fills_the_texture() {
        for (width, height) in [(128, 128), (100, 200), (60, 70), (64, 64)] {
            let placement = Placement::new(width, height);
            let (w, h) = (width as f32, height as f32);
            let origin = placement.pixel.apply((0.0, h));
            let far = placement.pixel.apply((w + h, w));
            assert!(origin.1.abs() < 0.01, "the top is row 0 for {width} by {height}");
            assert!(far.0 <= 127.5 && far.1 <= 127.5, "the far corner is inside: {far:?}");
            let mid = (w * 0.5 + 3.25, h * 0.5 - 2.5);
            let there = placement.pixel.apply(mid);
            let back = placement.tile.apply(there);
            assert!((back.0 - mid.0).abs() < 1.0e-2 && (back.1 - mid.1).abs() < 1.0e-2, "undone");
        }
    }

    /// Square maps put the diamond's corners on the texture's corners and cells follow: a
    /// 128 by 128 map's corner `(0, 128)` is cell (0, 0) and the centre is the middle cell.
    #[test]
    fn cells_cover_the_diamond() {
        let placement = Placement::new(128, 128);
        assert_eq!(placement.cell_at((0.0, 128.0)), Some(0), "the top corner is the first cell");
        assert_eq!(placement.pixel_at((0.0, 128.0)), Some((0, 0)));
        let middle = placement.cell_at((128.0, 128.0)).expect("the centre is on the layer");
        let (column, row) = (middle / GRID, middle % GRID);
        assert!(column.abs_diff(32) <= 1 && row.abs_diff(32) <= 1, "mid layer: {column} {row}");
        assert_eq!(placement.cell_at((-300.0, 0.0)), None, "far off the map is no cell");
        assert_eq!(placement.footprint, (3, 3), "a pixel spans 2.004 vertices across, rounded up");
        let small = Placement::new(32, 32);
        let corner = small.cell_at((0.0, 32.0));
        assert_eq!(corner, Some(0), "a small map keeps the same origin");
        assert!(small.cell_at((64.0, 32.0)).is_some_and(|c| c / GRID < 32), "and a shorter span");
    }

    /// Larger maps put several vertices under one pixel: a 256 by 256 map covers about five.
    #[test]
    fn a_big_map_covers_more_vertices_a_pixel() {
        let placement = Placement::new(256, 256);
        let (wide, tall) = placement.footprint;
        assert!((4..=6).contains(&wide) && (4..=6).contains(&tall), "{wide} by {tall}");
    }

    /// The ground's scale divides 127 by `longer · √2` left on the x87 stack, the layer's
    /// `cells − 1` by it stored (00514604, 005148b9): a 3-tile map's ground scale is the
    /// unrounded quotient's, one `f32` step below the quotient of the rounded product.
    #[test]
    fn the_scales_divide_as_the_stack_does() {
        let (cells, (pixel, cell)) = Placement::scales(3, 3);
        assert_eq!(cells, 3.0, "a layer as small as the map");
        assert_eq!(pixel.to_bits(), 29.934_187_f32.to_bits(), "127 over the unrounded product");
        assert_ne!(pixel, 127.0 / (3.0 * SQUARE_ROOT_TWO), "not over the rounded one");
        assert_eq!(cell, 2.0 / (3.0 * SQUARE_ROOT_TWO), "the stored product");
        let (cells, _) = Placement::scales(256, 100);
        assert_eq!(cells, GRID as f32, "64 cells at most");
    }

    /// Rounding is to the nearest, ties to even, as `fistp`; the covering count rounds up.
    #[test]
    fn rounding_follows_the_x87() {
        assert_eq!(
            [round_even(0.5), round_even(1.5), round_even(2.5), round_even(-0.5)],
            [0, 2, 2, 0]
        );
        assert_eq!([round_even(2.4), round_even(2.6), round_even(-2.6)], [2, 3, -3]);
        assert_eq!([round_up(2.0), round_up(2.1), round_up(2.9), round_up(0.4)], [2, 3, 3, 1]);
    }

    /// Sight: a first sight counts 2, more go up by one, unsees go down; the fog words follow
    /// the count: 0 opaque black, 1 black at 7 of 15, 2 and more nothing.
    #[test]
    fn sight_counts_set_the_fog() {
        let (mut sight, mut heads, mut pool) =
            (std::vec![0u16; 4096], std::vec![0u32; 4096], std::vec![Entry::EMPTY; 4]);
        let mut cells = Cells::new(&mut sight, &mut heads, &mut pool);
        assert_eq!(cells.value(5), FOG_UNSEEN);
        cells.see(5);
        assert_eq!((cells.sight(5), cells.value(5)), (2, FOG_CLEAR));
        cells.see(5);
        cells.unsee(5);
        cells.unsee(5);
        assert_eq!((cells.sight(5), cells.value(5)), (1, FOG_EXPLORED), "explored, out of sight");
        cells.see(5);
        assert_eq!(cells.sight(5), 2, "seen again from 1 goes to 2");
        assert_eq!(over([200, 100, 50], FOG_UNSEEN), [0, 0, 0], "opaque black");
        assert_eq!(over([200, 100, 50], FOG_EXPLORED), [106, 53, 26], "black at 7 of 15");
        assert_eq!(over([200, 100, 50], FOG_CLEAR), [200, 100, 50], "nothing");
    }

    /// The two lists (`UpdateCellPixel_005154d9`): the cell shows its first marker whose own
    /// tile is seen, past a newer one in the fog; with none seen, the remembered unit; with
    /// none remembered, the fog.
    #[test]
    fn a_cell_shows_its_first_seen_marker_then_the_remembered() {
        let (mut sight, mut heads, mut pool) =
            (std::vec![0u16; 4096], std::vec![0u32; 4096], std::vec![Entry::EMPTY; 4]);
        let mut cells = Cells::new(&mut sight, &mut heads, &mut pool);
        let (red, blue, green) =
            (pack([1.0, 0.0, 0.0]), pack([0.0, 0.0, 1.0]), pack([0.0, 1.0, 0.0]));
        assert!(cells.add(3, Marker { player: 1, colour: red, flagged: false, tile: (4, 4) }));
        assert!(cells.add(3, Marker { player: 2, colour: blue, flagged: false, tile: (5, 4) }));
        cells.set_sight(3, 1);
        let only = |tile: (u16, u16)| tile == (4, 4);
        assert_eq!(cells.value_seen(3, &only, Some(green)), red, "the seen one, under the newer");
        let none = |_: (u16, u16)| false;
        assert_eq!(cells.value_seen(3, &none, Some(green)), green, "the remembered unit");
        assert_eq!(cells.value_seen(3, &none, None), FOG_EXPLORED, "the fog");
        let all = |_: (u16, u16)| true;
        assert_eq!(cells.value_seen(3, &all, None), blue, "the newest when all are seen");
    }

    /// Markers stack at a cell's head: the last added shows; removing it shows the one under;
    /// removing takes the first equal one; a full pool drops a marker.
    #[test]
    fn markers_stack_in_order() {
        let (mut sight, mut heads, mut pool) =
            (std::vec![0u16; 4096], std::vec![0u32; 4096], std::vec![Entry::EMPTY; 2]);
        let mut cells = Cells::new(&mut sight, &mut heads, &mut pool);
        let (red, blue) = (pack([1.0, 0.0, 0.0]), pack([0.0, 0.0, 1.0]));
        assert_eq!((red, blue), (0xff00, 0xf00f));
        let marker = |player, colour| Marker { player, colour, flagged: false, tile: (0, 0) };
        assert!(cells.add(9, Marker { player: 1, colour: red, flagged: false, tile: (0, 0) }));
        assert!(cells.add(9, Marker { player: 2, colour: blue, flagged: false, tile: (0, 0) }));
        assert!(
            !cells.add(9, Marker { player: 3, colour: red, flagged: false, tile: (0, 0) }),
            "the pool is full"
        );
        assert_eq!(cells.value(9), blue, "the last added shows");
        assert!(!cells.remove(9, &marker(1, blue)), "a marker is matched by every field");
        assert!(cells.remove(9, &marker(2, blue)));
        assert_eq!(cells.value(9), red, "the one under shows");
        assert!(cells.remove(9, &marker(1, red)));
        assert_eq!(cells.head(9), None);
        assert!(
            cells.add(9, Marker { player: 1, colour: red, flagged: false, tile: (0, 0) }),
            "a freed entry is reused"
        );
        assert_eq!(over([0, 0, 0], red), [255, 0, 0], "a marker is opaque");
    }

    /// A flagged marker (a mine) that leads its cell stays in front: what enters after it goes
    /// right behind it, the latest first, and leads again once the mine's marker is gone. One
    /// that enters a cell no flagged marker leads goes in front like any other.
    #[test]
    fn a_flagged_marker_stays_in_front() {
        let (mut sight, mut heads, mut pool) =
            (std::vec![0u16; 4096], std::vec![0u32; 4096], std::vec![Entry::EMPTY; 4]);
        let mut cells = Cells::new(&mut sight, &mut heads, &mut pool);
        let marker = |colour, flagged| Marker { player: 0, colour, flagged, tile: (6, 7) };
        let (first, gold, second, third) =
            (marker(1, false), marker(2, true), marker(3, false), marker(4, false));
        assert!(cells.add(5, first));
        assert!(cells.add(5, gold));
        assert_eq!(cells.head(5), Some(gold), "nothing flagged led");
        assert!(cells.add(5, second));
        assert!(cells.add(5, third));
        assert_eq!(cells.head(5), Some(gold), "the gold stays on show");
        assert!(cells.remove(5, &gold));
        for left in [third, second, first] {
            assert_eq!(cells.head(5), Some(left), "the latest behind it first");
            assert!(cells.remove(5, &left));
        }
        assert_eq!(cells.head(5), None);
    }

    /// Two units of one player in a cell are told apart by their tiles: the one that leaves
    /// takes its own marker, so the sight test asks the tile of the one that stays. A step
    /// inside the cell gives the marker its new tile and keeps its place in the list, as a new
    /// colour does.
    #[test]
    fn markers_are_told_apart_by_their_tiles() {
        let (mut sight, mut heads, mut pool) =
            (std::vec![0u16; 4096], std::vec![0u32; 4096], std::vec![Entry::EMPTY; 4]);
        let mut cells = Cells::new(&mut sight, &mut heads, &mut pool);
        let (red, blue) = (pack([1.0, 0.0, 0.0]), pack([0.0, 0.0, 1.0]));
        let marker = |colour, tile| Marker { player: 2, colour, flagged: false, tile };
        assert!(cells.add(8, marker(red, (1, 1))));
        assert!(cells.add(8, marker(red, (2, 1))));
        assert!(cells.remove(8, &marker(red, (1, 1))), "the older one, under the newer");
        assert_eq!(cells.head(8), Some(marker(red, (2, 1))), "the other keeps its tile");
        assert!(!cells.remove(8, &marker(red, (1, 1))), "gone");
        assert!(cells.add(8, marker(blue, (3, 1))));
        assert!(cells.rewrite(8, &marker(red, (2, 1)), &marker(red, (2, 2))));
        assert_eq!(cells.head(8), Some(marker(blue, (3, 1))), "the step changed no place");
        let seen = |tile: (u16, u16)| tile == (2, 2);
        assert_eq!(cells.value_seen(8, &seen, None), red, "seen on its new tile");
        assert!(!cells.rewrite(8, &marker(red, (2, 1)), &marker(red, (4, 4))), "nothing there now");
        assert!(cells.rewrite(8, &marker(blue, (3, 1)), &marker(red, (3, 1))), "a new colour");
        assert_eq!(cells.head(8), Some(marker(red, (3, 1))), "it leads still");
    }

    /// A pixel's colour: one lit vertex gives its colour times the facing plus the ambient; a
    /// vertex facing away adds nothing to the average but counts; with no vertex under a pixel
    /// the nearest decides and an unlit one is black.
    #[test]
    fn a_pixel_averages_its_vertices() {
        let placement = Placement::new(128, 128);
        let flat = |_: i32, _: i32| Some(Sample { colour: [0.5, 0.25, 1.0], facing: 1.0 });
        let colour = ground_pixel(&placement, &flat, (40, 40));
        for k in 0..3 {
            let want = ([0.5, 0.25, 1.0][k] + AMBIENT[k]).min(1.0);
            assert!((colour[k] - want).abs() < 1.0e-5, "channel {k}: {colour:?}");
        }
        let half = |x: i32, _: i32| {
            Some(Sample { colour: [1.0; 3], facing: if x % 2 == 0 { 1.0 } else { -1.0 } })
        };
        let big = Placement::new(256, 256);
        let mixed = ground_pixel(&big, &half, (40, 40));
        assert!(mixed[0] > AMBIENT[0] && mixed[0] < 1.0, "an average of lit and unlit: {mixed:?}");
        let away = |_: i32, _: i32| Some(Sample { colour: [1.0; 3], facing: -0.5 });
        assert_eq!(ground_pixel(&placement, &away, (40, 40)), AMBIENT, "counted but dark");
        let none = |_: i32, _: i32| None;
        assert_eq!(ground_pixel(&placement, &none, (40, 40)), [0.0; 3], "nothing under it");
    }

    /// A flat map's ground texture: the diamond's middle takes the terrain's lit colour (the
    /// same as `terrain_colour` gives one vertex), the turn stands the diamond square, so the texture is all
    /// ground.
    #[test]
    fn a_flat_map_draws_its_ground() {
        use rts_engine::map::{Map, Storage, Tile, counts};
        let (tiles, vertices, visibility) = counts(128, 1);
        let (mut tile_storage, mut heights, mut counters) = (
            std::vec![Tile::default(); tiles as usize],
            std::vec![0.0; vertices as usize],
            std::vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(64, 64, 1, 0, storage).unwrap();
        let players = [[255, 0, 0]; crate::PLAYER_COUNT_MAX];
        let palette = crate::Palette { terrain: &[[10, 200, 30]], players: &players, tints: &[] };
        let mut samples = std::vec![None; 129 * 129];
        let mut image = std::vec![[0u8; 3]; (TEXTURE * TEXTURE) as usize];
        let placement = ground_image(&map, palette, &mut samples, &mut image);
        let flat = crate::terrain_colour([10, 200, 30], [255; 3], [0.0, 0.0, 1.0]);
        let middle = image[(64 * TEXTURE + 64) as usize];
        assert!(middle.iter().zip(flat).all(|(a, b)| a.abs_diff(b) <= 1), "{middle:?} {flat:?}");
        // The turn stands the diamond square, so the texture is all ground, but for the few
        // pixels at its edge that no vertex reaches.
        let black = image.iter().filter(|p| **p == [0, 0, 0]).count();
        assert!(black < image.len() / 20, "{black} black pixels");
        assert_eq!(placement, Placement::new(64, 64), "laid out by the map's sides");
    }
}

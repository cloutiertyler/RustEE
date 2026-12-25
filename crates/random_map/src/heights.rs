//! Stage 7, heights (`EERMPIMCreateHeightMap`, `FUN_1000a301`, `HMUFractal::GenerateFractalValue`
//! 1000a121; `notes/random_maps.md` 5.7), and the heights' path into the mesh (`FUN_0066f59d`,
//! 5.8).
//!
//! Diamond-square on the wrapping working grid of side `G` (a power of two above `N`): corner
//! `[0][0]` starts at `InitialElevation`, and each level runs the diamond pass then the square
//! pass as the step halves, each new cell taking the mean of its four neighbours through the
//! value function. Heights are normalized, 0 to 1, sea level at the land threshold:
//!
//! - a flat cell takes `FlatElevation`, with no draw;
//! - water with land in its 3 × 3 takes the threshold less half a step, with no draw;
//! - land reflects a mean below the threshold above it, subtracts `(c − 2cu) · ElevationScale ·
//!   step / G` with `u` from the fractal's generator (RF), and clamps to `[threshold, 1]`;
//! - other water caps the mean a step under the threshold, or two steps under it when an R0
//!   draw falls within `CoastalToDeeperWaterPercentage`, adds the same perturbation, and clamps
//!   to `[0, cap]`.
//!
//! Because flat and coastal cells skip their draw, RF's sequence depends on the land and flat
//! maps. The arithmetic is the x87 stack's, each result stored as `f32` (read in the
//! disassembly at 1000a121..1000a2fe).

use crate::land::Owners;
use crate::random::Random;
use rts_engine::scalar::X87;

/// The largest elevation a script may name, either way.
pub const ELEVATION_ABS_MAX: f32 = 1000.0;
/// The largest `ElevationScale` a script may name, either way.
pub const SCALE_ABS_MAX: f32 = 100.0;

/// The largest working grid side.
pub const WORKING_MAX: u32 = 1024;

/// The working grid's side: the smallest of 64 to 1024 above `N` (`EERandomMap_cpp_0066e07e`).
pub fn working_side(grid: u32) -> u32 {
    let side = [64u32, 128, 256, 512, 1024].into_iter().find(|s| *s > grid).unwrap_or(WORKING_MAX);
    assert!(side.is_power_of_two());
    assert!(side > grid || side == WORKING_MAX);
    assert!(side >= 64);
    side
}

/// The normalized parameters of the value function.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Terrain {
    pub initial: f32,
    pub flat: f32,
    pub threshold: f32,
    /// One elevation step, normalized: `1 / (Max − Min)`.
    pub step: f32,
    pub chaos: f32,
    pub elevation_scale: f32,
    /// `CoastalToDeeperWaterPercentage`, 0 to 1.
    pub coastal: f32,
    /// `MinIntElevation`, unnormalized.
    pub minimum: f32,
    /// `MaxIntElevation`, unnormalized.
    pub maximum: f32,
}

impl Terrain {
    /// An elevation as the stages compare it: `(v − Min) · (1 / (Max − Min))`, the reciprocal
    /// kept on the x87 stack and the product stored (the settings reader's tail, 1000c2c6 to
    /// 1000c367). Multiplying by the stored [`Terrain::step`] lands one unit in the last place
    /// away for some elevations.
    pub fn normalize(&self, value: f32) -> f32 {
        assert!(self.step > 0.0, "Max is above Min");
        let reciprocal = X87::load(1.0) / (self.maximum - self.minimum);
        let normal = ((X87::load(value) - self.minimum) * reciprocal).store();
        assert!(normal.is_finite());
        normal
    }

    /// Sea level normalized, as the EXE's cleanup computes it (`EERandomMap_cpp_0066cca2`):
    /// `−(Min / (Max − Min))`, the quotient stored once. Taking `(0 − Min) · step` instead rounds
    /// twice and can land one unit in the last place away.
    pub fn sea(&self) -> f32 {
        assert!(self.maximum > self.minimum, "Max is above Min");
        let sea = -(X87::load(self.minimum) / (self.maximum - self.minimum)).store();
        assert!(sea.is_finite());
        sea
    }

    /// From the settings: elevations normalized as `(v − Min) / (Max − Min)`.
    pub fn new(
        settings: &crate::settings::Settings<'_, '_>,
    ) -> Result<Terrain, crate::script::Error> {
        let get = |name: &str| -> f32 {
            #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
            settings.number(name).map_or(0.0, |v| v as f32)
        };
        let (max, min) = (get("MaxIntElevation"), get("MinIntElevation"));
        if max - min < 1.0 {
            return Err(crate::script::Error::BadStatement);
        }
        // The shipped scripts keep elevations within a few tens and the scale within 1; values
        // far past that make heights the later stages cannot hold, so they are refused here.
        let bounded = [max, min, get("InitialElevation"), get("FlatElevation")]
            .iter()
            .chain(&[get("LandElevationThreshold")])
            .all(|v| v.abs() <= ELEVATION_ABS_MAX);
        if !bounded || get("ElevationScale").abs() > SCALE_ABS_MAX {
            return Err(crate::script::Error::BadStatement);
        }
        let normal = |value: f32| (value - min) / (max - min);
        let terrain = Terrain {
            initial: normal(get("InitialElevation")),
            flat: normal(get("FlatElevation")),
            threshold: normal(get("LandElevationThreshold")),
            step: 1.0 / (max - min),
            chaos: get("HeightMapChaos"),
            elevation_scale: get("ElevationScale"),
            coastal: get("CoastalToDeeperWaterPercentage"),
            minimum: min,
            maximum: max,
        };
        assert!(terrain.step > 0.0 && terrain.step.is_finite());
        assert!(
            terrain.initial.is_finite()
                && terrain.flat.is_finite()
                && terrain.threshold.is_finite()
        );
        Ok(terrain)
    }
}

/// What a working cell is to the value function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Flat,
    Coast,
    Land,
    Water,
}

#[derive(Debug)]
/// The land and flat maps on the working grid: cells beyond the map are water.
pub struct Maps<'a, 'b> {
    pub land: &'a Owners<'b>,
    pub flat: &'a [u8],
}

impl Maps<'_, '_> {
    fn owned(&self, x: i32, y: i32) -> bool {
        let owned = self.land.owner(x, y).is_some_and(|o| o != 0);
        assert!(!owned || self.land.shape.allowed(x, y));
        assert!(!owned || self.land.owner(x, y).is_some());
        owned
    }

    fn class(&self, x: i32, y: i32) -> Class {
        let grid = i32::try_from(self.land.shape.cells()).expect("small");
        let inside = (0..grid).contains(&x) && (0..grid).contains(&y);
        if inside && self.flat[usize::try_from(y * grid + x).expect("inside")] != 0 {
            return Class::Flat;
        }
        if self.owned(x, y) {
            return Class::Land;
        }
        // `FUN_100136a3`: an unowned cell is coast when one of `(x − 1..=x, y − 1..=y)` is
        // owned (its loops stop before `x + 1` and `y + 1`), the 2 × 2 block, not the 3 × 3.
        let coast = (-1..=0).any(|dy| (-1..=0).any(|dx| self.owned(x + dx, y + dy)));
        assert!(!inside || self.flat.len() == self.land.cells.len());
        assert!(!coast || !self.owned(x, y), "land is not coast");
        if coast { Class::Coast } else { Class::Water }
    }
}

/// The value function (`HMUFractal::GenerateFractalValue`): a new cell's height from the mean of
/// its neighbours at this level's `step` (in cells).
fn value(
    mean: f32,
    class: Class,
    step: u32,
    side: u32,
    terrain: &Terrain,
    fractal: &mut Random,
    floats: &mut Random,
) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "small grids")]
    let level = step as f32 / side as f32;
    // `(c − 2c·u) · ElevationScale · level` on the x87 stack, `u` from RF (1000a1e5, 1000a29c)
    // as `URandom::Generate` leaves it, the quotient unstored.
    let perturb = |fractal: &mut Random| {
        let u = X87::load_double(fractal.fraction());
        (terrain.chaos - X87::load(terrain.chaos) * 2.0 * u) * terrain.elevation_scale * level
    };
    // Both caps are stored before the tests: half a step under the sea for the coast (the
    // constant 0.5 at 10017144, `fsubr`), a step under it for open water.
    let coast = (X87::load(terrain.threshold) - X87::load(terrain.step) * 0.5).store();
    let mut cap = (X87::load(terrain.threshold) - terrain.step).store();
    let height = match class {
        Class::Flat => terrain.flat,
        Class::Coast => coast,
        Class::Land => {
            let mut base = mean;
            if base < terrain.threshold {
                base = (X87::load(terrain.threshold) - base + terrain.threshold).store();
            }
            // `mean − perturbation` (`fsubr` at 1000a201), held to `[threshold, 1]`.
            let value = base - perturb(fractal);
            let low = if value > terrain.threshold { value } else { X87::load(terrain.threshold) };
            if low >= 1.0 { 1.0 } else { low.store() }
        }
        Class::Water => {
            // An R0 draw within `CoastalToDeeperWaterPercentage` sinks the cap one step more.
            if terrain.coastal > 0.0 && floats.fraction() <= f64::from(terrain.coastal) {
                cap = (X87::load(cap) - terrain.step).store();
            }
            let value = perturb(fractal) + mean.min(cap);
            let low = if value > 0.0 { value } else { X87::load(0.0) };
            if low >= cap { cap } else { low.store() }
        }
    };
    assert!(height.is_finite());
    assert!(class != Class::Flat || height == terrain.flat);
    assert!(class != Class::Land || height >= terrain.threshold, "land stays above the sea");
    height
}

/// Diamond-square into `heights` (`side × side`, wrapping), from the land and flat maps, in the
/// order of the engine's `U2DFractal::ComputeFractal` (`lle` 1005f6da): at each level, the
/// diamond pass with `y` outermost and `x` within, then the square pass likewise, each square
/// giving its midpoint `(x, y + h)` and then `(x + h, y)`. Each mean is its four neighbours
/// summed on the stack in the engine's order, times 0.25, passed as an `f32`. The generator's
/// state is the seed itself (`local_50[0] = seed`, no constructor).
pub fn generate(
    heights: &mut [f32],
    side: u32,
    maps: &Maps<'_, '_>,
    terrain: &Terrain,
    seed: u32,
    floats: &mut Random,
) {
    assert!(side.is_power_of_two() && side <= WORKING_MAX);
    assert_eq!(heights.len(), (side * side) as usize);
    let mut fractal = Random::with_state(seed);
    assert!(maps.land.shape.grid() < side, "the map fits the working grid");
    let at = |x: u32, y: u32| ((y % side) * side + (x % side)) as usize;
    let mean = |heights: &[f32], cells: [usize; 4]| {
        let sum = cells.iter().fold(X87::load(0.0), |sum, c| sum + heights[*c]);
        (sum * 0.25).store()
    };
    heights[0] = terrain.initial;
    let mut step = side;
    for _ in 0..side.trailing_zeros() {
        let half = step / 2;
        assert!(half >= 1 && half * 2 == step);
        for y in (0..side).step_by(step as usize) {
            for x in (0..side).step_by(step as usize) {
                let corners = [at(x, y), at(x + step, y), at(x, y + step), at(x + step, y + step)];
                let m = mean(heights, corners);
                let class = maps.class(cell(x + half), cell(y + half));
                heights[at(x + half, y + half)] =
                    value(m, class, step, side, terrain, &mut fractal, floats);
            }
        }
        for y in (0..side).step_by(step as usize) {
            for x in (0..side).step_by(step as usize) {
                let (back, up) = (x + side - half, y + side - half);
                let near = [at(back, y + half), at(x, y + step), at(x + half, y + half), at(x, y)];
                let m = mean(heights, near);
                let class = maps.class(cell(x), cell(y + half));
                heights[at(x, y + half)] =
                    value(m, class, step, side, terrain, &mut fractal, floats);
                let near = [at(x + half, up), at(x + step, y), at(x, y), at(x + half, y + half)];
                let m = mean(heights, near);
                let class = maps.class(cell(x + half), cell(y));
                heights[at(x + half, y)] =
                    value(m, class, step, side, terrain, &mut fractal, floats);
            }
        }
        step = half;
    }
    assert_eq!(step, 1);
    assert!(heights.iter().all(|h| h.is_finite()), "every cell set");
}

/// A working-grid coordinate as the owner grids take it.
fn cell(value: u32) -> i32 {
    let cell = i32::try_from(value).expect("a working-grid coordinate");
    assert!(cell >= 0);
    assert!(value <= WORKING_MAX, "inside the working grid");
    cell
}

/// A normalized height as the mesh takes it (`FUN_0066f59d`): `Min + (Max − Min) · h`, clamped,
/// with values in (−0.25, 0) snapped to 0. Below 0 is under water.
pub fn elevation(height: f32, min: f32, max: f32) -> f32 {
    assert!(max > min);
    // `(float)(Max − Min) · h + (float)Min` on the x87 stack, stored once (`FUN_0066f59d`).
    let z = (X87::load(max - min) * height + min).store().clamp(min, max);
    let snapped = if z > -0.25 && z < 0.0 { 0.0 } else { z };
    assert!(snapped >= min && snapped <= max.max(0.0));
    assert!(!(snapped > -0.25 && snapped < 0.0), "near-zero depths snap to the surface");
    snapped
}

/// The map's height scale, 1/√6, by which elevations become world units (`map+0x1816d8`): the
/// `f32` just below the root (0x3ed105eb), as `game::combat` reads it; the user's saves hold
/// every vertex at this scale, not the nearest `f32` (one bit above).
pub const HEIGHT_SCALE: f32 = f32::from_bits(0x3ed1_05eb);

/// Vertex `(x, y)`'s height in world units, from the working grid (`FUN_0066f59d`).
pub fn vertex_height(heights: &[f32], side: u32, terrain: &Terrain, x: u32, y: u32) -> f32 {
    assert!(x < side && y < side, "vertices lie in the working grid");
    let maximum = terrain.maximum;
    assert!(maximum > terrain.minimum, "the range is not empty");
    let (minimum, height) = (terrain.minimum, heights[(y * side + x) as usize]);
    // `ApplyHeightsToMesh_0066f59d`: `(Max − Min)·h + Min`, clamped to the stored bounds, the
    // near-zero depths snapped, then times the map's height scale, all on the stack and stored
    // once (0066f664..0066f6bf).
    let z = X87::load(maximum - minimum) * height + minimum;
    let z = if z > maximum {
        X87::load(maximum)
    } else if z < minimum {
        X87::load(minimum)
    } else {
        z
    };
    let z = if z > -0.25 && z < 0.0 { X87::load(0.0) } else { z };
    let z = (z * HEIGHT_SCALE).store();
    assert!(z.is_finite());
    z
}

/// The EXE's cleanup after the heights (`EERandomMap_cpp_0066cca2`; `notes/random_maps.md`
/// 5.8), on the `(N + 1)²` vertices of the working grid:
///
/// - With `x` outer and `y` inner and in place, each vertex of a real tile is compared with the
///   mean of its such 8-neighbours (summed in `f32`, `x` major): it becomes the mean when `|h − mean| ·
///   (Max − Min) ≥ smoothness` (`HeightMapSmoothness`, not normalized; 0 in every shipped script,
///   so every vertex is smoothed). A vertex with no such neighbour is kept.
/// - In the same loop, a vertex not surrounded by four real tiles (the diamond's edge) is raised
///   to sea level at least.
/// - Then, for every real tile with a corner above sea level and one at or below it, each corner
///   below sea level is raised to it.
pub fn cleanup(
    heights: &mut [f32],
    side: u32,
    shape: crate::positions::Shape,
    terrain: &Terrain,
    smoothness: f32,
) {
    let grid = i32::try_from(shape.grid()).expect("small");
    let sea = terrain.sea();
    assert!(sea.is_finite() && smoothness.is_finite());
    let real =
        |x: i32, y: i32| (0..grid).contains(&x) && (0..grid).contains(&y) && shape.on_map(x, y);
    // A vertex (x, y) touches the tiles (x - 1..=x, y - 1..=y).
    let touching = |x: i32, y: i32| {
        [(x - 1, y - 1), (x, y - 1), (x - 1, y), (x, y)]
            .into_iter()
            .filter(|(a, b)| real(*a, *b))
            .count()
    };
    let at = |x: i32, y: i32| {
        usize::try_from(y).expect("inside") * side as usize + usize::try_from(x).expect("inside")
    };
    let range = terrain.maximum - terrain.minimum;
    assert!(range > 0.0, "Max is above Min");
    // `x` outer and `y` inner, as the original walks `h[x][y]`; the sweep is in place, so the
    // order decides which neighbours are already smoothed.
    for x in 0..=grid {
        for y in 0..=grid {
            let touched = touching(x, y);
            if touched == 0 {
                continue;
            }
            assert!(touched >= 1);
            let (mut sum, mut count) = (0.0f32, 0u32);
            // The neighbours in `AccumulateNeighbourHeight_0066f521`'s order, `x` major.
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if (dx, dy) != (0, 0)
                        && (0..=grid).contains(&nx)
                        && (0..=grid).contains(&ny)
                        && touching(nx, ny) > 0
                    {
                        sum += heights[at(nx, ny)];
                        count += 1;
                    }
                }
            }
            let index = at(x, y);
            if count > 0 {
                #[allow(clippy::cast_precision_loss, reason = "at most eight")]
                let mean = sum / count as f32;
                assert!(count <= 8 && mean.is_finite());
                if (heights[index] - mean).abs() * range >= smoothness {
                    heights[index] = mean;
                }
            }
            if touched < 4 {
                heights[index] = heights[index].max(sea);
                assert!(heights[index] >= sea, "the edge stands at sea level at least");
            }
            assert!(touched <= 4);
        }
    }
    clamp_coast(heights, side, shape, sea);
    assert!(side > shape.grid(), "the vertices fit the working grid");
    assert!(heights.iter().all(|h| h.is_finite()));
}

/// The DLL's height filter (`EERMPIMFilterHeightMap`, `FUN_1000a38a`; `notes/random_maps.md`
/// 5.8), run only when a script sets `FilterHeightMap` (none of the shipped ones does). No draws,
/// no mask, in place over the whole `side × side` grid. Two passes walk the diagonals: pass 1
/// from `y − x = side − 1` down to 0, pass 2 from `x − y = 0` up to `side − 1`, each cell along
/// a diagonal from its low end, together with its mirror (on the main diagonal the same cell
/// twice). A cell is limited to one elevation step above each of three neighbours its pass has
/// already visited, then snapped toward sea level when those neighbours straddle it.
pub fn filter(heights: &mut [f32], side: u32, terrain: &Terrain) {
    let n = i32::try_from(side).expect("small");
    assert_eq!(heights.len(), (side * side) as usize, "the working grid");
    // Sea level is `−(Min / (Max − Min))`, stored (1000a3c3..1000a3c9).
    let (step, sea) = (terrain.step, terrain.sea());
    for d in (0..n).rev() {
        for x in 0..n - d {
            filter_cell(heights, n, (x, x + d), false, (step, sea));
            filter_cell(heights, n, (x + d, x), true, (step, sea));
        }
    }
    for d in 0..n {
        for y in 0..n - d {
            filter_cell(heights, n, (y + d, y), false, (step, sea));
            filter_cell(heights, n, (y, y + d), true, (step, sea));
        }
    }
    assert!(heights.iter().all(|h| h.is_finite()));
    assert!(step > 0.0);
}

/// One cell of the filter: pattern A (`(x−1, y)`, `(x−1, y+1)`, `(x, y+1)`) or, for the
/// mirror, pattern B (`(x, y−1)`, `(x+1, y−1)`, `(x+1, y)`), neighbours off the grid left out.
fn filter_cell(
    heights: &mut [f32],
    n: i32,
    (x, y): (i32, i32),
    mirror: bool,
    (step, sea): (f32, f32),
) {
    let at = |x: i32, y: i32| usize::try_from(y * n + x).expect("inside");
    let pattern = if mirror { [(0, -1), (1, -1), (1, 0)] } else { [(-1, 0), (-1, 1), (0, 1)] };
    let mut h = heights[at(x, y)];
    let (mut above, mut below) = (0u32, 0u32);
    for (dx, dy) in pattern {
        let (nx, ny) = (x + dx, y + dy);
        if !(0..n).contains(&nx) || !(0..n).contains(&ny) {
            continue;
        }
        let neighbour = heights[at(nx, ny)];
        if h - neighbour > step {
            h = neighbour + step;
        }
        above += u32::from(neighbour > sea);
        below += u32::from(neighbour < sea);
    }
    if above == 0 && below > 0 {
        h = h.min(sea);
    } else if above > 0 && below == 0 {
        h = h.max(sea);
    } else if above > 0 && below > 0 {
        h = sea;
        for (dx, dy) in pattern {
            let (nx, ny) = (x + dx, y + dy);
            if (0..n).contains(&nx) && (0..n).contains(&ny) && heights[at(nx, ny)] > sea {
                heights[at(nx, ny)] = sea;
            }
        }
    }
    heights[at(x, y)] = h;
    assert!(h.is_finite());
    assert!(above + below <= 3, "three neighbours at most");
}

/// The coast clamp: every real tile with a corner above sea level and one at or below it has
/// each corner below sea level raised to it.
fn clamp_coast(heights: &mut [f32], side: u32, shape: crate::positions::Shape, sea: f32) {
    let grid = i32::try_from(shape.grid()).expect("small");
    let real = |x: i32, y: i32| shape.on_map(x, y);
    let at = |x: i32, y: i32| {
        usize::try_from(y).expect("inside") * side as usize + usize::try_from(x).expect("inside")
    };
    assert!(side > shape.grid());
    for y in 0..grid {
        for x in 0..grid {
            if !real(x, y) {
                continue;
            }
            let corners = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
            let above = corners.iter().any(|c| heights[*c] > sea);
            let at_or_below = corners.iter().any(|c| heights[*c] <= sea);
            if above && at_or_below {
                corners.iter().for_each(|c| heights[*c] = heights[*c].max(sea));
                assert!(
                    corners.iter().all(|c| heights[*c] >= sea),
                    "a coast tile has no corner under"
                );
            }
        }
    }
    assert!(sea.is_finite());
}

#[cfg(test)]
mod tests {
    /// Sea level is `−(Min / (Max − Min))` with one rounding, and the vertex conversion rounds
    /// `(Max − Min) · h + Min` once: at sea level that leaves the x87's remainder, not zero
    /// (the user's saves hold 1.7e−7 world units on such vertices, with Min −10 and Max 7).
    #[test]
    fn sea_level_rounds_as_the_exe() {
        let terrain = super::Terrain {
            initial: 0.0,
            flat: 0.0,
            threshold: 0.0,
            step: 1.0 / 17.0,
            chaos: 0.0,
            elevation_scale: 1.0,
            coastal: 1.0,
            minimum: -10.0,
            maximum: 7.0,
        };
        let sea = terrain.sea();
        assert_eq!(sea, 10.0f32 / 17.0);
        let z = super::elevation(sea, -10.0, 7.0) * super::HEIGHT_SCALE;
        assert_eq!(z, 1.703_344_6e-7, "the save's value");
    }

    /// An elevation is scaled by the unrounded reciprocal of the range: with Min −10 and Max 14,
    /// 0 is 10/24 rounded once, where the stored step gives the next `f32` up. The range's own
    /// ends are exactly 0 and 1.
    #[test]
    fn elevations_are_scaled_by_the_unrounded_reciprocal() {
        let step = 1.0f32 / 24.0;
        let terrain = super::Terrain {
            initial: 0.0,
            flat: 0.0,
            threshold: 0.0,
            step,
            chaos: 0.0,
            elevation_scale: 1.0,
            coastal: 1.0,
            minimum: -10.0,
            maximum: 14.0,
        };
        assert_eq!(terrain.normalize(0.0).to_bits(), 0x3ed5_5555);
        assert_eq!((10.0 * step).to_bits(), 0x3ed5_5556, "the stored step is one off");
        assert_eq!((terrain.normalize(-10.0), terrain.normalize(14.0)), (0.0, 1.0));
    }
}

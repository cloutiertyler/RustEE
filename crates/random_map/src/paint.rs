//! Terrain painting (`EERandomMap::PaintTiles` 0066eb76, `notes/random_maps.md` 5.10): which
//! terrain each tile of a random map shows.
//!
//! A second fractal, the working grid's size, initial value 0, roughness `TerrainChaos`, from a
//! fresh copy of the seed, gives every tile a value; rounded to a percentage, it falls in the
//! first `TerrainRegion (low, high, terrain)` of the scripts that contains it (the first region
//! when none does). The region names a terrain the scripts declared with
//! `DeclareRandomMapTerrain (id, name)` (the first declaration of an id counts), which fills
//! the id's 31 elevation bands, −10 to 20, with that terrain; each
//! `RandomMapTerrainRange (id, low, high, name)` then overwrites the bands from `low` to `high`
//! (both inside −10..20, `low ≤ high`), later ranges over earlier ones (the DLL's keywords 1003
//! and 1004). A tile takes the band of its base height (its lowest corner) divided by the map's
//! height scale, floored, plus 10, a band past 30 or below 0 reading band 30
//! (`SelectTerrainVariantForElevation_00672665`). Water tiles are painted the same way.
//!
//! Then the ambient objects (`EERandomMap::PlaceAmbientObjectsOnTile_0066ea64`): over the
//! tiles in x-major order, dry tiles first and then water tiles, each painted tile whose
//! terrain lists objects and that is not yet occupied draws `R0.Generate()`; when that is at
//! most the terrain's chance (`dbterrain` `object_chance_percent` · 0.01) and the four corners
//! `(x−1, y−1)`, `(x−1, y+2)`, `(x+2, y−1)` and `(x+2, y+2)` are on the map (`00672758`), one
//! `R1.Generate()` picks the object, `round(u · count)` with `count` taken as `count − 1`, and
//! the tile becomes occupied, so resources avoid it. The terrain data comes from the caller.

use crate::positions::Shape;
use crate::random::{Random, round_ties_even};
use crate::settings::{Entry, Generators, Resolved, Settings};

/// A tile's paint: the terrain name the scripts give it, or `None` without regions.
pub type Paint<'s> = Option<&'s [u8]>;

/// The region a value (a percentage) falls in: the first `TerrainRegion` containing it, else
/// the first.
fn region<'a, 's>(settings: &'a Settings<'s, '_>, percent: i32) -> Option<&'a Entry<'s>> {
    let number = |e: &Entry<'_>, n: usize| match e.values().get(n) {
        Some(Resolved::Number(v)) => Some(*v),
        _ => None,
    };
    assert!((0..=100).contains(&percent), "a percentage");
    let mut first = None;
    for entry in settings.all("TerrainRegion") {
        first.get_or_insert(entry);
        let bounds = number(entry, 0).zip(number(entry, 1));
        if bounds.is_some_and(|(low, high)| low <= f64::from(percent) && f64::from(percent) <= high)
        {
            return Some(entry);
        }
    }
    assert!(first.is_none() || settings.all("TerrainRegion").next().is_some());
    first
}

/// A tile's elevation band (`SelectTerrainVariantForElevation_00672665`): its level floored,
/// plus 10, as an unsigned index capped at 30, so a level below −10 also reads band 30.
pub fn band(level: f32) -> u32 {
    assert!(level.is_finite());
    let shifted = crate::catalog::floor(level.clamp(-1.0e6, 1.0e6)) + 10;
    let band = u32::try_from(shifted).map_or(30, |b| b.min(30));
    assert!(band <= 30);
    band
}

/// The terrain a declared id shows in elevation band `band`: the declared terrain, overwritten
/// by every range of the id that covers the band, in script order.
fn terrain_for<'s>(settings: &Settings<'s, '_>, id: Resolved<'s>, band: u32) -> Paint<'s> {
    let name = |e: &Entry<'s>, n: usize| match e.values().get(n) {
        Some(Resolved::Name(text)) => Some(*text),
        _ => None,
    };
    let declared =
        settings.all("DeclareRandomMapTerrain").find(|e| e.values().first() == Some(&id));
    let mut painted = declared.and_then(|e| name(e, 1));
    painted?;
    for range in settings.all("RandomMapTerrainRange").filter(|e| e.values().first() == Some(&id)) {
        let (Some(Resolved::Number(low)), Some(Resolved::Number(high))) =
            (range.values().get(1), range.values().get(2))
        else {
            continue;
        };
        #[allow(clippy::cast_possible_truncation, reason = "integer keywords, clamped")]
        let (low, high) =
            (low.clamp(-1.0e6, 1.0e6) as i64 + 10, high.clamp(-1.0e6, 1.0e6) as i64 + 10);
        let inside = (0..31).contains(&low) && (0..31).contains(&high) && low <= high;
        if inside && low <= i64::from(band) && i64::from(band) <= high {
            painted = name(range, 3);
        }
    }
    assert!(band <= 30, "bands run from 0 to 30");
    assert!(painted.is_none_or(|p| !p.is_empty()), "names are words");
    painted
}

/// Paints every tile of an `n × n` map: `fractal` (`g × g`, the working grid) is filled from
/// `seed` and `TerrainChaos`, and `elevation(x, y)` gives a tile's level: its base height over
/// the map's height scale, which [`band`] turns into its elevation band. Writes each tile's
/// terrain name into `tiles` (`n × n`, row by row) and returns how many were painted.
pub fn paint<'s>(
    settings: &Settings<'s, '_>,
    seed: u32,
    (n, g): (u32, u32),
    elevation: &dyn Fn(u32, u32) -> f32,
    (fractal, tiles): (&mut [f32], &mut [Paint<'s>]),
) -> u32 {
    assert!(n <= g && g.is_power_of_two(), "the map fits the working grid");
    assert_eq!(tiles.len(), (n * n) as usize, "a paint per tile");
    #[allow(clippy::cast_possible_truncation, reason = "a small script value")]
    let chaos = settings.number("TerrainChaos").unwrap_or(0.0) as f32;
    crate::fractal::compute(g as usize, (0.0, chaos), seed, fractal);
    let listed = settings.all("TerrainRegion").count();
    let mut painted = 0u32;
    for y in 0..n {
        for x in 0..n {
            // `value · 100` stored as `f32` before the `fistp` (0066ec3f), so the rounding is
            // of the stored product.
            let scaled = fractal[(x * g + y) as usize] * 100.0;
            let percent = round_ties_even(f64::from(scaled));
            assert!((0..=100).contains(&percent), "a percentage");
            let level = band(elevation(x, y));
            let paint = region(settings, percent)
                .and_then(|r| r.values().get(2).copied())
                .and_then(|id| terrain_for(settings, id, level));
            painted += u32::from(paint.is_some());
            tiles[(y * n + x) as usize] = paint;
        }
    }
    assert!(painted <= n * n);
    assert!(listed > 0 || painted == 0, "no regions, no paint");
    painted
}

/// The mesh terrain entries painting leaves (`PaintTiles` 0066eb76 through
/// `PaintTileTerrain_00512d13`): the painter visits the tiles `x` outer and `y` inner, every dry
/// tile and then every water tile, and painting tile `(x, y)` writes the entries `(x − 1, y − 1)`
/// to `(x, y)` that are tiles of the map. So an entry shows the last tile painted over it: the
/// last water tile among `(x..=x + 1, y..=y + 1)` in that order when there is one, else the
/// last dry one, `(x + 1, y + 1)` first. Sets each entry's `from` in `cliffs` (`N × N`) and
/// returns how many entries were written.
pub fn show(
    shape: Shape,
    paint: &[Paint<'_>],
    dry: &dyn Fn(u32, u32) -> bool,
    cliffs: &mut [crate::cliffs::Cliff],
) -> u32 {
    let n = shape.grid();
    assert_eq!(paint.len(), (n * n) as usize, "a paint per tile");
    assert_eq!(cliffs.len(), paint.len(), "an entry per tile");
    let mut written = 0u32;
    for dry_pass in [true, false] {
        for x in 0..n {
            for y in 0..n {
                let (ix, iy) = (i32::try_from(x).expect("small"), i32::try_from(y).expect("small"));
                let index = y * n + x;
                if !shape.on_map(ix, iy) || dry(x, y) != dry_pass || paint[index as usize].is_none()
                {
                    continue;
                }
                for (ex, ey) in [(ix - 1, iy - 1), (ix - 1, iy), (ix, iy - 1), (ix, iy)] {
                    if shape.on_map(ex, ey) {
                        let entry = u32::try_from(ey).expect("on the map") * n
                            + u32::try_from(ex).expect("on the map");
                        cliffs[entry as usize].from = Some(index);
                        written += 1;
                    }
                }
            }
        }
    }
    assert!(written <= 4 * n * n);
    assert!(cliffs.iter().all(|c| c.from.is_none_or(|f| f < n * n)), "entries show tiles");
    written
}

/// What a painted terrain offers as ambient objects (`dbterrain` `+0x7c` and the list at
/// `+0x70`): the chance in percent and how many objects its list holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ambient {
    pub chance_percent: i32,
    pub objects: u32,
    /// The terrain's `dbterrain` record, for [`Placed`].
    pub terrain: u8,
}

/// An ambient object placed on a tile: `pick` indexes the object list of `terrain`, the
/// `dbterrain` record the tile wore then. A resource placed later may repaint it
/// (`ResourceTerrainTexture`, as in NeoEE's `_Small Oases`), which leaves the object as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    pub x: i32,
    pub y: i32,
    pub pick: u32,
    pub terrain: u8,
}

/// The tiles ambient objects are placed on, and where they go.
#[allow(missing_debug_implementations, reason = "it holds a closure")]
pub struct Tiles<'a, 's> {
    pub shape: Shape,
    /// `N × N`, each tile's painted terrain, row by row.
    pub paint: &'a [Paint<'s>],
    /// Whether tile `(x, y)` is dry: its lowest corner at or above sea level.
    pub dry: &'a dyn Fn(u32, u32) -> bool,
    /// `(N + 1)²` occupied flags (the plug-in's grid, `S+0xd4`), row by row; placed objects
    /// occupy their tile.
    pub occupied: &'a mut [bool],
}

/// Places the ambient objects on the painted tiles, dry tiles first, drawing as the original
/// does. `ambient` gives a painted terrain's offer, `None` for a terrain the game does not know
/// (whose tile the original leaves unpainted). Returns how many were placed into `placed`; a
/// full `placed` keeps drawing but stores no more.
pub fn place_ambients(
    tiles: &mut Tiles<'_, '_>,
    ambient: &dyn Fn(&[u8]) -> Option<Ambient>,
    generators: &mut Generators,
    placed: &mut [Placed],
) -> usize {
    let n = tiles.shape.grid();
    assert_eq!(tiles.paint.len(), (n * n) as usize, "a paint per tile");
    let cells = tiles.shape.cells();
    assert!(tiles.occupied.len() >= (cells * cells) as usize, "an occupied flag per cell");
    let mut count = 0usize;
    for dry_pass in [true, false] {
        for x in 0..n {
            for y in 0..n {
                let (ix, iy) = (i32::try_from(x).expect("small"), i32::try_from(y).expect("small"));
                if !tiles.shape.on_map(ix, iy) || (tiles.dry)(x, y) != dry_pass {
                    continue;
                }
                let (index, cell) = ((y * n + x) as usize, (y * cells + x) as usize);
                let Some(offer) = tiles.paint[index].and_then(ambient) else { continue };
                if offer.objects == 0 || tiles.occupied[cell] {
                    continue;
                }
                let Some(pick) = ambient_pick(tiles.shape, (ix, iy), offer, generators) else {
                    continue;
                };
                tiles.occupied[cell] = true;
                // One a tile at most, and the caller has room for every tile.
                placed[count] = Placed { x: ix, y: iy, pick, terrain: offer.terrain };
                count += 1;
            }
        }
    }
    assert!(count <= placed.len());
    assert!(placed[..count].iter().all(|p| tiles.shape.on_map(p.x, p.y)), "objects on the map");
    count
}

/// One tile's draws (`0066ea64`): the chance from R0, then, if the box around the tile is
/// allowed (`00672758` on `S+0xf0`), the object from R1. The object's index, or `None` when none is placed.
fn ambient_pick(
    shape: Shape,
    (x, y): (i32, i32),
    offer: Ambient,
    generators: &mut Generators,
) -> Option<u32> {
    assert!(offer.objects > 0, "a list to pick from");
    assert!(shape.on_map(x, y));
    let chance = f64::from(offer.chance_percent) * f64::from(0.01f32);
    assert!(chance.is_finite());
    // `URandom::Generate` returns its quotient unstored (`lle` 10002117), and the compare takes
    // it from the stack (`fcompp` at 0066ead4).
    if generators.floats.fraction() > chance {
        return None;
    }
    let corners = [(x - 1, y - 1), (x - 1, y + 2), (x + 2, y - 1), (x + 2, y + 2)];
    assert!(corners.iter().all(|(cx, cy)| (cx - x).abs() <= 2 && (cy - y).abs() <= 2));
    if !corners.iter().all(|(cx, cy)| shape.allowed(*cx, *cy)) {
        return None;
    }
    Some(pick(&mut generators.integers, offer.objects))
}

/// `round(Generate() · count)`, the product of the unstored quotient and the count (`fimul` at
/// 0066eb11) stored as `f32`, with `count` itself taken as the last index.
fn pick(integers: &mut Random, count: u32) -> u32 {
    assert!(count > 0 && count < 1 << 16, "a short list");
    #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the original stores it")]
    let scaled = (integers.fraction() * f64::from(count)) as f32;
    #[allow(clippy::cast_precision_loss, reason = "a short list")]
    let top = count as f32;
    assert!((0.0..=top).contains(&scaled), "a draw of at most one scales to at most the count");
    let index = u32::try_from(round_ties_even(f64::from(scaled))).expect("non-negative");
    let index = if index == count { count - 1 } else { index };
    assert!(index < count);
    index
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Ambient, Placed, Tiles, place_ambients};
    use crate::positions::Shape;
    use crate::settings::Generators;
    use std::{vec, vec::Vec};

    /// Places ambient objects on a tiny map painted with one terrain, the left half dry.
    fn place(chance_percent: i32, seed: u32) -> (Vec<Placed>, Generators, Vec<bool>) {
        let shape = Shape::new(0);
        let n = shape.grid();
        let paint: Vec<Option<&[u8]>> = vec![Some(b"Grass".as_slice()); (n * n) as usize];
        let mut occupied = vec![false; (shape.cells() * shape.cells()) as usize];
        let dry = |x: u32, _: u32| x < n / 2;
        let mut tiles = Tiles { shape, paint: &paint, dry: &dry, occupied: &mut occupied };
        let offer = |name: &[u8]| {
            (name == b"Grass").then_some(Ambient { chance_percent, objects: 4, terrain: 7 })
        };
        let mut generators = Generators::new(seed);
        let mut placed = vec![Placed::default(); paint.len()];
        let count = place_ambients(&mut tiles, &offer, &mut generators, &mut placed);
        placed.truncate(count);
        (placed, generators, occupied)
    }

    /// At 100% every on-map tile whose box corners are on the map takes an object, dry tiles
    /// first in x-major order, each pick in the list and its tile occupied; R0 draws once per
    /// on-map tile and R1 once per object. At 0% nothing is placed though R0 still draws.
    #[test]
    fn ambients_follow_the_chance_and_the_order() {
        let shape = Shape::new(0);
        let n = i32::try_from(shape.grid()).unwrap();
        let (all, generators, occupied) = place(100, 9);
        let boxed = |x: i32, y: i32| {
            [(x - 1, y - 1), (x - 1, y + 2), (x + 2, y - 1), (x + 2, y + 2)]
                .iter()
                .all(|(a, b)| shape.allowed(*a, *b))
        };
        let on_map = (0..n * n).filter(|i| shape.on_map(i % n, i / n)).count();
        let eligible = (0..n * n).filter(|i| shape.on_map(i % n, i / n) && boxed(i % n, i / n));
        assert_eq!(all.len(), eligible.count());
        assert!(all.iter().all(|p| p.pick < 4));
        let cells = i32::try_from(shape.cells()).unwrap();
        assert!(all.iter().all(|p| occupied[usize::try_from(p.y * cells + p.x).unwrap()]));
        let first_wet = all.iter().position(|p| p.x >= n / 2).unwrap();
        assert!(all[first_wet..].iter().all(|p| p.x >= n / 2), "dry tiles first");
        assert!(all[..first_wet].windows(2).all(|w| (w[0].x, w[0].y) < (w[1].x, w[1].y)));
        let mut expected = Generators::new(9);
        (0..on_map).for_each(|_| _ = expected.floats.generate());
        (0..all.len()).for_each(|_| _ = expected.integers.generate());
        assert_eq!(generators, expected, "one R0 draw per tile, one R1 draw per object");
        let (none, _, _) = place(0, 9);
        assert!(none.is_empty());
        let (some, _, _) = place(10, 9);
        assert!(!some.is_empty() && some.len() * 4 < all.len(), "about one in ten");
    }
}

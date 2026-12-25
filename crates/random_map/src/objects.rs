//! Stage 19, the resource objects (`CreateRandomMapResourceObjects_0066f0d5`;
//! `notes/random_maps.md` 5.13).
//!
//! The EXE walks the DLL's object list in order and picks each object's unit: stone, gold,
//! berries, fish and iron are fixed units; a tree picks a unit of its forest with
//! `URandomIntegers::Generate(0, n − 1)`; an animal picks one of `AvailableAnimals` the same way
//! and, once created, draws its facing from R0 (`NextInSeries/2³¹ · 2π − π`; other objects face
//! π). Every pick is drawn before the tile is tested. An object is created only when its unit is
//! one the game knows and its tile is on the map and not a cliff. A created object repaints its
//! tile: a tree with its forest's terrain, the other types (not animals or fish) with their
//! `ResourceTerrainTexture`. The `URandomIntegers` draws are taken to be R1 **[likely]**.

use crate::catalog::{CLIFF, Catalog};
use crate::cliffs::Cliff;
use crate::paint::Paint;
use crate::positions::Shape;
use crate::resources::Object;
use crate::settings::{Generators, Resolved, Settings};

const TREE: u8 = 2;
const ANIMAL: u8 = 4;
const FISH: u8 = 5;

/// Names every object's unit into `units` (empty for an object not created), repainting the
/// created objects' tiles. Returns how many objects were visited.
pub fn name_objects<'s>(
    settings: &Settings<'s, '_>,
    (shape, objects): (Shape, &[Object]),
    (catalog, paint, cliffs): (&Catalog<'_>, &mut [Paint<'s>], &mut [Cliff]),
    generators: &mut Generators,
    units: &mut [&'s [u8]],
) -> usize {
    assert!(units.len() >= objects.len(), "a name per object");
    let textures = crate::units::textures(settings);
    let grid = i32::try_from(shape.grid()).expect("small");
    let mut visited = 0usize;
    for (object, slot) in objects.iter().zip(units.iter_mut()) {
        visited += 1;
        let (name, texture) = match object.kind {
            TREE => (
                crate::forests::unit(settings, object, &mut generators.integers),
                forest_texture(settings, object.variant),
            ),
            ANIMAL => (available_animal(settings, generators), None),
            FISH => (crate::forests::unit(settings, object, &mut generators.integers), None),
            kind => (
                crate::forests::unit(settings, object, &mut generators.integers),
                textures[usize::from(kind)],
            ),
        };
        let class = (0..grid).contains(&object.x) && (0..grid).contains(&object.y);
        let class = if class {
            crate::units::tile_class(catalog, (paint, cliffs), grid, (object.x, object.y))
        } else {
            CLIFF
        };
        let known = name.filter(|n| (catalog.unit)(n).is_some());
        let created = known.filter(|_| shape.on_map(object.x, object.y) && class != CLIFF);
        *slot = created.unwrap_or(&[]);
        if created.is_none() {
            continue;
        }
        if object.kind == ANIMAL {
            let _facing = generators.floats.next_in_series();
        }
        if let Some(texture) = texture {
            crate::units::repaint((paint, cliffs), shape.grid(), (object.x, object.y), texture);
        }
    }
    assert_eq!(visited, objects.len());
    assert!(units[..visited].iter().all(|u| u.len() < 256), "unit names are short");
    visited
}

/// An animal object's unit: one of the last `AvailableAnimals` list, drawn with R1; `None`, with
/// no draw, when the list is empty.
fn available_animal<'s>(
    settings: &Settings<'s, '_>,
    generators: &mut Generators,
) -> Option<&'s [u8]> {
    let list = settings.all("AvailableAnimals").last()?;
    let names = list.values();
    if names.is_empty() {
        return None;
    }
    let last = i32::try_from(names.len() - 1).expect("small");
    let pick = usize::try_from(generators.integers.integer(0, last)).expect("non-negative");
    assert!(pick < names.len(), "the draw is within the list");
    let chosen = match names[pick] {
        Resolved::Name(name) => Some(name),
        Resolved::Number(_) => None,
    };
    assert!(chosen.is_none_or(|n| !n.is_empty()));
    chosen
}

/// A forest type's ground: its `DefineForest`'s second argument.
fn forest_texture<'s>(settings: &Settings<'s, '_>, variant: u8) -> Option<&'s [u8]> {
    let forest = crate::forests::forest(settings, variant)?;
    let texture = match forest.values().get(1) {
        Some(Resolved::Name(name)) => Some(*name),
        _ => None,
    };
    assert!(forest.count >= 1, "a forest is named");
    assert!(texture.is_none_or(|t| !t.is_empty()));
    texture
}

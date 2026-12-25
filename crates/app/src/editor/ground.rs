//! The ground under the editor's brushes as the game keeps it (`notes/scenario-editor.md` 1
//! and 4): the cliffs, the tiles' classes and the vertices' colour bytes.
//!
//! The game holds a scenario's map restored (`EEMap::Restore` 0051241d): every tile painted
//! with a cliff terrain repainted with the map's default terrain, then the cliff painter over
//! the whole map (`rts_engine::cliffs`). The editor edits that map, so a scenario opened is
//! restored first, and what it saves is the restored map with the edits on it. Tile classes
//! are not saved; the editor keeps them beside the map chunk (`Editing::classes`).
//!
//! The terrain brush (`EESEAPaintTerrain::Execute` 00598ca8) paints each tile of its rectangle
//! (unless the terrain only places objects), gives it the terrain's class, colours the
//! rectangle's vertices with the chosen terrain colour (`FUN_00512c6a`, `FUN_00512dfb`), and
//! runs the cliff painter over the rectangle grown by two. The elevation brush
//! (`EESEAPaintElevation::Execute` 00598165) runs the de-cliffer over the tiles it changed and
//! the painter over them grown by two. The painter and the de-cliffer colour around each tile
//! they paint.

use super::Editing;
use rts_engine::cliffs::CliffSet;

/// A rectangle of tiles, inclusive: `(left, bottom, right, top)`.
pub(super) type Rectangle = (i64, i64, i64, i64);

/// The original's loops over a range run on unsigned bounds: a range that starts below zero
/// runs nothing (`jae` in `PaintCliffs_00512fb0` and `FUN_0051357b`).
fn unsigned((start, end): (i64, i64)) -> (u32, u32) {
    let range = match (u32::try_from(start), u32::try_from(end.max(0))) {
        (Ok(start), Ok(end)) => (start, end),
        (Ok(_), Err(_)) => (0, u32::MAX),
        (Err(_), _) => (0, 0),
    };
    assert!(start >= 0 || range.0 >= range.1, "a negative start runs nothing");
    assert!(range.0 <= range.1 || range.1 == 0, "an empty or rising range");
    range
}

/// What the cliff passes need from the map chunk: its default terrain, that terrain's class,
/// and its cliff set.
struct Cliffs {
    default_terrain: u8,
    default_class: u8,
    set: CliffSet,
}

impl Editing {
    /// The map's cliff set and default terrain, `None` without the cliff table.
    fn cliffs(&self) -> Option<Cliffs> {
        let source = scenario::map::Map::parse(self.world.map_chunk()).ok()?;
        let classes = &self.terrain_classes;
        let default_terrain = u8::try_from(source.default_terrain)
            .ok()
            .filter(|t| usize::from(*t) < classes.len())
            .unwrap_or(0);
        let set = self.cliff_sets.as_ref()?.chosen(source.cliff_set)?;
        let default_class = classes.get(usize::from(default_terrain)).copied().unwrap_or(0);
        assert!(!classes.is_empty(), "terrains with classes");
        assert!(usize::from(default_terrain) < classes.len(), "a default terrain that exists");
        Some(Cliffs { default_terrain, default_class, set })
    }

    /// `EEMap::Restore`'s cliffs on the scenario as it opens; the classes it leaves.
    pub(super) fn restore_cliffs(&mut self) -> Result<(), String> {
        self.classes.clear();
        let Some(cliffs) = self.cliffs() else { return Ok(()) };
        let mut faces = Vec::new();
        let classes = self.terrain_classes.clone();
        self.world.edit_map(&mut self.classes, |map| {
            let default = (&classes[..], cliffs.default_terrain);
            rts_engine::cliffs::restore_noting(map, default, cliffs.set, &mut |x, y| {
                faces.push((x, y));
            });
        })?;
        self.colour_faces(&faces, cliffs.set.first);
        assert!(!self.classes.is_empty(), "the classes kept");
        assert!(faces.len() <= self.classes.len(), "a face is a tile");
        Ok(())
    }

    /// One dab of the elevation brush on `tile` (`EESEAPaintElevation::Execute`): the heights
    /// (`scenario::elevation`), then the cliffs around them; whether it changed the map.
    pub(super) fn elevate(
        &mut self,
        tile: (u32, u32),
        (radius, level): (u32, i32),
        mode: scenario::elevation::Mode,
    ) -> bool {
        if !self.paints(tile, (radius, level)) {
            return false;
        }
        let Ok(changed) = self.world.elevate(tile, (radius, level), mode) else { return false };
        if let Err(error) = self.settle_elevation(changed) {
            eprintln!("cliffs: {error}");
        }
        assert!(changed.0 <= changed.2 && changed.1 <= changed.3, "a rectangle");
        assert!(radius <= 64, "a small brush");
        true
    }

    /// Levels the ground under a building of `class` put down with its footprint's corner on
    /// `tile`, as `FlattenGroundUnderBuilding_0061d80b` does, in the map the scenario saves; the
    /// height the building then stands at, or `None` for a class that takes its place's. The
    /// granaries take the mean of their footprint's vertices and a building one tile wide its
    /// low vertex, the ground unchanged; the camera object, the Farm and the Volcano neither.
    pub(super) fn level_ground(&mut self, class: u16, tile: (i32, i32)) -> Option<f32> {
        use game::units::{BUILDING_LIFT, GRANARIES, levels_ground, lone_building};
        let kind = self.with_world(|w| w.class(class).map(|c| (c.unit_class, c.tile_size)));
        let (unit_class, size) = kind.ok().flatten()?;
        let (x, y) = (u32::try_from(tile.0).ok()?, u32::try_from(tile.1).ok()?);
        let span = size.clamp(1, 16);
        let corners =
            move || (y..=y + span).flat_map(move |vy| (x..=x + span).map(move |v| (v, vy)));
        if GRANARIES.contains(&class) {
            let map = self.world.map().ok()?;
            let heights: Vec<f32> =
                corners().filter_map(|(vx, vy)| map.vertex_height(vx, vy)).collect();
            #[allow(clippy::cast_precision_loss, reason = "a footprint's vertices")]
            let mean = heights.iter().sum::<f32>() / heights.len().max(1) as f32;
            return Some(mean + BUILDING_LIFT);
        }
        if lone_building(class, unit_class, size) {
            return self.world.map().ok()?.vertex_height(x, y);
        }
        if !levels_ground(class, unit_class, size) {
            return None;
        }
        let levelled = self.world.edit_map(&mut self.classes, |map| {
            let level = map.flatten(x, y, span)?;
            let height = |(vx, vy)| map.vertex_height(vx, vy).map(|h| (vx, vy, h));
            Some((level, corners().filter_map(height).collect::<Vec<_>>()))
        });
        let (level, heights) = levelled.ok().flatten()?;
        let mut mesh = scenario::mesh::Mesh::open(self.world.map_chunk_mut()).ok()?;
        for (vx, vy, height) in &heights {
            if mesh.height(*vx, *vy).is_some_and(|h| h != *height) {
                self.levelled |= mesh.set_height(*vx, *vy, *height);
            }
        }
        assert!(level >= 0.0 && level.is_finite(), "a dry level");
        assert!(heights.len() <= 17 * 17, "a footprint's vertices");
        assert!(span >= 2, "a building two tiles wide and more levels");
        Some(level + BUILDING_LIFT)
    }

    /// Whether the elevation brush queues its square (`EESEAPaintElevation::PaintArea`
    /// 00598362): only when some vertex of it on the map stands at another height than the level
    /// read as a height. The original compares the level itself with the height, not the height
    /// the level makes, so only a level of 0 over ground at 0 is usually left alone.
    fn paints(&mut self, (x, y): (u32, u32), (radius, level): (u32, i32)) -> bool {
        let Ok(map) = self.world.map() else { return false };
        #[allow(clippy::cast_precision_loss, reason = "a level")]
        let flat = level as f32;
        let side = |at: u32| at.saturating_sub(radius)..=at + radius + 1;
        let differs = |x: u32, y: u32| map.vertex_height(x, y).is_some_and(|h| h != flat);
        let paints = side(y).any(|y| side(x).any(|x| differs(x, y)));
        assert!(radius <= 64, "a small brush");
        assert!(flat.is_finite(), "a level");
        paints
    }

    /// After an elevation dab that changed `changed`: the tiles around it take their
    /// terrain's class again (`EEMap::virtual_5` recomputes the tiles around each vertex it
    /// moves **[simplified: the whole rectangle grown by one]**), the de-cliffer runs over the
    /// rectangle and the painter over it grown by two. Returns the faces painted.
    pub(super) fn settle_elevation(&mut self, changed: Rectangle) -> Result<u32, String> {
        let (left, bottom, right, top) = changed;
        let Some(cliffs) = self.cliffs() else { return Ok(0) };
        let (mut repainted, mut faces) = (Vec::new(), Vec::new());
        let classes = self.terrain_classes.clone();
        self.world.edit_map(&mut self.classes, |map| {
            for y in bottom - 1..=top + 1 {
                for x in left - 1..=right + 1 {
                    let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { continue };
                    let Some(tile) = map.tile(x, y) else { continue };
                    let class = classes.get(usize::from(tile.terrain)).copied().unwrap_or(0);
                    map.classify(x, y, class);
                }
            }
            let default = (cliffs.default_terrain, cliffs.default_class);
            let area = (unsigned((left, right + 1)), unsigned((bottom, top + 1)));
            rts_engine::cliffs::decliff(map, default, area, &mut |x, y| repainted.push((x, y)));
            let grown = (unsigned((left - 2, right + 3)), unsigned((bottom - 2, top + 3)));
            rts_engine::cliffs::paint_noting(map, cliffs.set, grown, &mut |x, y| {
                faces.push((x, y));
            });
        })?;
        self.colour_faces(&repainted, cliffs.default_terrain);
        self.colour_faces(&faces, cliffs.set.first);
        assert!(left <= right && bottom <= top, "a rectangle");
        assert!(faces.len() <= self.classes.len(), "a face is a tile");
        Ok(u32::try_from(faces.len()).expect("a bounded map"))
    }

    /// The terrain brush's dab on the square of `radius` around `tile`, painting `terrain`
    /// coloured as terrain type `colour` (the terrain's own type when none is chosen), then the
    /// cliff painter around it; the tiles painted. The brush scatters its objects between the
    /// two ([`Editing::paint_square_of`], [`Editing::settle_paint`]).
    #[cfg(test)]
    pub(super) fn paint_terrain(
        &mut self,
        tile: (u32, u32),
        radius: u32,
        painting: (u8, Option<u32>),
    ) -> Result<u32, String> {
        let Some(painted) = self.paint_square_of(tile, radius, painting)? else { return Ok(0) };
        self.settle_paint(tile, radius)?;
        assert!(painted <= (2 * radius + 1) * (2 * radius + 1), "inside the square");
        Ok(painted)
    }

    /// The terrain brush's dab before its scatter: the square painted and coloured; the tiles
    /// painted, or `None` for a square with no tile on the map, which is not queued
    /// (`PaintArea` 00598d81).
    pub(super) fn paint_square_of(
        &mut self,
        tile: (u32, u32),
        radius: u32,
        (terrain, colour): (u8, Option<u32>),
    ) -> Result<Option<u32>, String> {
        let (x, y, r) = (i64::from(tile.0), i64::from(tile.1), i64::from(radius));
        let (left, bottom, right, top) = (x - r, y - r, x + r, y + r);
        let ground = &self.world.ground;
        let objects_only = ground.objects_only.get(usize::from(terrain)).copied().unwrap_or(false);
        let own = ground.types.get(usize::from(terrain)).and_then(|t| u32::try_from(*t).ok());
        let colour = colour.or(own);
        let class = self.terrain_classes.get(usize::from(terrain)).copied().unwrap_or(0);
        let (mut painted, mut queued) = (0u32, false);
        self.world.edit_map(&mut self.classes, |map| {
            queued =
                (bottom..=top).any(|ty| (left..=right).any(|tx| on_map(map, tx, ty).is_some()));
            if !queued {
                return;
            }
            for ty in (bottom..=top).rev() {
                for tx in left..=right {
                    let Some((tx, ty)) = on_map(map, tx, ty).filter(|_| !objects_only) else {
                        continue;
                    };
                    assert!(map.set_terrain(tx, ty, terrain), "a tile of the map");
                    map.classify(tx, ty, class);
                    painted += 1;
                }
            }
        })?;
        if painted > 0 {
            self.colour_rectangle((left, right), (top, bottom), colour);
        }
        assert!(painted <= (2 * radius + 1) * (2 * radius + 1), "inside the square");
        assert!(queued || painted == 0, "nothing painted off the map");
        Ok(queued.then_some(painted))
    }

    /// The cliff painter over the terrain brush's square grown by two, which ends its dab
    /// (`PaintCliffs_00512fb0` after `ScatterTerrainObjects_00598b7a` in
    /// `EESEAPaintTerrain::Execute`); the faces painted.
    pub(super) fn settle_paint(&mut self, tile: (u32, u32), radius: u32) -> Result<u32, String> {
        let (x, y, r) = (i64::from(tile.0), i64::from(tile.1), i64::from(radius));
        let Some(cliffs) = self.cliffs() else { return Ok(0) };
        let mut faces = Vec::new();
        self.world.edit_map(&mut self.classes, |map| {
            let grown = (unsigned((x - r - 2, x + r + 3)), unsigned((y - r - 2, y + r + 3)));
            rts_engine::cliffs::paint_noting(map, cliffs.set, grown, &mut |x, y| {
                faces.push((x, y));
            });
        })?;
        self.colour_faces(&faces, cliffs.set.first);
        assert!(radius <= 64, "a small brush");
        assert!(faces.len() <= self.classes.len(), "a face is a tile");
        Ok(u32::try_from(faces.len()).expect("a bounded map"))
    }

    /// The colour pass around each tile in `tiles` (`x − 1..=x` by `y − 1..=y`) with the type
    /// of terrain `terrain` (the cliff painter's and the de-cliffer's `FUN_00512dfb` calls).
    fn colour_faces(&mut self, tiles: &[(u32, u32)], terrain: u8) {
        let ground = &self.world.ground;
        let colour = ground.types.get(usize::from(terrain)).and_then(|t| u32::try_from(*t).ok());
        for (x, y) in tiles {
            let (x, y) = (i64::from(*x), i64::from(*y));
            self.colour_rectangle((x - 1, x), (y, y - 1), colour);
        }
        assert!(tiles.len() < 1 << 24, "a bounded map");
        assert!(usize::from(terrain) < 256, "a terrain index");
    }

    /// `FUN_00512dfb` over tiles `left..=right` by rows `top` down to `bottom` with terrain
    /// type `colour`'s colour set: each vertex's byte is the set's entry the mesh's colour noise
    /// picks there (`GETerrainMesh::SetColorSet` 1003c3c2), `first + round((count − 1) × f)`
    /// with ties to even. A type with no colours (or none) writes nothing **[port: the original
    /// reads past an empty set]**.
    pub(super) fn colour_rectangle(
        &mut self,
        columns: (i64, i64),
        rows: (i64, i64),
        colour: Option<u32>,
    ) {
        let run =
            colour.and_then(|t| self.world.ground.type_runs.get(usize::try_from(t).ok()?).copied());
        let Some((first, count)) = run.flatten() else { return };
        let fractal =
            view::fractal::Fractal::new(0.0, view::fractal::ROUGHNESS, self.world.shading.seed);
        let mut pick = |x: u32, y: u32| {
            let f = f64::from(fractal.at(x, y));
            let chosen = random_map::random::round_ties_even((f64::from(count) - 1.0) * f);
            let chosen = u8::try_from(chosen.clamp(0, i32::from(count) - 1)).expect("clamped");
            first.saturating_add(chosen)
        };
        let scale = scenario::elevation::SCALE;
        let Ok(mut mesh) = scenario::mesh::Mesh::open(self.world.map_chunk_mut()) else { return };
        mesh.colour_rectangle(columns, rows, scale, &mut pick);
        assert!(count > 0, "a run has colours");
        assert!(scale > 0.0, "the map's scale");
    }
}

/// Tile `(x, y)` as unsigned coordinates, if the map has it.
fn on_map(map: &rts_engine::map::Map<'_>, x: i64, y: i64) -> Option<(u32, u32)> {
    let at = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    map.tile(at.0, at.1)?;
    assert!(at.0 < map.side() && at.1 < map.side(), "a tile of the grid");
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{saved_chunks, terrains, waterloo};
    use super::unsigned;
    use scenario::elevation::Mode;
    use std::collections::BTreeMap;

    /// Every vertex's colour byte of a map chunk, by `(x, y)`.
    fn shades(map: &[u8]) -> BTreeMap<(u32, u32), u8> {
        let mut all = BTreeMap::new();
        scenario::map::Map::parse(map).unwrap().vertices(&mut |v| {
            all.insert((v.x, v.y), v.shade);
        });
        all
    }

    /// With the user's data, Waterloo opened in the editor is restored as the game restores it,
    /// and saved untouched it holds the same terrain and colour bytes as the file: the painter
    /// finds every cliff the original painted, and colours around each face as it did.
    #[test]
    fn opening_restores_what_the_file_holds() {
        let Some((editing, copy)) = waterloo("restore") else { return };
        let original = super::super::chunk_body(&editing.base, scenario::ChunkKind::Map).unwrap();
        assert!(editing.classes.contains(&rts_engine::map::TILE_CLASS_CLIFF), "faces");
        let (map, _, _) = saved_chunks(&editing, &copy);
        assert_eq!(terrains(&map), terrains(&original), "the terrain as saved");
        let (now, before) = (shades(&map), shades(&original));
        let changed = now.iter().filter(|(at, s)| before[*at] != **s).count();
        assert_eq!(changed, 0, "the colour bytes as saved");
    }

    /// With the user's data, a sea dab raised to level 8 (slopes of four scales) makes faces
    /// whose tiles the painter paints with Waterloo's cliff terrains, and a land dab back to
    /// level 0 over it, wide enough to take the whole mound down, leaves no face: the
    /// de-cliffer repaints every one with the default terrain.
    #[test]
    fn a_mound_raised_has_cliffs_and_lowered_has_none() {
        let Some((mut editing, copy)) = waterloo("cliffs") else { return };
        let middle = editing.world.map().unwrap().side() / 2;
        let cliffs = editing.cliffs().unwrap();
        let cliff = |t: u8| (cliffs.set.first..=cliffs.set.last).contains(&t);
        let near = |(x, y): (u32, u32)| x.abs_diff(middle) <= 14 && y.abs_diff(middle) <= 14;
        let before = terrains(editing.world.map_chunk());
        assert!(editing.elevate((middle, middle), (2, 8), Mode::Water), "raised");
        let raised = terrains(editing.world.map_chunk());
        let painted = raised.iter().filter(|(at, t)| near(**at) && cliff(**t)).count();
        let was = before.iter().filter(|(at, t)| near(**at) && cliff(**t)).count();
        assert!(painted > was + 8, "cliffs painted around the mound: {was} to {painted}");
        assert!(editing.elevate((middle, middle), (6, 0), Mode::Land), "lowered");
        let (map, _, _) = saved_chunks(&editing, &copy);
        let left = terrains(&map);
        let mound = |(x, y): (u32, u32)| x.abs_diff(middle) <= 8 && y.abs_diff(middle) <= 8;
        let still = left.iter().filter(|(at, t)| mound(**at) && cliff(**t)).count();
        assert_eq!(still, 0, "no cliff left where the mound was");
    }

    /// With the user's data, the terrain brush in a chosen colour (a terrain type other than the
    /// terrain's own) writes the inner vertices of its square with entries of that type's run,
    /// and no vertex outside the square grown by three (the cliff painter's reach) changes.
    #[test]
    fn the_brush_colours_its_square_with_the_chosen_type() {
        let Some((mut editing, copy)) = waterloo("colour") else { return };
        let middle = editing.world.map().unwrap().side() / 2;
        let ground = &editing.world.ground;
        let terrain = 5u8;
        let own = u32::try_from(ground.types[usize::from(terrain)]).unwrap();
        let colour = (0..u32::try_from(ground.type_runs.len()).unwrap())
            .find(|t| *t != own && ground.type_runs[*t as usize].is_some())
            .unwrap();
        let (first, count) = ground.type_runs[colour as usize].unwrap();
        let before = shades(editing.world.map_chunk());
        let painted = editing.paint_terrain((middle, middle), 2, (terrain, Some(colour))).unwrap();
        assert_eq!(painted, 25, "five by five");
        let (map, _, _) = saved_chunks(&editing, &copy);
        for ((x, y), shade) in shades(&map) {
            let inner =
                (middle - 1..=middle + 3).contains(&x) && (middle - 1..=middle + 3).contains(&y);
            let reach = x.abs_diff(middle) <= 6 && y.abs_diff(middle) <= 6;
            if inner {
                assert!((first..first + count).contains(&shade), "({x}, {y}) in the run");
            } else if !reach {
                assert_eq!(shade, before[&(x, y)], "({x}, {y}) untouched");
            }
        }
    }

    /// With the user's data, a Paint Cliffs dab sinking Waterloo's middle to level −2 gives every
    /// vertex it puts under the sea the water's colour by depth (`SetWaterColorSet`:
    /// `trunc(height / depth × (count − 1))` into the water's run), and a Paint Hills dab back
    /// to level 1 gives each of them its terrain's run again (`SetColorSet`).
    #[test]
    fn sinking_and_raising_renew_the_colour_bytes() {
        let Some((mut editing, copy)) = waterloo("water-colours") else { return };
        let middle = editing.world.map().unwrap().side() / 2;
        let ((first, count), depth) = editing.world.shading.water.unwrap();
        let wet = |map: &[u8]| {
            let mut found = Vec::new();
            scenario::map::Map::parse(map).unwrap().vertices(&mut |v| {
                if v.height < 0.0 && v.x.abs_diff(middle) <= 3 && v.y.abs_diff(middle) <= 3 {
                    found.push((v.x, v.y, v.height, v.shade));
                }
            });
            found
        };
        assert!(editing.elevate((middle, middle), (2, -2), Mode::Water), "sunk");
        let sunk = wet(editing.world.map_chunk());
        assert!(sunk.len() >= 25, "the dab's middle is under the sea: {}", sunk.len());
        for (x, y, height, shade) in &sunk {
            let entry = view::scene::water_entry(*height, (first, count), depth);
            assert_eq!(usize::from(*shade), entry, "({x}, {y}) coloured by its depth");
        }
        assert!(editing.elevate((middle, middle), (4, 1), Mode::Land), "raised");
        let (map, _, _) = saved_chunks(&editing, &copy);
        assert!(wet(&map).is_empty(), "nothing left under the sea");
        let ground = &editing.world.ground;
        let all = terrains(&map);
        for (x, y, _, _) in &sunk {
            let shade = shades(&map)[&(*x, *y)];
            let terrain = all[&(x - 1, y - 1)];
            let kind = usize::try_from(ground.types[usize::from(terrain)]).unwrap();
            let (first, count) = ground.type_runs[kind].unwrap();
            assert!((first..first + count).contains(&shade), "({x}, {y}) in its terrain's run");
        }
    }

    /// A range starting below zero runs nothing, as the original's unsigned compare skips it;
    /// a range from zero or above runs as given.
    #[test]
    fn negative_starts_run_nothing() {
        assert_eq!(unsigned((-2, 5)), (0, 0));
        assert_eq!(unsigned((3, 9)), (3, 9));
        assert_eq!(unsigned((0, 0)), (0, 0));
    }
}

//! The game's world under the editor (`notes/scenario-editor.md` 6). The original's editor
//! edits the live world: `EESEAPlaceUnit::Execute` (005994ef) builds each unit through its
//! class (`DAT_009418a0[class]`, slot `+0x34`) into the running `RTSWorld`, the terrain brush
//! scatters objects with the game's placement test and the class's `CreateUnitAtTile`, and the
//! Bulldozer queues units for deletion on their player; saving writes the world out. The port's
//! editor keeps the scenario's chunks as its state and builds the game's world from them
//! (`crate::sim::Sim`, the same start a game takes) whenever an edit asks the world a
//! question, then writes what the world made back into the players chunk, so the two agree.
//!
//! - `Editing::with_world`: the world as the scenario now stands.
//! - `Editing::scatter`: `ScatterTerrainObjects_00598b7a`.
//! - `Editing::place_new`: one unit made, written into the players chunk and the drawing.

use super::Editing;
use game::world::World;
use std::path::PathBuf;

/// The rules loaded once for the editor's worlds, and the user's data folder they come from.
pub(super) struct Live {
    root: PathBuf,
    sim: Option<Box<crate::sim::Sim>>,
    /// `dbobjects`, for the class fields a fresh entry takes that the rules do not keep.
    pub(super) table: Vec<u8>,
    /// Each class's model and scale, for drawing the units made.
    pub(super) by_class: std::collections::BTreeMap<u16, (usize, f32)>,
    /// The models the classes' graphics play their animations with (`scene::Units::animated`).
    animations: crate::scene::Animations,
    /// The ghosts of the wall being drawn and what they were found for (`Editing::wall_ghosts`).
    pub(super) wall_ghosts: Option<(super::walls::WallKey, Vec<crate::scene::Placed>)>,
    /// The unit the Units tab's status box shows (`status_box`).
    pub(super) status: Option<super::status_box::Status>,
    /// The points of the loaded models the camera looks at (`Editing::camera_view`).
    pub(super) points: crate::focus_points::FocusPoints,
    /// The user's language DLL, for the box's help strings.
    pub(super) strings: Option<Vec<u8>>,
    /// The `dbsounds` positions the controls asked to hear since the last frame.
    pub(super) sounds: Vec<u16>,
    /// Each terrain's object list and chance (`terrain+0x70`, `+0x7c`), by terrain position.
    pub(super) objects: Vec<Objects>,
}

/// A terrain's object list (`FUN_004d54a0`: the classes of the three `dbterrain` ranges whose
/// ends are both set and in order) and the percentage of painted tiles that get one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Objects {
    pub(super) chance_percent: i32,
    pub(super) classes: Vec<u16>,
}

/// The most objects a terrain lists: three ranges of positions.
const OBJECTS_MAX: usize = 3 * 1024;
/// The most sounds one frame's clicks ask for.
pub(super) const SOUNDS_MAX: usize = 1024;

impl Live {
    /// The editor's world for the user's data at `root`, drawing with the loaded models of
    /// `by_class` and `animations` (`scene::Units`); the rules load on first use.
    pub(super) fn new(
        root: &std::path::Path,
        by_class: std::collections::BTreeMap<u16, (usize, f32)>,
        animations: crate::scene::Animations,
    ) -> Live {
        let objects = terrain_objects(root);
        let table = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap_or_default();
        assert!(objects.iter().all(|o| o.classes.len() <= OBJECTS_MAX), "bounded lists");
        assert!(
            objects.iter().all(|o| (0..=100).contains(&o.chance_percent) || o.classes.is_empty())
        );
        let root = root.to_path_buf();
        let strings = crate::hud::language_dll(&root);
        Live {
            root,
            sim: None,
            table,
            by_class,
            animations,
            wall_ghosts: None,
            status: None,
            points: crate::focus_points::FocusPoints::default(),
            strings,
            sounds: Vec::new(),
            objects,
        }
    }
}

impl Live {
    /// The user's data folder.
    pub(super) fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// Stands `drawn`, a unit or ghost of `class`, on the animation its file names by its
    /// graphic's index and that animation's frame `frame`, with its own model, as the game draws
    /// its units.
    pub(super) fn pose(
        &self,
        class: u16,
        (index, frame): (u32, u32),
        drawn: &mut crate::scene::Placed,
    ) {
        let Some(&(model, _)) = self.by_class.get(&class) else { return };
        let Some(place) = crate::scene::kept_place(index) else { return };
        drawn.model = crate::scene::animated_in(&self.animations, model, place);
        drawn.frame = frame;
        assert!(graphic_index(place) == index, "the animation the file names");
        assert!(frame <= u32::from(u16::MAX), "a frame of a model");
    }

    /// Every class some terrain's object list holds.
    pub(super) fn object_classes(&self) -> Vec<u16> {
        let mut all: Vec<u16> =
            self.objects.iter().flat_map(|o| o.classes.iter().copied()).collect();
        all.sort_unstable();
        all.dedup();
        assert!(all.windows(2).all(|w| w[0] < w[1]), "each once");
        assert!(all.len() <= self.objects.len() * OBJECTS_MAX, "from the lists");
        all
    }
}

/// The graphic's index of the animation a unit plays, kept at `animation`
/// (`game::animation::GRAPHIC_INDEX`): what its file holds (`+0x260`), as the game's load reads
/// it (`World::restore_animation`).
pub(super) fn graphic_index(animation: u8) -> u32 {
    assert!(usize::from(animation) < game::animation::ANIMATIONS, "a kept animation");
    let index = game::animation::GRAPHIC_INDEX[usize::from(animation)];
    assert!(index < 14, "an animation of a graphic");
    u32::from(index)
}

/// Every `dbterrain` terrain's object list, by position (empty for a missing table).
fn terrain_objects(root: &std::path::Path) -> Vec<Objects> {
    let table = std::fs::read(root.join("game/data/db/dbterrain.dat")).unwrap_or_default();
    let mut all = Vec::new();
    let _ = db::variable::frame("dbterrain.dat", &table, &mut |piece| {
        if piece.kind != "terrain" {
            return;
        }
        let Some(row) = db::generated::dbterrain_terrain::Row::new(piece.record) else {
            all.push(Objects::default());
            return;
        };
        let ranges = [
            (row.object_first_0(), row.object_last_0()),
            (row.object_first_1(), row.object_last_1()),
            (row.object_first_2(), row.object_last_2()),
        ];
        let mut classes = Vec::new();
        for (first, last) in ranges {
            if first != 0 && last != 0 && first <= last {
                let range = first.max(0)..=last.min(first.max(0) + 1023);
                classes.extend(range.filter_map(|c| u16::try_from(c).ok()));
            }
        }
        all.push(Objects { chance_percent: row.object_chance_percent(), classes });
    });
    assert!(all.len() < 1 << 16, "terrains are few");
    all
}

impl Editing {
    /// The view of the cinematic camera object `id` (`EEACenterCamera::Execute` 00401e3f): from
    /// its model's focus point along its own facing, level at zoom 0 in mode 3; none for any
    /// other unit.
    pub(super) fn camera_view(&mut self, id: u32) -> Option<view::cinematic::Pose> {
        let mut found = None;
        scenario::players::read(&self.players, &mut |_| {}, &mut |unit| {
            if unit.unit_id == id && found.is_none() {
                found = crate::triggers::camera_placement(&unit);
            }
        })
        .ok()?;
        let placement = found?;
        let points = std::mem::take(&mut self.live.points);
        let within = self.with_world(|w| w.unit(id).and_then(|u| points.within(w, u)));
        self.live.points = points;
        let focus = placement.carried(within.ok().flatten().unwrap_or([0.0; 3]));
        let level = placement.pose(view::cinematic::pitch(0.0), view::cinematic::offset(0.0));
        let pose = view::cinematic::Pose { focus, ..level };
        assert_eq!(pose.offset, 0.0, "on the point itself");
        assert!(pose.focus.iter().all(|v| v.is_finite()), "a point on numbers");
        Some(pose)
    }

    /// Runs `run` on the game's world built from the scenario as it now stands (its map and
    /// players chunks), the rules loaded once.
    pub(super) fn with_world<R>(
        &mut self,
        run: impl FnOnce(&mut World<'_>) -> R,
    ) -> Result<R, String> {
        let map = self.world.map_chunk().to_vec();
        let fits = |sim: &mut crate::sim::Sim| sim.replace_chunks(&map, &self.players).is_ok();
        if !self.live.sim.as_deref_mut().is_some_and(fits) {
            let mut sim = crate::sim::Sim::load(&self.live.root, &self.base)?;
            sim.replace_chunks(&map, &self.players)?;
            self.live.sim = Some(Box::new(sim));
        }
        let sim = self.live.sim.as_deref_mut().expect("loaded above");
        // On the heap, as `play` holds it: by value it took megabytes of every caller's frame on
        // the main thread's 8 MB stack (`tests/main_stack.rs`).
        let mut world = crate::boxed_world(sim)?;
        assert!(world.tick() == 0, "a scenario's start");
        let ran = run(&mut world);
        assert!(!map.is_empty(), "a map was edited");
        Ok(ran)
    }

    /// `ScatterTerrainObjects_00598b7a` after the terrain brush painted `terrain` over tiles
    /// `left..=right` by rows `top` down to `bottom`: on each tile of the map, when
    /// `URandomIntegers::Generate(1, 100)` is below the terrain's chance, an object of its list
    /// (`URandom::Generate() × count`, stored as `f32` and rounded to even, `count` taken as
    /// `count − 1`) is made for the world's player on the tile if the placement test lets the
    /// world place it there (`CanPlaceBuilding_00638d2a`, the world's player, not unchecked).
    /// `random` is the action's own generator, seeded with the time (`URandom(0)` then
    /// `TMGetTime()` stored as its state). Returns how many objects were made.
    pub(super) fn scatter(
        &mut self,
        terrain: u8,
        ((left, right), (top, bottom)): ((i64, i64), (i64, i64)),
        random: &mut rts_engine::random::Random,
    ) -> Result<u32, String> {
        let Some(objects) = self.live.objects.get(usize::from(terrain)).cloned() else {
            return Ok(0);
        };
        if objects.chance_percent <= 0 || objects.classes.is_empty() {
            return Ok(0);
        }
        let side = i64::from(self.world.map()?.side());
        let mut made = Vec::new();
        let table = std::mem::take(&mut self.live.table);
        let ran = self.with_world(|world| {
            let placer = world.placer(Some(0), false);
            let mut row = top;
            while row >= bottom {
                for column in left..=right {
                    // A tile the map has (the tile grid's pointer, null off the diamond): no
                    // draw is made for any other.
                    let on = (0..side).contains(&column) && (0..side).contains(&row);
                    let tile = (u32::try_from(column), u32::try_from(row));
                    let on =
                        on && matches!(tile, (Ok(x), Ok(y)) if world.map().tile(x, y).is_some());
                    if !on || random.integer(1, 100) >= objects.chance_percent {
                        continue;
                    }
                    let class = objects.classes[pick(random, objects.classes.len())];
                    let tile = (i32::try_from(column).unwrap(), i32::try_from(row).unwrap());
                    if world.can_place(&placer, class, tile, false) {
                        #[allow(clippy::cast_precision_loss, reason = "small maps")]
                        let centre = (column as f32 + 0.5, row as f32 + 0.5);
                        let id = world.spawn_made(0, class, centre).ok();
                        let fresh = id.and_then(|id| fresh_of(world, &table, (id, FACING_NORTH)));
                        made.extend(fresh.map(|f| (f, tile)));
                    }
                }
                row -= 1;
            }
        });
        self.live.table = table;
        ran?;
        // As many as the players chunk's reader takes of one player **[port: the original has no
        // such limit; only a forest over the largest maps passes it]**.
        made.truncate(scenario::players::UNIT_COUNT_MAX as usize / 2);
        let count = self.place_all(0, &made);
        assert!(count as usize <= objects.classes.len().max(1) * (1 << 20), "bounded");
        assert!(left <= right + 1 && bottom <= top + 1, "a rectangle");
        Ok(count)
    }

    /// The objects of terrain `terrain` scattered over a whole new blank map of it: the paint
    /// action `EESEACreateBlankMap::Execute` (005955fe) runs over `(0, side − 1)` to
    /// `(side − 1, 0)` when the terrain has an object chance, its colours those the map has
    /// already. Returns how many were made.
    pub(super) fn scatter_map(&mut self, terrain: u8, clock: u32) -> Result<u32, String> {
        let last = i64::from(self.world.map()?.side()) - 1;
        let mut random = rts_engine::random::Random::with_state(clock);
        let made = self.scatter(terrain, ((0, last), (last, 0)), &mut random)?;
        assert!(last > 0, "a map with tiles");
        assert!(i64::from(made) <= (last + 1) * (last + 1), "one a tile at most");
        Ok(made)
    }

    /// Writes the new units `made` for `owner` into the players chunk at once
    /// (`scenario::fresh::add_units`), each as [`Editing::place_new`] would; how many.
    fn place_all(&mut self, owner: u8, made: &[(scenario::fresh::Fresh, (i32, i32))]) -> u32 {
        let bytes: usize = made.iter().map(|(fresh, _)| fresh.bytes().unwrap_or(0) as usize).sum();
        let mut out = vec![0u8; self.players.len() + bytes];
        let added = scenario::fresh::add_units(&self.players, u32::from(owner), made, &mut out);
        let Ok(Some(added)) = added else { return 0 };
        out.truncate(added.length as usize);
        self.players = out;
        for (at, (fresh, tile)) in (0u32..).zip(made) {
            self.draw_new(owner, fresh, (*tile, added.unit_id + at));
        }
        assert!(added.unit_id >> 24 == u32::from(owner), "the owner's number in the id");
        assert!(self.placed.len() >= self.ids.len(), "every scenario unit is drawn");
        u32::try_from(made.len()).expect("a bounded map")
    }

    /// Writes `fresh`, a new unit for `owner` on `tile`, into the players chunk
    /// (`scenario::fresh::add_new_unit`) and the drawing, standing where its transformation
    /// puts it; its id, or `None` when the chunk has no such player.
    pub(super) fn place_new(
        &mut self,
        owner: u8,
        fresh: &scenario::fresh::Fresh,
        tile: (i32, i32),
    ) -> Option<u32> {
        self.place_new_as(owner, fresh, (tile, None))
    }

    /// [`Editing::place_new`] with the id the world gave the unit, when one is `given`.
    pub(super) fn place_new_as(
        &mut self,
        owner: u8,
        fresh: &scenario::fresh::Fresh,
        (tile, given): ((i32, i32), Option<u32>),
    ) -> Option<u32> {
        let mut out = vec![0u8; self.players.len() + 4096];
        let added = scenario::fresh::add_unit_as(
            &self.players,
            (u32::from(owner), fresh),
            (tile, given),
            &mut out,
        );
        let Ok(Some(added)) = added else { return None };
        out.truncate(added.length as usize);
        self.players = out;
        self.draw_new(owner, fresh, (tile, added.unit_id));
        assert!(added.unit_id >> 24 == u32::from(owner), "the owner's number in the id");
        assert!(self.placed.len() >= self.ids.len(), "every scenario unit is drawn");
        Some(added.unit_id)
    }

    /// Draws the new unit `fresh` of `owner`, written on `tile` with `id`, where its
    /// transformation puts it.
    fn draw_new(
        &mut self,
        owner: u8,
        fresh: &scenario::fresh::Fresh,
        (tile, id): ((i32, i32), u32),
    ) {
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let centre = fresh.complex.map_or((tile.0 as f32 + 0.5, tile.1 as f32 + 0.5), |c| {
            (c.transform[3], c.transform[7])
        });
        let Ok(class) = u16::try_from(fresh.class_id) else { return };
        let table = db::Table::parse(&self.live.table, db::generated::dbobjects::RECORD_BYTES).ok();
        let drawn = table.and_then(|t| {
            crate::scene::placed_new((&t, &self.live.by_class), (class, owner), centre)
        });
        if let Some(mut drawn) = drawn {
            if let Some(c) = fresh.complex {
                let t = c.transform;
                drawn.rotation = [t[0], t[1], t[2], t[4], t[5], t[6], t[8], t[9], t[10]];
                self.live.pose(class, (c.animation.0, c.animation.1), &mut drawn);
            }
            self.placed.insert(self.ids.len(), drawn);
            self.ids.push(id);
        }
        assert!(id >> 24 == u32::from(owner), "the owner's number in the id");
        assert!(centre.0.is_finite() && centre.1.is_finite(), "a place");
    }
}

/// The editor's facing a scattered object takes: `scenario::facing::ANGLES[1]`, no turn
/// **[likely: `CreateUnitAtTile`'s yaw constant `_DAT_00828020` is not read]**.
pub(super) const FACING_NORTH: u32 = 1;

/// The fresh entry (`scenario::fresh`) for unit `id` as `world` made it, turned to `facing`
/// (an index into `scenario::facing::TURNS`): the class's fields, its owner's stats and the
/// unit's own state (its place, animation and mana). `None` when the world has no such unit.
pub(super) fn fresh_of(
    world: &World<'_>,
    table: &[u8],
    (id, facing): (u32, u32),
) -> Option<scenario::fresh::Fresh> {
    let turn = scenario::facing::TURNS[facing as usize % 8];
    let fresh = fresh_turned(world, table, (id, turn), None)?;
    assert!(facing < 8 || fresh.complex.is_none(), "one of eight facings");
    Some(fresh)
}

/// The fresh entry for unit `id` as `world` left it after a builder of its own (a gate's,
/// `FUN_006022e3`): turned to its yaw, at its own height, with its action and its chain's
/// links, each link's id passed through `ids` (the world's id to the chunk's).
pub(super) fn fresh_as_made(
    world: &World<'_>,
    table: &[u8],
    id: u32,
    ids: &dyn Fn(u32) -> u32,
) -> Option<scenario::fresh::Fresh> {
    let unit = *world.unit(id)?;
    let turn = (unit.yaw.cos(), unit.yaw.sin());
    let link = |link: u32| game::chains::linked_id(link).map_or(u32::MAX, ids);
    let made =
        Made { z: unit.z, chain: (link(unit.container), link(unit.next)), action: unit.action };
    let fresh = fresh_turned(world, table, (id, turn), Some(made))?;
    assert!(turn.0.is_finite() && turn.1.is_finite(), "a turn");
    Some(fresh)
}

/// What [`fresh_as_made`] takes from the unit beyond [`fresh_of`].
#[derive(Clone, Copy)]
struct Made {
    z: f32,
    chain: (u32, u32),
    action: u16,
}

/// The core of [`fresh_of`] and [`fresh_as_made`], turned by `(cos, sin)`.
fn fresh_turned(
    world: &World<'_>,
    table: &[u8],
    (id, (c, s)): (u32, (f32, f32)),
    made: Option<Made>,
) -> Option<scenario::fresh::Fresh> {
    let unit = *world.unit(id)?;
    let kind = world.kind(unit.owner, unit.class);
    let table = db::Table::parse(table, db::generated::dbobjects::RECORD_BYTES).ok();
    let row = table
        .as_ref()
        .and_then(|t| t.record(u32::from(unit.class)))
        .and_then(db::generated::dbobjects::Row::new);
    let building = game::units::is_building(kind);
    let complex = game::units::is_complex(kind, unit.class);
    let resourceful = (kind.unit_class == 1 || building) && kind.resource_type > 0;
    let resource = if resourceful {
        (kind.resource_type.unsigned_abs(), i32::try_from(kind.resource_amount).unwrap_or(i32::MAX))
    } else {
        (0, 0)
    };
    let complex = complex.then(|| {
        let ground = world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
        let z = made.map_or(ground, |m| m.z);
        let transform =
            [c, -s, 0.0, unit.x, s, c, 0.0, unit.y, 0.0, 0.0, 1.0, z, 0.0, 0.0, 0.0, 1.0];
        let mut complex = fresh_complex(world, (&unit, kind, row), (transform, building));
        if let Some(made) = made {
            complex.chain = made.chain;
            complex.action = u32::from(made.action);
        }
        complex
    });
    let fresh = scenario::fresh::Fresh { class_id: u32::from(unit.class), resource, complex };
    assert!(fresh.complex.is_none_or(|c| c.queues >= 1), "a goal queue at least");
    assert_eq!(fresh.class_id, u32::from(unit.class), "the unit's class");
    Some(fresh)
}

/// The Airport's object, which makes four goal queues (`EEUnitClass_cpp_00620eed`).
const AIRPORT: u16 = 0x42;
/// The gate's object.
const GATE: u16 = 0x167;

/// The complex part of [`fresh_of`].
fn fresh_complex(
    world: &World<'_>,
    (unit, kind, row): (
        &game::units::Unit,
        &game::classes::Class,
        Option<db::generated::dbobjects::Row<'_>>,
    ),
    (transform, building): ([f32; 16], bool),
) -> scenario::fresh::FreshComplex {
    let queues = match (unit.class, kind.unit_class) {
        (AIRPORT, _) => 4,
        (0x7e | 0x7f, _) | (_, 2 | 3) => 2,
        _ => 1,
    };
    #[allow(clippy::cast_precision_loss, reason = "small counts, as the original's int to float")]
    let garrison_ratio = if kind.garrison_start >= 1 && kind.garrison_capacity >= 1 {
        kind.garrison_start as f32 / kind.garrison_capacity as f32
    } else {
        0.0
    };
    let mana_ratio = if kind.mana_maximum > 0 { 1.0 } else { 0.0 };
    // `SetWaterMode(0)`: classes flagged 4 by their unit class (`class+0x5d4`, the
    // constructor's third test) swim by their movement kind.
    let swims = [4, 0x16, 8, 10, 0xe, 0x12, 0x15, 0x1b].contains(&kind.unit_class);
    let water_mode = match (swims, kind.movement_kind) {
        (true, 1) => 2,
        (true, 2) => 3,
        _ => 0,
    };
    let gate = unit.class == GATE;
    let behavior = u32::try_from(kind.unit_behavior).ok().filter(|b| *b < 8).unwrap_or(8);
    assert!((1..=scenario::fresh::QUEUES_MAX).contains(&queues), "a class's queues");
    assert!(world.unit(unit.id).is_some(), "a unit of the world");
    scenario::fresh::FreshComplex {
        transform,
        scale: kind.model_scale,
        animation: (
            graphic_index(unit.animation),
            u32::from(unit.frame),
            unit.frame_milliseconds,
            unit.animation_held,
        ),
        turrets: 0,
        bob_phase: 0.0,
        speed_floor: 0.0,
        building,
        reload_milliseconds: i32::try_from(kind.reload_milliseconds).unwrap_or(i32::MAX),
        transport_capacity: i32::try_from(kind.transport_capacity).unwrap_or(i32::MAX),
        heal_search_seconds: kind.heal_search_seconds,
        ammunition: row.map_or(0, |r| r.ammunition().unsigned_abs()),
        stance: row.map_or(0, |r| r.default_stance()),
        garrison_ratio,
        queues,
        mana: (mana_ratio, unit.mana_milliseconds),
        cloaked: kind.cloaked || gate,
        gate,
        behavior,
        water_mode,
        chain: (u32::MAX, u32::MAX),
        runway: world.saved_runway(unit),
        holder: u32::MAX,
        action: scenario::fresh::IDLE_ACTION,
    }
}

/// `round(URandom::Generate() × count)` as `FUN_00598b7a` takes it (`fimul`, `fstp` to `f32`,
/// `fistp` to nearest even), `count` taken as `count − 1`.
fn pick(random: &mut rts_engine::random::Random, count: usize) -> usize {
    assert!(count > 0 && count < 1 << 16, "a list to pick from");
    let count = u32::try_from(count).expect("small");
    #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the original does")]
    let stored = (f64::from(random.generate()) * f64::from(count)) as f32;
    let rounded = rts_engine::scalar::round_ties_even(stored).unsigned_abs();
    let picked = if rounded == count { count - 1 } else { rounded };
    assert!(picked < count, "inside the list");
    picked as usize
}

#[cfg(test)]
mod tests {
    use super::super::tests::{saved_chunks, waterloo};

    /// With the user's data, the terrain brush's scatter over a square of Waterloo with the
    /// terrain whose object chance is highest makes objects of that terrain's list for the
    /// world, each on a tile of the square and saved; the same seed
    /// on a fresh copy makes the same objects on the same tiles.
    #[test]
    fn the_scatter_makes_the_terrains_objects() {
        let run = |name: &str| {
            let (mut editing, copy) = waterloo(name)?;
            let (terrain, objects) = editing
                .live
                .objects
                .iter()
                .enumerate()
                .filter(|(_, o)| !o.classes.is_empty())
                .max_by_key(|(_, o)| o.chance_percent)
                .map(|(t, o)| (u8::try_from(t).unwrap(), o.clone()))?;
            let middle = i64::from(editing.world.map().unwrap().side() / 2);
            let square = ((middle - 6, middle + 6), (middle + 6, middle - 6));
            let mut random = rts_engine::random::Random::with_state(12_345);
            let mut before = std::collections::BTreeSet::new();
            scenario::players::read(&editing.players, &mut |_| {}, &mut |u| {
                before.insert(u.unit_id);
            })
            .unwrap();
            let made = editing.scatter(terrain, square, &mut random).unwrap();
            let (_, players, _) = saved_chunks(&editing, &copy);
            let mut scattered = Vec::new();
            scenario::players::read(&players, &mut |_| {}, &mut |u| {
                if !before.contains(&u.unit_id) {
                    scattered.push((u.class_id, u.tile_x, u.tile_y, u.owner));
                }
            })
            .unwrap();
            assert_eq!(scattered.len(), made as usize, "each saved");
            for (class, x, y, owner) in &scattered {
                assert_eq!(*owner, 0, "the world's");
                assert!(objects.classes.contains(&u16::try_from(*class).unwrap()), "listed");
                let inside =
                    |v: i32, (a, b): (i64, i64)| (a.min(b)..=a.max(b)).contains(&i64::from(v));
                assert!(inside(*x, square.0) && inside(*y, square.1), "on the square");
            }
            Some(scattered)
        };
        let Some(first) = run("scatter-a") else { return };
        assert!(!first.is_empty(), "the likeliest terrain scatters something on 169 tiles");
        assert_eq!(run("scatter-b"), Some(first), "one seed, one scatter");
    }

    /// With the user's data, a new blank map of the terrain likeliest to have objects is
    /// scattered with them whole (005955fe): each is saved on a tile of the map, and one clock
    /// makes one scatter.
    #[test]
    fn a_new_blank_map_has_its_terrains_objects() {
        let run = |name: &str| {
            let (mut editing, copy) = waterloo(name)?;
            let chance = |t: &usize| editing.live.objects[*t].chance_percent;
            let listed = |t: &usize| !editing.live.objects[*t].classes.is_empty();
            let terrain = (0..editing.live.objects.len()).filter(listed).max_by_key(chance)?;
            let terrain = u8::try_from(terrain).unwrap();
            editing.new_map((25, 25), terrain).unwrap();
            let made = editing.scatter_map(terrain, 77).unwrap();
            let (_, players, _) = saved_chunks(&editing, &copy);
            let mut tiles = Vec::new();
            scenario::players::read(&players, &mut |_| {}, &mut |u| {
                tiles.push((u.owner, u.class_id, u.tile_x, u.tile_y));
            })
            .unwrap();
            assert_eq!(tiles.len(), made as usize, "each saved");
            let side = i32::try_from(editing.world.map().unwrap().side()).unwrap();
            let on = |v: i32| (0..side).contains(&v);
            assert!(tiles.iter().all(|t| t.0 == 0 && on(t.2) && on(t.3)), "on the map");
            Some(tiles)
        };
        let Some(first) = run("blank-a") else { return };
        assert!(first.len() > 100, "{} objects over the map", first.len());
        assert_eq!(run("blank-b"), Some(first), "one clock, one scatter");
    }
}

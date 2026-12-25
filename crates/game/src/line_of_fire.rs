//! The line of fire (`notes/combat.md` 2.4): whether a wall or the ground stands between a
//! unit and what it shoots at.
//!
//! Three functions of the original, all walking the tiles that
//! `RasterizeTileLine_0063379d` lists between two tiles without their ends
//! (`rts_engine::tile_line` with `ends` clear and `thin` set):
//!
//! - `TileBlocksLineOfFire_00637c09` tests one tile against the ray's height there. Its
//!   height is its lowest corner (`RTSTile+0x10`) plus, for the first unit on its list that is
//!   a wall (`class+0x612`, unit set 9) and does not let nothing by (its slot `+0x48` with no
//!   mover, `RefusesPassage_005ec317`), that wall's height: 1.0 (`DAT_008254dc`) for a melee
//!   test, else 1.2 for a gate (class 25) or the top of the wall's model box at its frame
//!   (`+0x110 + 0x24·frame`, the greatest corner) put through the wall's transformation, its
//!   z, times the wall's stats' scale (`+0x98`) and, while it is not finished (`+0x340`
//!   clear), its hit points over its maximum. The tile blocks when that height is above the
//!   ray (`fcomp`, strictly); in a melee test only a tile with such a wall blocks, so bare
//!   ground never does. The wall found is reported, or none.
//! - `IsLineOfFireClearToLocation_00637d65` walks from a unit's tile to a ground tile at the
//!   unit tile's lowest corner, as a melee test (only walls block a ground shot).
//! - `FindLineOfFireBlocker_00637f5a` walks from a unit to its target, unless the unit's
//!   class is in unit set 0x86 (`class+0x625`), the two tiles touch by a side or are the same
//!   (`|dx| + |dy| <= 1`), or the target has no hit points. A melee class (`class+0x61a`)
//!   keeps the ray at its own height. Any other starts it at the muzzle (below) and ends it at
//!   the target's top: its model box's top at its frame times its scale (and its hit points'
//!   share while unfinished) plus its height; the ray rises by an equal step per listed tile,
//!   the end's height less the start's over the count plus one, on the stack and then stored,
//!   and at the `i`th tile it is `(i + 1)·step + start`, stored.
//!
//! Both walks take a diagonal step (one tile along each axis) as blocked only when both
//! corner tiles beside it block, each tested half a step lower; otherwise they test the tile
//! itself. After the listed tiles, a last diagonal step onto the end tile is tested the same
//! way at the last height, and the end tile itself never is. Each walk stops at the first
//! block and reports the tile it reached and the wall the last tile test found.
//!
//! The muzzle of the ranged test is not the launch's (`FUN_00630a9e`): the unit's
//! transformation (`+0x130`) with its three rows of rotation each times its scale (`+0x174`,
//! `FUN_004daa16`, each product stored), applied to the weapon mount `+0x2e8` of its animation
//! at its frame (`FUN_004d4ec4`); for a graphic with turrets (`graphic+0x8`), the mount's tag
//! is first turned by its turret's angle (`+0x204`, `SetOrientationYPR(angle, 0, 0)`) when the
//! mount sits in one (`FUN_004d2979`, `FUN_004d4f4b`). With no such mount the point is the
//! top of its model box at its frame with its height halved, put through the unscaled
//! transformation in place (`GETransformation::Apply` with one point as both, so each row
//! reads the coordinates the rows before it wrote). Its height starts the ray when the
//! animation has mounts at all (`graphic+0x114 + 4·animation` not null); otherwise the ray
//! starts at the unit's own height.
//!
//! The ranged test needs the models; without them its callers keep the line clear. The walls
//! test needs none.

use crate::scalar::X87;
use crate::turrets::{Rows, apply};
use crate::units::Unit;
use crate::world::World;
use rts_engine::tile_line::{tile_line, tiles_max};

/// The walls' unit set (`class+0x612`).
const WALL_SET: i32 = 9;
/// The unit set of classes that never test the line of fire (`class+0x625`, set from unit set
/// 0x86 by `FUN_0062188d`).
const EXEMPT_SET: i32 = 0x86;
/// A gate's height in a ranged test.
const GATE_HEIGHT: f32 = f32::from_bits(0x3f99_999a);
/// A wall's height in a melee test (`DAT_008254dc`).
const WALL_HEIGHT: f32 = 1.0;
/// Half a step (`DAT_00824ad0`).
const HALF: f32 = 0.5;
/// A transformation as it is built (`GETransformation::GETransformation`).
const IDENTITY: Rows = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
/// The longest line on the largest map.
const LINE_MAX: usize = tiles_max(512) as usize;

const _: () = assert!(GATE_HEIGHT > 1.19 && GATE_HEIGHT < 1.21);
const _: () = assert!(LINE_MAX == 1026);

/// What a walk found: whether it was blocked, the tile it reached, and the wall the last tile
/// test met. `tested` says whether any tile was tested: `TileBlocksLineOfFire_00637c09` writes
/// the caller's wall each time it runs, a wall or none, and nothing else does, so a walk that
/// tested nothing says nothing of a wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Walk {
    pub blocked: bool,
    pub tile: (i32, i32),
    pub blocker: Option<u32>,
    pub tested: bool,
}

impl Walk {
    /// The clear answer of a walk that tests no tile.
    const UNTESTED: Walk = Walk { blocked: false, tile: (0, 0), blocker: None, tested: false };
}

/// The ray of a walk: its height at the start and its rise per listed tile (0 for a level
/// ray, where every height is the start's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ray {
    pub start: f32,
    pub step: f32,
}

/// The walk of `00637f5a` and `00637d65` from tile `from` to tile `to` along `tiles` (the
/// line between them without its ends), asking `test(tile, height)` for whether a tile blocks
/// and the wall it met.
pub(crate) fn walk(
    from: (i32, i32),
    to: (i32, i32),
    tiles: &[(i32, i32)],
    ray: Ray,
    test: &mut dyn FnMut((i32, i32), f32) -> (bool, Option<u32>),
) -> Walk {
    let (mut x, mut y) = from;
    let mut height = ray.start;
    let mut found = Walk { tile: from, ..Walk::UNTESTED };
    let mut ask = |tile: (i32, i32), at: f32, found: &mut Walk| {
        let (blocks, wall) = test(tile, at);
        (found.blocker, found.tested) = (wall, true);
        blocks
    };
    for (i, &(next_x, next_y)) in tiles.iter().enumerate() {
        if found.blocked {
            break;
        }
        if ray.step != 0.0 {
            let count = X87::load_double(f64::from(u32::try_from(i + 1).expect("a short line")));
            height = (count * ray.step + ray.start).store();
        }
        if (next_x - x).abs() == 1 && (next_y - y).abs() == 1 {
            let lower = (X87::load(height) - X87::load(ray.step) * HALF).store();
            if ask((next_x, y), lower, &mut found) && ask((x, next_y), lower, &mut found) {
                found.blocked = true;
                x = next_x;
                continue;
            }
        }
        found.blocked = ask((next_x, next_y), height, &mut found);
        (x, y) = (next_x, next_y);
    }
    if !found.blocked
        && (to.0 - x).abs() == 1
        && (to.1 - y).abs() == 1
        && ask((to.0, y), height, &mut found)
        && ask((x, to.1), height, &mut found)
    {
        found.blocked = true;
        x = to.0;
    }
    found.tile = (x, y);
    assert!(tiles.len() <= LINE_MAX, "a line on the map");
    assert!(found.blocked || found.tile == from || !tiles.is_empty(), "a walk moves on tiles");
    found
}

/// `GETransformation::Apply` (`lle` 10004ab4) with one point as source and target: each row
/// reads the coordinates the rows before it stored. Only the height is wanted.
fn applied_in_place(m: &Rows, v: [f32; 3]) -> f32 {
    let x =
        (X87::load(v[2]) * m[2] + X87::load(v[1]) * m[1] + X87::load(v[0]) * m[0] + m[3]).store();
    let y = (X87::load(x) * m[4] + X87::load(v[2]) * m[6] + X87::load(v[1]) * m[5] + m[7]).store();
    let z = (X87::load(x) * m[8] + X87::load(v[2]) * m[10] + X87::load(y) * m[9] + m[11]).store();
    assert!(x.is_finite() && y.is_finite(), "a finite point");
    assert!(z.is_finite(), "a finite height");
    z
}

/// A tile of the map as signed coordinates.
fn signed((x, y): (u32, u32)) -> (i32, i32) {
    let tile = (i32::try_from(x).expect("a map tile"), i32::try_from(y).expect("a map tile"));
    assert!(tile.0 >= 0 && tile.1 >= 0, "a map tile");
    tile
}

impl World<'_> {
    /// The greatest corner of `unit`'s model box at its frame (`graphic+0x234 + 4·animation`,
    /// `+0x110 + 0x24·frame + 0xc`), or where the file stores none (a legacy model before
    /// subversion 3, whose loader skips `GEBoundingBox::Load` at 1002e67b's legacy twin) the
    /// default box's, `GEBoundingBox::GEBoundingBox()` (`Low-Level Engine.dll` 10003990: from
    /// `(0, 0, 0)` to `(1, 1, 1)`); `None` without the model.
    fn box_top(&self, unit: &Unit) -> Option<[f32; 3]> {
        let (table, graphic, _) = self.graphic_of(unit)?;
        let model = table.model(graphic, crate::models::model_animation(unit))?;
        let frame = u32::from(unit.frame).min(model.frames - 1);
        let top = model.bounds(frame).map_or([1.0; 3], |[_, max]| max);
        assert!(frame < model.frames, "a frame of the model");
        assert!(top.iter().all(|v| !v.is_nan()), "a box");
        Some(top)
    }

    /// `height` times `unit`'s stats' scale, then times its hit points over its maximum while
    /// it is not finished (`fild`, `fidiv`), on the stack.
    fn scaled_height(&self, unit: &Unit, height: f32) -> X87 {
        let class = self.class_of(unit);
        let mut scaled = X87::load(height) * class.model_scale;
        if unit.foundation {
            let share = X87::load_double(f64::from(unit.hit_points))
                / X87::load_double(f64::from(class.hit_points));
            scaled = scaled * share;
        }
        assert!(class.hit_points > 0 || !unit.foundation, "a maximum to divide by");
        assert!(!scaled.double().is_nan(), "a height");
        scaled
    }

    /// The wall on tile `(x, y)` a line of fire meets (`00637c09`'s walk of the tile's list,
    /// newest first): the first wall that does not let nothing by.
    fn wall_on(&self, (x, y): (u32, u32)) -> Option<u32> {
        let wall = self.newest_listed_on((x, y), &mut |at| {
            let unit = &self.units[crate::map::index(at)];
            self.rules.catalog.in_set(WALL_SET, unit.class) && !self.lets_nothing_by(at)
        });
        assert!(wall.is_none_or(|w| w < self.unit_count), "a unit of the world");
        wall
    }

    /// Unit `index`'s slot `+0x48` with no mover (`RefusesPassage_005ec317` answering that it
    /// lets it by): a gate part with hit points as its door lets nothing by
    /// (`World::door_lets_through`), any other unit when its class does not block, it is a
    /// foundation still to begin, or it has no hit points.
    fn lets_nothing_by(&self, index: u32) -> bool {
        self.lets_by(index, None)
    }

    /// Unit `index`'s slot `+0x48` for `mover` (`RefusesPassage_005ec317`): as
    /// [`World::lets_nothing_by`], a gate part asking its door about the mover.
    ///
    /// A simple object answers by its own slot 18 (006167c7): one of unit class 1, a resource,
    /// still refuses at no hit points (an iron mine once struck), and a tree lets by a mover that
    /// passes trees.
    pub(crate) fn lets_by(&self, index: u32, mover: Option<&Unit>) -> bool {
        let unit = self.units[crate::map::index(index)];
        let class = self.class_of(&unit);
        if class.unit_class == crate::behavior::gates::GATE_CLASS && unit.hit_points > 0 {
            return self.door_lets_through(index, mover);
        }
        if !crate::units::is_complex(class, unit.class) {
            return match mover {
                Some(mover) => self.lets_pass(&unit, mover),
                None => !class.blocks || (unit.hit_points == 0 && class.unit_class != 1),
            };
        }
        let lets = !class.blocks || (unit.foundation && !unit.begun) || unit.hit_points == 0;
        assert!(class.blocks || lets, "a class that does not block lets it by");
        assert!(unit.hit_points > 0 || lets, "a wall at no hit points lets it by");
        lets
    }

    /// `TileBlocksLineOfFire_00637c09`: whether tile `tile` rises above `ray` (`melee`: only
    /// with a wall, which adds 1.0), and the wall it holds.
    pub(crate) fn tile_blocks(
        &self,
        tile: (i32, i32),
        ray: f32,
        melee: bool,
    ) -> (bool, Option<u32>) {
        let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else {
            return (false, None);
        };
        if x >= self.map.side() || y >= self.map.side() {
            return (false, None);
        }
        let lowest = self.map.lowest(x, y);
        let wall = self.wall_on((x, y));
        let height = match wall {
            None => lowest,
            Some(_) if melee => (X87::load(lowest) + WALL_HEIGHT).store(),
            Some(at) => {
                let unit = self.units[crate::map::index(at)];
                let gate = self.class_of(&unit).unit_class == crate::behavior::gates::GATE_CLASS;
                let top = if gate {
                    GATE_HEIGHT
                } else {
                    let corner = self.box_top(&unit).unwrap_or([0.0; 3]);
                    apply(&self.placement(&unit), corner, true)[2]
                };
                (self.scaled_height(&unit, top) + lowest).store()
            }
        };
        let blocks = (!melee || wall.is_some()) && height > ray;
        assert!(height.is_finite(), "a height");
        assert!(!melee || wall.is_some() || !blocks, "only a wall blocks a melee test");
        (blocks, wall)
    }

    /// `IsLineOfFireClearToLocation_00637d65` from unit `unit`'s tile to tile `to`.
    pub(crate) fn ground_line_of_fire(&self, unit: &Unit, to: (u32, u32)) -> Walk {
        let side = self.map.side();
        let from = self.anchor(unit);
        let off = |(x, y): (u32, u32)| x >= side || y >= side;
        if off(from) || off(to) {
            return Walk::UNTESTED;
        }
        let found = self.walls_between(signed(from), signed(to));
        assert!(side <= 512, "a map's side");
        assert!(!found.blocked || found.tile != signed(from), "a block on the way");
        found
    }

    /// `IsLineOfFireClearToLocation_00637d65` from tile `from` to tile `to`, at `from`'s lowest
    /// corner: the walk's result, not blocked when either end is off the map.
    pub(crate) fn walls_between(&self, from: (i32, i32), to: (i32, i32)) -> Walk {
        let clear = Walk::UNTESTED;
        // Off the map is off its diamond, not only off the grid: the original looks both tiles up
        // in the map's table (`+0x1816d4`), which holds nothing for the grid's corners.
        if self.map_tile(from).is_none() || self.map_tile(to).is_none() {
            return clear;
        }
        let at = (from.0.unsigned_abs(), from.1.unsigned_abs());
        let ray = Ray { start: self.map.lowest(at.0, at.1), step: 0.0 };
        let mut tiles = [(0i32, 0i32); LINE_MAX];
        let count = tile_line(from, to, false, true, &mut tiles);
        let tiles = &tiles[..crate::map::index(count)];
        let found =
            walk(from, to, tiles, ray, &mut |tile, height| self.tile_blocks(tile, height, true));
        assert!(count as usize <= LINE_MAX, "a bounded line");
        assert!(ray.step == 0.0, "a level ray");
        found
    }

    /// `FindLineOfFireBlocker_00637f5a` from unit `unit` to unit `target`; `None` without the
    /// models.
    pub(crate) fn line_of_fire(&self, unit: &Unit, target: &Unit) -> Option<Walk> {
        self.models?;
        let class = self.class_of(unit);
        let clear = Walk::UNTESTED;
        let side = self.map.side();
        let (from, to) = (self.anchor(unit), self.anchor(target));
        if from.0 >= side || from.1 >= side || to.0 >= side || to.1 >= side {
            return Some(clear); // Off the map, as no attacker or target is **[port]**.
        }
        let (start, end) = (signed(from), signed(to));
        let apart = (start.0 - end.0).abs() + (start.1 - end.1).abs();
        if self.rules.catalog.in_set(EXEMPT_SET, unit.class) || apart <= 1 {
            return Some(clear);
        }
        if target.hit_points == 0 {
            return Some(clear);
        }
        let mut tiles = [(0i32, 0i32); LINE_MAX];
        let count = tile_line(start, end, false, true, &mut tiles);
        let tiles = &tiles[..crate::map::index(count)];
        let melee = class.melee;
        let ray = if melee {
            Ray { start: unit.z, step: 0.0 }
        } else {
            let start = self.fire_height(unit);
            Ray { start, step: self.fire_step(target, start, count) }
        };
        let found =
            walk(start, end, tiles, ray, &mut |tile, height| self.tile_blocks(tile, height, melee));
        assert!(count as usize <= LINE_MAX, "a bounded line");
        assert!(ray.start.is_finite() && ray.step.is_finite(), "a finite ray");
        Some(found)
    }

    /// The ray's rise per tile toward `target` from `start` over `count` listed tiles
    /// (`00637f5a`): its box's top scaled, plus its height, less the start, over `count + 1`,
    /// stored; 0 with no tile listed or no model.
    fn fire_step(&self, target: &Unit, start: f32, count: u32) -> f32 {
        let Some(top) = self.box_top(target) else { return 0.0 };
        if count == 0 {
            return 0.0;
        }
        let end = self.scaled_height(target, top[2]) + target.z;
        let step = ((end - start) / X87::load_double(f64::from(count + 1))).store();
        assert!(step.is_finite(), "a finite step");
        assert!(count as usize <= LINE_MAX, "a bounded line");
        step
    }

    /// Where `00637f5a`'s ranged ray starts for `unit`: the height of its weapon mount through
    /// its scaled transformation, or of its model box's top halved, when its animation has
    /// mounts; its own height otherwise.
    fn fire_height(&self, unit: &Unit) -> f32 {
        let Some((table, graphic, _)) = self.graphic_of(unit) else { return unit.z };
        let animation = crate::models::model_animation(unit);
        let mounts = table.mount_count(graphic, animation);
        if mounts == 0 {
            return unit.z;
        }
        let placed = self.placement(unit);
        // The body's own (`+0x174`, loaded at 0063801d), not its stats'.
        let scale = unit.scale;
        let mut scaled = placed;
        for k in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
            scaled[k] = (X87::load(scaled[k]) * scale).store();
        }
        let (which, frame) = (u32::from(unit.weapon_mount), u32::from(unit.frame));
        let turn = table.mount_entry(graphic, animation, which).and_then(|mount| {
            let turrets = self.turrets_of(unit);
            if turrets.is_empty() {
                return None;
            }
            let turret = table.turret_of(graphic, animation, &mount);
            let angle = turret.and_then(|t| unit.turret_angles.get(crate::map::index(t)));
            Some(angle.map_or(IDENTITY, |a| crate::models::oriented(*a, 0.0, 0.0, [0.0; 3])))
        });
        let mounted = table.mount_turned(graphic, animation, which, frame, turn.as_ref());
        let height = match mounted {
            Some(point) => apply(&scaled, point, true)[2],
            None => {
                let top = self.box_top(unit).unwrap_or([0.0; 3]);
                let halved = [top[0], top[1], (X87::load(top[2]) * HALF).store()];
                applied_in_place(&placed, halved)
            }
        };
        assert!(height.is_finite(), "a finite height");
        assert!(mounts > 0, "an animation with mounts");
        height
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ranged ray starts at the height of the weapon mount at the body's own scale
    /// (`+0x174`), not its class's (`+0x98` of its stats): half a tile up a model three times
    /// its size is 1.5 above the unit, whose class is drawn at its own size.
    #[test]
    fn the_ray_starts_at_the_bodys_own_scale() {
        use crate::models::{ANIMATIONS, DEPTH_MAX, Graphic, Mount, Table};
        let file = crate::behavior::moving_spot::tests::tagged(&[[0.0, 0.0, 0.5]]);
        let models = [model::Model::parse(&file).unwrap().0];
        let graphics = [Graphic {
            base: 0,
            animations: [0; ANIMATIONS],
            mounts: [(0, 1); ANIMATIONS],
            ..Graphic::default()
        }];
        let mounts = [Mount { path: [0; DEPTH_MAX], depth: 0, tag: 0 }];
        let table = Table::new(&models, &graphics, &mounts);
        let mut fixture = crate::world::tests::Fixture::sized(32);
        (fixture.classes[1].graphic, fixture.classes[1].model_scale) = (0, 1.0);
        let mut world = fixture.world(7);
        world.set_models(&table);
        let archer = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let mut unit = *world.unit(archer).unwrap();
        assert_eq!(world.fire_height(&unit).to_bits(), (unit.z + 0.5).to_bits(), "its class's");
        unit.scale = 3.0;
        assert_eq!(world.fire_height(&unit).to_bits(), (unit.z + 1.5).to_bits(), "its own");
    }

    /// A test that blocks the tiles of `walls` above height `limit`.
    fn blocking<'w>(
        walls: &'w [(i32, i32)],
        limit: f32,
        asked: &'w mut [((i32, i32), f32)],
        count: &'w mut usize,
    ) -> impl FnMut((i32, i32), f32) -> (bool, Option<u32>) + 'w {
        move |tile, height| {
            asked[*count] = (tile, height);
            *count += 1;
            let wall = walls.iter().position(|w| *w == tile);
            let found = wall.map(|w| u32::try_from(w).unwrap());
            (wall.is_some() && limit > height, found)
        }
    }

    /// A straight walk tests each listed tile at its height, `(i + 1)·step + start`, stops at
    /// the first that blocks and reports its tile and wall (`00637f5a`'s loop).
    #[test]
    fn a_straight_walk_stops_at_the_first_block() {
        let tiles = [(1, 0), (2, 0), (3, 0)];
        let (mut asked, mut count) = ([((0, 0), 0.0f32); 8], 0usize);
        let walls = [(2, 0)];
        let ray = Ray { start: 1.0, step: 0.25 };
        let found =
            walk((0, 0), (4, 0), &tiles, ray, &mut blocking(&walls, 1.6, &mut asked, &mut count));
        assert_eq!(found, Walk { blocked: true, tile: (2, 0), blocker: Some(0), tested: true });
        assert_eq!(asked[..count], [((1, 0), 1.25), ((2, 0), 1.5)]);
        // Higher, the ray passes the wall and reaches the last listed tile.
        let (mut asked, mut count) = ([((0, 0), 0.0f32); 8], 0usize);
        let ray = Ray { start: 2.0, step: 0.0 };
        let found =
            walk((0, 0), (4, 0), &tiles, ray, &mut blocking(&walls, 1.6, &mut asked, &mut count));
        assert_eq!(found, Walk { blocked: false, tile: (3, 0), blocker: None, tested: true });
        assert_eq!(count, 3);
    }

    /// A diagonal step is blocked only by both corner tiles, each tested half a step lower;
    /// with one corner clear the tile itself is tested; the last step onto the end tile is
    /// tested by its corners at the last height, and the end tile never.
    #[test]
    fn a_diagonal_step_needs_both_corners() {
        let tiles = [(1, 1)];
        let ray = Ray { start: 1.0, step: 0.5 };
        let (mut asked, mut count) = ([((0, 0), 0.0f32); 8], 0usize);
        let walls = [(1, 0), (0, 1)];
        let found =
            walk((0, 0), (2, 2), &tiles, ray, &mut blocking(&walls, 9.0, &mut asked, &mut count));
        assert_eq!(found, Walk { blocked: true, tile: (1, 0), blocker: Some(1), tested: true });
        assert_eq!(asked[..count], [((1, 0), 1.25), ((0, 1), 1.25)]);
        let (mut asked, mut count) = ([((0, 0), 0.0f32); 8], 0usize);
        let walls = [(1, 0)];
        let found =
            walk((0, 0), (2, 2), &tiles, ray, &mut blocking(&walls, 9.0, &mut asked, &mut count));
        assert!(!found.blocked);
        assert_eq!(found.tile, (1, 1));
        assert_eq!(asked[..count], [((1, 0), 1.25), ((0, 1), 1.25), ((1, 1), 1.5), ((2, 1), 1.5)]);
        // Both corners of the last step block: the walk ends blocked on the end's column.
        let (mut asked, mut count) = ([((0, 0), 0.0f32); 8], 0usize);
        let walls = [(2, 1), (1, 2)];
        let found =
            walk((0, 0), (2, 2), &tiles, ray, &mut blocking(&walls, 9.0, &mut asked, &mut count));
        assert_eq!(found, Walk { blocked: true, tile: (2, 1), blocker: Some(1), tested: true });
        assert!(asked[..count].iter().all(|(t, _)| *t != (2, 2)), "never the end tile");
    }

    /// The in-place transformation reads the rows already written: with a turn of a quarter,
    /// the height row sees the new x.
    #[test]
    fn the_point_is_transformed_in_place() {
        let rows = [0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0];
        // x' = -y = -2; y' = x'·1 = -2; z' = x'·1 + z = -2 + 3 = 1.
        assert_eq!(applied_in_place(&rows, [1.0, 2.0, 3.0]), 1.0);
        assert_eq!(apply(&rows, [1.0, 2.0, 3.0], true)[2], 4.0);
    }

    /// A tile with a wall blocks a melee ray below the ground plus 1.0, a bare tile never does
    /// in a melee test, and a ranged test is blocked by the bare ground above it
    /// (`00637c09`).
    #[test]
    fn walls_and_ground_block_by_mode() {
        let mut fixture = crate::world::tests::Fixture::new();
        // A wall piece (class 5): a building that blocks, in the walls' set.
        let wall = crate::classes::Class {
            present: true,
            hit_points: 100,
            blocks: true,
            tile_size: 1,
            passes: [true; crate::map::TILE_CLASS_COUNT],
            ..crate::classes::Class::default()
        };
        fixture.classes.push(wall);
        fixture.sets = [[0u64; crate::effects::SET_WORDS]; 10].to_vec();
        fixture.sets[9][0] = 1 << 5;
        let mut world = fixture.world(3);
        world.spawn(0, 5, 4.5, 4.5, None).unwrap();
        world.count_blockers();
        let (blocks, wall) = world.tile_blocks((4, 4), 0.9, true);
        assert!(blocks);
        assert!(wall.is_some());
        assert_eq!(world.tile_blocks((4, 4), 1.0, true), (false, wall));
        assert_eq!(world.tile_blocks((3, 3), -1.0, true), (false, None));
        assert_eq!(world.tile_blocks((3, 3), -1.0, false), (true, None));
        assert_eq!(world.tile_blocks((-1, 3), -1.0, false), (false, None));
        let unit = Unit { x: 3.5, y: 3.5, ..Unit::default() };
        assert!(world.ground_line_of_fire(&unit, (7, 7)).blocked);
        assert!(!world.ground_line_of_fire(&unit, (7, 3)).blocked);
        // A building fires from the tile it keeps, its low corner (00637d65 reads `+0x1c`): one
        // of three tiles about (4, 4) looks along the row of (3, 3), past a wall its middle's
        // line would miss.
        world.spawn(0, 5, 4.5, 3.5, None).unwrap();
        world.count_blockers();
        let tower = Unit { x: 4.5, y: 4.5, class: 4, ..Unit::default() };
        assert_eq!((tower.tile(), world.anchor(&tower)), ((4, 4), (3, 3)));
        let found = world.ground_line_of_fire(&tower, (7, 3));
        assert!(found.blocked, "{found:?}");
        assert_eq!(found.tile, (4, 3), "the wall beside its corner");
    }
}

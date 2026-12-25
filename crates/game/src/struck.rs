//! ProjectileHitUnit with the models (`FindReplacementTargetNearOldTarget_0061f6a4`,
//! `notes/combat.md` 2.5.3): the unit a ballistic projectile's physical model meets this
//! update, its goal's target first, then the units of its region cell.
//!
//! The projectile is a physical model of its own: its class's model (animation 0, frame 0
//! **[port: the projectile's animation is not kept]**) at its place, turned by its yaw and the
//! pitch of its velocity (`EEPMProjectile::UpdateMovement` 00550695), scaled by its stats'
//! scale. Its last step is a line from where it is back to where it was, used when it is longer
//! than that scale.
//!
//! 1. The target of its attack goal, when it has a model and stands within the sum of the two
//!    stats' scales of the projectile (`GETransformation::DistanceSquaredTo` against the sum
//!    squared on the stack): struck when the models meet (`crate::physical::intersects`).
//! 2. Otherwise the units of the region cell (`crate::regions`) under the projectile's tile, in
//!    the order they entered it: a targetable class (`IsTargetableClass_00631a09`), not the
//!    launcher, with a model. A wall (`class+0x612`) that does not let the projectile through
//!    (its slot `+0x48`, `RefusesPassage_005ec317` with the projectile as the mover) is tested
//!    when its chain's head is the goal's target's (`+0x1cc`, `crate::chains`), or the launcher
//!    is not shooting high; any other unit when it is another player's at war with the
//!    projectile's owner, alive, not a projectile, not a building unless the projectile is a
//!    bomb, and not object 315. The first unit struck ends the walk: the loop's back edge
//!    (0061fbec) returns to 0061f93b, which leaves once a unit is held.
//!
//! The scale of a unit is its body's own (`+0x174`, [`crate::units::Unit::scale`]: its class's
//! unless a trigger or a carrier airplane's height changed it), its height times its hit
//! points over its maximum (at least 0.1, and none at 0) while it is not finished; the test
//! runs to the triangles (detail 2) for a stats' scale of 1.5 or more. A struck unit whose object
//! is in unit set 42 puts the launcher in high mode (`+0x342`) unless it is the goal's target
//! (0061fc10 leaves out the unit at `goal+0x30`).

use crate::ballistic::BOMB_KIND;
use crate::physical::{Body, Line, distance_squared, intersects};
use crate::scalar::X87;
use crate::shots::GROUND;
use crate::units::Unit;
use crate::world::World;

/// The scale from which the test reaches the triangles (`DAT_008320a0`).
const DETAILED_SCALE: f32 = 1.5;
/// The least share of its hit points an unfinished unit's height is scaled by
/// (`DAT_008320a4`).
const SHARE_MIN: f32 = 0.1;
/// The unit set whose members struck in passing put a launcher in high mode.
const HIGH_SET: i32 = 42;
/// The unit classes a thrown projectile passes through (`0061f6a4`: 2, 0x13, 0x18, 0x1d).
const PASSED_KINDS: [i32; 4] = [2, 19, 24, 29];
/// The object no projectile strikes in passing (`class+0x4b8 != 0x13b`).
pub(crate) const UNSTRUCK_OBJECT: u16 = 315;
/// The projectiles' unit classes, never a target (`IsTargetableClass_00631a09`).
const UNTARGETABLE_KINDS: [i32; 4] = [9, 11, 12, 20];
/// The objects never a target (`IsTargetableClass_00631a09`).
const UNTARGETABLE_OBJECTS: [u16; 7] = [0xb6, 0x104, 0x148, 0x16e, 0x1dc, 0x1dd, 0x294];

const _: () = assert!(DETAILED_SCALE > 1.0 && SHARE_MIN > 0.0);

/// `IsTargetableClass_00631a09`: not a projectile's unit class, and not one of the objects
/// that are never targets.
pub(crate) fn targetable(unit_class: i32, object: u16) -> bool {
    let targetable =
        !UNTARGETABLE_KINDS.contains(&unit_class) && !UNTARGETABLE_OBJECTS.contains(&object);
    assert!(!targetable || object != 0x294, "the list is read");
    assert!(UNTARGETABLE_OBJECTS.len() == 7);
    targetable
}

/// The step from `previous` to `position` as the hit test's line, for a projectile that moved
/// further than its own scale `own`; `None` for a shorter one, tested where it stands.
fn step_line(position: [f32; 3], previous: [f32; 3], own: f32) -> Option<Line> {
    let step = [0, 1, 2].map(|k| (X87::load(previous[k]) - position[k]).store());
    let squared =
        X87::load(step[0]) * step[0] + X87::load(step[1]) * step[1] + X87::load(step[2]) * step[2];
    assert!(own.is_finite(), "a scale");
    assert!(position.iter().all(|v| v.is_finite()), "a placed projectile");
    (squared > X87::load(own) * own).then_some(Line { start: position, direction: step })
}

impl World<'_> {
    /// Whether units of `class` can be damaged at all (class slot 26, `vtable+0x68`, 00605664 for
    /// every class): not the scenario flares, dbunitset 138 (`class+0x626`), the hidden camera
    /// object 359 among them. Nor a class of no combat type **[port]**: in the game's data only
    /// the projectiles' own and the world's goods have none.
    pub(crate) fn damageable(&self, class: u16) -> bool {
        let flare = self.rules.catalog.in_set(crate::conversion::FLARE_SET, class);
        let fights = self.rules.classes[usize::from(class)].combat_type.is_some();
        assert!(self.rules.classes.len() <= crate::classes::CLASS_COUNT_MAX, "a class table");
        fights && !flare
    }

    /// The projectile of shot `at` as a physical model, its transformation `rows`; `None`
    /// without the models or a model for its class.
    fn projectile_body(&self, at: usize, rows: &crate::turrets::Rows) -> Option<Body<'_>> {
        let table = self.models?;
        let shot = self.shots[at];
        let class = self.kind(shot.source.owner, self.projectile_class(&shot));
        let rows = *rows;
        // The animation its `InitializeUnit` starts, at its first frame, which it never steps
        // (`crate::factory::PROJECTILE_ANIMATION`).
        let place = crate::factory::PROJECTILE_ANIMATION;
        let animation = crate::animation::GRAPHIC_INDEX[usize::from(place)];
        let made = usize::try_from(shot.made_graphic).ok().filter(|graphic| *graphic > 0);
        let own = made.and_then(|graphic| self.rules.catalog.graphics.get(graphic));
        let (graphic, animations) = match own {
            Some(animations) => (shot.made_graphic, animations),
            None => (class.graphic, &class.animations),
        };
        let frame = u32::from(animations[usize::from(place)].start);
        let body = table.body(graphic, (animation, frame), rows, class.model_scale);
        assert!(rows.iter().all(|v| v.is_finite()), "a placed projectile");
        assert!(body.is_none_or(|b| b.scale == class.model_scale));
        body
    }

    /// `unit`'s scales for the test, `None` for an unfinished unit at 0 hit points.
    fn struck_scales(&self, unit: &Unit) -> Option<[f32; 3]> {
        let class = self.class_of(unit);
        // The body's own scale (`+0x174`, 0061f6a4's `piVar8[0x5d]`), not the stats'; a Farm's
        // is its footprint.
        let scale = self.farm_body_scale(unit).unwrap_or(unit.scale);
        if !unit.foundation {
            return Some([scale; 3]);
        }
        let share = X87::load_double(f64::from(unit.hit_points))
            / X87::load_double(f64::from(class.hit_points.max(1)));
        if share == 0.0 {
            return None;
        }
        let share = if share < SHARE_MIN { X87::load(SHARE_MIN) } else { share };
        let height = (share * scale).store();
        assert!(height <= scale || share > 1.0, "a share at most whole");
        Some([scale, scale, height])
    }

    /// Whether the projectile `body` (with its step `line`) meets `unit`'s model.
    pub(crate) fn meets(&self, body: &Body<'_>, line: Option<&Line>, unit: &Unit) -> bool {
        let detail = if self.class_of(unit).model_scale >= DETAILED_SCALE { 2 } else { 1 };
        let Some(scale) = self.struck_scales(unit) else { return false };
        // A Farm's body is its effect's mesh, at its footprint's size.
        if let Some(mesh) = self.farm_mesh(unit) {
            let target = (&mesh.model(), &self.placement(unit), 0);
            return intersects(body, target, line, detail, scale);
        }
        let Some(target) = self.body_of(unit) else { return false };
        let frame = target.frame;
        let hit = intersects(body, (&target.model, &target.transform, frame), line, detail, scale);
        assert!(detail == 1 || detail == 2, "the two details");
        hit
    }

    /// `FindReplacementTargetNearOldTarget_0061f6a4` for shot `at` (the module's notes), the
    /// projectile at `rows` and before its move at `previous`: the slot of the unit struck,
    /// which becomes the shot's target; `None` when none is, or without the models
    /// (`Some(None)` means the models answered none).
    pub(crate) fn struck_unit(
        &mut self,
        at: usize,
        rows: &crate::turrets::Rows,
        previous: [f32; 3],
    ) -> Option<Option<u32>> {
        assert!(at < self.shot_count, "a shot in flight");
        let shot = self.shots[at];
        let body = self.projectile_body(at, rows)?;
        let own = body.scale;
        let position = [rows[3], rows[7], rows[11]];
        let line = step_line(position, previous, own);
        let goal = self.index_of(shot.target).filter(|_| shot.target != GROUND);
        if let Some(target) = goal {
            // Read in place: every step of every shot in flight tests its target.
            let unit = &self.units()[crate::map::index(target)];
            let stats = self.class_of(unit).model_scale;
            let reach = X87::load(own) + stats;
            // Off the map (its place (−10000, −10000), aboard a transport) it is near nothing.
            let near =
                !unit.held && distance_squared(position, [unit.x, unit.y, unit.z]) <= reach * reach;
            if near && self.meets(&body, line.as_ref(), unit) {
                self.launcher_goes_high(&shot, target);
                return Some(Some(target));
            }
        }
        let found = self.struck_in_cell(&shot, &body, line.as_ref(), goal);
        if let Some(index) = found {
            self.launcher_goes_high(&shot, index);
            self.shots[at].target = self.units()[crate::map::index(index)].id;
        }
        assert!(found.is_none_or(|i| i < self.unit_count), "a slot");
        Some(found)
    }

    /// Whether shot `at`, stepping as in [`World::struck_unit`], strikes the unit its goal still
    /// names though that was made anew this tick (upgraded, converted or given away). The old one
    /// is dead but stands where it was until the tick's end, and 0061f6a4 asks its goal's
    /// target neither whether it lives nor for hit points once it is finished: the
    /// projectile ends on it, and wounds nobody by it.
    pub(crate) fn strikes_replaced(
        &self,
        at: usize,
        rows: &crate::turrets::Rows,
        previous: [f32; 3],
    ) -> bool {
        assert!(at < self.shot_count, "a shot in flight");
        let shot = self.shots[at];
        if shot.target == GROUND || self.index_of(shot.target).is_some() {
            return false;
        }
        let Some(mut old) = self.unit_or_replaced(shot.target).filter(|old| !old.held) else {
            return false;
        };
        // The unit standing there has its new class's scale already.
        old.scale = self.class_of(&old).model_scale;
        let position = [rows[3], rows[7], rows[11]];
        let Some(body) = self.projectile_body(at, rows) else {
            // Without the models, the stand-in [`World::crossed_unit`] uses.
            let own = self.kind(shot.source.owner, self.projectile_class(&shot)).model_scale;
            return self.strikes((previous, position), &old, own);
        };
        let reach = X87::load(body.scale) + self.class_of(&old).model_scale;
        let near = distance_squared(position, [old.x, old.y, old.z]) <= reach * reach;
        let line = step_line(position, previous, body.scale);
        assert!(position.iter().all(|v| v.is_finite()), "a placed projectile");
        near && self.meets(&body, line.as_ref(), &old)
    }

    /// The unit `id` is rebuilt as another, or was before, in high mode or not (`high`): the
    /// projectiles it launched hold the old unit (`+0x1e0`, a counted reference), whose high mode
    /// (`+0x342`) 0061f6a4 goes on asking and setting.
    pub(crate) fn launcher_leaves(&mut self, id: u32, high: bool) {
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
        assert!(id != GROUND, "a unit's id");
        for shot in &mut self.shots[..self.shot_count] {
            if shot.source.id == id {
                shot.source.gone_high = high;
            }
        }
    }

    /// Whether the launcher of `shot` shoots high (0061f6a4: its stats' `+0x15c` and its own
    /// `+0x342`), one rebuilt since as the projectile's reference still has it. A deleted unit
    /// keeps its slot, its id and its mode.
    fn launcher_shoots_high(&self, shot: &crate::shots::Shot) -> bool {
        let source = shot.source;
        assert!(usize::from(source.class) < self.rules.classes.len(), "a class of the rules");
        let (high, class) = match self.unit(source.id) {
            Some(launcher) => (launcher.high, self.class_of(launcher)),
            None => (source.gone_high, self.kind(source.owner, source.class)),
        };
        assert!(shot.target == GROUND || shot.activation != 0, "a shot in flight");
        high && class.shoots_high
    }

    /// The search's end (0061fbfd to 0061fc44): the launcher of `shot`, still in the game or
    /// not, with an attack goal behind the shot, goes into high mode when the unit struck, `index`,
    /// is of unit set 42 and not the goal's target (0061fc10: `goal+0x30` is the unit itself,
    /// whose own `+0x30` is itself too).
    fn launcher_goes_high(&mut self, shot: &crate::shots::Shot, index: u32) {
        let struck = &self.units()[crate::map::index(index)];
        let (class, aimed_at) = (struck.class, struck.id == shot.target);
        let passing = shot.target != GROUND && !aimed_at;
        let launcher = self.index_of(shot.source.id).filter(|_| passing);
        if passing && self.rules.catalog.in_set(HIGH_SET, class) {
            match launcher {
                Some(launcher) => self.unit_mut(launcher).high = true,
                // The old unit its projectiles still hold.
                None => self.launcher_leaves(shot.source.id, true),
            }
        }
        assert!(index < self.unit_count, "a unit struck");
    }

    /// Step 2 of the search: the first unit of the projectile's region cell the test accepts
    /// (0061f93b leaves the walk as soon as one was struck).
    fn struck_in_cell(
        &self,
        shot: &crate::shots::Shot,
        body: &Body<'_>,
        line: Option<&Line>,
        goal: Option<u32>,
    ) -> Option<u32> {
        // The projectile's own tile (`+0x1c`, `+0x20`, 0061f8dc): off the map, the nearest.
        let tile = self.shot_tile(shot);
        let side = crate::regions::REGION_TILES;
        // The cell's units in the order they entered it (`crate::region_cells`).
        let cell = crate::region_cells::Cells::at(tile.0 / side, tile.1 / side)?;
        let bomb =
            self.kind(shot.source.owner, self.projectile_class(shot)).unit_class == BOMB_KIND;
        let high = self.launcher_shoots_high(shot);
        let mut next = self.region_cells.first(cell);
        let mut walked = 0u32;
        while next != crate::region_cells::NONE {
            let index = self.region_cells.slot(next);
            next = self.region_cells.next(next);
            walked += 1;
            let unit = &self.units[crate::map::index(index)];
            let class = self.class_of(unit);
            if !targetable(class.unit_class, unit.class) || unit.id == shot.source.id {
                continue;
            }
            let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class);
            let tested = if wall {
                let same_chain = goal.is_some_and(|g| self.chain_head(g) == self.chain_head(index));
                !self.lets_projectile_through(index, shot) && (same_chain || !high)
            } else {
                let projectile = matches!(class.unit_class, 9 | 11 | 12 | 20);
                let passed = !bomb && PASSED_KINDS.contains(&class.unit_class);
                unit.owner != shot.source.owner
                    && self.at_war(shot.source.owner, unit.owner)
                    && unit.hit_points > 0
                    && !projectile
                    && !passed
                    && unit.class != UNSTRUCK_OBJECT
            };
            if tested && self.meets(body, line, unit) {
                assert!(index < self.unit_count, "a unit of the table");
                return Some(index);
            }
        }
        assert!(walked <= self.unit_count, "a chain is no longer than the table");
        None
    }

    /// Whether wall `index` lets shot `shot`'s projectile through (its slot `+0x48`,
    /// `EEComplexUnit::RefusesPassage_005ec317` answering 1, with the projectile, its owner the
    /// launcher's and its class the projectile's, as the mover): a gate part with hit points as
    /// it lets a mover through (`World::door_lets_through`); any other wall when its class does
    /// not block (`class+0x600`), when it is a foundation still to begin (slot `+0x58`,
    /// `+0x345`), or at no hit points.
    fn lets_projectile_through(&self, index: u32, shot: &crate::shots::Shot) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        if class.unit_class == crate::behavior::gates::GATE_CLASS && unit.hit_points > 0 {
            let mover = Unit {
                owner: shot.source.owner,
                class: self.projectile_class(shot),
                ..Unit::default()
            };
            return self.door_lets_through(index, Some(&mover));
        }
        let lets = !class.blocks || (unit.foundation && !unit.begun) || unit.hit_points == 0;
        assert!(unit.hit_points > 0 || lets, "a wall at no hit points lets anything by");
        assert!(class.blocks || lets, "a class that does not block lets it by");
        lets
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;

    /// A unit of set 42 struck on the way to another puts the launcher in high mode (0061fbfd to
    /// 0061fc44); the shot's own target does not (0061fc10), nor a unit outside the set, nor a
    /// shot at the ground, whose projectile has no attack goal. NeoEE (two armies, seed 9)
    /// set it once in 5,654 ticks, for a tower's shot at a gun stopped by the tower beside it
    /// (tick 5018); a gun whose shell struck the tower it aimed at (tick 5318) then reloaded in
    /// 12,000 ms, not 18,000.
    #[test]
    fn a_struck_wall_sends_the_next_shots_high() {
        let mut fixture = Fixture::new();
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 43];
        fixture.sets[42][0] = 1 << 4;
        let mut world = fixture.world(5);
        let archer = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let wall = world.spawn(0, 4, 7.5, 6.5, None).unwrap();
        let other = world.spawn(0, 2, 5.5, 4.5, None).unwrap();
        let [at, wall_at, other_at] = [archer, wall, other].map(|id| world.index_of(id).unwrap());
        let shot = |target: u32| crate::shots::Shot {
            source: crate::shots::Source { id: archer, owner: 1, class: 1, ..Default::default() },
            target,
            ..Default::default()
        };
        let mut strikes = |target: u32, struck: u32| {
            world.unit_mut(at).high = false;
            world.launcher_goes_high(&shot(target), struck);
            world.units()[crate::map::index(at)].high
        };
        assert!(!strikes(wall, wall_at), "its own target");
        assert!(strikes(other, wall_at), "another on the way");
        assert!(!strikes(other, other_at), "of no set");
        assert!(!strikes(GROUND, wall_at), "no attack goal");
    }

    /// A projectile goes on asking the unit that launched it whether it shoots high once that unit
    /// is rebuilt as another, whose own mode is off, or deleted (0061f6a4 through `+0x1e0`): the
    /// arrow of an archer upgraded while it flew passed over a wall in NeoEE that the port struck
    /// (a played game of 2026-12-23, tick 45,793). A save made in between keeps it, and a member
    /// of set 42 it strikes puts the unit gone in high mode for its other projectiles.
    #[test]
    fn a_projectile_keeps_its_gone_launchers_high_mode() {
        for (rebuilt, high) in [(true, true), (true, false), (false, true), (false, false)] {
            let mut fixture = Fixture::new();
            fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 43];
            fixture.sets[42][0] = 1 << 4;
            fixture.classes[1].range = 4.0;
            fixture.classes[1].projectile = 3;
            fixture.classes[1].shoots_high = true;
            fixture.classes[3].acceleration = 2.0;
            let mut world = fixture.world(7);
            let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
            let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
            let wall = world.spawn(1, 4, 9.5, 9.5, None).unwrap();
            world.set_war(0, 1, true);
            let [a, t, w] = [archer, target, wall].map(|id| world.index_of(id).unwrap());
            world.strike(a, t);
            world.unit_mut(a).high = high;
            assert_eq!(world.launcher_shoots_high(&world.shots[0]), high, "its own");
            if rebuilt {
                world.added.ticking = true;
                world.rebuild_as_new(a, 0, 1);
                world.unit_mut(a).high = !high;
                world.add_pending_units();
                world.added.ticking = false;
            } else {
                world.unit_mut(a).hit_points = 0;
                world.kill(a);
                world.unit_mut(a).corpse = 0;
                world.delete_queued();
                assert!(world.unit_mut(a).deleted, "gone from the game");
            }
            assert_eq!(world.unit(archer).is_none(), rebuilt, "a rebuilt one's id names nobody");
            assert_eq!(world.launcher_shoots_high(&world.shots[0]), high, "the old unit's");
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap();
            crate::save::load(&mut world, &bytes[..crate::map::index(length)]).unwrap();
            assert_eq!(world.launcher_shoots_high(&world.shots[0]), high, "kept by a save");
            let shot = world.shots[0];
            world.launcher_goes_high(&shot, w);
            assert!(world.launcher_shoots_high(&world.shots[0]), "the wall sent it high");
        }
    }

    /// A shot whose target is its own launcher (an order at itself, or a conversion that made
    /// the shooter its own target) is struck by it all the same, and stays out of high mode as
    /// for any target (0061fc10).
    #[test]
    fn a_launcher_struck_by_its_own_shot_is_no_complaint() {
        let mut fixture = Fixture::new();
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 43];
        fixture.sets[42][0] = 1 << 4;
        let mut world = fixture.world(5);
        let wall = world.spawn(0, 4, 7.5, 6.5, None).unwrap();
        let at = world.index_of(wall).unwrap();
        let shot = crate::shots::Shot {
            source: crate::shots::Source { id: wall, owner: 0, class: 4, ..Default::default() },
            target: wall,
            ..Default::default()
        };
        world.launcher_goes_high(&shot, at);
        assert!(!world.units()[crate::map::index(at)].high, "its target, though itself");
    }
}

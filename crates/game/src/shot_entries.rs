//! Projectiles in the original's saved game (`notes/saved-games-format.md` 6): the original's
//! projectiles are complex units with records in the players chunk, the port's fly outside the
//! unit table (`crate::shots`, `crate::remains`). This module turns each record into the shot or
//! the remains the original's restore leaves (`EEComplexUnit::Restore` 005e191d,
//! `ResolveReferences` 005e6024, `ConvertLoadedRatios` 005e5e7a, `EEUGAttackUnit::Restore`
//! 0060b38a and `RepairPointers` 0060b3ee), and writes each shot and remains back as the
//! original's `EEComplexUnit::Save` (005e6c29) writes it.
//!
//! What a load leaves, as the original's does:
//!
//! - The flight's milliseconds (`+0x28c`) start again at 0: `Save` writes them as a ratio of
//!   the stats' `+0x130`, which is 0 for every projectile class, so every record holds 0.0 and
//!   `ConvertLoadedRatios` multiplies it back to 0. A ballistic projectile so flies its arc
//!   again from its launch point (`EEPMProjectile::UpdateMovement` 00550695 places it from
//!   `+0x10c` and `+0x28c` alone), and a missile has no boost left. A game loaded mid-flight
//!   therefore does not go on as unbroken play would, in the original as in the port; a game
//!   saved and loaded again goes on as the first load did.
//! - A missile's goal point (`EEUGAttackUnit+0x20..+0x28`) is 0: the restore's constructor
//!   (00628755) clears it and neither `Restore` nor `RepairPointers` sets it; only the tile is
//!   read, and set from the target when both its words are 0.
//! - Its place on the world's list is taken as the file is read, in the file's order, as every
//!   unit's is (`RelistUnitsAfterRestore_005313d6`), and its stamp on the active list follows
//!   (`World::order_start_list`).
//!
//! - A projectile whose attack goal names no unit (the target saved dead, -1) hangs in the air
//!   for the rest of the game (`crate::remains`), and is saved so: in Idle with no goal, which
//!   the next load leaves as it is. Four of the 2,416 projectile records of the
//!   user's saves are so, and two of NeoEE's neoee-31-auto, which NeoEE's own load keeps in Idle.
//!
//! What a save cannot know **[unknowable]**: an attack or ground goal's id (`+0x14`, the global
//! goal counter `DAT_009424d8`), its creation time (`+0x10`) and `+0xc`, which the port does not
//! keep for any goal (`crate::save_record`).

use crate::remains::HANGING;
use crate::shots::{GROUND, Kept, Shot, Source};
use crate::world::World;
use scenario::Error;
use scenario::persist::{Field, List, Output, Reader};
use scenario::players::Unit as SavedUnit;
use scenario::players_fields::{self as fields, ComplexUnit, GoalFields};

/// The unit classes of projectiles (`class+0x4b4`): ballistic 9 and bombs 11; missiles 12 and
/// torpedoes 20.
const BALLISTIC_KINDS: [i32; 2] = [9, 11];
const MISSILE_KINDS: [i32; 2] = [12, 20];
/// Advance (10003) and SelectNewTarget (14000), the projectiles' flying actions.
const ADVANCE: u32 = 10_003;
const SELECT_NEW_TARGET: u32 = 14_000;
/// The animation a flying projectile shows (`+0x260`), and those of Dying and of the rotting.
const FLYING_ANIMATION: u32 = 13;
const DYING_ANIMATION: u32 = 4;
const ROTTING_ANIMATION: u32 = 5;
/// The physics action (`+0x264`) of a flying projectile, of Dying, of one left hanging and of
/// the rotting.
const FLYING_PHYSICS: u32 = 0;
const DYING_PHYSICS: u32 = 2;
const HANGING_PHYSICS: u32 = 3;
const ROTTING_PHYSICS: u32 = 6;
/// The facing `CreateUnitAtTile` (0061ed60) gives a unit, which a missile keeps as its
/// orientation (`+0x188`): it turns its transformation, not that.
const MADE_FACING: f32 = crate::scalar::PI;
/// The longest record of a projectile: one goal queue with one goal.
const ENTRY_BYTES_MAX: usize = 548 + 13 + 64;

/// Whether a record of class `class` is a projectile's.
pub(crate) fn is_projectile(world: &World<'_>, class: u32) -> bool {
    let kind = world.rules.classes.get(crate::map::index(class)).map_or(0, |c| c.unit_class);
    let projectile = BALLISTIC_KINDS.contains(&kind) || MISSILE_KINDS.contains(&kind);
    assert!(!projectile || kind > 0, "a unit class");
    assert!(BALLISTIC_KINDS.iter().all(|k| !MISSILE_KINDS.contains(k)), "two kinds");
    projectile
}

/// What a listing hands on of each projectile: its id, owner and class, its tile, and its hit
/// points and action.
pub(crate) type Listed<'a> =
    dyn FnMut((u32, u8, u16), (i32, i32), (i32, u16)) -> core::fmt::Result + 'a;

impl World<'_> {
    /// A projectile's record as the file is read, in its place among the units: a shot with its
    /// id and class, on the world's list at the record's tile and stamped next on the active
    /// list, the rest filled in once every unit exists ([`World::restore_projectiles`]).
    /// The file has no more than fit (`crate::original`). False for no such class or owner.
    pub(crate) fn place_loaded_projectile(&mut self, unit: &SavedUnit) -> bool {
        assert!(is_projectile(self, unit.class_id), "a projectile's record");
        if !unit.complex {
            return false;
        }
        crate::room::place("shots in flight", self.shot_count, crate::shots::SHOTS_MAX);
        let Ok(projectile) = u16::try_from(unit.class_id) else { return false };
        let owner = u8::try_from(unit.unit_id >> 24).unwrap_or(u8::MAX);
        if usize::from(owner) >= crate::world::PLAYER_COUNT_MAX {
            return false;
        }
        let activation = self.defer_shot(owner);
        let launched = self.tick();
        let shot = Shot {
            id: unit.unit_id,
            projectile,
            source: Source { owner, ..Source::default() },
            target: GROUND,
            due: launched + crate::shots::FLIGHT_TICKS_MAX.unsigned_abs(),
            launched,
            activation,
            ..Shot::default()
        };
        self.shots[self.shot_count] = shot;
        self.shots[self.shot_count].list_place =
            self.list_projectile((unit.tile_x, unit.tile_y), None);
        self.list_point_made(owner, unit.unit_id);
        self.shot_count += 1;
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
        assert_eq!(self.shots[self.shot_count - 1].id, unit.unit_id, "the record's own id");
        true
    }

    /// Every projectile placed while the file was read ([`World::place_loaded_projectile`])
    /// made whole from its record once every unit exists: a shot in flight, or the remains of
    /// one, or, a record the port does not play, taken off both lists. Returns the projectiles
    /// kept.
    pub(crate) fn restore_projectiles(&mut self, chunk: &fields::Chunk<'_>) -> u32 {
        let placed = self.shot_count;
        let mut kept = 0usize;
        let mut taken = 0usize;
        let mut hint = 0usize;
        for player in chunk.players.iter() {
            for bucket in player.player.roster.buckets.iter() {
                for record in bucket.iter() {
                    let id = record.rts.unit_id;
                    let at = (hint..placed).chain(0..hint).find(|at| self.shots[*at].id == id);
                    let (Some(at), Some(saved)) = (at, record.complex_unit) else { continue };
                    hint = at + 1;
                    taken += 1;
                    let shot = self.shots[at];
                    match self.restored(&shot, &record, &saved) {
                        Restored::Flying(flying) => self.shots[at] = flying,
                        Restored::Landed(remains) => {
                            self.shots[at].activation = 0;
                            self.keep_loaded_remains(remains);
                        }
                        Restored::Left => {
                            self.shots[at].activation = 0;
                            self.projectile_gone(shot.id, shot.list_place);
                        }
                    }
                }
            }
        }
        // The flying keep their order, the file's; the others leave the sky.
        for at in 0..placed {
            let shot = self.shots[at];
            if shot.activation != 0 {
                self.shots[kept] = shot;
                kept += 1;
            }
        }
        self.shot_count = kept;
        self.delete_gone_projectiles();
        self.delete_queued_points();
        assert!(taken <= placed, "a record a placed projectile");
        assert!(kept <= placed, "only kept");
        u32::try_from(kept + self.remains_count).expect("bounded by the tables")
    }

    /// The remains `remains` put back, in the file's order.
    fn keep_loaded_remains(&mut self, remains: crate::remains::Remains) {
        let most = crate::remains::REMAINS_MAX;
        self.remains[crate::room::place("remains", self.remains_count, most)] = remains;
        self.remains_count += 1;
        assert!(self.remains_count <= crate::remains::REMAINS_MAX, "a bounded table");
        assert!(remains.lasts(), "a death action, or hanging");
    }

    /// What projectile `shot`'s record `record` (its complex part `saved`) restores to.
    fn restored(
        &self,
        shot: &Shot,
        record: &fields::Unit<'_>,
        saved: &ComplexUnit<'_>,
    ) -> Restored {
        let kind = self.rules.classes[usize::from(shot.projectile)].unit_class;
        let action = saved.word_1dc_before;
        let goal = saved.goal_queues.iter().next().and_then(|q| q.goals.iter().next());
        let launcher = saved.attacker.word_1e0;
        let launcher_class = u16::try_from(saved.word_1c0).unwrap_or(0);
        if usize::from(launcher_class) >= self.rules.classes.len() {
            return Restored::Left;
        }
        let refers = scenario::players::Links::refers(launcher);
        let at = self.unit(launcher).filter(|_| refers);
        let (x, y) = at.map_or((saved.position[0], saved.position[1]), |u| (u.x, u.y));
        let z = f32::from_bits(saved.words_210[ComplexUnit::ALTITUDE_AT]);
        let source = Source { id: launcher, class: launcher_class, x, y, z, ..shot.source };
        let kept = Kept {
            bob_phase: f32::from_bits(saved.words_210[ComplexUnit::BOB_AT]),
            kills: saved.motion.half,
            speed: f32::from_bits(saved.words_210[ComplexUnit::SPEED_AT]),
            ..Kept::default()
        };
        let mut shot = Shot { source, kept, ..*shot };
        // One whose launcher the file lacks is stranded (`ResolveReferences` 005e6024, `+0x1e0`):
        // `KillStrandedUnits` (00557585) takes its hit points and queues it for delete, so it is
        // in the first checksum and gone with the first tick, as remains rotted away are.
        let flown = || self.shots[..self.shot_count].iter().any(|s| s.id == launcher);
        if refers && at.is_none() && launcher != shot.id && !flown() {
            let rotted = (crate::death::UNIT_ROTTING, [0.0; 12], 0.0);
            let mut restored = self.loaded_remains(shot, record, rotted, saved);
            if let Restored::Landed(remains) = &mut restored {
                (remains.hit_points, remains.rot) = (0, 0);
            }
            return restored;
        }
        // Saved in Idle, it was hanging already, and hangs on.
        let mut hanging = action == u32::from(HANGING);
        // The goal its record names: a unit, which must be found, or the ground.
        match goal.map(|g| g.fields) {
            Some(GoalFields::AttackUnit { target, tile, .. }) => {
                let found =
                    self.index_of(target).filter(|_| scenario::players::Links::names(target));
                if let Some(index) = found {
                    let unit = &self.units()[crate::map::index(index)];
                    shot.target = target;
                    // One left hanging has no goal, so no tile of one either.
                    shot.kept.goal_tile = (tile[0], tile[1]);
                    shot.point = (unit.x, unit.y);
                    // The goal's end lowers the count for a target outside the herds
                    // (0060ae77), though `RepairPointers` raised it for any.
                    let counts = self.counts_for_war(index);
                    shot.war = if counts { crate::shots::WAR_LAUNCHED } else { 0 };
                }
                hanging |= found.is_none();
            }
            Some(GoalFields::AttackGround { point }) => {
                shot.point = (point[0], point[1]);
                shot.kept.ground = point;
            }
            None if action == ADVANCE || action == SELECT_NEW_TARGET => return Restored::Left,
            None | Some(_) => {}
        }
        let mut rows = [0.0f32; 12];
        rows.copy_from_slice(&saved.transformation[..12]);
        let speed = f32::from_bits(saved.words_210[ComplexUnit::SPEED_AT]);
        let selecting = action == SELECT_NEW_TARGET;
        if BALLISTIC_KINDS.contains(&kind) {
            let launch = saved.position;
            let flight = crate::ballistic::Ballistic {
                launch,
                yaw: saved.orientations[1][0],
                angle: saved.orientations[1][1],
                speed: self.launch_speed_of(&shot, speed, saved.orientations[1][1]),
                rows,
                previous: saved.motion.point3,
                elapsed_milliseconds: 0,
                selecting,
            };
            shot.ballistic = Some(flight);
        } else {
            let goal = if shot.target == GROUND { shot.kept.ground } else { [0.0; 3] };
            let missile = crate::missiles::Missile {
                rows,
                previous: saved.motion.point3,
                goal,
                speed,
                boost_milliseconds: 0,
                selecting,
            };
            shot.missile = Some(missile);
        }
        if hanging {
            return self.loaded_remains(shot, record, (HANGING, rows, speed), saved);
        }
        if action == ADVANCE || action == SELECT_NEW_TARGET {
            assert!(shot.activation != 0, "on the active list");
            return Restored::Flying(shot);
        }
        let Some(action) = u16::try_from(action).ok().filter(|a| crate::death::in_family(*a))
        else {
            return Restored::Left;
        };
        self.loaded_remains(shot, record, (action, rows, speed), saved)
    }

    /// The remains of `shot`, its record `record` in Dying or a rotting action, or left hanging
    /// (`action`).
    fn loaded_remains(
        &self,
        shot: Shot,
        record: &fields::Unit<'_>,
        (action, rows, speed): (u16, rts_engine::transformation::Rows, f32),
        saved: &ComplexUnit<'_>,
    ) -> Restored {
        let full = self.kind(shot.source.owner, shot.projectile).hit_points;
        let hit_points = crate::conversion::loaded_ratio(full, record.unit.hit_points);
        let missile = shot.missile.is_some();
        let struck = missile && action != HANGING;
        let (rows, speed) = if struck { ([0.0; 12], 0.0) } else { (rows, speed) };
        let rot = i32::from_ne_bytes(saved.words_210[ComplexUnit::ROT_AT].to_ne_bytes());
        let remains = crate::remains::Remains {
            id: shot.id,
            owner: shot.source.owner,
            class: shot.projectile,
            hit_points: i32::try_from(hit_points).unwrap_or(i32::MAX),
            tile: (record.rts.tile[0], record.rts.tile[1]),
            action,
            rot: rot.max(0),
            war: 0,
            rows,
            speed,
            list_place: shot.list_place,
            activation: shot.activation,
            gone: false,
            landed: Shot { list_place: 0, war: 0, activation: 0, target: GROUND, ..shot },
        };
        assert!(remains.activation != 0, "on the active list");
        assert!(remains.lasts(), "a death action, or hanging");
        Restored::Landed(remains)
    }

    /// The launch speed of a loaded ballistic `shot`, as its launch gave it: the record's
    /// `+0x238` is the level share of it (`InitializeFlight` 00607e2b stores the cosine of the
    /// angle times the launcher's stats' `+0xc0`), so the speed is `speed` over the cosine of
    /// `angle`. Not the launcher's class's speed now: the load gives each player its
    /// civilization's powers only after the units (`world_builder::scenario_game`), so its
    /// stats are not yet the game's here, and an upgrade that lands during the flight leaves the
    /// launch's speed behind (`notes/saved-games-format.md` 6). The movement reads the
    /// launcher's speed anew at every update (`current_launch_speed`), so only what is kept of
    /// the shot reads this. A vertical launch, whose cosine is 0, takes the class's speed.
    fn launch_speed_of(&self, shot: &Shot, speed: f32, angle: f32) -> f32 {
        let cosine = rts_engine::trig::cos(angle);
        let launch = if cosine == 0.0 {
            let range = self.kind(shot.source.owner, shot.source.class).range;
            let shell = &self.rules.classes[usize::from(shot.projectile)];
            let thrown = shot.projectile != shot.source.class && range > 0.0;
            if thrown { crate::shots::class_launch_speed(shell, range) } else { 0.0 }
        } else {
            speed / cosine
        };
        assert!(launch.is_finite() || !speed.is_finite(), "a speed");
        assert!(cosine.abs() <= 1.0, "a cosine");
        launch
    }

    /// The record of the projectile `id`, a shot in flight or remains, written from the world
    /// alone into `out` (`EEComplexUnit::Save` 005e6c29); its length, or `None` when no
    /// projectile has that id.
    pub fn projectile_entry(&self, id: u32, out: &mut [u8]) -> Result<Option<u32>, Error> {
        let mut written = None;
        let found = self.with_projectile_entry(id, &mut |entry| {
            let mut entry = *entry;
            let mut output = Output::new(out);
            entry.persist(&mut output)?;
            written = Some(output.written());
            Ok(())
        })?;
        assert_eq!(found, written.is_some(), "a record for a projectile");
        assert!(written.is_none_or(|w| crate::map::index(w) <= out.len()), "inside the output");
        Ok(written)
    }

    /// Hands `emit` the record of the projectile `id` ([`World::projectile_entry`]); false when
    /// no projectile has that id.
    pub(crate) fn with_projectile_entry(
        &self,
        id: u32,
        emit: &mut scenario::rewrite::Emit<'_>,
    ) -> Result<bool, Error> {
        let flying = self.shots[..self.shot_count].iter().find(|s| s.id == id && s.activation != 0);
        let landed = self.remains().iter().find(|r| r.id == id);
        let (shot, remains) = match (flying, landed) {
            (Some(shot), _) => (*shot, None),
            (None, Some(remains)) => (remains.landed, Some(*remains)),
            (None, None) => return Ok(false),
        };
        assert_eq!(shot.id, id, "the projectile asked for");
        self.write_projectile(&shot, remains.as_ref(), emit)?;
        Ok(true)
    }

    /// The place of projectile `id` among the records whose goals are numbered
    /// ([`crate::save_record::goal_id`]): the units come first.
    fn goal_place(&self, id: u32) -> u32 {
        let units = u32::try_from(self.units().len()).expect("a bounded world");
        let at = (0u32..).zip(self.projectile_ids()).find(|(_, i)| *i == id);
        let (at, _) = at.expect("a projectile of the world");
        units + at
    }

    /// The goal counter a save holds (`DAT_009424d8`): past every goal's id.
    pub(crate) fn goal_counter(&self) -> u32 {
        let projectiles = self.projectile_ids().fold(0u32, |count, _| count + 1);
        let units = u32::try_from(self.units().len()).expect("a bounded world");
        let counter = crate::save_record::goal_id(units + projectiles, 0);
        assert!(counter > 0, "one more than the last");
        counter
    }

    /// Every projectile in flight or landed, by id.
    pub(crate) fn projectile_ids(&self) -> impl Iterator<Item = u32> + '_ {
        let flying = self.shots[..self.shot_count].iter().filter(|s| s.activation != 0);
        let ids = flying.map(|s| s.id).chain(self.remains().iter().map(|r| r.id));
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
        ids
    }

    /// The fresh entry of projectile `id` and its tile, as `scenario::fresh` writes a unit
    /// just made, which its record is written over ([`World::with_projectile_entry`]).
    pub(crate) fn projectile_fresh(&self, id: u32) -> Option<(scenario::fresh::Fresh, (i32, i32))> {
        let flying = self.shots[..self.shot_count].iter().find(|s| s.id == id && s.activation != 0);
        let landed = self.remains().iter().find(|r| r.id == id);
        let (shot, remains) = match (flying, landed) {
            (Some(shot), _) => (*shot, None),
            (None, Some(remains)) => (remains.landed, Some(*remains)),
            (None, None) => return None,
        };
        let (fresh, _, _) = self.fresh_projectile(&shot, remains.as_ref()).ok()?;
        let tile = remains.map_or_else(|| self.shot_tile(&shot), |r| r.tile);
        Some((fresh, tile))
    }

    /// Hands `visit` every projectile on the world's list, in flight and then in its remains:
    /// its id, owner and class, its tile, and its hit points and action, as the checksum counts
    /// them (`World::projectiles_term`).
    pub(crate) fn projectiles_listed(&self, visit: &mut Listed<'_>) -> core::fmt::Result {
        let waiting = crate::active::WAITING;
        for shot in self.shots[..self.shot_count].iter().filter(|s| s.activation != waiting) {
            let hit_points = self.kind(shot.source.owner, shot.projectile).hit_points;
            let selecting = shot.ballistic.is_some_and(|f| f.selecting)
                || shot.missile.is_some_and(|m| m.selecting);
            let action = if selecting { SELECT_NEW_TARGET } else { ADVANCE };
            let action = u16::try_from(action).expect("an action's id");
            let hit_points = i32::try_from(hit_points).unwrap_or(i32::MAX);
            let held = (shot.id, shot.source.owner, shot.projectile);
            visit(held, self.shot_tile(shot), (hit_points, action))?;
        }
        for left in self.remains() {
            visit((left.id, left.owner, left.class), left.tile, (left.hit_points, left.action))?;
        }
        assert!(self.shot_count <= crate::shots::SHOTS_MAX, "a bounded sky");
        assert!(self.remains().iter().all(crate::remains::Remains::lasts), "death actions");
        Ok(())
    }

    /// The fresh entry of `shot`, landed as `remains` when given, with the speed (`+0x238`) and
    /// physics action its record holds.
    fn fresh_projectile(
        &self,
        shot: &Shot,
        remains: Option<&crate::remains::Remains>,
    ) -> Result<(scenario::fresh::Fresh, f32, u32), Error> {
        let class = &self.rules.classes[usize::from(shot.projectile)];
        let kind = self.kind(shot.source.owner, shot.projectile);
        let flying = if shot.ballistic.is_some_and(|f| f.selecting)
            || shot.missile.is_some_and(|m| m.selecting)
        {
            SELECT_NEW_TARGET
        } else {
            ADVANCE
        };
        let action = remains.map_or(flying, |r| u32::from(r.action));
        let (animation, physics) = match remains.map(|r| r.action) {
            None => (FLYING_ANIMATION, FLYING_PHYSICS),
            Some(HANGING) => (FLYING_ANIMATION, HANGING_PHYSICS),
            Some(crate::death::DYING) => (DYING_ANIMATION, DYING_PHYSICS),
            Some(_) => (ROTTING_ANIMATION, ROTTING_PHYSICS),
        };
        let (rows, speed) = match (remains, shot.missile, shot.ballistic) {
            (Some(r), _, _) => (r.rows, r.speed),
            (None, Some(m), _) => (m.rows, m.speed),
            (None, None, Some(f)) => (f.rows, shot.kept.speed),
            (None, None, None) => return Err(Error::Malformed),
        };
        let mut transform = [0.0f32; 16];
        transform[..12].copy_from_slice(&rows);
        transform[15] = 1.0;
        let behavior = u32::try_from(kind.unit_behavior).ok().filter(|b| *b < 8).unwrap_or(8);
        let fresh = scenario::fresh::Fresh {
            class_id: u32::from(shot.projectile),
            resource: (0, 0),
            complex: Some(scenario::fresh::FreshComplex {
                transform,
                scale: class.model_scale,
                animation: (animation, 0, 0, false),
                turrets: 0,
                bob_phase: shot.kept.bob_phase,
                speed_floor: crate::save_record::speed_floor(speed, class).max(0.0),
                building: false,
                reload_milliseconds: 0,
                transport_capacity: 0,
                heal_search_seconds: 0.0,
                ammunition: 0,
                stance: 1,
                garrison_ratio: 0.0,
                queues: 1,
                mana: (0.0, 0),
                cloaked: false,
                gate: false,
                behavior,
                water_mode: 0,
                chain: (u32::MAX, u32::MAX),
                runway: 0,
                holder: u32::MAX,
                action,
            }),
        };
        assert!(speed.is_finite(), "a speed");
        assert!(fresh.complex.is_some(), "a complex unit");
        Ok((fresh, speed, physics))
    }

    /// [`World::with_projectile_entry`] for `shot`, landed as `remains` when given.
    #[allow(clippy::large_stack_arrays, reason = "one record and its goal")]
    fn write_projectile(
        &self,
        shot: &Shot,
        remains: Option<&crate::remains::Remains>,
        emit: &mut scenario::rewrite::Emit<'_>,
    ) -> Result<(), Error> {
        let kind = self.kind(shot.source.owner, shot.projectile);
        let (fresh, speed, physics) = self.fresh_projectile(shot, remains)?;
        let tile = remains.map_or_else(|| self.shot_tile(shot), |r| r.tile);
        let mut base = [0u8; ENTRY_BYTES_MAX];
        let length = crate::map::index(fresh.bytes()?);
        let base = base.get_mut(..length).ok_or(Error::TooLarge)?;
        fresh.write(tile, shot.id, base);
        let mut entry = fields::Unit::blank();
        let mut reader = Reader::new(base);
        entry.persist(&mut reader)?;
        assert!(reader.at_end(), "the fresh entry whole");
        let full = kind.hit_points.max(1);
        #[allow(clippy::cast_precision_loss, reason = "hit points are far below 2^24")]
        let share = remains.map_or(1.0, |r| r.hit_points as f32 / full as f32);
        entry.unit.hit_points = share;
        let mut saved = entry.complex_unit.ok_or(Error::Malformed)?;
        write_flight(shot, (speed, physics), &mut saved);
        saved.attacker.word_1e0 = launcher_written(shot);
        if let Some(remains) = remains {
            let rot = u32::from_ne_bytes(remains.rot.to_ne_bytes());
            saved.words_210[ComplexUnit::ROT_AT] = rot;
        }
        // The goal: a unit, written -1 once it has no hit points (`Save` 0060b4b6), or the
        // ground; none for the rotting.
        let goal = match remains.map(|r| r.action) {
            Some(crate::death::DYING) => Some(GoalFields::AttackGround { point: shot.kept.ground }),
            Some(_) => None,
            None if shot.target == GROUND => {
                Some(GoalFields::AttackGround { point: shot.kept.ground })
            }
            None => {
                let living = self.unit(shot.target).is_some_and(|u| u.hit_points >= 1);
                let target = if living { shot.target } else { u32::MAX };
                let tile = [shot.kept.goal_tile.0, shot.kept.goal_tile.1];
                Some(GoalFields::AttackUnit { target, group: shot.id, tile })
            }
        };
        let mut piece = [0u8; 128];
        let goals = match goal {
            Some(fields) => {
                let base = fields::GoalBase {
                    word_8: scenario::fresh::IDLE_ACTION,
                    id: crate::save_record::goal_id(self.goal_place(shot.id), 0),
                    ..fields::GoalBase::blank()
                };
                let goal = fields::Goal { kind: fields.kind(), base, fields };
                let bytes = crate::map::index(scenario::persist::measure(&goal)?);
                let piece = piece.get_mut(..bytes).ok_or(Error::TooLarge)?;
                List::encode(&[goal], piece)?
            }
            None => List::EMPTY,
        };
        let mut queues_piece = [0u8; 256];
        let queue = fields::GoalQueue { goals, words: [0; 2], flag: 0 };
        let bytes = crate::map::index(scenario::persist::measure(&queue)?);
        let queues_piece = queues_piece.get_mut(..bytes).ok_or(Error::TooLarge)?;
        saved.goal_queues = List::encode(&[queue], queues_piece)?;
        entry.complex_unit = Some(saved);
        emit(&entry)?;
        assert!(entry.complex_unit.is_some(), "a complex record");
        assert_eq!(entry.rts.unit_id, shot.id, "the projectile's own");
        Ok(())
    }
}

/// The launcher a projectile's record names (`+0x1e0`), as `EEComplexUnit::Save` (005e6c29)
/// writes it: an explosion's is itself (006239d1), any other's the unit that launched it, though
/// that has left the world, for the projectile holds a counted reference. A load that finds no
/// such unit kills the projectile ([`World::restored`]). It must never be none: with none NeoEE
/// flies it on, and closes at the first wall in its region cell, whose test reads the launcher
/// with no check (0061f9f9).
fn launcher_written(shot: &Shot) -> u32 {
    let exploded = shot.projectile == shot.source.class;
    let written = if exploded { shot.id } else { shot.source.id };
    assert!(written != u32::MAX, "a projectile has a launcher");
    assert!(!exploded || written == shot.id, "an explosion launched itself");
    written
}

/// The flight's fields of `shot`'s record: where it was launched, its course, its launcher,
/// its speed and the physics action `physics`.
fn write_flight(shot: &Shot, (speed, physics): (f32, u32), saved: &mut ComplexUnit<'_>) {
    let (launch, course, previous) = match (shot.ballistic, shot.missile) {
        (Some(f), _) => (f.launch, [f.yaw, f.angle, 0.0], f.previous),
        (None, Some(m)) => ([0.0; 3], [MADE_FACING, 0.0, 0.0], m.previous),
        (None, None) => ([0.0; 3], [0.0; 3], [0.0; 3]),
    };
    saved.position = launch;
    saved.orientations[1] = course;
    saved.motion.point3 = previous;
    saved.motion.half = shot.kept.kills;
    saved.word_1c0 = u32::from(shot.source.class);
    saved.words_210[ComplexUnit::ALTITUDE_AT] = shot.source.z.to_bits();
    saved.words_210[ComplexUnit::SPEED_AT] = speed.to_bits();
    saved.words_210[ComplexUnit::PHYSICS_AT] = physics;
    assert!(speed.is_finite(), "a speed");
    assert!(launch.iter().all(|v| v.is_finite()), "a launch point");
}

/// What a projectile's record restores to.
enum Restored {
    Flying(Shot),
    Landed(crate::remains::Remains),
    Left,
}

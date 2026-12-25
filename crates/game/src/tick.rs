//! A unit's turn in the tick (`UpdateActiveUnits_00547aad` → `TickUnit_00547e0e`,
//! `notes/units.md` 3.1 and 3.2): the area effects' beat and the players' upkeep, then every
//! active unit back to front, each taking its transitions (skipped while frozen) and then its
//! class's update in the original's order: the countdowns, a flier's flight, a gate's opening,
//! the physics action, a building's production, the collisions, the turrets, the reload, the
//! cloak, the animation and the shot, a citizen's action timer, a healer's heal and the
//! regeneration, then the port's own errands. The world's land units and herd animals take the
//! land update's other branch (`World::gaia_update`). A unit's orders and the actions it
//! takes (`World::act`) live in `crate::units` and `crate::behavior`.

use crate::units::{CITIZEN_CLASS, Order, REGENERATION_MILLISECONDS, Unit, heals_occupants};
use crate::world::World;

/// How often the update's whole-table checks run, in ticks (`World::update_units`).
const WHOLE_CHECK_TICKS: u32 = 16;
const _: () = assert!(WHOLE_CHECK_TICKS.is_power_of_two(), "a cheap remainder");

impl World<'_> {
    /// The area effects' beat, the players' upkeep, then every living unit, back to front
    /// (`notes/parity.md` 5: `UpdateAreaEffectBeat_00547742` runs before
    /// `UpdateActiveUnits_00547aad`, which runs every player's `EEPlayer::UpdateUpkeep` before
    /// the units).
    pub(crate) fn update_units(&mut self, players: &mut dyn FnMut(&mut Self)) {
        self.apply_areas();
        // What the area effects killed is answered before the upkeep (`World::answer_now`).
        self.answer_now(players);
        // Every player's upkeep in index order, the world's first (`UpdateActiveUnits_00547aad`
        // → `EEPlayer::UpdateUpkeep` 0055c802), each whole before the next: its selection, its
        // groups, its herds, its air traffic controls, its events, its upgrade queues and its
        // wonder's healing.
        self.sweep_viewed();
        for player in 0..u8::try_from(crate::world::PLAYER_COUNT_MAX).expect("a few slots") {
            self.upkeep(player);
        }
        // Counted after the upkeep, whose herds may bear calves.
        let count = self.unit_count;
        // The push scale counts the active list, bodies included (`UpdateActiveUnits_00547aad`).
        // It holds the projectiles and their remains too, but no simple unit.
        let shots = self.stamped_shots() + self.remains_count;
        self.check_readers();
        let listed = self.active_count + u32::try_from(shots).expect("bounded shots");
        let scale = crate::collision::push_scale(listed);
        // The active units, the projectiles in flight and the ground shots' remains, back to
        // front in the order they joined: three lists in stamp order, merged. Units and shots
        // made in this tick wait for its end (`crate::active`) and are not walked: the waiting
        // shots are at the back, and remains made in the walk wait for the next tick.
        let mut order = [(0u32, 0u32); crate::remains::REMAINS_MAX];
        let mut remains_at = self.remains_order(&mut order);
        let mut unit_at = self.active_units().next().unwrap_or(crate::active::NONE);
        let mut shot_at = self.stamped_shots();
        let turns = count + u32::try_from(shot_at + remains_at).expect("bounded shots");
        for _ in 0..=turns {
            let unit_stamp =
                if unit_at == crate::active::NONE { 0 } else { self.unit_at(unit_at).activation };
            let shot_stamp = if shot_at == 0 { 0 } else { self.shots[shot_at - 1].activation };
            let remains_stamp = if remains_at == 0 { 0 } else { order[remains_at - 1].0 };
            let remains_next =
                remains_at > 0 && remains_stamp >= unit_stamp && remains_stamp >= shot_stamp;
            if !remains_next && unit_stamp == 0 && shot_stamp == 0 {
                break;
            }
            if remains_next {
                remains_at -= 1;
                self.remains_turn(order[remains_at].1);
            } else if shot_stamp > unit_stamp {
                shot_at -= 1;
                self.mark(crate::probe::Section::Combat, true);
                self.shot_turn(shot_at);
                self.mark(crate::probe::Section::Combat, false);
            } else {
                let next = self.unit_at(unit_at).behind;
                self.unit_turn(unit_at, scale);
                unit_at = next;
            }
            // A death in the turn is answered before the next turn (`World::answer_now`).
            self.answer_now(players);
        }
        self.clear_gone_remains();
        assert_eq!((unit_at, shot_at, remains_at), (crate::active::NONE, 0, 0), "every turn taken");
        self.clear_landed();
        assert!(self.unit_count >= count, "units are never removed during the update");
        // The whole-table checks walk every unit: every [`WHOLE_CHECK_TICKS`]th tick, so that a
        // broken invariant is still caught within a second or so without a scan every tick.
        if self.tick() % WHOLE_CHECK_TICKS == 0 {
            let units = &self.units[..crate::map::index(count)];
            assert!(
                units.iter().all(|u| !u.alive || u.hit_points > 0 || self.sound(u)),
                "the living have health"
            );
            self.check_lookups();
        }
    }

    /// Player `player`'s upkeep (`EEPlayer::UpdateUpkeep` 0055c802), in its order.
    fn upkeep(&mut self, player: u8) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        self.sweep_selection(player);
        self.update_groups_of(player);
        // A herd may bear calves; nothing after it makes a unit.
        self.update_herds_of(player);
        let count = self.unit_count;
        self.air_traffic_of(player);
        // `UpdateAlerts_0055f4f7` (`crate::player_events`).
        self.update_events_of(player);
        self.update_upgrades_of(player);
        // Last, a wonder's healing (`game::wonders`, 0055ca8d).
        self.wonder_healing_of(player);
        assert_eq!(self.unit_count, count, "upkeep makes no units but calves");
    }

    pub(crate) fn unit_at(&self, index: u32) -> &Unit {
        &self.units[crate::map::index(index)]
    }

    /// One active unit's turn: its update and collisions, then its errands with garrisons and
    /// transports, which the original runs as the unit's own actions; or a body's decay. A unit
    /// with nothing left of it asks to leave the active list.
    pub(crate) fn unit_turn(&mut self, index: u32, scale: u32) {
        // What the turn reads of the unit as it starts, taken field by field: the unit is a few
        // hundred bytes, and every unit takes a turn every tick.
        let unit = self.unit_at(index);
        let (rebuilt, alive, owner, corpse) = (unit.rebuilt, unit.alive, unit.owner, unit.corpse);
        let still = unit.frozen || unit.held || unit.foundation;
        // A frozen unit on the map still moves and meets its neighbours: its class's update,
        // physics step and collisions included, runs whatever `+0x33b` says (`TickUnit_00547e0e`).
        let moored = unit.held || unit.foundation;
        // The world's land units and herd animals take the land update's other branch.
        let gaia = alive && self.gaia_update(unit);
        assert!(self.active(index), "only active units take turns");
        // A unit rebuilt as a new one this tick: the old one, killed, only steps its animation,
        // and the new one joins at the next flush (`crate::rebuilt`).
        if rebuilt {
            self.old_unit_turn(index);
            return;
        }
        if alive {
            self.update_unit(index);
            // Made anew in its own turn, it takes the rest of none: the old one, killed, does
            // (`TickUnit_00547e0e` hands slot 45 the unit it began with), as above.
            if self.unit_at(index).rebuilt {
                self.old_unit_turn(index);
                return;
            }
            // Killed by its own actions, it still has the class's update after them, a body's:
            // `TickUnit_00547e0e` calls slot 45 whatever the transitions (005f0f7e) did. An
            // airplane refused every landing takes its crash's first step in this turn.
            if self.unit_at(index).corpse > 0 {
                self.dying_update(index);
                return;
            }
            // A fish's update is nothing but its turrets and its rot (0060686f).
            if fish_update(self.class_of(self.unit_at(index)), self.unit_at(index).class) {
                return;
            }
            // Collisions follow the unit's own move (`EEPhysicsModel::RunPhysicsAction`).
            if !moored {
                self.mark(crate::probe::Section::Collision, true);
                self.collide(index, scale);
                self.mark(crate::probe::Section::Collision, false);
            }
            // An armed site not yet begun does none of what follows until it is.
            let waits = armed_site_waits(self.class_of(self.unit_at(index)), self.unit_at(index));
            // The turrets turn after the physics action, before the countdowns (`FUN_0060086a`
            // in `EEUCLand::UpdateUnit` 00605347 and its kin), frozen or not, on the map only.
            if self.unit_at(index).alive && !self.unit_at(index).held && !gaia && !waits {
                self.turret_turn(index);
            }
            // The reload counts down after the physics, before the animation
            // (`CountDownAttackTimer_005fe95c` in `EEUCLand::UpdateUnit` 00605347), frozen or not.
            let counts = !waits && counts_down_attack(self.class_of(self.unit_at(index)));
            if self.unit_at(index).alive && counts {
                self.count_down_reload(index);
            }
            // A cloaked unit decides whether it is hidden after the countdowns, before the
            // animation (`FUN_00625842` in `EEUCLand::UpdateUnit` 00605347), but not the world's.
            if self.unit_at(index).alive && owner != 0 {
                self.cloak_turn(index);
            }
            // The animation steps after the unit's move and pushes, as class slot 47 follows
            // the physics in `EEUCLand::UpdateUnit` 00605347.
            if self.unit_at(index).alive && !waits {
                self.animation_turn(index, still);
            } else if !waits {
                self.gone_animation(index);
            }
            // A citizen's action timer ends its update (`EEUCBasicCitizen::UpdateUnit` 005ffd95,
            // last in `EEUCLandCitizen::UpdateUnit` 006054d6, after the animation and the shot),
            // frozen or not: a gather or build action lands in this tick, after its animation.
            // Before it, a land citizen starts its next production when its timer is 0
            // (`StartNextProductionIfIdle_006055bb` in 006054d6).
            let now = self.unit_at(index);
            if now.alive && !moored && starts_production_only(self.class_of(now)) {
                self.start_next_production_if_idle(index);
            }
            let now = self.unit_at(index);
            if now.alive && now.action != 0 && !moored {
                self.citizen_work(index);
            }
            // A healer's search countdown and its heal goal's update follow the shot's release,
            // before the regeneration (00600822 and the head's slot 29 in 00605347).
            let now = self.unit_at(index);
            if now.alive && now.action != 0 && !moored && !gaia {
                self.healer_work(index);
            }
            // Hit points regenerate last in the class's update (`EEUCLand::UpdateUnit` 00605347
            // and its kin), frozen or not.
            if self.unit_at(index).alive && !gaia && self.regenerates(self.unit_at(index)) {
                self.regenerate_hit_points(index);
            }
            // As a building heals what it holds, last in its update (00601c1f).
            if self.unit_at(index).alive {
                self.heal_occupants(index);
            }
            // Then a priest's mana and its conversion attempt, last in the priests' update
            // (`EEUCBasicPriest::UpdateUnit` 00600664), after its actions and animation.
            if self.unit_at(index).alive {
                self.mana_turn(index);
            }
            let now = self.unit_at(index);
            // `EEUCBasicPriest::UpdateUnit` (00600664) does not read `+0x33b`.
            if now.alive && now.action != 0 && !(now.foundation || now.held) {
                self.priest_work(index);
            }
            if self.unit_at(index).alive && !self.unit_at(index).held {
                self.garrison_turn(index);
            }
            if self.unit_at(index).alive && !self.unit_at(index).held {
                self.ferry_turn(index);
            }
        } else if corpse > 0 {
            self.body_turn(index);
        } else {
            self.gone_animation(index);
        }
        let after = self.unit_at(index);
        let (alive, corpse) = (after.alive, after.corpse);
        if !alive {
            self.units[crate::map::index(index)].garrison_into = None;
        }
        // A passenger killed aboard dies as any unit does (005ed43f), and keeps its body: off
        // the active list since it boarded (`TakeUnitOffMap_005ef8a8`), it takes no turn after
        // the one it may have had left, so it never reaches Dead and is never deleted.
        assert!(!alive || corpse == 0, "only the dead have a body");
        if !alive && corpse == 0 {
            self.request_leave(index);
        }
    }

    pub(crate) fn update_unit(&mut self, index: u32) {
        let unit = &self.units[crate::map::index(index)];
        let (id, still) = (unit.id, unit.foundation || unit.frozen || unit.held);
        let frozen = frozen_on_map(unit);
        assert!(unit.alive);
        assert!(!frozen || still, "a frozen unit does not act");
        // A frozen unit's action machine is not run: `TickUnit_00547e0e` runs the transitions
        // (`FUN_005f0f7e`) only while `+0x33b` is clear, then the class's update (slot 45)
        // whatever the flag. A freeze (`FreezeObject_005af0bb`) first puts the unit in Idle
        // (or its class's resting action) with its entry; a calamity's caster keeps its action.
        // (`FUN_005edf6b`, cited here before, is `EEGroup::virtual_14`'s split of a delivered
        // path into a member's location goals.)
        if !still {
            self.act(index);
        } else if frozen {
            self.act_frozen(index);
        } else if unit.foundation && !unit.held {
            self.act_site(index);
        }
        if self.unit_at(index).rebuilt {
            return;
        }
        // The update's first step, after the actions' transitions: the hit points seen
        // (`u+0x29c`, 006054d6).
        let class = self.class_of(self.unit_at(index));
        if sees_its_hit_points(class) && !fish_update(class, self.unit_at(index).class) {
            let after = &mut self.units[crate::map::index(index)];
            after.seen_hit_points = after.hit_points;
        }
        let now = &self.units[crate::map::index(index)];
        assert!(now.id == id || now.rebuilt, "the same unit, or rebuilt as a new one");
    }

    /// A second's hit-point regeneration for unit `index` when its countdown runs out
    /// (`EEUnitClass::RegenerateHitPoints_00625b47`, `notes/combat.md` 4.7): the countdown loses
    /// the tick's milliseconds; once it is below 1, a unit with hit points left is set to its
    /// hit points plus its class's regeneration, but never above its maximum (so a unit a
    /// trigger raised above its maximum falls back to it), and the countdown restarts at 1000.
    /// A class without regeneration leaves the countdown alone, and so does a cinematic
    /// (`DAT_00918ea0`).
    pub(crate) fn regenerate_hit_points(&mut self, index: u32) {
        let unit = self.unit_at(index);
        let class = self.class_of(unit);
        let (rate, maximum) = (class.hit_point_regeneration, class.hit_points);
        if rate == 0 || self.cinematic {
            return;
        }
        // The two fields read, not the whole unit.
        let (hit_points, regeneration) = (unit.hit_points, unit.regeneration_milliseconds);
        let mut countdown = regeneration - self.step_milliseconds_signed();
        if countdown < 1 {
            let regained = hit_points.saturating_add(rate).min(maximum);
            if hit_points > 0 && regained > 0 {
                self.units[crate::map::index(index)].hit_points = regained;
            }
            countdown = REGENERATION_MILLISECONDS;
        }
        self.units[crate::map::index(index)].regeneration_milliseconds = countdown;
        assert!(countdown >= 1, "a countdown that ran out restarts");
        assert!(countdown <= REGENERATION_MILLISECONDS, "never longer than a second");
    }

    /// A building heals what it holds (`HealGarrisonedUnits_00625a31`, the last step of
    /// `EEUCBuilding::UpdateUnit` 00601c1f, which an armed building's update does not reach): with
    /// healing points in its stats (the Airport and the carriers, 10) and somebody inside, its
    /// countdown loses the tick's milliseconds; once it is below 1 it restarts at 1000 and every
    /// occupant with hit points gains the points, but is never left above its maximum. With
    /// nobody inside the countdown stands, and so it does while a cinematic runs (`DAT_00918ea0`).
    pub(crate) fn heal_occupants(&mut self, index: u32) {
        if self.cinematic {
            return;
        }
        let host = self.unit_at(index);
        let class = self.class_of(host);
        let points = class.healing_points;
        if points == 0 || class.attack != 0.0 || !heals_occupants(class) {
            return;
        }
        let carried = crate::transport::Ferry::Carried { transport: host.id };
        // Every building that heals asks this every tick (`crate::rosters`).
        if !self.marked(crate::rosters::Mark::Carried).any(|(_, unit)| unit.ferry == carried) {
            return;
        }
        let left = host.regeneration_milliseconds - self.step_milliseconds_signed();
        if left >= 1 {
            self.units[crate::map::index(index)].regeneration_milliseconds = left;
            return;
        }
        let mut from = 0;
        while let Some(at) = self.marked_from(crate::rosters::Mark::Carried, from) {
            from = at + 1;
            let unit = self.units[crate::map::index(at)];
            if unit.ferry == carried && unit.hit_points > 0 {
                let maximum = self.class_of(&unit).hit_points;
                let healed = unit.hit_points.saturating_add(points).min(maximum);
                assert!(healed > 0, "a class has hit points");
                self.units[crate::map::index(at)].hit_points = healed;
            }
        }
        self.units[crate::map::index(index)].regeneration_milliseconds = REGENERATION_MILLISECONDS;
        assert!(left < 1, "a second ran out");
    }

    /// Whether `unit`'s class regenerates hit points in its update: the land classes and heroes
    /// (`EEUCLand::UpdateUnit` 00605347), helicopters (006048ae) and priests (00600664) call
    /// `RegenerateHitPoints_00625b47`; no other class's update does.
    pub(crate) fn regenerates(&self, unit: &Unit) -> bool {
        const REGENERATING: [i32; 8] = [5, 7, 8, 13, 14, 15, 23, 26];
        let unit_class = self.class_of(unit).unit_class;
        let regenerates = REGENERATING.contains(&unit_class);
        assert!(!regenerates || unit_class > 0, "a class of the data");
        assert!(!regenerates || unit_class != CITIZEN_CLASS, "a citizen's update has none");
        regenerates
    }

    /// The animation's part of a unit's update, after its actions (`EEUCLand::UpdateUnit`
    /// 00605347): a unit on orders picks what to play, then the animation steps (class slot 47)
    /// and, in an attack, the shot is released when the swing crosses its release frame.
    pub(crate) fn animation_turn(&mut self, index: u32, still: bool) {
        // What the turn reads of the unit as it starts (its class's kind cannot change).
        let unit = &self.units[crate::map::index(index)];
        let (action, order) = (unit.action, unit.order);
        let unit_class = self.class_of(unit).unit_class;
        if action == 0 && !still {
            self.pick_animation(index);
        }
        // A building with no attack stands on the frame it started, and an aircraft carrier with
        // it, which so never draws for its next idle animation.
        if only_produces(self.class_of(self.unit_at(index))) {
            return;
        }
        let before = self.units[crate::map::index(index)].frame;
        let stepped = self.advance_animation(index, self.step_milliseconds());
        let attacking = if action == 0 {
            matches!(order, Order::Attack { .. } | Order::AttackGround { .. })
        } else {
            crate::behavior::releases_shots(unit_class, action)
        };
        // A frozen attacker's swing still lets its shot go (`FUN_0062405b` in 00605347 reads
        // no `+0x33b`); one held off the map or a foundation swings at nothing.
        let moored = self.units[crate::map::index(index)].held
            || self.units[crate::map::index(index)].foundation;
        if attacking && !moored && self.release_due(index, before, stepped) {
            self.release_shot(index);
        }
    }

    /// The shot a swing releases (`UnitFireWeaponOnce_0061e11c`), at the unit or ground the
    /// unit attacks. A target a scenario holds frozen (`+0x33b`) is still shot at: nothing
    /// before `TakeDamage` (006172bc) tests the freeze, so the reload starts, a projectile is
    /// made (with its factory's draws) and lands, and only the damage is refused
    /// ([`World::harm`], `notes/combat.md` 1.4). So is one that died since the swing began,
    /// killed by another: nothing from `ReleaseShotIfDue_0062405b` on tests its hit points,
    /// and one gone off the map, whose place (`+0x130`) stays where it last stood. So is one
    /// deleted since: the goal still holds the object (`+0x30`), so a missile base whose reload
    /// (30 s) outlasts the body launches at where it lay (0060b33c to 0062028b), as NeoEE's
    /// 020000ee did at 0100002d in its lab battle 1 of theme 9, tick 1274. So is the shooter
    /// itself: neither 0062405b nor `UnitFireWeaponOnce_0061e11c` compares the two, so a unit
    /// ordered at itself in the middle of a swing fires at itself.
    pub(crate) fn release_shot(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let target = match (unit.order, unit.goal.target) {
            (_, crate::behavior::Target::Unit { id, .. }) | (Order::Attack { target: id }, _) => {
                Some(id)
            }
            (_, crate::behavior::Target::Ground { x, y, point }) => {
                self.strike_ground(index, self.ground_goal_point((x, y), point));
                None
            }
            (Order::AttackGround { point: (x, y) }, _) => {
                let centre = crate::behavior::Point::Centre;
                self.strike_ground(index, self.ground_goal_point((x, y), centre));
                None
            }
            _ => None,
        };
        // One that boarded a transport since the script looked is fired at too
        // (`GetAimPoint_00633413` asks no place of it); a projectile finds it gone on its way
        // (`World::target_off_map`). A priest's attempt needs it on the map and not deleted
        // **[port]**.
        let converts = self.class_of(&unit).conversion_chance > 0.0;
        let there = target.and_then(|t| self.index_of(t)).filter(|t| {
            let target = &self.units[crate::map::index(*t)];
            !(converts && (target.held || target.deleted))
        });
        assert!(unit.alive, "only the living fire");
        assert!(there.is_none_or(|t| t < self.unit_count), "a unit of the table");
        if let Some(target_index) = there {
            self.strike(index, target_index);
        }
    }

    /// A building site's tick. `TickUnit_00547e0e` asks only `+0x33b`, so a site's script runs as
    /// a finished building's does: one struck enters UnderAttack and leaves it for Idle again
    /// (NeoEE, seed 50001, tick 3793). Its class's update follows (`EEUCBuilding::UpdateUnit`
    /// 00601c1f): an armed one's target scan counts down once it is begun, so it may look for
    /// an enemy the moment it is finished. It has nothing to produce yet, and an unscripted
    /// site has no orders for the port's stand-in to carry out.
    fn act_site(&mut self, index: u32) {
        let unit = &self.units[crate::map::index(index)];
        assert!(unit.alive && unit.foundation, "a standing site");
        assert!(!unit.held, "on the map");
        if unit.action == 0 {
            return;
        }
        if !unit.frozen {
            self.behave(index);
        }
        let now = &self.units[crate::map::index(index)];
        if now.alive && now.action != 0 && self.behave_work(index) {
            self.physics_action(index);
        }
    }

    /// A frozen unit's tick (`TickUnit_00547e0e` with `+0x33b` set): its class's update without
    /// its transitions. A building's production goes on (`EEUCBuilding::UpdateUnit` 00601c1f →
    /// 00624df8, neither of which reads the flag), and a scripted unit's countdowns, work and
    /// physics action run (`EEUCLand::UpdateUnit` 00605347 and its kin read no flag either), so
    /// a unit frozen while moving coasts to a stop. An unscripted unit's orders are the port's
    /// stand-in for a script's transitions, and wait.
    pub(crate) fn act_frozen(&mut self, index: u32) {
        let unit = &self.units[crate::map::index(index)];
        assert!(frozen_on_map(unit), "a frozen unit on the map");
        let (id, action) = (unit.id, unit.action);
        if unit.queue_length > 0 && !starts_production_only(self.class_of(unit)) {
            self.produce(index);
        }
        if action != 0 && self.units[crate::map::index(index)].alive && self.behave_work(index) {
            self.physics_action(index);
        }
        let now = &self.units[crate::map::index(index)];
        assert!(now.id == id || now.rebuilt, "the same unit, or rebuilt as a new one");
    }
}

/// Whether `unit` is frozen (`+0x33b`) but finished and on the map, so that its class's update
/// runs without its transitions (`TickUnit_00547e0e`, `World::act_frozen`).
pub(crate) fn frozen_on_map(unit: &Unit) -> bool {
    let frozen = unit.frozen && !unit.foundation && !unit.held;
    assert!(!frozen || unit.alive, "only the living are frozen on the map");
    frozen
}

/// The unit class of ships, and of fish (`EEUCNaval`, `dbobjects` `unit_class` 4).
const NAVAL_CLASS: i32 = 4;

/// The unit classes whose update is `EEUCTransport::UpdateUnit` (0060a322): the land transports
/// and siege towers (0060593a), the helicopters' (00605307), the ships' and the fortress
/// (00601f59 both).
const TRANSPORT_UPDATE: [i32; 4] = [16, 17, 18, crate::units::FORTRESS_UNIT_CLASS];

/// Whether units of `class` take a building's update (`EEUCBuilding::UpdateUnit` 00601c1f, class
/// slot 45): the buildings but a fortress, which has a transport's, and the aircraft carriers
/// (`EEUCNavalBuilding::UpdateUnit` 00606d22 ends in it).
fn updates_as_building(class: &crate::classes::Class) -> bool {
    let fortress = class.unit_class == crate::units::FORTRESS_UNIT_CLASS;
    let carrier = class.unit_class == crate::units::NAVAL_BUILDING_CLASS;
    assert!(!(fortress && carrier), "one class");
    assert!(!fortress || TRANSPORT_UPDATE.contains(&class.unit_class), "it holds units");
    carrier || (crate::units::is_building(class) && !fortress)
}

/// Whether the update of `class` is production alone (`UpdateProduction_00624df8`): that of a
/// building with no attack (00601c1f), which steps no animation and counts no reload down; an
/// armed one's is 00601c74.
pub(crate) fn only_produces(class: &crate::classes::Class) -> bool {
    let only = class.attack == 0.0 && updates_as_building(class);
    assert!(!only || class.unit_class != CITIZEN_CLASS, "no citizen is a building");
    assert!(!only || class.unit_class != crate::units::FISHING_BOAT_CLASS, "a boat is none");
    only
}

/// Whether the update of `class` begins with the hit points it has seen (`u+0x29c`): neither a
/// building's, armed or not (00601c1f, 00601c74), nor an airplane's (005fe6aa), nor an air
/// animal's (005fb0fd) touches them, so theirs stay as the unit was made or last copied.
fn sees_its_hit_points(class: &crate::classes::Class) -> bool {
    let sees = !updates_as_building(class) && !crate::physics::airborne(class.unit_class);
    assert!(sees || class.unit_class != CITIZEN_CLASS, "a citizen runs from what it saw");
    assert!(sees || class.unit_class != crate::units::FISHING_BOAT_CLASS, "and a boat");
    sees
}

/// Whether a unit of object `object` and class `class` has the fish's update: `EEUCNaval`'s
/// (0060686f) leaves object 0x13b to `FUN_006067a4`, its turrets and its rot, so a living fish
/// neither bobs nor reloads, and stays at the height and phase it was made with.
pub(crate) fn fish_update(class: &crate::classes::Class, object: u16) -> bool {
    let fish = object == crate::struck::UNSTRUCK_OBJECT && class.unit_class == NAVAL_CLASS;
    assert!(!fish || class.unit_class != CITIZEN_CLASS, "a fish is a ship's class");
    assert!(!fish || !crate::units::is_building(class), "and no building");
    fish
}

/// Whether a unit of `class` counts its reload (`CountDownAttackTimer_005fe95c`) and target scan
/// (`EEComplexUnit::CountDownTargetScan`) down in its update: every class's but an unarmed
/// building's (`EEUCBuilding::UpdateUnit` 00601c1f runs only production; an armed one's
/// 00601c74 counts both), the fishing boat's (`EEUCNavalCitizen::UpdateUnit` 00606ff3), the
/// transports' (0060a322) and the air animals' (005fb0fd), which have neither.
pub(crate) fn counts_down_attack(class: &crate::classes::Class) -> bool {
    let fishing_boat = class.unit_class == crate::units::FISHING_BOAT_CLASS;
    let carries = TRANSPORT_UPDATE.contains(&class.unit_class);
    let bird = class.unit_class == crate::physics::AIR_ANIMAL;
    assert!(!(fishing_boat && carries), "a boat is no transport");
    assert!(!bird || !carries, "nor is a bird");
    !only_produces(class) && !fishing_boat && !carries && !bird
}

/// Whether `unit` of `class` is an armed building's site not yet begun, whose update (00601c74)
/// returns at once while slot 22 (`+0x345`) holds and it has hit points: no turret turns, the
/// attack timer and the target scan keep still, and no animation steps, so a tower's whole reload
/// is still to run as its first builder begins it **[sure]**. (A physics action of 2 lets it
/// through; a site only stands.)
pub(crate) fn armed_site_waits(class: &crate::classes::Class, unit: &Unit) -> bool {
    let armed = updates_as_building(class) && !only_produces(class);
    let waits = armed && unit.hit_points > 0 && crate::sight::waiting_to_begin(unit);
    assert!(!waits || unit.foundation, "only a site waits");
    assert!(!waits || class.unit_class != CITIZEN_CLASS, "no citizen is a site");
    waits
}

/// Whether a unit of `class` only starts its production and never counts it down: a land
/// citizen (`EEUCLandCitizen::UpdateUnit` 006054d6 calls `StartNextProductionIfIdle_006055bb`,
/// never `UpdateProduction_00624df8`).
pub(crate) fn starts_production_only(class: &crate::classes::Class) -> bool {
    let citizen = class.unit_class == CITIZEN_CLASS;
    assert!(!citizen || !crate::units::is_building(class), "a citizen is no building");
    assert!(!citizen || class.unit_class != crate::units::FISHING_BOAT_CLASS, "a land one");
    citizen
}

#[cfg(test)]
mod tests {
    //! What each class's update leaves alone, as NeoEE's saves of recorded games show it.
    use super::*;
    use crate::classes::Class;
    use crate::world::tests::Fixture;

    /// A fish stands as it was made (`FUN_006067a4`): neither its height, its bob's phase nor
    /// its reload moves, where a ship beside it bobs and reloads.
    #[test]
    fn a_fish_neither_bobs_nor_reloads() {
        let mut fixture = Fixture::new();
        let flight =
            crate::flight::Build { bob: 0.25, bob_pitch: 0.1, ..crate::flight::Build::default() };
        let ship = Class { unit_class: NAVAL_CLASS, flight, ..fixture.classes[1] };
        while fixture.classes.len() < usize::from(crate::struck::UNSTRUCK_OBJECT) {
            fixture.classes.push(Class::default());
        }
        fixture.classes.extend([ship, ship]);
        fixture.shape(|_, _| -0.75);
        let mut world = fixture.world(5);
        let ids = [(315, 4.5), (316, 8.5)].map(|(class, x)| {
            let id = world.spawn_made(1, class, (x, 4.5)).unwrap();
            let index = world.index_of(id).unwrap();
            let unit = world.unit_mut(index);
            (unit.attitude.bob_phase, unit.reload_milliseconds) = (1.0, 900);
            id
        });
        let before = ids.map(|id| *world.unit(id).unwrap());
        assert!(before.iter().all(|unit| unit.z == 0.0), "made on the water's line");
        (0..3).for_each(|_| world.step());
        let after = ids.map(|id| *world.unit(id).unwrap());
        let kept = |unit: &Unit| {
            (unit.z, unit.attitude.bob_phase, unit.reload_milliseconds, unit.seen_hit_points)
        };
        assert_eq!(kept(&after[0]), kept(&before[0]), "the fish as it was");
        assert_eq!(after[1].reload_milliseconds, 750, "the ship reloads");
        // The physics step of a unit in an action bobs the ship alone.
        for id in ids {
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).action = crate::behavior::action::IDLE;
            world.unit_mut(index).physics = crate::behavior::physics::Physics::Stand;
            world.physics_action(index);
        }
        let after = ids.map(|id| world.unit(id).unwrap().attitude.bob_phase);
        assert_eq!(after[0], 1.0, "the fish's phase stays");
        assert_ne!(after[1], 1.0, "the ship bobs");
    }

    /// A land priest or hero (unit class 13) is made on the ground, as any land unit
    /// (`EEUCPriest`'s vtable 00831698, slots 12 and 13), a naval priest (14) on the water's
    /// line whatever is under it (vtable 00831868, 00607173 and 006063a5).
    #[test]
    fn a_land_priest_is_made_on_the_ground() {
        let mut fixture = Fixture::new();
        let priest = |unit_class| Class { unit_class, ..fixture.classes[1] };
        let (land, naval) = (priest(13), priest(14));
        fixture.classes[1] = land;
        fixture.classes[2] = naval;
        fixture.shape(|_, _| 0.75);
        let mut world = fixture.world(5);
        let made = [(1, 4.5), (2, 8.5)].map(|(class, x)| {
            let id = world.spawn_made(1, class, (x, 4.5)).unwrap();
            world.unit(id).unwrap().z
        });
        assert_eq!(made, [0.75, 0.0], "the ground's height, and the water's");
    }

    /// A building with no attack stands on the frame it started and keeps the hit points it
    /// saw as it was made; an armed one steps its animation, and sees no more either.
    #[test]
    fn an_unarmed_building_only_produces() {
        let mut fixture = Fixture::new();
        let hall =
            Class { unit_class: 2, maximum_velocity: 0.0, attack: 0.0, ..fixture.classes[4] };
        let tower = Class { attack: 5.0, ..hall };
        assert!(only_produces(&hall) && !only_produces(&tower), "by its attack");
        assert!(!counts_down_attack(&hall) && counts_down_attack(&tower));
        assert!(!sees_its_hit_points(&hall) && !sees_its_hit_points(&tower));
        fixture.classes[4] = hall;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).hit_points -= 1;
        let before = *world.unit(id).unwrap();
        (0..5).for_each(|_| world.step());
        let after = *world.unit(id).unwrap();
        assert_eq!(after.seen_hit_points, before.seen_hit_points, "as it was made");
        assert_eq!(
            (after.frame, after.frame_milliseconds),
            (before.frame, before.frame_milliseconds),
            "on its frame"
        );
    }

    /// An armed building's site keeps its attack timer and its target scan whole until it is
    /// begun (00601c74), then both count down, still a site.
    #[test]
    fn an_armed_site_counts_down_once_begun() {
        let mut fixture = Fixture::new();
        let tower = &mut fixture.classes[4];
        (tower.unit_class, tower.maximum_velocity, tower.attack) = (2, 0.0, 5.0);
        tower.reload_milliseconds = 1000;
        let mut world = fixture.world(1);
        let id = world.spawn_foundation(1, 4, (5.5, 5.5)).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).scan_milliseconds = 1000;
        (0..3).for_each(|_| world.step());
        // The scan counts in a scripted unit's update alone, asked here as its script would.
        let scans = |world: &mut World<'_>| {
            world.unit_mut(index).action = crate::behavior::action::IDLE;
            world.behave_work(index);
            world.unit_mut(index).action = 0;
        };
        scans(&mut world);
        let timers = |world: &World<'_>| {
            let unit = world.unit(id).unwrap();
            (unit.reload_milliseconds, unit.scan_milliseconds)
        };
        assert_eq!(timers(&world), (1000, 1000), "a site still to begin waits");
        world.unit_mut(index).hit_points = 2;
        assert!(world.begin_site(index), "begun");
        world.step();
        let step = world.step_milliseconds_signed();
        scans(&mut world);
        assert_eq!(timers(&world), (1000 - step, 1000 - step), "begun, both count");
        // Nothing but its making, a new owner or class, the countdown and an attack writes the
        // timer (`u+0x2a0`), and nothing sets the byte again: left alone it runs on, another
        // builder's step begins it no second time, and finished it starts none anew.
        world.step();
        assert!(!world.begin_site(index), "begun once");
        assert_eq!(timers(&world).0, 1000 - 2 * step, "no second start");
        world.unit_mut(index).foundation = false;
        world.step();
        assert_eq!(timers(&world).0, 1000 - 3 * step, "finished, it counts on");
    }

    /// A tower's site that is struck answers as its script says: UnderAttack, then Idle again on
    /// its next turn (NeoEE's seed 50001 at tick 3793, where the port left it UnderAttack). An
    /// enemy in range is not looked for until the tower is finished (00601a4b's `+0x340`),
    /// though the scan has counted down.
    #[test]
    fn a_struck_site_runs_its_script_and_seeks_no_enemy() {
        use crate::behavior::{Behaviors, action};
        const SCRIPT: &[u8] = b"
            Idle { EnemyUnitSpotted true(TrackEnemyUnit) }
            TrackEnemyUnit { EnemyUnitDestroyed true(Idle) }
            UnderAttack { allof(UnitInWeaponRange,CanDamageAttacker) true(TrackEnemyUnit) false(Idle) }
        ";
        let (mut actions, mut transitions, mut conditions) =
            ([tai::Action::default(); 16], [tai::Transition::default(); 16], [0u16; 32]);
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let tables = [tai::load(SCRIPT, &mut |_| None, storage).unwrap()];
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let tower = &mut fixture.classes[4];
        (tower.unit_class, tower.maximum_velocity, tower.attack) = (2, 0.0, 5.0);
        (tower.range, tower.line_of_sight, tower.scan_milliseconds) = (6.0, 8.0, 500);
        let mut world = fixture.world(1);
        world.set_behaviors(Behaviors { tables: &tables, stances: &[] });
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let site = world.spawn_foundation(1, 4, (5.5, 5.5)).unwrap();
        let index = world.index_of(site).unwrap();
        world.unit_mut(index).hit_points = 50;
        assert!(world.begin_site(index), "begun");
        // A finished tower beside it, whose sight shows them both the enemy.
        let finished = world.spawn(1, 4, 5.5, 9.5, None).unwrap();
        let enemy = world.spawn(2, 1, 8.5, 5.5, None).unwrap();
        world.unit_mut(index).scan_milliseconds = 500;
        world.attacked(index, enemy);
        assert_eq!(world.unit(site).unwrap().action, action::UNDER_ATTACK, "it turns");
        world.update_unit(index);
        assert_eq!(world.unit(site).unwrap().action, action::IDLE, "and lets it be");
        (0..40).for_each(|_| world.update_unit(index));
        let unit = world.unit(site).unwrap();
        assert_eq!(unit.scan_milliseconds, 0, "the scan has run out");
        assert_eq!((unit.action, unit.goal.is_some()), (action::IDLE, false), "it seeks no one");
        let beside = world.index_of(finished).unwrap();
        (0..40).for_each(|_| world.update_unit(beside));
        let unit = world.unit(finished).unwrap();
        assert_eq!(unit.action, action::TRACK_ENEMY_UNIT, "a finished one finds the enemy");
    }

    /// The updates that count no reload down: the transports', the birds' and the fishing
    /// boats', armed or not; a soldier's and an airplane's count.
    #[test]
    fn carriers_and_birds_count_no_reload() {
        let soldier = Fixture::new().classes[1];
        let of = |unit_class| Class { unit_class, attack: 5.0, ..soldier };
        for kind in TRANSPORT_UPDATE {
            assert!(!counts_down_attack(&of(kind)), "unit class {kind}");
        }
        assert!(!counts_down_attack(&of(crate::physics::AIR_ANIMAL)), "a bird");
        assert!(!counts_down_attack(&of(crate::units::FISHING_BOAT_CLASS)), "a boat");
        assert!(counts_down_attack(&soldier) && counts_down_attack(&of(NAVAL_CLASS)));
        assert!(sees_its_hit_points(&soldier), "its update begins with them");
        assert!(!sees_its_hit_points(&of(crate::physics::AIR_ANIMAL)), "a bird's does not");
    }
}

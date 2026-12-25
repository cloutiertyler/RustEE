//! The citizen's build queue and the build goal's hooks (`notes/citizens.md` 2.2, 3.2, 4.2 and
//! 7.3).
//!
//! A citizen keeps a queue of buildings to build or repair (`u+0x58..+0x6c`). Build and repair
//! orders do not give it a goal: they put the site at the front of the queue and send the
//! citizen Idle, whose first transition, BuildingInBuildQueue, pops the queue's first site
//! still in the world into a player-initiated build goal and MoveToRepairSite. A move, a stop
//! or a change of owner empties the queue; gathering and attacking leave it, so a citizen
//! taken off a build returns to it when it next goes Idle.
//!
//! The build goal (`EEUGBuildRepair`) answers its conditions (`EvaluateCondition` 0060d4fd)
//! and runs its entries (`EnterAction` 0060c987) here. What is kept or answered elsewhere: the
//! unit holds [`BUILD_QUEUE_MAX`] sites and the rest go to the world's spill
//! (`crate::build_spill`; the original's deque is unbounded); the site
//! checks BuildSiteClear and BuildSiteValid (0060ced6, 0060d12a) are `super::clearing`'s;
//! RepairSiteInRange (0060bc54) is `super::reach`'s; the gate test RepairIsSpecialUnit
//! (0060c927) is `World::repair_is_open_gate`'s (`crate::chains`): whether the site is a gate's
//! door, not a post, in any action but Closed (15001); and the
//! paid flag (`site+0x338`) is read from the site: only a
//! Farm is laid unpaid, and its first action both pays and lifts it past 1 hit point.

use super::{Goal, Target, action, citizen};
use crate::scalar::X87;
use crate::units::{FARM, GRANARIES, Unit};
use crate::world::World;

/// The most sites a citizen's build queue holds.
pub const BUILD_QUEUE_MAX: usize = 8;
const _: () = assert!(BUILD_QUEUE_MAX > 1 && BUILD_QUEUE_MAX < u8::MAX as usize);

/// The milliseconds between repair actions on a finished building (`FUN_0060cb04`, `virtual_29`).
const REPAIR_PERIOD_MILLISECONDS: i32 = 1000;

/// ChangeTargetForSpecialRepair (4031), the citizen's action after RepairIsSpecialUnit.
const CHANGE_TARGET_FOR_SPECIAL_REPAIR: u16 = 4031;

impl World<'_> {
    /// `EEComplexUnit::PutSiteFirstInBuildQueue` (005e8a3b): the site of a current build goal
    /// goes back to the front of the queue; the goal queue advances (the current goal is
    /// dropped) and the citizen enters Idle, whose entry advances it again; then `site` moves
    /// to the front, its first copy taken out of the queue if it was there. The current goal's
    /// site is pushed without a look at the queue (004517b0), so a site can wait twice: one
    /// queued with Shift while it was being built, then ordered again without.
    pub(crate) fn put_site_first(&mut self, index: u32, site: u32) {
        let unit = self.units()[crate::map::index(index)];
        if let Target::Build { site: current, .. } = unit.goal.target {
            self.push_build_front(index, current);
        }
        // `SkipAutoWaypointGoals(0)`: auto waypoints leading to the goal go first, the goal
        // activated, so the pop below takes the goal they lead to.
        self.reach_order(index);
        // `AdvanceGoalQueue(0)`: the current goal goes and the next valid one is activated, to
        // be dropped by Idle's own advance; a goal no longer valid goes without counting, so
        // the goal Idle resumes is the second valid one behind the current.
        self.advance_and_activate(index);
        self.enter(index, action::IDLE);
        self.remove_build(index, site);
        self.push_build_front(index, site);
        let unit = self.units()[crate::map::index(index)];
        assert_eq!(unit.builds[0], site, "the site is first");
        assert!(unit.build_count >= 1, "the site is held");
    }

    /// `EEComplexUnit::AppendToBuildQueue` (005e8b19): `site` goes to the back unless it is
    /// already queued. Past the unit's own [`BUILD_QUEUE_MAX`] sites it goes to the world's
    /// spill (`crate::build_spill`).
    pub(crate) fn append_site(&mut self, index: u32, site: u32) {
        if !self.queues_site(index, site) {
            self.hold_site(index, site);
        }
        assert!(self.units()[crate::map::index(index)].build_count >= 1, "a site waits");
    }

    /// `site` at the back of the queue, whether or not it waits there already, as a saved
    /// queue is read back.
    pub(crate) fn hold_site(&mut self, index: u32, site: u32) {
        let unit = self.units()[crate::map::index(index)];
        let count = usize::from(unit.build_count);
        if count == BUILD_QUEUE_MAX {
            if self.build_spill.full() {
                self.forget_spilled_dead();
            }
            self.build_spill.push_back(unit.id, site);
            return;
        }
        let found = self.unit_mut(index);
        found.builds[count] = site;
        found.build_count += 1;
        assert_eq!(self.units()[crate::map::index(index)].builds[count], site);
        assert_eq!(usize::from(self.units()[crate::map::index(index)].build_count), count + 1);
        assert!(self.build_spill.listed(unit.id).next().is_none(), "the unit's own first");
    }

    /// Whether citizen `index`'s build queue holds `site`, in the unit or in the spill.
    pub(crate) fn queues_site(&self, index: u32, site: u32) -> bool {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = &self.units()[crate::map::index(index)];
        let count = usize::from(unit.build_count);
        let queued = unit.builds[..count].contains(&site)
            || (count == BUILD_QUEUE_MAX && self.build_spill.holds(unit.id, site));
        assert!(count <= BUILD_QUEUE_MAX, "a bounded queue");
        queued
    }

    /// A full spill drops the entries of units no longer alive, whose queues no one reads.
    fn forget_spilled_dead(&mut self) {
        let before = self.build_spill.count;
        let mut spill = self.build_spill;
        spill.retain(|id| self.unit(id).is_some_and(|u| u.alive));
        self.build_spill = spill;
        assert!(self.build_spill.count <= before, "only forgets");
    }

    /// `EEComplexUnit::PopBuildQueue` (005ede39): takes sites off the front until one is still
    /// in the world, and returns it; `None` when the queue runs out first. A killed site is in
    /// the world until its deletion (`+0x2b`), so its goal is given, and found destroyed.
    pub(crate) fn pop_build(&mut self, index: u32) -> Option<u32> {
        for _ in 0..BUILD_QUEUE_MAX + crate::build_spill::BUILD_SPILL_MAX {
            let unit = self.units()[crate::map::index(index)];
            if unit.build_count == 0 {
                return None;
            }
            let front = unit.builds[0];
            self.remove_build(index, front);
            if self.unit_or_replaced(front).is_some_and(|s| !s.deleted) {
                return Some(front);
            }
        }
        assert_eq!(self.units()[crate::map::index(index)].build_count, 0, "every entry popped");
        None
    }

    /// Empties citizen `index`'s build queue (`FUN_005e95d2`).
    pub(crate) fn clear_builds(&mut self, index: u32) {
        let unit = self.unit_mut(index);
        unit.builds = [0; BUILD_QUEUE_MAX];
        let (id, spilled) = (unit.id, usize::from(unit.build_count) == BUILD_QUEUE_MAX);
        unit.build_count = 0;
        if spilled {
            self.build_spill.clear(id);
        }
        assert_eq!(self.units()[crate::map::index(index)].build_count, 0);
        assert!(self.units()[crate::map::index(index)].builds.iter().all(|s| *s == 0));
    }

    /// Puts `site` at the front of the queue; a full queue moves its last site to the front
    /// of its spill.
    fn push_build_front(&mut self, index: u32, site: u32) {
        let unit = self.units()[crate::map::index(index)];
        if usize::from(unit.build_count) == BUILD_QUEUE_MAX {
            let last = unit.builds[BUILD_QUEUE_MAX - 1];
            if self.build_spill.full() {
                self.forget_spilled_dead();
            }
            self.build_spill.push_front(unit.id, last);
        }
        let unit = self.unit_mut(index);
        let count = usize::from(unit.build_count).min(BUILD_QUEUE_MAX - 1);
        unit.builds.copy_within(..count, 1);
        unit.builds[0] = site;
        unit.build_count = u8::try_from(count + 1).expect("bounded");
        let unit = self.units()[crate::map::index(index)];
        assert_eq!(unit.builds[0], site);
        assert!(unit.build_count >= 1, "the site is held");
        assert!(usize::from(unit.build_count) <= BUILD_QUEUE_MAX);
    }

    /// Takes the first copy of `site` out of the queue, keeping the others' order: from the unit's own sites,
    /// the spill's first for the unit moving up into them, or from the spill.
    pub(crate) fn remove_build(&mut self, index: u32, site: u32) {
        let unit = self.unit_mut(index);
        let (id, count) = (unit.id, usize::from(unit.build_count));
        if let Some(at) = unit.builds[..count].iter().position(|s| *s == site) {
            unit.builds.copy_within(at + 1..count, at);
            unit.builds[count - 1] = 0;
            unit.build_count -= 1;
            if count == BUILD_QUEUE_MAX {
                if let Some(next) = self.build_spill.pop_front(id) {
                    let unit = self.unit_mut(index);
                    unit.builds[BUILD_QUEUE_MAX - 1] = next;
                    unit.build_count += 1;
                }
            }
        } else if count == BUILD_QUEUE_MAX {
            self.build_spill.remove(id, site);
        }
        let unit = self.units()[crate::map::index(index)];
        assert!(usize::from(unit.build_count) <= count, "one fewer at most");
        assert!(usize::from(unit.build_count) < BUILD_QUEUE_MAX || count == BUILD_QUEUE_MAX);
    }

    /// BuildingInBuildQueue (4024, the citizen's own switch): with a queued site still in the
    /// world, a player-initiated build goal on it replaces the goals and the action becomes
    /// MoveToRepairSite without its entry (the transition then enters it).
    pub(crate) fn building_in_queue(&mut self, index: u32) -> bool {
        if self.units()[crate::map::index(index)].build_count == 0 {
            return false;
        }
        let Some(site) = self.pop_build(index) else { return false };
        // The goal names the site's chain head (a gate's), which may be another unit.
        let target = self.build_target(site);
        self.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
        self.unit_mut(index).action = citizen::MOVE_TO_REPAIR_SITE;
        assert!(matches!(target, Target::Build { .. }), "a build goal");
        assert_eq!(self.units()[crate::map::index(index)].goal.target, target, "the goal set");
        assert!(self.units()[crate::map::index(index)].goal.player, "the player's order");
        true
    }

    /// A build goal's target on `site` (`EEUGBuildRepair_0060bad0`): a repair when the site is
    /// a finished building other than a Farm.
    pub(crate) fn build_target(&self, site: u32) -> Target {
        // The site is the outermost of its chain (`FUN_0060bad0` follows `+0x1cc`): a gate's
        // head.
        let site = self
            .index_of(site)
            .map_or(site, |at| self.units()[crate::map::index(self.chain_head(at))].id);
        // One replaced this tick is read as it was; the tick's end points the goal at the new one.
        let found = self.unit_or_replaced(site);
        let repair = found.is_some_and(|s| !s.foundation && s.class != FARM);
        assert!(!repair || found.is_some());
        assert!(found.is_none_or(|s| s.id == site));
        assert!(!repair || found.is_some_and(|s| s.class != FARM), "a farm is never repaired");
        Target::build(site, repair, found.map_or(0, |s| s.class))
    }

    /// A computer player's citizen `index` takes a build goal on `site` and makes for it: the
    /// goal pushed (`PushUnitGoal_005f05bd`), the one it had waiting behind when `keep`, given as
    /// a player's when `player` (the constructor's last argument, `+0x1c`), then `SetAction` 8017
    /// (0x1f51) and its entry. So `PlaceBuilding` 0046580a, `EveryTwoMinutes_00465a8e`,
    /// `AssignGatherers_0048a554` and the hand-over 0046569c give it: the build queue is left
    /// alone and the citizen never enters Idle, whose animation draws twice, as a person's
    /// order makes it ([`World::put_site_first`]). False for a unit with no script.
    pub(crate) fn give_build_goal(
        &mut self,
        index: u32,
        site: u32,
        (keep, player): (bool, bool),
    ) -> bool {
        if !self.scripted(index) {
            return false;
        }
        let target = self.build_target(site);
        self.push_goal(index, Goal { target, player, attempts: 0 }, keep);
        self.enter(index, citizen::MOVE_TO_REPAIR_SITE);
        let unit = self.units()[crate::map::index(index)];
        assert!(matches!(unit.goal.target, Target::Build { .. }) || !unit.alive, "on its way");
        assert!(unit.action != 0, "a scripted citizen");
        true
    }

    /// A build or attack goal has just been made at unit `index`'s head (one that waited comes up
    /// with its own, [`World::goal_come_up`]): its point is the one it was made
    /// with (`EEUGBuildRepair_0060bad0`, from the root site; an attack's its target's tile's
    /// centre at height 0, `EEUGAttackUnit` 0060ad45, [`Target::Unit`]'s tile), not a
    /// standing point another goal stored, so the kept one ([`Unit::approach`]) is forgotten: the
    /// place a ship under repair has now ([`World::moving_site_point`]) is kept instead.
    pub(crate) fn build_head_made(&mut self, index: u32) {
        let target = self.units()[crate::map::index(index)].goal.target;
        let point = self.moving_site_point(&target);
        let unit = self.unit_mut(index);
        if matches!(target, Target::Build { .. } | Target::Unit { .. }) {
            (unit.approach, unit.lead_height) = (point, None);
        }
        let unit = self.units()[crate::map::index(index)];
        assert!(point.is_none() || unit.approach == point, "the made point");
        assert!(unit.goal.is_some() || unit.queued.is_empty(), "none waits behind no head");
    }

    /// The point a build goal made now on a site that moves, a ship under repair, keeps
    /// (`goal+0x20`, `EEUGBuildRepair_0060bad0` and, for a loaded one, `RepairPointers`
    /// 0060cc3a): where the site is now, which nothing but a standing point GetDestination
    /// finds (0060bec0) changes as it sails on. `None` for a site that stands, whose place
    /// [`World::build_made_point`] answers at any time, and for any other goal.
    pub(crate) fn moving_site_point(&self, target: &Target) -> Option<(f32, f32)> {
        let Target::Build { site, .. } = *target else { return None };
        let site = self.unit_or_replaced(site)?;
        let moves = self.class_of(&site).maximum_velocity > 0.0;
        let point = moves.then(|| self.build_made_point(&site));
        assert!(moves || point.is_none(), "a building stands");
        assert!(point.is_none_or(|(x, y)| x >= 0.0 && y >= 0.0), "a point of the map");
        point
    }

    /// The build goal's conditions (`EEUGBuildRepair::EvaluateCondition` 0060d4fd); `None` for
    /// ids it leaves to the base hook.
    pub(super) fn build_condition(&mut self, index: u32, id: u16, unit: &Unit) -> Option<bool> {
        let (site, repair) = match unit.goal.target {
            Target::Build { site, repair, .. } => (self.unit_or_replaced(site), repair),
            _ => (None, false),
        };
        let building = matches!(unit.goal.target, Target::Build { .. });
        let standing = site.filter(|s| s.alive);
        // BuildSiteClear (0060ced6) and BuildSiteValid (0060d12a) read the class the goal
        // keeps (`+0x4c`); the hook's own tests read the site's.
        let kept = unit.goal.target.build_class();
        let as_kept = |s: Unit| Unit { class: kept.unwrap_or(s.class), ..s };
        let holds = match id {
            // BuildingDestroyed asks for exactly 0 (0060d4fd, case 0x7d1): a gate a repair
            // left below 0 keeps its builders, whose next steps raise it.
            2001 => building && standing.is_none_or(|s| s.signed_hit_points() == 0),
            // A killed site is destroyed, not repaired: the goal's reference keeps it, at no hit
            // points (0060bd19's first test), so its builder goes Idle, not TaskSmartCitizen.
            // So is one rebuilt this tick (a tech's conversion, 0062f192): until the tick's end
            // hands the goal the new unit, it names the old one, killed (`crate::unit_swaps`).
            4001 => match site {
                Some(s) => s.alive && self.finish_site(index, s.id),
                None => building,
            },
            4014 => standing.is_some_and(|s| self.repair_site_in_range(index, &s)),
            4021 => standing.is_some_and(|s| {
                // Not clear: the units on the site are asked off it (`ClearBuildSite`
                // 0060d4d0), unless it is a Farm.
                let clear = self.build_site_clear(unit.owner, &as_kept(s));
                if !clear && s.class != FARM {
                    self.clear_build_site(s.id);
                }
                clear
            }),
            4023 => standing.is_some_and(|s| self.build_site_valid(unit.owner, &as_kept(s))),
            // The goal holds its site while it lives in the table, dead or not.
            4022 => site.is_some_and(|s| self.site_visible(unit, &s)),
            4030 => standing.is_some_and(|s| !self.site_paid(&s) && !self.can_lay(&s)),
            4031 => building && (!repair || site.is_some_and(|s| GRANARIES.contains(&s.class))),
            4036 => repair && standing.is_some_and(|s| !self.can_repair(index, &s)),
            4037 => self.repair_is_open_gate(unit),
            _ => return None,
        };
        assert!(!holds || building, "only a build goal answers these");
        assert!(site.is_none() || building);
        Some(holds)
    }

    /// BuildSiteVisible (4022, 0060d580 to 0060d5e2): the citizen's position (`+0x13c`,
    /// `+0x14c`, `+0x15c`, its height included) within sight of the goal's centre: the squared
    /// distance (`GE3DPoint::DistanceToSquared`, unrounded) at most `LOS² + side` (`stats+0xa4`
    /// and the site's footprint side `class+0x58c`), all on the stack; a NaN is not.
    fn site_visible(&self, unit: &Unit, site: &Unit) -> bool {
        let sight = self.class_of(unit).line_of_sight;
        let side = self.class_of(site).tile_size;
        let centre = self.build_centre(unit, site);
        let distance = crate::physical::distance_squared([unit.x, unit.y, unit.z], centre);
        let limit = X87::load(sight) * sight + X87::load_double(f64::from(side));
        let visible = distance.double() <= limit.double();
        assert!(centre[2] == 0.0, "the goal's point lies at height 0");
        assert!(sight >= 0.0, "a line of sight is not negative");
        assert!(site.id != unit.id, "a citizen is not its own site");
        visible
    }

    /// The build goal's centre (`goal+0x2c`, `FUN_0060e284`) for `unit`'s goal on `site`: its
    /// point (`+0x20`) moved by half the footprint side (`class+0x58c` times `DAT_00824ad0`,
    /// 0.5) each way, stored as `f32`, at height 0 (`FUN_0060e268` clears `+0x28`, and `+0x34`
    /// is never written). The point is the standing point GetDestination last found
    /// (`EEUGBuildRepair::GetDestination` 0060bec0 stores it through `FUN_0060e268`, which
    /// moves the centre with it), else as `EEUGBuildRepair_0060bad0` and `RepairPointers`
    /// (0060cc3a) set it from the root site: a complex site's position (`vtable+0x5c`), a
    /// simple one's tile centre. The standing point is [`Unit::approach`], which a search
    /// that finds none leaves, and which a new build goal at the head forgets
    /// ([`World::build_head_made`]).
    pub(super) fn build_centre(&self, unit: &Unit, site: &Unit) -> [f32; 3] {
        let standing = unit.approach.filter(|_| matches!(unit.goal.target, Target::Build { .. }));
        let class = self.class_of(site);
        // The side is the goal's (`+0x50`), of the class it was made with.
        let kept = unit.goal.target.build_class().and_then(|c| self.class(c)).unwrap_or(class);
        let (x, y) = standing.unwrap_or_else(|| self.build_made_point(site));
        #[allow(clippy::cast_precision_loss, reason = "a footprint of a few tiles")]
        let half = (X87::load(kept.tile_size as f32) * 0.5).store();
        let centre = [(X87::load(x) + half).store(), (X87::load(y) + half).store(), 0.0];
        assert!(half >= 0.0, "a footprint side is not negative");
        assert!(standing.is_none_or(|p| p == (x, y)), "the standing point first");
        assert!(centre[0].is_finite() && centre[1].is_finite(), "positions are numbers");
        centre
    }

    /// The point a build goal on `site` is made with (`EEUGBuildRepair_0060bad0`,
    /// `RepairPointers` 0060cc3a): a complex site's position (`vtable+0x5c`), a simple one's
    /// tile centre.
    pub(crate) fn build_made_point(&self, site: &Unit) -> (f32, f32) {
        let class = self.class_of(site);
        let point = if crate::units::is_complex(class, site.class) {
            (site.x, site.y)
        } else {
            let (tile_x, tile_y) = site.tile();
            #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
            let tile = (tile_x as f32 + 0.5, tile_y as f32 + 0.5);
            tile
        };
        assert!(point.0 >= 0.0 && point.1 >= 0.0, "a point of the map");
        assert!(point.0.is_finite() && point.1.is_finite(), "positions are numbers");
        point
    }

    /// The site's paid flag (`site+0x338`, [`Unit::unpaid`]): every building is paid at
    /// placement but a Farm, which its first action pays, and an Airport's runway pieces, which
    /// nothing pays before they are finished; a file's site keeps the file's.
    /// A finished building is paid.
    pub(super) fn site_paid(&self, site: &Unit) -> bool {
        let paid = !(site.foundation && site.unpaid);
        assert!(paid || site.foundation, "finishing pays");
        assert!(paid || site.alive || site.hit_points == 0, "a site's own byte");
        paid
    }

    /// The goal of the builder at `index` counts itself among its site's builders, if it did
    /// not yet (`virtual_29` 0060d7a5: `site+0x274` raised while `+0x58` is clear); returns the
    /// goal's work as it was.
    pub(crate) fn count_builder(&mut self, index: u32) -> super::Work {
        if let Target::Build { work, site, .. } = self.units()[crate::map::index(index)].goal.target
        {
            if let Some(at) = self.index_of(site).filter(|_| !work.counted) {
                self.builders_level(at);
            }
        }
        let unit = self.unit_mut(index);
        let Target::Build { ref mut work, site, .. } = unit.goal.target else {
            return super::Work::default();
        };
        let before = *work;
        work.counted = true;
        if let Some(at) = self.index_of(site).filter(|_| !before.counted) {
            self.builder_moved(at, None, site);
        }
        assert!(!before.smoothed || before.counted, "smoothed only once counted");
        before
    }

    /// The hit points one action of the builder at `index` adds, from the step's `share`
    /// (`ComputeBuildProgress` 0060bf56's end), with `before` the goal's work before it counted
    /// itself: the first action keeps its share (`+0x54`); the second adds twice its share less
    /// the first's (`+0x59`), correcting the first, computed with the builders counted then;
    /// later ones add their share. The correction may be negative, and the original sets the
    /// hit points less it.
    pub(crate) fn smooth_share(&mut self, index: u32, before: super::Work, share: u32) -> i64 {
        let share = share.min(super::WORK_FIRST_MAX);
        let unit = self.unit_mut(index);
        let Target::Build { ref mut work, .. } = unit.goal.target else { return i64::from(share) };
        let smoothed = if !before.counted {
            (work.smoothed, work.first) = (false, share);
            i64::from(share)
        } else if !work.smoothed {
            work.smoothed = true;
            2 * i64::from(share) - i64::from(work.first)
        } else {
            i64::from(share)
        };
        assert!(work.counted, "a goal that acts counts itself");
        assert!(smoothed <= 2 * i64::from(share), "at most twice its share");
        smoothed
    }

    /// Whether the site's owner could lay it now (`EEPlayer` slot 21 with the Citizen as
    /// producer): its tech is available and the stockpile holds its price.
    fn can_lay(&self, site: &Unit) -> bool {
        let kind = self.kind(site.owner, site.class);
        let Some(tech) = crate::techs::find(self.rules.techs, kind.tech_id) else { return true };
        let price = self.price(site.owner, site.class, tech);
        let can = self.available(site.owner, tech) && self.holds(site.owner, &price);
        assert!(!can || self.available(site.owner, tech));
        can
    }

    /// Whether its own player could pay for one repair action of the builder at `index` now
    /// (`EEPlayer` slot 28 with the preview amount `FUN_0060bf56(u, 1)`).
    fn can_repair(&self, index: u32, site: &Unit) -> bool {
        let Some(at) = self.index_of(site.id) else { return true };
        let gained = self.repair_step(at, index, true);
        let player = self.units()[crate::map::index(index)].owner;
        let can = self.affords_repair(player, site, i64::from(gained));
        assert!(gained <= self.kind(site.owner, site.class).hit_points);
        assert_eq!(self.units()[crate::map::index(at)].id, site.id);
        can
    }

    /// Whether `player`'s stockpile holds every cost, taking nothing (`CanAfford` 00556faa):
    /// each amount passes the player's cost hook first, as paying it does ([`World::adjusted`]).
    fn holds(&self, player: u8, costs: &[i32; crate::world::STOCKPILE_SLOTS]) -> bool {
        let costs = &self.adjusted(player, costs);
        let stockpile = &self.players[usize::from(player)].stockpile;
        let holds = stockpile.iter().zip(costs).all(|(have, cost)| have >= cost);
        assert!(!holds || costs.iter().zip(stockpile).all(|(c, h)| c <= h));
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX);
        holds
    }

    /// The build goal's entries (`EEUGBuildRepair::EnterAction` 0060c987); `Some` for the
    /// actions it handles, with the action an entry switches to.
    pub(super) fn build_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Build { site, .. } = unit.goal.target else { return None };
        let next = match entered {
            citizen::REPAIR_BUILDING => {
                // The build animation (1) starts first (`RepairBuilding_0060cb04`).
                self.start_animation(index, crate::animation::BUILD, false);
                self.enter_repair_building(index, site);
                // `SetSpeed(0)` (0054a55b) and the rates `+0x17c..+0x184` zeroed.
                let building = self.unit_mut(index);
                (building.speed, building.yaw_rate) = (0.0, 0.0);
                None
            }
            citizen::WAIT_FOR_BUILD_SITE_TO_CLEAR => {
                // Physics action 3 and the first idle animation (7), with no draw
                // (`EnterWaitForBuildSiteToClear` 0060dab4); the units on the footprint are
                // asked off it here, once, unless the site is a Farm (`ClearBuildSite` 0060d4d0),
                // and again each time BuildSiteClear fails (`super::clearing`).
                // `SetSpeed(0)` (0054a55b) and the rates `+0x17c..+0x184` zeroed.
                let waiting = self.unit_mut(index);
                (waiting.speed, waiting.yaw_rate) = (0.0, 0.0);
                self.start_animation(index, crate::animation::IDLE, false);
                if self.unit(site).is_some_and(|s| s.class != FARM) {
                    self.clear_build_site(site);
                }
                None
            }
            citizen::CONVERT_TO_LOCATION_GOAL => {
                self.convert_to_location(index, site);
                None
            }
            citizen::TASK_SMART_CITIZEN => self.task_smart_citizen(index, site),
            citizen::INSUFFICIENT_RESOURCES => {
                self.alert_unaffordable(index, site);
                None
            }
            CHANGE_TARGET_FOR_SPECIAL_REPAIR => {
                self.retarget_repair(index);
                None
            }
            _ => return None,
        };
        assert!(self.units()[crate::map::index(index)].alive);
        assert_eq!(self.units()[crate::map::index(index)].action, entered);
        Some(next)
    }

    /// InsufficientResources' entry (`EEUGBuildRepair::EnterInsufficientResources` 0060ca22):
    /// an alert for the goal's player at the site's anchor tile, saying the build, or the
    /// repair, cannot be paid for (`crate::alerts`).
    fn alert_unaffordable(&mut self, index: u32, site: u32) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        let Target::Build { repair, .. } = unit.goal.target else { return };
        let Some(found) = self.unit(site).copied() else { return };
        let ((x, y), _) = self.footprint(&found);
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return };
        if x >= self.map().side() || y >= self.map().side() {
            return;
        }
        let string =
            if repair { crate::alerts::CANNOT_REPAIR } else { crate::alerts::CANNOT_BUILD };
        self.raise_alert(unit.owner, (x, y), string);
        // It may be held back by one still running near, a loaded game's too: listed always.
        assert!(!self.events(unit.owner).all().is_empty(), "listed");
    }

    /// RepairBuilding's entry (`EEUGBuildRepair::RepairBuilding_0060cb04`): face the site; a
    /// citizen carrying a load the finished, living site accepts delivers it there; the action
    /// countdown starts at 1000 ms for a finished site, else at the work period; stop. (The
    /// build time it shows is the view's; the build animation starts in the entry.)
    fn enter_repair_building(&mut self, index: u32, site: u32) {
        self.stop(index);
        let Some(at) = self.index_of(site) else { return };
        let (unit, found) =
            (self.units()[crate::map::index(index)], self.units()[crate::map::index(at)]);
        if at != index {
            self.face_unit(index, at);
        }
        let kind = self.resource_type_of(&found);
        let accepts = kind == 1 || kind == i32::from(unit.load_type);
        if unit.load > 0 && found.alive && found.hit_points > 0 && !found.foundation && accepts {
            self.deliver_to(index, at);
        }
        let period = if found.foundation {
            crate::scalar::round_ties_even(self.class_of(&unit).work_rate).max(1)
        } else {
            REPAIR_PERIOD_MILLISECONDS
        };
        self.unit_mut(index).timer_milliseconds = period;
        assert!(self.units()[crate::map::index(index)].timer_milliseconds >= 1);
        assert!(found.foundation || period == REPAIR_PERIOD_MILLISECONDS, "repairs every second");
        assert_eq!(self.units()[crate::map::index(index)].waypoints_left(), 0, "it stands");
    }

    /// The period between build actions on `site`: 1000 ms once it is finished (a repair),
    /// else the builder's work period (`virtual_29`'s re-arm).
    pub(super) fn build_period(&self, index: u32, site: &Unit) -> i32 {
        let unit = self.units()[crate::map::index(index)];
        let period = if site.foundation {
            crate::scalar::round_ties_even(self.class_of(&unit).work_rate).max(1)
        } else {
            REPAIR_PERIOD_MILLISECONDS
        };
        assert!(period >= 1, "a period is at least a millisecond");
        assert!(unit.alive);
        period
    }

    /// Gives `player` back the whole price of a building of `class`, food to iron, as a Citizen
    /// makes it (`GetCost` with producer 32 and share 1) through the player's cost hook: what
    /// `RefundFoundation_0060c129` and the computer's `RecoverFailedBuilds` (00465c9f) both do
    /// for a foundation they remove, whether or not it was paid for.
    pub(crate) fn refund_site(&mut self, player: u8, class: u16) {
        let kind = self.rules.classes.get(usize::from(class)).filter(|c| c.present);
        let tech = kind.and_then(|k| crate::techs::find(self.rules.techs, k.tech_id));
        let Some(tech) = tech else { return };
        let price = self.price_at(player, class, tech, Some(crate::units::CITIZEN));
        let back = self.adjusted(player, &price);
        for (resource, amount) in back.iter().enumerate().skip(2) {
            self.credit(player, resource, *amount);
        }
        assert!(back.len() == crate::world::STOCKPILE_SLOTS, "a slot a resource");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    }

    /// Removes the foundation `site` when it was never begun and still stands, and refunds it
    /// to the citizen's owner, whoever laid it (`RefundFoundation_0060c129`, unit slots 22
    /// and 24). The site is its chain's root, as the goal keeps it.
    fn refund_unbegun(&mut self, citizen: u32, site: u32) {
        let Some(at) = self.index_of(site) else { return };
        let at = self.chain_head(at);
        let found = self.units()[crate::map::index(at)];
        if !found.alive || found.hit_points < 1 || !crate::sight::waiting_to_begin(&found) {
            return;
        }
        let builder = self.units()[crate::map::index(citizen)];
        let owner = builder.owner;
        // Priced by the tech node the goal keeps (`+0x44`), whatever the site has become since.
        let class = builder.goal.target.build_class().unwrap_or(found.class);
        self.unit_mut(at).hit_points = 0;
        self.kill_as(at, crate::units::Killed::Gone);
        self.refund_site(owner, class);
        assert!(self.unit(found.id).is_none_or(|u| !u.alive), "the site is gone");
        assert!(self.units()[crate::map::index(citizen)].alive, "the citizen lives on");
    }

    /// ConvertToLocationGoal's entry (`RefundFoundation_0060c129`): the site a person's citizen
    /// found no longer fit to build on is removed and refunded if never begun
    /// ([`World::refund_unbegun`]); then a location goal, not the player's, at the goal's point
    /// replaces the goals: the standing point GetDestination stored, else the point the goal was
    /// made with ([`World::build_made_point`]), at height 0; the citizen's own tile when the
    /// site was gone already.
    fn convert_to_location(&mut self, index: u32, site: u32) {
        let unit = self.units()[crate::map::index(index)];
        let made = self.unit_or_replaced(site).map(|s| self.build_made_point(&s));
        let point = unit.approach.or(made);
        self.refund_unbegun(index, site);
        let target = match point {
            Some((x, y)) => {
                let tile = |v: f32| u16::try_from(super::approach::floor(v)).expect("on the map");
                let point = super::Point::exact(x, y, 0.0);
                Target::Location { x: tile(x), y: tile(y), point, facing: super::Facing::NONE }
            }
            None => {
                let (x, y) = unit.tile();
                let tile = |v: u32| u16::try_from(v).expect("on the map");
                Target::location(tile(x), tile(y))
            }
        };
        self.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
        assert!(!self.units()[crate::map::index(index)].goal.player, "the citizen's own idea");
        assert!(matches!(
            self.units()[crate::map::index(index)].goal.target,
            Target::Location { .. }
        ));
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::citizens::tests::{order, with_fixture};
    use super::*;
    use crate::command::Action;
    use std::vec;

    /// The sites in a citizen's build queue, front first.
    fn queue(world: &World<'_>, citizen: u32) -> vec::Vec<u32> {
        let unit = world.unit(citizen).unwrap();
        unit.builds[..usize::from(unit.build_count)].to_vec()
    }

    /// The town centers (class 4) laid so far, by id.
    fn sites(world: &World<'_>) -> vec::Vec<u32> {
        world.units().iter().filter(|u| u.class == 4).map(|u| u.id).collect()
    }

    /// A citizen that converts its build goal (`RefundFoundation_0060c129`): the site never begun
    /// is gone and its whole price back, 10 wood, and the citizen goes on to the site's point
    /// with a goal of its own; a site begun stands, and nothing comes back.
    #[test]
    fn an_unbegun_site_is_removed_and_refunded() {
        for begun in [false, true] {
            with_fixture(
                |_| {},
                |world| {
                    world.set_stockpile(0, [0, 0, 0, 10, 0, 0, 0]);
                    let builder = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                    order(world, Action::Build { unit: builder, class: 4, tile: (2, 5) });
                    world.step();
                    let [site] = sites(world)[..] else { panic!("one site") };
                    assert_eq!(world.player(0).unwrap().stockpile[3], 0, "paid");
                    if begun {
                        let at = world.index_of(site).unwrap();
                        world.unit_mut(at).hit_points = 2;
                        assert!(world.begin_site(at), "it begins");
                    }
                    let index = world.index_of(builder).unwrap();
                    world.enter(index, citizen::CONVERT_TO_LOCATION_GOAL);
                    let wood = world.player(0).unwrap().stockpile[3];
                    assert_eq!(wood, if begun { 0 } else { 10 }, "begun: {begun}");
                    let standing = world.unit(site).is_some_and(|u| u.alive);
                    assert_eq!(standing, begun, "the site");
                    let goal = world.unit(builder).unwrap().goal;
                    assert!(matches!(goal.target, Target::Location { .. }) && !goal.player);
                },
            );
        }
    }

    /// A site killed while it is built answers BuildingDestroyed (2001) and not
    /// BuildingRepaired (4001), as 0060d4fd and 0060bd19 do of a site at no hit points: the
    /// script's `allof(BuildingRepaired, GoalIsBuild, BuildQueueEmpty)` before its
    /// BuildingDestroyed would otherwise give the builder a smart task for the lost building.
    #[test]
    fn a_killed_site_is_destroyed_and_not_repaired() {
        with_fixture(
            |_| {},
            |world| {
                world.set_stockpile(0, [0, 0, 0, 10, 0, 0, 0]);
                let builder = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                order(world, Action::Build { unit: builder, class: 4, tile: (2, 5) });
                world.step();
                let [site] = sites(world)[..] else { panic!("one site") };
                let index = world.index_of(builder).unwrap();
                let asks = |world: &mut World<'_>, id: u16| {
                    let unit = *world.unit(builder).unwrap();
                    world.build_condition(index, id, &unit).expect("a build goal's")
                };
                assert!(!asks(world, 2001) && !asks(world, 4001), "under way");
                let goal = world.unit(builder).unwrap().goal;
                let at = world.index_of(site).unwrap();
                world.unit_mut(at).hit_points = 0;
                world.kill_as(at, crate::units::Killed::Gone);
                world.unit_mut(index).goal = goal;
                assert!(asks(world, 2001), "destroyed");
                assert!(!asks(world, 4001), "and not repaired");
            },
        );
    }

    /// A site a tech rebuilt this tick (`ReplaceUnitWithClass_0062f192`) is the killed old unit
    /// to its builder's goal until the tick's end: destroyed, not repaired, so the builder goes
    /// Idle, though a goal whose site was never found (a loaded one) answers repaired. A mixed
    /// game (tick 7,277) had an epoch rebuild two towers under their builders' hands.
    #[test]
    fn a_site_rebuilt_this_tick_is_destroyed_and_not_repaired() {
        with_fixture(
            |_| {},
            |world| {
                world.set_stockpile(0, [0, 0, 0, 10, 0, 0, 0]);
                let builder = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                order(world, Action::Build { unit: builder, class: 4, tile: (2, 5) });
                world.step();
                let [site] = sites(world)[..] else { panic!("one site") };
                let index = world.index_of(builder).unwrap();
                let old = site + 100;
                let Target::Build { site: named, .. } = &mut world.unit_mut(index).goal.target
                else {
                    panic!("a build goal")
                };
                *named = old;
                let asks = |world: &mut World<'_>, id: u16| {
                    let unit = *world.unit(builder).unwrap();
                    world.build_condition(index, id, &unit).expect("a build goal's")
                };
                assert!(asks(world, 2001) && asks(world, 4001), "no site at all");
                world.queue_swap_from((0, 4), old, site);
                assert!(asks(world, 2001), "destroyed");
                assert!(!asks(world, 4001), "and not repaired");
            },
        );
    }

    /// Two build orders without Shift (`PutSiteFirstInBuildQueue`): the second site goes
    /// first and the first, whose goal the citizen was walking to, goes back into the queue
    /// behind it. Idle's BuildingInBuildQueue takes them up in that order: the second is
    /// finished before the first is begun, and the queue empties. Two runs end alike.
    #[test]
    fn a_new_build_order_goes_first_and_the_old_site_waits() {
        let mut runs = [(0u64, 0u32); 2];
        for run in &mut runs {
            with_fixture(
                |_| {},
                |world| {
                    world.set_stockpile(0, [0, 0, 0, 20, 0, 0, 0]);
                    let citizen = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                    order(world, Action::Build { unit: citizen, class: 4, tile: (2, 5) });
                    world.step();
                    order(world, Action::Build { unit: citizen, class: 4, tile: (7, 5) });
                    world.step();
                    let [first, second] = sites(world)[..] else { panic!("two sites") };
                    let unit = *world.unit(citizen).unwrap();
                    assert!(
                        matches!(unit.goal.target, Target::Build { site, .. } if site == second)
                    );
                    assert_eq!(queue(world, citizen), vec![first], "the first waits");
                    let mut finished = vec![];
                    for _ in 0..1200 {
                        world.step();
                        for site in [first, second] {
                            if !world.unit(site).unwrap().foundation && !finished.contains(&site) {
                                finished.push(site);
                            }
                        }
                    }
                    assert_eq!(finished, vec![second, first], "the newer site first");
                    assert!(queue(world, citizen).is_empty());
                    *run = (world.checksum(), world.random_state());
                },
            );
        }
        assert_eq!(runs[0], runs[1], "the same seed, the same game");
    }

    /// A building placed with Shift (`EEMBuildUnit` byte 17, `AppendToBuildQueue_005e8b19`):
    /// the citizen building the first site carries on and the second waits behind it, so the
    /// first is finished before the second, the reverse of two plain orders. A citizen
    /// gathering when it is given one drops into Idle and takes the site up at once. Two runs
    /// end alike.
    #[test]
    fn a_shift_placed_site_waits_behind_the_current_one() {
        use crate::command::Queued;
        let mut runs = [(0u64, 0u32); 2];
        for run in &mut runs {
            with_fixture(
                |_| {},
                |world| {
                    world.set_stockpile(0, [0, 0, 0, 100, 0, 0, 0]);
                    let citizen = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                    order(world, Action::Build { unit: citizen, class: 4, tile: (2, 5) });
                    world.step();
                    let order_two = Queued::Build { class: 4, tile: (7, 5) };
                    order(world, Action::Queue { unit: citizen, order: order_two });
                    world.step();
                    let [first, second] = sites(world)[..] else { panic!("two sites") };
                    let unit = *world.unit(citizen).unwrap();
                    assert!(
                        matches!(unit.goal.target, Target::Build { site, .. } if site == first)
                    );
                    assert_eq!(queue(world, citizen), vec![second], "the second waits");
                    let mut finished = vec![];
                    for _ in 0..1200 {
                        world.step();
                        for site in [first, second] {
                            if !world.unit(site).unwrap().foundation && !finished.contains(&site) {
                                finished.push(site);
                            }
                        }
                    }
                    assert_eq!(finished, vec![first, second], "in the order placed");
                    let tree = world.spawn(1, 3, 6.5, 8.5, None).unwrap();
                    order(world, Action::Gather { unit: citizen, target: tree });
                    world.step();
                    let order_three = Queued::Build { class: 4, tile: (5, 2) };
                    order(world, Action::Queue { unit: citizen, order: order_three });
                    world.step();
                    let third = *sites(world).last().unwrap();
                    let unit = *world.unit(citizen).unwrap();
                    assert!(
                        matches!(unit.goal.target, Target::Build { site, .. } if site == third),
                        "the gatherer takes the site up: {:?}",
                        unit.goal
                    );
                    *run = (world.checksum(), world.random_state());
                },
            );
        }
        assert_eq!(runs[0], runs[1], "the same seed, the same game");
    }

    /// A move order empties the build queue (`EEMPathTo`, `FUN_005dd27c`); a gather order
    /// leaves it, and the citizen returns to the queued site when it next goes Idle.
    #[test]
    fn a_move_empties_the_queue_and_a_gather_keeps_it() {
        with_fixture(
            |_| {},
            |world| {
                world.set_stockpile(0, [0, 0, 0, 20, 0, 0, 0]);
                let citizen = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                let tree = world.spawn(1, 3, 6.5, 8.5, None).unwrap();
                order(world, Action::Build { unit: citizen, class: 4, tile: (2, 5) });
                world.step();
                order(world, Action::Build { unit: citizen, class: 4, tile: (7, 5) });
                world.step();
                order(world, Action::Gather { unit: citizen, target: tree });
                world.step();
                assert_eq!(queue(world, citizen).len(), 1, "gathering keeps the queue");
                order(world, Action::Move { unit: citizen, goal: (6, 3) });
                world.step();
                assert!(queue(world, citizen).is_empty(), "a move empties it");
            },
        );
    }

    /// RepairBuilding's entry (`RepairBuilding_0060cb04`): a citizen carrying food that is
    /// sent to repair a finished, damaged town center (which takes any load) delivers it there
    /// on arrival, and repairs every 1000 ms rather than every work period, at its own rate.
    #[test]
    fn a_repairer_delivers_its_load_on_arrival() {
        with_fixture(
            |fixture| {
                fixture.classes[2].repair_rate = 10.0;
                fixture.classes[2].work_rate = 3000.0;
            },
            |world| {
                world.set_stockpile(0, [0, 0, 0, 10, 0, 0, 0]);
                let hall = world.spawn(0, 4, 5.5, 5.5, Some(300)).unwrap();
                let citizen = world.spawn(0, 2, 3.5, 5.5, None).unwrap();
                let at = world.index_of(citizen).unwrap();
                (world.unit_mut(at).load, world.unit_mut(at).load_type) = (4, 2);
                order(world, Action::Construct { unit: citizen, target: hall });
                let mut repaired_at = vec![];
                let mut health = 300;
                for tick in 0..200u32 {
                    world.step();
                    let now = world.unit(hall).unwrap().hit_points;
                    if now > health {
                        repaired_at.push(tick);
                    }
                    health = now;
                }
                assert_eq!(world.player(0).unwrap().stockpile[2], 4, "the food was delivered");
                assert_eq!(world.unit(citizen).unwrap().load, 0);
                assert_eq!(health, 600, "five repairs of 60");
                assert!(repaired_at.windows(2).all(|w| w[1] - w[0] == 20), "{repaired_at:?}");
            },
        );
    }

    /// A site can wait twice in the queue (`PutSiteFirstInBuildQueue` 005e8a3b pushes the
    /// current goal's site without looking, and `AppendToBuildQueue` 005e8b19 looks only at the
    /// queue): ordered with Shift while it is being built, then again without. Each removal
    /// takes the first copy, a save keeps both, and the citizen comes to the end of them.
    #[test]
    fn a_site_ordered_again_waits_twice() {
        use crate::command::Queued;
        super::super::citizens::tests::with_two_worlds(
            |_| {},
            |world, loaded| {
                world.set_stockpile(0, [0, 0, 0, 20, 0, 0, 0]);
                let citizen = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                order(world, Action::Build { unit: citizen, class: 4, tile: (2, 5) });
                world.step();
                let [site] = sites(world)[..] else { panic!("one site") };
                let again = Queued::Construct { target: site };
                order(world, Action::Queue { unit: citizen, order: again });
                world.step();
                let index = world.index_of(citizen).unwrap();
                world.append_site(index, site);
                assert_eq!(queue(world, citizen), [site], "the goal is not in the queue");
                world.put_site_first(index, site);
                assert_eq!(queue(world, citizen), [site, site], "twice");
                let mut bytes = vec![0u8; 1 << 20];
                let length = crate::save::save(world, &mut bytes).unwrap() as usize;
                crate::save::load(loaded, &bytes[..length]).unwrap();
                assert_eq!(queue(loaded, citizen), [site, site], "kept");
                assert_eq!(world.pop_build(index), Some(site));
                assert_eq!(queue(world, citizen), [site], "one copy a pop");
                order(world, Action::Construct { unit: citizen, target: site });
                for _ in 0..1200 {
                    world.step();
                    loaded.step();
                }
                for played in [&*world, &*loaded] {
                    assert!(!played.unit(site).unwrap().foundation, "built");
                    assert!(queue(played, citizen).is_empty(), "and nothing waits");
                }
            },
        );
    }

    /// A queued site killed but not deleted yet is still in the world (`+0x2b`, 005ede39), so
    /// it is popped and given as a goal; once deleted it is passed over.
    #[test]
    fn a_killed_site_is_popped_until_it_is_deleted() {
        with_fixture(
            |_| {},
            |world| {
                let citizen = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                let first = world.spawn(0, 4, 2.5, 5.5, None).unwrap();
                let second = world.spawn(0, 4, 7.5, 5.5, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                let at = world.index_of(first).unwrap();
                world.unit_mut(at).hit_points = 0;
                world.kill_as(at, crate::units::Killed::Gone);
                assert!(!world.unit(first).unwrap().deleted, "until the tick's end");
                world.append_site(index, first);
                world.append_site(index, second);
                assert_eq!(world.pop_build(index), Some(first), "still in the world");
                world.append_site(index, first);
                world.unit_mut(at).deleted = true;
                assert_eq!(world.pop_build(index), Some(second));
                assert_eq!(world.pop_build(index), None, "the deleted one passed over");
            },
        );
    }

    /// The build queue survives a save: a game saved while a citizen has a queued site loads
    /// into a fresh world with the same checksum and queue, and both go on to the same end.
    #[test]
    fn the_build_queue_survives_a_save() {
        super::super::citizens::tests::with_two_worlds(
            |_| {},
            |played, loaded| {
                played.set_stockpile(0, [0, 0, 0, 20, 0, 0, 0]);
                let citizen = played.spawn(0, 2, 5.5, 5.5, None).unwrap();
                order(played, Action::Build { unit: citizen, class: 4, tile: (2, 5) });
                played.step();
                order(played, Action::Build { unit: citizen, class: 4, tile: (7, 5) });
                for _ in 0..40 {
                    played.step();
                }
                assert_eq!(queue(played, citizen).len(), 1, "a site is queued");
                let mut bytes = vec![0u8; 1 << 20];
                let length = crate::save::save(played, &mut bytes).unwrap() as usize;
                crate::save::load(loaded, &bytes[..length]).unwrap();
                crate::digest::assert_alike(loaded, played);
                assert_eq!(queue(loaded, citizen), queue(played, citizen), "the queue is back");
                for _ in 0..800 {
                    played.step();
                    loaded.step();
                }
                crate::digest::assert_alike(loaded, played);
                assert!(sites(played).iter().all(|s| !played.unit(*s).unwrap().foundation));
            },
        );
    }

    /// `BuildingRepaired` (0060bd19) researches a finished site's class tech: epoch 1 needs one
    /// counting tech, which only the town center's (9200) is. A scripted citizen builds a town
    /// center from a foundation; once it is finished the tech is researched and counted, so
    /// the epoch opens, and researching it there (`Action::Research`) takes the player to epoch
    /// 1. A second town center built adds nothing. Two runs end alike.
    #[test]
    fn a_finished_building_researches_its_tech_and_opens_the_epoch() {
        let prepare = |fixture: &mut crate::world::tests::Fixture| {
            let epoch = |id, epoch, required| crate::techs::Tech {
                id,
                epoch,
                advance_required: required,
                build_milliseconds: 1000,
                producers: [4, 0, 0, 0],
                producer_count: 1,
                ..crate::techs::Tech::default()
            };
            fixture.techs.splice(0..0, [epoch(0, 0, 0), epoch(1, 1, 1)]);
            let town = fixture.techs.iter_mut().find(|t| t.id == 9200).unwrap();
            town.counts_toward_next_epoch = true;
        };
        let mut runs = [(0u64, 0u32); 2];
        for run in &mut runs {
            with_fixture(prepare, |world| {
                world.start_epochs(0, 0, 13);
                world.set_stockpile(0, [0, 0, 0, 20, 0, 0, 0]);
                let position = |w: &World<'_>, id| {
                    u16::try_from(w.techs().iter().position(|t| t.id == id).unwrap()).unwrap()
                };
                let town = position(world, 9200);
                let citizen = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                order(world, Action::Build { unit: citizen, class: 4, tile: (2, 5) });
                world.step();
                let [site] = sites(world)[..] else { panic!("one site") };
                assert!(!world.researched(0, town), "a foundation researches nothing");
                for _ in 0..1200 {
                    if !world.unit(site).unwrap().foundation {
                        break;
                    }
                    assert!(!world.researched(0, town), "not before it is finished");
                    world.step();
                }
                assert!(!world.unit(site).unwrap().foundation, "built");
                assert!(world.researched(0, town), "its class's tech researched");
                assert_eq!(world.player_state(0).epoch_progress[1], 1, "counted toward epoch 1");
                let epoch_one = *world.techs().iter().find(|t| t.id == 1).unwrap();
                assert!(world.available(0, &epoch_one), "epoch 1 opens");
                order(world, Action::Build { unit: citizen, class: 4, tile: (8, 5) });
                for _ in 0..1200 {
                    world.step();
                }
                assert!(sites(world).iter().all(|s| !world.unit(*s).unwrap().foundation));
                assert_eq!(world.player_state(0).epoch_progress[1], 2, "each one built counts");
                order(world, Action::Research { building: site, tech: 1 });
                for _ in 0..100 {
                    world.step();
                }
                assert_eq!(world.player_state(0).epoch, 1, "epoch 1 reached");
                *run = (world.checksum(), world.random_state());
            });
        }
        assert_eq!(runs[0], runs[1], "the same seed, the same game");
    }

    /// InsufficientResources' entry (0060ca22) raises an alert for the builder's owner at the
    /// site's anchor tile: string 10042 for a build, 31810 for a repair.
    #[test]
    fn an_unaffordable_site_raises_an_alert() {
        with_fixture(
            |_| {},
            |world| {
                let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                let hall = world.spawn(0, 4, 7.5, 7.5, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                let ((x, y), _) = world.footprint(world.unit(hall).unwrap());
                for (repair, string) in
                    [(false, crate::alerts::CANNOT_BUILD), (true, crate::alerts::CANNOT_REPAIR)]
                {
                    world.unit_mut(index).goal.target = Target::build(hall, repair, 4);
                    world.unit_mut(index).action = citizen::INSUFFICIENT_RESOURCES;
                    let seen = world.alerts().raised();
                    // The first alert runs 5 s, holding back another there until it is out.
                    for _ in 0..100 {
                        world.update_events();
                    }
                    world.build_entry(index, citizen::INSUFFICIENT_RESOURCES);
                    let raised: vec::Vec<_> = world.alerts().since(seen).copied().collect();
                    assert_eq!(raised.len(), 1, "one alert");
                    assert_eq!(raised[0].player, 0, "the owner's");
                    let tile = (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
                    assert_eq!((raised[0].tile, raised[0].string), (tile, string));
                }
            },
        );
    }

    /// A loaded game's list can hold an alert still running near the site, though none was
    /// announced since the load: the builder's is listed and not announced (`RaiseAlert`
    /// 0055edd2), which stopped the port on one of the user's saves.
    #[test]
    fn an_alert_a_loaded_one_holds_back_is_no_fault() {
        with_fixture(
            |_| {},
            |world| {
                let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                let hall = world.spawn(0, 4, 7.5, 7.5, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                let (at, _) = world.footprint(world.unit(hall).unwrap());
                let string = i32::from(crate::alerts::CANNOT_BUILD);
                assert!(world.raise_alert_event(0, at, string), "the file's");
                world.unit_mut(index).goal.target = Target::build(hall, false, 4);
                world.unit_mut(index).action = citizen::INSUFFICIENT_RESOURCES;
                world.build_entry(index, citizen::INSUFFICIENT_RESOURCES);
                assert_eq!((world.alerts().raised(), world.events(0).len()), (0, 2), "listed");
            },
        );
    }

    /// BuildSiteVisible (4022) measures from the goal's centre, the site's position moved by
    /// half its footprint side (`FUN_0060e284`), in three dimensions with the centre at height
    /// 0: a citizen of sight 2 beside a two-tile hall at (30.5, 30.5) sees it from (33.5, 32.5),
    /// `2² + 1² ≤ 2² + 2` from the centre (31.5, 31.5), though five tiles from the site itself;
    /// raised 1.5 above the centre it does not (`+ 1.5²`).
    #[test]
    fn the_site_is_seen_from_the_goals_centre_in_three_dimensions() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[2].line_of_sight = 2.0;
        (fixture.classes[4].unit_class, fixture.classes[4].tile_size) = (2, 2);
        let mut world = fixture.world(1);
        let site = world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        let citizen = world.spawn(1, 2, 33.5, 32.5, None).unwrap();
        let (site, at) = (*world.unit(site).unwrap(), world.index_of(citizen).unwrap());
        world.unit_mut(at).z = 0.0;
        let unit = world.units()[at as usize];
        assert_eq!(world.build_centre(&unit, &site), [31.5, 31.5, 0.0], "half the side each way");
        assert!(world.site_visible(&unit, &site), "within sight of the centre");
        world.unit_mut(at).z = 1.5;
        let unit = world.units()[at as usize];
        assert!(!world.site_visible(&unit, &site), "the height counts");
        // Once GetDestination found a standing point, the centre moves with it.
        world.unit_mut(at).goal =
            Goal { target: Target::build(site.id, false, site.class), ..unit.goal };
        world.unit_mut(at).approach = Some((29.0, 32.0));
        let unit = world.units()[at as usize];
        assert_eq!(world.build_centre(&unit, &site), [30.0, 33.0, 0.0], "the standing point's");
    }

    /// A builder that found no standing point walks to the point its goal was made with, a large
    /// site's own position on its tile's corner: `SnapLastWaypoint` (005ee3d2) reads the goal's
    /// point (slot 10, 0060aaf0) whether or not GetDestination (0060bec0) stored one. In a game
    /// against NeoEE (work seed 84005, tick 4317) the port's citizen made for the tile's centre.
    #[test]
    fn a_builder_without_a_standing_point_walks_to_the_made_point() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        (fixture.classes[4].unit_class, fixture.classes[4].tile_size) = (2, 2);
        let mut world = fixture.world(1);
        let site = world.spawn(1, 4, 30.0, 32.0, None).unwrap();
        let citizen = world.spawn(1, 2, 33.5, 33.5, None).unwrap();
        let at = world.index_of(citizen).unwrap();
        let target = world.build_target(site);
        world.push_goal(at, Goal { target, player: true, attempts: 0 }, false);
        let unit = world.units()[at as usize];
        assert_eq!(unit.approach, None, "no standing point yet");
        assert_eq!(world.snapped_point(&unit), Some([30.0, 32.0, 0.0]), "the site's position");
        world.unit_mut(at).approach = Some((31.0, 32.0));
        let unit = world.units()[at as usize];
        assert_eq!(world.snapped_point(&unit), Some([31.0, 32.0, 0.0]), "the standing point");
    }

    /// The way to a destroyed site leads to it while its body stands: GetDestination (0060bec0)
    /// asks the site it holds for its position with no life test. In a game against NeoEE (powers
    /// seed 905, tick 12,182) a citizen sent to repair a fallen building set out to it, where
    /// the port's went back to its resource at once.
    #[test]
    fn a_destroyed_site_still_leads_its_builder() {
        crate::behavior::with_citizen_script(
            |fixture| fixture.classes[4].unit_class = 2,
            |world| {
                let site = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
                let hall = world.index_of(site).unwrap();
                let tile = world.units()[hall as usize].tile();
                world.unit_mut(hall).hit_points = 0;
                world.kill(hall);
                assert!(!world.unit(site).unwrap().alive, "a body");
                let at = world.index_of(citizen).unwrap();
                let target = world.build_target(site);
                world.push_goal(at, Goal { target, player: true, attempts: 0 }, false);
                let unit = world.units()[at as usize];
                assert_eq!(world.destination(&unit), Some(tile), "the body's tile");
            },
        );
    }

    /// A site replaced this tick is the old one, dead where it stood, for the goal that holds it
    /// (0060bec0, 0060d4fd and `PopBuildQueue` 005ede39 ask only that it is there): it leads its
    /// builder, is seen, and is popped, as before the tech that replaced it.
    #[test]
    fn a_site_replaced_this_tick_still_leads_its_builder() {
        crate::behavior::with_citizen_script(
            |fixture| {
                fixture.classes[4].unit_class = 2;
                fixture.classes[2].line_of_sight = 6.0;
                fixture.classes.resize(6, crate::classes::Class::default());
                fixture.classes[5] = fixture.classes[4];
            },
            |world| {
                let site = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
                let at = world.index_of(citizen).unwrap();
                let target = world.build_target(site);
                world.push_goal(at, Goal { target, player: true, attempts: 0 }, false);
                let asked = |world: &mut World<'_>| {
                    let unit = world.units()[at as usize];
                    let seen = world.build_condition(at, 4022, &unit);
                    let ways = (world.destination(&unit), world.goal_raw_point(&unit));
                    (ways, seen, world.goal_destination(at), world.units()[at as usize].approach)
                };
                let before = asked(world);
                assert!(before.2.is_some() && before.1 == Some(true), "on its way, in sight");
                world.unit_mut(at).approach = None;
                world.added.ticking = true;
                world.convert_units(1, 4, 5);
                assert!(world.index_of(site).is_none(), "rebuilt under a new id");
                assert_eq!(asked(world), before, "the old one leads it the same way");
                let unit = world.units()[at as usize];
                assert_eq!(world.build_condition(at, 2001, &unit), Some(true), "but destroyed");
                assert_eq!(world.build_condition(at, 4001, &unit), Some(false), "not repaired");
                world.append_site(at, site);
                assert_eq!(world.pop_build(at), Some(site), "still in the world");
            },
        );
    }

    /// A builder on a long walk has an auto waypoint at its head and its build goal behind it.
    /// Planning the way to the waypoint leaves the build goal alone, so it keeps its standing
    /// point, and BuildSiteVisible (4022) goes on measuring from the centre that moved with it:
    /// from (33.5, 33.5) with sight 2 the centre (32, 33) of the point (31, 32) is seen
    /// (`1.5² + 0.5² ≤ 2² + 2`), where the made centre (31.5, 31.5) is not (`2² + 2²`). In a
    /// game against NeoEE a citizen of the port walked on past the site it should have seen.
    #[test]
    fn a_build_goal_behind_a_waypoint_keeps_its_standing_point() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[2].line_of_sight = 2.0;
        (fixture.classes[4].unit_class, fixture.classes[4].tile_size) = (2, 2);
        let mut world = fixture.world(1);
        let site = world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        let citizen = world.spawn(1, 2, 33.5, 33.5, None).unwrap();
        let at = world.index_of(citizen).unwrap();
        let goal = Goal { target: world.build_target(site), player: true, attempts: 0 };
        let unit = world.unit_mut(at);
        (unit.z, unit.goal, unit.approach) = (0.0, goal, Some((31.0, 32.0)));
        crate::routes::put_behind_waypoint(unit, (36, 36));
        assert_eq!(world.goal_destination(at), Some((36, 36)), "the waypoint's tile");
        assert_eq!(world.units()[at as usize].approach, Some((31.0, 32.0)), "still the order's");
        assert!(world.condition(at, 4022), "the order's site is seen");
        world.unit_mut(at).approach = None;
        assert!(!world.condition(at, 4022), "not from the centre it was made with");
    }

    /// The goal keeps what it was made with (`EEUGBuildRepair_0060bad0`): a build goal newly at
    /// the head forgets the standing point another goal stored; its class (`+0x40..+0x50`)
    /// stays when the site becomes a unit of another class, so the centre still moves by the
    /// old side (`ReplaceUnit` 0060d759 leaves the fields); and a goal whose site was emptied
    /// leads to its kept point, which a search leaves (`GetDestination` 0060bec0).
    #[test]
    fn the_build_goal_keeps_what_it_was_made_with() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        (fixture.classes[4].unit_class, fixture.classes[4].tile_size) = (2, 2);
        (fixture.classes[3].unit_class, fixture.classes[3].tile_size) = (2, 3);
        let mut world = fixture.world(1);
        let site = world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        let citizen = world.spawn(1, 2, 33.5, 32.5, None).unwrap();
        let at = world.index_of(citizen).unwrap();
        world.unit_mut(at).approach = Some((29.0, 32.0));
        let target = world.build_target(site);
        world.push_goal(at, Goal { target, player: true, attempts: 0 }, false);
        assert_eq!(world.units()[at as usize].approach, None, "the made point, not another's");
        assert_eq!(target.build_class(), Some(4), "the site's class");
        let site_at = world.index_of(site).unwrap();
        world.unit_mut(site_at).class = 3;
        world.unit_mut(at).approach = Some((29.0, 32.0));
        let (unit, site) = (world.units()[at as usize], world.units()[site_at as usize]);
        assert_eq!(world.build_centre(&unit, &site), [30.0, 33.0, 0.0], "the kept side's half");
        let Target::Build { repair, work, class, .. } = target else { unreachable!() };
        let emptied = Target::Build { site: super::super::NO_SITE, repair, work, class };
        world.unit_mut(at).goal.target = emptied;
        assert_eq!(world.goal_destination(at), Some((29, 32)), "the kept point's tile");
        assert_eq!(world.units()[at as usize].approach, Some((29.0, 32.0)), "still kept");
    }

    /// A repair goal keeps the place its ship had when the goal was made (`goal+0x20`,
    /// `EEUGBuildRepair_0060bad0`), and BuildSiteVisible (4022) measures from there after the
    /// ship has sailed (0060d580 reads `+0x2c`): from (32.5, 30.5) with sight 2 the centre
    /// (31, 31) of (30.5, 30.5) is seen (`1.5² + 0.5² ≤ 2² + 1`), that of (40.5, 30.5) is not.
    /// So it is while the goal waits behind another; a goal made after the ship sailed has the
    /// new place. In a battle against NeoEE (seed 4 of the fleets, tick 899) the port's citizen
    /// followed the ship with its eyes and stopped where NeoEE's walked on.
    #[test]
    fn a_repair_goal_keeps_the_place_its_ship_had() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[2].line_of_sight = 2.0;
        fixture.classes[1].tile_size = 1;
        assert!(fixture.classes[1].maximum_velocity > 0.0, "a site that moves");
        let mut world = fixture.world(1);
        let ship = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let citizen = world.spawn(1, 2, 32.5, 30.5, None).unwrap();
        let (at, sailing) = (world.index_of(citizen).unwrap(), world.index_of(ship).unwrap());
        world.unit_mut(at).z = 0.0;
        let goal = Goal { target: world.build_target(ship), player: true, attempts: 0 };
        world.push_goal(at, goal, false);
        assert!(world.condition(at, 4022), "beside the ship");
        world.unit_mut(sailing).x = 40.5;
        assert!(world.condition(at, 4022), "from where the ship was");
        let errand = Goal { target: Target::location(33, 30), player: false, attempts: 0 };
        world.push_goal(at, errand, true);
        assert!(!world.condition(at, 4022), "no build goal at the head");
        world.goal_come_up(at);
        assert!(world.condition(at, 4022), "the goal that waited has its point still");
        world.append_goal(at, goal);
        world.unit_mut(sailing).x = 30.5;
        world.goal_come_up(at);
        assert!(!world.condition(at, 4022), "appended while the ship was away");
    }

    /// The builder count and the second action's correction (0060d7a5, 0060bf56): a site's
    /// count is the goals on it that have acted; the first action of a goal keeps its share,
    /// the second adds twice its share less the first (100 alone, then 60 with a second
    /// builder: 20), later ones their share; a goal that is replaced counts no more, as its
    /// destructor lowers the count (0060bc04); and the work survives the save's word.
    #[test]
    fn builders_count_themselves_and_the_second_action_corrects_the_first() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let site = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let slot = |world: &mut World<'_>, x: f32| {
            let id = world.spawn(1, 2, x, 3.5, None).unwrap();
            let at = world.index_of(id).unwrap();
            world.unit_mut(at).goal =
                Goal { target: Target::build(site, false, 4), player: true, attempts: 0 };
            at
        };
        let (first, second) = (slot(&mut world, 5.5), slot(&mut world, 7.5));
        assert_eq!(world.builders_counted(site), 0, "nobody has acted");
        let before = world.count_builder(first);
        assert!(!before.counted);
        assert_eq!(world.builders_counted(site), 1, "the first counts itself");
        assert_eq!(world.smooth_share(first, before, 100), 100, "its first action");
        let before = world.count_builder(second);
        assert_eq!(world.builders_counted(site), 2, "and the second");
        assert_eq!(world.smooth_share(second, before, 60), 60, "the second's first action");
        let before = world.count_builder(first);
        assert!(before.counted, "counted once");
        assert_eq!(world.smooth_share(first, before, 60), 20, "twice 60 less 100");
        let before = world.count_builder(first);
        assert_eq!(world.smooth_share(first, before, 60), 60, "then its share");
        assert_eq!(world.builders_counted(site), 2, "still two");
        let Target::Build { work, .. } = world.units()[crate::map::index(first)].goal.target else {
            panic!("a build goal")
        };
        assert_eq!(super::super::Work::from_word(work.word()), Some(work), "the save's word");
        assert_eq!(super::super::Work::from_word(0x08), None, "a reserved bit");
        world.unit_mut(second).goal = Goal::default();
        assert_eq!(world.builders_counted(site), 1, "a replaced goal counts no more");
    }

    /// One build action (`EEUGBuildRepair::virtual_29` 0060d7a5) does no work while a
    /// cinematic plays (`DAT_00918ea0`, `World::cinematic`): the site stays at one hit point;
    /// once it is over the builder goes on, and the site's beginning (not a Wonder's) raises no
    /// begun line.
    #[test]
    fn a_cinematic_stops_the_builders() {
        with_fixture(
            |_| {},
            |world| {
                world.set_stockpile(0, [0, 0, 0, 20, 0, 0, 0]);
                let citizen = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                order(world, Action::Build { unit: citizen, class: 4, tile: (2, 5) });
                world.step();
                let [site] = sites(world)[..] else { panic!("one site") };
                world.cinematic = true;
                for _ in 0..400 {
                    world.step();
                }
                assert_eq!(world.unit(site).unwrap().hit_points, 1, "no work in a cinematic");
                world.cinematic = false;
                for _ in 0..400 {
                    world.step();
                }
                assert!(world.unit(site).unwrap().hit_points > 1, "the work goes on");
                assert_eq!(world.alerts().wonder_lines_since(0).1, 0, "not a Wonder");
            },
        );
    }

    /// A Wonder's site (its tech of kind 4) that begins raises the begun line its owner's
    /// rivals see (`virtual_29` 0060d7a5, string 0x770e), with its owner and class.
    #[test]
    fn a_wonder_that_begins_announces_itself() {
        with_fixture(
            |fixture| fixture.techs.iter_mut().find(|t| t.id == 9200).unwrap().kind = 4,
            |world| {
                let site = world.spawn(1, 4, 6.5, 6.5, Some(1)).unwrap();
                let at = world.index_of(site).unwrap();
                world.unit_mut(at).foundation = true;
                world.unit_mut(at).hit_points = 2;
                world.note_begun(at);
                let (lines, count) = world.alerts().wonder_lines_since(0);
                let lines: vec::Vec<_> = lines.copied().collect();
                assert_eq!(count, 1, "one beginning");
                assert_eq!((lines[0].owner, lines[0].class), (1, 4), "the owner and the class");
            },
        );
    }

    /// A build goal stays valid when its site is gone: its slot 28 (0060e247) asks the unit's
    /// class alone, so an advance that brings it up enters MoveToRepairSite, whose
    /// BuildingDestroyed condition (2001) then holds.
    #[test]
    fn a_build_goal_on_a_site_that_is_gone_still_starts() {
        with_fixture(
            |_| {},
            |world| {
                let builder = world.spawn(0, 2, 5.5, 5.5, None).unwrap();
                let site = world.spawn(0, 4, 2.5, 5.5, None).unwrap();
                let index = world.index_of(builder).unwrap();
                let target = world.build_target(site);
                world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
                // Nobody but a citizen or a fishing boat takes one: an airplane drops the build
                // its carrier's rally on a Dock left waiting (battle 1, tick 4,200).
                let mut soldier = *world.unit(builder).unwrap();
                soldier.class = 1;
                assert!(world.takes_work(world.unit(builder).unwrap()), "a citizen");
                assert!(!world.takes_work(&soldier), "a soldier");
                let at = world.index_of(site).unwrap();
                world.unit_mut(at).alive = false;
                assert_eq!(world.goal_start(index), Some(citizen::MOVE_TO_REPAIR_SITE));
                let unit = *world.unit(builder).unwrap();
                assert_eq!(world.build_condition(index, 2001, &unit), Some(true), "destroyed");
            },
        );
    }
}

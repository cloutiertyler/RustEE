//! Whether a gatherer's path reaches its target (`notes/citizens.md` 2.1, slots 3 and 18), and
//! the reach conditions of the gather and build goals: ResourceInRange (006111be) and
//! RepairSiteInRange (0060bc54, with the site reach 00631537; `notes/citizens.md` 3).
//!
//! When a path is delivered (`InstallDeliveredPath_004a2b29`), the goal's slot 18 is asked;
//! the gather goal's (`EEUGGather::CheckPathReachesTarget_00611065`) sets its byte `+0x04` to
//! whether the path's last point reaches what the goal walks to, by its mode: within a tile of
//! the waiting spot, within the storage's inner radius times √2 of the storage, or within the
//! gather reach of the resource (`GatherDistanceWithinReach_006315b7`). The evaluator's first
//! step (`notes/actions.md` 4, step 1) asks the goal's slot 3 (006129cc) for a citizen or a
//! fishing boat (unit classes 6 and 22, `u+0x347`) whose goal gathers: with the byte clear, the
//! unit goes Idle and nothing else is evaluated that tick.
//!
//! **[port]** The path's last point is the goal's standing point when the search ends on its
//! tile (the original's path ends on the destination point itself, `crate::behavior::approach`),
//! else the centre of the tile the search ends on (the port keeps only its first tiles as
//! waypoints). The waiting spot, the storage and the resource are tested as read; the resource
//! by the gather reach (`FUN_00631777` → `GatherDistanceWithinReach_006315b7`): `4d² <
//! ((1.42 × 0.05 + r + r') × 1.42)²`, `d²` from the resource's position (a simple one's tile
//! centre) to the point, stored, `r` the larger inner radius of the two (1 for a tree), `r'`
//! the gatherer's (1 for a fishing boat). neoee-26's fishing boat 0x0200001d (parity 7.21)
//! planned three tiles to a standing point 1.6 tiles from its fish, short of that reach, and
//! went Idle.

use super::{Mode, Target};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// √2 as the storage tests load it (`DAT_0082c5bc`, the `f32` 1.4142135).
const ROOT_TWO: f32 = core::f32::consts::SQRT_2;

const _: () = assert!(ROOT_TWO * ROOT_TWO > 1.999 && ROOT_TWO * ROOT_TWO < 2.001);

/// The unit classes the evaluator asks first (`u+0x347`): citizens and fishing boats.
const GATHERER_CLASSES: [i32; 2] = [6, FISHING_BOAT];

/// Fishing boats' unit class, whose gather reach takes a radius of 1 (`006315b7`).
const FISHING_BOAT: i32 = 22;

/// The site reach's slack and its scale (`FUN_00631537`: `DAT_00833ae0` 1.42 times
/// `DAT_00825508` 0.05), its outer factor (`DAT_00833ae4`, 1.5, where the gather reach's
/// `DAT_00833ae8` is 1.42) and the four the squared distance is scaled by (`DAT_00825988`).
const SITE_REACH_SLACK_SCALE: f32 = f32::from_bits(0x3fb5_c28f);
const SITE_REACH_SLACK: f32 = f32::from_bits(0x3d4c_cccd);
const SITE_REACH_SCALE: f32 = 1.5;
const SITE_FOUR: f32 = 4.0;

const _: () = assert!(SITE_REACH_SLACK_SCALE > 1.419 && SITE_REACH_SLACK_SCALE < 1.421);
const _: () = assert!(SITE_REACH_SLACK > 0.049 && SITE_REACH_SLACK < 0.051);

/// The ids a gather goal holds, as [`Unit::short_path`] remembers them (`u32::MAX` for none).
pub(crate) fn gather_ids(target: &Target) -> Option<(u32, u32)> {
    let ids = match *target {
        Target::Gather { resource, storage, .. } => {
            Some((resource.unwrap_or(u32::MAX), storage.unwrap_or(u32::MAX)))
        }
        _ => None,
    };
    assert!(ids.is_some() == matches!(target, Target::Gather { .. }));
    ids
}

impl World<'_> {
    /// After a path is planned for unit `index` ending on tile `end`: a gather goal at the head
    /// records whether that end reaches its target (`CheckPathReachesTarget_00611065`, the head
    /// goal's slot 18, called at 004a3114). Any other head judges nothing, and a gather goal
    /// waiting behind it keeps the answer it had: a citizen whose path fell short, sent walking
    /// before his next update, goes Idle when the gather comes up again (emulated NeoEE, work
    /// game 87012: judged in tick 11228, Idle in 11254).
    pub(crate) fn check_path_reaches(&mut self, index: u32, end: (u32, u32)) {
        assert!(end.0 < self.map().side() && end.1 < self.map().side(), "an end on the map");
        let unit = self.units()[crate::map::index(index)];
        let Some(ids) = gather_ids(&unit.goal.target) else { return };
        let short = !self.path_end_reaches(&unit, end);
        self.unit_mut(index).short_path = short.then_some(ids);
        assert!(short || self.units()[crate::map::index(index)].short_path.is_none(), "it reaches");
    }

    /// `goal` of unit `index` is destroyed, and with it the answer it held (`EEUGGather+0x04`):
    /// the next goal for the same resource is made answering yes (006283ab), whatever took the
    /// last away. A citizen stopped in the tick after his path fell short and sent back to the
    /// same resource asks for a path again (emulated NeoEE, work game 88010, tick 2708).
    pub(crate) fn short_path_dropped(&mut self, index: u32, goal: &super::Goal) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.unit_mut(index);
        if unit.short_path.is_some() && unit.short_path == gather_ids(&goal.target) {
            unit.short_path = None;
        }
        let held = unit.short_path;
        assert!(held.is_none() || held != gather_ids(&goal.target), "gone with its goal");
    }

    /// A gather goal of unit `index` changed from `from` to `to` in place keeps the answer it held:
    /// `SetResource` (0061133c), `SetStorage` (0061135d) and a unit's replacement (006117d2) leave
    /// `EEUGGather+0x04`, which only a new path or a new goal sets. A citizen whose path fell short,
    /// told to drop its load off before its next turn, still goes Idle in that turn (party 8204,
    /// tick 18,705).
    pub(crate) fn short_path_follows(&mut self, index: u32, from: &Target, to: &Target) {
        let unit = self.unit_mut(index);
        if unit.short_path.is_some() && unit.short_path == gather_ids(from) {
            unit.short_path = gather_ids(to);
        }
        assert!(gather_ids(from).is_none() || gather_ids(to).is_some(), "a gather goal stays one");
        let same = gather_ids(from) == gather_ids(to);
        assert!(
            same || unit.short_path.is_none() || unit.short_path != gather_ids(from),
            "moved on"
        );
    }

    /// Changes the gather goal at the head of unit `index`'s goals to `target`, its resource,
    /// storage or mode other than they were: the goal's point and its last path's answer stay.
    pub(crate) fn turn_gather(&mut self, index: u32, target: Target) {
        self.hold_gather_point(index);
        let before = self.units()[crate::map::index(index)].goal.target;
        assert!(matches!(before, Target::Gather { .. }), "a gather goal to change");
        assert!(matches!(target, Target::Gather { .. }), "and to keep");
        self.short_path_follows(index, &before, &target);
        self.unit_mut(index).goal.target = target;
    }

    /// The evaluator's first step: whether unit `index` is a gatherer whose gather goal's last
    /// path falls short, so that it goes Idle instead of evaluating (slot 3, 006129cc).
    pub(crate) fn path_falls_short(&self, unit: &Unit) -> bool {
        let Some(ids) = unit.short_path else { return false };
        let gatherer = GATHERER_CLASSES.contains(&self.class_of(unit).unit_class);
        let short = gatherer && gather_ids(&unit.goal.target) == Some(ids);
        assert!(!short || matches!(unit.goal.target, Target::Gather { .. }));
        assert!(ids != (u32::MAX, u32::MAX) || !short || unit.goal.is_some());
        short
    }

    /// Whether a path ending on tile `end` reaches the gather goal's target, by its mode.
    #[allow(clippy::cast_precision_loss, reason = "tiles under 512")]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a point on the map"
    )]
    fn path_end_reaches(&self, unit: &Unit, end: (u32, u32)) -> bool {
        let Target::Gather { resource, storage, mode } = unit.goal.target else { return true };
        let centre = (end.0 as f32 + 0.5, end.1 as f32 + 0.5);
        let on_end = |(x, y): &(f32, f32)| (*x as u32, *y as u32) == end;
        // The path's last waypoint, snapped to the goal's raw point on its tile (slot 10).
        let point = super::points::raw_point(unit).filter(on_end).unwrap_or(centre);
        let squared =
            |(x, y): (f32, f32)| (x - point.0) * (x - point.0) + (y - point.1) * (y - point.1);
        let reaches = match mode {
            // The spot's height drops out: a waypoint's height is 0 (`DAT_00824e64`), and the
            // original then compares at height 0.
            Mode::Waiting => unit.spot.is_some_and(|(x, y, _)| squared((x, y)) < 1.0),
            Mode::Storage => storage
                .and_then(|s| self.unit_or_replaced(s))
                .is_some_and(|s| self.point_in_storage_reach(&s, point)),
            Mode::Resource => resource
                .and_then(|r| self.unit(r))
                .is_some_and(|r| self.point_in_gather_reach(unit, r, point)),
        };
        assert!(point.0 > 0.0 && point.1 > 0.0, "a tile centre");
        reaches
    }

    /// Whether `point` lies within the storage's reach (`FUN_006113bd`):
    /// `d² ≤ (r × √2)²`, `r` the storage's inner collision radius, on the x87 stack.
    pub(crate) fn point_in_storage_reach(&self, storage: &Unit, point: (f32, f32)) -> bool {
        let dy = X87::load(storage.y) - X87::load(point.1);
        let dx = X87::load(storage.x) - X87::load(point.0);
        let reach = X87::load(self.class_of(storage).inner_collision_sphere) * X87::load(ROOT_TWO);
        let within = (dy * dy + dx * dx).double() <= (reach * reach).double();
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        assert!(storage.x.is_finite() && storage.y.is_finite(), "a placed storage");
        within
    }

    /// StorageInRange (`EEUGGather::StorageInRange` 0061137e): the squared distance between
    /// the unit and the storage at most `r² × √2` (the radius squared, then scaled; not
    /// `(r × √2)²`), on the x87 stack.
    pub(crate) fn unit_in_storage_reach(&self, unit: &Unit, storage: &Unit) -> bool {
        let dy = X87::load(unit.y) - X87::load(storage.y);
        let dx = X87::load(unit.x) - X87::load(storage.x);
        let radius = X87::load(self.class_of(storage).inner_collision_sphere);
        let within = (dy * dy + dx * dx).double() <= (radius * radius * ROOT_TWO).double();
        assert!(unit.x.is_finite() && unit.y.is_finite(), "a placed unit");
        assert!(storage.x.is_finite() && storage.y.is_finite(), "a placed storage");
        within
    }

    /// Whether `point` lies within `gatherer`'s reach of `resource` (`FUN_00631777`): the
    /// resource's position (a simple unit's tile corner plus 0.5, a complex unit's own) and the
    /// point, `GE2DPoint::DistanceToSquared` stored as the `f32` passed on, put to
    /// `GatherDistanceWithinReach_006315b7` with the larger inner radius (1 for a tree) and the
    /// gatherer's (1 for a fishing boat). A complex resource with no hit points and a model (a
    /// carcass) is measured from its dead aim point (00631813..0063183c: the graphic's `+0x164`
    /// times the scale through the transformation, `World::spot_centre`); 00631634, the unit's
    /// own reach, has the same branch.
    pub(crate) fn point_in_gather_reach(
        &self,
        gatherer: &Unit,
        resource: &Unit,
        point: (f32, f32),
    ) -> bool {
        let class = self.class_of(resource);
        let position = if crate::units::is_complex(class, resource.class) {
            // At no hit points with a model, the carcass's dead aim point (00631813..0063183c).
            self.spot_centre(resource)
        } else {
            let (x, y) = resource.tile();
            #[allow(clippy::cast_precision_loss, reason = "tiles under 512, as fild loads them")]
            let corner = (x as f32 + 0.5, y as f32 + 0.5);
            corner
        };
        let (dx, dy) = (X87::load(point.0) - position.0, X87::load(point.1) - position.1);
        let squared = (dx * dx + dy * dy).store();
        let own = self.class_of(gatherer);
        let larger = class.inner_collision_sphere.max(own.inner_collision_sphere);
        // The tree flag (`class+0x619`) stands for every wood resource, as the standing
        // points take it (`crate::behavior::approach`).
        let larger = if class.resource_type == 3 { 1.0 } else { larger };
        let gatherer_radius =
            if own.unit_class == FISHING_BOAT { 1.0 } else { own.inner_collision_sphere };
        let within = super::melee::within_reach(squared, larger, gatherer_radius);
        assert!(squared >= 0.0, "a square");
        assert!(larger >= own.inner_collision_sphere || class.resource_type == 3, "the larger");
        within
    }

    /// ResourceInRange (4009, `EEUGGather::ResourceInRange` 006111be) for the gatherer at
    /// `index`: on a Farm, whether the Farm is listed on the gatherer's own tile
    /// (`FUN_0051a037` on the tile's object list; a Farm is listed on its whole footprint,
    /// `crate::contacts`); on anything else, the gather reach from the gatherer's position
    /// (`FUN_00631634`, which measures as `FUN_00631777` does with the unit's position as the
    /// point). In range, any gatherer but a fishing boat turns to the resource (`FUN_005f0b9c`).
    pub(crate) fn resource_in_range(&mut self, index: u32, resource: &Unit) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let in_range = if resource.class == crate::units::FARM {
            self.index_of(resource.id).is_some_and(|at| self.lists_unit(at, unit.tile()))
        } else {
            self.point_in_gather_reach(&unit, resource, (unit.x, unit.y))
        };
        let boat = self.class_of(&unit).unit_class == FISHING_BOAT;
        if in_range && !boat {
            if let Some(at) = self.index_of(resource.id).filter(|at| *at != index) {
                self.face_unit(index, at);
            }
        }
        assert!(resource.id != unit.id, "a gatherer is not its resource");
        assert!(self.units()[crate::map::index(index)].tile() == unit.tile(), "it stays put");
        in_range
    }

    /// Whether the unit in slot `at` is on tile `tile`'s object list (`FUN_0051a037`): on the
    /// square of its footprint side from its anchor, as its hot record keeps them
    /// (`crate::contacts`, [`World::listed_on`]); a deleted or held unit is listed nowhere.
    fn lists_unit(&self, at: u32, tile: (u32, u32)) -> bool {
        let hot = self.hot[crate::map::index(at)];
        if hot.tile == crate::contacts::END || self.units()[crate::map::index(at)].deleted {
            return false;
        }
        let corner = (hot.tile % 512, hot.tile / 512);
        let side = u32::from(hot.footprint);
        let listed = (corner.0..corner.0 + side).contains(&tile.0)
            && (corner.1..corner.1 + side).contains(&tile.1);
        assert!(side >= 1, "a unit covers a tile");
        assert!(corner.0 < 512 && corner.1 < 512, "an anchor on the map");
        listed
    }

    /// RepairSiteInRange (4014, `EEUGBuildRepair::RepairSiteInRange_0060bc54`) for the
    /// builder at `index`: a site with parts after it is worked at the part
    /// [`World::pick_gate_part`] picks (`FUN_006311a8`); the builder must be within the site
    /// reach of that part ([`World::within_site_reach`]) and, unless the part is a Farm, stand
    /// on one of its work tiles: the ring round its footprint with every corner, an Airport's
    /// round its runway (class slot 17 with the flag 1, `World::surrounding_tiles`, as the
    /// standing points list it, `crate::behavior::approach`).
    pub(crate) fn repair_site_in_range(&self, index: u32, site: &Unit) -> bool {
        let Some(mut at) = self.index_of(site.id) else { return false };
        if site.next != 0 {
            let Some(part) = self.pick_gate_part(index, at) else { return false };
            at = part;
        }
        let (unit, part) =
            (self.units()[crate::map::index(index)], self.units()[crate::map::index(at)]);
        if !self.within_site_reach(&unit, &part) {
            return false;
        }
        if part.class == crate::units::FARM {
            return true;
        }
        let mut ring = super::places::Ring::new();
        self.surrounding_tiles(&part, &mut ring);
        let (x, y) = unit.tile();
        let tile = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"));
        let on = ring.tiles().contains(&tile);
        assert!(!on || ring.count > 0, "on the ring");
        // `EEMRepairUnit::Execute` (004bb27c) tests no more of its site than that it is there, so
        // a citizen told to repair itself is its own site: it stands inside the ring, never on it.
        assert!(!on || index != at, "nobody stands on the ring round itself");
        on
    }

    /// The site reach (`FUN_00631537`), on the x87 stack: `4·d²` against
    /// `((1.42 · 0.05 + r + R) · 1.5)²`, strictly, `d²` between the two positions unstored
    /// (`FUN_00406d5e`), `r` the builder's inner radius and `R` the part's, 1 for a wall piece
    /// (`class+0x612`) and at least 1.
    pub(crate) fn within_site_reach(&self, builder: &Unit, part: &Unit) -> bool {
        let class = self.class_of(part);
        let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, part.class);
        let radius = if wall { 1.0 } else { class.inner_collision_sphere };
        let radius = if radius < 1.0 { 1.0 } else { radius };
        let own = self.class_of(builder).inner_collision_sphere;
        let dy = X87::load(builder.y) - part.y;
        let dx = X87::load(builder.x) - part.x;
        let scaled = (dy * dy + dx * dx) * SITE_FOUR;
        let reach = (X87::load(SITE_REACH_SLACK_SCALE) * SITE_REACH_SLACK + own + radius)
            * SITE_REACH_SCALE;
        let within = scaled < reach * reach;
        assert!(radius >= 1.0, "a part counts at least a tile");
        assert!(builder.x.is_finite() && part.x.is_finite(), "placed units");
        within
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::Goal;

    /// A citizen carrying to a storage of inner radius 1.5: a path ending beside it reaches it,
    /// one ending five tiles off falls short, and only then does the evaluator's first step
    /// hold; a new gather goal forgets the answer.
    #[test]
    fn a_path_short_of_the_storage_holds_the_citizen() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].unit_class = 6;
        fixture.classes[4].inner_collision_sphere = 1.5;
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
        let hall = world.spawn(1, 4, 8.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: None, storage: Some(hall), mode: Mode::Storage };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        world.check_path_reaches(index, (7, 6));
        let unit = world.units()[crate::map::index(index)];
        assert!(!world.path_falls_short(&unit), "beside the storage");
        world.check_path_reaches(index, (3, 6));
        let unit = world.units()[crate::map::index(index)];
        assert!(world.path_falls_short(&unit), "five tiles off");
        let other = Target::Gather { resource: None, storage: None, mode: Mode::Storage };
        world.unit_mut(index).goal = Goal { target: other, player: false, attempts: 0 };
        let unit = world.units()[crate::map::index(index)];
        assert!(!world.path_falls_short(&unit), "another goal");
    }

    /// A gather goal keeps its answer while another goal walks ahead of it, whatever paths that
    /// one is given (only the head's slot 18 is called, and a location goal's judges nothing):
    /// when it comes up again the citizen goes Idle.
    #[test]
    fn a_waiting_errand_keeps_its_answer() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].unit_class = 6;
        fixture.classes[4].inner_collision_sphere = 1.5;
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
        let hall = world.spawn(1, 4, 8.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: None, storage: Some(hall), mode: Mode::Storage };
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        world.check_path_reaches(index, (3, 6));
        let walk = Goal { target: Target::location(1, 1), player: false, attempts: 0 };
        world.push_goal(index, walk, true);
        world.check_path_reaches(index, (1, 1));
        let unit = world.units()[crate::map::index(index)];
        assert!(!world.path_falls_short(&unit), "the walk's own answer is yes");
        assert_eq!(world.goal_come_up(index).target, target, "the errand again");
        let unit = world.units()[crate::map::index(index)];
        assert!(world.path_falls_short(&unit), "judged before the walk");
        world.goal_come_up(index);
        assert_eq!(world.units()[crate::map::index(index)].short_path, None, "gone with it");
    }

    /// The answer goes with its goal however the goal goes: a citizen whose path fell short is
    /// stopped, or given another order, before his next update, and the same errand given again
    /// is a new goal, which is made answering yes (`EEUnitGoal` 006283ab).
    #[test]
    fn a_stopped_errand_given_again_asks_for_its_own_path() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].unit_class = 6;
        fixture.classes[4].inner_collision_sphere = 1.5;
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
        let hall = world.spawn(1, 4, 8.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: None, storage: Some(hall), mode: Mode::Storage };
        let goal = Goal { target, player: true, attempts: 0 };
        let drops: [fn(&mut World<'_>, u32); 2] = [
            |world, index| world.clear_goals(index),
            |world, index| {
                let away = Goal { target: Target::location(1, 1), player: true, attempts: 0 };
                world.push_goal(index, away, false);
            },
        ];
        for dropped in drops {
            world.unit_mut(index).goal = goal;
            world.check_path_reaches(index, (3, 6));
            let unit = world.units()[crate::map::index(index)];
            assert!(world.path_falls_short(&unit), "five tiles off");
            dropped(&mut world, index);
            world.push_goal(index, goal, false);
            let unit = world.units()[crate::map::index(index)];
            assert!(!world.path_falls_short(&unit), "a new goal, not judged yet");
        }
    }

    /// The answer is the goal's own: a new resource, a new storage or both in the same goal
    /// leave it (0061133c, 0061135d), as does the storage's replacement by another unit.
    #[test]
    fn a_goal_changed_in_place_keeps_its_answer() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].unit_class = 6;
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
        let hall = world.spawn(1, 4, 8.5, 6.5, None).unwrap();
        let tree = world.spawn(0, 3, 5.5, 8.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: None, storage: Some(hall), mode: Mode::Storage };
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        world.check_path_reaches(index, (3, 6));
        let falls =
            |world: &World<'_>| world.path_falls_short(&world.units()[crate::map::index(index)]);
        assert!(falls(&world), "far from the storage");
        let both =
            Target::Gather { resource: Some(tree), storage: Some(hall), mode: Mode::Resource };
        world.turn_gather(index, both);
        assert!(falls(&world), "another resource");
        let delivers =
            Target::Gather { resource: Some(tree), storage: Some(hall), mode: Mode::Storage };
        world.turn_gather(index, delivers);
        assert!(falls(&world), "only the mode changed");
        world.turn_gather(index, both);
        world.retarget_gather(index, tree);
        assert!(falls(&world), "no storage");
        world.check_path_reaches(index, (5, 8));
        assert!(!falls(&world), "a new path is judged anew");
        world.turn_gather(index, target);
        assert!(!falls(&world), "and that answer stays as well");
    }

    /// The gather reach (`FUN_00631777`, `006315b7`) for a fishing boat of inner radius 0.5,
    /// whose own radius counts as 1, so the reach is `(0.071 + 0.5 + 1) × 1.42`, about 2.23,
    /// and `d²` must stay under a quarter of its square, about 1.24: neoee-26's standing point
    /// 1.6 tiles from the fish falls short, one 0.88 off reaches; a complex resource is
    /// measured from its position, a simple one from its tile's centre, so the same point is
    /// short of the one and within reach of the other.
    #[test]
    fn a_boat_reaches_its_fish_as_the_original_measures() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].unit_class = FISHING_BOAT;
        fixture.classes[2].inner_collision_sphere = 0.5;
        fixture.classes[1].inner_collision_sphere = 0.3;
        fixture.classes[1].resource_type = 2;
        fixture.classes[4].unit_class = 1;
        fixture.classes[4].inner_collision_sphere = 0.3;
        fixture.classes[4].resource_type = 2;
        fixture.classes[4].tile_size = 1;
        let mut world = fixture.world(1);
        let boat = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        let fish = world.spawn(0, 1, 6.119_48, 4.500_75, None).unwrap();
        let (boat, fish) = (*world.unit(boat).unwrap(), *world.unit(fish).unwrap());
        assert!(!world.point_in_gather_reach(&boat, &fish, (7.45, 5.45)), "neoee-26's point");
        assert!(world.point_in_gather_reach(&boat, &fish, (6.9, 4.9)), "0.88 off");
        assert!(!world.point_in_gather_reach(&boat, &fish, (7.3, 4.5)), "1.18 off the fish");
        let bush = world.spawn(0, 4, 6.2, 4.3, None).unwrap();
        let bush = *world.unit(bush).unwrap();
        assert_eq!(bush.tile(), (6, 4), "on the fish's tile");
        assert!(world.point_in_gather_reach(&boat, &bush, (7.3, 4.5)), "0.8 off its centre");
    }

    /// ResourceInRange (006111be): a tree, measured from its tile's centre with the tree's
    /// radius of 1 and the citizen's 0.3, is in range under `0.71 × 1.371` tiles, about 0.97,
    /// so 0.9 off is in and a tile off is not; a Farm is in range only from a tile of its own
    /// footprint, however near the citizen stands; in range, the citizen turns to it.
    #[test]
    fn a_gatherer_is_in_range_of_a_tree_by_reach_and_of_a_farm_by_its_tiles() {
        let mut fixture = crate::world::tests::Fixture::new();
        super::super::farms::tests::with_farms(&mut fixture);
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 5.5, 5.5, None).unwrap();
        let near = world.spawn(1, 2, 6.4, 5.5, None).unwrap();
        let far = world.spawn(1, 2, 6.5, 5.5, None).unwrap();
        let tree = *world.unit(tree).unwrap();
        let (near, far) = (world.index_of(near).unwrap(), world.index_of(far).unwrap());
        assert!(world.resource_in_range(near, &tree), "0.9 off the tree");
        assert!(!world.resource_in_range(far, &tree), "a tile off the tree");
        let farm = world.spawn(1, crate::units::FARM, 8.0, 6.0, None).unwrap();
        let farm = *world.unit(farm).unwrap();
        let on = world.spawn(1, 2, 7.5, 5.5, None).unwrap();
        let beside = world.spawn(1, 2, 9.2, 5.5, None).unwrap();
        let (on, beside) = (world.index_of(on).unwrap(), world.index_of(beside).unwrap());
        let before = world.units()[crate::map::index(on)].yaw;
        assert!(world.resource_in_range(on, &farm), "on the farm's corner tile");
        assert!(world.units()[crate::map::index(on)].yaw != before, "it turns to the farm");
        assert!(!world.resource_in_range(beside, &farm), "a tile past it, though near");
    }

    /// RepairSiteInRange (0060bc54): a town center of inner radius 3 reaches
    /// `(0.071 + 0 + 3) × 1.5` over two, about 2.3 tiles, from its centre, and the builder must
    /// stand on the ring round its footprint: on the ring two tiles off holds, inside the
    /// footprint one tile off does not, nor the ring three tiles off; a Farm is worked from its
    /// own tiles.
    #[test]
    fn a_builder_works_a_site_from_its_ring_within_reach() {
        let mut fixture = crate::world::tests::Fixture::new();
        super::super::farms::tests::with_farms(&mut fixture);
        let mut world = fixture.world(1);
        let hall = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let hall = *world.unit(hall).unwrap();
        let slot = |world: &mut World<'_>, x: f32, y: f32| {
            let id = world.spawn(1, 2, x, y, None).unwrap();
            world.index_of(id).unwrap()
        };
        let ring = slot(&mut world, 8.5, 6.5);
        let inside = slot(&mut world, 7.5, 6.5);
        let off = slot(&mut world, 9.5, 6.5);
        assert!(world.repair_site_in_range(ring, &hall), "on the ring, two tiles off");
        assert!(!world.repair_site_in_range(inside, &hall), "within reach, off the ring");
        assert!(!world.repair_site_in_range(off, &hall), "out of reach");
        // A repair order names a citizen of the selection too (`cargo edges` seeds 46 and 59).
        let own = world.units()[crate::map::index(ring)];
        assert!(!world.repair_site_in_range(ring, &own), "itself: within reach, off the ring");
        let farm = world.spawn(1, crate::units::FARM, 3.0, 9.0, None).unwrap();
        let farm = *world.unit(farm).unwrap();
        let farmer = slot(&mut world, 3.5, 9.5);
        assert!(world.repair_site_in_range(farmer, &farm), "on the farm");
    }
}

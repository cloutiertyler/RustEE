//! Gather-goal conditions as `EEUGGather::EvaluateCondition` (00611420) answers them, read in
//! the disassembly (00611420 to 00611801), where the port's had stand-ins:
//!
//! - **Gone.** The hook tests its resource and storage pointers two ways: "found" is a
//!   non-null pointer (NewResourceFound 4006, StorageFound 4011, and the resource of
//!   ResourceAccessible, IsTree, OpenPositionAvailable, IsFarm), "present" is one whose
//!   `RTSUnit+0x2b` is still set (ResourceDepleted 4008, ResourceInRange 4009, StorageInRange
//!   4010, StorageDestroyed 4020). `+0x2b` is `mIsValid`, cleared only by `RTSUnit::Invalidate`
//!   (00628b8e, unit slot 1), which `EEPlayer::DeleteQueuedUnits` (0055f947) calls: the goal's
//!   counted reference keeps a dead unit readable, so a body or a felled tree is present until
//!   it is deleted ([`crate::units::Unit::deleted`]). StorageDestroyed is then a gone storage
//!   or one without hit points (`+0x3c`).
//! - **ResourceCapacityFilled** (4003, 0x6114b7): the stats' carry capacity (`stats+0x14c`) is
//!   an integer, compared with the load (`u+0x40`) as integers: `capacity ≤ load`. A class
//!   that carries nothing is full at once.
//! - **ResourceAccessible** (4026, 0x611580 to 0x6115ef): a citizen (unit class 6) needs a
//!   resource whose tile (`[res+0x14]`, the anchor tile record `FUN_00628f47` keeps) is not of
//!   tile class 1, a fishing boat (unit class 22) one whose tile is; any other unit never. Then
//!   the two tiles' areas must be one (`FUN_0061296a`, `GetTileAreaId_00412f4c` on each) and
//!   the resource must have a free approach point (`HasFreeApproachPoint_005ffe43`).
//! - **The goal's point** (`+0x20..+0x28`). `EEUGGather::EEUGGather` (0060f6a4) makes it the
//!   centre of the tile (`+0x1c`, `+0x20`: the anchor, a footprint's low corner) of the
//!   resource it is given, else of the storage, with the ground's height there
//!   (`EEMap::TileCentrePosition_0051200b`), and (0, 0, 0) with neither; only
//!   `FindWaitingSpot` (0060fe7e) writes it again. Changing the resource or storage
//!   (`SetResource` 0061133c, `SetStorage` 0061135d) leaves it. The point is the goal's: the
//!   port keeps the head's in the unit's [`crate::units::Unit::spot`] and each waiting goal's
//!   beside it in the queue ([`crate::goal_queues::Spot`]). A goal pushed or appended is made
//!   with its point ([`World::made_spot`]), the interrupted head waits with the point it had,
//!   and a goal that comes up brings its own, so a gather queued behind another (with Shift)
//!   keeps the point of the resource as it was when ordered. A waiting spot found replaces the
//!   head's. A goal restored from the original's file (`crate::restore`), the head and each
//!   one queued, takes the point its record holds (`EEUGGather::Restore` 00610679 reads it
//!   into `+0x20`); one without a point of the map takes the made point from its resource or
//!   storage, held before either changes ([`World::hold_gather_point`]).
//! - **WaitingAreaInRange** (4027, the 0xfbb case): the unit's tile is the floor of the goal's
//!   point (`+0x20`, `+0x24`), with no resource needed.
//! - **BlockedByWall** (2042, case 0x7fa), which `Generic Attack.tai`'s rows ask of a citizen:
//!   `FindLineOfFireBlocker_00637f5a` from the unit to its resource in resource mode (`+0x40`;
//!   false without one), else to its storage (false without one).
//! - **CannotPathToTarget** (8011, case 0x1f4b): `PathTileDistanceToPoint_00635924` with 16
//!   expansions and no wall modifier, from the unit's tile to its resource's tile in resource
//!   mode, else its storage's, else, waiting (`+0x41`), the floor of the goal's point; it holds
//!   when the search does not reach (10000, `DAT_00831b70`). With no tile to go to it is false.

use super::{Mode, Target};
use crate::units::Unit;
use crate::world::World;

/// A point with its height.
pub(crate) type Point3 = (f32, f32, f32);
/// A gather goal's resource and storage, found by their pointers.
type Pair = (Option<Unit>, Option<Unit>);

/// What `PathTileDistanceToPoint_00635924` answers when its search does not reach
/// (`DAT_00831b70`, 10000.0).
const UNREACHED: f32 = 10_000.0;

/// The citizens' unit class (`class+0x4b4`).
const CITIZEN_CLASS: i32 = 6;
/// The fishing boats' unit class.
const FISHING_CLASS: i32 = 22;
/// The tile class of water a fishing boat fishes (`RTSTile+0x04`).
const FISHING_TILE_CLASS: u8 = 1;

const _: () = assert!(CITIZEN_CLASS != FISHING_CLASS);

impl World<'_> {
    /// ResourceCapacityFilled (4003): the integer capacity at most the load.
    pub(super) fn capacity_filled(&self, unit: &Unit) -> bool {
        let capacity = self.class_of(unit).carry_capacity;
        // Stats `+0x14c` is an integer; the port keeps the capacity whole in a float.
        #[allow(clippy::cast_possible_truncation, reason = "a whole capacity, clamped")]
        let whole = capacity.clamp(0.0, 1.0e9) as i64;
        let filled = whole <= i64::from(unit.load);
        assert!(whole >= 0, "a capacity is not negative");
        assert!(filled == (whole <= i64::from(unit.load)), "the integers compared");
        filled
    }

    /// ResourceAccessible (4026) for `unit` and its goal's `resource` (see the module).
    pub(super) fn resource_accessible(&self, unit: &Unit, resource: &Unit) -> bool {
        let (x, y) = self.anchor_tile(resource);
        let water = self.map.tile(x, y).is_some_and(|t| t.class == FISHING_TILE_CLASS);
        let kind = match self.class_of(unit).unit_class {
            CITIZEN_CLASS => !water,
            FISHING_CLASS => water,
            _ => false,
        };
        if !kind {
            return false;
        }
        let same_area =
            self.area_at(self.anchor_tile(unit)) == self.area_at(self.anchor_tile(resource));
        let accessible = same_area && self.approachable(unit, resource);
        assert!(!accessible || same_area, "one area");
        assert!(!accessible || kind, "a unit of the right kind");
        assert!(resource.id != unit.id, "a unit is not its own resource");
        accessible
    }

    /// The point a gather goal is made with on `resource`, else `storage` (see the module). One
    /// that stands off the map, as an animal slid past its edge may, has no tile to give a
    /// centre, and the point stays 0 (`TileCentrePosition_0051200b` answers false).
    pub(crate) fn made_gather_point(&self, resource: Option<u32>, storage: Option<u32>) -> Point3 {
        let with =
            resource.and_then(|id| self.unit(id)).or_else(|| storage.and_then(|id| self.unit(id)));
        let mut point = [0.0f32; 3];
        if let Some(with) = with {
            let (x, y) = self.anchor_tile(with);
            let tile = (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"));
            let found = self.tile_centre(tile, &mut point);
            assert!(!found || (point[0] >= 0.5 && point[1] >= 0.5), "a tile's centre");
            assert!(found || point == [0.0; 3], "no tile, no point");
        }
        assert!(point.iter().all(|v| v.is_finite()), "a point");
        (point[0], point[1], point[2])
    }

    /// The point `goal` is made with: a gather goal's (0060f6a4), none for every other goal.
    pub(crate) fn made_spot(&self, goal: &super::Goal) -> crate::goal_queues::Spot {
        let made = match goal.target {
            Target::Gather { resource, storage, .. } => {
                Some(self.made_gather_point(resource, storage))
            }
            _ => None,
        };
        assert!(made.is_none() || goal.is_some(), "only a goal is made with a point");
        assert!(made.is_none_or(|(x, y, _)| x >= 0.0 && y >= 0.0), "a point of the map");
        made
    }

    /// A gather goal's point (`+0x20..+0x28`): the unit's kept point, else the one the goal
    /// would be made with now.
    pub(crate) fn gather_point(&self, unit: &Unit) -> Point3 {
        let made = match unit.goal.target {
            Target::Gather { resource, storage, .. } => self.made_gather_point(resource, storage),
            _ => (0.0, 0.0, 0.0),
        };
        let point = unit.spot.unwrap_or(made);
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        assert!(unit.spot.is_none_or(|s| s == point), "the kept point first");
        point
    }

    /// Keeps unit `index`'s gather goal's point before its resource or storage changes, so
    /// that the change leaves it (`SetResource` 0061133c, `SetStorage` 0061135d).
    pub(crate) fn hold_gather_point(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        if !matches!(unit.goal.target, Target::Gather { .. }) || unit.spot.is_some() {
            return;
        }
        let point = self.gather_point(&unit);
        self.unit_mut(index).spot = Some(point);
        assert!(self.units()[crate::map::index(index)].spot.is_some(), "kept");
        assert!(point.0 >= 0.0 && point.1 >= 0.0, "a point of the map");
    }

    /// Points unit `index`'s gather goal, its order ([`Unit::order_goal`]: the head, or the goal
    /// auto waypoints lead to), at `resource` with no storage (`EEUGGather::SetResource`
    /// 0061133c and `SetStorage` 0061135d with 0): the goal's point, mode and attempts stay.
    pub(crate) fn retarget_gather(&mut self, index: u32, resource: u32) {
        self.hold_gather_point(index);
        let before = self.units()[crate::map::index(index)];
        if let (Target::Gather { resource, storage, .. }, None) =
            (before.order_goal().target, before.spot)
        {
            // Auto waypoints head the queue: the goal behind them keeps the point it was made
            // with all the same.
            self.unit_mut(index).spot = Some(self.made_gather_point(resource, storage));
        }
        let unit = self.unit_mut(index);
        let walked = unit.chain.head(&unit.goal).is_some();
        let order = if walked { &mut unit.chain.order } else { &mut unit.goal };
        if let Target::Gather { resource: site, storage, .. } = &mut order.target {
            (*site, *storage) = (Some(resource), None);
        }
        let found = self.units()[crate::map::index(index)].order_goal().target;
        self.short_path_follows(index, &before.order_goal().target, &found);
        assert!(
            matches!(found, Target::Gather { resource: Some(r), storage: None, .. } if r == resource),
            "a gather goal on the resource"
        );
        assert!(resource != self.units()[crate::map::index(index)].id, "never itself");
    }

    /// WaitingAreaInRange (4027): `unit` stands on the floor of its goal's point.
    pub(super) fn waiting_area_in_range(&self, unit: &Unit) -> bool {
        let (x, y, _) = self.gather_point(unit);
        let point = super::places::spot_tile((x, y));
        let standing = self.anchor_tile(unit);
        let here = point == standing;
        assert!(standing.0 < self.map().side() && standing.1 < self.map().side(), "on the map");
        assert!(point.0 < 1024 && point.1 < 1024, "a tile");
        assert!(!here || point == self.anchor_tile(unit));
        here
    }

    /// BlockedByWall (2042): the line of fire to the resource in resource mode, else to the
    /// storage, is blocked; false with no such unit (see the module).
    pub(super) fn gather_blocked_by_wall(&self, unit: &Unit, (resource, storage): Pair) -> bool {
        let Target::Gather { mode, .. } = unit.goal.target else { return false };
        let target = if mode == Mode::Resource { resource } else { storage };
        assert!(mode == Mode::Resource || target.map(|t| t.id) == storage.map(|s| s.id));
        let blocked =
            target.is_some_and(|t| self.line_of_fire(unit, &t).is_some_and(|walk| walk.blocked));
        assert!(!blocked || target.is_some(), "a unit to see");
        assert!(target.is_none_or(|t| t.id != unit.id), "not itself");
        blocked
    }

    /// CannotPathToTarget (8011): the 16-expansion path search from unit `index`'s tile to its
    /// goal's tile does not reach (see the module).
    pub(super) fn gather_cannot_path(&mut self, index: u32, (resource, storage): Pair) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let Target::Gather { mode, .. } = unit.goal.target else { return false };
        let tile = match mode {
            Mode::Resource => resource.map(|r| self.anchor_tile(&r)),
            Mode::Storage => storage.map(|s| self.anchor_tile(&s)),
            Mode::Waiting => Some(storage.map_or_else(
                || {
                    let (x, y, _) = self.gather_point(&unit);
                    super::places::spot_tile((x, y))
                },
                |s| self.anchor_tile(&s),
            )),
        };
        let Some((x, y)) = tile else { return false };
        let start = self.anchor_tile(&unit);
        let signed =
            |(a, b): (u32, u32)| (i32::try_from(a).expect("a"), i32::try_from(b).expect("b"));
        let distance = self.path_distance(index, (signed(start), signed((x, y))), false);
        let unreached = distance == UNREACHED;
        assert!(start.0 < self.map().side() && start.1 < self.map().side(), "from the map");
        assert!(distance >= 0.0, "a distance");
        assert!(unreached || distance < UNREACHED, "reached within the search's box");
        unreached
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::behavior::{Goal, Mode, Target};
    use crate::units::Unit;
    use crate::world::tests::Fixture;

    /// ResourceCapacityFilled (4003): capacity 5 is filled at a load of 5, not 4; a class
    /// carrying nothing is full at no load (`0 ≤ 0`), which the port's stand-in held back.
    #[test]
    fn the_capacity_is_compared_as_integers() {
        let mut fixture = Fixture::new();
        fixture.classes[2].carry_capacity = 5.0;
        fixture.classes[3].carry_capacity = 0.0;
        let world = fixture.world(1);
        let unit = |class, load| Unit { class, owner: 1, load, ..Unit::default() };
        assert!(!world.capacity_filled(&unit(2, 4)));
        assert!(world.capacity_filled(&unit(2, 5)));
        assert!(world.capacity_filled(&unit(3, 0)), "nothing to carry: full at once");
    }

    /// The goal's point (`EEUGGather::EEUGGather` 0060f6a4): made at the centre of its
    /// resource's tile with the ground's height, kept when the resource changes
    /// (`SetResource` 0061133c), and replaced by a waiting spot; WaitingAreaInRange (4027)
    /// asks for the floor of that point, with no resource needed.
    #[test]
    fn the_goal_keeps_the_point_it_was_made_with() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 4.5, 6.5, None).unwrap();
        let other = world.spawn(0, 3, 8.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 2, 4.5, 7.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: Some(tree), storage: None, mode: Mode::Resource };
        world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
        let point = world.units()[index as usize].spot;
        assert_eq!(point, Some((4.5, 6.5, 0.0)), "the tree's tile centre");
        world.hold_gather_point(index);
        let target = Target::Gather { resource: Some(other), storage: None, mode: Mode::Resource };
        world.unit_mut(index).goal.target = target;
        let unit = world.units()[index as usize];
        assert_eq!(world.gather_point(&unit), (4.5, 6.5, 0.0), "kept through the change");
        assert!(!world.waiting_area_in_range(&unit), "one tile off the point");
        world.unit_mut(index).spot = Some((4.25, 7.75, 0.0));
        let unit = world.units()[index as usize];
        assert!(world.waiting_area_in_range(&unit), "the waiting spot's tile");
        assert_eq!(world.made_gather_point(None, None), (0.0, 0.0, 0.0), "made with nothing");
    }

    /// A gather ordered on an animal that slid past the map's edge in a long tick is made with no
    /// point: the tile it stands over is none of the map's (`TileCentrePosition_0051200b`).
    #[test]
    fn a_resource_off_the_map_gives_no_point() {
        let mut fixture = Fixture::sized(20);
        let mut world = fixture.world(1);
        let middle = world.map().side() / 2;
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let at = middle as f32 + 0.5;
        let animal = world.spawn(0, 3, at, at, None).unwrap();
        let centre = world.made_gather_point(Some(animal), None);
        assert_eq!((centre.0, centre.1), (at, at), "its tile's centre");
        assert!(world.map().tile(0, 0).is_none(), "a diamond");
        let index = world.index_of(animal).unwrap();
        (world.unit_mut(index).x, world.unit_mut(index).y) = (0.5, 0.5);
        assert_eq!(world.made_gather_point(Some(animal), None), (0.0, 0.0, 0.0));
    }

    /// The point is the goal's: a gather appended behind another (Shift) is made with its
    /// resource's tile when ordered and keeps it while it waits, though the resource moves; an
    /// attack pushed in front sends the head to wait with its point, and each comes back with
    /// its own when the head before it goes (`AdvanceGoalQueue`).
    #[test]
    fn a_queued_gather_keeps_its_own_point() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 4.5, 6.5, None).unwrap();
        let other = world.spawn(0, 3, 9.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 2, 4.5, 8.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let gather = |id| Goal {
            target: Target::Gather { resource: Some(id), storage: None, mode: Mode::Resource },
            player: true,
            attempts: 0,
        };
        assert!(world.give_order(index, gather(tree), false), "the first heads the queue");
        assert!(!world.give_order(index, gather(other), true), "the second waits");
        let unit = world.units()[index as usize];
        assert_eq!(world.spots_queued(&unit), [Some((9.5, 6.5, 0.0))], "made when ordered");
        let at = world.index_of(other).unwrap();
        world.relocate(at, 8.5, 6.5);
        world.unit_mut(index).spot = Some((5.25, 7.75, 0.0));
        assert_eq!(unit.approach, Some((4.5, 6.5)), "made standing on its point");
        world.unit_mut(index).approach = Some((4.25, 7.5));
        let attack = Goal { target: Target::Unit { id: other, tile: (8, 6) }, ..gather(tree) };
        world.push_goal(index, attack, true);
        let unit = world.units()[index as usize];
        assert_eq!(unit.spot, None, "an attack has no point");
        assert_eq!(world.spots_queued(&unit), [Some((5.25, 7.75, 0.0)), Some((9.5, 6.5, 0.0))]);
        let standing = [Some((4.25, 7.5)), Some((9.5, 6.5))];
        assert_eq!(world.standing_queued(&unit), standing, "its last, and where one was made");
        // The attack stands elsewhere; a save keeps what waits.
        world.unit_mut(index).approach = Some((8.25, 6.75));
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other_fixture = Fixture::new();
        let mut loaded = other_fixture.world(2);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.standing_queued(&loaded.units()[index as usize]), standing, "loaded");
        assert_eq!(world.goal_come_up(index), gather(tree), "the interrupted gather");
        assert_eq!(world.units()[index as usize].approach, Some((4.25, 7.5)), "not the attack's");
        assert_eq!(world.units()[index as usize].spot, Some((5.25, 7.75, 0.0)), "its spot");
        assert_eq!(world.goal_come_up(index), gather(other), "the queued gather");
        let unit = world.units()[index as usize];
        assert_eq!(world.gather_point(&unit), (9.5, 6.5, 0.0), "not the moved tree's tile");
    }

    /// An attack goal keeps its own point too (`EEUGAttackUnit+0x20..+0x28`): one that answers a
    /// blow is made with none stored, the one it interrupted waits with its last and its height,
    /// through a save, and has them again when it comes up; one queued and never asked has none,
    /// whatever the goal before it stored. In sea game 833, tick 14,436, a Viking back at the
    /// building it was sent at slid past a comrade by its own point, not by the answered foe's.
    #[test]
    fn an_interrupted_attack_keeps_its_own_point() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        let foes = [4.5, 6.5, 8.5].map(|x| world.spawn(2, 1, x, 9.5, None).unwrap());
        let fighter = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let index = world.index_of(fighter).unwrap();
        let attack = |at: usize| Goal {
            target: Target::Unit { id: foes[at], tile: ([4, 6, 8][at], 9) },
            player: false,
            attempts: 0,
        };
        world.unit_mut(index).approach = Some((2.5, 2.5));
        assert!(world.give_order(index, attack(0), false), "the first heads the queue");
        assert_eq!(world.units()[index as usize].approach, None, "not the goal's before it");
        assert!(!world.give_order(index, attack(1), true), "the second waits");
        let unit = world.unit_mut(index);
        (unit.approach, unit.lead_height) = (Some((4.75, 8.5)), Some(0.25));
        world.push_goal(index, attack(2), true);
        let unit = world.units()[index as usize];
        assert_eq!((unit.approach, unit.lead_height), (None, None), "made with none stored");
        let waiting = [Some((4.75, 8.5, 0.25)), None];
        assert_eq!(world.spots_queued(&unit), waiting);
        let unit = world.unit_mut(index);
        (unit.approach, unit.lead_height) = (Some((8.25, 8.5)), Some(0.5));
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other_fixture = Fixture::new();
        other_fixture.players = 3;
        let mut loaded = other_fixture.world(2);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        for world in [&mut world, &mut loaded] {
            assert_eq!(world.goal_come_up(index).target, attack(0).target, "the interrupted one");
            let unit = world.units()[index as usize];
            assert_eq!((unit.approach, unit.lead_height), (Some((4.75, 8.5)), Some(0.25)));
            assert_eq!(unit.spot, None, "no waiting spot of a gather's");
            assert_eq!(world.goal_come_up(index).target, attack(1).target, "the queued one");
            let unit = world.units()[index as usize];
            assert_eq!((unit.approach, unit.lead_height), (None, None), "never asked");
        }
    }

    /// The hook's two tests of its units (`RTSUnit+0x2b`): a dead tree is still present while
    /// it holds wood, and found; once deleted it is gone for ResourceDepleted (4008) and
    /// ResourceInRange (4009) but still found for NewResourceFound (4006). StorageDestroyed
    /// (4020) holds for a storage without hit points even before it is deleted.
    #[test]
    fn a_unit_is_gone_once_deleted() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 5.5, 6.5, None).unwrap();
        let hall = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let citizen = world.spawn(1, 2, 5.5, 7.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target =
            Target::Gather { resource: Some(tree), storage: Some(hall), mode: Mode::Resource };
        world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
        let at = world.index_of(tree).unwrap();
        world.unit_mut(at).alive = false;
        assert!(!world.condition(index, 4008), "a felled tree with wood is not depleted");
        assert!(world.condition(index, 4006), "found");
        world.unit_mut(at).deleted = true;
        assert!(world.condition(index, 4008), "deleted: depleted");
        assert!(!world.condition(index, 4009), "and out of range");
        assert!(world.condition(index, 4006), "but still found");
        assert!(!world.condition(index, 4020), "the hall stands");
        let hall = world.index_of(hall).unwrap();
        world.unit_mut(hall).hit_points = 0;
        assert!(world.condition(index, 4020), "no hit points: destroyed");
    }

    /// CannotPathToTarget (8011): the 16-expansion search reaches a tree on open ground, so it
    /// does not hold; with no resource in resource mode there is nothing to go to, and it does
    /// not hold either. Under another goal the gather hook leaves it alone.
    #[test]
    fn cannot_path_asks_the_bounded_search() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 9.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 2, 2.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: Some(tree), storage: None, mode: Mode::Resource };
        world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
        assert!(!world.condition(index, 8011), "reached");
        world.unit_mut(index).goal.target =
            Target::Gather { resource: None, storage: None, mode: Mode::Resource };
        assert!(!world.condition(index, 8011), "nothing to go to");
        assert!(!world.condition(index, 2042), "nothing to see");
    }
}

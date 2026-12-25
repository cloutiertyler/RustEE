//! A transport's load by the scripts (`Load Container.tai` for the transport, the passenger
//! actions of `Generic Movement.tai` for its passengers; `notes/movement.md` 5.2.1).
//!
//! Ordered to take units aboard (`EEMLoadTransport::Execute` 004b9446), a scripted transport
//! holds a load goal (`EEUGLoadTransport`, type 7, [`Target::Load`]): its own rendezvous tile
//! (`+0x54`) and the one its passengers walk to (`+0x5c`), both from its class's rendezvous
//! (`ComputeRendezvousPoint` 00614939), and the set of passengers it waits for (`+0x24`). Each
//! passenger holds a clone of the goal ([`Target::Board`]), starts in PrepareToMove and walks to
//! the passengers' tile; at each waypoint and at the end of its path it asks how its container
//! is doing (GetContainerProgress 12004), waits there (WaitForTransport 12011) and, once its
//! container is in reach (ContainerInRange), boards (LoadIntoContainer 12000,
//! `EEUGLoadTransport::TryLoadUnit` 00614a6e). The transport walks to its own tile, picks up
//! whoever is in reach at each waypoint (PickedUpLoadableUnits 12003), and waits
//! (WaitForPassengers 12010) until nobody is left to come.
//!
//! The goal's conditions are its hooks (`EEUGLoadTransport::EvaluateCondition` 00614b6c over
//! `EEUGLoadContainer::EvaluateCondition` 00613b1a), answered for the transport and for each
//! passenger holding a clone; the entries are `EEUGLoadContainer::EnterAction` (006136fc),
//! which the base entry calls for 12000 to 12008 and 12010 to 12012 (0061ad41).
//!
//! The set is the port's: the passengers whose `ferry` is boarding the transport, and those
//! still awaited (`Unit::awaited_by`). A passenger leaves it when it boards (`TryLoadUnit`),
//! gives up (CannotReachContainer, 00613a4c), has its goals advanced or emptied (the clone's
//! slot 19, 00613992, as a move does) or is bumped. An order that only pushes its goal
//! (`PushUnitGoal_005f05bd`: another transport's load, an attack) takes the clone away without
//! slot 19, so the first transport goes on waiting for it. One that boards while the transport
//! sails for an auto waypoint, its load goal behind it, also stays (00614aad). Several may wait for
//! one unit (`crate::load_sets::Awaiting`).
//!
//! The clone has a set and a reach of its own ([`super::OwnSet`]), copied from the container's
//! goal when it was made. Whether a passenger is loadable (00613666) is asked of those, so one
//! whose transport lost its goal still waits for it in reach and boards.

use super::{Goal, Target, action};
use crate::load_sets::Awaiting;
use crate::scalar::X87;
use crate::transport::Ferry;
use crate::units::Unit;
use crate::world::World;

/// The passenger actions (`FUN_00619030`).
pub mod passenger {
    pub const LOAD_INTO_CONTAINER: u16 = 12000;
    pub const GET_CONTAINER_PROGRESS: u16 = 12004;
    pub const REACQUIRE_LOAD_CONTAINER: u16 = 12009;
    pub const WAIT_FOR_TRANSPORT: u16 = 12011;
    pub const CANNOT_REACH_CONTAINER: u16 = 12012;
}

/// The passenger actions the movement scripts name, for [`super::scriptable_action`]; the
/// transport's are the garrison's ([`super::garrisons::GARRISON_ACTIONS`]).
pub(super) const PASSENGER_ACTIONS: [u16; 5] = [
    passenger::LOAD_INTO_CONTAINER,
    passenger::GET_CONTAINER_PROGRESS,
    passenger::REACQUIRE_LOAD_CONTAINER,
    passenger::WAIT_FOR_TRANSPORT,
    passenger::CANNOT_REACH_CONTAINER,
];

// The container conditions (`FUN_00617cfc`).
const GOAL_IS_LOAD_CONTAINER: u16 = 12000;
const CONTAINER_IN_RANGE: u16 = 12002;
const CONTAINER_IS_FULL: u16 = 12003;
const CONTAINER_IS_DEAD: u16 = 12004;
const CONTAINER_IS_IDLE: u16 = 12005;
const NO_MORE_LOADABLE_UNITS_TO_PICK_UP: u16 = 12006;
const LOADABLE_UNIT_LOADED: u16 = 12007;
const EXTRA_LOADABLE_UNITS_BUMPED: u16 = 12008;
const HAVE_REACHED_RENDEZVOUS_POINT: u16 = 12011;
const HAVE_NOT_REACHED_RENDEZVOUS_POINT: u16 = 12012;
const MORE_LOADABLE_UNITS_TO_PICK_UP: u16 = 12013;
const CONTAINER_HAS_LOST_GOAL: u16 = 12015;
const CONTAINER_HAS_NO_MORE_WAYPOINTS: u16 = 12016;
/// The rendezvous tests' bound on the squared distance to the point's corner (`_DAT_008254dc`).
const REACHED_SQUARED: f32 = 1.0;
/// `PathTileDistanceToPoint`'s answer when the search does not reach (`_DAT_0083195c`).
const UNREACHED: f32 = 10_000.0;

/// What a load goal's hook sees: the unit asking and the container the goal names.
#[derive(Clone, Copy)]
struct Asker {
    index: u32,
    unit: Unit,
    /// The container's index, `None` once it has left the table.
    host: Option<u32>,
    /// The asker's own rendezvous tile: the container's (`+0x54`) for the container itself, the
    /// passengers' (`+0x5c`) for a passenger.
    point: (u16, u16),
    /// A garrison's citizen (`EEUGLoadGarrison`, type 12), not a transport's passenger.
    garrison: bool,
}

/// Whether `unit` stands at its load goal's rendezvous `point`
/// (HaveReachedRendezvousPoint, 12011).
pub(crate) fn at_rendezvous(unit: &Unit, point: (u16, u16)) -> bool {
    assert!(unit.alive, "a living unit asks");
    let (squared, reached) = corner_squared(unit, point);
    assert!(!reached || squared <= f64::from(REACHED_SQUARED), "within one tile");
    reached
}

/// What becomes of a unit's goal queue 0 before an order to board replaces its head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum First {
    /// Nothing: a player's message (`EEMLoadGarrison::Execute` 004b8fef,
    /// `EEMLoadTransport::Execute` 004b9446) only pushes, so a citizen keeps its worker place.
    Push,
    /// Only a push too, but the transport takes a new load goal and sets out anew even when it
    /// holds one: a computer player's sub-group boarding its ships (`BoardTransport` 0044ac8e,
    /// which makes the goal for each ship whatever the ship is doing).
    Anew,
    /// `AdvanceGoalQueue` (005eae25): the trigger effect `OrderObjectToObject_005b1f5b`, for the
    /// container given a new goal as for each passenger.
    Advance,
    /// `ClearGoalQueue` (005e9664): a computer player's citizen (`GarrisonIdleCitizens` at
    /// 0046cc23, `ChooseRally` at 0046e1d9), the container's own goal only pushed, whether or
    /// not it accepts anyone.
    Clear,
}

impl World<'_> {
    /// The asker of a load goal's hook: a transport holding [`Target::Load`], or a passenger
    /// holding a live [`Target::Board`] of a transport.
    fn load_asker(&self, index: u32) -> Option<Asker> {
        let unit = &self.units()[crate::map::index(index)];
        let (host, point, garrison) = match unit.goal.target {
            Target::Load { x, y, .. } => (Some(index), (x, y), false),
            Target::Board { container, x, y, garrison, .. } if self.boards_live(unit) => {
                (self.index_of(container), (x, y), garrison)
            }
            _ => return None,
        };
        assert!(unit.alive, "a living unit asks");
        assert!(host != Some(index) || matches!(unit.goal.target, Target::Load { .. }));
        Some(Asker { index, unit: *unit, host, point, garrison })
    }

    /// Whether unit `unit`'s head goal is a live passenger's load (a clone the script runs)
    /// rather than the port's walk: a scripted passenger whose script has the passenger actions,
    /// bound for a transport or a garrison ([`World::activate_boarding`] keeps it so).
    pub(crate) fn boards_live(&self, unit: &Unit) -> bool {
        let live = unit.action != 0
            && matches!(unit.goal.target, Target::Board { .. })
            && self.has_passenger_actions(unit);
        assert!(!live || unit.goal.is_some(), "a live load is a goal");
        live
    }

    /// Whether unit `unit`'s script runs the passenger actions (`Generic Movement.tai`); a
    /// script without them, such as a test's, walks the port's way.
    pub(crate) fn has_passenger_actions(&self, unit: &Unit) -> bool {
        let has = unit.action != 0
            && self.table(unit).is_some_and(|t| {
                t.action(passenger::LOAD_INTO_CONTAINER).is_some()
                    && t.action(passenger::GET_CONTAINER_PROGRESS).is_some()
            });
        assert!(!has || self.table(unit).is_some(), "a script");
        has
    }

    /// Whether unit `unit`'s script runs a transport's load actions (`Load Container.tai`).
    pub(crate) fn has_container_actions(&self, unit: &Unit) -> bool {
        let has = unit.action != 0
            && self.table(unit).is_some_and(|t| {
                t.action(super::garrisons::container::PICKED_UP_LOADABLE_UNITS).is_some()
                    && t.action(super::garrisons::container::WAIT_FOR_PASSENGERS).is_some()
            });
        assert!(!has || unit.action != 0, "a scripted unit");
        has
    }

    /// The load goal's conditions (`EEUGLoadTransport::EvaluateCondition` 00614b6c, then
    /// `EEUGLoadContainer::EvaluateCondition` 00613b1a), for the transport holding it or a
    /// passenger holding its clone; `None` for any other unit or condition, which the base
    /// goal's hook and the class answer.
    pub(super) fn load_condition(&mut self, index: u32, id: u16) -> Option<bool> {
        let asker = self.load_asker(index)?;
        let host = asker.host.map(|h| self.units()[crate::map::index(h)]);
        // The container's hit points, 0 once it is gone (the goal keeps its object alive).
        let living = host.is_some_and(|h| h.alive && h.hit_points >= 1);
        if asker.garrison {
            if let Some(holds) = self.citizen_load_condition(&asker, living, id) {
                return Some(holds);
            }
        }
        let holds = match id {
            GOAL_IS_LOAD_CONTAINER => true,
            CONTAINER_IN_RANGE => {
                asker.host != Some(index) && living && self.loadable(&asker) && {
                    let host = asker.host.expect("a living container");
                    self.load_reach(host, index)
                }
            }
            LOADABLE_UNIT_LOADED => {
                living
                    && host.is_some_and(|h| asker.unit.ferry == Ferry::Carried { transport: h.id })
            }
            CONTAINER_IS_DEAD => !living,
            CONTAINER_IS_IDLE => living && host.is_some_and(|h| h.action == action::IDLE),
            CONTAINER_IS_FULL => self.load_room(&asker) < 1,
            NO_MORE_LOADABLE_UNITS_TO_PICK_UP => {
                self.load_room(&asker) == 0 || self.load_set(&asker).0 == 0
            }
            MORE_LOADABLE_UNITS_TO_PICK_UP => {
                self.load_room(&asker) >= 1 && self.load_set(&asker).0 != 0
            }
            EXTRA_LOADABLE_UNITS_BUMPED => self.load_set(&asker).1 == 0,
            HAVE_REACHED_RENDEZVOUS_POINT => corner_squared(&asker.unit, asker.point).1,
            HAVE_NOT_REACHED_RENDEZVOUS_POINT => !corner_squared(&asker.unit, asker.point).1,
            // The container's order (`+0x1ec`), behind any auto waypoints it walks first: a
            // transport routed round an obstacle keeps its passengers.
            CONTAINER_HAS_LOST_GOAL => {
                let holds = host.is_some_and(|h| {
                    matches!(h.order_goal().target, Target::Load { .. } | Target::Garrison { .. })
                });
                !holds || !self.in_load_set(&asker)
            }
            CONTAINER_HAS_NO_MORE_WAYPOINTS => {
                living && host.is_some_and(|h| h.waypoints_left() == 0)
            }
            _ => return None,
        };
        assert!(self.units()[crate::map::index(index)].alive, "the asker lives");
        assert!(id >= GOAL_IS_LOAD_CONTAINER, "a container condition");
        Some(holds)
    }

    /// `EEUGLoadGarrison::EvaluateCondition` (00614615) for a citizen holding its clone; `None`
    /// for the conditions it passes on to 00613b1a. ContainerInRange adds the citizen's class
    /// `+0x605` (it may garrison) and the building not in GarrisonUpgrade; the facing tests are
    /// true; LoadableUnitLoaded asks the citizen's hit points, gone once it entered. The hook
    /// answers NoMoreWaypoints false, which leaves it to the class's own case.
    fn citizen_load_condition(&mut self, asker: &Asker, living: bool, id: u16) -> Option<bool> {
        const UNIT_FACING_NOT_REQUIRED: u16 = 9014;
        const COMPLETED_UNIT_FACING: u16 = 9015;
        const GARRISON_COST_MET: u16 = 12009;
        const GOAL_IS_LOAD_GARRISON: u16 = 12010;
        let host = asker.host.map(|h| self.units()[crate::map::index(h)]);
        let holds = match id {
            CONTAINER_IN_RANGE => {
                living
                    && self.loadable(asker)
                    && self.kind(asker.unit.owner, asker.unit.class).can_garrison
                    && host
                        .is_some_and(|h| h.action != super::garrisons::container::GARRISON_UPGRADE)
            }
            UNIT_FACING_NOT_REQUIRED | COMPLETED_UNIT_FACING => true,
            LOADABLE_UNIT_LOADED => living && asker.unit.hit_points < 1,
            // The clone's own count against its own container's garrison (006146c6), nobody once
            // that one is gone.
            GARRISON_COST_MET => match (asker.unit.goal.target, host.map(|h| h.goal.target)) {
                (Target::Board { own: super::OwnSet { count: Some(count), .. }, .. }, _)
                | (_, Some(Target::Garrison { count, .. })) => {
                    count == host.map_or(0, |h| h.garrison)
                }
                _ => false,
            },
            GOAL_IS_LOAD_CONTAINER | GOAL_IS_LOAD_GARRISON => true,
            _ => return None,
        };
        assert!(asker.garrison, "a garrison's citizen");
        assert!(asker.host != Some(asker.index), "a citizen asks");
        Some(holds)
    }

    /// The room left in the asker's container, 0 once it is gone: a transport's `+0x2a4`, a
    /// garrison's capacity less its count (the goals' slot 34).
    fn load_room(&self, asker: &Asker) -> u32 {
        let room = asker.host.map_or(0, |h| {
            if asker.garrison {
                let building = self.units()[crate::map::index(h)];
                let capacity = self.kind(building.owner, building.class).garrison_capacity;
                capacity.saturating_sub(building.garrison)
            } else {
                self.room(h)
            }
        });
        assert!(room <= 1000, "a bounded room");
        assert!(asker.unit.alive, "a living asker");
        room
    }

    /// Whether `unit` is in the set of container `id`: a transport's passengers board it, a
    /// garrison's citizens are bound for it.
    pub(crate) fn member(unit: &Unit, id: u32, garrison: bool) -> bool {
        let bound = if garrison {
            unit.garrison_into == Some(id)
        } else {
            unit.ferry == (Ferry::Boarding { transport: id })
        };
        let member = bound || unit.awaited_by.holds(id);
        assert!(crate::units::names_unit(id), "a unit id");
        assert!(!member || unit.id != id, "not its own member");
        member
    }

    /// Whether a container's set may hold `unit` itself: a living one, or one that a priest
    /// converted this tick, which stays in it until the tick's end
    /// ([`World::converted_leave_loads`]).
    pub(crate) fn waited_for(&self, unit: &Unit) -> bool {
        let converted = !unit.alive && self.converted_now(unit.id);
        assert!(!converted || unit.corpse == 0, "it leaves no body");
        assert!(!converted || unit.hit_points == 0, "it is dead");
        unit.alive || converted
    }

    /// The container's set: how many passengers it waits for and the population they take
    /// (the goal's slot 33, 00614a34: each one's class `+0x558`).
    fn load_set(&self, asker: &Asker) -> (u32, u32) {
        let Some(host) = asker.host else { return (0, 0) };
        let id = self.units()[crate::map::index(host)].id;
        let (mut count, mut population) = (0u32, 0u32);
        for (_, unit) in self.kept_units() {
            if self.waited_for(unit) && Self::member(unit, id, asker.garrison) {
                count += 1;
                population =
                    population.saturating_add(self.kind(unit.owner, unit.class).population);
            }
        }
        assert!(count <= self.unit_count, "a passenger is a unit");
        let (dead, taken) = self.units()[crate::map::index(host)].awaited_dead;
        (count, population) = (count + u32::from(dead), population + u32::from(taken));
        assert!(count > 0 || population == 0, "no population without passengers");
        (count, population)
    }

    /// Whether the asker is in its container's set (`FUN_00664fda`).
    fn in_load_set(&self, asker: &Asker) -> bool {
        let inside = asker.host.is_some_and(|h| {
            let id = self.units()[crate::map::index(h)].id;
            Self::member(&asker.unit, id, asker.garrison)
        });
        assert!(!inside || asker.host != Some(asker.index), "a container is not its own passenger");
        inside
    }

    /// A live passenger's destination (`EEUGLoadContainer::GetDestination` 006132b4), as a
    /// point: for a transport (`EEUCTransport`, carrier classes [`crate::transport::KINDS`]),
    /// its own position when it is loadable and the transport reaches it (`FUN_006090ed`), else
    /// the transport's point for it (class slot 62, `0060a00f`): for a transport that does not
    /// move, the first standing tile round it with room (`FUN_0062c315`,
    /// `HasUsableApproachTile_0062c697`), else, since its answer is not looked at, the point
    /// `last` the caller passed as the search left it (`crate::behavior::approach`); for a garrison, the
    /// first standing tile round the building, else the rendezvous tile's centre. A transport
    /// that moves asks the free-spot search ([`World::spot_by_transport`]), else the rendezvous
    /// tile's centre. A free spot's height is the ground's there (`FUN_0062e201` sets it through
    /// `PointWithTerrainHeight_004c0201`), and so is the centre's (`FUN_0051200b` asks the mesh);
    /// a standing tile's is the caller's buffer's. The point is the goal's (`+0x44`,
    /// slot 10's), which the path's last waypoint snaps to, claimed in the unit's group.
    pub(super) fn passenger_destination(
        &mut self,
        index: u32,
        last: super::approach::Buffer,
    ) -> Option<(f32, f32, f32)> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Board { container, .. } = unit.goal.target else { return None };
        // The goal's own container (`+0x50`), the old one where it stood when it was replaced
        // this tick: 006132b4 does not ask whether it lives.
        if self.named_slot(container).is_none() {
            return self.point_by_gone(index, container, last);
        }
        self.with_old_in_place(container, |world| {
            world.passenger_point(index, world.named_slot(container)?, last)
        })
    }

    /// [`World::passenger_destination`] beside garrison `container`, replaced in an earlier tick
    /// while the goal went on naming it ([`Target::Garrison`]): 006132b4 asks its old object, which
    /// keeps its tile and its class, for the first standing tile round it (0062c315, 0062c697),
    /// and takes the rendezvous tile's centre when there is none. `None` where no body of it is
    /// kept (`crate::gone_bodies`), and for a transport, whose passenger does not walk to one
    /// that is gone **[port]**.
    fn point_by_gone(
        &mut self,
        index: u32,
        container: u32,
        mut last: super::approach::Buffer,
    ) -> Option<(f32, f32, f32)> {
        let asker = self.load_asker(index).filter(|asker| asker.garrison)?;
        let body = self.body_named(container).filter(|body| !body.held)?;
        assert!(!body.alive, "one that is gone");
        let mut centre = [0.0f32; 3];
        self.tile_centre((i32::from(asker.point.0), i32::from(asker.point.1)), &mut centre);
        let found = self.carrier_standing_point(&asker.unit, &body, &mut last);
        let (x, y, z) = if found.is_some() { last } else { centre.into() };
        self.claim_point(index, (x, y, z));
        assert!(x.is_finite() && y.is_finite() && z.is_finite(), "a point");
        Some((x, y, z))
    }

    /// [`World::passenger_destination`] beside the container in slot `host`.
    fn passenger_point(
        &mut self,
        index: u32,
        host: u32,
        mut last: super::approach::Buffer,
    ) -> Option<(f32, f32, f32)> {
        let asker = Asker { host: Some(host), ..self.load_asker(index)? };
        if host == index {
            return None;
        }
        let carrier = self.units()[crate::map::index(host)];
        // The rendezvous tile's centre on the ground (0051200b at 0061332a).
        let mut centre = [0.0f32; 3];
        self.tile_centre((i32::from(asker.point.0), i32::from(asker.point.1)), &mut centre);
        let transport = crate::transport::KINDS.contains(&self.class_of(&carrier).unit_class);
        let unit = asker.unit;
        let moves = self.kind(carrier.owner, carrier.class).maximum_velocity > 0.0;
        let (x, y, z) = if transport && self.loadable(&asker) && self.load_reach(host, index) {
            (unit.x, unit.y, unit.z)
        } else if transport && moves {
            self.spot_by_transport(&unit, &carrier, asker.point)
                .map_or(centre.into(), |(x, y)| (x, y, self.ground_under([x, y, 0.0])))
        } else {
            let found = self.carrier_standing_point(&unit, &carrier, &mut last);
            // 006132b4 looks at the search's answer for a garrison alone.
            if found.is_some() || transport { last } else { centre.into() }
        };
        // The point is claimed in the unit's group (`FUN_005df33d`, `crate::group_claims`).
        self.claim_point(index, (x, y, z));
        assert!(x.is_finite() && y.is_finite() && z.is_finite(), "a point");
        assert!(carrier.id != unit.id, "a passenger is not its container");
        Some((x, y, z))
    }

    /// A moving transport's point for its passenger (`EEUCTransport` slot 62, `0060a00f`): the
    /// free-spot search (`FUN_0062e201`) round the rendezvous tile with the transport's
    /// footprint, one ring, the walls tested, an area touching the centre's allowed, and ring
    /// 0 searched unless the transport walks (`class+0x5d4` bit 1 clear).
    fn spot_by_transport(
        &self,
        unit: &Unit,
        carrier: &Unit,
        tile: (u16, u16),
    ) -> Option<(f32, f32)> {
        let class = self.class_of(carrier);
        let walks = super::repath::WALKING_CLASSES.contains(&class.unit_class);
        let search = crate::free_spot::Search {
            center: (i32::from(tile.0), i32::from(tile.1)),
            size: i32::try_from(class.tile_size.clamp(1, 16)).expect("small"),
            rings: 1,
            unchecked: false,
            own_tile: !walks,
            related: true,
        };
        let found = self.free_spot(unit, search);
        assert!(found.is_none_or(|(x, y)| x >= 0.0 && y >= 0.0), "on the map");
        assert!(search.size >= 1, "a footprint");
        found
    }

    /// `FUN_00613666`: the asker is in the set of the goal asked, its own clone's
    /// ([`super::OwnSet`]) and not the container's, within the goal's load reach of its container
    /// (`+0x64`, `ComputeLoadRange` 006148d4: [`World::boarding_reach_squared`]) centre to
    /// centre, and no wall stands on the tile line from it to the container (`FUN_00637d65`).
    /// The reach is the clone's own too, from the first passenger of the goal it copied; one
    /// that kept none (a save before version 315) takes the asker's. NeoEE, seed 961 (epochs),
    /// tick 9,223: a transport whose goal was gone stood in reach of its passenger, which waited
    /// (12011) where the port's, asking the transport's set, walked on.
    fn loadable(&self, asker: &Asker) -> bool {
        let Target::Board { own, .. } = asker.unit.goal.target else { return false };
        let Some(host) = asker.host.filter(|_| !own.left) else { return false };
        let carrier = self.units()[crate::map::index(host)];
        let unit = asker.unit;
        // One aboard is off the map, at (-10000, -10000): out of any reach.
        if unit.held {
            return false;
        }
        // `FUN_00406d5e`, left on the x87 stack for the compare.
        let (dy, dx) = (X87::load(unit.y) - carrier.y, X87::load(unit.x) - carrier.x);
        let squared = dy * dy + dx * dx;
        let reach = if asker.garrison {
            crate::garrison::load_reach_squared(self.kind(carrier.owner, carrier.class))
        } else if own.reach != 0 {
            f32::from(own.reach)
        } else {
            self.boarding_reach_squared(host, asker.index)
        };
        if squared > reach {
            return false;
        }
        let from = signed(unit.tile());
        let blocked = self.walls_between(from, signed(self.anchor(&carrier))).blocked;
        assert!(asker.host != Some(asker.index), "a passenger asks");
        assert!(squared >= 0.0, "a square");
        !blocked
    }

    /// The transports' reach test (`FUN_006090ed`) of transport `host` for passenger `index`,
    /// with the reach `load_range²`: on one area, the passenger's path distance to the
    /// transport's tile squared within it, or else the passenger on a tile round the transport
    /// (class slot 17, a corner between two walls left out, 006310f1); across areas, the passengers' rendezvous tile of the transport's load
    /// goal (else the fallback of `FUN_00609c7b`) within the reach of the passenger, and of
    /// both together, then a path from the passenger to it, or else the passenger within the
    /// reach of the transport with no wall between.
    pub(crate) fn load_reach(&mut self, host: u32, index: u32) -> bool {
        let (carrier, unit) =
            (self.units()[crate::map::index(host)], self.units()[crate::map::index(index)]);
        let range = self.class_of(&carrier).load_range;
        let reach = (X87::load(range) * range).store();
        let (own, other) = (signed(self.anchor(&carrier)), signed(unit.tile()));
        if self.record_at(own) == self.record_at(other) {
            // The distance is asked twice and the first stored, as in `unload_reach`.
            let first = self.path_distance(index, (other, own), false);
            let second = self.path_distance(index, (other, own), false);
            if X87::load(second) * first <= reach {
                return true;
            }
            // Slot 17 with both flags 0 (006091c4): a corner between two walls is no way in.
            let (corner, size) = self.footprint(&carrier);
            let mut ring = super::places::Ring::new();
            self.ring(corner, size, true, &mut ring);
            return ring.tiles().contains(&other);
        }
        let point = match carrier.goal.target {
            Target::Load { passenger: (x, y), .. } => (i32::from(x), i32::from(y)),
            _ => self.passenger_side_apart(&carrier, (own, other, own, false)),
        };
        if point == crate::unload_approach::NONE {
            return false;
        }
        let near = point_squared(&unit, point);
        if near >= reach {
            return false;
        }
        let far = point_squared(&carrier, point);
        if far + near.store() >= reach {
            return false;
        }
        if self.path_distance(index, (other, point), false) != UNREACHED {
            return true;
        }
        let (dy, dx) = (X87::load(carrier.y) - unit.y, X87::load(carrier.x) - unit.x);
        assert!(reach >= 0.0, "a square");
        dy * dy + dx * dx < reach && !self.walls_between(other, own).blocked
    }

    /// Whether ReacquireGoal reaches the load goal's hook for unit `index` (a transport's
    /// load goal, held by the transport or a passenger's clone), which stands it.
    pub(super) fn load_reacquires(&self, index: u32) -> bool {
        let reacquires = self.load_asker(index).is_some_and(|asker| !asker.garrison);
        assert!(index < self.unit_count, "a unit of the table");
        assert!(!reacquires || self.units()[crate::map::index(index)].goal.is_some(), "a goal");
        reacquires
    }

    /// The load goal's entries (`EEUGLoadContainer::EnterAction` 006136fc) for the transport
    /// holding it or a passenger holding its clone; `None` for any other unit or action.
    pub(super) fn load_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        let asker = self.load_asker(index)?;
        match entered {
            // TryLoadUnit (goal slot 36, 00614a6e) when the passenger may board.
            passenger::LOAD_INTO_CONTAINER => {
                if self.loadable(&asker) {
                    let host = asker.host.expect("a loadable passenger has its container");
                    if asker.garrison {
                        self.enter_garrison(index, host);
                    } else {
                        self.try_load(index, host);
                    }
                }
            }
            // `FUN_0061329c`: with no room left, the set is emptied (`FUN_00613419`).
            super::garrisons::container::BUMP_EXTRA_LOADABLE_UNITS => {
                if self.load_room(&asker) == 0 {
                    let id = asker.host.map(|h| self.units()[crate::map::index(h)].id);
                    self.bump_passengers(id);
                }
            }
            // The container's and the passenger's waits stand and play an idle animation.
            super::garrisons::container::WAIT_FOR_PASSENGERS | passenger::WAIT_FOR_TRANSPORT => {
                self.container_wait_animation(index);
            }
            // The passenger leaves the container goal's set and its own (`FUN_00613a4c`).
            passenger::CANNOT_REACH_CONTAINER => {
                if let Target::Board { own, .. } = &mut self.unit_mut(index).goal.target {
                    own.left = true;
                }
                if asker.garrison {
                    self.unit_mut(index).garrison_into = None;
                } else if !matches!(asker.unit.ferry, Ferry::Carried { .. }) {
                    self.unit_mut(index).ferry = Ferry::None;
                }
            }
            12001..=12008 => {}
            // ReacquireGoal reaches the hook only under a transport's load goal (type 7, held
            // by the transport or a passenger's clone; 0061ad41 case 5001), whose last branch
            // stands and plays an idle animation with its draw (006136fc), as the waits do.
            action::REACQUIRE_GOAL if !asker.garrison => {
                self.container_wait_animation(index);
                return Some(None);
            }
            _ => return None,
        }
        assert!(entered >= passenger::LOAD_INTO_CONTAINER, "a container action");
        assert!(entered <= passenger::CANNOT_REACH_CONTAINER, "a container action");
        Some(None)
    }

    /// `EEUGLoadTransport::TryLoadUnit` (00614a6e): the passenger leaves the set and boards
    /// ([`World::board`]: aboard with room for its population, else Idle outside).
    fn try_load(&mut self, index: u32, host: u32) {
        self.board(index, host);
        let unit = self.units()[crate::map::index(index)];
        assert!(!matches!(unit.ferry, Ferry::Boarding { .. }), "out of the set");
        assert!(unit.alive, "a living passenger");
    }

    /// Unit `index` dies as `how` says, its goals still at hand. The set of a load goal holds
    /// its units themselves (counted references, `AddUnitToSetIfAbsent` 0061321d), and nothing
    /// of a death looks for them there: `EEComplexUnit::Kill` (005ed43f) empties the goal queue
    /// (005e9664), whose clones' slot 19 (00613992) takes the unit out of the set of the
    /// container each names, and no more. So a passenger killed on its way leaves, and one that
    /// an order had sent elsewhere stays for as long as the container holds the goal: it counts
    /// toward the set's size (0040dd91) and its population (00614a34), the container waits for
    /// it, and whoever is sent aboard next joins that same goal with its reach.
    ///
    /// Nor does slot 19 take it out of the set of a container made anew earlier in the tick: the
    /// clone names the old one, whose kill left it no goal (`+0x1ec`, 006139ac), and the new one
    /// holds a copy of the goal with its set. So a passenger killed between its ship's upgrade
    /// and the tick's swaps is waited for from then on (NeoEE, sea game 843, tick 8,937).
    /// Returns the containers whose sets it stays in, which its body keeps so that a saved game
    /// lists it there (00613a5c).
    pub(crate) fn dead_still_awaited(&mut self, index: u32, how: crate::units::Killed) -> Awaiting {
        use crate::units::Killed;
        let mut still = Awaiting::default();
        self.garrison_goals_leave(index);
        let dead = self.units()[crate::map::index(index)];
        if !matches!(how, Killed::Dying | Killed::Gone) {
            return still;
        }
        let population = self.kind(dead.owner, dead.class).population;
        let population = u16::try_from(population).unwrap_or(u16::MAX);
        let garrison = dead.garrison_into.filter(|id| !dead.awaited_by.holds(*id));
        // Its clone still names a ship made anew this tick: only then is it bound for no unit.
        let bound = match dead.ferry {
            Ferry::Boarding { transport } if self.index_of(transport).is_none() => Some(transport),
            _ => None,
        };
        let bound = bound.filter(|id| !dead.awaited_by.holds(*id));
        for container in dead.awaited_by.iter().chain(garrison).chain(bound) {
            let Some(host) = self.container_or_new(container) else { continue };
            if self.units()[crate::map::index(host)].alive {
                self.dead_joins(host, population);
                still.add(self.units()[crate::map::index(host)].id);
            }
        }
        assert!(!dead.awaited_by.holds(dead.id), "not its own passenger");
        assert!(dead.garrison_into != Some(dead.id), "not its own citizen");
        still
    }

    /// Where container `id` stands in the table, or the unit made anew from it this tick, when
    /// that is its owner's and holds the goal.
    pub(crate) fn container_or_new(&self, id: u32) -> Option<u32> {
        if let Some(host) = self.index_of(id) {
            return Some(host);
        }
        let (_, new) = self.unit_swaps.replaced(id)?;
        let host = self.index_of(new)?;
        let kept =
            self.unit_swaps.owner_of(id) == Some(self.units()[crate::map::index(host)].owner);
        assert!(new != id, "another unit");
        assert!(host < self.unit_count, "a unit of the table");
        (kept && (self.holds_load(new) || self.holds_garrison(new))).then_some(host)
    }

    /// One more of the dead, taking `population`, in the set of container `host`.
    pub(crate) fn dead_joins(&mut self, host: u32, population: u16) {
        let container = self.unit_mut(host);
        let (count, taken) = container.awaited_dead;
        container.awaited_dead = (count.saturating_add(1), taken.saturating_add(population));
        assert!(container.awaited_dead.0 > 0, "one at least");
        assert!(container.awaited_dead.1 >= taken, "no less room taken");
    }

    /// Everybody in transport `id`'s set is let go (`FUN_00613419`).
    fn bump_passengers(&mut self, id: Option<u32>) {
        let Some(id) = id else { return };
        if let Some(host) = self.index_of(id) {
            self.unit_mut(host).awaited_dead = (0, 0);
        }
        for at in 0..self.unit_count {
            let unit = self.units()[crate::map::index(at)];
            if unit.ferry == (Ferry::Boarding { transport: id }) {
                self.unit_mut(at).ferry = Ferry::None;
            }
            if unit.awaited_by.holds(id) {
                self.unit_mut(at).awaited_by.remove(id);
            }
        }
        let host = self.unit(id);
        assert!(host.is_none_or(|host| host.awaited_dead == (0, 0)), "no dead awaited");
        assert!(crate::units::names_unit(id), "a unit id");
        assert!(self.unit_count <= u32::try_from(self.units().len()).expect("small"));
    }

    /// A goal of unit `index` destroyed (`crate::crowding`): a transport's load goal takes its
    /// set with it (`EEUGLoadTransport::~EEUGLoadTransport`, the set at `+0x24`), so every
    /// passenger still bound for it is out; a passenger's clone removed while it is not aboard
    /// (slot 19, 00613992) takes it out of the set of the load goal its transport holds
    /// (`FUN_00613cf3`, then `FUN_00613a4c`), and leaves it in a set waiting behind another
    /// goal. Before, a set outlived its goal: a transport that went Idle full from
    /// WaitForPassengers left the passengers it had turned away bound for it, to board the
    /// next time it passed.
    pub(crate) fn load_goal_dropped(&mut self, index: u32, goal: &Goal) {
        let unit = self.units()[crate::map::index(index)];
        match goal.target {
            Target::Load { .. } => self.bump_passengers(Some(unit.id)),
            // A garrison's goal has its set too.
            Target::Garrison { .. } => self.bump_bound_for(unit.id),
            Target::Board { container, garrison: false, .. } => {
                let holds = self.holds_load(container);
                let bound = unit.ferry == (Ferry::Boarding { transport: container });
                if holds && bound {
                    self.unit_mut(index).ferry = Ferry::None;
                }
                let after = self.units()[crate::map::index(index)].ferry;
                assert!(!(holds && bound) || after == Ferry::None, "out of the set");
                assert!(container != unit.id, "a passenger is not its own container");
            }
            _ => {}
        }
        assert!(index < self.unit_count, "a unit of the table");
    }

    /// A passenger at index `index` is about to lose its clone of a transport's load goal: while
    /// the transport holds the goal, it goes on waiting for the passenger (its set keeps it),
    /// until the clone's slot 19 takes the passenger out ([`World::garrison_goals_leave`]),
    /// called where its goals are advanced or emptied, not where one is only pushed.
    pub(crate) fn still_awaited(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Ferry::Boarding { transport } = unit.ferry else { return };
        // The clone may be behind the auto waypoints of a way round, which go with it.
        let behind = matches!(
            unit.order_goal().target,
            Target::Board { container, garrison: false, .. } if container == transport
        );
        let boards = self.boards_live(&unit) || behind && self.has_passenger_actions(&unit);
        let holds = boards && self.holds_load(transport);
        if holds {
            // Beside any it left before: each goal's set is its own (0061321d).
            self.awaited_add(index, transport);
        }
        assert!(transport != unit.id, "a passenger is not its own transport");
        assert!(!holds || self.units()[crate::map::index(index)].awaited_by.holds(transport));
    }

    /// Whether unit `id`'s order is a transport's load goal.
    pub(crate) fn holds_load(&self, id: u32) -> bool {
        assert!(crate::units::names_unit(id), "a unit id");
        self.index_of(id).is_some_and(|at| {
            assert!(self.units()[crate::map::index(at)].id == id, "the one asked for");
            let order = self.units()[crate::map::index(at)].order_goal();
            matches!(order.target, Target::Load { .. })
        })
    }

    /// Whether unit `id`'s order is a garrison's load goal.
    pub(crate) fn holds_garrison(&self, id: u32) -> bool {
        assert!(crate::units::names_unit(id), "a unit id");
        self.index_of(id).is_some_and(|at| {
            let order = self.units()[crate::map::index(at)].order_goal();
            matches!(order.target, Target::Garrison { .. })
        })
    }

    /// The clone of a garrison's load goal at the head of unit `index`'s queue is popped
    /// (`AdvanceGoalQueue` 005eae25 calls its slot 19 first, 00613992): see
    /// [`World::garrison_goals_leave`].
    pub(crate) fn garrison_head_leaves(&mut self, index: u32) {
        let goal = self.units()[crate::map::index(index)].goal;
        self.garrison_goal_leaves(index, &goal);
        assert!(index < self.unit_count, "a unit of the table");
        assert_eq!(self.units()[crate::map::index(index)].goal, goal, "the goal itself stays");
    }

    /// Unit `index`'s goal queue is about to be cleared (`ClearGoalQueue_005e9664` calls every
    /// goal's slot 19 first, 00613992): the clone of a garrison's load goal takes its citizen out
    /// of the set of the goal the building holds. A goal pushed in its place
    /// (`PushUnitGoal_005f05bd`) does not, so a citizen ordered elsewhere by a click stays in
    /// the set, and the building waits for it.
    pub(crate) fn garrison_goals_leave(&mut self, index: u32) {
        self.garrison_head_leaves(index);
        // The order the auto waypoints lead to is one of the queue's goals.
        let unit = &self.units()[crate::map::index(index)];
        if unit.chain.head(&unit.goal).is_some() {
            let order = unit.chain.order;
            self.garrison_goal_leaves(index, &order);
        }
        for at in 0..crate::goal_queues::QUEUED_MAX {
            let unit = &self.units()[crate::map::index(index)];
            let Some(goal) = self.goals_queued(unit).get(at).copied() else { break };
            self.garrison_goal_leaves(index, &goal);
        }
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.garrison_into != Some(unit.id), "never bound for itself");
    }

    /// Slot 19 (00613992) of `goal`, one of unit `index`'s.
    fn garrison_goal_leaves(&mut self, index: u32, goal: &Goal) {
        let Target::Board { container, garrison, .. } = goal.target else { return };
        if !garrison {
            // A transport's passenger leaves the set the same way; its `ferry` goes with the
            // goal itself ([`World::load_goal_dropped`]).
            let holds = self.holds_load(container);
            let unit = self.unit_mut(index);
            // One aboard already (`u+0x1d8`) is left as it is (006139a3).
            if holds && !unit.held {
                unit.awaited_by.remove(container);
            }
            assert!(!holds || unit.held || !unit.awaited_by.holds(container), "out of the set");
            return;
        }
        let holds = self.holds_garrison(container);
        let unit = self.unit_mut(index);
        assert!(container != unit.id, "a citizen is not its own garrison");
        if holds && unit.garrison_into == Some(container) {
            unit.garrison_into = None;
        }
        if holds && !unit.held {
            unit.awaited_by.remove(container);
        }
        assert!(!holds || unit.garrison_into != Some(container), "out of the set");
    }

    /// A scripted transport `host` takes passengers (`EEMLoadTransport::Execute` 004b9446):
    /// unless it already holds a load goal ([`First::Anew`] asks nothing of it), a new one
    /// (`FUN_0061487f`) with the rendezvous tiles `own` and `passengers` and the reach `reach`
    /// replaces its goal, and it enters PrepareToMove, or PickedUpLoadableUnits when it cannot
    /// move (`stats+0xac` at most 0; a trigger's order, [`First::Advance`], enters PrepareToMove
    /// either way, 005b2c59). Returns the passengers' rendezvous tile of the goal it holds.
    pub(crate) fn load_goal(
        &mut self,
        host: u32,
        own: (u16, u16),
        passengers: (u16, u16),
        (reach, first): (u16, First),
    ) -> (u16, u16) {
        let carrier = self.units()[crate::map::index(host)];
        assert!(self.has_container_actions(&carrier), "a scripted transport");
        // `EEMLoadTransport::Execute` asks the transport's order (`+0x1ec`), behind any auto
        // waypoints.
        let held = carrier.order_goal().target;
        if let (Target::Load { passenger, .. }, false) = (held, first == First::Anew) {
            return passenger;
        }
        self.clear_builds(host);
        self.before_boarding(host, if first == First::Advance { first } else { First::Push });
        let target = Target::Load { x: own.0, y: own.1, passenger: passengers, reach };
        self.push_goal(host, Goal { target, player: true, attempts: 0 }, false);
        let mobile = self.kind(carrier.owner, carrier.class).maximum_velocity > 0.0;
        let start = if mobile || first == First::Advance {
            action::PREPARE_TO_MOVE
        } else {
            super::garrisons::container::PICKED_UP_LOADABLE_UNITS
        };
        self.enter(host, start);
        assert!(self.units()[crate::map::index(host)].alive, "the living load");
        assert!(passengers.0 < 4096 && passengers.1 < 4096, "a tile");
        passengers
    }

    /// What an order to board does to goal queue 0 of unit `index` before its push (see
    /// [`First`]).
    pub(crate) fn before_boarding(&mut self, index: u32, first: First) {
        match first {
            First::Push | First::Anew => {}
            First::Advance => {
                // The advance activates the goal that comes up (`World::advance_and_activate`).
                if self.units()[crate::map::index(index)].action == 0 {
                    let _ = self.advance_goal(index);
                } else {
                    self.advance_and_activate(index);
                }
            }
            First::Clear => self.clear_goals(index),
        }
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "the living board");
        let pushes = matches!(first, First::Push | First::Anew);
        assert!(pushes || unit.place.is_none(), "its worker place given up");
    }

    /// A scripted passenger `index` takes the clone of transport `transport`'s load goal (goal
    /// slot 4): it joins the set, the clone replaces its goal, and it enters PrepareToMove.
    /// With `garrison`, a citizen takes a garrison's clone and is bound for it. The clone is a
    /// player's order as the goal it copies is (`Clone` 006142e8, `+0x1c`): a transport's
    /// always (0061487f's four callers push 1), a garrison's not when the Garrison command made
    /// it (004b912f pushes 0), so a citizen sent inside still runs from an attacker. It copies the
    /// goal's count too, and the container the goal names: for a building made in another's place
    /// that is the old one (006146f2), dead, so the citizen finds its container dead and goes Idle,
    /// waited for by the building all the same.
    pub(crate) fn board_goal(
        &mut self,
        index: u32,
        (container, garrison): (u32, bool),
        point: (u16, u16),
        first: First,
    ) {
        self.before_boarding(index, first);
        self.still_awaited(index);
        // The clone copies the reach with the goal (`+0x64`, 0061499b).
        let order = self.unit(container).map(|host| host.order_goal().target);
        let reach = match order {
            Some(Target::Load { reach, .. }) if !garrison => reach,
            _ => 0,
        };
        let host = self.unit(container).filter(|_| garrison);
        let (named, count) = match host.map(|host| match host.goal.target {
            held @ Target::Garrison { .. } => held,
            _ => self.garrison_target(host),
        }) {
            Some(Target::Garrison { count, other, .. }) => {
                (other.unwrap_or(container), Some(count))
            }
            _ => (container, None),
        };
        let own = super::OwnSet { reach, left: false, count };
        let target = Target::Board { container: named, x: point.0, y: point.1, garrison, own };
        // A garrison's clone keeps its goal's flag (`Clone` 006142e8 copies `+0x1c`), which a
        // player's message leaves clear (00614120 with 0).
        let held = self.unit(container).map(|host| host.goal);
        let held = held.filter(|g| garrison && matches!(g.target, Target::Garrison { .. }));
        let player = held.is_none_or(|goal| goal.player);
        self.push_goal(index, Goal { target, player, attempts: 0 }, false);
        if garrison {
            // A building left for another by a push goes on waiting too, while it has its goal.
            let left = self.units()[crate::map::index(index)].garrison_into;
            let left = left.filter(|id| *id != container && self.holds_garrison(*id));
            self.unit_mut(index).garrison_into = (named == container).then_some(container);
            if let Some(left) = left {
                self.awaited_add(index, left);
            }
        } else {
            self.unit_mut(index).ferry = Ferry::Boarding { transport: container };
        }
        if named == container {
            // Bound again for the container that waited: in its set once.
            self.unit_mut(index).awaited_by.remove(container);
        } else {
            self.awaited_add(index, container);
        }
        self.enter(index, action::PREPARE_TO_MOVE);
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "a living passenger");
        assert!(Self::member(&unit, container, garrison) || unit.goal.target != target);
    }
}

/// A tile's coordinates, signed.
fn signed((x, y): (u32, u32)) -> (i32, i32) {
    let tile = (i32::try_from(x).expect("small map"), i32::try_from(y).expect("small map"));
    assert!(tile.0 >= 0 && tile.1 >= 0, "on the map");
    tile
}

/// `FUN_0060a845`: the squared distance from a unit's position to a tile's corner, on the x87
/// stack (`dy² + dx²`), left there.
fn point_squared(unit: &Unit, (x, y): (i32, i32)) -> X87 {
    #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
    let (dy, dx) = (X87::load(unit.y) - y as f32, X87::load(unit.x) - x as f32);
    let squared = dy * dy + dx * dx;
    assert!(squared >= 0.0, "a square");
    squared
}

/// The rendezvous tests (12011 and 12012): the squared distance from the unit to its point's
/// corner, kept on the x87 stack, and whether it is at most 1.
fn corner_squared(unit: &Unit, (x, y): (u16, u16)) -> (f64, bool) {
    let (dy, dx) = (X87::load(unit.y) - f32::from(y), X87::load(unit.x) - f32::from(x));
    let squared = (dy * dy + dx * dx).double();
    assert!(squared >= 0.0, "a square");
    (squared, squared <= f64::from(REACHED_SQUARED))
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::{CONTAINER_HAS_LOST_GOAL, CONTAINER_IN_RANGE, passenger};
    use crate::behavior::{Behaviors, Goal, OwnSet, Stance, Target, action};
    use crate::command::{Action, Command};
    use crate::transport::Ferry;
    use crate::units::Unit;
    use crate::world::tests::Fixture;
    use std::vec;
    use std::vec::Vec;

    /// `Load Container.tai` with the movement actions of `Transport.tai`, without the death,
    /// attack and unload actions.
    pub(crate) const TRANSPORT: &[u8] = b"BumpExtraLoadableUnits { ExtraLoadableUnitsBumped true(TurnToUnitFacing) }
PickedUpLoadableUnits {
  ContainerIsFull true(BumpExtraLoadableUnits)
  allof(CanIMove,NoMoreWaypoints) true(TurnToUnitFacing)
  allof(CanIMove,NoMoreLoadableUnitsToPickUp) true(TurnToUnitFacing)
  CanIMove true(Advance)
  NoMoreLoadableUnitsToPickUp true(Idle)
}
PrepareToMove { allof(GoalIsLoadContainer,NoMoreLoadableUnitsToPickUp) true(TurnToUnitFacing) }
TurnToUnitFacing {
  anyof(UnitFacingNotRequired,CompletedUnitFacing) true(ReacquireGoal)
  GoalIsLocation false(ReacquireGoal)
}
ReacquireGoal {
  allof(GoalIsLoadContainer,HaveNotReachedRendezvousPoint,MoreLoadableUnitsToPickUp) true(PrepareToMove)
  allof(GoalIsLoadContainer,HaveReachedRendezvousPoint,MoreLoadableUnitsToPickUp) true(WaitForPassengers)
  GoalIsLoadContainer true(Idle)
}
WaitForPassengers { NoMoreLoadableUnitsToPickUp true(Idle) }
PrepareToMove {
  NoMoreWaypoints true(TurnToUnitFacing)
  MovePreparationComplete true(Advance)
}
RepathAroundObstacle { MovePreparationComplete true(Advance) false(Idle) }
Advance {
  NoMoreLoadableUnitsToPickUp true(TurnToUnitFacing)
  ArrivedAtMoveWaypoint true(GetNextMoveWaypoint)
  ObstacleDetected true(RepathAroundObstacle)
}
GetNextAutoWaypoint { UnitHasGoal true(PrepareToMove) false(Idle) }
ReacquireGoal { GoalIsLocation true(Idle) }
GetNextMoveWaypoint {
  allof(GoalIsLoadContainer,NextWaypointRetrieved) true(PickedUpLoadableUnits)
  ShouldMoveToNextAutoWaypoint true(GetNextAutoWaypoint)
  NextWaypointRetrieved true(Advance)
  NoMoreWaypoints true(TurnToUnitFacing) false(TurnToUnitFacing)
}
";

    /// The reach of a transport for a passenger is measured to its kept tile, the low corner of
    /// its footprint (`FUN_006090ed` reads `+0x1c` and `+0x20`, set by 00636b26), not to the tile
    /// under its middle: four tiles wide about (32, 32) its corner is (30, 30), 4 tiles from a
    /// passenger on (26, 30) and inside a range of 5, where its middle is 6 away.
    #[test]
    fn a_wide_transport_s_reach_is_from_its_corner() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[1].tile_size = 4;
        fixture.classes[1].load_range = 5.0;
        let mut world = fixture.world(7);
        let host = world.spawn(1, 1, 32.0, 32.0, None).unwrap();
        let near = world.spawn(1, 2, 26.5, 30.5, None).unwrap();
        let far = world.spawn(1, 2, 24.5, 30.5, None).unwrap();
        let [host, near, far] = [host, near, far].map(|id| world.index_of(id).unwrap());
        let carrier = world.units()[crate::map::index(host)];
        assert_eq!(world.anchor(&carrier), (30, 30), "the low corner");
        assert_eq!(carrier.tile(), (32, 32), "the middle");
        assert!(world.load_reach(host, near), "4 tiles from the corner");
        assert!(!world.load_reach(host, far), "6 tiles from the corner");
    }

    /// A passenger at a corner of its transport boards from there, but not when both tiles beside
    /// the corner hold a wall: the reach test asks slot 17 with its flags 0 (`FUN_006090ed` at
    /// 006091c4), so `EEGetBlockRing` (00630c57) leaves that corner out. One wall leaves it in.
    /// NeoEE, party save of 2026-12-23, seed 6125, tick 5,759 after the load: a man beside a
    /// Fortress, two enemy walls round its corner, walked on where the port's boarded.
    #[test]
    fn a_corner_between_two_walls_does_not_reach_the_transport() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[1].tile_size = 2;
        // The corner is 2 tiles from the transport's own: farther than its reach by path.
        fixture.classes[1].load_range = 1.5;
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[crate::repair_sites::WALL_SET as usize][0] |= 1 << 3;
        fixture.sets = sets;
        let mut world = fixture.world(7);
        let host = world.spawn(1, 1, 31.0, 31.0, None).unwrap();
        let rider = world.spawn(1, 2, 32.5, 32.5, None).unwrap();
        let [host, rider] = [host, rider].map(|id| world.index_of(id).unwrap());
        assert_eq!(world.anchor(&world.units()[crate::map::index(host)]), (30, 30), "low corner");
        assert!(world.load_reach(host, rider), "at the corner");
        world.spawn(1, 3, 31.5, 32.5, None).unwrap();
        assert!(world.load_reach(host, rider), "one wall beside it");
        world.spawn(1, 3, 32.5, 31.5, None).unwrap();
        assert!(!world.load_reach(host, rider), "between two walls");
    }

    /// The passenger actions and the walk of `Generic Movement.tai`, without the enemy scan.
    pub(crate) const PASSENGER: &[u8] = b"PrepareToMove {
  allof(GoalIsLoadContainer,ContainerInRange) true(WaitForTransport)
  NoMoreWaypoints true(TurnToUnitFacing)
  MovePreparationComplete true(Advance)
}
Advance {
  ArrivedAtMoveWaypoint true(GetNextMoveWaypoint)
  ObstacleDetected true(RepathAroundObstacle)
}
RepathAroundObstacle { MovePreparationComplete true(Advance) false(Idle) }
GetNextAutoWaypoint { UnitHasGoal true(PrepareToMove) false(Idle) }
GetNextMoveWaypoint {
  allof(GoalIsLoadContainer,NextWaypointRetrieved) true(GetContainerProgress)
  ShouldMoveToNextAutoWaypoint true(GetNextAutoWaypoint)
  NextWaypointRetrieved true(Advance) false(TurnToUnitFacing)
}
TurnToUnitFacing {
  GoalIsLoadContainer true(GetContainerProgress)
  anyof(UnitFacingNotRequired,CompletedUnitFacing) true(ReacquireGoal)
  UnitHasGoal false(ReacquireGoal)
}
ReacquireGoal {
  GoalIsLocation true(Idle)
  GoalIsLoadContainer true(ReacquireLoadContainer)
  UnitHasGoal false(Idle)
}
ReacquireLoadContainer { ContainerInRange true(WaitForTransport) false(PrepareToMove) }
LoadIntoContainer { LoadableUnitLoaded true(Idle) }
GetContainerProgress {
  ContainerIsDead true(Idle)
  ContainerHasLostGoal true(Idle)
  ContainerInRange true(LoadIntoContainer)
  allof(GoalIsLoadContainer,NoMoreWaypoints,HaveNotReachedRendezvousPoint) true(PrepareToMove)
  allof(GoalIsLoadContainer,NoMoreWaypoints,HaveReachedRendezvousPoint) true(WaitForTransport)
  NoMoreWaypoints true(PrepareToMove) false(Advance)
}
WaitForTransport {
  ContainerIsDead true(Idle)
  ContainerHasLostGoal true(Idle)
  ContainerInRange true(LoadIntoContainer)
  allof(NoMoreWaypoints,ContainerHasNoMoreWaypoints) true(CannotReachContainer)
}
CannotReachContainer { AlwaysTrue true(PrepareToMove) }
";

    /// Loads a script into storage the test keeps.
    pub(crate) fn table<'a>(
        script: &'a [u8],
        storage: &'a mut (Vec<tai::Action>, Vec<tai::Transition>, Vec<u16>),
    ) -> tai::Table<'a> {
        let storage = tai::Storage {
            actions: &mut storage.0,
            transitions: &mut storage.1,
            conditions: &mut storage.2,
        };
        tai::load(script, &mut |_| None, storage).unwrap()
    }

    pub(crate) fn storage(actions: usize) -> (Vec<tai::Action>, Vec<tai::Transition>, Vec<u16>) {
        (vec![tai::Action::default(); actions], vec![tai::Transition::default(); 96], vec![0; 160])
    }

    /// A computer player's transport told to board again takes a new load goal and sets out anew,
    /// its set the new list alone (0044ac8e); a player's load joins the goal it holds, and the
    /// transport goes on with what it does.
    #[test]
    fn a_second_boarding_gives_the_transport_a_new_goal() {
        use super::First;
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        carrier.transport_capacity = 4;
        carrier.load_range = 1.5;
        carrier.behavior_group = 1;
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].behavior_group = 2;
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
        let [near, far] = [3.5, 5.5].map(|x| world.spawn(1, 1, x, 4.5, None).unwrap());
        world.step();
        let host = world.index_of(transport).unwrap();
        let bound = Ferry::Boarding { transport };
        let _ = world.load_list(1, &[near], transport, First::Anew);
        assert!(matches!(world.units()[host as usize].goal.target, Target::Load { .. }), "meets");
        world.enter(host, action::ADVANCE);
        let _ = world.load_list(1, &[far], transport, First::Push);
        assert_eq!(world.units()[host as usize].action, action::ADVANCE, "joined under way");
        assert_eq!([near, far].map(|id| world.unit(id).unwrap().ferry), [bound; 2], "both in");
        let _ = world.load_list(1, &[far], transport, First::Anew);
        assert_ne!(world.units()[host as usize].action, action::ADVANCE, "sets out anew");
        assert_eq!(world.unit(near).unwrap().ferry, Ferry::None, "out of the new set");
        assert_eq!(world.unit(far).unwrap().ferry, bound, "in it");
    }

    /// A computer player's boarding gives the load goal to every unit it lists for a ship
    /// (0044af68, whose constructor 00613080 asks nothing of them), also one that ship's class
    /// refuses; a player's message splits its list by the class (0060a1fe) and the refused walk.
    #[test]
    fn a_computer_s_boarding_asks_the_ship_nothing_of_its_list() {
        use super::First;
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let stances = [Stance::default()];
        for (first, boards) in [(First::Push, false), (First::Anew, true), (First::Clear, true)] {
            // Each world its own fixture, whose path storage a world leaves used.
            let mut fixture = Fixture::new();
            let mut carrier = fixture.classes[1];
            carrier.unit_class = crate::transport::KINDS[0];
            carrier.transport_capacity = 4;
            carrier.load_range = 1.5;
            carrier.behavior_group = 1;
            fixture.classes.push(carrier);
            let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
            fixture.classes[1].fits[0] = false;
            fixture.classes[1].population = 1;
            fixture.classes[1].behavior_group = 2;
            let mut world = fixture.world(2);
            world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
            let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
            let rider = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
            world.step();
            let met = world.load_list(1, &[rider], transport, first);
            assert_eq!(met.is_some(), boards, "{first:?}: a load goal");
            let order = world.unit(rider).unwrap().order_goal().target;
            assert_eq!(matches!(order, Target::Board { .. }), boards, "{first:?}: {order:?}");
            let bound = world.unit(rider).unwrap().ferry == Ferry::Boarding { transport };
            assert_eq!(bound, boards, "{first:?}: in the set");
        }
    }

    /// A passenger's clone that comes to the head after its transport dropped the load stays a
    /// load goal: the passenger walks toward the rendezvous until GetContainerProgress finds
    /// the goal lost and it goes Idle (NeoEE's citizen in fleet game 311, ticks 8502 to 8528),
    /// neither walking on to the tile nor boarding.
    #[test]
    fn a_clone_outlives_its_transport_s_load_and_goes_idle() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        carrier.transport_capacity = 4;
        (carrier.load_range, carrier.unload_range) = (1.5, 2.0);
        (carrier.attack, carrier.combat_type, carrier.hit_points) = (0.0, None, 100);
        carrier.behavior_group = 1;
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].behavior_group = 2;
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
        let rider = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
        let index = world.index_of(rider).unwrap();
        let target = Target::Board {
            container: transport,
            x: 9,
            y: 4,
            garrison: false,
            own: OwnSet::LISTED,
        };
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        assert!(world.unit(transport).unwrap().goal.target == Target::None, "no load");
        let start = world.activate_boarding(index);
        assert_eq!(start, Some(action::PREPARE_TO_MOVE), "activated");
        let unit = *world.unit(rider).unwrap();
        assert_eq!((unit.goal.target, unit.ferry), (target, Ferry::None), "still the clone");
        world.enter(index, action::PREPARE_TO_MOVE);
        let mut seen = Vec::new();
        for _ in 0..400 {
            world.step();
            seen.push(world.unit(rider).unwrap().action);
            if seen.last() == Some(&action::IDLE) {
                break;
            }
        }
        assert!(seen.contains(&passenger::GET_CONTAINER_PROGRESS), "progress asked: {seen:?}");
        assert_eq!(seen.last(), Some(&action::IDLE), "the goal is lost: {seen:?}");
        let unit = world.unit(rider).unwrap();
        assert!(!unit.held && unit.tile() != (9, 4), "short of the tile, on the map");
        assert_eq!(world.aboard(transport).0, 0, "nobody boards");
    }

    /// A passenger whose head goal is not its load, such as an auto waypoint of the way there,
    /// passes within its transport's reach and walks on: only LoadIntoContainer calls
    /// `TryLoadUnit` (00614a6e). One whose script has no passenger actions walks the port's own
    /// way and boards by the distance (NeoEE, fleet game 91025, tick 8500).
    #[test]
    fn a_passenger_on_a_waypoint_walks_past_its_transport() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        (carrier.transport_capacity, carrier.load_range) = (4, 3.0);
        carrier.behavior_group = 1;
        (fixture.classes[1].fits[0], fixture.classes[1].population) = (true, 1);
        // The transport's script, which has none of the passenger's actions.
        let mut plain = fixture.classes[1];
        plain.behavior_group = 1;
        fixture.classes[1].behavior_group = 2;
        fixture.classes.push(carrier);
        fixture.classes.push(plain);
        let count = u16::try_from(fixture.classes.len()).unwrap();
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let transport = world.spawn(1, count - 2, 9.5, 6.5, None).unwrap();
        for (class, scripted) in [(1, true), (count - 1, false)] {
            let rider = world.spawn(1, class, 8.5, 5.5, None).unwrap();
            let index = world.index_of(rider).unwrap();
            let goal = |target| Goal { target, player: true, attempts: 0 };
            world.push_goal(index, goal(Target::location(3, 5)), false);
            let load = Target::Board {
                container: transport,
                x: 9,
                y: 6,
                garrison: false,
                own: OwnSet::LISTED,
            };
            world.goal_push_back(index, goal(load), None);
            world.unit_mut(index).ferry = Ferry::Boarding { transport };
            let unit = *world.unit(rider).unwrap();
            assert_eq!(world.has_passenger_actions(&unit), scripted, "class {class}'s script");
            assert!(!world.boards_live(&unit), "the load is not at the head");
            world.ferry_turn(index);
            let after = world.unit(rider).unwrap();
            assert_eq!(after.held, !scripted, "class {class} aboard by the distance");
            assert_eq!(after.goal.target == Target::location(3, 5), scripted, "walks on");
        }
    }

    /// A passenger bound for a transport replaced this tick heads for the point it had beside the
    /// old one: the load goal's pointer (`+0x50`) is to that one until the tick's end, and
    /// `GetDestination` (006132b4) asks nothing of its life.
    #[test]
    fn a_passenger_keeps_its_point_by_a_transport_replaced_this_tick() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        (carrier.transport_capacity, carrier.load_range) = (4, 1.5);
        carrier.behavior_group = 1;
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].behavior_group = 2;
        fixture.classes.push(carrier);
        fixture.classes.push(carrier);
        let class = u16::try_from(fixture.classes.len() - 2).unwrap();
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let transport = world.spawn(1, class, 9.5, 6.5, None).unwrap();
        let rider = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
        world.step();
        let index = world.index_of(rider).unwrap();
        let target = Target::Board {
            container: transport,
            x: 8,
            y: 6,
            garrison: false,
            own: OwnSet::LISTED,
        };
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        assert!(world.boards_live(&world.units()[index as usize]), "a live load");
        let before = world.passenger_destination(index, (0.0, 0.0, 0.0));
        assert!(before.is_some(), "a point beside it");
        world.added.ticking = true;
        world.convert_units(1, i32::from(class), i32::from(class) + 1);
        assert!(world.unit(transport).is_none(), "rebuilt under a new id");
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        assert_eq!(world.passenger_destination(index, (0.0, 0.0, 0.0)), before, "the same point");
    }

    /// A land transport ordered to take two scripted units aboard holds the load goal (tag 16,
    /// saved) and walks to its rendezvous tile, while each passenger holds the clone, walks to
    /// the passengers' tile, asks for its container's progress and, with the transport in reach,
    /// boards through LoadIntoContainer. Once nobody is left to come, the transport goes Idle
    /// and drops its goal.
    #[test]
    fn scripted_passengers_board_a_scripted_transport() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        assert!(tables.iter().all(crate::behavior::scriptable), "the actions are ported");
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        carrier.transport_capacity = 4;
        (carrier.load_range, carrier.unload_range) = (1.5, 2.0);
        (carrier.attack, carrier.combat_type, carrier.hit_points) = (0.0, None, 100);
        carrier.acceleration = 4.0;
        carrier.behavior_group = 1;
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].behavior_group = 2;
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
        let riders: [u32; 2] =
            core::array::from_fn(|i| world.spawn(1, 1, 3.5 + i as f32, 4.5, None).unwrap());
        let host = world.index_of(transport).unwrap();
        for (sequence, unit) in (0u32..).zip(riders) {
            let tick = world.tick();
            world.order_select(1, unit, true);
            let action = Action::Load { unit, transport };
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
        }
        world.step();
        let unit = world.units()[host as usize];
        assert!(matches!(unit.goal.target, Target::Load { .. }), "the load goal");
        let mut bytes = vec![0u8; 1 << 20];
        assert!(crate::save::save(&world, &mut bytes).unwrap() > 0, "saved with tag 16");
        for rider in riders {
            let rider = world.unit(rider).unwrap();
            assert!(
                matches!(rider.goal.target, Target::Board { container, .. } if container == transport)
            );
            assert_eq!(rider.ferry, Ferry::Boarding { transport }, "in the set");
        }
        // Out of reach of a transport that moves, a passenger heads for a free spot round its
        // rendezvous tile (006132b4 through slot 62 and `FUN_0062e201`).
        let first = world.index_of(riders[0]).unwrap();
        if let Target::Board { x, y, .. } = world.units()[first as usize].goal.target {
            let point = world.passenger_destination(first, (0.0, 0.0, 0.0)).unwrap();
            let (dx, dy) = (point.0 - (f32::from(x) + 0.5), point.1 - (f32::from(y) + 0.5));
            assert!(dx.abs() <= 3.0 && dy.abs() <= 3.0, "round the rendezvous: {point:?}");
            assert_eq!(point.2, world.ground_under([point.0, point.1, 0.0]), "on the ground");
            // PrepareToMove compares the height too: on the spot, but not above it.
            let tile = world.goal_destination(first).unwrap();
            let mut rider = world.units()[first as usize];
            (rider.x, rider.y, rider.z) = point;
            assert!(world.on_destination_point(&rider, tile), "on its spot");
            rider.z += 0.25;
            assert!(!world.on_destination_point(&rider, tile), "above it");
            // A transport that cannot move, with no tile beside it the rider may stand on: the
            // caller's buffer as it came, since the search's answer is not looked at (006133cb).
            let (speed, passes) = (carrier.maximum_velocity, world.kind(1, 1).passes);
            world.stats_mut(1, transport_class).maximum_velocity = 0.0;
            world.stats_mut(1, 1).passes = [false; crate::map::TILE_CLASS_COUNT];
            let buffer = (7.25, 8.25, 1.5);
            assert_eq!(world.passenger_destination(first, buffer), Some(buffer), "as it came");
            world.stats_mut(1, transport_class).maximum_velocity = speed;
            world.stats_mut(1, 1).passes = passes;
        }
        let mut seen = Vec::new();
        for _ in 0..600 {
            world.step();
            for rider in riders {
                let action = world.unit(rider).unwrap().action;
                if !seen.contains(&action) {
                    seen.push(action);
                }
            }
            let unit = world.units()[host as usize];
            if world.aboard(transport).0 == 2 && unit.action == action::IDLE {
                break;
            }
        }
        assert_eq!(world.aboard(transport).0, 2, "both aboard: {seen:?}");
        assert!(seen.contains(&passenger::GET_CONTAINER_PROGRESS), "progress asked: {seen:?}");
        let unit = world.units()[host as usize];
        assert_eq!(unit.action, action::IDLE, "the transport done");
        assert_eq!(unit.goal.target, Target::None, "the goal dropped");
    }

    /// The Early Helladic Peoples' ferry (`notes/private/campaigns.md`): a transport with room for
    /// 10
    /// takes a hero of population 5 aboard alone, then four passengers of population 1 ordered
    /// aboard together, which the room left (5) fits (`FUN_005e8715` takes each while its
    /// class's `+0x558` is within `+0x2a4`): all five end aboard.
    #[test]
    fn a_hero_aboard_leaves_room_for_four_more() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        carrier.transport_capacity = 10;
        (carrier.load_range, carrier.unload_range) = (1.5, 2.0);
        (carrier.attack, carrier.combat_type, carrier.hit_points) = (0.0, None, 100);
        carrier.acceleration = 4.0;
        carrier.behavior_group = 1;
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].inner_collision_sphere = 0.3;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].behavior_group = 2;
        let hero = crate::classes::Class {
            population: 5,
            inner_collision_sphere: 0.5,
            ..fixture.classes[1]
        };
        fixture.classes.push(carrier);
        fixture.classes.push(hero);
        let transport_class = u16::try_from(fixture.classes.len() - 2).unwrap();
        let hero_class = transport_class + 1;
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
        let prophet = world.spawn(1, hero_class, 7.5, 6.5, None).unwrap();
        let riders: [u32; 4] =
            core::array::from_fn(|i| world.spawn(1, 1, 3.5 + i as f32, 4.5, None).unwrap());
        let host = world.index_of(transport).unwrap();
        let load = |world: &mut crate::world::World<'_>, units: &[u32]| {
            for (sequence, unit) in (0u32..).zip(units.iter().copied()) {
                let tick = world.tick();
                world.order_select(1, unit, true);
                let action = Action::Load { unit, transport };
                world.submit(Command { tick, player: 1, sequence, action }).unwrap();
            }
        };
        load(&mut world, &[prophet]);
        for _ in 0..600 {
            world.step();
            if world.aboard(transport).0 == 1 && world.units()[host as usize].action == action::IDLE
            {
                break;
            }
        }
        assert_eq!(world.aboard(transport), (1, 5), "the hero aboard");
        assert_eq!(world.room(host), 5, "room for five more");
        load(&mut world, &riders);
        for _ in 0..900 {
            world.step();
            if world.aboard(transport).0 == 5 {
                break;
            }
        }
        let states: Vec<_> = riders.iter().map(|r| *world.unit(*r).unwrap()).collect();
        let states: Vec<_> = states.iter().map(|u| (u.action, u.ferry, u.goal.target)).collect();
        assert_eq!(world.aboard(transport), (5, 9), "all four too: {states:?}");
        assert_eq!(world.room(host), 1, "one left");
    }

    /// Two scripted citizens ordered into a scripted Capitol with room for two hold the
    /// garrison goal's clone, walk to it asking for its progress, and enter through
    /// LoadIntoContainer; the building, full, steps on to its upgrade. The order is the
    /// selection's, sent in reverse: nobody has the goal before the last member, and then each
    /// has it without the player's flag (00614120 with 0), at the building's low corner tile
    /// (006141b6). Their selection's order does not matter (00613080 sorts them by id).
    #[test]
    fn scripted_citizens_enter_a_scripted_garrison() {
        let (mut idle, mut building_storage, mut citizen_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(crate::behavior::garrisons::tests::SCRIPT, &mut building_storage),
            table(PASSENGER, &mut citizen_storage),
        ];
        let mut fixture = Fixture::new();
        fixture.classes.resize(42, fixture.classes[4]);
        fixture.classes[41].garrison_capacity = 2;
        fixture.classes[41].garrison_tech = -1;
        fixture.classes[41].behavior_group = 1;
        fixture.classes[41].tile_size = 2;
        fixture.classes[2].can_garrison = true;
        fixture.classes[2].population = 1;
        fixture.classes[2].behavior_group = 2;
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let building = world.spawn(1, 41, 7.0, 7.0, None).unwrap();
        let citizens: [u32; 2] =
            core::array::from_fn(|i| world.spawn(1, 2, 2.5 + i as f32, 3.5, None).unwrap());
        let mut member = |unit, marks| {
            let plain = Action::Garrison { unit, container: building };
            let action = crate::group_move::member_of(plain, marks).unwrap();
            world.apply(Command { tick: 0, player: 1, sequence: 0, action });
            world.unit(citizens[1]).unwrap().garrison_into
        };
        assert_eq!(member(citizens[1], crate::group_move::FIRST), None, "not before the last");
        assert_eq!(member(citizens[0], crate::group_move::LAST), Some(building), "all at once");
        for citizen in citizens {
            let citizen = world.unit(citizen).unwrap();
            let clone = Target::Board {
                container: building,
                x: 6,
                y: 6,
                garrison: true,
                own: OwnSet { count: Some(2), ..OwnSet::LISTED },
            };
            assert_eq!(citizen.goal.target, clone, "the clone");
            assert!(!citizen.goal.player, "with the goal's flag");
            assert_eq!(citizen.garrison_into, Some(building), "in the set");
        }
        let mut seen = Vec::new();
        for _ in 0..600 {
            world.step();
            for citizen in citizens {
                let action = world.unit(citizen).unwrap().action;
                if !seen.contains(&action) {
                    seen.push(action);
                }
            }
            if citizens.iter().all(|c| !world.unit(*c).unwrap().alive) {
                break;
            }
        }
        assert!(citizens.iter().all(|c| !world.unit(*c).unwrap().alive), "in: {seen:?}");
        // LoadIntoContainer's entry takes the citizen in at once, so it is seen dead.
        assert!(seen.contains(&passenger::GET_CONTAINER_PROGRESS), "by the script: {seen:?}");
        let host = world.index_of(building).unwrap();
        assert_eq!(world.units()[host as usize].garrison, 2, "both counted");
    }

    /// Runs `body` with a scripted Capitol (room for two, no next tier) and three scripted
    /// citizens near it.
    /// `delay` is how long the citizens hold an idle, in milliseconds.
    fn with_garrison(delay: u32, body: impl FnOnce(&mut crate::world::World<'_>, u32, [u32; 3])) {
        with_building((delay, 41), |_| {}, body);
    }

    /// As [`with_garrison`], the building of `class`, the fixture's classes and techs `altered`
    /// first.
    pub(crate) fn with_building(
        (delay, class): (u32, u16),
        altered: impl FnOnce(&mut Fixture),
        body: impl FnOnce(&mut crate::world::World<'_>, u32, [u32; 3]),
    ) {
        let (mut idle, mut building_storage, mut citizen_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(crate::behavior::garrisons::tests::SCRIPT, &mut building_storage),
            table(PASSENGER, &mut citizen_storage),
        ];
        let mut fixture = Fixture::new();
        fixture.classes.resize(42, fixture.classes[4]);
        fixture.classes[41].garrison_capacity = 2;
        fixture.classes[41].garrison_tech = -1;
        fixture.classes[41].behavior_group = 1;
        fixture.classes[41].unit_class = 2;
        fixture.classes[2].can_garrison = true;
        fixture.classes[2].population = 1;
        fixture.classes[2].behavior_group = 2;
        for idle in [crate::animation::IDLE, crate::animation::IDLE_ALTERNATE] {
            let playing = &mut fixture.classes[2].animations[usize::from(idle)];
            (playing.looping, playing.loop_delay_milliseconds) = (true, delay);
        }
        altered(&mut fixture);
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let building = world.spawn(1, class, 6.5, 6.5, None).unwrap();
        let citizens: [u32; 3] =
            core::array::from_fn(|i| world.spawn(1, 2, 3.5 + i as f32, 3.5, None).unwrap());
        body(&mut world, building, citizens);
    }

    /// A citizen trained by a garrison building that rallies into itself joins the set of the
    /// building's load goal as it takes the rally (00625301..0062532d, 0061321d), so it goes in;
    /// in no set, its script would find the goal lost and leave it Idle outside, as the port did
    /// in a player's late game, 143 ticks after its load.
    #[test]
    fn a_citizen_trained_for_its_own_building_goes_in() {
        with_garrison(1, |world, building, [citizen, ..]| {
            let host = world.index_of(building).unwrap();
            assert!(world.rally_garrison_goal(host), "it takes citizens");
            let rally = crate::rally::Rally::Garrison {
                container: building,
                at: None,
                lost: 0,
                count: None,
            };
            assert!(world.unit_mut(host).rally.push(rally), "a rally");
            world.take_rallies(host, citizen);
            let trained = *world.unit(citizen).unwrap();
            assert_eq!(trained.garrison_into, Some(building), "in the building's set");
            let into = matches!(trained.goal.target, Target::Board { garrison: true, .. });
            assert!(into, "at its clone: {:?}", trained.goal);
            let entered = (0..400).any(|_| {
                world.step();
                world.unit(citizen).is_none_or(|unit| !unit.alive)
            });
            assert!(entered, "it goes in");
            assert_eq!(world.unit(building).unwrap().garrison, 1, "and is counted");
        });
    }

    /// `ChooseRally` (0046e0b9) for a held building that has died: the new citizen sets out for
    /// it and finds its container dead, and the body takes WaitForGarrisonCost and lies in it
    /// for good, sinking on far below where Dying would have ended. A second citizen finds the
    /// goal there. Expected from the code and NeoEE's game 1116 at tick 10303.
    #[test]
    fn a_citizen_rallied_to_a_fallen_garrison_holds_its_body() {
        with_garrison(1000, |world, building, citizens| {
            use crate::behavior::garrisons::container::WAIT_FOR_GARRISON_COST;
            let host = world.index_of(building).unwrap();
            world.unit_mut(host).garrison = 1;
            world.unit_mut(host).hit_points = 0;
            world.kill(host);
            assert_eq!(world.unit_at(host).action, crate::death::DYING, "a body");
            (0..3).for_each(|_| world.step());
            for citizen in &citizens[..2] {
                world.rally_to_fallen(*citizen, building);
                let body = *world.unit_at(host);
                assert_eq!(body.action, WAIT_FOR_GARRISON_COST, "taken out of Dying");
                let goal =
                    Target::Garrison { count: 2, upgrade: None, accepting: true, other: None };
                assert_eq!((body.goal.target, body.garrison), (goal, 0), "its count cleared");
                let sent = world.unit(*citizen).unwrap();
                assert!(matches!(sent.goal.target, Target::Board { garrison: true, .. }));
                assert_eq!(sent.action, action::PREPARE_TO_MOVE, "8000");
            }
            (0..1200).for_each(|_| world.step());
            let body = *world.unit_at(host);
            assert_eq!((body.id, body.action), (building, WAIT_FOR_GARRISON_COST), "it lies on");
            assert!(body.corpse > 0 && !body.deleted, "never deleted");
            assert!(body.z < -4.0, "sinking on: {}", body.z);
            for citizen in &citizens[..2] {
                let after = world.unit(*citizen).unwrap();
                assert!(after.alive && !after.held, "nobody enters");
                assert_eq!(after.action, action::IDLE, "it gave up");
            }
        });
    }

    /// The hall whose next tier, class 41, its player may not have.
    const HALL: u16 = crate::garrison::TOWN_CENTER;

    /// The fixture with [`HALL`] a garrison building whose tech leads to class 41, unarmed, which
    /// no tech of the tree makes.
    fn no_next_tier(fixture: &mut Fixture) {
        // Unarmed, as every hall is, so its update is its production's alone.
        fixture.classes[41].attack = 0.0;
        fixture.classes[usize::from(HALL)] = fixture.classes[41];
        fixture.classes[usize::from(HALL)].garrison_tech = 9300;
        // No tech of the tree makes the Capitol: no node, so none is to be had (0061427d).
        fixture.classes[41].tech_id = -1;
        fixture.effects.push(crate::effects::Effect {
            kind: 22,
            object: i32::from(HALL),
            target_object: 41,
            ..Default::default()
        });
        let first = u16::try_from(fixture.event_effects.len()).unwrap();
        let effect = u16::try_from(fixture.effects.len() - 1).unwrap();
        fixture.events.push(crate::effects::Event { first, count: 1 });
        fixture.event_effects.push(effect);
        let research_event = i32::try_from(fixture.events.len() - 1).unwrap();
        fixture.techs.push(crate::techs::Tech { id: 9300, research_event, ..Default::default() });
        fixture.techs.sort_by_key(|t| t.id);
    }

    /// The same for a Town Center whose next tier, the Capitol, its player may not have: its
    /// goal asks for nobody, so at its next turn the original raises it as a Capitol
    /// (`UpgradeContainer_006147b0`, `ReplaceUnitWithClass_0062f192`), a new building with 1 hit
    /// point, as deep and as tilted as the ruin, which stays beside it. Both are Idle a tick later
    /// and neither moves nor draws again. A frozen ruin is raised by nothing. Two runs end
    /// alike. Expected from the code; no recorded game has it.
    #[test]
    fn a_fallen_garrison_with_no_next_tier_to_be_had_is_raised_as_it() {
        use crate::behavior::garrisons::container::{GARRISON_UPGRADE, WAIT_FOR_GARRISON_COST};
        let mut runs = Vec::new();
        for _ in 0..2 {
            with_building((1000, HALL), no_next_tier, |world, hall, citizens| {
                let host = world.index_of(hall).unwrap();
                world.unit_mut(host).hit_points = 0;
                world.kill(host);
                (0..3).for_each(|_| world.step());
                world.rally_to_fallen(citizens[0], hall);
                let ruin = *world.unit_at(host);
                let goal =
                    Target::Garrison { count: 0, upgrade: Some(41), accepting: false, other: None };
                assert_eq!((ruin.action, ruin.goal.target), (WAIT_FOR_GARRISON_COST, goal));
                let raised = |world: &crate::world::World<'_>| {
                    world.units().iter().find(|u| u.class == 41 && u.alive).copied()
                };
                world.unit_mut(host).frozen = true;
                world.step();
                assert_eq!(raised(world), None, "a frozen ruin has no transition");
                world.unit_mut(host).frozen = false;
                let lay = *world.unit_at(host);
                world.step();
                let new = raised(world).expect("raised");
                assert_eq!((new.owner, new.hit_points), (1, 1), "a share of nothing, held to 1");
                assert_eq!((new.z, new.attitude.pitch), (lay.z, lay.attitude.pitch), "as it lay");
                assert!(new.z < 0.0 && new.attitude.pitch > 0.0, "sunk and tilted");
                assert_eq!(new.action, GARRISON_UPGRADE, "its first turn is the next tick's");
                let after = *world.unit_at(host);
                assert_eq!(after.action, GARRISON_UPGRADE, "the ruin's own transition");
                assert!(after.z < lay.z, "its physics action still 2, it sank once more");
                assert_eq!(world.collapse_pitch(&new), new.attitude.pitch, "drawn as it stands");
                world.step();
                let (now, ruin) = (*world.unit(new.id).unwrap(), *world.unit_at(host));
                assert_eq!((now.action, ruin.action), (action::IDLE, action::IDLE), "both Idle");
                assert!(!now.goal.is_some() && !ruin.goal.is_some(), "the goal taken off");
                // The citizens' idle animations draw, so they go first.
                for citizen in citizens {
                    let index = world.index_of(citizen).unwrap();
                    world.unit_mut(index).hit_points = 0;
                    world.kill_as(index, crate::units::Killed::Gone);
                }
                // A tick draws twice for itself (00546c63 and the wind), and nothing else does.
                let mut alone = world.random;
                (0..200).for_each(|_| world.step());
                (0..400).for_each(|_| _ = alone.next_in_series());
                let (later, still) = (*world.unit(new.id).unwrap(), *world.unit_at(host));
                assert_eq!((later.z, later.x, later.y), (new.z, new.x, new.y), "it stays so");
                assert_eq!((still.id, still.z), (hall, ruin.z), "the ruin lies there for good");
                assert!(still.corpse > 0 && !still.deleted, "never deleted");
                assert_eq!(world.random, alone, "neither draws again");
                runs.push(world.checksum());
            });
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// The raised building frozen by a trigger before its first turn stands where it was raised
    /// and draws nothing, though the original copies the ruin's sinking to it (`+0x264` 2,
    /// 005e979b): the freeze enters Idle, whose entry ends it (005af0bb, 0061ad41). Thawed, it
    /// stands so still. Expected from the code; no recorded game has it.
    #[test]
    fn a_raised_garrison_frozen_at_once_sinks_no_further() {
        with_building((1000, HALL), no_next_tier, |world, hall, citizens| {
            let host = world.index_of(hall).unwrap();
            world.unit_mut(host).hit_points = 0;
            world.kill(host);
            (0..3).for_each(|_| world.step());
            world.rally_to_fallen(citizens[0], hall);
            world.step();
            let new = *world.units().iter().find(|u| u.class == 41 && u.alive).expect("raised");
            assert!(new.z < 0.0 && new.attitude.pitch > 0.0, "sunk and tilted");
            assert_eq!(new.physics, crate::behavior::Physics::Crash, "the ruin's");
            let index = world.index_of(new.id).unwrap();
            world.freeze(index, true);
            let frozen = *world.unit_at(index);
            assert_eq!(frozen.action, action::IDLE, "the freeze entered it");
            assert_eq!(frozen.physics, crate::behavior::Physics::Stand, "and stood it");
            // The citizens' idle animations draw, so they go first; the ruin's last sinking is
            // this tick's at the latest.
            for citizen in citizens {
                let index = world.index_of(citizen).unwrap();
                world.unit_mut(index).hit_points = 0;
                world.kill_as(index, crate::units::Killed::Gone);
            }
            world.step();
            for freeze in [true, false] {
                let index = world.index_of(new.id).unwrap();
                world.freeze(index, freeze);
                let mut alone = world.random;
                (0..50).for_each(|_| world.step());
                // A tick draws twice for itself (00546c63 and the wind).
                (0..100).for_each(|_| _ = alone.next_in_series());
                let now = *world.unit(new.id).unwrap();
                assert_eq!((now.z, now.attitude.pitch), (new.z, new.attitude.pitch), "no deeper");
                assert_eq!(world.random, alone, "no draw of its own, frozen {freeze}");
            }
        });
    }

    /// The raised building whose garrison a trigger fills before its first turn (attribute 9,
    /// 005b8823) waits in WaitForGarrisonCost with the ruin's goal at its head, which names the
    /// ruin still (006142e8, 006146f2) and counts 0, as the ruin does: its cost is met, and the
    /// ruin is raised again, a second building beside the first. The first sinks that turn once
    /// more, then goes through its own goal to Idle; both stand still and draw nothing from then
    /// on, after a save and a load too. Expected from the code; no recorded game has it.
    #[test]
    fn a_raised_garrison_filled_at_once_raises_the_ruin_again() {
        use crate::behavior::garrisons::container::{GARRISON_UPGRADE, WAIT_FOR_GARRISON_COST};
        with_building((1000, HALL), no_next_tier, |world, hall, citizens| {
            let host = world.index_of(hall).unwrap();
            world.unit_mut(host).hit_points = 0;
            world.kill(host);
            (0..3).for_each(|_| world.step());
            world.rally_to_fallen(citizens[0], hall);
            world.step();
            let new = raised(world)[0];
            let named = |unit: &Unit| match unit.goal.target {
                Target::Garrison { other, .. } => other,
                other => panic!("no load-garrison goal: {other:?}"),
            };
            assert_eq!(named(&new), Some(hall), "the ruin's goal, on the ruin");
            assert_eq!(named(world.unit_at(host)), Some(new.id), "whose own follows the pair");
            let index = world.index_of(new.id).unwrap();
            world.change_attribute(index, 9, (2, 100), true);
            let filled = *world.unit_at(index);
            assert_eq!((filled.garrison, filled.action), (2, WAIT_FOR_GARRISON_COST), "full");
            world.step();
            let both = raised(world);
            assert_eq!(both.len(), 2, "a second beside the first");
            assert_eq!((both[0].id, both[0].action), (new.id, GARRISON_UPGRADE), "the first");
            assert!(both[0].z < new.z, "sunk once more");
            assert_eq!((both[1].garrison, both[1].hit_points), (0, 1), "made of the ruin");
            assert_eq!(both[1].tile(), both[0].tile(), "on the same tile");
            let ruin = *world.unit_at(host);
            assert!(!ruin.alive && !ruin.deleted, "which lies there still");
            for citizen in citizens {
                let index = world.index_of(citizen).unwrap();
                world.unit_mut(index).hit_points = 0;
                world.kill_as(index, crate::units::Killed::Gone);
            }
            saved_and_loaded(world);
            (0..12).for_each(|_| world.step());
            let settled = raised(world);
            assert!(settled.iter().all(|u| u.action == action::IDLE && !u.goal.is_some()));
            assert_eq!(settled[0].z, both[0].z, "it sank that turn alone");
            let mut alone = world.random;
            (0..50).for_each(|_| world.step());
            // A tick draws twice for itself (00546c63 and the wind).
            (0..100).for_each(|_| _ = alone.next_in_series());
            let still = raised(world);
            assert_eq!(world.random, alone, "no draw of their own");
            assert_eq!(still.len(), 2, "both stand");
            assert!(still.iter().zip(&settled).all(|(a, b)| a.z == b.z), "still");
        });
    }

    /// The living buildings of class 41, in the table's order.
    fn raised(world: &crate::world::World<'_>) -> Vec<Unit> {
        world.units().iter().filter(|u| u.class == 41 && u.alive).copied().collect()
    }

    /// Saves the world and loads it again over itself; the checksum is the same.
    fn saved_and_loaded(world: &mut crate::world::World<'_>) {
        let before = world.checksum();
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(world, &mut bytes).unwrap() as usize;
        crate::save::load(world, &bytes[..length]).unwrap();
        assert_eq!(world.checksum(), before, "as it was");
    }

    /// [`no_next_tier`] with the next tier's tech to be had.
    fn a_next_tier(fixture: &mut Fixture) {
        no_next_tier(fixture);
        fixture.techs.push(crate::techs::Tech { id: 9301, ..Default::default() });
        fixture.techs.sort_by_key(|t| t.id);
        fixture.classes[41].tech_id = 9301;
    }

    /// A trigger's attribute 9 on a body (005b1c37 lets a dynamic object's bodies through, and
    /// 005b8823 asks for no hit points): the count is set, the goal taken and WaitForGarrisonCost
    /// entered, and at its next turn the body is raised as the next tier with that count, after a
    /// save and a load too. One whose next tier is not to be had counts 0 for its 2 and waits.
    /// A body told so once its sinking had ended lies still. Expected from the code.
    #[test]
    fn a_body_that_a_trigger_fills_is_raised() {
        use crate::behavior::garrisons::container::WAIT_FOR_GARRISON_COST;
        for (tier, rises) in [(a_next_tier as fn(&mut Fixture), true), (no_next_tier, false)] {
            with_building((1000, HALL), tier, |world, hall, _| {
                let host = world.index_of(hall).unwrap();
                world.unit_mut(host).hit_points = 0;
                world.kill(host);
                (0..3).for_each(|_| world.step());
                world.change_attribute(host, 9, (2, 100), true);
                let body = *world.unit_at(host);
                assert_eq!((body.garrison, body.action), (2, WAIT_FOR_GARRISON_COST), "filled");
                assert!(!body.alive && body.goal.is_some(), "a body with its goal");
                saved_and_loaded(world);
                world.step();
                let after = *world.unit_at(host);
                assert!(after.z < body.z, "it goes on sinking");
                let made = raised(world);
                assert_eq!(made.len(), usize::from(rises), "raised if its tier is to be had");
                if let [new] = made[..] {
                    assert_eq!((new.garrison, new.hit_points), (2, 1), "with the count set");
                    (0..3).for_each(|_| world.step());
                    let (new, ruin) = (raised(world)[0], *world.unit_at(host));
                    assert_eq!((new.action, ruin.action), (action::IDLE, action::IDLE), "done");
                    // Filled again, the ruin lies still in its wait, and is raised once more.
                    world.change_attribute(host, 9, (2, 50), true);
                    world.change_attribute(host, 9, (2, 100), true);
                    assert_eq!(world.unit_at(host).action, WAIT_FOR_GARRISON_COST);
                    world.step();
                    assert_eq!(world.unit_at(host).z, ruin.z, "no deeper");
                    assert_eq!(raised(world).len(), 2, "and beside the first");
                } else {
                    (0..20).for_each(|_| world.step());
                    assert_eq!(world.unit_at(host).action, WAIT_FOR_GARRISON_COST, "for good");
                }
            });
        }
    }

    /// A standing building that a trigger fills twice in one pass holds two goals: the first makes
    /// it its next tier, and the second, the clone, goes on naming the one it was (006142e8,
    /// 0061475c), dead and empty, so it is never full and waits. A citizen sent there takes a
    /// clone that names the dead one too: it finds its container dead and goes Idle outside.
    #[test]
    fn a_garrison_filled_twice_waits_for_the_one_it_was() {
        use crate::behavior::garrisons::container::PICKED_UP_LOADABLE_UNITS;
        with_building((1000, HALL), a_next_tier, |world, hall, [citizen, ..]| {
            let host = world.index_of(hall).unwrap();
            world.change_attribute(host, 9, (2, 100), true);
            world.change_attribute(host, 9, (2, 100), true);
            (0..5).for_each(|_| world.step());
            let next = raised(world)[0];
            let goal = Target::Garrison {
                count: 2,
                upgrade: Some(41),
                accepting: true,
                other: Some(hall),
            };
            assert_eq!(next.goal.target, goal, "the second goal, on the old one");
            assert_eq!(next.action, PICKED_UP_LOADABLE_UNITS, "never full");
            saved_and_loaded(world);
            world.order_garrison(1, citizen, next.id);
            let sent = *world.unit(citizen).unwrap();
            let Target::Board { container, own, .. } = sent.goal.target else {
                panic!("a clone: {:?}", sent.goal)
            };
            assert_eq!((container, own.count), (hall, Some(2)), "the goal's own");
            assert!(crate::world::World::member(&sent, next.id, true), "waited for");
            // Its way leads to a tile round the one that is gone, not to that one's corner
            // (006132b4, 0062c697), as it would round the building in its place.
            let index = world.index_of(citizen).unwrap();
            let by_gone = world.passenger_destination(index, (0.0, 0.0, 0.0)).expect("a point");
            let mut goal = sent.goal;
            goal.target = Target::Board { container: next.id, x: 6, y: 6, garrison: true, own };
            world.unit_mut(index).goal = goal;
            let by_next = world.passenger_destination(index, (0.0, 0.0, 0.0));
            assert_eq!(by_next, Some(by_gone), "the same place");
            world.unit_mut(index).goal = sent.goal;
            (0..200).for_each(|_| world.step());
            let after = *world.unit(citizen).unwrap();
            assert_eq!((after.alive, after.action), (true, action::IDLE), "outside, Idle");
            let still = *world.unit(next.id).unwrap();
            assert_eq!((still.garrison, still.action), (2, PICKED_UP_LOADABLE_UNITS));
        });
    }

    /// A citizen's clone keeps the count its goal had when the order was made (`+0x6c`): it is
    /// turned away from a building that holds just so many (`TryLoadUnit` 00614484), though that
    /// building, with no goal left, takes citizens again since its next tier is to be had. Behind
    /// a swap the count is the new building's room when that takes citizens, and is kept when it
    /// does not (00614203).
    #[test]
    fn a_clone_is_refused_at_the_count_it_was_made_with() {
        for (count, enters) in [(1, false), (2, true)] {
            with_building((1000, HALL), a_next_tier, |world, hall, [citizen, ..]| {
                let [host, index] = [hall, citizen].map(|id| world.index_of(id).unwrap());
                world.order_garrison(1, citizen, hall);
                let mut goal = world.unit_at(index).goal;
                let Target::Board { own, .. } = &mut goal.target else { panic!("a clone") };
                assert_eq!(own.count, Some(2), "the room, as ordered");
                own.count = Some(count);
                world.unit_mut(index).goal = goal;
                world.unit_mut(host).goal = Goal::default();
                world.unit_mut(host).garrison = 1;
                world.enter_garrison(index, host);
                let garrison = world.unit_at(host).garrison;
                assert_eq!(garrison, 1 + u32::from(enters), "count {count}");
                assert_eq!(world.unit_at(index).alive, !enters, "count {count}");
            });
        }
        for (tier, kept) in [(a_next_tier as fn(&mut Fixture), 2), (no_next_tier, 7)] {
            with_building((1000, HALL), tier, |world, hall, [citizen, ..]| {
                let other = world.spawn(1, HALL, 9.5, 6.5, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                let own = OwnSet { count: Some(7), ..OwnSet::LISTED };
                let target = Target::Board { container: other, x: 6, y: 6, garrison: true, own };
                world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
                world.queue_swap_from((1, HALL), other, hall);
                world.apply_unit_swaps();
                let Target::Board { container, own, .. } = world.unit_at(index).goal.target else {
                    panic!("a clone")
                };
                assert_eq!((container, own.count), (hall, Some(kept)), "after the swap");
            });
        }
    }

    /// A building whose goal names the one it was made in place of, replaced ticks ago, and whose
    /// cost is met (nobody asked for, nobody inside) makes a second building of that one
    /// (006147b0): on its tile, with 1 hit point, no goal and the action its kill left it, Dead,
    /// in which it stands. The goal then follows to it (006146f2). It is saved. Expected from the
    /// code; no recorded game has it.
    #[test]
    fn an_upgrade_of_a_building_gone_makes_a_second() {
        use crate::behavior::garrisons::container::{GARRISON_UPGRADE, WAIT_FOR_GARRISON_COST};
        with_building((1000, HALL), a_next_tier, |world, hall, _| {
            let host = world.index_of(hall).unwrap();
            world.change_attribute(host, 9, (2, 100), true);
            world.change_attribute(host, 9, (2, 100), true);
            (0..5).for_each(|_| world.step());
            let next = raised(world)[0];
            assert!(world.unit(hall).is_none(), "the first is gone");
            assert!(world.body_named(hall).is_some_and(|body| !body.alive), "its body is named");
            let index = world.index_of(next.id).unwrap();
            let unit = world.unit_mut(index);
            let Target::Garrison { count, other, .. } = &mut unit.goal.target else {
                panic!("the second goal")
            };
            assert_eq!(*other, Some(hall), "on the old one");
            *count = 0;
            unit.action = WAIT_FOR_GARRISON_COST;
            saved_and_loaded(world);
            world.step();
            let both = raised(world);
            assert_eq!(both.len(), 2, "a second beside the first");
            let made = both.iter().find(|u| u.id != next.id).unwrap();
            assert_eq!((made.owner, made.hit_points, made.garrison), (1, 1, 0), "of nothing");
            assert_eq!((made.action, made.goal.is_some()), (crate::death::DEAD, false));
            assert_eq!((made.x, made.y, made.z, made.yaw), (next.x, next.y, next.z, next.yaw));
            let first = world.unit(next.id).unwrap();
            assert_eq!(first.action, GARRISON_UPGRADE, "it goes Idle at its next turn");
            let follows = matches!(first.goal.target,
                Target::Garrison { other: Some(id), .. } if id == made.id);
            assert!(follows, "its goal names the second: {:?}", first.goal);
            assert!(world.body_named(hall).is_none(), "nobody names the old one now");
            saved_and_loaded(world);
            (0..50).for_each(|_| world.step());
            let still = *world.unit(made.id).unwrap();
            assert_eq!((still.alive, still.hit_points), (true, 1), "it stands");
            assert_eq!((still.action, still.z), (crate::death::DEAD, made.z), "as it was made");
            assert_eq!(world.unit(next.id).unwrap().action, action::IDLE, "the first is done");
            saved_and_loaded(world);
        });
    }

    /// A ruin that a trigger fills twice holds two load goals, and a load from the original's
    /// record gives it both back, the waiting one too (005b8823, `LoadGoalQueues_005f5bad`).
    #[test]
    fn a_loaded_ruin_keeps_the_goals_behind_its_first() {
        use scenario::persist::{Field as _, List, measure};
        use scenario::players_fields::{self as fields, ComplexUnit, GoalFields};
        with_building((1000, HALL), a_next_tier, |world, hall, _| {
            let host = world.index_of(hall).unwrap();
            world.unit_mut(host).hit_points = 0;
            world.kill(host);
            (0..3).for_each(|_| world.step());
            world.change_attribute(host, 9, (2, 100), true);
            world.change_attribute(host, 9, (2, 100), true);
            let body = *world.unit_at(host);
            let behind = world.goals_queued(&body).to_vec();
            assert_eq!(behind.len(), 1, "one waits");
            let mut record = ComplexUnit::blank();
            world.save_pose_for_test(&body, &mut record);
            let made = [body.goal, behind[0]].map(|goal| {
                let fields = world.container_fields(&body, goal.target).unwrap();
                let base = fields::GoalBase {
                    flag_1c: u8::from(goal.player),
                    ..fields::GoalBase::blank()
                };
                assert!(matches!(fields, GoalFields::LoadGarrison { .. }), "a garrison's");
                fields::Goal { kind: fields.kind(), base, fields }
            });
            let mut storage = [0u8; 1024];
            let length = made.iter().map(|g| measure(g).unwrap() as usize).sum::<usize>();
            let mut queue = fields::GoalQueue::blank();
            queue.goals = List::encode(&made, &mut storage[..length]).unwrap();
            let mut storage = [0u8; 2048];
            let length = measure(&queue).unwrap() as usize;
            record.goal_queues = List::encode(&[queue], &mut storage[..length]).unwrap();
            world.dead_goals_go(host);
            world.unit_mut(host).goal = Goal::default();
            world.unit_mut(host).action = crate::death::DYING;
            world.restore_body(host, &record);
            let loaded = *world.unit_at(host);
            assert_eq!((loaded.goal, loaded.action), (body.goal, body.action), "the first");
            assert_eq!(world.goals_queued(&loaded), &behind[..], "and the one behind it");
        });
    }

    /// A rally's goal keeps the count it was made with (`+0x6c`), and a citizen trained takes it
    /// along (006142e8): it is refused by a building that holds just so many, though its next
    /// tier is to be had by now, and let in at another count; a rally of a save that kept none
    /// asks the room, as before. The count is saved and hashed, and is made again only for a new
    /// building that takes citizens (00614203). Expected from the code; no recorded game has it.
    #[test]
    fn a_trained_citizen_is_refused_at_its_rallys_count() {
        use crate::rally::{Rallies, Rally};
        for (count, enters) in [(Some(1), false), (Some(2), true), (None, true)] {
            with_building((1000, HALL), a_next_tier, |world, hall, [citizen, ..]| {
                let [host, index] = [hall, citizen].map(|id| world.index_of(id).unwrap());
                let rally = Rally::Garrison { container: hall, at: None, lost: 0, count };
                world.unit_mut(host).rally = Rallies::from_goals(&[rally]).unwrap();
                world.unit_mut(host).garrison = 1;
                saved_and_loaded(world);
                assert_eq!(world.unit_at(host).rally.goals(), [rally], "saved");
                let hashed = world.checksum();
                let other = Rally::Garrison { container: hall, at: None, lost: 0, count: Some(9) };
                world.unit_mut(host).rally = Rallies::from_goals(&[other]).unwrap();
                assert_ne!(world.checksum(), hashed, "and hashed");
                world.unit_mut(host).rally = Rallies::from_goals(&[rally]).unwrap();
                world.take_rallies(host, citizen);
                let Target::Board { own, .. } = world.unit_at(index).goal.target else {
                    panic!("a clone")
                };
                assert_eq!(own.count, count.or(Some(2)), "the rally's");
                world.enter_garrison(index, host);
                let garrison = world.unit_at(host).garrison;
                assert_eq!(garrison, 1 + u32::from(enters), "count {count:?}");
                assert_eq!(world.unit_at(index).alive, !enters, "count {count:?}");
            });
        }
        for (tier, kept) in [(a_next_tier as fn(&mut Fixture), 2), (no_next_tier, 7)] {
            with_building((1000, HALL), tier, |world, hall, _| {
                let other = world.spawn(1, HALL, 9.5, 6.5, None).unwrap();
                let trainer = world.spawn(1, 41, 9.5, 9.5, None).unwrap();
                let index = world.index_of(trainer).unwrap();
                let walk = Rally::at((4.5f32.to_bits(), 4.5f32.to_bits())).unwrap();
                for (count, kept) in [(Some(7), Some(kept)), (None, None)] {
                    let into =
                        |container, count| Rally::Garrison { container, at: None, lost: 0, count };
                    let goals = [walk, into(other, count)];
                    world.unit_mut(index).rally = Rallies::from_goals(&goals).unwrap();
                    world.queue_swap_from((1, HALL), other, hall);
                    world.apply_unit_swaps();
                    let after = world.unit_at(index).rally;
                    assert_eq!(after.goals(), [walk, into(hall, kept)], "after the swap");
                }
            });
        }
    }

    /// A standing garrison building that a trigger fills becomes its next tier at its next turn,
    /// by the load-garrison goal it takes (005b8823, 006147b0), and one of the last tier only
    /// goes through the same actions to Idle again.
    #[test]
    fn a_garrison_filled_by_a_trigger_upgrades_at_its_turn() {
        use crate::behavior::garrisons::container::WAIT_FOR_GARRISON_COST;
        with_building((1000, HALL), a_next_tier, |world, hall, _| {
            let host = world.index_of(hall).unwrap();
            world.change_attribute(host, 9, (2, 100), true);
            let filled = *world.unit_at(host);
            assert_eq!((filled.class, filled.action), (HALL, WAIT_FOR_GARRISON_COST), "waiting");
            world.step();
            let find = |world: &crate::world::World<'_>| {
                *world.units().iter().find(|u| u.class == 41 && u.alive).expect("the next tier")
            };
            assert_eq!(find(world).garrison, 2, "its count kept");
            (0..3).for_each(|_| world.step());
            let next = find(world);
            assert_eq!((next.action, next.goal.is_some()), (action::IDLE, false), "done");
            let index = world.index_of(next.id).unwrap();
            world.change_attribute(index, 9, (2, 100), true);
            assert_eq!(world.unit_at(index).action, WAIT_FOR_GARRISON_COST, "the last tier too");
            (0..4).for_each(|_| world.step());
            let last = find(world);
            assert_eq!((last.id, last.action), (next.id, action::IDLE), "and stays itself");
            assert!(!last.goal.is_some(), "the goal taken off");
        });
    }

    /// A citizen bound for a garrison and then ordered elsewhere stays in the building's set
    /// (a push calls no slot 19) but enters nothing, even standing at its wall; its goals
    /// cleared, it is out of the set (00613992).
    #[test]
    fn a_citizen_ordered_away_enters_no_garrison() {
        with_garrison(1000, |world, building, [citizen, ..]| {
            world.order_garrison(1, citizen, building);
            assert_eq!(world.unit(citizen).unwrap().garrison_into, Some(building), "bound");
            let index = world.index_of(citizen).unwrap();
            let target = Target::Ground { x: 5, y: 4, point: crate::behavior::Point::Centre };
            world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
            world.unit_mut(index).action = action::IDLE;
            (world.unit_mut(index).x, world.unit_mut(index).y) = (5.5, 4.5);
            world.garrison_turn(index);
            let after = *world.unit(citizen).unwrap();
            assert!(after.alive && !after.held, "still outside");
            assert_eq!(after.garrison_into, Some(building), "and still in the set");
            world.order_garrison(1, citizen, building);
            world.clear_goals(index);
            assert_eq!(world.unit(citizen).unwrap().garrison_into, None, "cleared, it is out");
        });
    }

    /// A citizen bound for a garrison and then ordered to walk onto that very building stays in
    /// its set, and is saved with the walk it is at, not with a load: NeoEE's save of the game
    /// gates 972 at tick 7,000 holds a location goal at (86, 36) for two citizens in the set of
    /// the Granary there, and one loaded with a load would go in.
    #[test]
    fn a_walk_onto_the_garrison_is_saved_as_a_walk() {
        with_garrison(1000, |world, building, [citizen, ..]| {
            world.order_garrison(1, citizen, building);
            let index = world.index_of(citizen).unwrap();
            let bound = *world.unit_at(index);
            let load = crate::save_record::boarding(world, &bound, bound.goal);
            assert!(matches!(load.target, Target::Board { garrison: true, .. }), "the load");
            let walk = Goal { target: Target::location(6, 6), player: true, attempts: 0 };
            world.push_goal(index, walk, false);
            let walker = *world.unit_at(index);
            assert_eq!(walker.garrison_into, Some(building), "still in the set");
            let saved = crate::save_record::boarding(world, &walker, walk);
            assert_eq!(saved.target, walk.target, "the walk itself");
        });
    }

    /// The Garrison command's goal is no player's order (004b912f pushes 0), and neither is the
    /// clone its citizen walks on, so it may run from an attacker (ShouldIRun, 0061c138); one
    /// sent to a garrison whose goal a rally click made (004be33b pushes 1) takes a player's.
    #[test]
    fn a_garrison_order_is_not_the_player_s() {
        for rallied in [false, true] {
            with_garrison(1000, |world, building, [citizen, ..]| {
                let host = world.index_of(building).unwrap();
                if rallied {
                    assert!(world.rally_garrison_goal(host), "it takes citizens");
                }
                world.order_garrison(1, citizen, building);
                let goal = world.unit(citizen).unwrap().goal;
                assert!(matches!(goal.target, Target::Board { garrison: true, .. }));
                assert_eq!(goal.player, rallied, "as the goal it copies");
            });
        }
    }

    /// A citizen that enters a garrison in its turn is dead, but its update goes on to step its
    /// animation (0062462b from 006054d6), once: the held idle it was left with ends its delay
    /// of 1 ms with this tick of 50 and the next begins, no further along than its start. A
    /// second step (mixed game 1120, tick 3044) would be 50 ms into it. One that entered in
    /// another's turn, before its own, steps as often.
    #[test]
    fn a_garrisoned_citizens_turn_steps_its_animation_once() {
        for own_turn in [true, false] {
            with_garrison(1, |world, building, [citizen, ..]| {
                // A tick makes them active.
                world.step();
                world.order_garrison(1, citizen, building);
                let (index, host) =
                    (world.index_of(citizen).unwrap(), world.index_of(building).unwrap());
                assert_eq!(world.step_milliseconds(), 50, "a tick at the defaults");
                if own_turn {
                    let entered = (0..400).any(|_| {
                        world.step();
                        !world.unit_at(index).alive
                    });
                    assert!(entered, "it walks there and goes in");
                } else {
                    world.unit_mut(index).action = passenger::LOAD_INTO_CONTAINER;
                    world.enter_garrison(index, host);
                    assert!(world.unit_at(index).animation_held, "the idle its entry began");
                    world.unit_turn(index, 1);
                }
                let gone = *world.unit_at(index);
                assert!(!gone.alive && gone.held && gone.corpse == 0, "inside for good");
                assert_eq!(
                    (gone.animation_held, gone.frame_milliseconds),
                    (false, 0),
                    "stepped once, own turn {own_turn}"
                );
            });
        }
    }

    /// A citizen a full garrison refuses goes Idle (`TryLoadUnit` 00614484): it does not stay
    /// in LoadIntoContainer, which nothing but death ends.
    #[test]
    fn a_refused_citizen_goes_idle() {
        with_garrison(1000, |world, building, [citizen, ..]| {
            world.order_garrison(1, citizen, building);
            let (index, host) =
                (world.index_of(citizen).unwrap(), world.index_of(building).unwrap());
            world.unit_mut(host).garrison = 2;
            world.unit_mut(index).action = passenger::LOAD_INTO_CONTAINER;
            world.enter_garrison(index, host);
            let after = *world.unit(citizen).unwrap();
            assert!(after.alive && !after.held, "refused");
            assert_eq!(after.action, action::IDLE, "and free for another order");
            assert!(!after.goal.is_some(), "the clone is gone");
            assert_eq!(after.garrison_into, None, "out of the set");
        });
    }

    /// A transport with room for one, ordered to take three scripted units aboard
    /// (`ContainerIsFull` 12003 → `BumpExtraLoadableUnits`): exactly one boards, the transport
    /// ends Idle with its goal dropped, and no passenger is left holding the clone of a goal
    /// that is gone (each goes back to a ferry state that is not boarding).
    #[test]
    fn a_full_transport_takes_only_what_fits_and_bumps_the_rest() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        carrier.transport_capacity = 1;
        (carrier.load_range, carrier.unload_range) = (1.5, 2.0);
        (carrier.attack, carrier.combat_type, carrier.hit_points) = (0.0, None, 100);
        carrier.acceleration = 4.0;
        carrier.behavior_group = 1;
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].behavior_group = 2;
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
        let riders: [u32; 3] =
            core::array::from_fn(|i| world.spawn(1, 1, 3.5 + i as f32, 4.5, None).unwrap());
        for (sequence, unit) in (0u32..).zip(riders) {
            let tick = world.tick();
            world.order_select(1, unit, true);
            let action = Action::Load { unit, transport };
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
        }
        let host = world.index_of(transport).unwrap();
        for _ in 0..900 {
            world.step();
            let unit = world.units()[host as usize];
            if world.aboard(transport).0 == 1
                && unit.action == action::IDLE
                && unit.goal.target == Target::None
            {
                break;
            }
        }
        assert_eq!(world.aboard(transport).0, 1, "one fits");
        let unit = world.units()[host as usize];
        assert_eq!((unit.action, unit.goal.target), (action::IDLE, Target::None), "done");
        let waiting = riders
            .iter()
            .filter(|r| matches!(world.unit(**r).unwrap().ferry, Ferry::Boarding { .. }))
            .count();
        assert_eq!(waiting, 0, "nobody left boarding a transport that is full");
    }

    /// A passenger sent into a second transport before it boards the first stays in the first
    /// one's set (`PushUnitGoal_005f05bd` pops its clone without slot 19): it boards the second
    /// while the first still holds its load goal and waits, until that goal goes. One ordered to
    /// move has its goals emptied, whose slot 19 takes it out, and the transport is done.
    #[test]
    fn a_passenger_sent_elsewhere_is_still_awaited() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        carrier.transport_capacity = 4;
        (carrier.load_range, carrier.unload_range) = (1.5, 2.0);
        (carrier.attack, carrier.combat_type, carrier.hit_points) = (0.0, None, 100);
        carrier.acceleration = 4.0;
        carrier.behavior_group = 1;
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].behavior_group = 2;
        let stances = [Stance::default()];
        for moved in [false, true] {
            let mut world = fixture.world(2);
            world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
            let first = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
            let second = world.spawn(1, transport_class, 5.5, 6.5, None).unwrap();
            let rider = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
            let second_order = if moved {
                Action::Move { unit: rider, goal: (5, 4) }
            } else {
                Action::Load { unit: rider, transport: second }
            };
            world.order_select(1, rider, true);
            let orders = [Action::Load { unit: rider, transport: first }, second_order];
            for (sequence, action) in (0u32..).zip(orders) {
                let tick = world.tick();
                world.submit(Command { tick, player: 1, sequence, action }).unwrap();
                world.step();
            }
            let expected = (!moved).then_some(first);
            assert_eq!(world.unit(rider).unwrap().awaited_by, expected.into(), "moved {moved}");
            let mut bytes = vec![0u8; 1 << 20];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            crate::save::load(&mut world, &bytes[..length]).unwrap();
            assert_eq!(world.unit(rider).unwrap().awaited_by, expected.into(), "as saved");
            for _ in 0..600 {
                world.step();
            }
            let waiting = world.unit(first).unwrap().goal.target;
            let waits = matches!(waiting, Target::Load { .. });
            assert_eq!(waits, !moved, "the first transport, moved {moved}");
            assert_eq!(world.aboard(second).0, u32::from(!moved), "aboard the second");
            assert_eq!(world.aboard(first).0, 0, "never aboard the first");
            let (tick, at) = (world.tick(), world.index_of(first).unwrap());
            let action = Action::Move { unit: first, goal: (8, 6) };
            world.submit(Command { tick, player: 1, sequence: 2, action }).unwrap();
            world.step();
            let order = world.units()[crate::map::index(at)].order_goal().target;
            assert!(!matches!(order, Target::Load { .. }), "the load goal went");
            assert_eq!(world.unit(rider).unwrap().awaited_by, None.into(), "and its set with it");
        }
    }

    /// A passenger ordered aboard twelve transports in turn is waited for by the eleven it left,
    /// each a load goal with a set of its own (`+0x20`, 0061321d bounds none): the first asks its
    /// set still (`EvaluateCondition` 00613b1a) and stays at its load, where the port once forgot
    /// the first of nine and let it go Idle. Later ones make room by the transports that died.
    #[test]
    fn eleven_transports_left_go_on_waiting() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        fixture.make_room(64);
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        (carrier.transport_capacity, carrier.behavior_group) = (4, 1);
        (carrier.load_range, carrier.unload_range) = (1.5, 2.0);
        (carrier.attack, carrier.combat_type, carrier.hit_points) = (0.0, None, 100);
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let rider_class = &mut fixture.classes[1];
        (rider_class.fits[0], rider_class.population) = (true, 1);
        rider_class.behavior_group = 2;
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let mut ship = |_| world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
        let ships: Vec<u32> = (0..12).map(&mut ship).collect();
        let rider = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
        world.step();
        for ship in &ships {
            let _ = world.load_list(1, &[rider], *ship, super::First::Push);
        }
        let unit = *world.unit(rider).unwrap();
        assert!(unit.awaited_by.iter().eq(ships[..11].iter().copied()), "all it left");
        assert_eq!(unit.ferry, Ferry::Boarding { transport: ships[11] }, "bound for the last");
        for ship in &ships {
            assert!(world.holds_load(*ship), "each still loads");
        }
        // Filled up with containers that are gone, and one more: those go, and none that is there.
        let index = world.index_of(rider).unwrap();
        for gone in 0..21u32 {
            world.awaited_add(index, 0x0100_f000 + gone);
        }
        assert!(world.unit(rider).unwrap().awaited_by.full_for(ships[11]), "no room");
        world.awaited_add(index, ships[11]);
        assert!(world.unit(rider).unwrap().awaited_by.iter().eq(ships.iter().copied()));
    }

    /// A passenger sent aboard a second transport, told so again, and boarding it: the first
    /// transport goes on waiting, since each load goal has a set of its own (`+0x20`, 0061321d)
    /// and `TryLoadUnit` (00614a6e) takes the passenger out of the one it boards alone. In the
    /// mixed game of seed 5007 the second order's repeat (tick 5,957) made the port's first
    /// transport forget its passenger and go Idle, where NeoEE's waited on (12010). The same
    /// for a passenger ordered through three: the first two wait. And a save keeps them all.
    #[test]
    fn every_transport_left_goes_on_waiting() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        (carrier.transport_capacity, carrier.behavior_group) = (4, 1);
        (carrier.load_range, carrier.unload_range) = (1.5, 2.0);
        (carrier.attack, carrier.combat_type, carrier.hit_points) = (0.0, None, 100);
        carrier.acceleration = 4.0;
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let rider_class = &mut fixture.classes[1];
        (rider_class.fits[0], rider_class.population) = (true, 1);
        (rider_class.inner_collision_sphere, rider_class.path_obstacle) = (0.5, true);
        rider_class.behavior_group = 2;
        let stances = [Stance::default()];
        for through in [[0usize, 1, 1], [0, 1, 2]] {
            let mut world = fixture.world(2);
            world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
            let ships =
                [9.5, 5.5, 1.5].map(|x| world.spawn(1, transport_class, x, 6.5, None).unwrap());
            let rider = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
            world.order_select(1, rider, true);
            for (sequence, ship) in (0u32..).zip(through) {
                let action = Action::Load { unit: rider, transport: ships[ship] };
                let tick = world.tick();
                world.submit(Command { tick, player: 1, sequence, action }).unwrap();
                world.step();
            }
            let left = |world: &crate::world::World<'_>| {
                let awaited = world.unit(rider).unwrap().awaited_by;
                ships.map(|ship| awaited.holds(ship))
            };
            let last = through[2];
            let expected = [true, last == 2, false];
            assert_eq!(left(&world), expected, "through {through:?}");
            let mut bytes = vec![0u8; 1 << 20];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            crate::save::load(&mut world, &bytes[..length]).unwrap();
            assert_eq!(left(&world), expected, "as saved");
            for _ in 0..600 {
                world.step();
            }
            assert_eq!(world.aboard(ships[last]).0, 1, "aboard the last");
            assert_eq!(left(&world), expected, "still in the others' sets, aboard");
            for (ship, waits) in ships.into_iter().zip(expected) {
                let goal = world.unit(ship).unwrap().goal.target;
                assert_eq!(matches!(goal, Target::Load { .. }), waits, "ship {ship}");
            }
        }
    }

    /// A passenger is loadable by its own clone's set and reach (00613666, copied by `Clone`
    /// 0061499b), not by its transport's goal: with that goal gone and its set emptied, it is still
    /// in range (12002) though its container has lost the goal (12015), where the port's walked on
    /// (NeoEE, seed 961, tick 9,223, action 12011). The reach is the one copied. Once it gave up
    /// (CannotReachContainer 12012, 006137c0) it is not, its clone still its goal. A save keeps
    /// each.
    #[test]
    fn a_passenger_boards_by_its_own_set() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        (carrier.transport_capacity, carrier.behavior_group) = (4, 1);
        (carrier.load_range, carrier.hit_points) = (1.5, 100);
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let rider_class = &mut fixture.classes[1];
        (rider_class.fits[0], rider_class.population) = (true, 1);
        (rider_class.inner_collision_sphere, rider_class.behavior_group) = (0.5, 2);
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let ship = world.spawn(1, transport_class, 5.5, 5.5, None).unwrap();
        let rider = world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        let (host, index) = (world.index_of(ship).unwrap(), world.index_of(rider).unwrap());
        let load = Target::Load { x: 5, y: 5, passenger: (5, 5), reach: 9 };
        world.unit_mut(host).goal = Goal { target: load, player: true, attempts: 0 };
        world.board_goal(index, (ship, false), (5, 5), super::First::Push);
        let own = |world: &crate::world::World<'_>| match world.unit(rider).unwrap().goal.target {
            Target::Board { own, .. } => own,
            other => panic!("no clone: {other:?}"),
        };
        assert_eq!(own(&world), OwnSet { reach: 9, ..OwnSet::LISTED }, "copied");

        let goal = world.unit(ship).unwrap().goal;
        world.load_goal_dropped(host, &goal);
        world.unit_mut(host).goal = Goal::default();
        assert_eq!(world.unit(rider).unwrap().ferry, Ferry::None, "in the ship's set no more");
        let saved = |world: &mut crate::world::World<'_>| {
            let mut bytes = vec![0u8; 1 << 20];
            let length = crate::save::save(world, &mut bytes).unwrap() as usize;
            crate::save::load(world, &bytes[..length]).unwrap();
        };
        saved(&mut world);
        assert_eq!(world.load_condition(index, CONTAINER_HAS_LOST_GOAL), Some(true));
        assert_eq!(world.load_condition(index, CONTAINER_IN_RANGE), Some(true), "its own set");
        world.unit_mut(index).x = 9.0;
        assert_eq!(world.load_condition(index, CONTAINER_IN_RANGE), Some(false), "past 3 tiles");
        world.unit_mut(index).x = 6.5;

        world.load_entry(index, passenger::CANNOT_REACH_CONTAINER);
        saved(&mut world);
        assert_eq!(
            own(&world),
            OwnSet { reach: 9, left: true, count: None },
            "gave up, its clone kept"
        );
        assert_eq!(world.load_condition(index, CONTAINER_IN_RANGE), Some(false), "out of its own");
    }

    /// A passenger that turns on an enemy, its clone replaced by the attack, is still in its
    /// transport's set: the transport goes on to the meeting and waits (`PushUnitGoal_005f05bd`
    /// pops the clone without slot 19).
    #[test]
    fn a_passenger_that_fights_is_still_awaited() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        carrier.transport_capacity = 4;
        carrier.behavior_group = 1;
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].behavior_group = 2;
        let stances = [Stance::default()];
        let mut world = fixture.world(3);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
        let rider = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
        let enemy = world.spawn(2, 1, 3.5, 9.5, None).unwrap();
        world.step();
        let _ = world.load_list(1, &[rider], transport, super::First::Push);
        let index = world.index_of(rider).unwrap();
        let target = Target::Unit { id: enemy, tile: (3, 9) };
        world.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
        let after = world.unit(rider).unwrap();
        assert_eq!(after.ferry, Ferry::None, "bound no longer");
        assert_eq!(after.awaited_by, Some(transport).into(), "still in the set");
    }

    /// A passenger rebuilt by a tech is out of its transport's set: the old unit's kill
    /// (005ed43f) empties its goals, whose clone of the load takes it out (slot 19, 00613992),
    /// and the new unit has a clone of the clone but joins no set. One that fights, awaited with
    /// no clone of its own, stays in through the swap at the tick's end (slot 27, 00613d0b). In
    /// the mixed game of seed 4 three archers were rebuilt on their way to two ships (tick
    /// 7843): NeoEE's ships went Idle on the next tick, the port's waited on.
    #[test]
    fn a_passenger_rebuilt_is_no_longer_awaited() {
        for fights in [false, true] {
            let (mut idle, mut carrier_storage, mut rider_storage) =
                (storage(4), storage(32), storage(32));
            let tables = [
                table(b"", &mut idle),
                table(TRANSPORT, &mut carrier_storage),
                table(PASSENGER, &mut rider_storage),
            ];
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let mut carrier = fixture.classes[1];
            carrier.unit_class = crate::transport::KINDS[0];
            carrier.transport_capacity = 4;
            carrier.behavior_group = 1;
            fixture.classes.push(carrier);
            let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
            fixture.classes[1].fits[0] = true;
            fixture.classes[1].population = 1;
            fixture.classes[1].behavior_group = 2;
            let stances = [Stance::default()];
            let mut world = fixture.world(3);
            world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
            let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
            let rider = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
            let enemy = world.spawn(2, 1, 3.5, 9.5, None).unwrap();
            world.step();
            let _ = world.load_list(1, &[rider], transport, super::First::Push);
            let index = world.index_of(rider).unwrap();
            if fights {
                let target = Target::Unit { id: enemy, tile: (3, 9) };
                world.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
            }
            let old = world.units()[crate::map::index(index)];
            assert!(super::World::member(&old, transport, false), "in the set");
            world.added.ticking = true;
            let _ = world.rebuild_as_new(index, 1, 1);
            world.rebuilt_from(index, &old, 1);
            world.added.ticking = false;
            let new = world.units()[crate::map::index(index)];
            assert_ne!(new.id, rider, "a new unit");
            assert_eq!(super::World::member(&new, transport, false), fights, "fights {fights}");
            assert_eq!(new.goal.target, old.goal.target, "its goal kept");
            // Dead later, the one still awaited stays in the set (005ed43f), the other is in none.
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            let host = world.index_of(transport).unwrap();
            let dead = world.units()[crate::map::index(host)].awaited_dead;
            assert_eq!(dead, if fights { (1, 1) } else { (0, 0) }, "fights {fights}");
        }
    }

    /// A passenger sent elsewhere is waited for until the end of the tick in which it passes to
    /// another player, and no longer: the load goal's `ReplaceUnit` (00613d0b) takes it out and
    /// puts its new self in only for one owner. Converted by a priest it leaves its slot dead;
    /// given away, or aboard a ship that a priest converted, its new self stands in it. In
    /// NeoEE's battles of theme 12 a ship went Idle the tick after its last passenger was
    /// converted aboard another (seeds 120009, tick 1,530, and 120014), where the port's waited
    /// on; and one moved on in the very tick (120018, tick 4,059), where the port's stopped.
    #[test]
    fn a_passenger_converted_is_awaited_until_the_tick_s_end() {
        for given in [false, true] {
            let (mut idle, mut carrier_storage, mut rider_storage) =
                (storage(4), storage(32), storage(32));
            let tables = [
                table(b"", &mut idle),
                table(TRANSPORT, &mut carrier_storage),
                table(PASSENGER, &mut rider_storage),
            ];
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let mut carrier = fixture.classes[1];
            carrier.unit_class = crate::transport::KINDS[0];
            carrier.transport_capacity = 4;
            carrier.behavior_group = 1;
            fixture.classes.push(carrier);
            let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
            fixture.classes[1].fits[0] = true;
            fixture.classes[1].population = 1;
            fixture.classes[1].behavior_group = 2;
            let stances = [Stance::default()];
            let mut world = fixture.world(3);
            world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
            let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
            let rider = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
            world.step();
            let _ = world.load_list(1, &[rider], transport, super::First::Push);
            let index = world.index_of(rider).unwrap();
            let away = Goal { target: Target::location(1, 1), player: true, attempts: 0 };
            world.push_goal(index, away, false);
            let host = world.index_of(transport).unwrap();
            let waits = |world: &super::World<'_>| world.load_set(&world.load_asker(host).unwrap());
            assert_eq!(waits(&world), (1, 1), "sent elsewhere, still in the set");
            world.added.ticking = true;
            if given {
                world.set_owner(index, 2);
            } else {
                assert!(world.convert(index, 2).is_some(), "converted");
            }
            assert_eq!(waits(&world), (1, 1), "until the tick's end, given {given}");
            world.apply_unit_swaps();
            world.added.ticking = false;
            assert_eq!(waits(&world), (0, 0), "then no longer, given {given}");
            let ship = world.units()[crate::map::index(host)];
            assert_eq!(ship.awaited_dead, (0, 0), "nor as one of its dead");
        }
    }

    /// A transport made anew by a tech goes on waiting for the passengers of the old one: it
    /// holds a copy of its load goal with the set, and at the tick's end the clone of one on its
    /// way names the new transport (slot 27, 00613d0b). One sent to fight meanwhile is still
    /// awaited. In the mixed game of seed 5013 three ships were rebuilt while they waited (tick
    /// 11,892): NeoEE's waited on for 1, 1 and 9 passengers, the port's went Idle on the next.
    /// Given to another player instead, the new one is not the one the passengers go to.
    #[test]
    fn a_transport_rebuilt_goes_on_waiting() {
        for given in [false, true] {
            let (mut idle, mut carrier_storage, mut rider_storage) =
                (storage(4), storage(32), storage(32));
            let tables = [
                table(b"", &mut idle),
                table(TRANSPORT, &mut carrier_storage),
                table(PASSENGER, &mut rider_storage),
            ];
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let mut carrier = fixture.classes[1];
            carrier.unit_class = crate::transport::KINDS[0];
            carrier.transport_capacity = 4;
            carrier.behavior_group = 1;
            fixture.classes.push(carrier);
            let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
            fixture.classes[1].fits[0] = true;
            fixture.classes[1].population = 1;
            fixture.classes[1].behavior_group = 2;
            let stances = [Stance::default()];
            let mut world = fixture.world(3);
            world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
            let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
            let riders = [4.5, 6.5].map(|y| world.spawn(1, 1, 3.5, y, None).unwrap());
            let enemy = world.spawn(2, 1, 3.5, 9.5, None).unwrap();
            world.step();
            let _ = world.load_list(1, &riders, transport, super::First::Push);
            let [walks, fights] = riders.map(|id| world.index_of(id).unwrap());
            let target = Target::Unit { id: enemy, tile: (3, 9) };
            world.push_goal(fights, Goal { target, player: false, attempts: 0 }, false);
            let host = world.index_of(transport).unwrap();
            let load = world.units()[crate::map::index(host)].goal.target;
            assert!(matches!(load, Target::Load { .. }), "it waits");
            world.added.ticking = true;
            let _ = world.rebuild_as_new(host, 1, transport_class);
            let new = world.units()[crate::map::index(host)].id;
            assert_ne!(new, transport, "a new unit");
            let owner = if given { 2 } else { 1 };
            world.queue_swap_from((owner, transport_class), transport, new);
            world.apply_unit_swaps();
            world.added.ticking = false;
            let unit = |index: u32| world.units()[crate::map::index(index)];
            let named = |index: u32| match unit(index).goal.target {
                Target::Board { container, .. } => container,
                other => panic!("no clone: {other:?}"),
            };
            assert_eq!(named(walks), if given { transport } else { new }, "given {given}");
            for index in [walks, fights] {
                assert_eq!(super::World::member(&unit(index), new, false), !given);
                assert_eq!(super::World::member(&unit(index), transport, false), given);
            }
            assert_eq!(unit(host).goal.target, load, "its own goal kept");
            assert_eq!(unit(fights).ferry, Ferry::None, "the fighter is only awaited");
        }
    }

    /// Two passengers die in the tick that makes their transport anew, one on its way and one sent
    /// to fight. Killed after the transport's upgrade, both stay in the new one's set: the slot 19
    /// (00613992) of the walker's clone asks the old transport's goal, and its kill left it none.
    /// Killed before it, the walker leaves. In NeoEE's sea game 843 (tick 8,937) the new ship
    /// sailed on for a passenger that was dead; the port's ended its path.
    #[test]
    fn a_passenger_killed_after_its_transport_s_upgrade_is_still_awaited() {
        for late in [false, true] {
            let (mut idle, mut carrier_storage, mut rider_storage) =
                (storage(4), storage(32), storage(32));
            let tables = [
                table(b"", &mut idle),
                table(TRANSPORT, &mut carrier_storage),
                table(PASSENGER, &mut rider_storage),
            ];
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let mut carrier = fixture.classes[1];
            carrier.unit_class = crate::transport::KINDS[0];
            carrier.transport_capacity = 4;
            carrier.behavior_group = 1;
            fixture.classes.push(carrier);
            let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
            fixture.classes[1].fits[0] = true;
            fixture.classes[1].population = 1;
            fixture.classes[1].behavior_group = 2;
            let stances = [Stance::default()];
            let mut world = fixture.world(3);
            world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
            let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
            let riders = [4.5, 6.5].map(|y| world.spawn(1, 1, 3.5, y, None).unwrap());
            let enemy = world.spawn(2, 1, 3.5, 9.5, None).unwrap();
            world.step();
            let _ = world.load_list(1, &riders, transport, super::First::Push);
            let [walks, fights] = riders.map(|id| world.index_of(id).unwrap());
            let target = Target::Unit { id: enemy, tile: (3, 9) };
            world.push_goal(fights, Goal { target, player: false, attempts: 0 }, false);
            let host = world.index_of(transport).unwrap();
            let kill_both = |world: &mut crate::world::World<'_>| {
                for index in [walks, fights] {
                    world.unit_mut(index).hit_points = 0;
                    world.kill(index);
                }
            };
            world.added.ticking = true;
            if !late {
                kill_both(&mut world);
            }
            let _ = world.rebuild_as_new(host, 1, transport_class);
            let new = world.units()[crate::map::index(host)].id;
            world.queue_swap_from((1, transport_class), transport, new);
            if late {
                kill_both(&mut world);
            }
            world.apply_unit_swaps();
            world.added.ticking = false;
            let ship = world.units()[crate::map::index(host)];
            assert_ne!(ship.id, transport, "a new unit");
            assert_eq!(ship.awaited_dead, if late { (2, 2) } else { (1, 1) }, "late {late}");
        }
    }

    /// A passenger sent elsewhere that then dies stays in its transport's set (nothing of
    /// `EEComplexUnit::Kill` 005ed43f looks for it there): the transport goes on waiting with
    /// its goal, which the next passenger joins, through a save too. One killed on its way,
    /// its clone at hand, leaves (slot 19, 00613992). The transport's next order ends it.
    #[test]
    fn a_dead_passenger_sent_elsewhere_is_still_awaited() {
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        carrier.transport_capacity = 4;
        (carrier.attack, carrier.combat_type, carrier.hit_points) = (0.0, None, 100);
        carrier.behavior_group = 1;
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].behavior_group = 2;
        let stances = [Stance::default()];
        let mut world = fixture.world(3);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
        let riders = [3.5, 5.5].map(|y| world.spawn(1, 1, 3.5, y, None).unwrap());
        world.step();
        let _ = world.load_list(1, &riders[..1], transport, super::First::Push);
        let host = world.index_of(transport).unwrap();
        let first = world.index_of(riders[0]).unwrap();
        let away = Goal { target: Target::location(1, 1), player: true, attempts: 0 };
        world.push_goal(first, away, false);
        world.unit_mut(first).hit_points = 0;
        world.kill(first);
        assert_eq!(world.units()[crate::map::index(host)].awaited_dead, (1, 1), "in the set");
        let mut bytes = vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        crate::save::load(&mut world, &bytes[..length]).unwrap();
        assert_eq!(world.units()[crate::map::index(host)].awaited_dead, (1, 1), "as saved");
        for _ in 0..200 {
            world.step();
        }
        let held = world.units()[crate::map::index(host)].order_goal();
        assert!(matches!(held.target, Target::Load { .. }), "it waits for the dead");
        let _ = world.load_list(1, &riders[1..], transport, super::First::Push);
        let after = world.units()[crate::map::index(host)];
        assert_eq!(after.order_goal(), held, "the next joins the goal it holds");
        let second = world.index_of(riders[1]).unwrap();
        world.unit_mut(second).hit_points = 0;
        world.kill(second);
        let after = world.units()[crate::map::index(host)];
        assert_eq!(after.awaited_dead, (1, 1), "one killed on its way leaves");
        let action = Action::Move { unit: transport, goal: (8, 6) };
        let tick = world.tick();
        world.submit(Command { tick, player: 1, sequence: 0, action }).unwrap();
        world.step();
        assert_eq!(world.units()[crate::map::index(host)].awaited_dead, (0, 0), "the goal went");
    }

    /// A holder made anew lets each passenger out and takes it in again (00638b72), Idle entered
    /// both times: of a load and two moves a soldier, whose boarding took the load, loses both
    /// moves; a person's citizen keeps all three; a computer player's loses the load, and with
    /// one move behind it that too, as in NeoEE (game 5070 of the mixed hunts, tick 7,421). Each
    /// is in the set of the old holder's load aboard, and only the computer player's citizen
    /// leaves it, for only it is in nobody as its load goes (005eedae to 005eedc9, 006139a3):
    /// the new holder's copy of the load, made after, waits for it no longer (NeoEE, fleet game
    /// 515, tick 24,078).
    #[test]
    fn a_replaced_holders_passengers_enter_idle_twice() {
        let (mut idle, mut rider_storage) = (storage(4), storage(32));
        let tables = [table(b"", &mut idle), table(PASSENGER, &mut rider_storage)];
        let mut fixture = crate::transport::tests::with_transport();
        fixture.classes[1].behavior_group = 1;
        let citizen =
            crate::classes::Class { unit_class: crate::units::CITIZEN_CLASS, ..fixture.classes[1] };
        fixture.classes.push(citizen);
        let stances = [Stance::default()];
        let attributes = [crate::computer::Attribute::default(); crate::computer::ATTRIBUTE_COUNT];
        let roster = crate::computer::Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let goal = |x: u16| Goal { target: Target::location(x, 4), player: true, attempts: 0 };
        let none = Goal::default().target;
        // The class, whether a person's, the moves behind the load, and what is left: the head
        // and how many behind it.
        let cases = [
            (1u16, true, 2, (none, 0)),
            (6, true, 2, (Target::None, 2)),
            (6, false, 2, (goal(3).target, 1)),
            (6, false, 1, (none, 0)),
        ];
        for (class, human, moves, mut left) in cases {
            world.computer_state.players[1] = None;
            if !human {
                let computers = crate::computer::Computers::new(
                    &world,
                    1 << 1,
                    &attributes,
                    roster,
                    crate::computer::Difficulty::Medium,
                );
                world.computer_state.players[1] = Some(computers.computer(&world, 1));
            }
            let [old, new] = [9.5, 6.5].map(|x| world.spawn(1, 5, x, 6.5, None).unwrap());
            let [host, holder] = [old, new].map(|id| world.index_of(id).unwrap());
            let rider = world.spawn(1, class, 3.5, 8.5, None).unwrap();
            let index = world.index_of(rider).unwrap();
            let load = Target::Load { x: 9, y: 6, passenger: (9, 5), reach: 2 };
            world.unit_mut(host).goal = Goal { target: load, player: true, attempts: 0 };
            let own = OwnSet::LISTED;
            let clone = Target::Board { container: old, x: 9, y: 5, garrison: false, own };
            let citizen_stays = class == 6 && human;
            if citizen_stays {
                left.0 = clone;
            }
            world.unit_mut(index).goal = Goal { target: clone, player: true, attempts: 0 };
            for x in [3, 5].into_iter().take(moves) {
                world.goal_push_back(index, goal(x), None);
            }
            world.unit_mut(index).ferry = Ferry::Boarding { transport: old };
            world.board(index, host);
            world.unit_mut(index).awaited_by.add(old);
            let before = world.units()[crate::map::index(host)];
            assert_eq!(world.passengers_handed(&before, holder), 1, "one passes");
            let unit = world.unit(rider).unwrap();
            let case = (class, human, moves);
            assert_eq!(unit.awaited_by.holds(old), human, "in the set still? {case:?}");
            assert_eq!((unit.goal.target, unit.queued.len()), left, "{case:?}");
            assert_eq!(unit.ferry, Ferry::Carried { transport: new }, "aboard the new one");
            assert!(unit.held && unit.waypoints_left() == 0, "off the map, with no path");
            for index in [index, host, holder] {
                world.remove(index);
            }
        }
    }

    /// A passenger's goals stay its own through a ride (`TakeUnitOffMap_005ef8a8`,
    /// `UnloadOccupant_005eed30`): each comes aboard holding its load (a location here) and two
    /// moves. A soldier's Idle takes the load off at once and, set down, the first move too. A
    /// person's citizen keeps all three and stands Idle on land with the load still at its
    /// head; a computer player's goes on to the first move as it lands. Aboard, no goal plans a
    /// path. They land last boarded first, and one turned away takes up its first move.
    #[test]
    fn a_passengers_goals_ride_with_it() {
        let (mut idle, mut rider_storage) = (storage(4), storage(32));
        let tables = [table(b"", &mut idle), table(PASSENGER, &mut rider_storage)];
        let mut fixture = crate::transport::tests::with_transport();
        fixture.classes[5].transport_capacity = 4;
        fixture.classes[1].behavior_group = 1;
        let citizen =
            crate::classes::Class { unit_class: crate::units::CITIZEN_CLASS, ..fixture.classes[1] };
        fixture.classes.push(citizen);
        let stances = [Stance::default()];
        let attributes = [crate::computer::Attribute::default(); crate::computer::ATTRIBUTE_COUNT];
        let roster = crate::computer::Roster {
            citizen: 2,
            town_center: 4,
            house: None,
            barracks: None,
            soldiers: [Some(1), None, None, None],
        };
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let goal = |x: u16| Goal { target: Target::location(x, 4), player: true, attempts: 0 };
        for (class, human) in [(1u16, true), (6, true), (6, false)] {
            world.computer_state.players[1] = None;
            if !human {
                let computers = crate::computer::Computers::new(
                    &world,
                    1 << 1,
                    &attributes,
                    roster,
                    crate::computer::Difficulty::Medium,
                );
                world.computer_state.players[1] = Some(computers.computer(&world, 1));
            }
            let transport = world.spawn(1, 5, 9.5, 6.5, None).unwrap();
            let host = world.index_of(transport).unwrap();
            let riders: [u32; 5] = core::array::from_fn(|i| {
                let id = world.spawn(1, class, 3.5 + i as f32, 8.5, None).unwrap();
                let index = world.index_of(id).unwrap();
                world.push_goal(index, goal(8), false);
                world.goal_push_back(index, goal(3), None);
                world.goal_push_back(index, goal(5), None);
                world.unit_mut(index).ferry = Ferry::Boarding { transport };
                world.board(index, host);
                id
            });
            let held = |world: &crate::world::World<'_>, id: u32| {
                let unit = world.unit(id).unwrap();
                (unit.held, unit.goal.target, unit.queued.len())
            };
            let keeps = class == 6;
            let aboard = if keeps { (true, goal(8).target, 2) } else { (true, goal(3).target, 1) };
            for rider in &riders[..4] {
                assert_eq!(held(&world, *rider), aboard, "class {class} aboard");
                assert_eq!(world.unit(*rider).unwrap().waypoints_left(), 0, "no path aboard");
            }
            assert_eq!(held(&world, riders[4]), (false, goal(3).target, 1), "turned away");
            let (occupants, count) = world.occupants(transport);
            let listed: Vec<u32> =
                occupants[..count].iter().map(|(_, i)| world.units()[*i as usize].id).collect();
            assert_eq!(listed, &riders[..4], "in boarding order");
            world.unload(host, (9, 6));
            let landed = match (keeps, human) {
                (true, true) => (false, goal(8).target, 2),
                (true, false) => (false, goal(3).target, 1),
                (false, _) => (false, goal(5).target, 0),
            };
            for rider in &riders[..4] {
                assert_eq!(held(&world, *rider), landed, "class {class}, human {human}");
                assert_eq!(world.unit(*rider).unwrap().ferry, Ferry::None, "let go");
            }
            let spot = |id: u32| {
                let unit = world.unit(id).unwrap();
                (unit.x - 9.5).powi(2) + (unit.y - 6.5).powi(2)
            };
            assert!(spot(riders[3]) <= spot(riders[0]), "the last boarded takes the nearest spot");
            world.remove(host);
            for rider in riders {
                let index = world.index_of(rider).unwrap();
                world.remove(index);
            }
        }
    }
}

//! A saved goal as the port's goal (`EEComplexUnit::Restore` 005e191d step 9, then each goal's
//! `RepairPointers` from `EEComplexUnit::ResolveReferences` 005e6024), and the players' patrol
//! groups the patrol goals name (`EEPlayer::Load` step 8, `FUN_005529cd`).
//!
//! A goal's own fields are read by its class's `Restore` (`notes/scenario-players-format.md`
//! 3), and the ids among them are looked up once every unit exists:
//!
//! - a gather (`EEUGGather`, 00610679): the resource `+0x38`, the storage `+0x3c`, and the
//!   modes `+0x40` (at the resource) and `+0x41` (at the waiting spot), the port's
//!   `Mode::Resource`, `Mode::Waiting` and, with neither, `Mode::Storage`;
//! - a build (`EEUGBuildRepair`, 0060ca61): the site `+0x3c` and the repair flag `+0x5a`, the
//!   last byte;
//! - a cast (`EEUGCastCalamity`, 0060e8da; `notes/calamities.md` 3.2): the caster `+0x20`, the
//!   target unit `+0x24`, the tile `+0x28`, `+0x2c` and the tech `+0x30`, whose `dbcalamity`
//!   position is the port's power;
//! - an exploration (`EEUGExplore`, 0060f3fd): the place picked (`+0x3c`, `+0x40`, read by
//!   `FUN_00417198`), the modes, the tiles tried and the search window `+0x44`, which `FUN_0060eda9` widens by 5;
//! - a patrol (`EEUGPatrol`, 0061580a): the group id `+0x20`, looked up among the owner's
//!   groups (`FUN_00556dcf`, the group's `+0x18`), the point unit `+0x24`, and `+0x28`, which
//!   `FUN_0061573b` reads as the direction (set: the next point, `FUN_0055274c`).
//!
//! The port keeps a patrol group's points as tiles (`crate::patrol`); a file's group lists its
//! points as `PathPoint` units (object 223), which the load places like any unit, so each point
//! is the tile its unit stands on. [`make_groups`] makes a port group for each file group a
//! patrol goal names, once per owner and points; a group whose points the world lacks makes none
//! and its goals are dropped. A file with more groups than `patrol::GROUPS_MAX`, or more
//! points in them than `patrol::POINTS_MAX`, is refused before (`crate::load_room`) **[port]**.
//!
//! A passenger's load onto a transport or into a garrison (types 7 and 12, its clone of the
//! container's goal) waits as `Target::Board` with its rendezvous tile (`crate::boarding`). A
//! transport's own load goal (`EEUGLoadTransport`, type 7, naming the transport itself,
//! `EEUGLoadContainer::Restore` 006139a7) is `Target::Load` with its own rendezvous tile
//! (`+0x54`) and its passengers' (`+0x5c`), the two tiles the record keeps; an unload
//! (`EEUGUnloadTransport`, type 8, 00615dc8) is `Target::Unload` at its point (`+0x34`,
//! `+0x38`), the record's tile. Both are kept only for a transport whose script runs them
//! (`crate::behavior::loads`, `crate::behavior::unloads`): an unscripted one follows orders.

use crate::behavior::{
    Point, Target,
    casts::{NO_TARGET, NO_TILE},
};
use crate::patrol::{Group, POINTS_MAX, Point as PatrolPoint};
use crate::units::Unit;
use crate::world::World;
use scenario::persist::List;
use scenario::players::Links;
use scenario::players_fields::{self as fields, GoalFields};

/// A player's patrol groups as the file lists them.
pub type Groups<'a> = List<'a, fields::Group<'a>>;

/// The port's target for a goal from the file, or `None` for a type it keeps no form of or a
/// target the world lacks. A queued goal has not begun, so only its target is kept, not its
/// progress (an explorer's list of places, a container goal's passengers).
pub fn target_of(
    world: &World<'_>,
    unit: &Unit,
    goal: &fields::Goal<'_>,
    groups: Option<&Groups<'_>>,
) -> Option<Target> {
    // Dead or not: a goal at a body is kept, with the goals behind it, until its unit's script
    // finds the target dead, as in play (`RepairPointers` looks the id up alone, 0053b889).
    let stands = |id: u32| Links::names(id) && world.unit(id).is_some();
    let there = |id: u32| id != unit.id && stands(id);
    let target = match goal.fields {
        GoalFields::Location { point, flag, float, flags } => {
            // A place off the map, where a herd leaving it goes (`crate::herd_leaving`), is kept as
            // that order keeps it: the point exact, the tile held to the map.
            let (x, y) = held_tile(world, point[0], point[1])?;
            let centre = (f32::from(x) + 0.5, f32::from(y) + 0.5);
            // The goal's height (`+0x28`, the point's third float, which `GE3DPoint::Save` writes
            // in 0061532f and 0061512f reads back) is kept, as PrepareToMove compares it: only a
            // centre at height 0 is the port's `Centre`.
            let exact = (point[0], point[1]) != centre || point[2].to_bits() != 0;
            let point =
                if exact { Point::exact(point[0], point[1], point[2]) } else { Point::Centre };
            // The facing (`+0x2c`) and whether it is required (`+0x31`, the first of the three
            // flags after it, `EEUGLocation::Save` 0061532f).
            let facing = if float.is_finite() {
                crate::behavior::Facing::new(float, flags[0] != 0)
            } else {
                crate::behavior::Facing::NONE
            };
            // Clear, the no-engage byte (`+0x30`) lets the unit attack on the way.
            let facing = facing.with_engage(flag == 0);
            Target::Location { x, y, point, facing }
        }
        // The tile recorded when the path was planned (`+0x34`, `+0x38`) is kept; one of 0, 0
        // takes the target's (`EEUGAttackUnit::RepairPointers` 0060b3ee).
        // An attack or a repair order may name the unit itself (004b3958, 004bb27c).
        GoalFields::AttackUnit { target, tile, .. } if stands(target) => {
            let victim = world.unit(target).expect("a unit the world holds");
            let tile = if tile == [0, 0] {
                tile16(world.anchor(victim))?
            } else if tile == [scenario::players::OFF_MAP; 2] {
                crate::behavior::INDOORS
            } else {
                tile_on_map(world, tile).unwrap_or(tile16(world.anchor(victim))?)
            };
            Target::Unit { id: target, tile }
        }
        GoalFields::AttackGround { point } => {
            let (x, y) = tile_of(world, point[0], point[1])?;
            let point = Point::exact(point[0], point[1], point[2]);
            Target::Ground { x, y, point }
        }
        // ORIGINAL BUG: a healee of 0 is none (00612d52), though the world's first unit has that
        // id: its healer goes on without it once a saved game is loaded.
        GoalFields::HealUnit { target: Some((id, _)), .. } if id != 0 && there(id) => {
            // The place is not in the file, and the goal a load makes has it 0 (00612a45).
            Target::Heal { id, elapsed: 0, place: [0; 3] }
        }
        GoalFields::BuildRepair { target, flag, .. } if stands(target) => {
            // `RepairPointers` (0060cc3a) reads the kept class again from the site.
            Target::build(target, flag != 0, world.unit(target).map_or(0, |s| s.class))
        }
        GoalFields::Gather { target, site, flag_a, flag_b, .. } => {
            gather_of(world, target, site, (flag_a, flag_b))?
        }
        GoalFields::CastCalamity { object, words, .. } => cast_of(world, object, words)?,
        GoalFields::Explore { tile, word, flags, .. } => explore_of(tile, word, flags)?,
        GoalFields::Patrol { first, second, flag } => {
            let (group, point) = patrol_of(world, unit.owner, groups?, (first, second))?;
            Target::Patrol { group, point, forward: flag != 0, lost: None, unset: false }
        }
        GoalFields::LoadTransport { container } if container.container == unit.id => {
            load_of(world, unit, &container)?
        }
        GoalFields::LoadTransport { container } if there(container.container) => {
            board_of(world, unit.id, &container, None)?
        }
        GoalFields::UnloadTransport { tile, tiles, .. } if unloads(world, unit) => {
            let (x, y) = tile_on_map(world, tile)?;
            // Its own shore tile, which the file holds first, and water point
            // (`EEUGUnloadTransport::Restore` 00615de8).
            let [shore, water] = tiles.map(|[x, y]| (x, y));
            Target::Unload { x, y, ends: crate::unload_approach::UnloadEnds::new(water, shore) }
        }
        GoalFields::LoadGarrison { container, words, .. } if there(container.container) => {
            board_of(world, unit.id, &container, Some(u32::try_from(words[0]).unwrap_or(0)))?
        }
        _ => return None,
    };
    assert!(target != Target::None, "a goal");
    assert!(goal.kind != 0, "a goal type");
    Some(target)
}

/// Whether a goal's `RepairPointers` fails on this world, which empties the goal's whole queue
/// (`ResolveReferences` 005e6024 then calls `FUN_005f5ac9`, which releases every goal and
/// clears the deque) and, for goal queue 0, sends the unit to Idle. An id is found when the
/// world holds that unit (`FUN_0053b889`, a lookup by id: -1 is no unit, 0 the world's first):
///
/// - an attack (`EEUGAttackUnit::RepairPointers` 0060b3ee) fails without its target `+0x30`;
/// - a build (0060cc3a) without its site `+0x3c`, -1 included;
/// - a gather (00611117) with a resource `+0x38` or a storage `+0x3c` named but not found (-1
///   is none, and clears the modes);
/// - a patrol (00615867) without its point unit `+0x24`, or with a group id `+0x20` its
///   owner's groups lack;
/// - a cast (0060e952) without its caster `+0x20`, -1 included (the disassembly: 3 in EBX,
///   cleared only once the caster is found, and its target `+0x24` looked up after, never
///   failing it);
/// - a heal (`EEUGHealUnit::RepairPointers` 00612d52) with a healee `+0x38` named (not 0, the
///   constructor's 00612a45, which a goal read without its flag keeps) but not found;
/// - a load onto a transport or into a garrison (`EEUGLoadContainer::RepairPointers` 006139e8,
///   types 7 and 12) without its container `+0x50`, -1 included; the passengers it lists are
///   looked up but never fail it.
///
/// Locations, attacks on the ground, explorations and unloads (`EEUGUnloadTransport` 00615e03,
/// which returns 0 whether its transport is found or not) never fail.
pub(crate) fn fails(world: &World<'_>, goal: &fields::Goal<'_>, groups: &Groups<'_>) -> bool {
    let found = |id: u32| Links::names(id) && world.unit(id).is_some();
    let named_lost = |id: u32| id != u32::MAX && !found(id);
    let failed = match goal.fields {
        GoalFields::AttackUnit { target, .. } => !found(target),
        GoalFields::BuildRepair { target, .. } => !found(target),
        GoalFields::Gather { target, site, .. } => {
            named_lost(target) || (Links::names(site) && kept(world, site).is_none())
        }
        GoalFields::Patrol { first, second, .. } => {
            !found(second) || (first != u32::MAX && !groups.iter().any(|g| g.word == first))
        }
        GoalFields::CastCalamity { unit, .. } => !found(unit),
        GoalFields::HealUnit { target: Some((id, _)), .. } => id != 0 && !found(id),
        GoalFields::LoadTransport { container } | GoalFields::LoadGarrison { container, .. } => {
            !found(container.container)
        }
        _ => false,
    };
    assert!(goal.kind != 0, "a goal type");
    assert!(!failed || goal.kind != 1, "a location looks nothing up");
    failed
}

/// A passenger's load (type 7) or garrison (type 12) goal: its container and the passenger's
/// rendezvous tile (`EEUGLoadContainer+0x5c`, `+0x60`, the second tile `FUN_0061382c` reads),
/// which the container's goal computed (`EEUGLoadTransport::ComputeRendezvousPoint` 00614939
/// through the transport's class, `EEUGLoadGarrison::ComputeRendezvousPoint` 006141b6: the
/// building's own tile) and toward whose centre `GetDestination` (006132b4, `FUN_0051200b`)
/// leads the passenger. Its own set and reach are the file's (`+0x20`, `+0x64`, [`OwnSet`]), and
/// a garrison's `count` (`+0x6c`), `None` for a transport's.
fn board_of(
    world: &World<'_>,
    unit: u32,
    container: &fields::ContainerGoal<'_>,
    count: Option<u32>,
) -> Option<Target> {
    let garrison = count.is_some();
    let (x, y) = tile_on_map(world, container.tiles[1])?;
    let set = container.passengers;
    // The file is obeyed as NeoEE obeys it: a passenger that its own set does not list is turned
    // away at the door (00613666), one saved by the port before version 315, which listed nobody,
    // too. Every machine of a game loads the same file.
    let own = crate::behavior::OwnSet {
        reach: if garrison { 0 } else { whole(container.float).unwrap_or(0) },
        left: !set.iter().any(|id| id == unit),
        count,
    };
    let target = Target::Board { container: container.container, x, y, garrison, own };
    assert!(world.unit(container.container).is_some(), "a container the world holds");
    assert!(u32::from(x) < world.map().side(), "on the map");
    Some(target)
}

/// A load's reach as the port keeps it: a whole square a `u16` holds, or none **[port]**.
fn whole(float: f32) -> Option<u16> {
    let whole = float.is_finite() && (0.0..=f32::from(u16::MAX)).contains(&float);
    let reach = u16::try_from(crate::scalar::round_ties_even(float)).ok().filter(|_| whole);
    assert!(reach.is_none() || float >= 0.0, "a square");
    assert!(reach.is_some() || !whole, "every whole one in range");
    reach
}

/// A transport's own load goal: its rendezvous tile (`+0x54`, the record's first tile), its
/// passengers' (`+0x5c`, the second) and its load reach (`+0x64`, the float
/// `LoadContainerGoal_0061382c` reads after the passengers: `ComputeLoadRange`'s whole square),
/// for a transport whose script runs the load actions. A reach that is no whole number a `u16`
/// holds keeps no goal **[port]**.
fn load_of(
    world: &World<'_>,
    unit: &Unit,
    container: &fields::ContainerGoal<'_>,
) -> Option<Target> {
    if !world.has_container_actions(unit) {
        return None;
    }
    let (x, y) = tile_on_map(world, container.tiles[0])?;
    let passenger = tile_on_map(world, container.tiles[1])?;
    let reach = whole(container.float)?;
    assert_eq!(container.container, unit.id, "the transport's own goal");
    assert!(u32::from(passenger.0) < world.map().side(), "on the map");
    Some(Target::Load { x, y, passenger, reach })
}

/// Whether `unit`'s script runs a transport's unload (`UnloadTransport` 12001,
/// `crate::behavior::unloads`).
fn unloads(world: &World<'_>, unit: &Unit) -> bool {
    use crate::behavior::unloads::UNLOAD_TRANSPORT;
    let runs =
        unit.action != 0 && world.table(unit).is_some_and(|t| t.action(UNLOAD_TRANSPORT).is_some());
    assert!(!runs || unit.action != 0, "a scripted unit");
    runs
}

/// The storage a gather goal names, which must be a complex unit (00611117's cast), so that a
/// tree of id 0 is none.
fn kept(world: &World<'_>, id: u32) -> Option<u32> {
    let complex = |u: &&Unit| crate::units::is_complex(world.class_of(u), u.class);
    let storage = world.unit(id).filter(complex)?;
    assert_eq!(storage.id, id, "the unit asked for");
    assert!(Links::names(id), "an id");
    Some(id)
}

/// A gather goal: its resource and its storage, each kept while the world holds it (the goal's
/// `RepairPointers` finds the unit by id, dead or not; a goal naming one the world lacks
/// failed, [`fails`]), and its mode. A goal with neither (both -1) is kept as it is, as the
/// port's FindStorage makes one for a carrier no storage takes (`crate::behavior::citizens`).
fn gather_of(
    world: &World<'_>,
    resource: u32,
    storage: u32,
    (at, waiting): (u8, u8),
) -> Option<Target> {
    use crate::behavior::Mode;
    let found = |id: u32| world.unit(id).map(|u| u.id);
    let resource = Some(resource).filter(|id| Links::names(*id)).and_then(found);
    let storage = Some(storage).filter(|id| Links::names(*id)).and_then(|id| kept(world, id));
    let mode = if waiting != 0 {
        Mode::Waiting
    } else if at != 0 {
        Mode::Resource
    } else {
        Mode::Storage
    };
    assert!(resource.is_none_or(|id| world.unit(id).is_some()), "a resource the world holds");
    assert!(storage.is_none_or(|id| world.unit(id).is_some()), "a storage the world holds");
    Some(Target::Gather { resource, storage, mode })
}

/// A cast goal: on its target unit while the world holds it, dead or not, at the tile the goal
/// names, which a trigger's cast leaves unset ([`NO_TILE`]); else on its tile, which must be on
/// the map (a target the world lacks is left null by `RepairPointers`, 0060e952). The power is the
/// tech's `dbcalamity` position.
fn cast_of(world: &World<'_>, object: u32, words: [i32; 3]) -> Option<Target> {
    let [x, y, tech] = words;
    let position = world.rules.techs.binary_search_by_key(&tech, |t| t.id).ok()?;
    let power = u8::try_from(world.rules.techs[position].calamity).ok()?;
    world.calamity_class(power)?;
    let target = if Links::names(object) && world.unit(object).is_some() {
        let (x, y) = tile_on_map(world, [x, y]).unwrap_or(NO_TILE);
        Target::Cast { target: object, x, y, power }
    } else {
        let (x, y) = tile_on_map(world, [x, y])?;
        Target::Cast { target: NO_TARGET, x, y, power }
    };
    assert!(position < world.rules.techs.len(), "a tech of the rules");
    assert!(world.calamity_class(power).is_some(), "a power of the catalog");
    Some(target)
}

/// An explore goal (`EEUGExplore::Restore` 0060f3fd): the place (`+0x3c`, `+0x40`), the search
/// window (`+0x44`) and the two modes (`+0x48`, `+0x49`). A search still open may hold a place
/// off the grid, the last tile it looked at ([`crate::behavior::explore::on_grid`]).
/// The tiles tried are put back once the goal is the unit's (`crate::restore`).
fn explore_of(tile: [i32; 2], window: u32, flags: [u8; 2]) -> Option<Target> {
    let half = |at: i32| i16::try_from(at).ok();
    let (x, y) = crate::behavior::explore::kept((half(tile[0])?, half(tile[1])?));
    if !crate::behavior::explore::near_grid((x, y)) {
        return None;
    }
    let window = u16::try_from(window).ok().filter(|w| u32::from(*w) <= 4095)?;
    let rescout = if flags[0] != 0 { crate::behavior::explore::RESCOUT } else { 0 };
    let skip = if flags[1] != 0 { crate::behavior::explore::SKIP_SEARCH } else { 0 };
    let target = Target::Explore { x, y, window, modes: rescout | skip, tried: 0 };
    assert!(rescout & skip == 0, "two modes");
    assert!(window <= 4095, "a window a save holds");
    Some(target)
}

/// The port group and point index of a patrol goal: the group the file's id names among the
/// owner's, as [`make_groups`] made it, and the point unit's place in it.
fn patrol_of(
    world: &World<'_>,
    owner: u8,
    groups: &Groups<'_>,
    (id, point): (u32, u32),
) -> Option<(u8, u16)> {
    let saved = groups.iter().find(|g| g.word == id)?;
    let group = group_of(world, owner, &saved)?;
    let at = saved.units.iter().position(|unit| unit == point)?;
    let slot = made_as(world, &group, &saved)?;
    let at = u16::try_from(at).ok()?;
    assert!(at < group.count, "a point of the group");
    assert!(world.patrols[usize::from(slot)].live, "a live group");
    Some((slot, at))
}

/// The slot of the port's group that is a file's, `group` with the points `saved` names.
fn made_as(world: &World<'_>, group: &Group, saved: &fields::Group<'_>) -> Option<u8> {
    let same = |held: &Group, points: &[PatrolPoint]| {
        let mut file = saved.units.iter().map(|id| file_point(world, id));
        held == group && points.iter().all(|point| file.next().flatten() == Some(*point))
    };
    assert!(group.live && group.count > 0, "a group with points");
    assert_eq!(u32::from(group.count), saved.units.count(), "its points");
    world.patrols.live().find(|&(_, held, points)| same(held, points)).map(|(slot, ..)| slot)
}

/// The point of a group that the file's point unit `id` is; `None` when the world lacks it.
fn file_point(world: &World<'_>, id: u32) -> Option<PatrolPoint> {
    let unit = world.unit(id).filter(|_| Links::names(id))?;
    let point = PatrolPoint {
        tile: tile16(unit.tile())?,
        id,
        height: unit.z.to_bits(),
        ..PatrolPoint::FREE
    };
    assert!(!point.killed, "as every point is loaded");
    assert_eq!(point.id, unit.id, "the unit named");
    Some(point)
}

/// The port's form of a file's group, closed by `+0x1c`; `None` when a point is not in the world
/// or there are none.
fn group_of(world: &World<'_>, owner: u8, saved: &fields::Group<'_>) -> Option<Group> {
    let count = saved.units.count();
    assert!(crate::map::index(count) <= POINTS_MAX, "the load refuses more (`crate::load_room`)");
    if count == 0 || saved.units.iter().any(|id| file_point(world, id).is_none()) {
        return None;
    }
    let count = u16::try_from(count).expect("at most POINTS_MAX");
    let group = Group { owner, count, live: true, closed: saved.flag != 0, ..Group::EMPTY };
    assert!(group.live && group.count > 0, "a group with points");
    Some(group)
}

/// Makes a port patrol group for every file group a patrol goal of goal queue 0 names, once
/// for each owner and points (`ResolveReferences` resolves each goal's group by id); returns
/// how many it made. A group already in the world (the same owner, points and loop) is kept.
pub(crate) fn make_groups(world: &mut World<'_>, read: &fields::Chunk<'_>) -> u32 {
    let mut made = 0u32;
    for (slot, player) in (0u8..).zip(read.players.iter()) {
        let groups = player.player.groups;
        for bucket in player.player.roster.buckets.iter() {
            for record in bucket.iter() {
                let Some(saved) = record.complex_unit else { continue };
                let Some(queue) = saved.goal_queues.iter().next() else { continue };
                for goal in queue.goals.iter() {
                    let GoalFields::Patrol { first, .. } = goal.fields else { continue };
                    let Some(file) = groups.iter().find(|g| g.word == first) else { continue };
                    let Some(group) = group_of(world, slot, &file) else { continue };
                    if made_as(world, &group, &file).is_some() {
                        continue;
                    }
                    let free = world.patrols.iter().position(|g| !g.live);
                    let free = free.expect("the load refuses more (`crate::load_room`)");
                    world.patrols[free] = Group { count: 0, ..group };
                    let free = u8::try_from(free).expect("GROUPS_MAX fits a byte");
                    for (at, id) in (0u16..).zip(file.units.iter()) {
                        let point = file_point(world, id).expect("each found by `group_of`");
                        world.patrols.insert(free, at, point.tile);
                        world.patrols.points_mut(free)[usize::from(at)] = point;
                    }
                    made += 1;
                }
            }
        }
    }
    assert!(crate::map::index(made) <= crate::patrol::GROUPS_MAX, "a bounded table");
    assert!(world.patrols.iter().all(|g| g.live || g.count == 0), "free slots are empty");
    made
}

/// A tile as two halves, when both fit.
fn tile16((x, y): (u32, u32)) -> Option<(u16, u16)> {
    let tile = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
    assert_eq!(u32::from(tile.0), x, "the same column");
    assert_eq!(u32::from(tile.1), y, "the same row");
    Some(tile)
}

/// A file's tile point, when it is on the map.
fn tile_on_map(world: &World<'_>, [x, y]: [i32; 2]) -> Option<(u16, u16)> {
    let side = world.map().side();
    let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    if x >= side || y >= side {
        return None;
    }
    let tile = tile16((x, y))?;
    assert!(u32::from(tile.0) < side && u32::from(tile.1) < side, "on the map");
    Some(tile)
}

/// The map's tile nearest the point `(x, y)`, on the map or off it; `None` when it is no point.
pub(crate) fn held_tile(world: &World<'_>, x: f32, y: f32) -> Option<(u16, u16)> {
    if !(x.is_finite() && y.is_finite()) {
        return None;
    }
    let side = world.map().side();
    assert!(side > 0, "a map has tiles");
    #[allow(clippy::cast_possible_truncation, reason = "the cast saturates, then is held")]
    let held = |v: f32| u16::try_from((v as i64).clamp(0, i64::from(side) - 1)).ok();
    let tile = (held(x)?, held(y)?);
    assert!(tile_of(world, x, y).is_none_or(|on| on == tile), "a point on the map keeps its tile");
    Some(tile)
}

/// The tile holding a point given in tiles, when it is on the map.
pub(crate) fn tile_of(world: &World<'_>, x: f32, y: f32) -> Option<(u16, u16)> {
    #[allow(clippy::cast_precision_loss, reason = "a map's side is far below 2^24")]
    let side = world.map().side() as f32;
    let on = |v: f32| v.is_finite() && v >= 0.0 && v < side;
    if !(on(x) && on(y)) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
    let tile = (x as u16, y as u16);
    assert!(f32::from(tile.0) <= x && f32::from(tile.1) <= y, "the tile under the point");
    assert!(f32::from(tile.0) < side && f32::from(tile.1) < side, "on the map");
    Some(tile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    fn goal(fields: GoalFields<'static>) -> fields::Goal<'static> {
        let base =
            fields::GoalBase { word_8: 5000, flag_1c: 1, id: 0, flag_1d: 0, word_c: 0, word_10: 0 };
        fields::Goal { kind: fields.kind(), base, fields }
    }

    /// A goal past the map's edge, as a herd leaving the map has (neoee-29-end's eagle walks to
    /// (125.5, 48.5)), loads with its exact point and the nearest tile of the map.
    #[test]
    fn a_place_off_the_map_is_kept() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(2);
        let id = world.spawn(1, 1, 3.5, 3.5, None).expect("room");
        let unit = *world.unit(id).expect("there");
        let last = u16::try_from(world.map().side() - 1).expect("a map's tiles");
        let to = |x: f32, y: f32| {
            let point = [x, y, 0.0];
            let place = GoalFields::Location { point, flag: 1, float: 0.0, flags: [0; 3] };
            target_of(&world, &unit, &goal(place), None)
        };
        let beyond = f32::from(last) + 5.5;
        for (point, tile) in
            [((beyond, 3.5), (last, 3)), ((3.5, -0.5), (3, 0)), ((-9999.5, -9999.5), (0, 0))]
        {
            let Some(Target::Location { x, y, point: kept, .. }) = to(point.0, point.1) else {
                panic!("a place: {point:?}")
            };
            assert_eq!((x, y), tile, "the map's nearest tile");
            assert_eq!(kept, Point::exact(point.0, point.1, 0.0), "the point as saved");
        }
        assert_eq!(to(f32::NAN, 3.5), None, "no point at all");
    }

    /// A queued goal's target, read from the file's goal: a place keeps its exact point unless
    /// it is its tile's centre, an attack takes its living target's tile, and a target the world
    /// lacks gives none.
    #[test]
    fn queued_goals_take_their_targets() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let first = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let second = world.spawn(1, 1, 8.5, 3.5, None).unwrap();
        let unit = *world.unit(first).unwrap();
        let place = |x: f32, y: f32| GoalFields::Location {
            point: [x, y, 0.0],
            flag: 1,
            float: 0.0,
            flags: [0; 3],
        };
        let at = |fields| target_of(&world, &unit, &goal(fields), None);
        assert_eq!(at(place(9.5, 3.5)), Some(Target::location(9, 3)), "a tile's centre");
        let exact = Some(Target::Location {
            x: 9,
            y: 3,
            point: Point::exact(9.25, 3.75, 0.0),
            facing: crate::behavior::Facing::NONE,
        });
        assert_eq!(at(place(9.25, 3.75)), exact, "an exact point");
        // The middle of a tile at another height than 0 keeps it (0061512f).
        let raised =
            GoalFields::Location { point: [9.5, 3.5, 2.5], flag: 1, float: 0.0, flags: [0; 3] };
        let kept = at(raised);
        let Some(Target::Location { point, .. }) = kept else { panic!("a place: {kept:?}") };
        assert_eq!(point, Point::exact(9.5, 3.5, 2.5), "the goal's own height");
        assert_eq!(at(place(f32::NAN, 3.0)), None, "no point");
        let attack = |target| GoalFields::AttackUnit { target, group: 0, tile: [0; 2] };
        assert_eq!(at(attack(second)), Some(Target::Unit { id: second, tile: (8, 3) }));
        // A recorded tile is kept (0060b3ee); only 0, 0 takes the target's.
        let recorded = GoalFields::AttackUnit { target: second, group: 0, tile: [2, 5] };
        assert_eq!(at(recorded), Some(Target::Unit { id: second, tile: (2, 5) }));
        assert_eq!(at(attack(1 << 24 | 99)), None, "a target the world lacks");
        let own = at(attack(first));
        assert!(matches!(own, Some(Target::Unit { id, .. }) if id == first), "itself: {own:?}");
        let patrol = GoalFields::Patrol { first: 0, second: 0, flag: 0 };
        assert_eq!(at(patrol), None, "a patrol without its owner's groups");
        let unload =
            GoalFields::UnloadTransport { transport: second, tile: [1, 1], tiles: [[0; 2]; 2] };
        assert_eq!(at(unload), None, "no queued form of a transport's goal");
    }

    /// A gather keeps the ids the world holds and takes its mode from `+0x41`, then `+0x40`; a
    /// build its site and the repair flag (the last byte); an exploration its place and window.
    #[test]
    fn gathers_builds_and_explorations_queue() {
        use crate::behavior::Mode;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let worker = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let other = world.spawn(1, 1, 8.5, 3.5, None).unwrap();
        let unit = *world.unit(worker).unwrap();
        let at = |fields| target_of(&world, &unit, &goal(fields), None);
        let gather = |target, site, flag_a, flag_b| GoalFields::Gather {
            target,
            site,
            flag_a,
            point_a: [0.0; 3],
            flag_b,
            point_b: [0.0; 3],
        };
        let resource = Some(other);
        let found = at(gather(other, u32::MAX, 1, 0));
        assert_eq!(found, Some(Target::Gather { resource, storage: None, mode: Mode::Resource }));
        let found = at(gather(other, other, 1, 1));
        assert_eq!(
            found,
            Some(Target::Gather { resource, storage: resource, mode: Mode::Waiting })
        );
        let found = at(gather(u32::MAX, other, 0, 0));
        let storage = Some(other);
        assert_eq!(found, Some(Target::Gather { resource: None, storage, mode: Mode::Storage }));
        let neither = Some(Target::Gather { resource: None, storage: None, mode: Mode::Storage });
        assert_eq!(at(gather(u32::MAX, u32::MAX, 0, 0)), neither, "kept with neither");
        let build = |target, flag| GoalFields::BuildRepair { target, flags: [1, 1], word: 3, flag };
        let class = world.unit(other).unwrap().class;
        assert_eq!(at(build(other, 1)), Some(Target::build(other, true, class)));
        assert_eq!(at(build(other, 0)), Some(Target::build(other, false, class)));
        assert_eq!(at(build(1 << 24 | 77, 0)), None, "a site the world lacks");
        let explore =
            |tile, word, flags| GoalFields::Explore { points: List::EMPTY, tile, flags, word };
        let picked = Target::Explore { x: 7, y: 2, window: 10, modes: 0, tried: 0 };
        assert_eq!(at(explore([7, 2], 10, [0, 0])), Some(picked));
        let rescout = Target::Explore { x: 7, y: 2, window: 0, modes: 1, tried: 0 };
        assert_eq!(at(explore([7, 2], 0, [1, 0])), Some(rescout));
        let (x, y) = (0xfffd, 2);
        let off = Target::Explore { x, y, window: 5, modes: 2, tried: 0 };
        assert_eq!(at(explore([-3, 2], 5, [0, 1])), Some(off), "a place off the grid");
        assert_eq!(at(explore([-30_000, 2], 5, [0, 1])), None, "farther off than any search");
    }

    /// A patrol goal names its group by the id `+0x18` among its owner's and its point by the
    /// point unit: the port's group holds the points' tiles in order, closed by `+0x1c`, and the
    /// goal's point is the unit's place in it, ahead while `+0x28` is set. A group the owner
    /// lacks, or a point unit outside it, gives none; [`fails`] says which of them fail.
    #[test]
    fn patrols_take_their_groups() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let walker = world.spawn(1, 1, 6.5, 4.5, None).unwrap();
        let first = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let second = world.spawn(1, 1, 8.5, 3.5, None).unwrap();
        let mut ids = [0u8; 8];
        let units = List::encode(&[first, second], &mut ids).unwrap();
        let saved = fields::Group { word: 40, units, flag: 1 };
        let mut bytes = [0u8; 17];
        let groups = List::encode(&[saved], &mut bytes).unwrap();
        let group = group_of(&world, 1, &saved).unwrap();
        assert!(group.closed && group.count == 2, "closed by the flag");
        let points = [first, second].map(|id| file_point(&world, id).unwrap());
        assert_eq!(points.map(|p| p.tile), [(5, 6), (8, 3)], "the point units' tiles");
        world.patrols.put(3, group, &points);
        let unit = *world.unit(walker).unwrap();
        let patrol = |first, second, flag| goal(GoalFields::Patrol { first, second, flag });
        let at = |g| target_of(&world, &unit, &g, Some(&groups));
        let ahead = Target::Patrol { group: 3, point: 1, forward: true, lost: None, unset: false };
        assert_eq!(at(patrol(40, second, 1)), Some(ahead));
        let back = Target::Patrol { group: 3, point: 0, forward: false, lost: None, unset: false };
        assert_eq!(at(patrol(40, first, 0)), Some(back));
        assert_eq!(at(patrol(41, first, 0)), None, "a group the owner lacks");
        assert_eq!(at(patrol(40, walker, 0)), None, "a point outside the group");
        assert!(fails(&world, &patrol(41, first, 0), &groups), "an unknown group fails");
        assert!(fails(&world, &patrol(40, 1 << 24 | 9, 0), &groups), "a lost point fails");
        assert!(!fails(&world, &patrol(40, walker, 0), &groups), "a point found does not");
    }

    /// A file's group of a hundred point units, more than the port's groups once held, comes back
    /// whole from the original's format and the goal on its last point with it, once, whoever
    /// else patrols it.
    #[test]
    fn a_files_long_patrol_is_loaded_whole() {
        extern crate std;
        let mut fixture = Fixture::sized(32);
        fixture.make_room(128);
        // A unit class whose entries carry goals (`crate::factory`).
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(1);
        let walkers = [28.5, 30.5].map(|x| world.spawn(1, 1, x, 28.5, None).unwrap());
        let ids: std::vec::Vec<u32> = (0..100u8)
            .map(|at| (f32::from(at % 25) + 20.5, f32::from(at / 25) * 2.0 + 30.5))
            .map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap())
            .collect();
        let points = ids.iter().map(|id| file_point(&world, *id).unwrap());
        let points: std::vec::Vec<PatrolPoint> = points.collect();
        let live = Group { owner: 1, live: true, ..Group::EMPTY };
        world.patrols.put(5, live, &points);
        let patrol = |group| {
            let (forward, lost, unset) = (true, None, false);
            Target::Patrol { group, point: 99, forward, lost, unset }
        };
        for id in walkers {
            let index = world.index_of(id).unwrap();
            let goal = crate::behavior::Goal { target: patrol(5), player: true, attempts: 0 };
            let unit = world.unit_mut(index);
            // Under a unit AI, whose units alone have their goals written.
            (unit.goal, unit.action) = (goal, crate::behavior::action::IDLE);
        }
        let identity =
            crate::save_player::Identity { name: b"", color: [0.0; 3], civilization_name: b"" };
        let shown = crate::save_player::Presentation::INITIAL;
        let seats = [crate::save_players::Seat { identity, shown }; 2];
        let (mut room, mut out) = (std::vec![0; 1 << 21], std::vec![0; 1 << 21]);
        let length = world.write_players(None, (&seats, 1), &mut room, &mut out).unwrap();
        let chunk = &out[..length as usize];
        assert_eq!(crate::load_room::check(chunk), Ok(()), "room for it");
        let read = fields::read(chunk).unwrap();
        world.patrols.free(5);
        assert_eq!(make_groups(&mut world, &read), 1, "one for both walkers");
        assert_eq!(world.patrols.points(0), points, "every point, in order");
        let saved = read.players.iter().nth(1).unwrap().player.groups;
        let named = GoalFields::Patrol { first: 6, second: ids[99], flag: 1 };
        let unit = *world.unit(walkers[0]).unwrap();
        assert_eq!(target_of(&world, &unit, &goal(named), Some(&saved)), Some(patrol(0)));
    }

    /// A saved goal that names the world's first unit, whose id is 0, keeps it: an attack
    /// (0060b3ee), a build (0060cc3a), a gather's resource (00611117) and its storage, which
    /// must be a complex unit. A heal's 0 alone is no healee (00612d52), and fails nothing.
    #[test]
    fn the_unit_of_id_0_is_looked_up() {
        let mut fixture = Fixture::new();
        let tree = {
            let class = crate::classes::Class { unit_class: 0, ..fixture.classes[1] };
            fixture.classes.push(class);
            u16::try_from(fixture.classes.len() - 1).unwrap()
        };
        for class in [1, tree] {
            let mut world = fixture.world(1);
            assert_eq!(world.spawn(0, class, 8.5, 3.5, None), Ok(0), "the first unit");
            let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let unit = *world.unit(id).unwrap();
            let gather = |target, site| GoalFields::Gather {
                target,
                site,
                flag_a: 1,
                point_a: [0.0; 3],
                flag_b: 0,
                point_b: [0.0; 3],
            };
            let at = |fields| target_of(&world, &unit, &goal(fields), None);
            let lost = |fields| fails(&world, &goal(fields), &List::EMPTY);
            let attack = GoalFields::AttackUnit { target: 0, group: u32::MAX, tile: [0; 2] };
            assert_eq!(at(attack), Some(Target::Unit { id: 0, tile: (8, 3) }));
            let build = GoalFields::BuildRepair { target: 0, flags: [1, 1], word: 3, flag: 0 };
            assert_eq!(at(build), Some(Target::build(0, false, class)));
            let taken = at(gather(0, u32::MAX));
            assert!(matches!(taken, Some(Target::Gather { resource: Some(0), .. })), "{taken:?}");
            assert!(!lost(attack) && !lost(build) && !lost(gather(0, u32::MAX)), "found");
            assert_eq!(lost(gather(u32::MAX, 0)), class == tree, "a tree stores nothing");
            let heal = GoalFields::HealUnit { flag: 1, target: Some((0, 0)) };
            assert_eq!((at(heal), lost(heal)), (None, false), "no healee, and no failure");
        }
    }

    /// A goal whose target or container is a body still in the world is kept, as the lookup by id
    /// (0053b889) finds the dead too: an attack, a heal, a build and a passenger's load, onto a
    /// transport or into a garrison.
    #[test]
    fn a_goal_at_a_body_is_kept() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(2);
        let here = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let fallen = world.spawn(1, 1, 8.5, 3.5, None).unwrap();
        let index = world.index_of(fallen).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        let body = *world.unit(fallen).unwrap();
        assert!(!body.alive && !body.deleted, "a body");
        let unit = *world.unit(here).unwrap();
        let at = |fields| target_of(&world, &unit, &goal(fields), None);
        let attack = GoalFields::AttackUnit { target: fallen, group: 0, tile: [2, 5] };
        assert_eq!(at(attack), Some(Target::Unit { id: fallen, tile: (2, 5) }));
        let heal = GoalFields::HealUnit { flag: 1, target: Some((fallen, 0)) };
        assert!(matches!(at(heal), Some(Target::Heal { id, .. }) if id == fallen));
        let build = GoalFields::BuildRepair { target: fallen, flags: [0; 2], word: 0, flag: 1 };
        assert_eq!(at(build), Some(Target::build(fallen, true, body.class)));
        let container = fields::ContainerGoal {
            container: fallen,
            passengers: List::EMPTY,
            float: 2.0,
            point: [0.0; 3],
            tiles: [[8, 3], [7, 3]],
        };
        for (fields, garrison) in [
            (GoalFields::LoadTransport { container }, false),
            (GoalFields::LoadGarrison { container, words: [0; 2], flag: 1 }, true),
        ] {
            let Some(Target::Board { container, x, y, garrison: into, .. }) = at(fields) else {
                panic!("a load kept, garrison {garrison}")
            };
            assert_eq!((container, (x, y), into), (fallen, (7, 3), garrison));
        }
    }

    /// `RepairPointers` fails a goal (and so empties the queue) exactly when the original's
    /// lookup does (`ResolveReferences` 005e6024): an attack or build without its unit, a
    /// gather naming a lost unit (-1 is none), a cast without its caster, a heal naming a lost
    /// healee (0 is none), a load without its container; a location, an attack on the ground,
    /// an exploration and an unload never fail.
    #[test]
    fn a_goal_fails_when_its_lookup_does() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let here = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let lost = 1u32 << 24 | 99;
        let groups = Groups::EMPTY;
        let fails_for = |fields: GoalFields<'static>| fails(&world, &goal(fields), &groups);
        let attack = |target| GoalFields::AttackUnit { target, group: 0, tile: [0; 2] };
        assert!(!fails_for(attack(here)));
        assert!(fails_for(attack(lost)));
        let build = |target| GoalFields::BuildRepair { target, flags: [0; 2], word: 0, flag: 0 };
        assert!(!fails_for(build(here)));
        assert!(fails_for(build(u32::MAX)), "a build without a site, -1 included");
        let gather = |target, site| GoalFields::Gather {
            target,
            site,
            flag_a: 0,
            point_a: [0.0; 3],
            flag_b: 0,
            point_b: [0.0; 3],
        };
        assert!(!fails_for(gather(here, u32::MAX)), "-1 is none");
        assert!(!fails_for(gather(u32::MAX, u32::MAX)));
        assert!(fails_for(gather(lost, u32::MAX)), "a resource named and lost");
        assert!(fails_for(gather(u32::MAX, lost)), "a storage named and lost");
        let cast = |unit| GoalFields::CastCalamity { unit, object: 0, words: [0; 3] };
        assert!(!fails_for(cast(here)));
        assert!(fails_for(cast(lost)));
        assert!(fails_for(cast(u32::MAX)), "a cast without a caster, -1 included");
        let heal = |id| GoalFields::HealUnit { flag: 1, target: Some((id, 0)) };
        assert!(!fails_for(heal(0)), "0 is the constructor's none");
        assert!(!fails_for(heal(here)));
        assert!(fails_for(heal(lost)));
        let unflagged = GoalFields::HealUnit { flag: 0, target: None };
        assert!(!fails_for(unflagged), "a heal without a target looks nothing up");
        let place = GoalFields::Location { point: [1.0; 3], flag: 0, float: 0.0, flags: [0; 3] };
        assert!(!fails_for(place));
        assert!(!fails_for(GoalFields::AttackGround { point: [1.0; 3] }));
        let explore =
            GoalFields::Explore { points: List::EMPTY, tile: [3, 3], flags: [0; 2], word: 5 };
        assert!(!fails_for(explore));
        let unload =
            GoalFields::UnloadTransport { transport: lost, tile: [0; 2], tiles: [[0; 2]; 2] };
        assert!(!fails_for(unload), "an unload never fails");
    }

    /// A patrol fails without its point unit, or with a group id (not -1) its owner's groups
    /// lack (`EEUGPatrol::RepairPointers` 00615867).
    #[test]
    fn a_patrol_fails_without_its_point_or_group() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let here = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let lost = 1u32 << 24 | 99;
        let patrol = |first, second| GoalFields::Patrol { first, second, flag: 0 };
        let empty = Groups::EMPTY;
        assert!(!fails(&world, &goal(patrol(u32::MAX, here)), &empty), "no group named");
        assert!(fails(&world, &goal(patrol(u32::MAX, lost)), &empty), "its point is lost");
        assert!(fails(&world, &goal(patrol(7, here)), &empty), "group 7 is not the owner's");
    }
}

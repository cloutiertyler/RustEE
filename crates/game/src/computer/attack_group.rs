//! Making an attack group (`EECPAttackCommander::CreateAttackGroup` 00450f36), read in the
//! decompilation and the disassembly of the user's `Empire Earth.exe`
//! (`notes/computer_players.md` 5.2.15).
//!
//! The commander builds a strategy on the stack (`EECPCombatStrategy`, 0x44 bytes: favorites
//! on, the mission kind) with two criteria, kind 2 (priests, prophets and heroes) then kind 0
//! (counter picks), or one of kind 3 for mission kind 3, and a new `EECPAttackGroup` (0x6c bytes)
//! holding a copy of the task. `GatherUnits` (00456077) asks the unit selector for the classes
//! (`SelectUnits` 00494f0d with an empty pool of units at hand, `selector::select_group`), then
//! makes the sub-groups (`FUN_00455251`): unless the task's kind is 1, 7 or 10 to 12, the task's
//! player must have a region to attack (`FUN_0047d258`, `attack_regions::list`), else no
//! sub-group is made; otherwise `AttackGroupCreatePersonnelRequests` (00454c70) sorts the classes
//! by sub-group type (`FUN_00455986`: land 0, sea 1, air 2, the transports 3 and 4, helicopters 5,
//! submarines 6 and the storms 7 and 8, as the map's keys order them) and makes each sub-group empty, with a personnel request (slot 2, 00459980) of one slot per class
//! (`FUN_00481caa`), lapsing in ten minutes (five with the combat manager's `+0x61`, an enemy
//! team winning by wonders). The request is filled at once (`FUN_004825ba` → `FUN_0048260c`):
//! its slots from the back, each from the personnel's pool of the class when it holds one, else
//! ordered from the unit manager, one unit (`FUN_0048fb70(class, 1)`), and marked. A group whose
//! sub-group vector is empty is deleted (`FUN_004518a2`), so it is never made.
//!
//! The pool is `computer::personnel`'s; a unit the personnel gains later is offered to the
//! open slots then (`FUN_00482aba`), the oldest request first. The air's is
//! taken in as its state 0 is entered (slot 124, 00442b2b, which runs slot 85), the others' as
//! they rally. A request of more than [`groups::SLOTS_MAX`] slots, past what any group is asked
//! to hold, stops the game **[port: the original has no bound]**. When the task's tile is off
//! the map (`IsPointOnMap_0044e547` fails), `FUN_00455251` assigns it a fresh empty location
//! (004552c4..004552e2): nothing is taken from the regions, which only gate the group.

use super::groups::store::List;
use super::groups::{self, Emptied, Group, Head, Mission, SLOTS_MAX, Slot, SubGroup};
use super::intelligence::{MOVEMENTS, SEA};
use super::location_object::LocationObject;
use super::selector::{Given, Strategy};
use super::{Computer, Computers};
use crate::world::World;

/// A request lapses ten minutes after it is made (`FUN_00482f68`), five with an enemy team
/// winning by wonders (`FUN_00459980`).
pub(super) const EXPIRY_MS: u32 = 600_000;
pub(super) const EXPIRY_WINNING_MS: u32 = 300_000;
/// The task kinds whose groups are made without asking for the target's regions
/// (`FUN_00455251`): 1, 7, 10, 11 and 12.
const REGIONLESS_KINDS: [u8; 5] = [1, 7, 10, 11, 12];
const _: () = assert!(EXPIRY_WINNING_MS < EXPIRY_MS, "a winning enemy hurries the request");

/// The task a group is made for (`EECPAGTask`, built by 00441fb3): the task's player (`+0x20`),
/// its point (the location's tile, (0, 0) for the constructor's empty one, which the launcher
/// and the strategies' callers hand over: they name only the player), its kind (`+0x28`,
/// which decides whether regions are asked for), mode (`+0x2c`), active byte (`+0x30`) and
/// target unit (the location's `+0xc`), and the object its location names (the location's
/// `+0xc`, `computer::location_object`): a town's defence names the town, a scenario's attack
/// on a place its continent, which the group's making reads ([`located`]). An active task is
/// handed to each sub-group as it is made (slots 60 and 5).
#[derive(Clone, Copy, Debug)]
pub(super) struct Task {
    pub enemy: u8,
    pub point: (u16, u16),
    pub kind: u8,
    pub mode: u8,
    pub active: bool,
    pub target: Option<u32>,
    pub object: LocationObject,
}

impl Task {
    /// An inactive task of `kind` naming `enemy` at `point`.
    pub(super) const fn inactive(enemy: u8, point: (u16, u16), kind: u8) -> Self {
        let object = LocationObject::None;
        let task = Self { enemy, point, kind, mode: 0, active: false, target: None, object };
        assert!(!task.active, "inactive");
        assert!(task.target.is_none(), "at no unit");
        task
    }

    /// An active task of `(kind, mode)` at `point`, after `target` when given.
    pub(super) const fn active(
        enemy: u8,
        (kind, mode): (u8, u8),
        point: (u16, u16),
        target: Option<u32>,
    ) -> Self {
        let object = LocationObject::None;
        let task = Self { enemy, point, kind, mode, active: true, target, object };
        assert!(task.active, "active");
        assert!(task.kind != 0, "a kind to take");
        task
    }
}

/// The post a strategy's mission gives each sub-group (`FUN_00454c70`, `+0x1d8`): 2 (a region)
/// for mission kinds 0 and 4, 1 (an area) for 1 and 5, none otherwise.
fn post_of(mission: u8) -> u8 {
    let post = match mission {
        0 | 4 => groups::POST_REGION,
        1 | 5 => groups::POST_AREA,
        _ => groups::POST_NONE,
    };
    assert!(post <= groups::POST_REGION, "never a town's");
    assert!(post == groups::POST_NONE || matches!(mission, 0 | 1 | 4 | 5), "the four kinds");
    post
}

/// Whether a sub-group of `type_` takes `task` as it is made (slot 60): land (`0045eb9b`) and
/// air any active task; the sea (`0044f0e8`) an active one unless it is a kind 1 whose location
/// is in no water area.
fn accepts(world: &World<'_>, type_: usize, task: &Task) -> bool {
    let accepted = task.active
        && (type_ != SEA || task.kind != groups::KIND_DEFEND || {
            let (x, y) = task.point;
            let area = world.record_at((i32::from(x), i32::from(y)));
            world.continents().area(area).is_some_and(|a| a.kind == crate::continents::WATER)
        });
    assert!(type_ < MOVEMENTS, "one of three");
    assert!(!accepted || task.active, "only an active task");
    accepted
}

/// The task the sub-groups are handed (`FUN_00454c70` at 00454cbb..00454d26, disassembled):
/// unless its kind is 1, 7 or 10 to 12, a task whose location holds a tile or an area becomes
/// kind 2, active, its tile drawn from the area first when it is (0, 0)
/// (`EECPILocation::MoveTileToArea` 0047c63c: the area's random point). The group keeps the
/// location as given.
fn located(world: &mut World<'_>, task: Task) -> Task {
    let named = task.object != LocationObject::None;
    if REGIONLESS_KINDS.contains(&task.kind) || (task.point == (0, 0) && !named) {
        return task;
    }
    let mut taken = Task { kind: groups::KIND_REGION, active: true, ..task };
    if task.point == (0, 0)
        && let Some((x, y)) = super::location_object::random_point(world, task.object)
    {
        taken.point = (u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0));
    }
    assert!(taken.active, "an active task");
    assert!(taken.kind == groups::KIND_REGION, "kind 2");
    taken
}

/// The places of the transports' sub-groups a selection makes (types 3 and 4, `EECPASGSeaTransport`
/// 0044f741 and `EECPASGAirTransport` 00444d19): the first two of the transports' places, free in
/// a new group.
const SEA_FERRY: usize = groups::FERRIES;
const AIR_FERRY: usize = groups::FERRIES + 1;
const _: () = assert!(groups::FERRIES_MAX >= 2, "a place for each");
/// The order `FUN_00454c70` makes the sub-groups in, its map's keys ascending: land 0, sea 1,
/// air 2, the sea's transports 3, the air's 4, the helicopters 5, the submarines 6, the hurricanes
/// 7 (a sea sub-group, 00455130) and the Anti Matter Storms 8 (a helicopters', 00455119).
const MADE: [usize; 9] = [
    groups::OWN[0],
    groups::OWN[1],
    groups::OWN[2],
    SEA_FERRY,
    AIR_FERRY,
    groups::HELICOPTER,
    groups::SUBMARINE,
    groups::HURRICANE,
    groups::STORM,
];
const _: () = assert!(groups::OWN[3] == groups::HELICOPTER, "the helicopters after the air");

/// Which of [`MADE`] the sub-group a selected class goes to is (`FUN_00455986`,
/// [`super::claim::sub_group_type`]): a transport's is its kind's transports'.
fn sub_rank(world: &World<'_>, class: u16) -> Option<usize> {
    let kind = world.class(class)?;
    let place = match super::claim::sub_group_type(kind, class) {
        3 => Some(SEA_FERRY),
        4 => Some(AIR_FERRY),
        type_ => groups::place_of(type_),
    };
    let rank = place.and_then(|place| MADE.iter().position(|made| *made == place));
    assert_eq!(rank.is_some(), place.is_some(), "every place made");
    assert!(place.is_none() || kind.present, "a class of the rules");
    rank
}

/// The units at hand a selection names, by the rank in [`MADE`] of their sub-group
/// (`FUN_00454c70` walks the list from the back into each type's vector and `FUN_00481caa` that
/// from the back into slots, so they keep the selection's order), into `units`, and how many each
/// takes.
fn at_hand(
    world: &mut World<'_>,
    player: u8,
    selection: &super::selector::Selection,
    units: &mut [[u32; SLOTS_MAX]; MADE.len()],
) -> [usize; MADE.len()] {
    let mut taken = [0usize; MADE.len()];
    for id in selection.units.all() {
        let Some(unit) = world.unit(*id).filter(|u| u.owner == player) else { continue };
        let Some(rank) = sub_rank(world, unit.class) else { continue };
        // A unit given that is also one of those reused has one place: the second slot of the
        // original's is never filled, the unit's reference being the first's.
        if units[rank][..taken[rank]].contains(id) {
            continue;
        }
        assert!(taken[rank] < SLOTS_MAX, "room for every unit at hand");
        units[rank][taken[rank]] = *id;
        taken[rank] += 1;
    }
    assert!(taken.iter().all(|t| *t <= SLOTS_MAX), "bounded sub-groups");
    assert!(taken.iter().sum::<usize>() <= selection.units.all().len(), "of those named");
    taken
}

/// The hand-over of `units`, in the selection's order, to a new request (`FUN_00482f68`). The
/// type's vector it is given holds them the other way about (`FUN_00454c70` pushes them from the
/// selection's last). Each leaves the group that held it from the vector's last (`FUN_00472037`,
/// not given back), so from the first of `units`; `FUN_00481caa` pushes their slots from its last
/// too (`FUN_00484135` inserts at the end), so the slots stand as `units` do. The fill
/// (`FUN_0048260c`) then walks the slots from the back, so `units` from the last (NeoEE, computer
/// game 20005, tick 3221: 05000038 and 05000035 leave in that order and are placed in the other):
/// one the personnel's pool holds has its entry erased and nothing more (`FUN_00441869`, so an
/// area group keeps it until the rally); any other is taken where it stands (`FUN_0048375a`, then
/// `FUN_0048166a`) and looked at by the area groups (`FUN_00482425`), as a unit taken in play is.
/// `sub` has its classes' slots by now, still open, one of which a unit pooled twice fills too
/// ([`World::take_at_hand`]).
fn take_at_hand(world: &mut World<'_>, player: u8, sub: &mut SubGroup, units: &[u32]) {
    let classes = sub.slots.len();
    assert!(sub.held_count() == 0 && units.len() <= SLOTS_MAX, "a new request");
    for id in units {
        groups::drop_member(world, player, *id);
    }
    for id in units {
        sub.slots.push(Slot::filled(*id));
    }
    for id in units.iter().rev() {
        world.take_at_hand(player, sub, *id);
    }
    assert_eq!(sub.slots.len(), classes + units.len(), "each in its slot");
    let given = sub.slots.iter().skip(classes).map(|s| s.unit);
    assert!(given.eq(units.iter().copied()), "in the slots' order");
}

/// The town and area a new request's units are ordered at (`RequestUnits`' third and fourth
/// words), from its strategy's: slot 2 (`SetGoalLocation` 00459980, the sea's and air's
/// 00444d9c) looks the town up (`FindTownById_0055706e`); found, the request is made at its
/// centre (`FUN_00483038`: `+0x18`, `+0x1c`, and no area) and the fill asks our own town nearest
/// that point (`FUN_00481c6b` → `FindNearestOwnTown_0055691a`), else it keeps the area alone
/// (`FUN_00482f68`, `+0x28`). 0 for none. The request keeps them, and the centre as its tile
/// (`+0x18`; `Head::home`).
fn request_place(world: &World<'_>, player: u8, (town, area): (u32, u16)) -> Asked {
    let mut towns = [super::towns::Town::default(); super::towns::TOWNS_MAX];
    let count = super::towns::towns(world, player, &mut towns);
    let found = towns[..count].iter().find(|t| town != 0 && t.id == town);
    let place = found.map_or((0, area, (0, 0)), |found| {
        #[allow(clippy::cast_possible_truncation, reason = "a listed town's centre is whole")]
        let centre = (found.centre.0 as i32, found.centre.1 as i32);
        // A point at the corner names no place: the town given stays.
        let nearest = super::towns::nearest_own_town_id(world, player, centre);
        let home = if centre == (0, 0) { town } else { nearest };
        let tile = (u16::try_from(centre.0).unwrap_or(0), u16::try_from(centre.1).unwrap_or(0));
        (home, 0, tile)
    });
    assert!(place.0 == 0 || place.1 == 0, "a town or an area");
    assert!(town != 0 || place == (0, area, (0, 0)), "only a town named is looked up");
    place
}

/// Where a request asks its units: its town (`+0x2c`), its area (`+0x28`) and its tile
/// (`+0x18`).
type Asked = (u32, u16, (u16, u16));

/// Whether `player` has a region of `enemy`'s to attack. Apart from its caller, whose stack the
/// list would stay on while the group is made.
#[inline(never)]
fn has_region(world: &mut World<'_>, player: u8, enemy: u8) -> bool {
    #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
    let mut regions =
        [super::attack_regions::Region::default(); super::attack_regions::ENTRIES_MAX];
    let count = super::attack_regions::list(world, player, enemy, &mut regions);
    assert!(player != 0, "the world attacks nobody");
    assert!(usize::from(enemy) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    count != 0
}

/// Puts a new sub-group of `head` and `slots` in its group, at its type's place.
#[inline(never)]
fn join(world: &mut World<'_>, at: groups::store::At, head: Head, slots: &List<Slot, SLOTS_MAX>) {
    let mut sub = SubGroup::EMPTY;
    sub.head = head;
    for slot in slots {
        assert!(sub.slots.push(*slot), "as long a list");
    }
    assert!(sub.members.is_empty(), "nobody has joined");
    assert!(at.0 != 0, "a computer player's");
    world.groups.put(at, &sub);
}

impl Computers<'_> {
    /// `CreateAttackGroup` (00450f36) with mission kind 0 (an attack) or 1 (a defence or raid):
    /// a strategy with the favorites on and criteria of kinds 2 then 0, made into a group as
    /// [`Self::create_group_from_strategy`] makes it.
    pub(super) fn create_attack_group(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        task: Task,
        mission: u8,
    ) -> Option<usize> {
        assert!(mission <= 1, "the missions the callers pass");
        let made =
            self.create_group_from_strategy(computer, world, task, Strategy::of_mission(mission));
        assert!(made.is_none_or(|slot| slot < groups::GROUPS_MAX), "a slot");
        made
    }

    /// `CreateGroupFromStrategy` (0045106c), and the body `CreateAttackGroup` shares with it: the
    /// selection, then a group in a free slot whose sub-groups wait on their requests, made in
    /// the order of their types. Each takes the strategy's post (`+0x1d8`) and, when the task is
    /// active and its slot 60 accepts it, the task (slot 5, which draws its aggressiveness); an
    /// inactive task leaves the sub-group without one, as the port's groups start
    /// (`groups::take_task`). `None` when the selection gives nothing, the task's player has no
    /// region to attack, or every slot is taken (the port keeps [`groups::GROUPS_MAX`]
    /// **[port]**). A group of mission kind 1 or 5 is the port's defence (`Mission::Defend`), any
    /// other an attack.
    pub(super) fn create_group_from_strategy(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        task: Task,
        strategy: Strategy,
    ) -> Option<usize> {
        let made = self.create_group_with(computer, world, task, (strategy, &[]));
        assert!(made.is_none_or(|slot| slot < groups::GROUPS_MAX), "a slot");
        assert!(computer.player != 0, "a computer player's");
        made
    }

    /// [`Self::create_group_from_strategy`] with `units` chosen already (its third argument),
    /// which go into the group before any other: a scenario effect's (`computer::scenario_ai`).
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    pub(super) fn create_group_with(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        mut task: Task,
        (strategy, units): (Strategy, &[u32]),
    ) -> Option<usize> {
        let player = computer.player;
        let now = world.now_milliseconds();
        let wonder = task.target.filter(|_| task.active);
        let selection = self.select_group(
            world,
            computer,
            (task.enemy, wonder),
            (strategy, now),
            &Given { units, point: task.point },
        );
        self.improve_selected(computer, world, &selection);
        if !REGIONLESS_KINDS.contains(&task.kind) {
            if !has_region(world, player, task.enemy) {
                return None;
            }
            // A location off the map is emptied (`IsPointOnMap_0044e547`, then 0047c4e8).
            let (x, y) = task.point;
            if world.map().tile(u32::from(x), u32::from(y)).is_none() {
                (task.point, task.target, task.object) = ((0, 0), None, LocationObject::None);
            }
        }
        let slot = groups::free_slot(world, player);
        let task = located(world, task);
        let made_at = request_place(world, player, (strategy.town, strategy.area));
        let made =
            self.begin_group(computer, world, (slot, &task, made_at), (&strategy, &selection));
        assert!(made.is_none_or(|made| made >= slot), "in the slot found, or behind it");
        assert!(computer.player == player, "still the one");
        made
    }

    /// The group `selection` names, in the free `slot`, under `task` as its sub-groups are handed
    /// it, its units ordered at `made_at`. Apart from the maker, so that its lists are not on the
    /// stack while the selection is worked out.
    #[inline(never)]
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn begin_group(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (slot, task, made_at): (usize, &Task, Asked),
        (strategy, selection): (&Strategy, &super::selector::Selection),
    ) -> Option<usize> {
        let (player, now) = (computer.player, world.now_milliseconds());
        // The classes by sub-group type, in the selection's order (`FUN_00454c70` walks the list
        // from the back into each type's vector, and `FUN_00481caa` from the back into slots).
        let mut wanted = [[0u16; SLOTS_MAX]; MADE.len()];
        let mut counts = [0usize; MADE.len()];
        for (class, count) in &selection.classes[..selection.count] {
            let Some(rank) = sub_rank(world, *class) else { continue };
            let (from, count) = (counts[rank], crate::map::index(*count));
            let to = from + count;
            assert!(to <= SLOTS_MAX, "room for every class asked for");
            wanted[rank][from..to].fill(*class);
            counts[rank] = to;
        }
        let mut units = [[0u32; SLOTS_MAX]; MADE.len()];
        let taken = at_hand(world, player, selection, &mut units);
        if counts.iter().all(|c| *c == 0) && taken.iter().all(|t| *t == 0) {
            return None;
        }
        let winning = world.combat.wonders.flags[usize::from(player)].winning;
        let expiry = now.saturating_add(if winning { EXPIRY_WINNING_MS } else { EXPIRY_MS });
        let mission =
            if matches!(strategy.mission, 1 | 5) { Mission::Defend } else { Mission::Attack };
        let group = Group {
            mission: Some(mission),
            enemy: task.enemy,
            point: task.point,
            ..Group::default()
        };
        // The slot is held while the units at hand are taken, so an area group one of them
        // joins (`take_at_hand`) is made in another **[port: the original's are objects apart]**.
        // The original lists this group only once it is whole (0045102e), so it goes behind such
        // an area group (`groups::to_back`).
        world.groups.begin(player, slot, Group { mission: Some(mission), ..Group::default() });
        // Its sub-groups join it when all are made, so nothing done meanwhile finds them there.
        // A new one is its fields and its request's slots, which are kept apart until then.
        let mut heads = [None::<Head>; MADE.len()];
        let mut slots = [const { List::<Slot, SLOTS_MAX>::blank(Slot::OPEN) }; MADE.len()];
        let mut occupied = false;
        for rank in 0..MADE.len() {
            if counts[rank] + taken[rank] == 0 {
                continue;
            }
            let order = (&units[rank][..taken[rank]], &wanted[rank][..counts[rank]]);
            let given = (task, strategy.mission, expiry, made_at);
            let head = self.make_sub(computer, world, (rank, order), given, &mut slots[rank]);
            occupied |= !slots[rank].is_empty();
            heads[rank] = Some(head);
        }
        if !occupied {
            world.groups.begin(player, slot, Group::default());
            return None;
        }
        world.groups.begin(player, slot, group);
        for (rank, place) in MADE.into_iter().enumerate() {
            if let Some(head) = heads[rank] {
                join(world, (player, slot, place), head, &slots[rank]);
            }
        }
        assert!(slot < groups::GROUPS_MAX, "a slot");
        // With no room at all only the units at hand go, and no class is asked for.
        let named = selection.count > 0 || !selection.units.all().is_empty();
        assert!(named, "classes asked for, or units at hand");
        Some(groups::to_back(world, player, slot))
    }

    /// One sub-group of a new group, the one of `rank` in [`MADE`], of the units at hand and the
    /// classes asked for, under the group's task and its strategy's mission, with its request's
    /// expiry and the place it orders at. Its fields, and its request's slots into `slots`: a
    /// new one has no members and has listed nobody. Apart from the maker, so that a tick's stack
    /// holds one whole sub-group and not nine.
    #[inline(never)]
    fn make_sub(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (rank, (units, classes)): (usize, (&[u32], &[u16])),
        (task, mission, expiry, made_at): (&Task, u8, u32, Asked),
        slots: &mut List<Slot, SLOTS_MAX>,
    ) -> Head {
        let player = computer.player;
        let place = MADE[rank];
        // A transports' sub-group carries nobody: it takes its units in and disbands
        // (`computer::transport_group`), handing them back to the personnel.
        let carrier = match place {
            SEA_FERRY => super::transport_group::BY_SEA,
            AIR_FERRY => super::transport_group::BY_AIR,
            _ => 0,
        };
        let type_ = groups::type_of(place, carrier);
        let mut sub = SubGroup::EMPTY;
        (sub.carrier, sub.requested) = (carrier, true);
        // The constructor (00459478) numbers it before its request takes the units at hand, which
        // may make area groups with sub-groups of their own (`take_at_hand`).
        sub.id = world.personnel[usize::from(player)].next_sub_group();
        // `FUN_00481caa` pushes the classes' slots and then those of the units at hand, each
        // from its vector's last, which is the selection's first: the classes first, in order,
        // and the units after them, which the fill comes to first.
        for class in classes {
            assert!(sub.slots.push(Slot::of_class(*class)), "room for each class");
        }
        take_at_hand(world, player, &mut sub, units);
        sub.expiry_ms = expiry;
        sub.sequence = world.personnel[usize::from(player)].next_request();
        (sub.home, sub.asked_area, sub.asked_at) = made_at;
        let place = (super::build::town_word(made_at.0), made_at.1);
        self.order_open_slots(computer, world, &mut sub, place);
        // The transports' are posted and given the task like the others (00455251): the sea's
        // slot 60 is the sea's (0044f0e8), the air's the base's, the active byte.
        groups::take_task(world, &mut sub, Mission::Attack, task.point, type_);
        sub.post = post_of(mission);
        if accepts(world, type_, task) {
            let given = (task.point, task.target, task.enemy);
            groups::take_given_task(world, &mut sub, type_, (task.kind, task.mode), given);
            sub.object = task.object;
        }
        assert!(sub.id != 0, "numbered");
        assert!(sub.members.is_empty(), "nobody has joined");
        assert!(sub.enemy_count == 0 && sub.structure_count == 0, "nobody listed");
        for slot in &sub.slots {
            assert!(slots.push(*slot), "as long a list");
        }
        assert_eq!(sub.slots.left_out(), 0, "room for each");
        sub.head
    }

    /// The request's first fill (`FUN_0048260c`): its slots from the back, each taking the
    /// personnel pool's first unit of its class (`computer::personnel`), else, not yet marked,
    /// ordering one unit from the unit manager and marked.
    /// The units ordered are made at `place`, the request's town and area ([`request_place`]).
    pub(super) fn order_open_slots(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        sub: &mut SubGroup,
        place: (u16, u16),
    ) {
        let player = computer.player;
        for at in (0..sub.slots.len()).rev() {
            let Slot { unit, class, ordered } = sub.slots[at];
            if unit != 0 {
                continue;
            }
            if let Some(id) = world.take_from_personnel(player, class) {
                sub.slots[at] = Slot::filled(id);
            } else if !ordered {
                self.request_units_at(computer, world, (class, 1), place);
                sub.slots[at].ordered = true;
            }
        }
        assert!(sub.slots.iter().all(|s| s.unit != 0 || s.ordered), "every open slot ordered");
        assert!(sub.requested, "a request");
    }

    /// The personnel's lapse of `player`'s requests (`FUN_0048294d`, at its 30 s update), oldest
    /// first: a request past its expiry closes its open slots from the back (`CloseUnfilledSlots`
    /// 0048199a, `computer::cancel`), each taking one unit of its class off the unit manager,
    /// ordered or not, for the request's town and area (`+0x2c`, `+0x28`; `Head::home`).
    pub(super) fn lapse_requests(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        let player = computer.player;
        // The personnel's list (`+0x14`), in the order the requests were made.
        let (requests, count) = super::personnel::requests_in_order(world, player);
        for (slot, at) in requests[..count].iter().copied() {
            let mut sub = world.groups.sub((player, slot, at));
            self.lapse_explorers(computer, world, Some(sub.sequence), now);
            // One full already stays as it is, its share 1.0 without this.
            let whole = sub.open_count() == 0 && !sub.slots.is_empty() && sub.surplus == 0;
            if whole || now < sub.expiry_ms || sub.emptied == Emptied::Struck {
                continue;
            }
            self.close_open_slots(computer, world, &sub);
            sub.slots.retain(|s| s.unit != 0);
            // Its share is 1.0 (00481b09), whatever it counts; with no slot left it is struck off
            // the list.
            if sub.slots.is_empty() {
                sub.emptied = Emptied::Struck;
            } else if sub.surplus > 0 {
                sub.emptied = Emptied::Closed;
            }
            // One left with no slot disbands at its sub-group's next update (condition 1021).
            world.groups.put((player, slot, at), &sub);
        }
        self.lapse_explorers(computer, world, None, now);
        let mut left = world.groups.views(player);
        assert!(
            left.all(|(_, s)| s.open_count() == 0 || now < s.expiry_ms),
            "every lapsed slot closed"
        );
        assert!(player != 0, "the world has no personnel");
    }

    /// `CloseUnfilledSlots` (0048199a) of the request `sub` holds: its open slots from the back,
    /// each cancelled for the request's town and area. The caller drops the slots.
    pub(super) fn close_open_slots(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        sub: &SubGroup,
    ) {
        assert!(sub.requested || sub.open_count() == 0, "a request's slots");
        let place = (sub.home, sub.asked_area);
        for slot in sub.slots.iter().rev().filter(|s| s.unit == 0 && s.class != 0) {
            self.close_unfilled_slot_in(computer, world, (slot.class, place));
        }
        assert!(computer.player != 0, "the world asks for nothing");
    }

    /// [`Self::lapse_requests`] for the explorers' requests made before `sequence` (every one
    /// left with none): an open slot past its time is closed in the area it was asked in, the
    /// largest water for a ship (`FUN_0047ac74`).
    fn lapse_explorers(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        sequence: Option<u16>,
        now: u32,
    ) {
        let player = computer.player;
        for _ in 0..super::personnel::EXPLORE_REQUESTS_MAX {
            let pool = &mut world.personnel[usize::from(player)];
            let Some(class) = pool.lapse_explorer(sequence, now) else { break };
            let area = super::explore::request_area(world, class);
            self.close_unfilled_slot_in(computer, world, (class, (0, area)));
        }
        // Nothing is said of the units in training: a lost producer's leave the count with no
        // floor (`World::note_lost_producer`), and only a cancel holds it at 0 again.
        assert!(player != 0, "the world has no personnel");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{EXPIRY_MS, Given, LocationObject, Strategy, Task, accepts};
    use crate::computer::groups::Head;
    use crate::computer::groups::{GATHER, SubGroup};
    use crate::computer::intelligence::LAND;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Request, Roster};
    use crate::world::tests::Fixture;

    /// `FUN_00454c70`'s task (00454cbb..00454d26): the launcher's empty task and the kinds 1,
    /// 7 and 10 to 12 pass as given; a task with a place becomes kind 2, active; one with an
    /// area and the tile (0, 0) draws its tile from the area first (`MoveTileToArea` 0047c63c).
    #[test]
    fn a_task_with_a_place_is_taken_as_a_region() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(5);
        let area = world.area_at((20, 20));
        assert_ne!(area, 0, "land");
        let before = world.random_state();
        let empty = super::located(&mut world, Task::inactive(2, (0, 0), 0));
        assert_eq!((empty.kind, empty.active, empty.point), (0, false, (0, 0)), "as given");
        let defend = super::located(&mut world, Task::inactive(2, (9, 9), 1));
        assert_eq!((defend.kind, defend.active), (1, false), "kind 1 as given");
        let placed = super::located(&mut world, Task::inactive(2, (9, 9), 0));
        assert_eq!((placed.kind, placed.active, placed.point), (2, true, (9, 9)), "a region");
        assert_eq!(world.random_state(), before, "nothing drawn");
        let object = LocationObject::Area { id: area };
        let corner = Task { object, ..Task::active(2, (2, 0), (0, 0), None) };
        let drawn = super::located(&mut world, corner);
        assert_ne!(world.random_state(), before, "the area's random point drawn");
        let (x, y) = drawn.point;
        assert_eq!(world.area_at((u32::from(x), u32::from(y))), area, "in the area");
    }

    /// A slot taken out of the request closes the gap: the classes after it and their ordered
    /// marks move up one, the marks before it stay.
    #[test]
    fn a_taken_slot_moves_the_rest_up() {
        let mut sub = SubGroup::asking(Head::EMPTY, &[], &[5, 6, 7, 8]);
        sub.slots[2].ordered = false;
        let marks =
            |sub: &SubGroup| sub.slots.iter().map(|s| s.ordered).collect::<std::vec::Vec<_>>();
        sub.slots.remove(1);
        assert_eq!(
            (sub.open_list(), marks(&sub)),
            (std::vec![5, 7, 8], std::vec![true, false, true])
        );
        sub.slots.remove(2);
        assert_eq!(
            (sub.open_list(), marks(&sub)),
            (std::vec![5, 7], std::vec![true, false]),
            "the last"
        );
    }

    /// A request past its expiry closes its open slots at the personnel's update, taking the
    /// units ordered for them off the unit manager's requests; one not yet due is left alone,
    /// and the sub-group gathering with nobody disbands at its next update.
    #[test]
    fn lapsed_requests_close_their_slots_and_cancel_their_orders() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.requests[0] =
            Request { class: 3, count: 3, building: false, spot: (0, 0), list: 0 };
        computer.request_count = 1;
        let mut sub = SubGroup::asking(Head::EMPTY, &[], &[3, 3]);
        (sub.expiry_ms, sub.state) = (EXPIRY_MS, GATHER);
        world.groups.group_mut(1, 0).mission = Some(crate::computer::groups::Mission::Attack);
        world.groups.put((1, 0, LAND), &sub);
        // A lost producer took its queue off the units in training past 0 (00490866 has no
        // floor): with no request due nothing is cancelled, and the count is left as it is.
        computer.in_training = -3;
        computers.lapse_requests(&mut computer, &mut world, EXPIRY_MS - 1);
        assert_eq!(world.groups.view((1, 0, LAND)).open_count(), 2, "not yet due");
        assert_eq!(computer.in_training, -3, "held at 0 by a cancel alone");
        computers.lapse_requests(&mut computer, &mut world, EXPIRY_MS);
        let sub = world.groups.sub((1, 0, LAND));
        assert!(sub.slots.is_empty(), "closed");
        assert_eq!((computer.request_count, computer.requests[0].count), (1, 1), "two cancelled");
        assert_eq!(computer.in_training, 0, "held at 0 by the cancels");
        assert!(sub.occupied(), "it stands until its update disbands it (condition 1021)");
        // The close leaves its share at 1.0 (00481b09), and it is off the personnel's list
        // (0048294d), so no later erase by class works the share out again.
        assert_eq!(crate::computer::personnel::remove_empty_slots(&mut world, 1, 3, 1), 0);
        let sub = world.groups.sub((1, 0, LAND));
        assert!(crate::computer::groups::request_filled(&sub.view()), "a share of 1.0");
    }

    /// A lapse closes the open slots of a request whose count a load left too high
    /// (`Head::surplus`) and leaves its share at 1.0 (00481b09), though the count is over the
    /// slots: it is full until the slots change again.
    #[test]
    fn a_lapsed_request_that_counts_too_many_is_full() {
        use crate::computer::groups::{Emptied, request_filled};
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let ids = [6.5, 7.5].map(|x| world.spawn(1, 1, x, 7.5, None).unwrap());
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let head = Head { surplus: 1, expiry_ms: EXPIRY_MS, state: GATHER, ..Head::EMPTY };
        world.groups.group_mut(1, 0).mission = Some(crate::computer::groups::Mission::Attack);
        world.groups.put((1, 0, LAND), &SubGroup::asking(head, &ids, &[3, 3]));
        assert!(!request_filled(&world.groups.view((1, 0, LAND))), "three counted of four");
        computers.lapse_requests(&mut computer, &mut world, EXPIRY_MS);
        let sub = world.groups.sub((1, 0, LAND));
        assert_eq!((sub.slots.len(), sub.emptied), (2, Emptied::Closed), "closed");
        assert!(request_filled(&sub.view()), "a share of 1.0");
        world.groups.edit((1, 0, LAND), |sub| {
            crate::computer::personnel::release_held(sub, ids[0]);
        });
        let sub = world.groups.sub((1, 0, LAND));
        assert!(!request_filled(&sub.view()), "two counted of the one left");
    }

    /// The lapse cancels where the request asked its units (0048199a pushes `+0x2c` and `+0x28`):
    /// of the units filed for its town, one a slot comes off and leaves the units in training.
    #[test]
    fn a_lapsed_request_cancels_the_units_of_its_own_town() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.requests[0] =
            Request { class: 3, count: 3, building: false, spot: (7, 0), list: 0 };
        (computer.request_count, computer.in_training) = (1, 3);
        let mut sub = SubGroup::asking(Head::EMPTY, &[], &[3, 3]);
        (sub.expiry_ms, sub.state, sub.home) = (EXPIRY_MS, GATHER, 7);
        world.groups.group_mut(1, 0).mission = Some(crate::computer::groups::Mission::Attack);
        world.groups.put((1, 0, LAND), &sub);
        computers.lapse_requests(&mut computer, &mut world, EXPIRY_MS);
        assert_eq!((computer.request_count, computer.requests[0].count), (1, 1), "two taken off");
        assert_eq!(computer.in_training, 1, "and out of training");
    }

    /// `CreateAttackGroup` against player 2 (a town centre and three fighters): the group asks
    /// for exactly what the selection gives on the same game (the same draws, in the same
    /// order), its land slots filled by the two fighters in the pool and the rest ordered from
    /// the unit manager, one unit a slot, lapsing in ten minutes. Without a building or unit of
    /// player 2's to attack, no group is made, though the selection's draws are. A task whose
    /// point is off the map has its location emptied.
    #[test]
    fn an_attack_group_asks_for_what_the_selector_chose() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[11] = Attribute { first: 80, second: 110, third: 200.0 };
        attributes[12] = Attribute { first: 100, second: 0, third: 0.0 };
        attributes[13] = Attribute { first: 200, second: 200, third: 0.0 };
        attributes[53] = Attribute { first: 0, second: 0, third: 0.8 };
        let fixture = || {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
            fixture
        };
        let populate = |world: &mut crate::world::World<'_>, enemy_units: bool| {
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            world.sees_all = 1 << 1;
            if enemy_units {
                world.spawn(2, 4, 24.5, 24.5, None).unwrap();
                for x in [20.5, 21.5, 22.5] {
                    world.spawn(2, 1, x, 20.5, None).unwrap();
                }
            }
            let mine = [
                world.spawn(1, 1, 16.5, 16.5, None).unwrap(),
                world.spawn(1, 1, 17.5, 16.5, None).unwrap(),
            ];
            // The two fighters the personnel gained (`AddNewUnitToPool`), in the pool.
            for id in mine {
                world.personnel[1].insert(1, id);
            }
            // The files as a game's first refresh leaves them (at time 0 an unforced refresh
            // waits), so the size reads player 2's three armed units.
            let refresh = crate::computer::intelligence::refresh;
            for observed in [2, 1] {
                assert!(refresh(world, (1.0, 0.0), (1, observed), 0, (true, false)), "filed");
            }
            mine
        };
        let (mut first, mut second, mut third) = (fixture(), fixture(), fixture());
        let mut fourth = fixture();
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut chosen = first.world(11);
        populate(&mut chosen, true);
        let computers = Computers::new(&chosen, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&chosen, 1);
        computer.favorite = Some(1);
        let now = chosen.now_milliseconds();
        let selection = computers.select_group(
            &mut chosen,
            &mut computer,
            (2, None),
            (Strategy::of_mission(0), now),
            &Given { units: &[], point: (24, 24) },
        );
        let wanted: u32 = selection.classes[..selection.count].iter().map(|(_, n)| *n).sum();
        assert!(selection.count > 0 && wanted > 2, "more than the fighters at hand");
        let mut world = second.world(11);
        let mine = populate(&mut world, true);
        let mut computer = computers.computer(&world, 1);
        computer.favorite = Some(1);
        let task = Task::inactive(2, (0, 0), 0);
        assert_eq!(computers.create_attack_group(&mut computer, &mut world, task, 0), Some(0));
        assert_eq!(world.random_state(), chosen.random_state(), "the selection's draws, no more");
        let land = world.groups.sub((1, 0, LAND));
        assert_eq!(land.held_count() + land.open_count(), wanted.min(16), "a slot each");
        let mut held = [land.held_list()[0], land.held_list()[1]];
        held.sort_unstable();
        assert_eq!((land.held_count(), held), (2, mine), "the fighters at hand fill their slots");
        assert!(land.slots.iter().all(|s| s.unit != 0 || s.ordered), "the rest ordered");
        let asked: u32 = computer.requests[..usize::from(computer.request_count)]
            .iter()
            .map(|r| u32::from(r.count))
            .sum();
        assert!(asked >= land.open_count(), "asked of the unit manager");
        assert_eq!(land.expiry_ms, now + EXPIRY_MS, "ten minutes");
        assert_eq!(world.groups.group(1, 0).point, (0, 0), "the empty location kept");
        let mut off = fourth.world(11);
        populate(&mut off, true);
        let mut computer = computers.computer(&off, 1);
        computer.favorite = Some(1);
        let away = Task::inactive(2, (200, 200), 0);
        assert_eq!(computers.create_attack_group(&mut computer, &mut off, away, 0), Some(0));
        assert_eq!(off.groups.group(1, 0).point, (0, 0), "a point off the map emptied");
        let mut empty = third.world(11);
        populate(&mut empty, false);
        let mut computer = computers.computer(&empty, 1);
        computer.favorite = Some(1);
        let before = empty.random_state();
        assert_eq!(computers.create_attack_group(&mut computer, &mut empty, task, 0), None);
        assert_ne!(empty.random_state(), before, "the selection still drew");
        assert!(empty.groups.of(1).iter().all(|g| g.mission.is_none()), "no group");
    }

    /// A group of more than 512 classes of one type, which a large game's population allows, asks
    /// for every one of them, and so does one of as many as there is room for: `FUN_00481caa`'s
    /// vector has no bound.
    #[test]
    fn a_long_request_asks_for_every_class() {
        use super::groups::SLOTS_MAX;
        use crate::computer::selector::Selection;
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(11);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let task = Task::inactive(2, (0, 0), 0);
        let strategy = Strategy::of_mission(0);
        for (slot, wanted) in [(0, 951), (1, SLOTS_MAX)] {
            let mut selection = std::boxed::Box::new(Selection::NONE);
            selection.add(1, u32::try_from(wanted).unwrap());
            let at = (slot, &task, (0, 0, (0, 0)));
            let made =
                computers.begin_group(&mut computer, &mut world, at, (&strategy, &selection));
            assert_eq!(made, Some(slot), "a group");
            let slots = world.groups.view((1, slot, LAND)).slots;
            assert_eq!(slots.len(), wanted, "a slot each");
            assert!(slots.iter().all(|s| s.class == 1 && s.ordered), "each ordered");
        }
        assert_eq!(world.groups_refused(1).slots, 0, "none left out");
    }

    /// A group that asks for a Hurricane (object 0xb6) and an Anti Matter Storm (0x294) beside a
    /// ship makes each a sub-group of its own type, 7 and 8 (`FUN_00454c70`'s cases at 00455130
    /// and 00455119), behind the ship's in its vector, where the port once asked for neither.
    #[test]
    fn storms_asked_for_take_sub_groups_of_their_own() {
        use crate::computer::groups::{HURRICANE, STORM};
        use crate::computer::intelligence::SEA;
        use crate::computer::selector::Selection;
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes.resize(0x295, crate::classes::Class::default());
        let ship = crate::classes::Class { unit_class: 14, ..fixture.classes[1] };
        (fixture.classes[2], fixture.classes[0xb6]) = (ship, ship);
        fixture.classes[0x294] = crate::classes::Class { unit_class: 7, ..ship };
        let mut world = fixture.world(11);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 1, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let (task, strategy) = (Task::inactive(2, (0, 0), 0), Strategy::of_mission(0));
        let mut selection = std::boxed::Box::new(Selection::NONE);
        for (class, count) in [(0x294, 2), (0xb6, 3), (2, 1)] {
            selection.add(class, count);
        }
        let at = (0, &task, (0, 0, (0, 0)));
        let made = computers.begin_group(&mut computer, &mut world, at, (&strategy, &selection));
        assert_eq!(made, Some(0), "a group");
        let open = |place: usize| world.groups.view((1, 0, place)).open_count();
        assert_eq!([SEA, HURRICANE, STORM].map(open), [1, 3, 2], "a slot each");
        let (order, count) = world.groups.vector(1, 0);
        assert_eq!(order[..count], [SEA, HURRICANE, STORM], "by their types");
    }

    /// A transport given to a group (a scenario effect's unit at hand) goes into a transports'
    /// sub-group of its own (`FUN_00454c70`'s type 3, `EECPASGSeaTransport`), carrying nobody,
    /// where the port once dropped it.
    #[test]
    fn a_transport_takes_a_transports_sub_group() {
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[11] = Attribute { first: 80, second: 110, third: 200.0 };
        attributes[13] = Attribute { first: 200, second: 200, third: 0.0 };
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let naval = crate::transport::KINDS[super::groups::NAVAL];
        fixture.classes[3] = crate::classes::Class { unit_class: naval, ..fixture.classes[1] };
        let mut world = fixture.world(11);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let ferry = world.spawn(1, 3, 20.5, 20.5, None).unwrap();
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        let task = Task::inactive(2, (0, 0), super::groups::KIND_DEFEND);
        let strategy = Strategy::of_mission(1);
        let made =
            computers.create_group_with(&mut computer, &mut world, task, (strategy, &[ferry]));
        let slot = made.expect("a group");
        let sub = world.groups.sub((1, slot, super::SEA_FERRY));
        assert_eq!((sub.carrier, sub.partner), (super::super::transport_group::BY_SEA, 0));
        assert_eq!(sub.held_list(), [ferry], "the transport in its request");
        assert!(!sub.active, "no task");
        assert!(!world.groups.view((1, slot, LAND)).holds(ferry), "not with the land's");
    }

    /// A unit at hand that the personnel's pool does not hold joins its area's guards while the
    /// group that takes it is still being made (`FUN_0048375a`): the commander lists the new
    /// group once it is whole (0045102e), so it stands after the guards made meanwhile, and its
    /// updates and draws come after theirs (seed 62002 of the emulator, tick 5457). Its
    /// sub-group is numbered before theirs all the same, as it is made first (00459478).
    #[test]
    fn a_group_stands_behind_the_guards_made_while_it_was() {
        use crate::computer::groups::Mission;
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[11] = Attribute { first: 80, second: 110, third: 200.0 };
        attributes[13] = Attribute { first: 200, second: 200, third: 0.0 };
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(11);
        world.analyze_map();
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        // Made before the computer players start, so nobody has looked at it, as a unit just out
        // of another group.
        let fighter = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
        computers.start(&mut world);
        let _ = world.personnel[1].remove(1, fighter);
        assert!(!super::groups::guards_area(&world, 1, fighter), "in no group");
        let mut computer = computers.computer(&world, 1);
        let task = Task::inactive(2, (0, 0), super::groups::KIND_DEFEND);
        let strategy = Strategy::of_mission(1);
        let made =
            computers.create_group_with(&mut computer, &mut world, task, (strategy, &[fighter]));
        assert_eq!(made, Some(1), "behind the guards");
        assert!(world.groups.view((1, 1, LAND)).holds(fighter), "in the new group's request");
        let guards = world.groups.group(1, 0);
        assert_eq!(guards.mission, Some(Mission::Personnel), "listed first");
        assert_eq!(guards.area, world.area_at((20, 20)), "the area's");
        assert!(world.groups.view((1, 0, LAND)).has_member(fighter), "which still has it");
        let ids = [1, 0].map(|slot| world.groups.view((1, slot, LAND)).id);
        assert_eq!(ids[0] + 1, ids[1], "numbered first");
    }

    /// With the military over its share of the population there is no room, so only the units of
    /// the groups that defend go, and no class is asked for (`ComputeGroupSize_00495569` from
    /// 00495830): the group is made of them, out of the group they defended with.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn without_room_the_defenders_alone_go() {
        use crate::computer::groups::{Group, Member, Mission, POST_AREA};
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[3] = Attribute { first: 0, second: 0, third: 0.4 };
        attributes[11] = Attribute { first: 80, second: 110, third: 200.0 };
        attributes[12] = Attribute { first: 100, second: 0, third: 0.0 };
        attributes[13] = Attribute { first: 200, second: 200, third: 0.0 };
        attributes[53] = Attribute { first: 0, second: 0, third: 0.8 };
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        (fixture.classes[1].tech_id, fixture.classes[1].unit_kind) = (9000, 1);
        fixture.classes[1].population = 1;
        // A class the reuse takes: it never names class 1.
        fixture.classes[3] = crate::classes::Class { unit_class: 5, ..fixture.classes[1] };
        let mut world = fixture.world(11);
        world.set_population_limit(20);
        world.set_population_target(1, Some(5));
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.sees_all = 1 << 1;
        world.spawn(2, 4, 24.5, 24.5, None).unwrap();
        for x in [20.5, 21.5, 22.5] {
            world.spawn(2, 1, x, 20.5, None).unwrap();
        }
        let mut sub = SubGroup::from(Head { id: 1, post: POST_AREA, ..Head::EMPTY });
        for at in 0..4u8 {
            let id = world.spawn(1, 3, 15.5 + f32::from(at), 18.5, None).unwrap();
            sub.members.push(Member { id, ..Member::default() });
        }
        let guards = Group { mission: Some(Mission::Defend), ..Group::default() };
        world.groups.make((1, 0), guards, &[(LAND, sub)]);
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        for observed in [2, 1] {
            let files = crate::computer::intelligence::refresh;
            assert!(files(&mut world, (1.0, 0.0), (1, observed), 0, (true, false)), "filed");
        }
        let mut computer = computers.computer(&world, 1);
        assert!(computers.military_room(&computer, &world) <= 0, "the army over its share");
        let task = Task::inactive(2, (0, 0), 0);
        let made = computers.create_attack_group(&mut computer, &mut world, task, 0);
        let slot = made.expect("the defenders go");
        assert!(slot != 0 && world.groups.members(1, slot) > 0, "a group of its own");
        assert_eq!(world.groups.sub((1, slot, LAND)).open_count(), 0, "nobody asked for");
        let left = world.groups.view((1, 0, LAND)).count();
        assert_eq!(world.groups.members(1, slot) + left, 4, "out of the guards");
        // The fill comes to the request's slots from the back, so the area's group takes the
        // units in the other order (NeoEE, computer game 20005, tick 3221).
        let taken = world.groups.view((1, slot, LAND));
        assert!(taken.slots.len() > 1, "an order to tell");
        let asked = taken.slots.iter().rev().map(|held| held.unit);
        let mut areas = 0..crate::computer::groups::GROUPS_MAX;
        let area = areas.find(|at| world.groups.group(1, *at).area != 0).expect("guards again");
        let guards = world.groups.view((1, area, LAND)).members.iter().map(|m| m.id);
        assert!(guards.eq(asked), "the last asked for first");
    }

    /// Slot 60 (`0045eb9b` for land and air, `0044f0e8` for the sea): nobody takes an inactive
    /// task; land and air take any active one; the sea refuses an active kind 1 whose location
    /// lies in no water area and takes one on water, or of another kind anywhere.
    #[test]
    fn the_sea_takes_a_kind_one_task_only_on_water() {
        use crate::computer::intelligence::{AIR, SEA};
        let mut fixture = Fixture::sized(16);
        let mut world = fixture.world(3);
        // A lake clear of the map's edge lines, which seed edge areas of their own.
        for x in 16..28 {
            for y in 2..30 {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        let ashore = Task::active(2, (1, 2), (5, 5), None);
        let afloat = Task::active(2, (1, 2), (22, 10), None);
        let answer = Task::active(2, (10, 2), (5, 5), None);
        let idle = Task::inactive(2, (5, 5), 1);
        assert!(!accepts(&world, LAND, &idle) && !accepts(&world, SEA, &idle), "inactive");
        assert!(accepts(&world, LAND, &ashore) && accepts(&world, AIR, &ashore), "any active");
        assert!(!accepts(&world, SEA, &ashore), "kind 1 ashore");
        assert!(accepts(&world, SEA, &afloat), "kind 1 on water");
        assert!(accepts(&world, SEA, &answer), "another kind anywhere");
    }
}

//! The units at hand a group's selection reuses (`EECPUnitSelector`), read in the decompilation
//! and the disassembly of the user's `Empire Earth.exe` (`notes/computer_players.md` 4.4.2).
//!
//! An attack's buildable map is made with the units of the groups that only defend gathered
//! beside it (`GatherDefendingUnits_00495935`, for the mission kinds 0 and 4). Once the group's
//! size is drawn, `ComputeGroupSize_00495569` holds it to the military room (`FUN_0047049e`, plus
//! the surplus citizens it lets go): what is over the room must come from those units, through a
//! criterion of kind 1 put before the strategy's own, or is dropped. `ReuseExistingUnits_00492bae`
//! then names that many of them, the most common classes first, and the group's personnel request
//! takes each by its id, out of the group it defended with (`FUN_00472037`).

use super::groups::{self, store::MEMBER_POOL};
use super::intelligence::{AIR, MOVEMENTS, SEA};
use super::selector::{NEVER_IDS, Strategy, flag_type};
use super::{Computer, Computers};
use crate::classes::CLASS_COUNT_MAX;
use crate::scalar::X87;
use crate::world::World;

/// The most units a list holds: every one of a player's groups, and as many given by name.
const DEFENDING_MAX: usize = 2 * MEMBER_POOL;
/// Limited units' kind (`class+0x4cc`), never reused.
const LIMITED_KIND: i32 = 27;
/// A unit class the reuse passes over (`class+0x4b4`).
const PASSED_CLASS: i32 = 0x15;
/// The most classes one reuse takes units of (00492ddb).
const CLASSES_TAKEN_MAX: u32 = 9;
/// Sub-group states whose units stay: meeting the enemy's march and crossing (0x7d6, 0x1f41).
const BUSY_STATES: [u16; 2] = [2006, 8001];
/// Citizens kept when everyone else is called against a winning team's wonder (0049566e).
const CITIZENS_KEPT: i64 = 5;
/// The transports held above which no more citizens make way for those to come (00482f00), and
/// the citizens above which they do (00482f0e).
const TRANSPORTS_HELD_MAX: u32 = 5;
const CITIZENS_FEW: i64 = 6;

/// A list of unit ids, the first `count` of `ids`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Units {
    ids: [u32; DEFENDING_MAX],
    count: usize,
}

impl Units {
    #[allow(clippy::large_stack_arrays, reason = "every unit a player's groups can hold")]
    pub(super) const NONE: Self = Self { ids: [0; DEFENDING_MAX], count: 0 };

    pub(super) fn all(&self) -> &[u32] {
        assert!(self.count <= DEFENDING_MAX, "bounded");
        let ids = &self.ids[..self.count];
        assert!(ids.iter().all(|id| *id != 0), "units");
        ids
    }

    pub(super) fn push(&mut self, id: u32) {
        assert!(self.count < DEFENDING_MAX, "no more than the groups hold");
        assert!(id != 0, "a unit");
        self.ids[self.count] = id;
        self.count += 1;
    }

    /// Takes the units of `given` out, the others keeping their order: those chosen before the
    /// selection (`+0x18`) are erased from the units at hand as they are gathered (004959b0 in
    /// `GatherDefendingUnits_00495935`), so neither the size nor the reuse counts them again.
    pub(super) fn drop_given(&mut self, given: &[u32]) {
        let before = self.count;
        let mut kept = 0usize;
        for at in 0..before {
            if !given.contains(&self.ids[at]) {
                self.ids[kept] = self.ids[at];
                kept += 1;
            }
        }
        self.count = kept;
        assert!(self.count <= before, "only taken out");
        assert!(before - self.count <= given.len(), "each unit once");
    }

    pub(super) fn take(&mut self, at: usize) -> u32 {
        assert!(at < self.count, "a unit of the list");
        let id = self.ids[at];
        self.ids.copy_within(at + 1..self.count, at);
        self.count -= 1;
        assert!(id != 0, "a unit");
        id
    }
}

/// A group's size after the room: the size, how many of it must be units at hand, and whether
/// the strategy keeps its own criteria and favorites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sized {
    pub size: u32,
    pub reused: u32,
    pub open: bool,
}

/// `ComputeGroupSize_00495569`'s end (00495826 to 00495915): a `size` over `room` needs the
/// rest from the `defending` units at hand, and is cut by what they lack; with no room at all it
/// is only of them, and the strategy's criteria and favorites are cleared (`FUN_004740e7`,
/// `+0x40`).
fn hold_to_room(size: u32, room: i64, defending: u32) -> Sized {
    let sized = match u32::try_from(room) {
        Ok(room) if size <= room => Sized { size, reused: 0, open: true },
        Ok(room) if room > 0 => {
            let reused = (size - room).min(defending);
            Sized { size: room + reused, reused, open: true }
        }
        _ => {
            let size = size.min(defending);
            Sized { size, reused: size, open: false }
        }
    };
    assert!(sized.size <= size, "only cut");
    assert!(sized.reused <= sized.size && sized.reused <= defending, "units there are");
    sized
}

/// `GatherDefendingUnits_00495935`: the units of `player`'s attack groups that only defend, in
/// the order its list holds them. The commander's walk (`FUN_00451334`, `FUN_004558cd`,
/// `FUN_0045c702`) takes the groups that hold no area, their sub-groups with no region as their
/// post, and their available units, each from the last, a group's splits as they were
/// pushed to its vector and its transports with them (the walk asks no type: a Chinook, of the
/// attacks' use, is at hand while it ferries); the screen (slot 1 at 00495a59) keeps a
/// unit of the attacks' use (`class+0x615`) whose sub-group passes [`defends`];
/// and the list is filled from the walk's back, so it runs from the first group's first unit.
///
/// A member is passed over when it stands by or has no hit points (`IsUnavailable_004447a1`) and
/// for nothing else: one riding a transport is listed and can be taken (NeoEE, computer game
/// 40006, tick 7831: the last four cavalry of nine at sea).
pub(super) fn defending(world: &World<'_>, player: u8) -> Units {
    assert!(player != 0, "the world has no groups");
    let mut units = Units::NONE;
    for (slot, group) in world.groups.of(player).iter().enumerate() {
        if group.mission.is_none() || group.area != 0 {
            continue;
        }
        let (order, count) = world.groups.vector(player, slot);
        for sub in order[..count].iter().map(|at| world.groups.view((player, slot, *at))) {
            if sub.post == groups::POST_REGION {
                continue;
            }
            for member in sub.members {
                let used = !member.standby
                    && world.unit(member.id).is_some_and(|u| {
                        u.alive
                            && u.owner == player
                            && u.hit_points > 0
                            && world.class_of(u).ai_attack_use
                    })
                    && defends(world, player, member.id);
                if used {
                    units.push(member.id);
                }
            }
        }
    }
    assert!(units.count <= DEFENDING_MAX, "bounded");
    units
}

/// The screen's test of unit `id` past its class (00495a83 to 00495ad1, disassembled): the
/// sub-group it is found in (`FUN_0045125d`) is in neither state 2006 nor 8001, has no region as
/// its post, and is of no area's group. The lookup is its own, so a unit of two groups answers
/// by the one found first, whichever the walk came to it through.
fn defends(world: &World<'_>, player: u8, id: u32) -> bool {
    let Some((slot, place)) = groups::found_in(world, player, id) else { return false };
    let sub = world.groups.view((player, slot, place));
    let area = world.groups.group(player, slot).area;
    let defends = area == 0 && sub.post != groups::POST_REGION && !BUSY_STATES.contains(&sub.state);
    assert!(sub.has_member(id), "where it was found");
    assert!(id != 0, "a unit");
    defends
}

/// The place of a class's movement in the strategy's counts (00492d62: `+0x5d4` bit 1 and no
/// helicopter the air's, bit 4 the sea's, anything else the land's).
pub(super) fn movement(class: &crate::classes::Class) -> usize {
    let helicopter = super::claim::HELICOPTER_CLASSES.contains(&class.unit_class);
    let place = match flag_type(class) {
        Some(AIR) if !helicopter => AIR,
        Some(SEA) => SEA,
        _ => super::intelligence::LAND,
    };
    assert!(place < MOVEMENTS, "one of three");
    assert!(!helicopter || place == super::intelligence::LAND, "a helicopter takes land places");
    place
}

/// `ReuseExistingUnits_00492bae`: `wanted` units of `defending` chosen for the group, in the
/// order its list takes them, their places taken off `counts`. The most common class goes first
/// (the lowest id of equals), as many of it as are wanted and its movement has places, nine
/// classes at most; then, from the last place named, the list's last unit of the class is taken
/// when its class moves (`+0x430`, its speed) and serves attacks or raids or is a transport. A
/// hero, a priest or a prophet, or a unit of class 0x15, is not counted.
pub(super) fn reuse(
    world: &World<'_>,
    defending: &mut Units,
    wanted: u32,
    counts: &mut [u32; MOVEMENTS],
) -> Units {
    let mut held = [0u32; CLASS_COUNT_MAX];
    for id in defending.all() {
        let Some(unit) = world.unit(*id) else { continue };
        let class = world.class_of(unit);
        let counted = class.unit_kind != LIMITED_KIND
            && !NEVER_IDS.contains(&unit.class)
            && class.unit_class != PASSED_CLASS;
        held[usize::from(unit.class)] += u32::from(counted);
    }
    let (mut left, mut places) = (wanted, *counts);
    let mut named = [0u16; DEFENDING_MAX];
    let mut length = 0usize;
    for _ in 0..CLASSES_TAKEN_MAX {
        let most = held.iter().copied().max().unwrap_or(0);
        if left == 0 || most == 0 {
            break;
        }
        let at = held.iter().position(|h| *h == most).expect("the most is there");
        let place = movement(&world.rules.classes[at]);
        let taken = most.min(left).min(places[place]);
        for _ in 0..taken {
            named[length] = u16::try_from(at).expect("a class id");
            length += 1;
        }
        (places[place], left, held[at]) = (places[place] - taken, left - taken, 0);
    }
    let mut reused = Units::NONE;
    for class in named[..length].iter().rev() {
        let kind = &world.rules.classes[usize::from(*class)];
        let at = defending
            .all()
            .iter()
            .rposition(|id| world.unit(*id).is_some_and(|u| u.class == *class));
        let serves = kind.maximum_velocity > 0.0
            && (kind.ai_attack_use
                || kind.ai_raid_use
                || crate::transport::KINDS.contains(&kind.unit_class));
        if let (Some(at), true) = (at, serves) {
            reused.push(defending.take(at));
            let place = movement(kind);
            counts[place] = counts[place].saturating_sub(1);
        }
    }
    assert!(reused.count <= length, "one unit a place");
    assert!(u32::try_from(reused.count).expect("bounded") <= wanted, "no more than wanted");
    reused
}

impl Computers<'_> {
    /// A drawn size in a deathmatch's first minutes (0049576d to 004957d1): an attack's, until
    /// attribute 105's second value in minutes (`+0xeec`), times its first in hundredths
    /// (`+0xbe0`), stored and rounded up.
    pub(super) fn early_deathmatch(&self, size: u32, now: u32) -> u32 {
        let attribute = self.attributes[105];
        let until = i64::from(attribute.second) * 60_000;
        if !self.deathmatch || i64::from(now) > until {
            return size;
        }
        let scale = (X87::load_double(f64::from(attribute.first)) * 0.01f32).store();
        let scaled = (X87::load(scale) * X87::load_double(f64::from(size))).store();
        let early = u32::try_from(crate::scalar::ceiling(scaled).max(0)).expect("not negative");
        assert!(scale.is_finite(), "a scale");
        assert!(size > 0 || early == 0, "nothing of nothing");
        early
    }

    /// The citizens an attack's size lets go before it asks for the room (00495584 to 0049569c,
    /// `EEAIFOUnitsToKillForMilitary` through `FUN_00430d40`): those over their share; or, when
    /// `wonder` is a wonder of a team that holds the wonders to win, all but five. The room grows
    /// by one for each. Returns how many.
    fn make_way_for_military(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        wonder: Option<u32>,
    ) -> u32 {
        let mut quota = self.surplus_citizens(computer, world).max(0);
        if wonder.is_some_and(|id| super::wonder_response::winning_wonder(world, id)) {
            let epoch = world.player(computer.player).map_or(0, |p| p.epoch);
            let citizens = self.citizens_and_boats(world, computer.player, epoch);
            quota = (i64::from(citizens) - CITIZENS_KEPT).max(0);
        }
        let freed = self.let_citizens_go(computer, world, (quota, quota), true);
        assert!(i64::from(freed) <= quota, "within the quota");
        assert!(computer.player != 0, "a computer player");
        freed
    }

    /// The units the personnel's update lets go before it looks at its requests
    /// (`FUN_00482e8a`, from `Update_0048294d`, every 30 s, disassembled): the citizens over their
    /// share; and, with the population at its cap, at most five transports held and more to come
    /// than the share is overfilled by (which is below zero with fewer citizens than it), five
    /// more: citizens too when they are more than six (their count as 0042d017 rounds it), else
    /// other units, for `population + 5 - cap` of population, the weakest first
    /// (`defense::military_score`). The original kills them at the think's end. Returns how many.
    pub(super) fn personnel_let_go(&self, computer: &mut Computer, world: &mut World<'_>) -> u32 {
        let player = computer.player;
        let over = self.surplus_citizens(computer, world);
        let (mut citizens, mut military) = (over, 0);
        // Only a real cap counts here: with no limit nobody is at one, and the stand-in the
        // training plans against (`training_cap`) must not cost a player its units.
        let cap = world.population_cap(player).map(i64::from);
        // `CountPopulation(0, 0)`: without the units made this tick.
        let population = i64::from(world.population_added(player));
        if let Some(cap) = cap.filter(|cap| population >= *cap) {
            let transport = |class: u16| {
                let class = world.class(class);
                u32::from(class.is_some_and(|c| crate::transport::KINDS.contains(&c.unit_class)))
            };
            let (held, coming) = super::defense::held_and_coming(world, computer, transport);
            if held <= TRANSPORTS_HELD_MAX && i64::from(coming) > over {
                if Self::rounded_citizens(computer, world) > CITIZENS_FEW {
                    citizens = over.max(0) + CITIZENS_KEPT;
                } else {
                    military = population + CITIZENS_KEPT - cap;
                }
            }
        }
        let population = citizens.max(0) + military;
        let quota = super::defense::Quota { population, citizens, military };
        let freed = self.let_units_go(computer, world, quota, true);
        assert!(i64::from(freed) <= population.max(0), "a unit takes a place at least");
        assert!(player != 0, "a computer player");
        freed
    }

    /// A drawn or preset size held to the military room for `strategy` (the end of
    /// `ComputeGroupSize_00495569`); `drawn` says which. A preset size of mission kinds 4 and 5,
    /// or under a criterion of kind 3, stands as it is (004957db to 00495820), though the
    /// citizens over their share have gone.
    pub(super) fn size_to_room(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        (size, drawn, defending): (u32, bool, &Units),
        (strategy, wonder): (&Strategy, Option<u32>),
    ) -> Sized {
        let freed = self.make_way_for_military(computer, world, wonder);
        let room = self.military_room(computer, world) + i64::from(freed);
        let stands = !drawn && (matches!(strategy.mission, 4 | 5) || strategy.criteria.named());
        let sized = if stands {
            Sized { size, reused: 0, open: true }
        } else {
            hold_to_room(size, room, u32::try_from(defending.count).expect("bounded"))
        };
        assert!(sized.size <= size, "only cut");
        assert!(sized.open || room <= 0, "closed only without room");
        sized
    }
}

#[cfg(test)]
mod tests {
    use super::{Sized, Units, defending, hold_to_room, reuse};
    use crate::computer::groups::Head;
    use crate::computer::groups::{
        FERRIES, Group, Mission, POST_AREA, POST_REGION, SPLIT, SubGroup,
    };
    use crate::computer::intelligence::LAND;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    /// Units given before the selection leave the units at hand as they are gathered
    /// (`GatherDefendingUnits_00495935`, the erase at 004959eb); the others keep their order,
    /// and a given unit that is not at hand changes nothing.
    #[test]
    fn given_units_are_not_at_hand() {
        let mut units = Units::NONE;
        for id in [4, 7, 9, 12] {
            units.push(id);
        }
        units.drop_given(&[9, 4, 30]);
        assert_eq!(units.all(), [7, 12]);
        units.drop_given(&[]);
        assert_eq!(units.all(), [7, 12], "nobody given, nobody taken out");
    }

    /// The room's table: a size within it stands; what is over it comes from the units at hand
    /// and is cut by what they lack; with no room, or less, only they go.
    #[test]
    fn a_size_is_held_to_the_room_and_the_units_at_hand() {
        let sized = |size, reused, open| Sized { size, reused, open };
        assert_eq!(hold_to_room(8, 8, 5), sized(8, 0, true), "it fits");
        assert_eq!(hold_to_room(8, 5, 5), sized(8, 3, true), "three of the five at hand");
        assert_eq!(hold_to_room(8, 5, 1), sized(6, 1, true), "two fewer");
        assert_eq!(hold_to_room(8, 5, 0), sized(5, 0, true), "the room alone");
        assert_eq!(hold_to_room(8, 0, 3), sized(3, 3, false), "only those at hand");
        assert_eq!(hold_to_room(2, -4, 3), sized(2, 2, false), "as many as asked");
        assert_eq!(hold_to_room(8, -4, 0), sized(0, 0, false), "nobody");
        assert_eq!(hold_to_room(8, 0, 0), sized(0, 0, false), "nobody, the room just full");
    }

    /// Player 1 holds two groups: one with an area as its post, one sent at a region. Only the
    /// first group's units are at hand, in its order; the class it has most of is named first,
    /// the last unit of the class taken first, each taking a land place.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn the_defending_units_are_reused_by_their_most_common_class() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        for class in [2, 3] {
            fixture.classes[class].unit_class = 5;
            fixture.classes[class].ai_attack_use = true;
            fixture.classes[class].maximum_velocity = 1.0;
        }
        let mut world = fixture.world(7);
        let mut spawn = |class, x| world.spawn(1, class, x, 20.5, None).expect("room");
        let ids = [spawn(3, 14.5), spawn(2, 16.5), spawn(2, 18.5), spawn(3, 20.5), spawn(2, 22.5)];
        let group = Group { mission: Some(Mission::Defend), ..Group::default() };
        for (slot, ids, post) in [(0, &ids[..4], POST_AREA), (1, &ids[4..], POST_REGION)] {
            let sub = SubGroup::manned(Head { post, ..Head::EMPTY }, ids);
            world.groups.make((1, slot), group, &[(LAND, sub)]);
        }
        let mut units = defending(&world, 1);
        assert_eq!(units.all(), &ids[..4], "the defenders alone");
        // One aboard a ship is at hand too; one standing by is not.
        let rider = world.index_of(ids[2]).expect("a defender");
        world.unit_mut(rider).held = true;
        assert_eq!(defending(&world, 1).all(), &ids[..4], "the one held as well");
        world.unit_mut(rider).held = false;
        let mut waiting = world.groups.sub((1, 0, LAND));
        waiting.members[1].standby = true;
        world.groups.put((1, 0, LAND), &waiting);
        assert_eq!(defending(&world, 1).all(), &[ids[0], ids[2], ids[3]], "not the waiting one");
        waiting.members[1].standby = false;
        world.groups.put((1, 0, LAND), &waiting);
        // A unit of two groups answers by the last group that has it (0045125d): one that an
        // area's group behind took in too is not at hand, though this one defends.
        let area = SubGroup::manned(Head { post: POST_AREA, ..Head::EMPTY }, &ids[1..2]);
        world.groups.make((1, 2), Group { area: 5, ..group }, &[(LAND, area)]);
        assert_eq!(defending(&world, 1).all(), &[ids[0], ids[2], ids[3]], "not the area's");
        world.groups.begin(1, 2, Group::default());
        assert_eq!(defending(&world, 1).all(), &ids[..4], "all four again");
        // Splits stand in the vector as they were pushed, whichever place each took.
        let manned = |id: usize, ordinal| {
            SubGroup::manned(Head { post: POST_AREA, ordinal, ..Head::EMPTY }, &ids[id..=id])
        };
        let pushed = [(LAND, manned(0, 0)), (SPLIT, manned(1, 2)), (SPLIT + 1, manned(2, 1))];
        world.groups.make((1, 0), group, &pushed);
        assert_eq!(defending(&world, 1).all(), &[ids[0], ids[2], ids[1]], "as pushed");
        // The transports' sub-group is walked like any other (0045c702 asks no type).
        let ferried = [(LAND, manned(0, 0)), (FERRIES, manned(3, 1))];
        world.groups.make((1, 0), group, &ferried);
        assert_eq!(defending(&world, 1).all(), &[ids[0], ids[3]], "the one that ferries too");
        let whole = SubGroup::manned(Head { post: POST_AREA, ..Head::EMPTY }, &ids[..4]);
        world.groups.make((1, 0), group, &[(LAND, whole)]);
        let mut counts = [0u32; 3];
        counts[LAND] = 5;
        // Class 2 and class 3 hold two each: the lower id is named first, and the walk is from
        // the last place named, so class 3's single place is filled before class 2's two.
        let reused = reuse(&world, &mut units, 3, &mut counts);
        assert_eq!(reused.all(), &[ids[3], ids[2], ids[1]], "three of them");
        assert_eq!(units.all(), &ids[..1], "the one left");
        assert_eq!(counts[LAND], 2, "a place each");
        let mut none = [0u32; 3];
        assert_eq!(reuse(&world, &mut units, 1, &mut none).all(), &[0u32; 0], "no place");
        let mut nobody = Units::NONE;
        assert_eq!(reuse(&world, &mut nobody, 3, &mut counts).all(), &[0u32; 0], "nobody");
    }

    /// A class that cannot move (`class+0x430`, its speed, 0) is never taken, though it has hit
    /// points and serves attacks: its place stays open.
    #[test]
    fn a_unit_that_cannot_move_is_not_reused() {
        for (speed, taken) in [(0.0, 0), (1.0, 1)] {
            let mut fixture = Fixture::sized(32);
            let class = &mut fixture.classes[3];
            (class.unit_class, class.ai_attack_use, class.maximum_velocity) = (5, true, speed);
            let mut world = fixture.world(7);
            let id = world.spawn(1, 3, 14.5, 20.5, None).expect("room");
            assert!(world.class(3).expect("a class").hit_points > 0, "hit points either way");
            let (mut units, mut counts) = (Units::NONE, [0u32; 3]);
            units.push(id);
            counts[LAND] = 2;
            assert_eq!(reuse(&world, &mut units, 1, &mut counts).count, taken, "speed {speed}");
            assert_eq!(counts[LAND], 2 - u32::try_from(taken).unwrap(), "the place");
        }
    }

    /// An attack in a deathmatch's first thirty minutes is a tenth of its size, rounded up.
    #[test]
    fn an_early_deathmatch_attack_is_small() {
        let mut fixture = Fixture::new();
        let world = fixture.world(1);
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[105] = Attribute { first: 10, second: 30, third: 0.0 };
        let roster = Roster::default();
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        assert_eq!(computers.early_deathmatch(21, 1000), 21, "no deathmatch");
        computers.set_deathmatch(true);
        assert_eq!(computers.early_deathmatch(21, 1_800_000), 3, "a tenth, rounded up");
        assert_eq!(computers.early_deathmatch(21, 1_800_001), 21, "thirty minutes on");
        assert_eq!(computers.early_deathmatch(0, 0), 0, "nothing of nothing");
    }

    /// The personnel's update at a cap of ten with the citizens' share 0.4: seven citizens lose
    /// their three surplus ones; with four transports also asked for and the population at the
    /// cap, five more go, so nobody is left but what the quota of eight cannot reach; with a
    /// share nobody is over and no transport wanted, nobody goes.
    #[test]
    fn surplus_citizens_make_way_at_the_personnels_update() {
        for (citizens, transports, kept) in [(7u8, 0u8, 4usize), (10, 8, 0), (10, 4, 4), (4, 0, 4)]
        {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            (fixture.classes[2].unit_class, fixture.classes[2].population) = (6, 1);
            fixture.classes[3].unit_class = crate::transport::KINDS[0];
            fixture.give_tech(3);
            fixture.classes[2].path_obstacle = true; // as the game's citizens collide
            let mut world = fixture.world(9);
            world.set_population_limit(20);
            world.set_population_target(1, Some(10));
            for at in 0..citizens {
                let (x, y) = (f32::from(at % 5), f32::from(at / 5));
                world.spawn(1, 2, 14.5 + x, 18.5 + y * 2.0, None).expect("room");
            }
            let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            attributes[3].third = 0.4;
            let roster = Roster::default();
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            computers.start(&mut world); // the unit manager's records
            let mut computer = computers.computer(&world, 1);
            (computer.requests, computer.request_count) = (crate::computer::NO_REQUESTS, 0);
            if transports > 0 {
                computer.requests[0] = crate::computer::Request {
                    class: 3,
                    count: u16::from(transports),
                    ..Default::default()
                };
                computer.request_count = 1;
            }
            let freed = computers.personnel_let_go(&mut computer, &mut world);
            assert!(world.units().iter().all(|u| u.alive), "until the think's end (00430ea5)");
            Computers::kill_swept(&mut computer, &mut world);
            let alive = world.units().iter().filter(|u| u.alive && u.class == 2).count();
            assert_eq!(alive, kept, "{citizens} citizens, {transports} transports");
            assert_eq!(usize::from(citizens) - alive, freed as usize, "as many as said");
        }
    }

    /// With no population limit nobody is at a cap, so an army far above the stand-in the
    /// training plans against stays whole, transports wanted or not.
    #[test]
    fn no_limit_lets_no_army_go() {
        let mut fixture = Fixture::sized(64);
        fixture.players = 3;
        (fixture.classes[1].population, fixture.classes[1].path_obstacle) = (5, true);
        (fixture.classes[1].threat_value, fixture.classes[1].hit_points) = (10, 100);
        fixture.classes[3].unit_class = crate::transport::KINDS[0];
        fixture.give_tech(3);
        let mut world = fixture.world(9);
        for at in 0..20u8 {
            let (x, y) = (f32::from(at % 5), f32::from(at / 5));
            world.spawn(1, 1, 50.5 + x * 2.0, 50.5 + y * 2.0, None).expect("room");
        }
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster::default();
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = computers.computer(&world, 1);
        computer.requests[0] =
            crate::computer::Request { class: 3, count: 4, ..Default::default() };
        computer.request_count = 1;
        assert_eq!(world.population_cap(1), None, "no limit");
        assert!(i64::from(world.population_used(1)) > Computers::training_cap(&world, 1));
        assert_eq!(computers.personnel_let_go(&mut computer, &mut world), 0, "nobody goes");
        assert_eq!(world.units().iter().filter(|u| u.alive).count(), 20, "the army whole");
        // Under a limit the same army makes way.
        world.set_population_limit(100);
        assert!(computers.personnel_let_go(&mut computer, &mut world) > 0, "at its real cap");
    }
}

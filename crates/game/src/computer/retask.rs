//! An existing group sent to defend one of the player's own towns before a new one is built
//! (`RetaskExistingDefenseGroup` 00474835, called by `ReinforceTownTask` 004777ea with its
//! last argument 0; `notes/computer_players.md` 5.4.4), read in the disassembly.
//!
//! **The candidates** (`FUN_00478c09` with the filter `FUN_0042d33c`): the combat manager's
//! groups from the last, those with no area (`+0x68` 0, so no personnel group), and in each its
//! sub-groups from the last, kept when it has units; when its task is active, its mode
//! (`+0x128`) is 0 or 1, its kind (`+0x124`) not 2 (an enemy region) and slot 47 (0x4b129f,
//! which returns 0 for every sub-group) false; its type (`+0x1d4`) one of the town's movement
//! types (0, 2 and 5, and 1 by water); its most common area (slot 46, `GetMostCommonArea`) the
//! town's (`+0x70`) when the town has one, the filter's adjacency byte being clear; and its id
//! (`+0x1a0`) in none of the commander's packages.
//!
//! **The choice** (00474835). With candidates, a town centre (`+0x20`) and the town found: the
//! hostile strength near the town (`FUN_00475270` over `FUN_004759ce`'s list, the value of its
//! **last** record's `+0x28 − +0x2c`, stored over at 004748f9 for each, not summed). The list is
//! walked from its back, so the first group's first sub-group comes first, and only sub-groups of
//! type 0 (land) are looked at. With the value at most 0 (`jle` at 0047494e) the one nearest the
//! town's point (`+0x44`; its position, slot 16, and `FUN_00409914`, a strictly nearer one
//! replacing it); else the one whose threat tally (`+0x94`, its members' class threat values) is
//! closest to the value (strictly closer replaces).
//!
//! **What it does** **[sure: 004749cc..00474a3e]**. A task at the town (the town's id `+0x60`,
//! location kind 5, the owner's index) is built on the stack, with kind 1, mode 2 and active, and
//! then destroyed (00474a49): it is never handed to the sub-group. The sub-group's post
//! (`+0x1d8`) becomes 3, a threatened town, so it no longer looks for an enemy region; and its
//! id joins the package's list (`FUN_0040fecc` on `+4`). The answer is whether one was chosen.
//! The location is still resolved first (`ResetTileToArea` 0047c879, called at 004749ef with the
//! town's id): a random point of the town (`EETown::GetRandomPoint` 004a6da1), whose draws are
//! made though the point is thrown away with the task.
//!
//! Stand-ins, each marked: the hostile strength is the last record's of the town's threat
//! (`computer::town_threat`), whose armies are the port's (`computer::intelligence`); the groups
//! are walked in slot order, the port's stand-in for the commander's list.

use super::groups::{GROUPS_MAX, View, is_helicopter, type_at};
use super::intelligence::LAND;
use super::towns::Town;
use super::{Computer, Computers};
use crate::world::World;

/// The post a re-tasked sub-group takes (`+0x1d8` = 3: a threatened town).
pub const POST_TOWN: u8 = 3;
/// The task kind the filter turns away when active: an enemy region (`+0x124` 2).
const KIND_REGION: u8 = 2;
const _: () = assert!(KIND_REGION == super::groups::KIND_REGION, "the region's kind");

/// The first tests of `FUN_0042d33c`: units, and a task it may leave. Slot 47 returns 0 for
/// every sub-group, so only the mode and the kind turn it away.
pub(super) fn may_leave(sub: View<'_>) -> bool {
    let bound = sub.active && (sub.mode > 1 || sub.kind == KIND_REGION);
    let may = sub.count() > 0 && !bound;
    assert!(!may || sub.occupied(), "a sub-group with units");
    assert!(sub.mode <= 3, "a task mode");
    may
}

/// Whether `FUN_0042d33c` keeps `sub` (of a group with no area) for `town`: a task it may leave
/// ([`may_leave`]), and the town's area or one that touches it (the filter's byte `+0x2a`, which
/// `ReinforceTownTask` passes 1 for, 004777f5, and sets again at 00477865). Type and packages are
/// the caller's.
fn may_retask(world: &World<'_>, sub: View<'_>, town: &Town) -> bool {
    if !may_leave(sub) {
        return false;
    }
    let area = super::groups::most_common_area(world, sub.members);
    let kept = town.area == 0 || area == town.area || world.continents().adjacent(town.area, area);
    assert!(sub.count() > 0, "a sub-group with units");
    assert!(!sub.active || sub.mode <= 1, "a task it may leave");
    kept
}

/// The sub-group's threat tally (`+0x94`): its members' class threat values.
fn tally(world: &World<'_>, sub: View<'_>) -> i64 {
    let mut tally = 0i64;
    for member in sub.members {
        let Some(unit) = world.unit(member.id) else { continue };
        tally += i64::from(world.class_of(unit).threat_value);
    }
    assert!(tally >= 0, "threat values are counts");
    assert!(!sub.members.is_empty() || tally == 0, "nobody is no threat");
    tally
}

impl Computers<'_> {
    /// `RetaskExistingDefenseGroup` (00474835) for `town`, `owner`'s: the land sub-group chosen,
    /// its post set to 3, or `None`.
    pub(super) fn retask_existing(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        (town, points): (&Town, &[(i32, i32)]),
        owner: u8,
    ) -> Option<(usize, usize)> {
        let point = super::aid::tile_of(world, town.centre);
        let player = computer.player;
        let listed = |world: &World<'_>, id: u32| {
            world.aid[usize::from(player)].iter().any(|p| p.listed().contains(&id))
        };
        // The last record's hostile weight less its own (`FUN_00475270`, 004748e4..00474907).
        let squared = super::town_threat::radius_squared(self.difficulty, self.human(owner));
        let found =
            super::town_threat::town_threat(world, (player, owner), (town, points), squared, true);
        let value = i64::from(found.last_value());
        let mut chosen: Option<(usize, usize, i64)> = None;
        for slot in 0..GROUPS_MAX {
            let group = world.groups.group(player, slot);
            if group.mission.is_none() || group.area != 0 {
                continue;
            }
            // The group's vector in order; only land sub-groups, type 0, are looked at (a
            // helicopters', a land one by class, is type 5).
            for place in world.groups.fighting(player, slot).filter(|p| is_land(*p)) {
                let sub = world.groups.view((player, slot, place));
                if listed(world, sub.id) || !may_retask(world, sub, town) {
                    continue;
                }
                let score = if value <= 0 {
                    let now = world.now_milliseconds();
                    let at = (player, slot, place);
                    super::respond::squared(super::groups::position_at(world, now, at), point)
                } else {
                    (value - tally(world, sub)).abs()
                };
                if chosen.is_none_or(|(_, _, best)| score < best) {
                    chosen = Some((slot, place, score));
                }
            }
        }
        let (slot, place, _) = chosen?;
        let _thrown_away = super::towns::random_point(world, town, points);
        world.groups.head_mut((player, slot, place)).expect("the one chosen").post = POST_TOWN;
        assert!(slot < GROUPS_MAX, "a group slot");
        assert!(owner != 0, "a player's town");
        Some((slot, place))
    }
}

/// Whether `place` is a land sub-group's of type 0.
fn is_land(place: usize) -> bool {
    let land = type_at(place) == LAND && !is_helicopter(place);
    assert!(!land || place < super::groups::FERRIES, "no transport's");
    assert!(land || place != LAND, "land's own");
    land
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, reason = "small test values")]
mod tests {
    use super::POST_TOWN;
    use crate::computer::groups::Head;
    use crate::computer::groups::Mission;
    use crate::computer::intelligence::LAND;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    /// Player 1, a computer player at war with player 2, has a town centre at (30, 30) and two
    /// groups whose land sub-groups have ended their tasks, both beyond the town's 15 tiles:
    /// three soldiers far off at (53, 30) (slot 0, a tally of 12) and one nearer at (47, 30)
    /// (slot 1, a tally of 4). Returns which
    /// group its own town's task took, whether a defence group was built, and the posts.
    fn retasked(hostile_near: bool) -> (Option<usize>, bool, [u8; 2]) {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].threat_value = 4;
        let mut world = fixture.world(11);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        let far: [u32; 3] =
            core::array::from_fn(|at| world.spawn(1, 1, 53.5 + at as f32, 30.5, None).unwrap());
        let near = [world.spawn(1, 1, 47.5, 30.5, None).unwrap()];
        if hostile_near {
            for x in [34.5, 35.5, 36.5] {
                world.spawn(2, 1, x, 58.5, None).unwrap();
            }
        } else {
            world.spawn(2, 2, 32.5, 55.5, None).unwrap();
        }
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[20] = Attribute { first: 0, second: 0, third: 0.5 };
        let roster = Roster {
            citizen: 2,
            town_center: 4,
            soldiers: [Some(1), None, None, None],
            ..Roster::default()
        };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        for (units, point) in [(&far[..], (53, 30)), (&near[..], (47, 30))] {
            let slot =
                computers.form_group(&mut world, 1, (Mission::Defend, 2, point, None), units);
            world.groups.head_mut((1, slot.unwrap(), LAND)).expect("kept").active = false;
        }
        let defending = |w: &crate::world::World<'_>| {
            w.groups.of(1).iter().filter(|g| g.mission == Some(Mission::Defend)).count()
        };
        crate::computer::intelligence::muster_all(&mut world);
        let before = defending(&world);
        assert_eq!(computers.own_towns(&mut computer, &mut world, 1000), 1, "a task at the town");
        assert_eq!(
            computers.own_towns(&mut computer, &mut world, 2000),
            0,
            "the town has its task"
        );
        let package = world.aid[1].iter().find(|p| p.ally == 1).copied().expect("a package");
        let posts = [world.groups.view((1, 0, LAND)).post, world.groups.view((1, 1, LAND)).post];
        let sent = super::super::groups::find_sub(&world, 1, package.ids[0]);
        (sent.map(|(slot, _)| slot), defending(&world) > before, posts)
    }

    /// The filter's area test (0042d3bb..0042d3f1): a sub-group serves a town on its own area or
    /// on one that touches it, not one across another. The bank, the channel and the far bank
    /// touch in a row.
    #[test]
    fn a_group_on_a_touching_area_may_serve_the_town() {
        use crate::computer::groups::{Member, SubGroup};
        use crate::computer::towns::Town;
        let mut world_fixture = Fixture::sized(32);
        let mut world = world_fixture.world(3);
        let side = world.map().side();
        for x in 30..34 {
            for y in 0..side {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        let id = world.spawn(1, 1, 20.5, 32.5, None).unwrap();
        let mut sub = SubGroup::crew(Head::EMPTY, 1);
        sub.members[0] = Member { id, ..sub.members[0] };
        let areas = [20, 31, 45].map(|x| world.area_at((x, 32)));
        assert!(areas[0] != areas[2] && !areas.contains(&0), "three areas");
        let kept = areas
            .map(|area| super::may_retask(&world, sub.view(), &Town { area, ..Town::default() }));
        assert_eq!(kept, [true, true, false], "its own, the one it touches, not the far one");
    }

    /// `RetaskExistingDefenseGroup` (00474835): with no hostile army near the town, the nearest
    /// land sub-group is taken (slot 1, though slot 0 comes first); with player 2's three
    /// soldiers (strength 12) at the town, the one whose tally is closest to 12 (slot 0, though
    /// farther). Either way the chosen sub-group's post becomes 3 and no group is built.
    #[test]
    fn an_idle_group_is_sent_to_the_town_before_one_is_built() {
        assert_eq!(retasked(false), (Some(1), false, [0, POST_TOWN]), "the nearest");
        assert_eq!(retasked(true), (Some(0), false, [POST_TOWN, 0]), "the closest in strength");
    }
    /// 004749ef: the sub-group chosen, the town's random point is drawn and thrown away, so the
    /// generator moves as one `GetRandomPoint` of the town moves it; with none to choose it does
    /// not move. The town is an L of three buildings, so its box is drawn from.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn choosing_a_group_draws_the_towns_point() {
        use crate::computer::towns::{
            POINTS_MAX, TOWNS_MAX, Town, random_point, towns_with_points,
        };
        let state = |grouped: bool, point_alone: bool| {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(11);
            for (x, y) in [(30.5, 30.5), (38.5, 30.5), (30.5, 38.5)] {
                world.spawn(1, 4, x, y, None).unwrap();
            }
            let soldier = [world.spawn(1, 1, 47.5, 30.5, None).unwrap()];
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let computer = computers.computer(&world, 1);
            if grouped {
                let task = (Mission::Defend, 2, (47, 30), None);
                let slot = computers.form_group(&mut world, 1, task, &soldier).unwrap();
                world.groups.head_mut((1, slot, LAND)).expect("kept").active = false;
            }
            let mut towns = [Town::default(); TOWNS_MAX];
            let mut points = [(0, 0); POINTS_MAX];
            assert_eq!(towns_with_points(&world, 1, &mut towns, &mut points), 1);
            let before = world.random_state();
            if point_alone {
                let _ = random_point(&mut world, &towns[0], &points);
            } else {
                let town = (&towns[0], &points[..]);
                crate::computer::intelligence::muster_all(&mut world);
                let chosen = computers.retask_existing(&computer, &mut world, town, 1);
                assert_eq!(chosen.is_some(), grouped);
            }
            (before, world.random_state())
        };
        let (before, after) = state(true, false);
        assert_ne!(before, after, "a draw");
        assert_eq!((before, after), state(true, true), "the town's point and nothing more");
        let (before, after) = state(false, false);
        assert_eq!(before, after, "none chosen, none drawn");
    }
}

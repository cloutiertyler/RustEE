//! The points a group's members claim (`EEActiveGroup`'s map by unit id at `+0x3c`), read in
//! the disassembly of 005df33d, 005df185, 005df0fc and their callers.
//!
//! **Claiming** (`ClaimPoint_005df33d`): a unit in a group (`u+0x1c8`) records the point its
//! goal's `GetDestination` found, all three floats, under its id: the gather goal's
//! (`EEUGGather::GetDestination` 0060f76d, every mode, the waiting spot and the citizen's own
//! tile included) and the build goal's with a site (`EEUGBuildRepair::GetDestination`
//! 0060bec0: the standing point, else the site's position). Leaving the group erases it
//! (`EEActiveGroup::RemoveUnit` 005df0fc, `FUN_005df46c`).
//!
//! **Asking** (`FUN_005df185`, from the room test `FUN_0062bfca` once every object on the tile
//! leaves room at a point, for a mover in a group): a point is taken when a claim of the group
//! (the mover's own among them) is the same three floats, or lies, by
//! `GE3DPoint::DistanceToSquared`, closer than half its claimant's radius (`+0x474`) squared,
//! `(r · 0.5) · (r · 0.5)` on the stack, while the claimant is in the world (`FUN_0053b889`).
//! The map's order does not change the answer.
//!
//! The location goal claims its point too (slot 2, 006283f8: slot 10, then the claim): its tile's
//! centre at the tile's lowest corner held at 0 from below, or its exact point with its height
//! (`crate::behavior::points`). So do the goals that share that slot 2, a patrol its point's
//! unit (0061572c), an exploration its place (0060f336) and a heal its healee's position
//! (00612c20), and the cast goal, whose own (0060e540) claims where 0060e605 leads: each with
//! the point's height. An unload's (00615aa4) claims nothing.
//!
//! The attack goal claims its point (0060af05, `crate::behavior::ranged` `attack_point`), with
//! the height its branch stored (`Unit::lead_height`): the attacker's own within reach, the
//! target's position on a fallback to it, the moved point's on the lead, and for a standing
//! tile the caller's buffer's (0 from PrepareToMove); `(0, 0, 0)` where the hand-to-hand branch
//! writes nothing.
//!
//! A passenger claims its point (006132b4, `World::passenger_destination`): a free spot beside a
//! transport at the ground's height, the rendezvous tile's centre at the ground's too, a
//! standing tile at its caller's buffer's; and a container its own rendezvous tile. Every order on a selection
//! builds a group (`crate::active_groups`), so gatherers, builders and attackers claim. The point
//! asked about has the height of its caller's buffer, for the room test (`FUN_0062bfca`) writes x
//! and y only: the goal's own point's from RepathAroundObstacle (006225e7), a moving resource's
//! after one with no free spot (0063282c), else 0, since PrepareToMove passes `(0, 0, 0)`, as do
//! the waiting-spot tests
//! (`CanUseThisTileAsWaitingArea_0060fa29`, `FindWaitingSpot_0060fe7e`) and the placement
//! search (`FUN_0062e201`, its `local_58`). A transport's unload for a passenger that does
//! not move (`FindUnloadPosition_0060a00f`, its class's `+0xac` at most 0) hands the room test
//! (`FUN_0062c697` at 0060a086, `[ebp + 0x14]`) its own out point, which is
//! `EEUGLoadContainer::GetDestination`'s (006132b4, the only caller of slot 62 among the goals),
//! itself the same buffer.

use crate::active_groups::NO_GROUP;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// Half a radius (`DAT_00824ad0`).
const HALF: f32 = 0.5;

impl World<'_> {
    /// `ClaimPoint_005df33d`: unit `index`, when in a group, claims `point`.
    pub(crate) fn claim_point(&mut self, index: u32, point: (f32, f32, f32)) {
        let unit = self.unit_mut(index);
        if unit.group == NO_GROUP {
            assert!(unit.claim.is_none(), "only a member claims");
            return;
        }
        unit.claim = Some(point);
        assert!(point.0.is_finite() && point.1.is_finite() && point.2.is_finite(), "a point");
    }

    /// `FUN_005df185`: whether a member of `mover`'s group has claimed `point` (none for a
    /// mover in no group).
    pub(crate) fn claimed(&self, mover: &Unit, point: (f32, f32, f32)) -> bool {
        if mover.group == NO_GROUP {
            return false;
        }
        let mut taken = false;
        for unit in self.units() {
            let Some(claim) = unit.claim.filter(|_| unit.group == mover.group) else {
                continue;
            };
            #[allow(clippy::float_cmp, reason = "the original compares the floats exactly")]
            if claim == point {
                return true;
            }
            let dz = X87::load(claim.2) - X87::load(point.2);
            let dy = X87::load(claim.1) - X87::load(point.1);
            let dx = X87::load(claim.0) - X87::load(point.0);
            let squared = dx * dx + dy * dy + dz * dz;
            let radius = self.class_of(unit).inner_collision_sphere;
            let half = X87::load(radius) * HALF;
            if self.unit(unit.id).is_some() && squared.double() < (half * half).double() {
                taken = true;
            }
        }
        assert!(mover.group != NO_GROUP, "a member asks");
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        taken
    }
}

#[cfg(test)]
mod tests {
    use crate::active_groups::NO_GROUP;
    use crate::world::tests::Fixture;

    /// A group's claims: a member's point is taken for every member, itself included, exactly
    /// or within half the claimant's radius; a point farther off is free; a unit in no group
    /// claims nothing and is refused nothing; leaving the group takes the claim away.
    #[test]
    fn a_groups_members_claim_points() {
        let mut fixture = Fixture::new();
        fixture.classes[1].inner_collision_sphere = 0.5;
        let mut world = fixture.world(1);
        let first = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let second = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let alone = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let indices = [first, second].map(|id| world.index_of(id).unwrap());
        world.group_build(1, &indices).unwrap();
        world.claim_point(indices[0], (5.0, 5.0, 0.0));
        let unit = |world: &crate::world::World<'_>, id| *world.unit(id).unwrap();
        let other = unit(&world, second);
        assert!(world.claimed(&other, (5.0, 5.0, 0.0)), "the same point");
        assert!(world.claimed(&unit(&world, first), (5.0, 5.0, 0.0)), "its own claim too");
        assert!(world.claimed(&other, (5.2, 5.0, 0.0)), "0.04 within 0.0625");
        assert!(!world.claimed(&other, (5.25, 5.0, 0.0)), "0.0625 is not below it");
        let lone = world.index_of(alone).unwrap();
        world.claim_point(lone, (5.0, 5.0, 0.0));
        assert_eq!(unit(&world, alone).claim, None, "no group, no claim");
        assert_eq!(unit(&world, alone).group, NO_GROUP);
        assert!(!world.claimed(&unit(&world, alone), (5.0, 5.0, 0.0)));
        world.group_leave(indices[0]);
        assert!(!world.claimed(&unit(&world, second), (5.0, 5.0, 0.0)), "the claim left");
    }

    /// A location goal's destination (slot 2, 006283f8) claims its point in the group: a tile
    /// centre at the tile's lowest corner (0 on this flat map); a unit in no group claims none.
    #[test]
    fn a_location_goal_claims_its_point() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let first = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let second = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let indices = [first, second].map(|id| world.index_of(id).unwrap());
        world.group_build(1, &indices).unwrap();
        let target = crate::behavior::Target::location(8, 3);
        world.unit_mut(indices[0]).goal =
            crate::behavior::Goal { target, player: true, attempts: 0 };
        assert_eq!(world.goal_destination(indices[0]), Some((8, 3)));
        assert_eq!(world.unit(first).unwrap().claim, Some((8.5, 3.5, 0.0)), "the tile's centre");
        assert!(world.claimed(world.unit(second).unwrap(), (8.5, 3.5, 0.0)));
    }

    /// The goals sharing the base slot 2 (006283f8) claim their point as a location goal does,
    /// at its own height: a heal its healee's position (00612c20), an exploration its place's
    /// centre on the ground (0060f336), a patrol its point's (0061572c). An unload's slot 2
    /// (00615aa4) claims nothing: the last claim stays.
    #[test]
    fn the_other_goals_claim_their_points() {
        use crate::behavior::Target;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let first = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let second = world.spawn(1, 1, 4.25, 6.75, None).unwrap();
        let indices = [first, second].map(|id| world.index_of(id).unwrap());
        world.unit_mut(indices[1]).z = 0.25;
        world.group_build(1, &indices).unwrap();
        world.patrols[0] =
            crate::patrol::Group { owner: 1, live: true, ..crate::patrol::Group::EMPTY };
        assert!(world.patrols.add(0, (5, 4)));
        let mut claims = |target| {
            world.unit_mut(indices[0]).goal =
                crate::behavior::Goal { target, player: true, attempts: 0 };
            let tile = world.goal_destination(indices[0]);
            (tile, world.unit(first).unwrap().claim.unwrap())
        };
        let heal = Target::Heal { id: second, elapsed: 0, place: [0; 3] };
        assert_eq!(claims(heal), (Some((4, 6)), (4.25, 6.75, 0.25)), "the healee");
        assert_eq!(claims(Target::explore((8, 3))), (Some((8, 3)), (8.5, 3.5, 0.0)), "the place");
        let patrol = Target::Patrol { group: 0, point: 0, forward: true, lost: None, unset: false };
        assert_eq!(claims(patrol), (Some((5, 4)), (5.5, 4.5, 0.0)), "the point's unit");
        // An unload goal's destination is its water point (00615aa4).
        let ends = crate::unload_approach::UnloadEnds::new((7, 7), (8, 7));
        let unload = Target::Unload { x: 8, y: 7, ends };
        assert_eq!(claims(unload), (Some((7, 7)), (5.5, 4.5, 0.0)), "an unload claims none");
    }
}

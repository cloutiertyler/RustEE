//! The air sub-group's strike region (`EEAIFOBestRegionToAttackAirStrike`, `FUN_00455d09`, with
//! the air's slots 120 to 122), read in the decompilation and disassembly
//! (`notes/computer_players.md` 5.2.7).
//!
//! **The list** **[sure]**. The target player's regions (`FUN_0045590b`, `FUN_0047d258`:
//! `computer::attack_regions`). The air's slot 122 (`BuildInfluenceLocations_00443899`) walks
//! them from the last and keeps, pushed in that order, each where the task player's influence at
//! the region's cell is not zero (`InfluenceValueAtPoint_004446ef`) and some unit can reach it
//! (slot 121, 00443050: slot 120 not zero). `FUN_00455d09` then walks the kept list from its last
//! into a multimap keyed by `FUN_0042dd02`, which returns the constant 0.0 (`DAT_00824e64`)
//! whatever the region (the scorer's fraction,
//! drawn before anything else, changes nothing but the generator), so equal keys keep their insertion order and the map's first is the
//! first inserted: **the first region of the list, in its order, that both tests pass**.
//!
//! **The reach** (slot 120, `IsAnyUnitNearTile_004429fa`, disassembled) **[sure]**: the members'
//! count, less one for each member whose holder (`+0x1d8`, else its airport `+0x1d4`) stands on
//! the map, whose flight time (stats `+0x130`) and top speed (stats `+0xac`) are positive, and
//! whose holder's squared distance to the region's tile (`FUN_004446ae`: `fld x`, `fisub`, on the
//! stack) is at least the range squared: `n × 0.001f × speed × 0.9f` (`DAT_00826808`,
//! `DAT_00825530`) computed twice on the stack, multiplied and stored as `f32`. A member with no
//! holder, or a holder off the map, always counts as reaching.

use super::groups::SubGroup;
use crate::scalar::X87;
use crate::world::World;

/// Seconds a millisecond (`DAT_00826808`, 0.001f) and the range's margin (`DAT_00825530`, 0.9f).
const PER_MILLISECOND: f32 = 0.001;
const MARGIN: f32 = 0.9;

/// Slot 120: how many of `sub`'s members can reach `tile` on the fuel they carry from where
/// they wait.
pub(super) fn reaching(world: &World<'_>, sub: &SubGroup, tile: (u16, u16)) -> u32 {
    let mut count = sub.count();
    for member in &sub.members {
        let Some(unit) = world.unit(member.id) else { continue };
        let holder = match unit.ferry {
            crate::transport::Ferry::Carried { transport } if unit.held => world.unit(transport),
            _ => unit.airport.and_then(|a| world.unit(a)),
        };
        let Some(holder) = holder.filter(|h| !h.held) else { continue };
        let class = world.class_of(unit);
        let (flight, speed) = (class.flight_milliseconds, class.maximum_velocity);
        let Ok(flight) = i32::try_from(flight) else { continue };
        if flight <= 0 || speed <= 0.0 {
            continue;
        }
        // Computed twice the same way on the stack and multiplied, then stored.
        let range = X87::load_double(f64::from(flight)) * PER_MILLISECOND * speed * MARGIN;
        let squared = (range * range).store();
        let dx = X87::load(holder.x) - X87::load_double(f64::from(tile.0));
        let dy = X87::load(holder.y) - X87::load_double(f64::from(tile.1));
        let distance = dx * dx + dy * dy;
        // `jb` keeps the member when nearer, or when the comparison is unordered.
        if distance >= squared {
            count -= 1;
        }
    }
    assert!(count <= sub.count(), "a count of members");
    assert!(sub.members.len() <= sub.members.len(), "bounded");
    count
}

/// `FUN_00455d09` for an air sub-group of `player`: the first of `target`'s regions (its group's
/// player, `+0x48`: 0045590b) where `enemy` has influence and a member can reach. `enemy` is the
/// player of the task it had last (`+0x11c`, `GetTaskPlayer` 004447b7, asked at 00443904), which
/// need not be the group's: a region it has nothing in is passed over. It opens
/// with a draw (00455d1d) for the scorer 0042dcac keeps, whose answer is a constant, regions or
/// none.
pub(super) fn region(
    world: &mut World<'_>,
    (player, target, enemy): (u8, u8, u8),
    sub: &SubGroup,
) -> Option<(u16, u16)> {
    #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
    let mut regions =
        [super::attack_regions::Region::default(); super::attack_regions::ENTRIES_MAX];
    let _ = world.random_fraction();
    let count = super::attack_regions::list(world, player, target, &mut regions);
    let found = regions[..count].iter().map(|r| r.tile).find(|&tile| {
        let cell = super::influence::cell_of((u32::from(tile.0), u32::from(tile.1)));
        super::influence::player_at(world, enemy, cell) != 0 && reaching(world, sub, tile) != 0
    });
    assert!(count <= regions.len(), "a bounded list");
    assert!(found.is_none() || count > 0, "found among the regions");
    found
}

#[cfg(test)]
mod tests {
    use super::{reaching, region};
    use crate::computer::groups::Head;
    use crate::computer::groups::{Member, SubGroup};
    use crate::world::tests::Fixture;

    /// Slot 120: a member parked at an airport reaches a tile within `flight × 0.001 × speed ×
    /// 0.9` of the airport and not one at or past it; a member with no holder always reaches.
    /// With 10 s of flight and a top speed of 2, the range is 18 tiles (324 squared).
    #[test]
    fn a_member_reaches_what_its_fuel_allows() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[1].flight_milliseconds = 10_000;
        fixture.classes[1].maximum_velocity = 2.0;
        let mut world = fixture.world(3);
        let airport = world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        let plane = world.spawn(1, 1, 31.5, 30.5, None).unwrap();
        let free = world.spawn(1, 1, 32.5, 30.5, None).unwrap();
        let index = world.index_of(plane).unwrap();
        world.unit_mut(index).airport = Some(airport);
        let mut sub = SubGroup::crew(Head::EMPTY, 1);
        sub.members[0] = Member { id: plane, ..Member::default() };
        assert_eq!(reaching(&world, &sub, (48, 30)), 1, "17.5 tiles: within reach");
        assert_eq!(reaching(&world, &sub, (49, 30)), 0, "18.5 tiles: beyond");
        sub.members[0].id = free;
        assert_eq!(reaching(&world, &sub, (60, 60)), 1, "no holder: always");
    }

    /// `FUN_00455d09` draws one fraction at its start (00455d1d), with regions to score or
    /// without: here the target owns nothing.
    #[test]
    fn a_strike_region_costs_one_draw() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(3);
        let sub = SubGroup::default();
        let mut twin = world.random;
        let _ = twin.generate();
        assert_eq!(region(&mut world, (1, 2, 2), &sub), None, "nothing to strike");
        assert_eq!(world.random_state(), twin.state(), "one fraction drawn");
    }

    /// Slot 122 (00443899) asks for the influence of the task's player, not of the group's whose
    /// regions are listed. In a game against NeoEE (powers seed 905, tick 20,476) a group's
    /// aircraft found nothing of the last task's player in 16 regions and took a guard post.
    #[test]
    fn a_region_is_struck_only_where_the_task_s_player_stands() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        (fixture.classes[4].unit_class, fixture.classes[4].threat_value) = (2, 10);
        let mut world = fixture.world(3);
        let flier = world.spawn(1, 1, 24.5, 24.5, None).unwrap();
        world.spawn(2, 4, 32.5, 32.5, None).unwrap();
        let mut sub = SubGroup::crew(Head::EMPTY, 1);
        sub.members[0] = Member { id: flier, ..Member::default() };
        assert!(region(&mut world, (1, 2, 2), &sub).is_some(), "the group's own player");
        assert_eq!(region(&mut world, (1, 2, 3), &sub), None, "player 3 has nothing there");
    }
}

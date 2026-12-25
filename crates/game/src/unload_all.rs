//! A land transport or a Fortress lets its passengers out as its damage takes it to a tenth of
//! its hit points (`notes/movement.md` 5.7). `EEUnit::TakeDamage` (006172bc) asks the
//! unit's class (slot 35, `+0x8c`) when the blow takes the hit points from above
//! `maximum · 0.1` (stats `+0x144` times the float at `008254f0`, on the x87 stack unrounded)
//! to at or below it, before the owner's hit hook (slot 33) and before the hit points fall.
//! Every class does nothing there (`EEUnitClass` 0054a4c7, `EEUCTransport` 006048ab, so the
//! helicopter and the ship too) but `EEUCLandTransport` and `EEUCFortress`, which share
//! `UnloadAllOccupants` (006058a0): it copies the occupant list (`+0x70`, in boarding order,
//! nulls skipped) and puts each to `TryUnloadOccupant` (`FUN_005eeeb8`,
//! [`World::try_unload_occupant`]), the Fortress past its owner's cap keeping one, a passenger
//! with no free tile round the holder staying aboard. No alert, no sound.

use crate::transport::{FORTRESS, Ferry, LAND, kind_of};
use crate::world::World;

/// The share of its maximum hit points a blow must take a unit to (`DAT_008254f0`, 0.1).
const SHED_SHARE: f32 = f32::from_bits(0x3dcc_cccd);

const _: () = assert!(SHED_SHARE > 0.099 && SHED_SHARE < 0.101, "a tenth");

/// Whether a blow of `damage` on a unit with `hit_points` of `maximum` crosses the tenth
/// (006172bc, 61743d..617460): `maximum · 0.1` on the stack (`fild`, `fmul dword`, the 53-bit
/// product exact), the hit points above it and the hit points less the damage, an integer that
/// may be negative, at or below it.
pub(crate) fn crosses_tenth(hit_points: u32, damage: u32, maximum: u32) -> bool {
    assert!(maximum < 1 << 29, "the product exact in 53 bits");
    assert!(hit_points < 1 << 31, "an int's hit points");
    let tenth = f64::from(maximum) * f64::from(SHED_SHARE);
    let after = i64::from(hit_points) - i64::from(damage);
    #[allow(clippy::cast_precision_loss, reason = "fild of an int, exact")]
    let crosses = tenth < f64::from(hit_points) && after as f64 <= tenth;
    crosses
}

impl World<'_> {
    /// Slot 35 of unit `index`'s class as `TakeDamage` calls it for a blow of `damage`
    /// (already lowered by morale and the calamities) on its living unit: a land transport's
    /// or a Fortress's `UnloadAllOccupants` (006058a0) when the blow crosses the tenth.
    pub(crate) fn shed_at_tenth(&mut self, index: u32, damage: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.alive && unit.hit_points > 0, "TakeDamage returns for the dead first");
        let class = self.kind(unit.owner, unit.class);
        if !crosses_tenth(unit.hit_points, damage, class.hit_points) {
            return;
        }
        if matches!(kind_of(class), Some(LAND | FORTRESS)) {
            self.unload_all_occupants(index);
        }
        assert!(self.units[crate::map::index(index)].alive, "before the hit points fall");
    }

    /// `EEUCLandTransport::UnloadAllOccupants` (006058a0) for transport `host`: its occupants
    /// copied in list order (by boarding place), then each tried in that order.
    pub(crate) fn unload_all_occupants(&mut self, host: u32) {
        let carried = Ferry::Carried { transport: self.units[crate::map::index(host)].id };
        let (occupants, count) = self.occupants(self.units[crate::map::index(host)].id);
        for &(_, index) in &occupants[..count] {
            // An earlier one's leaving moves nobody else off the list.
            assert!(self.units[crate::map::index(index)].ferry == carried, "still aboard");
            self.try_unload_occupant(host, index);
        }
        assert!(self.units[crate::map::index(host)].alive, "a living holder lets them out");
    }
}

#[cfg(test)]
mod tests {
    use super::crosses_tenth;
    use crate::transport::tests::{loaded, with_transport};

    /// The tenth is crossed from above it to at or below it, by integers against the
    /// unrounded product: 100 hit points' tenth is 10.000000149, so 10 is below it, and 11
    /// above; a blow that starts at or below it crosses nothing.
    #[test]
    fn the_tenth_is_crossed_once() {
        assert!(crosses_tenth(11, 1, 100), "11 to 10");
        assert!(!crosses_tenth(12, 1, 100), "12 to 11");
        assert!(crosses_tenth(100, 200, 100), "past zero, negative after");
        assert!(!crosses_tenth(10, 1, 100), "at it already");
        assert!(!crosses_tenth(10, 0, 100), "no blow from below");
        // 0.1f32 is above a tenth, so 30 of 300 is below the product, 31 above it.
        assert!(crosses_tenth(31, 1, 300));
        assert!(!crosses_tenth(30, 1, 300));
    }

    /// A land transport carrying two: a blow to 15 of its 100 hit points lets nobody out; the
    /// next, to 9, sets both down round it, alive and off the transport; a third blow finds
    /// nobody to let out.
    #[test]
    fn a_land_transport_lets_its_passengers_out_at_a_tenth() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (transport, riders) = loaded(&mut world);
        assert_eq!(world.aboard(transport).0, 2, "two aboard");
        let host = world.index_of(transport).unwrap();
        world.wound(host, 85, 0);
        assert_eq!(world.unit(transport).unwrap().hit_points, 15);
        assert_eq!(world.aboard(transport).0, 2, "above the tenth, nobody leaves");
        let carried = riders.map(|r| world.unit(r).unwrap().held);
        assert_eq!(carried.iter().filter(|c| **c).count(), 2, "the third was refused");
        world.wound(host, 6, 0);
        assert_eq!(world.unit(transport).unwrap().hit_points, 9);
        assert_eq!(world.aboard(transport).0, 0, "both let out");
        for (rider, carried) in riders.into_iter().zip(carried) {
            let unit = world.unit(rider).unwrap();
            assert!(unit.alive && !unit.held, "out and alive");
            assert_eq!(unit.ferry, crate::transport::Ferry::None);
            // The transformation `FUN_0062e201` answers, committed whole (005eed30).
            assert!(!carried || unit.yaw == crate::exit_spot::PLAIN_YAW, "facing π");
        }
        world.wound(host, 1, 0);
        assert_eq!(world.unit(transport).unwrap().hit_points, 8, "below already");
    }
}

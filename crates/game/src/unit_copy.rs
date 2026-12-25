//! What a unit made anew from another takes of it as any unit does, whatever its kind
//! (`EEUnit::CopyFrom` 006163f3, the last step of `EEComplexUnit::CopyFrom` 005e979b, which
//! `ReplaceUnitForNewOwner_0062f2e5` calls on the unit it makes, slot 2) **[sure, read in the
//! disassembly]**:
//!
//! - the kind of resource it carries or is (`+0x38`) and how much (`+0x40`), as they are: a
//!   converted citizen keeps its load;
//! - its hit points (`+0x3c`) as the same share of its class's maximum for its own owner
//!   (stats `+0x144`): the new maximum times the quotient of the old hit points by the old
//!   maximum, the quotient kept on the x87 stack (`fild`, `fidiv`, `fmulp`), the product stored
//!   as `f32`, then rounded to the nearest (`fistp`). A player's techs change its units'
//!   maxima, so a unit changing hands may gain or lose hit points, and one nearly dead may be
//!   left with none: 1 of 100 is half of one at a maximum of 50, and rounds to 0. Nothing asks
//!   for one at least, and nothing then kills it (`ChangeUnitOwner_00638670` tests no hit
//!   points), so it stands at 0, a building or not, and acts by its script. But it is nobody's
//!   target, no heal or regeneration raises it (00625b47 asks for more than 0), a kill does
//!   nothing to it (005ed46b), and no group or order takes it ([`World::owned`]).
//!
//! A unit replaced by one of another class has its hit points set again right after
//! (`ReplaceUnitWithClass_0062f192`, `crate::chains::replaced_health`, whose share is stored
//! before the product), so only a change of owner keeps these.

use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// `hit_points` of `old_maximum` as the same share of `new_maximum`, as `EEUnit::CopyFrom`
/// rounds it: 0 when that is nearest (006163f3, with no least).
pub(crate) fn copied_health(hit_points: u32, old_maximum: u32, new_maximum: u32) -> u32 {
    assert!(hit_points > 0, "one that stood");
    let health = copied_share(hit_points, old_maximum, new_maximum);
    assert!(health > 0 || new_maximum <= old_maximum.max(1), "only a lower maximum leaves none");
    health
}

/// `number`'s share of the old maximum, of the new one, rounded to nearest.
fn copied_share(number: u32, old_maximum: u32, new_maximum: u32) -> u32 {
    let share =
        X87::load_double(f64::from(number)) / X87::load_double(f64::from(old_maximum.max(1)));
    let scaled = (X87::load_double(f64::from(new_maximum)) * share).store();
    let share = u32::try_from(X87::load(scaled).round()).unwrap_or(1);
    assert!(scaled >= 0.0, "a share of a maximum");
    assert!(number > 0 || share == 0, "nothing of nothing");
    share
}

impl World<'_> {
    /// Unit `index`, made anew from `old` (`from`'s unit then), takes its load and its share of
    /// hit points. Outside a tick (a file's load and the start's set-up) it keeps the hit points
    /// its file gave it, as it keeps its attack timer ([`World::carry_reload`]).
    pub(crate) fn copy_unit(&mut self, index: u32, old: &Unit, from: u8) {
        let unit = self.units[crate::map::index(index)];
        let (before, after) =
            (self.kind(from, old.class).hit_points, self.kind(unit.owner, unit.class).hit_points);
        let ticking = self.added.ticking;
        let copied = &mut self.units[crate::map::index(index)];
        (copied.load_type, copied.load, copied.amount) = (old.load_type, old.load, old.amount);
        copied.given_type = old.given_type;
        if ticking && old.hit_points > 0 {
            copied.hit_points = copied_health(old.hit_points, before, after);
        } else if ticking && old.spent() {
            // One standing with none (`Unit::spent`) keeps its share below 0, and stands on.
            (copied.hit_points, copied.sunk) = (0, copied_share(old.sunk, before, after));
        }
        assert!(copied.alive, "a standing unit");
        assert!(before != after || old.hit_points > before || copied.hit_points <= after.max(1));
        assert!(copied.sunk == 0 || copied.spent(), "as the old one stood");
        assert!(!copied.spent() || copied.copied, "only a copy is left with none");
    }

    /// Unit `id`, and everyone aboard it, converted by `owner` when nearly dead and to a lower
    /// maximum, so that the copies stand with no hit points; returns the new unit's id. For tests
    /// and tools, which cannot wait for a priest to strike at that moment: the change of hands is
    /// the game's own, and only the hit points and maxima it reads are set for it. `None` for one
    /// that cannot change hands so: dead or at none already, `owner`'s, a passenger, a simple
    /// object, or with no room left for the new one; and for any while no tick runs, as from the
    /// hook of [`World::step_with`] it does.
    pub fn give_nearly_dead(&mut self, id: u32, owner: u8) -> Option<u32> {
        assert!(!self.over, "a game under way");
        if !self.added.ticking {
            return None;
        }
        let index = self.index_of(id)?;
        let unit = self.units[crate::map::index(index)];
        let aboard = matches!(unit.ferry, crate::transport::Ferry::Carried { .. });
        let complex = crate::units::is_complex(self.class_of(&unit), unit.class);
        let gives = unit.alive && unit.hit_points > 0 && unit.owner != owner;
        if !gives || !complex || aboard || self.player(owner).is_none() {
            return None;
        }
        let (occupants, count) = self.occupants(id);
        // Its class and its passengers', each with the maximum to give back.
        let mut maxima = [(0u16, 0u32); crate::transport::OCCUPANTS_MAX + 1];
        let passengers = occupants[..count].iter().map(|(_, passenger)| *passenger);
        let all = passengers.chain(core::iter::once(index));
        for (slot, at) in maxima.iter_mut().zip(all) {
            let class = self.units[crate::map::index(at)].class;
            *slot = (class, self.kind(unit.owner, class).hit_points);
            self.stats_mut(unit.owner, class).hit_points = self.kind(owner, class).hit_points * 4;
            self.units[crate::map::index(at)].hit_points = 1;
        }
        let made = self.convert(index, owner);
        // Backwards, so that a class named twice ends with what it had first.
        for (class, maximum) in maxima[..=count].iter().rev() {
            self.stats_mut(unit.owner, *class).hit_points = *maximum;
        }
        made
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::copied_health;
    use crate::world::tests::Fixture;

    /// The share is rounded to the nearest, a tie to the even one, to nothing too.
    #[test]
    fn a_share_of_hit_points_rounds_to_the_nearest() {
        assert_eq!(copied_health(30, 100, 100), 30);
        assert_eq!(copied_health(30, 100, 150), 45);
        assert_eq!(copied_health(25, 100, 150), 38, "37.5 to 38");
        assert_eq!(copied_health(1, 1000, 100), 0, "0.1, and nothing asks for one");
        assert_eq!(copied_health(1, 100, 50), 0, "a half, to even");
        assert_eq!(copied_health(3, 100, 50), 2, "1.5, to even");
    }

    /// A hurt citizen with a load, whose new owner's citizens have twice the hit points: given
    /// to it by a trigger or converted by its priest in a tick, it stands at the same share with
    /// its load.
    #[test]
    fn a_unit_changing_hands_keeps_its_share_and_its_load() {
        for converted in [false, true] {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let mut world = fixture.world(5);
            let maximum = world.kind(2, 2).hit_points;
            world.stats_mut(1, 2).hit_points = maximum * 2;
            let citizen = world.spawn(2, 2, 6.5, 5.5, Some(maximum / 2)).unwrap();
            let index = world.index_of(citizen).unwrap();
            let unit = world.unit_mut(index);
            (unit.load, unit.load_type) = (7, 2);
            world.added.ticking = true;
            if converted {
                assert!(world.convert(index, 1).is_some());
            } else {
                world.set_owner(index, 1);
            }
            let new = world.units().iter().find(|u| u.alive && u.owner == 1).unwrap();
            assert_eq!(new.hit_points, copied_health(maximum / 2, maximum, maximum * 2));
            assert_eq!((new.load, new.load_type), (7, 2), "its load");
        }
    }

    /// A citizen and a building at 1 hit point, given to or converted by a player whose units
    /// have half the maximum, are left with none (006163f3: a half rounds to 0) and stand on
    /// through the ticks and a port save. The citizen takes no order, the building may, and neither
    /// is deleted by one; a stranded one goes all the same.
    #[test]
    fn one_nearly_dead_changes_hands_with_no_hit_points() {
        for (class, converted) in [(2u16, false), (2, true), (4, false), (4, true)] {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let mut world = fixture.world(5);
            world.set_war(1, 2, true);
            let maximum = world.kind(2, class).hit_points;
            world.stats_mut(1, class).hit_points = maximum / 2;
            let old = world.spawn(2, class, 6.5, 5.5, Some(1)).unwrap();
            let index = world.index_of(old).unwrap();
            world.added.ticking = true;
            if converted {
                assert!(world.convert(index, 1).is_some());
            } else {
                world.set_owner(index, 1);
            }
            world.add_pending_units();
            world.added.ticking = false;
            world.apply_unit_swaps();
            let id = world.units().iter().find(|u| u.alive && u.owner == 1).unwrap().id;
            let stands = |world: &crate::world::World<'_>| {
                let unit = world.unit(id).unwrap();
                unit.spent() && unit.sunk == 0 && unit.copied && world.sound(unit)
            };
            assert!(stands(&world), "class {class}, converted: {converted}");
            assert_eq!(world.owned(1, id).is_some(), class == 4, "who takes an order");
            world.order_move(1, id, (9, 9));
            world.order_delete(1, id);
            for _ in 0..30 {
                world.step();
            }
            assert!(stands(&world), "nothing kills it or raises it");
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            crate::save::load(&mut world, &bytes[..length]).unwrap();
            assert!(stands(&world), "a save keeps it");
            assert!(world.strand(id), "a stranded one is deleted all the same");
            world.step();
            assert!(world.unit(id).is_none_or(|unit| unit.deleted), "gone");
        }
    }
}

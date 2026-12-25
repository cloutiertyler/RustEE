//! A gatherer's drop site (`FindDropSite_005ff597`, `notes/citizens.md` 6.2), read in the
//! disassembly (005ff597 to 005ff7d0).
//!
//! `FindDropSite(u, new)` answers the building a gatherer carries its load to:
//!
//! 1. With a gather goal and `new` clear (FindStorage 4021), the goal's storage is excluded
//!    from the walk below and, while it has hit points, is the best so far; with `new` set
//!    (FindNewStorage 4007, and `EEUGGather::GetDestination` 0060f76d) nothing is.
//! 2. With a gather goal on a Farm, the granaries beside it (`FindAdjacentGranaries_0062fb49`),
//!    in turn: one that does not take the load (`FUN_005e911a`: its resource type 1 or the
//!    load's) makes the gatherer drop its load and take the granary's type. One with hit
//!    points and finished (`+0x340`) becomes the best, when within `d² ≤ 20` of the Farm
//!    (`DAT_00831664`), and stops the walk; with a best already, its distance from the
//!    gatherer is compared with itself rounded to `f32` and the granary is passed over unless
//!    the rounding went down.
//! 3. A citizen (unit class 6) not given a granary walks its owner's units: a complex unit
//!    with hit points, of a drop-site class (`IsDropSiteClass_00404aee`), not the excluded
//!    storage, taking the load and finished; any other gatherer (a fishing boat) takes only
//!    Docks and object 65 that way. A candidate replaces the best when the best's squared
//!    distance (`UnitSquaredDistance2D_00406d5e`, unrounded) is above the candidate's
//!    (`DistanceToUnit_00489d06`) rounded to `f32`.
//!
//! The walk is the owner's unit list (`player+0x450`) from its head (`crate::owner_lists`), so
//! of two drop sites at exactly the same distance the one earlier in the list is kept.

use super::Target;
use crate::scalar::X87;
use crate::units::{BOAT_DROP_SITES, FARM, Unit};
use crate::world::World;

/// A granary farther than this squared distance from its Farm does not serve it
/// (`DAT_00831664`, 20.0).
const GRANARY_REACH_SQUARED: f32 = 20.0;
/// The citizens' unit class (`+0x4b4`).
const CITIZEN_CLASS: i32 = 6;
/// The object every drop-site test accepts (`IsDropSiteClass_00404aee`).
const ALWAYS_DROP_SITE: u16 = 0xc2;
/// Objects no citizen delivers to: the Farm, the Dock and object 65.
const NEVER_DROP_SITES: [u16; 3] = [FARM, BOAT_DROP_SITES[0], BOAT_DROP_SITES[1]];

const _: () = assert!(GRANARY_REACH_SQUARED == 20.0);
const _: () = assert!(BOAT_DROP_SITES[0] == 0x24 && BOAT_DROP_SITES[1] == 0x41);

/// The squared distance between two positions in the plane, unrounded
/// (`DistanceToUnit_00489d06`, `UnitSquaredDistance2D_00406d5e`: `dx² + dy²` on the stack).
fn squared(from: &Unit, to: &Unit) -> X87 {
    let dy = X87::load(from.y) - X87::load(to.y);
    let dx = X87::load(from.x) - X87::load(to.x);
    dx * dx + dy * dy
}

impl World<'_> {
    /// `FindDropSite_005ff597(u, new)` for unit `index`: the slot of the drop site its load
    /// goes to, or `None`. May drop the load (a granary beside its Farm taking another type).
    pub(crate) fn find_drop_site(&mut self, index: u32, new: bool) -> Option<u32> {
        assert!(index < self.unit_count, "a gatherer of the table");
        let unit = self.units()[crate::map::index(index)];
        let mut best: Option<u32> = None;
        let mut excluded: Option<u32> = None;
        let mut granary = false;
        if let Target::Gather { resource, storage, .. } = unit.goal.target {
            if !new {
                excluded = storage.and_then(|s| self.index_of(s));
                best = excluded.filter(|&at| self.units()[crate::map::index(at)].hit_points > 0);
            }
            let farm = resource
                .and_then(|r| self.index_of(r))
                .filter(|&at| self.units()[crate::map::index(at)].class == FARM);
            if let Some(farm) = farm {
                (best, granary) = self.granary_drop_site(index, farm, best);
            }
        }
        let citizen = self.class_of(&unit).unit_class == CITIZEN_CLASS;
        if !citizen || !granary {
            best = self.nearest_drop_site(index, citizen, excluded, best);
        }
        assert!(best.is_none_or(|at| at < self.unit_count), "a unit of the world");
        assert!(!granary || best.is_some(), "a granary found is the drop site");
        best
    }

    /// Step 2: the granaries beside farm `farm` for gatherer `index`; returns the best and
    /// whether a granary became it.
    fn granary_drop_site(
        &mut self,
        index: u32,
        farm: u32,
        mut best: Option<u32>,
    ) -> (Option<u32>, bool) {
        assert!(farm < self.unit_count && index < self.unit_count, "units of the table");
        let mut granaries = [0u32; super::farms::GRANARIES_MAX];
        let count = self.adjacent_granaries(farm, &mut granaries);
        let field = self.units()[crate::map::index(farm)];
        let mut found = false;
        for &at in &granaries[..count] {
            let site = self.units()[crate::map::index(at)];
            let kind = self.resource_type_of(&site);
            let gatherer = self.units()[crate::map::index(index)];
            if kind != 1 && kind != i32::from(gatherer.load_type) {
                // `FUN_005e911a` refused: the load is dropped and the granary's type taken.
                let gatherer = self.unit_mut(index);
                gatherer.load = 0;
                gatherer.load_type = u8::try_from(kind).unwrap_or(gatherer.load_type);
            }
            if site.hit_points == 0 || site.foundation {
                continue;
            }
            if best.is_some() {
                let gatherer = self.units()[crate::map::index(index)];
                let distance = squared(&gatherer, &site);
                if distance.double() <= f64::from(distance.store()) {
                    continue;
                }
            }
            if squared(&site, &field) <= GRANARY_REACH_SQUARED {
                best = Some(at);
                found = true;
            }
        }
        assert!(count <= super::farms::GRANARIES_MAX);
        assert!(!found || best.is_some_and(|b| granaries[..count].contains(&b)));
        (best, found)
    }

    /// Step 3: the owner's drop sites for gatherer `index` (a citizen's by drop-site class, any
    /// other's Docks and object 65), not `excluded`, each replacing `best` when strictly
    /// nearer as the original compares.
    fn nearest_drop_site(
        &self,
        index: u32,
        citizen: bool,
        excluded: Option<u32>,
        mut best: Option<u32>,
    ) -> Option<u32> {
        let gatherer = self.units()[crate::map::index(index)];
        for at in self.owner_list(gatherer.owner) {
            let site = &self.units()[crate::map::index(at)];
            if !site.alive || site.hit_points == 0 {
                continue;
            }
            let class = self.class_of(site);
            let kind = self.resource_type_of(site);
            let takes = if citizen {
                is_drop_site_class(class, site.class)
            } else {
                BOAT_DROP_SITES.contains(&site.class)
            };
            let accepts = kind == 1 || kind == i32::from(gatherer.load_type);
            // One made or rebuilt this tick joins its owner's list (`+0x450`) at the tick's end
            // (`RTSPlayer::AddPendingUnits` 0055f8bb).
            if !crate::units::is_complex(class, site.class)
                || !takes
                || excluded == Some(at)
                || !accepts
                || site.foundation
                || self.waits_to_be_added(at)
            {
                continue;
            }
            if let Some(nearest) = best {
                let candidate = squared(&gatherer, site).store();
                let held = squared(&gatherer, &self.units()[crate::map::index(nearest)]);
                if held <= candidate {
                    continue;
                }
            }
            best = Some(at);
        }
        assert!(best.is_none_or(|at| at < self.unit_count));
        assert!(excluded.is_none_or(|at| at < self.unit_count), "a unit of the table");
        assert!(
            best.is_none_or(|at| excluded == Some(at)
                || self.units()[crate::map::index(at)].owner == gatherer.owner),
            "the owner's own drop sites"
        );
        best
    }
}

/// `IsDropSiteClass_00404aee`: object 0xc2, or a building other than a Farm, a Dock or
/// object 65 whose resource type is a load's (1 to 6).
fn is_drop_site_class(class: &crate::classes::Class, object: u16) -> bool {
    if object == ALWAYS_DROP_SITE {
        return true;
    }
    let drop_site = crate::units::is_building(class)
        && !NEVER_DROP_SITES.contains(&object)
        && (1..=6).contains(&class.resource_type);
    assert!(!drop_site || object != FARM, "a Farm takes no load");
    drop_site
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::behavior::{Goal, Mode};
    use crate::classes::Class;
    use crate::world::tests::Fixture;

    /// The Granary (object 52).
    const GRANARY: u16 = crate::units::GRANARIES[0];

    /// A fixture whose citizen (class 2) is of the citizens' unit class and whose town center
    /// (class 4) is a building taking any load, with a Dock, a
    /// Farm and a Granary (a building taking food, type 2) of two tiles each.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(16);
        (fixture.classes[2].unit_class, fixture.classes[4].unit_class) = (CITIZEN_CLASS, 2);
        let building = Class { unit_class: 2, tile_size: 2, ..fixture.classes[4] };
        while fixture.classes.len() <= usize::from(GRANARY) {
            fixture.classes.push(Class::default());
        }
        fixture.classes[usize::from(BOAT_DROP_SITES[0])] = building;
        fixture.classes[usize::from(FARM)] = Class { resource_type: 2, ..building };
        fixture.classes[usize::from(GRANARY)] = Class { resource_type: 2, ..building };
        fixture
    }

    fn gather(world: &mut World<'_>, index: u32, resource: Option<u32>, storage: Option<u32>) {
        let target = Target::Gather { resource, storage, mode: Mode::Storage };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
    }

    /// A citizen's walk (005ff6d0 on): a nearer Dock is no citizen's drop site
    /// (`IsDropSiteClass_00404aee`), so the hall beyond it is. FindStorage keeps the goal's
    /// storage against a hall exactly as near (the walk replaces the best only when strictly
    /// nearer, and leaves the storage out); FindNewStorage starts from none and takes the
    /// first of the two in the walk.
    #[test]
    fn a_citizen_passes_docks_and_keeps_its_storage_on_a_tie() {
        let mut fixture = fixture();
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 16.5, 16.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        world.unit_mut(index).load_type = 3;
        let dock = world.spawn(1, BOAT_DROP_SITES[0], 19.0, 17.0, None).unwrap();
        let near = world.spawn(1, 4, 22.5, 16.5, None).unwrap();
        let far = world.spawn(1, 4, 10.5, 16.5, None).unwrap();
        let slot = |world: &World<'_>, id| world.index_of(id);
        assert_eq!(world.find_drop_site(index, true), slot(&world, near), "not the Dock");
        assert!(slot(&world, dock).is_some());
        gather(&mut world, index, None, Some(far));
        assert_eq!(world.find_drop_site(index, false), slot(&world, far), "kept on a tie");
        assert_eq!(world.find_drop_site(index, true), slot(&world, near), "the first in the walk");
        let nearer = world.spawn(1, 4, 19.5, 20.5, None).unwrap();
        assert_eq!(world.find_drop_site(index, false), slot(&world, nearer), "strictly nearer");
    }

    /// A tie goes to the drop site earlier in the owner's list (`player+0x450`), not in the
    /// table: the citizen (serial 0) and the halls with serials 1 and 128 list as citizen, 128,
    /// 1 (`FUN_0055fb66` puts 128 behind its bucket's first, the citizen), so of two halls
    /// exactly as far the later-made, 128, is the drop site, and stays it when the other is
    /// the goal's storage only for FindNewStorage.
    #[test]
    fn a_tie_goes_to_the_earlier_in_the_owners_list() {
        let mut fixture = fixture();
        let mut world = fixture.world(1);
        let spawn = |world: &mut World<'_>, class, at, serial| {
            world.spawn_with_id(1, class, at, None, 1u32 << 24 | serial).unwrap()
        };
        let citizen = spawn(&mut world, 2, (16.5, 16.5), 0);
        let index = world.index_of(citizen).unwrap();
        world.unit_mut(index).load_type = 3;
        let east = spawn(&mut world, 4, (22.5, 16.5), 1);
        let west = spawn(&mut world, 4, (10.5, 16.5), 128);
        let slot = |world: &World<'_>, id| world.index_of(id);
        assert!(slot(&world, east) < slot(&world, west), "east first in the table");
        let order: std::vec::Vec<u32> = world.owner_list(1).collect();
        assert_eq!(order, [index, slot(&world, west).unwrap(), slot(&world, east).unwrap()]);
        assert_eq!(world.find_drop_site(index, true), slot(&world, west), "first in the list");
        gather(&mut world, index, None, Some(east));
        assert_eq!(world.find_drop_site(index, false), slot(&world, east), "the storage kept");
        assert_eq!(world.find_drop_site(index, true), slot(&world, west));
    }

    /// A farmer's drop site (005ff60f to 005ff6ce): the Granary beside its Farm, within
    /// `d² ≤ 20` of it, though a hall stands nearer the farmer, and the walk is skipped. A
    /// farmer carrying a load the Granary does not take drops it and takes the Granary's type.
    #[test]
    fn a_farmer_delivers_to_the_granary_beside_its_farm() {
        let mut fixture = fixture();
        let mut world = fixture.world(1);
        let farm = world.spawn(1, FARM, 16.0, 16.0, None).unwrap();
        let ((x, y), size) = world.footprint(world.unit(farm).unwrap());
        #[allow(clippy::cast_precision_loss, reason = "tiles of a small map")]
        let (granary_x, granary_y) = ((x + size + 1) as f32, (y + 1) as f32);
        let granary = world.spawn(1, GRANARY, granary_x, granary_y, None).unwrap();
        let citizen = world.spawn(1, 2, 11.5, 16.5, None).unwrap();
        let hall = world.spawn(1, 4, 11.5, 19.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        (world.unit_mut(index).load_type, world.unit_mut(index).load) = (2, 4);
        gather(&mut world, index, Some(farm), None);
        let slot = |world: &World<'_>, id| world.index_of(id);
        assert_eq!(world.find_drop_site(index, true), slot(&world, granary), "the Granary");
        assert_eq!(world.units()[crate::map::index(index)].load, 4, "a load it takes");
        world.unit_mut(index).load_type = 4;
        assert_eq!(world.find_drop_site(index, true), slot(&world, granary));
        let farmer = world.units()[crate::map::index(index)];
        assert_eq!((farmer.load, farmer.load_type), (0, 2), "the load dropped");
        gather(&mut world, index, None, None);
        assert_eq!(world.find_drop_site(index, true), slot(&world, hall), "no Farm: the hall");
    }
}
